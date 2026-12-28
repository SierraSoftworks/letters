//! What the server's pages show, as yewi components rendered on the server. A browser is sent HTML, the
//! stylesheet and one small script of yewi's: no wasm, so every action is a link or a form.

use std::rc::Rc;

use letters_api::{self as api, EntryKind, Person, SpaceKind, paths};
use yew::prelude::*;
use yewi::prelude::*;

use super::statics::LOGO;
use super::{
    ACT_IMPORT, ACT_IMPORT_FILE, ACT_MERGE, ACT_MOVE, ACT_NEW_DOCUMENT, ACT_NEW_FOLDER, ACT_PUT_BACK, ACT_RENAME,
    ACT_TRASH,
};
use super::{
    ACT_REVOKE, ACT_SHARE, ACT_UNSHARE, RECENT_PAGE, SHARED_PAGE, TRASH_PAGE, asking, asking_all, asking_folder,
};
use super::{FIND, SEARCH_PAGE, SUGGEST};
use crate::export::Offer;
use crate::search::{Marked, Passage};

/// Everything one page shows. It is made where the request is answered and drawn on another thread, so it
/// holds plain text.
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The server's name.
    pub server: String,
    /// Where the stylesheets and the script are.
    pub statics: String,
    /// Who is signed in, for a page with the frame around it.
    pub who: Option<Person>,
    pub spaces: Vec<api::Space>,
    /// What the sidebar marks as where the person is.
    pub at: At,
    /// What the last thing asked for on this page could not do.
    pub refused: Option<String>,
    /// What the search box holds: what was looked for, on a page of what was found.
    pub sought: String,
    /// The filter that keeps a search to the folder this page shows, which the box offers first.
    pub within: Option<String>,
    pub body: Body,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum At {
    Space(String),
    Shared,
    Recent,
    Trash,
    Nowhere,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Body {
    Folder(Box<Folder>),
    Recent(Vec<Row>),
    Shared(Vec<Row>, Order),
    Trash(Vec<Trashed>),
    Found(Box<Results>),
    /// The person is signed in, and none of the server's spaces is open to them.
    NoSpaces,
    /// One thing said in the middle of the page. With nobody signed in, the page has no frame.
    Card(Card),
}

/// A row of a file table.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub entry: api::Entry,
    /// When it was made and last written, as the table says them.
    pub created: String,
    pub modified: String,
    /// Where it is from, in a table that mixes places: the name of its space, or whose it is.
    pub space: Option<String>,
    /// What a search found it by, in a table of what one found.
    pub found: Option<Hit>,
}

/// What a search found a row by.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Hit {
    /// What tells the row from every other, for a script that marks it later.
    pub key: String,
    /// The row's name, with the letters that answered marked. Empty where none did.
    pub name: Marked,
    /// What the document says of the words, when it was read for them.
    pub passage: Option<Passage>,
    /// The words to open the document's Find with.
    pub find: String,
}

/// What a search found, and how far it has looked.
#[derive(Clone, Debug, PartialEq)]
pub struct Results {
    /// The words looked for, without the filters.
    pub words: String,
    pub rows: Vec<Row>,
    /// How many of the rows were found by their names.
    pub names: usize,
    /// How the search stands, in a sentence.
    pub status: String,
    /// What was typed as a filter and could not be read as one.
    pub unread: Vec<String>,
    /// Where the rows that a look inside documents finds are read from, as it finds them. `None` when
    /// nothing is left to read.
    pub stream: Option<String>,
    /// The page that looks inside documents before it is sent, for a browser that runs no script, or the
    /// page that goes on from where this one stopped.
    pub more: Option<(String, &'static str)>,
    /// Whether everything has been looked at and nothing was found.
    pub nothing: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub space: api::Space,
    /// The folder's place in its space. Empty for the space itself.
    pub path: String,
    pub rows: Vec<Row>,
    /// Whether the person says who the documents here are shared with.
    pub shares: bool,
    /// The question the page opens with, when a row's menu asked for one.
    pub ask: Option<Ask>,
    /// The order the rows are in, which the headings say and turn.
    pub order: Order,
}

/// What orders a file table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum By {
    #[default]
    Name,
    Created,
    Modified,
}

/// The order of a file table: names from A and days from the latest, until it is turned round. Folders
/// stay first whatever it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Order {
    pub by: By,
    pub turned: bool,
}

impl Order {
    const TURNED: &str = "-reversed";

    /// The order an address names, if it names one.
    pub fn named(word: &str) -> Option<Self> {
        let (by, turned) = word.strip_suffix(Self::TURNED).map_or((word, false), |by| (by, true));
        let by = [By::Name, By::Created, By::Modified].into_iter().find(|each| each.word() == by)?;
        Some(Self { by, turned })
    }

    /// How an address names the order.
    pub fn word(self) -> String {
        format!("{}{}", self.by.word(), if self.turned { Self::TURNED } else { "" })
    }
}

impl By {
    fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Created => "created",
            Self::Modified => "modified",
        }
    }
}

/// A question about one document or one folder, asked in a dialog over the folder it is in.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Rename(api::Entry),
    /// Where to, for every document and folder asked about: the folder the dialog looks into.
    Move(Vec<api::Entry>, Browse),
    /// Every document and folder asked about.
    Trash(Vec<api::Entry>),
    /// A folder that stays out of the trash, and the files in it that keep it out.
    Kept(api::Entry, Vec<String>),
    /// Who it is shared with, who it can be shared with besides, the links that open it, and what was
    /// done through all of them.
    Share(api::Entry, Vec<api::Grant>, Vec<api::Grantee>, Vec<Linked>, Activity),
    /// The formats the server writes it in, each with what it will simplify.
    Export(api::Entry, Vec<Offer>),
}

/// A document's access log, as the Share dialog's Activity tab lists it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Its rows by day, newest first, each day under what it is called.
    pub days: Vec<(String, Vec<Reached>)>,
    /// How many days the server keeps a row.
    pub kept: u32,
    /// The time zone the days and the times are told in, as a reader in another one must know it.
    pub zone: String,
    /// The address that lists the rows from before these, where there may be some.
    pub earlier: Option<String>,
    /// These are not the newest: the dialog opens on them, and offers the way back.
    pub older: bool,
}

/// One row of the access log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reached {
    /// Who did what, as a sentence without its full stop.
    pub said: String,
    pub action: api::Action,
    pub role: api::Role,
    pub refused: bool,
    /// The label of the link they came by.
    pub link: Option<String>,
    /// The address and the browser it came from.
    pub from: String,
    /// The time of day.
    pub at: String,
}

/// A link that still opens a document, as the Share dialog lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Linked {
    pub id: String,
    pub label: String,
    pub role: api::Role,
    /// Whether it asks a passphrase.
    pub passphrase: bool,
    /// The day it stops opening the document, as a person reads it.
    pub ends: Option<String>,
}

/// A folder as the Move dialog looks into it, to move something there or to go on from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Browse {
    /// The spaces the person may put something in, and which of them the folder is in.
    pub spaces: Vec<(api::Space, bool)>,
    /// The space and the folders on the way down to this one, each with what the form sends for it: the
    /// space's id, a `/`, and the folder's place in the space.
    pub trail: Vec<(String, String)>,
    /// The folders in it, likewise.
    pub folders: Vec<(String, String)>,
    /// What the form sends for the folder itself.
    pub to: String,
    /// Whether what is asked about can be moved here: not where it is already, and no folder into itself.
    pub fits: bool,
    /// The files beside the documents that are them in other formats, by name.
    pub also: Vec<String>,
    /// Whether those go with their documents.
    pub formats: bool,
}

