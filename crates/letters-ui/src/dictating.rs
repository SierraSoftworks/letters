//! Dictation: what the person says is written at the caret as they say it.
//!
//! The shell listens, on this device, and hands over the words. They show grey until their sentence ends,
//! and stand from then on. Where the person has corrections on, a sentence that stands goes to a model that
//! may put misheard words right, and each such word is marked until its paragraph is left.
//!
//! Letters fetches the speech model only once the person says so, in a window that the microphone opens and
//! that holds the settings of dictation afterwards. The window also has a place to try it, and Look up has a
//! microphone for a word that is hard to spell: what is said there goes nowhere else.

use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use accesskit::Role;
use letters_assist::{Fix, Heard, Provider, Trouble};
use letters_editor::Rewording;
use letters_model::{Anchor, Block, Document, Model};
use letters_render::{DisplayList, Item, PathEl, Point, Rect, Size};

use crate::asking::{CLAY, INK, SOFT, Thinking};
use crate::assisting::Assistant;
use crate::color::{fade, resolve};
use crate::element::{Element, Paint};
use crate::icon::{self, Icon};
use crate::motion::{self, FRAME_MS};
use crate::opening::Request;
use crate::settings::{Corrections, NAMES, Setting, Settings, quiet, row, select, switch};
use crate::style::{Align, Edges, Justify, Look, Ring, Sides};
use crate::text::TextStyle;
use crate::tokens::{self, Color as Ink, Scheme};
use crate::widgets::{Button, Menu, MenuItem, Popover, Side};
use crate::window::Message;

/// How tall the pill is with the line round it, and how wide each of its parts.
pub(crate) const HEIGHT: f32 = 40.0;
pub(crate) const PART: f32 = 48.0;
pub(crate) const WORKS: f32 = 62.0;
const BUTTON: f32 = 44.0;
const DOT_PART: f32 = 38.0;
const BARS_PART: f32 = 62.0;
const HALT: f32 = 46.0;
/// How long the pill takes to its new width.
const STRETCH_MS: u64 = 320;

/// The dot that says it is recording, how far what goes out from it grows, and how long that takes.
const DOT: f32 = 10.0;
const GROWS: f32 = 2.3;
const PULSE_MS: u64 = 1600;
/// The bars: how wide, how far apart, and how high the quietest and the loudest stand.
const BAR: f32 = 5.0;
const BETWEEN: f32 = 4.0;
const LOW: f32 = 5.0;
const HIGH: f32 = 26.0;
/// How much of the way to where it is headed a bar goes in a sixtieth of a second, up and down.
const RISES: f32 = 0.55;
const FALLS: f32 = 0.14;
const STEP_MS: u64 = 33;
/// The ring round the microphone that shows how far a download is.
const RING: f32 = 32.0;

/// How long the key is held before letting go of it ends the dictation.
const HELD_MS: u64 = 300;
/// How long nothing more is said in Look up before the word is taken as whole.
const PAUSE_MS: u64 = 900;
/// The window that dictation is set up in.
const WIDTH: f32 = 520.0;
const MARGIN: f32 = 16.0;
/// How many names of the document go along with a sentence, and how much of its paragraph.
const MOST_NAMES: usize = 60;
const PARAGRAPH: usize = 4000;

const WINDOW: &str = "Dictation";
const SWITCH: &str = "Write by speaking";
const SWITCH_DOES: &str = "A speech model on this computer writes down what you say. No recording leaves it, and it \
                           needs no AI service.";
const NAME: &str = "Nemotron Speech Streaming";
const MADE_BY: &str = "Made by NVIDIA, for English";
const WHY: &str = "To turn what you say into text, Letters needs a speech model on this computer. That way no \
                   recording ever leaves it. Nothing is downloaded until you say so.";
const TRIAL: &str = "Exactly what the model hears, before any correction. Nothing is sent, and nothing goes into \
                     the document.";
const TEXT: TextStyle = TextStyle::control().leading(1.45);

/// A microphone of this device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Microphone {
    /// What the shell knows it by, which stays the same when it is connected again.
    pub id: String,
    pub name: String,
}

/// How a shell that can listen stands to dictation: see `Window::set_dictation`.
#[derive(Clone, Debug, PartialEq)]
pub struct Dictation {
    pub speech: Speech,
    /// How large the speech model is, in bytes.
    pub size: u64,
    /// The microphones there are, once a [`Request::Microphones`] was answered.
    pub microphones: Vec<Microphone>,
}

/// The speech model.
#[derive(Clone, Debug, PartialEq)]
pub enum Speech {
    /// It is not on this device, and why the last download of it failed, in a sentence.
    Missing {
        why: Option<String>,
    },
    /// This many bytes of it are here, and the rest takes about this long.
    Fetching {
        got: u64,
        left: Option<Duration>,
    },
    /// All of it is here, and is being checked.
    Checking,
    Ready,
}

/// What the shell hears for a [`Request::Listen`].
#[derive(Clone, Debug, PartialEq)]
pub enum Hears {
    /// The next words. A word that starts in them has its space before it.
    Words(String),
    /// The last words, after a [`Request::StopListening`] that keeps them.
    Ended(String),
    /// Nothing can be heard any longer, and why, in a sentence.
    Failed(String),
}

/// What happens to the key that dictates, which the shell tells apart from the others: the right Alt or
/// Option key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictationKey {
    Down,
    Up,
    /// Another key went down while it was held. It is then a key that types, as it is on many keyboards.
    With,
}

/// What the person does with dictation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dictating {
    /// Starts to dictate, or goes on. Without a speech model it opens the window that asks for one.
    Start,
    Mute,
    /// Ends it, and keeps what was said.
    Done,
    /// Ends it, and takes out what was said.
    Cancel,
    /// Waits no longer for the last words and for corrections.
    Halt,
    /// Opens the window with its settings, or puts it away.
    Setup,
    Close,
    Fetch,
    StopFetch,
    Remove,
    /// Starts to listen in that window, or stops.
    Try,
    /// Starts to listen for a word in Look up, or stops.
    LookUp,
    /// Puts back what was heard where this correction is, counted from the first.
    PutBack(usize),
}

fn send(asked: Dictating) -> Message {
    Message::Dictate(asked)
}

/// What is listened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum For {
    Page,
    Trial,
    LookUp,
}

/// What a dictation has put on the page.
#[derive(Default)]
pub(crate) struct Laid {
    /// What was heard of the sentence that has not ended, and where it shows.
    pub said: String,
    pub live: Option<Anchor>,
    /// The sentences that stand.
    pub stands: Vec<Anchor>,
    /// How many steps could be undone when it began, and the count of the window's edits after its last own
    /// one. `None` once anything else was edited in between.
    pub alone: Option<(usize, u64)>,
}

