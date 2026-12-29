//! Dictation: what is said shows at the caret and stays or goes as the author wants, misheard words are put
//! right, and nothing is downloaded, listened to or sent that the author did not ask for.

use letters_assist::{Fix, Heard, Trouble};
use letters_editor::InputEvent;
use letters_test::{Harness, Role, assistant};
use letters_ui::{Access, Corrections, Dictation, DictationKey, Hears, Here, Microphone, Request, Settings, Speech};

const TEXT: &str = "We asked Anwen Pryce about the roof.\n\nIt can wait.\n";
const DICTATE: &str = "Dictate";
const DONE: &str = "Finish dictation";
const CANCEL: &str = "Cancel dictation";
const SETUP: &str = "Set up dictation";
const WINDOW: &str = "Dictation";
const SEARCH: &str = "Look up";

fn dictation(speech: Speech) -> Dictation {
    let microphones = vec![Microphone { id: "desk".into(), name: "Desk microphone".into() }];
    Dictation { speech, size: 690_000_000, microphones }
}

/// A window whose shell can listen, with the caret after "wait".
fn window(speech: Speech, corrections: Corrections) -> Harness {
    let mut window = Harness::doc(TEXT);
    window.resize(1100.0, 800.0);
    window.ui().set_settings(Settings { assistant: true, dictation: true, corrections, ..Settings::default() });
    window.ui().set_assistant(Some(assistant()));
    window.ui().set_dictation(Some(dictation(speech)));
    window.click_at(letters_render::Point { x: 500.0, y: 600.0 }).select("wait").key("Right");
    window.ui().take_requests();
    window
}

fn asked(window: &mut Harness) -> Vec<Request> {
    window.ui().take_requests()
}

fn listens(window: &mut Harness) -> u64 {
    let number = asked(window).into_iter().find_map(|request| match request {
        Request::Listen { number, .. } => Some(number),
        _ => None,
    });
    number.expect("the shell is asked to listen")
}

fn stops(window: &mut Harness) -> Option<bool> {
    asked(window).into_iter().find_map(|request| match request {
        Request::StopListening { keep, .. } => Some(keep),
        _ => None,
    })
}

fn reads_back(window: &mut Harness) -> Vec<(u64, Heard)> {
    let sentence = |request| match request {
        Request::Mend { number, heard } => Some((number, *heard)),
        _ => None,
    };
    asked(window).into_iter().filter_map(sentence).collect()
}

/// A window in which the author has pressed the microphone, and the number they are heard under.
fn dictating(corrections: Corrections) -> (Harness, u64) {
    let mut window = window(Speech::Ready, corrections);
    window.click(Role::Button, DICTATE);
    let number = listens(&mut window);
    (window, number)
}

fn words(words: &str) -> Hears {
    Hears::Words(words.into())
}

fn shows(window: &mut Harness, name: &str) -> bool {
    window.find(Role::Button, name).is_some()
}

#[test]
fn nothing_shows_of_it_until_it_is_on_and_the_shell_can_listen() {
    let cases = [
        // Whether dictation is on, whether the shell can listen, and what the author may do.
        (false, true, Access::Edits, false),
        (true, false, Access::Edits, false),
        (true, true, Access::Reads, false),
        (true, true, Access::Edits, true),
    ];
    for (on, able, access, offered) in cases {
        let mut window = Harness::doc(TEXT);
        window.ui().set_settings(Settings { dictation: on, ..Settings::default() });
        window.ui().set_dictation(able.then(|| dictation(Speech::Ready)));
        window.ui().set_access(access);
        assert_eq!(shows(&mut window, DICTATE), offered, "{on} {able} {access:?}");
        window.ui().take_requests();
        window.dictation_key(DictationKey::Down).dictation_key(DictationKey::Up);
        let listens = asked(&mut window).iter().any(|request| matches!(request, Request::Listen { .. }));
        assert_eq!(listens, offered, "the key: {on} {able} {access:?}");
    }
}

#[test]
fn it_is_turned_on_in_the_settings_without_an_ai_service() {
    let mut window = Harness::doc(TEXT);
    window.ui().set_dictation(Some(dictation(Speech::Missing { why: None })));
    window.settings("Writing").assert_closed(Role::Button, "Set up: dictation");
    window.click(Role::Switch, "Write by speaking");
    assert!(window.ui().settings().dictation && !window.ui().settings().assistant);
    window.click(Role::Button, "Set up: dictation").assert_open(Role::Dialog, SETUP);
}