/// A document or a folder in the trash of a space.
#[derive(Clone, Debug, PartialEq)]
pub struct Trashed {
    pub space: api::Space,
    pub folder: bool,
    /// The file's name in the trash.
    pub file: String,
    /// The name it had, and the space and folder it was in, as a person reads them.
    pub name: String,
    pub from: String,
    /// When it was thrown away, as the table says it.
    pub thrown: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Card {
    /// Nobody is signed in.
    SignIn { then: String },
    /// Something did not work. `again` is where to try once more, and what the link says.
    Failed { title: String, message: String, again: Option<(String, String)> },
    /// Something the person came here for is done.
    Done { title: String, message: String },
    /// The desktop app asks to be signed in as the person.
    HandOver { name: String, challenge: String, port: String, state: String },
    /// A share link asks its passphrase, at the address the form goes to. `wrong` after one that was not
    /// it.
    Passphrase { action: String, wrong: bool },
}

#[derive(Properties, PartialEq)]
pub struct RootProps {
    pub page: Rc<Page>,
}

#[function_component]
pub fn Root(props: &RootProps) -> Html {
    let page = &*props.page;
    let script = format!("{}/yewi.js", page.statics);
    let inner = match (&page.who, &page.body) {
        (Some(who), body) => framed(page, who, body),
        (None, Body::Card(card)) => html! { <main class="lt-card">{ said(page, card) }</main> },
        (None, _) => Html::default(),
    };
    html! { <ServerOnly {script}>{ inner }</ServerOnly> }
}

fn brand(page: &Page) -> Html {
    let logo = html! { <img src={format!("{}/{LOGO}", page.statics)} alt="" /> };
    html! {
        <AppBarBrand href={paths::HOME_PAGE} {logo}>
            { page.server.clone() }
        </AppBarBrand>
    }
}

fn framed(page: &Page, who: &Person, body: &Body) -> Html {
    let account = html! {
        <UserMenu name={who.name.clone()} detail={who.username.clone()} show_name=true>
            <MenuItem icon={icons::LOG_OUT} form="sign-out">{ "Sign out" }</MenuItem>
        </UserMenu>
    };
    let bar = html! { <AppBar brand={brand(page)} actions={account} wrap=true>{ search(page) }</AppBar> };
    let space = |space: &api::Space| {
        let icon = if space.kind == SpaceKind::Personal { icons::HOUSE } else { icons::USERS };
        let current = page.at == At::Space(space.id.clone());
        html! {
            <SidebarItem href={paths::folder_page(&space.id, "")} {icon} {current}>{ space.name.clone() }</SidebarItem>
        }
    };
    let sidebar = html! {
        <Sidebar label="Places">
            <SidebarGroup label="Spaces">{ for page.spaces.iter().map(space) }</SidebarGroup>
            <SidebarGroup label="Library">
                <SidebarItem href={SHARED_PAGE} icon={icons::SHARE_2} current={page.at == At::Shared}>
                    { "Shared with me" }
                </SidebarItem>
                <SidebarItem href={RECENT_PAGE} icon={icons::CLOCK} current={page.at == At::Recent}>
                    { "Recent" }
                </SidebarItem>
                <SidebarItem href={TRASH_PAGE} icon={icons::TRASH_2} current={page.at == At::Trash}>
                    { "Trash" }
                </SidebarItem>
            </SidebarGroup>
        </Sidebar>
    };
    let content = match body {
        Body::Folder(folder) => self::folder(folder),
        Body::Recent(rows) => recent(rows),
        Body::Shared(rows, order) => shared(rows, *order),
        Body::Trash(trashed) => trash(trashed),
        Body::Found(results) => found(results),
        Body::NoSpaces => html! {
            <EmptyState title="No space is open to you" icon={icons::FOLDER_OPEN}>
                { "You are signed in, but none of this server's spaces lets you in. Ask whoever runs it." }
            </EmptyState>
        },
        Body::Card(card) => said(page, card),
    };
    html! {
        <>
            <AppShell {bar} {sidebar} storage_key="letters-sidebar">
                <Stack gap={Space::Lg}>
                    if let Some(refused) = &page.refused {
                        <Banner tone={Tone::Warn}>{ refused.clone() }</Banner>
                    }
                    { content }
                </Stack>
            </AppShell>
            <form id="sign-out" method="post" action={paths::SIGN_OUT_PAGE}></form>
        </>
    }
}

fn hidden(name: &'static str, value: &str) -> Html {
    html! { <input type="hidden" {name} value={value.to_owned()} /> }
}

/// The headings every file table has. `places` heads where each row is from, for a table that mixes
/// places. With an `order`, the headings it can go by are links that put the table in that order, and the
/// one it goes by turns it round.
fn headings(places: Option<&'static str>, order: Option<Order>) -> Html {
    let head = |name: &'static str, by: By, class: Option<&'static str>| {
        let Some(order) = order else { return html! { <th scope="col" {class}>{ name }</th> } };
        let sorted = (order.by == by).then_some(order.turned);
        // Names run up from A and days run back from today.
        let (icon, direction, said) = match (by, sorted) {
            (_, None) => (icons::CHEVRONS_UP_DOWN, None, "Not sorted"),
            (By::Name, Some(false)) => (icons::ARROW_UP, Some("ascending"), "Sorted from A to Z"),
            (By::Name, Some(true)) => (icons::ARROW_DOWN, Some("descending"), "Sorted from Z to A"),
            (_, Some(false)) => (icons::ARROW_DOWN, Some("descending"), "Sorted newest first"),
            (_, Some(true)) => (icons::ARROW_UP, Some("ascending"), "Sorted oldest first"),
        };
        let next = Order { by, turned: sorted == Some(false) };
        let class = classes!("yi-table__header--sortable", sorted.map(|_| "yi-table__header--sorted"), class);
        html! {
            <th scope="col" {class} aria-sort={direction}>
                <a class="yi-table__sort lt-sort" href={format!("?sort={}", next.word())} title={said}>
                    <span class="yi-table__sort-label">{ name }</span>
                    <Icon {icon} class="yi-table__sort-icon" />
                </a>
            </th>
        }
    };
    html! {
        <thead>
            <tr>
                { head("Name", By::Name, None) }
                if let Some(places) = places {
                    <th scope="col">{ places }</th>
                }
                <th scope="col" class="lt-wide">{ "Contributors" }</th>
                { head("Created", By::Created, Some("lt-wide")) }
                { head("Modified", By::Modified, None) }
                <th scope="col" class="lt-file__more"><VisuallyHidden>{ "More" }</VisuallyHidden></th>
            </tr>
        </thead>
    }
}

/// What a file is marked with beside its name. Neutral, but for what waits to be done.
fn tag(tag: &api::Tag) -> Html {
    let count = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    match tag {
        api::Tag::ConflictCopy { .. } => html! { <Tag icon={icons::GIT_MERGE}>{ "Conflicted copy" }</Tag> },
        api::Tag::ImportNotes { count: notes } => html! {
            <Tag icon={icons::FILE_INPUT} tone={Tone::Warn}>{ count(*notes as usize, "import note", "import notes") }</Tag>
        },
        api::Tag::Editing { people } => html! {
            <Tag icon={icons::PENCIL}>{ format!("{} editing now", people.len()) }</Tag>
        },
        api::Tag::Shared { with } => html! {
            <Tag icon={icons::EYE}>{ format!("Shared with {with}") }</Tag>
        },
        api::Tag::Links { count: links } => html! {
            <Tag icon={icons::LINK}>{ count(*links as usize, "link", "links") }</Tag>
        },
        api::Tag::Damaged => html! { <Tag icon={icons::TRIANGLE_ALERT} tone={Tone::Danger}>{ "Cannot be read" }</Tag> },
        // Under its document a file's ending says what it is.
        api::Tag::Unimported { beside: None } => html! { <Tag icon={icons::FILE_INPUT}>{ "Not imported" }</Tag> },
        api::Tag::Unimported { .. } | api::Tag::Unknown => Html::default(),
    }
}

/// One row. `here` is the page the table is on, which a question about the row is asked over, and `None`
/// where a table asks none. `shares` is whether the person says who the row is shared with.
fn file(row: &Row, here: Option<&str>, places: bool, shares: bool, also: &[&str]) -> Html {
    let entry = &row.entry;
    let space = entry.space.as_deref().unwrap_or_default();
    // A conflict copy has the id of its original, so whatever is asked by id is asked of the original.
    // The copy itself is only merged.
    let copy = entry.tags.iter().any(|tag| matches!(tag, api::Tag::ConflictCopy { .. }));
    // A Markdown or Word file is no document yet. One with the name of a document stands under it.
    let loose = entry.tags.iter().find_map(|tag| match tag {
        api::Tag::Unimported { beside } => Some(beside.is_some()),
        _ => None,
    });
    let hit = row.found.as_ref();
    // A document found by what it says opens at what it says.
    let find = hit.filter(|hit| hit.passage.is_some() && !hit.find.is_empty());
    let opened = |id: &str| match find {
        // The word as the document has it, which is what its own Find can go to.
        Some(hit) => {
            let said = hit.passage.iter().flat_map(|passage| &passage.text).find(|(_, marked)| *marked);
            let word = said.map_or(hit.find.as_str(), |(word, _)| word.as_str());
            format!("{}?{FIND}={}", paths::editor_page(id), paths::segment(word))
        }
        None => paths::editor_page(id),
    };
    let (icon, href) = match (&entry.kind, &entry.id) {
        _ if loose.is_some() => (icons::FILE, None),
        (EntryKind::Folder, _) => (icons::FOLDER, Some(paths::folder_page(space, &entry.path))),
        (EntryKind::Document, Some(id)) if !copy => (icons::FILE_TEXT, Some(opened(id))),
        (EntryKind::Document, _) => (icons::FILE_TEXT, None),
    };
    let merge = entry.id.as_ref().zip(here).filter(|_| copy && entry.role.edits());
    // The button says what the tag would.
    let tags = entry.tags.iter().filter(|tag| merge.is_none() || !matches!(tag, api::Tag::ConflictCopy { .. }));
    // A protected document is marked: the server shows nothing of it but its name.
    let protected = entry.protected.then(|| html! { <Tag icon={icons::LOCK}>{ "Password" }</Tag> });
    let merge = merge.map(|(id, here)| {
        html! {
            <form method="post" action={ACT_MERGE}>
                { hidden("id", id) }
                { hidden("back", here) }
                <Button size={Size::Small} variant={ButtonVariant::Primary} icon={icons::GIT_MERGE} kind={ButtonKind::Submit}>
                    { "Merge conflicts" }
                </Button>
            </form>
        }
    });
    // Whoever writes here makes a document of a file that has none.
    let import = here.filter(|_| loose == Some(false) && entry.role.edits()).map(|_| {
        html! {
            <form method="post" action={ACT_IMPORT_FILE}>
                { hidden("space", space) }
                { hidden("path", &entry.path) }
                <Button size={Size::Small} icon={icons::FILE_INPUT} kind={ButtonKind::Submit}>{ "Import" }</Button>
            </form>
        }
    });
    // The same writing in other formats, named under the pointer.
    let formats = (!also.is_empty()).then(|| {
        html! {
            <Tooltip tip={format!("Also kept as {}", also.join(", "))}>
                <Tag icon={icons::COPY}>{ format!("+{}", also.len()) }</Tag>
            </Tooltip>
        }
    });
    let shown = match hit.filter(|hit| !hit.name.is_empty()) {
        Some(hit) => marks(&hit.name),
        None => html! { { entry.name.clone() } },
    };
    let name = match href {
        Some(href) => html! { <a class="lt-file__name" {href}>{ shown }</a> },
        None => html! { <span class="lt-file__name">{ shown }</span> },
    };
    // Under the name: where the row is, on a page too narrow for the column that says it, and what the
    // document says.
    let said = hit.map(|hit| {
        html! {
            <>
                <span class="lt-snippet lt-place">{ row.space.clone().unwrap_or_default() }</span>
                if let Some(passage) = &hit.passage {
                    <span class="lt-snippet">
                        if let Some(under) = &passage.under {
                            <span class="lt-snippet__under">{ format!("{under} · ") }</span>
                        }
                        { marks(&passage.text) }
                    </span>
                }
            </>
        }
    });
    let contributors = if entry.contributors.is_empty() {
        Html::default()
    } else {
        html! {
            <AvatarGroup label="Contributors" size={Size::Small} max={4}>
                { for entry.contributors.iter().map(|name| html_nested! { <Avatar name={name.clone()} /> }) }
            </AvatarGroup>
        }
    };
    // What opens a row from its menu, which a right click shows in place of the browser's own.
    let opens = |href: String| {
        html! {
            <>
                <MenuItem icon={icons::ARROW_RIGHT} href={href.clone()}>{ "Open" }</MenuItem>
                <MenuItem icon={icons::EXTERNAL_LINK} {href} target="_blank">{ "Open in new tab" }</MenuItem>
            </>
        }
    };
    let label = format!("More for {}", entry.name);
    let more = match &entry.id {
        Some(id) if !copy => {
            let ask = |what: &str| here.filter(|_| entry.role.edits()).map(|here| asking(here, what, id));
            let share = here.filter(|_| shares).map(|here| asking(here, "share", id));
            let export = here.map(|here| asking(here, "export", id));
            html! {
                <MenuButton {label} icon_only=true variant={ButtonVariant::Subtle} size={Size::Small} placement={Placement::BottomEnd}>
                    { opens(paths::editor_page(id)) }
                    <MenuItem icon={icons::BOOK_OPEN} href={paths::read_page(id)}>{ "Read" }</MenuItem>
                    <MenuSeparator />
                    <MenuItem icon={icons::DOWNLOAD} href={paths::file(id)}>{ "Download" }</MenuItem>
                    if let Some(export) = export {
                        <MenuItem icon={icons::FILE_OUTPUT} href={export}>{ "Export" }</MenuItem>
                    }
                    if let Some(share) = share {
                        <MenuItem icon={icons::SHARE_2} href={share}>{ "Share" }</MenuItem>
                    }
                    if let (Some(rename), Some(relocate), Some(bin)) = (ask("rename"), ask("move"), ask("trash")) {
                        <MenuSeparator />
                        <MenuItem icon={icons::PENCIL} href={rename}>{ "Rename" }</MenuItem>
                        <MenuItem icon={icons::FOLDER_INPUT} href={relocate}>{ "Move" }</MenuItem>
                        <MenuItem icon={icons::TRASH_2} tone={Tone::Danger} href={bin}>{ "Move to trash" }</MenuItem>
                    }
                </MenuButton>
            }
        }
        // A folder is asked about by where it is. Whoever edits its space renames and moves it, and only
        // an owner of the space throws it away.
        None if entry.kind == EntryKind::Folder && loose.is_none() => {
            let ask =
                here.filter(|_| entry.role.edits()).map(|here| |what: &str| asking_folder(here, what, &entry.path));
            html! {
                <MenuButton {label} icon_only=true variant={ButtonVariant::Subtle} size={Size::Small} placement={Placement::BottomEnd}>
                    { opens(paths::folder_page(space, &entry.path)) }
                    if let Some(ask) = ask {
                        <MenuSeparator />
                        <MenuItem icon={icons::PENCIL} href={ask("rename")}>{ "Rename" }</MenuItem>
                        <MenuItem icon={icons::FOLDER_INPUT} href={ask("move")}>{ "Move" }</MenuItem>
                        if entry.role == api::Role::Owner {
                            <MenuItem icon={icons::TRASH_2} tone={Tone::Danger} href={ask("trash")}>{ "Move to trash" }</MenuItem>
                        }
                    }
                </MenuButton>
            }
        }
        _ => Html::default(),
    };
    // What the row is to a question about several: the script gathers these from the rows that are picked.
    let pick = here.filter(|_| entry.role.edits() && !copy && loose.is_none()).map(|_| match &entry.id {
        Some(id) => format!("id={}", paths::segment(id)),
        None => format!("folder={}", paths::segment(&entry.path)),
    });
    html! {
        <tr class="yi-table__row" data-pick={pick} data-found={hit.map(|hit| hit.key.clone())}>
            <th scope="row">
                <span class="lt-file"><Icon {icon} />{ name }{ for formats }{ for tags.map(tag) }{ for protected }{ for merge }{ for import }</span>
                { for said }
            </th>
            if places {
                <td class="lt-dim">{ row.space.clone().unwrap_or_default() }</td>
            }
            <td class="lt-wide">{ contributors }</td>
            <td class="lt-dim lt-wide">{ row.created.clone() }</td>
            <td class="lt-dim">{ row.modified.clone() }</td>
            <td class="lt-file__more">{ more }</td>
        </tr>
    }
}

fn folder(folder: &Folder) -> Html {
    let (space, edits) = (&folder.space, folder.space.role.edits());
    let here = paths::folder_page(&space.id, &folder.path);
    let mut names: Vec<&str> = folder.path.split('/').filter(|name| !name.is_empty()).collect();
    let title = names.pop().unwrap_or(&space.name).to_owned();
    // The space, then each folder on the way down.
    let above = (0..names.len()).map(|depth| (names[depth], paths::folder_page(&space.id, &names[..=depth].join("/"))));
    let crumbs = if folder.path.is_empty() {
        Html::default()
    } else {
        html! {
            <Breadcrumbs label="Folder">
                <Crumb href={paths::folder_page(&space.id, "")}>{ space.name.clone() }</Crumb>
                { for above.map(|(name, href)| html! { <Crumb {href}>{ name.to_owned() }</Crumb> }) }
                <Crumb current=true>{ title.clone() }</Crumb>
            </Breadcrumbs>
        }
    };
    let actions = if edits {
        html! {
            <>
                <Button icon={icons::FILE_INPUT} command={Command::show_modal("import")}>{ "Import" }</Button>
                <Button icon={icons::FOLDER_PLUS} command={Command::show_modal("new-folder")}>{ "New folder" }</Button>
                <Button variant={ButtonVariant::Primary} icon={icons::PLUS} kind={ButtonKind::Submit} attrs={attrs! { "form" => "new-document" }}>
                    { "New document" }
                </Button>
            </>
        }
    } else {
        Html::default()
    };
    // A file with the name of a document has no row of its own: the document's row names it.
    let under = |row: &Row| {
        let beside = row.entry.tags.iter().find_map(|tag| match tag {
            api::Tag::Unimported { beside } => beside.as_deref(),
            _ => None,
        })?;
        folder.rows.iter().find(|above| above.entry.id.is_some() && above.entry.path == beside)
    };
    let rows = folder.rows.iter().filter(|row| under(row).is_none()).map(|row| {
        let files = folder.rows.iter().filter(|file| under(file).is_some_and(|above| std::ptr::eq(above, row)));
        let also: Vec<&str> = files.map(|file| file.entry.name.as_str()).collect();
        file(row, Some(&here), false, folder.shares, &also)
    });
    let table = if folder.rows.is_empty() {
        html! {
            <EmptyState title="Nothing here yet" icon={icons::FOLDER_OPEN}>
                { if edits { "Start a document, or put one in this folder." } else { "Nothing has been put in this folder." } }
            </EmptyState>
        }
    } else {
        html! {
            <SimpleTable label="Documents" variant={TableVariant::Ruled}>
                { headings(None, Some(folder.order)) }
                <tbody>{ for rows }</tbody>
            </SimpleTable>
        }
    };
    html! {
        <Stack gap={Space::Lg}>
            <PageHeader title={title} breadcrumbs={crumbs} {actions} />
            { table }
            if edits && !folder.rows.is_empty() {
                // Shown by the script while rows are picked, which it gathers into the question.
                <div class="lt-picked" role="toolbar" aria-label="Selected rows" hidden=true data-ask={asking_all(&here, "")} data-owns={(space.role == api::Role::Owner).then_some("")}>
                    <span class="lt-picked__count" aria-live="polite"></span>
                    <Button size={Size::Small} variant={ButtonVariant::Primary} icon={icons::FOLDER_INPUT} attrs={attrs! { "data-picked" => "move" }}>{ "Move" }</Button>
                    <Button size={Size::Small} variant={ButtonVariant::Danger} icon={icons::TRASH_2} attrs={attrs! { "data-picked" => "trash" }}>{ "Move to trash" }</Button>
                    <Button size={Size::Small} variant={ButtonVariant::Subtle} attrs={attrs! { "data-picked" => "clear" }}>{ "Clear" }</Button>
                </div>
            }
            if edits {
                <form id="new-document" method="post" action={ACT_NEW_DOCUMENT}>
                    { hidden("space", &space.id) }
                    { hidden("folder", &folder.path) }
                </form>
                <Dialog id="import" title="Import a file" size={Size::Small} footer={html! {
                    <>
                        <Button command={Command::close("import")}>{ "Cancel" }</Button>
                        <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit} attrs={attrs! { "form" => "import-form" }}>
                            { "Import" }
                        </Button>
                    </>
                }}>
                    <form id="import-form" method="post" action={ACT_IMPORT} enctype="multipart/form-data">
                        { hidden("space", &space.id) }
                        { hidden("folder", &folder.path) }
                        // Filled by the page's script with when the chosen file was last changed.
                        { hidden("modified", "") }
                        <FileDrop
                            name="file"
                            accept=".md,.markdown,.docx"
                            required=true
                            label={html! { "Drop a Markdown or Word file here, or choose one" }}
                            hint={html! { "It becomes a document in this folder, and opens." }}
                        />
                    </form>
                </Dialog>
                <Dialog id="new-folder" title="New folder" size={Size::Small} footer={html! {
                    <>
                        <Button command={Command::close("new-folder")}>{ "Cancel" }</Button>
                        <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit} attrs={attrs! { "form" => "new-folder-form" }}>
                            { "Make folder" }
                        </Button>
                    </>
                }}>
                    <form id="new-folder-form" method="post" action={ACT_NEW_FOLDER}>
                        { hidden("space", &space.id) }
                        { hidden("folder", &folder.path) }
                        <Field label="Name">
                            <TextInput name="name" required=true max_length={200} autocomplete="off" attrs={attrs! { "autofocus" => "" }} />
                        </Field>
                    </form>
                </Dialog>
            }
            if let Some(ask) = &folder.ask {
                { asked(ask, &here) }
            }
        </Stack>
    }
}

