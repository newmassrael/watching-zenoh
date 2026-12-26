// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The per-session slot (`session-slot`, fixed-memory step S5): storage of fixed
//! size that holds ONE session, from the link it sends through to the bundle that
//! drives it, and nothing about it is behind a pointer to the heap.
//!
//! ## What a session was made of, and what it is made of here
//!
//! A session on the MCU profile used to be four allocations before it sent a
//! byte: the bundle (`Rc<SessionLinkActions>`), the kernel and the link state it
//! holds (two more `Rc`), and the link's driver (`Rc<dyn BoxedLinkDriver>`, with
//! the socket behind another `Rc<RefCell<..>>`), and a boxed entropy source. All
//! of them are one slot now:
//!
//! - the driver, by value (`D`: the lwIP profile's `LwipBody`, the engine's link
//!   over lwIP's socket, which holds its socket by value too);
//! - the entropy source, by value (`E`: the board's TRNG type);
//! - the bundle, by value, which holds the kernel and the link state as its own
//!   fields (see `SessionLinkActions`'s `session-slot` form).
//!
//! (Full paths in the links below, and not `Self`-relative ones: `lib.rs` carries
//! an outer `///` on this module's `pub mod` line, rustdoc merges it with this
//! `//!` and resolves the merged text at the crate root.)
//!
//! The bundle reaches the driver through a [`SlotSink`] (the runtime's
//! `R::LinkSink`), and the session's handshake binding reaches the entropy source through
//! the one `&'static mut` the slot hands out when it is opened, both of them references into
//! this same slot. They are references and not owners, so the slot is the only thing that
//! owns any of it and the only thing that frees it.
//!
//! ## Where a slot lives, and who may free it
//!
//! A [`SessionSlots`] is a `static`: a table of
//! `N` slots the image places, the way it places its other pools
//! (`wz-link-lwip`'s transmit pool is installed the same way).
//! [`claim`](crate::session_slot::SessionSlots::claim) takes a free slot and moves
//! the driver and the entropy source into it, or refuses and COUNTS it
//! ([`refused`](crate::session_slot::SessionSlots::refused)), giving the values
//! back so the caller can close what it opened: that is the acceptor's "no slot
//! free, answer nothing" and the dialer's "exhausted, retry later".
//! [`open`](crate::session_slot::SlotClaim::open) then builds the bundle in place
//! and hands out the first [`SlotRef`].
//!
//! A slot is freed when the LAST handle to it is dropped, never before: every
//! handle ([`SlotRef`],
//! [`SlotSink`] once it is cloned out of the bundle,
//! [`SlotDriver`], an unopened
//! [`SlotClaim`]) holds a count, and the body is
//! dropped in order (bundle, entropy source, driver) when the count reaches zero.
//! That is what makes a handle a safe thing to hold: it cannot outlive what it
//! points at. The bundle's own sink is the one reference that holds no count,
//! because it lives and dies inside the slot it names; a count there would be a
//! cycle that kept the slot for ever.
//!
//! ## The contract this makes with the profile, not with the type system
//!
//! The table is not `Sync` by any means a compiler can check: it is `Sync` by
//! the profile's own rule, stated on the impl, that a session is driven by ONE
//! cooperative task on one core. Claiming and releasing are plain loads and
//! stores, not critical sections. A caller that touches a slot from an interrupt
//! handler has left the profile.
//!
//! ## What this does NOT do
//!
//! It does not own the pump, the engine or the runtime (step S6), nor the
//! socket's own storage (step S7): the socket is bound before it reaches
//! [`claim`](crate::session_slot::SessionSlots::claim) and arrives by value. And the slot is as large as the
//! bundle it holds; the size is not capped here and is not measured on a board
//! (the stack the in-place build takes is the Q lane's to catch).

use core::cell::{Cell, RefCell, UnsafeCell};
use core::mem::MaybeUninit;
use core::ops::Deref;
use core::ptr::NonNull;

use wz_runtime_core::TimeSource;

use crate::entropy::EntropySource;
use crate::link::{BoxedLinkDriver, SessionRuntime};
use crate::peer_tables::PeerTables;
use crate::session_actions::SessionLinkActions;
use crate::session_init_params::SessionInitParams;
use crate::session_settings::SettingsOwned;

