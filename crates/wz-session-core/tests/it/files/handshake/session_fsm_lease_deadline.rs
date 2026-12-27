// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The lease of an established session, judged at a time the test states (`check_lease_deadline`):
//! what counts from what, whose lease governs, what a receipt renews, and what the end of the lease
//! does to the session.

use std::sync::Arc;

use wz_runtime_core::TimeSource;
use wz_session_core::close_reason::{CloseReason, LEASE_EXPIRY_CLOSES};
use wz_session_core::drive::{check_lease_deadline, dispatch_link_lost, lease_wake_deadline};
use wz_session_core::driver_loop::Unread;
use wz_session_core::lease::LeaseCheckOutcome;
use wz_session_core::link::{LinkCause, LinkCauseKind, LinkEvent, LostCause, RxFrame};
use wz_session_core::policy::{LeaseExpiry, LossClose};
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};
use wz_session_core::session_init_params::SessionInitParams;
use wz_session_core::WhatAmI;

use super::world::{
    drive_to_established, fixture_session_init_params, new_session, read_one_unit,
    LifecycleRecordingDriver, QueueDriver, SessionLinkActions, TestEngine,
};

/// A session of `params` that has read nothing.
fn session_of(params: SessionInitParams) -> (Arc<SessionLinkActions>, TestEngine) {
    new_session(Arc::new(LifecycleRecordingDriver::default()), params)
}

fn fresh_setup() -> (Arc<SessionLinkActions>, TestEngine) {
    session_of(fixture_session_init_params())
}

/// The parameters of a client's session whose loss is told to its peer where the build writes that
/// Close. Stated: the fixture's policies are a preset's, whose loss-close may be `never`.
fn client_params() -> SessionInitParams {
    let mut client = SessionInitParams {
        whatami: WhatAmI::Client,
        ..fixture_session_init_params()
    };
    client
        .policy
        .select_loss_close(LossClose::ClientSessions)
        .expect("a test build's domain holds client-sessions");
    client
}

/// What an expired lease leaves an established session in: Closing where the session core tells the
/// peer of the expiry (`lease-expiry-close`), and ended, as a lost link ends it, elsewhere.
fn assert_ended_by_the_lease(actions: &SessionLinkActions, engine: &TestEngine) {
    if LEASE_EXPIRY_CLOSES && actions.params.loss_tells_peer() {
        assert_eq!(engine.get_current_state(), S::Closing);
    } else {
        assert!(engine.is_in_final_state());
    }
}

/// Before the session is established no lease is judged, whatever the stamps hold.
#[test]
fn no_lease_is_judged_before_the_session_is_established() {
    let (actions, mut engine) = fresh_setup();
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

/// The lease is a duty of the established state alone: the exit stops it, so the stamp the state
/// leaves behind is no deadline, and a check far past that window ends nothing.
#[test]
fn lease_is_not_checked_once_established_is_left() {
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

/// A peer not heard from yet is held from the establishment (session-fsm 2.5).
#[test]
fn a_peer_not_heard_from_is_held_from_the_establishment() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "no peer KeepAlive yet — only established_at populated"
    );
    let established = actions
        .link
        .fact_established_at(|slot| *slot)
        .expect("the entry into Established stamps it");

    // 1ms after Established entry, well within 10s lease.
    let now = established + 1;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "within a lease of the establishment"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

/// A peer that never spoke is lost a lease after the establishment.
#[test]
fn a_peer_that_never_spoke_is_lost_a_lease_after_the_establishment() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let established = actions.link.fact_established_at(|slot| *slot).unwrap();

    // 20s after Established entry, past the 10s fixture lease.
    let now = established + 20 * 1000;
    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::Expired,
        "two leases after the establishment"
    );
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

