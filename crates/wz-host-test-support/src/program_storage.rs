// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The storage a program gives a door of the C ABI that lays an object in it (`zext_*_new_in`),
//! handed over as unhelpfully as such a door allows: exactly as many bytes as the door's size call
//! answers, starting at an odd address, every byte set.

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::ffi::c_void;
use std::ptr::NonNull;

/// A door's size call: the bytes of storage an object takes, written to its argument.
pub type SizeCall = unsafe extern "C" fn(out: *mut usize) -> i8;

/// What every byte is before the door writes it, as memory a program took from its heap may be.
const SET: u8 = 0xA5;

/// What every door answers storage short of its object with: `Z_EINVAL`.
const SHORT: i8 = -75;

/// The alignment of the memory the storage lies in, past what a heap gives on every host.
const LINE: usize = 16;

/// Storage of the program's for one object at a time.
#[derive(Debug)]
pub struct ProgramStorage {
    memory: NonNull<u8>,
    /// How far into the memory the storage starts.
    from: usize,
    bytes: usize,
    /// Whether the memory is pages of its own, which [`Self::take_back`] closes.
    pages: bool,
}

// SAFETY: memory this alone owns, which it writes only where its caller says the library is done
// with it; what the library does in it between is the library's to order.
unsafe impl Send for ProgramStorage {}
// SAFETY: as above.
unsafe impl Sync for ProgramStorage {}

impl ProgramStorage {
    /// As much as `size` answers, from an odd address on.
    pub fn of(size: SizeCall) -> Self {
        Self::starting(size, 1)
    }

    /// As much as `size` answers, starting `from` bytes past an address on 16.
    pub fn starting(size: SizeCall, from: usize) -> Self {
        Self::holding(asked(size), from)
    }

    /// `bytes` bytes, as many as a size call of more arguments answered, starting `from` bytes past an
    /// address on 16.
    pub fn holding(bytes: usize, from: usize) -> Self {
        let layout = layout(from + bytes);
        // SAFETY: the layout holds a byte at least (`layout`).
        let memory = unsafe { alloc(layout) };
        let memory = NonNull::new(memory).unwrap_or_else(|| handle_alloc_error(layout));
        Self::set(memory, from, bytes, false)
    }

    /// [`Self::of`] kept for the process's life, for an object nothing of the test lets go of last.
    pub fn leaked(size: SizeCall) -> &'static Self {
        Box::leak(Box::new(Self::of(size)))
    }

    /// [`Self::of`] in pages of its own ([`Self::closed_from`]).
    pub fn closed_when_taken_back(size: SizeCall) -> Self {
        Self::closed_from(size, 1)
    }

    /// [`Self::starting`] in pages of its own, which [`Self::take_back`] closes: a read or a write of
    /// the storage after it ends the test process. Memory of the heap where the host's pages are not
    /// closed here, whose bytes are written over alone.
    pub fn closed_from(size: SizeCall, from: usize) -> Self {
        #[cfg(all(unix, not(miri)))]
        {
            let bytes = asked(size);
            // SAFETY: a fresh mapping of this process's own.
            let memory = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    from + bytes,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            assert_ne!(memory, libc::MAP_FAILED, "the host maps a page");
            let memory = NonNull::new(memory.cast()).expect("a mapping is not at null");
            Self::set(memory, from, bytes, true)
        }
        #[cfg(not(all(unix, not(miri))))]
        Self::starting(size, from)
    }

    fn set(memory: NonNull<u8>, from: usize, bytes: usize, pages: bool) -> Self {
        // SAFETY: the memory made above, `from + bytes` long.
        unsafe { memory.as_ptr().write_bytes(SET, from + bytes) };
        Self {
            memory,
            from,
            bytes,
            pages,
        }
    }

    /// The storage, for the door.
    pub fn at(&self) -> *mut c_void {
        self.memory.as_ptr().wrapping_add(self.from).cast()
    }

    /// How many bytes it is.
    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The program uses its memory again, as it may from the object's `drop(context)` on: every byte
    /// is set, and pages of the storage's own are closed.
    ///
    /// # Safety
    /// No object lies in the storage: none was made in it, or its drop was called.
    pub unsafe fn take_back(&self) {
        // SAFETY: this value's memory, which the caller says is nobody else's.
        unsafe { self.at().cast::<u8>().write_bytes(SET, self.bytes) };
        #[cfg(all(unix, not(miri)))]
        if self.pages {
            // SAFETY: the mapping made for this value, in use by nobody.
            let closed = unsafe {
                libc::mprotect(
                    self.memory.as_ptr().cast(),
                    self.from + self.bytes,
                    libc::PROT_NONE,
                )
            };
            assert_eq!(closed, 0, "the host closes a page");
        }
    }

    /// Whether nothing was written in the storage since it was made or taken back; pages closed by
    /// that answer true, as a write of them ends the process.
    ///
    /// # Safety
    /// As [`Self::take_back`]'s.
    pub unsafe fn is_untouched(&self) -> bool {
        if self.pages {
            return true;
        }
        // SAFETY: this value's memory, every byte of which is set.
        unsafe { std::slice::from_raw_parts(self.at().cast::<u8>(), self.bytes) }
            .iter()
            .all(|byte| *byte == SET)
    }
}

