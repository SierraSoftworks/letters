//! Documents open on several devices at once: what each ends up with, what the file holds, and what
//! becomes of a session when its document or its sign-in goes.

mod common;

use std::io::Cursor;
use std::time::Duration;

use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, Method, StatusCode};
use common::desk::{Desk, settle};
use common::{Client, Server, texts};
use letters_api::{Code, Entry, Listing, Move, NewFolder, Rename, Tag, paths};
use letters_format::{Archive, MIMETYPE, OPLOG, Package, Reading, WorkingCopy, hash};
use letters_model::{Block, BlockKind, Op, Pos, ReplicaId};
use letters_server::session::Signed;
use letters_sync::{Link, Refusal, Role};

/// A smallest PNG, by its first bytes.
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

/// A history with a sound checksum that Loro panics on, from the fuzzer's findings.
const HARMFUL: &[u8] = include_bytes!("../../../fuzz/corpus/history/a-history-loro-panics-on.bin");

/// A server with the document "Plan" in the family's space, the person who made it, and its id.
async fn shared(name: &str) -> (Server, Client, String) {
    let server = Server::new(name);
    let ada = server.person("ada", &["family"]);
    let id = ada.start("family", "", "Plan").await.id.expect("a document has an id");
    (server, ada, id)
}

/// The text of the document `id` as the server sends its file.
async fn on_file(who: &Client, id: &str) -> String {
    let sent = who.send(Method::GET, &paths::file(id), "", Vec::new()).await;
    assert_eq!(sent.status, StatusCode::OK);
    texts(sent.body).join("\n")
}

/// The file of `package` with an entry of no meaning added, so that it is `len` bytes long.
fn padded(package: &Package, len: usize) -> Vec<u8> {
    let made = |filler: usize, mut seed: u32| {
        // Bytes that packing does not shrink.
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 24) as u8
        };
        let mut package = package.clone();
        package.entries.insert("filler.bin".into(), (0..filler).map(|_| noise()).collect());
        let mut bytes = Cursor::new(Vec::new());
        letters_format::write(&mut bytes, &package).unwrap();
        bytes.into_inner()
    };
    // The manifest names the filler's hash and is packed too, so a byte more of filler is not always a
    // byte more of file: every length near the one that should fit is tried, with other noise each round.
    let short = len.checked_sub(made(0, 0).len()).expect("the file is short of that");
    let tries = (0..64).flat_map(|seed| (short.saturating_sub(48)..short + 8).map(move |filler| (filler, seed)));
    tries.map(|(filler, seed)| made(filler, seed)).find(|file| file.len() == len).expect("a file of that length")
}

/// The row of the family's only document.
async fn row(who: &Client) -> Entry {
    let listing: Listing = who.get(&paths::entries("family", "")).await.expect("the folder lists");
    listing.entries.into_iter().next().expect("the document is listed")
}

/// The name a picture's bytes go by.
fn named(bytes: &[u8]) -> String {
    format!("{}.png", hash(bytes).strip_prefix("sha256:").unwrap())
}

#[tokio::test]
async fn two_people_write_one_document_and_its_file_holds_both() {
    let (server, ada, id) = shared("together").await;
    let ben = server.person("ben", &["family"]);
    let mut a = Desk::open(&server, &ada, &id).await.unwrap();
    let mut b = Desk::open(&server, &ben, &id).await.unwrap();
    settle([&mut a, &mut b]).await;
    assert_eq!(a.line.link(), Link::Live(Role::Editor));

    let (first, second) = (a.write("Ada was here. "), b.write("So was Ben. "));
    settle([&mut a, &mut b]).await;

    let text = a.texts().join("\n");
    assert!(text.contains("Ada was here.") && text.contains("So was Ben."), "both are kept: {text}");
    assert_eq!(a.texts(), b.texts());
    assert!(a.holds(first) && b.holds(second), "each was told that the server keeps what they wrote");
    let editing = Tag::Editing { people: vec!["Ada".into(), "Ben".into()] };
    assert!(row(&ada).await.tags.contains(&editing), "the file table says who has it open");
    // The file that is sent holds what was written a moment ago.
    assert_eq!(on_file(&ada, &id).await, text);

    a.leave().await;
    b.leave().await;
    assert!(row(&ada).await.tags.is_empty(), "nobody has it open now");
    assert_eq!(on_file(&ben, &id).await, text);
}

