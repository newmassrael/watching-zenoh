// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R76 — production driver-loop wiring tests.
//!
//! Exercises `poll_and_dispatch_one`, the production-shaped helper
//! that pulls a `LinkEvent` from a `LinkDriver` and routes it through
//! `handle_inbound` + `inbound_to_fsm_event` + `Engine::process_event`
//! so the session FSM advances without the caller hand-wiring the
//! chain.
//!
//! This is the consumer wiring for the R68/R68a/R68c/R69b/R72/R73
//! inbound work — without it, those 8 commits would land as
//! production-unreachable helpers.
//!
//! R80 — each LinkEvent → outcome mapping is now an independent
//! `#[tokio::test]` fn (was bundled into a single mega-test before
//! R79 closed the cross-test race carry by retiring the process-global
//! `INSTALLED` OnceLock + Lua singleton). Each test owns its own
//! `LuaEngine` via `install_session_actions_for_test`.

use std::sync::Arc;

use wz_runtime_tokio::policy::EstablishmentFailure;
use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastMachine, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    drive_session_until_terminal, new_session_actions, new_session_engine, poll_and_dispatch_one,
    BoxedLinkDriver, DriverLoopOutcome, SessionActionsBinding, SessionInitParams,
    SessionLinkActions, WiderInitAckBatch,
};
use wz_runtime_tokio::{LinkEvent, LostCause, RxFrame};
use wz_runtime_tokio_test_support::{
    close_the_peer_reads, drive_to_established, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, LifecycleRecordingDriver, NoopOutboundDriver, QueueDriver,
};
// R311it — craft_initack_wire + the transport constants come from the
// shared no_std SSOT (was copy-pasted across the session_fsm_* test files).
// T_MID_INIT / FLAG_T_INIT_S / FLAG_T_INIT_A / T_MID_KEEP_ALIVE stay imported
// because the malformed-wire + KeepAlive tests below build one-off frames.
use wz_session_wire_fixtures::{
    craft_initack_wire, FLAG_T_INIT_A, FLAG_T_INIT_S, T_MID_INIT, T_MID_KEEP_ALIVE,
};
// R311y823 — the Close header's MID, for reading the reason byte a reject
// actually put on the wire rather than only the FSM action that chose it.
use wz_codecs::wire_const::T_MID_CLOSE;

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

fn drive_to_sent_init_syn(engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>) {
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    assert_eq!(engine.get_current_state(), S::SentInitSyn);
}

// ── Scenario 1: Rx(InitAck) → AdvancedFsm + state=GotInitAck ─
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r76_rx_init_ack_advances_to_got_init_ack() {
    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    let cookie = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];
    let wire = craft_initack_wire(&cookie);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::AdvancedFsm),
        "InitAck Rx must AdvanceFsm; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::GotInitAck,
        "Rx(InitAck) must advance SentInitSyn -> GotInitAck"
    );
    // R68a cookie capture invariant still applies through the
    // helper (handle_inbound runs inside poll_and_dispatch_one).
    let captured = actions.fact_inbound_cookie(|slot| slot.clone());
    assert_eq!(captured.as_deref(), Some(cookie.as_slice()));
}

// ── Scenario 2: Rx(KeepAlive) → SideEffectOnly, state unchanged
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r76_rx_keepalive_side_effect_only_populates_lease_slot() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let pre_state = engine.get_current_state();
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_none(),
        "keepalive slot empty before Rx"
    );

    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![T_MID_KEEP_ALIVE]))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::SideEffectOnly),
        "KeepAlive Rx must SideEffectOnly; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        pre_state,
        "KeepAlive must not advance FSM"
    );
    assert!(
        actions.link.fact_last_inbound_at(|slot| *slot).is_some(),
        "KeepAlive must populate lease-timestamp slot via handle_inbound"
    );
}

// ── Scenario 3: Rx(malformed) → ParseError + FSM moves via
//                framing.error to Closing
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r76_rx_malformed_surfaces_parse_error_and_framing_close() {
    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    // 2-byte truncated InitAck — header says "InitAck present"
    // but the body cuts off before the version byte. parse_inbound
    // returns NeedMoreBytes, the helper raises FramingError.
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![
        FLAG_T_INIT_S | FLAG_T_INIT_A | T_MID_INIT,
    ]))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::ParseError(_)),
        "truncated wire must surface ParseError; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::Closing,
        "FramingError event must transition SentInitSyn -> Closing"
    );
}

// ── Scenario 4: Lost{PeerClosed} → LinkLost outcome + FSM
//                advances via link.lost transition
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r76_link_lost_peer_closed_drives_toward_terminal() {
    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    let mut driver = QueueDriver::with(vec![LinkEvent::Lost {
        cause: LostCause::PeerClosed,
    }]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    match outcome {
        DriverLoopOutcome::LinkLost(LostCause::PeerClosed) => (),
        other => panic!("Lost must surface LinkLost(PeerClosed); got {other:?}"),
    }
    // session-fsm: SentInitSyn + link.lost -> Closing (or Closed
    // direct depending on the SCXML edge; both are valid
    // terminations). The assertion accepts either.
    let st = engine.get_current_state();
    assert!(
        matches!(st, S::Closing | S::Closed),
        "link.lost must drive toward terminal; got {st:?}"
    );
}

// ── R2927: a Frame at a non-DEFAULT priority over a session that negotiated
//          no QoS is LINK-FATAL, as upstream's is (its rx task bails and the
//          transport deletes the link with no Close). The link goes the
//          `link.lost` way: Closed, the link released, no Close frame sent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2927_a_prioritized_frame_on_a_non_qos_session_tears_the_link_down_silently() {
    use wz_session_wire_fixtures::craft_frame_wire_with_priority;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    // RealTime is wire byte 1.
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(
        craft_frame_wire_with_priority(3, true, 1),
    ))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(
            outcome,
            DriverLoopOutcome::LinkLost(LostCause::UnknownPriority)
        ),
        "a prioritized frame on a non-QoS session ends the link; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closed);
    let trace = actions.trace_snapshot();
    assert_eq!(trace.release_link, 1, "the link is released");
    assert_eq!(
        trace.send_close_frame_with_reason, 0,
        "upstream closes the link without a Close message"
    );
}

// R2927 — the FRAGMENT arm refuses the same way: upstream's fragment handler
// bails on an unknown priority exactly as its frame handler does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2927_a_prioritized_fragment_on_a_non_qos_session_tears_the_link_down_silently() {
    use wz_session_wire_fixtures::craft_fragment_wire_with_priority;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(
        craft_fragment_wire_with_priority(true, true, 3, 1, b"chunk"),
    ))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(
            outcome,
            DriverLoopOutcome::LinkLost(LostCause::UnknownPriority)
        ),
        "a prioritized fragment on a non-QoS session ends the link; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closed);
    assert_eq!(actions.trace_snapshot().send_close_frame_with_reason, 0);
}

// CONTROL for the witness above: the same frame at the DEFAULT priority, on the
// same kind of session, is delivered — the refusal is the priority's, not the
// extension's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2927_a_default_priority_frame_on_a_non_qos_session_is_delivered() {
    use wz_session_wire_fixtures::craft_frame_wire_with_priority;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    // Data (the DEFAULT priority) is wire byte 5.
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(
        craft_frame_wire_with_priority(3, true, 5),
    ))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::FramePayload { sn: 3, .. }),
        "a DEFAULT-priority frame is admitted; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

// A Close at session scope on an established session deletes the transport, as
// upstream's receiver does (`io/zenoh-transport/src/unicast/universal/rx.rs` @
// `if session {`); one at
// link scope removes only the link it arrived on. Either way that link ends by
// the Close and is not owed the deletion again.
#[cfg(all(feature = "transport-multilink", feature = "codec-close"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_session_scope_close_deletes_the_transport() {
    for session in [false, true] {
        let (actions, mut engine) = fresh_setup();
        drive_to_established(&mut engine);
        let close = wz_session_core::handshake_encode::encode_close(0, session);
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(close))]);
        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::AdvancedFsm),
            "a peer Close advances the link's FSM; got {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closed);
        assert_eq!(
            actions.transport_deleted(),
            session,
            "the transport is deleted exactly when the Close is at session scope"
        );
        assert!(!actions.take_transport_deleted());
    }
}

// Before `Established` there is no transport to delete: a Close at session scope
// during the handshake ends the link and nothing else.
#[cfg(all(feature = "transport-multilink", feature = "codec-close"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_scope_close_during_the_handshake_deletes_nothing() {
    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);
    let close = wz_session_core::handshake_encode::encode_close(0, true);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(close))]);
    poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(!actions.transport_deleted());
}

/// Feed `frames` to the driver loop one at a time and return what each became.
async fn deliver_frames(
    actions: &Arc<SessionLinkActions>,
    engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>,
    frames: Vec<Vec<u8>>,
) -> Vec<DriverLoopOutcome> {
    let count = frames.len();
    let mut driver = QueueDriver::with(
        frames
            .into_iter()
            .map(|wire| LinkEvent::Rx(RxFrame::new(wire)))
            .collect(),
    );
    let mut outcomes = Vec::with_capacity(count);
    for _ in 0..count {
        outcomes.push(poll_and_dispatch_one(&mut driver, actions, engine).await);
    }
    outcomes
}

/// One unit of `driver` read as the session's drive loop reads its link, one turn of the loop
/// (`max_iters` 1), each event of the unit handed to `on_event`: the read of every tokio link.
async fn read_one_unit(
    driver: &mut QueueDriver,
    actions: &Arc<SessionLinkActions>,
    engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>,
    on_event: impl FnMut(wz_runtime_tokio::session_glue::IterationEvent<'_, '_>),
) {
    drive_session_until_terminal(
        driver,
        actions,
        engine,
        Some(1),
        &TokioTime::new(),
        &wz_session_core::session_timeouts::SessionTimeouts::spec_defaults(),
        on_event,
    )
    .await;
}

/// One turn of the receive over `driver` ([`read_one_unit`]): the outcome of each transport
/// message of the unit, in its order. A record a `Frame` lends is no outcome and is not here.
async fn poll_outcomes(
    driver: &mut QueueDriver,
    actions: &Arc<SessionLinkActions>,
    engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>,
) -> Vec<DriverLoopOutcome> {
    use wz_runtime_tokio::session_glue::IterationEvent;
    let mut outcomes = Vec::new();
    read_one_unit(driver, actions, engine, &mut |event: IterationEvent<
        '_,
        '_,
    >| {
        if let IterationEvent::Poll(outcome) = event {
            outcomes.push(outcome.clone());
        }
    })
    .await;
    outcomes
}