/// What every handle to one slot shares: how many handles are out, and how to
/// free the slot when the last of them goes. The first field of its cell
/// (`repr(C)`), so the cell starts where it does; a handle reaches it by a
/// [`HeadAt`], which reaches the whole cell.
struct SlotHead {
    /// Handles out, counting the claim. Zero for a slot that is free and for one
    /// that is being freed.
    refs: Cell<usize>,
    /// Drop the body in place and mark the slot free. Called ONCE, when `refs`
    /// reaches zero, with the head of the slot the pointer was made for.
    ///
    /// `None` while the slot is free, and set by `claim`: a table is a `static`, and a
    /// function pointer in its initial value is a non-zero byte, which makes the linker
    /// place the WHOLE table in `.data` (flash and RAM) where an all-zero one is `.bss`
    /// (RAM only). On the T2G image that was 73 KB of flash for two slots.
    release: Cell<Option<unsafe fn(HeadAt)>>,
}

/// A slot whose first field is its [`SlotHead`].
///
/// # Safety
///
/// The implementor is `repr(C)` and its first field is a `SlotHead`.
unsafe trait Headed {}

// SAFETY: `repr(C)`, `head` first.
unsafe impl<R: SessionRuntime, T: TimeSource, D, E> Headed for SlotCell<R, T, D, E> {}

// SAFETY: `repr(C)`, `head` first.
unsafe impl<D: 'static> Headed for DriverSlot<D> {}

/// The head of a slot, by a pointer made from the whole slot. The release reaches
/// the rest of the slot through it, which a reference to the head alone does not
/// cover: it is made from the head's bytes and reaches no byte past them.
#[derive(Clone, Copy)]
struct HeadAt(NonNull<SlotHead>);

impl HeadAt {
    /// The head of `slot`.
    fn of<S: Headed>(slot: &'static S) -> Self {
        Self(NonNull::from(slot).cast::<SlotHead>())
    }

    fn head(self) -> &'static SlotHead {
        // SAFETY: made from a `'static` slot whose first field is the head (`Headed`).
        unsafe { self.0.as_ref() }
    }

    /// Count one more handle.
    fn retain(self) {
        let head = self.head();
        head.refs.set(head.refs.get().saturating_add(1));
    }

    /// Count one handle fewer, freeing the slot when it was the last.
    fn drop_one(self) {
        let head = self.head();
        let left = head.refs.get().saturating_sub(1);
        head.refs.set(left);
        if left == 0 {
            // `claim` set it before the first handle existed, so a handle that
            // reaches zero always finds it.
            if let Some(release) = head.release.get() {
                // SAFETY: `release` is the one `claim` set for this cell, called with
                // that cell's own head, and exactly once: the count has just reached
                // zero, no handle holds the slot, and the slot cannot be claimed
                // again until `release` marks it free.
                unsafe { release(self) }
            }
        }
    }
}

/// What a handle names in its slot, kept as a pointer and not as a reference: the last handle's
/// drop drops what it names, and a reference field of a handle passed by value still guards its
/// referent while that drop runs.
struct SlotView<X: ?Sized + 'static>(NonNull<X>);

impl<X: ?Sized + 'static> SlotView<X> {
    fn of(at: &'static X) -> Self {
        Self(NonNull::from(at))
    }

    fn get(&self) -> &X {
        // SAFETY: a handle keeps a `SlotView` with a count on its slot, which keeps what it names
        // until the last count goes, and the handle is borrowed for the reference.
        unsafe { self.0.as_ref() }
    }
}

impl<X: ?Sized + 'static> Clone for SlotView<X> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<X: ?Sized + 'static> Copy for SlotView<X> {}

/// A count held on a slot, and nothing else. What the handles are made of.
struct SlotGuard {
    head: HeadAt,
}

impl SlotGuard {
    /// Take a new count on `head`.
    fn retain(head: HeadAt) -> Self {
        head.retain();
        Self { head }
    }
}

impl Clone for SlotGuard {
    fn clone(&self) -> Self {
        Self::retain(self.head)
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.head.drop_one();
    }
}

