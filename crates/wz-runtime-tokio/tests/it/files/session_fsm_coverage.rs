// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
// R61 strict-audit coverage pass. Walks every transition edge in
// `sources/session/session_fsm_unicast.scxml` that R59's happy-path
// test did not exercise:
//
//   1. Listener path (Accepting branch):
//        Init -> inbound.start -> AwaitingInitSyn
//        AwaitingInitSyn -> init_syn.received -> SentInitAck
//        SentInitAck -> open_syn.received / send_open_ack -> Established
//
//   2. Failure / timeout paths (all converge on Closing or Closed):
//        LinkOpening -> link.open_timeout -> Closing (reason=Generic)
//        LinkOpening -> link.lost -> Closed (direct)
//        Opening -> init_ack.timeout -> Closing (reason=Generic)
//        Opening -> open_ack.timeout -> Closing (reason=Generic)
//        Opening -> framing.error -> Closing (reason=Invalid)
//        Established -> link.failing -> Closing (reason=Expired) where the
//          session core tells the peer (`lease-expiry-close`), Closed elsewhere
//        Established -> framing.error -> Closing (reason=Invalid)
//        Established -> tx.congestion.exhaust -> Closed (no Close frame)
//        Established -> peer.close -> Closed (direct)
//        Accepting -> framing.error -> Closing (reason=Invalid)
//
// R80 — each transition edge is now a separate `#[test]` fn (was a
// single mega-test fn pre-R80 because of the R71b cross-test race
// carry on the process-global `INSTALLED` OnceLock + Lua singleton).
// SCE upstream's per-instance ScriptEngine DI (vendor pin bump
// 085268d1 in R79) eliminated the shared state, so each `#[test]`
// now owns an independent `LuaEngine` via
// `install_session_actions_for_test` and cargo's thread-parallel
// runner can execute them concurrently without collision.

use std::sync::Arc;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastMachine, SessionFsmUnicastState as S,
};
use wz_runtime_tokio::session_glue::{
    new_session_actions, new_session_engine, BoxedLinkDriver, CloseReason, SessionActionsBinding,
    SessionLinkActions,
};
use wz_runtime_tokio_test_support::{fixture_session_init_params, LifecycleRecordingDriver};

/// Build a driver + actions + Engine triple for one scenario. Each
/// call yields an independent `LuaEngine` (R79 per-instance DI), so
/// concurrent test scenarios cannot contend on shared state.
fn fresh_engine() -> (
    Arc<SessionLinkActions>,
    SessionFsmUnicastMachine<SessionActionsBinding>,
) {
    let driver: Arc<dyn BoxedLinkDriver + Send + Sync> =
        Arc::new(LifecycleRecordingDriver::default());
    let actions = new_session_actions(driver, fixture_session_init_params(), TokioTime::new())
        .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    (actions, engine)
}

fn drive_to_established(engine: &mut SessionFsmUnicastMachine<SessionActionsBinding>) {
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::InitAckReceived);
    engine.process_event(E::OpenAckReceived);
    assert_eq!(engine.get_current_state(), S::Established);
}

// ── 1. Listener path: Init → AwaitingInitSyn → SentInitAck
//                     → Established
// R311fr — asserts start_keepalive_worker == 1 at Established.onentry;
// that action only exists when transport-keepalive is on.
#[cfg(feature = "transport-keepalive")]
#[test]
fn r61_listener_path_inbound_to_established() {
    let (actions, mut engine) = fresh_engine();
    assert_eq!(engine.get_current_state(), S::Init);

    engine.process_event(E::InboundStart);
    assert_eq!(engine.get_current_state(), S::AwaitingInitSyn);

    // R311il — the accept-side admission guards (cookie_valid /
    // half_open_cap / accept_rate) moved out of the FSM `cond=` into the
    // host dispatcher (`poll_and_dispatch_one` pre-classify), so the
    // engine-free `OpenSynReceived` transition is unconditional and this
    // raw-event-injection FSM-shape test no longer seeds the cookie slots.
    // The dynamic cookie HMAC verification is exercised end-to-end (real
    // wire bytes through the dispatcher) in `session_fsm_accepting_path`.
    engine.process_event(E::InitSynReceived);
    assert_eq!(engine.get_current_state(), S::SentInitAck);
    let t = actions.trace_snapshot();
    assert_eq!(t.send_init_ack_with_cookie, 1);

    engine.process_event(E::OpenSynReceived);
    // The OpenSyn's own transition sends the OpenAck and enters
    // Established in one process_event.
    assert_eq!(engine.get_current_state(), S::Established);
    let t = actions.trace_snapshot();
    assert_eq!(t.send_open_ack, 1);
    assert_eq!(t.enable_rx_tx_regions, 1);
    assert_eq!(t.start_lease_monitor, 1);
    assert_eq!(t.start_keepalive_worker, 1);
    // What the two starts do, beside the counts that record they ran.
    assert!(actions.link.lease_armed());
    assert!(actions.link.keepalive_armed());
}

// ── 2. LinkOpening -> link.open_timeout -> Closing (Generic)
#[test]
fn r61_link_opening_open_timeout_to_closing_generic() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    assert_eq!(engine.get_current_state(), S::LinkOpening);

    engine.process_event(E::LinkOpenTimeout);
    assert_eq!(engine.get_current_state(), S::Closing);
    let t = actions.trace_snapshot();
    assert_eq!(t.set_close_reason_count, 1);
    assert_eq!(actions.close_reason(), Some(CloseReason::Generic));
    assert_eq!(t.send_close_frame_with_reason, 1);
}