#[tokio::test]
async fn the_file_table_says_of_a_document_the_server_saved_what_its_file_says() {
    let (server, ada, id) = shared("indexed").await;
    let ben = server.person("ben", &["family"]);
    let mut desk = Desk::open(&server, &ben, &id).await.unwrap();
    desk.write("Ben wrote here. ");
    settle([&mut desk]).await;
    desk.leave().await;
    // The server tells its file table what it saved, and does not read the file for it.
    let told = row(&ada).await;
    assert!(!told.contributors.is_empty(), "whoever wrote it is named");

    // With another time on it the file is read anew, and says the same.
    let file = std::fs::File::options().write(true).open(server.scratch.0.join("family/Plan.let")).unwrap();
    file.set_modified(std::time::SystemTime::now() + Duration::from_secs(60)).unwrap();
    drop(file);
    let read = row(&ada).await;
    assert_ne!(read.modified, told.modified, "the file has another time");
    assert_eq!((read.id, read.contributors, read.tags), (told.id, told.contributors, told.tags));
}

#[tokio::test]
async fn a_role_in_the_space_decides_what_a_session_may_write() {
    let (server, ada, id) = shared("roles").await;
    let cases =
        [("friends", Role::Reader, false), ("reviewers", Role::Commenter, false), ("family", Role::Editor, true)];
    for (group, role, writes) in cases {
        let guest = server.person(&format!("guest-of-{group}"), &[group]);
        let mut desk = Desk::open(&server, &guest, &id).await.unwrap();
        settle([&mut desk]).await;
        assert_eq!(desk.line.link(), Link::Live(role), "{group}");

        let wrote = format!("From the {group}. ");
        desk.write(&wrote);
        settle([&mut desk]).await;
        assert_eq!(on_file(&ada, &id).await.contains(&wrote), writes, "{group}");
        desk.leave().await;
    }
    let stranger = server.person("stranger", &[]);
    let refused = Desk::open(&server, &stranger, &id).await.err().expect("a document out of reach");
    assert_eq!(refused.code, letters_api::Code::NotFound);
}

#[tokio::test]
async fn a_session_follows_its_document_when_it_is_renamed_and_moved() {
    let (server, ada, id) = shared("follows").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    desk.write("Before. ");
    settle([&mut desk]).await;

    let _: Entry = ada.post(&paths::rename(&id), &Rename { name: "Scheme".into() }).await.unwrap();
    let plans = NewFolder { parent: String::new(), name: "Plans".into() };
    let _: Entry = ada.post(&paths::folders("family"), &plans).await.unwrap();
    let there = Move { space: "family".into(), folder: "Plans".into() };
    let _: Entry = ada.post(&paths::relocate(&id), &there).await.unwrap();
    desk.write("After. ");
    settle([&mut desk]).await;
    assert_eq!(desk.line.link(), Link::Live(Role::Editor), "the session went on");
    desk.leave().await;

    assert_eq!(server.scratch.names("family"), ["Plans"], "nothing is written where the document was");
    assert_eq!(server.scratch.names("family/Plans"), ["Scheme.let"]);
    let text = on_file(&ada, &id).await;
    assert!(text.contains("Before.") && text.contains("After."), "{text}");
}

