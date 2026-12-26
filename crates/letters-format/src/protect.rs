//! Password protection: a file whose entries are each encrypted under one key.
//!
//! - A random 256-bit [`Key`] encrypts the entries. A [`Slot`] in the plain manifest holds that key wrapped
//!   under a password, stretched with Argon2id. Symmetric keys of this size need no post-quantum exchange.
//! - Each entry is compressed, then sealed with XChaCha20-Poly1305 in chunks, bound to the document and to
//!   its place in the file. Its name in the zip is a keyed hash, so the names say nothing.
//! - The sealed `index` entry lists what the file holds, with the hash of each entry's plain content. An
//!   entry that was swapped, dropped or rolled back does not match it.
//!
//! Nonces are derived from the key and the content, so two writers holding the same document write the same
//! bytes, as they do for a plain file. Only setting a password takes randomness, which the shell supplies.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Arc;

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use hmac::{Hmac, Mac};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use crate::Error;

/// The sealed entry that lists the others.
pub(crate) const INDEX: &str = "index";
/// How much plain content one sealed chunk holds.
const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
/// The part of a chunk's nonce that the entry sets. A counter and a last-chunk flag fill the rest.
const PREFIX: usize = 19;
/// How many random bytes [`Lock::new`] takes: a key, a salt and a nonce.
pub const RANDOM: usize = 32 + 32 + 24;
/// What a wrapped key is bound to, so that it is never taken for anything else the cipher sealed.
const SLOT: &[u8] = b"letters key slot";

/// Where a shell keeps a key's bytes when ordinary memory will not do: a server keeps them in memory
/// that is locked and closed between uses. The core has no such memory of its own.
pub trait Vault: Send + Sync {
    /// Lends the key to `work`, and to nothing after it returns.
    fn lend(&self, work: &mut dyn FnMut(&[u8; 32]));
}

/// The key that encrypts a protected document. Wiped when dropped, and never printed.
#[derive(Clone)]
pub struct Key(Kept);

#[derive(Clone)]
enum Kept {
    Here(Zeroizing<[u8; 32]>),
    Vault(Arc<dyn Vault>),
}

impl Key {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Kept::Here(Zeroizing::new(bytes)))
    }

    /// A key whose bytes `vault` keeps. They are borrowed for each use and copied nowhere that outlives it.
    pub fn kept(vault: Arc<dyn Vault>) -> Self {
        Self(Kept::Vault(vault))
    }

    /// Lends the key itself to `work`, for a shell that hands it to a server or keeps it in a vault. Wipe
    /// any copy made of it. `work` must not use another key: two keys may share a vault that lends one at
    /// a time.
    pub fn with<T>(&self, work: impl FnOnce(&[u8; 32]) -> T) -> T {
        match &self.0 {
            Kept::Here(bytes) => work(bytes),
            Kept::Vault(vault) => {
                let (mut work, mut done) = (Some(work), None);
                vault.lend(&mut |bytes| done = work.take().map(|work| work(bytes)));
                done.expect("a vault lends its key once")
            }
        }
    }

    /// One key per use, so that no two uses share key material. Wiped when dropped.
    fn derive(&self, label: &str) -> Zeroizing<[u8; 32]> {
        // The first block of HKDF-Expand over SHA-256, with the label as its info.
        let mut mac = self.with(|bytes| mac(bytes));
        mac.update(label.as_bytes());
        mac.update(&[1]);
        Zeroizing::new(mac.finalize().into_bytes().into())
    }
}

impl PartialEq for Key {
    /// Compares what the two keys derive, byte for byte whatever the outcome: timing says nothing of
    /// where they differ, and neither key is lent while the other is.
    fn eq(&self, other: &Self) -> bool {
        let (ours, theirs) = (self.derive("same"), other.derive("same"));
        ours.iter().zip(theirs.iter()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }
}

impl Eq for Key {}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Key(..)")
    }
}

fn mac(key: &[u8]) -> Hmac<Sha256> {
    <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes a key of any length")
}

/// What Argon2id is asked to spend on one guess at a password.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cost {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    /// What a new password gets: 256 MiB and three passes, about half a second on a laptop.
    pub const DEFAULT: Self = Self { memory_kib: 256 * 1024, passes: 3, lanes: 1 };
    /// The most a file may ask of a reader. A file sets its own cost, so one that asks for more is refused
    /// before anything is spent.
    pub const MOST: Self = Self { memory_kib: 1024 * 1024, passes: 16, lanes: 4 };

    fn stretch(self, password: &[u8], salt: &[u8]) -> Result<Key, Error> {
        let within = self.memory_kib <= Self::MOST.memory_kib
            && self.passes <= Self::MOST.passes
            && self.lanes <= Self::MOST.lanes;
        if !within {
            return Err(Error::Manifest("the password asks for more work than Letters allows".into()));
        }
        let bad = |error: argon2::Error| Error::Manifest(format!("the password cannot be checked: {error}"));
        let params = Params::new(self.memory_kib, self.passes, self.lanes, Some(32)).map_err(bad)?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(password, salt, &mut *key)
            .map_err(bad)?;
        Ok(Key(Kept::Here(key)))
    }
}