// reliable-gap-reconnect: a forward jump of the reliable sequence number is
// accepted silently in upstream's mode (`off`) and ends the link as lost in the
// reacting ones, while a consecutive frame passes in every mode. The value is
// the build's, so this holds in each build of the policy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forward_gap_on_the_reliable_channel_ends_the_link_only_when_the_policy_says_so() {
    use wz_runtime_tokio::policy::{ReliableGapReconnect as Mode, SessionPolicy};
    use wz_session_core::qos::Priority;
    use wz_session_wire_fixtures::craft_frame_wire;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    // A known baseline on the reliable channel, whatever the handshake seeded.
    assert!(actions.admit_rx_frame_sn(actions.kernel_peer(), Priority::DEFAULT, true, 100));
    let outcomes = deliver_frames(
        &actions,
        &mut engine,
        vec![craft_frame_wire(101, true), craft_frame_wire(105, true)],
    )
    .await;
    assert!(
        matches!(outcomes[0], DriverLoopOutcome::FramePayload { sn: 101, .. }),
        "the next frame is no gap in any mode; got {:?}",
        outcomes[0]
    );
    match SessionPolicy::from_build().reliable_gap_reconnect() {
        Mode::Off => {
            assert!(
                matches!(outcomes[1], DriverLoopOutcome::FramePayload { sn: 105, .. }),
                "upstream accepts the jump; got {:?}",
                outcomes[1]
            );
            assert_eq!(engine.get_current_state(), S::Established);
        }
        Mode::UntilDeclarationsSynced | Mode::UntilDeclarationsSyncedWhenBegun | Mode::Always => {
            assert!(
                matches!(
                    outcomes[1],
                    DriverLoopOutcome::LinkLost(LostCause::ReliableGap)
                ),
                "the peer has not finished its declarations, so the jump ends the link; got {:?}",
                outcomes[1]
            );
            assert_eq!(engine.get_current_state(), S::Closed);
            assert_eq!(actions.trace_snapshot().send_close_frame_with_reason, 0);
        }
    }
}

// The no-progress watch of the peer's initial declarations
// (`DECLARATION_SYNC_RX_NO_PROGRESS_MS`): it runs from the establishment while
// `reliable-gap-reconnect` reacts, only once an engine notes the session's
// events (the engine that notes the peer's final), and the peer's final ends
// it. `off` keeps none, as upstream keeps none. A window is named here because
// the build's own is 0, which keeps none either.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_declaration_watch_runs_from_the_establishment_until_the_peers_final() {
    use wz_runtime_tokio::policy::ReliableGapReconnect as Mode;
    use wz_runtime_tokio::session_glue::IterationEvent;
    use wz_session_core::lease::LeaseCheckOutcome;

    const WINDOW: u64 = 250;
    for mode in [
        Mode::Off,
        Mode::UntilDeclarationsSynced,
        Mode::Always,
        Mode::UntilDeclarationsSyncedWhenBegun,
    ] {
        let mut params = fixture_session_init_params();
        if params.policy.select_reliable_gap_reconnect(mode).is_err() {
            continue;
        }
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(NoopOutboundDriver::default());
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        drive_to_established(&mut engine);
        let established = actions
            .link
            .fact_established_at(|slot| *slot)
            .expect("the establishment is stamped");

        assert_eq!(
            actions.declaration_watch_deadline_for(WINDOW),
            None,
            "{mode:?}: no engine has noted an event, so nothing could end a watch"
        );
        actions.note_declare_finals_in(IterationEvent::Lease(LeaseCheckOutcome::WithinLease));
        let expected = match mode {
            Mode::Off => None,
            Mode::UntilDeclarationsSynced
            | Mode::Always
            | Mode::UntilDeclarationsSyncedWhenBegun => Some(established + WINDOW),
        };
        assert_eq!(
            actions.declaration_watch_deadline_for(WINDOW),
            expected,
            "{mode:?}: a window after the establishment, while the sync is awaited"
        );
        assert_eq!(
            actions.declaration_watch_deadline_for(0),
            None,
            "{mode:?}: a window of 0 keeps no watch"
        );
        actions.note_peer_declarations_final();
        assert_eq!(
            actions.declaration_watch_deadline_for(WINDOW),
            None,
            "{mode:?}: the peer's final ends the watch"
        );
    }
}

/// A session under `until-declarations-synced` whose snapshot is `limits`, walked to its
/// establishment with an engine noting its events, so the watch of the peer's initial declarations
/// runs; with its engine and the time of the establishment. `None` where the build's domain of the
/// policy leaves that mode out.
fn watched_session(
    limits: wz_session_core::limits::SessionLimits,
) -> Option<(
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
    u64,
)> {
    use wz_runtime_tokio::policy::ReliableGapReconnect as Mode;
    use wz_runtime_tokio::session_glue::IterationEvent;
    use wz_session_core::lease::LeaseCheckOutcome;

    let mut params = fixture_session_init_params();
    params
        .policy
        .select_reliable_gap_reconnect(Mode::UntilDeclarationsSynced)
        .ok()?;
    params.limits = limits;
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let actions =
        new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_established(&mut engine);
    let established = actions
        .link
        .fact_established_at(|slot| *slot)
        .expect("the establishment is stamped");
    actions.note_declare_finals_in(IterationEvent::Lease(LeaseCheckOutcome::WithinLease));
    Some((actions, engine, established))
}

// `DECLARATION_SYNC_RX_NO_PROGRESS_MS` with nothing stated: the watch runs for the build's window
// after the establishment, and keeps none where the build's window is 0.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declaration_sync_rx_no_progress_ms_with_nothing_stated_is_the_builds_window() {
    let Some((actions, _engine, established)) =
        watched_session(wz_session_core::limits::SessionLimits::defaults())
    else {
        return;
    };
    let build = wz_session_core::caps::DECLARATION_SYNC_RX_NO_PROGRESS_MS as u64;
    let expected = if build == 0 {
        None
    } else {
        Some(established + build)
    };
    assert_eq!(actions.declaration_watch_deadline(), expected);
}

// `DECLARATION_SYNC_RX_NO_PROGRESS_MS` stated in the session's snapshot: the watch runs for the
// stated window after the establishment, whatever the build's window is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn declaration_sync_rx_no_progress_ms_stated_is_the_window_the_watch_runs_for() {
    const WINDOW: usize = 250;
    let mut limits = wz_session_core::limits::SessionLimits::defaults();
    if limits
        .select_declaration_sync_rx_no_progress_ms(WINDOW)
        .is_err()
    {
        // A build of one value refuses another: there is no other snapshot to hand.
        return;
    }
    let Some((actions, _engine, established)) = watched_session(limits) else {
        return;
    };
    assert_eq!(
        actions.declaration_watch_deadline(),
        Some(established + WINDOW as u64)
    );
}

// `until-declarations-synced-when-begun`: the side of the link is the one the
// establishment ran (the InitSyn sent, or the InitAck), and a window that runs
// out settles an ACCEPTED link whose peer began nothing, where a dialled link
// loses its link as under `until-declarations-synced`.
#[cfg(feature = "session-unicast-accept")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_quiet_window_settles_only_an_accepted_links_sync_under_when_begun() {
    use wz_runtime_tokio::policy::ReliableGapReconnect as Mode;
    use wz_runtime_tokio::session_glue::IterationEvent;
    use wz_session_core::declaration_sync::WatchExpiry;
    use wz_session_core::lease::LeaseCheckOutcome;
    use wz_session_wire_fixtures::craft_initsyn_wire;

    for accepted in [false, true] {
        let mut params = fixture_session_init_params();
        if params
            .policy
            .select_reliable_gap_reconnect(Mode::UntilDeclarationsSyncedWhenBegun)
            .is_err()
        {
            return;
        }
        let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> =
            Arc::new(NoopOutboundDriver::default());
        let actions =
            new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
        let mut engine = new_session_engine(&actions);
        engine.initialize().unwrap_or_else(|never| match never {});
        if accepted {
            engine.process_event(E::InboundStart);
            let mut driver =
                QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_initsyn_wire()))]);
            let _ = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
            assert_eq!(engine.get_current_state(), S::SentInitAck);
            engine.process_event(E::OpenSynReceived);
        } else {
            drive_to_sent_init_syn(&mut engine);
            engine.process_event(E::InitAckReceived);
            engine.process_event(E::OpenAckReceived);
        }
        assert_eq!(engine.get_current_state(), S::Established);
        assert_eq!(
            actions.link_accepted(),
            accepted,
            "the side the establishment ran"
        );
        actions.note_declare_finals_in(IterationEvent::Lease(LeaseCheckOutcome::WithinLease));
        assert!(!actions.peer_declarations_begun());
        assert!(actions.declaration_watch_deadline_for(250).is_some());

        let expiry = actions.expire_declaration_watch();
        if accepted {
            assert_eq!(
                expiry,
                WatchExpiry::EndsSync,
                "a quiet peer has nothing to send"
            );
            assert!(actions.peer_declarations_settled(), "the gap rule stops");
            assert_eq!(
                actions.declaration_watch_deadline_for(250),
                None,
                "so does the watch"
            );
        } else {
            assert_eq!(
                expiry,
                WatchExpiry::LosesLink,
                "a dialled link is held to the end"
            );
            assert!(!actions.peer_declarations_settled());
        }
    }
}

// CONTROL for the witness above: the same jump on the best-effort channel is
// accepted in every mode, since only the reliable channel promises delivery.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forward_gap_on_the_best_effort_channel_never_ends_the_link() {
    use wz_session_core::qos::Priority;
    use wz_session_wire_fixtures::craft_frame_wire;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(actions.admit_rx_frame_sn(actions.kernel_peer(), Priority::DEFAULT, false, 100));
    let outcomes = deliver_frames(&actions, &mut engine, vec![craft_frame_wire(105, false)]).await;
    assert!(
        matches!(outcomes[0], DriverLoopOutcome::FramePayload { sn: 105, .. }),
        "a best-effort jump is accepted; got {:?}",
        outcomes[0]
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

// reliable-gap-reconnect: once the peer's initial declarations have all
// arrived, `until-declarations-synced` accepts a jump and `always` still ends
// the link on it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forward_gap_after_the_peers_declarations_are_final_follows_the_mode() {
    use wz_runtime_tokio::policy::{ReliableGapReconnect as Mode, SessionPolicy};
    use wz_session_core::qos::Priority;
    use wz_session_wire_fixtures::craft_frame_wire;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    assert!(actions.admit_rx_frame_sn(actions.kernel_peer(), Priority::DEFAULT, true, 100));
    actions.note_peer_declarations_final();
    let outcomes = deliver_frames(&actions, &mut engine, vec![craft_frame_wire(105, true)]).await;
    match SessionPolicy::from_build().reliable_gap_reconnect() {
        Mode::Off | Mode::UntilDeclarationsSynced | Mode::UntilDeclarationsSyncedWhenBegun => {
            assert!(
                matches!(outcomes[0], DriverLoopOutcome::FramePayload { sn: 105, .. }),
                "the jump is accepted; got {:?}",
                outcomes[0]
            );
            assert_eq!(engine.get_current_state(), S::Established);
        }
        Mode::Always => {
            assert!(
                matches!(
                    outcomes[0],
                    DriverLoopOutcome::LinkLost(LostCause::ReliableGap)
                ),
                "every reliable jump ends the link; got {:?}",
                outcomes[0]
            );
            assert_eq!(engine.get_current_state(), S::Closed);
        }
    }
}

