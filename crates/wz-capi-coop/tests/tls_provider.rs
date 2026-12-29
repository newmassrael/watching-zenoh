// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The `tls/` provider of the cooperative engine on a host (`wz_capi_coop::tls::HostTls`, step T4
//! of L6 in `docs/capi-pico-on-coop-engine.md`): the dial and the listen a stack is given, made
//! from the PEM material a C ABI's config resolved. Each end is a provider, the server on this
//! thread and the client on one of its own, so what is held is that the PEM a config states makes
//! a working channel in both roles and that a config that cannot make one says so.
//!
//! What is held: a chain-verified dial reaches a listener that presents its chain, and both
//! carry bytes; under mutual TLS the listener takes a client whose chain its roots vouch for and
//! none else, and a dial that should present a chain and has none does not connect; a dial that
//! does not trust the listener's root is refused; a config with no material carries no `tls/`
//! link, and a half listener or a mutual listener without roots is a typed error; the time of
//! each dial is stated to the roots, so a certificate that lapsed since they were made is refused;
//! and one set of roots is made for each distinct PEM. (That an identity is made once for each
//! distinct chain and key is the same rule, and is not observable from outside the module.)
//!
//! The system layer (`docs/deterministic-tests.md` section 4): the host's sockets carry the
//! channel. A wait waits for its event and [`STALL`] only names one that never comes; that the
//! listener took nothing for a refused peer is read once that peer's dial has ended, as the
//! first connection the listener yields after it being a trusted client's, never as a while in
//! which none came.
#![cfg(feature = "tls-mbedtls")]

use wz_test_panics as _;

#[path = "../../wz-tls-mbedtls/tests/common/mod.rs"]
mod common;

use std::thread;
use std::time::{Duration, Instant};

use rcgen::ExtendedKeyUsagePurpose;

use common::{library, Authority, End};
use wz_capi_coop::tls::{HostTls, HostTlsError};
use wz_platform::tls_material::CapiTlsConfig;
use wz_runtime_coop::stream_link::{StreamDial, StreamListen, StreamSocket};
use wz_runtime_posix::host;
use wz_session_core::transport_refusal::LinkOpenError;

const LOOPBACK: [u8; 4] = [127, 0, 0, 1];

/// `port` on the IPv4 loopback.
fn at(port: u16) -> std::net::SocketAddr {
    std::net::SocketAddr::from((LOOPBACK, port))
}
const ACCEPT_MS: u64 = 5_000;
/// How long a wait for an event of the host may run before the test names it stalled: a guard
/// against a hang, never a verdict.
const STALL: Duration = Duration::from_secs(10);
/// September 2020, inside the year the lapsed certificate below was valid for.
const WITHIN_2020: i64 = 1_600_000_000;

type Provider = HostTls<host::TcpDial, host::Clock>;
type Stream = <Provider as StreamDial>::Stream;
type Listener = <Provider as StreamDial>::Listener;

/// Why a client's ping was carried no answer it can read: its dial was refused, or the stream it
/// was handed refused the ping. Under TLS 1.3 a client's dial completes before the listener has
/// judged the chain the client presented, so a listener that refuses it closes a channel the
/// client already holds, and whether that close meets the client's ping or its read for the answer
/// is not a fact the protocol fixes: both are the listener's refusal.
#[derive(Debug)]
enum Unanswered {
    Dial(LinkOpenError),
    Write(<Stream as StreamSocket>::Error),
}

fn bytes(pem: std::ffi::CString) -> Vec<u8> {
    pem.as_bytes().to_vec()
}

/// What a dialing config states: the roots it verifies the server against, and under mutual TLS
/// the chain it presents.
fn dial_config(roots: &Authority, client: Option<&End>, mutual: bool) -> CapiTlsConfig {
    CapiTlsConfig {
        root_ca_pem: Some(bytes(roots.root_pem())),
        connect_cert_pem: client.map(|c| bytes(c.chain_pem())),
        connect_key_pem: client.map(|c| bytes(c.key_pem()).into()),
        require_client_auth: mutual,
        ..CapiTlsConfig::default()
    }
}

/// What a listening config states: the chain it presents and, under mutual TLS, the roots that
/// vouch for a client.
fn listen_config(server: &End, client_roots: Option<&Authority>) -> CapiTlsConfig {
    CapiTlsConfig {
        listen_cert_pem: Some(bytes(server.chain_pem())),
        listen_key_pem: Some(bytes(server.key_pem()).into()),
        root_ca_pem: client_roots.map(|a| bytes(a.root_pem())),
        require_client_auth: client_roots.is_some(),
        ..CapiTlsConfig::default()
    }
}

