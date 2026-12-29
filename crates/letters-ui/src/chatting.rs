//! A chat with the assistant about the document: the pill that opens it, the panel it is held in, and the
//! changes that come with its replies.
//!
//! The author speaks first: the document goes to the shell when they send something, and at no other time.
//! A change waits until they approve it, or goes straight onto the page where they chose that. Either way it
//! shows in the before and after view (`review.rs`), one after the other, and can be had back.
//!
//! A change knows the blocks the author wrote and those of the assistant. Which of the two the page has is
//! read from the document, so an undo is followed as an edit is.
//!
//! Chats are kept in the window for as long as the document is open, and nowhere else.

use std::collections::{BTreeSet, HashSet};
use std::ops::Range;

use accesskit::Role;
use letters_assist::{self as assist, Read, Reply, Talk, Trouble};
use letters_editor::{Key, KeyEvent, Revised};
use letters_model::{Block, BlockId, Document, Selection};
use letters_render::Size;

use crate::asking::{self, By, CLAY, GROUND, INK, LINE, SOFT, Thinking, Who};
use crate::comment::{Writing, Written};
use crate::dictating::{HEIGHT, PART, WORKS, line, part};
use crate::element::{Cursor, Element};
use crate::icon;
use crate::opening;
use crate::prompting::Prompting;
use crate::review::{self, Reviewing, Suggested};
use crate::revising;
use crate::settings::{Section, Setting};
use crate::style::{Align, Edges, Justify, Look, Ring, Sides};
use crate::text::TextStyle;
use crate::tokens;
use crate::widgets::switch::track;
use crate::widgets::{Button, Popover, Side, SidePanel, banner, side_panel};
use crate::window::Message;

/// How far the pill keeps from the bottom of the page area.
const INSET: f32 = tokens::SPACE_XL;
/// What the pill takes of the foot of the page area, which the line that is written keeps clear of.
pub(crate) const CLEAR: f32 = INSET + HEIGHT + tokens::SPACE_SM;
/// How much of the pill shows while the author types, and how long after the last key it comes back.
const QUIET: f32 = 0.4;
const QUIET_MS: u64 = 1500;

/// In a window narrower than this the panel lies over the page.
pub(crate) const NARROW: f32 = 1000.0;
/// The switch that lets changes go straight onto the page.
const AUTO: &str = "Auto-Approve";
/// The room beside the text of the composer, between its frame and its edges.
const ROOM: (f32, f32) = (12.0, 10.0);
/// The least that the composer has for its text, and the most before it scrolls.
const SHORTEST: f32 = 38.0;
const TALLEST: f32 = 200.0;
/// How wide the text in the composer is set.
pub(crate) const TYPED: f32 = side_panel::WIDTH - 1.0 - 2.0 * tokens::SPACE_LG - 2.0 - ROOM.0 - ROOM.1;

/// How many of the blocks before a change are remembered, to find its place by.
const BEFORE: usize = 16;
/// The longest that a version is called by the request it came from, in characters.
const TITLE: usize = 80;

/// What the author does with the chat.
#[derive(Clone, Debug, PartialEq)]
pub enum Chatting {
    /// Opens the panel, or puts it away.
    Toggle,
    /// What the keyboard and the pointer do in the composer.
    Wrote(Writing),
    Send,
    /// Stops the assistant.
    Stop,
    /// Whether changes go straight onto the page.
    Auto(bool),
    /// Starts another chat.
    New,
    /// Lists the earlier chats, or goes back from them.
    List,
    /// Goes back to one of the earlier chats.
    Take(usize),
    /// Shows the changes of a turn in the before and after view.
    Review(usize),
    /// Takes every change of a turn off the page, or puts them on it again.
    Undo(usize),
    Redo(usize),
    /// Asks again about the changes of a turn whose text has changed since.
    Again(usize),
    /// Says the last thing again, which was not answered.
    Retry,
}

/// Which version of a change the page has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stands {
    #[default]
    Original,
    Assistants,
    /// Neither: someone edited it.
    Otherwise,
}

#[derive(Default)]
struct Change {
    id: u64,
    /// Who made it.
    who: Who,
    label: String,
    why: String,
    /// The blocks as the author has them, and as the assistant does. Either may be none.
    was: Vec<Block>,
    now: Vec<Block>,
    /// The blocks that stand before it, the nearest first.
    before: Vec<BlockId>,
    stands: Stands,
    /// Whether the page last had the assistant's version, and whether it ever did.
    page: bool,
    used: bool,
    /// Whether it went onto the page without being asked about.
    auto: bool,
    /// Whether the author chose between the two.
    decided: bool,
    /// The words that are the assistant's, while its version is on the page.
    marks: Vec<Selection>,
}

/// Where a block is at the top of a document.
fn top(tops: &[BlockId], id: &BlockId) -> Option<usize> {
    tops.iter().position(|top| top == id)
}

/// Whether a block is the one that goes by `id`, or holds it.
pub(crate) fn within(block: &Block, id: &BlockId) -> bool {
    block.id == *id || block.body.blocks().iter().any(|part| within(part, id))
}

fn tops(doc: &Document) -> Vec<BlockId> {
    doc.blocks.iter().map(|block| block.id.clone()).collect()
}

impl Change {
    /// The place it stands at, as a number among the blocks at the top of the document.
    fn place(&self, tops: &[BlockId]) -> Option<usize> {
        let behind = self.before.iter().find_map(|id| top(tops, id)).map(|at| at + 1);
        // One that had fewer blocks before it than are remembered was near the start.
        behind.or((self.before.len() < BEFORE).then_some(0))
    }

    /// Where a version of it is on the page: from the first of its blocks to the last that is still there.
    fn range(&self, version: &[Block], tops: &[BlockId]) -> Option<Range<usize>> {
        if version.is_empty() {
            return self.place(tops).map(|at| at..at);
        }
        let at = version.iter().filter_map(|block| top(tops, &block.id));
        let (first, last) = at.fold(None, |ends: Option<(usize, usize)>, at| {
            Some(ends.map_or((at, at), |(first, last)| (first.min(at), last.max(at))))
        })?;
        Some(first..last + 1)
    }

