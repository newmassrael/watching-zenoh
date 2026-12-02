// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `CoopRuntime<C>` — `impl wz_runtime_core::Runtime` for the MCU
//! profile. R311av-pre Decisions 1-6 realised in code; R311bc adds
//! the deadline-keyed [`crate::timer::TimerQueue`] + clock ownership.
//!
//! ## What this module ships
//!
//! - [`CoopRuntime<C: ClockSource>`] — `Clone` (`Arc<RuntimeInner<C>>`
//!   inside) so spawned task closures can capture a runtime handle
//!   and call nested `spawn` (R311av-pre Decision 5).
//! - `impl Runtime for CoopRuntime<C>`:
//!   - `type JoinHandle<T> = CoopJoinHandle<T>`
//!   - `type Mutex<T> = K::Mutex<T>` (`crate::sync::LockKind`)
//!   - `type RwLock<T> = K::Mutex<T>`
//!   - `fn spawn<F>(..) -> CoopJoinHandle<F::Output>`: writes the
//!     future into a cell of the runtime's task table, where its output
//!     is written too when it ends ([`crate::executor`]).
//! - [`CoopRuntime::run_until_idle`] — drives one executor step.
//!   R311bc adds a `pop_expired(clock.now_us())` pass *before* the
//!   task-pool sweep so wake-on-deadline timers fire ahead of the
//!   tasks they wake. Deploy main loop pattern:
//!
//!   ```ignore
//!   loop {
//!       lwip_poll();                  // process lwIP I/O
//!       runtime.run_until_idle();     // pop_expired + poll ready tasks
//!       cortex_m::asm::wfi();         // sleep until next IRQ
//!   }
//!   ```
//!
//!   Because R311bc closes the self-wake busy-poll, the `wfi()` line
//!   actually sleeps now — under R311av the executor was always
//!   ready and `wfi()` returned immediately on the next pass.
//!
//! - `CoopRuntime::block_on` — drive a single outer future to
//!   completion. Used by host tests + by deploy code that needs a
//!   synchronous entry point. Polls the outer future first; if it
//!   returns `Pending`, calls `run_until_idle` to fan out work to
//!   spawned tasks; repeats until the outer future resolves. The
//!   `Pin<Box<F>>` heap allocation matches the spawn discipline —
//!   one allocation per outer call.
//!
//! ## Why `CoopRuntime` is generic over `C: ClockSource`
//!
//! R311bc Decision: runtime owns the clock + timer queue, time
//! source borrows from runtime. The alternatives:
//!
//! - **(a) Clock owned by `CoopTime`, runtime stateless**: would
//!   force `CoopTime::sleep` to register its waker with a queue
//!   owned somewhere else — either a global (`once_cell` singleton,
//!   rejected per R311av-pre Decision 2) or a separately-passed
//!   handle (every caller of `sleep` would need both `CoopTime` AND
//!   `CoopRuntime`, defeating the trait abstraction).
//! - **(b) Clock as runtime trait method**: would extend the
//!   §5.P Runtime trait surface beyond the cross-profile contract.
//!   AP-side `TokioRuntime` does not need a clock parameter (tokio
//!   has its own internal time driver); putting `ClockSource` on
//!   `Runtime` is a leaky MCU-profile detail.
//! - **(c) Chosen: runtime generic over C, time source borrows
//!   `Arc<RuntimeInner<C>>` from the runtime**: keeps the §5.P
//!   trait clean (`impl Runtime for CoopRuntime<C>` where C is the
//!   MCU profile's free parameter, mirroring tokio's `TokioRuntime`
//!   single-type shape but with the MCU-specific clock injection at
//!   construction time). `CoopTime::new(&runtime)` shares the
//!   `Arc<RuntimeInner<C>>` so the timer queue and clock are the
//!   same physical instance the runtime polls.
//!
//! ## Send + Sync chain (post-R311bc)
//!
//! The trait requires `Runtime: Send + Sync + 'static`. The
//! storage chain holds because:
//!
//! - `Arc<T>: Send + Sync where T: Send + Sync`.
//! - `RuntimeInner<C>` is `Send + Sync` because `ExecutorState`
//!   (R311av), [`crate::timer::TimerQueue`] (R311bc, same Mutex
//!   shape) and `C: ClockSource` (trait requires `Send + Sync +
//!   'static`) all are.
//!
//! Run-time invariants:
//!
//! - Re-entrant `spawn` from inside a task's poll is safe: poll
//!   runs *outside* the critical section (`run_until_idle` takes
//!   it only to read and write a cell's state); the nested `spawn`
//!   takes a free cell, or grows the table.
//! - `CoopRuntime::spawn` allocates nothing on a table that has a
//!   free cell with room for the task: the future and its result
//!   are written into the cell, and the handle and every waker are
//!   references to it.

// R311bb — Arc + AtomicBool + Ordering routed through the crate's
// polyfill alias so thumbv6m builds engage portable-atomic{,-util}
// while native-atomic targets stay on the standard library types.
#[cfg(not(feature = "session-slot"))]
use crate::atomic::{Arc, AtomicBool, Ordering};
use core::future::Future;
use core::marker::PhantomData;
#[cfg(not(feature = "session-slot"))]
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

#[cfg(feature = "session-slot")]
use critical_section::Mutex;
use wz_runtime_core::Runtime;
#[cfg(not(feature = "session-slot"))]
use wz_runtime_core::RuntimeError;

#[cfg(not(feature = "session-slot"))]
use crate::const_layout;
#[cfg(feature = "session-slot")]
use crate::executor::TaskTable;
use crate::executor::{ExecutorState, TaskJoin};
#[cfg(not(feature = "session-slot"))]
use crate::executor::{StoreLayout, TaskStore};
use crate::join_handle::CoopJoinHandle;
#[cfg(not(feature = "session-slot"))]
use crate::kept::{self, Kept};
use crate::sync::{Confined, ConfinedOwner, LockKind, Shared};
use crate::time::ClockSource;
use crate::timer::TimerQueue;
#[cfg(not(feature = "session-slot"))]
use crate::timer::TimerSlot;
#[cfg(feature = "session-slot")]
use crate::timer::TimerTable;
#[cfg(not(feature = "session-slot"))]
use core::alloc::Layout;
#[cfg(feature = "session-slot")]
use core::cell::{Cell, UnsafeCell};
#[cfg(feature = "session-slot")]
use core::mem::MaybeUninit;
#[cfg(not(feature = "session-slot"))]
use core::ptr::{self, NonNull};

/// How a runtime handle and a time source hold the runtime's state: a count of it, on the heap
/// or placed in a span of counted memory ([`CoopRuntime::placed`]), or under `session-slot` a
/// reference to the `static` cell that holds it ([`RuntimeCell`]). Both are cheap to clone; the
/// second allocates nothing.
#[cfg(not(feature = "session-slot"))]
pub(crate) type InnerRef<C> = kept::Shared<RuntimeInner<C>>;
/// See the counted form of this alias.
#[cfg(feature = "session-slot")]
pub(crate) type InnerRef<C> = &'static RuntimeInner<C>;

/// Another handle on the same runtime state: a reference count taken, or a
/// reference copied. One spelling for both, so no site says `.clone()` of a `Copy`
/// reference on the slot profile.
#[cfg(not(feature = "session-slot"))]
pub(crate) fn share_inner<C: ClockSource>(inner: &InnerRef<C>) -> InnerRef<C> {
    inner.clone()
}

/// See the counted form of this function.
#[cfg(feature = "session-slot")]
pub(crate) fn share_inner<C: ClockSource>(inner: &InnerRef<C>) -> InnerRef<C> {
    inner
}

/// Shared inner state held inside an `Arc` so `CoopRuntime` clones
/// and `CoopTime::new(&runtime)` all reference the same executor,
/// timer queue, and clock instance. R311bc consolidation: the three
/// fields are siblings because they need to be polled / updated
/// from `run_until_idle` in a single atomic step (timer fire + task
/// wake + task poll).
pub(crate) struct RuntimeInner<C: ClockSource> {
    pub(crate) executor: ExecutorState,
    pub(crate) timers: TimerQueue,
    pub(crate) clock: C,
    /// The gates of the sessions held over links one owner holds, which a program reads them
    /// through (`crate::held_gates`).
    #[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
    pub(crate) gates: crate::held_gates::HeldGates,
}

