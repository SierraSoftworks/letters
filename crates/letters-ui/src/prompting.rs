//! A passage that the assistant writes where the author asks for one: the line its prompt is typed on, the
//! wait for it, and what there is to say when none comes. It goes into the document as a block that knows
//! where it came from (`generated.rs`), whose prompt can be edited and sent again.
//!
//! The page keeps an empty line where the passage is to go, and the box over it is the window's own: nothing
//! of it is in the document until there is an answer.

use std::collections::BTreeMap;

use accesskit::Role;
use letters_assist::{Piece, Prompt, Trouble};
use letters_editor::{Key, KeyEvent, Keymap};
use letters_model::{Block, BlockId, BlockKind, Body, Document, Generated};
use letters_render::Size;

use crate::asking::{self, CLAY, GROUND, INK, LINE, SOFT, Thinking, Who};
use crate::chatting;
use crate::comment::{Writing, Written};
use crate::element::Element;
use crate::icon::{self, Icon};
use crate::revising;
use crate::settings::{Section, Setting};
use crate::style::{Align, Edges, Justify};
use crate::text::{TextShaper, TextStyle};
use crate::tokens;
use crate::widgets::{Button, Side};
use crate::window::Message;

/// How far the box reaches past the text on either side, and the least it keeps from the window's edge.
const BESIDE: f32 = 16.0;
const EDGE: f32 = 4.0;
/// The room for the sparkle, and between what stands side by side.
const SIGN: f32 = 24.0;
const GAP: f32 = 10.0;
/// The room inside the prompt line, from its frame.
const LINE_ROOM: Edges = Edges { top: 10.0, right: 10.0, bottom: 10.0, left: 14.0 };
const FIELD: f32 = tokens::CONTROL_HEIGHT;
/// The room beside and over the text of the field on a block's card, from its frame.
const FRAMED: (f32, f32) = (10.0, 6.0);
/// How tall the head is that says what was asked for, and the room in it.
const HEAD: f32 = 40.0;
const HEAD_ROOM: Edges = Edges { top: 6.0, right: 8.0, bottom: 6.0, left: 12.0 };
/// The bars that stand for what is being written: how tall and how far apart, and what part of the line
/// each takes.
const BAR: f32 = 12.0;
const BARS: [f32; 4] = [0.88, 0.62, 0.74, 0.4];
/// How long the sparkle of a passage that just came keeps its colour, and how long that takes to go.
const GLOWS_MS: u64 = 1200;
const PALES_MS: u64 = 1800;
const FRAME_MS: u64 = 33;

pub(crate) const ASKS: &str = "What should go here?";
const QUIET: TextStyle = TextStyle::control().size(tokens::TEXT_XS).leading(1.35);
const TEXT: TextStyle = TextStyle::control().size(tokens::TEXT_SM).leading(1.4);

/// What the author does with the prompt of a passage.
#[derive(Clone, Debug, PartialEq)]
pub enum Prompting {
    /// Asks what is to be written on the caret's line, or on one of its own under what is there.
    Start,
    /// Edits the prompt of a passage that is in the document.
    Edit(BlockId),
    /// What the keyboard and the pointer do in the field.
    Wrote(Writing),
    Send,
    Stop,
    /// Sends a prompt again that was not answered, as it was.
    Retry,
    /// Goes back to the prompt that was not answered.
    Back,
    /// Puts the prompt away. What is in the document stays as it was.
    Leave,
    /// Shows the passage that came beside the one the author has edited.
    Compare,
}

enum Stage {
    Typing,
    /// The shell was asked, under this number.
    Waits(u64),
    /// It is here, and waits to go into the document.
    Came(Box<Piece>),
    Failed(Trouble),
}

struct Open {
    /// The empty line it is to take the place of, or the block it was written to before.
    block: BlockId,
    again: bool,
    /// Who is asked, or was last.
    who: Who,
    typed: Written,
    stage: Stage,
}

impl Open {
    fn said(&self) -> String {
        self.typed.plain().trim().to_owned()
    }
}

