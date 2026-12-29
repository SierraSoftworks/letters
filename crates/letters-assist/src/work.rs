//! The work a model does with tools until it has its reply, whichever service it is at.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::brief;
use crate::desk::Desk;
use crate::studio::{Made, Studio};
use crate::{Mender, Model, Picture, Piece, Reply, Service, Trouble, quick, usual};

/// The most requests that are made for one reply.
const STEPS: usize = 24;

/// What a model did in one step.
pub(crate) enum Step {
    /// It wants these tools run.
    Calls(Vec<Call>),
    /// It is done, and said this.
    Said(String),
    /// Nothing that counts. It is to go on.
    Again,
}

pub(crate) struct Call {
    pub id: String,
    pub name: String,
    pub asked: serde_json::Value,
}

/// What a tool told the model.
pub(crate) enum Told {
    Text(String),
    /// A picture as a file, and what is said of it.
    Picture(String, Vec<u8>),
}

/// What came of a call: the call's id, and what it told or why it could not.
pub(crate) type Came = (String, Result<Told, String>);

/// An exchange with a model, in the format its service speaks. It holds all that was said so far.
pub(crate) trait Exchange {
    /// Has the model go on from what was said.
    async fn step(&mut self) -> Result<Step, Refused>;

    /// Answers the calls of the step before.
    fn answer(&mut self, came: Vec<Came>);

    /// Says something more to the model, as the author's side.
    fn say(&mut self, said: &str);

    /// The model that answered last, as a person calls it.
    fn model(&self) -> String;

    /// Pictures of these names that the model made at the service, or in words for it why one cannot be had.
    async fn made(&mut self, _names: &[&str]) -> Result<Result<Vec<Picture>, String>, Refused> {
        Ok(Ok(Vec::new()))
    }

    /// Paints a picture of what is described, or says in words for the model why it cannot be painted.
    async fn paint(&mut self, _what: &str) -> Result<Result<Vec<u8>, String>, Refused> {
        Ok(Err("There is nothing to paint with.".into()))
    }
}

/// Why a request came to nothing.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Refused {
    pub why: Trouble,
    /// Whether another model might answer where this one did not.
    pub model: bool,
}

impl From<Trouble> for Refused {
    fn from(why: Trouble) -> Self {
        Self { why, model: false }
    }
}

/// The models a service has, once they were asked for. One that turns out not to answer is dropped.
#[derive(Default)]
pub(crate) struct Known(Mutex<Option<Vec<Model>>>);

impl Known {
    pub fn are(&self, models: &[Model]) {
        *self.models() = Some(models.to_vec());
    }

    /// What a person calls the model of this id.
    pub fn named(&self, id: &str) -> String {
        let models = self.models();
        let model = models.iter().flatten().find(|model| model.id == id);
        model.map_or_else(|| id.to_owned(), |model| model.name.clone())
    }

    fn models(&self) -> MutexGuard<'_, Option<Vec<Model>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks the model of `service` that `chosen` names, or the most recent of the usual class.
    pub async fn asks<T>(
        &self,
        service: &impl Service,
        chosen: Option<&str>,
        ask: impl AsyncFn(&str) -> Result<T, Refused>,
    ) -> Result<T, Trouble> {
        self.first(service, chosen, usual, ask).await
    }

    /// Asks the model that corrects what is dictated.
    pub async fn mends<T>(
        &self,
        service: &impl Service,
        by: Mender<'_>,
        ask: impl AsyncFn(&str) -> Result<T, Refused>,
    ) -> Result<T, Trouble> {
        match by {
            Mender::Quick => self.first(service, None, quick, ask).await,
            Mender::Assistant(chosen) => self.first(service, chosen, usual, ask).await,
        }
    }

