// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The task table a heap-profile runtime owns, grown (`CoopRuntime::try_new`) or reserved
//! (`CoopRuntime::try_reserved`), against what it promises beside the static table's own tests
//! (`static_tests`): a grown table spawns the same tasks again without allocating; a reserved one
//! allocates nothing after it is made and refuses past its rows, counted; the tasks are dropped
//! with the runtime; a waker kept past the runtime still points at a cell; and the timer table,
//! reserved or grown, holds a sleep without allocating once it has the entry.
//!
//! The allocations are counted on the thread that runs the test, by the allocator below: a test
//! binary has one, and the other tests of the crate run through it uncounted.

extern crate std;

use core::cell::{Cell, RefCell};
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering};
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
use std::alloc::{GlobalAlloc, Layout, System};
use std::rc::Rc;

use wz_runtime_core::{Runtime, RuntimeError, TimeSource};

use crate::executor::{yield_now, Refusals};
use crate::kept::{Kept, KeptHold};
use crate::{ClockSource, CoopLocalSet, CoopRuntime, CoopTime, RuntimePlace, RuntimeRows};
use core::ptr::NonNull;
use wz_runtime_core::error::SpawnRefusal;

/// The allocator of this test binary: the system's, counting on a thread that asked it to.
struct Counting;

std::thread_local! {
    /// The allocations this thread made since it began counting, while it counts.
    static COUNTED: Cell<Option<usize>> = const { Cell::new(None) };
    /// Whether every allocation this thread asks for is refused, as a heap that is full would.
    static REFUSING: Cell<bool> = const { Cell::new(false) };
    /// The allocations this thread is still given before one is refused, while it asks for that.
    static GIVEN_BEFORE_ONE_REFUSED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// `f`'s answer, the one allocation this thread asks for after `given` others refused and every
/// other given, and whether `f` asked for that many: a caller that counts `given` up from 0 until
/// it was not reached has met each allocation of `f` refused alone.
#[cfg(feature = "app-link")]
pub(crate) fn refused_at<R>(given: usize, f: impl FnOnce() -> R) -> (R, bool) {
    GIVEN_BEFORE_ONE_REFUSED.with(|left| left.set(Some(given)));
    let answer = f();
    let reached = GIVEN_BEFORE_ONE_REFUSED.with(Cell::take).is_none();
    (answer, reached)
}

/// `f`'s answer, what this thread asks for while it runs neither refused nor counted towards
/// [`refused_at`]: a stand-in's own memory, inside a call of the library's under test.
#[cfg(feature = "app-link")]
pub(crate) fn given<R>(f: impl FnOnce() -> R) -> R {
    let left = GIVEN_BEFORE_ONE_REFUSED.with(Cell::take);
    let answer = f();
    GIVEN_BEFORE_ONE_REFUSED.with(|held| held.set(left));
    answer
}

/// `f`'s answer, every allocation this thread asks for while it runs refused: what a caller of
/// the heap does when the heap is full, with nothing taken from it.
pub(crate) fn refused<R>(f: impl FnOnce() -> R) -> R {
    REFUSING.with(|refusing| refusing.set(true));
    let answer = f();
    REFUSING.with(|refusing| refusing.set(false));
    answer
}

/// Whether this thread's allocation is refused now (`refused`, `refused_at`).
fn refusing() -> bool {
    let this_one = GIVEN_BEFORE_ONE_REFUSED.try_with(|left| {
        let given = left.get();
        left.set(given.and_then(|given| given.checked_sub(1)));
        given == Some(0)
    });
    this_one.unwrap_or(false) || REFUSING.try_with(Cell::get).unwrap_or(false)
}

fn note() {
    let _ = COUNTED.try_with(|counted| {
        if let Some(n) = counted.get() {
            counted.set(Some(n + 1));
        }
    });
}

// SAFETY: every call is the system allocator's, with the arguments it was given, or a refusal
// (null), which hands out no memory.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        if refusing() {
            return core::ptr::null_mut();
        }
        // SAFETY: the caller's contract, passed on.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        if refusing() {
            return core::ptr::null_mut();
        }
        // SAFETY: as above.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        if refusing() {
            return core::ptr::null_mut();
        }
        // SAFETY: as above.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: as above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// `f`'s answer and the allocations this thread made running it.
pub(crate) fn allocations<R>(f: impl FnOnce() -> R) -> (R, usize) {
    COUNTED.with(|counted| counted.set(Some(0)));
    let answer = f();
    let made = COUNTED.with(|counted| counted.replace(None)).unwrap_or(0);
    (answer, made)
}

/// A clock that does not move.
struct Still;

impl ClockSource for Still {
    fn now_us(&self) -> u64 {
        0
    }
}

