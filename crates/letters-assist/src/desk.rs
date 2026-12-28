//! The document as a service's tools reach it: an outline, passages to read and to find, and the changes it
//! wants made.
//!
//! The tools have the open document and nothing else. A change is only written down here, so that nothing
//! happens to the page while the service is still at work.

use std::ops::Range;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Change, Passage, Read, Reply};

/// The most one answer of a tool holds of the document, and the most of it that one reply may take, in bytes.
const ANSWER: usize = 48 << 10;
const REPLY: usize = 1 << 20;
/// The most a change may put in, in bytes.
const LONGEST: usize = 48 << 10;
/// How much of a passage the outline shows, in characters, and the most places a search tells.
const GLIMPSE: usize = 120;
const PLACES: usize = 40;

/// What a tool is asked. A passage is named by its number, from 1.
pub(crate) enum Call {
    Outline,
    Read { first: usize, last: usize },
    Find { text: String },
    Change { first: usize, last: usize, change: Said },
    Add { after: usize, change: Said },
}

#[derive(Deserialize)]
pub(crate) struct Said {
    text: String,
    label: String,
    why: String,
}

/// The name of a tool, what it does and the form it is asked in.
pub(crate) type Tool = (&'static str, &'static str, Value);

pub(crate) fn number(about: &str) -> Value {
    json!({ "type": "integer", "description": about })
}

pub(crate) fn text(about: &str) -> Value {
    json!({ "type": "string", "description": about })
}

/// A form with these fields, all of which are to be filled in.
pub(crate) fn form(fields: Value) -> Value {
    let required: Vec<&String> = fields.as_object().into_iter().flat_map(|fields| fields.keys()).collect();
    json!({ "type": "object", "required": required, "properties": fields, "additionalProperties": false })
}

impl Call {
    /// The tools that read the document.
    pub fn reading() -> [Tool; 3] {
        [
            (
                "outline",
                "The headings of the document with the numbers of their passages, and how many passages there are.",
                form(json!({})),
            ),
            (
                "read",
                "Passages of the document, from first to last. If they are too long for one answer, it says where \
                 to read on.",
                form(json!({
                    "first": number("The number of the first passage, from 1."),
                    "last": number("The number of the last passage. A number past the end reads to the end."),
                })),
            ),
            (
                "find",
                "The passages that hold a text, whatever its capitals.",
                form(json!({ "text": text("A word or a phrase, as the document has it.") })),
            ),
        ]
    }

    /// The tools that change it.
    pub fn changing() -> [Tool; 2] {
        let label = "What the change does, in the language of the request and at most ten words, such as: \
                     Relining the valley is in the table but not in the opening";
        let why = "Why, in at most twenty words, where the author would wonder. Otherwise empty.";
        [
            (
                "change",
                "Changes what passages say, from first to last. Read them before.",
                form(json!({
                    "first": number("The number of the first passage to change."),
                    "last": number("The number of the last one: the same number for one passage."),
                    "text": text("What stands there instead, whole and in Markdown. Empty to take the passages out."),
                    "label": text(label),
                    "why": text(why),
                })),
            ),
            (
                "add",
                "Puts new passages in, and leaves those that are there as they are.",
                form(json!({
                    "after": number("The number of the passage they come after, or 0 for the start."),
                    "text": text("The new passages, in Markdown."),
                    "label": text(label),
                    "why": text(why),
                })),
            ),
        ]
    }

    fn of(name: &str, asked: &Value) -> Option<Self> {
        let number = |field: &str| asked.get(field)?.as_u64().and_then(|number| usize::try_from(number).ok());
        let said = || Said::deserialize(asked).ok();
        Some(match name {
            "outline" => Self::Outline,
            "read" => Self::Read { first: number("first")?, last: number("last")? },
            "find" => Self::Find { text: asked.get("text")?.as_str()?.to_owned() },
            "change" => Self::Change { first: number("first")?, last: number("last")?, change: said()? },
            "add" => Self::Add { after: number("after")?, change: said()? },
            _ => return None,
        })
    }
}

