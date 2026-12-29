//! Settings: what a person sets for themselves, whatever document is open.
//!
//! The dialog shows and asks. The shell keeps what is set, and follows the parts only it can. How a document
//! looks is not in here: that is the document's own, in the Styles panel.

use std::collections::BTreeSet;

use accesskit::{HasPopup, Role};
use letters_assist::Provider;

use crate::color::{fade, same};
use crate::element::{Cursor, Element};
use crate::icon;
use crate::kept::{self, Kept};
use crate::protecting::Password;
use crate::style::{Align, Edges, Justify, Look, Ring};
use crate::text::TextStyle;
use crate::theme::accent;
use crate::tokens::{self, Color as Ink};
use crate::widgets::switch::track;
use crate::widgets::{Button, Menu, MenuItem, Popover, Side, Tabs, TextField};
use crate::window::Message;

/// The width of the dialog, and of the names down its left side.
const WIDTH: f32 = 560.0;
pub(crate) const NAMES: f32 = 116.0;
/// The width of a control that fills its row.
pub(crate) const CONTROL: f32 = WIDTH - 2.0 * tokens::SPACE_XL - NAMES - tokens::SPACE_LG;
/// What the dialog takes of the window's height besides what it sets, with the room it keeps clear of the
/// window's edges, and the least and the most the settings are given before they scroll.
const AROUND: f32 = 200.0;
const SHORTEST: f32 = 200.0;
const TALL: f32 = 380.0;
/// The size of an accent's dot.
const DOT: f32 = 20.0;
/// The tallest the list of languages grows before it scrolls.
const LANGUAGES: f32 = 296.0;
/// The box that is ticked while usage reports are on.
const TICK: f32 = 16.0;
/// What the switch for the writing stats is called, and what it shows.
const STATS: &str = "Writing stats";
const STATS_ARE: &str = "Show the word count and reading time at the edge of the window while editing. Hover \
                         over them for more.";
/// What the switch for usage reports is called, and what the reports hold.
const USAGE: &str = "Share anonymous usage reports";
const USAGE_HOLDS: &str = "Which features are used and how long Letters is open. Never anything from your \
                           documents, and nothing that says who you are.";

/// Whether the window is light or dark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Appearance {
    /// As the person's system is.
    #[default]
    System,
    Light,
    Dark,
}

/// How wide the page may grow while it is edited. The paper a document prints on is the document's own, in
/// its page setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageWidth {
    /// As wide as the text is on the document's paper.
    #[default]
    Standard,
    /// With the window, up to [`PageWidth::WIDE`] pixels.
    Wide,
    /// [`PageWidth::FULL`] of the window.
    Full,
}

impl PageWidth {
    pub const ALL: [PageWidth; 3] = [PageWidth::Standard, PageWidth::Wide, PageWidth::Full];
    /// The most a wide page takes across, in the document's own pixels, and the share of the window a
    /// full one takes.
    pub const WIDE: f32 = 1200.0;
    pub const FULL: f32 = 0.9;

    /// What the choice is called.
    pub fn name(self) -> &'static str {
        match self {
            PageWidth::Standard => "Default",
            PageWidth::Wide => "Wide",
            PageWidth::Full => "Full width",
        }
    }

    /// How wide the page shows in a window with `room` across, zoomed `zoom` times, where `text` is the
    /// width of the text on the document's paper. A zoom makes a default or a wide page larger without
    /// moving its line breaks, until it would pass the window's edge. A full page keeps to the window.
    pub fn across(self, text: f32, zoom: f32, room: f32) -> f32 {
        match self {
            PageWidth::Standard => text * zoom,
            PageWidth::Wide => Self::WIDE * zoom,
            PageWidth::Full => room * Self::FULL,
        }
    }

    fn note(self) -> &'static str {
        match self {
            PageWidth::Standard => "The page keeps the width its document sets.",
            PageWidth::Wide => "The page grows with the window, up to 1200 px.",
            PageWidth::Full => "The page fills 90% of the window.",
        }
    }
}

/// The zooms the page steps through, in percent.
pub const ZOOMS: [u16; 14] = [50, 67, 75, 80, 90, 100, 110, 125, 150, 175, 200, 250, 300, 400];

