// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `impl SessionRuntime for CoopRuntime<C>` — the session-tier link-sink
//! binding for the MCU profile (Stage 4a precondition).
//!
//! [`wz_session_core::link::SessionRuntime`] extends
//! [`wz_runtime_core::Runtime`] with the per-profile *storage* of the
//! [`wz_session_core::link::BoxedLinkDriver`] write seam, so that
//! `SessionLinkActions<R: SessionRuntime, T>` is made over one `R::LinkSink`
//! and reaches the pure `&dyn BoxedLinkDriver` by resolving its place
//! ([`SessionRuntime::hold_link`]) without a third generic. This module
//! supplies that binding for the lwIP MCU profile, mirroring the AP
//! binding in `wz_runtime_tokio::runtime_impl`.
//!
//! ## Why `Rc`, not `Arc`
//!
//! The AP profile binds `LinkSink = Arc<dyn BoxedLinkDriver + Send +
//! Sync>` because the multi-thread tokio runtime shares the driver
//! across worker threads. The lwIP MCU profile runs a single-task
//! synchronous drive loop (`session_drive`, landing in the follow-up)
//! that shares the same `udp_pcb` between the loop and the driver, so
//! the sink is never sent across threads. It therefore binds
//! `LinkSink = Rc<dyn BoxedLinkDriver>` — `!Send`, no atomic refcount
//! traffic on every clone. This is exactly the binding the pure
//! (no `Send + Sync` supertrait) `BoxedLinkDriver` trait was shaped to
//! allow: baking `Send + Sync` onto the trait would have forced an
//! `unsafe impl Send` on the `!Send` `LwipUdpSocket` driver; keeping it
//! pure lets this profile's `LinkSink` carry only the auto-traits its
//! single-task concurrency model actually needs (see the
//! [`wz_session_core::link::BoxedLinkDriver`] / [`SessionRuntime`] docs).
//!
//! `SessionLinkActions<CoopRuntime<C>, CoopTime<C>>` is consequently
//! `!Send`; that is correct, not a limitation — the bundle lives on the
//! drive loop's stack and is never spawned. `new_generic` wraps it in the
//! profile [`SessionRuntime::ActionsHandle`] — a counted cell handle here
//! (`link_cells::CellRc`), not `Arc` — for shared read access
//! within that one task: the FSM action binding and the drive loop read the
//! same bundle, but never across threads, so an atomic refcount would be
//! pure waste *and* would wall the session off ARMv6-M (`alloc::sync::Arc`
//! needs `target_has_atomic = "ptr"`, absent on Cortex-M0/M0+). The single-task count is exactly what
//! lets the MCU session stack — handshake + reassembly consumer — reach
//! ARMv6-M, the no-alloc M0 session reach the AP `Arc` blocked.

use wz_runtime_core::TimeSource;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::entropy::EntropyUnavailable;
use wz_session_core::entropy::{EntropyHolding, EntropySource};
use wz_session_core::link::{BoxedLinkDriver, LocalHeld, OwnLocked, SessionRuntime};
#[cfg(not(feature = "session-slot"))]
use wz_session_core::link::{HeapRefused, ShareValues};
#[cfg(not(feature = "session-slot"))]
use wz_session_core::placed::PlacedRef;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::session_actions::SessionLinkActions;
#[cfg(feature = "session-slot")]
use wz_session_core::session_slot::{SlotClaim, SlotRef, SlotSink};

#[cfg(not(feature = "session-slot"))]
use crate::link_cells::{CellOwner, CellRc, CountKind, OneTask};
use crate::runtime_impl::CoopRuntime;
#[cfg(not(feature = "session-slot"))]
use crate::session_drive::DynSink;
use crate::sync::LockKind;
use crate::time::{ClockSource, CoopTime};
#[cfg(not(feature = "session-slot"))]
use wz_session_core::row_link::RowPlace;
#[cfg(not(feature = "session-slot"))]
use wz_session_core::runtime_cell::WordCell;

/// What [`SessionRuntime::Shared`] is on the slot profile: a pointer that cannot
/// exist. It has no value, so the claims the seam makes of it (it clones, it reads
/// as the value behind it) hold of nothing and cost nothing.
#[cfg(feature = "session-slot")]
pub enum NoShared<U> {
    #[doc(hidden)]
    Never(core::convert::Infallible, core::marker::PhantomData<U>),
}

#[cfg(feature = "session-slot")]
impl<U> Clone for NoShared<U> {
    fn clone(&self) -> Self {
        match self {
            NoShared::Never(never, _) => match *never {},
        }
    }
}

#[cfg(feature = "session-slot")]
impl<U> core::ops::Deref for NoShared<U> {
    type Target = U;

    fn deref(&self) -> &U {
        match self {
            NoShared::Never(never, _) => match *never {},
        }
    }
}

/// MCU-profile [`SessionRuntime`] binding. The link sink is a
/// `Rc<dyn BoxedLinkDriver>` shared by the single-task drive loop and
/// its synchronous `LwipUdpSocket` driver; `!Send` is the intended
/// shape (see module doc).
// The slot profile has no pointer to share a value behind (its `Shared` has no value): the
// bundle owns its kernel and its link, so the profile shares nothing and does not implement this.
// Nor does a lock kind whose halves lie beside their actions (`PlacedHalves`): their handles are
// made where the halves are written, never of a value.
#[cfg(not(feature = "session-slot"))]
impl<C: ClockSource, D: BoxedLinkDriver + ?Sized + 'static, K: LockKind> ShareValues
    for CoopRuntime<C, D, K>
where
    K::Halves: crate::link_cells::HeapHalves,
{
    fn share<U>(value: U) -> Result<Self::Shared<U>, HeapRefused> {
        <K::Halves as crate::link_cells::HeapHalves>::on_heap(value).ok_or(HeapRefused)
    }
}

impl<C: ClockSource, D: BoxedLinkDriver + ?Sized + 'static, K: LockKind> SessionRuntime
    for CoopRuntime<C, D, K>
{
    // The driver is the runtime's own `D`: the trait object for the profile that picks its link at
    // run time (the default), the driver's own type where the build names it, which makes every
    // call the session makes through the link a direct one.
    type Driver = D;

    // No sink is handed: every link is placed in the row of its one owner (`NoLinkSink`).
    #[cfg(not(feature = "session-slot"))]
    type LinkSink = NoLinkSink;

    // Fixed-memory step S5 — under `session-slot` the sink is a reference to the
    // driver the session's own slot holds (`wz_session_core::session_slot`), not
    // an `Rc` of one: there is nothing to allocate and the slot is what frees it.
    #[cfg(feature = "session-slot")]
    type LinkSink = SlotSink<D>;

    // The halves of a link's actions are held as the lock kind says (`LockKind::Halves`): beside
    // the actions in their cell, reached by a reference that counts nothing, where an engine
    // places each link's actions in a cell of its own; a cell handle on the heap counted as an
    // `Rc` is, and not atomically, where the session shares them as values (`ShareValues::share`).
    #[cfg(not(feature = "session-slot"))]
    type Shared<U> = <K::Halves as crate::link_cells::HalvesForm>::Held<U>;

    // Fixed-memory step S9c -- the slot profile holds no shared pointer: the bundle
    // is one value in its slot, with its kernel and its link as its own fields
    // (`SessionLinkActions::hold_core` / `hold_link` have a slot form that never asks
    // the runtime to share), so there is no value of this type and a build that made
    // one would be asking the profile for an aggregation it has no form of.
    #[cfg(feature = "session-slot")]
    type Shared<U> = NoShared<U>;

    // R2708 (open-debt item 785) — the MCU profile owes its loop NOTHING each
    // iteration, and `()` says so at zero cost: no field, no branch, no future
    // in a profile that has no executor to run one. That is the whole reason
    // the kernel carries this as an associated type rather than as something it
    // could name itself.
    type IterationWork = ();

    // The settings of a link's session are read as its halves are held; a slot's bundle, which has
    // no other owner, keeps its own.
    #[cfg(not(feature = "session-slot"))]
    type Settings = <K::Halves as crate::link_cells::HalvesForm>::Settings;
    #[cfg(feature = "session-slot")]
    type Settings = wz_session_core::session_settings::OwnSettings;

    // Each peer's gates are its row's (`PeerRow`) or, for a pump that keeps no row, the pump's:
    // the kernel keeps none, so no link's gates are kept twice.
    type KernelPeer = ();

    // What the session's holders write without a lock, and what they reach one at a time, are the
    // lock kind's (`LockKind::Flag`, `Word`, `Local`): cells where one task holds them (no atomic
    // instruction, and none of 64 bits that an ARMv6-M or a Cortex-M7 lacks), atomics and a lock of
    // each value where several threads do.
    type Flag = K::Flag;
    type Word = K::Word;
    type Count = K::Count;
    type Local<T>
        = K::Local<T>
    where
        T: Send + 'static;

    fn new_local<T>(value: T) -> Self::Local<T>
    where
        T: Send + 'static,
    {
        K::new_local(value)
    }

    // The cell's own refusal is dropped for the trait's, so the library carries no formatting
    // code for it.
    fn with_local<T, U>(local: &Self::Local<T>, f: impl FnOnce(&mut T) -> U) -> Result<U, LocalHeld>
    where
        T: Send + 'static,
    {
        K::with_local(local, f)
    }

    // A value of a lock of its own is held as the lock kind holds such values
    // (`LockKind::OwnLock`): behind a lock where several threads drive the faces, as the rest of
    // the session's values where one lock of their owner keeps every value to one thread.
    type OwnLock<T>
        = K::OwnLock<T>
    where
        T: OwnLocked;

    fn own_lock<T: OwnLocked>(value: T) -> Self::OwnLock<T> {
        K::own_lock(value)
    }

    fn with_own_lock<T: OwnLocked, U>(lock: &Self::OwnLock<T>, f: impl FnOnce(&mut T) -> U) -> U {
        K::with_own(lock, f)
    }

    // A reference that counts nothing to the actions where their holder keeps them (`CoopActions`),
    // so this runtime has no handle to make of a bundle by value (`WrapsActions` is not its).
    #[cfg(not(feature = "session-slot"))]
    type ActionsHandle<T: TimeSource> = CoopActions<SessionLinkActions<Self, T>>;

    // Fixed-memory step S5 — under `session-slot` the handle is a counted
    // reference to the session in its slot, which the slot table hands out and
    // frees the slot with the last of.
    #[cfg(feature = "session-slot")]
    type ActionsHandle<T: TimeSource> = SlotRef<Self, T>;

    // The session's one entropy source, as each of its links' bindings holds it: counted as what
    // the session's faces share is (`LockKind::SharedCount`).
    #[cfg(not(feature = "session-slot"))]
    type EntropyDraw = SessionEntropy<K::SharedCount>;
    #[cfg(feature = "session-slot")]
    type EntropyDraw = SessionEntropy;

    // The transmit half keeps a handle on the link of its owner's row, which resolves to nothing
    // once the row retired the link (on the fixed-memory profile, on the driver's slot, which
    // always resolves).
    #[cfg(not(feature = "session-slot"))]
    type LinkPlace = RowPlace<D, K::Word>;
    #[cfg(feature = "session-slot")]
    type LinkPlace = SlotSink<D>;

    type LinkHold<'a>
        = &'a D
    where
        Self: 'a;

    // No sink is handed (`NoLinkSink`): the owner of a link places it in its row itself
    // (`SessionLinkActions::build_placed`, `GroupTx::placed`).
    fn place_link(sink: Self::LinkSink) -> Self::LinkPlace {
        #[cfg(not(feature = "session-slot"))]
        {
            match sink {}
        }
        #[cfg(feature = "session-slot")]
        {
            sink
        }
    }

    fn hold_link(place: &Self::LinkPlace) -> Option<Self::LinkHold<'_>> {
        #[cfg(not(feature = "session-slot"))]
        {
            place.resolve()
        }
        #[cfg(feature = "session-slot")]
        {
            Some(place.driver())
        }
    }

    // A cooperative link answers its room at once where a wait for it under the holds a send is
    // made under would stop the read that makes it or another thread's send: the engine that owns
    // the session waits with nothing held, or keeps what it could not send. Where the lock kind
    // says one thread runs one link, nothing runs beside the send, and the link waits in place.
    const LINKS_WAIT_FOR_ROOM: bool = K::LINKS_WAIT_FOR_ROOM;
    const SENDS_END_IN_CALL: bool = K::SENDS_END_IN_CALL;
    const SENDS_UNDER_ONE_HOLD: bool = K::SENDS_UNDER_ONE_HOLD;
    // A cooperative link is written by the calls of its session's engine and keeps no writer.
    const LINKS_HEAR_STAGED: bool = false;
    const KEYS_GO_BESIDE: bool = K::KEYS_GO_BESIDE;
}

