//! The writing assistant of a page that a server sent.
//!
//! The server keeps each key of the person's in a cookie that no script can read, and passes on what the
//! assistant asks: see `letters_api::paths::ASSISTANT`. What asks it is a module of its own, fetched with the
//! first question. A page of no server has no assistant, nor has a visitor, who has no account to seal a key
//! for.

use std::collections::HashMap;
use std::mem;

use js_sys::{Array, Object, Promise, Uint8Array};
use letters_api::{AssistantKey, AssistantKeys, Code, JSON, paths};
use letters_assist::{Able, Asked, Model, Piece, Prompt, Provider, Reply, Talk, Trouble};
use letters_ui::{Assistant, Here, Password};
use serde::Serialize;
use serde::de::DeserializeOwned;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, future_to_promise, spawn_local};
use web_sys::{AbortController, Window};
use zeroize::{Zeroize, Zeroizing};

use super::{Extra, Shell, call, fetched_module, files_of};
use crate::browser;

/// How much of a key the window is told, so that the person can tell which one it is.
const SHOWN: usize = 4;
/// How often the server is asked whether a sign-in at OpenRouter in another tab is through, in milliseconds,
/// and how often at most: the server lets one take ten minutes.
const LOOKS_EVERY: i32 = 2_000;
const LOOKS: u32 = 300;

/// What the assistant works on until it is stopped, by the number the window gave it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Work {
    Chat(u64),
    Passage(u64),
}

#[derive(Default)]
pub(super) struct Assisting {
    /// The module that asks the services, once it was needed, and how often it could not be fetched.
    module: Option<Promise>,
    refetches: u32,
    /// Those files a document needed that the module was handed.
    handed: Vec<Extra>,
    /// The service that the module was told to ask, until its key or the choice of service changes.
    line: Option<Provider>,

    /// The services this browser holds a key for, once the server has said.
    keys: Option<AssistantKeys>,
    /// Whether the server is being asked for them.
    seeking: bool,
    /// Whether the server's owner ruled the assistant out.
    pub ruled_out: bool,
    /// Whether the service that the settings name is connected, and what is known of it.
    connected: bool,
    models: Vec<Model>,
    able: Option<Result<Able, Trouble>>,
    /// The service and the model as they were last set.
    set: (Provider, Option<String>),

    /// Changes with the service and its key, and `asker` with the window too. What was asked before is let go.
    turn: u32,
    asker: u32,
    /// The attempt to connect a service that is under way, and how many there were.
    connecting: Option<u32>,
    attempts: u32,
    working: HashMap<Work, AbortController>,
}

impl Assisting {
    pub fn new(ruled_out: bool) -> Self {
        Self { ruled_out, ..Self::default() }
    }

    /// Lets go of the service, and of what it was still working on.
    fn leave(&mut self) {
        (self.connected, self.able, self.connecting, self.line) = (false, None, None, None);
        self.models.clear();
        self.turn += 1;
        self.stop_all();
    }

    fn stop_all(&mut self) {
        self.asker += 1;
        self.working.drain().for_each(|(_, stop)| stop.abort());
    }
}

impl Shell {
    /// Tells the window what there is for an assistant, and how the document stands to it. A window that was
    /// just made waits for nothing the one before it asked.
    pub(super) fn assist_window(&mut self) {
        self.assisting.stop_all();
        self.tell_assistant();
        self.assist_here();
    }

    fn tell_assistant(&mut self) {
        let Assisting { connected, keys, models, able, .. } = &self.assisting;
        let service = self.view.settings().service;
        let told = self.account.is_some().then(|| Assistant {
            connected: *connected,
            key: keys.as_ref().filter(|_| *connected).and_then(|keys| keys.keys.get(service.id()).cloned()),
            models: models.clone(),
            able: *able,
            server: Some(self.host()),
        });
        self.view.set_assistant(told);
    }

    /// Says how the document stands to the assistant: whether the server's owner rules that out, whether it has
    /// a password, and what the person said of it then.
    pub(super) fn assist_here(&mut self) {
        let (id, password) = match &self.server {
            Some(server) => (Some(&server.id), server.protection.is_some()),
            None => (self.identity.as_ref().map(|[id, _]| id), self.lock.is_some()),
        };
        let answer = id.and_then(|id| self.platform.assistant_here(id));
        let ruled_out = self.assisting.ruled_out.then(|| self.host());
        self.view.set_assistant_here(Here { ruled_out, password, answer });
    }