/// The later of the two stamps is what the lease counts from: a receipt past the lease of the
/// establishment keeps the peer.
#[test]
fn a_receipt_later_than_the_establishment_is_what_the_lease_counts_from() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let established = actions.link.fact_established_at(|slot| *slot).unwrap();

    // 12 s after the establishment and 1 s after the receipt, of a lease of 10 s: the two
    // stamps say otherwise.
    let keepalive = established + 11 * 1000;
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(keepalive));
    let now = established + 12 * 1000;

    let outcome = check_lease_deadline(&actions, &mut engine, now);
    assert_eq!(
        outcome,
        LeaseCheckOutcome::WithinLease,
        "one second after the receipt"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

/// A peer heard from a moment ago is held, and the check changes nothing.
#[test]
fn a_peer_heard_from_within_its_lease_is_held() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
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

/// The end of the lease ends the session: closing with the reason told where the session owes its
/// peer a Close, at once elsewhere. Either way the exit stops its two duties.
#[test]
fn the_end_of_the_lease_ends_the_session_and_its_duties() {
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

/// The first reading at which the session's rule loses the peer, and the one before it.
#[test]
fn the_peer_is_lost_at_the_first_reading_its_rule_names() {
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

/// A shorter lease than the session's own, stated in the peer's Open, governs, as zenoh-pico adopts
/// the smaller of the two.
#[test]
fn a_shorter_peer_lease_governs_the_deadline() {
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

/// A peer that states a longer lease than the session's own is held for it, as zenoh holds a link
/// for its peer's lease. Turned red by a deadline that takes the smaller of the two.
#[test]
fn a_longer_peer_lease_governs() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let stamp = actions.clock.now_monotonic_ms();
    actions
        .link
        .fact_last_inbound_at(|slot| *slot = Some(stamp));
    actions.fact_peer_open_lease_ms(|slot| *slot = Some(60_000));

    let lost = lost_at(&actions, stamp, 60_000);
    assert_eq!(
        check_lease_deadline(&actions, &mut engine, lost - 1),
        LeaseCheckOutcome::WithinLease,
        "inside the peer's window, past the session's own 10 s"
    );
    assert_eq!(
        check_lease_deadline(&actions, &mut engine, lost),
        LeaseCheckOutcome::Expired,
        "the peer's 60 s have passed"
    );
    assert_ended_by_the_lease(&actions, &engine);
}

/// A data frame renews the lease as a KeepAlive does, as every message zenoh-pico decodes renews
/// it: a peer that sends data sends no KeepAlive beside it.
#[test]
fn a_data_frame_renews_the_lease() {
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

/// A message no reader knows renews nothing: zenoh-pico fails its decode before it marks a receipt.
#[test]
fn a_message_no_reader_knows_renews_nothing() {
    let (actions, _engine) = fresh_setup();
    actions
        .handle_inbound(&[0x1F])
        .expect("unknown MID parses to InboundFrame::Unknown");
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "what was not decoded is no receipt"
    );
}

/// A peer that sends data alone, one frame every 80 ms, is held through three of its 300 ms leases,
/// each frame read as the session's receive reads it and the lease judged beside it; the lease ends
/// once it stops. Turned red by a receive that renews the lease on a KeepAlive alone.
#[test]
fn a_peer_that_sends_data_alone_is_held_past_its_lease() {
    let (actions, mut engine) = session_of(SessionInitParams {
        lease_ms: 300,
        ..fixture_session_init_params()
    });
    drive_to_established(&mut engine);
    let frames = 12_u8;
    // A reliable frame of an empty batch: its header and its number.
    let mut link = QueueDriver::with(
        (0..frames)
            .map(|sn| LinkEvent::Rx(RxFrame::new(vec![0x25, sn])))
            .collect(),
    );
    for frame in 1..=u64::from(frames) {
        let now = frame * 80;
        actions.clock.set(now);
        read_one_unit(&mut link, &actions, &mut engine, &mut Unread);
        assert_eq!(
            check_lease_deadline(&actions, &mut engine, now),
            LeaseCheckOutcome::WithinLease,
            "at {now} ms, of a peer whose last frame has just been read"
        );
    }
    assert_eq!(engine.get_current_state(), S::Established);
    let silent = u64::from(frames) * 80 + 2 * 300;
    assert_eq!(
        check_lease_deadline(&actions, &mut engine, silent),
        LeaseCheckOutcome::Expired,
        "CONTROL: two leases after its last frame"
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
    let expired = |params: SessionInitParams| {
        let (actions, mut engine) = session_of(params);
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
    let client = client_params();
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
        .select_loss_close(LossClose::Never)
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
    let (actions, mut engine) = session_of(client_params());
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    dispatch_link_lost(&mut engine, LostCause::Timeout, &mut Unread);
    assert!(
        engine.is_in_final_state(),
        "a loss in the handshake ends the session"
    );
    assert_eq!(actions.close_reason(), None, "with no Close");
    let (actions, mut engine) = session_of(client_params());
    drive_to_established(&mut engine);
    dispatch_link_lost(&mut engine, LostCause::Timeout, &mut Unread);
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
