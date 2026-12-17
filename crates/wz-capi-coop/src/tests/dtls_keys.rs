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
use crate::tls::dtls::{is_dtls, DtlsSocket, HostDtls, HostPort};
use crate::tls::HostTls;

type Host = HostDtls<SimUdpSocket, SetClock>;

type Sealed = DtlsSocket<SimUdpSocket, SetClock>;

const KEY: &[u8] = b"0123456789abcdef0123456789abcdef";

/// The endpoint the dials of these tests are of; the address each dials is the port's.
const DIALLED: &str = "dtls/127.0.0.1:7447";

/// How far the clock moves between two turns of a handshake: a retransmission timer of the
/// session runs out after some of them, as it would on a host.
const TURN_MS: u64 = 10;

/// The most turns a handshake is given: past the time a dial of these tests is given up after,
/// so a dial that neither ends nor is refused within them is the finding.
const TURNS: u32 = 1_000;

/// The material of an endpoint of `key`, named by `wz-node`.
fn keyed(key: &[u8]) -> CapiTlsConfig {
    CapiTlsConfig {
        psk: PskMaterial::of(TlsPsk {
            key: key.to_vec(),
            identity: b"wz-node".to_vec(),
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

/// The sessions of `endpoints` on `clock`, each handshake given up after `handshake_ms`.
fn host_of(endpoints: Vec<EndpointTls>, handshake_ms: u64, clock: SetClock) -> Host {
    let tls = SessionTls {
        session: CapiTlsConfig::default(),
        endpoints,
    };
    HostDtls::from_session(
        (),
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        &tls,
        handshake_ms,
        clock,
    )
    .unwrap_or_else(|_| panic!("the keys make sessions"))
}

/// A clock that stands at zero, for a test that binds nothing and so needs no world.
fn standing() -> SetClock {
    SetClock::default()
}

/// A port of `key` on the world's network, and the address it is bound at.
fn port_of(sim: &Sim, key: &[u8]) -> (HostPort<SimUdpSocket, SetClock>, SocketAddr) {
    let any: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let host = host_of(
        vec![own(TlsRole::Listen, 0, "dtls/127.0.0.1:0", keyed(key))],
        5_000,
        sim.clock(),
    );
    let port = host
        .listen(any)
        .unwrap_or_else(|refused| panic!("the port binds: {refused:?}"));
    let at = port.local();
    (port, at)
}

/// Step `dial` and `port` in turn, the clock moved on by [`TURN_MS`] between turns, until the
/// dial's handshake ends: its verdict.
fn meet(
    sim: &Sim,
    port: &HostPort<SimUdpSocket, SetClock>,
    dial: &Sealed,
) -> Result<(), LinkOpenError> {
    let mut buf = [0u8; 2048];
    for _ in 0..TURNS {
        if Host::connected(dial)? {
            return Ok(());
        }
        assert!(
            matches!(port.try_recv(&mut buf), Ok(None)),
            "a handshake's records"
        );
        sim.advance_ms(TURN_MS);
    }
    panic!("the handshake neither ended nor was refused within {TURNS} turns")
}

/// What `socket` reads: the world delivers a datagram at once, so it is there to read.
fn read_from<S: DatagramSocket>(socket: &S, buf: &mut [u8]) -> Received {
    match socket.try_recv(buf) {
        Ok(Some(got)) => got,
        _ => panic!("the datagram sent is there to read"),
    }
}

/// A dial and a port of one key meet over the world's sockets, the port holding the dial's
/// session by its address, and a datagram crosses each way opened. Turned red by a dial that finds
/// no key for its own row (`HostDtls::dial_key`), a port that finds none for the address it binds
/// (`HostDtls::listen_key`), or one that binds without the process's cookies.
#[test]
fn a_dial_and_a_port_of_one_key_meet_and_carry_datagrams() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (port, at) = port_of(&sim, KEY);
        let dialler = host_of(
            vec![own(TlsRole::Dial, 0, DIALLED, keyed(KEY))],
            5_000,
            sim.clock(),
        );
        let dial = dialler
            .dial(at, DialPeer::in_row(DIALLED, 0))
            .unwrap_or_else(|_| panic!("the dial begins"));
        assert_eq!(meet(&sim, &port, &dial), Ok(()));
        assert_eq!(port.sessions(), 1);

        let mut buf = [0u8; 2048];
        dial.send_to(at, b"hello").expect("a sealed datagram");
        let got = read_from(&port, &mut buf);
        assert_eq!(&buf[..got.len], b"hello");
        assert_eq!(got.from, dial.local());
        port.send_to(got.from, b"back")
            .expect("a reply sealed by the peer's session");
        let back = read_from(&dial, &mut buf);
        assert_eq!(&buf[..back.len], b"back");
        assert_eq!(back.from, at);
    });
}

/// A dial of another key never meets the port: it is refused once its time passed on the clock
/// the test moves, and the port carries nothing from it. Turned red by a session that opens
/// without proving the port's key.
#[test]
fn a_dial_of_another_key_is_refused() {
    each_seed(|seed| {
        let sim = Sim::new(seed);
        let (port, at) = port_of(&sim, KEY);
        let dialler = host_of(
            vec![own(
                TlsRole::Dial,
                0,
                DIALLED,
                keyed(b"fedcba9876543210fedcba9876543210"),
            )],
            1_500,
            sim.clock(),
        );
        let dial = dialler
            .dial(at, DialPeer::in_row(DIALLED, 0))
            .unwrap_or_else(|_| panic!("the dial begins"));
        assert_eq!(meet(&sim, &port, &dial), Err(LinkOpenError::Refused));
    });
}

/// A key is its own endpoint's alone: a dial of the endpoint's text in another row, of another
/// text in its row, or of no row, and a listen at an address no endpoint names, are refused as
/// unsupported before a socket is bound; an endpoint of another scheme or with no key makes no
/// session. Turned red by a lookup that matches by the text or the row alone, or a session made
/// for a `tls/` endpoint.
#[test]
fn a_key_is_found_for_its_own_endpoint_alone() {
    let host = host_of(
        vec![
            own(TlsRole::Dial, 0, DIALLED, keyed(KEY)),
            own(TlsRole::Listen, 0, "dtls/127.0.0.1:7448", keyed(KEY)),
        ],
        5_000,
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
    assert_eq!(
        host.listen("127.0.0.1:7450".parse().unwrap()).err(),
        Some(LinkOpenError::Unsupported)
    );

    let none = host_of(
        vec![
            own(TlsRole::Dial, 0, "tls/127.0.0.1:7447", keyed(KEY)),
            own(TlsRole::Listen, 0, "tls/127.0.0.1:7448", keyed(KEY)),
            own(TlsRole::Dial, 1, DIALLED, CapiTlsConfig::default()),
        ],
        5_000,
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
