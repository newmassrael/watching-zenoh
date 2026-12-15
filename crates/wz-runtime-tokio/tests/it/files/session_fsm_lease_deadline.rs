// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R77 — lease deadline driver wiring tests.
//!
//! Exercises `check_lease_deadline`, the production-shaped helper
//! that consumes `SessionLinkActions::last_inbound_at`
//! (populated by R72b on every inbound KeepAlive) and ends the link
//! when the window has elapsed: `link.failing -> Closing(Expired)` where
//! the session owes its peer a Close, `link.lost -> Closed` where not.
//!
//! This is the consumer wiring for the R72b lease-timestamp slot
//! foreshadowed by `inbound_to_fsm_event`'s `KeepAlive -> None`
//! branch (lease-timer side effect orthogonal to the state graph).
//! Production driver loops compose this helper between
//! `poll_and_dispatch_one` iterations.
//!
//! R80 — split into per-branch `#[test]` fns (NoBaseline /
//! WithinLease / Expired / boundary). The mega-test pattern was
//! load-bearing only until R79 closed the cross-test race carry via
//! SCE upstream's per-instance ScriptEngine DI.

use std::sync::Arc;
// R294: lease deadline arithmetic migrated to u64 ms

use wz_runtime_core::TimeSource;
use wz_runtime_tokio::policy::LeaseExpiry;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastMachine, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    check_lease_deadline, new_session_actions, new_session_engine, BoxedLinkDriver, CloseReason,
    LeaseCheckOutcome, SessionActionsBinding, SessionLinkActions,
};
use wz_runtime_tokio_test_support::{fixture_session_init_params, NoopOutboundDriver};
use wz_session_core::close_reason::LEASE_EXPIRY_CLOSES;

fn fresh_setup() -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let actions = new_session_actions(outbound, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

/// What an expired lease leaves an established session in: Closing where the session core tells the
/// peer of the expiry (`lease-expiry-close`), and ended, as a lost link ends it, elsewhere.
fn assert_ended_by_the_lease(
    actions: &SessionLinkActions,
    engine: &SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    if LEASE_EXPIRY_CLOSES && actions.params.loss_tells_peer() {
        assert_eq!(engine.get_current_state(), S::Closing);
    } else {
        assert!(engine.is_in_final_state());
    }
}

fn drive_to_established(engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>) {
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::InitAckReceived);
    engine.process_event(E::OpenAckReceived);
    assert_eq!(engine.get_current_state(), S::Established);
}

// ── Scenario 1: pre-Established → NotMonitored, state unchanged. The
//                lease monitor is started by Established.onentry, so
//                before it there is no lease to check, whatever the
//                stamps hold.
#[test]
fn r77_not_monitored_pre_established() {
    let (actions, mut engine) = fresh_setup();
    // Do NOT drive to Established — both slots stay None.
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "keepalive slot starts empty"
    );
    assert!(
        actions.link.fact_established_at(|slot| *slot).is_none(),
        "established slot empty pre-Established"
    );
    assert!(
        !actions.link.lease_armed(),
        "no lease monitor runs before Established"
    );
    let pre_state = engine.get_current_state();

    let outcome = check_lease_deadline(&actions, &mut engine, actions.clock.now_monotonic_ms());
    assert_eq!(
        outcome,
        LeaseCheckOutcome::NotMonitored,
        "no monitor must surface NotMonitored; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        pre_state,
        "NotMonitored branch must NOT mutate FSM state"
    );
}

// ── The lease monitor is the machine's duty for Established alone: its
//    exit stops it, so the established stamp it leaves behind is no
//    deadline afterwards. A check far past that window raises nothing.
#[test]
fn lease_is_not_checked_once_established_is_left() {
    use wz_runtime_tokio::session_glue::lease_wake_deadline;
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(
        actions.link.lease_armed(),
        "Established entry starts the lease monitor"
    );
    let established = actions.link.fact_established_at(|slot| *slot).unwrap();

    engine.process_event(E::SessionClose);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert!(
        !actions.link.lease_armed(),
        "the exit from Established stops the lease monitor"
    );
    assert!(
        actions.link.fact_established_at(|slot| *slot).is_some(),
        "the established stamp outlives the state, so it cannot be the gate"
    );
    assert_eq!(
        lease_wake_deadline(&actions),
        None,
        "a stopped monitor arms no lease wake"
    );

    // 20 s past Established entry, twice the fixture lease.
    let outcome = check_lease_deadline(&actions, &mut engine, established + 20 * 1000);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::NotMonitored,
        "a lease check outside Established must not report an expiry; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closing);
}