    /// Keeps whether the person lets the assistant into this document, which has a password.
    pub(super) fn allow_assistant_here(&mut self, allowed: bool) {
        let id = match &self.server {
            Some(server) => server.id.clone(),
            None => self.identity.get_or_insert_with(|| self.platform.identity())[0].clone(),
        };
        self.platform.keep_assistant_here(&id, allowed);
        self.assist_here();
    }

    /// The server behind the page, as a person calls it.
    fn host(&self) -> String {
        self.window.location().host().unwrap_or_default()
    }

    /// Takes the server's word on whether its owner allows the assistant, which may change while a page is open.
    pub(super) fn rule_assistant(&mut self, ruled_out: bool) {
        if mem::replace(&mut self.assisting.ruled_out, ruled_out) != ruled_out {
            self.assist_here();
        }
    }

    // The service

    /// Follows what the person set of the assistant, here or in another tab.
    pub(super) fn follow_assistant(&mut self) {
        let settings = self.view.settings();
        let set = (settings.service, settings.model.clone());
        let (service, model) = mem::replace(&mut self.assisting.set, set.clone());
        if service != set.0 {
            self.assisting.leave();
            self.tell_assistant();
        } else if model != set.1 && self.assisting.connected {
            self.try_model();
        }
        self.seek_assistant(true);
    }

    /// Asks which keys this browser holds anew, after another tab connected a service or let one go.
    pub(super) fn reseek_assistant(&mut self) {
        // This tab hears of its own attempt by itself.
        if self.assisting.connecting.is_none() {
            self.assisting.keys = None;
            self.seek_assistant(false);
        }
    }

    /// Goes on with the service that was connected before, if this browser holds a key for it. Nothing is asked
    /// before the person switched the assistant on. `listing` asks which models they may use as well.
    pub(super) fn seek_assistant(&mut self, listing: bool) {
        let settings = self.view.settings();
        let on = settings.assistant && self.account.is_some() && !self.assisting.ruled_out;
        if !on || self.assisting.seeking {
            return;
        }
        let Some(keys) = &self.assisting.keys else {
            self.assisting.seeking = true;
            let asked = browser::ask(&self.window, "GET", paths::ASSISTANT, None);
            let shell = self.me.clone();
            return spawn_local(async move {
                let answer = asked.await.map(|keys| serde_json::from_slice(&keys));
                let Some(shell) = shell.upgrade() else { return };
                let mut shell = shell.borrow_mut();
                shell.assisting.seeking = false;
                match answer {
                    Ok(Ok(keys)) => {
                        shell.assisting.keys = Some(keys);
                        shell.seek_assistant(listing);
                    }
                    Err(refusal) if refusal.code == Code::Forbidden => shell.rule_assistant(true),
                    // It is asked again when the person comes back to the page, or to the settings.
                    Ok(Err(_)) | Err(_) => {}
                }
                shell.arrived();
            });
        };
        let held = keys.keys.contains_key(settings.service.id());
        if held == self.assisting.connected || self.assisting.connecting.is_some() {
            return;
        }
        if !held {
            self.assisting.leave();
            return self.tell_assistant();
        }
        self.assisting.connected = true;
        let tried = self.platform.tried(settings.service).filter(|(model, _)| *model == settings.model);
        match tried {
            Some((_, able)) => {
                self.assisting.able = Some(Ok(able));
                self.tell_assistant();
            }
            None => self.try_model(),
        }
        if listing {
            self.list_models();
        }
    }

    /// Connects the service that the settings name, with the `key` that was typed or a sign-in in another tab.
    pub(super) fn connect_assistant(&mut self, key: Password) {
        let service = self.view.settings().service;
        self.assisting.attempts += 1;
        let attempt = self.assisting.attempts;
        self.assisting.connecting = Some(attempt);
        if service == Provider::OpenRouter {
            return self.sign_in_at_router(attempt);
        }
        let mut given = AssistantKey { key: key.expose().to_owned() };
        let ends = given.key.char_indices().rev().nth(SHOWN - 1).map_or("", |(at, _)| &given.key[at..]).to_owned();
        let body = Zeroizing::new(serde_json::to_vec(&given).unwrap_or_default());
        given.key.zeroize();
        let sent = browser::ask(&self.window, "PUT", &paths::assistant_key(service.id()), Some((JSON, &body)));
        let shell = self.me.clone();
        spawn_local(async move {
            let answer = sent.await;
            let Some(shell) = shell.upgrade() else { return };
            let mut shell = shell.borrow_mut();
            match answer {
                Ok(_) => shell.prove(service, attempt, ends),
                Err(refusal) => shell.not_connected(attempt, &refusal.message),
            }
            shell.arrived();
        });
    }

