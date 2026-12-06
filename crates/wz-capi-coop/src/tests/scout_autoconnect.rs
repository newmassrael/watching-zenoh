// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A session's autoconnect on the host's sockets (`crate::scout::autoconnect`), finding a peer
//! that answers the Scouts of its scouting group by its own read (`crate::scout_answer`), over
//! the host's loopback multicast.

use core::net::IpAddr;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

use wz_capi_port::{ScoutAsk, SessionDrive};
use wz_runtime_posix::net::PosixUdpSocket;
use wz_runtime_posix::PosixClock;
use wz_session_core::ext_admit::{ChainRules, ScoutingExtRule};
use wz_session_core::policy::MulticastLoopback;
use wz_session_core::WhatAmI;

use super::{client_config, config_zid, open_with, Engine};
use crate::scout::autoconnect::{AutoconnectSockets, Connecting};
use crate::{CoopConfig, ScoutAnswerAsk};

/// Whether `engine` holds an established peer of zid `zid`.
fn reaches(engine: &Engine, zid: &[u8]) -> bool {
    let mut found = false;
    wz_capi_port::each_peer(engine, |peer| found |= peer.zid.as_slice() == zid);
    found
}

/// A peer that autoconnects scouts the group, finds the peer that answers it and opens a face to
/// it at the port the Hello names, which then counts among its peers and as the start condition
/// it reports; once dropped the scouting ends. The CONTROL is that neither peer reaches the other
/// before. Turned red by a Hello's node not dialled, dialled at a locator it did not name, a reach
/// not reported, or a scouting thread that goes on after its drop.
#[test]
fn an_autoconnecting_peer_opens_a_face_to_the_peer_that_answers_it() {
    let group = IpAddr::from([239, 255, 77, 31]);
    let port = UdpSocket::bind("127.0.0.1:0")
        .and_then(|socket| socket.local_addr())
        .expect("the host lends a port")
        .port();
    let peer = |zid: u8, answers: bool| {
        let engine = open_with(CoopConfig {
            whatami: WhatAmI::Peer,
            zid: config_zid(zid),
            listen: vec!["tcp/127.0.0.1:0".to_owned()],
            scout_answer: answers.then(|| ScoutAnswerAsk {
                group,
                port,
                interface: Some("127.0.0.1".to_owned()),
                ttl: None,
            }),
            ..client_config()
        });
        SessionDrive::start_read_task(&*engine).expect("the read task starts");
        engine
    };
    let found = peer(0xa2, true);
    let finding = peer(0xa3, false);
    assert!(
        !reaches(&finding, &[0xa2; 4]) && !reaches(&found, &[0xa3; 4]),
        "CONTROL: the two peers reach each other before any scout"
    );
    let connecting = Connecting::start::<PosixUdpSocket, _, _, _, _>(
        PosixClock,
        ScoutAsk {
            group,
            port,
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
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(connecting);
    SessionDrive::close(&*finding);
    SessionDrive::close(&*found);
}
