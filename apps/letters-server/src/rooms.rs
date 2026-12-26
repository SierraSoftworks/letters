//! The documents that are open now. Each has a room of `letters-sync`, which is lent the sockets, the
//! folders and the clock here.
//!
//! A room is opened when the first device joins its document, and dropped once nobody is in it and its
//! file holds everything. A call into a room reads or writes a folder, so each runs where blocking is
//! allowed, behind the room's own lock. What a room journals is in a folder of its own under
//! `<state>/rooms/`, and a journal that a run of the server left behind is taken to its file as the next
//! run starts: what a device was told the server holds is not lost with the server.
//!
//! A panic in a room's work is a fault of that room alone. The room is closed, its devices come back to
//! the room that is opened next, and every other document goes on. That holds where a panic unwinds,
//! which is what the `server` profile builds.
//!
//! A room is of a file and not of a document, since a copy made by hand carries the id of its original.

use std::collections::HashMap;
use std::io::{BufReader, Read, Seek};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use letters_api::{Action, Code, Role};
use letters_format::{ASSETS, Archive, Error, Files, Key, Lock, Reading, Save, Saved, Unsaved, is_journal};
use letters_sync::{Access, ClientMessage, LOOK_EVERY, Outbound, Refusal as Ended, Room, SessionId, SetAside};
use tokio::sync::{Notify, mpsc};
use tokio::time::Instant;

use crate::access::Reach;
use crate::api::{Found, blocking};
use crate::error::{Answer, Refusal};
use crate::ids;
use crate::logs::warn;
use crate::session::Signed;
use crate::spaces::{Folder, Place, Root};
use crate::store::Store;
use crate::{App, Shared};

/// How many frames may wait for one socket. A device that falls this far behind is let go, and joins
/// again for what it lacks.
const BACKLOG: usize = 1024;
/// How long a room with nobody in it is kept once a picture was handed to it, for the device that is
/// about to send the edit that names the picture. In milliseconds, as every time here.
const LINGER: u64 = 60_000;
/// The least time between two turns of a room's keeper, so that a room that stays due cannot spin.
const REST: u64 = 50;
/// How often a save is tried before the document goes to a conflict copy.
const ATTEMPTS: u32 = 3;
/// How many messages that cannot be read a session may send before it is let go. A sound device hangs up
/// at the first, and each costs the room a reading of its history.
const UNREADABLE: u32 = 3;

/// What a socket is told to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Out {
    /// Send this as one binary message.
    Frame(Vec<u8>),
    /// Close the socket: the room has said why in the frame before.
    Close,
}

/// What a session may do in a room, by its role in the space. An owner edits: who may share is the
/// server's business and not the room's.
fn may(role: Role) -> letters_sync::Role {
    match role {
        Role::Reader => letters_sync::Role::Reader,
        Role::Commenter => letters_sync::Role::Commenter,
        Role::Editor | Role::Owner => letters_sync::Role::Editor,
    }
}

/// A lock that is taken even after a panic under it: what it guards is only ever replaced whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Names a file among the rooms: its root and its place.
fn key(root: &Root, place: &Place) -> String {
    format!("{}\0{}", root.key, place.as_str())
}

/// Where a document is saved, as its journal records it: the root's folder and the place in it.
fn home(root: &Root, place: &Place) -> String {
    format!("{}/{}", root.key, place.as_str())
}

/// A failure of the room's own, as a refusal. The journal and the folders are the server's to keep
/// working, so none of it is the device's fault.
fn failed(error: Error) -> Refusal {
    warn(&format!("a room failed: {error}"));
    Refusal::new(Code::Unavailable, "The server cannot keep what is written just now.")
}

pub struct Rooms {
    /// Where the journals are: `<state>/rooms`.
    folder: PathBuf,
    /// The server's records, for what a room's save tells the index.
    store: Store,
    /// By [`key`]. This lock is never taken by whoever holds a room's.
    open: Mutex<HashMap<String, Arc<Open>>>,
    /// The journals no room has: the id of the document each is of, and its folder's name. The room
    /// that is opened next for the document takes one over, wherever the document's file is by then.
    left: Mutex<Vec<(String, String)>>,
    /// The server is stopping, and no room is opened any more. Set and read under the lock on `open`.
    closed: AtomicBool,
    /// The time when the clock was first read, and that moment on the runtime's clock.
    started: OnceLock<(u64, Instant)>,
    /// How many bytes of pictures one room holds for edits still to come: a whole document's worth, since
    /// a document that named more could not be kept.
    waiting: usize,
}

struct Open {
    state: Mutex<State>,
    /// When the room is next due, for its keeper. `u64::MAX` when nothing is.
    due: AtomicU64,
    /// Tells the keeper that `due` may have changed.
    wake: Notify,
    /// Who has the document open, for whoever lists it: read without waiting for a save to end.
    people: Mutex<Vec<String>>,
}

enum State {
    /// Whoever holds the lock is opening the room.
    Opening,
    Open(Box<Hosted>),
    /// The room was dropped. Whoever finds it asks for the file's room again.
    Gone,
}

/// A room and what it is lent.
struct Hosted {
    room: Room,
    root: Root,
    place: Place,
    /// The room's journal folder, and its name under [`Rooms::folder`].
    state: Folder,
    journal: String,
    seats: HashMap<SessionId, Seated>,
    /// The room is kept until then, though nobody may be in it.
    linger: u64,
    /// No save is tried before then, after the folder could not be reached.
    hold: u64,
    /// The last save went to a conflict copy, and the journal holds what the file lacks. Nothing more is
    /// saved, so that a file that keeps refusing is not given a copy with every save.
    parked: bool,
    /// The file was not there at the last look.
    missing: bool,
    /// A save wrote the file, and the index has not been told.
    wrote: bool,
    /// The file is gone from its place. The room is dropped at its keeper's next turn.
    lost: bool,
    /// The pictures handed over that no edit had named when last looked, and how large each is.
    waiting: HashMap<String, usize>,
}

