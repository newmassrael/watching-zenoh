// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//
//! A pico session on the tokio engine holds the keys it declares to the outbound key gate its
//! `outbound-key-canon` policy states, at its doors and at its faces alike: a listener's
//! publishers, one on a key a subscriber of `**/c/*` matches and one on a key nothing else does,
//! read through their live matching verdict whether a dialling session's subscriber declaration
//! reached the listener.
//!
//! With the policy off, zenoh-pico's behaviour and the default, the door takes a key a zenoh-pico
//! peer's canonizer aborts on and the session's face sends its declaration as it is held, so the
//! listener's publisher matches it. With the policy on, the door refuses it with `Z_ERR_INVALID`
//! before anything is declared, and nothing of it reaches the listener while a declaration made
//! after it does.

#![cfg(all(
    feature = "engine-tokio",
    feature = "peer",
    feature = "config-policy",
    feature = "outbound-key-canon"
))]

use std::ffi::{c_void, CStr, CString};
use std::time::{Duration, Instant};

use wz_capi_pico::config_limits::ZEXT_CONFIG_LIMITS_KEY;
use wz_capi_pico::config_policy::zext_config_policy;
use wz_capi_pico::matching::{z_matching_status_t, z_publisher_get_matching_status};
use wz_capi_pico::{
    z_close, z_closure_sample, z_closure_sample_move, z_config_default, z_config_loan_mut,
    z_config_move, z_declare_publisher, z_declare_subscriber, z_loaned_sample_t, z_open,
    z_owned_config_t, z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t,
    z_publisher_loan, z_publisher_move, z_session_drop, z_session_loan, z_session_loan_mut,
    z_session_move, z_subscriber_move, z_undeclare_publisher, z_undeclare_subscriber,
    z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t, zp_config_insert,
    Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY, Z_ERR_INVALID, Z_OK,
};
use wz_runtime_tokio_test_support::free_port;

/// How long a barrier waits before the property is read as unmet.
const BARRIER: Duration = Duration::from_secs(10);

/// The key a zenoh-pico peer's canonizer aborts on, in canon form.
const ABORTING: &CStr = c"**/c/*";
/// A key [`ABORTING`] matches.
const MATCHED: &CStr = c"x/c/z";
/// The CONTROL's key, which [`ABORTING`] does not match.
const CONTROL: &CStr = c"ctl/k";

unsafe extern "C" fn on_sample(_sample: *const z_loaned_sample_t, _context: *mut c_void) {}

/// A session that dials or listens on `port` (`key`), under `outbound-key-canon = value`.
unsafe fn open(port: u16, key: u8, value: &CStr) -> z_owned_session_t {
    let endpoint = CString::new(format!("tcp/127.0.0.1:{port}")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    assert_eq!(
        zp_config_insert(z_config_loan_mut(&mut cfg), key, endpoint.as_ptr()),
        Z_OK
    );
    // The listener holds two publishers, the dialler two subscribers.
    assert_eq!(
        zp_config_insert(
            z_config_loan_mut(&mut cfg),
            ZEXT_CONFIG_LIMITS_KEY,
            c"MAX_PUBLISHERS=2,MAX_SUBSCRIPTIONS=2".as_ptr()
        ),
        Z_OK
    );
    assert_eq!(
        zext_config_policy(
            z_config_loan_mut(&mut cfg),
            c"outbound-key-canon".as_ptr(),
            value.as_ptr()
        ),
        Z_OK,
        "the build has the gate, so its domain holds {value:?}"
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(&mut session, z_config_move(&mut cfg), std::ptr::null()),
        Z_OK
    );
    session
}

unsafe fn close(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

unsafe fn publisher(session: &z_owned_session_t, key: &CStr) -> z_owned_publisher_t {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut publisher: z_owned_publisher_t = std::mem::zeroed();
    assert_eq!(
        z_declare_publisher(
            z_session_loan(session),
            &mut publisher,
            z_view_keyexpr_loan(&view),
            std::ptr::null(),
        ),
        Z_OK
    );
    publisher
}

/// A subscriber of `key`, made through the checked view, and what the door answered.
unsafe fn subscribe(
    session: &z_owned_session_t,
    key: &CStr,
) -> (wz_capi_pico::ZResult, z_owned_subscriber_t) {
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, key.as_ptr()), Z_OK);
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(&mut closure, Some(on_sample), None, std::ptr::null_mut()),
        Z_OK
    );
    let mut subscriber: z_owned_subscriber_t = std::mem::zeroed();
    let code = z_declare_subscriber(
        z_session_loan(session),
        &mut subscriber,
        z_view_keyexpr_loan(&view),
        z_closure_sample_move(&mut closure),
        std::ptr::null(),
    );
    (code, subscriber)
}