#[test]
fn what_was_said_is_sent_only_where_the_author_chose_that_and_the_assistant_may_be_asked() {
    let cases = [
        // Whether the assistant is on, what corrects, whether the document has a password, and whether the
        // sentence is sent.
        (true, Corrections::default(), false, false),
        (false, Corrections::Quick, false, false),
        (true, Corrections::Quick, true, false),
        (true, Corrections::Quick, false, true),
    ];
    for (on, corrections, password, sent) in cases {
        let mut window = window(Speech::Ready, corrections);
        let settings = Settings { assistant: on, ..window.ui().settings().clone() };
        window.ui().set_settings(settings);
        window.ui().set_assistant_here(Here { password, ..Here::default() });
        window.click(Role::Button, DICTATE);
        let number = listens(&mut window);
        window.hear(number, words(" until Tuesday. Then"));
        assert_eq!(!reads_back(&mut window).is_empty(), sent, "{on} {corrections:?} {password}");
        assert!(window.markdown().contains("wait until Tuesday."), "{on} {corrections:?} {password}");

        window.click(Role::Button, DONE).hear(number, Hears::Ended(".".into()));
        if sent {
            window.click(Role::Button, "Stop");
        }
        let at = window.find(Role::Button, DICTATE).expect("the microphone").center();
        window.secondary_click_at(at).assert_open(Role::Dialog, WINDOW);
        assert_eq!(shows(&mut window, "Corrections"), on, "they are only spoken of with the assistant on");
    }
}

#[test]
fn the_speech_model_is_fetched_only_once_the_author_says_so() {
    let mut window = window(Speech::Missing { why: None }, Corrections::Quick);
    window.click(Role::Button, DICTATE).assert_open(Role::Dialog, SETUP);
    assert_eq!(asked(&mut window), []);
    window.click(Role::Button, "Not now").assert_closed(Role::Dialog, SETUP);
    assert_eq!(asked(&mut window), []);

    window.click(Role::Button, DICTATE).click(Role::Button, "Download");
    assert_eq!(asked(&mut window), [Request::FetchSpeech]);
    window.ui().set_dictation(Some(dictation(Speech::Fetching { got: 172_500_000, left: None })));
    let track = window.find(Role::ProgressIndicator, "Downloading the speech model").expect("how far it is");
    assert_eq!(track.description.as_deref(), Some("25%"));
    asked(&mut window);
    window.click(Role::Button, "Cancel");
    assert_eq!(asked(&mut window), [Request::CancelSpeech]);

    let why = "The connection was lost.";
    window.ui().set_dictation(Some(dictation(Speech::Missing { why: Some(why.into()) })));
    window.assert_open(Role::Alert, why).click(Role::Button, "Try again");
    assert_eq!(asked(&mut window), [Request::FetchSpeech]);
}

#[test]
fn the_window_tries_it_out_without_touching_the_document() {
    let mut window = window(Speech::Ready, Corrections::Quick);
    let at = window.find(Role::Button, DICTATE).expect("the microphone").center();
    window.secondary_click_at(at).assert_open(Role::Dialog, WINDOW);
    assert_eq!(asked(&mut window), [Request::Microphones]);

    window.click(Role::Button, "Microphone").click(Role::MenuItemCheckBox, "Desk microphone");
    assert_eq!(window.ui().settings().microphone.as_deref(), Some("desk"));
    window.click(Role::Button, "Corrections").click(Role::MenuItemCheckBox, "None (keep what was heard)");
    assert_eq!(window.ui().settings().corrections, Corrections::Off);
    asked(&mut window);

    window.click(Role::Button, "Try it");
    let requests = asked(&mut window);
    let [Request::Listen { number, microphone }] = requests.as_slice() else { panic!("{requests:?}") };
    assert_eq!(microphone.as_deref(), Some("desk"));
    let before = window.markdown();
    window.hear(*number, words(" Is this on")).click(Role::Button, "Stop");
    assert_eq!(stops(&mut window), Some(true));
    window.hear(*number, Hears::Ended(" now?".into()));
    window.assert_open(Role::Status, "Heard: Is this on now?");
    assert_eq!(window.markdown(), before);

    window.click(Role::Button, "Start dictating").assert_closed(Role::Dialog, WINDOW);
    assert!(shows(&mut window, DONE));
}

