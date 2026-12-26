//! The passwords of protected documents: deriving a key from one, which is slow by design and so is done
//! off the UI thread.

use letters_format::{Cost, Error, Lock, Protection, RANDOM};
use letters_ui::Password;

/// What is said of a password that is typed again before protection comes off and is not the document's.
pub const NOT_IT: &str = "That is not this document\u{2019}s password.";

/// A document's lock from the password that was typed, by what its file or its journal says of its key.
/// [`Error::WrongPassword`] for a password that opens nothing.
pub fn unlock(protection: &Protection, password: &Password) -> Result<Lock, Error> {
    Lock::open(protection, password.expose().as_bytes())
}

/// The lock a document has from now on: a new one for `password`, or none. `held` is the lock it has, and `current` the password typed again where one was asked for, which has to open it. `cost` is
/// what trying a password on the new lock takes: [`Cost::DEFAULT`] outside tests.
///
/// Fails with what the person is to read.
pub fn change(
    held: Option<&Lock>,
    current: Option<&Password>,
    password: Option<&Password>,
    cost: Cost,
) -> Result<Option<Lock>, String> {
    if let (Some(held), Some(current)) = (held, current) {
        let typed = unlock(held.protection(), current).map_err(|_| NOT_IT.to_owned())?;
        if typed.key() != held.key() {
            return Err(NOT_IT.into());
        }
    }
    let Some(password) = password else { return Ok(None) };
    // Every new password has a new key under it, so that the old password opens nothing written since.
    let mut random = [0; RANDOM];
    getrandom::fill(&mut random).map_err(|_| "This device gave no random numbers to make a key from.".to_owned())?;
    let lock = Lock::new(password.expose().as_bytes(), cost, &random);
    lock.map(Some).map_err(|error| format!("The document could not be protected: {error}."))
}
