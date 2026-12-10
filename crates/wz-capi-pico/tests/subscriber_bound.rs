// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! An unmodified zenoh-pico program's subscribers, declared through the exported symbols as a C
//! program declares them, on a session whose config states no limit: a second subscriber is
//! accepted, and so is every one up to the build's bound of subscriptions, whichever moment the
//! session's tables take their memory at (the open, or each table's first row where the build is
//! the zenoh-pico preset's, `tables-on-use`); the one past the bound is refused with zenoh-pico's
//! code for an entity it has no room for, `_Z_ERR_SYSTEM_OUT_OF_MEMORY`. A build whose heap leaves
//! the count unbounded declares as many as zenoh-pico's own client test does on one session
//! (`vendor/zenoh-pico/tests/z_client_test.c` @ `#define SET 100`) and has no refusal to read.
//!
//! It runs in a process of its own: it fills its session's table to the bound, and a build with
//! the object pools holds the process's handles in them, which a neighbour's sessions would share.

#![cfg(feature = "link-tcp")]
use std::ffi::{c_void, CString};

use wz_capi_pico::result::{ZResult, Z_ERR_SYSTEM_OUT_OF_MEMORY};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_subscriber, z_loaned_sample_t, z_open, z_owned_config_t,
    z_owned_session_t, z_owned_subscriber_t, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_subscriber_move, z_undeclare_subscriber, z_view_keyexpr_from_str,
    z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert, Z_CONFIG_LISTEN_KEY, Z_OK,
};
use wz_host_test_support::free_port;
use wz_session_core::limits::SessionLimits;

/// The subscribers a build with no bound of its own is asked to hold.
const UNBOUNDED_ASK: usize = 100;

/// The C subscriber callback: nothing is published here, so it is never called.
unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _ctx: *mut c_void) {}

/// Declare a subscriber of `key` on `session`, answering the door's code and, on `Z_OK`, the
/// handle.
unsafe fn declare(session: &z_owned_session_t, key: &str) -> (ZResult, z_owned_subscriber_t) {
    let text = CString::new(key).expect("a key has no NUL");
    let mut view: z_view_keyexpr_t = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_view_keyexpr_from_str(&mut view, text.as_ptr()) },
        Z_OK
    );
    let mut closure = unsafe { std::mem::zeroed() };
    assert_eq!(
        unsafe { z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()) },
        Z_OK
    );
    let mut subscriber: z_owned_subscriber_t = unsafe { std::mem::zeroed() };
    let rc = unsafe {
        z_declare_subscriber(
            z_session_loan(session),
            &mut subscriber,
            z_view_keyexpr_loan(&view),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        )
    };
    (rc, subscriber)
}

#[test]
fn a_session_that_states_nothing_holds_its_builds_bound_of_subscribers() {
    let bound = SessionLimits::BUILD.max_subscriptions().most();
    let asked = bound.unwrap_or(UNBOUNDED_ASK);
    assert!(
        asked >= 2,
        "the build holds a second subscriber, as an unmodified pico program declares one"
    );
    let locator = CString::new(format!("tcp/127.0.0.1:{}", free_port())).expect("no NUL");
    // SAFETY (every unsafe call below): the handles are this test's, made and used on this thread,
    // and each call is handed what the C API asks of it.
    unsafe {
        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        assert_eq!(
            zp_config_insert(
                z_config_loan_mut(&mut cfg),
                Z_CONFIG_LISTEN_KEY,
                locator.as_ptr()
            ),
            Z_OK
        );
        let mut session: z_owned_session_t = std::mem::zeroed();
        assert_eq!(
            z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
            Z_OK
        );
        let mut held = Vec::with_capacity(asked);
        for n in 0..asked {
            let (rc, subscriber) = declare(&session, &format!("demo/bound/{n}"));
            assert_eq!(rc, Z_OK, "subscriber {} of {asked} is refused", n + 1);
            held.push(subscriber);
        }
        if bound.is_some() {
            let (rc, _) = declare(&session, "demo/bound/past");
            assert_eq!(
                rc, Z_ERR_SYSTEM_OUT_OF_MEMORY,
                "the subscriber past the build's bound is refused with pico's code"
            );
        }
        for mut subscriber in held {
            assert_eq!(
                z_undeclare_subscriber(z_subscriber_move(&mut subscriber)),
                Z_OK
            );
        }
        // CONTROL: a place the undeclared ones gave back is taken again.
        let (rc, mut again) = declare(&session, "demo/bound/again");
        assert_eq!(rc, Z_OK, "an undeclared subscriber's place is taken again");
        assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut again)), Z_OK);
        z_close(z_session_loan_mut(&mut session), std::ptr::null());
        z_session_drop(z_session_move(&mut session));
    }
}
