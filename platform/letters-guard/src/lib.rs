//! Memory for secrets, behind a safe interface.
//!
//! A [`Guarded`] block is locked into RAM where the system allows it, so that it is not written to swap,
//! lies between two pages that fault when touched, and can be neither read nor written but inside
//! [`Guarded::with`]. It is wiped when dropped.

use std::ptr::NonNull;

use memsec::Prot;

/// A block of guarded bytes, zeroed when made.
pub struct Guarded {
    bytes: NonNull<[u8]>,
    len: usize,
}

// SAFETY: the block is owned by this value alone, and `with` takes `&mut self`, so no two threads reach
// it at once.
unsafe impl Send for Guarded {}

impl Guarded {
    /// A block of `len` bytes. `None` when `len` is zero or the system gives no memory for it.
    pub fn new(len: usize) -> Option<Self> {
        if len == 0 {
            return None;
        }
        // SAFETY: the size is not zero, and the block is freed once, in `drop`.
        let bytes = unsafe { memsec::malloc_sized(len) }?;
        let mut block = Self { bytes, len };
        block.with(|bytes| bytes.fill(0));
        Some(block)
    }

    fn protect(&self, how: Prot::Ty) {
        // SAFETY: the pointer is the one `malloc_sized` gave and has not been freed.
        unsafe { memsec::mprotect(self.bytes, how) };
    }

    /// Does `work` on the bytes, which are closed again when it returns.
    pub fn with<T>(&mut self, work: impl FnOnce(&mut [u8]) -> T) -> T {
        self.protect(Prot::ReadWrite);
        // SAFETY: the block is `len` bytes long, is open to reading and writing until the line after
        // next, and nothing else refers to it while `self` is borrowed mutably.
        let bytes = unsafe { std::slice::from_raw_parts_mut(self.bytes.as_ptr().cast::<u8>(), self.len) };
        let done = work(bytes);
        self.protect(Prot::NoAccess);
        done
    }
}

impl Drop for Guarded {
    fn drop(&mut self) {
        // Freeing checks the block's canary and wipes it, which takes access to it.
        self.protect(Prot::ReadWrite);
        // SAFETY: the pointer is the one `malloc_sized` gave, and is not used again.
        unsafe { memsec::free(self.bytes) };
    }
}

/// Keeps the system from writing this process's memory to disk when it fails, since secrets would be in
/// it. Does nothing where the system has no such limit.
pub fn no_core_dumps() {
    #[cfg(unix)]
    {
        use rustix::process::{Resource, Rlimit, setrlimit};
        let _ = setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_keeps_what_is_written_between_uses() {
        let mut block = Guarded::new(64).expect("memory for a block");
        assert!(block.with(|bytes| bytes.iter().all(|byte| *byte == 0)), "zeroed when made");
        block.with(|bytes| bytes[..4].copy_from_slice(b"key!"));
        assert_eq!(block.with(|bytes| bytes[..4].to_vec()), b"key!");
        assert_eq!(block.with(|bytes| bytes.len()), 64);
        assert!(Guarded::new(0).is_none());
    }
}
