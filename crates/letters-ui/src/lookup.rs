//! Look up: what a word means, how it is said and what could stand in for it.
//!
//! - A word that is selected shows its entry on a small card under it once the pointer rests on it, or
//!   when the book among the selection's tools is pressed.
//! - A correction in the menu about a misspelled word shows what it means beside its row.
//! - A card under the top bar looks a typed word up, also when it is misspelt or written as it sounds, and
//!   goes on from there by the words that mean the same or the opposite.
//!
//! The words are English ([`letters_lookup`]). A build without them asks its shell, which answers when it
//! can: see [`Lookups::offer`].

use std::collections::HashMap;

use accesskit::Role;
use letters_editor::{Key, KeyEvent, Modifiers};
use letters_lookup::{Accent, CREDIT, Entry, Group, Match, Meaning, english};
use letters_model::Selection;
use letters_render::{Rect, Size};

use crate::element::Element;
use crate::icon;
use crate::opening::Request;
use crate::style::{Align, Edges, Look};
use crate::text::TextStyle;
use crate::tokens;
use crate::widgets::{Button, Choice, Options, Popover, Side, TextField};
use crate::window::Message;

/// What the feature is called, wherever it is named. The Settings' "Dictionary" is the person's own words.
pub(crate) const NAME: &str = "Look up";
/// What the card on a selected word is called.
pub(crate) const CARD: &str = "Definition";

/// How long the pointer rests on a selected word before its card shows, in milliseconds, and how long
/// when the word was only just selected with the pointer still on it: someone who double-clicks a word to
/// type over it is not shown a card.
const REST_MS: u64 = 300;
const SETTLE_MS: u64 = 550;
/// How long the card stays once the pointer has left the word and the card: time to cross to it.
const LEAVE_MS: u64 = 350;
/// The most words of a selection that are looked up as one, and the most characters.
const WORDS: usize = 3;
const LONGEST: usize = 64;
/// The most answers kept. They are asked for again when they are let go.
const KEPT: usize = 256;
/// The words listed for what is typed.
const LISTED: usize = 7;

/// How wide a card is at least, how wide its meanings run, and the room it keeps to the window's edges.
const NARROW: f32 = 300.0;
const MEASURE: f32 = 380.0;
const MARGIN: f32 = 16.0;
/// How many kinds of a word a card shows, and how many meanings of each. The search shows them all.
const GROUPS: usize = 3;
const MEANINGS: usize = 2;
/// How many kinds and meanings show beside a correction.
const TIP_GROUPS: usize = 2;
/// The words that mean the same that a card lists under its meanings.
const NEAR: usize = 5;
/// How wide the search is, how high its list and its entry grow, and what it keeps of a low window.
const WIDTH: f32 = 560.0;
const BODY: f32 = 420.0;
const LEAST: f32 = 96.0;
const HEAD: f32 = 52.0;
/// A word that leads to its own entry: how high, and the room round its letters.
const CHIP: f32 = 24.0;
const CHIP_PAD: f32 = 9.0;
/// The label before a row of such words.
const LABEL: f32 = 58.0;

const WORD_TEXT: TextStyle = TextStyle::control().size(15.0).weight(700);
const HEAD_TEXT: TextStyle = TextStyle::control().size(20.0).weight(700);
const BODY_TEXT: TextStyle = TextStyle::control().size(tokens::TEXT_SM).leading(1.45);
const QUIET_TEXT: TextStyle = TextStyle::control().size(tokens::TEXT_XS).leading(1.4);

/// What the pointer and the keyboard ask of Look up.
#[derive(Clone, Debug, PartialEq)]
pub enum Looking {
    /// Shows the card on the selected word and keeps it there, or puts it away.
    Card,
    /// The pointer came onto the card, or left it.
    Hold(bool),
    /// Puts the card away until something else is selected.
    Hush,
    /// Opens the search, on the selected word when there is one, or puts it away when it is open.
    Search,
    /// Opens the search on a word, or goes on to it from the entry that shows.
    Open(String),
    /// What the field holds.
    Type(String),
    /// Moves the pick one word down the list, or up, round its ends.
    Step {
        down: bool,
    },
    /// A listed word was pressed, counted from the first.
    Take(usize),
    /// Enter, which takes the word that is picked.
    Enter,
    /// Goes back to the entry that showed before.
    Back,
    /// Puts the word whose entry shows in place of the word selected on the page.
    Replace,
    Close,
}

/// A stretch of the page that can be looked up: a word, or a few.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Word {
    pub selection: Selection,
    /// What is looked up: the stretch without the space and the punctuation round it.
    pub text: String,
}

impl Word {
    /// What is looked up of a selected stretch of one block's text: a word or a few, with letters in them.
    pub fn of(selection: &Selection, stretch: &str) -> Option<Self> {
        let text = stretch.trim_matches(|c: char| !c.is_alphanumeric());
        let words = text.split_whitespace().count();
        let fits = (1..=WORDS).contains(&words) && text.chars().count() <= LONGEST && !text.contains('\n');
        (fits && text.chars().any(char::is_alphabetic))
            .then(|| Self { selection: selection.clone(), text: text.to_owned() })
    }

