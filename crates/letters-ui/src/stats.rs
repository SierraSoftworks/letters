//! Writing stats: how much the document holds, said in quiet text at the edge of the page.
//!
//! One line counts the words and says how long they take to read. With a selection it counts what is
//! selected. It stands in the bottom corner while the margin beside the page has the room, and otherwise
//! above the first line of the document and below its last, where it scrolls with the text. More is on a
//! card that shows while the pointer rests on the line.
//!
//! Only someone who writes the document sees them, and only while the setting has them on.

use std::collections::{HashMap, HashSet};

use accesskit::Role;
use letters_model::{Block, BlockId, BlockKind, Body, Change, Document, Pos, Selection};
use letters_render::Size;
use unicode_segmentation::UnicodeSegmentation;

use crate::element::{Cursor, Element};
use crate::style::{Align, Edges, Justify, Look, Ring};
use crate::text::TextStyle;
use crate::tokens;
use crate::widgets::{Popover, Side};
use crate::window::Message;

/// What the line and its card are called.
pub(crate) const LABEL: &str = "Writing stats";
/// The line's text: small, on a line 16 px tall.
pub(crate) const TEXT: TextStyle = TextStyle::control().size(tokens::TEXT_XS).leading(16.0 / tokens::TEXT_XS);
const HEIGHT: f32 = 16.0;
/// How far the line keeps from the window's edges in the corner, and so the room it needs either side of
/// it in the margin.
pub(crate) const INSET: f32 = tokens::SPACE_XL;
/// The line's baseline stands as far above the foot of the page area as its text stands from the side.
const UNDER: f32 = INSET - 4.0;
/// How far the line keeps from the text above the document's first line and below its last.
const GAP: f32 = tokens::SPACE_MD;
/// The words a minute that reading and speaking are counted at.
const READING: usize = 230;
const SPEAKING: usize = 130;
/// The widths of the card's columns: what is counted, and a count.
const NAMES: f32 = 120.0;
const COUNT: f32 = 88.0;

/// What a stretch of the document holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counts {
    pub words: usize,
    /// Characters as a person counts them, spaces among them, and without the spaces.
    pub chars: usize,
    pub bare: usize,
    /// Sentences and paragraphs of running text: headings, captions and code have neither.
    pub sentences: usize,
    pub paragraphs: usize,
}

impl Counts {
    /// What `text` holds, as running text or as a title or code.
    fn of(text: &str, running: bool) -> Self {
        let words = text.unicode_words().count();
        let (mut chars, mut bare) = (0, 0);
        for character in text.graphemes(true) {
            chars += 1;
            bare += usize::from(!character.chars().all(char::is_whitespace));
        }
        let sentences = if running { text.unicode_sentences().count() } else { 0 };
        Self { words, chars, bare, sentences, paragraphs: usize::from(running && words > 0) }
    }

    fn add(&mut self, other: Counts) {
        self.words += other.words;
        self.chars += other.chars;
        self.bare += other.bare;
        self.sentences += other.sentences;
        self.paragraphs += other.paragraphs;
    }

    fn sub(&mut self, other: Counts) {
        self.words -= other.words;
        self.chars -= other.chars;
        self.bare -= other.bare;
        self.sentences -= other.sentences;
        self.paragraphs -= other.paragraphs;
    }
}

/// Whether a block's text is counted at all: a formula's is its source, which nobody reads.
fn counted(block: &Block) -> bool {
    matches!(block.body, Body::Text(_)) && !matches!(block.kind, BlockKind::Formula)
}

/// Whether a block's text is running text, which has sentences and is a paragraph.
fn running(block: &Block) -> bool {
    !matches!(block.kind, BlockKind::Heading { .. } | BlockKind::Code { .. } | BlockKind::Caption)
}

/// The counts of the document, kept between frames. A long document is counted a little at a time while
/// nothing else happens, so that it opens no later for it, and a key recounts only the block it changed.
#[derive(Default)]
pub(crate) struct Stats {
    /// What each block counted so far holds, and their sum.
    blocks: HashMap<BlockId, Counts>,
    sum: Counts,
    /// How many of the document's blocks the first count has passed, and whether it reached the end.
    passed: usize,
    whole: bool,
    /// Blocks that changed since they were counted.
    changed: HashSet<BlockId>,
    /// What the selection held when it was last counted.
    picked: Option<(Selection, Counts)>,
}

