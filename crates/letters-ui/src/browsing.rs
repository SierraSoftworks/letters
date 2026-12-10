//! Opening a document a server keeps: one card lists the places of a server the person is signed in to and
//! what each holds, and the document that is pressed is asked of the shell. So is what else the card offers
//! to have done there: a document started or imported, conflict copies merged, and what was thrown away put
//! back. A Markdown or Word file a folder keeps is listed too: under the document of its name, or with the
//! offer to make a document of it.
//!
//! The same card finds a folder for the document the window has open, when it is moved from the name in the
//! bar to somewhere the tree there does not list: it then lists the places a document can go to, and
//! opens none.
//!
//! The window only asks: the shell talks to the server, and answers with what a place holds or with why it
//! could not be read.

use accesskit::Role;
use letters_api::{Entry, EntryKind, Query, Role as Grade, Space, SpaceKind, Tag, Trashed};

use crate::color::fade;
use crate::element::Element;
use crate::icon::{self, Icon};
use crate::layout::MARGIN;
use crate::opening::{Request, day, day_called, seconds};
use crate::servers::{Server, host};
use crate::style::{Align, Dir, Edges, Justify, Look, Ring, Sides};
use crate::text::TextStyle;
use crate::theme::accent;
use crate::threads::{FACE, face, lettered};
use crate::tokens::{self, Color as Ink};
use crate::widgets::{Button, Popover, Segmented, Side, TextField};
use crate::window::Message;

/// How wide the card is where the window has the room.
const WIDTH: f32 = 880.0;
/// How wide the places are, in a tight card too, and how tall they and what they hold stand, whatever is
/// in them.
const PLACES: f32 = 200.0;
const NARROW: f32 = 120.0;
const HEIGHT: f32 = 340.0;
const ROW: f32 = 36.0;
/// The corner of the frame round the places and the list, inside its line.
const INNER: f32 = tokens::RADIUS_CONTROL - 1.0;
/// How many of a document's writers a row shows the faces of, and how wide its columns after the name are:
/// those faces, the day it was made and the day it was last written.
const FACES: usize = 3;
const WRITERS: f32 = FACES as f32 * (FACE + tokens::SPACE_2XS);
const DAY: f32 = 88.0;
/// How wide the end of a row of the trash is, where what was thrown away is put back. A roomy row has it
/// wider, for a button that says in words that it waits.
const BACK: f32 = 104.0;
const BACK_ROOMY: f32 = 120.0;
/// How many of what a search found are listed: the best of them, which is where it is looked for.
const FOUND: usize = 100;

/// How much a card has room for, by how wide it is.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Room {
    /// Names, and what is done with them by buttons that show their icons alone.
    Tight,
    /// And the day a thing was last written or thrown away, with the buttons of a row named.
    Plain,
    /// And who wrote a document and when it was made, with the buttons over the list named.
    Roomy,
}

impl Room {
    fn of(width: f32) -> Self {
        match width {
            width if width >= 760.0 => Self::Roomy,
            width if width >= 540.0 => Self::Plain,
            _ => Self::Tight,
        }
    }
}

/// A place among the documents a server keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// The server itself: the spaces the person has there.
    Spaces,
    /// A folder of a space, by the space's id and the folder's path in it as
    /// [`Entry::path`](letters_api::Entry::path) writes it. The space itself has an empty path.
    Folder { space: String, path: String },
    /// Everything a space holds, in whatever folder of it, as `letters_api::paths::everything` lists it:
    /// what the card searches a space in. It is asked for and never looked at as a place.
    Whole { space: String },
    /// The documents others shared with the person.
    Shared,
    /// The documents the person had open lately.
    Recent,
}

/// Where a server keeps the document a window has open: the card that opens from it starts there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// The [`Server::address`] of the server that keeps it.
    pub server: String,
    /// The space the person reaches it through, and its path there, as `letters_api::Opened` says them.
    /// One that is only shared with them has no space.
    pub space: Option<String>,
    pub path: String,
    /// Its id, as [`Entry::id`](letters_api::Entry::id) lists it.
    pub id: String,
}

/// What a place holds, as its server answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Browsed {
    /// The [`Server::address`] of the server that answered.
    pub server: String,
    pub place: Place,
    /// The person's spaces, for [`Place::Spaces`].
    pub spaces: Vec<Space>,
    /// What every other place holds: its folders first, then its documents.
    pub entries: Vec<Entry>,
}

/// What the card asks of the window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Browsing {
    Show,
    /// Show the card to find a folder for the document the window has open, which is called this.
    Choose(String),
    /// Move that document to the folder that is looked at.
    MoveHere,
    Close,
    /// Look at the server at this address.
    Server(String),
    /// Look at a place of the server.
    Go(Place),
    /// Open the document with this id.
    Open(String),
    /// Choose a file of this device instead, or a folder of it for the document that is moved.
    Device,
    /// Start a document in the folder that is looked at.
    New,
    /// List what the place holds by this, or the other way round if it is listed so already.
    Sort(Order),
    /// Merge its conflict copies into the document with this id.
    Merge(String),
    /// Make a document in the folder that is looked at out of a file of this device.
    Import,
    /// Find what the field holds: in the whole space of the folder that is looked at, or among the
    /// documents of another place.
    Seek(String),
    /// Enter in the field, which takes the best of what was found.
    Take,
    /// Make a document of the Markdown or Word file at this path in the space that is looked at.
    Bring(String),
    /// Look at what was thrown away on the server.
    Trash,
    /// Put back what `file` names in the trash of this space.
    PutBack {
        space: String,
        file: String,
    },
}

/// What the documents of a place are listed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// From A to Z.
    Name,
    /// The last written first.
    Modified,
}

/// The document a card finds a folder for.
struct Moved {
    name: String,
    /// Whether a server keeps it. It then stays with that server, and no folder of the device is offered.
    kept: bool,
}

#[derive(Default)]
pub(crate) struct Browser {
    open: bool,
    /// The document the card finds a folder for, in place of opening one.
    moved: Option<Moved>,
    /// The address of the server that is looked at.
    server: String,
    /// The document the card was opened from, while the person is signed in to its server. The card starts
    /// in its folder, and its row takes the keyboard.
    from: Option<Stored>,
    /// Its spaces, once it has said.
    spaces: Option<Vec<Space>>,
    /// The place that is looked at, and what it holds once the server has said.
    place: Option<Place>,
    entries: Option<Vec<Entry>>,
    /// The trash is looked at in place of `place`, and what is in it once the server has said.
    binned: bool,
    thrown: Option<Vec<Trashed>>,
    /// What the field holds, to find documents by.
    sought: String,
    /// The space that is searched while a folder of it is looked at, and everything it holds once the
    /// server has said. It is asked for when the search starts, and let go when it ends.
    whole: Option<(String, Option<Vec<Entry>>)>,
    /// Why the last place could not be read, or what was asked of a row could not be done.
    notice: Option<String>,
    /// The rows whose answer is waited for, in the order they were asked: a document whose conflict copies
    /// are merged by its id, and what is put back by its space and what names it in the trash.
    busy: Vec<String>,
    /// What the person chose to list a place by, and whether that is turned round.
    chosen: Option<(Order, bool)>,
    /// What the place holds has just come, and its first row takes the keyboard.
    fresh: bool,
    /// The time when the card opened, in seconds since 1970, and the person's zone in minutes.
    now: Option<u64>,
    zone: i32,
}

