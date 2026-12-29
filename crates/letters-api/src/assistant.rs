//! What a browser says of its writing assistant's keys.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The AI services a browser holds a key for, each with the last characters of its key, by which the person
/// can tell which one it is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantKeys {
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

/// A person's own key for an AI service.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantKey {
    pub key: String,
}
