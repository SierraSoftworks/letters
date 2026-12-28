//! What the writing assistant of a browser asks through the server, tried against a stand-in for the AI
//! services on this machine.

mod common;

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

use axum::http::{Method, StatusCode};
use common::{Browser, Raw, Server, URL, query};
use letters_api::{AssistantKey, AssistantKeys, JSON, paths};
use serde_json::{Value, json};

const KEY: &str = "sk-ant-of-ada-4Zwk";
const OFF: &str = "[assistant]\nenabled = false";

/// A request as the stand-in heard it, its headers in lower case.
#[derive(Clone, Debug)]
struct Heard {
    line: String,
    headers: String,
    body: String,
}

/// Every AI service at once. A model called `status-…` is answered with that status, and OpenRouter's sign-in
/// with a key for the code "granted".
struct Services {
    address: String,
    heard: Arc<Mutex<Vec<Heard>>>,
}

impl Services {
    fn start() -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let hears = heard.clone();
        thread::spawn(move || {
            for mut socket in listener.incoming().flatten() {
                let mut reader = BufReader::new(socket.try_clone().unwrap());
                let (mut line, mut headers, mut long) = (String::new(), String::new(), 0);
                reader.read_line(&mut line).unwrap();
                loop {
                    let mut header = String::new();
                    if reader.read_line(&mut header).unwrap() <= 2 {
                        break;
                    }
                    let header = header.to_ascii_lowercase();
                    if let Some(length) = header.strip_prefix("content-length:") {
                        long = length.trim().parse().unwrap();
                    }
                    headers.push_str(&header);
                }
                let mut body = vec![0; long];
                reader.read_exact(&mut body).unwrap();
                let body = String::from_utf8(body).unwrap();
                let said: Value = serde_json::from_str(&body).unwrap_or_default();
                let (status, kind, answer) = answer(&line, &said);
                hears.lock().unwrap().push(Heard { line, headers, body });
                let head = format!(
                    "HTTP/1.1 {status} So\r\ncontent-type: {kind}\r\nset-cookie: theirs=1\r\nretry-after: 7\r\n\
                     content-length: {}\r\nconnection: close\r\n\r\n",
                    answer.len()
                );
                let _ = socket.write_all(&[head.as_bytes(), answer.as_bytes()].concat());
            }
        });
        Self { address, heard }
    }

    fn heard(&self) -> Vec<Heard> {
        std::mem::take(&mut self.heard.lock().unwrap())
    }
}

fn answer(line: &str, said: &Value) -> (u16, &'static str, String) {
    if line.contains("/v1/auth/keys") {
        let key = if said["code"] == "granted" { json!({ "key": "sk-or-granted-9xYz" }) } else { json!({}) };
        return (200, JSON, key.to_string());
    }
    let status = said["model"].as_str().and_then(|model| model.strip_prefix("status-")?.parse().ok());
    match status {
        Some(status) => (status, "application/json; charset=utf-8", json!({ "error": "no" }).to_string()),
        None if line.contains("/content") => (200, "text/html", "<script>".into()),
        None => (200, JSON, json!({ "said": "hello" }).to_string()),
    }
}

async fn keep(browser: &mut Browser, service: &str, key: &str) -> Raw {
    let body = serde_json::to_vec(&AssistantKey { key: key.into() }).unwrap();
    browser.send(Method::PUT, &paths::assistant_key(service), JSON, body, &[("origin", URL)]).await
}

async fn ask(browser: &mut Browser, method: Method, path: &str, body: &Value) -> Raw {
    let body = if body.is_null() { Vec::new() } else { serde_json::to_vec(body).unwrap() };
    let told = [("origin", URL), ("anthropic-version", "2023-06-01"), ("x-own", "letters")];
    browser.send(method, path, JSON, body, &told).await
}

fn at(service: &str, path: &str) -> String {
    format!("{}{path}", paths::assistant(service))
}