struct Seated {
    to: mpsc::Sender<Out>,
    /// The sign-in the socket was opened with, to end the one with the other.
    signed: String,
    /// The name the person signs in with, for the log.
    person: String,
    /// Whether a share had a say in what the session may do. Such a session joins again when the
    /// document's shares change.
    lent: bool,
    /// How the document's access log knows the session, when a share or a link led it here.
    reach: Option<Reach>,
}

/// One device's place in a room. Dropping it leaves the room.
pub struct Seat {
    app: Shared,
    open: Arc<Open>,
    session: SessionId,
    left: bool,
    /// When the seat is to be given up whatever the sign-in says: a link's visit is over then.
    pub until: Option<u64>,
}

impl Rooms {
    pub fn new(state: &Path, store: Store) -> Self {
        Self {
            folder: state.join("rooms"),
            store,
            open: Mutex::new(HashMap::new()),
            left: Mutex::new(Vec::new()),
            closed: AtomicBool::new(false),
            started: OnceLock::new(),
            waiting: letters_api::Limits::default().document as usize,
        }
    }

    /// The same rooms holding fewer bytes of pictures that wait for their edit, for tests of too many.
    pub fn holding(mut self, most: usize) -> Self {
        self.waiting = most;
        self
    }

    /// The time in milliseconds since 1970, as the rooms are told it. It never runs backwards.
    pub fn now(&self) -> u64 {
        let since = |time: SystemTime| time.duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64);
        let (started, at) = self.started.get_or_init(|| (since(SystemTime::now()), Instant::now()));
        started + at.elapsed().as_millis() as u64
    }

    /// Takes a room out of the list, if the list still holds this one for the file.
    fn forget(&self, key: &str, open: &Arc<Open>) {
        let mut rooms = lock(&self.open);
        if rooms.get(key).is_some_and(|listed| Arc::ptr_eq(listed, open)) {
            rooms.remove(key);
        }
    }

    /// Does `work` in the room of the file at `place`, which is opened if it is not open. `key` is the one
    /// whoever asks handed over for the document: a protected file's room opens with it, and a room that
    /// is open under a key lets in nobody who has not handed over the same.
    fn within<T>(
        &self,
        app: &Shared,
        (root, place): (&Root, &Place),
        held: Option<&Key>,
        work: impl FnOnce(&mut Hosted, u64) -> Answer<T>,
    ) -> Answer<(Arc<Open>, T)> {
        let key = key(root, place);
        loop {
            let open = {
                let mut rooms = lock(&self.open);
                if self.closed.load(Ordering::Acquire) {
                    return Err(Refusal::new(Code::Unavailable, "The server is stopping."));
                }
                rooms.entry(key.clone()).or_insert_with(|| Arc::new(Open::new())).clone()
            };
            let mut state = lock(&open.state);
            if matches!(*state, State::Opening) {
                match Hosted::open(self, root, place, None, held, self.now()) {
                    Ok(hosted) => {
                        *state = State::Open(Box::new(hosted));
                        tokio::spawn(keep(app.clone(), open.clone()));
                    }
                    Err(refusal) => {
                        *state = State::Gone;
                        drop(state);
                        self.forget(&key, &open);
                        return Err(refusal);
                    }
                }
            }
            if !matches!(*state, State::Open(_)) {
                // Dropped as this came for it.
                drop(state);
                self.forget(&key, &open);
                continue;
            }
            let work = |hosted: &mut Hosted, now: u64| {
                let locked = hosted.room.copy().lock.as_ref().is_some_and(|lock| held != Some(lock.key()));
                if locked { Err(Refusal::locked()) } else { work(hosted, now) }
            };
            let done = open.act(self, &mut state, work);
            drop(state);
            let failed = || Refusal::new(Code::Internal, "The server failed while answering.");
            return done.ok_or_else(failed)?.map(|done| (open, done));
        }
    }

    /// Does `work` in the room of a file, if one is open.
    fn if_open<T>(&self, key: &str, work: impl FnOnce(&mut Hosted, u64) -> T) -> Option<T> {
        let open = lock(&self.open).get(key).cloned()?;
        let mut state = lock(&open.state);
        open.act(self, &mut state, work)
    }

    /// Does `work` in every open room.
    fn each(&self, mut work: impl FnMut(&mut Hosted, u64)) {
        let rooms: Vec<Arc<Open>> = lock(&self.open).values().cloned().collect();
        for open in rooms {
            open.act(self, &mut lock(&open.state), &mut work);
        }
    }

    /// The names of who has the file open now, each once.
    pub fn people(&self, root: &Root, place: &Place) -> Vec<String> {
        let open = lock(&self.open).get(&key(root, place)).cloned();
        open.map(|open| lock(&open.people).clone()).unwrap_or_default()
    }

    /// Brings the file up to its room, before it is read whole: to be sent, or shown to read.
    pub fn save(&self, root: &Root, place: &Place) {
        self.if_open(&key(root, place), |hosted, now| hosted.save(now, true));
    }

    /// A picture the room of a file holds, which its file may not hold yet. `name` is the entry's.
    pub fn asset(&self, root: &Root, place: &Place, name: &str) -> Option<Vec<u8>> {
        let held = |hosted: &mut Hosted, _| hosted.room.asset(name).map(<[u8]>::to_vec);
        self.if_open(&key(root, place), held).flatten()
    }

    /// The pictures the room of a file holds beyond its file's, as their entries are named.
    pub fn assets(&self, root: &Root, place: &Place) -> Vec<String> {
        let held = |hosted: &mut Hosted, _| {
            let entries = hosted.room.copy().entries.keys();
            entries.filter(|name| name.starts_with(ASSETS)).cloned().collect()
        };
        self.if_open(&key(root, place), held).unwrap_or_default()
    }

    /// Hands the room of a file a picture, for the edit that is about to name it. `name` is the entry's,
    /// and says the hash of the bytes.
    ///
    /// A picture no edit ever names stays with the room, so a room holds only so many bytes of them: a
    /// device could otherwise fill the server's memory with pictures of no document.
    pub fn add_asset(
        &self,
        app: &Shared,
        (root, place): (&Root, &Place),
        key: Option<&Key>,
        name: &str,
        bytes: Vec<u8>,
    ) -> Answer<()> {
        let most = self.waiting;
        let handed = |hosted: &mut Hosted, now: u64| {
            // What an edit has named since is the document's own, and waits no more.
            let Hosted { room, waiting, .. } = &mut *hosted;
            waiting.retain(|held, _| !room.copy().entries.contains_key(held));
            let others: usize = waiting.iter().filter(|(held, _)| held.as_str() != name).map(|(_, size)| size).sum();
            if others + bytes.len() > most {
                return Err(Refusal::new(
                    Code::TooLarge,
                    "The server is holding as many pictures for this document as it can before the document \
                     shows them. Send the edits that add them first.",
                ));
            }
            let size = bytes.len();
            let taken = hosted.room.add_asset(name, bytes, &mut hosted.state, now);
            taken.map_err(|error| match error {
                Error::HashMismatch(_) => {
                    Refusal::invalid("A picture goes by the hash of its bytes, and this is not it.")
                }
                error => failed(error),
            })?;
            hosted.waiting.insert(name.to_owned(), size);
            hosted.linger = now + LINGER;
            Ok(())
        };
        self.within(app, (root, place), key, handed).map(|_| ())
    }

    /// Gives the document at `place` the lock it is kept under from now on, or takes its lock off, and
    /// writes its file so at once. `held` is the key of the lock it has, from the sign-in `signed` that
    /// asks. Every session of another sign-in is ended, and joins again with the new key or not at all.
    pub fn relock(
        &self,
        app: &Shared,
        (root, place): (&Root, &Place),
        held: Option<&Key>,
        lock: Option<Lock>,
        signed: &str,
    ) -> Answer<()> {
        let relocked = |hosted: &mut Hosted, now: u64| {
            let unsaved = || Refusal::new(Code::Unavailable, "The document cannot be saved just now. Try again.");
            if hosted.lost || hosted.parked {
                return Err(unsaved());
            }
            let was = hosted.room.copy().lock.clone();
            hosted.room.relock(lock.clone(), &mut hosted.state).map_err(failed)?;
            hosted.save_through(now);
            // The file says in the clear how it is opened, and the room is believed only once it says so.
            let (folder, name) = place.split();
            let said = root.folder(&folder).and_then(|folder| folder.open(name)).ok();
            let said = said.and_then(|file| letters_format::peek(BufReader::new(file)).ok());
            let wanted = lock.as_ref().map(Lock::protection);
            if said.is_none_or(|said| said.protection.as_ref() != wanted) {
                let _ = hosted.room.relock(was, &mut hosted.state);
                return Err(unsaved());
            }
            let others = hosted.seats.iter().filter(|(_, seated)| seated.signed != signed);
            let others: Vec<SessionId> = others.map(|(session, _)| *session).collect();
            others.into_iter().for_each(|session| hosted.room.dismiss(session, Ended::AccessChanged));
            Ok(())
        };
        self.within(app, (root, place), held, relocked).map(|_| ())
    }

    /// Does `work`, which moves or renames the file or folder at `from` to `to`, or throws it away when
    /// there is no `to`. A room that is open for the file, or for a file in the folder, saves first and
    /// follows its file, or ends with it.
    ///
    /// No room is opened while a file moves, so that none writes to where the file was.
    pub fn moving<T>(
        &self,
        from: (&Root, &Place),
        to: Option<(&Root, &Place)>,
        work: impl FnOnce() -> Answer<T>,
    ) -> Answer<T> {
        let mut rooms = lock(&self.open);
        let at = key(from.0, from.1);
        let inside =
            |key: &str| key.strip_prefix(at.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
        let open: Vec<(String, Arc<Open>)> =
            rooms.iter().filter(|(key, _)| inside(key)).map(|(key, open)| (key.clone(), open.clone())).collect();
        let mut held = Vec::new();
        for (was, open) in &open {
            let mut state = lock(&open.state);
            // What cannot be saved now stays in the journal, and goes to the file where it is next.
            if open.act(self, &mut state, |hosted, now| hosted.save_through(now)).is_some() {
                held.push((was, open, state));
            }
        }
        let done = work()?;
        for (was, open, mut state) in held {
            rooms.remove(was);
            // Where the file is now: `to` itself, or as far below it as the file was below `from`.
            let rest = &was[at.len()..];
            let now = to.and_then(|(root, place)| {
                Some((root.again().ok()?, Place::parse(&format!("{}{rest}", place.as_str())).ok()?))
            });
            match now {
                Some((root, place)) => {
                    let to = key(&root, &place);
                    let moved = open.act(self, &mut state, |hosted, _| {
                        if let Err(error) = hosted.room.moved(&home(&root, &place), &mut hosted.state) {
                            warn(&format!("a room's journal could not be told of a move: {error}"));
                        }
                        (hosted.root, hosted.place) = (root, place);
                        (hosted.parked, hosted.missing, hosted.hold) = (false, false, 0);
                    });
                    if moved.is_some() {
                        rooms.insert(to, open.clone());
                    }
                }
                None => {
                    open.act(self, &mut state, |hosted, _| hosted.end(Ended::Gone));
                    open.close(self, &mut state);
                }
            }
        }
        Ok(done)
    }

    /// Ends every socket that was opened with the sign-in `signed`.
    pub fn signed_out(&self, signed: &str) {
        self.each(|hosted, _| {
            let theirs = |(session, seated): (&SessionId, &Seated)| (seated.signed == signed).then_some(*session);
            let theirs: Vec<SessionId> = hosted.seats.iter().filter_map(theirs).collect();
            theirs.into_iter().for_each(|session| hosted.room.dismiss(session, Ended::SignedOut));
        });
    }

    /// Ends every session in the room of a file that a share had a say in, as the file's shares change.
    /// Each joins again at once, and is seated as its share lets it now, or not at all.
    pub fn reseat(&self, root: &Root, place: &Place) {
        self.if_open(&key(root, place), |hosted, _| {
            let lent = |(session, seated): (&SessionId, &Seated)| seated.lent.then_some(*session);
            let lent: Vec<SessionId> = hosted.seats.iter().filter_map(lent).collect();
            lent.into_iter().for_each(|session| hosted.room.dismiss(session, Ended::AccessChanged));
        });
    }

    /// Does `work`, which writes to the file at `place` as any other writer of its folder would. A room
    /// that is open for the file saves first and reads the file again at once, so that its sessions are
    /// told what was written.
    fn around<T>(&self, root: &Root, place: &Place, work: impl FnOnce() -> Answer<T>) -> Answer<T> {
        let open = lock(&self.open).get(&key(root, place)).cloned();
        let Some(open) = open else { return work() };
        let mut state = lock(&open.state);
        let save = |hosted: &mut Hosted, now: u64| {
            hosted.save(now, true);
        };
        open.act(self, &mut state, save);
        let done = work();
        open.act(self, &mut state, save);
        done
    }

    /// Merges `theirs`, another copy of the document `id`, into it at `place`. A room that is open for the
    /// file takes the copy in itself and saves at once: whoever has the document open is told what the
    /// copy brought. With no room, or one that is not saving, `beside` merges the copy into the file as
    /// any other writer of its folder would.
    ///
    /// The copy was read before this, with no room held: a long history takes a while to read, and
    /// people write on meanwhile. A room that is another document's by now is left alone, and the answer
    /// is [`moved`](crate::library::moved).
    pub fn merge<'a, R: Read + Seek>(
        &self,
        root: &Root,
        place: &Place,
        id: &str,
        theirs: Reading<'a, R>,
        beside: impl FnOnce(Reading<'a, R>) -> Answer<()>,
    ) -> Answer<()> {
        let mut theirs = Some(theirs);
        let open = lock(&self.open).get(&key(root, place)).cloned();
        if let Some(open) = open {
            let mut state = lock(&open.state);
            let hosted = matches!(*state, State::Open(_));
            match open.act(self, &mut state, |hosted, now| hosted.merge(id, &mut theirs, now)) {
                Some(Some(merged)) => return merged,
                // The room failed at the copy and was closed, with its file as it was.
                None if hosted => return Err(Refusal::invalid(crate::library::HARMFUL)),
                _ => {}
            }
        }
        let theirs = theirs.expect("a room that took the copy answered for it");
        self.around(root, place, || beside(theirs))
    }

    /// Brings every file up to its room and ends every session, as the server stops. Each file is
    /// written once. Its journal is kept for the next start to read the file back with, which is when a
    /// journal lets go: by then another writer of the file, who would have dropped what the room wrote,
    /// has shown itself. No room is opened afterwards.
    ///
    /// The devices are given no reason: each takes its socket for lost, and comes back when the server
    /// does, with whatever it was not told the server holds.
    pub fn close(&self) {
        let rooms: Vec<Arc<Open>> = {
            let mut rooms = lock(&self.open);
            self.closed.store(true, Ordering::Release);
            rooms.drain().map(|(_, open)| open).collect()
        };
        for open in rooms {
            let mut state = lock(&open.state);
            open.act(self, &mut state, |hosted, now| {
                hosted.stop(now);
                // Each device hears what the save let the server say it holds, and then its socket closes.
                hosted.settle(&open, now);
                // A room whose folder was out of reach has closed nobody.
                for (session, seated) in hosted.seats.drain() {
                    let _ = seated.to.try_send(Out::Close);
                    hosted.room.leave(session);
                }
            });
            open.close(self, &mut state);
        }
    }

    /// One turn of a room's keeper: what is due is done. Says whether the room is gone.
    fn turn(&self, open: &Arc<Open>) -> bool {
        let mut state = lock(&open.state);
        let turned = open.act(self, &mut state, |hosted, now| {
            hosted.room.tick(now);
            if hosted.room.due(now) && now >= hosted.hold {
                hosted.save(now, false);
            }
            now
        });
        let stays = |hosted: &Hosted, now| !hosted.lost && (!hosted.room.is_idle() || now < hosted.linger);
        if let (Some(now), State::Open(hosted)) = (turned, &*state)
            && stays(hosted, now)
        {
            return false;
        }
        open.close(self, &mut state);
        drop(state);
        // By what it is and not by its file: a room that failed is listed, and no longer says where.
        lock(&self.open).retain(|_, listed| !Arc::ptr_eq(listed, open));
        true
    }

    /// Takes the journals that an earlier run left to their files: each to where it says its document
    /// is saved, or to wherever the document is now. One whose document is not found waits for whoever
    /// opens the document next.
    pub fn recover(&self, app: &Shared) {
        let Ok(folders) = std::fs::read_dir(&self.folder) else { return };
        let roots = app.roots();
        let all: Vec<&Root> = roots.iter().collect();
        for folder in folders.flatten() {
            let Ok(name) = folder.file_name().into_string() else { continue };
            // A journal that was set aside lies here as a file, and is read by nobody.
            if !folder.path().is_dir() {
                continue;
            }
            // One journal's fault keeps no other from its file, nor the server from starting.
            let taken = catch_unwind(AssertUnwindSafe(|| self.take(app, &all, &folder.path(), &name)));
            if taken.is_err() {
                warn(&format!("the journal {name} failed as it was read, and is kept for the next start"));
            }
        }
    }

    /// Takes the journal folder `name`, which is at `path`, to its document's file.
    fn take(&self, app: &Shared, all: &[&Root], path: &Path, name: &str) {
        let Some(mut state) = self.journals(name) else { return };
        let left = left_in(path, &mut state);
        // Let go of here, before it is removed or a room takes it: Windows removes no folder held open.
        drop(state);
        let Some(left) = left else {
            // Nothing is owed to any file.
            self.keep_aside(name);
            let _ = std::fs::remove_dir_all(path);
            return;
        };
        let home = left.home.as_deref().unwrap_or_default();
        let said = all.iter().filter_map(|root| Some((*root, placed(root, home)?)));
        let said = said.max_by_key(|(root, _)| root.key.len());
        let found = said.filter(|(root, place)| holds(root, place, &left.id)).or_else(|| {
            let (at, place) = app.library.find(&app.store, all, &left.id, app.now()).ok()??;
            Some((all[at], place))
        });
        let taken = found.is_some_and(|(root, place)| self.resume(app, root, &place, name));
        if !taken {
            warn(&format!("the journal {name} waits for its document, which was not found"));
            lock(&self.left).push((left.id, name.to_owned()));
        }
    }

    /// Opens the room of a file over the journal folder `journal`, for the journal to reach the file.
    fn resume(&self, app: &Shared, root: &Root, place: &Place, journal: &str) -> bool {
        let (key, now) = (key(root, place), self.now());
        if lock(&self.open).contains_key(&key) {
            return false;
        }
        // No key is at hand as the server starts: a protected document's journal waits for the first
        // sign-in that hands its key over, whose room takes the journal with it.
        let mut hosted = match Hosted::open(self, root, place, Some(journal.to_owned()), None, now) {
            Ok(hosted) => hosted,
            Err(refusal) => {
                warn(&format!("the journal {journal} could not be taken to its file: {}", refusal.0.message));
                return false;
            }
        };
        let open = Arc::new(Open::new());
        hosted.settle(&open, now);
        *lock(&open.state) = State::Open(Box::new(hosted));
        lock(&self.open).insert(key, open.clone());
        tokio::spawn(keep(app.clone(), open));
        true
    }

    /// The journal folder `name`, made if it is not there.
    fn journals(&self, name: &str) -> Option<Folder> {
        let path = self.folder.join(name);
        Root::open(&path.to_string_lossy(), true).and_then(|root| root.folder(&Place::default())).ok()
    }

    /// Moves the journals that were set aside in the journal folder `journal` out of it, to where no
    /// room's end removes them and nothing reads them: `<state>/rooms` itself, each under its own name or
    /// the next that is free. Says where each went, by the name it had.
    fn keep_aside(&self, journal: &str) -> Vec<(String, PathBuf)> {
        let from = self.folder.join(journal);
        let names = std::fs::read_dir(&from).into_iter().flatten().flatten();
        let names = names.filter_map(|entry| entry.file_name().into_string().ok());
        let mut kept = Vec::new();
        for name in names.filter(|name| set_aside(name)) {
            let stem = name.strip_suffix(JOURNAL).unwrap_or(&name);
            let named = |nth: u32| match nth {
                1 => self.folder.join(&name),
                nth => self.folder.join(format!("{stem}.{nth}{JOURNAL}")),
            };
            let free = (1..=999).map(named).find(|to| !to.exists());
            let moved = free.ok_or_else(|| std::io::Error::other("no name is free")).and_then(|to| {
                std::fs::rename(from.join(&name), &to)?;
                Ok(to)
            });
            match moved {
                Ok(to) => kept.push((name, to)),
                Err(error) => warn(&format!("a journal that was set aside stays in rooms/{journal}: {error}")),
            }
        }
        kept
    }

    /// A journal that was left for the document `id`, for the room that is opened for it now.
    fn adopt(&self, id: &str) -> Option<String> {
        let mut left = lock(&self.left);
        let at = left.iter().position(|(document, _)| document == id)?;
        Some(left.swap_remove(at).1)
    }
}