impl Stats {
    /// Forgets what was counted of the blocks a change touched.
    pub fn edited(&mut self, change: &Change) {
        for block in &change.blocks {
            if let Some(counts) = self.blocks.remove(block) {
                self.sum.sub(counts);
            }
            self.changed.insert(block.clone());
        }
        self.picked = None;
        if change.structure && !self.whole {
            // The blocks are in other places now: the first count finds where it was by what it holds.
            self.passed = 0;
        }
    }

    fn count(&mut self, block: &Block) -> usize {
        let text = block.plain_text();
        let counts = Counts::of(&text, running(block));
        if let Some(before) = self.blocks.insert(block.id.clone(), counts) {
            self.sum.sub(before);
        }
        self.sum.add(counts);
        text.len()
    }

    /// Counts about `bytes` more of a document that is not counted whole yet. True for the step that
    /// counts the last of it, after which the counts can show.
    pub fn idle(&mut self, doc: &Document, bytes: usize) -> bool {
        if self.whole {
            return false;
        }
        let mut done = 0;
        for block in doc.walk().skip(self.passed) {
            if done >= bytes {
                return false;
            }
            self.passed += 1;
            if counted(block) && !self.blocks.contains_key(&block.id) {
                done += self.count(block);
            }
        }
        // Every block there is was counted as it is now.
        (self.whole, self.changed) = (true, HashSet::new());
        true
    }

    /// What the whole document holds. `None` until it has been counted whole.
    pub fn whole(&mut self, doc: &Document) -> Option<Counts> {
        if !self.whole {
            return None;
        }
        let changed = std::mem::take(&mut self.changed);
        match changed.iter().next() {
            None => {}
            // A key changes one block, which is found without a look at every other.
            Some(only) if changed.len() == 1 => {
                if let Some(block) = doc.block(only).filter(|block| counted(block)) {
                    self.count(block);
                }
            }
            Some(_) => {
                for block in doc.walk().filter(|block| counted(block) && changed.contains(&block.id)) {
                    self.count(block);
                }
            }
        }
        Some(self.sum)
    }

    /// What a block holds, from the count of the document where that has it.
    fn block(&self, block: &Block) -> Counts {
        self.blocks.get(&block.id).copied().unwrap_or_else(|| Counts::of(&block.plain_text(), running(block)))
    }

    /// What a selection holds. `None` for a caret, and for a selection whose ends the document lacks.
    pub fn picked(&mut self, doc: &Document, selection: Option<&Selection>) -> Option<Counts> {
        let selection = selection.filter(|selection| !selection.is_caret())?;
        if let Some((_, counts)) = self.picked.as_ref().filter(|(counted, _)| counted == selection) {
            return Some(*counts);
        }
        let blocks: Vec<&Block> = doc.walk().collect();
        let place = |pos: &Pos| Some((blocks.iter().position(|block| block.id == pos.block)?, pos.offset));
        let (anchor, head) = (place(&selection.anchor)?, place(&selection.head)?);
        let ((first, from), (last, to)) = (anchor.min(head), anchor.max(head));
        let mut counts = Counts::default();
        for (at, block) in blocks.iter().enumerate().take(last + 1).skip(first).filter(|(_, block)| counted(block)) {
            if at != first && at != last {
                counts.add(self.block(block));
                continue;
            }
            let text = block.plain_text();
            let from = if at == first { from.min(text.len()) } else { 0 };
            let to = if at == last { to.min(text.len()) } else { text.len() };
            // An end that is inside a character counts the block whole: no selection ends there.
            counts.add(Counts::of(text.get(from..to).unwrap_or(&text), running(block)));
        }
        self.picked = Some((selection.clone(), counts));
        Some(counts)
    }
}

