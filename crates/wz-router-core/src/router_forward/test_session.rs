// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The sessions the router's own tests hand it as faces, made of nothing but the session core:
//! a runtime of the host's locks ([`TestRuntime`]), a clock that stands ([`TestClock`]), a link that
//! records what it is handed ([`RecordingLinkDriver`]) and the params every such session is made
//! with ([`fixture_session_init_params`]).

use std::future::Future;
use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use wz_host_sync::{Mutex, MutexGuard, RwLock};
use wz_runtime_core::{Runtime, RuntimeError, TimeSource, TimeoutElapsed};
use wz_session_core::link::{
    BoxedLinkDriver, HeapRefused, LinkKind, LinkSendOutcome, LocalHeld, OwnLocked, SessionRuntime,
    ShareValues,
};
use wz_session_core::owned_row::OwnedRow;
use wz_session_core::reliability::Reliability;
use wz_session_core::row_link::RowHold;
use wz_session_core::session_init_params::SessionInitParams;

use super::test_engine::TestLocks;
use super::FaceRouter;

/// A runtime whose locks are the host's and which runs no task.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct TestRuntime;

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
        unreachable!("a session the router's tests hand it spawns no task")
    }

    fn with_mutex_mut<T, U>(mutex: &Mutex<T>, f: impl FnOnce(&mut T) -> U) -> U
    where
        T: Send + 'static,
    {
        f(&mut mutex.lock())
    }

    fn take_mutex_mut<T, U>(mutex: &Mutex<T>, wait: bool, f: impl FnOnce(&mut T) -> U) -> Option<U>
    where
        T: Send + 'static,
    {
        let mut held = if wait {
            mutex.lock()
        } else {
            mutex.try_lock()?
        };
        Some(f(&mut held))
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

/// The test runtime's entropy: none, so a handshake mints no cookie. The router's tests hand it
/// sessions past their handshake.
#[cfg(wz_unicast_runtime_items)]
pub(crate) struct NoEntropy;

#[cfg(wz_unicast_runtime_items)]
impl wz_session_core::entropy::EntropySource for NoEntropy {
    fn try_fill_bytes(
        &mut self,
        _buf: &mut [u8],
    ) -> Result<(), wz_session_core::entropy::EntropyUnavailable> {
        Err(wz_session_core::entropy::EntropyUnavailable)
    }
}

/// The link the test runtime's sessions are made over.
type TestSink = Arc<dyn BoxedLinkDriver + Send + Sync>;

/// A send's hold of a test session's link row, lending its driver.
pub(crate) struct TestHold<'a>(RowHold<'a, TestSink, AtomicU64>);

impl std::ops::Deref for TestHold<'_> {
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
    #[cfg(wz_unicast_runtime_items)]
    type EntropyDraw = NoEntropy;
    type Flag = std::sync::atomic::AtomicBool;
    type Word = AtomicU64;
    type Count = std::sync::atomic::AtomicU32;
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

    #[cfg(wz_unicast_runtime_items)]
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

#[cfg(wz_wrap_actions)]
impl wz_session_core::link::WrapsActions for TestRuntime {
    fn wrap_actions<T: TimeSource>(
        actions: wz_session_core::session_actions::SessionLinkActions<Self, T>,
    ) -> Result<Self::ActionsHandle<T>, HeapRefused> {
        Ok(Arc::new(actions))
    }
}

/// A clock that stands at its origin: a wait on it is ended by what it waits for, and never by the
/// time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TestClock;

impl TimeSource for TestClock {
    fn now_monotonic_ms(&self) -> u64 {
        0
    }

    fn now_monotonic_us(&self) -> u64 {
        0
    }

    fn sleep(&self, _ms: u64) -> impl Future<Output = ()> + Send + '_ {
        std::future::pending()
    }

    async fn timeout<F>(&self, _ms: u64, fut: F) -> Result<F::Output, TimeoutElapsed>
    where
        F: Future + Send + 'static,
        F::Output: Send,
    {
        Ok(fut.await)
    }
}

/// A session of the test runtime, as the router's tests hand it.
pub(crate) type SessionLinkActions =
    wz_session_core::session_actions::SessionLinkActions<TestRuntime, TestClock>;

/// A session's face as the router holds it in the tests.
pub(crate) type TestFace = crate::session_face::SessionFace<TestRuntime, TestClock>;

