//! Finding what a person can open, by its name and by what it says.
//!
//! Nothing is kept for it. Names are answered from the listings the pages already draw, ranked by
//! [`letters_api::Query`] as a shell ranks them. What documents say is read from their files when it is
//! asked for, the latest written first, by [`App::look`]: one look at a time for a person, a few at once
//! for the server, and each for a while only, after which it says where to go on from.

use std::collections::HashMap;
use std::io::{BufReader, Read};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use letters_api::{Entry, EntryKind, Query, Tag, fold};
use letters_convert::from_docx;
use letters_format::{Archive, DOCUMENT};
use letters_model::{BlockKind, Document, Style};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::session::Signed;
use crate::spaces::{Place, Root};
use crate::{App, ids};

/// How many looks through documents the server runs at once. A look is one thread reading files, and a
/// folder on a slow disk is shared with whoever is writing.
const AT_ONCE: usize = 2;
/// How long one look goes on before it says where it got to.
pub const A_WHILE: Duration = Duration::from_secs(20);
/// The largest file a look reads. A larger one is mostly pictures, or is no document.
const LARGEST: u64 = 64 * 1024 * 1024;
/// How much of a passage is shown around what was found in it, in letters.
const SHOWN: usize = 180;
/// A name answers when it stands this well beside the best: of 100. Letters scattered through a long
/// path say little once another path holds them together.
const NEAR: i32 = 60;

/// What keeps looks through documents few.
pub struct Searches {
    seats: Arc<Semaphore>,
    /// What stops the look each person has running, by their id.
    running: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl Default for Searches {
    fn default() -> Self {
        Self { seats: Arc::new(Semaphore::new(AT_ONCE)), running: Mutex::default() }
    }
}

/// A look that may run. While it is held the look has its seat, and the look the same person had before
/// it has been told to stop.
pub struct Turn {
    pub stop: Arc<AtomicBool>,
    _seat: OwnedSemaphorePermit,
}

impl Searches {
    /// Waits for a seat for a look by the person `who`, whose look before it ends.
    pub async fn turn(&self, who: &str) -> Turn {
        let stop = Arc::new(AtomicBool::new(false));
        if let Ok(mut running) = self.running.lock() {
            // A look that has ended has nobody else holding what stops it.
            running.retain(|_, stop| Arc::strong_count(stop) > 1);
            if let Some(before) = running.insert(who.to_owned(), stop.clone()) {
                before.store(true, Ordering::Relaxed);
            }
        }
        let seat = self.seats.clone().acquire_owned().await.expect("the seats are never closed");
        Turn { stop, _seat: seat }
    }
}

/// Something a person can open, and where a table of mixed places says it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Reached {
    pub entry: Entry,
    /// Its space and the folders down to it, or that it was shared.
    pub place: String,
}

impl Reached {
    /// What tells it from everything else the person reaches.
    pub fn key(&self) -> String {
        match (&self.entry.space, &self.entry.id) {
            (Some(space), _) => format!("{space}/{}", self.entry.path),
            (None, id) => format!("/{}", id.as_deref().unwrap_or_default()),
        }
    }
}

/// A stretch of text, and whether it is what was looked for.
pub type Marked = Vec<(String, bool)>;

/// What a document says of what was looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    /// The heading the passage is under, when it is under one.
    pub under: Option<String>,
    pub text: Marked,
    /// How many times the document says the words.
    pub mentions: usize,
}

/// How a look through documents went on, as it is told while it runs.
#[derive(Debug)]
pub enum Told {
    /// How many documents there are to read, and how many of them were read before this look.
    Started { of: usize, from: usize },
    /// How many have been read so far.
    Looked(usize),
    /// What said the words, and how many documents were read by then.
    Found(Box<Reached>, Passage, usize),
}

/// How a look through documents ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ended {
    /// Every document was read.
    Done { of: usize },
    /// It ran for its while, or was stopped. `at` documents were read, and a look from there reads the rest.
    Paused { at: usize, of: usize },
}

/// The folders on the way to `path`, each with its name as it is shown.
fn trail(space: &str, path: &str) -> String {
    let folders = path.rsplit_once('/').map_or("", |(folders, _)| folders);
    std::iter::once(space).chain(folders.split('/').filter(|name| !name.is_empty())).collect::<Vec<_>>().join(" / ")
}

