//! Asking the assistant about a passage: a card beside the page, or under the passage in a small window.
//!
//! The author speaks first. A question goes to the shell with its passage and the section round it, and
//! nothing else of the document. What comes back is for the author alone. It changes nothing until they
//! press one of its wordings, which goes on the page signed as the assistant's, and "Put mine back" returns
//! the page to their own words.
//!
//! A thread is kept in the window for as long as its card is open, and nowhere else.

use std::fmt;
use std::ops::Range;
use std::rc::Rc;

use accesskit::Role;
use letters_assist::{Answer, Asked, LONGEST_PASSAGE, LONGEST_SECTION, Said, Trouble};
use letters_editor::{Command, Hand, Key, KeyEvent, Rewording};
use letters_model::{Anchor, Block, BlockId, BlockKind, Body, Document, Model, Pos, ReplicaId, Run, Selection};
use letters_render::{DisplayList, Item, Point, Rect};

use crate::cards;
use crate::color::{resolve, same};
use crate::element::{Cursor, Element, Paint};
use crate::icon::{self, Icon};
use crate::settings::{Section, Setting};
use crate::style::{Align, Edges, Justify, Look, Ring};
use crate::text::{TextShaper, TextStyle};
use crate::threads::FACE;
use crate::tokens::{self, Color as Ink, Rgba, Scheme};
use crate::widgets::{Button, Popover, Side, TextField};
use crate::window::Message;

/// What the assistant goes by, which is the name of the model that answers. What it said or wrote keeps the
/// name it had then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Who(&'static str);

impl Default for Who {
    fn default() -> Self {
        Self::of("")
    }
}

impl fmt::Display for Who {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.0)
    }
}

const FOR: &str = " for ";
/// Whom it writes for where the author has given no name.
const SOMEONE: &str = "someone";

fn asker(author: &str) -> &str {
    if author.trim().is_empty() { SOMEONE } else { author.trim() }
}

impl Who {
    /// What the model of this id goes by.
    pub fn of(model: &str) -> Self {
        Self(letters_assist::called(model))
    }

    /// Whose name this is, if a model goes by it.
    pub fn named(name: &str) -> Option<Self> {
        letters_assist::NAMES.into_iter().find(|known| *known == name).map(Self)
    }

    /// Who signed an edit with this name, where it was the assistant, whoever asked for it. A person may be
    /// called what a model is called.
    pub fn signs(name: &str) -> Option<Self> {
        name.split_once(FOR).and_then(|(name, _)| Self::named(name))
    }

    pub fn name(self) -> &'static str {
        self.0
    }

    /// The name its edits carry in the document's history, where `author` asked for them.
    fn signed(self, author: &str) -> String {
        format!("{self}{FOR}{}", asker(author))
    }

    fn letter(self) -> &'static str {
        &self.0[..1]
    }
}

/// Whether an edit was signed by the assistant for this author, whatever it was called.
pub(crate) fn wrote_for(name: &str, author: &str) -> bool {
    Who::signs(name).is_some() && name.split_once(FOR).is_some_and(|(_, asked)| asked == asker(author))
}

/// What its card is called among the cards beside the page. A note's id is never this.
pub(crate) const CARD: &str = "asking";

/// Clay, the assistant's own colour wherever it shows: solid, then its ink, ground, lines and tint.
pub(crate) const CLAY: Ink = same(217, 119, 87);
pub(crate) const INK: Ink = Ink { light: Rgba::new(156, 69, 39, 255), dark: Rgba::new(240, 171, 146, 255) };
pub(crate) const PRESSED: Ink = same(201, 102, 70);
pub(crate) const GROUND: Ink = Ink { light: Rgba::new(253, 243, 238, 255), dark: Rgba::new(53, 38, 31, 255) };
pub(crate) const LINE: Ink = Ink { light: Rgba::new(226, 163, 140, 255), dark: Rgba::new(143, 86, 67, 255) };
pub(crate) const SOFT: Ink = Ink { light: Rgba::new(217, 119, 87, 43), dark: Rgba::new(217, 119, 87, 61) };
/// The letter on the assistant's face, and the sign on a clay button.
const ON_FACE: Ink = same(43, 17, 8);
pub(crate) const ON_CLAY: Ink = same(255, 255, 255);

/// What can be asked with one press.
const CHIPS: [&str; 3] = ["Other words", "What does this mean?", "More concise"];
const CHIP: f32 = 26.0;
/// The room round what is on the card, between its parts, and round a wording on its button.
const PADDING: f32 = tokens::SPACE_MD;
const BETWEEN: f32 = tokens::SPACE_SM;
const CLOSE: f32 = 6.0;
const OPTION: (f32, f32) = (9.0, 7.0);
const HEAD: f32 = tokens::CONTROL_HEIGHT_SM;
const FIELD: f32 = tokens::CONTROL_HEIGHT;
/// The widest the card grows under its passage.
const WIDEST: f32 = 480.0;
/// The least that an answer is given before it scrolls.
const SHORTEST: f32 = 160.0;
/// The dots that show it is thinking: how large, how far apart, how long a round of theirs takes, and how
/// often they are drawn.
const DOT: f32 = 5.0;
pub(crate) const DOTS: f32 = 24.0;
const DOTS_WIDTH: f32 = 3.0 * DOT + 2.0 * tokens::SPACE_XS;
const ROUND_MS: u64 = 1200;
const STEP_MS: u64 = 33;

