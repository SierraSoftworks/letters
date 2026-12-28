//! Every service but Anthropic itself: OpenRouter, OpenAI, and models that run on the author's own computer.
//!
//! OpenAI speaks its Responses API. The others speak Anthropic's Messages API, and what answers at an address
//! that the author gave is asked which of the two it has. A model is tried once before it is used, since not
//! every one can work with tools or holds a whole document.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use anthropic::transport::{AsyncSleep, HttpClient};
use letters_render::Font;
use serde_json::Value;

use crate::able::{BYTES, share};
use crate::brief::{self, By, Mended, Thread, Tools, WORDINGS, Written};
use crate::desk::{self, Desk, Tool};
use crate::drawing::Lend;
use crate::studio::Studio;
use crate::work::{self, Came, Exchange, Known, Refused, Step};
use crate::{
    Able, Answer, Asked, Fix, Heard, LONGEST_PASSAGE, Mender, Model, Passage, Piece, Prompt, Provider, Reply, Said,
    Service, Talk, Trouble,
};

use line::Line;
use listing::Listed;

mod line;
mod listing;
mod messages;
mod pictures;
mod responses;

/// How long an answer may take. A model on the author's own computer is slower, and is loaded first.
const PATIENCE: Duration = Duration::from_secs(300);
const NEAR_PATIENCE: Duration = Duration::from_secs(900);
/// How long anything else may take.
const SOON: Duration = Duration::from_secs(20);
/// The most tokens one answer may take, with what the model thinks, and the fewest it is given.
const MOST: usize = 25_000;
const LEAST: usize = 512;
/// The least of a document that a chat is worth having with, in bytes.
const SCRAP: usize = 1_500;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Messages,
    Responses,
}

