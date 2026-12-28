//! The writing assistant as the desktop asks it: over the network, with a key the keychain keeps.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex};
use std::{io, thread};

use common::{Answer as Says, Asked as Heard, Scratch};
use letters::assistant::{self, Allowed, Connected, Joined, Place, Trials, Tried};
use letters::keychain::Keychain;
use letters::remote::Roots;
use letters_assist::{Able, Answer, Asked, Passage, Prompt, Provider, Talk, Trouble};
use serde_json::{Value, json};

/// Kept in memory, never in the keychain of whoever runs the tests.
static KEYCHAIN: LazyLock<Keychain> = LazyLock::new(|| Keychain::in_memory().unwrap());

const KEY: &str = "sk-ant-test-wxyz";
const JSON: &str = "content-type: application/json\r\n";

/// The one model Anthropic lists here.
fn listed() -> Value {
    let can = json!({ "supported": true });
    let mut capabilities = json!({
        "effort": { "supported": true, "low": can, "medium": can, "high": can, "max": can },
        "thinking": { "supported": true, "types": { "adaptive": can, "enabled": can } },
    });
    for every in
        ["batch", "citations", "code_execution", "context_management", "image_input", "pdf_input", "structured_outputs"]
    {
        capabilities[every] = can.clone();
    }
    json!({
        "data": [{
            "type": "model", "id": "claude-sonnet-9", "display_name": "Claude Sonnet 9", "line": "sonnet",
            "lifecycle": "active", "created_at": "2027-02-01T00:00:00Z", "deprecated_at": null,
            "max_input_tokens": 1_000_000, "max_tokens": 128_000, "capabilities": capabilities,
        }],
        "has_more": false, "first_id": null, "last_id": null,
    })
}

/// Plays Anthropic's part: it knows one key and gives one answer.
fn anthropic(heard: &Heard) -> Says {
    if heard.header("authorization") != format!("Bearer {KEY}") {
        let no = json!({ "type": "error", "error": { "type": "authentication_error", "message": "invalid" } });
        return Says("401 Unauthorized", JSON, no.to_string().into_bytes());
    }
    let answer = match heard.line.split(['?', ' ']).nth(1) {
        Some("/v1/models") => listed(),
        _ => json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-9",
            "content": [{ "type": "text", "text": r#"{"answer":"It is fine.","options":[]}"# }],
            "stop_reason": "end_turn", "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 },
        }),
    };
    Says("200 OK", JSON, answer.to_string().into_bytes())
}

/// Plays a model on the author's own computer, which makes the edit it is tried with.
fn local(heard: &Heard) -> Says {
    let sent: Value = serde_json::from_slice(&heard.body).unwrap_or_default();
    let call = |name: &str, input: Value| json!({ "type": "tool_use", "id": name, "name": name, "input": input });
    let messages = sent["messages"].as_array().map_or(0, Vec::len);
    let answer = match (heard.line.as_str(), messages) {
        ("GET /v1/models", _) => json!({ "data": [{ "id": "qwen", "created": 1 }, { "id": "llama", "created": 2 }] }),
        ("POST /v1/messages", 0) => return Says("400 Bad Request", JSON, b"{}".to_vec()),
        ("POST /v1/messages", 1) => json!({ "stop_reason": "tool_use", "content": [
            call("read", json!({ "first": 1, "last": 3 })),
            call("change", json!({ "first": 3, "last": 3, "text": "The nets were mended by noon.", "label": "Were", "why": "" })),
        ] }),
        ("POST /v1/messages", _) => {
            json!({ "stop_reason": "end_turn", "content": [{ "type": "text", "text": "Mended." }] })
        }
        _ => return Says("404 Not Found", JSON, b"{}".to_vec()),
    };
    Says("200 OK", JSON, answer.to_string().into_bytes())
}

/// Connects `place` with `key` as a window does, where no browser is needed.
fn connect(place: Place, key: &str, roots: Roots) -> Result<Joined, String> {
    let nowhere = |_: &str| Err(io::Error::other("no browser"));
    assistant::connect(place, key, roots, Ok(*KEYCHAIN), &nowhere, &AtomicBool::new(false))
}

/// The assistant with `key`, where `answer` plays Anthropic's part, and what it was asked.
fn connected(key: &str, answer: fn(&Heard) -> Says) -> (Connected, Arc<Mutex<Vec<Heard>>>) {
    let (port, certificate, asked) = common::serve(answer);
    let roots = Roots::These(vec![certificate]);
    (Connected::new(claude_at(port), key, roots, None).unwrap(), asked)
}