    /// Whether it is one word, which is what shows its card to a pointer that rests on it.
    fn single(&self) -> bool {
        !self.text.contains(char::is_whitespace)
    }
}

/// What is known of a word.
#[derive(Clone, Copy)]
pub(crate) enum Answer<'a> {
    /// The shell was asked, and has not said.
    Waits,
    /// The dictionary does not have it.
    Lacks,
    Has(&'a Entry),
}

/// The search that is open.
#[derive(Default)]
struct Search {
    typed: String,
    picked: usize,
    /// The word whose entry shows. While there is none, the words that match what is typed are listed.
    shown: Option<String>,
    /// The words whose entries showed before this one, the last of them last.
    trail: Vec<String>,
    /// The word that was selected on the page when the search opened.
    from: Option<Word>,
}

/// Everything Look up keeps: its answers, the card on the selected word and the search.
#[derive(Default)]
pub(crate) struct Lookups {
    /// Whether the shell answers, for a build without words of its own.
    shell: bool,
    accent: Accent,
    /// Entries by the word that was asked for and the accent. `None` waits for the shell.
    known: HashMap<(String, Accent), Option<Option<Entry>>>,
    /// The words that match what was typed. `None` waits for the shell.
    matched: HashMap<String, Option<Vec<Match>>>,
    /// The word that is selected, when it can be looked up.
    word: Option<Word>,
    /// Whether the pointer is on that word, and whether it is on the card.
    over: bool,
    held: bool,
    /// Whether the pointer moved since the word was selected.
    moved: bool,
    /// When the pointer came to rest on the word, and when it left the word and the card.
    since: Option<u64>,
    gone: Option<u64>,
    shown: bool,
    /// Whether the card was asked for, and stays until it is put away.
    pinned: bool,
    /// Whether the card was put away, and stays away until something else is selected.
    quiet: bool,
    search: Option<Search>,
}

impl Lookups {
    /// Says whether the shell answers [`Request::LookUp`] and [`Request::LookUpMatches`]. A build with its
    /// own words asks for nothing.
    pub fn offer(&mut self, answers: bool) {
        self.shell = answers;
        if !self.offered() {
            self.close();
            self.word = None;
        }
    }

    /// Whether words can be looked up at all.
    pub fn offered(&self) -> bool {
        english().is_some() || self.shell
    }

    /// Takes the accent that pronunciations are given in from now on.
    pub fn speak(&mut self, accent: Accent) {
        self.accent = accent;
    }

