//! Claude, through Anthropic's Messages API and the key the author gave.

use std::cmp::Reverse;
use std::time::Duration;

use anthropic::error::ErrorCode;
use anthropic::transport::{AsyncSleep, HttpClient};
use anthropic::types::beta::messages::{
    BetaBase64ImageSourceMediaType, BetaCacheControlEphemeral, BetaContentBlock, BetaContentBlockParam,
    BetaEffortLevel, BetaFallbacksParam, BetaImageBlockParam, BetaJsonOutputFormat, BetaMessage, BetaMessageParam,
    BetaOutputConfig, BetaStopReason, BetaTool, BetaToolInputSchema, BetaToolResultBlockParamContentItem,
    BetaToolUseBlock, MessageCreateParams,
};
use anthropic::types::models::{ModelInfo, ModelInfoLifecycle, ModelLine, ModelListParams};
use anthropic::{ApiErrorKind, CallError, Client, ClientBuilder};
use letters_render::Font;

use crate::brief::{self, By, Mended, Thread, WORDINGS, Written};
use crate::desk::{self, Desk, Tool};
use crate::drawing::Lend;
use crate::work::{self, Call, Came, Exchange, Known, Refused, Step, Told};
use crate::{
    Able, Answer, Asked, Fix, Heard, LONGEST_PASSAGE, Mender, Model, Picture, Piece, Prompt, Reply, Service, Talk,
    Trouble,
};

mod writing;

/// The longest an answer may take, with what is tried again.
const PATIENCE: Duration = Duration::from_secs(120);
/// The room an answer has beside its wordings, in tokens: the model's thinking counts too.
const ROOM: usize = 8_000;
/// The most tokens an answer may take that is not streamed.
const MOST: usize = 21_000;
/// The most tokens one request of a chat may answer with.
const STEP: i64 = 16_000;
/// Has a question the first model declines answered by the one Anthropic recommends for it.
const FALLBACK: &str = "server-side-fallback-2026-07-01";

/// Claude, asked with one key.
pub struct Claude {
    client: Client,
    known: Known,
    /// Finds faces for a drawing's text where the bundled ones lack a character.
    lend: Box<Lend<'static>>,
}

impl Claude {
    /// Claude at `address`, asked with `key`. The shell lends the connection and the clock. Without a key the
    /// requests go as they are, to a server that adds one.
    ///
    /// Fails if the key cannot be sent, as one with a line break in it cannot.
    pub fn new(key: &str, address: &str, http: impl HttpClient, sleep: impl AsyncSleep) -> Result<Self, Trouble> {
        let client = match key {
            "" => ClientBuilder::new().without_auth(),
            key => ClientBuilder::new().api_key(key),
        };
        let client = client
            .base_url(address)
            .http_client(http)
            .async_sleep(sleep)
            .max_redirects(0)
            .timeout(PATIENCE)
            .total_timeout(PATIENCE)
            .build()
            .map_err(|_| Trouble::Key)?;
        Ok(Self { client, known: Known::default(), lend: Box::new(|_| Vec::new()) })
    }

    /// The same, with faces of the shell's for the characters in a drawing that no bundled font has.
    pub fn lent(self, faces: impl Fn(&str) -> Vec<Font> + Send + Sync + 'static) -> Self {
        Self { lend: Box::new(faces), ..self }
    }

    async fn answer(&self, model: &str, asked: &Asked) -> Result<Answer, Refused> {
        let call = self.client.beta().messages().create(request(model, asked));
        Ok(read(&call.await?, asked.passage.len())?)
    }

    async fn mended(&self, model: &str, heard: &Heard) -> Result<Vec<Fix>, Refused> {
        // A sentence that a model declines stays as it was heard, so no other is asked in its place.
        let asks = MessageCreateParams::new(model, said(brief::heard(heard)), brief::MENDED as i64)
            .system(brief::mends(true))
            .output_config(
                BetaOutputConfig::new().effort(BetaEffortLevel::Low).format(BetaJsonOutputFormat::new(Mended::form())),
            );
        let reply = self.client.beta().messages().create(asks).timeout(brief::SOON).total_timeout(brief::SOON).await?;
        let mended: Mended = serde_json::from_str(ending(&reply)?).map_err(|_| Trouble::Failed)?;
        Ok(mended.read(heard))
    }

    async fn reply(&self, model: &str, talk: &Talk, stopped: &dyn Fn() -> bool) -> Result<Reply, Refused> {
        let tools = desk::Call::reading().into_iter().chain(desk::Call::changing());
        let asks = with_tools(model, brief::chats(talk), brief::talk(talk), tools);
        work::reply(&mut Line::new(self, asks, PATIENCE), Desk::new(&talk.passages), stopped).await
    }
}

impl Service for Claude {
    async fn models(&self) -> Result<Vec<Model>, Trouble> {
        let mut pages = self.client.models().list(ModelListParams::new().limit(100)).auto_pager();
        let mut listed = Vec::new();
        while let Some(model) = pages.try_next().await.map_err(|error| Refused::from(error).why)? {
            if fits(&model) {
                listed.push(model);
            }
        }
        listed.sort_by_key(|model| Reverse(model.created_at));
        let models: Vec<Model> = listed.into_iter().map(named).collect();
        if models.is_empty() {
            return Err(Trouble::Model);
        }
        self.known.are(&models);
        Ok(models)
    }