/// The link driver a [`CoopRuntime`] is made over when it is not told one: the trait object, where
/// the session tier (`wz-session-core`) is built.
#[cfg(feature = "session-unicast")]
pub type DefaultDriver = dyn wz_session_core::link::BoxedLinkDriver;

/// The link driver a [`CoopRuntime`] is made over when it is not told one: none, where no session
/// tier is built.
#[cfg(not(feature = "session-unicast"))]
pub type DefaultDriver = ();

/// `impl Runtime` for the MCU profile. Cheap to clone — the entire
/// state lives behind one count of it (`InnerRef`). Multiple clones share the
/// same task pool, timer queue, and clock; task closures may capture
/// a `CoopRuntime` clone and call nested `spawn` (R311av-pre
/// Decision 5).
///
/// `D` is the link driver the sessions over this runtime send through. The runtime owns none: it
/// is the type the session tier reads back as `SessionRuntime::Driver`, so a profile that
/// names its driver at build time (the fixed-memory profile, over the driver the image's
/// Kconfig chose) gets direct calls through the link, and the default, the trait object, is the
/// profile that picks its driver at run time. A build with no session tier has no driver trait
/// to name and its default is `()`, which nothing reads.
///
/// `K` is how the values the runtime lends a session are locked (`Runtime::Mutex`): the
/// profile's lock ([`Shared`], the default), or none under an engine that keeps each of its
/// sessions behind one lock of its own ([`Confined`], [`Self::confined`]). The runtime holds no
/// such value itself, so the choice is a type and costs the runtime nothing.
pub struct CoopRuntime<C: ClockSource, D: ?Sized = DefaultDriver, K: LockKind = Shared> {
    pub(crate) inner: InnerRef<C>,
    driver: PhantomData<fn() -> (K, *const D)>,
}

impl<C: ClockSource, D: ?Sized, K: LockKind> Clone for CoopRuntime<C, D, K> {
    fn clone(&self) -> Self {
        Self {
            inner: share_inner(&self.inner),
            driver: PhantomData,
        }
    }
}

impl<C: ClockSource> CoopRuntime<C> {
    /// A new runtime backed by `clock`, or `None`, having kept nothing of the heap, when the heap
    /// has no room for its state. The clock is moved into the runtime; `CoopTime::new(&runtime)`
    /// then borrows the shared `RuntimeInner<C>` so time-source ops and runtime ops see the same
    /// instance.
    ///
    /// The task table grows when every cell is taken, each cell keeping its bytes for the next
    /// task that fits them, so a program that spawns the same tasks again allocates nothing after
    /// the first ([`crate::executor`]); a spawn the heap has no room to grow it for is refused,
    /// counted.
    ///
    /// Absent under `session-slot`, whose runtime is made by
    /// `RuntimeCell::start` over tables the image declares: this constructor
    /// allocates the runtime's state.
    #[cfg(not(feature = "session-slot"))]
    pub fn try_new(clock: C) -> Option<Self> {
        Self::try_over(
            clock,
            ExecutorState::try_growing()?,
            TimerQueue::growing(),
            usize::MAX,
        )
    }

    /// A runtime whose task table and timer table are reserved now, as `rows` says, and never
    /// grow: a spawn past the tasks, or of a task larger than its cells, is refused and counted
    /// ([`Self::task_refusals`]); a sleep past the timers is refused an entry, counted
    /// ([`Self::timer_refusals`]), and ends by polling. No spawn and no sleep allocates. What an
    /// engine that owes no allocation after its open makes at its open. `None`, having kept
    /// nothing of the heap, when the heap has no room for the runtime's state or its task table;
    /// a timer table the heap has no room for is made with no entries, and every sleep is then
    /// refused an entry, counted.
    ///
    /// `rows.timers` of 0 makes no timer table at all (a build in which no task sleeps). Always
    /// inlined, as are the other reserved makings: a maker that states the count as a constant
    /// links only the making of that count.
    #[cfg(not(feature = "session-slot"))]
    #[inline(always)]
    pub fn try_reserved(clock: C, rows: RuntimeRows) -> Option<Self> {
        Self::try_over(
            clock,
            ExecutorState::try_reserved(rows.tasks, rows.task_bytes)?,
            TimerQueue::of_rows(rows.timers),
            rows.tasks,
        )
    }

    /// [`Self::try_reserved`] for a runtime that hosts one task at a time: an engine whose session
    /// holds one link, its dial role's, and runs no task beside that link's. It holds one cell of
    /// `rows.task_bytes` (none for `rows.tasks` of 0, and one for a count past it), and its
    /// passes, spawns and sweeps look at that cell alone: a spawn while the cell is taken is
    /// refused, counted, as one past a reserved table's rows is. As only this names the walks of
    /// one cell and only the other makings name the walks of many, a build whose runtimes are all
    /// made here links no walk of many cells. `None` as [`Self::try_reserved`] answers it.
    #[cfg(not(feature = "session-slot"))]
    #[inline(always)]
    pub fn try_reserved_for_one(clock: C, rows: RuntimeRows) -> Option<Self> {
        Self::try_over(
            clock,
            ExecutorState::try_reserved_one(rows.tasks, rows.task_bytes)?,
            TimerQueue::of_rows(rows.timers),
            rows.tasks,
        )
    }

    /// [`Self::try_reserved`] for a runtime that hosts no task ([`RuntimeForm::Taskless`]): its
    /// owner steps its links itself. It holds no cell, whatever `rows.tasks` says: a spawn is
    /// refused, counted, and a pass walks nothing. `None` as [`Self::try_reserved`] answers it.
    #[cfg(not(feature = "session-slot"))]
    #[inline(always)]
    pub fn try_taskless(clock: C, rows: RuntimeRows) -> Option<Self> {
        Self::try_over(
            clock,
            ExecutorState::try_taskless(rows.task_bytes)?,
            TimerQueue::of_rows(rows.timers),
            rows.tasks,
        )
    }

    /// The runtime [`Self::try_reserved`], [`Self::try_reserved_for_one`], [`Self::try_taskless`] or
    /// [`Self::try_opening`] makes, as `form` says, with its local set: the heap's twin of
    /// [`Self::placed`], for an engine whose state takes its memory of the allocator rather than of
    /// an arena reserved at its open. `None`, having kept nothing of the heap, when the heap has no
    /// room for the runtime or for its set. Always inlined, as the other makings: a maker that
    /// states its form as a constant links only the making of that form.
    #[cfg(not(feature = "session-slot"))]
    #[inline(always)]
    pub fn try_formed(
        clock: C,
        rows: RuntimeRows,
        form: RuntimeForm,
    ) -> Option<(Self, crate::local::CoopLocalSet<C>)> {
        let runtime = match form {
            RuntimeForm::Reserved => Self::try_reserved(clock, rows),
            RuntimeForm::ForOne => Self::try_reserved_for_one(clock, rows),
            RuntimeForm::Taskless => Self::try_taskless(clock, rows),
            RuntimeForm::Opening { added } => Self::try_opening(clock, rows, added),
        }?;
        let local = crate::local::CoopLocalSet::try_new(&runtime)?;
        Some((runtime, local))
    }

    /// [`Self::try_reserved`] for an engine whose open spawns tasks it cannot size before it opens
    /// (a group's session): beside the `rows.tasks` cells it holds `added` cells with no bytes
    /// yet, and until [`Self::seal`] a task that no free cell fits takes one of those and bytes of
    /// its own size, kept for the next task it fits, so what the open spawns is placed while it
    /// opens and a task spawned again after it finds its cell. The table never holds more than
    /// `rows.tasks + added` cells: a spawn past them is refused, counted, as one past a reserved
    /// table's rows is. Once sealed the runtime is a reserved one: no spawn and no sleep
    /// allocates. `None` as [`Self::try_reserved`] answers it, and when the heap has no room for
    /// the added cells' table.
    #[cfg(not(feature = "session-slot"))]
    #[inline(always)]
    pub fn try_opening(clock: C, rows: RuntimeRows, added: usize) -> Option<Self> {
        Self::try_over(
            clock,
            ExecutorState::try_opening(rows.tasks, rows.task_bytes, added)?,
            TimerQueue::of_rows(rows.timers),
            rows.tasks.saturating_add(added),
        )
    }

