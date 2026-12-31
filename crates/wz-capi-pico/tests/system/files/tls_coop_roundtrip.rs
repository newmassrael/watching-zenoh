// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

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

use std::ffi::{CStr, CString};

use wz_capi_pico::result::{Z_EINVAL, Z_ERR_CONFIG_LOCATOR_INVALID};
use wz_capi_pico::{
    ZResult, Z_CONFIG_CONNECT_KEY, Z_CONFIG_LISTEN_KEY,
    Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY,
    Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_ENABLE_MTLS_KEY,
    Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
    Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
    Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
    Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY,
};
use wz_host_test_support::kept_port::KeptPort;
use wz_host_test_support::{localhost_cert_key_pem, named_cert_key_pem};

use crate::links::program_time::ProgramTime;
use crate::links::scratch::Scratch;
use crate::links::session::{a_put_reaches, base64_of, config, value, Opened, Subscriber};

/// What a dial of the listener carries, and what the listener's own puts do.
const FROM_CLIENT: &CStr = c"demo/from/client";
const FROM_LISTENER: &CStr = c"demo/from/listener";

/// A session that listens on a port of `127.0.0.1`, kept while it does.
struct Listener {
    session: Opened,
    port: KeptPort,
}

impl Listener {
    /// The locator `tls/<host>:<port>` of this listener.
    fn at(&self, host: &str) -> String {
        format!("tls/{host}:{}", self.port.port())
    }
}

/// A listener that presents the certificate `cert` and its key.
fn listen(time: &ProgramTime, cert: &str, key: &str) -> Listener {
    let keys = [
        (Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, base64_of(cert)),
        (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, base64_of(key)),
    ];
    listen_by(time, "", &keys)
}

/// A listener of the TLS keys `keys` states, whose locator ends in `own`, its own keys.
fn listen_by(time: &ProgramTime, own: &str, keys: &[(u8, CString)]) -> Listener {
    let port = KeptPort::take();
    let endpoint = format!("tls/127.0.0.1:{}{own}", port.port());
    let mut entries = vec![(Z_CONFIG_LISTEN_KEY, value(&endpoint))];
    entries.extend_from_slice(keys);
    let session = Opened::of(config(time, &entries), &endpoint);
    Listener { session, port }
}

/// The open of a dial to `listener` that trusts `root`, with the name check turned off as the stock
/// examples turn it off: the fixture's certificate names `localhost` and the dial an address.
fn dial(time: &ProgramTime, listener: &Listener, root: &str) -> Result<Opened, ZResult> {
    let root = base64_of(root);
    dial_by(
        time,
        listener,
        Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY,
        &root,
    )
}

/// [`dial`], its roots the ones the key `key` names as `root`.
fn dial_by(
    time: &ProgramTime,
    listener: &Listener,
    key: u8,
    root: &CStr,
) -> Result<Opened, ZResult> {
    let keys = [(key, root.to_owned()), name_check(c"false")];
    dial_with(time, &[&listener.at("127.0.0.1")], &keys)
}

/// The open of a dial to `endpoints`, inserted in that order, with the TLS keys `keys` states.
fn dial_with(
    time: &ProgramTime,
    endpoints: &[&str],
    keys: &[(u8, CString)],
) -> Result<Opened, ZResult> {
    let endpoints = endpoints.iter().map(|at| (Z_CONFIG_CONNECT_KEY, value(at)));
    let entries: Vec<_> = endpoints.chain(keys.iter().cloned()).collect();
    Opened::asked(config(time, &entries))
}

/// The session's name-check key, stated as `value`.
fn name_check(value: &CStr) -> (u8, CString) {
    (Z_CONFIG_TLS_VERIFY_NAME_ON_CONNECT_KEY, value.to_owned())
}

/// The session's roots, `pem`.
fn roots(pem: &str) -> (u8, CString) {
    (Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_BASE64_KEY, base64_of(pem))
}

/// The session of an open that must open, and is `what`.
fn opened(open: Result<Opened, ZResult>, what: &str) -> Opened {
    open.unwrap_or_else(|code| panic!("{what}: refused with {code}"))
}

/// An open that must be refused, because `why`.
fn refused(open: Result<Opened, ZResult>, why: &str) {
    assert!(open.is_err(), "opened, though {why}");
}

