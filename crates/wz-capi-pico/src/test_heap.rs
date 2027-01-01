// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of this crate's unit tests: the system's, counting the allocations of a thread
//! that asks ([`allocations`]) or their bytes (`bytes_taken`), and refusing every allocation of a
//! thread that asks ([`refused`]), as a full heap would, or one of them ([`refused_at`]), or each in turn
//! ([`each_refused`]). One for the whole test binary, which has one allocator; every other test runs
//! through it uncounted and unrefused.

extern crate std;

use core::cell::Cell;
use std::alloc::{GlobalAlloc, Layout, System};

use crate::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY, Z_OK};

std::thread_local! {
    /// The allocations this thread made since it began counting, while it counts.
    static COUNTING: Cell<Option<usize>> = const { Cell::new(None) };
    /// The bytes of the allocations this thread asked for since it began adding them, while it does.
    static ADDING: Cell<Option<usize>> = const { Cell::new(None) };
    /// Whether every allocation this thread asks for is refused.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
    /// The allocations this thread is still given before one is refused, while it asks for that.
    static GIVEN_BEFORE_ONE_REFUSED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// `run`'s answer, the one allocation the calling thread asks for after `given` others refused
/// and every other given, and whether `run` asked for that many: a caller that counts `given` up
/// from 0 until it was not reached has met each allocation of `run` refused alone.
pub(crate) fn refused_at<R>(given: usize, run: impl FnOnce() -> R) -> (R, bool) {
    GIVEN_BEFORE_ONE_REFUSED.with(|left| left.set(Some(given)));
    let answer = run();
    let reached = GIVEN_BEFORE_ONE_REFUSED.with(Cell::take).is_none();
    (answer, reached)
}

/// How many allocations a door asks for, each of them refused alone in a call of its own that
/// answers `_Z_ERR_SYSTEM_OUT_OF_MEMORY`, the call no refusal reaches answering `Z_OK`.
/// `attempt` calls the door through [`refused_at`], given the count it is handed, and makes what
/// the door reads, and lets go of what it made, with room.
pub(crate) fn each_refused(mut attempt: impl FnMut(usize) -> (ZResult, bool)) -> usize {
    let mut refusals = 0;
    loop {
        let (code, reached) = attempt(refusals);
        if !reached {
            assert_eq!(code, Z_OK, "every allocation was given");
            return refusals;
        }
        assert_eq!(
            code, Z_ERR_SYSTEM_OUT_OF_MEMORY,
            "allocation {refusals} refused"
        );
        refusals += 1;
    }
}

/// Every allocation of the calling thread while `run` runs, counted: read by the kept query's
/// tests and by the time base's tests of the sleep the opens of a cooperative session over the
/// program's transport wait on, each over the program's transport and its time base.
#[cfg(all(feature = "time-base", feature = "app-transport"))]
pub(crate) fn allocations(run: impl FnOnce()) -> usize {
    COUNTING.with(|count| count.set(Some(0)));
    run();
    COUNTING.with(Cell::take).unwrap_or(0)
}

/// `run`'s answer, and the bytes of every allocation the calling thread asks for while it runs, those
/// it gives back meanwhile too: read by the tests of a replay subscriber's making.
#[cfg(all(
    not(wz_additional_library),
    feature = "replay-cache",
    feature = "app-transport",
    feature = "peer",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread",
    feature = "connectivity",
    feature = "time-base"
))]
pub(crate) fn bytes_taken<R>(run: impl FnOnce() -> R) -> (R, usize) {
    ADDING.with(|bytes| bytes.set(Some(0)));
    let answer = run();
    (answer, ADDING.with(Cell::take).unwrap_or(0))
}

/// `run`'s answer, every allocation the calling thread asks for while it runs refused: what a
/// door does when the heap is full, with nothing taken from it.
pub(crate) fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// `run`'s answer, what the calling thread allocates while it runs neither refused nor counted:
/// the test binary's own reading of how it is run, which is no allocation of a door under test.
pub(crate) fn uncounted<R>(run: impl FnOnce() -> R) -> R {
    let was_refusing = REFUSING.with(|refusing| refusing.replace(false));
    let was_counting = COUNTING.with(Cell::take);
    let was_adding = ADDING.with(Cell::take);
    let was_given = GIVEN_BEFORE_ONE_REFUSED.with(Cell::take);
    let answer = run();
    GIVEN_BEFORE_ONE_REFUSED.with(|left| left.set(was_given));
    COUNTING.with(|count| count.set(was_counting));
    ADDING.with(|bytes| bytes.set(was_adding));
    REFUSING.with(|refusing| refusing.set(was_refusing));
    answer
}

/// The test binary's allocator ([`allocations`], [`refused`], [`uncounted`]).
struct TestHeap;

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory; the count and the refusal are a thread's own cells.
unsafe impl GlobalAlloc for TestHeap {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = COUNTING.try_with(|count| {
            if let Some(seen) = count.get() {
                count.set(Some(seen.saturating_add(1)));
            }
        });
        let _ = ADDING.try_with(|bytes| {
            if let Some(seen) = bytes.get() {
                bytes.set(Some(seen.saturating_add(layout.size())));
            }
        });
        if REFUSING.try_with(Cell::get).unwrap_or(false) {
            return core::ptr::null_mut();
        }
        if GIVEN_BEFORE_ONE_REFUSED
            .try_with(|left| match left.get() {
                Some(0) => {
                    left.set(None);
                    true
                }
                Some(given) => {
                    left.set(Some(given - 1));
                    false
                }
                None => false,
            })
            .unwrap_or(false)
        {
            return core::ptr::null_mut();
        }
        // SAFETY: the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller's.
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: TestHeap = TestHeap;
