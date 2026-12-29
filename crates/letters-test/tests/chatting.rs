//! The chat with the writing assistant: what is sent and when, and what becomes of the changes it makes.

use letters_assist::{Able, Change, Provider, Read, Reply, Talk, Trouble};
use letters_model::{Pos, Selection};
use letters_render::Point;
use letters_test::{Harness, Role, assistant};
use letters_ui::{Access, Assistant, Peer, Request, SafeMode, Settings};

const TEXT: &str = "# Roof\n\nThe work starts on 9 March.\n\nThe scaffolding has to be up by 7 March.\n\nIt will take somewhere around three weeks, we are told.\n\nAsk the neighbours.\n";
const PILL: &str = "Chat with Claude";
const FIELD: &str = "Message";
const AUTO: &str = "Auto-Approve";

/// Two of its paragraphs, by their places, with the words they are to have.
const DATE: (usize, &str, &str) = (2, "The scaffolding has to be up by 8 March.", "Scaffolding date");
const LENGTH: (usize, &str, &str) = (3, "It will take about three weeks.", "Shorter sentence");
const BEFORE: [&str; 2] = ["by 7 March", "somewhere around"];
const AFTER: [&str; 2] = ["by 8 March", "about three weeks"];

fn window() -> Harness {
    let mut window = Harness::doc(TEXT);
    window.ui().set_settings(Settings { assistant: true, ..Settings::default() });
    window.ui().set_assistant(Some(assistant()));
    window
}

/// A window with its chat open, where changes are approved one by one or, with `auto`, as they come.
fn chat(auto: bool) -> Harness {
    let mut window = window();
    window.click(Role::Button, PILL);
    if auto {
        window.click(Role::Switch, AUTO);
    }
    window
}

fn shows(window: &mut Harness, role: Role, name: &str) -> bool {
    window.find(role, name).is_some()
}

fn reads(window: &Harness, words: [&str; 2]) -> bool {
    words.iter().all(|words| window.markdown().contains(words))
}

fn asked(window: &mut Harness) -> Option<(u64, Talk)> {
    window.ui().take_requests().into_iter().find_map(|request| match request {
        Request::Chat { number, talk } => Some((number, *talk)),
        _ => None,
    })
}

fn say(window: &mut Harness, text: &str) -> (u64, Talk) {
    window.click(Role::TextInput, FIELD).type_text(text).key("Enter");
    asked(window).expect("the shell is asked")
}

fn replies(changes: &[(usize, &str, &str)]) -> Reply {
    let change = |(at, with, label): &(usize, &str, &str)| Change {
        passages: *at..*at + 1,
        with: (*with).into(),
        label: (*label).into(),
        why: "It reads better.".into(),
    };
    Reply { text: "Two things.".into(), read: Read::Whole, changes: changes.iter().map(change).collect() }
}

/// Selects words on the page and gives it the keyboard, which the chat has.
fn turn_to<'a>(window: &'a mut Harness, words: &str) -> &'a mut Harness {
    window.click_at(Point { x: 400.0, y: 600.0 }).select(words)
}

/// A window whose assistant has just suggested both changes, or made them.
fn changed(auto: bool) -> Harness {
    let mut window = chat(auto);
    let (number, _) = say(&mut window, "Check the dates");
    window.reply(number, Ok(replies(&[DATE, LENGTH])));
    window
}

#[test]
fn nothing_is_sent_before_the_author_says_something() {
    let mut window = Harness::doc(TEXT);
    assert!(!shows(&mut window, Role::Button, PILL), "it is off until it is switched on");

    let mut window = chat(false);
    window.type_text("Check the dates");
    assert_eq!(asked(&mut window), None);
    window.key("Escape");
    assert!(!shows(&mut window, Role::TextInput, FIELD));
    window.key("Mod+Alt+C").key("Enter");
    let (_, talk) = asked(&mut window).expect("what was typed is kept, and sent");
    assert_eq!((talk.said.as_str(), talk.auto, talk.passages.len()), ("Check the dates", false, 5));
    assert!(talk.passages[1].text.contains("9 March"));
}

#[test]
fn a_change_waits_until_the_author_uses_it() {
    let mut window = changed(false);
    assert!(reads(&window, BEFORE));

    window.click(Role::Button, "Review 2 changes").click(Role::Button, "Use this");
    assert!(window.markdown().contains(AFTER[0]) && window.markdown().contains(BEFORE[1]));
    window.click(Role::Button, "Keep original");
    assert!(shows(&mut window, Role::TextInput, FIELD), "after the last choice the chat is back");
    assert!(window.markdown().contains(BEFORE[1]));
    for state in ["On the page", "Original kept"] {
        assert!(shows(&mut window, Role::Label, state), "{state}");
    }

    // The assistant is told what became of what it suggested.
    let (_, talk) = say(&mut window, "And the rest?");
    let told = &talk.earlier[0].changes;
    assert!(told[0].contains("on the page") && told[1].contains("kept their own"), "{told:?}");
}