/// A service that is not Anthropic's, asked with the author's key where it takes one.
pub struct Elsewhere {
    provider: Provider,
    line: Line,
    near: bool,
    format: Mutex<Option<Format>>,
    known: Known,
    /// What else the service says of its models.
    listed: Mutex<HashMap<String, Listed>>,
    /// The model that was tried last, and what it was found able to do.
    tried: Mutex<Option<(String, Able)>>,
    /// The model that paints, once it was looked for.
    painter: Mutex<Option<Option<String>>>,
    lend: Box<Lend<'static>>,
}

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Elsewhere {
    /// The service of `provider` at `address`, asked with `key`, which may be empty. The shell lends the
    /// connection and the clock.
    pub fn new(provider: Provider, address: &str, key: &str, http: impl HttpClient, sleep: impl AsyncSleep) -> Self {
        let near = provider.near();
        let format = match provider {
            Provider::OpenAi => Some(Format::Responses),
            Provider::Other => None,
            _ => Some(Format::Messages),
        };
        Self {
            provider,
            line: Line::new(address, key, near, http, sleep),
            near,
            format: Mutex::new(format),
            known: Known::default(),
            listed: Mutex::default(),
            tried: Mutex::default(),
            painter: Mutex::default(),
            lend: Box::new(|_| Vec::new()),
        }
    }

    /// The same, with faces of the shell's for the characters in a drawing that no bundled font has.
    pub fn lent(self, faces: impl Fn(&str) -> Vec<Font> + Send + Sync + 'static) -> Self {
        Self { lend: Box::new(faces), ..self }
    }

    /// The same, with what `model` was found able to do before.
    pub fn found(self, model: &str, able: Able) -> Self {
        *held(&self.tried) = Some((model.to_owned(), able));
        self
    }

    fn patience(&self) -> Duration {
        if self.near { NEAR_PATIENCE } else { PATIENCE }
    }

    /// What `model` can do, as far as is known without a trial.
    fn can(&self, model: &str) -> Able {
        // A newer model of the usual class is as able as the one before it.
        let tried = held(&self.tried).as_ref().filter(|(tried, _)| tried == model || !self.near).map(|(_, able)| *able);
        let listed = || held(&self.listed).get(model).and_then(|listed| listed.room);
        tried.unwrap_or_else(|| Able { room: listed(), ..Able::default() })
    }

    async fn format(&self) -> Result<Format, Refused> {
        let known = *held(&self.format);
        if let Some(format) = known {
            return Ok(format);
        }
        let messages = self.line.has(messages::PATH, SOON).await?;
        let format = if messages { Format::Messages } else { Format::Responses };
        *held(&self.format) = Some(format);
        Ok(format)
    }

    /// Begins an exchange with `model`.
    async fn begin(
        &self,
        model: &str,
        role: &str,
        thread: Thread,
        tools: impl Iterator<Item = Tool>,
    ) -> Result<Talker<'_>, Refused> {
        let format = self.format().await?;
        let mut asks = match format {
            Format::Messages => messages::asks(model, role, thread, tools),
            Format::Responses => responses::asks(model, role, thread, tools),
        };
        if self.provider == Provider::OpenRouter {
            // Only to those who keep nothing of what they are sent and train nothing with it.
            asks["provider"]["data_collection"] = "deny".into();
            // Each step sends again what was read so far.
            asks["cache_control"]["type"] = "ephemeral".into();
        }
        let Able { room, draws, .. } = self.can(model);
        Ok(Talker { at: self, format, model: model.to_owned(), room, sees: draws, asks })
    }

    async fn answer(&self, model: &str, asked: &Asked) -> Result<Answer, Refused> {
        let held = !self.near;
        let mut asked = asked.clone();
        let role = brief::answers(held);
        if let Some(room) = self.can(model).room {
            // The wordings that come back are as long as the passage.
            let passage: usize = asked.passage.iter().map(String::len).sum();
            let room = share(room, role.len() / BYTES).checked_sub(passage * WORDINGS).ok_or(Trouble::TooLong)?;
            shorten(&mut asked, room);
        }
        let text = self.said(model, &role, brief::asked(&asked), held.then(Written::form)).await?;
        Ok(Written::found(&text).read(asked.passage.len())?)
    }

    async fn mended(&self, model: &str, heard: &Heard) -> Result<Vec<Fix>, Refused> {
        let held = !self.near;
        let text = self.said(model, &brief::mends(held), brief::heard(heard), held.then(Mended::form)).await?;
        Ok(Mended::found(&text).read(heard))
    }

    /// What `model` says to one request, in `form` where the service is to hold it to one.
    async fn said(&self, model: &str, role: &str, thread: Thread, form: Option<Value>) -> Result<String, Refused> {
        let mut talker = self.begin(model, role, thread, std::iter::empty()).await?;
        if let Some(form) = form {
            match talker.format {
                Format::Messages => messages::held(&mut talker.asks, form),
                Format::Responses => responses::held(&mut talker.asks, form),
            }
        }
        match talker.step().await? {
            Step::Said(text) => Ok(text),
            _ => Err(Trouble::Failed.into()),
        }
    }

    async fn reply(&self, model: &str, talk: &Talk, stopped: &dyn Fn() -> bool) -> Result<Reply, Refused> {
        let at = talk.at.clone().unwrap_or(0..0);
        let (thread, desk) = self.ready(model, brief::talk(talk), &talk.passages, at);
        let tools = desk::Call::reading().into_iter().chain(desk::Call::changing());
        let mut talker = self.begin(model, &brief::chats(talk), thread, tools).await?;
        work::reply(&mut talker, desk, stopped).await
    }

    async fn piece(&self, model: &str, prompt: &Prompt, stopped: &dyn Fn() -> bool) -> Result<Piece, Refused> {
        let able = self.can(model);
        let tools = Tools { draws: able.draws, paints: able.paints };
        let at = prompt.after.saturating_sub(1)..prompt.after;
        let (thread, desk) = self.ready(model, vec![(By::Author, brief::prompt(prompt))], &prompt.passages, at);
        let mut talker = self.begin(model, &brief::writes(tools), thread, Studio::tools(tools)).await?;
        work::piece(&mut talker, Studio::new(desk, &*self.lend), stopped).await
    }

    /// The thread and the document, or as much of the last of the one and round the passages `at` in the other
    /// as `model` holds.
    fn ready<'a>(
        &self,
        model: &str,
        mut thread: Thread,
        passages: &'a [Passage],
        at: Range<usize>,
    ) -> (Thread, Desk<'a>) {
        let Some(most) = self.can(model).holds() else { return (thread, Desk::new(passages)) };
        let long = |thread: &Thread| thread.iter().map(|(_, text)| text.len()).sum::<usize>();
        // What is said goes in turns, and the author has the first.
        while thread.len() > 2 && long(&thread) > most / 3 {
            thread.drain(..2);
        }
        let desk = Desk::within(passages, at, most.saturating_sub(long(&thread)));
        if let (Some(bounds), Some((_, last))) = (desk.bounds(), thread.last_mut()) {
            last.insert_str(0, &bounds);
        }
        (thread, desk)
    }

    /// The model that paints here, if there is one.
    async fn painter(&self) -> Option<String> {
        let known = held(&self.painter).clone();
        if let Some(known) = known {
            return known;
        }
        let path = match self.provider {
            Provider::OpenRouter => "/v1/images/models",
            Provider::OpenAi => "/v1/models",
            _ => return None,
        };
        let listed = self.line.get(path, SOON).await.ok()?;
        let painter = pictures::painter(&listed);
        *held(&self.painter) = Some(painter.clone());
        painter
    }
}

