//! The `.let` container: a zip holding one document, its style, notes, assets and history.
//!
//! - [`Archive`] opens a file and reads its parts on demand, so first paint touches only what it needs.
//! - [`Package`] is everything that goes into a file. [`write`] turns it into bytes, and [`write_over`] does
//!   the same over an older copy, copying what did not change without recompressing it.
//! - [`save`] replaces a file on a shared folder without locks: read, merge, write beside, rename.
//! - [`WorkingCopy`] is a document in memory between saves, and merges with any other copy of it.
//! - [`Lock`] is the key of a password-protected file, whose entries are each encrypted. [`peek`] reads what
//!   such a file says in the clear.
//! - [`Journal`] keeps what a writer has not yet read back from the file, for the session after a crash.
//! - [`schema`] holds the JSON Schemas of the public entries.
//!
//! Nothing here touches the filesystem or the clock. The shell supplies readers, writers, ids and dates.

mod journal;
mod name;
mod protect;
mod save;
mod working;

use std::collections::BTreeMap;
use std::fmt;
use std::io::{Read, Seek, Write};

use letters_model::{Document, HistoryError, JsonError, Notes, Style};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub use journal::{Journal, Mark, Unsaved, is_journal, journal_name};
pub use name::{file_name, suggested_name};
pub use protect::{Cost, Key, Lock, Protection, RANDOM, Slot, Vault};
pub use save::{DiskCopy, Files, Replica, Save, Saved, Stamp, conflict_copy_of, save};
pub use working::{Check, OPLOG, Reading, Replayed, WorkingCopy};

/// The media type of a `.let` file, stored in its first entry.
pub const MIMETYPE: &str = "application/vnd.letters.document+zip";
/// The container version of a plain file. It rises only when an older build must not open or replace the
/// file, and a writer uses the lowest number a file needs, so older builds keep opening what they can.
pub const FORMAT: u32 = 1;
/// The container version of a password-protected file.
pub const PROTECTED: u32 = 2;
/// Rises for additions an older build can carry over without understanding them.
pub const MINOR: u32 = 0;
/// What wrote a file, for error messages and bug reports. Nothing decides on it.
pub const WRITER: &str = concat!("letters ", env!("CARGO_PKG_VERSION"));

pub const MANIFEST: &str = "manifest.json";
pub const DOCUMENT: &str = "document.json";
pub const STYLE: &str = "style.json";
pub const NOTES: &str = "notes.json";
/// Images and attachments, named by content hash.
pub const ASSETS: &str = "assets/";
/// Private to Letters. A file without it is still a complete document.
pub const HISTORY: &str = "history/";

#[derive(Debug)]
pub enum Error {
    /// Not a zip, or a damaged one.
    Zip(String),
    /// A zip, but not a `.let` file.
    NotLetters,
    /// The file needs a newer build.
    NewerFormat(u32),
    Missing(String),
    /// An entry's content does not match the hash its manifest records.
    HashMismatch(String),
    Manifest(String),
    Document(JsonError),
    Style(JsonError),
    Notes(JsonError),
    /// The history could not be read or merged.
    History(HistoryError),
    /// The file holds a different document, named here by its id.
    OtherDocument(String),
    /// The file holds changes that memory could not take in, so replacing it would lose them.
    Unmerged,
    /// The folder refused a read, a write or a rename.
    Files(String),
    /// The file is password-protected and no key was given. [`peek`] says how its key can be had.
    Protected,
    /// The password does not open the file.
    WrongPassword,
    /// The key is not the one the file is encrypted under, as after a password change elsewhere.
    WrongKey,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Zip(message) => write!(f, "the file is damaged or is not a zip: {message}"),
            Self::NotLetters => f.write_str("the file is not a Letters document"),
            Self::NewerFormat(v) => write!(f, "the file uses format {v}, which is newer than this build reads"),
            Self::Missing(name) => write!(f, "the file has no {name}"),
            Self::HashMismatch(name) => write!(f, "{name} does not match its recorded hash"),
            Self::Manifest(message) => write!(f, "{MANIFEST}: {message}"),
            Self::Document(error) => write!(f, "{DOCUMENT}: {error}"),
            Self::Style(error) => write!(f, "{STYLE}: {error}"),
            Self::Notes(error) => write!(f, "{NOTES}: {error}"),
            Self::History(error) => write!(f, "{HISTORY}: {error}"),
            Self::OtherDocument(id) => write!(f, "the file holds another document ({id})"),
            Self::Unmerged => f.write_str("the file holds changes that could not be merged"),
            Self::Files(message) => write!(f, "the folder could not be used: {message}"),
            Self::Protected => f.write_str("the file is protected by a password"),
            Self::WrongPassword => f.write_str("that password did not open the file"),
            Self::WrongKey => f.write_str("the file is protected by another password than the one in use"),
        }
    }
}