impl App {
    /// Everything `who` can open: what their spaces hold, down to the last folder, and what is shared with
    /// them from beyond those. A space that cannot be read now holds nothing to find.
    pub fn everything(&self, who: &Signed) -> Vec<Reached> {
        let mut all = Vec::new();
        for (space, _) in self.spaces(who) {
            let Ok(listing) = self.listing(who, &space.id(), "", true) else { continue };
            let placed = |entry: Entry| Reached { place: trail(&listing.space.name, &entry.path), entry };
            all.extend(listing.entries.into_iter().map(placed));
        }
        let lent = self.shared(who).unwrap_or_default();
        all.extend(lent.into_iter().map(|(entry, _)| Reached { entry, place: "Shared with me".to_owned() }));
        all
    }

    /// Reads the documents among `all` that `query` admits, from the `from`th on, the latest written first,
    /// and tells each that says every word `query` looks for in documents. It ends when all are read, when
    /// `while_` has passed, when `stop` is set, or when `tell` answers that nobody listens.
    pub fn look(
        &self,
        who: &Signed,
        query: &Query,
        all: &[Reached],
        from: usize,
        (while_, stop): (Duration, &AtomicBool),
        mut tell: impl FnMut(Told) -> bool,
    ) -> Ended {
        let words = query.said();
        let mut read: Vec<&Reached> =
            all.iter().filter(|reached| reads(&reached.entry) && query.admits(&reached.entry)).collect();
        // Documents before files nobody has imported, and the latest first: where an answer is likeliest.
        read.sort_by(|a, b| {
            (a.entry.id.is_none(), b.entry.modified, a.key()).cmp(&(b.entry.id.is_none(), a.entry.modified, b.key()))
        });
        let of = read.len();
        if words.is_empty() || !tell(Told::Started { of, from: from.min(of) }) {
            return Ended::Done { of };
        }
        let reach = self.reach(who);
        let (started, mut bytes, mut said) = (Instant::now(), 0u64, Instant::now());
        let mut at = from.min(of);
        let ended = loop {
            if at == of {
                break Ended::Done { of };
            }
            if stop.load(Ordering::Relaxed) || started.elapsed() >= while_ {
                break Ended::Paused { at, of };
            }
            let reached = read[at];
            at += 1;
            let root = reached.entry.space.as_ref().and_then(|id| reach.iter().find(|(space, _)| space.id == *id));
            let file = match (root, &reached.entry.id) {
                (Some((_, root)), _) => Place::parse(&reached.entry.path).ok().and_then(|place| bytes_of(root, &place)),
                // What a share leads to is found by its id.
                (None, Some(id)) => self.locate(who, id).ok().and_then(|found| bytes_of(&found.root, &found.place)),
                (None, None) => None,
            };
            if let Some(file) = file {
                bytes += file.len() as u64;
                let found = passages(&reached.entry.name, &file).and_then(|passages| answer(&passages, &words));
                if let Some(passage) = found
                    && !tell(Told::Found(Box::new(reached.clone()), passage, at))
                {
                    break Ended::Paused { at, of };
                }
            }
            // Often enough to see it move, and seldom enough to cost nothing.
            if said.elapsed() >= Duration::from_millis(120) {
                said = Instant::now();
                if !tell(Told::Looked(at)) {
                    break Ended::Paused { at, of };
                }
            }
        };
        // What tells whoever runs the server how long their disk takes, before anything is kept to make
        // it shorter.
        let (files, millis) = (at - from.min(of), started.elapsed().as_millis());
        crate::logs::info(&format!("looked inside {files} of {of} documents: {bytes} bytes in {millis} ms"));
        ended
    }
}

/// Whether an entry is a file with writing in it: a document, or what could be made one.
fn reads(entry: &Entry) -> bool {
    entry.kind == EntryKind::Document
        && (entry.id.is_some() || entry.tags.iter().any(|tag| matches!(tag, Tag::Unimported { .. })))
}

