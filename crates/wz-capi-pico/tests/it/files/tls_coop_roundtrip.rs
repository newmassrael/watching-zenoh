// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
#![cfg(any(feature = "tls-mbedtls", feature = "transport-link-tls"))]

//! The `tls/` link on the cooperative engine, reached through the exported `z_*` symbols as a C
//! program would reach it (step T4 of L6, `docs/capi-pico-on-coop-engine.md`): a session listens
//! on `tls/<address>` with the certificate chain and key the `Z_CONFIG_TLS_LISTEN_*` keys name, a
//! second dials it with the roots `Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY` names, and what
//! each puts reaches the other. The keys are the inline base64 forms, which the stock examples use
//! and which leave no file to clean up, and the path forms, whose files the library reads through
//! its own host layer (a library without `std`, as zenoh-pico's Mbed TLS reads them). The same
//! holds of either secure channel the cooperative engine is built with: Mbed TLS (`tls-mbedtls`)
//! and rustls (`transport-link-tls`), whose dial with no roots of its config's trusts only the
//! public authorities, which vouch for none of these certificates.
//!
//! What is held: a dial that trusts the listener's certificate opens a session that carries a put
//! each way, by either form of the keys; a dial that trusts another certificate does not open; a
//! path that names an empty file or none refuses the open, and so do roots that hold no
//! certificate; a dial checks the listener's name
//! unless the key turns the check off, as zenoh-pico's does; and a `tls/` locator's own keys make
//! its dial and its listen, laid over the session's, as zenoh-pico lays them: its roots alone
//! open a dial, its name-check key stands over the session's, and its mutual TLS keys present the
//! client's certificate. A locator that names a host is resolved and dialled at its addresses,
//! the certificate checked against the name written; and each endpoint's own keys make its
//! dial, though two endpoints reach one address or differ only in their config.
//!
//! RED reproduction (proof it binds to the resolution and the provider): with the open's `tls`
//! left out of `HostTls::from_config` (the links built without `with_tls`), the `tls/` endpoint is
//! the stack's `Unsupported` and the first `z_open` below fails.

