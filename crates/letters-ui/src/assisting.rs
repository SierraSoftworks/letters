//! The writing assistant's settings, and whether it may be asked about the document that is open.
//!
//! It is off until the person turns it on, and nothing of it shows before that. Then it takes a key, which
//! the shell keeps and tries: the window hands it on and forgets it. A document with a password keeps the
//! assistant out until the person lets it in there, and the owner of a server can rule it out for every
//! document kept there.

use accesskit::Role;
use letters_assist::Model;

use crate::element::{Cursor, Element};
use crate::icon;
use crate::opening::Request;
use crate::protecting::Password;
use crate::settings::{Section, Setting, Settings, quiet, row, select, switch};
use crate::style::{Align, Edges, Justify, Ring};
use crate::text::TextStyle;
use crate::tokens;
use crate::widgets::{Banner, Button, Menu, MenuItem, TextField, Tone};
use crate::window::Message;

const SWITCH: &str = "Writing assistant";
const SWITCH_DOES: &str = "Ask Claude about a passage, talk with it about the document, or have it write one from \
                           a prompt. While this is off, Letters shows and sends nothing to do with it.";
const HERE: &str = "In this document";
const HERE_DOES: &str = "It has a password, so the assistant is off in it unless you turn it on here. The \
                         choice is kept on this device.";
const RULED_OUT: &str = "The owner of this server has switched AI off for every document kept on it. Your \
                         documents elsewhere are not affected.";
const KEY: &str = "Anthropic API key";
const KEY_ABOUT: &str = "The monthly API credits of a Max, Ultra or Team plan can pay for it. Your key stays in \
                         this computer's keychain.";
/// Where a person makes a key.
const CONSOLE: &str = "https://platform.claude.com/settings/keys";
const PRIVACY: &str = "What you ask goes to Anthropic with the passage and the section it is in, or with what Claude \
                       looks up in the document, and only when you ask. In a document with a password it all stays \
                       off until you turn it on there.";
const LOCKED: &str = "Password protected document: keep AI off to prevent accidental sharing of sensitive content?";
/// The same where the window is narrower than that takes, with the answers beside it.
const LOCKED_SHORT: &str = "Password protected: keep AI off?";
const LOCKED_ROOM: f32 = 880.0;

/// The assistant as the shell has it, for `Window::set_assistant`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assistant {
    /// The last characters of the key that is connected, which are all the window is told of it.
    pub key: Option<String>,
    /// The models the key may use, the newest first. Empty until the service has said.
    pub models: Vec<Model>,
}

/// How the document that is open stands to the assistant, for `Window::set_assistant_here`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Here {
    /// The server that keeps the document, by its name, where its owner has ruled the assistant out.
    pub ruled_out: Option<String>,
    /// Whether the document has a password. One that the window's own dialog sets counts by itself.
    pub password: bool,
    /// What the person last answered for this document on this device, where they were asked.
    pub answer: Option<bool>,
}

#[derive(Default)]
pub(crate) struct Assisting {
    /// `None` on a shell that has no assistant, whose settings then say nothing of one.
    pub assistant: Option<Assistant>,
    pub here: Here,
    /// The key as it is typed, whether the shell is trying it, and what was wrong with the last one.
    typed: Password,
    busy: bool,
    refused: Option<String>,
}

impl Assisting {
    /// Takes what the shell has now. It answers a key that was being tried.
    pub fn told(&mut self, assistant: Option<Assistant>) {
        (self.assistant, self.busy) = (assistant, false);
        if self.key().is_some() {
            (self.typed, self.refused) = (Password::default(), None);
        }
    }

    /// The key was not taken. It stays in the field, to be mended.
    pub fn refuse(&mut self, why: &str) {
        (self.refused, self.busy) = (Some(why.to_owned()), false);
    }

    fn key(&self) -> Option<&str> {
        self.assistant.as_ref()?.key.as_deref()
    }