/// The sink a cooperative session is never handed as a value ([`SessionRuntime::LinkSink`]): every
/// link a cooperative build holds lies in the row of its holder, its one owner's, and a session or a
/// group's transmit half over it is made over the row's place (`SessionLinkActions::build_placed`,
/// `GroupTx::placed`). The forms of the session core that place a sink themselves do not compile
/// for this runtime, so no link is held by counted handles.
#[cfg(not(feature = "session-slot"))]
#[derive(Debug)]
pub enum NoLinkSink {}

#[cfg(not(feature = "session-slot"))]
impl Clone for NoLinkSink {
    fn clone(&self) -> Self {
        match *self {}
    }
}

/// The cell a link placed in a face's row lies in (its `RowPlace`), held by the face as the cell's
/// one owner, whose references count nothing. Its drop retires the row's gate, while the gate still
/// holds this link, before the owner goes, so no handle on the row resolves to the bytes after; its
/// drop is the one that lets the link go, after every reference the face's parts and its read held
/// went (the pump in `drop_pump`, the wire's facts before the parts' hold of this cell), which a
/// debug build checks at each read of a reference.
#[cfg(not(feature = "session-slot"))]
pub struct FaceLinkCell<D: ?Sized + DynSink, N: CountKind, W: WordCell> {
    place: RowPlace<D, W>,
    cell: CellOwner<D, N>,
}

#[cfg(not(feature = "session-slot"))]
impl<D: ?Sized + DynSink, N: CountKind, W: WordCell> FaceLinkCell<D, N, W> {
    /// The cell `cell`, whose link the row's handle `place` names, kept by the face.
    pub fn new(place: RowPlace<D, W>, cell: CellOwner<D, N>) -> Self {
        Self { place, cell }
    }

    /// The row's handle on the link the cell holds.
    pub fn place(&self) -> RowPlace<D, W> {
        self.place
    }

    /// The link, as its cell holds it.
    pub fn link(&self) -> &D {
        &self.cell
    }
}

#[cfg(not(feature = "session-slot"))]
impl<D: ?Sized + DynSink, N: CountKind, W: WordCell> Drop for FaceLinkCell<D, N, W> {
    fn drop(&mut self) {
        // The gate moves off the link before its cell lets the bytes go; a gate already moved on
        // (the link retired, or the next placed) is left as it is.
        self.place.retire();
    }
}

/// A link's owner with its gate's place on it ([`FaceLinkCell`]), and what keeps the table its gate
/// lies in (`G`) where that table is not one that outlives the hold: a count on a runtime's gate
/// table ([`crate::gates`]) for a link a holder places in a row of its own, or the owner of a held
/// session's actions, whose cell keeps such a count. Either way the gate stays where the owner's
/// retire finds it. Dropped in the order declared: the gate retired and the link let go, then what
/// keeps the table.
#[cfg(not(feature = "session-slot"))]
pub struct GatedHold<D: ?Sized + DynSink, N: CountKind, W: WordCell, G = crate::gates::GatesRef> {
    row: FaceLinkCell<D, N, W>,
    /// Held for its drop alone: it keeps the gate's table until `row`'s retire has found the gate.
    _gate: Option<G>,
}

#[cfg(not(feature = "session-slot"))]
impl<D: ?Sized + DynSink, N: CountKind, W: WordCell, G> GatedHold<D, N, W, G> {
    /// The hold of `row`, with `gate`, what keeps the table its gate lies in, or `None` where
    /// the gate lies in a table that outlives the hold.
    ///
    /// # Safety
    /// `gate`, where given, keeps the gate `row`'s place names where it lies until it is dropped;
    /// where `None`, that gate stays where it lies until the hold is dropped.
    pub unsafe fn new(row: FaceLinkCell<D, N, W>, gate: Option<G>) -> Self {
        Self { row, _gate: gate }
    }

    /// The link, as its owner holds it.
    pub fn link(&self) -> &D {
        self.row.link()
    }
}

/// The handle on a session's actions a cooperative session's parts hold
/// ([`SessionRuntime::ActionsHandle`]): a reference that counts nothing to the actions where their
/// holder keeps them (a face's row, the cell a held session's owner keeps), which
/// outlives every handle and drops the actions once.
///
/// `Clone` and not `Copy`, though it counts nothing: its interface is the trait's, as the slot
/// profile's counted handle has it, so code written once for both profiles clones a handle and
/// lets go of it alike.
#[cfg(not(feature = "session-slot"))]
pub struct CoopActions<T>(PlacedRef<T>);

#[cfg(not(feature = "session-slot"))]
impl<T> CoopActions<T> {
    /// A handle on the actions at `at`: what the transport places in a face's row or a task's cell,
    /// and a held session's owner keeps.
    ///
    /// # Safety
    ///
    /// `at` holds the actions, and their holder keeps them there, and drops them, only once every
    /// handle on them was let go of.
    #[cfg(any(
        all(
            feature = "session-unicast",
            feature = "alloc",
            feature = "reassembly",
            target_has_atomic = "ptr"
        ),
        feature = "held-sessions"
    ))]
    pub(crate) unsafe fn of_place(at: core::ptr::NonNull<T>) -> Self {
        // SAFETY: the caller's.
        Self(unsafe { PlacedRef::of_place(at) })
    }

    /// Where the actions lie: one place for every handle on them.
    #[inline]
    pub fn as_ptr(this: &Self) -> *const T {
        core::ptr::from_ref::<T>(&this.0)
    }
}

#[cfg(not(feature = "session-slot"))]
impl<T> Clone for CoopActions<T> {
    #[inline]
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

#[cfg(not(feature = "session-slot"))]
impl<T> core::ops::Deref for CoopActions<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.0
    }
}

/// The handle to a session, as this profile holds it: a counted handle on the bundle, or
/// under `session-slot` a counted reference to the slot that holds it. The type
/// the drive loop, the FSM's action binding and the application layer each take,
/// written once so the two spellings are one name. `K` is how the runtime locks what it lends the
/// session ([`LockKind`]).
pub type SessionHandle<C, D = dyn BoxedLinkDriver, K = crate::sync::Shared> =
    <CoopRuntime<C, D, K> as SessionRuntime>::ActionsHandle<CoopTime<C>>;

/// The session's runtime's entropy handle, as `CoopRuntime<C, D, K>` holds it
/// ([`SessionRuntime::EntropyDraw`]): what a pump of that runtime is built with.
pub type EntropyOf<C, D = dyn BoxedLinkDriver, K = crate::sync::Shared> =
    <CoopRuntime<C, D, K> as SessionRuntime>::EntropyDraw;

/// A session's entropy source as its handles reach it: a draw answers the source's, or no entropy
/// when the source cannot be drawn from now.
#[cfg(not(feature = "session-slot"))]
pub trait DrawsEntropy {
    /// Fill `buf` from the source.
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable>;
}

/// One task's handles reach the source one draw at a time; a draw that finds the source already
/// drawing (a source that drew again from inside its own draw) is refused as no entropy, the
/// fail-closed answer.
#[cfg(not(feature = "session-slot"))]
impl<S: EntropySource> DrawsEntropy for core::cell::RefCell<S> {
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match self.try_borrow_mut() {
            Ok(mut source) => source.try_fill_bytes(buf),
            Err(_) => Err(EntropyUnavailable),
        }
    }
}

