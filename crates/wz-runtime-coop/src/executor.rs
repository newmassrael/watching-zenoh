// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The cooperative task pool: one executor for every profile of this runtime.
//!
//! A task is a CELL of a table ([`TaskCell`]): its future is written into the cell's bytes in
//! place, its wake and cancel flags are the cell's own, its result is written into the same bytes
//! after it, and when the task and its handle are both done the cell is free for the next. A
//! spawn allocates nothing, and a table that cannot take a task refuses it, COUNTED
//! ([`ExecutorState::refusals`]).
//!
//! ## Where the table lies
//!
//! - In a `static` the image declares (`TaskTable`, `session-slot`), which the runtime's cell
//!   starts (`RuntimeCell`): no heap at all.
//! - Reserved once, when the runtime is made (`CoopRuntime::try_reserved`, the heap profile):
//!   `tasks` cells and their `task_bytes` each, in one block. What an engine that owes no
//!   allocation after its open asks for: the table is the open's, and a spawn past it is refused.
//! - Grown when every cell is taken (`CoopRuntime::try_new`, the heap profile), by a chunk of bare
//!   cells that never moves; a cell keeps the bytes a spawn gave it for the next task that fits
//!   them, so a program that spawns the same tasks again allocates nothing after the first. A
//!   table reserved while its open lasts (`CoopRuntime::try_opening`) holds such cells beside the ones
//!   it reserved. What these do is reached only through the table that has them, so a runtime
//!   whose table is reserved links none of it.
//! - Reserved once for one task at most (`CoopRuntime::try_reserved_for_one`), for an engine whose
//!   session holds one link at a time: its passes, spawns and sweeps look at that cell alone
//!   (`Walks`), and only the making of such a table names them, as only the making of a table of
//!   many names theirs, so a build whose runtimes are all of one cell links no walk of many.
//! - No cell at all (`RuntimeForm::Taskless`), for an engine whose read steps its one link itself
//!   and spawns nothing: a spawn is refused, counted, and a pass walks nothing, so such a build
//!   links no pass, spawn or sweep over a cell.
//!
//! The first two refuse a task too large for their cells, or with an alignment past
//! [`CELL_ALIGN`], as [`SpawnRefusal::TooLarge`] with the future handed back; the third gives
//! the cell the bytes the task needs.
//!
//! ## Wakers and handles
//!
//! A waker is a reference to its task's cell, and waking it raises the cell's flag: no waker
//! allocates. A stale waker (a task that ended, a cell that was reused) raises the flag of the
//! cell's next task, which polls once for nothing: a spurious wake is allowed. The tables the
//! runtime owns (reserved, grown) are kept by a count: the runtime, every waker and every join
//! handle hold one, so a waker kept past the runtime (a socket's readiness, say) still points at
//! a cell, and the tasks themselves are dropped when the runtime is, as a heap of boxed futures
//! dropped them.
//!
//! ## The contract this makes with the profile
//!
//! The table is `Sync` by the profile's own rule and not by anything a compiler can check: tasks
//! are polled by ONE executor at a time (one core, or the engine's lock), and the only thing an
//! interrupt or another thread may do to a cell is raise its wake flag. Every other field is
//! touched only inside a critical section.

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::cell::RefCell;
use core::cell::{Cell, UnsafeCell};
use core::future::Future;
use core::marker::PhantomData;
#[cfg(feature = "session-slot")]
use core::mem::MaybeUninit;
use core::mem::{align_of, size_of, ManuallyDrop};
use core::pin::Pin;
use core::ptr;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::ptr::NonNull;
use core::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::boxed::Box;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use alloc::vec::Vec;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use core::alloc::Layout;
use critical_section::{CriticalSection, Mutex};
use wz_runtime_core::RuntimeError;

use crate::atomic::{AtomicBool, Ordering};
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::const_layout;
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
use crate::kept::{Kept, Shared, SharedClaim};

pub use crate::yield_now::{yield_now, YieldNow};

/// The alignment every cell's bytes have: the most a task's future or its output may ask for of a
/// fixed table.
pub const CELL_ALIGN: usize = 16;

/// The cells a grown table adds first, and the least it adds when it grows again.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
const FIRST_CHUNK: usize = 4;

/// How far a cell has come.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// Nobody holds it; the next spawn may take it.
    Free,
    /// Taken by a spawn that is writing its future in.
    Spawning,
    /// Holds a future that is between polls.
    Live,
    /// The executor is polling, sweeping or finishing it.
    Polling,
    /// The task is over. Its output (or its cancellation) waits for the handle.
    Done,
}

/// How a cell's future is driven and dropped, written when the future is: the
/// three functions that know its type.
#[derive(Clone, Copy)]
struct Ops {
    /// Poll the future at the buffer; on `Ready` drop it there and write its
    /// output at the offset.
    poll: unsafe fn(*mut u8, usize, &mut Context<'_>) -> Poll<()>,
    /// Drop the future at the buffer (a task that is swept before it ends).
    drop_future: DropFn,
    /// Drop the output at the buffer (a result no handle took); `None` for an output with
    /// nothing to drop, whose cell is then freed in the section that ends its task.
    drop_output: Option<DropFn>,
}

/// Drop the value at the buffer, of a type erased with the task that wrote it.
type DropFn = unsafe fn(*mut u8);

/// A cell taken for a task and the bytes its future goes into, or why none was.
type CellClaim = Result<(&'static TaskCell, *mut u8), SpawnRefusal>;

/// What a cell's bookkeeping holds; touched only inside a critical section.
struct Meta {
    state: State,
    /// The local set (`CoopLocalSet`) the task was spawned on, 0 for none: a set counts its own
    /// tasks, and the heap profile's drops them when the set is gone.
    set: u32,
    /// A handle still points at this cell: it is not freed until the handle is
    /// consumed or dropped, so a handle never reads the next task's result.
    handle: bool,
    /// The handle aborted the task before it ended: it reads `JoinCancelled`.
    aborted: bool,
    /// The task's output is in the buffer at `out_off`.
    has_output: bool,
    out_off: usize,
    join_waker: Option<Waker>,
    ops: Option<Ops>,
    /// The cell's bytes and their length: set once for a fixed table, and for a grown one each
    /// time a task needs more than the cell has.
    buf: *mut u8,
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    cap: usize,
    /// The alignment the bytes of a grown table's cell were allocated with.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    buf_align: usize,
}

impl Meta {
    const fn new() -> Self {
        Self {
            state: State::Free,
            set: 0,
            handle: false,
            aborted: false,
            has_output: false,
            out_off: 0,
            join_waker: None,
            ops: None,
            buf: ptr::null_mut(),
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            cap: 0,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            buf_align: CELL_ALIGN,
        }
    }
}

/// One task's cell: two flags an interrupt may touch and the bookkeeping that only
/// a critical section may.
pub struct TaskCell {
    wake: AtomicBool,
    cancel: AtomicBool,
    /// Whether the task has produced a result or was aborted, since the cell was last taken for a
    /// task: written beside the bookkeeping that says so, inside a critical section, and read
    /// without one by the task's handle (`TaskJoin::is_finished`), so a session that looks at
    /// each of its links' tasks at a step takes no section to do it.
    ended: AtomicBool,
    /// Reached only inside a critical section (`Self::with_meta`).
    meta: UnsafeCell<Meta>,
    /// The count of the store that owns the cell, which a waker and a handle hold one of; null for
    /// a cell of a `static` table, which is never freed. Written when the cell is made and never
    /// after.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    owner: *const Kept,
}

// SAFETY: see the module's contract. The flags are atomics; `meta` is reached only inside a
// critical section, by closures that run no code but this module's; the cell's bytes are written
// only by the one claimant of the cell (state `Spawning`) and the one poller (state `Polling`),
// which the state word makes exclusive; `owner` is only read once the cell is handed out.
unsafe impl Sync for TaskCell {}

impl TaskCell {
    #[cfg(feature = "session-slot")]
    const fn new() -> Self {
        Self {
            wake: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            meta: UnsafeCell::new(Meta::new()),
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            owner: ptr::null(),
        }
    }

    /// A free cell over `cap` bytes at `buf` (none for a bare one) of the store `owner` (null for
    /// a cell no store holds).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn owned(buf: *mut u8, cap: usize, owner: *const Kept) -> Self {
        let mut meta = Meta::new();
        meta.buf = buf;
        meta.cap = cap;
        Self {
            wake: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            meta: UnsafeCell::new(meta),
            owner,
        }
    }

    /// Write at `place` the free cell [`Self::owned`] makes. Out of line: a store's cells are
    /// written by one loop, and a loop of stores alone is laid out twice over and once more for
    /// the cells left over, where one that calls is laid out once.
    ///
    /// # Safety
    /// `place` is valid for a write of a cell and aligned for one.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[inline(never)]
    unsafe fn write_owned(place: *mut Self, buf: *mut u8, cap: usize, owner: *const Kept) {
        // SAFETY: the caller's contract.
        unsafe { place.write(Self::owned(buf, cap, owner)) };
    }

    /// Run `f` on the cell's bookkeeping, inside a critical section.
    ///
    /// The section is what keeps another context off the bookkeeping: a join handle is `Send`, so
    /// one may be polled or dropped on another thread than the executor's. `f` reads and writes
    /// fields and runs no other code: a waker it takes out is woken or dropped by the caller after,
    /// and one it stores was cloned before, so no code of another crate runs while the
    /// bookkeeping is borrowed and none can borrow it again on the same thread.
    fn with_meta<R>(&self, f: impl FnOnce(&mut Meta) -> R) -> R {
        crate::cs::with(|cs| self.meta_in(cs, f))
    }

    /// Run `f` on the cell's bookkeeping inside the section `cs` the caller holds: what lets one
    /// section look at several cells in turn, a pass settling one cell and looking at the next.
    /// The rule is [`Self::with_meta`]'s, and the borrow ends with `f`, so no two are alive.
    fn meta_in<R>(&self, _cs: CriticalSection<'_>, f: impl FnOnce(&mut Meta) -> R) -> R {
        // SAFETY: the caller holds a critical section, so one context reaches the bookkeeping;
        // nothing `f` runs reaches this cell's bookkeeping again.
        f(unsafe { &mut *self.meta.get() })
    }
}

/// Free the cell whose bookkeeping this is. Its bytes stay with it, for the next task.
///
/// The cell is freed only once no handle holds it, and a handle that lets go takes its waker with
/// it ([`TaskJoin`]), so there is no waker to drop here, which no section could do.
fn free(meta: &mut Meta) {
    debug_assert!(
        meta.join_waker.is_none(),
        "a cell no handle holds keeps no handle's waker"
    );
    meta.ops = None;
    meta.has_output = false;
    meta.aborted = false;
    meta.handle = false;
    meta.set = 0;
    meta.state = State::Free;
}

/// Take a count on the store that owns `cell`, for a waker or a handle that will point at it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn retain(cell: &TaskCell) {
    if !cell.owner.is_null() {
        // SAFETY: the caller reached the cell through the executor or through a waker or handle
        // that holds a count, so the store is alive.
        unsafe { &*cell.owner }.retain();
    }
}

/// A cell of a `static` table needs no count: it is never freed.
#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
fn retain(_cell: &TaskCell) {}

/// Give back a count `retain` took on `owner`. The store may be freed by it, with the cell the
/// count was taken for: nothing reads the cell after.
///
/// # Safety
/// `owner` is a cell's `owner`, and the caller holds a count on it that it gives back here.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe fn release_owner(owner: *const Kept) {
    if let Some(owner) = NonNull::new(owner.cast_mut()) {
        // SAFETY: the caller's contract.
        unsafe { Kept::release(owner) }
    }
}

/// The bytes of one cell of a `static` table.
#[cfg(feature = "session-slot")]
#[repr(C, align(16))]
struct TaskBytes<const BYTES: usize>(UnsafeCell<MaybeUninit<[u8; BYTES]>>);

#[cfg(feature = "session-slot")]
const _: () = assert!(align_of::<TaskBytes<1>>() == CELL_ALIGN);

/// The task table an image declares: `TASKS` cells of `BYTES` bytes each, in a
/// `static`, which the runtime's cell (`RuntimeCell`) holds.
#[cfg(feature = "session-slot")]
pub struct TaskTable<const TASKS: usize, const BYTES: usize> {
    cells: [TaskCell; TASKS],
    bytes: [TaskBytes<BYTES>; TASKS],
}

// SAFETY: see the module's contract; the bytes are reached only through a cell's
// own state word.
#[cfg(feature = "session-slot")]
unsafe impl<const TASKS: usize, const BYTES: usize> Sync for TaskTable<TASKS, BYTES> {}

#[cfg(feature = "session-slot")]
impl<const TASKS: usize, const BYTES: usize> TaskTable<TASKS, BYTES> {
    /// A table of free cells.
    pub const fn new() -> Self {
        Self {
            cells: [const { TaskCell::new() }; TASKS],
            bytes: [const { TaskBytes(UnsafeCell::new(MaybeUninit::uninit())) }; TASKS],
        }
    }

    /// Give each cell its bytes. Once, when the runtime that owns the table
    /// starts: the table is a `static` and a `const fn` cannot point a field at
    /// another of the same value.
    pub(crate) fn link(&'static self) -> ExecutorState {
        for (cell, bytes) in self.cells.iter().zip(self.bytes.iter()) {
            cell.with_meta(|meta| meta.buf = bytes.0.get().cast::<u8>());
        }
        ExecutorState::over(Cells::Table(&self.cells), Some(BYTES), &MANY_CELLS)
    }
}