    /// Whether the page reads as `version`, with nothing there that only the `other` one has.
    fn reads(&self, version: &[Block], other: &[Block], doc: &Document, tops: &[BlockId]) -> bool {
        let kept = |block: &Block| version.iter().any(|own| own.id == block.id);
        if other.iter().any(|block| !kept(block) && top(tops, &block.id).is_some()) {
            return false;
        }
        self.range(version, tops).is_some_and(|range| doc.blocks[range] == *version)
    }

    /// Brings it up to date with the document.
    fn follow(&mut self, doc: &Document, tops: &[BlockId]) {
        self.stands = if self.reads(&self.now, &self.was, doc, tops) {
            Stands::Assistants
        } else if self.reads(&self.was, &self.now, doc, tops) {
            Stands::Original
        } else {
            Stands::Otherwise
        };
        let marked = !self.marks.is_empty();
        match self.stands {
            Stands::Assistants if !marked => [_, self.marks] = review::differing(&self.was, &self.now),
            Stands::Assistants => {}
            _ => self.marks.clear(),
        }
        if self.stands != Stands::Otherwise {
            self.page = self.stands == Stands::Assistants;
            self.used |= self.page;
        }
    }

    /// Whether an edit to one of these blocks is an edit to it.
    fn holds(&self, touched: &BTreeSet<BlockId>) -> bool {
        let mut blocks = self.was.iter().chain(&self.now);
        blocks.any(|block| touched.iter().any(|id| within(block, id)))
    }

    /// Whether the author has yet to choose.
    fn waits(&self) -> bool {
        match self.stands {
            Stands::Original => !self.decided && !self.used,
            Stands::Assistants => !self.decided,
            Stands::Otherwise => false,
        }
    }

    /// What puts the assistant's version on the page, or the author's: what the page reads now is what the
    /// other one goes back to. `tops` are the blocks at the top of the document, and follow.
    fn turn(&mut self, on: bool, doc: &Document, tops: &mut Vec<BlockId>) -> Option<Revised> {
        let (from, to) = if on { (&self.was, &self.now) } else { (&self.now, &self.was) };
        let (range, with) = (self.range(from, tops)?, to.clone());
        let blocks = tops[range.clone()].to_vec();
        let after = range.start.checked_sub(1).map(|at| tops[at].clone());
        let read = blocks.iter().filter_map(|id| doc.blocks.iter().find(|block| block.id == *id)).cloned().collect();
        if on {
            self.was = read
        } else {
            self.now = read
        }
        self.marks.clear();
        tops.splice(range, with.iter().map(|block| block.id.clone()));
        Some(Revised { blocks, after, with })
    }

    /// Takes what the page made of a version that was just put on it.
    fn wrote(&mut self, on: bool, doc: &Document) {
        let version = if on { &mut self.now } else { &mut self.was };
        let read = version.iter().map(|own| doc.blocks.iter().find(|block| block.id == own.id).cloned());
        if let Some(read) = read.collect() {
            *version = read;
        }
    }

    /// What became of it, for the author.
    fn state(&self) -> Option<(&'static str, tokens::Color)> {
        match self.stands {
            Stands::Assistants => Some(("On the page", INK)),
            Stands::Original if self.used => Some(("Put back", tokens::FG_MUTED)),
            Stands::Original => self.decided.then_some(("Original kept", tokens::FG_MUTED)),
            Stands::Otherwise => Some(("Changed since", tokens::FG_MUTED)),
        }
    }

    /// The same for the assistant.
    fn told(&self) -> String {
        let became = match self.stands {
            Stands::Assistants => "on the page",
            Stands::Original if self.used || self.decided => "the author kept their own version",
            Stands::Original => "the author has not decided yet",
            Stands::Otherwise => "the author has edited this text since",
        };
        format!("{}: {became}", self.label)
    }
}

enum Came {
    /// The shell was asked, under this number, about these blocks.
    Waits {
        number: u64,
        blocks: Vec<Block>,
    },
    Replied {
        text: String,
        read: Read,
        changes: Vec<Change>,
    },
    Failed(Trouble),
}

/// Something the author said, and what came of it.
struct Turn {
    said: String,
    /// Who it was said to.
    who: Who,
    auto: bool,
    came: Came,
}

impl Turn {
    fn changes(&self) -> &[Change] {
        if let Came::Replied { changes, .. } = &self.came { changes } else { &[] }
    }

    fn changes_mut(&mut self) -> &mut [Change] {
        if let Came::Replied { changes, .. } = &mut self.came { changes } else { &mut [] }
    }
}

#[derive(Default)]
struct Chat {
    turns: Vec<Turn>,
    /// When something was last said in it, as notes are dated.
    at: String,
}

/// What is asked of the window.
pub(crate) enum Does {
    Nothing,
    /// Asks the shell, under this number.
    Ask(u64, Box<Talk>),
    /// Lets go of what the shell was asked under this number.
    Stop(u64),
    /// Puts blocks on the page: the assistant's, or the author's own. [`Chats::wrote`] is to be told when they
    /// are there.
    Write(Vec<Revised>, By),
}

/// Why every change waits for the author, and none may go straight onto the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Held {
    /// The document is in safe mode.
    Safe,
    /// The model is not known to change what it is asked to and nothing else.
    Model,
}

/// What the window knows that a message is said with.
pub(crate) struct Around<'a> {
    pub who: Who,
    pub doc: &'a Document,
    pub selection: Option<&'a Selection>,
    /// Whether changes may go straight onto the page: see [`Held`].
    pub auto: bool,
    /// When it is, as notes are dated.
    pub now: String,
}

/// What a reply is taken in with.
pub(crate) struct Arrival<'a> {
    pub doc: &'a Document,
    pub auto: bool,
    /// Whether someone else's caret is in a block at the top of the document.
    pub taken: &'a dyn Fn(&BlockId) -> bool,
    pub new_id: &'a mut dyn FnMut() -> String,
}