// ── R84 Scenario A: drive_to_established populates established_at;
//                    no KeepAlive stamp; check shortly after Established
//                    entry → WithinLease via established_at fallback
//                    baseline (session-fsm §2.5)
#[test]
fn r84_within_lease_via_established_baseline_alone() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "no peer KeepAlive yet — only established_at populated"
    );
    let established = actions
        .link
        .fact_established_at(|slot| *slot)
        .expect("Established.onentry populated established_at via R84 hook");

    // 1ms after Established entry, well within 10s lease.
    let now = established + 1;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "established_at-only baseline within lease must surface WithinLease \
         (pre-R84 this was NoBaseline); got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

// ── R84 Scenario B: established_at only, clock advanced past lease
//                    → Expired via established_at baseline
#[test]
fn r84_expired_via_established_baseline_alone() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let established = actions.link.fact_established_at(|slot| *slot).unwrap();

    // 20s after Established entry, past the 10s fixture lease.
    let now = established + 20 * 1000;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::Expired,
        "established_at + 20s past 10s lease must surface Expired \
         (pre-R84 this was NoBaseline indefinitely — wire-spec gap); \
         got {outcome:?}"
    );
    // The expiry is told to the peer only where the session core does so (`lease-expiry-close`,
    // zenoh-pico's lease task); elsewhere it ends the session as a lost link does, as zenoh's
    // receive task ends the link.
    if LEASE_EXPIRY_CLOSES && actions.params.loss_tells_peer() {
        assert_eq!(
            engine.get_current_state(),
            S::Closing,
            "Expired via established_at must drive Established -> Closing"
        );
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Expired),
            "Closing.onentry must set close_reason=Expired"
        );
    } else {
        assert!(
            engine.is_in_final_state(),
            "Expired via established_at must end the session as a lost link does"
        );
        assert_eq!(actions.close_reason(), None, "and stage no reason");
    }
}

// ── R84 Scenario C: both slots populated; the more recent stamp wins
//                    via max(established_at, last_inbound_at).
//                    Stale established + recent KeepAlive ⇒ WithinLease.
#[test]
fn r84_keepalive_wins_over_stale_established_via_max() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let established = actions.link.fact_established_at(|slot| *slot).unwrap();

    // KeepAlive arrived 5s after Established. 6s after Established
    // (1s after KeepAlive) is well within 10s lease counted from
    // KeepAlive — but it would be Expired if counted from
    // established_at alone (5s + 6s = 11s > 10s lease — actually no,
    // 6s < 10s either way). Pick stale established that WOULD fail.
    //
    // Stage: established = T0, keepalive = T0 + 9s, now = T0 + 9.5s.
    // Counted from established: 9.5s < 10s ⇒ WithinLease (no expiry).
    // Counted from keepalive: 0.5s < 10s ⇒ WithinLease (no expiry).
    // Both paths agree here; tighten to a case where they diverge.
    //
    // Better: established = T0, keepalive = T0 + 11s, now = T0 + 12s.
    // Counted from established (stale): 12s >= 10s ⇒ Expired.
    // Counted from keepalive (recent): 1s < 10s ⇒ WithinLease.
    // max() picks keepalive ⇒ WithinLease (correct R84 semantics).
    let keepalive = established + 11 * 1000;
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(keepalive));
    let now = established + 12 * 1000;

    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "max(established=stale, keepalive=recent) baseline must pick keepalive \
         and surface WithinLease; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

