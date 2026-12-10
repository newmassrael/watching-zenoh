// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(all(feature = "tls-mbedtls", feature = "link-accessors"))]

//! What a `tls/` link of the cooperative engine over Mbed TLS answers through
//! `z_link_auth_identifier`, reached through the exported `z_*` symbols as a C program reaches
//! it: the common name of the end certificate the link's peer presented, as upstream's link names
//! it (`io/zenoh-links/zenoh-link-tls/src/unicast.rs` @
//! `let auth_identifier = get_server_cert_common_name(tls_conn)?;`), read inside `z_info_links`
//! as a program reads it. Each certificate is self-signed under a common name of its own, so a
//! name read is the peer's and no fixture's default.

use std::ffi::{c_void, CString};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::connectivity::{
    z_closure_link, z_closure_link_move, z_info_links, z_link_auth_identifier, z_link_priorities,
    z_loaned_link_t, z_owned_closure_link_t,
};
use wz_capi_pico::{
    z_close, z_config_default, z_config_loan_mut, z_config_move, z_internal_string_check, z_open,
    z_owned_config_t, z_owned_session_t, z_owned_string_t, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_string_data, z_string_drop, z_string_len, z_string_loan,
    z_string_move, zp_config_insert, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_ENABLE_MTLS_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, Z_OK,
};
use wz_host_test_support::{common_named_cert_key_pem, free_port};

/// The common name of the listener's certificate.
const LISTENER_NAME: &str = "router.example";
/// The common name of the certificate a dial presents under mutual TLS.
const DIALLER_NAME: &str = "client.example";

/// How long a wait may take before the test calls the run stalled: a guard, never a verdict.
const STALL: Duration = Duration::from_secs(20);

fn base64_of(pem: &str) -> CString {
    CString::new(general_purpose::STANDARD.encode(pem)).unwrap()
}

/// Opens the session the config of `entries` states.
unsafe fn open(entries: &[(u8, CString)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    for (key, value) in entries {
        assert_eq!(
            zp_config_insert(z_config_loan_mut(&mut cfg), *key, value.as_ptr()),
            Z_OK
        );
    }
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    assert_eq!(rc, Z_OK, "the session opens");
    session
}

unsafe fn close_session(session: &mut z_owned_session_t) {
    z_close(z_session_loan_mut(session), std::ptr::null());
    z_session_drop(z_session_move(session));
}

/// What one link answers: its auth identifier, and its priorities when it states them.
type Answer = (Option<String>, Option<(u8, u8)>);

unsafe extern "C" fn read_link(link: *mut z_loaned_link_t, context: *mut c_void) {
    let read = &*context.cast::<Mutex<Vec<Answer>>>();
    let mut out: z_owned_string_t = std::mem::zeroed();
    z_link_auth_identifier(link, &mut out);
    let name = z_internal_string_check(&out).then(|| {
        let string = z_string_loan(&out);
        let (data, len) = (z_string_data(string), z_string_len(string));
        let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len);
        String::from_utf8(bytes.to_vec()).expect("a name of UTF-8")
    });
    z_string_drop(z_string_move(&mut out));
    let (mut min, mut max) = (0xa5, 0xa5);
    let priorities = z_link_priorities(link, &mut min, &mut max).then_some((min, max));
    read.lock().unwrap().push((name, priorities));
}