/// A count as it is written, with its thousands apart.
fn written(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A count of something: "1 word", "2 words".
fn some(count: usize, of: &str) -> String {
    format!("{} {of}{}", written(count), if count == 1 { "" } else { "s" })
}

/// How long `words` take at `rate` words a minute.
fn minutes(words: usize, rate: usize) -> String {
    match words {
        0 => "0 min".into(),
        words if words < rate => "under 1 min".into(),
        // To the nearest minute.
        words => format!("{} min", written((words + rate / 2) / rate)),
    }
}

/// The line: the words and how long they take to read, or how much of them is selected.
pub(crate) fn line(whole: &Counts, picked: Option<&Counts>) -> String {
    let parts = match picked {
        Some(picked) => {
            vec![format!("{} of {}", written(picked.words), some(whole.words, "word")), some(picked.chars, "character")]
        }
        None if whole.words == 0 => vec![some(0, "word")],
        None => {
            let read = ((whole.words + READING / 2) / READING).max(1);
            vec![some(whole.words, "word"), format!("{} min read", written(read))]
        }
    };
    parts.join("  \u{b7}  ")
}

/// What the card says: what is counted, and how much of it the selection and the document hold.
fn rows(whole: &Counts, picked: Option<&Counts>) -> Vec<(&'static str, Option<String>, String)> {
    let of = |counts: &Counts| {
        let counted = [
            ("Words", counts.words),
            ("Characters", counts.chars),
            ("Without spaces", counts.bare),
            ("Sentences", counts.sentences),
            ("Paragraphs", counts.paragraphs),
        ];
        counted.map(|(name, count)| (name, written(count)))
    };
    let selected = picked.map(of);
    let counts = of(whole).into_iter().enumerate();
    let counts =
        counts.map(|(row, (name, whole))| (name, selected.as_ref().map(|picked| picked[row].1.clone()), whole));
    let times = [("Reading time", READING), ("Speaking time", SPEAKING)];
    let times =
        times.map(|(name, rate)| (name, picked.map(|picked| minutes(picked.words, rate)), minutes(whole.words, rate)));
    counts.chain(times).collect()
}

/// The card with everything that is counted, which shows while the pointer rests on the line.
fn card(whole: &Counts, picked: Option<&Counts>, side: Side) -> Popover<Message> {
    let quiet = TextStyle::control().size(tokens::TEXT_SM);
    let cell = |said: String, ink| {
        let said = Element::text(said, quiet).fg(ink);
        Element::row().width(COUNT).justify(Justify::End).child(said)
    };
    let row = |name: &str, picked: Option<String>, whole: String, ink| {
        Element::row()
            .align(Align::Center)
            .child(Element::row().width(NAMES).child(Element::text(name, quiet).fg(tokens::FG_MUTED)))
            .children(picked.map(|picked| cell(picked, ink)))
            .child(cell(whole, ink))
    };
    // The columns are named only when there are two of them.
    let head = picked.map(|_| row("", Some("Selection".into()), "Document".into(), tokens::FG_MUTED));
    let rows = rows(whole, picked).into_iter().map(|(name, picked, whole)| row(name, picked, whole, tokens::FG));
    let rates = format!("Reading at {READING} words a minute, speaking at {SPEAKING}.");
    let rates = Element::text(rates, TextStyle::control().size(tokens::TEXT_XS)).fg(tokens::FG_MUTED);
    let card = Element::column()
        .gap(tokens::SPACE_XS)
        .children(head)
        .children(rows)
        .child(Element::row().padding(Edges::top(tokens::SPACE_XS)).child(rates));
    Popover::new(card).label(LABEL).side(side).max_width(NAMES + 2.0 * COUNT + 2.0 * tokens::SPACE_MD + 2.0).hovering()
}

/// The line as something to rest the pointer on. Its card opens to `side` of it.
fn said(line: &str, whole: &Counts, picked: Option<&Counts>, side: Side) -> Element<Message> {
    Element::text(line, TEXT)
        .fg(tokens::FG_MUTED)
        .hover(Look::NONE.with_fg(tokens::FG))
        .radius(2.0)
        .ring(Ring::Outline(2.0))
        .role(Role::Button)
        .label(LABEL)
        .description(line)
        .popover(card(whole, picked, side))
        // It tells and does nothing, so the pointer keeps its shape over it.
        .cursor(Cursor::Default)
}

/// Where the line stands over a page area of `room`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Place {
    /// In the bottom corner, beside the page.
    Corner,
    /// Above the first line of the text and below its last, in the page's column. The text starts `left`
    /// across the page area, and shows from `top` to `bottom` down it, either of which may be out of view.
    Text { left: f32, top: f32, bottom: f32 },
}

