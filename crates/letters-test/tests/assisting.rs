//! The writing assistant's settings, and the question whether it may be used in a document with a password.

use letters_assist::Model;
use letters_test::{Harness, Role};
use letters_ui::{Assistant, Here, Password, Request, Settings};

const TEXT: &str = "Their written quote covers the slates.";
const SWITCH: &str = "Writing assistant";
const KEY: &str = "Anthropic API key";

fn model(id: &str, name: &str, usual: bool) -> Model {
    Model { id: id.into(), name: name.into(), usual }
}

fn connected() -> Assistant {
    let models =
        vec![model("claude-opus-5-6", "Claude Opus 5.6", false), model("claude-sonnet-5-6", "Claude Sonnet 5.6", true)];
    Assistant { key: Some("4Zwk".into()), models }
}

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

/// What the window asked of its shell about the assistant.
fn asked(window: &mut Harness) -> Vec<Request> {
    let requests = window.ui().take_requests().into_iter();
    requests.filter(|request| !matches!(request, Request::Settings(_))).collect()
}

#[test]
fn nothing_of_it_shows_until_it_is_switched_on() {
    let mut window = window(false, connected());
    window.ui().set_assistant_here(Here { password: true, ..Here::default() });
    assert!(!offered(&mut window));
    assert!(!shows(&mut window, Role::Button, "Turn AI on"));
    window.key("Mod+Shift+P").type_text("ask");
    assert!(!shows(&mut window, Role::ListBoxOption, "Ask"), "the palette does not list it");
    window.key("Escape").settings("Assistant");
    assert!(!shows(&mut window, Role::Button, "Remove the key"));

    window.click(Role::Switch, SWITCH);
    let settings = Settings { assistant: true, ..Settings::default() };
    assert_eq!(window.ui().take_requests(), [Request::Settings(settings)]);
    assert!(shows(&mut window, Role::Button, "Remove the key"));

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
    assert_eq!(asked(&mut window), [Request::ConnectAssistant(Password::new("sk-ant-1"))]);

    let why = "The API key was not accepted.";
    window.ui().refuse_key(why);
    assert!(shows(&mut window, Role::Alert, why));
    window.click(Role::Button, "Connect");
    assert_eq!(asked(&mut window), [Request::ConnectAssistant(Password::new("sk-ant-1"))], "it can be tried again");
    window.ui().set_assistant(Some(connected()));
    assert!(!shows(&mut window, Role::PasswordInput, KEY));

    window.click(Role::Button, "Remove the key");
    assert_eq!(asked(&mut window), [Request::DisconnectAssistant]);
    window.ui().set_assistant(Some(Assistant::default()));
    assert_eq!(window.find(Role::PasswordInput, KEY).expect("the field").value.as_deref(), Some(""));
}

#[test]
fn the_model_is_the_most_recent_sonnet_unless_another_is_picked() {
    let mut window = window(true, connected());
    window.settings("Assistant").click(Role::Button, "Model");
    window.click(Role::MenuItemCheckBox, "Claude Opus 5.6");
    assert_eq!(window.ui().settings().model.as_deref(), Some("claude-opus-5-6"));
    window.click(Role::Button, "Model").click(Role::MenuItemCheckBox, "Most recent Sonnet (now Claude Sonnet 5.6)");
    assert_eq!(window.ui().settings().model, None);
}

#[test]
fn the_models_are_asked_for_when_they_are_about_to_be_offered() {
    let unlisted = Assistant { models: Vec::new(), ..connected() };
    let cases = [
        ("a key whose models are not known", true, unlisted.clone(), vec![Request::AssistantModels]),
        ("models that are known", true, connected(), vec![]),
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
        let mut window = window(true, connected());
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
    let mut window = window(true, connected());
    assert!(offered(&mut window));
    let ruled_out = Here { ruled_out: Some("Moreau".into()), password: true, answer: None };
    window.ui().set_assistant_here(ruled_out);
    assert!(!offered(&mut window));
    assert!(!shows(&mut window, Role::Button, "Turn AI on"), "there is nothing to ask");
    window.settings("Assistant");
    assert!(!shows(&mut window, Role::Switch, "In this document"));
}