/// A value that counts its own drops into a static of the test.
struct Counted(&'static AtomicU32);

impl Drop for Counted {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// A waker that does nothing.
fn noop_waker() -> Waker {
    const VTABLE: RawWakerVTable = RawWakerVTable::new(
        |_| RawWaker::new(core::ptr::null(), &VTABLE),
        |_| {},
        |_| {},
        |_| {},
    );
    // SAFETY: every function of the vtable ignores its data pointer.
    unsafe { Waker::from_raw(RawWaker::new(core::ptr::null(), &VTABLE)) }
}

/// Poll `handle` once with a waker that does nothing.
fn poll_once<F: Future + Unpin>(handle: &mut F) -> Poll<F::Output> {
    let waker = noop_waker();
    let mut cx = Context::from_waker(&waker);
    Pin::new(handle).poll(&mut cx)
}

/// A task that never ends and yields every turn.
async fn forever() {
    loop {
        yield_now().await;
    }
}

#[test]
fn a_grown_table_spawns_the_same_task_again_without_allocating() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let round = |n: u32| {
        let handle = local.spawn_local(async move {
            yield_now().await;
            n + 1
        });
        local.block_on_local(handle).expect("not cancelled")
    };
    // The first task makes the table's first chunk and its cell's bytes.
    assert_eq!(round(1), 2);
    let (answers, made) = allocations(|| (round(2), round(3)));
    assert_eq!(answers, (3, 4));
    assert_eq!(
        made, 0,
        "a task that fits a free cell's bytes is written there: the spawn, the passes and the \
         read of its handle allocate nothing"
    );
    assert_eq!(runtime.task_refusals(), Refusals::default());
}

#[test]
fn a_grown_table_grows_past_its_first_chunk_and_never_refuses() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let handles: std::vec::Vec<_> = (0..10).map(|_| local.spawn_local(forever())).collect();
    assert_eq!(local.live_local_task_count(), 10);
    assert!(handles.iter().all(|handle| !handle.is_finished()));
    local.run_until_idle();
    assert_eq!(
        local.live_local_task_count(),
        10,
        "every task is still running"
    );
    assert_eq!(runtime.task_refusals(), Refusals::default());
    for handle in &handles {
        handle.abort();
    }
    local.run_until_idle();
    drop(handles);
    assert_eq!(local.live_local_task_count(), 0);
    assert_eq!(runtime.live_task_count(), 0, "every cell is free");
}

/// A task that spawns another while it is polled, on a table whose cells are all taken: the
/// table grows under the pass that polls it, and the new task runs.
#[test]
fn a_task_spawned_from_inside_a_poll_grows_the_table_under_the_pass() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    // Seven fill the first chunk (four cells) and all of the second (four) but the outer task's
    // cell, so the inner task finds none free.
    let fillers: std::vec::Vec<_> = (0..7).map(|_| local.spawn_local(forever())).collect();
    let inner_set = local.clone();
    let outer = local.spawn_local(async move {
        let inner = inner_set.spawn_local(async { 40u32 });
        inner.await.expect("the inner task ran") + 2
    });
    assert_eq!(local.block_on_local(outer).expect("ran"), 42);
    assert!(
        runtime.task_refusals() == Refusals::default() && local.live_local_task_count() == 7,
        "the inner task took a cell of a third chunk and is gone; the fillers run"
    );
    for filler in &fillers {
        filler.abort();
    }
    local.run_until_idle();
    drop(fillers);
    assert_eq!(runtime.live_task_count(), 0);
}

