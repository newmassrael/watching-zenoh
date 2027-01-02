// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A host's `dtls/` sessions over the simulated world's network: a dial and a port of one key
//! meet and carry datagrams both ways, a dial of another key never meets, and each key is found
//! for its own endpoint alone. The sockets are the world's and the clock the one the test moves,
//! so a run is a function of its seed.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_platform::tls_material::{
    CapiTlsConfig, EndpointTls, PskMaterial, SessionTls, TlsPsk, TlsRole,
};
use wz_runtime_coop::dtls_link::DtlsOpen;
use wz_runtime_coop::stream_link::DialPeer;
use wz_runtime_coop::udp_link::{DatagramSocket, Received};
use wz_session_core::transport_refusal::LinkOpenError;

use super::sim::{each_seed, SetClock, Sim, SimTcpDial, SimUdpSocket};
use crate::tls::dtls::{is_dtls, DtlsCalls, DtlsSocket, HostDtls, HostPort};
use crate::tls::HostTls;

type Host = HostDtls<SimUdpSocket, SetClock>;

type Sealed = DtlsSocket<SimUdpSocket, SetClock>;

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

/// The endpoint of a port the system picks.
const ANY: &str = "dtls/127.0.0.1:0";

/// The endpoint the dials of these tests are of; the address each dials is the port's.
const DIALLED: &str = "dtls/127.0.0.1:7447";

/// How far the clock moves between two turns of a handshake: a retransmission timer of the
/// session runs out after some of them, as it would on a host.
const TURN_MS: u64 = 10;

/// The most turns a handshake is given: ten seconds on the test's clock, many times what a dial of
/// the port's key takes, so a dial not sealed within them never meets the port.
const TURNS: u32 = 1_000;

/// The material of an endpoint of `key`, named by `wz-node`.
fn keyed(key: &[u8]) -> CapiTlsConfig {
    CapiTlsConfig {
        psk: PskMaterial::of(TlsPsk {
            key: key.to_vec().into(),
            identity: b"wz-node".to_vec(),
            takes_tls12: false,
        }),
        ..CapiTlsConfig::default()
    }
}

/// The endpoint `endpoint` in `row` of those of `role`, of the material `tls`.
fn own(role: TlsRole, row: usize, endpoint: &str, tls: CapiTlsConfig) -> EndpointTls {
    EndpointTls {
        endpoint: endpoint.to_owned(),
        row,
        role,
        tls,
        dials: true,
        handshake_timeout_ms: None,
    }
}

/// The sessions of `endpoints` on `clock`.
fn host_of(endpoints: Vec<EndpointTls>, clock: SetClock) -> Host {
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints,
        ..SessionTls::default()
    };
    HostDtls::from_session(
        (),
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        &tls,
        clock,
        DtlsCalls::every(),
    )
    .unwrap_or_else(|_| panic!("the keys make sessions"))
}

/// A dial and a listener nothing stated are refused as a link the session has no keys for,
/// though the endpoint states one. Turned red by a session or a port made without its door.
#[test]
fn a_dial_or_a_listener_nothing_states_is_refused() {
    let endpoints = vec![
        own(TlsRole::Dial, 0, DIALLED, keyed(KEY)),
        own(TlsRole::Listen, 0, ANY, keyed(KEY)),
    ];
    let tls = SessionTls {
        endpoints,
        ..SessionTls::default()
    };
    let sim = Sim::new(1);
    let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let at = SocketAddr::new(local, 7447);
    let host = Host::from_session((), local, &tls, sim.clock(), DtlsCalls::default())
        .unwrap_or_else(|refused| panic!("the keys are held: {refused}"));
    assert!(matches!(
        host.dial(at, DialPeer::in_row(DIALLED, 0)),
        Err(LinkOpenError::Unsupported)
    ));
    assert!(matches!(
        host.listen(at, ANY, Some(0)),
        Err(LinkOpenError::Unsupported)
    ));
}

/// A clock that stands at zero, for a test that binds nothing and so needs no world.
fn standing() -> SetClock {
    SetClock::default()
}

/// The port of the endpoint [`ANY`] in `row` of those `host` listens on, and the address it is bound
/// at.
fn bound(host: &Host, row: usize) -> (HostPort<SimUdpSocket, SetClock>, SocketAddr) {
    let port = host
        .listen("127.0.0.1:0".parse().unwrap(), ANY, Some(row))
        .unwrap_or_else(|refused| panic!("the port binds: {refused:?}"));
    let at = port.local();
    (port, at)
}

/// A port of `key` on the world's network, and the address it is bound at.
fn port_of(sim: &Sim, key: &[u8]) -> (HostPort<SimUdpSocket, SetClock>, SocketAddr) {
    let listens = vec![own(TlsRole::Listen, 0, ANY, keyed(key))];
    bound(&host_of(listens, sim.clock()), 0)
}

