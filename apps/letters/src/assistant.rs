//! The writing assistant's line to the AI service that the author chose.
//!
//! A key is kept where the system keeps passwords, as a sign-in to a server is, and is read only once the
//! person has switched the assistant on. What a model was found able to do is kept in a file, so that it is
//! tried once. Questions and answers are written nowhere. Every call waits on the network, so none is for the
//! UI thread.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use std::{io, thread};

use letters_assist::anthropic::Claude;
use letters_assist::elsewhere::Elsewhere;
use letters_assist::transport::{AttemptOptions, Body, HttpClient, TransportError, http, sleep_fn};
use letters_assist::{Able, Answer, Asked, Model, Piece, Prompt, Provider, Reply, Service, Talk, Trouble};
use letters_layout::Uncovered;
use letters_render::Font;
use letters_ui::Assistant;
use serde_json::{Value, json};
use ureq::{Agent, Error, Timeout};

pub use self::place::Place;
use crate::fallback::system_fonts;
use crate::keychain::{Keychain, Unkept};
use crate::remembered::Remembered;
use crate::remote::Roots;
use crate::server;
use crate::signin::{SignIn, Unsigned};

mod place;

/// How long a call may take that says nothing of it itself.
const PATIENCE: Duration = Duration::from_secs(120);
/// The most an answer may hold, in bytes. One may be a picture.
const ANSWER: u64 = 16 << 20;
/// How much of the key the window is told, so that the author can tell which one it is.
const SHOWN: usize = 4;
/// Where OpenRouter asks a person whether an app may have a key of theirs, and how long they have for it.
const ROUTER: &str = "https://openrouter.ai/auth";
const SIGN_IN_WITHIN: Duration = Duration::from_secs(600);

enum Line {
    Claude(Claude),
    Elsewhere(Box<Elsewhere>),
}

/// Asks the service of either kind, and waits for what it says.
macro_rules! wait {
    ($connected:expr, $service:ident => $asks:expr) => {
        match &$connected.line {
            Line::Claude($service) => pollster::block_on($asks),
            Line::Elsewhere($service) => pollster::block_on($asks),
        }
    };
}

/// A service that was connected.
pub struct Connected {
    place: Place,
    line: Line,
    ends: Option<String>,
}

impl Connected {
    /// The service at `place`, with `key`, which may be empty where it needs none. Nothing is asked yet.
    /// `tried` is what is remembered of the model there.
    pub fn new(place: Place, key: &str, roots: Roots, tried: Option<&Tried>) -> Result<Self, Trouble> {
        let Place { provider, address } = &place;
        let wire = Wire { roots, near: provider.near() };
        // A question waits on a thread of its own, so what is waited for may hold it.
        let sleep = sleep_fn(async |time| thread::sleep(time));
        let line = match provider {
            Provider::Anthropic => Line::Claude(Claude::new(key, address, wire, sleep)?.lent(faces)),
            _ => {
                let line = Elsewhere::new(*provider, address, key, wire, sleep).lent(faces);
                Line::Elsewhere(Box::new(match tried {
                    Some(Tried { model, able }) => line.found(model.as_deref().unwrap_or_default(), *able),
                    None => line,
                }))
            }
        };
        let ends = key.char_indices().rev().nth(SHOWN - 1).map(|(at, _)| key[at..].to_owned());
        Ok(Self { place, line, ends })
    }

    pub fn place(&self) -> &Place {
        &self.place
    }

    /// The models the author may use there, which also proves the key.
    pub fn models(&self) -> Result<Vec<Model>, Trouble> {
        wait!(self, service => service.models())
    }