/// How a journal's file name ends, one that was set aside too.
const JOURNAL: &str = ".journal";

/// Whether a file in a room's folder is a journal that was set aside: one by its ending that is none by its
/// name, so that nothing reads it.
fn set_aside(name: &str) -> bool {
    name.ends_with(JOURNAL) && !name.starts_with('.') && !is_journal(name)
}

/// The place in `root` that a journal's `home` names, if it names one there.
fn placed(root: &Root, home: &str) -> Option<Place> {
    Place::parse(home.strip_prefix(root.key.as_str())?.strip_prefix('/')?).ok()
}

/// What the journal in a room's folder still holds for its file, if anything.
fn left_in(path: &Path, state: &mut Folder) -> Option<Unsaved> {
    let names = std::fs::read_dir(path).ok()?.flatten().filter_map(|entry| entry.file_name().into_string().ok());
    let journals: Vec<String> = names.filter(|name| is_journal(name)).collect();
    journals.iter().find_map(|name| Unsaved::read(state, name).ok().flatten())
}

/// Whether the file at `place` holds the document `id`.
fn holds(root: &Root, place: &Place, id: &str) -> bool {
    let (folder, name) = place.split();
    let file = root.folder(&folder).and_then(|folder| folder.open(name));
    // Read in the clear, which a protected file says it in too.
    file.ok().and_then(|file| letters_format::peek(BufReader::new(file)).ok()).is_some_and(|file| file.id == id)
}

