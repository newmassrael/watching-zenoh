// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The buffers of a socket, asked for and read back from the kernel that holds them.

use std::net::{TcpListener, TcpStream};

use wz_host_test_support::socket_buffers::{asked, hold_sockets_of, of_listener, of_socket};

const HELD: libc::c_int = 8192;

/// A listener's buffers are found by its port and read as the kernel holds them for the size it was
/// asked for; one asked for nothing reads otherwise (the CONTROL). Turned red by a search that finds
/// another socket or reads the wrong option.
#[test]
fn a_listeners_buffers_are_read_by_its_port() {
    let wanted = asked(HELD, HELD);
    let own = TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
    let own_port = own.local_addr().expect("its port").port();
    let sized = TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
    let port = sized.local_addr().expect("its port").port();
    assert_eq!(hold_sockets_of(port, HELD), 1);
    assert_eq!(of_listener(port), wanted);
    assert_ne!(of_listener(own_port), wanted, "CONTROL: the kernel's own");
}

/// The two sizes are asked for and read apart: a probe asked for one size each way answers each
/// under its own name. Turned red by reading one option for the other.
#[test]
fn the_two_sizes_are_read_under_their_own_names() {
    let (small, large) = (asked(HELD, HELD), asked(2 * HELD, 2 * HELD));
    let mixed = asked(HELD, 2 * HELD);
    assert_eq!((mixed.send, mixed.receive), (small.send, large.receive));
    assert_ne!(small.send, large.send, "CONTROL: the two sizes read apart");
}

/// Every socket of a port is asked for the size, the listener and both ends of a connection to it,
/// and no socket of another port is (the CONTROL). Turned red by a search that leaves out an end or
/// takes a socket by anything but the port.
#[test]
fn the_sockets_of_a_port_are_held_to_the_size_asked() {
    let connection = || {
        let listener = TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
        let at = listener.local_addr().expect("its port");
        let dialled = TcpStream::connect(at).expect("a connection");
        let (accepted, _) = listener.accept().expect("the connection is taken");
        (listener, dialled, accepted, at.port())
    };
    let (listener, dialled, accepted, port) = connection();
    let (_other, other_dialled, other_accepted, _) = connection();
    assert_eq!(hold_sockets_of(port, HELD), 3);
    let wanted = asked(HELD, HELD);
    assert_eq!(of_socket(&listener), wanted, "the listener");
    assert_eq!(of_socket(&dialled), wanted, "the end that dialled");
    assert_eq!(of_socket(&accepted), wanted, "the end accepted");
    assert_ne!(of_socket(&other_dialled), wanted, "CONTROL");
    assert_ne!(of_socket(&other_accepted), wanted, "CONTROL");
}
