// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The allocator of a crate's unit tests ([`TestHeap`]): the system's, counting the allocations of a
//! thread that asks ([`allocations`]) or their bytes ([`bytes_taken`]), and refusing every allocation
//! of a thread that asks ([`refused`]), as a full heap would, or one of them ([`refused_at`]), or each
//! in turn ([`each_refused`]). One for the whole test binary, which names it its `#[global_allocator]`; every
//! other test runs through it uncounted and unrefused.

use core::cell::Cell;
use core::fmt::Debug;
use std::alloc::{GlobalAlloc, Layout, System};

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
pub fn refused_at<R>(given: usize, run: impl FnOnce() -> R) -> (R, bool) {
    GIVEN_BEFORE_ONE_REFUSED.with(|left| left.set(Some(given)));
    let answer = run();
    let reached = GIVEN_BEFORE_ONE_REFUSED.with(Cell::take).is_none();
    (answer, reached)
}

/// How many allocations a door asks for, each of them refused alone in a call of its own that answers
/// `full`, the call no refusal reaches answering `done`. `attempt` calls the door through
/// [`refused_at`], given the count it is handed, and makes what the door reads, and lets go of what it
/// made, with room.
///
/// # Panics
/// Where a call answers another.
pub fn each_refused<C: PartialEq + Debug>(
    done: &C,
    full: &C,
    mut attempt: impl FnMut(usize) -> (C, bool),
) -> usize {
    let mut refusals = 0;
    loop {
        let (code, reached) = attempt(refusals);
        if !reached {
            assert_eq!(&code, done, "every allocation was given");
            return refusals;
        }
        assert_eq!(&code, full, "allocation {refusals} refused");
        refusals += 1;
    }
}

/// Every allocation of the calling thread while `run` runs, counted.
pub fn allocations(run: impl FnOnce()) -> usize {
    COUNTING.with(|count| count.set(Some(0)));
    run();
    COUNTING.with(Cell::take).unwrap_or(0)
}

/// `run`'s answer, and the bytes of every allocation the calling thread asks for while it runs, those
/// it gives back meanwhile too.
pub fn bytes_taken<R>(run: impl FnOnce() -> R) -> (R, usize) {
    ADDING.with(|bytes| bytes.set(Some(0)));
    let answer = run();
    (answer, ADDING.with(Cell::take).unwrap_or(0))
}

/// `run`'s answer, every allocation the calling thread asks for while it runs refused: what a
/// door does when the heap is full, with nothing taken from it.
pub fn refused<R>(run: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = run();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// `run`'s answer, what the calling thread allocates while it runs neither refused nor counted:
/// the test binary's own reading of how it is run, which is no allocation of a door under test.
pub fn uncounted<R>(run: impl FnOnce() -> R) -> R {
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
pub struct TestHeap;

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

#[cfg(test)]
mod tests {
    use super::*;

    /// A thread that asks for a refusal gets no block, one that asks for a count has each block it
    /// asks for counted, and a block given is the system's to take back. Read of this allocator
    /// directly, whether or not the test binary names it. Turned red by a refusal that hands out a
    /// block, or a count that misses one.
    #[test]
    fn a_refusal_hands_out_nothing_and_a_count_sees_each_block() {
        let layout = Layout::new::<u64>();
        let ask = || {
            // SAFETY: a layout of a size that is not zero; a block handed out is given back with it.
            unsafe {
                let at = TestHeap.alloc(layout);
                let given = !at.is_null();
                if given {
                    TestHeap.dealloc(at, layout);
                }
                given
            }
        };
        assert!(ask(), "CONTROL: given");
        assert!(!refused(ask), "refused");
        assert!(ask(), "given again after");
        assert_eq!(allocations(|| assert!(ask() && ask())), 2);
        let (second, reached) = refused_at(1, || (ask(), ask()));
        assert_eq!(
            (second, reached),
            ((true, false), true),
            "the one after one given"
        );
    }
}