/// What the author does with the assistant's card.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    /// Opens the card on the selected passage.
    Start,
    Typed(String),
    /// Asks what was typed.
    Send,
    /// Asks something that is offered on the card.
    Chip(&'static str),
    /// Puts one of the wordings on the page.
    Use(usize),
    /// Puts the author's own words back.
    PutBack,
    /// Asks the last question again, of the passage as it reads now.
    Again,
    Close,
}

/// A stretch of one block that is asked about.
struct Part {
    /// Where it is, tied to its text.
    anchor: Anchor,
    /// The paragraph and the stretch of it, as they were when they were last asked about.
    paragraph: String,
    range: Range<usize>,
    /// What the author wrote there, with its formatting.
    own: Vec<Run>,
}

impl Part {
    /// The paragraph with `words` where the stretch was.
    fn with(&self, words: &str) -> String {
        let mut paragraph = self.paragraph.clone();
        paragraph.replace_range(self.range.clone(), words);
        paragraph
    }
}

/// How far the last question has come.
enum Turn {
    /// Nothing was asked yet.
    Blank,
    /// The shell was asked, under this number.
    Waits {
        number: u64,
        question: String,
    },
    Answered(Said),
    Failed {
        question: String,
        why: Trouble,
    },
}

/// How the passage reads against what was asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reads {
    /// As it was asked about.
    Same,
    /// As this wording.
    As(usize),
    /// Otherwise: someone edited its paragraph.
    Otherwise,
}

struct Thread {
    /// Who is asked, or was last.
    who: Who,
    parts: Vec<Part>,
    typed: String,
    earlier: Vec<Said>,
    turn: Turn,
    /// Whether what was asked about is a wording of the assistant's, which an earlier turn put there.
    put: bool,
    /// Whether the author has done nothing else since they asked, so that the keyboard stays on the card.
    waiting: bool,
    /// How many times words went on the page from here. The keyboard goes back to the page with them, for
    /// the author to write on or undo it.
    written: usize,
}

/// The assistant's card, and what is asked on it.
#[derive(Default)]
pub(crate) struct Asks {
    thread: Option<Thread>,
    /// How many questions were asked, which tells the answer that is waited for from an older one.
    asked: u64,
    /// What signs the assistant's edits in this session, for each name it wrote under.
    replicas: Vec<(Who, ReplicaId)>,
    thinking: Thinking,
    /// Whether the person asked for less motion.
    pub still: bool,
}

/// What is asked of the window.
pub(crate) enum Does {
    Nothing,
    /// Asks the shell, under this number.
    Ask(u64, Asked),
    /// Puts words on the page: the assistant's, or the author's own.
    Write(Command, By),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum By {
    Assistant(Who),
    Author,
}

impl Asks {
    pub fn open(&self) -> bool {
        self.thread.is_some()
    }

    pub fn close(&mut self) {
        self.thread = None;
    }

    /// The author turned to something else, so the card no longer takes the keyboard when it is answered.
    pub fn turned(&mut self) {
        self.thread.iter_mut().for_each(|thread| thread.waiting = false);
    }

    /// The hand `who` writes with for `author`. `id` names a new replica for it, the first time it writes in
    /// this session.
    pub fn hand(&mut self, who: Who, author: &str, id: impl FnOnce() -> String) -> Hand {
        let name = who.signed(author);
        if let Some((_, replica)) = self.replicas.iter().find(|(known, _)| *known == who) {
            return Hand { replica: *replica, name };
        }
        let replica = ReplicaId::new(&id());
        self.replicas.push((who, replica));
        Hand { replica, name }
    }

    /// Does what the card asked, but for opening it: see [`Asks::start`]. `who` is there to be asked now.
    pub fn update(&mut self, asked: Asking, model: &Model, who: Who) -> Does {
        let Some(thread) = &mut self.thread else { return Does::Nothing };
        let question = match asked {
            Asking::Start => return Does::Nothing,
            Asking::Close => {
                self.thread = None;
                return Does::Nothing;
            }
            Asking::Typed(typed) => {
                thread.typed = typed;
                return Does::Nothing;
            }
            Asking::Use(_) | Asking::PutBack => {
                let does = match asked {
                    Asking::Use(option) => thread.uses(option, model.doc()),
                    _ => thread.back(model.doc()),
                };
                if matches!(does, Does::Write(..)) {
                    (thread.waiting, thread.written) = (false, thread.written + 1);
                }
                return does;
            }
            Asking::Send => thread.typed.trim().to_owned(),
            Asking::Chip(chip) => chip.to_owned(),
            Asking::Again => match &thread.turn {
                Turn::Answered(Said { question, .. }) | Turn::Failed { question, .. } => question.clone(),
                Turn::Blank | Turn::Waits { .. } => return Does::Nothing,
            },
        };
        if question.is_empty() || matches!(thread.turn, Turn::Waits { .. }) {
            return Does::Nothing;
        }
        self.asked += 1;
        self.thinking = Thinking::default();
        thread.who = who;
        thread.ask(self.asked, question, model)
    }