    /// Whether it may be asked about this document, which has a password when `secret`.
    pub fn may(&self, settings: &Settings, secret: bool) -> bool {
        let locked = (secret || self.here.password) && self.here.answer != Some(true);
        settings.assistant && self.key().is_some() && self.here.ruled_out.is_none() && !locked
    }

    /// Whether the person is still to say if it may be asked about this document.
    fn waits(&self, settings: &Settings, secret: bool) -> bool {
        let locked = (secret || self.here.password) && self.here.answer.is_none();
        settings.assistant && self.key().is_some() && self.here.ruled_out.is_none() && locked
    }

    /// Follows what the Settings dialog sent. Returns what it asks of the shell.
    pub fn asks(&mut self, message: &Setting, settings: &Settings) -> Option<Request> {
        match message {
            // The models to pick from are asked for once they are about to be offered, and not before.
            Setting::Show(Section::Assistant) => {
                let listed = self.assistant.as_ref().is_some_and(|assistant| !assistant.models.is_empty());
                (settings.assistant && self.key().is_some() && !listed).then_some(Request::AssistantModels)
            }
            Setting::Key(typed) => {
                (self.typed, self.refused) = (typed.clone(), None);
                None
            }
            Setting::Connect => {
                let key = self.typed.expose().trim();
                let ask = !key.is_empty() && !self.busy;
                ask.then(|| {
                    let key = Password::new(key);
                    (self.busy, self.refused) = (true, None);
                    Request::ConnectAssistant(key)
                })
            }
            Setting::Disconnect => Some(Request::DisconnectAssistant),
            Setting::Here(on) => {
                self.here.answer = Some(*on);
                Some(Request::AssistantHere(*on))
            }
            // What was typed and not connected goes with the dialog.
            Setting::Close => {
                (self.typed, self.refused) = (Password::default(), None);
                None
            }
            _ => None,
        }
    }

    /// The bar over a document with a password, which asks whether the assistant may be used in it.
    pub fn banner(&self, settings: &Settings, secret: bool, window: f32) -> Option<Element<Message>> {
        if !self.waits(settings, secret) {
            return None;
        }
        let answer = |says: &str, on| Button::new(says).small().on_press(Message::Settings(Setting::Here(on)));
        // The answer that lets the text out is the one to stop at.
        let (off, on) = (answer("Keep it off", false), answer("Turn AI on", true).danger());
        let says = if window < LOCKED_ROOM { LOCKED_SHORT } else { LOCKED };
        let banner = Banner::new(says).tone(Tone::Warn).icon(icon::LOCK);
        Some(banner.action(off).action(on).into())
    }

    /// The assistant's part of the Settings dialog, on a shell that has one: the switch, and once that is on
    /// what it needs.
    pub fn section(&self, settings: &Settings, secret: bool, width: f32) -> Option<Element<Message>> {
        let assistant = self.assistant.as_ref()?;
        let on = settings.assistant;
        let mut rows = vec![switch(SWITCH, SWITCH, SWITCH_DOES, on, Setting::Assistant(!on))];
        if on {
            rows.extend(self.here(secret));
            rows.push(self.keyed());
            rows.extend(self.key().and_then(|_| model(settings, &assistant.models, width)));
            let said = Element::paragraph(PRIVACY, quiet()).fg(tokens::FG_MUTED).shrink();
            let said = Element::column().padding(Edges::top(tokens::SPACE_XS)).shrink().child(said);
            rows.push(row("Privacy", said, None));
        }
        let rows = Element::column().gap(tokens::SPACE_MD).children(rows);
        Some(rows)
    }

    /// How the document that is open stands to it, where there is something to say.
    fn here(&self, secret: bool) -> Option<Element<Message>> {
        const NAME: &str = "This document";
        if let Some(server) = &self.here.ruled_out {
            let said = Element::text(format!("Off on {server}"), TextStyle::control().weight(600)).shrink();
            let said = Element::row().align(Align::Center).height(tokens::CONTROL_HEIGHT).child(said);
            return Some(row(NAME, said, Some(RULED_OUT)));
        }
        let on = self.here.answer == Some(true);
        (secret || self.here.password).then(|| switch(NAME, HERE, HERE_DOES, on, Setting::Here(!on)))
    }

