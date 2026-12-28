//! A document's password: setting one, changing it, taking it off, and typing it to open a document.
//!
//! The window only asks. The shell derives keys and rewrites the file, which takes about a second, and
//! says what the document then has with `Window::set_protected`, or why it could not with
//! `Window::refuse_password`.

use std::fmt;

use accesskit::Role;
use zeroize::Zeroize;

use crate::element::Element;
use crate::icon;
use crate::opening::Request;
use crate::style::{Align, Edges, Justify};
use crate::text::TextStyle;
use crate::tokens;
use crate::widgets::{Button, Popover, TextField};
use crate::window::Message;

const WIDTH: f32 = 440.0;
/// What the strength meter is called.
const STRENGTH: &str = "Password strength";
/// The dialog's name, whatever it asks.
pub(crate) const TITLE: &str = "Password";
const CURRENT: &str = "Current password";
const NEW: &str = "New password";
const AGAIN: &str = "Repeat password";
/// What a wrong password and a damaged file both read as.
const WRONG: &str = "That password did not open this document.";

/// A password as it was typed. It is wiped when dropped, and is not shown by `{:?}`.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Password(String);

impl Password {
    pub fn new(typed: impl Into<String>) -> Self {
        Self(typed.into())
    }

    /// The password itself, for what derives a key from it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Password {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Password(..)")
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// A document that cannot be opened until its password is typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unlock {
    /// What the document is called, as its file is.
    pub name: String,
    /// Whether the password last typed did not open it.
    pub wrong: bool,
}

/// What the Password dialog asks of the window.
#[derive(Clone, PartialEq, Eq)]
pub enum Protect {
    Show,
    Close,
    /// What the field with this name holds.
    Typed(&'static str, String),
    /// Set the new password, on a document with or without one.
    Set,
    /// Take the password off.
    Remove,
    /// Open the document that waits with the password typed.
    Unlock,
}

impl fmt::Debug for Protect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // What was typed stays out of logs.
        f.write_str(match self {
            Protect::Show => "Show",
            Protect::Close => "Close",
            Protect::Typed(..) => "Typed(..)",
            Protect::Set => "Set",
            Protect::Remove => "Remove",
            Protect::Unlock => "Unlock",
        })
    }
}

#[derive(Default)]
pub(crate) struct Protecting {
    open: bool,
    /// Whether the document has a password. `None` until a shell says: one that keeps no files never does,
    /// and its window offers no dialog.
    protected: Option<bool>,
    /// A document that waits for its password. It comes before anything else the dialog does.
    unlock: Option<Unlock>,
    current: String,
    new: String,
    again: String,
    /// Whether the shell has been asked and has not answered.
    busy: bool,
    /// Why the shell could not do what was last asked.
    refused: Option<String>,
    /// How often a document was said to wait: each prompt is a new one, and takes the keyboard.
    prompts: u32,
}

impl Protecting {
    /// Whether the shell keeps passwords, so that the dialog is offered.
    pub fn offered(&self) -> bool {
        self.protected.is_some()
    }

    /// Whether the document has a password.
    pub fn protected(&self) -> bool {
        self.protected == Some(true)
    }

    /// Puts the dialog away and wipes what was typed. A document that waits for its password keeps it out.
    pub fn close(&mut self) {
        self.wipe();
        (self.open, self.refused) = (false, None);
    }

    fn wipe(&mut self) {
        for typed in [&mut self.current, &mut self.new, &mut self.again] {
            typed.zeroize();
        }
    }

    /// Takes in whether the document has a password. It answers what was asked, so the dialog goes.
    pub fn told(&mut self, protected: Option<bool>) {
        self.protected = protected;
        if self.busy {
            self.busy = false;
            self.close();
        }
    }

    /// Takes in why what was asked could not be done.
    pub fn refuse(&mut self, why: &str) {
        (self.busy, self.refused) = (false, Some(why.to_owned()));
    }

    /// Takes in a document that waits for its password, or that none does any more.
    pub fn ask(&mut self, unlock: Option<Unlock>) {
        self.busy = false;
        self.wipe();
        self.prompts = self.prompts.wrapping_add(1);
        self.refused = unlock.as_ref().filter(|unlock| unlock.wrong).map(|_| WRONG.to_owned());
        self.unlock = unlock;
    }

    /// Does what the dialog asked.
    pub fn update(&mut self, message: Protect, requests: &mut Vec<Request>) {
        match message {
            Protect::Show => self.open = self.offered(),
            Protect::Close if self.unlock.is_some() => {
                self.ask(None);
                requests.push(Request::CancelUnlock);
            }
            Protect::Close => self.close(),
            _ if self.busy => {}
            Protect::Typed(field, typed) => {
                let held = match field {
                    CURRENT => &mut self.current,
                    NEW => &mut self.new,
                    _ => &mut self.again,
                };
                held.zeroize();
                // The last refusal goes with the next thing that is typed.
                (*held, self.refused) = (typed, None);
            }
            Protect::Unlock => {
                if self.unlock.is_some() && !self.current.is_empty() {
                    requests.push(Request::Unlock(Password::new(self.current.as_str())));
                    (self.busy, self.refused) = (true, None);
                }
            }
            Protect::Set => {
                if self.settable() {
                    let password = Some(Password::new(self.new.as_str()));
                    requests.push(Request::SetPassword { current: None, password });
                    self.busy = true;
                }
            }
            Protect::Remove => {
                if self.removable() {
                    let current = Some(Password::new(self.current.as_str()));
                    requests.push(Request::SetPassword { current, password: None });
                    self.busy = true;
                }
            }
        }
    }

