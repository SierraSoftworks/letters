//! The writing stats: the line that counts the document at the edge of the page, the card with the rest,
//! who sees them, and the setting that takes them away.

use letters_test::{Found, Harness, Role};
use letters_ui::{Access, Request, Settings};

const LETTER: &str = "# Roof repairs\n\nHarland Roofing sent a quote for the north slope. It is high.\n";
/// The words of the letter.
const WORDS: usize = 14;
const NAME: &str = "Writing stats";

/// What a person does in the window.
type Act = fn(&mut Harness);

/// The letter in a window `across` wide, which someone writes.
fn letter(across: f32) -> Harness {
    let mut window = Harness::doc(LETTER);
    window.resize(across, 900.0);
    rest(&mut window);
    window
}

/// Lets the window count the document, which it does a little at a time while nothing else happens.
fn rest(window: &mut Harness) {
    for _ in 0..1000 {
        let again = window.ui().animate(0);
        window.paint();
        if again != Some(0) {
            return;
        }
    }
    panic!("the window never rests");
}

/// Where the page is in the window.
fn page(window: &mut Harness) -> Found {
    window.controls().into_iter().find(|found| found.role == Role::Document).expect("the window shows its page")
}

/// The lines of stats the window shows, top first.
fn lines(window: &mut Harness) -> Vec<Found> {
    let mut lines: Vec<Found> =
        window.controls().into_iter().filter(|found| found.role == Role::Button && found.name == NAME).collect();
    lines.sort_by(|a, b| a.bounds.y.total_cmp(&b.bounds.y));
    lines
}

/// What the one line the window shows says.
fn said(window: &mut Harness) -> String {
    let lines = lines(window);
    assert_eq!(lines.len(), 1, "{lines:?}");
    lines[0].description.clone().unwrap_or_default()
}

#[test]
fn a_wide_window_counts_the_document_in_its_bottom_corner() {
    let mut window = letter(1440.0);
    let lines = lines(&mut window);
    let [line] = &lines[..] else { panic!("one line of stats shows, not {lines:?}") };
    assert_eq!(line.description.as_deref(), Some(format!("{WORDS} words  \u{b7}  1 min read").as_str()));
    // It keeps as far from the side of the window as from its foot, left of the page.
    let (left, under) = (line.bounds.x, 900.0 - (line.bounds.y + line.bounds.height));
    assert!((left - under).abs() <= 6.0 && left < 60.0, "{:?}", line.bounds);
    let page = page(&mut window).bounds;
    assert!(line.bounds.y > page.y + page.height / 2.0, "{:?} in {page:?}", line.bounds);
}

#[test]
fn a_long_document_opens_before_it_is_counted_and_is_counted_while_the_window_rests() {
    let paragraph = "Harland Roofing sent a quote for the north slope. It is high.\n\n";
    let mut window = Harness::doc(&paragraph.repeat(1000));
    window.resize(1440.0, 900.0);
    window.paint();
    assert_eq!(lines(&mut window).len(), 0, "the first frame does not wait for the count");
    rest(&mut window);
    assert!(said(&mut window).starts_with("12,000 words"), "{}", said(&mut window));
}

#[test]
fn the_line_follows_what_is_written_and_what_is_selected() {
    // What the person does, and what the line says then.
    let cases: [(&str, Act, String); 3] = [
        ("typing", |window| _ = window.type_text("Two more "), format!("{} words  \u{b7}  1 min read", WORDS + 2)),
        (
            "a selection",
            |window| _ = window.select("Harland Roofing"),
            format!("2 of {WORDS} words  \u{b7}  15 characters"),
        ),
        ("everything deleted", |window| _ = window.key("Mod+A").key("Backspace"), "0 words".into()),
    ];
    for (name, act, expected) in cases {
        let mut window = letter(1440.0);
        act(&mut window);
        assert_eq!(said(&mut window), expected, "{name}");
    }
}