/// A stretch of listening.
struct Now {
    number: u64,
    whom: For,
    muted: bool,
    /// Whether the shell was told to stop, and the last words are waited for.
    ends: bool,
    laid: Laid,
    /// Since when nothing more was heard.
    since: Option<u64>,
}

/// A sentence that is being read back.
struct Waits {
    number: u64,
    at: Anchor,
    sentence: String,
}

/// A misheard word that was put right.
pub(crate) struct Fixed {
    pub at: Anchor,
    pub heard: String,
    pub meant: String,
}

/// The key that dictates, while it is down.
#[derive(Default)]
struct Held {
    since: Option<u64>,
    /// Whether it was down for long enough to listen until it is let go.
    listens: bool,
}

/// The width of the pill on its way from one to another.
struct Stretch {
    from: f32,
    to: f32,
    now: f32,
    since: Option<u64>,
}

/// Everything the window keeps of dictation.
#[derive(Default)]
pub(crate) struct Speaking {
    about: Option<Dictation>,
    now: Option<Now>,
    numbers: u64,
    waits: Vec<Waits>,
    /// Whether the person is done, and only corrections are waited for.
    reading: bool,
    fixes: Vec<Fixed>,
    /// Why the last sentence was not read back.
    unread: Option<Trouble>,
    setup: bool,
    /// Whether the microphones were asked for since the window with the settings opened.
    listed: bool,
    /// What the trial heard, and why nothing could be heard.
    tried: String,
    pub deaf: Option<String>,
    key: Option<Held>,
    /// Where the bars are and where they are headed, from 0 to 1, and when they were last moved.
    bars: [f32; 5],
    loud: [f32; 5],
    moved: Option<u64>,
    pulse: u64,
    began: Option<u64>,
    thinking: Thinking,
    stretch: Option<Stretch>,
    /// Whether what only decorates stands still.
    pub still: bool,
}

impl Speaking {
    pub fn told(&mut self, about: Option<Dictation>, requests: &mut Vec<Request>) {
        self.about = about;
        if self.about.is_none() {
            self.setup = false;
        }
        self.list(requests);
    }

    /// Whether the shell can listen at all.
    pub fn offered(&self) -> bool {
        self.about.is_some()
    }

    pub fn ready(&self) -> bool {
        self.about.as_ref().is_some_and(|about| about.speech == Speech::Ready)
    }

    pub fn setup(&self) -> bool {
        self.setup
    }

    /// Opens the window with the settings, or puts it away.
    pub fn set_up(&mut self, open: bool, requests: &mut Vec<Request>) {
        if self.setup && !open {
            if self.listens(For::Trial) {
                self.drop(false, requests);
            }
            (self.tried, self.deaf) = (String::new(), None);
        }
        (self.setup, self.listed) = (open && self.offered(), false);
        self.list(requests);
    }

    /// Asks for the microphones while the window shows them.
    fn list(&mut self, requests: &mut Vec<Request>) {
        let shows = self.about.as_ref().is_some_and(|about| !matches!(about.speech, Speech::Missing { .. }));
        if self.setup && shows && !self.listed {
            self.listed = true;
            requests.push(Request::Microphones);
        }
    }

    /// Whether it listens for this, or waits for the last words of it.
    pub fn listens(&self, whom: For) -> bool {
        self.now.as_ref().is_some_and(|now| now.whom == whom)
    }

    /// Whether the person is dictating into the page, which they may have muted.
    pub fn dictates(&self) -> bool {
        self.now.as_ref().is_some_and(|now| now.whom == For::Page && !now.ends)
    }

    /// Whether what was dictated is not all on the page yet, or still being read back.
    pub fn busy(&self) -> bool {
        self.reading || self.now.as_ref().is_some_and(|now| now.whom == For::Page && now.ends)
    }

    /// What the dictation under way has put on the page.
    pub fn laid(&mut self) -> Option<&mut Laid> {
        self.now.as_mut().filter(|now| now.whom == For::Page).map(|now| &mut now.laid)
    }

    /// Where the words show that may still change.
    pub fn live(&self) -> Option<&Anchor> {
        self.now.as_ref()?.laid.live.as_ref()
    }

    /// Starts to listen, for the page with the steps that can be undone and the edits there were.
    pub fn start(&mut self, whom: For, from: (usize, u64), microphone: Option<String>, requests: &mut Vec<Request>) {
        self.drop(false, requests);
        self.numbers += 1;
        let laid = Laid { alone: Some(from), ..Laid::default() };
        self.now = Some(Now { number: self.numbers, whom, muted: false, ends: false, laid, since: None });
        (self.loud, self.deaf, self.reading) = ([0.0; 5], None, false);
        if whom == For::Trial {
            self.tried.clear();
        }
        requests.push(Request::Listen { number: self.numbers, microphone });
    }

    pub fn mute(&mut self, muted: bool, requests: &mut Vec<Request>) {
        if let Some(now) = self.now.as_mut().filter(|now| !now.ends && now.muted != muted) {
            now.muted = muted;
            self.loud = [0.0; 5];
            requests.push(Request::Mute { number: now.number, muted });
        }
    }

    pub fn muted(&self) -> bool {
        self.now.as_ref().is_some_and(|now| now.muted)
    }

    /// Stops listening. The last words are still waited for.
    pub fn end(&mut self, requests: &mut Vec<Request>) {
        if let Some(now) = self.now.as_mut().filter(|now| !now.ends) {
            now.ends = true;
            self.loud = [0.0; 5];
            requests.push(Request::StopListening { number: now.number, keep: true });
        }
    }

    /// Stops listening at once. What has not come yet is let go, and with `reads` what is read back too.
    pub fn drop(&mut self, reads: bool, requests: &mut Vec<Request>) {
        if let Some(now) = self.now.take() {
            self.loud = [0.0; 5];
            requests.push(Request::StopListening { number: now.number, keep: false });
        }
        if reads {
            self.waits.clear();
            self.reading = false;
        }
    }

    /// Whom something is for that was heard under this number.
    pub fn whom(&self, number: u64) -> Option<For> {
        self.now.as_ref().filter(|now| now.number == number).map(|now| now.whom)
    }

    /// Notes that all was heard. What is still being read back is waited for.
    pub fn ended(&mut self) {
        let page = self.listens(For::Page);
        self.now = None;
        self.loud = [0.0; 5];
        self.reading = page && !self.waits.is_empty();
    }