/// What a person sets for themselves. Everything is optional: a default `Settings` is a person who has set
/// nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    pub appearance: Appearance,
    /// The accent as sRGB. `None` is yewi's own blue.
    pub accent: Option<[u8; 3]>,
    /// The name the person's edits are signed with. `None` leaves it to the shell, which knows the account.
    pub name: Option<String>,
    /// The language new documents are written in, as a BCP 47 tag such as `en-GB`. `None` is English as
    /// the United States spell it.
    pub language: Option<String>,
    /// How large the page shows while it is edited, in percent. `None` is its own size.
    pub zoom: Option<u16>,
    pub page_width: PageWidth,
    /// Whether the writing stats are kept off the page. Nothing set shows them.
    pub hide_stats: bool,
    /// Whether the person turned the writing assistant on. Nothing set shows nothing of it.
    pub assistant: bool,
    /// The AI service that the writing assistant asks.
    pub service: Provider,
    /// Where that answers, for [`Provider::Other`].
    pub address: Option<String>,
    /// The model that answers, as its service calls it. `None` is the most recent Sonnet, or what its
    /// service has like it.
    pub model: Option<String>,
    /// Whether the person turned dictation on, which needs no writing assistant. Nothing set shows nothing
    /// of it.
    pub dictation: bool,
    /// The microphone to dictate into, as the shell knows it. `None` is the one the system uses.
    pub microphone: Option<String>,
    /// What puts right what was misheard in dictation.
    pub corrections: Corrections,
}

/// What puts right what was misheard in dictation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corrections {
    /// Nothing: what was heard stays, and no text is sent until the person chooses that.
    #[default]
    Off,
    /// The most recent model of the service's quick class, or its usual one where it has none.
    Quick,
    /// The model that answers the author.
    Assistant,
}

impl Settings {
    /// How many times its size the page shows: one of [`ZOOMS`], whatever was kept.
    pub fn zoom(&self) -> f32 {
        f32::from(ZOOMS[self.zoom_stop()]) / 100.0
    }

    /// Which of [`ZOOMS`] the page shows at: the nearest to what was kept.
    pub fn zoom_stop(&self) -> usize {
        let kept = self.zoom.unwrap_or(100);
        let nearest = ZOOMS.iter().enumerate().min_by_key(|(_, zoom)| zoom.abs_diff(kept));
        nearest.map_or(0, |(stop, _)| stop)
    }

    /// Sets the zoom to one of [`ZOOMS`], the last if `stop` is past them.
    pub fn set_zoom_stop(&mut self, stop: usize) {
        let zoom = ZOOMS[stop.min(ZOOMS.len() - 1)];
        // The page's own size is nothing set.
        self.zoom = Some(zoom).filter(|zoom| *zoom != 100);
    }
}

/// The parts of the dialog, each on a tab of its own.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Section {
    #[default]
    Appearance,
    /// How the person writes: their name, their language and the words they added.
    Writing,
    Assistant,
    /// What leaves the device, and whose documents may load things.
    Trust,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Section::Appearance => "Appearance",
            Section::Writing => "Writing",
            Section::Assistant => "Assistant",
            Section::Trust => "Privacy and trust",
        }
    }
}

/// What the dialog sends.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    /// Shows this part of the settings, and opens the dialog if it is not.
    Show(Section),
    Close,
    Appearance(Appearance),
    Accent(Option<[u8; 3]>),
    PageWidth(PageWidth),
    /// Shows the page at this one of [`ZOOMS`].
    Zoom(usize),
    /// Shows the writing stats at the edge of the page, or keeps them off it.
    Stats(bool),
    /// What is typed into the accent's field, before it is taken.
    Hex(String),
    /// Takes the colour that was typed, or drops it if it is none.
    TakeHex,
    /// What is typed into the name field, before it is taken.
    Name(String),
    TakeName,
    /// Drops what was typed into either field.
    Forget,
    Language(String),
    /// Turns the shell's usage reports on or off.
    Usage(bool),
    /// Turns the writing assistant on or off, wherever the person writes on this device.
    Assistant(bool),
    /// Has this service answer. Each has models of its own.
    Service(Provider),
    /// Has this model answer, or with none the usual one.
    Model(Option<String>),
    /// What is typed into the fields for the service's key and its address, before the shell tries them.
    Key(Password),
    Address(String),
    Connect,
    /// Gives up signing in to the service.
    GiveUp,
    /// Has the shell forget the key, or the service.
    Disconnect,
    /// Lets the assistant be asked about the document that is open, or keeps it out.
    Here(bool),
    /// Turns dictation on or off.
    Dictates(bool),
    /// Opens the window that dictation is set up in.
    Dictation,
    /// Has dictation listen to this microphone, or with none to the system's own choice.
    Microphone(Option<String>),
    /// What puts right what was misheard.
    Corrections(Corrections),
    /// Lets the person choose a folder to trust.
    TrustFolder,
    /// Stops trusting the folder with this path, the source written so, and the document that is open.
    ForgetFolder(String),
    ForgetSource(String),
    ForgetDocument,
    /// What is typed into the field for a source, before the shell is asked to trust it.
    Source(String),
    TrustSource,
    /// Takes this word out of the person's dictionary.
    ForgetWord(String),
}