unsafe fn matching(publisher: &z_owned_publisher_t) -> bool {
    let mut status = z_matching_status_t { matching: false };
    assert_eq!(
        z_publisher_get_matching_status(z_publisher_loan(publisher), &mut status),
        Z_OK
    );
    status.matching
}

/// Wait until `publisher`'s live verdict reads `want`.
unsafe fn await_matching(publisher: &z_owned_publisher_t, want: bool, what: &str) {
    let deadline = Instant::now() + BARRIER;
    while Instant::now() < deadline {
        if matching(publisher) == want {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the matching verdict never read {want} ({what})");
}

/// A dialling session under each value of `outbound-key-canon` declares a subscriber of a key a
/// zenoh-pico peer's canonizer aborts on, then one of the CONTROL's key. Off, the door takes the
/// key and the face sends its declaration: the listener's publisher it matches matches. On, the
/// door refuses it with `Z_ERR_INVALID`, and once the CONTROL's declaration, sent after it, has
/// reached the listener, the publisher it would match still matches nothing. Turned red by a
/// face whose session holds its keys to the gate whatever the policy (the open stating
/// `OutboundKeyGate::Canon` for every session), and by a door that judges by the build.
#[test]
fn a_sessions_key_policy_holds_at_its_door_and_at_its_face() {
    let _program = crate::programs::admit();
    let port = free_port();
    // SAFETY: sessions and entities of this test, each let go of once, and C strings that outlive
    // every call that reads them.
    unsafe {
        let mut listener = open(port, Z_CONFIG_LISTEN_KEY, c"off");
        let mut matched = publisher(&listener, MATCHED);
        let mut control = publisher(&listener, CONTROL);
        for (value, on) in [(c"off", false), (c"on", true)] {
            let mut dialler = open(port, Z_CONFIG_CONNECT_KEY, value);
            let (code, mut aborting) = subscribe(&dialler, ABORTING);
            if on {
                assert_eq!(code, Z_ERR_INVALID, "on: the door refuses {ABORTING:?}");
                let (code, mut after) = subscribe(&dialler, CONTROL);
                assert_eq!(code, Z_OK, "CONTROL");
                await_matching(&control, true, "on: the CONTROL's declaration arrives");
                assert!(
                    !matching(&matched),
                    "on: nothing of {ABORTING:?} reached the listener"
                );
                assert_eq!(z_undeclare_subscriber(z_subscriber_move(&mut after)), Z_OK);
            } else {
                assert_eq!(code, Z_OK, "off: the door takes {ABORTING:?}");
                await_matching(&matched, true, "off: the face sends the key as it is held");
                assert_eq!(
                    z_undeclare_subscriber(z_subscriber_move(&mut aborting)),
                    Z_OK
                );
            }
            close(&mut dialler);
            await_matching(&matched, false, "the dialler is gone");
            await_matching(&control, false, "the dialler is gone");
        }
        assert_eq!(z_undeclare_publisher(z_publisher_move(&mut matched)), Z_OK);
        assert_eq!(z_undeclare_publisher(z_publisher_move(&mut control)), Z_OK);
        close(&mut listener);
    }
}