/// A put of `client` reaches `listener`.
fn carries(client: &Opened, listener: &Listener) {
    let hears = Subscriber::of(&listener.session, FROM_CLIENT);
    a_put_reaches(client, FROM_CLIENT, &[&hears]);
}

/// A put of each end reaches the other.
fn carries_each_way(client: &Opened, listener: &Listener) {
    carries(client, listener);
    let hears = Subscriber::of(client, FROM_LISTENER);
    a_put_reaches(&listener.session, FROM_LISTENER, &[&hears]);
}

#[test]
fn a_dial_that_trusts_the_listeners_certificate_opens_a_session_that_carries_a_put_each_way() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    // The listener's own certificate is the root the dial trusts.
    let client = opened(dial(&time, &listener, &cert), "the dial over tls/");
    carries_each_way(&client, &listener);
}

#[test]
fn a_dial_that_trusts_another_certificate_does_not_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let (stranger, _) = localhost_cert_key_pem();
    assert_ne!(cert, stranger, "the fixture makes a certificate of its own");
    let listener = listen(&time, &cert, &key);
    refused(
        dial(&time, &listener, &stranger),
        "the dial does not trust the chain",
    );
}

#[test]
fn the_path_keys_open_the_session_the_base64_keys_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-paths");
    let (cert, key) = localhost_cert_key_pem();
    let keys = [
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY,
            scratch.file("cert.pem", &cert),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_KEY,
            scratch.file("key.pem", &key),
        ),
    ];
    let listener = listen_by(&time, "", &keys);
    let root = scratch.file("root.pem", &cert);
    let client = opened(
        dial_by(
            &time,
            &listener,
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
            &root,
        ),
        "the dial with its roots read from a file",
    );
    carries_each_way(&client, &listener);
}

#[test]
fn a_path_that_names_an_empty_file_or_none_refuses_the_open() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-refused");
    let (cert, key) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let with_roots =
        |path: &CStr| dial_by(&time, &listener, Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY, path);

    refused(
        with_roots(&scratch.file("empty.pem", "")),
        "an empty roots file is malformed material, not no roots",
    );
    refused(
        with_roots(&scratch.absent("absent.pem")),
        "the roots file is not there",
    );
    // The CONTROL: the same dial with the file that holds the listener's certificate opens, so
    // the two refusals above are the files' and not the dial's.
    opened(
        with_roots(&scratch.file("root.pem", &cert)),
        "the dial with a readable roots file",
    );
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
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    refused(
        dial(&time, &listener, "\n"),
        "roots that hold no certificate are not none named",
    );
    opened(
        dial(&time, &listener, &cert),
        "CONTROL: the dial that trusts the listener",
    );
}

/// Roots given by a file and by a base64 value, of which one holds no certificate, refuse the open of
/// a dial whose listener the other one vouches for: opened, the session would verify its peers by
/// fewer authorities than its config names, and be told nothing of it. The CONTROL: the same dial
/// opens and carries a put once each of the two holds a certificate, so the refusal is the empty
/// one's.
#[test]
fn a_dial_does_not_open_on_the_one_of_its_two_roots_that_reads() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-one-root-reads");
    let (cert, key) = localhost_cert_key_pem();
    let (other, _) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let at = listener.at("127.0.0.1");
    let trusting = |file: &str, value: &str| {
        let by_file = (
            Z_CONFIG_TLS_ROOT_CA_CERTIFICATE_KEY,
            scratch.file("root.pem", file),
        );
        dial_with(
            &time,
            &[&at],
            &[by_file, roots(value), name_check(c"false")],
        )
    };
    const NOTE: &str = "a note, and no PEM";
    for (file, value, empty) in [
        (cert.as_str(), NOTE, "the base64 value"),
        (NOTE, cert.as_str(), "the file"),
    ] {
        assert_eq!(
            trusting(file, value).err(),
            Some(Z_EINVAL),
            "{empty} holds no certificate"
        );
    }
    for (file, value) in [(&cert, &other), (&other, &cert)] {
        let client = opened(trusting(file, value), "CONTROL: both hold a certificate");
        carries(&client, &listener);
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
    let time = ProgramTime::new();
    {
        let (cert, key) = localhost_cert_key_pem();
        let listener = listen(&time, &cert, &key);
        let at = listener.at("127.0.0.1");
        refused(
            dial_with(&time, &[&at], &[roots(&cert)]),
            "the certificate does not name the address dialled",
        );
        for off in [c"false", c"0", c"no"] {
            opened(
                dial_with(&time, &[&at], &[roots(&cert), name_check(off)]),
                "the dial with the name check turned off",
            );
        }
    }
    let (named, named_key) = named_cert_key_pem(&["localhost", "127.0.0.1"]);
    let listener = listen(&time, &named, &named_key);
    opened(
        dial_with(&time, &[&listener.at("127.0.0.1")], &[roots(&named)]),
        "the dial of an address the certificate names",
    );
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
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-dial-locator");
    let (cert, key) = localhost_cert_key_pem();
    let (stranger, _) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let at = listener.at("127.0.0.1");
    let session_keys = [roots(&stranger), name_check(c"false")];

    refused(
        dial_with(&time, &[&at], &session_keys),
        "the session's roots do not vouch for the listener",
    );
    let own = rooted(&at, &scratch.file("root.pem", &cert));
    let client = opened(
        dial_with(&time, &[&own], &session_keys),
        "the dial of the locator's roots",
    );
    carries(&client, &listener);
}

