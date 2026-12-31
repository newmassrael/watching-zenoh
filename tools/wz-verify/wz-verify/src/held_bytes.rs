// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The bytes of the heap a test's own thread takes and gives back, counted by the allocator of the
//! test build: how much a reading holds is then a number its test compares, and not what the machine
//! had left.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    /// What this thread took less what it gave back, and the most that was.
    static HELD: Cell<(isize, isize)> = const { Cell::new((0, 0)) };
}

struct Counted;

#[global_allocator]
static HEAP: Counted = Counted;

fn moved(by: isize) {
    // A thread that ends may give back past its own storage.
    let _ = HELD.try_with(|held| {
        let (now, most) = held.get();
        held.set((now + by, most.max(now + by)));
    });
}

// SAFETY: every call is the system allocator's, with the arguments it was made with.
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        moved(layout.size() as isize);
        System.alloc(layout)
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        moved(layout.size() as isize);
        System.alloc_zeroed(layout)
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        moved(-(layout.size() as isize));
        System.dealloc(at, layout);
    }

    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        moved(size as isize - layout.size() as isize);
        System.realloc(at, layout, size)
    }
}

/// What `run` gives, and the most bytes its thread held for it at once.
pub fn peak<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let (start, _) = HELD.get();
    HELD.set((start, start));
    let out = run();
    let (_, most) = HELD.get();
    (out, most.abs_diff(start))
}

/// The bytes `held` holds: what its drop gives back, whichever thread took them.
pub fn of<T>(held: T) -> usize {
    let (before, _) = HELD.get();
    drop(held);
    let (after, _) = HELD.get();
    before.abs_diff(after)
}