#[test]
fn a_reserved_table_takes_its_rows_and_refuses_one_more_counted() {
    let runtime = CoopRuntime::try_reserved(
        Still,
        RuntimeRows {
            tasks: 2,
            task_bytes: 128,
            timers: 1,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let first = local.try_spawn_local(forever()).expect("a cell");
    let second = local.try_spawn_local(forever()).expect("a cell");
    let Err(refused) = local.try_spawn_local(async { 3u8 }) else {
        panic!("both cells are taken");
    };
    assert_eq!(refused.why, SpawnRefusal::NoTaskCell);
    assert_eq!(
        runtime.task_refusals().no_task_cell,
        1,
        "the refusal is counted"
    );

    // The form that cannot fail answers a handle that reads `Shutdown`, counted too.
    let mut shut = local.spawn_local(async { 4u8 });
    assert!(shut.is_finished());
    assert!(matches!(
        poll_once(&mut shut),
        Poll::Ready(Err(RuntimeError::Shutdown))
    ));
    assert_eq!(runtime.task_refusals().no_task_cell, 2);
    // As does the runtime contract's spawn.
    let mut contract = runtime.spawn(async { 5u8 });
    assert!(matches!(
        poll_once(&mut contract),
        Poll::Ready(Err(RuntimeError::Shutdown))
    ));
    assert_eq!(runtime.task_refusals().no_task_cell, 3);
    assert_eq!(runtime.task_refusals().too_large, 0);
    assert_eq!(runtime.live_task_count(), 2, "a refusal takes no cell");

    // A cell comes back when its task is aborted, swept and its handle is gone.
    first.abort();
    local.run_until_idle();
    drop(first);
    let again = local
        .try_spawn_local(async { 6u8 })
        .expect("the freed cell");
    assert_eq!(local.block_on_local(again).expect("ran"), 6);
    drop(second);
}

#[test]
fn a_reserved_table_refuses_a_task_one_byte_larger_than_its_cells() {
    // Written as a function returning a future because that is the form `cell_bytes_of` names.
    #[allow(clippy::manual_async_fn)]
    fn task(a: u64, b: [u8; 100]) -> impl Future<Output = u32> {
        async move {
            yield_now().await;
            (a as u32) + u32::from(b[0])
        }
    }
    const BYTES: usize = crate::executor::cell_bytes_of(task);
    let fits = CoopRuntime::try_reserved(
        Still,
        RuntimeRows {
            tasks: 1,
            task_bytes: BYTES,
            timers: 1,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&fits).expect("the heap has room");
    let handle = local
        .try_spawn_local(task(3, [4; 100]))
        .expect("a cell of exactly its bytes");
    assert_eq!(local.block_on_local(handle).expect("ran"), 7);

    let short = CoopRuntime::try_reserved(
        Still,
        RuntimeRows {
            tasks: 1,
            task_bytes: BYTES - 1,
            timers: 1,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&short).expect("the heap has room");
    assert!(matches!(
        local.try_spawn_local(task(3, [4; 100])),
        Err(refused) if refused.why == SpawnRefusal::TooLarge
    ));
    assert_eq!(short.task_refusals().too_large, 1);
    assert_eq!(short.task_refusals().no_task_cell, 0);
    assert_eq!(short.live_task_count(), 0, "a refusal takes no cell");
}

#[test]
fn a_reserved_runtime_allocates_when_it_is_made_and_never_after() {
    let (runtime, made) = allocations(|| {
        CoopRuntime::try_reserved(
            Still,
            RuntimeRows {
                tasks: 3,
                task_bytes: 256,
                timers: 1,
            },
        )
        .expect("the heap has room")
    });
    assert!(made > 0, "the table is reserved when the runtime is made");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let ((), made) = allocations(|| {
        for round in 0..3u32 {
            let answer = local
                .try_spawn_local(async move {
                    yield_now().await;
                    round
                })
                .expect("a cell");
            let spinner = local.try_spawn_local(forever()).expect("a cell");
            // Held to the round's end, so its cell is the runtime contract's until then.
            let _contract = runtime.spawn(async move { round });
            assert_eq!(local.block_on_local(answer).expect("ran"), round);
            spinner.abort();
            local.run_until_idle();
            drop(spinner);
        }
    });
    assert_eq!(made, 0, "spawns, passes, aborts and reads take no memory");
    assert_eq!(runtime.task_refusals(), Refusals::default());
}

#[test]
fn the_rows_say_the_bytes_a_reserved_table_takes() {
    let rows = RuntimeRows {
        tasks: 3,
        task_bytes: 100,
        timers: 2,
    };
    let cell = core::mem::size_of::<crate::executor::TaskCell>();
    let entry = core::mem::size_of::<crate::timer::TimerSlot>();
    assert_eq!(
        rows.reserved_bytes(),
        3 * (112 + cell) + 2 * entry,
        "each cell's bytes rounded to 16, its bookkeeping, and each timer entry"
    );
    let none = RuntimeRows {
        tasks: 0,
        task_bytes: 4096,
        timers: 0,
    };
    assert_eq!(none.reserved_bytes(), 0);
}

/// A clock a test moves by hand. One per test, so it is a static of the test.
struct Hand(&'static AtomicU64);

impl ClockSource for Hand {
    fn now_us(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A task of `local` that sleeps `ms` on `runtime`'s clock and answers `answer`.
fn sleeper(
    runtime: &CoopRuntime<Hand>,
    local: &CoopLocalSet<Hand>,
    ms: u64,
    answer: u32,
) -> crate::CoopLocalJoinHandle<u32> {
    let time = CoopTime::new(runtime);
    local.spawn_local(async move {
        time.sleep(ms).await;
        answer
    })
}

/// A clock a test moves by hand that counts how often it is read. One per test, so its two words
/// are statics of the test.
struct ReadCountingClock(&'static AtomicU64, &'static AtomicUsize);

impl ClockSource for ReadCountingClock {
    fn now_us(&self) -> u64 {
        self.1.fetch_add(1, Ordering::SeqCst);
        self.0.load(Ordering::SeqCst)
    }
}

/// A pass over the ready tasks reads no clock and wakes no timer, though one is due; a pass given
/// a time wakes the timers due by it, so the sleep ends. CONTROL: a pass that looks at the timers
/// itself reads the clock once. Turned red by a ready pass that reads the clock or wakes the timers
/// by its own reading, or a pass given a time that does not wake what is due by it.
#[test]
fn a_pass_over_the_ready_tasks_reads_no_clock() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    static READS: AtomicUsize = AtomicUsize::new(0);
    let runtime = CoopRuntime::try_new(ReadCountingClock(&NOW, &READS)).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let time = CoopTime::new(&runtime);
    let task = local.spawn_local(async move {
        time.sleep(5).await;
        3u32
    });
    local.run_until_idle();
    assert_eq!(
        runtime.timers().pending_count(),
        1,
        "the sleep took an entry"
    );
    NOW.store(10_000, Ordering::SeqCst);

    let before = READS.load(Ordering::SeqCst);
    local.run_ready(None);
    assert_eq!(
        READS.load(Ordering::SeqCst) - before,
        0,
        "a pass over the ready tasks reads no clock"
    );
    assert_eq!(
        runtime.timers().pending_count(),
        1,
        "and wakes no timer, though it is due"
    );
    assert!(!task.is_finished(), "the sleeper was not polled");

    local.run_ready(Some(10_000));
    assert_eq!(
        runtime.timers().pending_count(),
        0,
        "the pass at a time woke it"
    );
    assert!(task.is_finished(), "and its task ran in the same pass");

    let before = READS.load(Ordering::SeqCst);
    local.run_until_idle();
    assert_eq!(
        READS.load(Ordering::SeqCst) - before,
        1,
        "CONTROL: a pass that looks at the timers reads the clock once"
    );
}

#[test]
fn a_reserved_timer_table_refuses_counted_and_the_sleep_still_ends_by_polling() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let runtime = CoopRuntime::try_reserved(
        Hand(&NOW),
        RuntimeRows {
            tasks: 3,
            task_bytes: 256,
            timers: 1,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    assert_eq!(runtime.timers().capacity(), 1);
    let first = sleeper(&runtime, &local, 5, 1);
    let second = sleeper(&runtime, &local, 5, 2);
    local.run_until_idle();
    assert_eq!(runtime.timers().pending_count(), 1, "one entry, taken");
    assert!(
        runtime.timer_refusals() >= 1,
        "the second sleep was refused an entry and counted"
    );
    assert_eq!(
        runtime.timers().capacity(),
        1,
        "a reserved table does not grow"
    );
    NOW.store(10_000, Ordering::SeqCst);
    assert_eq!(local.block_on_local(first).expect("by its deadline"), 1);
    assert_eq!(
        local
            .block_on_local(second)
            .expect("by polling, then by its deadline"),
        2
    );
    assert_eq!(runtime.timers().pending_count(), 0);
}

#[test]
fn a_reserved_runtime_takes_no_memory_for_a_sleep() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let runtime = CoopRuntime::try_reserved(
        Hand(&NOW),
        RuntimeRows {
            tasks: 2,
            task_bytes: 256,
            timers: 2,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let (answer, made) = allocations(|| {
        let handle = sleeper(&runtime, &local, 5, 9);
        local.run_until_idle();
        assert_eq!(runtime.timers().pending_count(), 1);
        NOW.store(10_000, Ordering::SeqCst);
        local.block_on_local(handle).expect("by its deadline")
    });
    assert_eq!(answer, 9);
    assert_eq!(made, 0, "the sleep's entry is one of the table's");
    assert_eq!(runtime.timer_refusals(), 0);
}

/// The task an image hosts alone: it sleeps a millisecond `rounds` times, one sleep at a time,
/// and answers how many it slept. An `async fn`, as an image writes its task, so the count of its
/// cell below is the one an image takes of its own.
async fn sleeps_in_turn(time: CoopTime<Hand>, rounds: u32) -> u32 {
    let mut slept: u32 = 0;
    for _ in 0..rounds {
        time.sleep(1).await;
        slept = slept.saturating_add(1);
    }
    slept
}

/// A runtime made for one task (`CoopRuntime::try_reserved_for_one`), its cell of the bytes
/// `cell_bytes_of` counts for the task's `async fn` and one timer entry, hosts that task through
/// the runtime contract's spawn: each sleep takes the entry the one before it gave back and is
/// woken by its deadline, none is refused an entry, and nothing allocates after the making. A
/// second task while the first holds the cell is refused for want of a cell, and the same task in
/// a cell one byte short as too large, each counted. The form the MCU demo image makes its runtime
/// in. Turned red by a count of an `async fn`'s cell that is not what a spawn checks it against,
/// a woken sleep that keeps its entry (the next one refused it), or a table of one cell that takes
/// a second task.
#[test]
fn a_runtime_made_for_one_task_hosts_it_and_its_sleeps_in_one_timer_row() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    const BYTES: usize = crate::executor::cell_bytes_of(sleeps_in_turn);
    let rows = RuntimeRows {
        tasks: 1,
        task_bytes: BYTES,
        timers: 1,
    };
    let runtime = CoopRuntime::try_reserved_for_one(Hand(&NOW), rows).expect("the heap has room");
    let (answer, made) = allocations(|| {
        let mut handle = runtime.spawn(sleeps_in_turn(CoopTime::new(&runtime), 3));
        let mut second = runtime.spawn(async { 0u32 });
        assert!(
            matches!(
                poll_once(&mut second),
                Poll::Ready(Err(RuntimeError::Shutdown))
            ),
            "the one cell is taken"
        );
        for round in 1..=3u64 {
            runtime.run_until_idle();
            assert_eq!(
                runtime.timers().pending_count(),
                1,
                "the sleep took the entry"
            );
            NOW.store(round * 1_000, Ordering::SeqCst);
        }
        runtime.run_until_idle();
        poll_once(&mut handle)
    });
    assert!(
        matches!(answer, Poll::Ready(Ok(3))),
        "every sleep ended by its deadline"
    );
    assert_eq!(made, 0, "a spawn, its sleeps and its passes take no memory");
    assert_eq!(
        runtime.timer_refusals(),
        0,
        "each sleep found the entry the last gave back"
    );
    assert_eq!(
        runtime.timers().capacity(),
        1,
        "the timer table is not grown"
    );
    assert_eq!(runtime.timers().pending_count(), 0);
    assert_eq!(
        runtime.task_refusals(),
        Refusals {
            no_task_cell: 1,
            ..Refusals::default()
        },
        "the second task, counted"
    );
    assert_eq!(
        runtime.live_task_count(),
        0,
        "its result read and its handle gone, the cell is free"
    );

    let short = CoopRuntime::try_reserved_for_one(
        Hand(&NOW),
        RuntimeRows {
            task_bytes: BYTES - 1,
            ..rows
        },
    )
    .expect("the heap has room");
    let mut refused = short.spawn(sleeps_in_turn(CoopTime::new(&short), 1));
    assert!(matches!(
        poll_once(&mut refused),
        Poll::Ready(Err(RuntimeError::Shutdown))
    ));
    assert_eq!(
        short.task_refusals(),
        Refusals {
            too_large: 1,
            ..Refusals::default()
        },
        "a cell one byte short of the count"
    );
    assert_eq!(short.live_task_count(), 0, "a refusal takes no cell");
}

#[test]
fn a_timeout_holds_its_future_in_place_and_takes_no_memory() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let runtime = CoopRuntime::try_reserved(
        Hand(&NOW),
        RuntimeRows {
            tasks: 1,
            task_bytes: 256,
            timers: 1,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let (elapsed, made) = allocations(|| {
        let time = CoopTime::new(&runtime);
        let handle = local.spawn_local(async move { time.timeout(2, forever()).await.is_err() });
        local.run_until_idle();
        NOW.store(5_000, Ordering::SeqCst);
        local.block_on_local(handle).expect("not cancelled")
    });
    assert!(elapsed, "the deadline passed before the inner future ended");
    assert_eq!(
        made, 0,
        "the inner future lies in the timeout, in the task's cell"
    );
}

#[test]
fn a_grown_timer_table_takes_every_sleep_and_reuses_its_entries() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let runtime = CoopRuntime::try_new(Hand(&NOW)).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let round = |deadline_ms: u64| {
        let handles: std::vec::Vec<_> = (0..5u32)
            .map(|n| sleeper(&runtime, &local, deadline_ms, n))
            .collect();
        local.run_until_idle();
        assert_eq!(
            runtime.timers().pending_count(),
            5,
            "every sleep has an entry"
        );
        NOW.fetch_add(deadline_ms * 1000 + 1, Ordering::SeqCst);
        handles
            .into_iter()
            .map(|handle| local.block_on_local(handle).expect("by its deadline"))
            .sum::<u32>()
    };
    assert_eq!(round(5), 10);
    assert_eq!(runtime.timer_refusals(), 0, "a grown table refuses none");
    assert_eq!(runtime.timers().capacity(), 5);
    assert_eq!(runtime.timers().pending_count(), 0);
    // The same sleeps again find the entries and the cells free: the table does not grow, and
    // nothing but the list of handles this test keeps is allocated.
    let (sum, made) = allocations(|| round(10));
    assert_eq!(sum, 10);
    assert_eq!(runtime.timers().capacity(), 5);
    assert_eq!(
        made, 1,
        "the test's own list of five handles, and nothing of the runtime's"
    );
}

#[test]
fn dropping_the_runtime_drops_its_tasks_and_their_handles_read_cancelled() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let guard = Counted(&DROPS);
    let mut handle = local.spawn_local(async move {
        let _guard = guard;
        forever().await;
    });
    local.run_until_idle();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        0,
        "alive while the runtime is"
    );
    drop(local);
    drop(runtime);
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the task went with the runtime"
    );
    assert!(handle.is_finished());
    assert!(matches!(
        poll_once(&mut handle),
        Poll::Ready(Err(RuntimeError::JoinCancelled))
    ));
}

/// A clock that does not move and counts its drops into a static of the test: the runtime that
/// holds it is gone when it is.
struct Released(&'static AtomicU32);

impl ClockSource for Released {
    fn now_us(&self) -> u64 {
        0
    }
}

impl Drop for Released {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// The table keeps no task past its local set, whichever way the table was made: a task that holds
/// a handle of the runtime goes with its set, so the runtime, and its clock, go with the last
/// handle outside the table. Were the table to keep the task, the task's handle would keep the
/// runtime, and the runtime the task, for as long as the process.
#[test]
fn a_runtime_whose_task_holds_it_is_let_go_with_the_last_handle_outside_its_table() {
    static RELEASED: AtomicU32 = AtomicU32::new(0);
    const ROWS: RuntimeRows = RuntimeRows {
        tasks: 2,
        task_bytes: 256,
        timers: 1,
    };
    type Make = fn() -> CoopRuntime<Released>;
    let makers: [(&str, Make); 2] = [
        ("grown", || {
            CoopRuntime::try_new(Released(&RELEASED)).expect("the heap has room")
        }),
        ("reserved", || {
            CoopRuntime::try_reserved(Released(&RELEASED), ROWS).expect("the heap has room")
        }),
    ];
    for (kind, make) in makers {
        let before = RELEASED.load(Ordering::SeqCst);
        let runtime = make();
        let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
        let held = runtime.clone();
        let task = local
            .try_spawn_local(async move {
                let _runtime = held;
                forever().await;
            })
            .expect("a cell");
        local.run_until_idle();
        drop(task);
        drop(runtime);
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            before,
            "{kind}: the local set still holds the runtime"
        );
        drop(local);
        assert_eq!(
            RELEASED.load(Ordering::SeqCst),
            before + 1,
            "{kind}: the runtime went with the set its task was on, though the task held it"
        );
    }
}

/// A session's task holds a handle of the runtime, so the runtime's table alone would keep it, and
/// what it reads with, for good: its set's last handle takes it, and another set's tasks stay.
#[test]
fn dropping_a_local_set_drops_its_tasks_while_the_runtime_lives() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let first = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let second = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let held = runtime.clone();
    let guard = Counted(&DROPS);
    let mut gone = first.spawn_local(async move {
        let _runtime = held;
        let _guard = guard;
        forever().await;
    });
    let stays = second.spawn_local(forever());
    second.run_until_idle();
    assert_eq!(DROPS.load(Ordering::SeqCst), 0, "alive while its set is");
    drop(first);
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the set's task went with the set, though it held the runtime"
    );
    assert!(matches!(
        poll_once(&mut gone),
        Poll::Ready(Err(RuntimeError::JoinCancelled))
    ));
    assert!(!stays.is_finished(), "another set's task stays");
    assert_eq!(second.live_local_task_count(), 1);
    stays.abort();
    second.run_until_idle();
    drop(stays);
    assert_eq!(runtime.live_task_count(), 0);
}

#[test]
fn a_waker_kept_past_the_runtime_still_points_at_a_cell() {
    let kept: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let stash = Rc::clone(&kept);
    let handle = local.spawn_local(core::future::poll_fn(move |cx| {
        *stash.borrow_mut() = Some(cx.waker().clone());
        Poll::<()>::Pending
    }));
    local.run_until_idle();
    drop(handle);
    drop(local);
    drop(runtime);
    let waker = kept.borrow_mut().take().expect("the task kept its waker");
    // The table is held by the waker's count: waking it raises a flag of a cell that is still
    // there, and the last count frees it.
    let twin = waker.clone();
    assert!(twin.will_wake(&waker));
    twin.wake();
    waker.wake_by_ref();
    drop(waker);
}

/// How many times the memory of a placed runtime's span was given back, in
/// `a_runtime_that_hosts_no_task_holds_no_cell_and_refuses_a_spawn`.
static TASKLESS_GIVEN_BACK: AtomicU32 = AtomicU32::new(0);

/// What the last count of that span's memory does: it records that it ran.
unsafe fn taskless_given_back(_kept: NonNull<Kept>) {
    TASKLESS_GIVEN_BACK.fetch_add(1, Ordering::SeqCst);
}

/// A runtime placed for an engine that hosts no task lays out no cell whatever its rows' count,
/// spanning what one placed for one task of none does, refuses a spawn for want of a cell,
/// counted, polls nothing, and gives its memory back when its last holder lets go. Turned red by
/// a form that lays out a cell for the rows' count, or that answers a spawn otherwise than a
/// table of one cell that holds none.
#[test]
fn a_runtime_that_hosts_no_task_holds_no_cell_and_refuses_a_spawn() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let rows = RuntimeRows {
        tasks: 1,
        task_bytes: 256,
        timers: 0,
    };
    let layout = CoopRuntime::<Hand>::placed_layout(rows).expect("a span of these rows");
    assert_eq!(
        Some(layout),
        CoopRuntime::<Hand>::placed_layout(RuntimeRows { tasks: 0, ..rows }),
        "the span of no task, whatever the rows' count"
    );
    // SAFETY: the layout is not of zero bytes: it holds the runtime's state.
    let span = NonNull::new(unsafe { std::alloc::alloc(layout) }).expect("the host has the memory");
    let memory = NonNull::from(std::boxed::Box::leak(std::boxed::Box::new(Kept::new(
        taskless_given_back,
    ))));
    // SAFETY: the memory's count of one holder, made just above, is the test's, handed over once.
    let hold = unsafe { KeptHold::of(memory) };
    // SAFETY: the span is the layout's bytes, used by nothing else while a count of its memory is
    // held.
    let place = unsafe { RuntimePlace::new(span, layout.size(), hold.clone()) };
    let (runtime, local) = CoopRuntime::placed(Hand(&NOW), rows, place).expect("the span fits");
    assert_eq!(
        local
            .try_spawn_local(async { 1u8 })
            .map(|_| ())
            .map_err(|refused| refused.why),
        Err(SpawnRefusal::NoTaskCell),
        "no cell for any task"
    );
    assert_eq!(
        runtime.task_refusals(),
        Refusals {
            no_task_cell: 1,
            too_large: 0,
            heap_refused: 0,
        }
    );
    local.run_until_idle();
    assert_eq!(
        local.live_local_task_count(),
        0,
        "nothing was placed to run"
    );
    drop(local);
    drop(runtime);
    // The memory's own holder lets go of its count.
    drop(hold);
    assert_eq!(
        TASKLESS_GIVEN_BACK.load(Ordering::SeqCst),
        1,
        "the last holder gives the memory back"
    );
    // SAFETY: the memory's last count ran; the span and the count are freed once, here.
    unsafe {
        std::alloc::dealloc(span.as_ptr(), layout);
        drop(std::boxed::Box::from_raw(memory.as_ptr()));
    }
}

/// How many times the memory of a laid runtime's span was given back, in
/// `a_runtime_laid_in_its_span_is_made_untested_and_a_short_span_is_refused_by_placed`.
static LAID_GIVEN_BACK: AtomicU32 = AtomicU32::new(0);

/// What the last count of that span's memory does: it records that it ran.
unsafe fn laid_given_back(_kept: NonNull<Kept>) {
    LAID_GIVEN_BACK.fetch_add(1, Ordering::SeqCst);
}

/// A runtime laid in the span its owner laid out of its layout (`CoopRuntime::placed_laid`) is the
/// runtime `placed` makes there: it refuses a spawn for want of a cell and gives its memory back
/// when its last holder lets go. CONTROL: `placed`, which tests the span, refuses one a byte short
/// of the layout. Turned red by a laid runtime made otherwise than a placed one, or a `placed`
/// that no longer tests its span.
#[test]
fn a_runtime_laid_in_its_span_is_made_untested_and_a_short_span_is_refused_by_placed() {
    static NOW: AtomicU64 = AtomicU64::new(0);
    let rows = RuntimeRows {
        tasks: 1,
        task_bytes: 256,
        timers: 0,
    };
    let layout = CoopRuntime::<Hand>::placed_layout(rows).expect("a span of these rows");
    // SAFETY: the layout is not of zero bytes: it holds the runtime's state.
    let span = NonNull::new(unsafe { std::alloc::alloc(layout) }).expect("the host has the memory");
    let memory = NonNull::from(std::boxed::Box::leak(std::boxed::Box::new(Kept::new(
        laid_given_back,
    ))));
    // SAFETY: the memory's count of one holder, made just above, is the test's, handed over once.
    let hold = unsafe { KeptHold::of(memory) };
    // SAFETY: the span is the layout's bytes, used by nothing else while a count of its memory is
    // held; the place is refused before anything is written.
    let short = unsafe { RuntimePlace::new(span, layout.size() - 1, hold.clone()) };
    assert!(
        CoopRuntime::placed(Hand(&NOW), rows, short).is_none(),
        "CONTROL: a span short of the layout"
    );
    // SAFETY: as above, the whole layout.
    let place = unsafe { RuntimePlace::new(span, layout.size(), hold.clone()) };
    // SAFETY: the span holds the layout of `rows`, on its alignment (the allocator's).
    let (runtime, local) = unsafe { CoopRuntime::placed_laid(Hand(&NOW), rows, place) };
    assert_eq!(
        local
            .try_spawn_local(async { 1u8 })
            .map(|_| ())
            .map_err(|refused| refused.why),
        Err(SpawnRefusal::NoTaskCell),
        "no cell for any task"
    );
    drop(local);
    drop(runtime);
    drop(hold);
    assert_eq!(
        LAID_GIVEN_BACK.load(Ordering::SeqCst),
        1,
        "the last holder gives the memory back"
    );
    // SAFETY: the memory's last count ran; the span and the count are freed once, here.
    unsafe {
        std::alloc::dealloc(span.as_ptr(), layout);
        drop(std::boxed::Box::from_raw(memory.as_ptr()));
    }
}

/// A runtime made of the heap with its local set, the twin of a placed one, hosts no task, as one
/// placed does: it refuses a spawn for want of a cell, counted, and polls nothing; a runtime made
/// for one task runs it. Turned red by the twin given the rows' cells.
#[test]
fn a_runtime_made_of_the_heap_with_its_set_hosts_no_task() {
    let rows = RuntimeRows {
        tasks: 1,
        task_bytes: 256,
        timers: 0,
    };
    let (runtime, local) = CoopRuntime::try_unplaced(Still, rows).expect("the heap has room");
    assert_eq!(
        local
            .try_spawn_local(async { 1u8 })
            .map(|_| ())
            .map_err(|refused| refused.why),
        Err(SpawnRefusal::NoTaskCell),
        "no cell for any task"
    );
    assert_eq!(
        runtime.task_refusals().no_task_cell,
        1,
        "the refusal is counted"
    );
    local.run_until_idle();
    assert_eq!(
        local.live_local_task_count(),
        0,
        "nothing was placed to run"
    );
    let one = CoopRuntime::try_reserved_for_one(Still, rows).expect("the heap has room");
    let local = CoopLocalSet::try_new(&one).expect("the heap has room");
    assert!(
        local.try_spawn_local(async { 1u8 }).is_ok(),
        "CONTROL: a runtime made for one task takes it"
    );
    local.run_until_idle();
}

/// A runtime the heap has no room for is not made, whichever making is asked, and the same
/// making with the heap's memory is. Turned red by a making that ends the process on the refusal,
/// of its state or of its task cells, where it answers none.
#[test]
fn a_runtime_the_heap_has_no_room_for_is_not_made() {
    let rows = RuntimeRows {
        tasks: 2,
        task_bytes: 64,
        timers: 2,
    };
    assert!(refused(|| CoopRuntime::try_new(Still)).is_none());
    assert!(refused(|| CoopRuntime::try_reserved(Still, rows)).is_none());
    assert!(refused(|| CoopRuntime::try_reserved_for_one(Still, rows)).is_none());
    assert!(refused(|| CoopRuntime::try_taskless(Still, rows)).is_none());
    assert!(refused(|| CoopRuntime::try_unplaced(Still, rows)).is_none());
    assert!(CoopRuntime::try_new(Still).is_some());
    assert!(CoopRuntime::try_taskless(Still, rows).is_some());
    assert!(CoopRuntime::try_unplaced(Still, rows).is_some());
}

/// A spawn on a grown table whose cells the heap refuses is refused as the heap's, counted apart
/// from a task too large, and ends nothing; the same spawn with the heap's memory takes a cell.
/// Turned red by a refusal that ends the program, or one named or counted as a task too large.
#[test]
fn a_spawn_whose_cell_bytes_the_heap_refuses_is_refused_as_the_heaps() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let spawned = refused(|| {
        local
            .try_spawn_local(async { 1u8 })
            .map(drop)
            .map_err(|refused| refused.why)
    });
    assert_eq!(spawned, Err(SpawnRefusal::HeapRefused));
    assert_eq!(
        runtime.task_refusals(),
        Refusals {
            no_task_cell: 0,
            too_large: 0,
            heap_refused: 1,
        }
    );
    assert!(
        local.try_spawn_local(async { 1u8 }).is_ok(),
        "CONTROL: with the heap's memory the cell takes the task"
    );
}

/// A value the heap refuses its memory is handed back, and the same value with the heap's memory
/// is held. Turned red by a try that ends the program, or drops the value it was refused.
#[test]
fn a_value_the_heap_refuses_is_handed_back() {
    let back = refused(|| crate::kept::Shared::try_boxed(7u32));
    assert!(matches!(back, Err(7)), "the value comes back");
    let held = crate::kept::Shared::try_boxed(7u32);
    assert!(held.is_ok_and(|held| *held == 7), "CONTROL: held");
}

/// A task no handle waits for is over in the pass that polls it: its cell is free when the pass
/// returns, whether its output had something to drop (dropped once, then freed) or nothing (freed
/// in the section that settles it).
#[test]
fn a_pass_frees_the_cells_of_tasks_no_handle_waits_for_and_drops_their_output_once() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    let runtime = CoopRuntime::try_reserved(
        Still,
        RuntimeRows {
            tasks: 2,
            task_bytes: 256,
            timers: 0,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    drop(local.spawn_local(async { Counted(&DROPS) }));
    drop(local.spawn_local(async { 7u32 }));
    assert_eq!(runtime.live_task_count(), 2);
    local.run_until_idle();
    assert_eq!(
        DROPS.load(Ordering::SeqCst),
        1,
        "the output no handle reads is dropped, once"
    );
    assert_eq!(runtime.live_task_count(), 0, "both cells are free");
}

/// The cell of a task that ended with no handle is free before the pass polls the next cell: a
/// task there that spawns finds it, on a table with no other.
#[test]
fn a_cell_the_pass_freed_is_free_for_a_task_the_next_cell_spawns() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    let runtime = CoopRuntime::try_reserved(
        Still,
        RuntimeRows {
            tasks: 2,
            task_bytes: 256,
            timers: 0,
        },
    )
    .expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    drop(local.spawn_local(async { Counted(&DROPS) }));
    let inner = local.clone();
    let spawner = local.spawn_local(async move { inner.try_spawn_local(async { 5u8 }).is_ok() });
    local.run_until_idle();
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert!(
        local.block_on_local(spawner).expect("not cancelled"),
        "the first task's cell was free when the second task spawned"
    );
    assert_eq!(runtime.task_refusals(), Refusals::default());
}

/// A task waiting on the handle of the task in the cell before it is woken by the section that
/// settles that task, after the section looked at its own cell: it is looked at again and polled
/// in the same pass, and reads the output.
#[test]
fn a_task_waiting_on_the_cell_before_it_reads_the_output_in_the_same_pass() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let go = Rc::new(Cell::new(false));
    let parked: Rc<RefCell<Option<Waker>>> = Rc::new(RefCell::new(None));
    let (gate, stash) = (Rc::clone(&go), Rc::clone(&parked));
    let first = local.spawn_local(core::future::poll_fn(move |cx| {
        if gate.get() {
            Poll::Ready(20u32)
        } else {
            *stash.borrow_mut() = Some(cx.waker().clone());
            Poll::Pending
        }
    }));
    let waiter = local.spawn_local(async move { first.await.expect("not cancelled") + 1 });
    local.run_until_idle();
    assert!(!waiter.is_finished(), "the first task waits for its gate");
    go.set(true);
    parked
        .borrow_mut()
        .take()
        .expect("the first task parked its waker")
        .wake();
    local.run_until_idle();
    assert!(
        waiter.is_finished(),
        "the waiter was polled in the pass that ended the task it waits on"
    );
    assert_eq!(local.block_on_local(waiter).expect("not cancelled"), 21);
}