#[derive(Default)]
pub(crate) struct Chats {
    chat: Chat,
    /// The chats before it, the oldest first.
    earlier: Vec<Chat>,
    pub typed: Written,
    /// Whether the author has changes go straight onto the page.
    auto: bool,
    /// Whether the earlier chats are listed.
    listing: bool,
    /// Whether the panel was just opened, and takes the keyboard.
    fresh: bool,
    /// The change that is open in the before and after view, by its turn and its id. One of no turn is
    /// `again`.
    open: Option<(Option<usize>, u64)>,
    /// A passage that was written again beside the one the author has edited, while it is open there.
    again: Option<Change>,
    /// How many questions were asked and changes made, which names each.
    asked: u64,
    made: u64,
    /// The changes that are on their way onto the page or off it.
    writes: Vec<u64>,
    /// Whether a reply came that the author has not seen.
    unseen: bool,
    thinking: Thinking,
    /// Set while the author types: when that was first drawn.
    typing: Option<Option<u64>>,
    /// Whether the person asked for less motion.
    pub still: bool,
}

impl Chats {
    /// Lets go of everything, once the assistant may no longer be asked. What was put on the page stays.
    pub fn end(&mut self) -> Does {
        let does = self.stop();
        *self = Self { asked: self.asked, made: self.made, auto: self.auto, still: self.still, ..Self::default() };
        does
    }

    /// The panel shows, or is put away.
    pub fn show(&mut self, shown: bool) {
        (self.fresh, self.listing) = (shown, false);
        self.unseen &= !shown;
        if !shown {
            // What was on the page unasked is taken as read once the author leaves the chat.
            self.changes_mut().filter(|change| change.stands == Stands::Assistants).for_each(|it| it.decided = true);
        }
    }

    /// The author has the panel before them, and so the reply that just came.
    pub fn seen(&mut self) {
        self.unseen = false;
    }

    fn changes_mut(&mut self) -> impl Iterator<Item = &mut Change> {
        self.chat.turns.iter_mut().flat_map(Turn::changes_mut).chain(&mut self.again)
    }

    /// The changes of a turn, or without one the passage that was written again.
    fn of(&self, turn: Option<usize>) -> &[Change] {
        match turn {
            Some(turn) => self.chat.turns.get(turn).map(Turn::changes).unwrap_or_default(),
            None => self.again.as_slice(),
        }
    }

    fn change(&self, (turn, id): (Option<usize>, u64)) -> Option<&Change> {
        self.of(turn).iter().find(|change| change.id == id)
    }

    /// Opens a passage that the assistant wrote again beside the one the author has edited since, for them
    /// to choose. `was` is the block as the page has it.
    pub fn offer(&mut self, who: Who, was: Block, now: Block, doc: &Document) {
        self.made += 1;
        let mut change = Change { id: self.made, who, was: vec![was], now: vec![now], ..Change::default() };
        change.follow(doc, &tops(doc));
        self.open = Some((None, change.id));
        self.again = Some(change);
    }

    /// The number the shell was asked under, while the assistant works.
    fn waits(&self) -> Option<u64> {
        match self.chat.turns.last()?.came {
            Came::Waits { number, .. } => Some(number),
            _ => None,
        }
    }

    fn stop(&mut self) -> Does {
        let Some(number) = self.waits() else { return Does::Nothing };
        if let Some(turn) = self.chat.turns.last_mut() {
            turn.came = Came::Failed(Trouble::Stopped);
        }
        Does::Stop(number)
    }

    /// Does what the panel or the pill asked, but for opening the panel and what is written in the composer.
    pub fn update(&mut self, asked: Chatting, around: &Around<'_>) -> Does {
        match asked {
            Chatting::Toggle | Chatting::Wrote(_) => Does::Nothing,
            Chatting::Stop => self.stop(),
            Chatting::Auto(auto) => {
                self.auto = auto;
                Does::Nothing
            }
            Chatting::List => {
                self.listing = !self.listing;
                Does::Nothing
            }
            Chatting::New | Chatting::Take(_) => {
                let does = self.stop();
                let next = match asked {
                    Chatting::Take(at) if at < self.earlier.len() => self.earlier.remove(at),
                    Chatting::Take(_) => return does,
                    _ => Chat::default(),
                };
                let last = std::mem::replace(&mut self.chat, next);
                self.earlier.extend((!last.turns.is_empty()).then_some(last));
                (self.open, self.listing, self.fresh) = (None, false, true);
                self.follow(around.doc);
                does
            }
            Chatting::Send => {
                let said = self.typed.plain().trim().to_owned();
                if said.is_empty() || self.waits().is_some() {
                    return Does::Nothing;
                }
                self.typed = Written::default();
                self.say(said, around)
            }
            Chatting::Retry => {
                let failed = |turn: &mut Turn| matches!(turn.came, Came::Failed(_));
                match self.chat.turns.pop_if(failed) {
                    Some(turn) => self.say(turn.said, around),
                    None => Does::Nothing,
                }
            }
            Chatting::Again(turn) => {
                let changes = self.chat.turns.get(turn).map(Turn::changes).unwrap_or_default();
                let stale = changes.iter().filter(|change| change.stands == Stands::Otherwise);
                let labels: Vec<String> = stale.map(|change| format!("\"{}\"", change.label)).collect();
                if labels.is_empty() || self.waits().is_some() {
                    return Does::Nothing;
                }
                self.say(format!("The text has changed since. Look again at {}.", labels.join(" and ")), around)
            }
            Chatting::Undo(turn) => self.all(turn, false, around.doc),
            Chatting::Redo(turn) => self.all(turn, true, around.doc),
            Chatting::Review(turn) => {
                let changes = self.chat.turns.get(turn).map(Turn::changes).unwrap_or_default();
                let next = changes.iter().find(|change| change.waits());
                self.open = next.map(|change| (Some(turn), change.id));
                self.fresh = false;
                Does::Nothing
            }
        }
    }