impl Browser {
    pub fn open(&self) -> bool {
        self.open
    }

    pub fn close(&mut self) {
        (self.open, self.notice) = (false, None);
    }

    /// Takes in what a place holds. An answer about a place that is no longer looked at is late, and is
    /// let go.
    pub fn told(&mut self, listing: Browsed, requests: &mut Vec<Request>) {
        if !self.open || listing.server != self.server {
            return;
        }
        if listing.place == Place::Spaces {
            // The card opens on the person's own space, or on what is shared with them if they have none.
            if self.place.is_none() && !self.binned {
                let own = listing.spaces.iter().find(|space| space.kind == SpaceKind::Personal);
                let first = own.or(listing.spaces.first()).map(|space| within(space, ""));
                // Opened from a document of this server, it starts where that document is.
                let beside = self.from.as_ref().filter(|from| from.server == self.server).and_then(|from| {
                    let folder = from.path.rsplit_once('/').map_or("", |(folder, _)| folder);
                    match &from.space {
                        Some(space) => {
                            listing.spaces.iter().find(|known| known.id == *space).map(|space| within(space, folder))
                        }
                        // What is only shared with the person is in no folder they could move it from.
                        None => self.moved.is_none().then_some(Place::Shared),
                    }
                });
                self.go(beside.or(first).unwrap_or(Place::Shared), requests);
            }
            self.spaces = Some(listing.spaces);
        } else if let Place::Whole { space } = &listing.place {
            if let Some((_, held)) = self.whole.as_mut().filter(|(sought, _)| sought == space) {
                (*held, self.notice) = (Some(listing.entries), None);
            }
        } else if !self.binned && self.place.as_ref() == Some(&listing.place) {
            // What a merge changed in the folder it changed in the space that is searched.
            // What is found stays until the answer comes.
            if let (false, Some((space, _))) = (self.busy.is_empty(), &self.whole) {
                let place = Place::Whole { space: space.clone() };
                requests.push(Request::Browse { server: self.server.clone(), place });
            }
            // The answer to a merge leaves the keyboard where the person has it.
            self.fresh |= self.busy.is_empty();
            self.answered(|id| listing.entries.iter().any(|entry| copy(entry).is_some_and(|(_, shared)| shared == id)));
            (self.entries, self.notice) = (Some(listing.entries), None);
        }
    }

    /// Takes one answer to what was asked of a row: the rows that are no longer `listed` wait no more. An
    /// answer that left them all there was for the first that was asked, so that none waits for ever.
    fn answered(&mut self, listed: impl Fn(&str) -> bool) {
        let waited = self.busy.len();
        self.busy.retain(|row| listed(row));
        if self.busy.len() == waited && waited > 0 {
            self.busy.remove(0);
        }
    }

    /// Takes in what is in a server's trash. An answer that comes when that trash is not looked at is late,
    /// and is let go.
    pub fn trashed(&mut self, server: &str, thrown: Vec<Trashed>) {
        if self.open && self.binned && server == self.server {
            self.answered(|row| thrown.iter().any(|gone| binned(gone) == row));
            (self.thrown, self.notice) = (Some(thrown), None);
        }
    }

    /// Takes in why the place that was asked for could not be read, or why what was asked of a row was not
    /// done: that row waits no more, and can be asked again. One that comes when nothing is asked is about
    /// a place that was left.
    pub fn refused(&mut self, why: &str) {
        let asked = if self.binned { self.thrown.is_none() } else { self.entries.is_none() };
        let searched = matches!(self.whole, Some((_, None)));
        if self.open && (asked || searched || !self.busy.is_empty()) {
            // A space that could not be read is asked for again when more is typed.
            if searched {
                self.whole = None;
            }
            self.notice = Some(why.to_owned());
            self.answered(|_| true);
        }
    }

    /// Takes in the document the card is next opened from, if a server keeps it.
    pub fn beside(&mut self, stored: Option<Stored>) {
        self.from = stored;
    }

    /// Takes in where the person is signed in. The card of a server they are signed out of goes.
    pub fn signed(&mut self, servers: &[Server]) {
        if !servers.iter().any(|server| server.address == self.server) {
            self.close();
        }
    }

    /// Does what the card asked. `servers` are those the person is signed in to, and `clock` the time now
    /// with the person's zone.
    pub fn update(
        &mut self,
        message: Browsing,
        servers: &[Server],
        clock: (Option<u64>, i32),
        requests: &mut Vec<Request>,
    ) {
        match message {
            Browsing::Show | Browsing::Choose(_) => {
                // The server of the document it is opened from, else the one that was looked at last, while
                // the person is still signed in to it.
                let at = |address: &str| servers.iter().find(|server| server.address == address);
                self.from = self.from.take().filter(|from| at(&from.server).is_some());
                let known = self.from.as_ref().and_then(|from| at(&from.server)).or_else(|| at(&self.server));
                let Some(server) = known.or(servers.first()) else { return };
                self.moved = match message {
                    Browsing::Choose(name) => Some(Moved { name, kept: self.from.is_some() }),
                    _ => None,
                };
                (self.open, (self.now, self.zone)) = (true, clock);
                self.look(server.address.clone(), requests);
            }
            Browsing::Close => self.close(),
            Browsing::Server(server) => {
                // A document a server keeps is moved among that server's folders.
                let stays = self.moved.as_ref().is_some_and(|moved| moved.kept);
                if server != self.server && !stays && servers.iter().any(|known| known.address == server) {
                    self.look(server, requests);
                }
            }
            Browsing::MoveHere => {
                if let Some((space, path)) = self.target() {
                    let (server, space, path) = (self.server.clone(), space.to_owned(), path.to_owned());
                    requests.push(Request::MoveTo { server, space, path });
                    self.close();
                }
            }
            Browsing::Go(place) => self.go(place, requests),
            Browsing::Open(id) => {
                requests.push(Request::OpenFrom { server: self.server.clone(), id });
                self.close();
            }
            Browsing::Device => {
                match &self.moved {
                    None => requests.push(Request::OpenDialog),
                    Some(Moved { kept: false, .. }) => requests.push(Request::MoveElsewhere),
                    Some(Moved { kept: true, .. }) => return,
                }
                self.close();
            }
            Browsing::New | Browsing::Import if self.moved.is_some() => {}
            Browsing::New | Browsing::Import => {
                if let Some((space, path)) = self.written() {
                    let (server, space, path) = (self.server.clone(), space.to_owned(), path.to_owned());
                    requests.push(match message {
                        Browsing::Import => Request::ImportAt { server, space, path },
                        _ => Request::NewAt { server, space, path },
                    });
                    self.close();
                }
            }
            Browsing::Bring(path) => {
                if let Some((space, _)) = self.written() {
                    requests.push(Request::ImportFile { server: self.server.clone(), space: space.to_owned(), path });
                    self.close();
                }
            }
            Browsing::Sort(by) => {
                let turned = self.order().is_some_and(|(at, turned)| at == by && !turned);
                // The keyboard stays on the heading, to turn the order round with.
                (self.chosen, self.fresh) = (Some((by, turned)), false);
            }
            Browsing::Seek(sought) => {
                (self.sought, self.fresh) = (sought, false);
                self.seek(requests);
            }
            Browsing::Take => {
                let best = self.found().and_then(|found| found.first().and_then(|entry| does(entry)));
                if let Some(best) = best {
                    self.update(best, servers, clock, requests);
                }
            }
            Browsing::Trash => {
                self.unseek();
                (self.binned, self.thrown, self.notice) = (true, None, None);
                requests.push(Request::BrowseTrash { server: self.server.clone() });
            }
            // The answer to either is the list without the row. The list stays meanwhile, and only that row
            // says that it waits.
            Browsing::PutBack { space, file } => {
                self.busy.push(format!("{space}/{file}"));
                self.notice = None;
                requests.push(Request::PutBack { server: self.server.clone(), space, file });
            }
            Browsing::Merge(id) => {
                if let Some(place) = self.place.clone() {
                    requests.push(Request::MergeConflictsOf { server: self.server.clone(), id: id.clone(), place });
                    self.busy.push(id);
                    self.notice = None;
                }
            }
        }
    }

