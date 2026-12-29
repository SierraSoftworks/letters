//! A passage the writing assistant writes from a prompt: what is sent and when, and what becomes of the page.

use letters_assist::{Model, Picture, Piece, Prompt, Trouble};
use letters_editor::InputEvent;
use letters_model::{Block, BlockKind, Generated};
use letters_render::Point;
use letters_test::{Found, Harness, Role};
use letters_ui::{Access, Assistant, Request, Settings};

const TEXT: &str = "# Roof\n\nThe work starts on 9 March.\n\nHere\n\nAsk the neighbours.\n";
/// The same with the line that a passage is asked for on emptied.
const EMPTIED: &str = "# Roof\n\nThe work starts on 9 March.\n\nAsk the neighbours.\n";
const SAID: &str = "What the neighbours need to know";
const FIELD: &str = "Prompt";
const SPARKLE: &str = "Generated with AI. Show the prompt.";
const FIRST: &str = "The scaffolding goes up on Friday.\n\n- The side gate is blocked\n";
const SECOND: &str = "The scaffolding goes up on Monday.\n\n- The side gate is blocked\n";

/// What a person does in the window.
type Act = fn(&mut Harness);

fn window(markdown: &str, assists: bool) -> Harness {
    let mut window = Harness::doc(markdown);
    window.ui().set_settings(Settings { assistant: assists, ..Settings::default() });
    let models = vec![Model { id: "claude-sonnet-5-6".into(), name: "Claude Sonnet 5.6".into(), usual: true }];
    window.ui().set_assistant(Some(Assistant { key: Some("4Zwk".into()), models }));
    // The page has the keyboard.
    window.click_at(Point { x: 500.0, y: 600.0 });
    window
}

/// A window with the prompt line open in place of the line that says "Here".
fn prompt() -> Harness {
    let mut window = window(TEXT, true);
    window.select("Here").key("Backspace").type_text("/ai").key("Enter");
    window
}

/// What the shell is asked to have written.
fn asked(window: &mut Harness) -> Option<(u64, Prompt)> {
    window.ui().take_requests().into_iter().find_map(|request| match request {
        Request::Write { number, prompt } => Some((number, *prompt)),
        _ => None,
    })
}

/// A window whose assistant is at the passage.
fn waiting() -> (Harness, u64) {
    let mut window = prompt();
    window.type_text(SAID).key("Enter");
    let (number, _) = asked(&mut window).expect("the shell is asked");
    (window, number)
}

fn piece(text: &str) -> Result<Piece, Trouble> {
    Ok(Piece { text: text.into(), pictures: Vec::new(), model: "Claude Sonnet 5.6".into() })
}

/// A window with the first passage on the page.
fn written() -> Harness {
    let (mut window, number) = waiting();
    window.write(number, piece(FIRST));
    window
}

/// Sends the prompt of the passage on the page again.
fn again(window: &mut Harness) -> (u64, Prompt) {
    window.hover(Role::Button, SPARKLE).click(Role::Button, "Edit prompt").key("Enter");
    asked(window).expect("the shell is asked again")
}

fn shows(window: &mut Harness, role: Role, name: &str) -> bool {
    window.find(role, name).is_some()
}

/// The blocks an assistant wrote, with where they came from.
fn generated(window: &Harness) -> Vec<(Generated, Block)> {
    let made = |block: &Block| match &block.kind {
        BlockKind::Generated(made) => Some(((**made).clone(), block.clone())),
        _ => None,
    };
    window.editor().doc().blocks.iter().filter_map(made).collect()
}

#[test]
fn it_is_offered_only_to_an_author_who_uses_the_assistant() {
    // The text, whether the assistant is on, and whether it is offered.
    let cases = [(TEXT, true, true), (TEXT, false, false), ("> Here\n", true, false)];
    for (text, assists, offered) in cases {
        let mut window = window(text, assists);
        window.select("Here").key("Backspace").type_text("/");
        assert_eq!(shows(&mut window, Role::ListBoxOption, "AI"), offered, "{text:?} with it on: {assists}");
        assert!(shows(&mut window, Role::ListBoxOption, "Quote"));
    }
}

#[test]
fn from_the_palette_it_goes_under_what_the_caret_is_in() {
    let mut window = window(TEXT, true);
    window.select("work").key("Mod+Shift+P").type_text("generate").key("Enter").type_text(SAID).key("Enter");
    let (number, prompt) = asked(&mut window).expect("the shell is asked");
    assert_eq!((prompt.after, prompt.passages.len()), (2, 4));
    window.write(number, piece("On Friday."));
    window.assert_markdown("# Roof\n\nThe work starts on 9 March.\n\nOn Friday.\n\nHere\n\nAsk the neighbours.\n");
}