use std::collections::BTreeSet;
use std::ffi::{c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::{engine::general_purpose, Engine};
use wz_capi_pico::{
    z_bytes_copy_from_str, z_bytes_move, z_close, z_closure_sample, z_closure_sample_move,
    z_config_default, z_config_loan_mut, z_config_move, z_declare_subscriber,
    z_keyexpr_as_view_string, z_loaned_sample_t, z_open, z_owned_config_t, z_owned_session_t,
    z_owned_subscriber_t, z_put, z_sample_keyexpr, z_session_drop, z_session_loan,
    z_session_loan_mut, z_session_move, z_string_data, z_string_len, z_subscriber_move,
    z_undeclare_subscriber, z_view_keyexpr_from_str, z_view_keyexpr_loan, z_view_keyexpr_t,
    z_view_string_loan, z_view_string_t, zp_config_insert, Z_CONFIG_CONNECT_KEY,
    Z_CONFIG_LISTEN_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, Z_OK,
};
use wz_host_test_support::{
    free_port, localhost_cert_key_pem, loopback_cert_key_pem_expiring_at, named_cert_key_pem,
};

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

fn base64_of(pem: &str) -> CString {
    CString::new(general_purpose::STANDARD.encode(pem)).unwrap()
}

unsafe fn insert(cfg: &mut z_owned_config_t, key: u8, value: &CStr) {
    assert_eq!(
        zp_config_insert(z_config_loan_mut(cfg), key, value.as_ptr()),
        Z_OK
    );
}

/// Open the session `cfg` states, and the code the open answered.
unsafe fn open(mut cfg: z_owned_config_t) -> (z_owned_session_t, i8) {
    let mut session: z_owned_session_t = std::mem::zeroed();
    let rc = z_open(&mut session, z_config_move(&mut cfg), std::ptr::null());
    (session, rc)
}

/// A session that listens on `tls/127.0.0.1:port`, presenting the certificate `cert` and its key.
unsafe fn listen(port: u16, cert: &str, key: &str) -> z_owned_session_t {
    listen_by(
        port,
        &[
            (Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, base64_of(cert)),
            (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, base64_of(key)),
        ],
    )
}

/// A session that listens on `tls/127.0.0.1:port` with the TLS keys `keys` states.
unsafe fn listen_by(port: u16, keys: &[(u8, CString)]) -> z_owned_session_t {
    listen_at(&format!("tls/127.0.0.1:{port}"), keys)
}

/// A session that listens on `endpoint` with the TLS keys `keys` states.
unsafe fn listen_at(endpoint: &str, keys: &[(u8, CString)]) -> z_owned_session_t {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    insert(
        &mut cfg,
        Z_CONFIG_LISTEN_KEY,
        &CString::new(endpoint).unwrap(),
    );
    for (key, value) in keys {
        insert(&mut cfg, *key, value);
    }
    let (session, rc) = open(cfg);
    assert_eq!(rc, Z_OK, "the listener opens on {endpoint}");
    session
}

/// The open of a dial to `tls/127.0.0.1:port` that trusts `root`.
unsafe fn dial(port: u16, root: &str) -> (z_owned_session_t, i8) {
    dial_by(
        port,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
        &base64_of(root),
    )
}

/// The open of a dial to `tls/127.0.0.1:port` whose roots the key `key` names as `value`, with
/// the name check turned off as the stock examples turn it off: the fixture's certificate names
/// `localhost` and the dial names an address.
unsafe fn dial_by(port: u16, key: u8, value: &CStr) -> (z_owned_session_t, i8) {
    dial_with(
        &format!("tls/127.0.0.1:{port}"),
        &[(key, value.to_owned()), name_check(c"false")],
    )
}

/// The open of a dial to `endpoint` with the TLS keys `keys` states.
unsafe fn dial_with(endpoint: &str, keys: &[(u8, CString)]) -> (z_owned_session_t, i8) {
    let mut cfg: z_owned_config_t = std::mem::zeroed();
    assert_eq!(z_config_default(&mut cfg), Z_OK);
    insert(
        &mut cfg,
        Z_CONFIG_CONNECT_KEY,
        &CString::new(endpoint).unwrap(),
    );
    for (key, value) in keys {
        insert(&mut cfg, *key, value);
    }
    open(cfg)
}

/// The session's name-check key, stated as `value`.
fn name_check(value: &CStr) -> (u8, CString) {
    (Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, value.to_owned())
}

/// A directory of this test's own, removed when it goes out of scope.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Scratch {
        let dir =
            std::env::temp_dir().join(format!("wz-capi-pico-tls-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create the scratch directory");
        Scratch(dir)
    }

    /// The path of a file named `name` here that holds `contents`, as a config value.
    fn file(&self, name: &str, contents: &str) -> CString {
        let path = self.0.join(name);
        std::fs::write(&path, contents).expect("write the file");
        path_value(&path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn path_value(path: &Path) -> CString {
    CString::new(path.to_str().expect("a UTF-8 scratch path")).unwrap()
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

/// Put `key` from `from` until `seen` holds it, for at most ten seconds.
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
fn a_dial_that_trusts_the_listeners_certificate_opens_a_session_that_carries_a_put_each_way() {
    let _program = crate::programs::admit();
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let (heard_by_listener, mut listener_sub) = hearing(&listener);

        // The listener's own certificate is the root the dial trusts.
        let (mut client, rc) = dial(port, &cert);
        assert_eq!(rc, Z_OK, "the dial opens over tls/ to {port}");
        let (heard_by_client, mut client_sub) = hearing(&client);

        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the secure channel"
        );
        assert!(
            put_until_seen(&listener, c"demo/from/listener", &heard_by_client),
            "a put of the listener reaches the dial over the secure channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut client_sub));
        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

#[test]
fn a_dial_that_trusts_another_certificate_does_not_open() {
    let _program = crate::programs::admit();
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let (stranger, _) = localhost_cert_key_pem();
        assert_ne!(cert, stranger, "the fixture makes a certificate of its own");
        let port = free_port();
        let mut listener = listen(port, &cert, &key);

        let (_session, rc) = dial(port, &stranger);
        assert_ne!(
            rc, Z_OK,
            "a dial that does not trust the chain does not open"
        );

        close_session(&mut listener);
    }
}

#[test]
fn the_path_keys_open_the_session_the_base64_keys_open() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("paths");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen_by(
            port,
            &[
                (
                    Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
                    scratch.file("cert.pem", &cert),
                ),
                (
                    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
                    scratch.file("key.pem", &key),
                ),
            ],
        );
        let (heard_by_listener, mut listener_sub) = hearing(&listener);

        let root = scratch.file("root.pem", &cert);
        let (mut client, rc) = dial_by(port, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, &root);
        assert_eq!(
            rc, Z_OK,
            "the dial opens over tls/ to {port} with its roots read from a file"
        );
        let (heard_by_client, mut client_sub) = hearing(&client);

        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the secure channel"
        );
        assert!(
            put_until_seen(&listener, c"demo/from/listener", &heard_by_client),
            "a put of the listener reaches the dial over the secure channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut client_sub));
        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

#[test]
fn a_path_that_names_an_empty_file_or_none_refuses_the_open() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("refused");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);

        let empty = scratch.file("empty.pem", "");
        let (_session, rc) = dial_by(port, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, &empty);
        assert_ne!(
            rc, Z_OK,
            "an empty roots file is malformed material, not no roots"
        );

        let absent = path_value(&scratch.0.join("absent.pem"));
        let (_session, rc) = dial_by(port, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, &absent);
        assert_ne!(rc, Z_OK, "a roots file that is not there refuses the open");

        // The CONTROL: the same dial with the file that holds the listener's certificate opens,
        // so the two refusals above are the files' and not the dial's.
        let root = scratch.file("root.pem", &cert);
        let (mut client, rc) = dial_by(port, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, &root);
        assert_eq!(rc, Z_OK, "the dial with a readable roots file opens");

        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A dial whose roots hold no certificate does not open, as zenoh-pico's does not: it reads its
/// roots with Mbed TLS, which makes nothing of them and fails the link
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `int ret = mbedtls_x509_crt_parse_file(&ctx->_ca_cert, ca_cert_str);`). The session refuses such
/// roots (`tls-empty-roots-refused`, on in zenoh-pico's own reading and in the all-doors library's
/// build), and an Mbed TLS dial, which trusts only the roots a config names, refuses them whatever
/// the policy. The roots are the inline key's, which decodes to a bundle with no certificate in
/// it; an empty file is refused before, as unreadable material (the test above). The CONTROL: the
/// same dial trusting the listener's certificate opens, so the refusal is the roots'. Turned red
/// by a dial that takes such roots for no roots named and verifies nothing.
#[test]
fn a_dial_whose_roots_hold_no_certificate_does_not_open() {
    let _program = crate::programs::admit();
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);

        let (_session, rc) = dial(port, "\n");
        assert_ne!(
            rc, Z_OK,
            "roots that hold no certificate are refused, not taken for none named"
        );

        let (mut client, rc) = dial(port, &cert);
        assert_eq!(rc, Z_OK, "CONTROL: the dial that trusts the listener opens");

        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A dial that states no name check checks the listener's name, as zenoh-pico's dial does
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @ `bool verify_name = true;`): the
/// certificate names `localhost` and the dial `127.0.0.1`, so the open is refused, and it opens
/// once the key turns the check off with any value pico reads as no. The CONTROL: a certificate
/// that also names the address opens the same dial with no key stated, so the refusal is the
/// name's. Turned red by a dial that checks the name only when the key reads `"true"`.
#[test]
fn a_dial_that_states_no_name_check_checks_the_listeners_name() {
    let _program = crate::programs::admit();
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let endpoint = format!("tls/127.0.0.1:{port}");
        let mut listener = listen(port, &cert, &key);
        let roots = (
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
            base64_of(&cert),
        );

        let (_session, rc) = dial_with(&endpoint, std::slice::from_ref(&roots));
        assert_ne!(
            rc, Z_OK,
            "a certificate that does not name the address dialled is refused by default"
        );
        for off in [c"false", c"0", c"no"] {
            let (mut client, rc) = dial_with(&endpoint, &[roots.clone(), name_check(off)]);
            assert_eq!(rc, Z_OK, "{off:?} turns the name check off");
            close_session(&mut client);
        }
        close_session(&mut listener);

        let in_an_hour = std::time::SystemTime::now() + Duration::from_secs(3600);
        let (named, named_key) = loopback_cert_key_pem_expiring_at(in_an_hour);
        let port = free_port();
        let mut listener = listen(port, &named, &named_key);
        let (mut client, rc) = dial_with(
            &format!("tls/127.0.0.1:{port}"),
            &[(
                Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                base64_of(&named),
            )],
        );
        assert_eq!(
            rc, Z_OK,
            "a certificate that names the address passes the check"
        );
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A dial's locator that states keys of its own is dialled with them, each key it leaves out
/// filled from the session's, as zenoh-pico merges them
/// (`vendor/zenoh-pico/src/link/unicast/tls.c` @ `static _z_config_t _z_tls_merge_config(`): the
/// session trusts a stranger and the locator the listener. The CONTROL: the session's keys alone
/// do not open the dial. Turned red by a dial made of the session's keys alone, or by a locator's
/// keys that replace the session's whole (the name check the session turns off would be on).
#[test]
fn a_dial_locators_own_tls_keys_stand_over_the_sessions() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("dial-locator");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let (stranger, _) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let session_keys = [
            (
                Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                base64_of(&stranger),
            ),
            name_check(c"false"),
        ];

        let (_session, rc) = dial_with(&format!("tls/127.0.0.1:{port}"), &session_keys);
        assert_ne!(
            rc, Z_OK,
            "the session's roots do not vouch for the listener"
        );

        let root = scratch.file("root.pem", &cert);
        let own = format!(
            "tls/127.0.0.1:{port}#root_ca_certificate={}",
            root.to_str().unwrap()
        );
        let (mut client, rc) = dial_with(&own, &session_keys);
        assert_eq!(rc, Z_OK, "the locator's roots stand over the session's");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the locator's channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A listen locator that states the certificate chain and key listens with them, the session
/// stating none, as zenoh-pico's listen reads the merged keys
/// (`vendor/zenoh-pico/src/link/unicast/tls.c` @
/// `ret = _z_listen_tls(&self->_socket._tls, &rep, &self->_endpoint._config);`). Turned red by a
/// listen made of the session's keys alone, which has no certificate to present and is refused.
#[test]
fn a_listen_locators_own_tls_keys_make_its_listener() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("listen-locator");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let chain = scratch.file("cert.pem", &cert);
        let private = scratch.file("key.pem", &key);
        let own = format!(
            "tls/127.0.0.1:{port}#listen_certificate={};listen_private_key={}",
            chain.to_str().unwrap(),
            private.to_str().unwrap()
        );
        let mut listener = listen_at(&own, &[]);

        let (mut client, rc) = dial(port, &cert);
        assert_eq!(rc, Z_OK, "the dial opens to the locator's listener");

        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A dial whose roots only its locator names opens, the session stating no TLS key, as the TLS
/// arm of zenoh-pico's `routed.sh` dials (`vendor/zenoh-pico/tests/routed.sh` @
/// `tls/127.0.0.1:7447#root_ca_certificate=`), and the server's name is checked unless a key
/// says not to: a certificate that names only `localhost` is refused at the address and opens
/// once the locator turns the check off, as the first two cases of `tls_verify.sh` hold
/// (`vendor/zenoh-pico/tests/tls_verify.sh` @
/// `run_test "$LOC_BASE#root_ca_certificate=$TESTDIR/ca.pem" 0`), and the locator's key that
/// turns it on stands over the session's that turns it off. The CONTROL: the same dial without the
/// locator's keys has no roots and does not open. Turned red by a dial made of the session's keys
/// alone, and by a name check that is on only when its key reads `"true"`.
#[test]
fn a_dial_whose_roots_only_its_locator_names_opens_and_checks_the_name() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("locator-roots");
    unsafe {
        let in_an_hour = std::time::SystemTime::now() + Duration::from_secs(3600);
        let (named, named_key) = loopback_cert_key_pem_expiring_at(in_an_hour);
        let port = free_port();
        let mut listener = listen(port, &named, &named_key);
        let endpoint = format!("tls/127.0.0.1:{port}");

        let (_session, rc) = dial_with(&endpoint, &[]);
        assert_ne!(rc, Z_OK, "a dial that names no roots does not open");

        let root = scratch.file("named.pem", &named);
        let own = format!("{endpoint}#root_ca_certificate={}", root.to_str().unwrap());
        let (mut client, rc) = dial_with(&own, &[]);
        assert_eq!(rc, Z_OK, "the locator's roots open the dial");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the locator's channel"
        );
        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);

        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let root = scratch.file("localhost.pem", &cert);
        let own = format!(
            "tls/127.0.0.1:{port}#root_ca_certificate={}",
            root.to_str().unwrap()
        );
        let (_session, rc) = dial_with(&own, &[]);
        assert_ne!(
            rc, Z_OK,
            "a certificate that does not name the address is refused by default"
        );
        let (_session, rc) = dial_with(
            &format!("{own};verify_name_on_connect=1"),
            &[name_check(c"false")],
        );
        assert_ne!(
            rc, Z_OK,
            "the locator's check stands over the session's that turns it off"
        );
        for off in ["0", "false", "no"] {
            let (mut client, rc) = dial_with(&format!("{own};verify_name_on_connect={off}"), &[]);
            assert_eq!(rc, Z_OK, "{off} in the locator turns the name check off");
            close_session(&mut client);
        }
        close_session(&mut listener);
    }
}