/// The file at `place`, unless it is gone, or too large to be writing.
fn bytes_of(root: &Root, place: &Place) -> Option<Vec<u8>> {
    let (folder, name) = place.split();
    let file = root.folder(&folder).ok()?.open(name).ok()?;
    if file.metadata().ok()?.len() > LARGEST {
        return None;
    }
    let mut bytes = Vec::new();
    BufReader::new(file).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// What a file says, passage by passage, each with the heading it is under. `None` for a file that cannot
/// be read as what its name says it is.
fn passages(name: &str, file: &[u8]) -> Option<Vec<(Option<String>, String)>> {
    let of = |document: &Document| {
        let (mut under, mut out) = (None, Vec::new());
        for block in document.walk() {
            let text = block.plain_text();
            if text.trim().is_empty() {
                continue;
            }
            if matches!(block.kind, BlockKind::Heading { .. }) {
                under = Some(text.trim().to_owned());
            }
            out.push((under.clone().filter(|under| *under != text.trim()), text));
        }
        out
    };
    let lower = name.to_lowercase();
    if lower.ends_with(".docx") {
        let read = from_docx(file, &Style::default(), &ids::rfc3339(0), &mut ids::block_id).ok()?;
        return Some(of(&read.document));
    }
    if lower.ends_with(".md") || lower.ends_with(".markdown") {
        // As it is written: its marks are few, and a word is found among them.
        let text = String::from_utf8_lossy(file);
        let (mut under, mut out) = (None, Vec::new());
        for passage in text.split("\n\n").map(str::trim).filter(|passage| !passage.is_empty()) {
            match passage.strip_prefix('#') {
                Some(heading) if !passage.contains('\n') => {
                    let heading = heading.trim_start_matches('#').trim().to_owned();
                    out.push((None, heading.clone()));
                    under = Some(heading);
                }
                _ => out.push((under.clone(), passage.split_whitespace().collect::<Vec<_>>().join(" "))),
            }
        }
        return Some(out);
    }
    let mut archive = Archive::open(std::io::Cursor::new(file)).ok()?;
    let json = archive.read(DOCUMENT).ok()??;
    Some(of(&Document::from_json(std::str::from_utf8(&json).ok()?).ok()?))
}

/// How many times `text`, which is folded, holds `word`.
fn times(text: &str, word: &str) -> usize {
    text.matches(word).count()
}

/// What `passages` say of `words`, when between them they say every one: the first passage that holds
/// the most of them, with what was found in it marked.
fn answer(passages: &[(Option<String>, String)], words: &[String]) -> Option<Passage> {
    let folded: Vec<String> = passages.iter().map(|(_, text)| fold(text)).collect();
    if !words.iter().all(|word| folded.iter().any(|text| text.contains(word.as_str()))) {
        return None;
    }
    let holds = |text: &String| words.iter().filter(|word| text.contains(word.as_str())).count();
    let best = (0..folded.len()).rev().max_by_key(|&at| holds(&folded[at]))?;
    let mentions = folded.iter().map(|text| words.iter().map(|word| times(text, word)).sum::<usize>()).sum();
    let (under, text) = &passages[best];
    Some(Passage { under: under.clone(), text: marked(text, words, SHOWN), mentions })
}

/// `text` with each place it holds one of `words` marked, cut to about `most` letters around the first.
pub fn marked(text: &str, words: &[String], most: usize) -> Marked {
    // Each letter as it is looked for, with where it starts in the text. A letter that is looked for
    // nowhere, as an accent by itself is, matches nothing.
    let letters: Vec<(usize, Option<char>)> =
        text.char_indices().map(|(at, letter)| (at, fold(letter.encode_utf8(&mut [0; 4])).chars().next())).collect();
    let mut found = vec![false; letters.len()];
    for word in words.iter().map(|word| word.chars().collect::<Vec<char>>()).filter(|word| !word.is_empty()) {
        let mut at = 0;
        while at + word.len() <= letters.len() {
            if letters[at..at + word.len()]
                .iter()
                .map(|(_, letter)| *letter)
                .eq(word.iter().map(|&letter| Some(letter)))
            {
                found[at..at + word.len()].fill(true);
                at += word.len();
            } else {
                at += 1;
            }
        }
    }
    // A stretch around the first place, begun and ended between words where it can be.
    let first = found.iter().position(|&found| found).unwrap_or(0);
    let space = |at: usize| letters.get(at).is_none_or(|(_, letter)| letter.is_some_and(char::is_whitespace));
    let mut start = first.saturating_sub(most / 3);
    while start > 0 && start < first && !space(start - 1) {
        start += 1;
    }
    let mut end = (start + most).min(letters.len());
    while end < letters.len() && end > first && !space(end) && !found[end - 1] {
        end -= 1;
    }
    let byte = |at: usize| letters.get(at).map_or(text.len(), |(byte, _)| *byte);
    let mut out: Marked = Vec::new();
    if start > 0 {
        out.push(("…".to_owned(), false));
    }
    let mut at = start;
    while at < end {
        let run = (at..end).take_while(|&next| found[next] == found[at]).count();
        out.push((text[byte(at)..byte(at + run)].to_owned(), found[at]));
        at += run;
    }
    if end < letters.len() {
        out.push(("…".to_owned(), false));
    }
    out
}

/// The entries of `all` whose names answer `query`, the best first. Words that scatter through a path are
/// left out once some path holds them together. A query of filters alone lists what passes them, the
/// latest written first.
pub fn named<'a>(query: &Query, all: &'a [Reached]) -> Vec<&'a Reached> {
    if !query.names() || query.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(i32, &Reached)> =
        all.iter().filter_map(|reached| Some((query.score(&reached.entry)?, reached))).collect();
    if query.named().is_empty() {
        found.sort_by_key(|(_, reached)| std::cmp::Reverse(reached.entry.modified));
    } else {
        let best = found.iter().map(|(score, _)| *score).max().unwrap_or(0);
        found.retain(|(score, _)| *score * 100 >= best * NEAR);
        found.sort_by_key(|(score, reached)| (std::cmp::Reverse(*score), reached.entry.path.len()));
    }
    found.into_iter().map(|(_, reached)| reached).collect()
}

