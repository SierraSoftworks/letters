//! The writing assistant of a browser: the person's own keys for AI services, and the requests made with them.
//!
//! A script on a page may never read such a key, so the browser asks here and the server passes the request on
//! with the key. It keeps none: each is sealed in a cookie of the browser that brought it, bound to the person
//! who did. Requests go to the services in [`SERVICES`] and to nothing else, and nothing of a request or an
//! answer is kept or logged.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::rejection::JsonRejection;
use axum::extract::{DefaultBodyLimit, Path, Query, RawQuery, State};
use axum::http::header::{ACCEPT, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, RETRY_AFTER, SET_COOKIE};
use axum::http::header::{HeaderName, X_CONTENT_TYPE_OPTIONS};
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode};
use axum::response::{AppendHeaders, IntoResponse, Redirect, Response};
use axum::routing::{any, get, put};
use axum::{Json, Router, body::Bytes};
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use letters_api::{AssistantKey, AssistantKeys, Code, Error, JSON, paths};
use letters_assist::Provider;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use ureq::Agent;

use crate::api::blocking;
use crate::auth::{browser, cookie};
use crate::error::{Answer, Refusal};
use crate::ids::{base64url, random, secret};
use crate::oidc::form;
use crate::session::{self, Signed};
use crate::store::Table;
use crate::{App, Shared, pages};

/// The services a browser's assistant may use. The rest answer on the author's own computer, which the
/// server is not.
const SERVICES: [Provider; 3] = [Provider::Anthropic, Provider::OpenRouter, Provider::OpenAi];
/// Where OpenRouter asks a person whether an app may have a key of theirs.
const ROUTER: &str = "https://openrouter.ai/auth";

/// How long a service may take to answer. One that writes a passage takes minutes.
const PATIENCE: Duration = Duration::from_secs(300);
/// The most a request and its answer may hold, in bytes. Either may carry pictures.
const LONGEST: usize = 16 << 20;
/// How many requests are passed on at once, for everyone together and for one person.
const AT_ONCE: usize = 48;
const EACH: usize = 6;
/// The longest key, in characters. A cookie holds no more than 4 KB.
const LONGEST_KEY: usize = 512;
/// How much of a key the page is told, so that the person can tell which one it is.
const SHOWN: usize = 4;
/// How long a browser keeps a key: as long as browsers keep a cookie at all.
const KEPT: u64 = 400 * 24 * 60 * 60;
/// How long a person has at OpenRouter.
const SIGN_IN_TIME: u64 = 10 * 60;
/// The cookie of a sign-in at OpenRouter that is under way, and what it is sealed for.
const SIGN_IN_COOKIE: &str = "letters_openrouter";

/// What of a request goes on to the service.
const TOLD: [HeaderName; 4] =
    [CONTENT_TYPE, ACCEPT, HeaderName::from_static("anthropic-version"), HeaderName::from_static("anthropic-beta")];

/// What the cookies are sealed with, under [`ITSELF`]. When the state is lost, every key is asked for again.
const SECRETS: Table<String> = Table::new("secrets");
const ITSELF: &str = "assistant";

pub fn routes() -> Router<Shared> {
    Router::new()
        .route(paths::ASSISTANT, get(keys))
        .route("/api/v1/assistant/{service}/key", put(keep_key).delete(forget_key))
        .route("/api/v1/assistant/{service}/{*path}", any(pass_on).layer(DefaultBodyLimit::max(LONGEST)))
        .route(paths::OPENROUTER_PAGE, get(sign_in))
        .route(paths::OPENROUTER_BACK_PAGE, get(signed_in))
}

/// How many requests each person has under way, and the turns there are for everyone.
pub struct Line {
    turns: Arc<Semaphore>,
    each: Arc<Mutex<HashMap<String, usize>>>,
    /// Where a service answers instead of its own address, for tests.
    instead: Option<String>,
}

impl Default for Line {
    fn default() -> Self {
        Self { turns: Arc::new(Semaphore::new(AT_ONCE)), each: Arc::default(), instead: None }
    }
}

/// A request that is under way. It holds its turn until it is dropped.
struct Turn {
    _turn: OwnedSemaphorePermit,
    each: Arc<Mutex<HashMap<String, usize>>>,
    who: String,
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut each = self.each.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(under_way) = each.get_mut(&self.who) {
            *under_way -= 1;
            if *under_way == 0 {
                each.remove(&self.who);
            }
        }
    }
}

impl Line {
    /// With every service at the address `instead`, under its own id.
    pub fn to(instead: String) -> Self {
        Self { instead: Some(instead), ..Self::default() }
    }