/// Handles of an engine that reaches its sessions under one lock of its own reach the source
/// under that lock, as they reach every value the session's runtime lends
/// ([`OwnerHeld`](crate::sync::OwnerHeld)): every draw is made by the thread that holds it, so
/// none waits for another and no lock of the source's own is taken. A debug build on `std`
/// checks that every draw held that lock (`crate::lockset`).
#[cfg(not(feature = "session-slot"))]
impl<S: EntropySource + Send, O: crate::sync::ConfinedOwner> DrawsEntropy
    for crate::sync::OwnerHeld<S, O>
{
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        self.with(|source| source.try_fill_bytes(buf))
    }
}

/// A source behind a lock of its own, which each draw holds: what the handles of a session whose
/// faces are stepped by several threads at once reach, where it has state of its own
/// ([`SessionEntropy::try_drawn_beside`]). There no
/// one lock is held by every draw: a link draws as its handshake asks, under its face's read slot
/// alone, beside another face's step and the session's own work, so the source is kept to one
/// draw at a time by its own lock rather than by an owner's.
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
impl<S: EntropySource + Send> DrawsEntropy for wz_host_sync::in_place::Mutex<S> {
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        self.lock().try_fill_bytes(buf)
    }
}

/// How the handles on a session's entropy source are counted ([`CountKind`]), and what a handle
/// of that count reaches the source as: one task's ask nothing more of it, handles that cross
/// threads ask it `Send` and `Sync`. What the source is held in is the lock kind's
/// (`LockKind::hold_entropy`), since an engine that keeps the session under its own lock holds
/// the source under it too.
#[cfg(not(feature = "session-slot"))]
pub trait EntropyCount: CountKind {
    /// The source as a handle of this count reaches it.
    type Held: ?Sized + DrawsEntropy + 'static;

    /// Where a handle of this count reaches a source of `S` held in no cell: the address a value
    /// of no bytes lies at, as this count's handles reach a source.
    fn bare<S: EntropyHolding + Send + 'static>() -> core::ptr::NonNull<Self::Held>;
}

#[cfg(not(feature = "session-slot"))]
impl EntropyCount for OneTask {
    type Held = dyn DrawsEntropy;

    fn bare<S: EntropyHolding + Send + 'static>() -> core::ptr::NonNull<Self::Held> {
        core::ptr::NonNull::<Bare<S>>::dangling()
    }
}

#[cfg(all(not(feature = "session-slot"), target_has_atomic = "8"))]
impl EntropyCount for crate::link_cells::Atomic {
    type Held = dyn DrawsEntropy + Send + Sync;

    fn bare<S: EntropyHolding + Send + 'static>() -> core::ptr::NonNull<Self::Held> {
        core::ptr::NonNull::<Bare<S>>::dangling()
    }
}

/// A source of no bytes whose drop does nothing, held in no cell ([`Bare::HOLDS`]): each handle
/// on it names the one value, which lies at any aligned address, and none counts it, since nothing
/// is let go of when the last goes. As zenoh-pico keeps no cell for its source, a session whose
/// platform's source is of this kind lays none out where its draws are one at a time, or where
/// the source draws through a shared reference (`EntropyHolding::SHARED`).
#[cfg(not(feature = "session-slot"))]
struct Bare<S>(core::cell::UnsafeCell<S>);

#[cfg(not(feature = "session-slot"))]
impl<S> Bare<S> {
    /// Whether a source of `S` is held bare: it has no bytes, and its drop does nothing, so it is
    /// kept for good and never let go of.
    const HOLDS: bool = core::mem::size_of::<S>() == 0 && !core::mem::needs_drop::<S>();
}

#[cfg(not(feature = "session-slot"))]
impl<S: EntropyHolding> DrawsEntropy for Bare<S> {
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match S::SHARED {
            // SAFETY: a shared reference to the value, which nothing reaches mutably while a
            // source of a shared draw is held bare.
            Some(draw) => draw.draw(unsafe { &*self.0.get() }, buf),
            // SAFETY: the value has no bytes, so the reference reaches no memory; a source with
            // no shared draw is held bare only by the handles of a session's lock kind, which
            // draw one at a time (the task that holds the session, or a thread under its owner's
            // lock), so no two draws of the value run at once.
            None => unsafe { (*self.0.get()).try_fill_bytes(buf) },
        }
    }
}

// SAFETY: a bare source has no bytes (`Bare::HOLDS`). One with a shared draw is `Sync`, as its
// `SharedDraw` is made only of a `Sync` source, and is drawn through shared references alone;
// one with none is held bare only by a lock kind's handles (`SessionEntropy::try_held_by`,
// `SessionEntropy::placed_by`), whose draws are one at a time: a shared handle shares no
// memory, and a `Send` source is drawn by one thread at a time.
#[cfg(not(feature = "session-slot"))]
unsafe impl<S: Send> Sync for Bare<S> {}

/// A handle on a bare source ([`Bare`]): where its value lies, and how a draw reaches it.
#[cfg(not(feature = "session-slot"))]
struct BareHandle<T: ?Sized>(core::ptr::NonNull<T>);

// Not derived: a derive would ask `T: Clone` of a trait object.
#[cfg(not(feature = "session-slot"))]
impl<T: ?Sized> Clone for BareHandle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

#[cfg(not(feature = "session-slot"))]
impl<T: ?Sized> Copy for BareHandle<T> {}

// SAFETY: the handle names a value of no bytes that is never dropped, reached by shared
// references alone: sent or shared across threads, it reaches the value as a `&T` would, which
// `T: Sync` allows.
#[cfg(not(feature = "session-slot"))]
unsafe impl<T: ?Sized + Sync> Send for BareHandle<T> {}

// SAFETY: as `Send`'s.
#[cfg(not(feature = "session-slot"))]
unsafe impl<T: ?Sized + Sync> Sync for BareHandle<T> {}

/// A source drawn through a shared reference (`EntropyHolding::SHARED`), in a cell with no lock:
/// what handles that draw beside each other hold a source of bytes of this kind in. Made only of
/// such a source ([`Self::new`]).
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
struct DrawnShared<S>(S);

#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
impl<S: EntropyHolding> DrawnShared<S> {
    /// `source` in a cell with no lock where it draws through a shared reference; `source` back
    /// where it does not.
    fn new(source: S) -> Result<Self, S> {
        match S::SHARED {
            Some(_) => Ok(Self(source)),
            None => Err(source),
        }
    }
}

#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
impl<S: EntropyHolding> DrawsEntropy for DrawnShared<S> {
    fn try_draw(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match S::SHARED {
            Some(draw) => draw.draw(&self.0, buf),
            // Not made of such a source (`Self::new`); no entropy is the fail-closed answer.
            None => Err(EntropyUnavailable),
        }
    }
}

// SAFETY: made only of a source with a shared draw (`DrawnShared::new`), whose `SharedDraw` is
// made only of a `Sync` source, and drawn through shared references alone.
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
unsafe impl<S: Send> Sync for DrawnShared<S> {}

/// How a session's handle reaches its source: in a cell it counts, or bare.
#[cfg(not(feature = "session-slot"))]
enum EntropyHandle<N: EntropyCount> {
    Cell(CellRc<N::Held, N>),
    Bare(BareHandle<N::Held>),
}

// A bare handle makes no handle larger than a counted one: each link keeps one.
#[cfg(not(feature = "session-slot"))]
const _: () = assert!(
    core::mem::size_of::<SessionEntropy<OneTask>>()
        == core::mem::size_of::<CellRc<dyn DrawsEntropy, OneTask>>()
);

/// `held`, a source as the session's lock kind holds it, behind the first handle of a count that
/// crosses threads, or the bytes of the cell the heap refused, `held` let go of.
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
pub(crate) fn try_held_across_threads<V: DrawsEntropy + Send + Sync + 'static>(
    held: V,
) -> Result<CellRc<dyn DrawsEntropy + Send + Sync, crate::link_cells::Atomic>, usize> {
    type SourceCell<V> = CellRc<V, crate::link_cells::Atomic>;
    let held = SourceCell::<V>::in_cells_of(&crate::link_cells::HeapCells, held)
        .map_err(|_| SourceCell::<V>::cell_bytes_of())?;
    // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
    Ok(unsafe {
        held.unsize(|value| -> core::ptr::NonNull<dyn DrawsEntropy + Send + Sync> { value })
    })
}

/// `held`, a source as the session's lock kind holds it, behind the first handle of a count that
/// crosses threads, its cell made at `at` ([`CellRc::in_place`]).
///
/// # Safety
/// As [`CellRc::in_place`]'s, for a cell of `V` counted across threads.
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
pub(crate) unsafe fn placed_across_threads<V: DrawsEntropy + Send + Sync + 'static>(
    held: V,
    at: core::ptr::NonNull<u8>,
) -> CellRc<dyn DrawsEntropy + Send + Sync, crate::link_cells::Atomic> {
    // SAFETY: the caller's.
    let held = unsafe { CellRc::<V, crate::link_cells::Atomic>::in_place(at, held) };
    // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
    unsafe { held.unsize(|value| -> core::ptr::NonNull<dyn DrawsEntropy + Send + Sync> { value }) }
}

/// `source` behind the first handle of one task's count, its cell made at `at`
/// ([`CellRc::in_place`]).
///
/// # Safety
/// As [`CellRc::in_place`]'s, for a cell of `source` in a `RefCell` counted for one task.
#[cfg(not(feature = "session-slot"))]
pub(crate) unsafe fn placed_by_one_task<S: EntropySource + 'static>(
    source: S,
    at: core::ptr::NonNull<u8>,
) -> CellRc<dyn DrawsEntropy> {
    // SAFETY: the caller's.
    let held =
        unsafe { CellRc::<core::cell::RefCell<S>>::in_place(at, core::cell::RefCell::new(source)) };
    // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
    unsafe { held.unsize(|value| -> core::ptr::NonNull<dyn DrawsEntropy> { value }) }
}

