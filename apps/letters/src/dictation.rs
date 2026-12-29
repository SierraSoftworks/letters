//! What dictation comes to for all windows of the app: one speech model, one download of it, and one
//! microphone, whichever window listens.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use letters_ui::{Dictation, Microphone, Speech};
use winit::window::WindowId;

use crate::microphone;
use crate::remote::Roots;
use crate::speech::{Dictating, Ready, Said, Shelf, Step, Unfetched};

/// What happened off the UI thread.
pub enum Told {
    /// The download that this flag gives up is this far.
    Step(Arc<AtomicBool>, Step),
    /// It is over.
    Fetched(Arc<AtomicBool>, Result<(), Unfetched>),
    Microphones(Vec<Microphone>),
}

/// How long a download runs before it is said how long the rest takes.
const GUESSES: Duration = Duration::from_secs(3);

struct Download {
    given_up: Arc<AtomicBool>,
    /// When its first bytes came, and how much was there before them.
    began: Option<(Instant, u64)>,
}

pub struct Desk {
    shelf: Shelf,
    ready: Ready,
    speech: Speech,
    microphones: Vec<Microphone>,
    download: Option<Download>,
    /// Held by the download that writes, so that one that was given up is done before the next begins.
    writes: Arc<Mutex<()>>,
    /// The window that listens and the number it gave that.
    now: Option<(WindowId, u64, Dictating)>,
}

impl Desk {
    /// The desk of the user whose home folder is `home`. Nothing is read of the model yet.
    pub fn of(home: &Path) -> Self {
        let shelf = Shelf::of(home);
        let speech = if shelf.has() { Speech::Ready } else { Speech::Missing { why: None } };
        Self {
            shelf,
            speech,
            ready: Ready::default(),
            microphones: Vec::new(),
            download: None,
            writes: Arc::default(),
            now: None,
        }
    }

    /// What a window is told of it.
    pub fn shown(&self) -> Dictation {
        let (speech, microphones) = (self.speech.clone(), self.microphones.clone());
        Dictation { speech, size: self.shelf.release().size(), microphones }
    }

    /// Takes what happened. Returns whether the windows are to be told.
    pub fn take(&mut self, told: Told) -> bool {
        let ours = |download: &&mut Download, flag: &Arc<AtomicBool>| Arc::ptr_eq(&download.given_up, flag);
        match told {
            Told::Microphones(microphones) => self.microphones = microphones,
            Told::Step(flag, step) => {
                let Some(download) = self.download.as_mut().filter(|download| ours(download, &flag)) else {
                    return false;
                };
                self.speech = match step {
                    Step::Checking => Speech::Checking,
                    Step::Got(got) => {
                        let (since, first) = *download.began.get_or_insert_with(|| (Instant::now(), got));
                        let rest = self.shelf.release().size().saturating_sub(got);
                        Speech::Fetching { got, left: left(since.elapsed(), got - first.min(got), rest) }
                    }
                };
            }
            Told::Fetched(flag, fetched) => {
                if self.download.as_mut().filter(|download| ours(download, &flag)).is_none() {
                    return false;
                }
                self.download = None;
                self.speech = match fetched {
                    Ok(()) => Speech::Ready,
                    Err(why) => Speech::Missing { why: Some(why.to_string()) },
                };
            }
        }
        true
    }

    /// Fetches the speech model, which the person asked for.
    pub fn fetch(&mut self, says: impl Fn(Told) + Send + 'static) {
        if self.download.is_some() || self.shelf.has() {
            return;
        }
        let given_up = Arc::new(AtomicBool::new(false));
        self.download = Some(Download { given_up: given_up.clone(), began: None });
        self.speech = Speech::Fetching { got: 0, left: None };
        let (shelf, writes) = (self.shelf.clone(), self.writes.clone());
        thread::spawn(move || {
            let _one = writes.lock().unwrap_or_else(PoisonError::into_inner);
            let fetched = match given_up.load(Ordering::Relaxed) {
                true => Err(Unfetched::GivenUp),
                false => shelf.fetch(&Roots::System, |step| says(Told::Step(given_up.clone(), step)), &given_up),
            };
            says(Told::Fetched(given_up, fetched));
        });
    }

    /// Stops fetching it. What has arrived stays for the next try.
    pub fn give_up(&mut self) {
        if let Some(download) = self.download.take() {
            download.given_up.store(true, Ordering::Relaxed);
            self.speech = Speech::Missing { why: None };
        }
    }

    /// Takes the model off this computer.
    pub fn remove(&mut self) -> std::io::Result<()> {
        self.give_up();
        self.now = None;
        self.ready.forget();
        let cleared = self.shelf.clear();
        self.speech = if self.shelf.has() { Speech::Ready } else { Speech::Missing { why: None } };
        cleared
    }

    /// Finds the microphones there are.
    pub fn list(&self, says: impl Fn(Told) + Send + 'static) {
        thread::spawn(move || says(Told::Microphones(microphone::list())));
    }

    /// Listens for a window. Another that still listens is done, and hears its last words.
    pub fn listen(
        &mut self,
        window: WindowId,
        number: u64,
        microphone: Option<String>,
        says: impl Fn(Said) + Clone + Send + 'static,
    ) {
        if let Some((.., before)) = self.now.take() {
            before.end();
        }
        let dictating = Dictating::start(&self.shelf, &self.ready, microphone, says);
        self.now = Some((window, number, dictating));
    }

    pub fn mute(&self, window: WindowId, number: u64, muted: bool) {
        if let Some((.., now)) = self.now.as_ref().filter(|(id, its, _)| (*id, *its) == (window, number)) {
            now.mute(muted);
        }
    }

    /// Turns the microphone off, and has what was said heard out if it is to `keep`.
    pub fn stop(&mut self, window: WindowId, number: u64, keep: bool) {
        let now = self.now.take_if(|(id, its, _)| (*id, *its) == (window, number));
        if let Some((.., now)) = now.filter(|_| keep) {
            now.end();
        }
    }

    /// Stops listening for windows that are gone.
    pub fn leave(&mut self, stays: impl Fn(WindowId) -> bool) {
        self.now.take_if(|(window, ..)| !stays(*window));
    }
}

/// How long the `rest` of a download takes, once it has run for long enough to say.
fn left(ran: Duration, got: u64, rest: u64) -> Option<Duration> {
    (ran >= GUESSES && got > 0).then(|| ran.mul_f64(rest as f64 / got as f64))
}
