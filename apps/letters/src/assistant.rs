//! The writing assistant's line to Anthropic, asked with the author's own key.
//!
//! The key is kept where the system keeps passwords, as a sign-in to a server is, and is read only once the
//! person has switched the assistant on. Questions and answers are written nowhere. Every call waits on the
//! network, so none is for the UI thread.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use letters_assist::anthropic::transport::{AttemptOptions, Body, HttpClient, TransportError, http, sleep_fn};
use letters_assist::anthropic::{ADDRESS, Claude};
use letters_assist::{Answer, Asked, Model, Piece, Prompt, Reply, Service, Talk, Trouble};
use letters_layout::Uncovered;
use letters_render::Font;
use letters_ui::Assistant;
use serde_json::json;
use ureq::{Agent, Error, Timeout};

use crate::fallback::system_fonts;
use crate::keychain::{Keychain, Unkept};
use crate::remembered::Remembered;
use crate::remote::Roots;
use crate::server;

/// How long a call may take that says nothing of it itself.
const PATIENCE: Duration = Duration::from_secs(120);
/// The most an answer may hold, in bytes.
const ANSWER: u64 = 4 << 20;
/// How much of the key the window is told, so that the author can tell which one it is.
const SHOWN: usize = 4;

/// The assistant with a key that was connected.
pub struct Connected {
    claude: Claude,
    ends: String,
}

impl Connected {
    /// The assistant at Anthropic, with `key`. Nothing is asked yet.
    pub fn new(key: &str) -> Result<Self, Trouble> {
        Self::at(ADDRESS, key, Roots::System)
    }

    /// The same at another `address`, for tests.
    pub fn at(address: &str, key: &str, roots: Roots) -> Result<Self, Trouble> {
        // A question waits on a thread of its own, so what is waited for may hold it.
        let claude = Claude::new(key, address, Wire(roots), sleep_fn(async |time| thread::sleep(time)))?.lent(faces);
        let ends = key.char_indices().rev().nth(SHOWN - 1).map_or("", |(at, _)| &key[at..]).to_owned();
        Ok(Self { claude, ends })
    }

    /// The models the key may use, which also proves the key.
    pub fn models(&self) -> Result<Vec<Model>, Trouble> {
        pollster::block_on(self.claude.models())
    }

    /// Answers `asked` with the model of this id, or with the most recent of the usual class.
    pub fn ask(&self, model: Option<&str>, asked: &Asked) -> Result<Answer, Trouble> {
        pollster::block_on(self.claude.ask(model, asked))
    }

    /// Answers what was said in a chat, with the same model. It takes several requests, and none is made after
    /// `stop` is set.
    pub fn talk(&self, model: Option<&str>, talk: &Talk, stop: &AtomicBool) -> Result<Reply, Trouble> {
        pollster::block_on(self.claude.talk(model, talk, &|| stop.load(Ordering::Relaxed)))
    }

    /// Writes the passage `prompt` asks for, in the same way.
    pub fn write(&self, model: Option<&str>, prompt: &Prompt, stop: &AtomicBool) -> Result<Piece, Trouble> {
        pollster::block_on(self.claude.write(model, prompt, &|| stop.load(Ordering::Relaxed)))
    }

    /// What a window is told of it, with the `models` that are known.
    pub fn shown(&self, models: &[Model]) -> Assistant {
        Assistant { key: Some(self.ends.clone()), models: models.to_vec() }
    }
}

/// The system's faces for the characters of a drawing that no bundled font has.
fn faces(lacking: &str) -> Vec<Font> {
    let lacking: Vec<_> = lacking.chars().map(|ch| Uncovered { ch, emoji: false, lang: None }).collect();
    system_fonts(&lacking).faces
}

/// The key the keychain has, if it was given one.
pub fn kept(keychain: &Keychain) -> Result<Option<String>, Unkept> {
    keychain.kept(ADDRESS)
}

/// Keeps `key` in place of any before it.
pub fn keep(keychain: &Keychain, key: &str) -> Result<(), Unkept> {
    keychain.keep(ADDRESS, key)
}

pub fn forget(keychain: &Keychain) -> Result<(), Unkept> {
    keychain.forget(ADDRESS)
}

/// Why a key was not connected, for the person who just typed it.
pub fn refusal(trouble: Trouble) -> String {
    match trouble {
        Trouble::Key => "Anthropic did not accept this key. Check that you copied all of it.".into(),
        Trouble::Model => "This key cannot use any model that Letters works with.".into(),
        other => other.to_string(),
    }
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
        self.0.of_document(document)?.as_bool()
    }

    /// Keeps the author's word. One that is lost is asked for again.
    pub fn say(&self, document: &str, allowed: bool) {
        if let Err(error) = self.0.remember(document, json!(allowed)) {
            eprintln!("letters: could not remember whether the assistant may be used in a document: {error}");
        }
    }
}

/// Carries the requests over TLS, to the address they are for and nowhere else.
struct Wire(Roots);

impl HttpClient for Wire {
    async fn send(
        &self,
        request: http::Request<Body>,
        options: AttemptOptions,
    ) -> Result<http::Response<Body>, TransportError> {
        let agent = Agent::new_with_config(server::config(&self.0, options.timeout.unwrap_or(PATIENCE)));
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