/// Takes from a question what does not fit in `most` bytes: of what was said before the oldest, and of the
/// section round the passage both of its ends.
fn shorten(asked: &mut Asked, most: usize) {
    let long = |said: &Said| {
        let options = said.answer.options.iter().flatten().map(String::len).sum::<usize>();
        said.question.len() + said.answer.text.len() + options
    };
    while asked.earlier.iter().map(long).sum::<usize>() > most / 3 {
        asked.earlier.remove(0);
    }
    let most = most - asked.earlier.iter().map(long).sum::<usize>();
    let section = &asked.section;
    if section.len() <= most {
        return;
    }
    let first = asked.passage.first().map_or("", String::as_str);
    let from = section.find(first).unwrap_or(0).saturating_sub(most / 2).min(section.len() - most);
    let (from, to) = (section.ceil_char_boundary(from), section.floor_char_boundary(from + most));
    asked.section = section[from..to.max(from)].to_owned();
}

impl Service for Elsewhere {
    async fn models(&self) -> Result<Vec<Model>, Trouble> {
        let listed = listing::of(self.provider, &self.line).await.map_err(|refused| refused.why)?;
        if listed.is_empty() {
            return Err(Trouble::Model);
        }
        let models: Vec<Model> = listed.iter().map(|(model, _)| model.clone()).collect();
        *held(&self.listed) = listed.into_iter().map(|(model, listed)| (model.id, listed)).collect();
        self.known.are(&models);
        Ok(models)
    }

