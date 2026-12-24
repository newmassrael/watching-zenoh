//
// Copyright (c) 2023 ZettaScale Technology
//
// This program and the accompanying materials are made available under the
// terms of the Eclipse Public License 2.0 which is available at
// http://www.eclipse.org/legal/epl-2.0, or the Apache License, Version 2.0
// which is available at https://www.apache.org/licenses/LICENSE-2.0.
//
// SPDX-License-Identifier: EPL-2.0 OR Apache-2.0
//
// Contributors:
//   ZettaScale Zenoh Team, <zenoh@zettascale.tech>
//
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
// Modified by newmassrael in 2026 for watching-zenoh. Derived from zenoh 1.10.2, file
// src/net/runtime/orchestrator.rs (https://github.com/eclipse-zenoh/zenoh, tag 1.10.2). This is a partial
// derivative and a modified one: what is here are this crate's own tests of
// a multicast group sessions join on the host's stack;
// upstream has no file of them, and none of them is upstream's.

//! Members of a multicast group on the host's loopback, on the cooperative engine: each hears the
//! other's beacons and puts, and is a multicast transport of the other from its beacon until its Close.
//! The host's multicast is the subject. On the loopback the datagrams stay on the host, where a firewall
//! that drops inbound multicast on a NIC never sees them.

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

use wz_host_test_support::stall::until;
use zenoh::{qos::CongestionControl, Session, Wait};

use super::{opened, peer};

/// The group the members meet in, whose port the kernel chooses for the first of them.
const GROUP: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 233);

/// Whether each transport `session` holds to `other` is a multicast one, in the order the session lists
/// them.
fn transports_to(session: &Session, other: &Session) -> Vec<bool> {
    let transports = session.info().transports().wait();
    transports
        .filter(|transport| *transport.zid() == other.zid())
        .map(|transport| transport.is_multicast())
        .collect()
}

/// A member of the group at `port` whose peers let go of it by its silence only after an hour, so one
/// that leaves sooner left by its Close; a TCP endpoint stands beside the group, as zenoh's runtime
/// holds both.
fn member(port: u16) -> Session {
    let group = format!("udp/{GROUP}:{port}#iface=127.0.0.1");
    let mut config = peer(&["tcp/127.0.0.1:0", &group], &[]);
    config
        .insert_json5("transport/link/tx/lease", "3600000")
        .expect("a key zenoh reads");
    opened(config)
}

/// Two members of a group of its own that hold each other as a multicast transport each, once the host
/// is seen to deliver a datagram sent to the group on its loopback to a socket joined to it there, by the
/// standard library's sockets alone: the CONTROL that tells a host that carries no multicast on its
/// loopback, which says so by the wait it ends in, from a session that joins nothing.
fn two_members() -> [Session; 2] {
    let joined = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a socket");
    joined
        .join_multicast_v4(&GROUP, &Ipv4Addr::LOCALHOST)
        .expect("the host joins a group on its loopback");
    joined.set_nonblocking(true).expect("a read that returns");
    let port = joined.local_addr().expect("its address").port();
    // Bound to the loopback's address, the datagram to the group leaves by the loopback.
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    sender
        .send_to(b"control", SocketAddrV4::new(GROUP, port))
        .expect("the host sends to the group");
    let mut read = [0u8; 16];
    let length = until(
        "CONTROL: the host delivering a datagram to its group",
        || joined.recv_from(&mut read).ok().map(|(length, _)| length),
    );
    assert_eq!(&read[..length], b"control");

    let first = member(0);
    let locators = first.info().locators().wait();
    let given = locators
        .iter()
        .find_map(|at| {
            let port = at.to_string();
            port.strip_prefix(&format!("udp/{GROUP}:"))?.parse().ok()
        })
        .unwrap_or_else(|| panic!("the port of the group it joined: {locators:?}"));
    assert_ne!(given, 0, "the port it was given");
    let second = member(given);
    for (one, other) in [(&first, &second), (&second, &first)] {
        until("a member hearing the other's beacon", || {
            !transports_to(one, other).is_empty()
        });
        assert_eq!(transports_to(one, other), [true], "a multicast transport");
    }
    [first, second]
}

/// A put of one datagram and one of many each reach the other member of a group joined on port 0, whose
/// listener says the port it was given, both ways. Neither lists the other among its peers: zenoh lists
/// the peers of its unicast transports alone (`zenoh/src/net/runtime/mod.rs` @
/// `.block_in_place(self.manager().get_transports_unicast())`). Turned red by a listener that says port 0,
/// by a group table held to fixed rows below zenoh's default `transport/multicast/max_sessions`
/// (`grow-with-peers`), which refuses the open, or by a peer list that counts a group's members; never
/// answers with links that join no group (`joined`), a put whose fragments the other end does not put
/// together, or a member that reads a datagram into less than the group's batch.
#[test]
fn a_put_of_a_datagram_and_one_of_many_each_cross_a_group_of_a_given_port() {
    let [first, second] = two_members();
    for (from, to) in [(&second, &first), (&first, &second)] {
        let subscriber = to.declare_subscriber("lab/group/sizes").wait();
        let subscriber = subscriber.expect("declares");
        for size in [1_024, 100_000] {
            from.put("lab/group/sizes", vec![0u8; size])
                .congestion_control(CongestionControl::Block)
                .wait()
                .expect("puts");
            let heard = subscriber.recv().expect("the subscriber stands");
            assert_eq!(heard.payload().len(), size);
        }
        subscriber.undeclare().wait().expect("undeclares");
    }
    for member in [&first, &second] {
        assert_eq!(member.info().peers_zid().wait().count(), 0);
    }
}

/// Each member of a group is a multicast transport of the other from when it has heard the other's
/// beacon, and a member that closes is gone by the Close it sends on the group, as zenoh's members are
/// (`zenoh/src/net/runtime/mod.rs` @ `.map(|ref peer| Transport::new(peer, true));`;
/// `io/zenoh-transport/src/multicast/rx.rs` @ `self.del_peer(&locator, reason)?;`). Turned red by a
/// member listed as a unicast one, or an open refused for listening on a group beside a TCP endpoint;
/// never answers with a member that is no transport, or one left after its Close.
#[test]
fn a_member_is_a_multicast_transport_from_its_beacon_until_its_close() {
    let [first, second] = two_members();
    second.close().wait().expect("closes");
    until(
        "the member that closed leaving the other's transports",
        || transports_to(&first, &second).is_empty(),
    );
}
