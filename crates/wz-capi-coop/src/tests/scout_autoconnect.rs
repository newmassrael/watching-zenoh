// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's autoconnect on the host's sockets (`crate::scout::autoconnect`), finding a peer
//! that answers the Scouts of its scouting group by its own read (`crate::scout_answer`), over
//! the host's loopback multicast.

use core::net::IpAddr;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use wz_capi_port::{ScoutAsk, SessionDrive};
use wz_runtime_posix::host;
use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::scout::autoconnect::{AutoconnectSockets, Connecting};
use crate::{CoopConfig, EngineHold, ScoutAnswerAsk};

/// Whether `engine` holds an established peer of zid `zid`.
fn reaches(engine: &Engine, zid: &[u8]) -> bool {
    let mut found = false;
    wz_capi_port::each_peer(engine, |peer| found |= peer.zid.as_slice() == zid);
    found
}

/// One step of a session no read task reads.
fn step(engine: &Engine) {
    SessionDrive::step_once(engine, 5).expect("a session without its read task steps");
}

/// A peer that answers the Scouts of a group of its own on the host's loopback, listening on
/// `listens`, and one that autoconnects on that group, each opened over `config` and read by a
/// read task of its own where `by_tasks`, by this thread where not, until the one reaches the other:
/// the one found, the one that finds it, and its autoconnect.
fn found_by_scouts(
    group: IpAddr,
    by_tasks: bool,
    listens: &[&str],
    config: impl Fn() -> super::Stated,
) -> (EngineHold<Engine>, EngineHold<Engine>, Connecting) {
    let port = UdpSocket::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("the host lends a port")
        .port();
    let peer = |zid: u8, answers: bool, listens: &[&str]| {
        let engine = open_with(
            config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(zid),
                    scout_answer: answers.then(|| ScoutAnswerAsk {
                        group,
                        port,
                        interface: Some("127.0.0.1".to_owned()),
                        ttl: None,
                    }),
                    ..config
                })
                .listen(listens.iter().copied()),
        );
        if by_tasks {
            SessionDrive::start_read_task(&*engine).expect("the read task starts");
        }
        engine
    };
    let found = peer(0xa2, true, listens);
    let finding = peer(0xa3, false, &["tcp/127.0.0.1:0"]);
    assert!(
        !reaches(&finding, &[0xa2; 4]) && !reaches(&found, &[0xa3; 4]),
        "CONTROL: the two peers reach each other before any scout"
    );
    let connecting = Connecting::start::<host::UdpSocket, _, _, _, _>(
        host::Clock,
        ScoutAsk {
            group,
            port,
            what: WhatAmI::Peer.to_api(),
            zid: None,
            budget_ms: u64::MAX,
            on_group: false,
            rx_verdicts: false,
            chains: ScoutingExtRule::Refuse,
            chain_rules: ChainRules::PICO,
            wildcard: false,
            multicast_interfaces: false,
        },
        AutoconnectSockets {
            interface: Some("127.0.0.1".to_owned()),
            ttl: None,
            loopback: MulticastLoopback::On,
        },
        |hello| hello.zid.as_slice() != [0xa3u8; 4],
        Duration::from_secs(5),
        finding.clone(),
    )
    .expect("a thread to scout on");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(reaches(&finding, &[0xa2; 4]) && connecting.has_reached()) {
        assert!(Instant::now() < deadline, "the found peer was not reached");
        if by_tasks {
            std::thread::sleep(Duration::from_millis(10));
        } else {
            step(&found);
            step(&finding);
        }
    }
    (found, finding, connecting)
}

/// A peer that autoconnects scouts the group, finds the peer that answers it and opens a face to
/// it at the port the Hello names, which then counts among its peers and as the start condition
/// it reports; once dropped the scouting ends. The CONTROL is that neither peer reaches the other
/// before. Turned red by a Hello's node not dialled, dialled at a locator it did not name, a reach
/// not reported, or a scouting thread that goes on after its drop.
#[test]
fn an_autoconnecting_peer_opens_a_face_to_the_peer_that_answers_it() {
    let group = IpAddr::from([239, 255, 77, 31]);
    let (found, finding, connecting) =
        found_by_scouts(group, true, &["tcp/127.0.0.1:0"], client_config);
    drop(connecting);
    SessionDrive::close(&*finding);
    SessionDrive::close(&*found);
}

