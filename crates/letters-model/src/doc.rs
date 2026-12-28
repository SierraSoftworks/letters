use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Align;

/// The `document.json` format version this build reads and writes.
pub const FORMAT: u32 = 1;

/// The folder of a file that holds what its document shows by name, such as pictures.
pub(crate) const ASSETS: &str = "assets/";

/// Fields this build does not know, kept so that a newer client's content survives a save.
pub type Extra = BTreeMap<String, Value>;

/// A block's stable identity, unique within its document.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlockId(Arc<str>);

impl BlockId {
    pub fn new(id: impl AsRef<str>) -> Self {
        Self(id.as_ref().into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BlockId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for BlockId {
    fn from(id: &str) -> Self {
        Self::new(id)
    }
}

/// The tree stored in `document.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    /// A BCP 47 tag such as `en-GB`.
    pub language: String,
    /// Words every copy of this document accepts as spelled correctly.
    pub dictionary: BTreeSet<String>,
    /// The front matter of the file the document came from, if it had any.
    pub properties: Option<Properties>,
    /// What is kept of the pages the text links to, by address as a link writes it, so that a link shows
    /// its page without the network. One whose address no link names is shown nowhere. It stays while the
    /// history does, so that a link brought back has its preview: see [`Document::prune_previews`].
    pub previews: BTreeMap<String, Preview>,
    pub blocks: Vec<Block>,
    pub extra: Extra,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            language: "en".into(),
            dictionary: BTreeSet::new(),
            properties: None,
            previews: BTreeMap::new(),
            blocks: Vec::new(),
            extra: Extra::new(),
        }
    }
}

/// A document's properties as their source, so that they go back into a file exactly as they came out
/// of one. Nothing in the model reads inside them.
#[derive(Clone, Debug, PartialEq)]
pub struct Properties {
    pub format: PropertiesFormat,
    /// The text between the fences, with `\n` line endings.
    pub source: String,
    pub extra: Extra,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertiesFormat {
    Yaml,
    Toml,
}

/// What a fetch found of the page a link leads to. It is fetched when a writer asks, never to show it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Preview {
    /// The page's title, on one line.
    pub title: Option<String>,
    pub description: Option<String>,
    /// The page's picture, by its name among the file's assets, such as `assets/<sha256>.jpg`. It is
    /// never an address, so showing a preview loads nothing.
    pub image: Option<String>,
    pub extra: Extra,
}

impl Preview {
    /// Whether it holds nothing, which is not kept.
    pub fn is_empty(&self) -> bool {
        self.title.is_none() && self.description.is_none() && self.image.is_none() && self.extra.is_empty()
    }

    /// Whether the fields hold what `document.json` accepts for them.
    pub fn sound(&self) -> bool {
        told(&self.title, &self.description, &self.image)
    }
}

/// Whether an address or a title is one line that says something.
pub(crate) fn line(text: &str) -> bool {
    !text.is_empty() && !text.contains(['\n', '\r'])
}

/// Whether what a preview tells of its page is what `document.json` accepts, for a card and for a link's.
fn told(title: &Option<String>, description: &Option<String>, image: &Option<String>) -> bool {
    // What a preview lacks is left out, so that it has one spelling.
    let given = description.as_deref().is_none_or(|text| !text.is_empty());
    let stored = image.as_deref().is_none_or(|image| image.starts_with(ASSETS) && line(image));
    title.as_deref().is_none_or(line) && given && stored
}