    /// The runtime over `executor` and `timers`, its state on the heap, holding `sessions` held
    /// sessions' gates at most; `None`, the tables let go of, when the heap has no room for the
    /// state.
    #[cfg(not(feature = "session-slot"))]
    fn try_over(
        clock: C,
        executor: ExecutorState,
        timers: TimerQueue,
        sessions: usize,
    ) -> Option<Self> {
        #[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
        let gates = crate::held_gates::HeldGates::new(sessions);
        #[cfg(not(all(feature = "held-sessions", not(feature = "session-slot"))))]
        let _ = sessions;
        let inner = kept::Shared::try_boxed(RuntimeInner {
            executor,
            timers,
            clock,
            #[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
            gates,
        })
        .ok()?;
        Some(Self {
            inner,
            driver: PhantomData,
        })
    }
}

/// Which table a runtime placed in a span holds ([`CoopRuntime::placed`]): the one
/// [`CoopRuntime::try_reserved`] holds, the one cell [`CoopRuntime::try_reserved_for_one`] holds, no
/// cell ([`RuntimeForm::Taskless`]), or the cells [`CoopRuntime::try_opening`] holds with its count
/// of cells added while the open lasts, which take their bytes of the heap.
#[cfg(not(feature = "session-slot"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuntimeForm {
    /// Every cell reserved, a table of any count of them.
    Reserved,
    /// One cell at most.
    ForOne,
    /// No cell, whatever the rows' count of tasks: the runtime of an engine whose owner steps its
    /// links itself and spawns nothing on it. A spawn is refused, counted, as a table of one cell
    /// that holds none refuses it, and a pass walks nothing, so a build whose runtimes are all of
    /// this form links nothing that polls, settles or drops a task.
    Taskless,
    /// The cells reserved and `added` bare cells beside them while the open lasts.
    Opening {
        /// The bare cells.
        added: usize,
    },
}

/// A span a runtime's state is placed in ([`CoopRuntime::placed`]), and the count that keeps the
/// memory it lies in: the runtime holds a count of that memory until its last holder (a handle, a
/// waker or a join handle of one of its tasks) lets go, and gives it back then.
#[cfg(not(feature = "session-slot"))]
pub struct RuntimePlace {
    at: NonNull<u8>,
    bytes: usize,
    memory: NonNull<Kept>,
}

#[cfg(not(feature = "session-slot"))]
impl RuntimePlace {
    /// The `bytes` bytes at `at`, in the memory `memory` keeps.
    ///
    /// # Safety
    /// `at` is valid for reads and writes of `bytes` bytes, which nothing else uses while a count
    /// of `memory` is held; `memory` is a live count of the memory that holds them, which the
    /// caller holds one of until the place is used.
    pub unsafe fn new(at: NonNull<u8>, bytes: usize, memory: NonNull<Kept>) -> Self {
        Self { at, bytes, memory }
    }
}

/// Where each part of a placed runtime's state lies from the start of its span: its own state, the
/// count and fields of its task table, the table's cells and their bytes, and its timer entries.
#[cfg(not(feature = "session-slot"))]
struct PlacedParts {
    inner: usize,
    store: usize,
    block: usize,
    timers: usize,
    /// The shared owner of the runtime's local set.
    set: usize,
    laid: StoreLayout,
    /// The span: its bytes, and the alignment it starts on.
    layout: Layout,
}

#[cfg(not(feature = "session-slot"))]
impl PlacedParts {
    /// The parts of a runtime of `rows` and `form` on the clock `C`, one after another; `None`
    /// past the address space. The one reckoning of the span, for its size and for its placing.
    #[inline(always)]
    const fn of<C: ClockSource>(rows: RuntimeRows, form: RuntimeForm) -> Option<Self> {
        let laid = match form {
            RuntimeForm::ForOne => StoreLayout::of::<true>(rows.tasks, Some(rows.task_bytes)),
            // Laid as a table of one cell that holds none, so a runtime of no task spans what one
            // made for one task of none did.
            RuntimeForm::Taskless => StoreLayout::of::<true>(0, Some(rows.task_bytes)),
            RuntimeForm::Reserved | RuntimeForm::Opening { .. } => {
                StoreLayout::of::<false>(rows.tasks, Some(rows.task_bytes))
            }
        };
        let layout = kept::Shared::<RuntimeInner<C>>::layout();
        let Some((layout, store)) =
            const_layout::extend(layout, kept::Shared::<TaskStore>::layout())
        else {
            return None;
        };
        let Some((layout, block)) = const_layout::extend(layout, laid.layout()) else {
            return None;
        };
        let Some(timer_entries) = const_layout::array::<TimerSlot>(rows.timers) else {
            return None;
        };
        let Some((layout, timers)) = const_layout::extend(layout, timer_entries) else {
            return None;
        };
        let Some((layout, set)) =
            const_layout::extend(layout, crate::local::CoopLocalSet::<C>::owner_layout())
        else {
            return None;
        };
        Some(Self {
            inner: 0,
            store,
            block,
            timers,
            set,
            laid,
            layout: const_layout::pad_to_align(layout),
        })
    }
}

#[cfg(not(feature = "session-slot"))]
impl<C: ClockSource> CoopRuntime<C> {
    /// The bytes of the span [`Self::placed`] places a runtime of `rows` and `form` in, and the
    /// alignment it starts on; `None` past the address space. A `const fn`, so a plan of a session
    /// laid out when the build is compiled holds the span.
    #[inline(always)]
    pub const fn placed_layout(rows: RuntimeRows, form: RuntimeForm) -> Option<Layout> {
        match PlacedParts::of::<C>(rows, form) {
            Some(parts) => Some(parts.layout),
            None => None,
        }
    }

    /// The runtime [`Self::try_reserved`], [`Self::try_reserved_for_one`] or [`Self::try_opening`] makes,
    /// as `form` says, with its state, its task table and its timer table placed in `place`
    /// rather than on the heap, and its local set, whose shared owner lies there too: nothing
    /// allocates, and the memory of the span is kept until the runtime's last holder lets go.
    /// `None`, having placed nothing, for a span shorter than [`Self::placed_layout`] or not on
    /// its alignment, and for an open that adds cells ([`RuntimeForm::Opening`]) whose table of
    /// them the heap refuses. Always inlined, as the other makings: a maker that states its form
    /// and its timers as constants links only the making of those.
    #[inline(always)]
    pub fn placed(
        clock: C,
        rows: RuntimeRows,
        form: RuntimeForm,
        place: RuntimePlace,
    ) -> Option<(Self, crate::local::CoopLocalSet<C>)> {
        let parts = PlacedParts::of::<C>(rows, form)?;
        let at = place.at.as_ptr();
        // A layout's alignment is a power of two, so a start on it has none of the bits below it;
        // being at least one, it takes one away without wrapping.
        let below = parts.layout.align().wrapping_sub(1);
        let off_alignment = (at as usize) & below != 0;
        if place.bytes < parts.layout.size() || off_alignment {
            return None;
        }
        let store_block = if parts.laid.layout().size() == 0 {
            ptr::null_mut()
        } else {
            at.wrapping_add(parts.block)
        };
        // SAFETY: the span holds every part at its offset, on the alignment the parts were laid
        // out for, the parts apart; nothing else uses the span while a count of its memory is
        // held, and each part takes one (`RuntimePlace::new`).
        let store = unsafe {
            TaskStore::placed(
                parts.laid,
                NonNull::new_unchecked(at.wrapping_add(parts.store)),
                store_block,
                place.memory,
            )
        };
        // An open that adds cells takes their table of the heap: one the heap refuses places no
        // runtime, the span's count given back with the store.
        let executor = match form {
            RuntimeForm::Reserved => ExecutorState::reserved_in(store),
            RuntimeForm::ForOne => ExecutorState::reserved_one_in(store),
            RuntimeForm::Taskless => ExecutorState::taskless_in(store),
            RuntimeForm::Opening { added } => ExecutorState::opening_in(store, added)?,
        };
        let timers = if rows.timers == 0 {
            TimerQueue::of_rows(0)
        } else {
            // SAFETY: as above: the entries' part of the span.
            unsafe {
                TimerQueue::placed(
                    NonNull::new_unchecked(at.wrapping_add(parts.timers).cast::<TimerSlot>()),
                    rows.timers,
                )
            }
        };
        // SAFETY: as above: the state's part of the span.
        let claim = unsafe {
            kept::SharedClaim::<RuntimeInner<C>>::placed(
                NonNull::new_unchecked(at.wrapping_add(parts.inner)),
                place.memory,
            )
        };
        let state = claim.value().as_ptr();
        // SAFETY: the claim's place holds no state yet, and each field is written once through a
        // pointer to it, where it stays, so no frame moves the state there.
        // A field added to the state and not written below would be read uninitialised. This names
        // every field with no `..`, so adding one without naming it here does not compile.
        let _every_field_is_written = |inner: &RuntimeInner<C>| {
            let RuntimeInner {
                executor: _,
                timers: _,
                clock: _,
                #[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
                    gates: _,
            } = inner;
        };
        let inner = unsafe {
            ptr::addr_of_mut!((*state).executor).write(executor);
            ptr::addr_of_mut!((*state).timers).write(timers);
            ptr::addr_of_mut!((*state).clock).write(clock);
            #[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
            ptr::addr_of_mut!((*state).gates).write(crate::held_gates::HeldGates::new(
                match form {
                    RuntimeForm::Opening { added } => rows.tasks.saturating_add(added),
                    _ => rows.tasks,
                },
            ));
            claim.written()
        };
        let runtime = Self {
            inner,
            driver: PhantomData,
        };
        // SAFETY: as above: the local set's owner's part of the span.
        let local = unsafe {
            crate::local::CoopLocalSet::placed(
                &runtime,
                NonNull::new_unchecked(at.wrapping_add(parts.set)),
                place.memory,
            )
        };
        Some((runtime, local))
    }
}