/// The dialog a row's menu asked for, open over the folder at `here`.
fn asked(ask: &Ask, here: &str) -> Html {
    let (entries, title, verb, action) = match ask {
        Ask::Rename(entry) => (std::slice::from_ref(entry), format!("Rename {}", entry.name), "Rename", ACT_RENAME),
        Ask::Move(entries, browse) => return moving(entries, browse, here),
        Ask::Trash(entries) => {
            let title = match entries.as_slice() {
                [entry] => format!("Move {} to the trash?", entry.name),
                _ => format!("Move {} items to the trash?", entries.len()),
            };
            (entries.as_slice(), title, "Move to trash", ACT_TRASH)
        }
        Ask::Share(entry, people, offered, links, log) => return sharing(entry, people, offered, links, log, here),
        Ask::Export(entry, offers) => return exporting(entry, offers, here),
        Ask::Kept(entry, strays) => return kept(entry, strays, here),
    };
    let fields = match ask {
        Ask::Rename(entry) => html! {
            <Field label="Name">
                <TextInput name="name" value={entry.name.clone()} required=true max_length={200} autocomplete="off" attrs={attrs! { "autofocus" => "" }} />
            </Field>
        },
        Ask::Trash(entries) => match entries.as_slice() {
            [entry] if entry.kind == EntryKind::Folder => html! {
                <p>{ "Everything in it goes with it, and all of it can be put back from the trash." }</p>
            },
            [_] => html! { <p>{ "It can be put back from the trash." }</p> },
            // Named, since the rows are under the dialog.
            _ => html! {
                <Stack gap={Space::Sm}>
                    <ul class="lt-strays" aria-label="What goes to the trash">
                        { for entries.iter().map(|entry| html! { <li>{ entry.name.clone() }</li> }) }
                    </ul>
                    <p class="lt-note">{ "A folder goes with everything in it. All of it can be put back from the trash." }</p>
                </Stack>
            },
        },
        Ask::Move(..) | Ask::Share(..) | Ask::Export(..) | Ask::Kept(..) => Html::default(),
    };
    let variant = if matches!(ask, Ask::Trash(_)) { ButtonVariant::Danger } else { ButtonVariant::Primary };
    let footer = html! {
        <>
            <Button href={here.to_owned()}>{ "Cancel" }</Button>
            <Button {variant} kind={ButtonKind::Submit} attrs={attrs! { "form" => "asked-form" }}>{ verb }</Button>
        </>
    };
    html! {
        <Dialog id="asked" open=true {title} size={Size::Small} {footer}>
            <form id="asked-form" method="post" {action}>
                { for entries.iter().map(named) }
                { hidden("space", entries.first().and_then(|entry| entry.space.as_deref()).unwrap_or_default()) }
                { hidden("back", here) }
                { fields }
            </form>
        </Dialog>
    }
}