    /// Opens the card on the selected passage. Returns whether there was one.
    pub fn start(&mut self, model: &Model, selection: Option<&Selection>, who: Who) -> bool {
        let parts = selection.map(|selection| parts(model, selection)).unwrap_or_default();
        if parts.is_empty() {
            return false;
        }
        let long: usize = parts.iter().map(|part| part.range.len()).sum();
        let turn = match long > LONGEST_PASSAGE {
            true => Turn::Failed { question: String::new(), why: Trouble::TooLong },
            false => Turn::Blank,
        };
        let typed = String::new();
        self.thread =
            Some(Thread { who, parts, typed, earlier: Vec::new(), turn, put: false, waiting: true, written: 0 });
        true
    }

    /// Takes the answer to the question with this number. One that is no longer waited for is let go.
    pub fn answer(&mut self, number: u64, answer: Result<Answer, Trouble>) {
        let Some(thread) = &mut self.thread else { return };
        let question = match &mut thread.turn {
            Turn::Waits { number: waits, question } if *waits == number => std::mem::take(question),
            _ => return,
        };
        thread.turn = match answer {
            Ok(mut answer) => {
                // A wording that changes nothing, or has other paragraphs than the passage, is no choice.
                let asked: Vec<&str> = thread.parts.iter().map(|part| &part.paragraph[part.range.clone()]).collect();
                answer.options.retain(|option| option.len() == asked.len() && *option != asked);
                Turn::Answered(Said { question, answer })
            }
            Err(why) => Turn::Failed { question, why },
        };
    }

    /// Brings the thread up to date with the document. One whose passage is gone goes with it.
    pub fn edited(&mut self, model: &Model) {
        let Some(thread) = &mut self.thread else { return };
        let doc = model.doc();
        if thread.reads(doc) != Reads::Otherwise {
            // It reads as it is known to, so where its words are is known too, whoever put them there.
            let ranges = thread.ranges(doc);
            for (part, range) in thread.parts.iter_mut().zip(ranges) {
                part.anchor = Anchor::range(part.anchor.block.clone(), range);
                part.anchor.pin(model);
            }
            return;
        }
        let stands = |part: &mut Part| {
            part.anchor.follow(model);
            let long = doc.block(&part.anchor.block).map(|block| block.plain_text().len());
            let range = part.anchor.range.as_ref();
            range.zip(long).is_some_and(|(range, long)| !range.is_empty() && range.end <= long)
        };
        if !thread.parts.iter_mut().all(stands) {
            self.thread = None;
        }
    }

    /// The passage as it stands on the page, to be marked there.
    pub fn passage(&self, doc: &Document) -> Vec<Selection> {
        let Some(thread) = &self.thread else { return Vec::new() };
        let ranges = thread.ranges(doc).into_iter();
        let place = |(part, range): (&Part, Range<usize>)| {
            let at = |offset| Pos::new(part.anchor.block.clone(), offset);
            Selection { anchor: at(range.start), head: at(range.end) }
        };
        thread.parts.iter().zip(ranges).map(place).collect()
    }

    /// Steps the dots. Returns when they want to be drawn next.
    pub fn animate(&mut self, now_ms: u64) -> Option<u64> {
        let waits = self.thread.as_ref().is_some_and(|thread| matches!(thread.turn, Turn::Waits { .. }));
        self.thinking.step(waits && !self.still, now_ms)
    }

    /// The card beside the page, in a page area `room` tall, and how tall it stands.
    pub fn beside(&self, doc: &Document, shaper: &dyn TextShaper, room: f32) -> Option<(Element<Message>, f32)> {
        let (inside, tall) = self.inside(doc, shaper, cards::SAID, room)?;
        let name = self.thread.as_ref()?.who.name();
        let tall = tall + 2.0 * PADDING + 2.0;
        let leaves = |event: &KeyEvent| (event.key == Key::Escape).then_some(Message::Assist(Asking::Close));
        let card = Element::column()
            .key(CARD)
            .width(cards::WIDTH)
            .height(tall)
            .padding(Edges::all(PADDING))
            .bg(GROUND)
            .fg(tokens::FG)
            .border(Edges::all(1.0), CLAY)
            .radius(tokens::RADIUS_CARD)
            .shadow(tokens::SHADOW_OVERLAY)
            .clip()
            .role(Role::Group)
            .label(name)
            .on_key(leaves)
            .child(inside);
        Some((card, tall))
    }