/// What a reserved runtime holds ([`CoopRuntime::try_reserved`]): its tasks, the bytes each may
/// take (a future and its output together), and the deadlines that may wait at once.
#[cfg(not(feature = "session-slot"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuntimeRows {
    /// The tasks the runtime hosts at once.
    pub tasks: usize,
    /// The bytes of a task's cell: its future and its output, as
    /// [`crate::executor::cell_bytes_of`] counts them.
    pub task_bytes: usize,
    /// The deadlines (a sleep, a timeout) that may wait at once.
    pub timers: usize,
}

#[cfg(not(feature = "session-slot"))]
impl RuntimeRows {
    /// The bytes the tables take: each task cell's bytes, rounded up to the cells' alignment, and
    /// its bookkeeping, and each timer entry. What a report of the memory reserved at open adds
    /// for the runtime.
    pub const fn reserved_bytes(&self) -> usize {
        let stride = self
            .task_bytes
            .div_ceil(crate::executor::CELL_ALIGN)
            .saturating_mul(crate::executor::CELL_ALIGN);
        let tasks = self.tasks.saturating_mul(
            stride.saturating_add(core::mem::size_of::<crate::executor::TaskCell>()),
        );
        let timers = self
            .timers
            .saturating_mul(core::mem::size_of::<crate::timer::TimerSlot>());
        tasks.saturating_add(timers)
    }
}

#[cfg(all(feature = "held-sessions", not(feature = "session-slot")))]
impl<C: ClockSource, D: ?Sized, K: LockKind> CoopRuntime<C, D, K> {
    /// The held session `key` names, read through this runtime's table of gates: the borrow of the
    /// runtime outlives every read, so a key kept past its session reads nothing
    /// (`crate::held_gates`).
    pub fn held<T>(
        &self,
        key: crate::held_gates::SessionKey<T>,
    ) -> crate::held_gates::SessionRead<'_, T> {
        crate::held_gates::SessionRead::new(&self.inner.gates, key)
    }
}

impl<C: ClockSource, D: ?Sized, K: LockKind> CoopRuntime<C, D, K> {
    /// The same runtime read as one whose sessions send through `D2`. The driver is only a type
    /// the session tier reads back; the runtime holds none, so a handle to the runtime serves for
    /// any driver and the tables and the executor stay the one pair.
    pub fn with_driver<D2: ?Sized>(&self) -> CoopRuntime<C, D2, K> {
        self.retyped()
    }

    /// The same runtime read as one that lends its values with no lock of their own, reached
    /// under the lock of `O`'s engine ([`Confined`]): what `O`'s `unsafe impl ConfinedOwner`
    /// answers for.
    pub fn confined<O: ConfinedOwner>(&self) -> CoopRuntime<C, D, Confined<O>> {
        self.retyped()
    }

    /// Keep the runtime's task table to the lock of `O`'s engine: on a host its passes take no
    /// section of the process, a lock every session of the program shares, since that engine's
    /// lock already keeps the table to one thread. Nothing where the section is not a lock of the
    /// host's.
    ///
    /// # Safety
    ///
    /// From this call until the runtime's last handle is gone, its task table is reached by one
    /// thread at a time: every spawn on it or on its local set, every pass over it, and every poll,
    /// abort and drop of a handle of one of its tasks happens under the one lock of `O`'s engine,
    /// or in the one frame that owns the runtime before it is put behind that lock or after the
    /// engine has let go of it; no handle of the runtime or of its local set is handed out of the
    /// lock to be used without it. A waker of one of its tasks, which only raises a flag, may be
    /// woken from anywhere.
    pub unsafe fn confine_tasks<O: ConfinedOwner>(&self) {
        #[cfg(feature = "host-lock")]
        self.inner.executor.confine();
    }

    /// The same runtime state under another driver and lock type: both are types the session
    /// tier reads back, and the runtime holds a value of neither.
    pub(crate) fn retyped<D2: ?Sized, K2: LockKind>(&self) -> CoopRuntime<C, D2, K2> {
        CoopRuntime {
            inner: share_inner(&self.inner),
            driver: PhantomData,
        }
    }

    /// Borrow the runtime's clock source. Used internally by
    /// [`crate::time::CoopTime::new`] to snapshot the construction
    /// epoch; deploy code typically reads time via `CoopTime`
    /// rather than this method.
    pub fn clock(&self) -> &C {
        &self.inner.clock
    }

    /// Borrow the runtime's timer queue. Crate-internal accessor for
    /// [`crate::time::SleepFuture`] / [`crate::time::TimeoutFuture`]
    /// to register deadline-keyed wakes; the public surface for
    /// deploy diagnostics is via [`crate::timer::TimerQueue`]
    /// methods on this return value.
    pub fn timers(&self) -> &TimerQueue {
        &self.inner.timers
    }

    /// How long from now until the earliest registered timer is due, in microseconds: 0 for one
    /// that already is, `None` when no timer is registered. A loop that wants to sleep until
    /// something is due asks here, in the one unit and the one clock it needs, rather than
    /// reading the queue's absolute deadline and a clock of its own. The clock is read only where a
    /// timer is registered: a link's step asks after every unit of its input, mostly of a queue
    /// that holds none.
    pub fn time_to_next_timer_us(&self) -> Option<u64> {
        let deadline = self.inner.timers.next_deadline_us()?;
        Some(deadline.saturating_sub(self.inner.clock.now_us()))
    }

    /// Poll every currently-ready spawned task at most once.
    ///
    /// R311bc pass shape:
    ///
    /// 1. Sample `clock.now_us()` once.
    /// 2. `timers.pop_expired(now)` — wake every registered waker
    ///    whose deadline has elapsed. Each wake sets a task slot's
    ///    `wake_flag = true`, making that task ready for step 3.
    /// 3. `executor.run_until_idle()` — poll every ready task once,
    ///    re-store Pending futures.
    ///
    /// The ordering (timers before tasks) ensures a task waiting on
    /// a sleep that elapsed *this* pass is polled the same pass,
    /// not the next one. The opposite ordering would cost one
    /// `run_until_idle` cycle of latency per deadline.
    ///
    /// The deploy main loop calls this between hardware-poll passes.
    /// See module doc for the canonical loop shape.
    pub fn run_until_idle(&self) {
        self.run_ready(Some(self.inner.clock.now_us()));
    }