/// How a form names what it asks about: a document by its id, and a folder by its place in its space.
fn named(entry: &api::Entry) -> Html {
    match &entry.id {
        Some(id) => hidden("id", id),
        None => hidden("folder", &entry.path),
    }
}

/// The Move dialog: a folder browser, as the editor's Open card is one. Its places stand down the side, and
/// beside them the folder it looks into, under the way down to it. Every way on is a button of one form,
/// which asks the page again for another folder, and "Move here" sends the same form to be done.
fn moving(entries: &[api::Entry], browse: &Browse, here: &str) -> Html {
    let title = match entries {
        [entry] => format!("Move {}", entry.name),
        _ => format!("Move {} items", entries.len()),
    };
    let to = |value: &str, current: bool, inner: Html| {
        html! {
            <button class="lt-browse__row" type="submit" name="to" value={value.to_owned()} aria-current={current.then_some("true")}>
                { inner }
            </button>
        }
    };
    let place = |(space, current): &(api::Space, bool)| {
        let icon = if space.kind == SpaceKind::Personal { icons::HOUSE } else { icons::USERS };
        to(&format!("{}/", space.id), *current, html! { <><Icon {icon} /><span>{ space.name.clone() }</span></> })
    };
    let (above, last) = browse.trail.split_at(browse.trail.len().saturating_sub(1));
    let crumb = |(name, value): &(String, String)| {
        html! {
            <>
                <button class="lt-browse__crumb" type="submit" name="to" value={value.clone()}>{ name.clone() }</button>
                <Icon icon={icons::CHEVRON_RIGHT} />
            </>
        }
    };
    let folder = |(name, value): &(String, String)| {
        html! { <li>{ to(value, false, html! { <><Icon icon={icons::FOLDER} /><span>{ name.clone() }</span></> }) }</li> }
    };
    let also = match entries {
        [_] => "Also move its other formats",
        _ => "Also move their other formats",
    };
    let sent = attrs! {
        "form" => "asked-form", "name" => "to", "value" => browse.to.clone(),
        "formaction" => ACT_MOVE, "formmethod" => "post", "autofocus" => "",
    };
    let footer = html! {
        <>
            <Button href={here.to_owned()}>{ "Cancel" }</Button>
            <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit} disabled={!browse.fits} attrs={sent}>
                { "Move here" }
            </Button>
        </>
    };
    html! {
        <Dialog id="asked" open=true {title} size={Size::Medium} {footer}>
            <form id="asked-form" class="lt-browse" method="get" action={here.to_owned()}>
                { hidden("ask", "move") }
                { for entries.iter().map(named) }
                { hidden("space", entries.first().and_then(|entry| entry.space.as_deref()).unwrap_or_default()) }
                { hidden("back", here) }
                <div class="lt-browse__panes">
                    <nav class="lt-browse__places" aria-label="Places">{ for browse.spaces.iter().map(place) }</nav>
                    <div class="lt-browse__folder">
                        <div class="lt-browse__trail" role="group" aria-label="Folder">
                            { for above.iter().map(crumb) }
                            { for last.iter().map(|(name, _)| html! { <span aria-current="true">{ name.clone() }</span> }) }
                        </div>
                        if browse.folders.is_empty() {
                            <p class="lt-note lt-browse__none">{ "No folders in here." }</p>
                        } else {
                            <ul class="lt-browse__folders" aria-label="Folders">{ for browse.folders.iter().map(folder) }</ul>
                        }
                    </div>
                </div>
                if !browse.also.is_empty() {
                    // A box that is not ticked sends nothing, so the form says `0` before it.
                    { hidden("formats", "0") }
                    <Checkbox name="formats" value="1" checked={browse.formats} description={html! { browse.also.join(", ") }}>
                        { also }
                    </Checkbox>
                }
            </form>
        </Dialog>
    }
}