impl Open {
    fn new() -> Self {
        Self {
            state: Mutex::new(State::Opening),
            due: AtomicU64::new(u64::MAX),
            wake: Notify::new(),
            people: Mutex::new(Vec::new()),
        }
    }

    /// Tells the keeper that its room is gone, and that nobody has it open.
    fn gone(&self) {
        lock(&self.people).clear();
        self.due.store(0, Ordering::Release);
        self.wake.notify_one();
    }

    /// Does `work` in the room, and then what the room asks. `None` when no room is open, and when the
    /// work panicked: the fault is this room's alone, and the room is closed for it.
    fn act<T>(&self, rooms: &Rooms, state: &mut State, work: impl FnOnce(&mut Hosted, u64) -> T) -> Option<T> {
        let State::Open(hosted) = &mut *state else { return None };
        let now = rooms.now();
        let done = catch_unwind(AssertUnwindSafe(|| {
            let done = work(hosted, now);
            hosted.settle(self, now);
            // The index learns what a save wrote from the room, and so does not read the file for it: with
            // a long history, checking and loading it again would cost more than the save did.
            if std::mem::take(&mut hosted.wrote) {
                crate::library::wrote(&rooms.store, &hosted.root, &hosted.place, hosted.room.copy());
            }
            done
        }));
        if done.is_err()
            && let State::Open(hosted) = std::mem::replace(state, State::Gone)
        {
            hosted.fail(rooms);
            self.gone();
        }
        done.ok()
    }