/// How far a slot has come: free; holding its driver and entropy source (claimed,
/// not yet opened); or holding the bundle too.
#[derive(Clone, Copy, PartialEq, Eq)]
enum CellState {
    Free,
    Claimed,
    Open,
}

/// One slot.
#[repr(C)]
struct SlotCell<R: SessionRuntime, T: TimeSource, D, E> {
    head: SlotHead,
    state: Cell<CellState>,
    driver: UnsafeCell<MaybeUninit<D>>,
    entropy: UnsafeCell<MaybeUninit<E>>,
    actions: UnsafeCell<MaybeUninit<SessionLinkActions<R, T>>>,
    /// Every table the session's PEER writes, or that is owed to it: its keyexpr
    /// aliases, the declarations it made, its interests, the replies and `Final`s
    /// its queries owe (S9a, decision Q7). The slot's own, so a session's peer can
    /// fill nothing but its own, and so each session's memory is this slot's size.
    /// Empty whenever the slot is free: a release forgets it in place.
    peers: RefCell<PeerTables>,
}

impl<R: SessionRuntime, T: TimeSource, D, E> SlotCell<R, T, D, E> {
    const fn new() -> Self {
        Self {
            head: SlotHead {
                refs: Cell::new(0),
                release: Cell::new(None),
            },
            state: Cell::new(CellState::Free),
            driver: UnsafeCell::new(MaybeUninit::uninit()),
            entropy: UnsafeCell::new(MaybeUninit::uninit()),
            actions: UnsafeCell::new(MaybeUninit::uninit()),
            // Held to no bound until `SlotClaim::open` states the session's limits, which it does
            // before the peer can write a row: all zero bytes, so a table of slots in a `static` is
            // `.bss` and is the value one taken zeroed from a heap holds.
            peers: RefCell::new(PeerTables::unstated()),
        }
    }
}

/// Free a slot whose last handle has gone: drop what it holds in the order that
/// keeps every reference valid while it is used (the bundle uses the driver and
/// the entropy source when it drops, so it goes first), then mark it free.
///
/// # Safety
///
/// `head` is the head of a `SlotCell<R, T, D, E>` whose `refs` has reached zero,
/// and which has not been released since it was last claimed.
unsafe fn release_cell<R: SessionRuntime, T: TimeSource, D, E>(head: HeadAt) {
    // SAFETY: `head` heads a `SlotCell<R, T, D, E>` (the contract above) and was
    // made from the whole cell, which is `'static`.
    let cell = unsafe { head.0.cast::<SlotCell<R, T, D, E>>().as_ref() };
    let state = cell.state.get();
    // SAFETY: the state says which parts were written, and each is written once
    // per claim; nothing else holds a reference into the slot any more.
    unsafe {
        if state == CellState::Open {
            (*cell.actions.get()).assume_init_drop();
        }
        if state != CellState::Free {
            (*cell.entropy.get()).assume_init_drop();
            (*cell.driver.get()).assume_init_drop();
        }
    }
    // What the departed peer said is nobody's now: the next session this slot
    // holds starts from empty tables, and a peer's aliases never leak into it.
    // Nothing holds a borrow of the tables once the last handle has gone.
    cell.peers.borrow_mut().forget_peer();
    cell.state.set(CellState::Free);
}

/// The table of slots an image places: `N` of them, each able to hold one session
/// whose link is a `D` and whose entropy source is an `E`.
///
/// Declare it as a `static`:
///
/// ```text
/// static SESSIONS: SessionSlots<CoopRuntime<Clock>, CoopTime<Clock>, LwipBody, Trng, 2> =
///     SessionSlots::new();
/// ```
pub struct SessionSlots<R: SessionRuntime, T: TimeSource, D, E, const N: usize> {
    cells: [SlotCell<R, T, D, E>; N],
    refused: Cell<u32>,
    /// The most slots the table has had taken at once: zero-sized unless the build keeps the mark
    /// (`pool-monitor`), so the table is the size it was.
    high: Cell<crate::pool_gauge::HighWater>,
}

// SAFETY: see the module's last section. A slot table is touched by the one task
// that drives its sessions (the profile is single-task and its handles are
// `!Send`), so no two threads reach it; `Sync` is what a `static` needs of it.
unsafe impl<R: SessionRuntime, T: TimeSource, D, E, const N: usize> Sync
    for SessionSlots<R, T, D, E, N>
{
}

