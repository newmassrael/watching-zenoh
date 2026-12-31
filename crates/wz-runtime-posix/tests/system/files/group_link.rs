// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A group's links beside the other sockets of a Linux host, each datagram the kernel's to hand out.

use core::net::{Ipv4Addr, SocketAddr};

use wz_host_test_support::stall::until;
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_runtime_posix::host;
use wz_runtime_posix::multicast::{lay_link, SocketConfig};

/// An address of the scope an organization keeps to itself, which no other test here joins.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 6);

/// A listener for unicast on the port of a group's links on this host hears every datagram sent to its
/// address, bound ahead of the links or behind them, alone at its address or sharing its port, and
/// the links hear their group beside it. The senders' ports differ, by which a host that shares a port
/// chooses among its sockets. The wait for the last of the datagrams ends with it. Turned red by a
/// link bound to every address of the host (`Plan::link_bind_addr`): the listener that shares
/// nothing is refused its port, and one that shares it is not handed each datagram.
#[test]
fn a_listener_beside_a_groups_links_hears_every_datagram_sent_to_it() {
    const SENT: usize = 16;
    let link = |port| {
        let cfg = SocketConfig {
            iface: Some("lo"),
            ..SocketConfig::default()
        };
        lay_link::<host::UdpSocket>(GROUP.into(), port, &cfg).expect("a link on the loopback")
    };
    let is_heard = |socket: &mut host::UdpSocket| {
        let mut buf = [0u8; 16];
        socket.try_recv(&mut buf).expect("a receive").is_some()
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
        let listen = |port| {
            let at = SocketAddr::from((at, port));
            if shares {
                host::UdpSocket::bind_shared(at)
            } else {
                host::UdpSocket::bind(at)
            }
            .unwrap_or_else(|refused| panic!("a listener {form}: {refused:?}"))
        };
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
                for _ in 0..SENT {
                    let sender = host::UdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                        .expect("a sender");
                    sender
                        .send_to(SocketAddr::from((Ipv4Addr::LOCALHOST, port)), b"to one")
                        .expect("a datagram to the listener");
                }
                let mut heard = 0;
                until(std::format!("each datagram at a listener {case}"), || {
                    while is_heard(&mut listener) {
                        heard += 1;
                    }
                    heard == SENT
                });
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
