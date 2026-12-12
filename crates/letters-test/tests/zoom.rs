//! The zoom of the page and the width it may grow to: the control that floats over the page, the keys, the
//! setting, and the page they make.

use letters_render::{Item, Point, Rect};
use letters_test::{Harness, Role};
use letters_ui::{PageWidth, Request, Settings};

const LETTER: &str = "# Roof repairs\n\nHarland Roofing sent a quote for the north slope.\n\n```\nfn total() {}\n```\n";

/// What a person does in the window.
type Act = fn(&mut Harness);

/// A letter in a window `across` wide, with the page zoomed and as wide as was set.
fn letter(zoom: Option<u16>, page_width: PageWidth, across: f32) -> Harness {
    let mut window = Harness::doc(LETTER);
    window.resize(across, 900.0);
    window.ui().set_settings(Settings { zoom, page_width, ..Settings::default() });
    window
}

fn zoomed(zoom: Option<u16>) -> Harness {
    letter(zoom, PageWidth::Standard, 1280.0)
}

/// The largest type the window shows, which is the letter's heading, with where its first line starts.
fn heading(window: &mut Harness) -> (f32, Point) {
    let runs = window.paint().items.into_iter().filter_map(|item| match item {
        Item::Glyphs { size, origin, .. } => Some((size, origin)),
        _ => None,
    });
    runs.max_by(|a, b| a.0.total_cmp(&b.0)).expect("the window shows text")
}

/// The box behind the letter's code, which is as wide as the page: the widest thing with round corners.
fn code_box(window: &mut Harness) -> Rect {
    let boxes = window.paint().items.into_iter().filter_map(|item| match item {
        Item::Fill { rect, radius, .. } if radius > 0.0 => Some(rect),
        _ => None,
    });
    boxes.max_by(|a, b| a.width.total_cmp(&b.width)).expect("the page shows its code")
}

fn press_slider(window: &mut Harness, along: f32) {
    let slider = window.find(Role::Slider, "Zoom").expect("the zoom has a slider").bounds;
    window.click_at(Point { x: slider.x + slider.width * along, y: slider.y + slider.height / 2.0 });
}

#[test]
fn the_control_and_the_keys_step_the_zoom_and_the_shell_is_told() {
    // The zoom before, what the person does, and the zoom after.
    let cases: [(Option<u16>, &str, Act, Option<u16>); 11] = [
        (None, "the button that zooms in", |window| _ = window.click(Role::Button, "Zoom in"), Some(110)),
        (None, "the button that zooms out", |window| _ = window.click(Role::Button, "Zoom out"), Some(90)),
        (None, "the key that zooms in", |window| _ = window.key("Mod+="), Some(110)),
        (None, "the plus on that key", |window| _ = window.key("Mod+Shift+="), Some(110)),
        (Some(150), "the key that zooms out", |window| _ = window.key("Mod+-"), Some(125)),
        (Some(150), "the key for the page's own size", |window| _ = window.key("Mod+0"), None),
        (Some(150), "the percent", |window| _ = window.click(Role::Button, "150%"), None),
        (Some(90), "a step back to the page's own size", |window| _ = window.click(Role::Button, "Zoom in"), None),
        (None, "the end of the slider", |window| press_slider(window, 0.99), Some(400)),
        (None, "the start of the slider", |window| press_slider(window, 0.01), Some(50)),
        (
            Some(200),
            "the command",
            |window| _ = window.key("Mod+Shift+P").type_text("Zoom out").key("Enter"),
            Some(175),
        ),
    ];
    for (before, name, act, after) in cases {
        let mut window = zoomed(before);
        act(&mut window);
        let expected = Settings { zoom: after, ..Settings::default() };
        assert_eq!(window.ui().take_requests(), [Request::Settings(expected.clone())], "{name}");
        assert_eq!(*window.ui().settings(), expected, "{name}");
        let percent = format!("{}%", after.unwrap_or(100));
        assert_eq!(window.find(Role::Slider, "Zoom").and_then(|slider| slider.value), Some(percent), "{name}");
    }
}

