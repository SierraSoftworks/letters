//! The writing assistant's settings, and whether it may be asked about the document that is open.
//!
//! It is off until the person turns it on, and nothing of it shows before that. Then they choose the AI
//! service that answers, and the shell connects it: a key or an address that is typed here is handed on and
//! forgotten. What the model there can do is tried, and what it cannot is not offered. A document with a
//! password keeps the assistant out until the person lets it in there, and the owner of a server can rule it
//! out for every document kept there.

use accesskit::Role;
use letters_assist::{Able, Model, Provider, Trouble};

use crate::asking::Who;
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
const SWITCH_DOES: &str = "Ask an AI service about a passage, talk with it about the document, or have it write \
                           a part from a prompt. While this is off, Letters shows and sends nothing to do with it.";
const HERE: &str = "In this document";
const HERE_DOES: &str = "It has a password, so the assistant is off in it unless you turn it on here. The \
                         choice is kept on this device.";
const RULED_OUT: &str = "The owner of this server has switched AI off for every document kept on it. Your \
                         documents elsewhere are not affected.";
/// The same on a page, which has only the server to ask anything through.
const RULED_OUT_HERE: &str = "The owner of this server has switched AI off.";
/// Where a person makes a key, what the link there says, and what is worth knowing about the key.
const CLAUDE_KEY: [&str; 3] = [
    "https://platform.claude.com/settings/keys",
    "Make a key in the Claude Console",
    "The monthly API credits of a Max, Ultra or Team plan can pay for it.",
];
const OPENAI_KEY: [&str; 3] = [
    "https://platform.openai.com/api-keys",
    "Make a key at OpenAI",
    "It is paid for by itself, and not by a ChatGPT plan.",
];
/// What the sign-in at OpenRouter opens: the person's browser, or a tab beside the page.
const ROUTER_OPENS: [&str; 2] = ["Opens your browser", "Opens a new tab"];
const ROUTER_WAITS: [&str; 2] = ["Waiting for your browser", "Waiting for OpenRouter"];
const ROUTER_DOES: &str = "No key to copy, and one account reaches Claude and most other models.";
const STUDIO_DOES: &str = "Runs on this computer. No account, and nothing leaves it. Start its local server first.";
const OTHER_DOES: &str = "Ollama, llama.cpp, vLLM, or anything that answers as Anthropic's or OpenAI's API does.";
/// Where Ollama answers, which is the most common of them.
const OTHER_EXAMPLE: &str = "http://localhost:11434";
/// Why a model is offered for less than another.
const NO_TOOLS: &str = "This model could not use the tools that reading and changing a document takes, so it only \
                        answers questions about a passage.";
const NO_ROOM: &str = "This model has too little room for a document, so it only answers questions about a passage. \
                       Give it a longer context where it runs.";
const NO_EDITS: &str = "It failed a test edit, so Auto-Approve is off.";
/// What a page takes of a model's room, in bytes, and as many pages as are not worth a word.
const PAGE: usize = 3_000;
const PLENTY: usize = 100;
const LOCKED: &str = "Password protected document: keep AI off to prevent accidental sharing of sensitive content?";
/// The same where the window is narrower than that takes, with the answers beside it.
const LOCKED_SHORT: &str = "Password protected: keep AI off?";
const LOCKED_ROOM: f32 = 880.0;

/// The assistant as the shell has it, for `Window::set_assistant`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assistant {
    /// Whether the service that the settings name is connected.
    pub connected: bool,
    /// The last characters of the key it was given, which are all the window is told of it.
    pub key: Option<String>,
    /// The models the person may use there, the newest first. Empty until the service has said.
    pub models: Vec<Model>,
    /// What the model in use can do, or why that could not be found out. `None` until it was tried.
    pub able: Option<Result<Able, Trouble>>,
    /// The server behind the page, by its name, where the window is a page in a browser. It seals the key and
    /// passes on what is asked, and reaches no service that runs on the person's own computer.
    pub server: Option<String>,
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
    /// The key and the address as they are typed, whether the shell is trying them, and what was wrong with
    /// the last ones.
    typed: Password,
    address: Option<String>,
    busy: bool,
    refused: Option<String>,
}

