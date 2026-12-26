//! Password-protected files: what a key opens, what the file shows without one, and how saves treat them.

mod common;

use std::io::{Cursor, Read};

use common::{Folder, ID, bytes, package, paragraph, rezip};
use letters_format::{
    Archive, Cost, Error, Key, Lock, Package, RANDOM, Save, Saved, WorkingCopy, peek, save, write_locked, write_over,
};
use letters_model::{Document, ReplicaId, Style};

const NAME: &str = "report.let";
/// Far below what a real password gets, so that the tests stay fast.
const CHEAP: Cost = Cost { memory_kib: 64, passes: 1, lanes: 1 };

/// A lock on the fixture document. `seed` stands in for the system's random bytes.
fn lock(password: &str, seed: u8) -> Lock {
    Lock::new(password.as_bytes(), CHEAP, &[seed; RANDOM]).unwrap()
}

fn sealed(package: &Package, lock: &Lock) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    write_locked(&mut out, package, Some(lock)).unwrap();
    out.into_inner()
}

fn unlock(file: &[u8], key: &Key) -> Result<Archive<Cursor<Vec<u8>>>, Error> {
    Archive::unlock(Cursor::new(file.to_vec()), key)
}

/// Every byte of the zip as stored, with each entry's name: what someone without the key can read.
fn visible(file: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(Cursor::new(file)).unwrap();
    let mut seen = file.to_vec();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).unwrap();
        seen.extend_from_slice(entry.name().unwrap().as_bytes());
        entry.read_to_end(&mut seen).unwrap();
    }
    seen
}

/// One way of changing a stored entry.
type Change = Box<dyn Fn(Vec<u8>) -> Vec<u8>>;

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

fn document() -> Document {
    Document { blocks: vec![paragraph("p", "Hello world")], ..Document::default() }
}

fn save_from(folder: &mut Folder, copy: &mut WorkingCopy, device: &str) -> Saved {
    save(folder, copy, &Save { name: NAME, token: device, label: device, attempts: 3 }).unwrap()
}

fn new_copy() -> WorkingCopy {
    WorkingCopy::new(ID, "2026-11-14T20:00:00Z", document(), Style::default(), ReplicaId::from(1))
}

fn text_on_disk(folder: &Folder, name: &str, key: Option<&Key>) -> String {
    let mut archive = Archive::open_with(Cursor::new(folder.files[name].clone()), key).unwrap();
    archive.document().unwrap().blocks.iter().map(|block| block.plain_text()).collect()
}

#[test]
fn a_protected_file_opens_with_its_password_and_holds_everything() {
    let file = sealed(&package(), &lock("correct horse", 1));
    let seen = peek(Cursor::new(&file)).unwrap();
    let opened = Lock::open(&seen.protection.unwrap(), b"correct horse").unwrap();
    assert_eq!(unlock(&file, opened.key()).unwrap().package().unwrap(), package());
}

#[test]
fn a_protected_file_shows_its_identity_and_nothing_of_its_content() {
    let package = package();
    let file = sealed(&package, &lock("correct horse", 1));
    let seen = peek(Cursor::new(&file)).unwrap();
    assert_eq!((seen.id.as_str(), seen.created.as_str()), (ID, package.created.as_str()));
    assert!(seen.format > peek(Cursor::new(bytes(&package))).unwrap().format, "older builds must refuse it");

    let visible = visible(&file);
    let plain = bytes(&package);
    let plain_manifest = Archive::open(Cursor::new(&plain)).unwrap().manifest().clone();
    for (name, hash) in &plain_manifest.hashes {
        assert!(!contains(&visible, name.as_bytes()), "the name {name} shows");
        assert!(!contains(&visible, hash.as_bytes()), "the plain hash of {name} shows");
    }
    assert!(!contains(&visible, b"Hello"), "the text shows");
}

#[test]
fn the_same_package_and_key_always_give_the_same_bytes() {
    let lock = lock("correct horse", 1);
    assert_eq!(sealed(&package(), &lock), sealed(&package(), &lock));
}

#[test]
fn what_does_not_open_a_protected_file() {
    let right = lock("correct horse", 1);
    let file = sealed(&package(), &right);
    let protection = peek(Cursor::new(&file)).unwrap().protection.unwrap();

    assert!(matches!(Archive::open(Cursor::new(&file)), Err(Error::Protected)));
    assert!(matches!(Lock::open(&protection, b"wrong"), Err(Error::WrongPassword)));
    assert!(matches!(unlock(&file, lock("correct horse", 2).key()), Err(Error::WrongKey)));
    assert!(matches!(unlock(&file, &Key::from_bytes([0; 32])), Err(Error::WrongKey)));
}

#[test]
fn a_file_that_asks_for_too_much_work_is_refused_before_any_is_spent() {
    let file = sealed(&package(), &lock("correct horse", 1));
    let greedy = rezip(&file, |name, content| {
        let manifest = String::from_utf8(content.clone()).ok().filter(|_| name == "manifest.json");
        Some(manifest.map_or(content, |text| text.replace("\"memory_kib\": 64", "\"memory_kib\": 4294967295").into()))
    });
    let protection = peek(Cursor::new(&greedy)).unwrap().protection.unwrap();
    assert!(matches!(Lock::open(&protection, b"correct horse"), Err(Error::Manifest(_))));
}

