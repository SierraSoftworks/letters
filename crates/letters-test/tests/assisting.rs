//! The writing assistant's settings, and the question whether it may be used in a document with a password.

use letters_assist::{Able, Provider, Trouble};
use letters_test::{Harness, Role, assistant};
use letters_ui::{Assistant, Here, Password, Request, Settings};

const TEXT: &str = "Their written quote covers the slates.";
const SWITCH: &str = "Writing assistant";
const KEY: &str = "Anthropic API key";
const ADDRESS: &str = "Address of the AI service";

/// A window whose shell has an assistant, switched on or not.
fn window(on: bool, assistant: Assistant) -> Harness {
    let mut window = Harness::doc(TEXT);
    window.resize(1400.0, 1400.0);
    window.ui().set_settings(Settings { assistant: on, ..Settings::default() });
    window.ui().set_assistant(Some(assistant));
    window
}

fn shows(window: &mut Harness, role: Role, name: &str) -> bool {
    window.find(role, name).is_some()
}

fn offered(window: &mut Harness) -> bool {
    window.select("written quote");
    shows(window, Role::Button, "Ask")
}

fn connects(key: &str, address: &str) -> Request {
    Request::ConnectAssistant { key: Password::new(key), address: address.into() }
}

/// What the window asked of its shell about the assistant.
fn asked(window: &mut Harness) -> Vec<Request> {
    let requests = window.ui().take_requests().into_iter();
    requests.filter(|request| !matches!(request, Request::Settings(_))).collect()
}

#[test]
fn nothing_of_it_shows_until_it_is_switched_on() {
    let mut window = window(false, assistant());
    window.ui().set_assistant_here(Here { password: true, ..Here::default() });
    assert!(!offered(&mut window));
    assert!(!shows(&mut window, Role::Button, "Turn AI on"));
    window.key("Mod+Shift+P").type_text("ask");
    assert!(!shows(&mut window, Role::ListBoxOption, "Ask"), "the palette does not list it");
    window.key("Escape").settings("Assistant");
    assert!(!shows(&mut window, Role::Button, "Disconnect"));

    window.click(Role::Switch, SWITCH);
    let settings = Settings { assistant: true, ..Settings::default() };
    assert_eq!(window.ui().take_requests(), [Request::Settings(settings)]);
    assert!(shows(&mut window, Role::Button, "Disconnect"));

    // A shell that has none says nothing of it.
    let mut window = Harness::doc(TEXT);
    window.key("Mod+,");
    assert!(!shows(&mut window, Role::Tab, "Assistant"));
}

#[test]
fn a_key_is_handed_on_once_and_kept_only_until_it_is_taken() {
    let mut window = window(true, Assistant::default());
    assert!(!offered(&mut window), "there is no key yet");
    window.settings("Assistant").click(Role::PasswordInput, KEY).type_text(" sk-ant-1 ").key("Enter").key("Enter");
    assert_eq!(asked(&mut window), [connects("sk-ant-1", "")]);

    let why = "The API key was not accepted.";
    window.ui().refuse_assistant(why);
    assert!(shows(&mut window, Role::Alert, why));
    window.click(Role::Button, "Connect");
    assert_eq!(asked(&mut window), [connects("sk-ant-1", "")], "it can be tried again");
    window.ui().set_assistant(Some(assistant()));
    assert!(!shows(&mut window, Role::PasswordInput, KEY));

    window.click(Role::Button, "Disconnect");
    assert_eq!(asked(&mut window), [Request::DisconnectAssistant]);
    window.ui().set_assistant(Some(Assistant::default()));
    assert_eq!(window.find(Role::PasswordInput, KEY).expect("the field").value.as_deref(), Some(""));
}

/// Something the person does in the window.
type Does<'a> = &'a dyn Fn(&mut Harness);

#[test]
fn each_service_is_connected_by_what_it_takes() {
    let key = |label| move |window: &mut Harness| _ = window.click(Role::PasswordInput, label).type_text("sk-1");
    let address = |window: &mut Harness| {
        window.click(Role::TextInput, ADDRESS).type_text("http://localhost:11434");
    };
    let nothing = |_: &mut Harness| {};
    let cases: [(&str, Does, &str, Request); 5] = [
        ("Claude", &key(KEY), "Connect", connects("sk-1", "")),
        ("OpenAI", &key("OpenAI API key"), "Connect", connects("sk-1", "")),
        ("OpenRouter", &nothing, "Sign in with OpenRouter", connects("", "")),
        ("LM Studio", &nothing, "Connect", connects("", "")),
        ("Other", &address, "Connect", connects("", "http://localhost:11434")),
    ];
    for (service, fill, button, expected) in cases {
        let mut window = window(true, Assistant::default());
        window.settings("Assistant").click(Role::Button, service);
        fill(&mut window);
        window.click(Role::Button, button);
        assert_eq!(asked(&mut window), [expected], "{service}");
    }
}

#[test]
fn signing_in_can_be_given_up() {
    let give_up: [(&str, Does); 2] = [
        ("cancelled", &|window| _ = window.click(Role::Button, "Cancel")),
        ("another service", &|window| _ = window.click(Role::Button, "OpenAI")),
    ];
    for (what, give_up) in give_up {
        let mut window = window(true, Assistant::default());
        window.settings("Assistant").click(Role::Button, "OpenRouter").click(Role::Button, "Sign in with OpenRouter");
        asked(&mut window);
        give_up(&mut window);
        assert_eq!(asked(&mut window), [Request::CancelAssistant], "{what}");
    }
}