#[tokio::test]
async fn a_session_follows_its_document_when_a_folder_above_it_is_renamed_moved_or_thrown_away() {
    let server = Server::new("folder-follows");
    // An owner of the space, who may throw its folders away.
    let ada = server.person("ada", &["parents"]);
    for (parent, name) in [("", "Plans"), ("Plans", "Old"), ("", "Archive")] {
        let new = NewFolder { parent: parent.into(), name: name.into() };
        let _: Entry = ada.post(&paths::folders("family"), &new).await.unwrap();
    }
    let id = ada.start("family", "Plans/Old", "Plan").await.id.unwrap();
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    desk.write("Before. ");
    settle([&mut desk]).await;

    let _: Entry =
        ada.post(&paths::rename_folder("family", "Plans"), &Rename { name: "Schemes".into() }).await.unwrap();
    let there = Move { space: "family".into(), folder: "Archive".into() };
    let _: Entry = ada.post(&paths::move_folder("family", "Schemes"), &there).await.unwrap();
    desk.write("After. ");
    settle([&mut desk]).await;
    assert_eq!(desk.line.link(), Link::Live(Role::Editor), "the session went on");
    let text = on_file(&ada, &id).await;
    assert!(text.contains("Before.") && text.contains("After."), "{text}");
    assert_eq!(server.scratch.names("family"), ["Archive"], "nothing is written where the folder was");
    assert_eq!(server.scratch.names("family/Archive/Schemes/Old"), ["Plan.let"]);

    desk.write("Kept all the same. ");
    settle([&mut desk]).await;
    ada.post::<()>(&paths::trash_folder("family", "Archive"), &()).await.unwrap();
    settle([&mut desk]).await;
    assert_eq!(desk.line.link(), Link::Refused(Refusal::Gone));
    let thrown = server.scratch.0.join("family/.letters-trash/Archive/Schemes/Old/Plan.let");
    let thrown = texts(std::fs::read(thrown).expect("it is in the trash, in its folder"));
    assert!(thrown.join("\n").contains("Kept all the same."), "with what was written until then");
    assert_eq!(server.scratch.names("family"), [".letters-trash"], "and nothing is written where it was");
}

#[tokio::test]
async fn a_document_that_is_thrown_away_ends_its_sessions() {
    let (server, ada, id) = shared("thrown").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    desk.write("Kept all the same. ");
    settle([&mut desk]).await;

    ada.post::<()>(&paths::trash(&id), &()).await.unwrap();
    settle([&mut desk]).await;

    assert_eq!(desk.line.link(), Link::Refused(Refusal::Gone));
    let thrown = std::fs::read(server.scratch.0.join("family/.letters-trash/Plan.let")).expect("it is in the trash");
    assert!(texts(thrown).join("\n").contains("Kept all the same."), "with what was written until then");
}

#[tokio::test]
async fn signing_out_ends_the_sessions_of_that_sign_in_alone() {
    let (server, ada, id) = shared("signed-out").await;
    let ben = server.person("ben", &["family"]);
    let mut a = Desk::open(&server, &ada, &id).await.unwrap();
    let mut b = Desk::open(&server, &ben, &id).await.unwrap();
    settle([&mut a, &mut b]).await;

    ada.post::<()>(paths::SIGN_OUT, &()).await.unwrap();
    settle([&mut a, &mut b]).await;

    assert_eq!(a.line.link(), Link::Refused(Refusal::SignedOut));
    assert_eq!(b.line.link(), Link::Live(Role::Editor));
}

#[tokio::test]
async fn a_picture_is_handed_over_ahead_of_the_edit_that_names_it() {
    let (server, ada, id) = shared("picture").await;
    let guest = server.person("guest", &["friends"]);
    let name = named(PNG);
    let put = async |who: &Client, name: &str, bytes: &[u8]| {
        who.send(Method::PUT, &paths::asset(&id, name), "image/png", bytes.to_vec()).await.status
    };
    let huge = vec![0; letters_api::Limits::default().asset as usize + 1];
    let font: &[u8] = include_bytes!("../../../crates/letters-math/fonts/KaTeX_AMS-Regular.ttf");
    let ttf = |bytes: &[u8]| named(bytes).replace(".png", ".ttf");
    let cases: [(&Client, &str, &[u8], StatusCode, &str); 7] = [
        (&ada, &ttf(font), font, StatusCode::NO_CONTENT, "a font file a writer chose"),
        (&ada, &ttf(b"plain text"), b"plain text", StatusCode::BAD_REQUEST, "no font under a font's name"),
        (&ada, &named(font), font, StatusCode::BAD_REQUEST, "a font under a picture's name"),
        (&guest, &name, PNG, StatusCode::FORBIDDEN, "a reader"),
        (&ada, &named(b"another"), PNG, StatusCode::BAD_REQUEST, "under another picture's name"),
        (&ada, &named(b"plain text"), b"plain text", StatusCode::BAD_REQUEST, "no picture"),
        (&ada, &named(&huge), &huge, StatusCode::PAYLOAD_TOO_LARGE, "more than the server takes"),
    ];
    for (who, name, bytes, expected, what) in cases {
        assert_eq!(put(who, name, bytes).await, expected, "{what}");
    }

    assert_eq!(put(&ada, &name, PNG).await, StatusCode::NO_CONTENT);
    let fetched = guest.send(Method::GET, &paths::asset(&id, &name), "", Vec::new()).await;
    assert_eq!((fetched.status, fetched.body.as_slice()), (StatusCode::OK, PNG), "the others can fetch it at once");

    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    let figure = BlockKind::Figure {
        asset: Some(format!("assets/{name}")),
        src: None,
        alt: "A chart".into(),
        width: 320.0,
        height: 200.0,
        numbered: false,
    };
    desk.edit([Op::InsertBlock { parent: None, index: 1, block: Block::new("f", figure) }]);
    settle([&mut desk]).await;
    desk.leave().await;

    assert_eq!(ada.get::<Vec<String>>(&paths::assets(&id)).await.unwrap(), std::slice::from_ref(&name));
    let file = ada.send(Method::GET, &paths::file(&id), "", Vec::new()).await.body;
    let kept = Archive::open(Cursor::new(file)).unwrap().read(&format!("assets/{name}")).unwrap();
    assert_eq!(kept.as_deref(), Some(PNG), "the file holds it once the document names it");
    assert_eq!(put(&ada, &name, PNG).await, StatusCode::NO_CONTENT, "handing it over again is no fault");
}