    /// Finds out what the `chosen` model can do, or the one that is asked where none was chosen. `models` are
    /// those that are known, and those that came to be known are given back.
    pub fn able(&self, chosen: Option<&str>, mut models: Vec<Model>) -> (Vec<Model>, Result<Able, Trouble>) {
        if models.is_empty() {
            match self.models() {
                Ok(listed) => models = listed,
                Err(trouble) => return (models, Err(trouble)),
            }
        }
        let model = chosen.or_else(|| Some(letters_assist::usual(&models)?.id.as_str()));
        let able = model.ok_or(Trouble::Model).and_then(|model| wait!(self, service => service.able(model)));
        (models, able)
    }

    /// Answers `asked` with the model of this id, or with the most recent of the usual class.
    pub fn ask(&self, model: Option<&str>, asked: &Asked) -> Result<Answer, Trouble> {
        wait!(self, service => service.ask(model, asked))
    }

    /// Answers what was said in a chat, with the same model. It takes several requests, and none is made after
    /// `stop` is set.
    pub fn talk(&self, model: Option<&str>, talk: &Talk, stop: &AtomicBool) -> Result<Reply, Trouble> {
        wait!(self, service => service.talk(model, talk, &|| stop.load(Ordering::Relaxed)))
    }

    /// Writes the passage `prompt` asks for, in the same way.
    pub fn write(&self, model: Option<&str>, prompt: &Prompt, stop: &AtomicBool) -> Result<Piece, Trouble> {
        wait!(self, service => service.write(model, prompt, &|| stop.load(Ordering::Relaxed)))
    }

    /// What a window is told of it, with what is known of its models.
    pub fn shown(&self, models: &[Model], able: Option<Result<Able, Trouble>>) -> Assistant {
        Assistant { connected: true, key: self.ends.clone(), models: models.to_vec(), able }
    }
}

/// The system's faces for the characters of a drawing that no bundled font has.
fn faces(lacking: &str) -> Vec<Font> {
    let lacking: Vec<_> = lacking.chars().map(|ch| Uncovered { ch, emoji: false, lang: None }).collect();
    system_fonts(&lacking).faces
}

/// What the model that was chosen at a service is able to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tried {
    /// `None` for the most recent of the usual class.
    pub model: Option<String>,
    pub able: Able,
}

/// The last [`Tried`] of each service, by its address: `.letters/models.json` in the author's home folder.
/// One that needs no key is connected for as long as it is here.
#[derive(Clone, Debug)]
pub struct Trials(Remembered);

impl Trials {
    pub fn of(home: &Path) -> Self {
        Self(Remembered::of(home, "models.json", "tried").by("address"))
    }

    pub fn last(&self, place: &Place) -> Option<Tried> {
        let said = self.0.value(&place.address)?;
        let can = |what: &str| said[what].as_bool().unwrap_or(false);
        Some(Tried {
            model: said["model"].as_str().map(str::to_owned),
            able: Able {
                tools: can("tools"),
                edits: can("edits"),
                draws: can("draws"),
                charts: can("charts"),
                paints: can("paints"),
                room: said["room"].as_u64().and_then(|room| u32::try_from(room).ok()),
            },
        })
    }

    /// Remembers one. A model whose trial is lost is tried again.
    pub fn keep(&self, place: &Place, Tried { model, able }: &Tried) {
        let Able { tools, edits, draws, charts, paints, room } = able;
        let said = json!({
            "model": model, "tools": tools, "edits": edits, "draws": draws, "charts": charts, "paints": paints,
            "room": room,
        });
        self.noted(self.0.remember(&place.address, said));
    }

    pub fn forget(&self, place: &Place) {
        self.noted(self.0.forget(&place.address));
    }

    fn noted(&self, kept: io::Result<()>) {
        if let Err(error) = kept {
            eprintln!("letters: what an AI model can do could not be remembered: {error}");
        }
    }
}

/// The service at `place` as it was connected before, if it was, and what is remembered of its model.
pub fn kept(place: Place, keychain: Result<Keychain, Unkept>, trials: &Trials) -> Option<(Connected, Option<Tried>)> {
    let tried = trials.last(&place);
    let key = keychain.and_then(|keychain| keychain.kept(&place.address)).unwrap_or_else(|unkept| {
        eprintln!("letters: the writing assistant's key could not be read: {unkept}");
        None
    });
    if key.is_none() && !(place.provider.near() && tried.is_some()) {
        return None;
    }
    let connected = Connected::new(place, &key.unwrap_or_default(), Roots::System, tried.as_ref()).ok()?;
    Some((connected, tried))
}