#[cfg(feature = "session-slot")]
impl<const TASKS: usize, const BYTES: usize> Default for TaskTable<TASKS, BYTES> {
    fn default() -> Self {
        Self::new()
    }
}

/// The cells of a table the runtime owns, and the bytes of the cells it reserved, in one block.
///
/// Held by a count: the executor, every waker and every join handle of its cells. Its cells lie
/// where `new` wrote them until the store goes, so a reference to one is good for as long as a
/// count is held. A table that takes memory after it is made holds stores of bare cells besides
/// (`TakesMemory`), which a spawn gives the bytes a task needs (`fit_cell`); only such a store
/// gives those bytes back when it goes.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
pub(crate) struct TaskStore {
    /// The cells, at the front of the block: written by `new`, dropped by the store's drop.
    cells: *const [TaskCell],
    /// The block, null when the store has no bytes at all or its block is not its own to give back
    /// (one placed in counted memory), and its layout.
    block: *mut u8,
    layout: Layout,
    /// The bytes each cell has of the block; `None` for bare cells, and for a store whose bytes
    /// would lie past the address space, whose cells have none and take no task.
    cell_bytes: Option<usize>,
    /// Gives back the bytes a spawn gave bare cells; `None` for a store whose cells' bytes are the
    /// block's, so a runtime that reserves its table links none of it.
    unfit: Option<fn(&[TaskCell])>,
}

// SAFETY: the cells are `Sync` by the module's contract, and the block is reached only through
// them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl Send for TaskStore {}
// SAFETY: as above.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe impl Sync for TaskStore {}

