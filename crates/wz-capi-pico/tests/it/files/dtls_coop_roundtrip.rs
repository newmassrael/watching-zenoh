// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(feature = "link-dtls")]

//! The `dtls/` link on the cooperative engine, reached through the exported `z_*` symbols as a C
//! program would reach it: a session listens on `dtls/127.0.0.1:<port>` with a pre-shared key its
//! endpoint states, a second dials it with the same key, and what each puts reaches the other over
//! the DTLS session. A dial of another key opens no session, and an endpoint that states no key is
//! refused at the open with pico's invalid-value code. A `tls/` endpoint whose transport is `dtls`
//! is that `dtls/` link, beside a `tls/` link of a key in the same session.
//!
//! RED reproduction: with `crate::coop_host::with_dtls` left out of the session's links, a
//! `dtls/` endpoint is the host stack's `Unsupported` and the listener's `z_open` fails.

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr, CString};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_sample_keyexpr, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_string_data, z_string_len, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    z_view_string_loan, z_view_string_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_MODE_KEY, Z_OK,
};
use wz_host_test_support::free_port;

/// The key both ends of the sessions that meet prove, as hex: 16 bytes.
const KEY: &str = "000102030405060708090a0b0c0d0e0f";

/// Another key of the same length.
const OTHER_KEY: &str = "f0e0d0c0b0a090807060504030201000";

struct SetCtx {
    seen: Arc<Mutex<BTreeSet<String>>>,
}

unsafe extern "C" fn on_sample_record_keyexpr(sample: *const z_loaned_sample_t, ctx: *mut c_void) {
    let ctx = &*(ctx as *const SetCtx);
    let mut view: z_view_string_t = std::mem::zeroed();
    if z_keyexpr_as_view_string(z_sample_keyexpr(sample), &mut view) != Z_OK {
        return;
    }
    let string = z_view_string_loan(&view);
    let (data, len) = (z_string_data(string), z_string_len(string));
    if data.is_null() {
        return;
    }
    if let Ok(key) = std::str::from_utf8(std::slice::from_raw_parts(data as *const u8, len)) {
        ctx.seen.lock().unwrap().insert(key.to_owned());
    }
}

unsafe extern "C" fn on_drop_set(ctx: *mut c_void) {
    drop(Box::from_raw(ctx as *mut SetCtx));
}

/// The open of a session whose `role` key is `endpoint`, and the code the open answered.
unsafe fn open(role: u8, endpoint: &str) -> (z_owned_session_t, i8) {
    open_with(&[(role, endpoint)])
}

/// The open of a session of the config `keys`, and the code the open answered.
unsafe fn open_with(keys: &[(u8, &str)]) -> (z_owned_session_t, i8) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for &(key, value) in keys {
        let value = CString::new(value).unwrap();
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    (session, rc)
}

/// `dtls/127.0.0.1:port` with the key `key` named `wz-node`.
fn keyed(port: u16, key: &str) -> String {
    format!("dtls/127.0.0.1:{port}#psk={key};psk_identity=wz-node")
}

unsafe fn put(session: &z_owned_session_t, key: &CStr) {
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, key.as_ptr()), Z_OK);
    let mut buf = std::mem::zeroed();
    assert_eq!(z_bytes_copy_from_str(&mut buf, c"payload".as_ptr()), Z_OK);
    assert_eq!(
        z_put(
            z_session_loan(session),
            z_view_keyexpr_loan(&ke),
            z_bytes_move(&mut buf),
            std::ptr::null(),
        ),
        Z_OK
    );
}

/// A subscriber on `demo/**` of `session`, and the keys it has heard.
unsafe fn hearing(
    session: &z_owned_session_t,
) -> (Arc<Mutex<BTreeSet<String>>>, z_owned_subscriber_t) {
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let ctx = Box::into_raw(Box::new(SetCtx { seen: seen.clone() })) as *mut c_void;
    let mut closure = std::mem::zeroed();
    assert_eq!(
        z_closure_sample(
            &mut closure,
            Some(on_sample_record_keyexpr),
            Some(on_drop_set),
            ctx
        ),
        Z_OK
    );
    let mut ke: z_view_keyexpr_t = std::mem::zeroed();
    assert_eq!(z_view_keyexpr_from_str(&mut ke, c"demo/**".as_ptr()), Z_OK);
    let mut sub: z_owned_subscriber_t = std::mem::zeroed();
    assert_eq!(
        z_declare_subscriber(
            z_session_loan(session),
            &mut sub,
            z_view_keyexpr_loan(&ke),
            z_closure_sample_move(&mut closure),
            std::ptr::null(),
        ),
        Z_OK
    );
    (seen, sub)
}

/// Put `key` from `from` until `seen` holds it, for at most ten seconds: the link is
/// unreliable, so a put is sent again until one arrives.
unsafe fn put_until_seen(
    from: &z_owned_session_t,
    key: &CStr,
    seen: &Arc<Mutex<BTreeSet<String>>>,
) -> bool {
    let wanted = key.to_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if seen.lock().unwrap().contains(wanted) {
            return true;
        }
        put(from, key);
        std::thread::sleep(Duration::from_millis(20));
    }
    seen.lock().unwrap().contains(wanted)
}

