// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_session_core::scout_responder::{hello_datagram, ResponderIdentity};
use wz_session_core::WhatAmI;

use super::{advertised, wire_zid, ResponderSockets};

/// A Scout as zenoh writes one with no zid, asking for the roles `what` names
/// (Router=1, Peer=2, Client=4).
fn scout(what: u8) -> [u8; 3] {
    [0x01, 0x09, what]
}

/// A peer of zid `[0xb1]` reached at `tcp/127.0.0.1:7447`.
fn peer() -> ResponderIdentity {
    ResponderIdentity::try_new(
        WhatAmI::Peer,
        vec![0xb1],
        vec!["tcp/127.0.0.1:7447".to_owned()],
    )
    .expect("a zid of one byte")
}

/// The responder's sockets over the loopback: the "group" is the loopback address itself, which
/// a socket binds and a Scout is sent to as to a group, and no membership is needed.
fn on_loopback() -> ResponderSockets<PosixUdpSocket> {
    ResponderSockets::open(IpAddr::V4(Ipv4Addr::LOCALHOST), 0, Some("127.0.0.1"))
        .expect("the group socket binds")
        .expect("a reply socket by the loopback")
}

/// What `asker` reads within a second, with where it came from.
fn read(asker: &PosixUdpSocket) -> Option<(Vec<u8>, SocketAddr)> {
    let mut buffer = [0u8; 512];
    asker.wait_readable(1_000);
    match asker.try_recv(&mut buffer) {
        Ok(Some((len, from))) => buffer.get(..len).map(|bytes| (bytes.to_vec(), from)),
        _ => None,
    }
}

/// An endpoint bound to the unspecified address is told at the host's addresses, the loopback one
/// only to an asker on the host; one bound to an address is told as it is to both; the metadata is
/// told and the configuration is not; a path is told as it is; a locator two endpoints stand for
/// is told once. Turned red by an unspecified address told, a loopback told beside, or the `#`
/// part told.
#[test]
fn a_hello_names_where_the_node_listens_as_an_asker_can_reach_it() {
    let local = [
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::new(192, 168, 7, 2)),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
    ];
    let listening = [
        "tcp/0.0.0.0:7447#iface=eth0".to_owned(),
        "udp/192.168.7.2:7448?rel=0".to_owned(),
        "tcp/192.168.7.2:7447".to_owned(),
        "unixsock-stream/tmp/wz.sock".to_owned(),
    ];
    let (on_host, beside) = advertised(&listening, &local);
    assert_eq!(
        on_host,
        [
            "tcp/127.0.0.1:7447",
            "tcp/192.168.7.2:7447",
            "udp/192.168.7.2:7448?rel=0",
            "unixsock-stream/tmp/wz.sock",
        ]
    );
    assert_eq!(
        beside,
        [
            "tcp/192.168.7.2:7447",
            "udp/192.168.7.2:7448?rel=0",
            "unixsock-stream/tmp/wz.sock",
        ]
    );
    assert_eq!(advertised(&[], &local), (Vec::new(), Vec::new()));
}

/// A zid is told up to its last non-zero byte, and one of no non-zero byte whole.
#[test]
fn a_hello_tells_the_zid_as_zenoh_writes_it() {
    let mut zid = [0u8; 16];
    zid[0] = 0xb1;
    zid[2] = 0x07;
    assert_eq!(wire_zid(&zid), [0xb1, 0x00, 0x07]);
    assert_eq!(wire_zid(&[0u8; 16]), [0u8; 16]);
}

/// A Scout for the node's role is answered with its Hello, from its reply socket to the asker; one
/// for another role is not, nor one from the node's own reply socket, and a node `identity` names
/// as none answers nothing. The CONTROL is the first answer. Turned red by a reply to the group
/// rather than the asker, an answer to another role's Scout, or one to the node's own datagram.
#[test]
fn a_scout_for_the_nodes_role_is_answered_to_the_asker_by_its_reply_socket() {
    let sockets = on_loopback();
    let asker = PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("an asker");
    let mut buffer = vec![0u8; 2048];
    let mut identity = || Some(peer());

    asker
        .send_to(sockets.heard_at(), &scout(0b010))
        .expect("a Scout for peers");
    assert!(sockets.answer(1_000, &mut buffer, &mut identity));
    let (hello, from) = read(&asker).expect("CONTROL: the Scout is answered");
    assert_eq!(hello, hello_datagram(&peer()).expect("a Hello"));
    assert_eq!(Some(&from), sockets.own.first());

    asker
        .send_to(sockets.heard_at(), &scout(0b001))
        .expect("a Scout for routers");
    assert!(sockets.answer(1_000, &mut buffer, &mut identity));
    assert_eq!(read(&asker), None, "a peer answered a Scout for routers");

    let own = sockets.replies.first().expect("a reply socket");
    own.send_to(sockets.heard_at(), &scout(0b111))
        .expect("a Scout from the node's own socket");
    assert!(sockets.answer(1_000, &mut buffer, &mut identity));
    assert_eq!(read(own), None, "the node answered its own datagram");

    asker
        .send_to(sockets.heard_at(), &scout(0b010))
        .expect("a Scout for peers");
    assert!(sockets.answer(1_000, &mut buffer, &mut || None));
    assert_eq!(read(&asker), None, "a node that is none answered");
}