    /// What the place is listed by, and whether that is turned round: by name, as a server lists it, until
    /// the person chooses. What was open lately stays in the order it was opened in.
    fn order(&self) -> Option<(Order, bool)> {
        match self.place {
            // What a search found is listed best first.
            _ if self.seeking() => None,
            Some(Place::Recent) | None => None,
            Some(_) => Some(self.chosen.unwrap_or((Order::Name, false))),
        }
    }

    /// What the place holds in the order it is listed in. A file in another format than the document of its
    /// name has no row: that document's row says so.
    fn sorted<'a>(&self, entries: &'a [Entry]) -> Vec<&'a Entry> {
        let under = |entry: &Entry| {
            let beside = loose(entry).flatten()?;
            entries.iter().find(|above| above.id.is_some() && above.path == beside && above.space == entry.space)
        };
        let mut rows: Vec<&Entry> = entries.iter().filter(|entry| under(entry).is_none()).collect();
        let Some((by, turned)) = self.order() else { return rows };
        let folder = |entry: &Entry| entry.kind == EntryKind::Folder;
        rows.sort_by(|a, b| {
            let names = a.name.to_lowercase().cmp(&b.name.to_lowercase());
            let within = match by {
                Order::Name => names,
                Order::Modified if !folder(a) => b.modified.cmp(&a.modified),
                // Folders keep to their names: when one was last written says little of what is in it.
                Order::Modified => return folder(b).cmp(&folder(a)).then(names),
            };
            folder(b).cmp(&folder(a)).then(if turned { within.reverse() } else { within })
        });
        rows
    }

    /// The folder that is looked at, by its space and its path there, if the person may write in it: a
    /// document is started only in a space they edit.
    fn written(&self) -> Option<(&str, &str)> {
        let Some(Place::Folder { space, path }) = &self.place else { return None };
        let known = self.spaces.as_deref()?.iter().find(|known| known.id == *space)?;
        (known.role >= Grade::Editor).then_some((space.as_str(), path.as_str()))
    }

    /// The folder the document that is moved would go to, by its space and its path there: the one that is
    /// looked at, if the person may write in it and the document is not in it already.
    fn target(&self) -> Option<(&str, &str)> {
        self.moved.as_ref()?;
        self.written().filter(|_| !self.holds())
    }

    /// Whether the folder that is looked at is the one the server keeps the moved document in.
    fn holds(&self) -> bool {
        let (Some(from), Some(Place::Folder { space, path })) = (&self.from, &self.place) else { return false };
        let folder = from.path.rsplit_once('/').map_or("", |(folder, _)| folder);
        from.server == self.server && from.space.as_ref() == Some(space) && folder == path
    }

    /// Whether something is searched for.
    fn seeking(&self) -> bool {
        !self.binned && !Query::parse(&self.sought).is_empty()
    }

    /// Asks for everything in the space that is looked at, once, when something is searched for there.
    /// What a search no longer needs is let go, so that the next one reads the space as it is then.
    fn seek(&mut self, requests: &mut Vec<Request>) {
        let space = match &self.place {
            Some(Place::Folder { space, .. }) if self.seeking() => space,
            _ => return self.whole = None,
        };
        if self.whole.as_ref().is_none_or(|(asked, _)| asked != space) {
            self.whole = Some((space.clone(), None));
            self.notice = None;
            requests
                .push(Request::Browse { server: self.server.clone(), place: Place::Whole { space: space.clone() } });
        }
    }

    /// Ends a search.
    fn unseek(&mut self) {
        (self.whole, self.sought) = (None, String::new());
    }

    /// What the search found, the best first: in the whole space of a folder, or among the documents of
    /// another place. `None` while nothing is searched for, and until the server has said what there is.
    fn found(&self) -> Option<Vec<&Entry>> {
        if !self.seeking() {
            return None;
        }
        let among = match &self.place {
            Some(Place::Folder { .. }) => self.whole.as_ref()?.1.as_deref()?,
            _ => self.entries.as_deref()?,
        };
        Some(Query::parse(&self.sought).rank(among))
    }

    /// Turns to a server, and asks what spaces the person has there.
    fn look(&mut self, server: String, requests: &mut Vec<Request>) {
        self.unseek();
        (self.spaces, self.place, self.entries, self.notice, self.binned) = (None, None, None, None, false);
        requests.push(Request::Browse { server: server.clone(), place: Place::Spaces });
        self.server = server;
    }

    /// Turns to a place of the server, and asks what it holds.
    fn go(&mut self, place: Place, requests: &mut Vec<Request>) {
        self.unseek();
        (self.entries, self.notice, self.binned) = (None, None, false);
        self.busy.clear();
        requests.push(Request::Browse { server: self.server.clone(), place: place.clone() });
        self.place = Some(place);
    }

    /// The card over the middle of a window this wide, while it is open: see `settings::Dialog::view`.
    pub fn view(&self, servers: &[Server], window: f32) -> Option<Element<Message>> {
        if !self.open {
            return None;
        }
        let width = WIDTH.min(window - 2.0 * MARGIN);
        let room = Room::of(width);
        let title = match &self.moved {
            Some(moved) => format!("Move \u{201c}{}\u{201d}", moved.name),
            None => "Open".to_owned(),
        };
        let head = Element::row()
            .align(Align::Center)
            .justify(Justify::Between)
            .gap(tokens::SPACE_MD)
            .child(Element::text(title, TextStyle::title().size(tokens::TEXT_XL)).shrink())
            .child(Button::icon_only(icon::X, "Close").subtle().small().on_press(send(Browsing::Close)));
        // A document a server keeps is moved at that server, which is then the only one there is.
        let kept = self.moved.as_ref().is_some_and(|moved| moved.kept);
        let own: Vec<Server> = servers.iter().filter(|server| kept && server.address == self.server).cloned().collect();
        let servers = if kept { own.as_slice() } else { servers };
        // One server is named. Of several, one is chosen.
        let from: Element<Message> = match servers {
            [only] => Element::row()
                .align(Align::Center)
                .gap(tokens::SPACE_XS)
                .fg(tokens::FG_MUTED)
                .child(Element::icon(icon::CLOUD, 16.0))
                .child(Element::text(host(&only.address), TextStyle::control()).shrink()),
            several => {
                let mut choice = Segmented::new("Server");
                for server in several {
                    let chosen = server.address == self.server;
                    choice =
                        choice.segment(host(&server.address), chosen, send(Browsing::Server(server.address.clone())));
                }
                choice.into()
            }
        };
        // Named, they would leave several servers too little of a card that is not roomy.
        let brief = room == Room::Tight || (room < Room::Roomy && servers.len() > 1);
        let sources = Element::row()
            .align(Align::Center)
            .justify(Justify::Between)
            .gap(tokens::SPACE_MD)
            .child(from)
            .children(self.made(brief));
        let line = || Element::row().width(1.0).bg(tokens::LINE).decorative();
        let body = Element::row()
            .height(HEIGHT)
            .border(Edges::all(1.0), tokens::LINE)
            .radius(tokens::RADIUS_CONTROL)
            .child(self.places(room))
            .child(line())
            .child(self.held(room));
        let content = Element::column()
            .width(width)
            .gap(tokens::SPACE_MD)
            .padding(Edges { top: tokens::SPACE_LG, ..Edges::all(tokens::SPACE_XL) })
            .child(head)
            .child(sources)
            // A folder to move to is walked to: a search finds documents.
            .children(self.moved.is_none().then(|| self.field()))
            .child(body)
            .children(self.foot());
        let dialog = Popover::new(content)
            .flush()
            .label(if self.moved.is_some() { "Choose a folder" } else { "Open" })
            .max_width(width)
            .modal()
            .open(true)
            .on_close(send(Browsing::Close));
        Some(Element::row().overlay().popover(dialog))
    }

    /// The field that finds documents: in every folder of the space that is looked at, or among what
    /// another place lists. The trash is not searched.
    fn field(&self) -> Element<Message> {
        let space = match &self.place {
            Some(Place::Folder { space, .. }) => {
                self.spaces.as_deref().unwrap_or_default().iter().find(|known| known.id == *space)
            }
            _ => None,
        };
        let hint = match (&self.place, space) {
            _ if self.binned => "Search".to_owned(),
            (_, Some(space)) => format!("Search {} and its folders", space.name),
            (Some(Place::Shared), _) => "Search what is shared with you".to_owned(),
            (Some(Place::Recent), _) => "Search recent documents".to_owned(),
            _ => "Search".to_owned(),
        };
        let field = TextField::new("Search", &self.sought)
            .placeholder(hint)
            .disabled(self.binned || self.place.is_none())
            .on_input(|sought| send(Browsing::Seek(sought)))
            .on_submit(send(Browsing::Take));
        Element::from(field).description(
            "Letters of a name or its folders, and filters such as author:sam, is:folder or before:2026-11-01",
        )
    }

    /// The places of the server down the card's side: the person's spaces, then what reaches them from
    /// other people's, what they had open lately, and what was thrown away. Under them, the way to a file
    /// of this device.
    fn places(&self, room: Room) -> Element<Message> {
        let spaces = self.spaces.as_deref().unwrap_or_default().iter().map(|space| {
            let mark = if space.kind == SpaceKind::Personal { icon::FOLDER } else { icon::USERS };
            (mark, space.name.as_str(), within(space, ""))
        });
        // A document is moved to a folder of a space, and to no other place.
        let others = [(icon::LINK, "Shared with me", Place::Shared), (icon::HISTORY, "Recent", Place::Recent)];
        let others = others.into_iter().filter(|_| self.moved.is_none());
        let rows = spaces.chain(others).enumerate().map(|(at, (mark, name, place))| {
            // A folder of a space is in that space.
            let here = match (&self.place, &place) {
                _ if self.binned => false,
                (Some(Place::Folder { space: at, .. }), Place::Folder { space, .. }) => at == space,
                (at, place) => at.as_ref() == Some(place),
            };
            // The first place stands against the top of the frame.
            let meets = if at == 0 { Meets::Top } else { Meets::Nothing };
            beside(mark, name, here, meets).selected(here).on_press(send(Browsing::Go(place)))
        });
        let trash = beside(icon::TRASH_2, "Trash", self.binned, Meets::Nothing)
            .selected(self.binned)
            .on_press(send(Browsing::Trash));
        let trash = self.moved.is_none().then_some(trash);
        let places = Element::column()
            .grow(1.0)
            .shrink()
            .role(Role::ListBox)
            .label("Places")
            .arrows(Dir::Column)
            .one_stop()
            .scroll()
            .children(rows)
            .children(trash);
        // Not a place of the server: it leaves the card for the system's own dialog, so it stands under
        // the places and stays there while they scroll. A document a server keeps does not move to it.
        let about = match &self.moved {
            None => Some("Open a file from this device"),
            Some(Moved { kept: false, .. }) => Some("Choose a folder on this device"),
            Some(Moved { kept: true, .. }) => None,
        };
        let device = about.map(|about| {
            let device = beside(icon::MONITOR, "This device", false, Meets::Bottom)
                .role(Role::Button)
                .description(about)
                .on_press(send(Browsing::Device));
            [Element::row().height(1.0).bg(tokens::LINE).decorative(), device]
        });
        Element::column()
            .width(if room == Room::Tight { NARROW } else { PLACES })
            // Places scrolled part of the way under the frame's corner do not show over it.
            .radius(INNER)
            .square(Sides::RIGHT)
            .clip()
            .child(places)
            .children(device.into_iter().flatten())
    }

    /// Under the list while a document is moved: the button that moves it to the folder that is looked at,
    /// and why it does not go there where it does not.
    fn foot(&self) -> Option<Element<Message>> {
        self.moved.as_ref()?;
        let Some(Place::Folder { space, path }) = self.place.as_ref().filter(|_| !self.binned) else { return None };
        let named = self.spaces.as_deref()?.iter().find(|known| known.id == *space)?.name.as_str();
        let here = path.rsplit('/').next().filter(|folder| !folder.is_empty()).unwrap_or(named);
        let why = match self.target() {
            Some(_) => None,
            None if self.holds() => Some("The document is already in this folder."),
            None => Some("You can read this space, but not add to it."),
        };
        let moving = Button::new(format!("Move to {here}")).primary().disabled(why.is_some());
        // The sentence has the room the button leaves, and the button is under the list's own edge.
        let why =
            why.map(|why| Element::text(why, quiet()).fg(tokens::FG_MUTED).role(Role::Status).label(why).shrink());
        let foot = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_MD)
            .child(Element::row().width(0.0).grow(1.0).clip().children(why))
            .child(moving.on_press(send(Browsing::MoveHere)));
        Some(foot)
    }

    /// What is made in the folder that is looked at, where the person may write: a document started there,
    /// or one made out of a file of this device.
    fn made(&self, brief: bool) -> Option<Element<Message>> {
        let (space, path) = self.written().filter(|_| !self.binned && self.moved.is_none())?;
        let named = self.spaces.as_deref()?.iter().find(|known| known.id == space)?.name.as_str();
        let here = path.rsplit('/').next().filter(|folder| !folder.is_empty()).unwrap_or(named);
        let made = Element::row()
            .gap(tokens::SPACE_XS)
            .child(act("Import", icon::FILE_UP, Some(Browsing::Import), format!("Into {here}"), brief))
            .child(act("New document", icon::PLUS, Some(Browsing::New), format!("In {here}"), brief));
        Some(made)
    }

    /// What the place that is looked at holds, under the way that leads to it.
    fn held(&self, room: Room) -> Element<Message> {
        // What is too long for a row is cut short there: the pane is as wide as the card leaves it.
        let pane = Element::column()
            .grow(1.0)
            .shrink()
            .padding(Edges::all(tokens::SPACE_XS))
            .gap(tokens::SPACE_XS)
            .children(self.way(room));
        let said = |sentence: &str, role: Role, ink: Ink| {
            // Set in as far as the rows it stands for.
            let sentence = Element::paragraph(sentence, quiet()).fg(ink).role(role).label(sentence);
            Element::column().padding(Edges::all(tokens::SPACE_SM)).child(sentence)
        };
        let quietly = |sentence: &str| said(sentence, Role::Status, tokens::FG_MUTED);
        let loading = format!("Loading documents from {}.", host(&self.server));
        // Why a place could not be read stands in place of what it holds, and why what was asked of a row
        // was not done stands over the list it is in.
        let pane = pane.children(self.notice.as_deref().map(|why| said(why, Role::Alert, tokens::DANGER)));
        let known = match (self.binned, self.seeking()) {
            (true, _) => self.thrown.is_some(),
            (false, true) => self.found().is_some(),
            (false, false) => self.entries.is_some(),
        };
        if self.notice.is_some() && !known {
            return pane;
        }
        let today = self.now.map(|now| day(now, self.zone));
        if self.binned {
            return match self.thrown.as_deref() {
                None => pane.child(quietly(&loading)),
                Some([]) => pane.child(quietly("The trash is empty.")),
                Some(thrown) => pane.child(gone_heads(room)).child(self.gone(thrown, today, room)),
            };
        }
        if self.seeking() {
            let Some(found) = self.found() else { return pane.child(quietly(&loading)) };
            if found.is_empty() {
                return pane.child(quietly(NOTHING));
            }
            let rows = found.iter().take(FOUND).enumerate().map(|(at, entry)| {
                let row = self.entry(entry, today, room, true);
                if at == 0 { row.heir() } else { row }
            });
            let list = Element::column()
                .grow(1.0)
                .shrink()
                .role(Role::ListBox)
                .label("Documents")
                .arrows(Dir::Column)
                .one_stop()
                .scroll()
                .children(rows);
            let more = (found.len() > FOUND).then(|| quietly(&format!("Showing the best {FOUND} of {}.", found.len())));
            return pane.child(self.heads(room)).child(list).children(more);
        }
        let entries = match self.entries.as_deref() {
            None => return pane.child(quietly(&loading)),
            Some([]) => {
                let none = match self.place {
                    Some(Place::Shared) => "No documents have been shared with you yet.",
                    Some(Place::Recent) => "You have not opened any documents from this server yet.",
                    _ => "This folder is empty.",
                };
                return pane.child(quietly(none));
            }
            Some(entries) => entries,
        };
        // The first of them takes the keyboard as they come, so that a folder gone into with Enter is
        // walked on with the arrow keys. The document the card was opened from takes it instead.
        let sorted = self.sorted(entries);
        let from = self.from.as_ref().filter(|_| self.fresh);
        let from = from.and_then(|from| sorted.iter().position(|entry| entry.id.as_deref() == Some(&from.id)));
        let first = from.unwrap_or(0);
        let rows = sorted.into_iter().enumerate().map(|(at, entry)| {
            let row = self.entry(entry, today, room, false);
            match at == first {
                // However far down the list it is, that document is in sight.
                true if self.fresh => row.takes_focus().heir().in_view(from.is_some()),
                // The list is walked on from its top when the row that had the keyboard was merged away.
                true => row.heir(),
                false => row,
            }
        });
        let list = Element::column()
            .grow(1.0)
            .shrink()
            .role(Role::ListBox)
            .label("Documents")
            .arrows(Dir::Column)
            .one_stop()
            .scroll()
            .children(rows);
        pane.child(self.heads(room)).child(list)
    }

    /// What stands in each column of the list, over it. The two a place is listed by are pressed for it.
    fn heads(&self, room: Room) -> Element<Message> {
        let plain = |name: &str, width: f32| {
            Element::row().width(width).child(Element::text(name, small()).fg(tokens::FG_MUTED))
        };
        let more = [plain("Contributors", WRITERS), plain("Created", DAY)];
        let day = Element::row().width(DAY).child(self.head("Modified", Order::Modified));
        Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_SM)
            .padding(Edges::xy(tokens::SPACE_SM, 0.0))
            .child(Element::row().grow(1.0).child(self.head("Name", Order::Name)))
            .children(more.into_iter().filter(|_| room == Room::Roomy))
            .children((room > Room::Tight).then_some(day))
    }

    /// The heading of a column the place is listed by, with which way it runs while it is.
    fn head(&self, name: &str, by: Order) -> Element<Message> {
        let said = Element::text(name, small());
        let Some((at, turned)) = self.order() else { return said.fg(tokens::FG_MUTED) };
        let head = Element::row()
            .align(Align::Center)
            .gap(tokens::SPACE_2XS)
            .radius(tokens::RADIUS_CONTROL)
            .fg(tokens::FG_MUTED)
            .hover(Look::NONE.with_fg(tokens::FG))
            .ring(Ring::Outline(2.0))
            .role(Role::Button)
            .label(name)
            .focusable()
            .on_press(send(Browsing::Sort(by)))
            .child(said);
        if at != by {
            return head;
        }
        // Names run up from A and days run back from today, until the order is turned round.
        let (mark, sorted) = match (by, turned) {
            (Order::Name, false) => (icon::CHEVRON_UP, "Sorted from A to Z"),
            (Order::Name, true) => (icon::CHEVRON_DOWN, "Sorted from Z to A"),
            (Order::Modified, false) => (icon::CHEVRON_DOWN, "Sorted newest first"),
            (Order::Modified, true) => (icon::CHEVRON_UP, "Sorted oldest first"),
        };
        head.description(sorted).child(Element::icon(mark, 12.0))
    }

    /// What was thrown away on the server, the last first: each with where it was and the day it went. Whoever
    /// edits in its space puts it back from its row.
    fn gone(&self, thrown: &[Trashed], today: Option<i64>, room: Room) -> Element<Message> {
        let rows = thrown.iter().enumerate().map(|(at, gone)| {
            let folder = gone.kind == EntryKind::Folder;
            // Where it was: its space, and its folders there.
            let space = self.spaces.as_deref().unwrap_or_default().iter().find(|space| space.id == gone.space);
            let folders = gone.folder.split('/').filter(|folder| !folder.is_empty());
            let was: Vec<&str> = space.map(|space| space.name.as_str()).into_iter().chain(folders).collect();
            let was = (!was.is_empty()).then(|| was.join(" / "));
            let when = day_called(day(gone.thrown, self.zone), today);
            let kind = if folder { "Folder" } else { "Document" };
            let told = [
                Some(kind.to_owned()),
                was.as_ref().map(|was| format!("Was in {was}")),
                Some(format!("Thrown away {when}")),
            ];
            let about: Vec<String> = told.into_iter().flatten().collect();
            let waits = self.busy.contains(&binned(gone));
            let back = (gone.role >= Grade::Editor).then(|| {
                let asked = Browsing::PutBack { space: gone.space.clone(), file: gone.file.clone() };
                let name = gone.name.as_str();
                match waits {
                    true => act("Putting back", icon::HOURGLASS, None, name, room < Room::Roomy),
                    false => act("Put back", icon::UNDO_2, Some(asked), name, room == Room::Tight),
                }
            });
            let muted = |said: String| Element::text(said, quiet()).fg(tokens::FG_MUTED);
            // A tight card has room for the name alone, and no column to keep the button under.
            let (was, when, end) = match room {
                Room::Tight => (None, None, Element::row()),
                _ => (was, Some(Element::row().width(DAY).child(muted(when))), Element::row().width(end(room))),
            };
            let row = option(if folder { icon::FOLDER } else { icon::FILE_TEXT }, &gone.name)
                .key(binned(gone).as_str())
                .description(about.join(", "))
                .child(Element::row().width(0.0).grow(1.0).clip().children(was.map(|was| muted(was).shrink())))
                .children(when)
                .child(end.justify(Justify::End).children(back));
            // The button that was pressed is not one while it waits, and the row has the keyboard for it.
            // When it has gone, the list is walked on from its top.
            let row = if waits { row.takes_focus() } else { row };
            if at == 0 { row.heir() } else { row }
        });
        Element::column()
            .grow(1.0)
            .shrink()
            .role(Role::ListBox)
            .label("Trash")
            .arrows(Dir::Column)
            .one_stop()
            .scroll()
            .children(rows)
    }

    /// The way to the folder that is looked at, from its space down. Each step but the last leads back.
    /// A tight card has room for the folder's own name alone, with one step that leads up from it.
    fn way(&self, room: Room) -> Option<Element<Message>> {
        let Some(Place::Folder { space, path }) = self.place.as_ref().filter(|_| !self.binned) else { return None };
        let name = self
            .spaces
            .as_deref()
            .unwrap_or_default()
            .iter()
            .find(|known| known.id == *space)
            .map(|space| space.name.as_str());
        let folders: Vec<&str> = path.split('/').filter(|folder| !folder.is_empty()).collect();
        let mut way = Element::row().align(Align::Center).gap(tokens::SPACE_2XS).role(Role::Group).label("Folder");
        let steps = [name.unwrap_or("Space")].into_iter().chain(folders.iter().copied()).enumerate();
        let tight = room == Room::Tight;
        for (at, step) in steps.skip(if tight { folders.len().saturating_sub(1) } else { 0 }) {
            if at > 0 && !tight {
                way = way.child(Element::icon(icon::CHEVRON_RIGHT, 14.0).fg(tokens::FG_MUTED).decorative());
            }
            if at == folders.len() {
                // Set in as far as a step that is pressed, and as the rows under it.
                let here = Element::text(step, quiet().weight(600)).shrink();
                way = way.child(Element::row().padding(Edges::xy(tokens::SPACE_SM, 0.0)).shrink().child(here));
            } else {
                let back = Place::Folder { space: space.clone(), path: folders[..at].join("/") };
                let up = match tight {
                    true => Element::from(Button::icon_only(icon::ARROW_LEFT, step).subtle().small())
                        .tooltip(step, Side::Top),
                    // A step gives up the end of its name before the way outgrows the card.
                    false => Button::new(step).subtle().small().shrink().into(),
                };
                way = way.child(up.on_press(send(Browsing::Go(back))));
            }
        }
        Some(way.shrink().height(tokens::CONTROL_HEIGHT_SM))
    }

    /// One folder or document of the place. A folder is gone into, a document is opened, and a file that
    /// could not be read as a document is only listed. So is a conflict copy, which goes by the id of the
    /// document it is a copy of: whoever edits there merges it into that document from its row. A document
    /// that is also kept as a Markdown or Word file of its name is marked, and names those files under the
    /// pointer. Of such a file with no document, whoever edits there makes one from its row. One that a
    /// search `found` says what folder it is in.
    fn entry(&self, entry: &Entry, today: Option<i64>, room: Room, found: bool) -> Element<Message> {
        if let Some(beside) = loose(entry) {
            return self.file(entry, beside.is_some(), today, room);
        }
        let folder = entry.kind == EntryKind::Folder;
        let also = self.also(entry);
        let kept = (!also.is_empty()).then(|| format!("Also kept as {}", also.join(", ")));
        let formats = kept.as_deref().map(|kept| {
            Element::row()
                .align(Align::Center)
                .gap(tokens::SPACE_2XS)
                .padding(Edges::xy(tokens::SPACE_XS, 1.0))
                .radius(tokens::RADIUS_CONTROL)
                .border(Edges::all(1.0), tokens::LINE)
                .fg(tokens::FG_MUTED)
                .child(Element::icon(icon::COPY, 12.0))
                .child(Element::text(format!("+{}", also.len()), small()))
                .tooltip(kept, Side::Top)
        });
        // While a document is moved the list is there for its folders: nothing in it is opened or merged.
        let moving = self.moved.is_some();
        let merges = copy(entry).filter(|_| entry.role >= Grade::Editor && !moving);
        let waits = merges.is_some_and(|(_, id)| self.busy.iter().any(|row| row == id));
        let merge = merges.map(|(of, id)| {
            let original = of.rsplit_once('/').map_or(of, |(_, name)| name);
            let original = original.strip_suffix(".let").unwrap_or(original);
            let (into, brief) = (format!("Into {original}"), room == Room::Tight);
            match waits {
                true => act("Merging", icon::HOURGLASS, None, into, brief),
                false => act("Merge conflicts", icon::GIT_MERGE, Some(Browsing::Merge(id.to_owned())), into, brief),
            }
        });
        let merged = merge.is_some();
        let does = does(entry).filter(|does| !moving || matches!(does, Browsing::Go(_)));
        // Where it is comes first, and the button says what the note would.
        let folders = entry.path.rsplit_once('/').filter(|_| found).map(|(folders, _)| folders.replace('/', " / "));
        let noted = [folders.map(|folders| format!("In {folders}")), notes(&entry.tags, !merged)];
        let noted: Vec<String> = noted.into_iter().flatten().collect();
        let noted = (!noted.is_empty()).then(|| noted.join(", "));
        let called = |seconds: u64| day_called(day(seconds, self.zone), today);
        let made = entry.created.as_deref().and_then(seconds).map(called);
        let when = (!folder).then(|| called(entry.modified));
        // A screen reader is told the row whole, in the order it is read across.
        let kind = if folder { "Folder" } else { "Document" };
        let by = (!entry.contributors.is_empty()).then(|| format!("By {}", entry.contributors.join(", ")));
        let told = [
            Some(kind.to_owned()),
            noted.clone(),
            kept.clone(),
            by,
            made.as_ref().map(|made| format!("Created {made}")),
            when.as_ref().map(|when| format!("Modified {when}")),
        ];
        let about: Vec<String> = told.into_iter().flatten().collect();
        let mark = if folder { icon::FOLDER } else { icon::FILE_TEXT };
        let key = format!("{}/{}/{}", entry.space.as_deref().unwrap_or_default(), entry.path, entry.name);
        // The note has the room the name and the day leave, and is cut short in it: the name is what a
        // document is found by.
        let noted = noted.as_deref().map(|noted| Element::text(noted, quiet()).fg(tokens::FG_MUTED).shrink());
        let on = |said: Option<String>| {
            Element::row().width(DAY).children(said.map(|said| Element::text(said, quiet()).fg(tokens::FG_MUTED)))
        };
        let row = option(mark, &entry.name)
            .key(key.as_str())
            .description(about.join(", "))
            .children(formats)
            .children(merge)
            .child(Element::row().width(0.0).grow(1.0).clip().children(noted))
            .children([writers(&entry.contributors), on(made)].into_iter().filter(|_| room == Room::Roomy))
            .children((room > Room::Tight).then(|| on(when)));
        match does {
            Some(does) => row.on_press(send(does)),
            // The button that was pressed is not one while it waits, and the row has the keyboard for it.
            None if waits => row.takes_focus(),
            // The row of a copy is there for its button.
            None if merged => row,
            None => row.disabled(true),
        }
    }
}

