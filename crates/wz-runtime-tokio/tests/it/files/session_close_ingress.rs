// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A close asked of a session from outside reaches the drive loop that runs it. How the verbs
//! become that request, and what the session does with it, is `wz-session-core`'s
//! `files::handshake::lifecycle_push_verbs`.

#![cfg(feature = "session-close-ingress")]

use std::sync::Arc;
use std::time::Duration;

use wz_runtime_tokio::runtime_impl::TokioTime;
use wz_runtime_tokio::session_glue::{
    drive_session_until_terminal, new_session_actions, new_session_engine,
};
use wz_runtime_tokio_test_support::{
    drive_to_established, fixture_session_init_params, NoopOutboundDriver,
};
use wz_session_core::session_timeouts::SessionTimeouts;

/// A link that never delivers anything: the loop driving it parks until a
/// deadline, or until something wakes it.
struct SilentLink;

impl wz_runtime_tokio::LinkDriver for SilentLink {
    async fn open(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn send(
        &mut self,
        _frame: &wz_runtime_tokio::TxFrame<'_>,
        _reliability: wz_runtime_tokio::Reliability,
    ) -> std::io::Result<()> {
        Ok(())
    }
    async fn close(&mut self) -> std::io::Result<()> {
        Ok(())
    }
    async fn poll_event(&mut self) -> wz_runtime_tokio::LinkEvent {
        std::future::pending().await
    }
}

/// The close request reaches a RUNNING drive loop.
///
/// The tests of the verbs stand in for the loop by calling
/// `check_requested_close` themselves, so a loop that never calls it would
/// stage a close and never raise it with all of them green. Here the
/// real `drive_session_until_terminal` runs an Established session over a link
/// that delivers nothing, so the loop is PARKED: its next wake is the
/// keepalive deadline, a quarter of the 10 s lease away. The request is made
/// from outside, the way the ingress makes it, and the Close frame must leave
/// with no deadline come due: the loop is woken by the request and raises it.
///
/// The runtime has one thread and its clock is paused (`start_paused`), so the
/// clock moves only once every task is idle: a sleep of the test returns once the
/// loop has parked, and the yields after the request move no clock at all, so
/// nothing but the request can bring the loop round to send the frame.
#[tokio::test(start_paused = true)]
async fn a_close_request_reaches_a_running_drive_loop() {
    /// How many turns the test gives the woken loop to send the frame: a guard
    /// on a count, never on a clock.
    const WAKE_TURNS: usize = 64;

    let actions = new_session_actions(
        Arc::new(NoopOutboundDriver::default()),
        fixture_session_init_params(),
        TokioTime::new(),
    )
    .expect("the heap has room");
    let mut engine = new_session_engine(&actions);
    engine.initialize().unwrap_or_else(|never| match never {});
    drive_to_established(&mut engine);
    let loop_actions = actions.clone();
    let session = tokio::spawn(async move {
        let mut link = SilentLink;
        let clock = TokioTime::new();
        drive_session_until_terminal(
            &mut link,
            &loop_actions,
            &mut engine,
            None,
            &clock,
            &SessionTimeouts::spec_defaults(),
            |_| {},
        )
        .await
    });

    // Returns only once every task is idle: the loop has parked.
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert_eq!(
        actions.trace_snapshot().send_close_frame_with_reason,
        0,
        "nothing has asked the session to close yet"
    );

    actions.request_close();
    for _ in 0..WAKE_TURNS {
        if actions.trace_snapshot().send_close_frame_with_reason > 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    let sent = actions.trace_snapshot().send_close_frame_with_reason;
    session.abort();
    assert!(
        sent > 0,
        "the running loop did not raise the close request: it was staged and \
         never reached the session"
    );
}
