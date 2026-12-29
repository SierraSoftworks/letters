//! The answers of services other than Anthropic's, over a connection that plays their part.

use anthropic::transport::TransportError;
use anthropic::transport::mock::{InstantSleep, MockHttpClient};
use letters_assist::elsewhere::Elsewhere;
use letters_assist::{Able, Asked, Heard, Mender, Passage, Prompt, Provider, Read, Service, Talk, Trouble, usual};
use pollster::block_on;
use serde_json::{Value, json};

const MODEL: &str = "some-model";
/// A model that can do all there is, and one that has only words.
const FULL: Able = Able { tools: true, edits: true, draws: true, charts: false, paints: true, room: None };
const WORDS: Able = Able { draws: false, paints: false, ..FULL };

fn service(provider: Provider, http: &MockHttpClient) -> Elsewhere {
    let address = provider.address().unwrap_or("http://localhost:11434");
    Elsewhere::new(provider, address, "a-key", http.clone(), InstantSleep::new())
}

/// What a model says and the tools it calls, as `provider` puts it.
fn step(provider: Provider, text: &str, calls: &[(&str, Value)]) -> String {
    let calls = calls.iter().enumerate();
    match provider {
        Provider::OpenAi => {
            let mut output = vec![json!({ "type": "reasoning", "id": "rs_1", "encrypted_content": "x" })];
            if !text.is_empty() {
                let said = json!({ "type": "output_text", "text": text });
                output.push(json!({ "type": "message", "role": "assistant", "content": [said] }));
            }
            output.extend(calls.map(|(at, (name, asked))| {
                let (id, asked) = (format!("call_{at}"), asked.to_string());
                json!({ "type": "function_call", "call_id": id, "name": name, "arguments": asked })
            }));
            json!({ "status": "completed", "error": null, "output": output }).to_string()
        }
        _ => {
            let mut content = vec![json!({ "type": "text", "text": text })];
            content.extend(calls.map(|(at, (name, asked))| {
                json!({ "type": "tool_use", "id": format!("call_{at}"), "name": name, "input": asked })
            }));
            // Some say so also where they stopped for a tool.
            json!({ "type": "message", "content": content, "stop_reason": "end_turn" }).to_string()
        }
    }
}

/// What was said in a request, whatever its format.
fn said(sent: &Value) -> Vec<Value> {
    sent["messages"].as_array().or(sent["input"].as_array()).unwrap().clone()
}

fn asked(passage: &str, section: &str) -> Asked {
    Asked {
        passage: vec![passage.into()],
        section: section.into(),
        earlier: Vec::new(),
        question: "Other words?".into(),
    }
}

fn passage(text: &str) -> Passage {
    Passage { text: text.into(), ..Passage::default() }
}

fn talk(passages: Vec<Passage>) -> Talk {
    Talk { passages, said: "Make the rain heavier.".into(), ..Talk::default() }
}

fn read(first: usize, last: usize) -> (&'static str, Value) {
    ("read", json!({ "first": first, "last": last }))
}

fn change(at: usize, text: &str) -> (&'static str, Value) {
    ("change", json!({ "first": at, "last": at, "text": text, "label": "A change", "why": "" }))
}

const PLAIN: &str = r#"{"answer":"Two ways.","options":[{"paragraphs":["The boats were late."]}]}"#;