    /// Has the model mend a word in a document of three passages. It must read it with a tool, and change that
    /// word alone.
    async fn able(&self, model: &str) -> Result<Able, Trouble> {
        const WRONG: &str = "The nets was mended by noon.";
        const RIGHT: &str = "The nets were mended by noon.";
        let passage = |text: &str| Passage { text: text.into(), ..Passage::default() };
        let title = Passage { heading: Some(1), ..passage("# The harbour") };
        let talk = Talk {
            passages: vec![title, passage("The boats came in late on Monday."), passage(WRONG)],
            said: "In the last passage, \"was\" should be \"were\". Please correct it.".into(),
            ..Talk::default()
        };
        *held(&self.tried) = None;
        let (tools, edits) = match self.reply(model, &talk, &|| false).await {
            Ok(reply) => {
                let one = |change: &crate::Change| change.passages == (2..3) && change.with.trim() == RIGHT;
                (reply.read != crate::Read::Nothing, matches!(&reply.changes[..], [change] if one(change)))
            }
            // It can still be asked about a passage, if it answers at all.
            Err(Refused { why: Trouble::Failed | Trouble::TooLong | Trouble::Declined, .. }) => (false, false),
            Err(refused) => return Err(refused.why),
        };
        // One that runs near the author says how much it holds once it is loaded, as it is by now.
        let room = listing::room(self.provider, &self.line, model).await;
        let listed = held(&self.listed).get(model).copied();
        let room = room.or(listed.and_then(|listed| listed.room));
        let holds = Able { room, ..Able::default() }.holds().is_none_or(|holds| holds >= SCRAP);
        // What it draws or has painted it is to look at.
        let sees = tools && !self.near && listed.is_none_or(|listed| listed.sees);
        let able = Able {
            tools: tools && holds,
            edits: tools && holds && edits,
            draws: sees,
            charts: false,
            paints: sees && self.painter().await.is_some(),
            room,
        };
        *held(&self.tried) = Some((model.to_owned(), able));
        Ok(able)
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

/// An exchange with one of these services.
struct Talker<'a> {
    at: &'a Elsewhere,
    format: Format,
    model: String,
    /// How much the model holds, in tokens.
    room: Option<u32>,
    sees: bool,
    asks: Value,
}

impl Talker<'_> {
    fn add(&mut self, said: impl IntoIterator<Item = Value>) {
        let field = match self.format {
            Format::Messages => messages::SAID,
            Format::Responses => responses::SAID,
        };
        if let Some(all) = self.asks[field].as_array_mut() {
            all.extend(said);
        }
    }

    /// The most tokens the next answer may take. A request for more than is left of the room is refused by some
    /// services, and others forget what was said first.
    fn most(&self) -> usize {
        let Some(room) = self.room.filter(|_| self.at.near) else { return MOST };
        let said = self.asks.to_string().len() / BYTES;
        usize::try_from(room).unwrap_or(MOST).saturating_sub(said).clamp(LEAST, MOST)
    }
}

impl Exchange for Talker<'_> {
    async fn step(&mut self) -> Result<Step, Refused> {
        let most = self.most();
        let (path, field) = match self.format {
            Format::Messages => (messages::PATH, messages::MOST),
            Format::Responses => (responses::PATH, responses::MOST),
        };
        self.asks[field] = most.into();
        let said = self.at.line.post(path, &self.asks, self.at.patience()).await?;
        let (step, kept) = match self.format {
            Format::Messages => messages::read(&said)?,
            Format::Responses => responses::read(&said)?,
        };
        self.add(kept);
        Ok(step)
    }

    fn answer(&mut self, came: Vec<Came>) {
        let answers = match self.format {
            Format::Messages => messages::answers(came, self.sees),
            Format::Responses => responses::answers(came, self.sees),
        };
        self.add(answers);
    }

    fn say(&mut self, said: &str) {
        let says = match self.format {
            Format::Messages => messages::says(said),
            Format::Responses => responses::says(said),
        };
        self.add([says]);
    }

    fn model(&self) -> String {
        self.at.known.named(&self.model)
    }

    async fn paint(&mut self, what: &str) -> Result<Result<Vec<u8>, String>, Refused> {
        const NONE: &str = "No picture can be painted right now. Hand the passage over without it.";
        let Some(painter) = self.at.painter().await else { return Ok(Err(NONE.into())) };
        let said = self.at.line.post(pictures::PATH, &pictures::asks(&painter, what), self.at.patience()).await;
        // An account that may not paint, or a picture it will not paint, is not worth the passage.
        Ok(said.ok().and_then(|said| pictures::read(&said)).ok_or_else(|| NONE.into()))
    }
}