    /// [`Self::run_until_idle`] with no reading of the clock: the timers due by `due_at` are
    /// woken first when it is given, none when it is not, then every ready task is polled at most
    /// once. A caller that read the clock already passes its reading; one that goes on with work
    /// an earlier pass took on (the rest of what a link read in one receive) passes `None`, and
    /// a timer due meanwhile is woken by the next pass given a time.
    pub fn run_ready(&self, due_at: Option<u64>) {
        if let Some(now) = due_at {
            self.inner.timers.pop_expired(now);
        }
        self.inner.executor.run_until_idle();
    }

    /// Drive a single outer future to completion. Returns the
    /// future's output. Polls the outer future and, on `Pending`,
    /// fans out via `run_until_idle` so spawned tasks can make
    /// progress. Repeats until the outer future resolves.
    ///
    /// This is the synchronous entry point used by host tests and
    /// by deploy `main()` when the runtime is driving a single
    /// top-level future (the embedded equivalent of tokio's
    /// `Runtime::block_on`). The future is pinned on this call's stack,
    /// so the polling loop can re-enter `poll` repeatedly without
    /// requiring `F: Unpin`.
    ///
    /// Answers `Err(RuntimeError::Stalled)` if the outer future returns
    /// `Pending` while the executor reports no ready tasks AND no live
    /// tasks AND no pending timers: a future with no wake source left,
    /// which on a real MCU deploy would be `wfi()` blocking forever.
    /// [`crate::CoopLocalSet::block_on_local`] answers the same.
    ///
    /// R311bc extension: the pending-timer check distinguishes
    /// "legitimately waiting for a deadline" from "permanently
    /// stuck". A test that registers a sleep but never advances its
    /// clock will hang in `block_on` (not panic) — the runtime
    /// cannot tell the difference between "deploy waiting for a
    /// timer to fire" and "test forgot to drive the clock".
    ///
    /// Absent under `session-slot`: the outer future may keep its waker past
    /// this call (a timer entry, say), so the waker owns its flag, from the heap. A
    /// local task is run to completion with
    /// [`crate::CoopLocalSet::block_on_local`], which allocates nothing.
    #[cfg(not(feature = "session-slot"))]
    pub fn block_on<F: Future>(&self, fut: F) -> Result<F::Output, RuntimeError> {
        let mut fut = core::pin::pin!(fut);
        let flag = Arc::new(AtomicBool::new(true));
        let waker = owned_flag_waker(flag.clone());
        let mut cx = Context::from_waker(&waker);
        loop {
            // Poll the outer future first if its wake flag is set.
            // Initial flag = true ensures the first iteration polls.
            let outer_was_ready = flag.swap(false, Ordering::AcqRel);
            if outer_was_ready {
                if let Poll::Ready(out) = fut.as_mut().poll(&mut cx) {
                    return Ok(out);
                }
            }
            // Give spawned tasks a chance to make progress (and let
            // any expired timers fire ahead of them).
            self.run_until_idle();

            // Deadlock detection. If the outer flag is unset, no
            // task is ready, no live spawned tasks exist, AND no
            // timer is pending — there is no possible future wake
            // source, and the caller is told so.
            if !flag.load(Ordering::Acquire)
                && !self.inner.executor.any_ready()
                && self.inner.executor.live_task_count() == 0
                && self.inner.timers.pending_count() == 0
            {
                return Err(RuntimeError::Stalled);
            }
        }
    }
}

// The waker `block_on` polls its outer future with: it owns a count on its flag, so a clone the
// future keeps past the call still points at a flag.
#[cfg(not(feature = "session-slot"))]
static OWNED_FLAG_VTABLE: RawWakerVTable = RawWakerVTable::new(
    |data| {
        // SAFETY: `data` is an `Arc<AtomicBool>` this waker holds a count on; the clone takes
        // one of its own.
        unsafe { Arc::increment_strong_count(data.cast::<AtomicBool>()) };
        RawWaker::new(data, &OWNED_FLAG_VTABLE)
    },
    |data| {
        // SAFETY: as above; the waker is consumed, so its count goes with it.
        let flag = unsafe { Arc::from_raw(data.cast::<AtomicBool>()) };
        flag.store(true, Ordering::Release);
    },
    |data| {
        // SAFETY: as above; the count stays.
        unsafe { &*data.cast::<AtomicBool>() }.store(true, Ordering::Release)
    },
    |data| {
        // SAFETY: as above; the count goes.
        drop(unsafe { Arc::from_raw(data.cast::<AtomicBool>()) })
    },
);

/// A waker that raises `flag` and owns the count it is handed.
#[cfg(not(feature = "session-slot"))]
fn owned_flag_waker(flag: Arc<AtomicBool>) -> Waker {
    let raw = RawWaker::new(Arc::into_raw(flag).cast::<()>(), &OWNED_FLAG_VTABLE);
    // SAFETY: the vtable takes a count on clone and gives one back on wake and on drop, and
    // only stores the flag otherwise.
    unsafe { Waker::from_raw(raw) }
}

impl<C: ClockSource, D: ?Sized, K: LockKind> CoopRuntime<C, D, K> {
    /// The spawns the task table refused, by reason.
    pub fn task_refusals(&self) -> crate::executor::Refusals {
        self.inner.executor.refusals()
    }

    /// The sleeps the timer table refused an entry (each woke itself for the next
    /// pass instead).
    pub fn timer_refusals(&self) -> u32 {
        self.inner.timers.refusals()
    }

    /// Cells of the task table that hold a task, or a result no handle has read.
    pub fn live_task_count(&self) -> usize {
        self.inner.executor.live_task_count()
    }

    /// The open is over: a runtime made by [`CoopRuntime::try_opening`] takes no more memory, and a
    /// spawn that finds no free cell it fits is refused, counted. Nothing for any other runtime.
    #[cfg(not(feature = "session-slot"))]
    pub fn seal(&self) {
        self.inner.executor.seal();
    }
}

/// The runtime's task table as a pool (`pool-monitor`): see
/// [`crate::executor::ExecutorState`].
#[cfg(feature = "session-slot")]
impl<C: ClockSource, D: ?Sized, K: LockKind> wz_session_core::pool_gauge::PoolGauge
    for CoopRuntime<C, D, K>
{
    fn pool_stat(&self, name: &'static str) -> wz_session_core::pool_gauge::PoolStat {
        wz_session_core::pool_gauge::PoolGauge::pool_stat(&self.inner.executor, name)
    }
}

/// The runtime of an image: its task table, its timer table and the runtime built
/// over them, in ONE `static` the image declares. Under `session-slot` this is how
/// a [`CoopRuntime`] comes to be: nothing is allocated, the image says how many
/// tasks it hosts, how large each may be and how many deadlines may wait, and a
/// spawn or a sleep past those is a counted refusal
/// ([`CoopRuntime::task_refusals`], [`CoopRuntime::timer_refusals`]).
///
/// ```ignore
/// static RUNTIME: RuntimeCell<BoardClock, 8, 256, 8> = RuntimeCell::new();
/// let runtime = RUNTIME.start(BoardClock).expect("started once");
/// ```
///
/// The cell is `Sync` by the profile's own rule (one executor on one core; an
/// interrupt may only raise a task's wake flag), which no compiler can check.
#[cfg(feature = "session-slot")]
pub struct RuntimeCell<
    C: ClockSource,
    const TASKS: usize,
    const TASK_BYTES: usize,
    const TIMERS: usize,
> {
    tasks: TaskTable<TASKS, TASK_BYTES>,
    timers: TimerTable<TIMERS>,
    inner: UnsafeCell<MaybeUninit<RuntimeInner<C>>>,
    started: Mutex<Cell<bool>>,
}

