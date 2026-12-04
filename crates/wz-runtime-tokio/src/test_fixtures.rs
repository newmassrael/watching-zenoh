// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Crate-local fixtures for `wz-runtime-tokio`'s OWN unit tests.
//!
//! These live INSIDE the crate (compiled under `#[cfg(test)]`) rather
//! than in the `wz-runtime-tokio-test-support` sibling on purpose. The
//! sibling depends on `wz-runtime-tokio`, so a unit test that sourced
//! its `SessionLinkActions` / `RecordingLinkDriver` from the sibling
//! would receive the dev-dependency cycle's SECOND `wz-runtime-tokio`
//! copy — a distinct type that cannot be handed to the crate-local
//! `Session::new` and exposes no `pub(crate)` / private API here (see
//! the `feedback-test-support-dev-dep-cycle` note). Built locally,
//! these produce the same crate version the unit tests compile against,
//! so `build_session`, the `reconstruct_outbound_keyexpr` shape table,
//! and the wire-byte send guards all converge onto ONE fixture with no
//! per-test exceptions.
//!
//! `fixture_session_init_params` deliberately stays in the sibling: the
//! integration tests (`tests/*.rs`) consume it, and it returns a
//! `wz-session-core` type (`SessionInitParams`) that is SHARED across
//! both `wz-runtime-tokio` copies in the graph — so importing it across
//! the boundary here is sound (unlike a `wz-runtime-tokio`-defined type
//! such as `SessionLinkActions`). The recording driver + actions
//! builders are the ONLY surface that must be crate-local.

use std::sync::{Arc, Mutex};

use wz_runtime_tokio_test_support::fixture_session_init_params;

// R2290 — imported for `ObserverProbeLinkDriver` only, so it carries that
// type's feature union: an unused import is `-D warnings` in the
// `--no-default-features` subsets, exactly as the type itself was dead code.
#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
use crate::observer::ApplicationLayerObserver;
use crate::runtime_impl::TokioTime;
use crate::session_glue::{
    new_session_actions, BoxedLinkDriver, LinkSendOutcome, SessionInitParams, SessionLinkActions,
};
use crate::Reliability;

/// Test [`BoxedLinkDriver`] that records every outbound frame so a
/// behavioural guard can assert the emitted wire bytes / reliability
/// channel, or the *no-emit* half of a typed-reject contract
/// (`frame_count() == 0` — "no wire bytes leave on Err").
pub(crate) struct RecordingLinkDriver {
    /// Every frame, in the order it was handed over, each with its channel and
    /// (R2919) the priority it arrived at: what `send_prioritized` was handed,
    /// or `Priority::DEFAULT` for a bare `send_blocking`. One entry under one
    /// lock, so a thread that counts the frames while another records one sees
    /// the frame whole or not at all; the priorities were a second vector once,
    /// and a count taken between the two pushes found them unequal.
    frames: Mutex<Vec<(Vec<u8>, Reliability, wz_session_core::qos::Priority)>>,
    /// Each time the session raised the link's fence ([`BoxedLinkDriver::tx_fence`]), the number
    /// of frames it had handed over by then.
    fences: Mutex<Vec<usize>>,
    /// Each time the session asked the link to pull what it staged ([`BoxedLinkDriver::tx_staged`]),
    /// the number of frames it had handed over by then. The recorder pulls nothing itself.
    staged: Mutex<Vec<usize>>,
    /// R2943 — the link this recorder stands for, when a test needs one:
    /// egress selection reads a link's intrinsic reliability class off its
    /// kind. `None` (the default) is a driver that names no kind.
    subject: Option<wz_session_core::link::LinkSubject>,
    /// What [`BoxedLinkDriver::batch_length_prefixed`] answers: `true` for a
    /// recorder that stands for a streamed link's driver, so the session spends
    /// the length's bytes of the batch on it. The recorder keeps the frames
    /// without the length either way.
    length_prefixed: bool,
    /// The bound of the best-effort frames, carried bare, when the recorder stands
    /// for a link that carries them apart from its reliable ones (a QUIC link with
    /// a datagram companion): what [`BoxedLinkDriver::link_mtu_for`] answers for
    /// them, with [`BoxedLinkDriver::batch_length_prefixed_for`] `false`. `None`
    /// is a link that carries both classes the same way.
    best_effort_mtu: Option<usize>,
}