fn claude_at(port: u16) -> Place {
    Place { provider: Provider::Anthropic, address: format!("https://localhost:{port}") }
}

fn question() -> Asked {
    Asked { passage: vec!["The boats came in late.".into()], question: "Is this clear?".into(), ..Asked::default() }
}

#[test]
fn a_key_that_works_is_connected_and_answers() {
    let (claude, asked) = connected(KEY, anthropic);

    let models = claude.models().unwrap();
    let answer = claude.ask(None, &question()).unwrap();

    assert_eq!(answer, Answer { text: "It is fine.".into(), options: Vec::new() });
    let asked = asked.lock().unwrap();
    let sent: Value = serde_json::from_slice(&asked.last().unwrap().body).unwrap();
    assert_eq!(sent["model"], "claude-sonnet-9", "nobody chose, so the most recent Sonnet is asked");
    let shown = claude.shown(&models, Some(Ok(Able::ALL)));
    assert_eq!(shown.key.as_deref(), Some("wxyz"), "the window learns no more of the key than its end");
    assert_eq!(shown.models, models);
}

#[test]
fn a_chat_is_answered_until_it_is_stopped() {
    let (claude, asked) = connected(KEY, anthropic);
    let passage = Passage { text: "The boats came in late.".into(), heading: None, fixed: false };
    let talk = Talk { passages: vec![passage], said: "Is this clear?".into(), ..Talk::default() };

    let reply = claude.talk(None, &talk, &AtomicBool::new(false)).unwrap();
    assert!(reply.text.contains("It is fine.") && reply.changes.is_empty(), "{reply:?}");
    let heard = asked.lock().unwrap().len();
    assert_eq!(claude.talk(None, &talk, &AtomicBool::new(true)), Err(Trouble::Stopped));
    assert_eq!(asked.lock().unwrap().len(), heard, "once stopped nothing more is sent");
}

#[test]
fn a_chart_is_fetched_as_it_was_plotted_and_deleted() {
    const CHART: &[u8] = b"\x89PNG\r\n\x1a\n\0\xff";
    let (claude, asked) = connected(KEY, |heard| {
        let ran = json!({
            "type": "bash_code_execution_result", "return_code": 0, "stderr": "", "stdout": "",
            "content": [{ "type": "bash_code_execution_output", "file_id": "file_1" }],
        });
        let says = match heard.line.split(' ').take(2).collect::<Vec<_>>()[..] {
            ["GET", "/v1/files/file_1/content"] => {
                return Says("200 OK", "content-type: application/octet-stream\r\n", CHART.to_vec());
            }
            ["GET", "/v1/files/file_1"] => json!({
                "type": "file", "id": "file_1", "filename": "tides.png", "mime_type": "image/png",
                "size_bytes": CHART.len(), "downloadable": true, "created_at": "2027-03-01T00:00:00Z",
                "expires_at": null,
            }),
            ["DELETE", "/v1/files/file_1"] => json!({ "type": "file_deleted", "id": "file_1" }),
            _ => json!({
                "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-sonnet-9",
                "content": [
                    { "type": "server_tool_use", "id": "srv_1", "name": "bash_code_execution", "input": {} },
                    { "type": "bash_code_execution_tool_result", "tool_use_id": "srv_1", "content": ran },
                    {
                        "type": "tool_use", "id": "call_1", "name": "write",
                        "input": { "text": "![Tides](tides.png)" },
                    },
                ],
                "stop_reason": "tool_use", "stop_sequence": null, "usage": { "input_tokens": 1, "output_tokens": 1 },
            }),
        };
        Says("200 OK", JSON, says.to_string().into_bytes())
    });
    let prompt = Prompt { said: "A chart of the tides".into(), ..Prompt::default() };

    let piece = claude.write(Some("claude-sonnet-9"), &prompt, &AtomicBool::new(false)).unwrap();

    assert_eq!(piece.pictures[0].bytes, CHART);
    let last = asked.lock().unwrap().last().unwrap().line.clone();
    assert_eq!(last, "DELETE /v1/files/file_1");
}