impl std::error::Error for Error {}

impl From<zip::result::ZipError> for Error {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Zip(error.to_string())
    }
}

impl From<std::io::Error> for Error {
    fn from(error: std::io::Error) -> Self {
        Self::Zip(error.to_string())
    }
}

/// The JSON Schemas of the public entries, as published with this format version.
pub mod schema {
    pub const MANIFEST: &str = include_str!("../schema/manifest.schema.json");
    pub const DOCUMENT: &str = include_str!("../schema/document.schema.json");
    pub const STYLE: &str = include_str!("../schema/style.schema.json");
    pub const NOTES: &str = include_str!("../schema/notes.schema.json");
}

/// What a file holds: its identity and the hash of each entry's content. `manifest.json` in a plain file. A
/// protected file keeps this sealed, and its `manifest.json` says only what [`Peek`] shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Manifest {
    /// The document's identity, shared by every copy of it.
    pub id: String,
    /// When the document was created, as RFC 3339.
    pub created: String,
    /// Above [`MINOR`] when a newer build wrote parts this one does not show. They are kept on save.
    pub minor: u32,
    /// Entry name to `sha256:<hex>`, for every entry but the mimetype and the manifest.
    pub hashes: BTreeMap<String, String>,
}

impl Manifest {
    fn hashes_json(&self) -> Value {
        self.hashes.iter().map(|(k, v)| (k.clone(), Value::from(v.as_str()))).collect()
    }

    /// `manifest.json` as written, which for a protected file leaves out what it holds.
    fn to_json(&self, protection: Option<&Protection>) -> String {
        let mut map = Map::new();
        map.insert("format".into(), protection.map_or(FORMAT, |_| PROTECTED).into());
        if self.minor > 0 {
            map.insert("minor".into(), self.minor.into());
        }
        map.insert("writer".into(), WRITER.into());
        map.insert("id".into(), self.id.as_str().into());
        map.insert("created".into(), self.created.as_str().into());
        match protection {
            Some(protection) => map.insert("protection".into(), protection.to_json()),
            None => map.insert("hashes".into(), self.hashes_json()),
        };
        pretty(Value::Object(map))
    }

    /// The sealed index of a protected file: what it holds, and where each entry is in the zip.
    fn to_index(&self, lock: &Lock) -> String {
        let place = |(name, hash): (&String, &String)| {
            let mut entry = Map::new();
            entry.insert("at".into(), lock.name(name).into());
            entry.insert("hash".into(), hash.as_str().into());
            (name.clone(), Value::Object(entry))
        };
        let mut map = Map::new();
        map.insert("id".into(), self.id.as_str().into());
        map.insert("created".into(), self.created.as_str().into());
        map.insert("entries".into(), self.hashes.iter().map(place).collect());
        pretty(Value::Object(map))
    }
}

fn pretty(value: Value) -> String {
    let mut out = serde_json::to_string_pretty(&value).expect("a JSON value always serialises");
    out.push('\n');
    out
}

