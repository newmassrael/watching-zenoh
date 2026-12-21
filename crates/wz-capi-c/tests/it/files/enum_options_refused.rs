// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An option a C program states outside the enum zenoh-c names for it is refused at the door it
//! is handed to, `Z_EINVAL`, and nothing is sent or declared: driven through the exported
//! symbols, with a subscriber on this session and one on a peer counting what arrives.

#![cfg(all(feature = "peer", feature = "local-subscriber"))]

use crate::opened::Opened;
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use wz_capi_c::abi::{
    z_loaned_sample_t, z_moved_bytes_t, z_moved_closure_sample_t, z_moved_config_t,
    z_moved_subscriber_t, z_owned_bytes_t, z_owned_closure_sample_t, z_owned_config_t,
    z_owned_publisher_t, z_owned_session_t, z_owned_subscriber_t, z_view_keyexpr_t,
};
use wz_capi_c::bytes::z_bytes_copy_from_str;
use wz_capi_c::config::{z_config_default, z_config_loan_mut, zc_config_insert_json5};
use wz_capi_c::keyexpr::{z_view_keyexpr_from_str, z_view_keyexpr_loan};
use wz_capi_c::publisher::{
    z_declare_publisher, z_internal_publisher_check, z_publisher_options_default,
    z_publisher_options_t,
};
use wz_capi_c::put::{
    z_delete, z_delete_options_default, z_delete_options_t, z_put, z_put_options_default,
    z_put_options_t,
};
use wz_capi_c::result::{Z_EINVAL, Z_OK};
use wz_capi_c::session::{z_close, z_open, z_session_loan, z_session_loan_mut};
use wz_capi_c::sub::{
    z_closure_sample, z_declare_subscriber, z_internal_subscriber_check, z_subscriber_options_t,
    z_undeclare_subscriber,
};
use wz_host_test_support::free_port;

const KEYEXPR: &str = "wz/enum-options/refused";

unsafe extern "C" fn on_sample_count(_sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let hits = &*(ctx as *const AtomicUsize);
    hits.fetch_add(1, Ordering::SeqCst);
}

unsafe fn open_role(port: u16, key: &str) -> Opened {
    let key = CString::new(key).unwrap();
    let value = CString::new(format!("[\"tcp/127.0.0.1:{port}\"]")).unwrap();
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    // Multicast scouting off: this session is to talk to the port it is given and no other node.
    let off_key = CString::new("scouting/multicast/enabled").unwrap();
    let off_value = CString::new("false").unwrap();
    assert_eq!(
        zc_config_insert_json5(
            z_config_loan_mut(&mut cfg),
            off_key.as_ptr(),
            off_value.as_ptr()
        ),
        Z_OK
    );
    assert_eq!(
        zc_config_insert_json5(z_config_loan_mut(&mut cfg), key.as_ptr(), value.as_ptr()),
        Z_OK
    );
    let mut session: z_owned_session_t = std::mem::zeroed();
    assert_eq!(
        z_open(
            &mut session,
            (&mut cfg as *mut z_owned_config_t).cast::<z_moved_config_t>(),
            std::ptr::null()
        ),
        Z_OK
    );
    Opened::new(session)
}

unsafe fn view() -> (CString, z_view_keyexpr_t) {
    let ke = CString::new(KEYEXPR).unwrap();
    let mut view: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut view, ke.as_ptr()), Z_OK);
    (ke, view)
}

/// A subscriber on [`KEYEXPR`] counting into `hits`, declared with `options`; the code the
/// declaration answered, and the subscriber it wrote.
unsafe fn declare_counting_sub(
    session: &z_owned_session_t,
    hits: &Arc<AtomicUsize>,
    options: *mut z_subscriber_options_t,
) -> (i8, z_owned_subscriber_t) {
    let mut closure: z_owned_closure_sample_t = std::mem::zeroed();
    z_closure_sample(
        &mut closure,
        Some(on_sample_count),
        None,
        Arc::as_ptr(hits) as *mut c_void,
    );
    let (_ke, view) = view();
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    let code = z_declare_subscriber(
        z_session_loan(session),
        &mut sub,
        z_view_keyexpr_loan(&view),
        (&mut closure as *mut z_owned_closure_sample_t).cast::<z_moved_closure_sample_t>(),
        options,
    );
    (code, sub)
}

unsafe fn put_with(session: &z_owned_session_t, change: impl Fn(&mut z_put_options_t)) -> i8 {
    let (_ke, view) = view();
    let payload_str = CString::new("hello").unwrap();
    let mut payload: z_owned_bytes_t = std::mem::zeroed();
    assert_eq!(
        z_bytes_copy_from_str(&mut payload, payload_str.as_ptr()),
        Z_OK
    );
    let mut opts: z_put_options_t = std::mem::zeroed();
    z_put_options_default(&mut opts);
    change(&mut opts);
    z_put(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        (&mut payload as *mut z_owned_bytes_t).cast::<z_moved_bytes_t>(),
        &mut opts,
    )
}

unsafe fn delete_with(session: &z_owned_session_t, change: impl Fn(&mut z_delete_options_t)) -> i8 {
    let (_ke, view) = view();
    let mut opts: z_delete_options_t = std::mem::zeroed();
    z_delete_options_default(&mut opts);
    change(&mut opts);
    z_delete(
        z_session_loan(session),
        z_view_keyexpr_loan(&view),
        &mut opts,
    )
}

