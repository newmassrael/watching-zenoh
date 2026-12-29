// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The image this code lies in, a program's own or a library's a program loads and unloads
//! (`LoadLibrary`, `FreeLibrary`): the threads that keep it loaded, and what this crate keeps for
//! the process's life, let go of as the image is unloaded.
//!
//! A program that frees a library runs none of its code from there on, so a thread the library
//! started must hold the image itself: a thread starts with a reference of it ([`hold`]) and ends
//! by giving the reference back in the one call that does not return into the image
//! ([`end_thread`]). The image is then unloaded once the program freed it and its last thread
//! ended, whichever is later.
//!
//! What is let go of as it is unloaded is let go of under the loader's lock, so nothing there
//! waits: handles are closed, and pages and the thread-local place given back.

use core::ptr;
use core::ptr::NonNull;
use core::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{
    FreeLibraryAndExitThread, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

/// The image this code lies in, its count of references changed as `flags` say; null where the
/// system does not answer.
fn image(flags: u32) -> HMODULE {
    let mut found: HMODULE = ptr::null_mut();
    // SAFETY: with `FROM_ADDRESS` the name is an address of the image, this function's own; the
    // call writes a live local.
    unsafe {
        GetModuleHandleExW(
            flags | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
            image as fn(u32) -> HMODULE as *const u16,
            &mut found,
        )
    };
    found
}

/// Take a reference of the image for a thread about to start, which gives it back as it ends
/// ([`end_thread`]): `false`, and the thread is not to be started, where the system gives none.
pub fn hold() -> bool {
    !image(0).is_null()
}

/// Give back the reference taken for a thread that was not started.
///
/// # Safety
/// [`hold`] took it, for a thread that does not run, and it is given back once.
pub unsafe fn let_go() {
    // SAFETY: the image's own handle; the caller's image keeps the count above none.
    unsafe { FreeLibrary(image(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT)) };
}

/// End the calling thread, giving back the reference [`hold`] took for it: the last call the
/// thread makes, as the image may be unloaded by it.
///
/// # Safety
/// The calling thread was started with a reference of the image, and nothing its stack holds is
/// still to be dropped.
pub unsafe fn end_thread() -> ! {
    // SAFETY: the image's own handle, whose reference this thread was started with.
    unsafe { FreeLibraryAndExitThread(image(GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT), 0) }
}

/// The note at the end of a block of pages kept until the image is unloaded
/// ([`crate::pages::reserve_kept`]).
struct Kept {
    /// The note of the block kept before it.
    before: *const Kept,
    /// Where the block starts.
    base: NonNull<u8>,
}

/// The note of the block kept last.
static KEPT: AtomicPtr<Kept> = AtomicPtr::new(ptr::null_mut());

/// The bytes of a kept block's end its note takes.
pub(crate) const KEPT_NOTE: usize = size_of::<Kept>();

/// Keep the block of `bytes` bytes of pages at `base` until the image is unloaded.
///
/// # Safety
/// The block is one `super::map_pages` gave for `bytes` or more, never given back from here on;
/// `bytes` is a multiple of a word and at least [`KEPT_NOTE`], whose bytes at the block's end are
/// this note's.
pub(crate) unsafe fn keep(base: NonNull<u8>, bytes: usize) {
    // SAFETY: the note lies at the end of the block, on a word's boundary (the caller's contract).
    let note = unsafe { base.as_ptr().add(bytes - KEPT_NOTE) }.cast::<Kept>();
    let mut before = KEPT.load(Ordering::Relaxed);
    loop {
        // SAFETY: as above; the note is not published yet, so this is its one writer.
        unsafe { note.write(Kept { before, base }) };
        match KEPT.compare_exchange_weak(before, note, Ordering::Release, Ordering::Relaxed) {
            Ok(_) => return,
            Err(now) => before = now,
        }
    }
}

/// Give back every block of pages kept ([`crate::pages::reserve_kept`]).
///
/// # Safety
/// The image is being unloaded: no thread runs its code but the calling one, nothing reads a kept
/// block after, and no operation of the system's still writes one.
pub unsafe fn let_go_of_kept_pages() {
    let mut next = KEPT.swap(ptr::null_mut(), Ordering::Acquire).cast_const();
    // SAFETY: a note is written whole before it is published, and its block is given back below,
    // after the note was read.
    while let Some(note) = unsafe { next.as_ref() } {
        next = note.before;
        let base = note.base;
        // SAFETY: the block's start, given back once: the list was taken above.
        unsafe { super::unmap_pages(base, 0) };
    }
}

/// Let go of what the timed waits keep: their timers, and the thread-local place of a thread's
/// waiter. Their pages are kept ones ([`let_go_of_kept_pages`]).
///
/// # Safety
/// The image is being unloaded: no thread runs its code but the calling one, which makes no timed
/// wait of this crate's after.
pub unsafe fn let_go_of_timed_waits() {
    // SAFETY: the caller's contract.
    unsafe { super::let_go_of_timed_waits() }
}