    /// Whether a new password is typed twice alike.
    fn settable(&self) -> bool {
        self.unlock.is_none() && !self.new.is_empty() && self.new == self.again
    }

    fn removable(&self) -> bool {
        self.unlock.is_none() && self.protected() && !self.current.is_empty()
    }

    /// The dialog over the middle of the window, while it is open or a document waits for its password.
    pub fn view(&self) -> Option<Element<Message>> {
        let content = match &self.unlock {
            Some(unlock) => self.unlocking(unlock),
            None if self.open => self.changing(),
            None => return None,
        };
        let content = Element::column()
            .width(WIDTH)
            .gap(tokens::SPACE_LG)
            .padding(Edges { top: tokens::SPACE_LG, ..Edges::all(tokens::SPACE_XL) })
            .children(content);
        let dialog = Popover::new(content)
            .flush()
            .label(TITLE)
            .max_width(WIDTH)
            .modal()
            .open(true)
            .on_close(send(Protect::Close));
        Some(Element::row().overlay().popover(dialog))
    }

    /// The prompt for a document that waits for its password.
    fn unlocking(&self, unlock: &Unlock) -> Vec<Element<Message>> {
        let said = format!("{} is protected with a password.", unlock.name);
        let field = self.field(CURRENT, &self.current, Protect::Unlock).placeholder("Password");
        let open = Button::new("Open").primary().disabled(self.busy || self.current.is_empty());
        let foot = Element::row()
            .justify(Justify::End)
            .gap(tokens::SPACE_SM)
            .child(Button::new("Cancel").on_press(send(Protect::Close)))
            .child(open.on_press(send(Protect::Unlock)));
        let state = self.state("Opening the document.");
        let field = Element::from(field).key(("password-current", self.prompts)).takes_focus();
        vec![head("Enter password", &said), Element::column().gap(tokens::SPACE_SM).child(field).children(state), foot]
    }

    /// Setting a password, and changing or removing the one a document has.
    fn changing(&self) -> Vec<Element<Message>> {
        let protected = self.protected();
        let said = if protected {
            "This document and its history are encrypted with a password."
        } else {
            "A password encrypts this document and its history. Nobody can open it without the password, and a \
             forgotten password cannot be recovered."
        };
        let title = if protected { "Change password" } else { "Set a password" };
        let new = Element::from(self.field(NEW, &self.new, Protect::Set)).key("password-new").takes_focus();
        let again = self.field(AGAIN, &self.again, Protect::Set).invalid(self.differs());
        let differs = self.differs().then(|| {
            let said = "The two passwords are not the same.";
            Element::paragraph(said, quiet()).fg(tokens::DANGER).role(Role::Alert).label(said)
        });
        let set = Button::new(title).primary().disabled(self.busy || !self.settable()).on_press(send(Protect::Set));
        let setting = Element::column()
            .gap(tokens::SPACE_SM)
            .child(Element::text(title, TextStyle::control().weight(600)))
            .child(new)
            .child(again)
            .children(differs)
            .child(self.meter())
            .child(Element::row().justify(Justify::End).child(set));
        // Taking the password off asks for it again: the document is open, and whoever sits at it may
        // not be the one who opened it.
        let removing = protected.then(|| {
            let current = self.field(CURRENT, &self.current, Protect::Remove);
            let remove = Button::new("Remove password").disabled(self.busy || !self.removable());
            Element::column()
                .gap(tokens::SPACE_SM)
                .child(Element::text("Remove the password", TextStyle::control().weight(600)))
                .child(
                    Element::paragraph("The document is then saved without encryption.", quiet()).fg(tokens::FG_MUTED),
                )
                .child(
                    Element::row()
                        .align(Align::Center)
                        .gap(tokens::SPACE_XS)
                        .child(Element::from(current).grow(1.0))
                        .child(remove.on_press(send(Protect::Remove))),
                )
        });
        let state = self.state("Encrypting the document.");
        let mut parts = vec![head(TITLE, said), setting];
        parts.extend(removing);
        parts.extend(state);
        parts
    }

    fn field(&self, label: &'static str, value: &str, submit: Protect) -> TextField<Message> {
        TextField::new(label, value)
            .placeholder(label)
            .masked()
            .disabled(self.busy)
            .invalid(label == CURRENT && self.refused.is_some())
            .on_input(move |typed| send(Protect::Typed(label, typed)))
            .on_submit(send(submit))
    }

    /// Whether the password typed again is not the one typed first.
    fn differs(&self) -> bool {
        !self.again.is_empty() && self.new != self.again
    }