    /// Takes words that are not for the page. Returns all that was said so far.
    pub fn hear(&mut self, words: &str) -> String {
        let Some(now) = &mut self.now else { return String::new() };
        now.laid.said.push_str(words);
        if !words.trim().is_empty() {
            now.since = None;
        }
        if now.whom == For::Trial {
            self.tried = now.laid.said.trim().to_owned();
        }
        now.laid.said.trim().to_owned()
    }

    pub fn sound(&mut self, loud: [f32; 5]) {
        if self.now.as_ref().is_some_and(|now| !now.muted && !now.ends) {
            self.loud = loud.map(|loud| loud.clamp(0.0, 1.0));
        }
    }

    /// Has a sentence that stands at `at` read back.
    pub fn read(&mut self, at: Anchor, heard: Heard, requests: &mut Vec<Request>) {
        self.numbers += 1;
        self.waits.push(Waits { number: self.numbers, at, sentence: heard.sentence.clone() });
        requests.push(Request::Mend { number: self.numbers, heard: Box::new(heard) });
    }

    /// Takes what came of reading a sentence back: where it stands, and what to put right in it. Nothing
    /// is put right in one that reads otherwise by now.
    pub fn mended(&mut self, number: u64, fixes: Result<Vec<Fix>, Trouble>, doc: &Document) -> Option<Mending> {
        let at = self.waits.iter().position(|waits| waits.number == number)?;
        let Waits { at, sentence, .. } = self.waits.remove(at);
        self.reading &= !self.waits.is_empty();
        self.unread = fixes.as_ref().err().copied();
        let mut fixes = fixes.ok()?;
        let range = at.range?;
        let there = doc.block(&at.block).map(Block::plain_text)?;
        fixes.retain(|fix| sentence.get(fix.at.clone()).is_some_and(|heard| heard != fix.meant));
        (!fixes.is_empty() && there.get(range.clone()) == Some(sentence.as_str())).then_some(())?;
        let (mut by, mut fixed, mut rewordings) = (0, Vec::new(), Vec::new());
        for Fix { at: within, meant } in fixes {
            let heard = &sentence[within.clone()];
            let from = range.start + within.start;
            rewordings.push(Rewording {
                block: at.block.clone(),
                range: from..range.start + within.end,
                with: meant.clone(),
            });
            // Where it stands once those before it have changed length.
            let start = from.checked_add_signed(by)?;
            let anchor = Anchor::range(at.block.clone(), start..start + meant.len());
            by += meant.len() as isize - heard.len() as isize;
            fixed.push(Fixed { at: anchor, heard: heard.to_owned(), meant });
        }
        Some(Mending { rewordings, fixed })
    }

    /// Marks what was put right.
    pub fn mark(&mut self, fixed: Vec<Fixed>, model: &Model) {
        self.fixes.extend(fixed.into_iter().map(|mut fixed| {
            fixed.at.pin(model);
            fixed
        }));
    }

    /// Takes a mark off, to put back what was heard.
    pub fn put_back(&mut self, at: usize) -> Option<Fixed> {
        (at < self.fixes.len()).then(|| self.fixes.remove(at))
    }

    /// Follows an edit to the document. A mark goes with the words it is about.
    pub fn edited(&mut self, model: &Model) {
        let laid = self.now.iter_mut().flat_map(|now| now.laid.live.iter_mut().chain(&mut now.laid.stands));
        let waits = self.waits.iter_mut().map(|waits| &mut waits.at);
        laid.chain(waits).for_each(|at| at.follow(model));
        self.fixes.retain_mut(|fixed| {
            fixed.at.follow(model);
            let text = model.doc().block(&fixed.at.block).map(Block::plain_text);
            let range = fixed.at.range.clone();
            text.zip(range).is_some_and(|(text, range)| text.get(range) == Some(fixed.meant.as_str()))
        });
    }

    /// Follows the caret. The marks go once their paragraph is left.
    pub fn moved(&mut self, to: Option<&letters_model::BlockId>) {
        self.fixes.retain(|fixed| Some(&fixed.at.block) == to);
    }

    pub fn pressed(&self) -> bool {
        self.key.is_some()
    }

    /// The key that dictates went down.
    pub fn down(&mut self) {
        self.key.get_or_insert_default();
    }

    /// The key is no longer one that dictates, or was let go. Returns whether it was down, and whether it
    /// was held for long enough to listen until now.
    pub fn up(&mut self) -> Option<bool> {
        self.key.take().map(|held| held.listens)
    }

    /// Moves what moves on. The pill is headed for the width `wide`, or does not show. Returns when it wants
    /// to go on.
    pub fn animate(&mut self, now_ms: u64, wide: Option<f32>) -> Option<u64> {
        let stretches = match (wide, &mut self.stretch) {
            (None, _) => {
                self.stretch = None;
                None
            }
            (Some(to), None) => {
                self.stretch = Some(Stretch { from: to, to, now: to, since: None });
                None
            }
            (Some(to), Some(stretch)) => {
                if to != stretch.to {
                    *stretch = Stretch { from: stretch.now, to, now: stretch.now, since: Some(now_ms) };
                }
                let gone = stretch.since.map_or(STRETCH_MS, |since| now_ms.saturating_sub(since));
                let part = if self.still { 1.0 } else { (gone as f32 / STRETCH_MS as f32).min(1.0) };
                stretch.now = stretch.from + (stretch.to - stretch.from) * motion::ease(part);
                if part >= 1.0 {
                    (stretch.now, stretch.since) = (stretch.to, None);
                }
                stretch.since.map(|_| now_ms + FRAME_MS)
            }
        };
        let frames = now_ms.saturating_sub(self.moved.unwrap_or(now_ms)) as f32 * 0.06;
        for (bar, loud) in self.bars.iter_mut().zip(self.loud) {
            let share = if loud > *bar { RISES } else { FALLS };
            *bar += (loud - *bar) * (1.0 - (1.0 - share).powf(frames));
        }
        let listening = self.now.as_ref().is_some_and(|now| !now.muted && !now.ends);
        let falls = self.bars.iter().any(|bar| *bar > 0.01);
        self.moved = (listening || falls).then_some(now_ms);
        if listening {
            self.pulse = now_ms.saturating_sub(*self.began.get_or_insert(now_ms)) % PULSE_MS;
        } else {
            self.began = None;
        }
        let moves = self.moved.map(|_| now_ms + STEP_MS);
        let thinks = self.thinking.step(self.busy() && !self.still, now_ms);
        [stretches, moves, thinks].into_iter().flatten().min()
    }

    /// Whether the key has been down for long enough to listen until it is let go, which is said once. Else
    /// when to look again.
    pub fn held(&mut self, now_ms: u64) -> Result<(), Option<u64>> {
        let Some(held) = self.key.as_mut().filter(|held| !held.listens) else { return Err(None) };
        let until = *held.since.get_or_insert(now_ms) + HELD_MS;
        if now_ms < until {
            return Err(Some(until));
        }
        held.listens = true;
        Ok(())
    }