// ── Scenario 2: stamp recent, now = stamp + 1ms (lease=10000ms)
//                → WithinLease, state unchanged
#[test]
fn r77_within_lease_when_stamp_recent() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    // Fixture lease_ms = 10_000 ⇒ 10s window (R311ku: always ms).
    let stamp = actions.clock.now_monotonic_ms();
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(stamp));
    let pre_state = engine.get_current_state();

    let now = stamp + 1;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "1ms < 10s lease must surface WithinLease; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        pre_state,
        "WithinLease branch must NOT mutate FSM state"
    );
}

// ── Scenario 3: stamp old, now = stamp + 20s (lease=10000ms)
//                → Expired, FSM Established -> Closing, close_reason
//                = Expired, trace surfaces Established.onexit +
//                Closing.onentry side effects
// R311fr — asserts Established.onexit stops the keepalive worker
// (count == 1); that action only exists when transport-keepalive is on.
#[cfg(feature = "transport-keepalive")]
#[test]
fn r77_expired_drives_established_to_closing() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let stamp = actions.clock.now_monotonic_ms();
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(stamp));

    let now = stamp + 20 * 1000;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::Expired,
        "20s >= 10s lease must surface Expired; got {outcome:?}"
    );
    let trace = actions.trace_snapshot();
    if LEASE_EXPIRY_CLOSES && actions.params.loss_tells_peer() {
        assert_eq!(
            engine.get_current_state(),
            S::Closing,
            "Expired must drive Established -> Closing via link.failing"
        );
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Expired),
            "Closing.onentry must set close_reason=Expired"
        );
        assert_eq!(
            trace.send_close_frame_with_reason, 1,
            "Closing.onentry must dispatch send_close_frame_with_reason"
        );
    } else {
        assert!(
            engine.is_in_final_state(),
            "Expired must end the session as a lost link does"
        );
        assert_eq!(actions.close_reason(), None, "with no reason staged");
        assert_eq!(trace.send_close_frame_with_reason, 0, "and no Close sent");
    }
    assert_eq!(
        trace.stop_keepalive_worker, 1,
        "Established.onexit must stop the keepalive worker"
    );
    assert_eq!(
        trace.stop_lease_monitor, 1,
        "Established.onexit must stop the lease monitor"
    );
}

/// The first reading at which the session's `lease-expiry` loses a peer last heard at `stamp`
/// under a lease of `lease_ms`, held to what that rule says: one past the whole lease, counted
/// from the end of the stamp's millisecond, under `after-last-receipt`; under `once-a-lease` the
/// judgment that ends the lease the receipt fell in, a lease or more and less than two after it.
fn lost_at(actions: &SessionLinkActions, stamp: u64, lease_ms: u64) -> u64 {
    let established = actions
        .link
        .fact_established_at(|slot| *slot)
        .expect("an established link holds its stamp");
    let rule = actions.params.policy.lease_expiry();
    let lost = rule.lost_at(established, stamp.max(established), lease_ms);
    match rule {
        LeaseExpiry::AfterLastReceipt => assert_eq!(
            lost,
            stamp + 1 + lease_ms,
            "a reading of stamp + lease can be less than a lease after a receipt late in the \
             stamp's millisecond"
        ),
        LeaseExpiry::OnceALease => assert!(
            (stamp + lease_ms..stamp + 2 * lease_ms).contains(&lost),
            "the judgment that ends the receipt's lease, {lost}, is a lease or more and less \
             than two after it, {stamp}"
        ),
    }
    lost
}

// ── Scenario 4: boundary — the first reading at which the session's
//                `lease-expiry` loses the peer → Expired, the one before
//                → WithinLease; the comparator is `>=`.
#[test]
fn r77_expired_at_exact_lease_boundary() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let stamp = actions.clock.now_monotonic_ms();
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(stamp));
    let lost = lost_at(&actions, stamp, 10_000);

    let outcome = check_lease_deadline(&actions, &mut engine, lost - 1);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "the reading before the boundary keeps the peer"
    );
    let outcome = check_lease_deadline(&actions, &mut engine, lost);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::Expired,
        "exact lease boundary must surface Expired (>= comparator)"
    );
    assert_ended_by_the_lease(&actions, &engine);
}