    /// Has the person let Letters have a key of theirs at OpenRouter, in a tab beside this one. The server
    /// seals the key there, so this page only looks whether it is here yet.
    fn sign_in_at_router(&mut self, attempt: u32) {
        let opened = self.window.open_with_url_and_target_and_features(paths::OPENROUTER_PAGE, "_blank", "noopener");
        super::report(opened.map(drop));
        let (shell, window) = (self.me.clone(), self.window.clone());
        let service = Provider::OpenRouter;
        spawn_local(async move {
            for _ in 0..LOOKS {
                wait(&window, LOOKS_EVERY).await;
                let waits = shell.upgrade().is_some_and(|shell| shell.borrow().assisting.connecting == Some(attempt));
                if !waits {
                    return;
                }
                // A server that cannot be reached for a moment is asked again.
                let Ok(keys) = browser::ask(&window, "GET", paths::ASSISTANT, None).await else { continue };
                let keys: AssistantKeys = serde_json::from_slice(&keys).unwrap_or_default();
                let Some(ends) = keys.keys.get(service.id()) else { continue };
                let Some(shell) = shell.upgrade() else { return };
                let mut shell = shell.borrow_mut();
                shell.prove(service, attempt, ends.clone());
                return shell.arrived();
            }
            let Some(shell) = shell.upgrade() else { return };
            let mut shell = shell.borrow_mut();
            shell.not_connected(attempt, "The sign-in at OpenRouter was not finished in time. Try again.");
            shell.arrived();
        });
    }

    /// Finds out whether the key works that the server just sealed for `service`, which ends in `ends`, and goes
    /// on with it. One that does not work is not kept.
    fn prove(&mut self, service: Provider, attempt: u32, ends: String) {
        if self.assisting.connecting != Some(attempt) {
            return self.drop_key(service);
        }
        self.assisting.line = None;
        self.ask_assistant("models", vec![], move |shell, answer| {
            if shell.assisting.connecting != Some(attempt) {
                return shell.drop_key(service);
            }
            match read::<Result<Vec<Model>, Trouble>>(answer).flatten() {
                Ok(models) => {
                    shell.assisting.connecting = None;
                    (shell.assisting.connected, shell.assisting.models) = (true, models);
                    let keys = shell.assisting.keys.get_or_insert_default();
                    keys.keys.insert(service.id().to_owned(), ends);
                    shell.try_model();
                }
                Err(trouble) => {
                    shell.not_connected(attempt, &trouble.refusal(service));
                    shell.drop_key(service);
                }
            }
        });
    }

    fn not_connected(&mut self, attempt: u32, why: &str) {
        // Nothing is said of one the person gave up.
        if self.assisting.connecting.take_if(|connecting| *connecting == attempt).is_some() {
            self.view.refuse_assistant(why);
        }
    }

    pub(super) fn give_up_connecting(&mut self) {
        self.assisting.connecting = None;
    }

    /// Takes back a key that is of no use, unless another was given since.
    fn drop_key(&mut self, service: Provider) {
        let chosen = self.view.settings().service == service;
        if !(chosen && (self.assisting.connected || self.assisting.connecting.is_some())) {
            let gone = browser::ask(&self.window, "DELETE", &paths::assistant_key(service.id()), None);
            spawn_local(async move { _ = gone.await });
        }
    }

    /// Forgets the service and its key, here and in the person's other tabs.
    pub(super) fn disconnect_assistant(&mut self) {
        let service = self.view.settings().service;
        self.assisting.leave();
        if let Some(keys) = &mut self.assisting.keys {
            keys.keys.remove(service.id());
        }
        self.tell_assistant();
        let gone = browser::ask(&self.window, "DELETE", &paths::assistant_key(service.id()), None);
        let shell = self.me.clone();
        spawn_local(async move {
            let answer = gone.await;
            let Some(shell) = shell.upgrade() else { return };
            let shell = shell.borrow();
            // The other tabs hear of it from the browser's storage, and then ask the server.
            shell.platform.forget_tried(service);
            if let Err(refusal) = answer {
                shell.say(format!("Your key is no longer used here, but it could not be removed. {}", refusal.message));
            }
        });
    }