#[test]
fn a_window_with_no_room_beside_the_page_has_the_line_above_and_below_the_text() {
    let mut window = letter(700.0);
    let lines = lines(&mut window);
    let [above, below] = &lines[..] else { panic!("two lines of stats show, not {lines:?}") };
    assert_eq!(above.description, below.description);
    // Both start where the text does, with the text between them.
    let texts = window.paint().items.into_iter().filter_map(|item| match item {
        letters_render::Item::Glyphs { size, origin, .. } if size > 14.0 => Some(origin),
        _ => None,
    });
    let texts: Vec<_> = texts.collect();
    let (first, last) =
        (texts.iter().map(|at| at.y).fold(f32::MAX, f32::min), texts.iter().map(|at| at.y).fold(0.0, f32::max));
    assert!(
        above.bounds.y + above.bounds.height < first && below.bounds.y > last,
        "{above:?} {below:?} {first} {last}"
    );
    assert!((above.bounds.x - below.bounds.x).abs() < 0.5 && above.bounds.x > 24.0, "{above:?} {below:?}");
}

#[test]
fn resting_the_pointer_on_the_line_shows_the_rest_until_it_leaves() {
    for across in [1440.0, 700.0] {
        let mut window = letter(across);
        window.assert_closed(Role::Dialog, NAME);
        window.hover(Role::Button, NAME).assert_open(Role::Dialog, NAME);
        let shown: Vec<String> = window.controls().into_iter().map(|found| found.name).collect();
        for counted in
            ["Words", "Characters", "Without spaces", "Sentences", "Paragraphs", "Reading time", "Speaking time"]
        {
            assert!(shown.iter().any(|name| name == counted), "{counted} is not on the card at {across}");
        }
        // The page is still written on.
        window.type_text("X");
        assert!(window.markdown().contains('X'));
        let page = page(&mut window).center();
        window.hover_at(page).assert_closed(Role::Dialog, NAME);
    }
}

#[test]
fn the_card_has_the_selection_beside_the_document() {
    let mut window = letter(1440.0);
    window.select("Harland Roofing").hover(Role::Button, NAME).assert_open(Role::Dialog, NAME);
    let shown: Vec<String> = window.controls().into_iter().map(|found| found.name).collect();
    assert!(shown.iter().any(|name| name == "Selection") && shown.iter().any(|name| name == "Document"), "{shown:?}");
}

#[test]
fn only_someone_who_writes_the_page_sees_the_stats() {
    // Where the stats do not show.
    let cases: [(&str, Act); 4] = [
        ("for a reader", |window| window.ui().set_access(Access::Reads)),
        ("for a commenter", |window| window.ui().set_access(Access::Comments)),
        ("in Print view", |window| _ = window.key("Mod+P")),
        ("with the setting off", |window| {
            window.ui().set_settings(Settings { hide_stats: true, ..Settings::default() })
        }),
    ];
    for across in [1440.0, 700.0] {
        for (name, act) in cases {
            let mut window = letter(across);
            act(&mut window);
            assert_eq!(lines(&mut window).len(), 0, "{name} at {across}");
        }
    }
}

#[test]
fn the_settings_have_a_switch_for_the_stats() {
    let mut window = letter(1440.0);
    window.key("Mod+,").assert_open(Role::Dialog, "Settings");
    assert_eq!(window.find(Role::Switch, NAME).and_then(|switch| switch.toggled), Some(true));
    // Off, and on again.
    for hide_stats in [true, false] {
        window.click(Role::Switch, NAME);
        let expected = Settings { hide_stats, ..Settings::default() };
        assert_eq!(window.ui().take_requests(), [Request::Settings(expected)]);
        assert_eq!(window.find(Role::Switch, NAME).and_then(|switch| switch.toggled), Some(!hide_stats));
        assert_eq!(lines(&mut window).len(), usize::from(!hide_stats));
    }
}
