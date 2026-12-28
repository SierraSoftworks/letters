use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Allows, Role};

/// Whose a space is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpaceKind {
    /// The person's own, made when they first signed in.
    Personal,
    /// A folder the server's owner named, which groups of people reach.
    Shared,
}

/// A named folder of documents. Where it is kept is the server's business and is never told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Space {
    /// Names the space in an address.
    pub id: String,
    pub name: String,
    pub kind: SpaceKind,
    /// What the session may do with the documents in it.
    pub role: Role,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    Folder,
    Document,
}

/// What a file table marks an entry with beside its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tag {
    /// A copy a sync tool left when two devices wrote at once, of the document at this path in the same
    /// space. It waits to be merged.
    ConflictCopy { of: String },
    /// Import notes nobody has settled yet.
    ImportNotes { count: u32 },
    /// Who has it open to edit now, by the names they sign with.
    Editing { people: Vec<String> },
    /// Shared with this many people or groups beyond its space. Told to whoever says who it is shared with.
    Shared { with: u32 },
    /// This many links lead to it.
    Links { count: u32 },
    /// The file could not be read as a document.
    Damaged,
    /// Not a document yet: a Markdown or a Word file kept among the documents, which
    /// [`paths::import_file`](crate::paths::import_file) makes one of. Its [`Entry::name`] has its ending
    /// and it has no id. `beside` is the path of the document in the same folder that has its name, which
    /// a file table lists it under.
    Unimported {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        beside: Option<String>,
    },
    /// A tag this build does not know.
    #[serde(other)]
    Unknown,
}

/// A folder or a document in a space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub kind: EntryKind,
    /// The name to show: a document's without its `.let`.
    pub name: String,
    /// The [`Space::id`] it is in. `None` for a document that reaches the session only through a share,
    /// which is opened by its id alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    /// Where it is in its space: the names of its folders and its own file name, joined by `/`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// A document's id, which every copy of it shares and a rename or a move leaves alone. `None` for a
    /// folder, and for a file that could not be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// When the document was made, as its manifest records it in RFC 3339.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    /// When it was last written in. That is when its file was last written, unless the file was written
    /// long after the newest edit or comment it holds, as a copy is and a document made of an older file:
    /// such a document is as old as what it holds.
    pub modified: u64,
    /// What the session may do with it.
    pub role: Role,
    /// Everyone who has edited the document, read from its history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contributors: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<Tag>,
    /// The document is protected with a password. The server then knows nothing of what is in it: who
    /// wrote it, or when it was last written in.
    #[serde(default, skip_serializing_if = "no")]
    pub protected: bool,
}

/// A document or a folder in the trash of a space.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trashed {
    pub kind: EntryKind,
    /// The name it had, to show.
    pub name: String,
    /// The [`Space::id`] whose trash it is in.
    pub space: String,
    /// The folder it was in, by its path in the space. Empty for the top of the space, and for a file
    /// that some other program put in the trash.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// What names it in the trash, to have it back with: see [`paths::put_back`](crate::paths::put_back).
    pub file: String,
    /// When it was thrown away.
    pub thrown: u64,
    /// What the session may do in its space. Whoever edits there may put it back.
    pub role: Role,
}

/// What a folder holds: its folders first, then its documents, each by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listing {
    pub space: Space,
    /// The folder listed, as [`Entry::path`] writes it. Empty for the space itself.
    #[serde(default)]
    pub path: String,
    pub entries: Vec<Entry>,
}

/// A document to start, sent to [`paths::documents`](crate::paths::documents).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewDocument {
    /// The folder to start it in, as [`Entry::path`] writes it.
    #[serde(default)]
    pub folder: String,
    /// `None` is "Untitled", until the document's first heading names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// When what the document will hold was made, in RFC 3339, for one that is made of an older file.
    /// `None`, or a time that has not come yet, is now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
}

/// A folder to make, sent to [`paths::folders`](crate::paths::folders).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewFolder {
    #[serde(default)]
    pub parent: String,
    pub name: String,
}

/// A new name for a document or a folder, as it is shown. Where a file of that name is in the way the
/// answer is [`Code::NameTaken`](crate::Code::NameTaken).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rename {
    pub name: String,
}

/// Another folder for a document or a folder, in its own space or another the session may edit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub space: String,
    #[serde(default)]
    pub folder: String,
}

/// How a document's remote loads are treated for this session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    Trusted,
    /// It reads and edits as normal. Remote pictures, links and merges are held back until the person
    /// trusts it.
    Safe,
}