/// The router the tests run: the test sessions as faces, over [`TestLocks`].
pub(crate) type TestRouter = FaceRouter<TestFace, TestLocks>;

/// A link that records every frame it is handed, with its channel, and writes nowhere.
#[derive(Default)]
pub(crate) struct RecordingLinkDriver {
    frames: Mutex<Vec<(Vec<u8>, Reliability)>>,
    /// What the link says it is; one that says nothing is taken for one that may lose what it
    /// carries.
    kind: Option<LinkKind>,
}

impl RecordingLinkDriver {
    /// The recorder of a link of `kind`.
    #[cfg(feature = "shared-key-ids")]
    pub(crate) fn of_kind(kind: LinkKind) -> Self {
        Self {
            kind: Some(kind),
            ..Self::default()
        }
    }

    /// The frames handed so far.
    pub(crate) fn frame_count(&self) -> usize {
        self.held().len()
    }

    /// The bytes of the `idx`-th frame.
    pub(crate) fn frame_bytes(&self, idx: usize) -> Vec<u8> {
        self.held()[idx].0.clone()
    }

    /// The channel the `idx`-th frame was handed on.
    pub(crate) fn frame_reliability(&self, idx: usize) -> Reliability {
        self.held()[idx].1
    }

    /// Forget the frames handed so far, so that a test counts only what follows.
    pub(crate) fn reset(&self) {
        self.held().clear();
    }

    fn held(&self) -> MutexGuard<'_, Vec<(Vec<u8>, Reliability)>> {
        self.frames.lock()
    }
}

impl BoxedLinkDriver for RecordingLinkDriver {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.held().push((bytes.to_vec(), reliability));
        LinkSendOutcome::Sent
    }

    fn open_blocking(&self) {}

    fn close(&self, _: wz_session_core::link::CloseWait) {}

    fn link_kind(&self) -> Option<LinkKind> {
        self.kind
    }
}

/// The params every test session is made with: zenoh's own policy, a fixed identity, and the
/// sizes a session of two wz nodes agrees on.
pub(crate) fn fixture_session_init_params() -> SessionInitParams {
    use wz_session_core::policy::{Original, SessionPolicy, SnResolution};
    use wz_session_core::session_init_params::{KeepAliveConf, LinkRxConf, TxQueueConf};
    let policy = SessionPolicy::of_original(Original::Zenoh);
    SessionInitParams {
        whatami: wz_session_core::WhatAmI::Peer,
        zid: [0x01; 4].into(),
        seq_num_res: SnResolution::Bits8,
        // 32 bits, as every session of a node states: a link of fewer has no id for a 256th query
        // out at once.
        req_id_res: 2,
        batch_size: 0,
        lease_ms: 10_000,
        keep_alive: KeepAliveConf::default(),
        initial_sn: 0,
        cookie: Vec::new(),
        tx_queue: TxQueueConf::of_snapshot(&policy, &wz_session_core::limits::SessionLimits::BUILD),
        link_rx: LinkRxConf::default(),
        policy,
        limits: wz_session_core::limits::SessionLimits::BUILD,
        cookie_signing_key: wz_session_core::signing_key::SigningKey::new(vec![0xAB; 32])
            .expect("a key of 32 bytes")
            .into(),
        region: None,
    }
}

/// A session over `driver` with `params`, past its handshake, so that a data send leaves.
pub(crate) fn established_actions(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
) -> Arc<SessionLinkActions> {
    let actions =
        SessionLinkActions::new_generic(driver, params, TestClock).expect("the heap has room");
    actions.enter_established();
    actions
}

/// A session over a fresh [`RecordingLinkDriver`], past its handshake, and the recorder.
pub(crate) fn recording_actions() -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = Arc::new(RecordingLinkDriver::default());
    (
        established_actions(driver.clone(), fixture_session_init_params()),
        driver,
    )
}

