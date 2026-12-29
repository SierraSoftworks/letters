//! Draws the SVG an assistant writes, so that the document holds a picture that every reader can show.
//!
//! The SVG comes from a model that has read the document, so it is held to shapes and text: nothing in it can
//! reach a file or an address, or ask for more work than a drawing takes.

use std::io::Cursor;

use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use letters_render::Font;
use resvg::tiny_skia::{Color, Pixmap, Transform};
use resvg::usvg::roxmltree::{self, Document};
use resvg::usvg::{self, FontData, FontFamily, FontKey, FontResolver, FontStyle, ImageHrefResolver};
use skrifa::{FontRef, MetadataProvider};

/// The widest and the highest a drawing is shown, in CSS pixels: the page's column, and most of a page.
pub const WIDEST: f32 = 640.0;
pub const HIGHEST: f32 = 800.0;
/// How many pixels it has for each of those.
pub const SCALE: f32 = 2.0;

/// The most an SVG may hold, in bytes and in elements.
const LONGEST: usize = 200 << 10;
const ELEMENTS: usize = 3_000;

/// What a drawing is made of. What is left out can repeat its content, run, or bring something else in.
const DRAWN: [&str; 20] = [
    "svg",
    "g",
    "defs",
    "title",
    "desc",
    "style",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "text",
    "tspan",
    "marker",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
];

/// Faces that can draw a text, for the characters no bundled font has.
pub type Lend<'a> = dyn Fn(&str) -> Vec<Font> + Send + Sync + 'a;

/// Draws `svg` on a white ground, as a PNG. Says what is wrong with it in words for the model.
pub fn draw(svg: &str, lend: &Lend) -> Result<Vec<u8>, String> {
    if svg.len() > LONGEST {
        return Err("This SVG is too long. Draw something simpler.".into());
    }
    // An SVG that declares entities is not read at all: they are how a short one becomes endless.
    let read = Document::parse(svg.trim()).map_err(|error| format!("This is not SVG: {error}"))?;
    let elements = || read.descendants().filter(roxmltree::Node::is_element);
    if elements().count() > ELEMENTS {
        return Err("This drawing has too many elements. Draw something simpler.".into());
    }
    if let Some(other) = elements().map(|element| element.tag_name().name()).find(|name| !DRAWN.contains(name)) {
        return Err(format!("A drawing cannot have a <{other}>. It can have: {}.", DRAWN.join(", ")));
    }

    let mut faces = Faces(letters_fonts::bundled());
    let text: String = read.descendants().filter(roxmltree::Node::is_text).filter_map(|node| node.text()).collect();
    let lacking: String = text.chars().filter(|&c| !c.is_whitespace() && faces.with(c, &[]).is_none()).collect();
    if !lacking.is_empty() {
        faces.0.extend(lend(&lacking));
        let lacking: String = lacking.chars().filter(|&c| faces.with(c, &[]).is_none()).collect();
        if !lacking.is_empty() {
            return Err(format!("There is no font for these characters, so leave them out: {lacking}"));
        }
    }

    let options = usvg::Options { font_family: letters_fonts::SANS.into(), ..usvg::Options::default() };
    let nothing =
        ImageHrefResolver { resolve_data: Box::new(|_, _, _, _| None), resolve_string: Box::new(|_, _, _| None) };
    let resolvers = usvg::Resolvers { image_href: nothing, font: &faces };
    let tree = usvg::Tree::from_xmltree(&read, &options, &resolvers)
        .map_err(|error| format!("This SVG cannot be drawn: {error}"))?;

    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = SCALE * (WIDEST / width).min(HIGHEST / height).min(1.0);
    let side = |long: f32| (long * scale).round().max(1.0) as u32;
    let mut drawn = Pixmap::new(side(width), side(height)).ok_or("This drawing has no size.")?;
    drawn.fill(Color::WHITE);
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut drawn.as_mut());

    // On a white ground nothing is see-through, so the colours are as they are stored.
    let mut png = Cursor::new(Vec::new());
    PngEncoder::new(&mut png)
        .write_image(drawn.data(), drawn.width(), drawn.height(), ExtendedColorType::Rgba8)
        .map_err(|_| "This drawing could not be kept.")?;
    Ok(png.into_inner())
}

/// The bundled faces, in the order of [`letters_fonts::FILES`], and those the shell lent.
struct Faces(Vec<Font>);

impl Faces {
    /// The first face that has `c` and is not one of `used`.
    fn with(&self, c: char, used: &[FontKey]) -> Option<FontKey> {
        let has =
            |font: &Font| FontRef::from_index(&font.data, font.index).is_ok_and(|font| font.charmap().map(c).is_some());
        let mut faces = (0..).map(FontKey).zip(&self.0);
        faces.find(|(key, font)| !used.contains(key) && has(font)).map(|(key, _)| key)
    }
}

