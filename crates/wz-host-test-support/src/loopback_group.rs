// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A multicast group of a test's own on the host's loopback, where no NIC and no firewall sees its
//! datagrams, for the tests whose sessions meet in one.

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

use crate::stall::until;

/// A socket joined to `group` on the loopback, on a port the kernel gave it alone, once the host is
/// seen to deliver a datagram there: a host that carries no multicast on its loopback says so by the
/// wait this ends in, not by a session that hears nothing. While the socket is held no other test is
/// given the port, and the sockets that share a group's port, as every member's does, bind it.
pub fn loopback_group(group: Ipv4Addr) -> UdpSocket {
    let joined = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).expect("a socket");
    // Set once the port is its own: set before, the kernel may pick one that others share.
    socket2::SockRef::from(&joined)
        .set_reuse_address(true)
        .expect("a port others may share");
    joined
        .join_multicast_v4(&group, &Ipv4Addr::LOCALHOST)
        .expect("the host joins a group on its loopback");
    joined.set_nonblocking(true).expect("a read that returns");
    let port = joined.local_addr().expect("its address").port();
    // Bound to the loopback's address, the datagram to the group leaves by the loopback.
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).expect("a socket");
    sender
        .send_to(b"control", SocketAddrV4::new(group, port))
        .expect("the host sends to the group");
    let mut read = [0u8; 16];
    let length = until(
        "CONTROL: the host delivering a datagram to its group",
        || joined.recv_from(&mut read).ok().map(|(length, _)| length),
    );
    assert_eq!(&read[..length], b"control");
    joined
}