#[test]
fn on_auto_changes_go_onto_the_page_at_once_and_can_be_had_back() {
    let mut window = changed(true);
    assert!(reads(&window, AFTER));
    window.click(Role::Button, "Undo");
    assert!(reads(&window, BEFORE));
    window.click(Role::Button, "Redo");
    assert!(reads(&window, AFTER));

    // One alone goes back through the review.
    window.click(Role::Button, "Review 2 changes").click(Role::Button, "Put back").click(Role::Button, "Keep this");
    assert!(window.markdown().contains(BEFORE[0]) && window.markdown().contains(AFTER[1]));
    assert!(shows(&mut window, Role::Label, "Put back"));
}

#[test]
fn an_undo_on_the_page_is_followed() {
    let mut window = changed(true);
    turn_to(&mut window, "Ask the neighbours").key("Mod+Z");
    assert!(reads(&window, BEFORE), "all of a reply is one step");
    assert!(shows(&mut window, Role::Button, "Redo"));
    window.key("Mod+Shift+Z");
    assert!(reads(&window, AFTER));
    assert!(shows(&mut window, Role::Button, "Undo"));
}

#[test]
fn text_that_changed_since_is_left_alone_and_can_be_asked_about_again() {
    // While the assistant worked, and after it had answered.
    for before in [true, false] {
        let mut window = chat(true);
        let (number, _) = say(&mut window, "Check the dates");
        let reply = Ok(replies(&[DATE, LENGTH]));
        if before {
            turn_to(&mut window, "7 March").type_text("6 March").reply(number, reply);
        } else {
            turn_to(window.reply(number, reply), "8 March").type_text("6 March");
        }
        assert!(window.markdown().contains("by 6 March") && window.markdown().contains(AFTER[1]), "{before}");
        assert!(shows(&mut window, Role::Label, "Changed since"), "{before}");
        window.click(Role::Button, "Ask again");
        let (_, talk) = asked(&mut window).expect("it is asked again");
        assert!(talk.said.contains(DATE.2) && !talk.said.contains(LENGTH.2), "{}", talk.said);
        assert!(talk.passages[2].text.contains("6 March"));
    }
}

#[test]
fn changes_wait_where_they_may_not_go_in_at_once() {
    let mut window = chat(true);
    let (number, _) = say(&mut window, "Check the dates");
    // Someone else is writing in one of the paragraphs.
    let block = window.editor().doc().blocks[DATE.0].id.clone();
    let selection = Some(Selection::caret(Pos::new(block, 3)));
    window.ui().set_peers(vec![Peer { session: 2, name: "Alice".into(), colour: 0, selection }]);
    window.reply(number, Ok(replies(&[DATE, LENGTH])));
    assert!(window.markdown().contains(BEFORE[0]) && window.markdown().contains(AFTER[1]));

    // Safe mode has everything wait, also what was asked before.
    let mut window = chat(true);
    let (number, _) = say(&mut window, "Check the dates");
    window.ui().set_safe_mode(Some(SafeMode { folder: None }));
    window.reply(number, Ok(replies(&[DATE, LENGTH])));
    assert!(reads(&window, BEFORE));
    let (_, talk) = say(&mut window, "Again");
    assert!(!talk.auto);
    let switch = window.find(Role::Switch, AUTO).expect("the switch shows");
    assert!(switch.disabled && switch.toggled == Some(false));
}

#[test]
fn a_reply_nobody_waits_for_is_let_go() {
    type Stop = fn(&mut Harness);
    let stops: [(&str, Stop); 4] = [
        ("stopped", |window| _ = window.click(Role::Button, "Stop")),
        ("another chat", |window| _ = window.click(Role::Button, "New chat")),
        ("only reads now", |window| window.ui().set_access(Access::Reads)),
        ("switched off", |window| {
            _ = window.settings("Assistant").click(Role::Switch, "Writing assistant").key("Escape")
        }),
    ];
    for (what, stop) in stops {
        let mut window = chat(true);
        let (number, _) = say(&mut window, "Check the dates");
        stop(&mut window);
        assert!(window.ui().take_requests().contains(&Request::StopChat(number)), "{what}");
        window.reply(number, Ok(replies(&[DATE, LENGTH])));
        assert!(reads(&window, BEFORE), "{what}");
    }
}