/// How a store's cells and their bytes lie in its block: the cells first, then each cell's bytes.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
#[derive(Clone, Copy)]
pub(crate) struct StoreLayout {
    /// The cells: none for a count whose cells would lie past the address space.
    count: usize,
    /// The block, its bytes padded to its alignment.
    layout: Layout,
    /// Where the first cell's bytes start in the block, how far apart each cell's are and how many
    /// each has; `None` for bare cells, and for bytes that would lie past the address space.
    reserved: Option<(usize, usize, usize)>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl StoreLayout {
    /// The block of `count` cells, each with `bytes` behind the cells at steps of the cells'
    /// alignment when `bytes` is given, bare otherwise. `AT_MOST_ONE`: a count past one is held
    /// to one. A `const fn`, so the span a runtime is placed in is a constant where its rows are
    /// (`crate::runtime_impl::CoopRuntime::placed_layout`).
    pub(crate) const fn of<const AT_MOST_ONE: bool>(count: usize, bytes: Option<usize>) -> Self {
        let count = if AT_MOST_ONE && count > 1 { 1 } else { count };
        let (count, cells_layout) = match const_layout::array::<TaskCell>(count) {
            Some(layout) => (count, layout),
            None => (0, Layout::new::<[TaskCell; 0]>()),
        };
        let reserved = match bytes {
            Some(bytes) => Self::bytes_after(cells_layout, count, bytes),
            None => None,
        };
        let (layout, reserved) = match reserved {
            Some((layout, offset, stride, bytes)) => (layout, Some((offset, stride, bytes))),
            None => (cells_layout, None),
        };
        Self {
            count,
            layout: const_layout::pad_to_align(layout),
            reserved,
        }
    }

    /// The block of `count` cells laid out as `cells` with `bytes` behind each, at steps of the
    /// cells' alignment: the block, where the first cell's bytes start, the step and `bytes`.
    /// `None` past the address space.
    const fn bytes_after(
        cells: Layout,
        count: usize,
        bytes: usize,
    ) -> Option<(Layout, usize, usize, usize)> {
        let stride = round_up(if bytes > 1 { bytes } else { 1 }, CELL_ALIGN);
        let Some(tail_bytes) = stride.checked_mul(count) else {
            return None;
        };
        let Some(tail) = const_layout::layout(tail_bytes, CELL_ALIGN) else {
            return None;
        };
        match const_layout::extend(cells, tail) {
            Some((layout, offset)) => Some((layout, offset, stride, bytes)),
            None => None,
        }
    }

    /// The block's bytes and alignment.
    pub(crate) const fn layout(&self) -> Layout {
        self.layout
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl TaskStore {
    /// `count` free cells in one block of the heap: each with `bytes` of the block behind the
    /// cells, at steps of the cells' alignment, when `bytes` is given; bare otherwise, with `unfit`
    /// to give back what spawns give them. Bytes past the address space are not reserved: the cells
    /// are made with none and a spawn is refused at the call, counted. A count past it makes no
    /// cells. `AT_MOST_ONE`: a count past one is held to one, which the layout and the writing of
    /// the cells are then made for. The tests' making: a heap that refuses ends the program.
    #[cfg(test)]
    fn new<const AT_MOST_ONE: bool>(
        count: usize,
        bytes: Option<usize>,
        unfit: Option<fn(&[TaskCell])>,
    ) -> Shared<Self> {
        match Self::try_new::<AT_MOST_ONE>(count, bytes, unfit) {
            Some(store) => store,
            None => alloc::alloc::handle_alloc_error(
                StoreLayout::of::<AT_MOST_ONE>(count, bytes).layout,
            ),
        }
    }

    /// `count` free cells in one block of the heap: each with `bytes` of the block behind the
    /// cells, at steps of the cells' alignment, when `bytes` is given; bare otherwise, with `unfit`
    /// to give back what spawns give them. Bytes past the address space are not reserved: the cells
    /// are made with none and a spawn is refused at the call, counted. A count past it makes no
    /// cells. `AT_MOST_ONE`: a count past one is held to one. `None`, having kept nothing of the
    /// heap, when the heap refuses the block or the store's count.
    fn try_new<const AT_MOST_ONE: bool>(
        count: usize,
        bytes: Option<usize>,
        unfit: Option<fn(&[TaskCell])>,
    ) -> Option<Shared<Self>> {
        let laid = StoreLayout::of::<AT_MOST_ONE>(count, bytes);
        let layout = laid.layout;
        let block = if layout.size() == 0 {
            ptr::null_mut()
        } else {
            // SAFETY: the layout's size is not zero.
            let block = unsafe { alloc::alloc::alloc(layout) };
            if block.is_null() {
                return None;
            }
            block
        };
        let Some(claim) = SharedClaim::try_new() else {
            if !block.is_null() {
                // SAFETY: the block was allocated with this layout above, and no store holds it.
                unsafe { alloc::alloc::dealloc(block, layout) };
            }
            return None;
        };
        Some(Self::over(laid, block, true, unfit, claim))
    }

    /// The store `laid` lays out, its count at `header` and its block at `block` (null for a
    /// layout of no bytes), both in memory `memory` keeps, written where it stays: the store holds
    /// a count of it, given back when the store's last holder lets go, and gives no block back of
    /// its own.
    ///
    /// # Safety
    /// `header` is aligned and valid for a write of `Shared::<TaskStore>::layout()`, `block` for
    /// `laid.layout`, the two apart, and nothing else uses them while a count of `memory` is held;
    /// `memory` is live and its memory holds both.
    pub(crate) unsafe fn placed(
        laid: StoreLayout,
        header: NonNull<u8>,
        block: *mut u8,
        memory: NonNull<Kept>,
    ) -> Shared<Self> {
        // SAFETY: the caller's.
        let claim = unsafe { SharedClaim::placed(header, memory) };
        Self::over(laid, block, false, None, claim)
    }

    /// The store of the cells `laid` lays out in `block`, written field by field at `claim`,
    /// where it stays, so no frame moves it there: the block is the store's to give back when
    /// `owns`. The store is held before its cells are written, so each cell is written once,
    /// naming the count it is held by: the store is not shared and reads no cell until this
    /// returns it.
    fn over(
        laid: StoreLayout,
        block: *mut u8,
        owns: bool,
        unfit: Option<fn(&[TaskCell])>,
        claim: SharedClaim<Self>,
    ) -> Shared<Self> {
        let first: *mut TaskCell = if block.is_null() {
            NonNull::dangling().as_ptr()
        } else {
            block.cast()
        };
        // Where the first cell's bytes start, how far apart each cell's are and how many each has:
        // a bare cell's are at null, a step of none apart, so every cell is written by one body.
        // `wrapping_add` and not `add`: no cell's bytes are reached until a spawn takes the cell.
        let (base, stride, cap) = match laid.reserved {
            Some((offset, stride, bytes)) => (block.wrapping_add(offset), stride, bytes),
            None => (ptr::null_mut(), 0, 0),
        };
        let count = laid.count;
        let place = claim.value().as_ptr();
        // SAFETY: the claim's place holds no store yet, and each field is written once through a
        // pointer to it; the cells the store names are written below, before anything reads them.
        let store = unsafe {
            ptr::addr_of_mut!((*place).cells)
                .write(ptr::slice_from_raw_parts(first.cast_const(), count));
            ptr::addr_of_mut!((*place).block).write(if owns { block } else { ptr::null_mut() });
            ptr::addr_of_mut!((*place).layout).write(laid.layout);
            ptr::addr_of_mut!((*place).cell_bytes).write(laid.reserved.map(|(.., bytes)| bytes));
            ptr::addr_of_mut!((*place).unfit).write(unfit);
            claim.written()
        };
        let owner = Shared::kept(&store).as_ptr().cast_const();
        for at in 0..count {
            // The strides of `count` cells were laid out without overflow, so no product wraps,
            // and each lies inside the block.
            let buf = base.wrapping_add(at.wrapping_mul(stride));
            // SAFETY: `at` is below `count`, so the place is one of the block's cells, aligned for
            // one, written once here and read by nothing before.
            unsafe { TaskCell::write_owned(first.add(at), buf, cap, owner) };
        }
        store
    }

    /// The store's cells.
    fn cells(&self) -> &'static [TaskCell] {
        // SAFETY: the cells lie where `new` wrote them until the store is dropped, and every holder
        // of a cell past the executor's own call holds a count on the store (`retain`), so the
        // reference does not outlive them.
        unsafe { &*self.cells }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl Drop for TaskStore {
    fn drop(&mut self) {
        // The last count is gone, so nothing else reaches the store: its cells are read without a
        // section.
        if let Some(unfit) = self.unfit {
            unfit(self.cells());
        }
        // SAFETY: `new` wrote every cell, and they are dropped once, here, before their block goes.
        unsafe { ptr::drop_in_place(self.cells.cast_mut()) };
        if !self.block.is_null() {
            // SAFETY: the block was allocated with this layout by `new`.
            unsafe { alloc::alloc::dealloc(self.block, self.layout) }
        }
    }
}

/// Give back the bytes spawns gave each of a store's bare cells (`fit_cell`).
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn give_back_fitted(cells: &[TaskCell]) {
    for cell in cells {
        // SAFETY: the store is going, so nothing else reaches its cells.
        let meta = unsafe { &*cell.meta.get() };
        if !meta.buf.is_null() {
            // SAFETY: a bare cell's bytes were allocated by `fit_cell` with this size and
            // alignment, and no task is in them: the executor that dropped its tasks is gone, and a
            // done task's output went with its handle.
            unsafe {
                alloc::alloc::dealloc(
                    meta.buf,
                    Layout::from_size_align_unchecked(meta.cap, meta.buf_align),
                )
            }
        }
    }
}

/// The cells of a table that takes memory after it is made, beside the cells it reserved: what
/// only such a table does, behind `TakesMemory`. Only `ExecutorState::try_growing` makes one
/// (`Growing`) and only `ExecutorState::opening_in` the other (`Adding`), so a runtime whose
/// table is reserved links neither, and one whose table grows links none of what an open does.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
trait TakesMemory: Send + Sync {
    /// The cell at `index` among these cells, read inside the section `cs` the caller holds.
    fn cell_at(&self, index: usize, cs: CriticalSection<'_>) -> Option<&'static TaskCell>;

    /// How many of these cells there are.
    fn count(&self) -> usize;

    /// Take a free cell among these for a task of `need` bytes at `align`, given the bytes it
    /// needs, or say why none was: none free (`Ok`), bytes no allocation can have, or a heap
    /// with no room for them.
    fn take(&self, set: u32, need: usize, align: usize) -> Result<Taken, SpawnRefusal>;

    /// The open is over: a cell with no bytes is given none from now on. Nothing for a table that
    /// has no open.
    fn seal(&self) {}
}

/// How a spawn went among the cells of a `TakesMemory`.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
enum Taken {
    /// A cell taken for the spawn (`Spawning`), and the bytes its task is written into.
    Cell(&'static TaskCell, *mut u8),
    /// None free: whether there is any of these cells, and whether one has bytes the task fits.
    Full { any: bool, room: bool },
}

/// Give `cell`, which a spawn took (`Spawning`), the bytes a task of `need` bytes at `align`
/// needs (`fit_cell`): the cell taken, or, refused, the cell given back and the cause.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn fitted(cell: &'static TaskCell, need: usize, align: usize) -> Result<Taken, SpawnRefusal> {
    match fit_cell(cell, need, align) {
        Ok(buf) => Ok(Taken::Cell(cell, buf)),
        Err(why) => {
            ExecutorState::release(cell);
            Err(why)
        }
    }
}

/// The chunks of bare cells a grown table adds when every cell is taken: the first of
/// `FIRST_CHUNK` cells, each after as large as the table before it, none ever moved, so the cell
/// a waker points at stands. Any free cell takes a task: it keeps its bytes when they are enough
/// and is given new ones when they are not (`fit_cell`), so a grown table refuses a task only for
/// a heap with no room for it.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct Growing {
    chunks: Mutex<RefCell<Vec<Shared<TaskStore>>>>,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl Growing {
    /// Add a chunk of as many bare cells as the table holds, `held`, `FIRST_CHUNK` at least, and
    /// take its first cell for a spawn on local set `set`. Refused as `HeapRefused` when the
    /// heap has no room for the chunk or for its row in the table of chunks, and as `NoTaskCell`
    /// for a chunk whose cells would lie past the address space: a grown table's cell fits any
    /// task, so the want of a cell is the cause.
    fn add_chunk(&self, held: usize, set: u32) -> Result<&'static TaskCell, SpawnRefusal> {
        let chunk =
            TaskStore::try_new::<false>(held.max(FIRST_CHUNK), None, Some(give_back_fitted))
                .ok_or(SpawnRefusal::HeapRefused)?;
        let first = chunk.cells().first().ok_or(SpawnRefusal::NoTaskCell)?;
        // The row is reserved, the first cell taken and the chunk placed in one section, so no
        // other context takes the room or the cell between them; a chunk that finds no room is
        // handed back and let go of after the section.
        let unplaced = crate::cs::with(|cs| {
            let mut chunks = self.chunks.borrow(cs).borrow_mut();
            if chunks.try_reserve(1).is_err() {
                return Some(chunk);
            }
            first.meta_in(cs, |meta| {
                meta.state = State::Spawning;
                meta.set = set;
            });
            chunks.push(chunk);
            None
        });
        match unplaced {
            Some(_) => Err(SpawnRefusal::HeapRefused),
            None => Ok(first),
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl TakesMemory for Growing {
    fn cell_at(&self, index: usize, cs: CriticalSection<'_>) -> Option<&'static TaskCell> {
        let mut left = index;
        for chunk in self.chunks.borrow(cs).borrow().iter() {
            let cells = chunk.cells();
            if let Some(cell) = cells.get(left) {
                return Some(cell);
            }
            left = left.checked_sub(cells.len())?;
        }
        None
    }

    fn count(&self) -> usize {
        crate::cs::with(|cs| {
            self.chunks
                .borrow(cs)
                .borrow()
                .iter()
                .map(|chunk| chunk.cells().len())
                .sum()
        })
    }

    fn take(&self, set: u32, need: usize, align: usize) -> Result<Taken, SpawnRefusal> {
        // The search is one section: it takes the first free cell it finds, which no other context
        // may take between its look and its claim, and counts the cells it passes, which are all of
        // them when none is free: the size of the chunk added then.
        let mut held: usize = 0;
        let found = crate::cs::with(|cs| {
            for chunk in self.chunks.borrow(cs).borrow().iter() {
                let cells = chunk.cells();
                for cell in cells {
                    if ExecutorState::take_free(cell, set, cs).is_some() {
                        return Some(cell);
                    }
                }
                held = held.saturating_add(cells.len());
            }
            None
        });
        let cell = match found {
            Some(cell) => cell,
            None => self.add_chunk(held, set)?,
        };
        fitted(cell, need, align)
    }
}

/// The bare cells an opening table holds beside the cells it reserved, as many as its open may
/// add: while the open lasts a free cell with no bytes takes a task and is given the bytes it
/// needs, kept for the next task they fit; a cell takes a task its bytes fit at any time. The table
/// adds no cell past these.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
struct Adding {
    /// The cells: none for an open that adds none.
    chunk: Option<Shared<TaskStore>>,
    /// The open is over (`ExecutorState::seal`).
    sealed: AtomicBool,
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl Adding {
    /// The cells, none for an open that adds none.
    fn cells(&self) -> &'static [TaskCell] {
        match &self.chunk {
            Some(chunk) => chunk.cells(),
            None => &[],
        }
    }
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
impl TakesMemory for Adding {
    fn cell_at(&self, index: usize, _cs: CriticalSection<'_>) -> Option<&'static TaskCell> {
        self.cells().get(index)
    }

    fn count(&self) -> usize {
        self.cells().len()
    }

    fn take(&self, set: u32, need: usize, align: usize) -> Result<Taken, SpawnRefusal> {
        let cells = self.cells();
        let fills = !self.sealed.load(Ordering::Acquire);
        let mut room = false;
        // The search is one section: it takes the first free cell it may, which no other context
        // may take between its look and its claim.
        let found = crate::cs::with(|cs| {
            cells.iter().find_map(|cell| {
                cell.meta_in(cs, |meta| {
                    let fits = meta.cap >= need && meta.buf_align >= align;
                    room |= fits;
                    if meta.state == State::Free && (fits || (fills && meta.buf.is_null())) {
                        meta.state = State::Spawning;
                        meta.set = set;
                        cell.ended.store(false, Ordering::Relaxed);
                        Some((cell, meta.buf))
                    } else {
                        None
                    }
                })
            })
        });
        let Some((cell, buf)) = found else {
            return Ok(Taken::Full {
                any: !cells.is_empty(),
                room,
            });
        };
        // A cell taken with bytes is one they fit; one with none is given them.
        if !buf.is_null() {
            return Ok(Taken::Cell(cell, buf));
        }
        fitted(cell, need, align)
    }

    fn seal(&self) {
        self.sealed.store(true, Ordering::Release);
    }
}

/// Why a spawn was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SpawnRefusal {
    /// Every cell is taken.
    NoTaskCell,
    /// The future and its output do not fit a cell, or ask for more alignment than
    /// a cell has.
    TooLarge,
    /// The heap refused the bytes a cell that takes them at the spawn (a grown table's, or one
    /// an open adds) was to be given: a full heap, not a task past what a cell can hold.
    HeapRefused,
}

/// How a pass left a cell it took (`Polling`).
#[derive(Clone, Copy)]
enum Left {
    /// The task answered `Pending`: it waits for its next wake.
    Pending,
    /// The task answered and wrote its output.
    Answered,
    /// The task was swept: its future is dropped and it has no output.
    Swept,
}

/// What a pass does with a cell, decided in the section that looks at it.
#[derive(Clone, Copy)]
enum Act {
    Nothing,
    Sweep(Ops, *mut u8),
    Poll(Ops, *mut u8, usize),
}

/// What settling a cell leaves for after the section: a waker's code and an output's drop are
/// their owners' code, which no section runs.
#[derive(Default)]
struct Settled {
    /// The waker of the handle that waits for the task.
    wake: Option<Waker>,
    /// The output of a task no handle waits for, which needs dropping: the cell, the drop and
    /// where the output lies.
    unread: Option<(&'static TaskCell, DropFn, *mut u8)>,
}

impl Settled {
    /// Wake the handle, or drop the output no handle will read and free its cell. Answers whether
    /// a handle's waker was woken.
    fn carry_out(self) -> bool {
        let woke = self.wake.is_some();
        if let Some(waker) = self.wake {
            waker.wake();
        }
        if let Some((cell, drop_output, at)) = self.unread {
            // SAFETY: the task answered and left its output at `at`, no handle will read it, and
            // the cell stays the pass's (`Polling`) until it is freed here: it is dropped once.
            unsafe { drop_output(at) };
            cell.with_meta(free);
        }
        woke
    }
}

/// A free cell taken for a task of type `F` (`Spawning`), its future not yet written: the place
/// the future is made in, so a task of some size is built where it will be polled and not in a
/// frame of its spawn and then moved. It is started once, by a call that consumes it; let go of
/// unstarted, it gives its cell back, and whatever was written in its place is not dropped.
pub(crate) struct ClaimedPlace<F: Future + 'static> {
    cell: &'static TaskCell,
    buf: *mut u8,
    out_off: usize,
    task: PhantomData<fn() -> F>,
}

impl<F: Future + 'static> ClaimedPlace<F> {
    /// Where the task's future is written: long enough and aligned for an `F`, with room for its
    /// output behind it, and reached by nothing else until the task starts.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut F {
        self.buf.cast::<F>()
    }

    /// Write `fut` in this place and start the task.
    #[inline(always)]
    pub(crate) fn start_with(mut self, fut: F) -> &'static TaskCell {
        // SAFETY: the place is long enough and aligned for an `F` (the claim checked a fixed
        // table's cells, or gave the cell the bytes) and only this claim reaches it, so the write
        // leaves a whole `F` there that nothing else holds.
        unsafe {
            ptr::write(self.as_mut_ptr(), fut);
            self.start_in()
        }
    }

    /// Start the task whose future was written in this place: the cell is the task's from here,
    /// and the task drops the future.
    ///
    /// # Safety
    /// A whole `F` lies at `Self::as_mut_ptr`, written since the claim, and nothing else holds
    /// it.
    #[inline(always)]
    pub(crate) unsafe fn start_in(self) -> &'static TaskCell {
        // Kept from its drop: an unstarted claim gives its cell back, and this cell now holds a
        // live task.
        let this = ManuallyDrop::new(self);
        let drop_output: Option<DropFn> = if core::mem::needs_drop::<F::Output>() {
            Some(drop_erased::<F::Output>)
        } else {
            None
        };
        ExecutorState::go_live(
            this.cell,
            Ops {
                poll: poll_erased::<F>,
                drop_future: drop_erased::<F>,
                drop_output,
            },
            this.out_off,
        );
        this.cell
    }
}

impl<F: Future + 'static> Drop for ClaimedPlace<F> {
    fn drop(&mut self) {
        // Unstarted: no task lies in the cell, so nothing in it is dropped.
        ExecutorState::release(self.cell);
    }
}

/// A refused spawn, which hands the future back: the caller decides what the
/// refusal means (a session that cannot be hosted gives its slot back).
pub struct SpawnRefused<F> {
    /// The future that was offered.
    pub future: F,
    /// Why it was refused.
    pub why: SpawnRefusal,
}

impl<F> core::fmt::Debug for SpawnRefused<F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SpawnRefused")
            .field("why", &self.why)
            .finish()
    }
}

/// The refusals an executor has made, by reason.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Refusals {
    /// Spawns refused for want of a free cell.
    pub no_task_cell: u32,
    /// Spawns refused because the future and its output do not fit a cell.
    pub too_large: u32,
    /// Spawns refused because the heap refused the bytes of their cell.
    pub heap_refused: u32,
}

/// Where an executor's cells are.
enum Cells {
    /// A `static` table the image declares.
    #[cfg(feature = "session-slot")]
    Table(&'static [TaskCell]),
    /// A table the runtime owns: the cells it reserved (none for a grown one).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    Store(Shared<TaskStore>),
}

/// The task pool of a runtime: a view of its table that spawns into it and polls it.
pub struct ExecutorState {
    cells: Cells,
    /// How passes, spawns and sweeps walk `cells`: any count of them, or one at most.
    walks: &'static Walks,
    /// The bytes every cell of `cells` has; `None` for cells that have none (a grown table's,
    /// or a reserved one's whose bytes would lie past the address space), which take no task.
    cell_bytes: Option<usize>,
    /// The cells of a table that takes memory after it is made, beside `cells`: `None` for a
    /// table that does not (a `static` one, or one reserved), which then links none of them.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    taking: Option<Box<dyn TakesMemory>>,
    /// The number the next local set's tasks are marked with.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    next_set: Mutex<Cell<u32>>,
    refused: Mutex<Cell<Refusals>>,
    /// One past the last of the cells the table was made with that a claim ever took. A claim
    /// takes the first free cell, so the cells past it were never taken and nothing wakes them:
    /// a pass looks at none of them. Only ever raised, so a cell freed below it is looked at
    /// still, and a waker kept of a task gone finds its cell within it. Written and read only in
    /// the sections a claim and a pass take already: the section's token, no lock of its own.
    claimed: Mutex<Cell<usize>>,
    /// The most cells the table has held at once: zero-sized unless the build keeps the mark
    /// (`pool-monitor`), so the state is the size it was.
    #[cfg(feature = "session-slot")]
    high: Mutex<Cell<wz_session_core::pool_gauge::HighWater>>,
    /// The table is reached only under the lock of the engine that owns it ([`Self::confine`]),
    /// so a pass over it takes no section of the process.
    #[cfg(feature = "host-lock")]
    confined: AtomicBool,
}

/// The bytes of a task cell that holds a future of type `F` and its output: what a spawn of it
/// checks a cell against, for a future whose type can be named.
pub const fn cell_bytes_for<F: Future>() -> usize {
    round_up(size_of::<F>(), align_of::<F::Output>()).saturating_add(size_of::<F::Output>())
}

/// `value` rounded up to a multiple of `align`, or `usize::MAX` where there is none: a size no
/// cell holds, so a task of it is refused as too large.
const fn round_up(value: usize, align: usize) -> usize {
    match value.checked_next_multiple_of(align) {
        Some(rounded) => rounded,
        None => usize::MAX,
    }
}

/// The bytes of a task cell that holds the future `make` returns and that future's output: what a
/// spawn of it checks a cell against, as a constant. `make` is only the way to NAME the future,
/// which an `async` block or an `impl Future` return has no other way to be named: pass the
/// function that returns it, with its type arguments, and it is not called.
pub const fn cell_bytes_of<A, B, R: Future>(_make: fn(A, B) -> R) -> usize {
    round_up(size_of::<R>(), align_of::<R::Output>()).saturating_add(size_of::<R::Output>())
}

/// Poll the future at `buf`; when it is ready, drop it in place and write its
/// output at `out_off`.
///
/// # Safety
/// `buf` holds a live `F` at offset 0, pinned there since it was written, with room
/// for an `F::Output` at `out_off`; it is not polled again after it answers `Ready`.
unsafe fn poll_erased<F: Future>(buf: *mut u8, out_off: usize, cx: &mut Context<'_>) -> Poll<()> {
    // SAFETY: the caller's contract; the future has not moved since it was written.
    let fut = unsafe { Pin::new_unchecked(&mut *buf.cast::<F>()) };
    match fut.poll(cx) {
        Poll::Pending => Poll::Pending,
        Poll::Ready(output) => {
            // SAFETY: the future answered and is not polled again, so it is dropped
            // here, once; `out_off` is aligned for the output and in bounds (the
            // spawn checked both), and the future's bytes are no longer in use.
            unsafe {
                ptr::drop_in_place(buf.cast::<F>());
                ptr::write(buf.add(out_off).cast::<F::Output>(), output);
            }
            Poll::Ready(())
        }
    }
}

/// Drop the `T` at `ptr`.
///
/// # Safety
/// `ptr` holds a live, aligned `T` that nothing uses afterwards.
unsafe fn drop_erased<T>(ptr: *mut u8) {
    // SAFETY: the caller's contract.
    unsafe { ptr::drop_in_place(ptr.cast::<T>()) }
}

/// Give a bare `cell` (a cell of a `TakesMemory`), which the caller has taken (`Spawning`), bytes
/// for a task of `need` bytes at `align`: the ones it has when they are enough, which is what lets
/// a grown table spawn again without allocating, or new ones in their place. Refused, the cell's
/// bytes as they were, as `TooLarge` for a size and alignment no allocation can have, and as
/// `HeapRefused` when the heap has none to give.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
fn fit_cell(cell: &TaskCell, need: usize, align: usize) -> Result<*mut u8, SpawnRefusal> {
    let align = align.max(CELL_ALIGN);
    let (held, cap, held_align) = cell.with_meta(|meta| (meta.buf, meta.cap, meta.buf_align));
    if !held.is_null() && cap >= need && held_align >= align {
        return Ok(held);
    }
    let size = need.max(1);
    let layout = Layout::from_size_align(size, align).map_err(|_| SpawnRefusal::TooLarge)?;
    // SAFETY: the layout's size is not zero.
    let fresh = unsafe { alloc::alloc::alloc(layout) };
    if fresh.is_null() {
        return Err(SpawnRefusal::HeapRefused);
    }
    if !held.is_null() {
        // SAFETY: the bytes were allocated with the cell's recorded size and alignment, and the
        // cell is taken by this spawn alone with no task in it.
        unsafe { alloc::alloc::dealloc(held, Layout::from_size_align_unchecked(cap, held_align)) }
    }
    cell.with_meta(|meta| {
        meta.buf = fresh;
        meta.cap = size;
        meta.buf_align = align;
    });
    Ok(fresh)
}

/// How an executor's passes, spawns and sweeps walk its cells: over any count of them
/// (`MANY_CELLS`), over one at most (`ONE_CELL`), or over none (`NO_CELLS`). Each is named only
/// by the making of a table it walks, so a build that makes no table of many links none of the
/// walks over many, and one whose runtimes hold no cell links no walk over a cell.
struct Walks {
    /// Take a free cell for a task ([`ExecutorState::claim_bytes`]).
    claim: fn(&ExecutorState, u32, usize, usize) -> CellClaim,
    /// Poll what was woken and sweep what was aborted ([`ExecutorState::run_until_idle`]).
    run: fn(&ExecutorState),
    /// Drop the tasks that have not ended (`ExecutorState::drop_live`).
    drop_live: fn(&ExecutorState, Option<u32>),
}

/// The walks of a table of any count of cells.
static MANY_CELLS: Walks = Walks {
    claim: ExecutorState::claim_among,
    run: ExecutorState::run_among,
    drop_live: ExecutorState::drop_among,
};

/// The walks of a table of one cell at most, which takes no memory after it is made.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
static ONE_CELL: Walks = Walks {
    claim: ExecutorState::claim_one,
    run: ExecutorState::run_one,
    drop_live: ExecutorState::drop_one,
};

/// The walks of a table of no cell: a spawn is refused, counted, and a pass and a sweep have no
/// cell to look at, so nothing that polls, settles or drops a task is linked through them.
#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
static NO_CELLS: Walks = Walks {
    claim: ExecutorState::claim_none,
    run: ExecutorState::run_none,
    drop_live: ExecutorState::drop_none,
};

impl ExecutorState {
    fn over(cells: Cells, cell_bytes: Option<usize>, walks: &'static Walks) -> Self {
        Self {
            cells,
            walks,
            cell_bytes,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            taking: None,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            next_set: Mutex::new(Cell::new(1)),
            refused: Mutex::new(Cell::new(Refusals::default())),
            claimed: Mutex::new(Cell::new(0)),
            #[cfg(feature = "session-slot")]
            high: Mutex::new(Cell::new(wz_session_core::pool_gauge::HighWater::new())),
            #[cfg(feature = "host-lock")]
            confined: AtomicBool::new(false),
        }
    }