    /// All that Letters asks for was tried with Claude's models.
    async fn able(&self, _model: &str) -> Result<Able, Trouble> {
        Ok(Able { charts: true, paints: false, ..Able::ALL })
    }

    async fn ask(&self, chosen: Option<&str>, asked: &Asked) -> Result<Answer, Trouble> {
        if asked.passage.iter().map(String::len).sum::<usize>() > LONGEST_PASSAGE {
            return Err(Trouble::TooLong);
        }
        self.known.asks(self, chosen, async |model| self.answer(model, asked).await).await
    }

    async fn talk(&self, chosen: Option<&str>, talk: &Talk, stopped: &dyn Fn() -> bool) -> Result<Reply, Trouble> {
        self.known.asks(self, chosen, async |model| self.reply(model, talk, stopped).await).await
    }

    async fn write(&self, chosen: Option<&str>, prompt: &Prompt, stopped: &dyn Fn() -> bool) -> Result<Piece, Trouble> {
        self.known.asks(self, chosen, async |model| self.piece(model, prompt, stopped).await).await
    }

    async fn mend(&self, by: Mender<'_>, heard: &Heard) -> Result<Vec<Fix>, Trouble> {
        self.known.mends(self, by, async |model| self.mended(model, heard).await).await
    }
}

/// Whether Letters can ask this model: it must still be offered, and answer in the form that is asked for.
fn fits(model: &ModelInfo) -> bool {
    model.lifecycle != ModelInfoLifecycle::Retired
        && (model.capabilities.as_ref())
            .is_none_or(|can| can.structured_outputs.supported && can.effort.medium.supported)
}

fn named(model: ModelInfo) -> Model {
    let active = model.lifecycle == ModelInfoLifecycle::Active;
    let of = |line| active && model.line == Some(line);
    Model { usual: of(ModelLine::Sonnet), quick: of(ModelLine::Haiku), id: model.id, name: model.display_name }
}

fn said(thread: Thread) -> Vec<BetaMessageParam> {
    let said = thread.into_iter().map(|(by, text)| match by {
        By::Author => BetaMessageParam::user(text),
        By::Assistant => BetaMessageParam::assistant(text),
    });
    said.collect()
}

fn request(model: &str, asked: &Asked) -> MessageCreateParams {
    // A token is seldom less than two bytes, and each wording is as long as the passage.
    let passage: usize = asked.passage.iter().map(String::len).sum();
    let most = MOST.min(ROOM + passage * WORDINGS / 2);
    let form = BetaJsonOutputFormat::new(Written::form());
    MessageCreateParams::new(model, said(brief::asked(asked)), most as i64)
        .system(brief::answers(true))
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium).format(form))
        .add_beta(FALLBACK)
        .fallbacks(BetaFallbacksParam::Default)
}

/// The first of several requests, in which the model works with `tools`.
fn with_tools(model: &str, role: String, thread: Thread, tools: impl IntoIterator<Item = Tool>) -> MessageCreateParams {
    let tools = tools.into_iter().map(|(name, does, form)| {
        BetaTool::new(name, BetaToolInputSchema::from_raw(form)).description(does).strict(true)
    });
    let asks = MessageCreateParams::new(model, said(thread), STEP)
        .system(role)
        // Each step sends again what was read so far.
        .cache_control(BetaCacheControlEphemeral::new())
        .output_config(BetaOutputConfig::new().effort(BetaEffortLevel::Medium))
        .add_beta(FALLBACK)
        .fallbacks(BetaFallbacksParam::Default);
    tools.fold(asks, MessageCreateParams::add_tool)
}

/// Work that takes several requests.
struct Line<'a> {
    claude: &'a Claude,
    asks: MessageCreateParams,
    patience: Duration,
    /// The calls that wait for an answer.
    calls: Vec<BetaToolUseBlock>,
    /// The files that code saved at Anthropic so far.
    saved: Vec<String>,
    model: String,
}

impl<'a> Line<'a> {
    fn new(claude: &'a Claude, asks: MessageCreateParams, patience: Duration) -> Self {
        Self { claude, asks, patience, calls: Vec::new(), saved: Vec::new(), model: String::new() }
    }

    fn add(&mut self, said: impl Into<BetaMessageParam>) {
        self.asks.messages.push(said.into());
    }
}

