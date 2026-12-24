// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group's members on this host, a datagram between them carried by the kernel.

use core::net::{Ipv4Addr, SocketAddr};

use wz_host_test_support::stall::until;
use wz_runtime_coop::group_transport::{GroupInterface, GroupTransport};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::group::GroupSockets;
use wz_runtime_posix::host;

/// An address of the scope an organization keeps to itself, which no other test here joins.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 5);

/// Two members of a group on one port of this host, joined on its loopback adapter, so the test
/// does not depend on what the host routes: a datagram one sends reaches the other, from the port
/// the sender sends from. The wait ends at the datagram `a` sends before it, and fails where the
/// socket `b` reads failed. Turned red by a member that sends from another port than its sender's,
/// or that passes over another member's datagram as its own.
#[test]
fn a_datagram_one_member_sends_reaches_another_with_the_senders_own_port() {
    let loopback = GroupInterface::V4(Ipv4Addr::LOCALHOST);
    let probe =
        host::UdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).expect("a port");
    let group = SocketAddr::from((GROUP, probe.local().port()));
    let mut a =
        GroupSockets::<host::UdpSocket, 256>::join(group, loopback, None).expect("member a");
    let mut b =
        GroupSockets::<host::UdpSocket, 256>::join(group, loopback, None).expect("member b");
    let a_port = a.sender_port().expect("a sender");
    a.send_to_group(b"hello group");
    assert!(a.carrier_up(), "the send failed: {:?}", a.failure());
    let (bytes, src) = until("the group's datagram at its other member", || {
        let mut seen = None;
        b.recv_with(&mut |bytes, src| seen = Some((bytes.to_vec(), src)));
        assert!(b.carrier_up(), "the receive failed: {:?}", b.failure());
        seen
    });
    assert_eq!(bytes, b"hello group");
    assert_eq!(
        src.port(),
        a_port,
        "the source names the member that sent it"
    );
}