// R2927 — and a session that negotiated QoS admits the prioritized frame on
// its own conduit.
#[cfg(feature = "transport-qos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2927_a_qos_session_admits_the_prioritized_frame() {
    use wz_session_wire_fixtures::craft_frame_wire_with_priority;

    let (actions, mut engine) = fresh_setup();
    assert!(actions.set_qos_offer(true), "qos offer applies");
    actions.negotiate_qos_against_peer(true);
    drive_to_established(&mut engine);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(
        craft_frame_wire_with_priority(3, true, 1),
    ))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::FramePayload { sn: 3, .. }),
        "a QoS session admits every priority; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Established);
}

// ── R74 Scenario A: Rx(Frame) with empty payload → FramePayload
//                    with messages=[]; FSM unchanged
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r74_rx_frame_with_empty_payload_surfaces_framepayload() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);
    let pre_state = engine.get_current_state();

    // T_MID_FRAME (0x05) without R flag, sn=0 VLE single byte, empty
    // tail payload. R74 dispatch must surface this as FramePayload
    // (not SideEffectOnly) so the application layer sees the Frame.
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![0x05, 0x00]))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    match outcome {
        DriverLoopOutcome::FramePayload {
            reliable,
            sn,
            ref messages,
            has_ext,
            ..
        } => {
            assert!(!reliable, "no R flag → best-effort");
            assert_eq!(sn, 0);
            assert!(messages.is_empty(), "empty tail → empty batch");
            assert!(!has_ext);
        }
        _ => panic!("expected FramePayload outcome, got {outcome:?}"),
    }
    assert_eq!(
        engine.get_current_state(),
        pre_state,
        "Frame receipt is not a session-state trigger"
    );
}

// ── R74 Scenario B: Rx(Frame) with payload carrying a single
//                    Unknown MID → FramePayload with Unknown record
#[cfg(all(
    feature = "codec-request",
    feature = "codec-push",
    feature = "codec-response-final",
    feature = "codec-response",
    feature = "codec-declare"
))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r74_rx_frame_unknown_network_mid_absorbs_as_unknown() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    // T_MID_FRAME | R flag = 0x25, sn=1 VLE (0x01), tail payload
    // = [0x18, 0xAA, 0xBB] — 0x18 is a synthetic MID outside the
    // {0x19..0x1F} authored set (INTEREST / RESPONSE_FINAL /
    // RESPONSE / REQUEST / PUSH / DECLARE / OAM are the 7 wz-typed
    // network MIDs as of R115's DECLARE inbound dispatch land) and
    // outside the transport MIDs {0x00..0x07}, which a frame does not
    // absorb: it parks them as the next unit of the batch (see
    // `a_frame_followed_by_a_transport_message_leaves_it_for_the_next_unit`).
    // The R74 Unknown-MID dispatch path used 0x1E (DECLARE) historically
    // because that was the last un-typed MID; the R97 + R110 + R115
    // catalog completion forced a refactor to a synthetic out-of-range
    // value so the Unknown coverage stays meaningful.
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![
        0x25, 0x01, 0x18, 0xAA, 0xBB,
    ]))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    // The receive reads the MID as a kind it has no decoder for: the walk of the frame ends
    // there, and nothing is handed to any reader.
    assert!(
        matches!(outcome, DriverLoopOutcome::SideEffectOnly),
        "expected nothing handed, got {outcome:?}"
    );
}

// ── R90 Scenario: Rx(Frame) with PUSH payload → FramePayload
//                  containing Push variant decoded via wz_codecs::push
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r90_rx_frame_push_payload_decodes_via_push_codec() {
    use wz_codecs::lent::Push;
    use wz_runtime_tokio::session_glue::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    // Build a round-trip-safe Push (header = N_MID_PUSH = 0x1D,
    // other fields default). After R88 variant-default-uniformity:
    // Push::default().body = CodecZenohMsgPut(MsgPut::default())
    // with MsgPut.header = 0x01 baked in → byte-exact roundtrip.
    let push = Push {
        header: 0x1D,
        ..Push::default()
    };
    let push_bytes = wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec();

    // Frame envelope: T_MID_FRAME | R flag = 0x25, sn=2 VLE = 0x02,
    // tail = push_bytes.
    let mut frame_wire = vec![0x25, 0x02];
    frame_wire.extend_from_slice(&push_bytes);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(frame_wire))]);

    // Each record lent where the frame lies, as its frame's reliability and SN and whether the
    // Push codec read it; each outcome as reported.
    let (mut lent, mut outcomes) = (Vec::new(), Vec::new());
    read_one_unit(
        &mut driver,
        &actions,
        &mut engine,
        &mut |event: IterationEvent<'_, '_>| match event {
            IterationEvent::InPlace(record) => {
                lent.push((record.reliable(), record.sn(), record.push().is_some()))
            }
            IterationEvent::Poll(outcome) => outcomes.push(outcome.clone()),
            _ => {}
        },
    )
    .await;
    assert!(
        outcomes.is_empty(),
        "the frame's record is lent, not reported as an outcome; got {outcomes:?}"
    );
    assert_eq!(
        lent,
        [(true, 2, true)],
        "exactly one record, the Push, read by the Push codec (MID 0x1D)"
    );
}

// ── R74 Scenario C: Rx(Frame) with malformed payload (Request MID
//                    but truncated body) → ParseError + FramingError
// R311fr — surfaces a ParseError only when the Request codec rejects the
// truncated body; with codec-request off the MID decodes as Unknown and
// no ParseError is raised. Gate on codec-request.
#[cfg(feature = "codec-request")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r74_rx_frame_malformed_request_payload_surfaces_parse_error() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    // Frame envelope OK (header + sn=0), but payload = [0x1C] alone
    // — Request::decode consumes the header then needs rid VLE bytes
    // that don't exist. parse_frame_payload returns CodecError;
    // poll_and_dispatch_one must surface ParseError AND fire
    // FramingError into the FSM (Established -> Closing edge).
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![0x05, 0x00, 0x1C]))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::ParseError(_)),
        "malformed application-layer payload must surface ParseError; \
         got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::Closing,
        "framing.error event from R74 path must transition \
         Established -> Closing (consistent with R76 transport-layer \
         malformed-wire policy)"
    );
}

// ── Scenario 5: Ready → LinkOpened mapping; engine advances
//                LinkOpening -> SentInitSyn via the helper
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r76_ready_maps_to_link_opened_event() {
    let (actions, mut engine) = fresh_setup();
    engine.process_event(E::OutboundStart);
    assert_eq!(engine.get_current_state(), S::LinkOpening);

    let mut driver = QueueDriver::with(vec![LinkEvent::Ready]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::AdvancedFsm),
        "Ready must AdvanceFsm; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::SentInitSyn,
        "Ready -> LinkOpened must advance LinkOpening -> SentInitSyn"
    );
}

// ── R311kc Scenario: Rx(InitAck enlarging a size param) →
//                    InitAckCapsRejected + framing.error teardown
//
// pico parity (`_Z_ERR_TRANSPORT_OPEN_SN_RESOLUTION`,
// unicast/transport.c:123-140): the fixture initiator advertises
// seq/req/batch = 0/0/0 (fixture_session_init_params), so an InitAck
// claiming seq_num_res=1 ENLARGES the advertisement and must reject the
// session — Closing with CloseReason::Invalid, not a silent min()
// adoption (the F-b carry this closes). The conforming-caps positive
// arm is Scenario 1 above (all-zero InitAck caps == the advertisement).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311kc_rx_init_ack_enlarged_caps_rejects_session() {
    use wz_runtime_tokio::session_glue::CloseReason;
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    let cookie = vec![0xC0, 0x01];
    // sn_res byte 0x01 = seq_num_res 1 (> advertised 0), req 0; batch 0.
    let wire = craft_initack_wire_with_caps(&cookie, 0x01, 0);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
        "enlarged InitAck caps must surface InitAckCapsRejected; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::Closing,
        "params rejection must drive the framing.error arm to Closing"
    );
    let trace = actions.trace_snapshot();
    assert!(
        trace.set_close_reason_count >= 1,
        "Closing entry must record a close reason"
    );
    assert_eq!(
        actions.close_reason(),
        Some(CloseReason::Invalid),
        "params rejection closes with INVALID (wire 'invalid parameters')"
    );
}

// ── R311kc NEG: an InitAck whose batch_size enlarges the advertisement
//               rejects even though seq/req conform — pico validates the
//               three parameters independently. R311kj — the own side is
//               a CONFIGURED 512 (the fixture's unset 0 advertises the
//               65535 ceiling on the wire since R311kj, so an unset own
//               side can no longer be "enlarged" by any u16 peer value).
//               The refusal is zenoh-pico's rule, which its ABI states.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311kc_rx_init_ack_enlarged_batch_size_rejects_session() {
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let mut params = fixture_session_init_params();
    params.batch_size = 512;
    params.link_rx.wider_init_ack_batch = WiderInitAckBatch::Refuse;
    let actions =
        new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_sent_init_syn(&mut engine);

    // seq/req = 0/0 conform; batch_size 1024 > advertised 512.
    let wire = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x00, 1024);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
        "enlarged batch_size must reject independently; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closing);
}

// The same InitAck under zenoh's rule, the default: the session keeps it and
// uses the smaller batch (`io/zenoh-transport/src/unicast/establishment/open.rs` @
// `state.transport.batch_size = state.transport.batch_size.min(init_ack.batch_size);`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_init_ack_naming_a_larger_batch_is_adopted_under_zenohs_rule() {
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = Arc::new(NoopOutboundDriver::default());
    let mut params = fixture_session_init_params();
    params.batch_size = 512;
    assert_eq!(
        params.link_rx.wider_init_ack_batch,
        WiderInitAckBatch::Adopt,
        "zenoh's rule is the default"
    );
    let actions =
        new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_sent_init_syn(&mut engine);

    // seq/req = 0/0 conform; batch_size 1024 > advertised 512.
    let wire = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x00, 1024);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        !matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
        "a larger batch is adopted under zenoh's rule; got {outcome:?}"
    );
    assert_ne!(engine.get_current_state(), S::Closing);
    assert_eq!(
        actions.negotiated_batch_mtu(),
        512,
        "the smaller batch of the two"
    );
}