    /// Whether the word that Look up listens for was said, or else when to look again.
    pub fn paused(&mut self, now_ms: u64) -> Result<(), Option<u64>> {
        let word = |now: &&mut Now| now.whom == For::LookUp && !now.ends && !now.laid.said.trim().is_empty();
        let Some(now) = self.now.as_mut().filter(word) else { return Err(None) };
        let until = *now.since.get_or_insert(now_ms) + PAUSE_MS;
        if now_ms < until { Err(Some(until)) } else { Ok(()) }
    }

    /// How wide the pill is where dictation has it for itself.
    pub fn wide(&self) -> Option<f32> {
        if self.dictates() {
            return Some(DOT_PART + BARS_PART + 3.0 * (1.0 + BUTTON));
        }
        self.busy().then_some(WORKS + 1.0 + HALT)
    }

    /// How wide the pill is drawn, on its way to `wide`.
    pub fn drawn(&self, wide: f32) -> f32 {
        self.stretch.as_ref().map_or(wide, |stretch| stretch.now)
    }
}

/// What to put right in a sentence, and the marks for it.
pub(crate) struct Mending {
    pub rewordings: Vec<Rewording>,
    pub fixed: Vec<Fixed>,
}

/// Where the first sentence of `said` ends, once another word follows it.
pub(crate) fn sentence(said: &str) -> Option<usize> {
    const TITLES: [&str; 14] =
        ["mr", "mrs", "ms", "dr", "prof", "st", "jr", "sr", "vs", "no", "e.g", "i.e", "etc", "approx"];
    said.char_indices().filter(|(_, c)| matches!(c, '.' | '?' | '!')).find_map(|(at, mark)| {
        let rest = said[at + 1..].trim_start_matches(['"', '\'', ')', '\u{201d}', '\u{2019}', '.', '?', '!']);
        let goes_on = rest.starts_with(char::is_whitespace) && !rest.trim().is_empty();
        let word = said[..at].rsplit(char::is_whitespace).next().unwrap_or_default().to_lowercase();
        let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
        // A letter alone is an initial, but for the one that is a word.
        let initial = word.chars().count() == 1 && word != "i" && word.chars().all(char::is_alphabetic);
        let short = mark == '.' && (initial || TITLES.contains(&word));
        (goes_on && !short).then_some(said.len() - rest.len())
    })
}

/// What was heard as it goes on after `before`: with the space that a word has, but where none belongs.
pub(crate) fn after(before: &str, said: &str) -> String {
    let joins = |c: char| !c.is_whitespace() && !matches!(c, '(' | '[' | '{' | '\u{201c}' | '\u{2018}' | '/');
    let spaced = said.starts_with(char::is_whitespace) && before.chars().next_back().is_some_and(joins);
    let words = said.trim_start();
    if spaced && !words.is_empty() { format!(" {words}") } else { words.to_owned() }
}

/// What a sentence goes to the model with that reads it back.
pub(crate) fn heard(sentence: &str, block: &Block, doc: &Document) -> Heard {
    let text = block.plain_text();
    let paragraph = if text.len() <= PARAGRAPH { text } else { sentence.to_owned() };
    Heard { sentence: sentence.to_owned(), paragraph, names: names(doc) }
}

