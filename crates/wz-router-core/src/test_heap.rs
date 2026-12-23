// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of this crate's unit-test binary: the system's, refusing every allocation of a
//! thread that asked it to ([`refused`]), as a heap that is full would. The other tests of the
//! crate run through it unrefused.
//!
//! A test asks only for the call it weighs: an assertion that fails inside [`refused`] cannot
//! allocate its message, so each assertion is made after it.
//!
//! It also counts what the calling thread took and did not give back while a call ran
//! (`kept_by`), which the router's tables are read by.

use core::cell::Cell;
use std::alloc::{GlobalAlloc, Layout, System};

/// The system's allocator, or a refusal on a thread that asked for one.
struct Refusing;

std::thread_local! {
    /// Whether every allocation this thread asks for is refused now.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
    /// The blocks and the bytes this thread took, less those it gave back.
    static KEPT: Cell<(i64, i64)> = const { Cell::new((0, 0)) };
}

/// What `run` answered, and the blocks and the bytes the calling thread took and did not give
/// back while it ran: below zero where it gave back more than it took.
#[cfg(feature = "router")]
pub(crate) fn kept_by<R>(run: impl FnOnce() -> R) -> (R, (i64, i64)) {
    let before = KEPT.with(Cell::get);
    let answer = run();
    let after = KEPT.with(Cell::get);
    (answer, (after.0 - before.0, after.1 - before.1))
}

/// Count `blocks` and `bytes` taken, below zero for given back.
fn count(blocks: i64, bytes: i64) {
    // A thread that is ending has no count left to keep.
    let _ = KEPT.try_with(|kept| {
        let (held, size) = kept.get();
        kept.set((held + blocks, size + bytes));
    });
}

/// The bytes of a layout, as they are counted: a layout is at most `isize::MAX` bytes.
fn counted(size: usize) -> i64 {
    size as i64
}

/// `run`'s answer, every allocation the calling thread asks for while it runs refused: what a
/// caller of the heap meets when the heap is full, with nothing taken from it.
pub(crate) fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

fn refusing() -> bool {
    REFUSING.try_with(Cell::get).unwrap_or(false)
}

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        count(1, counted(layout.size()));
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        count(1, counted(layout.size()));
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        count(0, counted(new_size) - counted(layout.size()));
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count(-1, -counted(layout.size()));
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;