/// The passages round those `at`, in their section, that fit in `most` bytes. All of them if they do.
fn near(passages: &[Passage], at: Range<usize>, most: usize) -> Range<usize> {
    let long = |range: Range<usize>| passages[range].iter().map(|passage| passage.text.len() + AROUND).sum::<usize>();
    if long(0..passages.len()) <= most {
        return 0..passages.len();
    }
    let first = at.start.min(passages.len() - 1);
    let last = at.end.clamp(first + 1, passages.len());
    let from = passages[..=first].iter().rposition(|passage| passage.heading.is_some()).unwrap_or(0);
    let level = passages[from].heading.unwrap_or(0);
    let next = |passage: &Passage| passage.heading.is_some_and(|other| other <= level.max(1));
    let to = passages[last..].iter().position(next).map_or(passages.len(), |next| last + next);
    // One that is too long by itself is told all the same, and the model runs out of room.
    let mut near = first..first + 1;
    loop {
        let before = near.clone();
        if near.end < to && long(near.start..near.end + 1) <= most {
            near.end += 1;
        }
        if near.start > from && long(near.start - 1..near.end) <= most {
            near.start -= 1;
        }
        if near == before {
            return near;
        }
    }
}

/// What a passage takes beside its text, in bytes, where it is told.
const AROUND: usize = 32;

/// The work on one reply.
pub(crate) struct Desk<'a> {
    passages: &'a [Passage],
    /// The passages that can be read, and how many bytes one reply may take of them.
    open: Range<usize>,
    most: usize,
    /// Which passages were read.
    read: Vec<bool>,
    /// How much of the document was told, in bytes.
    told: usize,
    changes: Vec<Change>,
}

impl<'a> Desk<'a> {
    pub fn new(passages: &'a [Passage]) -> Self {
        let open = 0..passages.len();
        Self { passages, open, most: REPLY, read: vec![false; passages.len()], told: 0, changes: Vec::new() }
    }

    /// The same for a model that holds only `most` bytes of the document. Where that is not all of it, it reads
    /// what stands round the passages `at`.
    pub fn within(passages: &'a [Passage], at: Range<usize>, most: usize) -> Self {
        let open = if passages.is_empty() { 0..0 } else { near(passages, at, most) };
        // What is read twice takes room twice, so there is only a little to spare.
        Self { open, most: REPLY.min(most + most / 4), ..Self::new(passages) }
    }

    /// What the model is told of the passages it can read, where that is not all of them.
    pub fn bounds(&self) -> Option<String> {
        let Range { start, end } = self.open;
        (self.open.len() < self.passages.len()).then(|| {
            format!("[Of the document you can read the passages {} to {end}, where the author is]\n", start + 1)
        })
    }

    /// What the tool `name` answers, or why it cannot, in words for the model.
    pub fn run(&mut self, name: &str, asked: &Value) -> Result<String, String> {
        let call = Call::of(name, asked).ok_or("There is no such tool, or it is asked otherwise.")?;
        let told = match call {
            Call::Outline => self.outline(),
            Call::Read { first, last } => self.passages(first, last)?,
            Call::Find { text } => self.find(&text)?,
            Call::Change { first, last, change } => return self.change(first, last, change),
            Call::Add { after, change } => return self.add(after, change),
        };
        // As JSON, so that nothing the document says can be taken for something said about it.
        let told = told.to_string();
        self.told += told.len();
        match self.told > self.most {
            true => {
                Err("That is as much of the document as can be read for one reply. Answer with what you have.".into())
            }
            false => Ok(told),
        }
    }

    /// The reply, with what the model said at the end.
    pub fn reply(mut self, text: &str) -> Reply {
        let read = match self.read.iter().filter(|read| **read).count() {
            0 => Read::Nothing,
            count if count == self.read.len() => Read::Whole,
            _ => Read::Part,
        };
        self.changes.sort_by_key(|change| (change.passages.start, change.passages.end));
        Reply { text: text.trim().to_owned(), read, changes: self.changes }
    }

    fn outline(&self) -> Value {
        let all = self.open.len() == self.passages.len();
        let headings = self.passages.iter().enumerate().filter(|(at, _)| all || self.open.contains(at));
        let headings = headings.filter_map(|(at, passage)| {
            passage.heading.map(|level| {
                let text: String = passage.text.trim_start_matches(['#', ' ']).chars().take(GLIMPSE).collect();
                json!({ "number": at + 1, "level": level, "text": text })
            })
        });
        json!({ "passages": self.passages.len(), "headings": headings.collect::<Vec<_>>() })
    }

