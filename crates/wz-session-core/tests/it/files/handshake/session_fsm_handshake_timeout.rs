// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The timers of the handshake. Each is armed by the one state that waits for its message, and SCE
//! does not cancel a delayed `<send>` when that state is left (W3C SCXML 6.2), so the transition a
//! timer takes lives in the state that armed it: in that state it closes the session, and in the
//! next it is discarded.

use std::sync::Arc;

use wz_session_core::close_reason::CloseReason;
use wz_session_core::session_fsm_unicast::{
    SessionFsmUnicastEvent as E, SessionFsmUnicastState as S,
};

use super::world::{
    close_the_peer_reads, fixture_params_of_each_establishment_failure,
    fixture_session_init_params, new_session, LifecycleRecordingDriver, SessionLinkActions,
    TestEngine,
};

fn fresh_setup() -> (Arc<SessionLinkActions>, TestEngine) {
    new_session(
        Arc::new(LifecycleRecordingDriver::default()),
        fixture_session_init_params(),
    )
}

/// The reason byte of each Close `recorder` was handed.
fn closes_sent(recorder: &LifecycleRecordingDriver) -> Vec<u8> {
    recorder
        .snapshot()
        .sends
        .iter()
        .filter(|(bytes, _)| {
            bytes.first().map(|header| header & 0x1f) == Some(wz_codecs::wire_const::T_MID_CLOSE)
        })
        .map(|(bytes, _)| bytes[1])
        .collect()
}

/// Initiator activation through to SentInitSyn (the state that arms
/// `init_ack.timeout`): OutboundStart -> LinkOpening, LinkOpened -> Opening
/// (initial child SentInitSyn).
fn drive_to_sent_init_syn(engine: &mut TestEngine) {
    engine.process_event(E::OutboundStart);
    engine.process_event(E::LinkOpened);
    assert_eq!(engine.get_current_state(), S::SentInitSyn);
}

/// One step further: InitAck received moves the config to GotInitAck (the
/// state that arms `open_ack.timeout`). The `init_ack.timeout` armed back in
/// SentInitSyn is now stale.
fn drive_to_got_init_ack(engine: &mut TestEngine) {
    drive_to_sent_init_syn(engine);
    engine.process_event(E::InitAckReceived);
    assert_eq!(engine.get_current_state(), S::GotInitAck);
}

/// A peer that never answers the InitSyn ends the handshake as the generic close of its timeout.
#[test]
fn init_ack_timeout_in_sent_init_syn_drives_closing_generic() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let recorder = Arc::new(LifecycleRecordingDriver::default());
        let (actions, mut engine) = new_session(recorder.clone(), params);
        drive_to_sent_init_syn(&mut engine);

        engine.process_event(E::InitAckTimeout);

        assert_eq!(
            engine.get_current_state(),
            S::Closing,
            "init_ack.timeout in its arming state must drive SentInitSyn -> Closing"
        );
        let trace = actions.trace_snapshot();
        assert_eq!(
            actions.close_reason(),
            Some(CloseReason::Generic),
            "the timeout stages the reason an open tells its timeout by"
        );
        assert!(
            trace.set_close_reason_count >= 1,
            "set_close_reason_count must record the timeout close-reason action"
        );
        assert_eq!(
            trace.record_established_at, 0,
            "a handshake timeout must never have passed through Established"
        );
        assert_eq!(
            closes_sent(&recorder),
            Vec::from_iter(close_the_peer_reads(failure, CloseReason::Generic)),
            "{failure:?}: what the silent peer reads"
        );
    }
}

/// A peer that never answers the OpenSyn ends the handshake as the generic close of its timeout.
#[test]
fn open_ack_timeout_in_got_init_ack_drives_closing_generic() {
    for (failure, params) in fixture_params_of_each_establishment_failure() {
        let recorder = Arc::new(LifecycleRecordingDriver::default());
        let (actions, mut engine) = new_session(recorder.clone(), params);
        drive_to_got_init_ack(&mut engine);

        engine.process_event(E::OpenAckTimeout);

        assert_eq!(
            engine.get_current_state(),
            S::Closing,
            "open_ack.timeout in its arming state must drive GotInitAck -> Closing"
        );
        let trace = actions.trace_snapshot();
        assert_eq!(actions.close_reason(), Some(CloseReason::Generic));
        assert!(trace.set_close_reason_count >= 1);
        assert_eq!(trace.record_established_at, 0);
        assert_eq!(
            closes_sent(&recorder),
            Vec::from_iter(close_the_peer_reads(failure, CloseReason::Generic)),
            "{failure:?}: what the silent peer reads"
        );
    }
}

/// The InitAck's timer, armed while the session waited for it, comes due after the InitAck came:
/// it is discarded, and the OpenAck still establishes the session. Turned red by its transition
/// taken by the state the two waits lie in.
#[test]
fn stale_init_ack_timeout_in_got_init_ack_is_discarded() {
    let (actions, mut engine) = fresh_setup();
    drive_to_got_init_ack(&mut engine);

    // Deliver the stale timer.
    engine.process_event(E::InitAckTimeout);

    assert_eq!(
        engine.get_current_state(),
        S::GotInitAck,
        "a stale init_ack.timeout in GotInitAck must be discarded (no handler \
         in scope), leaving the session awaiting OpenAck"
    );
    let trace = actions.trace_snapshot();
    assert_eq!(
        trace.set_close_reason_count, 0,
        "the discarded stale timer must not run any close-reason action"
    );

    // The healthy session still completes on OpenAck.
    engine.process_event(E::OpenAckReceived);
    assert_eq!(
        engine.get_current_state(),
        S::Established,
        "OpenAck after a discarded stale init_ack.timeout must reach Established"
    );
    assert!(
        actions.trace_snapshot().record_established_at >= 1,
        "Established.onentry must run record_established_at"
    );
}

/// Accepting activation through to AwaitingInitSyn — the state whose onentry
/// arms `accepting.inactivity_timeout`: InboundStart -> Accepting
/// (initial child AwaitingInitSyn).
fn drive_to_awaiting_init_syn(engine: &mut TestEngine) {
    engine.process_event(E::InboundStart);
    assert_eq!(engine.get_current_state(), S::AwaitingInitSyn);
}

/// A peer that opens a link and sends no InitSyn is dropped with nothing written: no Close is spent
/// on a peer that may be spoofed (session-fsm 2.7), and no reason is staged, which tells this end
/// from the dialled handshake's timeout.
#[test]
fn accept_inactivity_timeout_in_awaiting_init_syn_drives_closed_silently() {
    let (actions, mut engine) = fresh_setup();
    drive_to_awaiting_init_syn(&mut engine);

    engine.process_event(E::AcceptingInactivityTimeout);

    assert!(
        engine.is_in_final_state(),
        "accepting.inactivity_timeout in AwaitingInitSyn must drive -> Closed (final)"
    );
    let trace = actions.trace_snapshot();
    assert_eq!(
        trace.set_close_reason_count, 0,
        "the accept timeout is a silent drop (target Closed, no Close frame); \
         no close-reason action runs"
    );
    assert_eq!(
        trace.record_established_at, 0,
        "a timed-out accept must never have passed through Established"
    );
}