impl<R: SessionRuntime, T: TimeSource, D, E, const N: usize> Default
    for SessionSlots<R, T, D, E, N>
{
    fn default() -> Self {
        Self::new()
    }
}

impl<R: SessionRuntime, T: TimeSource, D, E, const N: usize> SessionSlots<R, T, D, E, N> {
    /// An empty table, for a `static`.
    pub const fn new() -> Self {
        Self {
            cells: [const { SlotCell::new() }; N],
            refused: Cell::new(0),
            high: Cell::new(crate::pool_gauge::HighWater::new()),
        }
    }

    /// How many sessions the table holds at most.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// The bytes ONE slot takes where the table is placed, for this driver and
    /// entropy source: the head and state, the driver, the entropy source and the
    /// bundle, as the compiler lays them out for the target the call is compiled
    /// for. The table is `N` of these and a counter, so an image's RAM for its
    /// sessions is this times `N`, read off the types and not measured on a board.
    pub const fn slot_bytes() -> usize {
        core::mem::size_of::<SlotCell<R, T, D, E>>()
    }

    /// How many slots are taken.
    pub fn in_use(&self) -> usize {
        self.cells
            .iter()
            .filter(|cell| cell.state.get() != CellState::Free)
            .count()
    }

    /// How many claims were refused because every slot was taken, since the
    /// table was placed: the counted half of "no slot free".
    pub fn refused(&self) -> u32 {
        self.refused.get()
    }
}

impl<R: SessionRuntime, T: TimeSource, D, E, const N: usize> crate::pool_gauge::PoolGauge
    for SessionSlots<R, T, D, E, N>
{
    fn pool_stat(&self, name: &'static str) -> crate::pool_gauge::PoolStat {
        crate::pool_gauge::PoolStat {
            name,
            capacity: crate::pool_gauge::count(N),
            in_use: crate::pool_gauge::count(self.in_use()),
            high_water: self.high.get().get(),
            refused: u64::from(self.refused()),
        }
    }
}