    /// The card to hang under the passage, where the text is `text` wide and the page area `room` tall.
    pub fn under(&self, doc: &Document, shaper: &dyn TextShaper, (text, room): (f32, f32)) -> Option<Popover<Message>> {
        let width = (text - 2.0 * PADDING - 2.0).clamp(1.0, WIDEST);
        let (inside, _) = self.inside(doc, shaper, width, room)?;
        let name = self.thread.as_ref()?.who.name();
        let card = Popover::new(inside).ground(GROUND, CLAY).label(name).max_width(width + 2.0 * PADDING + 2.0);
        // The page under it is still written on: only its own button and Escape put it away.
        let card = card.stays().open(true).on_close(Message::Assist(Asking::Close));
        // Once something was asked the keyboard may be with the page, and stays there.
        let blank = self.thread.as_ref().is_some_and(|thread| matches!(thread.turn, Turn::Blank));
        Some(if blank { card } else { card.beside() })
    }

    /// What is on the card, `width` wide, and how tall that is.
    fn inside(
        &self,
        doc: &Document,
        shaper: &dyn TextShaper,
        width: f32,
        room: f32,
    ) -> Option<(Element<Message>, f32)> {
        let thread = self.thread.as_ref()?;
        let small = TextStyle::control().size(tokens::TEXT_SM);
        let close = Button::icon_only(icon::X, "Close").subtle().small().on_press(Message::Assist(Asking::Close));
        let head = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .height(HEAD)
            .child(face(thread.who))
            .child(Element::text(thread.who.name(), small.weight(600)))
            .child(Element::text("Only you see this", small).fg(tokens::FG_MUTED))
            .child(Element::row().grow(1.0))
            .child(close);
        let set = Set { shaper, width };
        let mut parts = vec![(head, HEAD)];
        match &thread.turn {
            Turn::Blank => {
                parts.push(set.field(thread, "Ask about this passage", true));
                parts.extend(set.chips());
            }
            Turn::Waits { question, .. } => {
                parts.push(set.said(question, tokens::FG_MUTED));
                let dots = self.thinking.dots(self.still).width(width);
                // It holds the keyboard while the author waits: what they type next is not for the page.
                let dots = Element::row().key("thinking").role(Role::Status).label("Thinking").child(dots);
                parts.push((if thread.waiting { dots.takes_focus() } else { dots }, DOTS));
            }
            Turn::Answered(said) => {
                let reads = thread.reads(doc);
                parts.push(set.said(&said.question, tokens::FG_MUTED));
                parts.push(set.answer(&said.answer, reads, (room - 240.0).max(SHORTEST)));
                match reads {
                    Reads::Otherwise => {
                        parts.push(set.told("The text has changed.", ("Ask again", Asking::Again)));
                    }
                    Reads::As(_) => parts.push(set.told("On the page now.", ("Put mine back", Asking::PutBack))),
                    Reads::Same if thread.put => {
                        parts.push(set.told("On the page now.", ("Put mine back", Asking::PutBack)));
                    }
                    Reads::Same => {}
                }
                parts.push(set.field(thread, "Ask something else", thread.waiting));
            }
            Turn::Failed { question, why } => {
                if !question.is_empty() {
                    parts.push(set.said(question, tokens::FG_MUTED));
                }
                let (said, tall) = set.said(&why.to_string(), tokens::FG);
                parts.push((said.role(Role::Alert), tall));
                let does = match why {
                    Trouble::Key | Trouble::Model => {
                        Some(("Open Settings", Message::Settings(Setting::Show(Section::Assistant))))
                    }
                    Trouble::TooLong | Trouble::Declined => None,
                    _ => Some(("Try again", Message::Assist(Asking::Again))),
                };
                if let Some((says, does)) = does {
                    let button = Button::new(says).small().on_press(does);
                    parts.push((Element::row().height(HEAD).child(button), HEAD));
                }
                if *why == Trouble::Declined {
                    parts.push(set.field(thread, "Ask something else", thread.waiting));
                }
            }
        }
        let tall = parts.iter().map(|(_, tall)| tall).sum::<f32>() + BETWEEN * (parts.len() - 1) as f32;
        let inside = Element::column().gap(BETWEEN).width(width).height(tall);
        Some((inside.children(parts.into_iter().map(|(part, _)| part)), tall))
    }
}

impl Thread {
    /// How the passage reads now. The document says it, so an undo is followed as an edit is.
    fn reads(&self, doc: &Document) -> Reads {
        let now: Option<Vec<String>> =
            self.parts.iter().map(|part| doc.block(&part.anchor.block).map(Block::plain_text)).collect();
        let Some(now) = now else { return Reads::Otherwise };
        if self.parts.iter().zip(&now).all(|(part, now)| part.paragraph == *now) {
            return Reads::Same;
        }
        let Turn::Answered(said) = &self.turn else { return Reads::Otherwise };
        let on = |option: &Vec<String>| {
            self.parts.iter().zip(option).zip(&now).all(|((part, words), now)| part.with(words) == *now)
        };
        said.answer.options.iter().position(on).map_or(Reads::Otherwise, Reads::As)
    }

    /// Where each part of the passage is in its block now.
    fn ranges(&self, doc: &Document) -> Vec<Range<usize>> {
        let reads = self.reads(doc);
        let range = |(at, part): (usize, &Part)| match (reads, &self.turn) {
            (Reads::Same, _) => part.range.clone(),
            (Reads::As(option), Turn::Answered(said)) => {
                part.range.start..part.range.start + said.answer.options[option][at].len()
            }
            _ => part.anchor.range.clone().unwrap_or_default(),
        };
        self.parts.iter().enumerate().map(range).collect()
    }

