// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The deferred-fire queue, counted by the allocator: a fire staged and drained in the steady
//! state allocates nothing of the queue's own. A subscriber's samples are staged as one fire a
//! received frame, so what the queue allocates for a fire it allocates for every frame.
//!
//! A binary of its own, because the allocator it counts with is the process's. The count is the
//! test thread's alone (a thread-local switch), so a thread of the harness that allocates while
//! the window is open moves nothing.

use wz_test_panics as _;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use wz_runtime_tokio::runtime_impl::TokioRuntime;
use wz_session_core::deferred_fire::DeferredFireQueue;

/// Counts the allocations the counting thread makes while its window is open.
struct CountingAllocator;

thread_local! {
    /// Whether this thread's allocations are counted now.
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    /// How many this thread made while they were.
    static COUNTED: Cell<usize> = const { Cell::new(0) };
}

/// One allocation, counted when the allocating thread's window is open. `try_with`, because an
/// allocation can come while the thread's locals are being torn down, and it is nobody's.
fn count_one() {
    let _ = COUNTING.try_with(|counting| {
        if counting.get() {
            let _ = COUNTED.try_with(|counted| counted.set(counted.get().saturating_add(1)));
        }
    });
}

// SAFETY: every call forwards to `System` unchanged; the only addition is a read and a write of
// thread-locals without a destructor, neither of which allocates or unwinds.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count_one();
        // SAFETY: same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// How many allocations the calling thread makes while running `f`.
fn allocations_of(f: impl FnOnce()) -> usize {
    COUNTED.with(|counted| counted.set(0));
    COUNTING.with(|counting| counting.set(true));
    f();
    COUNTING.with(|counting| counting.set(false));
    COUNTED.with(Cell::get)
}

/// A fire staged and drained, again and again, allocates nothing once the first has sized the
/// queue: the list the fires are staged in keeps its room across a drain, and so does the list of
/// the batches being run. The job is a closure that holds nothing, which a box does not allocate
/// for, so every allocation counted is the queue's. Before, each round grew a fresh job list and
/// made and freed a node of an ordered set for its batch: two allocations a fire.
#[test]
fn a_fire_staged_and_drained_in_the_steady_state_allocates_nothing_of_the_queues() {
    let queue = DeferredFireQueue::<TokioRuntime>::new();
    let serializer = <TokioRuntime as wz_runtime_core::Runtime>::new_mutex(());
    queue.stage(Box::new(|| {}));
    let (fired, _) = queue.drain_marked(&serializer);
    assert_eq!(fired, 1, "the first fire sizes the queue");
    let mut fired = 0;
    let allocated = allocations_of(|| {
        for _ in 0..100 {
            queue.stage(Box::new(|| {}));
            fired += queue.drain_marked(&serializer).0;
        }
    });
    assert_eq!(fired, 100, "every fire staged was run");
    assert_eq!(allocated, 0, "a hundred fires allocated {allocated} times");
}