// ── R311ke Scenario: per-channel RX SN gate — a duplicate/stale Frame
//                    SN drops typed (pico `_z_sn_precedes`, rx.c:108-131)
//                    while the other channel gates independently.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311ke_rx_duplicate_frame_sn_rejected_per_channel() {
    use wz_session_wire_fixtures::craft_frame_wire;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let mut driver = QueueDriver::with(vec![
        LinkEvent::Rx(RxFrame::new(craft_frame_wire(2, true))),
        LinkEvent::Rx(RxFrame::new(craft_frame_wire(2, true))), // duplicate
        LinkEvent::Rx(RxFrame::new(craft_frame_wire(1, true))), // backward
        LinkEvent::Rx(RxFrame::new(craft_frame_wire(2, false))), // other channel
    ]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::FramePayload { sn: 2, .. }),
        "first frame at sn=2 admits (unseeded channel tracks from it); got {outcome:?}"
    );
    let pre_state = engine.get_current_state();

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(
            outcome,
            DriverLoopOutcome::RxSnRejected {
                reliable: true,
                sn: 2,
                ..
            }
        ),
        "duplicate sn=2 must drop typed; got {outcome:?}"
    );
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(
            outcome,
            DriverLoopOutcome::RxSnRejected {
                reliable: true,
                sn: 1,
                ..
            }
        ),
        "backward sn=1 must drop typed; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        pre_state,
        "SN-gate drops must not advance the FSM (pico silent drop)"
    );

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(
            outcome,
            DriverLoopOutcome::FramePayload {
                reliable: false,
                sn: 2,
                ..
            }
        ),
        "best-effort channel gates independently of reliable; got {outcome:?}"
    );
}

// ── R311kj review fix: the InitAck params gate is SCOPED to
//    SentInitSyn — an ACCEPTOR mid-handshake receiving a bogus
//    enlarging InitAck is not refused by THAT gate. The R311kc
//    !is_established() scope was role-blind. What the acceptor does with
//    an InitAck it does not await is the `handshake-stray-message`
//    policy's: upstream's `fail` ends the attempt (zenoh's accept and
//    pico's listen both refuse any first message but an InitSyn), and
//    `ignore` leaves the acceptor waiting. The build's value is the one
//    this session runs under, so the test holds in each build.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311kj_acceptor_ignores_enlarging_init_ack() {
    use wz_runtime_tokio::policy::{HandshakeStrayMessage, SessionPolicy};
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let (actions, mut engine) = fresh_setup();
    // Accepting role: InboundStart -> AwaitingInitSyn.
    engine.process_event(E::InboundStart);
    let pre_state = engine.get_current_state();

    // Enlarging InitAck (seq_num_res 1 > advertised 0) aimed at the
    // acceptor — outside SentInitSyn the gate must not fire.
    let wire = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x01, 0);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        !matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
        "acceptor-side InitAck must not trigger the params gate; got {outcome:?}"
    );
    match SessionPolicy::from_build().handshake_stray_message() {
        HandshakeStrayMessage::Fail => {
            assert!(
                matches!(outcome, DriverLoopOutcome::HandshakeStrayRejected),
                "fail: the stray rule ends the attempt; got {outcome:?}"
            );
            assert_eq!(engine.get_current_state(), S::Closing);
        }
        // An InitAck repeats no step the acceptor answered, so the replay drops it too.
        HandshakeStrayMessage::Ignore | HandshakeStrayMessage::IgnoreAndReplay => {
            assert_eq!(
                engine.get_current_state(),
                pre_state,
                "ignore: the acceptor keeps waiting for its InitSyn"
            );
            assert!(
                !engine.is_in_final_state(),
                "acceptor session survives a bogus InitAck"
            );
        }
    }
}

// ── R311y817 Scenario: Rx(InitAck announcing a PATCH level above ours) →
//                      InitAckPatchRejected + framing.error teardown.
//
// The ext-chain member of the same "less or equal than the one in the
// InitSyn" family the R311kc tests above cover for the body's three size
// parameters. zenoh `bail!`s out of `PatchFsm::recv_init_ack`
// (`unicast/establishment/ext/patch.rs:78-84`) and zenoh-pico returns
// `_Z_ERR_GENERIC` before it builds the OpenSyn
// (`unicast/transport.c:142-148`); wz silently `min()`ed the level down and
// continued the handshake, which is the clause this closes.
//
// DISCRIMINATING against the R311kc gate: the fixture's caps are the
// all-zero conforming advertisement, so nothing the size rule looks at has
// moved and the rejection can only be the patch's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y817_rx_init_ack_future_patch_rejects_session() {
    use wz_runtime_tokio::session_glue::CloseReason;
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    // wz advertises CURRENT_PATCH = 1; the acceptor claims 2.
    let wire = craft_initack_wire_with_patch(&[0xC0, 0x01], 2);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
        "an InitAck patch above our InitSyn's must surface \
         InitAckPatchRejected; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::Closing,
        "patch rejection must drive the establishment.ext_rejected arm to Closing"
    );
    // R311y823 REVERSED THIS ASSERTION IN PLACE rather than deleting it. It
    // read `CloseReason::Invalid` ("wire 'invalid parameters'") because
    // R311y817 routed the patch reject through `framing.error` like every
    // other ext reject. zenoh closes GENERIC for extension failures and
    // reserves INVALID for the body's size parameters, so the same builder
    // shape now asserts the opposite outcome and the reversal is visible at
    // the site. The wire-byte half lives in
    // `r311y823_init_ack_patch_reject_closes_generic_on_the_wire`.
    assert_eq!(
        actions.close_reason(),
        Some(CloseReason::Generic),
        "an ext-chain rejection closes with GENERIC, not the body family's INVALID"
    );
    // The refused level must NOT have reached the min(): a torn-down
    // session that still recorded a negotiated patch would mean the
    // rejection ran after the state it was supposed to protect.
    assert!(
        !actions.patch_was_negotiated(),
        "a refused InitAck must not seed the negotiated patch level"
    );
}

// ── R311y817 POSITIVE: an InitAck at OUR OWN level is admitted, and the
//    level it announced is what the session negotiates. Without this arm
//    the rejection above is satisfied by a gate that refuses everything.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y817_rx_init_ack_at_our_own_patch_level_is_admitted() {
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    let wire = craft_initack_wire_with_patch(&[0xC0, 0x01], 1);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::AdvancedFsm),
        "an InitAck at our own patch level must advance; got {outcome:?}"
    );
    assert_eq!(
        engine.get_current_state(),
        S::GotInitAck,
        "the conforming InitAck still advances SentInitSyn -> GotInitAck"
    );
    assert_eq!(
        actions.negotiated_patch(),
        1,
        "the admitted level is what the session negotiates"
    );
}

// ── R311y817 POSITIVE: a PRE-PATCH acceptor — an InitAck with no `0x7`
//    entry at all — must be admitted. The extension is non-mandatory in
//    both references, so absence is a peer to negotiate DOWN to level 0,
//    never one to refuse. This is the arm that breaks if the comparison is
//    written as an equality or inverted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y817_rx_init_ack_without_a_patch_ext_is_admitted() {
    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);

    // `craft_initack_wire` carries NO ext chain at all.
    let wire = craft_initack_wire(&[0xC0, 0x01]);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        !matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
        "a pre-patch acceptor must not be refused; got {outcome:?}"
    );
    assert_eq!(
        actions.negotiated_patch(),
        0,
        "an absent patch ext negotiates to NO_PATCH, markers off"
    );
}

// ── R311y817 ASYMMETRY: the rule is INITIATOR-ONLY. An InitSyn announcing
//    a level above ours is a newer peer to be negotiated DOWN, and neither
//    reference refuses it — zenoh's `AcceptFsm::recv_init_syn` stores it
//    unexamined (`ext/patch.rs:168-175`) and answers `min(CURRENT, peer)`;
//    pico caps with the same `min` (`unicast/transport.c:237-241`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y817_acceptor_does_not_refuse_an_init_syn_announcing_a_future_patch() {
    use wz_session_core::accept_cookie::decode_accept_cookie;
    use wz_session_core::inbound::{parse_inbound, InboundFrame};
    use wz_session_wire_fixtures::craft_initsyn_wire_with_patch;

    let (recorder, actions, mut engine) = fresh_recording_setup();
    // Accepting role: InboundStart -> AwaitingInitSyn.
    engine.process_event(E::InboundStart);

    let wire = craft_initsyn_wire_with_patch(9);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        !matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
        "an acceptor must never apply the InitAck patch rule; got {outcome:?}"
    );
    assert!(
        !engine.is_in_final_state(),
        "the acceptor session survives an initiator announcing a future patch"
    );
    // R2774 — read from the COOKIE, not the slot. Between InitAck and OpenSyn
    // the acceptor no longer holds what it negotiated; it carries it in the
    // cookie this InitAck handed the peer, so that is where the level is.
    let cookie = recorder
        .snapshot()
        .sends
        .iter()
        .find_map(|(bytes, _)| match parse_inbound(bytes) {
            Ok(InboundFrame::Init {
                is_ack: true, body, ..
            }) => body.cookie.clone().into_option().map(|c| c.to_vec()),
            _ => None,
        })
        .expect("the acceptor answered with an InitAck carrying a cookie");
    let carried = decode_accept_cookie(
        fixture_session_init_params()
            .cookie_signing_key
            .signing_key(),
        &cookie,
    )
    .expect("the acceptor's own cookie verifies");
    assert_eq!(
        carried.negotiated.patch.0,
        Some(1),
        "the future level is capped at ours by the min(), not refused"
    );
}

// ── R311y817 DISCRIMINATOR: the ceiling is the chain wz ACTUALLY STAGED on
//    its InitSyn, not the `CURRENT_PATCH` constant.
//
//    pico compares against `ism._body._init._patch` — the InitSyn it built
//    — and that form is the one wz takes, so a build whose AP layer stages
//    an InitSyn chain WITHOUT a patch entry holds its peer to NO_PATCH.
//    An InitAck at level 1 is conforming against the default chain (the
//    positive arm above proves it) and REFUSED against an empty one; only
//    a ceiling read back from the slot can tell those two apart.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y817_the_patch_ceiling_is_the_staged_init_syn_chain() {
    use wz_runtime_tokio::session_glue::ExtChainRole;
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;

    let (actions, mut engine) = fresh_setup();
    assert_eq!(
        actions.advertised_patch(),
        1,
        "the default InitSyn chain advertises CURRENT_PATCH"
    );

    // This node now announces NO patch level at all.
    actions.set_ext_chain(ExtChainRole::InitSyn, Vec::new());
    assert_eq!(
        actions.advertised_patch(),
        0,
        "the ceiling follows the staged chain"
    );

    drive_to_sent_init_syn(&mut engine);
    let wire = craft_initack_wire_with_patch(&[0xC0, 0x01], 1);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
        "level 1 exceeds an advertisement of none and must be refused; \
         got {outcome:?}"
    );
}

