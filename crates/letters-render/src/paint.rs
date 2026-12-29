//! Turns display list items into draw calls.
//!
//! Vello's CPU and GPU contexts have the same drawing methods but no common trait, so [`Canvas`] is that
//! trait and [`forward_canvas`] implements most of it for either.

use std::collections::HashMap;

use skrifa::bitmap::{BitmapData, BitmapFormat, Origin};
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::TableProvider;
use skrifa::{GlyphId, MetadataProvider};

use vello_cpu::kurbo::{Affine, BezPath, Cap, Diagonal2, Join, Rect as KRect, RoundedRect, Shape, Stroke, Vec2};
use vello_cpu::peniko::{Blob, Fill, FontData, ImageSampler};
use vello_cpu::{Glyph as RunGlyph, ImageSource, PaintType, color};

use crate::{Color, DisplayList, Font, FontBytes, Item, PathEl, Point, Rect};

/// How far a curve may stray from its true shape, in physical pixels.
const TOLERANCE: f64 = 0.05;
/// The outline growth per side of synthetic bold, as a share of the font size.
pub(crate) const EMBOLDEN: f64 = 1.0 / 48.0;

/// One run of glyphs, in the terms the glyph builders take.
pub(crate) struct Run<'a> {
    pub font: &'a FontData,
    pub coords: &'a [i16],
    pub size: f32,
    pub skew: Option<Affine>,
    pub embolden: Option<Diagonal2>,
}

pub(crate) trait Canvas {
    fn set_transform(&mut self, transform: Affine);
    fn set_paint(&mut self, paint: PaintType);
    fn set_paint_transform(&mut self, transform: Affine);
    fn set_fill_rule(&mut self, rule: Fill);
    fn fill_rect(&mut self, rect: &KRect);
    fn fill_path(&mut self, path: &BezPath);
    fn stroke_path(&mut self, path: &BezPath, stroke: Stroke);
    fn fill_blurred_rounded_rect(&mut self, rect: &KRect, radius: f32, std_dev: f32);
    /// The part of that blur that is inside `within`, a path filled by the fill rule that is set.
    fn fill_blurred_rounded_rect_in(&mut self, within: &BezPath, rect: &KRect, radius: f32, std_dev: f32);
    fn push_clip_rect(&mut self, rect: &KRect);
    fn push_clip_path(&mut self, path: &BezPath);
    fn pop_clip(&mut self);
    fn fill_glyphs(&mut self, run: &Run<'_>, glyphs: impl Iterator<Item = RunGlyph> + Clone);
    /// The pixels of an asset and their size, or `None` while it is not decoded.
    fn image(&mut self, asset: &str) -> Option<(ImageSource, f64, f64)>;
    /// Whether a glyph that is a picture must be drawn through [`Canvas::picture`] and kept from
    /// [`Canvas::fill_glyphs`]: Vello's GPU context panics on a picture it is handed as pixels.
    fn takes_pictures(&self) -> bool {
        false
    }
    /// The pixels of a glyph's picture and their size, or `None` if it cannot be shown.
    fn picture(&mut self, _of: Picture, _png: &[u8]) -> Option<(ImageSource, f64, f64)> {
        None
    }
}

/// Which picture of a glyph: the face by its id, the glyph, and the size it was made for.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Picture {
    pub face: u64,
    pub glyph: u32,
    pub ppem: u32,
}

