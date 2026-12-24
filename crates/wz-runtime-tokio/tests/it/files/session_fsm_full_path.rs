// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R59 integration test — drives the generated `SessionFsmUnicastPolicy`
//! through every state on the outbound-initiator happy path and
//! asserts each onentry script reached the LinkDriver side via the
//! real codec encode path established in R57.
//!
//! State walk:
//!
//!   Init                   (initial; no onentry script)
//!     │ outbound.start
//!     ▼
//!   LinkOpening            (onentry: link_driver_open)
//!     │ link.opened
//!     ▼
//!   Opening.SentInitSyn    (onentry: send_init_syn)
//!     │ init_ack.received
//!     ▼
//!   Opening.GotInitAck     (onentry: send_open_syn)
//!     │ open_ack.received
//!     ▼
//!   Established            (onentry: enable_rx_tx_regions,
//!                                    record_established_at,
//!                                    start_lease_monitor,
//!                                    start_keepalive_worker;
//!                           onexit:  stop_keepalive_worker,
//!                                    stop_lease_monitor)
//!     │ session.close
//!     ▼
//!   Closing                (onentry: send_close_frame_with_reason)
//!     │ closing.timeout
//!     ▼
//!   Closed (final)         (onentry: release_link, free_pool_slots)
//!
//! Each event is raised as a holder of the session raises it
//! (`drive::step_session`): the step, then the link's open or close the
//! step asked for, carried out after it.
//!
//! The 5s `link.open_timeout` and 100ms `closing.timeout` delayed
//! sends scheduled inside LinkOpening / Closing onentry are NOT
//! advanced by `Engine::tick` in this test — the success path is
//! driven by external `link.opened` / `closing.timeout` events. The
//! tick-based time-mock harness is its own carry (Hal time
//! injection in `sce_rust_runtime` is documented at
//! `sce_rust_runtime::StdHal`).

// R311fr — the single test here asserts start_keepalive_worker == 1 at
// Established.onentry (full_path.rs:158); that action only exists when
// transport-keepalive is on. The whole file (driver + impl + imports)
// exists solely to support this test, so gate at file scope.
#![cfg(feature = "transport-keepalive")]

use std::sync::Arc;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};
use wz_runtime_tokio::session_glue::{new_session_actions, new_session_engine};
use wz_runtime_tokio::Reliability;
use wz_runtime_tokio_test_support::{fixture_session_init_params, LifecycleRecordingDriver};
use wz_session_core::drive::step_session;

#[test]
fn r59_engine_drives_full_outbound_initiator_happy_path() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let actions = new_session_actions(
        driver.clone(),
        fixture_session_init_params(),
        TokioTime::new(),
    )
    .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Init);

    // ─── outbound.start ─→ LinkOpening ──────────────────────────
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::OutboundStart,
        &mut wz_session_core::driver_loop::Unread,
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

    // ─── link.opened ─→ Opening.SentInitSyn ─────────────────────
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::LinkOpened,
        &mut wz_session_core::driver_loop::Unread,
    );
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

    // ─── init_ack.received ─→ Opening.GotInitAck ────────────────
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::InitAckReceived,
        &mut wz_session_core::driver_loop::Unread,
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

    // ─── open_ack.received ─→ Established ───────────────────────
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::OpenAckReceived,
        &mut wz_session_core::driver_loop::Unread,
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

    // ─── session.close ─→ Closing ───────────────────────────────
    // The transition runs the set_close_reason_generic action; the
    // exit from Established runs stop_keepalive_worker +
    // stop_lease_monitor; the Closing onentry runs
    // send_close_frame_with_reason.
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::SessionClose,
        &mut wz_session_core::driver_loop::Unread,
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
        let scope = if wz_session_core::close_reason::CLOSES_NAME_THE_LINK {
            0
        } else {
            0x20
        };
        assert_eq!(close_wire[0], scope | 0x03, "Close header byte");
        assert_eq!(close_wire[1], 0x00, "Close reason byte = Generic");
    }

    // ─── closing.timeout ─→ Closed (final) ──────────────────────
    step_session(
        &mut engine,
        SessionFsmUnicastEvent::ClosingTimeout,
        &mut wz_session_core::driver_loop::Unread,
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