/// A handle let go after its task ended frees the cell: at once for an output with nothing to
/// drop, after dropping it once for one that has.
#[test]
fn a_handle_let_go_after_its_task_ended_frees_the_cell() {
    static DROPS: AtomicU32 = AtomicU32::new(0);
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let local = CoopLocalSet::try_new(&runtime).expect("the heap has room");
    let plain = local.spawn_local(async { 3u32 });
    let owning = local.spawn_local(async { Counted(&DROPS) });
    local.run_until_idle();
    assert!(plain.is_finished() && owning.is_finished());
    assert_eq!(
        runtime.live_task_count(),
        2,
        "each result waits for its handle"
    );
    drop(plain);
    assert_eq!(runtime.live_task_count(), 1);
    drop(owning);
    assert_eq!(DROPS.load(Ordering::SeqCst), 1);
    assert_eq!(runtime.live_task_count(), 0);
}

/// A waker that writes its number into a shared list when it is woken.
struct Recorder {
    id: u32,
    woken: std::sync::Arc<std::sync::Mutex<std::vec::Vec<u32>>>,
}

impl std::task::Wake for Recorder {
    fn wake(self: std::sync::Arc<Self>) {
        self.woken.lock().expect("not poisoned").push(self.id);
    }
}

/// More entries due than one section takes: every one is woken, earliest first and ties in the
/// order they were registered, and an entry not yet due stays.
#[test]
fn every_due_timer_is_woken_earliest_first_past_one_batch() {
    let runtime = CoopRuntime::try_new(Still).expect("the heap has room");
    let woken = std::sync::Arc::new(std::sync::Mutex::new(std::vec::Vec::new()));
    let entries = [
        (1u32, 50u64),
        (2, 10),
        (3, 30),
        (4, 10),
        (5, 20),
        (6, 40),
        (7, 500),
    ];
    for (id, deadline_us) in entries {
        let waker = Waker::from(std::sync::Arc::new(Recorder {
            id,
            woken: std::sync::Arc::clone(&woken),
        }));
        assert!(runtime.timers().register(deadline_us, waker));
    }
    runtime.timers().pop_expired(100);
    assert_eq!(
        *woken.lock().expect("not poisoned"),
        [2u32, 4, 5, 3, 6, 1],
        "every due entry, earliest first, ties in registration order"
    );
    assert_eq!(
        runtime.timers().pending_count(),
        1,
        "the entry not yet due stays"
    );
}