/// Keeps the `key` of the service at `place` in place of any before it. An empty one is none.
fn keep(place: &Place, key: &str, keychain: Result<Keychain, Unkept>) -> Result<(), Unkept> {
    if key.is_empty() {
        return forget(place, keychain);
    }
    keychain?.keep(&place.address, key)
}

pub fn forget(place: &Place, keychain: Result<Keychain, Unkept>) -> Result<(), Unkept> {
    match keychain {
        // With no keychain, none was kept.
        Err(Unkept::NoKeychain) => Ok(()),
        keychain => keychain?.forget(&place.address),
    }
}

/// A service that was just connected, the models it has, and why its key was not kept if it was not.
pub struct Joined {
    pub connected: Connected,
    pub models: Vec<Model>,
    pub unkept: Option<Unkept>,
}

/// Connects the service at `place` with `key`, and keeps the key if it works. Where the author signs in instead,
/// `browse` opens the page for it. Ends once `given_up` is set, and else says in a sentence why it did not work.
pub fn connect(
    place: Place,
    key: &str,
    roots: Roots,
    keychain: Result<Keychain, Unkept>,
    browse: &dyn Fn(&str) -> io::Result<()>,
    given_up: &AtomicBool,
) -> Result<Joined, String> {
    let provider = place.provider;
    let key = match provider {
        Provider::OpenRouter => sign_in(&place, &roots, browse, given_up)?,
        _ => key.to_owned(),
    };
    let why = |trouble| refusal(provider, trouble);
    let connected = Connected::new(place, &key, roots, None).map_err(why)?;
    let models = connected.models().map_err(why)?;
    if given_up.load(Ordering::Relaxed) {
        return Err(sentence(Unsigned::GivenUp));
    }
    let unkept = keep(&connected.place, &key, keychain).err();
    Ok(Joined { connected, models, unkept })
}

/// Has the author let Letters have a key of theirs at OpenRouter, in the browser that `browse` opens. Waits for
/// them until `given_up` is set.
fn sign_in(
    place: &Place,
    roots: &Roots,
    browse: &dyn Fn(&str) -> io::Result<()>,
    given_up: &AtomicBool,
) -> Result<String, String> {
    let sign_in = SignIn::begin().map_err(sentence)?;
    let page = sign_in.key_page(ROUTER).map_err(sentence)?;
    browse(&page).map_err(|_| "Your browser could not be opened.")?;
    let (code, verifier) = sign_in.brought(SIGN_IN_WITHIN, given_up).map_err(sentence)?;
    let trade = json!({ "code": code, "code_verifier": verifier, "code_challenge_method": "S256" });
    let agent = Agent::new_with_config(server::config(roots, PATIENCE).build());
    let asks = agent.post(format!("{}/v1/auth/keys", place.address)).content_type("application/json");
    let answered = asks.send(trade.to_string().as_bytes()).map_err(|error| {
        eprintln!("letters: OpenRouter could not be asked for a key: {error}");
        Trouble::Unreachable.to_string()
    })?;
    let said = answered.into_body().into_with_config().limit(ANSWER).read_to_vec().unwrap_or_default();
    let said: Value = serde_json::from_slice(&said).unwrap_or_default();
    let key = said["key"].as_str().filter(|key| !key.is_empty());
    key.map(str::to_owned).ok_or_else(|| "OpenRouter did not accept the sign-in. Try again.".into())
}

fn sentence(unsigned: Unsigned) -> String {
    let said = unsigned.to_string();
    let mut letters = said.chars();
    letters.next().map(|first| format!("{}{}.", first.to_uppercase(), letters.as_str())).unwrap_or_default()
}