#[test]
fn trouble_on_the_way_is_told_apart() {
    let (wrong, _) = connected("sk-ant-wrong", anthropic);
    let (elsewhere, _) = connected(KEY, |_| Says("302 Found", "location: https://elsewhere.example/\r\n", Vec::new()));
    let (stranger, _) = {
        let (port, _, asked) = common::serve(anthropic);
        (Connected::new(claude_at(port), KEY, Roots::These(Vec::new()), None).unwrap(), asked)
    };
    let nobody = Connected::new(claude_at(1), KEY, Roots::These(Vec::new()), None).unwrap();
    let cases = [
        ("a key that is not known", wrong, Trouble::Key),
        ("an answer that points elsewhere, where the key is not sent", elsewhere, Trouble::Failed),
        ("a certificate nobody vouches for", stranger, Trouble::Unreachable),
        ("nobody there", nobody, Trouble::Unreachable),
    ];
    for (what, claude, expected) in cases {
        assert_eq!(claude.models().unwrap_err(), expected, "{what}");
    }
}

#[test]
fn an_address_is_taken_as_people_type_it() {
    let cases = [
        ("localhost:11434", Ok("http://localhost:11434")),
        (" http://localhost:11434/v1/ ", Ok("http://localhost:11434")),
        ("http://192.168.1.20:8080/v1/chat/completions", Ok("http://192.168.1.20:8080")),
        ("http://[::1]:8080", Ok("http://[::1]:8080")),
        ("desk.local:8000/llm/v1", Ok("http://desk.local:8000/llm")),
        ("models.example.org", Ok("https://models.example.org")),
        ("https://models.example.org/api/v1/messages", Ok("https://models.example.org/api")),
        ("http://models.example.org", Err("https")),
        ("http://203.0.113.7:8080", Err("https")),
        ("https://ada:secret@models.example.org", Err("password")),
        ("ftp://localhost", Err("not a web address")),
        ("my computer", Err("not a web address")),
        ("", Err("not a web address")),
    ];
    for (typed, expected) in cases {
        match (Place::typed(Provider::Other, typed), expected) {
            (Ok(place), Ok(address)) => assert_eq!(place.address, address, "{typed:?}"),
            (Err(why), Err(word)) => assert!(why.contains(word), "{typed:?}: {why}"),
            (came, _) => panic!("{typed:?}: {came:?}"),
        }
    }
}

#[test]
fn a_key_is_kept_until_it_is_forgotten() {
    let home = Scratch::new("assistant-key");
    let trials = Trials::of(&home.0);
    let (port, certificate, _) = common::serve(anthropic);
    let place = claude_at(port);
    let roots = || Roots::These(vec![certificate.clone()]);
    let kept = || assistant::kept(place.clone(), Ok(*KEYCHAIN), &trials).map(|(connected, _)| connected);

    let refused = connect(place.clone(), "sk-ant-wrong", roots()).err().expect("a key that is not known");
    assert!(refused.contains("did not accept this key"), "{refused}");
    assert!(kept().is_none(), "a key that does not work is not kept");

    let joined = connect(place.clone(), KEY, roots()).unwrap_or_else(|why| panic!("{why}"));
    assert_eq!((joined.models.len(), joined.unkept), (1, None));
    assert_eq!(kept().unwrap().shown(&[], None).key.as_deref(), Some("wxyz"));

    assistant::forget(&place, Ok(*KEYCHAIN)).unwrap();
    assert!(kept().is_none());
}

#[test]
fn a_model_of_the_authors_own_is_tried_once_and_needs_no_key() {
    let home = Scratch::new("assistant-local");
    let trials = Trials::of(&home.0);
    let (port, asked) = common::serve_plain(local);
    let place = Place::typed(Provider::Other, &format!("localhost:{port}/v1")).unwrap();

    let joined = connect(place.clone(), "", Roots::System).unwrap_or_else(|why| panic!("{why}"));
    let (models, able) = joined.connected.able(Some("llama"), joined.models);
    let able = able.unwrap();
    assert_eq!(models.iter().map(|model| model.id.as_str()).collect::<Vec<_>>(), ["qwen", "llama"]);
    assert!(able.tools && able.edits && !able.draws, "{able:?}");

    // The next time the app opens.
    assert!(assistant::kept(place.clone(), Ok(*KEYCHAIN), &trials).is_none(), "nothing says it was connected");
    let tried = Tried { model: Some("llama".into()), able };
    trials.keep(&place, &tried);
    let heard = asked.lock().unwrap().len();
    let (connected, known) = assistant::kept(place.clone(), Ok(*KEYCHAIN), &Trials::of(&home.0)).unwrap();
    assert_eq!((connected.place(), known), (&place, Some(tried)));
    assert_eq!(asked.lock().unwrap().len(), heard, "nothing is asked until the author does");

    trials.forget(&place);
    assert!(assistant::kept(place, Ok(*KEYCHAIN), &trials).is_none());
}