// SAFETY: the profile's rule, stated on the type: `inner` is written once, by the
// call of `start` that wins the `started` flag inside a critical section, and read
// only after that call returns; everything it holds is itself `Sync` by its own
// rule (the tables) or because the clock is `Send + Sync`.
#[cfg(feature = "session-slot")]
unsafe impl<C: ClockSource, const TASKS: usize, const TASK_BYTES: usize, const TIMERS: usize> Sync
    for RuntimeCell<C, TASKS, TASK_BYTES, TIMERS>
{
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, const TASKS: usize, const TASK_BYTES: usize, const TIMERS: usize>
    RuntimeCell<C, TASKS, TASK_BYTES, TIMERS>
{
    /// A cell with every task cell free, every timer entry empty and no runtime
    /// started.
    pub const fn new() -> Self {
        Self {
            tasks: TaskTable::new(),
            timers: TimerTable::new(),
            inner: UnsafeCell::new(MaybeUninit::uninit()),
            started: Mutex::new(Cell::new(false)),
        }
    }

    /// Start the runtime over `clock`, or `None` when this cell has already been
    /// started: one cell is one runtime, because a second would share the tables.
    pub fn start<D: ?Sized>(&'static self, clock: C) -> Option<CoopRuntime<C, D>> {
        let first = crate::cs::with(|cs| {
            let started = self.started.borrow(cs);
            !started.replace(true)
        });
        if !first {
            return None;
        }
        let inner = RuntimeInner {
            executor: self.tasks.link(),
            timers: self.timers.queue(),
            clock,
        };
        // SAFETY: the `started` flag above made this the only call that reaches
        // here for this cell, so nothing else is writing `inner`, and nothing reads
        // it before this call returns the handle that does.
        let inner: &'static RuntimeInner<C> = unsafe { (*self.inner.get()).write(inner) };
        Some(CoopRuntime {
            inner,
            driver: PhantomData,
        })
    }

    /// The bytes this cell takes in the image's `.bss`: both tables and the
    /// runtime's own state.
    pub const fn size_bytes() -> usize {
        core::mem::size_of::<Self>()
    }
}

#[cfg(feature = "session-slot")]
impl<C: ClockSource, const TASKS: usize, const TASK_BYTES: usize, const TIMERS: usize> Default
    for RuntimeCell<C, TASKS, TASK_BYTES, TIMERS>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<C: ClockSource, D: ?Sized + 'static, K: LockKind> Runtime for CoopRuntime<C, D, K> {
    type JoinHandle<T>
        = CoopJoinHandle<T>
    where
        T: Send + 'static;

    type Mutex<T>
        = K::Mutex<T>
    where
        T: Send + 'static;

    // One kind of hold for both: a reader is exclusive on a single core and under an owner's
    // lock alike (`crate::sync`).
    type RwLock<T>
        = K::Mutex<T>
    where
        T: Send + Sync + 'static;

    // The future is written into a cell of the runtime's task table and its result into the
    // same cell. A spawn that no cell takes (a fixed table that is full, or a future that does
    // not fit its cells) is counted by the executor and answers `Err(Shutdown)` ("new work
    // refused") through its handle: the `Runtime::spawn` contract has no failure to return.
    fn spawn<F>(&self, fut: F) -> Self::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        match self.inner.executor.spawn(fut, 0) {
            Ok(cell) => CoopJoinHandle::new(TaskJoin::attached(cell)),
            Err(_refused) => CoopJoinHandle::new(TaskJoin::refused()),
        }
    }

    // Closure-scoped access, as `K` holds the value (`crate::sync::LockKind`). No poison concept
    // on this profile: a panicking observer task would abort the whole executor under
    // `panic = "abort"` (MCU default), so the only observable lock-failure mode is the runtime
    // never resuming, and recovery is not meaningful.
    fn with_mutex_mut<T, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        K::with(mutex, f)
    }

    // The non-waiting twin. On a host (`host-lock`) a held value answers `None`, as the tokio
    // runtime's lock does, so a sender that may not wait behind another (a droppable message
    // behind a blocking one waiting for its link's room) is told so; under a critical section or
    // an owner's lock (`Confined`) there is never another holder, and `f` runs.
    fn try_with_mutex_mut<T, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> Option<U>
    where
        T: Send + 'static,
    {
        K::try_with(mutex, f)
    }

    // Both constructors are infallible: `K` wraps the value with no allocator or syscall
    // dependency, matching the no_std + alloc constraint of this profile. RwLock is the same
    // form per the single-core IRQ-safe model (crate::sync module doc).
    fn new_mutex<T>(value: T) -> Self::Mutex<T>
    where
        T: Send + 'static,
    {
        K::wrap(value)
    }

    fn new_rwlock<T>(value: T) -> Self::RwLock<T>
    where
        T: Send + Sync + 'static,
    {
        K::wrap(value)
    }
}

// These two modules build their runtimes with `CoopRuntime::try_new`, which
// `session-slot` does not have; the static form's own tests are in
// `static_tests`.
#[cfg(all(test, not(feature = "session-slot")))]
mod compile_time_assertions {
    use super::*;
    use crate::time::{ClockSource, CoopTime};
    use wz_runtime_core::TimeSource;

    // Mirror of wz_runtime_tokio::runtime_impl::compile_time_assertions
    // (R258 / R311ar). Pins the bounds the trait surface requires so
    // a future regression on Send / Sync / Mutex GAT bound surfaces
    // as a compile error rather than at the first concrete-impl swap.

    fn _assert_send<T: Send>() {}
    fn _assert_send_sync<T: Send + Sync>() {}

    const _: fn() = || {
        _assert_send_sync::<CoopRuntime<NopClock>>();
        // CoopJoinHandle: trait-required Send (Sync is a happy
        // accident of the storage chain; not asserted here so a
        // future single-consumer redesign that drops Sync stays
        // valid against the trait contract).
        _assert_send::<CoopJoinHandle<()>>();
        _assert_send::<CoopJoinHandle<u64>>();
    };

    const _: fn() = || {
        _assert_send_sync::<<CoopRuntime<NopClock> as Runtime>::Mutex<u32>>();
        _assert_send_sync::<<CoopRuntime<NopClock> as Runtime>::Mutex<u64>>();
        _assert_send_sync::<<CoopRuntime<NopClock> as Runtime>::RwLock<u32>>();
        _assert_send_sync::<<CoopRuntime<NopClock> as Runtime>::RwLock<u64>>();
    };

    // The same bounds for a runtime that lends its values under its owner's lock.
    type ConfinedRuntime =
        CoopRuntime<NopClock, DefaultDriver, Confined<crate::sync::tests::TestOwner>>;
    const _: fn() = || {
        _assert_send_sync::<ConfinedRuntime>();
        _assert_send_sync::<<ConfinedRuntime as Runtime>::Mutex<u32>>();
        _assert_send_sync::<<ConfinedRuntime as Runtime>::RwLock<u32>>();
    };

    // R258 / R311av — generic-composition smoke fn. Validates
    // R: Runtime + T: TimeSource compose for production-shaped
    // generic code (Session<R, T> reparam trajectory). Body
    // exercises every trait method against generic R + T so a
    // wrong-bound regression at any concrete-impl swap surfaces
    // at the first build.
    fn runtime_and_time_compose_in_generic_code<R, T>(rt: &R, clock: &T)
    where
        R: Runtime,
        T: TimeSource + Clone + Send + 'static,
    {
        let clock_for_task = clock.clone();
        let _handle: R::JoinHandle<u64> = rt.spawn(async move {
            clock_for_task.sleep(0).await;
            clock_for_task.now_monotonic_ms()
        });
        let _ts: u64 = clock.now_monotonic_ms();

        fn _generic_mutex_bound_holds<R, T>()
        where
            R: Runtime,
            T: Send + 'static,
        {
            fn inner<X: Send + Sync + 'static>() {}
            inner::<R::Mutex<T>>();
        }
        fn _generic_rwlock_bound_holds<R, T>()
        where
            R: Runtime,
            T: Send + Sync + 'static,
        {
            fn inner<X: Send + Sync + 'static>() {}
            inner::<R::RwLock<T>>();
        }
        _generic_mutex_bound_holds::<R, u32>();
        _generic_rwlock_bound_holds::<R, u32>();
    }

    // Concrete instantiation so the generic above is actually
    // monomorphised at build time (otherwise dead code
    // elimination can let bound violations slip).
    const _: fn() = || {
        let rt: CoopRuntime<NopClock> = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let clock = CoopTime::new(&rt);
        runtime_and_time_compose_in_generic_code(&rt, &clock);
    };