/// Implements the drawing methods of [`Canvas`] for a struct holding a Vello context and its resources.
macro_rules! forward_canvas {
    ($ctx:ident, $resources:ident) => {
        fn set_transform(&mut self, transform: vello_cpu::kurbo::Affine) {
            self.$ctx.set_transform(transform);
        }
        fn set_paint(&mut self, paint: vello_cpu::PaintType) {
            self.$ctx.set_paint(paint);
        }
        fn set_paint_transform(&mut self, transform: vello_cpu::kurbo::Affine) {
            self.$ctx.set_paint_transform(transform);
        }
        fn set_fill_rule(&mut self, rule: vello_cpu::peniko::Fill) {
            self.$ctx.set_fill_rule(rule);
        }
        fn fill_rect(&mut self, rect: &vello_cpu::kurbo::Rect) {
            self.$ctx.fill_rect(rect);
        }
        fn fill_path(&mut self, path: &vello_cpu::kurbo::BezPath) {
            self.$ctx.fill_path(path);
        }
        fn stroke_path(&mut self, path: &vello_cpu::kurbo::BezPath, stroke: vello_cpu::kurbo::Stroke) {
            self.$ctx.set_stroke(stroke);
            self.$ctx.stroke_path(path);
        }
        fn fill_blurred_rounded_rect(&mut self, rect: &vello_cpu::kurbo::Rect, radius: f32, std_dev: f32) {
            self.$ctx.fill_blurred_rounded_rect(rect, radius, std_dev);
        }
        fn fill_blurred_rounded_rect_in(
            &mut self,
            within: &vello_cpu::kurbo::BezPath,
            rect: &vello_cpu::kurbo::Rect,
            radius: f32,
            std_dev: f32,
        ) {
            self.$ctx.fill_blurred_rounded_rect_in(within, rect, radius, std_dev, false);
        }
        fn push_clip_rect(&mut self, rect: &vello_cpu::kurbo::Rect) {
            self.$ctx.push_clip_rect(rect);
        }
        fn push_clip_path(&mut self, path: &vello_cpu::kurbo::BezPath) {
            self.$ctx.push_clip_path(path);
        }
        fn pop_clip(&mut self) {
            self.$ctx.pop_clip();
        }
        fn fill_glyphs(&mut self, run: &crate::paint::Run<'_>, glyphs: impl Iterator<Item = vello_cpu::Glyph> + Clone) {
            let mut builder = self
                .$ctx
                .glyph_run(self.$resources, run.font)
                .font_size(run.size)
                .normalized_coords(bytemuck::cast_slice(run.coords));
            if let Some(skew) = run.skew {
                builder = builder.glyph_transform(skew);
            }
            if let Some(amount) = run.embolden {
                builder = builder.font_embolden(glifo::FontEmbolden::new(amount));
            }
            // A glyph the font cannot draw is skipped, and the rest of the run still shows.
            let _ = builder.fill_glyphs(glyphs);
        }
    };
}
pub(crate) use forward_canvas;

/// The Vello font handles for the fonts of a display list.
///
/// Vello keys its glyph caches on a handle's identity, so each font keeps one handle for as long as
/// anything else still holds its data.
#[derive(Default)]
pub(crate) struct FontCache {
    faces: HashMap<(usize, u32), Face>,
}

pub(crate) struct Face {
    /// Keeps the address the face is keyed by from being reused.
    data: FontBytes,
    /// `None` if the data is not a font: Vello panics on one.
    handle: Option<FontData>,
    /// Unique to this face for the life of the process, unlike its address.
    pub id: u64,
    /// The box that holds every glyph, in ems with y up: left, bottom, right, top.
    pub glyph_box: [f32; 4],
    /// Whether some glyphs are pictures and not outlines, as in most emoji faces.
    pictures: bool,
}

impl FontCache {
    pub fn face(&mut self, font: &Font) -> &Face {
        let key = (font.data.as_ptr() as usize, font.index);
        self.faces.entry(key).or_insert_with(|| {
            let blob = Blob::new(font.data.shared());
            let id = blob.id();
            let face = skrifa::FontRef::from_index(&font.data, font.index);
            let head = face.as_ref().map(|face| face.head());
            let glyph_box = match &head {
                Ok(Ok(head)) => {
                    let em = f32::from(head.units_per_em().max(1));
                    let outlines =
                        [head.x_min(), head.y_min(), head.x_max(), head.y_max()].map(|unit| f32::from(unit) / em);
                    let colour = face.as_ref().ok().and_then(|face| colour_reach(face, em));
                    colour.map_or(outlines, |colour| joined(outlines, colour))
                }
                // A face with no header still draws, so assume a generous box.
                _ => [-1.0, -1.0, 2.0, 2.0],
            };
            let handle = head.is_ok().then(|| FontData::new(blob, font.index));
            let pictures = face.as_ref().is_ok_and(|face| face.bitmap_strikes().format().is_some());
            Face { data: font.data.clone(), handle, id, glyph_box, pictures }
        })
    }

