//! Zoom: the control that floats over the bottom end of the page, with a button either side of a slider
//! and the zoom in percent, which goes back to the page's own size when pressed.
//!
//! It lies over the page and takes no room from it, and the page stays the pointer's wherever the control
//! is not. The zoom is one of the person's settings, so the shell keeps it like the rest.

use accesskit::Role;
use letters_editor::{Key, KeyEvent};
use letters_render::{DisplayList, Item, Rect, Size};
use std::rc::Rc;

use crate::color::resolve;
use crate::element::{Cursor, Element, Paint, Pointer};
use crate::icon;
use crate::settings::{Setting, Settings, ZOOMS};
use crate::style::{Align, Edges, Justify, Ring};
use crate::theme::accent;
use crate::tokens::{self, Scheme};
use crate::widgets::{Button, Side};
use crate::window::Message;

/// How tall the control is, and how far it keeps from the end of the page area.
const HEIGHT: f32 = 40.0;
const INSET: f32 = tokens::SPACE_XL;
/// The slider's room, the thickness of its track and the radius of its thumb.
const SLIDER: Size = Size { width: 132.0, height: tokens::CONTROL_HEIGHT_SM };
const TRACK: f32 = 4.0;
const THUMB: f32 = 7.0;
/// The room the percent has, so that the control keeps its width from "50%" to "400%".
const PERCENT: f32 = 56.0;
/// The stop of the page's own size.
const OWN: usize = 5;

/// What the control takes of the height at the foot of the page area, for what else is said there.
pub(crate) const CLEAR: f32 = HEIGHT + tokens::SPACE_SM;

/// How wide the control is.
const WIDTH: f32 = SLIDER.width + PERCENT + 1.0 + 2.0 * tokens::CONTROL_HEIGHT_SM + 6.0 * tokens::SPACE_XS + 2.0;

/// Whether the control leaves room for something this wide in the middle of the foot of a page area.
pub(crate) fn clears(room: f32, middle: f32) -> bool {
    (room - middle) / 2.0 >= INSET + WIDTH + tokens::SPACE_SM
}

/// A step of the zoom, as a command or a key asks for one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Out,
    In,
    /// Back to the page's own size.
    Own,
}

impl Step {
    /// The stop the step leads to from where `settings` has the zoom. `None` where it leads nowhere.
    pub fn from(self, settings: &Settings) -> Option<usize> {
        let stop = settings.zoom_stop();
        let to = match self {
            Step::Out => stop.checked_sub(1)?,
            Step::In => stop + 1,
            Step::Own => OWN,
        };
        Some(to).filter(|to| *to != stop && *to < ZOOMS.len())
    }
}

/// The slider: a track filled as far as its thumb.
struct Slider {
    /// How far along the thumb is, from 0 to 1.
    along: f32,
}

impl Paint for Slider {
    fn paint(&self, rect: Rect, _visible: Rect, scheme: Scheme, out: &mut DisplayList) {
        let (left, run) = (rect.x + THUMB, rect.width - 2.0 * THUMB);
        let (middle, thumb) = (rect.y + rect.height / 2.0, left + run * self.along);
        let track = |from: f32, to: f32| Rect::new(from, middle - TRACK / 2.0, to - from, TRACK);
        let fill = resolve(accent().solid, scheme, 1.0);
        let rest = resolve(tokens::LINE_STRONG, scheme, 1.0);
        out.push(Item::Fill { rect: track(rect.x, rect.x + rect.width), color: rest, radius: TRACK / 2.0 });
        out.push(Item::Fill { rect: track(rect.x, thumb), color: fill, radius: TRACK / 2.0 });
        let thumb = Rect::new(thumb - THUMB, middle - THUMB, 2.0 * THUMB, 2.0 * THUMB);
        out.push(Item::Fill { rect: thumb, color: fill, radius: THUMB });
    }
}

/// The stop a press at `x` along the slider's room is nearest to, where `x` runs from 0 to 1.
fn stop_at(x: f32) -> usize {
    let along = ((x * SLIDER.width - THUMB) / (SLIDER.width - 2.0 * THUMB)).clamp(0.0, 1.0);
    (along * (ZOOMS.len() - 1) as f32).round() as usize
}