/// The same between two peers that each hold several links to a peer, the found one listening on
/// three ports whose Hello names two bands: the walk of the Hello's locators ends with one face of
/// two links, a link for each band, as upstream's autoconnect goes through every locator of a Hello
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `l.priorities == priorities`). Turned red by a walk
/// that ends at the first locator that reaches the node, by a Hello that names no band, or by a
/// link for each port.
#[cfg(all(
    feature = "push",
    feature = "connectivity",
    feature = "session-extqos",
    wz_face_joins
))]
#[test]
fn a_peer_found_by_scouts_is_given_a_link_for_each_band_it_names() {
    let (found, finding, connecting) = found_by_scouts(
        IpAddr::from([239, 255, 77, 34]),
        false,
        &[
            "tcp/127.0.0.1:0?prio=0-3",
            "tcp/127.0.0.1:0?prio=0-3",
            "tcp/127.0.0.1:0?prio=4-7",
        ],
        || {
            super::multilink_offer::holding(4).with(|config| CoopConfig {
                transport_mode: Some(crate::SessionTransport::Qos),
                ..config
            })
        },
    );
    drop(connecting);
    assert_eq!((finding.faces_up(), finding.joined_links()), (1, 1));
    let deadline = Instant::now() + Duration::from_secs(10);
    while found.joined_links() != 1 {
        assert!(Instant::now() < deadline, "the found peer joined no link");
        step(&found);
    }
    SessionDrive::close(&*finding);
    SessionDrive::close(&*found);
}

/// A peer that answers its scouting group and autoconnects on it passes over its own Scouts,
/// which its autoconnect sends with no zid as zenoh's does, by the socket each left from, as
/// zenoh's node passes over a datagram its own sockets sent
/// (`zenoh/src/net/runtime/orchestrator.rs` @ `if local_addrs.contains(&peer) {`). The CONTROL is
/// another peer's autoconnect on the same group, whose Scouts the session answers. Turned red by
/// a Scout of the session's own asker answered.
#[test]
fn a_peer_that_answers_and_autoconnects_passes_over_its_own_scouts() {
    let group = IpAddr::from([239, 255, 77, 32]);
    let port = UdpSocket::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("the host lends a port")
        .port();
    let ask = ScoutAsk {
        group,
        port,
        what: WhatAmI::Peer.to_api(),
        zid: None,
        budget_ms: u64::MAX,
        on_group: false,
        rx_verdicts: false,
        chains: ScoutingExtRule::Refuse,
        chain_rules: ChainRules::PICO,
        wildcard: false,
        multicast_interfaces: false,
    };
    let sockets = || AutoconnectSockets {
        interface: Some("127.0.0.1".to_owned()),
        ttl: None,
        loopback: MulticastLoopback::On,
    };
    let peer = |zid: u8, answers: bool| {
        let engine = open_with(
            client_config()
                .with(|config| CoopConfig {
                    whatami: WhatAmI::Peer,
                    zid: config_zid(zid),
                    scout_answer: answers.then(|| ScoutAnswerAsk {
                        group,
                        port,
                        interface: Some("127.0.0.1".to_owned()),
                        ttl: None,
                    }),
                    ..config
                })
                .listen(vec!["tcp/127.0.0.1:0".to_owned()]),
        );
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        engine
    };
    let both = peer(0xa4, true);
    let own = Connecting::start::<host::UdpSocket, _, _, _, _>(
        host::Clock,
        ask,
        sockets(),
        |hello| hello.zid.as_slice() != [0xa4u8; 4],
        Duration::from_secs(5),
        both.clone(),
    )
    .expect("a thread to scout on");
    let counts = || both.scout_answers().expect("the session answers its group");

    // Two of its own Scouts read, the second a period after the first.
    let deadline = Instant::now() + Duration::from_secs(10);
    while counts().ignored < 2 {
        assert!(
            Instant::now() < deadline,
            "the session read none of its own Scouts: {:?}",
            counts()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        counts().answered,
        0,
        "the session answered a Scout of its own autoconnect: {:?}",
        counts()
    );

    let other = peer(0xa5, false);
    let other_connecting = Connecting::start::<host::UdpSocket, _, _, _, _>(
        host::Clock,
        ask,
        sockets(),
        |hello| hello.zid.as_slice() != [0xa5u8; 4],
        Duration::from_secs(5),
        other.clone(),
    )
    .expect("a thread to scout on");
    let deadline = Instant::now() + Duration::from_secs(10);
    while counts().answered == 0 {
        assert!(
            Instant::now() < deadline,
            "CONTROL: another peer's Scout was not answered: {:?}",
            counts()
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(other_connecting);
    drop(own);
    SessionDrive::close(&*other);
    SessionDrive::close(&*both);
}