/// The stats over the page area, as an overlay that goes among the children of what fills the area. Only
/// the lines themselves take the pointer.
pub(crate) fn view(whole: &Counts, picked: Option<&Counts>, place: Place, room: Size) -> Element<Message> {
    let line = line(whole, picked);
    let over = || Element::column().overlay().hollow().width(room.width).height(room.height).align(Align::Start);
    match place {
        Place::Corner => over()
            .padding(Edges { left: INSET, bottom: UNDER, ..Edges::ZERO })
            .justify(Justify::End)
            .child(said(&line, whole, picked, Side::Top)),
        Place::Text { left, top, bottom } => {
            // A line that has scrolled part of the way out starts above the page area.
            let at = |y: f32, name: &str, side| {
                let shows = y > -HEIGHT && y < room.height;
                shows.then(|| {
                    over()
                        .key(name)
                        .padding(Edges { left, top: y.max(0.0), ..Edges::ZERO })
                        .lifted((-y).max(0.0))
                        .child(said(&line, whole, picked, side))
                })
            };
            let above = at(top - GAP - HEIGHT, "above", Side::Bottom);
            let below = at(bottom + GAP, "below", Side::Top);
            Element::row().overlay().hollow().width(room.width).height(room.height).children(above).children(below)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter() -> Document {
        let blocks = vec![
            Block::text("title", BlockKind::Heading { level: 1 }, "Roof repairs"),
            Block::text("first", BlockKind::Paragraph, "Harland sent a quote. It is high!"),
            Block::text("code", BlockKind::Code { language: None }, "fn total() {}"),
            Block::text("maths", BlockKind::Formula, "x^2 + y^2"),
            Block::text("empty", BlockKind::Paragraph, ""),
            Block::text("last", BlockKind::Paragraph, "Na\u{ef}ve caf\u{e9} \u{1f44d}\u{1f3fd}"),
        ];
        Document { blocks, ..Document::default() }
    }

    /// What the document holds, once idle steps of `bytes` have counted it whole.
    fn whole(stats: &mut Stats, doc: &Document, bytes: usize) -> Counts {
        for _ in 0..100 {
            if stats.idle(doc, bytes) {
                break;
            }
        }
        stats.whole(doc).expect("the steps count the document whole")
    }

    #[test]
    fn text_is_counted_as_a_person_counts_it() {
        // The text, whether it is running text, and its words, characters, characters without spaces,
        // sentences and paragraphs.
        let cases = [
            ("", true, [0, 0, 0, 0, 0]),
            ("   ", true, [0, 3, 0, 0, 0]),
            ("Harland sent a quote. It is high!", true, [7, 33, 27, 2, 1]),
            ("don't over-think it", true, [4, 19, 17, 1, 1]),
            ("Roof repairs", false, [2, 12, 11, 0, 0]),
            // An emoji with a skin tone is one character.
            ("ok \u{1f44d}\u{1f3fd}", true, [1, 4, 3, 1, 1]),
        ];
        for (text, running, [words, chars, bare, sentences, paragraphs]) in cases {
            let expected = Counts { words, chars, bare, sentences, paragraphs };
            assert_eq!(Counts::of(text, running), expected, "{text:?}");
        }
    }

    #[test]
    fn a_document_counts_its_text_but_not_the_source_of_its_formulas() {
        let whole = whole(&mut Stats::default(), &letter(), usize::MAX);
        assert_eq!((whole.words, whole.sentences, whole.paragraphs), (2 + 7 + 2 + 2, 3, 2), "{whole:?}");
    }

    #[test]
    fn an_edit_recounts_the_blocks_it_touched() {
        let (mut stats, mut doc) = (Stats::default(), letter());
        let before = whole(&mut stats, &doc, usize::MAX);
        doc.blocks[1] = Block::text("first", BlockKind::Paragraph, "Harland sent a quote.");
        doc.blocks.remove(2);
        let change = Change { blocks: [BlockId::new("first"), BlockId::new("code")].into(), ..Change::default() };
        stats.edited(&change);
        let after = stats.whole(&doc).expect("a document counted whole stays so");
        assert_eq!(after.words, before.words - 3 - 2);
        assert_eq!(after, whole(&mut Stats::default(), &doc, usize::MAX), "as a count from nothing");
    }

    #[test]
    fn a_document_counted_in_steps_shows_nothing_until_it_is_whole_and_follows_edits_between_them() {
        let (mut stats, mut doc) = (Stats::default(), letter());
        assert_eq!(stats.whole(&doc), None);
        assert!(!stats.idle(&doc, 1), "one step does not count it all");
        assert_eq!(stats.whole(&doc), None);
        // A block counted already changes, and one goes, before the rest is counted.
        doc.blocks[0] = Block::text("title", BlockKind::Heading { level: 1 }, "Roof");
        doc.blocks.remove(1);
        let blocks = [BlockId::new("title"), BlockId::new("first")].into();
        stats.edited(&Change { blocks, structure: true, ..Change::default() });
        let stepped = whole(&mut stats, &doc, 1);
        assert_eq!(stepped, whole(&mut Stats::default(), &doc, usize::MAX), "as a count in one step");
        assert!(!stats.idle(&doc, 1), "nothing is left to count");
    }

    #[test]
    fn a_selection_counts_what_lies_between_its_ends_whichever_way_it_was_made() {
        let (mut stats, doc) = (Stats::default(), letter());
        whole(&mut stats, &doc, usize::MAX);
        // Where the selection starts and ends, and the words and paragraphs in it.
        let cases = [
            (("first", 0), ("first", 7), Some((1, 1))),
            (("first", 8), ("first", 33), Some((6, 1))),
            (("title", 5), ("first", 12), Some((1 + 2, 1))),
            (("title", 0), ("last", 5), Some((2 + 7 + 2 + 1, 2))),
            (("first", 4), ("first", 4), None),
            (("gone", 0), ("first", 4), None),
        ];
        for (from, to, expected) in cases {
            for (anchor, head) in [(from, to), (to, from)] {
                let selection = Selection { anchor: Pos::new(anchor.0, anchor.1), head: Pos::new(head.0, head.1) };
                let picked = stats.picked(&doc, Some(&selection));
                assert_eq!(picked.map(|picked| (picked.words, picked.paragraphs)), expected, "{from:?} to {to:?}");
            }
        }
    }

    #[test]
    fn the_line_says_the_words_and_the_time_or_what_is_selected() {
        let of = |words| Counts { words, chars: words * 6, ..Counts::default() };
        // The words of the document, those selected, and the line.
        let cases = [
            (0, None, "0 words"),
            (1, None, "1 word  \u{b7}  1 min read"),
            (442, None, "442 words  \u{b7}  2 min read"),
            (12_345, None, "12,345 words  \u{b7}  54 min read"),
            (442, Some(12), "12 of 442 words  \u{b7}  72 characters"),
            (1_000_000, Some(1000), "1,000 of 1,000,000 words  \u{b7}  6,000 characters"),
        ];
        for (words, picked, expected) in cases {
            assert_eq!(line(&of(words), picked.map(of).as_ref()), expected);
        }
    }

    #[test]
    fn the_card_has_a_column_for_the_selection_only_when_there_is_one() {
        let (whole, picked) = (Counts { words: 442, ..Counts::default() }, Counts { words: 12, ..Counts::default() });
        let alone = rows(&whole, None);
        assert!(alone.iter().all(|(_, picked, _)| picked.is_none()));
        let times = |rows: &[(&str, Option<String>, String)], name| {
            rows.iter().find(|row| row.0 == name).map(|row| (row.1.clone(), row.2.clone()))
        };
        assert_eq!(times(&alone, "Reading time"), Some((None, "2 min".into())));
        let both = rows(&whole, Some(&picked));
        assert_eq!(times(&both, "Speaking time"), Some((Some("under 1 min".into()), "3 min".into())));
        assert_eq!(times(&both, "Words"), Some((Some("12".into()), "442".into())));
    }
}