    #[derive(Clone, Default)]
    struct NopClock;
    impl ClockSource for NopClock {
        fn now_us(&self) -> u64 {
            0
        }
    }
}

#[cfg(all(test, not(feature = "session-slot")))]
mod tests {
    use super::*;
    use crate::atomic::AtomicU64;
    use crate::time::{ClockSource, CoopTime};
    use core::pin::Pin;
    use wz_runtime_core::TimeSource;

    // Host-side ClockSource: monotonic, no real time progression.
    // Tests advance the clock manually via tick(); guarantees no
    // wall-clock dependence so the suite is flake-free.
    #[derive(Clone)]
    struct TestClock {
        now: Arc<AtomicU64>,
    }

    impl TestClock {
        fn new() -> Self {
            Self {
                now: Arc::new(AtomicU64::new(0)),
            }
        }

        fn tick_us(&self, by: u64) {
            self.now.fetch_add(by, Ordering::Release);
        }
    }

    impl ClockSource for TestClock {
        fn now_us(&self) -> u64 {
            self.now.load(Ordering::Acquire)
        }
    }

    /// A clock set by hand that counts its readings.
    #[derive(Clone)]
    struct ReadCountingClock {
        now: Arc<AtomicU64>,
        reads: Arc<AtomicU64>,
    }

    impl ReadCountingClock {
        fn new() -> Self {
            Self {
                now: Arc::new(AtomicU64::new(0)),
                reads: Arc::new(AtomicU64::new(0)),
            }
        }

        fn set_us(&self, at: u64) {
            self.now.store(at, Ordering::Release);
        }

        fn reads(&self) -> u64 {
            self.reads.load(Ordering::Acquire)
        }
    }

    impl ClockSource for ReadCountingClock {
        fn now_us(&self) -> u64 {
            self.reads.fetch_add(1, Ordering::AcqRel);
            self.now.load(Ordering::Acquire)
        }
    }

    /// The time to the next timer reads the clock only where a timer is registered: a runtime
    /// with none answers `None` with no reading, as a link's step asks after every unit of its
    /// input. With one registered it is the deadline less the clock's reading. CONTROL: the timer
    /// is registered. Turned red by a reading made before the queue is asked.
    #[test]
    fn the_time_to_the_next_timer_reads_no_clock_where_none_is_registered() {
        let clock = ReadCountingClock::new();
        let rt = CoopRuntime::try_new(clock.clone()).expect("the heap has room");
        let before = clock.reads();
        assert_eq!(rt.time_to_next_timer_us(), None);
        assert_eq!(clock.reads(), before, "no timer, no reading of the clock");
        clock.set_us(1_000);
        assert!(
            rt.timers()
                .register(5_000, core::task::Waker::noop().clone()),
            "CONTROL: the timer is registered"
        );
        assert_eq!(rt.time_to_next_timer_us(), Some(4_000));
        assert_eq!(clock.reads(), before + 1, "one reading with a timer");
    }

    /// Default trivial clock for tests that do not care about time
    /// (spawn / nested-spawn / unit-output / string-round-trip).
    #[derive(Clone, Default)]
    struct NopClock;
    impl ClockSource for NopClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// On a host the runtime's try answers a value another thread holds with `None` and does not
    /// wait for it, as the tokio runtime's does: what lets a droppable message give up on a
    /// conduit a blocking sender holds while it waits for its link's room. Once the holder lets
    /// go, the try runs.
    #[cfg(feature = "host-lock")]
    #[test]
    fn a_value_another_thread_holds_is_tried_without_waiting() {
        extern crate std;
        use std::sync::mpsc::channel;
        type R = CoopRuntime<NopClock>;
        let value = std::sync::Arc::new(<R as Runtime>::new_mutex(0u32));
        let (inside_tx, inside_rx) = channel::<()>();
        let (release_tx, release_rx) = channel::<()>();
        let holder = {
            let value = value.clone();
            std::thread::spawn(move || {
                <R as Runtime>::with_mutex_mut(&*value, |held| {
                    *held += 1;
                    inside_tx.send(()).expect("the test is listening");
                    // Bounded, so a try that waited for the holder (the trait's default) reads
                    // as `Some` and not as a test that never ends.
                    let _ = release_rx.recv_timeout(std::time::Duration::from_secs(3));
                });
            })
        };
        inside_rx.recv().expect("the holder is inside the value");
        assert_eq!(
            <R as Runtime>::try_with_mutex_mut(&*value, |held| *held),
            None,
            "a value another thread holds is not waited for"
        );
        let _ = release_tx.send(());
        holder.join().expect("the holder ran");
        assert_eq!(
            <R as Runtime>::try_with_mutex_mut(&*value, |held| *held),
            Some(1)
        );
    }

    /// A runtime that lends its values under its owner's lock runs each closure on the value and
    /// never finds a holder to wait for, and its tasks run as the shared runtime's do: it is the
    /// same runtime state read under another lock type.
    #[test]
    fn a_confined_runtime_lends_values_its_owner_holds() {
        type R = CoopRuntime<NopClock, DefaultDriver, Confined<crate::sync::tests::TestOwner>>;
        let shared = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let rt: R = shared.confined();
        let value = <R as Runtime>::new_mutex(1u32);
        <R as Runtime>::with_mutex_mut(&value, |held| *held += 1);
        assert_eq!(
            <R as Runtime>::try_with_mutex_mut(&value, |held| *held),
            Some(2)
        );
        let h = rt.spawn(async { 7u8 });
        assert_eq!(
            shared.live_task_count(),
            1,
            "the task is in the one table both handles read"
        );
        assert_eq!(rt.block_on(h).expect("not stalled").expect("spawn ok"), 7);
    }

    #[test]
    fn spawn_resolves_to_future_output() {
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let h = rt.spawn(async { 42_u32 });
        let result = rt.block_on(h).expect("not stalled");
        assert_eq!(result.expect("spawn ok"), 42);
    }

    #[test]
    fn spawn_unit_output_resolves_to_ok_unit() {
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let h = rt.spawn(async {});
        rt.block_on(h)
            .expect("not stalled")
            .expect("spawn returns Ok(())");
    }

    #[test]
    fn spawn_string_output_round_trips() {
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let h = rt.spawn(async { alloc::string::String::from("payload") });
        let s = rt.block_on(h).expect("not stalled").expect("spawn ok");
        assert_eq!(s, "payload");
    }

    #[test]
    fn nested_spawn_resolves_inner_first() {
        // R311av-pre Decision 5 — CoopRuntime.clone() captured into
        // a task closure can spawn nested tasks. Pin the contract:
        // outer task spawns an inner task, awaits it, and returns
        // inner+1.
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let rt2 = rt.clone();
        let h = rt.spawn(async move {
            let inner = rt2.spawn(async { 100_u32 });
            inner.await.expect("inner ok") + 1
        });
        assert_eq!(rt.block_on(h).expect("not stalled").expect("outer ok"), 101);
    }