/// Why a service was not connected, for the person who just tried to.
fn refusal(provider: Provider, trouble: Trouble) -> String {
    let said = match (trouble, provider) {
        (Trouble::Key, Provider::Anthropic) => "Anthropic did not accept this key. Check that you copied all of it.",
        (Trouble::Key, Provider::OpenAi) => "OpenAI did not accept this key. Check that you copied all of it.",
        (Trouble::Key, Provider::OpenRouter) => "OpenRouter did not accept the sign-in. Try again.",
        (Trouble::Key, Provider::LmStudio) => "LM Studio asks for a key. Choose Other to type one.",
        (Trouble::Key, Provider::Other) => "This service did not accept the key, or needs one.",
        (Trouble::Model, Provider::LmStudio) => "LM Studio has no model yet. Download one there, and connect again.",
        (Trouble::Model, Provider::Other) => "This service has no model that Letters can use.",
        (Trouble::Model, _) => "This key cannot use any model that Letters works with.",
        (Trouble::Asleep, Provider::LmStudio) => {
            "LM Studio does not answer. Start its local server, and connect again."
        }
        (Trouble::Asleep, _) => "Nothing answers at this address. Check it, and that the service is running.",
        (Trouble::Failed, Provider::Other) => {
            "What answers at this address does not work as Anthropic's or OpenAI's API."
        }
        (other, _) => return other.to_string(),
    };
    said.into()
}

/// Whether the assistant may be asked about each document that has a password, as its author said on this
/// device: `.letters/assistant.json` in their home folder.
#[derive(Clone, Debug)]
pub struct Allowed(Remembered);

impl Allowed {
    pub fn of(home: &Path) -> Self {
        Self(Remembered::of(home, "assistant.json", "allowed"))
    }

    /// `None` where the author has not said.
    pub fn said(&self, document: &str) -> Option<bool> {
        self.0.value(document)?.as_bool()
    }

    /// Keeps the author's word. One that is lost is asked for again.
    pub fn say(&self, document: &str, allowed: bool) {
        if let Err(error) = self.0.remember(document, json!(allowed)) {
            eprintln!("letters: could not remember whether the assistant may be used in a document: {error}");
        }
    }
}

/// Carries the requests to the address they are for and nowhere else.
struct Wire {
    roots: Roots,
    /// Whether that is on this computer or one the author named, which a proxy has no part in, and which may
    /// be spoken to in the clear: see [`Place::typed`].
    near: bool,
}

impl HttpClient for Wire {
    async fn send(
        &self,
        request: http::Request<Body>,
        options: AttemptOptions,
    ) -> Result<http::Response<Body>, TransportError> {
        let config = server::config(&self.roots, options.timeout.unwrap_or(PATIENCE));
        let config = if self.near { config.https_only(false).proxy(None) } else { config };
        let agent = Agent::new_with_config(config.build());
        let (parts, body) = request.into_parts();
        let body = body.try_into_bytes().map_err(|_| TransportError::other("a request that is streamed"))?;
        let answered = match body.is_empty() {
            true => agent.run(http::Request::from_parts(parts, ())),
            false => agent.run(http::Request::from_parts(parts, &body[..])),
        };
        let (parts, mut body) = answered.map_err(failed)?.into_parts();
        let body = body.with_config().limit(ANSWER).read_to_vec().map_err(failed)?;
        Ok(http::Response::from_parts(parts, body.into()))
    }
}

fn failed(error: Error) -> TransportError {
    match error {
        Error::Timeout(Timeout::Resolve | Timeout::Connect) => TransportError::connect_timeout(error),
        Error::Timeout(_) => TransportError::timeout(error),
        Error::HostNotFound | Error::ConnectionFailed | Error::ConnectProxyFailed(_) => TransportError::connect(error),
        Error::Io(_) => TransportError::io(error),
        other => TransportError::other(other),
    }
}