fn provider(config: &CapiTlsConfig) -> Provider {
    Provider::from_config(host::TcpDial::DEFAULT, config, ACCEPT_MS, &host::Clock)
        .unwrap_or_else(|e| panic!("the config makes a provider: {e}"))
}

/// Bind a listener on a port the stack picks, and the port.
fn bind(config: &CapiTlsConfig) -> (Provider, Listener, u16) {
    let server = provider(config);
    let listener = server
        .listen(at(0))
        .unwrap_or_else(|e| panic!("the listener binds: {e:?}"));
    let port = listener.local().port();
    (server, listener, port)
}

/// The connection the listener yields next; the accept advances the handshake and never blocks,
/// so it is asked again.
fn accept(listener: &Listener) -> Stream {
    let deadline = Instant::now() + STALL;
    loop {
        match listener.accepted() {
            Ok(Some(stream)) => return stream,
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(e) => panic!("the listener broke: {e:?}"),
        }
        assert!(
            Instant::now() < deadline,
            "stalled waiting for a connection"
        );
    }
}

/// The next `len` bytes of `stream`, or `None` once its peer closed it before they came.
fn read_exactly(stream: &mut Stream, len: usize) -> Option<Vec<u8>> {
    let deadline = Instant::now() + STALL;
    let mut got = Vec::new();
    let mut buf = [0u8; 64];
    while got.len() < len {
        assert!(Instant::now() < deadline, "stalled waiting for {len} bytes");
        let want = (len - got.len()).min(buf.len());
        match stream.try_read(&mut buf[..want]) {
            Ok(Some(0)) | Err(_) => return None,
            Ok(Some(n)) => got.extend_from_slice(&buf[..n]),
            Ok(None) => stream.wait_readable(10),
        }
    }
    Some(got)
}

/// Advance the listener's handshakes until `peer`, a refused dial, has ended: it yields no
/// connection meanwhile.
fn takes_nothing_until_ended<T>(listener: &Listener, peer: &thread::JoinHandle<T>, what: &str) {
    let deadline = Instant::now() + STALL;
    while !peer.is_finished() {
        assert!(
            Instant::now() < deadline,
            "stalled waiting for {what} to end"
        );
        match listener.accepted() {
            Ok(Some(_)) => panic!("the listener took a connection of {what}"),
            Ok(None) => thread::sleep(Duration::from_millis(2)),
            Err(e) => panic!("the listener broke: {e:?}"),
        }
    }
}

/// Once a refused peer's dial has ended, a client under `trusted` pings: the first connection the
/// listener yields is that client's, so none was yielded for the refused one.
fn first_taken_is_trusted(listener: &Listener, trusted: CapiTlsConfig, port: u16) {
    let client = ping(trusted, port);
    assert_eq!(
        pong(listener),
        Some(b"ping".to_vec()),
        "the first connection the listener yields is the trusted client's"
    );
    assert_eq!(carried(client.join().expect("thread")), b"pong".to_vec());
}

/// A client on a thread of its own: dial `port` under `config`, say ping, and report what came
/// back (nothing when the peer closed the channel before it answered), or why the ping was carried
/// no answer ([`Unanswered`]).
fn ping(config: CapiTlsConfig, port: u16) -> thread::JoinHandle<Result<Vec<u8>, Unanswered>> {
    thread::spawn(move || {
        let client = provider(&config);
        let mut stream = client.dial(at(port)).map_err(Unanswered::Dial)?;
        stream.write_all(b"ping").map_err(Unanswered::Write)?;
        Ok(read_exactly(&mut stream, 4).unwrap_or_default())
    })
}

/// The answer a client whose ping must be carried read: its dial connected and the stream took
/// its ping, or the test fails naming which did not.
fn carried(pinged: Result<Vec<u8>, Unanswered>) -> Vec<u8> {
    match pinged {
        Ok(answer) => answer,
        Err(Unanswered::Dial(refused)) => panic!("the dial connects: {refused:?}"),
        Err(Unanswered::Write(refused)) => panic!("the stream takes the ping: {refused:?}"),
    }
}