#[test]
fn nothing_is_sent_before_enter_and_then_the_document_without_the_line() {
    let mut window = prompt();
    window.key("Enter");
    assert_eq!(asked(&mut window), None, "an empty prompt asks for nothing");
    window.type_text(SAID);
    assert_eq!(asked(&mut window), None);
    window.assert_markdown(EMPTIED).key("Enter");
    let (_, prompt) = asked(&mut window).expect("the shell is asked");
    assert_eq!((prompt.said.as_str(), prompt.after, prompt.passages.len()), (SAID, 2, 3));
    assert!(shows(&mut window, Role::Status, "Claude is writing"));
}

#[test]
fn the_answer_goes_in_as_a_signed_block_that_one_undo_takes_out() {
    let mut window = written();
    let found = generated(&window);
    let [(made, block)] = &found[..] else { panic!("one block is written, not {found:?}") };
    assert_eq!((made.prompt.as_str(), made.assistant.as_str()), (SAID, "Claude"));
    assert_eq!(made.model, "Claude Sonnet 5.6");
    assert!(!block.reworked());
    assert!(window.markdown().contains(FIRST.trim_end()));
    // The author writes on behind it.
    window.type_text(" too");
    assert!(window.markdown().contains("The side gate is blocked too"));
    window.key("Mod+Z").key("Mod+Z").assert_markdown(EMPTIED);

    let mut window = written();
    window.click(Role::Button, "History");
    let version: Vec<Found> = window.controls().into_iter().filter(|found| found.name == SAID).collect();
    let told = version.first().and_then(|version| version.description.clone()).unwrap_or_default();
    assert!(told.contains("Claude for"), "the history signs it: {version:?}");
}

#[test]
fn a_passage_nobody_waits_for_is_let_go() {
    // What the author does while it is written, and whether the prompt is there again.
    let stops: [(&str, Act, bool); 5] = [
        ("stopped", |window| _ = window.click(Role::Button, "Stop"), true),
        ("by the keyboard", |window| _ = window.key("Escape"), true),
        (
            "the line is written on",
            |window| _ = window.click_at(Point { x: 500.0, y: 600.0 }).key("Up").type_text("Mine"),
            false,
        ),
        ("only reads now", |window| window.ui().set_access(Access::Reads), false),
        ("switched off", |window| window.ui().set_settings(Settings::default()), false),
    ];
    for (what, stop, back) in stops {
        let (mut window, number) = waiting();
        stop(&mut window);
        assert!(window.ui().take_requests().contains(&Request::StopWrite(number)), "{what}");
        let field = window.find(Role::TextInput, FIELD);
        assert_eq!(field.and_then(|field| field.value), back.then(|| SAID.to_owned()), "{what}");
        window.write(number, piece(FIRST));
        assert_eq!(generated(&window).len(), 0, "{what}");
    }
}

#[test]
fn a_failure_keeps_the_prompt_and_leaves_the_page_as_it_was() {
    // Why there is no passage, and whether it can be tried again as it was.
    let cases = [
        (Err(Trouble::Unreachable), true),
        (Err(Trouble::Key), false),
        (Err(Trouble::Declined), false),
        (piece("  \n"), true),
    ];
    for (answer, retries) in cases {
        let (mut window, number) = waiting();
        window.write(number, answer.clone()).assert_markdown(EMPTIED);
        assert!(window.controls().iter().any(|found| found.role == Role::Alert), "{answer:?}");
        assert_eq!(shows(&mut window, Role::Button, "Try again"), retries, "{answer:?}");
        if retries {
            window.click(Role::Button, "Try again");
            assert_eq!(asked(&mut window).map(|(_, prompt)| prompt.said).as_deref(), Some(SAID), "{answer:?}");
        } else {
            window.click(Role::Button, "Edit prompt").type_text(", in short").key("Enter");
            let (_, prompt) = asked(&mut window).expect("it is asked with the new prompt");
            assert_eq!(prompt.said, format!("{SAID}, in short"));
        }
    }
    let (mut window, number) = waiting();
    window.write(number, Err(Trouble::Unreachable)).click(Role::Button, "Remove").assert_markdown(EMPTIED);
    assert!(!shows(&mut window, Role::Button, "Try again"));
}