#[test]
fn only_what_the_model_can_do_is_offered() {
    let tools = Able { edits: false, ..Able::ALL };
    let small = Able { tools: false, edits: false, room: Some(4_096), ..Able::ALL };
    let cases = [
        ("all of it", Some(Ok(Able::ALL)), true, None),
        ("no safe edits", Some(Ok(tools)), true, Some("failed a test edit")),
        ("no tools", Some(Ok(Able { room: None, ..small })), false, Some("could not use the tools")),
        ("no room", Some(Ok(small)), false, Some("too little room")),
        ("not known yet", None, false, Some("Checking")),
        ("not to be known", Some(Err(Trouble::Unreachable)), false, Some("could not be checked")),
    ];
    for (what, able, chats, says) in cases {
        let mut window = window(false, Assistant { able, ..assistant() });
        let model = Some("claude-sonnet-5-6".to_owned());
        let service = Provider::Other;
        window.ui().set_settings(Settings { assistant: true, service, model, ..Settings::default() });
        assert!(offered(&mut window), "{what}: a passage can always be asked about");
        assert_eq!(shows(&mut window, Role::Button, "Chat with Claude"), chats, "{what}");
        window.settings("Assistant");
        let told = |says: &str| window.controls().iter().any(|found| found.name.contains(says));
        assert!(says.is_none_or(told), "{what}: Settings says why");
    }
}

#[test]
fn the_model_is_the_most_recent_sonnet_unless_another_is_picked() {
    let mut window = window(true, assistant());
    window.settings("Assistant").click(Role::Button, "Model");
    window.click(Role::MenuItemCheckBox, "Claude Opus 5.6");
    assert_eq!(window.ui().settings().model.as_deref(), Some("claude-opus-5-6"));
    window.click(Role::Button, "Model").click(Role::MenuItemCheckBox, "Most recent Sonnet (now Claude Sonnet 5.6)");
    assert_eq!(window.ui().settings().model, None);
}

#[test]
fn the_models_are_asked_for_when_they_are_about_to_be_offered() {
    let unlisted = Assistant { models: Vec::new(), ..assistant() };
    let cases = [
        ("a key whose models are not known", true, unlisted.clone(), vec![Request::AssistantModels]),
        ("models that are known", true, assistant(), vec![]),
        ("no key", true, Assistant::default(), vec![]),
        ("switched off", false, unlisted, vec![]),
    ];
    for (what, on, assistant, expected) in cases {
        let mut window = window(on, assistant);
        assert_eq!(asked(&mut window), [], "{what}: nothing is asked before they are");
        window.key("Mod+,");
        assert_eq!(asked(&mut window), [], "{what}: nor while another tab is open");
        window.click(Role::Tab, "Assistant");
        assert_eq!(asked(&mut window), expected, "{what}");
    }
}

#[test]
fn a_document_with_a_password_keeps_it_out_until_the_person_lets_it_in() {
    for (says, on) in [("Turn AI on", true), ("Keep it off", false)] {
        let mut window = window(true, assistant());
        window.ui().set_protected(Some(true));
        assert!(!offered(&mut window));
        window.click(Role::Button, says);
        assert_eq!(asked(&mut window), [Request::AssistantHere(on)]);
        assert!(!shows(&mut window, Role::Button, says), "the question goes once it is answered");
        assert_eq!(offered(&mut window), on);
        // The answer can be changed in the settings.
        window.settings("Assistant").click(Role::Switch, "In this document").key("Escape");
        assert_eq!(asked(&mut window), [Request::AssistantHere(!on)]);
        assert_eq!(offered(&mut window), !on);
    }
}

#[test]
fn a_server_s_owner_can_rule_it_out() {
    let mut window = window(true, assistant());
    assert!(offered(&mut window));
    let ruled_out = Here { ruled_out: Some("Moreau".into()), password: true, answer: None };
    window.ui().set_assistant_here(ruled_out);
    assert!(!offered(&mut window));
    assert!(!shows(&mut window, Role::Button, "Turn AI on"), "there is nothing to ask");
    window.settings("Assistant");
    assert!(!shows(&mut window, Role::Switch, "In this document"));
}

#[test]
fn a_page_offers_what_its_server_can_pass_on() {
    let served = Assistant { server: Some("letters.example".into()), ..Assistant::default() };
    let mut window = window(true, served);
    window.settings("Assistant");
    // Another service is as much the server's to pass on.
    for service in ["OpenAI", "Claude", "OpenRouter"] {
        assert!(shows(&mut window, Role::Button, service), "{service}");
        window.click(Role::Button, service);
        for near in ["LM Studio", "Other"] {
            assert!(!shows(&mut window, Role::Button, near), "{near} runs where the server does not reach");
        }
    }
    let ruled_out = Here { ruled_out: Some("letters.example".into()), ..Here::default() };
    window.ui().set_assistant_here(ruled_out);
    assert!(!shows(&mut window, Role::Switch, SWITCH), "there is nothing to switch on");
    assert!(!shows(&mut window, Role::Button, "Claude"));
}