#[test]
fn what_is_said_is_written_at_the_caret() {
    // The words as they come, those that come after the author is done, and the paragraph then.
    let cases: [(&[&str], &str, &str); 4] = [
        (&[" until", " Tu", "esday"], "", "It can wait until Tuesday."),
        (&[" until Tuesday. We", " asked"], " her", "It can wait until Tuesday. We asked her."),
        (&[], " a while", "It can wait a while."),
        (&[], "", "It can wait."),
    ];
    for (said, last, expected) in cases {
        let (mut window, number) = dictating(Corrections::Off);
        for said in said {
            window.hear(number, words(said));
        }
        window.click(Role::Button, DONE);
        assert_eq!(stops(&mut window), Some(true));
        window.hear(number, Hears::Ended(last.into()));
        assert!(window.markdown().contains(expected), "{said:?} {last:?}: {}", window.markdown());
        assert!(shows(&mut window, DICTATE), "the microphone is back");
        window.hear(number, words(" too late"));
        assert!(window.markdown().contains(expected), "nothing more is taken");
    }
}

#[test]
fn cancelling_takes_out_what_was_said_and_nothing_else() {
    let (mut window, number) = dictating(Corrections::Off);
    window.hear(number, words(" until Tuesday. We asked")).click(Role::Button, CANCEL);
    assert_eq!(stops(&mut window), Some(false));
    window.assert_markdown(TEXT);

    // What it was written over comes back with it.
    let mut window = window_over("It can wait");
    let number = listens(&mut window);
    window.hear(number, words(" That will not do. No"));
    assert!(window.markdown().contains("That will not do. No."), "{}", window.markdown());
    window.click(Role::Button, CANCEL).assert_markdown(TEXT);

    // What the author typed meanwhile is theirs to keep.
    let (mut window, number) = dictating(Corrections::Off);
    window.hear(number, words(" until Tuesday. We")).type_text(" (or so)").hear(number, words(" asked"));
    window.click(Role::Button, CANCEL);
    let left = window.markdown();
    assert!(left.contains("It can wait") && left.contains("(or so)"), "{left}");
    assert!(!left.contains("Tuesday") && !left.contains("asked."), "{left}");
}

fn window_over(selected: &str) -> Harness {
    let mut window = window(Speech::Ready, Corrections::Off);
    window.select(selected).click(Role::Button, DICTATE);
    window
}

#[test]
fn typing_and_an_input_method_go_on_beside_it() {
    let (mut window, number) = dictating(Corrections::Off);
    window.hear(number, words(" until"));
    window.input(InputEvent::SetComposition { text: " \u{304b}".into(), selection: None });
    // Words that come while something else is being composed wait for it.
    window.hear(number, words(" Tuesday")).input(InputEvent::Commit(" \u{706b}".into()));
    window.hear(number, words(" noon")).click(Role::Button, DONE).hear(number, Hears::Ended(String::new()));
    let text = window.markdown();
    assert!(text.contains("It can wait until \u{706b} Tuesday noon."), "{text}");
}

#[test]
fn the_key_starts_and_ends_it_and_types_when_it_is_used_to_type() {
    let mut window = window(Speech::Ready, Corrections::Off);
    // A press starts, and the next one ends.
    window.dictation_key(DictationKey::Down).advance(80).dictation_key(DictationKey::Up);
    let number = listens(&mut window);
    window.dictation_key(DictationKey::Down).advance(80).dictation_key(DictationKey::Up);
    assert_eq!(stops(&mut window), Some(true));
    window.hear(number, Hears::Ended(String::new()));

    // Held down, it listens until it is let go.
    window.dictation_key(DictationKey::Down).advance(10).advance(400);
    let number = listens(&mut window);
    window.advance(2000).dictation_key(DictationKey::Up);
    assert_eq!(stops(&mut window), Some(true));
    window.hear(number, Hears::Ended(String::new()));

    // With another key it types a character, and what a hold had begun is dropped.
    window.dictation_key(DictationKey::Down).dictation_key(DictationKey::With).dictation_key(DictationKey::Up);
    assert_eq!(asked(&mut window), []);
    window.dictation_key(DictationKey::Down).advance(10).advance(400).dictation_key(DictationKey::With);
    assert_eq!(stops(&mut window), Some(false));
}