impl Document {
    /// Finds a block anywhere in the tree.
    pub fn block(&self, id: &BlockId) -> Option<&Block> {
        fn find<'a>(blocks: &'a [Block], id: &BlockId) -> Option<&'a Block> {
            blocks.iter().find_map(|b| if &b.id == id { Some(b) } else { find(b.body.blocks(), id) })
        }
        find(&self.blocks, id)
    }

    /// The headings a table of contents lists, in order: those with text, no deeper than its `levels`,
    /// that come after it. A table that no heading with text follows lists every such heading but the
    /// title, which is the first Heading 1. Empty for a block that is no table of contents.
    ///
    /// Whatever shows or exports a table asks here, so that all of them list the same lines.
    pub fn contents(&self, table: &BlockId) -> Vec<&Block> {
        let level = |block: &Block| match block.kind {
            BlockKind::Heading { level } if !block.plain_text().trim().is_empty() => Some(level),
            _ => None,
        };
        let blocks: Vec<&Block> = self.walk().collect();
        let Some(at) = blocks.iter().position(|block| block.id == *table) else { return Vec::new() };
        let BlockKind::TableOfContents { levels } = blocks[at].kind else { return Vec::new() };
        let after = &blocks[at + 1..];
        let (from, title) = match after.iter().any(|block| level(block).is_some()) {
            true => (after, None),
            false => (&blocks[..], blocks.iter().find(|block| level(block) == Some(1))),
        };
        let listed = |block: &&Block| level(block).is_some_and(|level| level <= levels);
        let title = title.map(|title| &title.id);
        from.iter().copied().filter(listed).filter(|block| Some(&block.id) != title).collect()
    }

    /// The names of the assets the document shows: the pictures of its figures, of its link previews, and
    /// of the previews a link in the text names.
    ///
    /// Whatever writes a file without its history asks here for what to carry, so that none leaves one out.
    pub fn assets(&self) -> BTreeSet<&str> {
        fn shown(block: &Block) -> Option<&str> {
            match &block.kind {
                BlockKind::Figure { asset, .. } => asset.as_deref(),
                BlockKind::LinkPreview { image, .. } => image.as_deref(),
                _ => None,
            }
        }
        let linked = self.linked();
        let named = self.previews.iter().filter(|(url, _)| linked.contains(url.as_str()));
        let hovered = named.filter_map(|(_, preview)| preview.image.as_deref());
        self.walk().filter_map(shown).chain(hovered).collect()
    }

    /// Takes out the previews whose address no link in the text names. For a copy without a history:
    /// one that keeps its history keeps them, since an undo or an older version may bring the link back.
    pub fn prune_previews(&mut self) {
        let linked: BTreeSet<String> = self.linked().into_iter().map(str::to_owned).collect();
        self.previews.retain(|url, _| linked.contains(url));
    }

    /// The addresses the links in the text lead to.
    fn linked(&self) -> BTreeSet<&str> {
        let runs = self.walk().flat_map(|block| block.body.runs());
        runs.filter_map(|run| run.link.as_deref()).collect()
    }

    /// Every block in document order, parents before their children.
    pub fn walk(&self) -> impl Iterator<Item = &Block> {
        fn push<'a>(blocks: &'a [Block], out: &mut Vec<&'a Block>) {
            for b in blocks {
                out.push(b);
                push(b.body.blocks(), out);
            }
        }
        let mut out = Vec::new();
        push(&self.blocks, &mut out);
        out.into_iter()
    }

    /// The document without the prompts and marks of what an assistant wrote, whose blocks stand on their
    /// own. This is what an export writes.
    pub fn plain(&self) -> Cow<'_, Self> {
        match plain(&self.blocks) {
            Cow::Borrowed(_) => Cow::Borrowed(self),
            Cow::Owned(blocks) => Cow::Owned(Self { blocks, ..self.clone() }),
        }
    }
}

/// The same of `blocks` alone.
pub fn plain(blocks: &[Block]) -> Cow<'_, [Block]> {
    fn free(block: Block, out: &mut Vec<Block>) {
        if matches!(block.kind, BlockKind::Generated(_)) {
            block.freed().into_iter().for_each(|child| free(child, out));
            return;
        }
        let body = match block.body {
            Body::Blocks(children) => {
                let mut kept = Vec::with_capacity(children.len());
                children.into_iter().for_each(|child| free(child, &mut kept));
                Body::Blocks(kept)
            }
            body => body,
        };
        out.push(Block { body, ..block });
    }
    fn any(blocks: &[Block]) -> bool {
        blocks.iter().any(|block| matches!(block.kind, BlockKind::Generated(_)) || any(block.body.blocks()))
    }
    if !any(blocks) {
        return Cow::Borrowed(blocks);
    }
    let mut out = Vec::with_capacity(blocks.len());
    blocks.iter().cloned().for_each(|block| free(block, &mut out));
    Cow::Owned(out)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub id: BlockId,
    pub kind: BlockKind,
    pub body: Body,
    /// A BCP 47 tag, for a block in another language than the document's. Its children take it too.
    pub lang: Option<String>,
    /// Whether the block starts a new page.
    pub page_break: bool,
    pub extra: Extra,
}

