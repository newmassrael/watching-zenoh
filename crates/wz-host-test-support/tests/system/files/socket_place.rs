// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The port of a datagram socket, found by the address it is bound to.

use std::net::{TcpListener, UdpSocket};

use wz_host_test_support::socket_place::{datagram_port_at, own_address};

/// The port read at an address is that of the UDP socket there, and no other's: not a stream
/// socket's at the address, nor a UDP socket's at another one. Turned red by a search that takes a
/// socket by its kind or its address alone.
#[test]
fn a_datagram_sockets_port_is_read_by_its_address() {
    let (own, other) = (own_address(), own_address());
    assert_ne!(own, other, "each is answered once");
    let _stream = TcpListener::bind((own, 0)).expect("a stream socket at the address");
    let elsewhere = UdpSocket::bind((other, 0)).expect("a datagram socket elsewhere");
    let socket = UdpSocket::bind((own, 0)).expect("a datagram socket at the address");
    let port = |of: &UdpSocket| of.local_addr().expect("its address").port();
    assert_eq!(datagram_port_at(own), port(&socket));
    assert_eq!(datagram_port_at(other), port(&elsewhere));
}