/// What is said in place of the question when a folder cannot go to the trash: the files that keep it
/// out, the first of them by name.
fn kept(entry: &api::Entry, strays: &[String], here: &str) -> Html {
    const MOST: usize = 10;
    let more = strays.len().saturating_sub(MOST);
    html! {
        <Dialog id="asked" open=true title={format!("{} cannot be moved to the trash", entry.name)} size={Size::Small} footer={html! {
            <Button href={here.to_owned()} attrs={attrs! { "autofocus" => "" }}>{ "Close" }</Button>
        }}>
            <Stack gap={Space::Sm}>
                <p class="lt-note">{ "It holds files that are not Letters documents. Move them out of the folder first." }</p>
                <ul class="lt-strays" aria-label="Files that are not Letters documents">
                    { for strays.iter().take(MOST).map(|path| html! { <li>{ path.clone() }</li> }) }
                    if more > 0 {
                        <li class="lt-dim">{ format!("and {more} more") }</li>
                    }
                </ul>
            </Stack>
        </Dialog>
    }
}

/// A piece of a page of what a search found, drawn by itself once the page is with its browser.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// A row to put under the last.
    Row(Box<Row>),
    /// What a row already there says once its document says the words as well.
    Mentions(usize),
    /// What stands in place of rows when the words were found nowhere.
    Nothing(String),
}