/// What pressing an entry asks for: a folder is gone into and a document is opened. A conflict copy and a
/// file that could not be read open nothing.
fn does(entry: &Entry) -> Option<Browsing> {
    let folder = entry.kind == EntryKind::Folder;
    match (&entry.space, &entry.id) {
        _ if entry.tags.iter().any(|tag| matches!(tag, Tag::ConflictCopy { .. })) => None,
        (Some(space), _) if folder => {
            Some(Browsing::Go(Place::Folder { space: space.clone(), path: entry.path.clone() }))
        }
        (_, Some(id)) if !folder => Some(Browsing::Open(id.clone())),
        _ => None,
    }
}

/// What stands in place of the list when a search found nothing.
const NOTHING: &str = "Nothing here matches your search. Try fewer letters, or a filter such as author:sam, is:folder or before:2026-11-01.";

impl Browser {
    /// The names of the Markdown and Word files the place keeps beside a document, under its name.
    fn also(&self, entry: &Entry) -> Vec<&str> {
        let beside = |file: &&Entry| loose(file).flatten() == Some(entry.path.as_str()) && file.space == entry.space;
        let files = self.entries.iter().flatten().filter(|_| entry.id.is_some()).filter(beside);
        let mut names: Vec<&str> = files.map(|file| file.name.as_str()).collect();
        names.sort_by_key(|name| name.to_lowercase());
        names
    }

