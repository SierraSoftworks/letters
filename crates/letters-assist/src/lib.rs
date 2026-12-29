//! What Letters asks a writing assistant, and the services that answer.
//!
//! - [`Asked`] is a question about a passage, and [`Answer`] what came back: words for the author to read,
//!   and wordings they may put on the page.
//! - [`Talk`] is what a chat about the whole document is asked, and [`Reply`] what came back: words, and
//!   [`Change`]s to it, which are for the window to show and for the author to take.
//! - [`Prompt`] asks for a passage of the document, and [`Piece`] is what was written, with its pictures.
//! - [`Heard`] is a dictated sentence, and [`Fix`] puts a misheard word of it right.
//! - [`Service`] is anything that answers, and [`Provider`] which one the author chose. `anthropic::Claude` is
//!   Claude, and `elsewhere::Elsewhere` every other one, both behind the `services` feature.
//! - [`Able`] is what a model can be asked for, since not every one can do all of it.
//! - [`Trouble`] is why there is no answer, in a sentence for the author.
//!
//! Nothing here opens a socket or holds a key for longer than a call: the shell lends both. A shell whose
//! services are in a module apart hands the words across as JSON, with the `wire` feature.

use std::fmt;

mod able;
#[cfg(feature = "services")]
pub mod anthropic;
#[cfg(feature = "services")]
mod brief;
#[cfg(feature = "services")]
mod desk;
#[cfg(feature = "services")]
mod drawing;
#[cfg(feature = "services")]
pub mod elsewhere;
mod mend;
mod names;
mod piece;
#[cfg(feature = "services")]
mod studio;
mod talk;
#[cfg(feature = "services")]
mod work;

#[cfg(feature = "services")]
pub use ::anthropic::transport;
pub use able::Able;
pub use mend::{Fix, Heard, Mender};
pub use names::{NAMES, Provider, called};
pub use piece::{Picture, Piece, Prompt};
pub use talk::{Change, Passage, Read, Reply, Talk, Turn};

/// The most of a passage that is asked about at once, in bytes: the wordings that come back are as long, and
/// several are asked for.
pub const LONGEST_PASSAGE: usize = 12 << 10;
/// The most of the section around a passage that goes with it, in bytes.
pub const LONGEST_SECTION: usize = 48 << 10;

/// A question about a passage, with all the service is told of the document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Asked {
    /// The passage, a paragraph in each entry.
    pub passage: Vec<String>,
    /// The section the passage stands in, so that a wording fits its neighbours.
    pub section: String,
    /// What was asked about the same passage before, oldest first.
    pub earlier: Vec<Said>,
    pub question: String,
}

/// A question that was answered.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Said {
    pub question: String,
    pub answer: Answer,
}

/// What the assistant answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Answer {
    pub text: String,
    /// Wordings to put in the passage's place, each with as many paragraphs as the passage has.
    pub options: Vec<Vec<String>>,
}

/// A model a service answers with.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Model {
    /// What the service calls it.
    pub id: String,
    /// What a person calls it: "Claude Sonnet 5.6".
    pub name: String,
    /// Whether it is of the class that Letters asks unless the author picks another.
    pub usual: bool,
    /// Whether it is of the class that answers soonest, which corrects what is dictated.
    pub quick: bool,
}

/// The model asked when the author picked none, of `models` with the newest first.
pub fn usual(models: &[Model]) -> Option<&Model> {
    models.iter().find(|model| model.usual)
}

/// The model that corrects what is dictated when the author picked none.
pub fn quick(models: &[Model]) -> Option<&Model> {
    models.iter().find(|model| model.quick).or_else(|| usual(models))
}

/// Something that answers questions about a passage, chats about the document and writes passages of it.
pub trait Service {
    /// The models the author may pick from, the newest first. Asking for them also proves the key.
    fn models(&self) -> impl Future<Output = Result<Vec<Model>, Trouble>>;

    /// What the model of this id can be asked for, which may take a short trial.
    fn able(&self, model: &str) -> impl Future<Output = Result<Able, Trouble>>;