    /// What is known of a word.
    pub fn answer(&self, word: &str) -> Answer<'_> {
        match self.known.get(&(word.to_owned(), self.accent)) {
            Some(Some(Some(entry))) => Answer::Has(entry),
            Some(Some(None)) => Answer::Lacks,
            _ => Answer::Waits,
        }
    }

    /// Finds out what a word means, unless that is known: from the build's own words, or by asking.
    pub fn want(&mut self, word: &str, requests: &mut Vec<Request>) {
        let key = (word.to_owned(), self.accent);
        if self.known.contains_key(&key) || !self.offered() {
            return;
        }
        if self.known.len() >= KEPT {
            self.known.clear();
        }
        match english() {
            Some(words) => self.known.insert(key, Some(words.entry(word, self.accent))),
            None => {
                requests.push(Request::LookUp { word: word.to_owned(), accent: self.accent });
                self.known.insert(key, None)
            }
        };
    }

    /// Finds the words that match what is typed, unless they are known.
    fn seek(&mut self, typed: &str, requests: &mut Vec<Request>) {
        let typed = typed.trim();
        if typed.is_empty() || self.matched.contains_key(typed) || !self.offered() {
            return;
        }
        if self.matched.len() >= KEPT {
            self.matched.clear();
        }
        match english() {
            Some(words) => self.matched.insert(typed.to_owned(), Some(words.matches(typed, LISTED))),
            None => {
                requests.push(Request::LookUpMatches { typed: typed.to_owned() });
                self.matched.insert(typed.to_owned(), None)
            }
        };
    }

    /// Takes the shell's answer to [`Request::LookUp`].
    pub fn looked_up(&mut self, word: &str, accent: Accent, entry: Option<Entry>) {
        self.known.insert((word.to_owned(), accent), Some(entry));
        // A word the search opened on that has no entry is one to find the right spelling of.
        let lacks = matches!(self.answer(word), Answer::Lacks);
        if let Some(search) = self.search.as_mut().filter(|search| lacks && search.shown.as_deref() == Some(word)) {
            search.shown = None;
        }
    }

    /// Takes the shell's answer to [`Request::LookUpMatches`].
    pub fn matches_found(&mut self, typed: &str, found: Vec<Match>) {
        self.matched.insert(typed.trim().to_owned(), Some(found));
    }

    /// The words listed for what is typed in the search: `None` while the shell has not said.
    fn listed(&self) -> Option<&[Match]> {
        let typed = self.search.as_ref()?.typed.trim();
        if typed.is_empty() {
            return Some(&[]);
        }
        self.matched.get(typed)?.as_deref()
    }

    // The card on the selected word.

    /// Takes the word that is selected now. Returns whether what shows changed.
    pub fn select(&mut self, word: Option<Word>) -> bool {
        if word == self.word {
            return false;
        }
        let showed = self.card().is_some();
        self.word = word;
        (self.over, self.held, self.moved, self.since, self.gone) = (false, false, false, None, None);
        (self.shown, self.pinned, self.quiet) = (false, false, false);
        showed
    }

    pub fn word(&self) -> Option<&Word> {
        self.word.as_ref()
    }

    /// Takes that the pointer moved, which it has not when a word was selected by pressing it twice.
    pub fn stir(&mut self) {
        self.moved = true;
    }

    /// Takes whether the pointer is on the selected word. Returns whether a frame is owed, which times
    /// the rest.
    pub fn point(&mut self, over: bool, requests: &mut Vec<Request>) -> bool {
        if over == self.over {
            return false;
        }
        (self.over, self.since) = (over, None);
        // The answer is on its way while the pointer rests.
        if let Some(text) = self.word.as_ref().filter(|word| over && word.single()).map(|word| word.text.clone()) {
            self.want(&text, requests);
        }
        true
    }

    /// Shows the card once the pointer has rested on the word, and puts it away once the pointer has left.
    /// Returns when to call again, or `None` while nothing waits.
    pub fn animate(&mut self, now_ms: u64) -> Option<u64> {
        let single = self.word.as_ref().is_some_and(Word::single);
        if self.shown {
            if self.over || self.held {
                self.gone = None;
                return None;
            }
            let until = *self.gone.get_or_insert(now_ms) + LEAVE_MS;
            self.shown = now_ms < until;
            return self.shown.then_some(until);
        }
        if !self.over || self.quiet || self.pinned || !single || self.search.is_some() {
            return None;
        }
        let rest = if self.moved { REST_MS } else { SETTLE_MS };
        let until = *self.since.get_or_insert(now_ms) + rest;
        self.shown = now_ms >= until;
        self.gone = None;
        (!self.shown).then_some(until)
    }

    /// The word whose card shows.
    pub fn card(&self) -> Option<&Word> {
        self.word.as_ref().filter(|_| (self.shown || self.pinned) && self.search.is_none())
    }

    /// Whether the card was asked for by its button, which shows pressed for as long.
    pub fn pinned(&self) -> bool {
        self.pinned
    }

    /// Whether the search is open.
    pub fn open(&self) -> bool {
        self.search.is_some()
    }

    pub fn close(&mut self) {
        self.search = None;
    }

    /// Puts the card away until something else is selected. Returns whether it showed.
    pub fn hush(&mut self) -> bool {
        let showed = self.card().is_some();
        (self.shown, self.pinned, self.held, self.quiet) = (false, false, false, true);
        showed
    }

    /// Does what was asked. Returns the word to put in place of the one selected on the page, with where
    /// that one is, when that was asked.
    pub fn update(&mut self, asked: Looking, requests: &mut Vec<Request>) -> Option<(Word, String)> {
        match asked {
            Looking::Card => {
                let word = self.word.clone()?;
                if self.card().is_some() {
                    self.hush();
                } else {
                    (self.pinned, self.quiet) = (true, false);
                    self.want(&word.text, requests);
                }
            }
            Looking::Hold(held) => self.held = held && self.shown,
            Looking::Hush => {
                self.hush();
            }
            Looking::Search if self.search.is_some() => self.close(),
            Looking::Search => {
                let from = self.word.clone();
                let typed = from.as_ref().map(|word| word.text.clone()).unwrap_or_default();
                self.search = Some(Search { typed: typed.clone(), from, ..Search::default() });
                self.show(&typed, requests);
            }
            Looking::Open(word) => {
                let from = self.word.clone();
                let search = self.search.get_or_insert_with(|| Search { from, ..Search::default() });
                search.trail.extend(search.shown.take());
                self.show(&word, requests);
            }
            Looking::Type(typed) => {
                if let Some(search) = &mut self.search {
                    (search.shown, search.picked) = (None, 0);
                    search.trail.clear();
                    search.typed = typed.clone();
                }
                self.seek(&typed, requests);
            }
            Looking::Step { down } => {
                let count = self.listed().map_or(0, <[Match]>::len);
                if let Some(search) = &mut self.search {
                    search.picked = Options::<Message>::step(search.picked.min(count.saturating_sub(1)), down, count);
                }
            }
            Looking::Take(_) | Looking::Enter => {
                let listed = self.listed().unwrap_or_default();
                let picked = self.search.as_ref().map_or(0, |search| search.picked);
                let at = if let Looking::Take(at) = asked { at } else { picked.min(listed.len().saturating_sub(1)) };
                if let Some(word) = listed.get(at).map(|found| found.word.clone()) {
                    self.show(&word, requests);
                }
            }
            Looking::Back => {
                if let Some(word) = self.search.as_mut().and_then(|search| search.trail.pop()) {
                    self.show(&word, requests);
                }
            }
            Looking::Replace => {
                let search = self.search.take()?;
                let Answer::Has(entry) = self.answer(search.shown.as_deref()?) else { return None };
                let from = search.from?;
                return Some((from.clone(), cased(&entry.word, &from.text)));
            }
            Looking::Close => self.close(),
        }
        None
    }

    /// Shows a word's entry in the search, or the words like it where it has none.
    fn show(&mut self, word: &str, requests: &mut Vec<Request>) {
        let word = word.trim();
        if word.is_empty() {
            return;
        }
        self.want(word, requests);
        let lacks = matches!(self.answer(word), Answer::Lacks);
        if let Some(search) = &mut self.search {
            (search.typed, search.picked) = (word.to_owned(), 0);
            search.shown = (!lacks).then(|| word.to_owned());
        }
        self.seek(word, requests);
    }

    /// The card on the selected word, to hang under its last line. `key` is how the search's key is
    /// written, and `tongue` the name of the passage's language when that is not English.
    pub fn card_view(&self, key: Option<&str>, tongue: Option<&str>, room: Size) -> Option<Popover<Message>> {
        let word = self.card()?;
        let send = Message::Look;
        let more = |label: &str| {
            let label = key.map_or(label.to_owned(), |key| format!("{label} ({key})"));
            Element::from(Button::new(label).subtle().small().on_press(send(Looking::Search)))
        };
        let quiet = |said: String| Element::paragraph(said, BODY_TEXT).fg(tokens::FG_MUTED).max_width(MEASURE);
        let head = |tag: Option<String>| {
            let tag = tag.map(|tag| Element::text(tag, BODY_TEXT.italic()).fg(tokens::FG_MUTED));
            Element::row().align(Align::End).gap(6.0).child(Element::text(&word.text, WORD_TEXT)).children(tag)
        };
        let foot = |left: Option<String>, button: Option<Element<Message>>| {
            let left = left.map(|left| Element::text(left, QUIET_TEXT).fg(tokens::FG_MUTED));
            let row = Element::row().align(Align::Center).gap(tokens::SPACE_SM).children(left);
            row.child(Element::spacer()).children(button)
        };
        let content = match (tongue, self.answer(&word.text)) {
            (Some(tongue), _) => Element::column()
                .gap(tokens::SPACE_XS)
                .child(head(Some(format!("({tongue})"))))
                .child(quiet(format!("This passage is marked as {tongue}, and {NAME} has English words only."))),
            (None, Answer::Waits) => {
                Element::column().gap(tokens::SPACE_XS).child(head(None)).child(quiet("Looking it up.".to_owned()))
            }
            (None, Answer::Lacks) => Element::column()
                .gap(tokens::SPACE_XS)
                .child(head(None))
                .child(quiet("No entry for this word. Names and very new words are often missing.".to_owned()))
                .child(foot(None, Some(more("Search in Look up")))),
            (None, Answer::Has(entry)) => {
                let shown: usize =
                    entry.groups.iter().take(GROUPS).map(|group| group.meanings.len().min(MEANINGS)).sum();
                let all: usize = entry.groups.iter().map(|group| group.meanings.len()).sum();
                let rest = match all - shown {
                    0 => None,
                    1 => Some("1 more meaning".to_owned()),
                    rest => Some(format!("{rest} more meanings")),
                };
                let mut near: Vec<&String> = Vec::new();
                let meanings = entry.groups.iter().take(GROUPS).flat_map(|group| group.meanings.iter().take(MEANINGS));
                for word in meanings.flat_map(|meaning| &meaning.synonyms) {
                    if near.len() < NEAR && !near.contains(&word) {
                        near.push(word);
                    }
                }
                let near = (!near.is_empty())
                    .then(|| chips("Similar", &near, MEASURE, &|word| Some(send(Looking::Open(word.to_owned())))));
                let body = entry_view(entry, Detail::Card, &|_| None);
                Element::column()
                    .gap(tokens::SPACE_SM)
                    .child(body)
                    .children(near)
                    .child(foot(rest, Some(more("Open in Look up"))))
            }
        };
        let content = content.min_width(NARROW).on_hover(send(Looking::Hold(true)), send(Looking::Hold(false)));
        let card = Popover::new(content).label(CARD).max_width((room.width - 2.0 * MARGIN).max(NARROW));
        Some(card.beside().stays().open(true).on_close(send(Looking::Hush)))
    }

    /// What a correction means, to show beside its row in the menu about a misspelled word.
    pub fn tip(&self, word: &str) -> Option<Element<Message>> {
        let Answer::Has(entry) = self.answer(word) else { return None };
        Some(entry_view(entry, Detail::Tip, &|_| None).min_width(NARROW))
    }

    /// The search, to lie over the window `top` down it: a field, and under it the words that match what
    /// is typed or the entry of the one that was taken. `writes` is whether the page is the person's to
    /// change. `says` is what lets them say the word, and `deaf` why that did not work.
    pub fn view(
        &self,
        writes: bool,
        (says, deaf): (Vec<Element<Message>>, Option<&str>),
        top: f32,
        window: Size,
    ) -> Option<Element<Message>> {
        let search = self.search.as_ref()?;
        let send = Message::Look;
        let field = TextField::new("Look up a word", search.typed.as_str())
            .placeholder("Look up a word")
            .on_input(move |typed| send(Looking::Type(typed)))
            .on_submit(send(Looking::Enter))
            .on_cancel(send(Looking::Close));
        let field = Element::from(field).key("look up").takes_focus().grow(1.0);
        let lead = match search.trail.last() {
            Some(before) => {
                let back = Button::icon_only(icon::ARROW_LEFT, "Back").subtle().small().on_press(send(Looking::Back));
                Element::from(back).tooltip(format!("Back to \u{201c}{before}\u{201d}"), Side::Bottom)
            }
            None => Element::row()
                .padding(Edges::xy(tokens::SPACE_XS, 0.0))
                .child(Element::icon(icon::SEARCH, 18.0))
                .fg(tokens::FG_MUTED),
        };
        let head = Element::row().align(Align::Center).gap(tokens::SPACE_SM).padding(Edges::all(tokens::SPACE_SM));
        let head = head.child(lead).child(field).children(says);

        let room = (window.height - top - HEAD - 2.0 * MARGIN - 44.0).clamp(LEAST, BODY);
        let width = WIDTH.min(window.width - 2.0 * MARGIN).max(0.0);
        let said = |said: String| {
            let said = Element::paragraph(said, BODY_TEXT).fg(tokens::FG_MUTED).role(Role::Status);
            Element::column().padding(Edges::xy(tokens::SPACE_XL, tokens::SPACE_LG)).child(said)
        };
        let answer = search.shown.as_deref().map(|word| (word, self.answer(word)));
        let (body, replace) = match (answer, self.listed()) {
            (Some((_, Answer::Has(entry))), _) => {
                let go = |word: &str| Some(send(Looking::Open(word.to_owned())));
                let entry_body = entry_view(entry, Detail::Whole(width - 2.0 * tokens::SPACE_XL), &go);
                let body = Element::column().padding(Edges::xy(tokens::SPACE_XL, tokens::SPACE_LG)).child(entry_body);
                // A word stands in for the one selected on the page, unless it is that word.
                let from = search
                    .from
                    .as_ref()
                    .filter(|from| writes && !same(&from.text, &entry.word) && !asked_is(entry, &from.text));
                let replace = from.map(|from| {
                    let with = cased(&entry.word, &from.text);
                    let label = format!("Replace \u{201c}{}\u{201d} with \u{201c}{with}\u{201d}", from.text);
                    Element::from(
                        Button::new(label).icon(icon::REPLACE).primary().small().on_press(send(Looking::Replace)),
                    )
                });
                (body.max_height(room).scroll(), replace)
            }
            (Some((_, Answer::Waits)), _) | (_, None) => (said("Looking it up.".to_owned()), None),
            (_, Some([])) if search.typed.trim().is_empty() && deaf.is_some() => {
                (said(deaf.unwrap_or_default().to_owned()), None)
            }
            (_, Some([])) if search.typed.trim().is_empty() => {
                let hint = "Type a word, spelt as well as you can, to see what it means, how it is said and words \
                            like it. Enter opens the first match.";
                (said(hint.to_owned()), None)
            }
            (_, Some([])) => {
                (said(format!("No entry for \u{201c}{}\u{201d}, and no word like it.", search.typed.trim())), None)
            }
            (_, Some(listed)) => {
                let mut options = Options::new("Matches").picked(search.picked.min(listed.len() - 1));
                for (at, found) in listed.iter().enumerate() {
                    let choice = Choice::new(&found.word).style(TextStyle::control().weight(600));
                    let choice = choice.aside(cut(&found.meaning, 56), TextStyle::control().size(tokens::TEXT_SM));
                    options = options.choice(choice.on_take(send(Looking::Take(at))));
                }
                let list = Element::from(options).padding(Edges::xy(tokens::SPACE_SM, tokens::SPACE_XS));
                (list.max_height(room).scroll(), None)
            }
        };
        // The words' licence asks that their source is named where they show.
        let credit = Element::text(format!("Definitions from {CREDIT}"), QUIET_TEXT).fg(tokens::FG_MUTED);
        let foot = Element::row().align(Align::Center).gap(tokens::SPACE_SM).min_height(44.0);
        let foot = foot.padding(Edges::xy(tokens::SPACE_XL, tokens::SPACE_SM)).bg(tokens::TONE_1);
        let foot = foot.child(credit).child(Element::spacer()).children(replace);

        let keys = move |event: &KeyEvent| match event.key {
            _ if event.mods != Modifiers::default() => None,
            Key::Down => Some(send(Looking::Step { down: true })),
            Key::Up => Some(send(Looking::Step { down: false })),
            _ => None,
        };
        let line = || Element::row().height(1.0).bg(tokens::LINE).decorative();
        let card = Element::column().width(width).child(head).child(line()).child(body).child(line()).child(foot);
        let card = Popover::new(card.on_key(keys))
            .label(NAME)
            .flush()
            .max_width(width + 2.0)
            .at(Rect::new(window.width / 2.0, top + MARGIN / 2.0, 0.0, 0.0))
            .align(Align::Center)
            .gap(0.0)
            .open(true)
            .on_close(send(Looking::Close));
        Some(Element::row().overlay().popover(card))
    }
}

