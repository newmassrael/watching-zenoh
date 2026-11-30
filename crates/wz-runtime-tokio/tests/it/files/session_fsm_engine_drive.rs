// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R55b integration test — drives the generated `SessionFsmUnicastPolicy`
//! through `sce_rust_runtime::Engine` and verifies that the emitted
//! `execute_script` sequence matches the action ordering R54 pinned
//! by hand. The R54 test exercises the script-name → native-fn
//! dispatch in isolation; R55b proves that the FSM, when driven by
//! a real Engine, emits those scripts in the expected order on the
//! outbound-initiator path.
//!
//! Scope ceiling. The test walks `Init → LinkOpening` (one
//! macrostep) and asserts the LinkOpening.onentry script
//! (`link_driver_open()`) ran. Driving further along the handshake
//! requires either external events the test would synthesise
//! (`link.opened`, `init_ack.received`, `open_ack.received`) or the
//! cooperative scheduler's `tick()` to fire delayed `<send>`
//! events (the 5s `link.open_timeout` from LinkOpening.onentry).
//! Both paths broaden the test's responsibility beyond the R55b
//! audit — they are the R55c carry for the codec-encoded wire-bytes
//! round.

use std::sync::Arc;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_fsm_unicast::{SessionFsmUnicastEvent, SessionFsmUnicastState};
use wz_runtime_tokio::session_glue::{new_session_actions, new_session_engine};
use wz_runtime_tokio_test_support::{fixture_session_init_params, LifecycleRecordingDriver};

#[test]
fn r55b_engine_drives_link_opening_onentry_script() {
    let driver = Arc::new(LifecycleRecordingDriver::default());
    let actions = new_session_actions(
        driver.clone(),
        fixture_session_init_params(),
        TokioTime::new(),
    )
    .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});

    // SCXML <scxml initial="Init"> places the engine at Init after
    // initialize(); no script actions run on Init's onentry (there
    // are none in the SCXML). Confirm the starting state before
    // driving.
    assert_eq!(engine.get_current_state(), SessionFsmUnicastState::Init);
    let trace_pre = actions.trace_snapshot();
    assert_eq!(trace_pre.link_driver_open, 0);

    // Drive Init -> LinkOpening with the outbound.start external event.
    // process_event is raise_external + step(); the step()'s
    // macrostep runs the LinkOpening.onentry actions including the
    // <script>link_driver_open()</script> call site, which records the
    // open as an intent of the step and does no I/O itself.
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
    // The 5s link.open_timeout delayed send is scheduled on the
    // engine's internal scheduler; this test does not tick() time
    // forward so the timeout does not fire and no further actions
    // run.
    assert_eq!(snap.closes, 0);
    assert!(snap.sends.is_empty());
}