/// R311y632 (§17) — a framing unit holding TWO transport messages delivers
/// BOTH, and the second arrives WITHOUT the peer sending again.
///
/// # What was wrong
///
/// `handle_inbound` read the message at the front of a unit and nothing read
/// the rest. That is not a stricter dialect than the wire's — zenoh holds a
/// batch open instead of flushing per message
/// (`zenoh-transport-1.5.0/src/common/pipeline.rs:318`, batching on by default)
/// and both reference receivers walk a received unit to its end
/// (`.../multicast/rx.rs:287`, `.../unicast/universal/rx.rs:220`,
/// `vendor/zenoh-pico/src/transport/multicast/rx.c:68-77`). So a peer's data
/// frame batched behind a keepalive was simply dropped by this participant.
///
/// # Why the empty driver queue is the discriminator
///
/// `QueueDriver` yields `LinkEvent::Lost { PeerClosed }` once its queue drains,
/// so the Frame cannot come from a second read of the link: it is in the
/// outcomes of the one unit read, or it was lost — which is exactly the claim.
/// The next read then reaches the link, which answers `LinkLost`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_batched_unit_delivers_every_message_it_carried() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    // [KeepAlive][Frame(best-effort, sn=0, empty payload)] — the smallest batch
    // that can exist. A Frame consumes the remainder of its unit by
    // construction, so a real batch ends with one and never begins with one.
    let unit = vec![0x04, 0x05, 0x00];
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(unit))]);

    let mut outcomes = poll_outcomes(&mut driver, &actions, &mut engine)
        .await
        .into_iter();
    let first = outcomes.next();
    assert!(
        matches!(first, Some(DriverLoopOutcome::SideEffectOnly)),
        "the KeepAlive at the front of the batch; got {first:?}"
    );

    let second = outcomes
        .next()
        .expect("the batched Frame is read in the same unit");
    assert!(outcomes.next().is_none(), "the unit holds two messages");
    match second {
        DriverLoopOutcome::FramePayload {
            reliable,
            sn,
            ref messages,
            ..
        } => {
            assert!(!reliable, "no R flag -> best-effort");
            assert_eq!(sn, 0);
            assert!(messages.is_empty(), "empty tail -> empty batch");
        }
        other => panic!(
            "the batched Frame must be delivered without the peer speaking \
             again; got {other:?}"
        ),
    }

    // And the unit is then EXHAUSTED rather than replayed: the next turn
    // reaches the link, which has nothing left.
    let third = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(third, DriverLoopOutcome::LinkLost(LostCause::PeerClosed)),
        "a drained unit must not keep answering; got {third:?}"
    );
}

/// A batch that holds a Frame, then a Frame of the other reliability, then a Frame of the first
/// again delivers all three, in order, and the unit is then exhausted.
///
/// # What was wrong
///
/// The sender of a batch puts a message of the other reliability behind a second Frame header
/// (its pipeline closes the open frame and goes on in the same batch). A Frame was read as the
/// tail of its unit, so its record walk met the second header where it expected a network
/// message, absorbed everything from there on as one `Unknown` record, and the records of the
/// second and third frames were lost: an upstream publisher's burst of twelve operations, one
/// of them best-effort, reached a subscriber as seven.
///
/// The discriminator is the empty queue, as in `a_batched_unit_delivers_every_message_it_carried`:
/// the second and third frames can come only from the one unit read.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_followed_by_a_second_frame_leaves_it_for_the_next_unit() {
    use wz_codecs::lent::Push;
    use wz_runtime_tokio::session_glue::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = || {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    // [Frame(reliable, sn 1) Push][Frame(best-effort, sn 0) Push][Frame(reliable, sn 2) Push]
    let mut unit = vec![0x25, 0x01];
    unit.extend(push());
    unit.extend([0x05, 0x00]);
    unit.extend(push());
    unit.extend([0x25, 0x02]);
    unit.extend(push());
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(unit))]);

    // Each record lent where its frame lies, as its frame's reliability and SN and whether it is
    // a Push; each outcome as reported.
    let (mut seen, mut outcomes) = (Vec::new(), Vec::new());
    read_one_unit(
        &mut driver,
        &actions,
        &mut engine,
        &mut |event: IterationEvent<'_, '_>| match event {
            IterationEvent::InPlace(record) => {
                seen.push((record.reliable(), record.sn(), record.push().is_some()))
            }
            IterationEvent::Poll(outcome) => outcomes.push(outcome.clone()),
            _ => {}
        },
    )
    .await;
    assert!(
        outcomes.is_empty(),
        "every frame's one record is lent and nothing else is reported; got {outcomes:?}"
    );
    assert_eq!(
        seen,
        [(true, 1, true), (false, 0, true), (true, 2, true)],
        "the one Push of each frame, in order, and nothing of the next"
    );

    let drained = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(drained, DriverLoopOutcome::LinkLost(LostCause::PeerClosed)),
        "a drained unit must not keep answering; got {drained:?}"
    );
}

/// The same batch, read where it lies (`dispatch_datagram`, the receive path of the fixed-memory
/// profile): the walk of the first frame's records stops at the second Frame header, and the
/// rest of the datagram is the next unit, read on from there where it lies, in the same call:
/// the records of the second and third frames are delivered after the first's, in order, and
/// nothing is parked as a copy for the driver.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_in_place_frame_followed_by_a_second_frame_reads_it_as_the_next_unit() {
    use wz_codecs::lent::Push;
    use wz_session_core::drive::DatagramReader;
    use wz_session_core::drive::{dispatch_datagram, DatagramPath};
    use wz_session_core::driver_loop::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = || {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    // [Frame(reliable, sn 1) Push][Frame(best-effort, sn 0) Push][Frame(reliable, sn 2) Push]
    let mut unit = vec![0x25, 0x01];
    unit.extend(push());
    unit.extend([0x05, 0x00]);
    unit.extend(push());
    unit.extend([0x25, 0x02]);
    unit.extend(push());

    let mut reader = DatagramReader::new();
    let mut seen: Vec<(bool, u64)> = Vec::new();
    let mut sink = |event: IterationEvent<'_, '_>| {
        if let IterationEvent::InPlace(rec) = event {
            seen.push((rec.reliable(), rec.sn()));
        }
    };
    let path = dispatch_datagram(
        &unit,
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut sink,
    );
    assert!(
        matches!(path, DatagramPath::InPlace),
        "the datagram begins with an admissible Frame; got {path:?}"
    );
    assert_eq!(
        seen,
        vec![(true, 1), (false, 0), (true, 2)],
        "each frame's record, in order, read where the datagram lies"
    );
}

/// A datagram its link keeps is read where it lies, one record for each lend while the host has
/// room for no more: a Frame of three Pushes and a Frame behind it are handed over four lends of
/// the same bytes, in order and each once. The Frame read part-way is not admitted again (its SN
/// is not refused as a duplicate), and nothing is parked as a copy to wait.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kept_datagram_is_read_on_from_where_it_stopped() {
    use wz_codecs::lent::Push;
    use wz_session_core::drive::{dispatch_datagram_in, DatagramReader, LentDatagram};
    use wz_session_core::driver_loop::{EventSink, IterationEvent};

    /// A host with room for one record each time the datagram is lent.
    #[derive(Default)]
    struct OneAtATime {
        seen: Vec<(bool, u64)>,
        refused: usize,
        handed: usize,
    }

    impl EventSink for OneAtATime {
        fn event(&mut self, event: IterationEvent<'_, '_>) {
            match event {
                IterationEvent::InPlace(rec) => {
                    self.seen.push((rec.reliable(), rec.sn()));
                    self.handed += 1;
                }
                IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { .. }) => self.refused += 1,
                _ => {}
            }
        }

        fn takes_another(&mut self) -> bool {
            self.handed == 0
        }

        // A test hand: each unit is a take of its own.
        fn runs_on(&mut self) -> bool {
            false
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = || {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    // [Frame(reliable, sn 1) Push Push Push][Frame(best-effort, sn 0) Push]
    let mut unit = vec![0x25, 0x01];
    unit.extend(push());
    unit.extend(push());
    unit.extend(push());
    unit.extend([0x05, 0x00]);
    unit.extend(push());

    let mut reader = DatagramReader::new();
    let mut sink = OneAtATime::default();
    let mut lends = 0;
    loop {
        sink.handed = 0;
        dispatch_datagram_in(
            LentDatagram::bytes(&unit).kept_by_link(true),
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            &mut (),
            0,
            &mut sink,
        );
        lends += 1;
        if !reader.resumes() {
            break;
        }
        assert!(lends < 8, "each lend moves the dispatch on");
    }
    assert_eq!(
        sink.seen,
        vec![(true, 1), (true, 1), (true, 1), (false, 0)],
        "each record once, in order"
    );
    assert_eq!(lends, 4, "one record for each lend");
    assert_eq!(
        sink.refused, 0,
        "the Frame read part-way is not admitted again"
    );
}

/// A frame the SN gate refuses is dropped with its records, and the frame of the other
/// reliability behind it in the same batch is still delivered: upstream drains a refused frame's
/// reader and reads the batch on. The discriminator is the empty queue again: the best-effort
/// frame can come only from the unit that held the refused one.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_frame_leaves_the_frame_behind_it_for_the_next_unit() {
    use wz_codecs::lent::Push;
    use wz_runtime_tokio::session_glue::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = || {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    // [Frame(reliable, sn 1) Push], then [Frame(reliable, sn 1) Push][Frame(best-effort, sn 0) Push]
    let mut first = vec![0x25, 0x01];
    first.extend(push());
    let mut batch = first.clone();
    batch.extend([0x05, 0x00]);
    batch.extend(push());
    let mut driver = QueueDriver::with(vec![
        LinkEvent::Rx(RxFrame::new(first)),
        LinkEvent::Rx(RxFrame::new(batch)),
    ]);

    // Each record lent where its frame lies, as its frame's reliability and SN and whether it is
    // a Push; each outcome as reported.
    let (mut delivered, mut outcomes) = (Vec::new(), Vec::new());
    read_one_unit(
        &mut driver,
        &actions,
        &mut engine,
        &mut |event: IterationEvent<'_, '_>| match event {
            IterationEvent::InPlace(record) => {
                delivered.push((record.reliable(), record.sn(), record.push().is_some()))
            }
            IterationEvent::Poll(outcome) => outcomes.push(outcome.clone()),
            _ => {}
        },
    )
    .await;
    assert_eq!(
        delivered,
        [(true, 1, true)],
        "the first frame's Push is delivered; outcomes {outcomes:?}"
    );
    let (mut behind, mut refused) = (Vec::new(), Vec::new());
    read_one_unit(
        &mut driver,
        &actions,
        &mut engine,
        &mut |event: IterationEvent<'_, '_>| match event {
            IterationEvent::InPlace(record) => {
                behind.push((record.reliable(), record.sn(), record.push().is_some()))
            }
            IterationEvent::Poll(outcome) => refused.push(outcome.clone()),
            _ => {}
        },
    )
    .await;
    assert!(
        matches!(
            refused.as_slice(),
            [DriverLoopOutcome::RxSnRejected {
                reliable: true,
                sn: 1,
                ..
            }]
        ),
        "the duplicate is refused, and only it; got {refused:?}"
    );
    assert_eq!(
        behind,
        [(false, 0, true)],
        "the best-effort frame behind the refused one is delivered, its one Push"
    );
    let drained = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(drained, DriverLoopOutcome::LinkLost(LostCause::PeerClosed)),
        "a drained unit must not keep answering; got {drained:?}"
    );
}