    /// The key: the field that takes one, or the one that is connected and the way to take it out.
    fn keyed(&self) -> Element<Message> {
        const NAME: &str = "Anthropic key";
        let send = |setting: Setting| Message::Settings(setting);
        if let Some(key) = self.key() {
            let said = format!("Connected. Key ending in {key}");
            let said = Element::text(said, TextStyle::control()).shrink().grow(1.0);
            let remove = Button::new("Remove").on_press(send(Setting::Disconnect));
            let control = Element::row()
                .align(Align::Center)
                .gap(tokens::SPACE_SM)
                .child(Element::icon(icon::CHECK, 16.0).fg(tokens::OK).decorative())
                .child(said)
                .child(Element::from(remove).label("Remove the key"));
            return row(NAME, control, None);
        }
        let field = TextField::new(KEY, self.typed.expose())
            .masked()
            .placeholder("sk-ant-...")
            .invalid(self.refused.is_some())
            .disabled(self.busy)
            .on_input(|typed| Message::Settings(Setting::Key(Password::new(typed))))
            .on_submit(send(Setting::Connect));
        let idle = self.busy || self.typed.expose().trim().is_empty();
        let says = if self.busy { "Connecting" } else { "Connect" };
        let connect = Button::new(says).disabled(idle).on_press(send(Setting::Connect));
        let control = Element::row().gap(tokens::SPACE_SM).child(Element::from(field).grow(1.0)).child(connect);
        let refused = self
            .refused
            .as_deref()
            .map(|why| Element::paragraph(why, quiet()).fg(tokens::DANGER).role(Role::Alert).label(why).shrink());
        // The address is Letters' own, so the shell opens it without asking whether to trust it.
        let make = Request::OpenLink { href: CONSOLE.to_owned(), confirmed: true };
        let says = "Make a key in the Claude Console";
        let make = Element::row()
            .radius(tokens::RADIUS_SM)
            .ring(Ring::Outline(2.0))
            .cursor(Cursor::Pointer)
            .fg(tokens::ACCENT_TEXT)
            .role(Role::Link)
            .label(says)
            .on_press(Message::Ask(make))
            .child(Element::text(says, quiet()));
        let make = Element::row().justify(Justify::Start).child(make);
        let about = Element::paragraph(KEY_ABOUT, quiet()).fg(tokens::FG_MUTED).shrink();
        let about = Element::column().shrink().child(make).child(about);
        let control = Element::column().gap(tokens::SPACE_XS).shrink().child(control).children(refused).child(about);
        row(NAME, control, None)
    }
}

/// The model that answers: the most recent Sonnet, or one the person picks.
fn model(settings: &Settings, models: &[Model], width: f32) -> Option<Element<Message>> {
    let newest = letters_assist::usual(models)?;
    let usual = format!("Most recent Sonnet (now {})", newest.name);
    let picked = settings.model.as_deref();
    let pick = |id: Option<&str>| Message::Settings(Setting::Model(id.map(str::to_owned)));
    let first = MenuItem::new(usual.as_str()).checked(picked.is_none()).on_select(pick(None));
    let menu = models.iter().fold(Menu::new().item(first), |menu, model| {
        let id = Some(model.id.as_str());
        menu.item(MenuItem::new(model.name.as_str()).checked(picked == id).on_select(pick(id)))
    });
    // One that the key may use no longer is said as it was kept, so that it is seen and changed.
    let chosen =
        picked.map(|picked| models.iter().find(|model| model.id == picked).map_or(picked, |model| &model.name));
    let chosen = chosen.map_or(usual, str::to_owned);
    Some(row("Model", select("Model", chosen, menu, width), None))
}