    /// Forgets fonts nothing else uses any more. A handle holds a second reference.
    pub fn trim(&mut self) {
        self.faces.retain(|_, face| face.data.holders() > 1 + usize::from(face.handle.is_some()));
    }
}

/// The box that holds two boxes, each as left, bottom, right, top.
fn joined(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]
}

/// How far a face's colour glyphs reach, in ems with y up: left, bottom, right, top. An emoji's picture is
/// not an outline, so the header's box does not hold it. `None` for a face with no colour glyphs.
fn colour_reach(face: &skrifa::FontRef<'_>, em: f32) -> Option<[f32; 4]> {
    let glyphs = u32::from(face.maxp().ok()?.num_glyphs());
    let mut reach: Option<[f32; 4]> = None;
    let mut hold = |sides: [f32; 4]| {
        if sides.iter().all(|side| side.is_finite()) {
            reach = Some(reach.map_or(sides, |reach| joined(reach, sides)));
        }
    };
    let strikes = face.bitmap_strikes();
    let sbix = strikes.format() == Some(BitmapFormat::Sbix);
    for strike in strikes.iter() {
        for glyph in (0..glyphs).filter_map(|id| strike.get(GlyphId::new(id))) {
            let (wide, tall) = (glyph.width as f32 / glyph.ppem_x, glyph.height as f32 / glyph.ppem_y);
            let left = glyph.inner_bearing_x / glyph.ppem_x;
            let top = glyph.inner_bearing_y / glyph.ppem_y
                + if glyph.placement_origin == Origin::BottomLeft { tall } else { 0.0 };
            let (aside, above) = (glyph.bearing_x / em, glyph.bearing_y / em);
            hold([left + aside, top + above - tall, left + aside + wide, top + above]);
            if sbix {
                // Apple's emoji face is drawn an eighth of an em lower than it says, and without its bearings.
                hold([left, top - tall - 0.125, left + wide, top - 0.125]);
            }
        }
    }
    if face.colr().is_ok() {
        let painted = face.color_glyphs();
        let clips = (0..glyphs).filter_map(|id| painted.get(GlyphId::new(id)));
        for clip in clips.filter_map(|glyph| glyph.bounding_box(LocationRef::default(), Size::unscaled())) {
            hold([clip.x_min, clip.y_min, clip.x_max, clip.y_max].map(|unit| unit / em));
        }
    }
    reach
}

/// Which part of a display list to draw, and how large.
pub(crate) struct View<'a> {
    /// Physical pixels per logical pixel.
    pub scale: f64,
    /// Whether the item at an index can show at all. Clips are kept whatever this says.
    pub shows: &'a dyn Fn(usize) -> bool,
    /// The parts of the frame being painted, in logical pixels, when that is not all of it. Each reaches
    /// past what is kept of it, so that its edge lies on nothing kept. They may overlap.
    pub within: Option<&'a [KRect]>,
}

/// The display scale to draw at: `scale`, or 1 when it is not usable.
pub(crate) fn usable_scale(scale: f32) -> f32 {
    if scale.is_finite() && scale > 0.0 { scale } else { 1.0 }
}