/// The same batch read where it lies (`dispatch_datagram`): the refused frame's records are
/// walked to find where they end, and the best-effort frame behind them is the next unit.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_in_place_refused_frame_leaves_the_frame_behind_it_for_the_next_unit() {
    use wz_codecs::lent::Push;
    use wz_session_core::drive::dispatch_datagram;
    use wz_session_core::drive::DatagramReader;
    use wz_session_core::driver_loop::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = || {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    let mut first = vec![0x25, 0x01];
    first.extend(push());
    let mut batch = first.clone();
    batch.extend([0x05, 0x00]);
    batch.extend(push());

    let mut reader = DatagramReader::new();
    let mut seen: Vec<(bool, u64)> = Vec::new();
    let mut refused: Vec<(bool, u64)> = Vec::new();
    let mut sink = |event: IterationEvent<'_, '_>| match event {
        IterationEvent::InPlace(rec) => seen.push((rec.reliable(), rec.sn())),
        IterationEvent::Poll(DriverLoopOutcome::RxSnRejected { reliable, sn, .. }) => {
            refused.push((*reliable, *sn))
        }
        _ => {}
    };
    dispatch_datagram(
        &first,
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut sink,
    );
    dispatch_datagram(
        &batch,
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut sink,
    );
    // What follows the refused frame is read on where the datagram lies, in the same call.
    assert_eq!(refused, vec![(true, 1)], "the duplicate is refused");
    assert_eq!(
        seen,
        vec![(true, 1), (false, 0)],
        "the first frame, then the best-effort frame behind the refused one"
    );
}

/// A datagram whose first message is not a Frame (a KeepAlive) and whose second is, read where it
/// lies (`dispatch_datagram`): the KeepAlive is decoded and judged where the datagram lies, the
/// Frame behind it is read in place in the same call, and nothing of the datagram is parked as a
/// copy for the driver.
#[cfg(feature = "codec-push")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_is_not_a_frame_is_read_where_it_lies_and_the_datagram_read_on() {
    use wz_codecs::lent::Push;
    use wz_session_core::drive::DatagramReader;
    use wz_session_core::drive::{dispatch_datagram, DatagramPath};
    use wz_session_core::driver_loop::IterationEvent;

    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    let push = {
        let push = Push {
            header: 0x1D,
            ..Push::default()
        };
        wz_codecs_test_support::with_empty_inline_put(push).encode_to_vec()
    };
    // [KeepAlive][Frame(reliable, sn 1) Push]
    let mut unit = vec![0x04, 0x25, 0x01];
    unit.extend(push);

    let mut reader = DatagramReader::new();
    let mut seen: Vec<(bool, u64)> = Vec::new();
    let mut sink = |event: IterationEvent<'_, '_>| {
        if let IterationEvent::InPlace(rec) = event {
            seen.push((rec.reliable(), rec.sn()));
        }
    };
    let path = dispatch_datagram(
        &unit,
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut sink,
    );
    assert_eq!(
        path,
        DatagramPath::Control,
        "the first message names the path"
    );
    assert_eq!(
        seen,
        vec![(true, 1)],
        "the Frame behind the KeepAlive, read in the same call"
    );
}

/// An empty datagram holds no message, so whether its link lends it or keeps it nothing is
/// dispatched or reported, the session is left as it was and no step is noted to go on from.
/// Turned red by a walk that reads a first message whatever the datagram holds.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_empty_datagram_is_passed_over_lent_or_kept() {
    use wz_session_core::drive::{
        dispatch_datagram, dispatch_datagram_in, DatagramPath, DatagramReader, LentDatagram,
    };
    use wz_session_core::driver_loop::{EventSink, IterationEvent};

    /// A host counting what it is told of a datagram its link keeps.
    #[derive(Default)]
    struct Keeps {
        events: usize,
    }

    impl EventSink for Keeps {
        fn event(&mut self, _event: IterationEvent<'_, '_>) {
            self.events += 1;
        }

        // A test hand: each unit is a take of its own.
        fn runs_on(&mut self) -> bool {
            false
        }

        fn takes_units(&mut self, _begun: bool) {}
    }

    let mut reader = DatagramReader::new();

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);
    let mut reported = 0usize;
    let mut lends = |_event: IterationEvent<'_, '_>| reported += 1;
    let path = dispatch_datagram(
        &[],
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        0,
        &mut lends,
    );
    assert_eq!(
        path,
        DatagramPath::InPlace,
        "a lent empty datagram has no unit"
    );
    assert_eq!(reported, 0, "nothing is dispatched");

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);
    let mut keeps = Keeps::default();
    let path = dispatch_datagram_in(
        LentDatagram::bytes(&[]).kept_by_link(true),
        wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
        &mut engine,
        &mut reader,
        &mut (),
        0,
        &mut keeps,
    );
    assert_eq!(
        path,
        DatagramPath::InPlace,
        "a kept empty datagram has no unit"
    );
    assert_eq!(keeps.events, 0, "nothing is dispatched");
    assert!(!reader.resumes(), "and no step is noted");
}

/// A Frame the in-place reader refuses is refused as the copying path refuses it, and read no
/// further than its head: one whose head does not decode is a parse error, and one whose own
/// extension chain holds an extension the Frame does not define, with the M bit set, is refused
/// with nothing to report; either is a framing error, which takes the session to Closing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_the_in_place_reader_refuses_is_a_framing_error_read_no_further_than_its_head() {
    use wz_session_core::drive::DatagramReader;
    use wz_session_core::drive::{dispatch_datagram, DatagramPath, Refused};
    use wz_session_core::driver_loop::IterationEvent;

    // [Frame(reliable)] with no sequence number; [Frame(reliable, Z, sn 1)] whose one extension
    // is a unit of id 0xF with the M bit, which no Frame defines.
    for (unit, reason, parse_error) in [
        (vec![0x25], Refused::FrameHead, true),
        (vec![0xA5, 0x01, 0x1F], Refused::FrameExt, false),
    ] {
        let (actions, mut engine) = fresh_setup();
        drive_to_established(&mut engine);
        let mut reader = DatagramReader::new();
        let mut parse_errors = Vec::new();
        let mut sink = |event: IterationEvent<'_, '_>| {
            if let IterationEvent::Poll(outcome) = event {
                parse_errors.push(matches!(outcome, DriverLoopOutcome::ParseError(_)));
            }
        };
        let path = dispatch_datagram(
            &unit,
            wz_session_core::drive::ReadFor::new(&actions, actions.kernel_peer()),
            &mut engine,
            &mut reader,
            0,
            &mut sink,
        );
        assert_eq!(path, DatagramPath::Refused(reason), "{unit:?}");
        assert_eq!(parse_errors, [parse_error], "{unit:?}: one outcome");
        assert_eq!(
            engine.get_current_state(),
            S::Closing,
            "{unit:?}: the framing error closes"
        );
    }
}

/// A transport message behind the last record of a Frame is the next unit of the batch as well,
/// where a frame used to take it for a record it could not read.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_frame_followed_by_a_transport_message_leaves_it_for_the_next_unit() {
    let (actions, mut engine) = fresh_setup();
    drive_to_established(&mut engine);

    // [Frame(reliable, sn 1), no record][KeepAlive]
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![0x25, 0x01, 0x04]))]);

    let mut unit = poll_outcomes(&mut driver, &actions, &mut engine)
        .await
        .into_iter();
    match unit.next() {
        Some(DriverLoopOutcome::FramePayload {
            reliable,
            sn,
            messages,
            ..
        }) => {
            assert!(reliable);
            assert_eq!(sn, 1);
            assert!(
                messages.is_empty(),
                "the KeepAlive is not a record of the frame; got {messages:?}"
            );
        }
        other => panic!("expected the Frame, got {other:?}"),
    }
    let second = unit.next();
    assert!(
        matches!(second, Some(DriverLoopOutcome::SideEffectOnly)),
        "the KeepAlive behind the frame, read in the same unit; got {second:?}"
    );
}

// ── R311y823: the CLOSE REASON BYTE an establishment-EXTENSION reject puts
//              on the wire.
//
// zenoh splits the establishment reject family in two, and the split is a
// wire fact rather than a log level. The BODY's size parameters close
// INVALID (`recv_init_ack`'s FrameSN / RequestID arms,
// `unicast/establishment/open.rs:288,304`), and every EXTENSION handler
// failure closes GENERIC -- QoS, Shm, Auth, MultiLink, LowLatency,
// Compression and Patch all reach `link.close(Some(GENERIC))` through the
// same `map_err` (`open.rs:321-364`, mirrored on the accept side at
// `accept.rs:234-356`). The reason is what a peer READS: `link.close`
// encodes `Close { reason, session: false }` and sends it before dropping
// the link (`unicast/link.rs:103-114`).
//
// wz routed the whole ext-reject family through the FSM's `framing.error`
// arm, which closes INVALID -- so a wz initiator refusing an over-claiming
// PATCH told the peer "invalid parameters" where zenoh says "generic".
// zenoh-pico cannot arbitrate: it returns `_Z_ERR_GENERIC` and drops the
// link WITHOUT sending any Close at all (`unicast/transport.c:141-152`),
// so zenoh is the only upstream that puts a byte there.
//
// The three tests below are ONE discriminator, not three assertions. A and
// B take the same path to `Closing` from the same state and differ only in
// the family, so a change that moved both would be moving the FSM's
// close-reason default rather than splitting the family; C holds the other
// direction, where a teardown that never was an establishment reject at all
// must keep INVALID.
fn fresh_recording_setup() -> (
    Arc<LifecycleRecordingDriver>,
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    recording_setup_of(fixture_session_init_params())
}

