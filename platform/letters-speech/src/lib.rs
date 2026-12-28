//! Turns speech into text on this computer, so that no recording leaves it.
//!
//! A [`Model`] is one of NVIDIA's streaming models as <https://github.com/SierraSoftworks/speech-models> shrinks
//! it. A [`Listener`] is one dictation: it is given sound as it comes, and gives back the words as soon as it is
//! sure of them.

mod listener;
mod mel;
mod model;
mod sound;

pub use listener::Listener;
pub use model::{FILES, Model};
pub use sound::{Levels, Resampler};

/// How many samples a second of sound has, in one channel.
pub const RATE: usize = 16_000;

/// Why a model does not open or run.
#[derive(Debug)]
pub struct Error(String);

impl Error {
    fn new(what: impl std::fmt::Display) -> Self {
        Self(what.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}
