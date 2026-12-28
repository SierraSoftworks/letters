//! Asking the writing assistant about a passage: what is sent, what comes back beside the page, and the
//! wordings that go on the page and come off it again.

use letters_assist::{Answer, Asked, Model, Said, Trouble};
use letters_render::Point;
use letters_test::{Harness, Role};
use letters_ui::{Access, Allows, Assistant, Request, Settings};

const TEXT: &str = "# Roof\n\nOpening words.\n\n## Quote\n\nTheir written quote covers the slates.\n\nReply by \
                    Friday.\n\n## Neighbours\n\nTell them about the scaffold.";
const PASSAGE: &str = "Their written quote covers the slates.";
const SHORTER: &str = "Their quote covers the slates.";

/// Wide enough for cards beside the page, and not.
const WIDE: f32 = 1400.0;
const NARROW: f32 = 780.0;

/// Alice's window on `text`, with the assistant on and its key connected.
fn assisted(text: &str, width: f32) -> Harness {
    let mut window = Harness::doc(text);
    window.ui().set_author("Alice Moreau");
    window.ui().set_settings(Settings { assistant: true, ..Settings::default() });
    window.ui().set_assistant(Some(connected()));
    window.resize(width, 800.0);
    window
}

fn connected() -> Assistant {
    let model = Model { id: "claude-sonnet-5-6".into(), name: "Claude Sonnet 5.6".into(), usual: true };
    Assistant { key: Some("4Zwk".into()), models: vec![model] }
}

/// What the window asked the shell to ask the assistant, once.
fn asked(window: &mut Harness) -> (u64, Asked) {
    let requests = window.ui().take_requests().into_iter();
    let mut asked = requests.filter_map(|request| match request {
        Request::Ask { number, asked } => Some((number, asked)),
        _ => None,
    });
    let first = asked.next().expect("a question for the assistant");
    assert_eq!(asked.next(), None, "one question at a time");
    first
}

fn answer(text: &str, options: &[&[&str]]) -> Answer {
    let option = |option: &&[&str]| option.iter().map(|words| (*words).to_owned()).collect();
    Answer { text: text.into(), options: options.iter().map(option).collect() }
}

/// Asks for the passage to be more concise, and answers with `options`.
fn answered(window: &mut Harness, options: &[&[&str]]) {
    window.click(Role::Button, "Ask").click(Role::Button, "More concise");
    let (number, _) = asked(window);
    window.ui().answer(number, Ok(answer("Shorter.", options)));
}

/// Turns from the card to the page and writes over some of its words there.
fn write_over(window: &mut Harness, words: &str, with: &str) {
    let page = window.find(Role::Document, "Letters").expect("the page").bounds;
    window.click_at(Point { x: page.x + page.width / 2.0, y: page.y + page.height - 40.0 });
    window.select(words).key("Backspace").type_text(with);
}

/// Something a case does in the window.
type Does = fn(&mut Harness);

fn shows(window: &mut Harness, role: Role, name: &str) -> bool {
    window.find(role, name).is_some()
}

#[test]
fn a_question_takes_its_passage_and_section_along_and_nothing_else() {
    for width in [WIDE, NARROW] {
        let mut window = assisted(TEXT, width);
        window.select("written quote").key("Mod+Alt+A");
        let focused = window.focused().expect("the card takes the keyboard");
        assert_eq!(focused.name, "Ask about this passage", "{width}");
        assert!(window.ui().take_requests().is_empty(), "nothing goes out before a question");
        window.type_text("What is a slate?").key("Enter");
        let expected = Asked {
            passage: vec!["written quote".into()],
            section: format!("## Quote\n{PASSAGE}\nReply by Friday."),
            earlier: Vec::new(),
            question: "What is a slate?".into(),
        };
        let (number, first) = asked(&mut window);
        assert_eq!(first, expected, "{width}");
        assert!(shows(&mut window, Role::Status, "Thinking"), "{width}");
        // What is typed while it thinks is not for the page, whose passage is still selected.
        window.type_text("x").assert_markdown(TEXT);

        let said = answer("A thin tile of stone.", &[]);
        window.ui().answer(number, Ok(said.clone()));
        assert!(shows(&mut window, Role::Paragraph, "A thin tile of stone."), "{width}");
        // The next question goes with what was said before it.
        window.type_text("How thin?").key("Enter");
        let earlier = vec![Said { question: "What is a slate?".into(), answer: said }];
        assert_eq!(asked(&mut window).1, Asked { earlier, question: "How thin?".into(), ..expected }, "{width}");
        window.assert_markdown(TEXT);
    }
}

#[test]
fn a_wording_goes_on_the_page_signed_as_the_assistant_s_and_comes_off_again() {
    for width in [WIDE, NARROW] {
        let mut window = assisted(TEXT, width);
        window.select(PASSAGE);
        answered(&mut window, &[&[SHORTER], &["The quote covers slates."]]);
        window.assert_markdown(TEXT);

        window.click(Role::Button, SHORTER).assert_markdown(&TEXT.replace(PASSAGE, SHORTER));
        let authors = window.editor().model().authors();
        assert!(authors.contains("Claude for Alice Moreau"), "{authors:?}");
        // Another wording takes its place, not a place beside it.
        window.click(Role::Button, "The quote covers slates.");
        window.assert_markdown(&TEXT.replace(PASSAGE, "The quote covers slates."));
        window.click(Role::Button, "Put mine back").assert_markdown(TEXT);
        assert!(!shows(&mut window, Role::Button, "Put mine back"), "{width}");

        // The keyboard is with the page again, where undo takes a wording back as it does anything else.
        window.click(Role::Button, SHORTER).key("Mod+Z").assert_markdown(TEXT);
        assert!(!shows(&mut window, Role::Button, "Put mine back"), "{width}");
    }
}