    /// From now on the table is reached only under one lock of the engine that owns it, as the
    /// caller of `CoopRuntime::confine_tasks` states under that function's contract: a
    /// pass over its cells, and a look for the cell at a place, take no section of the process,
    /// which on a host is a lock every session of the program shares. A waker, which only raises
    /// a cell's flag, may still be woken from anywhere.
    #[cfg(feature = "host-lock")]
    pub(crate) fn confine(&self) {
        self.confined.store(true, Ordering::Relaxed);
    }

    /// Run `f` inside a section of the process, or with none on a host where the table is
    /// confined to its owner's lock ([`Self::confine`]), which keeps its cells to one thread.
    #[inline(always)]
    fn section<R>(&self, f: impl FnOnce(CriticalSection<'_>) -> R) -> R {
        #[cfg(feature = "host-lock")]
        {
            crate::cs::with_unless(self.confined.load(Ordering::Relaxed), f)
        }
        #[cfg(not(feature = "host-lock"))]
        {
            crate::cs::with(f)
        }
    }

    /// A table that grows when every cell is taken; `None`, having kept nothing of the heap, when
    /// the heap has no room for its state.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn try_growing() -> Option<Self> {
        let store = TaskStore::try_new::<false>(0, None, None)?;
        let taking = crate::kept::try_box(Growing {
            chunks: Mutex::new(RefCell::new(Vec::new())),
        })
        .ok()?;
        let mut state = Self::over(Cells::Store(store), None, &MANY_CELLS);
        state.taking = Some(taking);
        Some(state)
    }

    /// `tasks` cells of `task_bytes` each, reserved now in one block, and `added` bare cells beside
    /// them: while the open lasts, a task no free cell fits takes one of those and the bytes it
    /// needs, kept for the next task it fits. Once [`Self::seal`] is called the table is fixed, and
    /// a spawn that finds no free cell it fits is refused, counted; so is one that finds every
    /// added cell taken. The table never holds more cells than it was made with.
    /// `None`, having kept nothing of the heap, when the heap has no room for the cells or their
    /// table.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn try_opening(tasks: usize, task_bytes: usize, added: usize) -> Option<Self> {
        Self::opening_in(
            TaskStore::try_new::<false>(tasks, Some(task_bytes), None)?,
            added,
        )
    }

    /// [`Self::try_opening`] for the tests, on a heap that has room.
    #[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn opening(tasks: usize, task_bytes: usize, added: usize) -> Self {
        Self::try_opening(tasks, task_bytes, added).expect("the heap has room")
    }