    #[test]
    fn time_now_monotonic_ms_reflects_clock_advance() {
        let clock = TestClock::new();
        let rt = CoopRuntime::try_new(clock.clone()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let t0 = time.now_monotonic_ms();
        clock.tick_us(2_500); // 2.5ms
        let t1 = time.now_monotonic_ms();
        assert_eq!(t0, 0);
        assert_eq!(t1, 2);
    }

    #[test]
    fn time_now_monotonic_us_is_the_clocks_own_resolution_on_the_same_epoch() {
        let clock = TestClock::new();
        clock.tick_us(40_000);
        let rt = CoopRuntime::try_new(clock.clone()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        assert_eq!(time.now_monotonic_us(), 0, "the epoch is the construction");
        clock.tick_us(2_537);
        assert_eq!(
            time.now_monotonic_us(),
            2_537,
            "not rounded to a millisecond"
        );
        assert_eq!(
            time.now_monotonic_ms(),
            time.now_monotonic_us() / 1000,
            "the two readings share one epoch"
        );
    }

    /// A deadline in milliseconds on an instance's epoch is the clock's reading at that
    /// millisecond's start: the epoch is the construction's reading, not the clock's zero, and the
    /// reading a microsecond before it is the millisecond before. Turned red by a conversion that
    /// leaves the epoch out or rounds.
    #[test]
    fn time_us_at_ms_is_the_reading_at_which_that_millisecond_starts() {
        let clock = TestClock::new();
        clock.tick_us(40_250);
        let rt = CoopRuntime::try_new(clock.clone()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        assert_eq!(time.us_at_ms(0), 40_250, "the epoch");
        assert_eq!(time.us_at_ms(3), 43_250);
        assert_eq!(time.ms_at(time.us_at_ms(3)), 3);
        assert_eq!(
            time.ms_at(time.us_at_ms(3) - 1),
            2,
            "the millisecond before"
        );
        clock.tick_us(3_000);
        assert_eq!(
            time.now_monotonic_ms(),
            3,
            "the clock at that reading reads the millisecond"
        );
    }

    #[test]
    fn sleep_completes_when_clock_advances_past_deadline() {
        // R311bc: SleepFuture registers its waker on the timer
        // queue on first Pending poll. The driver task ticks the
        // clock once per executor pass + yields; each
        // run_until_idle calls pop_expired(now), and once the
        // clock crosses the 5ms deadline the registered waker
        // fires and the sleep task is polled to Ready.
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let clock = rt.clock().clone();
        let time = CoopTime::new(&rt);
        let advance_clock = clock.clone();
        rt.spawn(async move {
            loop {
                advance_clock.tick_us(10_000);
                YieldOnce::default().await;
            }
        });
        let h = rt.spawn(async move {
            time.sleep(5).await; // 5ms; clock bumps 10ms per pass
            7_u32
        });
        assert_eq!(rt.block_on(h).expect("not stalled").expect("ok"), 7);
    }

    #[test]
    fn sleep_zero_resolves_immediately() {
        // R311bc edge: ms=0 yields to runtime; with clock at
        // construction-time t=0 the deadline is exactly now and
        // the first poll sees `now_us >= deadline_us` and returns
        // Ready without ever registering on the timer queue.
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let h = rt.spawn(async move {
            time.sleep(0).await;
            123_u32
        });
        assert_eq!(rt.block_on(h).expect("not stalled").expect("ok"), 123);
    }

    #[test]
    fn timer_queue_pending_count_tracks_registered_sleeps() {
        // R311bc diagnostic surface: while a sleep is pending the
        // queue's pending_count() reports >= 1. Drives the runtime
        // through one executor pass (so the sleep registers via
        // its first Pending poll) and then samples the count.
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let _h = rt.spawn(async move {
            time.sleep(100).await;
        });
        // Single pass: the spawned task is initially ready (wake
        // flag = true on spawn), polls, registers a sleep on the
        // queue, returns Pending.
        rt.run_until_idle();
        assert!(
            rt.timers().pending_count() >= 1,
            "after first run_until_idle the sleep should have \
             registered a timer entry, pending_count was {}",
            rt.timers().pending_count()
        );
    }

    /// Yield once: returns `Pending` on the first poll (registering
    /// the waker for wake-by-ref) and `Ready(())` on subsequent
    /// polls. Used in the sleep test to break the driver task out
    /// of an infinite tight loop.
    #[derive(Default)]
    struct YieldOnce {
        yielded: bool,
    }

    impl Future for YieldOnce {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.yielded {
                Poll::Ready(())
            } else {
                self.yielded = true;
                cx.waker().wake_by_ref();
                Poll::Pending
            }
        }
    }

    #[test]
    fn timeout_inner_ready_returns_ok() {
        // Trait `timeout` contract: inner future Ready before
        // deadline elapsed → Ok(output). With TestClock not
        // advancing, the deadline never elapses; an immediately-
        // ready inner future resolves Ok.
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let h = rt.spawn(async move { time.timeout(1000, async { 99_u32 }).await });
        let result = rt.block_on(h).expect("not stalled").expect("spawn ok");
        assert_eq!(result.expect("inner ok"), 99);
    }

    #[test]
    fn timeout_inner_pending_past_deadline_returns_elapsed() {
        // Trait `timeout` contract: inner Pending after deadline
        // elapsed → Err(TimeoutElapsed). We arrange this by making
        // the inner future a NeverReady self-waker and advancing
        // the clock past the deadline via a driver. R311bc: the
        // outer TimeoutFuture registers its waker on the timer
        // queue exactly once; subsequent polls re-check the inner
        // + the deadline without re-registering.
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let clock = rt.clock().clone();
        let time = CoopTime::new(&rt);
        let advance_clock = clock.clone();
        rt.spawn(async move {
            loop {
                advance_clock.tick_us(10_000);
                YieldOnce::default().await;
            }
        });
        let h = rt.spawn(async move {
            // 1ms timeout; clock bumps 10ms per pass → first re-poll
            // will see clock > deadline → Err(TimeoutElapsed).
            time.timeout(1, NeverReady).await
        });
        let result = rt.block_on(h).expect("not stalled").expect("spawn ok");
        assert!(
            result.is_err(),
            "timeout should resolve to Err(TimeoutElapsed) but got Ok"
        );
    }

    /// Always Pending. Self-wakes so the timeout future can re-poll.
    struct NeverReady;

    impl Future for NeverReady {
        type Output = ();
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    #[test]
    fn abort_resolves_handle_to_join_cancelled() {
        // R311bd: spawn a task that never completes (NeverReady
        // self-waker would dominate the executor; instead use a
        // sleep on a never-advanced clock so the registered timer
        // queue waiter never fires). Abort the handle; the await
        // should resolve immediately to Err(JoinCancelled) via
        // the synchronous JoinState write inside abort().
        use wz_runtime_core::RuntimeError;
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let h = rt.spawn(async move {
            time.sleep(u64::MAX / 2).await; // effectively forever
            999_u32
        });
        h.abort();
        // After abort, the next iteration of the executor will
        // sweep the slot and drop the task body; the handle itself
        // already resolved synchronously inside abort. block_on
        // polls the handle once, sees JoinCancelled, returns.
        let result = rt.block_on(h).expect("not stalled");
        assert!(
            matches!(result, Err(RuntimeError::JoinCancelled)),
            "expected JoinCancelled, got {result:?}"
        );
    }

    #[test]
    fn abort_after_completion_is_noop() {
        // R311bd: a task that completes naturally before abort
        // arrives stores its Ok(output) in JoinState; the later
        // abort sees result.is_some() and skips the JoinCancelled
        // write. The handle resolves to Ok(output).
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let h = rt.spawn(async { 17_u32 });
        // First drive the task to completion via block_on. We
        // can't await the handle here because we need to keep it
        // alive for the post-completion abort call; instead we
        // run_until_idle until JoinState has a result.
        // The spawned task is ready (wake_flag=true on spawn); a
        // single run_until_idle pass polls it to Ready.
        rt.run_until_idle();
        // Now abort — the wrapper has already stored Ok(17), so
        // abort's is_none() guard short-circuits.
        h.abort();
        let result = rt.block_on(h).expect("not stalled");
        assert_eq!(result.expect("ok preserved"), 17);
    }

    #[test]
    fn abort_is_idempotent() {
        // R311bd: repeated abort calls are no-ops after the first.
        // The first abort writes JoinCancelled; subsequent calls
        // see result.is_some() and skip the write (and the
        // cancel_flag.store(true) is itself idempotent).
        use wz_runtime_core::RuntimeError;
        let rt = CoopRuntime::try_new(TestClock::new()).expect("the heap has room");
        let time = CoopTime::new(&rt);
        let h = rt.spawn(async move {
            time.sleep(u64::MAX / 2).await;
            42_u32
        });
        h.abort();
        h.abort();
        h.abort();
        let result = rt.block_on(h).expect("not stalled");
        assert!(matches!(result, Err(RuntimeError::JoinCancelled)));
    }

    /// A future that nothing can wake, with no task and no timer beside it, is answered as a
    /// stall rather than waited on forever or panicked over.
    #[test]
    fn a_future_nothing_can_wake_is_refused_as_stalled() {
        use wz_runtime_core::RuntimeError;
        let rt = CoopRuntime::try_new(NopClock).expect("the heap has room");
        let result = rt.block_on(core::future::pending::<()>());
        assert!(matches!(result, Err(RuntimeError::Stalled)), "{result:?}");
    }
}