/// Whether two words are the same but for their capitals.
fn same(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// Whether an entry is the one that `word` was given as a form of.
fn asked_is(entry: &Entry, word: &str) -> bool {
    entry.asked.as_deref().is_some_and(|asked| same(asked, word))
}

/// A word capitalised as the word it takes the place of is.
fn cased(word: &str, like: &str) -> String {
    let mut letters = word.chars();
    match (like.chars().next().filter(|first| first.is_uppercase()), letters.next()) {
        (Some(_), Some(first)) if word.chars().all(|c| !c.is_uppercase()) => {
            first.to_uppercase().chain(letters).collect()
        }
        _ => word.to_owned(),
    }
}

/// A text cut short when it runs on.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let cut: String = text.chars().take(most - 1).collect();
    format!("{}\u{2026}", cut.trim_end())
}

/// How much of an entry shows.
#[derive(Clone, Copy, PartialEq)]
enum Detail {
    /// Beside a correction: its first meanings, with nothing to press.
    Tip,
    /// On the card of a selected word: its first meanings.
    Card,
    /// In the search, which is this wide: every meaning, with its example and the words like it.
    Whole(f32),
}

/// An entry: for each kind of the word a line with the word, its kind and how it is said at the far end,
/// and under it what it means. `go` is what a press on a word that means the same asks for.
fn entry_view(entry: &Entry, detail: Detail, go: &dyn Fn(&str) -> Option<Message>) -> Element<Message> {
    let (groups, meanings, measure) = match detail {
        Detail::Tip => (TIP_GROUPS, MEANINGS, MEASURE),
        Detail::Card => (GROUPS, MEANINGS, MEASURE),
        Detail::Whole(width) => (usize::MAX, usize::MAX, width),
    };
    let whole = matches!(detail, Detail::Whole(_));
    let mut column = Element::column().gap(if whole { tokens::SPACE_LG } else { tokens::SPACE_MD });
    if let Some(asked) = &entry.asked {
        let bold = |word: &str| Element::text(word, QUIET_TEXT.weight(600)).fg(tokens::FG);
        let note = Element::row().gap(4.0).fg(tokens::FG_MUTED).child(bold(asked));
        column = column.child(note.child(Element::text("is a form of", QUIET_TEXT)).child(bold(&entry.word)));
    }
    let mut said: Option<&str> = None;
    for group in entry.groups.iter().take(groups) {
        // How the word is said stands with its first kind, and again where a kind is said otherwise.
        let voiced = group.said.as_deref().filter(|voiced| said != Some(voiced));
        said = group.said.as_deref().or(said);
        column = column.child(group_view(&entry.word, group, voiced, (whole, meanings, measure), go));
    }
    if !entry.also.is_empty() && detail != Detail::Tip {
        let also: Vec<&String> = entry.also.iter().collect();
        column = column.child(chips("Form of", &also, measure, go));
    }
    column
}