/// [`fresh_recording_setup`] of a session of `params`.
fn recording_setup_of(
    params: SessionInitParams,
) -> (
    Arc<LifecycleRecordingDriver>,
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let recorder = Arc::new(LifecycleRecordingDriver::default());
    let outbound: Arc<dyn BoxedLinkDriver + Send + Sync> = recorder.clone();
    let actions =
        new_session_actions(outbound, params, TokioTime::new()).expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (recorder, actions, engine)
}

/// The reason byte of the Close frame this session put on the wire, `None`
/// when it put none there. Panics when there is more than one. A silent
/// teardown is a different defect from a wrong reason, so each caller names
/// which of the two it expects.
fn close_reason_byte(recorder: &LifecycleRecordingDriver) -> Option<u8> {
    let snap = recorder.snapshot();
    let closes: Vec<&(Vec<u8>, wz_runtime_tokio::Reliability)> = snap
        .sends
        .iter()
        .filter(|(bytes, _)| bytes.first().map(|h| h & 0x1f) == Some(T_MID_CLOSE))
        .collect();
    assert!(
        closes.len() <= 1,
        "expected at most one Close frame on the wire; sends were {:?}",
        snap.sends
    );
    let bytes = &closes.first()?.0;
    assert_eq!(bytes.len(), 2, "Close is a header plus one reason byte");
    Some(bytes[1])
}

/// What a session of `params`, established, puts on the wire once it reads its peer's Close: the
/// reason byte of the Close it answers with, `None` for none. Its end is the peer's Close
/// whatever it answers.
async fn answer_to_a_peers_close(params: SessionInitParams) -> Option<u8> {
    use wz_session_core::link::{LinkCause, LinkCauseKind};
    let (recorder, actions, mut engine) = recording_setup_of(params);
    drive_to_established(&mut engine);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(vec![T_MID_CLOSE, 0x00]))]);
    let _ = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert_eq!(
        actions.end_cause(),
        LinkCause::new(LinkCauseKind::ClosedByPeer, 0),
        "the session ends as its peer's Close"
    );
    close_reason_byte(&recorder)
}

/// A client's session that reads its peer's Close answers it with a Close carrying EXPIRED where
/// the build writes that Close and its `loss-close` policy is `client-sessions`, as zenoh-pico's
/// client reads the Close as a failed read and closes its transport with EXPIRED; a peer's
/// session, and a client's under `never`, write nothing, as zenoh's. Turned red by a peer's Close
/// left out of the ends `loss-close` answers (`drive::decide_admitted`), or answered whatever
/// the mode or the policy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_clients_session_answers_its_peers_close_where_its_policy_owes_one() {
    use wz_runtime_tokio::session_glue::CloseReason;
    use wz_session_core::close_reason::LEASE_EXPIRY_CLOSES;
    use wz_session_core::policy::LossClose;
    let mut client = SessionInitParams {
        whatami: wz_session_core::WhatAmI::Client,
        ..fixture_session_init_params()
    };
    client
        .policy
        .select_loss_close(LossClose::ClientSessions)
        .expect("a test build's domain holds client-sessions");
    assert!(
        client.loss_tells_peer(),
        "CONTROL: a client's session under client-sessions owes the Close"
    );
    let owed = LEASE_EXPIRY_CLOSES.then_some(CloseReason::Expired as u8);
    assert_eq!(
        answer_to_a_peers_close(client.clone()).await,
        owed,
        "a client's session"
    );
    assert_eq!(
        answer_to_a_peers_close(fixture_session_init_params()).await,
        None,
        "a peer's session writes nothing"
    );
    let mut never = client;
    never
        .policy
        .select_loss_close(LossClose::Never)
        .expect("a test build's domain holds never");
    assert_eq!(
        answer_to_a_peers_close(never).await,
        None,
        "a client's under never writes nothing"
    );
}

// ── R311y823 A: an InitAck announcing a PATCH level above ours closes
//                GENERIC, because the patch rides the EXTENSION chain.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y823_init_ack_patch_reject_closes_generic_on_the_wire() {
    use wz_runtime_tokio::session_glue::CloseReason;
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (recorder, actions, mut engine) = recording_setup_of(params);
        drive_to_sent_init_syn(&mut engine);

        // wz advertises CURRENT_PATCH = 1; the acceptor claims 2.
        let wire = craft_initack_wire_with_patch(&[0xC0, 0x01], 2);
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
            "an InitAck patch above our InitSyn's must surface \
             InitAckPatchRejected; got {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Generic),
            "an EXTENSION reject closes GENERIC (zenoh routes every ext \
             handler's error through the GENERIC map_err, not the body's \
             INVALID arm)"
        );
        assert_eq!(
            close_reason_byte(&recorder),
            close_the_peer_reads(failure, CloseReason::Generic),
            "{failure:?}: the byte the peer reads must be GENERIC(0), not INVALID(1)"
        );
    }
}

// ── R311y823 B (the NEGATIVE half of the pair): an InitAck enlarging a BODY
//               size parameter still closes INVALID. Same state, same
//               teardown arm, same wire assertion -- only the family differs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y823_init_ack_caps_reject_still_closes_invalid_on_the_wire() {
    use wz_runtime_tokio::session_glue::CloseReason;
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (recorder, actions, mut engine) = recording_setup_of(params);
        drive_to_sent_init_syn(&mut engine);

        // sn_res byte 0x01 = seq_num_res 1, above the fixture's advertised 0.
        let wire = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x01, 0);
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
            "enlarged InitAck caps must surface InitAckCapsRejected; got {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Invalid),
            "a BODY size-parameter reject keeps INVALID (zenoh reserves it \
             for exactly these fields)"
        );
        assert_eq!(
            close_reason_byte(&recorder),
            // The literal, not `Invalid as u8`: this is the byte a stock peer names,
            // and a cast would agree with whatever the enum happened to say.
            (failure == EstablishmentFailure::CloseWithReason).then_some(0x02),
            "{failure:?}: the byte the peer reads must stay INVALID(2), upstream's value"
        );
    }
}

// ── R311y823 C: a PAYLOAD framing error is not an establishment reject and
//               must keep INVALID.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r311y823_malformed_frame_still_closes_invalid_on_the_wire() {
    use wz_runtime_tokio::session_glue::CloseReason;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (recorder, actions, mut engine) = recording_setup_of(params);
        drive_to_sent_init_syn(&mut engine);

        // A truncated InitAck: the header claims a body the bytes do not carry.
        let wire = vec![T_MID_INIT | FLAG_T_INIT_A | FLAG_T_INIT_S, 0x00];
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::ParseError(_)),
            "a truncated frame is a parse error; got {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Invalid),
            "a framing error is not an establishment-extension reject"
        );
        assert_eq!(
            close_reason_byte(&recorder),
            (failure == EstablishmentFailure::CloseWithReason).then_some(0x02),
            "{failure:?}: INVALID is 2 on upstream's wire"
        );
    }
}

// ── R2389: the SCOPE BIT (`FLAG_T_CLOSE_S`) an establishment-phase
//              reject puts on the wire.
//
// The reason byte above says WHY a handshake was refused; this bit says HOW
// MUCH the peer should tear down, and zenoh's receiver branches on exactly
// it -- `handle_close` calls `delete()` when the bit is set and
// `del_link(link)` when it is clear (`unicast/universal/rx.rs:60-73`).
//
// zenoh's establishment closes are LINK closes on both roles. Every reject
// in `open.rs` and `accept.rs` reaches the wire through the same `step!`
// macro -> `link.close(reason)` (`open.rs:646`, `accept.rs:717`), and that
// function builds `Close { reason, session: false }`
// (`unicast/link.rs:103-114`). The rationale is structural rather than
// stylistic: during establishment there is no transport to delete yet.
//
// zenoh-pico cannot arbitrate here, for the same reason it could not
// arbitrate the reason byte: on an establishment reject it clears the
// message and returns the error (`unicast/transport.c:150-152`) and its
// caller frees the link (`transport/manager.c:52-55`) WITHOUT sending any
// Close at all. So zenoh is the only upstream that puts a byte there, and
// the answer is unanimous by default rather than chosen between references.
//
// That is what separates this clause from the one R311y839 deliberately
// LEFT open. There the question was the last link of an ESTABLISHED
// session, where the two references genuinely disagree (zenoh sends S=0
// from every unicast site; zenoh-pico's lease-expiry close sets the bit,
// `unicast/lease.c:99` -> `transport.c:322-324`) and both are reachable, so
// it was not decidable. Before Established, only one reference speaks.
//
// wz derived the bit from the LINK SET alone (`close_scope_is_session` =
// `link_count() <= 1`), and the aggregation set is populated at JOIN time,
// so throughout establishment it is empty and the bit came out SET.
//
// REACHABLE AND DESTRUCTIVE, not latent: wz dialing a SECOND link to a peer
// it already aggregates with runs that link's handshake on a throwaway
// `SessionCore` whose link set is empty. zenoh's acceptor adds the link to
// the EXISTING transport when it completes its side, so a wz initiator that
// then fails (an `open_ack.timeout`, say) sends S=1 on a socket the peer has
// already aggregated -- and the peer `delete()`s the whole transport,
// including the healthy links. That is the same class R311y839 fixed for the
// established phase, surviving in the phase before it.
//
// The three tests are ONE discriminator. D and E differ in the reason FAMILY
// (ext vs body) and must AGREE on the scope, which is what says the bit
// tracks the PHASE and not the family the reason split sorts on; F holds the
// other side, where a session that really did establish keeps the byte
// R311y839 deliberately did not move.

/// The scope bit of the sole Close frame this session put on the wire, read
/// off the emitted HEADER rather than through wz's own decoder -- the bytes
/// are the thing under test, so projecting them back through the parser that
/// reads them would assert the fix against itself.
fn sole_close_scope(recorder: &LifecycleRecordingDriver) -> bool {
    let snap = recorder.snapshot();
    let closes: Vec<&(Vec<u8>, wz_runtime_tokio::Reliability)> = snap
        .sends
        .iter()
        .filter(|(bytes, _)| bytes.first().map(|h| h & 0x1f) == Some(T_MID_CLOSE))
        .collect();
    assert_eq!(
        closes.len(),
        1,
        "expected exactly one Close frame on the wire; sends were {:?}",
        snap.sends
    );
    closes[0].0[0] & wz_codecs::wire_const::FLAG_T_CLOSE_S != 0
}