    // Its models

    /// The settings are open: lists the models, or tries again one that could not be tried.
    pub(super) fn refresh_models(&mut self) {
        match self.assisting.able {
            Some(Err(_)) => self.try_model(),
            _ => self.list_models(),
        }
    }

    /// Asks which models there are. Without an answer the window goes on offering the usual one.
    fn list_models(&mut self) {
        let turn = self.assisting.turn;
        self.ask_assistant("models", vec![], move |shell, answer| {
            if shell.assisting.turn != turn {
                return;
            }
            if let Ok(models) = read::<Result<_, _>>(answer).flatten() {
                shell.assisting.models = models;
                shell.tell_assistant();
            }
        });
    }

    /// Finds out what the model in use can do, and until then offers the least of it.
    fn try_model(&mut self) {
        let (service, model) = self.assisting.set.clone();
        self.assisting.able = (service == Provider::Anthropic).then_some(Ok(Able::ALL));
        self.tell_assistant();
        if self.assisting.able.is_some() {
            return self.platform.keep_tried(service, &(model, Able::ALL));
        }
        let turn = self.assisting.turn;
        self.ask_assistant("able", vec![chosen(model.as_deref())], move |shell, answer| {
            if shell.assisting.turn != turn || shell.assisting.set != (service, model.clone()) {
                return;
            }
            let (models, able) = read::<(Vec<Model>, Result<Able, Trouble>)>(answer)
                .unwrap_or_else(|trouble| (Vec::new(), Err(trouble)));
            if !models.is_empty() {
                shell.assisting.models = models;
            }
            shell.assisting.able = Some(able);
            if let Ok(able) = able {
                shell.platform.keep_tried(service, &(model, able));
            }
            shell.tell_assistant();
        });
    }

    // What the author asks

    pub(super) fn ask_about(&mut self, number: u64, asked: &Asked) {
        self.work("ask", None, asked, move |shell, answer| {
            shell.view.answer(number, read::<Result<_, _>>(answer).flatten());
        });
    }

    pub(super) fn chat(&mut self, number: u64, talk: &Talk) {
        self.work("talk", Some(Work::Chat(number)), talk, move |shell, answer| {
            let reply = read::<Result<Reply, Trouble>>(answer).flatten();
            shell.view.reply(number, reply, &mut shell.platform);
        });
    }

    pub(super) fn write_passage(&mut self, number: u64, prompt: &Prompt) {
        self.work("write", Some(Work::Passage(number)), prompt, move |shell, answer| {
            // The pictures come beside the JSON, as the bytes they are.
            let answer = answer.map(|answer| Array::from(&answer));
            let mut piece =
                read::<Result<Piece, Trouble>>(answer.as_ref().map(|answer| answer.get(0)).map_err(|why| *why))
                    .flatten();
            if let (Ok(piece), Ok(answer)) = (&mut piece, &answer) {
                for (picture, bytes) in piece.pictures.iter_mut().zip(answer.iter().skip(1)) {
                    picture.bytes = Uint8Array::new(&bytes).to_vec();
                }
            }
            shell.view.write(number, piece, &mut shell.platform);
        });
    }

    pub(super) fn stop_work(&mut self, work: Work) {
        if let Some(stop) = self.assisting.working.remove(&work) {
            stop.abort();
        }
    }

    /// Has the service do what the author asked, and hands `then` what the module answers. A window that was
    /// replaced in the meantime hears nothing.
    fn work(
        &mut self,
        function: &'static str,
        work: Option<Work>,
        asked: &impl Serialize,
        then: impl FnOnce(&mut Self, Result<JsValue, Trouble>) + 'static,
    ) {
        if !self.assisting.connected {
            return then(self, Err(Trouble::Key));
        }
        let Ok(asked) = serde_json::to_string(asked) else { return then(self, Err(Trouble::Failed)) };
        let mut arguments = vec![chosen(self.assisting.set.1.as_deref()), asked.into()];
        if let Some(work) = work {
            let Ok(stop) = AbortController::new() else { return then(self, Err(Trouble::Failed)) };
            arguments.push(stop.signal().into());
            self.assisting.working.insert(work, stop);
        }
        let asker = self.assisting.asker;
        self.ask_assistant(function, arguments, move |shell, answer| {
            if shell.assisting.asker == asker {
                work.map(|work| shell.assisting.working.remove(&work));
                then(shell, answer);
            }
        });
    }