fn group_view(
    word: &str,
    group: &Group,
    said: Option<&str>,
    (whole, most, measure): (bool, usize, f32),
    go: &dyn Fn(&str) -> Option<Message>,
) -> Element<Message> {
    let tag =
        if group.hint.is_empty() { format!("({})", group.kind) } else { format!("({}, {})", group.kind, group.hint) };
    let said = said.map(|said| Element::text(format!("/{said}/"), BODY_TEXT).fg(tokens::FG_MUTED));
    // The line never wraps: the card widens for a long word and how it is said.
    let head = Element::row()
        .align(Align::End)
        .gap(if whole { 8.0 } else { 6.0 })
        .child(Element::text(word, if whole { HEAD_TEXT } else { WORD_TEXT }))
        .child(Element::text(tag, BODY_TEXT.italic()).fg(tokens::FG_MUTED))
        .child(Element::spacer().min_width(tokens::SPACE_LG))
        .children(said);
    let mut list = Element::column().gap(if whole { tokens::SPACE_SM } else { tokens::SPACE_2XS }).role(Role::List);
    for meaning in group.meanings.iter().take(most) {
        list = list.child(meaning_view(meaning, whole, measure, go));
    }
    Element::column().gap(tokens::SPACE_XS).child(head).child(list)
}