impl RecordingLinkDriver {
    /// Number of frames observed via `send_blocking` so far.
    pub(crate) fn frame_count(&self) -> usize {
        self.frames
            .lock()
            .expect("recording driver mutex poisoned")
            .len()
    }

    /// Wire bytes of the `idx`-th recorded frame (panics if absent), so
    /// a wire-byte assertion can compare against an independently encoded
    /// expectation without reaching into the driver's private storage.
    pub(crate) fn frame_bytes(&self, idx: usize) -> Vec<u8> {
        self.frames.lock().expect("recording driver mutex poisoned")[idx]
            .0
            .clone()
    }

    /// Reliability channel the `idx`-th recorded frame was emitted on
    /// (panics if absent) — pins the action layer's reliable/best-effort
    /// channel pick (e.g. Close + Reply are reliable-only).
    pub(crate) fn frame_reliability(&self, idx: usize) -> Reliability {
        self.frames.lock().expect("recording driver mutex poisoned")[idx].1
    }

    /// R2919 — the priority the `idx`-th frame was handed to the link at
    /// (panics if absent): the key the link's writer queues it by.
    #[cfg(feature = "transport-qos")]
    pub(crate) fn frame_priority(&self, idx: usize) -> wz_session_core::qos::Priority {
        self.frames.lock().expect("recording driver mutex poisoned")[idx].2
    }

    /// The number of frames handed over at each raising of the fence, in order. Gated like its
    /// consumer, the test of what the session does around a declaration.
    #[cfg(all(feature = "declare-keyexpr", feature = "codec-push"))]
    pub(crate) fn fences(&self) -> Vec<usize> {
        self.fences
            .lock()
            .expect("recording driver mutex poisoned")
            .clone()
    }

    /// The number of frames handed over at each request to pull what was staged, in order. Gated
    /// like its consumers, the tests of the caller's batch window on a link that pulls.
    #[cfg(all(
        feature = "transport-batching",
        feature = "codec-push",
        feature = "codec-frame"
    ))]
    pub(crate) fn staged_requests(&self) -> Vec<usize> {
        self.staged
            .lock()
            .expect("recording driver mutex poisoned")
            .clone()
    }

    /// Discard all recorded frames — lets a test ignore set-up emits (e.g. a
    /// register-time bootstrap flood) so a later `frame_count()` counts only
    /// the frames the operation under test produced. Gated like its consumers
    /// (the tests of the region-hat forwarder) so a deny-warnings lane without
    /// `routing-router-hat` does not see it as dead code.
    #[cfg(feature = "routing-router-hat")]
    pub(crate) fn reset(&self) {
        self.frames
            .lock()
            .expect("recording driver mutex poisoned")
            .clear();
    }
}

impl BoxedLinkDriver for RecordingLinkDriver {
    fn send_blocking(&self, bytes: &[u8], reliability: Reliability) -> LinkSendOutcome {
        self.send_prioritized(bytes, reliability, wz_session_core::qos::Priority::DEFAULT)
    }
    fn send_prioritized(
        &self,
        bytes: &[u8],
        reliability: Reliability,
        priority: wz_session_core::qos::Priority,
    ) -> LinkSendOutcome {
        self.frames
            .lock()
            .expect("recording driver mutex poisoned")
            .push((bytes.to_vec(), reliability, priority));
        LinkSendOutcome::Sent
    }
    fn tx_fence(&self) {
        let handed = self.frame_count();
        self.fences
            .lock()
            .expect("recording driver mutex poisoned")
            .push(handed);
    }
    fn tx_staged(&self) {
        let handed = self.frame_count();
        self.staged
            .lock()
            .expect("recording driver mutex poisoned")
            .push(handed);
    }
    fn open_blocking(&self) {}
    fn close_blocking(&self) {}
    fn link_subject(&self) -> Option<&wz_session_core::link::LinkSubject> {
        self.subject.as_ref()
    }
    fn batch_length_prefixed(&self) -> bool {
        self.length_prefixed
    }
    fn link_mtu_for(&self, class: Reliability) -> usize {
        match (class, self.best_effort_mtu) {
            (Reliability::BestEffort, Some(mtu)) => mtu,
            _ => self.link_mtu(),
        }
    }
    fn batch_length_prefixed_for(&self, class: Reliability) -> bool {
        match (class, self.best_effort_mtu) {
            (Reliability::BestEffort, Some(_)) => false,
            _ => self.length_prefixed,
        }
    }
}