    /// Drops the room, and lets go of its journal.
    fn close(&self, rooms: &Rooms, state: &mut State) {
        let emptied = self.act(rooms, state, |hosted, _| hosted.discard(rooms)).flatten();
        // The room goes before its folder does: Windows removes no folder that is held open.
        *state = State::Gone;
        if let Some(folder) = emptied {
            drop(std::fs::remove_dir_all(folder));
        }
        self.gone();
    }
}

impl Hosted {
    /// Opens a room over the file at `place`, with the journal folder `journal`, or one that was left
    /// for the document, or a new one.
    fn open(
        rooms: &Rooms,
        root: &Root,
        place: &Place,
        journal: Option<String>,
        key: Option<&Key>,
        now: u64,
    ) -> Answer<Self> {
        let (folder, name) = place.split();
        let mut folder = root.folder(&folder)?;
        // How the file looks before it is read: the room reads it again only once a writer has changed it.
        let stamp = Files::stamp(&mut folder, name).ok().flatten();
        let mut archive = Archive::open_with(BufReader::new(folder.open(name)?), key)?;
        // A replica of this room's own: what it settles between two devices is written under it. Any
        // writer of the folder may have left the file, so its history is checked before it is loaded,
        // unless the index knows these very bytes to be sound.
        let copy = crate::library::opened(&rooms.store, root, place, &mut archive)?;
        let journal = journal.or_else(|| rooms.adopt(&copy.id)).unwrap_or_else(ids::block_id);
        let unavailable = || Refusal::new(Code::Unavailable, "The server cannot keep what is written just now.");
        let mut state = rooms.journals(&journal).ok_or_else(unavailable)?;
        let mut room = Room::open(copy, &home(root, place), &mut state, now).map_err(failed)?;
        if let Some(stamp) = stamp {
            room.read_as(stamp);
        }
        let aside = room.set_aside().cloned();
        let mut hosted = Self {
            room,
            root: root.again()?,
            place: place.clone(),
            state,
            journal,
            seats: HashMap::new(),
            linger: 0,
            hold: 0,
            parked: false,
            missing: false,
            wrote: false,
            lost: false,
            waiting: HashMap::new(),
        };
        if let Some(aside) = aside {
            hosted.set_aside(rooms, &aside, now);
        }
        Ok(hosted)
    }