impl Block {
    /// A block of `kind` with the empty body that kind takes.
    pub fn new(id: impl Into<BlockId>, kind: BlockKind) -> Self {
        let body = match kind.shape() {
            BodyShape::Text => Body::Text(Vec::new()),
            BodyShape::Blocks => Body::Blocks(Vec::new()),
            BodyShape::None => Body::None,
        };
        Self { id: id.into(), kind, body, lang: None, page_break: false, extra: Extra::new() }
    }

    /// A text block holding one unmarked run.
    pub fn text(id: impl Into<BlockId>, kind: BlockKind, text: impl Into<String>) -> Self {
        let mut block = Self::new(id, kind);
        debug_assert_eq!(block.kind.shape(), BodyShape::Text);
        block.body = Body::Text(vec![Run::plain(text)]);
        block
    }

    /// The blocks inside this one as they read in its place, with the language and the page break they had
    /// from it.
    pub fn freed(self) -> Vec<Self> {
        let Body::Blocks(mut children) = self.body else { return Vec::new() };
        for child in &mut children {
            child.lang = child.lang.take().or_else(|| self.lang.clone());
        }
        if let Some(first) = children.first_mut() {
            first.page_break |= self.page_break;
        }
        children
    }

    /// The block's text with marks dropped. Empty for a block that holds no text.
    pub fn plain_text(&self) -> String {
        self.body.runs().iter().map(|r| r.text.as_str()).collect()
    }
}

/// A block's type and the fields that belong to that type.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockKind {
    Paragraph,
    /// `level` runs from 1 to 4.
    Heading {
        level: u8,
    },
    /// One item of a list. Consecutive items form the list, and `depth` nests them.
    ListItem {
        list: ListKind,
        depth: u8,
    },
    /// `language` is kept as written, so an unknown one survives.
    Code {
        language: Option<String>,
    },
    /// Display maths. Its text is the TeX source, and marks on it mean nothing.
    Formula,
    Quote,
    /// A boxed note. `tone` is its preset, and the rest are a writer's own choices over it.
    Callout {
        tone: Tone,
        /// The line that heads it. `None` is the tone's own, and an empty one shows no title.
        title: Option<String>,
        /// The name of its icon, one of [`Tone::ICONS`] or `none`. `None` is the tone's own, and a
        /// name this build does not know is kept and drawn as the tone's.
        icon: Option<String>,
        /// Its colour as `#rrggbb`, written for a light page. `None` is the tone's own.
        color: Option<String>,
    },
    /// What an assistant wrote to an author's prompt. It holds ordinary blocks, and draws nothing around
    /// them, so that they read and export as if the author had written them.
    Generated(Box<Generated>),
    Divider,
    /// A line in the caption style, as under a gallery.
    Caption,
    /// A picture, with its caption as its text. Exactly one of `asset` and `src` is set.
    Figure {
        /// The picture's name among the file's assets, such as `assets/<sha256>.png`.
        asset: Option<String>,
        /// The `https` address of a picture that is still remote.
        src: Option<String>,
        /// What the picture shows, for a reader who cannot see it.
        alt: String,
        /// The size it is shown at, in points. Both are above 0.
        width: f32,
        height: f32,
        /// Whether its caption opens with a generated "Figure N:".
        numbered: bool,
    },
    /// Pictures shown together. Holds figures and their one caption, which comes last. A merge can
    /// leave more captions than one, anywhere among the figures.
    Gallery {
        numbered: bool,
    },
    /// Holds rows, which hold cells. `columns` aligns each column, and `header` says the first row heads
    /// them. A merge can leave a row with fewer or more cells than there are columns: a missing cell
    /// reads as empty, and a column past the last one named aligns to the start.
    Table {
        columns: Vec<Align>,
        header: bool,
    },
    TableRow,
    /// One cell of a row, holding text.
    TableCell,
    /// A list of the document's headings, made where it is shown and never stored. See
    /// [`Document::contents`].
    TableOfContents {
        /// The deepest heading level it lists, from 1 to 4.
        levels: u8,
    },
    /// A link shown as a card. What it shows of the page was fetched once, when a writer asked for it,
    /// so that it reads without the network. One with a `url` alone has not been fetched.
    LinkPreview {
        /// The address the card leads to, on one line.
        url: String,
        /// The page's title, on one line.
        title: Option<String>,
        description: Option<String>,
        /// The page's picture, by its name among the file's assets, such as `assets/<sha256>.jpg`.
        /// It is never an address, so showing a preview loads nothing.
        image: Option<String>,
    },
    /// A type this build does not know. Its fields sit in [`Block::extra`] and are written back verbatim.
    Unknown {
        type_name: String,
    },
}