    fn say(&mut self, said: String, around: &Around<'_>) -> Does {
        self.asked += 1;
        let number = self.asked;
        let auto = self.auto && around.auto;
        let earlier = self.chat.turns.iter().filter_map(|turn| {
            let Came::Replied { text, changes, .. } = &turn.came else { return None };
            let changes = changes.iter().map(Change::told).collect();
            Some(assist::Turn { said: turn.said.clone(), reply: text.clone(), changes })
        });
        let place = |id: &BlockId| around.doc.blocks.iter().position(|block| within(block, id));
        let at = around.selection.and_then(|held| place(&held.anchor.block).zip(place(&held.head.block)));
        let talk = Talk {
            passages: revising::passages(around.doc),
            at: at.map(|(anchor, head)| anchor.min(head)..anchor.max(head) + 1),
            earlier: earlier.collect(),
            said: said.clone(),
            auto,
        };
        let came = Came::Waits { number, blocks: around.doc.blocks.clone() };
        self.chat.turns.push(Turn { said, who: around.who, auto, came });
        self.chat.at = around.now.clone();
        self.thinking = Thinking::default();
        Does::Ask(number, Box::new(talk))
    }

    /// Takes the reply to what was asked under this number, and puts on the page what goes there at once. One
    /// that is no longer waited for is let go.
    pub fn reply(&mut self, number: u64, reply: Result<Reply, Trouble>, arrival: Arrival<'_>) -> Does {
        if self.waits() != Some(number) {
            return Does::Nothing;
        }
        self.unseen = true;
        let words: Vec<String> = self.chat.turns.iter().map(|turn| turn.said.clone()).collect();
        let Some(turn) = self.chat.turns.last_mut() else { return Does::Nothing };
        let Came::Waits { blocks, .. } = std::mem::replace(&mut turn.came, Came::Failed(Trouble::Failed)) else {
            return Does::Nothing;
        };
        let reply = match reply {
            Ok(reply) => reply,
            Err(why) => {
                turn.came = Came::Failed(why);
                return Does::Nothing;
            }
        };
        let known = links(&blocks);
        // A link leads where the document or the author already does, or it is no link.
        let may = |link: &str| known.contains(link) || words.iter().any(|said| said.contains(link));
        let Arrival { doc, auto, taken, new_id } = arrival;
        let mut tops = tops(doc);
        // The blocks as they were asked about, with those that the changes so far put in after what they
        // replace: a change is found by whatever stands before it, whichever version that is.
        let (mut before, mut passed): (Vec<BlockId>, usize) = (Vec::new(), 0);
        let mut changes = Vec::new();
        for asked in reply.changes {
            let Some(was) = blocks.get(asked.passages.clone()) else { continue };
            let now = revising::revised(was, &asked.with, &may, new_id);
            if now == was {
                continue;
            }
            before.extend(blocks[passed..asked.passages.start].iter().map(|block| block.id.clone()));
            passed = asked.passages.end;
            self.made += 1;
            let mut change = Change {
                id: self.made,
                who: turn.who,
                label: asked.label,
                why: asked.why,
                was: was.to_vec(),
                now,
                before: before.iter().rev().take(BEFORE).cloned().collect(),
                ..Change::default()
            };
            before.extend(change.was.iter().map(|block| block.id.clone()));
            let new = change.now.iter().filter(|block| !change.was.iter().any(|was| was.id == block.id));
            before.extend(new.map(|block| block.id.clone()));
            change.follow(doc, &tops);
            changes.push(change);
        }
        let mut stretches = Vec::new();
        self.writes.clear();
        turn.auto &= auto;
        if turn.auto {
            for change in changes.iter_mut().filter(|change| change.stands == Stands::Original) {
                // Nobody has their words changed under their caret: the change waits for the author.
                if change.was.iter().any(|block| taken(&block.id)) {
                    continue;
                }
                if let Some(stretch) = change.turn(true, doc, &mut tops) {
                    change.auto = true;
                    self.writes.push(change.id);
                    stretches.push(stretch);
                }
            }
        }
        turn.came = Came::Replied { text: reply.text, read: reply.read, changes };
        if stretches.is_empty() { Does::Nothing } else { Does::Write(stretches, By::Assistant(turn.who)) }
    }

    /// What the version that the last reply made is called: the request it came from.
    pub fn title(&self) -> String {
        title(self.chat.turns.last().map(|turn| turn.said.as_str()).unwrap_or_default())
    }

    /// Puts every change of a turn on the page that is not there, or takes each off it.
    fn all(&mut self, turn: usize, on: bool, doc: &Document) -> Does {
        let mut tops = tops(doc);
        let from = if on { Stands::Original } else { Stands::Assistants };
        self.writes.clear();
        let Some(turn) = self.chat.turns.get_mut(turn) else { return Does::Nothing };
        let by = if on { By::Assistant(turn.who) } else { By::Author };
        let mut stretches = Vec::new();
        for change in turn.changes_mut().iter_mut().filter(|change| change.stands == from && change.used) {
            if let Some(stretch) = change.turn(on, doc, &mut tops) {
                change.decided = !on;
                self.writes.push(change.id);
                stretches.push(stretch);
            }
        }
        if stretches.is_empty() { Does::Nothing } else { Does::Write(stretches, by) }
    }

    /// Tells it that what it had written is on the page, or with `done` false that the page did not take it.
    pub fn wrote(&mut self, on: bool, done: bool, doc: &Document) {
        let writes = std::mem::take(&mut self.writes);
        if done {
            self.changes_mut().filter(|change| writes.contains(&change.id)).for_each(|change| change.wrote(on, doc));
        }
        self.follow(doc);
    }

    fn follow(&mut self, doc: &Document) {
        self.again.take_if(|_| self.open.is_none_or(|(turn, _)| turn.is_some()));
        let tops = tops(doc);
        self.changes_mut().for_each(|change| change.follow(doc, &tops));
    }