// ── 3. LinkOpening -> link.lost -> Closed (direct)
#[test]
fn r61_link_opening_link_lost_to_closed_direct() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkLost);
    assert_eq!(engine.get_current_state(), S::Closed);
    assert!(engine.is_in_final_state());
    let t = actions.trace_snapshot();
    assert_eq!(t.release_link, 1);
    assert_eq!(t.free_pool_slots, 1);
    // link.lost bypasses Closing: no CLOSE frame, no
    // set_close_reason call.
    assert_eq!(t.send_close_frame_with_reason, 0);
    assert_eq!(t.set_close_reason_count, 0);
    assert_eq!(actions.close_reason(), None, "no close reason was staged");
}

// ── 4. Opening (SentInitSyn) -> init_ack.timeout -> Closing
#[test]
fn r61_opening_init_ack_timeout_to_closing() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    assert_eq!(engine.get_current_state(), S::SentInitSyn);

    engine.process_event(E::InitAckTimeout);
    assert_eq!(engine.get_current_state(), S::Closing);
    let t = actions.trace_snapshot();
    assert_eq!(actions.close_reason(), Some(CloseReason::Generic));
    assert_eq!(t.send_close_frame_with_reason, 1);
}

// ── 5. Opening -> framing.error -> Closing (Invalid)
#[test]
fn r61_opening_framing_error_to_closing_invalid() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

// ── 6. Opening (GotInitAck) -> open_ack.timeout -> Closing
#[test]
fn r61_opening_open_ack_timeout_to_closing() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::InitAckReceived);
    assert_eq!(engine.get_current_state(), S::GotInitAck);

    engine.process_event(E::OpenAckTimeout);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Generic));
}

// ── 7. Established -> link.lost -> Closed with no Close, the end of a lease
// owed none, as zenoh's receive task ends the link; Established -> link.failing, the loss the
// host tells where the session's loss-close policy owes the peer a Close,
// -> Closing (Expired) where the session core writes that Close
// (`lease-expiry-close`, zenoh-pico's lease task), -> Closed elsewhere.
// R311fr — asserts stop_keepalive_worker == 1 at Established.onexit;
// that action only exists when transport-keepalive is on.
#[cfg(feature = "transport-keepalive")]
#[test]
fn r61_established_lease_expired_to_closing_expired() {
    use wz_session_core::close_reason::LEASE_EXPIRY_CLOSES;
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::LinkLost);
    assert!(
        engine.is_in_final_state(),
        "an expiry owed no Close ends at once"
    );
    assert_eq!(actions.close_reason(), None);
    assert_eq!(actions.trace_snapshot().send_close_frame_with_reason, 0);
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::LinkFailing);
    let t = actions.trace_snapshot();
    if LEASE_EXPIRY_CLOSES {
        assert_eq!(engine.get_current_state(), S::Closing);
        assert_eq!(actions.close_reason(), Some(CloseReason::Expired));
        assert_eq!(t.send_close_frame_with_reason, 1);
    } else {
        assert!(engine.is_in_final_state());
        assert_eq!(actions.close_reason(), None);
        assert_eq!(t.send_close_frame_with_reason, 0);
    }
    // Established.onexit ran, and stopped both duties.
    assert_eq!(t.stop_keepalive_worker, 1);
    assert_eq!(t.stop_lease_monitor, 1);
    assert!(!actions.link.keepalive_armed());
    assert!(!actions.link.lease_armed());
}

// ── 8. Established -> framing.error -> Closing (Invalid)
#[test]
fn r61_established_framing_error_to_closing_invalid() {
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

// ── 9. Established -> tx.congestion.exhaust -> Closed (skips Closing)
#[test]
fn r61_established_tx_congestion_exhaust_to_closed_direct() {
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::TxCongestionExhaust);
    // zenoh 1.10.2 deletes a transport it could not push a blocking message to, and
    // enqueues no Close frame: the session skips Closing, as it does on a peer's close.
    assert_eq!(engine.get_current_state(), S::Closed);
    let t = actions.trace_snapshot();
    assert_eq!(t.release_link, 1);
    assert_eq!(t.send_close_frame_with_reason, 0);
    assert_eq!(
        actions.close_reason(),
        None,
        "an unresponsive peer is not told a reason"
    );
}

// ── 10. Established -> peer.close -> Closed (skips Closing)
#[test]
fn r61_established_peer_close_to_closed_direct() {
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::PeerClose);
    assert_eq!(engine.get_current_state(), S::Closed);
    let t = actions.trace_snapshot();
    assert_eq!(t.release_link, 1);
    assert_eq!(t.send_close_frame_with_reason, 0);
    assert_eq!(
        actions.close_reason(),
        None,
        "a peer close stages no reason"
    );
}

// ── 11. Accepting -> framing.error -> Closing (Invalid)
#[test]
fn r61_accepting_framing_error_to_closing_invalid() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::InboundStart);
    engine.process_event(E::InitSynReceived);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

// ── The binding states, in its own type, the realization its build has, and
//    the engine factory builds the machine over it either way.
#[test]
fn the_binding_declares_the_realization_of_its_build() {
    use wz_runtime_tokio::session_fsm_unicast::SessionFsmUnicastActions;
    use wz_session_core::session_actions::SESSION_HOST_REALIZATION;

    assert_eq!(
        <SessionActionsBinding as SessionFsmUnicastActions>::REALIZATION,
        SESSION_HOST_REALIZATION,
        "the binding's REALIZATION is the build's, not a word of its own"
    );
    let (_actions, engine) = fresh_engine();
    assert_eq!(engine.get_current_state(), S::Init);
}