/// What any `.let` file says of itself without a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Peek {
    pub format: u32,
    pub minor: u32,
    /// The app and version that last wrote the file. Empty for a file from before this was recorded.
    pub writer: String,
    pub id: String,
    /// RFC 3339.
    pub created: String,
    /// How the key of a password-protected file can be had. `None` for a plain file.
    pub protection: Option<Protection>,
    /// A plain file's hashes.
    hashes: BTreeMap<String, String>,
}

impl Peek {
    fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        let bad = |message: &str| Error::Manifest(message.into());
        let value: Value = serde_json::from_slice(bytes).map_err(|e| Error::Manifest(e.to_string()))?;
        let format = match value["format"].as_u64() {
            Some(format) if format > u64::from(PROTECTED) => return Err(Error::NewerFormat(format as u32)),
            Some(format) if format >= u64::from(FORMAT) => format as u32,
            _ => return Err(bad("expected a format version")),
        };
        let text = |key: &str| value[key].as_str().map(str::to_owned).ok_or_else(|| bad(&format!("expected {key}")));
        let minor = value["minor"].as_u64().map_or(0, |minor| u32::try_from(minor).unwrap_or(u32::MAX));
        let writer = value["writer"].as_str().unwrap_or_default().to_owned();
        let (protection, hashes) = if format == PROTECTED {
            (Some(Protection::from_json(&value["protection"])?), BTreeMap::new())
        } else {
            let hashes = value["hashes"].as_object().ok_or_else(|| bad("expected hashes"))?;
            // The mimetype and the manifest are never listed, so a line for either names no entry.
            let listed = hashes.iter().filter(|(name, _)| *name != "mimetype" && *name != MANIFEST);
            (None, listed.filter_map(|(name, hash)| Some((name.clone(), hash.as_str()?.to_owned()))).collect())
        };
        Ok(Self { format, minor, writer, id: text("id")?, created: text("created")?, protection, hashes })
    }
}

/// Reads what a file says of itself in the clear. This is how a shell learns that a file wants a password,
/// and what [`Lock::open`] needs to try one.
pub fn peek<R: Read + Seek>(reader: R) -> Result<Peek, Error> {
    Ok(head(reader)?.1)
}

fn head<R: Read + Seek>(reader: R) -> Result<(ZipArchive<R>, Peek), Error> {
    let mut zip = ZipArchive::new(reader)?;
    if raw(&mut zip, "mimetype")?.as_deref() != Some(MIMETYPE.as_bytes()) {
        return Err(Error::NotLetters);
    }
    let manifest = raw(&mut zip, MANIFEST)?.ok_or_else(|| Error::Missing(MANIFEST.into()))?;
    let peek = Peek::from_json(&manifest)?;
    Ok((zip, peek))
}

/// A protected file's key, and where the zip keeps each of its entries.
struct Sealed {
    lock: Lock,
    at: BTreeMap<String, String>,
}