    /// A Markdown or Word file the place keeps, which is no document yet. `nested` is whether a document
    /// has its name: it then has a row only where that document is not listed.
    fn file(&self, entry: &Entry, nested: bool, today: Option<i64>, room: Room) -> Element<Message> {
        let word = entry.name.to_lowercase().ends_with(".docx");
        let kind = if word { "Word file" } else { "Markdown file" };
        let brings = !nested && entry.role >= Grade::Editor && self.written().is_some() && self.moved.is_none();
        let bring = brings.then(|| {
            let does = Some(Browsing::Bring(entry.path.clone()));
            act("Import", icon::FILE_INPUT, does, "As a new document", room == Room::Tight)
        });
        // The button says what the note would, and under its document a file needs neither.
        let noted = (!nested && !brings).then_some("Not imported");
        let when = day_called(day(entry.modified, self.zone), today);
        let told = [Some(kind.to_owned()), noted.map(str::to_owned), Some(format!("Modified {when}"))];
        let about: Vec<String> = told.into_iter().flatten().collect();
        let key = format!("{}/{}", entry.space.as_deref().unwrap_or_default(), entry.path);
        let muted = |said: &str| Element::text(said, quiet()).fg(tokens::FG_MUTED);
        let ends = [Element::row().width(WRITERS), Element::row().width(DAY)];
        let row = option(icon::FILE, &entry.name)
            .key(key.as_str())
            .description(about.join(", "))
            .children(bring)
            .child(Element::row().width(0.0).grow(1.0).clip().children(noted.map(|noted| muted(noted).shrink())))
            .children(ends.into_iter().filter(|_| room == Room::Roomy))
            .children((room > Room::Tight).then(|| Element::row().width(DAY).child(muted(&when))));
        // The row is there for its button.
        if brings { row } else { row.disabled(true) }
    }
}