#[test]
fn a_misheard_word_is_put_right_and_can_be_put_back() {
    let (mut window, number) = dictating(Corrections::Quick);
    window.hear(number, words(" until Anne when rings. The"));
    let sentences = reads_back(&mut window);
    let [(first, heard)] = sentences.as_slice() else { panic!("{sentences:?}") };
    assert_eq!(heard.sentence, "until Anne when rings.");
    assert!(heard.names.iter().any(|name| name == "Anwen Pryce"), "{:?}", heard.names);

    window.mend(*first, Ok(vec![Fix { at: 6..15, meant: "Anwen".into() }])).hear(number, words(" roof"));
    assert!(window.markdown().contains("until Anwen rings. The roof."), "{}", window.markdown());
    let mark = "Heard: Anne when. Press to put it back.";
    window.click(Role::Button, mark);
    assert!(window.markdown().contains("until Anne when rings. The roof."), "{}", window.markdown());
    window.assert_closed(Role::Button, mark);
}

#[test]
fn the_marks_go_once_their_paragraph_is_left() {
    let (mut window, number) = dictating(Corrections::Quick);
    window.hear(number, words(" until Tuesday")).click(Role::Button, DONE).hear(number, Hears::Ended(".".into()));
    let sentences = reads_back(&mut window);
    window.mend(sentences[0].0, Ok(vec![Fix { at: 6..13, meant: "Thursday".into() }]));
    let mark = "Heard: Tuesday. Press to put it back.";
    window.assert_open(Role::Button, mark).select("roof").assert_closed(Role::Button, mark);
    assert!(window.markdown().contains("until Thursday."));
}

#[test]
fn a_sentence_that_reads_otherwise_by_now_is_left_alone() {
    let (mut window, number) = dictating(Corrections::Quick);
    window.hear(number, words(" until Tuesday")).click(Role::Button, DONE).hear(number, Hears::Ended(".".into()));
    let (first, _) = reads_back(&mut window).remove(0);
    window.select("Tuesday").type_text("Friday").mend(first, Ok(vec![Fix { at: 6..13, meant: "Thursday".into() }]));
    assert!(window.markdown().contains("until Friday."), "{}", window.markdown());

    // One that could not be read back stays as it was heard.
    let (mut window, number) = dictating(Corrections::Quick);
    window.hear(number, words(" until Tuesday")).click(Role::Button, DONE).hear(number, Hears::Ended(".".into()));
    let (first, _) = reads_back(&mut window).remove(0);
    window.mend(first, Err(Trouble::Unreachable));
    assert!(window.markdown().contains("until Tuesday.") && shows(&mut window, DICTATE));
}

#[test]
fn a_microphone_that_fails_says_why_and_keeps_what_was_said() {
    let (mut window, number) = dictating(Corrections::Off);
    let why = "The microphone was disconnected.";
    window.hear(number, words(" until Tuesday")).hear(number, Hears::Failed(why.into()));
    window.assert_open(Role::Dialog, WINDOW).assert_open(Role::Alert, why);
    assert!(window.markdown().contains("wait until Tuesday"), "{}", window.markdown());
}

#[test]
fn a_word_can_be_said_to_look_it_up() {
    let mut window = window(Speech::Missing { why: None }, Corrections::Quick);
    window.key("Mod+D").assert_open(Role::Dialog, SEARCH);
    assert!(!shows(&mut window, "Say a word"), "it shows once there is a speech model");

    window.ui().set_dictation(Some(dictation(Speech::Ready)));
    let before = window.markdown();
    window.click(Role::Button, "Say a word");
    let number = listens(&mut window);
    window.hear(number, words(" Volatile.")).advance(100).advance(1000);
    assert_eq!(stops(&mut window), Some(true), "a pause after the word ends it");
    window.hear(number, Hears::Ended(String::new()));
    let matches = window.controls().into_iter().filter(|found| found.role == Role::ListBoxOption);
    assert!(matches.into_iter().any(|found| found.name.contains("volatile")));
    assert_eq!(window.markdown(), before);

    window.click(Role::Button, "Say a word");
    listens(&mut window);
    window.key("Escape").key("Escape").assert_closed(Role::Dialog, SEARCH);
    assert_eq!(stops(&mut window), Some(false), "closing the search stops it");
}