/// A dial of a locator that names a host resolves the name and checks the certificate against
/// that name at the address it reached, as zenoh-pico hands the host to its resolver
/// (`vendor/zenoh-pico/src/link/transport/tcp/tcp_posix.c` @ `getaddrinfo(`) and the name to Mbed
/// TLS (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `mbedret = mbedtls_ssl_set_hostname(&sock->_tls_ctx->_ssl, hostname);`): a certificate that
/// names `localhost` alone opens `tls/localhost`, and one that names another host is refused
/// there. The CONTROLS: the first certificate dialled at the address it does not name is refused,
/// so the open is the name's; and the second opens with the check turned off, so its refusal is
/// the name's and not the roots'. Turned red by a name refused before any dial, or by a dial that
/// checks the address it reached in place of the name written.
#[test]
fn a_dial_of_a_host_name_checks_the_certificate_against_that_name() {
    let _program = crate::programs::admit();
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let roots = (
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
            base64_of(&cert),
        );

        let (_session, rc) = dial_with(
            &format!("tls/127.0.0.1:{port}"),
            std::slice::from_ref(&roots),
        );
        assert_ne!(rc, Z_OK, "the address is not a name the certificate holds");

        let (mut client, rc) = dial_with(
            &format!("tls/localhost:{port}"),
            std::slice::from_ref(&roots),
        );
        assert_eq!(
            rc, Z_OK,
            "the name dialled is the name the certificate holds"
        );
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the channel to the name"
        );
        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);

        let (other, other_key) = named_cert_key_pem(&["router.invalid"]);
        let port = free_port();
        let mut listener = listen(port, &other, &other_key);
        let endpoint = format!("tls/localhost:{port}");
        let roots = (
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
            base64_of(&other),
        );
        let (_session, rc) = dial_with(&endpoint, std::slice::from_ref(&roots));
        assert_ne!(rc, Z_OK, "a certificate for another host is refused");
        let (mut client, rc) = dial_with(&endpoint, &[roots, name_check(c"false")]);
        assert_eq!(
            rc, Z_OK,
            "the roots vouch for it once the name is not checked"
        );
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// Two dial locators that reach one address, one by the address and one by a name it resolves
/// to, are each dialled with their own keys, as zenoh-pico makes each link of its own endpoint's
/// keys (`vendor/zenoh-pico/src/link/unicast/tls.c` @
/// `static _z_config_t _z_tls_merge_config(`): the first trusts a
/// stranger and is refused, and the second, which trusts the listener, opens the session. The
/// CONTROL: the first locator alone does not open. Turned red by an endpoint's keys found by the
/// address its dial reaches, where the second dial takes the first's roots.
#[test]
fn two_dial_locators_of_one_address_each_take_their_own_keys() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("one-address");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let (stranger, _) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let strange = scratch.file("stranger.pem", &stranger);
        let trusted = scratch.file("listener.pem", &cert);
        let by_address = format!(
            "tls/127.0.0.1:{port}#root_ca_certificate={};verify_name_on_connect=0",
            strange.to_str().unwrap()
        );
        let by_name = format!(
            "tls/localhost:{port}#root_ca_certificate={}",
            trusted.to_str().unwrap()
        );

        let (_session, rc) = dial_with(&by_address, &[]);
        assert_ne!(
            rc, Z_OK,
            "the first locator's roots do not vouch for the listener"
        );

        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for endpoint in [&by_address, &by_name] {
            insert(
                &mut cfg,
                Z_CONFIG_CONNECT_KEY,
                &CString::new(endpoint.as_str()).unwrap(),
            );
        }
        let (mut client, rc) = open(cfg);
        assert_eq!(rc, Z_OK, "the second locator's own roots open the session");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put reaches the listener over the second locator's channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// Two dial locators of one address that differ only in their config, which the engine is handed