fn meaning_view(
    meaning: &Meaning,
    whole: bool,
    measure: f32,
    go: &dyn Fn(&str) -> Option<Message>,
) -> Element<Message> {
    let inner = measure - 20.0;
    let mut said = Element::column()
        .gap(tokens::SPACE_XS)
        .child(Element::paragraph(&meaning.definition, BODY_TEXT).max_width(inner));
    if whole {
        if let Some(example) = &meaning.example {
            let example = format!("\u{201c}{example}\u{201d}");
            said = said.child(Element::paragraph(example, BODY_TEXT.italic()).fg(tokens::FG_MUTED).max_width(inner));
        }
        for (label, words) in [("Similar", &meaning.synonyms), ("Opposite", &meaning.antonyms)] {
            if !words.is_empty() {
                said = said.child(chips(label, &words.iter().collect::<Vec<_>>(), inner, go));
            }
        }
    }
    let bullet = Element::text("\u{2022}", BODY_TEXT).fg(tokens::FG_MUTED).width(12.0).decorative();
    Element::row().gap(tokens::SPACE_SM).align(Align::Start).role(Role::ListItem).child(bullet).child(said)
}

/// A label and the words it is about, each of which leads to its own entry where `go` says how. They
/// take as many lines as they need of a width of `measure`.
fn chips(label: &str, words: &[&String], measure: f32, go: &dyn Fn(&str) -> Option<Message>) -> Element<Message> {
    let style = TextStyle::control().size(tokens::TEXT_XS);
    // A chip is about as wide as its letters, which the layout has not measured yet.
    let wide = |word: &str| word.chars().count() as f32 * 6.6 + 2.0 * CHIP_PAD + 2.0;
    let chip = |word: &String| {
        let chip = Element::row()
            .align(Align::Center)
            .height(CHIP)
            .padding(Edges::xy(CHIP_PAD, 0.0))
            .border(Edges::all(1.0), tokens::LINE)
            .radius(CHIP / 2.0)
            .child(Element::text(word, style));
        match go(word) {
            Some(message) => chip
                .fg(tokens::FG)
                .hover(Look::bg(tokens::NEUTRAL_SOFT))
                .focused(Look::bg(tokens::NEUTRAL_SOFT))
                .role(Role::Button)
                .label(word.as_str())
                .on_press(message),
            None => chip.fg(tokens::FG_MUTED),
        }
    };
    let gap = 6.0;
    let mut lines: Vec<Element<Message>> = Vec::new();
    let mut line = Element::row().gap(gap).align(Align::Center);
    let mut used = LABEL;
    for word in words {
        if used + wide(word) > measure && used > LABEL {
            lines.push(std::mem::replace(&mut line, Element::row().gap(gap).align(Align::Center)));
            used = 0.0;
        }
        used += wide(word) + gap;
        line = line.child(chip(word));
    }
    lines.push(line);
    let label = Element::text(label, style).fg(tokens::FG_MUTED).width(LABEL - gap);
    let label = Element::row().height(CHIP).align(Align::Center).child(label);
    Element::row().gap(gap).align(Align::Start).child(label).child(Element::column().gap(5.0).children(lines))
}

