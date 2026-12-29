// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of the core alone: a runtime whose locks are the standard library's and that spawns
//! nothing ([`TestRuntime`]), a clock that reads what the test set ([`SetClock`]), an entropy
//! that counts ([`Counting`]), a link that records what it is handed
//! ([`LifecycleRecordingDriver`]) and a script of what a link reads ([`QueueDriver`]), taken one
//! event at a time ([`poll_and_dispatch_one`]). A test runs on its own thread and nothing in it
//! waits, so its verdict is the code's and the bytes' alone.

use std::collections::VecDeque;
use std::future::Future;
use std::ops::Deref;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock, TryLockError};
use std::task::{Context, Poll};

use wz_runtime_core::{Runtime, RuntimeError, TimeSource, TimeoutElapsed};
use wz_session_core::close_reason::CloseReason;
use wz_session_core::drive::{self, DatagramReader, ReadFor, SessionEngine};
use wz_session_core::driver_loop::{DriverLoopOutcome, EventSink, IterationEvent, Unread};
use wz_session_core::entropy::{EntropySource, EntropyUnavailable};
use wz_session_core::limits::SessionLimits;
use wz_session_core::link::{
    BoxedLinkDriver, CloseWait, HeapRefused, LinkEvent, LinkSendOutcome, LocalHeld, LostCause,
    OwnLocked, RxFrame, SessionRuntime, ShareValues, WrapsActions,
};
use wz_session_core::owned_row::OwnedRow;
use wz_session_core::policy::{
    EstablishmentFailure, HandshakeStrayMessage, Original, SessionPolicy, SnResolution,
};
use wz_session_core::policy_binding::PolicyValue;
use wz_session_core::reliability::Reliability;
use wz_session_core::row_link::RowHold;
use wz_session_core::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};
use wz_session_core::session_init_params::{
    KeepAliveConf, LinkRxConf, SessionInitParams, TxQueueConf,
};
use wz_session_core::signing_key::SigningKey;
use wz_session_core::WhatAmI;

/// The bundle of a session of this runtime.
pub(super) type SessionLinkActions =
    wz_session_core::session_actions::SessionLinkActions<TestRuntime, SetClock>;

/// The machine of a session of this runtime.
pub(super) type TestEngine = SessionEngine<TestRuntime, SetClock>;

/// The runtime the sessions are made over. Its locks are taken by the test's thread alone.
pub(super) struct TestRuntime;

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Runtime for TestRuntime {
    type JoinHandle<T>
        = std::future::Pending<Result<T, RuntimeError>>
    where
        T: Send + 'static;
    type Mutex<T>
        = Mutex<T>
    where
        T: Send + 'static;
    type RwLock<T>
        = RwLock<T>
    where
        T: Send + Sync + 'static;

    fn spawn<F>(&self, _fut: F) -> Self::JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        unreachable!("a session in its handshake spawns no task")
    }

    fn with_mutex_mut<T, U>(mutex: &Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        f(&mut held(mutex))
    }

    fn take_mutex_mut<T, U>(mutex: &Mutex<T>, wait: bool, f: impl FnOnce(&mut T) -> U) -> Option<U>
    where
        T: Send + 'static,
    {
        let mut value = if wait {
            held(mutex)
        } else {
            match mutex.try_lock() {
                Ok(value) => value,
                Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
                Err(TryLockError::WouldBlock) => return None,
            }
        };
        Some(f(&mut value))
    }

    fn new_mutex<T>(value: T) -> Mutex<T>
    where
        T: Send + 'static,
    {
        Mutex::new(value)
    }

    fn new_rwlock<T>(value: T) -> RwLock<T>
    where
        T: Send + Sync + 'static,
    {
        RwLock::new(value)
    }
}

impl ShareValues for TestRuntime {
    fn share<U>(value: U) -> Result<Arc<U>, HeapRefused> {
        Ok(Arc::new(value))
    }
}

/// The link a session of this runtime is made over.
type TestSink = Arc<dyn BoxedLinkDriver + Send + Sync>;

/// A send's hold of the link's row, lending its driver.
pub(super) struct TestHold<'a>(RowHold<'a, TestSink, AtomicU64>);

impl Deref for TestHold<'_> {
    type Target = dyn BoxedLinkDriver;

    fn deref(&self) -> &Self::Target {
        &**self.0
    }
}

impl SessionRuntime for TestRuntime {
    type LinkSink = TestSink;
    type Driver = dyn BoxedLinkDriver;
    type Shared<U> = Arc<U>;
    type Settings = wz_session_core::session_settings::OwnSettings;
    type IterationWork = ();
    type KernelPeer = wz_session_core::peer_row::PeerCommon<AtomicU64>;
    type EntropyDraw = Counting;
    type Flag = AtomicBool;
    type Word = AtomicU64;
    type Count = AtomicU32;
    type Local<T>
        = Mutex<T>
    where
        T: Send + 'static;

