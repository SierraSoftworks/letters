//! What a word means, how it is said and what could stand in for it.
//!
//! - [`Lexicon`] holds the words of one language. [`english`] is the one compiled into the build.
//! - [`Lexicon::entry`] answers for a word or a short phrase, also from one of its forms ("ran" for "run").
//! - [`Lexicon::matches`] lists the words a person may mean by what they typed, when it is the start of a
//!   word, misspelt, or written as it sounds.
//!
//! The words come from Open English WordNet and the CMU Pronouncing Dictionary (see `data/SOURCES.txt`).
//! Nothing here starts a thread or reads a file: a lookup unpacks a few small blocks of the bundled words.

mod data;
mod entry;
mod forms;
mod near;

pub use data::{Lexicon, LexiconError, english};
pub use entry::{Accent, Entry, Group, Match, Meaning};

/// The line that credits where the words come from, which their licence asks to be shown with them.
pub const CREDIT: &str = "Open English WordNet";

/// A word as lookups compare it: lower case, without accents, with a plain apostrophe.
pub(crate) fn fold(word: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    let plain = word.trim().nfd().filter(|c| !is_combining_mark(*c)).map(|c| if c == '\u{2019}' { '\'' } else { c });
    plain.flat_map(char::to_lowercase).collect()
}
