//! Look up: the card that says what the selected word means, the same beside a correction, and the search
//! that finds a word however it was spelt.

use letters_render::Point;
use letters_test::{Found, Harness, Role};

const LETTER: &str = "The weather here is volatile and the quik fox knows it.\n\nA plain line.\n";
const CARD: &str = "Definition";
const SEARCH: &str = "Look up";
const MENU: &str = "Context menu";

fn letter() -> Harness {
    let mut window = Harness::doc(LETTER);
    window.resize(1100.0, 800.0);
    window.paint();
    window
}

/// Selects `text` and gives a point on it.
fn on(window: &mut Harness, text: &str) -> Point {
    window.select(text).paint();
    let caret = window.ui().caret_rect().expect("the page shows where the selection ends");
    Point { x: caret.x - 6.0, y: caret.y + caret.height / 2.0 }
}

/// Lets `ms` pass in small steps, as frames do.
fn wait(window: &mut Harness, ms: u64) {
    for _ in 0..ms / 50 {
        window.advance(50).paint();
    }
}

/// Everything written inside the element `role` names.
fn written(window: &mut Harness, role: Role, name: &str) -> String {
    let within = window.find(role, name).unwrap_or_else(|| panic!("no {name}")).bounds;
    let inside = |found: &Found| {
        let at = found.center();
        within.x <= at.x && at.x <= within.x + within.width && within.y <= at.y && at.y <= within.y + within.height
    };
    let names = window
        .controls()
        .into_iter()
        .filter(inside)
        .flat_map(|found| [found.name, found.value.unwrap_or_default(), found.description.unwrap_or_default()]);
    names.collect::<Vec<_>>().join("\n")
}

/// The words the search lists.
fn matches(window: &mut Harness) -> Vec<String> {
    window.controls().into_iter().filter(|found| found.role == Role::ListBoxOption).map(|found| found.name).collect()
}

#[test]
fn a_selected_word_says_what_it_means_once_the_pointer_rests_on_it() {
    let mut window = letter();
    let at = on(&mut window, "volatile");
    window.assert_closed(Role::Dialog, CARD);
    window.hover_at(at);
    wait(&mut window, 100);
    window.assert_closed(Role::Dialog, CARD);
    wait(&mut window, 600);
    window.assert_open(Role::Dialog, CARD);
    let card = written(&mut window, Role::Dialog, CARD);
    assert!(card.contains("volatile") && card.contains("(adj"), "{card}");
    assert!(card.contains('/'), "it says how the word is said: {card}");
    // It stays while the pointer is on it, and goes a little after the pointer left both.
    let inside = window.find(Role::Dialog, CARD).expect("the card").center();
    window.hover_at(inside);
    wait(&mut window, 1000);
    window.assert_open(Role::Dialog, CARD);
    window.hover_at(Point { x: 20.0, y: 700.0 });
    wait(&mut window, 800);
    window.assert_closed(Role::Dialog, CARD);
}

#[test]
fn the_pointer_shows_no_card_where_there_is_no_one_word_to_explain() {
    // What is selected, and where the pointer rests.
    let cases =
        [("volatile", "plain"), ("weather here is volatile and the quik", "volatile"), ("is volatile", "volatile")];
    for (selected, rests) in cases {
        let mut window = letter();
        let at = on(&mut window, rests);
        on(&mut window, selected);
        window.hover_at(at);
        wait(&mut window, 1500);
        window.assert_closed(Role::Dialog, CARD);
    }
}

#[test]
fn the_selection_tools_open_the_card_and_escape_puts_it_away() {
    let mut window = letter();
    on(&mut window, "volatile");
    window.click(Role::Button, SEARCH).assert_open(Role::Dialog, CARD);
    // Asked for by its button it does not wait on the pointer.
    window.hover_at(Point { x: 20.0, y: 700.0 });
    wait(&mut window, 1500);
    window.assert_open(Role::Dialog, CARD);
    window.key("Escape").assert_closed(Role::Dialog, CARD);
    assert!(window.editor().selection().is_some_and(|selection| !selection.is_caret()), "the word stays selected");
    // The button is there for a few words too, and for nothing longer.
    on(&mut window, "is volatile");
    assert!(window.find(Role::Button, SEARCH).is_some());
    on(&mut window, "weather here is volatile and the quik");
    assert!(window.find(Role::Button, SEARCH).is_none());
}

