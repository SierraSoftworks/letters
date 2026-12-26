//! The exports and the reader of a document's file as a module of their own, which the page fetches when
//! the person first prints, saves a copy or opens a file.
//!
//! They bring a PDF writer, the Word and web page writers, the picture decoders, font subsetting and the
//! document's own file format: more than two megabytes that the editor's first frame would otherwise wait
//! for, and that most visits never use.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::{Cursor, Write};

use js_sys::{Array, Date, Map, Uint8Array};
use letters_convert::{PdfInfo, PdfSources, markdown_assets, to_docx, to_html, to_markdown, to_pdf_with};
use letters_format::{ASSETS, Archive, Cost, Error, Key, Lock, MIMETYPE, OPLOG, Package, Protection, RANDOM};
use letters_layout::{Fonts, Uncovered, WordList};
use letters_model::{Document, Notes, Style};
use letters_render::Font;

use wasm_bindgen::prelude::*;
use zip::result::ZipResult;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipWriter};

fn files(files: &Array) -> Vec<Vec<u8>> {
    files.iter().map(|file| Uint8Array::new(&file).to_vec()).collect()
}

/// Hands over the fonts and the maths faces, each in the order its crate names its files. Called once,
/// before the first [`exported`].
#[wasm_bindgen]
pub fn fonts(fonts: &Array, maths: &Array) {
    letters_fonts::provide(files(fonts));
    letters_math::provide_fonts(files(maths));
}

// The editor's own module, taken by its file: naming the editor's crate here would link the editor in.
#[path = "../src/faces.rs"]
mod faces;
use faces::{Face, chosen, has, lacking as wanted};

thread_local! {
    /// The faces that back up the fonts, as far as the page has fetched them.
    static BACKUPS: RefCell<Vec<(Face, Font)>> = const { RefCell::new(Vec::new()) };
    /// The word lists of the scripts written without spaces, as far as the page has fetched them.
    static WORDS: RefCell<Vec<(WordList, Vec<u8>)>> = const { RefCell::new(Vec::new()) };
}

/// Takes a file the page fetched because a document needed it, by its name: a face that backs up the
/// fonts, or the word list of a script.
#[wasm_bindgen]
pub fn backup(name: &str, file: Vec<u8>) {
    let face = Face::ALL.into_iter().find(|face| face.file() == name);
    match WordList::ALL.into_iter().find(|list| list.file() == name) {
        Some(list) => WORDS.with_borrow_mut(|words| words.push((list, file))),
        None => BACKUPS.with_borrow_mut(|backups| backups.extend(face.map(|face| (face, Font::new(file.into(), 0))))),
    }
}