    /// The journal held an edit that does not stand, and the room opened with what came back. That goes to
    /// the file at once, the journal as it was found goes to where nothing reads it again, and the log
    /// says so, for whoever can look into it. No session is told.
    fn set_aside(&mut self, rooms: &Rooms, aside: &SetAside, now: u64) {
        self.save_through(now);
        let kept = rooms.keep_aside(&self.journal);
        let at = kept.iter().find(|(name, _)| *name == aside.name).map(|(_, to)| to.display().to_string());
        let at = at.unwrap_or_else(|| format!("rooms/{}/{}", self.journal, aside.name));
        let (edits, of) = (aside.replayed.edits, aside.replayed.of);
        let why = aside.replayed.refused.as_ref().map(ToString::to_string).unwrap_or_default();
        warn(&format!(
            "the journal of the document {} held an edit that does not stand ({why}): {edits} of its {of} edits \
             were kept and {} left out, and the journal as it was found is kept as {at}",
            self.room.copy().id,
            of - edits,
        ));
    }

    /// Does what the room asks: frames go to their sockets, and the keeper is told when the room is due.
    fn settle(&mut self, open: &Open, now: u64) {
        while let Some(out) = self.room.poll() {
            let (session, out) = match out {
                Outbound::Send(session, frame) => (session, Out::Frame(frame)),
                Outbound::Close(session) => (session, Out::Close),
            };
            let closes = out == Out::Close;
            let sent = self.seats.get(&session).map(|seated| seated.to.try_send(out).is_ok());
            if closes {
                self.seats.remove(&session);
            } else if sent == Some(false) {
                // Its socket takes nothing more: gone, or too far behind to be caught up frame by frame.
                self.seats.remove(&session);
                self.room.leave(session);
            }
        }
        let mut people: Vec<String> = self.room.people().map(str::to_owned).collect();
        people.sort();
        people.dedup();
        let mut shown = lock(&open.people);
        if *shown != people {
            *shown = people;
        }
        drop(shown);
        let lingers = (now < self.linger).then_some(self.linger);
        let due = [self.room.wake_at().map(|at| at.max(self.hold)), lingers].into_iter().flatten().min();
        // A room with nothing left to wait for is looked at once more, to be dropped.
        let over = self.lost || (due.is_none() && self.room.is_idle());
        let due = if over { Some(now) } else { due };
        open.due.store(due.unwrap_or(u64::MAX), Ordering::Release);
        open.wake.notify_one();
    }