/// Draws the part of `list` that `view` selects on `canvas`.
pub(crate) fn paint(canvas: &mut impl Canvas, fonts: &mut FontCache, list: &DisplayList, view: &View<'_>) {
    let tolerance = TOLERANCE / view.scale;
    let base = Affine::scale(view.scale);
    canvas.set_transform(base);
    canvas.set_paint_transform(Affine::IDENTITY);
    canvas.set_fill_rule(Fill::NonZero);

    let mut clips = 0_usize;
    for (index, item) in list.items.iter().enumerate() {
        if !matches!(item, Item::PushClip { .. } | Item::PopClip) && !(view.shows)(index) {
            continue;
        }
        match item {
            Item::Fill { rect, color, radius } => {
                let Some(shape) = rounded(rect, *radius) else { continue };
                canvas.set_paint(solid(*color));
                fill(canvas, &shape, tolerance);
            }
            Item::Stroke { rect, color, width, radius } => {
                let (Some(outer), true) = (rounded(rect, *radius), *width > 0.0) else { continue };
                canvas.set_paint(solid(*color));
                let inset =
                    Rect::new(rect.x + width, rect.y + width, rect.width - 2.0 * width, rect.height - 2.0 * width);
                match rounded(&inset, radius - width) {
                    // The band between the edge and the edge moved in by the width.
                    Some(inner) => {
                        let mut ring = outer.to_path(tolerance);
                        ring.extend(inner.path_elements(tolerance));
                        canvas.set_fill_rule(Fill::EvenOdd);
                        canvas.fill_path(&ring);
                        canvas.set_fill_rule(Fill::NonZero);
                    }
                    None => fill(canvas, &outer, tolerance),
                }
            }
            Item::Shadow { rect, color, blur, offset, radius } => {
                let moved = Rect::new(rect.x + offset.x, rect.y + offset.y, rect.width, rect.height);
                let (Some(shape), true) = (rounded(&moved, *radius), blur.is_finite()) else { continue };
                canvas.set_paint(solid(*color));
                let radius = shape.radii().top_left as f32;
                let deviation = blur.max(0.0) / 2.0;
                match view.within {
                    None => canvas.fill_blurred_rounded_rect(&shape.rect(), radius, deviation),
                    // A blur is worked out for each pixel it is asked for, which costs several times what
                    // any other pixel does. So it is asked for no further than the parts being painted reach
                    // into it: in one rectangle, since an edge between two would be drawn as an edge.
                    // Vello stops a blur at two and a half deviations.
                    Some(parts) => {
                        // As Vello works it out, so that the edge of the whole blur falls where it does there.
                        let reach = f64::from(2.5 * deviation);
                        let whole = shape.rect().inflate(reach, reach);
                        let held = parts.iter().map(|part| part.intersect(whole)).filter(|part| !part.is_zero_area());
                        if let Some(asked) = held.reduce(|all, part| all.union(part)) {
                            canvas.fill_blurred_rounded_rect_in(
                                &asked.to_path(tolerance),
                                &shape.rect(),
                                radius,
                                deviation,
                            );
                        }
                    }
                }
            }
            Item::Glyphs { origin, font, size, color, skew, embolden, glyphs, .. } => {
                if !(origin.x.is_finite() && origin.y.is_finite() && size.is_finite() && *size > 0.0) {
                    continue;
                }
                let face = fonts.face(font);
                let Some(handle) = &face.handle else { continue };
                canvas.set_paint(solid(*color));
                let run = Run {
                    font: handle,
                    coords: &font.coords,
                    size: *size,
                    // With y down, a lean to the right moves what is above the baseline the positive way.
                    skew: (skew.is_finite() && *skew != 0.0)
                        .then(|| Affine::skew(-f64::from(skew.to_radians().tan()), 0.0)),
                    embolden: embolden
                        .then(|| Diagonal2::new(f64::from(*size) * EMBOLDEN, f64::from(*size) * EMBOLDEN)),
                };
                let placed = glyphs
                    .iter()
                    .filter(|glyph| glyph.x.is_finite() && glyph.y.is_finite())
                    .map(|glyph| RunGlyph { id: glyph.id, x: origin.x + glyph.x, y: origin.y + glyph.y });
                if face.pictures && canvas.takes_pictures() {
                    let outlines = fill_pictures(canvas, font, face.id, &run, placed, base, view.scale);
                    canvas.set_paint(solid(*color));
                    canvas.fill_glyphs(&run, outlines.into_iter());
                } else {
                    canvas.fill_glyphs(&run, placed);
                }
            }
            Item::Path { origin, scale, path, color, stroke } => {
                if !(origin.x.is_finite() && origin.y.is_finite() && scale.is_finite() && *scale > 0.0) {
                    continue;
                }
                let Some(shape) = bez_path(path) else { continue };
                canvas.set_paint(solid(*color));
                canvas.set_transform(
                    base * Affine::translate(point(*origin).to_vec2()) * Affine::scale(f64::from(*scale)),
                );
                match stroke {
                    None => {
                        canvas.set_fill_rule(Fill::EvenOdd);
                        canvas.fill_path(&shape);
                        canvas.set_fill_rule(Fill::NonZero);
                    }
                    Some(width) if width.is_finite() && *width > 0.0 => {
                        let style = Stroke::new(f64::from(*width)).with_caps(Cap::Round).with_join(Join::Round);
                        canvas.stroke_path(&shape, style);
                    }
                    Some(_) => {}
                }
                canvas.set_transform(base);
            }
            Item::Image { rect, asset } => {
                let Some(area) = rounded(rect, 0.0).map(|shape| shape.rect()) else { continue };
                let Some((source, width, height)) = canvas.image(asset) else { continue };
                canvas
                    .set_paint(PaintType::Image(vello_cpu::Image { image: source, sampler: ImageSampler::default() }));
                canvas.set_paint_transform(
                    Affine::translate((area.x0, area.y0))
                        * Affine::scale_non_uniform(area.width() / width, area.height() / height),
                );
                canvas.fill_rect(&area);
                canvas.set_paint_transform(Affine::IDENTITY);
            }
            Item::PushClip { rect, radius } => {
                clips += 1;
                match rounded(rect, *radius) {
                    Some(shape) if shape.radii().top_left > 0.0 => canvas.push_clip_path(&shape.to_path(tolerance)),
                    Some(shape) => canvas.push_clip_rect(&shape.rect()),
                    // An empty clip still clips, and keeps its pop matched.
                    None => canvas.push_clip_rect(&KRect::ZERO),
                }
            }
            // A pop with nothing pushed is ignored.
            Item::PopClip if clips > 0 => {
                clips -= 1;
                canvas.pop_clip();
            }
            Item::PopClip | Item::Open { .. } | Item::Close => {}
        }
    }
    for _ in 0..clips {
        canvas.pop_clip();
    }
}