    /// [`Self::try_opening`] over the cells `store` reserved, or `None`, with `store` let go of and
    /// nothing of the heap kept, when the heap refuses the added cells or the state that holds
    /// them.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn opening_in(store: Shared<TaskStore>, added: usize) -> Option<Self> {
        let cell_bytes = store.cell_bytes;
        let chunk = match added {
            0 => None,
            _ => Some(TaskStore::try_new::<false>(
                added,
                None,
                Some(give_back_fitted),
            )?),
        };
        let taking = crate::kept::try_box(Adding {
            chunk,
            sealed: AtomicBool::new(false),
        })
        .ok()?;
        let mut state = Self::over(Cells::Store(store), cell_bytes, &MANY_CELLS);
        state.taking = Some(taking);
        Some(state)
    }

    /// The open is over: the table takes no more memory, and a spawn that finds no free cell it
    /// fits is refused, counted. Nothing for a table that takes no memory after it is made.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn seal(&self) {
        if let Some(taking) = self.taking.as_deref() {
            taking.seal();
        }
    }

    /// `tasks` cells of `task_bytes` each, reserved now in one block: a spawn past them is
    /// refused, counted, and none allocates. `None`, having kept nothing of the heap, when the
    /// heap has no room for the block.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn try_reserved(tasks: usize, task_bytes: usize) -> Option<Self> {
        TaskStore::try_new::<false>(tasks, Some(task_bytes), None).map(Self::reserved_in)
    }

    /// [`Self::try_reserved`] for the tests, on a heap that has room.
    #[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn reserved(tasks: usize, task_bytes: usize) -> Self {
        Self::try_reserved(tasks, task_bytes).expect("the heap has room")
    }

    /// [`Self::try_reserved`] over the cells `store` reserved.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn reserved_in(store: Shared<TaskStore>) -> Self {
        let cell_bytes = store.cell_bytes;
        Self::over(Cells::Store(store), cell_bytes, &MANY_CELLS)
    }

    /// [`Self::try_reserved`] for one task at most: one cell of `task_bytes`, none for `tasks` of 0,
    /// and a count past one held to one. A spawn while the cell holds a task, or a result its
    /// handle has not read, is refused, counted; none allocates. `None`, having kept nothing of
    /// the heap, when the heap has no room for the cell.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn try_reserved_one(tasks: usize, task_bytes: usize) -> Option<Self> {
        TaskStore::try_new::<true>(tasks, Some(task_bytes), None).map(Self::reserved_one_in)
    }

    /// [`Self::try_reserved_one`] for the tests, on a heap that has room.
    #[cfg(all(test, feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn reserved_one(tasks: usize, task_bytes: usize) -> Self {
        Self::try_reserved_one(tasks, task_bytes).expect("the heap has room")
    }

    /// [`Self::try_reserved_one`] over the cell `store` reserved, one at most.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn reserved_one_in(store: Shared<TaskStore>) -> Self {
        let cell_bytes = store.cell_bytes;
        Self::over(Cells::Store(store), cell_bytes, &ONE_CELL)
    }

    /// [`Self::taskless_in`] over a table of no cell the heap holds, laid as one cell of
    /// `task_bytes` that holds none, as a placed one is. `None`, having kept nothing of the heap,
    /// when the heap has no room for the table.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn try_taskless(task_bytes: usize) -> Option<Self> {
        TaskStore::try_new::<true>(0, Some(task_bytes), None).map(Self::taskless_in)
    }

    /// A table of no cell over `store`, which holds none, for a runtime that hosts no task: its
    /// owner steps its links itself (`RuntimeForm::Taskless`). A spawn is refused, counted, as a
    /// table of one cell that holds none refuses it, and a pass or a sweep walks nothing.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn taskless_in(store: Shared<TaskStore>) -> Self {
        let cell_bytes = store.cell_bytes;
        Self::over(Cells::Store(store), cell_bytes, &NO_CELLS)
    }

    /// A number for a new local set, which its tasks are marked with: never 0, which marks a task
    /// that is no set's.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn new_local_set(&self) -> u32 {
        crate::cs::with(|cs| {
            let next = self.next_set.borrow(cs);
            let set = next.get();
            next.set(set.wrapping_add(1).max(1));
            set
        })
    }

    /// Every cell of the table, in its order: the cells it reserved, then those it took memory for.
    fn each_cell(&self) -> impl Iterator<Item = &'static TaskCell> + '_ {
        (0..usize::MAX).map_while(move |index| self.cell_at(index))
    }

    /// The cell at `index` in the table's order ([`Self::each_cell`]), `None` past the last. A walk
    /// by place and not a chain of the two kinds of cell: one cursor, which a pass that stops at
    /// each cell keeps in a register instead of the state of two iterators and of their join.
    fn cell_at(&self, index: usize) -> Option<&'static TaskCell> {
        let fixed = self.fixed_cells();
        match fixed.get(index) {
            Some(cell) => Some(cell),
            // At or past the reserved cells' count, so the difference does not wrap.
            None => self.taken_at(index.wrapping_sub(fixed.len())),
        }
    }

    /// The cells the table was made with.
    fn fixed_cells(&self) -> &'static [TaskCell] {
        match self.cells {
            #[cfg(feature = "session-slot")]
            Cells::Table(cells) => cells,
            #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
            Cells::Store(ref store) => store.cells(),
        }
    }

    /// The cell at `index` among those the table took memory for.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn taken_at(&self, index: usize) -> Option<&'static TaskCell> {
        let taking = self.taking.as_deref()?;
        self.section(|cs| taking.cell_at(index, cs))
    }

    /// A `static` table takes no memory.
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    fn taken_at(&self, _index: usize) -> Option<&'static TaskCell> {
        None
    }

    /// How many cells the table took memory for.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn taken_count(&self) -> usize {
        self.taking.as_deref().map_or(0, |taking| taking.count())
    }

    /// A `static` table takes no memory.
    #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
    fn taken_count(&self) -> usize {
        0
    }

    /// Refusals made so far.
    pub fn refusals(&self) -> Refusals {
        crate::cs::with(|cs| self.refused.borrow(cs).get())
    }

    fn refuse(&self, why: SpawnRefusal) {
        crate::cs::with(|cs| {
            let counts = self.refused.borrow(cs);
            let mut now = counts.get();
            match why {
                SpawnRefusal::NoTaskCell => now.no_task_cell = now.no_task_cell.saturating_add(1),
                SpawnRefusal::TooLarge => now.too_large = now.too_large.saturating_add(1),
                SpawnRefusal::HeapRefused => now.heap_refused = now.heap_refused.saturating_add(1),
            }
            counts.set(now);
        });
    }

    /// The cell count of the table: for a grown one, the cells it has grown to so far.
    pub fn capacity(&self) -> usize {
        self.fixed_cells().len().saturating_add(self.taken_count())
    }

    /// Write `fut` into a free cell and mark it ready, or refuse it, counted, and
    /// hand it back. `set`: the local set the task is spawned on, 0 for none.
    ///
    /// The future is a value passed through here and handed back in the refusal, so a future of
    /// some size is copied through this frame and the caller's result: a large one is made in
    /// the place [`Self::claim`] takes for it instead.
    pub(crate) fn spawn<F: Future + 'static>(
        &self,
        fut: F,
        set: u32,
    ) -> Result<&'static TaskCell, SpawnRefused<F>> {
        match self.claim::<F>(set) {
            Ok(place) => Ok(place.start_with(fut)),
            Err(why) => Err(SpawnRefused { future: fut, why }),
        }
    }

    /// Take a free cell for a future of type `F`, or refuse, counted: the place the future is
    /// made in, `Spawning` and held by this caller alone until it starts the task there or lets
    /// go of the place, which gives the cell back. A task made in its place is not moved through
    /// a frame: a spawn that takes a future by value and hands it back on a refusal puts it on
    /// the stack four times over (a session's task is 4.7 KB, which was a 19 KB frame). Only the
    /// sizes are `F`'s; the search is [`Self::claim_bytes`], one body for every task type.
    #[inline(always)]
    pub(crate) fn claim<F: Future + 'static>(
        &self,
        set: u32,
    ) -> Result<ClaimedPlace<F>, SpawnRefusal> {
        let out_off = round_up(size_of::<F>(), align_of::<F::Output>());
        let need = out_off.saturating_add(size_of::<F::Output>());
        let align = if align_of::<F>() > align_of::<F::Output>() {
            align_of::<F>()
        } else {
            align_of::<F::Output>()
        };
        let (cell, buf) = self.claim_bytes(set, need, align)?;
        Ok(ClaimedPlace {
            cell,
            buf,
            out_off,
            task: PhantomData,
        })
    }

    /// Take a free cell for a task of `need` bytes at `align`, or refuse, counted.
    fn claim_bytes(&self, set: u32, need: usize, align: usize) -> CellClaim {
        (self.walks.claim)(self, set, need, align)
    }

    /// Take `cell` for a spawn on local set `set` when it is free, inside the section `cs`:
    /// the cell and its bytes.
    fn take_free(
        cell: &'static TaskCell,
        set: u32,
        cs: CriticalSection<'_>,
    ) -> Option<(&'static TaskCell, *mut u8)> {
        cell.meta_in(cs, |meta| {
            if meta.state == State::Free {
                meta.state = State::Spawning;
                meta.set = set;
                cell.ended.store(false, Ordering::Relaxed);
                Some((cell, meta.buf))
            } else {
                None
            }
        })
    }

    /// [`Self::claim_bytes`] over a table of one cell at most, which takes no memory after it is
    /// made: the cell when it is free and the task fits it; refused, counted, otherwise.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn claim_one(&self, set: u32, need: usize, align: usize) -> CellClaim {
        let fits = self.cell_bytes.is_some_and(|cap| need <= cap) && align <= CELL_ALIGN;
        let found = match self.fixed_cells().first() {
            Some(cell) if fits => crate::cs::with(|cs| Self::take_free(cell, set, cs)),
            _ => None,
        };
        if let Some(taken) = found {
            return Ok(taken);
        }
        self.refuse_unplaced(fits)
    }

    /// [`Self::claim_bytes`] over a table of no cell: refused, counted, with the answer a table of
    /// one cell gives where it holds none, so the two forms of a table with no cell tell a spawn
    /// apart alike.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn claim_none(&self, _set: u32, need: usize, align: usize) -> CellClaim {
        let fits = self.cell_bytes.is_some_and(|cap| need <= cap) && align <= CELL_ALIGN;
        self.refuse_unplaced(fits)
    }

    /// The refusal, counted, of a task a table of one cell at most found no free cell for: the
    /// want of a cell when the task `fits` the table's cells, too large otherwise.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn refuse_unplaced(&self, fits: bool) -> CellClaim {
        let why = if fits {
            SpawnRefusal::NoTaskCell
        } else {
            SpawnRefusal::TooLarge
        };
        self.refuse(why);
        Err(why)
    }

    /// [`Self::claim_bytes`] over the cells of a table of any count of them, and the cells it
    /// took memory for.
    fn claim_among(&self, set: u32, need: usize, align: usize) -> CellClaim {
        let fixed = self.fixed_cells();
        // Every cell the table was made with has its bytes, so a task fits all of them or none.
        let fits = self.cell_bytes.is_some_and(|cap| need <= cap) && align <= CELL_ALIGN;
        // The search is one section: it takes the first free cell it finds, which no other context
        // may take between its look and its claim.
        let found = if fits {
            crate::cs::with(|cs| {
                let (at, taken) = fixed
                    .iter()
                    .enumerate()
                    .find_map(|(at, cell)| Some((at, Self::take_free(cell, set, cs)?)))?;
                let claimed = self.claimed.borrow(cs);
                claimed.set(claimed.get().max(at.saturating_add(1)));
                Some(taken)
            })
        } else {
            None
        };
        if let Some(taken) = found {
            #[cfg(all(feature = "pool-monitor", feature = "session-slot"))]
            self.note_high_water();
            return Ok(taken);
        }
        // A table that takes memory after it is made looks among the cells it took memory for. A
        // task a taken cell fits waits for one to come free; one no cell fits never will, which is
        // the cause named.
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        let taken_why = match self
            .taking
            .as_deref()
            .map(|taking| taking.take(set, need, align))
        {
            Some(Ok(Taken::Cell(cell, buf))) => return Ok((cell, buf)),
            Some(Ok(Taken::Full { any, room })) => {
                let room = room || (fits && !fixed.is_empty());
                let any = any || !fixed.is_empty();
                Some(if room || !any {
                    SpawnRefusal::NoTaskCell
                } else {
                    SpawnRefusal::TooLarge
                })
            }
            Some(Err(why)) => Some(why),
            None => None,
        };
        #[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
        let taken_why: Option<SpawnRefusal> = None;
        // One count of every refusal, whichever cause it names: each count written where its cause
        // is found was a copy of the section that counts it.
        let why = match taken_why {
            Some(why) => why,
            None if fits => SpawnRefusal::NoTaskCell,
            None => SpawnRefusal::TooLarge,
        };
        self.refuse(why);
        Err(why)
    }

    /// The cell is taken: the mark is what the table holds now, if that is the most so far.
    #[cfg(all(feature = "pool-monitor", feature = "session-slot"))]
    fn note_high_water(&self) {
        let held = self.live_task_count();
        crate::cs::with(|cs| {
            let high = self.high.borrow(cs);
            let mut mark = high.get();
            mark.note(held);
            high.set(mark);
        });
    }

    /// Make the task whose future `cell` now holds live, driven by `ops`, its output to lie at
    /// `out_off`: one body for every task type.
    #[inline(never)]
    fn go_live(cell: &'static TaskCell, ops: Ops, out_off: usize) {
        cell.cancel.store(false, Ordering::Release);
        cell.wake.store(true, Ordering::Release);
        cell.with_meta(|meta| {
            // A cell is freed with no waker of a handle (`free`).
            debug_assert!(meta.join_waker.is_none());
            meta.ops = Some(ops);
            meta.out_off = out_off;
            meta.has_output = false;
            meta.aborted = false;
            meta.handle = true;
            meta.state = State::Live;
        });
    }

    /// Give the cell back: a handle that read its task's result, or let go of a task that ended.
    fn release(cell: &'static TaskCell) {
        cell.with_meta(free);
    }

    /// Look at `cell` inside the section `cs`, the pass that holds it: a live task that was
    /// aborted is to be swept and one whose wake flag is raised polled, either taken by the pass
    /// (`Polling`); anything else is left as it is. Out of line: a pass looks at a cell in its
    /// section and again after a wake it gave, and the two looks are one body.
    #[inline(never)]
    fn classify(cell: &'static TaskCell, cs: CriticalSection<'_>) -> Act {
        cell.meta_in(cs, |meta| {
            if meta.state != State::Live {
                return Act::Nothing;
            }
            let Some(ops) = meta.ops else {
                return Act::Nothing;
            };
            if cell.cancel.load(Ordering::Acquire) {
                meta.state = State::Polling;
                Act::Sweep(ops, meta.buf)
            } else if cell.wake.swap(false, Ordering::AcqRel) {
                meta.state = State::Polling;
                Act::Poll(ops, meta.buf, meta.out_off)
            } else {
                Act::Nothing
            }
        })
    }

    /// Write how the pass left `cell` into its bookkeeping, inside the section `cs`: a task that
    /// waits is live again; a task that is over is `Done` for its handle, or, with no handle,
    /// free, once an output that needs dropping is dropped ([`Settled::carry_out`]). Out of line:
    /// a pass and a sweep of a set's tasks settle cells, and the settling is one body.
    #[inline(never)]
    fn settle(cell: &'static TaskCell, left: Left, cs: CriticalSection<'_>) -> Settled {
        cell.meta_in(cs, |meta| {
            let mut settled = Settled::default();
            let completed = match left {
                Left::Pending => {
                    meta.state = State::Live;
                    return settled;
                }
                Left::Answered => true,
                Left::Swept => false,
            };
            cell.ended.store(true, Ordering::Release);
            meta.has_output = completed;
            if meta.handle {
                meta.state = State::Done;
                settled.wake = meta.join_waker.take();
                return settled;
            }
            let unread = meta.ops.and_then(|ops| ops.drop_output);
            match unread {
                // The cell stays the pass's (`Polling`) until its output is dropped.
                Some(drop_output) if completed => {
                    settled.unread = Some((cell, drop_output, meta.buf.wrapping_add(meta.out_off)));
                }
                _ => free(meta),
            }
            settled
        })
    }

    /// Poll every ready task at most once, and sweep every task whose handle
    /// aborted it. A task that answers `Pending` stays for the next pass; one that
    /// answers `Ready` leaves its output for its handle. A task spawned from inside
    /// a poll may be polled in this pass if its cell lies later in the table, or
    /// in the next.
    ///
    /// One critical section per cell: the section that looks at a cell also settles the cell
    /// polled before it, so a task the pass polls costs it no section of its own. The cell polled
    /// last is settled by the pass's closing section, so the table is settled when this returns.
    pub fn run_until_idle(&self) {
        (self.walks.run)(self)
    }

    /// [`Self::run_until_idle`] over a table of no cell: nothing to poll or sweep.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn run_none(&self) {}

    /// [`Self::run_until_idle`] over a table of one cell at most: the look at the cell and its
    /// settling, each in a section of its own, as a pass over many takes for each cell.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn run_one(&self) {
        let Some(cell) = self.fixed_cells().first() else {
            return;
        };
        if !cell.wake.load(Ordering::Acquire) && !cell.cancel.load(Ordering::Acquire) {
            return;
        }
        let act = self.section(|cs| Self::classify(cell, cs));
        if let Some(left) = Self::carry_act(cell, act) {
            self.section(|cs| Self::settle(cell, left, cs)).carry_out();
        }
    }

    /// Do outside the section what the look at `cell` decided (`Self::classify`): drop the
    /// future of a task that was aborted, or poll one that was woken. How the cell was left, for a
    /// section to settle; `None` when there was nothing to do.
    #[inline(always)]
    fn carry_act(cell: &'static TaskCell, act: Act) -> Option<Left> {
        match act {
            Act::Nothing => None,
            Act::Sweep(ops, buf) => {
                // SAFETY: the cell was `Live`, so it holds a future that has
                // not answered; it is `Polling` now, which keeps every other
                // user off it, and it is dropped once.
                unsafe { (ops.drop_future)(buf) };
                Some(Left::Swept)
            }
            Act::Poll(ops, buf, out_off) => {
                // The executor's own count keeps the cell while it polls: this waker holds
                // none and gives none back, and a clone the task keeps takes its own.
                let waker = borrowed_waker(cell);
                let mut cx = Context::from_waker(&waker);
                // SAFETY: the cell was `Live`, so it holds a pinned future that
                // has not answered, and it is `Polling` now.
                Some(match unsafe { (ops.poll)(buf, out_off, &mut cx) } {
                    Poll::Ready(()) => Left::Answered,
                    Poll::Pending => Left::Pending,
                })
            }
        }
    }

    /// [`Self::run_until_idle`] over the cells of a table of any count of them.
    fn run_among(&self) {
        // The cell the pass polled or swept last and how it left it, to be settled by the next
        // section.
        let mut owed: Option<(&'static TaskCell, Left)> = None;
        // Every cell in the table's order, then the end of the table, whose section settles the
        // cell polled last and after which the pass returns. The cells the table was made with
        // past the last one a claim took are passed over to those it took memory for. The mark is
        // read in the sections the pass takes, every cell looked at until the first of them; a
        // pass that owes a cell its settling looks at the next cell all the same, so the section
        // that settles a task reads the mark its poll may have raised by a spawn, and a task so
        // spawned is looked at in this pass, as it was when the pass looked at every cell.
        let made = self.fixed_cells().len();
        let mut claimed = made;
        let mut index = 0usize;
        loop {
            if owed.is_none() && (claimed..made).contains(&index) {
                index = made;
            }
            let next = self.cell_at(index);
            // Below the count of cells the table holds, so the next place does not wrap.
            index = index.wrapping_add(1);
            // A cell nothing woke and nothing aborted is left out of the pass's sections when no
            // cell is owed its settling: a pass over a table at rest takes no section. A flag
            // raised after this look is seen by the next pass, as one raised after the section is.
            let quiet = next.is_none_or(|cell| {
                !cell.wake.load(Ordering::Acquire) && !cell.cancel.load(Ordering::Acquire)
            });
            if quiet && owed.is_none() {
                if next.is_none() {
                    return;
                }
                continue;
            }
            let (settled, mut act) = self.section(|cs| {
                claimed = self.claimed.borrow(cs).get();
                let settled = match owed {
                    Some((cell, left)) => Self::settle(cell, left, cs),
                    None => Settled::default(),
                };
                let act = match next {
                    Some(cell) => Self::classify(cell, cs),
                    None => Act::Nothing,
                };
                (settled, act)
            });
            let woke = settled.carry_out();
            let Some(cell) = next else {
                return;
            };
            // The handle's waker woken just now may be the waker of this cell's task, which the
            // section looked at before it was woken: it is looked at again, so it is polled in
            // this pass, as it was when each cell was settled before the next was looked at.
            if woke && matches!(act, Act::Nothing) && cell.wake.load(Ordering::Acquire) {
                act = self.section(|cs| Self::classify(cell, cs));
            }
            owed = Self::carry_act(cell, act).map(|left| (cell, left));
        }
    }

    /// Diagnostic + test helper: cells that hold a task (or a result no handle has
    /// read yet).
    pub fn live_task_count(&self) -> usize {
        crate::cs::with(|cs| {
            self.each_cell()
                .filter(|cell| cell.meta_in(cs, |meta| meta.state != State::Free))
                .count()
        })
    }

    /// Diagnostic + test helper: tasks of a local set that have not ended (a result waiting for
    /// its handle is not one).
    pub(crate) fn running_local_count(&self) -> usize {
        crate::cs::with(|cs| {
            self.each_cell()
                .filter(|cell| {
                    cell.meta_in(cs, |meta| {
                        meta.set != 0
                            && matches!(meta.state, State::Spawning | State::Live | State::Polling)
                    })
                })
                .count()
        })
    }

    /// Diagnostic + test helper: true if a task that is waiting has its wake flag
    /// set.
    pub(crate) fn any_ready(&self) -> bool {
        crate::cs::with(|cs| {
            self.each_cell().any(|cell| {
                cell.meta_in(cs, |meta| meta.state == State::Live)
                    && cell.wake.load(Ordering::Acquire)
            })
        })
    }
}