/// What is asked of the window.
pub(crate) enum Does {
    Nothing,
    /// Asks the shell, under this number.
    Ask(u64, Box<Prompt>),
    /// Lets go of what the shell was asked under this number.
    Stop(u64),
}

/// A passage that came, for the window to put into the document.
pub(crate) struct Came {
    /// The empty line, or the block that it is another version of.
    pub block: BlockId,
    pub said: String,
    pub who: Who,
    piece: Piece,
}

impl Came {
    /// The passage as a block of the document, and the pictures it shows by the names they go by. `None` when
    /// there is nothing in it. `asked` is who asked for it and when.
    pub fn made(
        &self,
        doc: &Document,
        (author, created): (&str, &str),
        new_id: &mut dyn FnMut() -> String,
    ) -> Option<(Block, BTreeMap<String, Vec<u8>>)> {
        let held = doc.blocks.iter().find(|block| block.id == self.block)?;
        let again = matches!(held.kind, BlockKind::Generated(_));
        // It links where the document does or the author said, and nowhere else.
        let known = chatting::links(&doc.blocks);
        let may = |link: &str| known.contains(link) || self.said.contains(link);
        let was = if again { held.body.blocks() } else { &[] };
        let (blocks, pictures) = revising::composed(&self.piece, was, &may, new_id);
        let made = Generated {
            prompt: self.said.clone(),
            assistant: self.who.to_string(),
            model: self.piece.model.clone(),
            author: author.to_owned(),
            created: created.to_owned(),
            digest: Generated::digest_of(&blocks),
        };
        let id = if again { held.id.clone() } else { BlockId::new(new_id()) };
        let page_break = again && held.page_break;
        let some = !blocks.is_empty();
        let kind = BlockKind::Generated(Box::new(made));
        let block = Block { body: Body::Blocks(blocks), page_break, ..Block::new(id, kind) };
        some.then_some((block, pictures))
    }
}

#[derive(Default)]
pub(crate) struct Prompts {
    open: Option<Open>,
    /// How many were asked for, which names each.
    asked: u64,
    /// Whether the box has just come to show something else, which is to be in view.
    pub fresh: bool,
    thinking: Thinking,
    /// The passage that came last, whose sparkle glows, since when, and how much of the glow is left.
    glows: Option<(BlockId, Option<u64>, f32)>,
    /// Whether the person asked for less motion.
    pub still: bool,
}

impl Prompts {
    /// Opens the prompt line in the place of an empty one. `who` is there to be asked.
    pub fn start(&mut self, line: BlockId, who: Who) -> Does {
        self.open(Open { block: line, again: false, who, typed: Written::default(), stage: Stage::Typing })
    }

    /// Opens the prompt that a block in the document was written to.
    pub fn edit(&mut self, block: BlockId, prompt: &str, who: Who, keys: &Keymap) -> Does {
        self.open(Open { block, again: true, who, typed: Written::holding(prompt, keys), stage: Stage::Typing })
    }

    fn open(&mut self, open: Open) -> Does {
        let does = self.end();
        (self.open, self.fresh) = (Some(open), true);
        does
    }

    /// Lets go of the prompt that is open, and of what was asked for.
    pub fn end(&mut self) -> Does {
        let number = self.number();
        self.open = None;
        number.map_or(Does::Nothing, Does::Stop)
    }

    fn number(&self) -> Option<u64> {
        match self.open.as_ref()?.stage {
            Stage::Waits(number) => Some(number),
            _ => None,
        }
    }

    /// Whether the assistant is writing a passage, which the pill tells of.
    pub fn waits(&self) -> bool {
        self.number().is_some()
    }

    /// The empty line of the page that the box stands over.
    pub fn line(&self) -> Option<&BlockId> {
        self.open.as_ref().filter(|open| !open.again).map(|open| &open.block)
    }

    /// The block in the document whose prompt is open.
    fn redone(&self, block: &BlockId) -> Option<&Open> {
        self.open.as_ref().filter(|open| open.again && open.block == *block)
    }