    /// Takes the passage as it stands now for what is asked about.
    fn take(&mut self, model: &Model) {
        let doc = model.doc();
        let ranges = self.ranges(doc);
        for (part, range) in self.parts.iter_mut().zip(ranges) {
            let Some(block) = doc.block(&part.anchor.block) else { continue };
            (part.paragraph, part.range) = (block.plain_text(), range);
        }
    }

    fn ask(&mut self, number: u64, question: String, model: &Model) -> Does {
        // What the author wrote is what "Put mine back" returns to, however many wordings came after it.
        // Once they edited the passage themselves, that is theirs.
        match self.reads(model.doc()) {
            Reads::Same => {}
            Reads::As(_) => {
                self.put = true;
                self.take(model);
            }
            Reads::Otherwise => {
                self.put = false;
                self.take(model);
                for part in &mut self.parts {
                    let runs = model.doc().block(&part.anchor.block).map(|block| block.body.runs()).unwrap_or_default();
                    part.own = cut(runs, part.range.clone());
                }
            }
        }
        if let Turn::Answered(said) = std::mem::replace(&mut self.turn, Turn::Blank)
            && said.question != question
        {
            self.earlier.push(said);
        }
        let passage: Vec<String> =
            self.parts.iter().map(|part| part.paragraph[part.range.clone()].to_owned()).collect();
        let section = section(model.doc(), &self.parts);
        let asked = Asked { passage, section, earlier: self.earlier.clone(), question: question.clone() };
        self.turn = Turn::Waits { number, question };
        (self.typed, self.waiting) = (String::new(), true);
        Does::Ask(number, asked)
    }

    /// What puts a wording on the page.
    fn uses(&self, option: usize, doc: &Document) -> Does {
        let Turn::Answered(said) = &self.turn else { return Does::Nothing };
        let Some(words) = said.answer.options.get(option) else { return Does::Nothing };
        if self.reads(doc) == Reads::Otherwise {
            return Does::Nothing;
        }
        Does::Write(self.reworded(doc, words.iter().cloned()), By::Assistant(self.who))
    }

    fn reworded(&self, doc: &Document, words: impl Iterator<Item = String>) -> Command {
        let parts = self.parts.iter().zip(self.ranges(doc)).zip(words);
        let word = |((part, range), with): ((&Part, _), _)| Rewording { block: part.anchor.block.clone(), range, with };
        Command::Reword(parts.map(word).collect())
    }