#[test]
fn each_service_lists_the_models_that_can_write() {
    let routed = |id: &str, name: &str, created: i64, takes: &str| {
        json!({ "id": id, "name": name, "created": created, "context_length": 1_000_000,
            "supported_parameters": ["tools", takes], "architecture": { "input_modalities": ["text", "image"] } })
    };
    let lm = |key: &str, kind: &str, loaded: Value| json!({ "key": key, "display_name": key.to_uppercase(), "type": kind, "loaded_instances": loaded });
    let made = |id: &str, created: i64| json!({ "id": id, "created": created });
    let cases = [
        (
            Provider::OpenRouter,
            vec![
                json!({ "data": {} }),
                json!({ "data": [
                routed("qwen/qwen-9", "Qwen: Qwen 9", 9, "structured_outputs"),
                routed("anthropic/claude-sonnet-8", "Anthropic: Claude Sonnet 8", 1, "structured_outputs"),
                routed("anthropic/claude-sonnet-9", "Anthropic: Claude Sonnet 9", 2, "structured_outputs"),
                routed("anthropic/claude-haiku-9", "Anthropic: Claude Haiku 9", 1, "structured_outputs"),
                routed("old/model", "Old: Model", 3, "temperature"),
            ] }),
            ],
            vec!["Claude Sonnet 9", "Claude Sonnet 8", "Claude Haiku 9", "Qwen 9"],
        ),
        (
            Provider::OpenAi,
            vec![json!({ "data": [
                made("gpt-6-luna", 3), made("gpt-6.2-sol", 2), made("gpt-6.2-sol-2027-01-01", 2), made("gpt-4o", 1),
                made("gpt-image-3", 4), made("whisper-1", 1), made("gpt-6.3-astra", 5), made("gpt-7-sol", 6),
            ] })],
            vec!["GPT-7 Sol", "GPT-6.3 Astra", "GPT-6 Luna", "GPT-6.2 Sol"],
        ),
        (
            Provider::LmStudio,
            vec![json!({ "models": [
                lm("embedder", "embedding", json!([])),
                lm("qwen", "llm", json!([])),
                lm("gemma", "llm", json!([{ "config": { "context_length": 8192 } }])),
            ] })],
            vec!["GEMMA", "QWEN"],
        ),
        (
            Provider::Other,
            vec![json!({ "data": [made("llama3:latest", 1), made("nomic-embed-text", 2)] })],
            vec!["llama3:latest"],
        ),
    ];
    for (provider, answers, names) in cases {
        let http = MockHttpClient::new();
        for answer in answers {
            http.push_json(200, answer.to_string());
        }

        let models = block_on(service(provider, &http).models()).unwrap();

        assert_eq!(models.iter().map(|model| model.name.as_str()).collect::<Vec<_>>(), names, "{provider:?}");
        assert_eq!(usual(&models).unwrap().name, names[0], "{provider:?}: the one that is asked at first");
        let quick = if provider == Provider::OpenRouter { "Claude Haiku 9" } else { names[0] };
        assert_eq!(letters_assist::quick(&models).unwrap().name, quick, "{provider:?}: the one that corrects");
    }
}

#[test]
fn a_question_is_answered_in_the_form_of_each_service() {
    let cases = [
        (Provider::OpenRouter, "https://openrouter.ai/api/v1/messages"),
        (Provider::OpenAi, "https://api.openai.com/v1/responses"),
        (Provider::LmStudio, "http://localhost:1234/v1/messages"),
    ];
    for (provider, address) in cases {
        let http = MockHttpClient::new();
        http.push_json(200, step(provider, PLAIN, &[]));

        let question = asked("The boats came in late.", "The harbour.");
        let answer = block_on(service(provider, &http).ask(Some(MODEL), &question)).unwrap();

        assert_eq!(answer.text, "Two ways.", "{provider:?}");
        assert_eq!(answer.options, [["The boats were late."]], "{provider:?}");
        let sent = http.last_request();
        assert_eq!(sent.uri.to_string(), address);
        assert_eq!(sent.header("authorization"), Some("Bearer a-key"), "{provider:?}");
        assert_eq!(sent.json()["model"], MODEL, "{provider:?}");
        assert!(said(&sent.json())[0].to_string().contains("came in late"), "{provider:?}");
    }
}

#[test]
fn nothing_is_left_at_a_service_that_would_keep_it() {
    let cases = [
        (Provider::OpenAi, "/store", json!(false)),
        (Provider::OpenRouter, "/provider/data_collection", json!("deny")),
    ];
    for (provider, field, expected) in cases {
        let http = MockHttpClient::new();
        http.push_json(200, step(provider, PLAIN, &[]));
        block_on(service(provider, &http).ask(Some(MODEL), &asked("A.", "A."))).unwrap();
        assert_eq!(http.last_request().json().pointer(field), Some(&expected), "{provider:?}");
    }
}