#[tokio::test]
async fn a_room_holds_only_so_many_pictures_that_no_edit_names() {
    // Room for two of the three pictures at once.
    let pictures = [b"one", b"two", b"six"].map(|more| [PNG, more.as_slice()].concat());
    let server = Server::holding("pictures-waiting", 2 * pictures[0].len());
    let ada = server.person("ada", &["family"]);
    let id = ada.start("family", "", "Plan").await.id.expect("a document has an id");
    let put = async |bytes: &[u8]| {
        ada.send(Method::PUT, &paths::asset(&id, &named(bytes)), "image/png", bytes.to_vec()).await.status
    };
    let steps = [
        (0, StatusCode::NO_CONTENT, "the first"),
        (1, StatusCode::NO_CONTENT, "the second"),
        (2, StatusCode::PAYLOAD_TOO_LARGE, "one more than the room holds"),
        (1, StatusCode::NO_CONTENT, "one it holds already, which is counted once"),
    ];
    for (nth, expected, what) in steps {
        assert_eq!(put(&pictures[nth]).await, expected, "{what}");
    }

    // An edit names the first: it is the document's from then on, and makes room for the third.
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    let figure = BlockKind::Figure {
        asset: Some(format!("assets/{}", named(&pictures[0]))),
        src: None,
        alt: "A chart".into(),
        width: 320.0,
        height: 200.0,
        numbered: false,
    };
    desk.edit([Op::InsertBlock { parent: None, index: 1, block: Block::new("f", figure) }]);
    settle([&mut desk]).await;
    assert_eq!(put(&pictures[2]).await, StatusCode::NO_CONTENT, "a picture the document shows waits no more");
    desk.leave().await;
}

#[tokio::test]
async fn a_device_hands_its_whole_file_over_and_nothing_is_replaced() {
    let (server, ada, id) = shared("handed-over").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    // A device wrote on its own copy of the file while it was away, and someone else wrote here.
    let theirs = written_away(&ada, &id).await;
    desk.write("Written here. ");
    settle([&mut desk]).await;

    let put = async |who: &Client, file: &[u8]| {
        who.send(Method::PUT, &paths::file(&id), MIMETYPE, file.to_vec()).await.status
    };
    let guest = server.person("guest", &["friends"]);
    let other = ada.start("family", "", "Other").await.id.unwrap();
    let other = ada.send(Method::GET, &paths::file(&other), "", Vec::new()).await.body;
    let cases: [(&Client, &[u8], StatusCode, &str); 3] = [
        (&guest, &theirs, StatusCode::FORBIDDEN, "a reader"),
        (&ada, &other, StatusCode::BAD_REQUEST, "another document"),
        (&ada, b"no document at all", StatusCode::BAD_REQUEST, "no document"),
    ];
    for (who, file, expected, what) in cases {
        assert_eq!(put(who, file).await, expected, "{what}");
    }
    for _ in 0..2 {
        assert_eq!(put(&ada, &theirs).await, StatusCode::NO_CONTENT, "handing it over twice is no fault");
    }
    settle([&mut desk]).await;

    let text = desk.texts().join("\n");
    assert!(text.contains("Written away.") && text.contains("Written here."), "whoever has it open is told: {text}");
    assert_eq!(on_file(&ada, &id).await, text);
}