/// The accents offered. Any other colour can be typed.
const ACCENTS: [(&str, Option<[u8; 3]>); 8] = [
    ("Blue", None),
    ("Teal", Some([0x0e, 0x8a, 0x8f])),
    ("Green", Some([0x1f, 0x8a, 0x5b])),
    ("Amber", Some([0xb9, 0x85, 0x2f])),
    ("Red", Some([0xc4, 0x37, 0x2e])),
    ("Pink", Some([0xc2, 0x41, 0x7f])),
    ("Violet", Some([0x6d, 0x4a, 0xff])),
    ("Graphite", Some([0x5a, 0x64, 0x70])),
];

/// The kinds of English that are built in, which every shell can offer.
pub(crate) const ENGLISH: [&str; 4] = ["en-US", "en-GB", "en-AU", "en-CA"];

/// What the dialog keeps between frames.
#[derive(Default)]
pub(crate) struct Dialog {
    pub open: bool,
    section: Section,
    /// What is being typed into the name field, and into the accent's.
    name: Option<String>,
    hex: Option<String>,
    /// The languages the shell has dictionaries for, besides English.
    pub languages: Vec<String>,
    /// The name edits carry while the person has set none.
    pub account: Option<String>,
    /// Whether the shell's usage reports are on. `None` where a shell sends none, and there is no switch.
    pub usage: Option<bool>,
    /// Whom the person trusts, as far as the shell said.
    pub kept: Kept,
}

impl Dialog {
    /// Does what the dialog asked. Returns whether `settings` changed, which the shell is then told.
    pub fn update(&mut self, message: Setting, settings: &mut Settings) -> bool {
        let before = settings.clone();
        match message {
            Setting::Show(section) => {
                (self.open, self.section) = (true, section);
                // Turning to another part is leaving the field, as moving on from it is.
                self.take_name(settings);
                self.take_hex(settings);
            }
            Setting::Close => (self.open, self.name, self.hex) = (false, None, None),
            Setting::Appearance(appearance) => settings.appearance = appearance,
            Setting::Accent(accent) => (settings.accent, self.hex) = (accent, None),
            Setting::PageWidth(width) => settings.page_width = width,
            Setting::Zoom(stop) => settings.set_zoom_stop(stop),
            Setting::Stats(shown) => settings.hide_stats = !shown,
            Setting::Hex(typed) => self.hex = Some(typed),
            Setting::TakeHex => self.take_hex(settings),
            Setting::Name(typed) => self.name = Some(typed),
            Setting::TakeName => self.take_name(settings),
            Setting::Forget => (self.name, self.hex) = (None, None),
            Setting::Language(language) => settings.language = Some(language),
            Setting::Assistant(on) => settings.assistant = on,
            Setting::Service(service) if service != settings.service => {
                (settings.service, settings.model) = (service, None);
            }
            Setting::Service(_) => {}
            Setting::Model(model) => settings.model = model,
            Setting::Dictates(on) => settings.dictation = on,
            Setting::Microphone(microphone) => settings.microphone = microphone,
            Setting::Corrections(corrections) => settings.corrections = corrections,
            // The connection and what was said of this document are the shell's: see `Assisting::asks`.
            Setting::Key(_) | Setting::Address(_) | Setting::Connect | Setting::GiveUp => {}
            Setting::Disconnect | Setting::Here(_) | Setting::Dictation => {}
            // Shown at once. The shell keeps it: it is no setting of the documents.
            Setting::Usage(on) => self.usage = self.usage.map(|_| on),
            // What the shell keeps is asked of it: see `Kept::asks`.
            Setting::TrustFolder | Setting::ForgetFolder(_) | Setting::ForgetSource(_) | Setting::ForgetDocument => {}
            Setting::Source(_) | Setting::TrustSource | Setting::ForgetWord(_) => {}
        }
        *settings != before
    }

    fn take_name(&mut self, settings: &mut Settings) {
        if let Some(typed) = self.name.take() {
            settings.name = Some(typed.trim().to_owned()).filter(|name| !name.is_empty());
        }
    }

    fn take_hex(&mut self, settings: &mut Settings) {
        if let Some(rgb) = self.hex.take().and_then(|typed| read_hex(&typed)) {
            // yewi's own blue is no choice at all, so that it follows yewi if yewi changes it.
            settings.accent = Some(rgb).filter(|rgb| *rgb != rgb_of(tokens::ACCENT));
        }
    }

