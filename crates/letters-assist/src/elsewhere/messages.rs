//! The format of Anthropic's Messages API as other services speak it, which is a part of it. What one of them
//! leaves out of an answer is taken as not there.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::pictures;
use crate::Trouble;
use crate::brief::{By, Thread};
use crate::desk::Tool;
use crate::work::{Call, Came, Refused, Step, Told};

pub const PATH: &str = "/v1/messages";
pub const VERSION: &str = "2023-06-01";
/// The field that holds what was said.
pub const SAID: &str = "messages";
/// The field that holds how many tokens an answer may take.
pub const MOST: &str = "max_tokens";

pub fn asks(model: &str, role: &str, thread: Thread, tools: impl Iterator<Item = Tool>) -> Value {
    let said = thread.into_iter().map(|(by, text)| match by {
        By::Author => json!({ "role": "user", "content": text }),
        By::Assistant => json!({ "role": "assistant", "content": text }),
    });
    let tools = tools.map(|(name, does, form)| json!({ "name": name, "description": does, "input_schema": form }));
    let (said, tools): (Vec<_>, Vec<_>) = (said.collect(), tools.collect());
    let mut asks = json!({ "model": model, "system": role, "messages": said });
    if !tools.is_empty() {
        asks["tools"] = tools.into();
    }
    asks
}

/// Has the service hold the answer to `form`.
pub fn held(asks: &mut Value, form: Value) {
    asks["output_config"]["format"] = json!({ "type": "json_schema", "schema": form });
}

/// What the model did, and what of it is sent back with the next request.
pub fn read(said: &Value) -> Result<(Step, Vec<Value>), Refused> {
    let blocks = said["content"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of = |kind: &'static str| blocks.iter().filter(move |block| block["type"] == kind);
    let text = |block: &Value, field: &str| block[field].as_str().unwrap_or_default().to_owned();
    // An empty text may not be sent back.
    let kept: Vec<_> = blocks.iter().filter(|block| block["type"] != "text" || block["text"] != "").cloned().collect();
    let kept = if kept.is_empty() { Vec::new() } else { vec![json!({ "role": "assistant", "content": kept })] };
    match said["stop_reason"].as_str() {
        Some("refusal") => return Err(Trouble::Declined.into()),
        Some("max_tokens" | "model_context_window_exceeded") => return Err(Trouble::TooLong.into()),
        _ => {}
    }
    let call = |block| Call { id: text(block, "id"), name: text(block, "name"), asked: block["input"].clone() };
    // Not every service says that it stopped for a tool.
    let calls: Vec<Call> = of("tool_use").map(call).collect();
    let step = match calls.is_empty() {
        true => {
            let said: String = of("text").map(|block| text(block, "text")).collect();
            // Not every service sets apart what the model thought.
            Step::Said(said.rsplit_once("</think>").map_or(said.as_str(), |(_, said)| said).to_owned())
        }
        false => Step::Calls(calls),
    };
    Ok((step, kept))
}

/// The answers to its calls. `sees` says whether the model can look at a picture.
pub fn answers(came: Vec<Came>, sees: bool) -> Vec<Value> {
    let result = |(id, told): Came| match told {
        Ok(Told::Picture(told, bytes)) if sees => {
            let data = STANDARD.encode(&bytes);
            let source = json!({ "type": "base64", "media_type": pictures::kind(&bytes), "data": data });
            let content = [json!({ "type": "text", "text": told }), json!({ "type": "image", "source": source })];
            json!({ "type": "tool_result", "tool_use_id": id, "content": content })
        }
        Ok(Told::Text(told) | Told::Picture(told, _)) => {
            json!({ "type": "tool_result", "tool_use_id": id, "content": told })
        }
        Err(why) => json!({ "type": "tool_result", "tool_use_id": id, "content": why, "is_error": true }),
    };
    let results: Vec<_> = came.into_iter().map(result).collect();
    vec![json!({ "role": "user", "content": results })]
}

pub fn says(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}