    fn new_local<T>(value: T) -> Mutex<T>
    where
        T: Send + 'static,
    {
        Mutex::new(value)
    }

    fn with_local<T, U>(local: &Mutex<T>, f: impl FnOnce(&mut T) -> U) -> Result<U, LocalHeld>
    where
        T: Send + 'static,
    {
        Ok(Self::with_mutex_mut(local, f))
    }

    type OwnLock<T>
        = Mutex<T>
    where
        T: OwnLocked;

    fn own_lock<T: OwnLocked>(value: T) -> Mutex<T> {
        Mutex::new(value)
    }

    fn with_own_lock<T: OwnLocked, U>(lock: &Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U {
        Self::with_mutex_mut(lock, f)
    }

    type ActionsHandle<T: TimeSource> =
        Arc<wz_session_core::session_actions::SessionLinkActions<Self, T>>;

    type LinkPlace = OwnedRow<TestSink, AtomicU64>;

    type LinkHold<'a> = TestHold<'a>;

    fn place_link(sink: TestSink) -> Self::LinkPlace {
        OwnedRow::of(sink)
    }

    fn hold_link(place: &Self::LinkPlace) -> Option<TestHold<'_>> {
        place.hold().map(TestHold)
    }
}

impl WrapsActions for TestRuntime {
    fn wrap_actions<T: TimeSource>(
        actions: wz_session_core::session_actions::SessionLinkActions<Self, T>,
    ) -> Result<Self::ActionsHandle<T>, HeapRefused> {
        Ok(Arc::new(actions))
    }
}

/// An entropy whose bytes count on from its last draw, so a test reads the same nonces each run
/// and no two of one session are alike.
pub(super) struct Counting(pub(super) u8);

impl EntropySource for Counting {
    fn try_fill_bytes(&mut self, buf: &mut [u8]) -> Result<(), EntropyUnavailable> {
        for byte in buf {
            self.0 = self.0.wrapping_add(1);
            *byte = self.0;
        }
        Ok(())
    }
}

/// A clock that reads what the test set, zero at first. Its clones read the one time.
#[derive(Clone, Default)]
pub(super) struct SetClock(Arc<AtomicU64>);

impl SetClock {
    /// A clock that reads zero.
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Every reading from here on is `ms`.
    pub(super) fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::Relaxed);
    }
}

/// [`TimeSource::timeout`] of a clock no wait moves: the outcome is the future's own.
struct NeverExpires<F: Future>(Pin<Box<F>>);

impl<F: Future> Future for NeverExpires<F> {
    type Output = Result<F::Output, TimeoutElapsed>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        self.0.as_mut().poll(cx).map(Ok)
    }
}

impl TimeSource for SetClock {
    fn now_monotonic_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    fn sleep(&self, _ms: u64) -> impl Future<Output = ()> + Send + '_ {
        std::future::ready(())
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

/// A link that records every frame it is handed and writes nowhere.
#[derive(Default)]
pub(super) struct LifecycleRecordingDriver {
    sends: Mutex<Vec<(Vec<u8>, Reliability)>>,
    opens: AtomicU32,
    closes: AtomicU32,
}

/// What a [`LifecycleRecordingDriver`] was handed by the time it was asked.
pub(super) struct LifecycleSnapshot {
    /// Every frame, in the order it was sent.
    pub(super) sends: Vec<(Vec<u8>, Reliability)>,
    /// How many times the session opened the link.
    pub(super) opens: u32,
    /// How many times the session closed the link.
    pub(super) closes: u32,
}

impl LifecycleRecordingDriver {
    pub(super) fn snapshot(&self) -> LifecycleSnapshot {
        LifecycleSnapshot {
            sends: held(&self.sends).clone(),
            opens: self.opens.load(Ordering::Relaxed),
            closes: self.closes.load(Ordering::Relaxed),
        }
    }
}

impl BoxedLinkDriver for LifecycleRecordingDriver {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        held(&self.sends).push((bytes.to_vec(), reliability));
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {
        self.opens.fetch_add(1, Ordering::Relaxed);
    }

    fn close(&self, _: CloseWait) {
        self.closes.fetch_add(1, Ordering::Relaxed);
    }
}

/// A `Frame` that carries one put. A repeat of its number is a repeat of what it carries, where an
/// empty reliable one under an old number is a datagram link's keep-alive.
pub(super) fn frame_of_a_put(sn: u64, reliable: bool) -> Vec<u8> {
    let push = wz_codecs::lent::Push {
        header: 0x1D,
        ..Default::default()
    };
    let mut frame = wz_session_wire_fixtures::craft_frame_wire(sn, reliable);
    frame.extend(wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec());
    frame
}

/// What a link reads, in order; a link that read it all is closed by its peer.
pub(super) struct QueueDriver(VecDeque<LinkEvent>);

impl QueueDriver {
    pub(super) fn with(events: Vec<LinkEvent>) -> Self {
        Self(events.into())
    }