    fn shown(&mut self, at: usize) -> Value {
        self.read[at] = true;
        let Passage { text, fixed, .. } = &self.passages[at];
        match fixed {
            true => json!({ "number": at + 1, "text": text, "fixed": "This cannot be changed." }),
            false => json!({ "number": at + 1, "text": text }),
        }
    }

    fn passages(&mut self, first: usize, last: usize) -> Result<Value, String> {
        let range = self.range(first.max(self.open.start + 1), last.min(self.open.end))?;
        let mut long = 0;
        let mut shown = Vec::new();
        for at in range.clone() {
            long += self.passages[at].text.len();
            // One that is longer than an answer by itself is told all the same.
            if long > ANSWER && !shown.is_empty() {
                return Ok(json!({ "passages": shown, "read_on_from": at + 1 }));
            }
            shown.push(self.shown(at));
        }
        Ok(json!({ "passages": shown }))
    }

    fn find(&mut self, text: &str) -> Result<Value, String> {
        let text = text.trim().to_lowercase();
        if text.is_empty() {
            return Err("Say what to find.".into());
        }
        let passages = self.passages;
        let holds = |at: &usize| passages[*at].text.to_lowercase().contains(&text);
        let mut found = self.open.clone().filter(holds);
        let (mut long, mut shown) = (0, Vec::new());
        for at in found.by_ref().take(PLACES) {
            long += passages[at].text.len();
            shown.push(self.shown(at));
            if long > ANSWER {
                break;
            }
        }
        let more: Vec<usize> = found.map(|at| at + 1).collect();
        Ok(json!({ "passages": shown, "also_in": more }))
    }

    /// The passages from `first` to `last`, both counted from 1.
    fn range(&self, first: usize, last: usize) -> Result<Range<usize>, String> {
        let count = self.passages.len();
        let fits = first >= 1 && first <= last && last <= count;
        fits.then(|| first - 1..last).ok_or_else(|| match self.open.len() == count {
            true => format!("The document has the passages 1 to {count}."),
            false => format!("You can read the passages {} to {}.", self.open.start + 1, self.open.end),
        })
    }

    fn change(&mut self, first: usize, last: usize, change: Said) -> Result<String, String> {
        let range = self.range(first, last)?;
        if !self.read[range.clone()].iter().all(|read| *read) {
            return Err("Read these passages first.".into());
        }
        if self.passages[range.clone()].iter().any(|passage| passage.fixed) {
            return Err("One of these passages cannot be changed. Leave it out.".into());
        }
        let was: Vec<&str> = self.passages[range.clone()].iter().map(|passage| passage.text.trim()).collect();
        if was.join("\n\n") == change.text.trim() {
            return Err("That is what it says already.".into());
        }
        self.note(range, change)
    }

    fn add(&mut self, after: usize, change: Said) -> Result<String, String> {
        if after > self.passages.len() {
            return Err(format!("The document has the passages 1 to {}.", self.passages.len()));
        }
        if change.text.trim().is_empty() {
            return Err("Say what to put in.".into());
        }
        self.note(after..after, change)
    }

    /// Writes a change down. One of the same passages takes the place of the one before it.
    fn note(&mut self, passages: Range<usize>, Said { text, label, why }: Said) -> Result<String, String> {
        if text.len() > LONGEST {
            return Err("That is too long for one change.".into());
        }
        self.changes.retain(|change| change.passages != passages);
        let apart = |change: &Change| change.passages.end <= passages.start || passages.end <= change.passages.start;
        if let Some(other) = self.changes.iter().find(|change| !apart(change)) {
            let (first, last) = (other.passages.start + 1, other.passages.end);
            return Err(format!("There is a change of the passages {first} to {last} already. Change them together."));
        }
        let line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
        self.changes.push(Change {
            passages,
            with: text.trim_end().trim_start_matches(['\n', '\r']).to_owned(),
            label: line(label),
            why: line(why),
        });
        Ok("Noted.".into())
    }
}
