//! Fetching the speech model that dictation needs, from a server on this computer that behaves as told.

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::{fs, thread};

use common::Scratch;
use letters::speech::{Part, Release, Shelf, Step, Unfetched};
use letters_speech::FILES;
use sha2::{Digest, Sha256};

/// How large each file of the model is here, which takes several reads.
const SIZE: usize = 300_000;

/// What the server does with a request.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Does {
    Serves,
    /// It hangs up halfway through the first file, once.
    BreaksOff,
    /// It sends whole files, whatever part of them it is asked for, and hangs up as above.
    KnowsNoParts,
    /// Every file has a byte that was not published.
    Damages,
    Refuses,
}

fn file(name: &str) -> Vec<u8> {
    (0..SIZE).map(|at| (at * 31 + name.len()) as u8).collect()
}

fn release() -> Release {
    let part = |name: &&'static str| {
        let digest: String = Sha256::digest(file(name)).iter().map(|byte| format!("{byte:02x}")).collect();
        Part { name, size: SIZE as u64, digest: digest.leak() }
    };
    Release { name: "test-v1", parts: Vec::leak(FILES.iter().map(part).collect()) }
}

/// Starts a server. Returns its address, and the first byte that each request asked for.
fn serve(does: Does) -> (String, Arc<Mutex<Vec<usize>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = asked.clone();
    thread::spawn(move || {
        let mut breaks = true;
        for mut socket in listener.incoming().flatten() {
            let (mut request, mut byte) = (Vec::new(), [0]);
            while !request.ends_with(b"\r\n\r\n") && matches!(socket.read(&mut byte), Ok(1)) {
                request.push(byte[0]);
            }
            let request = String::from_utf8_lossy(&request).to_ascii_lowercase();
            let name = request.split(' ').nth(1).unwrap_or_default().trim_start_matches('/').to_owned();
            let from = request.split("range: bytes=").nth(1).and_then(|range| range.split('-').next()?.parse().ok());
            heard.lock().unwrap().push(from.unwrap_or(0));
            let mut bytes = file(&name);
            if does == Does::Damages {
                bytes[SIZE / 3] ^= 1;
            }
            let from = from.filter(|_| does != Does::KnowsNoParts);
            let status = match from {
                _ if does == Does::Refuses => "503 Service Unavailable",
                Some(_) => "206 Partial Content",
                None => "200 OK",
            };
            let bytes = &bytes[from.unwrap_or(0)..];
            let breaks_off = matches!(does, Does::BreaksOff | Does::KnowsNoParts) && std::mem::take(&mut breaks);
            let sent = if breaks_off { &bytes[..SIZE / 2] } else { bytes };
            let head = format!("HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", bytes.len());
            let _ = socket.write_all(head.as_bytes()).and_then(|()| socket.write_all(sent));
        }
    });
    (address, asked)
}

fn agent() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).build())
}

#[test]
fn the_model_is_here_once_all_of_it_arrived_as_published() {
    for does in [Does::Serves, Does::BreaksOff, Does::KnowsNoParts] {
        let home = Scratch::new(&format!("speech-{does:?}"));
        let speech = home.0.join("speech");
        fs::create_dir_all(speech.join("older-v0")).unwrap();
        let shelf = Shelf::at(speech.clone(), release());
        let (address, asked) = serve(does);
        let mut steps = Vec::new();
        assert!(!shelf.has());
        shelf.fetch_from(&address, &agent(), |step| steps.push(step), &AtomicBool::new(false)).expect("it arrives");
        assert!(shelf.has(), "{does:?}");
        for name in FILES {
            assert_eq!(fs::read(speech.join("test-v1").join(name)).unwrap(), file(name), "{does:?} {name}");
        }
        assert_eq!(steps.last(), Some(&Step::Checking), "{does:?}");
        assert_eq!(fs::read_dir(&speech).unwrap().count(), 1, "nothing else is left beside it");
        // What had arrived is not fetched again.
        let went_on = asked.lock().unwrap().iter().any(|from| *from > 0);
        assert_eq!(went_on, does != Does::Serves, "{does:?}");

        shelf.clear().unwrap();
        assert!(!shelf.has() && !speech.exists());
    }
}

#[test]
fn a_damaged_model_is_never_kept() {
    let home = Scratch::new("speech-damaged");
    let shelf = Shelf::at(home.0.join("speech"), release());
    let given_up = AtomicBool::new(false);
    let (address, _) = serve(Does::Damages);
    assert_eq!(shelf.fetch_from(&address, &agent(), |_| {}, &given_up), Err(Unfetched::Damaged));
    assert!(!shelf.has());
}

#[test]
fn a_download_that_is_stopped_goes_on_the_next_time() {
    let home = Scratch::new("speech-stopped");
    let shelf = Shelf::at(home.0.join("speech"), release());
    let (address, asked) = serve(Does::Serves);
    let given_up = AtomicBool::new(false);
    // Once the second file is on its way.
    let stop = |step| given_up.store(matches!(step, Step::Got(got) if got >= SIZE as u64), Ordering::Relaxed);
    assert_eq!(shelf.fetch_from(&address, &agent(), stop, &given_up), Err(Unfetched::GivenUp));
    assert!(!shelf.has());
    let before = asked.lock().unwrap().len();

    shelf.fetch_from(&address, &agent(), |_| {}, &AtomicBool::new(false)).expect("it arrives");
    assert!(shelf.has());
    assert_eq!(asked.lock().unwrap().len() - before, FILES.len() - 1, "the first file is not asked for again");
}

#[test]
fn a_server_that_refuses_is_a_network_that_failed() {
    let home = Scratch::new("speech-refused");
    let shelf = Shelf::at(home.0.join("speech"), release());
    let (address, asked) = serve(Does::Refuses);
    let given_up = Arc::new(AtomicBool::new(false));
    // The person need not wait for every further try.
    let stops = given_up.clone();
    let watched = asked.clone();
    thread::spawn(move || {
        while watched.lock().unwrap().len() < 2 {
            thread::yield_now();
        }
        stops.store(true, Ordering::Relaxed);
    });
    assert_eq!(shelf.fetch_from(&address, &agent(), |_| {}, &given_up), Err(Unfetched::Network));
    assert!(!shelf.has());
}