    fn next(&mut self) -> LinkEvent {
        self.0.pop_front().unwrap_or(LinkEvent::Lost {
            cause: LostCause::PeerClosed,
        })
    }
}

/// The hand of a read that keeps the first outcome of its unit and none of its records.
struct FirstOutcome(Option<DriverLoopOutcome>);

impl EventSink for FirstOutcome {
    fn event(&mut self, event: IterationEvent<'_, '_>) {
        if let IterationEvent::Poll(outcome) = event {
            self.0.get_or_insert_with(|| outcome.clone());
        }
    }

    fn takes_units(&mut self, _begun: bool) {}
}

/// The next event of `link` read by the session's receive at the clock's time: the first outcome
/// it came to, `SideEffectOnly` for one that reported none.
pub(super) fn poll_and_dispatch_one(
    link: &mut QueueDriver,
    actions: &Arc<SessionLinkActions>,
    engine: &mut TestEngine,
) -> DriverLoopOutcome {
    let mut first = FirstOutcome(None);
    read_one_unit(link, actions, engine, &mut first);
    first.0.unwrap_or(DriverLoopOutcome::SideEffectOnly)
}

/// The next event of `link` read by the session's receive at the clock's time, each event of the
/// unit handed to `sink`: the outcome of a link that opened or was lost is one such event.
pub(super) fn read_one_unit(
    link: &mut QueueDriver,
    actions: &Arc<SessionLinkActions>,
    engine: &mut TestEngine,
    sink: &mut impl EventSink,
) {
    let outcome = match link.next() {
        LinkEvent::Rx(frame) => {
            drive::dispatch_datagram(
                &frame.bytes,
                ReadFor::new(actions, actions.kernel_peer()),
                engine,
                &mut DatagramReader::new(),
                actions.clock.now_monotonic_ms(),
                sink,
            );
            return;
        }
        LinkEvent::Ready => drive::dispatch_link_ready(engine),
        LinkEvent::Lost { cause } => drive::dispatch_link_lost(engine, cause, &mut Unread),
    };
    sink.event(IterationEvent::Poll(&outcome));
}

/// A session of `params` over `driver`, its machine not started.
pub(super) fn new_session_actions(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
    clock: SetClock,
) -> Result<Arc<SessionLinkActions>, HeapRefused> {
    SessionLinkActions::new_generic(driver, params, clock)
}

/// A session of `params` over `driver` at a clock that reads zero, and its machine at `Init`.
pub(super) fn new_session(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
) -> (Arc<SessionLinkActions>, TestEngine) {
    let actions = new_session_actions(driver, params, SetClock::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

/// The machine of `actions`, its nonces drawn from [`Counting`].
pub(super) fn new_session_engine(actions: &Arc<SessionLinkActions>) -> TestEngine {
    new_session_engine_drawing(actions, Counting(0))
}

/// [`new_session_engine`] of an engine that draws from `entropy`: two handshakes of one test that
/// must draw apart are each given a start of their own.
pub(super) fn new_session_engine_drawing(
    actions: &Arc<SessionLinkActions>,
    entropy: Counting,
) -> TestEngine {
    drive::new_session_engine(actions, entropy)
}

/// Walk `engine`'s dialled session to its establishment with the machine's events alone, no
/// message of the peer read.
pub(super) fn drive_to_established(engine: &mut TestEngine) {
    for event in [
        SessionFsmUnicastEvent::OutboundStart,
        SessionFsmUnicastEvent::LinkOpened,
        SessionFsmUnicastEvent::InitAckReceived,
        SessionFsmUnicastEvent::OpenAckReceived,
    ] {
        engine.process_event(event);
    }
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
}

/// Two sessions established with each other, and the link that recorded what the one that
/// dialled wrote.
pub(super) struct EstablishedPair {
    pub(super) init_actions: Arc<SessionLinkActions>,
    pub(super) resp_actions: Arc<SessionLinkActions>,
    pub(super) init_driver: Arc<LifecycleRecordingDriver>,
}

/// A session that dials and one that accepts, each offering what `apply_offer` stages on it, walked
/// through the whole handshake by the frames each of them wrote.
pub(super) fn establish_capability_pair(
    apply_offer: impl Fn(&Arc<SessionLinkActions>),
) -> EstablishedPair {
    establish_capability_pair_with_responder_engine(apply_offer).0
}

/// [`establish_capability_pair`] with the machine of the session that accepted, for a test that
/// reads what that session receives through the machine that took its handshake.
pub(super) fn establish_capability_pair_with_responder_engine(
    apply_offer: impl Fn(&Arc<SessionLinkActions>),
) -> (EstablishedPair, TestEngine) {
    let session = |zid: u8, driver: &Arc<LifecycleRecordingDriver>| {
        let mut params = fixture_session_init_params();
        params.zid = [zid; 4].into();
        let actions = new_session_actions(driver.clone(), params, SetClock::new())
            .expect("the heap has room");
        apply_offer(&actions);
        let mut engine = new_session_engine_drawing(&actions, Counting(zid));
        engine.initialize().unwrap_or_else(|never| match never {});
        (actions, engine)
    };
    let hand = |from: &LifecycleRecordingDriver,
                actions: &Arc<SessionLinkActions>,
                engine: &mut TestEngine| {
        let last = from.snapshot().sends.last().expect("a send").0.clone();
        let mut link = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(last))]);
        poll_and_dispatch_one(&mut link, actions, engine);
    };