    /// The block in the document whose card stays out: for its prompt to be edited, or to say that there was
    /// no answer to it.
    pub fn pinned(&self) -> Option<&BlockId> {
        let stays = |open: &&Open| open.again && matches!(open.stage, Stage::Typing | Stage::Failed(_));
        self.open.as_ref().filter(stays).map(|open| &open.block)
    }

    /// The field, while it is typed in.
    pub fn typed(&mut self) -> Option<&mut Written> {
        self.open.as_mut().filter(|open| matches!(open.stage, Stage::Typing)).map(|open| &mut open.typed)
    }

    /// Does what the box or the card asked, but for opening a prompt and what is written in the field.
    /// `who` is there to be asked now.
    pub fn update(&mut self, asked: &Prompting, doc: &Document, who: Who) -> Does {
        let number = self.number();
        let Some(open) = &mut self.open else { return Does::Nothing };
        match (asked, &open.stage) {
            (Prompting::Send, Stage::Typing) | (Prompting::Retry, Stage::Failed(_)) => return self.send(doc, who),
            // The author has the prompt before them again. A block in the document is as it was.
            (Prompting::Stop, Stage::Waits(_)) if !open.again => open.stage = Stage::Typing,
            (Prompting::Stop, Stage::Waits(_)) | (Prompting::Leave, _) => return self.end(),
            (Prompting::Back, Stage::Failed(_)) => open.stage = Stage::Typing,
            _ => return Does::Nothing,
        }
        self.fresh = true;
        number.map_or(Does::Nothing, Does::Stop)
    }

    fn send(&mut self, doc: &Document, who: Who) -> Does {
        let Some(open) = &mut self.open else { return Does::Nothing };
        let said = open.said();
        let Some(after) = doc.blocks.iter().position(|block| block.id == open.block) else { return Does::Nothing };
        if said.is_empty() {
            return Does::Nothing;
        }
        // It is told of the document as that is without what the passage takes the place of.
        let mut passages = revising::passages(doc);
        passages.remove(after);
        self.asked += 1;
        (open.who, open.stage) = (who, Stage::Waits(self.asked));
        (self.thinking, self.fresh) = (Thinking::default(), true);
        Does::Ask(self.asked, Box::new(Prompt { passages, after, said }))
    }

    /// Lets go of a prompt whose card is shut, unless the assistant is at it.
    pub fn shut(&mut self) {
        if self.pinned().is_some() {
            self.open = None;
        }
    }

    /// Takes the answer to what was asked under this number. Returns whether it was waited for.
    pub fn answer(&mut self, number: u64, answer: Result<Piece, Trouble>) -> bool {
        let waits = self.number() == Some(number);
        let Some(open) = self.open.as_mut().filter(|_| waits) else { return false };
        open.stage = match answer {
            Ok(piece) => Stage::Came(Box::new(piece)),
            Err(why) => Stage::Failed(why),
        };
        self.fresh = true;
        true
    }

    /// The block whose passage waits to go into the document.
    pub fn arrived(&self) -> Option<&BlockId> {
        self.open.as_ref().filter(|open| matches!(open.stage, Stage::Came(_))).map(|open| &open.block)
    }

    /// Hands that passage over, which closes its prompt.
    pub fn take(&mut self) -> Option<Came> {
        self.arrived()?;
        let open = self.open.take()?;
        let said = open.said();
        let Stage::Came(piece) = open.stage else { return None };
        Some(Came { block: open.block, said, who: open.who, piece: *piece })
    }

    /// Has the prompt of a passage say that nothing of it can be used.
    pub fn refuse(&mut self, came: Came, again: bool, keys: &Keymap) {
        let Came { block, said, who, .. } = came;
        let typed = Written::holding(&said, keys);
        self.open = Some(Open { block, again, who, typed, stage: Stage::Failed(Trouble::Failed) });
    }

    /// Has the sparkle of a passage that just came glow for a moment.
    pub fn glow(&mut self, block: BlockId) {
        self.glows = (!self.still).then_some((block, None, 1.0));
    }

