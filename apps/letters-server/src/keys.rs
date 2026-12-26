//! The keys of protected documents, as the sign-ins that typed their passwords handed them over.
//!
//! A key is kept for one sign-in and one document, and goes when the sign-in ends. While it waits it
//! lies in memory that is locked into RAM, fenced by guard pages and closed to reading and writing but
//! for the moment a key is put in or taken out. A room that is open holds a copy of its document's key
//! in ordinary memory, wiped when the room closes: that is what a save seals the file with.

use std::collections::HashMap;
use std::sync::Mutex;

use letters_format::Key;
use letters_guard::Guarded;

/// The length of a key.
const KEY: usize = 32;
/// How many keys one block holds: a page less the allocator's canary, so that one page is locked.
const SLOTS: usize = (4096 - 16) / KEY;
/// How many pages there may be. Past that the key that was used longest ago gives way.
const PAGES: usize = 8;

#[derive(Default)]
pub struct Keys {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    pages: Vec<Guarded>,
    /// By sign-in and document id.
    slots: HashMap<(String, String), Slot>,
    /// Counts the uses, to tell which key was used longest ago.
    uses: u64,
}

struct Slot {
    page: usize,
    at: usize,
    used: u64,
    /// When the sign-in ends, renewed or not.
    ends: u64,
}

impl Held {
    /// A slot nothing is kept in: a free one, one of a new page, or that of the key used longest ago.
    fn free(&mut self) -> Option<(usize, usize)> {
        let taken = |page: usize, at: usize| self.slots.values().any(|slot| slot.page == page && slot.at == at);
        let all = (0..self.pages.len()).flat_map(|page| (0..SLOTS).map(move |at| (page, at)));
        if let Some(free) = all.into_iter().find(|&(page, at)| !taken(page, at)) {
            return Some(free);
        }
        if self.pages.len() < PAGES {
            self.pages.push(Guarded::new(SLOTS * KEY)?);
            return Some((self.pages.len() - 1, 0));
        }
        let oldest = self.slots.iter().min_by_key(|(_, slot)| slot.used).map(|(key, _)| key.clone())?;
        self.slots.remove(&oldest).map(|slot| (slot.page, slot.at))
    }

    fn drop_where(&mut self, gone: impl Fn(&(String, String), &Slot) -> bool) {
        let pages = &mut self.pages;
        self.slots.retain(|key, slot| {
            let gone = gone(key, slot);
            if gone {
                pages[slot.page].with(|bytes| bytes[slot.at * KEY..][..KEY].fill(0));
            }
            !gone
        });
    }
}

impl Keys {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Keeps the key of the document `id` for the sign-in `signed`, which ends at `ends`. `false` when
    /// the system gave no memory to keep it in.
    pub fn keep(&self, signed: &str, id: &str, key: &Key, ends: u64) -> bool {
        let mut held = self.held();
        held.uses += 1;
        let used = held.uses;
        let named = (signed.to_owned(), id.to_owned());
        let place = held.slots.get(&named).map(|slot| (slot.page, slot.at)).or_else(|| held.free());
        let Some((page, at)) = place else { return false };
        held.pages[page].with(|bytes| bytes[at * KEY..][..KEY].copy_from_slice(key.bytes()));
        held.slots.insert(named, Slot { page, at, used, ends });
        true
    }

    /// The key the sign-in `signed` handed over for the document `id`, while that sign-in lasts.
    pub fn of(&self, signed: &str, id: &str, now: u64) -> Option<Key> {
        let mut held = self.held();
        held.drop_where(|_, slot| slot.ends <= now);
        held.uses += 1;
        let used = held.uses;
        let slot = held.slots.get_mut(&(signed.to_owned(), id.to_owned()))?;
        slot.used = used;
        let (page, at) = (slot.page, slot.at);
        let mut key = [0; KEY];
        held.pages[page].with(|bytes| key.copy_from_slice(&bytes[at * KEY..][..KEY]));
        let kept = Key::from_bytes(key);
        key.fill(0);
        Some(kept)
    }

    /// Forgets the key of one document, as its sign-in asks.
    pub fn forget(&self, signed: &str, id: &str) {
        self.held().drop_where(|(theirs, document), _| theirs == signed && document == id);
    }

    /// Forgets every key of a sign-in that ended.
    pub fn signed_out(&self, signed: &str) {
        self.held().drop_where(|(theirs, _), _| theirs == signed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(of: u8) -> Key {
        Key::from_bytes([of; KEY])
    }

    #[test]
    fn a_key_is_kept_for_its_sign_in_and_document_alone() {
        let keys = Keys::default();
        assert!(keys.keep("ada", "plan", &key(1), 100));
        assert!(keys.keep("ada", "notes", &key(2), 100));
        assert!(keys.of("ada", "plan", 10) == Some(key(1)));
        assert!(keys.of("ada", "notes", 10) == Some(key(2)));
        assert!(keys.of("ben", "plan", 10).is_none(), "another sign-in types the password itself");

        // A password that was changed replaces the key.
        assert!(keys.keep("ada", "plan", &key(3), 100));
        assert!(keys.of("ada", "plan", 10) == Some(key(3)));
    }

    #[test]
    fn a_key_goes_with_its_sign_in() {
        type End = fn(&Keys);
        let cases: [(&str, End); 3] = [
            ("signed out", |keys| keys.signed_out("ada")),
            ("forgotten", |keys| keys.forget("ada", "plan")),
            ("ran out", |_| {}),
        ];
        for (why, end) in cases {
            let keys = Keys::default();
            keys.keep("ada", "plan", &key(1), 100);
            keys.keep("ben", "plan", &key(1), 500);
            end(&keys);
            assert!(keys.of("ada", "plan", 100).is_none(), "{why}");
            assert!(keys.of("ben", "plan", 100).is_some(), "{why}: another sign-in keeps its own");
        }
    }

    #[test]
    fn the_key_used_longest_ago_gives_way_when_there_is_no_room() {
        let keys = Keys::default();
        let most = PAGES * SLOTS;
        for n in 0..most {
            assert!(keys.keep("ada", &n.to_string(), &key(n as u8), 100));
        }
        assert!(keys.of("ada", "0", 10).is_some(), "used again, so the next oldest goes first");
        assert!(keys.keep("ada", "one more", &key(9), 100));
        assert!(keys.of("ada", "1", 10).is_none());
        assert!(keys.of("ada", "0", 10) == Some(key(0)));
        assert!(keys.of("ada", "one more", 10) == Some(key(9)));
    }
}