/// The server's half of [`ping`]: take the next connection and answer. `None` when its peer
/// closed it before it said anything.
fn pong(listener: &Listener) -> Option<Vec<u8>> {
    let mut stream = accept(listener);
    let got = read_exactly(&mut stream, 4)?;
    stream.write_all(b"pong").expect("the stream takes bytes");
    Some(got)
}

#[test]
fn a_dial_verifies_the_listeners_chain_and_both_carry_bytes() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (_server, listener, port) = bind(&listen_config(&server, None));

    let client = ping(dial_config(&authority, None, false), port);
    assert_eq!(
        pong(&listener),
        Some(b"ping".to_vec()),
        "the listener took it"
    );
    assert_eq!(carried(client.join().expect("thread")), b"pong".to_vec());
}

#[test]
fn under_mutual_tls_the_listener_takes_a_vouched_client_and_none_else() {
    let _library = library();
    let authority = Authority::new();
    let stranger = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let vouched = authority.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let unvouched = stranger.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let (_server, listener, port) = bind(&listen_config(&server, Some(&authority)));

    // A client whose chain the listener's roots vouch for.
    let client = ping(dial_config(&authority, Some(&vouched), true), port);
    assert_eq!(
        pong(&listener),
        Some(b"ping".to_vec()),
        "the vouched client is taken"
    );
    assert_eq!(carried(client.join().expect("thread")), b"pong".to_vec());

    // A client whose chain they do not: the listener yields no connection for it while its dial
    // runs, nor after, and its ping is never answered, whether the listener's close met the ping
    // or the read for the answer (`Unanswered`).
    let client = ping(dial_config(&authority, Some(&unvouched), true), port);
    takes_nothing_until_ended(&listener, &client, "the client the roots do not vouch for");
    let answered = client.join().expect("thread");
    assert!(
        !matches!(&answered, Ok(pong) if !pong.is_empty()),
        "a client the roots do not vouch for is not answered: {answered:?}"
    );
    first_taken_is_trusted(
        &listener,
        dial_config(&authority, Some(&vouched), true),
        port,
    );
}

#[test]
fn a_dial_that_should_present_a_chain_and_has_none_does_not_connect() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (_server, listener, port) = bind(&listen_config(&server, Some(&authority)));

    // Mutual TLS is on and no pair was given: the channel never connects, rather than
    // degrading to one-way TLS.
    let client = ping(dial_config(&authority, None, true), port);
    takes_nothing_until_ended(&listener, &client, "the dial with no chain");
    let refused = client.join().expect("thread");
    assert!(
        matches!(refused, Err(Unanswered::Dial(LinkOpenError::Unsupported))),
        "a mutual dial with no chain: {refused:?}"
    );
    let vouched = authority.issue(ExtendedKeyUsagePurpose::ClientAuth);
    first_taken_is_trusted(
        &listener,
        dial_config(&authority, Some(&vouched), true),
        port,
    );
}

#[test]
fn a_dial_that_does_not_trust_the_listeners_root_is_refused() {
    let _library = library();
    let authority = Authority::new();
    let stranger = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (_server, listener, port) = bind(&listen_config(&server, None));

    let client = ping(dial_config(&stranger, None, false), port);
    takes_nothing_until_ended(&listener, &client, "the dial that refused the chain");
    let refused = client.join().expect("thread");
    assert!(
        matches!(refused, Err(Unanswered::Dial(_))),
        "a stranger's root: {refused:?}"
    );
    first_taken_is_trusted(&listener, dial_config(&authority, None, false), port);
}

#[test]
fn a_config_with_no_material_carries_no_tls_link() {
    let _library = library();
    let none = provider(&CapiTlsConfig::default());
    assert!(!none.carries_any());
    assert!(matches!(none.dial(at(1)), Err(LinkOpenError::Unsupported)));
    assert!(matches!(
        none.listen(at(0)),
        Err(LinkOpenError::Unsupported)
    ));

    // Roots alone dial and do not listen; a chain and key alone listen and do not dial.
    let authority = Authority::new();
    let dial_only = provider(&dial_config(&authority, None, false));
    assert!(dial_only.carries_any());
    assert!(matches!(
        dial_only.listen(at(0)),
        Err(LinkOpenError::Unsupported)
    ));
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let listen_only = provider(&listen_config(&server, None));
    assert!(matches!(
        listen_only.dial(at(1)),
        Err(LinkOpenError::Unsupported)
    ));
}