/// as one text, are each dialled with their own keys, as zenoh-pico makes each link of its own
/// endpoint's keys (`vendor/zenoh-pico/src/link/unicast/tls.c` @
/// `static _z_config_t _z_tls_merge_config(`): the one the open dials first (the last inserted)
/// trusts a stranger and is refused, and the second, which trusts the listener, opens the session.
/// The CONTROL: the first locator alone does not open. Turned red by an endpoint's keys found by
/// the text the engine is handed, where the second dial takes the first's roots.
#[test]
fn two_dial_locators_that_differ_only_in_their_config_each_take_their_own_keys() {
    let _program = crate::programs::admit();
    let scratch = Scratch::new("one-text");
    unsafe {
        let (cert, key) = localhost_cert_key_pem();
        let (stranger, _) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen(port, &cert, &key);
        let strange = scratch.file("stranger.pem", &stranger);
        let trusted = scratch.file("listener.pem", &cert);
        let of_roots = |roots: &CString| {
            format!(
                "tls/127.0.0.1:{port}#root_ca_certificate={};verify_name_on_connect=0",
                roots.to_str().unwrap()
            )
        };
        let (first, second) = (of_roots(&strange), of_roots(&trusted));

        let (_session, rc) = dial_with(&first, &[]);
        assert_ne!(
            rc, Z_OK,
            "the first locator's roots do not vouch for the listener"
        );

        let mut cfg: z_owned_config_t = std::mem::zeroed();
        assert_eq!(z_config_default(&mut cfg), Z_OK);
        for endpoint in [&second, &first] {
            insert(
                &mut cfg,
                Z_CONFIG_CONNECT_KEY,
                &CString::new(endpoint.as_str()).unwrap(),
            );
        }
        let (mut client, rc) = open(cfg);
        assert_eq!(rc, Z_OK, "the second locator's own roots open the session");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&client, c"demo/from/client", &heard_by_listener),
            "a put reaches the listener over the second locator's channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut client);
        close_session(&mut listener);
    }
}