    fn turn(&self, who: &str) -> Answer<Turn> {
        let busy = || Refusal::slow(5, "The assistant is answering all it can just now. Try again in a moment.");
        let turn = self.turns.clone().try_acquire_owned().map_err(|_| busy())?;
        let mut each = self.each.lock().unwrap_or_else(PoisonError::into_inner);
        let under_way = each.entry(who.to_owned()).or_default();
        if *under_way >= EACH {
            return Err(busy());
        }
        *under_way += 1;
        Ok(Turn { _turn: turn, each: self.each.clone(), who: who.to_owned() })
    }

    fn address(&self, service: Provider) -> String {
        match &self.instead {
            Some(instead) => format!("{instead}/{}", service.id()),
            None => service.address().unwrap_or_default().to_owned(),
        }
    }

    /// Asks a service, whose answer is given whatever its status is.
    fn ask(&self, request: Request<Bytes>) -> Result<(StatusCode, HeaderMap, Vec<u8>), ureq::Error> {
        let config = Agent::config_builder()
            .https_only(self.instead.is_none())
            .timeout_global(Some(PATIENCE))
            // The key goes to the service alone, and nowhere it sends the server on to.
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .user_agent("Letters");
        let agent = Agent::new_with_config(match self.instead {
            Some(_) => config.proxy(None).build(),
            None => config.build(),
        });
        let (parts, body) = request.into_parts();
        let answered = match body.is_empty() {
            true => agent.run(Request::from_parts(parts, ()))?,
            false => agent.run(Request::from_parts(parts, &body[..]))?,
        };
        let (parts, mut body) = answered.into_parts();
        let body = body.with_config().limit(LONGEST as u64).read_to_vec()?;
        Ok((parts.status, parts.headers, body))
    }
}

/// Whether the assistant may ask this of `service`.
fn may(service: Provider, method: &Method, path: &str) -> bool {
    let steps: Vec<&str> = path.split('/').collect();
    let plain = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    let (reads, asks) = (*method == Method::GET, *method == Method::POST);
    match (service, &steps[..]) {
        (_, ["v1", "models"]) => reads,
        (Provider::Anthropic | Provider::OpenRouter, ["v1", "messages"]) => asks,
        (Provider::Anthropic, ["v1", "files", id]) => plain(id) && (reads || *method == Method::DELETE),
        (Provider::Anthropic, ["v1", "files", id, "content"]) => plain(id) && reads,
        (Provider::OpenRouter, ["v1", "key"] | ["v1", "images", "models"]) => reads,
        (Provider::OpenAi, ["v1", "responses"]) => asks,
        (Provider::OpenRouter | Provider::OpenAi, ["v1", "images", "generations"]) => asks,
        _ => false,
    }
}

impl App {
    /// The same server asking a stand-in for the AI services, for tests: see [`Line::to`].
    pub fn with_assistant(self, line: Line) -> Self {
        Self { assistant: line, ..self }
    }

    /// Refuses everything here where the owner ruled the assistant out.
    fn assists(&self) -> Answer<()> {
        match self.config.assistant.enabled {
            true => Ok(()),
            false => Err(Refusal::forbidden("The owner of this server has turned the writing assistant off.")),
        }
    }

    fn cipher(&self) -> Answer<XChaCha20Poly1305> {
        let kept = match self.store.get(&SECRETS, ITSELF)? {
            Some(kept) => kept,
            None => self.store.write(|batch| match batch.get(&SECRETS, ITSELF)? {
                Some(kept) => Ok(kept),
                None => {
                    let made = secret();
                    batch.put(&SECRETS, ITSELF, &made)?;
                    Ok(made)
                }
            })?,
        };
        Ok(XChaCha20Poly1305::new(&<[u8; 32]>::from(Sha256::digest(kept.as_bytes())).into()))
    }

    /// Seals `text` so that only this server can open it, for the same person and the same use.
    fn seal(&self, who: &Signed, of: &str, text: &str) -> Answer<String> {
        let (nonce, bound) = (random::<24>(), bound(who, of));
        let sealed = self.cipher()?.encrypt(&XNonce::from(nonce), Payload { msg: text.as_bytes(), aad: &bound });
        let sealed = sealed.map_err(|_| Refusal::new(Code::Internal, "The key could not be sealed."))?;
        Ok(base64url(&[&nonce[..], &sealed].concat()))
    }

    /// What was sealed for this person and this use. Anything else is as good as nothing.
    fn unseal(&self, who: &Signed, of: &str, sealed: &str) -> Answer<Option<String>> {
        let cipher = self.cipher()?;
        let bytes = URL_SAFE_NO_PAD.decode(sealed).unwrap_or_default();
        Ok(bytes.split_first_chunk::<24>().and_then(|(nonce, sealed)| {
            let opened = cipher.decrypt(&XNonce::from(*nonce), Payload { msg: sealed, aad: &bound(who, of) });
            String::from_utf8(opened.ok()?).ok()
        }))
    }

