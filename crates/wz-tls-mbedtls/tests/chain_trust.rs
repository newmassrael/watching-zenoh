// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The channel's chain trust policy against rustls 0.23, the TLS stack zenohd 1.10.2 links: a
//! certificate authority issues the end certificates, and each end answers "who is the peer" by
//! verifying the chain against the authority's root instead of pinning the key's zid.
//!
//! What a pico `tls/` link does is what a client does here (`root_ca_certificate`, a name check
//! only when it is asked for, a client certificate only under mutual TLS), so the tests state
//! each of those: the chain verifies, the root must be the right one, the name must be covered
//! when one is given, the dates are held to the time the caller supplies, mutual TLS refuses a
//! client without a certificate of the authority's, and the server role presents a chain a rustls
//! client verifies.
//!
//! These drive the session itself, over a connection in memory whose calls wait for the peer; the
//! stream, dial and listener built on it are `stream_policy.rs`. The channel runs here, so this
//! links the library `vendored` builds.
#![cfg(feature = "vendored")]

use wz_test_panics as _;

mod common;
#[path = "common/memory.rs"]
mod memory;

use std::ffi::CString;

use rcgen::ExtendedKeyUsagePurpose;

use common::{client_config, library, server_config, Authority, End, NOW_UNIX};
use memory::{Network, Served, Wire};
use wz_tls_mbedtls::channel::{
    arena_peak, Identity, Io, Role, ServerName, Session, Step, TlsError, Transport, Trust, Zid,
};

/// The longest message of the handshake this build sends (`MBEDTLS_SSL_OUT_CONTENT_LEN`,
/// `config/wz_tls_mbedtls_config.h`): a host's, or a device's.
const MESSAGE_MAX: usize = if cfg!(feature = "rsa") { 16_383 } else { 1_500 };

/// What a client that verifies a two-link chain (root, end) with a name check may take from the
/// arena, in bytes, the one send buffer of its session in it. Measured on the pinned Mbed TLS at
/// 23,398 on a device's build and 43,990 on a host's. A verification that grows past this is a
/// failing test, not a late surprise on a device whose arena is its whole budget. Turned red by a
/// copy of the send buffer made to encrypt a record (`MBEDTLS_PSA_ASSUME_EXCLUSIVE_BUFFERS`).
const CHAIN_CLIENT_ARENA: usize = (26 << 10) - 1_500 + MESSAGE_MAX + CURVE_NUMBERS;

/// What a host's curves work on in the arena while a signature or an exchange is made: their code
/// is the library's general one, whose big numbers are allocated, where a device's driver of the
/// one curve allocates nothing (`MBEDTLS_PSA_P256M_DRIVER_ENABLED`, `config/wz_tls_crypto_config.h`).
const CURVE_NUMBERS: usize = if cfg!(feature = "rsa") { 4 << 10 } else { 0 };

/// The IPv4 loopback as the address a client dialled.
const LOOPBACK: ServerName<'static> =
    ServerName::Address(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));

/// A connection as the channel's transport whose calls never report "would block": a read waits
/// for the peer, and fails once both ends wait for each other.
struct Blocking(Wire);

impl Transport for Blocking {
    fn send(&self, buf: &[u8]) -> Io {
        Io::Done(self.0.write_blocking(buf))
    }

    fn recv(&self, buf: &mut [u8]) -> Io {
        self.0.read_blocking(buf).map_or(Io::Failed, Io::Done)
    }
}

fn handshake(session: &mut Session<'_, Blocking>, io: &Blocking) -> Result<(), TlsError> {
    loop {
        if let Step::Done(()) = session.handshake(io)? {
            return Ok(());
        }
    }
}

/// Send `data`, then read the same number of bytes back. A peer that ended the session, or never
/// answered, is [`TlsError::Transport`].
fn echo(session: &mut Session<'_, Blocking>, io: &Blocking, data: &[u8]) -> Result<(), TlsError> {
    let mut sent = 0;
    while sent < data.len() {
        if let Step::Done(n) = session.write(io, &data[sent..])? {
            sent += n;
        }
    }
    let mut got = Vec::new();
    let mut buf = [0u8; 64];
    while got.len() < data.len() {
        match session.read(io, &mut buf)? {
            Step::Done(0) => return Err(TlsError::Transport),
            Step::Done(n) => got.extend_from_slice(&buf[..n]),
            Step::Wait(_) => {}
        }
    }
    assert_eq!(got, data);
    Ok(())
}