#[test]
fn an_answer_of_a_local_model_is_read_whatever_stands_around_it() {
    let cases = [
        ("the form alone", PLAIN.to_owned(), "Two ways.", 1),
        ("with words around it", format!("Sure!\n```json\n{PLAIN}\n```"), "Two ways.", 1),
        ("after what it thought", format!("<think>{{Hm}}</think>{PLAIN}"), "Two ways.", 1),
        ("words alone", "It is fine as it is.".to_owned(), "It is fine as it is.", 0),
    ];
    for (what, text, expected, options) in cases {
        let http = MockHttpClient::new();
        http.push_json(200, step(Provider::LmStudio, &text, &[]));
        let answer = block_on(service(Provider::LmStudio, &http).ask(Some(MODEL), &asked("A.", "A."))).unwrap();
        assert_eq!((answer.text.as_str(), answer.options.len()), (expected, options), "{what}");
    }
}

#[test]
fn a_chat_works_with_the_tools_at_every_service() {
    for provider in [Provider::OpenRouter, Provider::OpenAi, Provider::LmStudio] {
        let http = MockHttpClient::new();
        http.push_json(200, step(provider, "", &[read(1, 9)]));
        http.push_json(200, step(provider, "", &[change(2, "It poured."), change(7, "No.")]));
        http.push_json(200, step(provider, "Heavier now.", &[]));
        let service = service(provider, &http).found(MODEL, FULL);

        let talk = talk(vec![passage("The boats came in late."), passage("It rained.")]);
        let reply = block_on(service.talk(Some(MODEL), &talk, &|| false)).unwrap();

        assert_eq!((reply.text.as_str(), reply.read), ("Heavier now.", Read::Whole), "{provider:?}");
        let changes: Vec<_> = reply.changes.iter().map(|change| (change.passages.clone(), &*change.with)).collect();
        assert_eq!(changes, [(1..2, "It poured.")], "{provider:?}");
        let sent: Vec<Vec<Value>> = http.requests().iter().map(|sent| said(&sent.json())).collect();
        assert!(sent[2].starts_with(&sent[1]), "{provider:?}: each step goes on from the one before");
        assert!(!sent[0].iter().any(|said| said.to_string().contains("came in late")), "{provider:?}");
        assert!(sent[1].last().unwrap().to_string().contains("came in late"), "{provider:?}: {:?}", sent[1]);
        let refused = sent[2].last().unwrap().to_string();
        assert!(refused.contains("call_1") && refused.contains("passages 1 to 2"), "{provider:?}: {refused}");
    }
}

#[test]
fn a_model_is_tried_before_it_is_trusted() {
    let right = change(3, "The nets were mended by noon.");
    let wrong = change(3, "The nets were repaired at noon.");
    // What the model holds as it is loaded, in tokens.
    let loaded = |room: u32| json!([{ "config": { "context_length": room } }]);
    let none = Able::default();
    let cases = [
        ("the right word", vec![read(1, 3)], vec![right.clone()], 32_768, Able { tools: true, edits: true, ..none }),
        ("other words too", vec![read(1, 3)], vec![wrong], 32_768, Able { tools: true, ..none }),
        ("no change", vec![read(1, 3)], vec![], 32_768, Able { tools: true, ..none }),
        ("no tool", vec![], vec![], 32_768, none),
        ("hardly any room", vec![read(1, 3)], vec![right], 2_048, none),
    ];
    for (what, first, then, room, expected) in cases {
        let provider = Provider::LmStudio;
        let http = MockHttpClient::new();
        for calls in [&first, &then] {
            if !calls.is_empty() {
                http.push_json(200, step(provider, "", calls));
            }
        }
        http.push_json(200, step(provider, "Done.", &[]));
        let listed = json!({ "models": [{ "key": MODEL, "type": "llm", "loaded_instances": loaded(room) }] });
        http.push_json(200, listed.to_string());

        let able = block_on(service(provider, &http).able(MODEL)).unwrap();

        assert_eq!(able, Able { room: Some(room), ..expected }, "{what}");
    }

    let nobody = MockHttpClient::new();
    nobody.push_json(401, "{}");
    assert_eq!(block_on(service(Provider::OpenRouter, &nobody).able(MODEL)), Err(Trouble::Key));
}