impl<R, T, D, E, const N: usize> SessionSlots<R, T, D, E, N>
where
    R: SessionRuntime<LinkSink = SlotSink<D>, Driver = D> + 'static,
    T: TimeSource + 'static,
    D: BoxedLinkDriver + 'static,
    E: EntropySource + Send + 'static,
{
    /// Take a free slot for a session whose link is `driver` and whose entropy
    /// source is `entropy`, moving both into it.
    ///
    /// A table with no slot free refuses: it counts the refusal and hands both
    /// values back, so the caller can close the socket it opened and answer
    /// nothing, or retry later. Nothing is allocated either way.
    pub fn claim(
        &'static self,
        driver: D,
        entropy: E,
    ) -> Result<SlotClaim<R, T, D, E>, SlotsFull<D, E>> {
        let Some(cell) = self.free_cell() else {
            self.refused.set(self.refused.get().saturating_add(1));
            return Err(SlotsFull { driver, entropy });
        };
        Ok(self.occupy(cell, driver, entropy))
    }

    /// [`Self::claim`] for a link that `make` writes into the place it hands it, which is the
    /// free slot's driver: the driver (176 bytes on the fixed client's UDP link, several hundred on
    /// a stream link) is built where it is kept, and neither the caller's frame nor this one holds
    /// it. Returned by value it was a copy in this frame, under the dial's handshake, as many times
    /// as it was moved on its way into the slot. `make` writes its place exactly when it answers
    /// `Ok`.
    ///
    /// The free slot is found first and `make` runs only once there is one: a table with no slot
    /// free counts its refusal and drops `make` unrun, so a full table binds no socket and has
    /// no place to build a driver it would only drop. A link that cannot be made into the free
    /// slot is refused as such, takes no slot and is not counted.
    ///
    /// The order is the contract a refusal is read by: when the table is full and the link
    /// could not have been made either (a dial with its socket pool dry too), the refusal is
    /// the table's, [`ClaimRefused::Full`], counted here, and the link's maker is never asked.
    #[inline(never)]
    pub fn claim_with<Err>(
        &'static self,
        make: impl FnOnce(&mut MaybeUninit<D>) -> Result<(), Err>,
        entropy: E,
    ) -> Result<SlotClaim<R, T, D, E>, ClaimRefused<Err>> {
        let Some(cell) = self.free_cell() else {
            self.refused.set(self.refused.get().saturating_add(1));
            return Err(ClaimRefused::Full);
        };
        // SAFETY: the slot is free, so nothing refers into its driver, and it is `Claimed` only
        // once `make` wrote it.
        make(unsafe { &mut *cell.driver.get() }).map_err(ClaimRefused::Link)?;
        Ok(self.occupy_driven(cell, entropy))
    }

    /// The first slot that is free, if there is one.
    fn free_cell(&'static self) -> Option<&'static SlotCell<R, T, D, E>> {
        self.cells
            .iter()
            .find(|cell| cell.state.get() == CellState::Free)
    }

    /// Move `driver` and `entropy` into the free `cell` and mark it claimed.
    fn occupy(
        &self,
        cell: &'static SlotCell<R, T, D, E>,
        driver: D,
        entropy: E,
    ) -> SlotClaim<R, T, D, E> {
        // SAFETY: the slot is free, so nothing refers into it, and the driver is written once.
        unsafe { (*cell.driver.get()).write(driver) };
        self.occupy_driven(cell, entropy)
    }

    /// Move `entropy` into the free `cell`, whose driver is written, and mark it claimed.
    fn occupy_driven(
        &self,
        cell: &'static SlotCell<R, T, D, E>,
        entropy: E,
    ) -> SlotClaim<R, T, D, E> {
        // SAFETY: the slot is free, so nothing refers into it, and the entropy source is written
        // once; the state below says so to `release_cell`.
        unsafe { (*cell.entropy.get()).write(entropy) };
        cell.state.set(CellState::Claimed);
        cell.head.refs.set(1);
        cell.head.release.set(Some(release_cell::<R, T, D, E>));
        // Counted after the claim is made, so the slot just taken is among those held. The count
        // walks the table, so a build that keeps no mark does not make it.
        #[cfg(feature = "pool-monitor")]
        {
            let mut high = self.high.get();
            high.note(self.in_use());
            self.high.set(high);
        }
        SlotClaim { cell }
    }
}

/// Why [`SessionSlots::claim_with`] gave no slot. The table is asked first, so a claim that
/// both finds the table full and could not have made its link is [`Full`](Self::Full).
#[derive(Debug, PartialEq, Eq)]
pub enum ClaimRefused<Err> {
    /// The link could not be made into the free slot: no slot was taken and nothing counted.
    Link(Err),
    /// The table had no slot free: it counted the refusal, and the link was not made.
    Full,
}

/// A claimed slot that holds a driver and an entropy source and not yet a
/// session. Dropping it gives the slot back.
pub struct SlotClaim<R: SessionRuntime + 'static, T: TimeSource + 'static, D: 'static, E: 'static> {
    cell: &'static SlotCell<R, T, D, E>,
}

impl<R, T, D, E> SlotClaim<R, T, D, E>
where
    R: SessionRuntime<LinkSink = SlotSink<D>, Driver = D> + 'static,
    T: TimeSource + 'static,
    D: BoxedLinkDriver + 'static,
    E: EntropySource + Send + 'static,
{
    /// The link driver the slot holds.
    pub fn driver(&self) -> &D {
        // SAFETY: a claim holds the slot in the `Claimed` state, so the driver
        // is written, and it is not dropped before the claim's count is.
        unsafe { (*self.cell.driver.get()).assume_init_ref() }
    }

    /// A handle to the driver that holds the slot: what the drive loop's link
    /// keeps, so the driver is there for as long as the loop reads from it.
    pub fn driver_handle(&self) -> SlotDriver<D> {
        // SAFETY: as in `driver`, and the guard holds a count for the life of
        // the reference it hands out.
        let driver: &'static D = unsafe { (*self.cell.driver.get()).assume_init_ref() };
        SlotDriver {
            guard: SlotGuard::retain(HeadAt::of(self.cell)),
            driver: SlotView::of(driver),
        }
    }

    /// Build the session in this slot: the bundle, over this driver, and the slot's peer
    /// tables held to the limits of `params` ([`SessionInitParams::limits`]). Everything the
    /// session holds is in the slot afterwards, and the returned handle is the first count on
    /// it (the claim's own count moves to it).
    ///
    /// The slot's entropy source is handed out beside the handle, once: the one exclusive
    /// reference to it, which the session's handshake binding holds
    /// ([`SessionRuntime::EntropyDraw`]); the bundle
    /// keeps none. The binding holds a count on the slot through its handle, so the slot
    /// outlives the reference.
    ///
    /// The bundle is built in the slot, field by field (`SessionLinkActions::build_in`), and is
    /// never a value on the stack: its two halves are written one field at a time, so the
    /// largest value on the way is one extension chain.
    ///
    /// The parameters are taken as the function that makes them and are made here. A value
    /// handed down by the dial would be copied into the frame of each caller on the way
    /// (the host's `dial`, its `open`, `new_session_in_slot`), 328 bytes each; made here it
    /// is one temporary of this function, gone when it returns.
    ///
    /// Never inlined, for the stack: what this function holds while it builds the bundle is
    /// gone when it returns. Inlined into the dial, it stayed in the dial's frame while the
    /// pump and the engine were built beneath it.
    #[inline(never)]
    pub fn open(
        self,
        params: impl FnOnce() -> SessionInitParams,
        clock: T,
    ) -> (SlotRef<R, T>, &'static mut E)
    where
        R::Settings: SettingsOwned,
    {
        let params = params();
        let cell = self.cell;
        // The peer tables are the slot's and outlive each session in it: every session opened here
        // holds them to its own limits before its peer can write a row. A snapshot of no byte has
        // one value, the build's, which the tables hold from their making, so a build whose every
        // limit is one value hands nothing and borrows nothing here.
        if const { core::mem::size_of::<crate::limits::SessionLimits>() != 0 } {
            cell.peers.borrow_mut().limit_to(&params.limits);
        }
        // SAFETY: the claim holds the slot `Claimed`, so the driver and the
        // entropy source are written. The references made here are `'static`
        // because the slot is, and are valid until the slot is released, which
        // happens only after the last count on it has dropped: the bundle's, and
        // the binding's that holds the entropy reference beside its handle. The
        // claim is opened once, so this is the one exclusive reference made.
        let (driver, entropy): (&'static D, &'static mut E) = unsafe {
            (
                (*cell.driver.get()).assume_init_ref(),
                (*cell.entropy.get()).assume_init_mut(),
            )
        };
        let sink = SlotSink {
            head: HeadAt::of(cell),
            driver: SlotView::of(driver),
            counted: false,
        };
        let placed: &'static SessionLinkActions<R, T> = {
            let at = cell.actions.get().cast::<SessionLinkActions<R, T>>();
            // SAFETY: the slot's bundle cell is unwritten (the state is
            // `Claimed`), and the pointer is valid for the slot's life.
            unsafe {
                SessionLinkActions::<R, T>::build_in(at, sink, params, clock);
                &*at
            }
        };
        cell.state.set(CellState::Open);
        // The claim's count becomes the handle's; the claim must not give it back.
        core::mem::forget(self);
        let handle = SlotRef {
            guard: SlotGuard {
                head: HeadAt::of(cell),
            },
            actions: SlotView::of(placed),
            peers: SlotView::of(&cell.peers),
        };
        (handle, entropy)
    }
}

impl<R: SessionRuntime + 'static, T: TimeSource + 'static, D: 'static, E: 'static> Drop
    for SlotClaim<R, T, D, E>
{
    fn drop(&mut self) {
        HeadAt::of(self.cell).drop_one();
    }
}

/// What a claim on a full table gives back: the values it was handed, so the
/// caller can close what it opened.
pub struct SlotsFull<D, E> {
    /// The driver the caller offered.
    pub driver: D,
    /// The entropy source the caller offered.
    pub entropy: E,
}

/// A handle to the session in a slot: what the drive loop, the FSM's action
/// binding and the application layer each hold, and the runtime's
/// `ActionsHandle`. Cloning counts; the slot is freed when the last one drops.
pub struct SlotRef<R: SessionRuntime + 'static, T: TimeSource + 'static> {
    guard: SlotGuard,
    actions: SlotView<SessionLinkActions<R, T>>,
    peers: SlotView<RefCell<PeerTables>>,
}

impl<R: SessionRuntime + 'static, T: TimeSource + 'static> SlotRef<R, T> {
    /// Where the bundle lies, for a caller that compares two handles.
    pub fn as_ptr(&self) -> *const SessionLinkActions<R, T> {
        self.actions.0.as_ptr().cast_const()
    }

    /// The tables this session's PEER writes, or that are owed to it: its keyexpr
    /// aliases, the declarations it made, its interests, the replies and `Final`s
    /// its queries owe. The slot's own, never another session's, and held to the
    /// limits of the parameters the session was opened with ([`PeerTables::limit_to`]).
    ///
    /// A `RefCell`: the profile drives a session from one cooperative task, so a
    /// borrow is held across no suspension and never contended; a borrow taken
    /// while another is live is the caller's bug and panics, as it would on any
    /// other `RefCell`.
    pub fn peers(&self) -> &RefCell<PeerTables> {
        self.peers.get()
    }
}

impl<R: SessionRuntime + 'static, T: TimeSource + 'static> Clone for SlotRef<R, T> {
    fn clone(&self) -> Self {
        Self {
            guard: self.guard.clone(),
            actions: self.actions,
            peers: self.peers,
        }
    }
}

impl<R: SessionRuntime + 'static, T: TimeSource + 'static> Deref for SlotRef<R, T> {
    type Target = SessionLinkActions<R, T>;

    fn deref(&self) -> &SessionLinkActions<R, T> {
        self.actions.get()
    }
}

/// The runtime's `R::LinkSink` under `session-slot`: the link driver, by
/// reference, where the slot holds it.
///
/// The bundle's own copy holds no count (it lives inside the slot it names), and
/// a clone does: `Clone` is what makes a copy that can leave the bundle, so it
/// is the one that keeps the slot alive for as long as the copy is, and a sink
/// is never a reference to a driver that has gone.
///
/// `D` is the driver's own type, which the profile that holds it in a slot knows: the sink names
/// it so the session's calls through the link are direct.
pub struct SlotSink<D: BoxedLinkDriver + ?Sized + 'static> {
    head: HeadAt,
    driver: SlotView<D>,
    counted: bool,
}