    /// The person's key for `service`, if their browser holds one.
    fn assistant_key(&self, who: &Signed, headers: &HeaderMap, service: Provider) -> Answer<Option<String>> {
        match session::cookie(headers, &cookie_name(service)) {
            Some(sealed) => self.unseal(who, service.id(), sealed),
            None => Ok(None),
        }
    }

    /// The cookie that keeps the person's key for `service`.
    fn key_cookie(&self, who: &Signed, service: Provider, key: &str) -> Answer<HeaderValue> {
        let sealed = self.seal(who, service.id(), key)?;
        Ok(cookie(self, &cookie_name(service), &sealed, paths::ASSISTANT, KEPT))
    }
}

fn bound(who: &Signed, of: &str) -> Vec<u8> {
    format!("letters assistant\n{of}\n{}", who.person.id).into_bytes()
}

fn cookie_name(service: Provider) -> String {
    format!("letters_{}_key", service.id())
}

/// The service an address calls `id`, if a browser may use it.
fn named(id: &str) -> Answer<Provider> {
    Provider::of(id).filter(|service| SERVICES.contains(service)).ok_or_else(Refusal::not_found)
}

async fn keys(State(app): State<Shared>, who: Signed, headers: HeaderMap) -> Answer<Json<AssistantKeys>> {
    app.assists()?;
    blocking(move || {
        let mut found = AssistantKeys::default();
        for service in SERVICES {
            if let Some(key) = app.assistant_key(&who, &headers, service)? {
                let ends = key.char_indices().rev().nth(SHOWN - 1).map_or("", |(at, _)| &key[at..]);
                found.keys.insert(service.id().into(), ends.into());
            }
        }
        Ok(Json(found))
    })
    .await
}

async fn keep_key(
    State(app): State<Shared>,
    who: Signed,
    Path(service): Path<String>,
    given: Result<Json<AssistantKey>, JsonRejection>,
) -> Answer<Response> {
    app.assists()?;
    let service = named(&service)?;
    let key = given.map(|Json(given)| given.key.trim().to_owned()).unwrap_or_default();
    if key.is_empty() || key.len() > LONGEST_KEY || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Refusal::invalid("This is not a key. Check that you copied all of it."));
    }
    let kept = blocking(move || app.key_cookie(&who, service, &key)).await?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, kept)]).into_response())
}

/// A person may always take their key back, also where the assistant was ruled out since.
async fn forget_key(State(app): State<Shared>, _: Signed, Path(service): Path<String>) -> Answer<Response> {
    let gone = cookie(&app, &cookie_name(named(&service)?), "", paths::ASSISTANT, 0);
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, gone)]).into_response())
}

async fn pass_on(
    State(app): State<Shared>,
    who: Signed,
    Path((service, path)): Path<(String, String)>,
    RawQuery(query): RawQuery,
    method: Method,
    headers: HeaderMap,
    body: Bytes,
) -> Answer<Response> {
    app.assists()?;
    let service = named(&service)?;
    if !may(service, &method, &path) {
        return Err(Refusal::not_found());
    }
    let turn = app.assistant.turn(&who.person.id)?;
    let answered = blocking(move || {
        let _turn = turn;
        let key = app.assistant_key(&who, &headers, service)?;
        let key = key.ok_or_else(|| Refusal::new(Code::SignedOut, "There is no key for this AI service."))?;
        let query = query.map(|query| format!("?{query}")).unwrap_or_default();
        let mut request = Request::builder()
            .method(method)
            .uri(format!("{}/{path}{query}", app.assistant.address(service)))
            .header(AUTHORIZATION, format!("Bearer {key}"));
        for name in TOLD {
            if let Some(value) = headers.get(&name) {
                request = request.header(name, value);
            }
        }
        let request = request.body(body).map_err(|_| Refusal::invalid("This cannot be asked of an AI service."))?;
        Ok(app.assistant.ask(request))
    });
    Ok(match answered.await? {
        Ok((status, headers, body)) => handed_back(status, &headers, body),
        Err(error) => lost(&error),
    })
}