impl BlockKind {
    /// A callout as its tone alone makes it.
    pub const fn callout(tone: Tone) -> Self {
        Self::Callout { tone, title: None, icon: None, color: None }
    }

    pub fn shape(&self) -> BodyShape {
        match self {
            Self::Paragraph | Self::Heading { .. } | Self::ListItem { .. } => BodyShape::Text,
            Self::Code { .. } | Self::Formula => BodyShape::Text,
            Self::Caption | Self::Figure { .. } | Self::TableCell => BodyShape::Text,
            Self::Quote | Self::Callout { .. } | Self::Generated(_) => BodyShape::Blocks,
            Self::Gallery { .. } | Self::Table { .. } | Self::TableRow => BodyShape::Blocks,
            Self::Divider | Self::TableOfContents { .. } | Self::LinkPreview { .. } => BodyShape::None,
            // Whatever a type this build does not know holds stays among its other fields.
            Self::Unknown { .. } => BodyShape::None,
        }
    }

    /// Whether a block of this kind may hold a child of that kind. A gallery, a table and a row take
    /// only their own parts, and the document never shows them holding anything else: a block that a
    /// merge put there sits after them. A type this build does not know is taken anywhere, since a
    /// newer build may allow it there.
    pub fn admits(&self, child: &Self) -> bool {
        let fits = match self {
            Self::Gallery { .. } => matches!(child, Self::Figure { .. } | Self::Caption),
            Self::Table { .. } => matches!(child, Self::TableRow),
            Self::TableRow => matches!(child, Self::TableCell),
            _ => true,
        };
        self.shape() == BodyShape::Blocks && (fits || matches!(child, Self::Unknown { .. }))
    }

    /// Whether the kind's fields hold what `document.json` accepts for them.
    pub fn sound(&self) -> bool {
        match self {
            Self::Heading { level } => (1..=4).contains(level),
            Self::Figure { asset, src, width, height, .. } => {
                asset.is_some() != src.is_some() && [width, height].iter().all(|size| size.is_finite() && **size > 0.0)
            }
            Self::Callout { title, icon, color, .. } => {
                let line = |text: &Option<String>| text.as_deref().is_none_or(|text| !text.contains(['\n', '\r']));
                line(title) && line(icon) && color.as_deref().is_none_or(crate::style::is_color)
            }
            Self::TableOfContents { levels } => (1..=4).contains(levels),
            Self::LinkPreview { url, title, description, image } => line(url) && told(title, description, image),
            _ => true,
        }
    }
}

/// Where the content of a [`BlockKind::Generated`] came from. All but the prompt can be empty, when it is
/// not known.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Generated {
    pub prompt: String,
    /// The assistant that wrote it, such as `Claude`.
    pub assistant: String,
    /// The model it ran on, as its service names it.
    pub model: String,
    /// Who asked for it.
    pub author: String,
    /// When it was written, as RFC 3339.
    pub created: String,
    /// The [`digest`](Self::digest_of) of the blocks as they were written, which tells whether anyone has
    /// changed them since.
    pub digest: String,
}

impl Generated {
    /// A digest of what `blocks` hold, whatever their ids are.
    pub fn digest_of(blocks: &[Block]) -> String {
        fn nameless(block: &mut Block) {
            block.id = BlockId::new("");
            if let Body::Blocks(children) = &mut block.body {
                children.iter_mut().for_each(nameless);
            }
        }
        // As a history gives them back, since that is how they are read the next time.
        let mut blocks = crate::flat::normal(blocks.to_vec()).blocks;
        blocks.iter_mut().for_each(nameless);
        let json = serde_json::Value::Array(blocks.iter().map(Block::to_value).collect()).to_string();
        Sha256::digest(json).iter().take(16).map(|byte| format!("{byte:02x}")).collect()
    }
}