    let init_driver = Arc::new(LifecycleRecordingDriver::default());
    let resp_driver = Arc::new(LifecycleRecordingDriver::default());
    let (init_actions, mut init_engine) = session(0x01, &init_driver);
    let (resp_actions, mut resp_engine) = session(0x02, &resp_driver);

    resp_engine.process_event(SessionFsmUnicastEvent::InboundStart);
    init_engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    init_engine.process_event(SessionFsmUnicastEvent::LinkOpened);
    hand(&init_driver, &resp_actions, &mut resp_engine);
    hand(&resp_driver, &init_actions, &mut init_engine);
    hand(&init_driver, &resp_actions, &mut resp_engine);
    hand(&resp_driver, &init_actions, &mut init_engine);
    for engine in [&init_engine, &resp_engine] {
        assert_eq!(
            engine.get_current_state(),
            SessionFsmUnicastState::Established
        );
    }

    let pair = EstablishedPair {
        init_actions,
        resp_actions,
        init_driver,
    };
    (pair, resp_engine)
}

/// Whether the build's domain holds `value` of `handshake-stray-message`, for a test that runs
/// under it. Where it does not, a selection of it is held to its refusal here, so a test that stops
/// on `false` has checked what the build does with the value.
pub(super) fn stray_message_is_selectable(value: HandshakeStrayMessage) -> bool {
    let held = <HandshakeStrayMessage as PolicyValue>::DOMAIN.contains(value);
    if !held {
        assert!(
            fixture_session_init_params()
                .policy
                .select_handshake_stray_message(value)
                .is_err(),
            "a value the build's domain leaves out is refused"
        );
    }
    held
}

/// The parameters every session here is made with where a test names no other: zenoh's own policy,
/// a fixed identity and a fixed key, so the bytes a session writes are the same each run.
pub(super) fn fixture_session_init_params() -> SessionInitParams {
    let policy = SessionPolicy::of_original(Original::Zenoh);
    SessionInitParams {
        whatami: WhatAmI::Peer,
        zid: [0x01; 4].into(),
        seq_num_res: SnResolution::Bits8,
        req_id_res: 0,
        batch_size: 0,
        lease_ms: 10_000,
        keep_alive: KeepAliveConf::default(),
        initial_sn: 0,
        cookie: Vec::new(),
        tx_queue: TxQueueConf::of_snapshot(&policy, &SessionLimits::BUILD),
        link_rx: LinkRxConf::default(),
        policy,
        limits: SessionLimits::BUILD,
        cookie_signing_key: SigningKey::new(vec![0xAB; 32])
            .expect("a key of 32 bytes")
            .into(),
        region: None,
    }
}

/// Every value of `establishment-failure` this build's domain keeps, each with
/// [`fixture_session_init_params`] at it. What the peer reads differs by the value
/// ([`close_the_peer_reads`]); the state the session ends in and the reason it recorded do not.
pub(super) fn fixture_params_of_each_establishment_failure(
) -> Vec<(EstablishmentFailure, SessionInitParams)> {
    [
        EstablishmentFailure::CloseWithReason,
        EstablishmentFailure::Fin,
    ]
    .into_iter()
    .filter_map(|failure| {
        let mut params = fixture_session_init_params();
        params.policy.select_establishment_failure(failure).ok()?;
        Some((failure, params))
    })
    .collect()
}

/// The reason byte of the Close the peer of an establishment that failed for `reason` reads under
/// `failure`, `None` where it reads the end of the stream alone.
pub(super) fn close_the_peer_reads(
    failure: EstablishmentFailure,
    reason: CloseReason,
) -> Option<u8> {
    match failure {
        EstablishmentFailure::CloseWithReason => Some(reason as u8),
        EstablishmentFailure::Fin => None,
    }
}