    async fn first<T>(
        &self,
        service: &impl Service,
        chosen: Option<&str>,
        newest_of: fn(&[Model]) -> Option<&Model>,
        ask: impl AsyncFn(&str) -> Result<T, Refused>,
    ) -> Result<T, Trouble> {
        if let Some(chosen) = chosen {
            return ask(chosen).await.map_err(|refused| refused.why);
        }
        let known = self.models().clone();
        let mut models = match known {
            Some(known) => known,
            None => service.models().await?,
        };
        let newest = newest_of(&models).ok_or(Trouble::Model)?.id.clone();
        let refused = match ask(&newest).await {
            Err(refused) if refused.model => refused,
            answered => return answered.map_err(|refused| refused.why),
        };
        // A model newer than this build may want its questions put otherwise: the one before it answers.
        models.retain(|model| model.id != newest);
        let Some(before) = newest_of(&models) else { return Err(refused.why) };
        let answer = ask(&before.id).await.map_err(|_| refused.why)?;
        self.are(&models);
        Ok(answer)
    }
}

/// Has the model work at the document until it has its reply.
pub(crate) async fn reply(
    exchange: &mut impl Exchange,
    mut desk: Desk<'_>,
    stopped: &dyn Fn() -> bool,
) -> Result<Reply, Refused> {
    for _ in 0..STEPS {
        if stopped() {
            return Err(Trouble::Stopped.into());
        }
        match exchange.step().await? {
            Step::Calls(calls) => {
                let run = |call: Call| (call.id, desk.run(&call.name, &call.asked).map(Told::Text));
                exchange.answer(calls.into_iter().map(run).collect());
            }
            Step::Said(text) => {
                let reply = desk.reply(&text);
                return if reply.is_empty() { Err(Trouble::Failed.into()) } else { Ok(reply) };
            }
            Step::Again => {}
        }
    }
    Err(Trouble::TooLong.into())
}

/// Has the model make a passage until it hands it over.
pub(crate) async fn piece(
    exchange: &mut impl Exchange,
    mut studio: Studio<'_>,
    stopped: &dyn Fn() -> bool,
) -> Result<Piece, Refused> {
    let mut reminded = false;
    for _ in 0..STEPS {
        if stopped() {
            return Err(Trouble::Stopped.into());
        }
        match exchange.step().await? {
            Step::Calls(calls) => {
                let mut came = Vec::new();
                for call in calls {
                    let told = match studio.run(&call.name, &call.asked) {
                        Ok(Made::Written(text, names)) => match pictures(exchange, &studio, &names).await? {
                            Ok(pictures) => return Ok(Piece { text, pictures, model: exchange.model() }),
                            Err(why) => Err(why),
                        },
                        Ok(Made::Painting(what)) => match exchange.paint(&what).await? {
                            Ok(bytes) => {
                                let told = studio.painted(bytes.clone());
                                Ok(Told::Picture(told, bytes))
                            }
                            Err(why) => Err(why),
                        },
                        Ok(Made::Drawn(told, png)) => Ok(Told::Picture(told, png)),
                        Ok(Made::Told(told)) => Ok(Told::Text(told)),
                        Err(why) => Err(why),
                    };
                    came.push((call.id, told));
                }
                exchange.answer(came);
            }
            Step::Said(_) if reminded => return Err(Trouble::Failed.into()),
            Step::Said(_) => {
                reminded = true;
                exchange.say(brief::AGAIN);
            }
            Step::Again => {}
        }
    }
    Err(Trouble::TooLong.into())
}

/// The pictures of these names, or in words for the model why one cannot be had.
async fn pictures(
    exchange: &mut impl Exchange,
    studio: &Studio<'_>,
    names: &[String],
) -> Result<Result<Vec<Picture>, String>, Refused> {
    let mut pictures: Vec<Picture> = names.iter().filter_map(|name| studio.picture(name).cloned()).collect();
    let lacks = |pictures: &[Picture], name: &str| !pictures.iter().any(|picture| picture.name == name);
    let lacking: Vec<&str> = names.iter().map(String::as_str).filter(|name| lacks(&pictures, name)).collect();
    if !lacking.is_empty() {
        match exchange.made(&lacking).await? {
            Ok(made) => pictures.extend(made),
            Err(why) => return Ok(Err(why)),
        }
    }
    Ok(match lacking.iter().find(|name| lacks(&pictures, name)) {
        None => Ok(pictures),
        Some(name) => Err(format!("There is no picture called {name}. Name one that you made.")),
    })
}