/// A `tls/` endpoint that states a key its link does not read refuses the open, to dial and to listen
/// on, with the code of a locator that cannot be read: the checks it states after such a key (the
/// listener's name, its root, a certificate of the client's) would be made by nobody, and a check
/// whose name is misspelt is one of nobody's too. What zenoh-pico makes of such a config is the cell
/// `z_open 0 scene-sealed-unread-key`. The CONTROLS: with no key of its own the dial opens by the session's
/// keys, and each check stated alone is made. Turned red by an open that passes over the key.
#[test]
fn a_tls_endpoint_that_states_a_key_its_link_does_not_read_opens_nothing() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let (stranger, _) = localhost_cert_key_pem();
    let presents = [
        (Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY, base64_of(&cert)),
        (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, base64_of(&key)),
    ];
    let listener = listen_by(&time, "", &presents);
    let at = listener.at("127.0.0.1");
    let by_the_sessions = [roots(&cert), name_check(c"false")];
    let other_root = format!("root_ca_certificate_base64={}", text(&base64_of(&stranger)));
    let dialled = |own: &str| dial_with(&time, &[&format!("{at}{own}")], &by_the_sessions);

    opened(dialled(""), "CONTROL: the dial by the session's keys");
    let mut unread = vec!["#verify_names_on_connect=true".to_owned()];
    for check in ["verify_name_on_connect=true", &other_root] {
        refused(dialled(&format!("#{check}")), "the check it states fails");
        unread.push(format!("#none=lo;{check}"));
        unread.push(format!("#{check};none=lo"));
    }
    for own in &unread {
        let code = dialled(own).err();
        assert_eq!(code, Some(Z_ERR_CONFIG_LOCATOR_INVALID), "{own}");
    }
    for own in ["#none=lo;enable_mtls=true", "#enable_mlts=true"] {
        let port = KeptPort::take();
        let endpoint = format!("tls/127.0.0.1:{}{own}", port.port());
        let mut entries = vec![(Z_CONFIG_LISTEN_KEY, value(&endpoint))];
        entries.extend_from_slice(&presents);
        let code = Opened::asked(config(&time, &entries)).err();
        assert_eq!(code, Some(Z_ERR_CONFIG_LOCATOR_INVALID), "{own}");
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
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-listen-locator");
    let (cert, key) = localhost_cert_key_pem();
    let own = format!(
        "#listen_certificate={};listen_private_key={}",
        text(&scratch.file("cert.pem", &cert)),
        text(&scratch.file("key.pem", &key))
    );
    let listener = listen_by(&time, &own, &[]);
    opened(
        dial(&time, &listener, &cert),
        "the dial to the locator's listener",
    );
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
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-locator-roots");
    {
        let (named, named_key) = named_cert_key_pem(&["localhost", "127.0.0.1"]);
        let listener = listen(&time, &named, &named_key);
        let at = listener.at("127.0.0.1");
        refused(dial_with(&time, &[&at], &[]), "the dial names no roots");
        let own = rooted(&at, &scratch.file("named.pem", &named));
        let client = opened(
            dial_with(&time, &[&own], &[]),
            "the dial of the locator's roots",
        );
        carries(&client, &listener);
    }
    let (cert, key) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let own = rooted(
        &listener.at("127.0.0.1"),
        &scratch.file("localhost.pem", &cert),
    );
    refused(
        dial_with(&time, &[&own], &[]),
        "the certificate does not name the address",
    );
    refused(
        dial_with(
            &time,
            &[&format!("{own};verify_name_on_connect=1")],
            &[name_check(c"false")],
        ),
        "the locator's check stands over the session's that turns it off",
    );
    for off in ["0", "false", "no"] {
        opened(
            dial_with(
                &time,
                &[&format!("{own};verify_name_on_connect={off}")],
                &[],
            ),
            "the dial whose locator turns the name check off",
        );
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
    let time = ProgramTime::new();
    {
        let (cert, key) = localhost_cert_key_pem();
        let listener = listen(&time, &cert, &key);
        refused(
            dial_with(&time, &[&listener.at("127.0.0.1")], &[roots(&cert)]),
            "the address is not a name the certificate holds",
        );
        let client = opened(
            dial_with(&time, &[&listener.at("localhost")], &[roots(&cert)]),
            "the dial of the name the certificate holds",
        );
        carries(&client, &listener);
    }
    let (other, other_key) = named_cert_key_pem(&["router.invalid"]);
    let listener = listen(&time, &other, &other_key);
    let at = listener.at("localhost");
    refused(
        dial_with(&time, &[&at], &[roots(&other)]),
        "the certificate is another host's",
    );
    opened(
        dial_with(&time, &[&at], &[roots(&other), name_check(c"false")]),
        "the dial whose name is not checked",
    );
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
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-one-address");
    let (cert, key) = localhost_cert_key_pem();
    let (stranger, _) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let strange = rooted(
        &listener.at("127.0.0.1"),
        &scratch.file("stranger.pem", &stranger),
    );
    let by_address = format!("{strange};verify_name_on_connect=0");
    let by_name = rooted(
        &listener.at("localhost"),
        &scratch.file("listener.pem", &cert),
    );
    refused(
        dial_with(&time, &[&by_address], &[]),
        "the first locator's roots do not vouch for the listener",
    );
    let client = opened(
        dial_with(&time, &[&by_address, &by_name], &[]),
        "the dial of both locators, by the second's roots",
    );
    carries(&client, &listener);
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
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-one-text");
    let (cert, key) = localhost_cert_key_pem();
    let (stranger, _) = localhost_cert_key_pem();
    let listener = listen(&time, &cert, &key);
    let of_roots = |name: &str, pem: &str| {
        let own = rooted(&listener.at("127.0.0.1"), &scratch.file(name, pem));
        format!("{own};verify_name_on_connect=0")
    };
    let first = of_roots("stranger.pem", &stranger);
    let second = of_roots("listener.pem", &cert);
    refused(
        dial_with(&time, &[&first], &[]),
        "the first locator's roots do not vouch for the listener",
    );
    let client = opened(
        dial_with(&time, &[&second, &first], &[]),
        "the dial of both locators, by the second's roots",
    );
    carries(&client, &listener);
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
    let time = ProgramTime::new();
    present_a_client_certificate_from(&time, &Scratch::new("tls-locator-mtls"));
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
    let time = ProgramTime::new();
    let long = "d".repeat(wz_session_core::caps::MAX_LOCATOR_LEN / 2);
    present_a_client_certificate_from(&time, &Scratch::new(&long));
}

/// A dial and a listener whose mutual TLS the sessions' configs alone state, every key before the
/// endpoint and then every key after it, open and carry a put each way, and so does a dial that
/// states `enable_mtls` as no to a listener that asks for no certificate. Turned red by a value of
/// `Z_CONFIG_TLS_ENABLE_MTLS_KEY`, a key of the connect key's bucket, read as an endpoint.
#[test]
fn mutual_tls_of_the_sessions_keys_opens_whichever_of_them_and_the_endpoint_is_stated_first() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (server, server_key) = localhost_cert_key_pem();
    let (client, client_key) = localhost_cert_key_pem();
    let mutual = |on: &CStr| (Z_CONFIG_TLS_ENABLE_MTLS_KEY, on.to_owned());
    let listens = [
        mutual(c"true"),
        (
            Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
            base64_of(&client_key),
        ),
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            base64_of(&server),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            base64_of(&server_key),
        ),
        roots(&client),
    ];
    let dials = [
        mutual(c"true"),
        (
            Z_CONFIG_TLS_CONNECT_CERTIFICATE_BASE64_KEY,
            base64_of(&client),
        ),
        (
            Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY,
            base64_of(&client_key),
        ),
        roots(&server),
        name_check(c"false"),
    ];
    let open = |endpoint: (u8, CString), keys: &[(u8, CString)], keys_first: bool| {
        let mut entries = keys.to_vec();
        entries.insert(if keys_first { keys.len() } else { 0 }, endpoint);
        Opened::asked(config(&time, &entries))
    };
    for keys_first in [true, false] {
        let port = KeptPort::take();
        let at = format!("tls/127.0.0.1:{}", port.port());
        let session = opened(
            open((Z_CONFIG_LISTEN_KEY, value(&at)), &listens, keys_first),
            "the listener of mutual TLS",
        );
        let listener = Listener { session, port };
        let dialer = opened(
            open((Z_CONFIG_CONNECT_KEY, value(&at)), &dials, keys_first),
            "the dial of mutual TLS",
        );
        carries_each_way(&dialer, &listener);

        let asks_none = listen(&time, &server, &server_key);
        let at = asks_none.at("127.0.0.1");
        let one_way = [mutual(c"false"), roots(&server), name_check(c"false")];
        let dialer = opened(
            open((Z_CONFIG_CONNECT_KEY, value(&at)), &one_way, keys_first),
            "the dial that states mutual TLS as no",
        );
        carries(&dialer, &asks_none);
    }
}