    /// Brings the changes up to date with an edit: `touched` are the blocks it was in, or `None` where
    /// blocks came or went.
    pub fn edited(&mut self, touched: Option<&BTreeSet<BlockId>>, doc: &Document) {
        let touches = |change: &mut Change| touched.is_none_or(|touched| change.holds(touched));
        if self.changes_mut().any(touches) {
            self.follow(doc);
        }
        if self.open.is_some() && self.suggested(doc, "").is_none() {
            self.open = None;
        }
    }

    /// The change that is open in the before and after view, by the name of who wrote the original.
    pub fn suggested(&self, doc: &Document, author: &str) -> Option<Suggested> {
        let change = self.change(self.open?)?;
        let (held, page) = if change.page { (&change.was, &change.now) } else { (&change.now, &change.was) };
        let tops = tops(doc);
        let range = change.range(page, &tops)?;
        Some(Suggested {
            id: change.id,
            held: held.clone(),
            after: range.start.checked_sub(1).map(|at| tops[at].clone()),
            page: tops[range].to_vec(),
            used: change.page,
            why: change.why.clone(),
            who: change.who,
            author: author.to_owned(),
            again: self.open?.0.is_none(),
        })
    }

    pub fn reviewing(&self) -> bool {
        self.open.is_some()
    }

    /// The block that was written again and is open for the author to choose.
    pub fn rewritten(&self) -> Option<&BlockId> {
        self.open.filter(|(turn, _)| turn.is_none())?;
        Some(&self.again.as_ref()?.now.first()?.id)
    }

    /// Leaves the before and after view.
    pub fn leave(&mut self) {
        self.open = None;
    }

    /// The changes that are gone through together, and which of them is open.
    fn row(&self) -> Option<(Vec<&Change>, usize)> {
        let (turn, id) = self.open?;
        let shows = |change: &&Change| change.stands != Stands::Otherwise || change.id == id;
        let row: Vec<&Change> = self.of(turn).iter().filter(shows).collect();
        let at = row.iter().position(|change| change.id == id)?;
        Some((row, at))
    }

    /// Does what is asked in the before and after view. A choice goes on to the next change that waits for
    /// one, and back to the chat after the last.
    pub fn review(&mut self, asked: &Reviewing, doc: &Document) -> Does {
        let Some(((row, at), (turn, id))) = self.row().zip(self.open) else { return Does::Nothing };
        let on = |change: &&Change| change.waits() && change.id != id;
        let next = match asked {
            Reviewing::Close => None,
            Reviewing::Step { back: true } => Some(row[(at + row.len() - 1) % row.len()].id),
            Reviewing::Step { back: false } => Some(row[(at + 1) % row.len()].id),
            Reviewing::Keep | Reviewing::Use => {
                row[at..].iter().copied().find(on).or_else(|| row.iter().copied().find(on)).map(|change| change.id)
            }
        };
        let mut does = Does::Nothing;
        if let Reviewing::Keep | Reviewing::Use = asked {
            self.writes.clear();
            let mut tops = tops(doc);
            let turned = self.changes_mut().find(|change| change.id == id).and_then(|change| {
                change.decided = true;
                let on = !change.page;
                let by = if on { By::Assistant(change.who) } else { By::Author };
                (*asked == Reviewing::Use).then(|| change.turn(on, doc, &mut tops)).flatten().zip(Some(by))
            });
            if let Some((stretch, by)) = turned {
                self.writes.push(id);
                does = Does::Write(vec![stretch], by);
            }
        }
        self.open = next.map(|next| (turn, next));
        does
    }

    /// The words of the assistant's that are on the page unasked, to be marked there.
    pub fn marks(&self) -> impl Iterator<Item = &Selection> {
        let changes = self.chat.turns.iter().flat_map(Turn::changes);
        let open = self.open.map(|(_, id)| id);
        let marked = changes.filter(move |change| change.auto && change.waits() && Some(change.id) != open);
        marked.flat_map(|change| &change.marks)
    }

    /// The author typed on the page, which the pill draws back from.
    pub fn typing(&mut self) {
        self.typing = Some(None);
    }

    /// The pointer moved, which brings the pill back. Returns whether that changes how it shows.
    pub fn moved(&mut self) -> bool {
        self.typing.take().is_some()
    }

    /// Steps what moves, which the dots on the pill do while a passage is being written too. Returns when it
    /// wants to be drawn next.
    pub fn animate(&mut self, now_ms: u64, writes: bool) -> Option<u64> {
        let back = self.typing.as_mut().map(|from| *from.get_or_insert(now_ms) + QUIET_MS);
        let back = back.filter(|back| now_ms < *back);
        if back.is_none() {
            self.typing = None;
        }
        let steps = (writes || self.waits().is_some()) && !self.still;
        [back, self.thinking.step(steps, now_ms)].into_iter().flatten().min()
    }
}

/// What a version that came of this request is called.
pub(crate) fn title(said: &str) -> String {
    let line = said.lines().next().unwrap_or_default().trim();
    match line.char_indices().nth(TITLE) {
        Some((end, _)) => format!("{}\u{2026}", line[..end].trim_end()),
        None => line.to_owned(),
    }
}

/// Why the assistant did not answer something it was to read the whole document for.
pub(crate) fn says(why: Trouble) -> String {
    match why {
        Trouble::TooLong => "This document is too long for the assistant to read at once.".to_owned(),
        why => why.to_string(),
    }
}

/// Where the links in some blocks lead.
pub(crate) fn links(blocks: &[Block]) -> HashSet<String> {
    fn walk(block: &Block, out: &mut HashSet<String>) {
        out.extend(block.body.runs().iter().filter_map(|run| run.link.clone()));
        block.body.blocks().iter().for_each(|part| walk(part, out));
    }
    let mut out = HashSet::new();
    blocks.iter().for_each(|block| walk(block, &mut out));
    out
}

fn send(asked: Chatting) -> Message {
    Message::Chat(asked)
}

fn count(changes: usize) -> String {
    if changes == 1 { "1 change".to_owned() } else { format!("{changes} changes") }
}