    /// Answers `asked` with the model `chosen` names, or with the most recent of the usual class.
    fn ask(&self, chosen: Option<&str>, asked: &Asked) -> impl Future<Output = Result<Answer, Trouble>>;

    /// Answers what was said in a chat, with the same model as [`Service::ask`]. It takes several requests,
    /// and once `stopped` says so no more are made.
    fn talk(
        &self,
        chosen: Option<&str>,
        talk: &Talk,
        stopped: &dyn Fn() -> bool,
    ) -> impl Future<Output = Result<Reply, Trouble>>;

    /// Writes the passage `prompt` asks for, in the same way. What was made for it is kept nowhere else.
    fn write(
        &self,
        chosen: Option<&str>,
        prompt: &Prompt,
        stopped: &dyn Fn() -> bool,
    ) -> impl Future<Output = Result<Piece, Trouble>>;

    /// Finds the words of a dictated sentence that were misheard. Most sentences have none.
    fn mend(&self, by: Mender<'_>, heard: &Heard) -> impl Future<Output = Result<Vec<Fix>, Trouble>>;
}

/// Why there is no answer. Its text is a sentence for the author.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub enum Trouble {
    /// The key is wrong, or was taken back.
    Key,
    /// The key's account has no credit left, or reached its limit.
    Credit,
    /// The key may use no model that can answer, or not the one that was picked.
    Model,
    /// Too much is being asked of the service right now.
    Busy,
    Unreachable,
    /// The service is to run on this computer or near it, and nothing answers there.
    Asleep,
    Slow,
    /// The service will not answer this.
    Declined,
    /// The passage is longer than can be asked about.
    TooLong,
    /// The author stopped it.
    Stopped,
    /// The service answered in a way that cannot be used. What it said goes to whoever debugs.
    Failed,
}

impl Trouble {
    /// Why `service` was not connected, in a sentence for the person who just tried to.
    pub fn refusal(self, service: Provider) -> String {
        let said = match (self, service) {
            (Self::Key, Provider::Anthropic) => "Anthropic did not accept this key. Check that you copied all of it.",
            (Self::Key, Provider::OpenAi) => "OpenAI did not accept this key. Check that you copied all of it.",
            (Self::Key, Provider::OpenRouter) => "OpenRouter did not accept the sign-in. Try again.",
            (Self::Key, Provider::LmStudio) => "LM Studio asks for a key. Choose Other to type one.",
            (Self::Key, Provider::Other) => "This service did not accept the key, or needs one.",
            (Self::Model, Provider::LmStudio) => "LM Studio has no model yet. Download one there, and connect again.",
            (Self::Model, Provider::Other) => "This service has no model that Letters can use.",
            (Self::Model, _) => "This key cannot use any model that Letters works with.",
            (Self::Asleep, Provider::LmStudio) => {
                "LM Studio does not answer. Start its local server, and connect again."
            }
            (Self::Asleep, _) => "Nothing answers at this address. Check it, and that the service is running.",
            (Self::Failed, Provider::Other) => {
                "What answers at this address does not work as Anthropic's or OpenAI's API."
            }
            (other, _) => return other.to_string(),
        };
        said.into()
    }
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Key => "Your AI service did not accept the key. Connect it again in Settings.",
            Self::Credit => "Your account with the AI service has no credit left, or has reached its spending limit.",
            Self::Model => "Your AI service cannot use this model. Choose another one in Settings.",
            Self::Busy => "The assistant is busy. Try again in a minute.",
            Self::Unreachable => "The assistant could not be reached. Check the internet connection.",
            Self::Asleep => "Nothing answers at the address of your AI service. Check that it is running.",
            Self::Slow => "The assistant took too long to answer. Try again.",
            Self::Declined => "The assistant declined to answer this question.",
            Self::TooLong => "This passage is too long to ask about at once. Select a shorter one.",
            Self::Stopped => "Stopped.",
            Self::Failed => "The assistant could not answer. Try again.",
        })
    }
}

impl std::error::Error for Trouble {}