/// The chain file of `cert` named `times` times over: a chain as long as an authority's of several
/// certificates, whose end is `cert`.
fn repeated(cert: &str, times: usize) -> String {
    format!("{}\n", cert.trim_end()).repeat(times)
}

/// The keys of a listener that presents the chain of the file `chain`, and of a dial that presents it
/// under mutual TLS to a listener of `cert`, both ends of the key `key`.
fn presenting(chain: &CStr, cert: &str, key: &str) -> [Vec<(u8, CString)>; 2] {
    let mutual = || (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"true".to_owned());
    let listens = vec![
        (Z_CONFIG_TLS_LISTEN_CERTIFICATE_KEY, chain.to_owned()),
        (Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY, base64_of(key)),
        roots(cert),
        mutual(),
    ];
    let dials = vec![
        (Z_CONFIG_TLS_CONNECT_CERTIFICATE_KEY, chain.to_owned()),
        (Z_CONFIG_TLS_CONNECT_PRIVATE_KEY_BASE64_KEY, base64_of(key)),
        roots(cert),
        mutual(),
        name_check(c"false"),
    ];
    [listens, dials]
}

/// A listener and a dial of mutual TLS that each present a chain of several certificates open a
/// session that carries a put each way: a chain of an authority's intermediates is longer than a
/// short message of the handshake. Turned red by a channel that sends no message past 1,500 bytes.
#[test]
fn a_chain_of_several_certificates_is_presented_by_the_listener_and_the_dial() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let scratch = Scratch::new("tls-chain-of-six");
    let chain = scratch.file("chain.pem", &repeated(&cert, 6));
    let [listens, dials] = presenting(&chain, &cert, &key);
    let listener = listen_by(&time, "", &listens);
    let dialer = opened(
        dial_with(&time, &[&listener.at("127.0.0.1")], &dials),
        "the dial that presents a chain of six",
    );
    carries_each_way(&dialer, &listener);
}

