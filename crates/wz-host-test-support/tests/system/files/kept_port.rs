// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A port a test keeps, as the kernel that holds it answers for it.

use std::net::{TcpListener, TcpStream};

use socket2::{Domain, Socket, Type};
use wz_host_test_support::kept_port::KeptPort;

/// The port is held: a bind that does not share it is refused, a dial of it is refused while nothing
/// listens there, and a listener that shares it takes the dials, one after another of them. The
/// option is stated and not left to `TcpListener::bind`, which sets it on some hosts alone. Turned
/// red by a socket let go before it is handed over, which the plain bind then takes, one bound
/// without the option, which refuses the listener, or one that listens, which takes the first dial
/// itself.
#[test]
fn a_kept_port_is_shared_with_a_listener_and_no_one_else() {
    let kept = KeptPort::take();
    let at = ("127.0.0.1", kept.port());
    let plain = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a TCP socket");
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], kept.port()));
    assert!(plain.bind(&address.into()).is_err(), "a plain bind");
    assert!(TcpStream::connect(at).is_err(), "nothing listens yet");
    for _ in 0..2 {
        let listener = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a TCP socket");
        listener.set_reuse_address(true).expect("SO_REUSEADDR");
        listener
            .bind(&address.into())
            .expect("a bind beside the kept port");
        listener.listen(1).expect("a listener beside the kept port");
        let listener = TcpListener::from(listener);
        let dialled = TcpStream::connect(at).expect("the listener takes the dial");
        let (_, from) = listener.accept().expect("the dial");
        assert_eq!(dialled.local_addr().expect("the dial's address"), from);
    }
}