    /// What puts the author's own words back, with their formatting. They are what is asked about from
    /// then on.
    fn back(&mut self, doc: &Document) -> Does {
        if self.reads(doc) == Reads::Otherwise {
            return Does::Nothing;
        }
        let ranges = self.ranges(doc);
        let runs = |part: &Part| doc.block(&part.anchor.block).map_or(&[][..], |block| block.body.runs());
        // Words in one format come back as words, which leaves the comments on the paragraph where they are.
        let format = |run: &Run| Run { text: String::new(), ..run.clone() };
        let plain = self.parts.iter().zip(&ranges).all(|(part, range)| {
            let there = cut(runs(part), range.clone());
            matches!((&part.own[..], &there[..]), ([own], [there]) if format(own) == format(there))
        });
        let words = |part: &Part| part.own.iter().map(|run| run.text.as_str()).collect::<String>();
        let command = if plain {
            self.reworded(doc, self.parts.iter().map(words))
        } else {
            let block = |(part, range): (&Part, Range<usize>)| {
                let block = doc.block(&part.anchor.block)?;
                let mut whole = cut(runs(part), 0..range.start);
                whole.extend(part.own.iter().cloned());
                whole.extend(cut(runs(part), range.end..usize::MAX));
                Some((block.id.clone(), Some(Box::new(Block { body: Body::Text(whole), ..block.clone() }))))
            };
            Command::UseVersions(self.parts.iter().zip(ranges).filter_map(block).collect())
        };
        self.put = false;
        for part in &mut self.parts {
            let own = words(part);
            part.paragraph = part.with(&own);
            part.range.end = part.range.start + own.len();
        }
        Does::Write(command, By::Author)
    }
}

/// The runs of a stretch of text.
fn cut(runs: &[Run], range: Range<usize>) -> Vec<Run> {
    let mut at = 0;
    let piece = |run: &Run| {
        let (start, end) = (at, at + run.text.len());
        at = end;
        let (from, to) = (range.start.max(start), range.end.min(end));
        let text = (from < to).then(|| run.text.get(from - start..to - start)).flatten()?;
        Some(Run { text: text.to_owned(), ..run.clone() })
    };
    runs.iter().filter_map(piece).collect()
}

/// The stretches of text that are selected, a block each and without the space round them. A formula is
/// none: its source is no text to be reworded.
fn parts(model: &Model, selection: &Selection) -> Vec<Part> {
    let doc = model.doc();
    let place = |pos: &Pos| doc.walk().position(|block| block.id == pos.block).map(|at| (at, pos.offset));
    let Some((anchor, head)) = place(&selection.anchor).zip(place(&selection.head)) else { return Vec::new() };
    let (start, end) = (anchor.min(head), anchor.max(head));
    let blocks = doc.walk().enumerate().skip(start.0).take(end.0 - start.0 + 1);
    let part = |(at, block): (usize, &Block)| {
        if !matches!(block.body, Body::Text(_)) || matches!(block.kind, BlockKind::Formula) {
            return None;
        }
        let paragraph = block.plain_text();
        let from = if at == start.0 { start.1 } else { 0 };
        let to = if at == end.0 { end.1 } else { paragraph.len() };
        let words = paragraph.get(from..to)?;
        let from = from + (words.len() - words.trim_start().len());
        let range = from..from + words.trim().len();
        let mut anchor = Anchor::range(block.id.clone(), range.clone());
        anchor.pin(model);
        let own = cut(block.body.runs(), range.clone());
        (!range.is_empty()).then_some(Part { anchor, paragraph, range, own })
    };
    blocks.filter_map(part).collect()
}

/// The section the passage stands in: from the heading over it to the next of the same level or a higher
/// one, a paragraph to a line. What is furthest from the passage goes first where it is too long to send.
fn section(doc: &Document, parts: &[Part]) -> String {
    let level = |block: &Block| match block.kind {
        BlockKind::Heading { level } => Some(level),
        _ => None,
    };
    let holds = |top: &Block, id: &BlockId| {
        fn within(block: &Block, id: &BlockId) -> bool {
            block.id == *id || block.body.blocks().iter().any(|part| within(part, id))
        }
        within(top, id)
    };
    let tops = &doc.blocks;
    let at = |part: Option<&Part>| part.and_then(|part| tops.iter().position(|top| holds(top, &part.anchor.block)));
    let Some((first, last)) = at(parts.first()).zip(at(parts.last())) else { return String::new() };
    let start = tops[..=first].iter().rposition(|top| level(top).is_some());
    let under = start.and_then(|start| level(&tops[start]));
    let ends = |top: &Block| level(top).is_some_and(|level| under.is_none_or(|under| level <= under));
    let end = tops[last + 1..].iter().position(ends).map_or(tops.len(), |more| last + 1 + more);

    fn lines(block: &Block, out: &mut Vec<String>) {
        if let Body::Text(_) = block.body {
            let text = block.plain_text();
            if !text.trim().is_empty() {
                let mark = if let BlockKind::Heading { level } = block.kind { usize::from(level) } else { 0 };
                let gap = if mark > 0 { " " } else { "" };
                out.push(format!("{}{gap}{text}", "#".repeat(mark)));
            }
        }
        block.body.blocks().iter().for_each(|part| lines(part, out));
    }
    let told: Vec<String> = tops[start.unwrap_or(0)..end]
        .iter()
        .map(|top| {
            let mut told = Vec::new();
            lines(top, &mut told);
            told.join("\n")
        })
        .collect();
    let (mut from, mut to) = (first - start.unwrap_or(0), last - start.unwrap_or(0) + 1);
    let mut long: usize = told[from..to].iter().map(|block| block.len() + 1).sum();
    if long > LONGEST_SECTION {
        return String::new();
    }
    // The blocks round the passage are taken in from both sides, for as long as they fit.
    let (mut up, mut down) = (true, true);
    while up || down {
        up = up && from > 0 && long + told[from - 1].len() < LONGEST_SECTION;
        if up {
            from -= 1;
            long += told[from].len() + 1;
        }
        down = down && to < told.len() && long + told[to].len() < LONGEST_SECTION;
        if down {
            long += told[to].len() + 1;
            to += 1;
        }
    }
    let told: Vec<&str> = told[from..to].iter().map(String::as_str).filter(|told| !told.is_empty()).collect();
    told.join("\n")
}

/// Sets what is on the card, and says how tall each part of it stands.
struct Set<'a> {
    shaper: &'a dyn TextShaper,
    width: f32,
}

