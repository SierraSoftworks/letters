//! The speech model that dictation needs: fetching it once the person says so, and listening with it.
//!
//! The model is one of [`HOME`]'s releases. It is kept in `~/.letters/speech`, in a folder named after its
//! release, and is opened only from there: a download has a folder of its own until every file in it was
//! checked. What is recorded stays in memory, and goes nowhere but into the model.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use letters_speech::{FILES, Levels, Listener, Model, Resampler};
use letters_ui::Hears;
use sha2::{Digest, Sha256};
use ureq::Agent;
use ureq::http::StatusCode;

use crate::microphone::{self, Caught, Deaf};
use crate::remote::Roots;
use crate::server;

/// Where the models are published.
const HOME: &str = "https://github.com/SierraSoftworks/speech-models/releases/download";

/// One file of a release: how large it is, and its SHA-256 in lower-case hex.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub name: &'static str,
    pub size: u64,
    pub digest: &'static str,
}

/// A release of a speech model.
#[derive(Clone, Copy, Debug)]
pub struct Release {
    /// Its tag.
    pub name: &'static str,
    pub parts: &'static [Part],
}

/// The one this version of Letters listens with.
pub const RELEASE: Release = Release {
    name: "nemotron-speech-streaming-en-0.6b-int8-v1",
    parts: &[
        Part {
            name: "speech.json",
            size: 8_197,
            digest: "de4b186a23240198c164fa4886cc4ed6f4f009065d45d9adb74ba70b80ceabbe",
        },
        Part {
            name: "decoder.onnx",
            size: 35_824_675,
            digest: "9b8b0af70d33013e1285d84085cd185dad35064245bcbb9d26d9c26f671471d7",
        },
        Part {
            name: "encoder.onnx",
            size: 3_362_565,
            digest: "0858963f1d826a44312743007c12ef6126cbed6a661e0998a915c6bd6e3d4c17",
        },
        Part {
            name: "encoder.data",
            size: 654_437_184,
            digest: "551e85e17553f82a29659b33a2de50e7d0e21e5c21af577fa40f0650233c43af",
        },
    ],
};

impl Release {
    /// How much is fetched, in bytes.
    pub fn size(&self) -> u64 {
        self.parts.iter().map(|part| part.size).sum()
    }
}

/// How long the network may say nothing.
const SILENCE: Duration = Duration::from_secs(30);
/// How long to wait before each further try, when a download breaks off.
const AGAIN: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(10)];
/// How often a download says how far it is.
const SAYS: Duration = Duration::from_millis(250);
/// The model answers several times faster than one speaks with this many threads, and leaves the rest of the
/// computer alone.
const THREADS: usize = 2;
/// How long the model stays in memory after a dictation, for the next one to start at once.
const IDLE: Duration = Duration::from_secs(120);
/// How long a microphone may take to begin, while the system may be asking whether Letters may listen.
const BEGINS: Duration = Duration::from_secs(30);
/// How long one that has begun may hand over nothing. Even a quiet room has a sound.
const SILENT: Duration = Duration::from_secs(5);
/// The one language the model knows.
const LANGUAGE: &str = "en";
/// How often the bars hear of the sound, in seconds of it.
const BARS: f32 = 0.03;

/// How far a download is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// This many bytes are here.
    Got(u64),
    /// All of them are, and are being compared with what was published.
    Checking,
}

/// Why the model is not here, in a sentence for the person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfetched {
    /// The person stopped it.
    GivenUp,
    /// The network broke off, and several further tries did not help.
    Network,
    /// What arrived is not what was published.
    Damaged,
    /// It could not be written.
    Disk,
}

impl std::fmt::Display for Unfetched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::GivenUp => "The download was stopped.",
            Self::Network => "The download broke off. Check your connection. What has arrived is kept.",
            Self::Damaged => "The speech model arrived damaged and was deleted. Download it again.",
            Self::Disk => "The speech model could not be saved. Check that this computer has 1 GB of free space.",
        })
    }
}

