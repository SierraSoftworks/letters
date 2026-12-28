//! The track and knob of a switch. Whoever draws it puts it in a control that takes the press and names it.

use letters_render::Size;

use crate::element::Element;
use crate::style::{Align, Edges, Justify};
use crate::tokens::{self, Color as Ink};

const TRACK: Size = Size { width: 36.0, height: 20.0 };
const KNOB: f32 = 16.0;

/// A switch that is on or off, over `solid` while it is on.
pub(crate) fn track<M>(on: bool, solid: Ink) -> Element<M> {
    let knob = Element::row().width(KNOB).height(KNOB).radius(KNOB / 2.0).bg(tokens::ON_SOLID);
    Element::row()
        .align(Align::Center)
        .justify(if on { Justify::End } else { Justify::Start })
        .width(TRACK.width)
        .height(TRACK.height)
        .padding(Edges::xy((TRACK.height - KNOB) / 2.0, 0.0))
        .radius(TRACK.height / 2.0)
        .bg(if on { solid } else { tokens::FG_MUTED })
        .child(knob)
        .decorative()
}
