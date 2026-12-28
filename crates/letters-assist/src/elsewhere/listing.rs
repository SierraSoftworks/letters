//! The models a service has, as each kind of service lists them.

use std::cmp::Reverse;

use serde_json::Value;

use super::line::Line;
use super::{MOST, SOON};
use crate::work::Refused;
use crate::{Model, Provider, Trouble};

/// The most models of OpenRouter's that are offered: the most used of several hundred.
const OFFERED: usize = 60;
/// A model that holds this many tokens has room for any document that is read at once.
const AMPLE: u64 = 200_000;
/// What a service that does not say how much its models hold is taken to have, in tokens.
const UNSAID: u32 = 32_000;
/// What Ollama gives a model on most computers unless it is told otherwise.
const OLLAMA: u32 = 4_096;

/// What a service says of a model beside its name.
#[derive(Clone, Copy)]
pub struct Listed {
    /// How many tokens it holds, where that may be too few for a document.
    pub room: Option<u32>,
    /// Whether it can look at a picture.
    pub sees: bool,
}

/// The models of `provider`, with the one that is asked unless the author picks another before the others of
/// its class.
pub async fn of(provider: Provider, line: &Line) -> Result<Vec<(Model, Listed)>, Refused> {
    match provider {
        // Anthropic's own are listed by `anthropic::Claude`.
        Provider::Anthropic => Ok(Vec::new()),
        Provider::OpenRouter => {
            let path = "/v1/models?supported_parameters=tools&sort=most-popular";
            // The list is public, so the key is proved by itself.
            line.get("/v1/key", SOON).await?;
            Ok(routed(&line.get(path, SOON).await?))
        }
        Provider::OpenAi => Ok(openai(&line.get("/v1/models", SOON).await?)),
        Provider::LmStudio => match line.get("/api/v1/models", SOON).await {
            // An older LM Studio lists them as others do.
            Err(refused) if refused.model || refused.why == Trouble::Failed => {
                Ok(plain(&line.get("/v1/models", SOON).await?))
            }
            listed => Ok(studio(&listed?)),
        },
        Provider::Other => Ok(plain(&line.get("/v1/models", SOON).await?)),
    }
}

fn entries<'a>(listed: &'a Value, field: &str) -> impl Iterator<Item = &'a Value> {
    listed[field].as_array().map(Vec::as_slice).unwrap_or_default().iter()
}

fn text<'a>(model: &'a Value, field: &str) -> &'a str {
    model[field].as_str().unwrap_or_default()
}

fn holds(value: &Value) -> Option<u32> {
    value.as_u64().filter(|room| *room < AMPLE).and_then(|room| u32::try_from(room).ok())
}

fn says(list: &Value, word: &str) -> bool {
    list.as_array().is_some_and(|list| list.iter().any(|value| value == word))
}

fn routed(listed: &Value) -> Vec<(Model, Listed)> {
    let fits = |model: &&Value| {
        let writes = &model["top_provider"]["max_completion_tokens"];
        says(&model["supported_parameters"], "structured_outputs")
            && writes.as_u64().is_none_or(|writes| writes >= MOST as u64)
            // What is sent to a free one may be kept, and it is slow to answer.
            && !text(model, "id").ends_with(":free")
    };
    let model = |model: &Value| {
        let (id, name) = (text(model, "id"), text(model, "name"));
        // "Anthropic: Claude Sonnet 5.6"
        let name = name.split_once(": ").map_or(name, |(_, name)| name).to_owned();
        let of = |class| id.strip_prefix("anthropic/claude-").is_some_and(|id| id.starts_with(class));
        let (usual, quick) = (of("sonnet-"), of("haiku-"));
        let sees = says(&model["architecture"]["input_modalities"], "image");
        let listed = Listed { room: holds(&model["context_length"]), sees };
        (model["created"].as_i64(), (Model { id: id.to_owned(), name, usual, quick }, listed))
    };
    let models = entries(listed, "data").filter(fits).map(model);
    let (mut usual, others): (Vec<_>, Vec<_>) = models.partition(|(_, (model, _))| model.usual || model.quick);
    usual.sort_by_key(|(created, (model, _))| (model.quick, Reverse(*created)));
    let room = OFFERED.saturating_sub(usual.len());
    usual.into_iter().chain(others.into_iter().take(room)).map(|(_, model)| model).collect()
}