/// The names in a document: words that are capitalised where no sentence starts, with those beside them.
fn names(doc: &Document) -> Vec<String> {
    fn walk(block: &Block, found: &mut Vec<String>) {
        let text = block.plain_text();
        let mut name: Vec<&str> = Vec::new();
        let mut starts = true;
        for word in text.split_whitespace() {
            let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
            let bare = bare.strip_suffix("\u{2019}s").or_else(|| bare.strip_suffix("'s")).unwrap_or(bare);
            let capital = bare.chars().next().is_some_and(char::is_uppercase) && bare.chars().count() > 1;
            if capital && (!starts || !name.is_empty()) {
                name.push(bare);
            } else {
                found.extend((!name.is_empty()).then(|| name.join(" ")));
                name.clear();
            }
            let stops = word.ends_with(['.', '?', '!', ':', ',', ';', ')']);
            if stops {
                found.extend((!name.is_empty()).then(|| name.join(" ")));
                name.clear();
            }
            starts = word.ends_with(['.', '?', '!', ':']);
        }
        found.extend((!name.is_empty()).then(|| name.join(" ")));
        block.body.blocks().iter().for_each(|part| walk(part, found));
    }
    let mut found = Vec::new();
    doc.blocks.iter().for_each(|block| walk(block, &mut found));
    let mut names: Vec<String> = Vec::new();
    for name in found {
        if names.len() < MOST_NAMES && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// A word that was said to be looked up, without what the model puts round a sentence.
pub(crate) fn word(said: &str) -> String {
    let word = said.trim().trim_end_matches(['.', '?', '!', ',']);
    let mut letters = word.chars();
    let first = letters.next().map(|first| first.to_lowercase().collect::<String>()).unwrap_or_default();
    // One that is all capitals was spelt out.
    if letters.clone().any(char::is_uppercase) { word.to_owned() } else { first + letters.as_str() }
}

/// The pill.
impl Speaking {
    /// The part of the pill that starts to dictate. `alone` is whether it is all of the pill, and `key` how
    /// the key that dictates is called.
    pub fn microphone(&self, alone: bool, key: &str) -> Element<Message> {
        let says = match self.about.as_ref().map(|about| &about.speech) {
            Some(Speech::Fetching { got, .. }) => format!("Downloading the speech model, {}%", self.percent(*got)),
            Some(Speech::Checking) => "Checking the speech model".to_owned(),
            _ => format!("Press {key} to dictate\nRight-click to configure dictation"),
        };
        let part = part(icon::MIC, "Dictate", send(Dictating::Start), PART)
            .fg(INK)
            .on_menu(|_| send(Dictating::Setup))
            .description(says.replace('\n', ". "))
            .expanded(self.setup);
        let part = if alone { part } else { part.square(Sides::RIGHT) };
        let part = if self.setup { part.bg(SOFT).hover(Look::bg(SOFT)) } else { part.tooltip(says, Side::Top) };
        let part = part.key("dictate");
        let got = self.about.as_ref().and_then(|about| match about.speech {
            Speech::Fetching { got, .. } => Some(got as f32 / about.size.max(1) as f32),
            Speech::Checking => Some(1.0),
            _ => None,
        });
        let ring = got.map(|part| {
            let ring = Element::canvas(Rc::new(Circle { part })).width(RING).height(RING).passive().decorative();
            let place = Element::row().overlay().hollow().width(PART).height(HEIGHT - 2.0);
            place.align(Align::Center).justify(Justify::Center).child(ring)
        });
        part.children(ring)
    }

    /// What the pill holds while the person dictates, or while what they said is being finished.
    pub fn parts(&self, key: &str) -> Option<Vec<Element<Message>>> {
        if self.dictates() {
            let muted = self.muted();
            let dot = self.dot(muted).label(if muted { "Muted" } else { "Recording" });
            let dot = Element::row()
                .key("recording")
                .width(DOT_PART)
                .height(HEIGHT - 2.0)
                .padding(Edges::left(8.0))
                .align(Align::Center)
                .justify(Justify::Center)
                .child(dot);
            let bars = Element::row().width(BARS_PART).height(HEIGHT - 2.0).align(Align::Center);
            let bars = bars.justify(Justify::Center).child(self.bars(muted));
            let mute = part(if muted { icon::MIC_OFF } else { icon::MIC }, "Mute", send(Dictating::Mute), BUTTON);
            let mute = mute.fg(tokens::FG_MUTED).pressed(muted).square(BOTH).on_menu(|_| send(Dictating::Setup));
            let mute = mute.tooltip(if muted { "Unmute" } else { "Mute" }, Side::Top);
            let says = "Cancel, and take out what was dictated";
            let cancel = part(icon::X, "Cancel dictation", send(Dictating::Cancel), BUTTON).fg(tokens::DANGER);
            let cancel = cancel.square(BOTH).tooltip(says, Side::Top);
            let done = part(icon::CHECK, "Finish dictation", send(Dictating::Done), BUTTON).fg(tokens::OK);
            let done = done.square(Sides::LEFT).tooltip(format!("Done ({key})"), Side::Top);
            return Some(vec![dot, bars, line(), mute, line(), cancel, line(), done]);
        }
        self.busy().then(|| {
            let says = "Finishing what you dictated";
            let dots = Element::row().key("reading").width(WORKS).height(HEIGHT - 2.0).align(Align::Center);
            let dots = dots.justify(Justify::Center).role(Role::Status).label(says);
            let stop = part(icon::SQUARE, "Stop", send(Dictating::Halt), HALT).fg(tokens::FG_MUTED);
            let stop = stop.square(Sides::LEFT).tooltip("Stop", Side::Top);
            vec![dots.child(self.thinking.dots(self.still)), line(), stop]
        })
    }

    fn dot(&self, muted: bool) -> Element<Message> {
        let pulse = if self.still { 0.0 } else { self.pulse as f32 / PULSE_MS as f32 };
        let dot = Element::canvas(Rc::new(Dot { pulse, muted })).width(DOT * GROWS).height(DOT * GROWS);
        dot.passive().role(Role::Image)
    }

    fn bars(&self, muted: bool) -> Element<Message> {
        let wide = 5.0 * BAR + 4.0 * BETWEEN;
        let bars = Element::canvas(Rc::new(Bars { loud: self.bars, muted })).width(wide).height(HIGH);
        bars.passive().decorative()
    }

    fn percent(&self, got: u64) -> u64 {
        got * 100 / self.about.as_ref().map_or(1, |about| about.size.max(1))
    }

    /// The button in Look up that listens for a word, with what shows while it does.
    pub fn look_up(&self) -> Vec<Element<Message>> {
        let listens = self.listens(For::LookUp);
        let says = if listens { "Stop listening" } else { "Say a word" };
        let button = Button::icon_only(icon::MIC, says).subtle().small().pressed(listens);
        let button = Element::from(button.on_press(send(Dictating::LookUp))).tooltip(says, Side::Bottom);
        let live = listens.then(|| [self.dot(false).label("Recording"), self.bars(false)]);
        live.into_iter().flatten().chain([button]).collect()
    }
}

const BOTH: Sides = Sides { left: true, right: true, ..Sides::NONE };

/// A part of the pill that is pressed.
pub(crate) fn part(icon: Icon, says: &str, asked: Message, wide: f32) -> Element<Message> {
    Element::row()
        .width(wide)
        .height(HEIGHT - 2.0)
        .align(Align::Center)
        .justify(Justify::Center)
        .radius(HEIGHT / 2.0)
        .hover(Look::bg(tokens::NEUTRAL_SOFT))
        .ring(Ring::Outline(-3.0))
        .role(Role::Button)
        .label(says)
        .on_press(asked)
        .child(Element::icon(icon, 18.0))
}

/// The line between two parts of the pill.
pub(crate) fn line() -> Element<Message> {
    Element::row().width(1.0).height(HEIGHT - 2.0).bg(tokens::LINE)
}

/// The window that dictation is set up in.
impl Speaking {
    /// The window, to hang from the pill in a page area `room` wide. `mender` is the assistant, if it can put
    /// right what was misheard, and whether it may be asked about this document.
    pub fn view(&self, settings: &Settings, mender: Option<(&Assistant, bool)>, room: f32) -> Option<Popover<Message>> {
        let about = self.about.as_ref().filter(|_| self.setup)?;
        let width = WIDTH.min(room - 2.0 * MARGIN).max(0.0);
        let inside = width - 2.0 * tokens::SPACE_XL;
        let missing = matches!(about.speech, Speech::Missing { .. });
        let title = if missing { "Set up dictation" } else { WINDOW };
        let close = Button::icon_only(icon::X, "Close").subtle().small().on_press(send(Dictating::Close));
        let head = Element::row()
            .align(Align::Center)
            .child(Element::text(title, TextStyle::title().size(tokens::TEXT_LG)).role(Role::Heading).grow(1.0))
            .child(close);
        let body = match &about.speech {
            Speech::Missing { why } => ask(about.size, why.as_deref()),
            _ => self.choices(about, settings, mender, inside - NAMES - tokens::SPACE_LG),
        };
        let content = Element::column()
            .width(width)
            .padding(Edges::xy(tokens::SPACE_XL, tokens::SPACE_LG))
            .gap(tokens::SPACE_SM)
            .child(head)
            .child(body);
        let window = Popover::new(content).flush().label(title).side(Side::Top).align(Align::Center);
        Some(window.gap(12.0).max_width(width + 2.0).open(true).on_close(send(Dictating::Close)))
    }

    fn choices(
        &self,
        about: &Dictation,
        settings: &Settings,
        mender: Option<(&Assistant, bool)>,
        width: f32,
    ) -> Element<Message> {
        let ready = about.speech == Speech::Ready;
        let model = match about.speech {
            Speech::Ready | Speech::Missing { .. } => {
                let remove = Button::new("Remove").on_press(send(Dictating::Remove));
                let name = Element::paragraph(NAME, TextStyle::control()).shrink().grow(1.0);
                let control = Element::row().width(width).align(Align::Center).gap(tokens::SPACE_MD);
                let control = control.child(name).child(remove);
                let on = format!(
                    "{MADE_BY}. It takes {} here, and no recording leaves this computer.",
                    gigabytes(about.size)
                );
                row("Speech model", control, Some(&on))
            }
            Speech::Fetching { got, left } => {
                let share = got as f32 / about.size.max(1) as f32;
                let left = left.map(|left| format!(", about {} left", about_time(left))).unwrap_or_default();
                let says = format!(
                    "{} of {} MB{left}. You can close this and write on: the microphone shows progress.",
                    got / 1_000_000,
                    about.size.div_ceil(1_000_000),
                );
                row("Speech model", fetching(share), Some(&says))
            }
            Speech::Checking => row("Speech model", fetching(1.0), Some("Checking the file.")),
        };
        let microphone = microphone(about, settings, width);
        let deaf = self.deaf.as_deref().map(|why| alarm(why).padding(Edges::left(NAMES + tokens::SPACE_LG)));
        let corrections = mender.map(|(assistant, here)| self.corrections(settings, assistant, here, width));
        let trial = row("Try it", self.trial(ready, width), Some(TRIAL));
        let carries = self.dictates();
        let start = Button::new(if carries { "Carry on dictating" } else { "Start dictating" });
        let start = start.icon(icon::MIC).primary().disabled(!ready || self.busy()).on_press(send(Dictating::Start));
        Element::column()
            .gap(tokens::SPACE_MD)
            .child(model)
            .child(microphone)
            .children(deaf)
            .children(corrections)
            .child(trial)
            .child(Element::row().justify(Justify::End).child(start))
    }

    /// What reads back what was heard.
    fn corrections(&self, settings: &Settings, assistant: &Assistant, here: bool, width: f32) -> Element<Message> {
        let models = assistant.models.as_slice();
        let named = |id: Option<&str>| {
            let model = match id {
                Some(id) => models.iter().find(|model| model.id == id),
                None => letters_assist::usual(models),
            };
            model.map(|model| format!(" ({})", model.name)).unwrap_or_default()
        };
        let quick = settings.service.quick().map(|(class, _)| {
            let now = letters_assist::quick(models).map(|model| format!(" (now {})", model.name));
            (Corrections::Quick, format!("Most recent {class}{}", now.unwrap_or_default()))
        });
        let same = (Corrections::Assistant, format!("Same as the assistant{}", named(settings.model.as_deref())));
        let none = (Corrections::Off, "None (keep what was heard)".to_owned());
        let offers: Vec<(Corrections, String)> = [none].into_iter().chain(quick).chain([same]).collect();
        // A service without a quick class has its usual model do it.
        let chosen = offers.iter().find(|(offer, _)| *offer == settings.corrections).or(offers.last());
        let says = chosen.map(|(_, says)| says.clone()).unwrap_or_default();
        let menu = offers.iter().fold(Menu::new(), |menu, (offer, says)| {
            let on = chosen.is_some_and(|(chosen, _)| chosen == offer);
            let pick = Message::Settings(Setting::Corrections(*offer));
            menu.item(MenuItem::new(says.as_str()).checked(on).on_select(pick))
        });
        let help = match (settings.corrections, settings.service) {
            (corrections, _) if corrections != Corrections::Off && !here => {
                "The writing assistant is off in this document, so what you say here stays as it was heard.".to_owned()
            }
            (Corrections::Off, _) => {
                "What you say stays exactly as it was heard, and nothing leaves this computer.".to_owned()
            }
            (_, Provider::LmStudio) => {
                "LM Studio on this computer fixes misheard words. Nothing you say leaves it.".to_owned()
            }
            (_, service) => {
                let to = if service == Provider::Other { "your AI service" } else { service.name() };
                format!("The text of each sentence goes to {to} to fix misheard words. The sound never does.")
            }
        };
        let control = row("Corrections", select("Corrections", says, menu, width), Some(&help));
        let unread = self.unread.filter(|_| settings.corrections != Corrections::Off);
        let unread = unread.map(|why| alarm(&format!("The last sentence was not checked. {why}")));
        let unread = unread.map(|why| why.padding(Edges::left(NAMES + tokens::SPACE_LG)));
        Element::column().gap(tokens::SPACE_XS).child(control).children(unread)
    }

    /// A box that shows what the model hears.
    fn trial(&self, ready: bool, width: f32) -> Element<Message> {
        let listens = self.listens(For::Trial);
        let dictates = self.dictates() || self.busy();
        let (icon, says) = match (listens, self.tried.is_empty()) {
            (true, _) => (icon::SQUARE, "Stop"),
            (false, true) => (icon::MIC, "Try it"),
            (false, false) => (icon::MIC, "Try again"),
        };
        let button = Button::new(says).icon(icon).disabled(!ready || dictates).on_press(send(Dictating::Try));
        let hint = match () {
            () if !ready => "After the download.",
            () if dictates => "Finish dictating first.",
            () if listens => "Listening",
            () => "Say a sentence.",
        };
        let line = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_MD)
            .child(button)
            .child(Element::text(hint, TEXT).fg(tokens::FG_MUTED).shrink().grow(1.0))
            .children(listens.then(|| self.dot(false).label("Recording")))
            .child(self.bars(!listens));
        let heard = (!self.tried.is_empty()).then(|| {
            let said = Element::paragraph(self.tried.as_str(), TEXT).shrink();
            said.role(Role::Status).label(format!("Heard: {}", self.tried))
        });
        Element::column()
            .width(width)
            .gap(tokens::SPACE_SM)
            .padding(Edges::all(tokens::SPACE_MD - 1.0))
            .border(Edges::all(1.0), tokens::LINE)
            .radius(tokens::RADIUS_CONTROL)
            .bg(tokens::BG)
            // The window stands on its lower edge, so the button stays put while the text above it grows.
            .children(heard)
            .child(line)
    }

    /// The part of the settings that turns dictation on, if the shell can listen, and then leads to this window.
    /// That opens over the page, so only where `shows` says there is one.
    pub fn section(&self, settings: &Settings, shows: bool) -> Option<Element<Message>> {
        let about = self.about.as_ref()?;
        let on = settings.dictation;
        let switch = switch(WINDOW, SWITCH, SWITCH_DOES, on, Setting::Dictates(!on));
        let (says, leads) = match &about.speech {
            Speech::Missing { .. } => ("Not set up. Letters asks before it downloads the model.".to_owned(), "Set up"),
            Speech::Fetching { got, .. } => (format!("Downloading the speech model, {}%.", self.percent(*got)), "Show"),
            Speech::Checking => ("Checking the speech model.".to_owned(), "Show"),
            Speech::Ready => (format!("English. Microphone: {}.", chosen(about, settings)), "Change"),
        };
        let button = Button::new(leads).disabled(!shows).on_press(Message::Settings(Setting::Dictation));
        let button = Element::from(button).label(format!("{leads}: dictation"));
        let says = Element::paragraph(says, TextStyle::control().leading(1.45)).fg(tokens::FG_MUTED).shrink();
        let says = Element::column().grow(1.0).shrink().padding(Edges::top(6.0)).child(says);
        let leads = on.then(|| row("", Element::row().gap(tokens::SPACE_MD).child(says).child(button), None));
        Some(Element::column().gap(tokens::SPACE_SM).child(switch).children(leads))
    }
}

/// What asks for the speech model, with all there is to know of it.
fn ask(size: u64, why: Option<&str>) -> Element<Message> {
    let fact = |name: &str, says: &str, more: Option<&str>| {
        let name = Element::row().width(NAMES).child(Element::text(name, TEXT.weight(500)));
        let says = Element::column().grow(1.0).shrink().child(Element::paragraph(says, TEXT).shrink());
        let says = says.children(more.map(|more| Element::paragraph(more, TEXT).fg(tokens::FG_MUTED).shrink()));
        Element::row().align(Align::Start).gap(tokens::SPACE_LG).child(name).child(says)
    };
    let facts = Element::column()
        .gap(tokens::SPACE_SM)
        .padding(Edges::xy(tokens::SPACE_LG, tokens::SPACE_MD))
        .radius(tokens::RADIUS_CARD)
        .bg(tokens::TONE_1)
        .child(fact("Model", NAME, Some(MADE_BY)))
        .child(fact("Size", &format!("{}, downloaded once", gigabytes(size)), None))
        .child(fact("From", "The speech model releases of Sierra Softworks on github.com", None))
        .child(fact("Kept", "On this computer. You can remove it here.", None));
    let get = Button::new(if why.is_some() { "Try again" } else { "Download" });
    let get = get.icon(icon::DOWNLOAD).primary().on_press(send(Dictating::Fetch));
    let ends = Element::row()
        .gap(tokens::SPACE_SM)
        .justify(Justify::End)
        .child(Button::new("Not now").on_press(send(Dictating::Close)))
        .child(get);
    let says = Element::paragraph(WHY, TEXT).shrink();
    Element::column().gap(14.0).child(says).child(facts).children(why.map(alarm)).child(ends)
}

/// Why something did not work.
fn alarm(why: &str) -> Element<Message> {
    let says = Element::paragraph(why, quiet()).fg(tokens::DANGER).shrink();
    Element::column().shrink().role(Role::Alert).label(why).child(says)
}

/// How far a download is, and the button that stops it.
fn fetching(share: f32) -> Element<Message> {
    let track = Element::canvas(Rc::new(Track { share })).height(TRACK).grow(1.0);
    let track = track.passive().role(Role::ProgressIndicator).label("Downloading the speech model");
    let track = track.description(format!("{}%", (share * 100.0) as u32));
    let stop = Button::new("Cancel").on_press(send(Dictating::StopFetch));
    Element::row().align(Align::Center).gap(tokens::SPACE_MD).height(tokens::CONTROL_HEIGHT).child(track).child(stop)
}

const SYSTEM: &str = "System default";

fn chosen(about: &Dictation, settings: &Settings) -> String {
    let Some(id) = &settings.microphone else { return SYSTEM.to_owned() };
    let known = about.microphones.iter().find(|microphone| microphone.id == *id);
    // The names are only asked for once the window shows them.
    let gone = if about.microphones.is_empty() { "Your own choice of microphone" } else { "Not connected" };
    known.map_or(gone, |microphone| &microphone.name).to_owned()
}

fn microphone(about: &Dictation, settings: &Settings, width: f32) -> Element<Message> {
    let picked = settings.microphone.as_deref();
    let pick = |id: Option<&str>| Message::Settings(Setting::Microphone(id.map(str::to_owned)));
    let menu = Menu::new().item(MenuItem::new(SYSTEM).checked(picked.is_none()).on_select(pick(None)));
    let menu = about.microphones.iter().fold(menu, |menu, Microphone { id, name }| {
        let id = Some(id.as_str());
        menu.item(MenuItem::new(name.as_str()).checked(picked == id).on_select(pick(id)))
    });
    row("Microphone", select("Microphone", chosen(about, settings), menu, width), None)
}

fn gigabytes(size: u64) -> String {
    format!("{:.1} GB", size as f64 / 1e9)
}

/// A time that is left, as roughly as it is known.
fn about_time(left: Duration) -> String {
    match left.as_secs() {
        seconds @ 0..50 => format!("{} seconds", seconds.div_ceil(5).max(1) * 5),
        50..90 => "a minute".to_owned(),
        seconds => format!("{} minutes", (seconds + 30) / 60),
    }
}

/// The marks on the page.
impl Speaking {
    /// What marks the words that were put right, over a page area of `room`. `lines` gives where a stretch
    /// of the page shows.
    pub fn marks(&self, room: Size, lines: impl Fn(&Anchor) -> Vec<Rect>) -> Vec<Element<Message>> {
        let mark = |(n, fixed): (usize, &Fixed)| {
            let shown: Vec<Rect> = lines(&fixed.at);
            let says = format!("Heard: {}. Press to put it back.", fixed.heard);
            shown.into_iter().enumerate().map(move |(line, rect)| {
                let mark = Element::row()
                    .width(rect.width)
                    .height(rect.height)
                    .radius(2.0)
                    .ring(Ring::Outline(1.0))
                    .role(Role::Button)
                    .label(says.as_str())
                    .tooltip(says.as_str(), Side::Top)
                    .on_press(send(Dictating::PutBack(n)))
                    .child(
                        Element::canvas(Rc::new(Corrected))
                            .width(rect.width)
                            .height(rect.height)
                            .passive()
                            .decorative(),
                    );
                Element::column()
                    .overlay()
                    .hollow()
                    .key(("corrected", n, line))
                    .width(room.width)
                    .height(room.height)
                    .align(Align::Start)
                    .padding(Edges { left: rect.x, top: rect.y.max(0.0), ..Edges::ZERO })
                    .lifted((-rect.y).max(0.0))
                    .child(mark)
            })
        };
        self.fixes.iter().enumerate().flat_map(mark).collect()
    }
}

/// The ground and the dotted line of a word that was put right.
struct Corrected;

impl Paint for Corrected {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        const DOTS: f32 = 2.0;
        out.push(Item::Fill { rect, color: resolve(SOFT, scheme, 1.0), radius: 2.0 });
        let color = resolve(CLAY, scheme, 1.0);
        let many = ((rect.width + DOTS) / (2.0 * DOTS)).floor().max(1.0) as usize;
        for dot in 0..many {
            let at = Rect::new(rect.x + dot as f32 * 2.0 * DOTS, rect.y + rect.height - DOTS, DOTS, DOTS);
            out.push(Item::Fill { rect: at, color, radius: DOTS / 2.0 });
        }
    }
}