impl<D: BoxedLinkDriver + ?Sized + 'static> SlotSink<D> {
    /// The driver, for as long as this sink is borrowed.
    pub fn driver(&self) -> &D {
        self.driver.get()
    }
}

impl<D: BoxedLinkDriver + ?Sized + 'static> Clone for SlotSink<D> {
    fn clone(&self) -> Self {
        self.head.retain();
        Self {
            head: self.head,
            driver: self.driver,
            counted: true,
        }
    }
}

impl<D: BoxedLinkDriver + ?Sized + 'static> Drop for SlotSink<D> {
    fn drop(&mut self) {
        if self.counted {
            self.head.drop_one();
        }
    }
}

/// A place of fixed size for ONE link driver with no session around it: what a transmit state
/// that sends through a driver of its own holds that driver in on this profile (a multicast
/// group's, whose transmit state is no unicast session's bundle), handing out the sink the
/// runtime's `R::LinkSink` is. The driver is moved in by [`Self::place`] and dropped when the
/// last sink of it goes, after which the place takes another, as a session slot is given back.
#[repr(C)]
pub struct DriverSlot<D: 'static> {
    head: SlotHead,
    taken: Cell<bool>,
    driver: UnsafeCell<MaybeUninit<D>>,
}

// SAFETY: as for a table of session slots (the module's last section): the one task that drives
// the transmit state touches the place, and `Sync` is what a `static` needs of it.
unsafe impl<D: 'static> Sync for DriverSlot<D> {}