/// The hash a manifest records for `bytes`.
pub fn hash(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// An open `.let` file. Entries are read, and checked against the manifest, only when asked for.
pub struct Archive<R> {
    zip: ZipArchive<R>,
    manifest: Manifest,
    writer: String,
    sealed: Option<Sealed>,
}

impl<R: Read + Seek> Archive<R> {
    /// Opens a plain file. A protected one answers [`Error::Protected`]: see [`Self::unlock`].
    pub fn open(reader: R) -> Result<Self, Error> {
        Self::open_with(reader, None)
    }

    /// Opens a file that `key` may be needed for. A plain file opens whatever the key.
    pub fn unlock(reader: R, key: &Key) -> Result<Self, Error> {
        Self::open_with(reader, Some(key))
    }

    pub fn open_with(reader: R, key: Option<&Key>) -> Result<Self, Error> {
        let (mut zip, peek) = head(reader)?;
        let Peek { minor, writer, id, created, protection, hashes, .. } = peek;
        let Some(protection) = protection else {
            return Ok(Self { manifest: Manifest { id, created, minor, hashes }, writer, zip, sealed: None });
        };
        let lock = Lock::with_key(protection, key.ok_or(Error::Protected)?.clone());
        // The index is the first thing the key is tried on, so a wrong key shows here and nowhere else.
        let index = raw(&mut zip, &lock.name(protect::INDEX))?.ok_or(Error::WrongKey)?;
        let index = lock.unseal(protect::INDEX, &index).ok_or(Error::WrongKey)?;
        let bad = |message: &str| Error::Manifest(message.into());
        let index: Value = serde_json::from_slice(&index).map_err(|e| Error::Manifest(e.to_string()))?;
        // The manifest is in the clear, so the index says again whose document this is.
        if index["id"] != id.as_str() || index["created"] != created.as_str() {
            return Err(bad("the document's id or creation date was changed"));
        }
        let entries = index["entries"].as_object().ok_or_else(|| bad("expected entries"))?;
        let mut hashes = BTreeMap::new();
        let mut at = BTreeMap::new();
        for (name, entry) in entries {
            let text = |key: &str| entry[key].as_str().map(str::to_owned).ok_or_else(|| bad("expected an entry"));
            hashes.insert(name.clone(), text("hash")?);
            at.insert(name.clone(), text("at")?);
        }
        let manifest = Manifest { id, created, minor, hashes };
        Ok(Self { manifest, writer, zip, sealed: Some(Sealed { lock, at }) })
    }

    /// The key and slots of a protected file. `None` for a plain one.
    pub fn lock(&self) -> Option<&Lock> {
        self.sealed.as_ref().map(|sealed| &sealed.lock)
    }

    /// The app and version that last wrote the file. Empty for a file from before this was recorded.
    pub fn writer(&self) -> &str {
        &self.writer
    }

    /// Whether a newer build wrote parts of this file that this one does not show.
    pub fn has_newer_parts(&self) -> bool {
        self.manifest.minor > MINOR
    }

    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The names of every entry the manifest lists.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.manifest.hashes.keys().map(String::as_str)
    }

    /// Whether the file holds the entry called `name`, which is not to say that it reads.
    fn holds(&self, name: &str) -> bool {
        self.place(name).is_some()
    }

    /// Where the zip keeps the entry called `name`, when it holds it.
    fn place(&self, name: &str) -> Option<usize> {
        let stored = match &self.sealed {
            Some(sealed) => sealed.at.get(name)?.as_str(),
            None => name,
        };
        self.zip.index_for_name(stored)
    }

    /// Reads one entry. `None` when the file does not have it.
    pub fn read(&mut self, name: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(expected) = self.manifest.hashes.get(name) else { return Ok(None) };
        let place = self.place(name);
        let mut bytes = raw_at(&mut self.zip, place)?.ok_or_else(|| Error::Missing(name.into()))?;
        if let Some(Sealed { lock, at }) = &self.sealed {
            let unsealed = lock.unseal(&at[name], &bytes);
            bytes = unsealed.ok_or_else(|| Error::HashMismatch(name.into()))?;
        }
        if &hash(&bytes) != expected {
            return Err(Error::HashMismatch(name.into()));
        }
        Ok(Some(bytes))
    }

    pub fn document(&mut self) -> Result<Document, Error> {
        let bytes = self.read(DOCUMENT)?.ok_or_else(|| Error::Missing(DOCUMENT.into()))?;
        Document::from_json(&text(DOCUMENT, bytes)?).map_err(Error::Document)
    }

    /// The document's style. A file without one takes the built-in style.
    pub fn style(&mut self) -> Result<Style, Error> {
        self.read(STYLE)?.map_or_else(|| Ok(Style::default()), |bytes| read_style(&bytes))
    }

    /// The document's notes. A file without any has none.
    pub fn notes(&mut self) -> Result<Notes, Error> {
        self.read(NOTES)?.map_or_else(|| Ok(Notes::default()), |bytes| read_notes(&bytes))
    }

    /// Reads the whole file.
    pub fn package(&mut self) -> Result<Package, Error> {
        let document = self.document()?;
        let names: Vec<String> = self.names().filter(|name| *name != DOCUMENT).map(str::to_owned).collect();
        let mut entries = BTreeMap::new();
        for name in names {
            let bytes = self.read(&name)?.expect("the manifest lists it");
            entries.insert(name, bytes);
        }
        Ok(Package { id: self.manifest.id.clone(), created: self.manifest.created.clone(), document, entries })
    }
}