/// What each link of `session` answers, read inside `z_info_links` once it holds one.
fn links_of(session: &z_owned_session_t) -> Vec<Answer> {
    let deadline = Instant::now() + STALL;
    loop {
        let read: Mutex<Vec<Answer>> = Mutex::new(Vec::new());
        // SAFETY: a local closure whose context outlives the walk, which consumes it.
        unsafe {
            let mut closure: z_owned_closure_link_t = std::mem::zeroed();
            assert_eq!(
                z_closure_link(
                    &mut closure,
                    Some(read_link),
                    None,
                    std::ptr::from_ref(&read).cast_mut().cast()
                ),
                Z_OK
            );
            assert_eq!(
                z_info_links(
                    z_session_loan(session),
                    z_closure_link_move(&mut closure),
                    std::ptr::null_mut()
                ),
                Z_OK
            );
        }
        let read = read.into_inner().unwrap();
        if !read.is_empty() {
            return read;
        }
        assert!(Instant::now() < deadline, "STALL: a link to come up");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A listener on `tls/127.0.0.1:port` presenting a certificate named [`LISTENER_NAME`], which
/// requires a certificate of the dial's that `dialler` vouches for when one is given.
unsafe fn listen(
    port: u16,
    listener: &(String, String),
    dialler: Option<&str>,
) -> z_owned_session_t {
    let mut entries = vec![
        (
            Z_CONFIG_LISTEN_KEY,
            CString::new(format!("tls/127.0.0.1:{port}")).unwrap(),
        ),
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            base64_of(&listener.0),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            base64_of(&listener.1),
        ),
    ];
    if let Some(dialler) = dialler {
        entries.push((Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"1".to_owned()));
        entries.push((
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
            base64_of(dialler),
        ));
    }
    open(&entries)
}

/// A dial of `tls/127.0.0.1:port` that trusts `root` and presents `own` when one is given.
unsafe fn dial(port: u16, root: &str, own: Option<&(String, String)>) -> z_owned_session_t {
    let mut entries = vec![
        (
            Z_CONFIG_CONNECT_KEY,
            CString::new(format!("tls/127.0.0.1:{port}")).unwrap(),
        ),
        (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, base64_of(root)),
        (Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, c"false".to_owned()),
    ];
    if let Some((cert, key)) = own {
        entries.push((Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"1".to_owned()));
        entries.push((Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY, base64_of(cert)));
        entries.push((Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, base64_of(key)));
    }
    open(&entries)
}

/// The dial's link names the common name of the listener's certificate, and the listener's link,
/// whose peer presented none, names nothing. Neither states priorities: a session of the
/// zenoh-pico door negotiates no QoS, as upstream's link then states none
/// (`zenoh/src/api/info.rs` @ `let priorities = if is_qos {`). Turned red by a channel that lends
/// no certificate, a name not kept in the link's record, or a name read from the dial's own
/// certificate.
#[test]
fn a_tls_link_names_the_common_name_of_the_certificate_its_peer_presented() {
    let _program = crate::programs::admit();
    let listener_pair = common_named_cert_key_pem(LISTENER_NAME);
    let port = free_port();
    // SAFETY: local configs, consumed by the opens, and sessions of this test's.
    unsafe {
        let mut listener = listen(port, &listener_pair, None);
        let mut client = dial(port, &listener_pair.0, None);
        assert_eq!(
            links_of(&client),
            [(Some(LISTENER_NAME.to_owned()), None)],
            "the dial's link"
        );
        assert_eq!(
            links_of(&listener),
            [(None, None)],
            "the listener's link: its peer presented no certificate"
        );
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// Under mutual TLS each end's link names the common name of the certificate the other end
/// presented: the dial's the listener's, and the listener's the dial's. Turned red by a listener
/// that keeps no name of its peer, or one that names its own certificate.
#[test]
fn under_mutual_tls_each_end_names_the_certificate_of_the_other() {
    let _program = crate::programs::admit();
    let listener_pair = common_named_cert_key_pem(LISTENER_NAME);
    let dialler_pair = common_named_cert_key_pem(DIALLER_NAME);
    let port = free_port();
    // SAFETY: local configs, consumed by the opens, and sessions of this test's.
    unsafe {
        let mut listener = listen(port, &listener_pair, Some(&dialler_pair.0));
        let mut client = dial(port, &listener_pair.0, Some(&dialler_pair));
        assert_eq!(
            links_of(&client),
            [(Some(LISTENER_NAME.to_owned()), None)],
            "the dial's link"
        );
        assert_eq!(
            links_of(&listener),
            [(Some(DIALLER_NAME.to_owned()), None)],
            "the listener's link"
        );
        close_session(&mut client);
        close_session(&mut listener);
    }
}