/// `source` behind the first handle of one task's count, what a source that is not `Send` (a
/// board's) is held by, or the bytes of the cell the heap refused, `source` let go of.
#[cfg(not(feature = "session-slot"))]
pub(crate) fn try_held_by_one_task<S: EntropySource + 'static>(
    source: S,
) -> Result<CellRc<dyn DrawsEntropy>, usize> {
    type SourceCell<S> = CellRc<core::cell::RefCell<S>>;
    let held = SourceCell::<S>::in_cells_of(
        &crate::link_cells::HeapCells,
        core::cell::RefCell::new(source),
    )
    .map_err(|_| SourceCell::<S>::cell_bytes())?;
    // SAFETY: the closure is the unsizing coercion of the pointer it is handed.
    Ok(unsafe { held.unsize(|value| -> core::ptr::NonNull<dyn DrawsEntropy> { value }) })
}

/// What the sessions over a stack of links draw their entropy from: the platform's source, which
/// the platform states once as a type, as it states its clock. An engine over the links knows the
/// source's size from it and lays its place out beside every other place of the session, and is
/// handed a value of it when it opens a session. Composers of stacks draw from the source of the
/// stack they wrap.
pub trait LinksEntropy {
    /// The source, which states how its handles hold it (`EntropyHolding`).
    type Source: EntropyHolding + Send + 'static;
}

/// The source of links that have stated none: a stack made by its builders draws from none until
/// it is told its platform's (`IpLinks::drawing`), and an engine opens no session over it.
pub enum NoEntropy {}

/// The session's one entropy source, as this profile's [`SessionRuntime::EntropyDraw`]: a counted
/// handle on it, cloned to each of the session's links, whose bindings draw every InitAck's cookie
/// nonce and challenges from it. The board supplies its source once, as a TYPE, and a link's
/// bundle keeps none. `N` counts the handles as the session's lock kind counts what its faces
/// share (`LockKind::SharedCount`): one task's need no atomics and take any source
/// ([`Self::try_new`]); a session's lock kind holds a source that is `Send` as it holds the
/// values it lends ([`Self::try_held_by`]).
#[cfg(not(feature = "session-slot"))]
pub struct SessionEntropy<N: EntropyCount = OneTask>(EntropyHandle<N>);

// Not derived: a derive would ask `N: Clone` of a kind of count.
#[cfg(not(feature = "session-slot"))]
impl<N: EntropyCount> Clone for SessionEntropy<N> {
    fn clone(&self) -> Self {
        Self(match &self.0 {
            EntropyHandle::Cell(cell) => EntropyHandle::Cell(cell.clone()),
            EntropyHandle::Bare(bare) => EntropyHandle::Bare(*bare),
        })
    }
}

#[cfg(not(feature = "session-slot"))]
impl SessionEntropy {
    /// The handle on `source`, the session's one source, for a session of one task, or the bytes
    /// of the cell the heap refused, `source` let go of.
    pub fn try_new<E: EntropySource + 'static>(source: E) -> Result<Self, usize> {
        try_held_by_one_task(source).map(|cell| Self(EntropyHandle::Cell(cell)))
    }
}

#[cfg(not(feature = "session-slot"))]
impl<N: EntropyCount> SessionEntropy<N> {
    /// The handle on `source`, the session's one source, held as the lock kind `K` holds what it
    /// lends a session and counted as `K` counts what the session's faces share, or the bytes of
    /// the cell the heap refused, `source` let go of: a heap with no room for the cell is
    /// answered, and does not end the program.
    pub fn try_held_by<K: LockKind<SharedCount = N>>(
        source: impl EntropyHolding + Send + 'static,
    ) -> Result<Self, usize> {
        match Self::bare(source) {
            Ok(bare) => Ok(bare),
            Err(source) => K::hold_entropy(source).map(|cell| Self(EntropyHandle::Cell(cell))),
        }
    }

    /// The handle on `source` held in no cell where it is of the kind held bare ([`Bare::HOLDS`]),
    /// kept for good: its drop does nothing. `source` back where it is not.
    fn bare<S: EntropyHolding + Send + 'static>(source: S) -> Result<Self, S> {
        if Bare::<S>::HOLDS {
            core::mem::forget(source);
            Ok(Self(EntropyHandle::Bare(BareHandle(N::bare::<S>()))))
        } else {
            Err(source)
        }
    }

    /// The handle on `source`, the session's one source, held as the lock kind `K` holds what it
    /// lends a session and counted as `K` counts what the session's faces share, its cell made at
    /// `at`, a place of [`Self::cell_bytes_by`] bytes the session holds: nothing of the heap is
    /// asked, and nothing refuses. A source of no bytes whose drop does nothing has no cell
    /// (`cell_bytes_by` is 0), and `at` is not read.
    ///
    /// # Safety
    /// `at` is aligned to an arena's alignment, and the [`Self::cell_bytes_by`] bytes from it are
    /// valid for reads and writes, used by nothing else, and stay so for as long as any handle on
    /// the source lives.
    pub unsafe fn placed_by<K: LockKind<SharedCount = N>, S: EntropyHolding + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> Self {
        match Self::bare(source) {
            Ok(bare) => bare,
            // SAFETY: the caller's.
            Err(source) => Self(EntropyHandle::Cell(unsafe { K::place_entropy(source, at) })),
        }
    }

    /// The bytes of the cell [`Self::placed_by`] makes of a source of `S` under the lock kind
    /// `K`: what the plan of a session lays out for it, none for a source held bare.
    pub const fn cell_bytes_by<K: LockKind<SharedCount = N>, S: EntropyHolding + Send + 'static>(
    ) -> usize {
        if Bare::<S>::HOLDS {
            0
        } else {
            CellRc::<K::EntropyHeld<S>, N>::cell_bytes_of()
        }
    }
}

/// The handles of a session whose faces several threads step at once.
#[cfg(all(
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
impl SessionEntropy<crate::link_cells::Atomic> {
    /// The handle on `source`, the session's one source, counted across threads, or the bytes of
    /// the cell the heap refused, `source` let go of: what an engine whose reads step faces side
    /// by side holds, since its links draw beside each other and no lock of the session's is held
    /// by every draw. A source that draws through a shared reference (`EntropyHolding::SHARED`)
    /// is held with no lock, and one of no bytes whose drop does nothing in no cell; a source with
    /// state of its own is held behind a lock of its own, which each draw holds.
    pub fn try_drawn_beside(source: impl EntropyHolding + Send + 'static) -> Result<Self, usize> {
        let source = match Self::bare_shared(source) {
            Ok(bare) => return Ok(bare),
            Err(source) => source,
        };
        match DrawnShared::new(source) {
            Ok(shared) => try_held_across_threads(shared),
            Err(source) => try_held_across_threads(wz_host_sync::in_place::Mutex::new(source)),
        }
        .map(|cell| Self(EntropyHandle::Cell(cell)))
    }

    /// [`Self::try_drawn_beside`], its cell made at `at`, a place of
    /// [`Self::drawn_beside_cell_bytes`] bytes the session holds: nothing of the heap is asked,
    /// and nothing refuses. A source held in no cell does not read `at`.
    ///
    /// # Safety
    /// As [`Self::placed_by`]'s, for [`Self::drawn_beside_cell_bytes`] bytes.
    pub unsafe fn placed_drawn_beside<S: EntropyHolding + Send + 'static>(
        source: S,
        at: core::ptr::NonNull<u8>,
    ) -> Self {
        let source = match Self::bare_shared(source) {
            Ok(bare) => return bare,
            Err(source) => source,
        };
        let cell = match DrawnShared::new(source) {
            // SAFETY: the caller's, for the cell `drawn_beside_cell_bytes` sizes for this source.
            Ok(shared) => unsafe { placed_across_threads(shared, at) },
            // SAFETY: as above.
            Err(source) => unsafe {
                placed_across_threads(wz_host_sync::in_place::Mutex::new(source), at)
            },
        };
        Self(EntropyHandle::Cell(cell))
    }

    /// The bytes of the cell [`Self::placed_drawn_beside`] makes of a source of `S`: none for
    /// one held in no cell.
    pub const fn drawn_beside_cell_bytes<S: EntropyHolding + Send + 'static>() -> usize {
        type Cell<V> = CellRc<V, crate::link_cells::Atomic>;
        match (S::SHARED.is_some(), Bare::<S>::HOLDS) {
            (true, true) => 0,
            (true, false) => Cell::<DrawnShared<S>>::cell_bytes_of(),
            (false, _) => Cell::<wz_host_sync::in_place::Mutex<S>>::cell_bytes_of(),
        }
    }

    /// The handle on `source` held in no cell where it draws through a shared reference and is
    /// of the kind held bare: handles that draw beside each other hold no other source bare.
    /// `source` back where it is not.
    fn bare_shared<S: EntropyHolding + Send + 'static>(source: S) -> Result<Self, S> {
        if S::SHARED.is_some() {
            Self::bare(source)
        } else {
            Err(source)
        }
    }
}

#[cfg(not(feature = "session-slot"))]
impl<N: EntropyCount> EntropySource for SessionEntropy<N> {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        match &self.0 {
            EntropyHandle::Cell(cell) => cell.try_draw(buf),
            // SAFETY: the handle names a value of no bytes, which lies at any aligned address and
            // is never dropped (`Bare`).
            EntropyHandle::Bare(bare) => unsafe { bare.0.as_ref() }.try_draw(buf),
        }
    }
}

/// See the counted form. Under `session-slot` the source lies in the session's slot, which hands
/// out its one exclusive reference when it is opened ([`new_session_in_slot`]); nothing is
/// allocated.
#[cfg(feature = "session-slot")]
pub type SessionEntropy = &'static mut dyn EntropySource;

// ───────────────────── compile-time preconditions ─────────────────────
//
// These live in the (non-test) lib body — NOT a `#[cfg(test)]` module —
// so the Layer G cross-compile of `wz-runtime-coop --features
// session-unicast` type-checks them on every MCU target, proving the
// binding holds on bare metal and not merely on the host test build.