/// A copy of the document `id` that a device wrote "Written away." on, as a file.
async fn written_away(who: &Client, id: &str) -> Vec<u8> {
    let was = who.send(Method::GET, &paths::file(id), "", Vec::new()).await.body;
    let mut away = WorkingCopy::open(&mut Archive::open(Cursor::new(was)).unwrap(), ReplicaId::from(9)).unwrap();
    let first = away.model().doc().blocks[0].id.clone();
    away.apply([Op::InsertText { at: Pos::new(first, 0), text: "Written away. ".into() }]).unwrap();
    letters_server::library::packed(&away).expect("the copy is a file")
}

/// Who the server takes `who` for.
fn signed(server: &Server, who: &Client) -> Signed {
    let mut headers = HeaderMap::new();
    let token = who.token.as_deref().expect("the person is signed in");
    headers.insert(AUTHORIZATION, format!("Bearer {token}").parse().unwrap());
    Signed::read(&server.app, &Method::PUT, &headers).expect("the sign-in holds")
}

/// A copy is read before its document is held, and a long history takes long enough to read for the
/// document to go elsewhere meanwhile.
#[tokio::test]
async fn a_copy_whose_document_left_its_place_while_it_was_read_is_merged_nowhere() {
    // What becomes of the document between the read and the merge, with a room open where it was or not.
    for meanwhile in ["renamed", "thrown away", "replaced"] {
        for open in [false, true] {
            let what = format!("{meanwhile}, a room open: {open}");
            let (server, ada, id) = shared(&format!("left-{}-{open}", meanwhile.replace(' ', "-"))).await;
            let mut desks = Vec::new();
            if open {
                desks.push(Desk::open(&server, &ada, &id).await.unwrap());
            }
            let theirs = written_away(&ada, &id).await;
            let found = server.app.locate(&signed(&server, &ada), &id).unwrap();
            let mut copy = Archive::open(Cursor::new(theirs.clone())).unwrap();
            let read = Reading::of(&mut copy, ReplicaId::from(10)).unwrap();

            match meanwhile {
                "thrown away" => ada.post::<()>(&paths::trash(&id), &()).await.unwrap(),
                _ => drop(ada.post::<Entry>(&paths::rename(&id), &Rename { name: "Scheme".into() }).await.unwrap()),
            }
            // Another document where this one was, which the copy is not of.
            let mut other = None;
            if meanwhile == "replaced" {
                let started = ada.start("family", "", "Plan").await.id.unwrap();
                if open {
                    desks.push(Desk::open(&server, &ada, &started).await.unwrap());
                }
                other = Some(started);
            }
            let before = server.scratch.names("family");

            let merged = server.app.merge_read(&found, &id, read, None);
            assert_eq!(merged.err().map(|refusal| refusal.code()), Some(Code::Stale), "{what}");
            assert_eq!(server.scratch.names("family"), before, "{what}: nothing is written where it was");
            let there = [(meanwhile != "thrown away").then_some(&id), other.as_ref()];
            for document in there.into_iter().flatten() {
                assert!(!on_file(&ada, document).await.contains("Written away."), "{what}");
            }

            // Asked again, the copy finds its document where it is now.
            let again = ada.send(Method::PUT, &paths::file(&id), MIMETYPE, theirs).await.status;
            match meanwhile {
                "thrown away" => assert_eq!(again, StatusCode::NOT_FOUND, "{what}"),
                _ => {
                    assert_eq!(again, StatusCode::NO_CONTENT, "{what}");
                    assert!(on_file(&ada, &id).await.contains("Written away."), "{what}");
                }
            }
        }
    }
}