impl<D: 'static> DriverSlot<D> {
    /// An empty place, for a `static` or a cell of one: all zero, so it lies in `.bss`.
    pub const fn new() -> Self {
        Self {
            head: SlotHead {
                refs: Cell::new(0),
                release: Cell::new(None),
            },
            taken: Cell::new(false),
            driver: UnsafeCell::new(MaybeUninit::uninit()),
        }
    }

    /// Whether a driver is in the place: placed, and a sink of it still out.
    pub fn holds(&self) -> bool {
        self.taken.get()
    }
}

impl<D: 'static> Default for DriverSlot<D> {
    fn default() -> Self {
        Self::new()
    }
}

impl<D: BoxedLinkDriver + 'static> DriverSlot<D> {
    /// Move `driver` into the place and hand out its first sink, which counts: the driver stays
    /// until the last sink of it goes. `driver` back when the place holds one already.
    pub fn place(&'static self, driver: D) -> Result<SlotSink<D>, D> {
        if self.taken.replace(true) {
            return Err(driver);
        }
        // SAFETY: the place was free, so nothing reaches its driver, which is written once here
        // and reached through the sinks until the last of them releases it.
        let driver: &'static D = unsafe { (*self.driver.get()).write(driver) };
        self.head.release.set(Some(release_driver::<D>));
        self.head.refs.set(1);
        Ok(SlotSink {
            head: HeadAt::of(self),
            driver: SlotView::of(driver),
            counted: true,
        })
    }
}