/// A chain longer than one message of the handshake, which no peer could be presented, refuses the
/// open of a listener and of a dial under mutual TLS with the code of material that makes no
/// channel, where the open would come up and every handshake after it fail. Turned red by a chain
/// that is not measured as it is read.
#[cfg(feature = "tls-mbedtls")]
#[test]
fn a_chain_no_message_holds_refuses_the_open_of_either_end() {
    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let (cert, key) = localhost_cert_key_pem();
    let scratch = Scratch::new("tls-chain-too-long");
    let chain = scratch.file("chain.pem", &repeated(&cert, 64));
    let [listens, dials] = presenting(&chain, &cert, &key);
    for (role, keys) in [
        (Z_CONFIG_LISTEN_KEY, listens),
        (Z_CONFIG_CONNECT_KEY, dials),
    ] {
        let port = KeptPort::take();
        let mut entries = vec![(role, value(&format!("tls/127.0.0.1:{}", port.port())))];
        entries.extend(keys);
        let code = Opened::asked(config(&time, &entries)).err();
        assert_eq!(code, Some(wz_capi_pico::result::Z_EINVAL), "key {role:#x}");
    }
}

/// The text of a value this file made.
/// An open the listener refuses for the client's certificate, one of another authority or none, is
/// told as the secure channel's end: the listener closes behind its alert, whichever write of the
/// dial's finds it closed, of the TLS handshake or of the session's open behind it. Turned red by a
/// dial that ends for that write with the alert unread (`TlsStream::told_by_peer`), and by a link
/// lost for the write alone (`StreamFlow::end_with`).
///
/// Over Mbed TLS alone: a listener over rustls closes with no alert sent, so its peer is told of the
/// close.
#[cfg(all(feature = "call-cause", feature = "link-tcp", feature = "tls-mbedtls"))]
#[test]
fn an_open_refused_for_its_certificate_tells_the_channel_that_ended() {
    use super::call_cause::{record, stand_ins};
    use wz_capi_pico::link_cause::ZEXT_LINK_CAUSE_SECURE;

    let _program = crate::programs::admit();
    let time = ProgramTime::new();
    let scratch = Scratch::new("tls-refused-certificate");
    let (server, server_key) = named_cert_key_pem(&["localhost", "127.0.0.1"]);
    let (trusted, _) = localhost_cert_key_pem();
    let (stranger, stranger_key) = localhost_cert_key_pem();
    let keys = [
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            base64_of(&server),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            base64_of(&server_key),
        ),
        (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"1".to_owned()),
        roots(&trusted),
    ];
    let listener = listen_by(&time, "", &keys);
    let none = rooted(
        &listener.at("127.0.0.1"),
        &scratch.file("server.pem", &server),
    );
    let other = format!(
        "{none};enable_mtls=1;connect_private_key={};connect_certificate={}",
        text(&scratch.file("stranger-key.pem", &stranger_key)),
        text(&scratch.file("stranger.pem", &stranger))
    );
    let mut told = Vec::new();
    for mode in stand_ins::MODES {
        for (presents, at) in [("none", &none), ("another's", &other)] {
            for within in [None, Some(c"1500")] {
                let (code, _refused) = stand_ins::open(mode, at, within);
                told.push((mode, presents, within, code != 0, record().kind));
            }
        }
    }
    let right: Vec<_> = (told.iter())
        .map(|&(mode, presents, within, _, _)| {
            (mode, presents, within, true, ZEXT_LINK_CAUSE_SECURE)
        })
        .collect();
    assert_eq!(told, right);
}