/// Step `dial` and `port` in turn, the clock moved on by [`TURN_MS`] between turns, for at
/// most [`TURNS`] turns: whether the dial said it was sealed within them, or why it failed.
fn meet(
    sim: &Sim,
    port: &mut HostPort<SimUdpSocket, SetClock>,
    dial: &Sealed,
) -> Result<bool, <Sealed as DatagramSocket>::Error> {
    let mut buf = [0u8; 2048];
    for _ in 0..TURNS {
        if dial.sealed()? {
            return Ok(true);
        }
        assert!(
            matches!(port.try_recv(&mut buf), Ok(None)),
            "a handshake's records"
        );
        sim.advance_ms(TURN_MS);
    }
    Ok(false)
}

/// What `socket` reads: the world delivers a datagram at once, so it is there to read.
fn read_from<S: DatagramSocket>(socket: &mut S, buf: &mut [u8]) -> Received {
    match socket.try_recv(buf) {
        Ok(Some(got)) => got,
        _ => panic!("the datagram sent is there to read"),
    }
}

/// Each allocation of the making of a dial's and a port's keys, and of the port's opening, refused
/// alone: each is made whole or refused for want of memory. Turned red by a block asked for by a
/// door that ends the program.
#[test]
fn keys_and_a_port_are_whole_or_refused_at_each_allocation_refused_alone() {
    use super::redial_heap::refused_at;
    use wz_session_core::transport_refusal::LinkOpenError;

    let sim = Sim::new(1);
    let tls = SessionTls {
        endpoints: vec![
            own(TlsRole::Dial, 0, DIALLED, keyed(KEY)),
            own(TlsRole::Listen, 0, ANY, keyed(KEY)),
        ],
        ..SessionTls::default()
    };
    let host = || {
        let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
        Host::from_session((), local, &tls, sim.clock(), DtlsCalls::every())
    };
    // The library starts once for the process, on memory of its own.
    let whole = host().unwrap_or_else(|refused| panic!("CONTROL: {refused}"));
    for given in 0.. {
        let mut made = None;
        let (_, reached) = refused_at(given, || made = Some(host()));
        match made.expect("the making answered") {
            Ok(_) => assert!(!reached, "whole without allocation {given}"),
            Err(refused) => assert!(reached && refused.is_out_of_memory(), "{given}: {refused}"),
        }
        if !reached {
            assert!(
                given >= 8,
                "CONTROL: a row, a text, a key and an identity for each"
            );
            break;
        }
    }
    for given in 0.. {
        let at = "127.0.0.1:0".parse().unwrap();
        let mut port = None;
        let (_, reached) = refused_at(given, || port = Some(whole.listen(at, ANY, Some(0))));
        match port.expect("the port answered") {
            Ok(_) => assert!(!reached, "whole without allocation {given}"),
            Err(refused) => {
                assert!(reached, "CONTROL: {refused:?}");
                assert_eq!(refused, LinkOpenError::NoMemory, "allocation {given}");
            }
        }
        if !reached {
            assert!(given > 0, "CONTROL: the port's block");
            break;
        }
    }
}

/// A dial and a port of one key meet over the world's sockets, the port holding the dial's
/// session by its address, and a datagram crosses each way opened. Turned red by a dial or a port
/// that finds no key for its own row, or one that binds without a cookie key of its own.
#[test]
fn a_dial_and_a_port_of_one_key_meet_and_carry_datagrams() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (mut port, at) = port_of(&sim, KEY);
        let dialler = host_of(
            vec![own(TlsRole::Dial, 0, DIALLED, keyed(KEY))],
            sim.clock(),
        );
        let mut dial = dialler
            .dial(at, DialPeer::in_row(DIALLED, 0))
            .unwrap_or_else(|_| panic!("the dial begins"));
        let met = meet(&sim, &mut port, &dial);
        assert!(matches!(met, Ok(true)), "the handshake is done: {met:?}");
        assert_eq!(port.sessions(), 1);

        let mut buf = [0u8; 2048];
        dial.send_to(at, b"hello").expect("a sealed datagram");
        let got = read_from(&mut port, &mut buf);
        assert_eq!(&buf[..got.len], b"hello");
        assert_eq!(got.from, dial.local());
        port.send_to(got.from, b"back")
            .expect("a reply sealed by the peer's session");
        let back = read_from(&mut dial, &mut buf);
        assert_eq!(&buf[..back.len], b"back");
        assert_eq!(back.from, at);
    });
}

