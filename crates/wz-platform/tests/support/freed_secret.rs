// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of a test binary that looks at each block a thread gives back, just before it is
//! given back, for the secrets the thread names: no byte is read of a block already given back.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static SECRETS: Cell<&'static [&'static [u8]]> = const { Cell::new(&[]) };
    static LEFT: Cell<usize> = const { Cell::new(0) };
}

pub struct FreedSecrets;

// SAFETY: every call is the system allocator's, with the arguments it was given. A block is handed
// out zeroed, so all of it may be read as bytes until it is given back. A growth is the trait's own,
// an `alloc`, a copy and a `dealloc`, so the block grown out of is looked at too.
unsafe impl GlobalAlloc for FreedSecrets {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        if let Ok(secrets) = SECRETS.try_with(Cell::get) {
            // SAFETY: a live block of the layout's size, the caller's until the call below.
            let block = unsafe { std::slice::from_raw_parts(at, layout.size()) };
            let holds = |secret: &&[u8]| block.windows(secret.len()).any(|bytes| bytes == *secret);
            if secrets.iter().any(holds) {
                let _ = LEFT.try_with(|left| left.set(left.get() + 1));
            }
        }
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

/// How many blocks this thread gave back while `run` ran that held one of `secrets`.
pub fn left_by(secrets: &'static [&'static [u8]], run: impl FnOnce()) -> usize {
    LEFT.with(|left| left.set(0));
    SECRETS.with(|named| named.set(secrets));
    run();
    SECRETS.with(|named| named.set(&[]));
    LEFT.with(Cell::get)
}
