// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of a port the session does not listen on, another socket holding it,
//! while the session goes on without it (`listen-in-background`): the port and why, at the first
//! refusal and at each doubling of the refusals in a row, and once more where it is tried no more.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_capi_port::SessionDrive;
use wz_runtime_coop::stream_link::StreamDial;
use wz_session_core::link_life::OpenRetry;
use wz_session_core::policy::ListenInBackground;
use wz_session_core::WhatAmI;

use super::sim::{each_seed, IpEngine, Sim, SimTcpDial, SESSION_HOST};
use super::{client_config, config_zid, listened, warnings};
use crate::{CoopConfig, OpenPersistence};

/// The port the session is told to listen on.
const PORT: u16 = 7447;
/// The host of the peer that dials it.
const PEER_HOST: IpAddr = IpAddr::V4(Ipv4Addr::new(10, 0, 0, 3));

/// A peer told to listen on `endpoints`, none required, its listening retried as `listen` says and
/// each port refused at the open listened on again behind it, over the network of `sim`.
fn listening_behind(
    sim: &Sim,
    endpoints: Vec<String>,
    listen: OpenRetry,
) -> crate::EngineHold<IpEngine> {
    let config = client_config()
        .with(|config| CoopConfig {
            whatami: WhatAmI::Peer,
            persistence: OpenPersistence {
                listen,
                listen_required: false,
                ..OpenPersistence::default()
            },
            ..config
        })
        .asking(|asks| crate::OpenAsks {
            zid: config_zid(0xa3),
            ..asks
        })
        .listen(endpoints);
    let mut policy = crate::engine::resolve_policy(&config);
    policy
        .select_listen_in_background(ListenInBackground::On)
        .expect("a build carrying listen-in-background admits it");
    sim.open_ip_keyed(SESSION_HOST, config, policy, crate::OpenKeyIds::none())
        .unwrap_or_else(|refused| panic!("the open goes on without the port: {refused:?}"))
}

/// The warnings of the session's ports this thread wrote since it last asked.
fn told_of_ports() -> Vec<String> {
    let mut told = warnings::take();
    told.retain(|line| line.starts_with("listener "));
    told
}

/// The line of the `so_far`th refusal of the port at `locator`, held by another socket.
fn held(locator: &str, so_far: u32) -> String {
    format!(
        "listener {locator}: the session does not listen on it: address_in_use; {so_far} so far"
    )
}

/// A `tcp/` port another socket holds is told by its locator and why at the open and at the second,
/// the fourth and the eighth refusal, and no more; once it is let go of the session listens there
/// and a peer that dials it is up. Turned red by a refusal told at every try or at none
/// (`LinkPlan::port_refused`), a count that does not stay with the port over its tries
/// (`RetryPace::waits`), or a port not listened on again once it is free.
#[test]
fn a_port_another_holds_is_told_at_each_doubling_and_listened_on_once_free() {
    each_seed(|seed| {
        warnings::keep();
        let sim = Sim::new(seed);
        let at = SocketAddr::new(SESSION_HOST, PORT);
        let holder = SimTcpDial::on(SESSION_HOST)
            .listen(at)
            .unwrap_or_else(|_| panic!("the port is free"));
        drop(told_of_ports());
        let locator = format!("tcp/{at}");
        let engine = listening_behind(&sim, vec![locator.clone()], OpenRetry::Endless);
        assert_eq!(told_of_ports(), [held(&locator, 1)], "at the open");
        let mut told = Vec::new();
        for refusals in 2..=9 {
            // No wait of the pace is longer, so a try is due after each.
            sim.advance_ms(1_000);
            assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
            told.extend(told_of_ports().into_iter().map(|line| (refusals, line)));
        }
        assert_eq!(
            told,
            [2, 4, 8].map(|so_far| (so_far, held(&locator, so_far))),
            "seed {seed:#x}"
        );
        assert_eq!(listened(&engine).len(), 0, "CONTROL: the port is held");
        drop(holder);
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(listened(&engine).len(), 1, "the port is listened on");
        let peer = sim.tcp_stand_in_dialling(PEER_HOST, at, 0xc1, WhatAmI::Client);
        sim.rest(&engine);
        assert!(peer.established(), "seed {seed:#x}: the peer's link is up");
        assert_eq!(
            told_of_ports(),
            Vec::<String>::new(),
            "nothing more is told"
        );
        drop(engine);
    });
}

