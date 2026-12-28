//! The format of OpenAI's Responses API.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::pictures;
use crate::Trouble;
use crate::brief::{By, Thread};
use crate::desk::Tool;
use crate::work::{Call, Came, Refused, Step, Told};

pub const PATH: &str = "/v1/responses";
/// The field that holds what was said.
pub const SAID: &str = "input";
/// The field that holds how many tokens an answer may take, with what the model thinks.
pub const MOST: &str = "max_output_tokens";

pub fn asks(model: &str, role: &str, thread: Thread, tools: impl Iterator<Item = Tool>) -> Value {
    let said = thread.into_iter().map(|(by, text)| match by {
        By::Author => says(&text),
        By::Assistant => json!({ "role": "assistant", "content": text }),
    });
    let tools = tools.map(|(name, does, form)| {
        json!({ "type": "function", "name": name, "description": does, "parameters": form, "strict": true })
    });
    let (said, tools): (Vec<_>, Vec<_>) = (said.collect(), tools.collect());
    // Nothing of the document is to stay at the service, so all that was said is sent each time.
    let mut asks = json!({ "model": model, "instructions": role, "input": said, "store": false });
    if !tools.is_empty() {
        asks["tools"] = tools.into();
    }
    asks
}

/// Has the service hold the answer to `form`.
pub fn held(asks: &mut Value, form: Value) {
    asks["text"]["format"] = json!({ "type": "json_schema", "name": "answer", "strict": true, "schema": form });
}

/// What the model did, and what of it is sent back with the next request.
pub fn read(said: &Value) -> Result<(Step, Vec<Value>), Refused> {
    match (said["status"].as_str(), said["incomplete_details"]["reason"].as_str()) {
        (Some("incomplete"), Some("content_filter")) => return Err(Trouble::Declined.into()),
        (Some("incomplete"), _) => return Err(Trouble::TooLong.into()),
        (Some("failed" | "cancelled"), _) => return Err(Trouble::Failed.into()),
        _ => {}
    }
    let items = said["output"].as_array().map(Vec::as_slice).unwrap_or_default();
    let of = |kind: &'static str| items.iter().filter(move |item| item["type"] == kind);
    let parts = || of("message").flat_map(|item| item["content"].as_array().into_iter().flatten());
    if parts().any(|part| part["type"] == "refusal") {
        return Err(Trouble::Declined.into());
    }
    let text = |item: &Value, field: &str| item[field].as_str().unwrap_or_default().to_owned();
    let call = |item| Call {
        id: text(item, "call_id"),
        name: text(item, "name"),
        // What is no JSON is no form of any tool, and is answered so.
        asked: serde_json::from_str(&text(item, "arguments")).unwrap_or_default(),
    };
    let calls: Vec<Call> = of("function_call").map(call).collect();
    let step = match calls.is_empty() {
        true => Step::Said(parts().map(|part| text(part, "text")).collect()),
        false => Step::Calls(calls),
    };
    Ok((step, items.to_vec()))
}

/// The answers to its calls. `sees` says whether the model can look at a picture.
pub fn answers(came: Vec<Came>, sees: bool) -> Vec<Value> {
    let result = |(id, told): Came| {
        let output = match told {
            Ok(Told::Picture(told, bytes)) if sees => {
                let data = format!("data:{};base64,{}", pictures::kind(&bytes), STANDARD.encode(&bytes));
                json!([{ "type": "input_text", "text": told }, { "type": "input_image", "image_url": data }])
            }
            Ok(Told::Text(told) | Told::Picture(told, _)) => told.into(),
            Err(why) => format!("This did not work: {why}").into(),
        };
        json!({ "type": "function_call_output", "call_id": id, "output": output })
    };
    came.into_iter().map(result).collect()
}

pub fn says(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}