/// The pill.
impl Chats {
    /// What the pill holds of the chat, where the document can be talked about. `open` says whether the panel
    /// is out, `writes` whether a passage is being written into the document, `key` is the key that opens the
    /// panel, and `alone` says whether nothing stands before it in the pill.
    pub fn parts(&self, who: Who, open: bool, writes: bool, key: Option<&str>, alone: bool) -> Vec<Element<Message>> {
        let last = self.chat.turns.last();
        let failed = last.filter(|turn| matches!(turn.came, Came::Failed(why) if why != Trouble::Stopped) && !open);
        let chat = format!("Chat with {who}");
        let hint = key.map_or_else(|| chat.clone(), |key| format!("{chat} ({key})"));
        let toggle = || send(Chatting::Toggle);
        let joined = |part: Element<Message>| if alone { part } else { part.square(Sides::LEFT) };
        if self.works(writes) {
            let dots = Element::row()
                .key("chat")
                .width(WORKS)
                .height(HEIGHT - 2.0)
                .align(Align::Center)
                .justify(Justify::Center)
                .radius(HEIGHT / 2.0)
                .square(Sides::RIGHT)
                .hover(Look::bg(tokens::NEUTRAL_SOFT))
                .ring(Ring::Outline(-3.0))
                .role(Role::Button)
                .label(format!("{who} is working"))
                .pressed(open)
                .on_press(toggle())
                .child(self.thinking.dots(self.still));
            let dots = if open { dots.bg(SOFT) } else { dots };
            // The chat goes first where both are under way.
            let stops = if self.waits().is_some() { send(Chatting::Stop) } else { Message::Prompt(Prompting::Stop) };
            let stop = part(icon::SQUARE, "Stop", stops, PART).square(Sides::LEFT).fg(tokens::FG_MUTED);
            vec![dots, line(), stop.tooltip("Stop", Side::Top)]
        } else if let Some(Turn { who, .. }) = failed {
            let says = format!("{who} could not answer");
            let part = joined(part(icon::TRIANGLE_ALERT, &says, toggle(), PART)).key("chat").fg(tokens::DANGER);
            vec![part.tooltip(format!("{says}. Press to read why"), Side::Top)]
        } else {
            let part = joined(part(icon::MESSAGE_CIRCLE_MORE, &chat, toggle(), PART)).key("chat").fg(INK);
            let part = if open { part.bg(SOFT).hover(Look::bg(SOFT)) } else { part };
            let part = match self.unseen && !open {
                true => part.description("It has answered").child(unseen()),
                false => part,
            };
            vec![part.pressed(open).tooltip(hint, Side::Top)]
        }
    }

    /// Whether the assistant is at work, on an answer or on a passage that it `writes`.
    pub fn works(&self, writes: bool) -> bool {
        writes || self.waits().is_some()
    }

    /// How wide its parts of the pill are.
    pub fn wide(&self, writes: bool) -> f32 {
        if self.works(writes) { WORKS + 1.0 + PART } else { PART }
    }

    /// Whether the author types, which has the pill draw back.
    pub fn quiet(&self) -> bool {
        self.typing.is_some()
    }
}

/// The pill over the foot of a page area of this size, as an overlay. Its parts are centred in the width
/// `wide`, which cuts off what has no room while it grows and shrinks. `out` is what hangs from it.
pub(crate) fn pill(
    parts: Vec<Element<Message>>,
    (wide, quiet): (f32, bool),
    out: Option<Popover<Message>>,
    room: Size,
) -> Element<Message> {
    let inside = Element::row().width(wide).height(HEIGHT - 2.0).justify(Justify::Center).clip().children(parts);
    let pill = Element::row()
        .height(HEIGHT)
        .bg(tokens::SURFACE_RAISED)
        .border(Edges::all(1.0), tokens::CARD_LINE)
        .radius(HEIGHT / 2.0)
        .shadow(tokens::SHADOW_OVERLAY)
        .role(Role::Group)
        .label("Writing assistant")
        .child(inside);
    let pill = match out {
        Some(out) => pill.popover(out),
        None => pill,
    };
    Element::column()
        .overlay()
        .hollow()
        .width(room.width)
        .height(room.height)
        .padding(Edges::all(INSET))
        .align(Align::Center)
        .justify(Justify::End)
        .child(if quiet { pill.opacity(QUIET) } else { pill })
}

/// The dot on the pill of an answer that was not seen yet.
fn unseen() -> Element<Message> {
    let dot = Element::row().width(8.0).height(8.0).radius(4.0).bg(CLAY).decorative();
    let place = Element::row().overlay().hollow().width(PART).height(HEIGHT - 2.0);
    place.padding(Edges { top: 8.0, right: 10.0, ..Edges::ZERO }).justify(Justify::End).child(dot)
}

/// The panel.
impl Chats {
    /// The bar over the page in the before and after view: what it shows, and the way through it.
    pub fn bar(&self) -> Option<Element<Message>> {
        let (row, at) = self.row()?;
        let many = count(row.len());
        let again = self.open.is_some_and(|(turn, _)| turn.is_none());
        let who = row[at].who;
        let made = row[at].auto || row[at].page && !row[at].decided;
        let says = match (made, row.len()) {
            _ if again => format!("{who} wrote this again. Choose which to keep."),
            (true, 1) => format!("{who} made {many}. It is on the page, and you can put it back."),
            (true, 2) => format!("{who} made {many}. They are on the page, and you can put either back."),
            (true, _) => format!("{who} made {many}. They are on the page, and you can put any of them back."),
            (false, _) => format!("{who} suggests {many}. Nothing changes until you choose."),
        };
        let send = |asked| Message::Review(asked);
        let step = |icon, label: &str, back| {
            let step = Button::icon_only(icon, label).subtle().small().disabled(row.len() < 2);
            step.on_press(send(Reviewing::Step { back }))
        };
        let which = format!("{} of {}", at + 1, row.len());
        let text = TextStyle::control();
        let bar = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .height(banner::HEIGHT)
            .padding(Edges::xy(tokens::SPACE_LG, 0.0))
            .bg(GROUND)
            .fg(tokens::FG)
            .border(Edges::bottom(1.0), LINE)
            .role(Role::Status)
            .label(says.as_str())
            .child(asking::face(who))
            .child(Element::text(says, text.size(tokens::TEXT_MD)).grow(1.0).shrink());
        let bar = match again {
            true => bar,
            false => bar
                .child(Element::text(which, text.size(tokens::TEXT_SM)).fg(tokens::FG_MUTED))
                .child(step(icon::CHEVRON_UP, "Previous change", true))
                .child(step(icon::CHEVRON_DOWN, "Next change", false)),
        };
        let leaves = if again { "Keep yours" } else { "Back to the chat" };
        let leaves = Button::icon_only(icon::X, leaves).subtle().small().on_press(send(Reviewing::Close));
        Some(bar.child(leaves))
    }