#[derive(Properties, PartialEq)]
pub struct PieceProps {
    pub shown: Rc<Shown>,
}

#[function_component]
pub fn Piece(props: &PieceProps) -> Html {
    let piece = match &*props.shown {
        Shown::Row(row) => file(row, None, true, false, &[]),
        Shown::Mentions(count) => mentions(*count),
        Shown::Nothing(words) => nothing(words),
    };
    // Drawn as the page is, for a browser that runs no wasm. The script is named so that it is not
    // written out in full: whoever puts the piece in a page drops the element that loads it.
    html! { <ServerOnly script="yewi.js">{ piece }</ServerOnly> }
}

/// Text with what was looked for marked in it.
fn marks(text: &Marked) -> Html {
    let part = |(text, found): &(String, bool)| match found {
        true => html! { <mark class="lt-hit">{ text.clone() }</mark> },
        false => html! { { text.clone() } },
    };
    html! { <>{ for text.iter().map(part) }</> }
}

/// What a row found by its name says once its document was read and says the words too.
fn mentions(count: usize) -> Html {
    let said = if count == 1 { "1 mention inside".to_owned() } else { format!("{count} mentions inside") };
    html! { <Tag icon={icons::TEXT_SEARCH}>{ said }</Tag> }
}

/// The message in place of rows, when neither names nor documents answered.
fn nothing(words: &str) -> Html {
    let title = if words.is_empty() {
        "Nothing fits these filters".to_owned()
    } else {
        format!("Nothing matches “{words}”")
    };
    html! {
        <EmptyState {title} icon={icons::SEARCH}>
            { "Names answer to a few letters in order, so " }<b>{ "kit pl" }</b>
            { " finds Kitchen renovation plan. Filters narrow a search: " }<b>{ "in:Family" }</b>{ ", " }
            <b>{ "author:aoife" }</b>{ ", " }<b>{ "is:folder" }</b>{ ", " }<b>{ "after:2026-11-01" }</b>{ "." }
        </EmptyState>
    }
}

/// The search box in the bar. While a look inside documents runs, a script shows how far it is and the
/// button that stops it here, and offers filters under the box as they are typed.
fn search(page: &Page) -> Html {
    let run = html! {
        <>
            <span class="lt-search__run">
                <Spinner />
                <span class="lt-search__count"></span>
                <button type="button" class="yi-button yi-button--subtle yi-button--sm lt-search__stop"
                    title="Stop looking inside documents">
                    <Icon icon={icons::CIRCLE_STOP} /><span class="lt-search__word">{ "Stop" }</span>
                </button>
                <button type="button" class="yi-button yi-button--subtle yi-button--sm lt-search__resume"
                    title="Go on looking inside documents">
                    <Icon icon={icons::PLAY} /><span class="lt-search__word">{ "Resume" }</span>
                </button>
            </span>
            <Kbd>{ "/" }</Kbd>
        </>
    };
    let value = (!page.sought.is_empty()).then(|| AttrValue::from(page.sought.clone()));
    html! {
        <form class="lt-search" role="search" method="get" action={SEARCH_PAGE} data-within={page.within.clone()}
            data-offers={SUGGEST}>
            <SearchInput name={FIND} {value} label="Search documents" placeholder="Search, or narrow with in: author: is:"
                suffix={run} />
            <span class="lt-search__progress" aria-hidden="true"></span>
            <div class="lt-suggest" hidden=true></div>
        </form>
    }
}

/// A page of what a search found: one list, the rows found by name first and those found by what a
/// document says after them.
fn found(results: &Results) -> Html {
    let title = match results.words.is_empty() {
        true => "Results".to_owned(),
        false => format!("Results for “{}”", results.words),
    };
    let unread = |typed: &String| {
        html! {
            <p class="lt-found__unread">
                { format!("“{typed}” was looked for as a word: it names a filter, with a value the filter cannot have.") }
            </p>
        }
    };
    html! {
        <div class="lt-found" data-inside={results.stream.clone()} data-names={results.names.to_string()}>
            <Stack gap={Space::Md}>
                <PageHeader {title} />
                <p class="lt-found__status" role="status">{ results.status.clone() }</p>
                { for results.unread.iter().map(unread) }
                if let Some((href, says)) = &results.more {
                    if results.stream.is_some() {
                        <noscript><a class="lt-found__more" href={href.clone()}>{ *says }</a></noscript>
                    } else {
                        <a class="lt-found__more" href={href.clone()}>{ *says }</a>
                    }
                }
                <div class="lt-found__list" hidden={results.rows.is_empty()}>
                    <SimpleTable label="What was found" variant={TableVariant::Ruled}>
                        { headings(Some("In"), None) }
                        <tbody>{ for results.rows.iter().map(|row| file(row, None, true, false, &[])) }</tbody>
                    </SimpleTable>
                </div>
                <div class="lt-found__none">
                    if results.nothing {
                        { nothing(&results.words) }
                    }
                </div>
            </Stack>
        </div>
    }
}

fn recent(rows: &[Row]) -> Html {
    html! {
        <Stack gap={Space::Lg}>
            <PageHeader title="Recent" />
            if rows.is_empty() {
                <EmptyState title="Nothing opened yet" icon={icons::CLOCK}>
                    { "The documents you open are listed here, the latest first." }
                </EmptyState>
            } else {
                <SimpleTable label="Documents opened lately" variant={TableVariant::Ruled}>
                    { headings(Some("In"), None) }
                    <tbody>{ for rows.iter().map(|row| file(row, None, true, false, &[])) }</tbody>
                </SimpleTable>
            }
        </Stack>
    }
}