/// Draws the glyphs of a run that are pictures, placed as Vello's glyph renderer places them, and gives back
/// the others. A picture that cannot be shown is left out.
fn fill_pictures(
    canvas: &mut impl Canvas,
    font: &Font,
    face_id: u64,
    run: &Run<'_>,
    glyphs: impl Iterator<Item = RunGlyph>,
    base: Affine,
    scale: f64,
) -> Vec<RunGlyph> {
    let Ok(face) = skrifa::FontRef::from_index(&font.data, font.index) else { return glyphs.collect() };
    let (strikes, painted) = (face.bitmap_strikes(), face.color_glyphs());
    let apple = strikes.format() == Some(BitmapFormat::Sbix)
        && face
            .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
            .any(|name| name.chars().eq("AppleColorEmoji".chars()));
    let em = face.head().map_or(1000.0, |head| f32::from(head.units_per_em().max(1)));
    let on_screen = Size::new(run.size * scale as f32);

    let mut outlines = Vec::new();
    for glyph in glyphs {
        let id = GlyphId::new(glyph.id);
        // Painted layers come before a picture, as in Vello.
        let strike = if painted.get(id).is_some() { None } else { strikes.glyph_for_size(on_screen, id) };
        let Some(strike) = strike else {
            outlines.push(glyph);
            continue;
        };
        let BitmapData::Png(png) = strike.data else {
            // Vello does not draw these as pictures either.
            outlines.push(glyph);
            continue;
        };
        let of = Picture { face: face_id, glyph: glyph.id, ppem: strike.ppem_x.to_bits() };
        let Some((source, width, height)) = canvas.picture(of, png) else { continue };
        let (wide, tall) = (run.size / strike.ppem_x, run.size / strike.ppem_y);
        if !(wide.is_finite() && tall.is_finite() && wide > 0.0 && tall > 0.0) {
            continue;
        }
        let outer = if apple {
            // Apple's emoji face is drawn an eighth of an em lower than it says, and without its bearings.
            Vec2::new(0.0, f64::from(run.size) / 8.0)
        } else {
            let units = run.size / em;
            Vec2::new(f64::from(strike.bearing_x * units), -f64::from(strike.bearing_y * units))
        };
        let inner = Vec2::new(strike.inner_bearing_x.into(), (-strike.inner_bearing_y).into());
        let from_top = if strike.placement_origin == Origin::BottomLeft { Vec2::new(0.0, -height) } else { Vec2::ZERO };
        canvas.set_transform(
            base * Affine::translate((f64::from(glyph.x), f64::from(glyph.y)))
                * run.skew.unwrap_or(Affine::IDENTITY)
                * Affine::translate(outer)
                * Affine::scale_non_uniform(wide.into(), tall.into())
                * Affine::translate(inner + from_top),
        );
        canvas.set_paint(PaintType::Image(vello_cpu::Image { image: source, sampler: ImageSampler::default() }));
        canvas.fill_rect(&KRect::new(0.0, 0.0, width, height));
    }
    canvas.set_transform(base);
    outlines
}