/// What a row says of a Markdown or Word file that is no document yet: the path of the document it is
/// listed under, if any. `None` for every other row.
fn loose(entry: &Entry) -> Option<Option<&str>> {
    entry.tags.iter().find_map(|tag| match tag {
        Tag::Unimported { beside } => Some(beside.as_deref()),
        _ => None,
    })
}

/// What a conflict copy is a copy of: the path of its original, and the id the two share.
fn copy(entry: &Entry) -> Option<(&str, &str)> {
    let of = entry.tags.iter().find_map(|tag| match tag {
        Tag::ConflictCopy { of } => Some(of.as_str()),
        _ => None,
    });
    of.zip(entry.id.as_deref())
}

/// How wide the end of a row of the trash is.
fn end(room: Room) -> f32 {
    if room == Room::Roomy { BACK_ROOMY } else { BACK }
}

/// What a thing in the trash is known by while it is put back.
fn binned(gone: &Trashed) -> String {
    format!("{}/{}", gone.space, gone.file)
}

/// What stands in each column of the trash, over it.
fn gone_heads(room: Room) -> Element<Message> {
    let plain = |name: &str| Element::text(name, small()).fg(tokens::FG_MUTED);
    let more = [Element::row().width(DAY).child(plain("Thrown away")), Element::row().width(end(room))];
    Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .padding(Edges::xy(tokens::SPACE_SM, 0.0))
        .child(Element::row().grow(1.0).child(plain("Name")))
        .children(more.into_iter().filter(|_| room > Room::Tight))
}