#[test]
fn a_config_that_cannot_make_a_channel_is_a_typed_error() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);

    // A chain without its key.
    let half = CapiTlsConfig {
        listen_cert_pem: Some(bytes(server.chain_pem())),
        ..CapiTlsConfig::default()
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &half, ACCEPT_MS, &host::Clock).err();
    assert!(
        matches!(refused, Some(HostTlsError::Config(_))),
        "half a listener: {refused:?}"
    );

    // Mutual TLS on a listener with nothing to vouch for a client by.
    let no_roots = CapiTlsConfig {
        require_client_auth: true,
        ..listen_config(&server, None)
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &no_roots, ACCEPT_MS, &host::Clock).err();
    assert!(
        matches!(refused, Some(HostTlsError::Config(_))),
        "a mutual listener without roots: {refused:?}"
    );

    // A key that is not the chain's own is the library's refusal, where it is read.
    let other = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let crossed = CapiTlsConfig {
        listen_key_pem: Some(bytes(other.key_pem()).into()),
        ..listen_config(&server, None)
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &crossed, ACCEPT_MS, &host::Clock).err();
    assert!(
        matches!(refused, Some(HostTlsError::Tls(_))),
        "a key that is not the chain's: {refused:?}"
    );

    // Roots of an algorithm the library is built without are refused by its name.
    let ed25519 = rcgen::KeyPair::generate_for(&rcgen::PKCS_ED25519).expect("a key");
    let strange = rcgen::CertificateParams::new(Vec::new())
        .and_then(|params| params.self_signed(&ed25519))
        .expect("a root");
    let unread = CapiTlsConfig {
        root_ca_pem: Some(strange.pem().into_bytes()),
        ..CapiTlsConfig::default()
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &unread, ACCEPT_MS, &host::Clock).err();
    assert_eq!(
        refused.map(|refused| refused.to_string()).as_deref(),
        Some(
            "tls material: the roots a peer is held to: certificate 1 is signed with \
             Ed25519 (1.3.101.112), which this build does not read"
        )
    );
    // And a chain this end presents alike.
    let unread = CapiTlsConfig {
        listen_cert_pem: Some(strange.pem().into_bytes()),
        ..listen_config(&server, None)
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &unread, ACCEPT_MS, &host::Clock).err();
    assert!(
        matches!(&refused, Some(HostTlsError::Material(unread)) if !unread.of_roots),
        "a chain of an unknown algorithm: {refused:?}"
    );

    // A PEM is a C string to the library, so a NUL in one is refused and not truncated.
    let nul = CapiTlsConfig {
        root_ca_pem: Some(b"-----BEGIN CERTIFICATE-----\0".to_vec()),
        ..CapiTlsConfig::default()
    };
    let refused =
        Provider::from_config(host::TcpDial::DEFAULT, &nul, ACCEPT_MS, &host::Clock).err();
    assert!(
        matches!(refused, Some(HostTlsError::Config(_))),
        "a PEM with a NUL: {refused:?}"
    );
}

#[test]
fn the_time_of_each_dial_is_stated_to_the_roots() {
    let _library = library();
    let authority = Authority::new();
    let lapsed = authority.issue_valid(ExtendedKeyUsagePurpose::ServerAuth, Some((2020, 2021)));
    let (_server, listener, port) = bind(&listen_config(&lapsed, None));

    // The roots were made in 2020 as far as the library is told. Were the dial not to state the
    // time before it connects, this certificate would be taken for as long as the program lives.
    let config = dial_config(&authority, None, false);
    let client = thread::spawn(move || {
        let client = provider(&config);
        client
            .dial_roots()
            .expect("a dial has roots")
            .set_now(Some(WITHIN_2020));
        client.dial(at(port)).map(|_| ())
    });
    takes_nothing_until_ended(
        &listener,
        &client,
        "the dial over a certificate that lapsed",
    );
    let refused = client.join().expect("thread");
    assert!(refused.is_err(), "a certificate that lapsed: {refused:?}");
}

#[test]
fn one_set_of_roots_is_made_for_each_distinct_pem() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let first = provider(&dial_config(&authority, None, false));
    let second = provider(&dial_config(&authority, None, false));
    assert!(
        std::ptr::eq(first.dial_roots().unwrap(), second.dial_roots().unwrap()),
        "the same bundle lends the same roots"
    );
    let other = Authority::new();
    let third = provider(&dial_config(&other, None, false));
    assert!(
        !std::ptr::eq(first.dial_roots().unwrap(), third.dial_roots().unwrap()),
        "another bundle makes its own"
    );

    // The roots a listener checks a client against are the same kind of value, and the same rule.
    let config = listen_config(&server, Some(&authority));
    let a = provider(&config);
    let b = provider(&config);
    assert!(std::ptr::eq(
        a.listen_roots().unwrap(),
        b.listen_roots().unwrap()
    ));
}

