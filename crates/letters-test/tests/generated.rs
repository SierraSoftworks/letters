//! What an assistant wrote, in the window: the sparkle beside it, the card that says where it came from,
//! and turning it into plain content.

use letters_model::{Block, BlockId, BlockKind, Body, Document, Generated};
use letters_render::{Item, Point};
use letters_test::{Found, Harness, Role};
use letters_ui::{Access, Settings};

const SPARKLE: &str = "Generated with AI. Show the prompt.";
const CARD: &str = "Where this came from";
const PLAIN: &str = "Convert to plain content";
const PROMPT: &str = "What the neighbours need to know";

/// What a person does in the window.
type Act = fn(&mut Harness);

/// A letter whose second and third paragraphs an assistant wrote.
fn letter() -> Document {
    let paragraph = |id: &str, text: &str| Block::text(id, BlockKind::Paragraph, text);
    let made = Generated {
        prompt: PROMPT.into(),
        assistant: "Claude".into(),
        author: "Alice Moreau".into(),
        ..Generated::default()
    };
    let inside = vec![paragraph("b", "The scaffolding goes up on Friday."), paragraph("c", "It blocks the side gate.")];
    let made = Block { body: Body::Blocks(inside), ..Block::new("g", BlockKind::Generated(Box::new(made))) };
    let blocks = vec![paragraph("a", "Roof repairs"), made, paragraph("d", "Yours, Alice")];
    Document { blocks, ..Document::default() }
}

fn window(across: f32) -> Harness {
    let mut window = Harness::open(letter());
    window.resize(across, 900.0);
    window
}

fn sparkles(window: &mut Harness) -> Vec<Found> {
    window.controls().into_iter().filter(|found| found.role == Role::Button && found.name == SPARKLE).collect()
}

/// Where the lines of the page start, top first.
fn lines(window: &mut Harness) -> Vec<Point> {
    let texts = window.paint().items.into_iter().filter_map(|item| match item {
        Item::Glyphs { size, origin, .. } if size > 14.0 => Some(origin),
        _ => None,
    });
    let mut lines: Vec<Point> = texts.collect();
    lines.sort_by(|a, b| a.y.total_cmp(&b.y));
    lines.dedup_by(|a, b| (a.y - b.y).abs() < 1.0);
    lines
}

#[test]
fn a_sparkle_stands_in_the_margin_beside_the_first_line() {
    for across in [1440.0, 900.0, 480.0] {
        let mut window = window(across);
        let found = sparkles(&mut window);
        let [sparkle] = &found[..] else { panic!("one sparkle shows at {across}, not {found:?}") };
        let line = lines(&mut window)[1];
        let bounds = sparkle.bounds;
        assert!(bounds.x >= 0.0 && bounds.x + bounds.width <= line.x, "{bounds:?} beside {line:?} at {across}");
        assert!(bounds.y < line.y && line.y < bounds.y + bounds.height, "{bounds:?} beside {line:?} at {across}");
    }
}

#[test]
fn everyone_who_writes_the_document_sees_it_and_nobody_else() {
    // Who or where, and how many sparkles show.
    let cases: [(&str, Act, usize); 5] = [
        ("with the assistant off", |window| window.ui().set_settings(Settings::default()), 1),
        ("with it on", |window| window.ui().set_settings(Settings { assistant: true, ..Settings::default() }), 1),
        ("for a reader", |window| window.ui().set_access(Access::Reads), 0),
        ("for a commenter", |window| window.ui().set_access(Access::Comments), 0),
        ("in Print view", |window| _ = window.key("Mod+P"), 0),
    ];
    for (name, act, expected) in cases {
        let mut window = window(1440.0);
        act(&mut window);
        assert_eq!(sparkles(&mut window).len(), expected, "{name}");
    }
}

#[test]
fn resting_on_the_sparkle_shows_the_prompt_for_as_long_as_the_pointer_is_there() {
    for across in [1440.0, 480.0] {
        let mut window = window(across);
        window.assert_closed(Role::Dialog, CARD);
        window.hover(Role::Button, SPARKLE).assert_open(Role::Dialog, CARD);
        let shown: Vec<String> = window.controls().into_iter().map(|found| found.name).collect();
        for says in ["Claude", "for Alice Moreau", PROMPT] {
            assert!(shown.iter().any(|name| name == says), "{says:?} is not among {shown:?}");
        }
        // The pointer can go on to the button on the card.
        window.hover(Role::Button, PLAIN).assert_open(Role::Dialog, CARD);
        window.hover_at(Point { x: across / 2.0, y: 700.0 }).assert_closed(Role::Dialog, CARD);
    }
}

#[test]
fn a_press_shows_the_card_until_escape() {
    let mut window = window(1440.0);
    window.click(Role::Button, SPARKLE).assert_open(Role::Dialog, CARD);
    window.key("Escape").assert_closed(Role::Dialog, CARD);
}

#[test]
fn it_is_turned_into_plain_content_and_back() {
    let mut window = window(1440.0);
    let before = window.markdown();
    window.hover(Role::Button, SPARKLE).click(Role::Button, PLAIN);
    window.assert_closed(Role::Dialog, CARD).assert_markdown(&before);
    assert_eq!(sparkles(&mut window).len(), 0);
    assert!(window.editor().doc().block(&BlockId::new("g")).is_none(), "the prompt is gone");
    window.key("Mod+Z");
    assert_eq!(sparkles(&mut window).len(), 1);
    assert_eq!(window.editor().doc().blocks, letter().blocks);
}