/// One way into a protected file: its key, wrapped under a password.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub cost: Cost,
    salt: Vec<u8>,
    nonce: [u8; 24],
    wrapped: Vec<u8>,
}

impl Slot {
    fn open(&self, password: &[u8]) -> Result<Key, Error> {
        let cipher = self.cost.stretch(password, &self.salt)?.with(|under| XChaCha20Poly1305::new(under.into()));
        let wrapped = Payload { msg: &self.wrapped, aad: SLOT };
        let mut key = cipher.decrypt(&XNonce::from(self.nonce), wrapped).map_err(|_| Error::WrongPassword)?;
        let taken = <[u8; 32]>::try_from(key.as_slice()).map(Key::from_bytes).map_err(|_| Error::WrongPassword);
        key.zeroize();
        taken
    }

    fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("kind".into(), "password".into());
        map.insert("kdf".into(), "argon2id".into());
        map.insert("memory_kib".into(), self.cost.memory_kib.into());
        map.insert("passes".into(), self.cost.passes.into());
        map.insert("lanes".into(), self.cost.lanes.into());
        map.insert("salt".into(), hex(&self.salt).into());
        map.insert("nonce".into(), hex(&self.nonce).into());
        map.insert("wrapped".into(), hex(&self.wrapped).into());
        Value::Object(map)
    }

    /// `None` for a kind of slot this build does not know, which a newer build may have added.
    fn from_json(value: &Value) -> Result<Option<Self>, Error> {
        let bad = |what: &str| Error::Manifest(format!("expected {what} in a password slot"));
        if value["kind"] != "password" || value["kdf"] != "argon2id" {
            return Ok(None);
        }
        let number = |key: &str| value[key].as_u64().and_then(|n| u32::try_from(n).ok()).ok_or_else(|| bad(key));
        let bytes = |key: &str| value[key].as_str().and_then(unhex).ok_or_else(|| bad(key));
        let cost = Cost { memory_kib: number("memory_kib")?, passes: number("passes")?, lanes: number("lanes")? };
        let nonce = bytes("nonce")?.try_into().map_err(|_| bad("nonce"))?;
        Ok(Some(Self { cost, salt: bytes("salt")?, nonce, wrapped: bytes("wrapped")? }))
    }
}

/// What a protected file says of itself in the clear: how its key can be had.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protection {
    pub slots: Vec<Slot>,
}

impl Protection {
    /// As the manifest holds it, which is also how a server hands it to a shell that is to derive the key.
    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("cipher".into(), "xchacha20-poly1305".into());
        map.insert("chunk".into(), CHUNK.into());
        map.insert("slots".into(), self.slots.iter().map(Slot::to_json).collect());
        Value::Object(map)
    }

    /// Reads what [`Self::to_json`] wrote. Costs beyond what this build will spend are refused.
    pub fn from_json(value: &Value) -> Result<Self, Error> {
        let bad = |message: &str| Error::Manifest(message.into());
        // A cipher this build does not know is a newer build's, whose file is never set aside as damaged.
        if value["cipher"].is_string() && value["cipher"] != "xchacha20-poly1305" {
            return Err(Error::NewerFormat(crate::PROTECTED));
        }
        if value["cipher"].is_null() || value["chunk"].as_u64() != Some(CHUNK as u64) {
            return Err(bad("expected a cipher and its chunk size"));
        }
        let slots = value["slots"].as_array().ok_or_else(|| bad("expected slots"))?;
        let slots = slots.iter().filter_map(|slot| Slot::from_json(slot).transpose()).collect::<Result<_, _>>()?;
        Ok(Self { slots })
    }
}

/// A protected document's key together with the slots its file carries. What a writer holds while the
/// document is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lock {
    key: Key,
    protection: Protection,
}

impl Lock {
    /// Protects a document under `password`, with a new key. Changing a password is this too: an old
    /// password then opens nothing written afterwards.
    ///
    /// Nothing here is bound to the document's id, which a copy made by hand trades for its own while it
    /// keeps its key. The sealed index says which document a file is.
    ///
    /// `random` must come from the system's generator and never be used twice.
    pub fn new(password: &[u8], cost: Cost, random: &[u8; RANDOM]) -> Result<Self, Error> {
        let (key, rest) = random.split_at(32);
        let (salt, nonce) = rest.split_at(32);
        let key = Key::from_bytes(key.try_into().expect("32 bytes"));
        let nonce: [u8; 24] = nonce.try_into().expect("24 bytes");
        let cipher = cost.stretch(password, salt)?.with(|under| XChaCha20Poly1305::new(under.into()));
        let wrapped = key
            .with(|key| cipher.encrypt(&XNonce::from(nonce), Payload { msg: key, aad: SLOT }))
            .map_err(|_| Error::Manifest("the key could not be wrapped".into()))?;
        let slot = Slot { cost, salt: salt.to_vec(), nonce, wrapped };
        Ok(Self { key, protection: Protection { slots: vec![slot] } })
    }