/// Stage 4a precondition: `SessionLinkActions<CoopRuntime<C>,
/// CoopTime<C>>` is well-formed — i.e. `CoopRuntime<C>: SessionRuntime`
/// and `CoopTime<C>: TimeSource` both hold, so the runtime-agnostic
/// session action bundle composes on the MCU profile. Naming the type in
/// a reference position forces the struct's declared bounds to be
/// satisfied at compile time. The sync drive loop consumer
/// (`session_drive`) that constructs and drives it lands in the
/// follow-up; this gate is the type-check that unblocks it. Generic over the clock, so a named
/// function rather than a `const`; its leading `_` keeps it out of the dead-code lint.
fn _session_link_actions_composes_on_lwip<C: ClockSource>(
    _actions: &wz_session_core::session_actions::SessionLinkActions<CoopRuntime<C>, CoopTime<C>>,
) {
}

/// Fixed-memory step S5 — the session-bundle construction seam for `session-slot`: the session
/// built in the slot the caller claimed
/// ([`SessionSlots::claim`](wz_session_core::session_slot::SessionSlots::claim)),
/// which already holds the link driver and the board's entropy source by value.
///
/// The slot's entropy source is handed back beside the handle, once: the session's one
/// source, which the pump that builds the session's engine hands its binding. Nothing is
/// allocated.
#[cfg(feature = "session-slot")]
pub fn new_session_in_slot<C, D, E>(
    claim: SlotClaim<CoopRuntime<C, D>, CoopTime<C>, D, E>,
    params: impl FnOnce() -> wz_session_core::session_init_params::SessionInitParams,
    clock: CoopTime<C>,
) -> (SlotRef<CoopRuntime<C, D>, CoopTime<C>>, SessionEntropy)
where
    C: ClockSource + 'static,
    D: BoxedLinkDriver + 'static,
    E: EntropySource + Send + 'static,
{
    let (actions, entropy) = claim.open(params, clock);
    let entropy: SessionEntropy = entropy;
    (actions, entropy)
}

/// LinkSink fixity. Mirrors the AP-side
/// link-sink bounds assert in `wz_runtime_tokio::runtime_impl`,
/// but pins the *opposite* auto-trait shape: the MCU sink is `Clone`
/// (the shared-by-refcount contract every profile satisfies) and is
/// deliberately NOT asserted `Send + Sync` — re-binding it to an `Arc`
/// "to make it Send" would silently reintroduce atomic refcount traffic
/// the single-task profile does not need. A regression that re-adds a
/// `Send + Sync` supertrait onto `BoxedLinkDriver` (which would force an
/// `unsafe impl Send` on the `!Send` `LwipUdpSocket` driver) surfaces at
/// the driver impl, not here. Generic over the clock, as the composition check above is.
fn _lwip_session_runtime_link_sink_is_clone<C: ClockSource>() {
    fn _assert_clone<T: Clone>() {}
    _assert_clone::<<CoopRuntime<C> as SessionRuntime>::LinkSink>();
}

#[cfg(all(test, feature = "held-sessions", not(feature = "session-slot")))]
mod cookie_nonce_draw_tests {
    use super::*;
    use alloc::vec;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
    // R2371 — the driver-outcome type is named only by this module's test
    // double, so the import lives HERE: at module level it is unused in the
    // non-test build, which `-D unused-imports` refuses.
    use wz_session_core::link::LinkSendOutcome;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::session_init_params::SessionInitParams;
    use wz_session_core::signing_key::SigningKey;

    /// The seam needs a link sink, and nothing about the draw touches it.
    struct NullDriver;

    impl BoxedLinkDriver for NullDriver {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// A frozen clock, so the bundle composes without a board.
    #[derive(Clone, Copy)]
    struct StoppedClock;

    impl ClockSource for StoppedClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    /// A board-shaped source: distinct bytes on every call, which is the
    /// property a real TRNG has and the fixture constant does not.
    struct Counting(u8);

    impl EntropySource for Counting {
        fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            for slot in buf.iter_mut() {
                *slot = self.0;
                self.0 = self.0.wrapping_add(1);
            }
            Ok(())
        }
    }

    impl wz_session_core::entropy::EntropyHolding for Counting {}

    /// A board whose TRNG is not ready — the fail-closed half.
    struct Dry;

    impl EntropySource for Dry {
        fn try_fill_bytes(&mut self, _buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
            Err(EntropyUnavailable)
        }
    }

    fn params() -> SessionInitParams {
        SessionInitParams {
            whatami: wz_session_core::WhatAmI::Peer,
            zid: [0x0A, 0x0B, 0x0C, 0x0D].into(),
            seq_num_res: wz_session_core::policy::SnResolution::Bits32,
            req_id_res: 2,
            batch_size: 1024,
            lease_ms: 10_000,
            keep_alive: wz_session_core::session_init_params::KeepAliveConf::PICO,
            initial_sn: 0,
            cookie: wz_session_core::session_init_params::cookie_bytes([0u8; 16]),
            tx_queue: wz_session_core::session_init_params::TxQueueConf::of_snapshot(
                &wz_session_core::policy::SessionPolicy::defaults(),
                &wz_session_core::limits::SessionLimits::BUILD,
            ),
            link_rx: wz_session_core::session_init_params::LinkRxConf::default(),
            policy: wz_session_core::policy::SessionPolicy::defaults(),
            limits: wz_session_core::limits::SessionLimits::BUILD,
            cookie_signing_key: SigningKey::new(vec![7u8; 32])
                .expect(">=32-byte key")
                .into(),
            region: None,
        }
    }

    /// A session's actions over a driver its hold owns, and the hold, which the test keeps for as
    /// long as it reads the actions.
    fn build(
    ) -> crate::owned_session::HeldParts<StoppedClock, dyn BoxedLinkDriver, crate::sync::Shared>
    {
        let runtime = CoopRuntime::try_new(StoppedClock).expect("the heap has room");
        let clock = CoopTime::new(&runtime);
        let whole = CellRc::try_boxed(NullDriver).expect("the heap has room");
        let Ok(owner) = crate::link_cells::CellOwner::of_only(whole) else {
            panic!("a cell made just now has one handle");
        };
        crate::owned_session::held_actions(
            <NullDriver as DynSink>::owner_into_dyn_sink(owner),
            params(),
            clock,
        )
        .expect("the heap has room")
    }