/// R2943 — [`recording_actions`] over a recorder that stands for a link of
/// `kind`, so egress selection sees that link's intrinsic reliability class.
/// Gated like its consumers: `multilink`'s `joined_qos_pair` and the forwarder's tests of a link
/// joined to a session (`router_forward::joined_link_tests`, which needs `transport-multilink`
/// alone, so a build with that feature and nothing else must still find this), and (R3111) the
/// auth segment's test of what a session declares on a link of each kind.
///
/// The gate is the union of those three consumers' own gates, each spelled as its module and
/// test spell it: wider, and a build that compiles none of them (`transport-multilink` without
/// `transport-qos` or the router, the multilink lanes of Layer C1) fails on dead code.
#[cfg(any(
    all(
        feature = "transport-multilink",
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ),
    all(feature = "transport-multilink", feature = "routing-router-hat"),
    all(feature = "session-extshm", unix)
))]
pub(crate) fn recording_actions_over(
    kind: wz_session_core::link::LinkKind,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = recording_driver_over(kind);
    let actions = established_actions(driver.clone(), fixture_session_init_params());
    (actions, driver)
}

/// The recorder [`recording_actions_over`] builds its session on, alone, for a
/// test that puts another driver layer in front of it (a lending one, in
/// `multilink`'s batch tests). Gated as that function is, its first caller.
#[cfg(any(
    all(
        feature = "transport-multilink",
        feature = "transport-qos",
        feature = "codec-push",
        feature = "codec-close"
    ),
    all(feature = "transport-multilink", feature = "routing-router-hat"),
    all(feature = "session-extshm", unix)
))]
pub(crate) fn recording_driver_over(
    kind: wz_session_core::link::LinkKind,
) -> Arc<RecordingLinkDriver> {
    Arc::new(RecordingLinkDriver {
        frames: Mutex::new(Vec::new()),
        fences: Mutex::new(Vec::new()),
        staged: Mutex::new(Vec::new()),
        subject: Some(wz_session_core::link::LinkSubject {
            kind: Some(kind),
            ..wz_session_core::link::LinkSubject::UNKNOWN
        }),
        length_prefixed: false,
        best_effort_mtu: None,
    })
}

/// Build a [`SessionLinkActions`] backed by a fresh [`RecordingLinkDriver`]
/// and the deterministic [`fixture_session_init_params`], established
/// ([`SessionLinkActions::enter_established`]) as a session that completed its
/// handshake stands, so a data send leaves. Returns both
/// handles so a caller can drive a signature-stable emit method and then
/// assert on the emitted frames (count / bytes / reliability).
pub(crate) fn recording_actions() -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    recording_actions_with_params(fixture_session_init_params())
}

/// [`recording_actions`] variant that accepts caller-supplied
/// [`SessionInitParams`]. Use when a wire-byte assertion depends on a
/// specific field — typically `initial_sn`, which seeds
/// `next_outbound_frame_sn` and therefore the SN byte of every emitted
/// Frame. Build the params from [`fixture_session_init_params`] and
/// override only the asserted field so the rest stays on the SSOT.
pub(crate) fn recording_actions_with_params(
    params: SessionInitParams,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = recording_driver();
    (established_actions(driver.clone(), params), driver)
}

/// [`recording_actions_with_params`] before establishment: a bundle mid-handshake, for a test
/// whose subject is what the handshake messages it feeds write. One that sends after them
/// enters establishment itself ([`SessionLinkActions::enter_established`]), as the session
/// machine does once the Open exchange is over.
pub(crate) fn handshaking_actions_with_params(
    params: SessionInitParams,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = recording_driver();
    let actions =
        new_session_actions(driver.clone(), params, TokioTime::new()).expect("the heap has room");
    (actions, driver)
}

/// A bundle over `driver` with `params`, established ([`SessionLinkActions::enter_established`])
/// as a session that completed its handshake stands: the one door every fixture here that sends
/// data takes, since a session refuses a data send before establishment. A test that sets an
/// offer the handshake settles first (QoS, lowlatency) builds its bundle and enters establishment
/// after it instead.
pub(crate) fn established_actions(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
    params: SessionInitParams,
) -> Arc<SessionLinkActions> {
    let actions = new_session_actions(driver, params, TokioTime::new()).expect("the heap has room");
    actions.enter_established();
    actions
}

