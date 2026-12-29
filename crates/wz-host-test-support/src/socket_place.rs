// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the kernel holds a socket of this process and how it marks what the socket sends, for the
//! tests that read back what an endpoint's `iface`, `bind` and `dscp` gave a link's socket.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::atomic::{AtomicU16, Ordering};

use libc::c_int;

use crate::socket_buffers::{address_of, descriptors, listens_on, option_of, port_of};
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

/// An address of the loopback network that no other call of this process was answered with, so the
/// one socket of this process bound to it is the asker's.
pub fn own_address() -> Ipv4Addr {
    static TAKEN: AtomicU16 = AtomicU16::new(0);
    let [high, low] = TAKEN.fetch_add(1, Ordering::Relaxed).to_be_bytes();
    Ipv4Addr::new(127, 77, high, low)
}

/// The port of this process's UDP socket bound to `address`, an [`own_address`], once one is: the
/// port the kernel chose where a session was told to listen on port 0.
#[track_caller]
pub fn datagram_port_at(address: Ipv4Addr) -> u16 {
    until(format_args!("a datagram socket at {address}"), || {
        descriptors()
            .filter(|&fd| option_of(fd, libc::SO_TYPE) == Some(libc::SOCK_DGRAM))
            .find_map(|fd| address_of(fd, libc::getsockname).filter(|at| *at.ip() == address))
            .map(|at| at.port())
    })
}

/// The port this process's UDP sockets on every address of IPv4 are bound to, once it is the only
/// one: a session listening there from before the call to after it keeps it bound throughout,
/// where the socket of a dial made beside it is so bound only until it names its peer.
#[track_caller]
pub fn datagram_port_on_every_address() -> u16 {
    until("the only datagram socket on every address", || {
        let mut ports = descriptors()
            .filter(|&fd| option_of(fd, libc::SO_TYPE) == Some(libc::SOCK_DGRAM))
            .filter_map(|fd| address_of(fd, libc::getsockname))
            .filter(|at| at.ip().is_unspecified() && at.port() != 0)
            .map(|at| at.port());
        let port = ports.next()?;
        ports.all(|other| other == port).then_some(port)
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
    address_of(fd, libc::getsockname).expect("a socket's address is read")
}