    /// A heap with no room for a shared value's cell refuses it, and the value is let go of: the
    /// open that asked is refused and the program goes on. Turned red by `ShareValues::share`
    /// making its cell with a maker that ends the program on a refused heap, or answering a
    /// handle past the refusal.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_value_the_heap_has_no_room_for_is_refused() {
        type Rt = CoopRuntime<StoppedClock>;
        let shared = crate::table_tests::refused(|| <Rt as ShareValues>::share(7u32).err());
        assert_eq!(shared, Some(HeapRefused));
        assert!(
            <Rt as ShareValues>::share(7u32).is_ok(),
            "a heap with room makes the cell"
        );
    }

    /// A cooperative link answers its room at once, so a session over one asks it for room once
    /// where its owner names no way, and where the owner names the way that waits: what finds no
    /// room is handed back to the owner unsent, and no congestion is settled as an expiry of a
    /// wait nobody made. A way the owner names otherwise is asked as named. Turned red by this
    /// profile left saying its links wait (`SessionRuntime::LINKS_WAIT_FOR_ROOM`), or by a session
    /// that asks as one that waits where the owner named no way.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_session_over_a_link_that_cannot_wait_asks_it_for_room_once() {
        use wz_session_core::session_actions::RoomAsk;
        let (actions, _hold, _key) = build();
        assert_eq!(actions.room_ask(), RoomAsk::Tries, "no way named");
        assert_eq!(actions.set_room_ask(RoomAsk::Spent), RoomAsk::Tries);
        assert_eq!(actions.room_ask(), RoomAsk::Spent, "the way named");
        assert_eq!(actions.set_room_ask(RoomAsk::Waits), RoomAsk::Spent);
        assert_eq!(
            actions.room_ask(),
            RoomAsk::Tries,
            "a link that cannot wait is never asked to"
        );
    }

    /// A cooperative session's links wait for room in place exactly where its lock kind says one
    /// thread runs one link, through the kinds that place its links' parts; a kind that says
    /// nothing of its engine's threads keeps them answering at once. Turned red by a runtime that
    /// answers its own constant rather than its kind's, or by a placing kind that forgets the kind
    /// it wraps.
    #[test]
    fn a_session_waits_on_its_link_where_its_kind_runs_one_link() {
        enum OneLink {}
        // SAFETY: nothing of this owner is made or reached: its kind is only named.
        unsafe impl crate::sync::ConfinedOwner for OneLink {
            const LINKS_WAIT_FOR_ROOM: bool = true;
            const SENDS_END_IN_CALL: bool = true;
            const KEYS_GO_BESIDE: bool = false;
            type PlaceLock = wz_host_sync::Flag;
            type Holders = crate::sync::HeldByOneTask;
        }
        enum Unsaid {}
        // SAFETY: as `OneLink`.
        unsafe impl crate::sync::ConfinedOwner for Unsaid {
            type PlaceLock = wz_host_sync::Flag;
            type Holders = crate::sync::HeldByOneTask;
        }
        type Of<K> = CoopRuntime<StoppedClock, crate::runtime_impl::DefaultDriver, K>;
        type OneLinkKind = crate::sync::Confined<OneLink>;
        type Lent = crate::sync::LinksLent<OneLinkKind>;
        assert_eq!(
            [
                <Of<OneLinkKind> as SessionRuntime>::LINKS_WAIT_FOR_ROOM,
                <Of<Lent> as SessionRuntime>::LINKS_WAIT_FOR_ROOM,
                <Of<crate::sync::Confined<Unsaid>> as SessionRuntime>::LINKS_WAIT_FOR_ROOM,
                <Of<crate::sync::Shared> as SessionRuntime>::LINKS_WAIT_FOR_ROOM,
            ],
            [true, true, false, false],
            "one link's kind waits, its parts lent or not; an unsaid kind and the shared one do not"
        );
        assert_eq!(
            [
                <Of<OneLinkKind> as SessionRuntime>::SENDS_END_IN_CALL,
                <Of<Lent> as SessionRuntime>::SENDS_END_IN_CALL,
                <Of<crate::sync::Confined<Unsaid>> as SessionRuntime>::SENDS_END_IN_CALL,
                <Of<crate::sync::Shared> as SessionRuntime>::SENDS_END_IN_CALL,
            ],
            [true, true, false, false],
            "each kind answers whether its sends end in their call as it was told"
        );
        assert_eq!(
            [
                <Of<OneLinkKind> as SessionRuntime>::SENDS_UNDER_ONE_HOLD,
                <Of<Lent> as SessionRuntime>::SENDS_UNDER_ONE_HOLD,
                <Of<crate::sync::Confined<Unsaid>> as SessionRuntime>::SENDS_UNDER_ONE_HOLD,
                <Of<crate::sync::Shared> as SessionRuntime>::SENDS_UNDER_ONE_HOLD,
            ],
            [true, true, true, false],
            "a kind whose values have no lock of their own sends under its engine's one hold"
        );
        assert!(
            !<Of<crate::sync::Shared> as SessionRuntime>::LINKS_HEAR_STAGED,
            "no cooperative link keeps a writer to tell of a frame left open"
        );
        assert_eq!(
            [
                <Of<OneLinkKind> as SessionRuntime>::KEYS_GO_BESIDE,
                <Of<Lent> as SessionRuntime>::KEYS_GO_BESIDE,
                <Of<crate::sync::Confined<Unsaid>> as SessionRuntime>::KEYS_GO_BESIDE,
                <Of<crate::sync::Shared> as SessionRuntime>::KEYS_GO_BESIDE,
            ],
            [false, false, true, true],
            "each kind answers whether its senders are handed a key's message as it was told"
        );
    }

    /// The bundle is one link's and keeps no source, so it holds no nonce until a handshake's
    /// binding draws one from the session's source.
    #[test]
    fn a_bundle_holds_no_nonce_until_its_binding_draws_one() {
        let (actions, _hold, _key) = build();
        assert_eq!(actions.cookie_nonce(), None, "no source, no nonce");
        assert!(actions.draw_cookie_nonce(
            &mut SessionEntropy::try_new(Counting(0)).expect("the heap has room")
        ));
        assert!(actions.cookie_nonce().is_some());
    }

    /// R2763 — the acceptor re-draws per handshake: two draws on one bundle are two nonces.
    #[test]
    fn two_draws_on_one_bundle_take_two_nonces() {
        let (actions, _hold, _key) = build();
        let mut entropy = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        assert!(
            actions.draw_cookie_nonce(&mut entropy),
            "a live source must draw"
        );
        let first = actions.cookie_nonce();
        assert!(actions.draw_cookie_nonce(&mut entropy));
        assert_ne!(
            first,
            actions.cookie_nonce(),
            "a second handshake on one bundle must not reuse the first's nonce",
        );
    }

    /// The handle draws the source's own bytes, in the port's byte order: a handle that hashed
    /// or truncated the draw would pass the assertions above.
    #[test]
    fn the_drawn_nonce_is_the_sources_own_value() {
        let mut probe = Counting(0);
        let expected = probe.try_next_u64().unwrap();
        let (actions, _hold, _key) = build();
        assert!(actions.draw_cookie_nonce(
            &mut SessionEntropy::try_new(Counting(0)).expect("the heap has room")
        ));
        assert_eq!(actions.cookie_nonce(), Some(expected));
    }

    /// One source serves every link of a session: two links' bindings hold handles on it and
    /// draw from its one stream, so their nonces are its consecutive values.
    #[test]
    fn the_links_of_a_session_draw_from_its_one_source() {
        let mut probe = Counting(0);
        let (first, second) = (probe.try_next_u64().unwrap(), probe.try_next_u64().unwrap());
        let session = SessionEntropy::try_new(Counting(0)).expect("the heap has room");
        let ((a, _a_hold, _a_key), (b, _b_hold, _b_key)) = (build(), build());
        assert!(a.draw_cookie_nonce(&mut session.clone()));
        assert!(b.draw_cookie_nonce(&mut session.clone()));
        assert_eq!(
            (a.cookie_nonce(), b.cookie_nonce()),
            (Some(first), Some(second))
        );
    }

    /// A source whose cell the heap has no room for is no handle, and with room it is the handle
    /// a session draws from. Turned red by `try_held_by` made over a cell the heap cannot refuse,
    /// which ends the process on the refusal.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_source_the_heap_has_no_room_for_is_no_handle() {
        let refused = crate::table_tests::refused(|| {
            SessionEntropy::<OneTask>::try_held_by::<crate::sync::Shared>(Counting(0))
        });
        assert!(refused.is_err());
        let mut probe = Counting(0);
        let expected = probe.try_next_u64().unwrap();
        let (actions, _hold, _key) = build();
        let mut entropy =
            SessionEntropy::<OneTask>::try_held_by::<crate::sync::Shared>(Counting(0))
                .expect("room for the cell");
        assert!(actions.draw_cookie_nonce(&mut entropy));
        assert_eq!(actions.cookie_nonce(), Some(expected));
    }

    /// A source placed in a place its session holds is drawn from by every handle on it, all
    /// from its one stream, with no heap asked even when the heap refuses, and is let go of once,
    /// by the last handle. Turned red by `placed_by` asking the heap for its cell (the refusing
    /// heap would refuse it), by a cell made outside the place, or by a source dropped by a handle
    /// that is not the last.
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_source_placed_in_a_sessions_place_asks_no_heap_and_is_let_go_of_once() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// How many times the placed source below was let go of.
        static DROPS: AtomicUsize = AtomicUsize::new(0);

        /// [`Counting`], counting its drops.
        struct Kept(Counting);

        impl EntropySource for Kept {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                self.0.try_fill_bytes(buf)
            }
        }

        impl wz_session_core::entropy::EntropyHolding for Kept {}

        impl Drop for Kept {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }

        #[repr(C, align(16))]
        struct Place([u8; 128]);
        let bytes = SessionEntropy::<OneTask>::cell_bytes_by::<crate::sync::Shared, Kept>();
        assert!(
            bytes <= core::mem::size_of::<Place>(),
            "CONTROL: the place holds the cell"
        );
        let mut place = Place([0; 128]);
        let at = core::ptr::NonNull::from(&mut place).cast::<u8>();
        let mut probe = Counting(0);
        let (first, second) = (probe.try_next_u64().unwrap(), probe.try_next_u64().unwrap());
        let mut here = crate::table_tests::refused(|| {
            // SAFETY: the place is aligned to sixteen, holds the cell's bytes, is used by nothing
            // else and outlives every handle made on it below.
            unsafe {
                SessionEntropy::<OneTask>::placed_by::<crate::sync::Shared, _>(
                    Kept(Counting(0)),
                    at,
                )
            }
        });
        let mut there = here.clone();
        assert_eq!(
            there.try_next_u64().ok(),
            Some(first),
            "a clone draws the first value"
        );
        assert_eq!(
            here.try_next_u64().ok(),
            Some(second),
            "and the handle it came of the next"
        );
        drop(there);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            0,
            "a handle left keeps the source"
        );
        drop(here);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            1,
            "the last handle lets it go, once"
        );
    }

    /// A source of no bytes whose drop does nothing lies in no cell: its handles ask no heap even
    /// when the heap refuses, a place laid out for it is neither asked for nor written, and each
    /// handle draws from it. One whose drop does something keeps its cell, which its last handle
    /// lets it go from. Turned red by a cell made for a source of no bytes (`cell_bytes_by` above
    /// 0, a refused heap refusing it, the place written), or by a source whose drop does something
    /// held bare (its drop would never run).
    #[cfg(all(feature = "alloc", not(feature = "session-slot")))]
    #[test]
    fn a_source_of_no_bytes_lies_in_no_cell() {
        use core::sync::atomic::{AtomicUsize, Ordering};

        /// The draws of the sources below.
        static DRAWS: AtomicUsize = AtomicUsize::new(0);
        /// How many times a source below was let go of.
        static DROPS: AtomicUsize = AtomicUsize::new(0);

        /// A source of no bytes whose drop does nothing, as a host's or a board's.
        struct Steady;

        impl EntropySource for Steady {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                DRAWS.fetch_add(1, Ordering::Relaxed);
                buf.fill(0x5a);
                Ok(())
            }
        }

        impl wz_session_core::entropy::EntropyHolding for Steady {}

        /// A source of no bytes whose drop does something.
        struct Noted;

        impl EntropySource for Noted {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                buf.fill(0xa5);
                Ok(())
            }
        }

        impl wz_session_core::entropy::EntropyHolding for Noted {}

        impl Drop for Noted {
            fn drop(&mut self) {
                DROPS.fetch_add(1, Ordering::Relaxed);
            }
        }

        type Shared = crate::sync::Shared;
        assert_eq!(
            SessionEntropy::<OneTask>::cell_bytes_by::<Shared, Steady>(),
            0
        );
        assert!(
            SessionEntropy::<OneTask>::cell_bytes_by::<Shared, Noted>() > 0,
            "CONTROL: a source whose drop does something has a cell"
        );

        let held = crate::table_tests::refused(|| {
            SessionEntropy::<OneTask>::try_held_by::<Shared>(Steady)
        });
        let Ok(mut held) = held else {
            panic!("a refused heap is not asked for a source of no bytes");
        };
        #[repr(C, align(16))]
        struct Place([u8; 64]);
        let mut place = Place([0xee; 64]);
        let at = core::ptr::NonNull::from(&mut place).cast::<u8>();
        // SAFETY: the place is aligned to sixteen, used by nothing else and outlives the handles
        // below; the source of no bytes reads none of it.
        let mut placed = unsafe { SessionEntropy::<OneTask>::placed_by::<Shared, _>(Steady, at) };
        let mut copy = placed.clone();
        let mut drawn = [0u8; 4];
        assert!(held.try_fill_bytes(&mut drawn).is_ok());
        assert!(placed.try_fill_bytes(&mut drawn).is_ok());
        assert!(copy.try_fill_bytes(&mut drawn).is_ok());
        assert_eq!((drawn, DRAWS.load(Ordering::Relaxed)), ([0x5a; 4], 3));
        drop((held, placed, copy));
        assert_eq!(place.0, [0xee; 64], "the place is not written");

        let noted = SessionEntropy::<OneTask>::try_held_by::<Shared>(Noted).expect("room");
        let other = noted.clone();
        drop(noted);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            0,
            "CONTROL: a handle left keeps it"
        );
        drop(other);
        assert_eq!(
            DROPS.load(Ordering::Relaxed),
            1,
            "CONTROL: the last handle lets it go"
        );
    }

    #[test]
    fn a_dry_source_leaves_the_slot_fail_closed() {
        // Not "no binding" but "admit no OpenSyn". A fallback to a constant
        // here would be indistinguishable from a working binding.
        let (actions, _hold, _key) = build();
        assert!(!actions
            .draw_cookie_nonce(&mut SessionEntropy::try_new(Dry).expect("the heap has room")));
        assert_eq!(
            actions.cookie_nonce(),
            None,
            "an entropy failure must leave the acceptor refusing, never guessing",
        );
    }

    /// R2763 — a source that WORKED and then stops must not leave the previous handshake's
    /// nonce standing, because that is the binding the refresh exists to replace.
    #[test]
    fn a_source_that_dries_up_clears_the_nonce_it_had_drawn() {
        /// Live for the first draw, dry for every draw after it.
        struct DriesUp(bool);

        impl EntropySource for DriesUp {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                if self.0 {
                    self.0 = false;
                    buf.fill(0x5A);
                    Ok(())
                } else {
                    Err(EntropyUnavailable)
                }
            }
        }

        let (actions, _hold, _key) = build();
        let mut entropy = SessionEntropy::try_new(DriesUp(true)).expect("the heap has room");
        assert!(
            actions.draw_cookie_nonce(&mut entropy),
            "the first draw lands"
        );
        assert!(
            !actions.draw_cookie_nonce(&mut entropy),
            "the second draw must fail"
        );
        assert_eq!(
            actions.cookie_nonce(),
            None,
            "a failed refresh must CLEAR, never leave the previous handshake's \
             nonce in place for this one to re-mint",
        );
    }

    /// A source drawn from on several threads, on the model checker's.
    #[cfg(feature = "model")]
    mod searches {
        extern crate std;

        use super::*;
        #[cfg(all(debug_assertions, feature = "std"))]
        use std::panic::{catch_unwind, AssertUnwindSafe};
        use wz_host_sync::model::{check, scope};

        /// The owner of the sessions the tests below draw entropy for: several threads, each holding
        /// the test's lock, or one after another, each joined before the next draws.
        enum UnderTestLock {}

        // SAFETY: every draw of these tests is made by one thread at a time: under the test's lock, or
        // on threads that run one after another, each joined before the next starts.
        unsafe impl crate::sync::ConfinedOwner for UnderTestLock {
            type PlaceLock = wz_host_sync::HostLock;
            type Holders = crate::sync::HeldByThreads;
        }

        /// Handles on a source counted across threads draw from it on any thread that holds the
        /// session's lock, all from its one stream: a draw on another thread and one here take its
        /// consecutive values.
        #[test]
        fn an_entropy_handle_counted_across_threads_draws_under_the_sessions_lock() {
            check(|| {
                use crate::sync::{Confined, HoldRank, RankHeld};

                let mut probe = Counting(0);
                let (first, second) =
                    (probe.try_next_u64().unwrap(), probe.try_next_u64().unwrap());
                let lock = wz_host_sync::Mutex::new(());
                let mut here = SessionEntropy::<crate::link_cells::Atomic>::try_held_by::<
                    Confined<UnderTestLock>,
                >(Counting(0))
                .expect("room for the cell");
                let mut there = here.clone();
                let theirs = &lock;
                let drawn = scope(|threads| {
                    threads
                        .spawn(move || {
                            let _held = theirs.lock();
                            let _rank = RankHeld::tried(HoldRank::Session).naming(theirs);
                            there.try_next_u64().is_ok_and(|n| n == first)
                        })
                        .join()
                });
                assert!(drawn, "the other thread's draw is the source's first value");
                let _held = lock.lock();
                let _rank = RankHeld::tried(HoldRank::Session).naming(&lock);
                assert_eq!(here.try_next_u64().ok(), Some(second));
            });
        }

        /// A source counted across threads is held as the owner holds the values it lends, under the
        /// owner's lock and with no lock of its own: a debug build on `std` fails a draw a second
        /// thread makes holding no lock. Turned red by a source held behind a lock of its own (the
        /// second draw would pass), and by one held where the check does not look.
        #[cfg(all(
            any(unix, windows),
            target_has_atomic = "8",
            target_has_atomic = "64",
            debug_assertions,
            feature = "std"
        ))]
        #[test]
        fn an_entropy_source_of_threads_has_no_lock_of_its_own() {
            check(|| {
                let mut here = SessionEntropy::<crate::link_cells::Atomic>::try_held_by::<
                    crate::sync::Confined<UnderTestLock>,
                >(Counting(0))
                .expect("room for the cell");
                let mut there = here.clone();
                assert!(here.try_next_u64().is_ok(), "CONTROL: one thread draws");
                let second = scope(|threads| {
                    threads
                        .spawn(move || {
                            catch_unwind(AssertUnwindSafe(|| there.try_next_u64().is_ok()))
                        })
                        .join()
                });
                assert!(
                    second.is_err(),
                    "a second thread's draw under no lock is failed by the lockset check"
                );
            });
        }

        /// A source behind a lock of its own is drawn by a second thread that holds no lock, and both
        /// threads draw from its one stream: the other thread's draw takes the first value and this
        /// one's the second. CONTROL: the same draw on a source held as the threads' owner holds it is
        /// failed (`an_entropy_source_of_threads_has_no_lock_of_its_own`). Turned red by
        /// `SessionEntropy::try_drawn_beside` holding the source as an owner's value, whose lockset check
        /// fails the second thread's draw.
        #[test]
        fn a_source_with_a_lock_of_its_own_is_drawn_by_threads_holding_none() {
            check(|| {
                let mut probe = Counting(0);
                let (first, second) =
                    (probe.try_next_u64().unwrap(), probe.try_next_u64().unwrap());
                let mut here =
                    SessionEntropy::<crate::link_cells::Atomic>::try_drawn_beside(Counting(0))
                        .expect("room for the cell");
                let mut there = here.clone();
                let drawn =
                    scope(|threads| threads.spawn(move || there.try_next_u64().ok()).join());
                assert_eq!(
                    drawn,
                    Some(first),
                    "the other thread's draw is the first value"
                );
                assert_eq!(here.try_next_u64().ok(), Some(second));
            });
        }
    }
}