/// A port on a link the session's stack does not carry is let go of at the open, told with why and
/// that it is tried no more, and never listened on again, while the port beside it listens. Turned
/// red by such a port paced behind the open as one another socket holds is
/// (`Refusal::listened_again`), or let go of untold.
#[test]
fn a_port_no_link_carries_is_told_once_and_not_listened_on_again() {
    warnings::keep();
    drop(told_of_ports());
    let sim = Sim::new(1);
    let locators = [("tls", PORT), ("tcp", PORT + 1)]
        .map(|(link, port)| format!("{link}/{}", SocketAddr::new(SESSION_HOST, port)));
    let engine = listening_behind(&sim, locators.to_vec(), OpenRetry::Endless);
    let sealed = &locators[0];
    assert_eq!(
        told_of_ports(),
        [format!(
            "listener {sealed}: the session does not listen on it: link_unsupported; \
             not tried again"
        )]
    );
    for _ in 0..8 {
        // No wait of the pace is longer, so a try would be due after each.
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
    }
    assert_eq!(told_of_ports(), Vec::<String>::new(), "told once");
    assert_eq!(listened(&engine).len(), 1, "CONTROL: the tcp/ port listens");
    #[cfg(feature = "call-cause")]
    {
        let slot = wz_session_core::link_restriction::LinkSlot::listener(0).expect("a slot");
        let facts = engine
            .endpoint_facts(slot)
            .expect("the session is open")
            .expect("a port of the config's");
        assert_eq!((facts.tries, facts.failed, facts.up), (1, 1, false));
        assert_eq!(
            facts.cause.kind,
            wz_session_core::link::LinkCauseKind::Endpoint
        );
    }
}

/// Each port is counted on its own: a `udp/` port refused from the open on is told at its own first
/// and second refusal beside a `tcp/` one that listens. Turned red by one count for the session's
/// ports, or by a `udp/` port refused untold.
#[cfg(feature = "udp-listen")]
#[test]
fn each_port_is_told_of_on_its_own() {
    each_seed(|seed| {
        warnings::keep();
        let sim = Sim::new(seed);
        let [tcp, udp] = [PORT, PORT + 1].map(|port| SocketAddr::new(SESSION_HOST, port));
        let streams = SimTcpDial::on(SESSION_HOST)
            .listen(tcp)
            .unwrap_or_else(|_| panic!("the port is free"));
        let datagrams = super::sim::SimUdpSocket::bind(udp).expect("the port is free");
        drop(told_of_ports());
        let locators = [format!("tcp/{tcp}"), format!("udp/{udp}")];
        let engine = listening_behind(&sim, locators.to_vec(), OpenRetry::Endless);
        let [stream, datagram] = &locators;
        assert_eq!(told_of_ports(), [held(stream, 1), held(datagram, 1)]);
        drop(streams);
        sim.advance_ms(1_000);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(told_of_ports(), [held(datagram, 2)], "seed {seed:#x}");
        assert_eq!(listened(&engine).len(), 1, "CONTROL: the tcp/ port listens");
        drop((engine, datagrams));
    });
}

/// A port whose time to be listened on ends is told once more as it is let go of, whatever the
/// count. Turned red by a port let go of untold, after which the session looks reachable for good.
#[test]
fn a_port_let_go_of_is_told_as_not_tried_again() {
    each_seed(|seed| {
        warnings::keep();
        let sim = Sim::new(seed);
        let at = SocketAddr::new(SESSION_HOST, PORT);
        let holder = SimTcpDial::on(SESSION_HOST)
            .listen(at)
            .unwrap_or_else(|_| panic!("the port is free"));
        drop(told_of_ports());
        let locator = format!("tcp/{at}");
        let engine = listening_behind(&sim, vec![locator.clone()], OpenRetry::For { ms: 100 });
        assert_eq!(told_of_ports(), [held(&locator, 1)]);
        sim.advance_ms(100);
        assert_eq!(SessionDrive::step_once(&*engine, 0), Ok(()));
        assert_eq!(
            told_of_ports(),
            [format!(
                "listener {locator}: the session does not listen on it: address_in_use; not \
                 tried again"
            )],
            "seed {seed:#x}"
        );
        drop((engine, holder));
    });
}
