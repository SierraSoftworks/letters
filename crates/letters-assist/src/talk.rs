//! What a chat about the document is asked, and what comes back.

use std::ops::Range;

/// What the author said in a chat, with all the service may read of the document. The service reads the
/// passages it needs of it as it goes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Talk {
    /// The document, one after the other as it reads.
    pub passages: Vec<Passage>,
    /// The passages the caret or the selection is in.
    pub at: Option<Range<usize>>,
    /// What was said before in this chat, oldest first.
    pub earlier: Vec<Turn>,
    pub said: String,
    /// Whether changes go straight onto the page. Otherwise they wait for the author.
    pub auto: bool,
}

/// A block at the top of the document: a paragraph, a table, an item of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Passage {
    /// How it reads, in Markdown.
    pub text: String,
    /// The level of a heading.
    pub heading: Option<u8>,
    /// Whether it is something that Markdown cannot hold, such as a picture. It is read and not changed.
    pub fixed: bool,
}

/// Something the author said, and what was replied.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Turn {
    pub said: String,
    pub reply: String,
    /// The changes that came with the reply, each in a line that says what became of it.
    pub changes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Reply {
    pub text: String,
    /// How much of the document was read for it.
    pub read: Read,
    /// The changes, down the document. No two touch the same passage.
    pub changes: Vec<Change>,
}

impl Reply {
    pub fn is_empty(&self) -> bool {
        self.text.is_empty() && self.changes.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub enum Read {
    #[default]
    Nothing,
    Part,
    Whole,
}

/// A change to the document.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "wire", derive(serde::Serialize, serde::Deserialize))]
pub struct Change {
    /// The passages it changes. An empty range is a place between two, where something is put in.
    pub passages: Range<usize>,
    /// What they are to read instead, in Markdown. Empty where they are taken out.
    pub with: String,
    /// What it does, in a few words.
    pub label: String,
    /// Why, where that is not plain. May be empty.
    pub why: String,
}