#[test]
fn a_model_with_little_room_reads_what_stands_round_the_author() {
    let http = MockHttpClient::new();
    http.push_json(200, step(Provider::LmStudio, "", &[read(1, 99), ("find", json!({ "text": "word" }))]));
    http.push_json(200, step(Provider::LmStudio, "Here.", &[]));
    let service = service(Provider::LmStudio, &http).found(MODEL, Able { room: Some(8_192), ..WORDS });
    let long = |at: usize| passage(&format!("Passage {at}. {}", "word ".repeat(300)));
    let mut talk = talk((1..=40).map(long).collect());
    talk.passages[18] = Passage { heading: Some(1), ..passage("# The nets") };
    talk.at = Some(20..21);

    block_on(service.talk(Some(MODEL), &talk, &|| false)).unwrap();

    let told = said(&http.last_request().json()).last().unwrap().to_string();
    assert!(told.contains("Passage 21."), "{told}");
    assert!(!told.contains("Passage 18."), "the section before is left out: {told}");
    assert!(!told.contains("Passage 40."), "so is what does not fit: {told}");
    let sent = http.last_request().json();
    let most = sent["max_tokens"].as_u64().unwrap();
    assert!(sent.to_string().len() / 4 + usize::try_from(most).unwrap() < 8_192, "{most} for the answer");
}

#[test]
fn a_question_is_cut_to_the_room_there_is() {
    let http = MockHttpClient::new();
    http.push_json(200, step(Provider::LmStudio, PLAIN, &[]));
    let service = service(Provider::LmStudio, &http).found(MODEL, Able { room: Some(4_096), ..WORDS });
    let section = format!("{}The boats came in late.{}", "é before ".repeat(2_000), " after ü".repeat(2_000));

    block_on(service.ask(Some(MODEL), &asked("The boats came in late.", &section))).unwrap();

    let sent = http.last_request().json().to_string();
    assert!(sent.contains("before The boats came in late. after"), "{sent}");
    assert!(sent.len() / 3 < 4_096, "{}", sent.len());

    let long = asked(&"word ".repeat(2_000), "");
    assert_eq!(block_on(service.ask(Some(MODEL), &long)), Err(Trouble::TooLong));
}

#[test]
fn another_service_is_asked_in_the_format_it_has() {
    let refused = json!({ "error": { "message": "model is required" } }).to_string();
    let cases = [
        ("one like Anthropic's", 400, "/v1/messages", Provider::Other),
        ("one like OpenAI's", 404, "/v1/responses", Provider::OpenAi),
    ];
    for (what, status, path, speaks) in cases {
        let http = MockHttpClient::new();
        http.push_json(status, refused.clone());
        for _ in 0..2 {
            http.push_json(200, step(speaks, PLAIN, &[]));
        }
        let service = service(Provider::Other, &http);
        for _ in 0..2 {
            block_on(service.ask(Some(MODEL), &asked("A.", "A."))).unwrap();
        }
        let paths: Vec<String> = http.requests()[1..].iter().map(|sent| sent.uri.path().to_owned()).collect();
        assert_eq!(paths, [path, path], "{what}: it is found out once");
    }
}

#[test]
fn trouble_is_told_apart() {
    let error = |code: &str, message: &str| json!({ "error": { "code": code, "message": message } }).to_string();
    let cases = [
        (401, error("invalid_api_key", ""), Trouble::Key),
        (402, error("", "Insufficient credits"), Trouble::Credit),
        (429, error("insufficient_quota", ""), Trouble::Credit),
        (429, error("rate_limit_exceeded", ""), Trouble::Busy),
        (404, error("model_not_found", ""), Trouble::Model),
        (400, error("context_length_exceeded", ""), Trouble::TooLong),
        (400, error("", "This is longer than the context size (4096 tokens)"), Trouble::TooLong),
        (500, "<html>".to_owned(), Trouble::Failed),
        (200, "<html>".to_owned(), Trouble::Failed),
    ];
    for (status, answer, expected) in cases {
        let http = MockHttpClient::new();
        // What is worth another try is tried again before the author hears of it.
        for _ in 0..3 {
            http.push_json(status, answer.clone());
        }
        let trouble = block_on(service(Provider::OpenAi, &http).ask(Some(MODEL), &asked("A.", "A.")));
        assert_eq!(trouble, Err(expected), "{status} {answer}");
    }

    let nobody = [(Provider::OpenAi, Trouble::Unreachable), (Provider::LmStudio, Trouble::Asleep)];
    for (provider, expected) in nobody {
        let http = MockHttpClient::new();
        http.push_error(TransportError::connect("nobody there"));
        assert_eq!(block_on(service(provider, &http).models()), Err(expected), "{provider:?}");
    }
}