#[test]
fn a_failure_says_why_and_can_be_tried_again() {
    let mut window = chat(false);
    let (number, first) = say(&mut window, "Check the dates");
    window.key("Escape").reply(number, Err(Trouble::Unreachable));
    // With the panel away the pill says that something went wrong.
    window.click(Role::Button, "Claude could not answer");
    assert!(shows(&mut window, Role::Alert, &Trouble::Unreachable.to_string()));
    window.click(Role::Button, "Try again");
    let (_, again) = asked(&mut window).expect("it is asked again");
    assert_eq!(again, first);
}

#[test]
fn an_earlier_chat_can_be_gone_back_to() {
    let mut window = changed(false);
    window.click(Role::Button, "New chat");
    assert!(!shows(&mut window, Role::Button, "Review 2 changes"));
    let (_, talk) = say(&mut window, "Something else");
    assert!(talk.earlier.is_empty(), "a new chat knows nothing of the last");
    window.click(Role::Button, "Earlier chats").click(Role::Button, "Check the dates");
    assert!(shows(&mut window, Role::Button, "Review 2 changes"));
}

#[test]
fn a_link_is_kept_only_where_the_author_led_to_it() {
    for (said, kept) in [("Link the council", false), ("Link to https://example.org/a", true)] {
        let mut window = chat(true);
        let (number, _) = say(&mut window, said);
        window.reply(number, Ok(replies(&[(4, "Ask the [neighbours](https://example.org/a).", "Link")])));
        assert_eq!(window.markdown().contains("example.org"), kept, "{said}");
    }
}

#[test]
fn what_it_did_on_auto_is_one_version_signed_and_named_by_the_request() {
    let mut window = chat(true);
    turn_to(&mut window, "Roof").type_text("The roof");
    let (number, _) = say(&mut window, "Check the dates");
    window.reply(number, Ok(replies(&[DATE, LENGTH])));
    turn_to(&mut window, "Ask the").type_text("Tell the");

    window.click(Role::Button, "History");
    let mut versions = || window.controls().into_iter().filter(|found| found.role == Role::ListBoxOption);
    let theirs = versions().find(|version| version.name == "Check the dates").expect("the version is listed");
    assert!(theirs.description.as_deref().is_some_and(|told| told.contains("Claude for")), "{theirs:?}");
    let all = versions().count();
    window.click(Role::RadioButton, "Assistants");
    let listed = window.controls().into_iter().filter(|found| found.role == Role::ListBoxOption).count();
    assert_eq!((all, listed), (3, 1));
    window.click(Role::Button, "Restore this version");
    assert!(reads(&window, AFTER) && window.markdown().contains("The roof") && window.markdown().contains("Ask the"));
}

#[test]
fn it_goes_by_the_name_of_the_model_that_answers() {
    let cases = [
        (Provider::OpenRouter, None, "Claude"),
        (Provider::OpenAi, None, "GPT"),
        (Provider::LmStudio, Some("qwen/qwen4-30b"), "Qwen"),
        (Provider::Other, Some("something-7b"), "AI"),
    ];
    for (service, model, name) in cases {
        let mut window = window();
        let settings = Settings { assistant: true, service, model: model.map(str::to_owned), ..Settings::default() };
        window.ui().set_settings(settings);
        window.click(Role::Button, &format!("Chat with {name}")).click(Role::Switch, AUTO);
        let (number, _) = say(&mut window, "Check the dates");
        window.reply(number, Ok(replies(&[DATE])));
        window.click(Role::Button, "History").click(Role::RadioButton, "Assistants");
        let mut versions = window.controls().into_iter().filter(|found| found.role == Role::ListBoxOption);
        let told = versions.next().and_then(|version| version.description).unwrap_or_default();
        assert!(told.contains(&format!("{name} for")), "{name}: {told}");
    }
}

#[test]
fn a_model_that_failed_a_test_edit_has_its_changes_approved() {
    let mut window = chat(true);
    let able = Able { edits: false, ..Able::ALL };
    window.ui().set_assistant(Some(Assistant { able: Some(Ok(able)), ..assistant() }));
    assert!(window.find(Role::Switch, AUTO).expect("the choice shows").disabled);
    let (number, talk) = say(&mut window, "Check the dates");
    assert!(!talk.auto);
    window.reply(number, Ok(replies(&[DATE, LENGTH])));
    assert!(reads(&window, BEFORE) && shows(&mut window, Role::Button, "Review 2 changes"));
}

#[test]
fn the_window_comes_to_rest_while_the_pill_draws_back_from_typing() {
    let mut window = window();
    window.select("Ask").type_text("Tell");
    let steps = (0..1000).take_while(|_| {
        let again = window.ui().animate(0);
        window.paint();
        again == Some(0)
    });
    assert!(steps.count() < 1000, "what is kept for idle time is done, and nothing is drawn until the pill is back");
}
