//! Pictures that a service paints.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

/// The largest painting that goes into a document, in bytes.
const LARGEST: usize = 6 << 20;

pub const PATH: &str = "/v1/images/generations";

/// The type of a picture, as an address or a header names it. A document holds pictures of these two.
pub fn kind(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(b"\x89PNG") { "image/png" } else { "image/jpeg" }
}

/// Asks for one picture, as a file that a document can hold without growing by much.
pub fn asks(model: &str, what: &str) -> Value {
    json!({ "model": model, "prompt": what, "output_format": "jpeg" })
}

/// The picture that came back.
pub fn read(said: &Value) -> Option<Vec<u8>> {
    let bytes = STANDARD.decode(said["data"][0]["b64_json"].as_str()?).ok()?;
    let known = bytes.starts_with(b"\x89PNG") || bytes.starts_with(b"\xff\xd8\xff");
    (known && bytes.len() <= LARGEST).then_some(bytes)
}

/// The model to paint with, of those a service lists: the most recent of OpenAI's, which both services have.
pub fn painter(listed: &Value) -> Option<String> {
    let id = |model: &Value| Some((model["created"].as_i64().unwrap_or(0), model["id"].as_str()?.to_owned()));
    let paints = |id: &str| id.rsplit('/').next().is_some_and(|id| id.starts_with("gpt-") && id.contains("image"));
    let models = listed["data"].as_array()?.iter().filter_map(id).filter(|(_, id)| paints(id));
    models.max().map(|(_, id)| id)
}