#[tokio::test]
async fn a_file_whose_history_would_harm_is_never_merged_and_opens_without_it() {
    let (server, ada, id) = shared("harmful").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    desk.write("Kept. ");
    settle([&mut desk]).await;
    // A file as a stranger writes it: every hash sound, and a history that Loro panics on.
    let harmful = |file: Vec<u8>| {
        let mut package = Archive::open(Cursor::new(file)).unwrap().package().unwrap();
        package.entries.insert(OPLOG.into(), HARMFUL.to_vec());
        let mut bytes = Cursor::new(Vec::new());
        letters_format::write(&mut bytes, &package).unwrap();
        bytes.into_inner()
    };

    // Handed over to be merged into the document, it is refused, and the document is as it was.
    let was = ada.send(Method::GET, &paths::file(&id), "", Vec::new()).await.body;
    let handed = ada.send(Method::PUT, &paths::file(&id), MIMETYPE, harmful(was)).await;
    assert_eq!(handed.status, StatusCode::BAD_REQUEST);
    settle([&mut desk]).await;
    assert!(on_file(&ada, &id).await.contains("Kept."));
    assert_eq!(desk.line.link(), Link::Live(Role::Editor), "its room goes on");

    // Left in the folder by another writer, it is listed like any file, and opens with its text.
    let other = ada.start("family", "", "Other").await.id.unwrap();
    let file = ada.send(Method::GET, &paths::file(&other), "", Vec::new()).await.body;
    std::fs::write(server.scratch.0.join("family/Other.let"), harmful(file)).unwrap();
    let listing: Listing = ada.get(&paths::entries("family", "")).await.expect("the folder lists");
    assert_eq!(listing.entries.len(), 2);
    let mut opened = Desk::open(&server, &ada, &other).await.unwrap();
    settle([&mut opened]).await;
    opened.write("Written after. ");
    settle([&mut opened]).await;
    assert!(on_file(&ada, &other).await.contains("Written after."), "its history starts over");
}

#[tokio::test]
async fn a_file_of_the_size_and_time_the_server_knows_with_another_history_is_checked_again() {
    let (server, ada, _) = shared("swapped").await;
    let other = ada.start("family", "", "Other").await.id.unwrap();
    let path = server.scratch.0.join("family/Other.let");
    let sound = Archive::open(Cursor::new(std::fs::read(&path).unwrap())).unwrap().package().unwrap();
    let mut harmful = sound.clone();
    harmful.entries.insert(OPLOG.into(), HARMFUL.to_vec());
    let len = HARMFUL.len() + 8 * 1024;

    // The file table reads the file, checks its history, and from then on knows it to be sound.
    std::fs::write(&path, padded(&sound, len)).unwrap();
    let listing: Listing = ada.get(&paths::entries("family", "")).await.expect("the folder lists");
    assert_eq!(listing.entries.len(), 2);
    // Another writer leaves a file that looks the same from outside, with a history Loro panics on.
    let stamp = std::fs::metadata(&path).unwrap();
    std::fs::write(&path, padded(&harmful, len)).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(stamp.modified().unwrap()).unwrap();
    let swapped = std::fs::metadata(&path).unwrap();
    assert_eq!((swapped.len(), swapped.modified().unwrap()), (stamp.len(), stamp.modified().unwrap()));

    // The history is another all the same, so it is checked before the room loads it, and starts over.
    let mut opened = Desk::open(&server, &ada, &other).await.unwrap();
    settle([&mut opened]).await;
    opened.write("Written after. ");
    settle([&mut opened]).await;
    assert!(on_file(&ada, &other).await.contains("Written after."));
}

