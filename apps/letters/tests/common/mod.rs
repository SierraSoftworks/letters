//! A document open for writing, as a window holds it.

// Each test file uses its own part of this.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use letters::files::{self, Home, Opened, Working};
use letters::platform;
use letters_format::{Saved, WorkingCopy};
use letters_model::{Anchor, Document, Model, Note, NoteKind, Notes, ReplicaId, Run, Style};

/// The two halves of a document being written: the editor's model, and the copy saves are made from.
pub struct Writer {
    pub model: Model,
    pub copy: WorkingCopy,
}

/// Says where the app is, which a test is not: a stranger's history is tried by running it again.
pub fn app() {
    letters::strangers::run_with(env!("CARGO_BIN_EXE_letters"));
}

fn replica() -> ReplicaId {
    ReplicaId::new(&platform::block_id())
}

impl Writer {
    /// The writer of a new document.
    pub fn new(document: &Document, style: Style) -> Self {
        app();
        let model = Model::new(document.clone(), replica()).with_style(style.clone());
        Self { model, copy: files::new_copy(document.clone(), style) }
    }

    /// The writer of a document that was opened, once the rest of its file is read as it is after the first
    /// paint. Returns where its saves go too.
    pub fn of(opened: Opened) -> (Self, Home) {
        app();
        let replica = replica();
        // The editor's history starts from the style on screen, as a window's does.
        let mut model = Model::new(opened.document, replica).with_style(opened.style);
        let Working { copy, history, .. } = opened.rest.read(replica, None, |_| false).unwrap();
        if let Some(history) = history {
            model.attach(history);
        }
        (Self { model, copy }, opened.home.expect("an opened file is its home"))
    }

    /// Makes the document read as `document`, as typing would.
    pub fn write(&mut self, document: &Document) {
        self.model.rewrite(document.clone()).unwrap();
    }

    /// Writes `document` and saves it to `home`, as an autosave does. What the file held from another
    /// writer comes back into the model.
    pub fn save(&mut self, home: &Home, document: &Document) -> (Home, Saved) {
        self.write(document);
        self.copy.edit(&self.model.save()).unwrap();
        let saved = home.save(&mut self.copy).unwrap();
        self.model.merge(&self.copy.model().save()).unwrap();
        saved
    }
}

/// A comment on the start of a block.
pub fn comment(id: &str, block: &str, words: &str) -> Note {
    Note {
        id: id.into(),
        kind: NoteKind::Comment,
        anchor: Anchor::range(block, 0..3),
        author: "Ada".into(),
        created: "2026-11-15T04:00:00Z".into(),
        resolved: false,
        content: vec![Run::plain(words)],
        replies: Vec::new(),
        extra: Default::default(),
    }
}

/// The comments among some notes, by their ids.
pub fn comments(notes: &Notes) -> Vec<&str> {
    notes.notes.iter().map(|note| note.id.as_str()).collect()
}

/// A scratch folder that is removed when the test ends.
pub struct Scratch(pub std::path::PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("letters-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// The names of what a folder in it holds, which is nothing when the folder is not there.
    pub fn names(&self, folder: &str) -> Vec<String> {
        let entries = std::fs::read_dir(self.0.join(folder)).into_iter().flatten();
        let mut names: Vec<String> = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a server on this machine needs to answer over TLS as `localhost`, and the certificate it shows,
/// which nobody but a test trusts.
pub fn tls() -> (Arc<rustls::ServerConfig>, Vec<u8>) {
    let made = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()]).unwrap();
    let certificate = made.cert.der().to_vec();
    let key = rustls::pki_types::PrivateKeyDer::try_from(made.signing_key.serialize_der()).unwrap();
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![rustls::pki_types::CertificateDer::from(certificate.clone())], key)
        .unwrap();
    (std::sync::Arc::new(config), certificate)
}

/// One request, as the server heard it.
#[derive(Clone, Debug, Default)]
pub struct Asked {
    /// Such as `GET /api/v1/server`.
    pub line: String,
    /// The headers, each name in lower case.
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Asked {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }
}

/// What the server says back: a status line's end, headers and a body.
pub struct Answer(pub &'static str, pub &'static str, pub Vec<u8>);

/// Answers over HTTPS as `localhost` on this machine, until the test ends. Returns the port, the certificate
/// it shows, which nobody but a test trusts, and all it is asked.
pub fn serve(answer: impl FnMut(&Asked) -> Answer + Send + 'static) -> (u16, Vec<u8>, Arc<Mutex<Vec<Asked>>>) {
    let (config, certificate) = tls();
    let (port, asked) = listen(answer, move |socket| {
        let connection = rustls::ServerConnection::new(config.clone()).ok()?;
        Some(rustls::StreamOwned::new(connection, socket))
    });
    (port, certificate, asked)
}

/// The same in the clear, as a program on the author's own computer answers.
pub fn serve_plain(answer: impl FnMut(&Asked) -> Answer + Send + 'static) -> (u16, Arc<Mutex<Vec<Asked>>>) {
    listen(answer, Some)
}

fn listen<S: Read + Write>(
    mut answer: impl FnMut(&Asked) -> Answer + Send + 'static,
    speak: impl Fn(TcpStream) -> Option<S> + Send + 'static,
) -> (u16, Arc<Mutex<Vec<Asked>>>) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let heard = asked.clone();
    thread::spawn(move || {
        for socket in listener.incoming().flatten() {
            let Some(mut stream) = speak(socket) else { continue };
            // A client that does not believe the certificate asks nothing.
            let Some(request) = hear(&mut stream) else { continue };
            let Answer(status, headers, body) = answer(&request);
            heard.lock().unwrap().push(request);
            let head =
                format!("HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(&[head.as_bytes(), &body].concat());
            let _ = stream.flush();
        }
    });
    (port, asked)
}

/// Reads one request: its line, its headers and as much body as it says it has.
fn hear(stream: &mut impl Read) -> Option<Asked> {
    let (mut head, mut byte) = (Vec::new(), [0]);
    while !head.ends_with(b"\r\n\r\n") {
        if !matches!(stream.read(&mut byte), Ok(1)) {
            return None;
        }
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).ok()?;
    let mut lines = head.lines();
    let line = lines.next()?.rsplit_once(' ')?.0.to_owned();
    let headers: HashMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let mut body = vec![0; headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0)];
    stream.read_exact(&mut body).ok()?;
    Some(Asked { line, headers, body })
}

/// Asks `GET target` of what listens on this machine at `port`, as a browser sent there does, and gives
/// the answer.
pub fn browse(port: u16, target: &str) -> String {
    let mut browser = TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(browser, "GET {target} HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\naccept: text/html\r\n\r\n").unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    answer
}

/// The value of `name` in the query of an address the app made.
pub fn query(address: &str, name: &str) -> String {
    let (_, query) = address.split_once('?').unwrap();
    let mut parts = query.split('&').filter_map(|part| part.split_once('='));
    parts.find(|(key, _)| *key == name).unwrap().1.to_owned()
}