#[tokio::test]
async fn a_request_goes_on_with_the_persons_own_key_and_nothing_else_of_theirs() {
    let services = Services::start();
    let server = Server::assisting("assistant-asks", "", &services.address);
    let mut ada = server.reader("ada", &[]);
    let kept = keep(&mut ada, "anthropic", KEY).await;
    assert_eq!(kept.status, StatusCode::NO_CONTENT, "{}", kept.text());
    let cookie = kept.cookies()[0];
    assert!(cookie.contains("HttpOnly") && cookie.contains("Secure") && !cookie.contains("sk-ant"), "{cookie}");
    let told: AssistantKeys = ada.get(paths::ASSISTANT).await.json();
    assert_eq!(told.keys.into_iter().collect::<Vec<_>>(), [("anthropic".to_owned(), "4Zwk".to_owned())]);

    let question = json!({ "model": "claude", "messages": [] });
    let raw = ask(&mut ada, Method::POST, &at("anthropic", "/v1/messages?beta=true"), &question).await;
    assert_eq!((raw.status, raw.json::<Value>()), (StatusCode::OK, json!({ "said": "hello" })));
    assert!(raw.cookies().is_empty(), "a service sets no cookie here");
    let heard = services.heard();
    assert_eq!(heard.len(), 1);
    assert!(heard[0].line.starts_with("POST /anthropic/v1/messages?beta=true "), "{}", heard[0].line);
    assert_eq!(serde_json::from_str::<Value>(&heard[0].body).unwrap(), question);
    let headers = &heard[0].headers;
    assert!(headers.contains("authorization: bearer sk-ant-of-ada-4zwk") && headers.contains("anthropic-version"));
    assert!(!headers.contains("cookie") && !headers.contains("x-own") && !headers.contains("letters.example"));
}

#[tokio::test]
async fn an_answer_comes_back_as_it_is_and_never_as_a_page() {
    let services = Services::start();
    let server = Server::assisting("assistant-answers", "", &services.address);
    let mut ada = server.reader("ada", &[]);
    keep(&mut ada, "openai", KEY).await;
    keep(&mut ada, "anthropic", KEY).await;
    for status in [400, 401, 429, 529] {
        let question = json!({ "model": format!("status-{status}") });
        let raw = ask(&mut ada, Method::POST, &at("openai", "/v1/responses"), &question).await;
        assert_eq!((raw.status.as_u16(), raw.header("retry-after")), (status, "7"));
        assert_eq!(raw.json::<Value>(), json!({ "error": "no" }));
    }
    let file = ask(&mut ada, Method::GET, &at("anthropic", "/v1/files/file_1/content"), &Value::Null).await;
    assert_eq!(file.header("content-type"), "application/octet-stream");
    assert_eq!(file.header("x-content-type-options"), "nosniff");
}

#[tokio::test]
async fn only_what_the_assistant_needs_of_a_service_goes_through() {
    let services = Services::start();
    let server = Server::assisting("assistant-paths", "", &services.address);
    let mut ada = server.reader("ada", &[]);
    for service in ["anthropic", "openrouter", "openai"] {
        assert_eq!(keep(&mut ada, service, KEY).await.status, StatusCode::NO_CONTENT, "{service}");
    }
    let cases = [
        (Method::GET, "anthropic", "/v1/models", true),
        (Method::DELETE, "anthropic", "/v1/files/file_1", true),
        (Method::GET, "openrouter", "/v1/key", true),
        (Method::POST, "openai", "/v1/images/generations", true),
        (Method::POST, "anthropic", "/v1/files", false),
        (Method::GET, "anthropic", "/v1/files", false),
        (Method::GET, "anthropic", "/v1/files/..%2F..%2Fv1%2Forganizations/content", false),
        (Method::GET, "anthropic", "/v1/organizations/me", false),
        (Method::POST, "openrouter", "/v1/keys", false),
        (Method::POST, "openai", "/v1/messages", false),
        (Method::GET, "lmstudio", "/v1/models", false),
        (Method::GET, "elsewhere.example", "/v1/models", false),
    ];
    for (method, service, path, passes) in cases {
        let raw = ask(&mut ada, method.clone(), &at(service, path), &Value::Null).await;
        assert_eq!(raw.status == StatusCode::OK, passes, "{method} {service} {path}: {}", raw.status);
        assert_eq!(services.heard().len(), usize::from(passes), "{method} {service} {path}");
    }
}