fn text(value: &CStr) -> &str {
    value.to_str().expect("a UTF-8 path")
}

/// The locator `at` with the roots of the file `roots` its own.
fn rooted(at: &str, roots: &CStr) -> String {
    format!("{at}#root_ca_certificate={}", text(roots))
}

/// A dial whose locator names the roots and the client's chain and key by files of `scratch`
/// opens to a listener that requires a client certificate, and one that names no client pair does
/// not.
fn present_a_client_certificate_from(time: &ProgramTime, scratch: &Scratch) {
    let (server, server_key) = named_cert_key_pem(&["localhost", "127.0.0.1"]);
    let (client, client_key) = localhost_cert_key_pem();
    let keys = [
        (
            Z_CONFIG_TLS_LISTEN_CERTIFICATE_BASE64_KEY,
            base64_of(&server),
        ),
        (
            Z_CONFIG_TLS_LISTEN_PRIVATE_KEY_BASE64_KEY,
            base64_of(&server_key),
        ),
        (Z_CONFIG_TLS_ENABLE_MTLS_KEY, c"1".to_owned()),
        roots(&client),
    ];
    let listener = listen_by(time, "", &keys);
    let rooted = rooted(
        &listener.at("127.0.0.1"),
        &scratch.file("server.pem", &server),
    );
    let mutual = format!("{rooted};enable_mtls=1");
    refused(
        dial_with(time, &[&mutual], &[]),
        "mutual TLS is asked with no client pair",
    );
    let presenting = format!(
        "{mutual};connect_private_key={};connect_certificate={}",
        text(&scratch.file("client-key.pem", &client_key)),
        text(&scratch.file("client.pem", &client))
    );
    let dialer = opened(
        dial_with(time, &[&presenting], &[]),
        "the dial that presents the locator's client pair",
    );
    carries(&dialer, &listener);
}