/// A rustls server and the certificate it was presented.
type Peer = Served<Option<Vec<u8>>>;

/// A wz client: connect to `server`, handshake, and echo a few bytes. The zid of the key the server
/// proved, or why the session failed. The server is known by `name`, which the certificate must
/// cover.
fn wz_client(
    server: &Peer,
    own: Option<&Identity>,
    trust: &Trust,
    name: Option<ServerName<'_>>,
) -> Result<Zid, TlsError> {
    wz_client_checking(server, own, trust, name, true)
}

/// [`wz_client`], the certificate's cover of `name` checked only when `check_name`.
fn wz_client_checking(
    server: &Peer,
    own: Option<&Identity>,
    trust: &Trust,
    name: Option<ServerName<'_>>,
    check_name: bool,
) -> Result<Zid, TlsError> {
    let io = Blocking(server.connect());
    let mut session = Session::open_chain(Role::Client, own, Some(trust), name, check_name)?;
    handshake(&mut session, &io)?;
    let zid = session.peer_zid()?;
    echo(&mut session, &io, b"ping")?;
    session.close_notify(&io);
    Ok(zid)
}

#[test]
fn a_client_verifies_the_servers_chain_and_names_the_key_it_proved() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&server, None));

    let trust = Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots");
    let zid = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")))
        .expect("the chain verifies");

    assert_eq!(
        zid,
        server.zid(),
        "the session names the key the chain ends in"
    );
    let presented = served.ended().expect("the server served");
    assert_eq!(presented, None, "no client certificate was asked for");
    let (peak, _) = arena_peak().expect("the build measures the arena");
    println!("a client that verifies a chain: arena peak {peak} B");
    assert!(
        peak <= CHAIN_CLIENT_ARENA,
        "a client that verifies a chain used {peak} bytes of the arena, over its {CHAIN_CLIENT_ARENA}"
    );
}

#[test]
fn an_address_literal_is_matched_against_the_certificates_ip_address() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&server, None));

    let trust = Trust::roots(&authority.root_pem(), None).expect("the roots");
    wz_client(&served, None, &trust, Some(LOOPBACK)).expect("the IP SAN covers the address");
    served.ended().expect("the server served");
}

#[test]
fn a_client_that_states_no_name_checks_none() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&server, None));

    let trust = Trust::roots(&authority.root_pem(), None).expect("the roots");
    wz_client(&served, None, &trust, None).expect("no name, no name check");
    served.ended().expect("the server served");
}

#[test]
fn a_name_the_certificate_does_not_cover_is_refused() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&server, None));

    let trust = Trust::roots(&authority.root_pem(), None).expect("the roots");
    let refused = wz_client(
        &served,
        None,
        &trust,
        Some(ServerName::Host(c"router.invalid")),
    );
    assert!(matches!(refused, Err(TlsError::Code(_))), "{refused:?}");
}

/// An address the certificate does not name among its IP addresses is refused when the name is
/// checked: the address is checked by the channel itself, as it is handed to the library as no
/// server name. With the check off the mismatch alone is forgiven, for an address and a host name
/// alike, as zenoh-pico forgives it
/// (`vendor/zenoh-pico/src/link/transport/upper/tls_stream.c` @
/// `uint32_t ignored_flags = verify_name ? 0u : MBEDTLS_X509_BADCERT_CN_MISMATCH;`), while a chain
/// the roots do not vouch for is still refused. Turned red by an address left unchecked, or by a
/// check that is off forgiving more than the name.
#[test]
fn a_name_mismatch_alone_is_forgiven_when_the_name_is_not_checked() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let trust = Trust::roots(&authority.root_pem(), None).expect("the roots");
    let elsewhere =
        ServerName::Address(std::net::IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1)));

    let served = Network::new().serve(server_config(&server, None));
    let refused = wz_client(&served, None, &trust, Some(elsewhere));
    assert!(matches!(refused, Err(TlsError::Code(_))), "{refused:?}");

    for name in [elsewhere, ServerName::Host(c"router.invalid")] {
        let served = Network::new().serve(server_config(&server, None));
        wz_client_checking(&served, None, &trust, Some(name), false)
            .unwrap_or_else(|e| panic!("{name:?} unchecked: {e:?}"));
        served.ended().expect("the server served");
    }

    let stranger = Authority::new();
    let foreign = stranger.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&foreign, None));
    let refused = wz_client_checking(&served, None, &trust, Some(LOOPBACK), false);
    assert!(matches!(refused, Err(TlsError::Code(_))), "{refused:?}");
}

