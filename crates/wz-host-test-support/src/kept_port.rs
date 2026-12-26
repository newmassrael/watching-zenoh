// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A TCP port of the loopback that the kernel chose and a test keeps, for a listener whose program
//! is told a port and tells none: a session of the C ABI under test, or a stock zenohd.
//!
//! The port is bound for as long as the test holds it, so it is never let go before the listener
//! binds it: no bind of port 0 is handed it, no dial leaves from it, and a bind that does not say
//! it shares is refused. A listener that sets `SO_REUSEADDR`, as every wz listener and zenohd's do,
//! binds beside it, since this end never listens, and is the one that takes the dials. Linux and
//! Windows answer so; another kernel lets no second socket bind a port by that option alone.

use std::net::{Ipv4Addr, SocketAddrV4};

use socket2::{Domain, Socket, Type};

/// A port of `127.0.0.1` this process holds until it is dropped.
#[must_use = "the port is the test's only while this is held"]
pub struct KeptPort {
    _socket: Socket,
    port: u16,
}

impl KeptPort {
    /// A port the kernel chose.
    pub fn take() -> Self {
        let socket = Socket::new(Domain::IPV4, Type::STREAM, None).expect("a TCP socket");
        socket.set_reuse_address(true).expect("SO_REUSEADDR");
        let any = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0);
        socket.bind(&any.into()).expect("a port of the loopback");
        let at = socket.local_addr().expect("the address it is bound to");
        let port = at.as_socket_ipv4().expect("an IPv4 address").port();
        Self {
            _socket: socket,
            port,
        }
    }

    /// Its number.
    pub fn port(&self) -> u16 {
        self.port
    }
}