/// R311y767 (carry N71) — refuse a forwarder that puts an ALIAS OF ITS OWN on a
/// face, by reading the bytes that face actually received.
///
/// ## The premise this binds
///
/// Every forwarder in this tree resolves an inbound keyexpr against the SOURCE
/// FACE's alias table alone, with no own-id space on the other side of the `M`
/// bit. R311y739 gave the four INBOUND planes the pair (pubsub, reply,
/// switchboard, liveliness all take `impl Into<MappingSpaces>`) and left the
/// forwarders peer-only. The consequence is a silent one: an `M=0` alias, one
/// naming an id the FORWARDER declared, resolves against nothing and is dropped
/// indistinguishably from a peer naming an id it never declared. That is correct
/// exactly while the forwarder declares no alias of its own — a premise, not an
/// oversight, and R311y766 turned it into a test for the switchboard kernel.
/// This is that test's shared form, so the two remaining forwarders do not each
/// grow their own copy of the classification.
///
/// ## Why it reuses `resolve_governed_keyexpr` instead of matching records
///
/// A hand-written match over `NetworkMessage` would have to know that
/// `DeclareSubscriber` / `Queryable` / `Token` carry the keyexpr INLINE while the
/// three undeclares carry it in an optional `ext_wire_expr` extension — and it
/// would silently miss an alias hiding in that extension the first time it got
/// the split wrong. `resolve_governed_keyexpr` is already this tree's SSOT for
/// exactly that question, documented as a one-place edit when a new governed kind
/// appears, so a new kind reaches this guard for free.
///
/// ## The classification, which is the whole trick
///
/// Each emitted record is resolved TWICE — against an EMPTY table and against
/// the source face's real one:
///
/// * `(Some, _)` — a literal. Resolvable with no table at all, so any peer
///   decodes it. This is the case that must hold, and it is counted.
/// * `(None, Some(k))` — AN ALIAS THE FORWARDER PASSED THROUGH. Unresolvable
///   without a table, resolvable with the source's, so the destination is being
///   handed an id only the SOURCE ever declared. The failure.
/// * `(None, None)` — the record carries no governed keyexpr (`Oam`, a
///   `ResponseFinal`, a Final `Interest`, an id-only undeclare). Ignored.
///
/// The `(None, Some)` split is why the source's table is a parameter rather than
/// this asserting on `None`: `None` alone cannot tell an alias from a record that
/// never had a keyexpr, and treating the second as a failure would red every
/// linkstate `Oam`.
///
/// ## It RETURNS the literals it saw
///
/// `literals > 0` is only an anti-vacuity floor, and a floor cannot tell a guard
/// that inspected all four of a scenario's planes from one that inspected a
/// single plane and shrugged at the rest. The caller pins the SET, which is this
/// workspace's standing rule for coverage claims — a count would keep passing
/// while a plane quietly stopped emitting.
pub(crate) fn assert_emits_no_alias_of_its_own(
    sink: &RecordingLinkDriver,
    source_aliases: &hashbrown::HashMap<u64, String>,
    what: &str,
) -> Vec<String> {
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_core::network_message::parse_frame_payload;

    let empty: hashbrown::HashMap<u64, String> = hashbrown::HashMap::new();
    let mut literals: Vec<String> = Vec::new();
    let mut passed_through: Vec<String> = Vec::new();
    for idx in 0..sink.frame_count() {
        let bytes = sink.frame_bytes(idx);
        // The forwarder's OWN bytes, so a parse failure is a defect and not a
        // shape this guard may skip past.
        let parsed = parse_inbound(&bytes).expect("the forwarder's own frame parses");
        let InboundFrame::Frame { payload, .. } = parsed else {
            continue;
        };
        let records = parse_frame_payload(&payload).expect("the forwarder's own batch parses");
        for record in records {
            let facts = crate::interceptor::JudgedFacts::of_message(&record, true);
            let as_literal = crate::interceptor::keyexpr::resolve_governed_keyexpr(&facts, &empty);
            let via_source =
                crate::interceptor::keyexpr::resolve_governed_keyexpr(&facts, source_aliases);
            match (as_literal, via_source) {
                (Some(k), _) => literals.push(k),
                (None, Some(k)) => passed_through.push(k),
                (None, None) => {}
            }
        }
    }
    assert!(
        passed_through.is_empty(),
        "{what} emitted {} keyexpr(s) that only the SOURCE face's alias table \
         can resolve: {passed_through:?}. The destination never declared those \
         ids. Every resolve site in this forwarder consults the source face's \
         peer table alone, so a peer answering such an alias with M=0 would be \
         dropped -- that is carry N39/N71, and this is the day it stopped being \
         latent. Give the face an own-id space and resolve through \
         MappingSpaces, as the four inbound planes have since R311y739",
        passed_through.len()
    );
    assert!(
        !literals.is_empty(),
        "{what} emitted no keyexpr-carrying record at all, so the assertion \
         above graded nothing"
    );
    literals.sort();
    literals
}