#[test]
fn the_author_s_words_come_back_as_they_were_formatted_however_many_wordings_came_after() {
    let text = "Their **written** quote covers the slates.\n\nReply by [Friday](https://example.org).";
    let mut window = assisted(text, WIDE);
    window.key("Mod+A");
    answered(&mut window, &[&[SHORTER, "Reply soon."]]);
    window.click(Role::Button, "Their quote covers the slates.\nReply soon.");
    window.assert_markdown("Their quote covers the slates.\n\nReply soon.");
    // The next question is about the wording that is on the page.
    window.click(Role::TextInput, "Ask something else").type_text("Even shorter").key("Enter");
    let (number, next) = asked(&mut window);
    assert_eq!(next.passage, [SHORTER, "Reply soon."]);
    window.ui().answer(number, Ok(answer("", &[&["Slates covered.", "Reply."]])));
    window.click(Role::Button, "Slates covered.\nReply.").assert_markdown("Slates covered.\n\nReply.");
    window.click(Role::Button, "Put mine back").assert_markdown(text);
}

#[test]
fn a_wording_is_not_put_over_words_that_changed_since() {
    let mut window = assisted(TEXT, WIDE);
    window.select(PASSAGE);
    answered(&mut window, &[&[SHORTER]]);
    write_over(&mut window, "written", "signed");
    let edited = TEXT.replace("written", "signed");
    window.click(Role::Button, SHORTER).assert_markdown(&edited);
    window.click(Role::Button, "Ask again");
    let (number, again) = asked(&mut window);
    assert_eq!((again.passage, again.question.as_str()), (vec![PASSAGE.replace("written", "signed")], "More concise"));
    window.ui().answer(number, Ok(answer("", &[&[SHORTER]])));
    window.click(Role::Button, SHORTER).assert_markdown(&edited.replace("Their signed quote", "Their quote"));
    // The author's words are the ones they wrote last.
    window.click(Role::Button, "Put mine back").assert_markdown(&edited);
}

#[test]
fn trouble_is_said_with_what_helps() {
    let cases = [
        (Trouble::Unreachable, "Try again", true),
        (Trouble::Key, "Open Settings", false),
        (Trouble::Declined, "Close", false),
    ];
    for (trouble, helps, again) in cases {
        let mut window = assisted(TEXT, WIDE);
        window.select(PASSAGE).click(Role::Button, "Ask").click(Role::Button, "Other words");
        let (number, first) = asked(&mut window);
        window.ui().answer(number, Err(trouble));
        assert!(shows(&mut window, Role::Alert, &trouble.to_string()), "{trouble:?}");
        window.click(Role::Button, helps);
        if again {
            assert_eq!(asked(&mut window).1, first, "{trouble:?}");
        }
        window.assert_markdown(TEXT);
    }
}

#[test]
fn a_card_that_was_closed_waits_for_no_answer() {
    let close: [(&str, Does); 3] = [
        ("the button", |window| _ = window.click(Role::Button, "Close")),
        ("Escape", |window| _ = window.key("Escape")),
        ("the passage is deleted", |window| write_over(window, PASSAGE, "")),
    ];
    for (how, close) in close {
        let mut window = assisted(TEXT, WIDE);
        window.select(PASSAGE).click(Role::Button, "Ask").click(Role::Button, "Other words");
        let (number, _) = asked(&mut window);
        close(&mut window);
        window.ui().answer(number, Ok(answer("Late.", &[&[SHORTER]])));
        assert!(!shows(&mut window, Role::Group, "Claude"), "{how}");
        assert!(!shows(&mut window, Role::Paragraph, "Late."), "{how}");
    }
}

#[test]
fn a_passage_too_long_to_ask_about_is_said_to_be() {
    let mut window = assisted(&"Many words. ".repeat(2000), WIDE);
    window.key("Mod+A").key("Mod+Alt+A");
    assert!(shows(&mut window, Role::Alert, &Trouble::TooLong.to_string()));
    assert!(!shows(&mut window, Role::Button, "More concise"));
}

#[test]
fn it_is_offered_only_where_the_author_may_write_and_take_the_text() {
    let withdraw: [(&str, Does); 4] = [
        ("switched off", |window| window.ui().set_settings(Settings::default())),
        ("no key", |window| window.ui().set_assistant(Some(Assistant::default()))),
        ("reads", |window| window.ui().set_access(Access::Reads)),
        ("no copies", |window| window.ui().set_allows(Allows { copy: false, ..Allows::default() })),
    ];
    for (why, withdraw) in withdraw {
        let mut window = assisted(TEXT, WIDE);
        window.select(PASSAGE).click(Role::Button, "Ask");
        withdraw(&mut window);
        assert!(!shows(&mut window, Role::Button, "More concise"), "{why}: the card goes");
        window.select("Reply by").key("Mod+Alt+A");
        assert!(!shows(&mut window, Role::Button, "Ask"), "{why}: it is not offered");
        assert!(!shows(&mut window, Role::Button, "More concise"), "{why}: its key does nothing");
    }
}