    /// The panel of a chat with `who` about the document called `name`, with the `field` that is typed in,
    /// `tall` as its text stands. `held` says why no change may go straight onto the page.
    pub fn panel(
        &self,
        (who, name): (Who, &str),
        (field, tall): (Element<Message>, f32),
        held: Option<Held>,
        now: &str,
    ) -> Element<Message> {
        let button = |icon, says: &str, asked| Button::icon_only(icon, says).subtle().small().on_press(send(asked));
        let earlier = button(icon::HISTORY, "Earlier chats", Chatting::List).pressed(self.listing);
        let panel = SidePanel::new("Chat")
            .action(Element::from(earlier).tooltip("Earlier chats", Side::Bottom))
            .action(Element::from(button(icon::PLUS, "New chat", Chatting::New)).tooltip("New chat", Side::Bottom))
            .on_close(send(Chatting::Toggle));
        let panel = if self.listing {
            panel.child(under(self.list(now)))
        } else {
            let last = self.chat.turns.len().checked_sub(1);
            let turns = self.chat.turns.iter().enumerate().map(|(at, turn)| self.turn(at, turn, last == Some(at)));
            let turns = Element::column().gap(22.0).children(turns);
            let body = match last {
                Some(_) => turns,
                None => {
                    let says = format!(
                        "Ask about {name}, or for a change to it. {who} reads the document when you send \
                         something, not before."
                    );
                    said(&says).fg(tokens::FG_MUTED)
                }
            };
            panel.child(under(body)).foot(self.composer(field, tall, held))
        };
        let leaves = |event: &KeyEvent| (event.key == Key::Escape).then_some(send(Chatting::Toggle));
        Element::from(panel).key("chat").on_key(leaves)
    }

    fn turn(&self, at: usize, turn: &Turn, last: bool) -> Element<Message> {
        let small = TextStyle::control().size(tokens::TEXT_SM);
        let bubble = Element::column()
            .padding(Edges::xy(12.0, tokens::SPACE_SM))
            .radius(10.0)
            .bg(tokens::NEUTRAL_SOFT)
            .child(said(&turn.said));
        let bubble = Element::column().padding(Edges { left: 32.0, ..Edges::ZERO }).child(bubble);
        let read = match &turn.came {
            Came::Replied { read: Read::Whole, .. } => Some("read the whole document"),
            Came::Replied { read: Read::Part, .. } => Some("read part of the document"),
            _ => None,
        };
        let read = read.map(|read| Element::text(read, small).fg(tokens::FG_MUTED).shrink());
        let head = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .child(asking::face(turn.who))
            .child(Element::text(turn.who.name(), small.weight(600)))
            .children(read);
        let came = Element::column().gap(tokens::SPACE_SM).child(head);
        // The newest shows whole, or from its top.
        let came = match &turn.came {
            Came::Waits { .. } => {
                let dots = Element::row().height(asking::DOTS).role(Role::Status).label("Thinking");
                came.key(("waits", at)).child(dots.child(self.thinking.dots(self.still)))
            }
            Came::Replied { text, changes, .. } => {
                came.key(("came", at)).children(self.replied(at, turn, text, changes))
            }
            Came::Failed(why) => {
                let says = says(*why);
                let says = said(&says).label(says.as_str());
                let says = if *why == Trouble::Stopped { says.fg(tokens::FG_MUTED) } else { says.role(Role::Alert) };
                let does = match why {
                    Trouble::Key | Trouble::Model => {
                        Some(("Open Settings", Message::Settings(Setting::Show(Section::Assistant))))
                    }
                    Trouble::TooLong | Trouble::Declined => None,
                    _ => Some(("Try again", send(Chatting::Retry))),
                };
                let does = does.filter(|_| last).map(|(says, does)| Button::new(says).small().on_press(does));
                came.key(("came", at)).child(says).children(does.map(|does| Element::row().child(does)))
            }
        };
        let came = came.in_view(last);
        Element::column().gap(14.0).child(bubble).child(came)
    }