    /// Merges another copy of the document `id` into what the room holds, and saves at once. `None`, with
    /// the copy left to the caller, when the room is not saving to its file, where what the copy brought
    /// would be held in memory alone.
    fn merge<R: Read + Seek>(&mut self, id: &str, theirs: &mut Option<Reading<'_, R>>, now: u64) -> Option<Answer<()>> {
        if self.parked {
            return None;
        }
        self.folder(now)?;
        // The copy was read before the room was held, and its document may have left this place since.
        if self.room.copy().id != id {
            return Some(Err(crate::library::moved()));
        }
        if let Err(error) = self.room.merge_read(theirs.take()?, &mut self.state, now) {
            return Some(Err(crate::library::unmerged(error)));
        }
        // A save that fails is tried again by the room, which holds what the copy brought.
        self.save(now, true);
        Some(Ok(()))
    }

    /// Saves everything the room has, and reads a file that was written back at once. That is when the
    /// journal lets go, which otherwise waits for a quiet moment.
    fn save_through(&mut self, now: u64) {
        if self.save(now, true) {
            self.save(now, true);
        }
    }

    /// Saves what is due between the room and its file, or everything the room has when `whatever` says
    /// so. A save that fails is tried again by the room, and its edits stay in the journal. Says whether
    /// the file was written.
    fn save(&mut self, now: u64, whatever: bool) -> bool {
        if self.parked {
            return false;
        }
        let Some(mut folder) = self.folder(now) else { return false };
        let (place, (token, label)) = (self.place.clone(), marks(now));
        let save = Save { name: place.name(), token: &token, label: &label, attempts: ATTEMPTS };
        let saved = match whatever {
            true => self.room.flush(&mut folder, &mut self.state, &save, now).map(Some),
            false => self.room.exchange(&mut folder, &mut self.state, &save, now),
        };
        self.saved(saved)
    }

    /// Writes what the file lacks, as the server stops, and closes every session. What cannot be written
    /// stays in the journal, and so does what was: the next start reads the file back.
    fn stop(&mut self, now: u64) {
        let Some(mut folder) = self.folder(now) else { return };
        let (place, (token, label)) = (self.place.clone(), marks(now));
        let save = Save { name: place.name(), token: &token, label: &label, attempts: ATTEMPTS };
        let saved = self.room.stop(&mut folder, &mut self.state, &save, now);
        self.saved(saved);
    }

    /// The folder of the room's file, when the file is there to be saved.
    fn folder(&mut self, now: u64) -> Option<Folder> {
        if self.lost {
            return None;
        }
        let place = self.place.clone();
        let (folder, name) = place.split();
        match self.root.folder(&folder) {
            Ok(folder) if folder.has(name) => {
                (self.missing, self.hold) = (false, 0);
                Some(folder)
            }
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                warn(&format!("\"{name}\" cannot be saved while its folder cannot be reached: {error}"));
                self.hold = now + LOOK_EVERY;
                None
            }
            _ => {
                self.not_there(name, now);
                None
            }
        }
    }

    /// Takes in how a save ended. Says whether the file was written.
    fn saved(&mut self, saved: Result<Option<Saved>, Error>) -> bool {
        let name = self.place.name().to_owned();
        match saved {
            Ok(Some(Saved::ConflictCopy { name: copy, cause })) => {
                warn(&format!("\"{name}\" could not be saved ({cause}), and what its room held went to \"{copy}\""));
                self.parked = true;
                // A file that is another document now, or one this build cannot write, is not the room's.
                if matches!(cause, Error::OtherDocument(_) | Error::NewerFormat(_) | Error::Unmerged) {
                    self.end(Ended::Gone);
                }
                false
            }
            Ok(saved) => {
                let wrote = matches!(saved, Some(Saved::Written | Saved::Restored { .. }));
                self.wrote |= wrote;
                wrote
            }
            Err(error) => {
                warn(&format!("\"{name}\" could not be saved, and is tried again: {error}"));
                false
            }
        }
    }

    /// The file is not where the room saves it. A writer that replaces a file in two steps leaves a
    /// moment like that, so one look is forgiven. At the second the document was moved or removed behind
    /// the server's back: writing it again here would make two of it, so the room ends, and its journal
    /// waits for whoever opens the document where it is now.
    fn not_there(&mut self, name: &str, now: u64) {
        if !std::mem::replace(&mut self.missing, true) {
            self.hold = now + LOOK_EVERY;
            return;
        }
        warn(&format!("\"{name}\" is gone from its folder, and its room ends"));
        self.lost = true;
        self.end(Ended::Gone);
    }

    /// Ends every session, saying why.
    fn end(&mut self, why: Ended) {
        let sessions: Vec<SessionId> = self.seats.keys().copied().collect();
        sessions.into_iter().for_each(|session| self.room.dismiss(session, why));
    }

    /// Closes a room whose work panicked. Its document may not be fit for another call: one that panicked
    /// inside Loro panics at each. Every socket closes with no reason given, so each device comes back,
    /// to the room that is opened next. That room reads the file and this one's journal, which between
    /// them hold whatever a device was told the server keeps.
    fn fail(self: Box<Self>, rooms: &Rooms) {
        let Self { room, journal, place, .. } = *self;
        warn(&format!("the room of \"{}\" failed and was closed: whoever had it open joins it anew", place.name()));
        lock(&rooms.left).push((room.copy().id.clone(), journal));
        // Never dropped: a document that panicked inside Loro panics again as it is dropped.
        std::mem::forget(room);
    }

    /// Lets go of the room's journal folder: left for the room that is opened next for the document while
    /// it holds what the file does not, and otherwise named, for whoever drops the room to remove.
    fn discard(&mut self, rooms: &Rooms) -> Option<PathBuf> {
        let path = rooms.folder.join(&self.journal);
        match left_in(&path, &mut self.state) {
            Some(left) => {
                lock(&rooms.left).push((left.id, self.journal.clone()));
                None
            }
            None => {
                rooms.keep_aside(&self.journal);
                Some(path)
            }
        }
    }
}