    /// How well the new password holds, under the two fields: three bars that fill and take colour as it
    /// gets stronger, and a line that says how to make it so. The bars are there before anything is
    /// typed, so that the dialog does not move as they appear.
    fn meter(&self) -> Element<Message> {
        let strength = strength(&self.new);
        let (filled, ink, name, advice) = match strength {
            None => (0, tokens::LINE_STRONG, "", "Use four or more unrelated words."),
            Some(Strength::Weak) => (1, tokens::DANGER, "Weak", "Easy to guess. Use four or more unrelated words."),
            Some(Strength::Fair) => (2, tokens::WARN, "Fair", "A few more unrelated words make it strong."),
            Some(Strength::Strong) => (3, tokens::OK, "Strong", "Hard to guess."),
        };
        let bar = |nth: usize| {
            let ink = if nth < filled { ink } else { tokens::LINE_STRONG };
            Element::row().grow(1.0).height(4.0).radius(tokens::RADIUS_FULL).bg(ink)
        };
        let bars = Element::row().gap(tokens::SPACE_XS).children((0..3).map(bar));
        let label = match name {
            "" => STRENGTH.to_owned(),
            name => format!("{STRENGTH}: {name}"),
        };
        let line = Element::row()
            .gap(tokens::SPACE_XS)
            .children((!name.is_empty()).then(|| Element::text(name, quiet().weight(600)).fg(ink)))
            .child(Element::paragraph(advice, quiet()).fg(tokens::FG_MUTED).grow(1.0));
        Element::column().gap(tokens::SPACE_XS).role(Role::Meter).label(label).child(bars).child(line)
    }

    /// The wait for the shell, or why it refused.
    fn state(&self, waiting: &str) -> Option<Element<Message>> {
        if self.busy {
            let said = Element::paragraph(waiting, quiet()).fg(tokens::FG_MUTED);
            return Some(said.role(Role::Status).label(waiting));
        }
        let why = self.refused.as_deref()?;
        Some(Element::paragraph(why, quiet()).fg(tokens::DANGER).role(Role::Alert).label(why))
    }
}

/// How well a password holds against guessing, by its length and what it is made of. It is a hint, and
/// no password is refused for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Strength {
    Weak,
    Fair,
    Strong,
}

/// `None` for nothing typed.
pub(crate) fn strength(password: &str) -> Option<Strength> {
    let length = password.chars().count();
    if length == 0 {
        return None;
    }
    let distinct = {
        let mut chars: Vec<char> = password.chars().collect();
        chars.sort_unstable();
        chars.dedup();
        chars.len()
    };
    let kinds = [char::is_lowercase, char::is_uppercase, char::is_numeric, |c: char| !c.is_alphanumeric()]
        .iter()
        .filter(|kind| password.chars().any(**kind))
        .count();
    // A long password of few distinct characters is a short one repeated.
    Some(match (length, distinct, kinds) {
        (..=9, ..) | (_, ..=5, _) => Strength::Weak,
        (20.., ..) | (14.., _, 3..) => Strength::Strong,
        _ => Strength::Fair,
    })
}

/// The mark in the bar of a document that has a password. A press opens the dialog.
pub(crate) fn mark() -> Element<Message> {
    let said = "Protected with a password";
    Element::row()
        .align(Align::Center)
        .child(Element::icon(icon::LOCK, 16.0))
        .fg(tokens::FG_MUTED)
        .role(Role::Button)
        .label(said)
        .tooltip(said, crate::widgets::Side::Bottom)
        .focusable()
        .on_press(send(Protect::Show))
}

fn head(title: &str, said: &str) -> Element<Message> {
    let head = Element::row()
        .align(Align::Center)
        .justify(Justify::Between)
        .child(Element::text(title, TextStyle::title().size(tokens::TEXT_XL)))
        .child(Button::icon_only(icon::X, "Close").subtle().small().on_press(send(Protect::Close)));
    let said = Element::paragraph(said, quiet()).fg(tokens::FG_MUTED);
    Element::column().gap(tokens::SPACE_XS).child(head).child(said)
}

fn quiet() -> TextStyle {
    TextStyle::control().size(tokens::TEXT_SM)
}

fn send(message: Protect) -> Message {
    Message::Protect(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_is_rated_by_its_length_and_what_it_is_made_of() {
        let cases = [
            ("", None),
            ("roof", Some(Strength::Weak)),
            ("Roof2026!", Some(Strength::Weak)),
            ("aaaaaaaaaaaaaaaaaaaaaaaa", Some(Strength::Weak)),
            ("roofplan2026", Some(Strength::Fair)),
            ("Roofplan-2026-March", Some(Strength::Strong)),
            ("scaffold lantern goose tuesday", Some(Strength::Strong)),
        ];
        for (password, expected) in cases {
            assert_eq!(strength(password), expected, "{password:?}");
        }
    }

    #[test]
    fn a_password_is_not_shown_when_printed() {
        let shown = format!("{:?} {:?}", Password::new("scaffold"), Protect::Typed(NEW, "scaffold".into()));
        assert!(!shown.contains("scaffold"), "{shown}");
    }
}
