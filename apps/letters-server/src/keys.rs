//! The keys of protected documents, as the sign-ins that typed their passwords handed them over.
//!
//! A key is kept for one sign-in and one document, and goes when the sign-in ends. It lies in memory
//! that is locked into RAM, fenced by guard pages and closed to reading and writing but for the moment
//! it is lent to a seal or an opening. A room that is open holds the same place in that memory, not a
//! copy: the place is wiped when neither a sign-in nor a room holds it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use letters_format::{Key, Vault};
use letters_guard::Guarded;
use zeroize::Zeroizing;

/// The length of a key.
const KEY: usize = 32;
/// How many keys one block holds: a page less the allocator's canary, so that one page is locked.
const SLOTS: usize = (4096 - 16) / KEY;
/// How many pages there may be. Past that the key that was used longest ago gives way.
const PAGES: usize = 8;

/// The guarded pages, and which of their places hold a key.
#[derive(Default)]
struct Pool {
    pages: Mutex<Vec<(Guarded, [bool; SLOTS])>>,
}

impl Pool {
    fn pages(&self) -> MutexGuard<'_, Vec<(Guarded, [bool; SLOTS])>> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Puts `key` in a free place. `None` when every place is held or the system gives no memory.
    fn put(self: &Arc<Self>, key: &Key) -> Option<Key> {
        // Copied out first: the key may lie in this pool, which lends one key at a time.
        let bytes = key.with(|bytes| Zeroizing::new(*bytes));
        let mut pages = self.pages();
        let free = |pages: &[(Guarded, [bool; SLOTS])]| {
            pages.iter().enumerate().find_map(|(page, (_, taken))| Some((page, taken.iter().position(|taken| !taken)?)))
        };
        let (page, at) = match free(&pages) {
            Some(free) => free,
            None if pages.len() < PAGES => {
                pages.push((Guarded::new(SLOTS * KEY)?, [false; SLOTS]));
                (pages.len() - 1, 0)
            }
            None => return None,
        };
        let (block, taken) = &mut pages[page];
        block.with(|block| block[at * KEY..][..KEY].copy_from_slice(&*bytes));
        taken[at] = true;
        Some(Key::kept(Arc::new(Place { pool: self.clone(), page, at })))
    }
}

/// One key's place in the pool, wiped and free again when the last holder lets go.
struct Place {
    pool: Arc<Pool>,
    page: usize,
    at: usize,
}

impl Vault for Place {
    fn lend(&self, work: &mut dyn FnMut(&[u8; KEY])) {
        let mut pages = self.pool.pages();
        pages[self.page].0.with(|block| work(block[self.at * KEY..][..KEY].try_into().expect("a key's length")));
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut pages = self.pool.pages();
        let (block, taken) = &mut pages[self.page];
        block.with(|block| block[self.at * KEY..][..KEY].fill(0));
        taken[self.at] = false;
    }
}

#[derive(Default)]
pub struct Keys {
    pool: Arc<Pool>,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// By sign-in and document id.
    slots: HashMap<(String, String), Slot>,
    /// Counts the uses, to tell which key was used longest ago.
    uses: u64,
}

struct Slot {
    key: Key,
    used: u64,
    /// When the sign-in ends, renewed or not.
    ends: u64,
}

impl Keys {
    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Keeps the key of the document `id` for the sign-in `signed`, which ends at `ends`. `false` when
    /// there is no memory to keep it in: the system gave none, or open rooms hold every place.
    pub fn keep(&self, signed: &str, id: &str, key: &Key, ends: u64) -> bool {
        let mut held = self.held();
        held.uses += 1;
        let used = held.uses;
        let named = (signed.to_owned(), id.to_owned());
        // A password that was changed replaces the key.
        held.slots.remove(&named);
        let key = self.pool.put(key).or_else(|| {
            // The key used longest ago gives way.
            let oldest = held.slots.iter().min_by_key(|(_, slot)| slot.used).map(|(named, _)| named.clone())?;
            held.slots.remove(&oldest);
            self.pool.put(key)
        });
        let Some(key) = key else { return false };
        held.slots.insert(named, Slot { key, used, ends });
        true
    }

    /// The key the sign-in `signed` handed over for the document `id`, while that sign-in lasts. It
    /// stays where it is kept: what comes back borrows it for each use.
    pub fn of(&self, signed: &str, id: &str, now: u64) -> Option<Key> {
        let mut held = self.held();
        held.slots.retain(|_, slot| slot.ends > now);
        held.uses += 1;
        let used = held.uses;
        let slot = held.slots.get_mut(&(signed.to_owned(), id.to_owned()))?;
        slot.used = used;
        Some(slot.key.clone())
    }

    /// Forgets the key of one document, as its sign-in asks.
    pub fn forget(&self, signed: &str, id: &str) {
        self.held().slots.remove(&(signed.to_owned(), id.to_owned()));
    }

    /// Forgets every key of a sign-in that ended.
    pub fn signed_out(&self, signed: &str) {
        self.held().slots.retain(|(theirs, _), _| theirs != signed);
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
    fn a_key_a_room_took_stays_whole_in_its_place_after_its_sign_in_ended() {
        let keys = Keys::default();
        keys.keep("ada", "plan", &key(1), 100);
        let rooms = keys.of("ada", "plan", 10).expect("the key that was kept");
        keys.signed_out("ada");
        // Other keys come and go meanwhile, and none lands on the room's place.
        for n in 0..SLOTS {
            keys.keep("ben", &n.to_string(), &key(2), 100);
        }
        assert!(rooms == key(1));
        assert!(keys.of("ada", "plan", 10).is_none());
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