unsafe fn close_session(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

#[test]
fn a_dial_of_the_listeners_key_opens_a_session_that_carries_a_put_each_way() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let (mut listener, rc) = open(Z_CONFIG_LISTEN_KEY, &keyed(port, KEY));
        assert_eq!(rc, Z_OK, "the listener opens on dtls/ at {port}");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);

        let (mut client, rc) = open(Z_CONFIG_CONNECT_KEY, &keyed(port, KEY));
        assert_eq!(rc, Z_OK, "the dial opens over dtls/ to {port}");
        let (heard_by_client, mut client_sub) = hearing(&client);

        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the DTLS session"
        );
        assert!(
            put_until_seen(&listener, c"demo/from/listener", &heard_by_client),
            "a put of the listener reaches the dial over the DTLS session"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut client_sub));
        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

#[test]
fn a_dial_of_another_key_does_not_open() {
    let _program = crate::programs::admit();
    unsafe {
        let port = free_port();
        let (mut listener, rc) = open(Z_CONFIG_LISTEN_KEY, &keyed(port, KEY));
        assert_eq!(rc, Z_OK, "the listener opens on dtls/ at {port}");

        let (_session, rc) = open(Z_CONFIG_CONNECT_KEY, &keyed(port, OTHER_KEY));
        assert_ne!(rc, Z_OK, "a dial of another key opens no session");

        // The CONTROL: a dial of the listener's key opens, so the refusal above is the key's.
        let (mut client, rc) = open(Z_CONFIG_CONNECT_KEY, &keyed(port, KEY));
        assert_eq!(rc, Z_OK, "a dial of the listener's key opens");

        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// One session listens on a `tls/` endpoint of a key whose link is a stream and dials a `tls/`
/// endpoint of a key whose transport is `dtls`: each opens its own link, a second session's
/// stream dial reaches the first and the first's datagram dial reaches a `dtls/` listener, and a
/// put of the first is heard over each. Turned red by a transport read from the session rather
/// than the endpoint, or a `tls/` endpoint of the `dtls` transport dialled as a stream, which
/// the `dtls/` listener never answers.
#[test]
fn a_session_opens_a_stream_and_a_datagram_tls_endpoint_each_on_its_own_link() {
    let _program = crate::programs::admit();
    unsafe {
        let (stream_port, datagram_port) = (free_port(), free_port());
        let (mut datagrams, rc) = open(Z_CONFIG_LISTEN_KEY, &keyed(datagram_port, KEY));
        assert_eq!(rc, Z_OK, "the dtls/ listener opens at {datagram_port}");
        let (heard_over_datagrams, mut datagrams_sub) = hearing(&datagrams);

        let stream_listen =
            format!("tls/127.0.0.1:{stream_port}#psk={KEY};psk_identity=wz-node;transport=tls");
        let datagram_dial =
            format!("tls/127.0.0.1:{datagram_port}#psk={KEY};psk_identity=wz-node;transport=dtls");
        let (mut both, rc) = open_with(&[
            (Z_CONFIG_MODE_KEY, "peer"),
            (Z_CONFIG_LISTEN_KEY, &stream_listen),
            (Z_CONFIG_CONNECT_KEY, &datagram_dial),
        ]);
        assert_eq!(rc, Z_OK, "the session of both endpoints opens");

        let stream_dial = format!("tls/127.0.0.1:{stream_port}#psk={KEY};psk_identity=wz-node");
        let (mut stream, rc) = open(Z_CONFIG_CONNECT_KEY, &stream_dial);
        assert_eq!(rc, Z_OK, "the stream dial opens to {stream_port}");
        let (heard_over_stream, mut stream_sub) = hearing(&stream);

        assert!(
            put_until_seen(&both, c"demo/over/datagrams", &heard_over_datagrams),
            "a put reaches the dtls/ listener over the datagram dial"
        );
        assert!(
            put_until_seen(&both, c"demo/over/stream", &heard_over_stream),
            "a put reaches the stream dial over the stream listener"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut stream_sub));
        z_undeclare_subscriber(z_subscriber_move(&mut datagrams_sub));
        close_session(&mut stream);
        close_session(&mut both);
        close_session(&mut datagrams);
    }
}

/// A `dtls/` endpoint that states no key, or half of one, is refused at the open, a dial and a
/// listen alike, before any socket is bound.
#[test]
fn a_dtls_endpoint_of_no_key_refuses_the_open() {
    let _program = crate::programs::admit();
    let port = free_port();
    for role in [Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY] {
        for endpoint in [
            format!("dtls/127.0.0.1:{port}"),
            format!("dtls/127.0.0.1:{port}#psk={KEY}"),
            format!("dtls/127.0.0.1:{port}#psk_identity=wz-node"),
        ] {
            let (_session, rc) = unsafe { open(role, &endpoint) };
            assert_eq!(
                rc,
                wz_capi_pico::result::Z_ERR_CONFIG_INVALID_VALUE,
                "{role}: {endpoint}"
            );
        }
    }
}