#[test]
fn a_changed_protected_file_does_not_read_as_sound() {
    let lock = lock("correct horse", 1);
    let file = sealed(&package(), &lock);
    let mut older = package();
    older.document.blocks[0] = paragraph("p", "An earlier draft");
    let older = sealed(&older, &lock);
    let names: Vec<String> = {
        let mut zip = zip::ZipArchive::new(Cursor::new(&file)).unwrap();
        let names = (0..zip.len()).map(|i| zip.by_index(i).unwrap().name().unwrap().to_string());
        names.filter(|name| name.starts_with("data/")).collect()
    };
    assert!(names.len() > 2, "{names:?}");

    // Every way of changing one stored entry: a flipped bit, a cut, the entry of an older version of the
    // file, and another entry's content in its place.
    let entry_of = |file: &[u8], name: &str| {
        let mut content = Vec::new();
        zip::ZipArchive::new(Cursor::new(file)).unwrap().by_name(name).unwrap().read_to_end(&mut content).unwrap();
        content
    };
    for (at, name) in names.iter().enumerate() {
        let other = entry_of(&file, &names[(at + 1) % names.len()]);
        let rolled_back = entry_of(&older, name);
        let changes: [(&str, Change); 4] = [
            ("flipped", Box::new(|mut content| (content[20] ^= 1, content).1)),
            ("cut", Box::new(|mut content| (content.truncate(content.len() - 1), content).1)),
            ("swapped", Box::new(move |_| other.clone())),
            ("rolled back", Box::new(move |_| rolled_back.clone())),
        ];
        for (what, change) in changes {
            let changed = rezip(&file, |entry, content| Some(if entry == name { change(content) } else { content }));
            if changed == rezip(&file, |_, content| Some(content)) {
                continue; // The older version held this entry unchanged.
            }
            let read = unlock(&changed, lock.key()).and_then(|mut archive| archive.package());
            assert!(read.is_err(), "{name} {what} still reads");
        }
    }
}

#[test]
fn a_save_over_a_protected_file_copies_what_did_not_change() {
    let lock = lock("correct horse", 1);
    let first = sealed(&package(), &lock);
    let mut changed = package();
    changed.document.blocks.push(paragraph("q", "More"));
    changed.entries.remove("assets/0a1b.png");

    let mut base = unlock(&first, lock.key()).unwrap();
    let mut out = Cursor::new(Vec::new());
    write_over(&mut out, &changed, &mut base, |_| true).unwrap();
    let mut second = unlock(out.get_ref(), lock.key()).unwrap();

    assert_eq!(second.document().unwrap(), changed.document);
    assert_eq!(second.read("assets/0a1b.png").unwrap(), package().entries.get("assets/0a1b.png").cloned());
    assert!(matches!(Archive::open(Cursor::new(out.get_ref())), Err(Error::Protected)), "it stays protected");
}

#[test]
fn a_document_is_protected_changed_and_unprotected_by_saving() {
    let mut folder = Folder::default();
    let mut copy = new_copy();
    save_from(&mut folder, &mut copy, "desk");
    assert_eq!(text_on_disk(&folder, NAME, None), "Hello world");

    // Protect, change the password, and remove the protection: each is the next save.
    let (first, second) = (lock("correct horse", 1), lock("battery staple", 2));
    for step in [Some(&first), Some(&second), None] {
        copy.lock = step.cloned();
        assert!(matches!(save_from(&mut folder, &mut copy, "desk"), Saved::Written));
        assert_eq!(text_on_disk(&folder, NAME, step.map(Lock::key)), "Hello world");
        assert_eq!(peek(Cursor::new(&folder.files[NAME])).unwrap().protection.is_some(), step.is_some());
        assert!(matches!(save_from(&mut folder, &mut copy, "desk"), Saved::Unchanged), "a second save adds nothing");
    }
    assert!(unlock(&folder.files[NAME], first.key()).is_ok(), "a plain file opens whatever the key");
    assert_eq!(folder.names(), [NAME]);
}

#[test]
fn a_protected_document_reopens_with_its_lock_and_keeps_saving_protected() {
    let mut folder = Folder::default();
    let lock = lock("correct horse", 1);
    let mut copy = new_copy();
    copy.lock = Some(lock.clone());
    save_from(&mut folder, &mut copy, "desk");

    let mut archive = unlock(&folder.files[NAME], lock.key()).unwrap();
    let mut laptop = WorkingCopy::open(&mut archive, ReplicaId::from(2)).unwrap();
    assert_eq!(laptop.lock.as_ref(), Some(&lock));
    assert!(matches!(save_from(&mut folder, &mut laptop, "laptop"), Saved::Unchanged));
}