/// A dial whose locator turns mutual TLS on and names the client's chain and key presents them
/// to a listener that requires a client certificate, the session stating no TLS key, as the last
/// case of `tls_verify.sh` holds (`vendor/zenoh-pico/tests/tls_verify.sh` @
/// `run_test "$LOC_BASE#root_ca_certificate=$TESTDIR/ca.pem;enable_mtls=1;connect_private_key=`).
/// The CONTROL, its case before: a locator that turns mutual TLS on and names no client pair
/// does not open. Turned red by a locator's `enable_mtls` or `connect_*` keys left unread.
#[test]
fn a_dial_locators_mutual_tls_keys_present_its_client_certificate() {
    let _program = crate::programs::admit();
    unsafe { present_a_client_certificate_from(&Scratch::new("locator-mtls")) };
}

/// A dial whose locator names its material by three long paths opens as one of short paths does:
/// the paths are the config of its link, as zenoh-pico reads them
/// (`vendor/zenoh-pico/src/link/unicast/tls.c` @ `static _z_config_t _z_tls_merge_config(`), and
/// no part of the locator the session is held to a bound of. The directory alone is longer than
/// half that bound, so no two of the paths fit it. Turned red by an endpoint's row that holds the
/// keys of its material, whose open is refused as out of memory.
#[test]
fn a_dial_locator_of_long_material_paths_presents_its_client_certificate() {
    let _program = crate::programs::admit();
    let long = "d".repeat(wz_session_core::caps::MAX_LOCATOR_LEN / 2);
    unsafe { present_a_client_certificate_from(&Scratch::new(&long)) };
}