/// A small button of the card, with what it is done to said after its name. A `brief` one shows its icon
/// alone, and is named under the pointer. One that does nothing says what is being done, and is not pressed.
fn act(name: &str, mark: Icon, does: Option<Browsing>, to: impl Into<String>, brief: bool) -> Element<Message> {
    let button = if brief { Button::icon_only(mark, name) } else { Button::new(name).icon(mark) };
    let button = Element::from(button.small().disabled(does.is_none())).description(to);
    let button = if brief { button.tooltip(name, Side::Top) } else { button };
    match does {
        Some(does) => button.on_press(send(does)),
        None => button,
    }
}

/// A row of the card's side: an icon and a name, lit under the pointer, barred while it is the place looked
/// at, and ringed while it has the keyboard.
fn beside(mark: Icon, name: &str, chosen: bool, meets: Meets) -> Element<Message> {
    let weight = if chosen { 600 } else { 500 };
    // The row under the pointer is fainter than the chosen one, so the two side by side are told apart.
    let (over, down) = match chosen {
        true => (tokens::NEUTRAL_SOFT, tokens::NEUTRAL_SOFT),
        false => (fade(tokens::NEUTRAL_SOFT, 0.5), fade(tokens::NEUTRAL_SOFT, 0.9)),
    };
    let (radius, square) = match meets {
        Meets::Nothing => (0.0, Sides::NONE),
        Meets::Top => (INNER, Sides { right: true, bottom: true, ..Sides::NONE }),
        Meets::Bottom => (INNER, Sides { right: true, top: true, ..Sides::NONE }),
    };
    let bar = Element::row()
        .width(3.0)
        .height(16.0)
        .radius(2.0)
        .square(Sides::LEFT)
        .bg(fade(accent().base, if chosen { 1.0 } else { 0.0 }))
        .decorative();
    Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .height(ROW)
        .padding(Edges { right: tokens::SPACE_MD, ..Edges::all(0.0) })
        .radius(radius)
        .square(square)
        .bg(if chosen { tokens::NEUTRAL_SOFT } else { fade(tokens::NEUTRAL_SOFT, 0.0) })
        .hover(Look::bg(over))
        .focused(Look::bg(over))
        .active(Look::bg(down))
        // Inside the row, where the list that scrolls does not cut it off.
        .ring(Ring::Outline(-2.0))
        .role(Role::ListBoxOption)
        .label(name)
        .focusable()
        // The bar's box is as wide as the list's old margin, which keeps the icons where they were.
        .child(Element::row().width(tokens::SPACE_XS).child(bar))
        .child(Element::icon(mark, 16.0).fg(if chosen { tokens::FG } else { tokens::FG_MUTED }))
        .child(Element::text(name, TextStyle::control().weight(weight)).shrink())
}

