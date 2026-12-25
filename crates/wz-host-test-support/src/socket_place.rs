// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the kernel holds a socket of this process and how it marks what the socket sends, for the
//! tests that read back what an endpoint's `iface`, `bind` and `dscp` gave a link's socket.

use std::net::{Ipv4Addr, SocketAddrV4};

use libc::c_int;

use crate::socket_buffers::{descriptors, listens_on, option_of, port_of};
use crate::stall::until;

/// What the kernel reports of an IPv4 socket's place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The device the socket is bound to (`SO_BINDTODEVICE`), empty where it is bound to none.
    pub device: String,
    /// The traffic class of the packets it sends (`IP_TOS`).
    pub class: c_int,
    /// The address it is bound to.
    pub local: SocketAddrV4,
}

/// The place of the socket `fd`.
#[track_caller]
pub fn of(fd: c_int) -> Place {
    Place {
        device: device_of(fd),
        class: class_of(fd),
        local: local_of(fd),
    }
}

/// The place of this process's TCP socket that listens on `port` of IPv4, once one does: a session
/// may bind its listeners behind its open.
#[track_caller]
pub fn of_listener(port: u16) -> Place {
    until(format_args!("a listener on port {port}"), || {
        descriptors().find(|&fd| listens_on(fd, port)).map(of)
    })
}

/// The place of this process's UDP socket bound to `port` of IPv4, once one is.
#[track_caller]
pub fn of_datagram_port(port: u16) -> Place {
    until(format_args!("a datagram socket on port {port}"), || {
        descriptors()
            .find(|&fd| {
                option_of(fd, libc::SO_TYPE) == Some(libc::SOCK_DGRAM)
                    && port_of(fd, libc::getsockname) == Some(port)
            })
            .map(of)
    })
}

/// The place of this process's socket connected to `port` of IPv4, once one is.
#[track_caller]
pub fn of_dial_to(port: u16) -> Place {
    until(format_args!("a socket connected to port {port}"), || {
        descriptors()
            .find(|&fd| port_of(fd, libc::getpeername) == Some(port))
            .map(of)
    })
}

/// The device `fd` is bound to, by its name.
#[track_caller]
fn device_of(fd: c_int) -> String {
    let mut name = [0u8; libc::IFNAMSIZ];
    let mut len = name.len() as libc::socklen_t;
    // SAFETY: `name` holds `len` bytes, and `len` is live for the call.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            name.as_mut_ptr().cast(),
            &mut len,
        )
    };
    assert_eq!(rc, 0, "a socket's device is read");
    let held = &name[..len as usize];
    let end = held.iter().position(|byte| *byte == 0);
    String::from_utf8_lossy(&held[..end.unwrap_or(held.len())]).into_owned()
}

/// The traffic class of what `fd` sends.
#[track_caller]
fn class_of(fd: c_int) -> c_int {
    let mut class: c_int = 0;
    let mut len = core::mem::size_of::<c_int>() as libc::socklen_t;
    // SAFETY: `class` and `len` are live and writable, and `len` is `class`'s size.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::IPPROTO_IP,
            libc::IP_TOS,
            (&mut class as *mut c_int).cast(),
            &mut len,
        )
    };
    assert_eq!(rc, 0, "a socket's traffic class is read");
    class
}

/// The IPv4 address `fd` is bound to.
#[track_caller]
fn local_of(fd: c_int) -> SocketAddrV4 {
    // SAFETY: an all-zero `sockaddr_in` is a valid value of the plain C struct.
    let mut at: libc::sockaddr_in = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: `at` and `len` are live and writable, and `len` is `at`'s size.
    let rc = unsafe { libc::getsockname(fd, (&mut at as *mut libc::sockaddr_in).cast(), &mut len) };
    assert_eq!(rc, 0, "a socket's address is read");
    SocketAddrV4::new(
        Ipv4Addr::from(u32::from_be(at.sin_addr.s_addr)),
        u16::from_be(at.sin_port),
    )
}