fn shared(rows: &[Row], order: Order) -> Html {
    html! {
        <Stack gap={Space::Lg}>
            <PageHeader title="Shared with me" />
            if rows.is_empty() {
                <EmptyState title="Nothing is shared with you" icon={icons::SHARE_2}>
                    { "Documents that people share with you from spaces you are not in are listed here." }
                </EmptyState>
            } else {
                <SimpleTable label="Documents shared with you" variant={TableVariant::Ruled}>
                    { headings(Some("From"), Some(order)) }
                    <tbody>{ for rows.iter().map(|row| file(row, None, true, false, &[])) }</tbody>
                </SimpleTable>
            }
        </Stack>
    }
}

/// What a role is called, as the editor's own Share dialog calls it.
fn role(role: api::Role) -> &'static str {
    match role {
        api::Role::Reader => "Reader",
        api::Role::Commenter => "Commenter",
        api::Role::Editor => "Editor",
        api::Role::Owner => "Owner",
    }
}

/// What a form sends to name a person or a group, and what the person reads: the two kinds apart, since a
/// group may be called what a person's id is.
fn grantee(to: &api::Grantee) -> (String, String) {
    match to {
        api::Grantee::Person { id, name } => (format!("p:{id}"), name.clone()),
        api::Grantee::Group { name } => (format!("g:{name}"), format!("Everyone in {name}")),
    }
}

/// The Activity tab of the Share dialog: the document's access log by day, newest first. A row has the
/// icon of what was done in the colour of the role it was done with, and amber marks what was refused.
/// `newest` is the address that opens the dialog on the newest rows.
fn activity(log: &Activity, newest: &str) -> Html {
    let row = |reached: &Reached| {
        let icon = match reached.action {
            api::Action::Open | api::Action::Other => icons::EYE,
            api::Action::Edit => icons::PENCIL,
            api::Action::Comment => icons::MESSAGE_SQUARE,
            api::Action::Download => icons::DOWNLOAD,
            api::Action::Print => icons::PRINTER,
        };
        let tone = match reached.role {
            _ if reached.refused => Some(Tone::Warn),
            api::Role::Reader => None,
            api::Role::Commenter => Some(Tone::Info),
            api::Role::Editor | api::Role::Owner => Some(Tone::Ok),
        };
        let meta = html! {
            <>
                <span>{ role(reached.role) }</span>
                if let Some(label) = &reached.link {
                    <span class="lt-activity__link"><Icon icon={icons::LINK} />{ label.clone() }</span>
                }
                <span class="lt-activity__from" title={reached.from.clone()}>{ reached.from.clone() }</span>
            </>
        };
        html! {
            <TimelineItem title={html! { <>{ reached.said.clone() }</> }} {tone} {icon} {meta} aside={html! { <>{ reached.at.clone() }</> }} />
        }
    };
    let day = |(called, rows): &(String, Vec<Reached>)| {
        html! {
            <section>
                <h3 class="lt-shares__title">{ called.clone() }</h3>
                <Timeline label={called.clone()} size={Size::Small} run_off={TimelineRunOff::None}>
                    { for rows.iter().map(row) }
                </Timeline>
            </section>
        }
    };
    let within = match log.kept {
        0 => String::new(),
        1 => " in the last day".to_owned(),
        days => format!(" in the last {days} days"),
    };
    html! {
        <Stack gap={Space::Lg}>
            if log.days.is_empty() && log.older {
                <p class="lt-note">{ "Nothing from before that is kept." }</p>
            } else if log.days.is_empty() {
                <p class="lt-note">{ "Nobody has reached this document through a share yet." }</p>
            } else {
                <p class="lt-note">
                    { format!("Everything that reached this document through a share{within}, newest first. ") }
                    { format!("Times are in {}.", log.zone) }
                </p>
                { for log.days.iter().map(day) }
            }
            if log.older || log.earlier.is_some() {
                <div class="lt-activity__more">
                    if log.older {
                        <Button size={Size::Small} href={newest.to_owned()}>{ "Show the newest" }</Button>
                    }
                    if let Some(earlier) = &log.earlier {
                        <Button size={Size::Small} href={earlier.clone()}>{ "Show earlier" }</Button>
                    }
                </div>
            }
        </Stack>
    }
}

/// The Share dialog, open over the folder at `here`. Its first tab is who the document is shared with, each
/// with the way to take them out, a form that shares it with one more or gives one of them another role,
/// and the links that open it, each with the way to revoke it. A link is made in the editor, which shows
/// its address. Its second tab is what was done through all of them.
fn sharing(
    entry: &api::Entry,
    people: &[api::Grant],
    offered: &[api::Grantee],
    links: &[Linked],
    log: &Activity,
    here: &str,
) -> Html {
    let id = entry.id.as_deref().unwrap_or_default();
    let link = |link: &Linked| {
        let asks = link.passphrase.then(|| "with a passphrase".to_owned());
        let ends = link.ends.as_ref().map(|day| format!("until {day}"));
        let terms: Vec<String> = [Some(role(link.role).to_owned()), asks, ends].into_iter().flatten().collect();
        html! {
            <li class="lt-shares__row">
                <Icon icon={if link.passphrase { icons::KEY_ROUND } else { icons::LINK }} />
                <span class="lt-shares__name">{ link.label.clone() }</span>
                <span class="lt-dim">{ terms.join(", ") }</span>
                <form method="post" action={ACT_REVOKE}>
                    { hidden("id", id) }
                    { hidden("back", here) }
                    { hidden("link", &link.id) }
                    <Button size={Size::Small} variant={ButtonVariant::Subtle} kind={ButtonKind::Submit} attrs={attrs! { "aria-label" => format!("Revoke the link {}", link.label) }}>
                        { "Revoke" }
                    </Button>
                </form>
            </li>
        }
    };
    let row = |grant: &api::Grant| {
        let (value, label) = grantee(&grant.to);
        let face = match &grant.to {
            api::Grantee::Person { .. } => html! { <Avatar name={label.clone()} size={Size::Small} decorative=true /> },
            api::Grantee::Group { .. } => html! { <Icon icon={icons::USERS} /> },
        };
        html! {
            <li class="lt-shares__row">
                { face }
                <span class="lt-shares__name">{ label.clone() }</span>
                <span class="lt-dim">{ role(grant.role) }</span>
                if grant.role != api::Role::Owner {
                    <form method="post" action={ACT_UNSHARE}>
                        { hidden("id", id) }
                        { hidden("back", here) }
                        { hidden("to", &value) }
                        <Button size={Size::Small} variant={ButtonVariant::Subtle} kind={ButtonKind::Submit} attrs={attrs! { "aria-label" => format!("Remove {label}") }}>
                            { "Remove" }
                        </Button>
                    </form>
                }
            </li>
        }
    };
    let pairs = |(value, label): (String, String)| (AttrValue::from(value), AttrValue::from(label));
    let options: Rc<[(AttrValue, AttrValue)]> = offered.iter().map(grantee).map(pairs).collect();
    let roles = [api::Role::Reader, api::Role::Commenter, api::Role::Editor];
    let roles: Rc<[(AttrValue, AttrValue)]> =
        roles.iter().map(|given| (role(*given).to_lowercase().into(), role(*given).into())).collect();
    html! {
        <Dialog id="asked" open=true title={format!("Share {}", entry.name)} footer={html! {
            <Button href={here.to_owned()}>{ "Done" }</Button>
        }}>
            <Tabs label="Sharing" default_selected={if log.older { "activity" } else { "people" }}>
            <Tab value="people" label="People">
            <Stack gap={Space::Lg}>
                if people.is_empty() {
                    <p class="lt-note">{ "Shared with nobody yet. Whoever is in its space reaches it as before." }</p>
                } else {
                    <ul class="lt-shares" aria-label="Shared with">{ for people.iter().map(row) }</ul>
                }
                <form class="lt-shares__add" method="post" action={ACT_SHARE}>
                    { hidden("id", id) }
                    { hidden("back", here) }
                    <Field label="Share with" class="lt-shares__to">
                        <NativeSelect name="to" {options} placeholder="Choose a person or a group" required=true attrs={attrs! { "autofocus" => "" }} />
                    </Field>
                    <Field label="As">
                        <NativeSelect name="role" options={roles} value="reader" />
                    </Field>
                    <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit}>{ "Share" }</Button>
                </form>
                if !links.is_empty() {
                    <section>
                        <h3 class="lt-shares__title">{ "Links" }</h3>
                        <ul class="lt-shares" aria-label="Links">{ for links.iter().map(link) }</ul>
                    </section>
                }
            </Stack>
            </Tab>
            <Tab value="activity" label="Activity">
                { activity(log, &asking(here, "share", id)) }
            </Tab>
            </Tabs>
        </Dialog>
    }
}