/// The runtime is gone: every task it still holds is dropped where it lies, as a heap of boxed
/// futures was dropped with its runtime, and a handle that still waits reads `JoinCancelled`. A
/// result already waiting stays for its handle. The cells themselves stay until the last waker
/// and handle let go of the table.
impl Drop for ExecutorState {
    fn drop(&mut self) {
        self.drop_live(None);
    }
}

impl ExecutorState {
    /// Drop, where it lies, every task that has not ended and was spawned on local set `set` (on
    /// any set, and on none, for `None`); a handle that still waits for one reads
    /// `JoinCancelled`. A task being polled is not one of them.
    fn drop_live(&self, set: Option<u32>) {
        (self.walks.drop_live)(self, set)
    }

    /// [`Self::drop_live`] over the cells of a table of any count of them.
    fn drop_among(&self, set: Option<u32>) {
        for cell in self.each_cell() {
            Self::drop_cell(cell, set);
        }
    }

    /// [`Self::drop_live`] over a table of one cell at most.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn drop_one(&self, set: Option<u32>) {
        if let Some(cell) = self.fixed_cells().first() {
            Self::drop_cell(cell, set);
        }
    }

    /// [`Self::drop_live`] over a table of no cell: no task to drop.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    fn drop_none(&self, _set: Option<u32>) {}

    /// Drop, where it lies, the task `cell` holds when it has not ended and was spawned on local
    /// set `set` (on any set, and on none, for `None`).
    fn drop_cell(cell: &'static TaskCell, set: Option<u32>) {
        let live = cell.with_meta(|meta| {
            if meta.state != State::Live || set.is_some_and(|set| set != meta.set) {
                return None;
            }
            let ops = meta.ops?;
            meta.state = State::Polling;
            meta.aborted = true;
            cell.ended.store(true, Ordering::Release);
            Some((ops, meta.buf))
        });
        if let Some((ops, buf)) = live {
            // SAFETY: the cell was `Live`, so it holds a future that has not answered, and it is
            // `Polling` now; it is dropped once.
            unsafe { (ops.drop_future)(buf) };
            crate::cs::with(|cs| Self::settle(cell, Left::Swept, cs)).carry_out();
        }
    }

    /// The last handle of local set `set` is gone: its tasks go with it, as they did when a set
    /// kept its own list of them. A task that holds a handle of the runtime would otherwise keep
    /// itself, and the socket it reads, alive through the runtime's table.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    pub(crate) fn drop_tasks_of(&self, set: u32) {
        self.drop_live(Some(set));
    }
}

/// The task table says its state as a pool (`pool-monitor`): its cells, those that hold a task or
/// a result nobody has read, the most that held one at once where the build keeps the mark, and
/// the spawns refused for want of a free cell. A task too large for a cell is not a want of room,
/// so it is not counted here (`Refusals::too_large`).
#[cfg(feature = "session-slot")]
impl wz_session_core::pool_gauge::PoolGauge for ExecutorState {
    fn pool_stat(&self, name: &'static str) -> wz_session_core::pool_gauge::PoolStat {
        wz_session_core::pool_gauge::PoolStat {
            name,
            capacity: u32::try_from(self.capacity()).unwrap_or(u32::MAX),
            in_use: u32::try_from(self.live_task_count()).unwrap_or(u32::MAX),
            high_water: crate::cs::with(|cs| self.high.borrow(cs).get().get()),
            refused: u64::from(self.refusals().no_task_cell),
        }
    }
}

// The waker of a task is a reference to its cell: cloning it copies the reference and takes a
// count on the cell's store, waking it raises the cell's wake flag, dropping it gives the count
// back. A cell of a `static` table has no store, and its counts are nothing.
unsafe fn waker_clone(data: *const ()) -> RawWaker {
    // SAFETY: `data` is a `TaskCell` reached through a waker, which keeps it.
    retain(unsafe { &*data.cast::<TaskCell>() });
    RawWaker::new(data, &VTABLE)
}

unsafe fn waker_wake(data: *const ()) {
    // SAFETY: `data` is a `TaskCell` this waker keeps; the waker is consumed, so its count goes.
    unsafe {
        waker_wake_by_ref(data);
        waker_drop(data);
    }
}

unsafe fn waker_wake_by_ref(data: *const ()) {
    // SAFETY: `data` is a `TaskCell` reached through a waker, which keeps it.
    let cell = unsafe { &*data.cast::<TaskCell>() };
    cell.wake.store(true, Ordering::Release);
}

#[cfg(all(feature = "alloc", not(feature = "session-slot")))]
unsafe fn waker_drop(data: *const ()) {
    // SAFETY: `data` is a `TaskCell` whose store this waker holds a count on, given back here;
    // the cell is not read after.
    unsafe {
        let owner = (*data.cast::<TaskCell>()).owner;
        release_owner(owner);
    }
}

#[cfg(not(all(feature = "alloc", not(feature = "session-slot"))))]
unsafe fn waker_drop(_data: *const ()) {}

static VTABLE: RawWakerVTable =
    RawWakerVTable::new(waker_clone, waker_wake, waker_wake_by_ref, waker_drop);

/// The waker the executor polls `cell` with: one that holds no count and is never dropped, so it
/// gives none back. A task that keeps a clone takes a count of its own.
fn borrowed_waker(cell: &'static TaskCell) -> ManuallyDrop<Waker> {
    let raw = RawWaker::new(ptr::from_ref(cell).cast::<()>(), &VTABLE);
    // SAFETY: the vtable upholds the `RawWaker` contract: clone takes a count that keeps the
    // cell and drop gives it back; this waker itself is never dropped, matching the count it
    // never took.
    ManuallyDrop::new(unsafe { Waker::from_raw(raw) })
}

/// A waker that raises `flag`: what a synchronous driver waits on a handle with.
///
/// # Safety
/// `flag` outlives the waker and every clone of it: whatever is handed the waker gives it up
/// before `flag` is gone.
pub(crate) unsafe fn flag_waker(flag: &AtomicBool) -> Waker {
    static FLAG_VTABLE: RawWakerVTable = RawWakerVTable::new(
        |data| RawWaker::new(data, &FLAG_VTABLE),
        |data| {
            // SAFETY: `data` is the flag, alive by the caller's contract.
            unsafe { &*data.cast::<AtomicBool>() }.store(true, Ordering::Release)
        },
        |data| {
            // SAFETY: as above.
            unsafe { &*data.cast::<AtomicBool>() }.store(true, Ordering::Release)
        },
        |_| {},
    );
    // SAFETY: the vtable's functions only store the flag, which the caller keeps alive.
    unsafe {
        Waker::from_raw(RawWaker::new(
            ptr::from_ref(flag).cast::<()>(),
            &FLAG_VTABLE,
        ))
    }
}

/// The handle of a task in a cell: the future that answers with its output, and
/// the means to abort it. What both [`crate::CoopJoinHandle`] and
/// [`crate::CoopLocalJoinHandle`] are made of. It holds a count on the cell's table.
pub(crate) struct TaskJoin<T> {
    /// `None` for a spawn that was refused: the handle answers `Shutdown`.
    cell: Option<&'static TaskCell>,
    /// The handle has answered: the cell is no longer its.
    taken: bool,
    output: PhantomData<fn() -> T>,
}

impl<T> TaskJoin<T> {
    /// The handle of the task in `cell`.
    pub(crate) fn attached(cell: &'static TaskCell) -> Self {
        retain(cell);
        Self {
            cell: Some(cell),
            taken: false,
            output: PhantomData,
        }
    }

    /// The handle of a spawn that was refused.
    pub(crate) fn refused() -> Self {
        Self {
            cell: None,
            taken: false,
            output: PhantomData,
        }
    }

