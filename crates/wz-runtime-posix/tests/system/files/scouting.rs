// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The group socket of a scouting window as the host joins it.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::net::UdpSocket;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_runtime_posix::multicast::bind_scout_group;
use wz_runtime_posix::net::PosixUdpSocket;
use wz_runtime_posix::scouting::ScoutMembers;

/// A window's group socket reads its group and not a datagram sent to the host's address on its
/// port, which a socket bound to its group is never handed. The host's address on that port is
/// another socket's here, which is what chose the port and which tells that the first datagram was
/// delivered before the second was sent: the group's socket, read after the second came, holds that
/// one alone. Turned red by a group socket bound to the wildcard, whose bind the held port refuses.
/// CONTROL: the datagram sent to the group is read.
#[test]
fn a_group_socket_reads_its_group_and_not_a_datagram_sent_to_the_host() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_socket_reads_its_group_and_not_a_datagram_sent_to_the_host),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let hosts = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("the host's address");
    let at = hosts.local_addr().expect("its port");
    let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 78));
    let joined = bind_scout_group::<PosixUdpSocket>(group, at.port()).expect("the group's socket");
    let mut members = ScoutMembers::empty().listening_on_group(joined);
    assert_eq!(members.askers(), 1, "the group's socket, alone, which asks");

    let sender = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a sending socket");
    sender.send_to(b"to-host", at).expect("sent to the host");
    let mut buffer = [0u8; 64];
    // It ends: the datagram above is sent to this socket's own address.
    let (len, _) = hosts.recv_from(&mut buffer).expect("the host's datagram");
    assert_eq!(&buffer[..len], b"to-host");
    sender
        .send_to(b"to-group", SocketAddr::new(group, at.port()))
        .expect("sent to the group");
    // It ends: the datagram above is sent to the group this socket joined.
    members.wait(-1);
    let mut seen = Vec::new();
    while members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())) {}
    assert_eq!(seen, [b"to-group".to_vec()]);
}
