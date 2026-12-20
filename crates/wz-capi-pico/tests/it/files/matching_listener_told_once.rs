// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A publisher's matching listener declared once the publisher already matches, through the
//! exported `z_*` symbols, between two peers: the listening one publishes, the dialling one
//! subscribes. The listener is told so once, as it is declared, and nothing after it says the
//! same again.
//!
//! The sessions are sessions of the simulated world (`crate::world`) over streams of the
//! program's transport (`crate::streams`): every wait is a count of turns, so the outcome is the
//! same on every host.
//!
//! What a listener's release waits for while its callback runs on the read task is
//! `model_sessions.rs`'s, under the model checker.

// The sessions are driven by the program on its own time over the program's transport.
#![cfg(feature = "link-tcp")]
#![cfg(all(
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

use std::ffi::{c_void, CStr};
use std::sync::{Arc, Mutex};

use wz_capi_pico::matching::{
    z_closure_matching_status, z_closure_matching_status_move, z_matching_listener_move,
    z_matching_status_t, z_owned_closure_matching_status_t, z_owned_matching_listener_t,
    z_publisher_declare_matching_listener, z_publisher_get_matching_status,
    z_undeclare_matching_listener,
};
use wz_capi_pico::{
    z_closure_sample, z_closure_sample_move, z_config_default, z_declare_publisher,
    z_declare_subscriber, z_loaned_sample_t, z_owned_config_t, z_owned_publisher_t,
    z_owned_session_t, z_owned_subscriber_t, z_publisher_drop, z_publisher_loan, z_publisher_move,
    z_session_loan, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, Z_OK,
};

use crate::streams::Streams;
use crate::world::World;

/// The key the publisher publishes on and the key the subscriber that matches it subscribes to.
const PUBLISHED: &CStr = c"told/matching/val";
const SUBSCRIBED: &CStr = c"told/matching/**";

unsafe extern "C" fn on_status_logged(status: *const z_matching_status_t, ctx: *mut c_void) {
    let seen = &*(ctx as *const Mutex<Vec<bool>>);
    seen.lock().unwrap().push((*status).matching);
}

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {}

/// A config at its defaults.
unsafe fn config() -> z_owned_config_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    cfg
}

unsafe fn publisher(session: &z_owned_session_t) -> z_owned_publisher_t {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, PUBLISHED.as_ptr()), Z_OK);
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(&ke),
            std::ptr::null(),
        ),
        Z_OK
    );
    publisher
}

unsafe fn subscriber(session: &z_owned_session_t) -> z_owned_subscriber_t {
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, SUBSCRIBED.as_ptr()), Z_OK);
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    subscriber
}

unsafe fn matching_now(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    assert_eq!(
        z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
        Z_OK
    );
    status.matching
}

/// A listener declared on a publisher that already matches is told `true`, once: the match is
/// reported as the listener registers, and nothing after it says the same again.
#[test]
fn a_listener_declared_on_a_match_is_told_once() {
    let _program = crate::programs::admit();
    let world = World::new();
    let streams = Streams::new();
    let seen: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    // SAFETY: every handle is made here and let go of once; `seen` outlives the listener, whose
    // closure has no drop of its own to run.
    unsafe {
        let listener = streams.open_listening(&world, &mut config());
        let dialler = streams.open_dialling(&world, &mut config());
        let mut publisher = publisher(&listener);
        let mut subscriber = subscriber(&dialler);
        world.until("the publisher to match the peer's subscriber", || {
            matching_now(&publisher)
        });

        let mut closure: z_owned_closure_matching_status_t = std::mem::zeroed();
        assert_eq!(
            z_closure_matching_status(
                &mut closure,
                Some(on_status_logged),
                None,
                Arc::as_ptr(&seen) as *mut c_void,
            ),
            Z_OK
        );
        let mut handle: z_owned_matching_listener_t = std::mem::zeroed();
        assert_eq!(
            z_publisher_declare_matching_listener(
                z_publisher_loan(&publisher),
                &mut handle,
                z_closure_matching_status_move(&mut closure),
            ),
            Z_OK
        );
        world.until("the listener to be told it matches", || {
            !seen.lock().unwrap().is_empty()
        });
        // Half a second of the program's time in which a second report would arrive.
        world.for_ms(500);
        assert_eq!(*seen.lock().unwrap(), [true], "told once, and true");

        z_undeclare_matching_listener(z_matching_listener_move(&mut handle));
        z_undeclare_subscriber(z_subscriber_move(&mut subscriber));
        z_publisher_drop(z_publisher_move(&mut publisher));
        world.close(dialler);
        world.close(listener);
    }
}