/// A4 — a bare [`RecordingLinkDriver`] handle, for tests that place the
/// recorder under a session themselves (a reconnect's placement) instead of
/// using it as the driver the actions are made over.
pub(crate) fn recording_driver() -> Arc<RecordingLinkDriver> {
    Arc::new(RecordingLinkDriver {
        frames: Mutex::new(Vec::new()),
        fences: Mutex::new(Vec::new()),
        staged: Mutex::new(Vec::new()),
        subject: None,
        length_prefixed: false,
        best_effort_mtu: None,
    })
}

/// [`handshaking_actions_with_params`] over a recorder that stands for a streamed
/// link's driver ([`BoxedLinkDriver::batch_length_prefixed`] answers `true`), for
/// a test of what the session leaves of a batch for its frame on such a link. Not
/// established: the test feeds the InitAck the batch is negotiated by, then establishes.
#[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
pub(crate) fn recording_actions_length_prefixed(
    params: SessionInitParams,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = Arc::new(RecordingLinkDriver {
        frames: Mutex::new(Vec::new()),
        fences: Mutex::new(Vec::new()),
        staged: Mutex::new(Vec::new()),
        subject: None,
        length_prefixed: true,
        best_effort_mtu: None,
    });
    let actions =
        new_session_actions(driver.clone(), params, TokioTime::new()).expect("the heap has room");
    (actions, driver)
}

/// [`recording_actions_length_prefixed`] over a recorder that also stands for a
/// datagram companion: its best-effort frames are bounded by `best_effort_mtu`
/// and carried with no length in front, for a test of what the session leaves
/// of a batch for each class on such a link. Not established, for the reason
/// [`recording_actions_length_prefixed`] is not.
#[cfg(all(feature = "transport-fragmentation", feature = "codec-push"))]
pub(crate) fn recording_actions_with_datagram_companion(
    params: SessionInitParams,
    best_effort_mtu: usize,
) -> (Arc<SessionLinkActions>, Arc<RecordingLinkDriver>) {
    let driver = Arc::new(RecordingLinkDriver {
        frames: Mutex::new(Vec::new()),
        fences: Mutex::new(Vec::new()),
        staged: Mutex::new(Vec::new()),
        subject: None,
        length_prefixed: true,
        best_effort_mtu: Some(best_effort_mtu),
    });
    let actions =
        new_session_actions(driver.clone(), params, TokioTime::new()).expect("the heap has room");
    (actions, driver)
}

/// R2371 — a link driver that REFUSES every write, reporting the refusal
/// through [`LinkSendOutcome`].
///
/// The `transport-stats` atom's `n_dropped` counter charges exactly this event,
/// and before R2371 no fixture could produce it: the driver seam returned `()`,
/// so a refused write was indistinguishable from a delivered one everywhere
/// above the driver. A real UDP driver refuses on an oversize datagram, which
/// needs a socket and a payload past the link MTU to reproduce; this refuses on
/// contract, which is what lets the COUNTER be tested rather than the guard.
///
/// It still records, so a test can assert the bytes were offered — a driver that
/// refused by never being called would pass a `n_dropped == 0` assertion for the
/// wrong reason.
///
/// R2423 (open-debt item 688) — the gate moved from `transport-stats` to
/// `codec-push` because the refusal has a SECOND consumer now, and it is not a
/// counter: `emit_on_link` disposes of each [`LinkDropCause`] on the F2 send
/// gate, so this fixture is what witnesses that disposition per cause. That
/// consumer is in the DEFAULT feature set, where the stats one is not, which is
/// the whole reason the population had to widen.
#[cfg(feature = "codec-push")]
pub(crate) struct RefusingLinkDriver {
    offered: Mutex<Vec<Vec<u8>>>,
    cause: wz_session_core::link::LinkDropCause,
}

#[cfg(feature = "codec-push")]
impl RefusingLinkDriver {
    /// How many writes were offered to (and refused by) this driver.
    pub(crate) fn offered_count(&self) -> usize {
        self.offered
            .lock()
            .expect("refusing driver mutex poisoned")
            .len()
    }
}

