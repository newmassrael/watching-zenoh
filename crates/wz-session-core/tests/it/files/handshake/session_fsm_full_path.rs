// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A dialled session walked through every state of its life by the machine's events, and what
//! each state hands the link: its open and its close as intents carried out after the step, and
//! the handshake's messages and the Close as the sends themselves.

use std::sync::Arc;

use wz_session_core::close_reason::CLOSES_NAME_THE_LINK;
use wz_session_core::drive::step_session;
use wz_session_core::driver_loop::Unread;
use wz_session_core::reliability::Reliability;
use wz_session_core::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};

use super::world::{fixture_session_init_params, new_session, LifecycleRecordingDriver};

/// The machine's step records the link's open and does none of its I/O; the holder of the session
/// carries it out after the step, once.
#[test]
fn a_step_records_the_links_open_and_the_holder_carries_it_out() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let (actions, mut engine) = new_session(driver.clone(), fixture_session_init_params());

    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Init);
    let trace_pre = actions.trace_snapshot();
    assert_eq!(trace_pre.link_driver_open, 0);

    engine.process_event(SessionFsmUnicastEvent::OutboundStart);
    assert_eq!(
        driver.snapshot().opens,
        0,
        "the step records the open; the holder carries it out after it"
    );
    engine.policy().actions().carry_link_intents();

    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::LinkOpening,
        "Init + outbound.start must transition to LinkOpening"
    );

    let trace_post = actions.trace_snapshot();
    assert_eq!(
        trace_post.link_driver_open, 1,
        "LinkOpening.onentry script must dispatch link_driver_open exactly once"
    );

    let snap = driver.snapshot();
    assert_eq!(
        snap.opens, 1,
        "the trace's link_driver_open must propagate through to driver.open()"
    );
    assert_eq!(snap.closes, 0);
    assert!(snap.sends.is_empty());
}

/// The whole life of a dialled session, each event raised as a holder of the session raises it
/// (`drive::step_session`): the actions each state runs, the three messages the link is handed and
/// the bytes of the Close, and the link opened and closed once.
#[test]
fn a_dialled_session_walks_from_init_to_closed() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let (actions, mut engine) = new_session(driver.clone(), fixture_session_init_params());
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Init);

    step_session(
        &mut engine,
        SessionFsmUnicastEvent::OutboundStart,
        &mut Unread,
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::LinkOpening
    );
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.link_driver_open, 1);
        let snap = driver.snapshot();
        assert_eq!(snap.opens, 1, "driver.open after LinkOpening onentry");
    }

    step_session(&mut engine, SessionFsmUnicastEvent::LinkOpened, &mut Unread);
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::SentInitSyn
    );
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.send_init_syn, 1);
        let snap = driver.snapshot();
        assert_eq!(
            snap.sends.len(),
            1,
            "one send (INIT_SYN) after SentInitSyn onentry"
        );
        assert_eq!(snap.sends[0].1, Reliability::Reliable);
    }

    step_session(
        &mut engine,
        SessionFsmUnicastEvent::InitAckReceived,
        &mut Unread,
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::GotInitAck
    );
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.send_open_syn, 1);
        let snap = driver.snapshot();
        assert_eq!(
            snap.sends.len(),
            2,
            "two sends (INIT_SYN, OPEN_SYN) after GotInitAck onentry"
        );
    }

    step_session(
        &mut engine,
        SessionFsmUnicastEvent::OpenAckReceived,
        &mut Unread,
    );
    assert_eq!(
        engine.get_current_state(),
        SessionFsmUnicastState::Established
    );
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.enable_rx_tx_regions, 1);
        assert_eq!(t.start_lease_monitor, 1);
        assert_eq!(t.start_keepalive_worker, 1);
    }

    step_session(
        &mut engine,
        SessionFsmUnicastEvent::SessionClose,
        &mut Unread,
    );
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closing);
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.set_close_reason_count, 1);
        assert_eq!(t.stop_keepalive_worker, 1);
        assert_eq!(t.stop_lease_monitor, 1);
        assert_eq!(t.send_close_frame_with_reason, 1);
        let snap = driver.snapshot();
        assert_eq!(
            snap.sends.len(),
            3,
            "three sends (INIT_SYN, OPEN_SYN, CLOSE) after Closing onentry"
        );
        // The last send is the Close codec output (2 bytes: the header, whose
        // FLAG_T_CLOSE_S says the session and not the link alone, and the
        // reason).
        let close_wire = &snap.sends[2].0;
        assert_eq!(close_wire.len(), 2, "Close wire is 2 bytes");
        let scope = if CLOSES_NAME_THE_LINK { 0 } else { 0x20 };
        assert_eq!(close_wire[0], scope | 0x03, "Close header byte");
        assert_eq!(close_wire[1], 0x00, "Close reason byte = Generic");
    }

    step_session(
        &mut engine,
        SessionFsmUnicastEvent::ClosingTimeout,
        &mut Unread,
    );
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Closed);
    assert!(engine.is_in_final_state());
    {
        let t = actions.trace_snapshot();
        assert_eq!(t.release_link, 1);
        assert_eq!(t.free_pool_slots, 1);
        let snap = driver.snapshot();
        assert_eq!(snap.closes, 1, "driver.close after release_link");
    }
}
