//! A password-protected `.let` file from anywhere: under a fixed key it opens or is refused, and what is
//! read from it is written back as the same document. The manifest's own claims are read at no cost.

use std::io::Cursor;

use letters_format::{Archive, Cost, Key, Lock, RANDOM, peek, write_locked};

use crate::archive::{entries, spelled, unzipped, zipped};
use crate::checks::sound;
use crate::input::Script;

/// The least Argon2id takes, so that a run spends its time on the file.
const CHEAP: Cost = Cost { memory_kib: 8, passes: 1, lanes: 1 };
const PASSWORD: &[u8] = b"fuzz";

fn lock(id: &str) -> Lock {
    Lock::new(id, PASSWORD, CHEAP, &[7; RANDOM]).expect("the least cost is allowed")
}

pub fn run(data: &[u8]) {
    let mut script = Script::new(data);
    let file = zipped(&entries(&mut script));
    let Ok(seen) = peek(Cursor::new(&file)) else { return };
    let lock = lock(&seen.id);
    if let Some(protection) = &seen.protection {
        // A file sets its own cost, so only one that asks for little is tried.
        if protection.slots.iter().all(|slot| slot.cost.memory_kib <= 64 && slot.cost.passes <= 2) {
            let _ = Lock::open(&seen.id, protection, PASSWORD);
        }
    }
    let _ = Archive::unlock(Cursor::new(&file), &Key::from_bytes([0; 32]));
    let Ok(mut archive) = Archive::unlock(Cursor::new(&file), lock.key()) else { return };
    let names: Vec<String> = archive.names().map(str::to_owned).collect();
    for name in &names {
        let _ = archive.read(name);
    }
    let Ok(package) = archive.package() else { return };
    sound(&package.document, "a protected file's document");
    let mut written = Cursor::new(Vec::new());
    write_locked(&mut written, &package, Some(&lock)).expect("a package that was read can be written");
    let again =
        Archive::unlock(Cursor::new(written.into_inner()), lock.key()).and_then(|mut archive| archive.package());
    assert_eq!(again.as_ref().ok(), Some(&package), "a protected file is written as another than was read");
}

pub fn seeds() -> Vec<Vec<u8>> {
    let plain = include_bytes!("../../../crates/letters-format/corpus/report.let");
    let package =
        Archive::open(Cursor::new(&plain[..])).and_then(|mut archive| archive.package()).expect("a sound file");
    let mut sealed = Cursor::new(Vec::new());
    write_locked(&mut sealed, &package, Some(&lock(&package.id))).expect("a sound file is written");
    vec![spelled(&unzipped(sealed.get_ref())), spelled(&unzipped(plain))]
}