    /// How much of its colour the sparkle of a block has, from none to all. That of one that is being
    /// written again, or was, keeps it until the author has seen to it.
    pub fn lit(&self, block: &BlockId) -> f32 {
        if self.redone(block).is_some() {
            return 1.0;
        }
        self.glows.as_ref().filter(|(glows, ..)| glows == block).map_or(0.0, |(.., left)| *left)
    }

    /// Brings it up to date with an edit. A prompt goes with the line or the block it is for, and gives way
    /// to what someone writes on that line.
    pub fn edited(&mut self, doc: &Document) -> Does {
        let Some(open) = &self.open else { return Does::Nothing };
        let stands = doc.blocks.iter().any(|block| block.id == open.block && (open.again || is_empty(block)));
        if stands { Does::Nothing } else { self.end() }
    }

    /// Steps what moves. Returns when it wants to be drawn next.
    pub fn animate(&mut self, now_ms: u64) -> Option<u64> {
        let glows = self.glows.as_mut().and_then(|(_, since, left)| {
            let gone = now_ms.saturating_sub(*since.get_or_insert(now_ms));
            *left = 1.0 - gone.saturating_sub(GLOWS_MS) as f32 / PALES_MS as f32;
            let next = if gone < GLOWS_MS { now_ms + GLOWS_MS - gone } else { now_ms + FRAME_MS };
            (gone < GLOWS_MS + PALES_MS).then_some(next)
        });
        if glows.is_none() {
            self.glows = None;
        }
        let steps = self.waits() && !self.still;
        [glows, self.thinking.step(steps, now_ms)].into_iter().flatten().min()
    }
}

/// Whether a block is a line that nothing is written on.
pub(crate) fn is_empty(block: &Block) -> bool {
    block.kind == BlockKind::Paragraph && block.plain_text().is_empty()
}

fn send(asked: Prompting) -> Message {
    Message::Prompt(asked)
}