impl Assisting {
    /// Takes what the shell has now. It answers a service that was being connected.
    pub fn told(&mut self, assistant: Option<Assistant>) {
        (self.assistant, self.busy) = (assistant, false);
        if self.connected() {
            self.forget();
        }
    }

    /// The service was not connected. What was typed stays in the field, to be mended.
    pub fn refuse(&mut self, why: &str) {
        (self.refused, self.busy) = (Some(why.to_owned()), false);
    }

    fn forget(&mut self) {
        (self.typed, self.address, self.refused) = (Password::default(), None, None);
    }

    fn connected(&self) -> bool {
        self.assistant.as_ref().is_some_and(|assistant| assistant.connected)
    }

    /// What the model in use can do, once that is known.
    pub fn able(&self) -> Option<Able> {
        self.assistant.as_ref()?.able?.ok()
    }

    /// Who answers there.
    pub fn who(&self, settings: &Settings) -> Who {
        let usual = || settings.service.usual().and_then(|(_, name)| Who::named(name));
        settings.model.as_deref().map(Who::of).or_else(usual).unwrap_or_default()
    }

    /// Whether what the model can do is still being found out.
    pub fn tries(&self) -> bool {
        self.assistant.as_ref().is_some_and(|assistant| assistant.connected && assistant.able.is_none())
    }

    /// Whether it may be asked about this document, which has a password when `secret`.
    pub fn may(&self, settings: &Settings, secret: bool) -> bool {
        let locked = (secret || self.here.password) && self.here.answer != Some(true);
        settings.assistant && self.connected() && self.here.ruled_out.is_none() && !locked
    }

    /// Whether the person is still to say if it may be asked about this document.
    fn waits(&self, settings: &Settings, secret: bool) -> bool {
        let locked = (secret || self.here.password) && self.here.answer.is_none();
        settings.assistant && self.connected() && self.here.ruled_out.is_none() && locked
    }

    /// Follows what the Settings dialog sent. Returns what it asks of the shell.
    pub fn asks(&mut self, message: &Setting, settings: &Settings) -> Option<Request> {
        match message {
            // The models to pick from are asked for once they are about to be offered, and not before.
            Setting::Show(Section::Assistant) => {
                let lacks = |assistant: &Assistant| {
                    assistant.connected && (assistant.models.is_empty() || matches!(assistant.able, Some(Err(_))))
                };
                let lacks = settings.assistant && self.assistant.as_ref().is_some_and(lacks);
                lacks.then_some(Request::AssistantModels)
            }
            // The shell says how the other one stands. Until then it is not connected.
            Setting::Service(service) if *service != settings.service => {
                self.forget();
                let left = self.assistant.take();
                self.assistant = left.map(|left| Assistant { server: left.server, ..Assistant::default() });
                std::mem::take(&mut self.busy).then_some(Request::CancelAssistant)
            }
            // Nor is it known what another model can do.
            Setting::Model(model) if *model != settings.model && settings.service != Provider::Anthropic => {
                self.assistant.iter_mut().for_each(|assistant| assistant.able = None);
                None
            }
            Setting::Key(typed) => {
                (self.typed, self.refused) = (typed.clone(), None);
                None
            }
            Setting::Address(typed) => {
                (self.address, self.refused) = (Some(typed.clone()), None);
                None
            }
            Setting::Connect => self.ready(settings).then(|| {
                (self.busy, self.refused) = (true, None);
                let address = self.address(settings).trim().to_owned();
                Request::ConnectAssistant { key: Password::new(self.typed.expose().trim()), address }
            }),
            Setting::GiveUp => std::mem::take(&mut self.busy).then_some(Request::CancelAssistant),
            Setting::Disconnect => Some(Request::DisconnectAssistant),
            Setting::Here(on) => {
                self.here.answer = Some(*on);
                Some(Request::AssistantHere(*on))
            }
            // What was typed and not connected goes with the dialog.
            Setting::Close => {
                self.forget();
                None
            }
            _ => None,
        }
    }

    /// The address in its field: the one that was connected last, until another is typed.
    fn address<'a>(&'a self, settings: &'a Settings) -> &'a str {
        self.address.as_deref().or(settings.address.as_deref()).unwrap_or_default()
    }