#[tokio::test]
async fn a_conflict_copy_is_merged_when_an_editor_asks_and_then_thrown_away() {
    let (server, ada, id) = shared("merge-conflicts").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    // A sync tool leaves what another machine wrote beside the document, and someone writes here.
    let was = ada.send(Method::GET, &paths::file(&id), "", Vec::new()).await.body;
    let mut away = WorkingCopy::open(&mut Archive::open(Cursor::new(was)).unwrap(), ReplicaId::from(9)).unwrap();
    let first = away.model().doc().blocks[0].id.clone();
    away.apply([Op::InsertText { at: Pos::new(first, 0), text: "Written away. ".into() }]).unwrap();
    let copy = "Plan (conflicted copy 2026-11-15)";
    let beside = server.scratch.0.join("family").join(format!("{copy}.let"));
    std::fs::write(beside, letters_server::library::packed(&away).unwrap()).unwrap();
    desk.write("Written here. ");
    settle([&mut desk]).await;

    let merge = async |who: &Client| who.post::<Vec<String>>(&paths::merge_conflicts(&id), &()).await;
    let guest = server.person("guest", &["friends"]);
    assert_eq!(merge(&guest).await.expect_err("a reader merges nothing").code, Code::Forbidden);
    assert!(!on_file(&ada, &id).await.contains("Written away."), "nothing is merged before an editor asks");

    assert_eq!(merge(&ada).await.unwrap(), [copy]);
    settle([&mut desk]).await;
    let text = desk.texts().join("\n");
    assert!(text.contains("Written away.") && text.contains("Written here."), "whoever has it open is told: {text}");
    assert_eq!(on_file(&ada, &id).await, text);
    assert_eq!(server.scratch.names("family/.letters-trash"), [format!("{copy}.let")], "the copy can be put back");
    assert_eq!(merge(&ada).await.unwrap(), [""; 0], "with no copy left there is nothing to merge");
}

#[tokio::test]
async fn a_room_that_fails_is_closed_alone_and_its_document_opens_with_what_was_kept() {
    let (server, ada, id) = shared("failed").await;
    let other = ada.start("family", "", "Other").await.id.expect("a document has an id");
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    let mut beside = Desk::open(&server, &ada, &other).await.unwrap();
    settle([&mut desk, &mut beside]).await;
    let kept = desk.write("Kept through it. ");
    settle([&mut desk, &mut beside]).await;
    assert!(desk.holds(kept), "the server said it keeps this");

    desk.fault().await;
    settle([&mut desk, &mut beside]).await;

    assert!(!matches!(desk.line.link(), Link::Live(_)), "its devices are let go: {:?}", desk.line.link());
    assert!(!matches!(desk.line.link(), Link::Refused(_)), "to come back: {:?}", desk.line.link());
    assert_eq!(beside.line.link(), Link::Live(Role::Editor), "and nobody else's are");
    let mut again = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut again]).await;
    assert!(again.texts().join("\n").contains("Kept through it."), "the next room has what the last was told");
    again.write("And written on. ");
    settle([&mut again, &mut beside]).await;
    again.leave().await;
    assert!(on_file(&ada, &id).await.contains("And written on."), "and is saved as any other");
}

#[tokio::test(start_paused = true)]
async fn a_file_moved_behind_the_servers_back_is_not_written_again_where_it_was() {
    let (server, ada, id) = shared("moved-away").await;
    let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut desk]).await;
    desk.write("Written on the way. ");
    settle([&mut desk]).await;

    // A sync tool brings a rename that was made on another machine.
    let family = server.scratch.0.join("family");
    std::fs::rename(family.join("Plan.let"), family.join("Elsewhere.let")).unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    settle([&mut desk]).await;

    assert_eq!(desk.line.link(), Link::Refused(Refusal::Gone));
    assert_eq!(server.scratch.names("family"), ["Elsewhere.let"]);
    // What the server was told to keep is in the document for whoever opens it where it is now.
    let mut again = Desk::open(&server, &ada, &id).await.unwrap();
    settle([&mut again]).await;
    assert!(again.texts().join("\n").contains("Written on the way."));
}

#[test]
fn what_a_run_was_told_to_keep_reaches_the_file_at_the_next_start() {
    let run = || tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let first = run();
    let (server, id, desk) = first.block_on(async {
        let (server, ada, id) = shared("recovered").await;
        let mut desk = Desk::open(&server, &ada, &id).await.unwrap();
        settle([&mut desk]).await;
        let written = desk.write("Told and kept. ");
        settle([&mut desk]).await;
        assert!(desk.holds(written), "the server said it keeps this");
        (server, id, desk)
    });
    // The server stops with no time to save: its tasks end where they are, and nobody leaves.
    drop(first);
    drop(desk);

    run().block_on(async {
        let server = server.restarted();
        let app = server.app.clone();
        tokio::task::spawn_blocking(move || app.rooms.recover(&app)).await.unwrap();
        let ada = server.person("ada", &["family"]);
        assert!(on_file(&ada, &id).await.contains("Told and kept."));
    });
}