/// What is said of a passage that did not come, and what can be done about it.
fn trouble(why: Trouble) -> (String, Option<(Icon, &'static str, Message)>) {
    let does = match why {
        Trouble::Key | Trouble::Model => {
            Some((icon::SETTINGS, "Open Settings", Message::Settings(Setting::Show(Section::Assistant))))
        }
        Trouble::TooLong | Trouble::Declined => None,
        _ => Some((icon::REFRESH_CW, "Try again", send(Prompting::Retry))),
    };
    (chatting::says(why), does)
}

/// Where the box stands beside text that starts at `left`, in a page area `room` wide: its left edge and
/// its width.
pub(crate) fn place(left: f32, text: f32, room: f32) -> (f32, f32) {
    let start = (left - BESIDE).max(EDGE);
    (start, (left + text + BESIDE).min(room - EDGE) - start)
}

/// How wide the prompt is set in a box of this width.
pub(crate) fn typed(wide: f32) -> f32 {
    (wide - 2.0 - LINE_ROOM.horizontal() - SIGN - 2.0 * GAP - FIELD).max(1.0)
}

/// How wide it is set on a card with this much room.
pub(crate) fn on_card(room: f32) -> f32 {
    room - FIELD - tokens::SPACE_SM - 2.0 * FRAMED.0 - 2.0
}

/// The box over the page.
impl Prompts {
    /// The box, `wide` as it is, and how tall it stands. `field` is what the prompt is typed in.
    pub fn view(
        &self,
        wide: f32,
        field: Option<(Element<Message>, Size)>,
        shaper: &dyn TextShaper,
    ) -> Option<(Element<Message>, f32)> {
        let open = self.open.as_ref().filter(|open| !open.again)?;
        let tall =
            |text: &str, style: &TextStyle, width: f32| shaper.shape(text, style, Some(width)).size.height.ceil();
        let sparkle = || {
            let sign = Element::row().width(SIGN).align(Align::Center).justify(Justify::Center).decorative();
            sign.child(Element::icon(icon::SPARKLE, 16.0).fg(INK))
        };
        let frame = Element::column().width(wide).radius(tokens::RADIUS_CARD).role(Role::Group);
        if let Stage::Typing = open.stage {
            let (field, size) = field?;
            let high = (size.height + 12.0).max(FIELD);
            let field = Element::column()
                .padding(Edges::xy(0.0, (FIELD - size.height).max(12.0) / 2.0))
                .child(field.key("prompt").takes_focus());
            let go = asking::go(icon::SEND, "Ask", send(Prompting::Send)).disabled(open.typed.is_blank());
            let line =
                Element::row().height(high).gap(GAP).child(sparkle().height(FIELD)).child(field.grow(1.0)).child(go);
            let hint = format!("{} reads this document to answer. Enter to ask, Escape to leave.", open.who);
            let room = wide - 2.0 - LINE_ROOM.horizontal() - SIGN - GAP;
            let hinted = tall(&hint, &QUIET, room);
            let hint = Element::paragraph(hint, QUIET).width(room).height(hinted).fg(tokens::FG_MUTED);
            let hint = Element::column().padding(Edges { top: 4.0, left: SIGN + GAP, ..Edges::ZERO }).child(hint);
            let leaves = |event: &KeyEvent| (event.key == Key::Escape).then_some(send(Prompting::Leave));
            let high = 2.0 + LINE_ROOM.vertical() + high + 4.0 + hinted;
            let line = frame
                .height(high)
                .padding(LINE_ROOM)
                .bg(GROUND)
                .border(Edges::all(1.0), CLAY)
                .label("AI prompt")
                .on_key(leaves)
                .child(line)
                .child(hint);
            return Some((line, high));
        }

        let says = Element::text(open.said(), TEXT).shrink();
        let head = Element::row()
            .height(HEAD)
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .padding(HEAD_ROOM)
            .bg(GROUND)
            .border(Edges::bottom(1.0), LINE)
            .child(sparkle())
            .child(Element::row().grow(1.0).shrink().child(says));
        let frame = frame.border(Edges::all(1.0), LINE).bg(tokens::SURFACE).clip();
        let inside = wide - 2.0 - 2.0 * BESIDE;
        let Stage::Failed(why) = open.stage else {
            let pale = self.thinking.pale(self.still);
            let bar = |share: &f32| {
                let bar = Element::row().width((inside * share).round()).height(BAR).radius(4.0);
                bar.bg(SOFT).opacity(pale)
            };
            let bars = Element::column().gap(BAR).padding(Edges { bottom: 16.0, ..Edges::xy(BESIDE, 12.0) });
            let high = 2.0 + HEAD + 12.0 + 16.0 + (2.0 * BARS.len() as f32 - 1.0) * BAR;
            // It holds the keyboard while the author waits: what they type next is not for the line under it.
            let leaves = |event: &KeyEvent| (event.key == Key::Escape).then_some(send(Prompting::Stop));
            let dots = self.thinking.dots(self.still);
            let works = frame
                .key("writes")
                .height(high)
                .role(Role::Status)
                .label(format!("{} is writing", open.who))
                .on_key(leaves)
                .takes_focus()
                .child(head.child(
                    Element::row().padding(Edges { right: BESIDE - HEAD_ROOM.right, ..Edges::ZERO }).child(dots),
                ))
                .child(bars.decorative().children(BARS.iter().map(bar)));
            return Some((works, high));
        };
        let button = |icon, says: &str, asked| {
            Element::from(Button::icon_only(icon, says).subtle().small().on_press(send(asked)))
        };
        let head = head
            .child(button(icon::PENCIL, "Edit prompt", Prompting::Back).tooltip("Edit prompt", Side::Top))
            .child(button(icon::X, "Remove", Prompting::Leave).tooltip("Remove", Side::Top));
        let (says, does) = trouble(why);
        let does = does.map(|(icon, says, asked)| (asking::clay(Some(icon), says, asked), 132.0));
        let room = inside - 16.0 - GAP - does.as_ref().map_or(0.0, |(_, wide)| wide + GAP);
        let said = tall(&says, &TEXT, room);
        let high = said.max(FIELD);
        let line = Element::row()
            .height(high + 20.0)
            .align(Align::Center)
            .gap(GAP)
            .padding(Edges::xy(BESIDE, 10.0))
            .child(Element::icon(icon::TRIANGLE_ALERT, 16.0).fg(INK))
            .child(
                Element::paragraph(says.as_str(), TEXT).width(room).height(said).role(Role::Alert).label(says.as_str()),
            )
            .children(does.map(|(does, wide)| does.width(wide)));
        let failed = frame.key("failed").label("AI prompt").height(2.0 + HEAD + high + 20.0);
        Some((failed.child(head).child(line), 2.0 + HEAD + high + 20.0))
    }
}

/// What the card of a block in the document shows while its prompt is open.
pub(crate) struct OnCard {
    /// The button at the end of its head.
    pub button: Element<Message>,
    /// What stands in place of the prompt and of what can be done with the block. `None` while those show.
    pub inside: Option<Element<Message>>,
    /// Whether the card stays out while the pointer is elsewhere.
    pub stays: bool,
}

/// The card of a block that is there.
impl Prompts {
    /// What the card of this block shows, for an author who may ask for it again. `field` is what the
    /// prompt is typed in.
    pub fn on_card(&self, block: &BlockId, field: Option<(Element<Message>, Size)>) -> Option<OnCard> {
        let button = |icon, says: &str, asked| {
            Element::from(Button::icon_only(icon, says).subtle().small().on_press(send(asked))).tooltip(says, Side::Top)
        };
        let edit = |asked| button(icon::PENCIL, "Edit prompt", asked);
        let Some(open) = self.redone(block) else {
            // One at a time: the one that is being written is not let go for another.
            let button = edit(Prompting::Edit(block.clone()));
            return (!self.waits()).then_some(OnCard { button, inside: None, stays: false });
        };
        let prompt = || Element::paragraph(open.said(), TEXT);
        let quiet = |says: &str| Element::paragraph(says, QUIET).fg(tokens::FG_MUTED);
        let column = Element::column().gap(tokens::SPACE_SM);
        let (button, inside) = match &open.stage {
            Stage::Typing => {
                let (field, size) = field?;
                let leaves = |event: &KeyEvent| (event.key == Key::Escape).then_some(send(Prompting::Leave));
                let field = Element::column()
                    .width(size.width + 2.0 * FRAMED.0 + 2.0)
                    .padding(Edges::xy(FRAMED.0, FRAMED.1))
                    .border(Edges::all(1.0), tokens::LINE_STRONG)
                    .radius(tokens::RADIUS_CONTROL)
                    .bg(tokens::SURFACE)
                    .child(field.key("prompt").height(size.height.max(40.0)).takes_focus());
                let go = asking::go(icon::SEND, "Generate again", send(Prompting::Send));
                let go = go.disabled(open.typed.is_blank()).tooltip("Generate again", Side::Top);
                let row = Element::row().align(Align::End).gap(tokens::SPACE_SM).child(field).child(go);
                let inside = column.on_key(leaves).child(row).child(quiet("Enter to generate again, Escape to leave."));
                (button(icon::X, "Leave the prompt as it was", Prompting::Leave), inside)
            }
            Stage::Waits(_) => {
                let says = format!("{} is writing this again", open.who);
                let dots = Element::row().height(asking::DOTS).role(Role::Status).label(says);
                let dots = dots.child(self.thinking.dots(self.still));
                (button(icon::SQUARE, "Stop", Prompting::Stop), column.child(prompt()).child(dots))
            }
            Stage::Came(_) => {
                let says = format!("{} wrote this again. Your edits stay until you choose.", open.who);
                let compare = asking::clay(None, "Compare", send(Prompting::Compare));
                (edit(Prompting::Edit(block.clone())), column.child(prompt()).child(quiet(&says)).child(compare))
            }
            Stage::Failed(why) => {
                let (says, does) = trouble(*why);
                let said = Element::paragraph(says.as_str(), TEXT).role(Role::Alert).label(says.as_str());
                let does = does.map(|(icon, says, asked)| asking::clay(Some(icon), says, asked));
                (edit(Prompting::Back), column.child(prompt()).child(said).children(does))
            }
        };
        Some(OnCard { button, inside: Some(inside), stays: matches!(open.stage, Stage::Typing | Stage::Failed(_)) })
    }
}