#[tokio::test]
async fn nobody_else_can_use_a_key() {
    let services = Services::start();
    let server = Server::assisting("assistant-others", "", &services.address);
    let mut ada = server.reader("ada", &[]);
    keep(&mut ada, "anthropic", KEY).await;
    let models = at("anthropic", "/v1/models");

    // Ben signs in with the browser that Ada used, or with a copy of her cookie.
    let mut ben = server.reader("ben", &[]);
    for (name, value) in &ada.cookies {
        ben.cookies.entry(name.clone()).or_insert_with(|| value.clone());
    }
    assert!(ben.get(paths::ASSISTANT).await.json::<AssistantKeys>().keys.is_empty());
    assert_eq!(ben.get(&models).await.status, StatusCode::UNAUTHORIZED);
    // Her key, called another service's.
    let mut moved = server.reader("ada", &[]);
    moved.cookies.insert("letters_openai_key".into(), ada.cookies["letters_anthropic_key"].clone());
    assert_eq!(moved.get(&at("openai", "/v1/models")).await.status, StatusCode::UNAUTHORIZED);
    // Nobody is signed in.
    let mut gone = server.visitor();
    gone.cookies = ada.cookies.clone();
    gone.cookies.remove("letters_session");
    assert_eq!(gone.get(&models).await.status, StatusCode::UNAUTHORIZED);
    // Another site's page asks with Ada's cookies.
    let elsewhere = [("origin", "https://elsewhere.example")];
    let raw = ada.send(Method::POST, &at("anthropic", "/v1/messages"), JSON, b"{}".to_vec(), &elsewhere).await;
    assert_eq!(raw.status, StatusCode::FORBIDDEN);
    assert!(services.heard().is_empty(), "nothing went on");

    // Ada takes it back.
    let raw = ask(&mut ada, Method::DELETE, &paths::assistant_key("anthropic"), &Value::Null).await;
    assert_eq!(raw.status, StatusCode::NO_CONTENT);
    assert_eq!(ada.get(&models).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_owner_who_rules_the_assistant_out_has_nothing_passed_on() {
    let services = Services::start();
    let server = Server::assisting("assistant-off", OFF, &services.address);
    let mut ada = server.reader("ada", &[]);
    assert_eq!(keep(&mut ada, "anthropic", KEY).await.status, StatusCode::FORBIDDEN);
    assert_eq!(ada.get(paths::ASSISTANT).await.status, StatusCode::FORBIDDEN);
    assert_eq!(ada.get(&at("anthropic", "/v1/models")).await.status, StatusCode::FORBIDDEN);
    assert_eq!(ada.get(paths::OPENROUTER_PAGE).await.status, StatusCode::FORBIDDEN);
    assert!(services.heard().is_empty());
}

#[tokio::test]
async fn what_is_no_key_is_refused() {
    let server = Server::new("assistant-no-key");
    let mut ada = server.reader("ada", &[]);
    for key in ["", "  ", "two words", "line\nbreak", "ключ", &"x".repeat(600)] {
        let raw = keep(&mut ada, "anthropic", key).await;
        assert_eq!(raw.status, StatusCode::BAD_REQUEST, "{key:?}");
    }
    assert!(ada.get(paths::ASSISTANT).await.json::<AssistantKeys>().keys.is_empty());
}

#[tokio::test]
async fn a_person_who_signs_in_at_openrouter_comes_back_with_a_key() {
    let services = Services::start();
    let server = Server::assisting("assistant-openrouter", "", &services.address);
    let mut stranger = server.visitor();
    assert_eq!(stranger.get(paths::OPENROUTER_PAGE).await.location(), paths::sign_in_page(paths::OPENROUTER_PAGE));

    let mut ada = server.reader("ada", &[]);
    let begun = |raw: &Raw| {
        let (page, said) = raw.location().split_once('?').expect("a page to agree on");
        assert_eq!(page, "https://openrouter.ai/auth");
        query(said)
    };
    let asked = begun(&ada.get(paths::OPENROUTER_PAGE).await);
    assert_eq!(asked["callback_url"], format!("{URL}{}", paths::OPENROUTER_BACK_PAGE));
    let back = |code: &str, state: &str| format!("{}?code={code}&state={state}", paths::OPENROUTER_BACK_PAGE);

    // Someone else's sign-in leaves this browser with no key, and ends the one that was under way.
    let raw = ada.get(&back("granted", "theirs")).await;
    assert_eq!(raw.status, StatusCode::BAD_REQUEST);
    assert_eq!(ada.get(&back("granted", &asked["state"])).await.status, StatusCode::BAD_REQUEST);
    assert!(services.heard().is_empty());

    // One that OpenRouter does not stand by, one that took too long, and one that goes through.
    let cases = [("made-up", 0, StatusCode::BAD_GATEWAY), ("granted", 3600, StatusCode::BAD_REQUEST)];
    for (code, takes, expected) in cases {
        let asked = begun(&ada.get(paths::OPENROUTER_PAGE).await);
        server.wait(takes);
        assert_eq!(ada.get(&back(code, &asked["state"])).await.status, expected, "{code} after {takes} s");
    }
    services.heard();
    let asked = begun(&ada.get(paths::OPENROUTER_PAGE).await);
    let raw = ada.get(&back("granted", &asked["state"])).await;
    assert_eq!(raw.status, StatusCode::OK, "{}", raw.text());
    assert!(raw.text().contains("OpenRouter is connected") && !raw.text().contains("sk-or"));
    let traded: Value = serde_json::from_str(&services.heard()[0].body).unwrap();
    assert_eq!(traded["code_challenge_method"], "S256");
    let told: AssistantKeys = ada.get(paths::ASSISTANT).await.json();
    assert_eq!(told.keys["openrouter"], "9xYz");
}