    /// The dialog over the middle of the window, while it is open. It hangs from an element of no size,
    /// which the window puts after everything else so that the dialog lies over it all. `words` are the
    /// person's own, once the shell has said them, `dictation` and `assistant` are the parts about those, and
    /// `room` is the window's height.
    pub fn view(
        &self,
        settings: &Settings,
        words: Option<&BTreeSet<String>>,
        dictation: Option<Element<Message>>,
        assistant: Option<Element<Message>>,
        room: f32,
    ) -> Option<Element<Message>> {
        if !self.open {
            return None;
        }
        let send = |setting: Setting| Message::Settings(setting);
        let head = Element::row()
            .align(Align::Center)
            .justify(Justify::Between)
            .child(Element::text("Settings", TextStyle::title().size(tokens::TEXT_XL)))
            .child(Button::icon_only(icon::X, "Close").subtle().small().on_press(send(Setting::Close)));
        // Said first, so that nobody looks here for what the Styles panel holds.
        let note = "These settings influence every document you open. Document-level styles can be modified in \
                    the document itself.";
        let note = Element::paragraph(note, quiet()).fg(tokens::FG_MUTED).padding(Edges::top(tokens::SPACE_XS));
        // A part that has nothing in it, on a shell that keeps none of that, has no tab.
        let parts = [
            (
                Section::Appearance,
                vec![appearance(settings), self.accent(settings), page_width(settings), stats(settings)],
            ),
            (
                Section::Writing,
                [Some(self.name(settings)), Some(self.language(settings)), dictation, words.map(kept::dictionary)]
                    .into_iter()
                    .flatten()
                    .collect(),
            ),
            (Section::Assistant, assistant.into_iter().collect()),
            (Section::Trust, self.usage.map(usage).into_iter().chain(self.kept.trust()).collect()),
        ];
        let mut parts: Vec<(Section, Vec<Element<Message>>)> =
            parts.into_iter().filter(|(_, rows)| !rows.is_empty()).collect();
        let shown = parts.iter().position(|(section, _)| *section == self.section).unwrap_or(0);
        let tabs = parts.iter().enumerate().fold(Tabs::new("Settings"), |tabs, (at, (section, _))| {
            tabs.tab(section.name(), at == shown, send(Setting::Show(*section)))
        });
        let (section, rows) = parts.swap_remove(shown);
        // Every part is given the same height, so that the tabs stay put. What is taller scrolls, and runs to
        // the dialog's edges so that its thumb stands clear of it.
        let side = Edges::xy(tokens::SPACE_XL, 0.0);
        let set = Element::column()
            .key(section.name())
            .role(Role::TabPanel)
            .label(section.name())
            .gap(tokens::SPACE_MD)
            .padding(Edges::xy(tokens::SPACE_XL, tokens::SPACE_LG))
            .children(rows)
            .height((room - AROUND).clamp(SHORTEST, TALL))
            .scroll();
        let content = Element::column()
            .width(WIDTH)
            .padding(Edges::top(tokens::SPACE_LG))
            .child(Element::column().padding(side).child(head).child(note))
            .child(Element::column().padding(Edges { top: tokens::SPACE_MD, ..side }).child(Element::from(tabs)))
            .child(set);
        let dialog = Popover::new(content)
            .flush()
            .label("Settings")
            .max_width(WIDTH)
            .modal()
            .open(true)
            .on_close(send(Setting::Close));
        Some(Element::row().overlay().popover(dialog))
    }

    /// The accents on offer, and a field for any other colour.
    fn accent(&self, settings: &Settings) -> Element<Message> {
        let mut dots = Element::row().gap(tokens::SPACE_XS).align(Align::Center);
        for (name, rgb) in ACCENTS {
            let chosen = settings.accent == rgb;
            let [r, g, b] = rgb.unwrap_or(rgb_of(tokens::ACCENT));
            let dot = Element::row().width(DOT).height(DOT).radius(DOT / 2.0).bg(same(r, g, b));
            // The ring is always there, clear until its colour is the one chosen, so that no dot moves.
            let ring = if chosen { accent().base } else { fade(tokens::FG, 0.0) };
            let swatch = Element::row()
                .padding(Edges::all(2.0))
                .border(Edges::all(2.0), ring)
                .radius(DOT / 2.0 + 4.0)
                .hover(Look::bg(tokens::NEUTRAL_SOFT))
                .ring(Ring::Outline(2.0))
                .role(Role::Button)
                .label(name)
                .pressed(chosen)
                .tooltip(name, Side::Top)
                .on_press(Message::Settings(Setting::Accent(rgb)))
                .child(dot);
            dots = dots.child(swatch);
        }
        let typed = self.hex.as_ref();
        let shown = hex(settings.accent.unwrap_or(rgb_of(tokens::ACCENT)));
        let field = TextField::new("Accent colour", typed.cloned().unwrap_or(shown))
            .mono()
            .invalid(typed.is_some_and(|typed| read_hex(typed).is_none()))
            .on_input(|typed| Message::Settings(Setting::Hex(typed)))
            .on_submit(Message::Settings(Setting::TakeHex))
            .on_leave(Message::Settings(Setting::TakeHex))
            .on_cancel(Message::Settings(Setting::Forget));
        let control = Element::row()
            .align(Align::Center)
            .justify(Justify::Between)
            .gap(tokens::SPACE_MD)
            .child(dots)
            .child(Element::from(field).width(92.0));
        row("Accent", control, None)
    }

