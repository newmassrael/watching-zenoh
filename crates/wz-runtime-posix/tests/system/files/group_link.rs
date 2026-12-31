// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group's links beside the other sockets of a Linux host, each datagram the kernel's to hand out.

use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_host_test_support::stall::until;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::host;
use wz_runtime_posix::multicast::{lay_link, SocketConfig};

/// An address of the scope an organization keeps to itself, which no other test here joins.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 6);

/// How many datagrams a listener is sent, each from a port of its own.
const SENT: usize = 16;

/// A listener for unicast on `port` of `at`, which shares it with others where `shares`.
fn listen(at: IpAddr, port: u16, shares: bool) -> host::UdpSocket {
    let at = SocketAddr::new(at, port);
    if shares {
        host::UdpSocket::bind_shared(at)
    } else {
        host::UdpSocket::bind(at)
    }
    .unwrap_or_else(|refused| panic!("a listener at {at}, its port shared: {shares}: {refused:?}"))
}

/// Whether a datagram was queued on `socket`, taken.
fn is_heard(socket: &mut host::UdpSocket) -> bool {
    let mut buf = [0u8; 16];
    socket.try_recv(&mut buf).expect("a receive").is_some()
}

/// Send [`SENT`] datagrams to `listener` at `here`, the loopback's address, and wait until it heard
/// each. The senders' ports differ, by which a host that shares a port chooses among its sockets.
fn hears_all_sent_to_it(listener: &mut host::UdpSocket, here: IpAddr, case: &str) {
    let to = SocketAddr::new(here, listener.local().port());
    for _ in 0..SENT {
        let sender = host::UdpSocket::bind(SocketAddr::new(here, 0)).expect("a sender");
        sender
            .send_to(to, b"to one")
            .expect("a datagram to the listener");
    }
    let mut heard = 0;
    until(std::format!("each datagram at a listener {case}"), || {
        while is_heard(listener) {
            heard += 1;
        }
        heard == SENT
    });
}

/// A listener for unicast on the port of a group's links on this host hears every datagram sent to its
/// address, bound ahead of the links or behind them, alone at its address or sharing its port, and
/// the links hear their group beside it. The wait for the last of the datagrams ends with it. Turned
/// red by a link bound to every address of the host (`Plan::link_bind_addr`): the listener that shares
/// nothing is refused its port, and one that shares it is not handed each datagram.
#[test]
fn a_listener_beside_a_groups_links_hears_every_datagram_sent_to_it() {
    let link = |port| {
        let cfg = SocketConfig {
            iface: Some("lo"),
            ..SocketConfig::default()
        };
        lay_link::<host::UdpSocket>(GROUP.into(), port, &cfg).expect("a link on the loopback")
    };
    for (form, at, shares) in [
        ("alone at its address", Ipv4Addr::LOCALHOST, false),
        ("at its address, its port shared", Ipv4Addr::LOCALHOST, true),
        (
            "at every address, its port shared",
            Ipv4Addr::UNSPECIFIED,
            true,
        ),
    ] {
        let listen = |port| listen(at.into(), port, shares);
        for count in [1usize, 2] {
            for is_first in [true, false] {
                let (mut listener, mut links) = if is_first {
                    let listener = listen(0);
                    let port = listener.local().port();
                    let links: Vec<_> = (0..count).map(|_| link(port)).collect();
                    (listener, links)
                } else {
                    let first = link(0);
                    let port = first.group.port();
                    let rest = (1..count).map(|_| link(port));
                    let links: Vec<_> = core::iter::once(first).chain(rest).collect();
                    (listen(port), links)
                };
                let port = listener.local().port();
                let case = std::format!("{form}, first: {is_first}, beside {count}");
                hears_all_sent_to_it(&mut listener, Ipv4Addr::LOCALHOST.into(), &case);
                assert!(
                    links.iter_mut().all(|link| !is_heard(&mut link.read)),
                    "none of them at a link: {case}"
                );
                let member = link(port);
                member
                    .write
                    .send_to(member.group, b"to all")
                    .expect("a datagram to the group");
                for link in &mut links {
                    until(
                        std::format!("the group's datagram at a link: {case}"),
                        || is_heard(&mut link.read),
                    );
                }
            }
        }
    }
}