/// A name with the letters that answered `words` marked: each word where it stands whole, else its
/// letters in order.
pub fn marked_name(name: &str, words: &[String]) -> Marked {
    let letters: Vec<Option<char>> =
        name.chars().map(|letter| fold(letter.encode_utf8(&mut [0; 4])).chars().next()).collect();
    let mut found = vec![false; letters.len()];
    for word in words.iter().map(|word| word.chars().collect::<Vec<char>>()).filter(|word| !word.is_empty()) {
        let whole = (0..letters.len().saturating_sub(word.len() - 1))
            .find(|&at| letters[at..at + word.len()].iter().copied().eq(word.iter().map(|&letter| Some(letter))));
        if let Some(at) = whole {
            found[at..at + word.len()].fill(true);
            continue;
        }
        let (mut at, mut places) = (0, Vec::new());
        for &letter in &word {
            match (at..letters.len()).find(|&next| letters[next] == Some(letter)) {
                Some(next) => (places.push(next), at = next + 1).1,
                None => break,
            }
        }
        if places.len() == word.len() {
            places.into_iter().for_each(|at| found[at] = true);
        }
    }
    let shown: Vec<char> = name.chars().collect();
    let (mut out, mut at): (Marked, usize) = (Vec::new(), 0);
    while at < shown.len() {
        let run = (at..shown.len()).take_while(|&next| found[next] == found[at]).count();
        out.push((shown[at..at + run].iter().collect(), found[at]));
        at += run;
    }
    out
}

/// What the box offers for a filter that names a place or a person, of what `all` holds: each with what
/// to say beside it. Those that start with what was typed come first.
pub fn offers(key: &str, typed: &str, all: &[Reached], spaces: &[(String, String)]) -> Vec<(String, String)> {
    let typed = fold(typed);
    let mut offers: Vec<(String, String)> = match key {
        "in" => {
            let named = |id: &str| spaces.iter().find(|(space, _)| space == id).map(|(_, name)| name.clone());
            let folders = all.iter().filter(|reached| reached.entry.kind == EntryKind::Folder);
            let folders = folders.filter_map(|reached| {
                let space = named(reached.entry.space.as_deref()?)?;
                Some((format!("{space}/{}", reached.entry.path), format!("Folder in {space}")))
            });
            spaces.iter().map(|(_, name)| (name.clone(), "Space".to_owned())).chain(folders).collect()
        }
        "author" | "by" => {
            let mut wrote: HashMap<&str, usize> = HashMap::new();
            for name in all.iter().flat_map(|reached| &reached.entry.contributors) {
                *wrote.entry(name).or_default() += 1;
            }
            let count = |n: usize| if n == 1 { "1 document".to_owned() } else { format!("{n} documents") };
            let mut people: Vec<_> = wrote.into_iter().map(|(name, n)| (name.to_owned(), count(n))).collect();
            people.sort();
            people
        }
        _ => Vec::new(),
    };
    // A place answers by any of its names, a person by any of theirs.
    let starts = |value: &str| fold(value).split(['/', ' ']).any(|part| part.starts_with(&typed));
    offers.retain(|(value, _)| starts(value) || fold(value).starts_with(&typed));
    offers.sort_by_key(|(value, _)| !fold(value).starts_with(&typed));
    offers.truncate(8);
    offers
}