/// Wait until both counters reach `want` or five seconds pass, then a settle window, so an
/// over-delivery is caught rather than raced past.
fn settle(counters: [&Arc<AtomicUsize>; 2], want: usize) -> [usize; 2] {
    let deadline = Instant::now() + Duration::from_secs(5);
    while counters.iter().any(|c| c.load(Ordering::SeqCst) < want) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(300));
    counters.map(|c| c.load(Ordering::SeqCst))
}

unsafe fn close_session(mut session: Opened) {
    let _ = z_close(z_session_loan_mut(&mut *session), std::ptr::null_mut());
    drop(session);
}

/// Every put and delete stating a priority, a congestion control or a destination its enum does
/// not name answers `Z_EINVAL` and reaches neither this session's subscriber nor the peer's; the
/// put with the defaults that follows reaches each once, which is what keeps the zero from being
/// vacuous. Turned red by a door that reads an unnamed value as some named one and sends.
#[test]
fn a_write_stating_an_option_outside_its_enum_is_refused_and_not_sent() {
    let port = free_port();
    unsafe {
        let listener = open_role(port, "listen/endpoints");
        let dialer = open_role(port, "connect/endpoints");
        let here = Arc::new(AtomicUsize::new(0));
        let there = Arc::new(AtomicUsize::new(0));
        let (code, mut sub_here) = declare_counting_sub(&listener, &here, std::ptr::null_mut());
        assert_eq!(code, Z_OK);
        let (code, mut sub_there) = declare_counting_sub(&dialer, &there, std::ptr::null_mut());
        assert_eq!(code, Z_OK);
        std::thread::sleep(Duration::from_millis(300));

        type PutChange = fn(&mut z_put_options_t);
        let puts: [(&str, PutChange); 6] = [
            ("priority 0", |o| o.priority = 0),
            ("priority 8", |o| o.priority = 8),
            ("congestion control 7", |o| o.congestion_control = 7),
            ("congestion control -1", |o| o.congestion_control = -1),
            ("destination 3", |o| o.allowed_destination = 3),
            ("destination -1", |o| o.allowed_destination = -1),
        ];
        for (field, change) in puts {
            assert_eq!(put_with(&listener, change), Z_EINVAL, "z_put: {field}");
        }
        type DeleteChange = fn(&mut z_delete_options_t);
        let deletes: [(&str, DeleteChange); 3] = [
            ("priority 0", |o| o.priority = 0),
            ("congestion control 7", |o| o.congestion_control = 7),
            ("destination 3", |o| o.allowed_destination = 3),
        ];
        for (field, change) in deletes {
            assert_eq!(
                delete_with(&listener, change),
                Z_EINVAL,
                "z_delete: {field}"
            );
        }

        assert_eq!(put_with(&listener, |_| ()), Z_OK, "CONTROL: the defaults");
        assert_eq!(
            settle([&here, &there], 1),
            [1, 1],
            "a refused write reached a subscriber, or the control did not"
        );

        z_undeclare_subscriber(
            (&mut sub_here as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        );
        z_undeclare_subscriber(
            (&mut sub_there as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
        );
        close_session(dialer);
        close_session(listener);
    }
}

/// A publisher or a subscriber whose options state a value their enum does not name is refused at
/// its declaration, `Z_EINVAL`, and left in its gravestone state; the same declarations with the
/// defaults are declared. Turned red by a declaration that reads an unnamed value as a named one.
#[test]
fn a_declaration_stating_an_option_outside_its_enum_is_refused() {
    let port = free_port();
    unsafe {
        let session = open_role(port, "listen/endpoints");
        let (_ke, view) = view();

        type PublisherChange = fn(&mut z_publisher_options_t);
        let publishers: [(&str, PublisherChange); 4] = [
            ("control", |_| ()),
            ("priority 0", |o| o.priority = 0),
            ("congestion control 7", |o| o.congestion_control = 7),
            ("destination 3", |o| o.allowed_destination = 3),
        ];
        for (field, change) in publishers {
            let mut opts: z_publisher_options_t = std::mem::zeroed();
            z_publisher_options_default(&mut opts);
            change(&mut opts);
            let mut publisher: z_owned_publisher_t = std::mem::zeroed();
            let code = z_declare_publisher(
                z_session_loan(&*session),
                &mut publisher,
                z_view_keyexpr_loan(&view),
                &mut opts,
            );
            let declared = z_internal_publisher_check(&publisher);
            wz_capi_c::publisher::z_publisher_drop(
                (&mut publisher as *mut z_owned_publisher_t).cast(),
            );
            if field == "control" {
                assert_eq!(
                    (code, declared),
                    (Z_OK, true),
                    "z_declare_publisher: {field}"
                );
            } else {
                assert_eq!(
                    (code, declared),
                    (Z_EINVAL, false),
                    "z_declare_publisher: {field}"
                );
            }
        }

        let hits = Arc::new(AtomicUsize::new(0));
        for (origin, want) in [(0, Z_OK), (3, Z_EINVAL), (-1, Z_EINVAL)] {
            let mut opts = z_subscriber_options_t {
                allowed_origin: origin,
            };
            let (code, mut sub) = declare_counting_sub(&session, &hits, &mut opts);
            assert_eq!(code, want, "z_declare_subscriber: allowed_origin {origin}");
            assert_eq!(z_internal_subscriber_check(&sub), want == Z_OK);
            z_undeclare_subscriber(
                (&mut sub as *mut z_owned_subscriber_t).cast::<z_moved_subscriber_t>(),
            );
        }
        close_session(session);
    }
}