#[cfg(feature = "codec-push")]
impl BoxedLinkDriver for RefusingLinkDriver {
    fn send_blocking(&self, bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        self.offered
            .lock()
            .expect("refusing driver mutex poisoned")
            .push(bytes.to_vec());
        LinkSendOutcome::Dropped(self.cause)
    }
    fn open_blocking(&self) {}
    fn close_blocking(&self) {}
}

/// A [`SessionLinkActions`] whose driver refuses every write with `cause`.
#[cfg(feature = "codec-push")]
pub(crate) fn refusing_actions(
    cause: wz_session_core::link::LinkDropCause,
) -> (Arc<SessionLinkActions>, Arc<RefusingLinkDriver>) {
    let driver = Arc::new(RefusingLinkDriver {
        offered: Mutex::new(Vec::new()),
        cause,
    });
    let actions = established_actions(driver.clone(), fixture_session_init_params());
    (actions, driver)
}

/// R2290 (open-debt item 626) — a link driver that answers, per emitted frame,
/// whether the session's observer mutex was LOCKABLE at the instant those
/// bytes left and, when it was, whether the entity under test was still in its
/// registry; and, per ask for room, whether the observer was lockable then.
///
/// The drive thread's dispatch reads the subscriber and token registries
/// under the observer mutex to answer a peer's Interest, so a
/// retraction must not leave while the registry still holds what it retracts:
/// a drain in that window would announce the entity after its retraction. The
/// teardown therefore retires the entity first, under the observer, and emits
/// the retraction after letting the observer go, because the emit may wait for
/// room on a full link and nothing that waits for an event may hold the
/// observer (the drive thread needs it to go on). "Emitted with the observer
/// free and the entity already gone" is the property, and the room ask is
/// where the wait would be. A same-thread `try_with` on the session's
/// non-reentrant [`crate::sync::PlainMutex`] answers `None`, which is what
/// makes "not lockable" mean "held by this thread" rather than "contended".
///
/// The room ask also waits on a condition variable for no time at all, as a
/// full link's queue does for real: under the lock-order checker of a debug
/// build that wait is refused when any lock but a conduit's is held, which is
/// how the stability suite found the observer held across it.
///
/// Deliberately a link driver rather than a probe wired into one handle: the
/// retract reaches the wire the same way on every plane (subscriber, token,
/// queryable), so ONE probe covers the population instead of one per handle.
///
/// GATED AS THE UNION OF ITS CONSUMERS, exactly like `recording_driver`'s
/// `session-reconnect` sibling and `RecordingLinkDriver::reset`'s
/// `routing-router-hat` one: the tests that use it are
/// `all(declare-subscriber, declare-undeclare)`, `liveliness-token` and
/// `all(query-queryable, codec-response-final)`, and a
/// `--no-default-features` subset that compiles none must not see this as
/// dead code. Measured: gate 4b refused a push because nine such legs died at
/// `-D dead-code` rather than printing a libtest summary — the failure is a
/// COMPILE one in a feature combination no default-feature lane builds, which
/// is why `cargo test -p wz-runtime-tokio` was green the whole time.
#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
pub(crate) struct ObserverProbeLinkDriver {
    /// The observer to probe and the question that says whether the entity under test is still
    /// registered in it, installed AFTER the session exists (a driver is built before the session
    /// it belongs to). `None` = not yet armed, and an unarmed frame records nothing, which is how
    /// set-up emits are kept out of the population.
    armed: Mutex<Option<ObserverProbe>>,
    /// One entry per frame emitted while armed: `None` = the observer mutex was held (the emit
    /// was inside the acquisition), `Some(registered)` = it was free, and whether the entity
    /// under test was still registered at that instant.
    emitted: Mutex<Vec<Option<bool>>>,
    /// One entry per ask for room while armed: whether the observer mutex was free then.
    room_asks: Mutex<Vec<bool>>,
    /// The lock and the condition variable of the probe's own queue, which the ask for room
    /// waits on for no time, as a full link's queue waits on its own.
    room_lock: crate::sync::PlainMutex<()>,
    room: crate::sync::PlainCondvar,
}

/// What [`ObserverProbeLinkDriver::arm`] installs.
#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
struct ObserverProbe {
    observer: Arc<crate::sync::PlainMutex<ApplicationLayerObserver>>,
    registered: Box<dyn Fn(&ApplicationLayerObserver) -> bool + Send + Sync>,
}