/// A dial whose locator names the roots and the client's chain and key by files of `scratch`
/// opens to a listener that requires a client certificate, and one that names no client pair does
/// not.
unsafe fn present_a_client_certificate_from(scratch: &Scratch) {
    unsafe {
        let in_an_hour = std::time::SystemTime::now() + Duration::from_secs(3600);
        let (server, server_key) = loopback_cert_key_pem_expiring_at(in_an_hour);
        let (client, client_key) = localhost_cert_key_pem();
        let port = free_port();
        let mut listener = listen_by(
            port,
            &[
                (
                    Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
                    base64_of(&server),
                ),
                (
                    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
                    base64_of(&server_key),
                ),
                (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"1".to_owned()),
                (
                    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
                    base64_of(&client),
                ),
            ],
        );
        let root = scratch.file("server.pem", &server);
        let mutual = format!(
            "tls/127.0.0.1:{port}#root_ca_certificate={};enable_mtls=1",
            root.to_str().unwrap()
        );

        let (_session, rc) = dial_with(&mutual, &[]);
        assert_ne!(rc, Z_OK, "mutual TLS with no client pair does not open");

        let chain = scratch.file("client.pem", &client);
        let private = scratch.file("client-key.pem", &client_key);
        let presenting = format!(
            "{mutual};connect_private_key={};connect_certificate={}",
            private.to_str().unwrap(),
            chain.to_str().unwrap()
        );
        let (mut dialer, rc) = dial_with(&presenting, &[]);
        assert_eq!(rc, Z_OK, "the locator's client pair is presented");
        let (heard_by_listener, mut listener_sub) = hearing(&listener);
        assert!(
            put_until_seen(&dialer, c"demo/from/client", &heard_by_listener),
            "a put of the dial reaches the listener over the mutual channel"
        );

        z_undeclare_subscriber(z_subscriber_move(&mut listener_sub));
        close_session(&mut dialer);
        close_session(&mut listener);
    }
}