// ── R2389 D: an EXTENSION reject during establishment is a LINK close.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2389_init_ack_patch_reject_closes_link_scoped_on_the_wire() {
    use wz_session_wire_fixtures::craft_initack_wire_with_patch;

    let (recorder, actions, mut engine) = fresh_recording_setup();
    drive_to_sent_init_syn(&mut engine);

    assert!(
        !actions.is_established(),
        "precondition: the reject happens BEFORE any session exists",
    );

    let wire = craft_initack_wire_with_patch(&[0xC0, 0x01], 2);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckPatchRejected),
        "an InitAck patch above our InitSyn's must surface \
         InitAckPatchRejected; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closing);
    assert!(
        !sole_close_scope(&recorder),
        "an establishment reject is a LINK close (zenoh's `link.close` \
         sends `session: false`, unicast/link.rs:103-114) -- S=1 here makes \
         a peer that has already aggregated this link delete() the whole \
         transport",
    );
}

// ── R2389 E: a BODY reject during establishment is a LINK close too.
//               Different reason family from D, SAME scope.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2389_init_ack_caps_reject_closes_link_scoped_on_the_wire() {
    use wz_session_wire_fixtures::craft_initack_wire_with_caps;

    let (recorder, actions, mut engine) = fresh_recording_setup();
    drive_to_sent_init_syn(&mut engine);

    let wire = craft_initack_wire_with_caps(&[0xC0, 0x01], 0x01, 0);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);

    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::InitAckCapsRejected),
        "enlarged InitAck caps must surface InitAckCapsRejected; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Closing);
    assert!(
        !sole_close_scope(&recorder),
        "the BODY family closes INVALID where the ext family closes GENERIC, \
         but BOTH are pre-session and so both are LINK closes -- the scope \
         bit tracks the phase, not the reason family",
    );
}

// ── R2389 F (the CONTROL): once a session really exists, the single-link
//               close keeps the SESSION scope R311y839 deliberately left in
//               place. Without this the fix would read as "always clear".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn r2389_an_established_session_closes_in_the_scope_its_build_states() {
    use wz_session_core::close_reason::CLOSES_NAME_THE_LINK;
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (recorder, actions, mut engine) = recording_setup_of(params);
        drive_to_sent_init_syn(&mut engine);

        engine.process_event(E::InitAckReceived);
        engine.process_event(E::OpenAckReceived);
        assert_eq!(engine.get_current_state(), S::Established);
        assert!(
            actions.is_established(),
            "precondition: this link now carries a session",
        );

        engine.process_event(E::SessionClose);
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(
            sole_close_scope(&recorder),
            !CLOSES_NAME_THE_LINK,
            "{failure:?}: closing the only link of an ESTABLISHED session is closing the \
             session, as zenoh-pico's is, but in a build whose every Close names its link, \
             as zenoh's does",
        );
    }
}

/// R2782 — the initiator's twin of the acceptor's spent nonce: the OpenAck
/// that completed a handshake admits NOTHING after it.
///
/// MEASURED before the fix, through this same drive: a replay of the
/// OpenAck after `Established` reset the RX SN baseline -- the parse step
/// applied every OpenAck's `initial_sn` -- and a frame the session had
/// already delivered was delivered again. An OpenAck is now admitted only
/// in the machine's step that awaits one, `GotInitAck`.
///
/// The replay announces a different `initial_sn`, so "the baseline did not
/// move" is a claim about the replay and not about two equal seeds.
#[cfg(all(feature = "session-unicast-open", feature = "codec-open-body"))]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_replayed_open_ack_after_established_is_not_admitted() {
    use wz_session_wire_fixtures::{craft_frame_wire, craft_openack_wire};

    let (actions, mut engine) = fresh_setup();
    drive_to_sent_init_syn(&mut engine);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_initack_wire(
        &[0x11; 8],
    )))]);
    let _ = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert_eq!(
        engine.get_current_state(),
        S::GotInitAck,
        "the OpenSyn is out, so an OpenAck is awaited"
    );
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_openack_wire(0)))]);
    let _ = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert_eq!(engine.get_current_state(), S::Established);

    for sn in [0u64, 1] {
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_frame_wire(
            sn, true,
        )))]);
        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::FramePayload { .. }),
            "frame {sn} is delivered; got {outcome:?}"
        );
    }
    let rx_before = actions.kernel_peer().gates().row();

    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_openack_wire(1)))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::SideEffectOnly),
        "the replay is dropped at admission; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::Established);

    let mut driver =
        QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(craft_frame_wire(1, true)))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::RxSnRejected { .. }),
        "the already-delivered frame 1 is a duplicate and stays one; got {outcome:?}"
    );
    assert_eq!(
        actions.kernel_peer().gates().row(),
        rx_before,
        "the replay did not move the RX baseline"
    );
}

// ── A node's link admission: a link it holds the node by another link for is
//    refused MAX_LINKS, and a link it has no room for closes INVALID.
//
// Upstream tells a peer whose link a node refuses for another link to the same
// node MAX_LINKS, and closes a transport past its `max_sessions` with INVALID
// (`io/zenoh-transport/src/unicast/manager.rs` @ `max_sessions`). The two tests
// are one discriminator: the same InitAck is refused by the same dial, once by an
// admission with room for the link and once by one with none, so the reason can
// only be the room's.

/// An admission that refuses every link at its zid; `room` says whether it had a row for the
/// link when the link was opened.
struct RefusesAtTheZid {
    room: bool,
}

impl wz_session_core::link_admission::LinkAdmission for RefusesAtTheZid {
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
    fn has_row(&self, _token: u64) -> bool {
        self.room
    }
}

/// The outcome, the reason byte on the wire if a Close was sent and whether an OpenSyn went out,
/// for a dial of `params` whose node's admission is `admission` and whose InitAck it refuses.
async fn dial_refused_at_the_init_ack(
    params: SessionInitParams,
    admission: RefusesAtTheZid,
) -> (DriverLoopOutcome, S, Option<u8>, bool) {
    let (recorder, actions, mut engine) = recording_setup_of(params);
    actions.install_link_admission(Arc::new(admission), true);
    drive_to_sent_init_syn(&mut engine);
    let wire = craft_initack_wire(&[0xC0, 0x01]);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    (
        outcome,
        engine.get_current_state(),
        close_reason_byte(&recorder),
        sent_an_open(&recorder),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_the_node_holds_the_peer_by_another_for_is_refused_max_links() {
    use wz_runtime_tokio::session_glue::CloseReason;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (outcome, state, reason, opened) =
            dial_refused_at_the_init_ack(params, RefusesAtTheZid { room: true }).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::LinkRefused),
            "a link refused for another link to the node is LinkRefused; got {outcome:?}"
        );
        assert_eq!(
            state,
            S::SentInitSyn,
            "the refusal leaves the FSM where it was"
        );
        assert_eq!(
            reason,
            Some(CloseReason::MaxLinks as u8),
            "{failure:?}: the peer reads MAX_LINKS: the node holds it by another link"
        );
        assert!(!opened, "no OpenSyn follows a refused InitAck");
    }
}

/// Turned red by a refusal for want of room that reads as a second link: the peer is then told
/// MAX_LINKS, which says the node holds it already, and the dialler takes its connect as held
/// and dials again for ever, as a router whose link table was smaller than its
/// `max_sessions` stalled every peer past the table (Layer E7s).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_link_the_node_has_no_room_for_closes_invalid_before_the_open() {
    use wz_runtime_tokio::session_glue::CloseReason;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (outcome, state, reason, opened) =
            dial_refused_at_the_init_ack(params, RefusesAtTheZid { room: false }).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::LinkNoRoom),
            "a link the node has no room for is LinkNoRoom; got {outcome:?}"
        );
        assert_eq!(
            state,
            S::Closing,
            "the open fails: the FSM takes framing.error"
        );
        assert_eq!(
            reason,
            close_the_peer_reads(failure, CloseReason::Invalid),
            "{failure:?}: the peer reads INVALID, upstream's reason for a node past max_sessions"
        );
        assert!(!opened, "no OpenSyn follows a refused InitAck");
    }
}

// ── Decision D4: a dial made for a node closes at the InitAck of another.
//
// Upstream compares the expected zid with the InitAck's once every
// extension handler has taken the InitAck, and on a mismatch closes the link
// with INVALID before it builds the OpenSyn
// (`io/zenoh-transport/src/unicast/establishment/open.rs`
// @ `// Check if the expected_zid matches the peer's ZID`). The two tests are one discriminator:
// the same InitAck (`FIXTURE_LISTENER_ZID`) is refused for a dial made for
// another node and admitted for a dial made for it, so the refusal can only be
// the zid's.

/// Whether the session put an OpenSyn on the wire.
fn sent_an_open(recorder: &LifecycleRecordingDriver) -> bool {
    recorder.snapshot().sends.iter().any(|(bytes, _)| {
        bytes.first().map(|h| h & 0x1f) == Some(wz_codecs::wire_const::T_MID_OPEN)
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_init_ack_from_another_node_than_the_dial_named_closes_invalid_before_the_open() {
    use wz_runtime_tokio::session_glue::CloseReason;

    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let (recorder, actions, mut engine) = recording_setup_of(params);
        let mut another = [0u8; 16];
        another[..4].copy_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]);
        actions.expect_peer_zid(another);
        drive_to_sent_init_syn(&mut engine);

        let wire = craft_initack_wire(&[0xC0, 0x01]);
        let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
        let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
        assert!(
            matches!(outcome, DriverLoopOutcome::InitAckPeerMismatch),
            "an InitAck from another zid must surface InitAckPeerMismatch; got {outcome:?}"
        );
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
        assert_eq!(
            close_reason_byte(&recorder),
            close_the_peer_reads(failure, CloseReason::Invalid),
            "{failure:?}: the peer reads INVALID, upstream's reason for this check"
        );
        assert!(
            !sent_an_open(&recorder),
            "no OpenSyn reaches a node the dial was not made for"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_init_ack_from_the_node_the_dial_named_is_admitted_whatever_its_spelling() {
    use wz_session_wire_fixtures::FIXTURE_LISTENER_ZID;

    let (recorder, actions, mut engine) = fresh_recording_setup();
    // The same zid read back to sixteen bytes: the wire drops the high zero
    // bytes, so this spelling and the InitAck's four bytes are one zid.
    let mut padded = [0u8; 16];
    padded[..FIXTURE_LISTENER_ZID.len()].copy_from_slice(&FIXTURE_LISTENER_ZID);
    actions.expect_peer_zid(padded);
    drive_to_sent_init_syn(&mut engine);

    let wire = craft_initack_wire(&[0xC0, 0x01]);
    let mut driver = QueueDriver::with(vec![LinkEvent::Rx(RxFrame::new(wire))]);
    let outcome = poll_and_dispatch_one(&mut driver, &actions, &mut engine).await;
    assert!(
        matches!(outcome, DriverLoopOutcome::AdvancedFsm),
        "the InitAck of the node the dial named is admitted; got {outcome:?}"
    );
    assert_eq!(engine.get_current_state(), S::GotInitAck);
    assert!(
        sent_an_open(&recorder),
        "the handshake goes on to the OpenSyn"
    );
}