    /// Abort the task: it is swept by the next pass, and this handle answers
    /// `JoinCancelled` from now on. A task that already ended keeps its result.
    pub(crate) fn abort(&self) {
        let Some(cell) = self.cell.filter(|_| !self.taken) else {
            return;
        };
        let waker = cell.with_meta(|meta| {
            if meta.state == State::Done || meta.state == State::Free {
                return None;
            }
            meta.aborted = true;
            cell.cancel.store(true, Ordering::Release);
            cell.ended.store(true, Ordering::Release);
            meta.join_waker.take()
        });
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// End the task now, on the caller's thread, where it is between polls: its future is dropped
    /// here, before this returns, as a pass's sweep drops it, and the handle answers
    /// `JoinCancelled` from now on, as after [`Self::abort`]. A task that is over keeps its result.
    /// `false`, nothing done, for a task its executor is polling or sweeping now, which only a
    /// caller inside that pass can meet: what such a task holds goes when the pass settles it.
    pub(crate) fn end_now(&self) -> bool {
        let Some(cell) = self.cell.filter(|_| !self.taken) else {
            return true;
        };
        /// What the look at the cell found.
        enum Now {
            Over,
            Busy,
            Sweep(Ops, *mut u8),
        }
        let now = cell.with_meta(|meta| match (meta.state, meta.ops) {
            (State::Live, Some(ops)) => {
                meta.aborted = true;
                cell.cancel.store(true, Ordering::Release);
                meta.state = State::Polling;
                Now::Sweep(ops, meta.buf)
            }
            (State::Polling | State::Spawning, _) => Now::Busy,
            _ => Now::Over,
        });
        match now {
            Now::Over => true,
            Now::Busy => false,
            Now::Sweep(ops, buf) => {
                // SAFETY: the cell was `Live`, so it holds a future that has not answered; it is
                // `Polling` now, which keeps every pass off it, and it is dropped once.
                unsafe { (ops.drop_future)(buf) };
                crate::cs::with(|cs| ExecutorState::settle(cell, Left::Swept, cs)).carry_out();
                true
            }
        }
    }

    /// True once the task has produced a result, or was aborted, that no poll has
    /// taken yet. Read off the cell's flag, which is written with the bookkeeping that says so,
    /// with no critical section.
    pub(crate) fn is_finished(&self) -> bool {
        match self.cell.filter(|_| !self.taken) {
            None => true,
            Some(cell) => cell.ended.load(Ordering::Acquire),
        }
    }

    pub(crate) fn poll_join(&mut self, cx: &mut Context<'_>) -> Poll<Result<T, RuntimeError>> {
        let Some(cell) = self.cell else {
            return Poll::Ready(Err(RuntimeError::Shutdown));
        };
        if self.taken {
            return Poll::Ready(Err(RuntimeError::JoinCancelled));
        }
        enum Seen {
            Pending,
            Cancelled,
            Lost,
            /// Where the output lies, how it is dropped, whether the task was aborted, and
            /// whether it left an output.
            Output(*mut u8, Ops, bool, bool),
        }
        // Cloned, and the waker it replaces dropped, outside the section: a waker's clone and drop
        // are its owner's code.
        let mut fresh = Some(cx.waker().clone());
        let (seen, gone) = cell.with_meta(|meta| match meta.state {
            State::Done => match meta.ops {
                Some(ops) => {
                    let at = Seen::Output(
                        // SAFETY of the offset: `out_off` was computed in bounds.
                        meta.buf.wrapping_add(meta.out_off),
                        ops,
                        meta.aborted,
                        meta.has_output,
                    );
                    (at, None)
                }
                // `go_live` gives a cell its operations before it can finish and only `free`
                // takes them, after which the cell is free: a done cell without them has no
                // output to read.
                None => (Seen::Lost, None),
            },
            _ if meta.aborted => {
                // Detach: the executor frees the cell when it finishes sweeping.
                meta.handle = false;
                (Seen::Cancelled, meta.join_waker.take())
            }
            _ => (
                Seen::Pending,
                core::mem::replace(&mut meta.join_waker, fresh.take()),
            ),
        });
        drop(gone);
        drop(fresh);
        match seen {
            Seen::Pending => Poll::Pending,
            Seen::Lost => {
                self.taken = true;
                ExecutorState::release(cell);
                Poll::Ready(Err(RuntimeError::JoinCancelled))
            }
            Seen::Cancelled => {
                self.taken = true;
                Poll::Ready(Err(RuntimeError::JoinCancelled))
            }
            Seen::Output(at, ops, aborted, has_output) => {
                self.taken = true;
                let answer = if aborted {
                    if let Some(drop_output) = ops.drop_output.filter(|_| has_output) {
                        // SAFETY: a done cell that holds an output holds it live;
                        // it is dropped once and the handle is over.
                        unsafe { drop_output(at) };
                    }
                    Err(RuntimeError::JoinCancelled)
                } else {
                    // SAFETY: a task that ended without an abort left one `T` here,
                    // which this read moves out; the cell is then freed without
                    // dropping it again.
                    Ok(unsafe { ptr::read(at.cast::<T>()) })
                };
                ExecutorState::release(cell);
                Poll::Ready(answer)
            }
        }
    }
}

impl<T> Drop for TaskJoin<T> {
    fn drop(&mut self) {
        let Some(cell) = self.cell else {
            return;
        };
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        let owner = cell.owner;
        if !self.taken {
            // A done task's output to drop, the cell freed once it is; a done task with nothing
            // to drop is freed in the section. A task not done runs on without its handle, and
            // the waker the handle left is dropped outside the section.
            let (unread, waker) = cell.with_meta(|meta| {
                if meta.state != State::Done {
                    meta.handle = false;
                    return (None, meta.join_waker.take());
                }
                let drop_output = meta.ops.and_then(|ops| ops.drop_output);
                match drop_output {
                    Some(drop_output) if meta.has_output => (
                        Some((drop_output, meta.buf.wrapping_add(meta.out_off))),
                        None,
                    ),
                    _ => {
                        free(meta);
                        (None, None)
                    }
                }
            });
            drop(waker);
            if let Some((drop_output, at)) = unread {
                // SAFETY: a done cell that holds an output holds it live and no
                // handle has read it; it is dropped once.
                unsafe { drop_output(at) };
                ExecutorState::release(cell);
            }
        }
        // SAFETY: `attached` took this count on the cell's store; the cell is not read after.
        #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
        unsafe {
            release_owner(owner)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table confined to its owner's lock.
    #[cfg(all(
        feature = "host-lock",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    mod confined {
        extern crate std;

        use crate::atomic::{AtomicBool, Ordering};
        use crate::executor::ExecutorState;

        /// A confined table runs a pass while another thread holds the process's section: the
        /// pass takes none. Turned red by a pass that still takes the section (it waits for the
        /// holder, which lets go only after its three seconds, so the pass ends after it).
        #[test]
        fn a_confined_tables_pass_takes_no_section_of_the_process() {
            static POLLED: AtomicBool = AtomicBool::new(false);
            let state = ExecutorState::reserved(1, 64);
            assert!(
                state
                    .spawn(async { POLLED.store(true, Ordering::SeqCst) }, 0)
                    .is_ok(),
                "CONTROL: the one cell takes the task"
            );
            state.confine();
            let (inside_tx, inside_rx) = std::sync::mpsc::channel::<()>();
            let (done_tx, done_rx) = std::sync::mpsc::channel::<()>();
            let holder = std::thread::spawn(move || {
                crate::cs::with(|_| {
                    inside_tx.send(()).expect("the test is listening");
                    done_rx
                        .recv_timeout(std::time::Duration::from_secs(3))
                        .is_ok()
                })
            });
            inside_rx.recv().expect("the holder is inside the section");
            state.run_until_idle();
            let _ = done_tx.send(());
            assert!(
                holder.join().expect("the holder ran"),
                "the pass ended while the section was held"
            );
            assert!(POLLED.load(Ordering::SeqCst), "the pass polled the task");
        }
    }

    /// A size rounds up to the next multiple of its alignment; one with no multiple below
    /// `usize::MAX`, or an alignment of none, reads `usize::MAX`, which no cell holds.
    #[test]
    fn a_size_rounds_up_or_reads_as_more_than_any_cell() {
        assert_eq!(round_up(0, CELL_ALIGN), 0);
        assert_eq!(round_up(17, CELL_ALIGN), 32);
        assert_eq!(round_up(32, CELL_ALIGN), 32);
        assert_eq!(round_up(usize::MAX, CELL_ALIGN), usize::MAX);
        assert_eq!(round_up(5, 0), usize::MAX);
    }

    /// A cell asked for bytes no allocation can have is refused, and keeps what it held.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_cell_asked_for_more_than_an_allocation_can_have_is_refused() {
        let cell = TaskCell::owned(ptr::null_mut(), 0, ptr::null());
        assert_eq!(
            fit_cell(&cell, usize::MAX, CELL_ALIGN),
            Err(SpawnRefusal::TooLarge)
        );
        assert!(cell.with_meta(|meta| meta.buf.is_null() && meta.cap == 0));
    }

    /// A store whose reserved block would be past the address space reserves none: its cells
    /// have no bytes, and a table of fixed cells refuses a task as too large.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_table_past_the_address_space_reserves_nothing_and_refuses_at_the_spawn() {
        let state = ExecutorState::reserved(2, usize::MAX / 2);
        assert_eq!(state.capacity(), 2);
        assert!(state
            .each_cell()
            .all(|cell| cell.with_meta(|meta| meta.buf.is_null() && meta.cap == 0)));
        assert_eq!(
            state
                .spawn(async { 1u8 }, 0)
                .map(|_| ())
                .map_err(|refused| refused.why),
            Err(SpawnRefusal::TooLarge)
        );
        assert_eq!(state.refusals().too_large, 1);
    }

    /// A done cell without its operations has no output to read: its join reads cancelled and
    /// the cell is free again.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_done_cell_without_its_operations_reads_cancelled_and_is_freed() {
        let cell: &'static TaskCell =
            Box::leak(Box::new(TaskCell::owned(ptr::null_mut(), 0, ptr::null())));
        cell.with_meta(|meta| {
            meta.state = State::Done;
            meta.handle = true;
        });
        let mut join = TaskJoin::<u8>::attached(cell);
        let flag = AtomicBool::new(false);
        // SAFETY: the waker is dropped with `cx` before `flag` goes.
        let waker = unsafe { flag_waker(&flag) };
        let mut cx = Context::from_waker(&waker);
        assert!(matches!(
            join.poll_join(&mut cx),
            Poll::Ready(Err(RuntimeError::JoinCancelled))
        ));
        assert!(cell.with_meta(|meta| meta.state == State::Free));
    }