impl Set<'_> {
    fn style() -> TextStyle {
        TextStyle::control().size(tokens::TEXT_SM).leading(1.4)
    }

    /// Lines of text, a paragraph for each line that says something.
    fn lines(&self, text: &str, width: f32) -> (Vec<Element<Message>>, f32) {
        let style = Self::style();
        let mut tall = 0.0;
        let mut lines = Vec::new();
        for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
            let height = self.shaper.shape(line, &style, Some(width)).size.height.ceil();
            tall += height + if lines.is_empty() { 0.0 } else { tokens::SPACE_XS };
            lines.push(Element::paragraph(line, style).width(width).height(height));
        }
        (lines, tall)
    }

    fn said(&self, text: &str, ink: Ink) -> (Element<Message>, f32) {
        let (lines, tall) = self.lines(text, self.width);
        let said = Element::column().gap(tokens::SPACE_XS).height(tall).fg(ink);
        (said.role(Role::Paragraph).label(text).children(lines.into_iter().map(Element::decorative)), tall)
    }

    /// The field a question is typed in, with the button that asks it.
    fn field(&self, thread: &Thread, says: &str, takes: bool) -> (Element<Message>, f32) {
        let typed = thread.typed.as_str();
        let field = TextField::new(says, typed)
            .placeholder(says)
            .on_input(|typed| Message::Assist(Asking::Typed(typed)))
            .on_submit(Message::Assist(Asking::Send))
            .on_cancel(Message::Assist(Asking::Close));
        let field = Element::from(field).key((says, thread.written)).width(self.width - FIELD - CLOSE);
        let field = if takes { field.takes_focus() } else { field };
        let send = go(icon::SEND, "Ask", Message::Assist(Asking::Send)).disabled(typed.trim().is_empty());
        (Element::row().gap(CLOSE).height(FIELD).child(field).child(send), FIELD)
    }

    /// What can be asked with one press, in as many rows as they take.
    fn chips(&self) -> Vec<(Element<Message>, f32)> {
        let style = TextStyle::control().size(tokens::TEXT_XS);
        let mut rows: Vec<(Element<Message>, f32)> = Vec::new();
        for chip in CHIPS {
            let wide = self.shaper.shape(chip, &style, None).size.width.ceil() + 22.0;
            let shown = Element::row()
                .width(wide)
                .height(CHIP)
                .align(Align::Center)
                .justify(Justify::Center)
                .radius(CHIP / 2.0)
                .bg(tokens::SURFACE)
                .fg(INK)
                .border(Edges::all(1.0), LINE)
                .hover(Look::NONE.with_border(CLAY))
                .ring(Ring::Outline(2.0))
                .role(Role::Button)
                .label(chip)
                .on_press(Message::Assist(Asking::Chip(chip)))
                .child(Element::text(chip, style));
            match rows.last_mut().filter(|(_, taken)| *taken + CLOSE + wide <= self.width) {
                Some((row, taken)) => {
                    *row = std::mem::replace(row, Element::row()).child(shown);
                    *taken += CLOSE + wide;
                }
                None => rows.push((Element::row().gap(CLOSE).height(CHIP).child(shown), wide)),
            }
        }
        rows.into_iter().map(|(row, _)| (row, CHIP)).collect()
    }

    /// What was answered, with its wordings as buttons. Taller than `most` it scrolls.
    fn answer(&self, answer: &Answer, reads: Reads, most: f32) -> (Element<Message>, f32) {
        let mut parts = Vec::new();
        if !answer.text.trim().is_empty() {
            parts.push(self.said(&answer.text, tokens::FG));
        }
        for (at, option) in answer.options.iter().enumerate() {
            let words = option.join("\n");
            let (lines, tall) = self.lines(&words, self.width - 2.0 * OPTION.0 - 2.0);
            let tall = tall + 2.0 * OPTION.1 + 2.0;
            let on = reads == Reads::As(at);
            let wording = Element::column()
                .key(("wording", at))
                .gap(tokens::SPACE_XS)
                .width(self.width)
                .height(tall)
                .padding(Edges::xy(OPTION.0, OPTION.1))
                .bg(tokens::SURFACE)
                .border(Edges::all(1.0), if on { CLAY } else { LINE })
                .radius(tokens::RADIUS_CONTROL)
                .hover(Look::NONE.with_border(CLAY))
                .ring(Ring::Outline(2.0))
                .role(Role::Button)
                .label(words)
                .description("Use this")
                .pressed(on)
                .on_press(Message::Assist(Asking::Use(at)))
                .children(lines);
            // A wording for a paragraph that reads otherwise now is still there to be read.
            let wording = match reads {
                Reads::Otherwise => wording.fg(tokens::FG_MUTED).disabled(true),
                _ if on => wording,
                _ => wording.tooltip("Use this", Side::Left),
            };
            parts.push((wording, tall));
        }
        let tall = parts.iter().map(|(_, tall)| tall).sum::<f32>() + CLOSE * parts.len().saturating_sub(1) as f32;
        let all = Element::column().gap(CLOSE).children(parts.into_iter().map(|(part, _)| part));
        if tall > most { (all.height(most).scroll(), most) } else { (all.height(tall), tall) }
    }

    /// How the page stands to the answer, with what can be done about it at the end of the line.
    fn told(&self, says: &str, (does, asks): (&str, Asking)) -> (Element<Message>, f32) {
        let style = TextStyle::control().size(tokens::TEXT_SM);
        let does = Element::row()
            .radius(tokens::RADIUS_SM)
            .ring(Ring::Outline(2.0))
            .cursor(Cursor::Pointer)
            .fg(INK)
            .role(Role::Button)
            .label(does)
            .on_press(Message::Assist(asks))
            .child(Element::text(does, style.weight(600)));
        let said = Element::text(says, style).fg(tokens::FG_MUTED).role(Role::Status).shrink();
        let row = Element::row().align(Align::Center).justify(Justify::Between).gap(tokens::SPACE_SM).height(20.0);
        (row.width(self.width).child(said).child(does), 20.0)
    }
}