fn text(name: &str, bytes: Vec<u8>) -> Result<String, Error> {
    String::from_utf8(bytes).map_err(|_| Error::Zip(format!("{name} is not UTF-8")))
}

fn read_style(bytes: &[u8]) -> Result<Style, Error> {
    Style::from_json(&text(STYLE, bytes.to_vec())?).map_err(Error::Style)
}

fn read_notes(bytes: &[u8]) -> Result<Notes, Error> {
    Notes::from_json(&text(NOTES, bytes.to_vec())?).map_err(Error::Notes)
}

fn raw<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str) -> Result<Option<Vec<u8>>, Error> {
    let index = zip.index_for_name(name);
    raw_at(zip, index)
}

fn raw_at<R: Read + Seek>(zip: &mut ZipArchive<R>, index: Option<usize>) -> Result<Option<Vec<u8>>, Error> {
    let Some(index) = index else { return Ok(None) };
    let mut file = zip.by_index(index)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(Some(bytes))
}

/// Everything that goes into a `.let` file.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub id: String,
    /// RFC 3339.
    pub created: String,
    pub document: Document,
    /// Every other entry by name: [`STYLE`], [`NOTES`], and those under [`ASSETS`] and [`HISTORY`].
    pub entries: BTreeMap<String, Vec<u8>>,
}

impl Package {
    /// The style in [`STYLE`]. A package without one takes the built-in style.
    pub fn style(&self) -> Result<Style, Error> {
        self.entries.get(STYLE).map_or_else(|| Ok(Style::default()), |bytes| read_style(bytes))
    }

    pub fn set_style(&mut self, style: &Style) {
        self.entries.insert(STYLE.into(), style.to_json().into_bytes());
    }

    /// The notes in [`NOTES`]. A package without any has none.
    pub fn notes(&self) -> Result<Notes, Error> {
        self.entries.get(NOTES).map_or_else(|| Ok(Notes::default()), |bytes| read_notes(bytes))
    }

    pub fn set_notes(&mut self, notes: &Notes) {
        self.entries.insert(NOTES.into(), notes.to_json().into_bytes());
    }
}

/// Writes a plain `.let` file. The same package always produces the same bytes.
pub fn write<W: Write + Seek>(writer: W, package: &Package) -> Result<(), Error> {
    write_locked(writer, package, None)
}

/// Writes a `.let` file, password-protected when `lock` is given. The same package and lock always produce
/// the same bytes.
pub fn write_locked<W: Write + Seek>(writer: W, package: &Package, lock: Option<&Lock>) -> Result<(), Error> {
    let base = None::<&mut Archive<std::io::Empty>>;
    Plan::new(package, base.as_deref(), |_| false, lock).write(writer, base)
}

/// Writes a `.let` file over an older copy of it, at disk speed where nothing changed.
///
/// An entry the older copy already holds under the same name and hash is copied across still compressed. An
/// entry of the older copy that the package does not hold is carried over the same way when `keep` says so,
/// which lets a save leave large assets unread. An entry its manifest lists and it lacks is left out.
///
/// The new file is protected as the older copy is, with the same key.
pub fn write_over<W: Write + Seek, R: Read + Seek>(
    writer: W,
    package: &Package,
    base: &mut Archive<R>,
    keep: impl Fn(&str) -> bool,
) -> Result<(), Error> {
    let lock = base.lock().cloned();
    Plan::new(package, Some(&*base), keep, lock.as_ref()).write(writer, Some(base))
}

/// What a write will hold: the manifest, and the content of each entry that is not copied from the older file.
pub(crate) struct Plan<'a> {
    pub(crate) manifest: Manifest,
    document: Vec<u8>,
    package: &'a Package,
    lock: Option<&'a Lock>,
}

