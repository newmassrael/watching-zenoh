// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session of this engine answering a Scout on the host's sockets, for its life
//! (`crate::scout::responder`).

use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::SessionDrive;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_session_core::scouting_host::decode_scouted_hello;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with};
use crate::scout::responder::{Answering, ResponderSockets};
use crate::CoopConfig;

/// A Scout as zenoh writes one with no zid, asking for the roles `what` names
/// (Router=1, Peer=2, Client=4).
fn scout(what: u8) -> [u8; 3] {
    [0x01, 0x09, what]
}

/// What `asker` reads within a second.
fn read(asker: &PosixUdpSocket) -> Option<Vec<u8>> {
    let mut buffer = [0u8; 512];
    asker.wait_readable(1_000);
    match asker.try_recv(&mut buffer) {
        Ok(Some((len, _))) => buffer.get(..len).map(<[u8]>::to_vec),
        _ => None,
    }
}

/// A peer that listens answers a Scout for peers with its zid, its role and the port it is bound
/// to, and none for routers; once the session is closed the answering ends by itself and lets the
/// engine go. The CONTROL is the first Hello. Turned red by a Hello that names the endpoint as the
/// config stated it (port 0) or another zid, an answer to a Scout for routers, or a thread that
/// answers on past the close.
#[test]
fn a_listening_peer_answers_a_scout_with_where_it_is_bound_until_it_closes() {
    let engine = open_with(CoopConfig {
        whatami: WhatAmI::Peer,
        zid: config_zid(0xa1),
        listen: vec!["tcp/127.0.0.1:0".to_owned()],
        ..client_config()
    });
    let bound = engine.listening();
    assert_eq!(bound.len(), 1, "one port is bound");
    let sockets = ResponderSockets::<PosixUdpSocket>::open(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        0,
        Some("127.0.0.1"),
    )
    .expect("the group socket binds")
    .expect("a reply socket by the loopback");
    let heard_at = sockets.heard_at();
    let answering =
        Answering::start(sockets, WhatAmI::Peer, engine.clone()).expect("a thread to answer on");
    let asker = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("an asker");

    asker
        .send_to(heard_at, &scout(0b010))
        .expect("a Scout for peers");
    let hello = read(&asker).expect("CONTROL: the peer answers");
    let hello = decode_scouted_hello(&hello).expect("a Hello");
    assert_eq!(hello.whatami, Some(WhatAmI::Peer));
    assert_eq!(hello.zid.as_slice(), &[0xa1u8; 4][..]);
    assert_eq!(hello.locators, bound);
    assert!(!bound.iter().any(|locator| locator.ends_with(":0")));

    asker
        .send_to(heard_at, &scout(0b001))
        .expect("a Scout for routers");
    assert_eq!(read(&asker), None, "a peer answered a Scout for routers");

    SessionDrive::close(&*engine);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while answering.is_answering() {
        assert!(
            std::time::Instant::now() < deadline,
            "the answering went on past the close"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A peer that autoconnects scouts the group, finds the peer that answers it and opens a face to
/// it at the port the Hello names, which then counts among its peers and as the start condition
/// it reports; once dropped the scouting ends. The CONTROL is that neither peer reaches the other
/// before. Turned red by a Hello's node not dialled, dialled at a locator it did not name, a reach
/// not reported, or a scouting thread that goes on after its drop.
#[cfg(all(feature = "scout-autoconnect", feature = "threads"))]
#[test]
fn an_autoconnecting_peer_opens_a_face_to_the_peer_that_answers_it() {
    use std::time::{Duration, Instant};

    use wz_capi_port::ScoutAsk;
    use wz_runtime_posix::PosixClock;
    use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
    use wz_session_core::policy::MulticastLoopback;

    use crate::scout::autoconnect::{AutoconnectSockets, Connecting};

    /// Whether `engine` holds an established peer of zid `zid`.
    fn reaches(engine: &super::Engine, zid: &[u8]) -> bool {
        let mut found = false;
        wz_capi_port::each_peer(engine, |peer| found |= peer.zid.as_slice() == zid);
        found
    }

    let peer = |zid: u8| {
        let engine = open_with(CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(zid),
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            ..client_config()
        });
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        engine
    };
    let found = peer(0xa2);
    let finding = peer(0xa3);
    assert!(
        !reaches(&finding, &[0xa2; 4]) && !reaches(&found, &[0xa3; 4]),
        "CONTROL: the two peers reach each other before any scout"
    );
    let sockets = ResponderSockets::<PosixUdpSocket>::open(
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        0,
        Some("127.0.0.1"),
    )
    .expect("the group socket binds")
    .expect("a reply socket by the loopback");
    let heard_at = sockets.heard_at();
    let answering =
        Answering::start(sockets, WhatAmI::Peer, found.clone()).expect("a thread to answer on");
    let connecting = Connecting::start::<PosixUdpSocket, _, _, _, _>(
        PosixClock,
        ScoutAsk {
            group: heard_at.ip(),
            port: heard_at.port(),
            what: WhatAmI::Peer.to_api(),
            zid: None,
            budget_ms: u64::MAX,
            on_group: false,
            rx_verdicts: false,
            chains: ScoutingExtRule::Refuse,
            chain_rules: ChainRules::Pico,
            wildcard: false,
        },
        AutoconnectSockets {
            interface: Some("127.0.0.1".to_owned()),
            ttl: None,
            loopback: MulticastLoopback::OsDefault,
        },
        |hello| hello.zid.as_slice() != [0xa3u8; 4],
        Duration::from_secs(5),
        finding.clone(),
    )
    .expect("a thread to scout on");

    let deadline = Instant::now() + Duration::from_secs(10);
    while !(reaches(&finding, &[0xa2; 4]) && connecting.has_reached()) {
        assert!(Instant::now() < deadline, "the found peer was not reached");
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(connecting);
    drop(answering);
    SessionDrive::close(&*finding);
    SessionDrive::close(&*found);
}