/// A service's answer, as data that no browser takes for a page of the server's own.
fn handed_back(status: StatusCode, headers: &HeaderMap, body: Vec<u8>) -> Response {
    let kind = headers.get(CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let kind = if kind.starts_with(JSON) { JSON } else { "application/octet-stream" };
    let mut answer = (status, [(CONTENT_TYPE, kind), (CACHE_CONTROL, "no-store")], body).into_response();
    answer.headers_mut().insert(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Some(wait) = headers.get(RETRY_AFTER) {
        answer.headers_mut().insert(RETRY_AFTER, wait.clone());
    }
    answer
}

/// Why a service did not answer. The status tells the assistant one that is slow from one that is out of reach.
fn lost(error: &ureq::Error) -> Response {
    crate::logs::warn(&format!("an AI service did not answer: {error}"));
    match error {
        ureq::Error::Timeout(_) => {
            let slow = Error::new(Code::Upstream, "The AI service took too long to answer.");
            (StatusCode::GATEWAY_TIMEOUT, Json(slow)).into_response()
        }
        _ => Refusal::new(Code::Upstream, "The AI service could not be reached.").into_response(),
    }
}

/// A sign-in at OpenRouter that is under way, as the browser keeps it.
#[derive(Serialize, Deserialize)]
struct Pending {
    state: String,
    verifier: String,
    expires: u64,
}

async fn sign_in(State(app): State<Shared>, headers: HeaderMap) -> Response {
    let Ok(who) = browser(&app, &Method::GET, &headers) else {
        return Redirect::to(&paths::sign_in_page(paths::OPENROUTER_PAGE)).into_response();
    };
    let began = blocking({
        let app = app.clone();
        move || {
            app.assists()?;
            let pending = Pending { state: secret(), verifier: secret(), expires: app.now() + SIGN_IN_TIME };
            let page = form(&[
                ("callback_url", &format!("{}{}", app.config.server.url, paths::OPENROUTER_BACK_PAGE)),
                ("code_challenge", &base64url(&Sha256::digest(pending.verifier.as_bytes()))),
                ("code_challenge_method", "S256"),
                ("state", &pending.state),
                ("key_label", "Letters"),
            ]);
            let sealed = app.seal(&who, SIGN_IN_COOKIE, &json!(pending).to_string())?;
            Ok((format!("{ROUTER}?{page}"), sealed))
        }
    });
    match began.await {
        Ok((page, sealed)) => {
            let pending = cookie(&app, SIGN_IN_COOKIE, &sealed, paths::OPENROUTER_PAGE, SIGN_IN_TIME);
            ([(SET_COOKIE, pending)], Redirect::to(&page)).into_response()
        }
        Err(refusal) => pages::not_connected(&app, &refusal).await,
    }
}

/// What OpenRouter sends a browser back with.
#[derive(Deserialize)]
struct Back {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
}

async fn signed_in(State(app): State<Shared>, headers: HeaderMap, Query(back): Query<Back>) -> Response {
    let finished = blocking({
        let app = app.clone();
        move || app.trade(&headers, &back)
    });
    let spent = (SET_COOKIE, cookie(&app, SIGN_IN_COOKIE, "", paths::OPENROUTER_PAGE, 0));
    match finished.await {
        Ok(kept) => (AppendHeaders([spent, (SET_COOKIE, kept)]), pages::connected(&app).await).into_response(),
        Err(refusal) => (AppendHeaders([spent]), pages::not_connected(&app, &refusal).await).into_response(),
    }
}

impl App {
    /// Trades what OpenRouter sent the browser back with for a key, and gives the cookie that keeps it.
    fn trade(&self, headers: &HeaderMap, back: &Back) -> Answer<HeaderValue> {
        self.assists()?;
        let who = browser(self, &Method::GET, headers)?;
        let pending = match session::cookie(headers, SIGN_IN_COOKIE) {
            Some(sealed) => self.unseal(&who, SIGN_IN_COOKIE, sealed)?,
            None => None,
        };
        let pending: Option<Pending> = pending.and_then(|pending| serde_json::from_str(&pending).ok());
        // Coming back from someone else's sign-in would have this person write with that one's key.
        let ours = pending.filter(|pending| pending.state == back.state && self.now() < pending.expires);
        let stale = "This was started in another browser, or too long ago. Start again from Settings.";
        let pending = ours.ok_or_else(|| Refusal::invalid(stale))?;
        let trade = json!({
            "code": back.code, "code_verifier": pending.verifier, "code_challenge_method": "S256",
        });
        let _turn = self.assistant.turn(&who.person.id)?;
        let request = Request::post(format!("{}/v1/auth/keys", self.assistant.address(Provider::OpenRouter)))
            .header(CONTENT_TYPE, JSON)
            .body(Bytes::from(trade.to_string()))
            .map_err(|_| Refusal::invalid(stale))?;
        let (_, _, said) = self.assistant.ask(request).map_err(|error| {
            crate::logs::warn(&format!("OpenRouter could not be asked for a key: {error}"));
            Refusal::new(Code::Upstream, "OpenRouter could not be reached. Try again in a moment.")
        })?;
        let said: Value = serde_json::from_slice(&said).unwrap_or_default();
        let key = said["key"].as_str().filter(|key| !key.is_empty() && key.len() <= LONGEST_KEY);
        let refused =
            || Refusal::new(Code::Upstream, "OpenRouter did not accept the sign-in. Start again from Settings.");
        self.key_cookie(&who, Provider::OpenRouter, key.ok_or_else(refused)?)
    }
}