fn openai(listed: &Value) -> Vec<(Model, Listed)> {
    let model = |model: &Value| Some((model["created"].as_i64(), chats(text(model, "id"))?));
    let mut models: Vec<_> = entries(listed, "data").filter_map(model).collect();
    models.sort_by_key(|(created, _)| Reverse(*created));
    let mut models: Vec<_> = models.into_iter().map(|(_, model)| (model, Listed { room: None, sees: true })).collect();
    if let (false, Some((first, _))) = (models.iter().any(|(model, _)| model.usual), models.first_mut()) {
        first.usual = true;
    }
    models
}

/// The model of this id, if it is one of OpenAI's that writes: `gpt-6.2-sol` is "GPT-6.2 Sol". The list has
/// nothing but ids, and holds those that speak, paint and transcribe too, and one of each for every date.
fn chats(id: &str) -> Option<Model> {
    const OTHERS: [&str; 9] =
        ["audio", "codex", "cyber", "image", "instruct", "live", "realtime", "search", "transcribe"];
    let (version, tier) = id.strip_prefix("gpt-")?.split_once('-').unwrap_or((id.strip_prefix("gpt-")?, ""));
    let major: u32 = version.split('.').next()?.parse().ok()?;
    let word = tier.bytes().all(|byte| byte.is_ascii_alphabetic());
    // The older ones do not take all that is asked of them.
    if major < 5 || !word || OTHERS.contains(&tier) {
        return None;
    }
    let mut name = format!("GPT-{version}");
    if let Some(first) = tier.chars().next() {
        name = format!("{name} {}{}", first.to_ascii_uppercase(), &tier[1..]);
    }
    Some(Model { id: id.to_owned(), name, usual: tier == "sol", quick: false })
}

fn studio(listed: &Value) -> Vec<(Model, Listed)> {
    let model = |model: &Value| {
        let loaded = model["loaded_instances"][0]["config"]["context_length"].as_u64();
        let id = text(model, "key").to_owned();
        let name = Some(text(model, "display_name")).filter(|name| !name.is_empty()).unwrap_or(&id).to_owned();
        let room = loaded.and_then(|room| u32::try_from(room).ok()).or(Some(UNSAID));
        let sees = model["capabilities"]["vision"] == true;
        (loaded.is_some(), (Model { id, name, usual: false, quick: false }, Listed { room, sees }))
    };
    let mut models: Vec<_> = entries(listed, "models").filter(|model| model["type"] == "llm").map(model).collect();
    // The one that is loaded answers at once.
    models.sort_by_key(|(loaded, _)| !loaded);
    first(models.into_iter().map(|(_, model)| model).collect())
}

fn plain(listed: &Value) -> Vec<(Model, Listed)> {
    let model = |model: &Value| {
        let id = text(model, "id").to_owned();
        // As vLLM, llama.cpp and those that go between say it.
        let said = [&model["max_model_len"], &model["meta"]["n_ctx"], &model["context_length"]];
        let room = said.iter().find_map(|room| room.as_u64()).map_or(Some(UNSAID), |room| holds(&room.into()));
        (Model { name: id.clone(), id, usual: false, quick: false }, Listed { room, sees: false })
    };
    let models = entries(listed, "data").filter(|model| !text(model, "id").contains("embed"));
    first(models.map(model).filter(|(model, _)| !model.id.is_empty()).collect())
}

/// The same with the first as the one that is asked: there is no class to go by.
fn first(mut models: Vec<(Model, Listed)>) -> Vec<(Model, Listed)> {
    if let Some((model, _)) = models.first_mut() {
        model.usual = true;
    }
    models
}

/// How many tokens `model` holds as it is loaded now, where the service tells that apart.
pub async fn room(provider: Provider, line: &Line, model: &str) -> Option<u32> {
    let tokens = |value: &Value| value.as_u64().and_then(|room| u32::try_from(room).ok());
    match provider {
        Provider::LmStudio => {
            let listed = line.get("/api/v1/models", SOON).await.ok()?;
            let model = entries(&listed, "models").find(|listed| listed["key"] == model)?;
            tokens(&model["loaded_instances"][0]["config"]["context_length"])
        }
        Provider::Other => {
            // Ollama forgets the start of what does not fit without a word, so this one matters.
            if let Ok(running) = line.get("/api/ps", SOON).await {
                let is = |running: &&Value| running["model"] == model || running["name"] == model;
                let room = entries(&running, "models").find(is).and_then(|running| tokens(&running["context_length"]));
                return room.or(Some(OLLAMA));
            }
            let props = line.get("/props", SOON).await.ok()?;
            tokens(&props["default_generation_settings"]["n_ctx"])
        }
        _ => None,
    }
}
