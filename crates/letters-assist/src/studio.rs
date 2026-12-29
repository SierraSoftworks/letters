//! Where a passage is made: the document to read, a pen to draw with, and the finished text.

use pulldown_cmark::{Event, Options, Parser, Tag};
use serde_json::{Value, json};

use crate::Picture;
use crate::brief::Tools;
use crate::desk::{Call, Desk, Tool, form, text};
use crate::drawing::{HIGHEST, Lend, SCALE, WIDEST, draw};

/// The most a passage may hold, in bytes, and the most drawings and paintings one is made with.
const LONGEST: usize = 48 << 10;
const DRAWINGS: usize = 12;
const PAINTINGS: usize = 4;

/// What came of a call.
pub(crate) enum Made {
    /// What a tool told, for the model.
    Told(String),
    /// A drawing, for the model to look at, and what it is told of it.
    Drawn(String, Vec<u8>),
    /// What a picture is to show, for the service to paint.
    Painting(String),
    /// The passage, in Markdown, and the pictures it names.
    Written(String, Vec<String>),
}

pub(crate) struct Studio<'a> {
    desk: Desk<'a>,
    lend: &'a Lend<'static>,
    drawings: Vec<Picture>,
    paintings: Vec<Picture>,
}

impl<'a> Studio<'a> {
    pub fn new(desk: Desk<'a>, lend: &'a Lend<'static>) -> Self {
        Self { desk, lend, drawings: Vec::new(), paintings: Vec::new() }
    }

    pub fn tools(with: Tools) -> impl Iterator<Item = Tool> {
        let draw = with.draws.then(|| {
            (
                "draw",
                "Draws an SVG and returns the picture, with the name to show it under. If it does not look right, \
                 draw it again.",
                form(json!({ "svg": text(&format!(
                    "The SVG, with a viewBox at most {WIDEST} wide and {HIGHEST} high. It is made of shapes, \
                     paths, markers, gradients and text, without scripts, filters, pictures and <use>. The fonts \
                     are Inter, Montserrat and Fira Code: set text 12 to 16 high, and leave it room, since it does \
                     not wrap."
                )) })),
            )
        });
        let paint = with.paints.then(|| {
            (
                "paint",
                "Has a picture painted and returns it, with the name to show it under. Each one costs the author \
                 money.",
                form(json!({ "what": text("What the picture shows and in what manner, in full.") })),
            )
        });
        let write = (
            "write",
            "Hands over the finished passage. This ends your work.",
            form(json!({ "text": text(match with.draws {
                true => "The passage, whole and in Markdown. A picture stands on a line of its own, as \
                         ![What it shows](its name \"A caption, where it needs one\").",
                false => "The passage, whole and in Markdown.",
            }) })),
        );
        Call::reading().into_iter().chain(draw).chain(paint).chain([write])
    }

    /// Does what the model asked, or says why it cannot be done.
    pub fn run(&mut self, name: &str, asked: &Value) -> Result<Made, String> {
        let said = |field: &str| asked.get(field).and_then(Value::as_str).ok_or(format!("Fill in {field}."));
        match name {
            "draw" => self.draw(said("svg")?),
            "paint" if self.paintings.len() == PAINTINGS => {
                Err("That is as many pictures as can be painted. Use one of them.".into())
            }
            "paint" => Ok(Made::Painting(said("what")?.to_owned())),
            "write" => write(said("text")?),
            _ => self.desk.run(name, asked).map(Made::Told),
        }
    }

    fn draw(&mut self, svg: &str) -> Result<Made, String> {
        if self.drawings.len() == DRAWINGS {
            return Err("That is as many drawings as can be made. Use one of them.".into());
        }
        let bytes = draw(svg, self.lend)?;
        let name = format!("drawing-{}.png", self.drawings.len() + 1);
        let told = format!("This is {name}.");
        self.drawings.push(Picture { name, bytes: bytes.clone(), scale: SCALE });
        Ok(Made::Drawn(told, bytes))
    }

    /// Keeps a picture that was painted. Returns what the model is told of it.
    pub fn painted(&mut self, bytes: Vec<u8>) -> String {
        let kind = if bytes.starts_with(b"\x89PNG") { "png" } else { "jpg" };
        let name = format!("picture-{}.{kind}", self.paintings.len() + 1);
        let told = format!("This is {name}.");
        self.paintings.push(Picture { name, bytes, scale: SCALE });
        told
    }

    /// The picture of this name that was made here.
    pub fn picture(&self, name: &str) -> Option<&Picture> {
        self.drawings.iter().chain(&self.paintings).find(|picture| picture.name == name)
    }
}

fn write(text: &str) -> Result<Made, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("There is nothing in it.".into());
    }
    if text.len() > LONGEST {
        return Err("That is too long for one passage.".into());
    }
    let mut pictures: Vec<String> = Vec::new();
    for event in Parser::new_ext(text, Options::ENABLE_TABLES) {
        if let Event::Start(Tag::Image { dest_url, .. }) = event
            && !pictures.iter().any(|name| **name == *dest_url)
        {
            pictures.push(dest_url.into_string());
        }
    }
    Ok(Made::Written(text.to_owned(), pictures))
}
