//! The writing assistant as the desktop asks it: over the network, with a key the keychain keeps.

mod common;

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, LazyLock, Mutex};

use common::{Answer as Says, Asked as Heard, Scratch};
use letters::assistant::{self, Allowed, Connected};
use letters::keychain::Keychain;
use letters::remote::Roots;
use letters_assist::{Answer, Asked, Passage, Prompt, Talk, Trouble};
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

/// The assistant with `key`, where `answer` plays Anthropic's part, and what it was asked.
fn connected(key: &str, answer: fn(&Heard) -> Says) -> (Connected, Arc<Mutex<Vec<Heard>>>) {
    let (port, certificate, asked) = common::serve(answer);
    let roots = Roots::These(vec![certificate]);
    (Connected::at(&format!("https://localhost:{port}"), key, roots).unwrap(), asked)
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
    let shown = claude.shown(&models);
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
        (Connected::at(&format!("https://localhost:{port}"), KEY, Roots::These(Vec::new())).unwrap(), asked)
    };
    let nobody = Connected::at("https://localhost:1", KEY, Roots::These(Vec::new())).unwrap();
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
fn a_key_is_kept_until_it_is_forgotten() {
    assert_eq!(assistant::kept(&KEYCHAIN), Ok(None));
    assistant::keep(&KEYCHAIN, KEY).unwrap();
    assert_eq!(assistant::kept(&KEYCHAIN).unwrap().as_deref(), Some(KEY));
    assistant::forget(&KEYCHAIN).unwrap();
    assert_eq!(assistant::kept(&KEYCHAIN), Ok(None));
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