    /// A reserved table lays its cells and their bytes in one block: each cell's bytes lie behind
    /// the cells, aligned to the cells' alignment and a stride apart, and the table takes no memory
    /// after it is made.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_reserved_table_lays_its_cells_and_their_bytes_in_one_block() {
        let state = ExecutorState::reserved(3, 100);
        let Cells::Store(ref store) = state.cells;
        let block = store.block as usize;
        let block_end = block + store.layout.size();
        let cells_end = store.cells().as_ptr_range().end as usize;
        let bufs: Vec<usize> = state
            .each_cell()
            .map(|cell| cell.with_meta(|meta| meta.buf as usize))
            .collect();
        assert_eq!(bufs.len(), 3);
        for (at, buf) in bufs.iter().enumerate() {
            assert_eq!(buf % CELL_ALIGN, 0, "cell {at}'s bytes are aligned");
            assert_eq!(
                *buf,
                bufs[0] + at * 112,
                "cell {at}'s bytes are a stride on"
            );
            assert!(
                *buf >= cells_end && buf + 112 <= block_end,
                "cell {at}'s bytes are the block's"
            );
        }
        assert!(
            state.taking.is_none(),
            "a reserved table takes no memory after it is made"
        );
        assert_eq!(state.capacity(), 3);
    }

    /// Every cell of a store names the store, whether its cells have bytes of the block or none: a
    /// waker's count is taken on the store its cell lies in. Turned red by a cell left naming no
    /// store, or by a bare cell given bytes.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn every_cell_of_a_store_names_the_store() {
        for bytes in [Some(100), None] {
            let store = TaskStore::new::<false>(3, bytes, None);
            let owner = Shared::kept(&store).as_ptr().cast_const();
            assert_eq!(store.cells().len(), 3);
            for cell in store.cells() {
                assert!(ptr::eq(cell.owner, owner), "the cell names its store");
                assert_eq!(
                    cell.with_meta(|meta| meta.buf.is_null()),
                    bytes.is_none(),
                    "a cell has bytes exactly when its store reserved some"
                );
            }
        }
    }

    /// A table that grows refuses a task the heap has no room to grow it for, counted as a heap
    /// refusal, and takes the next once the heap has room; a table the heap has no room for is
    /// not made. Turned red by a growth that asks the heap for a chunk or its row it cannot fail
    /// to get (`TaskStore::new`, a `push` without a reservation), which ends the process.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_growing_table_refuses_a_task_the_heap_has_no_room_to_grow_it_for() {
        let state = ExecutorState::try_growing().expect("the heap has room");
        assert_eq!(
            crate::table_tests::refused(|| state.claim_bytes(0, 8, 8).map(|_| ())),
            Err(SpawnRefusal::HeapRefused)
        );
        assert_eq!(state.refusals().heap_refused, 1);
        assert_eq!(state.capacity(), 0, "nothing was added");
        assert!(
            state.claim_bytes(0, 8, 8).is_ok(),
            "the heap has room again"
        );
        assert!(crate::table_tests::refused(ExecutorState::try_growing).is_none());
        assert!(crate::table_tests::refused(|| ExecutorState::try_reserved(2, 64)).is_none());
    }

    /// A reserved table of no cells refuses a task its cells would fit for want of a cell, and one
    /// they would not, by size or by alignment, as too large.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_reserved_table_of_no_cells_names_the_cause_of_each_refusal() {
        let state = ExecutorState::reserved(0, 64);
        assert_eq!(
            state.claim_bytes(0, 8, 8).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell)
        );
        assert_eq!(
            state.claim_bytes(0, 65, 8).map(|_| ()),
            Err(SpawnRefusal::TooLarge)
        );
        assert_eq!(
            state.claim_bytes(0, 8, 2 * CELL_ALIGN).map(|_| ()),
            Err(SpawnRefusal::TooLarge)
        );
        assert_eq!(
            state.refusals(),
            Refusals {
                no_task_cell: 1,
                too_large: 2,
                heap_refused: 0,
            }
        );
    }

    /// An opening table places a task its reserved cells fit in one of them, and a larger one in a
    /// bare cell it gives the bytes: it holds as many bare cells as it was told, and no more.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn an_opening_table_takes_a_reserved_cell_first_and_fits_a_bare_one_after() {
        let state = ExecutorState::opening(1, 64, 1);
        assert_eq!(state.capacity(), 2);
        let reserved = state.fixed_cells().first().expect("one reserved cell");
        let (first, _) = state.claim_bytes(0, 32, 8).expect("the reserved cell");
        assert!(ptr::eq(first, reserved));
        let (second, buf) = state
            .claim_bytes(0, 200, 8)
            .expect("the bare cell, given bytes");
        assert!(!ptr::eq(second, reserved));
        assert!(!buf.is_null());
        assert!(second.with_meta(|meta| meta.cap >= 200 && meta.buf == buf));
        assert_eq!(
            state.claim_bytes(0, 8, 8).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell),
            "both cells are taken and no third is added"
        );
        assert_eq!(
            state.refusals(),
            Refusals {
                no_task_cell: 1,
                too_large: 0,
                heap_refused: 0,
            },
            "a refusal the added cells answer is counted once, by its cause"
        );
        assert_eq!(state.capacity(), 2);
        ExecutorState::release(first);
        ExecutorState::release(second);
    }

    /// An opening table sealed before its bare cell was given bytes gives it none: a task no
    /// reserved cell fits is refused as too large, and one they fit waits for a reserved cell.
    /// Turned red by a sealed table that still gives an empty cell bytes (the first claim taken),
    /// or by a refusal that names the want of a cell for a task no cell fits.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_sealed_opening_table_gives_an_empty_cell_no_bytes() {
        let state = ExecutorState::opening(1, 64, 1);
        state.seal();
        assert_eq!(
            state.claim_bytes(0, 200, 8).map(|_| ()),
            Err(SpawnRefusal::TooLarge)
        );
        let (reserved, _) = state.claim_bytes(0, 32, 8).expect("the reserved cell");
        assert_eq!(
            state.claim_bytes(0, 32, 8).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell)
        );
        assert_eq!(
            state.refusals(),
            Refusals {
                no_task_cell: 1,
                too_large: 1,
                heap_refused: 0,
            }
        );
        assert_eq!(state.capacity(), 2);
        ExecutorState::release(reserved);
    }

    /// A grown table adds a chunk of `FIRST_CHUNK` cells for its first task, takes the first free
    /// cell for any task after, giving it more bytes when it has too few, and adds a chunk as large
    /// as the table once every cell is taken. Turned red by a search that passes over a free cell
    /// too small for the task, or a chunk sized other than the table it doubles.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_growing_table_refits_a_free_cell_and_doubles_when_full() {
        let state = ExecutorState::try_growing().expect("the heap has room");
        let (first, _) = state
            .claim_bytes(0, 8, 8)
            .expect("a cell of the first chunk");
        assert_eq!(state.capacity(), FIRST_CHUNK);
        ExecutorState::release(first);
        let (again, buf) = state
            .claim_bytes(0, 512, 8)
            .expect("the same cell, given more bytes");
        assert!(ptr::eq(first, again));
        assert!(again.with_meta(|meta| meta.cap >= 512 && meta.buf == buf));
        let mut taken = Vec::from([again]);
        for _ in 1..FIRST_CHUNK {
            let (cell, _) = state
                .claim_bytes(0, 8, 8)
                .expect("a free cell of the chunk");
            taken.push(cell);
        }
        assert_eq!(
            state.capacity(),
            FIRST_CHUNK,
            "no chunk added while one is free"
        );
        let (cell, _) = state
            .claim_bytes(0, 8, 8)
            .expect("a cell of a second chunk");
        taken.push(cell);
        assert_eq!(
            state.capacity(),
            2 * FIRST_CHUNK,
            "the chunk is as large as the table"
        );
        assert_eq!(state.refusals(), Refusals::default());
        for cell in taken {
            ExecutorState::release(cell);
        }
    }

    /// A place claimed and let go of unstarted gives its cell back; one started is the task's,
    /// which is polled where it was written and keeps the cell. Turned red by a claim whose drop
    /// keeps its cell, or by a start that lets the claim's drop give the cell back.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_claimed_place_let_go_unstarted_gives_its_cell_back_and_a_started_one_is_the_tasks() {
        static POLLED_AT: core::sync::atomic::AtomicUsize = core::sync::atomic::AtomicUsize::new(0);
        struct Here(u64);
        impl Future for Here {
            type Output = ();
            fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
                assert_eq!(self.0, 7, "the task polled is the one written");
                let at: *const Here = &*self;
                POLLED_AT.store(at as usize, core::sync::atomic::Ordering::SeqCst);
                Poll::Pending
            }
        }
        let state = ExecutorState::reserved(1, 64);
        let unstarted = state.claim::<Here>(0).expect("the one cell");
        assert_eq!(
            state.claim::<Here>(0).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell),
            "the claim holds its cell"
        );
        drop(unstarted);
        let mut place = state
            .claim::<Here>(0)
            .expect("the cell an unstarted claim gave back");
        let at = place.as_mut_ptr();
        // SAFETY: the place is this claim's alone, and a whole `Here` is written in it before the
        // task starts.
        let cell = unsafe {
            at.write(Here(7));
            place.start_in()
        };
        assert_eq!(
            state.claim::<Here>(0).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell),
            "the started task holds its cell"
        );
        state.run_until_idle();
        assert_eq!(
            POLLED_AT.load(core::sync::atomic::Ordering::SeqCst),
            at as usize,
            "the task is polled where it was written"
        );
        assert!(cell.with_meta(|meta| meta.state == State::Live));
    }

    /// A table of no cell answers every claim as a table of one cell that holds none does, each
    /// counted alike, and its pass and its sweep find nothing: the table of a runtime that hosts no
    /// task (`RuntimeForm::Taskless`), whose walks link nothing that polls or drops one.
    ///
    /// # Control
    ///
    /// A claim of no cell that answered other than `claim_one` where it finds none, or counted no
    /// refusal, reds the comparison of the answers or of the counts.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_table_of_no_cell_refuses_every_claim_as_one_cell_of_none_does() {
        let store = TaskStore::try_new::<true>(0, Some(64), None).expect("the heap has room");
        let state = ExecutorState::taskless_in(store);
        let none = ExecutorState::reserved_one(0, 64);
        assert_eq!(state.capacity(), 0);
        for (need, align) in [(8, 8), (65, 8), (8, CELL_ALIGN * 2)] {
            assert_eq!(
                state.claim_bytes(0, need, align).map(|_| ()),
                none.claim_bytes(0, need, align).map(|_| ()),
                "a claim of {need} bytes at {align}"
            );
        }
        assert_eq!(
            state.refusals(),
            Refusals {
                no_task_cell: 1,
                too_large: 2,
                heap_refused: 0,
            }
        );
        assert_eq!(state.refusals(), none.refusals());
        state.run_until_idle();
        state.drop_tasks_of(1);
        assert_eq!(state.live_task_count(), 0, "no task was ever placed");
    }

    /// A table of one task at most holds one cell whatever the count it is told, and none for a
    /// count of 0: it places a task the cell fits while the cell is free, refuses a second for
    /// want of a cell and a larger one as too large, each counted, polls the task a waker raised,
    /// sweeps it when its handle aborts it, and drops a live task where it lies when it goes.
    ///
    /// # Control
    ///
    /// A table that kept the count it was told reds the capacity and the second claim; a pass that
    /// polled a task nothing woke reds the count of polls after the second pass.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_table_of_one_task_holds_one_cell_and_walks_it_alone() {
        static POLLS: core::sync::atomic::AtomicU32 = core::sync::atomic::AtomicU32::new(0);
        struct Counted;
        impl Future for Counted {
            type Output = ();
            fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
                POLLS.fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                Poll::Pending
            }
        }
        let polls = || POLLS.load(core::sync::atomic::Ordering::SeqCst);
        assert_eq!(ExecutorState::reserved_one(0, 64).capacity(), 0);
        let none = ExecutorState::reserved_one(0, 64);
        assert_eq!(
            none.claim_bytes(0, 8, 8).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell),
            "no cell for a count of 0"
        );
        let state = ExecutorState::reserved_one(3, 64);
        assert_eq!(state.capacity(), 1, "a count past one is held to one");
        assert_eq!(
            state.claim_bytes(0, 65, 8).map(|_| ()),
            Err(SpawnRefusal::TooLarge)
        );
        let cell = state
            .spawn(Counted, 0)
            .map_err(|refused| refused.why)
            .expect("the one cell");
        assert_eq!(
            state.claim_bytes(0, 8, 8).map(|_| ()),
            Err(SpawnRefusal::NoTaskCell),
            "the task holds the one cell"
        );
        assert_eq!(
            state.refusals(),
            Refusals {
                no_task_cell: 1,
                too_large: 1,
                heap_refused: 0,
            }
        );
        state.run_until_idle();
        assert_eq!(polls(), 1, "a task is ready when it is spawned");
        state.run_until_idle();
        assert_eq!(polls(), 1, "nothing woke it");
        cell.wake.store(true, Ordering::Release);
        state.run_until_idle();
        assert_eq!(polls(), 2, "the woken task is polled");
        cell.cancel.store(true, Ordering::Release);
        state.run_until_idle();
        assert_eq!(polls(), 2, "an aborted task is swept, not polled");
        assert!(cell.with_meta(|meta| meta.state == State::Done));
        ExecutorState::release(cell);
        let again = state
            .spawn(Counted, 0)
            .map_err(|refused| refused.why)
            .expect("the cell its handle gave back");
        assert!(ptr::eq(again, cell), "the one cell, again");
        state.drop_live(None);
        assert!(
            cell.with_meta(|meta| meta.state == State::Done && meta.aborted),
            "a live task is dropped where it lies, its handle told"
        );
        ExecutorState::release(cell);
    }

    /// A pass polls the task a waker raised and sweeps the one its handle aborted, and leaves the
    /// tasks nothing woke where they are.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_pass_polls_what_was_woken_sweeps_what_was_aborted_and_leaves_the_rest() {
        static POLLS: [core::sync::atomic::AtomicU32; 3] =
            [const { core::sync::atomic::AtomicU32::new(0) }; 3];
        struct Counted(usize);
        impl Future for Counted {
            type Output = ();
            fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
                POLLS[self.0].fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                Poll::Pending
            }
        }
        let polls = || {
            POLLS
                .iter()
                .map(|polls| polls.load(core::sync::atomic::Ordering::SeqCst))
                .collect::<Vec<u32>>()
        };
        let state = ExecutorState::reserved(3, 64);
        let cells: Vec<&'static TaskCell> = (0..3)
            .map(|at| state.spawn(Counted(at), 0).map_err(|refused| refused.why))
            .collect::<Result<_, _>>()
            .expect("a cell each");
        state.run_until_idle();
        assert_eq!(polls(), [1, 1, 1], "a task is ready when it is spawned");
        state.run_until_idle();
        assert_eq!(polls(), [1, 1, 1], "nothing woke them");
        cells[1].wake.store(true, Ordering::Release);
        cells[2].cancel.store(true, Ordering::Release);
        state.run_until_idle();
        assert_eq!(polls(), [1, 2, 1], "the woken task is polled, and only it");
        assert!(
            cells[2].with_meta(|meta| meta.state == State::Done),
            "the aborted one is swept"
        );
        assert!(cells[0].with_meta(|meta| meta.state == State::Live));
    }

    /// A claim marks the table up to the cell it takes, and a cell freed leaves the mark where it
    /// was: a pass looks at the cells up to the mark, polls a task spawned again in a freed cell
    /// below it, and one a poll of the pass spawned at the cell past it in the same pass.
    ///
    /// # Control
    ///
    /// A claim that left the mark where it was reds the first marks; a pass that passed over the
    /// cells past the mark while it owed a cell its settling reds the polls of the spawned task.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_pass_looks_at_the_cells_up_to_the_last_one_a_claim_took() {
        static POLLS: [core::sync::atomic::AtomicU32; 3] =
            [const { core::sync::atomic::AtomicU32::new(0) }; 3];
        static STATE: core::sync::atomic::AtomicPtr<ExecutorState> =
            core::sync::atomic::AtomicPtr::new(ptr::null_mut());
        struct Counted(usize);
        impl Future for Counted {
            type Output = ();
            fn poll(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
                POLLS[self.0].fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                Poll::Pending
            }
        }
        /// Spawns the task counted at 2 the first time it is polled, from inside the pass.
        struct Spawner(bool);
        impl Future for Spawner {
            type Output = ();
            fn poll(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<()> {
                POLLS[1].fetch_add(1, core::sync::atomic::Ordering::SeqCst);
                if !self.0 {
                    self.0 = true;
                    // SAFETY: the test stores the state before any pass and keeps it to its end.
                    let state = unsafe { &*STATE.load(core::sync::atomic::Ordering::Acquire) };
                    assert!(state.spawn(Counted(2), 0).is_ok(), "a free cell for it");
                }
                Poll::Pending
            }
        }
        let polls = || {
            POLLS
                .iter()
                .map(|polls| polls.load(core::sync::atomic::Ordering::SeqCst))
                .collect::<Vec<u32>>()
        };
        let state = ExecutorState::reserved(4, 64);
        STATE.store(
            ptr::from_ref(&state).cast_mut(),
            core::sync::atomic::Ordering::Release,
        );
        let claimed = || crate::cs::with(|cs| state.claimed.borrow(cs).get());
        assert_eq!(claimed(), 0, "no cell was claimed");
        let first = state
            .spawn(Counted(0), 0)
            .map_err(|refused| refused.why)
            .expect("a cell");
        assert_eq!(claimed(), 1, "the first cell is claimed");
        state.run_until_idle();
        assert_eq!(polls(), [1, 0, 0], "a task is ready when it is spawned");
        first.cancel.store(true, Ordering::Release);
        state.run_until_idle();
        ExecutorState::release(first);
        assert_eq!(claimed(), 1, "a cell freed leaves the mark");
        let again = state
            .spawn(Spawner(false), 0)
            .map_err(|refused| refused.why)
            .expect("the freed cell");
        assert!(ptr::eq(again, first), "the first cell, again");
        assert_eq!(claimed(), 1, "the mark stays at the cell taken again");
        state.run_until_idle();
        assert_eq!(
            polls(),
            [1, 1, 1],
            "the task its poll spawned at the cell past the mark ran in the same pass"
        );
        assert_eq!(claimed(), 2, "that claim moved the mark on");
        STATE.store(ptr::null_mut(), core::sync::atomic::Ordering::Release);
    }
}
