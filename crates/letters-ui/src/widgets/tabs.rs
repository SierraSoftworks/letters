//! Tabs: the parts of a dialog, one shown at a time. yewi's tabs.

use accesskit::Role;

use crate::color::fade;
use crate::element::Element;
use crate::style::{Dir, Edges, Look, Ring};
use crate::text::TextStyle;
use crate::theme::accent;
use crate::tokens;

pub struct Tabs<M> {
    label: String,
    tabs: Vec<Element<M>>,
}

impl<M> Tabs<M> {
    /// Tabs with a name for assistive technology.
    pub fn new(label: impl Into<String>) -> Self {
        Self { label: label.into(), tabs: Vec::new() }
    }

    /// A tab, whether its part is the one shown, and what a press on it sends.
    pub fn tab(mut self, said: &str, shown: bool, message: M) -> Self {
        let (ink, under) = match shown {
            true => (tokens::FG, accent().base),
            false => (tokens::FG_MUTED, fade(tokens::LINE, 0.0)),
        };
        let tab = Element::row()
            .padding(Edges::xy(tokens::SPACE_MD, tokens::SPACE_SM))
            .border(Edges::bottom(2.0), under)
            .fg(ink)
            .hover(Look::bg(tokens::NEUTRAL_SOFT))
            .ring(Ring::Outline(2.0))
            .role(Role::Tab)
            .label(said)
            .selected(shown)
            .focusable()
            .on_press(message)
            .child(Element::text(said, TextStyle::control().weight(if shown { 600 } else { 400 })));
        self.tabs.push(tab);
        self
    }
}

impl<M> From<Tabs<M>> for Element<M> {
    fn from(tabs: Tabs<M>) -> Self {
        Element::row()
            .role(Role::TabList)
            .label(tabs.label)
            .border(Edges::bottom(1.0), tokens::LINE)
            .arrows(Dir::Row)
            .one_stop()
            .children(tabs.tabs)
    }
}