    /// The name edits are signed with. Left empty, the field shows the name they carry anyway.
    fn name(&self, settings: &Settings) -> Element<Message> {
        let shown = self.name.clone().or(settings.name.clone()).unwrap_or_default();
        let field = TextField::new("Your name", shown)
            .placeholder(self.account.as_deref().unwrap_or("Your name"))
            .on_input(|typed| Message::Settings(Setting::Name(typed)))
            .on_submit(Message::Settings(Setting::TakeName))
            .on_leave(Message::Settings(Setting::TakeName))
            .on_cancel(Message::Settings(Setting::Forget));
        row("Your name", field.into(), Some("Signs your edits in each document's history."))
    }

    /// The language of new documents: the kinds of English built in, then the system's dictionaries.
    fn language(&self, settings: &Settings) -> Element<Message> {
        let chosen = settings.language.as_deref().unwrap_or(ENGLISH[0]);
        let mut menu = Menu::new();
        for tag in offered(&self.languages, &[chosen]) {
            let pick = Message::Settings(Setting::Language(tag.to_owned()));
            let item = MenuItem::new(language_name(tag)).checked(tag.eq_ignore_ascii_case(chosen));
            menu = menu.item(item.on_select(pick));
        }
        let select = select("Language", language_name(chosen), menu, CONTROL);
        row("Language", select, Some("New documents are written and spell-checked in it."))
    }
}