fn fill(canvas: &mut impl Canvas, shape: &RoundedRect, tolerance: f64) {
    if shape.radii().top_left > 0.0 {
        canvas.fill_path(&shape.to_path(tolerance));
    } else {
        canvas.fill_rect(&shape.rect());
    }
}

/// A rectangle with its corner radius clamped to fit, or `None` if it has no area or is not finite.
pub(crate) fn rounded(rect: &Rect, radius: f32) -> Option<RoundedRect> {
    let finite = [rect.x, rect.y, rect.width, rect.height].iter().all(|value| value.is_finite());
    if !finite || rect.width <= 0.0 || rect.height <= 0.0 {
        return None;
    }
    let (x, y) = (f64::from(rect.x), f64::from(rect.y));
    let radius = if radius.is_finite() { f64::from(radius.max(0.0)) } else { 0.0 };
    Some(RoundedRect::new(x, y, x + f64::from(rect.width), y + f64::from(rect.height), radius))
}

/// A path in Vello's terms, or `None` if it is empty or any of its points is not finite.
pub(crate) fn bez_path(path: &[PathEl]) -> Option<BezPath> {
    let mut out = BezPath::with_capacity(path.len());
    // A segment before the first move would have nowhere to start from.
    let mut started = false;
    for element in path {
        match *element {
            PathEl::MoveTo(to) => out.move_to(point(to)),
            _ if !started => return None,
            PathEl::LineTo(to) => out.line_to(point(to)),
            PathEl::QuadTo(control, to) => out.quad_to(point(control), point(to)),
            PathEl::CurveTo(first, second, to) => out.curve_to(point(first), point(second), point(to)),
            PathEl::Close => out.close_path(),
        }
        started = true;
    }
    (started && out.is_finite()).then_some(out)
}

fn point(point: Point) -> vello_cpu::kurbo::Point {
    vello_cpu::kurbo::Point::new(f64::from(point.x), f64::from(point.y))
}

fn solid(color: Color) -> PaintType {
    PaintType::Solid(color::AlphaColor::from_rgba8(color.r, color.g, color.b, color.a))
}
