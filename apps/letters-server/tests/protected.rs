//! Documents protected with a password, as the server keeps them: what it says of one that is locked,
//! who it opens one for, and that what it writes of one is sealed.

mod common;

use std::io::Cursor;
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use axum::http::Method;
use common::{Client, Server};
use letters_api::{Code, Entry, Export, KEY_HEADER, Listing, Opened, Protect, Unlock, paths};
use letters_format::{Archive, Cost, Lock, Protection, RANDOM};
use letters_model::{Extent, Model, Op, Pos, ReplicaId};
use letters_sync::{ClientMessage, Hello, PROTOCOL, Refusal, ServerMessage, Welcome};
use tungstenite::client::IntoClientRequest;
use tungstenite::http::header::AUTHORIZATION;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

const PASSWORD: &[u8] = b"scaffold lantern goose";
const TYPED: &str = "The roofer comes on Tuesday.";

/// A server where Ada has "Plan" in the family's space, protected with [`PASSWORD`] as another writer
/// of the folder left it: the server, Ada, and the document's id.
async fn protected(name: &str) -> (Server, Client, String) {
    let server = Server::new(name);
    let ada = server.person("ada", &["family"]);
    let id = ada.start("family", "", "Plan").await.id.unwrap();
    let path = server.scratch.0.join("family/Plan.let");
    let package = Archive::open(Cursor::new(std::fs::read(&path).unwrap())).unwrap().package().unwrap();
    let mut sealed = Cursor::new(Vec::new());
    letters_format::write_locked(&mut sealed, &package, Some(&lock(PASSWORD))).unwrap();
    std::fs::write(&path, sealed.into_inner()).unwrap();
    (server, ada, id)
}

/// A lock a device makes for `password`, at a cost a test can pay.
fn lock(password: &[u8]) -> Lock {
    let cheap = Cost { memory_kib: 64, passes: 1, lanes: 1 };
    Lock::new(password, cheap, &[password[0]; RANDOM]).unwrap()
}

fn hex(lock: &Lock) -> String {
    lock.key().with(|key| key.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// What a device sends to give a document the password of `lock`.
fn protect(lock: &Lock) -> Protect {
    Protect { key: hex(lock), protection: lock.protection().to_json() }
}

/// How the file of "Plan" in the family's space says it is opened.
fn said(server: &Server) -> Option<Protection> {
    let file = std::fs::read(server.scratch.0.join("family/Plan.let")).unwrap();
    letters_format::peek(Cursor::new(&file)).unwrap().protection
}

/// The key a device derives from what the server says of the document's protection and a password.
fn key(opened: &Opened, password: &[u8]) -> Option<Unlock> {
    let protection = Protection::from_json(opened.protection.as_ref()?).unwrap();
    let lock = Lock::open(&protection, password).ok()?;
    Some(Unlock { key: lock.key().with(|key| key.iter().map(|byte| format!("{byte:02x}")).collect()) })
}

/// Hands over the key for `password` as `who`.
async fn unlock(who: &Client, id: &str, password: &[u8]) -> Result<(), letters_api::Error> {
    let opened: Opened = who.get(&paths::document(id)).await.unwrap();
    who.post(&paths::unlock(id), &key(&opened, password).expect("the password opens a slot")).await
}

/// Asks for the document's socket as `who` and says hello. `Err` with the status of a refusal.
fn joined(at: SocketAddr, id: &str, who: &Client) -> Result<(Socket, Welcome), u16> {
    let mut request = format!("ws://{at}{}", paths::socket(id)).into_client_request().unwrap();
    let bearer = format!("Bearer {}", who.token.as_deref().unwrap());
    request.headers_mut().insert(AUTHORIZATION, bearer.parse().unwrap());
    let mut socket = match tungstenite::connect(request) {
        Ok((socket, _)) => socket,
        Err(Error::Http(refused)) => return Err(refused.status().as_u16()),
        Err(error) => panic!("the server did not answer: {error}"),
    };
    if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
        stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    }
    let hello = Hello { protocol: PROTOCOL, document: String::new(), extent: Extent::default(), revision: None };
    socket.send(Message::Binary(ClientMessage::Hello(hello).encode().into())).unwrap();
    match heard(&mut socket) {
        Some(ServerMessage::Welcome(welcome)) => Ok((socket, welcome)),
        other => panic!("the server answers a hello: {other:?}"),
    }
}

fn heard(socket: &mut Socket) -> Option<ServerMessage> {
    loop {
        match socket.read().expect("the server says something in time") {
            Message::Binary(frame) => return Some(ServerMessage::decode(&frame).unwrap().expect("a known message")),
            Message::Close(_) => return None,
            _ => {}
        }
    }
}

/// Whether any file under `folder` holds `text` in the clear.
fn holds(folder: &Path, text: &str) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else { return false };
    entries.flatten().any(|entry| match entry.path() {
        path if path.is_dir() => holds(&path, text),
        path => std::fs::read(path).is_ok_and(|bytes| bytes.windows(text.len()).any(|part| part == text.as_bytes())),
    })
}

