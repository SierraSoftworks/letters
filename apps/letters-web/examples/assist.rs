//! The AI services of the writing assistant as a module of their own, which the page fetches once the person
//! has switched the assistant on and connected a service.
//!
//! What is asked and answered crosses as the JSON of its type in `letters_assist`, and an answer as that of a
//! `Result`. The requests go to the page's own server, which passes them on with the person's key: no script
//! here ever holds it.
#![cfg(target_arch = "wasm32")]

use std::cell::RefCell;
use std::future::{Future, poll_fn};
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use js_sys::{Array, Uint8Array};
use letters_assist::anthropic::Claude;
use letters_assist::elsewhere::Elsewhere;
use letters_assist::transport::{
    AsyncSleep, AttemptOptions, Body, FetchClient, HttpClient, JsSleep, TransportError, http,
};
use letters_assist::{Able, Model, Provider, Service, Trouble};
use letters_render::Font;
use serde::Serialize;
use wasm_bindgen::prelude::*;
use web_sys::AbortSignal;

enum Line {
    Claude(Claude),
    Elsewhere(Box<Elsewhere>),
}

/// Asks the service of either kind.
macro_rules! asked {
    ($line:ident, $service:ident => $asks:expr) => {
        match $line.as_ref() {
            Line::Claude($service) => $asks.await,
            Line::Elsewhere($service) => $asks.await,
        }
    };
}

thread_local! {
    /// The service that is asked, and which models it said it has.
    static LINE: RefCell<Option<Rc<Line>>> = const { RefCell::new(None) };
    static MODELS: RefCell<Vec<Model>> = const { RefCell::new(Vec::new()) };
    /// The faces that back up the fonts, as far as the page has fetched them.
    static BACKUPS: RefCell<Vec<Font>> = const { RefCell::new(Vec::new()) };
}

/// Hands over the fonts, in the order their crate names its files. Called once, before anything else.
#[wasm_bindgen]
pub fn fonts(fonts: &Array) {
    letters_fonts::provide(fonts.iter().map(|file| Uint8Array::new(&file).to_vec()).collect());
}

/// Takes a face that backs up the fonts, which the page fetched because the document needed it, for the
/// text of a drawing. A word list comes the same way, and no drawing has a use for one.
#[wasm_bindgen]
pub fn backup(name: &str, file: Vec<u8>) {
    if matches!(name.rsplit('.').next(), Some("ttf" | "otf")) {
        BACKUPS.with_borrow_mut(|backups| backups.push(Font::new(file.into(), 0)));
    }
}

/// Has everything from now on asked of `service`, by its id, where the server passes it on: `address`.
/// `tried` is what is remembered of the model there, as a pair of its id and its [`Able`].
#[wasm_bindgen]
pub fn connect(service: &str, address: &str, tried: Option<String>) -> Result<(), JsError> {
    let service = Provider::of(service).ok_or_else(|| JsError::new("there is no such service"))?;
    let lent = |_: &str| BACKUPS.with_borrow(Clone::clone);
    let line = match service {
        Provider::Anthropic => Line::Claude(Claude::new("", address, Wire, JsSleep::new())?.lent(lent)),
        _ => {
            let line = Elsewhere::new(service, address, "", Wire, JsSleep::new()).lent(lent);
            let tried: Option<(String, Able)> = tried.map(|tried| serde_json::from_str(&tried)).transpose()?;
            Line::Elsewhere(Box::new(match tried {
                Some((model, able)) => line.found(&model, able),
                None => line,
            }))
        }
    };
    LINE.set(Some(Rc::new(line)));
    MODELS.take();
    Ok(())
}

fn line() -> Result<Rc<Line>, JsError> {
    LINE.with_borrow(Clone::clone).ok_or_else(|| JsError::new("no service is connected"))
}

fn told<T: Serialize>(answer: &T) -> Result<String, JsError> {
    Ok(serde_json::to_string(answer)?)
}

async fn listed(line: &Rc<Line>) -> Result<Vec<Model>, Trouble> {
    let models = asked!(line, service => service.models())?;
    // Another service may have been connected in the meantime.
    if LINE.with_borrow(|now| now.as_ref().is_some_and(|now| Rc::ptr_eq(now, line))) {
        MODELS.set(models.clone());
    }
    Ok(models)
}

/// The models the person may use, which also proves their key.
#[wasm_bindgen]
pub async fn models() -> Result<String, JsError> {
    told(&listed(&line()?).await)
}

/// Finds out what the `chosen` model can do, or the one that is asked where none was chosen. Gives the models
/// too, which are listed first if they were not before.
#[wasm_bindgen]
pub async fn able(chosen: Option<String>) -> Result<String, JsError> {
    let line = line()?;
    let mut models = MODELS.with_borrow(Clone::clone);
    if models.is_empty() {
        match listed(&line).await {
            Ok(listed) => models = listed,
            Err(trouble) => return told(&(models, Err::<Able, _>(trouble))),
        }
    }
    let model = chosen.or_else(|| Some(letters_assist::usual(&models)?.id.clone()));
    let able = match model {
        Some(model) => asked!(line, service => service.able(&model)),
        None => Err(Trouble::Model),
    };
    told(&(models, able))
}

/// Answers a question about a passage.
#[wasm_bindgen]
pub async fn ask(chosen: Option<String>, about: String) -> Result<String, JsError> {
    let (line, about) = (line()?, serde_json::from_str(&about)?);
    told(&asked!(line, service => service.ask(chosen.as_deref(), &about)))
}

/// Answers what was said in a chat. Nothing more is asked of the service once `stop` is aborted.
#[wasm_bindgen]
pub async fn talk(chosen: Option<String>, talk: String, stop: AbortSignal) -> Result<String, JsError> {
    let (line, talk) = (line()?, serde_json::from_str(&talk)?);
    told(&asked!(line, service => service.talk(chosen.as_deref(), &talk, &|| stop.aborted())))
}

/// Writes a passage. Its pictures come after it, each as its bytes.
#[wasm_bindgen]
pub async fn write(chosen: Option<String>, prompt: String, stop: AbortSignal) -> Result<Array, JsError> {
    let (line, prompt) = (line()?, serde_json::from_str(&prompt)?);
    let piece = asked!(line, service => service.write(chosen.as_deref(), &prompt, &|| stop.aborted()));
    let answer = Array::of1(&told(&piece)?.into());
    for picture in piece.iter().flat_map(|piece| &piece.pictures) {
        answer.push(&Uint8Array::from(&picture.bytes[..]));
    }
    Ok(answer)
}

/// The browser's `fetch`, given up once a request has taken as long as it may.
struct Wire;

impl HttpClient for Wire {
    async fn send(
        &self,
        request: http::Request<Body>,
        options: AttemptOptions,
    ) -> Result<http::Response<Body>, TransportError> {
        let patience = options.timeout;
        let fetch = FetchClient::new();
        let mut answer = pin!(fetch.send(request, options));
        let sleep = JsSleep::new();
        let mut late = pin!(async {
            match patience {
                Some(patience) => sleep.sleep(patience).await,
                None => std::future::pending().await,
            }
        });
        poll_fn(|context| match answer.as_mut().poll(context) {
            Poll::Pending => {
                let late = late.as_mut().poll(context);
                late.map(|()| Err(TransportError::timeout("the server did not answer in time")))
            }
            answer => answer,
        })
        .await
    }
}