#[cfg(test)]
mod tests {
    use letters_model::{BlockId, Pos};

    use super::*;

    fn word(text: &str) -> Option<Word> {
        let at = |offset| Pos::new(BlockId::new("line"), offset);
        Word::of(&Selection { anchor: at(0), head: at(text.len()) }, text)
    }

    /// Lookups with a word selected and the pointer on it since `since`, moved there or not.
    fn resting(text: &str, moved: bool, since: u64) -> Lookups {
        let mut lookups = Lookups::default();
        lookups.select(word(text));
        if moved {
            lookups.stir();
        }
        lookups.point(true, &mut Vec::new());
        lookups.animate(since);
        lookups
    }

    #[test]
    fn a_word_or_a_few_can_be_looked_up_and_no_more() {
        // What is selected, and what is looked up of it.
        let cases = [
            ("volatile", Some("volatile")),
            (" volatile, ", Some("volatile")),
            ("\u{201c}ice cream\u{201d}", Some("ice cream")),
            ("one two three", Some("one two three")),
            ("one two three four", None),
            ("1234", None),
            ("...", None),
            ("", None),
        ];
        for (selected, looked) in cases {
            assert_eq!(word(selected).map(|word| word.text).as_deref(), looked, "{selected:?}");
        }
    }

    #[test]
    fn the_card_shows_once_the_pointer_has_rested_on_the_word() {
        let mut lookups = resting("volatile", true, 1_000);
        assert!(lookups.card().is_none(), "not before the rest is over");
        assert_eq!(lookups.animate(1_100), Some(1_000 + REST_MS));
        lookups.animate(1_000 + REST_MS);
        assert_eq!(lookups.card().map(|word| word.text.as_str()), Some("volatile"));
        // A word that was only just selected under a pointer that has not moved waits longer.
        let mut lookups = resting("volatile", false, 1_000);
        lookups.animate(1_000 + REST_MS);
        assert!(lookups.card().is_none());
        lookups.animate(1_000 + SETTLE_MS);
        assert!(lookups.card().is_some());
    }

    #[test]
    fn the_card_goes_once_the_pointer_has_left_the_word_and_the_card() {
        let mut lookups = resting("volatile", true, 0);
        lookups.animate(REST_MS);
        lookups.point(false, &mut Vec::new());
        assert_eq!(lookups.animate(1_000), Some(1_000 + LEAVE_MS));
        assert!(lookups.card().is_some(), "there is time to cross to the card");
        lookups.update(Looking::Hold(true), &mut Vec::new());
        assert_eq!(lookups.animate(5_000), None);
        assert!(lookups.card().is_some(), "it stays under the pointer");
        lookups.update(Looking::Hold(false), &mut Vec::new());
        lookups.animate(6_000);
        lookups.animate(6_000 + LEAVE_MS);
        assert!(lookups.card().is_none());
    }