/// Writes a document in another format, from its `document.json`, `style.json` and `notes.json`. `format`
/// is what such a file's name ends in: `pdf`, `docx`, `html` or `md`. `assets` holds the pictures the
/// document shows, by their names in it, and the linked pictures the window shows, by their addresses. `created` is in seconds since 1970 began.
///
/// The format `let` is the document's own file: it takes its `history`, which is what `Model::save`
/// writes, and its `identity`, which is its id and when it was created as RFC 3339. With a `key` and the
/// `protection` it belongs to, as [`locked`] and [`opened`] give them, the file is protected. A copy is given an
/// identity of its own, so that the two never pass for one document written in two places.
///
/// Returns the file's name, its media type and its bytes. The name is `title` as a file can be called,
/// and `undefined` when nothing of the title can name a file. A PDF also tells the files of the faces it
/// would have set characters in that are shown as boxes, and of the word lists its lines would have ended
/// by, had [`backup`] handed them over.
#[wasm_bindgen]
#[allow(clippy::too_many_arguments, reason = "the arguments cross from the page one by one")]
pub fn exported(
    format: &str,
    title: &str,
    document: &str,
    style: &str,
    notes: &str,
    authors: Vec<String>,
    created: Option<f64>,
    assets: &Map,
    history: Option<Vec<u8>>,
    identity: Option<Vec<String>>,
    key: Option<Vec<u8>>,
    protection: Option<String>,
) -> Result<Array, JsError> {
    let (document, style) = (Document::from_json(document)?, Style::from_json(style)?);
    let mut asset =
        |name: &str| Some(Uint8Array::new(&assets.get(&name.into())).to_vec()).filter(|file| !file.is_empty());
    let name = letters_format::file_name(title);
    let lacking = Array::new();
    let (file, ending, kind) = match format {
        "pdf" => {
            let info = PdfInfo { title: title.to_owned(), authors, created: created.map(|seconds| seconds as u64) };
            // The fonts its writer chose come among the assets, and it is set in them as the window is.
            let mut faces = letters_fonts::bundled();
            let held = style.fonts().into_iter().filter_map(|font| asset(&font.asset));
            faces.extend(held.filter(|file| letters_fonts::is_font(file)).map(|file| Font::new(file.into(), 0)));
            let fonts = Fonts { faces };
            let mut backups = |uncovered: &[Uncovered]| {
                let (had, faces): (Vec<Face>, Vec<Font>) =
                    BACKUPS.with_borrow(|backups| backups.iter().cloned().unzip());
                let told = uncovered.iter().map(|one| (one.ch, one.emoji, one.lang.as_deref()));
                let lacks = |face: Face, ch: char| {
                    had.iter().zip(&faces).any(|(had, font)| *had == face && !has(&font.data, ch))
                };
                // A face the page has not handed over may have what these lack.
                wanted(&chosen(told, &had, lacks), &had).iter().for_each(|face| _ = lacking.push(&face.file().into()));
                Fonts { faces }
            };
            let mut words = |list: WordList| {
                let held =
                    WORDS.with_borrow(|words| words.iter().find(|(held, _)| *held == list).map(|held| held.1.clone()));
                if held.is_none() {
                    lacking.push(&list.file().into());
                }
                held
            };
            // The linked pictures the window shows come among the assets, by their addresses.
            let mut linked =
                |src: &str| Some(Uint8Array::new(&assets.get(&src.into())).to_vec()).filter(|file| !file.is_empty());
            let sources =
                PdfSources { backups: Some(&mut backups), words: Some(&mut words), linked: Some(&mut linked) };
            let pdf = to_pdf_with(&document, &style, fonts, &mut asset, &info, sources)?;
            (pdf, "pdf", "application/pdf")
        }
        "docx" => (
            to_docx(&document, &style, &Notes::from_json(notes)?, title, &mut asset),
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        "html" => (to_html(&document, &style, title, &mut asset).into_bytes(), "html", "text/html"),
        "md" => {
            let text = to_markdown(&document).into_bytes();
            // The Markdown names each picture by a path from its own folder. A name that climbs out of
            // that folder is not written, whatever the document says it holds.
            let inside = |entry: &String| entry.split(['/', '\\']).all(|part| !matches!(part, "" | "." | ".."));
            let pictures = markdown_assets(&document).into_iter().filter(inside);
            let pictures: Vec<_> = pictures.filter_map(|entry| Some((asset(&entry)?, entry))).collect();
            match pictures.is_empty() {
                true => (text, "md", "text/markdown"),
                // A page can hand over one file, so the pictures that belong beside the text come with it.
                false => {
                    let text = (text, format!("{}.md", name.as_deref().unwrap_or_default()));
                    (zipped(std::iter::once(text).chain(pictures))?, "zip", "application/zip")
                }
            }
        }
        "let" => {
            let Some([id, created]) = identity.and_then(|identity| <[String; 2]>::try_from(identity).ok()) else {
                return Err(JsError::new("the document came without its id"));
            };
            let mut package = Package { id, created, document, entries: BTreeMap::new() };
            package.set_style(&style);
            package.set_notes(&Notes::from_json(notes)?);
            let history = history.ok_or_else(|| JsError::new("the document came without its history"))?;
            package.entries.insert(OPLOG.into(), history);
            assets.for_each(&mut |file, name| {
                let file = Uint8Array::new(&file).to_vec();
                package.entries.extend(name.as_string().map(|name| (name, file)));
            });
            let mut file = Cursor::new(Vec::new());
            let lock = match (key, protection) {
                (Some(key), Some(protection)) => Some(lock(key, &protection)?),
                _ => None,
            };
            letters_format::write_locked(&mut file, &package, lock.as_ref())?;
            (file.into_inner(), "let", MIMETYPE)
        }
        _ => return Err(JsError::new("there is no such format")),
    };
    let name = name.map(|name| format!("{name}.{ending}"));
    Ok(Array::of4(&name.into(), &kind.into(), &Uint8Array::from(&file[..]), &lacking))
}

/// The lock of a key and the protection it belongs to, as the page holds them.
fn lock(mut key: Vec<u8>, protection: &str) -> Result<Lock, JsError> {
    let protection = Protection::from_json(&serde_json::from_str(protection)?)?;
    let bytes = <[u8; 32]>::try_from(key.as_slice());
    key.fill(0);
    Ok(Lock::with_key(protection, Key::from_bytes(bytes.map_err(|_| JsError::new("a key is 32 bytes"))?)))
}

/// Tries `password` on what a file says of its protection, and returns the file's key, or `undefined`
/// for a password that opens nothing. Slow, and takes the memory the file asks for, which a module
/// never gives back: the page runs it in a worker that ends with it.
#[wasm_bindgen]
pub fn unlocked(protection: &str, password: &str) -> Result<Option<Vec<u8>>, JsError> {
    let protection = Protection::from_json(&serde_json::from_str(protection)?)?;
    match Lock::open(&protection, password.as_bytes()) {
        Ok(lock) => Ok(Some(lock.key().with(|key| key.to_vec()))),
        Err(Error::WrongPassword) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Protects a document under `password` with a new key, made of `random`, which is [`RANDOM`] bytes of
/// the browser's generator. Returns the key and what a file is to say of its protection. For a worker,
/// as [`unlocked`] is.
#[wasm_bindgen]
pub fn locked(password: &str, random: Vec<u8>) -> Result<Array, JsError> {
    let random = <[u8; RANDOM]>::try_from(random).map_err(|_| JsError::new("too few random bytes"))?;
    let lock = Lock::new(password.as_bytes(), Cost::DEFAULT, &random)?;
    let key = lock.key().with(|key| Uint8Array::from(&key[..]));
    Ok(Array::of2(&key, &lock.protection().to_json().to_string().into()))
}

/// Files in one archive, each under its name and dated now.
fn zipped(files: impl Iterator<Item = (Vec<u8>, String)>) -> ZipResult<Vec<u8>> {
    let now = Date::new_0();
    let part = |part: u32| part as u8;
    let (day, time) = ((part(now.get_month() + 1), part(now.get_date())), (now.get_hours(), now.get_minutes()));
    // An archive keeps its files' dates as the person's own clock shows them.
    let dated = DateTime::from_date_and_time(now.get_full_year() as u16, day.0, day.1, part(time.0), part(time.1), 0);
    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(dated.unwrap_or_default());
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (file, name) in files {
        zip.start_file(name, options)?;
        zip.write_all(&file)?;
    }
    Ok(zip.finish()?.into_inner())
}

/// Reads a `.let` file for the editor to open. Returns its `document.json`, `style.json` and `notes.json`
/// as this build writes them, its history as `Model::prepare` takes it, its pictures by their names, and
/// its identity as [`exported`] takes it.
///
/// A style or notes that this build cannot read are `undefined`, as a newer build's may be, and so is the
/// history of a file that has none.
///
/// A protected file is read with its `key`, which [`unlocked`] derives. Without one, all that is returned
/// is what the file says of its protection, for [`unlocked`] to try a password on.
#[wasm_bindgen]
pub fn opened(file: Vec<u8>, key: Option<Vec<u8>>) -> Result<Array, JsError> {
    let said = letters_format::peek(Cursor::new(&file))?.protection.map(|protection| protection.to_json().to_string());
    let key = match (said, key) {
        (Some(said), None) => return Ok(Array::of1(&said.into())),
        (Some(said), Some(key)) => Some(lock(key, &said)?),
        (None, _) => None,
    };
    let mut file = Archive::open_with(Cursor::new(file), key.as_ref().map(Lock::key))?;
    let document = file.document()?.to_json();
    let style = match file.style() {
        Err(Error::Style(_)) => None,
        style => Some(style?.to_json()),
    };
    let notes = match file.notes() {
        Err(Error::Notes(_)) => None,
        notes => Some(notes?.to_json()),
    };
    let history = file.read(OPLOG)?.map(|history| Uint8Array::from(&history[..]));
    let assets = Map::new();
    let names: Vec<String> = file.names().filter(|name| name.starts_with(ASSETS)).map(str::to_owned).collect();
    for name in names {
        // A picture that cannot be read is treated as missing, and its description stands in for it.
        if let Ok(Some(picture)) = file.read(&name) {
            assets.set(&name.into(), &Uint8Array::from(&picture[..]));
        }
    }
    let identity = Array::of2(&file.manifest().id.as_str().into(), &file.manifest().created.as_str().into());
    let read: [JsValue; 6] =
        [document.into(), style.into(), notes.into(), history.into(), assets.into(), identity.into()];
    Ok(read.into_iter().collect())
}