    /// What a reply says, its changes with what became of each, and what can be done with them.
    fn replied(&self, at: usize, turn: &Turn, text: &str, changes: &[Change]) -> Vec<Element<Message>> {
        let small = TextStyle::control().size(tokens::TEXT_SM);
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty()).map(said);
        if changes.is_empty() {
            return lines.collect();
        }
        // The changes come after the first paragraph. What is left for the author to settle comes last.
        let mut parts: Vec<Element<Message>> = lines.next().into_iter().collect();
        let row = |change: &Change| {
            let state = change.state().map(|(says, ink)| Element::text(says, small.weight(500)).fg(ink));
            Element::row()
                .align(Align::Center)
                .gap(tokens::SPACE_SM)
                .padding(Edges::xy(0.0, tokens::SPACE_SM))
                .border(Edges::top(1.0), tokens::LINE)
                .child(said(&change.label).grow(1.0).shrink())
                .children(state)
        };
        parts.push(Element::column().children(changes.iter().map(row)));
        let waiting = changes.iter().filter(|change| change.waits()).count();
        let mut buttons: Vec<Element<Message>> = Vec::new();
        if waiting > 0 {
            let review = asking::clay(None, &format!("Review {}", count(waiting)), send(Chatting::Review(at)));
            buttons.push(review.grow(1.0));
        }
        let applied = changes.iter().any(|change| change.auto);
        if applied {
            let stands = |stands| changes.iter().any(|change| change.used && change.stands == stands);
            let button = |icon, says: &str, asked| Element::from(Button::new(says).icon(icon).on_press(send(asked)));
            if stands(Stands::Assistants) {
                buttons.push(button(icon::UNDO_2, "Undo", Chatting::Undo(at)));
            } else if stands(Stands::Original) {
                buttons.push(button(icon::REDO_2, "Redo", Chatting::Redo(at)));
            }
        }
        if !buttons.is_empty() {
            parts.push(Element::row().gap(6.0).children(buttons));
        }
        let quiet = |says: &str| {
            let style = TextStyle::control().size(tokens::TEXT_XS).leading(1.35);
            Element::paragraph(says, style).fg(tokens::FG_MUTED)
        };
        if applied {
            parts.push(quiet(&format!("Signed {} in History, as one version.", turn.who)));
        }
        let held = changes.iter().filter(|change| change.waits() && !change.page).count();
        if turn.auto && held > 0 {
            let says = if held == 1 { "One waits for you" } else { "Some wait for you" };
            parts.push(quiet(&format!("{says}: another person is writing there.")));
        }
        if changes.iter().any(|change| change.stands == Stands::Otherwise) && self.waits().is_none() {
            let again = Element::row()
                .radius(tokens::RADIUS_SM)
                .ring(Ring::Outline(2.0))
                .cursor(Cursor::Pointer)
                .fg(INK)
                .role(Role::Button)
                .label("Ask again")
                .on_press(send(Chatting::Again(at)))
                .child(Element::text("Ask again", small.weight(600)));
            let says = Element::text("Some of this text has changed.", small).fg(tokens::FG_MUTED).shrink();
            let line = Element::row().align(Align::Center).justify(Justify::Between).gap(tokens::SPACE_SM);
            parts.push(line.child(says).child(again));
        }
        parts.extend(lines);
        parts
    }

    /// The earlier chats, the newest first.
    fn list(&self, now: &str) -> Element<Message> {
        if self.earlier.is_empty() {
            return said("No earlier chats. They are kept until you close the document.").fg(tokens::FG_MUTED);
        }
        let small = TextStyle::control().size(tokens::TEXT_SM);
        let row = |(at, chat): (usize, &Chat)| {
            let title = chat.turns.first().map(|turn| turn.said.as_str()).unwrap_or_default();
            Element::column()
                .gap(tokens::SPACE_2XS)
                .padding(Edges::all(tokens::SPACE_SM))
                .radius(tokens::RADIUS_CONTROL)
                .hover(Look::bg(tokens::NEUTRAL_SOFT))
                .ring(Ring::Outline(0.0))
                .role(Role::Button)
                .label(title)
                .on_press(send(Chatting::Take(at)))
                .child(Element::text(title, small).shrink())
                .child(Element::text(opening::ago(now, &chat.at), small).fg(tokens::FG_MUTED))
        };
        let rows = self.earlier.iter().enumerate().rev().map(row);
        Element::column().role(Role::Group).label("Earlier chats").children(rows)
    }

    /// Where the author writes, with how changes are taken and the button that sends.
    fn composer(&self, field: Element<Message>, tall: f32, held: Option<Held>) -> Element<Message> {
        let field = field.key("chat-field").height(tall.max(SHORTEST));
        let field = if self.fresh { field.takes_focus() } else { field };
        let field = match tall > TALLEST {
            true => Element::column().height(TALLEST).scroll().child(field),
            false => field,
        };
        let chosen = self.auto && held.is_none();
        let switch = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .height(tokens::CONTROL_HEIGHT)
            .radius(tokens::RADIUS_CONTROL)
            .ring(Ring::Outline(2.0))
            .cursor(Cursor::Pointer)
            .role(Role::Switch)
            .label(AUTO)
            .checked(chosen)
            .focusable()
            .on_press(send(Chatting::Auto(!chosen)))
            .disabled(held.is_some())
            .child(track(chosen, CLAY))
            .child(Element::text(AUTO, TextStyle::control().size(tokens::TEXT_SM)).decorative());
        let (sign, says, does) = match self.waits() {
            Some(_) => (icon::SQUARE, "Stop", Chatting::Stop),
            None => (icon::SEND, "Send", Chatting::Send),
        };
        let button = asking::go(sign, says, send(does));
        let button = button.disabled(self.waits().is_none() && self.typed.is_blank());
        let foot = Element::row().align(Align::Center).justify(Justify::Between).child(switch).child(button);
        let frame = Element::column()
            .gap(tokens::SPACE_SM)
            .padding(Edges { top: ROOM.1, right: ROOM.1, bottom: tokens::SPACE_SM, left: ROOM.0 })
            .bg(tokens::SURFACE)
            .border(Edges::all(1.0), tokens::LINE_STRONG)
            .radius(tokens::RADIUS_CARD)
            .child(field)
            .child(foot);
        let help = match (held, chosen) {
            (Some(Held::Safe), _) => "In safe mode, changes wait until you approve each one.",
            (Some(Held::Model), _) => "This model failed a test edit, so changes wait until you approve each one.",
            (None, true) => "Changes go straight onto the page.",
            (None, false) => "Changes wait until you approve each one.",
        };
        let help = Element::paragraph(help, TextStyle::control().size(tokens::TEXT_XS).leading(1.4));
        let help = help.fg(tokens::FG_MUTED);
        Element::column()
            .gap(tokens::SPACE_SM)
            .padding(Edges { top: tokens::SPACE_MD, ..Edges::all(tokens::SPACE_LG) })
            .border(Edges::top(1.0), tokens::LINE)
            .child(frame)
            .child(help)
    }
}

/// What the panel holds, a little under its head.
fn under(body: Element<Message>) -> Element<Message> {
    Element::column().padding(Edges::top(tokens::SPACE_MD)).child(body)
}

/// A paragraph of the chat.
fn said(text: &str) -> Element<Message> {
    Element::paragraph(text, TextStyle::control().size(tokens::TEXT_SM).leading(1.4))
}