impl Block {
    /// Whether anyone has changed what an assistant wrote here. `false` for a block of any other kind.
    pub fn reworked(&self) -> bool {
        matches!(&self.kind, BlockKind::Generated(made) if made.digest != Generated::digest_of(self.body.blocks()))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListKind {
    Bullet,
    Ordered,
    Task { checked: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Tip,
    Info,
    Warn,
    Danger,
}

impl Tone {
    pub const ALL: [Self; 4] = [Self::Info, Self::Tip, Self::Warn, Self::Danger];

    /// The icons a callout can name, besides `none`. The first four are the tones' own.
    pub const ICONS: [&'static str; 12] = [
        "info",
        "lightbulb",
        "triangle-alert",
        "octagon-alert",
        "circle-check",
        "circle-help",
        "star",
        "flame",
        "bookmark",
        "pencil",
        "quote",
        "bug",
    ];

    /// The name `document.json` stores.
    pub fn name(self) -> &'static str {
        match self {
            Self::Tip => "tip",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Danger => "danger",
        }
    }

    /// The title of a callout that has none of its own.
    pub fn title(self) -> &'static str {
        match self {
            Self::Tip => "Tip",
            Self::Info => "Info",
            Self::Warn => "Warning",
            Self::Danger => "Danger",
        }
    }

    /// The icon of a callout that names none.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Tip => "lightbulb",
            Self::Info => "info",
            Self::Warn => "triangle-alert",
            Self::Danger => "octagon-alert",
        }
    }
}

/// How a callout shows, with its tone's defaults filled in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalloutLook<'a> {
    pub tone: Tone,
    /// Empty when it shows no title.
    pub title: &'a str,
    /// One of [`Tone::ICONS`], or `None` when it shows no icon.
    pub icon: Option<&'static str>,
    /// `#rrggbb` when it has a colour of its own.
    pub color: Option<&'a str>,
}

impl BlockKind {
    /// How a callout shows. `None` for any other kind.
    pub fn callout_look(&self) -> Option<CalloutLook<'_>> {
        let Self::Callout { tone, title, icon, color } = self else { return None };
        let icon = match icon.as_deref() {
            Some("none") => None,
            Some(name) => Some(Tone::ICONS.iter().find(|known| **known == name).copied().unwrap_or(tone.icon())),
            None => Some(tone.icon()),
        };
        Some(CalloutLook {
            tone: *tone,
            title: title.as_deref().unwrap_or(tone.title()),
            icon,
            color: color.as_deref(),
        })
    }
}

/// What a block holds. The block's kind fixes which variant it takes.
#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Text(Vec<Run>),
    Blocks(Vec<Block>),
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyShape {
    Text,
    Blocks,
    None,
}

impl Body {
    pub fn runs(&self) -> &[Run] {
        if let Self::Text(runs) = self { runs } else { &[] }
    }

    pub fn blocks(&self) -> &[Block] {
        if let Self::Blocks(blocks) = self { blocks } else { &[] }
    }
}

/// A stretch of text with one set of marks.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub marks: BTreeSet<Mark>,
    pub link: Option<String>,
    /// A BCP 47 tag, for text in another language than its block's.
    pub lang: Option<String>,
    pub extra: Extra,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    pub fn marked(text: impl Into<String>, marks: impl IntoIterator<Item = Mark>) -> Self {
        Self { text: text.into(), marks: marks.into_iter().collect(), ..Self::default() }
    }

    /// Whether two runs differ only in their text, so they can be stored as one.
    pub(crate) fn same_format(&self, other: &Self) -> bool {
        self.marks == other.marks && self.link == other.link && self.lang == other.lang && self.extra == other.extra
    }
}

/// The direct formatting a run can carry. Everything else comes from the style of its block.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mark {
    Bold,
    Italic,
    Underline,
    Strike,
    Highlight,
    Code,
    /// Inline maths: the run's text is its TeX source.
    Math,
    /// A reference to a block, such as "Figure 2". The run's text is what a reader that cannot follow it
    /// shows, and a run carries at most one. The block it names may be gone.
    Ref(BlockId),
    /// A mark this build does not know, kept as written.
    Other(String),
}