/// Handles on one source drawn from two host threads at once: whether the draws meet with no lock
/// between them is the subject, which one thread stepping both sides cannot show.
#[cfg(all(
    test,
    feature = "held-sessions",
    not(feature = "session-slot"),
    any(unix, windows),
    target_has_atomic = "8",
    target_has_atomic = "64"
))]
mod drawn_beside_host_tests {
    use super::*;
    use wz_session_core::entropy::{EntropySource, EntropyUnavailable};

    /// Handles that draw beside each other (`try_drawn_beside`, `placed_drawn_beside`) hold a
    /// source by what it states (`EntropyHolding::SHARED`): one drawn through a shared reference
    /// takes no lock, in no cell where it has no bytes (no heap asked even when the heap refuses,
    /// its place not written) and in a cell of no lock where it has bytes, and two threads draw it
    /// at once; one with state of its own keeps a lock of its own even with no bytes, so a refused
    /// heap refuses it. Turned red by a lock or a cell for the first kind
    /// (`drawn_beside_cell_bytes`, `bare_shared`, `DrawnShared::new`), or by the second held
    /// with no lock.
    #[test]
    fn a_source_drawn_through_a_shared_reference_takes_no_lock_beside_others() {
        extern crate std;

        use core::sync::atomic::{AtomicUsize, Ordering};
        use wz_session_core::entropy::SharedDraw;

        type Beside = SessionEntropy<crate::link_cells::Atomic>;
        type Cell<V> = CellRc<V, crate::link_cells::Atomic>;

        /// The draws of `Kernel`.
        static DRAWS: AtomicUsize = AtomicUsize::new(0);

        /// A source of no bytes that keeps no state of the caller's, as a host kernel's.
        struct Kernel;

        impl Kernel {
            fn fill(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                DRAWS.fetch_add(1, Ordering::Relaxed);
                buf.fill(0x6b);
                Ok(())
            }
        }

        impl EntropySource for Kernel {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                self.fill(buf)
            }
        }

        impl EntropyHolding for Kernel {
            const SHARED: Option<SharedDraw<Self>> = Some(SharedDraw::new(Self::fill));
        }

        /// A source of bytes drawn through a shared reference.
        struct Device(u8);

        impl Device {
            fn fill(&self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                buf.fill(self.0);
                Ok(())
            }
        }