/// The button that sends what was typed to the assistant.
pub(crate) fn go(sign: Icon, says: &str, asked: Message) -> Element<Message> {
    Element::row()
        .width(tokens::CONTROL_HEIGHT)
        .height(tokens::CONTROL_HEIGHT)
        .radius(tokens::RADIUS_CONTROL)
        .align(Align::Center)
        .justify(Justify::Center)
        .bg(CLAY)
        .hover(Look::bg(PRESSED))
        .ring(Ring::Outline(2.0))
        .role(Role::Button)
        .label(says)
        .on_press(asked)
        .child(Element::icon(sign, 16.0).fg(ON_CLAY))
}

/// A button in the assistant's colour that says what it does.
pub(crate) fn clay(sign: Option<Icon>, says: &str, asked: Message) -> Element<Message> {
    Element::row()
        .height(tokens::CONTROL_HEIGHT)
        .align(Align::Center)
        .justify(Justify::Center)
        .gap(tokens::SPACE_SM)
        .radius(tokens::RADIUS_CONTROL)
        .border(Edges::all(1.0), LINE)
        .fg(INK)
        .hover(Look::bg(SOFT))
        .ring(Ring::Outline(2.0))
        .role(Role::Button)
        .label(says)
        .on_press(asked)
        .children(sign.map(|sign| Element::icon(sign, 16.0)))
        .child(Element::text(says, TextStyle::control().size(tokens::TEXT_SM).weight(600)))
}

/// The assistant's face: its letter on clay.
pub(crate) fn face(who: Who) -> Element<Message> {
    let letter = Element::text(who.letter(), TextStyle::control().size(tokens::TEXT_XS).weight(600)).fg(ON_FACE);
    let face = Element::row().width(FACE).height(FACE).radius(FACE / 2.0).bg(CLAY);
    face.align(Align::Center).justify(Justify::Center).decorative().child(letter)
}

/// The assistant's face drawn on the page, `size` large, with its left edge at `at` and its middle at that
/// height.
pub(crate) fn paint_face(
    who: Who,
    at: Point,
    size: f32,
    shaper: &dyn TextShaper,
    scheme: Scheme,
    out: &mut DisplayList,
) {
    let round = Rect::new(at.x, at.y - size / 2.0, size, size);
    out.push(Item::Fill { rect: round, color: resolve(CLAY, scheme, 1.0), radius: size / 2.0 });
    let letter = shaper.shape(who.letter(), &TextStyle::control().size(size * 0.5).weight(600), None);
    let x = round.x + ((size - letter.size.width) / 2.0).round();
    letter.paint(Point { x, y: at.y - (letter.size.height / 2.0).round() }, resolve(ON_FACE, scheme, 1.0), out);
}

/// Marks the lines of the passage that is asked about, under its text.
pub(crate) fn mark(lines: &[Rect], scheme: Scheme, out: &mut DisplayList) {
    for line in lines {
        out.push(Item::Fill { rect: *line, color: resolve(SOFT, scheme, 1.0), radius: 0.0 });
        let under = Rect::new(line.x, line.y + line.height - 1.5, line.width, 1.5);
        out.push(Item::Fill { rect: under, color: resolve(CLAY, scheme, 1.0), radius: 0.0 });
    }
}

/// The dots that show the assistant is thinking.
#[derive(Default)]
pub(crate) struct Thinking {
    /// How far into a round they are, and when they began.
    round: u64,
    since: Option<u64>,
}

impl Thinking {
    /// Steps the dots while they move. Returns when they want to be drawn next.
    pub fn step(&mut self, moves: bool, now_ms: u64) -> Option<u64> {
        if !moves {
            self.since = None;
            return None;
        }
        self.round = now_ms.saturating_sub(*self.since.get_or_insert(now_ms)) % ROUND_MS;
        Some(now_ms + STEP_MS)
    }

    /// How strong what stands for a passage is drawn, which comes and goes once a round.
    pub fn pale(&self, still: bool) -> f32 {
        let part = if still { 0.0 } else { self.round as f32 / ROUND_MS as f32 };
        1.0 - 0.55 * (part * std::f32::consts::PI).sin()
    }

    /// The dots, at the left of the room they are given.
    pub fn dots(&self, still: bool) -> Element<Message> {
        let round = if still { ROUND_MS / 2 } else { self.round };
        Element::canvas(Rc::new(Dots { round })).width(DOTS_WIDTH).height(DOTS).passive().decorative()
    }
}

/// Three dots that brighten one after another.
struct Dots {
    round: u64,
}

impl Paint for Dots {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        for dot in 0..3 {
            let at = (self.round + ROUND_MS - 150 * dot) % ROUND_MS;
            // Bright for the first part of its round, and faint for the rest.
            let part = at as f32 / ROUND_MS as f32;
            let bright = if part < 0.6 { (part / 0.6 * std::f32::consts::PI).sin() } else { 0.0 };
            let x = rect.x + dot as f32 * (DOT + tokens::SPACE_XS);
            let rect = Rect::new(x, rect.y + (rect.height - DOT) / 2.0 - 2.0 * bright, DOT, DOT);
            let color = resolve(INK, scheme, 0.35 + 0.65 * bright);
            out.push(Item::Fill { rect, color, radius: DOT / 2.0 });
        }
    }
}