/// The Export dialog, open over the folder at `here`: each format the server writes the document in, with
/// what that format will simplify said before it is asked for, and the way to take it.
fn exporting(entry: &api::Entry, offers: &[Offer], here: &str) -> Html {
    let row = |offer: &Offer| {
        html! {
            <li class="lt-export__row">
                <div class="lt-export__what">
                    <span>{ offer.label }</span>
                    if offer.simplified.is_empty() {
                        <span class="lt-note">{ "Carries the document as it reads." }</span>
                    }
                    { for offer.simplified.iter().map(|said| html! { <span class="lt-note">{ said.clone() }</span> }) }
                </div>
                <Button size={Size::Small} icon={icons::DOWNLOAD} href={offer.href.clone()} attrs={attrs! { "download" => "", "aria-label" => format!("Download as {}", offer.label) }}>
                    { "Download" }
                </Button>
            </li>
        }
    };
    html! {
        <Dialog id="asked" open=true title={format!("Export {}", entry.name)} size={Size::Small} footer={html! {
            <Button href={here.to_owned()}>{ "Done" }</Button>
        }}>
            <ul class="lt-export" aria-label="Formats">{ for offers.iter().map(row) }</ul>
        </Dialog>
    }
}

fn trash(trashed: &[Trashed]) -> Html {
    let row = |(nth, trashed): (usize, &Trashed)| {
        let form = format!("put-back-{nth}");
        html! {
            <tr class="yi-table__row">
                <th scope="row">
                    <span class="lt-file"><Icon icon={if trashed.folder { icons::FOLDER } else { icons::FILE_TEXT }} /><span class="lt-file__name">{ trashed.name.clone() }</span></span>
                </th>
                <td class="lt-dim">{ trashed.from.clone() }</td>
                <td class="lt-dim">{ trashed.thrown.clone() }</td>
                <td class="lt-file__more">
                    if trashed.space.role.edits() {
                        <form id={form.clone()} method="post" action={ACT_PUT_BACK}>
                            { hidden("space", &trashed.space.id) }
                            { hidden("file", &trashed.file) }
                        </form>
                        <Button size={Size::Small} icon={icons::ROTATE_CCW} kind={ButtonKind::Submit} attrs={attrs! { "form" => form }}>
                            { "Put back" }
                        </Button>
                    }
                </td>
            </tr>
        }
    };
    html! {
        <Stack gap={Space::Lg}>
            <PageHeader title="Trash" />
            if trashed.is_empty() {
                <EmptyState title="The trash is empty" icon={icons::TRASH_2}>
                    { "Documents and folders moved to the trash are kept here until they are put back." }
                </EmptyState>
            } else {
                <SimpleTable label="Documents in the trash" variant={TableVariant::Ruled}>
                    <thead>
                        <tr>
                            <th scope="col">{ "Name" }</th>
                            <th scope="col">{ "From" }</th>
                            <th scope="col">{ "Thrown away" }</th>
                            <th scope="col" class="lt-file__more"><VisuallyHidden>{ "More" }</VisuallyHidden></th>
                        </tr>
                    </thead>
                    <tbody>{ for trashed.iter().enumerate().map(row) }</tbody>
                </SimpleTable>
            }
        </Stack>
    }
}

/// One thing said in the middle of a page.
fn said(page: &Page, card: &Card) -> Html {
    match card {
        Card::SignIn { then } => html! {
            <EmptyState title={format!("Sign in to {}", page.server)} icon={icons::PEN_LINE} actions={html! {
                <Button variant={ButtonVariant::Primary} icon={icons::LOG_IN} href={paths::sign_in_page(then)}>{ "Sign in" }</Button>
            }}>
                { "Your documents are kept here. Sign in to open them." }
            </EmptyState>
        },
        Card::Failed { title, message, again } => html! {
            <EmptyState title={title.clone()} icon={icons::TRIANGLE_ALERT} tone={Tone::Warn} actions={match again {
                Some((href, says)) => html! { <Button variant={ButtonVariant::Primary} href={href.clone()}>{ says.clone() }</Button> },
                None => Html::default(),
            }}>
                { message.clone() }
            </EmptyState>
        },
        Card::Done { title, message } => html! {
            <EmptyState title={title.clone()} icon={icons::CHECK}>{ message.clone() }</EmptyState>
        },
        Card::Passphrase { action, wrong } => html! {
            <>
                <EmptyState title="This link asks for a passphrase" icon={icons::KEY_ROUND}>
                    { "Whoever sent you the link has it." }
                </EmptyState>
                <form class="lt-card__ask" method="post" action={action.clone()}>
                    <Field label="Passphrase" error={if *wrong { html! { "That is not the passphrase." } } else { Html::default() }}>
                        <TextInput name="passphrase" kind={TextInputKind::Password} required=true max_length={200} autocomplete="off" attrs={attrs! { "autofocus" => "" }} />
                    </Field>
                    <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit}>{ "Open" }</Button>
                </form>
            </>
        },
        Card::HandOver { name, challenge, port, state } => html! {
            <>
                <EmptyState title="Sign in to the Letters app?" icon={icons::LAPTOP} actions={html! {
                    <Button variant={ButtonVariant::Primary} kind={ButtonKind::Submit} attrs={attrs! { "form" => "hand-over" }}>
                        { "Sign in to the app" }
                    </Button>
                }}>
                    { format!("The Letters app on this computer asks to open your documents on {} as ", page.server) }
                    <strong>{ name.clone() }</strong>
                    { ". Close this page if you did not just ask Letters to sign in." }
                </EmptyState>
                <form id="hand-over" method="post" action={paths::DESKTOP_PAGE}>
                    { hidden("challenge", challenge) }
                    { hidden("port", port) }
                    { hidden("state", state) }
                </form>
                <form class="lt-card__other" method="post" action={paths::SIGN_OUT_PAGE}>
                    { format!("Not {name}? ") }
                    <Button variant={ButtonVariant::Subtle} size={Size::Small} kind={ButtonKind::Submit}>{ "Sign out" }</Button>
                </form>
            </>
        },
    }
}
