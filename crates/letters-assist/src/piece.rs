//! What a passage that the assistant writes is asked for with, and what comes back.

use std::fmt;

use crate::Passage;

/// A passage the author asks for, to go into the document as the assistant's.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Prompt {
    /// The document, one after the other as it reads, without what the answer takes the place of.
    pub passages: Vec<Passage>,
    /// How many of them come before it.
    pub after: usize,
    /// What the author asks for.
    pub said: String,
}

/// A passage the assistant wrote.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Piece {
    /// The passage, in Markdown. A picture in it names one of `pictures`.
    pub text: String,
    pub pictures: Vec<Picture>,
    /// The model that wrote it, as a person calls it.
    pub model: String,
}

/// A picture that comes with a passage, as a file.
#[derive(Clone, PartialEq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Picture {
    pub name: String,
    /// Megabytes, which go beside the rest and not as text in it.
    #[cfg_attr(feature = "wire", serde(skip))]
    pub bytes: Vec<u8>,
    /// How many of its pixels are shown as one.
    pub scale: f32,
}

impl fmt::Debug for Picture {
    // A picture is megabytes, so say which it is and not what is in it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture({}, {} bytes)", self.name, self.bytes.len())
    }
}
