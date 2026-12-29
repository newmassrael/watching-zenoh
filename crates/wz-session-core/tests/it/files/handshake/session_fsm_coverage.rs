// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Each transition of the unicast session machine beside the dialled handshake: the accepting
//! path, the timeouts and the framing errors of the handshake, and what ends an established
//! session, each with the actions its states run.

use std::sync::Arc;

use wz_session_core::close_reason::{CloseReason, LEASE_EXPIRY_CLOSES};
use wz_session_core::session_actions::{SessionActionsBinding, SESSION_HOST_REALIZATION};
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastActions, SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};

use super::world::{
    drive_to_established, fixture_session_init_params, new_session, LifecycleRecordingDriver,
    SessionLinkActions, SetClock, TestEngine, TestRuntime,
};

/// A session that has read nothing, at `Init`.
fn fresh_engine() -> (Arc<SessionLinkActions>, TestEngine) {
    new_session(
        Arc::new(LifecycleRecordingDriver::default()),
        fixture_session_init_params(),
    )
}

/// A session that accepts goes from its InitSyn to its InitAck and, on the OpenSyn, answers and
/// starts the duties of an established session in the one step.
#[test]
fn an_accepting_session_answers_and_starts_its_duties() {
    let (actions, mut engine) = fresh_engine();
    assert_eq!(engine.get_current_state(), S::Init);

    engine.process_event(E::InboundStart);
    assert_eq!(engine.get_current_state(), S::AwaitingInitSyn);

    // What the acceptor admits is judged before the machine is told
    // (`session_fsm_accepting_path`), so its events alone walk it here.
    engine.process_event(E::InitSynReceived);
    assert_eq!(engine.get_current_state(), S::SentInitAck);
    let t = actions.trace_snapshot();
    assert_eq!(t.send_init_ack_with_cookie, 1);

    engine.process_event(E::OpenSynReceived);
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

/// A link that does not open in its time closes the session as generic, with a Close.
#[test]
fn a_link_that_opens_too_late_closes_the_session() {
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

/// A link lost before it opened ends the session at once: no Close and no reason.
#[test]
fn a_link_lost_while_it_opens_ends_the_session_quiet() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkLost);
    assert_eq!(engine.get_current_state(), S::Closed);
    assert!(engine.is_in_final_state());
    let t = actions.trace_snapshot();
    assert_eq!(t.release_link, 1);
    assert_eq!(t.free_pool_slots, 1);
    assert_eq!(t.send_close_frame_with_reason, 0);
    assert_eq!(t.set_close_reason_count, 0);
    assert_eq!(actions.close_reason(), None, "no close reason was staged");
}

/// An InitAck that does not come in its time closes the session, with a Close.
#[test]
fn an_init_ack_too_late_closes_the_session() {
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

/// Bytes that are no message, while the session dials, close it as invalid.
#[test]
fn a_framing_error_in_the_dialled_handshake_closes_as_invalid() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

/// An answer of this node's own id, while the session dials, closes it as a link to itself.
#[test]
fn an_answer_of_this_node_itself_closes_the_dialled_handshake_as_that() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::AdmissionToSelf);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::ConnectionToSelf));
}

/// An OpenAck that does not come in its time closes the session.
#[test]
fn an_open_ack_too_late_closes_the_session() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    engine.process_event(E::InitAckReceived);
    assert_eq!(engine.get_current_state(), S::GotInitAck);

    engine.process_event(E::OpenAckTimeout);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Generic));
}

/// An established session whose link is lost ends with no Close; one whose loss the host tells as
/// owed a Close (`link.failing`) writes it, as expired, where the session core writes that Close
/// (`lease-expiry-close`), and ends at once elsewhere. Both stop its two duties.
#[test]
fn an_established_session_that_loses_its_link_ends_as_its_loss_is_told() {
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

/// Bytes that are no message close an established session as invalid.
#[test]
fn a_framing_error_closes_an_established_session_as_invalid() {
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

/// A peer that does not take a blocking message ends the session at once: zenoh 1.10.2 deletes the
/// transport it could not push to and enqueues no Close.
#[test]
fn a_peer_that_takes_nothing_ends_the_session_quiet() {
    let (actions, mut engine) = fresh_engine();
    drive_to_established(&mut engine);
    engine.process_event(E::TxCongestionExhaust);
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

/// A peer's Close ends the session at once: nothing is answered.
#[test]
fn a_peers_close_ends_the_session_quiet() {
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

/// Bytes that are no message, while the session accepts, close it as invalid.
#[test]
fn a_framing_error_in_the_accepted_handshake_closes_as_invalid() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::InboundStart);
    engine.process_event(E::InitSynReceived);
    engine.process_event(E::FramingError);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::Invalid));
}

/// A dial of this node's own id, while the session accepts, closes it as a link to itself.
#[test]
fn a_dial_of_this_node_itself_closes_the_accepted_handshake_as_that() {
    let (actions, mut engine) = fresh_engine();
    engine.process_event(E::InboundStart);
    engine.process_event(E::AdmissionToSelf);
    assert_eq!(engine.get_current_state(), S::Closing);
    assert_eq!(actions.close_reason(), Some(CloseReason::ConnectionToSelf));
}

/// The binding states the realization of its build, and the machine is built over it either way.
#[test]
fn the_binding_declares_the_realization_of_its_build() {
    assert_eq!(
        <SessionActionsBinding<TestRuntime, SetClock> as SessionFsmUnicastActions>::REALIZATION,
        SESSION_HOST_REALIZATION,
        "the binding's realization is the build's"
    );
    let (_actions, engine) = fresh_engine();
    assert_eq!(engine.get_current_state(), S::Init);
}