/// A waker that writes, when it is woken, how many entries its queue still holds.
struct Counter {
    queue: std::sync::Arc<crate::timer::TimerQueue>,
    seen: std::sync::Arc<std::sync::Mutex<std::vec::Vec<usize>>>,
}

impl std::task::Wake for Counter {
    fn wake(self: std::sync::Arc<Self>) {
        let left = self.queue.pending_count();
        self.seen.lock().expect("not poisoned").push(left);
    }
}

/// The due entries leave the table four to a section, and are woken after it: each waker of the
/// first four finds the other two due entries still in the table, and each of the last two finds
/// only the one not yet due. Turned red by a pass that takes one entry a section (each waker would
/// find one fewer than the last) or every due entry in one.
#[test]
fn due_timers_leave_the_table_four_to_a_section() {
    let queue = std::sync::Arc::new(crate::timer::TimerQueue::growing());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(std::vec::Vec::new()));
    for deadline_us in [10u64, 20, 30, 40, 50, 60, 500] {
        let waker = Waker::from(std::sync::Arc::new(Counter {
            queue: std::sync::Arc::clone(&queue),
            seen: std::sync::Arc::clone(&seen),
        }));
        assert!(queue.register(deadline_us, waker));
    }
    queue.pop_expired(100);
    assert_eq!(
        *seen.lock().expect("not poisoned"),
        [3usize, 3, 3, 3, 1, 1],
        "four taken in the first section, the other two in the next"
    );
    // The entry not yet due holds the queue in its waker: woken, it lets the queue go.
    queue.pop_expired(u64::MAX);
    assert_eq!(queue.pending_count(), 0);
}
