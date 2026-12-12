// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of this crate's unit-test binary: the system's, refusing every allocation of a
//! thread that asked it to ([`refused`]), as a heap that is full would. The other tests of the
//! crate run through it unrefused.
//!
//! A test asks only for the call it weighs: an assertion that fails inside [`refused`] cannot
//! allocate its message, so each assertion is made after it. A test that weighs what a call takes
//! and gives back reads it by `weighed`, and one that refuses a call's later allocations alone
//! by `refused_after`.

use core::cell::Cell;
use std::alloc::{GlobalAlloc, Layout, System};

/// The system's allocator, or a refusal on a thread that asked for one.
struct Refusing;

std::thread_local! {
    /// Whether every allocation this thread asks for is refused now.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
    /// How many allocations this thread may still be given before every one is refused, when a
    /// test counts them (`refused_after`).
    static GIVEN_BEFORE_REFUSAL: Cell<Option<usize>> = const { Cell::new(None) };
}

#[cfg(feature = "alloc")]
std::thread_local! {
    /// The bytes this thread was given and gave back while a test weighs them (`weighed`).
    static WEIGHED: Cell<Option<Weight>> = const { Cell::new(None) };
}

/// The bytes a thread was given and gave back while [`weighed`] ran.
#[cfg(feature = "alloc")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Weight {
    /// The bytes of every allocation given.
    pub(crate) taken: usize,
    /// The bytes of every allocation given back.
    pub(crate) given_back: usize,
    /// How many allocations were given: blocks, apart from their bytes.
    pub(crate) blocks: usize,
}

/// `run`'s answer, every allocation the calling thread asks for while it runs refused: what a
/// caller of the heap meets when the heap is full, with nothing taken from it.
pub(crate) fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// `run`'s answer, the calling thread given its first `given` allocations while it runs and
/// refused every one after: what a caller meets when the heap fills partway through a call.
#[cfg(feature = "alloc")]
pub(crate) fn refused_after<R>(given: usize, run: impl FnOnce() -> R) -> R {
    GIVEN_BEFORE_REFUSAL.with(|left| left.set(Some(given)));
    let answer = run();
    GIVEN_BEFORE_REFUSAL.with(|left| left.set(None));
    answer
}

/// `run`'s answer and the bytes the calling thread was given and gave back while it ran.
#[cfg(feature = "alloc")]
pub(crate) fn weighed<R>(run: impl FnOnce() -> R) -> (R, Weight) {
    WEIGHED.with(|weight| weight.set(Some(Weight::default())));
    let answer = run();
    let weight = WEIGHED.with(|weight| weight.take()).unwrap_or_default();
    (answer, weight)
}

/// Whether the allocation being asked for is refused: every one inside [`refused`], and those past
/// the count `refused_after` gives.
fn refusing() -> bool {
    if REFUSING.try_with(Cell::get).unwrap_or(false) {
        return true;
    }
    GIVEN_BEFORE_REFUSAL
        .try_with(|left| match left.get() {
            Some(0) => true,
            Some(more) => {
                left.set(Some(more - 1));
                false
            }
            None => false,
        })
        .unwrap_or(false)
}

/// Count `bytes` taken, or with `back` given back, on a thread whose test weighs them; a `block`
/// taken counts as one allocation given, a block grown in place does not.
fn weigh(bytes: usize, back: bool, block: bool) {
    #[cfg(feature = "alloc")]
    let _ = WEIGHED.try_with(|weight| {
        if let Some(mut now) = weight.get() {
            if back {
                now.given_back += bytes;
            } else {
                now.taken += bytes;
                now.blocks += usize::from(block);
            }
            weight.set(Some(now));
        }
    });
    #[cfg(not(feature = "alloc"))]
    let _ = (bytes, back, block);
}

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory.
unsafe impl GlobalAlloc for Refusing {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        weigh(layout.size(), false, true);
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        weigh(layout.size(), false, true);
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if refusing() {
            return core::ptr::null_mut();
        }
        weigh(layout.size(), true, false);
        weigh(new_size, false, false);
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        weigh(layout.size(), true, false);
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Refusing = Refusing;