#[test]
fn a_protected_file_says_under_its_key_which_document_it_is() {
    let lock = lock("correct horse", 1);
    let file = sealed(&package(), &lock);
    // The manifest is in the clear, where anyone can write another document's id.
    let other = rezip(&file, |name, content| {
        let renamed = String::from_utf8(content.clone()).ok().filter(|_| name == "manifest.json");
        Some(renamed.map_or(content, |manifest| manifest.replace(ID, "another-id").into_bytes()))
    });
    assert_eq!(peek(Cursor::new(&other)).unwrap().id, "another-id");
    assert!(matches!(unlock(&other, lock.key()), Err(Error::Manifest(_))));
}

#[test]
fn a_copy_made_by_hand_becomes_its_own_document_and_keeps_its_password() {
    let mut folder = Folder::default();
    let lock = lock("correct horse", 1);
    let mut copy = new_copy();
    copy.lock = Some(lock.clone());
    save_from(&mut folder, &mut copy, "desk");

    // The file is copied by hand, and the copy written in.
    let mut archive = unlock(&folder.files[NAME], lock.key()).unwrap();
    let mut twin = WorkingCopy::open(&mut archive, ReplicaId::from(2)).unwrap();
    twin.fork("its-own-id");
    assert!(matches!(save_from(&mut folder, &mut twin, "laptop"), Saved::Written));

    let seen = peek(Cursor::new(&folder.files[NAME])).unwrap();
    assert_eq!(seen.id, "its-own-id");
    let opened = Lock::open(&seen.protection.unwrap(), b"correct horse").unwrap();
    assert_eq!(text_on_disk(&folder, NAME, Some(opened.key())), "Hello world");
}

#[test]
fn a_file_under_a_key_the_writer_lacks_is_never_replaced() {
    let (ours, theirs) = (lock("correct horse", 1), lock("changed elsewhere", 2));
    // The writer's key, and the key of the file it finds: none against a protected file, and an old key
    // against a file whose password was changed on another device.
    let cases = [(None, &theirs, "protected elsewhere"), (Some(&ours), &theirs, "password changed elsewhere")];
    for (held, on_disk, case) in cases {
        let mut folder = Folder::default();
        let mut other = new_copy();
        other.lock = Some(on_disk.clone());
        save_from(&mut folder, &mut other, "other");
        let before = folder.files[NAME].clone();

        let mut copy = new_copy();
        copy.lock = held.cloned();
        let Saved::ConflictCopy { name, cause } = save_from(&mut folder, &mut copy, "desk") else {
            panic!("{case}: the file was replaced");
        };
        assert!(matches!(cause, Error::Protected | Error::WrongKey), "{case}: {cause}");
        assert_eq!(folder.files[NAME], before, "{case}");
        // The work is kept, and under the writer's own key when it has one.
        assert_eq!(text_on_disk(&folder, &name, held.map(Lock::key)), "Hello world", "{case}");
        assert_eq!(peek(Cursor::new(&folder.files[&name])).unwrap().protection.is_some(), held.is_some(), "{case}");
    }
}

#[test]
fn a_file_unprotected_elsewhere_is_merged_and_protected_again() {
    let mut folder = Folder::default();
    let mut other = new_copy();
    save_from(&mut folder, &mut other, "other");

    let lock = lock("correct horse", 1);
    let mut archive = Archive::open(Cursor::new(folder.files[NAME].clone())).unwrap();
    let mut copy = WorkingCopy::open(&mut archive, ReplicaId::from(2)).unwrap();
    copy.lock = Some(lock.clone());
    assert!(matches!(save_from(&mut folder, &mut copy, "desk"), Saved::Written));
    assert_eq!(text_on_disk(&folder, NAME, Some(lock.key())), "Hello world");
}

#[test]
fn version_fields_are_written_and_a_newer_minor_is_kept() {
    let file = bytes(&package());
    let seen = peek(Cursor::new(&file)).unwrap();
    assert_eq!((seen.format, seen.minor), (1, 0));
    assert!(seen.writer.starts_with("letters "), "{}", seen.writer);
    assert!(!Archive::open(Cursor::new(&file)).unwrap().has_newer_parts());

    // A newer build's additions: a higher minor number and an entry this build does not know.
    let newer = rezip(&file, |name, content| {
        let manifest = String::from_utf8(content.clone()).ok().filter(|_| name == "manifest.json");
        Some(manifest.map_or(content, |text| text.replacen("\"format\": 1,", "\"format\": 1, \"minor\": 7,", 1).into()))
    });
    let mut base = Archive::open(Cursor::new(newer)).unwrap();
    assert!(base.has_newer_parts());
    let mut out = Cursor::new(Vec::new());
    write_over(&mut out, &package(), &mut base, |_| true).unwrap();
    assert_eq!(peek(Cursor::new(out.get_ref())).unwrap().minor, 7);
}

#[test]
fn a_format_newer_than_protected_files_is_refused() {
    let file = rezip(&bytes(&package()), |name, content| {
        let manifest = String::from_utf8(content.clone()).ok().filter(|_| name == "manifest.json");
        Some(manifest.map_or(content, |text| text.replacen("\"format\": 1", "\"format\": 3", 1).into()))
    });
    assert!(matches!(peek(Cursor::new(&file)), Err(Error::NewerFormat(3))));
    assert!(matches!(Archive::open(Cursor::new(&file)), Err(Error::NewerFormat(3))));
}