/// Where a row of the card's side stands against the rounded frame, whose corners it then takes.
#[derive(Clone, Copy)]
enum Meets {
    Nothing,
    Top,
    Bottom,
}

/// A row of the list beside the places: an icon and a name, lit under the pointer and ringed while it has
/// the keyboard.
fn option(mark: Icon, name: &str) -> Element<Message> {
    Element::row()
        .align(Align::Center)
        .gap(tokens::SPACE_SM)
        .height(ROW)
        .padding(Edges::xy(tokens::SPACE_SM, 0.0))
        .radius(tokens::RADIUS_CONTROL)
        .bg(fade(tokens::NEUTRAL_SOFT, 0.0))
        .hover(Look::bg(tokens::NEUTRAL_SOFT))
        .focused(Look::bg(tokens::NEUTRAL_SOFT))
        // Inside the row, where the list that scrolls does not cut it off.
        .ring(Ring::Outline(-3.0))
        .role(Role::ListBoxOption)
        .label(name)
        .focusable()
        .child(Element::icon(mark, 16.0).fg(tokens::FG_MUTED))
        .child(Element::text(name, TextStyle::control().weight(500)).shrink())
}

/// What a file table marks an entry with, in a few words: who writes in it now, who else reaches it, and
/// what is wrong with it. `copies` is whether a conflict copy is said to be one.
fn notes(tags: &[Tag], copies: bool) -> Option<String> {
    let counted = |count: u32, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        _ => Some(format!("{count} {many}")),
    };
    let said: Vec<String> = tags
        .iter()
        .filter_map(|tag| match tag {
            Tag::Editing { people } if !people.is_empty() => Some(format!("{} editing", people.join(", "))),
            Tag::ConflictCopy { .. } if copies => Some("Conflict copy".to_owned()),
            Tag::Damaged => Some("Could not be read".to_owned()),
            Tag::ImportNotes { count } => counted(*count, "import note", "import notes"),
            Tag::Shared { with } => counted(*with, "other", "others").map(|others| format!("Shared with {others}")),
            Tag::Links { count } => counted(*count, "link", "links"),
            _ => None,
        })
        .collect();
    (!said.is_empty()).then(|| said.join(", "))
}

/// Who wrote a document: the faces of the first of them, each named under the pointer, and how many more
/// there are.
fn writers(names: &[String]) -> Element<Message> {
    // The count takes the last face's place.
    let shown = if names.len() > FACES { FACES - 1 } else { names.len() };
    let faces = names[..shown].iter().map(|name| face(name).tooltip(name.as_str(), Side::Top));
    let rest = names[shown..].join(", ");
    let more = (names.len() > shown).then(|| lettered(&format!("+{}", names.len() - shown)).tooltip(rest, Side::Top));
    Element::row().width(WRITERS).gap(tokens::SPACE_2XS).children(faces).children(more)
}

/// A folder of a space, by its path there.
fn within(space: &Space, path: &str) -> Place {
    Place::Folder { space: space.id.clone(), path: path.to_owned() }
}

fn quiet() -> TextStyle {
    TextStyle::control().size(tokens::TEXT_SM)
}

fn small() -> TextStyle {
    TextStyle::control().size(tokens::TEXT_XS)
}

fn send(message: Browsing) -> Message {
    Message::Browse(message)
}