#[test]
fn a_word_the_dictionary_lacks_says_so() {
    let mut window = Harness::doc("They went doomscrolling again.");
    window.resize(1100.0, 800.0);
    on(&mut window, "doomscrolling");
    window.click(Role::Button, SEARCH).assert_open(Role::Dialog, CARD);
    let card = written(&mut window, Role::Dialog, CARD);
    assert!(card.contains("doomscrolling") && card.contains("No entry"), "{card}");
}

#[test]
fn the_menu_looks_a_word_up_and_says_what_a_correction_means() {
    let mut window = letter();
    wait(&mut window, 3000);
    let at = on(&mut window, "quik");
    window.secondary_click_at(at).assert_open(Role::Menu, MENU);
    window.assert_closed(Role::Dialog, CARD);
    let quick =
        window.controls().into_iter().find(|found| found.name.starts_with("quick")).expect("the correction").center();
    window.hover_at(quick);
    wait(&mut window, 500);
    let all = written(&mut window, Role::Window, "Letters");
    assert!(all.contains("(adj"), "the correction's entry shows beside it: {all}");
    // The menu's own row opens the search on the word.
    let row = window
        .controls()
        .into_iter()
        .find(|found| found.name.starts_with("Look up \u{201c}quik"))
        .expect("the row")
        .center();
    window.click_at(row).assert_closed(Role::Menu, MENU).assert_open(Role::Dialog, SEARCH);
    assert!(matches(&mut window).iter().any(|word| word.starts_with("quick")), "{:?}", matches(&mut window));
}

#[test]
fn the_search_finds_a_word_however_it_was_spelt() {
    // What is typed, and the word that must be among the first few.
    let cases =
        [("volat", "volatile"), ("nesesary", "necessary"), ("fenomenon", "phenomenon"), ("skedule", "schedule")];
    for (typed, word) in cases {
        let mut window = letter();
        window.key("Mod+D").assert_open(Role::Dialog, SEARCH);
        window.type_text(typed);
        let found = matches(&mut window);
        assert!(found.iter().take(5).any(|found| found.starts_with(word)), "{typed}: {found:?}");
        window.key("Escape").assert_closed(Role::Dialog, SEARCH);
    }
    let mut window = letter();
    window.key("Mod+D").type_text("zzxqjv");
    assert!(matches(&mut window).is_empty());
    assert!(written(&mut window, Role::Dialog, SEARCH).contains("No entry"));
}

#[test]
fn an_entry_leads_to_the_words_like_it_and_one_of_them_takes_the_selected_words_place() {
    let mut window = letter();
    on(&mut window, "volatile");
    window.key("Mod+D").assert_open(Role::Dialog, SEARCH);
    let entry = written(&mut window, Role::Dialog, SEARCH);
    assert!(entry.contains("(adj") && entry.contains("Open English WordNet"), "{entry}");
    // The entry of the selected word has nothing to put in its place.
    assert!(!entry.contains("Replace"), "{entry}");
    window.click(Role::Button, "explosive");
    assert!(written(&mut window, Role::Dialog, SEARCH).contains("explosive"));
    window.click(Role::Button, "Back");
    window.click(Role::Button, "explosive");
    window.click(Role::Button, "Replace \u{201c}volatile\u{201d} with \u{201c}explosive\u{201d}");
    window.assert_closed(Role::Dialog, SEARCH);
    assert!(window.markdown().contains("is explosive and"), "{}", window.markdown());
}

#[test]
fn someone_who_only_reads_looks_words_up_and_changes_none() {
    let mut window = letter();
    window.ui().set_access(letters_ui::Access::Reads);
    on(&mut window, "volatile");
    window.key("Mod+D").assert_open(Role::Dialog, SEARCH);
    window.click(Role::Button, "explosive");
    let entry = written(&mut window, Role::Dialog, SEARCH);
    assert!(entry.contains("explosive") && !entry.contains("Replace"), "{entry}");
}

#[test]
fn a_word_that_can_be_looked_up_is_not_misspelled_and_is_offered_as_a_correction() {
    let mut window = Harness::doc("A soft susurration.\n\nThen a sussuration again.");
    wait(&mut window, 10_000);
    // The one misspelled word is the second, and the first is among its corrections.
    window.key("F7").assert_open(Role::Menu, MENU);
    let rows = written(&mut window, Role::Menu, MENU);
    assert!(rows.contains("susurration"), "{rows}");
    window.key("Escape");
    window.select("sussuration").key("Backspace");
    wait(&mut window, 10_000);
    window.key("F7").assert_closed(Role::Menu, MENU);
}