/// A dial begun without waiting (`StreamDial::dial_started`, the way the cooperative engine dials)
/// is the provider's channel too: it completes its handshake with the listener while the two are
/// asked in turn on one thread, neither waiting on the other, and carries bytes once made; a
/// provider with no roots refuses a begun dial as it refuses a waiting one.
#[test]
fn a_begun_dial_meets_the_listener_on_one_thread_and_no_roots_refuse_it() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (_server, listener, port) = bind(&listen_config(&server, None));
    let client = provider(&dial_config(&authority, None, false));
    let mut dialled = client.dial_started(at(port)).expect("the dial begins");

    let deadline = Instant::now() + STALL;
    let mut made = false;
    let mut accepted = None;
    while !made || accepted.is_none() {
        assert!(Instant::now() < deadline, "stalled: the two ends never met");
        if !made {
            made = dialled.connected().expect("the listener's chain verifies");
        }
        if accepted.is_none() {
            accepted = listener.accepted().expect("the listener is sound");
        }
        thread::sleep(Duration::from_millis(1));
    }
    let mut accepted = accepted.expect("the connection the listener took");
    dialled.write_all(b"ping").expect("the stream takes bytes");
    assert_eq!(read_exactly(&mut accepted, 4), Some(b"ping".to_vec()));

    let no_roots = provider(&listen_config(&server, None));
    assert!(matches!(
        no_roots.dial_started(at(port)),
        Err(LinkOpenError::Unsupported)
    ));
}

/// A listener tells the node's event log of a connection it took and ended without a stream
/// (`event-ring`): bytes that are no handshake are dropped, and one event of the library's source
/// for a dropped handshake follows, whose first integer says the failure was neither a stall nor a
/// want of room and whose second is the channel's own code, which a failed handshake has. The log
/// is read from its end as it stood, and the library is held, so no other test's handshake is read.
/// The process's instruments are opened over the host's pages first, as an ABI's first object
/// opens them.
#[cfg(feature = "event-ring")]
#[test]
fn a_connection_that_is_no_handshake_is_dropped_and_the_event_log_is_told() {
    use std::io::Write;

    use wz_node_time::observation::events::{
        self, Read, LEVEL_LIBRARY, SOURCE_TLS_HANDSHAKE_DROPPED, TLS_DROP_OTHER,
    };

    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let (_server, listener, port) = bind(&listen_config(&server, None));

    wz_node_time::instruments::open_on_host_pages().expect("the process's instruments open");
    let read = |cursor: &mut u64, args: &mut [u64]| {
        events::read(cursor, args).expect("the log is open and nothing lets it go")
    };
    let mut cursor = 0u64;
    let mut args = [0u64; 4];
    while read(&mut cursor, &mut args) != Read::Empty {}

    let mut junk = std::net::TcpStream::connect(at(port)).expect("the port accepts");
    junk.write_all(&[b'G'; 200]).expect("the bytes leave");

    let deadline = Instant::now() + STALL;
    let mut told = None;
    while told.is_none() {
        assert!(
            Instant::now() < deadline,
            "stalled waiting for the event log to be told of the dropped connection"
        );
        match listener.accepted() {
            Ok(None) => {}
            Ok(Some(_)) => panic!("bytes that are no handshake made a stream"),
            Err(e) => panic!("the listener broke: {e:?}"),
        }
        match read(&mut cursor, &mut args) {
            Read::Record {
                level,
                arg_count,
                source,
                ..
            } if source == SOURCE_TLS_HANDSHAKE_DROPPED => {
                assert_eq!(level, LEVEL_LIBRARY);
                assert_eq!(arg_count, 2, "why, and the channel's code");
                told = Some([args[0], args[1]]);
            }
            Read::Record { .. } | Read::Lost { .. } => {}
            Read::Empty => thread::sleep(Duration::from_millis(2)),
        }
    }
    let [why, code] = told.expect("the loop ends once the event log was told");
    assert_eq!(why, TLS_DROP_OTHER);
    assert_ne!(code, 0, "a failed handshake has the channel's code");
    drop(junk);
}