impl Drop for ProgramStorage {
    fn drop(&mut self) {
        let whole = self.from + self.bytes;
        #[cfg(all(unix, not(miri)))]
        if self.pages {
            // SAFETY: the mapping made for this value, given back once.
            unsafe { libc::munmap(self.memory.as_ptr().cast(), whole) };
            return;
        }
        // SAFETY: allocated with this layout by `starting`, given back once.
        unsafe { dealloc(self.memory.as_ptr(), layout(whole)) };
    }
}

/// Lay an object with `lay`, which lets go of one it made before it answers, in storage that starts
/// at each address of a line of 16: as many bytes as `size` answers are taken from every one of
/// them, whose pages are closed once `lay` answered, and a byte fewer refused with [`SHORT`] from every
/// one, the storage untouched.
///
/// # Safety
/// `lay` keeps nothing in the storage past its return.
#[track_caller]
pub unsafe fn lies_in_what_it_was_told(
    size: SizeCall,
    mut lay: impl FnMut(*mut c_void, usize) -> i8,
) {
    for from in 0..LINE {
        let storage = ProgramStorage::starting(size, from);
        assert_eq!(lay(storage.at(), storage.bytes() - 1), SHORT, "from {from}");
        // SAFETY: the caller's: a refused call made nothing.
        let untouched = unsafe { storage.is_untouched() };
        assert!(untouched, "a refused call writes nothing, from {from}");
        let storage = ProgramStorage::closed_from(size, from);
        assert_eq!(lay(storage.at(), storage.bytes()), 0, "from {from}");
        // SAFETY: the caller's: what was laid was let go of.
        unsafe { storage.take_back() };
    }
}

fn asked(size: SizeCall) -> usize {
    let mut bytes = 0;
    // SAFETY: a writable count.
    let answered = unsafe { size(&mut bytes) };
    assert_eq!(
        answered, 0,
        "the door says how much storage an object takes"
    );
    assert_ne!(bytes, 0, "an object takes storage");
    bytes
}

/// The layout of `bytes` bytes, of one where there is none, as a heap gives no block of none.
fn layout(bytes: usize) -> Layout {
    Layout::from_size_align(bytes.max(1), LINE).expect("a storage's layout")
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "C" fn twenty(out: *mut usize) -> i8 {
        // SAFETY: the storage's own count.
        unsafe { out.write(20) };
        0
    }

    /// The storage is as long as the size call says, starts where it was asked to with every byte
    /// set, and shows a write until it is taken back. Turned red by a storage longer than the call
    /// says or on an alignment of its own choosing, or by a write it does not show.
    #[test]
    fn a_storage_starts_where_asked_and_shows_what_was_written() {
        for from in 0..LINE {
            let storage = ProgramStorage::starting(twenty, from);
            assert_eq!(storage.bytes(), 20);
            assert_eq!(storage.at() as usize % LINE, from);
            // SAFETY: nothing lies in the storage, whose last byte the test writes.
            unsafe {
                assert!(storage.is_untouched());
                storage.at().cast::<u8>().add(19).write(0);
                assert!(!storage.is_untouched());
                storage.take_back();
                assert!(storage.is_untouched());
            }
        }
        assert_eq!(ProgramStorage::of(twenty).at() as usize % 2, 1);
        assert_eq!(ProgramStorage::holding(0, 3).bytes(), 0);
        // SAFETY: nothing lies in it.
        unsafe { ProgramStorage::closed_when_taken_back(twenty).take_back() };
    }
}