/// Drop the driver of the place `head` heads and free the place.
///
/// # Safety
///
/// `head` is the head of a `DriverSlot<D>` whose `refs` has reached zero, not released since its
/// driver was placed.
unsafe fn release_driver<D: 'static>(head: HeadAt) {
    // SAFETY: `head` heads a `DriverSlot<D>` (the contract above) and was made from the
    // whole place, which is `'static`.
    let slot = unsafe { head.0.cast::<DriverSlot<D>>().as_ref() };
    // SAFETY: the driver was placed and not dropped, and no sink names it any more.
    unsafe { (*slot.driver.get()).assume_init_drop() };
    slot.head.release.set(None);
    slot.taken.set(false);
}

/// A handle to the driver a slot holds, which keeps the slot: what the drive
/// loop's link holds to read from the socket it shares with the session's send
/// seam.
pub struct SlotDriver<D: 'static> {
    guard: SlotGuard,
    driver: SlotView<D>,
}

impl<D: 'static> Clone for SlotDriver<D> {
    fn clone(&self) -> Self {
        Self {
            guard: self.guard.clone(),
            driver: self.driver,
        }
    }
}

impl<D: 'static> Deref for SlotDriver<D> {
    type Target = D;

    fn deref(&self) -> &D {
        self.driver.get()
    }
}

#[cfg(test)]
mod driver_slot_tests {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::DriverSlot;
    use crate::link::{BoxedLinkDriver, LinkSendOutcome};
    use crate::reliability::Reliability;

    /// How many probes were dropped.
    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    /// A driver that tells apart the one placed and counts its drop.
    struct Probe(u8);

    impl Drop for Probe {
        fn drop(&mut self) {
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

    impl BoxedLinkDriver for Probe {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    static PLACE: DriverSlot<Probe> = DriverSlot::new();

    /// A driver placed is reached through every sink of it, the place refuses a second driver
    /// while a sink lives, and the last sink to go drops the driver and frees the place, which
    /// then takes another. Turned red by a place that drops its driver while a sink still names
    /// it, never drops it, or stays taken after its last sink.
    #[test]
    fn a_driver_lives_until_its_last_sink_and_frees_its_place() {
        let Ok(first) = PLACE.place(Probe(1)) else {
            panic!("a free place takes the driver");
        };
        let again = first.clone();
        match PLACE.place(Probe(2)) {
            Ok(_) => panic!("the place holds one driver"),
            Err(back) => assert_eq!(back.0, 2),
        }
        assert_eq!(
            DROPPED.load(Ordering::Relaxed),
            1,
            "the refused driver alone"
        );
        drop(first);
        assert!(PLACE.holds(), "a sink still names the driver");
        assert_eq!(again.driver().0, 1);
        drop(again);
        assert_eq!(
            DROPPED.load(Ordering::Relaxed),
            2,
            "the last sink dropped it"
        );
        assert!(!PLACE.holds());
        let Ok(next) = PLACE.place(Probe(3)) else {
            panic!("the freed place takes another");
        };
        assert_eq!(next.driver().0, 3);
        drop(next);
        assert_eq!(DROPPED.load(Ordering::Relaxed), 3);
    }
}
