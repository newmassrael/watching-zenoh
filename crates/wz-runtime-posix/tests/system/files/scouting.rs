// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The group socket of a scouting window as the host joins it.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};
#[cfg(target_os = "linux")]
use core::net::{Ipv6Addr, SocketAddrV6};
use std::net::UdpSocket;

use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
use wz_host_test_support::stall::until;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::host;
#[cfg(target_os = "linux")]
use wz_runtime_posix::interfaces::interface_named;
use wz_runtime_posix::multicast::bind_scout_group;
use wz_runtime_posix::scouting::ScoutMembers;

/// The window of `group`'s socket on `port` alone, which asks.
fn listening(group: IpAddr, port: u16) -> ScoutMembers<host::UdpSocket> {
    let joined = bind_scout_group::<host::UdpSocket>(group, port).expect("the group's socket");
    ScoutMembers::empty().listening_on_group(joined)
}

/// The next datagram `members` read.
fn next(members: &mut ScoutMembers<host::UdpSocket>, what: &str) -> Vec<u8> {
    until(what, || {
        let mut seen = None;
        members.drain(&mut [0u8; 64], |datagram| seen = Some(datagram.to_vec()));
        seen
    })
}

/// A window's group socket is handed the Scout the window itself sent and what a stranger sends to
/// the group, and nothing of another group on the same port: the other group's socket has its
/// datagram before the window asks, so a socket that hears both groups would read that one first.
/// Turned red by a socket that joins another group than the one it is told, or that asks a group
/// its own host does not hear.
#[test]
fn a_group_socket_hears_its_own_scout_and_a_stranger_and_no_other_group() {
    if enter_network(
        "multicast-loopback",
        &libtest_name!(a_group_socket_hears_its_own_scout_and_a_stranger_and_no_other_group),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let probe =
        host::UdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).expect("a port");
    let port = probe.local().port();
    let asked = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 79));
    let other = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 80));
    let mut window = listening(asked, port);
    let mut elsewhere = listening(other, port);
    let stranger = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a sending socket");

    stranger
        .send_to(b"elsewhere", (other, port))
        .expect("sent to the other group");
    assert_eq!(next(&mut elsewhere, "the other group's"), b"elsewhere");

    assert!(window.send(b"scout"), "the window asks its group");
    assert_eq!(next(&mut window, "the window's own Scout"), b"scout");
    stranger
        .send_to(b"answer", (asked, port))
        .expect("sent to the group");
    assert_eq!(next(&mut window, "the stranger's answer"), b"answer");
}

/// The group socket of an IPv6 group of a link's own scope hears the window's own Scout and a
/// stranger's datagram on the host's interface, as one of a wider group does, which is the
/// CONTROL. Turned red by a socket bound to the group without the zone of an interface, which the
/// host refuses.
#[cfg(target_os = "linux")]
#[test]
fn a_group_of_a_links_own_scope_is_heard_as_a_wider_one_is() {
    if enter_network(
        "scouting-interfaces",
        &libtest_name!(a_group_of_a_links_own_scope_is_heard_as_a_wider_one_is),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }
    let on = interface_named("wzhost0", true)
        .expect("the network holds it")
        .expect("it holds an IPv6 address");
    for scope in [0xff05, 0xff02] {
        let probe = host::UdpSocket::bind_shared(SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)))
            .expect("a port");
        let port = probe.local().port();
        let stranger = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).expect("a sending socket");
        let group = Ipv6Addr::new(scope, 0, 0, 0, 0, 0, 0x91, 0x79);
        let mut window = listening(group.into(), port);
        assert!(window.send(b"scout"), "the window asks {group}");
        assert_eq!(next(&mut window, "the window's own Scout"), b"scout");
        stranger
            .send_to(b"answer", SocketAddrV6::new(group, port, 0, on.index))
            .expect("sent to the group");
        assert_eq!(next(&mut window, "the stranger's answer"), b"answer");
    }
}

/// A window's group socket reads its group and not a datagram sent to the host's address on its
/// port, which a socket bound to its group is never handed. The host's address on that port is
/// another socket's here, which is what chose the port and which tells that the first datagram was
/// delivered before the second was sent: the group's socket, read after the second came, holds that
/// one alone. Turned red by a group socket bound to the wildcard, whose bind the held port refuses.
/// CONTROL: the datagram sent to the group is read.
#[cfg(unix)]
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
    let mut members = listening(group, at.port());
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