#[test]
fn a_chain_that_does_not_end_in_the_given_root_is_refused() {
    let _library = library();
    let authority = Authority::new();
    let stranger = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let served = Network::new().serve(server_config(&server, None));

    let trust = Trust::roots(&stranger.root_pem(), None).expect("the roots");
    let refused = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")));
    assert!(matches!(refused, Err(TlsError::Code(_))), "{refused:?}");
}

#[test]
fn dates_are_held_to_the_time_the_caller_supplies_and_to_none_without_one() {
    let _library = library();
    let authority = Authority::new();
    let expired = authority.issue_valid(ExtendedKeyUsagePurpose::ServerAuth, Some((2020, 2021)));

    let served = Network::new().serve(server_config(&expired, None));
    let trust = Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots");
    let refused = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")));
    assert!(
        matches!(refused, Err(TlsError::Code(_))),
        "an expired certificate at a supplied time: {refused:?}"
    );

    let served = Network::new().serve(server_config(&expired, None));
    let clockless = Trust::roots(&authority.root_pem(), None).expect("the roots");
    wz_client(
        &served,
        None,
        &clockless,
        Some(ServerName::Host(c"localhost")),
    )
    .expect("a device with no clock holds no certificate to its dates");
    served.ended().expect("the server served");

    // Before the certificate's first day, the same time is a refusal too.
    let future = authority.issue_valid(ExtendedKeyUsagePurpose::ServerAuth, Some((2090, 2091)));
    let served = Network::new().serve(server_config(&future, None));
    let refused = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")));
    assert!(
        matches!(refused, Err(TlsError::Code(_))),
        "a certificate not yet valid: {refused:?}"
    );
}

/// September 2020, inside the year the certificate below is valid for.
const WITHIN_2020: i64 = 1_600_000_000;

#[test]
fn the_time_a_trust_holds_dates_to_can_be_moved_for_the_next_handshake() {
    let _library = library();
    let authority = Authority::new();
    let lapsing = authority.issue_valid(ExtendedKeyUsagePurpose::ServerAuth, Some((2020, 2021)));
    let trust = Trust::roots(&authority.root_pem(), Some(WITHIN_2020)).expect("the roots");

    // The program started while the certificate was valid: it is accepted.
    let served = Network::new().serve(server_config(&lapsing, None));
    wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")))
        .expect("valid at the time the trust holds");
    served.ended().expect("the server served");

    // It lives on and dials again after the certificate lapsed: the time of this dial refuses it.
    trust.set_now(Some(NOW_UNIX));
    let served = Network::new().serve(server_config(&lapsing, None));
    let refused = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")));
    assert!(
        matches!(refused, Err(TlsError::Code(_))),
        "a certificate that lapsed since the trust was made: {refused:?}"
    );

    // No time at all is no date as a verdict, as it is for a trust made without one.
    trust.set_now(None);
    let served = Network::new().serve(server_config(&lapsing, None));
    wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")))
        .expect("no clock, no date verdict");
    served.ended().expect("the server served");
}