/// The languages a list offers: the kinds of English that are built in, then by name those the shell has
/// dictionaries for and those in `used`.
pub(crate) fn offered<'a>(shell: &'a [String], used: &[&'a str]) -> Vec<&'a str> {
    let mut offered: Vec<&str> = ENGLISH.to_vec();
    let others = shell.iter().map(String::as_str).chain(used.iter().copied());
    offered.extend(others.filter(|tag| !ENGLISH.iter().any(|english| english.eq_ignore_ascii_case(tag))));
    offered[ENGLISH.len()..].sort_by_key(|tag| language_name(tag));
    offered.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
    offered
}

/// A select: a control that says what is chosen, and drops the list it is chosen from.
pub(crate) fn select(label: &str, chosen: String, menu: Menu<Message>, width: f32) -> Element<Message> {
    // The list is as wide as the control it drops from, as a select's is.
    let list = Element::from(menu.label(label)).min_width(width);
    let list = Popover::new(list.max_height(LANGUAGES).scroll()).max_width(WIDTH).list(HasPopup::Menu).gap(4.0);
    Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .height(tokens::CONTROL_HEIGHT)
        .padding(Edges::xy(tokens::CONTROL_PADDING - 4.0, 0.0))
        .border(Edges::all(1.0), tokens::LINE_STRONG)
        .radius(tokens::RADIUS_CONTROL)
        .bg(tokens::SURFACE)
        .hover(Look::bg(tokens::TONE_1))
        .ring(Ring::Outline(2.0))
        .role(Role::Button)
        .label(label)
        .description(chosen.clone())
        .shrink()
        .child(Element::text(chosen, TextStyle::control()).shrink().grow(1.0))
        .child(Element::icon(icon::CHEVRON_DOWN, 14.0).fg(tokens::FG_MUTED))
        .popover(list)
}

/// Light, dark, or as the system is: three buttons of which one is down.
fn appearance(settings: &Settings) -> Element<Message> {
    let choices = [("System", Appearance::System), ("Light", Appearance::Light), ("Dark", Appearance::Dark)];
    let buttons = choices.map(|(name, appearance)| {
        let button = Button::new(name).pressed(settings.appearance == appearance);
        Element::from(button.on_press(Message::Settings(Setting::Appearance(appearance)))).min_width(76.0)
    });
    row("Theme", Element::row().gap(tokens::SPACE_XS).children(buttons), None)
}

/// How wide the page may grow: three buttons of which one is down, and what the one that is down does.
fn page_width(settings: &Settings) -> Element<Message> {
    let buttons = PageWidth::ALL.map(|width| {
        let button = Button::new(width.name()).pressed(settings.page_width == width);
        Element::from(button.on_press(Message::Settings(Setting::PageWidth(width)))).min_width(76.0)
    });
    let buttons = Element::row().gap(tokens::SPACE_XS).children(buttons);
    row("Page width", buttons, Some(settings.page_width.note()))
}

/// Whether the writing stats show.
fn stats(settings: &Settings) -> Element<Message> {
    let on = !settings.hide_stats;
    switch(STATS, STATS, STATS_ARE, on, Setting::Stats(!on))
}

/// A setting that is on or off, with what it does under it. `label` is what the switch in the row `name`
/// is called, and `asks` what a press on it sends.
pub(crate) fn switch(name: &str, label: &str, about: &str, on: bool, asks: Setting) -> Element<Message> {
    let switch = Element::row()
        .align(Align::Center)
        .height(tokens::CONTROL_HEIGHT)
        .radius(tokens::RADIUS_CONTROL)
        .ring(Ring::Outline(2.0))
        .role(Role::Switch)
        .label(label)
        .description(about)
        .checked(on)
        .focusable()
        .cursor(Cursor::Pointer)
        .on_press(Message::Settings(asks))
        .child(track(on, accent().solid));
    row(name, Element::row().child(switch), Some(about))
}

/// The switch for the shell's usage reports, with what they hold under it.
fn usage(on: bool) -> Element<Message> {
    let tick = Element::row().width(TICK).height(TICK).radius(4.0).align(Align::Center).justify(Justify::Center);
    let tick = match on {
        true => tick.bg(accent().solid).child(Element::icon(icon::CHECK, 12.0).fg(tokens::ON_SOLID)),
        false => tick.border(Edges::all(1.0), tokens::LINE_STRONG),
    };
    let choice = Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .height(tokens::CONTROL_HEIGHT)
        .radius(tokens::RADIUS_CONTROL)
        .ring(Ring::Outline(2.0))
        .role(Role::CheckBox)
        .label(USAGE)
        .description(USAGE_HOLDS)
        .checked(on)
        .focusable()
        .on_press(Message::Settings(Setting::Usage(!on)))
        .child(tick.decorative())
        .child(Element::text(USAGE, TextStyle::control()).decorative());
    row("Usage", Element::row().child(choice), Some(USAGE_HOLDS))
}

/// One setting: its name, the control that sets it, and perhaps a word about what it does.
pub(crate) fn row(name: &str, control: Element<Message>, about: Option<&str>) -> Element<Message> {
    // The control names itself to assistive technology, so the name beside it is for the eye.
    let name = Element::row()
        .align(Align::Center)
        .width(NAMES)
        .height(tokens::CONTROL_HEIGHT)
        .child(Element::text(name, TextStyle::control().weight(500)))
        .decorative();
    // A line that ends in a space measures a little past the room it was wrapped to.
    let about = about.map(|about| Element::paragraph(about, quiet()).fg(tokens::FG_MUTED).shrink());
    // What is too wide for the dialog is cut short, and does not widen it.
    let set = Element::column().gap(tokens::SPACE_XS).grow(1.0).shrink().child(control).children(about);
    Element::row().align(Align::Start).gap(tokens::SPACE_LG).child(name).child(set)
}

pub(crate) fn quiet() -> TextStyle {
    TextStyle::body().size(tokens::TEXT_SM)
}

fn rgb_of(ink: Ink) -> [u8; 3] {
    [ink.light.r, ink.light.g, ink.light.b]
}

pub(crate) fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Reads a colour as people type it: six hex digits, with or without the `#`.
pub(crate) fn read_hex(typed: &str) -> Option<[u8; 3]> {
    let digits = typed.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    // A sign would parse as a number, and is no part of a colour.
    let hex = digits.len() == 6 && digits.bytes().all(|digit| digit.is_ascii_hexdigit());
    let rgb = u32::from_str_radix(digits, 16).ok().filter(|_| hex)?;
    Some([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8])
}

/// A language tag as people say it: `de-CH` is "German (Switzerland)". What the tables do not know is said
/// as it is written.
pub(crate) fn language_name(tag: &str) -> String {
    let mut parts = tag.split(['-', '_']);
    let code = parts.next().unwrap_or_default().to_ascii_lowercase();
    let Some((_, language)) = LANGUAGE_NAMES.iter().find(|(known, _)| *known == code) else { return tag.to_owned() };
    // The region is the part of two letters, after a script if there is one.
    let region = parts.find(|part| part.len() == 2).map(str::to_ascii_uppercase);
    match region {
        Some(region) => {
            let place =
                REGION_NAMES.iter().find(|(known, _)| *known == region).map_or(region.as_str(), |found| found.1);
            format!("{language} ({place})")
        }
        None => (*language).to_owned(),
    }
}

/// The languages Hunspell dictionaries are commonly installed for.
const LANGUAGE_NAMES: [(&str, &str); 48] = [
    ("af", "Afrikaans"),
    ("ar", "Arabic"),
    ("bg", "Bulgarian"),
    ("bn", "Bengali"),
    ("ca", "Catalan"),
    ("cs", "Czech"),
    ("cy", "Welsh"),
    ("da", "Danish"),
    ("de", "German"),
    ("el", "Greek"),
    ("en", "English"),
    ("eo", "Esperanto"),
    ("es", "Spanish"),
    ("et", "Estonian"),
    ("eu", "Basque"),
    ("fa", "Persian"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("ga", "Irish"),
    ("gl", "Galician"),
    ("he", "Hebrew"),
    ("hi", "Hindi"),
    ("hr", "Croatian"),
    ("hu", "Hungarian"),
    ("id", "Indonesian"),
    ("is", "Icelandic"),
    ("it", "Italian"),
    ("ko", "Korean"),
    ("la", "Latin"),
    ("lt", "Lithuanian"),
    ("lv", "Latvian"),
    ("nb", "Norwegian Bokmål"),
    ("nl", "Dutch"),
    ("nn", "Norwegian Nynorsk"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ro", "Romanian"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("sr", "Serbian"),
    ("sv", "Swedish"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
    ("xh", "Xhosa"),
    ("zu", "Zulu"),
];

/// The regions those dictionaries are for.
const REGION_NAMES: [(&str, &str); 50] = [
    ("AR", "Argentina"),
    ("AT", "Austria"),
    ("AU", "Australia"),
    ("BE", "Belgium"),
    ("BG", "Bulgaria"),
    ("BR", "Brazil"),
    ("CA", "Canada"),
    ("CH", "Switzerland"),
    ("CL", "Chile"),
    ("CO", "Colombia"),
    ("CZ", "Czechia"),
    ("DE", "Germany"),
    ("DK", "Denmark"),
    ("EE", "Estonia"),
    ("ES", "Spain"),
    ("FI", "Finland"),
    ("FR", "France"),
    ("GB", "United Kingdom"),
    ("GR", "Greece"),
    ("HR", "Croatia"),
    ("HU", "Hungary"),
    ("ID", "Indonesia"),
    ("IE", "Ireland"),
    ("IL", "Israel"),
    ("IN", "India"),
    ("IS", "Iceland"),
    ("IT", "Italy"),
    ("KR", "South Korea"),
    ("LT", "Lithuania"),
    ("LU", "Luxembourg"),
    ("LV", "Latvia"),
    ("MX", "Mexico"),
    ("NL", "Netherlands"),
    ("NO", "Norway"),
    ("NZ", "New Zealand"),
    ("PH", "Philippines"),
    ("PL", "Poland"),
    ("PT", "Portugal"),
    ("RO", "Romania"),
    ("RS", "Serbia"),
    ("RU", "Russia"),
    ("SE", "Sweden"),
    ("SI", "Slovenia"),
    ("SK", "Slovakia"),
    ("TH", "Thailand"),
    ("TR", "Türkiye"),
    ("UA", "Ukraine"),
    ("US", "United States"),
    ("VN", "Vietnam"),
    ("ZA", "South Africa"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_read_as_people_type_it() {
        let cases = [
            ("#156a4f", Some([0x15, 0x6a, 0x4f])),
            ("156A4F", Some([0x15, 0x6a, 0x4f])),
            (" #ffffff ", Some([0xff, 0xff, 0xff])),
            ("#fff", None),
            ("green", None),
            ("#156a4f00", None),
            ("+156a4", None),
            ("", None),
        ];
        for (typed, expected) in cases {
            assert_eq!(read_hex(typed), expected, "{typed:?}");
        }
    }

    #[test]
    fn a_language_is_named_as_people_say_it() {
        let cases = [
            ("en-GB", "English (United Kingdom)"),
            ("de_CH", "German (Switzerland)"),
            ("fr", "French"),
            ("sr-Latn-RS", "Serbian (Serbia)"),
            ("pt-AO", "Portuguese (AO)"),
            ("tlh", "tlh"),
        ];
        for (tag, expected) in cases {
            assert_eq!(language_name(tag), expected, "{tag}");
        }
    }

    #[test]
    fn what_is_typed_changes_nothing_until_it_is_taken() {
        let (mut dialog, mut settings) = (Dialog::default(), Settings::default());
        // Each step: what the dialog sends, and whether the shell has something new to keep.
        let steps = [
            (Setting::Show(Section::Writing), false),
            (Setting::Name(" Ben ".into()), false),
            (Setting::TakeName, true),
            (Setting::TakeName, false),
            (Setting::Hex("#156a".into()), false),
            (Setting::TakeHex, false),
            (Setting::Hex("156a4f".into()), false),
            (Setting::TakeHex, true),
            (Setting::Name("Someone else".into()), false),
            (Setting::Forget, false),
            (Setting::Appearance(Appearance::Dark), true),
            (Setting::Language("en-GB".into()), true),
            (Setting::Language("en-GB".into()), false),
            (Setting::PageWidth(PageWidth::Wide), true),
            (Setting::PageWidth(PageWidth::Wide), false),
            (Setting::Zoom(8), true),
            (Setting::Zoom(8), false),
            (Setting::Stats(false), true),
            (Setting::Stats(false), false),
            (Setting::Assistant(true), true),
            (Setting::Model(Some("claude-opus-5-6".into())), true),
            // Each service has models of its own.
            (Setting::Service(Provider::OpenAi), true),
            (Setting::Service(Provider::OpenAi), false),
            (Setting::Key(Password::new("sk-ant-1")), false),
            (Setting::Microphone(Some("desk".into())), true),
            (Setting::Microphone(Some("desk".into())), false),
            (Setting::Dictates(true), true),
            (Setting::Corrections(Corrections::Quick), true),
            (Setting::Dictation, false),
            (Setting::Close, false),
        ];
        for (step, changes) in steps {
            assert_eq!(dialog.update(step.clone(), &mut settings), changes, "{step:?}");
        }
        let expected = Settings {
            appearance: Appearance::Dark,
            accent: Some([0x15, 0x6a, 0x4f]),
            name: Some("Ben".into()),
            language: Some("en-GB".into()),
            zoom: Some(150),
            page_width: PageWidth::Wide,
            hide_stats: true,
            assistant: true,
            service: Provider::OpenAi,
            address: None,
            model: None,
            dictation: true,
            microphone: Some("desk".into()),
            corrections: Corrections::Quick,
        };
        assert_eq!(settings, expected);
    }

    #[test]
    fn the_zoom_keeps_to_its_stops_and_the_page_s_own_size_is_nothing_set() {
        // What was kept, the zoom the page shows at, and what is kept once a stop is set from there.
        let cases =
            [(None, 1.0, 5), (Some(100), 1.0, 5), (Some(150), 1.5, 8), (Some(140), 1.5, 8), (Some(9000), 4.0, 13)];
        for (kept, zoom, stop) in cases {
            let settings = Settings { zoom: kept, ..Settings::default() };
            assert_eq!((settings.zoom(), settings.zoom_stop()), (zoom, stop), "{kept:?}");
        }
        let mut settings = Settings::default();
        for (stop, kept) in [(8, Some(150)), (5, None), (99, Some(400)), (0, Some(50))] {
            settings.set_zoom_stop(stop);
            assert_eq!(settings.zoom, kept, "stop {stop}");
        }
    }

    #[test]
    fn a_zoom_widens_a_page_and_never_a_full_one() {
        // The choice, the zoom, and how wide the page shows in a window 3840 across whose paper has 604.
        let cases = [
            (PageWidth::Standard, 1.0, 604.0),
            (PageWidth::Standard, 2.5, 1510.0),
            (PageWidth::Wide, 1.0, 1200.0),
            (PageWidth::Wide, 1.5, 1800.0),
            (PageWidth::Full, 1.0, 3456.0),
            (PageWidth::Full, 3.0, 3456.0),
        ];
        for (width, zoom, across) in cases {
            assert_eq!(width.across(604.0, zoom, 3840.0), across, "{width:?} at {zoom}");
        }
    }

    #[test]
    fn clearing_a_setting_gives_it_back_to_its_default() {
        let (mut dialog, mut settings) = (Dialog::default(), Settings::default());
        settings.name = Some("Ben".into());
        settings.accent = Some([1, 2, 3]);
        dialog.update(Setting::Name("  ".into()), &mut settings);
        dialog.update(Setting::TakeName, &mut settings);
        dialog.update(Setting::Hex(hex(rgb_of(tokens::ACCENT))), &mut settings);
        dialog.update(Setting::TakeHex, &mut settings);
        assert_eq!(settings, Settings::default());
    }
}