#[test]
fn the_zoom_stops_at_its_ends() {
    // The zoom, the button that leads no further, and the key that does what it would.
    for (zoom, button, key) in [(400, "Zoom in", "Mod+="), (50, "Zoom out", "Mod+-")] {
        let mut window = zoomed(Some(zoom));
        assert!(window.find(Role::Button, button).expect("the control shows").disabled, "{button} at {zoom}");
        window.key(key);
        assert_eq!(window.ui().take_requests(), [], "{key} at {zoom}");
        assert_eq!(window.ui().settings().zoom, Some(zoom));
    }
}

#[test]
fn a_zoomed_page_is_the_page_larger_and_is_written_on_where_it_is_pressed() {
    let (own, _) = heading(&mut zoomed(None));
    for zoom in [None, Some(50), Some(200), Some(400)] {
        let mut window = zoomed(zoom);
        let times = f32::from(zoom.unwrap_or(100)) / 100.0;
        let (size, starts) = heading(&mut window);
        assert!((size - own * times).abs() < 0.01, "the heading is {size} at {zoom:?}, and {own} at its own size");

        // A press on the heading's first letter puts the caret in the heading.
        window.click_at(Point { x: starts.x + 1.0, y: starts.y - size / 3.0 }).type_text("X");
        let written = window.markdown();
        let first = written.lines().next().unwrap_or_default();
        assert!(first == "# XRoof repairs" || first == "# RXoof repairs", "{first:?} at {zoom:?}");
        assert!(written.contains("\nHarland Roofing sent a quote for the north slope.\n"), "at {zoom:?}");
    }
}

#[test]
fn the_page_is_as_wide_as_was_set_and_never_wider_than_the_window() {
    // A window 2400 across leaves the page 2352 between its gutters. The text of the letter's paper is 604.
    let cases = [
        (PageWidth::Standard, None, 604.0),
        (PageWidth::Standard, Some(200), 1208.0),
        (PageWidth::Standard, Some(400), 2352.0),
        (PageWidth::Wide, None, 1200.0),
        (PageWidth::Wide, Some(150), 1800.0),
        (PageWidth::Wide, Some(300), 2352.0),
        (PageWidth::Full, None, 2160.0),
        (PageWidth::Full, Some(200), 2160.0),
    ];
    for (page_width, zoom, across) in cases {
        let mut window = letter(zoom, page_width, 2400.0);
        let code = code_box(&mut window);
        assert!((code.width - across).abs() < 1.0, "{page_width:?} at {zoom:?} is {} across", code.width);
        // The page stands in the middle of the window.
        assert!((code.x + code.width / 2.0 - 1200.0).abs() < 1.0, "{page_width:?} at {zoom:?} starts at {}", code.x);
    }
}

#[test]
fn the_width_of_the_page_is_set_in_the_settings() {
    for (button, page_width) in [("Wide", PageWidth::Wide), ("Full width", PageWidth::Full)] {
        let mut window = zoomed(None);
        window.key("Mod+,").assert_open(Role::Dialog, "Settings").click(Role::Button, button);
        let expected = Settings { page_width, ..Settings::default() };
        assert_eq!(window.ui().take_requests(), [Request::Settings(expected.clone())], "{button}");
        assert_eq!(window.find(Role::Button, button).and_then(|button| button.toggled), Some(true), "{button}");

        // The page's own width is the one nothing is kept for.
        window.click(Role::Button, "Default");
        assert_eq!(window.ui().take_requests(), [Request::Settings(Settings::default())], "{button}");
    }
}

#[test]
fn paper_is_never_zoomed() {
    let sheet = |zoom| {
        let mut window = zoomed(zoom);
        window.key("Mod+P").assert_closed(Role::Group, "Zoom");
        heading(&mut window).0
    };
    assert_eq!(sheet(Some(200)), sheet(None));

    // Back on the page, the zoom is as it was.
    let mut window = zoomed(Some(200));
    let (before, _) = heading(&mut window);
    window.key("Mod+P").key("Escape").assert_open(Role::Group, "Zoom");
    assert_eq!(heading(&mut window).0, before);
}