/// How much of the page's own colour lies over the words that may still change, to grey them.
pub(crate) const VEIL: f32 = 0.5;

const TRACK: f32 = 6.0;

struct Track {
    share: f32,
}

impl Paint for Track {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        let mut fill = |rect: Rect, ink: Ink| {
            out.push(Item::Fill { rect, color: resolve(ink, scheme, 1.0), radius: TRACK / 2.0 });
        };
        fill(rect, tokens::NEUTRAL_SOFT);
        if self.share > 0.0 {
            let width = (rect.width * self.share.min(1.0)).max(TRACK);
            fill(Rect { width, ..rect }, CLAY);
        }
    }
}

struct Circle {
    part: f32,
}

impl Paint for Circle {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        const STROKE: f32 = 2.2;
        const STEPS: usize = 72;
        let radius = (RING - STROKE) / 2.0;
        let origin = Point { x: rect.x + rect.width / 2.0, y: rect.y + rect.height / 2.0 };
        let mut arc = |part: f32, ink: Ink| {
            let steps = ((STEPS as f32 * part).ceil() as usize).max(1);
            let at = |step: usize| {
                let turn = part * step as f32 / steps as f32 * std::f32::consts::TAU;
                Point { x: radius * turn.sin(), y: -radius * turn.cos() }
            };
            let path: Vec<PathEl> = (0..=steps)
                .map(|step| if step == 0 { PathEl::MoveTo(at(0)) } else { PathEl::LineTo(at(step)) })
                .collect();
            let color = resolve(ink, scheme, 1.0);
            out.push(Item::Path { origin, scale: 1.0, path: path.into(), color, stroke: Some(STROKE) });
        };
        arc(1.0, tokens::LINE);
        if self.part > 0.0 {
            arc(self.part.min(1.0), CLAY);
        }
    }
}