        impl EntropySource for Device {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                self.fill(buf)
            }
        }

        impl EntropyHolding for Device {
            const SHARED: Option<SharedDraw<Self>> = Some(SharedDraw::new(Self::fill));
        }

        /// A source of no bytes with state of its own, which states no shared draw.
        struct Register;

        impl EntropySource for Register {
            fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
                buf.fill(0x52);
                Ok(())
            }
        }

        impl EntropyHolding for Register {}

        /// Draw four bytes on another thread and here, at once where the source allows it.
        fn drawn_by_two(mut here: Beside) -> ([u8; 4], [u8; 4]) {
            let mut there = here.clone();
            std::thread::scope(|threads| {
                let theirs = threads.spawn(move || {
                    let mut buf = [0u8; 4];
                    there.try_fill_bytes(&mut buf).map(|()| buf)
                });
                let mut buf = [0u8; 4];
                let ours = here.try_fill_bytes(&mut buf).map(|()| buf);
                (
                    theirs.join().expect("the other draw").expect("drawn"),
                    ours.expect("drawn"),
                )
            })
        }

        assert_eq!(
            (
                Beside::drawn_beside_cell_bytes::<Kernel>(),
                Beside::drawn_beside_cell_bytes::<Device>(),
                Beside::drawn_beside_cell_bytes::<Register>(),
            ),
            (
                0,
                Cell::<DrawnShared<Device>>::cell_bytes_of(),
                Cell::<wz_host_sync::in_place::Mutex<Register>>::cell_bytes_of(),
            )
        );
        assert!(
            core::mem::size_of::<DrawnShared<Device>>()
                < core::mem::size_of::<wz_host_sync::in_place::Mutex<Device>>(),
            "CONTROL: a lock has bytes of its own"
        );

        let held = crate::table_tests::refused(|| Beside::try_drawn_beside(Kernel));
        let held = held.unwrap_or_else(|_| panic!("a refused heap is not asked for it"));
        assert_eq!(drawn_by_two(held), ([0x6b; 4], [0x6b; 4]));
        assert!(DRAWS.load(Ordering::Relaxed) >= 2);

        #[repr(C, align(16))]
        struct Place([u8; 128]);
        let mut place = Place([0xee; 128]);
        let at = core::ptr::NonNull::from(&mut place).cast::<u8>();
        // SAFETY: the place is aligned to sixteen, of more bytes than either cell below, used by
        // nothing else, and outlives every handle on the sources placed in it.
        let kernel = unsafe { Beside::placed_drawn_beside(Kernel, at) };
        assert_eq!(drawn_by_two(kernel), ([0x6b; 4], [0x6b; 4]));
        assert_eq!(
            place.0, [0xee; 128],
            "a source in no cell does not write its place"
        );
        let at = core::ptr::NonNull::from(&mut place).cast::<u8>();
        // SAFETY: as above; the handle on `Kernel` reached no byte of the place.
        let device = unsafe { Beside::placed_drawn_beside(Device(0x44), at) };
        assert_eq!(drawn_by_two(device), ([0x44; 4], [0x44; 4]));

        let register = crate::table_tests::refused(|| Beside::try_drawn_beside(Register));
        assert!(
            register.is_err(),
            "a source with state of its own keeps its lock's cell, which a refused heap refuses"
        );
        let register = Beside::try_drawn_beside(Register).expect("room");
        assert_eq!(drawn_by_two(register), ([0x52; 4], [0x52; 4]));
    }
}

#[cfg(test)]
mod local_access_tests {
    use super::*;

    /// A frozen clock, so the runtime names a type without a board.
    #[derive(Clone, Copy)]
    struct StoppedClock;

    impl ClockSource for StoppedClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    type Runtime = CoopRuntime<StoppedClock>;

    /// An access reaches the value, answers what its closure answers, and leaves what it wrote
    /// for the next access.
    #[test]
    fn an_access_reaches_the_value_and_leaves_what_it_wrote() {
        let local = <Runtime as SessionRuntime>::new_local(1u32);
        let seen = <Runtime as SessionRuntime>::with_local(&local, |value| {
            *value += 1;
            *value
        });
        assert_eq!(seen, Ok(2));
        assert_eq!(
            <Runtime as SessionRuntime>::with_local(&local, |value| *value),
            Ok(2)
        );
    }

    /// An access made from inside another of the same value is refused and its closure not run;
    /// the outer access goes on and what it wrote is kept. Turned red by an access that borrows
    /// the cell unchecked, which stops the program instead.
    #[test]
    fn an_access_from_inside_another_is_refused() {
        let local = <Runtime as SessionRuntime>::new_local(0u32);
        let outer = <Runtime as SessionRuntime>::with_local(&local, |value| {
            *value = 1;
            <Runtime as SessionRuntime>::with_local(&local, |inner| *inner = 2)
        });
        assert_eq!(outer, Ok(Err(LocalHeld)));
        assert_eq!(
            <Runtime as SessionRuntime>::with_local(&local, |value| *value),
            Ok(1),
            "the refused access wrote nothing"
        );
    }
}

#[cfg(all(test, not(feature = "session-slot")))]
mod link_place_tests {
    use super::*;
    use core::ptr::NonNull;
    use wz_session_core::link::LinkSendOutcome;
    use wz_session_core::reliability::Reliability;
    use wz_session_core::row_link::RowGate;

    /// A link that sends nothing anywhere: what a place resolves to is all these tests read.
    struct NullDriver;

    impl BoxedLinkDriver for NullDriver {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// A frozen clock, so the runtime names a type without a board.
    #[derive(Clone, Copy)]
    struct StoppedClock;

    impl ClockSource for StoppedClock {
        fn now_us(&self) -> u64 {
            0
        }
    }

    type Runtime = CoopRuntime<StoppedClock, NullDriver>;
    type RowWord = <crate::sync::Shared as LockKind>::Word;

    /// A place in a face's row resolves to the link while the row holds it and to nothing once
    /// the row retired it, which a send answers as a link whose writer went. Turned red by
    /// `hold_link` resolving a row's place without its gate.
    #[test]
    fn a_row_place_resolves_until_its_row_retires_the_link() {
        let cell =
            CellRc::<NullDriver, OneTask>::try_on_heap(NullDriver).expect("the heap has room");
        let gate: RowGate<RowWord> = RowGate::empty();
        // SAFETY: the gate and the cell lie here for the whole test, and the cell is let go of
        // only after the retire.
        let row = unsafe { gate.place(NonNull::from(&*cell)) };
        let place: <Runtime as SessionRuntime>::LinkPlace = row;
        assert!(<Runtime as SessionRuntime>::hold_link(&place).is_some());
        assert!(gate.retire());
        assert!(
            <Runtime as SessionRuntime>::hold_link(&place).is_none(),
            "a retired row lends no link"
        );
        drop(cell);
    }

    /// The face's cell of a row's link retires the row's gate as it goes, before the bytes do, and
    /// leaves a gate that holds the next link alone. Turned red by a `FaceLinkCell` drop that leaves
    /// the gate live on bytes let go of, or that retires a later link.
    #[test]
    fn a_row_cell_retires_its_own_link_as_it_goes() {
        /// A link of its own in a cell of the heap, held by its one owner.
        fn owned() -> crate::link_cells::CellOwner<NullDriver, OneTask> {
            let only = CellRc::<NullDriver, OneTask>::try_on_heap(NullDriver).expect("room");
            let Ok(owner) = crate::link_cells::CellOwner::of_only(only) else {
                panic!("a cell made just now has one handle");
            };
            owner
        }

        let gate: RowGate<RowWord> = RowGate::empty();
        let first = owned();
        // SAFETY: the gate lies here for the whole test; the cell is let go of by its `FaceLinkCell`,
        // whose drop retires the gate first.
        let first = FaceLinkCell::new(unsafe { gate.place(NonNull::from(&*first)) }, first);
        let stale = first.place();
        assert!(stale
            .resolve()
            .is_some_and(|link| core::ptr::eq(link, first.link())));
        drop(first);
        assert!(stale.resolve().is_none() && !gate.is_live());

        let next = owned();
        let after = owned();
        // SAFETY: as above.
        let next = FaceLinkCell::new(unsafe { gate.place(NonNull::from(&*next)) }, next);
        // SAFETY: as above; placing `after` moves the gate off `next`.
        let after = FaceLinkCell::new(unsafe { gate.place(NonNull::from(&*after)) }, after);
        drop(next);
        assert!(
            after.place().resolve().is_some(),
            "the later link stays live"
        );
        drop(after);
        assert!(!gate.is_live());
    }

    /// A link that counts its drops.
    struct Dropping(alloc::rc::Rc<core::cell::Cell<u32>>);

    impl Drop for Dropping {
        fn drop(&mut self) {
            self.0.set(self.0.get().saturating_add(1));
        }
    }

    impl BoxedLinkDriver for Dropping {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }
        fn open_blocking(&self) {}
        fn close(&self, _: wz_session_core::link::CloseWait) {}
    }

    /// The face's cell of a row's link that owns the link lets it go once, after the gate is
    /// retired and the pump's reference went, in the order a face lets its link go
    /// (`DirectFace::drop_pump`, then the parts' hold of the cell): the retire and the reference
    /// let nothing go, and a reference read while the owner lives reads the link. Turned red by an
    /// owner that leaves its link, a reference that counts or lets it go, or a drop of the cell
    /// that leaves the gate live.
    #[test]
    fn a_row_cell_that_owns_its_link_lets_it_go_once_in_the_faces_order() {
        use crate::link_cells::{CellOwner, CellRef};

        let drops = alloc::rc::Rc::new(core::cell::Cell::new(0));
        let gate: RowGate<RowWord> = RowGate::empty();
        let only = CellRc::<Dropping, OneTask>::try_on_heap(Dropping(drops.clone())).expect("room");
        let Ok(owner) = CellOwner::of_only(only) else {
            panic!("the one handle owns");
        };
        // SAFETY: the reference is read while the owner lives, the row's cell holding it below.
        let pump: CellRef<Dropping, OneTask> = unsafe { owner.reference() };
        // SAFETY: the gate lies here for the whole test; the link is let go of by its owner, which
        // the row's cell holds and whose drop retires the gate first.
        let row = unsafe { gate.place(NonNull::from(&*owner)) };
        let held = FaceLinkCell::new(row, owner);
        assert!(
            row.resolve().is_some() && CellRef::owner_lives(&pump),
            "CONTROL: the link is placed and owned"
        );
        assert!(core::ptr::eq(held.link(), CellRef::as_ptr(&pump)));
        // `drop_pump`: the gate is retired, and the pump's reference is read no more.
        assert!(row.retire(), "the gate held the link");
        assert_eq!(
            drops.get(),
            0,
            "the retire and the reference let nothing go"
        );
        drop(held);
        assert_eq!(drops.get(), 1, "the owner let the link go, once");
        assert!(row.resolve().is_none() && !gate.is_live());
    }
}