/// The stop a key takes the slider to from `stop`, if it is one of the slider's.
fn stop_for(key: &KeyEvent, stop: usize) -> Option<usize> {
    let last = ZOOMS.len() - 1;
    match key.key {
        Key::Left | Key::Down => Some(stop.saturating_sub(1)),
        Key::Right | Key::Up => Some((stop + 1).min(last)),
        Key::Home => Some(0),
        Key::End => Some(last),
        _ => None,
    }
}

/// The control over the bottom end of a page area of this size, as an overlay: it goes among the children
/// of what fills the area, after the page. `keys` are the keys that zoom out, zoom in and go back to the
/// page's own size, as menus write them. `folded` it is the percent alone, where something else needs the room.
pub(crate) fn control(settings: &Settings, room: Size, keys: [Option<String>; 3], folded: bool) -> Element<Message> {
    let stop = settings.zoom_stop();
    let to = |stop: usize| Message::Settings(Setting::Zoom(stop));
    let percent = format!("{}%", ZOOMS[stop]);
    let hint = |does: &str, key: &Option<String>| match key {
        Some(key) => format!("{does} ({key})"),
        None => does.to_owned(),
    };
    let [out_key, in_key, own_key] = &keys;
    let step = |icon, name: &str, to_stop: Option<usize>, key: &Option<String>| {
        let button = Button::icon_only(icon, name).subtle().small().disabled(to_stop.is_none());
        let button = match to_stop {
            Some(stop) => button.on_press(to(stop)),
            None => button,
        };
        Element::from(button).tooltip(hint(name, key), Side::Top)
    };
    let slider = Element::canvas(Rc::new(Slider { along: stop as f32 / (ZOOMS.len() - 1) as f32 }))
        .width(SLIDER.width)
        .height(SLIDER.height)
        // A field of the window, which says its zoom itself. Tab and the arrow keys reach it, and a press
        // on it leaves the caret in the document.
        .field(percent.clone())
        .passive()
        .focusable()
        .radius(tokens::RADIUS_CONTROL)
        .ring(Ring::Outline(0.0))
        .role(Role::Slider)
        .label("Zoom")
        .cursor(Cursor::Pointer)
        .spread()
        .on_pointer(move |event| match event {
            Pointer::Down { at, .. } | Pointer::Drag { at } => Some(stop_at(at.x)).filter(|to| *to != stop).map(to),
            _ => None,
        })
        .on_key(move |key| stop_for(key, stop).map(to));
    let own = Button::new(percent).subtle().small().on_press(to(OWN));
    let own = Element::from(own).min_width(PERCENT).tooltip(hint("Reset to 100%", own_key), Side::Top);
    let line = Element::row().width(1.0).height(HEIGHT / 2.0).bg(tokens::LINE);
    let control = Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_XS)
        .height(HEIGHT)
        .padding(Edges::xy(tokens::SPACE_XS, 0.0))
        .bg(tokens::SURFACE_RAISED)
        .fg(tokens::FG)
        .border(Edges::all(1.0), tokens::CARD_LINE)
        .radius(tokens::RADIUS_CARD)
        .shadow(tokens::SHADOW_OVERLAY)
        .role(Role::Group)
        .label("Zoom");
    let control = match folded {
        true => control,
        false => control
            .child(step(icon::MINUS, "Zoom out", Step::Out.from(settings), out_key))
            .child(slider)
            .child(step(icon::PLUS, "Zoom in", Step::In.from(settings), in_key))
            .child(line),
    };
    let control = control.child(own);
    Element::column()
        .overlay()
        .hollow()
        .width(room.width)
        .height(room.height)
        .padding(Edges::all(INSET))
        .align(Align::End)
        .justify(Justify::End)
        .child(control)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_s_own_size_is_a_stop() {
        assert_eq!(ZOOMS[OWN], 100);
    }

    #[test]
    fn a_press_along_the_slider_finds_the_nearest_stop() {
        let last = ZOOMS.len() - 1;
        // How far along the slider's room, and the stop there.
        let cases = [(0.0, 0), (0.02, 0), (0.5, last / 2 + 1), (0.98, last), (1.0, last), (-3.0, 0), (7.0, last)];
        for (x, stop) in cases {
            assert_eq!(stop_at(x), stop, "at {x}");
        }
        // Each stop is found where its thumb is drawn.
        for stop in 0..=last {
            let thumb = THUMB + (SLIDER.width - 2.0 * THUMB) * stop as f32 / last as f32;
            assert_eq!(stop_at(thumb / SLIDER.width), stop);
        }
    }
}