struct Dot {
    /// How far what goes out from it is on its way.
    pulse: f32,
    muted: bool,
}

impl Paint for Dot {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        let around =
            |size: f32| Rect::new(rect.x + (rect.width - size) / 2.0, rect.y + (rect.height - size) / 2.0, size, size);
        if self.muted {
            let color = resolve(tokens::FG_SUBTLE, scheme, 1.0);
            out.push(Item::Stroke { rect: around(DOT), color, width: 2.0, radius: DOT / 2.0 });
            return;
        }
        // It rests for the last fifth of its time.
        let part = motion::ease((self.pulse / 0.8).min(1.0));
        if self.pulse > 0.0 && part < 1.0 {
            let size = DOT * (1.0 + (GROWS - 1.0) * part);
            let color = resolve(tokens::DANGER, scheme, 0.6 * (1.0 - part));
            out.push(Item::Fill { rect: around(size), color, radius: size / 2.0 });
        }
        out.push(Item::Fill { rect: around(DOT), color: resolve(tokens::DANGER, scheme, 1.0), radius: DOT / 2.0 });
    }
}

struct Bars {
    loud: [f32; 5],
    muted: bool,
}

impl Paint for Bars {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        let color = resolve(if self.muted { fade(tokens::FG_SUBTLE, 0.7) } else { CLAY }, scheme, 1.0);
        for (n, loud) in self.loud.into_iter().enumerate() {
            let height = LOW + (HIGH - LOW) * if self.muted { 0.0 } else { loud };
            let y = rect.y + (rect.height - height) / 2.0;
            let rect = Rect::new(rect.x + n as f32 * (BAR + BETWEEN), y, BAR, height);
            out.push(Item::Fill { rect, color, radius: BAR / 2.0 });
        }
    }
}