/// Types [`TYPED`] at the start of the document over `socket`, and waits until the server holds it.
fn write(socket: &mut Socket, welcome: &Welcome) {
    let mut model = Model::load(&welcome.updates, ReplicaId::from(7)).unwrap();
    let (before, first) = (model.extent(), model.doc().blocks[0].id.clone());
    model.apply([Op::InsertText { at: Pos::new(first, 0), text: TYPED.into() }]).unwrap();
    let edits = ClientMessage::Edits { seq: 1, updates: model.updates_for(&before) };
    socket.send(Message::Binary(edits.encode().into())).unwrap();
    assert_eq!(heard(socket), Some(ServerMessage::Held { seq: 1 }));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_locked_document_is_listed_and_says_nothing_of_what_it_holds() {
    let (server, ada, id) = protected("protected-locked").await;
    let at = server.listen().await;

    let listing: Listing = ada.get(&paths::entries("family", "")).await.unwrap();
    let row = listing.entries.iter().find(|entry| entry.id.as_deref() == Some(&id)).expect("it is listed");
    assert!(row.protected && row.tags.is_empty() && row.contributors.is_empty(), "{row:?}");

    let opened: Opened = ada.get(&paths::document(&id)).await.unwrap();
    assert!(opened.locked && opened.protection.is_some(), "a device is told to ask for the password");

    // Everything that would read the document is refused, in a way a device can tell from other faults.
    let refused = [paths::assets(&id), paths::export(&id, Export::Markdown)];
    for path in refused {
        let answer = ada.get::<serde_json::Value>(&path).await;
        assert_eq!(answer.map_err(|error| error.code), Err(Code::Locked), "{path}");
    }
    assert_eq!(joined(at, &id, &ada).map(drop), Err(Code::Locked.status()), "the socket");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_document_opens_for_the_sign_in_that_handed_over_its_key() {
    let (server, ada, id) = protected("protected-unlock").await;
    let ben = server.person("ben", &["family"]);
    let at = server.listen().await;

    // A wrong password opens no slot on the device, so only a key that was made up gets this far.
    let wrong = ada.post::<()>(&paths::unlock(&id), &Unlock { key: "5a".repeat(32) }).await;
    assert_eq!(wrong.map_err(|error| error.code), Err(Code::Forbidden), "a key that opens nothing is not kept");
    let malformed = ada.post::<()>(&paths::unlock(&id), &Unlock { key: "not a key".into() }).await;
    assert_eq!(malformed.map_err(|error| error.code), Err(Code::Invalid));
    assert_eq!(joined(at, &id, &ada).map(drop), Err(Code::Locked.status()));

    unlock(&ada, &id, PASSWORD).await.expect("the right password's key is taken");
    let opened: Opened = ada.get(&paths::document(&id)).await.unwrap();
    assert!(!opened.locked);
    let markdown = ada.send(Method::GET, &paths::export(&id, Export::Markdown), "", Vec::new()).await;
    assert!(markdown.status.is_success(), "{}", markdown.text());
    let (socket, welcome) = joined(at, &id, &ada).expect("the socket opens");
    assert_eq!(welcome.document, id);

    // Ben reaches the same document and has typed no password: the open room does not let him in.
    assert_eq!(joined(at, &id, &ben).map(drop), Err(Code::Locked.status()));
    let export = ben.get::<serde_json::Value>(&paths::export(&id, Export::Markdown)).await;
    assert_eq!(export.map_err(|error| error.code), Err(Code::Locked));
    unlock(&ben, &id, PASSWORD).await.unwrap();
    assert!(joined(at, &id, &ben).is_ok(), "until he does");
    drop(socket);

    // A key is forgotten when its sign-in asks, or ends.
    let forgotten = ada.send(Method::DELETE, &paths::unlock(&id), "", Vec::new()).await;
    assert!(forgotten.status.is_success());
    assert_eq!(joined(at, &id, &ada).map(drop), Err(Code::Locked.status()));
    ben.post::<()>(paths::SIGN_OUT, &()).await.unwrap();
    let again = server.person("ben", &["family"]);
    assert_eq!(joined(at, &id, &again).map(drop), Err(Code::Locked.status()), "a new sign-in types it again");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_server_writes_of_a_protected_document_is_sealed() {
    // A plain document beside it shows that the look would find the words were they in the clear.
    for sealed in [true, false] {
        let name = format!("protected-sealed-{sealed}");
        let (server, ada, id) = match sealed {
            true => protected(&name).await,
            false => {
                let server = Server::new(&name);
                let ada = server.person("ada", &["family"]);
                let id = ada.start("family", "", "Plan").await.id.unwrap();
                (server, ada, id)
            }
        };
        if sealed {
            unlock(&ada, &id, PASSWORD).await.unwrap();
        }
        let (at, stop, served) = server.serving().await;
        let (mut socket, welcome) = joined(at, &id, &ada).unwrap();
        write(&mut socket, &welcome);

        // The journal holds the edit before any save does.
        assert_eq!(holds(&server.scratch.0.join("state"), TYPED), !sealed, "the journal, sealed: {sealed}");
        stop.send(()).unwrap();
        let ended = tokio::time::timeout(Duration::from_secs(20), served).await;
        assert!(matches!(ended, Ok(Ok(Ok(())))), "{ended:?}");
        assert_eq!(holds(&server.scratch.0, TYPED), !sealed, "the file and all beside it, sealed: {sealed}");

        // The file still opens with the password, and holds what was typed.
        let file = std::fs::read(server.scratch.0.join("family/Plan.let")).unwrap();
        let peek = letters_format::peek(Cursor::new(&file)).unwrap();
        assert_eq!(peek.protection.is_some(), sealed);
        let key = peek.protection.map(|protection| Lock::open(&protection, PASSWORD).unwrap());
        let mut archive = Archive::open_with(Cursor::new(&file), key.as_ref().map(Lock::key)).unwrap();
        let text: Vec<String> = archive.document().unwrap().walk().map(letters_model::Block::plain_text).collect();
        assert!(text.join("\n").contains(TYPED), "sealed: {sealed}: {text:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_stopped_server_left_unsaved_waits_for_the_key() {
    let (server, ada, id) = protected("protected-journal").await;
    unlock(&ada, &id, PASSWORD).await.unwrap();
    let (mut socket, welcome) = joined(server.listen().await, &id, &ada).unwrap();
    write(&mut socket, &welcome);

    // The server ends without a save, and starts with no key in memory.
    let server = server.restarted();
    server.app.rooms.recover(&server.app);
    let ada = server.person("ada", &["family"]);
    assert_eq!(joined(server.listen().await, &id, &ada).map(drop), Err(Code::Locked.status()));
    unlock(&ada, &id, PASSWORD).await.unwrap();
    let (_socket, welcome) = joined(server.listen().await, &id, &ada).unwrap();
    let model = Model::load(&welcome.updates, ReplicaId::from(8)).unwrap();
    let text: Vec<String> = model.doc().walk().map(letters_model::Block::plain_text).collect();
    assert!(text.join("\n").contains(TYPED), "what was typed before the stop comes back: {text:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_protected_file_a_device_hands_over_stays_protected_and_opens_for_that_sign_in() {
    let (server, ada, id) = protected("protected-handed").await;
    let ben = server.person("ben", &["family"]);
    let file = std::fs::read(server.scratch.0.join("family/Plan.let")).unwrap();
    let key = key(&ada.get(&paths::document(&id)).await.unwrap(), PASSWORD).unwrap().key;
    let path = paths::keep_document("family", "", "Handed");
    let hand = |said: Vec<(&'static str, String)>| {
        let (ada, path, file) = (ada.clone(), path.clone(), file.clone());
        async move {
            let said: Vec<(&str, &str)> = said.iter().map(|(name, value)| (*name, value.as_str())).collect();
            ada.send_with(Method::POST, &path, letters_format::MIMETYPE, file, &said).await
        }
    };

    let refused = [
        ("no key", vec![], Code::Locked),
        ("a key that opens nothing", vec![(KEY_HEADER, "5a".repeat(32))], Code::Forbidden),
        ("no key at all", vec![(KEY_HEADER, "not a key".to_owned())], Code::Invalid),
    ];
    for (what, said, code) in refused {
        let answer = hand(said).await;
        assert_eq!(answer.status.as_u16(), code.status(), "{what}: {}", answer.text());
    }
    assert!(
        !server.scratch.names("family").iter().any(|name| name.starts_with("Handed")),
        "a refused file is not kept"
    );

    let kept = hand(vec![(KEY_HEADER, key)]).await;
    assert!(kept.status.is_success(), "{}", kept.text());
    let kept = kept.json::<Entry>().id.unwrap();
    assert_ne!(kept, id, "it is a document of its own");
    let on_disk = std::fs::read(server.scratch.0.join("family/Handed.let")).unwrap();
    assert!(letters_format::peek(Cursor::new(&on_disk)).unwrap().protection.is_some(), "it is kept sealed");

    // Whoever handed it over has it open, and nobody else has.
    let at = server.listen().await;
    assert!(joined(at, &kept, &ada).is_ok());
    assert_eq!(joined(at, &kept, &ben).map(drop), Err(Code::Locked.status()));
    unlock(&ben, &kept, PASSWORD).await.expect("the password it had opens it here");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_password_of_a_document_is_set_changed_and_removed() {
    let server = Server::new("protected-set");
    let (ada, ben) = (server.person("ada", &["family"]), server.person("ben", &["family"]));
    let id = ada.start("family", "", "Plan").await.id.unwrap();
    let at = server.listen().await;
    let (mut hers, welcome) = joined(at, &id, &ada).unwrap();
    write(&mut hers, &welcome);
    let path = paths::protection(&id);
    const LATER: &[u8] = b"harbour velvet thirteen";

    // Each password in turn: Ben is sent away as it is set, and comes back once he has typed it.
    for password in [PASSWORD, LATER] {
        let (mut his, _) = joined(at, &id, &ben).expect("Ben has the document open");
        let lock = lock(password);
        ada.post::<()>(&path, &protect(&lock)).await.expect("who edits its space sets a password");
        assert_eq!(said(&server).as_ref(), Some(lock.protection()), "the file is sealed under it at once");
        assert!(!holds(&server.scratch.0, TYPED), "and nothing of it is left in the clear");
        assert_eq!(heard(&mut his), Some(ServerMessage::Goodbye { why: Refusal::AccessChanged }));
        assert_eq!(joined(at, &id, &ben).map(drop), Err(Code::Locked.status()));

        // Who has not typed the password the document has now says nothing about its next one.
        let theirs = ben.post::<()>(&path, &protect(&lock)).await;
        assert_eq!(theirs.map_err(|error| error.code), Err(Code::Locked));
        let off = ben.send(Method::DELETE, &path, "", Vec::new()).await;
        assert_eq!(off.status.as_u16(), Code::Locked.status());
        assert_eq!(said(&server).as_ref(), Some(lock.protection()));

        unlock(&ben, &id, password).await.expect("the new password opens it");
        let export = ada.send(Method::GET, &paths::export(&id, Export::Markdown), "", Vec::new()).await;
        assert!(export.text().contains(TYPED), "Ada reads on without typing it again: {}", export.text());
    }

    let malformed = Protect { key: hex(&lock(LATER)), protection: serde_json::json!({ "slots": 3 }) };
    let answer = ada.post::<()>(&path, &malformed).await;
    assert_eq!(answer.map_err(|error| error.code), Err(Code::Invalid));

    let off = ada.send(Method::DELETE, &path, "", Vec::new()).await;
    assert!(off.status.is_success(), "{}", off.text());
    assert_eq!(said(&server), None, "the file is written plain");
    let carol = server.person("carol", &["family"]);
    let (_, welcome) = joined(at, &id, &carol).expect("it opens with no password");
    let model = Model::load(&welcome.updates, ReplicaId::from(9)).unwrap();
    let text: Vec<String> = model.doc().walk().map(letters_model::Block::plain_text).collect();
    assert!(text.join("\n").contains(TYPED), "with all that was written: {text:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn someone_a_share_led_to_a_document_gives_it_no_password() {
    let (server, _ada, ben, id) = common::planned("protected-owner").await;
    let answer = ben.post::<()>(&paths::protection(&id), &protect(&lock(PASSWORD))).await;
    assert_eq!(answer.map_err(|error| error.code), Err(Code::Forbidden), "Ben edits it, and it is Ada's");
    let file = std::fs::read(server.scratch.0.join("home/ada/Plan.let")).ok();
    assert!(file.is_none_or(|file| letters_format::peek(Cursor::new(&file)).unwrap().protection.is_none()));
}