#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
impl ObserverProbeLinkDriver {
    /// Start probing against `observer`, reading whether the entity under test is still
    /// registered with `registered`. Call after the set-up emits so the recorded population is
    /// exactly the frames under test.
    pub(crate) fn arm(
        &self,
        observer: Arc<crate::sync::PlainMutex<ApplicationLayerObserver>>,
        registered: impl Fn(&ApplicationLayerObserver) -> bool + Send + Sync + 'static,
    ) {
        *self.armed.lock().expect("probe arm mutex poisoned") = Some(ObserverProbe {
            observer,
            registered: Box::new(registered),
        });
    }

    /// One entry per frame emitted since [`Self::arm`], in emit order (see `emitted`).
    pub(crate) fn emits(&self) -> Vec<Option<bool>> {
        self.emitted
            .lock()
            .expect("probe log mutex poisoned")
            .clone()
    }

    /// One flag per ask for room since [`Self::arm`]: whether the observer was free.
    pub(crate) fn room_asks(&self) -> Vec<bool> {
        self.room_asks
            .lock()
            .expect("probe log mutex poisoned")
            .clone()
    }
}

#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
impl BoxedLinkDriver for ObserverProbeLinkDriver {
    fn send_blocking(&self, _bytes: &[u8], _reliability: Reliability) -> LinkSendOutcome {
        let armed = self.armed.lock().expect("probe arm mutex poisoned");
        if let Some(probe) = armed.as_ref() {
            // The probe holds the observer only for the closure, so it never
            // holds it past the measurement.
            let seen = probe.observer.try_with(|obs| (probe.registered)(obs));
            self.emitted
                .lock()
                .expect("probe log mutex poisoned")
                .push(seen);
        }
        LinkSendOutcome::Sent
    }
    fn wait_for_room(
        &self,
        priority: wz_session_core::qos::Priority,
        wait: wz_session_core::link::RoomWait,
    ) -> wz_session_core::link::RoomAnswer {
        let _ = (priority, wait);
        {
            let armed = self.armed.lock().expect("probe arm mutex poisoned");
            if let Some(probe) = armed.as_ref() {
                let free = probe.observer.try_with(|_| ()).is_some();
                self.room_asks
                    .lock()
                    .expect("probe log mutex poisoned")
                    .push(free);
            }
        }
        let waited = self
            .room
            .wait_timeout(self.room_lock.guard(), std::time::Duration::ZERO)
            .expect("never poisoned");
        drop(waited);
        wz_session_core::link::RoomAnswer::at_once(wz_session_core::link::LinkRoom::Free)
    }
    fn open_blocking(&self) {}
    fn close_blocking(&self) {}
}

/// [`recording_actions`] twin backed by an `ObserverProbeLinkDriver` (a code
/// span, not a link: the type is behind the same feature union as this fn, and
/// a doc link into a `cfg`-absent item is a BROKEN one Layer C1bz counts).
#[cfg(any(
    all(feature = "declare-subscriber", feature = "declare-undeclare"),
    feature = "liveliness-token",
    all(feature = "query-queryable", feature = "codec-response-final")
))]
pub(crate) fn probing_actions() -> (Arc<SessionLinkActions>, Arc<ObserverProbeLinkDriver>) {
    let driver = Arc::new(ObserverProbeLinkDriver {
        armed: Mutex::new(None),
        emitted: Mutex::new(Vec::new()),
        room_asks: Mutex::new(Vec::new()),
        room_lock: crate::sync::PlainMutex::new(()),
        room: crate::sync::PlainCondvar::new(),
    });
    let actions = established_actions(driver.clone(), fixture_session_init_params());
    (actions, driver)
}

/// A4 — [`recording_actions`] variant that accepts the caller's driver
/// (e.g. a [`RecordingLinkDriver`] it keeps a handle on, to place another
/// link after it) while keeping the deterministic
/// [`fixture_session_init_params`]. Gated like its sole consumer
/// (`session_glue::reconnect_tx_tests`) so the C1j deny-warnings subset
/// lane (no `session-reconnect`) does not see it as dead code.
#[cfg(feature = "session-reconnect")]
pub(crate) fn recording_actions_with_driver(
    driver: Arc<dyn BoxedLinkDriver + Send + Sync>,
) -> Arc<SessionLinkActions> {
    established_actions(driver, fixture_session_init_params())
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
#[cfg(feature = "routing-router-hat")]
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