/// Which stretch of a block an anchor covers.
pub(crate) fn stretch(at: &Anchor) -> Option<(letters_model::BlockId, Range<usize>)> {
    Some((at.block.clone(), at.range.clone()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sentence_ends_once_another_word_follows_it() {
        let cases = [
            ("The roof leaks", None),
            ("The roof leaks.", None),
            ("The roof leaks. ", None),
            ("The roof leaks. We", Some("The roof leaks.")),
            ("Does it leak? Yes", Some("Does it leak?")),
            ("He said \u{201c}stop.\u{201d} Then", Some("He said \u{201c}stop.\u{201d}")),
            ("It costs 3.5 pounds in all", None),
            ("Ask Mr. Pryce about it. He", Some("Ask Mr. Pryce about it.")),
            ("Ask J. Pryce", None),
            ("It was I. We", Some("It was I.")),
            ("Tools, e.g. a hammer", None),
            ("Wait... what", Some("Wait...")),
        ];
        for (said, ends) in cases {
            assert_eq!(sentence(said).map(|end| &said[..end]), ends, "{said}");
        }
    }

    #[test]
    fn what_was_heard_has_a_space_only_where_one_belongs() {
        let cases = [
            ("", " The", "The"),
            ("the", " roof", " roof"),
            ("the ", " roof", "roof"),
            ("(", " see", "see"),
            ("ro", "of", "of"),
            ("Done.", " Next", " Next"),
        ];
        for (before, said, stands) in cases {
            assert_eq!(after(before, said), stands, "{said:?} after {before:?}");
        }
    }

    #[test]
    fn a_word_to_look_up_has_no_full_stop_and_no_capital_of_a_sentence() {
        for (said, looked) in [(" Ubiquitous.", "ubiquitous"), ("NATO.", "NATO"), (" ", ""), ("Is it?", "is it")] {
            assert_eq!(word(said), looked, "{said}");
        }
    }

    #[test]
    fn the_names_of_a_document_are_its_capitals_within_sentences() {
        let mut ids = 0..;
        let mut new_id = || ids.next().map(|id: u32| format!("b{id}")).unwrap_or_default();
        let (doc, _) = letters_convert::from_markdown(
            "We asked Pryce and Daughters for a quote. They said that Anwen Pryce's van comes on Tuesday.\n\n\
             Nobody told Anwen Pryce.",
            &mut new_id,
        );
        let names = names(&doc);
        for name in ["Pryce", "Daughters", "Anwen Pryce", "Tuesday"] {
            assert!(names.iter().any(|known| known == name), "{name} in {names:?}");
        }
        assert!(!names.iter().any(|name| name == "They" || name == "Nobody"), "{names:?}");
    }
}