    #[test]
    fn the_pointer_shows_the_card_of_one_word_only_and_the_button_of_a_few() {
        let mut lookups = resting("ice cream", true, 0);
        lookups.animate(SETTLE_MS);
        assert!(lookups.card().is_none());
        lookups.update(Looking::Card, &mut Vec::new());
        assert!(lookups.card().is_some() && lookups.pinned());
        // It stays while the pointer is elsewhere, until the button is pressed again.
        lookups.point(false, &mut Vec::new());
        lookups.animate(60_000);
        assert!(lookups.card().is_some());
        lookups.update(Looking::Card, &mut Vec::new());
        assert!(lookups.card().is_none());
    }

    #[test]
    fn a_card_that_was_put_away_stays_away_until_something_else_is_selected() {
        let mut lookups = resting("volatile", true, 0);
        lookups.animate(REST_MS);
        assert!(lookups.hush());
        lookups.point(false, &mut Vec::new());
        lookups.stir();
        lookups.point(true, &mut Vec::new());
        lookups.animate(10_000);
        lookups.animate(20_000);
        assert!(lookups.card().is_none());
        lookups.select(word("slate"));
        lookups.stir();
        lookups.point(true, &mut Vec::new());
        lookups.animate(30_000);
        lookups.animate(30_000 + REST_MS);
        assert_eq!(lookups.card().map(|word| word.text.as_str()), Some("slate"));
    }

    #[test]
    fn the_search_lists_what_matches_and_goes_on_from_an_entry_by_its_words() {
        let mut lookups = Lookups::default();
        let requests = &mut Vec::new();
        lookups.update(Looking::Search, requests);
        assert!(lookups.open() && lookups.listed().is_some_and(<[Match]>::is_empty));
        lookups.update(Looking::Type("nolej".to_owned()), requests);
        assert_eq!(lookups.listed().map(|listed| listed[0].word.as_str()), Some("knowledge"));
        lookups.update(Looking::Enter, requests);
        let shown = |lookups: &Lookups| lookups.search.as_ref().and_then(|search| search.shown.clone());
        assert_eq!(shown(&lookups).as_deref(), Some("knowledge"));
        lookups.update(Looking::Open("cognition".to_owned()), requests);
        assert_eq!(shown(&lookups).as_deref(), Some("cognition"));
        lookups.update(Looking::Back, requests);
        assert_eq!(shown(&lookups).as_deref(), Some("knowledge"));
        // Typing starts over, and a word with no entry lists the words like it.
        lookups.update(Looking::Open("recieve".to_owned()), requests);
        assert_eq!(shown(&lookups), None);
        assert!(lookups.listed().is_some_and(|listed| listed.iter().any(|found| found.word == "receive")));
        assert!(requests.is_empty(), "a build with its own words asks its shell nothing");
        lookups.update(Looking::Search, requests);
        assert!(!lookups.open());
    }

    #[test]
    fn a_word_takes_the_place_of_the_selected_one_with_its_capital() {
        let mut lookups = Lookups::default();
        let requests = &mut Vec::new();
        lookups.select(word("Big"));
        lookups.update(Looking::Search, requests);
        // The selected word's own entry has nothing to put in its place.
        assert_eq!(lookups.update(Looking::Open("large".to_owned()), requests), None);
        let (from, with) = lookups.update(Looking::Replace, requests).expect("a word to put there");
        assert_eq!((from.text.as_str(), with.as_str()), ("Big", "Large"));
        assert!(!lookups.open());
        for (word, like, cased_as) in [("large", "big", "large"), ("Paris", "Big", "Paris"), ("large", "BIG", "Large")]
        {
            assert_eq!(cased(word, like), cased_as);
        }
    }

    #[test]
    fn a_build_without_words_asks_its_shell_once_and_shows_what_it_answers() {
        // The answers are taken as the shell's would be, whatever the build holds.
        let mut lookups = Lookups::default();
        lookups.known.insert(("slate".to_owned(), Accent::American), None);
        assert!(matches!(lookups.answer("slate"), Answer::Waits));
        lookups.looked_up("slate", Accent::American, None);
        assert!(matches!(lookups.answer("slate"), Answer::Lacks));
        let entry = Entry { word: "slate".to_owned(), ..Entry::default() };
        lookups.looked_up("slate", Accent::American, Some(entry));
        assert!(matches!(lookups.answer("slate"), Answer::Has(entry) if entry.word == "slate"));
        lookups.update(Looking::Search, &mut Vec::new());
        lookups.search.as_mut().unwrap().typed = "slat".to_owned();
        lookups.matched.insert("slat".to_owned(), None);
        assert!(lookups.listed().is_none(), "it waits for the shell");
        lookups.matches_found("slat", vec![Match { word: "slate".to_owned(), meaning: String::new() }]);
        assert_eq!(lookups.listed().map(<[Match]>::len), Some(1));
    }
}