/// A document ready to edit: what a shell needs besides the file to open it and join its room.
///
/// A page the server composes for a browser carries it beside `document.json`, with `style` and `notes`
/// filled in, so that the editor starts without a request. The desktop app asks for it at
/// [`paths::document`](crate::paths::document) and for the file at [`paths::file`](crate::paths::file).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Opened {
    pub id: String,
    /// As the manifest records it, in RFC 3339.
    pub created: String,
    /// The name to show.
    pub name: String,
    /// Whether the name is the document's own. One started without a name is called "Untitled" until
    /// its first heading names it, which a shell does at [`paths::rename`](crate::paths::rename).
    #[serde(default = "yes")]
    pub named: bool,
    /// Where it is, for a session that reaches it through a space: see [`Entry::space`] and [`Entry::path`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    pub role: Role,
    /// The name this session's edits are signed with.
    pub author: String,
    /// The address of the document's socket, from the server's root. The replica that joins is new for
    /// every session, and is kept nowhere.
    pub socket: String,
    pub trust: Trust,
    /// What may be taken away. Everything, but for a link's reader.
    pub allows: Allows,
    /// The session reaches the document by a share link alone, with no role of its own in it. A shell
    /// then shows no history, and a copy it saves is the document as it stands. A courtesy and not a
    /// wall: the history still crosses the socket. A link for a reader opens no shell at all: the server
    /// shows its visitor the page to read, and refuses them the socket.
    #[serde(default, skip_serializing_if = "no")]
    pub by_link: bool,
    /// Whether the server's owner lets a shell use its writing assistant in the documents kept here. Where
    /// they do not, a shell shows nothing of the assistant in this one and sends nothing of it to a service.
    #[serde(default = "yes")]
    pub assistant: bool,
    /// The revision the person last read the document up to, on whatever device, as a shell said it at
    /// [`paths::seen`](crate::paths::seen). None on a first visit, and for a link's own visitor, who has
    /// no account to keep it by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<String>,
    /// The document's `style.json`. In a page only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Value>,
    /// The document's `notes.json`. In a page only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<Value>,
    /// What the manifest of a password-protected document says of its key: what a shell derives the key
    /// from, with the password. `None` for a plain document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<Value>,
    /// The document is protected and this sign-in has not handed over its key, so nothing of what it
    /// holds was sent, and its socket and file are refused as [`Code::Locked`](crate::Code::Locked).
    /// A shell asks for the password, derives the key itself and sends it to
    /// [`paths::unlock`](crate::paths::unlock). The password never reaches the server.
    #[serde(default, skip_serializing_if = "no")]
    pub locked: bool,
}

/// The key of a protected document, sent to [`paths::unlock`](crate::paths::unlock). The server tries it
/// on the file, and keeps it in guarded memory for this sign-in until the sign-in ends.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unlock {
    /// The 32 bytes of the key, as 64 hexadecimal digits.
    pub key: String,
}

/// The password a document has from now on, sent to [`paths::protection`](crate::paths::protection) by
/// someone who edits the document's space. The device makes both from the password, which never reaches the server.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Protect {
    /// The 32 bytes of the key the document is sealed under from now on, as 64 hexadecimal digits.
    pub key: String,
    /// How a password opens that key, as the document's manifest then says it.
    pub protection: serde_json::Value,
}

/// The header that carries the key of a protected file a device hands over, as 64 hexadecimal digits.
pub const KEY_HEADER: &str = "letters-key";

/// Where the person read a document up to, sent to [`paths::seen`](crate::paths::seen).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    /// The document's revision as its model writes it. The server keeps it and does not read it.
    pub revision: String,
}

fn yes() -> bool {
    true
}

fn no(flag: &bool) -> bool {
    !flag
}

/// An address for the server to fetch on a document's behalf: a page a browser may not read itself, sent
/// to [`paths::fetch_preview`](crate::paths::fetch_preview), or a picture, sent to
/// [`paths::fetch_picture`](crate::paths::fetch_picture) and answered with its bytes.
///
/// The server fetches only what its own trusted sources and the fetch rules of safe mode allow, and sends
/// nothing of the session along.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fetch {
    pub url: String,
    /// The person asked for this one themselves. Otherwise only a trusted source is fetched, as when a
    /// document opens: one of the server's, or one of the person's own
    /// ([`paths::OWN_SOURCES`](crate::paths::OWN_SOURCES)).
    #[serde(default)]
    pub asked: bool,
}

/// What the page behind a link says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The whole address of the page's picture, to fetch in turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
}

/// A format the server writes a document in, at [`paths::export`](crate::paths::export).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Export {
    Pdf,
    /// A Word file.
    Docx,
    /// The text alone, or a zip of it with the pictures it names beside it.
    Markdown,
    /// One web page that holds its pictures.
    Html,
}

impl Export {
    pub const ALL: [Self; 4] = [Self::Pdf, Self::Docx, Self::Markdown, Self::Html];

    /// What an address calls the format.
    pub fn name(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Docx => "docx",
            Self::Markdown => "md",
            Self::Html => "html",
        }
    }

    /// The format an address calls `name`.
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.name() == name)
    }
}