/// A save's token, and the label of the version it may leave.
fn marks(now: u64) -> (String, String) {
    let day = ids::rfc3339(now / 1000);
    (ids::block_id(), format!("{} server", day.get(..10).unwrap_or(&day)))
}

/// Wakes a room when it is due, until it is dropped.
async fn keep(app: Shared, open: Arc<Open>) {
    let mut rested = 0;
    loop {
        let (due, now) = (open.due.load(Ordering::Acquire).max(rested), app.rooms.now());
        if due > now {
            let wait = Duration::from_millis((due - now).min(24 * 60 * 60 * 1000));
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = open.wake.notified() => {}
            }
            continue;
        }
        let (turning, room) = (app.clone(), open.clone());
        let gone = tokio::task::spawn_blocking(move || turning.rooms.turn(&room)).await.unwrap_or(true);
        if gone {
            break;
        }
        rested = app.rooms.now() + REST;
    }
}

impl App {
    /// Seats `who` in the room of the document `id`: their place, and what to send down their socket.
    pub async fn join(self: &Arc<Self>, who: &Signed, id: &str) -> Answer<(Seat, mpsc::Receiver<Out>)> {
        let (app, who, id) = (self.clone(), who.clone(), id.to_owned());
        blocking(move || {
            let found = app.locate(&who, &id)?;
            // A document that is only shown to read has no line: its history would go down it.
            if found.reading() {
                return Err(Refusal::forbidden("This link shows the document to read. It opens no editor."));
            }
            app.seat(&who, &found, &id)
        })
        .await
    }

    /// Seats `who` in the room of a document they were found to reach.
    fn seat(self: &Arc<Self>, who: &Signed, found: &Found, id: &str) -> Answer<(Seat, mpsc::Receiver<Out>)> {
        let access = Access { role: may(found.role), name: self.signs_as(who)? };
        let lent = found.space.as_ref().is_none_or(|space| space.role < found.role);
        let reach = self.reached(who, found, id);
        let (to, from) = mpsc::channel(BACKLOG);
        let (signed, person) = (who.session.clone(), who.person.username.clone());
        let key = self.key(who, id);
        let (open, session) = self.rooms.within(self, (&found.root, &found.place), key.as_ref(), |hosted, now| {
            if hosted.lost {
                return Err(Refusal::not_found());
            }
            let session = hosted.room.join(access, now);
            hosted.seats.insert(session, Seated { to, signed, person, lent, reach });
            Ok(session)
        })?;
        Ok((Seat { app: self.clone(), open, session, left: false, until: found.until }, from))
    }
}

impl Seat {
    /// Does `work` in the seat's room, where blocking is allowed. Nothing is done in a room that is gone.
    fn inside(&self, work: impl FnOnce(&mut Hosted, SessionId, u64) + Send + 'static) -> tokio::task::JoinHandle<()> {
        let (app, open, session) = (self.app.clone(), self.open.clone(), self.session);
        tokio::task::spawn_blocking(move || {
            open.act(&app.rooms, &mut lock(&open.state), |hosted, now| work(hosted, session, now));
        })
    }

    /// A binary message came from the device.
    pub async fn received(&self, frame: Vec<u8>) {
        let app = self.app.clone();
        let heard = self.inside(move |hosted, session, now| {
            match hosted.room.received(session, &frame, &mut hosted.state, now) {
                // What a share or a link let someone write is noted: a comment, or a session of edits.
                Ok(true) => {
                    if let Some(reach) = hosted.seats.get(&session).and_then(|seated| seated.reach.as_ref()) {
                        let notes = matches!(ClientMessage::decode(&frame), Ok(Some(ClientMessage::Notes { .. })));
                        app.noted(reach, if notes { Action::Comment } else { Action::Edit }, false);
                    }
                }
                Ok(false) => {}
                Err(error) => {
                    warn(&format!("a room could not journal an edit, which waits for the next save: {error}"));
                }
            }
            if hosted.room.unreadable(session) >= UNREADABLE {
                let person = hosted.seats.get(&session).map_or("someone", |seated| seated.person.as_str());
                let name = hosted.place.name();
                warn(&format!("{person} kept sending \"{name}\" what cannot be read, and their session was ended"));
                hosted.room.dismiss(session, Ended::Unreadable);
            }
        });
        let _ = heard.await;
    }

    /// Panics in the seat's room, as a fault in the room's work would. Only a test asks for it.
    #[doc(hidden)]
    pub async fn fault(&self) {
        let _ = self.inside(|_, _, _| panic!("a fault in a room's work, which a test asked for")).await;
    }

    /// The sign-in the socket was opened with has run out.
    pub async fn signed_out(&self) {
        let _ = self.inside(|hosted, session, _| hosted.room.dismiss(session, Ended::SignedOut)).await;
    }

    /// The device's socket closed.
    pub async fn leave(mut self) {
        if let Some(left) = self.go() {
            let _ = left.await;
        }
    }

    fn go(&mut self) -> Option<tokio::task::JoinHandle<()>> {
        if std::mem::replace(&mut self.left, true) || tokio::runtime::Handle::try_current().is_err() {
            return None;
        }
        Some(self.inside(|hosted, session, now| {
            hosted.seats.remove(&session);
            hosted.room.leave(session);
            if hosted.seats.is_empty() {
                // Nobody is left to wait for a pause: the file is brought up to the room at once.
                hosted.save(now, true);
            }
        }))
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        self.go();
    }
}