#[test]
fn mutual_tls_presents_the_clients_chain_and_a_client_without_one_is_refused() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let client = authority.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let identity = client.identity();
    let trust = Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots");

    let served = Network::new().serve(server_config(&server, Some(&authority)));
    wz_client(
        &served,
        Some(&identity),
        &trust,
        Some(ServerName::Host(c"localhost")),
    )
    .expect("the client is verified");
    let presented = served.ended().expect("the server served");
    assert_eq!(
        presented.as_deref(),
        Some(client.cert.der().as_ref()),
        "the server verified the client's own certificate"
    );

    // TLS 1.3 finishes the client's handshake before the server's verdict on the client's
    // certificate reaches it, so the refusal comes at the handshake or at the first read; either
    // way the client is never left with a session that carries data.
    let served = Network::new().serve(server_config(&server, Some(&authority)));
    let refused = wz_client(&served, None, &trust, Some(ServerName::Host(c"localhost")));
    assert!(
        refused.is_err(),
        "a client with no certificate: {refused:?}"
    );
    assert!(served.ended().is_err(), "the server refused the handshake");
}

/// A wz server on `io`: handshake, and echo until the client ends the session.
/// The zid of the key the client proved, when it presented one.
fn wz_server(io: Blocking, own: &Identity, trust: Option<&Trust>) -> Result<Option<Zid>, TlsError> {
    let mut session = Session::open_chain(Role::Server, Some(own), trust, None, false)?;
    handshake(&mut session, &io)?;
    let zid = session.peer_zid().ok();
    let mut buf = [0u8; 64];
    loop {
        match session.read(&io, &mut buf)? {
            Step::Done(0) => return Ok(zid),
            Step::Done(n) => {
                let mut sent = 0;
                while sent < n {
                    if let Step::Done(m) = session.write(&io, &buf[sent..n])? {
                        sent += m;
                    }
                }
            }
            Step::Wait(_) => {}
        }
    }
}

#[test]
fn a_server_presents_its_chain_and_a_rustls_client_verifies_it() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let identity = server.identity();
    assert_eq!(identity.zid(), server.zid());

    let (wire, client) = Network::new().pinged(client_config(&authority, None));
    let peer = wz_server(Blocking(wire), &identity, None).expect("the server served");
    client.ended().expect("the client verified");
    assert_eq!(peer, None, "a server with no roots asks for no certificate");
}

/// An end of `authority`'s whose certificate and the authority's own after it are, as a TLS 1.3
/// Certificate message, `message` bytes: 4 of header, 1 of request context, 3 of the list's length,
/// and 5 beside each certificate (RFC 8446 section 4.4.2). An ECDSA signature is a byte or two longer
/// or shorter from one to the next, so ends are issued until one is that long.
fn end_of_message(authority: &Authority, usage: ExtendedKeyUsagePurpose, message: usize) -> End {
    let want = message - (4 + 1 + 3) - 2 * 5 - authority.cert.der().len();
    let mut pad = want / 2;
    loop {
        let end = authority.issue_padded(usage.clone(), pad);
        let len = end.cert.der().len();
        if len == want {
            return end;
        }
        pad = pad + want - len;
    }
}

/// The chain file of `end`: its certificate and the authority's after it.
fn with_the_authoritys(end: &End, authority: &Authority) -> CString {
    let chain = [end.chain_pem().to_bytes(), authority.root_pem().to_bytes()].concat();
    CString::new(chain).expect("PEM has no NUL")
}

/// A chain that fills the longest message this build sends is presented whole, by a server and by a
/// client under mutual TLS, and rustls takes it: the longest message is one the protocol's record
/// carries. Turned red by a send buffer shorter than [`MESSAGE_MAX`], and by one so long that the
/// library's padding takes the record past the protocol's length.
#[test]
fn a_chain_that_fills_the_longest_message_is_presented_by_either_end() {
    let _library = library();
    let authority = Authority::new();
    let identity_of = |usage| {
        let end = end_of_message(&authority, usage, MESSAGE_MAX);
        let identity = Identity::from_pem(&with_the_authoritys(&end, &authority), &end.key_pem())
            .expect("a chain of one message");
        (end, identity)
    };

    let (_, identity) = identity_of(ExtendedKeyUsagePurpose::ServerAuth);
    let (wire, client) = Network::new().pinged(client_config(&authority, None));
    wz_server(Blocking(wire), &identity, None).expect("the server served");
    client.ended().expect("the client verified");

    let (end, identity) = identity_of(ExtendedKeyUsagePurpose::ClientAuth);
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let trust = Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots");
    let served = Network::new().serve(server_config(&server, Some(&authority)));
    wz_client(
        &served,
        Some(&identity),
        &trust,
        Some(ServerName::Host(c"localhost")),
    )
    .expect("the client is verified");
    assert_eq!(
        served.ended().expect("the server served").as_deref(),
        Some(end.cert.der().as_ref())
    );
}