impl<'a> Plan<'a> {
    pub(crate) fn new<R: Read + Seek>(
        package: &'a Package,
        base: Option<&Archive<R>>,
        keep: impl Fn(&str) -> bool,
        lock: Option<&'a Lock>,
    ) -> Self {
        let document = package.document.to_json().into_bytes();
        // Only what the older file holds can be carried over. A manifest may list an entry the file lacks.
        let listed = base.into_iter().flat_map(|base| base.manifest.hashes.iter().map(move |entry| (base, entry)));
        let kept = listed.filter(|(base, (name, _))| base.holds(name) && keep(name)).map(|(_, entry)| entry);
        let mut hashes: BTreeMap<String, String> = kept.map(|(name, hash)| (name.clone(), hash.clone())).collect();
        hashes.extend(package.entries.iter().map(|(name, bytes)| (name.clone(), hash(bytes))));
        hashes.insert(DOCUMENT.into(), hash(&document));
        // A newer build's number stays, since its parts are carried over.
        // The comparison matters once this build's own number is above zero.
        #[allow(clippy::unnecessary_min_or_max)]
        let minor = base.map_or(MINOR, |base| base.manifest.minor.max(MINOR));
        let manifest = Manifest { id: package.id.clone(), created: package.created.clone(), minor, hashes };
        Self { manifest, document, package, lock }
    }

    /// Whether `base` already is the file this would write.
    pub(crate) fn matches<R: Read + Seek>(&self, base: &Archive<R>) -> bool {
        base.manifest == self.manifest && base.lock() == self.lock
    }

    pub(crate) fn write<W: Write + Seek, R: Read + Seek>(
        &self,
        writer: W,
        mut base: Option<&mut Archive<R>>,
    ) -> Result<(), Error> {
        // A fixed timestamp keeps the output reproducible.
        let stored = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Stored)
            .last_modified_time(zip::DateTime::default());
        let deflated = stored.compression_method(CompressionMethod::Deflated);

        let mut zip = ZipWriter::new(writer);
        // The mimetype comes first and uncompressed, so the file can be recognised from its first bytes.
        zip.start_file("mimetype", stored)?;
        zip.write_all(MIMETYPE.as_bytes())?;
        zip.start_file(MANIFEST, deflated)?;
        zip.write_all(self.manifest.to_json(self.lock.map(Lock::protection)).as_bytes())?;
        if let Some(lock) = self.lock {
            zip.start_file(lock.name(protect::INDEX), stored)?;
            zip.write_all(&lock.seal(protect::INDEX, self.manifest.to_index(lock).as_bytes()))?;
        }
        for (name, hash) in &self.manifest.hashes {
            // An entry is copied as it lies only from a file under the same key, or from plain to plain.
            let alike = base.as_deref_mut().filter(|base| base.lock().map(Lock::key) == self.lock.map(Lock::key));
            let unchanged = alike.filter(|base| base.manifest.hashes.get(name) == Some(hash));
            let copied = unchanged.and_then(|base| base.place(name).map(|index| (base, index)));
            if let Some((base, index)) = copied {
                zip.raw_copy_file_touch(base.zip.by_index_raw(index)?, zip::DateTime::default(), None)?;
                continue;
            }
            let carried;
            let bytes = match (name.as_str(), self.package.entries.get(name), base.as_deref_mut()) {
                (DOCUMENT, ..) => &self.document,
                (_, Some(bytes), _) => bytes,
                // Carried over from a file under another key or none, so it is read and written anew.
                (name, None, Some(base)) => {
                    carried = base.read(name)?.ok_or_else(|| Error::Missing(name.into()))?;
                    &carried
                }
                (name, None, None) => return Err(Error::Missing(name.into())),
            };
            match self.lock {
                Some(lock) => {
                    let place = lock.name(name);
                    let sealed = lock.seal(&place, bytes);
                    zip.start_file(place, stored)?;
                    zip.write_all(&sealed)?;
                }
                None => {
                    zip.start_file(name, deflated)?;
                    zip.write_all(bytes)?;
                }
            }
        }
        zip.finish()?;
        Ok(())
    }
}