// ── R311kv: the governing window is min(local, peer-advertised) —
//    pico adopts min(open._lease, Z_TRANSPORT_LEASE) at OPEN arrival
//    (unicast/transport.c:193/269) and expires the session by it.
#[test]
fn r311kv_shorter_peer_lease_governs_deadline() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let stamp = actions.clock.now_monotonic_ms();
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(stamp));
    // Peer advertised 2s in its OPEN; local window is the fixture 10s.
    actions.fact_peer_open_lease_ms(|slot| *slot = Some(2_000));
    let lost = lost_at(&actions, stamp, 2_000);

    let outcome = check_lease_deadline(&actions, &mut engine, lost - 1);
    assert_eq!(outcome, LeaseCheckOutcome::WithinLease, "inside 2s window");
    let outcome = check_lease_deadline(&actions, &mut engine, lost);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::Expired,
        "the peer's 2s advertisement governs, not the local 10s"
    );
    assert_ended_by_the_lease(&actions, &engine);
}

// A peer advertising a LONGER lease than the local window governs the hold under `link-lease` =
// `peers`, as zenoh holds a link for its peer's lease, and the local window bounds it under
// `dialler-adopts`, as zenoh-pico adopts the smaller. Turned red by a deadline that reads one rule
// under both values.
#[test]
fn a_longer_peer_lease_governs_as_the_link_lease_says() {
    use wz_runtime_tokio::policy::LinkLease;
    let mut read = 0;
    for (value, governing) in [
        (LinkLease::Peers, 60_000),
        (LinkLease::DiallerAdopts, 10_000),
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_link_lease(value).is_err() {
            continue;
        }
        read += 1;
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(NoopOutboundDriver::default());
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        drive_to_established(&mut engine);
        let stamp = actions.clock.now_monotonic_ms();
        actions
            .link
            .fact_last_inbound_at(|slot| *slot = Some(stamp));
        actions.fact_peer_open_lease_ms(|slot| *slot = Some(60_000));

        let lost = lost_at(&actions, stamp, governing);
        assert_eq!(
            check_lease_deadline(&actions, &mut engine, lost - 1),
            LeaseCheckOutcome::WithinLease,
            "{value:?}: inside the {governing} ms window"
        );
        assert_eq!(
            check_lease_deadline(&actions, &mut engine, lost),
            LeaseCheckOutcome::Expired,
            "{value:?}: the {governing} ms window governs the peer's 60 s advertisement"
        );
        assert_ended_by_the_lease(&actions, &engine);
    }
    assert!(read > 0, "the build's domain holds a value of link-lease");
}

// ── R311la: any-RX lease baseline (zenoh-pico `_received` parity,
//    unicast/rx.c:88 — EVERY successfully decoded transport message
//    resets the lease, lease.c:141-149). The former KeepAlive-only
//    stamp expired sustained data-only flows: the R311kx TX
//    suppression guarantees a busy peer sends no KeepAlives, so the
//    peer's data frames are its liveness signal.

/// A DATA frame (T_MID_FRAME) resets the lease window exactly as a
/// KeepAlive does — the stamp lives at the `handle_inbound` success
/// chokepoint, not in the KeepAlive arm.
#[cfg(feature = "codec-frame")]
#[test]
fn r311la_data_frame_resets_lease_window() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "no inbound yet"
    );
    // Minimal reliable FRAME: header (T_MID_FRAME 0x05 | R 0x20) + VLE
    // sn 0 + empty payload batch.
    actions
        .handle_inbound(&[0x25, 0x00])
        .expect("minimal frame parses");
    let stamp = actions
        .link
        .fact_last_inbound_at(|slot| *slot)
        .expect("data frame stamps the RX-activity slot");

    let outcome = check_lease_deadline(&actions, &mut engine, stamp + 9_999);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "the data frame opened a fresh lease window"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