/// A chain a byte longer than the longest message this build sends makes no identity, and says so
/// where the chain is read, before its key: no handshake could present it. Turned red by a chain
/// measured by anything but the message the library writes (a part of a certificate's entry, or the
/// message's header, left out).
#[test]
fn a_chain_a_byte_past_the_longest_message_is_refused_where_it_is_read() {
    let _library = library();
    let authority = Authority::new();
    let end = end_of_message(
        &authority,
        ExtendedKeyUsagePurpose::ServerAuth,
        MESSAGE_MAX + 1,
    );
    let chain = with_the_authoritys(&end, &authority);
    for key in [end.key_pem(), CString::from(c"not a key")] {
        let refused = Identity::from_pem(&chain, &key).err();
        assert_eq!(refused, Some(TlsError::ChainTooLong));
    }
    assert!(
        Identity::from_pem(&end.chain_pem(), &end.key_pem()).is_ok(),
        "CONTROL: the end's certificate alone"
    );
}

#[test]
fn a_server_with_roots_requires_a_client_chain_that_verifies() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let client = authority.issue(ExtendedKeyUsagePurpose::ClientAuth);
    let identity = server.identity();
    let trust = Trust::roots(&authority.root_pem(), Some(NOW_UNIX)).expect("the roots");

    let (wire, peer) = Network::new().pinged(client_config(&authority, Some(&client)));
    let named = wz_server(Blocking(wire), &identity, Some(&trust)).expect("the server served");
    peer.ended().expect("the client served");
    assert_eq!(
        named,
        Some(client.zid()),
        "the server names the client's key"
    );

    // A client with no certificate, and one the roots do not vouch for, are both refused.
    let stranger = Authority::new();
    let strange_client = stranger.issue(ExtendedKeyUsagePurpose::ClientAuth);
    for presented in [None, Some(&strange_client)] {
        let (wire, peer) = Network::new().pinged(client_config(&authority, presented));
        let refused = wz_server(Blocking(wire), &identity, Some(&trust));
        assert!(refused.is_err(), "{refused:?}");
        assert!(peer.ended().is_err());
    }
}

#[test]
fn a_chain_session_needs_what_its_role_needs() {
    let _library = library();
    let authority = Authority::new();
    let server = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let identity = server.identity();
    let trust = Trust::roots(&authority.root_pem(), None).expect("the roots");

    let no_roots = Session::<Blocking>::open_chain(Role::Client, None, None, None, false);
    assert!(matches!(no_roots, Err(TlsError::NoTrust)));
    let no_identity =
        Session::<Blocking>::open_chain(Role::Server, None, Some(&trust), None, false);
    assert!(matches!(no_identity, Err(TlsError::NoTrust)));
    let client =
        Session::<Blocking>::open_chain(Role::Client, Some(&identity), Some(&trust), None, false);
    assert!(client.is_ok(), "a client may present a chain of its own");
}

#[test]
fn a_key_that_is_not_the_chains_own_is_refused_where_it_is_read() {
    let _library = library();
    let authority = Authority::new();
    let one = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);
    let other = authority.issue(ExtendedKeyUsagePurpose::ServerAuth);

    assert!(Identity::from_pem(&one.chain_pem(), &other.key_pem()).is_err());
    assert!(Identity::from_pem(c"not a certificate", &one.key_pem()).is_err());
    assert!(Identity::from_pem(&one.chain_pem(), c"not a key").is_err());
    assert!(Trust::roots(c"not a certificate", None).is_err());
}