    /// Whether there is all it takes to connect the service.
    fn ready(&self, settings: &Settings) -> bool {
        let filled = match settings.service {
            Provider::Anthropic | Provider::OpenAi => !self.typed.expose().trim().is_empty(),
            Provider::Other => !self.address(settings).trim().is_empty(),
            Provider::OpenRouter | Provider::LmStudio => true,
        };
        filled && !self.busy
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
    pub fn section(
        &self,
        settings: &Settings,
        secret: bool,
        dictation: Option<Element<Message>>,
        width: f32,
    ) -> Option<Element<Message>> {
        let assistant = self.assistant.as_ref()?;
        let server = assistant.server.as_deref();
        if let (Some(_), Some(ruled)) = (server, &self.here.ruled_out) {
            return Some(ruled_out(SWITCH, ruled, RULED_OUT_HERE));
        }
        let on = settings.assistant;
        let mut rows = vec![switch(SWITCH, SWITCH, SWITCH_DOES, on, Setting::Assistant(!on))];
        if on {
            rows.extend(self.here(secret));
            rows.push(services(settings.service, server.is_some()));
            if assistant.connected {
                rows.push(account(settings.service, assistant.key.as_deref()));
                rows.extend(model(settings, assistant, width));
                rows.extend(dictation);
            } else {
                rows.push(self.unconnected(settings, server));
            }
            let said = Element::paragraph(privacy(settings, server), quiet()).fg(tokens::FG_MUTED).shrink();
            let said = Element::column().padding(Edges::top(tokens::SPACE_XS)).shrink().child(said);
            rows.push(row("Privacy", said, None));
        }
        Some(Element::column().gap(tokens::SPACE_MD).children(rows))
    }

    /// What the shell has for an assistant.
    pub fn assistant(&self) -> Option<&Assistant> {
        self.assistant.as_ref()
    }

    /// How the document that is open stands to it, where there is something to say.
    fn here(&self, secret: bool) -> Option<Element<Message>> {
        const NAME: &str = "This document";
        if let Some(server) = &self.here.ruled_out {
            return Some(ruled_out(NAME, server, RULED_OUT));
        }
        let on = self.here.answer == Some(true);
        (secret || self.here.password).then(|| switch(NAME, HERE, HERE_DOES, on, Setting::Here(!on)))
    }

    /// What it takes to connect the service that is chosen, and what was wrong with the last try. `server` is
    /// the one behind a page.
    fn unconnected(&self, settings: &Settings, server: Option<&str>) -> Element<Message> {
        let connect = || {
            let says = if self.busy { "Connecting" } else { "Connect" };
            Button::new(says).disabled(!self.ready(settings)).on_press(Message::Settings(Setting::Connect))
        };
        let beside = |field: TextField<Message>| {
            Element::row().gap(tokens::SPACE_SM).child(Element::from(field).grow(1.0)).child(connect())
        };
        let (name, control, does) = match settings.service {
            Provider::Anthropic => ("Anthropic key", beside(self.key("Anthropic API key", "sk-ant-...")), None),
            Provider::OpenAi => ("OpenAI key", beside(self.key("OpenAI API key", "sk-...")), None),
            Provider::OpenRouter => ("Account", self.sign_in(server.is_some()), None),
            Provider::LmStudio => (
                "Address",
                {
                    let at = Provider::LmStudio.address().unwrap_or_default();
                    let at = Element::text(at, TextStyle::control()).shrink().grow(1.0);
                    Element::row().align(Align::Center).gap(tokens::SPACE_SM).child(at).child(connect())
                },
                Some(STUDIO_DOES),
            ),
            Provider::Other => (
                "Address",
                {
                    let address = self
                        .field("Address of the AI service", self.address(settings), |typed| {
                            Setting::Address(typed.into())
                        })
                        .placeholder(OTHER_EXAMPLE);
                    let key = self.key("Key, if it needs one", "Key, if it needs one");
                    Element::column().gap(tokens::SPACE_XS).child(Element::from(address)).child(beside(key))
                },
                Some(OTHER_DOES),
            ),
        };
        let refused = self
            .refused
            .as_deref()
            .map(|why| Element::paragraph(why, quiet()).fg(tokens::DANGER).role(Role::Alert).label(why).shrink());
        let says = |says: &str| Element::paragraph(says, quiet()).fg(tokens::FG_MUTED).shrink();
        let about = match settings.service {
            Provider::Anthropic => Some(make(CLAUDE_KEY, server)),
            Provider::OpenAi => Some(make(OPENAI_KEY, server)),
            Provider::OpenRouter => {
                Some(says(&format!("{}. {ROUTER_DOES}", ROUTER_OPENS[usize::from(server.is_some())])))
            }
            _ => does.map(says),
        };
        let column = Element::column().gap(tokens::SPACE_XS).shrink().child(control);
        row(name, column.children(refused).children(about), None)
    }

    fn field(&self, label: &str, typed: &str, sends: fn(&str) -> Setting) -> TextField<Message> {
        TextField::new(label, typed)
            .invalid(self.refused.is_some())
            .disabled(self.busy)
            .on_input(move |typed| Message::Settings(sends(&typed)))
            .on_submit(Message::Settings(Setting::Connect))
    }

    fn key(&self, label: &str, example: &str) -> TextField<Message> {
        self.field(label, self.typed.expose(), |typed| Setting::Key(Password::new(typed))).masked().placeholder(example)
    }

    fn sign_in(&self, page: bool) -> Element<Message> {
        let button = |says: &str, sends| Button::new(says).on_press(Message::Settings(sends));
        if !self.busy {
            return Element::row().child(button("Sign in with OpenRouter", Setting::Connect));
        }
        let waits = Element::text(ROUTER_WAITS[usize::from(page)], TextStyle::control()).shrink().grow(1.0);
        let cancel = button("Cancel", Setting::GiveUp);
        Element::row().align(Align::Center).gap(tokens::SPACE_SM).child(waits).child(cancel)
    }
}

/// Says that the owner of `server` ruled the assistant out, beside `name`.
fn ruled_out(name: &str, server: &str, why: &str) -> Element<Message> {
    let said = Element::text(format!("Off on {server}"), TextStyle::control().weight(600)).shrink();
    let said = Element::row().align(Align::Center).height(tokens::CONTROL_HEIGHT).child(said);
    row(name, said, Some(why))
}

/// The services to choose from: a button for each, of which one is down. A `page` reaches none that runs on
/// the person's own computer.
fn services(chosen: Provider, page: bool) -> Element<Message> {
    let button = |service: Provider| {
        let button = Button::new(service.name()).small().pressed(service == chosen);
        let button = button.on_press(Message::Settings(Setting::Service(service)));
        // A little closer than a button usually is, for all five to fit on a line.
        Element::from(button).padding(Edges::xy(tokens::SPACE_SM, 0.0))
    };
    let buttons = Element::row().align(Align::Center).height(tokens::CONTROL_HEIGHT).gap(tokens::SPACE_XS);
    let offered = Provider::ALL.into_iter().filter(|service| !(page && service.near()));
    row("Service", buttons.children(offered.map(button)), None)
}

/// The way to a key, and what to know of it.
fn make([href, says, about]: [&str; 3], server: Option<&str>) -> Element<Message> {
    // The address is Letters' own, so the shell opens it without asking whether to trust it.
    let make = Request::OpenLink { href: href.to_owned(), confirmed: true };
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
    let kept = match server {
        Some(server) => format!("Your key is sealed in a cookie that only {server} can open."),
        None => "Your key stays in this computer's keychain.".to_owned(),
    };
    let about = Element::paragraph(format!("{about} {kept}"), quiet()).fg(tokens::FG_MUTED).shrink();
    Element::column().shrink().child(make).child(about)
}

/// The service that is connected, with the last characters of its `key`, and the way to take it out.
fn account(service: Provider, key: Option<&str>) -> Element<Message> {
    let said = match (service, key) {
        (Provider::Other, _) => "Connected".to_owned(),
        (_, Some(key)) if service != Provider::OpenRouter => format!("Connected. Key ending in {key}"),
        _ => format!("Connected to {}", service.name()),
    };
    let control = Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .child(Element::icon(icon::CHECK, 16.0).fg(tokens::OK).decorative())
        .child(Element::text(said, TextStyle::control()).shrink().grow(1.0))
        .child(Button::new("Disconnect").on_press(Message::Settings(Setting::Disconnect)));
    row("Account", control, None)
}

/// Where what the author asks goes to, by way of the `server` behind a page.
fn privacy(settings: &Settings, server: Option<&str>) -> String {
    let to = match settings.service {
        Provider::Anthropic => "Anthropic",
        Provider::OpenAi => "OpenAI",
        Provider::OpenRouter => {
            "OpenRouter and on to a company that runs the model and does not collect what it is sent,"
        }
        Provider::LmStudio => "LM Studio on this computer and nowhere else,",
        Provider::Other => "that address and nowhere else,",
    };
    let through = server.map(|server| format!("through {server}, which keeps none of it, ")).unwrap_or_default();
    format!(
        "What you ask goes {through}to {to} with the passage and the section it is in, or with what the model looks up in the \
         document, and only when you ask. In a document with a password it all stays off until you turn it on there."
    )
}

/// The model that answers: the most recent of the usual class, or one the person picks. Under it stands what
/// it can do.
fn model(settings: &Settings, assistant: &Assistant, width: f32) -> Option<Element<Message>> {
    let models = &assistant.models;
    let picked = settings.model.as_deref();
    let newest = letters_assist::usual(models);
    let usual = settings.service.usual().zip(newest);
    let usual = usual.map(|((class, _), newest)| format!("Most recent {class} (now {})", newest.name));
    let pick = |id: Option<&str>| Message::Settings(Setting::Model(id.map(str::to_owned)));
    let first = usual.as_deref().map(|usual| MenuItem::new(usual).checked(picked.is_none()).on_select(pick(None)));
    let menu = first.into_iter().fold(Menu::new(), Menu::item);
    let menu = models.iter().fold(menu, |menu, model| {
        let id = Some(model.id.as_str());
        menu.item(MenuItem::new(model.name.as_str()).checked(picked == id).on_select(pick(id)))
    });
    // One that cannot be used any longer is said as it was kept, so that it is seen and changed.
    let chosen =
        picked.map(|picked| models.iter().find(|model| model.id == picked).map_or(picked, |model| &model.name));
    let chosen = chosen.map(str::to_owned).or(usual)?;
    let select = select("Model", chosen, menu, width);
    let does = (settings.service != Provider::Anthropic).then(|| does(assistant.able));
    Some(row("Model", Element::column().gap(tokens::SPACE_XS).shrink().child(select).children(does), None))
}

/// What the model can be asked for, and why it is not more.
fn does(able: Option<Result<Able, Trouble>>) -> Element<Message> {
    let said = |says: &str| Element::paragraph(says, quiet()).fg(tokens::FG_MUTED).shrink();
    let able = match able {
        None => return said("Checking what this model can do. Until then it answers questions about a passage."),
        Some(Err(trouble)) => return said(&format!("What this model can do could not be checked. {trouble}")),
        Some(Ok(able)) => able,
    };
    let changes = if able.edits { "Changes" } else { "Changes you approve" };
    let blocks = match able {
        Able { paints: true, .. } => "Blocks with drawings and pictures",
        Able { draws: true, .. } => "Blocks with drawings",
        _ => "Blocks with text",
    };
    let tick = |says: &str| {
        Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_XS)
            .child(Element::icon(icon::CHECK, 14.0).fg(tokens::OK).decorative())
            .child(Element::text(says, quiet()))
    };
    let ticks = |says: &[&str]| Element::row().gap(tokens::SPACE_MD).children(says.iter().map(|says| tick(says)));
    let ticks = match able.tools {
        true => vec![ticks(&["Ask", "Chat", changes]), ticks(&[blocks])],
        false => vec![ticks(&["Ask"])],
    };
    let pages = able.holds().map(|holds| holds / PAGE);
    let less = match (able.tools, pages) {
        (false, Some(0)) => Some(NO_ROOM.to_owned()),
        (false, _) => Some(NO_TOOLS.to_owned()),
        (true, Some(pages)) if pages < PLENTY => {
            let pages = if pages < 2 { "a page".to_owned() } else { format!("{pages} pages") };
            Some(format!(
                "This model has room for about {pages}. Of a longer document, Chat reads the part you are in."
            ))
        }
        _ => None,
    };
    let edits = (able.tools && !able.edits).then(|| NO_EDITS.to_owned());
    let less: Vec<String> = less.into_iter().chain(edits).collect();
    let less = (!less.is_empty()).then(|| said(&less.join(" ")));
    Element::column().gap(tokens::SPACE_XS).shrink().children(ticks).children(less)
}