#[test]
fn openrouter_gives_a_key_to_an_author_who_signs_in() {
    let (port, certificate, asked) = common::serve(|heard| {
        let answer = match heard.line.as_str() {
            "POST /v1/auth/keys" => json!({ "key": "sk-or-abcd" }),
            _ if heard.header("authorization") != "Bearer sk-or-abcd" => {
                return Says("401 Unauthorized", JSON, b"{}".to_vec());
            }
            "GET /v1/key" => json!({ "data": {} }),
            _ => json!({ "data": [{
                "id": "anthropic/claude-sonnet-9", "name": "Anthropic: Claude Sonnet 9", "created": 1,
                "context_length": 1_000_000, "supported_parameters": ["tools", "structured_outputs"],
            }] }),
        };
        Says("200 OK", JSON, answer.to_string().into_bytes())
    });
    let place = Place { provider: Provider::OpenRouter, address: format!("https://localhost:{port}") };
    let roots = || Roots::These(vec![certificate.clone()]);
    let going = AtomicBool::new(false);
    // Plays the author, who agrees on the page they are sent to.
    let agrees = |page: &str| {
        assert!(page.starts_with("https://openrouter.ai/auth?"), "{page}");
        let (back, state) = (common::query(page, "callback_url"), common::query(page, "state"));
        let back: u16 = back.trim_end_matches("%2F").rsplit("%3A").next().unwrap().parse().unwrap();
        thread::spawn(move || common::browse(back, &format!("/?code=a-code&state={state}")));
        Ok(())
    };

    let joined = assistant::connect(place.clone(), "", roots(), Ok(*KEYCHAIN), &agrees, &going);
    let joined = joined.unwrap_or_else(|why| panic!("{why}"));

    assert_eq!(joined.models[0].id, "anthropic/claude-sonnet-9");
    assert_eq!(joined.connected.shown(&[], None).key.as_deref(), Some("abcd"));
    let trade: Value = serde_json::from_slice(&asked.lock().unwrap()[0].body).unwrap();
    assert_eq!((&trade["code"], &trade["code_challenge_method"]), (&json!("a-code"), &json!("S256")));

    let given_up = AtomicBool::new(true);
    let waits = |_: &str| Ok(());
    let heard = asked.lock().unwrap().len();
    assert!(assistant::connect(place, "", roots(), Ok(*KEYCHAIN), &waits, &given_up).is_err());
    assert_eq!(asked.lock().unwrap().len(), heard, "nothing is asked for an author who gave up");
}

#[test]
fn a_service_that_cannot_be_used_says_what_to_do() {
    let (port, _) = common::serve_plain(|_| Says("200 OK", JSON, br#"{"data":[]}"#.to_vec()));
    let (page, _) = common::serve_plain(|_| Says("404 Not Found", "content-type: text/html\r\n", b"<p>No".to_vec()));
    let at = |provider, port| Place { provider, address: format!("http://localhost:{port}") };
    let cases = [
        (at(Provider::LmStudio, 1), "Start its local server"),
        (at(Provider::LmStudio, port), "Download one"),
        (at(Provider::Other, 1), "Nothing answers at this address"),
        (at(Provider::Other, port), "no model"),
        (at(Provider::Other, page), "no model"),
    ];
    for (place, expected) in cases {
        let why = connect(place.clone(), "", Roots::System).err().expect("no service");
        assert!(why.contains(expected), "{place:?}: {why}");
    }
}

#[test]
fn the_authors_word_on_a_document_is_kept_for_that_document() {
    let home = Scratch::new("assistant-allowed");
    assert_eq!(Allowed::of(&home.0).said("diary"), None, "nobody was asked yet");

    Allowed::of(&home.0).say("diary", false);
    Allowed::of(&home.0).say("report", true);
    Allowed::of(&home.0).say("diary", true);
    Allowed::of(&home.0).say("report", false);

    let allowed = Allowed::of(&home.0);
    assert_eq!((allowed.said("diary"), allowed.said("report")), (Some(true), Some(false)), "the last word stands");
    assert_eq!(allowed.said("other"), None);
}