    // The module

    /// Calls a function of the module, once it is here and knows which service to ask, and hands `then` what it
    /// resolves to.
    fn ask_assistant(
        &mut self,
        function: &'static str,
        arguments: Vec<JsValue>,
        then: impl FnOnce(&mut Self, Result<JsValue, Trouble>) + 'static,
    ) {
        let (shell, module) = (self.me.clone(), self.assistant_module());
        spawn_local(async move {
            let fetched = JsFuture::from(module.clone()).await;
            let asked = {
                let Some(shell) = shell.upgrade() else { return };
                let mut shell = shell.borrow_mut();
                match fetched {
                    Ok(fetched) => shell.call_assistant(&fetched, function, arguments).map_err(|error| {
                        web_sys::console::error_1(&error);
                        Trouble::Failed
                    }),
                    Err(error) => {
                        web_sys::console::error_1(&error);
                        // What could not be fetched is asked for again the next time.
                        let ours = &mut shell.assisting;
                        if ours.module.take_if(|kept| Object::is(kept, &module)).is_some() {
                            ours.refetches += 1;
                            ours.handed.clear();
                            ours.line = None;
                        }
                        Err(Trouble::Unreachable)
                    }
                }
            };
            let answer = match asked {
                Ok(asked) => JsFuture::from(asked).await.map_err(|error| {
                    web_sys::console::error_1(&error);
                    Trouble::Failed
                }),
                Err(trouble) => Err(trouble),
            };
            let Some(shell) = shell.upgrade() else { return };
            let mut shell = shell.borrow_mut();
            then(&mut shell, answer);
            shell.arrived();
        });
    }

    fn call_assistant(
        &mut self,
        module: &JsValue,
        function: &str,
        arguments: Vec<JsValue>,
    ) -> Result<Promise, JsValue> {
        let mut handed = mem::take(&mut self.assisting.handed);
        self.hand_backups(module, &mut handed);
        self.assisting.handed = handed;
        let service = self.view.settings().service;
        if self.assisting.line != Some(service) {
            let address = format!("{}{}", self.window.location().origin()?, paths::assistant(service.id()));
            let tried = self.platform.tried(service).map(|(model, able)| (model.unwrap_or_default(), able));
            let tried = tried.and_then(|tried| serde_json::to_string(&tried).ok());
            call(module, "connect", &Array::of3(&service.id().into(), &address.into(), &tried.into()))?;
            self.assisting.line = Some(service);
        }
        call(module, function, &arguments.into_iter().collect())?.dyn_into()
    }

    /// The module with its fonts, which it measures the text of a drawing with.
    fn assistant_module(&mut self) -> Promise {
        if let Some(module) = &self.assisting.module {
            return module.clone();
        }
        let (window, base, tries) = (self.window.clone(), self.base.clone(), self.assisting.refetches);
        let module = future_to_promise(async move {
            let module = fetched_module(&window, &base, "assist.js", tries).await?;
            let fonts = files_of(&window, &base, "fonts", &letters_fonts::FILES).await?;
            call(&module, "fonts", &Array::of1(&fonts))?;
            Ok(module)
        });
        self.assisting.module.insert(module).clone()
    }
}

/// The model that was chosen, as the module takes it.
fn chosen(model: Option<&str>) -> JsValue {
    model.map_or(JsValue::UNDEFINED, JsValue::from)
}

/// What the module answered, from the JSON it crosses as.
fn read<T: DeserializeOwned>(answer: Result<JsValue, Trouble>) -> Result<T, Trouble> {
    let answer = answer?.as_string().ok_or(Trouble::Failed)?;
    serde_json::from_str(&answer).map_err(|error| {
        web_sys::console::error_1(&format!("the assistant's answer cannot be read: {error}").into());
        Trouble::Failed
    })
}

async fn wait(window: &Window, time: i32) {
    let waits = Promise::new(&mut |resolve, _| {
        super::report(window.set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, time).map(drop));
    });
    _ = JsFuture::from(waits).await;
}