wz_runtime_coop::with_heap_link_seams! {
/// A listener for unicast on the port of a link of several groups hears every datagram sent to its
/// address, whichever of them was bound first, in either family, and the link hears each of its groups
/// beside it, each datagram once and none of the listener's. A second datagram to each group comes
/// behind whatever the host handed the link of the first. Turned red by a link of several groups bound
/// to every address of the host (`Plan::link_bind_addr`), one that reads the socket of its first group
/// alone, or one that is handed a group by two sockets.
#[cfg(feature = "host-multicast")]
#[test]
fn a_listener_beside_a_link_of_several_groups_hears_every_datagram_sent_to_it() {
    use core::net::Ipv6Addr;

    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
    use wz_runtime_coop::group_transport::{GroupHalves, GroupReceive, GroupRx};
    use wz_runtime_posix::multicast::{bind_link, HostGroupTransport, LinkSockets};

    // Its device reaches a group of either family, which the loopback does not.
    if enter_network(
        "scouting-interfaces",
        &libtest_name!(a_listener_beside_a_link_of_several_groups_hears_every_datagram_sent_to_it),
        &[],
    ) == NetworkRun::RanInChild
    {
        return;
    }

    let half = |link: LinkSockets<host::UdpSocket>| {
        let rx: GroupRx<std::vec::Vec<u8>> = GroupRx::lent_or_own(None, || std::vec![0; 64]);
        let GroupHalves { transport, receive } =
            HostGroupTransport::laid(link, rx, 1).expect("the host has room");
        (transport, receive)
    };
    let v4 = |last| IpAddr::V4(Ipv4Addr::new(239, 255, 77, last));
    let v6 = |last| IpAddr::V6(Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x77, last));
    for (groups, here, every) in [
        (
            [v4(14), v4(15), v4(16)],
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        ),
        (
            [v6(14), v6(15), v6(16)],
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        ),
    ] {
        let [group, joins @ ..] = groups;
        let link = |port| {
            let cfg = SocketConfig {
                iface: Some("wzhost0"),
                extra_joins: &joins,
                ..SocketConfig::default()
            };
            bind_link::<host::UdpSocket>(group, port, &cfg).expect("a link of three groups")
        };
        for (at, shares) in [(here, false), (here, true), (every, true)] {
            for is_first in [true, false] {
                let case = std::format!("at {at}, shared: {shares}, first: {is_first}");
                let (mut listener, link) = if is_first {
                    let listener = listen(at, 0, shares);
                    let port = listener.local().port();
                    (listener, link(port))
                } else {
                    let link = link(0);
                    (listen(at, link.group.port(), shares), link)
                };
                let port = link.group.port();
                let (_sends, mut link) = half(link);
                hears_all_sent_to_it(&mut listener, here, &case);
                let member = {
                    let cfg = SocketConfig {
                        iface: Some("wzhost0"),
                        ..SocketConfig::default()
                    };
                    lay_link::<host::UdpSocket>(group, port, &cfg).expect("a member")
                };
                let mut heard = std::vec::Vec::new();
                let mut sent = std::vec::Vec::new();
                for round in 0..2u8 {
                    for (at, group) in (0u8..).zip(groups) {
                        member
                            .write
                            .send_to(SocketAddr::new(group, port), &[round, at])
                            .expect("a datagram to a group");
                        sent.push(std::vec![round, at]);
                    }
                    until(std::format!("a datagram of each group {case}"), || {
                        while link.recv_with(&mut |bytes, _| heard.push(bytes.to_vec())) {}
                        sent.iter().all(|sent| heard.contains(sent))
                    });
                }
                heard.sort();
                sent.sort();
                assert_eq!(heard, sent, "each once, and none of the listener's: {case}");
            }
        }
    }
}
}
