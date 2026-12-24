// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's TCP as the cooperative engine's WebSocket links.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_host_test_support::stall::until;
use wz_runtime_coop::session_drive::{LinkListener, Locator, SessionDatagramLink, SessionLinks};
use wz_runtime_posix::links::PosixLinks;
use wz_runtime_posix::stream::PosixTcpDial;
use wz_runtime_posix::ws::{PosixWsLinks, PosixWsOpen};
use wz_session_core::link::{BoxedLinkDriver, LinkEndsText, LinkSendOutcome};
use wz_session_core::reliability::Reliability;

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

/// A dial and a listener of the host's links on its loopback upgrade one connection between
/// them, each link names itself a WebSocket, and a batch the client sends arrives whole at
/// the server. Turned red by an opener that dials no connection, draws no entropy, or keeps
/// no time, or by a listener the dial cannot reach.
#[test]
fn a_dial_and_a_listener_upgrade_a_loopback_connection() {
    let links = PosixWsLinks::new(
        PosixLinks::new(LOOPBACK, PosixTcpDial::DEFAULT),
        PosixWsOpen::DEFAULT,
        1,
    );
    let listener = links
        .open_listener(Locator::ws(SocketAddr::new(LOOPBACK, 0)))
        .expect("a listener");
    let port = listener.local().as_ws().expect("a ws/ listener").at.port();
    assert_ne!(port, 0, "the port the host chose");
    let mut dial = links
        .begin_initiator(Locator::ws(SocketAddr::new(LOOPBACK, port)))
        .expect("a dial begun");
    let (mut client, mut server) = (None, None);
    until("both ends upgraded", || {
        if client.is_none() {
            client = dial.poll().map(|made| made.expect("upgraded"));
        }
        if server.is_none() {
            server = listener.accepted().expect("no failure");
        }
        client.is_some() && server.is_some()
    });
    let (client, server) = (client.expect("the client"), server.expect("the server"));
    let ends = client.sink().link_endpoints().expect("both ends");
    assert_eq!(ends.dst.as_str(), format!("ws/127.0.0.1:{port}"));
    let ends = server.sink().link_endpoints().expect("both ends");
    assert_eq!(ends.src.as_str(), format!("ws/127.0.0.1:{port}"));

    assert_eq!(
        client.sink().send_blocking(b"zenoh", Reliability::Reliable),
        LinkSendOutcome::Sent,
        "the client's link takes the batch"
    );
    let mut got = None;
    until("the batch at the server", || {
        server
            .pump()
            .recv_with(&mut |bytes| got = Some(Vec::from(bytes)));
        got.is_some()
    });
    assert_eq!(got.as_deref(), Some(&b"zenoh"[..]));
}