/// Asks for a passage of a model that can do `able`.
fn write(provider: Provider, http: &MockHttpClient, able: Able) -> Result<letters_assist::Piece, Trouble> {
    let prompt = Prompt { passages: vec![passage("The boats came in late.")], after: 1, said: "A picture".into() };
    block_on(service(provider, http).found(MODEL, able).write(Some(MODEL), &prompt, &|| false))
}

#[test]
fn a_picture_is_painted_where_the_service_can() {
    let paint = ("paint", json!({ "what": "A harbour at dusk" }));
    let writes = |text: &str| ("write", json!({ "text": text }));
    // The first bytes of a JPEG, in base64.
    let painted = json!({ "data": [{ "b64_json": "/9j/4AAQ" }] }).to_string();
    let painters = json!({ "data": [
        { "id": "openai/gpt-image-1", "created": 1 }, { "id": "openai/gpt-image-2", "created": 2 },
        { "id": "other/image", "created": 3 },
    ] });
    for provider in [Provider::OpenRouter, Provider::OpenAi] {
        let http = MockHttpClient::new();
        http.push_json(200, step(provider, "", std::slice::from_ref(&paint)));
        http.push_json(200, painters.to_string()).push_json(200, painted.clone());
        http.push_json(200, step(provider, "", &[writes("![The harbour](picture-1.jpg)")]));

        let piece = write(provider, &http, FULL).unwrap();

        let [picture] = piece.pictures.as_slice() else { panic!("{piece:?}") };
        assert_eq!((picture.name.as_str(), &picture.bytes[..3]), ("picture-1.jpg", &b"\xff\xd8\xff"[..]));
        let asked = http.requests()[2].json();
        assert_eq!((&asked["model"], &asked["prompt"]), (&json!("openai/gpt-image-2"), &json!("A harbour at dusk")));
        let shown = said(&http.last_request().json()).last().unwrap().to_string();
        assert!(shown.contains("image/jpeg") && shown.contains("/9j/4AAQ"), "{provider:?}: it is looked at: {shown}");
    }

    let http = MockHttpClient::new();
    http.push_json(200, step(Provider::OpenAi, "", &[paint]));
    http.push_json(200, painters.to_string()).push_json(403, "{}");
    http.push_json(200, step(Provider::OpenAi, "", &[writes("Without one.")]));
    let piece = write(Provider::OpenAi, &http, FULL).unwrap();
    assert_eq!((piece.text.as_str(), piece.pictures.len()), ("Without one.", 0), "the passage is worth having");
}

#[test]
fn a_model_is_offered_only_the_tools_it_can_use() {
    for (able, expected) in [(FULL, 2), (WORDS, 0)] {
        let http = MockHttpClient::new();
        http.push_json(200, step(Provider::OpenAi, "", &[("write", json!({ "text": "Words." }))]));
        write(Provider::OpenAi, &http, able).unwrap();
        let tools = http.last_request().json()["tools"].clone();
        let makes = |tool: &&Value| tool["name"] == "draw" || tool["name"] == "paint";
        assert_eq!(tools.as_array().unwrap().iter().filter(makes).count(), expected, "{able:?}");
    }
}

#[test]
fn a_misheard_word_is_put_right_at_every_service() {
    let heard = Heard { sentence: "I want to right it.".into(), ..Heard::default() };
    for provider in [Provider::OpenRouter, Provider::OpenAi, Provider::LmStudio] {
        let http = MockHttpClient::new();
        http.push_json(200, step(provider, r#"{"fixes":[{"heard":"right it","meant":"write it"}]}"#, &[]));

        let fixes = block_on(service(provider, &http).mend(Mender::Assistant(Some(MODEL)), &heard)).unwrap();

        let fixes: Vec<_> = fixes.iter().map(|fix| (&heard.sentence[fix.at.clone()], fix.meant.as_str())).collect();
        assert_eq!(fixes, [("right", "write")], "{provider:?}");
    }
}