    /// Tries `password` on a file's slots. This is the slow step: each slot costs what it says.
    pub fn open(protection: &Protection, password: &[u8]) -> Result<Self, Error> {
        let mut last = Error::WrongPassword;
        for slot in &protection.slots {
            match slot.open(password) {
                Ok(key) => return Ok(Self { key, protection: protection.clone() }),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    /// A lock from a key had elsewhere, as a server has it from a device. Opening the file proves the key.
    pub fn with_key(protection: Protection, key: Key) -> Self {
        Self { key, protection }
    }

    pub fn key(&self) -> &Key {
        &self.key
    }

    pub fn protection(&self) -> &Protection {
        &self.protection
    }

    /// The name an entry goes by in the zip.
    pub(crate) fn name(&self, entry: &str) -> String {
        let mut mac = mac(&*self.key.derive("names"));
        mac.update(entry.as_bytes());
        format!("data/{}", hex(&mac.finalize().into_bytes()[..16]))
    }

    /// Seals the content of the entry stored as `name`.
    pub(crate) fn seal(&self, name: &str, plain: &[u8]) -> Vec<u8> {
        // The nonce follows from the place and the content, so the same content seals to the same bytes
        // and no nonce ever meets two contents.
        let mut mac = mac(&*self.key.derive("nonces"));
        mac.update(name.as_bytes());
        mac.update(&[0]);
        mac.update(&Sha256::digest(plain));
        let prefix: [u8; PREFIX] = mac.finalize().into_bytes()[..PREFIX].try_into().expect("19 bytes");

        let mut packed = DeflateEncoder::new(Vec::new(), Compression::default());
        packed.write_all(plain).expect("writing to memory does not fail");
        let packed = packed.finish().expect("writing to memory does not fail");

        let cipher = XChaCha20Poly1305::new((&*self.key.derive("entries")).into());
        let bound = name.as_bytes();
        let mut out = Vec::with_capacity(PREFIX + packed.len() + (packed.len() / CHUNK + 1) * TAG);
        out.extend_from_slice(&prefix);
        // An empty entry is one empty chunk, so that a missing last chunk always shows.
        let chunks: Vec<&[u8]> = if packed.is_empty() { vec![&[]] } else { packed.chunks(CHUNK).collect() };
        for (at, chunk) in chunks.iter().enumerate() {
            let nonce = nonce(&prefix, at, at + 1 == chunks.len());
            let sealed = cipher.encrypt(&nonce, Payload { msg: chunk, aad: bound });
            out.extend_from_slice(&sealed.expect("a chunk is far below the cipher's limit"));
        }
        out
    }

    /// The plain content of a sealed entry. `None` when it was not sealed by this key for this place, or
    /// was changed or cut short since.
    pub(crate) fn unseal(&self, name: &str, sealed: &[u8]) -> Option<Vec<u8>> {
        let (prefix, chunks) = sealed.split_at_checked(PREFIX)?;
        let prefix: [u8; PREFIX] = prefix.try_into().ok()?;
        let cipher = XChaCha20Poly1305::new((&*self.key.derive("entries")).into());
        let bound = name.as_bytes();
        let chunks: Vec<&[u8]> = chunks.chunks(CHUNK + TAG).collect();
        let mut packed = Vec::with_capacity(sealed.len());
        for (at, chunk) in chunks.iter().enumerate() {
            let nonce = nonce(&prefix, at, at + 1 == chunks.len());
            packed.extend_from_slice(&cipher.decrypt(&nonce, Payload { msg: chunk, aad: bound }).ok()?);
        }
        if chunks.is_empty() {
            return None;
        }
        let mut plain = Vec::new();
        DeflateDecoder::new(packed.as_slice()).read_to_end(&mut plain).ok()?;
        Some(plain)
    }
}

/// What every chunk of an entry is bound to: its document and its place.
fn nonce(prefix: &[u8; PREFIX], at: usize, last: bool) -> XNonce {
    let mut nonce = [0; 24];
    nonce[..PREFIX].copy_from_slice(prefix);
    nonce[PREFIX..PREFIX + 4].copy_from_slice(&(at as u32).to_be_bytes());
    nonce[23] = u8::from(last);
    nonce.into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    digits.chunks(2).map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}
