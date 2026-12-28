//! What a lookup answers with.

use serde::{Deserialize, Serialize};

/// Whose pronunciation to give where a word is said differently in two places.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Accent {
    #[default]
    American,
    British,
}

impl Accent {
    /// The accent for English as written in `region`: British everywhere but the United States, Canada and
    /// the Philippines, and American where no region is named.
    pub fn of(region: Option<&str>) -> Self {
        match region {
            None | Some("US" | "CA" | "PH") => Self::American,
            Some(_) => Self::British,
        }
    }
}

/// A word and all it means.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The word as the dictionary writes it.
    pub word: String,
    /// What was looked up, when the entry is for the word it is a form of: "ran" in the entry for "run".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<String>,
    /// Its meanings, gathered by kind of word and subject, the most meanings first.
    pub groups: Vec<Group>,
    /// Other words this one is a form of, when it has an entry of its own: "see" for "saw".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub also: Vec<String>,
}

/// The meanings a word has as one kind of word, on one subject.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    /// "noun", "verb", "adj", "adv" or "name".
    pub kind: String,
    /// The subject, as in "(noun, feeling)". Empty where the dictionary names none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hint: String,
    /// How the word is said with these meanings, in the International Phonetic Alphabet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    pub meanings: Vec<Meaning>,
}

/// One meaning of a word.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meaning {
    pub definition: String,
    /// The word in use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub example: Option<String>,
    /// Words that mean the same, or nearly.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub synonyms: Vec<String>,
    /// Words that mean the opposite.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub antonyms: Vec<String>,
}

impl Entry {
    /// How the word is said, where the dictionary says: its first group's pronunciation.
    pub fn said(&self) -> Option<&str> {
        self.groups.iter().find_map(|group| group.said.as_deref())
    }
}

/// A word that what was typed may be meant to be.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Match {
    pub word: String,
    /// The first thing the dictionary says it means, to tell it from the words listed with it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub meaning: String,
}