impl Exchange for Line<'_> {
    async fn step(&mut self) -> Result<Step, Refused> {
        let create = self.claude.client.beta().messages().create(&self.asks);
        let mut said = create.timeout(self.patience).total_timeout(self.patience).await?;
        settle(&mut said);
        self.saved.extend(writing::files(&said));
        if let Some(container) = &said.container {
            self.asks.container = anthropic::Nullable::Some(container.id.as_str().into());
        }
        let step = match &said.stop_reason {
            Some(BetaStopReason::ToolUse) => {
                self.calls = said.tool_uses().cloned().collect();
                let call = |call: &BetaToolUseBlock| Call {
                    id: call.id.clone(),
                    name: call.name.clone(),
                    asked: call.input.clone(),
                };
                Step::Calls(self.calls.iter().map(call).collect())
            }
            Some(BetaStopReason::EndTurn) => Step::Said(said.text()),
            Some(BetaStopReason::PauseTurn) => Step::Again,
            // The answer broke the form the tools have. It is let go and asked for again.
            Some(BetaStopReason::SchemaEnforcementFailed) => return Ok(Step::Again),
            stopped => return Err(ended(stopped.as_ref()).into()),
        };
        self.model = String::from(said.model.as_ref());
        if !said.content.is_empty() {
            self.add(said);
        }
        Ok(step)
    }

    fn answer(&mut self, came: Vec<Came>) {
        let calls = std::mem::take(&mut self.calls);
        let results = calls.iter().zip(came).map(|(call, (_, told))| match told {
            Ok(Told::Text(told)) => call.result(told).into(),
            Ok(Told::Picture(told, bytes)) => {
                let shown = BetaImageBlockParam::from_bytes(bytes, BetaBase64ImageSourceMediaType::Png);
                call.result([BetaToolResultBlockParamContentItem::from(told), shown.into()]).into()
            }
            Err(why) => call.error_result(why).into(),
        });
        let results: Vec<BetaContentBlockParam> = results.collect();
        self.add(BetaMessageParam::user(results));
    }

    fn say(&mut self, said: &str) {
        self.add(BetaMessageParam::user(said));
    }

    fn model(&self) -> String {
        self.claude.known.named(&self.model)
    }

    async fn made(&mut self, names: &[&str]) -> Result<Result<Vec<Picture>, String>, Refused> {
        self.claude.charts(names, &self.saved).await
    }
}

/// Why an answer that stopped for this reason is none.
fn ended(stopped: Option<&BetaStopReason>) -> Trouble {
    match stopped {
        Some(BetaStopReason::Refusal) => Trouble::Declined,
        Some(BetaStopReason::MaxTokens | BetaStopReason::ModelContextWindowExceeded) => Trouble::TooLong,
        _ => Trouble::Failed,
    }
}

/// Readies what the model said to be read and sent back: where a second model took over from one that
/// declined, what the first had begun is let go. An empty text may not be sent.
fn settle(said: &mut BetaMessage) {
    let over = said.content.iter().rposition(|block| block.kind() == "fallback").unwrap_or(0);
    let mut at = 0;
    said.content.retain(|block| {
        at += 1;
        match block {
            BetaContentBlock::Text(text) => !text.text.is_empty(),
            BetaContentBlock::Thinking(_) | BetaContentBlock::RedactedThinking(_) | BetaContentBlock::ToolUse(_) => {
                at > over
            }
            _ => true,
        }
    });
}

/// The text that a finished reply ends with.
fn ending(reply: &BetaMessage) -> Result<&str, Trouble> {
    if !matches!(reply.stop_reason, Some(BetaStopReason::EndTurn)) {
        return Err(ended(reply.stop_reason.as_ref()));
    }
    let text = reply.content.iter().rev().find_map(|block| match block {
        BetaContentBlock::Text(text) => Some(text.text.as_str()),
        _ => None,
    });
    text.ok_or(Trouble::Failed)
}

/// Reads the reply about a passage of `paragraphs` paragraphs.
fn read(reply: &BetaMessage, paragraphs: usize) -> Result<Answer, Trouble> {
    let written: Written = serde_json::from_str(ending(reply)?).map_err(|_| Trouble::Failed)?;
    written.read(paragraphs)
}

impl From<CallError> for Refused {
    fn from(error: CallError) -> Self {
        let kind = match &error {
            CallError::Api(api) => Some(api.kind()),
            _ => None,
        };
        let model = [ApiErrorKind::BadRequest, ApiErrorKind::PermissionDenied, ApiErrorKind::NotFound];
        Self { why: why(&error), model: kind.is_some_and(|kind| model.contains(&kind)) }
    }
}

fn why(error: &CallError) -> Trouble {
    match error {
        CallError::Api(api) if api.error_code() == Some(&ErrorCode::EnforcedSpendLimitReached) => Trouble::Credit,
        CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication => Trouble::Key,
            ApiErrorKind::PaymentRequired => Trouble::Credit,
            ApiErrorKind::PermissionDenied | ApiErrorKind::NotFound => Trouble::Model,
            ApiErrorKind::ContentTooLarge => Trouble::TooLong,
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded | ApiErrorKind::ServiceUnavailable => Trouble::Busy,
            ApiErrorKind::RequestTimeout | ApiErrorKind::GatewayTimeout => Trouble::Slow,
            _ => Trouble::Failed,
        },
        CallError::Timeout(_) => Trouble::Slow,
        CallError::Connection(_) => Trouble::Unreachable,
        _ => Trouble::Failed,
    }
}