/// The folder of a release's model, whether it is there or not.
#[derive(Clone, Debug)]
pub struct Shelf {
    folder: PathBuf,
    release: Release,
}

impl Shelf {
    /// Where the user whose home folder is `home` keeps [`RELEASE`].
    pub fn of(home: &Path) -> Self {
        Self::at(home.join(".letters").join("speech"), RELEASE)
    }

    pub fn at(speech: PathBuf, release: Release) -> Self {
        Self { folder: speech.join(release.name), release }
    }

    pub fn release(&self) -> &Release {
        &self.release
    }

    /// Whether the model is here. Its folder has that name only once every file was checked.
    pub fn has(&self) -> bool {
        FILES.iter().all(|file| self.folder.join(file).is_file())
    }

    /// Where a download gathers.
    fn arriving(&self) -> PathBuf {
        let mut name = self.folder.clone().into_os_string();
        name.push(".part");
        name.into()
    }

    /// Takes the model off this computer, with any older one and what a download left.
    pub fn clear(&self) -> io::Result<()> {
        match self.folder.parent().map(fs::remove_dir_all) {
            Some(Err(error)) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    /// Fetches the model from the release's page, and goes on where an earlier download stopped.
    pub fn fetch(&self, roots: &Roots, says: impl FnMut(Step), given_up: &AtomicBool) -> Result<(), Unfetched> {
        let from = format!("{HOME}/{}", self.release.name);
        let config = server::config(roots, SILENCE)
            // GitHub keeps the files at another address, which it sends one on to.
            .max_redirects(5)
            .timeout_global(None)
            .timeout_connect(Some(SILENCE))
            .timeout_recv_response(Some(SILENCE))
            .timeout_per_read(Some(SILENCE));
        self.fetch_from(&from, &Agent::new_with_config(config.build()), says, given_up)
    }

    /// The same, from another address, for a test.
    pub fn fetch_from(
        &self,
        from: &str,
        agent: &Agent,
        mut says: impl FnMut(Step),
        given_up: &AtomicBool,
    ) -> Result<(), Unfetched> {
        let arriving = self.arriving();
        fs::create_dir_all(&arriving).map_err(unwritten)?;
        let mut before = 0;
        for part in self.release.parts {
            let mut waits = AGAIN.into_iter();
            let (address, file) = (format!("{from}/{}", part.name), arriving.join(part.name));
            while let Err(error) = gather(agent, &address, &file, part, |got| says(Step::Got(before + got)), given_up) {
                match (error, waits.next()) {
                    (Unfetched::Network, Some(wait)) if !given_up.load(Ordering::Relaxed) => thread::sleep(wait),
                    (error, _) => return Err(error),
                }
            }
            before += part.size;
        }
        says(Step::Checking);
        for part in self.release.parts {
            let file = arriving.join(part.name);
            if digest(&file, given_up)? != part.digest {
                eprintln!("letters: {} is not what was published", file.display());
                let _ = fs::remove_file(file);
                return Err(Unfetched::Damaged);
            }
        }
        // A folder that lacks a file is in the way, and an older model is of no more use.
        let others = self.folder.parent().and_then(|speech| fs::read_dir(speech).ok());
        for other in others.into_iter().flatten().flatten().filter(|other| other.path() != arriving) {
            let _ = fs::remove_dir_all(other.path());
        }
        fs::rename(&arriving, &self.folder).map_err(unwritten)
    }
}

fn unwritten(error: io::Error) -> Unfetched {
    eprintln!("letters: the speech model could not be written: {error}");
    Unfetched::Disk
}

/// Adds to `file` what it still lacks of `part`.
fn gather(
    agent: &Agent,
    address: &str,
    file: &Path,
    part: &Part,
    mut says: impl FnMut(u64),
    given_up: &AtomicBool,
) -> Result<(), Unfetched> {
    let broken = |error: &dyn std::fmt::Display| {
        eprintln!("letters: {address} could not be fetched: {error}");
        Unfetched::Network
    };
    let mut has = fs::metadata(file).map_or(0, |file| file.len());
    says(has.min(part.size));
    if has == part.size {
        return Ok(());
    }
    let mut asks = agent.get(address);
    if (1..part.size).contains(&has) {
        asks = asks.header("range", format!("bytes={has}-"));
    }
    let answer = asks.call().map_err(|error| broken(&error))?;
    match answer.status() {
        StatusCode::PARTIAL_CONTENT => {}
        // One that does not go on from there sends the whole file.
        StatusCode::OK => has = 0,
        status => return Err(broken(&status)),
    }
    let mut to = OpenOptions::new().create(true).write(true).append(has > 0).truncate(has == 0).open(file);
    let to = to.as_mut().map_err(|error| unwritten(io::Error::new(error.kind(), error.to_string())))?;
    // More than was published is not wanted, however much is sent.
    let mut from = answer.into_body().into_reader().take(part.size - has + 1);
    let (mut bytes, mut said) = (vec![0; 1 << 16], Instant::now());
    loop {
        if given_up.load(Ordering::Relaxed) {
            return Err(Unfetched::GivenUp);
        }
        let read = from.read(&mut bytes).map_err(|error| broken(&error))?;
        if read == 0 {
            break;
        }
        to.write_all(&bytes[..read]).map_err(unwritten)?;
        has += read as u64;
        if said.elapsed() > SAYS {
            said = Instant::now();
            says(has.min(part.size));
        }
    }
    if has < part.size { Err(broken(&"it ended early")) } else { Ok(()) }
}

/// A file's SHA-256 in lower-case hex.
fn digest(file: &Path, given_up: &AtomicBool) -> Result<String, Unfetched> {
    let mut file = File::open(file).map_err(unwritten)?;
    let (mut hasher, mut bytes) = (Sha256::new(), vec![0; 1 << 20]);
    loop {
        if given_up.load(Ordering::Relaxed) {
            return Err(Unfetched::GivenUp);
        }
        let read = file.read(&mut bytes).map_err(unwritten)?;
        if read == 0 {
            break;
        }
        hasher.update(&bytes[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

/// The model, for as long as someone dictates and a little longer.
#[derive(Clone, Default)]
pub struct Ready(Arc<Kept>);

#[derive(Default)]
struct Kept {
    model: Mutex<Option<Arc<Model>>>,
    /// How often it was asked for, so that one that waits to drop it knows whether it was used since.
    used: AtomicU64,
}

impl Ready {
    fn open(&self, folder: &Path) -> Result<Arc<Model>, letters_speech::Error> {
        self.0.used.fetch_add(1, Ordering::Relaxed);
        let mut held = self.0.model.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(model) = &*held {
            return Ok(model.clone());
        }
        let model = Arc::new(Model::open(folder, THREADS)?);
        *held = Some(model.clone());
        Ok(model)
    }

    /// Lets go of the model unless it is asked for again soon. It takes more than a gigabyte of memory.
    fn rest(&self) {
        let used = self.0.used.load(Ordering::Relaxed);
        thread::sleep(IDLE);
        if self.0.used.load(Ordering::Relaxed) == used {
            self.forget();
        }
    }

    /// Lets go of it now.
    pub fn forget(&self) {
        *self.0.model.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }
}

/// What a dictation says as it goes.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    Hears(Hears),
    /// How loud it is in each of the bars, from 0 to 1.
    Loud([f32; 5]),
}

/// One dictation. It ends when this is dropped, and nothing more is said of it then.
pub struct Dictating {
    orders: Sender<Order>,
}

enum Order {
    Caught(Caught),
    Mute(bool),
    /// Forgets what is not written yet, and ends.
    Leave,
    /// Hears out what was said, and ends.
    End,
}

impl Dictating {
    /// Listens to the microphone of this id, or the system's own choice, with the model on `shelf`.
    pub fn start(
        shelf: &Shelf,
        ready: &Ready,
        microphone: Option<String>,
        says: impl Fn(Said) + Clone + Send + 'static,
    ) -> Self {
        let (orders, given) = mpsc::channel();
        let (folder, ready, caught) = (shelf.folder.clone(), ready.clone(), orders.clone());
        thread::spawn(move || {
            // The microphone is on before the model is read, so that the first word is not lost.
            let takes = move |sound| drop(caught.send(Order::Caught(sound)));
            let recording = match microphone::record(microphone.as_deref(), takes) {
                Ok(recording) => recording,
                Err(deaf) => return says(Said::Hears(Hears::Failed(deaf.to_string()))),
            };
            let (sound, heard) = mpsc::channel();
            let writes = says.clone();
            thread::spawn(move || {
                write(&folder, &ready, &heard, &writes);
                drop(heard);
                ready.rest();
            });
            let rate = recording.rate;
            attend(&given, rate, &sound, &says);
            drop(recording);
        });
        Self { orders }
    }

    pub fn mute(&self, muted: bool) {
        let _ = self.orders.send(Order::Mute(muted));
    }

    /// Stops the microphone. What was said last is still heard out, and [`Hears::Ended`] comes after it.
    pub fn end(self) {
        let _ = self.orders.send(Order::End);
    }
}

impl Drop for Dictating {
    fn drop(&mut self) {
        let _ = self.orders.send(Order::Leave);
    }
}

/// What goes on to the model.
enum Sound {
    Heard(Vec<f32>),
    End,
}

/// Readies what the microphone catches for the model, and shows how loud it is. The model is on a thread of
/// its own, since the bars must not wait for it.
fn attend(given: &Receiver<Order>, rate: u32, sound: &Sender<Sound>, says: &impl Fn(Said)) {
    let (mut resampler, mut levels, mut muted) = (Resampler::new(rate), Levels::default(), false);
    let every = (letters_speech::RATE as f32 * BARS) as usize;
    let mut shown = Vec::with_capacity(2 * every);
    let mut patience = BEGINS;
    loop {
        let order = match given.recv_timeout(patience) {
            Ok(order) => order,
            Err(RecvTimeoutError::Timeout) => Order::Caught(Caught::Stopped(Deaf::Failed)),
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if let Order::Caught(Caught::Sound(_)) = order {
            patience = SILENT;
        }
        match order {
            Order::Caught(Caught::Sound(_)) if muted => {}
            Order::Caught(Caught::Sound(caught)) => {
                let caught = resampler.hear(&caught);
                shown.extend_from_slice(&caught);
                if shown.len() >= every {
                    says(Said::Loud(levels.hear(&shown)));
                    shown.clear();
                }
                if sound.send(Sound::Heard(caught)).is_err() {
                    return;
                }
            }
            Order::Caught(Caught::Stopped(deaf)) => return says(Said::Hears(Hears::Failed(deaf.to_string()))),
            Order::Mute(now) => {
                muted = now;
                shown.clear();
                says(Said::Loud([0.0; 5]));
            }
            Order::Leave => return,
            Order::End => return drop(sound.send(Sound::End)),
        }
    }
}

/// Writes down what is said until it ends, or until nobody listens any more.
fn write(folder: &Path, ready: &Ready, heard: &Receiver<Sound>, says: &impl Fn(Said)) {
    let failed = |error: letters_speech::Error| {
        eprintln!("letters: the speech model failed: {error}");
        says(Said::Hears(Hears::Failed(
            "Letters could not run the speech model. Remove it and download it again.".into(),
        )));
    };
    let mut listener = match ready.open(folder) {
        Ok(model) => Listener::new(model, LANGUAGE),
        Err(error) => return failed(error),
    };
    for sound in heard {
        match sound {
            Sound::Heard(sound) => match listener.hear(&sound) {
                Ok(words) if words.is_empty() => {}
                Ok(words) => says(Said::Hears(Hears::Words(words))),
                Err(error) => return failed(error),
            },
            Sound::End => match listener.end() {
                Ok(words) => return says(Said::Hears(Hears::Ended(words))),
                Err(error) => return failed(error),
            },
        }
    }
}