/// An `Unknown` MID does NOT stamp: zenoh-pico never reaches its
/// `_received` mark for an unrecognized MID (the decode fails before
/// rx.c:88), and wz tears the session down on the FramingError
/// projection anyway.
#[test]
fn r311la_unknown_mid_does_not_stamp() {
    let (actions, _engine) = fresh_setup();
    actions
        .handle_inbound(&[0x1F])
        .expect("unknown MID parses to InboundFrame::Unknown");
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "Unknown must not count as RX activity (pico decode-success scope)"
    );
}

/// The Finding-A regression pin, end-to-end: a session whose peer
/// sends ONLY data frames (no KeepAlives — exactly what the R311kx TX
/// suppression produces on a busy sender) survives well past the
/// adopted lease window. Wall-clock-short lease per the R76b loop
/// testing convention: 300 ms lease, a data frame every ~80 ms, run
/// ~3 windows. Pre-R311la this expired at established+300ms.
#[cfg(feature = "codec-frame")]
#[tokio::test]
async fn r311la_data_only_peer_survives_past_lease_window() {
    use std::sync::{Arc as StdArc, Mutex};
    use wz_runtime_core::TimeSource;
    use wz_runtime_tokio::session_glue::{
        drive_session_until_terminal, IterationEvent, SessionTimeouts,
    };
    use wz_runtime_tokio::{LinkDriver, Reliability, TxFrame};
    use wz_session_core::link::{LinkEvent, RxFrame};
    use wz_session_core::session_init_params::SessionInitParams;

    /// Yields one minimal data FRAME every 80 ms, forever — a peer
    /// that is busy publishing and (pico-parity) never sends a
    /// KeepAlive.
    struct PacedDataDriver {
        sn: u64,
    }
    impl LinkDriver for PacedDataDriver {
        async fn open(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn send(
            &mut self,
            _frame: &TxFrame<'_>,
            _reliability: Reliability,
        ) -> std::io::Result<()> {
            Ok(())
        }
        async fn close(&mut self) -> std::io::Result<()> {
            Ok(())
        }
        async fn poll_event(&mut self) -> LinkEvent {
            tokio::time::sleep(std::time::Duration::from_millis(80)).await;
            let sn = (self.sn & 0x7F) as u8;
            self.sn += 1;
            LinkEvent::Rx(RxFrame::new(vec![0x25, sn]))
        }
    }

    let params = SessionInitParams {
        lease_ms: 300,
        ..fixture_session_init_params()
    };
    let clock = TokioTime::new();
    let actions = new_session_actions(Arc::new(NoopOutboundDriver::default()), params, clock)
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_established(&mut engine);
    let started = clock.now_monotonic_ms();

    let mut driver = PacedDataDriver { sn: 0 };
    let lease_expired = StdArc::new(Mutex::new(0u32));
    let lease_for_cb = lease_expired.clone();
    let outcome = drive_session_until_terminal(
        &mut driver,
        &actions,
        &mut engine,
        // ~12 data events x 80 ms ≈ 960 ms ≈ 3 lease windows, plus the
        // interleaved deadline wakes.
        Some(24),
        &clock,
        &SessionTimeouts::spec_defaults(),
        |event| {
            if let IterationEvent::Lease(LeaseCheckOutcome::Expired) = event {
                *lease_for_cb.lock().unwrap() += 1;
            }
        },
    )
    .await;

    let elapsed = clock.now_monotonic_ms() - started;
    assert!(
        elapsed >= 600,
        "the loop must have run past two lease windows, ran {elapsed}ms"
    );
    assert_eq!(
        *lease_expired.lock().unwrap(),
        0,
        "a data-only peer must never be lease-expired (pico _received parity)"
    );
    assert_eq!(
        engine.get_current_state(),
        S::Established,
        "session alive at iteration cap, outcome {outcome:?}"
    );
}

/// A client's session whose own lease ran out tells its peer with a Close carrying EXPIRED where
/// the build writes that Close and its `loss-close` policy is `client-sessions`, as zenoh-pico's
/// client does; a peer's session, and a client's under `never`, end at once with nothing
/// written, as zenoh's, by the quiet loss `link.lost`. Each ends as the lease's timeout. Turned
/// red by the mode or the policy left unread where the lease is judged, by a quiet end that
/// leaves the session open, or by the lease's end told as another cause.
#[test]
fn a_clients_expired_lease_closes_where_its_policy_owes_the_close() {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    use wz_session_core::session_init_params::SessionInitParams;
    let expired = |params: SessionInitParams| {
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(NoopOutboundDriver::default());
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        drive_to_established(&mut engine);
        let stamp = actions.clock.now_monotonic_ms();
        actions
            .link
            .fact_last_inbound_at(|slot| *slot = Some(stamp));
        let outcome = check_lease_deadline(&actions, &mut engine, stamp + 20 * 1000);
        assert_eq!(outcome, LeaseCheckOutcome::Expired);
        assert_eq!(
            actions.end_cause(),
            LinkCause::new(LinkCauseKind::Timeout, 0),
            "the lease's end is told as its timeout"
        );
        let closing = engine.get_current_state() == S::Closing;
        assert!(
            closing || engine.is_in_final_state(),
            "an expiry owed no Close ends the session at once"
        );
        (closing, actions.close_reason())
    };
    // Stated: the fixture's policies are a preset's, whose loss-close may be `never`.
    let mut client = SessionInitParams {
        whatami: wz_session_core::WhatAmI::Client,
        ..fixture_session_init_params()
    };
    client
        .policy
        .select_loss_close(wz_session_core::policy::LossClose::ClientSessions)
        .expect("a test build's domain holds client-sessions");
    assert!(
        client.loss_tells_peer(),
        "CONTROL: a client's session under client-sessions owes the Close"
    );
    let told = if LEASE_EXPIRY_CLOSES {
        (true, Some(CloseReason::Expired))
    } else {
        (false, None)
    };
    assert_eq!(expired(client.clone()), told, "a client's session");
    assert_eq!(
        expired(fixture_session_init_params()),
        (false, None),
        "a peer's session writes nothing"
    );
    let mut never = client;
    never
        .policy
        .select_loss_close(wz_session_core::policy::LossClose::Never)
        .expect("a test build's domain holds never");
    assert_eq!(
        expired(never),
        (false, None),
        "a client's under never writes nothing"
    );
}

/// A client's link lost while its handshake runs ends the session at once, with no Close: a Close
/// goes only over a session that is up, and the handshake's states take the quiet loss alone.
/// The CONTROL is the same loss once established, which a build that writes the Close closes
/// with EXPIRED. Turned red by `dispatch_link_lost` raising `link.failing` before the session is
/// established, which the handshake's states do not take, leaving the session open on no link.
#[test]
fn a_clients_link_lost_in_its_handshake_ends_the_session_quiet() {
    use wz_session_core::link::LostCause;
    use wz_session_core::session_init_params::SessionInitParams;
    let opened = || {
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(NoopOutboundDriver::default());
        let mut client = SessionInitParams {
            whatami: wz_session_core::WhatAmI::Client,
            ..fixture_session_init_params()
        };
        client
            .policy
            .select_loss_close(wz_session_core::policy::LossClose::ClientSessions)
            .expect("a test build's domain holds client-sessions");
        let actions =
            new_session_actions(outbound, client, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        (actions, engine)
    };
    let (actions, mut engine) = opened();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    wz_session_core::drive::dispatch_link_lost(&mut engine, LostCause::Timeout);
    assert!(
        engine.is_in_final_state(),
        "a loss in the handshake ends the session"
    );
    assert_eq!(actions.close_reason(), None, "with no Close");
    let (actions, mut engine) = opened();
    drive_to_established(&mut engine);
    wz_session_core::drive::dispatch_link_lost(&mut engine, LostCause::Timeout);
    if LEASE_EXPIRY_CLOSES {
        assert_eq!(
            (engine.get_current_state(), actions.close_reason()),
            (S::Closing, Some(CloseReason::Expired)),
            "CONTROL: an established client's loss writes the Close"
        );
    } else {
        assert!(engine.is_in_final_state(), "CONTROL: ended with no Close");
    }
}
