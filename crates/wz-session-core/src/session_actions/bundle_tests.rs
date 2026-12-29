// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The action bundle built over a runtime of this crate's own, so the parts of it a non-default
//! feature compiles in are read here and not only through a runtime crate's tests: the action
//! counters (`action-trace`), the egress admission of the replies a session sends
//! (`reply-egress-gate`), and what a peer's handshake records with the accepting role
//! (`session-unicast-accept`) and without it.
//!
//! The runtime holds its state behind std's locks (the model checker's in a build with `model`)
//! and spawns nothing; the link counts what the
//! session hands it and writes nowhere; the clock never moves. Nothing here opens a session, so
//! what a test reads is what one call into the bundle did.

use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec;
use core::future::Future;
use core::pin::Pin;
use core::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use core::task::{Context, Poll};

use wz_codecs::whatami::WhatAmI;
use wz_runtime_core::{Runtime, RuntimeError, TimeSource, TimeoutElapsed};

use super::SessionLinkActions;
use crate::link::{
    BoxedLinkDriver, HeapRefused, LinkDropCause, LinkSendOutcome, SessionRuntime, ShareValues,
    WrapsActions,
};
use crate::owned_row::OwnedRow;
use crate::reliability::Reliability;
use crate::row_link::RowHold;
use crate::session_init_params::{
    cookie_bytes, KeepAliveConf, LinkRxConf, SessionInitParams, TxQueueConf,
};

// Its link lends no slot, and a session of `tx-lend-only` writes in lent slots alone.
#[cfg(all(
    not(feature = "tx-lend-only"),
    feature = "codec-init-body",
    feature = "codec-push",
    feature = "transport-batching",
    feature = "transport-fragmentation"
))]
mod recorded_batches;
// Its sends are puts, and it takes a session's own waits: what a build of any fewer parts has not.
#[cfg(all(
    not(feature = "tx-lend-only"),
    feature = "alloc",
    feature = "codec-push",
    feature = "pubsub-qos"
))]
mod recorded_rooms;
#[cfg(not(feature = "tx-lend-only"))]
mod recorded_sends;

/// The locks of the test runtime: std's, whose value a test that panicked under one leaves as the
/// panic left it, as the runtimes' own locks do.
#[cfg(not(feature = "model"))]
mod host_locks {
    pub(super) use std::sync::{Mutex, RwLock};
    use std::sync::{MutexGuard, PoisonError, TryLockError};

    pub(super) fn take<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn try_take<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
        match mutex.try_lock() {
            Ok(guard) => Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => None,
        }
    }
}

/// The locks of the test runtime in a build with the model checker: its own, so a search runs
/// another thread at each take and each release of one, and the host's outside a search.
#[cfg(feature = "model")]
mod model_locks {
    use wz_host_sync::MutexGuard;
    pub(super) use wz_host_sync::{Mutex, RwLock};

    pub(super) fn take<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock()
    }

    pub(super) fn try_take<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
        mutex.try_lock()
    }
}

// The locks of this build: one name for the two modules, which the lint of module names holds
// apart although their `cfg`s exclude each other.
#[cfg(not(feature = "model"))]
use host_locks as locks;
#[cfg(feature = "model")]
use model_locks as locks;

/// A runtime of the test build's locks ([`locks`]) that runs no task: the bundle's tests call it
/// from the test's own thread, or from the threads of a model checker's run. `ENDS_IN_CALL` is
/// what it answers for `SessionRuntime::SENDS_END_IN_CALL`, and `HEARS_STAGED` for
/// `SessionRuntime::LINKS_HEAR_STAGED`.
struct PlainRuntime<const ENDS_IN_CALL: bool = false, const HEARS_STAGED: bool = true>;

impl<const ENDS_IN_CALL: bool, const HEARS_STAGED: bool> Runtime
    for PlainRuntime<ENDS_IN_CALL, HEARS_STAGED>
{
    type JoinHandle<T>
        = core::future::Pending<Result<T, RuntimeError>>
    where
        T: Send + 'static;
    type Mutex<T>
        = locks::Mutex<T>
    where
        T: Send + 'static;
    type RwLock<T>
        = locks::RwLock<T>
    where
        T: Send + Sync + 'static;

    fn spawn<F>(&self, _fut: F) -> Self::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        unreachable!("the action bundle's tests spawn no task")
    }

    fn with_mutex_mut<T, U>(mutex: &Self::Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        HOLDS.with(|holds| holds.set(holds.get().wrapping_add(1)));
        f(&mut *locks::take(mutex))
    }

    // Where it is tried, a lock this thread holds already is refused as one another sender holds,
    // so a test can send from inside a send's body.
    fn take_mutex_mut<T, U>(
        mutex: &Self::Mutex<T>,
        wait: bool,
        f: impl FnOnce(&mut T) -> U,
    ) -> Option<U>
    where
        T: Send + 'static,
    {
        let mut guard = if wait {
            locks::take(mutex)
        } else {
            locks::try_take(mutex)?
        };
        HOLDS.with(|holds| holds.set(holds.get().wrapping_add(1)));
        Some(f(&mut *guard))
    }

    fn new_mutex<T>(value: T) -> Self::Mutex<T>
    where
        T: Send + 'static,
    {
        locks::Mutex::new(value)
    }

    fn new_rwlock<T>(value: T) -> Self::RwLock<T>
    where
        T: Send + Sync + 'static,
    {
        locks::RwLock::new(value)
    }
}

std::thread_local! {
    /// The holds of a lock this thread has taken through the test runtime. A test runs on a
    /// thread of its own, so it reads only its own.
    static HOLDS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

/// How many holds of the bundle's locks `f` takes, whichever lock each one is.
fn holds_in(f: impl FnOnce()) -> usize {
    let before = HOLDS.with(core::cell::Cell::get);
    f();
    HOLDS.with(core::cell::Cell::get).wrapping_sub(before)
}

/// The test runtime's entropy: none, so a handshake these tests drive mints no cookie (the
/// fail-closed draw).
pub(super) struct NoEntropy;

impl crate::entropy::EntropySource for NoEntropy {
    fn try_fill_bytes(
        &mut self,
        _buf: &mut [u8],
    ) -> Result<(), crate::entropy::EntropyUnavailable> {
        Err(crate::entropy::EntropyUnavailable)
    }
}

std::thread_local! {
    /// How many of this thread's next pointers the runtime makes before it refuses the rest, as a
    /// heap with that much room would; `None` makes every one.
    static ROOM: core::cell::Cell<Option<usize>> = const { core::cell::Cell::new(None) };
}

/// One pointer made, or the heap's refusal when `ROOM` has run out.
fn take_room() -> Result<(), HeapRefused> {
    ROOM.with(|room| match room.get() {
        None => Ok(()),
        Some(0) => Err(HeapRefused),
        Some(left) => {
            room.set(Some(left - 1));
            Ok(())
        }
    })
}

/// `f`'s answer with room for `pointers` pointers.
fn with_room<A>(pointers: usize, f: impl FnOnce() -> A) -> A {
    ROOM.with(|room| room.set(Some(pointers)));
    let answer = f();
    ROOM.with(|room| room.set(None));
    answer
}

impl<const ENDS_IN_CALL: bool, const HEARS_STAGED: bool> ShareValues
    for PlainRuntime<ENDS_IN_CALL, HEARS_STAGED>
{
    fn share<U>(value: U) -> Result<Self::Shared<U>, HeapRefused> {
        take_room()?;
        Ok(Arc::new(value))
    }
}

impl<const ENDS_IN_CALL: bool, const HEARS_STAGED: bool> SessionRuntime
    for PlainRuntime<ENDS_IN_CALL, HEARS_STAGED>
{
    const SENDS_END_IN_CALL: bool = ENDS_IN_CALL;
    const LINKS_HEAR_STAGED: bool = HEARS_STAGED;

    type LinkSink = Arc<dyn BoxedLinkDriver + Send + Sync>;
    type Driver = dyn BoxedLinkDriver;
    type Shared<U> = Arc<U>;
    type IterationWork = ();
    type Settings = crate::session_settings::OwnSettings;
    type KernelPeer = crate::peer_row::PeerCommon<core::sync::atomic::AtomicU64>;
    type EntropyDraw = NoEntropy;
    type Flag = core::sync::atomic::AtomicBool;
    type Word = core::sync::atomic::AtomicU64;
    type Count = core::sync::atomic::AtomicU32;
    type Local<T>
        = locks::Mutex<T>
    where
        T: Send + 'static;

    fn new_local<T>(value: T) -> Self::Local<T>
    where
        T: Send + 'static,
    {
        Self::new_mutex(value)
    }

    // Counted as a hold of a lock, as the threaded runtimes' local is one.
    fn with_local<T, U>(
        local: &Self::Local<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> Result<U, crate::link::LocalHeld>
    where
        T: Send + 'static,
    {
        Ok(Self::with_mutex_mut(local, f))
    }

    // The runtime's lock, as the threaded runtimes' own lock is one.
    type OwnLock<T>
        = Self::Mutex<T>
    where
        T: crate::link::OwnLocked;

    fn own_lock<T: crate::link::OwnLocked>(value: T) -> Self::OwnLock<T> {
        Self::new_mutex_held_across_waits(value)
    }

    fn with_own_lock<T: crate::link::OwnLocked, U>(
        lock: &Self::OwnLock<T>,
        f: impl FnOnce(&mut T) -> U,
    ) -> U {
        Self::with_mutex_mut(lock, f)
    }

    type ActionsHandle<T: TimeSource> = Arc<SessionLinkActions<Self, T>>;

    // A row the half owns by value, which the bundle's senders on any thread resolve under the
    // row's counted hold, so a test retires or replaces its link as a reconnect does.
    type LinkPlace = OwnedRow<PlainSink, AtomicU64>;

    type LinkHold<'a> = PlainHold<'a>;

    fn place_link(sink: Self::LinkSink) -> Self::LinkPlace {
        OwnedRow::of(sink)
    }

    fn hold_link(place: &Self::LinkPlace) -> Option<PlainHold<'_>> {
        place.hold().map(PlainHold)
    }
}

impl<const ENDS_IN_CALL: bool, const HEARS_STAGED: bool> WrapsActions
    for PlainRuntime<ENDS_IN_CALL, HEARS_STAGED>
{
    fn wrap_actions<T: TimeSource>(
        actions: SessionLinkActions<Self, T>,
    ) -> Result<Self::ActionsHandle<T>, HeapRefused> {
        take_room()?;
        Ok(Arc::new(actions))
    }
}

/// The link the test runtime's sessions are made over.
type PlainSink = Arc<dyn BoxedLinkDriver + Send + Sync>;

/// A resolve's hold of the test runtime's link row, lending the driver.
pub(super) struct PlainHold<'a>(RowHold<'a, PlainSink, AtomicU64>);

impl core::ops::Deref for PlainHold<'_> {
    type Target = dyn BoxedLinkDriver;

    fn deref(&self) -> &Self::Target {
        &**self.0
    }
}

/// A clock that stays at zero, so no deadline the bundle reads ever passes.
struct StillClock;

/// [`TimeSource::timeout`] on a clock that never moves: the budget never runs out, so the
/// outcome is the future's own.
struct NeverExpires<F: Future>(Pin<Box<F>>);

impl<F: Future> Future for NeverExpires<F> {
    type Output = Result<F::Output, TimeoutElapsed>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.as_mut().poll(cx).map(Ok)
    }
}

impl TimeSource for StillClock {
    fn now_monotonic_ms(&self) -> u64 {
        0
    }

    fn sleep(&self, _ms: u64) -> impl Future<Output = ()> + Send + '_ {
        core::future::ready(())
    }

    fn timeout<F>(
        &self,
        _ms: u64,
        fut: F,
    ) -> impl Future<Output = Result<F::Output, TimeoutElapsed>> + Send + '_
    where
        F: Future + Send + 'static,
        F::Output: Send,
    {
        NeverExpires(Box::pin(fut))
    }
}

/// A clock, in microseconds, that only the test that made it moves.
#[cfg(any(
    wz_first_waits,
    all(
        feature = "paced-window",
        feature = "codec-push",
        target_has_atomic = "ptr"
    ),
    all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    )
))]
struct HandClock(Arc<AtomicU64>);

#[cfg(any(
    wz_first_waits,
    all(
        feature = "paced-window",
        feature = "codec-push",
        target_has_atomic = "ptr"
    ),
    all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    )
))]
impl TimeSource for HandClock {
    fn now_monotonic_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst) / 1000
    }

    fn now_monotonic_us(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    fn sleep(&self, _ms: u64) -> impl Future<Output = ()> + Send + '_ {
        core::future::ready(())
    }

    fn timeout<F>(
        &self,
        _ms: u64,
        fut: F,
    ) -> impl Future<Output = Result<F::Output, TimeoutElapsed>> + Send + '_
    where
        F: Future + Send + 'static,
        F::Output: Send,
    {
        NeverExpires(Box::pin(fut))
    }
}

/// A link that takes every write and counts what the session asked of it.
#[derive(Default)]
struct CountingLink {
    /// How many times the session opened the link.
    opened: AtomicUsize,
    /// How many times the session closed the link.
    closed: AtomicUsize,
    /// How many of those closes waited for the peer's end.
    lingered: AtomicUsize,
    /// How many times the session told the link its peer is gone.
    peers_gone: AtomicUsize,
    /// How many writes the session handed the link.
    written: AtomicUsize,
    /// How many times the session asked the link to leave its frames to its writer.
    writer_only: AtomicUsize,
    /// Whether the link drops each write as past what one write holds, writing nothing.
    oversize: AtomicBool,
    /// Whether the link answers that it has no room for a frame.
    full: AtomicBool,
    /// Whether the link promises the room of one frame at most.
    #[cfg(wz_chain_to_end)]
    promises_one: AtomicBool,
    /// Whether the link drops each write for want of room, writing nothing.
    refuses: AtomicBool,
    /// Whether the rest of a frame waits in the link for the session's next send.
    rest: AtomicBool,
    /// The bytes of each write the link took, in order.
    frames: std::sync::Mutex<alloc::vec::Vec<alloc::vec::Vec<u8>>>,
    /// Each receive pool the session told the link to keep, in order.
    rx_pools: std::sync::Mutex<alloc::vec::Vec<crate::link::RxPoolShape>>,
    /// Each outbound queue's shape the session told the link to take, in order.
    tx_shapes: std::sync::Mutex<alloc::vec::Vec<crate::link::TxQueueShape>>,
    /// The lease the session told the link last.
    lease_ms: core::sync::atomic::AtomicU64,
    /// The longest best-effort frame the link carries apart from its reliable ones; none for a
    /// link that carries both alike. Read once, where the session is made over the link.
    apart: Option<usize>,
    /// Whether the link writes a length before each batch, as a stream does. Read once, where the
    /// session is made over the link.
    streamed: bool,
    /// Whether the link lends a slot for each frame asked of it. A link that lends none refuses
    /// what a session writes in lent slots alone (`tx-lend-only`).
    lends: AtomicBool,
    /// The memory of each slot lent, by its number.
    slots: std::sync::Mutex<alloc::vec::Vec<alloc::vec::Vec<u8>>>,
    /// The clock's millisecond the link's stream takes nothing from on.
    #[cfg(feature = "reader-never-waits")]
    untaken_from_ms: core::sync::atomic::AtomicU64,
    /// How many times the session asked how long the stream took nothing.
    #[cfg(feature = "reader-never-waits")]
    looks: AtomicUsize,
}

impl BoxedLinkDriver for CountingLink {
    #[cfg(feature = "reader-never-waits")]
    fn takes_nothing_ms(&self, now_ms: u64) -> u32 {
        self.looks.fetch_add(1, Ordering::SeqCst);
        u32::try_from(now_ms - self.untaken_from_ms.load(Ordering::SeqCst)).expect("a short test")
    }

    fn leaves_rest(&self) -> bool {
        self.rest.load(Ordering::SeqCst)
    }

    fn tx_slot_acquire(
        &self,
        want: usize,
        _priority: crate::qos::Priority,
    ) -> Option<crate::link::TxSlotGrant> {
        if !self.lends.load(Ordering::SeqCst) {
            return None;
        }
        let mut slots = self.slots.lock().expect("no lend panicked");
        slots.push(alloc::vec![0; want]);
        Some(crate::link::TxSlotGrant {
            slot: crate::link::TxSlot(u32::try_from(slots.len() - 1).expect("a few slots")),
            headroom: 0,
        })
    }

    fn tx_slot_storage(&self, slot: crate::link::TxSlot) -> (*mut u8, usize) {
        let mut slots = self.slots.lock().expect("no lend panicked");
        let memory = &mut slots[slot.0 as usize];
        (memory.as_mut_ptr(), memory.len())
    }

    /// Written as the bytes of a frame handed whole are, and refused as they are.
    fn tx_slot_send(
        &self,
        slot: crate::link::TxSlot,
        start: usize,
        len: usize,
        reliability: Reliability,
        _priority: crate::qos::Priority,
    ) -> LinkSendOutcome {
        let frame = self.slots.lock().expect("no lend panicked")[slot.0 as usize]
            [start..start + len]
            .to_vec();
        self.send_blocking(&frame, reliability)
    }

    fn tx_slot_abort(&self, _slot: crate::link::TxSlot) {}

    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        if self.oversize.load(Ordering::SeqCst) {
            return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
        }
        if self.refuses.load(Ordering::SeqCst) {
            return LinkSendOutcome::Dropped(LinkDropCause::NoRoom);
        }
        self.written.fetch_add(1, Ordering::SeqCst);
        self.frames
            .lock()
            .expect("no write panicked")
            .push(bytes.to_vec());
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {
        self.opened.fetch_add(1, Ordering::SeqCst);
    }

    fn close(&self, wait: crate::link::CloseWait) {
        self.closed.fetch_add(1, Ordering::SeqCst);
        match wait {
            crate::link::CloseWait::Room => 0,
            crate::link::CloseWait::PeerEnd => self.lingered.fetch_add(1, Ordering::SeqCst),
        };
    }

    fn peer_gone(&self) {
        self.peers_gone.fetch_add(1, Ordering::SeqCst);
    }

    fn tx_writer_only(&self) {
        self.writer_only.fetch_add(1, Ordering::SeqCst);
    }

    fn shape_rx_pool(&self, shape: crate::link::RxPoolShape) {
        self.rx_pools.lock().expect("no shape panicked").push(shape);
    }

    fn shape_tx_queue(&self, shape: crate::link::TxQueueShape) {
        self.tx_shapes
            .lock()
            .expect("no shape panicked")
            .push(shape);
    }

    fn set_lease(&self, lease_ms: u64) {
        self.lease_ms.store(lease_ms, Ordering::SeqCst);
    }

    fn batch_length_prefixed(&self) -> bool {
        self.streamed
    }

    fn link_mtu_for(&self, class: Reliability) -> usize {
        match (class, self.apart) {
            (Reliability::BestEffort, Some(apart)) => apart,
            _ => self.link_mtu(),
        }
    }

    #[cfg(wz_chain_to_end)]
    fn try_reserve_rooms_for(
        &self,
        _class: Reliability,
        _priority: crate::qos::Priority,
        frames: usize,
    ) -> Option<crate::link::RoomPermit> {
        let fits = frames <= 1 || !self.promises_one.load(Ordering::SeqCst);
        fits.then(crate::link::RoomPermit::trivial)
    }

    fn wait_for_room_for(
        &self,
        _class: Reliability,
        _priority: crate::qos::Priority,
        _wait: crate::link::RoomWait,
    ) -> crate::link::RoomAnswer {
        crate::link::RoomAnswer::at_once(if self.full.load(Ordering::SeqCst) {
            crate::link::LinkRoom::Congested
        } else {
            crate::link::LinkRoom::Free
        })
    }
}

/// `link` as the sink a session is made over or a reconnect places.
fn sink_of(link: &Arc<CountingLink>) -> Arc<dyn BoxedLinkDriver + Send + Sync> {
    link.clone()
}

/// Place `next` under `actions` as a reconnect does: the current link vacated, retired and
/// replaced, and the placement reported, which writes the next link's facts from the place.
fn place_next(actions: &SessionLinkActions<PlainRuntime, StillClock>, next: &Arc<CountingLink>) {
    actions.vacate_link();
    assert!(
        actions.link.tx.place().try_replace(sink_of(next)).is_ok(),
        "no send holds the link"
    );
    actions.link_placed();
}

fn params() -> SessionInitParams {
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: crate::session_zid::SessionZid::from_array([0x51; 4]),
        seq_num_res: crate::policy::SnResolution::Bits32,
        req_id_res: 2,
        batch_size: 1024,
        lease_ms: 10_000,
        keep_alive: KeepAliveConf::default(),
        initial_sn: 0,
        cookie: cookie_bytes([]),
        tx_queue: TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        ),
        link_rx: LinkRxConf::default(),
        cookie_signing_key: crate::signing_key::SigningKey::new(vec![0xAB; 32])
            .expect("32-byte test key")
            .into(),
        policy: crate::policy::SessionPolicy::defaults(),
        limits: crate::limits::SessionLimits::BUILD,
        region: None,
    }
}

/// A session's actions over a link that counts what it is handed, as each test builds them.
type Bundle = (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
);

/// A new session's action bundle over a [`CountingLink`], and the link, for the test to read.
fn bundle() -> Bundle {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
            .expect("the heap has room");
    (actions, link)
}

/// Parameters written where the kernel lies before it is made (`SessionCore::params_place`) are
/// the kernel's own: the kernel made around them holds them as one made of the same parameters as
/// a value does, and seeds its first sequence number from them. Turned red by `init_core` zeroing
/// the kernel or writing its parameters again after they were laid, or by
/// `KernelParams::lay` of written parameters laying anything.
#[test]
fn a_kernel_made_around_its_written_parameters_holds_them_as_a_value() {
    fn stated() -> SessionInitParams {
        SessionInitParams {
            initial_sn: 7,
            batch_size: 512,
            ..params()
        }
    }
    type Actions = SessionLinkActions<PlainRuntime, StillClock>;
    let sink = || -> Arc<dyn BoxedLinkDriver + Send + Sync> { Arc::new(CountingLink::default()) };
    let mut kernel =
        core::mem::MaybeUninit::<super::SessionCore<PlainRuntime, StillClock>>::uninit();
    let mut half = core::mem::MaybeUninit::<super::LinkState<PlainRuntime>>::uninit();
    let held = stated().held_by::<<PlainRuntime as SessionRuntime>::Settings>();
    // SAFETY: the kernel's place is this test's, holding nothing, and reached by nothing else.
    let written = unsafe { super::SessionCore::params_place(kernel.as_mut_ptr()) }.write(held);
    let in_place = Actions::build_placed(
        <PlainRuntime as SessionRuntime>::place_link(sink()),
        written,
        StillClock,
        |halves| {
            // SAFETY: both places are this test's and apart; the kernel holds its parameters
            // alone, laid there, and each half is read out once, whole.
            let (half, kernel) = unsafe {
                halves.write(half.as_mut_ptr(), kernel.as_mut_ptr());
                (half.assume_init_read(), kernel.assume_init_read())
            };
            Ok::<_, HeapRefused>((Actions::hold_link(half)?, Actions::hold_core(kernel)?))
        },
    )
    .expect("the heap has room");
    let of_a_value = Actions::build(sink(), stated(), StillClock).expect("the heap has room");
    assert_eq!(
        (
            of_a_value.core.params.initial_sn,
            of_a_value.core.params.batch_size
        ),
        (7, 512),
        "CONTROL: a kernel made of the parameters as a value holds them"
    );
    assert_eq!(
        (
            in_place.core.params.initial_sn,
            in_place.core.params.batch_size
        ),
        (7, 512),
        "the parameters written in place are the kernel's"
    );
    let first = |actions: &Actions| {
        actions
            .core
            .tx
            .mint(crate::qos::Priority::DEFAULT, true, crate::sn::Sn::MAX)
    };
    assert_eq!(
        (first(&in_place), first(&of_a_value)),
        (7, 7),
        "the kernel seeds its first sequence number from the parameters it was made around"
    );
}

/// The place of a kernel's parameters is taken with every other byte of the kernel zeroed, which
/// `init_core` asks, and the parameters' own bytes left as they were, for their writer alone.
/// Turned red by either span of `params_place` stopping short, or by one reaching over the
/// parameters.
#[test]
fn the_place_of_the_parameters_is_taken_with_the_rest_of_the_kernel_zeroed() {
    type Kernel = super::SessionCore<PlainRuntime, StillClock>;
    const LEFT: u8 = 0xA5;
    let mut kernel = core::mem::MaybeUninit::<Kernel>::uninit();
    let at = kernel.as_mut_ptr();
    // SAFETY: the kernel's place is this test's, holding nothing, and reached by nothing else;
    // every byte of it is written before one is read, and each is read as a byte.
    let bytes = unsafe {
        core::ptr::write_bytes(at, LEFT, 1);
        let _ = Kernel::params_place(at);
        core::slice::from_raw_parts(at.cast::<u8>(), core::mem::size_of::<Kernel>())
    };
    let from = core::mem::offset_of!(Kernel, params);
    let past = from + core::mem::size_of::<SessionInitParams>();
    assert!(
        past > from && bytes.len() > past - from,
        "CONTROL: both hold bytes"
    );
    for (at, byte) in bytes.iter().enumerate() {
        let of_params = (from..past).contains(&at);
        assert_eq!(*byte, if of_params { LEFT } else { 0 }, "byte {at}");
    }
}

/// A kernel made in a kept place that another was made in and let go of before starts as one made
/// in new memory: its counters at their start and nothing said of its end, which `init_core` leaves
/// as they lie. New memory is told from a place a kernel was made in. Turned red by a kept place
/// not zeroed for its second kernel, or by a kernel whose making leaves no mark of it.
#[test]
fn a_kernel_made_where_another_was_starts_anew() {
    type Kernel = super::SessionCore<PlainRuntime, StillClock>;
    type Actions = SessionLinkActions<PlainRuntime, StillClock>;
    let mut place = core::mem::MaybeUninit::<Kernel>::zeroed();
    let at = place.as_mut_ptr();
    for made_before in [false, true] {
        // SAFETY: the place is this test's, reached by nothing else, and its bytes are zero or as
        // the kernel read out of it below left them.
        let written = unsafe {
            assert_eq!(Kernel::was_made_at(at), made_before);
            Kernel::kept_params_place(at)
        }
        .write(params().held_by::<<PlainRuntime as SessionRuntime>::Settings>());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CountingLink::default());
        let mut half = core::mem::MaybeUninit::<super::LinkState<PlainRuntime>>::uninit();
        let made = Actions::build_placed(
            <PlainRuntime as SessionRuntime>::place_link(sink),
            written,
            StillClock,
            |halves| {
                // SAFETY: both places are this test's and apart; the kernel holds its parameters
                // alone, laid there, and each half is read out once, whole.
                let (half, kernel, started) = unsafe {
                    halves.write(half.as_mut_ptr(), at);
                    let started = (
                        (*at)
                            .next_outbound_request_id
                            .fetch_add(1, Ordering::Relaxed),
                        (*at).next_outbound_token_id.fetch_add(1, Ordering::Relaxed),
                        (*at)
                            .next_outbound_entity_id
                            .fetch_add(1, Ordering::Relaxed),
                        (*at).end_cause.fetch_add(1, Ordering::Relaxed),
                    );
                    (half.assume_init_read(), at.read(), started)
                };
                assert_eq!(started, (0, 1, 0, 0), "a kernel before: {made_before}");
                Ok::<_, HeapRefused>((Actions::hold_link(half)?, Actions::hold_core(kernel)?))
            },
        );
        assert!(made.is_ok(), "the heap has room");
    }
}

/// A place said to be new memory that holds a byte of something else is caught where the build
/// checks it. Turned red by a check that stops short of the kernel's last byte.
#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "a place nothing was made in")]
fn a_kept_place_that_holds_another_values_bytes_is_no_new_memory() {
    type Kernel = super::SessionCore<PlainRuntime, StillClock>;
    let mut place = core::mem::MaybeUninit::<Kernel>::zeroed();
    let at = place.as_mut_ptr();
    // SAFETY: the place is this test's, and the byte lies in it.
    unsafe {
        at.cast::<u8>()
            .add(core::mem::size_of::<Kernel>() - 1)
            .write(1);
        let _ = Kernel::kept_params_place(at);
    }
}

/// A kernel made of its parameters as a value keeps what the value owned: the cookie's bytes, on
/// the heap in a build without `session-fixed-storage`, and the key its cookies are signed with,
/// which wipes itself as it goes. Turned red by `KernelParams::lay` of a value letting go of the
/// parameters it wrote, which frees the one and wipes the other under the kernel.
#[test]
fn a_kernel_made_of_a_parameter_value_keeps_what_the_value_owned() {
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CountingLink::default());
    let stated = SessionInitParams {
        cookie: cookie_bytes([0x5A; 32]),
        ..params()
    };
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::build(sink, stated, StillClock)
        .expect("the heap has room");
    // Blocks of the cookie's size, which a cookie freed under the kernel would be handed out as.
    let others = [(); 8].map(|()| vec![0xEE_u8; 32]);
    assert_eq!(
        actions.core.params.cookie[..],
        [0x5A; 32],
        "the cookie is the kernel's"
    );
    assert!(
        others.iter().all(|other| other[..] == [0xEE; 32]),
        "CONTROL: no block is the kernel's and the test's"
    );
    #[cfg(all(feature = "session-unicast-accept", feature = "accept-cookie"))]
    assert_eq!(
        crate::signing_key::cookie_payload_tag(
            actions.core.params.cookie_signing_key.signing_key(),
            b"payload"
        ),
        crate::signing_key::cookie_payload_tag(
            &crate::signing_key::SigningKey::new(vec![0xAB; 32]).expect("32-byte test key"),
            b"payload"
        ),
        "the key signs as the one stated"
    );
}

/// [`bundle`] of a session made in the namespace `myns`, its ingress hashing under fixed keys.
#[cfg(all(
    feature = "routing-namespace",
    feature = "codec-frame",
    feature = "codec-declare",
    any(feature = "codec-push", feature = "session-reconnect")
))]
fn bundle_in_namespace() -> Bundle {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let namespace = crate::namespace::Namespace::with_keys(
        crate::keyexpr_prefix::OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
        crate::table_hasher::TableHasher::from_seeds(1, 2),
    );
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic_made_in(
        sink,
        params(),
        StillClock,
        super::MadeIn::new(Some(namespace)),
    )
    .expect("the heap has room");
    (actions, link)
}

/// A session made in a namespace answers no Interest by an id of the dictionary, which would name
/// the key outside the namespace. The CONTROL is the same link of a session made in none. Turned
/// red by an answer that asks its link's key form alone.
#[cfg(all(
    feature = "shared-key-ids",
    feature = "routing-namespace",
    feature = "codec-frame",
    feature = "codec-push",
    feature = "declare-subscriber"
))]
#[test]
fn an_answer_in_a_namespace_names_no_key_by_the_dictionary() {
    use crate::session_actions::DeclaredKind;
    use crate::shared_key_ids::{KeyIds, LinkKeys};
    let answered = |(actions, _link): Bundle| {
        actions.enter_established();
        let ids = KeyIds::new([(40, "lab/rig")]).expect("a valid dictionary");
        actions.install_link_keys(LinkKeys::new(
            Some(ids),
            crate::policy::KeyWireForm::Shared,
            1,
        ));
        actions.answer_by_shared_id(DeclaredKind::Subscriber, 7, "lab/rig", false, 42)
    };
    assert_eq!(answered(bundle_in_namespace()), None, "left to go whole");
    assert_eq!(answered(bundle()), Some(Ok(())), "CONTROL: sent by its id");
}

/// [`bundle`] whose session states `entities` and `ends` for what it asks the peers beside it
/// (`peer-asks-peers-entities`, `peer-ends-asks-on-peers`).
fn bundle_asking_peers(
    entities: crate::policy::PeerAsksPeersEntities,
    ends: crate::policy::PeerEndsAsksOnPeers,
) -> (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
) {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params
        .policy
        .select_peer_asks_peers_entities(entities)
        .expect("a host build allows every value");
    params
        .policy
        .select_peer_ends_asks_on_peers(ends)
        .expect("a host build allows every value");
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    (actions, link)
}

/// A bundle and its link, as [`bundle_gapping`] makes them.
#[cfg(all(
    feature = "codec-frame",
    feature = "codec-open-body",
    feature = "alloc",
    not(feature = "session-slot")
))]
type GappingBundle = (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
);

/// [`bundle`] over a link that writes a length before each batch where `streamed`, whose session
/// states `mode` for its `reliable-gap-reconnect`; `None` where the build's domain leaves it out.
#[cfg(all(
    feature = "codec-frame",
    feature = "codec-open-body",
    feature = "alloc",
    not(feature = "session-slot")
))]
fn bundle_gapping(
    mode: crate::policy::ReliableGapReconnect,
    streamed: bool,
) -> Option<GappingBundle> {
    let link = Arc::new(CountingLink {
        streamed,
        ..CountingLink::default()
    });
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.policy.select_reliable_gap_reconnect(mode).ok()?;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    Some((actions, link))
}

/// [`bundle`] whose session states `value` for its Open's origin (`open-initial-sn`); `None`
/// where the build's domain leaves it out.
#[cfg(all(feature = "alloc", feature = "codec-open-body"))]
fn bundle_with_open_initial_sn(value: crate::policy::OpenInitialSn) -> Option<Bundle> {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.policy.select_open_initial_sn(value).ok()?;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    Some((actions, link))
}

/// [`bundle`] whose session states `value` for the cookie its acceptor sends and admits
/// (`handshake-cookie`); `None` where the build's domain leaves it out.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-accept"
))]
fn bundle_with_handshake_cookie(value: crate::policy::HandshakeCookie) -> Option<Bundle> {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.policy.select_handshake_cookie(value).ok()?;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    Some((actions, link))
}

/// [`bundle`] whose session divides its lease as `keep_alive` says.
#[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
fn bundle_keeping_alive(keep_alive: KeepAliveConf) -> Bundle {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.keep_alive = keep_alive;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    (actions, link)
}

/// When a peer last heard at `heard_ms` is lost under a lease of `lease_ms`: a whole lease after the
/// end of the millisecond it was heard in.
fn lapse_ms(heard_ms: u64, lease_ms: u64) -> u64 {
    heard_ms + 1 + lease_ms
}

/// A link whose establishment failed is held in `Closing` for the time its peer is given to read
/// the Close it was sent, and one that was sent none (`establishment-failure = fin`) for no time:
/// its `Closing` is due at the reading that finds it. Neither value moves the bound of a step of the
/// handshake, nor the hold of a link that reached a session, whose Close goes out under both.
/// Turned red by a `fin` whose link waits its hold out (`HandshakeDeadlineTracker::poll_link`), and
/// by one that drops the hold of an established session's link (`ends_establishment_silently`).
#[test]
fn a_silent_end_of_a_failed_establishment_is_held_for_no_time() {
    use crate::policy::EstablishmentFailure;
    use crate::session_fsm_unicast::{
        SessionFsmUnicastEvent as Event, SessionFsmUnicastState as State,
    };
    use crate::session_timeouts::{HandshakeDeadlineTracker, SessionTimeouts};
    const NOW_MS: u64 = 1_000;
    for (value, failed_due_ms) in [
        (EstablishmentFailure::CloseWithReason, 1_101),
        (EstablishmentFailure::Fin, NOW_MS),
    ] {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CountingLink::default());
        let mut params = params();
        params
            .policy
            .select_establishment_failure(value)
            .expect("policy-selection keeps every value in the test build's domain");
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        let due = |state| {
            HandshakeDeadlineTracker::new(SessionTimeouts::spec_defaults())
                .poll_link(state, NOW_MS, &actions)
        };
        assert_eq!(
            due(State::Closing),
            Some((failed_due_ms, Event::ClosingTimeout)),
            "{value:?}: a link that reached no session"
        );
        assert_eq!(
            due(State::SentInitSyn),
            Some((11_001, Event::InitAckTimeout)),
            "{value:?}: a step of the handshake"
        );
        actions
            .link
            .set_establish_phase(super::EstablishPhase::Established);
        assert_eq!(
            due(State::Closing),
            Some((1_101, Event::ClosingTimeout)),
            "{value:?}: a link that reached one"
        );
    }
}

/// [`bundle`] whose session tells the peer of each link's end with a Close where `tells` says so
/// (`TxQueueConf::tells_its_end`): zenoh's with `true`, zenoh-pico's with `false`.
#[cfg(feature = "codec-close")]
fn bundle_telling_its_end(
    tells: bool,
) -> (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
) {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.tx_queue.tells_its_end = tells;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    (actions, link)
}

/// [`bundle`] over a link that reads the handshake's region extensions where `reads` says so
/// (`LinkRxConf::handshake_regions`): zenoh's link with `true`, pico's under the
/// `handshake-regions` policy off with `false`.
fn bundle_reading_regions(
    reads: bool,
) -> (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
) {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let mut params = params();
    params.link_rx.handshake_regions = reads;
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room");
    (actions, link)
}

/// The Close of a link that is the whole of an established session names the session in a build
/// of zenoh-pico's transport and the link alone in one of zenoh's (`close-scope-link`), as each
/// transport writes it; the CONTROL is the same link before its handshake completed, whose Close
/// names the link in both. Turned red by a scope that does not read the build's flag.
#[cfg(feature = "codec-close")]
#[test]
fn the_close_of_an_established_sessions_last_link_names_what_the_build_says() {
    let (actions, _link) = bundle();
    assert!(
        !actions.close_scope_is_session(),
        "CONTROL: before its handshake a link closes itself"
    );
    actions
        .link
        .set_establish_phase(super::EstablishPhase::Established);
    assert_eq!(
        actions.close_scope_is_session(),
        !cfg!(feature = "close-scope-link")
    );
}

/// A session declares each key as it is handed it, one not in canon form and one a zenoh-pico peer's
/// canonizer stops on included: the form is judged where the key is made, and the wire carries the
/// text. Turned red by a send that judges its key again.
#[cfg(all(feature = "declare-token", feature = "alloc"))]
#[test]
fn a_session_declares_each_key_as_it_is_handed_it() {
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        Arc::new(CountingLink::default()),
        params(),
        StillClock,
    )
    .expect("the heap has room");
    for (id, text) in [(1, "demo/a"), (2, "**/c/*"), (3, "demo//a")] {
        let key = crate::named_key::NamedKey::literal(text).expect("a key");
        assert!(
            actions.prepare_declare_token(id, key).is_ok(),
            "{text} goes as it is held"
        );
    }
}

/// A session reads the region extensions of its handshake only in a build with
/// `handshake-regions` and over a link that says so; zenoh's link does. A session that does not
/// read them takes no remote bound off an Open and refuses none it could not read, as zenoh-pico's
/// transport, which has no such extension. Turned red by `reads_handshake_regions` reading the
/// build alone, or by `admit_read_peer_remote_bound` judging a bound it does not read.
#[test]
fn a_session_reads_the_remote_bound_only_where_its_link_reads_the_regions() {
    use crate::extbound::{Bound, InvalidBound};
    let built = cfg!(feature = "handshake-regions");
    assert!(
        LinkRxConf::default().handshake_regions,
        "zenoh's link reads the regions"
    );
    for reads in [true, false] {
        let (actions, _link) = bundle_reading_regions(reads);
        let reading = built && reads;
        assert_eq!(actions.reads_handshake_regions(), reading, "reads: {reads}");
        assert_eq!(
            actions.admit_read_peer_remote_bound(Err(InvalidBound(2))),
            !reading,
            "a bound that does not read refuses the Open only where it is read (reads: {reads})"
        );
        assert_eq!(
            actions.peer_remote_bound(),
            None,
            "a refused bound is not written"
        );
        assert!(actions.admit_read_peer_remote_bound(Ok(Some(Bound::South))));
        assert_eq!(
            actions.peer_remote_bound(),
            reading.then_some(Bound::South),
            "the bound is taken only where it is read (reads: {reads})"
        );
    }
}

/// A session that does not read the region extensions decides no bound to announce, whatever its
/// south partition would place the peer in, so its Open carries none, as zenoh-pico's. The
/// CONTROL is the session that reads them, which places a peer its one unfiltered subregion
/// holds in the south. Turned red by `decide_local_remote_bound` placing the peer whatever the
/// link reads.
#[cfg(feature = "south-subregions")]
#[test]
fn a_session_decides_a_bound_only_where_its_link_reads_the_regions() {
    use crate::extbound::Bound;
    use crate::region_partition::{SouthPartition, SouthSubregion};
    for reads in [true, false] {
        let (actions, _link) = bundle_reading_regions(reads);
        actions.set_south_partition(SouthPartition::Custom(alloc::vec![
            SouthSubregion::default()
        ]));
        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Peer.to_wire()));
        let decided = reads.then_some(Bound::South);
        assert_eq!(
            actions.decide_local_remote_bound(),
            Ok(decided),
            "reads: {reads}"
        );
        assert_eq!(
            actions.fact_local_remote_bound(|slot| *slot),
            decided,
            "the decision the Open stages (reads: {reads})"
        );
    }
}

/// A request staged on the session from outside its loop is owed until the loop takes it, and no
/// longer: the word the loop reads at every step follows the requests as each raise and take left
/// them, and it is read under no lock while nothing is owed, in a build with other links too, whose
/// loop asks besides whether the peer deleted the transport. CONTROL: a new session owes nothing.
/// Turned red by a deletion read under the requests' lock, or by a raise or a take that leaves the word
/// as it stood (`OutOfBand::left` not called), whose loop then never sees the request, or sees
/// one it already took at every step after.
#[test]
fn a_staged_request_is_owed_until_the_loop_takes_it() {
    let (actions, _link) = bundle();
    let holds = holds_in(|| assert!(!actions.out_of_band_owed(), "CONTROL: nothing staged"));
    assert_eq!(holds, 0, "asked at every step, under no lock");
    actions.request_congestion_close();
    assert!(actions.out_of_band_owed(), "the request is owed");
    assert!(actions.out_of_band_owed(), "and stays owed while untaken");
    assert!(actions.take_congestion_close(), "the loop takes it");
    assert!(
        !actions.out_of_band_owed(),
        "a taken request is owed no more"
    );
    assert!(!actions.take_congestion_close(), "and is taken once");
}

/// A bundle the heap has no room for is refused, whichever of its three pointers (the link's
/// half, the kernel's half, the handle) is the one refused, and what it was handed is let go of.
/// Turned red by `new_generic` answering a bundle past a refused half, or by `build` keeping
/// the sink past the refusal.
#[test]
fn a_bundle_the_heap_has_no_room_for_is_refused() {
    let link = Arc::new(CountingLink::default());
    for room in 0..3 {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let made = with_room(room, || {
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
        });
        assert!(
            matches!(made, Err(HeapRefused)),
            "room for {room} pointers of three is a refused bundle"
        );
        assert_eq!(
            Arc::strong_count(&link),
            1,
            "the refused bundle lets the sink go"
        );
    }
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let made = with_room(3, || {
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
    });
    assert!(made.is_ok(), "room for all three pointers is the bundle");
}

/// The transmit half of a link is made over its driver alone, with no session: closed to data
/// sends, its line silent and its batches bare, and a write through it reaches the driver it was
/// made over, which it lets go of when it goes. Turned red by `LinkTx::new` opening the send
/// gate, marking the line or compressing before an establishment settles them, by a hold that
/// resolves another driver, or by a half that keeps its driver past its drop.
#[test]
fn a_link_transmit_half_is_made_without_a_session() {
    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    #[cfg(feature = "transport-stats")]
    let tx = crate::transport_tx::LinkTx::<PlainRuntime>::new(sink, None);
    #[cfg(not(feature = "transport-stats"))]
    let tx = crate::transport_tx::LinkTx::<PlainRuntime>::new(sink);
    assert!(
        !tx.transport_available.is_open(),
        "no data leaves before an establishment"
    );
    #[cfg(feature = "transport-keepalive")]
    assert!(!tx.transmitted.spoke(), "the line has not spoken");
    #[cfg(feature = "transport-compression")]
    assert!(
        !tx.compresses_batches(),
        "a batch is bare before an establishment"
    );
    assert_eq!(
        tx.hold()
            .expect("a link just placed resolves")
            .send_blocking(&[0x04], Reliability::Reliable),
        LinkSendOutcome::Sent
    );
    assert_eq!(
        link.written.load(Ordering::SeqCst),
        1,
        "the write reached the driver the half was made over"
    );
    drop(tx);
    assert_eq!(Arc::strong_count(&link), 1, "the half lets its driver go");
}

/// A send through a handle whose link was retired is answered as one whose writer is gone: the
/// retired link is handed nothing, the send gate closes, and the next send is refused before it
/// is written. Turned red by a send that reaches a link without resolving its place
/// (`LinkTx::hold`), or by a stale resolve answered as anything but `WriterGone`.
#[cfg(all(
    feature = "codec-push",
    not(feature = "tx-lend-only"),
    not(feature = "transport-batching")
))]
#[test]
fn a_send_through_a_stale_handle_is_writer_gone_and_closes_the_gate() {
    use crate::send_wire_error::SendWireError;
    let (actions, link) = bundle();
    actions.open_without_handshake();
    assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
    let written = link.written.load(Ordering::SeqCst);
    assert!(written > 0, "the live link is written");

    assert!(
        actions.link.tx.place().retire(),
        "the row's live link retired"
    );
    let _ = actions.send_push_literal("a/b", b"x", true);
    assert_eq!(
        link.written.load(Ordering::SeqCst),
        written,
        "the retired link is handed nothing"
    );
    assert!(
        !actions.link.tx.transport_available.is_open(),
        "the stale resolve closed the send gate"
    );
    assert_eq!(
        actions.send_push_literal("a/b", b"x", true),
        Err(SendWireError::TransportUnavailable),
        "the next send is refused before it is written"
    );
}

/// Each frame the session handed its link that the link did not write is counted on the link,
/// and a written one is not: a frame the driver dropped as past what one write holds, which leaves
/// the link open, and a frame handed over once the link was retired, whose writer reads as gone.
/// Handed straight to the seam every frame leaves by, so no window or gate of a send stands
/// between. Turned red by a cause the emit does not count, or by a written frame counted.
#[cfg(all(feature = "link-loss-count", feature = "codec-push", wz_emits_bytes))]
#[test]
fn a_frame_the_link_did_not_write_is_counted_lost_on_it() {
    let (actions, link) = bundle();
    let emit = || {
        actions.tx.emit_on_link(
            &actions.link.tx,
            &[0x04],
            None,
            Reliability::Reliable,
            crate::qos::Priority::Data,
            crate::transport_tx::Handover::Queued,
            crate::transport_tx::RouteGroup::default(),
        );
    };
    emit();
    assert_eq!(link.written.load(Ordering::SeqCst), 1, "CONTROL: written");
    assert_eq!(
        actions.link_lost_frames_at(0),
        Some(0),
        "a written frame is not lost"
    );
    assert_eq!(
        actions.link_lost_frames_at(1),
        None,
        "the session has one link"
    );

    actions.open_without_handshake();
    link.oversize.store(true, Ordering::SeqCst);
    emit();
    assert_eq!(link.written.load(Ordering::SeqCst), 1, "nothing written");
    assert_eq!(
        actions.link_lost_frames_at(0),
        Some(1),
        "the frame the driver dropped"
    );
    assert!(
        actions.link.tx.transport_available.is_open(),
        "a frame past one write leaves the link open"
    );

    link.oversize.store(false, Ordering::SeqCst);
    assert!(actions.link.tx.place().retire(), "the live link retired");
    emit();
    assert_eq!(
        actions.link_lost_frames_at(0),
        Some(2),
        "the frame handed to a writer gone"
    );
    assert!(
        !actions.link.tx.transport_available.is_open(),
        "the writer gone closed the send gate"
    );
}

/// A link that dropped a write because its writer is gone is closed to the session's data sends, as
/// every later write would be dropped alike, and one that dropped it for any other cause stays
/// open, as it may write the next. Handed straight to the seam every frame leaves by, over a link
/// that drops every write for the one cause. Turned red by an arm of the disposition
/// (`TransportTx::told`) that closes the gate for another cause, or by one of a gone writer that
/// leaves it open.
#[cfg(wz_emits_bytes)]
#[test]
fn a_dropped_write_closes_the_send_gate_only_where_the_writer_is_gone() {
    struct Dropping(LinkDropCause);
    impl BoxedLinkDriver for Dropping {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Dropped(self.0)
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    for (cause, stays_open) in [
        (LinkDropCause::WriterGone, false),
        (LinkDropCause::Oversize, true),
        (LinkDropCause::NoTxSlot, true),
        (LinkDropCause::NoRoom, true),
        (LinkDropCause::Refused, true),
    ] {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(Dropping(cause));
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.open_without_handshake();
        actions.tx.emit_on_link(
            &actions.link.tx,
            &[0x04],
            None,
            Reliability::Reliable,
            crate::qos::Priority::Data,
            crate::transport_tx::Handover::Queued,
            crate::transport_tx::RouteGroup::default(),
        );
        assert_eq!(
            actions.link.tx.transport_available.is_open(),
            stays_open,
            "{cause:?}"
        );
    }
}

/// What a client's bundle under `send-without-link = value`, or that of a session of role
/// `whatami`, answers each write its link failed, in turn: a put outside a window, a flush and a
/// stop of a window that holds one, an interest asked once and one that stands. And the ids of the
/// interests its replay then holds for the next link, none in a build that keeps no replay.
#[cfg(all(
    feature = "codec-push",
    feature = "transport-batching",
    feature = "declare-interest",
    not(feature = "tx-lend-only")
))]
fn failed_writes(
    whatami: WhatAmI,
    value: crate::policy::SendWithoutLink,
) -> (
    [Result<(), crate::send_wire_error::SendWireError>; 5],
    vec::Vec<u64>,
) {
    let link = Arc::new(CountingLink::default());
    let mut params = params();
    params.whatami = whatami;
    params
        .policy
        .select_send_without_link(value)
        .expect("a test build's domain holds both values");
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        sink_of(&link),
        params,
        StillClock,
    )
    .expect("the heap has room");
    actions.open_without_handshake();
    let windowed = |end: &dyn Fn() -> Result<(), crate::send_wire_error::SendWireError>| {
        link.oversize.store(false, Ordering::SeqCst);
        actions.batch_start().expect("a window opens");
        actions
            .send_push_literal("a/b", b"x", true)
            .expect("it waits in the window");
        link.oversize.store(true, Ordering::SeqCst);
        end()
    };
    let flushed = windowed(&|| actions.batch_flush());
    let stopped = windowed(&|| actions.batch_stop());
    let asked = actions.send_interest_liveliness_get(1, 0, Some("a/b"));
    let stood = actions.send_interest_liveliness_subscriber(2, false, 0, Some("a/b"));
    let put = actions.send_push_literal("a/b", b"x", true);
    let replayed = actions
        .declaration_cache_snapshot()
        .iter()
        .filter_map(crate::reconnect::CachedDeclaration::interest_id)
        .collect();
    ([put, flushed, stopped, asked, stood], replayed)
}

/// A client under `refuse` answers each write its link failed whose caller waits for the answer,
/// the link left open by the failure: a put, a flush, the end of a window, an interest asked once
/// and one that stands. Neither interest is kept for the link that comes next, so the peer of that
/// one is asked nothing the caller was told failed: zenoh-pico answers a liveliness subscriber's
/// failed Interest so and lets go of the subscriber (`vendor/zenoh-pico/src/net/liveliness.c` @
/// `res = _Z_ERR_TRANSPORT_TX_FAILED;`), and keeps for its reconnect what was sent alone
/// (`vendor/zenoh-pico/src/net/primitives.c` @ `_z_cache_declaration(zn, n_msg);`). A peer under
/// `refuse` answers the put and the window's so, and its interests as sent, both kept. The
/// CONTROL is the same writes of a client under `accept`, which answer as sent and keep both
/// interests. Turned red by a failure read off the link's gate, which stays open here, by one that
/// is swallowed, by a peer's interest answered as a client's (`LossAnswer::ToClient`), or by a
/// refused interest its replay keeps (`SessionLinkActions::record_and_send`).
#[cfg(all(
    feature = "codec-push",
    feature = "transport-batching",
    feature = "declare-interest",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_client_answers_each_write_its_link_failed() {
    use crate::policy::SendWithoutLink;
    use crate::send_wire_error::SendWireError;
    let failed = Err(SendWireError::TransportUnavailable);
    assert_eq!(
        failed_writes(WhatAmI::Client, SendWithoutLink::Refuse),
        ([failed; 5], vec![])
    );
    let kept = if cfg!(feature = "session-reconnect") {
        vec![1, 2]
    } else {
        vec![]
    };
    assert_eq!(
        failed_writes(WhatAmI::Client, SendWithoutLink::Accept),
        ([Ok(()); 5], kept.clone()),
        "CONTROL: a client under accept"
    );
    assert_eq!(
        failed_writes(WhatAmI::Peer, SendWithoutLink::Refuse),
        ([failed, failed, failed, Ok(()), Ok(())], kept),
        "a peer's put and window, and its interests"
    );
}

/// A reply whose link failed what was written is refused to its queryable whatever the session
/// answers of a put, the link left open by the failure: one in a frame of its own, and an express
/// one that joined an open window and left with its drain. CONTROL: the same reply on the same
/// link before it failed is sent. Turned red by a reply's loss answered as the session's
/// `send-without-link` policy says, which tells its program a reply was sent that no get hears.
#[cfg(all(
    feature = "codec-response",
    feature = "storage-profile",
    feature = "transport-batching",
    not(feature = "tx-lend-only")
))]
#[test]
fn a_reply_its_link_failed_is_told_whatever_the_session_answers_of_a_put() {
    use crate::policy::SendWithoutLink;
    use crate::query_sink::ReplyError;
    use crate::sample::QosLevel;
    use crate::session_actions::SentReply;
    for (whatami, value) in [
        (WhatAmI::Client, SendWithoutLink::Refuse),
        (WhatAmI::Client, SendWithoutLink::Accept),
        (WhatAmI::Peer, SendWithoutLink::Refuse),
    ] {
        for express in [false, true] {
            let link = Arc::new(CountingLink::default());
            let mut params = params();
            params.whatami = whatami;
            params
                .policy
                .select_send_without_link(value)
                .expect("a test build's domain holds both values");
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink_of(&link),
                params,
                StillClock,
            )
            .expect("the heap has room");
            actions.open_without_handshake();
            if express {
                actions.batch_start().expect("a window opens");
            }
            let parts = crate::reply_stage::ReplyParts {
                qos: QosLevel::from_parts(
                    crate::qos::Priority::Data,
                    crate::qos::CongestionControl::Block,
                    express,
                ),
                ..staged_replies::staged("demo/asked", None)
            };
            let case = (whatami, value, express);
            assert_eq!(
                actions.send_reply_or_err(&parts),
                Ok(SentReply::Own),
                "CONTROL: {case:?}"
            );
            link.oversize.store(true, Ordering::SeqCst);
            assert_eq!(
                actions.send_reply_or_err(&parts),
                Err(ReplyError::NoRoom),
                "{case:?}"
            );
        }
    }
}

/// A message the session answered as sent and its link did not carry is counted lost on the link
/// for the link's life: one in a frame the driver dropped, and one dropped for want of room before
/// it entered a frame. A reconnect's placement starts the count again, and leaves the frames the
/// link lost as they were. The CONTROL is the message written, which is not counted. Turned red
/// by a given-up frame or a congestion drop left out of the count, or a count the placement keeps.
#[cfg(all(
    feature = "link-loss-count",
    feature = "codec-push",
    not(feature = "tx-lend-only"),
    not(feature = "transport-batching")
))]
#[test]
fn lost_messages_the_link_did_not_carry_are_counted_for_its_life() {
    let link = Arc::new(CountingLink::default());
    let mut params = params();
    params
        .policy
        .select_send_without_link(crate::policy::SendWithoutLink::Accept)
        .expect("a test build's domain holds both values");
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        sink_of(&link),
        params,
        StillClock,
    )
    .expect("the heap has room");
    actions.open_without_handshake();
    assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
    assert_eq!(
        actions.link_messages_lost_at(0),
        Some(0),
        "CONTROL: a message written is not lost"
    );
    assert_eq!(actions.link_messages_lost_at(1), None, "one link");

    link.oversize.store(true, Ordering::SeqCst);
    assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
    assert_eq!(actions.link_lost_frames_at(0), Some(1), "its frame lost");
    assert_eq!(
        actions.link_messages_lost_at(0),
        Some(1),
        "the message of the frame the driver dropped"
    );
    #[cfg(feature = "link-loss-detail")]
    assert_eq!(
        actions.link_framed_data_lost_at(0),
        Some(1),
        "a put a frame had taken"
    );
    #[cfg(feature = "link-loss-detail")]
    assert_eq!(actions.link_framed_data_lost_at(1), None, "one link");

    link.oversize.store(false, Ordering::SeqCst);
    link.full.store(true, Ordering::SeqCst);
    assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
    assert_eq!(
        actions.link_lost_frames_at(0),
        Some(1),
        "no frame was handed over"
    );
    assert_eq!(
        actions.link_messages_lost_at(0),
        Some(2),
        "the message dropped for want of room"
    );
    #[cfg(feature = "link-loss-detail")]
    assert_eq!(
        actions.link_framed_data_lost_at(0),
        Some(1),
        "which no frame had taken"
    );

    let next = Arc::new(CountingLink::default());
    place_next(&actions, &next);
    assert_eq!(
        actions.link_messages_lost_at(0),
        Some(0),
        "the next life counts from zero"
    );
    #[cfg(feature = "link-loss-detail")]
    assert_eq!(
        actions.link_framed_data_lost_at(0),
        Some(0),
        "for the data a frame had taken too"
    );
    assert_eq!(
        actions.link_lost_frames_at(0),
        Some(1),
        "the frames lost are kept"
    );
}

/// A reconnect's placement moves every send to the next link: the link before it is handed
/// nothing more, and is let go of by the session. Turned red by a send that resolves anything but
/// the generation the placement moved its place to.
#[cfg(all(
    feature = "codec-push",
    not(feature = "tx-lend-only"),
    not(feature = "transport-batching")
))]
#[test]
fn a_placement_moves_every_send_to_the_next_link() {
    let (actions, first) = bundle();
    actions.open_without_handshake();
    assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
    let written = first.written.load(Ordering::SeqCst);
    assert!(written > 0, "the first link is written");

    let next = Arc::new(CountingLink::default());
    place_next(&actions, &next);
    assert!(
        !actions.link.tx.transport_available.is_open(),
        "the vacated link closed the send gate"
    );
    actions.open_without_handshake();
    assert_eq!(actions.send_push_literal("a/b", b"y", true), Ok(()));
    assert_eq!(
        first.written.load(Ordering::SeqCst),
        written,
        "the link placed before is handed nothing more"
    );
    assert!(next.written.load(Ordering::SeqCst) > 0, "the next link is");
    assert_eq!(
        Arc::strong_count(&first),
        1,
        "the session let the first link go"
    );
}

/// The session's ask that its link leave every data frame to its writer outlives the link: it is
/// made of the link live when asked and again of each link placed after, never of a link placed
/// before the ask. Turned red by `link_placed` that does not ask the next link again.
#[test]
fn the_writer_only_ask_is_made_again_of_each_link_placed() {
    let (actions, first) = bundle();
    let live = Arc::new(CountingLink::default());
    place_next(&actions, &live);
    assert_eq!(
        live.writer_only.load(Ordering::SeqCst),
        0,
        "nothing asked yet"
    );

    actions.link_writer_only();
    let later = Arc::new(CountingLink::default());
    place_next(&actions, &later);
    assert_eq!(
        first.writer_only.load(Ordering::SeqCst),
        0,
        "a link placed before the ask"
    );
    assert_eq!(
        live.writer_only.load(Ordering::SeqCst),
        1,
        "the live link is asked"
    );
    assert_eq!(
        later.writer_only.load(Ordering::SeqCst),
        1,
        "a link placed after is asked too"
    );
}

/// The facts of a placed link are written through its place's hold: the link's own while it is
/// live, the facts of no link once it was retired, whether the facts are made there or written
/// over those of a link before. Turned red by `PlacedFacts::placed_in` or `place_in` reading
/// anything but the place's resolve, or by `place_in` leaving the retired link's facts.
#[test]
fn a_places_facts_are_its_links_and_none_once_retired() {
    use crate::link::LinkKind;
    use crate::link_facts::PlacedFacts;
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> =
        Arc::new(BoundLink::new(512, ("here", "there"), LinkKind::Tcp));
    let place = <PlainRuntime>::place_link(sink);
    let placed = PlacedFacts::<PlainRuntime>::placed_in(&place);
    assert_eq!(placed.words().rx_capacity(), 512, "the link's bound");
    assert_eq!(
        placed.words().kind(),
        Some(LinkKind::Tcp),
        "the link's kind"
    );
    assert!(place.retire());
    placed.place_in(&place);
    assert_eq!(placed.words().rx_capacity(), 0, "no link receives nothing");
    assert_eq!(placed.words().kind(), None, "no link names no kind");
    let made = PlacedFacts::<PlainRuntime>::placed_in(&place);
    assert_eq!(made.words().rx_capacity(), 0, "made over no link");
    assert_eq!(made.words().kind(), None);
}

/// A session's link subject is asked of the link in its place: the link's own while it is live,
/// none once the link was retired, since no placement keeps a copy of it. Turned red by a subject
/// copied at the placement and read after the link it came from left the place.
#[test]
fn a_sessions_link_subject_is_the_placed_links_and_none_once_retired() {
    use crate::link::LinkKind;
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> =
        Arc::new(BoundLink::new(512, ("here", "there"), LinkKind::Tcp));
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
            .expect("the heap has room");
    let kind = || actions.with_link_subject(|subject| subject.and_then(|subject| subject.kind));
    assert_eq!(kind(), Some(LinkKind::Tcp), "the live link's");
    assert!(actions.link.tx.place().retire());
    assert_eq!(kind(), None, "no link, no subject");
}

/// A link of the session is one a locator would repeat where it carries the priorities the locator
/// states and delivers as it would: by `rel=` where the locator states it, whatever its link, and by
/// its scheme's link where it does not. A band is one priority or a range of them, one that does
/// not read is none, and the links that joined the session's count as its first does. Turned red by
/// a comparison of the band or the reliability alone, by `rel=` passed over, or by a scheme read as
/// another's link.
#[cfg(all(
    feature = "transport-multilink",
    feature = "session-extqos",
    feature = "session-unicast",
    not(feature = "tx-lend-only"),
    feature = "codec-init-body",
    feature = "session-unicast-open"
))]
#[test]
fn a_locator_repeats_a_link_of_its_priorities_and_reliability() {
    use crate::link::LinkKind;
    let over = |kind: LinkKind| {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(BoundLink::new(512, ("here", "there"), kind));
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
            .expect("the heap has room")
    };
    let banded = |stated: &str| {
        crate::extqos::qos_link_from_metadata(stated)
            .expect("reads")
            .expect("stated")
            .priorities
    };
    let actions = over(LinkKind::Tcp);
    let hold = |cases: &[(&str, bool)]| {
        for (locator, held) in cases {
            assert_eq!(actions.holds_link_as(locator), *held, "{locator}");
        }
    };
    hold(&[
        ("tcp/127.0.0.1:7447", true),
        ("tcp/127.0.0.2:7447", true),
        ("tls/127.0.0.3:7447", true),
        ("ws/127.0.0.4:7447", true),
        ("quic/127.0.0.1:7447", true),
        ("unixsock-stream//tmp/wz-peer.sock", true),
        ("udp/127.0.0.1:7447", false),
        ("udp/127.0.0.1:7447?rel=1", true),
        ("serial//dev/ttyUSB0#baudrate=115200", false),
        ("tcp/127.0.0.1:7447?rel=0", false),
        ("quic/127.0.0.1:7447?rel=0", false),
        ("tcp/127.0.0.1:7447?prio=3", false),
        ("tcp/127.0.0.1:7447?prio=9", true),
        ("tcp/127.0.0.1:7447?prio=1-4-6", true),
    ]);
    actions.set_link_priority_range(banded("prio=3"));
    hold(&[
        ("tcp/127.0.0.1:7447", false),
        ("tcp/127.0.0.1:7447?prio=3-3", true),
        ("udp/127.0.0.1:7447?prio=3", false),
        ("tcp/127.0.0.1:7447?prio=1-4", false),
    ]);
    let joined = over(LinkKind::Udp);
    joined.set_link_priority_range(banded("prio=1-4"));
    actions
        .links
        .lock()
        .unwrap()
        .extend([actions.link.clone(), joined.link.clone()]);
    hold(&[
        ("tcp/127.0.0.1:7447?prio=3", true),
        ("udp/127.0.0.1:7447?prio=1-4", true),
        ("tcp/127.0.0.1:7447?prio=1-4", false),
        ("udp/127.0.0.1:7447?prio=3", false),
    ]);
}

/// A link whose receive bound the test moves after the link is placed, named by its two ends and
/// its subject's kind.
struct BoundLink {
    rx: AtomicUsize,
    ends: (&'static str, &'static str),
    subject: crate::link::LinkSubject,
}

impl BoundLink {
    fn new(rx: usize, ends: (&'static str, &'static str), kind: crate::link::LinkKind) -> Self {
        Self {
            rx: AtomicUsize::new(rx),
            ends,
            subject: crate::link::LinkSubject {
                kind: Some(kind),
                ..crate::link::LinkSubject::UNKNOWN
            },
        }
    }
}

impl BoxedLinkDriver for BoundLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: crate::link::CloseWait) {}

    fn link_rx_capacity(&self) -> usize {
        self.rx.load(Ordering::SeqCst)
    }

    fn link_ends(&self) -> Option<crate::link::LinkEnds<'_>> {
        Some(crate::link::LinkEnds::named(
            crate::link::LinkKind::UnixsockStream,
            self.ends.0,
            self.ends.1,
        ))
    }

    fn link_subject(&self) -> Option<&crate::link::LinkSubject> {
        Some(&self.subject)
    }
}

/// A link over a TCP connection, read as `connection` when it was made.
struct TcpLink(Option<crate::session_init_params::TcpConnection>);

impl BoxedLinkDriver for TcpLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: crate::link::CloseWait) {}

    fn tcp_connection(&self) -> Option<crate::session_init_params::TcpConnection> {
        self.0
    }
}

/// A session over a TCP connection advertises the batch its ABI's rule gives the connection, as
/// zenoh's link sizes its MTU off its socket before either Init: half the MSS a Linux loopback's
/// accepting socket reads, 32,768, makes 49,152 under zenoh's rule, a platform that reads no MSS
/// leaves the widest batch less the IPv6 headers, and zenoh-pico's rule keeps the widest batch. A
/// link over no TCP connection keeps the configured batch (CONTROL). Turned red by
/// `own_batch_advertisement` reading the link's receive bound alone.
#[cfg(feature = "tcp-mss-batch")]
#[test]
fn a_tcp_link_bounds_the_advertised_batch_by_the_sessions_rule() {
    use crate::session_init_params::{TcpConnection, TcpLinkMtu, TcpMss};
    let advertised = |link: TcpLink, rule: TcpLinkMtu| {
        let mut params = params();
        params.batch_size = u16::MAX;
        params.link_rx.tcp_mtu = rule;
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(link);
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room")
            .own_batch_advertisement()
    };
    let loopback = TcpLink(Some(TcpConnection {
        v6: false,
        mss: TcpMss::Read(32_768),
    }));
    let unread_v6 = TcpLink(Some(TcpConnection {
        v6: true,
        mss: TcpMss::Unread,
    }));
    assert_eq!(
        advertised(TcpLink(None), TcpLinkMtu::HalfMssMultiple),
        u16::MAX,
        "CONTROL: a link over no TCP connection"
    );
    assert_eq!(advertised(loopback, TcpLinkMtu::HalfMssMultiple), 49_152);
    assert_eq!(advertised(unread_v6, TcpLinkMtu::HalfMssMultiple), 65_475);
    let loopback = TcpLink(Some(TcpConnection {
        v6: false,
        mss: TcpMss::Read(32_768),
    }));
    assert_eq!(
        advertised(loopback, TcpLinkMtu::Widest),
        u16::MAX,
        "zenoh-pico's rule"
    );
}

/// A build that carries no rule over the connection advertises the configured batch on a link whose
/// connection would have bounded it under zenoh's (49,152), as zenoh-pico does, and bounds it by
/// what the link receives all the same (CONTROL: the link's bound is read). Turned red by a default
/// rule, or an advertisement, that reads the connection in such a build.
#[cfg(not(feature = "tcp-mss-batch"))]
#[test]
fn a_tcp_link_bounds_no_batch_in_a_build_without_the_rule() {
    use crate::session_init_params::{TcpConnection, TcpMss};
    let advertised = |sink: Arc<dyn BoxedLinkDriver + Send + Sync>| {
        let mut params = params();
        params.batch_size = u16::MAX;
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
            .expect("the heap has room")
            .own_batch_advertisement()
    };
    let loopback = TcpLink(Some(TcpConnection {
        v6: false,
        mss: TcpMss::Read(32_768),
    }));
    assert_eq!(advertised(Arc::new(loopback)), u16::MAX);
    assert_eq!(advertised(Arc::new(NarrowLink)), 256, "CONTROL");
}

/// A link that receives at most 256 bytes a batch.
#[cfg(not(feature = "tcp-mss-batch"))]
struct NarrowLink;

#[cfg(not(feature = "tcp-mss-batch"))]
impl BoxedLinkDriver for NarrowLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: crate::link::CloseWait) {}

    fn link_rx_capacity(&self) -> usize {
        256
    }
}

/// The source end of `actions`' link, as the session holds it.
fn held_src(
    actions: &SessionLinkActions<PlainRuntime, StillClock>,
) -> Option<alloc::string::String> {
    actions.with_link_ends(|ends| {
        ends.map(|ends| match ends.src {
            crate::link::LinkEnd::Named(name) => alloc::string::String::from(name),
            crate::link::LinkEnd::Ip(at) => alloc::format!("{at}"),
        })
    })
}

/// The facts a session reads of its link are written where the link is placed, and only a
/// placement writes them: a driver whose answer moves later is not asked again, and the facts of
/// the next link a reconnect places are read from there on. Its ends and its subject are asked of
/// the link in the place, so they are the next link's once the reconnect replaced the link there.
/// Turned red by a fact read through the driver (`own_batch_advertisement` asking
/// `link_rx_capacity` again), by `link_placed` leaving any of the first link's facts in
/// place, or by an end or the subject read from anything but the link in the place.
#[test]
fn a_reconnect_rewrites_the_facts_the_session_reads_of_its_link() {
    use crate::link::LinkKind;
    let first = Arc::new(BoundLink::new(
        512,
        ("first-local", "first-peer"),
        LinkKind::Tcp,
    ));
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = first.clone();
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
            .expect("the heap has room");
    assert_eq!(
        actions.own_batch_advertisement(),
        512,
        "the link's bound caps the configured 1024"
    );

    assert_eq!(held_src(&actions).as_deref(), Some("first-local"));
    assert_eq!(actions.link_kind(), Some(LinkKind::Tcp));
    assert_eq!(
        actions.with_link_subject(|subject| subject.and_then(|subject| subject.kind)),
        Some(LinkKind::Tcp)
    );

    first.rx.store(128, Ordering::SeqCst);
    assert_eq!(
        actions.own_batch_advertisement(),
        512,
        "the facts copied at the placement, not the driver's answer now"
    );

    let next: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(BoundLink::new(
        256,
        ("next-local", "next-peer"),
        LinkKind::Udp,
    ));
    actions.vacate_link();
    assert!(
        actions.link.tx.place().try_replace(next).is_ok(),
        "no send holds the link"
    );
    actions.link_placed();
    assert_eq!(
        actions.own_batch_advertisement(),
        256,
        "the reconnect's link from here on"
    );
    assert_eq!(
        held_src(&actions).as_deref(),
        Some("next-local"),
        "its ends, the link's in the place"
    );
    assert_eq!(actions.link_kind(), Some(LinkKind::Udp), "its kind");
    assert_eq!(
        actions.with_link_subject(|subject| subject.and_then(|subject| subject.kind)),
        Some(LinkKind::Udp),
        "its subject"
    );
    assert_eq!(
        actions.link_endpoints_all().len(),
        1,
        "one link, the one placed last"
    );
}

/// A reopen of a session with a link still live is a no-op of what its links share: the link
/// stays live and the numbers go on, since a survivor's peer holds each channel to them. Once the
/// last link is gone the reopen numbers the session from its origin again. Turned red by a reset
/// that reaches the numbers under a live link, or one that misses them once none is.
#[cfg(all(feature = "transport-multilink", feature = "session-reconnect"))]
#[test]
fn reset_for_reopen_preserves_shared_sn_while_a_link_is_live() {
    let mut params = params();
    params.initial_sn = 42;
    let link = Arc::new(CountingLink::default());
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        sink_of(&link),
        params,
        StillClock,
    )
    .expect("the heap has room");
    actions.register_first_link(actions.link.clone());
    actions.enter_established();
    let next = || {
        let mask = crate::sn::mask_from_res(2);
        actions.next_outbound_frame_sn(crate::qos::Priority::DEFAULT, true, mask)
    };
    assert_eq!([next(), next()], [42, 43]);

    actions.reset_for_reopen(actions.kernel_peer());
    assert_eq!(actions.live_link_count(), 1, "the survivor stays live");
    assert_eq!(next(), 44, "and its numbers go on");

    assert_eq!(actions.del_link(&actions.link), 0, "the last link is gone");
    actions.reset_for_reopen(actions.kernel_peer());
    assert_eq!(next(), 42, "numbered from the origin again");
}

/// An Init states the widths its session's parameters carry and a batch no wider than its link
/// receives, as zenoh caps its own (`io/zenoh-transport/src/unicast/establishment/open.rs` @
/// `.min(link_unicast.config.batch.mtu)`), and a peer's larger batch leaves the session the one it
/// stated. Turned red by an Init that writes one width whatever the parameters say, or the
/// configured 1024, which a peer would send and the link could not receive.
#[cfg(all(feature = "alloc", feature = "codec-init-body"))]
#[test]
fn an_init_states_its_sessions_widths_and_the_batch_its_link_receives() {
    use crate::ext_chain_role::ExtChainRole;
    for code in 0..=3u8 {
        let mut params = params();
        params.seq_num_res = crate::policy::SnResolution::from_wire_code(code);
        let link: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(BoundLink::new(
            256,
            ("near", "far"),
            crate::link::LinkKind::Tcp,
        ));
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(link, params, StillClock)
                .expect("the heap has room");
        // The header, the version and the role stand before the zid, and the sizes behind it.
        let sizes = 3 + 4..3 + 4 + 3;
        let widths = code | 2 << 2;
        for (is_ack, role) in [
            (false, ExtChainRole::InitSyn),
            (true, ExtChainRole::InitAck),
        ] {
            let init = actions
                .encode_init_with_role(is_ack, None, role)
                .expect("encodes");
            assert_eq!(
                init[sizes.clone()],
                [widths, 0, 1],
                "{role:?} of width {code}"
            );
        }
        assert!(actions.init_ack_caps_acceptable(Some(widths)));
        actions.set_peer_init_caps(Some(crate::peer_init_caps::PeerInitCaps::from_init_body(
            Some((widths, u16::MAX)),
        )));
        assert_eq!(actions.negotiated_batch_mtu(), 256);
    }
}

/// A session opens its link's stats slot under the locators of the ends the link names, and a
/// link that names none gets no slot. Turned red by `LinkSeed::open` reading the ends from
/// anything but the link in the session's place.
#[cfg(feature = "transport-stats")]
#[test]
fn a_link_that_names_its_ends_opens_a_stats_slot() {
    let named: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(BoundLink::new(
        512,
        ("stats-local", "stats-peer"),
        crate::link::LinkKind::Tcp,
    ));
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(named, params(), StillClock)
            .expect("the heap has room");
    assert!(
        actions.link.tx.stats_slot().is_some(),
        "a slot under the link's ends"
    );

    let (unnamed, _link) = bundle();
    assert!(
        unnamed.link.tx.stats_slot().is_none(),
        "no slot for a link that names no ends"
    );
}

/// A session made for a host that keeps no registry makes no partition of one, under a filter list
/// too, and its link no slot. The CONTROL is the same link in a session made with nothing said,
/// which has both. Turned red by `LinkSeed::open` opening the link whatever `MadeIn` says.
#[cfg(all(feature = "transport-stats", not(feature = "session-slot")))]
#[test]
fn a_session_no_registry_reads_makes_no_partition_for_its_link() {
    let filters = || {
        crate::stats_registry::StatsKeyFilters::new(vec![alloc::string::String::from("demo/**")])
            .expect("one filter")
    };
    let made = |made_in| {
        let named: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(BoundLink::new(
            512,
            ("stats-local", "stats-peer"),
            crate::link::LinkKind::Tcp,
        ));
        let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic_made_in(
            named,
            params(),
            StillClock,
            made_in,
        )
        .expect("the heap has room");
        assert_eq!(actions.set_stats_key_filters(filters()), Ok(()));
        (
            actions.tx.metrics(|_| ()).is_some(),
            actions.link.tx.stats_slot().is_some(),
            actions.stats_metrics() == crate::stats_registry::TransportMetrics::default(),
        )
    };
    assert_eq!(
        made(super::MadeIn::default()),
        (true, true, false),
        "CONTROL: a partition, and the link's slot in it"
    );
    assert_eq!(
        made(super::MadeIn::default().unregistered()),
        (false, false, true),
        "neither, read as an empty partition"
    );
}

/// A link that names no ends until its peer is bound, as an accepting datagram link names none
/// until the first `InitSyn` it hands over.
#[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
struct AcceptingLink {
    bound: core::sync::atomic::AtomicBool,
}

#[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
impl BoxedLinkDriver for AcceptingLink {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: crate::link::CloseWait) {}

    fn link_ends(&self) -> Option<crate::link::LinkEnds<'_>> {
        self.bound.load(Ordering::SeqCst).then(|| {
            crate::link::LinkEnds::named(
                crate::link::LinkKind::UnixsockStream,
                "accepted-local",
                "accepted-peer",
            )
        })
    }
}

/// An accepting link names its ends once the peer's `InitSyn` bound it, after the session was
/// made over it: the session reads them at that `InitSyn`, so it names the link it accepted.
/// CONTROL: no ends are held where the link was placed. Turned red by an `InitSyn` arm that
/// leaves the ends the placement copied.
#[cfg(all(feature = "codec-init-body", feature = "session-unicast-accept"))]
#[test]
fn an_accepting_link_s_ends_are_read_at_the_init_syn_that_bound_it() {
    use wz_codecs::wire_const::{FLAG_T_INIT_S, PROTOCOL_VERSION, T_MID_INIT};

    let link = Arc::new(AcceptingLink {
        bound: core::sync::atomic::AtomicBool::new(false),
    });
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let actions =
        SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
            .expect("the heap has room");
    assert_eq!(
        held_src(&actions),
        None,
        "CONTROL: the link named no ends where it was placed"
    );
    // The link binds its peer as it hands the InitSyn over: role peer (wire 1) and a 4-byte zid,
    // then the size block.
    link.bound.store(true, Ordering::SeqCst);
    let init_syn = vec![
        FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31,
        0xB0,
        0xB1,
        0xB2,
        0xB3,
        0x00,
        0x00,
        0x00,
    ];
    actions
        .handle_inbound(&init_syn)
        .expect("the InitSyn decodes");
    assert_eq!(
        held_src(&actions).as_deref(),
        Some("accepted-local"),
        "the ends the link named once bound"
    );
}

/// The machine's open and close of the link are intents of the step: the action bodies record
/// them and do no I/O, and the holder carries them out after the step, once, the open before the
/// close. Turned red by an action body that opens or closes the link itself, or by a carry that
/// leaves an intent for the next.
#[test]
fn the_link_s_open_and_close_are_intents_carried_out_after_the_step() {
    use crate::session_actions::SessionActionsBinding;
    use crate::session_fsm_unicast::SessionFsmUnicastActions;

    let (actions, link) = bundle();
    let mut binding =
        SessionActionsBinding::<PlainRuntime, StillClock>::new(Arc::clone(&actions), NoEntropy);
    binding.link_driver_open();
    binding.release_link();
    assert_eq!(
        (
            link.opened.load(Ordering::SeqCst),
            link.closed.load(Ordering::SeqCst)
        ),
        (0, 0),
        "the actions recorded the open and the close and did neither"
    );

    binding.carry_link_intents();
    assert_eq!(
        (
            link.opened.load(Ordering::SeqCst),
            link.closed.load(Ordering::SeqCst)
        ),
        (1, 1),
        "the holder carried out each once"
    );

    actions.carry_link_intents();
    assert_eq!(
        (
            link.opened.load(Ordering::SeqCst),
            link.closed.load(Ordering::SeqCst)
        ),
        (1, 1),
        "a carry takes what it carried out: nothing is left for the next"
    );
}

/// A face's read raises the hold of its replies only in a build with `query-replies-with-final`:
/// without it, as the zenoh-pico preset builds the session core, the hold answers that it raised
/// nothing, so each reply leaves as it is made and the Final after them. With it the first hold
/// raises the replies' window, a second leaves it to the first, and the release lowers it so the
/// next hold raises it again. Turned red by a `hold_replies` that raises the window whatever the
/// build (`REPLIES_HOLD`), or by a release that leaves it raised.
#[cfg(feature = "transport-batching")]
#[test]
fn the_reply_hold_is_raised_only_with_its_switch() {
    let switched = cfg!(feature = "query-replies-with-final");
    let (actions, _link) = bundle();
    let raised = actions.hold_replies();
    assert_eq!(raised, switched, "the first hold");
    assert!(!actions.hold_replies(), "a second hold raises nothing");
    actions.release_replies(raised);
    let again = actions.hold_replies();
    assert_eq!(again, switched, "a hold after the release");
    actions.release_replies(again);
}

/// A face whose queue does not hold replies for their Final (`TxQueueConf::replies_with_final`
/// false: pico's queue under the `query-replies-with-final` policy off) raises no hold whatever
/// the build, so each reply leaves as it is made. The CONTROL is the queue that holds them, which
/// raises the hold where the build has the switch. Turned red by a `hold_replies` that reads the
/// build alone.
#[cfg(feature = "transport-batching")]
#[test]
fn a_queue_that_holds_no_replies_raises_no_hold() {
    let switched = cfg!(feature = "query-replies-with-final");
    for holds in [true, false] {
        let link = Arc::new(CountingLink::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let mut params = params();
        params.tx_queue.replies_with_final = holds;
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        let raised = actions.hold_replies();
        assert_eq!(
            raised,
            switched && holds,
            "the hold of a queue whose replies_with_final is {holds}"
        );
        actions.release_replies(raised);
    }
}

/// A link stated unbatched opens no window, whoever asks: the program's window, a burst's and the
/// hold of the replies each answer that they opened nothing, so a put sent inside the program's
/// window leaves as its own frame at once. The CONTROL is the same link before the statement,
/// whose window holds the put. Turned red by a `TxConduits::set_window` that opens a window on an
/// unbatched link, or a `state_unbatched` that raises nothing.
#[cfg(all(
    feature = "link-settings",
    feature = "transport-batching",
    feature = "codec-push"
))]
#[test]
fn an_unbatched_link_opens_no_window_whoever_asks() {
    let put = |actions: &SessionLinkActions<PlainRuntime, StillClock>, n: u8| {
        assert_eq!(
            actions.send_push_literal("home/unbatched", &[0xD0 | n; 4], true),
            Ok(())
        );
    };
    // A session that writes in lent slots alone sends through one.
    let lends = cfg!(feature = "tx-lend-only");
    let (control, control_link) = bundle();
    control_link.lends.store(lends, Ordering::SeqCst);
    control.enter_established();
    assert!(!control.unbatched());
    assert_eq!(control.batch_start(), Ok(()));
    let before = control_link.written.load(Ordering::SeqCst);
    put(&control, 0);
    assert_eq!(
        control_link.written.load(Ordering::SeqCst),
        before,
        "CONTROL: the window holds the put"
    );
    assert_eq!(control.batch_stop(), Ok(()));

    let (actions, link) = bundle();
    link.lends.store(lends, Ordering::SeqCst);
    actions.state_unbatched();
    assert!(actions.unbatched());
    actions.enter_established();
    assert_eq!(actions.batch_start(), Ok(()), "asked, as the program asks");
    let before = link.written.load(Ordering::SeqCst);
    put(&actions, 1);
    put(&actions, 2);
    assert_eq!(
        link.written.load(Ordering::SeqCst) - before,
        2,
        "each put its own frame, at once"
    );
    assert!(!actions.hold_replies(), "no hold of the replies opens");
    assert_eq!(actions.batch_stop(), Ok(()));
    assert_eq!(
        link.written.load(Ordering::SeqCst) - before,
        2,
        "nothing was held"
    );
}

/// A query's `Final` written with the default QoS, the one zenoh-pico's carries, beside another
/// sender on the same conduit, under a queue that drops a message that may be dropped at once
/// behind a sender (`HeldDrop::DropAtOnce`), in every schedule of the two senders: a queue that
/// sends every Final as one that may not be dropped (`TxQueueConf::answers_block`, pico's) has it
/// wait for a holder it meets, so both reach the link in each of them; one that sends it by the
/// QoS it carries (zenoh's) drops it where it meets the holder, which some schedule does: the
/// CONTROL that the search holds the conduit in front of it. The other sender's Final blocks, and
/// its body is a point where the search may run the first. Turned red by a Final routed by its
/// written QoS alone (`SessionLinkActions::send_response_final`).
#[cfg(all(feature = "codec-response-final", feature = "model"))]
#[test]
fn a_final_sent_blocking_waits_for_its_held_conduit_where_one_that_drops_is_dropped() {
    use crate::qos::CongestionControl;
    use crate::sample::QosLevel;
    use crate::session_init_params::HeldDrop;
    use wz_host_sync::model::{check, switch_point};
    use wz_host_sync::spawn_fn;

    for blocks in [false, true] {
        let dropped = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&dropped);
        check(move || {
            let link = Arc::new(CountingLink::default());
            let mut params = params();
            params.tx_queue.held_drop = HeldDrop::DropAtOnce;
            params.tx_queue.answers_block = blocks;
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink_of(&link),
                params,
                StillClock,
            )
            .expect("the heap has room");
            actions.enter_established();
            let before = link.written.load(Ordering::SeqCst);
            let sent = Arc::new(AtomicBool::new(false));
            let holder = {
                let (actions, sent) = (Arc::clone(&actions), Arc::clone(&sent));
                spawn_fn(move || {
                    let blocking = QosLevel::DEFAULT.with_congestion(CongestionControl::Block);
                    let holding = |out: &mut crate::tx_buf::Layout<'_>| {
                        switch_point();
                        crate::lent_control::ResponseFinalOf {
                            request_id: 9,
                            qos: blocking,
                        }
                        .write_wire(out)
                    };
                    let len = crate::transport_tx::size_hint(|| {
                        crate::lent_control::response_final_len(9, blocking)
                    });
                    let dispatched = actions.dispatch_network_message_at(
                        super::DispatchStage::FRESH,
                        crate::transport_tx::OutboundMessage::response_final(
                            blocking,
                            true,
                            len,
                            crate::tx_buf::WireWriter::new(&holding),
                        ),
                    );
                    sent.store(dispatched.is_ok(), Ordering::SeqCst);
                })
                .expect("a thread of the model")
            };
            actions.send_response_final(7, QosLevel::DEFAULT);
            holder.join();
            assert!(
                sent.load(Ordering::SeqCst),
                "CONTROL: the other sender's Final was sent"
            );
            let written = link.written.load(Ordering::SeqCst) - before;
            if blocks {
                assert_eq!(written, 2, "a Final that may not be dropped was");
            } else {
                assert!((1..=2).contains(&written), "{written} frames of two Finals");
                counted.fetch_add(2 - written, Ordering::SeqCst);
            }
        });
        assert_eq!(
            dropped.load(Ordering::SeqCst) > 0,
            !blocks,
            "a queue whose answers_block is {blocks}: whether a schedule dropped the Final"
        );
    }
}

/// A sender that may not wait reads the lane bound the established transport's queue took, and
/// none before it is established. Turned red by a lane bounded before the send limits are
/// settled, or by a settle that records another shape than the one the session's parameters
/// give its link's queue.
#[cfg(all(
    feature = "alloc",
    feature = "transport-fragmentation",
    feature = "codec-push"
))]
#[test]
fn a_probe_reads_the_lane_the_established_queue_took() {
    let (actions, _link) = bundle();
    let priorities = || (0..crate::qos::Priority::NUM as u8).map(crate::qos::Priority::from_wire);
    for priority in priorities() {
        assert_eq!(
            actions.tx.lane_bytes(priority),
            usize::MAX,
            "no lane is bounded before the transport is established"
        );
    }
    actions.enter_established();
    let shape = actions.tx_queue_shape();
    for priority in priorities() {
        assert_eq!(actions.tx.lane_bytes(priority), shape.lane_bytes(priority));
    }
    // Every priority keeps its own lane where the sizes differ.
    let mut sized = crate::link::TxQueueShape { qos: true, ..shape };
    for (size, n) in sized.sizes.iter_mut().zip(1..) {
        *size = n;
    }
    actions.tx.shape_lanes(sized);
    for priority in priorities() {
        assert_eq!(actions.tx.lane_bytes(priority), sized.lane_bytes(priority));
    }
}

/// The close of an established link waits for its stack as long as the session's keep-alive
/// interval, as upstream bounds each batch of its drain by it, and not as long as a blocking put
/// waits. Turned red by a shape whose close waits anything but the interval
/// (`SessionLinkActions::tx_queue_shape`).
#[test]
fn an_established_links_close_waits_the_keep_alive_interval() {
    let (actions, _link) = bundle();
    actions.enter_established();
    let interval_us = actions.keepalive_interval_ms() * 1_000;
    assert!(interval_us > 0, "CONTROL: the session keeps its link alive");
    assert_eq!(actions.tx_queue_shape().pipeline.close_wait_us, interval_us);
    assert_ne!(
        interval_us, actions.params.tx_queue.wait_before_close_us,
        "CONTROL: the two waits differ, so the shape read the interval"
    );
}

/// An established link's write waits for its stream as long as a blocking send waits for room:
/// within what the lease leaves the link's KeepAlive, and no longer than a shorter
/// `wait_before_close`. Turned red by a wait that reads no lease
/// (`SessionLinkActions::tx_queue_shape`).
#[test]
fn an_established_links_write_waits_within_what_the_lease_leaves() {
    for wait_before_close_us in [crate::session_init_params::WAIT_BEFORE_CLOSE_US, 1_000] {
        let mut params = params();
        params.tx_queue.wait_before_close_us = wait_before_close_us;
        params.tx_queue.no_progress_us = None;
        let link = Arc::new(CountingLink::default());
        let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
            sink_of(&link),
            params,
            StillClock,
        )
        .expect("the heap has room");
        actions.enter_established();
        assert!(
            (1_000..crate::session_init_params::WAIT_BEFORE_CLOSE_US)
                .contains(&actions.lease_left_us()),
            "CONTROL: the lease leaves less than the default wait"
        );
        let pipeline = actions.tx_queue_shape().pipeline;
        assert_eq!(
            pipeline.write_wait_us,
            wait_before_close_us.min(actions.lease_left_us())
        );
    }
}

/// An established link's queue takes the shape the session's parameters give it over the batch
/// of its reliable frames, once, on a link that carries its best-effort frames apart too. Turned
/// red by a settle that leaves the best-effort class's batch
/// (`SessionLinkActions::settle_tx_limits`), or by an Established that tells the link no shape.
#[test]
fn an_established_links_queue_is_shaped_over_its_reliable_batch() {
    let link = Arc::new(CountingLink {
        apart: Some(512),
        ..CountingLink::default()
    });
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        sink_of(&link),
        params(),
        StillClock,
    )
    .expect("the heap has room");
    let told = || link.tx_shapes.lock().expect("no shape panicked").clone();
    assert!(told().is_empty(), "no shape before Established");
    actions.enter_established();
    #[cfg(wz_data_send)]
    {
        let budget = |class| {
            actions
                .negotiated_tx_limits_for(class)
                .map(|(budget, _)| budget)
        };
        assert!(
            budget(Reliability::BestEffort) < budget(Reliability::Reliable),
            "CONTROL: the link carries its best-effort frames apart"
        );
    }
    let shapes = told();
    assert_eq!(shapes, vec![actions.tx_queue_shape()]);
    assert_eq!(shapes[0].batch_bytes, 1024);
}

/// An established link is told the lease the session adopted, which its close listens to the peer
/// for, whatever the peer calls itself and whichever end dialled. The CONTROL is the link before,
/// told none. Turned red by an Established that tells a link no lease, or not one of a peer that
/// dialled (`SessionLinkActions::enter_established`).
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
#[test]
fn an_established_link_is_told_the_lease_whichever_end_dialled() {
    use crate::WhatAmI;
    for accepted in [true, false] {
        for role in [WhatAmI::Peer, WhatAmI::Client, WhatAmI::Router] {
            let (actions, link) = bundle();
            actions.note_link_role(accepted);
            actions.fact_peer_whatami(|slot| *slot = Some(role.to_wire()));
            let told = || link.lease_ms.load(Ordering::SeqCst);
            assert_eq!(told(), 0, "CONTROL: no lease before Established");
            actions.enter_established();
            assert_ne!(told(), 0, "accepted {accepted}, the peer said {role:?}");
            assert_eq!(
                told(),
                actions.adopted_lease_ms(),
                "accepted {accepted}, the peer said {role:?}"
            );
        }
    }
}

/// An established link is told the receive pool upstream's receive task keeps: the configured
/// `rx/buffer_size` over the batch the handshake negotiated, once, at Established, and none before.
/// Turned red by an Established that tells the link no pool (`SessionLinkActions::enter_established`)
/// or a pool over another batch than the negotiated one.
#[test]
fn an_established_link_is_told_the_receive_pool_to_keep() {
    let link = Arc::new(CountingLink::default());
    let mut params = params();
    params.link_rx.buffer_size = 10 * 1024;
    let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
        sink_of(&link),
        params,
        StillClock,
    )
    .expect("the heap has room");
    let told = || link.rx_pools.lock().expect("no shape panicked").clone();
    assert!(told().is_empty(), "no pool before Established");
    actions.enter_established();
    let batch = actions.negotiated_batch_mtu();
    assert!(
        batch > 0 && batch <= 1024,
        "CONTROL: the batch is at most the one the session advertises, {batch}"
    );
    assert_eq!(
        told(),
        vec![crate::link::RxPoolShape {
            buffers: 10 * 1024 / batch,
            batch_bytes: batch,
        }]
    );
}

/// Whether the build writes a link's own messages, its Close and its KeepAlive, in its ring's
/// record, as every frame of it is (`TxRoute::send_unframed`), and not as bytes the link takes.
#[cfg(any(feature = "codec-close", feature = "transport-keepalive"))]
const OWN_IN_RECORD: bool = cfg!(all(
    wz_ring_place,
    any(feature = "codec-init-body", feature = "codec-open-body"),
    any(
        feature = "session-unicast-open",
        feature = "session-unicast-accept"
    ),
    not(feature = "fragment-pacing"),
    not(feature = "carries-close-tells-peers")
));

/// `link` lends its record where its build writes the link's own messages in one.
#[cfg(any(feature = "codec-close", feature = "transport-keepalive"))]
fn lend_for_own_messages(link: &CountingLink) {
    link.lends.store(OWN_IN_RECORD, Ordering::SeqCst);
}

/// Asserts that the `messages` of its own `link` was handed left by the door of its build
/// ([`OWN_IN_RECORD`]): each written in a record it lent, or none.
#[cfg(any(feature = "codec-close", feature = "transport-keepalive"))]
fn assert_own_door(link: &CountingLink, messages: usize) {
    assert_eq!(
        link.slots.lock().expect("no lend panicked").len(),
        if OWN_IN_RECORD { messages } else { 0 },
        "records lent for {messages} of the link's own messages"
    );
}

/// The Close frames `link` was handed.
#[cfg(feature = "codec-close")]
fn closes_written(link: &CountingLink) -> usize {
    link.frames
        .lock()
        .expect("no write panicked")
        .iter()
        .filter(|frame| {
            frame
                .first()
                .is_some_and(|header| header & 0x1F == wz_codecs::wire_const::T_MID_CLOSE)
        })
        .count()
}

/// A link is told it ends once, and only while it takes sends: the first tell hands it its Close
/// and closes its send gate, waiting for nothing; a second tell, and the end that drains it after,
/// hand it no Close again; a link whose gate never opened is told nothing. Turned red by a tell
/// that hands a Close past a closed gate (`SessionLinkActions::tell_link_end`), which writes the
/// Close twice on a link the end drains after its drain was begun.
#[cfg(feature = "codec-close")]
#[test]
fn a_link_is_told_it_ends_once_and_only_while_it_takes_sends() {
    let (actions, link) = bundle();
    lend_for_own_messages(&link);
    actions.tell_link_end(crate::close_reason::CloseReason::Generic);
    assert_eq!(
        closes_written(&link),
        0,
        "a link not established is told nothing"
    );
    actions.enter_established();
    actions.tell_link_end(crate::close_reason::CloseReason::Generic);
    assert_eq!(closes_written(&link), 1, "told once");
    assert!(
        !actions.link.tx.transport_available.is_open(),
        "no data frame opens on a told link"
    );
    assert_eq!(
        link.closed.load(Ordering::SeqCst),
        0,
        "a tell waits for nothing"
    );
    actions.tell_link_end(crate::close_reason::CloseReason::Generic);
    actions.end_link(crate::close_reason::CloseReason::Generic);
    assert_eq!(
        closes_written(&link),
        1,
        "a told link is told nothing again"
    );
    assert_own_door(&link, 1);
    assert_eq!(
        link.closed.load(Ordering::SeqCst),
        1,
        "the end drains the link"
    );
}

/// A link ended by its holder is closed waiting for its peer's end, and one ended beside the other
/// links of its session, which the caller may be the thread that reads, is told the same Close and
/// closed without that wait. Turned red by an end beside others that lingers
/// (`SessionLinkActions::end_link_beside_others`), or a holder's end that does not
/// (`SessionLinkActions::end_link`).
#[cfg(feature = "codec-close")]
#[test]
fn only_a_link_ended_alone_waits_for_its_peers_end() {
    for (beside, lingered) in [(false, 1), (true, 0)] {
        let (actions, link) = bundle();
        lend_for_own_messages(&link);
        actions.enter_established();
        if beside {
            actions.end_link_beside_others(crate::close_reason::CloseReason::Generic);
        } else {
            actions.end_link(crate::close_reason::CloseReason::Generic);
        }
        assert_eq!(closes_written(&link), 1, "beside {beside}: told once");
        assert_own_door(&link, 1);
        assert_eq!(
            (
                link.closed.load(Ordering::SeqCst),
                link.lingered.load(Ordering::SeqCst)
            ),
            (1, lingered),
            "beside {beside}"
        );
    }
}

/// A link whose peer left it, by its Close or the end of its stream or by going quiet past its
/// lease, is told so as that end is noted, once and before the close that follows, which then waits
/// for no room. A link that ended for another cause is told nothing of its peer (the CONTROL), and
/// neither is one whose peer left after its end was noted. Turned red by an end that does not tell
/// the link (`SessionLinkActions::note_end`), by one that tells it whatever the cause, or by a
/// close that lingers.
#[test]
fn a_link_whose_peer_left_is_told_so_as_its_end_is_noted() {
    use crate::link::{LinkCause, LinkCauseKind};
    for (kind, gone) in [
        (LinkCauseKind::Timeout, 1),
        (LinkCauseKind::ClosedByPeer, 1),
        (LinkCauseKind::ClosedHere, 0),
        (LinkCauseKind::Other, 0),
    ] {
        let (actions, link) = bundle();
        actions.enter_established();
        actions.note_end_cause(LinkCause::new(kind, 0));
        let told = link.peers_gone.load(Ordering::SeqCst);
        assert_eq!(told, gone, "{kind:?}: as its end is noted");
        actions.note_end_cause(LinkCause::new(LinkCauseKind::ClosedByPeer, 0));
        actions.end_link_beside_others(crate::close_reason::CloseReason::Generic);
        assert_eq!(
            (
                link.closed.load(Ordering::SeqCst),
                link.peers_gone.load(Ordering::SeqCst),
                link.lingered.load(Ordering::SeqCst)
            ),
            (1, gone, 0),
            "{kind:?}"
        );
        assert_eq!(actions.end_cause().kind, kind, "the end first noted stands");
    }
}

/// A link whose session says nothing at its end (`TxQueueConf::tells_its_end`) is handed no
/// Close when it is told it ends, nor by the end that drains it after, and its send gate closes
/// all the same, so no data frame opens on it behind the end. The CONTROL is a link left as it
/// starts, which is handed its Close. Turned red by a tell that hands a Close whatever its
/// session says (`SessionLinkActions::tell_link_end`), or one that leaves an untold link's gate
/// open.
#[cfg(feature = "codec-close")]
#[test]
fn a_link_set_to_say_nothing_at_its_end_is_handed_no_close() {
    let (told, told_link) = bundle();
    lend_for_own_messages(&told_link);
    told.enter_established();
    told.tell_link_end(crate::close_reason::CloseReason::Generic);
    assert_eq!(
        closes_written(&told_link),
        1,
        "CONTROL: a link as it starts is told with a Close"
    );
    assert_own_door(&told_link, 1);

    let (untold, link) = bundle_telling_its_end(false);
    lend_for_own_messages(&link);
    untold.enter_established();
    untold.tell_link_end(crate::close_reason::CloseReason::Generic);
    assert_eq!(closes_written(&link), 0, "an untold end hands no Close");
    assert!(
        !untold.link.tx.transport_available.is_open(),
        "no data frame opens on a link told it ends, said or not"
    );
    untold.end_link(crate::close_reason::CloseReason::Generic);
    assert_eq!(closes_written(&link), 0, "nor does the end that drains it");
    assert_own_door(&link, 0);
    assert_eq!(
        link.closed.load(Ordering::SeqCst),
        1,
        "the end drains the link"
    );
}

/// A link compresses its batches from its establishment, and only when the session negotiated
/// compression: its handshake leaves bare, a link established over a session whose peer offered
/// none compresses nothing, and a reopen writes the next handshake bare again. Turned red by
/// `enter_established` settling the link's choice from anything but the negotiated capability,
/// by a link that compresses before it is established, or by a reopen that leaves it compressing.
#[cfg(feature = "session-extcompression")]
#[test]
fn a_link_compresses_from_its_establishment_what_its_session_negotiated() {
    let (actions, _link) = bundle();
    actions.set_compression_offer(true);
    actions.negotiate_compression_against_peer(true);
    assert!(
        !actions.compresses_batches(),
        "the handshake is written bare"
    );
    actions.enter_established();
    assert!(
        actions.compresses_batches(),
        "an established link of a session that negotiated compression compresses"
    );
    #[cfg(feature = "session-reconnect")]
    {
        actions.reset_for_reopen(actions.kernel_peer());
        assert!(
            !actions.compresses_batches(),
            "the reopen's handshake is written bare"
        );
    }

    let (refused, _link) = bundle();
    refused.set_compression_offer(true);
    refused.negotiate_compression_against_peer(false);
    refused.enter_established();
    assert!(
        !refused.compresses_batches(),
        "a link whose peer offered no compression compresses nothing"
    );
}

/// [`bundle`] with its link established ([`SessionLinkActions::enter_established`]): the
/// bundle a data or reply send is made on, since the data-send gate opens only there. A test of
/// what a send does is made on this one; a test of the gate itself starts from [`bundle`].
/// Compiled with the sends its tests make: a plain put, a gated reply, a staged reply, a counted
/// get.
#[cfg(any(
    all(feature = "codec-push", not(feature = "tx-lend-only")),
    all(feature = "reply-egress-gate", feature = "codec-response"),
    all(
        feature = "codec-response",
        any(feature = "pubsub-encoding", feature = "transport-stats"),
        not(feature = "tx-lend-only")
    ),
    all(
        feature = "transport-stats",
        feature = "request-query",
        feature = "storage-profile",
        not(feature = "tx-lend-only")
    )
))]
fn established_bundle() -> (
    Arc<SessionLinkActions<PlainRuntime, StillClock>>,
    Arc<CountingLink>,
) {
    let (actions, link) = bundle();
    actions.enter_established();
    (actions, link)
}

/// What `send` adds to the transmit counters of a new established session
/// ([`established_bundle`]): its network messages, and the messages and the payload bytes it
/// counts as `message` in `space`. The CONTROL is the link handed a write.
#[cfg(all(
    feature = "transport-stats",
    not(feature = "tx-lend-only"),
    any(
        all(feature = "codec-push", feature = "transport-tx-lend"),
        all(feature = "request-query", feature = "storage-profile"),
        feature = "codec-response"
    )
))]
fn counted_as(
    message: crate::stats::StatMessage,
    space: crate::stats::StatSpace,
    send: impl FnOnce(&SessionLinkActions<PlainRuntime, StillClock>),
) -> (usize, usize, usize) {
    use crate::stats::{DirectionReport, StatMedium};
    let (actions, link) = established_bundle();
    let before = actions.stats_report().tx;
    send(&actions);
    assert_ne!(
        link.written.load(Ordering::SeqCst),
        0,
        "CONTROL: the send reached the link"
    );
    let after = actions.stats_report().tx;
    let payload = |report: &DirectionReport| report.payload_of(message, space);
    (
        after.n_msgs_on(StatMedium::Net) - before.n_msgs_on(StatMedium::Net),
        payload(&after).msgs - payload(&before).msgs,
        payload(&after).pl_bytes - payload(&before).pl_bytes,
    )
}

/// The halves a holder writes where it keeps them are the halves the bundle is made of: the link's
/// half holds the sink handed and the kernel the parameters. A holder that refuses has its refusal
/// answered and lets go of what it was handed, the sink's handle with it. Turned red by a bundle
/// that holds halves other than the ones written, or by parts kept past a refusal.
#[test]
fn the_halves_a_holder_writes_make_the_bundle() {
    use core::mem::MaybeUninit;

    use super::{LinkState, SessionCore};

    let link = Arc::new(CountingLink::default());
    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let built = SessionLinkActions::<PlainRuntime, StillClock>::build_held(
        sink,
        params(),
        StillClock,
        |halves| {
            let mut link_half = MaybeUninit::<LinkState<PlainRuntime>>::uninit();
            let mut kernel = MaybeUninit::<SessionCore<PlainRuntime, StillClock>>::uninit();
            // SAFETY: two uninitialised places of the halves' types, apart; `write` leaves each
            // whole.
            let (link_half, kernel) = unsafe {
                halves.write(link_half.as_mut_ptr(), kernel.as_mut_ptr());
                (link_half.assume_init(), kernel.assume_init())
            };
            Ok::<_, &str>((Arc::new(link_half), Arc::new(kernel)))
        },
    );
    let Ok(actions) = built else {
        panic!("a holder that keeps the halves is answered with the bundle");
    };
    assert_eq!(
        Arc::strong_count(&link),
        2,
        "the link's half holds the sink"
    );
    assert_eq!(
        (actions.core.params.batch_size, actions.core.params.lease_ms),
        (1024, 10_000),
        "the kernel holds the parameters"
    );
    drop(actions);
    assert_eq!(Arc::strong_count(&link), 1);

    let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
    let refused = SessionLinkActions::<PlainRuntime, StillClock>::build_held(
        sink,
        params(),
        StillClock,
        |halves| {
            drop(halves);
            Err::<
                (
                    Arc<LinkState<PlainRuntime>>,
                    Arc<SessionCore<PlainRuntime, StillClock>>,
                ),
                _,
            >("no place")
        },
    );
    assert!(matches!(refused, Err("no place")));
    assert_eq!(
        Arc::strong_count(&link),
        1,
        "the refused parts let the sink go"
    );
}

#[cfg(feature = "action-trace")]
mod action_trace {
    use alloc::sync::Arc;
    use core::sync::atomic::Ordering;

    use super::{bundle, NoEntropy, PlainRuntime, StillClock};
    use crate::close_reason::CloseReason;
    use crate::session_actions::SessionActionsBinding;
    use crate::session_fsm_unicast::SessionFsmUnicastActions;

    /// Each action the machine runs counts itself once, on its own counter, and the snapshot
    /// reads the counts; an action that did not run reads zero.
    #[test]
    fn each_action_that_runs_is_counted_once_on_its_own_counter() {
        let (actions, link) = bundle();
        let before = actions.trace_snapshot();
        assert_eq!(
            (
                before.link_driver_open,
                before.free_pool_slots,
                before.set_close_reason_count,
                before.enable_rx_tx_regions,
            ),
            (0, 0, 0, 0),
            "a new session has run no action"
        );

        let mut binding =
            SessionActionsBinding::<PlainRuntime, StillClock>::new(Arc::clone(&actions), NoEntropy);
        binding.link_driver_open();
        binding.free_pool_slots();
        binding.free_pool_slots();
        binding.set_close_reason_generic();

        let after = actions.trace_snapshot();
        assert_eq!(after.link_driver_open, 1, "one open, one count");
        binding.carry_link_intents();
        assert_eq!(
            link.opened.load(Ordering::SeqCst),
            1,
            "CONTROL: the open the count records reached the link once carried out"
        );
        assert_eq!(after.free_pool_slots, 2, "two runs, two counts");
        assert_eq!(after.set_close_reason_count, 1);
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Generic),
            "CONTROL: the reason the action staged is its effect, apart from its count"
        );
        assert_eq!(
            (
                after.enable_rx_tx_regions,
                after.release_link,
                after.send_init_syn,
            ),
            (0, 0, 0),
            "an action that did not run is not counted"
        );
    }

    /// The pushes the session's namespace drops from a frame read where it lies are counted, and
    /// nothing else it reads: a push under the namespace is kept and a declaration outside it is
    /// dropped, neither counted, and a session with no namespace drops and counts nothing. Turned
    /// red by `admit_namespace` counting a record it keeps or a dropped one that is no push, or by
    /// the session not adding its count to the trace.
    #[cfg(all(
        feature = "routing-namespace",
        feature = "codec-frame",
        feature = "codec-push",
        feature = "codec-declare"
    ))]
    #[test]
    fn a_push_the_namespace_ingress_drops_is_counted_and_nothing_else() {
        use crate::namespace::LentIngress;
        use crate::session_actions::NamespaceAdmit;
        use sce_forge_runtime::codec::{Bounded, FrameText, Maybe};
        use wz_codecs::decl_subscriber::DeclSubscriberView;
        use wz_codecs::declare::{DeclareView, DeclareViewVariant};
        use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
        use wz_codecs::wireexpr_local::WireexprLocalView;

        /// A literal key expression read where `key` lies.
        fn literal(key: &str) -> WireexprView<'_> {
            WireexprView {
                body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                    id: 0,
                    suffix_len: Maybe::some(key.len() as u64),
                    suffix: Maybe::some(
                        Bounded::new(FrameText::new(key)).expect("a key within the bound"),
                    ),
                }),
            }
        }

        let (bare, _link) = bundle();
        assert!(
            NamespaceAdmit(&bare).push(&mut literal("other/x")),
            "a session made in no namespace drops nothing"
        );
        assert_eq!(bare.trace_snapshot().namespace_dropped_pushes, 0);

        let (actions, _link) = super::bundle_in_namespace();
        let mut admit = NamespaceAdmit(&actions);
        assert!(
            admit.push(&mut literal("myns/in")),
            "CONTROL: the push under myns is kept"
        );
        assert!(
            !admit.push(&mut literal("other/out")),
            "the push outside is dropped"
        );
        let mut declare = DeclareView {
            body: DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                id: 3,
                keyexpr: literal("other/sub"),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(
            !admit.declare(&mut declare),
            "the declaration outside is dropped"
        );
        assert_eq!(
            actions.trace_snapshot().namespace_dropped_pushes,
            1,
            "the push outside the namespace, and only it, is counted"
        );
    }

    /// A snapshot is a copy taken under the lock: it keeps the counts it was taken with while
    /// the session goes on counting, and a later snapshot reads the counts of then.
    #[test]
    fn a_snapshot_keeps_the_counts_it_was_taken_with() {
        let (actions, _link) = bundle();
        let mut binding =
            SessionActionsBinding::<PlainRuntime, StillClock>::new(Arc::clone(&actions), NoEntropy);
        binding.enable_rx_tx_regions();
        let first = actions.trace_snapshot();
        binding.enable_rx_tx_regions();
        assert_eq!(
            first.enable_rx_tx_regions, 1,
            "the earlier snapshot does not move"
        );
        assert_eq!(
            actions.trace_snapshot().enable_rx_tx_regions,
            2,
            "a later snapshot reads the count of then"
        );
    }
}

#[cfg(all(feature = "reply-egress-gate", feature = "codec-response"))]
mod reply_egress_gate {
    use alloc::boxed::Box;
    use alloc::sync::Arc;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::{bundle, established_bundle};
    use crate::judged::{JudgedFacts, JudgedKind};
    use crate::response_build::build_response_reply;
    use crate::session_actions::ReplyEgressGate;
    use crate::wire::ResponseOwned;

    /// A gate that admits a reply when the test says so, and counts what it was asked.
    struct Gate {
        asked: Arc<AtomicUsize>,
        admits: Arc<AtomicBool>,
    }

    impl Gate {
        fn new(admits: bool) -> Self {
            Self {
                asked: Arc::new(AtomicUsize::new(0)),
                admits: Arc::new(AtomicBool::new(admits)),
            }
        }

        /// The gate a session installs, answering from this one's switch: a `Response` is
        /// admitted while the switch is on, and nothing else is.
        fn installed(&self) -> ReplyEgressGate {
            let asked = Arc::clone(&self.asked);
            let admits = Arc::clone(&self.admits);
            Box::new(move |reply: &JudgedFacts<'_>| {
                asked.fetch_add(1, Ordering::SeqCst);
                matches!(reply.kind(), JudgedKind::Response(_)) && admits.load(Ordering::SeqCst)
            })
        }

        fn asked(&self) -> usize {
            self.asked.load(Ordering::SeqCst)
        }

        fn admit(&self, admits: bool) {
            self.admits.store(admits, Ordering::SeqCst);
        }
    }

    fn reply() -> ResponseOwned {
        build_response_reply(
            5,
            crate::wire_key::WireKey::literal("demo/asked").expect("a literal key"),
            b"answer",
        )
        .expect("a reply")
    }

    /// A reply the installed gate denies is consumed and never reaches the link; one it admits
    /// is written; with the gate taken away a reply is written without the gate being asked.
    #[test]
    fn a_reply_the_gate_denies_is_not_written_and_one_it_admits_is() {
        let (actions, link) = established_bundle();
        // A session that writes in lent slots alone sends through one.
        link.lends
            .store(cfg!(feature = "tx-lend-only"), Ordering::SeqCst);
        let gate = Gate::new(false);
        actions.set_egress_reply_gate(Some(gate.installed()));

        assert_eq!(
            actions.try_send_response(reply()),
            Ok(()),
            "a denied reply is consumed, not refused"
        );
        assert_eq!(gate.asked(), 1, "the gate was asked of the reply");
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            0,
            "a denied reply never reaches the link"
        );

        gate.admit(true);
        assert_eq!(actions.try_send_response(reply()), Ok(()));
        assert_eq!(gate.asked(), 2, "the gate was asked of the second reply");
        let written = link.written.load(Ordering::SeqCst);
        assert_ne!(written, 0, "an admitted reply is written to the link");

        actions.set_egress_reply_gate(None);
        assert_eq!(actions.try_send_response(reply()), Ok(()));
        assert_eq!(gate.asked(), 2, "a gate taken away is asked nothing");
        assert!(
            link.written.load(Ordering::SeqCst) > written,
            "with no gate the reply is written"
        );
    }

    /// The verdict alone: every reply is admitted while no gate is installed, and once one is,
    /// a reply is handed back exactly when the gate admits it.
    #[test]
    fn the_verdict_admits_a_reply_exactly_when_the_installed_gate_does() {
        let (actions, link) = bundle();
        let gate = Gate::new(false);
        assert!(
            actions.reply_egress_verdict(reply()).is_some(),
            "no gate installed: the reply is admitted"
        );

        actions.set_egress_reply_gate(Some(gate.installed()));
        assert!(
            actions.reply_egress_verdict(reply()).is_none(),
            "the gate denies it"
        );
        gate.admit(true);
        assert!(
            actions.reply_egress_verdict(reply()).is_some(),
            "the gate admits it"
        );
        assert_eq!(gate.asked(), 2, "asked once per verdict while installed");
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            0,
            "CONTROL: a verdict sends nothing"
        );
    }
}

/// The egress gate of everything a link sends (`SessionLinkActions::set_egress_gate`): each kind
/// of message the link's owner sends is asked of it once, a refused one never reaches the link and
/// an admitted one is written, a key named by an id the link declared while the gate judged it is
/// read as its literal, and a link with no gate, or with the gate of replies alone, asks it nothing.
/// A query is among its sends only in a build that writes Query bodies (`send_get_parts`).
#[cfg(all(
    wz_egress_gate,
    feature = "codec-push",
    feature = "codec-request",
    feature = "declare-subscriber",
    feature = "declare-keyexpr",
    feature = "declare-undeclare",
    feature = "declare-interest"
))]
mod egress_gate {
    use alloc::boxed::Box;
    use alloc::string::String;
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::{established_bundle, CountingLink, PlainRuntime, StillClock};
    use crate::declare_reply_sink::DeclareReplySink;
    use crate::judged::{DataArm, DeclareArm, JudgedFacts, JudgedKey, JudgedKind, ReplyArm};
    use crate::named_key::NamedKey;
    use crate::network_message::NetworkMessage;
    use crate::qos::Priority;
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    use crate::query_parts::{GetParts, QueryParts};
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::{
        DeclaredKind, EgressAsk, EgressGate, EgressVerdict, ReplyEgressGate, SendAs,
        SessionLinkActions,
    };
    use crate::wire_key::WireKey;

    type Actions = SessionLinkActions<PlainRuntime, StillClock>;

    /// What the gate was asked: each message's kind and the literal key it was handed, `None` for
    /// a key it was handed unresolved or none at all.
    type Asked = Arc<std::sync::Mutex<Vec<(JudgedKind, Option<String>)>>>;

    /// A gate that admits a message whose key is a literal outside `lab/secret/`, as an access
    /// policy that denies that subtree does, and refuses one whose key it was not handed as a
    /// literal, as such a policy refuses a key it cannot resolve. It records what it is asked.
    fn gate(asked: &Asked) -> EgressGate<PlainRuntime, StillClock> {
        let asked = Arc::clone(asked);
        Box::new(
            move |facts: &JudgedFacts<'_>, _link: &Actions, _ask: EgressAsk| {
                let literal = match facts.key() {
                    Some(JudgedKey::Wire {
                        id: 0,
                        suffix: Some(literal),
                        ..
                    }) => Some(String::from(literal)),
                    _ => None,
                };
                let admits = literal
                    .as_deref()
                    .is_some_and(|key| !key.starts_with("lab/secret/"));
                asked
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((facts.kind(), literal));
                if admits {
                    EgressVerdict::Admit
                } else {
                    EgressVerdict::Refuse
                }
            },
        )
    }

    fn asked_of(asked: &Asked) -> Vec<(JudgedKind, Option<String>)> {
        core::mem::take(
            &mut *asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    fn written(link: &CountingLink) -> usize {
        link.written.load(Ordering::SeqCst)
    }

    const SEND: SendAs = SendAs {
        reliable: true,
        express: true,
        priority: Priority::DEFAULT,
    };

    /// One send of each kind the link's owner makes, on `key`.
    fn put(actions: &Actions, key: &str) {
        let key = NamedKey::literal(key).expect("a key");
        assert_eq!(
            actions.send_plain_put_qos(key, b"value", None, SEND),
            Some(Ok(())),
            "a put is sent, or consumed, from its parts"
        );
    }

    fn owned_put(actions: &Actions, key: &str) {
        let push = crate::push_build::build_push_literal(key, b"value").expect("a push");
        assert_eq!(
            actions.send_network_message_qos(
                NetworkMessage::Push(Box::new(push)),
                true,
                true,
                Priority::DEFAULT
            ),
            Ok(())
        );
    }

    fn declare(actions: &Actions, key: &str) {
        let key = NamedKey::literal(key).expect("a key");
        assert_eq!(
            actions.send_declare_entity(DeclaredKind::Subscriber, 7, key, false),
            Ok(())
        );
    }

    fn undeclare(actions: &Actions, key: &str) {
        let _ = actions.send_undeclare_entity(DeclaredKind::Subscriber, 7, Some((0, key)));
    }

    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    fn get(actions: &Actions, key: &str) {
        get_on(actions, WireKey::literal(key).expect("a key"));
    }

    /// A get sent, or refused by the gate, which tells its sender so.
    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    fn get_on(actions: &Actions, key: WireKey<'_>) {
        let sent = actions.send_get_parts(GetParts {
            rid: 3,
            key,
            query: &QueryParts::PLAIN,
        });
        assert!(
            matches!(sent, Ok(()) | Err(SendWireError::EgressRefused)),
            "{sent:?}"
        );
    }

    fn reply(actions: &Actions, key: &str) {
        let reply = crate::response_build::build_response_reply(
            5,
            WireKey::literal(key).expect("a key"),
            b"answer",
        )
        .expect("a reply");
        assert_eq!(actions.try_send_response(reply), Ok(()));
    }

    fn answer(actions: &Actions, key: &str) {
        let _ = actions.send_declare_subscriber_reply(9, key, 4);
    }

    fn token_interest(actions: &Actions, key: &str) {
        assert_eq!(
            actions.send_interest_liveliness_subscriber(11, true, 0, Some(key)),
            Ok(())
        );
    }

    /// The sends that build the Push they name themselves, which a link's owner may still make.
    fn literal_put(actions: &Actions, key: &str) {
        assert_eq!(actions.send_push_literal(key, b"value", true), Ok(()));
    }

    fn literal_del(actions: &Actions, key: &str) {
        assert_eq!(actions.send_push_del_literal(key, true), Ok(()));
    }

    fn put_with_meta(actions: &Actions, key: &str) {
        let meta = crate::metadata::PushMetadata::default();
        assert_eq!(
            actions.send_push_with_meta_literal(key, b"value", true, &meta),
            Ok(())
        );
    }

    /// Each kind of message the link's owner sends, by the kind the gate is asked it as.
    type Sending = (fn(&Actions, &str), JudgedKind);

    /// Each send of the build: a get only where it writes Query bodies.
    fn sends() -> impl Iterator<Item = Sending> {
        SENDS.into_iter().chain(GETS)
    }

    #[cfg(all(feature = "request-query", feature = "storage-profile"))]
    const GETS: [Sending; 1] = [(get, JudgedKind::Request(crate::judged::RequestArm::Query))];
    #[cfg(not(all(feature = "request-query", feature = "storage-profile")))]
    const GETS: [Sending; 0] = [];

    const SENDS: [Sending; 10] = [
        (put, JudgedKind::Push(DataArm::Put)),
        (owned_put, JudgedKind::Push(DataArm::Put)),
        (literal_put, JudgedKind::Push(DataArm::Put)),
        (literal_del, JudgedKind::Push(DataArm::Delete)),
        (put_with_meta, JudgedKind::Push(DataArm::Put)),
        (
            declare,
            JudgedKind::Declare {
                arm: DeclareArm::Subscriber,
                undeclare: false,
            },
        ),
        (
            undeclare,
            JudgedKind::Declare {
                arm: DeclareArm::Subscriber,
                undeclare: true,
            },
        ),
        (reply, JudgedKind::Response(ReplyArm::Put)),
        (
            answer,
            JudgedKind::Declare {
                arm: DeclareArm::Subscriber,
                undeclare: false,
            },
        ),
        (
            token_interest,
            JudgedKind::Interest {
                current: true,
                future: true,
                tokens: true,
            },
        ),
    ];

    /// Each kind of send the gate refuses is consumed with nothing written, and the same send on a
    /// key it admits is written; the gate is asked each once, as the kind it is, of the literal.
    /// Turned red by a send that asks no gate (the refused one is written), by one that asks it
    /// twice, or by a send that hands it another kind or key.
    #[test]
    fn each_send_the_gate_refuses_is_not_written_and_the_same_send_it_admits_is() {
        for (index, (send, kind)) in sends().enumerate() {
            let (actions, link) = established_bundle();
            let asked = Asked::default();
            actions.set_egress_gate(Some(gate(&asked)));

            send(&actions, "lab/secret/a");
            assert_eq!(
                written(&link),
                0,
                "send {index}: the refused one is not written"
            );
            assert_eq!(
                asked_of(&asked),
                [(kind, Some(String::from("lab/secret/a")))],
                "send {index}: asked once, as its kind, of its literal"
            );

            send(&actions, "lab/open/a");
            assert_ne!(
                written(&link),
                0,
                "send {index}: the admitted one is written"
            );
            assert_eq!(
                asked_of(&asked),
                [(kind, Some(String::from("lab/open/a")))],
                "send {index}: asked once of the admitted one"
            );
        }
    }

    /// A link-state list sent from its bytes (`SessionLinkActions::send_linkstate_list`) is asked
    /// of the gate once, as an OAM, which names no key. Refused, it is consumed with nothing
    /// written, as the owned OAM the gate refuses is; admitted, it is written. Turned red by a
    /// send from the bytes that asks no gate (the refused list is written), asks it as another
    /// kind, or answers the refusal as an error.
    #[cfg(feature = "codec-linkstate")]
    #[test]
    fn a_list_sent_from_its_bytes_is_asked_of_the_gate_as_an_oam() {
        /// A list of one entry, `options=0 / psid=1 / sn=0 / links_len=0`.
        const LIST: [u8; 5] = [0x01, 0x00, 0x01, 0x00, 0x00];

        let (actions, link) = established_bundle();
        let asked = Asked::default();
        // This gate refuses what it is handed no literal key of, which an OAM never is.
        actions.set_egress_gate(Some(gate(&asked)));
        assert_eq!(actions.send_linkstate_list(&LIST, true), Ok(()));
        #[cfg(feature = "transport-batching")]
        assert_eq!(actions.batch_flush(), Ok(()));
        assert_eq!(written(&link), 0, "the refused list is not written");
        assert_eq!(
            asked_of(&asked),
            [(JudgedKind::Oam, None)],
            "asked once, as an OAM"
        );

        actions.set_egress_gate(Some(Box::new(
            |_: &JudgedFacts<'_>, _: &Actions, _: EgressAsk| EgressVerdict::Admit,
        )));
        assert_eq!(actions.send_linkstate_list(&LIST, true), Ok(()));
        #[cfg(feature = "transport-batching")]
        assert_eq!(actions.batch_flush(), Ok(()));
        assert_ne!(written(&link), 0, "CONTROL: the admitted list is written");
    }

    /// A key named by an id the link declared while the gate judged it is handed as the literal
    /// it was declared for, and one named by an id the link never declared is handed unresolved
    /// and refused, as upstream's egress refuses a key its face's mappings do not hold; a
    /// declaration retracted is forgotten. CONTROL: the same send by a declared id is written.
    /// A get is read alike where the build writes Query bodies.
    #[test]
    fn a_key_named_by_an_id_is_read_as_the_literal_the_link_declared_it_for() {
        let (actions, link) = established_bundle();
        let asked = Asked::default();
        actions.set_egress_gate(Some(gate(&asked)));
        assert_eq!(actions.send_declare_keyexpr(6, "lab/open/k"), Ok(()));

        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        {
            let declared = written(&link);
            get_on(&actions, WireKey::from_parts(6, Some("/x")).expect("a key"));
            assert!(written(&link) > declared, "CONTROL: a declared id passes");
            assert_eq!(
                asked_of(&asked),
                [(
                    JudgedKind::Request(crate::judged::RequestArm::Query),
                    Some(String::from("lab/open/k/x"))
                )],
                "the gate reads the literal the id names"
            );

            let before = written(&link);
            get_on(&actions, WireKey::from_parts(8, None).expect("a key"));
            assert_eq!(written(&link), before, "an id never declared is refused");
            assert_eq!(
                asked_of(&asked),
                [(JudgedKind::Request(crate::judged::RequestArm::Query), None)],
                "handed unresolved"
            );
        }

        // A Push the sender built naming the id itself is read alike.
        let before = written(&link);
        assert_eq!(actions.send_push_aliased(6, Some("/y"), b"v", true), Ok(()));
        assert!(written(&link) > before, "a Push on a declared id passes");
        assert_eq!(
            asked_of(&asked),
            [(
                JudgedKind::Push(DataArm::Put),
                Some(String::from("lab/open/k/y"))
            )],
            "the gate reads the literal the Push's id names"
        );
        let before = written(&link);
        assert_eq!(actions.send_push_aliased(8, None, b"v", true), Ok(()));
        assert_eq!(
            written(&link),
            before,
            "a Push on an id never declared is refused"
        );
        assert_eq!(
            asked_of(&asked),
            [(JudgedKind::Push(DataArm::Put), None)],
            "the Push's id never declared is handed unresolved"
        );

        let _ = actions.send_undeclare_kexpr(6);
        let before = written(&link);
        assert_eq!(actions.send_push_aliased(6, None, b"v", true), Ok(()));
        assert_eq!(
            written(&link),
            before,
            "a retracted declaration is forgotten"
        );
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        {
            let before = written(&link);
            get_on(&actions, WireKey::from_parts(6, None).expect("a key"));
            assert_eq!(
                written(&link),
                before,
                "a get on a retracted declaration is refused"
            );
        }
    }

    /// The gate keeps only what the link declared after it was installed: a key declared before is
    /// one it cannot read, so the owner installs it before the link carries anything. Turned red
    /// by a table that kept declarations made with no gate.
    #[test]
    fn a_declaration_made_before_the_gate_is_not_read_by_it() {
        let (actions, link) = established_bundle();
        assert_eq!(actions.send_declare_keyexpr(6, "lab/open/k"), Ok(()));
        let asked = Asked::default();
        actions.set_egress_gate(Some(gate(&asked)));
        let before = written(&link);
        assert_eq!(actions.send_push_aliased(6, None, b"v", true), Ok(()));
        assert_eq!(
            written(&link),
            before,
            "a Push on the id declared before the gate is refused"
        );
        assert_eq!(asked_of(&asked), [(JudgedKind::Push(DataArm::Put), None)]);
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        {
            get_on(&actions, WireKey::from_parts(6, None).expect("a key"));
            assert_eq!(
                written(&link),
                before,
                "a get on the id declared before the gate is refused"
            );
            assert_eq!(
                asked_of(&asked),
                [(JudgedKind::Request(crate::judged::RequestArm::Query), None)]
            );
        }
    }

    /// CONTROL for the tokio session, which installs the gate of replies alone and judges the
    /// rest itself: a link with no gate writes every send and asks nothing, and a link with the
    /// gate of replies alone asks it of a reply once and of nothing else. With the link's own gate
    /// a reply is asked of it once too. Turned red by a send that asks the gate of replies, or by
    /// a reply asked twice.
    #[test]
    fn a_link_with_no_gate_of_its_own_judges_nothing_but_its_replies() {
        let (actions, link) = established_bundle();
        for (index, (send, _)) in sends().enumerate() {
            let before = written(&link);
            send(&actions, "lab/secret/a");
            assert!(written(&link) > before, "send {index}: no gate, written");
        }

        let (actions, link) = established_bundle();
        let replies = Arc::new(AtomicUsize::new(0));
        let counted = Arc::clone(&replies);
        let reply_gate: ReplyEgressGate = Box::new(move |_: &JudgedFacts<'_>| {
            counted.fetch_add(1, Ordering::SeqCst);
            true
        });
        actions.set_egress_reply_gate(Some(reply_gate));
        put(&actions, "lab/secret/a");
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        get(&actions, "lab/secret/a");
        declare(&actions, "lab/secret/a");
        assert_eq!(
            replies.load(Ordering::SeqCst),
            0,
            "the gate of replies judges no put"
        );
        assert_ne!(written(&link), 0, "and the sends are written");
        reply(&actions, "lab/secret/a");
        assert_eq!(
            replies.load(Ordering::SeqCst),
            1,
            "a reply is asked of it once"
        );

        let asked = Asked::default();
        actions.set_egress_reply_gate(None);
        actions.set_egress_gate(Some(gate(&asked)));
        reply(&actions, "lab/open/a");
        assert_eq!(
            asked_of(&asked).len(),
            1,
            "the link's own gate is asked a reply once"
        );
        assert_eq!(replies.load(Ordering::SeqCst), 1);
    }
    /// A request and a liveliness get's Interest the gate refuses tell their sender so
    /// (`SendWireError::EgressRefused`), which waits for an answer that will not come, and leave
    /// nothing on the link; the same sends the gate admits are written and answer `Ok`, and a
    /// publication and a subscriber's Interest it refuses answer as sent. Turned red by a refusal
    /// of an awaited message consumed as sent (`send_get_parts`, `send_interest_liveliness_get`,
    /// `refused`), or one of any other message told.
    #[test]
    fn a_refused_message_whose_sender_waits_for_an_answer_is_told() {
        let (actions, link) = established_bundle();
        let asked = Asked::default();
        actions.set_egress_gate(Some(gate(&asked)));
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        let query = |key: &str| {
            actions.send_get_parts(GetParts {
                rid: 3,
                key: WireKey::literal(key).expect("a key"),
                query: &QueryParts::PLAIN,
            })
        };
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        let owned_query = |key: &str| {
            let request =
                crate::request_build::build_request_query(4, WireKey::literal(key).expect("a key"))
                    .expect("a request");
            actions.send_network_message_qos(
                NetworkMessage::Request(Box::new(request)),
                true,
                false,
                Priority::DEFAULT,
            )
        };
        let snapshot = |key: &str| actions.send_interest_liveliness_get(12, 0, Some(key));
        /// A send of the session that asks its egress gate, by the key it sends on.
        type KeySend<'a> = &'a dyn Fn(&str) -> Result<(), SendWireError>;
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        let queries: [(&str, KeySend<'_>); 2] = [("query", &query), ("owned query", &owned_query)];
        #[cfg(not(all(feature = "request-query", feature = "storage-profile")))]
        let queries: [(&str, KeySend<'_>); 0] = [];
        let liveliness: KeySend<'_> = &snapshot;
        for (name, send) in queries.into_iter().chain([("liveliness get", liveliness)]) {
            let before = written(&link);
            assert_eq!(send("lab/open/a"), Ok(()), "CONTROL {name}: admitted");
            assert!(written(&link) > before, "CONTROL {name}: written");
            let before = written(&link);
            assert_eq!(
                send("lab/secret/a"),
                Err(SendWireError::EgressRefused),
                "{name}: told"
            );
            assert_eq!(written(&link), before, "{name}: nothing written");
        }
        let before = written(&link);
        put(&actions, "lab/secret/a");
        token_interest(&actions, "lab/secret/a");
        assert_eq!(
            written(&link),
            before,
            "the others refused, answered as sent"
        );
    }

    /// A gate that admits the first message it is asked whole and refuses every later one, as a
    /// rate limit of one message does, and admits every message it is asked the QoS of.
    fn one_message(asked_whole: &Arc<AtomicUsize>) -> EgressGate<PlainRuntime, StillClock> {
        let asked_whole = Arc::clone(asked_whole);
        Box::new(
            move |_: &JudgedFacts<'_>, _: &Actions, ask: EgressAsk| match ask {
                EgressAsk::Admission if asked_whole.fetch_add(1, Ordering::SeqCst) > 0 => {
                    EgressVerdict::Refuse
                }
                EgressAsk::Admission | EgressAsk::Qos => EgressVerdict::Admit,
            },
        )
    }

    /// A send of a message offered the link before, which names it so (`EgressAsk::Qos`), is
    /// not asked whether it leaves: under a gate that admits one message whole, each such send
    /// of the message is written, and a send that asks it whole again is refused. The CONTROL is
    /// the first offer, written and counted. Turned red by a send that asks the gate whole
    /// whatever its caller names (`offer_push_qos`, `send_push_qos`,
    /// `try_send_network_message_asked`, `send_network_message_asked`).
    #[test]
    fn a_message_offered_again_is_not_asked_whether_it_leaves() {
        let (actions, link) = established_bundle();
        let asked_whole = Arc::new(AtomicUsize::new(0));
        actions.set_egress_gate(Some(one_message(&asked_whole)));
        let none = crate::metadata::PushMetadata::default();
        let parts = crate::session_actions::PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(b"value"),
            meta: &none,
        };
        let key = NamedKey::literal("lab/a").expect("a key");
        let owned = || {
            NetworkMessage::Push(Box::new(
                crate::push_build::build_push_literal("lab/a", b"value").expect("a push"),
            ))
        };

        assert_eq!(
            actions.offer_push_qos(key, parts, SEND, EgressAsk::Admission),
            Some(Ok(crate::session_actions::Probed::Sent))
        );
        assert_eq!(
            asked_whole.load(Ordering::SeqCst),
            1,
            "CONTROL: asked whole"
        );
        let mut before = written(&link);
        assert_ne!(before, 0, "CONTROL: the first offer is written");

        let again: [(&str, &dyn Fn()); 4] = [
            ("offer", &|| {
                assert_eq!(
                    actions.offer_push_qos(key, parts, SEND, EgressAsk::Qos),
                    Some(Ok(crate::session_actions::Probed::Sent))
                );
            }),
            ("send", &|| {
                assert_eq!(
                    actions.send_push_qos(key, parts, SEND, EgressAsk::Qos),
                    Some(Ok(()))
                );
            }),
            ("try send", &|| {
                assert!(actions
                    .try_send_network_message_asked(
                        &owned(),
                        true,
                        true,
                        Priority::DEFAULT,
                        EgressAsk::Qos
                    )
                    .is_ok());
            }),
            ("owned send", &|| {
                assert_eq!(
                    actions.send_network_message_asked(
                        owned(),
                        true,
                        true,
                        Priority::DEFAULT,
                        EgressAsk::Qos
                    ),
                    Ok(())
                );
            }),
        ];
        for (name, send) in again {
            send();
            assert!(written(&link) > before, "{name}: written");
            before = written(&link);
        }
        assert_eq!(asked_whole.load(Ordering::SeqCst), 1, "none asked whole");

        assert_eq!(
            actions.offer_push_qos(key, parts, SEND, EgressAsk::Admission),
            Some(Ok(crate::session_actions::Probed::Sent))
        );
        assert_eq!(written(&link), before, "a second message is refused");
    }

    /// Each way a Push is asked of its link through the one send (`SessionLinkActions::send_put`)
    /// asks the gate as it names, under a gate that admits one message whole: an offer and a try
    /// whole, a send that follows a probe and a send whose wait was spent its QoS alone. The
    /// CONTROL is the first offer, asked whole and written. Turned red by a way that asks the
    /// gate whole where it names its QoS (refused, nothing written), or a try that asks it nothing
    /// (written, though the gate admits no second message whole).
    #[test]
    fn each_way_a_push_is_asked_asks_the_gate_as_it_names() {
        use crate::session_actions::{Probed, PushAsk, PushParts};
        let (actions, link) = established_bundle();
        let asked_whole = Arc::new(AtomicUsize::new(0));
        actions.set_egress_gate(Some(one_message(&asked_whole)));
        let none = crate::metadata::PushMetadata::default();
        let parts = PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(b"value"),
            meta: &none,
        };
        let key = NamedKey::literal("lab/a").expect("a key");

        assert_eq!(
            actions.send_put(key, parts, SEND, PushAsk::Offer(EgressAsk::Admission)),
            Some(Ok(Probed::Sent))
        );
        assert_eq!(
            asked_whole.load(Ordering::SeqCst),
            1,
            "CONTROL: asked whole"
        );
        let mut before = written(&link);
        assert_ne!(before, 0, "CONTROL: the first offer is written");

        for (name, how) in [
            ("a send after a probe", PushAsk::Send(EgressAsk::Qos)),
            ("a spent send", PushAsk::Spent),
        ] {
            assert_eq!(
                actions.send_put(key, parts, SEND, how),
                Some(Ok(Probed::Sent)),
                "{name}"
            );
            assert!(written(&link) > before, "{name}: written");
            before = written(&link);
        }
        assert_eq!(asked_whole.load(Ordering::SeqCst), 1, "neither asked whole");

        assert_eq!(
            actions.send_put(key, parts, SEND, PushAsk::Try),
            Some(Ok(Probed::Sent)),
            "a try the gate refuses is answered as sent"
        );
        assert_eq!(
            asked_whole.load(Ordering::SeqCst),
            2,
            "a try is asked whole"
        );
        assert_eq!(written(&link), before, "and nothing of it is written");
    }

    /// A Put sent from a kept head is the gate's to judge as any Push is: refused on a key the
    /// gate denies, answered as sent with nothing written, and written on one it admits. Turned
    /// red by a kept send that leaves the gate out.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_kept_put_is_asked_of_the_gate() {
        use crate::session_actions::{HeadPut, KeptKey, KeptPut, Probed, PushAsk, PushParts};
        let (actions, link) = established_bundle();
        let asked = Asked::default();
        actions.set_egress_gate(Some(gate(&asked)));
        let none = crate::metadata::PushMetadata::default();
        for (text, admitted) in [("lab/a", true), ("lab/secret/a", false)] {
            let id = crate::wire_key::MappedId::new(7).expect("not zero");
            let key = NamedKey::under(text, crate::named_key::Prefix::of(id, text))
                .expect("a key under its declaration");
            let parts = PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(b"v"),
                meta: &none,
            };
            let kept = parts.kept_head(key).expect("the key's head");
            let before = written(&link);
            let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
            let put = HeadPut::of(kept, crate::byte_run::RunRef::of(b"v"));
            assert_eq!(
                actions.send_kept(
                    &KeptPut::of(kept_key, &put, &None, SEND, ()),
                    PushAsk::Send(EgressAsk::Admission)
                ),
                Some(Ok(Probed::Sent)),
                "{text}"
            );
            assert_eq!(written(&link) > before, admitted, "{text}");
        }
        assert_eq!(asked_of(&asked).len(), 2, "each put is asked once");
    }

    /// A pass of a put whose Push is a chain of fragments asks its gate once and sends the chain in
    /// the same call (`PushAsk::Pass`), under a gate that admits one message whole. The CONTROL is
    /// the same Push offered, which no offer begins: nothing written, the gate asked whole all the
    /// same. Turned red by a pass that leaves the chain to its caller, or that asks the gate whole
    /// again for it (refused, nothing written).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_pass_of_a_chain_asks_its_gate_once_and_sends_it() {
        use crate::session_actions::{Probed, PushAsk, PushParts};
        let (actions, link) = established_bundle();
        let none = crate::metadata::PushMetadata::default();
        let value = alloc::vec![7u8; 70_000];
        let parts = PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(&value),
            meta: &none,
        };
        let key = NamedKey::literal("lab/a").expect("a key");

        for (how, answer) in [
            (PushAsk::Offer(EgressAsk::Admission), Probed::Chain),
            (PushAsk::Pass, Probed::Sent),
        ] {
            let asked_whole = Arc::new(AtomicUsize::new(0));
            actions.set_egress_gate(Some(one_message(&asked_whole)));
            let before = written(&link);
            assert_eq!(
                actions.send_put(key, parts, SEND, how),
                Some(Ok(answer)),
                "{how:?}"
            );
            assert_eq!(asked_whole.load(Ordering::SeqCst), 1, "{how:?}: asked once");
            assert_eq!(
                written(&link) > before,
                how == PushAsk::Pass,
                "{how:?}: written by the pass alone"
            );
        }
    }

    /// A Push its sender asks the link's room for is judged as the gate answers it, asked as the
    /// sender names: kept where the gate admits it, `None` where it refuses it, and a Push offered
    /// again (`EgressAsk::Qos`) not asked whether it leaves. The CONTROL is the same Push on the
    /// link before it has a gate, kept and asked nothing. Turned red by a judgement that asks the
    /// gate whole whatever its caller names, or that keeps a Push the gate refused
    /// (`SessionLinkActions::egress_judged_for_room`).
    #[test]
    fn a_push_judged_for_its_room_is_what_the_gate_leaves_of_it() {
        let (actions, _link) = established_bundle();
        let owned = || {
            NetworkMessage::Push(Box::new(
                crate::push_build::build_push_literal("lab/a", b"value").expect("a push"),
            ))
        };
        let judged = |ask: EgressAsk| {
            actions
                .egress_judged_for_room(owned(), true, true, Priority::DEFAULT, ask)
                .map(|kept| kept.map(|(_, express, priority)| (express, priority)))
        };
        let kept = Ok(Some((true, Priority::DEFAULT)));
        assert_eq!(judged(EgressAsk::Admission), kept, "CONTROL: no gate");

        let asked_whole = Arc::new(AtomicUsize::new(0));
        actions.set_egress_gate(Some(one_message(&asked_whole)));
        assert_eq!(judged(EgressAsk::Admission), kept, "the first message");
        assert_eq!(judged(EgressAsk::Qos), kept, "offered again");
        assert_eq!(asked_whole.load(Ordering::SeqCst), 1, "asked whole once");
        assert_eq!(
            judged(EgressAsk::Admission),
            Ok(None),
            "a second message is refused"
        );
    }

    /// A Push judged for its room and sent under the room it then takes
    /// (`SessionLinkActions::send_network_message_reserved_chain`) is written, and the gate is
    /// asked of it once, as a Push of its literal, by the judgement and never by the send. The
    /// CONTROL is the judgement, which writes nothing. Turned red by a reserved send that asks the
    /// gate again, or by a judgement that hands the gate another kind or key.
    #[test]
    fn a_push_sent_under_the_room_of_its_judgement_asks_the_gate_nothing_more() {
        let (actions, link) = established_bundle();
        let asked = Asked::default();
        actions.set_egress_gate(Some(gate(&asked)));
        let push = crate::push_build::build_push_literal("lab/open/a", b"value").expect("a push");
        let (msg, express, priority) = actions
            .egress_judged_for_room(
                NetworkMessage::Push(Box::new(push)),
                true,
                true,
                Priority::DEFAULT,
                EgressAsk::Admission,
            )
            .expect("a publication's judgement tells its sender nothing")
            .expect("the gate admits it");
        assert_eq!(
            asked_of(&asked),
            [(
                JudgedKind::Push(DataArm::Put),
                Some(String::from("lab/open/a"))
            )],
            "asked once, as a Push of its literal"
        );
        assert_eq!(written(&link), 0, "CONTROL: a judgement writes nothing");
        assert_eq!(
            actions.send_network_message_reserved_chain(
                msg,
                true,
                express,
                priority,
                crate::link::RoomPermit::trivial()
            ),
            Ok(())
        );
        assert_ne!(written(&link), 0, "the Push is written under its room");
        assert!(
            asked_of(&asked).is_empty(),
            "the reserved send asks the gate nothing"
        );
    }

    /// A put asked room for from its parts (`SessionLinkActions::promise_push`) and sent under that
    /// room (`SessionLinkActions::send_promised_push`) is written in the frames the owned message
    /// of the same parts is under its own (`SessionLinkActions::send_network_message_reserved_chain`),
    /// one that fits a frame and one cut to a chain alike, the gate asked of it once, by the
    /// promise; one the gate refuses is answered so and holds no room. The CONTROL is the promise,
    /// which writes nothing. A build without the fragmentation cuts no chain: the put no frame
    /// holds is refused under its room as the owned message is, with nothing written. Turned red
    /// by a send that asks the gate again or writes the put in another form, by a promise that
    /// keeps a put the gate refused, or by a long put that answers otherwise than the owned one.
    #[test]
    fn a_put_promised_room_from_its_parts_is_written_as_the_owned_one() {
        use crate::session_actions::{Probed, PushParts, PushPromise};

        const LONG: &[u8] = &[0x5a; 70_000];
        #[cfg(feature = "transport-fragmentation")]
        const WRITTEN: [&[u8]; 2] = [b"value", LONG];
        #[cfg(not(feature = "transport-fragmentation"))]
        const WRITTEN: [&[u8]; 1] = [b"value"];
        let meta = crate::metadata::PushMetadata::default();
        let key = NamedKey::literal("lab/open/a").expect("a key");
        for value in WRITTEN {
            let parts = PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(value),
                meta: &meta,
            };
            let (actions, link) = established_bundle();
            let asked = Asked::default();
            actions.set_egress_gate(Some(gate(&asked)));
            let Some(Ok(PushPromise::Held(mut room))) =
                actions.promise_push(key, parts, SEND, EgressAsk::Admission)
            else {
                panic!("the link promises the put room");
            };
            assert_eq!(
                asked_of(&asked),
                [(
                    JudgedKind::Push(DataArm::Put),
                    Some(String::from("lab/open/a"))
                )],
                "asked once, as a Push of its literal"
            );
            assert_eq!(written(&link), 0, "CONTROL: a promise writes nothing");
            assert_eq!(
                actions.send_promised_push(key, parts, &mut room),
                Some(Ok(Probed::Sent))
            );
            assert!(
                asked_of(&asked).is_empty(),
                "the send asks the gate nothing"
            );

            let (owned, owned_link) = established_bundle();
            let push = crate::push_build::build_push_literal("lab/open/a", value).expect("a push");
            assert_eq!(
                owned.send_network_message_reserved_chain(
                    NetworkMessage::Push(Box::new(push)),
                    SEND.reliable,
                    SEND.express,
                    SEND.priority,
                    crate::link::RoomPermit::trivial()
                ),
                Ok(())
            );
            let frames =
                |link: &CountingLink| link.frames.lock().expect("no write panicked").clone();
            assert_ne!(written(&link), 0, "the put is written under its room");
            assert!(
                frames(&link) == frames(&owned_link),
                "a put of {} bytes is written as the owned message is",
                value.len()
            );

            let asked_whole = Arc::new(AtomicUsize::new(1));
            actions.set_egress_gate(Some(one_message(&asked_whole)));
            assert!(
                matches!(
                    actions.promise_push(key, parts, SEND, EgressAsk::Admission),
                    Some(Ok(PushPromise::Refused))
                ),
                "a put its gate refuses is promised nothing"
            );
        }

        #[cfg(not(feature = "transport-fragmentation"))]
        {
            let parts = PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(LONG),
                meta: &meta,
            };
            let (actions, link) = established_bundle();
            let Some(Ok(PushPromise::Held(mut room))) =
                actions.promise_push(key, parts, SEND, EgressAsk::Admission)
            else {
                panic!("the link promises the long put the room of one frame");
            };
            let sent = actions.send_promised_push(key, parts, &mut room);

            let (owned, owned_link) = established_bundle();
            let push = crate::push_build::build_push_literal("lab/open/a", LONG).expect("a push");
            let refused = owned
                .send_network_message_reserved_chain(
                    NetworkMessage::Push(Box::new(push)),
                    SEND.reliable,
                    SEND.express,
                    SEND.priority,
                    crate::link::RoomPermit::trivial(),
                )
                .expect_err("CONTROL: no frame holds the owned long put");
            assert!(matches!(refused, SendWireError::Codec(_)), "{refused:?}");
            assert_eq!(sent, Some(Err(refused)), "refused as the owned one is");
            assert_eq!(
                (written(&link), written(&owned_link)),
                (0, 0),
                "nothing of either is written"
            );
        }
    }

    /// A put of more frames than its link promises together is promised the room of its first frame
    /// where its sender comes back for the rest, begins under it, and goes on to its end once the
    /// link has room again, in the frames an unbroken send leaves: written from its parts and as
    /// the owned message alike. Meanwhile the link promises another sender nothing. CONTROL: a
    /// sender that does not come back is promised every frame or none. Turned red by a promise
    /// that asks every frame of a sender that comes back, a chain its place cuts where the link
    /// has no room, or room promised behind the chain (`SessionLinkActions::promise_frames`).
    #[cfg(wz_chain_to_end)]
    #[test]
    fn a_put_promised_its_first_frame_goes_on_to_its_end() {
        use crate::session_actions::{Probed, PushParts, PushPromise};

        const LONG: &[u8] = &[0x5a; 200_000];
        let meta = crate::metadata::PushMetadata::default();
        let key = NamedKey::literal("lab/open/a").expect("a key");
        let parts_of = |value: &'static [u8]| PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(value),
            meta: &meta,
        };
        let push = crate::push_build::build_push_literal("lab/open/a", LONG).expect("a push");
        let frames = |link: &CountingLink| link.frames.lock().expect("no write panicked").clone();
        let (unbroken, whole) = established_bundle();
        assert_eq!(
            unbroken.send_network_message_reserved_chain(
                NetworkMessage::Push(Box::new(push.clone())),
                SEND.reliable,
                SEND.express,
                SEND.priority,
                crate::link::RoomPermit::trivial()
            ),
            Ok(())
        );
        assert!(written(&whole) > 2, "CONTROL: a chain of three or more");

        for owned in [false, true] {
            let (actions, link) = established_bundle();
            link.promises_one.store(true, Ordering::SeqCst);
            assert!(
                matches!(
                    actions.promise_push(key, parts_of(LONG), SEND, EgressAsk::Admission),
                    Some(Ok(PushPromise::NoRoom))
                ),
                "CONTROL: a sender that does not come back"
            );
            actions.set_chain_sender(7);
            let Some(Ok(PushPromise::Held(mut room))) =
                actions.promise_push(key, parts_of(LONG), SEND, EgressAsk::Admission)
            else {
                panic!("the link promises the put its first frame");
            };
            let mut frames_room = actions
                .promise_frames(SEND.reliable, SEND.priority, 4)
                .expect("the link sends")
                .expect("the link promises the message its first frame");
            let mut send = || {
                if owned {
                    Some(actions.send_promised_message(
                        &push,
                        SEND.reliable,
                        SEND.express,
                        SEND.priority,
                        &mut frames_room,
                    ))
                } else {
                    actions.send_promised_push(key, parts_of(LONG), &mut room)
                }
            };
            link.full.store(true, Ordering::SeqCst);
            assert_eq!(send(), Some(Ok(Probed::NoRoom)));
            assert_eq!(written(&link), 1, "the first frame, under its room");
            actions.set_chain_sender(8);
            assert!(
                matches!(
                    actions.promise_push(key, parts_of(b"v"), SEND, EgressAsk::Admission),
                    Some(Ok(PushPromise::NoRoom))
                ),
                "no room is promised behind the chain"
            );
            actions.set_chain_sender(7);
            link.full.store(false, Ordering::SeqCst);
            assert_eq!(send(), Some(Ok(Probed::Sent)));
            assert!(
                frames(&link) == frames(&whole),
                "the frames of an unbroken send, owned: {owned}"
            );
        }
    }

    /// A put sent under a group's promised room is kept by its sender while the link has no room for
    /// the rest of its chain, and cut by the send its sender makes as it comes back no more: both
    /// answer that it found no room, nothing of it leaves twice, the cut tells the members to let go
    /// of what they hold of it, and the group stays open for the next sender. CONTROL: a sender
    /// behind the kept chain is promised nothing. Turned red by a cut that keeps the chain
    /// (`FramesRoom::on_group`), or by a cut made as a peer's promised send, which answers that the
    /// put was sent (`DispatchStage::GROUP_OVER`).
    #[cfg(all(wz_chain_to_end, wz_group_promises))]
    #[test]
    fn a_groups_promised_put_is_cut_once_its_sender_comes_no_more_and_closes_nothing() {
        use crate::session_actions::{Probed, PushParts, PushPromise};

        const LONG: &[u8] = &[0x5a; 200_000];
        let meta = crate::metadata::PushMetadata::default();
        let key = NamedKey::literal("lab/open/a").expect("a key");
        let parts_of = |value: &'static [u8]| PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(value),
            meta: &meta,
        };
        let (actions, link) = established_bundle();
        link.promises_one.store(true, Ordering::SeqCst);
        actions.set_chain_sender(7);
        let Some(Ok(PushPromise::Held(mut room))) =
            actions.promise_push(key, parts_of(LONG), SEND, EgressAsk::Admission)
        else {
            panic!("the link promises the put its first frame");
        };
        room.on_group(false);
        link.full.store(true, Ordering::SeqCst);
        for pass in ["begun", "gone on with"] {
            assert_eq!(
                actions.send_promised_push(key, parts_of(LONG), &mut room),
                Some(Ok(Probed::NoRoom)),
                "{pass}"
            );
            assert_eq!(written(&link), 1, "{pass}: the first frame, once");
        }
        let promised_behind = || {
            actions.set_chain_sender(8);
            let promised = matches!(
                actions.promise_push(key, parts_of(b"v"), SEND, EgressAsk::Admission),
                Some(Ok(PushPromise::Held(_)))
            );
            actions.set_chain_sender(7);
            promised
        };
        assert!(!promised_behind(), "CONTROL: the chain is kept");

        room.on_group(true);
        assert_eq!(
            actions.send_promised_push(key, parts_of(LONG), &mut room),
            Some(Ok(Probed::NoRoom)),
            "cut"
        );
        let left = link.frames.lock().expect("no write panicked").clone();
        assert_eq!(
            left.len(),
            2,
            "the first frame, and the stop of a cut chain"
        );
        assert!(left[1].len() < 16, "the stop carries nothing of the put");
        assert!(promised_behind(), "nothing of the chain is kept");
        assert_eq!(
            link.closed.load(Ordering::SeqCst),
            0,
            "the group stays open"
        );
    }

    /// A gate that gives what it admits a QoS of its own (`EgressVerdict::AdmitWith`) has each
    /// send write the message as the same send of a message that carried that QoS would.
    #[cfg(wz_egress_qos)]
    mod overwrite {
        use alloc::boxed::Box;
        use alloc::vec::Vec;

        use super::{established_bundle, Actions, SEND};
        use crate::judged::JudgedFacts;
        use crate::metadata::PushMetadata;
        use crate::named_key::NamedKey;
        use crate::network_message::NetworkMessage;
        use crate::qos::Priority;
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        use crate::query_parts::{GetParts, QueryParts};
        use crate::sample::QosLevel;
        use crate::session_actions::{
            EgressAsk, EgressVerdict, Probed, PushParts, PushPromise, SendAs,
        };
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        use crate::wire_key::WireKey;

        /// The QoS the gate gives: a band and a flag no send below names of itself.
        const GIVEN: QosLevel = QosLevel::DEFAULT
            .with_priority(Priority::RealTime)
            .with_express(true);

        /// One send of each kind a QoS overwrite governs, of a message that carries `qos` where
        /// it is `Some`, and of one that carries none of its own where it is `None`.
        type Sending = fn(&Actions, Option<QosLevel>);

        fn sent_as(qos: Option<QosLevel>) -> SendAs {
            qos.map_or(SEND, |qos| SendAs {
                express: qos.is_express(),
                priority: qos.priority(),
                ..SEND
            })
        }

        fn owned(qos: Option<QosLevel>) -> NetworkMessage {
            let mut push =
                crate::push_build::build_push_literal("lab/a", b"value").expect("a push");
            if let Some(qos) = qos {
                crate::declare_ext_qos::set_push_qos(&mut push, qos).expect("the QoS is set");
            }
            NetworkMessage::Push(Box::new(push))
        }

        fn put(actions: &Actions, qos: Option<QosLevel>) {
            let key = NamedKey::literal("lab/a").expect("a key");
            assert_eq!(
                actions.send_plain_put_qos(key, b"value", qos, sent_as(qos)),
                Some(Ok(()))
            );
        }

        fn owned_put(actions: &Actions, qos: Option<QosLevel>) {
            let send = sent_as(qos);
            assert_eq!(
                actions.send_network_message_qos(owned(qos), true, true, send.priority),
                Ok(())
            );
        }

        fn offered_put(actions: &Actions, qos: Option<QosLevel>) {
            let send = sent_as(qos);
            assert!(actions
                .try_send_network_message_qos(&owned(qos), true, true, send.priority)
                .is_ok());
        }

        fn literal_put(actions: &Actions, qos: Option<QosLevel>) {
            match qos {
                None => assert_eq!(actions.send_push_literal("lab/a", b"value", true), Ok(())),
                Some(_) => owned_put(actions, qos),
            }
        }

        fn put_with_meta(actions: &Actions, qos: Option<QosLevel>) {
            let meta = PushMetadata {
                qos,
                ..PushMetadata::default()
            };
            assert_eq!(
                actions.send_push_with_meta_literal("lab/a", b"value", true, &meta),
                Ok(())
            );
        }

        fn promised_put(actions: &Actions, qos: Option<QosLevel>) {
            let key = NamedKey::literal("lab/a").expect("a key");
            let meta = PushMetadata {
                qos,
                ..PushMetadata::default()
            };
            let parts = PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(b"value"),
                meta: &meta,
            };
            let Some(Ok(PushPromise::Held(mut room))) =
                actions.promise_push(key, parts, sent_as(qos), EgressAsk::Admission)
            else {
                panic!("the link promises the put room");
            };
            assert_eq!(
                actions.send_promised_push(key, parts, &mut room),
                Some(Ok(Probed::Sent))
            );
        }

        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        fn get(actions: &Actions, qos: Option<QosLevel>) {
            assert_eq!(
                actions.send_get_parts(GetParts {
                    rid: 3,
                    key: WireKey::literal("lab/a").expect("a key"),
                    query: &QueryParts {
                        qos: qos.unwrap_or(QosLevel::DEFAULT),
                        ..QueryParts::PLAIN
                    },
                }),
                Ok(())
            );
        }

        const SENDS: [(Sending, &str); 6] = [
            (put, "put"),
            (owned_put, "owned put"),
            (offered_put, "offered put"),
            (literal_put, "literal put"),
            (put_with_meta, "put with metadata"),
            (promised_put, "put under a promise of its room"),
        ];

        /// A get, where the build writes Query bodies.
        #[cfg(all(feature = "request-query", feature = "storage-profile"))]
        const GETS: [(Sending, &str); 1] = [(get, "get")];
        #[cfg(not(all(feature = "request-query", feature = "storage-profile")))]
        const GETS: [(Sending, &str); 0] = [];

        /// The frames a new established link is handed by `send` of a message carrying `qos`,
        /// under a gate that answers `verdict` where one is given.
        fn frames(
            verdict: Option<EgressVerdict>,
            send: Sending,
            qos: Option<QosLevel>,
        ) -> Vec<Vec<u8>> {
            let (actions, link) = established_bundle();
            let before = link.frames.lock().expect("no write panicked").len();
            if let Some(verdict) = verdict {
                actions.set_egress_gate(Some(Box::new(
                    move |_: &JudgedFacts<'_>, _: &Actions, _: EgressAsk| verdict,
                )));
            }
            send(&actions, qos);
            let frames = link.frames.lock().expect("no write panicked");
            frames[before..].to_vec()
        }

        /// Each send of a message the gate gives `GIVEN` writes the frames the same send of a
        /// message carrying `GIVEN` writes under no gate. The CONTROL is the send under a gate
        /// that admits it as it is, which writes other frames. Turned red by a send that admits
        /// the message without writing the QoS the gate gives (`send_plain_put_qos`,
        /// `send_network_message_qos`, `try_send_network_message_qos`, `dispatch_own_push`,
        /// `send_get_parts`), or that sends or drains it on its own band and flag.
        #[test]
        fn a_message_the_gate_gives_a_qos_is_written_as_one_that_carried_it() {
            for (send, name) in SENDS.into_iter().chain(GETS) {
                let given = frames(Some(EgressVerdict::AdmitWith(GIVEN)), send, None);
                assert!(!given.is_empty(), "{name}: the message is written");
                assert_eq!(
                    given,
                    frames(None, send, Some(GIVEN)),
                    "{name}: as one that carried the QoS"
                );
                assert_ne!(
                    given,
                    frames(Some(EgressVerdict::Admit), send, None),
                    "CONTROL {name}: one admitted as it is is written otherwise"
                );
            }
        }

        /// A put judged for its room (`egress_judged_for_room`) and sent under room taken for
        /// what the judgement handed back.
        fn judged_put(actions: &Actions, qos: Option<QosLevel>) {
            let send = sent_as(qos);
            let (msg, express, priority) = actions
                .egress_judged_for_room(
                    owned(qos),
                    true,
                    send.express,
                    send.priority,
                    EgressAsk::Admission,
                )
                .expect("a publication's judgement tells its sender nothing")
                .expect("the gate admits it");
            assert_eq!(
                actions.send_network_message_reserved_chain(
                    msg,
                    true,
                    express,
                    priority,
                    crate::link::RoomPermit::trivial()
                ),
                Ok(())
            );
        }

        /// A message judged for its room under a gate that gives it `GIVEN` is handed back with
        /// that QoS's flag and band, and the send under its room writes the frames the same send
        /// of a message carrying `GIVEN` writes under no gate. The CONTROL is the judgement of a
        /// gate that admits it as it is, written otherwise. Turned red by a judgement that hands
        /// the message back with the QoS, the flag or the band it came with.
        #[test]
        fn a_message_judged_for_its_room_carries_the_qos_the_gate_gives() {
            let (actions, _link) = established_bundle();
            actions.set_egress_gate(Some(Box::new(
                |_: &JudgedFacts<'_>, _: &Actions, _: EgressAsk| EgressVerdict::AdmitWith(GIVEN),
            )));
            let (_, express, priority) = actions
                .egress_judged_for_room(
                    owned(None),
                    true,
                    false,
                    Priority::DEFAULT,
                    EgressAsk::Admission,
                )
                .expect("a publication's judgement tells its sender nothing")
                .expect("the gate admits it");
            assert_eq!(
                (express, priority),
                (GIVEN.is_express(), GIVEN.priority()),
                "the flag and the band of the QoS the gate gives"
            );

            let given = frames(Some(EgressVerdict::AdmitWith(GIVEN)), judged_put, None);
            assert!(!given.is_empty(), "the message is written");
            assert_eq!(
                given,
                frames(None, judged_put, Some(GIVEN)),
                "as one that carried the QoS"
            );
            assert_ne!(
                given,
                frames(Some(EgressVerdict::Admit), judged_put, None),
                "CONTROL: one admitted as it is is written otherwise"
            );
        }
    }
}

/// What the bundle records of a peer's InitSyn and OpenSyn. Those facts are the acceptor's: a
/// build with the accepting role takes an InitSyn's when its step admits it (`admit_init`) and an
/// OpenSyn's cookie as it is read, and a build without it takes none, so what an initiator took
/// off the InitAck stands. Reading an Init records nothing of it.
#[cfg(any(feature = "codec-init-body", feature = "codec-open-body"))]
mod handshake_records {
    use alloc::vec;

    use super::bundle;

    #[cfg(feature = "codec-init-body")]
    const ACCEPTS: bool = cfg!(feature = "session-unicast-accept");

    /// The InitSyn's zid where the cookie binds it and where the routing reads it, its role,
    /// and its caps where the InitAck answers them: none of them as the InitSyn is read, all of them
    /// once its admission records it, and only with the accepting role. Turned red by a read that
    /// records an Init's facts, or an admission that records an InitSyn's without that role.
    #[cfg(feature = "codec-init-body")]
    #[test]
    fn a_peer_init_syn_is_recorded_only_with_the_accepting_role() {
        use wz_codecs::wire_const::{FLAG_T_INIT_S, PROTOCOL_VERSION, T_MID_INIT};
        const ZID: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
        let (actions, _link) = bundle();
        // Role peer (wire 1) and a 4-byte zid, then the size block: SN resolution, batch size.
        let init_syn = vec![
            FLAG_T_INIT_S | T_MID_INIT,
            PROTOCOL_VERSION,
            0x31,
            ZID[0],
            ZID[1],
            ZID[2],
            ZID[3],
            0x00,
            0x00,
            0x00,
        ];
        let frame = actions
            .handle_inbound(&init_syn)
            .expect("the InitSyn decodes in either build");
        assert_eq!(
            actions.fact_remote_peer_zid(|slot| *slot),
            None,
            "reading the InitSyn records nothing of it"
        );
        actions.admit_init(&frame.control_facts());
        let routed = actions.fact_remote_peer_zid(|slot| *slot);
        let caps = actions.fact_inbound_peer_init_caps(|slot| slot.is_some());
        let expected = ACCEPTS.then_some(&ZID[..]);
        assert_eq!(
            routed.as_deref(),
            expected,
            "the zid the routing reads and the cookie binds"
        );
        assert_eq!(
            actions.peer_whatami_wire(),
            ACCEPTS.then_some(1),
            "the role"
        );
        assert_eq!(caps, ACCEPTS, "the caps the InitAck answers");
    }

    /// The zid an InitAck's read made is the one its admission records, and facts that name no zid
    /// record none over the one recorded before; the receipt of either records nothing. Turned red
    /// by a read that hands no zid on, by a record that keeps a zid other than the facts', or by a
    /// receipt that records an Init's facts.
    #[cfg(all(
        feature = "codec-init-body",
        feature = "alloc",
        feature = "codec-frame",
        feature = "session-unicast"
    ))]
    #[test]
    fn an_init_ack_records_the_zid_its_read_made() {
        use crate::inbound::{control_read_of, ControlFacts, InitFacts};
        use wz_codecs::wire_const::{FLAG_T_INIT_A, PROTOCOL_VERSION, T_MID_INIT};
        const ZID: [u8; 2] = [0xAA, 0xBB];
        let (actions, _link) = bundle();
        // A 2-byte zid (its length less one in the high nibble), then a 3-byte cookie.
        let wire = [
            T_MID_INIT | FLAG_T_INIT_A,
            PROTOCOL_VERSION,
            0x12,
            ZID[0],
            ZID[1],
            0x03,
            0x01,
            0x02,
            0x03,
        ];
        let (read, _) =
            control_read_of(crate::ext_admit::ChainRules::BUILD, &wire).expect("an InitAck");
        let facts = *read.facts();
        actions.observe_control(&facts, crate::session_actions::TurnTime(0));
        assert_eq!(
            actions.fact_remote_peer_zid(|slot| *slot),
            None,
            "the receipt records nothing of an Init"
        );
        actions.admit_init(&facts);
        assert_eq!(
            actions.fact_remote_peer_zid(|slot| *slot).as_deref(),
            Some(&ZID[..]),
            "the zid the read made"
        );
        let ControlFacts::Init(init) = facts else {
            panic!("an Init: {facts:?}");
        };
        actions.admit_init(&ControlFacts::Init(InitFacts { zid: None, ..init }));
        assert_eq!(
            actions.fact_remote_peer_zid(|slot| *slot),
            None,
            "facts that name no zid record none"
        );
    }

    /// The OpenSyn's echoed cookie, which the admission checks, kept by the accepting role alone:
    /// a build without it has no place for one, and admits no OpenSyn. Its lease is taken by
    /// neither build as it is read: only an admitted OpenSyn gives one. Turned red by a dial-only
    /// build whose guard admits an OpenSyn (`cookie_valid` reading a cookie nobody kept).
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn a_peer_open_syn_cookie_is_kept_only_with_the_accepting_role() {
        use wz_codecs::wire_const::T_MID_OPEN;
        let (actions, _link) = bundle();
        // A lease of 5 ms, initial SN 0, and a 4-byte cookie.
        let open_syn = vec![T_MID_OPEN, 0x05, 0x00, 0x04, 0xDE, 0xAD, 0xBE, 0xEF];
        actions
            .handle_inbound(&open_syn)
            .expect("the OpenSyn decodes in either build");
        #[cfg(feature = "session-unicast-accept")]
        assert!(
            actions.fact_inbound_opensyn_cookie(|slot| slot.is_some()),
            "the echoed cookie"
        );
        assert!(
            !actions.cookie_valid(),
            "an OpenSyn no InitAck of this session answered opens nothing"
        );
        assert!(
            actions.fact_peer_open_lease_ms(|slot| slot.is_none()),
            "no lease is taken from an OpenSyn that was only read"
        );
    }
}

/// The heap path's handshake senders hand the link the message their encoder answers: one write
/// each for the opener's InitSyn and OpenSyn. A message the encoder refused is not sent; the
/// fields of these four leave no input that reaches it, which is why this reads the sent arm.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-open",
    not(feature = "tx-lend-only")
))]
#[test]
fn the_heap_paths_opening_handshake_reaches_the_link() {
    use crate::session_fsm_unicast::SessionFsmUnicastActions;
    let (actions, link) = bundle();
    let mut binding = super::SessionActionsBinding::<PlainRuntime, StillClock>::new(
        Arc::clone(&actions),
        NoEntropy,
    );
    binding.link_driver_open();
    binding.send_init_syn();
    assert_eq!(link.written.load(Ordering::SeqCst), 1, "the InitSyn");
    binding.send_open_syn();
    assert_eq!(link.written.load(Ordering::SeqCst), 2, "and the OpenSyn");
}

/// What an acceptor holds between its InitAck and the OpenSyn, by its build. With the stateless
/// acceptor (`accept-cookie`) under the policy's `stateless`, the InitAck mints a cookie under a
/// nonce drawn for the handshake: the test's source is dry, so none is drawn and no OpenSyn is
/// admitted. Without it, as the zenoh-pico preset builds the session core, every accept is held, as
/// under every held value of the policy: under `fixed` or `unchecked` nothing is drawn, the accept is
/// marked pending, and the OpenSyn that echoes the session's configured cookie (empty here) is
/// admitted, and under `drawn` the dry source leaves no accept to open. Turned red by a
/// `fixed_cookie` that reads the policy alone in a build without the stateless acceptor, or by a
/// held InitAck that leaves the accept unmarked.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-accept"
))]
#[test]
fn an_acceptor_without_the_stateless_cookie_holds_its_accept() {
    use crate::session_fsm_unicast::SessionFsmUnicastActions;
    use wz_codecs::wire_const::{FLAG_T_INIT_S, PROTOCOL_VERSION, T_MID_INIT, T_MID_OPEN};

    let value = params().policy.handshake_cookie();
    let held = !cfg!(feature = "accept-cookie")
        || !matches!(value, crate::policy::HandshakeCookie::Stateless);
    // The dry source draws no bytes for an accept under `drawn` to wait for.
    let marked = held && !matches!(value, crate::policy::HandshakeCookie::Drawn);
    let (actions, _link) = bundle();
    let mut binding = super::SessionActionsBinding::<PlainRuntime, StillClock>::new(
        Arc::clone(&actions),
        NoEntropy,
    );
    // A peer's InitSyn: role peer (wire 1) and a 4-byte zid, then the size block.
    let init_syn = vec![
        FLAG_T_INIT_S | T_MID_INIT,
        PROTOCOL_VERSION,
        0x31,
        0xB0,
        0xB1,
        0xB2,
        0xB3,
        0x00,
        0x00,
        0x00,
    ];
    actions
        .handle_inbound(&init_syn)
        .expect("the InitSyn decodes");
    binding.send_init_ack_with_cookie();
    assert_eq!(
        actions.fixed_cookie(),
        held,
        "the accept is held where the build mints no cookie"
    );
    assert_eq!(
        actions.cookie_nonce(),
        marked.then_some(super::FIXED_COOKIE_PENDING),
        "a held accept is marked pending; a minted or a drawn one under a dry source has no nonce"
    );
    // The peer's OpenSyn: a lease of 5 ms, initial SN 0, and the empty cookie it was handed.
    let open_syn = vec![T_MID_OPEN, 0x05, 0x00, 0x00];
    actions
        .handle_inbound(&open_syn)
        .expect("the OpenSyn decodes");
    assert_eq!(
        actions.cookie_valid(),
        marked,
        "the echo of the configured cookie opens a held accept, and no minted or drawn one"
    );
}

/// The refusal beside the admission above, by the policy's value: an OpenSyn whose cookie is not
/// the one the InitAck carried opens nothing under `fixed` and `stateless`, and opens the
/// accept under `unchecked`, as zenoh-pico's acceptor reads no cookie off its OpenSyn. Without
/// the stateless acceptor (`accept-cookie`, off in the zenoh-pico preset) every accept is held and
/// marked pending, `stateless` as `fixed`, and under `fixed` the OpenSyn's cookie is compared
/// with the session's configured one (empty here), so one byte the acceptor never sent is refused
/// while the mark stands. With it under `stateless`, the dry source drew no nonce and nothing was
/// minted, so that OpenSyn is refused too. Under every value an OpenSyn before any InitAck opens
/// nothing. Its name extends the test above so that the non-default legs' filter of the held build
/// runs both. Turned red by a `fixed` accept that admits any OpenSyn while it is pending, an
/// `unchecked` one that compares the cookie (`fixed_cookie_echoed`), or one that admits with no
/// accept pending.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-accept"
))]
#[test]
fn an_acceptor_without_the_stateless_cookie_holds_its_accept_from_another_cookie() {
    use crate::policy::HandshakeCookie;
    use crate::session_fsm_unicast::SessionFsmUnicastActions;
    use wz_codecs::wire_const::{FLAG_T_INIT_S, PROTOCOL_VERSION, T_MID_INIT, T_MID_OPEN};

    let mut ran = 0;
    for (value, admits) in [
        (HandshakeCookie::Stateless, false),
        (HandshakeCookie::Fixed, false),
        (HandshakeCookie::Unchecked, true),
        (HandshakeCookie::Drawn, false),
    ] {
        let Some((actions, _link)) = bundle_with_handshake_cookie(value) else {
            continue;
        };
        ran += 1;
        // The dry source draws no bytes for a held accept to wait for either.
        let marked = match value {
            HandshakeCookie::Stateless => !cfg!(feature = "accept-cookie"),
            HandshakeCookie::Drawn => false,
            _ => true,
        };
        let mut binding = super::SessionActionsBinding::<PlainRuntime, StillClock>::new(
            Arc::clone(&actions),
            NoEntropy,
        );
        // The peer's OpenSyn: a lease of 5 ms, initial SN 0, and a cookie of one byte the
        // InitAck does not carry.
        let open_syn = vec![T_MID_OPEN, 0x05, 0x00, 0x01, 0xAA];
        actions
            .handle_inbound(&open_syn)
            .expect("the OpenSyn decodes");
        assert!(
            !actions.cookie_valid(),
            "{value:?}: an OpenSyn with no accept held opens nothing"
        );
        // A peer's InitSyn: role peer (wire 1) and a 4-byte zid, then the size block.
        let init_syn = vec![
            FLAG_T_INIT_S | T_MID_INIT,
            PROTOCOL_VERSION,
            0x31,
            0xB0,
            0xB1,
            0xB2,
            0xB3,
            0x00,
            0x00,
            0x00,
        ];
        actions
            .handle_inbound(&init_syn)
            .expect("the InitSyn decodes");
        binding.send_init_ack_with_cookie();
        assert_eq!(
            actions.cookie_nonce(),
            marked.then_some(super::FIXED_COOKIE_PENDING),
            "{value:?}: a held accept is marked pending; a minted or a drawn one under a dry \
             source has no nonce"
        );
        actions
            .handle_inbound(&open_syn)
            .expect("the OpenSyn decodes");
        assert_eq!(
            actions.cookie_valid(),
            admits,
            "{value:?}: an OpenSyn whose cookie is not the one the InitAck carried"
        );
    }
    assert!(ran >= 1, "the build's domain holds a value");
}

/// Under `handshake-cookie = drawn` the accept a source gave bytes for is held under those eight
/// bytes: an OpenSyn that echoes none, one byte of them changed or one byte fewer opens nothing,
/// and the one that echoes them does. Another link's draw is other bytes. Turned red by a
/// `hold_accept` that marks the accept without the bytes, or a `fixed_cookie_echoed` that compares
/// the configured cookie or admits any.
#[cfg(all(
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-accept"
))]
#[test]
fn a_drawn_cookie_opens_the_accept_that_echoes_it_alone() {
    use wz_codecs::wire_const::T_MID_OPEN;

    struct Counting(u8);
    impl crate::entropy::EntropySource for Counting {
        fn try_fill_bytes(
            &mut self,
            buf: &mut [u8],
        ) -> Result<(), crate::entropy::EntropyUnavailable> {
            for byte in buf {
                self.0 = self.0.wrapping_add(1);
                *byte = self.0;
            }
            Ok(())
        }
    }

    let mut source = Counting(0);
    let held = || bundle_with_handshake_cookie(crate::policy::HandshakeCookie::Drawn);
    let (Some((actions, _link)), Some((other, _other_link))) = (held(), held()) else {
        return;
    };
    let sent = actions
        .hold_accept(&mut source)
        .expect("the source gave eight bytes");
    assert_ne!(
        Some(sent),
        other.hold_accept(&mut source),
        "drawn for the link"
    );
    let echoes = |cookie: &[u8]| {
        // A lease of 5 ms, initial SN 0, then the cookie.
        let mut open_syn = vec![T_MID_OPEN, 0x05, 0x00, cookie.len() as u8];
        open_syn.extend_from_slice(cookie);
        actions
            .handle_inbound(&open_syn)
            .expect("the OpenSyn decodes");
        actions.cookie_valid()
    };
    let mut changed = sent;
    changed[7] ^= 1;
    assert!(!echoes(&[]), "no cookie");
    assert!(!echoes(&changed), "one byte changed");
    assert!(!echoes(&sent[..7]), "one byte fewer");
    assert!(echoes(&sent), "the bytes the InitAck carried");
}

/// The lend-only handshake senders write each message once, into a slot asked for by the bound
/// every handshake message fits and not by the message's own length, which nothing measures
/// before the write; the link is handed the bytes written. A slot shorter than the message
/// refuses it, counted, and nothing reaches the link.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "codec-init-body",
    feature = "codec-open-body",
    feature = "session-unicast-open"
))]
mod lent_handshake {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex;

    use super::{params, NoEntropy, PlainRuntime, StillClock};
    use crate::handshake_encode::HANDSHAKE_LEND_WANT;
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::session_actions::{SessionActionsBinding, SessionLinkActions};
    use crate::session_fsm_unicast::SessionFsmUnicastActions;
    use crate::session_init_params::SessionInitParams;

    /// A link that lends one slot of a fixed width, whatever it is asked for, and records each
    /// ask and each send, of a slot or of bytes.
    struct LendingLink {
        slot: Mutex<Vec<u8>>,
        asked: Mutex<Vec<usize>>,
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl LendingLink {
        fn of_width(width: usize) -> Arc<Self> {
            Arc::new(Self {
                slot: Mutex::new(alloc::vec![0; width]),
                asked: Mutex::new(Vec::new()),
                sent: Mutex::new(Vec::new()),
            })
        }
    }

    impl BoxedLinkDriver for LendingLink {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            self.asked.lock().expect("the asks").push(want);
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    /// A new session's action bundle over `link`, and the binding the machine drives it through.
    fn opener(
        link: &Arc<LendingLink>,
    ) -> (
        Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        SessionActionsBinding<PlainRuntime, StillClock>,
    ) {
        opener_of(link, params())
    }

    /// [`opener`] over the parameters `params`.
    fn opener_of(
        link: &Arc<LendingLink>,
        params: SessionInitParams,
    ) -> (
        Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        SessionActionsBinding<PlainRuntime, StillClock>,
    ) {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        let binding =
            SessionActionsBinding::<PlainRuntime, StillClock>::new(Arc::clone(&actions), NoEntropy);
        (actions, binding)
    }

    #[test]
    fn each_opening_message_asks_the_bound_and_sends_what_it_wrote() {
        let link = LendingLink::of_width(512);
        let (actions, mut binding) = opener(&link);
        binding.link_driver_open();
        binding.send_init_syn();
        binding.send_open_syn();
        assert_eq!(
            *link.asked.lock().expect("the asks"),
            [HANDSHAKE_LEND_WANT, HANDSHAKE_LEND_WANT],
            "each message asks for the bound, not for a length measured before the write"
        );
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "the InitSyn and the OpenSyn");
        assert_eq!(sent[0][0] & 0x1F, wz_codecs::wire_const::T_MID_INIT);
        assert_eq!(sent[1][0] & 0x1F, wz_codecs::wire_const::T_MID_OPEN);
        assert_eq!(actions.tx_refusals().no_slot, 0, "nothing was refused");
    }

    #[test]
    fn a_slot_shorter_than_the_init_syn_refuses_it_and_sends_nothing() {
        let link = LendingLink::of_width(4);
        let (actions, mut binding) = opener(&link);
        binding.link_driver_open();
        binding.send_init_syn();
        assert_eq!(*link.asked.lock().expect("the asks"), [HANDSHAKE_LEND_WANT]);
        assert!(link.sent.lock().expect("the sends").is_empty());
        assert_eq!(actions.tx_refusals().no_slot, 1, "the refusal is counted");
    }

    /// A lend-only Open stages the bound the session decided where it writes the Open, so the
    /// peer reads it off the OpenSyn, and an OpenSyn sent once the decision went to none carries
    /// none. A build that stages no handshake extension and has no `handshake-regions` writes its
    /// Open with no chain, whatever the facts hold, as zenoh-pico's Open carries none. Turned red
    /// by a lend-only Open that leaves the bound unstaged, which no other step of a lend-only
    /// session stages, or one of a build without the regions that writes it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-frame",
        feature = "session-unicast"
    ))]
    #[test]
    fn a_lent_open_syn_carries_the_bound_the_session_decided() {
        use crate::extbound::Bound;
        use crate::inbound::{control_read_of, ExtChainRead};
        let link = LendingLink::of_width(512);
        let (actions, mut binding) = opener(&link);
        binding.link_driver_open();
        actions.fact_local_remote_bound(|slot| *slot = Some(Bound::South));
        binding.send_open_syn();
        actions.fact_local_remote_bound(|slot| *slot = None);
        binding.send_open_syn();
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "both OpenSyns were sent");
        let bound_of = |bytes: &[u8]| {
            let (read, _) = control_read_of(crate::ext_admit::ChainRules::BUILD, bytes)
                .expect("an Open the reader reads");
            read.chain().remote_bound().ok()
        };
        // The reader of a build without the regions answers none whatever the Open carries, so
        // the bytes say what was written: a chain, the Z flag of the header.
        let has_chain = |bytes: &[u8]| bytes[0] & wz_codecs::wire_const::FLAG_T_Z != 0;
        let writes = cfg!(any(wz_ext_chains, feature = "handshake-regions"));
        assert_eq!(
            has_chain(sent[0].as_slice()),
            writes,
            "a chain on the first OpenSyn exactly where the build writes the bound"
        );
        let decided = if cfg!(feature = "handshake-regions") {
            Some(Some(Bound::South))
        } else {
            Some(None)
        };
        assert_eq!(
            bound_of(sent[0].as_slice()),
            decided,
            "the bound the session decided"
        );
        assert_eq!(
            bound_of(sent[1].as_slice()),
            Some(None),
            "a bound decided away is taken off the chain"
        );
    }

    /// The InitSyn and the OpenSyn a lend-only opener sends are the bytes the heap encoders write
    /// for its chains: the patch level on the InitSyn, and on the OpenSyn the bound the session
    /// decided. A build that stages no handshake extension writes both from its parameters
    /// (`encode_init_patch_into`, `encode_open_bound_into`) and one that stages writes them from
    /// its chains, and each lend-only leg runs this. A build that stages none and has no
    /// `handshake-regions` writes no bound, so its OpenSyn is the heap encoder's with no chain.
    /// Turned red by either writer putting another entry, header or value on the wire, or leaving
    /// the bound off where the build announces one.
    #[test]
    fn a_lent_opening_handshake_writes_the_bytes_of_its_chains() {
        use crate::extbound::{encode_remote_bound_ext, Bound};
        use crate::handshake_encode::{encode_init_with_caps, encode_open, InitCaps};
        let link = LendingLink::of_width(512);
        let (actions, mut binding) = opener(&link);
        binding.link_driver_open();
        binding.send_init_syn();
        actions.fact_local_remote_bound(|slot| *slot = Some(Bound::South));
        binding.send_open_syn();
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "the InitSyn and the OpenSyn");
        let params = params();
        // The InitSyn advertises the batch its link can receive, as the session's sender does.
        let caps = InitCaps {
            batch_size: actions.own_batch_advertisement(),
            ..InitCaps::of(&params)
        };
        // The patch level, and the digest of the build's key table where it has one.
        #[cfg(feature = "static-key-ids")]
        let table = crate::extkeytable::OWN_DIGEST.map(crate::extkeytable::encode_key_table_ext);
        #[cfg(not(feature = "static-key-ids"))]
        let table = None;
        let seeded: Vec<_> = core::iter::once(crate::extpatch::encode_patch_ext())
            .chain(table)
            .collect();
        let init_syn = encode_init_with_caps(&params, caps, false, seeded.as_slice().into(), None)
            .expect("the InitSyn the heap encoder writes");
        assert_eq!(
            sent[0], init_syn,
            "the InitSyn carries the patch level and the build's key table alone"
        );
        // A build that stages no handshake extension and has no `handshake-regions` writes no
        // bound, so its OpenSyn has no chain.
        let bound: Vec<_> = if cfg!(any(wz_ext_chains, feature = "handshake-regions")) {
            alloc::vec![encode_remote_bound_ext(Bound::South)]
        } else {
            Vec::new()
        };
        let open_syn =
            encode_open(&params, false, None, &bound).expect("the OpenSyn the heap encoder writes");
        assert_eq!(sent[1], open_syn, "the OpenSyn carries the bound alone");
    }

    /// Every lend-only control message is written by one writer, which holds the initiator's
    /// OpenSyn as it went out, and nothing of the InitSyn before it, for a replay that sends those
    /// very bytes again. A build whose domain of `handshake-stray-message` leaves the replay out
    /// holds nothing. Turned red by a writer that holds by a role other than the message's own
    /// (`write_control`'s `answer`), or that holds from where the message does not start.
    #[test]
    fn a_lent_open_syn_is_sent_again_as_written_and_the_init_syn_is_not_held() {
        use crate::policy::HandshakeStrayMessage;
        let mut replaying = params();
        let replays = replaying
            .policy
            .select_handshake_stray_message(HandshakeStrayMessage::IgnoreAndReplay)
            .is_ok();
        let link = LendingLink::of_width(512);
        let (actions, mut binding) = opener_of(&link, replaying);
        binding.link_driver_open();
        binding.send_init_syn();
        assert_eq!(actions.held_answer_len(), 0, "an InitSyn is never held");
        assert!(
            !actions.resend_held_answer(),
            "and so nothing is sent again"
        );
        binding.send_open_syn();
        let sent = link.sent.lock().expect("the sends").clone();
        assert_eq!(sent.len(), 2, "the InitSyn and the OpenSyn");
        if !replays {
            assert_eq!(actions.held_answer_len(), 0, "no hold without the replay");
            assert!(!actions.resend_held_answer());
            return;
        }
        assert_eq!(
            actions.held_answer_len(),
            sent[1].len(),
            "the OpenSyn, whole"
        );
        assert!(
            actions.resend_held_answer(),
            "the held OpenSyn is sent again"
        );
        let again = link.sent.lock().expect("the sends");
        assert_eq!(again.len(), 3);
        assert_eq!(again[2], sent[1], "as the very bytes that went out");
    }

    /// Whether the build writes a link's Close in its ring's record, as every frame of it is
    /// (`TxRoute::send_unframed`), and not as bytes the link takes as its last write.
    #[cfg(feature = "codec-close")]
    const CLOSE_IN_RECORD: bool = cfg!(all(
        wz_ring_place,
        not(feature = "fragment-pacing"),
        not(feature = "carries-close-tells-peers")
    ));

    /// The slots a Close asks its link for: one of its two bytes where it is written in the
    /// ring's record, and none where the link takes its bytes.
    #[cfg(feature = "codec-close")]
    fn asks_of_a_close() -> &'static [usize] {
        if CLOSE_IN_RECORD {
            &[2]
        } else {
            &[]
        }
    }

    /// The lend-only Close leaves as its two bytes, header and reason, by the door its build
    /// writes a link's own messages by ([`CLOSE_IN_RECORD`]). A link whose slot is too short for it
    /// still takes the bytes handed to it, and is sent nothing where the Close is written in the
    /// slot, which is counted a send refused for want of one. Turned red by a Close that takes the
    /// other door of the two, or a refused one no count tells.
    #[cfg(feature = "codec-close")]
    #[test]
    fn a_lent_close_carries_its_reason_by_its_builds_door() {
        for width in [512, 1] {
            let link = LendingLink::of_width(width);
            let (actions, _binding) = opener(&link);
            actions.close_here(super::super::ClosedBy::Machine, 0x02);
            assert_eq!(
                *link.asked.lock().expect("the asks"),
                asks_of_a_close(),
                "slot of {width}"
            );
            let refused = CLOSE_IN_RECORD && width < 2;
            assert_eq!(actions.tx_refusals().no_slot, u32::from(refused));
            let sent = link.sent.lock().expect("the sends");
            if refused {
                assert!(sent.is_empty(), "a record too short is sent with nothing");
                continue;
            }
            assert_eq!(sent.len(), 1, "slot of {width}");
            assert_eq!(sent[0][0] & 0x1F, wz_codecs::wire_const::T_MID_CLOSE);
            assert_eq!(&sent[0][1..], &[0x02], "the reason, and nothing after it");
        }
    }

    /// A lend-only session taken down at once (`close_for_capacity`) tells the peer why, as every
    /// profile does: the Close's two bytes leave by the door of its build ([`CLOSE_IN_RECORD`]).
    /// Turned red by a lend-only build that sends no Close there.
    #[cfg(all(feature = "codec-close", feature = "transport-keepalive"))]
    #[test]
    fn a_lend_only_session_closed_at_once_tells_the_peer_why() {
        let link = LendingLink::of_width(512);
        let (actions, _binding) = opener(&link);
        actions.close_for_capacity();
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "one Close");
        assert_eq!(sent[0][0] & 0x1F, wz_codecs::wire_const::T_MID_CLOSE);
        assert_eq!(
            &sent[0][1..],
            &[crate::close_reason::CloseReason::Unresponsive as u8],
            "the reason the node gives a session it cannot serve"
        );
        assert_eq!(*link.asked.lock().expect("the asks"), asks_of_a_close());
    }
}

/// Under `tx-lend-only` a frame the link lends no slot for is refused before a byte of it is
/// written, and takes no sequence number: the next frame of the conduit carries the one it would
/// have, so the reliable channel has no gap no frame fills. Turned red by an SN taken before the
/// slot is lent (a send place minting before its claim), whose next frame carries SN 1.
#[cfg(all(feature = "tx-lend-only", feature = "codec-push", feature = "alloc"))]
mod lent_frame_refusal {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{
        BoxedLinkDriver, LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot,
        TxSlotGrant,
    };
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::SessionLinkActions;

    /// A link of one slot that lends it only while `lends` says so, has no room while `full`
    /// says so, and keeps each frame sent.
    struct DryLink {
        lends: AtomicBool,
        full: AtomicBool,
        // Whether the slot comes with the answer of room, as a link of a pool lends it.
        lends_with_room: AtomicBool,
        slot: Mutex<Vec<u8>>,
        sent: Mutex<Vec<Vec<u8>>>,
        asked: Mutex<Vec<usize>>,
        aborts: AtomicUsize,
    }

    impl DryLink {
        fn of_width(width: usize, lends: bool) -> Arc<Self> {
            Arc::new(Self {
                lends: AtomicBool::new(lends),
                full: AtomicBool::new(false),
                lends_with_room: AtomicBool::new(false),
                slot: Mutex::new(alloc::vec![0; width]),
                sent: Mutex::new(Vec::new()),
                asked: Mutex::new(Vec::new()),
                aborts: AtomicUsize::new(0),
            })
        }
    }

    impl BoxedLinkDriver for DryLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn wait_for_room_for(
            &self,
            _class: Reliability,
            _priority: Priority,
            _wait: RoomWait,
        ) -> RoomAnswer {
            RoomAnswer::at_once(if self.full.load(Ordering::SeqCst) {
                LinkRoom::Congested
            } else {
                LinkRoom::Free
            })
        }

        // The slot comes with every answer while `lends_with_room` says so, with one of no room
        // too, which the session must give back.
        fn wait_for_room_lent(
            &self,
            class: Reliability,
            priority: Priority,
            wait: RoomWait,
        ) -> (RoomAnswer, Option<crate::link::TxLent>) {
            let lent = self
                .lends_with_room
                .load(Ordering::SeqCst)
                .then_some(TxSlotGrant {
                    slot: TxSlot(0),
                    headroom: 0,
                })
                .and_then(|grant| crate::link::TxLent::of(self, grant));
            (self.wait_for_room_for(class, priority, wait), lent)
        }

        fn tx_slot_acquire(&self, want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            self.asked.lock().expect("the asks").push(want);
            self.lends.load(Ordering::SeqCst).then_some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.aborts.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// What a send on a session's actions answers: `None` when it sent nothing.
    type SendAnswer = Option<Result<(), SendWireError>>;

    /// A reliable plain put on `actions`.
    fn put(actions: &SessionLinkActions<PlainRuntime, StillClock>) -> SendAnswer {
        let key = crate::named_key::NamedKey::literal("home/gap").expect("a key");
        actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        )
    }

    /// A frame is written in the slot its link lent with the room, and asks for no slot apart:
    /// between a room that only looked and an acquire after it, another link of a pool takes the
    /// slot and the frame told it had room is refused. Turned red by a claim leasing through
    /// `lease_on` alone (the slot lent with the room let go), whose link here lends no slot
    /// apart and refuses the put for one.
    #[test]
    fn a_frame_is_written_in_the_slot_lent_with_its_room() {
        let link = DryLink::of_width(512, false);
        link.lends_with_room.store(true, Ordering::SeqCst);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(put(&actions), Some(Ok(())));
        assert_eq!(
            link.sent.lock().expect("the sends").len(),
            1,
            "the put left"
        );
        assert!(
            link.asked.lock().expect("the asks").is_empty(),
            "no slot was asked for apart from the room"
        );
        assert_eq!(link.aborts.load(Ordering::SeqCst), 0, "the slot was sent");
    }

    /// A slot that comes with an answer of no room is given back unsent, and the put is dropped
    /// as one with no room is. Turned red by a slot lent with an answer of no room kept
    /// (`room_lent` not giving it back).
    #[test]
    fn a_slot_lent_with_no_room_goes_back_unsent() {
        let link = DryLink::of_width(512, false);
        link.lends_with_room.store(true, Ordering::SeqCst);
        link.full.store(true, Ordering::SeqCst);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(put(&actions), Some(Ok(())), "a put with no room is dropped");
        assert_eq!(link.aborts.load(Ordering::SeqCst), 1, "the slot went back");
        assert!(link.sent.lock().expect("the sends").is_empty());
        assert!(link.asked.lock().expect("the asks").is_empty());
    }

    #[test]
    fn a_frame_refused_for_want_of_a_slot_gives_its_sequence_number_back() {
        let link = DryLink::of_width(512, false);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(
            put(&actions),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot)))
        );
        assert_eq!(actions.tx_refusals().no_slot, 1, "the refusal is counted");
        link.lends.store(true, Ordering::SeqCst);
        assert_eq!(put(&actions), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "only the second put reached the link");
        // A frame's second byte is its SN, one byte while it is below 128; `params` starts at 0.
        assert_eq!(
            sent[0][1], 0,
            "the second frame carries the SN the refused one gave back"
        );
    }

    /// A Final says what became of it to the caller that keeps the one it could not send: sent, with
    /// no room and noted for the owner that asked, or refused for want of a slot, which is no want of
    /// room. The CONTROL is the frames the link took. Turned red by a Final whose refusal is let go
    /// of in the send (`send_final` answering `Ok` whatever the dispatch did).
    #[cfg(feature = "codec-response-final")]
    #[test]
    fn a_final_its_link_did_not_take_says_why() {
        use crate::sample::QosLevel;
        use crate::session_actions::RoomAsk;
        let link = DryLink::of_width(512, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_final(1, QosLevel::DEFAULT), Ok(()));
        link.full.store(true, Ordering::SeqCst);
        assert_eq!(
            actions.send_final(2, QosLevel::DEFAULT),
            Err(SendWireError::NoRoom)
        );
        assert!(actions.take_room_refused(), "told to the owner that asked");
        link.full.store(false, Ordering::SeqCst);
        link.lends.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_final(3, QosLevel::DEFAULT),
            Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))
        );
        assert!(!actions.take_room_refused(), "no want of room");
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "CONTROL: the first alone left");
    }

    /// One send a test makes on a session's actions; `'a` lets it borrow the test's locals,
    /// which an alias's default `'static` bound would refuse.
    type SendOnActions<'a> =
        dyn Fn(&SessionLinkActions<PlainRuntime, StillClock>) -> SendAnswer + 'a;

    /// The one frame a fresh session sends for `put`.
    fn one_frame(put: &SendOnActions<'_>) -> Vec<u8> {
        let link = DryLink::of_width(512, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(put(&actions), Some(Ok(())));
        let mut sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "one frame");
        sent.remove(0)
    }

    /// A head is kept only where the one judgement of a Push's form writes the Push from it, for a
    /// key an id names whole, and it is that id's with the Push's own QoS: a Del's and a Put's with
    /// fields in its body among them where the build writes those from their parts. A key with a
    /// rest after its id, the literal, and a Push that starts a timestamp stack, which lies before
    /// the body, have none. Turned red by a kept head that skips any of the form's tests
    /// (`PushParts::form`), or by one of another id or QoS.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_head_is_kept_only_where_the_push_is_written_from_it() {
        use crate::lent_push::PutHead;
        use crate::sample::{QosLevel, SampleKind};
        let id = crate::wire_key::MappedId::new(7).expect("not zero");
        let key = crate::named_key::NamedKey::under(
            "home/head",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let plain = crate::metadata::PushMetadata::default();
        let attached = crate::metadata::PushMetadata {
            attachment: Some(b"a"),
            ..Default::default()
        };
        #[cfg(feature = "pubsub-ts-stack")]
        let stacked = crate::metadata::PushMetadata {
            ts_stack: Some(crate::ts_stack::TsStack::new(1)),
            ..Default::default()
        };
        let head = |id, qos| PutHead::new(id, qos).map(crate::lent_push::KeptHead);
        let parts = |kind, meta| super::super::PushParts {
            kind,
            value: crate::byte_run::RunRef::of(b"v"),
            meta,
        };
        assert_eq!(
            parts(SampleKind::Put, &plain).kept_head(key),
            head(7, QosLevel::DEFAULT),
            "a plain Put"
        );
        for (name, kind, meta) in [
            ("a Del", SampleKind::Del, &plain),
            ("an attachment", SampleKind::Put, &attached),
        ] {
            assert_eq!(
                parts(kind, meta).kept_head(key).is_some(),
                cfg!(feature = "transport-tx-lend"),
                "{name}"
            );
        }
        #[cfg(feature = "pubsub-ts-stack")]
        assert_eq!(
            parts(SampleKind::Put, &stacked).kept_head(key),
            None,
            "a timestamp stack"
        );
        let past = crate::named_key::NamedKey::under(
            "home/head/x",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let whole = crate::named_key::NamedKey::literal("home/head").expect("a key");
        for (name, key) in [("a rest after the id", past), ("the literal", whole)] {
            assert_eq!(
                parts(SampleKind::Put, &plain).kept_head(key),
                None,
                "{name}"
            );
        }
        // A build that carries no QoS writes every head at the default one.
        #[cfg(feature = "pubsub-qos")]
        {
            let riding = QosLevel::from_raw(0x1a);
            let meta = crate::metadata::PushMetadata {
                qos: Some(riding),
                ..Default::default()
            };
            let kept = parts(SampleKind::Put, &meta).kept_head(key);
            assert_eq!(kept, head(7, riding), "the Push's own QoS");
        }
    }

    /// A Put sent from the head its link kept leaves as the frame its parts make, for every QoS
    /// byte, for a key's id of each length it is written in and for a payload of none, of one byte
    /// and past what a length of one byte counts; its parts' writer runs only for a Put its head's
    /// word does not lay, and once for each where the link judges it by its parts (an egress gate).
    /// Turned red by a kept put whose message rides, sizes or writes otherwise than the one send of
    /// its parts (`KeptPut::of`), or one that writes the parts.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_kept_put_is_the_frame_its_parts_make() {
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, PushAsk};
        let runs = || crate::lent_push::WRITER_RUNS.with(core::cell::Cell::get);
        let long = [0x5a_u8; 200];
        let ids = [1, 0x7f, 0x80, crate::wire_id::ExprId::MAX];
        let values: [&[u8]; 3] = [b"", b"v", &long];
        // Every byte once, each beside another id, payload and way of riding than the one before.
        for raw in 0..=u8::MAX {
            let at = usize::from(raw);
            let qos = crate::sample::QosLevel::from_raw(raw);
            let (id, value) = (ids[at % ids.len()], values[at % values.len()]);
            let send = super::super::SendAs {
                reliable: raw & 1 == 0,
                express: raw & 2 != 0,
                priority: qos.priority(),
            };
            let mapped = crate::wire_key::MappedId::new(id).expect("not zero");
            let key = crate::named_key::NamedKey::under(
                "home/head",
                crate::named_key::Prefix::of(mapped, "home/head"),
            )
            .expect("a key under its declaration");
            let meta = crate::metadata::PushMetadata {
                qos: Some(qos),
                ..Default::default()
            };
            let parts = super::super::PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(value),
                meta: &meta,
            };
            let kept = parts.kept_head(key).expect("a key an id names whole");
            let plain =
                one_frame(&|actions| actions.send_plain_put_qos(key, value, Some(qos), send));
            let before = runs();
            let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
            let put = HeadPut::of(kept, parts.value);
            let put = KeptPut::of(kept_key, &put, &None, send, ());
            assert_eq!(
                one_frame(&|actions| {
                    actions
                        .send_kept(&put, PushAsk::Send(EgressAsk::Admission))
                        .map(|sent| sent.map(|_| ()))
                }),
                plain,
                "qos {raw:#04x}, id {id}, {} bytes",
                value.len()
            );
            // A head and a payload's length past a word, or a Put short of one, are the parts' to
            // write (`PutHead::write`), and so is every Put of a link that may judge it: its gate
            // reads the parts and may set another QoS than the head's (`send_kept`).
            let laid = kept.0.len_with(&parts.value);
            let word = core::mem::size_of::<u64>();
            assert_eq!(
                runs() - before,
                usize::from(cfg!(wz_egress_gate) || laid < word || laid - value.len() > word),
                "the parts' writer, qos {raw:#04x}, id {id}, {} bytes",
                value.len()
            );
        }
    }

    /// A put written ahead and sent later, by its parts and by the head a take kept, leaves as the
    /// frame a put of the key's whole text makes, with every field a body carries and with none, and
    /// is not written into less room than it is told it needs. Turned red by a key left named by its
    /// id, or by a field of the header or of how it rides dropped on the way
    /// (`SessionLinkActions::write_kept_put`, `crate::lent_push::name_whole`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_put_written_ahead_leaves_as_the_literal_put() {
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, PushAsk};
        let long = [0x5a_u8; 200];
        let text = "home/head/of/a/key";
        for (raw, id) in [
            (crate::sample::QosLevel::DEFAULT.raw, 1),
            (0x1a, 0x80),
            (0x05, crate::wire_id::ExprId::MAX),
        ] {
            let qos = crate::sample::QosLevel::from_raw(raw);
            let send = super::super::SendAs {
                reliable: raw & 1 == 0,
                express: raw & 2 != 0,
                priority: qos.priority(),
            };
            let mapped = crate::wire_key::MappedId::new(id).expect("not zero");
            let key =
                crate::named_key::NamedKey::under(text, crate::named_key::Prefix::of(mapped, text))
                    .expect("a key under its declaration");
            let meta = crate::metadata::PushMetadata {
                qos: Some(qos),
                ..Default::default()
            };
            for value in [&b""[..], &long[..]] {
                let parts = || super::super::PushParts {
                    kind: crate::sample::SampleKind::Put,
                    value: crate::byte_run::RunRef::of(value),
                    meta: &meta,
                };
                let literal = crate::named_key::NamedKey::literal(text).expect("a key");
                let want = one_frame(&|actions| {
                    actions
                        .send_put(literal, parts(), send, PushAsk::Send(EgressAsk::Admission))
                        .map(|sent| sent.map(|_| ()))
                });
                let by_parts = one_frame(&|actions| {
                    let mut room = [0u8; 300];
                    let written =
                        actions.write_put(key, parts(), send, |len| room.get_mut(..len))?;
                    Some(actions.send_written_put(&written, room.get(..written.len)?))
                });
                assert_eq!(
                    by_parts,
                    want,
                    "parts, qos {raw:#04x}, {} bytes",
                    value.len()
                );
                let kept = parts().kept_head(key).expect("a key an id names whole");
                let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
                let put = HeadPut::of(kept, parts().value);
                let put = KeptPut::of(kept_key, &put, &None, send, ());
                let by_head = one_frame(&|actions| {
                    let mut room = [0u8; 300];
                    let written = actions.write_kept_put(text, &put, |len| room.get_mut(..len))?;
                    assert_eq!(
                        actions.write_kept_put(text, &put, |_| None),
                        None,
                        "no room for it"
                    );
                    Some(actions.send_written_put(&written, room.get(..written.len)?))
                });
                assert_eq!(by_head, want, "head, qos {raw:#04x}, {} bytes", value.len());
            }
        }
    }

    /// A write that brings a body, sent from the head its link kept, leaves as the frame its parts
    /// make with no head: a stamp, an encoding, an attachment, a payload in two pieces, a Del, and
    /// all of them at once, with a QoS byte that rides and the one that does not. The CONTROL is
    /// that each frame differs from the bare Put's. Turned red by a kept write that leaves a field
    /// out, sizes the message without its body, or sends the bare Put (`KeptPut::of`).
    #[cfg(all(feature = "storage-profile", feature = "transport-tx-lend"))]
    #[test]
    fn a_kept_write_with_a_body_is_the_frame_its_parts_make() {
        use crate::byte_run::{Pieces, Rest, RunRef};
        use crate::publish_options::WriteBody;
        use crate::sample::{EncodingRef, SampleKind, TimestampHint};
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, PushAsk};
        let send = super::super::SendAs {
            reliable: true,
            express: false,
            priority: Priority::DEFAULT,
        };
        let id = crate::wire_key::MappedId::new(7).expect("not zero");
        let key = crate::named_key::NamedKey::under(
            "home/head",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let none = WriteBody {
            kind: SampleKind::Put,
            timestamp: None,
            encoding: None,
            source_info: None,
            attachment: None,
        };
        let stamped = WriteBody {
            timestamp: TimestampHint::new(42, &[7; 16]),
            ..none.clone()
        };
        let encoded = WriteBody {
            encoding: Some(EncodingRef {
                packed_id: 6,
                schema: Some(b"x"),
            }),
            ..none.clone()
        };
        let attached = WriteBody {
            attachment: Some(b"attached"),
            ..none.clone()
        };
        let all = WriteBody {
            timestamp: stamped.timestamp.clone(),
            encoding: encoded.encoding,
            ..attached.clone()
        };
        let del = WriteBody {
            kind: SampleKind::Del,
            timestamp: stamped.timestamp.clone(),
            ..none.clone()
        };
        let pieces = Pieces(&[b"cd", b"ef"]);
        let rest = Rest::walked(&pieces);
        let (one, two) = (
            RunRef::of(b"v"),
            RunRef::along(b"ab", &rest).expect("a put's run lends its rest"),
        );
        for qos in [
            crate::sample::QosLevel::DEFAULT,
            crate::sample::QosLevel::from_raw(0x1a),
        ] {
            let bare = one_frame(&|actions| actions.send_plain_put_qos(key, b"v", Some(qos), send));
            for (name, body, value, rides) in [
                (
                    "a stamp",
                    Some(&stamped),
                    one,
                    cfg!(feature = "pubsub-timestamp"),
                ),
                (
                    "an encoding",
                    Some(&encoded),
                    one,
                    cfg!(feature = "pubsub-encoding"),
                ),
                (
                    "an attachment",
                    Some(&attached),
                    one,
                    cfg!(feature = "pubsub-attachment"),
                ),
                ("two pieces", None, two, true),
                ("a Del", Some(&del), one, true),
                ("all of them", Some(&all), two, true),
            ] {
                let meta = body.unwrap_or(&none).metadata(Some(qos));
                let parts = super::super::PushParts {
                    kind: body.map_or(SampleKind::Put, |body| body.kind),
                    value,
                    meta: &meta,
                };
                let kept = parts.kept_head(key).expect(name);
                let want = one_frame(&|actions| {
                    actions.send_push_qos(key, parts, send, EgressAsk::Admission)
                });
                let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
                let put = HeadPut::of(kept, value);
                let whole = put.saying(body.map(crate::publish_options::KeptBody::Said));
                let put = KeptPut::of(kept_key, &put, &whole, send, ());
                let got = one_frame(&|actions| {
                    actions
                        .send_kept(&put, PushAsk::Send(EgressAsk::Admission))
                        .map(|sent| sent.map(|_| ()))
                });
                assert_eq!(got, want, "{name}, qos {:#04x}", qos.raw);
                assert_eq!(got != bare, rides, "CONTROL: {name}");
            }
        }
    }

    /// A kept Put's key is asked for where a link judges the Put or counts it, and there a put with
    /// none is a take's to send; elsewhere nothing asks. Turned red by a build whose links read no
    /// key naming one, or by one whose links do sending a put that has none.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_kept_puts_key_is_asked_only_where_a_link_reads_it() {
        let asked = core::cell::Cell::new(false);
        let key = crate::session_actions::KeptKey::of(|| {
            asked.set(true);
            None
        });
        let reads = cfg!(any(wz_egress_gate, feature = "transport-stats"));
        assert_eq!((asked.get(), key.is_none()), (reads, reads));
    }

    /// One kept Put sent on two links leaves on each as the frame its parts make: the message lent
    /// is every link's, and a send of it changes nothing of it. Turned red by a send that takes a
    /// fact of the message for its own link alone (`SessionLinkActions::send_kept`).
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_kept_put_is_sent_on_every_link_as_it_was_made() {
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, PushAsk};
        let send = super::super::SendAs {
            reliable: true,
            express: false,
            priority: Priority::DEFAULT,
        };
        let id = crate::wire_key::MappedId::new(7).expect("not zero");
        let key = crate::named_key::NamedKey::under(
            "home/head",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let qos = crate::sample::QosLevel::DEFAULT;
        let meta = crate::metadata::PushMetadata::default();
        let parts = super::super::PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(b"v"),
            meta: &meta,
        };
        let kept = parts.kept_head(key).expect("the key's head");
        let plain = one_frame(&|actions| actions.send_plain_put_qos(key, b"v", Some(qos), send));
        let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
        let put = HeadPut::of(kept, parts.value);
        let put = KeptPut::of(kept_key, &put, &None, send, ());
        for link in ["the first link", "the second link"] {
            assert_eq!(
                one_frame(&|actions| actions
                    .send_kept(&put, PushAsk::Send(EgressAsk::Admission))
                    .map(|sent| sent.map(|_| ()))),
                plain,
                "{link}"
            );
        }
    }

    /// Puts written from their publisher's head, into the frame they open and into the frame a
    /// window holds open, make the frames the same puts written from their parts make, byte for
    /// byte, on each channel, a put past what the open frame has left among them. Turned red by a
    /// head that writes another byte than the parts, or a put that leaves another frame.
    #[cfg(all(
        feature = "storage-profile",
        feature = "transport-batching",
        not(feature = "transport-stats")
    ))]
    #[test]
    fn a_put_written_from_its_head_makes_the_frames_its_parts_make() {
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, Probed, PushAsk};
        let id = crate::wire_key::MappedId::new(7).expect("not zero");
        let key = crate::named_key::NamedKey::under(
            "home/head",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let head = crate::lent_push::PutHead::new(7, crate::sample::QosLevel::DEFAULT);
        let head = crate::lent_push::KeptHead(head.expect("a declared id"));
        type Actions = SessionLinkActions<PlainRuntime, StillClock>;
        // Within a batch alone, and past what a frame holding another of it has left.
        const LONG: &[u8] = &[0x5a; 900];
        let puts: [(bool, &[u8]); 6] = [
            (true, b"a"),
            (true, b"b"),
            (false, b"c"),
            (true, LONG),
            (true, LONG),
            (true, b""),
        ];
        let send = |reliable| super::super::SendAs {
            reliable,
            express: false,
            priority: Priority::DEFAULT,
        };
        // The frames the puts leave, each sent as `put` sends it, in a window where `windowed`.
        let frames = |windowed: bool, put: &dyn Fn(&Actions, bool, &'static [u8])| {
            let link = DryLink::of_width(4096, true);
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions =
                Actions::new_generic(sink, params(), StillClock).expect("the heap has room");
            actions.enter_established();
            if windowed {
                actions.batch_start().expect("a window");
            }
            for (reliable, value) in puts {
                put(&actions, reliable, value);
            }
            if windowed {
                actions.batch_stop().expect("the window's end");
            }
            let sent = link.sent.lock().expect("the sends");
            sent.clone()
        };
        let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
        let headed = |actions: &Actions, reliable: bool, value: &'static [u8]| {
            let put = HeadPut::of(head, crate::byte_run::RunRef::of(value));
            let put = KeptPut::of(kept_key, &put, &None, send(reliable), ());
            assert_eq!(
                actions.send_kept(&put, PushAsk::Send(EgressAsk::Admission)),
                Some(Ok(Probed::Sent))
            );
        };
        let written = |actions: &Actions, reliable: bool, value: &'static [u8]| {
            assert_eq!(
                actions.send_plain_put_qos(key, value, None, send(reliable)),
                Some(Ok(()))
            );
        };
        for windowed in [false, true] {
            let parts = frames(windowed, &written);
            assert!(!parts.is_empty(), "CONTROL: the puts leave");
            if windowed {
                assert!(
                    parts.len() < puts.len(),
                    "CONTROL: the window's puts share frames"
                );
            }
            assert_eq!(frames(windowed, &headed), parts, "in a window {windowed}");
        }
    }

    /// Puts too long to share a batch are each laid once in a stream of them: the batch a put does
    /// not fit is told so by the put's length, and the put is laid in the next one. Turned red by a
    /// full batch that lays the put out to find it does not fit, which leaves the same frames. A
    /// link that judges the put (an egress gate) sends its parts, whose writer counts them past
    /// the batch's end.
    #[cfg(all(
        feature = "storage-profile",
        feature = "transport-batching",
        not(any(wz_egress_gate, feature = "transport-stats"))
    ))]
    #[test]
    fn a_stream_of_long_puts_lays_each_of_them_once() {
        use crate::session_actions::{EgressAsk, HeadPut, KeptKey, KeptPut, Probed, PushAsk};
        let id = crate::wire_key::MappedId::new(7).expect("not zero");
        let key = crate::named_key::NamedKey::under(
            "home/head",
            crate::named_key::Prefix::of(id, "home/head"),
        )
        .expect("a key under its declaration");
        let head = crate::lent_push::PutHead::new(7, crate::sample::QosLevel::DEFAULT);
        let head = crate::lent_push::KeptHead(head.expect("a declared id"));
        let send = super::super::SendAs {
            reliable: true,
            express: false,
            priority: Priority::DEFAULT,
        };
        let link = DryLink::of_width(4096, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        let laid = || {
            (
                crate::lent_push::HEAD_RUNS.with(core::cell::Cell::get),
                crate::lent_push::WRITER_RUNS.with(core::cell::Cell::get),
            )
        };
        const PUTS: usize = 8;
        // Within the batch `params` negotiates, which would leave a longer put in fragments, and
        // past what a batch holding another of it has left.
        const LONG: &[u8] = &[0x5a; 900];
        let kept_key = KeptKey::of(|| Some(key)).expect("the key it is on");
        let before = laid();
        actions.batch_start().expect("a window");
        for _ in 0..PUTS {
            let put = HeadPut::of(head, crate::byte_run::RunRef::of(LONG));
            let put = KeptPut::of(kept_key, &put, &None, send, ());
            assert_eq!(
                actions.send_kept(&put, PushAsk::Send(EgressAsk::Admission)),
                Some(Ok(Probed::Sent))
            );
        }
        actions.batch_stop().expect("the window's end");
        let frames = link.sent.lock().expect("the sends").len();
        assert_eq!(frames, PUTS, "CONTROL: no two puts share a batch");
        assert_eq!(laid(), (before.0 + PUTS, before.1), "{frames} frames");
    }

    /// A frame sent whole asks its link for the whole batch budget, as a window does: nothing
    /// measures the message before it is written into the slot. Turned red by a send that asks
    /// for a size it counted first (a frame's claim asking for anything but `emit.mtu`).
    #[test]
    fn a_frame_sent_whole_asks_for_the_batch_budget() {
        let link = DryLink::of_width(512, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(put(&actions), Some(Ok(())));
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        assert_eq!(
            *link.asked.lock().expect("the asks"),
            [budget],
            "one ask, for the budget"
        );
    }

    /// A put its link has no room for is dropped before its frame asks for a slot or takes an SN:
    /// nothing reaches the link, and the next frame carries the SN the dropped one left untaken.
    /// Turned red by a send place claiming its frame's slot before it asks for room, whose
    /// dropped put asks for a slot, or by the room not asked at all, whose put is sent while the
    /// link is full.
    #[test]
    fn a_put_its_link_has_no_room_for_asks_no_slot_and_takes_no_sequence_number() {
        let link = DryLink::of_width(512, true);
        link.full.store(true, Ordering::SeqCst);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(
            put(&actions),
            Some(Ok(())),
            "a droppable put the link has no room for is dropped, not refused"
        );
        assert!(
            link.asked.lock().expect("the asks").is_empty(),
            "no slot was asked for"
        );
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "nothing reached the link"
        );
        link.full.store(false, Ordering::SeqCst);
        assert_eq!(put(&actions), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "only the second put reached the link");
        assert_eq!(
            sent[0][1], 0,
            "the second frame carries the SN the dropped one left untaken"
        );
    }

    /// Without fragmentation a put past the batch budget is refused as oversize, and the SN its
    /// frame was written with is not taken: the next frame of the conduit carries it. Turned red
    /// by a send place minting a frame's SN before the frame is written whole, whose next frame
    /// carries SN 1.
    #[cfg(not(feature = "transport-fragmentation"))]
    #[test]
    fn a_put_past_the_budget_without_fragmentation_gives_its_sequence_number_back() {
        let link = DryLink::of_width(4096, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let key = crate::named_key::NamedKey::literal("home/gap").expect("a key");
        let past = alloc::vec![0x5a; budget + 1];
        assert_eq!(
            actions.send_plain_put_qos(
                key,
                &past,
                None,
                super::super::SendAs {
                    reliable: true,
                    express: false,
                    priority: Priority::DEFAULT,
                },
            ),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::Oversize)))
        );
        assert_eq!(put(&actions), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "only the second put reached the link");
        assert_eq!(
            sent[0][1], 0,
            "the second frame carries the SN the refused one gave back"
        );
    }

    /// A frame that does not fit the slot lent short of the batch is refused for want of a slot,
    /// counted, and takes no SN: the next frame of the conduit carries it. Turned red by a
    /// lend-only claim that refuses a frame's slot shorter than the budget (the second put
    /// refused too), by a frame past a short slot cut into a chain, or by an SN taken for it.
    #[test]
    fn a_frame_refused_in_a_short_slot_gives_its_sequence_number_back() {
        let link = DryLink::of_width(4, true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(
            put(&actions),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot)))
        );
        assert_eq!(actions.tx_refusals().no_slot, 1, "the refusal is counted");
        *link.slot.lock().expect("the slot") = alloc::vec![0; 512];
        assert_eq!(put(&actions), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "only the second put reached the link");
        assert_eq!(
            sent[0][1], 0,
            "the second frame carries the SN the refused one gave back"
        );
    }
}

/// Without fragmentation a put past the batch budget is refused as a message its batch cannot
/// hold: nothing reaches the link, no frame larger than the batch is sent, and the next frame of
/// the conduit carries the SN the refused one left untaken. Turned red by a build without a chain
/// sending such a frame whole, or numbering it before it is refused.
#[cfg(all(
    not(feature = "transport-fragmentation"),
    not(feature = "tx-lend-only"),
    feature = "codec-push",
    feature = "alloc"
))]
mod heap_past_the_budget {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use sce_forge_runtime::codec::CodecError;

    use crate::link::{BoxedLinkDriver, LinkSendOutcome};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::SessionLinkActions;

    /// A link that lends nothing and keeps each frame it is handed.
    #[derive(Default)]
    struct Plain {
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl BoxedLinkDriver for Plain {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    #[test]
    fn a_put_past_the_budget_is_refused_and_takes_no_sequence_number() {
        let link = Arc::new(Plain::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let key = crate::named_key::NamedKey::literal("home/past").expect("a key");
        let send = super::super::SendAs {
            reliable: true,
            express: false,
            priority: Priority::DEFAULT,
        };
        let past = alloc::vec![0x5a; budget + 1];
        assert_eq!(
            actions.send_plain_put_qos(key, &past, None, send),
            Some(Err(SendWireError::Codec(CodecError::BufferOverflow)))
        );
        assert!(link.sent.lock().expect("the sends").is_empty());
        assert_eq!(
            actions.send_plain_put_qos(key, b"v", None, send),
            Some(Ok(())),
            "CONTROL: a put within the budget leaves"
        );
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "only the second put reached the link");
        // A frame's second byte is its SN, one byte while it is below 128; `params` starts at 0.
        assert_eq!(sent[0][1], 0, "the refused put took no SN");
    }
}

/// A chain of fragments its link cuts once its first fragment left: where the build carries the
/// stop fragment (`tx-fragment-credit`) the chain ends with it, whatever the queue's policy, as
/// zenoh's queue ends every chain it cuts, with one number left out before it; a build without it
/// ends the chain at the fragment that did not leave, as zenoh-pico's does. A fragment no slot is
/// lent for is not sent, nor is a stop in its place, and a frame that follows carries its sequence
/// number, so the reliable ring has no gap; a chain that follows leaves one number out, and begins
/// with a fragment that carries nothing.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "codec-push",
    feature = "alloc",
    feature = "transport-fragmentation"
))]
mod chain_cut_without_a_stop_fragment {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{
        BoxedLinkDriver, LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot,
        TxSlotGrant,
    };
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::SessionLinkActions;

    /// A link that has room while it holds fewer than `room_until` frames, lends its one slot
    /// while it holds fewer than `lend_until` and has granted fewer than `grant_until` asks
    /// (`grants` counts them), and keeps each frame sent.
    struct CuttingLink {
        room_until: AtomicUsize,
        lend_until: AtomicUsize,
        grants: AtomicUsize,
        grant_until: AtomicUsize,
        slot: Mutex<Vec<u8>>,
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl CuttingLink {
        fn new(room_until: usize, lend_until: usize) -> Arc<Self> {
            Arc::new(Self {
                room_until: AtomicUsize::new(room_until),
                lend_until: AtomicUsize::new(lend_until),
                grants: AtomicUsize::new(0),
                grant_until: AtomicUsize::new(usize::MAX),
                slot: Mutex::new(alloc::vec![0; 8192]),
                sent: Mutex::new(Vec::new()),
            })
        }

        /// Grant the next `asks` asks for a slot and refuse every one after them.
        fn grant_only(&self, asks: usize) {
            let granted = self.grants.load(Ordering::SeqCst);
            self.grant_until.store(granted + asks, Ordering::SeqCst);
        }

        /// How many frames the link holds.
        fn held(&self) -> usize {
            self.sent.lock().expect("the sends").len()
        }

        /// Room and a slot for every frame from now on.
        fn free(&self) {
            self.room_until.store(usize::MAX, Ordering::SeqCst);
            self.lend_until.store(usize::MAX, Ordering::SeqCst);
            self.grant_until.store(usize::MAX, Ordering::SeqCst);
        }
    }

    impl BoxedLinkDriver for CuttingLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn wait_for_room_for(
            &self,
            _class: Reliability,
            _priority: Priority,
            _wait: RoomWait,
        ) -> RoomAnswer {
            RoomAnswer::at_once(if self.held() < self.room_until.load(Ordering::SeqCst) {
                LinkRoom::Free
            } else {
                LinkRoom::Congested
            })
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            let grant = self.grants.fetch_add(1, Ordering::SeqCst);
            (self.held() < self.lend_until.load(Ordering::SeqCst)
                && grant < self.grant_until.load(Ordering::SeqCst))
            .then_some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    /// An established session over `link`, whose queue does not credit its fragments.
    fn session(link: &Arc<CuttingLink>) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        session_crediting(link, false)
    }

    /// An established session over `link`, whose queue credits its fragments as `credits` says and
    /// whose peer said it reads the start and stop markers of a chain.
    fn session_crediting(
        link: &Arc<CuttingLink>,
        credits: bool,
    ) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        established(link, credits, crate::extpatch::CURRENT_PATCH)
    }

    /// An established session over `link` with a peer of the patch level `patch`, whose queue does
    /// not credit its fragments.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    fn session_at(
        link: &Arc<CuttingLink>,
        patch: u8,
    ) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        established(link, false, patch)
    }

    /// An established session over `link` with a peer of the patch level `patch`, whose queue
    /// credits its fragments as `credits` says.
    fn established(
        link: &Arc<CuttingLink>,
        credits: bool,
        patch: u8,
    ) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let mut params = params();
        params.tx_queue.fragment_credit = credits;
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.fact_negotiated_patch(|level| *level = Some(patch));
        actions.enter_established();
        actions
    }

    /// A reliable plain put of `len` bytes on `actions`.
    fn put(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        len: usize,
    ) -> Option<Result<(), SendWireError>> {
        let key = crate::named_key::NamedKey::literal("home/chain").expect("a key");
        actions.send_plain_put_qos(
            key,
            &alloc::vec![0x5a; len],
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        )
    }

    /// A payload two batches long, which leaves as a chain of fragments.
    fn chain_len(actions: &SessionLinkActions<PlainRuntime, StillClock>) -> usize {
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        budget.saturating_mul(2)
    }

    /// In a build without the stop fragment, a chain whose link has no room after its first
    /// fragment ends there: the put is the congestion drop a droppable message is, nothing follows
    /// the first fragment, and the next frame carries the sequence number the second fragment
    /// would have had. Turned red by a frame between the two, or by the cut fragment's number
    /// spent (the next frame on SN 2).
    #[cfg(not(feature = "tx-fragment-credit"))]
    #[test]
    fn a_chain_cut_for_room_ends_where_it_was_cut() {
        let link = CuttingLink::new(1, usize::MAX);
        let actions = session(&link);
        let long = chain_len(&actions);
        assert_eq!(
            put(&actions, long),
            Some(Ok(())),
            "a droppable chain cut for room is dropped, not refused"
        );
        assert_eq!(link.held(), 1, "only the first fragment left");
        link.free();
        assert_eq!(put(&actions, 1), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(
            sent.len(),
            2,
            "the next put follows the first fragment with nothing between"
        );
        // The second byte of a frame or a fragment is its SN while it is below 128.
        assert_eq!(sent[0][1], 0, "the first fragment carries SN 0");
        assert_eq!(
            sent[1][1], 1,
            "the next frame carries the cut fragment's SN"
        );
    }

    /// The same cut ends the chain with its stop fragment on a queue that credits its fragments
    /// and on one that does not, one number past the one the cut fragment would have had, and the
    /// next frame takes the number after it. Turned red by a stop fragment owed only under the credit
    /// policy (one frame held after the cut, on the queue that does not credit).
    #[cfg(feature = "tx-fragment-credit")]
    #[test]
    fn a_chain_cut_for_room_ends_with_its_stop_fragment_whatever_the_credit() {
        for credits in [false, true] {
            let link = CuttingLink::new(1, usize::MAX);
            let actions = session_crediting(&link, credits);
            let long = chain_len(&actions);
            assert_eq!(
                put(&actions, long),
                Some(Ok(())),
                "a droppable chain cut for room is dropped, not refused"
            );
            assert_eq!(
                link.held(),
                2,
                "the first fragment and the stop fragment left (credits {credits})"
            );
            link.free();
            assert_eq!(put(&actions, 1), Some(Ok(())));
            let sent = link.sent.lock().expect("the sends");
            assert_eq!(sent.len(), 3);
            // The second byte of a frame or a fragment is its SN while it is below 128.
            assert_eq!(sent[0][1], 0, "the first fragment carries SN 0");
            assert_eq!(
                sent[1][1], 2,
                "the stop fragment leaves the cut fragment's SN out"
            );
            assert_eq!(sent[2][1], 3, "the next frame carries the SN after it");
        }
    }

    /// A spent fragment budget refuses a chain on a queue that credits its fragments, before any
    /// of it leaves and with no sequence number taken, which its peer would read as a hole, and
    /// binds nothing on one that does not, whose chain leaves whole. Turned red by `admit_chain` or
    /// the walk drawing a credit whatever the queue says (the second chain refused), by neither
    /// drawing one (the first chain leaves), or by a refused chain that keeps the number it drew.
    #[cfg(feature = "tx-fragment-credit")]
    #[test]
    fn a_spent_budget_binds_only_a_queue_that_credits_its_fragments() {
        let crediting = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session_crediting(&crediting, true);
        let long = chain_len(&actions);
        actions.set_fragment_tx_budget(0);
        assert_eq!(
            put(&actions, long),
            Some(Err(SendWireError::FragmentTxBudgetExhausted))
        );
        assert_eq!(crediting.held(), 0, "nothing of the chain left");
        actions.set_fragment_tx_budget(usize::MAX);
        assert_eq!(put(&actions, 1), Some(Ok(())));
        // The second byte of a frame is its SN while it is below 128.
        assert_eq!(
            crediting.sent.lock().expect("the sends")[0][1],
            0,
            "the refused chain took no sequence number"
        );

        let plain = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session_crediting(&plain, false);
        actions.set_fragment_tx_budget(0);
        assert_eq!(put(&actions, long), Some(Ok(())));
        assert!(plain.held() >= 2, "the whole chain left");
        assert_eq!(
            actions.fragment_tx_budget(),
            0,
            "the budget was not drawn on"
        );
    }

    /// A budget that pays for a chain's first fragment alone ends the chain at its second, with
    /// its stop fragment one past the number that one would have had, written in the slot the second
    /// was lent and in no other, and the next frame takes the number after it. Turned red by a
    /// second fragment that leaves unpaid, a cut that owes no stop (one frame held after it), or a
    /// stop that asks the link for a slot past the one its fragment was lent (a third grant).
    #[cfg(feature = "tx-fragment-credit")]
    #[test]
    fn a_budget_spent_within_a_chain_ends_it_with_its_stop_fragment() {
        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session_crediting(&link, true);
        let long = chain_len(&actions);
        actions.set_fragment_tx_budget(1);
        assert_eq!(
            put(&actions, long),
            Some(Err(SendWireError::FragmentTxBudgetExhausted))
        );
        assert_eq!(link.held(), 2, "the first fragment and the stop left");
        assert_eq!(
            link.grants.load(Ordering::SeqCst),
            2,
            "the first fragment's slot, and the second's, which the stop left in"
        );
        assert_eq!(put(&actions, 1), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 3);
        // The second byte of a frame or a fragment is its SN while it is below 128.
        assert_eq!((sent[0][1], sent[1][1], sent[2][1]), (0, 2, 3));
    }

    /// A chain whose link lends no slot for its second fragment ends there: the put is refused
    /// for want of a slot, nothing follows the first fragment, and the number the second fragment
    /// took is not taken, so the next frame carries it. One refusal is counted, the fragment's. Turned red by a chain that mints a
    /// fragment's number before its slot is lent, or a stop no slot was lent for that takes one
    /// (the next frame on SN 2), or by a stop fragment written with no slot.
    #[test]
    fn a_chain_cut_for_want_of_a_slot_gives_the_cut_fragments_number_back() {
        let link = CuttingLink::new(usize::MAX, 1);
        let actions = session(&link);
        let long = chain_len(&actions);
        assert_eq!(
            put(&actions, long),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot)))
        );
        assert_eq!(link.held(), 1, "only the first fragment left");
        assert_eq!(
            actions.tx_refusals().no_slot,
            1,
            "the fragment's refusal, and none of the stop"
        );
        link.free();
        assert_eq!(put(&actions, 1), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(
            sent.len(),
            2,
            "the next put follows the first fragment with nothing between"
        );
        assert_eq!(sent[0][1], 0, "the first fragment carries SN 0");
        assert_eq!(
            sent[1][1], 1,
            "the next frame carries the cut fragment's SN"
        );
    }

    /// A chain whose link has room for its first fragment alone, and lends no slot for the stop
    /// behind it, is one drop, its message's: the stop is no message, and none is refused for want
    /// of a slot. Turned red by a stop whose refused claim is counted (`PlaceState::send_empty`).
    #[test]
    fn a_stop_its_link_lends_no_slot_for_is_no_drop_of_its_own() {
        let link = CuttingLink::new(1, 1);
        let actions = session(&link);
        let long = chain_len(&actions);
        assert_eq!(put(&actions, long), Some(Ok(())), "dropped, not refused");
        assert_eq!(link.held(), 1, "only the first fragment left");
        assert_eq!(actions.tx_refusals().no_slot, 0, "no message lacked a slot");
        #[cfg(feature = "transport-stats")]
        assert_eq!(actions.stats_report().tx.n_dropped, 1, "the message alone");
    }

    /// The first fragment of a message its frame's slot is found too small for is written in that
    /// slot again, and asks the link for no other: a link that grants one ask lets the first
    /// fragment leave, and the chain is cut at the second fragment's ask, whose number the next
    /// frame carries. Turned red by a first fragment that asks for bytes of its own where the
    /// frame's are still claimed (`PlaceState::chain`'s `reopened`; the first fragment's own
    /// ask refused, nothing of the chain left).
    #[test]
    fn a_first_fragment_is_written_in_the_slot_its_frame_was_lent() {
        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session(&link);
        let long = chain_len(&actions);
        // The frame's ask is granted and every ask after it refused.
        link.grant_only(1);
        assert_eq!(
            put(&actions, long),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot)))
        );
        assert_eq!(
            link.held(),
            1,
            "the first fragment left in the frame's slot"
        );
        link.free();
        assert_eq!(put(&actions, 1), Some(Ok(())));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(
            sent.len(),
            2,
            "the next put follows the first fragment with nothing between"
        );
        // The second byte of a frame is its SN while it is below 128.
        assert_eq!(sent[0][1], 0, "the first fragment carries SN 0");
        assert_eq!(
            sent[1][1], 1,
            "the next frame carries the cut fragment's SN"
        );
    }

    /// A peer that reads what `sender` sends, standing where an admitted Open leaves it: its
    /// machine open, its gates seeded at `sender`'s first number and its chains read under the
    /// start and drop markers. A link's receive reads a unit by the step its machine stands in
    /// (`crate::link_step`), and gates no Open seeded take no frame.
    #[cfg(feature = "session-unicast")]
    fn open_peer(
        sender: &SessionLinkActions<PlainRuntime, StillClock>,
    ) -> (
        Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        crate::drive::SessionEngine<PlainRuntime, StillClock>,
    ) {
        opened(session(&CuttingLink::new(usize::MAX, usize::MAX)), sender)
    }

    /// `peer` as [`open_peer`] stands one.
    #[cfg(feature = "session-unicast")]
    fn opened(
        peer: Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        sender: &SessionLinkActions<PlainRuntime, StillClock>,
    ) -> (
        Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        crate::drive::SessionEngine<PlainRuntime, StillClock>,
    ) {
        use crate::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };
        let mut engine =
            crate::drive::new_session_engine::<PlainRuntime, StillClock>(&peer, super::NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            crate::drive::step_session(&mut engine, event, &mut crate::driver_loop::Unread);
        }
        assert_eq!(engine.get_current_state(), S::Established, "CONTROL: open");
        let kernel = peer.kernel_peer();
        kernel
            .gates()
            .seed(crate::sn::from_wire(sender.params.initial_sn));
        kernel.read_chains_at(crate::extpatch::CURRENT_PATCH);
        (peer, engine)
    }

    /// A droppable chain its link cuts once its first fragment left does not cost the peer the
    /// next chain, with a frame between the two: the frame ends the partial message the peer holds,
    /// so the next chain's first fragment starts its message in an empty buffer. Turned red by a
    /// receive that drops the fragment it finds the partial message ended at, which drops the next
    /// chain with the partial one.
    #[cfg(feature = "session-unicast")]
    #[test]
    fn a_cut_chain_leaves_its_peer_the_next_chain_whole() {
        use crate::driver_loop::IterationEvent;
        use crate::face_rejoin::FaceRejoin;

        /// The longest message the peer's buffers take, past the two batches of a chain.
        const CAP: usize = 1 << 13;

        let link = CuttingLink::new(usize::MAX, 1);
        let actions = session(&link);
        let long = chain_len(&actions);
        assert_eq!(
            put(&actions, long),
            Some(Err(SendWireError::LinkRefused(LinkDropCause::NoTxSlot))),
            "CONTROL: the chain is cut after its first fragment"
        );
        link.free();
        assert_eq!(put(&actions, 1), Some(Ok(())), "a frame between the chains");
        assert_eq!(
            put(&actions, long),
            Some(Ok(())),
            "the next chain leaves whole"
        );

        // The peer rejoins its fragments in its face's own buffers.
        let (peer, mut engine) = open_peer(&actions);
        assert!(
            long < CAP && long <= peer.params.link_rx.max_message_size,
            "CONTROL: a chain fits the peer's buffers and its bound"
        );
        let cells = crate::byte_cells::HeapByteCells::try_new(CAP, 2).expect("the peer's buffers");
        let mut face = FaceRejoin::<2, CAP, crate::chain_staging::OwnStaging<2, CAP>>::new(
            crate::chain_staging::OwnStaging::over(&cells, 2),
        );
        let mut reader = crate::drive::DatagramReader::new();
        let mut records = 0usize;
        let mut closed = false;
        for unit in link.sent.lock().expect("the sends").iter() {
            let path = crate::drive::dispatch_datagram_in(
                crate::drive::LentDatagram::bytes(unit),
                crate::drive::ReadFor::new(&*peer, peer.kernel_peer()),
                &mut engine,
                &mut reader,
                &mut face,
                0,
                &mut |event: IterationEvent<'_, '_>| {
                    if matches!(event, IterationEvent::InPlace(_)) {
                        records += 1;
                    }
                },
            );
            closed |= path == crate::drive::DatagramPath::FragmentClosed;
        }
        assert!(!closed, "CONTROL: the peer has a buffer for each chain");
        assert_eq!(
            records, 2,
            "the peer reads the frame's put and the second chain's, rejoined whole"
        );
    }

    /// The values of the puts `peer` reads of `units`, each unit read in turn by its receive.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    fn values_read<'u>(
        peer: &Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        engine: &mut crate::drive::SessionEngine<PlainRuntime, StillClock>,
        units: impl IntoIterator<Item = &'u Vec<u8>>,
    ) -> Vec<Vec<u8>> {
        let (read, held) = values_read_and_held(peer, engine, units);
        assert_eq!(held, 0, "the buffers are given back");
        read
    }

    /// [`values_read`], and how many buffers a message under way still holds.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    fn values_read_and_held<'u>(
        peer: &Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        engine: &mut crate::drive::SessionEngine<PlainRuntime, StillClock>,
        units: impl IntoIterator<Item = &'u Vec<u8>>,
    ) -> (Vec<Vec<u8>>, usize) {
        use wz_codecs::msg_put::MsgPutExtensionsHas0x12 as Inline;
        use wz_codecs::push::PushViewVariant;

        use crate::driver_loop::IterationEvent;
        use crate::sn::PEER_CHANNELS;

        /// The longest message the peer's buffers take, past the two batches of a chain.
        const CAP: usize = 1 << 13;

        let cells = crate::byte_cells::HeapByteCells::try_new(CAP, PEER_CHANNELS)
            .expect("the peer's buffers");
        let mut face = crate::face_rejoin::FaceRejoin::new(crate::chain_staging::OwnStaging::<
            PEER_CHANNELS,
            CAP,
        >::over(&cells, PEER_CHANNELS));
        let mut reader = crate::drive::DatagramReader::new();
        let mut read = Vec::new();
        for unit in units {
            crate::drive::dispatch_datagram_in(
                crate::drive::LentDatagram::bytes(unit),
                crate::drive::ReadFor::new(&**peer, peer.kernel_peer()),
                engine,
                &mut reader,
                &mut face,
                0,
                &mut |event: IterationEvent<'_, '_>| {
                    if let IterationEvent::InPlace(record) = event {
                        let push = record.push().expect("a push");
                        let PushViewVariant::CodecZenohMsgPut(put) = &push.body else {
                            panic!("a put");
                        };
                        let Inline::NotHas0x12 { payload, .. } = &put.extensions_has_0x12 else {
                            panic!("a value in one piece");
                        };
                        read.push(payload.into_inner().to_vec());
                    }
                },
            );
        }
        (read, cells.in_use())
    }

    /// A reliable, droppable put of `len` bytes of `fill` on `actions` at `priority`.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    fn put_filled(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        fill: u8,
        len: usize,
        priority: Priority,
    ) {
        let key = crate::named_key::NamedKey::literal("home/chain").expect("a key");
        let send = super::super::SendAs {
            reliable: true,
            express: false,
            priority,
        };
        assert_eq!(
            actions.send_plain_put_qos(key, &alloc::vec![fill; len], None, send),
            Some(Ok(()))
        );
    }

    /// A chain cut once some of it left is never joined with the chain after it by a peer that reads
    /// no start marker, which staged the first chain's part and appends whatever fragment carries the
    /// next number, as zenoh does
    /// (`io/zenoh-transport/src/common/defragmentation.rs` @ `if sn != self.sn.get() {`) and
    /// zenoh-pico (`vendor/zenoh-pico/src/transport/unicast/rx.c` @
    /// `if (!consecutive && _z_wbuf_len(dbuf) > 0) {`): two puts of one key and one length would read
    /// as one of a value neither carries. A number is left out and a fragment that carries nothing
    /// comes before the next chain, so the peer drops the part it staged on that one and reads the
    /// next chain whole. What the peer said of itself decides nothing: a listening zenoh-pico answers
    /// the patch level it was offered and reads its peer's fragments without the markers
    /// (`vendor/zenoh-pico/src/transport/unicast/transport.c` @
    /// `iam._body._init._patch = tmsg._body._init._patch;`). CONTROL: a peer that reads the markers
    /// reads the same value. Turned red by a cut that gives the number back, or gives it back toward
    /// a peer that said it reads the markers.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    #[test]
    fn a_peer_that_reads_no_start_marker_joins_no_two_chains() {
        use crate::extpatch::{CURRENT_PATCH, NO_PATCH};

        for (said, reads) in [
            (NO_PATCH, NO_PATCH),
            (CURRENT_PATCH, NO_PATCH),
            (CURRENT_PATCH, CURRENT_PATCH),
        ] {
            let link = CuttingLink::new(1, usize::MAX);
            let actions = session_at(&link, said);
            let long = chain_len(&actions);
            put_filled(&actions, 0x5a, long, Priority::DEFAULT);
            let cut = link.held();
            assert!(cut <= 2, "CONTROL: one fragment left, and a stop at most");
            link.free();
            put_filled(&actions, 0xa5, long, Priority::DEFAULT);
            assert!(link.held() > cut + 1, "CONTROL: a chain is of fragments");

            let (peer, mut engine) = open_peer(&actions);
            peer.kernel_peer().read_chains_at(reads);
            let sent = link.sent.lock().expect("the sends").clone();
            assert!(
                values_read(&peer, &mut engine, &sent) == [alloc::vec![0xa5; long]],
                "the next chain's value alone, said {said} and read at {reads}"
            );
        }
    }

    /// A frame a link's peer sends between two fragments of its message on their channel ends the
    /// message: the parts are not joined across it, whether the markers are read or not, and the
    /// frame's message and the next chain are read whole, no buffer kept. The numbers run on
    /// without a gap, so nothing but the frame ends it. Turned red by a fragment judged against the
    /// last number of its channel alone, as zenoh-pico judges it, which reads a value of two parts.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    #[test]
    fn a_frame_between_two_fragments_ends_a_links_message() {
        use crate::extpatch::{CURRENT_PATCH, NO_PATCH};

        // No network message begins with this byte, so a part read alone is no message.
        const PARTED: u8 = 0x41;
        for reads in [NO_PATCH, CURRENT_PATCH] {
            let link = CuttingLink::new(usize::MAX, usize::MAX);
            let actions = session_at(&link, CURRENT_PATCH);
            // One batch of payload: the message's head makes it two fragments.
            let long = chain_len(&actions) / 2;
            put_filled(&actions, PARTED, long, Priority::DEFAULT);
            put_filled(&actions, 0x3c, 1, Priority::DEFAULT);
            put_filled(&actions, 0xa5, long, Priority::DEFAULT);
            let mut units = link.sent.lock().expect("the sends").clone();
            let numbers = |units: &[Vec<u8>]| units.iter().map(|unit| unit[1]).collect::<Vec<_>>();
            assert_eq!(
                numbers(&units),
                [0, 1, 2, 3, 4],
                "CONTROL: a chain of two, a frame, a chain of two"
            );
            units.swap(1, 2);
            for (unit, number) in units.iter_mut().zip(0..) {
                unit[1] = number;
            }

            let (peer, mut engine) = open_peer(&actions);
            peer.kernel_peer().read_chains_at(reads);
            assert!(
                values_read(&peer, &mut engine, &units)
                    == [alloc::vec![0x3c; 1], alloc::vec![0xa5; long]],
                "the frame's value and the next chain's, read at {reads}"
            );
        }
    }

    /// A chain its sender cut for want of room ends no link of a peer whose
    /// `reliable-gap-reconnect` reacts to a gap, while the end of its sender's declarations has not
    /// come: the number left out is its sender's own, told by a fragment that carries nothing, and the
    /// peer reads the message before the cut and the one after it. CONTROL: any unit of the same run
    /// lost by the link ends it, the empty fragment among them; the last is not asked, since nothing
    /// comes behind it to show it missing. Turned red by a gate that ends the link at
    /// every gap (`drive::refuse_frame` without `HeadOf::BareFragment`), by one that lets every gap
    /// before an empty fragment pass, or by a cut that leaves two numbers out.
    #[cfg(all(
        feature = "session-unicast",
        feature = "codec-open-body",
        feature = "reassembly",
        feature = "rx-push",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_cut_chain_ends_no_link_that_reacts_to_a_reliable_gap() {
        use crate::policy::ReliableGapReconnect as Mode;
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;

        let link = CuttingLink::new(2, usize::MAX);
        let actions = session(&link);
        let long = chain_len(&actions);
        put_filled(&actions, 0x11, 1, Priority::DEFAULT);
        put_filled(&actions, 0x5a, long, Priority::DEFAULT);
        link.free();
        put_filled(&actions, 0xa5, long, Priority::DEFAULT);
        let sent = link.sent.lock().expect("the sends").clone();
        // The second byte of a frame or a fragment is its SN while it is below 128.
        let numbers: Vec<u8> = sent.iter().map(|unit| unit[1]).collect();
        assert_eq!(
            numbers[..4],
            [0, 1, 3, 4],
            "CONTROL: a frame, the cut chain's first, the empty fragment, the next chain"
        );
        let whole = [alloc::vec![0x11], alloc::vec![0xa5; long]];

        for mode in [Mode::UntilDeclarationsSynced, Mode::Always] {
            // What a peer under `mode` reads of the run but the unit `lost`, and whether its link
            // still stands.
            let read = |lost: Option<usize>| {
                let (peer, _link) = super::bundle_gapping(mode, true)?;
                peer.enter_established();
                let (peer, mut engine) = opened(peer, &actions);
                assert!(
                    !peer.peer_declarations_settled(),
                    "CONTROL: the end of the peer's declarations has not come"
                );
                let units = sent
                    .iter()
                    .enumerate()
                    .filter(|(at, _)| Some(*at) != lost)
                    .map(|(_, unit)| unit);
                let (values, _held) = values_read_and_held(&peer, &mut engine, units);
                Some((values, engine.get_current_state() == S::Established))
            };
            let Some((values, stands)) = read(None) else {
                // A build whose domain leaves the mode out ends no link at a gap.
                continue;
            };
            assert!(stands, "{mode:?}: the cut ends no link");
            assert!(
                values == whole,
                "{mode:?}: the frame's value and the chain's"
            );
            for lost in 1..sent.len() - 1 {
                let (_, stands) = read(Some(lost)).expect("the domain holds the mode");
                assert!(!stands, "{mode:?}: unit {lost} was lost by the link");
            }
        }
    }

    /// A `Frame` or a `Fragment` whose number is behind its channel's is dropped alone: the message
    /// under way on the channel is as it was, and the fragment that follows in order goes on
    /// rejoining it, as zenoh drops either and touches no buffer
    /// (`io/zenoh-transport/src/unicast/universal/rx.rs` @
    /// `if !self.verify_sn("Fragment", sn, &mut guard)? {`). CONTROL: the frame read once was taken
    /// once. Turned red by a receive that gives the channel's buffer back where its gate drops a
    /// head (`drive::fragment_in_face`, `drive::dispatch_unit`).
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push"
    ))]
    #[test]
    fn a_stale_head_leaves_the_message_under_way_on_its_channel() {
        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session(&link);
        let long = chain_len(&actions);
        put_filled(&actions, 0x11, 1, Priority::DEFAULT);
        assert_eq!(link.held(), 1, "CONTROL: a frame");
        put_filled(&actions, 0x5a, long, Priority::DEFAULT);
        let sent = link.sent.lock().expect("the sends").clone();
        let [frame, first, rest @ ..] = sent.as_slice() else {
            panic!("a frame and a chain");
        };
        assert!(!rest.is_empty(), "CONTROL: a chain is of two fragments");

        let (peer, mut engine) = open_peer(&actions);
        let units = [frame, first, first, frame].into_iter().chain(rest);
        assert!(
            values_read(&peer, &mut engine, units) == [alloc::vec![0x11], alloc::vec![0x5a; long]],
            "the frame's value once, and the chain's whole"
        );
    }

    /// Two messages of two priorities whose fragments reach the peer interleaved, as a sender that
    /// holds a conduit for each sends them, are both read whole: each fragment's own priority says
    /// whose message it is of. Turned red by a face that reads every priority's fragments of a
    /// reliability into one buffer (`PeerRejoin::channel_mut`).
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "rx-push",
        feature = "transport-qos"
    ))]
    #[test]
    fn interleaved_chains_of_two_priorities_are_both_read_whole() {
        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session(&link);
        actions.fact_is_qos(|offered| *offered = true);
        let long = chain_len(&actions);
        let chains =
            [(Priority::InteractiveHigh, 0x5a), (Priority::Data, 0xa5)].map(|(priority, fill)| {
                let before = link.held();
                put_filled(&actions, fill, long, priority);
                before..link.held()
            });
        let sent = link.sent.lock().expect("the sends").clone();
        let [first, second] = chains.map(|units| sent[units].to_vec());
        assert!(first.len() > 1, "CONTROL: a chain is of two fragments");
        assert_eq!(first.len(), second.len(), "CONTROL: fragment for fragment");

        let (peer, mut engine) = open_peer(&actions);
        peer.fact_is_qos(|offered| *offered = true);
        let interleaved = first.iter().zip(&second).flat_map(|(a, b)| [a, b]);
        assert!(
            values_read(&peer, &mut engine, interleaved)
                == [alloc::vec![0x5a; long], alloc::vec![0xa5; long]],
            "each message's own value"
        );
    }

    /// A Request rejoined from its fragments is lent once, and the `Frame` after its chain is walked
    /// after it: a sink is handed the query, then the put. Turned red by a Request lent twice or not
    /// at all, and by a lend that loses the `Frame` after the chain.
    #[cfg(all(
        feature = "session-unicast",
        feature = "reassembly",
        feature = "codec-frame",
        feature = "storage-profile",
        feature = "rx-push",
        feature = "codec-request",
        feature = "rx-request",
        feature = "request-query",
        feature = "query-attachment"
    ))]
    #[test]
    fn a_rejoined_request_is_lent_once_before_the_frame_behind_it() {
        use crate::driver_loop::{EventSink, InPlaceRecord, IterationEvent, RecordKind};
        use crate::face_rejoin::FaceRejoin;
        use crate::network_message::NetworkMessage;
        use crate::wire_key::WireKey;

        const CAP: usize = 1 << 13;

        /// A host that notes each record it is handed.
        #[derive(Default)]
        struct Rejoined {
            handed: Vec<RecordKind>,
        }

        impl EventSink for Rejoined {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                self.handed.push(record.kind());
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session(&link);
        let request = crate::request_build::RequestQueryBuilder::new(
            9,
            WireKey::literal("home/chain").expect("a key"),
        )
        .query_attachment(&alloc::vec![0x5a; chain_len(&actions)])
        .build()
        .expect("a request");
        assert_eq!(
            actions.send_network_message_qos(
                NetworkMessage::Request(alloc::boxed::Box::new(request)),
                true,
                false,
                Priority::DEFAULT
            ),
            Ok(()),
            "a query that leaves as a chain"
        );
        assert_eq!(put(&actions, 1), Some(Ok(())), "a frame behind it");
        let sent = link.sent.lock().expect("the sends").clone();
        assert!(sent.len() > 2, "CONTROL: the query is of two fragments");

        let read = || {
            let (peer, mut engine) = open_peer(&actions);
            let cells =
                crate::byte_cells::HeapByteCells::try_new(CAP, 2).expect("the peer's buffers");
            let mut face = FaceRejoin::<2, CAP, crate::chain_staging::OwnStaging<2, CAP>>::new(
                crate::chain_staging::OwnStaging::over(&cells, 2),
            );
            let mut reader = crate::drive::DatagramReader::new();
            let mut host = Rejoined::default();
            for unit in &sent {
                crate::drive::dispatch_datagram_in(
                    crate::drive::LentDatagram::bytes(unit),
                    crate::drive::ReadFor::new(&*peer, peer.kernel_peer()),
                    &mut engine,
                    &mut reader,
                    &mut face,
                    0,
                    &mut host,
                );
            }
            host.handed
        };
        assert_eq!(
            read(),
            [RecordKind::Request, RecordKind::Push],
            "the query, once, then the put"
        );
    }

    /// A receive over a lent stage takes it out for a fragment alone: a `Frame`'s record is handed
    /// with the stage still lent, the record of a message rejoined from fragments with it taken
    /// out, a `Frame` the SN gate dropped leaves the message its channel has under way in it, and
    /// outside the lend nothing of a unit is read. Turned red by a receive that takes the stage out
    /// for every unit, by one that ends the message at a dropped `Frame`, or by one that reads a
    /// unit with no stage lent.
    #[cfg(all(feature = "session-unicast", feature = "rx-in-place"))]
    #[test]
    fn a_lent_stage_is_taken_out_for_a_fragment_and_not_for_a_frame() {
        use crate::drive::{DatagramPath, LentDatagram};
        use crate::driver_loop::IterationEvent;
        use crate::face_rejoin::FaceRejoin;
        use crate::unicast_rx::{ChosenStage, RouterLend, UnicastRx};

        const CAP: usize = 1 << 13;

        let link = CuttingLink::new(usize::MAX, usize::MAX);
        let actions = session(&link);
        assert_eq!(put(&actions, 1), Some(Ok(())), "a frame");
        assert_eq!(
            put(&actions, chain_len(&actions)),
            Some(Ok(())),
            "a chain behind it"
        );
        let sent = link.sent.lock().expect("the sends").clone();
        assert!(sent.len() > 2, "CONTROL: the chain is of two fragments");

        // Whether the stage was lent as each record was handed, over the units `order` names.
        let read = |order: &[usize], lent: bool| {
            let (peer, mut engine) = open_peer(&actions);
            let cells =
                crate::byte_cells::HeapByteCells::try_new(CAP, 2).expect("the peer's buffers");
            let mut face = FaceRejoin::<2, CAP, crate::chain_staging::OwnStaging<2, CAP>>::new(
                crate::chain_staging::OwnStaging::over(&cells, 2),
            );
            let lend = RouterLend::new();
            let mut rx = UnicastRx::new(ChosenStage::<_, ()>::Router(lend.clone()));
            let mut handed = Vec::new();
            let mut paths = Vec::new();
            let mut units = || {
                for &at in order {
                    paths.push(rx.dispatch_datagram(
                        LentDatagram::bytes(&sent[at]),
                        &*peer,
                        peer.kernel_peer(),
                        &mut engine,
                        0,
                        &mut |event: IterationEvent<'_, '_>| {
                            if matches!(event, IterationEvent::InPlace(_)) {
                                handed.push(lend.is_lent());
                            }
                        },
                    ));
                }
            };
            if lent {
                lend.lend_for(&mut face, &mut units);
            } else {
                units();
            }
            (handed, paths)
        };

        let whole: Vec<usize> = (0..sent.len()).collect();
        let (handed, paths) = read(&whole, true);
        assert_eq!(
            handed,
            [true, false],
            "the frame's record, then the chain's"
        );
        assert_eq!(paths[0], DatagramPath::InPlace);
        assert!(paths[1..]
            .iter()
            .all(|path| *path == DatagramPath::FragmentInPlace));

        // The frame again, between the chain's first fragment and the rest of it.
        let replayed: Vec<usize> = [0, 1, 0].into_iter().chain(2..sent.len()).collect();
        let (handed, _) = read(&replayed, true);
        assert_eq!(
            handed,
            [true, false],
            "the dropped frame is dropped alone, and the message is whole"
        );

        let (handed, paths) = read(&whole, false);
        assert!(handed.is_empty(), "nothing is read with no stage lent");
        assert!(paths.iter().all(|path| *path == DatagramPath::RouterHeld));
    }
}

/// A session the `tx-expiry-keeps-session` policy keeps through an expiry, in a build without
/// the run of expiries (`tx-expiry-run`).
#[cfg(all(not(feature = "tx-expiry-run"), feature = "policy-selection"))]
mod expiry_without_a_run {
    use alloc::sync::Arc;

    use super::{params, CountingLink, PlainRuntime, StillClock};
    use crate::link::BoxedLinkDriver;
    use crate::policy::TxExpiryKeepsSession;
    use crate::session_actions::SessionLinkActions;
    use crate::session_init_params::TxQueueConf;
    use crate::tx_deadline::TxExpiry;

    /// A kept expiry never closes the session, however many come in a row; the build has no count
    /// of them to state (`policy_document`'s `a_build_without_the_expiry_run_refuses_its_count`):
    /// a send that finds no room fails and the session stays, as zenoh-pico's failed send leaves
    /// its session, until the lease decides. Turned red by `settle_blocking_expiry` ordering a
    /// close on a kept expiry in this build.
    #[test]
    fn a_kept_expiry_never_closes_the_session() {
        let mut params = params();
        params
            .policy
            .select_tx_expiry_keeps_session(TxExpiryKeepsSession::On)
            .expect("the policy's domain holds on");
        params.tx_queue = TxQueueConf::of_snapshot(&params.policy, &params.limits);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CountingLink::default());
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        for expiry in 0..8 {
            assert_eq!(
                actions.settle_blocking_expiry(),
                TxExpiry::Kept,
                "expiry {expiry}"
            );
            assert!(
                !actions.congestion_close_ordered(),
                "expiry {expiry} ordered no close"
            );
        }
    }
}

/// The session machine's Close sends the batch a data conduit holds open in the link's one slot first: the Close does
/// not overtake data the session staged before it. Turned red by a Close handed to the link
/// before the open batches are sent.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "transport-batching",
    feature = "transport-qos",
    feature = "codec-push",
    feature = "codec-close",
    feature = "alloc"
))]
mod lent_control_order {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::session_actions::SessionLinkActions;

    type Actions = SessionLinkActions<PlainRuntime, StillClock>;

    /// A link of one slot, lent to one holder at a time, that keeps each message sent, and beside
    /// each frame whether its session's send gate stood open as it left.
    #[derive(Default)]
    struct OneSlotLink {
        lent: AtomicBool,
        slot: Mutex<Vec<u8>>,
        sent: Mutex<Vec<Vec<u8>>>,
        session: std::sync::OnceLock<std::sync::Weak<Actions>>,
        open_at_send: Mutex<Vec<bool>>,
    }

    impl BoxedLinkDriver for OneSlotLink {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            if self.lent.swap(true, Ordering::SeqCst) {
                return None;
            }
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            self.lent.store(false, Ordering::SeqCst);
            if let Some(session) = self.session.get().and_then(std::sync::Weak::upgrade) {
                let open = session.link.tx.transport_available.is_open();
                self.open_at_send.lock().expect("the gate").push(open);
            }
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.lent.store(false, Ordering::SeqCst);
        }
    }

    /// The send gate is shut before the batches still open leave, whoever ends the link and
    /// whether a Close follows, so no sender opens a frame between the one walk that sends them
    /// and the link's last write. The CONTROL is the flush a program asks for, which leaves the
    /// gate open. Turned red by a close that sends the open batches before it shuts the gate
    /// (`SessionLinkActions::close_here`, `SessionLinkActions::tell_link_end`).
    #[test]
    fn the_gate_is_shut_before_the_open_batches_leave_at_a_links_end() {
        use crate::close_reason::CloseReason::Generic;
        type Ends = fn(&Actions);
        let ends: [(&str, bool, Ends); 5] = [
            ("CONTROL: a flush", true, |a| {
                let _ = a.batch_flush();
            }),
            ("the session's own ask", true, |a| {
                a.send_close_with_reason(Generic)
            }),
            ("a told end", true, |a| a.tell_link_end(Generic)),
            ("an untold end", false, |a| a.tell_link_end(Generic)),
            ("the machine's close", true, |a| {
                a.close_here(super::super::ClosedBy::Machine, 0)
            }),
        ];
        for (at, (end, tells, ends)) in ends.into_iter().enumerate() {
            let link = Arc::new(OneSlotLink {
                slot: Mutex::new(alloc::vec![0; 2048]),
                ..OneSlotLink::default()
            });
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let mut params = params();
            params.tx_queue.tells_its_end = tells;
            let actions = Arc::new(
                Actions::new_generic(sink, params, StillClock).expect("the heap has room"),
            );
            assert!(link.session.set(Arc::downgrade(&actions)).is_ok());
            actions.enter_established();
            assert_eq!(actions.batch_start(), Ok(()));
            let key = crate::named_key::NamedKey::literal("home/order").expect("a key");
            let put = actions.send_plain_put_qos(
                key,
                b"v",
                None,
                super::super::SendAs {
                    reliable: true,
                    express: false,
                    priority: Priority::DEFAULT,
                },
            );
            assert_eq!(put, Some(Ok(())), "{end}");
            ends(&actions);
            let open = link.open_at_send.lock().expect("the gate");
            assert_eq!(open.first(), Some(&(at == 0)), "{end}");
        }
    }

    #[test]
    fn a_close_with_no_slot_free_sends_the_open_data_batch_before_it() {
        let link = Arc::new(OneSlotLink {
            slot: Mutex::new(alloc::vec![0; 2048]),
            ..OneSlotLink::default()
        });
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        let key = crate::named_key::NamedKey::literal("home/order").expect("a key");
        let put = actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        );
        assert_eq!(put, Some(Ok(())));
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "CONTROL: the put waits in the window's slot"
        );
        assert!(
            link.lent.load(Ordering::SeqCst),
            "CONTROL: which is the link's one slot, out"
        );

        actions.close_here(super::super::ClosedBy::Machine, 0x02);
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "the batch, then the Close");
        assert_eq!(
            sent[0][0] & 0x1F,
            wz_codecs::wire_const::T_MID_FRAME,
            "the data first"
        );
        assert_eq!(
            sent[1][0] & 0x1F,
            wz_codecs::wire_const::T_MID_CLOSE,
            "the Close behind it"
        );
        assert_eq!(actions.tx_refusals().no_slot, 0, "nothing was refused");
    }

    /// What a session staged in its window leaves ahead of an end that says nothing
    /// (`TxQueueConf::tells_its_end`) as it leaves ahead of a told end's Close: the
    /// tell writes the open batch to the link, so the drain that ends the link carries it. The
    /// CONTROL is the put staged in the link's one slot. Turned red by an untold end that shuts the
    /// gate and leaves the open batch, whose data no later turn writes
    /// (`SessionLinkActions::tell_link_end`).
    #[test]
    fn what_is_staged_leaves_ahead_of_an_end_that_says_nothing() {
        let link = Arc::new(OneSlotLink {
            slot: Mutex::new(alloc::vec![0; 2048]),
            ..OneSlotLink::default()
        });
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let mut params = params();
        params.tx_queue.tells_its_end = false;
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        let key = crate::named_key::NamedKey::literal("home/order").expect("a key");
        let put = actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        );
        assert_eq!(put, Some(Ok(())));
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "CONTROL: the put waits in the window's slot"
        );

        actions.tell_link_end(crate::close_reason::CloseReason::Generic);
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "the batch alone, with no Close behind it");
        assert_eq!(
            sent[0][0] & 0x1F,
            wz_codecs::wire_const::T_MID_FRAME,
            "the data"
        );
        assert!(
            !actions.link.tx.transport_available.is_open(),
            "no data frame opens on the link behind the end"
        );
    }
}

/// A batch a send place keeps because its link could not begin it is offered to the link once more
/// as the link closes, ahead of the link's Close, as upstream's transmit task drains its pipeline
/// and writes every batch left before its link closes. Turned red by a link closed with the batch
/// still kept (the offer before the close in `carry_link_intents` taken out), which sends
/// the Close alone.
#[cfg(all(
    wz_link_keeps,
    feature = "transport-batching",
    feature = "transport-qos",
    feature = "codec-push",
    feature = "codec-close",
    feature = "alloc"
))]
mod kept_at_close {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use super::{params, NoEntropy, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, Carried, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::session_actions::{SessionActionsBinding, SessionLinkActions};
    use crate::session_fsm_unicast::SessionFsmUnicastActions;

    /// A link of one slot that cannot begin a frame while `busy`, and keeps its Close apart as
    /// its last write until no batch is kept for it or it closes, as a stream link does.
    struct KeepingLink {
        lent: AtomicBool,
        busy: AtomicBool,
        slot: Mutex<Vec<u8>>,
        last: Mutex<Option<Vec<u8>>>,
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl KeepingLink {
        fn write_last(&self) {
            if let Some(close) = self.last.lock().expect("the last").take() {
                self.sent.lock().expect("the sends").push(close);
            }
        }
    }

    impl BoxedLinkDriver for KeepingLink {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {
            self.write_last();
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            if self.lent.swap(true, Ordering::SeqCst) {
                return None;
            }
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            self.lent.store(false, Ordering::SeqCst);
            LinkSendOutcome::Sent
        }

        fn tx_offer(
            &self,
            slot: TxSlot,
            start: usize,
            len: usize,
            reliability: Reliability,
            priority: Priority,
            _carried: Carried,
        ) -> Option<LinkSendOutcome> {
            if self.busy.load(Ordering::SeqCst) {
                return None;
            }
            Some(self.tx_slot_send(slot, start, len, reliability, priority))
        }

        fn tx_last(
            &self,
            close: &[u8],
            _reliability: Reliability,
            _at_once: bool,
        ) -> LinkSendOutcome {
            *self.last.lock().expect("the last") = Some(close.to_vec());
            LinkSendOutcome::Sent
        }

        fn tx_kept_none(&self) {
            self.write_last();
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.lent.store(false, Ordering::SeqCst);
        }
    }

    #[test]
    fn a_batch_kept_as_its_link_closes_leaves_ahead_of_the_close() {
        let link = Arc::new(KeepingLink {
            lent: AtomicBool::new(false),
            busy: AtomicBool::new(true),
            slot: Mutex::new(alloc::vec![0; 2048]),
            last: Mutex::new(None),
            sent: Mutex::new(Vec::new()),
        });
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        let key = crate::named_key::NamedKey::literal("home/order").expect("a key");
        let put = actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        );
        assert_eq!(put, Some(Ok(())));
        let mut binding =
            SessionActionsBinding::<PlainRuntime, StillClock>::new(Arc::clone(&actions), NoEntropy);
        binding.send_close_frame_with_reason();
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "CONTROL: the batch is kept and the Close held behind it"
        );
        link.busy.store(false, Ordering::SeqCst);
        binding.release_link();
        binding.carry_link_intents();
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "the kept batch, then the Close: {sent:?}");
        assert_eq!(
            sent[0][0] & 0x1F,
            wz_codecs::wire_const::T_MID_FRAME,
            "the data first"
        );
        assert_eq!(
            sent[1][0] & 0x1F,
            wz_codecs::wire_const::T_MID_CLOSE,
            "the Close behind it"
        );
    }
}

/// A message longer than a batch, sent as a chain of fragments on the DataHigh conduit over a link
/// that sends its slots in the order it lent them, leaves while the Data conduit's window holds a
/// message in a slot lent before the chain's. The CONTROL is that message, held in its slot before
/// the chain. Turned red by a chain that leaves that slot out (`PlaceWire::filled` not told of it).
#[cfg(all(
    wz_bands_share_ring,
    feature = "transport-fragmentation",
    feature = "codec-push",
    feature = "alloc"
))]
mod chain_behind_a_window {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::session_actions::{SendAs, SessionLinkActions};

    /// A link that lends a slot of its own to each ask, named by its turn, and sends the slots
    /// handed back in that order: whether each was handed back, and its bytes.
    #[derive(Default)]
    struct OrderedLink {
        slots: Mutex<Vec<(bool, Vec<u8>)>>,
    }

    impl OrderedLink {
        fn end(&self, slot: TxSlot) {
            let index = usize::try_from(slot.0).expect("a slot's turn");
            self.slots.lock().expect("the slots")[index].0 = true;
        }
    }

    impl BoxedLinkDriver for OrderedLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_held_back(&self) -> bool {
            let slots = self.slots.lock().expect("the slots");
            slots
                .iter()
                .skip_while(|(handed, _)| *handed)
                .any(|(handed, _)| *handed)
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            let mut slots = self.slots.lock().expect("the slots");
            let slot = TxSlot(slots.len().try_into().expect("few slots"));
            slots.push((false, alloc::vec![0; 2048]));
            Some(TxSlotGrant { slot, headroom: 0 })
        }

        fn tx_slot_storage(&self, slot: TxSlot) -> (*mut u8, usize) {
            let index = usize::try_from(slot.0).expect("a slot's turn");
            let mut slots = self.slots.lock().expect("the slots");
            let bytes = &mut slots[index].1;
            (bytes.as_mut_ptr(), bytes.len())
        }

        fn tx_slot_send(
            &self,
            slot: TxSlot,
            _start: usize,
            _len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            self.end(slot);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, slot: TxSlot) {
            self.end(slot);
        }
    }

    #[test]
    fn a_chain_of_fragments_waits_for_no_window_of_a_less_urgent_conduit() {
        let link = Arc::new(OrderedLink::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        assert!(actions.set_qos_offer(true), "a conduit for each priority");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        let put = |value: &[u8], priority: Priority| {
            let key = crate::named_key::NamedKey::literal("home/chain").expect("a key");
            actions.send_plain_put_qos(
                key,
                value,
                None,
                SendAs {
                    reliable: true,
                    express: false,
                    priority,
                },
            )
        };
        let handed = || {
            let slots = link.slots.lock().expect("the slots");
            slots.iter().map(|(handed, _)| *handed).collect::<Vec<_>>()
        };
        assert_eq!(put(b"v", Priority::Data), Some(Ok(())));
        assert_eq!(handed(), [false], "CONTROL: the window holds its slot");
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let long = alloc::vec![0x5a; budget * 2];
        assert_eq!(put(&long, Priority::DataHigh), Some(Ok(())));
        let handed = handed();
        assert!(handed.len() > 2, "CONTROL: a chain of slots, {handed:?}");
        assert!(
            handed.iter().all(|handed| *handed),
            "a slot in front of the chain is still held: {handed:?}"
        );
    }
}

/// An express message whose drain waits for the conduit of a less urgent sender, which waits for its
/// link's room, comes back once the link closes, in every schedule of the two senders and the close:
/// the drain waits for one conduit at a time and holds none, and the close frees the one it waits
/// for. The express message left ahead of that wait, or its session was closed before it. Turned
/// red by a drain that repeats until its link says nothing is held back, which a link that closed
/// under what it lent never says.
#[cfg(all(
    feature = "model",
    wz_bands_share_ring,
    feature = "codec-push",
    feature = "alloc"
))]
mod drain_at_close {
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use wz_host_sync::{model, spawn_fn, Condvar, Mutex};

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{
        BoxedLinkDriver, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot, TxSlotGrant,
    };
    use crate::qos::{CongestionControl, Priority};
    use crate::reliability::Reliability;
    use crate::sample::QosLevel;
    use crate::session_actions::{SendAs, SessionLinkActions};

    /// A link with room for the DataHigh lane and none for any other until it closes, that says a
    /// frame is held back whenever it is asked. Its slot is std's lock: no other thread's step
    /// falls inside it.
    struct BlockedLink {
        closed: Mutex<bool>,
        changed: Condvar,
        slot: std::sync::Mutex<Vec<u8>>,
        sent: std::sync::Mutex<usize>,
    }

    impl BoxedLinkDriver for BlockedLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {
            *self.closed.lock() = true;
            self.changed.notify_all();
        }

        fn wait_for_room_for(
            &self,
            _class: Reliability,
            priority: Priority,
            wait: RoomWait,
        ) -> RoomAnswer {
            if priority == Priority::DataHigh {
                return RoomAnswer::at_once(LinkRoom::Free);
            }
            let mut closed = self.closed.lock();
            if !*closed && wait.wait_us() == 0 {
                return RoomAnswer::at_once(LinkRoom::Congested);
            }
            while !*closed {
                closed = self.changed.wait(closed);
            }
            RoomAnswer::at_once(LinkRoom::Gone)
        }

        fn tx_held_back(&self) -> bool {
            true
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            _start: usize,
            _len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            *self.sent.lock().expect("the sends") += 1;
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    /// A put that may not be dropped, on `priority`: whether it was answered as sent.
    fn put(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        express: bool,
        priority: Priority,
    ) -> bool {
        let key = crate::named_key::NamedKey::literal("home/close").expect("a key");
        actions.send_plain_put_qos(
            key,
            b"v",
            Some(QosLevel::DEFAULT.with_congestion(CongestionControl::Block)),
            SendAs {
                reliable: true,
                express,
                priority,
            },
        ) == Some(Ok(()))
    }

    #[test]
    fn an_express_drain_that_waits_for_a_sender_comes_back_as_the_link_closes() {
        model::check(|| {
            let link = Arc::new(BlockedLink {
                closed: Mutex::new(false),
                changed: Condvar::new(),
                slot: std::sync::Mutex::new(alloc::vec![0; 2048]),
                sent: std::sync::Mutex::new(0),
            });
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink,
                params(),
                StillClock,
            )
            .expect("the heap has room");
            assert!(actions.set_qos_offer(true), "a conduit for each priority");
            actions.enter_established();
            // A drain is made only where a conduit may hold a frame open.
            actions.batch_start().expect("a build that batches");
            let waiting = {
                let actions = Arc::clone(&actions);
                spawn_fn(move || {
                    assert!(
                        !put(&actions, false, Priority::Data),
                        "CONTROL: the link takes nothing of the Data lane"
                    );
                })
                .expect("a thread of the model")
            };
            let closer = {
                let link = Arc::clone(&link);
                spawn_fn(move || link.close(crate::link::CloseWait::PeerEnd))
                    .expect("a thread of the model")
            };
            let answered = put(&actions, true, Priority::DataHigh);
            waiting.join();
            closer.join();
            assert_eq!(
                *link.sent.lock().expect("the sends"),
                usize::from(answered),
                "the express message left where it was answered as sent"
            );
        });
    }

    /// The drain of an express message walks the conduits only where one may hold a frame open:
    /// in a window of any kind, while one just closed is drained, and behind a batch its link had
    /// no room to begin. The mark a walk of the Control conduit lowers tells a walk. Turned red by
    /// a drain that walks with nothing open, or that skips the walk in any of those.
    #[test]
    fn an_express_drain_walks_the_conduits_only_where_one_may_be_open() {
        use crate::transport_tx::{WINDOW_CALLER, WINDOW_LINK, WINDOW_REPLIES};

        /// A link nothing is sent on.
        struct UnusedLink;

        impl BoxedLinkDriver for UnusedLink {
            fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
                panic!("a drain of conduits with nothing open sends nothing")
            }

            fn open_blocking(&self) {}

            fn close(&self, _: crate::link::CloseWait) {}
        }

        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(UnusedLink);
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        assert!(actions.set_qos_offer(true), "a conduit for each priority");
        actions.enter_established();
        let conduits = &actions.tx.conduits;
        let walks = || {
            conduits.leave_control_open();
            assert_eq!(actions.flush_express(Priority::DataHigh), Ok(()));
            !conduits.control_left_open()
        };
        assert!(!walks(), "nothing is open");
        for window in [WINDOW_CALLER, WINDOW_LINK, WINDOW_REPLIES] {
            conduits.set_window(window, true);
            assert!(walks(), "window {window}");
            let mut draining = false;
            conduits.close_and_drain(window, || draining = walks());
            assert!(draining, "the drain of window {window}");
            assert!(!walks(), "window {window} closed and drained");
        }
        #[cfg(wz_link_keeps)]
        {
            conduits.keeps_batch();
            assert!(walks(), "a batch its link had no room to begin");
        }
    }
}

/// The channel an encoded frame was sent on, read from its header's R flag.
#[cfg(all(
    feature = "transport-batching",
    feature = "transport-tx-lend",
    feature = "codec-push"
))]
fn frame_reliability(bytes: &[u8]) -> crate::reliability::Reliability {
    let reliable = bytes
        .first()
        .is_some_and(|h| h & wz_codecs::wire_const::FLAG_T_FRAME_R != 0);
    if reliable {
        crate::reliability::Reliability::Reliable
    } else {
        crate::reliability::Reliability::BestEffort
    }
}

/// Under `tx-lend-only` a window's messages are written into the frame their conduit holds open
/// in a lent slot: messages of one reliability share the frame, one of the other reliability sends
/// it and opens the next, and one the frame has no room left for sends it once and is written whole
/// into the next.
#[cfg(all(
    feature = "tx-lend-only",
    feature = "transport-batching",
    feature = "codec-push",
    feature = "alloc"
))]
mod lent_window {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::SessionLinkActions;

    /// A link of one slot wider than the batch, lent to one holder at a time, that keeps each
    /// frame sent and counts each slot given back.
    struct OneSlotLink {
        lent: AtomicBool,
        slot: Mutex<Vec<u8>>,
        sent: Mutex<Vec<Vec<u8>>>,
        aborts: AtomicUsize,
    }

    impl BoxedLinkDriver for OneSlotLink {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            if self.lent.swap(true, Ordering::SeqCst) {
                return None;
            }
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            self.lent.store(false, Ordering::SeqCst);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.aborts.fetch_add(1, Ordering::SeqCst);
            self.lent.store(false, Ordering::SeqCst);
        }
    }

    /// An established session over a fresh [`OneSlotLink`] with its window open, and the link.
    fn windowed() -> (
        Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        Arc<OneSlotLink>,
    ) {
        let link = Arc::new(OneSlotLink {
            lent: AtomicBool::new(false),
            slot: Mutex::new(alloc::vec![0; 2048]),
            sent: Mutex::new(Vec::new()),
            aborts: AtomicUsize::new(0),
        });
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        (actions, link)
    }

    /// A plain put of `value` on `actions`, reliable or best effort.
    fn put(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        value: &[u8],
        reliable: bool,
    ) -> Option<Result<(), SendWireError>> {
        let key = crate::named_key::NamedKey::literal("home/window").expect("a key");
        actions.send_plain_put_qos(
            key,
            value,
            None,
            super::super::SendAs {
                reliable,
                express: false,
                priority: Priority::DEFAULT,
            },
        )
    }

    /// Two reliable puts share the window's frame, and a best-effort put sends that frame and
    /// opens one of its own. Turned red by a send place that joins a frame of another lane, whose
    /// best-effort put rides the reliable frame, or by a window's opening that does not keep its
    /// frame open (the slot sent that it should keep), whose first put leaves alone.
    #[test]
    fn puts_of_one_reliability_share_a_frame_and_the_other_opens_its_own() {
        let (actions, link) = windowed();
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "both wait in the window's frame"
        );
        assert_eq!(put(&actions, b"v", false), Some(Ok(())));
        assert_eq!(
            link.sent.lock().expect("the sends").len(),
            1,
            "the reliable frame left when the best-effort put came"
        );
        assert_eq!(actions.batch_flush(), Ok(()));
        // A frame of one reliable put, for its length.
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(actions.batch_flush(), Ok(()));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(
            sent.len(),
            3,
            "the two frames of the window, then the one of a put"
        );
        assert_eq!(super::frame_reliability(&sent[0]), Reliability::Reliable);
        assert_eq!(super::frame_reliability(&sent[1]), Reliability::BestEffort);
        // A frame is its header byte, its SN (one byte below 128) and its messages.
        assert_eq!(
            sent[0].len() - 2,
            2 * (sent[2].len() - 2),
            "the window's reliable frame holds two puts"
        );
    }

    /// A put the window's frame has no room left for sends that frame once and is written whole
    /// into the next. Turned red by an append that answers a put it did not write as written
    /// (a send place keeping the frame after its encoder was refused), whose second put is
    /// lost, or by an overflow that does not send the open frame, whose second put finds no slot.
    #[test]
    fn a_put_the_open_frame_has_no_room_for_sends_it_once_and_opens_the_next() {
        let (actions, link) = windowed();
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        // One such put fits a frame and two do not.
        let value = alloc::vec![0x5a; budget * 3 / 5];
        assert_eq!(put(&actions, &value, true), Some(Ok(())));
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "the first put waits in the window"
        );
        assert_eq!(put(&actions, &value, true), Some(Ok(())));
        assert_eq!(
            link.sent.lock().expect("the sends").len(),
            1,
            "the full frame left once"
        );
        assert_eq!(actions.batch_flush(), Ok(()));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 2, "a frame for each put");
        assert_eq!(sent[0].len(), sent[1].len(), "each holds one whole put");
        assert!(sent[0].len() <= budget, "within the budget");
        assert_eq!(
            (sent[0][1], sent[1][1]),
            (0, 1),
            "the frames take SNs 0 and 1"
        );
        assert_eq!(actions.tx_refusals().no_slot, 0, "nothing was refused");
    }

    /// The frame a put of the other reliability sends and the frame the flush sends are each
    /// handed to the link, and no slot is given back. Turned red by a send of the open frame that
    /// gives its slot back as well as or instead of handing it over (the lend's offer settling the
    /// lease before its emit, or letting it go unsent), which this link counts as an abort.
    #[test]
    fn a_frame_the_window_sends_is_handed_over_and_never_given_back() {
        let (actions, link) = windowed();
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(put(&actions, b"v", false), Some(Ok(())));
        assert_eq!(actions.batch_flush(), Ok(()));
        assert_eq!(
            link.sent.lock().expect("the sends").len(),
            2,
            "the reliable frame left for the best-effort put, and the flush sent that put's"
        );
        assert_eq!(
            link.aborts.load(Ordering::SeqCst),
            0,
            "no slot was given back"
        );
    }

    /// A put its writer refuses, in a window: the window's slot answers the refusal as a message
    /// past the budget, and the chain's first fragment, whose write runs the writer again,
    /// answers it as the writer's, with nothing sent and the number the frame took given back.
    /// The writer refuses a field past its bound before it writes a byte, and refuses for room
    /// only with `BufferOverflow`, so a key past its bound is the push that reaches the chain
    /// with the writer's refusal. Turned red by a chain answering a write refused for
    /// another reason than room as want of a slot (a refusal counted, `NoTxSlot`), or by the
    /// number kept (the next frame on SN 1).
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_put_past_its_key_bound_in_a_window_is_refused_as_its_writers() {
        let (actions, link) = windowed();
        let long = "k".repeat(usize::from(u16::MAX) + 1);
        let key = crate::named_key::NamedKey::literal(&long).expect("a key");
        let refused = actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: Priority::DEFAULT,
            },
        );
        assert_eq!(
            refused,
            Some(Err(SendWireError::Codec(
                sce_forge_runtime::codec::CodecError::LengthOutOfRange
            )))
        );
        assert_eq!(actions.tx_refusals().no_slot, 0, "no want of a slot");
        assert!(
            link.sent.lock().expect("the sends").is_empty(),
            "nothing was sent"
        );
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(actions.batch_flush(), Ok(()));
        let sent = link.sent.lock().expect("the sends");
        assert_eq!(sent.len(), 1, "the frame of the next put");
        assert_eq!(
            sent[0][1], 0,
            "the next frame carries the number the refused put gave back"
        );
    }
}

#[cfg(all(
    not(feature = "tx-lend-only"),
    feature = "transport-batching",
    feature = "transport-tx-lend",
    feature = "codec-push",
    feature = "alloc"
))]
mod heap_window {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::SessionLinkActions;

    /// A link that lends one slot far shorter than the batch, and keeps each frame written to it
    /// from the heap and each slot it was handed.
    struct ShortSlotLink {
        lent: AtomicBool,
        slot: Mutex<Vec<u8>>,
        written: Mutex<Vec<Vec<u8>>>,
        slots_sent: Mutex<usize>,
    }

    impl BoxedLinkDriver for ShortSlotLink {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.written
                .lock()
                .expect("the writes")
                .push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            if self.lent.swap(true, Ordering::SeqCst) {
                return None;
            }
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            _start: usize,
            _len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            *self.slots_sent.lock().expect("the slot sends") += 1;
            self.lent.store(false, Ordering::SeqCst);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.lent.store(false, Ordering::SeqCst);
        }
    }

    /// A plain put of `value` on `actions`, reliable or best effort.
    fn put(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        value: &[u8],
        reliable: bool,
    ) -> Option<Result<(), SendWireError>> {
        let key = crate::named_key::NamedKey::literal("home/heap").expect("a key");
        actions.send_plain_put_qos(
            key,
            value,
            None,
            super::super::SendAs {
                reliable,
                express: false,
                priority: Priority::DEFAULT,
            },
        )
    }

    /// A window's frame the link lends no whole-batch slot for is staged on the heap, counted as
    /// a short slot, and the next put of its reliability joins it there without a slot asked; a
    /// best-effort put sends it once and opens its own. Turned red by a send place that joins a
    /// frame of another lane (the best-effort put joins the reliable frame and nothing is written
    /// before the flush), by a join skipped (the second put opens a frame of its own and the
    /// first leaves alone), or by the short slot counted as no slot (`Lent::ShortSlot` taken out).
    #[test]
    fn a_window_frame_no_whole_slot_holds_is_staged_and_joined_on_the_heap() {
        let link = Arc::new(ShortSlotLink {
            lent: AtomicBool::new(false),
            slot: Mutex::new(alloc::vec![0; 16]),
            written: Mutex::new(Vec::new()),
            slots_sent: Mutex::new(0),
        });
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.batch_start(), Ok(()));
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert!(
            link.written.lock().expect("the writes").is_empty(),
            "both wait in the window's heap frame"
        );
        let counts = actions.batch_lend_counts();
        assert_eq!(
            (
                counts.heap_short_slot,
                counts.heap_no_slot,
                counts.slot_frames
            ),
            (1, 0, 0),
            "one frame opened, on the heap, for a short slot"
        );
        assert_eq!(put(&actions, b"v", false), Some(Ok(())));
        assert_eq!(
            link.written.lock().expect("the writes").len(),
            1,
            "the reliable frame left when the best-effort put came"
        );
        assert_eq!(actions.batch_flush(), Ok(()));
        let written = link.written.lock().expect("the writes");
        assert_eq!(written.len(), 2, "the two frames of the window");
        assert_eq!(super::frame_reliability(&written[0]), Reliability::Reliable);
        assert_eq!(
            super::frame_reliability(&written[1]),
            Reliability::BestEffort
        );
        drop(written);
        // A frame of one reliable put, for its length.
        assert_eq!(put(&actions, b"v", true), Some(Ok(())));
        assert_eq!(actions.batch_flush(), Ok(()));
        let written = link.written.lock().expect("the writes");
        assert_eq!(written.len(), 3, "and the frame of one put");
        assert_eq!(
            written[1].len(),
            written[2].len(),
            "a frame of one put is as long whatever its reliability"
        );
        assert!(
            written[0].len() > written[2].len(),
            "the window's reliable frame holds more than one put"
        );
        assert_eq!(
            *link.slots_sent.lock().expect("the slot sends"),
            0,
            "no slot was sent"
        );
        assert!(
            !link.lent.load(Ordering::SeqCst),
            "every short slot went back"
        );
        assert_eq!(actions.batch_lend_counts().heap_short_slot, 3);
    }
}

/// A plain put whose key is past its protocol bound is refused with the codec's error on the heap
/// path, and nothing reaches the link: the vector refuses no write, but the body refuses its
/// message, and the send answers that as a value.
#[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
#[test]
fn a_plain_put_past_its_key_bound_is_refused_and_not_sent() {
    let (actions, link) = established_bundle();
    let long = "k".repeat(usize::from(u16::MAX) + 1);
    let key = crate::named_key::NamedKey::literal(&long).expect("a key");
    let sent = actions.send_plain_put_qos(
        key,
        b"v",
        None,
        super::SendAs {
            reliable: true,
            express: false,
            priority: crate::qos::Priority::DEFAULT,
        },
    );
    assert_eq!(
        sent,
        Some(Err(crate::send_wire_error::SendWireError::Codec(
            sce_forge_runtime::codec::CodecError::LengthOutOfRange
        )))
    );
    assert_eq!(
        link.written.load(Ordering::SeqCst),
        0,
        "nothing was written"
    );
}

/// A staged reply leaves through the writer of its parts in a session that reads no owned reply (no
/// policy or namespace is installed here), whether the build counts its transports or not: one the
/// writer takes is written, and one it refuses is skipped with nothing built. The responder
/// identity of no bytes is the case the owned builder asserts against, so a refused reply that fell
/// back to the owned record would panic here.
///
/// Turned red by a `send_reply_parts` that sends a reply the writer refuses as an owned one.
#[cfg(all(feature = "codec-response", not(feature = "tx-lend-only")))]
mod staged_replies {
    use alloc::sync::Arc;
    use core::sync::atomic::Ordering;

    #[cfg(feature = "pubsub-encoding")]
    use super::established_bundle;
    use crate::policy::UnwritableReply;
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    use crate::query_sink::ReplyError;
    #[cfg(feature = "query-reply-err")]
    use crate::reply_stage::ErrParts;
    #[cfg(feature = "pubsub-encoding")]
    use crate::reply_stage::PartsBody;
    use crate::reply_stage::{AnswerParts, PartsKind, ReplyParts};
    use crate::response_sink::ResponseSink as _;
    use crate::sample::QosLevel;
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    use crate::session_actions::SentReply;

    const ANSWER: &AnswerParts<'static> = &AnswerParts::put(b"answer");

    pub(super) fn staged<'a>(
        keyexpr: &'a str,
        responder: Option<(&'a [u8], u32)>,
    ) -> ReplyParts<'a> {
        ReplyParts {
            rid: 5,
            keyexpr,
            responder,
            qos: QosLevel::DEFAULT,
            #[cfg(feature = "pubsub-ts-stack")]
            ts_stack: None,
            kind: PartsKind::Reply {
                answer: ANSWER,
                stamp: None,
            },
        }
    }

    /// [`established_bundle`] under each value of `unwritable-reply` the build's domain holds, each
    /// beside its value.
    fn under_each_value() -> impl Iterator<
        Item = (
            UnwritableReply,
            Arc<super::SessionLinkActions<super::PlainRuntime, super::StillClock>>,
            Arc<super::CountingLink>,
        ),
    > {
        use crate::policy_binding::PolicyValue as _;
        UnwritableReply::ALL
            .iter()
            .copied()
            .filter(|value| UnwritableReply::DOMAIN.contains(*value))
            .map(|value| {
                let link = Arc::new(super::CountingLink::default());
                let mut params = super::params();
                params
                    .policy
                    .select_unwritable_reply(value)
                    .expect("inside the domain");
                let actions = super::SessionLinkActions::<
                    super::PlainRuntime,
                    super::StillClock,
                >::new_generic(
                    super::sink_of(&link), params, super::StillClock
                )
                .expect("the heap has room");
                actions.enter_established();
                (value, actions, link)
            })
    }

    #[test]
    fn a_staged_reply_the_writer_refuses_is_skipped_and_one_it_takes_is_written() {
        for (unwritable, actions, link) in under_each_value() {
            actions.send_reply_parts(&staged("demo/asked", Some((&[], 1))));
            assert_eq!(
                link.written.load(Ordering::SeqCst),
                0,
                "nothing of a refused reply reaches the link, nor an Err of the identity it names"
            );
            assert_eq!(actions.unwritable_replies(), 1, "counted once");
            actions.send_reply_parts(&staged("", None));
            // An Err alone goes with no key, so the reply that names none can be answered by one.
            let answered =
                cfg!(feature = "query-reply-err") && unwritable == UnwritableReply::AnswerErr;
            assert_eq!(
                link.written.load(Ordering::SeqCst),
                usize::from(answered),
                "{unwritable:?}: what stands in the place of the reply of no key"
            );
            assert_eq!(actions.unwritable_replies(), 2, "each counted once");
            let before = link.written.load(Ordering::SeqCst);
            actions.send_reply_parts(&staged("demo/asked", Some((&[1, 2, 3, 4], 5))));
            assert_ne!(
                link.written.load(Ordering::SeqCst),
                before,
                "CONTROL: a reply the writer takes is written"
            );
            assert_eq!(
                actions.unwritable_replies(),
                2,
                "CONTROL: and is not counted"
            );
        }
    }

    /// A reply whose encoding names a schema past the protocol's `u8` length: one whose own bytes
    /// the codec refuses, after the writer of its parts took it.
    #[cfg(feature = "pubsub-encoding")]
    fn past_its_schema(schema: &[u8]) -> AnswerParts<'_> {
        AnswerParts::stated(
            PartsBody::Put(crate::byte_run::ReplyRun::of(b"answer")),
            Some(crate::reply_stage::ReplyEncoding::of(
                crate::reply_stage::EncodingParts {
                    packed_id: (5 << 1) | 1,
                    schema: Some(schema),
                },
            )),
            None,
            None,
            None,
        )
    }

    /// The reply of `answer`, of [`staged`]'s envelope.
    #[cfg(feature = "pubsub-encoding")]
    fn reply_of<'a>(answer: &'a AnswerParts<'a>) -> ReplyParts<'a> {
        ReplyParts {
            kind: PartsKind::Reply {
                answer,
                stamp: None,
            },
            ..staged("demo/asked", Some((&[1, 2, 3, 4], 5)))
        }
    }

    /// The Err a session answers the reply of `refused` by in its place: of the same envelope.
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    fn err_of(refused: ReplyParts<'_>) -> ReplyParts<'_> {
        ReplyParts {
            kind: PartsKind::Err {
                error: const {
                    &ErrParts {
                        encoding: None,
                        payload: ReplyParts::UNWRITABLE_PAYLOAD,
                    }
                },
            },
            ..refused
        }
    }

    /// A reply whose own bytes the codec refuses is counted once and answered as the session's
    /// `unwritable-reply` says: under `answer-err` by an Err in its place, written as the Err of the
    /// same envelope is, so the requester's get ends with a failure it reads; under `refuse` by
    /// nothing on the link.
    ///
    /// Turned red by a `send_reply_parts` that sends nothing under `answer-err` or an Err under
    /// `refuse`, or that sends on without counting the reply.
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    #[test]
    fn a_reply_the_codec_refuses_is_counted_and_answered_as_the_policy_says() {
        let schema = [b's'; 300];
        let answer = past_its_schema(&schema);
        let refused = reply_of(&answer);
        let (control, control_link) = established_bundle();
        control.send_reply_parts(&err_of(refused));
        assert_eq!(
            control.unwritable_replies(),
            0,
            "CONTROL: an Err that is written is not counted"
        );
        let err = control_link
            .frames
            .lock()
            .expect("no write panicked")
            .clone();
        assert_eq!(err.len(), 1, "CONTROL: the Err is one frame");
        for (unwritable, actions, link) in under_each_value() {
            actions.send_reply_parts(&refused);
            assert_eq!(
                actions.unwritable_replies(),
                1,
                "{unwritable:?}: the refused reply is counted"
            );
            let sent = link.frames.lock().expect("no write panicked").clone();
            if unwritable == UnwritableReply::AnswerErr {
                assert_eq!(sent, err, "the refused reply's place holds its Err");
            } else {
                assert!(sent.is_empty(), "nothing stands in its place");
            }
        }
    }

    /// The writer of a reply held for its link answers a reply whose own bytes it cannot write as the
    /// session's `unwritable-reply` says, counted once as the send counts it: under `answer-err` it
    /// writes the Err in its place, in the bytes the Err of the same envelope is written as; under
    /// `refuse` it refuses the reply as unwritable. A reply that does not fit the bytes it is handed
    /// is refused for room and counted nowhere, as it may be held again where there is room.
    ///
    /// Turned red by a `write_reply_parts` that refuses an unwritable reply for room, that writes
    /// its Err under `refuse`, or that counts a reply refused for room.
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    #[test]
    fn a_held_reply_the_codec_refuses_is_answered_as_the_policy_says() {
        let schema = [b's'; 300];
        let answer = past_its_schema(&schema);
        let refused = reply_of(&answer);
        let (control, _control_link) = established_bundle();
        let mut control_out = [0u8; 512];
        let err = control
            .write_reply_parts(&err_of(refused), SentReply::Own, &mut control_out)
            .expect("CONTROL: the Err is written");
        assert_eq!(control.unwritable_replies(), 0, "CONTROL: and not counted");
        for (unwritable, actions, _link) in under_each_value() {
            let mut out = [0u8; 512];
            let written = actions.write_reply_parts(&refused, SentReply::Own, &mut out);
            assert_eq!(
                actions.unwritable_replies(),
                1,
                "{unwritable:?}: the refused reply is counted"
            );
            if unwritable == UnwritableReply::AnswerErr {
                let written = written.expect("the Err in its place is written");
                assert_eq!(
                    out[..written.len],
                    control_out[..err.len],
                    "the refused reply's place holds its Err"
                );
            } else {
                assert_eq!(written, Err(ReplyError::Unwritable));
            }
        }
        let mut small = [0u8; 4];
        assert_eq!(
            control.write_reply_parts(
                &staged("demo/asked", Some((&[1, 2, 3, 4], 5))),
                SentReply::Own,
                &mut small
            ),
            Err(ReplyError::NoRoom),
            "a reply past the bytes it is handed"
        );
        assert_eq!(control.unwritable_replies(), 0, "is not counted");
    }

    /// The Err in a reply's place is written for a sender that holds it in the bytes the Err of the
    /// same envelope is written as, and counted nowhere, as the send that put it there counted the
    /// reply.
    ///
    /// Turned red by a `write_reply_parts` that counts a reply whose Err went to the link.
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    #[test]
    fn a_held_err_in_place_is_written_and_not_counted_again() {
        let schema = [b's'; 300];
        let answer = past_its_schema(&schema);
        let refused = reply_of(&answer);
        for (unwritable, actions, _link) in under_each_value() {
            let (mut out, mut control_out) = ([0u8; 512], [0u8; 512]);
            let written = actions.write_reply_parts(&refused, SentReply::ErrInPlace, &mut out);
            let control = actions
                .write_reply_parts(&err_of(refused), SentReply::Own, &mut control_out)
                .expect("CONTROL: the Err is written");
            // No send names an Err in place under `refuse`, so its writer has none to write.
            if unwritable == UnwritableReply::AnswerErr {
                let written = written.expect("the Err in its place is written");
                assert_eq!(
                    out[..written.len],
                    control_out[..control.len],
                    "the Err of the reply's envelope"
                );
            } else {
                assert_eq!(written, Err(ReplyError::Unwritable));
            }
            assert_eq!(actions.unwritable_replies(), 0, "and nothing is counted");
        }
    }

    /// A send names what went to the link: the reply's own parts, or for a reply whose own bytes it
    /// could not write the Err in its place under `answer-err`, and the refusal where that Err could
    /// not be written either or under `refuse`. Such a reply is counted once. What a caller holding a
    /// reply for its link holds.
    ///
    /// Turned red by a `send_reply_or_err` that names the refused reply's own parts, that sends an
    /// Err under `refuse`, or that counts a reply and its Err twice.
    #[cfg(all(feature = "query-reply-err", feature = "pubsub-encoding"))]
    #[test]
    fn a_send_names_what_went_to_the_link() {
        let schema = [b's'; 300];
        for (unwritable, actions, _link) in under_each_value() {
            assert_eq!(
                actions.send_reply_or_err(&staged("demo/asked", Some((&[1, 2, 3, 4], 5)))),
                Ok(SentReply::Own),
                "a reply it writes goes as its own"
            );
            assert_eq!(
                actions.send_reply_or_err(&reply_of(&past_its_schema(&schema))),
                if unwritable == UnwritableReply::AnswerErr {
                    Ok(SentReply::ErrInPlace)
                } else {
                    Err(ReplyError::Unwritable)
                },
                "what answers a reply it cannot write"
            );
            assert_eq!(
                actions.send_reply_or_err(&staged("demo/asked", Some((&[], 1)))),
                Err(ReplyError::Unwritable),
                "neither the reply of no identity nor its Err"
            );
            assert_eq!(actions.unwritable_replies(), 2, "each counted once");
        }
    }

    /// A reply of a buffer of shared memory that names no key, on a link that takes the buffer as its
    /// descriptor, cannot be built, so it is answered as any reply the session cannot write: counted
    /// once, and the Err in its place or the refusal, the reference taken for its receiver given
    /// back. The CONTROL is the same reply under a key, which leaves and keeps its reference. Turned
    /// red by a `send_reply_as_descriptor` that tells a reply it could not build as sent.
    #[cfg(all(
        feature = "session-extshm",
        feature = "query-queryable",
        feature = "codec-frame",
        feature = "query-reply-err",
        feature = "pubsub-encoding"
    ))]
    #[test]
    fn a_shared_memory_reply_that_cannot_be_built_is_answered_as_the_policy_says() {
        use crate::extshm::send_test_support::FakeSendBuffer;
        use crate::extshm::ShmSendHandle;
        let (buffer, reservations) = FakeSendBuffer::new(b"hello shm!!");
        let handle = ShmSendHandle::new(buffer);
        let answer = AnswerParts::stated(PartsBody::Shared(&handle), None, None, None, None);
        let shared = |keyexpr| ReplyParts {
            kind: PartsKind::Reply {
                answer: &answer,
                stamp: None,
            },
            ..staged(keyexpr, None)
        };
        for (at, (unwritable, actions, _link)) in under_each_value().enumerate() {
            actions.set_shm_offer(true);
            actions.negotiate_shm_against_peer(true);
            assert_eq!(
                actions.send_reply_or_err(&shared("demo/asked")),
                Ok(SentReply::Own),
                "CONTROL: {unwritable:?}: a reply that can be built"
            );
            assert_eq!(
                actions.send_reply_or_err(&shared("")),
                if unwritable == UnwritableReply::AnswerErr {
                    Ok(SentReply::ErrInPlace)
                } else {
                    Err(ReplyError::Unwritable)
                },
                "what answers a reply of no key"
            );
            assert_eq!(actions.unwritable_replies(), 1, "counted once");
            assert_eq!(
                reservations.counts(),
                (2 * (at + 1), at + 1, at + 1),
                "one reference kept by the reply that left, one given back"
            );
        }
    }

    /// A reply of a buffer of shared memory is counted once on the handoff of the link it leaves on,
    /// in the band of its own QoS, since the peer lowers that counter for each slice it maps; one that
    /// does not leave is given back. The CONTROL is a reply of bytes, which opens no transaction. Turned
    /// red by a `send_response_admitted` that opens none for the reply: the peer lowers a counter that
    /// never counted it, and the chunk is kept confirmed by nobody while it travels.
    #[cfg(all(
        feature = "session-extshm",
        feature = "query-queryable",
        feature = "codec-frame",
        feature = "pubsub-encoding"
    ))]
    #[test]
    fn a_shared_memory_reply_is_counted_on_the_link_it_leaves_on() {
        use crate::extshm::send_test_support::FakeSendBuffer;
        use crate::extshm::{ShmSendHandle, ShmTxHandoff, ShmTxTransaction, SHM_PRIORITY_BANDS};
        use alloc::boxed::Box;
        use alloc::vec::Vec;

        /// Each transaction opened on the handoff: its band, the slices declared in it, and
        /// whether it was committed.
        type Opened = Arc<wz_host_sync::Mutex<Vec<(usize, usize, bool)>>>;

        struct Counted(Opened);
        struct One(Opened, usize);

        impl ShmTxHandoff for Counted {
            fn counters(&self) -> [u16; SHM_PRIORITY_BANDS] {
                [0; SHM_PRIORITY_BANDS]
            }
            fn begin(&self, band: usize) -> Box<dyn ShmTxTransaction> {
                let mut opened = self.0.lock();
                opened.push((band, 0, false));
                Box::new(One(self.0.clone(), opened.len() - 1))
            }
        }

        impl ShmTxTransaction for One {
            fn on_tx(&mut self, _descriptor: &[u8]) {
                self.0.lock()[self.1].1 += 1;
            }
            fn commit(self: Box<Self>) {
                self.0.lock()[self.1].2 = true;
            }
        }

        let (buffer, _reservations) = FakeSendBuffer::new(b"hello shm!!");
        let handle = ShmSendHandle::new(buffer);
        let answer = AnswerParts::stated(PartsBody::Shared(&handle), None, None, None, None);
        let shared = |qos| ReplyParts {
            qos,
            kind: PartsKind::Reply {
                answer: &answer,
                stamp: None,
            },
            ..staged("demo/asked", None)
        };
        let opened = Opened::default();
        let (actions, _link) = established_bundle();
        let (unopened, _unopened_link) = super::bundle();
        for actions in [&actions, &unopened] {
            actions.set_shm_offer(true);
            actions.negotiate_shm_against_peer(true);
            let counted: Arc<dyn ShmTxHandoff> = Arc::new(Counted(opened.clone()));
            assert!(actions.link.tx.replace_shm_handoff(Some(counted)).is_none());
        }

        actions.send_reply_parts(&staged("demo/asked", None));
        assert!(
            opened.lock().is_empty(),
            "CONTROL: a reply of bytes names no slice"
        );
        let background = QosLevel::DEFAULT.with_priority(crate::qos::Priority::Background);
        actions.send_reply_parts(&shared(QosLevel::DEFAULT));
        actions.send_reply_parts(&shared(background));
        // A link that is not established sends no reply.
        unopened.send_reply_parts(&shared(QosLevel::DEFAULT));
        let data = crate::qos::Priority::DEFAULT.wire_byte() as usize;
        let behind = crate::qos::Priority::Background.wire_byte() as usize;
        assert_eq!(
            *opened.lock(),
            [(data, 1, true), (behind, 1, true), (data, 1, false)],
            "one slice each, in the reply's own band, kept only for a reply that left"
        );
    }

    /// A build that writes no Err counts a reply whose own bytes the codec refuses and sends
    /// nothing of it.
    ///
    /// Turned red by a `send_reply_parts` that does not count such a reply.
    #[cfg(all(not(feature = "query-reply-err"), feature = "pubsub-encoding"))]
    #[test]
    fn a_reply_the_codec_refuses_is_counted_where_no_err_is_written() {
        let schema = [b's'; 300];
        let (actions, link) = established_bundle();
        actions.send_reply_parts(&reply_of(&past_its_schema(&schema)));
        assert_eq!(
            actions.unwritable_replies(),
            1,
            "the refused reply is counted"
        );
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            0,
            "nothing of it is sent"
        );
    }

    /// An Err leaves with the query's key under `reply-err-key` = `query-key` and with none under
    /// `empty`, the session's value read where the reply is written: the frame of the second is
    /// shorter by the key's length and its text, and holds no byte of the key. Turned red by a
    /// `send_reply_parts` that writes the parts as staged whatever the session's value.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_leaves_with_the_key_the_sessions_policy_names() {
        use crate::policy::ReplyErrKey;
        let key = "demo/asked/err";
        let frame_for = |value: ReplyErrKey| {
            let link = Arc::new(super::CountingLink::default());
            let mut params = super::params();
            params
                .policy
                .select_reply_err_key(value)
                .expect("the policy's domain holds every value");
            let actions =
                super::SessionLinkActions::<super::PlainRuntime, super::StillClock>::new_generic(
                    super::sink_of(&link),
                    params,
                    super::StillClock,
                )
                .expect("the heap has room");
            actions.enter_established();
            actions.send_reply_parts(&ReplyParts {
                kind: PartsKind::Err {
                    error: &ErrParts {
                        encoding: None,
                        payload: b"refused",
                    },
                },
                ..staged(key, None)
            });
            let frames = link.frames.lock().expect("no write panicked").clone();
            assert_eq!(frames.len(), 1, "{value:?}: one frame");
            frames[0].clone()
        };
        let keyed = frame_for(ReplyErrKey::QueryKey);
        let keyless = frame_for(ReplyErrKey::Empty);
        let holds_key = |frame: &[u8]| frame.windows(key.len()).any(|at| at == key.as_bytes());
        assert!(
            holds_key(&keyed),
            "CONTROL: query-key carries the query's key"
        );
        assert!(!holds_key(&keyless), "empty carries none of it");
        assert_eq!(keyed.len() - keyless.len(), 1 + key.len());
    }

    /// An Err of an express query goes on the band, and with the express bit, of the QoS it names:
    /// the query's under `reply-err-qos` = `query`, and its own, which is not express, under
    /// `data-block`. The reply held for its link names that QoS for its send, and the one sent at
    /// once waits in the open batch or leaves at once as that QoS says. Turned red by a
    /// `dispatch_reply_parts` or a `write_reply_into` that reads the QoS of the parts as staged.
    #[cfg(feature = "query-reply-err")]
    #[test]
    fn an_err_goes_on_the_band_of_the_qos_it_names() {
        use crate::policy::ReplyErrQos;
        use crate::policy_binding::PolicyValue as _;
        use crate::qos::{CongestionControl, Priority};
        let asked = QosLevel::from_parts(Priority::RealTime, CongestionControl::Drop, true);
        let err = ReplyParts {
            qos: asked,
            kind: PartsKind::Err {
                error: &ErrParts {
                    encoding: None,
                    payload: b"refused",
                },
            },
            ..staged("demo/asked", None)
        };
        let mut judged = 0;
        for (value, named) in [
            (ReplyErrQos::DataBlock, ReplyParts::DATA_BLOCK_ERR_QOS),
            (ReplyErrQos::Query, asked),
        ] {
            if !ReplyErrQos::DOMAIN.contains(value) {
                continue;
            }
            judged += 1;
            let link = Arc::new(super::CountingLink::default());
            let mut params = super::params();
            params
                .policy
                .select_reply_err_qos(value)
                .expect("inside the domain");
            let actions =
                super::SessionLinkActions::<super::PlainRuntime, super::StillClock>::new_generic(
                    super::sink_of(&link),
                    params,
                    super::StillClock,
                )
                .expect("the heap has room");
            actions.enter_established();
            let mut out = [0u8; 64];
            let written = actions
                .write_reply_parts(&err, crate::session_actions::SentReply::Own, &mut out)
                .expect("the Err is written");
            assert_eq!(written.qos, named, "{value:?}: held for its link");
            #[cfg(feature = "transport-batching")]
            {
                assert_eq!(actions.batch_start(), Ok(()));
                actions.send_reply_parts(&err);
                assert_eq!(
                    link.written.load(Ordering::SeqCst),
                    usize::from(named.is_express()),
                    "{value:?}: an Err that is not express waits in the batch"
                );
            }
        }
        assert!(judged >= 1, "the build's domain holds a value");
    }

    /// A staged reply written from its parts is counted once, as the owned reply of the same parts
    /// is counted by a session that sends that record: one network message, one reply in the space
    /// of the key it is stamped with, by its payload.
    ///
    /// Turned red by a `send_reply_parts` that hands its dispatch no class
    /// (`NetworkStatsClass::unread` there), or by a class of the parts that reads another space or
    /// another payload than the owned reply's (`network_message::reply_parts_stats_class`).
    #[cfg(feature = "transport-stats")]
    #[test]
    fn a_staged_reply_is_counted_once_as_its_owned_reply_is() {
        use super::counted_as;
        use crate::stats::{StatMessage, StatSpace};
        for (keyexpr, space) in [
            ("demo/asked", StatSpace::User),
            ("@/demo/asked", StatSpace::Admin),
        ] {
            let parts = staged(keyexpr, Some((&[1, 2, 3, 4], 5)));
            let lent = counted_as(StatMessage::Reply, space, |actions| {
                actions.send_reply_parts(&parts);
            });
            let owned = counted_as(StatMessage::Reply, space, |actions| {
                let response = crate::query::QueryReply::from_parts(&parts)
                    .into_response()
                    .expect("the owned reply");
                actions.send_response(response);
            });
            assert_eq!(lent, owned, "{keyexpr}: counted as its owned reply is");
            assert_eq!(
                lent,
                (1, 1, b"answer".len()),
                "{keyexpr}: one reply in its key's space, by its payload"
            );
        }
    }
}

/// A Put or a Del written from its parts is sent so by a session that counts, and is counted once,
/// as the owned Push of the same parts is counted by a session that sends that message: one network
/// message, one of its kind in the space of its key, by its payload and its attachment as far as
/// the build writes it.
#[cfg(all(
    feature = "transport-stats",
    feature = "codec-push",
    feature = "transport-tx-lend",
    not(feature = "tx-lend-only")
))]
mod counted_publications {
    use alloc::boxed::Box;

    use super::counted_as;
    use crate::metadata::PushMetadata;
    use crate::named_key::NamedKey;
    use crate::network_message::NetworkMessage;
    use crate::push_build::{build_push_del_literal_with_meta, build_push_literal_with_meta};
    use crate::qos::Priority;
    use crate::sample::{EncodingRef, SampleKind, TimestampHint};
    use crate::session_actions::{EgressAsk, Probed, PushAsk, PushParts, PushPromise, SendAs};
    use crate::stats::{StatMessage, StatSpace};

    const SEND: SendAs = SendAs {
        reliable: true,
        express: true,
        priority: Priority::DEFAULT,
    };

    /// Turned red by a `put_by` or a `promise_push` that declines a publication where the counters
    /// are built (its answer is `None` there), or by one that hands its dispatch a class of another
    /// kind, space or payload than the owned Push's.
    #[test]
    fn a_publication_sent_from_its_parts_is_counted_once_as_its_owned_push_is() {
        let stamp = TimestampHint::new(0x1234, &[7; 16]).expect("an id of sixteen bytes");
        let bare = PushMetadata::default();
        let stamped = PushMetadata {
            timestamp: Some(&stamp),
            ..PushMetadata::default()
        };
        let encoded = PushMetadata {
            encoding: Some(EncodingRef {
                packed_id: 42 << 1,
                schema: None,
            }),
            ..PushMetadata::default()
        };
        let attached = PushMetadata {
            timestamp: Some(&stamp),
            attachment: Some(b"attached"),
            ..PushMetadata::default()
        };
        // The attachment counts where the build writes it.
        let attachment = if cfg!(feature = "pubsub-attachment") {
            "attached".len()
        } else {
            0
        };
        let value: &[u8] = b"payload";
        let cases = [
            (SampleKind::Put, &stamped, value.len()),
            (SampleKind::Put, &encoded, value.len()),
            (SampleKind::Put, &attached, value.len() + attachment),
            (SampleKind::Del, &bare, 0),
            (SampleKind::Del, &attached, attachment),
        ];
        for (text, space) in [
            ("demo/told", StatSpace::User),
            ("@/demo/told", StatSpace::Admin),
        ] {
            let key = NamedKey::literal(text).expect("a key");
            for (kind, meta, bytes) in cases {
                let (message, value) = match kind {
                    SampleKind::Put => (StatMessage::Put, value),
                    SampleKind::Del => (StatMessage::Del, b"".as_slice()),
                };
                let parts = PushParts {
                    kind,
                    value: crate::byte_run::RunRef::of(value),
                    meta,
                };
                let case = (text, kind, bytes);
                let sent = counted_as(message, space, |actions| {
                    assert_eq!(
                        actions.send_put(key, parts, SEND, PushAsk::Send(EgressAsk::Admission)),
                        Some(Ok(Probed::Sent)),
                        "{case:?}: sent from its parts"
                    );
                });
                let promised = counted_as(message, space, |actions| {
                    let Some(Ok(PushPromise::Held(mut room))) =
                        actions.promise_push(key, parts, SEND, EgressAsk::Admission)
                    else {
                        panic!("{case:?}: promised from its parts");
                    };
                    assert_eq!(
                        actions.send_promised_push(key, parts, &mut room),
                        Some(Ok(Probed::Sent)),
                        "{case:?}: sent under its promise"
                    );
                });
                let owned = counted_as(message, space, |actions| {
                    let push = match kind {
                        SampleKind::Put => build_push_literal_with_meta(text, value, meta),
                        SampleKind::Del => build_push_del_literal_with_meta(text, meta),
                    }
                    .expect("the owned Push");
                    assert_eq!(
                        actions.send_network_message_asked(
                            NetworkMessage::Push(Box::new(push)),
                            SEND.reliable,
                            SEND.express,
                            SEND.priority,
                            EgressAsk::Admission,
                        ),
                        Ok(())
                    );
                });
                assert_eq!(sent, owned, "{case:?}: counted as its owned Push is");
                assert_eq!(promised, owned, "{case:?}: so is one under a promise");
                assert_eq!(sent, (1, 1, bytes), "{case:?}: one in its key's space");
            }
        }
    }
}

/// A get written from its parts is counted once, as the owned `Request` of the same parts is
/// counted by a session that sends that message: one network message, one query in the space of
/// its key, by the payload of its value and its attachment as far as the build writes them.
///
/// Turned red by a `send_get_parts` that hands its dispatch no class (`NetworkStatsClass::unread`
/// there), or by a get class that reads a declared key's space from another table than the owned
/// send resolves it through (`SessionLinkActions::with_outbound_mapping`).
#[cfg(all(
    feature = "transport-stats",
    feature = "request-query",
    feature = "storage-profile",
    not(feature = "tx-lend-only")
))]
mod counted_gets {
    use super::{counted_as, PlainRuntime, StillClock};
    use crate::query_parts::{GetParts, QueryParts};
    use crate::reply_stage::EncodingParts;
    use crate::session_actions::SessionLinkActions;
    use crate::stats::{StatMessage, StatSpace};
    use crate::wire_key::WireKey;

    /// What `parts` adds to the counters of a session that sends them as they are and of one that
    /// sends their owned `Request`, each prepared by `prepare` first.
    fn both_ways(
        parts: GetParts<'_>,
        space: StatSpace,
        prepare: impl Fn(&SessionLinkActions<PlainRuntime, StillClock>),
    ) -> [(usize, usize, usize); 2] {
        let lent = counted_as(StatMessage::Query, space, |actions| {
            prepare(actions);
            assert_eq!(actions.send_get_parts(parts), Ok(()), "{parts:?}");
        });
        let owned = counted_as(StatMessage::Query, space, |actions| {
            prepare(actions);
            let request = parts
                .owned_request(actions.query_form())
                .expect("the owned request");
            assert_eq!(actions.dispatch_request(request, true), Ok(()), "{parts:?}");
        });
        [lent, owned]
    }

    #[test]
    fn a_get_sent_from_its_parts_is_counted_once_as_its_owned_request_is() {
        let query = QueryParts {
            value: Some((
                EncodingParts {
                    packed_id: 0,
                    schema: None,
                },
                b"payload".as_slice(),
            )),
            attachment: b"attached",
            ..QueryParts::PLAIN
        };
        // The value and the attachment count where the build writes them.
        let value = if cfg!(feature = "query-value") {
            "payload".len()
        } else {
            0
        };
        let attachment = if cfg!(feature = "query-attachment") {
            "attached".len()
        } else {
            0
        };
        for (key, space) in [
            (WireKey::literal("demo/asked"), StatSpace::User),
            (WireKey::literal("@/demo/asked"), StatSpace::Admin),
        ] {
            let parts = GetParts {
                rid: 3,
                key: key.expect("a literal"),
                query: &query,
            };
            let [lent, owned] = both_ways(parts, space, |_| {});
            assert_eq!(lent, owned, "{parts:?}: counted as its owned Request is");
            assert_eq!(
                lent,
                (1, 1, value + attachment),
                "{parts:?}: one query in its key's space, by its payload"
            );
        }
    }

    /// A get whose key is named by a declaration of the session's own is counted in the space of
    /// the declared key, read where the declaration lies, as the owned send resolves it. A build
    /// whose session keeps its declarations off the link (`session-keeps-keyexprs`) resolves
    /// neither, and counts both in the user space.
    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn a_get_named_by_a_declaration_is_counted_in_the_declared_keys_space() {
        let parts = GetParts {
            rid: 3,
            key: WireKey::from_parts(5, Some("/asked")).expect("an id and a suffix"),
            query: &QueryParts::PLAIN,
        };
        let space = if cfg!(feature = "session-keeps-keyexprs") {
            StatSpace::User
        } else {
            StatSpace::Admin
        };
        let [lent, owned] = both_ways(parts, space, |actions| {
            actions.with_facts(|facts| facts.own_keyexprs.sent_declaration(5, "@/demo"));
        });
        assert_eq!(lent, owned, "counted as its owned Request is");
        assert_eq!(lent, (1, 1, 0), "one query in the declared key's space");
    }
}

/// The session's facts are one row under one lock: what a door writes is what the whole row reads,
/// and a reopen empties the handshake's part of it and keeps what is not the handshake's.
mod facts_lock {
    use super::{bundle, bundle_asking_peers, holds_in};

    #[test]
    fn a_fact_written_through_its_door_is_read_in_the_one_row() {
        let (actions, _link) = bundle();
        actions.fact_peer_whatami(|slot| *slot = Some(2));
        actions.fact_cookie_nonce(|slot| *slot = Some(7));
        let (whatami, nonce) =
            actions.with_facts(|facts| (facts.handshake.peer_whatami, facts.cookie_nonce));
        assert_eq!(whatami, Some(2), "the handshake's row");
        assert_eq!(nonce, Some(7), "the session's row");
    }

    /// What the handshake told of the peer is read in one hold, each fact as its own door reads
    /// it, and what is read off it answers as the reads that take the lock themselves. CONTROL:
    /// before the handshake nothing of the peer is read. Turned red by a read of the peer's facts
    /// that takes the lock once per fact, or that reads a fact off another slot.
    #[test]
    fn the_peers_facts_are_read_in_one_hold() {
        use crate::extbound::Bound;
        use crate::peer_init_caps::PeerInitCaps;
        use crate::session_actions::PeerFacts;
        let (actions, _link) = bundle();
        assert_eq!(actions.peer_facts(), PeerFacts::default(), "CONTROL");
        let peer_role = crate::WhatAmI::Peer.to_wire();
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0C; 4].into()));
        actions.fact_peer_whatami(|slot| *slot = Some(peer_role));
        actions.fact_peer_remote_bound(|slot| *slot = Some(Bound::South));
        actions.set_peer_init_caps(Some(PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size: 1024,
        }));
        let mut peer = PeerFacts::default();
        assert_eq!(holds_in(|| peer = actions.peer_facts()), 1, "one hold");
        assert!(peer.zid.is_some(), "the zid the handshake told");
        assert_eq!(peer.zid, actions.peer_session_zid(), "the zid's own door");
        assert_eq!(peer.whatami, Some(peer_role), "the role");
        assert_eq!(peer.remote_bound, Some(Bound::South), "the bound");
        assert_eq!(
            peer.init_caps,
            actions.fact_inbound_peer_init_caps(|slot| *slot),
            "the capabilities"
        );
        assert!(
            peer.init_caps.is_some(),
            "the capabilities the INIT carried"
        );
        assert_eq!(
            actions.batch_mtu_of(&peer),
            actions.negotiated_batch_mtu(),
            "the budget read off the facts read already"
        );
        let mut hat = None;
        assert_eq!(
            holds_in(|| hat = actions.meets_remote_as_peer_hat()),
            1,
            "the role and the bound in one hold"
        );
        assert!(hat.is_some(), "the role arrived");
        assert_eq!(hat, actions.meets_as_peer_hat(&peer), "the same rule");
    }

    /// A peer's session carries a liveliness subscriber's Interest and its end to the link of a
    /// router and none to a client's, a liveliness get to a peer's and none to a client's, and,
    /// under zenoh's values of its two policies, a write filter's Interest and an end to no peer
    /// beside it, though a get still: read off its own role, the one the handshake told of the
    /// link's peer, the session's policies and what each asks (`InterestAsk::sent`). CONTROL: a
    /// link whose peer's role has not arrived carries each. A client gateway that told the peer
    /// it holds it south is asked each, and a peer this one holds south by its own partition none,
    /// the role, both bounds and the policies read in one hold. Turned red by `carries_interest`
    /// reading the session's own role as the peer's, no role as a client's, the roles without the
    /// bounds the handshake told or the build's policies for the session's, or by
    /// `InterestAsk::sent` reading no kind or no end.
    #[test]
    fn a_peers_session_asks_a_clients_link_nothing() {
        use crate::extbound::Bound;
        use crate::interest_build::{InterestAsk, InterestKinds};
        use crate::policy::{PeerAsksPeersEntities, PeerEndsAsksOnPeers};
        use crate::WhatAmI;
        let subscriber = InterestAsk::tokens(false, true);
        let get = InterestAsk::tokens(true, false);
        let filter = InterestAsk {
            kinds: InterestKinds::SUBSCRIBERS,
            current: true,
            future: true,
            aggregate: false,
        };
        let (actions, _link) = bundle();
        assert_eq!(actions.params.whatami, WhatAmI::Peer, "a peer's session");
        for ask in [subscriber, get, filter, InterestAsk::FINAL] {
            assert!(
                actions.carries_interest(ask.sent()),
                "CONTROL: no role arrived, {ask:?}"
            );
        }
        for (peer, ask, carried) in [
            (WhatAmI::Router, subscriber, true),
            (WhatAmI::Router, InterestAsk::FINAL, true),
            (WhatAmI::Peer, get, true),
            (WhatAmI::Peer, filter, true),
            (WhatAmI::Client, subscriber, false),
            (WhatAmI::Client, get, false),
            (WhatAmI::Client, InterestAsk::FINAL, false),
        ] {
            actions.fact_peer_whatami(|slot| *slot = Some(peer.to_wire()));
            assert_eq!(
                actions.carries_interest(ask.sent()),
                carried,
                "a peer meeting {peer:?}, {ask:?}"
            );
        }
        let (zenohs, _link) =
            bundle_asking_peers(PeerAsksPeersEntities::Never, PeerEndsAsksOnPeers::Never);
        zenohs.fact_peer_whatami(|slot| *slot = Some(WhatAmI::Peer.to_wire()));
        for (ask, carried) in [
            (filter, false),
            (subscriber, false),
            (InterestAsk::FINAL, false),
            (get, true),
        ] {
            assert_eq!(
                zenohs.carries_interest(ask.sent()),
                carried,
                "a peer meeting a peer under zenoh's values, {ask:?}"
            );
        }
        actions.fact_peer_whatami(|slot| *slot = Some(WhatAmI::Client.to_wire()));
        actions.fact_peer_remote_bound(|slot| *slot = Some(Bound::South));
        for ask in [subscriber, get, filter, InterestAsk::FINAL] {
            let mut carried = false;
            assert_eq!(
                holds_in(|| carried = actions.carries_interest(ask.sent())),
                1,
                "one hold, {ask:?}"
            );
            assert!(
                carried,
                "a client gateway that holds the peer south, {ask:?}"
            );
        }
        actions.fact_peer_remote_bound(|slot| *slot = None);
        actions.fact_peer_whatami(|slot| *slot = Some(WhatAmI::Peer.to_wire()));
        actions.fact_local_remote_bound(|slot| *slot = Some(Bound::South));
        for ask in [subscriber, get, filter, InterestAsk::FINAL] {
            assert!(
                !actions.carries_interest(ask.sent()),
                "a peer this one holds south, {ask:?}"
            );
        }
    }

    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopen_empties_the_handshake_row_and_keeps_the_cookie_nonce() {
        let (actions, _link) = bundle();
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0A; 4].into()));
        actions.fact_cookie_nonce(|slot| *slot = Some(7));
        actions.reset_for_reopen(actions.kernel_peer());
        let (zid, nonce) =
            actions.with_facts(|facts| (facts.handshake.remote_peer_zid, facts.cookie_nonce));
        assert_eq!(zid, None, "a handshake fact is the transport's, and goes");
        assert_eq!(
            nonce,
            Some(7),
            "the nonce survives to be drawn over at the next InitAck"
        );
    }

    /// Every fact the closed transport's handshake took is cleared in the reopen's one hold,
    /// and the reopened link takes no data send, and holds no send limits, until it is
    /// established again.
    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopen_clears_every_handshake_fact_and_closes_the_data_send_gate() {
        let (actions, _link) = bundle();
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0B; 4].into()));
        actions.fact_peer_whatami(|slot| *slot = Some(1));
        actions.set_peer_init_caps(Some(crate::peer_init_caps::PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size: 1024,
        }));
        actions.enter_established();
        assert!(actions.link.tx.transport_available.is_open(), "established");
        #[cfg(feature = "codec-push")]
        assert!(
            actions.negotiated_tx_limits().is_some(),
            "the send limits are settled at establishment"
        );
        actions.reset_for_reopen(actions.kernel_peer());
        let (zid, whatami, caps) = actions.with_facts(|facts| {
            (
                facts.handshake.remote_peer_zid,
                facts.handshake.peer_whatami,
                facts.handshake.inbound_peer_init_caps,
            )
        });
        assert_eq!(zid, None, "the routing zid is the closed transport's");
        assert_eq!(whatami, None, "the role is the closed transport's");
        assert_eq!(caps, None, "the capabilities are the closed transport's");
        assert!(
            !actions.link.tx.transport_available.is_open(),
            "the reopened link waits for its establishment"
        );
        #[cfg(feature = "codec-push")]
        assert_eq!(
            actions.negotiated_tx_limits(),
            None,
            "the send limits are the closed transport's"
        );
    }

    /// A data send is refused until the link is established; once it is, the send leaves with
    /// the limits settled from the capabilities the handshake wrote, which a write after
    /// establishment does not move until the link is established again. Turned red by a gate
    /// open at construction, or by limits read from the capabilities at each send.
    #[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
    #[test]
    fn data_leaves_only_an_established_link_with_the_limits_it_was_established_with() {
        use crate::peer_init_caps::PeerInitCaps;
        use crate::send_wire_error::SendWireError;
        let caps = |batch_size| PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size,
        };
        let (actions, link) = bundle();
        assert_eq!(
            actions.send_push_literal("a/b", b"x", true),
            Err(SendWireError::TransportUnavailable),
            "a send before establishment is refused"
        );
        assert_eq!(
            link.written.load(core::sync::atomic::Ordering::SeqCst),
            0,
            "and reaches no link"
        );
        assert_eq!(
            actions.negotiated_tx_limits(),
            None,
            "no limits are settled yet"
        );

        actions.set_peer_init_caps(Some(caps(512)));
        actions.enter_established();
        let settled = actions.negotiated_tx_limits();
        assert_eq!(
            settled,
            Some((
                actions.negotiated_batch_mtu() - actions.batch_envelope_bytes(),
                actions.negotiated_sn_mask()
            )),
            "settled from the capabilities the handshake wrote"
        );
        assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));

        actions.set_peer_init_caps(Some(caps(256)));
        assert_eq!(
            actions.negotiated_tx_limits(),
            settled,
            "a write after establishment waits for the next establishment"
        );
        actions.enter_established();
        assert_eq!(
            actions.negotiated_tx_limits().map(|(budget, _)| budget),
            Some(actions.negotiated_batch_mtu() - actions.batch_envelope_bytes()),
            "established again, the limits are the new capabilities'"
        );
        assert_ne!(actions.negotiated_tx_limits(), settled);
    }

    /// A link no handshake runs over takes a data send once it is opened without one, with the
    /// limits the session's own advertisement sets, and is not established. Turned red by a door
    /// that leaves the gate shut (the send refused), settles no limits (`None`), or stamps the
    /// establishment.
    #[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
    #[test]
    fn a_link_opened_without_a_handshake_sends_with_its_own_limits_unestablished() {
        let (actions, _link) = bundle();
        actions.open_without_handshake();
        let limits = actions
            .negotiated_tx_limits()
            .expect("opening without a handshake settles the limits");
        assert_eq!(
            limits,
            (
                actions.negotiated_batch_mtu() - actions.batch_envelope_bytes(),
                actions.negotiated_sn_mask()
            ),
            "settled from the session's own advertisement"
        );
        assert_ne!(limits.0, 0, "a frame has room");
        assert_eq!(actions.send_push_literal("a/b", b"x", true), Ok(()));
        assert!(!actions.is_established(), "no handshake ran");
    }

    /// The OpenAck the step awaits is taken, the peer's lease and bound in one hold; a session that
    /// does not read the region extensions takes no bound. Turned red by an admission that writes
    /// the bound in a hold of its own.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn an_admitted_open_ack_takes_the_lease_and_the_bound_in_one_hold() {
        use crate::extbound::{encode_remote_bound_ext, peer_remote_bound, Bound};
        let (actions, _link) = bundle();
        let bound = peer_remote_bound(&[encode_remote_bound_ext(Bound::South)]);
        let mut admitted = None;
        let holds = holds_in(|| {
            admitted = Some(actions.admit_open_ack(actions.kernel_peer(), 5, 10, bound))
        });
        assert_eq!(admitted, Some(true));
        assert_eq!(
            holds, 1,
            "the OpenAck is judged and taken in one hold of the facts"
        );
        let (lease, bound) = actions.with_facts(|facts| {
            (
                actions.fact_peer_open_lease_ms(|slot| *slot),
                facts.handshake.peer_remote_bound,
            )
        });
        assert_eq!(lease, Some(5), "the lease the OpenAck advertised");
        assert_eq!(
            bound,
            actions.reads_handshake_regions().then_some(Bound::South),
            "the bound the OpenAck announced, where the session reads it"
        );
    }

    /// An awaited OpenAck whose remote bound is present and invalid refuses the handshake and
    /// takes nothing: neither its lease nor a bound is written. A session that does not read the region
    /// extensions passes the entry over and takes the OpenAck, as zenoh-pico's transport, which has
    /// none. Turned red by an admission that judges a bound it does not read, or takes one it
    /// refused.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn an_awaited_open_ack_with_an_invalid_bound_takes_nothing() {
        use crate::extbound::{peer_remote_bound, InvalidBound, REMOTE_BOUND_EXT_HEADER};
        use crate::transport_profile::{ExtEntryOwned, ExtEntryOwnedVariant};
        for reads in [true, false] {
            let (actions, _link) = super::bundle_reading_regions(reads);
            let invalid = [ExtEntryOwned {
                header: REMOTE_BOUND_EXT_HEADER,
                body: ExtEntryOwnedVariant::CodecZenohExtZint(wz_codecs::ext_zint::ExtZint {
                    value: 2,
                }),
            }];
            let bound = peer_remote_bound(&invalid);
            assert_eq!(bound, Err(InvalidBound(2)), "a bound of 2 is neither bound");
            let reading = actions.reads_handshake_regions();
            assert_eq!(reading, reads && cfg!(feature = "handshake-regions"));
            assert_eq!(
                actions.admit_open_ack(actions.kernel_peer(), 5, 10, bound),
                !reading,
                "reads: {reads}"
            );
            let (lease, bound) = actions.with_facts(|facts| {
                (
                    actions.fact_peer_open_lease_ms(|slot| *slot),
                    facts.handshake.peer_remote_bound,
                )
            });
            assert_eq!(
                lease,
                (!reading).then_some(5),
                "only a taken OpenAck adopts its lease"
            );
            assert_eq!(bound, None, "no bound is written either way");
        }
    }

    /// The chain-boundary markers are read off the negotiated patch level: none before an Init
    /// set one, and the level that has them once it is negotiated.
    #[test]
    fn the_fragment_markers_follow_the_negotiated_patch() {
        let (actions, _link) = bundle();
        assert!(
            !actions.fragmentation_markers_negotiated(),
            "no level negotiated reads as no markers"
        );
        actions.fact_negotiated_patch(|slot| *slot = Some(crate::extpatch::NO_PATCH));
        assert!(
            !actions.with_facts(|facts| facts.handshake.fragmentation_markers()),
            "a peer at no patch level marks no chain"
        );
        actions.fact_negotiated_patch(|slot| *slot = Some(u8::MAX));
        assert!(
            actions.with_facts(|facts| facts.handshake.fragmentation_markers()),
            "a level past the markers' marks its chains"
        );
        assert!(actions.fragmentation_markers_negotiated());
    }

    /// The rule a fragment is staged under is written into the receive state when the Open is
    /// admitted, from the level the facts hold then, in the admission's one hold: none before,
    /// the level's once an OpenAck is admitted, kept when the facts' level moves after it, and
    /// none again after a reopen. Turned red by a seed that leaves the rule unwritten
    /// (`seed_rx_sn`), or a reopen that leaves it standing (`reset_for_reopen`).
    #[cfg(all(feature = "codec-open-body", feature = "reassembly"))]
    #[test]
    fn the_fragment_rule_is_written_when_the_open_is_admitted() {
        let (actions, _link) = bundle();
        actions.fact_negotiated_patch(|slot| *slot = Some(u8::MAX));
        assert!(
            !actions.kernel_peer().honours_fragment_markers(),
            "no Open admitted, no rule written"
        );
        let mut admitted = None;
        let holds = holds_in(|| {
            admitted = Some(actions.admit_open_ack(actions.kernel_peer(), 5, 10, Ok(None)))
        });
        assert_eq!(admitted, Some(true));
        assert_eq!(holds, 1, "the rule is read in the admission's hold");
        assert!(
            actions.kernel_peer().honours_fragment_markers(),
            "the admitted Open wrote the settled level's rule"
        );
        actions.fact_negotiated_patch(|slot| *slot = Some(crate::extpatch::NO_PATCH));
        assert!(
            actions.kernel_peer().honours_fragment_markers(),
            "written once: a later write of the facts does not reach it"
        );
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert!(
                !actions.kernel_peer().honours_fragment_markers(),
                "a reopen clears it"
            );
        }
    }

    /// Under `open-initial-sn` = `zid-hash` the Open's origin is derived from the ring and the
    /// peer's zid read in one hold of the facts, and is none before the peer's zid is known. The
    /// conduits are then seeded at it under their own locks, after the facts' hold is let go
    /// (`reseed_tx_sn`, measured alone here).
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn the_open_origin_reads_the_ring_and_the_zid_in_one_hold() {
        let Some((actions, _link)) =
            super::bundle_with_open_initial_sn(crate::policy::OpenInitialSn::ZidHash)
        else {
            return;
        };
        assert_eq!(actions.open_initial_sn(), None, "no peer zid, no origin");
        let peer = [0x0C; 4];
        actions.fact_remote_peer_zid(|slot| *slot = Some(peer.into()));
        let mut origin = None;
        let holds = holds_in(|| origin = actions.open_initial_sn());
        let mut reseeded = None;
        let seeding = holds_in(|| reseeded = actions.reseed_tx_sn(origin));
        assert_eq!(reseeded, origin, "the seeding hands the origin on");
        assert_eq!(
            holds,
            1 + seeding,
            "the ring and the zid are read in one hold, beside the conduits' seeding"
        );
        let mask = actions.negotiated_sn_mask();
        assert_eq!(
            origin,
            Some(crate::initial_sn::derive_initial_sn(
                &actions.params.zid,
                &peer,
                mask
            ))
        );
    }

    /// Under `open-initial-sn` = `zero` the Open announces 0 whatever the peer, before its zid is
    /// known and after, and the conduits start there. Turned red by a `derive_open_initial_sn`
    /// that hashes the zids under `zero`, or that waits for the peer's zid.
    #[cfg(all(feature = "alloc", feature = "codec-open-body"))]
    #[test]
    fn under_zero_the_open_announces_zero_whatever_the_peer() {
        let Some((actions, _link)) =
            super::bundle_with_open_initial_sn(crate::policy::OpenInitialSn::Zero)
        else {
            return;
        };
        assert_eq!(
            actions.open_initial_sn().map(crate::sn::to_wire),
            Some(0),
            "before the peer's zid is known"
        );
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0C; 4].into()));
        assert_eq!(
            actions.open_initial_sn().map(crate::sn::to_wire),
            Some(0),
            "after it"
        );
    }

    /// An origin stated for the link is what its Open announces, in place of the derived one,
    /// whether or not the peer's zid is known; it is projected onto the negotiated ring, and a
    /// reopen keeps it. Turned red by a derivation that reads no statement
    /// (`derive_open_initial_sn`), one that announces the stated value unprojected, or a reopen
    /// that clears it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        feature = "link-settings"
    ))]
    #[test]
    fn a_stated_origin_is_what_the_open_announces() {
        let (actions, _link) = bundle();
        actions.state_initial_sn(5);
        assert_eq!(
            actions.open_initial_sn().map(crate::sn::to_wire),
            Some(5),
            "stated, the origin needs no peer zid"
        );
        actions.fact_remote_peer_zid(|slot| *slot = Some([0x0C; 4].into()));
        assert_eq!(
            actions.open_initial_sn().map(crate::sn::to_wire),
            Some(5),
            "the stated origin, not the derived one"
        );
        let mask = crate::sn::to_wire(actions.negotiated_sn_mask());
        actions.state_initial_sn(mask + 10);
        assert_eq!(
            actions.open_initial_sn().map(crate::sn::to_wire),
            Some(9),
            "projected onto the ring"
        );
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(actions.open_initial_sn().map(crate::sn::to_wire), Some(9));
        }
    }

    /// A crossing rule stated for the link is read back as stated, none read as the session's,
    /// and a reopen keeps it, as it keeps a stated origin. Turned red by a reader of another slot,
    /// or a reopen that clears it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        feature = "link-settings"
    ))]
    #[test]
    fn a_stated_crossing_is_read_back_and_kept_by_a_reopen() {
        use crate::policy::CrossingLinks;
        let (actions, _link) = bundle();
        assert_eq!(actions.stated_crossing(), None, "the session's");
        actions.state_crossing(CrossingLinks::KeepEach);
        assert_eq!(actions.stated_crossing(), Some(CrossingLinks::KeepEach));
        actions.state_crossing(CrossingLinks::TieByZid);
        assert_eq!(actions.stated_crossing(), Some(CrossingLinks::TieByZid));
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(actions.stated_crossing(), Some(CrossingLinks::TieByZid));
        }
    }

    /// A rule for the write filters stated for the link is read back as stated, none read as the
    /// session's, and a reopen keeps it, as it keeps a stated crossing. Turned red by a reader of
    /// another slot, or a reopen that clears it.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-open-body",
        feature = "link-write-filter"
    ))]
    #[test]
    fn a_stated_write_filter_is_read_back_and_kept_by_a_reopen() {
        use crate::link_settings::LinkWriteFilter;
        let (actions, _link) = bundle();
        assert_eq!(actions.stated_write_filter(), None, "the session's");
        actions.state_write_filter(LinkWriteFilter::On);
        assert_eq!(actions.stated_write_filter(), Some(LinkWriteFilter::On));
        actions.state_write_filter(LinkWriteFilter::Off);
        assert_eq!(actions.stated_write_filter(), Some(LinkWriteFilter::Off));
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(actions.stated_write_filter(), Some(LinkWriteFilter::Off));
        }
    }

    /// A wait for room stated for the link is the one its senders read, none read as the
    /// session's, and a reopen keeps it; a sender that holds its message waits it whole, and one
    /// that waits inside its call within what the lease leaves the KeepAlive. Turned red by
    /// `wait_before_close` read off the session's parameters alone or bounded by the lease, or a
    /// reopen that clears the stated wait.
    #[cfg(all(feature = "alloc", feature = "codec-open-body", feature = "link-times"))]
    #[test]
    fn a_stated_send_wait_is_the_links_and_kept_by_a_reopen() {
        let (actions, _link) = bundle();
        let session_us = super::params().tx_queue.wait_before_close_us;
        assert!(
            actions.lease_left_us() < session_us,
            "CONTROL: the lease leaves less than the session's wait"
        );
        assert_eq!(actions.stated_send_wait_us(), None, "the session's");
        assert_eq!(
            actions.wait_before_close(),
            core::time::Duration::from_micros(session_us)
        );
        assert_eq!(actions.blocking_wait_us(), actions.lease_left_us());
        actions.state_send_wait(150_000);
        assert_eq!(actions.stated_send_wait_us(), Some(150_000));
        assert_eq!(
            actions.wait_before_close(),
            core::time::Duration::from_millis(150)
        );
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(actions.stated_send_wait_us(), Some(150_000));
        }
    }

    /// A window with no progress stated for the link is the one its senders read, none read as
    /// the session's, and a reopen keeps it. Turned red by a window not kept with the link's
    /// facts, or a reopen that clears it.
    #[cfg(all(feature = "alloc", feature = "codec-open-body", feature = "link-times"))]
    #[test]
    fn a_stated_no_progress_window_is_the_links_and_kept_by_a_reopen() {
        let (actions, _link) = bundle();
        assert_eq!(actions.stated_no_progress_us(), None, "the session's");
        actions.state_no_progress(900);
        assert_eq!(actions.stated_no_progress_us(), Some(900));
        assert_eq!(
            actions.stated_send_wait_us(),
            None,
            "apart from the send wait"
        );
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(actions.stated_no_progress_us(), Some(900));
        }
    }

    /// A link reads the lease and the keep-alives it paces its KeepAlive by, and bounds the wait
    /// of a message that may not be dropped by, with no hold of a lock, whether it answers a node
    /// by its statement or not, as zenoh-pico's transport reads its one lease: such a message
    /// reads them at every send. CONTROL: what they read is the node's once its InitSyn names it,
    /// and the session's again once a reopen lets the node go. Turned red by a read of the
    /// facts' answered node (`with_facts`) in `own_lease_ms` or `keepalive_interval_ms`.
    #[cfg(all(
        feature = "link-settings",
        feature = "session-unicast-accept",
        feature = "codec-init-body"
    ))]
    #[test]
    fn a_link_reads_its_lease_and_keep_alives_with_no_lock() {
        use crate::inbound::{ControlFacts, InitFacts};
        use crate::link_settings::{LinkSettings, LinkStatements};
        use crate::session_init_params::KeepAliveConf;
        use crate::session_zid::SessionZid;
        const NODE: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
        let node = LinkSettings::default()
            .with_lease_ms(Some(4_000))
            .with_keep_alive(Some(2));
        let mut statements = LinkStatements::new();
        assert_eq!(statements.state_node(&NODE, node), Ok(()));
        let statements = statements
            .bind(core::iter::empty())
            .expect("the heap has room");
        let session = super::params();
        let (actions, _link) = bundle();
        actions.answer_nodes_with(statements.node_answers().expect("the heap has room"));
        let read = || {
            let mut paced = (0, 0, 0);
            let holds = holds_in(|| {
                paced = (
                    actions.adopted_lease_ms(),
                    actions.keepalive_interval_ms(),
                    actions.lease_left_us(),
                );
            });
            (holds, paced)
        };
        let ours = |lease_ms: u64, keep_alive: KeepAliveConf| {
            let interval_ms = keep_alive.interval_ms(lease_ms);
            (
                lease_ms,
                interval_ms,
                crate::lease::lease_left_us(
                    lease_ms,
                    interval_ms,
                    session.policy.keep_alive_pace(),
                ),
            )
        };
        let sessions = ours(session.lease_ms, session.keep_alive);
        assert_eq!(read(), (0, sessions), "the session's, no node named");
        actions.admit_init(&ControlFacts::Init(InitFacts {
            is_ack: false,
            version: wz_codecs::wire_const::PROTOCOL_VERSION,
            whatami: 1,
            zid: Some(SessionZid::from_array(NODE)),
            s: None,
            cookie: None,
        }));
        assert_eq!(
            actions.answered_node(),
            Some(node),
            "CONTROL: the node answered"
        );
        let nodes = ours(4_000, KeepAliveConf::new(2));
        assert_ne!(nodes, sessions, "CONTROL: the node's pace is another");
        assert_eq!(read(), (0, nodes), "the node's");
        #[cfg(feature = "session-reconnect")]
        {
            actions.reset_for_reopen(actions.kernel_peer());
            assert_eq!(read(), (0, sessions), "the session's again after a reopen");
        }
    }

    /// A link taken on a listener answers the node its InitSyn names by the statement made for
    /// that node: the node's batch bounds the caps the InitAck answers, its lease is the one the
    /// link adopts at most, its keep-alives divide that lease, and its origin and crossing are
    /// read in place of the link's own; a node no statement is made for is answered as the
    /// session's parameters say. A release of the cookie's head lets go of the node with the zid,
    /// and the head restored names it again. Turned red by a statement looked up by a zid other
    /// than the InitSyn's, caps not bounded before the InitAck, a lease read off the session's
    /// parameters alone, or a restore that answers the node no more.
    #[cfg(all(
        feature = "link-settings",
        feature = "session-unicast-accept",
        feature = "codec-init-body"
    ))]
    #[test]
    fn a_taken_link_answers_the_node_its_init_syn_names_by_its_statement() {
        use crate::inbound::{ControlFacts, InitFacts};
        use crate::link_settings::{LinkSettings, LinkStatements};
        use crate::policy::CrossingLinks;
        use crate::policy_binding::PolicyValue;
        use crate::session_init_params::KeepAliveConf;
        use crate::session_zid::SessionZid;
        const NODE: [u8; 4] = [0xB0, 0xB1, 0xB2, 0xB3];
        const OTHER: [u8; 4] = [0xC0, 0xC1, 0xC2, 0xC3];
        fn init_syn(zid: [u8; 4]) -> InitFacts<'static> {
            InitFacts {
                is_ack: false,
                version: wz_codecs::wire_const::PROTOCOL_VERSION,
                whatami: 1,
                zid: Some(SessionZid::from_array(zid)),
                // A 32-bit ring and a batch wider than the session's.
                s: Some(wz_codecs::init_body::InitBodyS {
                    sn_res: 0x0A,
                    batch_size: 4096,
                }),
                cookie: None,
            }
        }
        let crossing = [CrossingLinks::KeepEach, CrossingLinks::TieByZid]
            .into_iter()
            .find(|rule| <CrossingLinks as PolicyValue>::DOMAIN.contains(*rule));
        let node = LinkSettings::default()
            .with_batch_size(Some(512))
            .with_lease_ms(Some(4_000))
            .with_keep_alive(Some(2))
            .with_initial_sn(Some(9))
            .with_crossing(crossing);
        #[cfg(feature = "link-times")]
        let node = node.with_send_ms(Some(6_000));
        let mut statements = LinkStatements::new();
        assert_eq!(statements.state_node(&NODE, node), Ok(()));
        let statements = statements
            .bind(core::iter::empty())
            .expect("the heap has room");
        let session = super::params();

        let (actions, _link) = bundle();
        actions.answer_nodes_with(statements.node_answers().expect("the heap has room"));
        assert_eq!(actions.answered_node(), None, "no node named yet");
        actions.admit_init(&ControlFacts::Init(init_syn(NODE)));
        assert_eq!(actions.answered_node(), Some(node));
        assert_eq!(
            actions.init_ack_params().batch_size,
            512,
            "the node's batch bounds the InitAck"
        );
        assert_eq!(actions.adopted_lease_ms(), 4_000, "the node's lease");
        #[cfg(feature = "link-times")]
        assert_eq!(
            actions.stated_send_wait_us(),
            Some(4_000_000),
            "the node's wait for room, within the lease the link advertises it"
        );
        assert_eq!(
            actions.keepalive_interval_ms(),
            KeepAliveConf::new(2).interval_ms(4_000)
        );
        assert_ne!(
            actions.keepalive_interval_ms(),
            session.keep_alive.interval_ms(session.lease_ms),
            "CONTROL: the session's pace is another"
        );
        assert_eq!(actions.with_facts(|f| f.handshake.stated_origin()), Some(9));
        assert_eq!(actions.stated_crossing(), crossing);

        let (other, _link) = bundle();
        other.answer_nodes_with(statements.node_answers().expect("the heap has room"));
        other.admit_init(&ControlFacts::Init(init_syn(OTHER)));
        assert_eq!(other.answered_node(), None, "no statement for that node");
        assert_eq!(
            other.init_ack_params().batch_size,
            session.batch_size,
            "the session's batch, under the peer's"
        );
        assert_eq!(other.adopted_lease_ms(), session.lease_ms);
        #[cfg(feature = "link-times")]
        assert_eq!(other.stated_send_wait_us(), None);
        assert_eq!(other.with_facts(|f| f.handshake.stated_origin()), None);

        #[cfg(all(feature = "accept-cookie", not(feature = "tx-lend-only")))]
        {
            let carried = actions.accept_cookie_state(SessionZid::from_array(NODE), 1);
            actions.install_accept_head(None);
            assert_eq!(actions.answered_node(), None, "let go of with the zid");
            assert_eq!(actions.adopted_lease_ms(), session.lease_ms);
            actions.install_accept_head(Some(&carried));
            assert_eq!(actions.answered_node(), Some(node), "named again");
            assert_eq!(actions.init_ack_params().batch_size, 512);
        }
    }

    /// An admitted OpenSyn spends the nonce that admitted it, and the link holds its peer for the
    /// lease that peer advertised, shorter or longer than the link's own. Turned red by an
    /// `admit_open_syn` that takes no lease, or an `adopted_lease_ms` that takes the smaller.
    #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
    #[test]
    fn an_admitted_open_syn_spends_the_nonce_and_holds_its_peer_for_the_lease_it_said() {
        let own = super::params().lease_ms;
        for advertised in [own / 2, own * 2] {
            let (actions, _link) = bundle();
            actions.fact_cookie_nonce(|slot| *slot = Some(7));
            assert_eq!(actions.adopted_lease_ms(), own, "its own before the Open");
            actions.admit_open_syn(actions.kernel_peer(), advertised, 10);
            assert_eq!(
                actions.fact_cookie_nonce(|slot| *slot),
                None,
                "a spent nonce admits no replay"
            );
            assert_eq!(actions.adopted_lease_ms(), advertised);
        }
    }

    /// A line that spoke just after its keep-alive's tick began is silent two intervals before its
    /// KeepAlive is due, and a message that may not be dropped then keeps that KeepAlive behind
    /// its whole wait for room (`wait_before_close`): the two together stay inside the lease the
    /// peer may hold a dialled link for, the smaller of its own and the one the peer's OpenAck
    /// advertised (`SessionLinkActions::paced_lease_of`), at the session's default times and
    /// where the peer's is the shorter. CONTROL: the session's wait is longer than what each lease
    /// leaves past two intervals. Turned red by a wait bounded by the session's parameters alone, or
    /// by a lease as a whole.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn a_keep_alive_behind_a_blocking_wait_leaves_within_the_lease_the_peer_holds() {
        let own = super::params().lease_ms;
        let wait_us = super::params().tx_queue.wait_before_close_us;
        for advertised in [own * 2 / 5, own] {
            let (actions, _link) = bundle();
            assert!(actions.admit_open_ack(actions.kernel_peer(), advertised, 0, Ok(None)));
            let held_us = advertised.min(own) * 1_000;
            let interval_us = actions.keepalive_interval_ms() * 1_000;
            assert!(wait_us > held_us - 2 * interval_us, "CONTROL: {advertised}");
            let waited_us = actions.blocking_wait_us();
            let silent_us = 2 * interval_us - 1 + waited_us;
            assert!(
                silent_us < held_us,
                "silent {silent_us} us where the peer holds the link {held_us} us"
            );
        }
    }

    /// A link paces its keepalive by the smaller of its own lease and the one its peer advertised,
    /// dialled or accepted and however many of them its session puts in a lease: a zenoh-pico
    /// dialler holds this end for the smaller of the two, and one of a short lease is spoken to in
    /// time though its own peer is held for a longer. CONTROL: the lease the link holds its peer
    /// for, the longer one. Turned red by an accepted link that does not take its peer's lease
    /// (`admit_open_syn`), by a keepalive that divides the lease held for the peer
    /// (`SessionLinkActions::paced_lease_of` reading `adopted_lease_ms` alone), or by one that
    /// divides the link's own alone.
    #[cfg(all(feature = "codec-open-body", feature = "session-unicast-accept"))]
    #[test]
    fn a_links_keepalive_paces_by_the_smaller_lease_dialled_or_accepted() {
        use crate::session_init_params::KeepAliveConf;
        let own = super::params().lease_ms;
        for advertised in [own / 2, own * 2] {
            for keep_alive in [KeepAliveConf::PICO, KeepAliveConf::ZENOH] {
                for dialled in [true, false] {
                    let (actions, _link) = super::bundle_keeping_alive(keep_alive);
                    let peer = actions.kernel_peer();
                    if dialled {
                        assert!(actions.admit_open_ack(peer, advertised, 0, Ok(None)));
                    } else {
                        actions.admit_open_syn(peer, advertised, 0);
                    }
                    assert_eq!(actions.adopted_lease_ms(), advertised, "CONTROL");
                    assert_eq!(
                        actions.keepalive_interval_ms(),
                        advertised.min(own) / u64::from(keep_alive.per_lease),
                        "dialled {dialled}: {advertised}, {keep_alive:?}"
                    );
                }
            }
        }
    }

    /// A dialled link holds its peer for the lease the OpenAck advertised, whatever its own: a
    /// longer one, a shorter one, none at all, and the longest a wire can say, which is not read as
    /// a lease not yet told. Turned red by an `adopted_lease_ms` that takes the smaller, or a word
    /// that keeps the longest lease as the absence of one.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn a_dialled_link_holds_its_peer_for_the_lease_it_said() {
        let own = super::params().lease_ms;
        for (advertised, held) in [
            (own / 2, own / 2),
            (own * 2, own * 2),
            (0, 0),
            (u64::MAX, u64::MAX - 1),
        ] {
            let (actions, _link) = bundle();
            assert_eq!(actions.adopted_lease_ms(), own, "its own before the Open");
            assert!(actions.admit_open_ack(actions.kernel_peer(), advertised, 0, Ok(None)));
            assert_eq!(actions.adopted_lease_ms(), held, "{advertised}");
        }
    }

    /// An InitAck at patch level 0 naming the zid `0x0C` four times, as its read hands it on.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "alloc",
            all(feature = "codec-frame", feature = "session-slot")
        )
    ))]
    fn init_ack() -> crate::inbound::InitFacts<'static> {
        crate::inbound::InitFacts {
            is_ack: true,
            version: wz_codecs::wire_const::PROTOCOL_VERSION,
            whatami: crate::WhatAmI::Router.to_wire(),
            zid: Some(crate::session_zid::SessionZid::from_array([0x0C; 4])),
            s: None,
            cookie: None,
        }
    }

    /// An Init whose region does not read is refused before anything of it is taken; one whose
    /// region reads writes the region and caps the patch at the peer's level. A session that does
    /// not read the region extensions takes no region and refuses none, and caps the patch alike.
    /// Turned red by an admission that judges a region it does not read, or that records the
    /// Init's facts before it judges its region.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "alloc",
            all(feature = "codec-frame", feature = "session-slot")
        )
    ))]
    #[test]
    fn an_init_whose_region_does_not_read_takes_no_patch() {
        use crate::extregion::{RegionName, RegionNameError};
        let init = init_ack();
        let (actions, _link) = super::bundle_reading_regions(false);
        assert!(
            actions.admit_init_with(&init, Err(RegionNameError::Empty), 0),
            "a session that does not read the regions refuses no region"
        );
        assert_eq!(actions.fact_negotiated_patch(|slot| *slot), Some(0));
        let south = RegionName::new("south").expect("a valid region name");
        assert!(actions.admit_init_with(&init, Ok(Some(south)), 0));
        assert!(
            actions.fact_peer_region(|slot| slot.is_none()),
            "a session that does not read the regions takes none"
        );

        let (actions, _link) = bundle();
        if !actions.reads_handshake_regions() {
            return;
        }
        let earlier = RegionName::new("south").expect("a valid region name");
        actions.fact_peer_region(|slot| *slot = Some(earlier));
        assert!(
            !actions.admit_init_with(&init, Err(RegionNameError::Empty), 0),
            "a region that does not read refuses the Init"
        );
        assert_eq!(
            actions.fact_negotiated_patch(|slot| *slot),
            None,
            "a refused Init merges no patch"
        );
        assert!(
            actions.fact_peer_region(|slot| slot.is_some()),
            "a refused Init writes no region"
        );
        assert_eq!(
            actions.peer_session_zid(),
            None,
            "and records none of its facts"
        );
        assert!(
            actions.admit_init_with(&init, Ok(None), 0),
            "a peer that announces no region is admitted"
        );
        let (region_none, patch) = actions.with_facts(|facts| {
            (
                facts.handshake.peer_region.is_none(),
                facts.handshake.negotiated_patch,
            )
        });
        assert!(
            region_none,
            "the region is what the admitted Init announced"
        );
        assert_eq!(patch, Some(0), "the patch is capped at the peer's level");
        assert_eq!(
            actions.peer_session_zid(),
            init.zid,
            "with the Init's own facts"
        );
    }

    /// The admission of an Init records its facts, its region and its patch level in the holds its
    /// facts alone take (`admit_init`, the CONTROL, which takes at least one): one hold of the
    /// facts for the whole Init. A refused region takes none. Turned red by a region or a patch
    /// written in a hold of its own.
    #[cfg(all(
        feature = "codec-init-body",
        any(
            feature = "alloc",
            all(feature = "codec-frame", feature = "session-slot")
        )
    ))]
    #[test]
    fn an_admitted_init_and_its_extensions_take_the_facts_once() {
        use crate::extregion::{RegionName, RegionNameError};
        use crate::inbound::ControlFacts;
        let init = init_ack();
        let (actions, _link) = bundle();
        let alone = holds_in(|| actions.admit_init(&ControlFacts::Init(init)));
        assert!(alone >= 1, "CONTROL: the Init's facts take the facts' lock");
        let (actions, _link) = bundle();
        let south = RegionName::new("south").expect("a valid region name");
        let mut admitted = false;
        let holds = holds_in(|| admitted = actions.admit_init_with(&init, Ok(Some(south)), 0));
        assert!(admitted);
        assert_eq!(
            holds, alone,
            "the region and the patch take no hold of their own"
        );
        assert_eq!(actions.fact_negotiated_patch(|slot| *slot), Some(0));
        assert_eq!(actions.peer_session_zid(), init.zid);
        if actions.reads_handshake_regions() {
            let (actions, _link) = bundle();
            let mut admitted = true;
            let holds = holds_in(|| {
                admitted = actions.admit_init_with(&init, Err(RegionNameError::Empty), 0)
            });
            assert!(!admitted);
            assert_eq!(holds, 0, "a refused region takes no hold");
        }
    }

    /// Each Init of a session opened with a dictionary ends with its digest, the header of what came
    /// before saying that it follows, and one of a session opened with none is the Init it always
    /// was. Turned red by a digest announced where the session holds no dictionary.
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "codec-init-body",
        feature = "alloc"
    ))]
    #[test]
    fn an_init_announces_the_dictionary_only_where_the_session_holds_one() {
        use crate::ext_chain_role::ExtChainRole;
        use crate::extkeytable::DICTIONARY_EXT_HEADER;
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::{KeyIds, LinkKeys};
        for (is_ack, role) in [
            (false, ExtChainRole::InitSyn),
            (true, ExtChainRole::InitAck),
        ] {
            let (actions, _link) = bundle();
            let init = || {
                actions
                    .encode_init_with_role(is_ack, None, role)
                    .expect("the Init encodes")
            };
            let bare = init();
            for form in [KeyWireForm::Declared, KeyWireForm::Shared] {
                actions.install_link_keys(LinkKeys::new(None, form, 1));
                assert_eq!(init(), bare, "ack {is_ack}: no dictionary");
            }
            let ids = KeyIds::new([(40, "lab/rig")]).expect("valid");
            let digest = ids.digest().expect("an entry");
            actions.install_link_keys(LinkKeys::new(Some(ids), KeyWireForm::Declared, 1));
            let mut entry = alloc::vec![DICTIONARY_EXT_HEADER];
            let mut vle = [0; wz_codecs::vle::VLE_LEN];
            let used = wz_codecs::vle::encode_zint(&mut vle, digest);
            entry.extend_from_slice(&vle[..used]);
            let told = init();
            assert_eq!(told.len(), bare.len() + entry.len(), "ack {is_ack}");
            assert!(told.ends_with(&entry), "ack {is_ack}: {told:02x?}");
        }
    }

    /// How a link names a key is read with the peer's role in one hold of the facts: a peer that
    /// announced no role is told the dictionary's id, and a router the declared form, the CONTROL
    /// that the role is read at all. Turned red by a role read in a hold of its own.
    #[cfg(feature = "shared-key-ids")]
    #[test]
    fn a_keys_wire_form_reads_the_peers_role_in_the_one_hold() {
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::{KeyIds, KeyWire, LinkKeys};
        let (actions, _link) = bundle();
        let ids = KeyIds::new([(40, "lab/rig")]).expect("valid");
        actions.install_link_keys(LinkKeys::new(Some(ids), KeyWireForm::Shared, 1).agreed());
        let mut wire = KeyWire::Literal;
        let holds = holds_in(|| wire = actions.key_wire_on_link("lab/rig/alpha"));
        assert_eq!(holds, 1, "the keys and the role in one hold");
        assert_eq!(
            wire,
            KeyWire::Shared {
                id: 40,
                suffix: Some("/alpha")
            },
            "a peer that is no router is told the id"
        );
        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Router.to_wire()));
        let holds = holds_in(|| wire = actions.key_wire_on_link("lab/rig/alpha"));
        assert_eq!(holds, 1, "the keys and the role in one hold");
        assert_eq!(
            wire,
            KeyWire::Declared,
            "CONTROL: a router is told the declared form, so the role was read"
        );
    }

    /// On a link of the `shared` form to a peer that is no router, a key the dictionary holds is
    /// neither declared nor retracted on the wire; a key outside it is both, the CONTROL that the
    /// link writes declarations at all; and a router is declared and retracted the dictionary's
    /// key too. Turned red by a declaration or a retraction of a dictionary key written to a peer
    /// that holds the dictionary, by one withheld from a router, or by a withheld declaration the
    /// link no longer resolves by its id. A link whose session keeps the declarations withholds
    /// none ([`a_link_that_keeps_no_keys_sends_each_declaration_it_is_handed`]). The link is one
    /// that lends no slot, so a build that sends only into lent slots has no such test.
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        not(any(feature = "tx-lend-only", feature = "session-keeps-keyexprs"))
    ))]
    #[test]
    fn a_shared_link_declares_and_retracts_no_key_of_the_dictionary() {
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::{KeyIds, LinkKeys};
        use core::sync::atomic::Ordering;
        let ids = KeyIds::new([(40, "lab/rig")]).expect("valid");
        let (actions, link) = bundle();
        actions.enter_established();
        actions
            .install_link_keys(LinkKeys::new(Some(ids.clone()), KeyWireForm::Shared, 1).agreed());
        let written = || link.written.load(Ordering::SeqCst);

        let before = written();
        assert_eq!(actions.send_declare_keyexpr(40, "lab/rig"), Ok(()));
        assert_eq!(actions.resend_declare_keyexpr(40, "lab/rig"), Ok(()));
        assert_eq!(written(), before, "the dictionary's key is not declared");
        assert_eq!(actions.send_declare_keyexpr(4, "lab/mark"), Ok(()));
        assert!(written() > before, "CONTROL: a key outside it is declared");

        // Read off the link's own record: the dictionary names the id's key either way.
        let holds = || {
            actions.with_facts(|facts| {
                let keys = facts.own_keyexprs.held();
                keys.and_then(|keys| keys.literal(40)).is_some()
            })
        };
        assert!(
            holds(),
            "only the frame is withheld: the link keeps its declaration by its id"
        );

        let before = written();
        let _ = actions.send_undeclare_kexpr(40);
        assert_eq!(written(), before, "nor retracted");
        assert!(!holds(), "and forgets it");
        let _ = actions.send_undeclare_kexpr(4);
        assert!(written() > before, "CONTROL: a key outside it is retracted");

        let (actions, link) = bundle();
        actions.enter_established();
        actions.install_link_keys(LinkKeys::new(Some(ids), KeyWireForm::Shared, 1).agreed());
        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Router.to_wire()));
        let written = || link.written.load(Ordering::SeqCst);
        let before = written();
        assert_eq!(actions.send_declare_keyexpr(40, "lab/rig"), Ok(()));
        assert!(
            written() > before,
            "a router is declared the dictionary's key"
        );
        let before = written();
        let _ = actions.send_undeclare_kexpr(40);
        assert!(written() > before, "and told it went");
    }

    /// A link whose session keeps the declarations sends each one it is handed, a key of the
    /// dictionary's among them, and says of itself whether it names keys to its peer by the
    /// dictionary's ids, which the session asks before it hands it one: under the `shared` form
    /// with a dictionary, to a peer that is no router. Turned red by a link that withholds what its
    /// session decided to tell, or by an answer that reads no role, no form or no dictionary.
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_link_that_keeps_no_keys_sends_each_declaration_it_is_handed() {
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::{KeyIds, LinkKeys};
        use core::sync::atomic::Ordering;
        let ids = KeyIds::new([(40, "lab/rig")]).expect("valid");
        let (actions, link) = bundle();
        actions.enter_established();
        actions.keep_no_keyexprs();
        actions
            .install_link_keys(LinkKeys::new(Some(ids.clone()), KeyWireForm::Shared, 1).agreed());
        assert!(actions.names_by_shared_ids());
        let written = || link.written.load(Ordering::SeqCst);
        let before = written();
        assert_eq!(actions.send_declare_keyexpr(40, "lab/rig"), Ok(()));
        let declared = written();
        assert!(declared > before, "the session decided to tell it");
        let _ = actions.send_undeclare_kexpr(40);
        assert!(written() > declared, "and that it went");

        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Router.to_wire()));
        assert!(!actions.names_by_shared_ids(), "a router holds none");
        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Peer.to_wire()));
        assert!(actions.names_by_shared_ids(), "CONTROL: a peer does");
        for keys in [
            LinkKeys::new(None, KeyWireForm::Shared, 1),
            LinkKeys::new(Some(ids), KeyWireForm::Declared, 1),
        ] {
            actions.install_link_keys(keys);
            assert!(!actions.names_by_shared_ids());
        }
    }

    /// On a link under `on-use` an entity's retraction names its key by a declaration only where
    /// the link was told it, as the send of its frame tells it: one recorded and not sent is
    /// composed whole, and one whose text the session does not hold is left out, so the retraction
    /// goes by the entity's id. A key named by no declaration, and every key of a link under
    /// `declared` (the CONTROL), are named as given. Turned red by a retraction that names a
    /// declaration its peer never heard, or by a sent declaration the link does not count told.
    #[cfg(all(
        feature = "keyexpr-declare-on-use",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        any(
            feature = "declare-subscriber",
            feature = "declare-queryable",
            feature = "declare-token"
        ),
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn an_on_use_link_names_a_retractions_key_only_as_its_peer_was_told() {
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::LinkKeys;
        use crate::wireexpr_resolve::KeyexprBuf;
        let (actions, _link) = bundle();
        actions.enter_established();
        actions.install_link_keys(LinkKeys::of_form(KeyWireForm::OnUse));
        actions.with_facts(|facts| facts.own_keyexprs.sent_declaration(3, "lab/rig"));
        let whole = (!cfg!(feature = "session-keeps-keyexprs")).then_some((0, "lab/rig/a"));
        assert_eq!(
            actions.retraction_key(Some((3, "/a")), &mut KeyexprBuf::new()),
            whole,
            "a declaration the link was not told"
        );
        assert_eq!(
            actions.retraction_key(Some((9, "/a")), &mut KeyexprBuf::new()),
            None,
            "a declaration of no known text"
        );
        for given in [None, Some((0, "lab/rig/a"))] {
            assert_eq!(actions.retraction_key(given, &mut KeyexprBuf::new()), given);
        }
        assert_eq!(actions.send_declare_keyexpr(3, "lab/rig"), Ok(()));
        assert_eq!(
            actions.retraction_key(Some((3, "/a")), &mut KeyexprBuf::new()),
            Some((3, "/a")),
            "the peer holds the declaration its frame carried"
        );

        let (actions, _link) = bundle();
        actions.install_link_keys(LinkKeys::of_form(KeyWireForm::Declared));
        assert_eq!(
            actions.retraction_key(Some((9, "/a")), &mut KeyexprBuf::new()),
            Some((9, "/a")),
            "CONTROL: upstream's form"
        );
    }

    /// How a link names a key with nothing sent is none while an `on-use` link owes its peer the
    /// declaration, and asking writes nothing; once the link was told it, it is what a send names
    /// the key by, as it is at once for the literal and for a link of any other form. One hold of
    /// the facts reads it. Turned red by a key said known before its declaration was told, by an
    /// ask that tells it (`SessionLinkActions::known_on_link`), or by one that differs from the
    /// send's.
    #[cfg(all(
        feature = "keyexpr-declare-on-use",
        feature = "declare-keyexpr",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_link_knows_a_key_it_owes_no_declaration_for() {
        use crate::named_key::{NamedKey, Prefix};
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::LinkKeys;
        use core::sync::atomic::Ordering;
        let id = crate::wire_key::MappedId::new(3).expect("not zero");
        let key = NamedKey::under("lab/rig/a", Prefix::of(id, "lab/rig")).expect("a key under it");
        let whole = NamedKey::literal("lab/rig/a").expect("a key");
        let (actions, link) = bundle();
        actions.enter_established();
        actions.install_link_keys(LinkKeys::of_form(KeyWireForm::OnUse));
        let before = link.written.load(Ordering::SeqCst);
        let mut known = Some(key);
        let holds = holds_in(|| known = actions.known_on_link(key));
        assert_eq!((known, holds), (None, 1), "its peer was not told");
        assert_eq!(actions.known_on_link(whole), Some(whole), "the literal");
        assert_eq!(link.written.load(Ordering::SeqCst), before, "asked alone");
        assert_eq!(actions.named_on_link(key), key, "told by the send");
        assert!(link.written.load(Ordering::SeqCst) > before);
        assert_eq!(actions.known_on_link(key), Some(key), "told");

        for (form, named) in [(KeyWireForm::Declared, key), (KeyWireForm::Literal, whole)] {
            let (actions, _link) = bundle();
            actions.install_link_keys(LinkKeys::of_form(form));
            assert_eq!(actions.known_on_link(key), Some(named), "{form:?}");
            assert_eq!(actions.named_on_link(key), named, "{form:?}");
        }
    }

    /// Where the session keeps its declarations, a link notes what its peer was told only under
    /// `on-use`, where a send reads it, and one with no row left to note another by names the key
    /// whole and declares nothing. Turned red by a link of another form that fills a list nobody
    /// reads, or by a declaration sent whose retraction the link would not know it owes.
    #[cfg(all(
        feature = "keyexpr-declare-on-use",
        feature = "session-keeps-keyexprs",
        feature = "declare-keyexpr",
        feature = "declare-undeclare",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_link_with_no_row_for_a_told_id_names_the_key_whole() {
        use crate::caps::MAX_DECLARED_KEYEXPRS;
        use crate::named_key::{NamedKey, Prefix};
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::LinkKeys;
        use crate::wire_id::ExprId;
        use core::sync::atomic::Ordering;
        let rows = ExprId::try_from(MAX_DECLARED_KEYEXPRS).expect("the build's rows fit an id");
        let last = crate::wire_key::MappedId::new(rows + 1).expect("not zero");
        let key = NamedKey::under("lab/rig/a", Prefix::of(last, "lab/rig")).expect("under it");
        let whole = NamedKey::literal("lab/rig/a").expect("a key");

        let (actions, _link) = bundle();
        actions.enter_established();
        actions.install_link_keys(LinkKeys::of_form(KeyWireForm::Declared));
        assert_eq!(actions.send_declare_keyexpr(3, "lab/rig"), Ok(()));
        assert!(!actions.with_facts(|facts| facts.own_keyexprs.was_told(3)));

        let (actions, link) = bundle();
        actions.enter_established();
        actions.install_link_keys(LinkKeys::of_form(KeyWireForm::OnUse));
        actions
            .with_facts(|facts| (1..=rows).for_each(|id| facts.own_keyexprs.told_declaration(id)));
        let before = link.written.load(Ordering::SeqCst);
        assert_eq!(actions.named_on_link(key), whole);
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before,
            "nothing declared"
        );
        actions.with_facts(|facts| facts.own_keyexprs.sent_retraction(1));
        assert_eq!(actions.named_on_link(key), key, "CONTROL: a row was freed");
        assert!(link.written.load(Ordering::SeqCst) > before);
    }
}

/// A link of the shared form names a key by the session's own name of it where that is the
/// dictionary's id, and by the longest entry that begins it where the session names it by a shorter
/// one and a rest, by an id of its own, or whole. The CONTROL is the declared form, which keeps each
/// name. Turned red by an id with a rest taken for the key's own
/// (`SessionLinkActions::known_on_link`), or by an id of the session's own kept.
#[cfg(feature = "shared-key-ids")]
#[test]
fn a_link_of_the_shared_form_keeps_a_name_by_the_dictionarys_id() {
    use crate::named_key::{NamedKey, Prefix};
    use crate::policy::KeyWireForm;
    use crate::shared_key_ids::{KeyIds, LinkKeys};
    use crate::wire_key::MappedId;
    let text = "lab/rig/alpha";
    let under = |id, literal| {
        let id = MappedId::new(id).expect("not zero");
        NamedKey::under(text, Prefix::of(id, literal)).expect("a key under it")
    };
    let by_entry = under(41, text);
    let names = [
        by_entry,
        under(40, "lab/rig"),
        under(7, text),
        NamedKey::literal(text).expect("a key"),
    ];
    let ids = KeyIds::new([(40, "lab/rig"), (41, text)]).expect("a valid dictionary");
    for form in [KeyWireForm::Declared, KeyWireForm::Shared] {
        let (actions, _link) = bundle();
        actions.install_link_keys(LinkKeys::new(Some(ids.clone()), form, 1).agreed());
        for name in names {
            let expected = if form == KeyWireForm::Shared {
                by_entry
            } else {
                name
            };
            assert_eq!(actions.known_on_link(name), Some(expected), "{form:?}");
        }
    }
}

/// The send budget is the least of the session's own advertisement, the link's bound and the
/// batch the peer advertised, and a peer not heard from bounds nothing.
mod batch_budget {
    use super::bundle;
    use crate::peer_init_caps::PeerInitCaps;

    fn caps(batch_size: u16) -> Option<PeerInitCaps> {
        Some(PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size,
        })
    }

    /// Turned red by a peer not heard from read as a bound of zero, or by a peer's bound left
    /// out of the least.
    #[test]
    fn the_budget_is_the_least_bound_and_an_unheard_peer_bounds_nothing() {
        let (actions, _link) = bundle();
        let unheard = actions.negotiated_batch_mtu();
        assert_ne!(unheard, 0, "a peer not heard from bounds nothing");
        assert!(unheard <= usize::from(actions.own_batch_advertisement()));
        actions.set_peer_init_caps(caps(u16::MAX));
        assert_eq!(
            actions.negotiated_batch_mtu(),
            unheard,
            "a peer above both bounds moves nothing"
        );
        let below = u16::try_from(unheard - 1).expect("the own bound is a u16");
        actions.set_peer_init_caps(caps(below));
        assert_eq!(
            actions.negotiated_batch_mtu(),
            usize::from(below),
            "a peer below both bounds is the budget"
        );
    }
}

/// A frame of one byte handed to `link` by `route` as the build hands its frames over: as bytes
/// where it hands them beside a ring's records (`wz_emits_bytes`), and written in the link's ring
/// record otherwise, as every frame of such a build is (`TxRoute::send_lent_on`).
#[cfg(all(
    feature = "transport-keepalive",
    any(
        wz_emits_bytes,
        all(
            feature = "tx-lend-only",
            feature = "session-unicast",
            any(feature = "codec-init-body", feature = "codec-open-body"),
            any(feature = "session-unicast-open", feature = "session-unicast-accept")
        )
    )
))]
fn hand_frame(
    route: &crate::transport_tx::TxRoute<'_, PlainRuntime>,
    link: &crate::transport_tx::LinkTx<PlainRuntime>,
    class: Reliability,
    priority: crate::qos::Priority,
) {
    #[cfg(wz_emits_bytes)]
    route.emit(
        link,
        &[0x04],
        None,
        class,
        priority,
        crate::transport_tx::Handover::Queued,
    );
    #[cfg(not(wz_emits_bytes))]
    {
        let one = crate::transport_tx::lent_write(|room: &mut [u8]| {
            let to = room
                .first_mut()
                .ok_or(sce_forge_runtime::codec::CodecError::BufferOverflow)?;
            *to = 0x04;
            Ok(1)
        });
        let _ = route.send_lent_on(link, class, priority, 1, &one);
    }
}

/// A link's time stamps are words of their own, read under no lock: what a door writes is what the
/// row reads, the deadlines read the stamps they compare only while their duty is armed, a tick
/// ends once, and a reopen clears all three.
mod link_stamps {
    use super::{bundle, holds_in, NoEntropy, PlainRuntime, StillClock};
    use crate::session_actions::{EstablishPhase, LinkStamps};

    /// What the machine's `Established` entry leaves the link, without a handshake: the phase
    /// `record_established_at` raises, and the due `start_lease_monitor` has read anew.
    fn establish(link: &crate::session_actions::LinkState<PlainRuntime>) {
        link.set_establish_phase(EstablishPhase::Established);
        link.rearm();
    }

    /// Turned red by a door that writes another stamp than it names, or by a read of the row
    /// that takes a lock.
    #[test]
    fn a_stamp_written_through_its_door_is_read_in_the_row_under_no_lock() {
        let (actions, _link) = bundle();
        actions.link.fact_established_at(|slot| *slot = Some(1));
        actions.link.fact_last_inbound_at(|slot| *slot = Some(2));
        actions.link.fact_keepalive_tick_at(|slot| *slot = Some(3));
        let mut stamps = LinkStamps::default();
        let holds = holds_in(|| stamps = actions.link.stamps());
        assert_eq!(holds, 0, "the row is read under no lock");
        assert_eq!(
            stamps,
            LinkStamps {
                established_at: Some(1),
                last_inbound_at: Some(2),
                keepalive_tick_at: Some(3),
            }
        );
    }

    /// The lease deadline counts from the later of the establishment and the last receipt, and
    /// reads them under no lock; the one hold is the peer's lease. Turned red by a deadline that
    /// takes a lock to read a stamp.
    #[test]
    fn the_lease_deadline_reads_its_two_stamps_under_no_lock() {
        let (actions, _link) = bundle();
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        actions.link.fact_last_inbound_at(|slot| *slot = Some(250));
        let lease = actions.adopted_lease_ms();
        let mut deadline = None;
        let holds = holds_in(|| deadline = crate::drive::lease_wake_deadline(&*actions));
        assert_eq!(
            deadline,
            Some(super::lapse_ms(250, lease)),
            "the later stamp is what the lease counts from"
        );
        assert_eq!(
            holds, 0,
            "the stamps and the peer's lease are read under no lock"
        );
    }

    /// A receipt stamped anywhere in the millisecond its reading names has the lease expire no
    /// sooner than a whole lease after the latest instant of that millisecond, and no later than
    /// a millisecond after that. Turned red by a deadline counted from the stamp itself, which
    /// expires up to a millisecond before the lease has passed.
    #[test]
    fn the_lease_never_expires_before_it_has_passed_since_the_receipt() {
        let (actions, _link) = bundle();
        establish(&actions.link);
        let stamp_ms: u64 = 4_000;
        actions.link.fact_established_at(|slot| *slot = Some(3_000));
        actions
            .link
            .fact_last_inbound_at(|slot| *slot = Some(stamp_ms));
        let lease = actions.adopted_lease_ms();
        let deadline = crate::drive::lease_wake_deadline(&*actions).expect("a lease deadline");
        // In microseconds: the latest instant the stamp can stand for, and the earliest a reading
        // of the deadline can be made at.
        let latest_receipt_us = stamp_ms * 1_000 + 999;
        assert!(
            deadline * 1_000 >= latest_receipt_us + lease * 1_000,
            "the lease expires at {deadline}, before {lease} ms have passed since a receipt late \
             in the millisecond {stamp_ms}"
        );
        assert_eq!(
            deadline,
            super::lapse_ms(stamp_ms, lease),
            "and no later than it must"
        );
    }

    /// Messages read after an establishment at 1 s, under a 10 s lease, and nothing after them: the
    /// link is lost a lease after the last of them, or after the establishment where none came,
    /// wherever in a lease counted from the establishment that message fell. zenoh-pico's lease task
    /// turns a lease apart from the open and keeps a peer heard since its last turn, so it would hold
    /// the last three to 21 s, 21 s and 31 s; the first, never heard again, it loses at 11 s. The
    /// timers step at each wake they are told, as a driver does, each message read once the time it
    /// was read at has come, so a wake told late is seen as a link lost late. Turned red by a lease
    /// judged a lease apart from the establishment, or by a wake that names a judgment's turn and not
    /// the instant the lease has passed.
    #[test]
    fn a_quiet_link_is_lost_a_lease_after_its_last_message_wherever_it_fell() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        const LEASE: u64 = 10_000;
        // The messages read, and when the link is lost after them.
        const CASES: [(&[u64], u64); 4] = [
            (&[], 11_001),
            (&[9_000], 19_001),
            (&[9_000, 9_500], 19_501),
            (&[9_000, 12_000], 22_001),
        ];
        for (receipts, lost) in CASES {
            let (actions, _link) = bundle();
            let mut engine = machine(&actions);
            establish(&actions.link);
            actions.link.fact_established_at(|slot| *slot = Some(1_000));
            assert_eq!(
                actions.adopted_lease_ms(),
                LEASE,
                "the bundle's lease, no peer's"
            );
            let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
            let mut judged = alloc::vec::Vec::new();
            while judged.len() < 6 {
                let wake = crate::drive::lease_wake_deadline(&*actions).expect("a lease");
                for &receipt in receipts.iter().filter(|&&at| at <= wake) {
                    actions.stamp_rx_activity_at(receipt);
                }
                let seen = lease_checks(&mut timers, &mut engine, &actions, wake);
                judged.push(wake);
                if seen.contains(&LeaseCheckOutcome::Expired) {
                    break;
                }
            }
            assert_eq!(
                judged.last(),
                Some(&lost),
                "after messages at {receipts:?}, judged at {judged:?}"
            );
        }
    }

    /// A link this end told its end is lost a lease after the tell at the latest, though its peer
    /// goes on speaking, and no keep-alive it sends no more asks for a step before. The CONTROLs
    /// are a link that takes sends and one whose writer is gone, told nothing: each is lost a lease
    /// after its last message. Turned red by a lease that counts a told link's messages
    /// (`told_end` left out of `lease_deadlines`), or a keep-alive's deadline read of a link that
    /// speaks no more (`check_link_deadlines`), which is due at every step once its tick ended.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "session-unicast-accept",
        feature = "codec-close"
    ))]
    #[test]
    fn a_link_told_its_end_is_lost_a_lease_after_it_though_its_peer_speaks_on() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        const TOLD_MS: u64 = 5_000;
        const HEARD_MS: u64 = 9_000;
        let up = || {
            let (actions, link) = bundle();
            super::lend_for_own_messages(&link);
            actions.enter_established();
            actions.link.set_keepalive_armed(true);
            actions
                .link
                .fact_established_at(|slot| *slot = Some(TOLD_MS));
            (actions, link)
        };
        let heard = |actions: &Actions| {
            actions
                .link
                .fact_last_inbound_at(|slot| *slot = Some(HEARD_MS));
            crate::drive::lease_wake_deadline(actions)
        };
        let (open, _link) = up();
        let lease = open.adopted_lease_ms();
        let last = Some(super::lapse_ms(HEARD_MS, lease));
        assert_eq!(heard(&open), last, "CONTROL: a link that takes sends");
        let (gone, _link) = up();
        gone.link.tx.transport_available.close();
        assert_eq!(heard(&gone), last, "CONTROL: a link whose writer is gone");

        let (told, _link) = up();
        told.tell_link_end(crate::close_reason::CloseReason::Generic);
        let lost_ms = super::lapse_ms(TOLD_MS, lease);
        assert_eq!(heard(&told), Some(lost_ms), "counted from the tell");
        // Paced after the last send, the tell is that send, and no tick is read.
        #[cfg(not(feature = "carries-keep-alive-after-send"))]
        {
            told.link
                .fact_keepalive_tick_at(|slot| *slot = Some(TOLD_MS + 1_000));
            assert_eq!(
                heard(&told),
                Some(lost_ms + 1_000),
                "the tick it was told in"
            );
            told.link
                .fact_keepalive_tick_at(|slot| *slot = Some(TOLD_MS));
        }
        assert!(
            TOLD_MS + told.keepalive_interval_ms() < HEARD_MS,
            "CONTROL: the tick it was told in ended"
        );
        let mut engine = machine(&told);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        told.link.rearm();
        assert!(lease_checks(&mut timers, &mut engine, &told, HEARD_MS).is_empty());
        assert_eq!(
            told.link.held_due_ms(),
            Some(lost_ms),
            "due no sooner than its loss"
        );
        assert_eq!(
            lease_checks(&mut timers, &mut engine, &told, lost_ms),
            [LeaseCheckOutcome::Expired]
        );
    }

    /// The watch of the peer's initial declarations counts from the establishment stamp the lease
    /// read, so a running watch adds no hold of the stamps. Turned red by a watch that reads the
    /// stamps again.
    #[cfg(feature = "declaration-sync-watch")]
    #[test]
    fn the_declaration_watch_reads_the_stamps_the_lease_read() {
        let (actions, _link) = bundle();
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        // A first event noted: the watch runs from the establishment.
        actions
            .peer_declaration_progress_ms
            .store(0, core::sync::atomic::Ordering::Release);
        let expiry = super::lapse_ms(100, actions.adopted_lease_ms());
        let watch = actions.declaration_watch_deadline();
        let mut deadline = None;
        let holds = holds_in(|| deadline = crate::drive::lease_wake_deadline(&*actions));
        assert_eq!(
            deadline,
            Some(watch.map_or(expiry, |watch| watch.min(expiry))),
            "the earlier of the expiry and the watch"
        );
        assert_eq!(
            holds, 0,
            "the stamps and the peer's lease are read under no lock"
        );
    }

    /// A due lease is judged by the deadlines its wake was read from: the stamps and the peer's
    /// lease are read once, and the expiry is what the driver is told. Turned red by timers that
    /// read the deadlines again to judge them, or that judge a lease before it is due.
    #[test]
    fn a_due_lease_is_judged_by_the_deadlines_its_wake_read() {
        use crate::driver_loop::IterationEvent;
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = crate::drive::new_session_engine::<super::PlainRuntime, super::StillClock>(
            &actions,
            super::NoEntropy,
        );
        engine.initialize().unwrap_or_else(|never| match never {});
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let expiry = super::lapse_ms(100, actions.adopted_lease_ms());
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut outcomes = alloc::vec::Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Lease(outcome) = event {
                outcomes.push(outcome);
            }
        };
        timers.fire_due(&mut engine, &*actions, expiry - 1, &mut sink);
        let holds = holds_in(|| timers.fire_due(&mut engine, &*actions, expiry, &mut sink));
        assert_eq!(
            outcomes,
            [LeaseCheckOutcome::Expired],
            "nothing before the expiry, the expiry at it"
        );
        assert_eq!(
            holds, 0,
            "the stamps and the peer's lease are read under no lock"
        );
    }

    /// A session that bounds how long its peer may take nothing ends the link once it has for that
    /// long, as one whose lease ran out and no sooner, and is due then; one that bounds nothing asks
    /// its link nothing. Turned red by timers that leave the bound out of the due, that end the link
    /// before the bound, or that ask a link the bound of naught names.
    #[cfg(feature = "reader-never-waits")]
    #[test]
    fn a_link_that_takes_nothing_is_ended_at_the_stated_bound_and_asked_nothing_without_one() {
        use crate::driver_loop::IterationEvent;
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        use core::sync::atomic::Ordering;

        const FROM_MS: u64 = 100;
        for (bound_ms, ends) in [(0, false), (300, true)] {
            let link = alloc::sync::Arc::new(super::CountingLink::default());
            link.untaken_from_ms.store(FROM_MS, Ordering::SeqCst);
            let mut params = super::params();
            params
                .limits
                .select_link_tx_no_progress_ms(bound_ms)
                .expect("the test build keeps the limit's whole range");
            let actions = Actions::new_generic(super::sink_of(&link), params, super::StillClock)
                .expect("the heap has room");
            let mut engine = machine(&actions);
            establish(&actions.link);
            actions
                .link
                .fact_established_at(|slot| *slot = Some(FROM_MS));
            let end_ms = FROM_MS + 300;
            assert!(
                super::lapse_ms(FROM_MS, actions.adopted_lease_ms()) > end_ms,
                "CONTROL: the lease has time left"
            );
            let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
            let mut outcomes = alloc::vec::Vec::new();
            let mut sink = |event: IterationEvent<'_, '_>| {
                if let IterationEvent::Lease(outcome) = event {
                    outcomes.push(outcome);
                }
            };
            for now_ms in [FROM_MS, end_ms - 1] {
                timers.fire_due(&mut engine, &*actions, now_ms, &mut sink);
            }
            let due_ms = timers.due_ms(&mut engine, &*actions, end_ms - 1);
            timers.fire_due(&mut engine, &*actions, end_ms, &mut sink);
            let looks = link.looks.load(Ordering::SeqCst);
            if ends {
                assert_eq!(outcomes, [LeaseCheckOutcome::Expired], "at the bound alone");
                assert!(due_ms.is_some_and(|due_ms| due_ms <= end_ms), "{due_ms:?}");
                assert!(looks > 0);
            } else {
                assert!(outcomes.is_empty(), "{outcomes:?}");
                assert_eq!(looks, 0, "a session that bounds nothing asks nothing");
            }
        }
    }

    /// What a timer sends it sends under the hold of the driver's sends, and a tick the line spoke
    /// in takes none: it would wait behind another send for nothing to write. The CONTROL is the
    /// KeepAlive written. Turned red by a KeepAlive written with no hold (`send_owed_keep_alive`
    /// writing it itself), or by a hold taken whatever the tick came to.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_tick_sends_its_keepalive_under_the_drivers_hold_and_a_spoken_tick_takes_none() {
        use crate::driver_loop::{EventSink, IterationEvent};
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        use core::sync::atomic::Ordering;

        /// Reads what the link had written round each step it holds its sends for.
        struct Holds<'a>(&'a super::CountingLink, alloc::vec::Vec<usize>);

        impl EventSink for Holds<'_> {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn sends(&mut self, _waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                let before = self.0.written.load(Ordering::SeqCst);
                step.call();
                self.1.push(self.0.written.load(Ordering::SeqCst) - before);
                true
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let (actions, link, interval) = keeping_alive();
        let mut engine = machine(&actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let before = link.written.load(Ordering::SeqCst);
        let mut sink = Holds(&link, alloc::vec::Vec::new());
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert_eq!(sink.1, [1], "the KeepAlive, inside the one hold");
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before + 1,
            "CONTROL: one KeepAlive, none outside the hold"
        );
        actions.link.tx.transmitted.mark();
        timers.fire_due(&mut engine, &*actions, 2 * interval, &mut sink);
        assert_eq!(sink.1, [1], "a tick the line spoke in holds nothing");
    }

    /// A KeepAlive due while another send holds the link is not waited for to the end: the turn
    /// ends with none sent and one owed, the link is due again at once and not at the next tick,
    /// since the take that refused it waited its turn already, and the first turn after the link is
    /// let go of sends it. CONTROL: the turn that found the link held asked for it. Turned red by
    /// a KeepAlive asked to wait to the end, by one refused and not owed, or by an owed one left
    /// to the next tick.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_keepalive_that_finds_its_link_held_is_owed_and_asked_for_again_at_once() {
        use crate::driver_loop::{EventSink, IterationEvent};
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        use core::sync::atomic::Ordering;
        /// A host whose link another send holds while `held`, and the steps asked of it.
        struct Held {
            held: bool,
            asked: usize,
        }

        impl EventSink for Held {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn sends(&mut self, waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                self.asked += 1;
                assert!(!waits || !self.held, "a step waits for the send");
                if !self.held {
                    step.call();
                }
                !self.held
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let (actions, link, interval) = keeping_alive();
        let mut engine = machine(&actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut sink = Held {
            held: true,
            asked: 0,
        };
        let before = link.written.load(Ordering::SeqCst);
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert_eq!(
            sink.asked, 1,
            "CONTROL: the link was asked for, once a turn"
        );
        assert!(actions.owes_keep_alive(), "the KeepAlive is owed");
        assert!(actions.keep_alive_kept_out(), "for the send that held it");
        let asked = sink.asked;
        assert_eq!(
            timers.due_ms(&mut engine, &*actions, interval),
            Some(interval),
            "due again at once"
        );
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert!(sink.asked > asked, "the next turn asks for the link again");
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before,
            "nothing is written beside the send"
        );
        sink.held = false;
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before + 1,
            "one KeepAlive once the link is let go of"
        );
        assert!(!actions.owes_keep_alive(), "and none owed");
    }

    /// A KeepAlive kept out by a send that has it due as it lets go is not asked for until then: the
    /// link's due after the turn that asked is the next tick's, and a turn before it asks for
    /// nothing. Once the send let go the next turn sends it, its tick far off. CONTROL: it is owed
    /// meanwhile, nothing written. Turned red by one that is due again at once however the host
    /// answered (`send_keep_alive` telling every refusal as one to ask again), or by a let go that
    /// leaves the link's due as held (`due_as_let_in`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_keepalive_its_holder_lets_in_is_asked_for_as_it_lets_go_and_no_sooner() {
        use crate::driver_loop::{EventSink, IterationEvent};
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;
        use core::sync::atomic::Ordering;

        /// A host whose link another send holds while `held`, which has what it kept out due as it
        /// lets go, and the steps asked of it.
        struct Told {
            held: bool,
            asked: usize,
        }

        impl EventSink for Told {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn sends(&mut self, waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                self.asked += 1;
                assert!(!waits || !self.held, "a step waits for the send");
                if !self.held {
                    step.call();
                }
                true
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let (actions, link, interval) = keeping_alive();
        let mut engine = machine(&actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut sink = Told {
            held: true,
            asked: 0,
        };
        let before = link.written.load(Ordering::SeqCst);
        // The turn that ends the tick has the deadlines read anew, and the one after holds them.
        for _ in 0..2 {
            timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        }
        assert!(sink.asked > 0, "CONTROL: the link was asked for");
        assert!(actions.owes_keep_alive(), "CONTROL: the KeepAlive is owed");
        assert_eq!(
            timers.due_ms(&mut engine, &*actions, interval),
            Some(2 * interval),
            "due at the next tick"
        );
        let asked = sink.asked;
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert_eq!(sink.asked, asked, "nothing asked for before the let go");
        sink.held = false;
        actions.due_as_let_in();
        timers.fire_due(&mut engine, &*actions, interval, &mut sink);
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before + 1,
            "one KeepAlive as the send lets go"
        );
        assert!(!actions.owes_keep_alive(), "and none owed");
    }

    /// The bundle the timers are handed, and the machine over it.
    type Actions = super::SessionLinkActions<super::PlainRuntime, super::StillClock>;
    type Machine = crate::drive::SessionEngine<super::PlainRuntime, super::StillClock>;

    /// The session's machine over `actions`, entered in its initial state.
    fn machine(actions: &alloc::sync::Arc<Actions>) -> Machine {
        let mut engine = crate::drive::new_session_engine::<super::PlainRuntime, super::StillClock>(
            actions,
            super::NoEntropy,
        );
        engine.initialize().unwrap_or_else(|never| match never {});
        engine
    }

    /// The lease's checks a step of `timers` at `now_ms` raises.
    fn lease_checks(
        timers: &mut crate::transport_timers::TransportTimers,
        engine: &mut Machine,
        actions: &Actions,
        now_ms: u64,
    ) -> alloc::vec::Vec<crate::lease::LeaseCheckOutcome> {
        use crate::driver_loop::IterationEvent;
        let mut seen = alloc::vec::Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Lease(outcome) = event {
                seen.push(outcome);
            }
        };
        timers.fire_due(engine, actions, now_ms, &mut sink);
        seen
    }

    /// Timers that read the deadlines keep them: a step before the first of them falls due reads
    /// no stamp and no lease. The stamps and the peer's lease are words, read under no lock, so
    /// what a step reads is told by what it judges: the lease is cut short after the first step
    /// through its door, which re-arms nothing, and a step that read it again would judge the
    /// earlier expiry. Turned red by timers that read the deadlines at every step.
    #[test]
    fn a_step_before_the_deadlines_fall_due_reads_none_of_them() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        assert!(
            101 < 100 + 1 + actions.adopted_lease_ms(),
            "CONTROL: 101 is before the expiry"
        );
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(
            lease_checks(&mut timers, &mut engine, &actions, 100).is_empty(),
            "CONTROL: nothing is due at the establishment"
        );
        let held = actions.link.held_due_ms();
        assert!(held.is_some(), "CONTROL: the step held the due it read");
        actions.fact_peer_open_lease_ms(|slot| *slot = Some(0));
        assert_eq!(
            actions.link.held_due_ms(),
            held,
            "CONTROL: the lease's door re-arms nothing"
        );
        assert!(
            lease_checks(&mut timers, &mut engine, &actions, 101).is_empty(),
            "a step before the expiry it holds reads nothing and judges nothing"
        );
        // The due is the link's word, which every timers of the link read: re-armed, it is read
        // anew by the next step.
        actions.link.rearm();
        assert_eq!(
            lease_checks(&mut timers, &mut engine, &actions, 101),
            [LeaseCheckOutcome::Expired],
            "CONTROL: a step that reads the lease at 101 judges it expired"
        );
    }

    /// A receipt moves the lease's deadline later with one store and no count: the timers find the
    /// later deadline when the one they held comes, and judge the lease at the later one. Turned
    /// red by timers that judge the deadline they held without reading it again.
    #[test]
    fn a_receipt_moves_the_lease_later_and_the_timers_find_it_when_the_old_deadline_comes() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let lease = actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| lease_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(step(100).is_empty());
        let held = actions.link.held_due_ms();
        actions.link.note_received_at(250);
        assert_eq!(
            actions.link.held_due_ms(),
            held,
            "a receipt re-arms nothing"
        );
        assert!(
            step(super::lapse_ms(100, lease)).is_empty(),
            "the deadline held comes, and the lease read again runs on"
        );
        let later = super::lapse_ms(250, lease);
        assert!(step(later - 1).is_empty());
        assert_eq!(
            step(later),
            [LeaseCheckOutcome::Expired],
            "the lease ends when the receipt has it end"
        );
    }

    /// A stamp changed through its door may bring a deadline earlier, so the timers read the
    /// deadlines again at the next step; a door only read counts nothing. Turned red by a door that
    /// re-arms nothing when it changes its stamp (the earlier expiry missed), or one that re-arms on a
    /// read.
    #[test]
    fn a_stamp_changed_through_its_door_has_the_timers_read_again() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(900));
        let lease = actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| lease_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(step(900).is_empty());
        let held = actions.link.held_due_ms();
        assert!(held.is_some(), "CONTROL: the step held the due it read");
        let _ = actions.link.fact_established_at(|slot| *slot);
        assert_eq!(
            actions.link.held_due_ms(),
            held,
            "a door only read re-arms nothing"
        );
        actions.link.fact_established_at(|slot| *slot = Some(10));
        assert_eq!(
            actions.link.held_due_ms(),
            None,
            "a door written re-arms the due"
        );
        assert_eq!(
            step(10 + 1 + lease),
            [LeaseCheckOutcome::Expired],
            "the earlier expiry is judged at its time"
        );
    }

    /// A step that moves the session's machine to another state has the timers read the
    /// deadlines anew: the handshake's deadline is the state's, and a step that leaves the Opening
    /// for Closing (an InitAck refused) owes the Closing's hold, not the Opening's bound. An event
    /// the state has no use for re-arms nothing. Turned red by a step that leaves the due held in
    /// the state before (`crate::drive::step_session`).
    #[test]
    fn a_step_that_moves_the_machine_has_the_timers_read_again() {
        use crate::drive::step_session;
        use crate::session_fsm_unicast::{
            SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
        };
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        step_session(
            &mut engine,
            E::OutboundStart,
            &mut crate::driver_loop::Unread,
        );
        step_session(&mut engine, E::LinkOpened, &mut crate::driver_loop::Unread);
        assert_eq!(engine.get_current_state(), S::SentInitSyn, "CONTROL");
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let opening = timers.due_ms(&mut engine, &*actions, 0);
        let held = actions.link.held_due_ms();
        assert!(held.is_some(), "CONTROL: the Opening's bound is held");

        step_session(
            &mut engine,
            E::OpenAckReceived,
            &mut crate::driver_loop::Unread,
        );
        assert_eq!(engine.get_current_state(), S::SentInitSyn, "CONTROL");
        assert_eq!(
            actions.link.held_due_ms(),
            held,
            "an event the state has no use for re-arms nothing"
        );

        step_session(
            &mut engine,
            E::FramingError,
            &mut crate::driver_loop::Unread,
        );
        assert_eq!(engine.get_current_state(), S::Closing, "CONTROL");
        assert_eq!(
            actions.link.held_due_ms(),
            None,
            "a step into another state re-arms the due"
        );
        let closing = timers.due_ms(&mut engine, &*actions, 0);
        assert!(
            closing
                .zip(opening)
                .is_some_and(|(closing, opening)| closing < opening),
            "the Closing's hold ({closing:?}) comes before the Opening's bound ({opening:?})"
        );
    }

    /// A duty armed after the timers read the deadlines without it is read at the next step: its
    /// door re-arms the due. Turned red by an arming that leaves the held due.
    #[test]
    fn a_duty_armed_after_a_read_has_the_timers_read_again() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let lease = actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| lease_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(
            step(100).is_empty(),
            "CONTROL: no lease while the monitor is not running"
        );
        establish(&actions.link);
        assert_eq!(step(100 + 1 + lease), [LeaseCheckOutcome::Expired]);
    }

    /// The due a step is told is the one the timers hold, read again by the next step only where
    /// what it was read under changed: a stamp changed through its door has the due at once, for
    /// the next step to read; a receipt, which moves the lease only later, leaves the held
    /// deadline answered, early and never late, until the check at it reads the later one; and
    /// after that check a lease cut short through its door, which counts no move, leaves the due
    /// the check read. The CONTROL is the lease read now: it wakes earlier. Turned red by a wait
    /// that keeps its deadline across a door's move (the earlier expiry missed), by one that reads
    /// the stamps at every call (the receipt's expiry answered before the check), or by a due that
    /// reads the stamps and the clock between steps.
    #[test]
    fn a_step_is_told_the_due_the_timers_hold() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::{due_ms, TransportTimers};

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(900));
        let lease = actions.adopted_lease_ms();
        let lapse = |heard_ms| super::lapse_ms(heard_ms, lease);
        let first = lapse(10);
        assert!(950 < first, "CONTROL: 950 is before either expiry");
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 900).is_empty());
        assert_eq!(due_ms(&*actions, 900), Some(lapse(900)), "the expiry read");
        actions.link.fact_established_at(|slot| *slot = Some(10));
        assert_eq!(
            due_ms(&*actions, 900),
            Some(900),
            "a door's move has the due at once"
        );
        assert!(lease_checks(&mut timers, &mut engine, &actions, 900).is_empty());
        assert_eq!(
            due_ms(&*actions, 900),
            Some(first),
            "and the next step reads it"
        );
        actions.link.note_received_at(950);
        assert_eq!(
            due_ms(&*actions, 901),
            Some(first),
            "a receipt leaves the held expiry"
        );
        assert!(
            lease_checks(&mut timers, &mut engine, &actions, first).is_empty(),
            "the check at it reads the later one and judges nothing"
        );
        let held = Some(lapse(950));
        assert_eq!(
            due_ms(&*actions, first),
            held,
            "and the wait answers the later one"
        );
        actions.fact_peer_open_lease_ms(|slot| *slot = Some(0));
        let now = crate::drive::lease_wake_deadline(&*actions);
        assert_ne!(now, held, "CONTROL: the lease cut short wakes earlier");
        assert_eq!(
            due_ms(&*actions, first),
            held,
            "the step was told the due the check read"
        );
    }

    /// A duty armed after a check has the due at once, its door re-arming it, and the next step
    /// reads the duty's: the due a step is told is never later than the duty's own. The CONTROL is
    /// the due before the duty is armed: none. Turned red by a due that keeps what the last check
    /// read after a duty was armed.
    #[test]
    fn a_duty_armed_after_a_check_is_in_the_next_steps_due() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::{due_ms, TransportTimers};

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(due_ms(&*actions, 100), None, "CONTROL: nothing is armed");
        establish(&actions.link);
        let wake = crate::drive::lease_wake_deadline(&*actions);
        assert!(wake.is_some(), "CONTROL: the armed lease has a wake");
        assert_eq!(
            due_ms(&*actions, 100),
            Some(100),
            "the duty armed has the due at once"
        );
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            due_ms(&*actions, 100),
            wake,
            "the next step read the duty's"
        );
    }

    /// A step of the timers in a handshake holds the handshake's bound in the link's word, beside
    /// the lease's and the keep-alive's: a wait that reads the word alone ends at the bound, and
    /// no reader of the due reads the handshake's tracker itself; a step after a re-arm holds the
    /// bound the state was first seen with. The CONTROL is the state, which waits on a bound, and
    /// the word before the step, to be read. Turned red by a step that holds the lease's and the
    /// keep-alive's due alone in a handshake, which a driver that reads the word finds due never.
    #[test]
    fn a_step_in_a_handshake_holds_its_bound_in_the_links_word() {
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
        use crate::session_timeouts::{handshake_deadline_for, SessionTimeouts};
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        engine.process_event(E::OutboundStart);
        engine.process_event(E::LinkOpened);
        let bound = handshake_deadline_for(
            engine.get_current_state(),
            &SessionTimeouts::spec_defaults(),
        )
        .expect("CONTROL: an opened initiator waits on its handshake's bound")
        .deadline_ms;
        assert_eq!(
            actions.link.held_due_ms(),
            None,
            "CONTROL: the word is to be read"
        );
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            actions.link.held_due_ms(),
            Some(100 + 1 + bound),
            "the word holds the handshake's bound, counted from the end of the step's millisecond"
        );
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, 100),
            Some(100 + 1 + bound),
            "and a reader of the due is told it"
        );
        actions.link.rearm();
        assert!(lease_checks(&mut timers, &mut engine, &actions, 110).is_empty());
        assert_eq!(
            actions.link.held_due_ms(),
            Some(100 + 1 + bound),
            "a later step holds the bound armed when the state was first seen"
        );
    }

    /// A due re-armed is the next step's to read: a reader of the link's due is told it is due at
    /// once and writes nothing, and the step after reads the deadlines and holds them. The CONTROL
    /// is the due the step held before the re-arm. Turned red by a reader that reads the deadlines
    /// itself, which answers the deadline and holds it where only a step holds.
    #[test]
    fn a_rearmed_due_is_read_by_the_next_step_and_by_no_reader() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let wake = crate::drive::lease_wake_deadline(&*actions);
        assert!(wake.is_some(), "CONTROL: the armed lease has a wake");
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            actions.link.held_due_ms(),
            wake,
            "CONTROL: the step held the wake"
        );
        actions.link.rearm();
        assert!(
            crate::transport_timers::due_ms(&*actions, 100).is_some_and(|due| due <= 100),
            "a due re-armed is due at once"
        );
        assert_eq!(
            actions.link.held_due_ms(),
            None,
            "the reader wrote nothing: the due is still to be read"
        );
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, 100),
            wake,
            "the next step read it"
        );
    }

    /// A request from outside the link's loop has the link's due at once from the raise until the
    /// loop took it, whoever reads the deadlines meanwhile, so a driver that reads the due alone
    /// services it; the step after holds the lease's wake again. The CONTROL is the due the step
    /// held before the raise. Turned red by a raise that re-arms nothing
    /// (`SessionLinkActions::owe_request`), or by a reading of the deadlines that holds the lease's
    /// while the request stands (`TransportTimers::read_due`).
    #[test]
    fn a_request_from_outside_is_due_at_once_until_it_is_taken() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let wake = crate::drive::lease_wake_deadline(&*actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            actions.link.held_due_ms(),
            wake,
            "CONTROL: the lease's wake"
        );
        let at_once = |actions: &Actions| {
            crate::transport_timers::due_ms(actions, 100).is_some_and(|due| due <= 100)
        };
        assert!(!at_once(&actions), "CONTROL: nothing is due yet");
        actions.request_congestion_close();
        assert!(at_once(&actions), "the raise has it due");
        let read = timers.due_ms(&mut engine, &actions, 100);
        assert!(
            read.is_some_and(|due| due <= 100) && at_once(&actions),
            "a reading of the deadlines leaves it due"
        );
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert!(at_once(&actions), "and so does a step that took none");
        assert!(actions.take_congestion_close());
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert_eq!(
            actions.link.held_due_ms(),
            wake,
            "taken, it is due no longer"
        );
    }

    /// A link whose writer ended under its session is due at once until a step of its loop read it,
    /// whoever reads the deadlines meanwhile, and the step after holds the lease's wake again, so a
    /// link that never tells its loss is not read without end. The CONTROL is the lease's wake a
    /// waiter's reading holds while the sends are open. Turned red by a waiter's reading that holds
    /// the lease's wake over the end (`TransportTimers::read_due`), or by a step that leaves the due
    /// at once.
    #[test]
    fn a_link_that_ended_under_its_session_is_due_at_once_until_a_step_reads_it() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let wake = crate::drive::lease_wake_deadline(&*actions);
        assert!(
            wake.is_some_and(|wake| wake > 100),
            "CONTROL: the lease wakes"
        );
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        actions.link.tx.transport_available.open();
        assert_eq!(
            timers.due_ms(&mut engine, &actions, 100),
            wake,
            "CONTROL: a waiter's reading holds the lease's wake"
        );
        actions.link.tx.transport_available.close();
        actions.link.rearm();
        let read = timers.due_ms(&mut engine, &actions, 100);
        assert!(
            read.is_some_and(|due| due <= 100) && actions.link.held_due_ms().is_none(),
            "a waiter's reading leaves it to the step: {read:?}"
        );
        assert!(lease_checks(&mut timers, &mut engine, &actions, 100).is_empty());
        assert!(
            actions.link.held_due_ms().is_none_or(|due| due > 100)
                && crate::transport_timers::due_ms(&*actions, 100) != Some(100),
            "the step read it"
        );
    }

    /// A peer is lost a whole lease after its last receipt, and not before, whenever the receipt
    /// came: the held due comes, the deadlines are read again and the time left is held. Turned red by a check that judges the due it held without reading the receipt, or
    /// that expires the peer a millisecond before its time.
    #[test]
    fn the_lease_expires_a_whole_lease_after_the_last_receipt() {
        use crate::lease::LeaseCheckOutcome;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        let lease = actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| lease_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(step(100).is_empty());
        actions.link.note_received_at(500);
        let lost = super::lapse_ms(500, lease);
        assert!(step(lost - 1).is_empty(), "its time has not wholly passed");
        assert_eq!(step(lost), [LeaseCheckOutcome::Expired]);
    }

    /// Receipts that keep coming hold the peer for good, and the deadlines are read again once a
    /// lease at most: a step between reads one word. Turned red by a due re-armed by a receipt (a
    /// read at every step), or a lease judged on the due it held.
    #[test]
    fn receipts_that_keep_coming_hold_the_peer_with_one_read_a_lease() {
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link) = bundle();
        let mut engine = machine(&actions);
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(0));
        let lease = actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut reads = 0_u64;
        let mut held = None;
        for now_ms in (0..=10 * lease).step_by(7) {
            actions.link.note_received_at(now_ms);
            assert!(
                lease_checks(&mut timers, &mut engine, &actions, now_ms).is_empty(),
                "no check is judged while the peer is heard"
            );
            let due = actions.link.held_due_ms();
            if due != held {
                reads += 1;
                held = due;
            }
        }
        assert!(
            (9..=11).contains(&reads),
            "at most one read a lease, ten leases: {reads}"
        );
    }

    /// The first event of the peer's declarations begins their watch, which gives the lease a
    /// deadline it did not have, and re-arms the due; a later one moves the watch only later and
    /// re-arms nothing. Turned red by a first event that re-arms nothing, or a later one that does.
    #[cfg(feature = "declaration-sync-watch")]
    #[test]
    fn the_first_event_of_the_peers_declarations_rearms_the_due() {
        use crate::driver_loop::IterationEvent;
        let (actions, _link) = bundle();
        let hold = |due_ms| {
            actions.link.begin_due_read();
            actions.link.hold_due(due_ms);
        };
        hold(7);
        actions.note_declaration_progress(IterationEvent::AppWake);
        assert_eq!(actions.link.held_due_ms(), None, "the watch begun");
        hold(7);
        actions.note_declaration_progress(IterationEvent::AppWake);
        assert_eq!(
            actions.link.held_due_ms(),
            Some(7),
            "a later event moves the watch only later"
        );
    }

    /// A build without the watch of the peer's initial declarations (`declaration-sync-watch`,
    /// which only the tokio runtime names) wakes for the lease alone: an event noted begins no
    /// watch and counts no move, and the wake is the lease's expiry. Turned red by a watch that a
    /// build without the feature still begins on the first event noted.
    #[cfg(not(feature = "declaration-sync-watch"))]
    #[test]
    fn a_build_without_the_declaration_watch_wakes_for_the_lease_alone() {
        use crate::driver_loop::IterationEvent;
        let (actions, _link) = bundle();
        establish(&actions.link);
        actions.link.fact_established_at(|slot| *slot = Some(100));
        actions.link.begin_due_read();
        actions.link.hold_due(7);
        actions.note_declare_finals_in(IterationEvent::AppWake);
        actions.note_declare_finals_in(IterationEvent::AppWake);
        assert_eq!(
            actions.link.held_due_ms(),
            Some(7),
            "no watch begun, so the due is not re-armed"
        );
        assert_eq!(
            crate::drive::lease_wake_deadline(&*actions),
            Some(super::lapse_ms(100, actions.adopted_lease_ms())),
            "the wake is the lease's own expiry"
        );
    }

    /// The keepalive deadline counts from the later of the establishment and the tick's start, and
    /// reads them under no lock. Turned red by a deadline that takes a lock to read a stamp.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_keepalive_deadline_reads_its_two_stamps_under_no_lock() {
        let (actions, _link) = bundle();
        actions.link.set_keepalive_armed(true);
        actions.link.fact_established_at(|slot| *slot = Some(300));
        actions
            .link
            .fact_keepalive_tick_at(|slot| *slot = Some(200));
        let interval = actions.keepalive_interval_ms();
        let mut deadline = None;
        let holds = holds_in(|| deadline = crate::drive::keepalive_wake_deadline(&*actions));
        assert_eq!(
            deadline,
            Some(300 + interval),
            "the later stamp is the baseline"
        );
        assert_eq!(
            holds, 0,
            "the stamps and the peer's lease are read under no lock"
        );
    }

    /// Every stamp is the closed transport's: a reopen clears the three, lowers the lease duty that
    /// reads them, and stops the keepalive worker with its word. Turned red by a reopen that leaves
    /// one of them standing.
    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopen_clears_every_stamp() {
        let (actions, _link) = bundle();
        actions.link.fact_established_at(|slot| *slot = Some(1));
        actions.link.fact_last_inbound_at(|slot| *slot = Some(2));
        actions.link.fact_keepalive_tick_at(|slot| *slot = Some(3));
        establish(&actions.link);
        actions.reset_for_reopen(actions.kernel_peer());
        assert_eq!(actions.link.stamps(), LinkStamps::default());
        #[cfg(feature = "transport-keepalive")]
        assert!(
            !actions.link.keepalive_armed(),
            "the keepalive worker stops with its word's clear"
        );
        assert!(
            !actions.link.lease_armed(),
            "the lease is lowered with them"
        );
        assert!(crate::drive::lease_deadlines(&*actions).is_none());
    }

    /// The lease reads the stamps only while the session is established: before it, in the
    /// instant of a reopen between the phase's fall and the stamps' clear, and after the
    /// machine left `Established`, it is answered with nothing whatever the stamps hold. The
    /// CONTROL is the established session, which reads them. Turned red by a reader that does not
    /// ask the phase (`drive::lease_deadlines`), or a phase that reads `Ended` as established.
    #[test]
    fn the_lease_reads_the_stamps_only_while_the_session_is_established() {
        let (actions, _link) = bundle();
        let deadlines = || crate::drive::lease_deadlines(&*actions);
        actions.link.fact_established_at(|slot| *slot = Some(7));
        actions.link.fact_last_inbound_at(|slot| *slot = Some(9));
        assert!(!actions.link.lease_armed());
        assert!(deadlines().is_none(), "before the establishment");
        establish(&actions.link);
        assert!(actions.link.lease_armed());
        assert!(deadlines().is_some(), "CONTROL: the established session");
        actions.link.set_establish_phase(EstablishPhase::Before);
        assert!(
            deadlines().is_none(),
            "a reopen's phase fallen, its stamps standing"
        );
        establish(&actions.link);
        actions.link.leave_established();
        assert!(!actions.link.lease_armed());
        assert!(deadlines().is_none(), "after Established's exit");
    }

    /// The machine's lease duties run the monitor by the phase: `Established`'s entry raises it
    /// and its exit lowers it, each having the due read anew, and a start with no establishment
    /// runs none. Turned red by a start or a stop that leaves the held due, or a stop that leaves
    /// the session established.
    #[test]
    fn the_lease_duties_move_the_monitor_with_the_phase() {
        use crate::session_actions::SessionActionsBinding;
        use crate::session_fsm_unicast::SessionFsmUnicastActions;
        let (actions, _link) = bundle();
        let link = &actions.link;
        let hold = |due_ms| {
            link.begin_due_read();
            link.hold_due(due_ms);
        };
        let mut binding = SessionActionsBinding::<PlainRuntime, StillClock>::new(
            std::sync::Arc::clone(&actions),
            NoEntropy,
        );
        hold(500);
        binding.start_lease_monitor();
        assert!(!link.lease_armed(), "no establishment, no monitor");
        assert_eq!(link.held_due_ms(), None, "the start re-arms the due");
        binding.record_established_at();
        binding.start_lease_monitor();
        assert!(link.lease_armed(), "Established's entry runs the monitor");
        hold(500);
        binding.stop_lease_monitor();
        assert!(!link.lease_armed(), "its exit stops it");
        assert!(!actions.is_established(), "with the phase");
        assert_eq!(link.held_due_ms(), None, "the stop re-arms the due");
    }

    /// Raising a duty and lowering it each have the link's due read anew: a raised duty brings a
    /// deadline from none, a lowered one takes it away. The CONTROL is a read of the duty, which
    /// leaves the held due. Turned red by a setter that leaves the held due, or a getter that
    /// re-arms it.
    #[test]
    fn raising_and_lowering_a_duty_each_rearm_the_due() {
        let (actions, _link) = bundle();
        let link = &actions.link;
        let hold = |due_ms| {
            link.begin_due_read();
            link.hold_due(due_ms);
        };
        hold(500);
        assert!(
            !link.lease_armed(),
            "CONTROL: a new link runs no lease monitor"
        );
        assert_eq!(
            link.held_due_ms(),
            Some(500),
            "CONTROL: a read leaves the held due"
        );
        #[cfg(feature = "transport-keepalive")]
        {
            hold(500);
            link.set_keepalive_armed(true);
            assert!(link.keepalive_armed());
            assert_eq!(
                link.held_due_ms(),
                None,
                "the keepalive raised re-arms the due"
            );
            hold(500);
            link.set_keepalive_armed(false);
            assert!(!link.keepalive_armed());
            assert_eq!(
                link.held_due_ms(),
                None,
                "the keepalive lowered re-arms the due"
            );
        }
    }

    /// No stamp reads as none: the word that means none is never what a stamp is written as, so
    /// the latest instant reads as one below it, and a door that writes nothing leaves the stamp.
    /// Turned red by a stamp of the latest instant read back as none.
    #[test]
    fn the_latest_instant_is_still_a_stamp() {
        let (actions, _link) = bundle();
        actions
            .link
            .fact_last_inbound_at(|slot| *slot = Some(u64::MAX));
        assert_eq!(
            actions.link.fact_last_inbound_at(|slot| *slot),
            Some(u64::MAX - 1)
        );
        actions.link.fact_last_inbound_at(|slot| *slot = Some(4));
        assert_eq!(actions.link.fact_last_inbound_at(|slot| *slot), Some(4));
        actions.link.fact_last_inbound_at(|slot| *slot = None);
        assert_eq!(actions.link.fact_last_inbound_at(|slot| *slot), None);
    }

    /// What the lease counts from is the later of the establishment and the receipt, the one there
    /// is where the other is not, and no stamp where neither is. Turned red by a comparison that
    /// reads the word of no stamp as the latest instant.
    #[test]
    fn the_later_of_two_stamps_is_the_one_there_is() {
        use crate::session_actions::word_stamp;
        for (established, other, later) in [
            (None, None, None),
            (Some(7), None, Some(7)),
            (None, Some(7), Some(7)),
            (Some(0), None, Some(0)),
            (Some(7), Some(9), Some(9)),
            (Some(9), Some(7), Some(9)),
            (Some(u64::MAX), Some(7), Some(u64::MAX - 1)),
        ] {
            let (actions, _link) = bundle();
            let link = &actions.link;
            link.fact_established_at(|slot| *slot = established);
            link.fact_last_inbound_at(|slot| *slot = other);
            assert_eq!(
                word_stamp(link.heard_word()),
                later,
                "{established:?} and a receipt at {other:?}"
            );
        }
    }

    /// A keepalive tick ends once: the judge that read it ends it, and a second judge that read the
    /// same tick finds it ended and writes nothing. Turned red by an end that does not compare the
    /// tick it read.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_keepalive_tick_ends_once() {
        let (actions, _link) = bundle();
        use crate::session_actions::stamp_word;
        actions.link.fact_keepalive_tick_at(|slot| *slot = Some(10));
        assert!(
            actions.link.end_keepalive_tick(stamp_word(Some(10)), 20),
            "the first judge"
        );
        assert!(
            !actions.link.end_keepalive_tick(stamp_word(Some(10)), 30),
            "the second finds it ended"
        );
        assert_eq!(actions.link.stamps().keepalive_tick_at, Some(20));
        assert!(
            actions.link.end_keepalive_tick(stamp_word(Some(20)), 40),
            "the tick running now ends"
        );
        assert!(
            !actions.link.end_keepalive_tick(stamp_word(None), 50),
            "a tick read as not yet begun does not end one that runs"
        );
        assert_eq!(actions.link.stamps().keepalive_tick_at, Some(40));
    }

    /// A stopped worker leaves no tick: the keep-alive's word holds the worker's state, so the stop
    /// takes the tick it was in, a judge that read that tick ends nothing, and no judge after it
    /// sends a KeepAlive. The CONTROL is the tick the worker was in. Turned red by a stop that
    /// leaves the tick's start in the word (`LinkState::set_keepalive_armed` writing no worker
    /// only where none ran).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_stopped_keepalive_worker_leaves_no_tick_and_sends_nothing() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::session_actions::stamp_word;
        let (actions, link, interval) = keeping_alive();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        assert_eq!(check(interval), K::Emitted);
        assert_eq!(
            actions.link.stamps().keepalive_tick_at,
            Some(interval),
            "CONTROL: the worker is in the tick that began at the last"
        );
        actions.link.set_keepalive_armed(false);
        assert!(!actions.link.keepalive_armed(), "the worker stopped");
        assert_eq!(
            actions.link.stamps().keepalive_tick_at,
            None,
            "with its tick"
        );
        assert!(
            !actions
                .link
                .end_keepalive_tick(stamp_word(Some(interval)), 2 * interval),
            "a judge that read the tick before the stop ends nothing"
        );
        let before = written();
        assert_eq!(check(2 * interval), K::Inactive);
        assert_eq!(check(10 * interval), K::Inactive);
        assert_eq!(written(), before, "no KeepAlive after the stop");
    }

    /// Arming a worker that runs keeps the tick it is in, and arming one that did not run begins
    /// its first tick, which ends at the establishment. Turned red by an arming that begins the
    /// first tick over a running one (`LinkState::set_keepalive_armed` storing it whatever the
    /// word held), whose deadline would fall back to the establishment.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn arming_a_running_keepalive_worker_keeps_its_tick() {
        let (actions, _link, interval) = keeping_alive();
        let deadline = || crate::drive::keepalive_wake_deadline(&*actions);
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, interval),
            crate::lease::KeepAliveCheckOutcome::Emitted
        );
        assert_eq!(
            deadline(),
            Some(2 * interval),
            "CONTROL: the next tick ends then"
        );
        actions.link.set_keepalive_armed(true);
        assert_eq!(actions.link.stamps().keepalive_tick_at, Some(interval));
        assert_eq!(deadline(), Some(2 * interval), "the tick it was in is kept");
        actions.link.set_keepalive_armed(false);
        actions.link.set_keepalive_armed(true);
        assert_eq!(actions.link.stamps().keepalive_tick_at, None);
        assert_eq!(
            deadline(),
            Some(0),
            "a worker started again ends its first tick at once"
        );
    }

    /// The tick's door writes a tick that runs: a start written is the worker's tick, `None`
    /// written over a running tick is the worker's first, and `None` written where no worker runs
    /// starts none. Turned red by a door that starts a worker for `None`, or one whose start
    /// leaves the worker stopped.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_keepalive_tick_door_writes_a_tick_that_runs() {
        let (actions, _link) = bundle();
        let link = &actions.link;
        assert!(
            !link.keepalive_armed(),
            "CONTROL: a new link runs no worker"
        );
        link.fact_keepalive_tick_at(|slot| *slot = None);
        assert!(!link.keepalive_armed(), "none written starts none");
        link.fact_keepalive_tick_at(|slot| *slot = Some(5));
        assert!(
            link.keepalive_armed(),
            "a start written is a tick that runs"
        );
        assert_eq!(link.stamps().keepalive_tick_at, Some(5));
        link.fact_keepalive_tick_at(|slot| *slot = None);
        assert!(link.keepalive_armed(), "the worker runs on");
        assert_eq!(link.stamps().keepalive_tick_at, None, "in its first tick");
        link.fact_keepalive_tick_at(|slot| *slot = Some(u64::MAX));
        assert_eq!(
            link.stamps().keepalive_tick_at,
            Some(u64::MAX - 2),
            "the latest start is kept below the worker's two states"
        );
    }

    /// An established bundle whose keepalive worker runs, as the machine's `Established` entry
    /// leaves it, and the session's keepalive interval, its opening tick judged. The still clock
    /// stands at 0, the establishment with it, so the tick after the opening one ends at the
    /// interval.
    #[cfg(feature = "transport-keepalive")]
    fn keeping_alive() -> (
        alloc::sync::Arc<super::SessionLinkActions<super::PlainRuntime, super::StillClock>>,
        alloc::sync::Arc<super::CountingLink>,
        u64,
    ) {
        let (actions, link) = bundle();
        // A build whose link writes every frame in its ring's record writes its KeepAlive there.
        #[cfg(wz_ring_place)]
        link.lends.store(true, core::sync::atomic::Ordering::SeqCst);
        actions.enter_established();
        actions.link.arm_keepalive();
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, 0),
            crate::lease::KeepAliveCheckOutcome::Emitted,
            "CONTROL: the opening tick ends at the establishment"
        );
        let interval = actions.keepalive_interval_ms();
        (actions, link, interval)
    }

    /// The first tick ends at the establishment, as zenoh-pico's keep-alive task first turns as
    /// the transport starts: a line silent since then gets its KeepAlive at once, and the ticks
    /// after end at each interval. Turned red by a first deadline an interval after the
    /// establishment (`drive::keepalive_deadlines` adding the interval to no tick).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_first_keepalive_tick_ends_at_the_establishment() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link) = bundle();
        super::lend_for_own_messages(&link);
        actions.enter_established();
        actions.link.arm_keepalive();
        let interval = actions.keepalive_interval_ms();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(0),
            "the opening tick ends at the establishment"
        );
        let before = written();
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        assert_eq!(check(0), K::Emitted, "the line was silent since the start");
        assert_eq!(written(), before + 1, "one keepalive for it");
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(interval),
            "the next tick ends an interval later"
        );
        assert_eq!(
            check(interval - 1),
            K::WithinInterval,
            "and runs until then"
        );
        assert_eq!(check(interval), K::Emitted);
        assert_eq!(written(), before + 2);
        super::assert_own_door(&link, 2);
    }

    /// The first tick of a link this node accepted begins with its answer to the peer's OPEN and
    /// ends an interval after the establishment, as zenoh-pico's listener is not turned by a peer
    /// it accepts: no KeepAlive follows the answer, one goes an interval later if the line was
    /// silent, and its ticks go on from there. CONTROL: the answer was sent by the machine's own
    /// duty. Turned red by an answer that begins no tick
    /// (`SessionActionsBinding::send_open_ack` without `LinkState::begin_tick_at_open_answer`), and
    /// by an arming that begins the first tick over it.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "codec-open-body",
        feature = "session-unicast-accept"
    ))]
    #[test]
    fn an_accepted_links_first_keepalive_tick_begins_with_its_open_answer() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::session_actions::SessionActionsBinding;
        use crate::session_fsm_unicast::SessionFsmUnicastActions;
        let (actions, link) = bundle();
        super::lend_for_own_messages(&link);
        let mut binding = SessionActionsBinding::<PlainRuntime, StillClock>::new(
            std::sync::Arc::clone(&actions),
            NoEntropy,
        );
        binding.send_open_ack();
        assert_eq!(actions.trace_snapshot().send_open_ack, 1, "CONTROL");
        binding.record_established_at();
        binding.start_keepalive_worker();
        let interval = actions.keepalive_interval_ms();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let before = written();
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(interval),
            "the first tick ends an interval after the establishment"
        );
        assert_eq!(check(0), K::WithinInterval, "none at the establishment");
        assert_eq!(check(interval - 1), K::WithinInterval, "nor in the tick");
        assert_eq!(written(), before, "nothing was sent for it");
        assert_eq!(check(interval), K::Emitted, "the line was silent in it");
        assert_eq!(written(), before + 1, "one keepalive for it");
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(2 * interval),
            "the next tick ends an interval later"
        );
    }

    /// The ticks end at whole intervals from the establishment however late each is judged, as the
    /// peer's lease ends at whole windows from it: judged a millisecond late every time, the ticks
    /// of two lease windows still end inside them. A judge a whole tick late begins the next where
    /// it stands, so no tick is owed for the silence it slept through. Turned red by a tick that
    /// begins where its judge came to it (`drive::take_keepalive_due` ending it at `now_ms`), whose
    /// lateness adds up until the lease ends first.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn keepalive_ticks_judged_late_end_at_whole_intervals_still() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, _link, interval) = keeping_alive();
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let deadline = || crate::drive::keepalive_wake_deadline(&*actions);
        let lease = actions.adopted_lease_ms();
        let ticks = 2 * lease / interval;
        for tick in 1..=ticks {
            assert_eq!(deadline(), Some(tick * interval), "tick {tick}");
            assert_eq!(check(tick * interval + 1), K::Emitted, "tick {tick}");
        }
        assert!(
            ticks * interval <= 2 * lease,
            "CONTROL: the last of them ends inside the second window"
        );
        let slept = (ticks + 3) * interval + 1;
        assert_eq!(check(slept), K::Emitted, "one for the ticks slept through");
        assert_eq!(
            deadline(),
            Some(slept + interval),
            "and the next from there"
        );
    }

    /// Every lease window of a silent link holds as many KeepAlives as its lease is divided by,
    /// however late in a tick the judge comes, over leases of several lengths and divisions: a
    /// judge's lateness moves its own KeepAlive and none after it. The windows are counted from the
    /// establishment, each up to its end, as the lease task of a zenoh-pico peer counts them; the
    /// first, which holds the opening tick's KeepAlive before it, is not counted. Judged a whole tick
    /// late each time, every other tick is slept through, and a window still holds one. Turned red by a tick
    /// that begins where its judge came to it (`drive::take_keepalive_due`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_lease_window_holds_its_keepalives_however_late_each_tick_is_judged() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::session_init_params::KeepAliveConf;
        const WINDOWS: u64 = 12;
        for per_lease in [3u8, 4] {
            for lease in [100u64, 1_000, 10_000, 10_001, 30_000] {
                let link = alloc::sync::Arc::new(super::CountingLink::default());
                #[cfg(wz_ring_place)]
                link.lends.store(true, core::sync::atomic::Ordering::SeqCst);
                let sink: alloc::sync::Arc<dyn crate::link::BoxedLinkDriver + Send + Sync> =
                    link.clone();
                let mut params = super::params();
                params.lease_ms = lease;
                params.keep_alive = KeepAliveConf::new(per_lease.into());
                let interval = lease / u64::from(per_lease);
                for late in (0..interval)
                    .step_by((interval / 40).max(1) as usize)
                    .chain([interval - 1, interval])
                {
                    let actions = super::SessionLinkActions::<
                        super::PlainRuntime,
                        super::StillClock,
                    >::new_generic(
                        sink.clone(), params.clone(), super::StillClock
                    )
                    .expect("the heap has room");
                    actions.enter_established();
                    actions.link.arm_keepalive();
                    let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
                    assert_eq!(actions.keepalive_interval_ms(), interval, "CONTROL");
                    assert_eq!(check(late), K::Emitted, "the opening tick");
                    assert_eq!(
                        crate::drive::keepalive_wake_deadline(&*actions),
                        Some(if late < interval {
                            interval
                        } else {
                            late + interval
                        }),
                        "the tick after the opening one begins at the establishment, or at a \
                         judge a whole tick late"
                    );
                    let mut held = [0u64; WINDOWS as usize];
                    loop {
                        let due = crate::drive::keepalive_wake_deadline(&*actions)
                            .expect("the worker runs");
                        let now = due + late;
                        let window = (now - 1) / lease;
                        if window >= WINDOWS {
                            break;
                        }
                        assert_eq!(check(now), K::Emitted, "the line is silent");
                        held[window as usize] += 1;
                    }
                    let least = if late < interval {
                        u64::from(per_lease)
                    } else {
                        1
                    };
                    assert!(
                        held[1..].iter().all(|&held| held >= least),
                        "lease {lease} by {per_lease}, judged {late} ms late: {held:?}"
                    );
                }
            }
        }
    }

    /// A frame the session sent once established, before its opening tick was judged, is speech
    /// in that tick: no KeepAlive goes with it, as the frame reset the peer's lease. Turned red by
    /// an opening tick that sends whatever the line said in it.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_frame_sent_at_the_establishment_holds_back_the_opening_keepalive() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link) = bundle();
        super::lend_for_own_messages(&link);
        actions.enter_established();
        actions.link.arm_keepalive();
        actions.link.tx.transmitted.mark();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let before = written();
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        assert_eq!(check(0), K::WithinInterval, "the line spoke in it");
        assert_eq!(written(), before, "no keepalive");
        let interval = actions.keepalive_interval_ms();
        assert_eq!(check(interval), K::Emitted, "the next tick was silent");
        super::assert_own_door(&link, 1);
    }

    /// A frame whose rest waits in its link is no speech in its tick: the tick ends in the KeepAlive
    /// that writes the rest on, and one the link has no room for behind the rest is tried again at
    /// the next turn. CONTROL: a tick whose frame left no rest ends in none. Turned red by a tick
    /// that reads the hand-over alone (`crate::drive::judge_keepalive`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_tick_whose_frame_left_a_rest_owes_its_keepalive() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use core::sync::atomic::Ordering::SeqCst;
        for (rest, ends) in [(false, K::WithinInterval), (true, K::Emitted)] {
            let (actions, link, interval) = keeping_alive();
            let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
            actions.link.tx.transmitted.mark();
            link.rest.store(rest, SeqCst);
            link.refuses.store(true, SeqCst);
            assert_eq!(check(interval), K::WithinInterval, "no room, rest {rest}");
            link.refuses.store(false, SeqCst);
            assert_eq!(check(interval + 1), ends, "the next turn, rest {rest}");
        }
    }

    /// A tick the line was silent in ends in one keepalive, at its end and not before, and that
    /// keepalive is no speech in the next tick, which ends in one too: an idle line sends one per
    /// interval. Turned red by a judge that leaves its own keepalive's mark standing (no second
    /// keepalive), or by one that sends before the tick ends.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn an_idle_tick_ends_in_one_keepalive_and_so_does_the_next() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let before = written();
        assert_eq!(check(interval - 1), K::WithinInterval, "the tick runs");
        assert_eq!(written(), before, "nothing before the tick ends");
        assert_eq!(check(interval), K::Emitted, "the first tick was silent");
        assert_eq!(written(), before + 1, "one keepalive for it");
        assert_eq!(
            actions.link.stamps().keepalive_tick_at,
            Some(interval),
            "the next tick starts where it ended"
        );
        assert_eq!(
            check(2 * interval - 1),
            K::WithinInterval,
            "the next tick runs"
        );
        assert_eq!(
            check(2 * interval),
            K::Emitted,
            "the keepalive was no speech in the next tick"
        );
        assert_eq!(written(), before + 2, "one keepalive for each silent tick");
    }

    /// A KeepAlive its link has no room for is refused as such, and taken once the link has room.
    /// Turned red by a KeepAlive answered `Ok` whatever its link did (`send_keep_alive_apart`
    /// ignoring what `send_unframed` answers).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_keepalive_its_link_has_no_room_for_is_refused_for_want_of_room() {
        let (actions, link, _) = keeping_alive();
        link.refuses
            .store(true, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            actions.send_keep_alive(&mut crate::driver_loop::Unread),
            Err(crate::send_wire_error::SendWireError::NoRoom)
        );
        assert!(
            actions.link.tx.transport_available.is_open(),
            "the link stays up"
        );
        link.refuses
            .store(false, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            actions.send_keep_alive(&mut crate::driver_loop::Unread),
            Ok(())
        );
    }

    /// A silent tick whose KeepAlive its link had no room for leaves it owed, not sent: each turn
    /// tries it again while the link has none, and the first turn with room sends it, before the
    /// next tick ends, as upstream's KeepAlive waits on its link until it is written. Turned red by
    /// a refused KeepAlive counted as sent (`send_owed_keep_alive` not owing it again), or by a turn that
    /// does not pay it (`check_keepalive_deadline` without `send_owed_keep_alive`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_keepalive_its_link_had_no_room_for_is_sent_at_the_first_turn_with_room() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let before = written();
        assert!(!actions.owes_keep_alive(), "CONTROL: nothing owed at first");
        link.refuses
            .store(true, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            check(interval),
            K::WithinInterval,
            "the KeepAlive found no room"
        );
        assert!(actions.owes_keep_alive(), "and is owed");
        assert!(
            !actions.keep_alive_kept_out(),
            "for room, so no step at once is asked for it"
        );
        assert_eq!(check(interval + 1), K::WithinInterval, "still no room");
        assert!(actions.owes_keep_alive(), "still owed");
        assert_eq!(written(), before, "nothing left");
        link.refuses
            .store(false, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(
            check(interval + 2),
            K::Emitted,
            "the turn with room pays it"
        );
        assert_eq!(written(), before + 1, "one KeepAlive");
        assert!(!actions.owes_keep_alive(), "nothing owed after it");
        assert_eq!(
            check(interval + 3),
            K::WithinInterval,
            "and none sent again"
        );
        assert_eq!(written(), before + 1);
    }

    /// An owed KeepAlive is answered by the line's speech after it: the frame that spoke reset
    /// the peer's lease as the KeepAlive would have, so none is sent and none is owed. Turned red
    /// by `send_owed_keep_alive` sending whatever the line said meanwhile.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn an_owed_keepalive_is_answered_by_the_speech_after_it() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive();
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        link.refuses
            .store(true, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(check(interval), K::WithinInterval);
        assert!(actions.owes_keep_alive(), "CONTROL: the KeepAlive is owed");
        link.refuses
            .store(false, core::sync::atomic::Ordering::SeqCst);
        let before = written();
        actions.link.tx.transmitted.mark();
        assert_eq!(check(interval + 1), K::WithinInterval, "nothing sent");
        assert_eq!(written(), before);
        assert!(!actions.owes_keep_alive(), "the speech paid it");
    }

    /// A KeepAlive leaves behind the batch the session staged before it, whichever judge sends it:
    /// the tick's and the owed one's retry each write the open batch first, then the KeepAlive, by
    /// the one send of a KeepAlive. The CONTROL is the put waiting in the open batch. Turned red by
    /// a KeepAlive written without the open batch flushed before it
    /// (`SessionLinkActions::send_keep_alive` without `flush_open_batch`), or by a judge that
    /// writes the KeepAlive past that send.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "transport-batching",
        feature = "codec-push"
    ))]
    #[test]
    fn a_keepalive_leaves_behind_the_batch_staged_before_it_whichever_judge_sends_it() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use wz_codecs::wire_const::{T_MID_FRAME, T_MID_KEEP_ALIVE};
        let (actions, link, interval) = keeping_alive();
        // A session that writes in lent slots alone stages its batch in one.
        link.lends.store(
            cfg!(feature = "tx-lend-only"),
            core::sync::atomic::Ordering::SeqCst,
        );
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let stage = |key: &str| {
            let key = crate::named_key::NamedKey::literal(key).expect("a key");
            let send = crate::session_actions::SendAs {
                reliable: true,
                express: false,
                priority: crate::qos::Priority::DEFAULT,
            };
            assert_eq!(
                actions.send_plain_put_qos(key, b"v", None, send),
                Some(Ok(()))
            );
        };
        let kinds_since = |from: usize| -> alloc::vec::Vec<u8> {
            link.frames.lock().expect("the writes")[from..]
                .iter()
                .map(|frame| frame[0] & 0x1F)
                .collect()
        };
        assert_eq!(actions.batch_start(), Ok(()));

        let from = link.frames.lock().expect("the writes").len();
        stage("home/tick");
        assert!(
            kinds_since(from).is_empty(),
            "CONTROL: the put waits in the open batch"
        );
        assert_eq!(
            check(interval),
            K::Emitted,
            "the silent tick ends in a KeepAlive"
        );
        assert_eq!(
            kinds_since(from),
            [T_MID_FRAME, T_MID_KEEP_ALIVE],
            "the tick's"
        );

        link.refuses
            .store(true, core::sync::atomic::Ordering::SeqCst);
        assert_eq!(check(2 * interval), K::WithinInterval);
        assert!(actions.owes_keep_alive(), "CONTROL: the KeepAlive is owed");
        link.refuses
            .store(false, core::sync::atomic::Ordering::SeqCst);
        let from = link.frames.lock().expect("the writes").len();
        stage("home/owed");
        assert!(
            kinds_since(from).is_empty(),
            "CONTROL: the put waits in the open batch"
        );
        assert_eq!(
            check(2 * interval + 1),
            K::Emitted,
            "the turn with room pays it"
        );
        assert_eq!(
            kinds_since(from),
            [T_MID_FRAME, T_MID_KEEP_ALIVE],
            "the owed one's"
        );
        assert!(!actions.owes_keep_alive(), "nothing owed after it");
    }

    /// A frame holds back the keepalive of its own tick and of no other: the next tick, silent,
    /// ends in one, so a line that spoke once just after a tick began is silent for two intervals
    /// at most, which is inside the lease. The frame takes no stamp, so it reads no clock and no
    /// lock of the stamps. Turned red by a frame that does not mark its tick (a keepalive at the
    /// first end), by a mark that outlives the tick (none at the second), or by a frame that
    /// writes the tick's stamp.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "codec-push",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_frame_holds_back_the_keepalive_of_its_tick_alone() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive();
        let key = crate::named_key::NamedKey::literal("home/tick").expect("a key");
        let put = actions.send_plain_put_qos(
            key,
            b"v",
            None,
            super::super::SendAs {
                reliable: true,
                express: false,
                priority: crate::qos::Priority::DEFAULT,
            },
        );
        assert_eq!(put, Some(Ok(())), "CONTROL: the put left");
        assert_eq!(
            actions.link.stamps().keepalive_tick_at,
            Some(0),
            "a frame writes no stamp"
        );
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let before = written();
        assert_eq!(
            check(interval),
            K::WithinInterval,
            "the line spoke in the first tick"
        );
        assert_eq!(written(), before, "no keepalive for that tick");
        assert_eq!(
            check(2 * interval),
            K::Emitted,
            "the second tick was silent"
        );
        assert_eq!(written(), before + 1, "one keepalive for it");
        assert!(
            2 * interval < actions.adopted_lease_ms(),
            "two silent intervals are inside the lease"
        );
    }

    /// The keep-alive's checks a step of `timers` at `now_ms` raises.
    #[cfg(feature = "transport-keepalive")]
    fn keepalive_checks(
        timers: &mut crate::transport_timers::TransportTimers,
        engine: &mut Machine,
        actions: &Actions,
        now_ms: u64,
    ) -> alloc::vec::Vec<crate::lease::KeepAliveCheckOutcome> {
        use crate::driver_loop::IterationEvent;
        let mut seen = alloc::vec::Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::KeepAlive(outcome) = event {
                seen.push(outcome);
            }
        };
        timers.fire_due(engine, actions, now_ms, &mut sink);
        seen
    }

    /// The timers send the keepalive at the end of each tick they read, and read the next tick
    /// after the judge that ended one. Turned red by timers that keep the deadline they held after
    /// judging it (no second keepalive), or that send before the tick ends.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_timers_send_a_keepalive_at_the_end_of_every_silent_tick() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link, interval) = keeping_alive();
        let mut engine = machine(&actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| keepalive_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(step(0).is_empty(), "the first tick runs");
        assert!(step(interval - 1).is_empty(), "nothing before it ends");
        assert_eq!(step(interval), [K::Emitted], "the first tick was silent");
        assert!(step(interval + 1).is_empty(), "the next tick runs");
        assert_eq!(step(2 * interval), [K::Emitted], "and the next");
    }

    /// Through the timers a keepalive is sent only after a whole interval of the line's silence: a
    /// frame in a tick holds that tick's back, and the silent tick after it ends in one. Turned red
    /// by timers that send at the end of a tick the line spoke in, or skip a silent one.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn the_timers_send_a_keepalive_only_after_a_silent_interval() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let (actions, _link, interval) = keeping_alive();
        let mut engine = machine(&actions);
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut step = |now_ms| keepalive_checks(&mut timers, &mut engine, &actions, now_ms);
        assert!(step(0).is_empty(), "the first tick runs");
        actions.link.tx.transmitted.mark();
        assert_eq!(
            step(interval),
            [K::WithinInterval],
            "the line spoke in the first tick"
        );
        assert!(step(2 * interval - 1).is_empty(), "the second tick runs");
        assert_eq!(
            step(2 * interval),
            [K::Emitted],
            "the second tick was silent"
        );
    }

    /// Two judges that read the same deadlines (the tokio pacer beside the drive loop) end the
    /// tick once, and of two that find what it owes one sends it. Turned red by a judge that ends a
    /// tick another has already ended, or by a debt still standing once it is paid
    /// (`SessionLinkActions::send_owed_keep_alive` not taking it).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn a_tick_ends_once_whoever_judges_it() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive();
        let read = crate::drive::keepalive_deadlines(&*actions).expect("the worker runs");
        let before = link.written.load(core::sync::atomic::Ordering::SeqCst);
        let judge = || {
            crate::drive::judge_keepalive(
                &*actions,
                interval,
                read,
                &mut crate::driver_loop::Unread,
            )
        };
        let pay = || actions.send_owed_keep_alive(&mut crate::driver_loop::Unread);
        assert_eq!(judge(), K::WithinInterval, "the send is not the judge's");
        assert!(actions.owes_keep_alive(), "the silent tick owes one");
        assert_eq!(pay(), Some(Ok(())));
        assert_eq!(pay(), None, "a payer beside it finds none owed");
        assert_eq!(judge(), K::WithinInterval);
        assert!(
            !actions.owes_keep_alive(),
            "the second judge finds the tick ended"
        );
        assert_eq!(pay(), None);
        assert_eq!(
            link.written.load(core::sync::atomic::Ordering::SeqCst),
            before + 1,
            "one keepalive for the tick"
        );
    }

    /// What the link sent before its keepalive worker started, the handshake, is no speech in the
    /// worker's first tick, which ends in a keepalive when the line says nothing after. Turned red
    /// by a worker that starts with the mark an earlier frame left.
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn what_the_link_sent_before_its_worker_is_no_speech_in_the_first_tick() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link) = bundle();
        super::lend_for_own_messages(&link);
        actions.enter_established();
        let _ = actions.send_keep_alive(&mut crate::driver_loop::Unread);
        assert!(
            actions.link.tx.transmitted.spoke(),
            "CONTROL: a frame on a link that writes inline marks the line"
        );
        actions.link.arm_keepalive();
        let interval = actions.keepalive_interval_ms();
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, interval),
            K::Emitted
        );
        super::assert_own_door(&link, 2);
    }

    /// A link that writes inline speaks at every hand-over: a frame of either class, at any
    /// priority, marks the line, and the keepalive's deadline is the end of the tick that began at
    /// the establishment. It holds with and without `link-wire-reports`, and a build without the
    /// feature has no other kind of link. Turned red by a hand-over that leaves the line unmarked
    /// (the mark compiled only with the feature), or by a deadline read from anything but the
    /// establishment and the tick.
    #[cfg(all(
        feature = "transport-keepalive",
        any(
            wz_emits_bytes,
            all(
                feature = "tx-lend-only",
                feature = "session-unicast",
                any(feature = "codec-init-body", feature = "codec-open-body"),
                any(feature = "session-unicast-open", feature = "session-unicast-accept")
            )
        )
    ))]
    #[test]
    fn every_frame_handed_to_a_link_that_writes_inline_marks_its_line() {
        use crate::qos::Priority;
        use crate::reliability::Reliability;
        use core::sync::atomic::Ordering;
        let (actions, link, interval) = keeping_alive();
        let before = link.written.load(Ordering::SeqCst);
        let frames = [
            (Reliability::Reliable, Priority::DEFAULT),
            (Reliability::BestEffort, Priority::DEFAULT),
            (Reliability::BestEffort, Priority::Control),
        ];
        for (n, (class, priority)) in frames.into_iter().enumerate() {
            actions.link.tx.transmitted.clear();
            super::hand_frame(&actions.route(), &actions.link.tx, class, priority);
            assert!(
                actions.link.tx.transmitted.spoke(),
                "frame {n} marks the line"
            );
        }
        assert_eq!(
            link.written.load(Ordering::SeqCst),
            before + frames.len(),
            "CONTROL: every frame reached the link"
        );
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(interval),
            "the tick that began at the establishment ends one interval later"
        );
    }

    /// A link with a writer queue, and a carriage of its own for best-effort frames, handed each
    /// frame as bytes (`wz_emits_bytes`).
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    ))]
    #[derive(Default)]
    struct QueuedLink {
        /// The writes the session handed the link: reliable, then best-effort.
        written: [core::sync::atomic::AtomicUsize; 2],
        /// How long ago its writer last finished a write, in milliseconds: empty while it wrote
        /// nothing.
        wrote_ms_ago: std::sync::OnceLock<u64>,
    }

    #[cfg(all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    ))]
    impl crate::link::BoxedLinkDriver for QueuedLink {
        fn send_blocking(
            &self,
            _bytes: &[u8],
            reliability: crate::reliability::Reliability,
        ) -> crate::link::LinkSendOutcome {
            let class = matches!(reliability, crate::reliability::Reliability::BestEffort);
            self.written[usize::from(class)].fetch_add(1, core::sync::atomic::Ordering::SeqCst);
            crate::link::LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn reports_wire_writes(&self) -> bool {
            true
        }

        fn ms_since_wire_write(&self) -> Option<u64> {
            self.wrote_ms_ago.get().copied()
        }

        fn carries_apart(&self, class: crate::reliability::Reliability) -> bool {
            matches!(class, crate::reliability::Reliability::BestEffort)
        }
    }

    /// With `link-wire-reports`, a link that queues its writes is marked by a control frame alone,
    /// a frame of the class it carries apart marks nothing, and each carriage's keepalive falls due
    /// by its own writes: one judge at the end of the first tick sends one keepalive on the link
    /// and one on its companion, and one at the end of the next, in which the link spoke, one on
    /// its companion alone. Turned red by a build with the feature that marks the line for a
    /// queued data frame or for a frame carried apart, or that sends no companion keepalive.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    ))]
    #[test]
    fn a_link_that_reports_its_writes_keeps_each_carriage_by_its_own_writes() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use crate::qos::Priority;
        use crate::reliability::Reliability;
        use core::sync::atomic::Ordering;
        let link = alloc::sync::Arc::new(QueuedLink::default());
        let sink: alloc::sync::Arc<dyn crate::link::BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            super::SessionLinkActions::<super::PlainRuntime, super::StillClock>::new_generic(
                sink,
                super::params(),
                super::StillClock,
            )
            .expect("the heap has room");
        actions.enter_established();
        actions.link.arm_keepalive();
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, 0),
            K::Emitted,
            "CONTROL: the link's opening tick ends at the establishment, its companion's does not"
        );
        let interval = actions.keepalive_interval_ms();
        let marks = |class, priority| {
            actions.link.tx.transmitted.clear();
            actions.tx.emit_on_link(
                &actions.link.tx,
                &[0x04],
                None,
                class,
                priority,
                crate::transport_tx::Handover::Queued,
                crate::transport_tx::RouteGroup::default(),
            );
            actions.link.tx.transmitted.spoke()
        };
        assert!(
            !marks(Reliability::Reliable, Priority::DEFAULT),
            "a queued data frame is not the line speaking"
        );
        assert!(
            marks(Reliability::Reliable, Priority::Control),
            "a control frame is"
        );
        assert!(
            !marks(Reliability::BestEffort, Priority::Control),
            "a frame carried apart is not the link's line"
        );
        actions.link.tx.transmitted.clear();
        let read = crate::drive::keepalive_deadlines(&*actions).expect("the worker runs");
        assert_eq!(
            read.earliest(),
            Some(interval),
            "both lines fall due together"
        );
        let written = || link.written.each_ref().map(|n| n.swap(0, Ordering::SeqCst));
        written();
        assert_eq!(
            crate::drive::judge_keepalive(
                &*actions,
                interval,
                read,
                &mut crate::driver_loop::Unread
            ),
            K::Emitted,
            "the companion's is the judge's own"
        );
        assert_eq!(
            actions.send_owed_keep_alive(&mut crate::driver_loop::Unread),
            Some(Ok(()))
        );
        assert_eq!(
            written(),
            [1, 1],
            "one keepalive on the link and one on its companion"
        );
        actions.link.tx.transmitted.mark();
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, 2 * interval),
            K::Emitted
        );
        assert_eq!(
            written(),
            [0, 1],
            "a control frame on the link in the tick stands in for its keepalive, not its companion's"
        );
    }

    /// The silence of a link that queues its writes counts from the last write its writer
    /// finished, an elapsed time put on the session's clock: the keepalive falls due an interval
    /// after that write, whatever tick it came in. CONTROL: before any write the due counts from
    /// the tick. Turned red by a due that reads the tick alone, or that takes the link's elapsed
    /// time for a time of the session's clock.
    #[cfg(all(
        feature = "transport-keepalive",
        feature = "link-wire-reports",
        wz_emits_bytes
    ))]
    #[test]
    fn a_queued_links_silence_counts_from_the_write_it_last_finished() {
        use crate::lease::KeepAliveCheckOutcome as K;
        use alloc::sync::Arc;
        use core::sync::atomic::{AtomicU64, Ordering};
        let now_us = Arc::new(AtomicU64::new(1_000_000));
        let link = Arc::new(QueuedLink::default());
        let sink: Arc<dyn crate::link::BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            super::SessionLinkActions::<super::PlainRuntime, super::HandClock>::new_generic(
                sink,
                super::params(),
                super::HandClock(Arc::clone(&now_us)),
            )
            .expect("the heap has room");
        actions.enter_established();
        actions.link.arm_keepalive();
        assert_eq!(
            crate::drive::check_keepalive_deadline(&*actions, 1_000),
            K::Emitted,
            "the opening tick ends at the establishment"
        );
        let interval = actions.keepalive_interval_ms();
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(1_000 + interval),
            "CONTROL: nothing written yet"
        );
        now_us.store(1_500_000, Ordering::SeqCst);
        link.wrote_ms_ago.set(200).expect("the link wrote nothing");
        assert_eq!(
            crate::drive::keepalive_wake_deadline(&*actions),
            Some(1_300 + interval),
            "an interval after the write that ended at 1300"
        );
    }
}

/// The session's `keep-alive-pace`: when a link's KeepAlive leaves, judged by its tick or by its
/// last send, and the build that carries only the tick.
mod keep_alive_pace {
    /// An established bundle whose keepalive worker runs, as `link_stamps`' `keeping_alive` makes
    /// it, whose session paces its keep-alives by `pace` (`keep-alive-pace`).
    #[cfg(feature = "carries-keep-alive-after-send")]
    fn keeping_alive_by(
        pace: crate::policy::KeepAlivePace,
    ) -> (
        alloc::sync::Arc<super::SessionLinkActions<super::PlainRuntime, super::StillClock>>,
        alloc::sync::Arc<super::CountingLink>,
        u64,
    ) {
        let link = alloc::sync::Arc::new(super::CountingLink::default());
        // A build whose link writes every frame in its ring's record writes its KeepAlive there.
        #[cfg(wz_ring_place)]
        link.lends.store(true, core::sync::atomic::Ordering::SeqCst);
        let sink: alloc::sync::Arc<dyn crate::link::BoxedLinkDriver + Send + Sync> = link.clone();
        let mut params = super::params();
        params
            .policy
            .select_keep_alive_pace(pace)
            .expect("a build that carries the capability allows every value");
        let actions =
            super::SessionLinkActions::<super::PlainRuntime, super::StillClock>::new_generic(
                sink,
                params,
                super::StillClock,
            )
            .expect("the heap has room");
        actions.enter_established();
        actions.link.arm_keepalive();
        // Under `tick` the opening tick ends at the establishment; under `after-last-send` no due
        // is there yet.
        let _ = crate::drive::check_keepalive_deadline(&*actions, 0);
        let interval = actions.keepalive_interval_ms();
        (actions, link, interval)
    }

    /// A frame handed to the bundle's link by the session's route, its clock read as `at`.
    #[cfg(feature = "carries-keep-alive-after-send")]
    fn send_at(
        actions: &super::SessionLinkActions<super::PlainRuntime, super::StillClock>,
        at: u64,
    ) {
        let mut route = actions.route();
        if route.clock.is_some() {
            route.clock = Some(crate::transport_tx::SendClock::over(&at, |at| *at));
        }
        super::hand_frame(
            &route,
            &actions.link.tx,
            crate::reliability::Reliability::Reliable,
            crate::qos::Priority::Control,
        );
    }

    /// Under `after-last-send` a KeepAlive leaves one interval after the line last spoke: a frame
    /// half an interval into the second interval moves the KeepAlive to an interval after it, and
    /// not to the end of the tick after (`tick`'s three intervals). Turned red by a judge that
    /// reads the tick and not the last send (`drive::keepalive_deadlines`), or by a send that
    /// stamps no time (`LinkTx::stamp_sent_by`).
    #[cfg(feature = "carries-keep-alive-after-send")]
    #[test]
    fn after_last_send_sends_an_interval_after_the_last_send() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) =
            keeping_alive_by(crate::policy::KeepAlivePace::AfterLastSend);
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let before = written();
        assert_eq!(
            check(interval - 1),
            K::WithinInterval,
            "silent, not yet long"
        );
        assert_eq!(
            check(interval),
            K::Emitted,
            "silent since the establishment"
        );
        assert_eq!(written(), before + 1, "one keepalive for it");
        let spoke = interval + interval / 2;
        send_at(&actions, spoke);
        assert_eq!(written(), before + 2, "CONTROL: the frame was written");
        assert_eq!(
            check(2 * interval),
            K::WithinInterval,
            "the line spoke within the interval"
        );
        assert_eq!(
            check(spoke + interval - 1),
            K::WithinInterval,
            "an interval since the frame has not passed"
        );
        assert_eq!(
            check(spoke + interval),
            K::Emitted,
            "an interval since the frame, the line's last send"
        );
        assert_eq!(written(), before + 3, "one keepalive for that silence");
        assert!(
            spoke + interval < 3 * interval,
            "before the end of the tick after"
        );
    }

    /// A group's tick ends by its session's pace: under `after-last-send` no KeepAlive leaves until
    /// an interval after the line last spoke, one does then, and the next is due an interval after
    /// it; under `tick` the mark alone judges, and the next due is the one the group's step counted.
    /// Turned red by an end that reads the mark whatever the pace, or that answers the step's next
    /// tick under `after-last-send` (`drive::end_group_tick`).
    #[cfg(all(
        feature = "carries-keep-alive-after-send",
        feature = "session-multicast"
    ))]
    #[test]
    fn a_groups_tick_ends_by_the_pace_its_session_states() {
        use crate::policy::KeepAlivePace::{AfterLastSend, Tick};
        const NEXT_MS: u64 = 1_000_000;
        for pace in [AfterLastSend, Tick] {
            let (actions, link, interval) = keeping_alive_by(pace);
            let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
            let end = |now_ms| {
                let tick = crate::drive::end_group_tick(&*actions, now_ms, interval, NEXT_MS);
                assert!(!tick.refused, "{pace:?}: the link takes what it is sent");
                tick.next_ms
            };
            let spoke = interval + interval / 2;
            send_at(&actions, spoke);
            let before = written();
            let due = spoke + interval;
            let after_send = pace == AfterLastSend;
            let next = |after_send_ms| if after_send { after_send_ms } else { NEXT_MS };
            assert_eq!(end(due - 1), next(due), "{pace:?}: the line spoke");
            assert_eq!(written(), before, "{pace:?}: no keepalive for it");
            assert_eq!(end(due), next(due + interval), "{pace:?}: the next due");
            assert_eq!(written(), before + 1, "{pace:?}: one for the silence");
            let quiet = usize::from(!after_send);
            assert_eq!(
                end(due + 1),
                next(due + interval),
                "{pace:?}: at once after"
            );
            assert_eq!(
                written(),
                before + 1 + quiet,
                "{pace:?}: a tick is judged by its mark, a send by its time"
            );
        }
    }

    /// The lease leaves a blocking send of a link paced after its last send one interval more than
    /// one paced by the tick, whose line may be silent for two. Turned red by a bound that reads
    /// the interval alone (`SessionLinkActions::lease_left_us`).
    #[cfg(feature = "carries-keep-alive-after-send")]
    #[test]
    fn after_last_send_leaves_a_blocking_send_one_interval_more() {
        let left_us = |pace| keeping_alive_by(pace).0.lease_left_us();
        let (actions, _link, interval) = keeping_alive_by(crate::policy::KeepAlivePace::Tick);
        assert_eq!(
            left_us(crate::policy::KeepAlivePace::Tick),
            (actions.adopted_lease_ms() - 2 * interval) * 1_000
        );
        assert_eq!(
            left_us(crate::policy::KeepAlivePace::AfterLastSend),
            (actions.adopted_lease_ms() - interval) * 1_000
        );
    }

    /// Under `tick` a frame stamps no time on its link, so the session's sends read no clock for
    /// the keep-alive, and the same frame as in the test above holds the KeepAlive to the end of the
    /// tick after. Turned red by a route that stamps under `tick` (`SessionLinkActions::route`).
    #[cfg(feature = "carries-keep-alive-after-send")]
    #[test]
    fn tick_stamps_no_send_and_judges_by_its_tick() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let (actions, link, interval) = keeping_alive_by(crate::policy::KeepAlivePace::Tick);
        let written = || link.written.load(core::sync::atomic::Ordering::SeqCst);
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        let before = written();
        assert_eq!(check(interval), K::Emitted, "the first tick was silent");
        assert_eq!(written(), before + 1, "CONTROL: the keepalive was written");
        assert_eq!(
            actions.link.tx.sent_word(),
            crate::session_actions::stamp_word(None),
            "a session under tick stamps no send"
        );
        send_at(&actions, interval + interval / 2);
        assert_eq!(
            check(2 * interval),
            K::WithinInterval,
            "the second tick ends spoken"
        );
        assert_eq!(
            check(2 * interval + interval / 2),
            K::WithinInterval,
            "an interval since the frame is no due under tick"
        );
        assert_eq!(check(3 * interval), K::Emitted, "the third tick was silent");
        assert_eq!(written(), before + 3, "one keepalive for it");
    }

    /// A build without `keep-alive-after-send` has only `tick`: a session that states
    /// `after-last-send` is refused. Turned red by a domain that holds the value without the code.
    #[cfg(not(feature = "carries-keep-alive-after-send"))]
    #[test]
    fn after_last_send_is_refused_without_the_capability() {
        let mut policy = super::params().policy;
        assert!(policy
            .select_keep_alive_pace(crate::policy::KeepAlivePace::AfterLastSend)
            .is_err());
        assert_eq!(
            policy.keep_alive_pace(),
            crate::policy::KeepAlivePace::Tick,
            "the build's only value"
        );
    }
}

/// The inbound SN gates, kept in words of the runtime's: a frame is judged with no hold of a lock,
/// on the ring the peer's capabilities give.
mod rx_sn_gate {
    use alloc::vec::Vec;

    use super::{bundle, holds_in};
    #[cfg(any(feature = "codec-open-body", feature = "session-reconnect"))]
    use crate::peer_init_caps::PeerInitCaps;
    use crate::peer_row::RxHead;
    use crate::qos::Priority;
    use crate::sn::RxAdmit;

    /// The head of a frame of the DEFAULT conduit numbered `sn` on `reliable`'s channel.
    fn head(reliable: bool, sn: u64) -> RxHead {
        RxHead {
            priority: Priority::DEFAULT,
            reliable,
            sn,
        }
    }

    /// The peer's capabilities with the sequence-number resolution `seq_num_res`.
    #[cfg(any(feature = "codec-open-body", feature = "session-reconnect"))]
    fn caps(seq_num_res: u8) -> Option<PeerInitCaps> {
        Some(PeerInitCaps {
            seq_num_res,
            req_id_res: 2,
            batch_size: 1024,
        })
    }

    /// Every frame of a walk is judged under no lock: the first taken as the baseline, the next
    /// one accepted, its duplicate stale, a skip a gap; and the best-effort channel, a baseline of
    /// its own, takes the first frame it sees though the reliable one has passed it. Turned red by
    /// a judgement that takes a lock to read the baseline or the ring, or by channels that share
    /// one baseline.
    #[test]
    fn a_frame_is_judged_under_no_lock() {
        let (actions, _link) = bundle();
        let mut verdicts = Vec::new();
        let holds = holds_in(|| {
            for sn in [5, 6, 6, 9] {
                verdicts.push(actions.admit_rx_head(actions.kernel_peer(), head(true, sn)));
            }
            verdicts.push(actions.admit_rx_head(actions.kernel_peer(), head(false, 5)));
        });
        assert_eq!(
            verdicts,
            [
                RxAdmit::Accept,
                RxAdmit::Accept,
                RxAdmit::Stale,
                RxAdmit::Gap { missing: 2 },
                RxAdmit::Accept
            ]
        );
        assert_eq!(
            holds, 0,
            "the baseline and the ring are words, read under no lock"
        );
    }

    /// The gate judges on the ring the peer's capabilities give, set with the admitted Open's
    /// seed: a write of the capabilities alone moves no ring, the seed moves it, so a jump of 64 is
    /// stale on the seven-bit ring a peer names, and a reopen judges on the session's own ring
    /// again. Turned red by a seed that leaves the ring where it was, a write of the capabilities
    /// that moves it, or a reopen that keeps the peer's.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn the_gate_judges_on_the_ring_the_admitted_opens_capabilities_give() {
        let (actions, _link) = bundle();
        let peer = actions.kernel_peer();
        let own = peer.gates().ring();
        assert_ne!(
            own,
            crate::sn::mask_from_res(0x00),
            "CONTROL: the session's own ring is wider"
        );
        actions.set_peer_init_caps(caps(0x00));
        assert_eq!(peer.gates().ring(), own, "a write alone moves no ring");
        assert!(actions.admit_open_ack(peer, 5, 0, Ok(None)));
        assert_eq!(peer.gates().ring(), crate::sn::mask_from_res(0x00));
        assert_eq!(actions.admit_rx_head(peer, head(true, 0)), RxAdmit::Accept);
        assert_eq!(
            actions.admit_rx_head(peer, head(true, 64)),
            RxAdmit::Stale,
            "past half the seven-bit ring"
        );
        actions.reopen_peer(peer);
        assert_eq!(
            peer.gates().ring(),
            own,
            "a reopen judges on the session's own ring"
        );
    }

    /// An admitted OpenAck seeds every channel one before the peer's initial SN, on the ring the
    /// peer's capabilities give. Turned red by a seed on another ring or of one channel.
    #[cfg(feature = "codec-open-body")]
    #[test]
    fn an_admitted_open_ack_seeds_the_gate_on_the_peers_ring() {
        use crate::sn::{mask_from_res, RxConduits};
        let (actions, _link) = bundle();
        actions.set_peer_init_caps(caps(0x00));
        assert!(actions.admit_open_ack(actions.kernel_peer(), 5, 0, Ok(None)));
        let mut expected = RxConduits::default();
        expected.seed(mask_from_res(0x00), 0);
        assert_eq!(
            actions.kernel_peer().gates().row(),
            expected,
            "one before 0 on the seven-bit ring is 127"
        );
        assert_eq!(
            actions.admit_rx_head(actions.kernel_peer(), head(false, 0)),
            RxAdmit::Accept,
            "the first frame at the initial SN passes"
        );
    }

    /// A link and a group's member judge one table of heads alike: the link seeded by its admitted
    /// Open and the member by its JOIN, on the seven-bit ring with the same next number on both
    /// channels, give every head the same verdict through their two doors, the session's and the
    /// dispatcher's, each of which judges it by its peer row's one gate. The table is the next
    /// head, a duplicate, a step back, gaps up to the ring's seam and across it, a step past half
    /// the ring and one at its edge, and the other channel from its own baseline. Turned red by
    /// either door judging a stale head, a gap or a wrap otherwise.
    #[cfg(all(feature = "codec-open-body", feature = "session-multicast"))]
    #[test]
    fn a_link_and_a_member_judge_one_sn_sequence_alike() {
        use crate::multicast_dispatch::{
            JoinBaseline, JoinOutcome, MulticastConfig, MulticastDispatcher,
        };
        use crate::session_fsm_multicast::SessionFsmMulticastState;
        use crate::session_zid::SessionZid;
        use core::net::{IpAddr, Ipv4Addr, SocketAddr};
        use wz_codecs::whatami::WhatAmI;

        const NEXT: u64 = 120;
        const MEMBER: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 1);

        let (actions, _link) = bundle();
        actions.set_peer_init_caps(caps(0x00));
        assert!(actions.admit_open_ack(actions.kernel_peer(), 5, NEXT, Ok(None)));
        let mut group = MulticastDispatcher::<1>::new(MulticastConfig::new(5_000));
        assert!(group.create().open(), "the group asks for its link");
        let ready = group.notify_link_ready();
        assert!(!ready.open() && !ready.release());
        assert_eq!(group.session_state(), SessionFsmMulticastState::Running);
        let baseline = JoinBaseline {
            sn_res: 0x00,
            next_sn_reliable: NEXT,
            next_sn_best_effort: NEXT,
            lease_ms: 5_000,
            whatami: WhatAmI::Peer,
        };
        assert_eq!(
            group.ingest_join(SessionZid::from_array([0xAA; 16]), MEMBER, baseline, 0),
            JoinOutcome::Admitted
        );
        let table = [
            (true, NEXT, RxAdmit::Accept),
            (true, NEXT, RxAdmit::Stale),
            (true, NEXT - 1, RxAdmit::Stale),
            (true, 123, RxAdmit::Gap { missing: 2 }),
            (true, 127, RxAdmit::Gap { missing: 3 }),
            (true, 1, RxAdmit::Gap { missing: 1 }),
            (true, 65, RxAdmit::Stale),
            (true, 64, RxAdmit::Gap { missing: 62 }),
            (false, NEXT, RxAdmit::Accept),
            (false, NEXT - 1, RxAdmit::Stale),
        ];
        for (step, (reliable, sn, verdict)) in table.into_iter().enumerate() {
            assert_eq!(
                actions.admit_rx_head(actions.kernel_peer(), head(reliable, sn)),
                verdict,
                "the link, step {step}"
            );
            assert_eq!(
                group
                    .admit_member_head(MEMBER, head(reliable, sn), 1)
                    .verdict(),
                Some(verdict),
                "the member, step {step}"
            );
        }
    }

    /// A reopen clears every channel and puts the gate back on the session's own ring, with the
    /// capabilities it clears. Turned red by a reopen that leaves a baseline or the peer's ring.
    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopen_clears_the_gate_and_its_ring() {
        use crate::sn::RxConduits;

        let (actions, _link) = bundle();
        actions.set_peer_init_caps(caps(0x00));
        assert_eq!(
            actions.admit_rx_head(actions.kernel_peer(), head(true, 0)),
            RxAdmit::Accept
        );
        actions.reset_for_reopen(actions.kernel_peer());
        assert_eq!(
            actions.kernel_peer().gates().row(),
            RxConduits::default(),
            "no baseline left"
        );
        assert_eq!(
            actions.admit_rx_head(actions.kernel_peer(), head(true, 0)),
            RxAdmit::Accept
        );
        assert_eq!(
            actions.admit_rx_head(actions.kernel_peer(), head(true, 64)),
            RxAdmit::Gap { missing: 63 },
            "judged on the session's own ring again"
        );
    }
}

/// The one value of a link's session's transport, over a real session's machine and actions: what
/// it raises before input is read, the order it hands a datagram and the time to the session, and
/// when it is next due.
mod unicast_transport {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::mem::MaybeUninit;

    use super::{bundle, NoEntropy, PlainRuntime, StillClock};
    use crate::drive::{new_session_engine, step_session, SessionEngine};
    use crate::driver_loop::IterationEvent;
    use crate::session_actions::SessionLinkActions;
    use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;
    use crate::session_timeouts::SessionTimeouts;
    use crate::unicast_transport::UnicastTransport;

    /// A dialled session's handshake as far as the InitAck it awaits.
    #[cfg(all(feature = "alloc", feature = "codec-close", feature = "rx-in-place"))]
    const DIALLED: &[E] = &[E::OutboundStart, E::LinkOpened];

    /// A dialled session's handshake to its end, where the session stands open.
    #[cfg(any(
        feature = "rx-in-place",
        all(
            feature = "codec-frame",
            feature = "codec-open-body",
            not(feature = "session-slot")
        )
    ))]
    const OPEN: &[E] = &[
        E::OutboundStart,
        E::LinkOpened,
        E::InitAckReceived,
        E::OpenAckReceived,
    ];

    /// The session's machine over `actions`, entered in its initial state, given no role and
    /// stepped by `steps`. A link's receive reads a unit by the step its machine stands in
    /// ([`crate::link_step`]), so a test that hands the receive a unit stands the machine where
    /// the unit is taken.
    fn engine(
        actions: &Arc<SessionLinkActions<PlainRuntime, StillClock>>,
        steps: &[E],
    ) -> SessionEngine<PlainRuntime, StillClock> {
        let mut engine = new_session_engine::<PlainRuntime, StillClock>(actions, NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for &event in steps {
            step_session(&mut engine, event, &mut crate::driver_loop::Unread);
        }
        engine
    }

    /// The application layer's deadline that came due is raised once by the time handed to the
    /// transport, and spent: the time handed again raises nothing. Turned red by an `on_time` that
    /// leaves the deadline out, or raises it without spending it.
    #[test]
    fn the_time_raises_the_application_layers_deadline_once() {
        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        actions.set_app_wake_deadline_ms(Some(0));
        let mut wakes = 0usize;
        let mut count = |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        };
        transport.on_time(&mut engine, &*actions, 0, &mut count);
        transport.on_time(&mut engine, &*actions, 0, &mut count);
        assert_eq!(wakes, 1, "the deadline is raised once");
        assert_eq!(actions.app_wake_deadline_ms(), None, "and spent");
    }

    /// The transport is due when its session is: at once before the time handed to it read the
    /// link's due, then at the application layer's deadline when no timer of the session's is
    /// nearer. Turned red by a `due_ms` that leaves the session's deadline out, or that reads
    /// the link's due as held before any step held it.
    #[test]
    fn the_transport_is_due_when_its_session_is() {
        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, 0),
            Some(0),
            "due at once: no step read the link's due yet"
        );
        transport.on_time(&mut engine, &*actions, 0, &mut |_: IterationEvent<
            '_,
            '_,
        >| {});
        actions.set_app_wake_deadline_ms(Some(9));
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, 0),
            Some(9),
            "the session's deadline bounds the look"
        );
    }

    /// The application layer's wake lies in the link's one due word, which a wait reads alone: a
    /// wake earlier than the due held brings the word down to it at once, and one stated again
    /// unchanged leaves it; a wake moved later or withdrawn writes nothing, and the read at the due
    /// the word held holds what is due then; a wake stated while the timers read the deadlines
    /// leaves the word to be read anew rather than held at what they read; and a wake spent at its
    /// due leaves the transport's own due held. Turned red by a wake that leaves the word as it
    /// was held, a wake that has the word read anew where it could bring it down, a read of the
    /// deadlines that leaves the wake out of what it holds, or a hold that writes over a wake
    /// stated during the read.
    #[test]
    fn the_application_wake_lies_in_the_links_due_word() {
        use crate::due_word::DUE_READ_ANEW;

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        let wakes = core::cell::Cell::new(0usize);
        let mut time = |transport: &mut UnicastTransport<()>, now_ms: u64| {
            transport.on_time(
                &mut engine,
                &*actions,
                now_ms,
                &mut |event: IterationEvent<'_, '_>| {
                    if matches!(event, IterationEvent::AppWake) {
                        wakes.set(wakes.get() + 1);
                    }
                },
            );
        };
        time(transport, 0);
        let held = actions.link.wait_due_ms();
        assert!(
            held != DUE_READ_ANEW && held > 40,
            "CONTROL: the step held no due of the transport's within 40 ms, and held {held}"
        );

        actions.set_app_wake_deadline_ms(Some(9));
        assert_eq!(
            actions.link.wait_due_ms(),
            9,
            "an earlier wake brings the word down at once"
        );
        time(transport, 0);
        assert_eq!(
            actions.link.wait_due_ms(),
            9,
            "and a step before it keeps it"
        );
        actions.set_app_wake_deadline_ms(Some(9));
        assert_eq!(
            actions.link.wait_due_ms(),
            9,
            "a wake stated again unchanged leaves the word as held"
        );

        actions.set_app_wake_deadline_ms(Some(20));
        assert_eq!(
            actions.link.wait_due_ms(),
            9,
            "a wake moved later writes nothing"
        );
        time(transport, 9);
        assert_eq!(
            actions.link.wait_due_ms(),
            20,
            "the read at the due held holds the moved wake"
        );

        actions.set_app_wake_deadline_ms(None);
        assert_eq!(
            actions.link.wait_due_ms(),
            20,
            "a wake withdrawn writes nothing"
        );
        time(transport, 20);
        assert_eq!(
            actions.link.wait_due_ms(),
            held,
            "the read at the due held holds the transport's own due again"
        );
        assert_eq!(wakes.get(), 0, "no wake came due yet");

        actions.link.begin_due_read();
        actions.set_app_wake_deadline_ms(Some(30));
        actions.link.hold_due(held);
        assert_eq!(
            actions.link.wait_due_ms(),
            DUE_READ_ANEW,
            "a wake stated during the read is not written over by its hold"
        );
        time(transport, 25);
        assert_eq!(actions.link.wait_due_ms(), 30);

        time(transport, 30);
        assert_eq!(wakes.get(), 1, "the wake is raised at its due");
        assert_eq!(actions.app_wake_deadline_ms(), None, "and spent");
        assert_eq!(
            actions.link.wait_due_ms(),
            held,
            "a wake spent at its due leaves the transport's own due held"
        );
    }

    /// A read of the deadlines holds the application layer's wake where it is the nearest of them,
    /// the lease's standing: an established session's due read at the wake's old due holds the
    /// wake as moved, not the lease's or the keep-alive's further deadline. CONTROL: the session is
    /// established, its lease armed, the opening keep-alive tick the one thing its first turn
    /// judged, and the due its timers hold after it lies past the wake. Turned red by
    /// a read that writes the lease's deadline over the wake it began from.
    #[test]
    fn a_read_holds_the_wake_where_it_is_nearer_than_the_lease() {
        use crate::drive::step_session;
        use crate::session_fsm_unicast::SessionFsmUnicastEvent as E;

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            step_session(&mut engine, event, &mut crate::driver_loop::Unread);
        }
        assert!(
            actions.link.lease_armed(),
            "CONTROL: Established armed the lease"
        );
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        // Under the `tick` pace the opening keep-alive tick ends at the establishment
        // (`drive::keepalive_deadlines`), so the turn made then judges it, and a turn that judged
        // leaves the due to be read anew: the turn after it holds the deadlines still ahead.
        let mut judged = false;
        let mut opening =
            |event: IterationEvent<'_, '_>| judged |= matches!(event, IterationEvent::KeepAlive(_));
        transport.on_time(&mut engine, &*actions, 0, &mut opening);
        assert_eq!(
            actions.link.wait_due_ms() == crate::due_word::DUE_READ_ANEW,
            judged,
            "CONTROL: the first turn leaves the due to be read anew only for the opening tick"
        );
        let mut no_events = |_: IterationEvent<'_, '_>| {};
        transport.on_time(&mut engine, &*actions, 0, &mut no_events);
        let held = actions.link.wait_due_ms();
        assert!(
            held > 20,
            "CONTROL: the established session held no due within 20 ms, and held {held}"
        );
        actions.set_app_wake_deadline_ms(Some(9));
        actions.set_app_wake_deadline_ms(Some(20));
        transport.on_time(&mut engine, &*actions, 9, &mut no_events);
        assert_eq!(
            actions.link.wait_due_ms(),
            20,
            "the read at the wake's old due holds the wake as moved"
        );
    }

    /// An owner about to wait reads the due where it is to be read anew, and judges nothing: before
    /// any turn the due is the first of the deadlines, not now; where a deadline is reached the
    /// due is left to be read anew, now, by the turn that judges it, and the wake is left unspent.
    /// CONTROL: the word alone reads as due at once. Turned red by a due read from the word alone,
    /// or by a read that holds a reached deadline, or spends it.
    #[test]
    fn an_owner_about_to_wait_reads_the_due_in_place() {
        use crate::due_word::DUE_READ_ANEW;

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        actions.set_app_wake_deadline_ms(Some(30));
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, 5),
            Some(5),
            "CONTROL: the word alone is due at once"
        );
        assert_eq!(
            transport.due_ms(&mut engine, &*actions, 5),
            Some(30),
            "read in place, the first deadline"
        );
        assert_eq!(actions.link.wait_due_ms(), 30, "and held");
        actions.link.rearm();
        assert_eq!(
            transport.due_ms(&mut engine, &*actions, 30),
            Some(30),
            "a reached deadline is due now"
        );
        assert_eq!(
            actions.link.wait_due_ms(),
            DUE_READ_ANEW,
            "left to be read anew by the turn"
        );
        assert_eq!(
            actions.app_wake_deadline_ms(),
            Some(30),
            "and nothing judged: the wake unspent"
        );
    }

    /// A datagram handed to the transport is read after the application layer's deadline is raised,
    /// and the receive counts the path it took. Turned red by an `on_datagram` that reads the
    /// datagram first, leaves the deadline out, or dispatches past the receive's count.
    #[cfg(all(feature = "rx-in-place", feature = "rx-path-counts"))]
    #[test]
    fn a_datagram_is_read_after_the_application_layers_deadline_and_counted() {
        use crate::unicast_rx::RxPathCounts;

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, OPEN);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        actions.set_app_wake_deadline_ms(Some(0));
        let mut wakes: Vec<bool> = Vec::new();
        let path = transport.on_datagram(
            &[wz_codecs::wire_const::T_MID_KEEP_ALIVE],
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            0,
            &mut |event: IterationEvent<'_, '_>| {
                wakes.push(matches!(event, IterationEvent::AppWake));
            },
        );
        assert_eq!(wakes.first(), Some(&true), "the deadline is raised first");
        assert_eq!(wakes.iter().filter(|wake| **wake).count(), 1, "and once");
        let mut counted = RxPathCounts::default();
        counted.count(path);
        assert_eq!(
            transport.rx().path_counts(),
            counted,
            "the receive counted the one datagram on the path it took"
        );
    }

    /// A `Frame` read where its datagram lies stamps the link's last receipt with the time of the
    /// turn of input that read it, not with a reading of the session's clock, which stands at 0
    /// here. Turned red by an admitted head that reads the clock for its stamp again.
    #[cfg(feature = "rx-in-place")]
    #[test]
    fn a_frame_read_in_place_stamps_its_receipt_at_the_time_of_its_turn() {
        use crate::drive::DatagramPath;
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, OPEN);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        assert_eq!(actions.link.fact_last_inbound_at(|slot| *slot), None);
        // A reliable `Frame` at SN 1 that carries no record.
        let frame = [T_MID_FRAME | FLAG_T_FRAME_R, 0x01];
        let path = transport.on_datagram(
            &frame,
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            7_000,
            &mut |_: IterationEvent<'_, '_>| {},
        );
        assert_eq!(path, DatagramPath::InPlace, "the Frame is read in place");
        assert_eq!(
            actions.link.fact_last_inbound_at(|slot| *slot),
            Some(7_000),
            "the receipt is stamped at the turn's time"
        );
    }

    /// A peer's Close with `MAX_LINKS` before the session is established is the peer refusing the
    /// link in its handshake: a link its node admits (a lease of the node's admission installed,
    /// as a tokio peer or router installs on each link and a cooperative session under its
    /// `link-admission` policy) reports it as the link refused, and a link with none, every link
    /// of a build without `link-admission` among them, takes it as any Close, as zenoh-pico's open
    /// takes one. Turned red by the refusal read off the build alone (a link with no lease
    /// refused), or left out where a lease is installed.
    #[cfg(all(feature = "alloc", feature = "codec-close", feature = "rx-in-place"))]
    #[test]
    fn a_peers_max_links_close_is_a_refused_link_only_where_links_are_admitted() {
        use crate::driver_loop::DriverLoopOutcome;

        /// A node's admission that admits every link: what is read is only whether one is
        /// installed.
        #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
        struct AdmitsEvery;

        #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
        impl crate::link_admission::LinkAdmission for AdmitsEvery {
            fn open(&self, _dialled: bool) -> u64 {
                1
            }
            fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
                true
            }
            fn confirm(&self, _token: u64) -> bool {
                true
            }
            fn release(&self, _token: u64) {}
        }

        let admits_a_link = cfg!(all(feature = "link-admission", target_has_atomic = "ptr"));
        for admitted in [false, true].into_iter().filter(|a| !a || admits_a_link) {
            let (actions, _link) = bundle();
            #[cfg(all(feature = "link-admission", target_has_atomic = "ptr"))]
            if admitted {
                actions.install_link_admission(Arc::new(AdmitsEvery), true);
            }
            let mut engine = engine(&actions, DIALLED);
            let close = [
                wz_codecs::wire_const::T_MID_CLOSE,
                crate::close_reason::CloseReason::MaxLinks as u8,
            ];
            let mut reader = crate::drive::DatagramReader::new();
            let mut refused = false;
            let _ = crate::drive::dispatch_datagram(
                &close,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |event: IterationEvent<'_, '_>| {
                    if let IterationEvent::Poll(DriverLoopOutcome::LinkRefused) = event {
                        refused = true;
                    }
                },
            );
            assert!(!actions.is_established(), "no handshake ran");
            assert_eq!(
                refused, admitted,
                "the Close reads as a refused link exactly on a link its node admits"
            );
        }
    }

    /// A link this node's admission refuses in its handshake is told so by a Close written under
    /// the hold of the driver's sends, as a peer's Close is answered: the read writes it as one
    /// writer of the link, never beside another thread's send. The Close is one write, and none is
    /// made under `fin` on a stream, whose end says it. This side ends the link at once under
    /// `fin`, and under either value where the peer reads no end of it, as a link that went and not
    /// as one unanswered; a stream told by a Close is left to its peer to end. Turned red by the
    /// refusal written in the judgement of the handshake message, with no hold (`decide_admitted`
    /// calling `refuse_link` itself), by no Close written, or by a refused link left standing.
    #[cfg(all(
        feature = "alloc",
        feature = "codec-close",
        feature = "codec-init-body",
        feature = "rx-in-place",
        feature = "link-admission",
        target_has_atomic = "ptr"
    ))]
    #[test]
    fn a_link_the_node_refuses_is_closed_under_the_hold_of_the_drivers_sends() {
        use crate::driver_loop::{DriverLoopOutcome, EventSink, IterationEvent};
        use crate::policy::LinkRefusal;
        use core::sync::atomic::Ordering;
        use wz_codecs::wire_const::{FLAG_T_INIT_A, PROTOCOL_VERSION, T_MID_INIT};

        /// A node's admission that refuses every link.
        struct RefusesEvery;

        impl crate::link_admission::LinkAdmission for RefusesEvery {
            fn open(&self, _dialled: bool) -> u64 {
                1
            }
            fn reserve(&self, _token: u64, _remote_zid: &[u8]) -> bool {
                false
            }
            fn confirm(&self, _token: u64) -> bool {
                false
            }
            fn release(&self, _token: u64) {}
        }

        /// What the link had written round each step held for the driver's sends, and whether the
        /// link was told it was refused.
        struct Holds<'a> {
            link: &'a super::CountingLink,
            held: alloc::vec::Vec<usize>,
            refused: bool,
        }

        impl EventSink for Holds<'_> {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                if let IterationEvent::Poll(DriverLoopOutcome::LinkRefused) = event {
                    self.refused = true;
                }
            }

            fn sends(&mut self, _waits: bool, mut step: crate::thin_call::Step<'_>) -> bool {
                let before = self.link.written.load(Ordering::SeqCst);
                step.call();
                self.held
                    .push(self.link.written.load(Ordering::SeqCst) - before);
                true
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        // A build whose domain leaves a value out runs the other alone.
        let cases = [LinkRefusal::CloseWithReason, LinkRefusal::Fin]
            .into_iter()
            .flat_map(|value| [(value, false), (value, true)]);
        for (value, streamed) in cases {
            let mut params = super::params();
            if params.policy.select_link_refusal(value).is_err() {
                continue;
            }
            let link = Arc::new(super::CountingLink {
                streamed,
                ..super::CountingLink::default()
            });
            let sink: Arc<dyn super::BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink, params, StillClock,
            )
            .expect("the heap has room");
            let mut engine = engine(&actions, DIALLED);
            actions.install_link_admission(Arc::new(RefusesEvery), true);
            // An InitAck that names a 2-byte zid and carries a 3-byte cookie.
            let init_ack = [
                T_MID_INIT | FLAG_T_INIT_A,
                PROTOCOL_VERSION,
                0x12,
                0xAA,
                0xBB,
                0x03,
                0x01,
                0x02,
                0x03,
            ];
            let before = link.written.load(Ordering::SeqCst);
            let mut holds = Holds {
                link: &link,
                held: alloc::vec::Vec::new(),
                refused: false,
            };
            let mut reader = crate::drive::DatagramReader::new();
            let _ = crate::drive::dispatch_datagram(
                &init_ack,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut holds,
            );
            let fin = value == LinkRefusal::Fin;
            let of = alloc::format!("{value:?}, streamed {streamed}");
            assert!(holds.refused, "{of}: the node refused the link");
            let written = link.written.load(Ordering::SeqCst) - before;
            assert_eq!(
                written,
                usize::from(!(fin && streamed)),
                "{of}: the refusal's Close"
            );
            assert_eq!(
                holds.held.iter().sum::<usize>(),
                written,
                "{of}: every write of the refusal made under the hold"
            );
            let ends = fin || !streamed;
            assert_eq!(
                engine.get_current_state()
                    == crate::session_fsm_unicast::SessionFsmUnicastState::Closed,
                ends,
                "{of}: whether this side ends the link"
            );
            assert_eq!(
                actions.handshake_loss(),
                ends.then_some(crate::transport_refusal::HandshakeLoss::LinkLost),
                "{of}: how the handshake ended"
            );
        }
    }

    /// A peer's Close, whatever its reason byte, ends the link marked as a Close: the cause reads
    /// as the peer's ending the link, the handshake's end as the peer's Close, and a cause told
    /// before the Close keeps its place, a handshake's end then read as its link lost; with none
    /// told it reads as none. Turned red by a Close that is not marked (the mark
    /// `step_session` writes for `PeerClose`), a cause that reads the mark into itself, a Close
    /// told over an earlier cause, or a told cause read as no end.
    #[cfg(all(feature = "alloc", feature = "codec-close", feature = "rx-in-place"))]
    #[test]
    fn a_peers_close_is_kept_as_why_its_link_ended() {
        use crate::link::{LinkCause, LinkCauseKind};
        use crate::transport_refusal::HandshakeLoss;

        for reason in [crate::close_reason::CloseReason::MaxSessions as u8, 0x42] {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, DIALLED);
            assert_eq!(actions.handshake_loss(), None, "CONTROL: none told");
            let close = [wz_codecs::wire_const::T_MID_CLOSE, reason];
            let mut reader = crate::drive::DatagramReader::new();
            let _ = crate::drive::dispatch_datagram(
                &close,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |_: IterationEvent<'_, '_>| {},
            );
            assert_eq!(
                actions.handshake_loss(),
                Some(HandshakeLoss::ClosedByPeer),
                "{reason}"
            );
            assert_eq!(
                actions.end_cause(),
                LinkCause::new(LinkCauseKind::ClosedByPeer, 0)
            );
        }
        let (actions, _link) = bundle();
        let mut engine = engine(&actions, DIALLED);
        actions.note_end_cause(LinkCause::new(LinkCauseKind::Timeout, 0));
        let close = [wz_codecs::wire_const::T_MID_CLOSE, 0];
        let mut reader = crate::drive::DatagramReader::new();
        let _ = crate::drive::dispatch_datagram(
            &close,
            crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            0,
            &mut |_: IterationEvent<'_, '_>| {},
        );
        assert_eq!(
            actions.handshake_loss(),
            Some(HandshakeLoss::LinkLost),
            "the first cause is kept"
        );
        assert_eq!(
            actions.end_cause(),
            LinkCause::new(LinkCauseKind::Timeout, 0)
        );
    }

    /// A session that sends its Close first keeps its link's end as closed here, whichever of its
    /// closes sends it (the machine's Closing, the session's own ask, the take-down of a session
    /// its node does not hold), and the peer's Close or
    /// the link's end that follows does not read as the peer's; a cause told before the Close
    /// keeps its place, and a handshake this end gives up keeps its own reading. Turned red by a
    /// Close of this end left unnoted (`close_here`), a note made before the session was reached,
    /// or one that writes over an earlier cause.
    #[cfg(all(feature = "alloc", feature = "codec-close", feature = "rx-in-place"))]
    #[test]
    fn a_session_that_closes_first_keeps_its_end_as_closed_here() {
        use crate::close_reason::CloseReason;
        use crate::link::{LinkCause, LinkCauseKind};
        use crate::session_fsm_unicast::SessionFsmUnicastState as S;
        use crate::transport_refusal::HandshakeLoss;

        let here = LinkCause::new(LinkCauseKind::ClosedHere, 0);
        let (actions, _link) = bundle();
        let mut machine = engine(&actions, OPEN);
        assert!(actions.is_established(), "CONTROL: the session stands");
        assert_eq!(
            actions.end_cause(),
            LinkCause::UNSTATED,
            "CONTROL: none told"
        );
        step_session(
            &mut machine,
            E::SessionClose,
            &mut crate::driver_loop::Unread,
        );
        assert!(
            machine.get_current_state() == S::Closing,
            "CONTROL: the machine's Closing sent the Close"
        );
        assert_eq!(actions.end_cause(), here, "the machine's Closing");
        step_session(&mut machine, E::PeerClose, &mut crate::driver_loop::Unread);
        actions.note_end_cause(LinkCause::new(LinkCauseKind::ClosedByPeer, 0));
        assert_eq!(
            actions.end_cause(),
            here,
            "the peer's answer reads as no close of its"
        );
        assert_ne!(actions.handshake_loss(), Some(HandshakeLoss::ClosedByPeer));

        let (actions, _link) = bundle();
        let _machine = engine(&actions, OPEN);
        actions.send_close_with_reason(CloseReason::Generic);
        assert_eq!(actions.end_cause(), here, "the session's own ask");

        #[cfg(feature = "transport-keepalive")]
        {
            let (actions, _link) = bundle();
            let _machine = engine(&actions, OPEN);
            actions.close_for_capacity();
            assert_eq!(actions.end_cause(), here, "a take-down");
        }

        let (actions, _link) = bundle();
        let mut machine = engine(&actions, OPEN);
        actions.note_end_cause(LinkCause::new(LinkCauseKind::Timeout, 0));
        step_session(
            &mut machine,
            E::SessionClose,
            &mut crate::driver_loop::Unread,
        );
        assert_eq!(
            actions.end_cause(),
            LinkCause::new(LinkCauseKind::Timeout, 0),
            "a cause told before the Close is kept"
        );

        let (actions, _link) = bundle();
        let _machine = engine(&actions, DIALLED);
        actions.send_close_with_reason(CloseReason::Generic);
        assert_eq!(
            actions.end_cause(),
            LinkCause::UNSTATED,
            "a handshake's Close is not its link's end"
        );
        assert_eq!(actions.handshake_loss(), None);
    }

    /// What this end refuses while the handshake runs is told as an answer it refused, whether the
    /// message does not read, is no message of the protocol or is out of its step, and what it cannot
    /// read of an open session is not. Turned red by an end told by its event alone, whichever step
    /// the session stood in (`drive::step_session`), or by a refusal told ahead of the event as
    /// another failure (`drive::note_refused`, `drive::step_verdict`).
    #[cfg(all(
        feature = "call-cause",
        feature = "alloc",
        feature = "codec-close",
        feature = "codec-init-body",
        feature = "codec-open-body",
        feature = "rx-in-place"
    ))]
    #[test]
    fn a_refused_answer_of_the_handshake_is_told_as_one() {
        use crate::link::{LinkCause, LinkCauseKind};
        use crate::policy::HandshakeStrayMessage;
        use wz_codecs::wire_const::{FLAG_T_INIT_A, T_MID_INIT, T_MID_KEEP_ALIVE};

        /// A dialled session's handshake as far as the OpenAck it awaits.
        const ANSWERED: &[E] = &[E::OutboundStart, E::LinkOpened, E::InitAckReceived];
        let refused = LinkCause::new(LinkCauseKind::AnswerRefused, 0);
        let unread = LinkCause::new(LinkCauseKind::Other, 0);
        for (steps, unit, cause, of) in [
            (
                DIALLED,
                &[T_MID_INIT | FLAG_T_INIT_A, 0x00][..],
                refused,
                "an InitAck cut short",
            ),
            (DIALLED, &[0x1F], refused, "no message of the protocol"),
            (DIALLED, &[T_MID_KEEP_ALIVE], refused, "out of its step"),
            (
                ANSWERED,
                &[T_MID_KEEP_ALIVE],
                refused,
                "an open session's, where the OpenAck was due",
            ),
            (OPEN, &[0x1F], unread, "CONTROL: the session stands open"),
        ] {
            let mut params = super::params();
            params
                .policy
                .select_handshake_stray_message(HandshakeStrayMessage::Fail)
                .expect("the value every upstream takes");
            let link: Arc<dyn super::BoxedLinkDriver + Send + Sync> =
                Arc::new(super::CountingLink::default());
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                link, params, StillClock,
            )
            .expect("the heap has room");
            let mut engine = engine(&actions, steps);
            let mut reader = crate::drive::DatagramReader::new();
            let _ = crate::drive::dispatch_datagram(
                unit,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |_: IterationEvent<'_, '_>| {},
            );
            assert_eq!(actions.end_cause(), cause, "{of}");
        }
    }

    /// A link this end lets go of over a `Frame`, one whose number leaves frames of the reliable
    /// channel out or whose priority the session never agreed to, is told a cause. Turned red by
    /// an end whose event alone is told (`drive::end_by`), which names none.
    #[cfg(all(
        feature = "call-cause",
        feature = "codec-frame",
        feature = "codec-open-body",
        feature = "rx-in-place",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_link_ended_over_a_frame_is_told_why() {
        use crate::link::{LinkCause, LinkCauseKind};
        use crate::policy::ReliableGapReconnect as Mode;
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

        // The QoS extension at the priority of real time, on a session that agreed to none.
        let prioritized = [T_MID_FRAME | FLAG_T_FRAME_R | 0x80, 0, 0x31, 1];
        for (mode, unit, of) in [
            (
                Mode::Always,
                &[T_MID_FRAME | FLAG_T_FRAME_R, 26][..],
                "a jump of the numbers",
            ),
            (Mode::Off, &prioritized[..], "a priority not agreed to"),
        ] {
            let Some((actions, _link)) = super::bundle_gapping(mode, false) else {
                // A build whose domain leaves out the mode that reacts: no gap ends a link there.
                continue;
            };
            let mut engine = engine(&actions, OPEN);
            assert!(actions.admit_open_ack(actions.kernel_peer(), 5, 0, Ok(None)));
            assert_eq!(actions.end_cause(), LinkCause::UNSTATED, "CONTROL: {of}");
            let mut reader = crate::drive::DatagramReader::new();
            let _ = crate::drive::dispatch_datagram(
                unit,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |_: IterationEvent<'_, '_>| {},
            );
            assert_eq!(
                actions.end_cause(),
                LinkCause::new(LinkCauseKind::Other, 0),
                "{of}"
            );
        }
    }

    /// A link this end gave up on, a sender having waited out its time for the link's room, is told
    /// as a time that ran out, and the link is told nothing of its peer, which is still there.
    /// Turned red by an end that names no cause (`drive::check_out_of_band`), or by one noted as the
    /// lease's, whose peer is gone.
    #[cfg(all(feature = "call-cause", feature = "rx-in-place"))]
    #[test]
    fn a_link_given_up_on_for_want_of_room_is_told_as_timed_out() {
        use crate::link::{LinkCause, LinkCauseKind};
        let (actions, link) = bundle();
        let mut engine = engine(&actions, OPEN);
        actions.request_congestion_close();
        assert!(crate::drive::check_out_of_band(
            &*actions,
            &mut engine,
            &mut crate::driver_loop::Unread
        ));
        assert_eq!(
            actions.end_cause(),
            LinkCause::new(LinkCauseKind::Timeout, 0)
        );
        assert_eq!(
            link.peers_gone.load(core::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    /// A dialled link whose peer's first declarations did not come in their time is told as a time
    /// that ran out, by the watch of their progress and by the bound of the whole, and the link is
    /// told nothing of its peer. Turned red by either end naming no cause (`drive::judge_lease`).
    #[cfg(all(
        feature = "call-cause",
        feature = "alloc",
        feature = "limit-selection",
        feature = "policy-selection",
        feature = "rx-in-place",
        any(
            feature = "declaration-sync-watch",
            feature = "declaration-sync-lose-link"
        )
    ))]
    #[test]
    fn a_link_whose_peers_declarations_did_not_come_is_told_as_timed_out() {
        use crate::lease::LeaseCheckOutcome;
        use crate::link::{LinkCause, LinkCauseKind};

        fn told_of(stated: fn(&mut super::SessionInitParams)) {
            let mut params = super::params();
            stated(&mut params);
            let link = Arc::new(super::CountingLink::default());
            let sink: Arc<dyn super::BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink, params, StillClock,
            )
            .expect("the heap has room");
            let mut engine = engine(&actions, OPEN);
            // The engine notes what comes in, with which the watch begins.
            actions.note_declare_finals_in(IterationEvent::Lease(LeaseCheckOutcome::WithinLease));
            assert_eq!(
                crate::drive::check_lease_deadline(&*actions, &mut engine, u64::MAX - 1),
                LeaseCheckOutcome::DeclarationsStalled
            );
            assert_eq!(
                actions.end_cause(),
                LinkCause::new(LinkCauseKind::Timeout, 0)
            );
            assert_eq!(
                link.peers_gone.load(core::sync::atomic::Ordering::SeqCst),
                0
            );
        }
        #[cfg(feature = "declaration-sync-watch")]
        told_of(|params| {
            params
                .policy
                .select_reliable_gap_reconnect(
                    crate::policy::ReliableGapReconnect::UntilDeclarationsSynced,
                )
                .expect("a build that watches the declarations reacts to them");
            params
                .limits
                .select_declaration_sync_rx_no_progress_ms(500)
                .expect("a build that states its limits allows each");
        });
        #[cfg(feature = "declaration-sync-lose-link")]
        told_of(|params| {
            params
                .policy
                .select_declaration_sync_timeout(crate::policy::DeclarationSyncTimeout::LoseLink)
                .expect("the feature carries the value");
        });
    }

    /// Under the `reliable-gap-reconnect` that ends a link at every jump of its reliable channel,
    /// a peer whose Open announced `initial_sn` 0 and whose first `Frame` is the reliable one at
    /// 26, as a listener's is on a link dialled to it again when it numbers its frames on from its
    /// earlier links, keeps a streamed link while its declarations are awaited (the CONTROL), and
    /// the link ends at the next jump. It ends at that first frame where the link is a datagram
    /// link, where the peer's declarations are settled, where a reliable frame at the announced
    /// number, a best-effort one or a reliable one of a number before it came first, that last one
    /// dropped as old, and where the head is a `Fragment`'s. Turned red by
    /// a first frame that ends the link (`drive::refuse_frame` without
    /// `SessionLinkActions::first_frame_since_open`), or by an excuse that reads any of the other
    /// conditions.
    #[cfg(all(
        feature = "codec-frame",
        feature = "codec-open-body",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn a_peers_first_frame_past_its_announced_origin_ends_no_stream_link() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::link::LostCause;
        use crate::policy::ReliableGapReconnect as Mode;
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

        /// The `initial_sn` the peer's OpenAck announces.
        const ANNOUNCED: u8 = 0;
        /// The number of the peer's first reliable frame.
        const FIRST: u8 = 26;
        let frame = |sn: u8| [T_MID_FRAME | FLAG_T_FRAME_R, sn];
        // Whether each of `units`, read in turn on a session made as `streamed` says and set up by
        // `before`, ended the link at a reliable gap.
        let ends = |streamed: bool,
                    before: &dyn Fn(&SessionLinkActions<PlainRuntime, StillClock>),
                    units: &[&[u8]]| {
            let (actions, _link) = super::bundle_gapping(Mode::Always, streamed)?;
            let mut engine = engine(&actions, OPEN);
            assert!(actions.admit_open_ack(
                actions.kernel_peer(),
                5,
                u64::from(ANNOUNCED),
                Ok(None)
            ));
            before(&actions);
            let mut reader = crate::drive::DatagramReader::new();
            Some(
                units
                    .iter()
                    .map(|unit| {
                        let mut lost = false;
                        let _ = crate::drive::dispatch_datagram(
                            unit,
                            crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                            &mut engine,
                            &mut reader,
                            0,
                            &mut |event: IterationEvent<'_, '_>| {
                                lost |= matches!(
                                    event,
                                    IterationEvent::Poll(DriverLoopOutcome::LinkLost(
                                        LostCause::ReliableGap
                                    ))
                                );
                            },
                        );
                        lost
                    })
                    .collect::<alloc::vec::Vec<_>>(),
            )
        };
        let Some(first) = ends(true, &|_| {}, &[&frame(FIRST), &frame(FIRST + 10)]) else {
            // A build whose domain leaves out the mode that reacts: no gap ends a link there.
            return;
        };
        assert_eq!(
            first,
            [false, true],
            "CONTROL: the first frame is read, the next jump ends the link"
        );
        assert_eq!(
            ends(false, &|_| {}, &[&frame(FIRST)]),
            Some(alloc::vec![true]),
            "a datagram link"
        );
        assert_eq!(
            ends(
                true,
                &|actions| actions.note_peer_declarations_final(),
                &[&frame(FIRST)]
            ),
            Some(alloc::vec![true]),
            "the peer's declarations settled"
        );
        assert_eq!(
            ends(true, &|_| {}, &[&frame(ANNOUNCED), &frame(FIRST)]),
            Some(alloc::vec![false, true]),
            "a reliable frame at the announced number came first"
        );
        assert_eq!(
            ends(true, &|_| {}, &[&[T_MID_FRAME, ANNOUNCED], &frame(FIRST)]),
            Some(alloc::vec![false, true]),
            "a best-effort frame came first"
        );
        // The number before the announced one, on the ring of 32-bit numbers the session has.
        let old = [T_MID_FRAME | FLAG_T_FRAME_R, 0xff, 0xff, 0xff, 0x7f];
        assert_eq!(
            ends(true, &|_| {}, &[&old, &frame(FIRST)]),
            Some(alloc::vec![false, true]),
            "an old frame came first"
        );
        #[cfg(feature = "reassembly")]
        {
            use wz_codecs::wire_const::{FLAG_T_FRAGMENT_M, FLAG_T_FRAGMENT_R, T_MID_FRAGMENT};
            let fragment = [
                T_MID_FRAGMENT | FLAG_T_FRAGMENT_R | FLAG_T_FRAGMENT_M,
                FIRST,
                0x00,
            ];
            assert_eq!(
                ends(true, &|_| {}, &[&fragment]),
                Some(alloc::vec![true]),
                "a fragment"
            );
        }
    }

    /// A transport message other than a `Frame` that the in-place receive reads (a KeepAlive
    /// here) keeps the peer's lease: it stamps the link's last receipt, at a reading of the
    /// session's clock, which stands at 0 here, and not at the time of the turn that read its
    /// datagram, which the in-place read hands no further down than a `Frame`'s stamp. Turned red
    /// by a control read that stamps nothing, or one that carries the turn's time down to it.
    #[cfg(all(feature = "rx-in-place", feature = "codec-keep-alive"))]
    #[test]
    fn a_control_message_read_in_place_stamps_its_receipt_at_the_sessions_clock() {
        let (actions, _link) = bundle();
        let mut engine = engine(&actions, OPEN);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        assert_eq!(actions.link.fact_last_inbound_at(|slot| *slot), None);
        let _ = transport.on_datagram(
            &[wz_codecs::wire_const::T_MID_KEEP_ALIVE],
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            7_000,
            &mut |_: IterationEvent<'_, '_>| {},
        );
        assert_eq!(
            actions.link.fact_last_inbound_at(|slot| *slot),
            Some(0),
            "the receipt is stamped at the session's clock"
        );
    }

    /// The units no record walk reads are read by one body: a KeepAlive is one control message,
    /// read off the front of its datagram and read on from where it ended, the link left alone; a
    /// `Frame` whose head does not decode is told as its decode's error, and one whose own
    /// extension chain is refused as one transport message read, each ending the link for a
    /// framing error. Turned red by a refused unit that steps no framing error or tells another
    /// outcome, or a control unit read past its own length.
    #[cfg(all(feature = "rx-in-place", feature = "codec-keep-alive"))]
    #[test]
    fn a_control_unit_and_a_refused_unit_tell_the_session_and_the_sink() {
        use crate::drive::{DatagramPath, DatagramReader, Refused};
        use crate::driver_loop::DriverLoopOutcome;
        use crate::link::{LinkCause, LinkCauseKind};
        use wz_codecs::wire_const::{T_MID_FRAME, T_MID_KEEP_ALIVE};

        /// What the sink was told of a unit.
        #[derive(Debug, PartialEq)]
        enum Told {
            SideEffect,
            ParseError,
            Stepped,
            Other,
        }
        let read = |datagram: &[u8]| {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, OPEN);
            let mut told = Vec::new();
            let path = crate::drive::dispatch_datagram(
                datagram,
                crate::drive::ReadFor::new(&*actions, actions.kernel_peer()),
                &mut engine,
                &mut DatagramReader::new(),
                0,
                &mut |event: IterationEvent<'_, '_>| {
                    if let IterationEvent::Poll(outcome) = event {
                        told.push(match outcome {
                            DriverLoopOutcome::SideEffectOnly => Told::SideEffect,
                            DriverLoopOutcome::ParseError(_) => Told::ParseError,
                            DriverLoopOutcome::AdvancedFsm => Told::Stepped,
                            _ => Told::Other,
                        });
                    }
                },
            );
            (path, told, actions.end_cause())
        };
        assert_eq!(
            read(&[T_MID_KEEP_ALIVE, T_MID_KEEP_ALIVE]),
            (
                DatagramPath::Control,
                Vec::from([Told::SideEffect, Told::SideEffect]),
                LinkCause::UNSTATED
            ),
            "each KeepAlive is one control message, and it ends nothing"
        );
        let framing = LinkCause::new(LinkCauseKind::Other, 0);
        assert_eq!(
            read(&[T_MID_FRAME]),
            (
                DatagramPath::Refused(Refused::FrameHead),
                Vec::from([Told::ParseError]),
                framing
            ),
            "a Frame with no sequence number is told as its head's error"
        );
        // The Frame's QoS id at the unit encoding is no extension it defines, and it is mandatory.
        assert_eq!(
            read(&[T_MID_FRAME | 0x80, 0x00, 0x11]),
            (
                DatagramPath::Refused(Refused::FrameExt),
                Vec::from([Told::Stepped]),
                framing
            ),
            "a Frame whose own chain is refused is told as one message read"
        );
        // An id no transport message has, which is read for no length, and a KeepAlive behind it.
        assert_eq!(
            read(&[0x1F, T_MID_KEEP_ALIVE]),
            (DatagramPath::Control, Vec::from([Told::Stepped]), framing),
            "a message of no known length ends the link, and nothing behind it is read"
        );
    }

    /// A lowlatency peer that sends only data keeps its lease: a lean unit, a batch of network
    /// messages with no transport message around it, stamps the link's last receipt at the time of
    /// its turn, so the lease's expiry counts from it as from a `Frame`. The session stands where
    /// its machine's `Established` entry leaves it, the door the receive reads the lean path by.
    /// Turned red by a lean receive that stamps nothing: the expiry stays a lease after the
    /// establishment, and a peer whose line is busy with data, and so sends no KeepAlive, is
    /// expired.
    #[cfg(all(feature = "transport-lowlatency", feature = "rx-in-place"))]
    #[test]
    fn a_lean_unit_of_data_keeps_its_lowlatency_peers_lease() {
        use crate::drive::DatagramPath;

        let (actions, _link) = bundle();
        assert!(actions.set_lowlatency_offer(true), "no QoS offer is staged");
        let mut engine = engine(&actions, OPEN);
        assert!(actions.is_lowlatency() && actions.is_established());
        let established = actions
            .link
            .fact_established_at(|slot| *slot)
            .expect("the establishment is stamped");
        let lease = actions.adopted_lease_ms();
        assert!(
            established < 9_000,
            "the receipt comes after the establishment"
        );
        assert_eq!(
            crate::drive::lease_wake_deadline(&*actions),
            Some(super::lapse_ms(established, lease)),
            "CONTROL: before any receipt the lease counts from the establishment"
        );
        let oam = wz_codecs::lent::Oam {
            id: 7,
            ..Default::default()
        }
        .encode_to_vec();
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        let path = transport.on_datagram(
            &oam,
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            9_000,
            &mut |_: IterationEvent<'_, '_>| {},
        );
        assert_eq!(
            path,
            DatagramPath::LowLatencyInPlace,
            "CONTROL: the lean unit is read in place"
        );
        assert_eq!(
            actions.link.fact_last_inbound_at(|slot| *slot),
            Some(9_000),
            "the receive in place stamps the lean unit at its turn's time"
        );
        assert_eq!(
            crate::drive::lease_wake_deadline(&*actions),
            Some(super::lapse_ms(9_000, lease)),
            "the lease counts from the lean unit's receipt"
        );
    }

    /// A datagram its link keeps is read on from where the last turn stopped, which the receive
    /// notes beside its record: two KeepAlives in one datagram are read over two lends of the same
    /// bytes, one a lend, and the turn between says the link is to keep it. A kept datagram read
    /// to its end has nothing left, and finding so takes no lock. Turned red by a receive that
    /// reads a kept datagram from its start again, that does not say the link is to keep it, or
    /// that notes where it stopped under a lock. A build that decodes no KeepAlive takes one for a
    /// framing error and keeps no datagram, so the test needs the codec.
    #[cfg(all(
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-keep-alive"
    ))]
    #[test]
    fn a_kept_datagram_is_read_on_from_where_its_receive_noted_it_stopped() {
        use super::holds_in;
        use crate::driver_loop::EventSink;

        /// A host that takes one message a lend.
        #[derive(Default)]
        struct OneALend {
            events: usize,
        }

        impl EventSink for OneALend {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.events += 1;
            }

            fn takes_another(&mut self) -> bool {
                false
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, OPEN);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        let keep_alive = wz_codecs::wire_const::T_MID_KEEP_ALIVE;
        let datagram = [keep_alive, keep_alive];
        let mut host = OneALend::default();

        let mut first = transport.input_at(0);
        first.datagram(
            crate::drive::LentDatagram::bytes(&datagram).kept_by_link(true),
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            &mut host,
        );
        assert_eq!(
            host.events, 1,
            "the first message, and no other in this lend"
        );
        assert!(first.resumes_datagram(), "the link is to keep the datagram");

        let mut second = transport.input_at(0);
        second.datagram(
            crate::drive::LentDatagram::bytes(&datagram).kept_by_link(true),
            &mut engine,
            &*actions,
            actions.kernel_peer(),
            &mut host,
        );
        assert_eq!(
            host.events, 2,
            "the second message, read on from where the first lend stopped"
        );
        assert!(!second.resumes_datagram(), "read to its end");

        let mut third = transport.input_at(0);
        let holds = holds_in(|| {
            third.datagram(
                crate::drive::LentDatagram::bytes(&[]).kept_by_link(true),
                &mut engine,
                &*actions,
                actions.kernel_peer(),
                &mut host,
            );
        });
        assert_eq!(
            host.events, 2,
            "a kept datagram with nothing left reads nothing"
        );
        assert!(!third.resumes_datagram());
        assert_eq!(
            holds, 0,
            "where the receive stands is its own, under no lock"
        );
    }

    /// A Query of a datagram its link keeps is left for a host that takes it later, and the walk ends
    /// there, whether a record, a message or nothing follows it: the link is to keep the datagram,
    /// the host is handed the Query from its place, and the next lend reads what follows, telling
    /// of no record twice and of no empty frame. The CONTROL is a datagram its link does not keep,
    /// whose Query is handed by its walk. Turned red by a walk that goes on past a Query left
    /// (what `LentRecords::asked_read` answers), by one that goes on inside a `Frame` it read to its
    /// end (`unit_walk::walk_units`, which would tell of an empty frame), and by a Query left off a
    /// datagram that is not kept (`LentRecords::asked_read`). A reply and the end of a request's
    /// replies are left as a Query is, by a build that hands them so. What is left outlives its place
    /// (`AskPlace::leave_lying`) and is handed once by the next one (`AskPlace::left_in`): turned red
    /// by a place that lets go of it, or by one made that holds nothing.
    #[cfg(all(
        wz_asked_requests,
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-keep-alive",
        feature = "session-unicast"
    ))]
    #[test]
    fn a_query_of_a_kept_datagram_is_left_and_the_walk_ends_there() {
        use crate::driver_loop::{AskPlace, AskRoom, EventSink, InPlaceRecord};
        use alloc::vec::Vec;

        struct Later {
            place: Option<AskPlace>,
            /// The id of each Query handed, and whether the lend was over by then.
            handed: Vec<(crate::wire_id::RequestId, bool)>,
            events: usize,
            lent: bool,
        }

        impl EventSink for Later {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.events += 1;
            }

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                let id = record.request_key().map(|(id, _)| id);
                #[cfg(wz_asked_replies)]
                let id = id
                    .or(record.response_id())
                    .or(record.response_final().map(|end| end.request_id));
                self.handed.push((id.expect("a record left"), !self.lent));
            }

            fn takes_asks(&self) -> bool {
                true
            }

            fn ask_place(&mut self) -> Option<&mut AskPlace> {
                self.place.as_mut()
            }

            fn hand_asked(&mut self) {
                if let Some(mut place) = self.place.take() {
                    place.hand(self);
                    self.place = Some(place);
                }
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let query = |id: u8| crate::request_build::laid_out::literal(id, "demo/a");
        let frame = |records: &[&[u8]]| {
            use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};
            let mut unit = alloc::vec![T_MID_FRAME | FLAG_T_FRAME_R, 0x01];
            for record in records {
                unit.extend_from_slice(record);
            }
            unit
        };
        let keep_alive = [wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        let two = frame(&[&query(1), &query(2)]);
        let mut followed = frame(&[&query(3)]);
        followed.extend_from_slice(&keep_alive);
        let alone = frame(&[&query(4)]);
        #[cfg(wz_asked_replies)]
        let answered = {
            let key = crate::wire_key::WireKey::literal("demo/a").expect("a literal key");
            let reply = crate::response_build::ResponseReplyBuilder::new(5, key, b"v")
                .build()
                .expect("build")
                .try_as_borrowed()
                .expect("a view")
                .encode_to_vec();
            let end = crate::response_final_build::build_response_final(
                6,
                crate::sample::QosLevel::DEFAULT,
            )
            .try_as_borrowed()
            .expect("a view")
            .encode_to_vec();
            frame(&[&reply, &end, &query(7)])
        };
        // Each datagram, whether its link passes over one that ended in a Query
        // (`UnicastTransport`'s `InputTurn::ends_datagram`), the ids its lends hand, one a lend, and
        // the events the last lend tells.
        for (kept, passes, datagram, ids, lends, events) in [
            (true, false, &two, &[1, 2][..], 3, 0),
            (true, false, &followed, &[3], 2, 1),
            (true, false, &alone, &[4], 2, 0),
            (true, true, &two, &[1, 2], 2, 0),
            (true, true, &followed, &[3], 2, 1),
            (true, true, &alone, &[4], 1, 0),
            (false, false, &two, &[1, 2], 1, 0),
            #[cfg(wz_asked_replies)]
            (true, false, &answered, &[5, 6, 7], 4, 0),
            #[cfg(wz_asked_replies)]
            (true, true, &answered, &[5, 6, 7], 3, 0),
            #[cfg(wz_asked_replies)]
            (false, false, &answered, &[5, 6, 7], 1, 0),
        ] {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, OPEN);
            let mut at = MaybeUninit::<UnicastTransport<()>>::uninit();
            let transport =
                UnicastTransport::init_in(&mut at, SessionTimeouts::from_build(), |slot| {
                    slot.write(())
                })
                .expect("built");
            let mut room = AskRoom::new();
            let room = core::ptr::NonNull::from(&mut room);
            let mut host = Later {
                // SAFETY: `datagram` outlives the host and is written by nothing, as `room` is by
                // nothing but the place, and `hand_asked` hands what is left.
                place: Some(unsafe { AskPlace::after_take(room) }),
                handed: Vec::new(),
                events: 0,
                lent: false,
            };
            let mut made = 0;
            loop {
                let mut turn = transport.input_at(0);
                host.lent = true;
                host.events = 0;
                turn.datagram(
                    crate::drive::LentDatagram::bytes(datagram).kept_by_link(kept),
                    &mut engine,
                    &*actions,
                    actions.kernel_peer(),
                    &mut host,
                );
                let resumes = turn.resumes_datagram();
                let ended = passes && turn.ends_datagram(datagram.len());
                assert_eq!(
                    turn.resumes_datagram(),
                    resumes && !ended,
                    "the stop at the end alone is let go of"
                );
                host.lent = false;
                made += 1;
                // Where a record was left, the place it was left through is gone before one made of
                // the room hands it, as the turn of a link's row has it handed.
                if let Some(place) = host.place.take_if(|place| place.holds()) {
                    place.leave_lying();
                    // SAFETY: the record lies in `room` still, and no place is over it.
                    host.place = Some(unsafe { AskPlace::left_in(room) });
                    host.hand_asked();
                    drop(host.place.take());
                    // SAFETY: as the first, which nothing is left of.
                    host.place = Some(unsafe { AskPlace::after_take(room) });
                }
                if !resumes || ended {
                    break;
                }
                assert_eq!(host.handed.len(), made, "one Query a lend");
            }
            let expected: Vec<_> = ids.iter().map(|id| (*id, kept)).collect();
            assert_eq!(host.handed, expected, "kept {kept}, {datagram:?}");
            assert_eq!(
                (made, host.events),
                (lends, events),
                "kept {kept}, passes {passes}"
            );
        }
    }

    /// The read of a datagram asks the session's sink alone whether it takes another record, and
    /// the receive alone whether the datagram stays where it lies: a session closed by the first of
    /// two KeepAlives in a datagram its link keeps takes that one and notes where it stopped. Turned
    /// red by a dispatch that asks its sink nothing (both read), or one that stops in a datagram its
    /// receive does not keep (`LentDatagram::kept`).
    #[cfg(all(
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-keep-alive"
    ))]
    #[test]
    fn a_read_stops_where_the_sessions_sink_takes_no_further_record() {
        use crate::driver_loop::EventSink;

        /// A session that closes on the first event when `closes`.
        struct Closing {
            closes: bool,
            closed: bool,
            events: usize,
        }

        impl EventSink for Closing {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.events += 1;
                self.closed = self.closes;
            }

            fn takes_another(&mut self) -> bool {
                !self.closed
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        // Each read over a transport of its own: where a read stopped is the transport's.
        let read = |kept: bool, closes: bool| -> (usize, bool) {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, OPEN);
            let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
            let transport =
                UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                    slot.write(())
                })
                .expect("built");
            let keep_alive = wz_codecs::wire_const::T_MID_KEEP_ALIVE;
            let mut session = Closing {
                closes,
                closed: false,
                events: 0,
            };
            let mut turn = transport.input_at(0);
            turn.datagram(
                crate::drive::LentDatagram::bytes(&[keep_alive, keep_alive]).kept_by_link(kept),
                &mut engine,
                &*actions,
                actions.kernel_peer(),
                &mut session,
            );
            (session.events, turn.resumes_datagram())
        };

        assert_eq!(
            read(true, true),
            (1, true),
            "a closed session takes the record that closed it, and the rest is kept"
        );
        assert_eq!(
            read(false, true),
            (2, false),
            "a datagram its receive does not keep is read to its end"
        );
        assert_eq!(
            read(true, false),
            (2, false),
            "CONTROL: an open session takes both"
        );
    }

    /// A Request its sink leaves unread is read again from the datagram its link keeps, whole and
    /// first, and the records before it are not read again: of a Frame of a Push and a Request, a
    /// sink that leaves Requests is handed the Push, the read stops at the Request with no empty
    /// frame told, and the next lend of the same datagram hands the Request alone. A read of a
    /// datagram the link does not keep asks nothing and hands both, the CONTROL. Turned red by a
    /// walk that stops past the record left (the Request is lost), by one that tells its frame as
    /// an empty one, or by a question asked where the bytes are not kept.
    #[cfg(all(
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-push",
        feature = "rx-push",
        feature = "codec-request"
    ))]
    #[test]
    fn a_request_its_sink_leaves_is_read_again_from_its_datagram() {
        use crate::driver_loop::{EventSink, InPlaceRecord, RecordKind};
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

        /// A host that leaves Requests unread while `leaves`, and notes what it was handed.
        #[derive(Default)]
        struct Leaving {
            leaves: bool,
            handed: alloc::vec::Vec<RecordKind>,
            empty_frames: usize,
        }

        impl EventSink for Leaving {
            fn event(&mut self, event: IterationEvent<'_, '_>) {
                let empty = matches!(
                    event,
                    IterationEvent::Poll(
                        crate::driver_loop::DriverLoopOutcome::FramePayload { .. }
                    )
                );
                self.empty_frames += usize::from(empty);
            }

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                self.handed.push(record.kind());
            }

            fn leaves_request(&mut self, _wire: usize) -> bool {
                self.leaves
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let push = crate::push_build::build_push_literal("a/1", b"v")
            .expect("a literal put")
            .encode_to_vec();
        let request = crate::request_build::laid_out::literal(7, "a/2");
        // A reliable `Frame` at SN 1 that carries both.
        let head = [T_MID_FRAME | FLAG_T_FRAME_R, 0x01];
        let datagram = [&head[..], &push, &request].concat();
        // What each lend of the datagram over one transport hands a host that leaves Requests as
        // `leaves` says, whether the link is to keep it, and the empty frames told.
        let lends = |kept: bool, leaves: &[bool]| {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, OPEN);
            let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
            let transport =
                UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                    slot.write(())
                })
                .expect("built");
            leaves
                .iter()
                .map(|&leaves| {
                    let mut host = Leaving {
                        leaves,
                        ..Leaving::default()
                    };
                    let mut turn = transport.input_at(0);
                    turn.datagram(
                        crate::drive::LentDatagram::bytes(&datagram).kept_by_link(kept),
                        &mut engine,
                        &*actions,
                        actions.kernel_peer(),
                        &mut host,
                    );
                    (host.handed, turn.resumes_datagram(), host.empty_frames)
                })
                .collect::<alloc::vec::Vec<_>>()
        };
        assert_eq!(
            lends(true, &[true, true, false]),
            [
                (alloc::vec![RecordKind::Push], true, 0),
                (alloc::vec![], true, 0),
                (alloc::vec![RecordKind::Request], false, 0),
            ],
            "the Push once, then the Request once it is taken"
        );
        assert_eq!(
            lends(false, &[true]),
            [(alloc::vec![RecordKind::Push, RecordKind::Request], false, 0)],
            "CONTROL: a datagram not kept is read to its end"
        );
    }

    /// A Request of a link's `Frame` is lent once the walk of its frame has returned, and the walk
    /// goes on after it. The walk's stop before a Request does not
    /// end the frame's records: they end (`EventSink::end_records`) once the Request is lent, as
    /// after a walk, so the Request ends a run of Pushes before it as a record of its frame does.
    /// Of a Frame of a Push, a Request and a Push, the three are handed in wire order, the Request
    /// whole and ended apart; two Requests in a row are each lent so, in order; a Request last in
    /// its Frame is followed by the datagram's next Frame, admitted and walked. A datagram the link
    /// keeps whose sink leaves Requests (`EventSink::leaves_request`) ends its records before the
    /// Request and lends it on the step that takes it; one the link lets go of is lent whatever
    /// the sink leaves. Turned red by a walk that hands a Request itself (no end right after it), by a walk
    /// that ends its records at the stop before a Request, by a lend that reads past its Request
    /// or loses what follows it, by a walk that does not go on after the lent Request, or by a
    /// Request lent that its sink left in a kept datagram.
    #[cfg(all(
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-frame",
        feature = "codec-push",
        feature = "rx-push",
        feature = "codec-request",
        feature = "rx-request"
    ))]
    #[test]
    fn a_request_handed_apart_is_lent_after_its_walk_and_the_walk_goes_on() {
        use crate::driver_loop::{EventSink, InPlaceRecord, RecordKind};
        use alloc::vec::Vec;
        use wz_codecs::wire_const::{FLAG_T_FRAME_R, T_MID_FRAME};

        /// What a host is told, in order: a record of a kind, or the end of a walk's records.
        #[derive(Debug, PartialEq, Eq)]
        enum Told {
            Record(RecordKind),
            End,
        }
        use Told::{End, Record};

        /// A host that leaves Requests while `leaves`, and notes what it is told and the bytes of
        /// each Request it is handed.
        struct Apart {
            leaves: bool,
            told: Vec<Told>,
            requests: Vec<Vec<u8>>,
        }

        impl EventSink for Apart {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {}

            fn record(&mut self, record: InPlaceRecord<'_, '_>) {
                if let Some(wire) = record.request_wire() {
                    self.requests.push(wire.to_vec());
                }
                self.told.push(Record(record.kind()));
            }

            fn end_records(&mut self) {
                self.told.push(End);
            }

            fn leaves_request(&mut self, _wire: usize) -> bool {
                self.leaves
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let push = crate::push_build::build_push_literal("a/1", b"v")
            .expect("a literal put")
            .encode_to_vec();
        let seven = crate::request_build::laid_out::literal(7, "a/2");
        let eight = crate::request_build::laid_out::literal(8, "a/3");
        // A reliable `Frame` head at `sn`.
        let head = |sn: u8| [T_MID_FRAME | FLAG_T_FRAME_R, sn];
        let between = [&head(1)[..], &push, &seven, &push].concat();
        let two = [&head(1)[..], &seven, &eight].concat();
        let last = [&head(1)[..], &seven, &head(2)[..], &push].concat();
        // Each lend of `datagram` over one transport to a host that leaves Requests or not: what the
        // host was told, the Requests it was handed, and whether the link is to keep the datagram.
        let lends = |datagram: &[u8], kept: bool, hosts: &[bool]| {
            let (actions, _link) = bundle();
            let mut engine = engine(&actions, OPEN);
            let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
            let transport =
                UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                    slot.write(())
                })
                .expect("built");
            hosts
                .iter()
                .map(|&leaves| {
                    let mut host = Apart {
                        leaves,
                        told: Vec::new(),
                        requests: Vec::new(),
                    };
                    let mut turn = transport.input_at(0);
                    turn.datagram(
                        crate::drive::LentDatagram::bytes(datagram).kept_by_link(kept),
                        &mut engine,
                        &*actions,
                        actions.kernel_peer(),
                        &mut host,
                    );
                    (host.told, host.requests, turn.resumes_datagram())
                })
                .collect::<Vec<_>>()
        };
        for kept in [true, false] {
            assert_eq!(
                lends(&between, kept, &[false]),
                [(
                    alloc::vec![
                        Record(RecordKind::Push),
                        Record(RecordKind::Request),
                        End,
                        Record(RecordKind::Push),
                        End
                    ],
                    alloc::vec![seven.clone()],
                    false
                )],
                "a Request between two Pushes is lent after the walk's end, kept {kept}"
            );
        }
        assert_eq!(
            lends(&two, true, &[false]),
            [(
                alloc::vec![
                    Record(RecordKind::Request),
                    End,
                    Record(RecordKind::Request),
                    End
                ],
                alloc::vec![seven.clone(), eight.clone()],
                false
            )],
            "two Requests in a row are each lent, in order"
        );
        assert_eq!(
            lends(&last, true, &[false]),
            [(
                alloc::vec![
                    Record(RecordKind::Request),
                    End,
                    Record(RecordKind::Push),
                    End
                ],
                alloc::vec![seven.clone()],
                false
            )],
            "the Frame after a lent Request is admitted and walked"
        );
        assert_eq!(
            lends(&between, true, &[true, false]),
            [
                (
                    alloc::vec![Record(RecordKind::Push), End],
                    alloc::vec![],
                    true
                ),
                (
                    alloc::vec![
                        Record(RecordKind::Request),
                        End,
                        Record(RecordKind::Push),
                        End
                    ],
                    alloc::vec![seven.clone()],
                    false
                ),
            ],
            "a Request left in a kept datagram is lent on the step that takes it"
        );
        assert_eq!(
            lends(&between, false, &[true]),
            [(
                alloc::vec![
                    Record(RecordKind::Push),
                    Record(RecordKind::Request),
                    End,
                    Record(RecordKind::Push),
                    End
                ],
                alloc::vec![seven.clone()],
                false
            )],
            "a Request of a datagram the link lets go of is lent whatever the host leaves"
        );
    }

    /// A read of a compressed batch its link keeps stops where the session's sink takes no further
    /// record and reads on from there when the link lends the same datagram again, as a bare
    /// batch's read does: of a batch of two KeepAlives, a session that closes on the first takes
    /// that one and keeps the rest, and the next step's read takes the second. The CONTROL is the
    /// same batch read by an open session, which takes both in one step. Turned red by an inflated
    /// batch read as one its link does not keep (both taken while the session takes no further
    /// record), or by a read on that inflates the datagram again rather than reading on in the
    /// batch kept.
    #[cfg(all(
        feature = "rx-in-place",
        feature = "alloc",
        feature = "codec-keep-alive",
        feature = "session-extcompression"
    ))]
    #[test]
    fn a_read_of_a_compressed_batch_stops_and_reads_on_where_it_stopped() {
        use crate::driver_loop::EventSink;

        /// A session that closes on its first event while `closes`.
        struct Closing {
            closes: bool,
            closed: bool,
            events: usize,
        }

        impl EventSink for Closing {
            fn event(&mut self, _event: IterationEvent<'_, '_>) {
                self.events += 1;
                self.closed = self.closes;
            }

            fn takes_another(&mut self) -> bool {
                !self.closed
            }

            fn takes_units(&mut self, _begun: bool) {}
        }

        let keep_alive = wz_codecs::wire_const::T_MID_KEEP_ALIVE;
        let datagram = crate::compression::compress_batch(&[keep_alive, keep_alive]);
        // The events of each step's read of the datagram over one transport, the session closing
        // on its first event in the steps `closes` names, and whether each step kept the rest.
        let steps = |closes: &[bool]| -> alloc::vec::Vec<(usize, bool)> {
            let (actions, _link) = bundle();
            actions.set_compression_offer(true);
            actions.negotiate_compression_against_peer(true);
            let mut engine = engine(&actions, OPEN);
            assert!(
                actions.compresses_batches(),
                "the link inflates what it reads"
            );
            let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
            let transport =
                UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                    slot.write(())
                })
                .expect("built");
            closes
                .iter()
                .map(|&closes| {
                    let mut session = Closing {
                        closes,
                        closed: false,
                        events: 0,
                    };
                    let mut turn = transport.input_at(0);
                    turn.datagram(
                        crate::drive::LentDatagram::bytes(&datagram).kept_by_link(true),
                        &mut engine,
                        &*actions,
                        actions.kernel_peer(),
                        &mut session,
                    );
                    (session.events, turn.resumes_datagram())
                })
                .collect()
        };

        assert_eq!(
            steps(&[true, false]),
            [(1, true), (1, false)],
            "the first step takes the record that closed it, the next the one kept"
        );
        assert_eq!(
            steps(&[false]),
            [(2, false)],
            "CONTROL: an open session takes both"
        );
    }

    /// A turn that raises nothing first leaves the application layer's deadline for the time its
    /// owner hands apart, and a turn begun raises it. Turned red by an `input_at` that raises.
    #[test]
    fn a_turn_that_raises_nothing_leaves_the_deadline_for_the_time() {
        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        actions.set_app_wake_deadline_ms(Some(0));
        {
            let turn = transport.input_at(0);
            assert!(turn.ready(), "a Router of its own takes input");
        }
        assert_eq!(actions.app_wake_deadline_ms(), Some(0), "left for the time");
        let mut wakes = 0usize;
        let mut count = |event: IterationEvent<'_, '_>| {
            if matches!(event, IterationEvent::AppWake) {
                wakes += 1;
            }
        };
        transport
            .begin_input(&*actions, 0, &mut count)
            .end(&mut engine, &*actions, &mut count);
        assert_eq!(wakes, 1, "a turn begun raises it");
        assert_eq!(actions.app_wake_deadline_ms(), None);
    }

    /// A link that is gone is told to the session's machine and reported to the owner as the
    /// link's loss, with its cause. Turned red by a `lose` that reports another outcome or does
    /// not reach the machine.
    #[test]
    fn a_lost_link_is_told_to_the_machine_and_reported_with_its_cause() {
        use crate::driver_loop::DriverLoopOutcome;
        use crate::link::LostCause;

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        let mut lost = Vec::new();
        let mut seen = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Poll(DriverLoopOutcome::LinkLost(cause)) = event {
                lost.push(matches!(cause, LostCause::PeerClosed));
            }
        };
        let turn = transport.begin_input(&*actions, 0, &mut seen);
        turn.lose(&mut engine, LostCause::PeerClosed, &mut seen);
        assert_eq!(lost, [true], "one loss, with the peer's close as its cause");
    }

    /// The first cause the session is told its link ended for is the one kept, a loss's host
    /// number with it, and a reopen clears it: what a face's departure tells a program. Turned red
    /// by a cause a later end writes over, or one a reopen leaves for the next link.
    #[test]
    fn the_first_end_cause_is_kept_until_a_reopen() {
        use crate::link::{LinkCause, LinkCauseKind, LostCause};

        let (actions, _link) = bundle();
        let mut engine = engine(&actions, &[]);
        assert_eq!(
            actions.end_cause(),
            LinkCause::UNSTATED,
            "CONTROL: none told"
        );
        let mut place = MaybeUninit::<UnicastTransport<()>>::uninit();
        let transport =
            UnicastTransport::init_in(&mut place, SessionTimeouts::from_build(), |slot| {
                slot.write(())
            })
            .expect("built");
        let mut ignore = |_: IterationEvent<'_, '_>| {};
        let turn = transport.begin_input(&*actions, 0, &mut ignore);
        turn.lose(&mut engine, LostCause::OsError(104), &mut ignore);
        let lost = LostCause::OsError(104).link_cause();
        assert_eq!(actions.end_cause(), lost);
        assert_eq!(actions.end_cause().native, 104);
        actions.note_end_cause(LinkCause::new(LinkCauseKind::Timeout, 0));
        assert_eq!(actions.end_cause(), lost, "the first cause is kept");
        actions.reset_for_reopen(actions.kernel_peer());
        #[cfg(feature = "session-reconnect")]
        assert_eq!(
            actions.end_cause(),
            LinkCause::UNSTATED,
            "a reopen clears it"
        );
    }

    /// A transport closed whole is told so from then on, apart from the cause of its link, and a
    /// reopen clears it: what a face's departure tells a watcher of which end it came to. Turned
    /// red by a fact a note leaves unset, or one a reopen leaves for the next link.
    #[cfg(feature = "transport-closed-whole")]
    #[test]
    fn a_transport_closed_whole_is_told_until_a_reopen() {
        use crate::link::{LinkCause, LinkCauseKind};

        let (actions, _link) = bundle();
        assert!(!actions.closed_whole(), "CONTROL: a transport that stands");
        actions.note_end_cause(LinkCause::new(LinkCauseKind::ClosedByPeer, 0));
        assert!(
            !actions.closed_whole(),
            "a cause alone closes nothing whole"
        );
        actions.note_closed_whole();
        assert!(actions.closed_whole());
        actions.reset_for_reopen(actions.kernel_peer());
        #[cfg(feature = "session-reconnect")]
        assert!(!actions.closed_whole(), "a reopen clears it");
    }

    /// A build that does not tell a transport closed whole from one lost with its link keeps no
    /// such fact: a note leaves the transport told as lost with its link. Turned red by a build
    /// that keeps the fact where no ABI of its reads it.
    #[cfg(not(feature = "transport-closed-whole"))]
    #[test]
    fn a_build_that_tells_no_close_whole_keeps_none() {
        let (actions, _link) = bundle();
        actions.note_closed_whole();
        assert!(!actions.closed_whole());
    }
}

// A group's transmit state over a runtime of this crate's own: what its one link is handed, and
// the numbers its JOIN reads. The tests send whole frames on the heap, which a lend-only build
// has no form of.
#[cfg(all(feature = "codec-push", not(feature = "tx-lend-only")))]
mod group_tx_tests {
    use alloc::sync::Arc;
    use alloc::vec;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use sce_forge_runtime::codec::CodecError;

    use super::PlainRuntime;
    use crate::link::{BoxedLinkDriver, LinkDropCause, LinkSendOutcome, SessionRuntime};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_init_params::{HeldDrop, TxQueueConf};
    use crate::transport_tx::{Conduit, GroupTx, GroupTxLimits, Outbound};
    use crate::tx_deadline::PushOutcome;

    /// A group's send socket that keeps each datagram it is handed, or, once its writer is gone,
    /// refuses each as a driver with no writer does, or, while it is full, lets each go as a socket
    /// with no room for it does, and counts the fences it is asked for.
    #[derive(Default)]
    struct Socket {
        sent: std::sync::Mutex<Vec<Vec<u8>>>,
        gone: AtomicBool,
        full: AtomicBool,
        fences: AtomicUsize,
    }

    impl Socket {
        fn sent(&self) -> Vec<Vec<u8>> {
            self.sent.lock().expect("no test thread panicked").clone()
        }
    }

    impl BoxedLinkDriver for Socket {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            if self.gone.load(Ordering::SeqCst) {
                return LinkSendOutcome::Dropped(LinkDropCause::WriterGone);
            }
            if self.full.load(Ordering::SeqCst) {
                return LinkSendOutcome::Dropped(LinkDropCause::NoRoom);
            }
            self.sent
                .lock()
                .expect("no test thread panicked")
                .push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn tx_fence(&self) {
            self.fences.fetch_add(1, Ordering::SeqCst);
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    /// The limits of a group of 1,024-byte frames in the 28-bit ring, with no QoS.
    fn limits() -> GroupTxLimits {
        GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            qos: false,
            compresses: false,
        }
    }

    /// The waits of a group that waits as the default policy waits.
    fn waits() -> TxQueueConf {
        TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    /// A group's limits are read off its parameters: the frame budget its batch leaves past the
    /// compression header, the ring its resolution names, its conduits and its compression, and
    /// no bound on a chain. Turned red by a field of
    /// `GroupTxLimits::of_group` read off another parameter.
    #[test]
    fn a_groups_limits_are_read_off_its_parameters() {
        let params = crate::multicast_params::MulticastParams {
            whatami: crate::WhatAmI::Peer,
            zid: [1, 2, 3, 4].into(),
            lease_ms: 5_000,
            join_interval_ms: 100,
            seq_num_res: 0x01,
            req_id_res: 0x02,
            batch_size: 512,
            is_qos: true,
            compression: true,
            tx_queue: waits(),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        };
        let limits = GroupTxLimits::of_group(&params, u16::MAX);
        assert_eq!(
            limits.frame_budget, 511,
            "the batch less the compression header"
        );
        assert_eq!(limits.sn_mask, crate::sn::mask_from_res(0x01));
        assert!(limits.qos, "the group runs a conduit per priority");
        assert!(limits.compresses, "the group compresses its batches");
    }

    /// A group of [`limits`] numbered from 7.
    fn group() -> (GroupTx<PlainRuntime>, Arc<Socket>) {
        group_of(limits())
    }

    /// A reliable message that waits for room, of two bytes.
    const PUT: Outbound = Outbound {
        conduit: Conduit {
            priority: Priority::DEFAULT,
            reliable: true,
            rides: crate::send_place::Rides::Alone,
        },
        qos: crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        ),
        size: 2,
    };

    fn body(out: &mut crate::tx_buf::Layout<'_>) -> Result<(), CodecError> {
        out.bytes(&[0xAA, 0xBB]);
        Ok(())
    }

    /// A message leaves as one reliable frame of the group's first number on its one link, and
    /// the JOIN reads the reliable channel past it and the best-effort one where it began. Turned
    /// red by a send that mints on another channel than the message's, by a group whose gate is
    /// closed at its making, or by a `next_sn` that answers the last number minted.
    #[test]
    fn a_group_frames_a_message_on_its_link_and_its_join_reads_past_it() {
        let (group, socket) = group();
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 7);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            socket.sent(),
            [vec![0x25, 0x07, 0xAA, 0xBB]],
            "a reliable Frame of SN 7 holding the message"
        );
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 8);
        assert_eq!(
            group.next_sn(Priority::DEFAULT, false),
            7,
            "the best-effort channel minted nothing"
        );
    }

    /// A group started at a stated origin numbers its first frame there, and its JOIN reads the
    /// origin on the channel that has sent nothing yet, in place of the number it was made with.
    /// Turned red by a start that reseeds one channel alone, or none (`GroupTx::start_at`).
    #[test]
    fn a_group_started_at_an_origin_numbers_its_first_frame_there() {
        let (group, socket) = group();
        group.start_at(41);
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 41);
        assert_eq!(group.next_sn(Priority::DEFAULT, false), 41);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            socket.sent(),
            [vec![0x25, 0x29, 0xAA, 0xBB]],
            "a reliable Frame of SN 41 holding the message"
        );
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 42);
        assert_eq!(group.next_sn(Priority::DEFAULT, false), 41);
    }

    /// A group of `limits` numbered from 7.
    fn group_of(limits: GroupTxLimits) -> (GroupTx<PlainRuntime>, Arc<Socket>) {
        let socket = Arc::new(Socket::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = socket.clone();
        (GroupTx::new(sink, 7, limits, waits()), socket)
    }

    /// Whether `route` hands a frame of `reliability` and `priority` to `link`.
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    fn hands_to(
        route: &crate::transport_tx::TxRoute<'_, PlainRuntime>,
        link: &crate::transport_tx::LinkTx<PlainRuntime>,
        reliability: Reliability,
        priority: Priority,
    ) -> bool {
        route.with_conduit_link(reliability, priority, |to| core::ptr::eq(to, link))
    }

    /// A route that chose a link for one message hands that message's channel to the link it
    /// chose, the route's own where it chose that, and chooses again for any other channel: the
    /// other reliability, and in a build of a conduit per priority another priority. Turned red by
    /// a choice read for a frame of another channel, or a chosen link passed over.
    #[cfg(all(feature = "transport-multilink", feature = "session-unicast"))]
    #[test]
    fn a_link_chosen_for_a_message_takes_its_channel_alone() {
        use crate::transport_tx::{ChosenLink, LinkTx, TxRoute};
        let (group, _socket) = group_of(limits());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(Socket::default());
        let other = LinkTx::<PlainRuntime>::new(
            sink,
            #[cfg(feature = "transport-stats")]
            None,
        );
        let chosen = TxRoute {
            chosen: Some(ChosenLink {
                reliability: Reliability::Reliable,
                priority: Priority::DEFAULT,
                link: Some(&other),
            }),
            ..group.route()
        };
        assert!(hands_to(
            &chosen,
            &other,
            Reliability::Reliable,
            Priority::DEFAULT
        ));
        assert!(
            hands_to(
                &chosen,
                chosen.own,
                Reliability::BestEffort,
                Priority::DEFAULT
            ),
            "another reliability is chosen again, the group's own link"
        );
        #[cfg(feature = "transport-qos")]
        assert!(
            hands_to(
                &chosen,
                chosen.own,
                Reliability::Reliable,
                Priority::DataHigh
            ),
            "another conduit is chosen again"
        );
        let plain = group.route();
        assert!(hands_to(
            &plain,
            plain.own,
            Reliability::Reliable,
            Priority::DEFAULT
        ));
        let own = TxRoute {
            chosen: Some(ChosenLink {
                reliability: Reliability::Reliable,
                priority: Priority::DEFAULT,
                link: None,
            }),
            ..group.route()
        };
        assert!(hands_to(
            &own,
            own.own,
            Reliability::Reliable,
            Priority::DEFAULT
        ));
    }

    /// Under a window each conduit holds a frame of its own: a RealTime message sent after a Data
    /// one joins no frame of the Data conduit and closes none, and the drain sends the more urgent
    /// conduit's frame first, each numbered on its own conduit. Turned red by conduits that share
    /// one frame, a message that sends a less urgent conduit's frame on its way in, or a drain that
    /// walks the conduits out of their bands' order.
    #[cfg(all(feature = "transport-qos", feature = "transport-batching"))]
    #[test]
    fn a_more_urgent_message_sent_later_leaves_first_from_its_own_conduit() {
        use crate::inbound::{parse_inbound, InboundFrame};

        let urgent = Outbound {
            conduit: Conduit {
                priority: Priority::RealTime,
                ..PUT.conduit
            },
            ..PUT
        };
        let (group, socket) = group_of(GroupTxLimits {
            qos: true,
            ..limits()
        });
        let route = group.route();
        route.tx.conduits.set_active(true);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(matches!(
            group.send(urgent, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(
            socket.sent().is_empty(),
            "both wait in their conduits' frames"
        );
        route.drain_conduits(&|_| true, true);
        let frames: Vec<_> = socket
            .sent()
            .iter()
            .map(|datagram| match parse_inbound(datagram) {
                Ok(InboundFrame::Frame { priority, sn, .. }) => (priority, sn),
                _ => panic!("a Frame"),
            })
            .collect();
        assert_eq!(frames, [(Priority::RealTime, 7), (Priority::DEFAULT, 7)]);
    }

    /// On a group that runs QoS a message of another priority than the default leaves in a frame
    /// whose `ext_qos` names its band, numbered on that band's conduit, the default conduit
    /// untouched; on a group that does not, the same message is clamped to the one default
    /// conduit and its frame carries no extension, byte for byte the frame a receiver without QoS
    /// reads. Turned red by a group that frames by the message's band whatever its conduits, or
    /// mints on another conduit than the one its frame names.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_group_frames_a_band_by_the_conduits_it_runs() {
        use crate::inbound::{parse_inbound, InboundFrame};

        let urgent = Outbound {
            conduit: Conduit {
                priority: Priority::RealTime,
                ..PUT.conduit
            },
            ..PUT
        };
        let (with_qos, socket) = group_of(GroupTxLimits {
            qos: true,
            ..limits()
        });
        assert!(matches!(
            with_qos.send(urgent, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        let sent = socket.sent();
        let Some(Ok(InboundFrame::Frame { priority, sn, .. })) =
            sent.first().map(|datagram| parse_inbound(datagram))
        else {
            panic!("one Frame");
        };
        assert_eq!((priority, sn), (Priority::RealTime, 7));
        assert_eq!(with_qos.next_sn(Priority::RealTime, true), 8);
        assert_eq!(with_qos.next_sn(Priority::DEFAULT, true), 7);

        let (without, socket) = group();
        assert!(matches!(
            without.send(urgent, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(socket.sent(), [vec![0x25, 0x07, 0xAA, 0xBB]]);
        assert_eq!(without.next_sn(Priority::DEFAULT, true), 8);
    }

    /// A message past the group's frame budget leaves as a fragment chain, one number for each
    /// fragment, consecutive on its channel's ring, so the next JOIN advertises the number after
    /// the chain. Turned red by a group that sends a frame past its budget, or numbers a chain
    /// with one number.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_message_past_the_budget_leaves_as_a_chain_of_numbers() {
        let payload = [0x5a; 200];
        let long = |out: &mut crate::tx_buf::Layout<'_>| {
            out.bytes(&payload);
            Ok(())
        };
        let (group, socket) = group_of(GroupTxLimits {
            frame_budget: 64,
            ..limits()
        });
        let message = Outbound {
            size: payload.len(),
            ..PUT
        };
        assert!(matches!(
            group.send(message, crate::tx_buf::WireWriter::new(&long)),
            Ok(PushOutcome::Pushed)
        ));
        let sent = socket.sent();
        assert!(sent.len() > 2, "200 bytes at a budget of 64 is a chain");
        assert!(sent.iter().all(|datagram| datagram.len() <= 64));
        assert!(sent
            .iter()
            .all(|datagram| datagram.first().map(|header| header & 0x1f)
                == Some(crate::wire_const::T_MID_FRAGMENT)));
        assert_eq!(
            group.next_sn(Priority::DEFAULT, true),
            7 + sent.len() as crate::sn::Sn
        );
    }

    /// A compressing group's frame is a batch: the `BatchHeader` in front, the payload
    /// lz4-compressed when that is smaller. What the header and the payload give back is the frame
    /// a plain group sends, on the same number; a frame that does not shrink is sent raw behind a
    /// clear header, one byte longer. Turned red by a group that sends its frames plain whatever
    /// it negotiated, or compresses one that does not shrink.
    #[cfg(feature = "transport-compression")]
    #[test]
    fn a_compressing_group_sends_each_frame_as_a_batch() {
        for (payload, shrinks) in [(&[0x5a; 600][..], true), (&[0x5a][..], false)] {
            let write = |out: &mut crate::tx_buf::Layout<'_>| {
                out.bytes(payload);
                Ok(())
            };
            let message = Outbound {
                size: payload.len(),
                ..PUT
            };
            let (plain, plain_socket) = group();
            assert!(matches!(
                plain.send(message, crate::tx_buf::WireWriter::new(&write)),
                Ok(PushOutcome::Pushed)
            ));
            let (squeezing, socket) = group_of(GroupTxLimits {
                compresses: true,
                ..limits()
            });
            assert!(matches!(
                squeezing.send(message, crate::tx_buf::WireWriter::new(&write)),
                Ok(PushOutcome::Pushed)
            ));
            let (wire, frame) = (socket.sent(), plain_socket.sent());
            let (Some(wire), Some(frame)) = (wire.first(), frame.first()) else {
                panic!("one datagram each");
            };
            assert_eq!(
                crate::compression::decompress_batch(wire, 1_024).as_deref(),
                Some(&frame[..])
            );
            let compressed = wire[0] & crate::compression::BATCH_HEADER_COMPRESSION != 0;
            assert_eq!(compressed, shrinks, "payload of {} bytes", payload.len());
            if shrinks {
                assert!(wire.len() < frame.len());
            } else {
                assert_eq!(wire.len(), frame.len() + 1);
            }
            assert_eq!(
                squeezing.next_sn(Priority::DEFAULT, true),
                plain.next_sn(Priority::DEFAULT, true)
            );
        }
    }

    /// A group whose socket's writer went away refuses its next send typed, as a link's closed
    /// gate does, and hands the socket nothing more. Turned red by a send that does not read the
    /// gate, or an emit that leaves it open on a writer that is gone.
    #[test]
    fn a_group_whose_writer_is_gone_refuses_its_next_send() {
        let (group, socket) = group();
        socket.gone.store(true, Ordering::SeqCst);
        assert!(
            matches!(
                group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
                Ok(PushOutcome::Pushed)
            ),
            "the frame was handed over; the socket's refusal closes the gate behind it"
        );
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Err(SendWireError::TransportUnavailable)
        ));
        assert!(socket.sent().is_empty());
    }

    /// A message whose datagram the group's socket had no room for is answered congested, as
    /// zenoh-pico's group send answers the write its socket refused
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @
    /// `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`): its number is spent,
    /// the gate stays open for the next message, which leaves on the number after it, and the
    /// message is its sender's to count, not one the link lost. Turned red by a send that answers
    /// the socket's refusal for room as pushed, or by a place that counts the answered message
    /// lost as well. Only a build that sends to groups (`session-multicast`) holds what a route is
    /// to a group (`RouteGroup`), and so a give-up of a frame its socket let go.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_message_its_socket_has_no_room_for_is_congested_and_spends_its_number() {
        let (group, socket) = group();
        socket.full.store(true, Ordering::SeqCst);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Congested)
        ));
        #[cfg(feature = "link-loss-count")]
        {
            let route = group.route();
            assert_eq!(
                route.own.lost_frames(),
                1,
                "the socket did not write the frame"
            );
            assert_eq!(
                route.own.messages_lost_this_life(),
                0,
                "the message is its sender's to count"
            );
        }
        socket.full.store(false, Ordering::SeqCst);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            socket.sent(),
            [vec![0x25, 0x08, 0xAA, 0xBB]],
            "a reliable Frame of the number after the refused one's"
        );
    }

    /// A message its body refuses is answered refused, as the group's send place answered it:
    /// nothing leaves and no number is taken, so the next message leaves as the group's first.
    /// Turned red by a send that answers the place's refusal as another outcome (an error of the
    /// transport, or a message sent).
    #[test]
    fn a_message_its_body_refuses_is_answered_as_the_place_refused_it() {
        let (group, socket) = group();
        let refuses = |_: &mut crate::tx_buf::Layout<'_>| Err(CodecError::InvalidUtf8);
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&refuses)),
            Ok(PushOutcome::Refused(CodecError::InvalidUtf8))
        ));
        assert!(socket.sent().is_empty(), "nothing of it left");
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            socket.sent(),
            [vec![0x25, 0x07, 0xAA, 0xBB]],
            "the next message takes the number the refused one did not"
        );
    }

    /// A link whose queue stays full: each ask for room is answered congested, the wait it was
    /// made with noted.
    #[derive(Default)]
    struct Full {
        asked: std::sync::Mutex<Vec<u64>>,
    }

    impl BoxedLinkDriver for Full {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn wait_for_room(
            &self,
            _priority: Priority,
            wait: crate::link::RoomWait,
        ) -> crate::link::RoomAnswer {
            self.asked
                .lock()
                .expect("no test thread panicked")
                .push(wait.wait_us());
            crate::link::RoomAnswer {
                room: crate::link::LinkRoom::Congested,
                waited_us: wait.wait_us(),
            }
        }

        fn try_reserve_room(&self, _priority: Priority) -> Option<crate::link::RoomPermit> {
            None
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    /// A message that may not be dropped, sent at once on a link whose queue is full, asks for
    /// room with no wait and is congested, where the same message sent to wait asks with the
    /// group's `wait_before_close`. Turned red by an at-once send that asks with the message's
    /// own wait, or one that is answered pushed on a full link.
    #[test]
    fn a_message_sent_at_once_asks_for_room_with_no_wait() {
        let full = Arc::new(Full::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = full.clone();
        let close_us = waits().wait_before_close_us;
        assert!(close_us > 0, "the default policy waits before it closes");
        let group = GroupTx::<PlainRuntime>::new(sink, 7, limits(), waits());
        assert!(matches!(
            group.send_at_once(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Congested)
        ));
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Congested)
        ));
        assert_eq!(
            *full.asked.lock().expect("no test thread panicked"),
            [0, close_us]
        );
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 7, "nothing minted");
    }

    /// A group made over a link its holder placed sends through that place as one made over a sink
    /// does, and once the place is retired a send finds no link and nothing more leaves: the group
    /// reaches its link through the place alone. Turned red by a placed group that keeps a handle
    /// of its own on the link, or reads it past the place's retirement.
    #[test]
    fn a_group_over_a_placed_link_sends_through_the_place_until_it_is_retired() {
        let socket = Arc::new(Socket::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = socket.clone();
        let group =
            GroupTx::<PlainRuntime>::placed(<PlainRuntime>::place_link(sink), 7, limits(), waits());
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(socket.sent().len(), 1, "the placed link took the frame");
        assert!(
            group.route().own.place().retire(),
            "the holder retires its place"
        );
        assert!(
            !matches!(
                group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
                Ok(PushOutcome::Pushed)
            ),
            "a send past the retirement reaches no link"
        );
        assert_eq!(socket.sent().len(), 1, "and nothing more leaves");
    }

    /// A sender is read as holding its conduit while its body is written, and as gone once its
    /// send returned. Turned red by a reading of no flag, or of a flag the walk does not raise.
    #[test]
    fn a_group_reads_a_sender_inside_its_conduit() {
        let (group, _socket) = group();
        assert!(!group.sending(), "no sender at rest");
        let inside = core::cell::Cell::new(false);
        let probe = |out: &mut crate::tx_buf::Layout<'_>| {
            inside.set(group.sending());
            body(out)
        };
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&probe)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(inside.get(), "the sender held its conduit while it wrote");
        assert!(!group.sending(), "and let go of it once it returned");
    }

    /// Inside the batch window two messages join one frame, which leaves only at the stop, under
    /// one number. Turned red by a `batch_start` that opens no window, or a `batch_stop` that
    /// closes it without handing the open frame over.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_group_window_holds_its_messages_in_one_frame_until_the_stop() {
        let (group, socket) = group();
        group.batch_start();
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(socket.sent().is_empty(), "the window holds the frame");
        group.batch_stop();
        assert_eq!(
            socket.sent(),
            [vec![0x25, 0x07, 0xAA, 0xBB, 0xAA, 0xBB]],
            "one frame of SN 7 holding both"
        );
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 8);
    }

    /// The frame a batch window held, given up at the flush for want of room, is each of its
    /// messages dropped once: their senders were answered as they wrote, so the place charges
    /// them, and the socket's refusal of the frame is not charged beside them. Turned red by the
    /// frame charged as one drop or as none, or by its messages not counted lost on the link. A
    /// build that sends to no group gives no frame up (`RouteGroup`).
    #[cfg(all(feature = "session-multicast", feature = "transport-batching"))]
    #[test]
    fn a_window_frame_given_up_for_room_at_its_flush_drops_each_message_once() {
        let (group, socket) = group();
        group.batch_start();
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        socket.full.store(true, Ordering::SeqCst);
        group.batch_flush();
        assert!(socket.sent().is_empty(), "CONTROL: the socket took nothing");
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            group.stats().report().tx.n_dropped,
            2,
            "each message of the frame, once"
        );
        #[cfg(feature = "link-loss-count")]
        {
            let route = group.route();
            assert_eq!(route.own.lost_frames(), 1);
            assert_eq!(route.own.messages_lost_this_life(), 2);
        }
    }

    /// A message that does not fit the frame a window holds sends that frame first. Given up there
    /// for want of room, the frame's one message is dropped once, charged by the place, and the
    /// message behind it, never written, is answered congested, its sender's to count. Turned red
    /// by the frame sent ahead charged as nothing, or by the message behind it charged as well. A
    /// build that sends to no group gives no frame up (`RouteGroup`).
    #[cfg(all(feature = "session-multicast", feature = "transport-batching"))]
    #[test]
    fn a_frame_sent_ahead_and_given_up_for_room_drops_its_message_once() {
        // Past what the open frame has left of its budget, within a frame of its own.
        const LONG: [u8; 1_021] = [0x5a; 1_021];
        let long = |out: &mut crate::tx_buf::Layout<'_>| {
            out.bytes(&LONG);
            Ok::<(), CodecError>(())
        };
        let (group, socket) = group();
        group.batch_start();
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        socket.full.store(true, Ordering::SeqCst);
        let put = Outbound {
            size: LONG.len(),
            ..PUT
        };
        assert!(matches!(
            group.send(put, crate::tx_buf::WireWriter::new(&long)),
            Ok(PushOutcome::Congested)
        ));
        assert!(socket.sent().is_empty(), "CONTROL: the socket took nothing");
        #[cfg(feature = "transport-stats")]
        assert_eq!(
            group.stats().report().tx.n_dropped,
            1,
            "the message of the frame sent ahead, once"
        );
        #[cfg(feature = "link-loss-count")]
        assert_eq!(group.route().own.messages_lost_this_life(), 1);
    }

    /// A JOIN reads each channel past the frames handed over, and the link is told that what it
    /// holds leaves before the JOIN. Turned red by an `advertise` that reads the last number minted,
    /// reads another channel's, or asks the link for no fence.
    #[test]
    fn a_join_reads_past_the_frames_handed_over_and_fences_the_link() {
        let (group, socket) = group();
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        let mut on = crate::sn::MulticastTxConduits::new(crate::sn::mask_from_res(2));
        group.advertise(&mut on);
        let next = on.advertise_default();
        assert_eq!((next.next_reliable, next.next_best_effort), (8, 7));
        assert_eq!(socket.fences.load(Ordering::SeqCst), 1);
    }

    /// A frame a batch window holds open is handed over before the JOIN reads past it, so no JOIN
    /// advertises a number whose frame could still follow it. Turned red by an `advertise` that
    /// reads the numbers without handing the open frame over.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_join_hands_the_open_frame_over_before_it_reads_past_it() {
        let (group, socket) = group();
        group.batch_start();
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(socket.sent().is_empty(), "the window holds the frame");
        let mut on = crate::sn::MulticastTxConduits::new(crate::sn::mask_from_res(2));
        group.advertise(&mut on);
        assert_eq!(socket.sent(), [vec![0x25, 0x07, 0xAA, 0xBB]]);
        assert_eq!(on.advertise_default().next_reliable, 8);
    }

    /// A control message of a group that runs QoS is sent behind what the link holds, and a data
    /// message is not. Turned red by a send that fences no control message, or fences every one.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_control_message_is_sent_behind_what_the_link_holds() {
        let socket = Arc::new(Socket::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = socket.clone();
        let group = GroupTx::<PlainRuntime>::new(
            sink,
            7,
            GroupTxLimits {
                qos: true,
                ..limits()
            },
            waits(),
        );
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            socket.fences.load(Ordering::SeqCst),
            0,
            "data is no barrier"
        );
        let control = Outbound {
            conduit: Conduit {
                priority: Priority::Control,
                ..PUT.conduit
            },
            ..PUT
        };
        assert!(matches!(
            group.send(control, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(socket.fences.load(Ordering::SeqCst), 1);
    }

    /// A full link promises no room, and a message sent under room its sender holds asks the link
    /// for none and is framed. Turned red by a reservation that ignores the link's answer, or a
    /// reserved send that asks for room and finds the link congested.
    #[test]
    fn a_message_sent_under_reserved_room_asks_the_link_for_none() {
        let full = Arc::new(Full::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = full.clone();
        let group = GroupTx::<PlainRuntime>::new(sink, 7, limits(), waits());
        assert!(matches!(group.try_reserve(PUT, 1), Ok(None)));
        assert!(matches!(
            group.send_reserved(PUT, crate::tx_buf::WireWriter::new(&body)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(full
            .asked
            .lock()
            .expect("no test thread panicked")
            .is_empty());
        assert_eq!(group.next_sn(Priority::DEFAULT, true), 8);
    }

    /// A link whose room is free until it is filled, noting the wait of each ask.
    #[derive(Default)]
    struct Fillable {
        full: AtomicBool,
        asked: std::sync::Mutex<Vec<u64>>,
    }

    impl BoxedLinkDriver for Fillable {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn wait_for_room(
            &self,
            _priority: Priority,
            wait: crate::link::RoomWait,
        ) -> crate::link::RoomAnswer {
            self.asked
                .lock()
                .expect("no test thread panicked")
                .push(wait.wait_us());
            if self.full.load(Ordering::SeqCst) {
                crate::link::RoomAnswer {
                    room: crate::link::LinkRoom::Congested,
                    waited_us: wait.wait_us(),
                }
            } else {
                crate::link::RoomAnswer::at_once(crate::link::LinkRoom::Free)
            }
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    /// The group of [`limits`] under the queue profile `held_drop`, over a link that has room.
    fn fillable_group(held_drop: HeldDrop) -> (GroupTx<PlainRuntime>, Arc<Fillable>) {
        let link = Arc::new(Fillable::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let tx_queue = TxQueueConf {
            held_drop,
            ..waits()
        };
        (GroupTx::new(sink, 7, limits(), tx_queue), link)
    }

    /// A message that may be dropped, sent while another send holds its conduit (from inside that
    /// send's body, which runs under the lock): what each send answered.
    fn sent_behind_a_holder(
        group: &GroupTx<PlainRuntime>,
        link: &Fillable,
    ) -> (Option<PushOutcome>, Option<PushOutcome>) {
        let droppable = Outbound {
            qos: PUT.qos.with_congestion(crate::qos::CongestionControl::Drop),
            ..PUT
        };
        let waited = core::cell::Cell::new(None);
        let at_once = core::cell::Cell::new(None);
        let holding = |out: &mut crate::tx_buf::Layout<'_>| {
            link.full.store(true, Ordering::SeqCst);
            waited.set(
                group
                    .send(droppable, crate::tx_buf::WireWriter::new(&body))
                    .ok(),
            );
            at_once.set(
                group
                    .send_at_once(droppable, crate::tx_buf::WireWriter::new(&body))
                    .ok(),
            );
            body(out)
        };
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&holding)),
            Ok(PushOutcome::Pushed)
        ));
        (waited.take(), at_once.take())
    }

    /// Under pico's profile a droppable message behind another sender is dropped at once and asks
    /// the link nothing. Turned red by a send that waits for room behind the holder.
    #[test]
    fn behind_a_holder_picos_profile_drops_at_once() {
        let (group, link) = fillable_group(HeldDrop::DropAtOnce);
        let (waited, at_once) = sent_behind_a_holder(&group, &link);
        assert!(matches!(waited, Some(PushOutcome::Held)));
        assert!(matches!(at_once, Some(PushOutcome::Held)));
        let close_us = waits().wait_before_close_us;
        assert_eq!(
            *link.asked.lock().expect("no test thread panicked"),
            [close_us],
            "only the holder asked for room"
        );
    }

    /// A send that holds one priority's conduit holds no send of another: made from inside its
    /// write, a message of another priority is sent, and one of its own (CONTROL) finds the conduit
    /// held. Turned red by one lock for every priority's conduit, under which a send that waits for
    /// room would hold every other back.
    #[cfg(feature = "transport-qos")]
    #[test]
    fn a_send_holds_the_conduit_of_its_own_priority_alone() {
        let link = Arc::new(Fillable::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link;
        let group = GroupTx::<PlainRuntime>::new(
            sink,
            7,
            GroupTxLimits {
                qos: true,
                ..limits()
            },
            TxQueueConf {
                held_drop: HeldDrop::DropAtOnce,
                ..waits()
            },
        );
        let inside = |priority| {
            let droppable = Outbound {
                conduit: Conduit {
                    priority,
                    ..PUT.conduit
                },
                qos: PUT.qos.with_congestion(crate::qos::CongestionControl::Drop),
                ..PUT
            };
            group
                .send(droppable, crate::tx_buf::WireWriter::new(&body))
                .ok()
        };
        let sent = core::cell::Cell::new(None);
        let holding = |out: &mut crate::tx_buf::Layout<'_>| {
            sent.set(Some((
                inside(Priority::RealTime),
                inside(PUT.conduit.priority),
            )));
            body(out)
        };
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&holding)),
            Ok(PushOutcome::Pushed)
        ));
        assert!(matches!(
            sent.take(),
            Some((Some(PushOutcome::Pushed), Some(PushOutcome::Held)))
        ));
    }

    /// A probe takes its conduit's lock once (`ConduitTake::Once`): behind another send it is not
    /// taken, its body is not written and the link is asked nothing, even under a queue profile that
    /// waits for room behind a holder. Turned red by a take of one try that waits for the lock, asks
    /// the link for room, or writes behind the holder.
    #[cfg(feature = "alloc")]
    #[test]
    fn a_probe_behind_a_holder_is_not_taken_and_asks_the_link_nothing() {
        use crate::transport_tx::{ConduitTake, PushOn, Pushed};
        use crate::tx_deadline::PushDeadline;

        let (group, link) = fillable_group(HeldDrop::WaitForRoom);
        let probed = core::cell::Cell::new(None);
        let holding = |out: &mut crate::tx_buf::Layout<'_>| {
            link.full.store(true, Ordering::SeqCst);
            let written = core::cell::Cell::new(false);
            let probe_body = |out: &mut crate::tx_buf::Layout<'_>| {
                written.set(true);
                body(out)
            };
            let pushed = group.route().push(
                ConduitTake::Once,
                PushOn {
                    priority: Priority::DEFAULT,
                    class: crate::transport_tx::FrameClass::Reliable,
                    rides: crate::send_place::Rides::Alone,
                    reserved: false,
                    #[cfg(not(feature = "transport-qos"))]
                    express: false,
                    #[cfg(feature = "link-loss-detail")]
                    control: false,
                    #[cfg(feature = "transport-lowlatency")]
                    lean: false,
                },
                2,
                &mut PushDeadline::new(true, &waits()),
                crate::tx_buf::WireWriter::new(&probe_body),
            );
            probed.set(Some((matches!(pushed, Pushed::NotTaken), written.get())));
            body(out)
        };
        assert!(matches!(
            group.send(PUT, crate::tx_buf::WireWriter::new(&holding)),
            Ok(PushOutcome::Pushed)
        ));
        assert_eq!(
            probed.take(),
            Some((true, false)),
            "not taken, and its body not written"
        );
        let close_us = waits().wait_before_close_us;
        assert_eq!(
            *link.asked.lock().expect("no test thread panicked"),
            [close_us],
            "only the holder asked for room"
        );
    }

    /// Under a profile that waits for room, zenoh's or one that tells its sender of the drop, a
    /// droppable message behind another sender asks the link for room
    /// within its own wait and is a congestion drop when there is none, while a message sent at
    /// once is still dropped at once. Turned red by a send that ignores the profile, or an at-once
    /// send that waits.
    #[cfg(feature = "tx-held-wait")]
    #[test]
    fn behind_a_holder_zenohs_profile_waits_for_room_within_the_messages_wait() {
        for held_drop in [HeldDrop::WaitForRoom, HeldDrop::WaitThenTell] {
            let (group, link) = fillable_group(held_drop);
            let (waited, at_once) = sent_behind_a_holder(&group, &link);
            assert!(matches!(waited, Some(PushOutcome::Congested)));
            assert!(matches!(at_once, Some(PushOutcome::Held)));
            let conf = waits();
            assert_eq!(
                *link.asked.lock().expect("no test thread panicked"),
                [conf.wait_before_close_us, conf.wait_before_drop_us]
            );
        }
    }
}

/// `reset_for_reopen` clears the session's namespace correlation (the ids it blocked) but keeps
/// the namespace itself: on reopen the peer re-handshakes with empty declaration tables and a
/// restarted id space, so a block from before must not swallow the re-handshaked peer's id-only
/// withdrawal, and the node's namespace still strips after it. Read on the records of a frame
/// read where it lies. CONTROL: the block holds before the reopen. Turned red by a reopen that
/// keeps the blocked ids, or one that drops the namespace.
#[cfg(all(
    feature = "routing-namespace",
    feature = "session-reconnect",
    feature = "codec-frame",
    feature = "codec-declare"
))]
#[test]
fn a_reopen_clears_the_namespace_blocks_and_keeps_the_namespace() {
    use crate::namespace::LentIngress;
    use crate::session_actions::NamespaceAdmit;
    use sce_forge_runtime::codec::{Bounded, FrameText, Maybe};
    use wz_codecs::decl_subscriber::DeclSubscriberView;
    use wz_codecs::declare::{DeclareView, DeclareViewVariant};
    use wz_codecs::undecl_subscriber::UndeclSubscriberView;
    use wz_codecs::wireexpr::{WireexprView, WireexprViewVariant};
    use wz_codecs::wireexpr_local::WireexprLocalView;

    /// A subscriber declared under `id` on the literal `key`, read where `key` lies.
    fn declared(id: u64, key: &str) -> DeclareView<'_> {
        DeclareView {
            body: DeclareViewVariant::CodecZenohDeclSubscriber(DeclSubscriberView {
                id,
                keyexpr: WireexprView {
                    body: WireexprViewVariant::WireexprLocal(WireexprLocalView {
                        id: 0,
                        suffix_len: Maybe::some(key.len() as u64),
                        suffix: Maybe::some(
                            Bounded::new(FrameText::new(key)).expect("a key within the bound"),
                        ),
                    }),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
    }
    /// The withdrawal of the subscriber declared under `id`, by its id alone.
    fn withdrawn(id: u64) -> DeclareView<'static> {
        DeclareView {
            body: DeclareViewVariant::CodecZenohUndeclSubscriber(UndeclSubscriberView {
                id,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    let (actions, _link) = bundle_in_namespace();
    let mut admit = NamespaceAdmit(&actions);
    assert!(
        !admit.declare(&mut declared(5, "other/x")),
        "a declaration out of the namespace is dropped and its id blocked"
    );
    assert!(
        !admit.declare(&mut withdrawn(5)),
        "CONTROL: before the reopen the blocked id's withdrawal is dropped"
    );

    actions.reset_for_reopen(actions.kernel_peer());
    let mut admit = NamespaceAdmit(&actions);
    assert!(
        admit.declare(&mut withdrawn(5)),
        "the reopen cleared the block: the re-handshaked id's withdrawal passes"
    );
    assert!(
        admit.declare(&mut declared(6, "myns/foo")),
        "the namespace survived the reopen: a declaration under it is kept"
    );
}

/// What a publish that states an admission retry offers each link
/// ([`SessionLinkActions::offer_push_qos`]): sent where the link has room, and left the caller's,
/// with nothing written, where it has none.
#[cfg(all(
    feature = "codec-push",
    feature = "alloc",
    not(feature = "tx-lend-only")
))]
mod offered_push {
    use super::*;
    use crate::qos::Priority;
    use crate::session_actions::{Probed, PushParts, SendAs};

    /// A link whose stack has no room: each ask for room is answered congested at once.
    #[derive(Default)]
    struct NoRoom {
        written: AtomicUsize,
    }

    impl BoxedLinkDriver for NoRoom {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.written.fetch_add(1, Ordering::SeqCst);
            LinkSendOutcome::Sent
        }

        fn wait_for_room(
            &self,
            _priority: Priority,
            wait: crate::link::RoomWait,
        ) -> crate::link::RoomAnswer {
            crate::link::RoomAnswer {
                room: crate::link::LinkRoom::Congested,
                waited_us: wait.wait_us(),
            }
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    /// Offer a best-effort put on `demo/offer` to the link of `actions`, made established.
    fn offer(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
    ) -> Option<Result<Probed, crate::send_wire_error::SendWireError>> {
        actions.enter_established();
        let none = crate::metadata::PushMetadata::default();
        actions.offer_push_qos(
            crate::named_key::NamedKey::literal("demo/offer").expect("a key"),
            PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(b"v"),
                meta: &none,
            },
            SendAs {
                reliable: false,
                express: true,
                priority: Priority::DEFAULT,
            },
            crate::session_actions::EgressAsk::Admission,
        )
    }

    /// Turned red by an offer that sends nothing on a link with room.
    #[test]
    fn an_offer_to_a_link_with_room_is_sent() {
        let (actions, link) = bundle();
        assert_eq!(offer(&actions), Some(Ok(Probed::Sent)));
        assert_eq!(link.written.load(Ordering::SeqCst), 1, "the frame left");
    }

    /// Turned red by an offer that waits for the stack, writes the frame, or drops it as the
    /// caller's own send would.
    #[test]
    fn an_offer_to_a_link_with_no_room_is_left_the_callers() {
        let link = Arc::new(NoRoom::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        assert_eq!(offer(&actions), Some(Ok(Probed::NoRoom)));
        assert_eq!(link.written.load(Ordering::SeqCst), 0, "nothing left");
    }
}

/// How a session's sends of the caller's own ask for room, as its owner names it
/// (`SessionLinkActions::set_room_ask`): waiting, trying once with no wait, or as a send whose wait
/// was spent with nothing of the session held.
/// The mark a sender leaves on its conduit (`SenderInside`) on a session's own route, which a
/// droppable sender whose try of the conduit failed reads to tell a sender from the writer's flush.
#[cfg(all(
    feature = "codec-push",
    feature = "alloc",
    not(feature = "tx-lend-only")
))]
mod conduit_sender_mark {
    use super::*;
    use crate::qos::Priority;
    use crate::transport_tx::{ConduitTake, FrameClass, PushOn, Pushed};
    use crate::tx_deadline::PushDeadline;

    /// A push of one message on the session's default conduit: whether the conduit read as held
    /// by a sender while the message was written, whether it still reads so once the push
    /// returned, and whether the push wrote.
    fn marked_around_a_push(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
    ) -> (Option<bool>, bool, bool) {
        let route = actions.route();
        let marked = || {
            crate::runtime_cell::FlagCell::load(
                route.tx.conduits.sender_flag(Priority::DEFAULT),
                Ordering::Relaxed,
            )
        };
        let inside = core::cell::Cell::new(None);
        let probe = |out: &mut crate::tx_buf::Layout<'_>| -> Result<(), sce_forge_runtime::codec::CodecError> {
            inside.set(Some(marked()));
            out.bytes(&[0xAA, 0xBB]);
            Ok(())
        };
        let pushed = route.push(
            ConduitTake::Wait,
            PushOn {
                priority: Priority::DEFAULT,
                class: FrameClass::Reliable,
                rides: crate::send_place::Rides::Alone,
                reserved: false,
                #[cfg(not(feature = "transport-qos"))]
                express: false,
                #[cfg(feature = "link-loss-detail")]
                control: false,
                #[cfg(feature = "transport-lowlatency")]
                lean: false,
            },
            2,
            &mut PushDeadline::new(false, &params().tx_queue),
            crate::tx_buf::WireWriter::new(&probe),
        );
        (
            inside.get(),
            marked(),
            matches!(pushed, Pushed::Written(Ok(_))),
        )
    }

    /// Where a try of the conduit can fail, a sender marks the conduit for as long as it writes
    /// and lets the mark go as it returns. Turned red by a write that marks nothing on a session's
    /// own route, or a mark left behind.
    #[test]
    fn a_sender_marks_its_conduit_while_it_writes_where_a_try_of_it_can_fail() {
        let (actions, _link) = bundle();
        actions.enter_established();
        let (inside, after, written) = marked_around_a_push(&actions);
        assert!(written, "CONTROL: the push wrote");
        assert_eq!(inside, Some(true), "marked while it wrote");
        assert!(!after, "and unmarked once it returned");
    }
}

#[cfg(all(feature = "alloc", feature = "codec-push"))]
mod room_ask {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::{params, PlainRuntime, StillClock};
    use crate::link::{
        BoxedLinkDriver, LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot,
        TxSlotGrant,
    };
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_wire_error::SendWireError;
    use crate::session_actions::{RoomAsk, SessionLinkActions};
    use crate::session_init_params::HeldDrop;

    /// A link that has room while `room` is set or it took fewer than `free_frames` frames, and
    /// none otherwise but for an ask that may wait where `frees_on_wait` is set, which finds the
    /// room that came meanwhile; it notes the wait each ask for room was made with, lends its one
    /// slot to every ask, and keeps each frame sent. While `untaken` is set its stream takes no byte
    /// of a frame and the link lets each go, counted in `let_go`. `staged` counts the frames it was
    /// told a send left open for its writer.
    struct RoomLink {
        staged: AtomicUsize,
        untaken: AtomicBool,
        let_go: AtomicUsize,
        room: AtomicBool,
        free_frames: AtomicUsize,
        frees_on_wait: bool,
        asked: Mutex<Vec<u64>>,
        slot: Mutex<Vec<u8>>,
        sent: Mutex<Vec<Vec<u8>>>,
    }

    impl RoomLink {
        fn new(room: bool) -> Arc<Self> {
            Arc::new(Self {
                staged: AtomicUsize::new(0),
                untaken: AtomicBool::new(false),
                let_go: AtomicUsize::new(0),
                room: AtomicBool::new(room),
                free_frames: AtomicUsize::new(0),
                frees_on_wait: false,
                asked: Mutex::new(Vec::new()),
                slot: Mutex::new(alloc::vec![0; 8192]),
                sent: Mutex::new(Vec::new()),
            })
        }

        /// A link with room until it took its first frame, and after it, where `frees_on_wait`,
        /// for each ask that may wait.
        #[cfg(all(feature = "transport-fragmentation", feature = "pubsub-qos"))]
        fn first_only(frees_on_wait: bool) -> Arc<Self> {
            Arc::new(Self {
                staged: AtomicUsize::new(0),
                untaken: AtomicBool::new(false),
                let_go: AtomicUsize::new(0),
                room: AtomicBool::new(false),
                free_frames: AtomicUsize::new(1),
                frees_on_wait,
                asked: Mutex::new(Vec::new()),
                slot: Mutex::new(alloc::vec![0; 8192]),
                sent: Mutex::new(Vec::new()),
            })
        }

        /// The waits the asks for room were made with, in order.
        fn asked(&self) -> Vec<u64> {
            self.asked.lock().expect("the asks").clone()
        }

        /// The frames the link took, in order.
        fn sent(&self) -> Vec<Vec<u8>> {
            self.sent.lock().expect("the sends").clone()
        }

        /// Room for one frame more than the link took.
        #[cfg(wz_first_waits)]
        fn free_one(&self) {
            let taken = self.sent.lock().expect("the sends").len();
            self.free_frames.store(taken + 1, Ordering::SeqCst);
        }

        /// Which of `names` each frame the link took carries, in order.
        #[cfg(wz_first_waits)]
        fn carried<'n>(&self, names: &[&'n [u8]]) -> Vec<&'n [u8]> {
            let sent = self.sent();
            let named = sent.iter().flat_map(|frame| {
                names
                    .iter()
                    .filter(|name| frame.windows(name.len()).any(|bytes| bytes == **name))
            });
            named.copied().collect()
        }

        /// Room from now on, and no ask noted yet.
        fn free(&self) {
            self.room.store(true, Ordering::SeqCst);
            self.asked.lock().expect("the asks").clear();
        }
    }

    impl BoxedLinkDriver for RoomLink {
        fn tx_staged(&self) {
            self.staged.fetch_add(1, Ordering::SeqCst);
        }

        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn wait_for_room_for(
            &self,
            _class: Reliability,
            _priority: Priority,
            wait: RoomWait,
        ) -> RoomAnswer {
            self.asked.lock().expect("the asks").push(wait.wait_us());
            let free_frame = self.sent.lock().expect("the sends").len()
                < self.free_frames.load(Ordering::SeqCst);
            if self.room.load(Ordering::SeqCst) || free_frame {
                RoomAnswer::at_once(LinkRoom::Free)
            } else if self.frees_on_wait && wait.wait_us() > 0 {
                RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us: 1,
                }
            } else {
                RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us: wait.wait_us(),
                }
            }
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            if self.untaken.load(Ordering::SeqCst) {
                self.let_go.fetch_add(1, Ordering::SeqCst);
                return LinkSendOutcome::Dropped(LinkDropCause::NoRoom);
            }
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    /// An established session over `link`.
    fn session(link: &Arc<RoomLink>) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.enter_established();
        actions
    }

    /// [`session`] whose queue settles an expired blocking message as `keeps` says, whatever the
    /// build's default: kept (`tx-expiry-keeps-session` on, zenoh-pico's), the message dropped and
    /// its sender told, or closing, upstream's
    /// (`io/zenoh-transport/src/unicast/universal/tx.rs` @ `if !pushed && !msg.is_droppable() {`).
    #[cfg(all(
        any(feature = "codec-linkstate", feature = "transport-fragmentation"),
        feature = "pubsub-qos"
    ))]
    fn session_expiring(
        link: &Arc<RoomLink>,
        keeps: bool,
    ) -> Arc<SessionLinkActions<PlainRuntime, StillClock>> {
        let mut params = params();
        params.tx_queue.expiry_keeps_session = keeps;
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.enter_established();
        actions
    }

    const SEND: super::super::SendAs = super::super::SendAs {
        reliable: true,
        express: false,
        priority: Priority::DEFAULT,
    };

    fn key() -> crate::named_key::NamedKey<'static> {
        crate::named_key::NamedKey::literal("home/room").expect("a key")
    }

    /// A plain put of `len` bytes, which may be dropped: a put's congestion control is `Drop`.
    fn put(
        actions: &SessionLinkActions<PlainRuntime, StillClock>,
        len: usize,
    ) -> Option<Result<(), SendWireError>> {
        actions.send_plain_put_qos(key(), &alloc::vec![0x5a; len], None, SEND)
    }

    /// The wait a put asks for room with on a session that waits.
    fn drop_wait_us() -> u64 {
        params().tx_queue.wait_before_drop_us
    }

    /// How many times the link was told of the frame a put left in its window, which it takes only
    /// at a flush, by a session of a runtime whose links hear it as `HEARS` says.
    #[cfg(feature = "transport-batching")]
    fn staged_told<const HEARS: bool>() -> usize {
        let link = RoomLink::new(true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions = SessionLinkActions::<PlainRuntime<false, HEARS>, StillClock>::new_generic(
            sink,
            params(),
            StillClock,
        )
        .expect("the heap has room");
        actions.enter_established();
        actions.set_auto_batching(true);
        assert_eq!(
            actions.send_plain_put_qos(key(), &[0x5a; 8], None, SEND),
            Some(Ok(()))
        );
        assert!(
            link.sent().is_empty(),
            "CONTROL: the put stands in its frame"
        );
        assert_eq!(actions.batch_flush(), Ok(()));
        assert_eq!(link.sent().len(), 1, "and leaves at the flush");
        link.staged.load(Ordering::SeqCst)
    }

    /// A send that leaves a frame in the link's window tells the link of it where the runtime's
    /// links have a writer to hear it, and tells no one where they have none; a build whose senders
    /// may pace the window looks whether they do. Turned red by a session that tells a link of a
    /// runtime that says `false` for `SessionRuntime::LINKS_HEAR_STAGED`, or tells none.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_frame_left_open_is_told_to_a_link_that_hears_it_alone() {
        let paces = cfg!(all(feature = "paced-window", target_has_atomic = "ptr"));
        assert_eq!(
            (staged_told::<true>(), staged_told::<false>()),
            (1, usize::from(paces))
        );
    }

    /// Only a control message that left, in a build whose conduits lie apart, is marked as standing
    /// ahead of the other conduits' sends. Turned red by a mark for a message that stayed, or for
    /// one of another conduit.
    #[cfg(feature = "transport-batching")]
    #[test]
    fn a_control_message_left_open_is_marked_and_no_other() {
        type Actions = SessionLinkActions<PlainRuntime, StillClock>;
        assert_eq!(
            [
                Actions::marks_control(true, Priority::Control),
                Actions::marks_control(false, Priority::Control),
                Actions::marks_control(true, Priority::DEFAULT),
            ],
            [cfg!(feature = "transport-qos"), false, false]
        );
    }

    /// A session asks as one that waits until its owner names another way, and naming one answers
    /// the way named before. Turned red by a session made with another way, or a setter that
    /// answers the way it was given.
    #[test]
    fn a_session_waits_until_its_owner_names_another_way() {
        let link = RoomLink::new(true);
        let actions = session(&link);
        assert_eq!(actions.room_ask(), RoomAsk::Waits);
        assert_eq!(actions.set_room_ask(RoomAsk::Tries), RoomAsk::Waits);
        assert_eq!(actions.set_room_ask(RoomAsk::Spent), RoomAsk::Tries);
        assert_eq!(actions.room_ask(), RoomAsk::Spent);
    }

    /// A blocking sender's wait for its link's room, asked ahead of its send
    /// (`SessionLinkActions::wait_for_wire_room`), settles nothing: a link with none answers that
    /// the wait was spent, and the send then made as one whose wait was spent settles the expiry,
    /// which closes the session. Once that close is ordered the wait asks the link nothing. Neither
    /// writes a byte. CONTROL: a link with room is sent to, and closes nothing. Turned red by a wait
    /// that answers room on a full link, or by an expiry the wait settles as well.
    #[cfg(feature = "declare-keyexpr")]
    #[test]
    fn a_wait_for_room_ahead_of_a_send_leaves_its_expiry_to_the_spent_send() {
        let roomy = session(&RoomLink::new(true));
        assert!(
            roomy.wait_for_wire_room(Priority::DEFAULT),
            "CONTROL: a link with room is sent to"
        );
        assert!(!roomy.congestion_close_ordered(), "CONTROL");

        let link = RoomLink::new(false);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let mut params = params();
        params.tx_queue.expiry_keeps_session = false;
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert!(
            !actions.wait_for_wire_room(Priority::DEFAULT),
            "the wait was spent"
        );
        assert!(
            !actions.congestion_close_ordered(),
            "the wait settles nothing"
        );
        actions.set_room_ask(RoomAsk::Spent);
        actions
            .send_declare_keyexpr(1, "home/k")
            .expect("a session that closes tells its sender nothing");
        assert!(
            actions.congestion_close_ordered(),
            "the send whose wait was spent settles the expiry"
        );
        let asked = link.asked();
        assert!(!asked.is_empty(), "CONTROL: the link was asked for room");
        assert!(
            actions.wait_for_wire_room(Priority::DEFAULT),
            "a send behind an ordered close answers for itself"
        );
        assert_eq!(link.asked(), asked, "and its wait asks the link nothing");
        assert!(link.sent().is_empty(), "nothing was written");
    }

    /// A session whose sends end in their call asks as one that waits, whatever way its owner
    /// names: a put its link has no room for waits its whole wait there and is answered as that
    /// wait's drop, and none is handed back to a sender that never comes back. Turned red by
    /// `room_ask` or `set_room_ask` reading the way named past
    /// `SessionRuntime::SENDS_END_IN_CALL`.
    #[test]
    fn a_session_whose_sends_end_in_their_call_waits_whatever_way_is_named() {
        for named in [RoomAsk::Tries, RoomAsk::Spent] {
            let link = RoomLink::new(false);
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime<true>, StillClock>::new_generic(
                sink,
                params(),
                StillClock,
            )
            .expect("the heap has room");
            actions.enter_established();
            assert_eq!(actions.set_room_ask(named), RoomAsk::Waits);
            assert_eq!(
                actions.room_ask(),
                RoomAsk::Waits,
                "{named:?} names nothing"
            );
            assert_eq!(
                actions.send_plain_put_qos(key(), &[0x5a; 8], None, SEND),
                Some(Ok(())),
                "the put is a drop past its wait ({named:?})"
            );
            assert_eq!(link.asked(), [drop_wait_us()], "its whole wait ({named:?})");
            assert!(
                !actions.take_room_refused(),
                "nothing is handed back ({named:?})"
            );
        }
    }

    /// The KeepAlive a tick owes waits for no room in a session whose sends end in their call: its
    /// link is asked for no wait, one with none leaves it owed and unwritten, and the first turn with
    /// room sends it. CONTROL: a KeepAlive its program asks for asks the link nothing, its write
    /// waiting for the room. Turned red by an owed KeepAlive written with no question
    /// (`SessionLinkActions::write_keep_alive` not reading `waits`).
    #[cfg(feature = "transport-keepalive")]
    #[test]
    fn an_owed_keep_alive_waits_for_no_room_where_sends_end_in_their_call() {
        use crate::lease::KeepAliveCheckOutcome as K;
        let link = RoomLink::new(false);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions = SessionLinkActions::<PlainRuntime<true>, StillClock>::new_generic(
            sink,
            params(),
            StillClock,
        )
        .expect("the heap has room");
        actions.enter_established();
        actions.link.arm_keepalive();
        let check = |now_ms| crate::drive::check_keepalive_deadline(&*actions, now_ms);
        for now_ms in [0, 1] {
            assert_eq!(check(now_ms), K::WithinInterval, "no room at {now_ms}");
            assert!(actions.owes_keep_alive(), "owed at {now_ms}");
        }
        assert_eq!(link.asked(), [0, 0], "each turn asked for no wait");
        assert!(link.sent().is_empty(), "nothing was written");
        link.free();
        assert_eq!(check(2), K::Emitted, "the turn with room pays it");
        assert_eq!(link.sent().len(), 1);
        assert!(!actions.owes_keep_alive());
        let asked = link.asked();
        let sent = actions.send_keep_alive(&mut crate::driver_loop::Unread);
        assert_eq!(sent, Ok(()), "CONTROL");
        assert_eq!(
            link.asked(),
            asked,
            "CONTROL: the program's own asks nothing"
        );
    }

    /// A session whose sends end in their call, expiring as `keeps` says
    /// (`tx-expiry-keeps-session`), whose queue answers a drop as `held_drop` says (`WaitThenTell` is
    /// pico's) and sends an answer as a message that may not be dropped, over a link whose stream
    /// takes nothing.
    fn untaken(
        keeps: bool,
        held_drop: HeldDrop,
    ) -> (
        Arc<RoomLink>,
        Arc<SessionLinkActions<PlainRuntime<true>, StillClock>>,
    ) {
        let link = RoomLink::new(true);
        let mut params = params();
        params.tx_queue.expiry_keeps_session = keeps;
        params.tx_queue.held_drop = held_drop;
        params.tx_queue.answers_block = true;
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions = SessionLinkActions::<PlainRuntime<true>, StillClock>::new_generic(
            sink, params, StillClock,
        )
        .expect("the heap has room");
        actions.enter_established();
        link.untaken.store(true, Ordering::SeqCst);
        (link, actions)
    }

    /// A put that may be dropped, whose frame its link's stream took no byte of for the link's whole
    /// wait, is a drop and no expiry: under either expiry policy no close is ordered, one drop is
    /// counted, its sender is told where the queue tells one, and the next put leaves on the number
    /// after it. CONTROL: the put was handed over. Turned red by such a put settled as a blocking
    /// one's expiry (`SessionLinkActions::settle_lost`), which closes the session or answers
    /// `Expired`.
    #[test]
    fn a_droppable_put_its_stream_took_nothing_of_is_dropped_and_closes_nothing() {
        for keeps in [true, false] {
            for (held_drop, dropped) in [
                (HeldDrop::WaitForRoom, Ok(())),
                (HeldDrop::WaitThenTell, Err(SendWireError::HeldConduit)),
            ] {
                let (link, actions) = untaken(keeps, held_drop);
                let put = || actions.send_plain_put_qos(key(), &[0x5a; 8], None, SEND);
                assert_eq!(put(), Some(dropped), "keeps: {keeps}, {held_drop:?}");
                assert_eq!(link.let_go.load(Ordering::SeqCst), 1, "CONTROL");
                assert!(!actions.congestion_close_ordered(), "keeps: {keeps}");
                assert!(!actions.take_room_refused(), "nothing is handed back");
                #[cfg(feature = "transport-stats")]
                assert_eq!(actions.stats_report().tx.n_dropped, 1, "{held_drop:?}");
                link.untaken.store(false, Ordering::SeqCst);
                assert_eq!(put(), Some(Ok(())));
                let sent = link.sent();
                assert_eq!(sent.len(), 1, "the put behind it left");
                // The second byte of a frame is its SN while it is below 128.
                assert_eq!(sent[0][1], 1, "on the number after the dropped frame's");
            }
        }
    }

    /// A blocking put whose frame its link's stream took no byte of for the link's whole wait costs
    /// what one its link had no room for costs, as the expiry policy says. Kept, the message is dropped and
    /// its sender told, no close is ordered, and the next put leaves; its number is the one after
    /// the dropped frame's, which is spent as zenoh-pico's is. Not kept, a close for congestion is
    /// ordered. CONTROL: the put was handed over. Turned red by a put answered sent under the
    /// policy that tells its sender, by a close it did not ask for, or by a number used twice.
    #[cfg(feature = "pubsub-qos")]
    #[test]
    fn a_put_its_stream_took_nothing_of_is_settled_by_the_expiry_policy() {
        let block = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        for keeps in [true, false] {
            let (link, actions) = untaken(keeps, HeldDrop::WaitThenTell);
            let put = || actions.send_plain_put_qos(key(), &[0x5a; 8], Some(block), SEND);
            let answer = put();
            assert_eq!(link.let_go.load(Ordering::SeqCst), 1, "CONTROL");
            assert_eq!(actions.congestion_close_ordered(), !keeps);
            if !keeps {
                continue;
            }
            assert_eq!(answer, Some(Err(SendWireError::Expired)));
            link.untaken.store(false, Ordering::SeqCst);
            assert_eq!(put(), Some(Ok(())));
            let sent = link.sent();
            assert_eq!(sent.len(), 1, "the put behind it left");
            // The second byte of a frame is its SN while it is below 128.
            assert_eq!(sent[0][1], 1, "on the number after the dropped frame's");
        }
    }

    /// A reply whose frame its link's stream took no byte of is named as gone nowhere, so its
    /// queryable is told, and is not counted as one the session could not write, nor answered by an
    /// Err in its place; the next one goes. CONTROL: the reply was handed over. Turned red by a reply
    /// its link let go of named as sent, which lets a get end as answered without it.
    #[cfg(all(
        feature = "codec-response",
        feature = "storage-profile",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_reply_its_stream_took_nothing_of_is_named_as_gone_nowhere() {
        use crate::session_actions::SentReply;
        let (link, actions) = untaken(true, HeldDrop::WaitThenTell);
        let reply =
            || actions.send_reply_or_err(&super::staged_replies::staged("demo/asked", None));
        assert_eq!(reply(), Err(crate::query_sink::ReplyError::NoRoom));
        assert_eq!(link.let_go.load(Ordering::SeqCst), 1, "CONTROL");
        assert_eq!(actions.unwritable_replies(), 0);
        link.untaken.store(false, Ordering::SeqCst);
        assert_eq!(reply(), Ok(SentReply::Own));
        assert_eq!(link.sent().len(), 1);
    }

    /// Where a send may be left for its owner to make again, a reply its link's session does not
    /// take, the session not up, is named as gone nowhere, and one its link had no room for is
    /// named as the owner's to send again, which reads the refusal
    /// ([`SessionLinkActions::take_room_refused`]). CONTROL: a reply on a link with room is
    /// written. Turned red by a reply refused for another reason than room named as sent, which no
    /// one sends again.
    #[cfg(all(
        feature = "codec-response",
        feature = "storage-profile",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_reply_no_owner_comes_back_with_is_named_as_gone_nowhere() {
        use crate::session_actions::SentReply;
        let link = RoomLink::new(true);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        actions.set_room_ask(RoomAsk::Tries);
        let reply =
            || actions.send_reply_or_err(&super::staged_replies::staged("demo/asked", None));
        assert_eq!(reply(), Err(crate::query_sink::ReplyError::NoRoom));
        assert!(!actions.take_room_refused(), "not refused for room");
        actions.enter_established();
        assert_eq!(reply(), Ok(SentReply::Own), "CONTROL");
        assert_eq!(link.sent().len(), 1, "CONTROL");
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(reply(), Ok(SentReply::Own));
        assert!(actions.take_room_refused(), "the owner's to send again");
        assert_eq!(link.sent().len(), 1);
    }

    /// A reply dropped once its wait for room was spent is refused to its queryable where the
    /// session answers a put dropped so as sent: a blocking one whose expiry closes the session, and
    /// one that may be dropped. CONTROL: a put dropped on the same link is answered as sent. Turned
    /// red by a drop of a reply answered as sent.
    #[cfg(all(
        feature = "codec-response",
        feature = "storage-profile",
        feature = "transport-fragmentation",
        feature = "pubsub-qos",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_reply_dropped_past_its_wait_is_refused_whatever_the_expiry_costs() {
        use crate::qos::CongestionControl;
        for congestion in [CongestionControl::Block, CongestionControl::Drop] {
            let link = RoomLink::new(false);
            let actions = session_expiring(&link, false);
            assert_eq!(put(&actions, 8), Some(Ok(())), "CONTROL: a put dropped");
            let parts = crate::reply_stage::ReplyParts {
                qos: crate::sample::QosLevel::from_parts(Priority::Data, congestion, false),
                ..super::staged_replies::staged("demo/asked", None)
            };
            assert_eq!(
                actions.send_reply_or_err(&parts),
                Err(crate::query_sink::ReplyError::NoRoom),
                "{congestion:?}"
            );
            assert!(link.sent().is_empty(), "nothing was written");
        }
    }

    /// A chain of fragments ends at the first its stream took nothing of: none behind it is handed
    /// to the link, as zenoh-pico's chain ends where its socket failed. CONTROL: the message is
    /// longer than a frame, which the same put on a link that takes it shows. Turned red by a chain
    /// that goes on behind a fragment its link let go.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_ends_at_the_fragment_its_stream_took_nothing_of() {
        let (link, actions) = untaken(true, HeldDrop::WaitThenTell);
        let put = || actions.send_plain_put_qos(key(), &[0x5a; 3000], None, SEND);
        assert_eq!(put(), Some(Err(SendWireError::HeldConduit)));
        assert_eq!(link.let_go.load(Ordering::SeqCst), 1);
        assert!(link.sent().is_empty());
        link.untaken.store(false, Ordering::SeqCst);
        assert_eq!(put(), Some(Ok(())));
        assert!(link.sent().len() > 1, "CONTROL");
    }

    /// A group's message whose frame its link let go for want of room is answered congested,
    /// waiting or sent at once, whatever the expiry policy, on a session whose sends end in their
    /// call: the place gives the frame up as one its link had no room for, which a group drops and
    /// never closes for, and the message is its sender's to count, once, not one the link lost.
    /// Its room is asked with a wait, as every send of such a session asks it. CONTROL: the frame
    /// was handed over, and the next message leaves on the number after it. Turned red by a
    /// group's message answered pushed, by a close ordered for it, by the message counted lost on
    /// the link as well, by its frame counted dropped beside the message, by a group's send counted
    /// as a unicast one, or by one sent at once that asks with no wait.
    #[cfg(feature = "session-multicast")]
    #[test]
    fn a_groups_message_its_link_let_go_for_room_is_congested_and_closes_nothing() {
        use crate::transport_tx::{Conduit, Outbound, OutboundMessage};
        use crate::tx_deadline::PushOutcome;
        let outbound = Outbound {
            conduit: Conduit {
                priority: Priority::DEFAULT,
                reliable: true,
                rides: crate::send_place::Rides::Alone,
            },
            qos: crate::sample::QosLevel::from_parts(
                Priority::DEFAULT,
                crate::qos::CongestionControl::Block,
                false,
            ),
            size: crate::transport_tx::size_hint(|| 2),
        };
        let body = |out: &mut crate::tx_buf::Layout<'_>| {
            out.bytes(&[0xAA, 0xBB]);
            Ok::<(), sce_forge_runtime::codec::CodecError>(())
        };
        let message = OutboundMessage::new(
            outbound,
            crate::stats::NetworkStatsClass::unread(),
            crate::tx_buf::WireWriter::new(&body),
        );
        for keeps in [true, false] {
            for at_once in [false, true] {
                let (link, actions) = untaken(keeps, HeldDrop::WaitThenTell);
                assert_eq!(
                    actions.send_message(&message, at_once),
                    PushOutcome::Congested,
                    "keeps: {keeps}, at once: {at_once}"
                );
                assert_eq!(link.let_go.load(Ordering::SeqCst), 1, "CONTROL");
                // Asked as every send of the session asks, with a wait, sent at once or not, as
                // zenoh-pico's group send waits in its socket's write
                // (`vendor/zenoh-pico/src/link/link.c` @
                // `size_t wb = link->_write_f(link, bs.start, n, socket);`).
                let asked = link.asked();
                assert!(
                    !asked.is_empty() && asked.iter().all(|wait| *wait > 0),
                    "asked with a wait (keeps: {keeps}, at once: {at_once}): {asked:?}"
                );
                assert!(
                    !actions.congestion_close_ordered(),
                    "no close (keeps: {keeps}, at once: {at_once})"
                );
                #[cfg(feature = "link-loss-count")]
                assert_eq!(
                    actions.link_messages_lost_at(0),
                    Some(0),
                    "the message is its sender's to count (keeps: {keeps}, at once: {at_once})"
                );
                // Counted once, as the drop of a message that found no room; one sent at once is
                // its sender's to count.
                #[cfg(feature = "transport-stats")]
                assert_eq!(
                    actions.stats_report().tx.n_dropped,
                    usize::from(!at_once),
                    "keeps: {keeps}, at once: {at_once}"
                );
                link.untaken.store(false, Ordering::SeqCst);
                assert_eq!(actions.send_message(&message, at_once), PushOutcome::Pushed);
                let sent = link.sent();
                assert_eq!(sent.len(), 1, "the message behind it left");
                // The second byte of a frame is its SN while it is below 128.
                assert_eq!(sent[0][1], 1, "on the number after the dropped frame's");
            }
        }
    }

    /// On a session that tries, a put its link has no room for is refused as `NoRoom` after one
    /// ask with no wait: nothing left, no sequence number was taken (the put sent once the link
    /// has room carries the first), and no close was ordered; the refusal is the owner's to read,
    /// once. Turned red by a `Fresh` send that does not read the session's way (an ask with the
    /// put's own wait, and a drop answered `Ok`), by the probe's `Dispatched::NoRoom` answered
    /// as a send that left, or by a refusal `take_room_refused` does not report or forget.
    #[test]
    fn a_put_on_a_session_that_tries_is_refused_for_want_of_room_and_takes_nothing() {
        let link = RoomLink::new(false);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert!(!actions.take_room_refused(), "CONTROL: nothing refused yet");
        assert_eq!(put(&actions, 8), Some(Err(SendWireError::NoRoom)));
        assert!(
            actions.take_room_refused(),
            "the refusal is the owner's to read"
        );
        assert!(!actions.take_room_refused(), "once");
        assert_eq!(link.asked(), [0], "one ask, with no wait");
        assert!(link.sent().is_empty(), "nothing left");
        assert!(!actions.congestion_close_ordered(), "and nothing closed");
        link.free();
        assert_eq!(put(&actions, 8), Some(Ok(())));
        assert_eq!(link.asked(), [0], "the send again asks with no wait too");
        let sent = link.sent();
        assert_eq!(sent.len(), 1, "the put left once there was room");
        // The second byte of a frame is its SN while it is below 128.
        assert_eq!(sent[0][1], 0, "on the number the refused put did not take");
    }

    /// On a session whose owner spent the put's wait, a put its link has no room for asks with no
    /// wait and is the congestion drop a put that waited is: answered `Ok`, nothing left. The
    /// CONTROL is the same put on a session that waits, which asks with its whole wait and ends
    /// the same way. Turned red by a spent send answered as a refusal (the way read as one that
    /// tries), or one that waits.
    #[test]
    fn a_put_whose_wait_was_spent_is_dropped_after_an_ask_with_no_wait() {
        let link = RoomLink::new(false);
        let actions = session(&link);
        assert_eq!(put(&actions, 8), Some(Ok(())), "CONTROL: a drop");
        assert_eq!(
            link.asked(),
            [drop_wait_us()],
            "CONTROL: after its whole wait"
        );
        link.asked.lock().expect("the asks").clear();
        actions.set_room_ask(RoomAsk::Spent);
        assert_eq!(put(&actions, 8), Some(Ok(())), "a drop");
        assert_eq!(link.asked(), [0], "after one ask with no wait");
        assert!(link.sent().is_empty(), "nothing left");
        assert!(
            !actions.take_room_refused(),
            "a drop is no refusal to send again"
        );
    }

    /// A droppable put its link has no room for is told to its caller where the session's queue
    /// tells a drop (`HeldDrop::tells`) and answered `Ok` where it does not, after its whole wait
    /// and, its wait spent, at once: nothing left, nothing closed, and one drop counted either way.
    /// Turned red by a drop for want of room answered `Ok` under every queue.
    #[cfg(feature = "storage-profile")]
    #[test]
    fn a_put_dropped_for_want_of_room_is_told_where_its_queue_tells() {
        let told = Err(SendWireError::HeldConduit);
        for (held_drop, answer) in [
            (HeldDrop::WaitForRoom, Ok(())),
            (HeldDrop::WaitThenTell, told),
            (HeldDrop::DropAtOnce, told),
        ] {
            for ask in [RoomAsk::Waits, RoomAsk::Spent] {
                let link = RoomLink::new(false);
                let mut params = params();
                params.tx_queue.held_drop = held_drop;
                let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
                let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                    sink, params, StillClock,
                )
                .expect("the heap has room");
                actions.enter_established();
                actions.set_room_ask(ask);
                assert_eq!(put(&actions, 8), Some(answer), "{held_drop:?}");
                assert!(link.sent().is_empty(), "nothing left");
                assert!(!actions.congestion_close_ordered(), "nothing closed");
                #[cfg(feature = "transport-stats")]
                assert_eq!(actions.stats_report().tx.n_dropped, 1, "{held_drop:?}");
            }
        }
    }

    /// A reply and a Final their link has no room for, on a session that waits, each written with the
    /// default QoS, which names the congestion control that drops: a queue that sends it by that QoS
    /// (zenoh's) waits for room as a droppable message does (CONTROL), and one that sends every answer
    /// as one that may not be dropped (`TxQueueConf::answers_block`, pico's) as a blocking put does,
    /// so its answer is never the congestion drop of a message that may be dropped. With room, the
    /// two queues write the same bytes: the class an answer is sent in is not written. Turned red by
    /// an answer sent in the class of the QoS it carries under pico's queue, or by that class written
    /// into it.
    #[cfg(all(
        feature = "codec-response",
        feature = "storage-profile",
        feature = "codec-response-final",
        feature = "pubsub-qos",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn an_answer_of_picos_queue_waits_for_room_as_a_blocking_message() {
        use crate::response_sink::ResponseSink;
        type Answer = fn(&dyn ResponseSink);
        let reply: Answer = |sink| {
            sink.send_reply_parts(&super::staged_replies::staged("demo/asked", None));
        };
        let last: Answer = |sink| {
            sink.send_response_final(7, crate::sample::QosLevel::DEFAULT);
        };
        let qos = crate::sample::QosLevel::DEFAULT;
        let blocking = {
            let link = RoomLink::new(false);
            let actions = session(&link);
            let block = qos.with_congestion(crate::qos::CongestionControl::Block);
            let _ = actions.send_plain_put_qos(key(), &[0x5a; 8], Some(block), SEND);
            link.asked()
        };
        assert!(
            !blocking.is_empty() && blocking != [drop_wait_us()],
            "CONTROL: a blocking put waits otherwise than a droppable one: {blocking:?}"
        );
        // An answer of a session over `link` whose queue sends every answer blocking when `blocks`.
        let send = |link: &Arc<RoomLink>, blocks: bool, answer: Answer| {
            let mut params = params();
            params.tx_queue.answers_block = blocks;
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink, params, StillClock,
            )
            .expect("the heap has room");
            actions.enter_established();
            answer(&*actions);
        };
        for (named, answer) in [("reply", reply), ("Final", last)] {
            for (blocks, waited) in [
                (false, alloc::vec![drop_wait_us()]),
                (true, blocking.clone()),
            ] {
                let link = RoomLink::new(false);
                send(&link, blocks, answer);
                assert_eq!(
                    link.asked(),
                    waited,
                    "the wait of the {named} (blocks: {blocks})"
                );
                assert!(link.sent().is_empty(), "nothing left (blocks: {blocks})");
            }
            let written = [false, true].map(|blocks| {
                let link = RoomLink::new(true);
                send(&link, blocks, answer);
                link.sent()
            });
            assert_eq!(written[0].len(), 1, "the {named} left once there was room");
            assert_eq!(written[0], written[1], "the same bytes from both queues");
        }
    }

    /// A token's answer to an Interest that its link has no room for, on a session that waits, waits
    /// and ends as the `Final` after it does, in either form of a Declare: both leave in the class
    /// that is never a congestion drop, so a token is not dropped with its sender told it left
    /// while the `Final` tells the peer it was told every token. Upstream's router answers with one
    /// class for both (`zenoh/src/net/routing/hat/peer/interests.rs` @
    /// `ext_qos: declare::ext::QoSType::DECLARE,`). Turned red by a token's answer sent at another
    /// QoS than the declare one (`lent_control::WrittenDeclaration::qos`).
    #[cfg(feature = "liveliness-token")]
    #[test]
    fn a_tokens_answer_waits_for_room_as_its_final_does() {
        use crate::declare_reply_sink::{DeclareReplySink, ReplySent};
        use crate::policy::DeclareQosExt;
        use crate::policy_binding::PolicyValue;
        type Answer = fn(&dyn DeclareReplySink) -> ReplySent;
        let token: Answer = |sink| sink.send_declare_token_reply(3, "demo/t", 42);
        let last: Answer = |sink| sink.send_declare_final_reply(42);
        let mut read = 0usize;
        for form in [DeclareQosExt::Stamped, DeclareQosExt::Implied] {
            if !<DeclareQosExt as PolicyValue>::DOMAIN.contains(form) {
                continue;
            }
            let [token, last] = [token, last].map(|answer| {
                let mut params = params();
                params
                    .policy
                    .select_declare_qos_ext(form)
                    .expect("a form of the build");
                let link = RoomLink::new(false);
                let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
                let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                    sink, params, StillClock,
                )
                .expect("the heap has room");
                actions.enter_established();
                let sent = answer(&*actions);
                assert!(link.sent().is_empty(), "nothing left: {form:?}");
                (sent, link.asked())
            });
            assert_eq!(token, last, "{form:?}");
            assert_ne!(
                last.1,
                [drop_wait_us()],
                "CONTROL: the Final does not wait as a droppable message: {form:?}"
            );
            read += 1;
        }
        assert!(read > 0, "a form was read");
    }

    /// `SessionLinkActions::try_send_push_qos` on a session that tries answers a put its link has
    /// no room for as its own `Probed::NoRoom`, though its second send is the caller's own, which
    /// the session's way refuses. Turned red by the second send's `NoRoom` refusal handed to the
    /// caller as a failed send.
    #[test]
    fn a_try_of_a_put_on_a_session_that_tries_answers_no_room() {
        let link = RoomLink::new(false);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        let meta = crate::metadata::PushMetadata::default();
        let parts = super::super::PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(b"v"),
            meta: &meta,
        };
        assert_eq!(
            actions.try_send_push_qos(key(), parts, SEND),
            Some(Ok(super::super::Probed::NoRoom))
        );
        assert!(link.sent().is_empty(), "nothing left");
        assert!(
            link.asked().iter().all(|wait| *wait == 0),
            "no ask waited: {:?}",
            link.asked()
        );
    }

    /// A session whose owner holds its sends back answers a put, and a promise of room, as one its
    /// link has no room for, though it has: refused to a sender that tries, and settled as any
    /// spent wait to one whose wait is spent. The CONTROL is the same put once the sends are let
    /// go. Turned red by a put that passes the hold, or one refused as on a link that went.
    #[cfg(all(feature = "codec-linkstate", feature = "pubsub-qos"))]
    #[test]
    fn a_put_on_a_session_that_holds_its_sends_finds_no_room() {
        let block = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        let link = RoomLink::new(true);
        let actions = session_expiring(&link, true);
        let put = || actions.send_plain_put_qos(key(), b"v", Some(block), SEND);
        actions.set_room_ask(RoomAsk::Tries);
        actions.hold_sends(true);
        assert!(
            actions.sends_held() && actions.sends_open(),
            "held, not closed"
        );
        assert_eq!(put(), Some(Err(SendWireError::NoRoom)));
        assert!(actions.take_room_refused(), "the put is its sender's again");
        assert!(
            matches!(
                actions.try_reserve_wire_room(true, Priority::DEFAULT),
                Ok(None)
            ),
            "no room is promised"
        );
        assert!(
            matches!(
                actions.try_reserve_wire_frames(true, Priority::DEFAULT, 2),
                Ok(None)
            ),
            "nor a chain's"
        );
        actions.set_room_ask(RoomAsk::Spent);
        assert_eq!(put(), Some(Err(SendWireError::Expired)), "its expiry");
        let droppable = self::put(&actions, 1);
        assert_eq!(droppable, Some(Ok(())), "a put that may be dropped is");
        assert!(link.sent().is_empty(), "nothing left");
        assert!(!actions.congestion_close_ordered(), "nor closed anything");
        actions.set_room_ask(RoomAsk::Tries);
        actions.hold_sends(false);
        assert_eq!(put(), Some(Ok(())), "CONTROL: let go");
        assert_eq!(link.sent().len(), 1);
    }

    /// A session that holds its chains back answers a put past one frame, and a promise of room for
    /// more than one, as one its link has no room for, though it has, and sends the put of one frame
    /// and the declaration past one: the end the owner owes stands behind the declarations. The
    /// CONTROL is the long put once let go of. Turned red by a put that passes the hold, by a hold of
    /// a frame's message, or by one of a declaration, whose end would never leave.
    #[cfg(all(wz_chain_hold, feature = "pubsub-qos", feature = "declare-keyexpr"))]
    #[test]
    fn a_session_that_holds_its_chains_sends_one_frame_and_its_declarations() {
        let block = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        let link = RoomLink::new(true);
        let actions = session_expiring(&link, true);
        actions.set_room_ask(RoomAsk::Tries);
        actions.set_chain_sender(7);
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let long = alloc::vec![0x5a; budget + 16];
        let put = |payload: &[u8]| actions.send_plain_put_qos(key(), payload, Some(block), SEND);
        assert!(!actions.hold_chains(true), "nothing let go of");
        assert!(actions.chains_held() && actions.sends_open(), "held, open");
        assert_eq!(put(&long), Some(Err(SendWireError::NoRoom)));
        assert!(actions.take_room_refused(), "the put is its sender's again");
        assert!(
            matches!(
                actions.try_reserve_wire_frames(true, Priority::DEFAULT, 2),
                Ok(None)
            ),
            "no chain's room is promised"
        );
        assert!(link.sent().is_empty(), "nothing left");
        assert_eq!(put(b"v"), Some(Ok(())));
        assert_eq!(link.sent().len(), 1, "one frame");
        let name = "k".repeat(budget + 16);
        assert_eq!(actions.send_declare_keyexpr(5, &name), Ok(()));
        let declared = link.sent().len();
        assert!(declared > 2, "a declaration of some frames: {declared}");
        assert!(actions.hold_chains(false), "let go of");
        assert!(!actions.hold_chains(false), "once");
        assert_eq!(put(&long), Some(Ok(())), "CONTROL: let go");
        assert!(link.sent().len() > declared + 1);
    }

    /// The block-first messages that wait at a link (`session_actions::first_waits`).
    #[cfg(all(
        wz_first_waits,
        feature = "pubsub-qos",
        feature = "transport-fragmentation"
    ))]
    mod firsts {
        use core::sync::atomic::AtomicU64;

        use super::super::HandClock;
        use super::*;
        use crate::link::SessionRuntime;
        use crate::qos::CongestionControl;

        type Actions = SessionLinkActions<PlainRuntime, HandClock>;

        /// An established session over `link` on a clock the test moves, whose queue settles an
        /// expired blocking message as `keeps` says ([`session_expiring`]).
        fn session(link: &Arc<RoomLink>, keeps: bool) -> (Arc<Actions>, Arc<AtomicU64>) {
            let mut params = params();
            params.tx_queue.expiry_keeps_session = keeps;
            params.tx_queue.held_drop = HeldDrop::WaitThenTell;
            let now_us = Arc::new(AtomicU64::new(1_000_000));
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let clock = HandClock(Arc::clone(&now_us));
            let actions = Actions::new_generic(sink, params, clock).expect("the heap has room");
            actions.enter_established();
            (actions, now_us)
        }

        fn put(
            actions: &Actions,
            payload: &[u8],
            congestion: CongestionControl,
        ) -> Result<(), SendWireError> {
            put_at(actions, payload, congestion, Priority::DEFAULT)
        }

        fn put_at(
            actions: &Actions,
            payload: &[u8],
            congestion: CongestionControl,
            priority: Priority,
        ) -> Result<(), SendWireError> {
            let qos = crate::sample::QosLevel::from_parts(priority, congestion, false);
            let send = super::super::super::SendAs { priority, ..SEND };
            actions
                .send_plain_put_qos(key(), payload, Some(qos), send)
                .expect("a plain put is sent")
        }

        const FIRST: CongestionControl = CongestionControl::BlockFirst;
        const DROP: CongestionControl = CongestionControl::Drop;

        /// A block-first put a link has no room for is answered sent and waits there, one a
        /// priority: the next of its priority waits `wait_before_drop` for that place and is
        /// dropped, one of another priority has a place of its own, and each that waited leaves
        /// once the link has room. Turned red by a place shared by two priorities, by a second put
        /// that waits as a blocking one does, or by one that is kept too.
        #[test]
        fn one_block_first_message_waits_a_priority_and_the_next_is_dropped_past_its_wait() {
            let link = RoomLink::new(false);
            let (actions, _) = session(&link, false);
            assert!(!actions.firsts_wait(), "CONTROL: none waits");
            assert_eq!(put(&actions, b"first", FIRST), Ok(()));
            assert!(actions.firsts_wait());
            assert!(
                link.asked().iter().all(|wait| *wait == 0),
                "its caller waits for nothing"
            );
            assert_eq!(
                put(&actions, b"second", FIRST),
                Err(SendWireError::HeldConduit),
                "dropped, as this queue tells of a drop"
            );
            let waited: u64 = link.asked().iter().sum();
            let drop_wait = actions.params.tx_queue.wait_before_drop_us;
            assert_eq!(
                waited,
                drop_wait * u64::from(<PlainRuntime as SessionRuntime>::LINKS_WAIT_FOR_ROOM)
            );
            let other = put_at(&actions, b"third", FIRST, Priority::Background);
            assert_eq!(other, Ok(()), "another priority's place is free");
            assert!(link.sent().is_empty(), "nothing left yet");
            link.free();
            actions.send_waiting_firsts();
            let names: [&[u8]; 3] = [b"first", b"second", b"third"];
            assert_eq!(
                link.carried(&names),
                [names[0], names[2]],
                "the urgent one first"
            );
            assert!(!actions.firsts_wait());
            assert_eq!(
                put(&actions, b"second", FIRST),
                Ok(()),
                "its place is free again"
            );
            assert_eq!(link.sent().len(), 3);
            assert!(!actions.take_congestion_close());
        }

        /// A put that may not wait is told of the place another block-first put has as it is of a
        /// link with no room, and one that came back with its wait spent is dropped. Turned red by
        /// a probe that is dropped at once, or by a spent put told to come back.
        #[test]
        fn a_block_first_put_tried_behind_another_is_told_no_room_and_dropped_once_spent() {
            let link = RoomLink::new(false);
            let (actions, _) = session(&link, false);
            actions.set_room_ask(RoomAsk::Tries);
            assert_eq!(put(&actions, b"first", FIRST), Ok(()), "the place was free");
            assert_eq!(put(&actions, b"second", FIRST), Err(SendWireError::NoRoom));
            actions.set_room_ask(RoomAsk::Spent);
            assert_eq!(
                put(&actions, b"second", FIRST),
                Err(SendWireError::HeldConduit)
            );
            assert!(
                link.asked().iter().all(|wait| *wait == 0),
                "{:?}",
                link.asked()
            );
        }

        /// A block-first message that waits and the puts beside it take turns at the link's room:
        /// the first put goes ahead of it, and the one after is made behind it. Turned red by a
        /// sender that takes each room the link makes, or by a waiting message that does.
        #[test]
        fn a_waiting_first_and_the_puts_beside_it_take_turns() {
            let link = RoomLink::new(false);
            let (actions, _) = session(&link, false);
            assert_eq!(put(&actions, b"first", FIRST), Ok(()));
            let names: [&[u8]; 3] = [b"first", b"beside", b"behind"];
            link.free_one();
            assert_eq!(put(&actions, b"beside", DROP), Ok(()));
            assert_eq!(link.carried(&names), [names[1]], "the put went ahead");
            assert!(actions.firsts_wait());
            link.free_one();
            assert_eq!(
                put(&actions, b"behind", DROP),
                Err(SendWireError::HeldConduit),
                "the room is the passed-over message's"
            );
            assert_eq!(link.carried(&names), [names[1], names[0]]);
            assert!(!actions.firsts_wait());
        }

        /// A block-first message whose `wait_before_close` is spent is settled as a blocking one
        /// past its wait: the session is asked to close, or keeps on where its queue says so. No
        /// earlier offer settles it. Turned red by a message that waits on for good, or by one
        /// given up before its wait is over.
        #[test]
        fn a_first_that_waited_out_its_wait_is_settled_as_a_blocking_message() {
            for keeps in [false, true] {
                let link = RoomLink::new(false);
                let (actions, now_us) = session(&link, keeps);
                assert_eq!(put(&actions, b"first", FIRST), Ok(()));
                let wait_us = actions.params.tx_queue.wait_before_close_us;
                now_us.fetch_add(wait_us - 1_000, Ordering::SeqCst);
                actions.send_waiting_firsts();
                assert!(
                    actions.firsts_wait(),
                    "keeps {keeps}: a millisecond is left"
                );
                assert!(!actions.take_congestion_close());
                now_us.fetch_add(1_000, Ordering::SeqCst);
                actions.send_waiting_firsts();
                assert!(!actions.firsts_wait(), "keeps {keeps}: its place is free");
                assert_eq!(actions.take_congestion_close(), !keeps);
                assert!(link.sent().is_empty());
            }
        }

        /// A block-first message longer than a frame keeps its chain under the name of its own
        /// place: its first fragment leaves with the room there is, no other sender goes on with
        /// it, and the rest follows as room comes. Turned red by a chain kept under the name of the
        /// session's sender, whose next put would find it its own.
        #[test]
        fn a_block_first_chain_goes_on_from_its_place() {
            let link = RoomLink::first_only(false);
            let (actions, _) = session(&link, false);
            actions.set_chain_sender(7);
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let long = alloc::vec![0x5a; budget + 16];
            assert_eq!(put(&actions, &long, FIRST), Ok(()));
            assert_eq!(link.sent().len(), 1, "the first fragment alone");
            assert!(actions.firsts_wait() && !actions.keeps_chain_for(7));
            link.free();
            actions.send_waiting_firsts();
            assert_eq!(link.sent().len(), 2, "the rest of it");
            assert!(!actions.firsts_wait());
        }

        /// The messages that wait keep a lock of their own (`OwnLocked`): the thread that sends one
        /// leaves it there under its send's locks, and the link's read, which asks for the end of
        /// their wait, holds none of them. Turned red, at build, by the places taken off the list.
        #[test]
        fn the_messages_that_wait_keep_a_lock_of_their_own() {
            fn own_locked<T: crate::link::OwnLocked>() -> &'static str {
                core::any::type_name::<T>()
            }
            assert!(own_locked::<crate::session_actions::FirstWaits>().ends_with("FirstWaits"));
        }

        /// What waits for a transport's room goes with the transport: the next peer of a reopened
        /// session is sent none of it. Turned red by a message kept past the reopen.
        #[cfg(feature = "session-reconnect")]
        #[test]
        fn a_reopened_session_keeps_no_waiting_first() {
            let link = RoomLink::new(false);
            let (actions, _) = session(&link, false);
            assert_eq!(put(&actions, b"first", FIRST), Ok(()));
            actions.reset_for_reopen(actions.kernel_peer());
            assert!(!actions.firsts_wait());
            actions.enter_established();
            link.free();
            actions.send_waiting_firsts();
            assert!(link.sent().is_empty());
        }
    }

    /// A block-first put on a session that holds its sends goes to the runtime's hand-off as on any
    /// other, and what the hand-off pushes meets the hold itself: nothing leaves. Turned red by a
    /// hold that answers a block-first put as one that may not wait, or that lets its push pass.
    #[cfg(all(
        feature = "codec-linkstate",
        feature = "pubsub-qos",
        feature = "transport-fragmentation",
        not(feature = "tx-lend-only")
    ))]
    #[test]
    fn a_block_first_put_on_a_session_that_holds_its_sends_is_handed_off() {
        use super::locks;
        let first = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::BlockFirst,
            false,
        );
        let link = RoomLink::new(true);
        let actions = session_expiring(&link, true);
        let jobs = Arc::new(locks::Mutex::new(Vec::new()));
        let handed = Arc::clone(&jobs);
        actions.install_block_first_handoff(alloc::boxed::Box::new(move |job| {
            locks::take(&handed).push(job);
        }));
        for held in [true, false] {
            actions.hold_sends(held);
            let put = actions.send_plain_put_qos(key(), b"v", Some(first), SEND);
            assert_eq!(put, Some(Ok(())), "held {held}");
            let job = locks::take(&jobs).pop();
            actions.run_block_first_job(job.expect("the put was handed off"));
            assert_eq!(link.sent().len(), usize::from(!held), "held {held}");
        }
    }

    /// A chain that left in part before the sends were held goes on to its end, as its peer reads
    /// nothing else on its lane until it did. Turned red by a hold that stops it, behind which no
    /// list could leave either.
    #[cfg(all(
        feature = "codec-linkstate",
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn a_chain_begun_before_the_hold_goes_on() {
        let block = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        let link = RoomLink::first_only(false);
        let actions = session_expiring(&link, true);
        actions.set_room_ask(RoomAsk::Tries);
        actions.set_chain_sender(7);
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let payload = alloc::vec![0x5a; budget + 16];
        let put = || actions.send_plain_put_qos(key(), &payload, Some(block), SEND);
        assert_eq!(put(), Some(Err(SendWireError::NoRoom)));
        assert_eq!(link.sent().len(), 1, "the first fragment alone");
        actions.hold_sends(true);
        link.free();
        actions.set_chain_sender(8);
        assert_eq!(
            put(),
            Some(Err(SendWireError::NoRoom)),
            "CONTROL: another sender's is held"
        );
        actions.set_chain_sender(7);
        assert_eq!(put(), Some(Ok(())));
        assert_eq!(link.sent().len(), 2, "the rest of the chain");
    }

    /// What a sender that waits for room sends ahead of the message it names is told by its bytes,
    /// though it goes under that name: a chain of a declaration, and one of a reply held for the
    /// link, goes on with no other of the same length its sender comes back with, which is sent
    /// whole. Turned red by a declaration sent under the name as it stands
    /// (`SessionLinkActions::deadline_at`'s `control`), or a held reply so sent
    /// (`SessionLinkActions::send_written_reply`): the second then ends the first's chain.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos",
        feature = "codec-response",
        feature = "declare-keyexpr"
    ))]
    #[test]
    fn what_goes_ahead_under_a_senders_name_is_told_by_its_bytes() {
        let held = |actions: &SessionLinkActions<PlainRuntime, StillClock>, bytes: &[u8]| {
            let written = super::super::WrittenReply {
                len: bytes.len(),
                qos: crate::sample::QosLevel::DEFAULT,
                class: crate::stats::NetworkStatsClass::unread(),
            };
            let _ = actions.send_written_reply(&written, bytes);
        };
        let declared = |actions: &SessionLinkActions<PlainRuntime, StillClock>, bytes: &[u8]| {
            let key = core::str::from_utf8(bytes).expect("a key");
            let _ = actions.send_declare_keyexpr(5, key);
        };
        type Ahead<'a> = &'a dyn Fn(&SessionLinkActions<PlainRuntime, StillClock>, &[u8]);
        for (what, send) in [
            ("a reply", &held as Ahead<'_>),
            ("a declaration", &declared),
        ] {
            let link = RoomLink::first_only(false);
            let actions = session_expiring(&link, true);
            actions.set_room_ask(RoomAsk::Tries);
            actions.set_chain_sender(7);
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let len = budget + 16;
            send(&actions, &alloc::vec![b'a'; len]);
            assert!(actions.take_room_refused(), "{what} found no room");
            assert_eq!(link.sent().len(), 1, "{what}: the first fragment alone");
            assert!(actions.keeps_chain_for(7), "{what}: kept for its sender");
            link.free();
            send(&actions, &alloc::vec![b'b'; len]);
            let after: Vec<u8> = link.sent().into_iter().skip(1).flatten().collect();
            let whole = after.iter().filter(|byte| **byte == b'b').count();
            assert!(whole >= len, "{what}: {whole} bytes of {len} left");
            assert_eq!(actions.set_chain_sender(0), 7, "{what}: the name is back");
        }
    }

    /// A put tried on a link whose pool has a slot and whose stack has no room now is sent as the
    /// caller's own, which waits for that room. Turned red by the probe's want of room answered
    /// though a slot could be claimed, which leaves the put unsent.
    #[test]
    fn a_try_whose_link_has_a_slot_waits_for_the_stacks_room() {
        let mut link = RoomLink::new(false);
        Arc::get_mut(&mut link).expect("held once").frees_on_wait = true;
        let actions = session(&link);
        let meta = crate::metadata::PushMetadata::default();
        let parts = super::super::PushParts {
            kind: crate::sample::SampleKind::Put,
            value: crate::byte_run::RunRef::of(b"v"),
            meta: &meta,
        };
        assert_eq!(
            actions.try_send_push_qos(key(), parts, SEND),
            Some(Ok(super::super::Probed::Sent))
        );
        assert_eq!(link.sent().len(), 1, "it left");
        let asked = link.asked();
        assert_eq!(asked.first(), Some(&0), "tried first: {asked:?}");
        assert!(asked.iter().any(|wait| *wait > 0), "then waited: {asked:?}");
    }

    /// A chain a pass of a put meets is sent in the same call, as the caller's own send; the CONTROL
    /// is an offer of the same put, which begins none. Turned red by a pass that answers the chain,
    /// which its sender reads as a put that left.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_a_pass_meets_is_sent_in_its_call() {
        use super::super::{EgressAsk, Probed, PushAsk};
        let link = RoomLink::new(true);
        let actions = session(&link);
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let value = alloc::vec![7u8; budget.saturating_mul(4)];
        let meta = crate::metadata::PushMetadata::default();
        let sent = |how| {
            let parts = super::super::PushParts {
                kind: crate::sample::SampleKind::Put,
                value: crate::byte_run::RunRef::of(&value),
                meta: &meta,
            };
            actions.send_put(key(), parts, SEND, how)
        };
        let offered = sent(PushAsk::Offer(EgressAsk::Admission));
        assert_eq!(offered, Some(Ok(Probed::Chain)), "CONTROL: an offer");
        assert!(link.sent().is_empty(), "CONTROL: nothing left");
        assert_eq!(sent(PushAsk::Pass), Some(Ok(Probed::Sent)));
        assert!(link.sent().len() >= 4, "the chain: {}", link.sent().len());
    }

    /// A chain of fragments longer than its lane holds is sent on a session that tries as on one
    /// that waits: a send that may not wait cannot send one however much room the link has.
    /// Turned red by the probe's `Dispatched::Chain` answered as a send that left (nothing
    /// sent) or as a refusal.
    #[cfg(feature = "transport-fragmentation")]
    #[test]
    fn a_chain_on_a_session_that_tries_is_sent_waiting() {
        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        assert_eq!(put(&actions, budget.saturating_mul(4)), Some(Ok(())));
        assert!(
            link.sent().len() >= 4,
            "the chain left: {}",
            link.sent().len()
        );
        assert!(
            link.asked().iter().any(|wait| *wait > 0),
            "as a send that waits: {:?}",
            link.asked()
        );
    }

    /// A blocking put long enough to be a chain, on a session that tries and names no sender:
    /// every fragment's room is asked with no wait, so a link with no room for the fragment past
    /// its first, though room would come within the put's wait, cuts the chain there, with its
    /// stop fragment where the build has one; the put is refused as the probe's want of room
    /// (`NoRoom`), left to its owner, and nothing is closed: the owner's own wait bounds it, as a
    /// router closes a face whose held message outlived `wait_before_close`. The CONTROL is the
    /// same put sent once its owner spent the wait (`RoomAsk::Spent`): the cut is the message's
    /// expiry, which closes the transport where the session's queue closes as upstream's does,
    /// and where it keeps the session (zenoh-pico's) tells the sender `Expired` and closes
    /// nothing. Each expiry is named on the session, as the build's default is either. Turned red
    /// by a probe's chain that asks for its next fragment with a wait, or a probe's cut chain
    /// settled as an expiry. A put's own congestion control is read where its QoS is
    /// (`pubsub-qos`).
    #[cfg(all(feature = "transport-fragmentation", feature = "pubsub-qos"))]
    #[test]
    fn a_blocking_chain_a_probe_begins_is_cut_without_a_wait_and_left_to_its_owner() {
        let blocking = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        let stop = usize::from(cfg!(feature = "tx-fragment-credit"));
        for (keeps, ask) in [
            (false, RoomAsk::Tries),
            (false, RoomAsk::Spent),
            (true, RoomAsk::Spent),
        ] {
            let link = RoomLink::first_only(true);
            let actions = session_expiring(&link, keeps);
            actions.set_room_ask(ask);
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let sent = actions.send_plain_put_qos(
                key(),
                &alloc::vec![0x5a; budget + 16],
                Some(blocking),
                SEND,
            );
            let asked = link.asked();
            assert!(
                asked.len() > 1 && asked.iter().all(|wait| *wait == 0),
                "every room asked with no wait ({ask:?}): {asked:?}"
            );
            assert_eq!(
                link.sent().len(),
                1 + stop,
                "the first fragment, then its stop where the build has one ({ask:?})"
            );
            if ask == RoomAsk::Tries {
                assert_eq!(sent, Some(Err(SendWireError::NoRoom)));
                assert!(actions.take_room_refused(), "left to the owner");
                assert!(!actions.congestion_close_ordered(), "nothing closed");
            } else if keeps {
                assert_eq!(
                    sent,
                    Some(Err(SendWireError::Expired)),
                    "a kept expiry tells its sender"
                );
                assert!(
                    actions.take_room_refused(),
                    "a kept expiry is its sender's, whose link waits for room"
                );
                assert!(
                    !actions.congestion_close_ordered(),
                    "a kept expiry closes nothing"
                );
            } else {
                assert_eq!(sent, Some(Ok(())), "CONTROL");
                assert!(!actions.take_room_refused(), "CONTROL: not the owner's");
                assert!(
                    actions.congestion_close_ordered(),
                    "CONTROL: the spent wait's expiry closes the transport"
                );
            }
        }
    }

    /// A blocking put long enough to be a chain, on a session that tries and names its sender:
    /// the fragment past its first that finds no room has the chain kept for that sender, the
    /// put refused as the probe's want of room (`NoRoom`) with nothing closed, and another
    /// sender refused for room while it is kept. When the sender comes back the chain goes on:
    /// with room, its next fragment leaves at the number the first left it; past its wait with
    /// none, the chain is cut, the message's expiry, which closes the transport where the queue
    /// closes as upstream's does and tells the sender `Expired` where it keeps the session. The
    /// CONTROL is the same put with no sender named, cut at once (the test above).
    /// Turned red by a chain cut while its sender may still come back
    /// (`PushDeadline::keeps_chain`), a kept chain another sender writes behind, or a sender's
    /// return that begins the chain again.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn a_blocking_chain_of_a_named_sender_is_kept_until_it_comes_back() {
        let blocking = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        for (keeps, room_comes) in [(false, true), (false, false), (true, false)] {
            let link = RoomLink::first_only(false);
            let actions = session_expiring(&link, keeps);
            actions.set_room_ask(RoomAsk::Tries);
            assert_eq!(actions.set_chain_sender(7), 0, "a session names no sender");
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let payload = alloc::vec![0x5a; budget + 16];
            assert_eq!(
                actions.send_plain_put_qos(key(), &payload, Some(blocking), SEND),
                Some(Err(SendWireError::NoRoom)),
                "kept: the probe's want of room (room comes {room_comes})"
            );
            assert!(actions.take_room_refused(), "the put is its sender's again");
            assert_eq!(link.sent().len(), 1, "the first fragment alone");
            assert!(
                link.asked().iter().all(|wait| *wait == 0),
                "no ask waited: {:?}",
                link.asked()
            );
            assert!(!actions.congestion_close_ordered(), "nothing closed");

            assert_eq!(actions.set_chain_sender(8), 7);
            assert_eq!(
                put(&actions, 8),
                Some(Err(SendWireError::NoRoom)),
                "another sender is refused for room behind the kept chain"
            );
            assert_eq!(link.sent().len(), 1, "and writes nothing");
            actions.set_chain_sender(7);

            if room_comes {
                link.free();
                assert_eq!(
                    actions.send_plain_put_qos(key(), &payload, Some(blocking), SEND),
                    Some(Ok(()))
                );
                let sent = link.sent();
                assert_eq!(
                    sent.len(),
                    2,
                    "the rest of the chain, not a chain begun again"
                );
                // The second byte of a fragment is its SN while it is below 128.
                assert_eq!(sent[1][1], 1, "at the number the first fragment left it");
                assert!(!actions.congestion_close_ordered(), "nothing closed");
            } else {
                actions.set_room_ask(RoomAsk::Spent);
                let expiry = if keeps {
                    Err(SendWireError::Expired)
                } else {
                    Ok(())
                };
                assert_eq!(
                    actions.send_plain_put_qos(key(), &payload, Some(blocking), SEND),
                    Some(expiry),
                    "an expiry that closes the transport answers the put as sent, a kept one \
                     tells its sender"
                );
                let stop = usize::from(cfg!(feature = "tx-fragment-credit"));
                assert_eq!(
                    link.sent().len(),
                    1 + stop,
                    "nothing more of the chain, then its stop where the build has one"
                );
                assert_eq!(
                    actions.congestion_close_ordered(),
                    !keeps,
                    "the expiry closes the transport where the queue does not keep the session"
                );
            }
        }
    }

    /// A put that may be dropped, long enough to be a chain, on a session that tries, names its
    /// sender and drops nothing for room (`set_drops_for_room(false)`), is sent as a blocking one.
    /// The fragment past its first that finds no room has the chain kept for that sender and the
    /// put refused for want of room with nothing closed, as any named sender's chain is kept. The
    /// same put once there is room goes on with the chain at the number the first fragment left
    /// it; the same put back with its wait spent and still no room is an expiry, which closes the
    /// transport where the queue closes and tells the sender `Expired` where it keeps the session.
    /// The CONTROL is the spent return on a session that drops for room, as one starts:
    /// the chain is cut there as a drop, answered sent, and nothing is closed. Turned red by a
    /// dispatch that reads the message's own droppability past the session's word, which makes
    /// the blocking return a drop that closes nothing.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn a_droppable_chain_of_a_session_that_drops_nothing_is_kept_for_its_sender() {
        let droppable = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Drop,
            false,
        );
        let stop = usize::from(cfg!(feature = "tx-fragment-credit"));
        for (keeps, drops, room_comes) in [
            (false, false, true),
            (false, false, false),
            (true, false, false),
            (false, true, false),
        ] {
            let link = RoomLink::first_only(false);
            let actions = session_expiring(&link, keeps);
            actions.set_room_ask(RoomAsk::Tries);
            actions.set_chain_sender(7);
            assert!(
                actions.set_drops_for_room(drops),
                "a session drops for room"
            );
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let payload = alloc::vec![0x5a; budget + 16];
            assert_eq!(
                actions.send_plain_put_qos(key(), &payload, Some(droppable), SEND),
                Some(Err(SendWireError::NoRoom)),
                "kept: the probe's want of room"
            );
            assert!(actions.take_room_refused(), "the put is its sender's again");
            assert_eq!(link.sent().len(), 1, "the first fragment alone");
            assert!(!actions.congestion_close_ordered(), "nothing closed");

            if room_comes {
                link.free();
                assert_eq!(
                    actions.send_plain_put_qos(key(), &payload, Some(droppable), SEND),
                    Some(Ok(()))
                );
                let sent = link.sent();
                assert_eq!(
                    sent.len(),
                    2,
                    "the rest of the chain, not a chain begun again"
                );
                // The second byte of a fragment is its SN while it is below 128.
                assert_eq!(sent[1][1], 1, "at the number the first fragment left it");
                assert!(!actions.congestion_close_ordered(), "nothing closed");
            } else {
                actions.set_room_ask(RoomAsk::Spent);
                let answer = if keeps && !drops {
                    Err(SendWireError::Expired)
                } else {
                    Ok(())
                };
                assert_eq!(
                    actions.send_plain_put_qos(key(), &payload, Some(droppable), SEND),
                    Some(answer),
                    "a spent wait answers the put as sent, a closing expiry or a drop alike, and \
                     tells the sender of a kept expiry"
                );
                assert_eq!(
                    link.sent().len(),
                    1 + stop,
                    "nothing more of the chain, then its stop where the build has one"
                );
                assert_eq!(
                    actions.congestion_close_ordered(),
                    !drops && !keeps,
                    "a session that drops nothing closes at the expiry its queue does not keep; \
                     CONTROL: one that drops for room cuts the chain and closes nothing"
                );
            }
        }
    }

    /// A put long enough to be a chain, on a session that tries, names its sender and drops
    /// nothing for room, whose link has no room for its first fragment, is refused for want of
    /// room with nothing of it sent and nothing kept, BLOCK and DROP alike: zenoh-pico refuses a
    /// message before its first fragment and never after it
    /// (`vendor/zenoh-pico/src/transport/common/tx.c` @ `_Z_INFO("Dropping zenoh message because of congestion control");`).
    /// The same put once there is room is a chain from its first fragment, at the first number.
    /// The chain begun and cut past its first fragment is the case above. Turned red by a refused
    /// chain that left a fragment, or one that took a number it did not send.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn a_chain_with_no_room_for_its_first_fragment_is_refused_whole() {
        for congestion in [
            crate::qos::CongestionControl::Block,
            crate::qos::CongestionControl::Drop,
        ] {
            let qos = crate::sample::QosLevel::from_parts(Priority::DEFAULT, congestion, false);
            let link = RoomLink::new(false);
            let actions = session(&link);
            actions.set_room_ask(RoomAsk::Tries);
            actions.set_chain_sender(7);
            actions.set_drops_for_room(false);
            let (budget, _) = actions
                .negotiated_tx_limits_for(Reliability::Reliable)
                .expect("the limits are settled at establishment");
            let payload = alloc::vec![0x5a; budget + 16];
            assert_eq!(
                actions.send_plain_put_qos(key(), &payload, Some(qos), SEND),
                Some(Err(SendWireError::NoRoom)),
                "refused for want of room ({congestion:?})"
            );
            assert!(actions.take_room_refused(), "the put is its sender's again");
            assert!(
                link.sent().is_empty(),
                "nothing of it sent ({congestion:?})"
            );
            assert!(!actions.congestion_close_ordered(), "nothing closed");
            link.free();
            assert_eq!(
                actions.send_plain_put_qos(key(), &payload, Some(qos), SEND),
                Some(Ok(()))
            );
            let sent = link.sent();
            assert_eq!(sent.len(), 2, "the whole chain ({congestion:?})");
            // The second byte of a fragment is its SN while it is below 128.
            assert_eq!(
                sent[0][1], 0,
                "from the first number: none was taken before"
            );
        }
    }

    /// The session tells whether it keeps a chain for a sender (`keeps_chain_for`): for the
    /// sender whose chain's fragment past its first found no room, and for no other sender, nor
    /// for the name of none; and for none once that sender came back and the chain left whole.
    /// CONTROL: before the put, nothing is kept for the sender. What a sender that stands back
    /// for another's wait reads, so the chain it is kept is not held behind a send that waits on
    /// that chain. Turned red by an answer read off another sender's chain, or one that outlives
    /// the chain.
    #[cfg(all(
        feature = "tx-kept-chain",
        feature = "transport-fragmentation",
        feature = "pubsub-qos"
    ))]
    #[test]
    fn a_kept_chain_is_told_for_its_sender_alone_and_until_it_leaves() {
        let blocking = crate::sample::QosLevel::from_parts(
            Priority::DEFAULT,
            crate::qos::CongestionControl::Block,
            false,
        );
        let link = RoomLink::first_only(false);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        actions.set_chain_sender(7);
        assert!(
            !actions.keeps_chain_for(7),
            "CONTROL: nothing is kept before the put"
        );
        let (budget, _) = actions
            .negotiated_tx_limits_for(Reliability::Reliable)
            .expect("the limits are settled at establishment");
        let payload = alloc::vec![0x5a; budget + 16];
        assert_eq!(
            actions.send_plain_put_qos(key(), &payload, Some(blocking), SEND),
            Some(Err(SendWireError::NoRoom)),
            "CONTROL: the chain is kept for its sender"
        );
        assert!(actions.take_room_refused());
        assert!(actions.keeps_chain_for(7), "kept for its sender");
        assert!(!actions.keeps_chain_for(8), "and for no other sender");
        assert!(!actions.keeps_chain_for(0), "nor for the name of none");
        link.free();
        assert_eq!(
            actions.send_plain_put_qos(key(), &payload, Some(blocking), SEND),
            Some(Ok(()))
        );
        assert_eq!(link.sent().len(), 2, "CONTROL: the rest of the chain left");
        assert!(
            !actions.keeps_chain_for(7),
            "nothing is kept once the chain left whole"
        );
    }

    /// A declaration on a session that tries is refused as `NoRoom` when its link has none, and
    /// the same declaration made again once the link has room leaves. Turned red by a refusal of
    /// the declare plane that maps the wire's `NoRoom` to another, or a declaration that waits.
    #[cfg(feature = "declare-subscriber")]
    #[test]
    fn a_declaration_on_a_session_that_tries_is_refused_for_want_of_room() {
        let link = RoomLink::new(false);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(
            actions.send_declare_subscriber(3, key()),
            Err(crate::send_declare_error::SendDeclareError::NoRoom)
        );
        assert!(link.sent().is_empty(), "nothing left");
        assert!(
            link.asked().iter().all(|wait| *wait == 0),
            "no ask waited: {:?}",
            link.asked()
        );
        assert!(!actions.congestion_close_ordered(), "and nothing closed");
        link.free();
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        assert_eq!(
            link.sent().len(),
            1,
            "the declaration left once there was room"
        );
    }

    /// A retraction on a session that tries is refused as `NoRoom` when its link has none, so
    /// its caller knows it was not told. CONTROL: the declaration before it left. Turned red by a
    /// retraction that answers `Ok` whatever its link did (`retract_subscriber` dropping
    /// what `dispatch_declare` answered).
    #[cfg(all(feature = "declare-subscriber", feature = "declare-undeclare"))]
    #[test]
    fn a_retraction_on_a_session_that_tries_is_refused_for_want_of_room() {
        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        assert_eq!(link.sent().len(), 1, "CONTROL: the declaration left");
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(3),
            Err(SendWireError::NoRoom)
        );
        assert_eq!(link.sent().len(), 1, "nothing more left");
        assert!(!actions.congestion_close_ordered(), "and nothing closed");
    }

    /// A retraction its link had no room for is owed and not lost: the next declaration, made once
    /// the link has room, goes after it, so the peer is told what a link with room all along told
    /// it. CONTROL: the same three changes on a link with room all along. Turned red by a
    /// retraction whose entry is dropped before its send is taken (`retract_and_send` removing
    /// it first), or a declaration sent ahead of a retraction owed.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "declare-subscriber",
        feature = "declare-undeclare"
    ))]
    #[test]
    fn a_retraction_refused_for_room_reaches_the_peer_before_the_next_declaration() {
        let control = RoomLink::new(true);
        let told = session(&control);
        told.set_room_ask(RoomAsk::Tries);
        assert_eq!(told.send_declare_subscriber(3, key()), Ok(()));
        assert_eq!(told.send_undeclare_subscriber(3), Ok(()));
        assert_eq!(told.send_declare_subscriber(4, key()), Ok(()));
        assert_eq!(control.sent().len(), 3, "CONTROL: three changes told");

        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(3),
            Err(SendWireError::NoRoom)
        );
        link.free();
        assert_eq!(actions.send_declare_subscriber(4, key()), Ok(()));
        assert_eq!(
            link.sent(),
            control.sent(),
            "the retraction reached the peer, ahead of the declaration after it"
        );
    }

    /// A retraction owed for want of room is rebuilt, once the link has room, in the form the
    /// session's `retraction-naming` gives it, as its first send was: by the id alone
    /// under `none`, naming the subscriber's key under `declared`. Turned red by a
    /// rebuilt retraction that names the key whatever the session's value (`send_retraction_of`).
    /// A value the build's domain leaves out is refused and judged no further.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "declare-subscriber",
        feature = "declare-undeclare"
    ))]
    #[test]
    fn a_retraction_owed_for_room_is_rebuilt_as_the_sessions_policy_says() {
        use crate::policy::RetractionNaming;
        use crate::policy_binding::PolicyValue;
        for (value, named) in [
            (RetractionNaming::None, None),
            (RetractionNaming::Declared, Some("home/room")),
        ] {
            let mut params = params();
            let selected = params.policy.select_retraction_naming(value);
            if !<RetractionNaming as PolicyValue>::DOMAIN.contains(value) {
                assert!(selected.is_err(), "{value:?} is outside the build's domain");
                continue;
            }
            assert!(selected.is_ok(), "{value:?} is inside the build's domain");
            let link = RoomLink::new(true);
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
                sink, params, StillClock,
            )
            .expect("the heap has room");
            actions.enter_established();
            actions.set_room_ask(RoomAsk::Tries);
            assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
            link.room.store(false, Ordering::SeqCst);
            assert_eq!(
                actions.send_undeclare_subscriber_naming(3, 0, "home/room"),
                Err(SendWireError::NoRoom)
            );
            link.free();
            assert_eq!(actions.send_owed_retractions(), Ok(()));
            let form = actions.declare_form();
            let expected = fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(match named {
                    Some(key) => fx::undecl_subscriber_naming(3, 0, key),
                    None => fx::undecl_subscriber(3),
                }),
            );
            let expected = expected
                .try_as_borrowed()
                .expect("a retraction carries its few extensions")
                .encode_to_vec();
            let sent = link.sent();
            assert_eq!(
                sent.len(),
                2,
                "{value:?}: the declaration and the retraction"
            );
            assert!(
                sent[1]
                    .windows(expected.len())
                    .any(|at| at == expected.as_slice()),
                "{value:?}: the retraction names {named:?}"
            );
        }
    }

    /// A retraction its link had no room for is sent by the session once the link has room
    /// (`send_owed_retractions`), and once; while it is owed a declaration finds no room either
    /// and is kept by none; one asked again by its caller is the one owed, not a second; and a
    /// peer that holds nothing (a replay begun) is sent none. Turned red by an owed retraction left
    /// unsent with room, sent twice, a declaration sent ahead of it, or one sent to a new peer.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "declare-subscriber",
        feature = "declare-undeclare"
    ))]
    #[test]
    fn a_retraction_refused_for_room_is_sent_once_the_link_has_room() {
        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(3),
            Err(SendWireError::NoRoom)
        );
        assert_eq!(
            actions.send_owed_retractions(),
            Err(SendWireError::NoRoom),
            "still no room"
        );
        assert_eq!(
            actions.send_declare_subscriber(4, key()),
            Err(crate::send_declare_error::SendDeclareError::NoRoom),
            "a declaration does not go ahead of it"
        );
        assert!(
            actions.declaration_cache_snapshot().is_empty(),
            "and is kept by none"
        );
        assert_eq!(link.sent().len(), 1, "nothing more left");
        link.free();
        assert_eq!(actions.send_owed_retractions(), Ok(()));
        assert_eq!(
            link.sent().len(),
            2,
            "the retraction left once there was room"
        );
        assert_eq!(actions.send_owed_retractions(), Ok(()));
        assert_eq!(link.sent().len(), 2, "and once");

        // Asked again by its caller, the retraction owed is the one sent.
        assert_eq!(actions.send_declare_subscriber(5, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(5),
            Err(SendWireError::NoRoom)
        );
        link.free();
        assert_eq!(actions.send_undeclare_subscriber(5), Ok(()));
        assert_eq!(link.sent().len(), 4, "the declaration and one retraction");
        assert_eq!(actions.send_owed_retractions(), Ok(()));
        assert_eq!(link.sent().len(), 4, "none owed after it");

        // A new peer holds nothing and is owed no retraction.
        assert_eq!(actions.send_declare_subscriber(6, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(6),
            Err(SendWireError::NoRoom)
        );
        actions.begin_paced_replay();
        link.free();
        assert_eq!(actions.send_owed_retractions(), Ok(()));
        assert_eq!(
            link.sent().len(),
            5,
            "no retraction for a peer that holds nothing"
        );
    }

    /// The session's turn sends a retraction owed once its link has room, as it does a KeepAlive
    /// owed (`drive::check_keepalive_deadline`). Turned red by a turn that does not send it.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "transport-keepalive",
        feature = "declare-subscriber",
        feature = "declare-undeclare"
    ))]
    #[test]
    fn a_turn_with_room_sends_the_retraction_owed() {
        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(3),
            Err(SendWireError::NoRoom)
        );
        let _ = crate::drive::check_keepalive_deadline(&*actions, 0);
        assert_eq!(link.sent().len(), 1, "a turn without room sends nothing");
        link.free();
        let _ = crate::drive::check_keepalive_deadline(&*actions, 0);
        assert_eq!(link.sent().len(), 2, "the turn with room sent it");
        let _ = crate::drive::check_keepalive_deadline(&*actions, 0);
        assert_eq!(link.sent().len(), 2, "and once");
    }

    /// The read's own step leaves a retraction owed to the keep-alive's turn and to the next
    /// declaration: it holds the reader's seat and the face's read slot, not the lock the
    /// declaration cache is kept under, so it does not take the cache. The CONTROL is the send
    /// after the step: the retraction was owed, and the link had room for it. Turned red by a
    /// read's step that sends a retraction owed (`transport_timers::check_link_deadlines`).
    #[cfg(all(
        feature = "session-reconnect",
        feature = "storage-profile",
        feature = "session-unicast",
        feature = "declare-subscriber",
        feature = "declare-undeclare"
    ))]
    #[test]
    fn the_reads_step_leaves_a_retraction_owed_to_the_turn() {
        use crate::driver_loop::IterationEvent;
        use crate::session_timeouts::SessionTimeouts;
        use crate::transport_timers::TransportTimers;

        let link = RoomLink::new(true);
        let actions = session(&link);
        actions.set_room_ask(RoomAsk::Tries);
        assert_eq!(actions.send_declare_subscriber(3, key()), Ok(()));
        link.room.store(false, Ordering::SeqCst);
        assert_eq!(
            actions.send_undeclare_subscriber(3),
            Err(SendWireError::NoRoom)
        );
        link.free();
        let mut engine = crate::drive::new_session_engine::<PlainRuntime, StillClock>(
            &actions,
            super::NoEntropy,
        );
        engine.initialize().unwrap_or_else(|never| match never {});
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        timers.fire_due(&mut engine, &*actions, 0, &mut |_: IterationEvent<
            '_,
            '_,
        >| {});
        assert_eq!(link.sent().len(), 1, "the read's step sent no retraction");
        assert_eq!(actions.send_owed_retractions(), Ok(()));
        assert_eq!(
            link.sent().len(),
            2,
            "CONTROL: the retraction was owed, and the link had room for it"
        );
    }

    /// A declaration the reconnect replay sends again is written from its parts, as the live one
    /// is: byte for byte the owned declaration of its kind, a complete queryable complete. An
    /// entry that names the zero keyexpr id is refused and sends nothing. Turned red by a replay
    /// arm that writes another kind, drops the completeness, or sends the zero id.
    #[cfg(all(
        feature = "session-reconnect",
        feature = "declare-keyexpr",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token"
    ))]
    #[test]
    fn a_replayed_declaration_is_written_from_its_parts() {
        use crate::reconnect::{CachedDeclaration, ReplayDeclarationsError};
        use crate::send_declare_error::SendDeclareError;
        use crate::transport_profile::owned::DeclareOwned;

        let link = RoomLink::new(true);
        let actions = session(&link);
        let form = actions.declare_form();
        let bytes = |declare: DeclareOwned| {
            declare
                .try_as_borrowed()
                .expect("a declaration carries its few extensions")
                .encode_to_vec()
        };
        let complete = fx::stamped_if(
            form == crate::policy::DeclareQosExt::Stamped,
            fx::declare(fx::decl_queryable_with_info(4, 5, Some("q"), true, 0)),
        );
        let cases = [
            (
                CachedDeclaration::Keyexpr {
                    mapping_id: 5,
                    suffix: "home".into(),
                },
                bytes(fx::stamped_if(
                    form == crate::policy::DeclareQosExt::Stamped,
                    fx::declare(fx::decl_kexpr(5, "home")),
                )),
            ),
            (
                CachedDeclaration::Subscriber {
                    subscriber_id: 3,
                    mapping_id: 5,
                    suffix: Some("s".into()),
                },
                bytes(fx::stamped_if(
                    form == crate::policy::DeclareQosExt::Stamped,
                    fx::declare(fx::decl_subscriber(3, 5, Some("s"))),
                )),
            ),
            (
                CachedDeclaration::Queryable {
                    queryable_id: 4,
                    mapping_id: 5,
                    suffix: Some("q".into()),
                    complete: true,
                },
                bytes(complete),
            ),
            (
                CachedDeclaration::Token {
                    token_id: 6,
                    mapping_id: 0,
                    suffix: Some("home/t".into()),
                },
                bytes(fx::stamped_if(
                    form == crate::policy::DeclareQosExt::Stamped,
                    fx::declare(fx::decl_token(6, 0, Some("home/t"))),
                )),
            ),
        ];
        for (index, (entry, expected)) in cases.into_iter().enumerate() {
            assert_eq!(actions.replay_one_entry(entry), Ok(()), "{index}");
            let sent = link.sent();
            assert_eq!(sent.len(), index + 1, "{index}: one frame");
            assert!(
                sent[index]
                    .windows(expected.len())
                    .any(|at| at == expected.as_slice()),
                "{index}: the owned declaration's bytes"
            );
        }
        assert_eq!(
            actions.replay_one_entry(CachedDeclaration::Keyexpr {
                mapping_id: 0,
                suffix: "home".into(),
            }),
            Err(ReplayDeclarationsError::Declare(
                SendDeclareError::ReservedMappingIdZero
            ))
        );
        assert_eq!(link.sent().len(), 4, "CONTROL: the zero id sends nothing");
    }

    /// An answer to a peer's Interest names a key of the dictionary by its id, alone or with the
    /// rest of the key, on a link of the `shared` form, each kind of entity alike, and any other
    /// key whole. The whole key goes where the id would name nothing to the peer: on a link of the
    /// `declared` or the `literal` form, whose peer is taken to hold no dictionary, and to a
    /// router. Turned red by an answer that names every key whole under `shared`, or one that
    /// names a key by the dictionary on a link of another form (`answer_by_shared_id`).
    #[cfg(all(
        feature = "shared-key-ids",
        feature = "declare-subscriber",
        feature = "declare-queryable",
        feature = "declare-token",
        feature = "liveliness-token"
    ))]
    #[test]
    fn an_answer_names_a_key_of_the_dictionary_as_its_links_form_says() {
        use crate::policy::KeyWireForm;
        use crate::response_sink::DeclareReplySink;
        use crate::shared_key_ids::{KeyIds, LinkKeys};
        use crate::transport_profile::owned::DeclareOwned;

        const INTEREST: u64 = 42;
        let answered =
            |form: KeyWireForm, router: bool, id: u16, suffix: Option<&str>, key: &str| {
                let link = RoomLink::new(true);
                let actions = session(&link);
                let ids = KeyIds::new([(40, "lab/rig"), (41, "lab/rig/alpha")])
                    .expect("a valid dictionary");
                actions.install_link_keys(LinkKeys::new(Some(ids), form, 1).agreed());
                if router {
                    actions
                        .fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Router.to_wire()));
                }
                let sink: &dyn DeclareReplySink = &*actions;
                for sent in [
                    sink.send_declare_subscriber_reply(7, key, INTEREST),
                    sink.send_declare_queryable_reply(8, key, true, INTEREST),
                    sink.send_declare_token_reply(9, key, INTEREST),
                ] {
                    assert_eq!(sent, Ok(()));
                }
                let bytes = |declare: DeclareOwned| {
                    fx::stamped_if(
                        actions.declare_form() == crate::policy::DeclareQosExt::Stamped,
                        fx::answering(declare, INTEREST),
                    )
                    .try_as_borrowed()
                    .expect("an answer carries its few extensions")
                    .encode_to_vec()
                };
                let expected = [
                    bytes(fx::declare(fx::decl_subscriber(7, id, suffix))),
                    bytes(fx::declare(fx::decl_queryable_with_info(
                        8, id, suffix, true, 0,
                    ))),
                    bytes(fx::declare(fx::decl_token(9, id, suffix))),
                ];
                let sent = link.sent();
                assert_eq!(sent.len(), expected.len(), "one frame an answer");
                for (sent, expected) in sent.iter().zip(&expected) {
                    assert!(
                        sent.windows(expected.len()).any(|at| at == expected),
                        "{key} under {form:?}, to a router: {router}"
                    );
                }
            };
        let shared = KeyWireForm::Shared;
        answered(shared, false, 41, None, "lab/rig/alpha");
        answered(shared, false, 41, Some("/x"), "lab/rig/alpha/x");
        answered(shared, false, 0, Some("lab/mark"), "lab/mark");
        answered(shared, true, 0, Some("lab/rig/alpha"), "lab/rig/alpha");
        for form in [KeyWireForm::Declared, KeyWireForm::Literal] {
            answered(form, false, 0, Some("lab/rig/alpha"), "lab/rig/alpha");
        }
    }

    /// An answer to an interest is asked of the gate of replies by the facts of its parts, its arm
    /// and its literal key (none for the final), and leaves, written from them, only when the gate
    /// admits it: the owned answer's bytes. Turned red by an answer judged as another arm or key,
    /// or written when the gate refuses it.
    #[cfg(all(feature = "reply-egress-gate", feature = "declare-subscriber"))]
    #[test]
    fn an_answer_is_judged_by_the_facts_of_its_parts() {
        use crate::judged::{DeclareArm, JudgedFacts, JudgedKey, JudgedKind};
        use crate::response_sink::DeclareReplySink;

        let link = RoomLink::new(true);
        let actions = session(&link);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let admits = Arc::new(AtomicBool::new(false));
        let (noted, open) = (Arc::clone(&asked), Arc::clone(&admits));
        let gate: crate::session_actions::ReplyEgressGate =
            alloc::boxed::Box::new(move |facts: &JudgedFacts<'_>| {
                let named = facts.key()
                    == Some(JudgedKey::Wire {
                        id: 0,
                        suffix: Some("home/a"),
                        senders: true,
                    });
                noted
                    .lock()
                    .expect("the asks")
                    .push((facts.kind(), named, facts.key().is_none()));
                open.load(Ordering::SeqCst)
            });
        actions.set_egress_reply_gate(Some(gate));
        let answer = || DeclareReplySink::send_declare_subscriber_reply(&*actions, 7, "home/a", 42);
        assert_eq!(answer(), Ok(()));
        assert_eq!(
            DeclareReplySink::send_declare_final_reply(&*actions, 42),
            Ok(())
        );
        assert!(
            link.sent().is_empty(),
            "a refused answer is consumed unsent"
        );
        let declared = |arm| JudgedKind::Declare {
            arm,
            undeclare: false,
        };
        assert_eq!(
            *asked.lock().expect("the asks"),
            [
                (declared(DeclareArm::Subscriber), true, false),
                (declared(DeclareArm::Final), false, true)
            ]
        );
        admits.store(true, Ordering::SeqCst);
        assert_eq!(answer(), Ok(()));
        let expected = fx::stamped_if(
            actions.declare_form() == crate::policy::DeclareQosExt::Stamped,
            fx::answering(fx::declare(fx::decl_subscriber(7, 0, Some("home/a"))), 42),
        )
        .try_as_borrowed()
        .expect("an answer carries its few extensions")
        .encode_to_vec();
        let sent = link.sent();
        assert_eq!(sent.len(), 1, "the admitted answer");
        assert!(
            sent[0]
                .windows(expected.len())
                .any(|at| at == expected.as_slice()),
            "written as the owned answer"
        );
    }
}

/// A link's own transport messages leave by its own door (`TxRoute::send_unframed`), each on
/// its lane: a KeepAlive overtakes what the link holds, on the carriage it is sent for; a Close
/// queues at Background behind what the link holds; the Close of a link taken down at once
/// overtakes it. Turned red by a KeepAlive handed over in the queue, a Close sent ahead of the
/// data before it, or a carriage the KeepAlive does not keep.
#[cfg(all(
    feature = "transport-keepalive",
    feature = "codec-close",
    not(feature = "tx-lend-only")
))]
mod unframed_door {
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use super::{params, PlainRuntime, StillClock};
    use crate::close_reason::CloseReason;
    use crate::link::{BoxedLinkDriver, LinkSendOutcome};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::session_actions::SessionLinkActions;
    use wz_codecs::wire_const::{T_MID_CLOSE, T_MID_KEEP_ALIVE};

    /// One write the link was handed: its lane, its carriage, whether it overtakes the queue, and
    /// its transport message's id.
    type Write = (Priority, Reliability, bool, Option<u8>);

    /// A link that notes how each write was handed to it.
    #[derive(Default)]
    struct LaneLink {
        writes: std::sync::Mutex<Vec<Write>>,
    }

    impl LaneLink {
        fn note(&self, write: Write) -> LinkSendOutcome {
            self.writes.lock().expect("no write panicked").push(write);
            LinkSendOutcome::Sent
        }
    }

    impl BoxedLinkDriver for LaneLink {
        fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
            self.send_prioritized(bytes, reliability, Priority::DEFAULT)
        }

        fn send_prioritized(
            &self,
            bytes: &[u8],
            reliability: Reliability,
            priority: Priority,
        ) -> LinkSendOutcome {
            let id = bytes.first().map(|header| header & 0x1f);
            self.note((priority, reliability, false, id))
        }

        fn send_urgent(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
            let id = bytes.first().map(|header| header & 0x1f);
            self.note((Priority::Control, reliability, true, id))
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}
    }

    #[test]
    fn a_links_own_messages_leave_by_its_door_on_their_lanes() {
        let link = Arc::new(LaneLink::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params(), StillClock)
                .expect("the heap has room");
        let _ = actions.send_keep_alive_apart(Reliability::BestEffort);
        actions.close_here(super::super::ClosedBy::Machine, CloseReason::Generic as u8);
        actions.close_and_take_down(CloseReason::Expired);
        let writes = link.writes.lock().expect("no write panicked").clone();
        assert_eq!(
            writes,
            [
                (
                    Priority::Control,
                    Reliability::BestEffort,
                    true,
                    Some(T_MID_KEEP_ALIVE)
                ),
                (
                    Priority::Background,
                    Reliability::Reliable,
                    false,
                    Some(T_MID_CLOSE)
                ),
                (
                    Priority::Control,
                    Reliability::Reliable,
                    true,
                    Some(T_MID_CLOSE)
                ),
            ]
        );
    }
}

/// A lease that expires on an established session, run through the session's own timers. Where the
/// build tells the peer (`lease-expiry-close`, as zenoh-pico's lease task does) and the session's
/// `loss-close` owes it the Close, the machine leaves for Closing and hands the link one Close carrying the lease's reason; elsewhere (as zenoh's
/// receive task does) it ends the session as a lost link does and hands the link nothing. Both leave
/// Established through the same exit, the lease and the keep-alive stopped.
#[cfg(all(
    feature = "codec-close",
    feature = "action-trace",
    not(feature = "tx-lend-only")
))]
mod lease_expiry {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::Ordering;

    use super::{params, sink_of, CountingLink, NoEntropy, PlainRuntime, StillClock, WhatAmI};
    use crate::drive::{step_session, SessionEngine};
    use crate::driver_loop::IterationEvent;
    use crate::lease::LeaseCheckOutcome;
    use crate::policy::LossClose;
    use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastState as S};
    use crate::session_timeouts::SessionTimeouts;
    use crate::transport_timers::TransportTimers;

    type Actions = super::SessionLinkActions<PlainRuntime, StillClock>;
    type Machine = SessionEngine<PlainRuntime, StillClock>;

    /// A client's session under `loss-close` `client-sessions`, the one that owes its peer a
    /// Close when its lease runs out, as zenoh-pico's client does, established.
    #[cfg(feature = "lease-expiry-close")]
    fn established() -> (Arc<Actions>, Arc<CountingLink>, Machine) {
        established_as(WhatAmI::Client, LossClose::ClientSessions)
            .expect("CONTROL: a build that carries the lease's Close holds client-sessions")
    }

    /// A dialled session of `role` under the `loss-close` value `loss_close`, taken through its
    /// handshake to Established over a counting link; `None` where the build's domain of
    /// `loss-close` leaves the value out.
    fn established_as(
        role: WhatAmI,
        loss_close: LossClose,
    ) -> Option<(Arc<Actions>, Arc<CountingLink>, Machine)> {
        let mut params = params();
        params.whatami = role;
        params.policy.select_loss_close(loss_close).ok()?;
        let link = Arc::new(CountingLink::default());
        let actions =
            Actions::new_generic(sink_of(&link), params, StillClock).expect("the heap has room");
        let mut engine =
            crate::drive::new_session_engine::<PlainRuntime, StillClock>(&actions, NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in [
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ] {
            step_session(&mut engine, event, &mut crate::driver_loop::Unread);
        }
        assert!(
            engine.get_current_state() == S::Established,
            "CONTROL: the handshake established the session"
        );
        assert!(
            actions.link.lease_armed(),
            "CONTROL: Established armed the lease"
        );
        Some((actions, link, engine))
    }

    /// Run the session's timers at the lease's expiry, and answer the frames the link was handed
    /// from then on.
    fn expire(actions: &Actions, link: &CountingLink, engine: &mut Machine) -> Vec<Vec<u8>> {
        let before = link.frames.lock().expect("no write panicked").len();
        let established_at = actions
            .link
            .fact_established_at(|slot| *slot)
            .expect("CONTROL: Established stamped its instant");
        let expiry = established_at + 1 + actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        let mut outcomes = Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Lease(outcome) = event {
                outcomes.push(outcome);
            }
        };
        timers.fire_due(engine, actions, expiry, &mut sink);
        assert_eq!(
            outcomes,
            [LeaseCheckOutcome::Expired],
            "CONTROL: the timers judged the lease expired"
        );
        let frames = link.frames.lock().expect("no write panicked");
        frames[before..].to_vec()
    }

    /// A session the lease's expiry left in Closing holds its link's due, the closing's deadline,
    /// no duty being armed once Established is left: its driver waits for it. Turned red by a step
    /// in Closing that leaves the word to be read anew, which a driver that reads the word finds
    /// due at once, at every step, while the closing's time never comes, or one that holds the
    /// duties' due alone, which a driver finds due never.
    #[cfg(feature = "lease-expiry-close")]
    #[test]
    fn a_closing_session_holds_its_links_due() {
        let (actions, link, mut engine) = established();
        let _ = expire(&actions, &link, &mut engine);
        assert!(
            engine.get_current_state() == S::Closing,
            "CONTROL: the expiry closes the session"
        );
        let now = actions
            .link
            .fact_established_at(|slot| *slot)
            .expect("CONTROL: Established stamped its instant")
            + 1
            + actions.adopted_lease_ms();
        let mut timers = TransportTimers::new(SessionTimeouts::spec_defaults());
        timers.fire_due(&mut engine, &*actions, now, &mut |_: IterationEvent<
            '_,
            '_,
        >| {});
        let closing = Some(now + 1 + SessionTimeouts::spec_defaults().closing_ms);
        assert_eq!(
            actions.link.held_due_ms(),
            closing,
            "the step held the closing's deadline: no duty is armed in Closing"
        );
        assert_eq!(
            crate::transport_timers::due_ms(&*actions, now),
            closing,
            "the wait is the closing's deadline"
        );
    }

    /// Established's exit ran once: the lease was stopped, and the keep-alive in a build that has
    /// one.
    fn left_established(actions: &Actions) {
        let trace = actions.trace_snapshot();
        assert_eq!(
            trace.stop_lease_monitor, 1,
            "Established's exit stopped the lease"
        );
        assert!(!actions.link.lease_armed(), "the lease is no longer armed");
        #[cfg(feature = "transport-keepalive")]
        {
            assert_eq!(trace.stop_keepalive_worker, 1, "and the keep-alive");
            assert!(!actions.link.keepalive_armed());
        }
    }

    /// With `lease-expiry-close` a client's expiry is told to the peer: the session is in Closing, the
    /// link was handed one Close carrying the lease's reason, and the link is let go only when the
    /// closing session ends. Turned red by the gated `link.failing` transition of
    /// `sources/session/session_fsm_unicast.scxml` taken out (nothing on the wire, the session
    /// ended at once), or by `set_close_reason_expired` staging another reason.
    #[cfg(feature = "lease-expiry-close")]
    #[test]
    fn an_expired_lease_is_told_to_the_peer_with_a_close() {
        use crate::close_reason::CloseReason;
        use wz_codecs::wire_const::T_MID_CLOSE;

        let (actions, link, mut engine) = established();
        let frames = expire(&actions, &link, &mut engine);
        assert!(
            engine.get_current_state() == S::Closing,
            "the expiry closes the session"
        );
        assert_eq!(frames.len(), 1, "one frame for the expiry: {frames:?}");
        assert_eq!(
            frames[0].first().map(|header| header & 0x1f),
            Some(T_MID_CLOSE),
            "the frame is a Close: {frames:?}"
        );
        assert_eq!(
            frames[0].get(1..),
            Some(&[CloseReason::Expired as u8][..]),
            "carrying the lease's reason and nothing more: {frames:?}"
        );
        assert_eq!(actions.close_reason(), Some(CloseReason::Expired));
        left_established(&actions);
        assert_eq!(
            link.closed.load(Ordering::SeqCst),
            0,
            "the link is held while the Close leaves"
        );
        step_session(&mut engine, E::LinkLost, &mut crate::driver_loop::Unread);
        assert!(
            engine.is_in_final_state(),
            "the link's end ends the closing session"
        );
        assert_eq!(
            link.closed.load(Ordering::SeqCst),
            1,
            "and lets the link go"
        );
    }

    /// A peer's session tells the end of its lease with one Close carrying EXPIRED under
    /// `every-session`, and under the default `client-sessions` lets the link go with nothing
    /// written, as zenoh-pico's peer. Turned red by `SessionInitParams::loss_tells_peer`
    /// answering for a client's session alone.
    #[cfg(feature = "lease-expiry-close")]
    #[test]
    fn a_peers_expired_lease_closes_once_under_every_session() {
        use crate::close_reason::CloseReason;
        use wz_codecs::wire_const::T_MID_CLOSE;

        let (actions, link, mut engine) = established_as(WhatAmI::Peer, LossClose::EverySession)
            .expect("CONTROL: a build that carries the lease's Close holds every-session");
        let frames = expire(&actions, &link, &mut engine);
        let closes = frames
            .iter()
            .filter(|frame| frame.first().map(|header| header & 0x1f) == Some(T_MID_CLOSE))
            .count();
        assert_eq!(
            (frames.len(), closes),
            (1, 1),
            "one frame, a Close: {frames:?}"
        );
        assert_eq!(actions.close_reason(), Some(CloseReason::Expired));
        assert!(
            engine.get_current_state() == S::Closing,
            "the Close leaves before the link is let go"
        );

        let (actions, link, mut engine) = established_as(WhatAmI::Peer, LossClose::ClientSessions)
            .expect("CONTROL: every build holds client-sessions");
        let frames = expire(&actions, &link, &mut engine);
        assert!(frames.is_empty(), "nothing on the wire: {frames:?}");
        assert_eq!(actions.close_reason(), None, "no reason was staged");
        assert!(
            engine.is_in_final_state(),
            "a peer's expiry under the default ends the session at once"
        );
    }

    /// An expiry that owes the peer no Close ends the session as a lost link does: no frame is
    /// handed to the link, no reason is staged, and the link is let go at once. That is a peer's
    /// session under any `loss-close`, as zenoh-pico's peer lets an expired peer go, a client's
    /// under `never`, and every session of a build without `lease-expiry-close`; a value the
    /// build's domain leaves out is passed over. Turned red by `failing_event` raising
    /// `link.failing` for a session that owes no Close, or by an ungated `link.failing`
    /// transition into Closing in `sources/session/session_fsm_unicast.scxml`.
    #[test]
    fn an_expired_lease_ends_the_session_with_nothing_on_the_wire() {
        let mut ran = 0;
        for (role, loss_close) in [
            (WhatAmI::Peer, LossClose::ClientSessions),
            (WhatAmI::Peer, LossClose::Never),
            (WhatAmI::Client, LossClose::Never),
            (WhatAmI::Client, LossClose::ClientSessions),
            (WhatAmI::Peer, LossClose::EverySession),
            (WhatAmI::Client, LossClose::EverySession),
        ] {
            let owes_close = crate::close_reason::LEASE_EXPIRY_CLOSES
                && (loss_close == LossClose::EverySession
                    || role == WhatAmI::Client && loss_close == LossClose::ClientSessions);
            if owes_close {
                continue;
            }
            let Some((actions, link, mut engine)) = established_as(role, loss_close) else {
                continue;
            };
            ran += 1;
            let frames = expire(&actions, &link, &mut engine);
            assert!(
                engine.is_in_final_state(),
                "the expiry ends the session as a lost link does: {role:?} under {loss_close:?}"
            );
            assert!(
                frames.is_empty(),
                "nothing on the wire: {role:?} under {loss_close:?}: {frames:?}"
            );
            assert_eq!(
                actions.close_reason(),
                None,
                "no reason was staged: {role:?} under {loss_close:?}"
            );
            left_established(&actions);
            assert_eq!(
                link.closed.load(Ordering::SeqCst),
                1,
                "the link is let go at once: {role:?} under {loss_close:?}"
            );
        }
        assert!(
            ran > 0,
            "CONTROL: the build's domain of loss-close holds a value"
        );
    }
}

/// The keys a session originates under a routing namespace.
#[cfg(all(
    feature = "routing-namespace",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token",
    feature = "declare-interest",
    feature = "declare-undeclare",
    not(feature = "tx-lend-only")
))]
mod namespace_egress {
    use super::{params, sink_of, CountingLink, PlainRuntime, StillClock};
    use crate::policy::RetractionNaming;
    use crate::policy_binding::PolicyValue;
    use crate::session_actions::SessionLinkActions;
    use alloc::sync::Arc;

    /// What a session originates through its own declaration and interest sends goes out under
    /// its routing namespace, a queryable's retraction naming its key under it too, while a
    /// subscriber's retraction names its key as held, as upstream's decorator leaves it; under a
    /// `retraction-naming` of `none`, the one value of a build that allows no other, neither
    /// retraction names a key. The CONTROL is the same declaration of a session made in no
    /// namespace. A keyexpr's declaration and an answer to an Interest go out under it too.
    /// Turned red by `dispatch_written` or `dispatch_originated_interest` dispatching what they
    /// send undecorated.
    #[test]
    fn the_declarations_and_interests_a_namespaced_session_sends_name_their_keys_under_it() {
        use crate::keyexpr_prefix::OwnedNonWildKeyExpr;
        use crate::named_key::NamedKey;

        /// Whether a frame the link took since its `from`th names `needle`.
        fn wrote(link: &CountingLink, from: usize, needle: &str) -> bool {
            link.frames.lock().expect("no write panicked")[from..]
                .iter()
                .any(|frame| {
                    frame
                        .windows(needle.len())
                        .any(|at| at == needle.as_bytes())
                })
        }
        let taken = |link: &CountingLink| link.frames.lock().expect("no write panicked").len();
        let literal = |text| NamedKey::literal(text).expect("a key");

        // The retractions name the keys they are handed, where the build allows it.
        let made = || {
            let mut params = params();
            if RetractionNaming::DOMAIN.contains(RetractionNaming::Declared) {
                params
                    .policy
                    .select_retraction_naming(RetractionNaming::Declared)
                    .expect("inside the build's domain");
            }
            params
        };
        let names_keys = made().policy.retraction_naming() != RetractionNaming::None;
        let bare_link = Arc::new(CountingLink::default());
        let bare = SessionLinkActions::<PlainRuntime, StillClock>::new_generic(
            sink_of(&bare_link),
            made(),
            StillClock,
        )
        .expect("the heap has room");
        bare.enter_established();
        assert_eq!(bare.send_declare_subscriber(1, literal("demo/s0")), Ok(()));
        assert!(
            wrote(&bare_link, 0, "demo/s0") && !wrote(&bare_link, 0, "myns/"),
            "CONTROL: a session made in no namespace sends the key as named"
        );

        let link = Arc::new(CountingLink::default());
        let actions = SessionLinkActions::<PlainRuntime, StillClock>::new_generic_made_in(
            sink_of(&link),
            made(),
            StillClock,
            crate::session_actions::MadeIn::new(Some(crate::namespace::Namespace::with_keys(
                OwnedNonWildKeyExpr::new("myns").expect("a namespace"),
                crate::table_hasher::TableHasher::from_seeds(1, 2),
            ))),
        )
        .expect("the heap has room");
        actions.enter_established();
        let from = taken(&link);
        assert_eq!(
            actions.send_declare_subscriber(2, literal("demo/s")),
            Ok(())
        );
        assert!(wrote(&link, from, "myns/demo/s"), "the subscriber");
        let from = taken(&link);
        assert_eq!(
            actions.send_declare_queryable(3, literal("demo/q"), false),
            Ok(())
        );
        assert!(wrote(&link, from, "myns/demo/q"), "the queryable");
        let from = taken(&link);
        assert_eq!(actions.send_declare_token(4, literal("demo/t")), Ok(()));
        assert!(wrote(&link, from, "myns/demo/t"), "the token");
        let from = taken(&link);
        assert_eq!(
            crate::declare_reply_sink::DeclareReplySink::send_declare_subscriber_reply(
                &*actions, 8, "demo/r", 9
            ),
            Ok(())
        );
        assert!(
            wrote(&link, from, "myns/demo/r"),
            "the answer to an Interest"
        );
        #[cfg(feature = "declare-keyexpr")]
        {
            let from = taken(&link);
            assert_eq!(actions.send_declare_keyexpr(10, "demo/k"), Ok(()));
            assert!(
                wrote(&link, from, "myns/demo/k"),
                "the keyexpr's declaration"
            );
        }
        #[cfg(feature = "session-reconnect")]
        {
            let from = taken(&link);
            assert_eq!(
                actions.replay_one_entry(crate::reconnect::CachedDeclaration::Token {
                    token_id: 12,
                    mapping_id: 0,
                    suffix: Some("demo/rt".into()),
                }),
                Ok(())
            );
            assert!(wrote(&link, from, "myns/demo/rt"), "the replayed token");
        }
        let from = taken(&link);
        assert_eq!(
            actions.send_interest_liveliness_subscriber(5, false, 0, Some("demo/l")),
            Ok(())
        );
        assert!(wrote(&link, from, "myns/demo/l"), "the liveliness interest");
        let from = taken(&link);
        assert_eq!(
            actions.send_interest_liveliness_get(6, 0, Some("demo/g")),
            Ok(())
        );
        assert!(wrote(&link, from, "myns/demo/g"), "the liveliness get");
        let from = taken(&link);
        assert_eq!(
            actions.send_interest_subscribers(7, true, true, 0, Some("demo/i")),
            Ok(())
        );
        assert!(
            wrote(&link, from, "myns/demo/i"),
            "the subscribers' interest"
        );
        let from = taken(&link);
        let _ = actions.send_undeclare_queryable_naming(3, 0, "demo/q");
        assert_eq!(
            wrote(&link, from, "myns/demo/q"),
            names_keys,
            "the queryable's retraction"
        );
        let from = taken(&link);
        let _ = actions.send_undeclare_subscriber_naming(2, 0, "demo/s");
        assert_eq!(
            wrote(&link, from, "demo/s"),
            names_keys,
            "the subscriber's retraction names its key as held"
        );
        assert!(
            !wrote(&link, from, "myns/"),
            "the subscriber's retraction is not decorated"
        );
    }
}

/// A liveliness get and a liveliness subscriber ask for the key expressions with the tokens under
/// `liveliness-interest-keyexprs` = `ask` and for the tokens alone under `omit`, the session's
/// value read where the Interest is written, from its parts under `tx-lend-only` and from the
/// owned message otherwise: the two frames differ in the `K` bit of the body header and nowhere
/// else. The subscriber's carries the QoS extension under `liveliness-interest-qos` = `carry`
/// alone, the get's under neither, which is the CONTROL. Turned red by a send that asks `K` or
/// writes the extension whatever the session's value.
#[cfg(feature = "declare-interest")]
#[test]
fn a_liveliness_interest_is_written_as_the_sessions_policies_say() {
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::policy::{LivelinessInterestKeyexprs, LivelinessInterestQos, SessionPolicy};
    use crate::policy_binding::PolicyValue;
    use crate::qos::Priority;
    use std::sync::Mutex;

    /// A link that lends one slot and keeps each frame it is handed, as bytes or as a slot.
    #[derive(Default)]
    struct KeptFrames {
        slot: Mutex<alloc::vec::Vec<u8>>,
        sent: Mutex<alloc::vec::Vec<alloc::vec::Vec<u8>>>,
    }

    impl BoxedLinkDriver for KeptFrames {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.sent.lock().expect("the sends").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            // Wide enough for either Interest, whatever the session asks.
            self.slot.lock().expect("the slot").resize(512, 0);
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.sent.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    let frames_under = |select: &dyn Fn(&mut SessionPolicy)| {
        let link = Arc::new(KeptFrames::default());
        let mut params = params();
        select(&mut params.policy);
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(
            actions.send_interest_liveliness_get(6, 0, Some("demo/alive")),
            Ok(())
        );
        assert_eq!(
            actions.send_interest_liveliness_subscriber(7, true, 0, Some("demo/alive")),
            Ok(())
        );
        let frames = link.sent.lock().expect("the sends").clone();
        assert_eq!(frames.len(), 2, "one frame each");
        frames
    };
    let frames_for = |value: LivelinessInterestKeyexprs| {
        frames_under(&|policy: &mut SessionPolicy| {
            policy
                .select_liveliness_interest_keyexprs(value)
                .expect("the policy's domain holds every value");
        })
    };
    let asked = frames_for(LivelinessInterestKeyexprs::Ask);
    let omitted = frames_for(LivelinessInterestKeyexprs::Omit);
    for (ask, omit) in asked.iter().zip(&omitted) {
        assert_eq!(ask.len(), omit.len(), "the same bytes but one bit");
        let differ: alloc::vec::Vec<(u8, u8)> = ask
            .iter()
            .zip(omit)
            .filter(|(a, o)| a != o)
            .map(|(a, o)| (*a, *o))
            .collect();
        assert_eq!(
            differ,
            [(0x79, 0x78)],
            "K | T | R | N | M under ask, K clear under omit"
        );
    }
    // The QoS extension's literal entry: id 0x01 as a z64, the declare QoS.
    const QOS_EXT: [u8; 2] = [0x21, 0x08];
    let pico = frames_under(&|policy: &mut SessionPolicy| {
        policy
            .select_liveliness_interest_qos(LivelinessInterestQos::Omit)
            .expect("zenoh-pico's value is in every build");
    });
    for frame in &pico {
        assert!(!frame.ends_with(&QOS_EXT), "{frame:02x?}");
    }
    if LivelinessInterestQos::DOMAIN.contains(LivelinessInterestQos::Carry) {
        let zenoh = frames_under(&|policy: &mut SessionPolicy| {
            policy
                .select_liveliness_interest_qos(LivelinessInterestQos::Carry)
                .expect("inside the domain");
        });
        assert_eq!(zenoh[0], pico[0], "CONTROL: the get");
        assert!(zenoh[1].ends_with(&QOS_EXT), "{:02x?}", zenoh[1]);
        assert_eq!(zenoh[1].len(), pico[1].len() + QOS_EXT.len());
    }
}

/// A session no handshake authenticated has no name for an ACL subject. Turned red by a reading
/// that answers a name it was never given.
#[test]
fn a_session_no_one_authenticated_has_no_acl_username() {
    let (actions, _link) = bundle();
    assert_eq!(actions.peer_acl_username(), None);
}

/// The name an ACL subject reads is the authenticated principal's UTF-8 text, cleared with it,
/// and none for bytes that are not text. Turned red by a reading that keeps a cleared name or
/// takes the bytes lossily.
#[cfg(feature = "session-extauth")]
#[test]
fn a_session_s_acl_username_is_the_text_its_peer_authenticated_as() {
    use crate::auth_dispatch::AuthIdentity;
    let (actions, _link) = bundle();
    actions.set_peer_auth_id(Some(AuthIdentity(b"alice".to_vec())));
    assert_eq!(actions.peer_acl_username().as_deref(), Some("alice"));
    actions.set_peer_auth_id(Some(AuthIdentity(vec![0xff, 0xfe])));
    assert_eq!(
        actions.peer_acl_username(),
        None,
        "bytes that are not UTF-8 name no one"
    );
    actions.set_peer_auth_id(None);
    assert_eq!(actions.peer_acl_username(), None, "a cleared principal");
}

/// The wire and the bytes of a link's conduit as a send place reads them (`transport_tx::link_place`),
/// over a group's one link, which lends slots as a test asks: where a batch is written, what its
/// link is handed, and what each batch is counted as.
#[cfg(all(
    feature = "codec-push",
    feature = "codec-frame",
    feature = "storage-profile",
    not(feature = "tx-lend-only")
))]
mod link_place {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::PlainRuntime;
    use crate::link::{BoxedLinkDriver, Carried, LinkSendOutcome};
    #[cfg(feature = "transport-tx-lend")]
    use crate::link::{LinkRoom, RoomAnswer, RoomWait, TxSlot, TxSlotGrant};
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    #[cfg(feature = "transport-tx-lend")]
    use crate::send_place::Reserved;
    use crate::send_place::{BatchBytes, BatchFor, BatchKind, BatchLend, PlaceOffer};
    use crate::session_init_params::TxQueueConf;
    use crate::transport_tx::{GroupTx, GroupTxLimits, LinkLend, LinkWire};

    /// A link that lends its one slot of `width` bytes to each ask (none where `width` is zero),
    /// with its room where `with_room` is set and apart otherwise, and keeps what it is handed.
    #[derive(Default)]
    struct Lender {
        width: usize,
        with_room: bool,
        /// Whether the link begins no frame handed over as bytes to be kept.
        busy: core::sync::atomic::AtomicBool,
        /// Whether the link answers that it has no room for a frame.
        full: core::sync::atomic::AtomicBool,
        slot: Mutex<Vec<u8>>,
        acquired: AtomicUsize,
        aborted: AtomicUsize,
        from_slot: Mutex<Vec<Vec<u8>>>,
        as_bytes: Mutex<Vec<Vec<u8>>>,
        /// The slots lent through the lend of promised room.
        #[cfg(feature = "room-promises")]
        promised: AtomicUsize,
    }

    impl Lender {
        fn new(width: usize, with_room: bool) -> Arc<Self> {
            Arc::new(Self {
                width,
                with_room,
                slot: Mutex::new(alloc::vec![0; width]),
                ..Self::default()
            })
        }

        fn sent_from_slot(&self) -> Vec<Vec<u8>> {
            self.from_slot.lock().expect("the sends").clone()
        }

        fn as_bytes(&self) -> Vec<Vec<u8>> {
            self.as_bytes.lock().expect("the sends").clone()
        }
    }

    impl BoxedLinkDriver for Lender {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.as_bytes
                .lock()
                .expect("the sends")
                .push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        #[cfg(feature = "transport-tx-lend")]
        fn wait_for_room_lent(
            &self,
            _class: Reliability,
            _priority: Priority,
            _wait: RoomWait,
        ) -> (RoomAnswer, Option<crate::link::TxLent>) {
            let lent = self.with_room.then(|| {
                self.acquired.fetch_add(1, Ordering::SeqCst);
                TxSlotGrant {
                    slot: TxSlot(0),
                    headroom: 0,
                }
            });
            let lent = lent.and_then(|grant| crate::link::TxLent::of(self, grant));
            let room = if self.full.load(Ordering::SeqCst) {
                LinkRoom::Congested
            } else {
                LinkRoom::Free
            };
            (RoomAnswer::at_once(room), lent)
        }

        #[cfg(feature = "transport-tx-lend")]
        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            if self.width == 0 || self.with_room {
                return None;
            }
            self.acquired.fetch_add(1, Ordering::SeqCst);
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        #[cfg(feature = "transport-tx-lend")]
        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        #[cfg(feature = "transport-tx-lend")]
        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.from_slot.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        #[cfg(feature = "transport-tx-lend")]
        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.aborted.fetch_add(1, Ordering::SeqCst);
        }

        #[cfg(feature = "room-promises")]
        fn tx_lend_promised(&self, want: usize, priority: Priority) -> Option<crate::link::TxLent> {
            self.promised.fetch_add(1, Ordering::SeqCst);
            self.tx_lend(want, priority)
        }

        fn tx_offer_copied(
            &self,
            bytes: &[u8],
            reliability: Reliability,
            priority: Priority,
            _carried: Carried,
        ) -> Option<LinkSendOutcome> {
            if self.busy.load(Ordering::SeqCst) {
                return None;
            }
            Some(self.send_prioritized(bytes, reliability, priority))
        }
    }

    /// A group of 1,024-byte frames over `link`.
    fn group(link: &Arc<Lender>) -> GroupTx<PlainRuntime> {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let limits = GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            qos: false,
            compresses: false,
        };
        let tx_queue = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        GroupTx::new(sink, 7, limits, tx_queue)
    }

    /// A reliable frame on the default conduit.
    const FRAME: BatchFor = BatchFor {
        priority: Priority::DEFAULT,
        reliable: true,
        kind: BatchKind::Frame,
        #[cfg(feature = "room-promises")]
        promised: false,
    };

    /// Claim four bytes as `what`, write them as the batch's first frame, and offer them: what
    /// the link was offered.
    fn send_four<'r, 'a>(
        lend: &mut LinkLend,
        wire: &LinkWire<'r, 'a, PlainRuntime>,
        what: BatchFor,
    ) -> PlaceOffer {
        assert!(lend.claim(wire, 4, what), "the claim is granted");
        lend.bytes()[..4].copy_from_slice(&[1, 2, 3, 4]);
        lend.began();
        assert_eq!(
            lend.written(4),
            [1, 2, 3, 4],
            "the batch reads what was written"
        );
        lend.offer(wire, 4, what.priority, what.reliable)
    }

    /// A link that lends no slot has the batch written in the place's own buffer and handed over
    /// as bytes, counted as a frame built apart where the build lends. Turned red by a claim that
    /// refuses a batch its link lends no slot for, or an offer that hands the link none of it.
    #[test]
    fn a_batch_its_link_lends_no_slot_for_is_written_apart_and_handed_over() {
        let link = Lender::new(0, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Sent);
        assert_eq!(link.as_bytes(), [alloc::vec![1, 2, 3, 4]]);
        assert!(link.sent_from_slot().is_empty());
        #[cfg(feature = "transport-tx-lend")]
        assert_eq!(
            (
                lend.frame_counts().slot_frames,
                lend.frame_counts().heap_frames
            ),
            (0, 1)
        );
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Failed,
            "an offer with no claim hands nothing over"
        );
        assert_eq!(link.as_bytes().len(), 1);
    }

    /// A frame sent whole claims no more of the place's own buffer than its message is bounded to,
    /// whatever the batch holds; the CONTROL is a fragment, which claims what it asks for. Turned
    /// red by a claim that asks for the whole batch for such a frame (`LinkLend::frame_ask` left
    /// out of it), in a build that lends slots or in one that lends none.
    #[test]
    fn a_frame_sent_whole_claims_no_more_than_its_message_is_bounded_to() {
        let link = Lender::new(0, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        lend.size_next_frame(8);
        assert!(lend.claim(&wire, 1024, FRAME));
        // The message, and the most its frame's header takes.
        assert_eq!(lend.bytes().len(), 8 + 13);
        lend.release(&wire);
        let fragment = BatchFor {
            kind: BatchKind::Fragment,
            ..FRAME
        };
        assert!(lend.claim(&wire, 1024, fragment));
        assert_eq!(lend.bytes().len(), 1024, "CONTROL: a fragment's own ask");
    }

    /// A batch is written in the slot its link lends and handed over as that slot, nothing
    /// copied, counted as a slot's frame. Turned red by a claim that writes apart where the link
    /// lends, or an offer that copies the slot out.
    #[cfg(feature = "transport-tx-lend")]
    #[test]
    fn a_batch_is_written_in_the_slot_its_link_lends_and_sent_from_there() {
        let link = Lender::new(64, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Sent);
        assert_eq!(link.sent_from_slot(), [alloc::vec![1, 2, 3, 4]]);
        assert!(link.as_bytes().is_empty(), "nothing was copied out");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 0);
        assert_eq!(
            (
                lend.frame_counts().slot_frames,
                lend.frame_counts().heap_frames
            ),
            (1, 0)
        );
    }

    /// A batch whose sender holds a promise of its room is lent through the link's lend of
    /// promised room and sent from that slot; a batch with none is lent through the link's plain
    /// lend, which a link holding promised room answers past it (the CONTROL). Turned red by a
    /// claim that lends a promised batch as any (`LinkWire::lend_slot` not asking
    /// `BoxedLinkDriver::tx_lend_promised`), which such a link refuses the room it promised.
    #[cfg(feature = "room-promises")]
    #[test]
    fn a_batch_under_its_senders_promise_is_lent_the_room_promised() {
        let link = Lender::new(64, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Sent);
        assert_eq!(
            link.promised.load(Ordering::SeqCst),
            0,
            "CONTROL: a batch with no promise is lent as any"
        );
        let promised = BatchFor {
            promised: true,
            ..FRAME
        };
        assert_eq!(send_four(&mut lend, &wire, promised), PlaceOffer::Sent);
        assert_eq!(
            link.promised.load(Ordering::SeqCst),
            1,
            "the promised batch is lent the room promised"
        );
        assert_eq!(
            link.sent_from_slot(),
            [alloc::vec![1, 2, 3, 4], alloc::vec![1, 2, 3, 4]],
            "each sent from its slot"
        );
    }

    /// A slot shorter than the batch goes back unsent and the batch is written apart, counted as
    /// a short slot's where it is a window's batch. Turned red by a claim that writes a batch
    /// into a slot that cannot hold it.
    #[cfg(feature = "transport-tx-lend")]
    #[test]
    fn a_slot_shorter_than_the_batch_goes_back_and_the_batch_is_written_apart() {
        let link = Lender::new(2, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Sent);
        assert_eq!(
            link.aborted.load(Ordering::SeqCst),
            1,
            "the short slot went back"
        );
        assert_eq!(link.as_bytes(), [alloc::vec![1, 2, 3, 4]]);
        assert!(link.sent_from_slot().is_empty());
        assert_eq!(lend.frame_counts().heap_frames, 1);
        #[cfg(feature = "transport-batching")]
        {
            let batch = BatchFor {
                kind: BatchKind::Batch,
                ..FRAME
            };
            assert_eq!(send_four(&mut lend, &wire, batch), PlaceOffer::Sent);
            let counts = lend.batch_counts();
            assert_eq!((counts.slot_frames, counts.heap_short_slot), (0, 1));
        }
    }

    /// A claim let go gives its slot back unsent, and the next claim is lent it again. Turned red
    /// by a release that keeps the slot, or one that sends it.
    #[cfg(feature = "transport-tx-lend")]
    #[test]
    fn a_claim_let_go_gives_its_slot_back_unsent() {
        let link = Lender::new(64, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert!(lend.claim(&wire, 4, FRAME));
        lend.release(&wire);
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        assert!(link.sent_from_slot().is_empty() && link.as_bytes().is_empty());
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Sent);
        assert_eq!(link.acquired.load(Ordering::SeqCst), 2);
        assert_eq!(link.sent_from_slot().len(), 1);
    }

    /// A batch claimed on a conduit other than the default one has its slot recorded on its link
    /// at that conduit's row, the row the route takes the conduit by, and is given back and sent
    /// from there. Turned red by a lender that records, gives back or sends the slot at another
    /// row than the claim's conduit's.
    #[cfg(all(feature = "transport-tx-lend", feature = "transport-qos"))]
    #[test]
    fn a_batch_claimed_on_another_conduit_is_recorded_at_that_conduits_row() {
        let link = Lender::new(64, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        let high = BatchFor {
            priority: Priority::DataHigh,
            ..FRAME
        };
        let row = usize::from(Priority::DataHigh.wire_byte());
        let default_row = usize::from(Priority::DEFAULT.wire_byte());
        assert_ne!(row, default_row);
        let held = |at: usize| route.own.batch_slots[at].holds(TxSlot(0));
        assert!(lend.claim(&wire, 4, high), "the claim is granted");
        assert!(held(row), "recorded at the claim's conduit");
        assert!(!held(default_row), "and at no other");
        lend.release(&wire);
        assert!(!held(row), "given back from there");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        assert_eq!(send_four(&mut lend, &wire, high), PlaceOffer::Sent);
        assert_eq!(
            link.sent_from_slot(),
            [alloc::vec![1, 2, 3, 4]],
            "sent as the slot"
        );
        assert!(!held(row), "the record cleared as it left");
    }

    /// A deadline of the default queue's waits, for a claim made with its frame's room.
    #[cfg(feature = "transport-tx-lend")]
    fn deadline() -> crate::tx_deadline::PushDeadline {
        let tx_queue = TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        );
        crate::tx_deadline::PushDeadline::new(false, &tx_queue)
    }

    /// A claim made with its frame's room is written in the slot its link lent with that room, in
    /// one ask, and asks for no other. Turned red by a claim that lets the slot lent with the room
    /// go and asks the link for a slot apart (`LinkWire::lend_slot` leasing through `lease_on`),
    /// which this link lends none of, so the frame is written in the place's own buffer.
    #[cfg(feature = "transport-tx-lend")]
    #[test]
    fn a_claim_made_with_its_frames_room_writes_in_the_slot_lent_with_it() {
        let link = Lender::new(64, true);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(
            lend.reserve(&wire, 4, FRAME, Some(deadline().ask())).0,
            Reserved::Claimed
        );
        assert_eq!(
            link.acquired.load(Ordering::SeqCst),
            1,
            "one slot, lent with the room"
        );
        lend.bytes()[..4].copy_from_slice(&[1, 2, 3, 4]);
        lend.began();
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Sent
        );
        assert_eq!(link.sent_from_slot(), [alloc::vec![1, 2, 3, 4]]);
        assert!(link.as_bytes().is_empty(), "nothing written apart");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 0);
    }

    /// A batch in the place's own buffer that its link cannot begin yet is kept, not lost: the
    /// offer answers `Full`, nothing reaches the link, and the claim keeps the bytes, which the
    /// offer once the link can begin them hands over whole. Turned red by an offer that hands
    /// the bytes over whether or not the link can begin them (`LinkWire::offer` through
    /// `send_wire`), which writes them at once, or by a `Full` that lets the claim go.
    #[cfg(wz_link_keeps)]
    #[test]
    fn a_batch_in_the_places_own_buffer_its_link_cannot_begin_is_kept_whole() {
        let link = Lender::new(0, false);
        link.busy.store(true, Ordering::SeqCst);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(send_four(&mut lend, &wire, FRAME), PlaceOffer::Full);
        assert!(link.as_bytes().is_empty(), "nothing reached the link");
        assert_eq!(lend.written(4), [1, 2, 3, 4], "the batch kept its bytes");
        link.busy.store(false, Ordering::SeqCst);
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Sent
        );
        assert_eq!(link.as_bytes(), [alloc::vec![1, 2, 3, 4]]);
    }

    /// A frame's room replaces the one before it, whose slot goes back as it is replaced, and a
    /// A claim made with its frame's room on a link that has none claims nothing, and the slot
    /// the link lent with that answer goes back in the same ask: the lender is left holding no
    /// slot and no claim. The CONTROL is the same link with room, whose claim holds its slot.
    /// Turned red by a slot lent with an answer of no room kept (`room_lent` not giving it back),
    /// or a claim made where the link answered no room.
    #[cfg(feature = "transport-tx-lend")]
    #[test]
    fn a_claim_whose_link_has_no_room_claims_nothing_and_gives_the_slot_back() {
        let link = Lender::new(64, true);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = LinkLend::new();
        assert_eq!(
            lend.reserve(&wire, 4, FRAME, Some(deadline().ask())).0,
            Reserved::Claimed,
            "CONTROL: room, and the slot claimed"
        );
        lend.release(&wire);
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1, "CONTROL: let go");

        link.full.store(true, Ordering::SeqCst);
        assert_eq!(
            lend.reserve(&wire, 4, FRAME, Some(deadline().ask())).0,
            Reserved::NoRoom(LinkRoom::Congested)
        );
        assert_eq!(link.acquired.load(Ordering::SeqCst), 2);
        assert_eq!(
            link.aborted.load(Ordering::SeqCst),
            2,
            "the slot lent with no room went back"
        );
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Failed,
            "no claim is left to offer"
        );
        assert!(link.sent_from_slot().is_empty() && link.as_bytes().is_empty());
    }

    /// A window's batch open in the slot of a link that leaves the session is taken off it: copied
    /// into the place's own bytes, the slot given back, counted moved, and handed over as bytes;
    /// a link that did not lend the batch's slot takes nothing off it. Turned red by a move that
    /// keeps the slot lent, sends it on the leaving link, or takes a batch off a link that did not
    /// lend it.
    #[cfg(all(
        feature = "transport-tx-lend",
        feature = "transport-batching",
        feature = "session-unicast"
    ))]
    #[test]
    fn a_batch_open_in_a_leaving_links_slot_moves_to_the_places_own_bytes() {
        let other_link = Lender::new(64, false);
        let other = group(&other_link);
        let link = Lender::new(64, false);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let batch = BatchFor {
            kind: BatchKind::Batch,
            ..FRAME
        };
        let mut lend = LinkLend::new();
        assert!(lend.claim(&wire, 4, batch), "the claim is granted");
        lend.bytes()[..4].copy_from_slice(&[1, 2, 3, 4]);
        lend.began();
        assert!(
            lend.move_off(other.route().own, 4, route.tx),
            "CONTROL: the batch is still the claim's"
        );
        assert_eq!(
            link.aborted.load(Ordering::SeqCst),
            0,
            "CONTROL: a link that did not lend the slot takes nothing off it"
        );
        assert!(lend.move_off(route.own, 4, route.tx));
        assert_eq!(
            link.aborted.load(Ordering::SeqCst),
            1,
            "the slot went back with its link"
        );
        assert_eq!(lend.written(4), [1, 2, 3, 4], "the batch kept its bytes");
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Sent
        );
        assert_eq!(link.as_bytes(), [alloc::vec![1, 2, 3, 4]]);
        assert!(link.sent_from_slot().is_empty(), "nothing left in a slot");
        assert_eq!(lend.batch_counts().moved_to_heap, 1);
    }
}

/// An Init that reaches a session outside the step that awaits it merges none of its extensions,
/// as it records none of its facts: here an InitAck at patch level 0, under
/// `handshake-stray-message = fail`, which lets it through to the session past its establishment.
#[cfg(all(
    wz_frame_admission,
    feature = "codec-init-body",
    feature = "codec-open-body",
    not(feature = "tx-lend-only")
))]
mod stray_init {
    use alloc::sync::Arc;

    use super::{params, BoxedLinkDriver, CountingLink, NoEntropy, PlainRuntime, StillClock};
    use crate::drive::{dispatch_datagram, step_session, DatagramReader, SessionEngine};
    use crate::driver_loop::{DriverLoopOutcome, IterationEvent};
    use crate::extpatch::{CURRENT_PATCH, NO_PATCH};
    use crate::policy::HandshakeStrayMessage;
    use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastState as S};
    use wz_codecs::wire_const::{
        FLAG_T_INIT_A, FLAG_T_OPEN_A, PROTOCOL_VERSION, T_MID_INIT, T_MID_OPEN,
    };

    type Actions = super::SessionLinkActions<PlainRuntime, StillClock>;
    type Machine = SessionEngine<PlainRuntime, StillClock>;

    /// A dialled session under `handshake-stray-message = fail`, taken through `steps` of its
    /// machine; `None` where the build's domain leaves the value out.
    fn failing_after(steps: impl IntoIterator<Item = E>) -> Option<(Arc<Actions>, Machine)> {
        let mut params = params();
        params
            .policy
            .select_handshake_stray_message(HandshakeStrayMessage::Fail)
            .ok()?;
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(CountingLink::default());
        let actions = Actions::new_generic(sink, params, StillClock).expect("the heap has room");
        let mut engine =
            crate::drive::new_session_engine::<PlainRuntime, StillClock>(&actions, NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in steps {
            step_session(&mut engine, event, &mut crate::driver_loop::Unread);
        }
        Some((actions, engine))
    }

    /// An InitAck that names a 2-byte zid and carries a 3-byte cookie and no patch extension: a
    /// peer at patch level 0.
    const INIT_ACK: [u8; 9] = [
        T_MID_INIT | FLAG_T_INIT_A,
        PROTOCOL_VERSION,
        0x12,
        0xAA,
        0xBB,
        0x03,
        0x01,
        0x02,
        0x03,
    ];

    /// An OpenAck with a lease of 5 ms and an initial SN of 10.
    const OPEN_ACK: [u8; 3] = [T_MID_OPEN | FLAG_T_OPEN_A, 5, 10];

    /// `message` delivered to the session, and whether the machine was stepped with it, `None`
    /// where no outcome was told.
    fn deliver(actions: &Actions, engine: &mut Machine, message: &[u8]) -> Option<bool> {
        let mut reader = DatagramReader::default();
        let mut advanced = None;
        dispatch_datagram(
            message,
            crate::drive::ReadFor::new(actions, actions.kernel_peer()),
            engine,
            &mut reader,
            0,
            &mut |event: IterationEvent<'_, '_>| {
                if let IterationEvent::Poll(outcome) = event {
                    advanced = Some(matches!(outcome, DriverLoopOutcome::AdvancedFsm));
                }
            },
        );
        advanced
    }

    /// Each capability an Init's extensions merge, set as a session that negotiated it holds it:
    /// `INIT_ACK` offers none of them, so a merge of it takes each one off.
    fn negotiated_everything(actions: &Actions) {
        actions.fact_negotiated_patch(|slot| *slot = Some(CURRENT_PATCH));
        #[cfg(feature = "transport-qos")]
        actions.fact_is_qos(|slot| *slot = true);
        #[cfg(all(feature = "session-extcompression", feature = "transport-compression"))]
        actions.fact_is_compression(|slot| *slot = true);
        #[cfg(all(feature = "session-extshm", feature = "transport-shm"))]
        actions.fact_is_shm(|slot| *slot = true);
    }

    /// Whether each capability `negotiated_everything` set is still held, by name.
    fn still_negotiated(actions: &Actions) -> alloc::vec::Vec<(&'static str, bool)> {
        // Mutable for the capabilities a build negotiates beside the patch level.
        #[cfg_attr(
            not(any(
                feature = "transport-qos",
                all(feature = "session-extcompression", feature = "transport-compression"),
                all(feature = "session-extshm", feature = "transport-shm")
            )),
            allow(unused_mut)
        )]
        let mut held = alloc::vec![(
            "patch",
            actions.fact_negotiated_patch(|slot| *slot) == Some(CURRENT_PATCH)
        )];
        #[cfg(feature = "transport-qos")]
        held.push(("qos", actions.fact_is_qos(|slot| *slot)));
        #[cfg(all(feature = "session-extcompression", feature = "transport-compression"))]
        held.push(("compression", actions.fact_is_compression(|slot| *slot)));
        #[cfg(all(feature = "session-extshm", feature = "transport-shm"))]
        held.push(("shm", actions.fact_is_shm(|slot| *slot)));
        held
    }

    /// The InitAck the step awaits merges every extension of it, taking each capability it does
    /// not offer off (the CONTROL, which shows each merge reads it); the same InitAck reaching the
    /// established session is taken by no step, ends nothing and merges nothing, so the session
    /// keeps every capability and the patch level it negotiated. Turned red by any merge of an
    /// Init the step does not take (`crate::link_step`).
    #[test]
    fn an_init_ack_past_the_establishment_merges_none_of_its_extensions() {
        let Some((actions, mut engine)) = failing_after([E::OutboundStart, E::LinkOpened]) else {
            return;
        };
        assert_eq!(engine.get_current_state(), S::SentInitSyn);
        negotiated_everything(&actions);
        deliver(&actions, &mut engine, &INIT_ACK);
        assert_eq!(
            actions.fact_negotiated_patch(|slot| *slot),
            Some(NO_PATCH),
            "CONTROL: the InitAck its step awaits caps the level at the peer's"
        );
        for (capability, held) in still_negotiated(&actions).into_iter().skip(1) {
            assert!(!held, "CONTROL: the awaited InitAck merges {capability}");
        }

        let Some((actions, mut engine)) = failing_after([
            E::OutboundStart,
            E::LinkOpened,
            E::InitAckReceived,
            E::OpenAckReceived,
        ]) else {
            return;
        };
        assert_eq!(engine.get_current_state(), S::Established);
        negotiated_everything(&actions);
        assert_eq!(
            deliver(&actions, &mut engine, &INIT_ACK),
            Some(false),
            "no step of the machine awaits the InitAck"
        );
        assert_eq!(
            engine.get_current_state(),
            S::Established,
            "CONTROL: under fail the InitAck ends nothing"
        );
        for (capability, held) in still_negotiated(&actions) {
            assert!(held, "the session keeps the {capability} it negotiated");
        }
    }

    /// The OpenAck the step awaits establishes the session, its lease and its initial SN taken
    /// (the CONTROL); the same OpenAck reaching the established session is taken by no step, so
    /// neither the lease nor the RX baseline moves and a frame already delivered stays a
    /// duplicate. Turned red by an OpenAck admitted where no step awaits one
    /// (`crate::link_step`).
    #[test]
    fn an_open_ack_past_the_establishment_takes_nothing() {
        let lease = |actions: &Actions| actions.fact_peer_open_lease_ms(|slot| *slot);
        let awaiting = [E::OutboundStart, E::LinkOpened, E::InitAckReceived];
        let Some((actions, mut engine)) = failing_after(awaiting) else {
            return;
        };
        assert_eq!(engine.get_current_state(), S::GotInitAck);
        let unseeded = actions.kernel_peer().gates().row();
        assert_eq!(deliver(&actions, &mut engine, &OPEN_ACK), Some(true));
        assert_eq!(engine.get_current_state(), S::Established, "CONTROL");
        assert_eq!(lease(&actions), Some(5), "CONTROL: its lease is taken");
        assert_ne!(
            actions.kernel_peer().gates().row(),
            unseeded,
            "CONTROL: its initial SN seeds"
        );

        let Some((actions, mut engine)) =
            failing_after(awaiting.into_iter().chain([E::OpenAckReceived]))
        else {
            return;
        };
        assert_eq!(engine.get_current_state(), S::Established);
        assert_eq!(deliver(&actions, &mut engine, &OPEN_ACK), Some(false));
        assert_eq!(engine.get_current_state(), S::Established);
        assert_eq!(lease(&actions), None, "no lease is taken");
        assert_eq!(
            actions.kernel_peer().gates().row(),
            unseeded,
            "the baseline is not moved"
        );
    }
}

/// A JOIN and a transport OAM, which a unicast session has no use for, as zenoh's established
/// receive reads them (`io/zenoh-transport/src/unicast/universal/rx.rs` @
/// `Message handling`): one read whole on an established session is read past, and one that does not
/// decode, or that reaches the establishment, ends the link for a framing error.
// Asked for no handshake codec: a build that reads none reads these messages by the same rule.
#[cfg(all(
    wz_frame_admission,
    feature = "codec-push",
    feature = "rx-push",
    not(feature = "tx-lend-only")
))]
mod no_unicast_use {
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use super::{bundle, NoEntropy, PlainRuntime, StillClock};
    use crate::drive::{dispatch_datagram, step_session, DatagramReader, SessionEngine};
    use crate::driver_loop::IterationEvent;
    use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastState as S};
    #[cfg(feature = "codec-join")]
    use wz_codecs::wire_const::FLAG_T_JOIN_S;
    use wz_codecs::wire_const::{FLAG_T_FRAME_R, FLAG_T_Z, T_MID_FRAME, T_MID_JOIN, T_MID_OAM};

    /// The S flag of a JOIN's header (`_Z_FLAG_T_JOIN_S`, 1<<6), which only a build with the
    /// JOIN's codec names: a build without it still writes a JOIN, to see the link end on it
    /// (`a_join_a_build_cannot_read_ends_the_link`).
    #[cfg(not(feature = "codec-join"))]
    const FLAG_T_JOIN_S: u8 = 0x40;

    type Actions = super::SessionLinkActions<PlainRuntime, StillClock>;
    type Machine = SessionEngine<PlainRuntime, StillClock>;

    /// The steps that take a dialled session to Established.
    const ESTABLISHED: [E; 4] = [
        E::OutboundStart,
        E::LinkOpened,
        E::InitAckReceived,
        E::OpenAckReceived,
    ];

    /// A session taken through `steps` of its machine.
    fn after(steps: &[E]) -> (Arc<Actions>, Machine) {
        let (actions, _link) = bundle();
        let mut engine =
            crate::drive::new_session_engine::<PlainRuntime, StillClock>(&actions, NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        for event in steps {
            step_session(&mut engine, *event, &mut crate::driver_loop::Unread);
        }
        (actions, engine)
    }

    /// `datagram` read by a session taken through `steps`: the state it is left in, how many
    /// records the session's sink was handed, and the link's last receipt.
    fn read(steps: &[E], datagram: &[u8]) -> (S, usize, Option<u64>) {
        let (actions, mut engine) = after(steps);
        let mut records = 0;
        dispatch_datagram(
            datagram,
            crate::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut DatagramReader::default(),
            7_000,
            &mut |event: IterationEvent<'_, '_>| {
                records += usize::from(matches!(event, IterationEvent::InPlace(_)));
            },
        );
        (
            engine.get_current_state(),
            records,
            actions.link.fact_last_inbound_at(|slot| *slot),
        )
    }

    /// Each transport OAM by its body's encoding (a unit, a z64, a byte string), then one whose
    /// chain holds the QoS extension, mandatory and defined for it, and one whose chain holds an
    /// extension nobody defines, not mandatory.
    fn oams() -> Vec<Vec<u8>> {
        Vec::from([
            Vec::from([T_MID_OAM, 0x01]),
            Vec::from([T_MID_OAM | 0x20, 0x01, 0x05]),
            Vec::from([T_MID_OAM | 0x40, 0x01, 0x02, 0xAB, 0xCD]),
            Vec::from([T_MID_OAM | FLAG_T_Z, 0x01, 0x31, 0x05]),
            Vec::from([
                T_MID_OAM | FLAG_T_Z | 0x20,
                0x01,
                0x42,
                0x02,
                0xAB,
                0xCD,
                0x05,
            ]),
        ])
    }

    /// A JOIN of a peer with a 4-byte zid, its sizes and its lease of 10 s, with no chain, then
    /// with the QoS extension (mandatory, the eight pairs of sequence numbers).
    fn joins() -> Vec<Vec<u8>> {
        let body = [
            0x09, 0x31, 0xA0, 0xA1, 0xA2, 0xA3, 0x00, 0x00, 0x10, 0x90, 0x4E, 0x07, 0x09,
        ];
        let plain = [&[T_MID_JOIN | FLAG_T_JOIN_S][..], &body].concat();
        let qos = [
            &[T_MID_JOIN | FLAG_T_JOIN_S | FLAG_T_Z][..],
            &body,
            &[0x51, 0x10],
            &[0x01; 16],
        ]
        .concat();
        Vec::from([plain, qos])
    }

    /// The messages this build reads that a unicast session has no use for.
    fn messages() -> Vec<Vec<u8>> {
        let mut messages = oams();
        if cfg!(feature = "codec-join") {
            messages.extend(joins());
        }
        messages
    }

    /// A reliable `Frame` at SN 1 that carries one put.
    fn frame() -> Vec<u8> {
        let push = crate::push_build::build_push_literal("a/1", b"v")
            .expect("a literal put")
            .encode_to_vec();
        [&[T_MID_FRAME | FLAG_T_FRAME_R, 0x01][..], &push].concat()
    }

    /// An established session reads past each of them to the `Frame` behind it in the batch,
    /// whose record it hands its sink. CONTROL: the `Frame` alone hands the one record. Turned red
    /// by a message that ends the link, or one that ends the walk of its batch.
    #[test]
    fn an_established_session_reads_past_it_to_the_frame_behind_it() {
        let frame = frame();
        assert_eq!(
            read(&ESTABLISHED, &frame),
            (S::Established, 1, Some(7_000)),
            "CONTROL"
        );
        for message in messages() {
            let batch = [&message[..], &frame].concat();
            assert_eq!(
                read(&ESTABLISHED, &batch),
                (S::Established, 1, Some(7_000)),
                "{message:02x?}"
            );
        }
    }

    /// One read past is a sign of the peer's life: it stamps the link's last receipt, as each
    /// batch zenoh reads renews the lease before its messages are read
    /// (`io/zenoh-transport/src/unicast/universal/link.rs` @ `lease_tracker.reset();`) and each
    /// message zenoh-pico decodes marks its peer heard
    /// (`vendor/zenoh-pico/src/transport/unicast/rx.c` @ `peer->common._received = true;`). The
    /// session's clock stands at 0. Turned red by a message read past that stamps nothing.
    #[test]
    fn one_read_past_keeps_the_peers_lease() {
        assert_eq!(read(&ESTABLISHED, &[]).2, None, "CONTROL: nothing received");
        for message in messages() {
            assert_eq!(
                read(&ESTABLISHED, &message),
                (S::Established, 0, Some(0)),
                "{message:02x?}"
            );
        }
    }

    /// One cut short anywhere, an OAM of the reserved encoding, and one whose chain holds a
    /// mandatory extension it does not define do not decode, as upstream's read of each fails
    /// (`commons/zenoh-codec/src/common/extension.rs` @ `if u.is_mandatory() {`), and end the link.
    /// Turned red by a read that takes any of them as whole.
    #[test]
    fn one_that_does_not_decode_ends_the_link() {
        let mut broken = Vec::new();
        for message in messages() {
            broken.extend((1..message.len()).map(|cut| message[..cut].to_vec()));
            // The chain, where it has none, made of one mandatory unit extension of id 0xE.
            if message[0] & FLAG_T_Z == 0 && message[0] & 0x1F == T_MID_JOIN {
                let mut mandatory = message;
                mandatory[0] |= FLAG_T_Z;
                mandatory.push(0x1E);
                broken.push(mandatory);
            }
        }
        broken.push(Vec::from([T_MID_OAM | FLAG_T_Z, 0x01, 0x1E]));
        broken.push(Vec::from([T_MID_OAM | 0x60, 0x01]));
        for message in broken {
            assert_eq!(read(&ESTABLISHED, &message).0, S::Closing, "{message:02x?}");
        }
    }

    /// A JOIN whose role bits name none of the three does not decode, as upstream's read of it
    /// fails (`commons/zenoh-codec/src/transport/join.rs` @ `_ => return Err(DidntRead),`), and
    /// ends the link. CONTROL: the same JOIN of each role is read past. Turned red by a role the
    /// read does not judge.
    #[cfg(feature = "codec-join")]
    #[test]
    fn a_join_of_no_role_ends_the_link() {
        for join in joins() {
            for (role, state) in [
                (0b00, S::Established),
                (0b01, S::Established),
                (0b10, S::Established),
                (0b11, S::Closing),
            ] {
                let mut join = join.clone();
                join[2] = (join[2] & !0b11) | role;
                assert_eq!(read(&ESTABLISHED, &join).0, state, "{join:02x?}");
            }
        }
    }

    /// An Init whose role bits name none of the three does not decode, as upstream's read of it
    /// fails (`commons/zenoh-codec/src/transport/init.rs` @ `_ => return Err(DidntRead),`), and
    /// ends the attempt at the step that awaits it: the InitAck a dialled session awaits and the
    /// InitSyn an accepting one does. CONTROL: the same Init of each role takes the session to
    /// its next step. Turned red by a role the read does not judge, which the session would keep
    /// of its peer as no role at all.
    #[cfg(all(feature = "codec-init-body", feature = "codec-open-body"))]
    #[test]
    fn an_init_of_no_role_ends_the_attempt() {
        use wz_codecs::wire_const::{FLAG_T_INIT_A, T_MID_INIT};
        let ack = [
            T_MID_INIT | FLAG_T_INIT_A,
            0x09,
            0x10,
            0xAA,
            0xBB,
            0x03,
            0x01,
            0x02,
            0x03,
        ];
        let awaited = [
            (&ESTABLISHED[..2], Vec::from(ack), S::GotInitAck),
            #[cfg(feature = "session-unicast-accept")]
            (
                &[E::InboundStart][..],
                Vec::from([T_MID_INIT, 0x09, 0x10, 0xAA, 0xBB]),
                S::SentInitAck,
            ),
        ];
        for (steps, init, next) in awaited {
            for (role, state) in [(0b00, next), (0b01, next), (0b10, next), (0b11, S::Closing)] {
                let mut init = init.clone();
                init[2] |= role;
                assert_eq!(read(steps, &init).0, state, "{init:02x?}");
            }
        }
    }

    /// In the establishment, where each step takes one message and no other, a whole one ends the
    /// attempt, as zenoh's handshake refuses it
    /// (`io/zenoh-transport/src/unicast/establishment/open.rs` @
    /// `"Received an invalid message in response to an InitSyn on {}: {:?}",`). Turned red by a
    /// message read past whatever state the session is in.
    #[test]
    fn one_that_reaches_the_establishment_ends_the_attempt() {
        for message in messages() {
            for steps in [&ESTABLISHED[..2], &ESTABLISHED[..3]] {
                assert_eq!(read(steps, &message).0, S::Closing, "{message:02x?}");
            }
            #[cfg(feature = "session-unicast-accept")]
            assert_eq!(
                read(&[E::InboundStart], &message).0,
                S::Closing,
                "{message:02x?}"
            );
        }
    }

    /// A build without the JOIN's codec cannot read where one ends, so it takes a JOIN as it takes
    /// an id it does not know. Turned red by a JOIN read past at an extent nothing read.
    #[cfg(not(feature = "codec-join"))]
    #[test]
    fn a_join_a_build_cannot_read_ends_the_link() {
        for join in joins() {
            assert_eq!(read(&ESTABLISHED, &join).0, S::Closing, "{join:02x?}");
        }
    }
}

/// The build's key table negotiated on a dialled session's handshake (`crate::extkeytable`): its
/// InitSyn announces the build's digest, and the InitAck its step awaits decides whether a put
/// names a key of the table by its id on the link.
#[cfg(all(
    feature = "static-key-ids",
    wz_frame_admission,
    feature = "codec-init-body",
    feature = "codec-open-body",
    not(feature = "tx-lend-only")
))]
mod key_table_negotiation {
    use alloc::sync::Arc;
    use alloc::vec::Vec;

    use super::{params, BoxedLinkDriver, CountingLink, NoEntropy, PlainRuntime, StillClock};
    use crate::drive::{dispatch_datagram, step_session, DatagramReader, SessionEngine};
    use crate::driver_loop::IterationEvent;
    use crate::extkeytable::{encode_key_table_ext, OWN_DIGEST};
    use crate::inbound::ExtChainRead;
    use crate::named_key::NamedKey;
    use crate::session_fsm_unicast::{SessionFsmUnicastEvent as E, SessionFsmUnicastState as S};

    type Actions = super::SessionLinkActions<PlainRuntime, StillClock>;
    type Machine = SessionEngine<PlainRuntime, StillClock>;

    /// A dialled session that sent its InitSyn and awaits the InitAck, and its link.
    fn awaiting_init_ack() -> (Arc<Actions>, Machine, Arc<CountingLink>) {
        let link = Arc::new(CountingLink::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions = Actions::new_generic(sink, params(), StillClock).expect("the heap has room");
        let mut engine =
            crate::drive::new_session_engine::<PlainRuntime, StillClock>(&actions, NoEntropy);
        engine.initialize().unwrap_or_else(|never| match never {});
        step_session(
            &mut engine,
            E::OutboundStart,
            &mut crate::driver_loop::Unread,
        );
        step_session(&mut engine, E::LinkOpened, &mut crate::driver_loop::Unread);
        assert_eq!(engine.get_current_state(), S::SentInitSyn);
        (actions, engine, link)
    }

    /// The InitAck of a peer that announces `digest`, or no table at all (a stock peer, or a wz
    /// node built without one), answering `actions`' InitSyn with the sizes it advertised.
    fn init_ack(actions: &Actions, digest: Option<u64>) -> Vec<u8> {
        use crate::handshake_encode::{encode_init_with_caps, InitCaps};
        let mut peer = params();
        peer.zid = crate::session_zid::SessionZid::from_array([0x0C; 4]);
        let caps = InitCaps {
            batch_size: actions.own_batch_advertisement(),
            ..InitCaps::of(&peer)
        };
        let chain: Vec<_> = digest.map(encode_key_table_ext).into_iter().collect();
        encode_init_with_caps(&peer, caps, true, chain.as_slice().into(), Some(&[1, 2, 3]))
            .expect("the InitAck encodes")
    }

    /// The datagram `wire` delivered to the session.
    fn deliver(actions: &Actions, engine: &mut Machine, wire: &[u8]) {
        let mut reader = DatagramReader::default();
        dispatch_datagram(
            wire,
            crate::drive::ReadFor::new(actions, actions.kernel_peer()),
            engine,
            &mut reader,
            0,
            &mut |_: IterationEvent<'_, '_>| {},
        );
    }

    /// The InitSyn announces the build's digest; an InitAck announcing the same table agrees it,
    /// and a put's key the session names whole is then named by its id in the table on the link.
    /// An InitAck announcing another table, and one announcing none, agree nothing, and the key is
    /// sent whole as without the table; a key the session names by a declaration keeps it on
    /// every link. The CONTROL is the InitAck's admission, read off the patch level it caps.
    /// Turned red by an agreement read off the announcement's presence, by a table id named on a
    /// link whose peer did not announce the table, or by an InitSyn that announces none.
    #[test]
    fn a_put_names_the_tables_id_only_on_a_link_whose_peer_announced_the_same_table() {
        let own = OWN_DIGEST.expect("the crate's tests are built with the fixture's keys");
        let whole = NamedKey::literal("built/rig").expect("a key");
        let by_id = NamedKey::by_key_table("built/rig").expect("the fixture lists it");
        assert_ne!(whole.wire(), by_id.wire(), "CONTROL: two names of the key");
        let declared = crate::wire_key::MappedId::new(7)
            .and_then(|id| NamedKey::under("built/rig", crate::named_key::Prefix::of(id, "built/")))
            .expect("a declared key");
        for (announced, agreed, case) in [
            (Some(own), true, "the same table"),
            (Some(own.wrapping_add(1)), false, "another table"),
            (None, false, "no table"),
        ] {
            let (actions, mut engine, link) = awaiting_init_ack();
            let init_syn = link.frames.lock().expect("no write panicked")[0].clone();
            let (sent, _) = crate::inbound::parse_inbound_consuming(&init_syn).expect("decodes");
            assert_eq!(
                sent.control_chain().key_table_digest(),
                Some(own),
                "{case}: the InitSyn announces the build's table"
            );
            assert!(!actions.key_table_agreed(), "{case}: nothing agreed yet");
            assert_eq!(actions.named_by_key_table(whole), whole, "{case}");
            deliver(&actions, &mut engine, &init_ack(&actions, announced));
            assert_eq!(
                actions.fact_negotiated_patch(|slot| *slot),
                Some(crate::extpatch::NO_PATCH),
                "{case}: CONTROL: the InitAck its step awaits was admitted"
            );
            assert_eq!(actions.key_table_agreed(), agreed, "{case}");
            assert_eq!(
                actions.named_by_key_table(whole),
                if agreed { by_id } else { whole },
                "{case}"
            );
            assert_eq!(actions.named_by_key_table(declared), declared, "{case}");
            assert_eq!(
                actions.named_by_key_table(NamedKey::literal("demo/x").expect("a key")),
                NamedKey::literal("demo/x").expect("a key"),
                "{case}: a key the table does not list goes whole"
            );
        }
    }

    /// What the receive tells the session's readers after each message: once the InitAck's step is
    /// reported, how the link reads the table as the step left it, agreed for an InitAck that
    /// announced the build's own table and not for one that announced another or none. The CONTROL
    /// is the step's own report before it. Turned red by a receive that tells the readers nothing
    /// (`drive::control_unit`), or tells them before the step's report or other than the session
    /// holds it.
    #[test]
    fn the_receive_tells_its_readers_how_the_handshake_left_the_link_reading_the_table() {
        use crate::driver_loop::{DriverLoopOutcome, KeyTableReading};

        /// What the readers were told, as far as the table is concerned.
        #[derive(Debug, PartialEq)]
        enum Told {
            Stepped,
            Reading(KeyTableReading),
            Other,
        }

        let own = OWN_DIGEST.expect("the crate's tests are built with the fixture's keys");
        for (announced, agreed, case) in [
            (Some(own), true, "the same table"),
            (Some(own.wrapping_add(1)), false, "another table"),
            (None, false, "no table"),
        ] {
            let (actions, mut engine, _link) = awaiting_init_ack();
            let mut told = Vec::new();
            let mut reader = DatagramReader::default();
            dispatch_datagram(
                &init_ack(&actions, announced),
                crate::drive::ReadFor::new(&actions, actions.kernel_peer()),
                &mut engine,
                &mut reader,
                0,
                &mut |event: IterationEvent<'_, '_>| {
                    told.push(match event {
                        IterationEvent::Poll(DriverLoopOutcome::AdvancedFsm) => Told::Stepped,
                        IterationEvent::KeyTable(reading) => Told::Reading(reading),
                        _ => Told::Other,
                    })
                },
            );
            told.retain(|told| *told != Told::Other);
            assert_eq!(
                told,
                [
                    Told::Stepped,
                    Told::Reading(KeyTableReading::of_agreement(agreed))
                ],
                "{case}"
            );
            assert_eq!(actions.key_table_agreed(), agreed, "{case}");
        }
    }

    /// An acceptor holds nothing of the table between its InitAck and the OpenSyn: the agreement
    /// its InitSyn made rides the cookie it mints, the InitAck lets it go, and the OpenSyn's
    /// echo of that cookie puts it back. A cookie minted where the peer did not agree, its
    /// agreement's byte turned to say it did, is refused under the cookie's tag, and the table
    /// stays unagreed. The CONTROL is the agreement's byte in each cookie. Turned red by a
    /// cookie that does not carry the agreement (`negotiated_extensions`), by a release that
    /// keeps it (`offered_extensions`), or by a rebuild that does not restore it
    /// (`install_negotiated`).
    #[cfg(all(
        feature = "session-unicast-accept",
        feature = "accept-cookie",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    #[test]
    fn an_acceptor_carries_the_tables_agreement_in_its_cookie_and_refuses_a_forged_one() {
        use crate::accept_cookie::{encode_accept_cookie, COOKIE_TAG_BYTES};
        use crate::accept_state::KeyTableAcceptState;
        let own = OWN_DIGEST.expect("the crate's tests are built with the fixture's keys");
        let (actions, _link) = super::bundle();
        let peer = crate::session_zid::SessionZid::from_array([0x0C; 4]);
        let mint = |actions: &Actions| {
            let state = actions.accept_cookie_state(peer, 7);
            let cookie =
                encode_accept_cookie(actions.params.cookie_signing_key.signing_key(), &state)
                    .expect("the cookie mints");
            (state.negotiated.key_table, cookie)
        };
        // The agreement is the last byte of the extension states, before the one byte of an
        // absent multilink member and the tag.
        let agreement_at = |cookie: &[u8]| cookie.len() - COOKIE_TAG_BYTES - 2;
        let echo = |actions: &Actions, cookie: Vec<u8>| {
            actions.fact_inbound_opensyn_cookie(|slot| *slot = Some(cookie));
            actions.restore_accept_state_from_cookie()
        };

        actions.admit_peer_key_table(Some(own.wrapping_add(1)));
        let (carried, cookie) = mint(&actions);
        assert_eq!(carried, KeyTableAcceptState(false));
        let at = agreement_at(&cookie);
        assert_eq!(cookie[at], 0, "CONTROL: the byte of an agreement not made");
        let mut forged = cookie;
        forged[at] = 1;
        assert!(!echo(&actions, forged), "a forged cookie is refused");
        assert!(!actions.key_table_agreed(), "and agrees nothing");

        actions.admit_peer_key_table(OWN_DIGEST);
        let (carried, cookie) = mint(&actions);
        assert_eq!(carried, KeyTableAcceptState(true));
        assert_eq!(
            cookie[agreement_at(&cookie)],
            1,
            "CONTROL: the byte of the agreement"
        );
        actions.install_negotiated(actions.offered_extensions());
        assert!(
            !actions.key_table_agreed(),
            "the InitAck lets the agreement go"
        );
        assert!(echo(&actions, cookie), "the cookie it minted is admitted");
        assert!(actions.key_table_agreed(), "and puts the agreement back");
    }

    /// A reopen forgets the table the last peer agreed: the next peer has announced nothing yet,
    /// so a put names its key whole until that peer's handshake agrees the table again. The
    /// CONTROL is the agreement before the reopen. Turned red by a `reset_for_reopen` that keeps
    /// `key_table_agreed`, which names a table id to a peer whose table is unknown.
    #[cfg(feature = "session-reconnect")]
    #[test]
    fn a_reopen_forgets_the_table_its_last_peer_agreed() {
        let (actions, _engine, _link) = awaiting_init_ack();
        actions.admit_peer_key_table(OWN_DIGEST);
        assert!(actions.key_table_agreed(), "CONTROL: the peer agreed");
        actions.reset_for_reopen(actions.kernel_peer());
        assert!(!actions.key_table_agreed());
        let whole = NamedKey::literal("built/rig").expect("a key");
        assert_eq!(actions.named_by_key_table(whole), whole);
    }
}

/// A link-state list sent from its encoded bytes (`SessionLinkActions::send_linkstate_list`),
/// held to the owned OAM of the same list sent as a message, by the frames a link is handed. What
/// the link's egress gate is asked of it is read beside the gate's other sends (`egress_gate`).
#[cfg(all(
    feature = "codec-linkstate",
    feature = "codec-push",
    not(feature = "tx-lend-only")
))]
mod linkstate_list_send {
    use alloc::vec::Vec;

    use sce_forge_runtime::codec::SceCursor;

    use super::{established_bundle, CountingLink};
    use crate::linkstate_oam::build_linkstate_oam_owned;
    use crate::network_message::NetworkMessage;
    use crate::transport_profile::owned::LinkstateListOwned;

    /// A list of two entries, each `options=0 / psid / sn=0 / links_len=0`.
    const LIST: [u8; 9] = [0x02, 0x00, 0x01, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00];

    fn frames(link: &CountingLink) -> Vec<Vec<u8>> {
        link.frames.lock().expect("no write panicked").clone()
    }

    /// The list sent from its bytes hands the link the frames the owned OAM of that list hands
    /// it. The CONTROL is that the owned send reached its link. Turned red by a send from the
    /// bytes that writes another message, takes another band or reliability, or writes nothing.
    #[test]
    fn a_list_sent_from_its_bytes_is_framed_as_its_owned_message_is() {
        let (by_message, message_link) = established_bundle();
        let list = LinkstateListOwned::decode(&mut SceCursor::new(&LIST)).expect("a list");
        let oam = build_linkstate_oam_owned(&list).expect("the carrier builds");
        assert_eq!(
            by_message.send_network_message(NetworkMessage::Oam(oam), true, false),
            Ok(())
        );
        // A batching link holds a message that is not express until its window is flushed.
        #[cfg(feature = "transport-batching")]
        assert_eq!(by_message.batch_flush(), Ok(()));
        let owned = frames(&message_link);
        assert!(!owned.is_empty(), "CONTROL: the owned message was written");

        let (by_bytes, bytes_link) = established_bundle();
        assert_eq!(by_bytes.send_linkstate_list(&LIST, true), Ok(()));
        #[cfg(feature = "transport-batching")]
        assert_eq!(by_bytes.batch_flush(), Ok(()));
        assert_eq!(frames(&bytes_link), owned);
    }
}

/// A session's own senders pacing their link's window (`SessionLinkActions::pace_link_window`), on a
/// clock the test moves.
#[cfg(all(
    feature = "paced-window",
    feature = "codec-push",
    target_has_atomic = "ptr"
))]
mod paced_window {
    use super::*;

    /// An established session of `link` whose window batches, over a clock of its own, which comes
    /// back beside it; `state` is asked of the session before it is established.
    fn paced(
        link: &Arc<CountingLink>,
        params: SessionInitParams,
        state: impl FnOnce(&SessionLinkActions<PlainRuntime, HandClock>),
    ) -> (
        Arc<SessionLinkActions<PlainRuntime, HandClock>>,
        Arc<AtomicU64>,
    ) {
        // A session that writes in lent slots alone sends through one.
        link.lends
            .store(cfg!(feature = "tx-lend-only"), Ordering::SeqCst);
        let now_us = Arc::new(AtomicU64::new(1_000_000));
        let actions = SessionLinkActions::<PlainRuntime, HandClock>::new_generic(
            sink_of(link),
            params,
            HandClock(Arc::clone(&now_us)),
        )
        .expect("the heap has room");
        state(&actions);
        actions.enter_established();
        (actions, now_us)
    }

    /// The payload of the `n`th put, which no other put and no header byte repeats.
    fn payload(n: u8) -> alloc::vec::Vec<u8> {
        vec![0xE0 | n; 4]
    }

    /// Whether the write `at` of `link` carries the payload of put `n`.
    fn carries(link: &CountingLink, at: usize, n: u8) -> bool {
        let want = payload(n);
        link.frames.lock().expect("no write panicked")[at]
            .windows(want.len())
            .any(|bytes| bytes == want.as_slice())
    }

    /// An unbatched link takes no paced window: the wake it is handed is never called, and a
    /// stream's put at the quiet floor, which a paced window holds, leaves at once. Turned red by
    /// a `TxConduits::pace` that paces an unbatched link.
    #[cfg(feature = "link-settings")]
    #[test]
    fn an_unbatched_link_takes_no_paced_window() {
        let link = Arc::new(CountingLink::default());
        let mut params = params();
        params.tx_queue.batching = true;
        let (actions, now_us) = paced(&link, params, |actions| actions.state_unbatched());
        let woken = Arc::new(AtomicUsize::new(0));
        let wake = {
            let woken = Arc::clone(&woken);
            Arc::new(move || {
                woken.fetch_add(1, Ordering::SeqCst);
            })
        };
        actions.pace_link_window(wake);
        let writes = || link.written.load(Ordering::SeqCst);
        let before = writes();
        for n in 0..3 {
            assert_eq!(
                actions.send_push_literal("home/paced", &payload(n), true),
                Ok(())
            );
            now_us.fetch_add(crate::link::SENDER_QUIET_FLOOR_US, Ordering::SeqCst);
        }
        assert_eq!(writes() - before, 3, "each put at once");
        assert_eq!(woken.load(Ordering::SeqCst), 0, "nothing owed to a wake");
        assert!(!actions.flush_paced());
    }

    /// A sender past the quiet floor writes the paced window itself only where the link received
    /// something since its last write, a turn of a conversation, or the batching time limit has
    /// passed since it: a one-way stream's puts at the floor are held for the thread the wake
    /// wakes, and leave together. Turned red by a sender that writes at the floor alone
    /// (`TxConduits::paced_may_write`), a receipt the window does not count
    /// (`SessionLinkActions::stamp_rx_activity_at`), or a write that does not take the count.
    #[test]
    fn a_paced_sender_writes_for_a_turn_of_a_conversation_or_past_the_limit() {
        let link = Arc::new(CountingLink::default());
        let mut params = params();
        params.tx_queue.batching = true;
        let limit_us = params.tx_queue.batching_time_limit_us;
        let floor_us = crate::link::SENDER_QUIET_FLOOR_US;
        assert!(
            limit_us > 2 * floor_us,
            "CONTROL: the limit lies past two floors"
        );
        let (actions, now_us) = paced(&link, params, |_| ());
        let advance_us = |us: u64| now_us.fetch_add(us, Ordering::SeqCst);
        let woken = Arc::new(AtomicUsize::new(0));
        let wake = {
            let woken = Arc::clone(&woken);
            Arc::new(move || {
                woken.fetch_add(1, Ordering::SeqCst);
            })
        };
        actions.pace_link_window(wake);
        let put = |n: u8| {
            assert_eq!(
                actions.send_push_literal("home/paced", &payload(n), true),
                Ok(())
            );
        };
        let writes = || link.written.load(Ordering::SeqCst);
        let before = writes();

        put(0);
        assert_eq!(writes() - before, 1, "a lone put leaves at once");
        advance_us(floor_us);
        put(1);
        assert_eq!(writes() - before, 1, "at the floor, a stream's put is held");
        assert_eq!(woken.load(Ordering::SeqCst), 1, "and owed to the wake");

        actions.stamp_rx_activity_at(now_us.load(Ordering::SeqCst) / 1000);
        put(2);
        assert_eq!(
            writes() - before,
            2,
            "a turn of a conversation writes the window"
        );
        assert!(carries(&link, before + 1, 1), "with the put it held");
        assert!(carries(&link, before + 1, 2));

        advance_us(floor_us);
        put(3);
        assert_eq!(writes() - before, 2, "what was heard is spent by the write");
        advance_us(limit_us - floor_us);
        put(4);
        assert_eq!(
            writes() - before,
            3,
            "past the limit, the put writes the window"
        );
        assert!(carries(&link, before + 2, 3));
        assert!(carries(&link, before + 2, 4));
        assert!(!actions.flush_paced(), "nothing is owed after it");
    }
}

/// What a dialler's InitSyn announces beyond its parameters, and the axes a handshake settled as
/// one value read off the link's own readers.
mod handshake_axes {
    use super::bundle;
    #[cfg(wz_ext_chains)]
    use super::{PlainRuntime, StillClock};
    use crate::handshake_axes::NegotiatedAxes;
    #[cfg(wz_ext_chains)]
    use crate::session_actions::SessionLinkActions;

    /// The patch-level entries of the InitSyn chain `actions` hold.
    #[cfg(wz_ext_chains)]
    fn init_syn_patch_entries(actions: &SessionLinkActions<PlainRuntime, StillClock>) -> usize {
        let chain = actions.ext_chain_slot(crate::ext_chain_role::ExtChainRole::InitSyn);
        <PlainRuntime as wz_runtime_core::Runtime>::with_mutex_mut(chain, |chain| {
            chain
                .iter()
                .filter(|staged| {
                    crate::ext_header::ext_id(staged.header)
                        == crate::ext_header::establishment_ext_id::PATCH
                })
                .count()
        })
    }

    /// The InitSyn announces the level a dialler offers in place of its own, with no entry at no
    /// patch level, and the InitAck is judged against it. Turned red by a staging that keeps the
    /// default entry beside the offered one, which `advertised_patch` reads as the default's.
    #[cfg(wz_ext_chains)]
    #[test]
    fn an_announced_patch_level_is_what_the_init_syn_carries() {
        use crate::extpatch::{CURRENT_PATCH, NO_PATCH};

        let (actions, _link) = bundle();
        assert_eq!(
            actions.advertised_patch(),
            CURRENT_PATCH,
            "CONTROL: its own"
        );
        assert_eq!(
            init_syn_patch_entries(&actions),
            1,
            "CONTROL: its own entry"
        );
        assert!(actions.announce_patch(NO_PATCH));
        assert_eq!(actions.advertised_patch(), NO_PATCH);
        assert_eq!(init_syn_patch_entries(&actions), 0, "no entry at no level");
        assert!(
            !actions.init_ack_patch_acceptable(CURRENT_PATCH),
            "an InitAck above the announced level is refused"
        );
        assert!(actions.announce_patch(CURRENT_PATCH));
        assert_eq!(actions.advertised_patch(), CURRENT_PATCH);
        assert_eq!(init_syn_patch_entries(&actions), 1, "one entry again");
    }

    /// A build that holds no InitSyn chain writes its current level on every InitSyn, so it
    /// announces that level and says it cannot announce another. Turned red by a `true` for a
    /// level the InitSyn does not carry.
    #[cfg(not(wz_ext_chains))]
    #[test]
    fn a_build_without_chains_announces_only_its_current_patch_level() {
        let (actions, _link) = bundle();
        assert!(actions.announce_patch(crate::extpatch::CURRENT_PATCH));
        assert!(!actions.announce_patch(crate::extpatch::NO_PATCH));
        assert_eq!(actions.advertised_patch(), crate::extpatch::CURRENT_PATCH);
    }

    /// The axes read off a link are what its own readers answer: the size parameters and the
    /// ring the lower of the two announcements settled, and a patch level only once an Init set
    /// one. Turned red by a reading of the session's own advertisement in place of the peer's
    /// lower one.
    #[test]
    fn the_negotiated_axes_are_read_off_the_links_own_readers() {
        let (actions, _link) = bundle();
        let before = NegotiatedAxes::of(&*actions);
        assert!(!before.patch_was_negotiated(), "no Init admitted");
        assert_eq!(
            before.init_ack_params().req_id_res,
            2,
            "CONTROL: the session's own resolution"
        );
        actions.fact_inbound_peer_init_caps(|slot| {
            *slot = Some(crate::peer_init_caps::PeerInitCaps {
                seq_num_res: 1,
                req_id_res: 1,
                batch_size: 512,
            })
        });
        actions.fact_negotiated_patch(|slot| *slot = Some(crate::extpatch::NO_PATCH));
        let after = NegotiatedAxes::of(&*actions);
        let sizes = after.init_ack_params();
        assert_eq!(sizes.seq_num_res, crate::policy::SnResolution::Bits16);
        assert_eq!(sizes.req_id_res, 1);
        assert_eq!(sizes.batch_size, 512);
        assert_eq!(after.negotiated_sn_mask(), crate::sn::mask_from_res(1));
        assert_eq!(after.negotiated_sn_mask(), actions.negotiated_sn_mask());
        assert!(after.patch_was_negotiated());
        assert_eq!(after.negotiated_patch(), crate::extpatch::NO_PATCH);
        assert_eq!(after.is_qos(), actions.negotiated_qos());
    }

    /// The ids the link's own count gives come round again at the size its ends agreed on.
    /// CONTROL: before an Init the count passes that size. Turned red by a count that is not cut.
    #[test]
    fn a_links_request_ids_keep_to_the_size_its_ends_agreed_on() {
        let (actions, _link) = bundle();
        for _ in 0..=u8::MAX {
            actions.alloc_next_request_id();
        }
        assert_eq!(actions.alloc_next_request_id(), 256, "CONTROL");
        actions.fact_inbound_peer_init_caps(|slot| {
            *slot = Some(crate::peer_init_caps::PeerInitCaps {
                seq_num_res: 2,
                req_id_res: 0,
                batch_size: 512,
            })
        });
        let given: std::vec::Vec<_> = (0..256).map(|_| actions.alloc_next_request_id()).collect();
        assert!(given.iter().all(|rid| *rid <= 255), "{given:?}");
        assert_eq!(given[..2], [1, 2]);
    }
}

/// A frame sent whole through one call of a link's lender (`LinkLend`'s `send_whole`): written in
/// the slot its link lends with its room and handed over in the same call, nothing recorded.
#[cfg(all(
    feature = "codec-push",
    feature = "codec-frame",
    feature = "storage-profile",
    wz_whole_frames
))]
mod sent_whole_lend {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    use sce_forge_runtime::codec::CodecError;

    use super::PlainRuntime;
    use crate::link::{
        BoxedLinkDriver, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot, TxSlotGrant,
    };
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_place::{BatchLend, WholeFrame};
    use crate::session_init_params::TxQueueConf;
    use crate::transport_tx::{GroupTx, GroupTxLimits, LinkLend, LinkWire};
    use crate::tx_deadline::PushDeadline;

    /// A link with room whose one slot of `width` bytes it lends with its room where `lends` is
    /// set, keeping each frame sent from it.
    struct Lender {
        lends: bool,
        slot: Mutex<Vec<u8>>,
        acquired: AtomicUsize,
        aborted: AtomicUsize,
        from_slot: Mutex<Vec<Vec<u8>>>,
    }

    impl Lender {
        fn new(width: usize, lends: bool) -> Arc<Self> {
            Arc::new(Self {
                lends,
                slot: Mutex::new(alloc::vec![0; width]),
                acquired: AtomicUsize::new(0),
                aborted: AtomicUsize::new(0),
                from_slot: Mutex::new(Vec::new()),
            })
        }

        fn sent(&self) -> Vec<Vec<u8>> {
            self.from_slot.lock().expect("the sends").clone()
        }
    }

    impl BoxedLinkDriver for Lender {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn wait_for_room_lent(
            &self,
            _class: Reliability,
            _priority: Priority,
            _wait: RoomWait,
        ) -> (RoomAnswer, Option<crate::link::TxLent>) {
            let lent = self.lends.then(|| {
                self.acquired.fetch_add(1, Ordering::SeqCst);
                TxSlotGrant {
                    slot: TxSlot(0),
                    headroom: 0,
                }
            });
            let lent = lent.and_then(|grant| crate::link::TxLent::of(self, grant));
            (RoomAnswer::at_once(LinkRoom::Free), lent)
        }

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            None
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.from_slot.lock().expect("the sends").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {
            self.aborted.fetch_add(1, Ordering::SeqCst);
        }
    }

    /// The send queue's waits as the defaults state them.
    fn tx_queue() -> TxQueueConf {
        TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    /// A group of 1,024-byte frames over `link`.
    fn group(link: &Arc<Lender>) -> GroupTx<PlainRuntime> {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let limits = GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            qos: false,
            compresses: false,
        };
        GroupTx::new(sink, 7, limits, tx_queue())
    }

    /// Send a frame whole of up to `want` bytes that `frame` writes: the answer, and the length
    /// of the bytes `frame` was handed, where it was called.
    fn send(
        link: &Arc<Lender>,
        lend: &mut LinkLend,
        want: usize,
        mut frame: impl FnMut(&mut [u8]) -> Result<usize, CodecError>,
    ) -> (WholeFrame, Option<usize>) {
        let group = group(link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut deadline = PushDeadline::new(false, &tx_queue());
        let mut handed = None;
        let mut write = |room: &mut [u8]| {
            handed = Some(room.len());
            frame(room)
        };
        let answer = lend.send_whole(
            &wire,
            Priority::DEFAULT,
            true,
            want,
            &mut deadline,
            &mut write,
        );
        (answer, handed)
    }

    /// Four bytes written at the front of what is handed.
    fn four(room: &mut [u8]) -> Result<usize, CodecError> {
        room.get_mut(..4)
            .ok_or(CodecError::BufferOverflow)?
            .copy_from_slice(&[1, 2, 3, 4]);
        Ok(4)
    }

    /// The frame is written in the slot lent with the room, held to what it asks, handed over
    /// from there and counted as a slot's frame. Turned red by a frame not handed over in the
    /// call (`emit_on_link` taken out of `LinkWire::send_whole`), bytes not held to the ask
    /// (`hold_to` taken out), or the count left out.
    #[test]
    fn a_frame_sent_whole_leaves_from_the_slot_lent_with_its_room() {
        let link = Lender::new(64, true);
        let mut lend = LinkLend::new();
        let (answer, handed) = send(&link, &mut lend, 8, four);
        assert_eq!(
            answer,
            WholeFrame::Handed {
                offered: crate::send_place::PlaceOffer::Sent,
                len: 4
            }
        );
        assert_eq!(handed, Some(8), "the slot held to the ask");
        assert_eq!(link.sent(), [alloc::vec![1, 2, 3, 4]]);
        assert_eq!(link.aborted.load(Ordering::SeqCst), 0);
        assert_eq!(lend.frame_counts().slot_frames, 1);
    }

    /// A link that lends nothing with its room has the frame sent through a claim, its room
    /// answered, nothing written. Turned red by a frame written with no slot, or the room
    /// answered as asked for nothing.
    #[test]
    fn a_frame_sent_whole_with_no_slot_lent_is_claimed() {
        let link = Lender::new(64, false);
        let mut lend = LinkLend::new();
        let (answer, handed) = send(&link, &mut lend, 8, four);
        assert_eq!(answer, WholeFrame::Claim { room_asked: true });
        assert_eq!(handed, None);
        assert!(link.sent().is_empty());
        assert_eq!(lend.frame_counts().slot_frames, 0);
    }

    /// A frame past its slot, and one its codec refuses, give the slot back unsent and are not
    /// counted. Turned red by a slot kept or sent where the frame was not written.
    #[test]
    fn a_frame_sent_whole_not_written_gives_its_slot_back() {
        let link = Lender::new(2, true);
        let mut lend = LinkLend::new();
        assert_eq!(send(&link, &mut lend, 8, four).0, WholeFrame::Past);
        let link_refusing = Lender::new(64, true);
        assert_eq!(
            send(&link_refusing, &mut lend, 8, |_| Err(
                CodecError::InvalidUtf8
            ))
            .0,
            WholeFrame::Refused(CodecError::InvalidUtf8)
        );
        for link in [&link, &link_refusing] {
            assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
            assert!(link.sent().is_empty());
        }
        assert_eq!(lend.frame_counts().slot_frames, 0);
    }
}

/// A link's batch in its ring's one record (`RingLend`): reserved with the frame's room, written
/// where it lies, committed whole, and lost where the link leaves.
#[cfg(all(
    feature = "codec-push",
    feature = "codec-frame",
    feature = "storage-profile",
    feature = "transport-batching",
    wz_ring_place
))]
mod ring_lend {
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Mutex;

    use super::PlainRuntime;
    use crate::link::{
        BoxedLinkDriver, LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxLent,
        TxSlot, TxSlotGrant,
    };
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    use crate::send_place::{BatchBytes, BatchFor, BatchKind, BatchLend, PlaceOffer, Reserved};
    use crate::session_init_params::TxQueueConf;
    use crate::transport_tx::{GroupTx, GroupTxLimits, LinkWire, RingLend};
    use crate::tx_deadline::PushDeadline;

    /// A link whose ring is one record of 32 bytes, two of them its headroom, lent with its room
    /// as `room` answers it, which keeps each record committed.
    struct Ring {
        room: Mutex<LinkRoom>,
        memory: Mutex<Vec<u8>>,
        aborted: AtomicUsize,
        committed: Mutex<Vec<Vec<u8>>>,
        /// Whether the link fails each record handed to it, writing nothing.
        fails: AtomicBool,
    }

    impl Ring {
        fn new(room: LinkRoom) -> Arc<Self> {
            Arc::new(Self {
                room: Mutex::new(room),
                memory: Mutex::new(alloc::vec![0; 32]),
                aborted: AtomicUsize::new(0),
                committed: Mutex::new(Vec::new()),
                fails: AtomicBool::new(false),
            })
        }

        fn record(&self) -> Option<TxLent> {
            let grant = TxSlotGrant {
                slot: TxSlot(3),
                headroom: 2,
            };
            TxLent::of(self, grant)
        }

        fn committed(&self) -> Vec<Vec<u8>> {
            self.committed.lock().expect("the commits").clone()
        }
    }

    impl BoxedLinkDriver for Ring {
        fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn wait_for_room_lent(
            &self,
            _class: Reliability,
            _priority: Priority,
            _wait: RoomWait,
        ) -> (RoomAnswer, Option<TxLent>) {
            let room = *self.room.lock().expect("the room");
            (RoomAnswer::at_once(room), self.record())
        }

        fn tx_lend(&self, _want: usize, _priority: Priority) -> Option<TxLent> {
            self.record()
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut memory = self.memory.lock().expect("the record");
            (memory.as_mut_ptr(), memory.len())
        }

        fn tx_slot_send(
            &self,
            slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            assert_eq!(slot, TxSlot(3));
            if self.fails.load(Ordering::SeqCst) {
                return LinkSendOutcome::Dropped(LinkDropCause::Oversize);
            }
            let written = self.memory.lock().expect("the record")[start..start + len].to_vec();
            self.committed.lock().expect("the commits").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, slot: TxSlot) {
            assert_eq!(slot, TxSlot(3));
            self.aborted.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn tx_queue() -> TxQueueConf {
        TxQueueConf::of_snapshot(
            &crate::policy::SessionPolicy::defaults(),
            &crate::limits::SessionLimits::BUILD,
        )
    }

    fn group(link: &Arc<Ring>) -> GroupTx<PlainRuntime> {
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let limits = GroupTxLimits {
            frame_budget: 1024,
            sn_mask: crate::sn::mask_from_res(2),
            qos: false,
            compresses: false,
        };
        GroupTx::new(sink, 7, limits, tx_queue())
    }

    fn batch() -> BatchFor {
        BatchFor {
            priority: Priority::DEFAULT,
            reliable: true,
            kind: BatchKind::Batch,
            #[cfg(feature = "room-promises")]
            promised: false,
        }
    }

    /// A batch reserved with its room has the record's bytes past the link's headroom, held to what
    /// it asked, and is committed whole from that headroom, the record no longer the lender's.
    /// Turned red by a lender whose bytes take in the headroom or run past what the batch asked,
    /// one that sends from the record's first byte, or one that keeps the record past the commit.
    #[test]
    fn a_batch_is_written_in_its_record_and_committed_from_it() {
        let link = Ring::new(LinkRoom::Free);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = RingLend::new();
        let deadline = PushDeadline::new(false, &tx_queue());
        assert_eq!(
            lend.reserve(&wire, 8, batch(), Some(deadline.ask())).0,
            Reserved::Claimed
        );
        assert_eq!(lend.bytes().len(), 8, "held to the eight bytes asked");
        lend.bytes()[..4].copy_from_slice(&[1, 2, 3, 4]);
        assert_eq!(lend.written(4), [1, 2, 3, 4]);
        assert_eq!(
            link.memory.lock().expect("the record")[..6],
            [0, 0, 1, 2, 3, 4],
            "past the link's headroom"
        );
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Sent
        );
        assert_eq!(link.committed(), [alloc::vec![1, 2, 3, 4]]);
        assert!(lend.bytes().is_empty(), "the record is the link's");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 0);
    }

    /// A link with no room reserves nothing, the record it lent with that answer given back; a
    /// batch let go gives its record back once. Turned red by a lender that keeps a record lent
    /// with no room, or a release that keeps it or gives it back twice.
    #[test]
    fn a_link_with_no_room_keeps_no_record_and_a_release_gives_one_back() {
        let link = Ring::new(LinkRoom::Congested);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = RingLend::new();
        let deadline = PushDeadline::new(false, &tx_queue());
        assert_eq!(
            lend.reserve(&wire, 8, batch(), Some(deadline.ask())).0,
            Reserved::NoRoom(LinkRoom::Congested)
        );
        assert!(lend.bytes().is_empty(), "nothing claimed");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        *link.room.lock().expect("the room") = LinkRoom::Free;
        assert_eq!(
            lend.reserve(&wire, 8, batch(), Some(deadline.ask())).0,
            Reserved::Claimed
        );
        lend.release(&wire);
        lend.release(&wire);
        assert_eq!(link.aborted.load(Ordering::SeqCst), 2);
        assert!(lend.bytes().is_empty(), "the record is the link's");
        assert!(link.committed().is_empty());
    }

    /// A frame outside a window is claimed in what its link reserves, the whole of it where that
    /// is less than the frame budget, as the place claims every frame of a ring's build; a window's
    /// batch shorter than its ask is refused for want of a slot and its record given back. Turned
    /// red by a frame refused for a record shorter than the budget, or a batch written in one.
    #[test]
    fn a_frame_is_claimed_in_what_its_link_reserves_and_a_short_batch_is_refused() {
        let link = Ring::new(LinkRoom::Free);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = RingLend::new();
        let deadline = PushDeadline::new(false, &tx_queue());
        let frame = BatchFor {
            kind: BatchKind::Frame,
            ..batch()
        };
        assert_eq!(
            lend.reserve(&wire, 1024, frame, Some(deadline.ask())).0,
            Reserved::Claimed
        );
        assert_eq!(
            lend.bytes().len(),
            30,
            "the record past the link's headroom"
        );
        lend.release(&wire);
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        assert_eq!(
            lend.reserve(&wire, 1024, batch(), Some(deadline.ask())).0,
            Reserved::Unlent
        );
        assert_eq!(link.aborted.load(Ordering::SeqCst), 2);
        assert!(lend.bytes().is_empty(), "nothing claimed");
    }

    /// The head of a plain Put on declaration 5.
    fn head() -> crate::lent_push::PutHead {
        crate::lent_push::PutHead::new(5, crate::sample::QosLevel::DEFAULT)
            .expect("a declaration's head")
    }

    /// A Put of [`head`] carrying `value`.
    struct Put<'a> {
        value: &'a [u8],
    }

    impl Put<'_> {
        fn write_wire(
            &self,
            out: &mut crate::tx_buf::Layout<'_>,
        ) -> Result<(), sce_forge_runtime::codec::CodecError> {
            head().write(out, &crate::byte_run::RunRef::of(self.value))
        }
    }

    /// What the push of the Put of [`head`] carrying `value` on `reliable`'s channel came to
    /// where its frame was written.
    fn push_of(
        group: &GroupTx<PlainRuntime>,
        reliable: bool,
        value: &[u8],
    ) -> Option<crate::tx_deadline::PushOutcome> {
        use crate::transport_tx::{ConduitTake, PushOn, Pushed};
        let pushed = group.route().push(
            ConduitTake::Wait,
            PushOn {
                priority: Priority::DEFAULT,
                class: crate::transport_tx::FrameClass::of(
                    crate::reliability::Reliability::from_reliable_bool(reliable),
                ),
                rides: crate::send_place::Rides::Alone,
                reserved: false,
                #[cfg(not(feature = "transport-qos"))]
                express: false,
                #[cfg(feature = "link-loss-detail")]
                control: false,
                #[cfg(feature = "transport-lowlatency")]
                lean: false,
            },
            crate::transport_tx::SizeHint,
            &mut PushDeadline::new(false, &tx_queue()),
            crate::tx_buf::WireWriter::new(&|out: &mut crate::tx_buf::Layout<'_>| {
                Put { value }.write_wire(out)
            }),
        );
        match pushed {
            Pushed::Written(Ok(outcome)) => Some(outcome),
            _ => None,
        }
    }

    /// A put written into the record its link lends, behind the header of the frame it opens,
    /// leaves in the call that sends it, on each channel, whatever came before it on the conduit:
    /// none kept and none given back. Turned red by a frame written and not handed over, kept or
    /// given back.
    #[test]
    fn a_put_in_its_links_record_leaves_in_the_call_that_sends_it() {
        let values: [(bool, &[u8]); 4] = [
            (true, b"first"),
            (false, b"other"),
            (true, b""),
            (true, b"longest of them"),
        ];
        let link = Ring::new(LinkRoom::Free);
        let group = group(&link);
        for (reliable, value) in values {
            assert_eq!(
                push_of(&group, reliable, value),
                Some(crate::tx_deadline::PushOutcome::Pushed),
                "the put of {value:?}"
            );
        }
        assert_eq!(link.aborted.load(Ordering::SeqCst), 0, "none is given back");
        assert_eq!(link.committed().len(), 4, "each push is a frame of its own");
    }

    /// A put written in its link's record whose link fails its frame is answered lost, its number
    /// taken, and the next one that leaves is answered sent. Turned red by a put answered sent
    /// whatever its link made of it.
    #[test]
    fn a_put_in_its_links_record_answers_what_its_link_made_of_it() {
        use crate::tx_deadline::PushOutcome;
        let link = Ring::new(LinkRoom::Free);
        let group = group(&link);
        for (fails, answered) in [(true, PushOutcome::Lost), (false, PushOutcome::Pushed)] {
            link.fails.store(fails, Ordering::SeqCst);
            assert_eq!(push_of(&group, true, b"v"), Some(answered));
        }
        assert_eq!(
            group.next_sn(Priority::DEFAULT, true),
            9,
            "a number past the group's first, 7, for each put"
        );
        assert_eq!(link.committed().len(), 1);
    }

    /// A link that leaves takes its record back and the batch in it is lost with it, so nothing of
    /// the batch is offered after, and a lender with no batch has nothing to lose. Turned red by a
    /// move off a link that leaves it the record, or an offer of a record its link took back.
    #[test]
    fn a_batch_whose_link_leaves_is_lost_with_its_record() {
        let link = Ring::new(LinkRoom::Free);
        let group = group(&link);
        let route = group.route();
        let wire = LinkWire::new(&route);
        let mut lend = RingLend::new();
        let deadline = PushDeadline::new(false, &tx_queue());
        assert_eq!(
            lend.reserve(&wire, 8, batch(), Some(deadline.ask())).0,
            Reserved::Claimed
        );
        assert!(!lend.move_off(route.own, 4, route.tx));
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        assert_eq!(
            lend.offer(&wire, 4, Priority::DEFAULT, true),
            PlaceOffer::Failed
        );
        assert!(link.committed().is_empty());
        assert!(
            lend.move_off(route.own, 4, route.tx),
            "nothing claimed is left to lose"
        );
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
    }

    /// A transport message lent outside the data's room (a handshake message) is reserved with
    /// no room asked, written in its record past the link's headroom and committed whole; one its
    /// writer refuses gives the record back unsent. Turned red by a lent send that asks the
    /// link's room, writes over the headroom, keeps a record its message was refused for, or tells
    /// nobody of the refusal.
    #[cfg(all(
        feature = "tx-lend-only",
        any(feature = "codec-init-body", feature = "codec-open-body"),
        any(feature = "session-unicast-open", feature = "session-unicast-accept")
    ))]
    #[test]
    fn a_lent_transport_message_is_written_in_its_record_and_committed() {
        use crate::transport_tx::{lent_write, Lend};
        use sce_forge_runtime::codec::CodecError;
        let link = Ring::new(LinkRoom::Congested);
        let group = group(&link);
        let route = group.route();
        let three = lent_write(|room: &mut [u8]| {
            crate::tx_buf::over_slice(room, crate::tx_buf::kept_body(&[7, 8, 9]))
        });
        let sent = route.send_lent_on(
            route.own,
            Reliability::Reliable,
            Priority::Control,
            8,
            &three,
        );
        assert!(
            matches!(sent, Lend::Sent),
            "no room asked of a congested link"
        );
        assert_eq!(link.committed(), [alloc::vec![7, 8, 9]]);
        assert_eq!(
            link.memory.lock().expect("the record")[..5],
            [0, 0, 7, 8, 9]
        );
        let refused = lent_write(|_: &mut [u8]| Err(CodecError::InvalidUtf8));
        let sent = route.send_lent_on(
            route.own,
            Reliability::Reliable,
            Priority::Control,
            8,
            &refused,
        );
        assert!(matches!(sent, Lend::Refused));
        assert_eq!(route.tx.refusals().no_slot, 1, "counted");
        assert_eq!(link.aborted.load(Ordering::SeqCst), 1);
        assert_eq!(link.committed().len(), 1);
    }
}

/// What a retraction of a subscriber, a queryable or a token names beside the entity's id is the
/// session's `retraction-naming`: `none` the id alone, `declared` the key as the declaring API
/// handed it, and under `package` the package's answer, of which the whole key as one text is
/// judged here by its form alone. A retraction of a key expression names no key
/// under any value. The build decides the policy, so a value its domain leaves out is refused and
/// judged no further; the leg that allows every value (`WZ_POLICY_RETRACTION_NAMING_ALLOWS_*`)
/// judges each.
#[cfg(all(
    feature = "declare-keyexpr",
    feature = "declare-undeclare",
    feature = "declare-subscriber",
    feature = "declare-queryable",
    feature = "declare-token"
))]
mod retraction_naming {
    use super::{params, PlainRuntime, StillClock};
    use crate::link::{BoxedLinkDriver, LinkSendOutcome, TxSlot, TxSlotGrant};
    use crate::policy::{DeclareQosExt, RetractionNaming};
    use crate::policy_binding::PolicyValue;
    use crate::qos::Priority;
    use crate::reliability::Reliability;
    #[cfg(all(wz_key_beside, feature = "declare-interest"))]
    use crate::session_actions::InterestAsk;
    #[cfg(wz_key_beside)]
    use crate::session_actions::KeyBeside;
    use crate::session_actions::{DeclaredKind, SessionLinkActions};
    use alloc::sync::Arc;
    use alloc::vec::Vec;
    use std::sync::Mutex;
    use wz_package_face::RetractionName;

    type Actions = SessionLinkActions<PlainRuntime, StillClock>;

    /// The values of wz's own: `package`, which no build allows without a package that answers,
    /// is judged by the forms it answers with ([`RetractionName`]).
    const VALUES: [RetractionNaming; 2] = [RetractionNaming::None, RetractionNaming::Declared];
    const KINDS: [DeclaredKind; 3] = [
        DeclaredKind::Subscriber,
        DeclaredKind::Queryable,
        DeclaredKind::Token,
    ];

    /// A link with room for every frame, written whole or into the one slot it lends, as a
    /// lend-only session writes; it keeps each frame it takes.
    #[derive(Default)]
    struct KeptLink {
        slot: Mutex<Vec<u8>>,
        frames: Mutex<Vec<Vec<u8>>>,
        /// Drops each frame written in its slot.
        #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
        drops: core::sync::atomic::AtomicBool,
    }

    impl BoxedLinkDriver for KeptLink {
        fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
            self.frames.lock().expect("the frames").push(bytes.to_vec());
            LinkSendOutcome::Sent
        }

        fn open_blocking(&self) {}

        fn close(&self, _: crate::link::CloseWait) {}

        fn tx_slot_acquire(&self, _want: usize, _priority: Priority) -> Option<TxSlotGrant> {
            Some(TxSlotGrant {
                slot: TxSlot(0),
                headroom: 0,
            })
        }

        fn tx_slot_storage(&self, _slot: TxSlot) -> (*mut u8, usize) {
            let mut slot = self.slot.lock().expect("the slot");
            if slot.is_empty() {
                slot.resize(8192, 0);
            }
            (slot.as_mut_ptr(), slot.len())
        }

        fn tx_slot_send(
            &self,
            _slot: TxSlot,
            start: usize,
            len: usize,
            _reliability: Reliability,
            _priority: Priority,
        ) -> LinkSendOutcome {
            #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
            if self.drops.load(core::sync::atomic::Ordering::SeqCst) {
                return LinkSendOutcome::Dropped(crate::link::LinkDropCause::Oversize);
            }
            let written = self.slot.lock().expect("the slot")[start..start + len].to_vec();
            self.frames.lock().expect("the frames").push(written);
            LinkSendOutcome::Sent
        }

        fn tx_slot_abort(&self, _slot: TxSlot) {}
    }

    /// The bytes the link took from its `from`th frame on, in one run.
    fn written_since(link: &KeptLink, from: usize) -> Vec<u8> {
        link.frames.lock().expect("the frames")[from..].concat()
    }

    fn taken(link: &KeptLink) -> usize {
        link.frames.lock().expect("the frames").len()
    }

    /// The encoded retraction of the entity `id` of `kind`, naming `names` beside its id.
    fn retraction(
        form: DeclareQosExt,
        kind: DeclaredKind,
        id: u64,
        names: Option<(crate::wire_id::ExprId, &str)>,
    ) -> Vec<u8> {
        let declare = match (kind, names) {
            (DeclaredKind::Subscriber, None) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_subscriber(id)),
            ),
            (DeclaredKind::Subscriber, Some((m, s))) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_subscriber_naming(id, m, s)),
            ),
            (DeclaredKind::Queryable, None) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_queryable(id)),
            ),
            (DeclaredKind::Queryable, Some((m, s))) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_queryable_naming(id, m, s)),
            ),
            (DeclaredKind::Token, None) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_token(id)),
            ),
            (DeclaredKind::Token, Some((m, s))) => fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_token_naming(id, m, s)),
            ),
        };
        let bytes = declare
            .try_as_borrowed()
            .expect("a retraction carries its few extensions")
            .encode_to_vec();
        bytes
    }

    /// A session under `value`, established, holding its own declaration of `demo` as 5; none
    /// where the build's domain leaves `value` out, which the session's policy then refuses.
    fn session(value: RetractionNaming) -> Option<(Arc<Actions>, Arc<KeptLink>)> {
        let mut params = params();
        if !<RetractionNaming as PolicyValue>::DOMAIN.contains(value) {
            let held = params.policy.retraction_naming();
            assert!(
                params.policy.select_retraction_naming(value).is_err(),
                "{value:?} is outside the build's domain"
            );
            assert_eq!(
                params.policy.retraction_naming(),
                held,
                "a refused value leaves the snapshot as it was"
            );
            return None;
        }
        params
            .policy
            .select_retraction_naming(value)
            .expect("inside the build's domain");
        let link = Arc::new(KeptLink::default());
        let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
        let actions =
            SessionLinkActions::<PlainRuntime, StillClock>::new_generic(sink, params, StillClock)
                .expect("the heap has room");
        actions.enter_established();
        assert_eq!(actions.send_declare_keyexpr(5, "demo"), Ok(()));
        Some((actions, link))
    }

    /// Each kind's retraction, handed the key as the session's declaration 5 and `/x`, names no
    /// key under `none` and `(5, "/x")` under `declared`, and is none of the other forms' bytes,
    /// an empty key and the whole key among them. Turned red by a send that names the key
    /// whatever the session's value (`SessionLinkActions::retraction_names`).
    #[test]
    fn each_kinds_retraction_names_its_key_as_the_sessions_policy_says() {
        for kind in KINDS {
            let id = 7;
            for value in VALUES {
                let Some((actions, link)) = session(value) else {
                    continue;
                };
                let form = actions.declare_form();
                let from = taken(&link);
                let sent = actions.send_undeclare_entity(kind, id, Some((5, "/x")));
                assert_eq!(sent, Ok(()), "{kind:?} under {value:?}");
                let wrote = written_since(&link, from);
                let expected = match value {
                    RetractionNaming::None => None,
                    RetractionNaming::Declared => Some((5, "/x")),
                    RetractionNaming::Package => unreachable!("not among the values judged"),
                };
                let forms = [None, Some((0, "")), Some((5, "/x")), Some((0, "demo/x"))];
                for each in forms {
                    let bytes = retraction(form, kind, id, each);
                    let found = wrote.windows(bytes.len()).any(|at| at == bytes.as_slice());
                    assert_eq!(
                        found,
                        each == expected,
                        "{kind:?} under {value:?}: the retraction naming {each:?}"
                    );
                }
            }
        }
    }

    /// The messages the frame `frame` carries, as its bytes.
    #[cfg(wz_key_beside)]
    fn payload(frame: &[u8]) -> Vec<u8> {
        match crate::inbound::parse_inbound_consuming(frame) {
            Ok((crate::inbound::InboundFrame::Frame { payload, .. }, _)) => payload.to_vec(),
            _ => panic!("a frame of the session's: {frame:02x?}"),
        }
    }

    /// One message a test makes on a session's actions, with a key expression's beside it.
    #[cfg(wz_key_beside)]
    type SendBeside<'a> = dyn Fn(&Actions, Option<&KeyBeside<'_>>) + 'a;

    /// The message of a key expression goes in the frame of the one made on it, the bytes of each
    /// as they are where the two are sent apart: its declaration ahead of an entity's and of an
    /// interest, its retraction behind the entity's and behind the interest's end. The CONTROL is
    /// the session that sends them apart, in two frames. Turned red by a writer that lays the two
    /// out in the other order, leaves one out, or writes either in another form
    /// (`SessionLinkActions::dispatch_beside`).
    #[cfg(wz_key_beside)]
    #[test]
    fn a_keys_message_goes_in_the_frame_of_the_one_made_on_it() {
        const KEY: &str = "lab/six";
        let id = crate::wire_key::MappedId::new(6).expect("not zero");
        let named =
            crate::named_key::NamedKey::under("lab/six/x", crate::named_key::Prefix::of(id, KEY))
                .expect("a key under its declaration");
        let judge = |what: &str, key: Option<KeyBeside<'_>>, send: &SendBeside<'_>| {
            let key = key.expect("the build sends the two in one frame");
            let session = || session(RetractionNaming::Declared).expect("in the build's domain");
            let (paired, one) = session();
            let from = taken(&one);
            send(&paired, Some(&key));
            let one = one.frames.lock().expect("the frames")[from..].to_vec();
            let (apart, two) = session();
            let from = taken(&two);
            match key {
                KeyBeside::Declared { id, key, interest } => {
                    assert_eq!(
                        apart.send_declare_keyexpr_in(id.get(), key, interest),
                        Ok(())
                    );
                    send(&apart, None);
                }
                KeyBeside::Retracted { id } => {
                    send(&apart, None);
                    assert_eq!(apart.send_undeclare_kexpr(id), Ok(()));
                }
            }
            let two = two.frames.lock().expect("the frames")[from..].to_vec();
            assert_eq!((one.len(), two.len()), (1, 2), "{what}: the frames");
            assert_eq!(
                payload(&one[0]),
                [payload(&two[0]), payload(&two[1])].concat(),
                "{what}"
            );
        };
        let declared = || KeyBeside::declared(6, KEY, None);
        let retracted = || KeyBeside::retracted(6);
        for kind in KINDS {
            judge("a declaration", declared(), &|actions, beside| {
                let sent = actions.send_declare_entity_in(kind, 7, named, true, None, beside);
                assert_eq!(sent, Ok(()), "{kind:?}");
            });
            judge("a retraction", retracted(), &|actions, beside| {
                let sent = actions.send_undeclare_entity_beside(kind, 7, Some((6, "/x")), beside);
                assert_eq!(sent, Ok(()), "{kind:?}");
            });
        }
        #[cfg(feature = "declare-interest")]
        {
            let ask = InterestAsk::tokens(true, true);
            judge("an interest", declared(), &|actions, beside| {
                let sent = actions.send_interest(7, ask, 6, Some("/x"), beside);
                assert_eq!(sent, Ok(()));
            });
            judge("an interest's end", retracted(), &|actions, beside| {
                let sent = actions.send_interest(7, InterestAsk::FINAL, 0, None, beside);
                assert_eq!(sent, Ok(()));
            });
        }
    }

    /// A pair is kept together up to the frame's bytes less what the heads of the frame and of its
    /// two messages take at their widest, so none is cut into fragments: a pair at that bound goes
    /// in one frame, and the widest heads take no more than the bound leaves them. The CONTROL is
    /// the pair one byte past it, sent apart. Turned red by a bound that counts the heads short
    /// (`BESIDE_HEADS`).
    #[cfg(wz_key_beside)]
    #[test]
    fn a_pair_kept_together_is_never_cut() {
        // The bytes a 64-bit frame number takes past the one a session's first takes.
        const NUMBER_GROWS: usize = 9;
        let (actions, link) = session(RetractionNaming::Declared).expect("in the build's domain");
        let (budget, _) = actions.negotiated_tx_limits().expect("established");
        let most = budget - super::super::BESIDE_HEADS;
        assert!(actions.keeps_together(most));
        assert!(!actions.keeps_together(most + 1), "CONTROL");
        assert!(!actions.keeps_together(usize::MAX));

        let id = crate::wire_id::ExprId::MAX;
        let mapped = crate::wire_key::MappedId::new(id).expect("not zero");
        let rest = "/x";
        let key = "k".repeat(most - rest.len());
        let whole = [key.as_str(), rest].concat();
        let named =
            crate::named_key::NamedKey::under(&whole, crate::named_key::Prefix::of(mapped, &key))
                .expect("a key under its declaration");
        let widest = Some(u64::MAX);
        let heads = |what: &str, text: usize, send: &dyn Fn()| {
            let from = taken(&link);
            send();
            let frames = link.frames.lock().expect("the frames")[from..].to_vec();
            assert_eq!(frames.len(), 1, "{what}: one frame");
            let _ = payload(&frames[0]);
            let heads = frames[0].len() - text + NUMBER_GROWS;
            assert!(
                heads <= super::super::BESIDE_HEADS,
                "{what}: heads of {heads}"
            );
        };
        for kind in KINDS {
            heads("a declaration", most, &|| {
                let beside = KeyBeside::declared(id, &key, widest);
                let sent = actions.send_declare_entity_in(
                    kind,
                    crate::wire_id::EntityId::MAX,
                    named,
                    true,
                    widest,
                    beside.as_ref(),
                );
                assert_eq!(sent, Ok(()), "{kind:?}");
            });
            heads("a retraction", rest.len(), &|| {
                let beside = KeyBeside::retracted(id);
                let names = Some((id, rest));
                let sent =
                    actions.send_undeclare_entity_beside(kind, u64::MAX, names, beside.as_ref());
                assert_eq!(sent, Ok(()), "{kind:?}");
            });
        }
        #[cfg(feature = "declare-interest")]
        heads("an interest", most, &|| {
            let ask = InterestAsk::tokens(true, true);
            let beside = KeyBeside::declared(id, &key, widest);
            let sent = actions.send_interest(u64::MAX, ask, id, Some(rest), beside.as_ref());
            assert_eq!(sent, Ok(()));
        });
    }

    /// A link that names keys by the shared dictionary, or each whole, is handed no pair: it may
    /// keep the key expression's declaration off its wire, or name a longer key. The CONTROL is
    /// the same link of the declared form. Turned red by a pair kept together on it
    /// (`SessionLinkActions::keeps_together`).
    #[cfg(all(wz_key_beside, feature = "shared-key-ids"))]
    #[test]
    fn a_link_that_names_keys_in_its_own_form_keeps_no_pair() {
        use crate::policy::KeyWireForm;
        use crate::shared_key_ids::{KeyIds, LinkKeys};
        let (actions, _link) = session(RetractionNaming::Declared).expect("in the build's domain");
        let ids = KeyIds::new([(40, "lab/rig")]).expect("valid");
        let keys = |form| LinkKeys::new(Some(ids.clone()), form, 1);
        actions.install_link_keys(keys(KeyWireForm::Declared).agreed());
        assert!(actions.keeps_together(8), "CONTROL");
        actions.install_link_keys(keys(KeyWireForm::Shared));
        assert!(
            actions.keeps_together(8),
            "CONTROL: a peer that told of none"
        );
        for form in [KeyWireForm::Shared, KeyWireForm::Literal] {
            actions.install_link_keys(keys(form).agreed());
            assert!(!actions.keeps_together(8), "{form:?}");
        }
    }

    /// A pair in a frame its link lost is two messages lost, sent alone or in the frame a batch
    /// window holds open, and one written is none. The CONTROL is the entity's message alone,
    /// which is one. Turned red by a pair counted as the one message its send is
    /// (`SessionLinkActions::dispatch_beside`).
    #[cfg(all(wz_key_beside, feature = "link-loss-count"))]
    #[test]
    fn a_pair_whose_frame_is_lost_is_two_messages_lost() {
        use core::sync::atomic::Ordering;
        const KEY: &str = "lab/six";
        let id = crate::wire_key::MappedId::new(6).expect("not zero");
        let named = crate::named_key::NamedKey::under(KEY, crate::named_key::Prefix::of(id, KEY))
            .expect("a key under its declaration");
        let lost_of = |drops: bool, window: bool, beside: Option<KeyBeside<'_>>| {
            let (actions, link) =
                session(RetractionNaming::Declared).expect("in the build's domain");
            let before = actions.link_messages_lost_at(0).expect("one link");
            link.drops.store(drops, Ordering::SeqCst);
            if window {
                assert_eq!(actions.batch_start(), Ok(()));
            }
            let kind = DeclaredKind::Token;
            // Answered as the link's loss is told its sender, which is not what is judged here.
            let _ = actions.send_declare_entity_in(kind, 7, named, true, None, beside.as_ref());
            if window {
                let _ = actions.batch_flush();
            }
            actions.link_messages_lost_at(0).expect("one link") - before
        };
        let pair = || KeyBeside::declared(6, KEY, None);
        for window in [false, cfg!(feature = "transport-batching")] {
            assert_eq!(lost_of(false, window, pair()), 0, "written");
            assert_eq!(lost_of(true, window, None), 1, "CONTROL: one message");
            assert_eq!(lost_of(true, window, pair()), 2, "in a window: {window}");
        }
    }

    /// A pair sent on a session that holds its sends, whose wait closes the session, is two messages
    /// lost, as one its link had no room for is. The CONTROL is the entity's message alone. Turned
    /// red by a held pair counted as one message (`SessionLinkActions::answer_held_back`).
    #[cfg(all(
        wz_key_beside,
        feature = "link-loss-count",
        feature = "codec-linkstate"
    ))]
    #[test]
    fn a_pair_a_session_holds_back_is_two_messages_lost() {
        let named = crate::named_key::NamedKey::literal("lab/six").expect("a key");
        for (beside, lost) in [(None, 1), (KeyBeside::declared(6, "lab/six", None), 2)] {
            // An expiry that keeps the session tells the sender of it.
            let mut params = params();
            params.tx_queue.expiry_keeps_session = false;
            let link = Arc::new(KeptLink::default());
            let sink: Arc<dyn BoxedLinkDriver + Send + Sync> = link.clone();
            let actions = Actions::new_generic(sink, params, StillClock).expect("room");
            actions.enter_established();
            let before = actions.link_messages_lost_at(0).expect("one link");
            let from = taken(&link);
            actions.hold_sends(true);
            let kind = DeclaredKind::Token;
            let sent = actions.send_declare_entity_in(kind, 7, named, true, None, beside.as_ref());
            assert_eq!(sent, Ok(()), "answered as sent");
            assert_eq!(taken(&link), from, "and on no wire");
            let now = actions.link_messages_lost_at(0).expect("one link");
            assert_eq!(now - before, lost, "lost");
        }
    }

    /// The key expression beside an interest the link does not carry is told all the same, in a
    /// frame of its own: the peer is named keys by it. The CONTROL is the interest alone, which
    /// writes nothing. Turned red by a send that drops the declaration with the interest
    /// (`SessionLinkActions::send_interest`).
    #[cfg(all(wz_key_beside, feature = "declare-interest"))]
    #[test]
    fn a_key_beside_an_interest_not_carried_goes_alone() {
        let (actions, link) = session(RetractionNaming::Declared).expect("in the build's domain");
        // A peer asks a client nothing.
        actions.fact_peer_whatami(|slot| *slot = Some(crate::WhatAmI::Client.to_wire()));
        let from = taken(&link);
        let ask = InterestAsk::tokens(true, true);
        assert_eq!(actions.send_interest(7, ask, 6, Some("/x"), None), Ok(()));
        assert_eq!(taken(&link), from, "CONTROL: the interest is not carried");
        let beside = KeyBeside::declared(6, "lab/six", None);
        let sent = actions.send_interest(7, ask, 6, Some("/x"), beside.as_ref());
        assert_eq!(sent, Ok(()));
        assert_eq!(actions.send_declare_keyexpr(6, "lab/six"), Ok(()));
        let frames = link.frames.lock().expect("the frames")[from..].to_vec();
        assert_eq!(frames.len(), 2);
        assert_eq!(payload(&frames[0]), payload(&frames[1]), "the declaration");
    }

    /// A retraction the declaring API hands no key goes by the id alone under every
    /// value. Turned red by a `declared` that names a key it was not handed.
    #[test]
    fn a_retraction_handed_no_key_goes_by_the_id_alone_under_every_value() {
        for kind in KINDS {
            for value in VALUES {
                let Some((actions, link)) = session(value) else {
                    continue;
                };
                let form = actions.declare_form();
                let from = taken(&link);
                assert_eq!(actions.send_undeclare_entity(kind, 9, None), Ok(()));
                let bytes = retraction(form, kind, 9, None);
                assert!(
                    written_since(&link, from)
                        .windows(bytes.len())
                        .any(|at| at == bytes.as_slice()),
                    "{kind:?} under {value:?}: the id alone"
                );
            }
        }
    }

    /// Under `none` every kind's retraction is its header and its id and no extension, handed a key
    /// or not: `0x03`, `0x05` and `0x07` (`U_SUBSCRIBER`, `U_QUERYABLE`, `U_TOKEN`) without the
    /// extension flag `0x80`, and the entity's id closes the message. The bytes are written here and
    /// not taken from a builder. Turned red by a `none` that writes the key extension of no key.
    #[test]
    fn under_none_every_retraction_is_its_header_and_its_id() {
        for (kind, header) in [
            (DeclaredKind::Subscriber, 0x03),
            (DeclaredKind::Queryable, 0x05),
            (DeclaredKind::Token, 0x07),
        ] {
            for named in [None, Some((5, "/x"))] {
                let Some((actions, link)) = session(RetractionNaming::None) else {
                    return;
                };
                let from = taken(&link);
                assert_eq!(actions.send_undeclare_entity(kind, 9, named), Ok(()));
                let wrote = written_since(&link, from);
                assert!(
                    wrote.ends_with(&[header, 9]),
                    "{kind:?} handed {named:?}: {wrote:02x?}"
                );
            }
        }
    }

    /// The whole key a package may answer with is composed from the session's declaration's text
    /// and the rest: `demo/x` of declaration 5 and `/x`, and a key handed whole as handed. A
    /// declaration whose text the session does not hold is not composed, and the retraction goes by
    /// the id alone, which the peer retracts by as well. Turned red by a whole key that writes the
    /// declaration's id beside a rest, or that is composed from another declaration's text.
    #[test]
    fn the_whole_key_is_composed_from_the_declarations_text() {
        let (actions, _link) =
            session(RetractionNaming::DEFAULT).expect("the build's default is in its domain");
        let whole_of = |named| {
            let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
            actions
                .retraction_names_as(RetractionName::Whole, named, &mut whole)
                .map(|(id, text)| (id, alloc::string::String::from(text)))
        };
        // A session that keeps its key expressions as rows of its own composes no whole key from
        // them.
        let composed = (!cfg!(feature = "session-keeps-keyexprs")).then(|| (0, "demo/x".into()));
        assert_eq!(whole_of(Some((5, "/x"))), composed);
        assert_eq!(whole_of(Some((9, "/x"))), None);
        assert_eq!(whole_of(Some((0, "demo/y"))), Some((0, "demo/y".into())));
        assert_eq!(whole_of(None), None);
    }

    /// No key and the key as declared, the package's two other answers, are the forms `none` and
    /// `declared` send: nothing beside the id, and the key as handed. Turned red by an answer read
    /// as another form.
    #[test]
    fn the_packages_other_answers_are_wzs_own_forms() {
        let (actions, _link) =
            session(RetractionNaming::DEFAULT).expect("the build's default is in its domain");
        let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
        assert_eq!(
            actions.retraction_names_as(RetractionName::NoKey, Some((5, "/x")), &mut whole),
            None
        );
        let mut whole = crate::wireexpr_resolve::KeyexprBuf::new();
        assert_eq!(
            actions.retraction_names_as(
                RetractionName::AsDeclared,
                Some((0, "demo/y")),
                &mut whole
            ),
            Some((0, "demo/y"))
        );
    }

    /// The retraction of a key expression has no place for a key, upstream's or zenoh-pico's, so it
    /// is the same bytes under every value. Turned red by a policy read that reaches it.
    #[test]
    fn a_key_expressions_retraction_is_the_same_under_every_value() {
        for value in VALUES {
            let Some((actions, link)) = session(value) else {
                continue;
            };
            let form = actions.declare_form();
            let from = taken(&link);
            assert_eq!(actions.send_undeclare_kexpr(5), Ok(()));
            let bytes = fx::stamped_if(
                form == crate::policy::DeclareQosExt::Stamped,
                fx::declare(fx::undecl_kexpr(5)),
            )
            .try_as_borrowed()
            .expect("a retraction carries its few extensions")
            .encode_to_vec();
            assert!(
                written_since(&link, from)
                    .windows(bytes.len())
                    .any(|at| at == bytes.as_slice()),
                "under {value:?}"
            );
        }
    }
}

/// The initial declarations of a peer, or of a node that said nothing of its role yet, are watched
/// until its final, whichever side dialled; a link to a router or a client, which sends no final,
/// is settled from its start, so a jump of its reliable channel ends nothing under
/// `reliable-gap-reconnect`. Turned red by a settle that reads no role of the peer
/// (`SessionLinkActions::peer_declarations_settled`), or one that reads which side dialled.
#[cfg(all(
    feature = "alloc",
    feature = "codec-init-body",
    any(feature = "session-unicast-open", feature = "session-unicast-accept")
))]
#[test]
fn only_a_link_to_a_peer_waits_for_the_peers_declarations() {
    use crate::WhatAmI;
    for (accepted, role, watched) in [
        (false, Some(WhatAmI::Router), false),
        (false, Some(WhatAmI::Client), false),
        (false, Some(WhatAmI::Peer), true),
        (false, None, true),
        (true, Some(WhatAmI::Router), false),
        (true, Some(WhatAmI::Client), false),
        (true, Some(WhatAmI::Peer), true),
        (true, None, true),
    ] {
        let (actions, _link) = bundle();
        actions.note_link_role(accepted);
        actions.note_peer_role(role.map(|said| said.to_wire()));
        assert_eq!(
            actions.peer_declarations_settled(),
            !watched,
            "accepted {accepted}, the peer said {role:?}"
        );
        actions.note_peer_declarations_final();
        assert!(
            actions.peer_declarations_settled(),
            "the peer's final settles the link, accepted {accepted}, the peer said {role:?}"
        );
    }
    // The role the settle reads is the one an admitted Init records, and the settle reads it
    // under no lock.
    use crate::inbound::{ControlFacts, InitFacts};
    let (actions, _link) = bundle();
    actions.note_link_role(false);
    for (role, settled) in [(WhatAmI::Router, true), (WhatAmI::Peer, false)] {
        actions.admit_init(&ControlFacts::Init(InitFacts {
            is_ack: true,
            version: wz_codecs::wire_const::PROTOCOL_VERSION,
            whatami: role.to_wire(),
            zid: None,
            s: None,
            cookie: None,
        }));
        let mut read = !settled;
        let holds = holds_in(|| read = actions.peer_declarations_settled());
        assert_eq!(read, settled, "a dialled link whose InitAck said {role:?}");
        assert_eq!(holds, 0, "the role is read under no lock");
    }
}

/// A message's link is chosen once: the frame it is written in and the count of it read the one
/// choice. Turned red by a send that chooses again to count the message, or to write its frame.
#[cfg(all(
    feature = "transport-multilink",
    feature = "session-unicast",
    feature = "transport-stats",
    feature = "codec-push",
    not(feature = "tx-lend-only")
))]
mod one_link_choice {
    use super::bundle;
    use crate::transport_tx::LINKS_CHOSEN;

    #[test]
    fn a_message_counted_on_its_link_chooses_the_link_once() {
        let (actions, _link) = bundle();
        actions.set_peer_init_caps(Some(crate::peer_init_caps::PeerInitCaps {
            seq_num_res: 2,
            req_id_res: 2,
            batch_size: 1024,
        }));
        actions.enter_established();
        for (n, reliable) in [(1, true), (2, false), (3, true)] {
            LINKS_CHOSEN.with(|chosen| chosen.set(0));
            assert_eq!(actions.send_push_literal("a/b", b"x", reliable), Ok(()));
            assert_eq!(
                LINKS_CHOSEN.with(core::cell::Cell::get),
                1,
                "message {n} chose its link once"
            );
        }
    }
}