#[test]
fn an_edited_prompt_writes_an_untouched_passage_anew_in_its_place() {
    let mut window = written();
    let before = generated(&window)[0].1.id.clone();
    window.hover(Role::Button, SPARKLE).click(Role::Button, "Edit prompt").key("Escape");
    assert_eq!(asked(&mut window), None);
    window.hover_at(Point { x: 500.0, y: 600.0 });
    window.hover(Role::Button, SPARKLE).click(Role::Button, "Edit prompt");
    // The card stays out for as long as the prompt is written, wherever the pointer goes.
    window.hover_at(Point { x: 500.0, y: 600.0 }).type_text(" on Monday").key("Enter");
    let (number, prompt) = asked(&mut window).expect("the shell is asked again");
    assert_eq!((prompt.after, prompt.passages.len()), (2, 3), "it is not told of the passage it replaces");
    assert!(window.markdown().contains("Friday"), "what is there stays until there is another");

    window.write(number, piece(SECOND));
    let found = generated(&window);
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].0.prompt.clone(), &found[0].1.id), (format!("{SAID} on Monday"), &before));
    assert!(window.markdown().contains("Monday") && !window.markdown().contains("Friday"));
}

#[test]
fn a_passage_the_author_has_edited_is_never_replaced_unasked() {
    // What the author chooses, and what the page then says.
    for (choice, kept) in [("Keep yours", "on Thursday"), ("Use this", "on Monday")] {
        let mut window = written();
        window.select("Friday").type_text("Thursday");
        let (number, _) = again(&mut window);
        // They are elsewhere when it comes.
        window.hover_at(Point { x: 500.0, y: 600.0 }).write(number, piece(SECOND));
        assert!(window.markdown().contains("on Thursday"), "{choice}");
        window.hover(Role::Button, SPARKLE).click(Role::Button, "Compare").click(Role::Button, choice);
        assert!(window.markdown().contains(kept), "{choice}: {}", window.markdown());
        assert_eq!(generated(&window).len(), 1, "{choice}");
        assert!(!shows(&mut window, Role::Button, choice), "the page is back as it was: {choice}");
        window.key("Mod+Z");
        assert!(!window.markdown().contains("on Monday"), "{choice}");
    }
}

#[test]
fn a_failure_to_write_it_anew_is_said_on_its_card() {
    let mut window = written();
    let (number, _) = again(&mut window);
    window.hover_at(Point { x: 500.0, y: 600.0 }).write(number, Err(Trouble::Busy));
    assert!(shows(&mut window, Role::Alert, &Trouble::Busy.to_string()));
    assert!(window.markdown().contains("Friday"));
    window.click(Role::Button, "Try again");
    assert!(asked(&mut window).is_some());
}

#[test]
fn it_waits_for_what_an_input_method_is_composing() {
    let (mut window, number) = waiting();
    window.click_at(Point { x: 500.0, y: 600.0 }).select("neighbours");
    window.input(InputEvent::SetComposition { text: "に".into(), selection: None }).write(number, piece(FIRST));
    assert_eq!(generated(&window).len(), 0);
    window.input(InputEvent::Commit("日".into()));
    assert_eq!(generated(&window).len(), 1);
    assert!(window.markdown().contains("Ask the 日."));
}

#[test]
fn a_link_is_kept_only_where_the_author_led_to_it() {
    for (said, kept) in [("Name the council", false), ("Link to https://example.org/a", true)] {
        let mut window = prompt();
        window.type_text(said).key("Enter");
        let (number, _) = asked(&mut window).expect("the shell is asked");
        window.write(number, piece("Ask the [council](https://example.org/a)."));
        assert_eq!(window.markdown().contains("example.org"), kept, "{said}");
    }
}

#[test]
fn a_drawing_comes_in_as_a_picture_of_its_own_size_and_nothing_is_fetched() {
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(400, 200).write_to(&mut bytes, image::ImageFormat::Png).expect("a picture is written");
    let picture = Picture { name: "plan.png".into(), bytes: bytes.into_inner(), scale: 2.0 };
    let text = "![The plan](plan.png)\n\n![Elsewhere](https://example.org/a.png)\n".into();
    let (mut window, number) = waiting();
    window.write(number, Ok(Piece { text, pictures: vec![picture], model: String::new() }));
    let (_, block) = generated(&window).remove(0);
    let figures: Vec<_> = block.body.blocks().iter().map(|block| &block.kind).collect();
    let [BlockKind::Figure { asset: Some(asset), alt, width, height, .. }] = figures[..] else {
        panic!("one picture comes in, not {figures:?}")
    };
    // 200 by 100 pixels as they are shown.
    assert_eq!((alt.as_str(), *width, *height), ("The plan", 150.0, 75.0));
    window.paint();
    let requests = window.ui().take_requests();
    assert!(requests.contains(&Request::Asset(asset.clone())), "the page asks for it: {requests:?}");
}