impl FontResolver for Faces {
    fn select_font(&self, font: &usvg::Font) -> Option<FontKey> {
        let slanted = u64::from(font.style() != FontStyle::Normal);
        let face = font.families().iter().find_map(|family| match family {
            FontFamily::Monospace => Some(2),
            FontFamily::Named(name) => match name.to_lowercase() {
                name if name == "montserrat" => Some(3 + slanted),
                name if name.contains("mono") || name.contains("code") || name.contains("courier") => Some(2),
                name if name == "inter" => Some(slanted),
                _ => None,
            },
            _ => None,
        });
        Some(FontKey(face.unwrap_or(slanted)))
    }

    fn select_fallback(&self, c: char, _: &usvg::Font, used: &[FontKey]) -> Option<FontKey> {
        self.with(c, used)
    }

    fn load(&self, FontKey(at): FontKey) -> Option<FontData> {
        let font = self.0.get(usize::try_from(at).ok()?)?;
        Some(FontData::new(font.data.clone(), font.index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOBODY: &Lend<'static> = &|_| Vec::new();

    fn svg(inner: &str) -> String {
        format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 400 200">{inner}</svg>"#)
    }

    fn drawn(svg: &str) -> image::RgbaImage {
        image::load_from_memory(&draw(svg, NOBODY).unwrap()).unwrap().into_rgba8()
    }

    /// How many pixels are not the ground.
    fn inked(picture: &image::RgbaImage) -> usize {
        picture.pixels().filter(|pixel| pixel.0 != [255; 4]).count()
    }

    #[test]
    fn a_drawing_fits_the_page_on_a_white_ground() {
        let cases = [
            ("as large as it says", "0 0 400 200", (800, 400)),
            ("one too wide", "0 0 1280 640", (1280, 640)),
            ("one too high", "0 0 400 1600", (400, 1600)),
        ];
        for (what, view, size) in cases {
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}"><circle cx="100" cy="100" r="50"/></svg>"#
            );
            let picture = drawn(&svg);
            assert_eq!(picture.dimensions(), size, "{what}");
            assert_eq!(picture.get_pixel(0, 0).0, [255; 4], "{what}");
            assert!(inked(&picture) > 0, "{what}");
        }
    }

    #[test]
    fn text_is_drawn_in_the_bundled_fonts() {
        let word =
            |style: &str| inked(&drawn(&svg(&format!(r#"<text x="10" y="60" font-size="40" {style}>Harbour</text>"#))));
        let plain = word("");
        assert!(plain > 0);
        assert!(word(r#"font-weight="700""#) > plain * 11 / 10, "bold is bolder");
        for family in ["Inter", "Arial, sans-serif", "Georgia, serif", "monospace", "Montserrat"] {
            assert!(word(&format!(r#"font-family="{family}""#)) > 0, "{family}");
        }
    }

    #[test]
    fn a_character_no_bundled_font_has_is_drawn_in_a_face_that_is_lent_or_told() {
        let text = svg(r#"<text x="10" y="60">Port 港</text>"#);
        assert!(draw(&text, NOBODY).unwrap_err().contains('港'));

        let asked = std::sync::Mutex::new(String::new());
        let _ = draw(&text, &|text| {
            asked.lock().unwrap().push_str(text);
            Vec::new()
        });
        assert_eq!(*asked.lock().unwrap(), "港", "only what is lacking is asked for");
    }

    #[test]
    fn what_is_no_drawing_is_refused() {
        let nested = format!("{}{}", "<g>".repeat(4_000), "</g>".repeat(4_000));
        let entities = r#"<!DOCTYPE svg [<!ENTITY a "aaaa">]><svg xmlns="http://www.w3.org/2000/svg">&a;</svg>"#;
        let cases = [
            ("no markup", "a drawing of a boat".to_owned()),
            ("other markup", "<html/>".to_owned()),
            ("entities", entities.to_owned()),
            ("another file", svg(r#"<image href="/etc/passwd" width="9" height="9"/>"#)),
            ("copies of itself", svg(r##"<g id="a"/><use href="#a"/>"##)),
            ("a script", svg("<script>1</script>")),
            ("too much of it", svg(&nested)),
            ("no size", r#"<svg xmlns="http://www.w3.org/2000/svg" width="0" height="0"/>"#.to_owned()),
        ];
        for (what, svg) in cases {
            assert!(draw(&svg, NOBODY).is_err(), "{what}");
        }
    }
}