/// Two ports asked for at one address whose port the system picks each prove the key of their own
/// row: a dial of either key meets its own port, and never the other's.
#[test]
fn two_ports_asked_for_at_port_0_each_prove_their_own_key() {
    const KEYS: [&[u8]; 2] = [KEY, b"fedcba9876543210fedcba9876543210"];
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let listens = [0, 1].map(|row| own(TlsRole::Listen, row, ANY, keyed(KEYS[row])));
        let listeners = host_of(listens.into(), sim.clock());
        for row in [0, 1] {
            let (mut port, at) = bound(&listeners, row);
            for (of, key) in KEYS.into_iter().enumerate() {
                let dials = vec![own(TlsRole::Dial, 0, DIALLED, keyed(key))];
                let dial = host_of(dials, sim.clock())
                    .dial(at, DialPeer::in_row(DIALLED, 0))
                    .unwrap_or_else(|_| panic!("the dial begins"));
                let met = meet(&sim, &mut port, &dial);
                assert_eq!(
                    matches!(met, Ok(true)),
                    of == row,
                    "the port of row {row}, a dial of key {of}: {met:?}"
                );
            }
        }
    });
}

/// A dial of another key never meets the port: it is not sealed within the turns the test gives
/// it, however it ends, and the port carries nothing from it. Turned red by a session that opens
/// without proving the port's key.
#[test]
fn a_dial_of_another_key_never_meets_the_port() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (mut port, at) = port_of(&sim, KEY);
        let dialler = host_of(
            vec![own(
                TlsRole::Dial,
                0,
                DIALLED,
                keyed(b"fedcba9876543210fedcba9876543210"),
            )],
            sim.clock(),
        );
        let dial = dialler
            .dial(at, DialPeer::in_row(DIALLED, 0))
            .unwrap_or_else(|_| panic!("the dial begins"));
        let met = meet(&sim, &mut port, &dial);
        assert!(!matches!(met, Ok(true)), "never sealed: {met:?}");
    });
}

/// A key is its own endpoint's alone: a dial of the endpoint's text in another row, of another
/// text in its row, or of no row, and a listen of one so, are refused as unsupported before a socket
/// is bound; an endpoint of another scheme or with no key makes no session. Turned red by a lookup that matches by the text or the row alone, or a session made
/// for a `tls/` endpoint.
#[test]
fn a_key_is_found_for_its_own_endpoint_alone() {
    const LISTENED: &str = "dtls/127.0.0.1:7448";
    let host = host_of(
        vec![
            own(TlsRole::Dial, 0, DIALLED, keyed(KEY)),
            own(TlsRole::Listen, 0, LISTENED, keyed(KEY)),
        ],
        standing(),
    );
    let at: SocketAddr = "127.0.0.1:7447".parse().unwrap();
    for peer in [
        DialPeer::in_row(DIALLED, 1),
        DialPeer::in_row("dtls/127.0.0.1:7449", 0),
        DialPeer::of(DIALLED),
    ] {
        assert_eq!(host.dial(at, peer).err(), Some(LinkOpenError::Unsupported));
    }
    for (endpoint, row) in [
        (LISTENED, Some(1)),
        ("dtls/127.0.0.1:7449", Some(0)),
        (LISTENED, None),
    ] {
        let refused = host.listen(at, endpoint, row).err();
        assert_eq!(refused, Some(LinkOpenError::Unsupported));
    }

    let none = host_of(
        vec![
            own(TlsRole::Dial, 0, "tls/127.0.0.1:7447", keyed(KEY)),
            own(TlsRole::Listen, 0, "tls/127.0.0.1:7448", keyed(KEY)),
            own(TlsRole::Dial, 1, DIALLED, CapiTlsConfig::default()),
        ],
        standing(),
    );
    assert!(!none.carries_any());
    assert!(host.carries_any());
    assert!(is_dtls(DIALLED));
    assert!(!is_dtls("tls/127.0.0.1:7447"));
    assert!(!is_dtls("udp/127.0.0.1:7447"));
}

/// A `tls/` link takes no `dtls/` endpoint's key: a session whose endpoints of their own are a
/// `dtls/` dial and a `dtls/` listen of a key carries no `tls/` link, so a `tls/` dial or port is
/// never sealed by that key. Turned red by a `HostTls` that reads every endpoint's material
/// (`HostTls::from_session`), whose dial of the key is a `tls/` dial.
#[test]
fn a_tls_link_takes_no_dtls_endpoints_key() {
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints: vec![
            own(TlsRole::Dial, 0, DIALLED, keyed(KEY)),
            own(TlsRole::Listen, 0, "dtls/127.0.0.1:7448", keyed(KEY)),
        ],
        ..SessionTls::default()
    };
    let made: HostTls<SimTcpDial, SetClock> = HostTls::from_session(
        SimTcpDial::on(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        &tls,
        10_000,
        &standing(),
    )
    .unwrap_or_else(|_| panic!("the session's material"));
    assert!(!made.carries_any());
}
