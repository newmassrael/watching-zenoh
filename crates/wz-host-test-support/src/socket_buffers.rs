// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel buffers of this process's own TCP sockets, for the tests that read back what a
//! session gave the socket it listens on (`SO_SNDBUF`, `SO_RCVBUF`), and for those that state how
//! much the streams of a run hold. The sockets are found among the descriptors `/dev/fd` lists.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

use libc::c_int;

use crate::stall::until;

/// A socket's two buffers as the kernel reports them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketBuffers {
    /// `SO_SNDBUF`, in bytes.
    pub send: c_int,
    /// `SO_RCVBUF`, in bytes.
    pub receive: c_int,
}

/// What the kernel holds for a fresh TCP socket asked for `send` and `receive` bytes: the
/// sizes a socket that was asked for them reads back on this host, which the kernel doubles and
/// bounds by its own rules.
pub fn asked(send: c_int, receive: c_int) -> SocketBuffers {
    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a probe socket");
    let fd = probe.as_raw_fd();
    for (option, bytes) in [(libc::SO_SNDBUF, send), (libc::SO_RCVBUF, receive)] {
        assert!(set_option(fd, option, bytes), "the probe's buffer is set");
    }
    buffers_of(fd).expect("the probe's buffers are read")
}

/// The buffers of this process's socket that listens on `port` of IPv4, once one does: a session
/// may bind its listeners behind its open.
#[track_caller]
pub fn of_listener(port: u16) -> SocketBuffers {
    until(format_args!("a listener on port {port}"), || {
        descriptors()
            .find(|&fd| listens_on(fd, port))
            .and_then(buffers_of)
    })
}

/// The buffers of `socket`, one end of a connection the caller holds.
pub fn of_socket(socket: &impl AsRawFd) -> SocketBuffers {
    buffers_of(socket.as_raw_fd()).expect("a socket's buffers are read")
}

/// Ask the kernel for buffers of `bytes` both ways on every TCP socket of this process with
/// `port` of IPv4 at either end, the one that listens there and both ends of each connection to
/// it, and answer how many there were. A buffer a socket was asked for is one its kernel no
/// longer grows, so a run whose bound rests on how much its streams hold states it by this.
pub fn hold_sockets_of(port: u16, bytes: c_int) -> usize {
    let is_one = |fd| {
        option_of(fd, libc::SO_TYPE) == Some(libc::SOCK_STREAM)
            && (port_of(fd, libc::getsockname) == Some(port)
                || port_of(fd, libc::getpeername) == Some(port))
    };
    // Each is asked through a descriptor of this call's own and recognised on that one: another
    // thread may close the socket it was found by and open another at its number.
    descriptors()
        .filter(|&fd| is_one(fd))
        .filter_map(duplicate)
        .filter(|own| is_one(own.as_raw_fd()))
        .map(|own| {
            for option in [libc::SO_SNDBUF, libc::SO_RCVBUF] {
                assert!(
                    set_option(own.as_raw_fd(), option, bytes),
                    "a buffer of {bytes} bytes is set"
                );
            }
        })
        .count()
}

/// The descriptors this process holds open, as they are when it asks.
pub(crate) fn descriptors() -> impl Iterator<Item = c_int> {
    std::fs::read_dir("/dev/fd")
        .expect("the process's descriptors")
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .collect::<Vec<c_int>>()
        .into_iter()
}

/// A descriptor of the caller's own for what `fd` names, or `None` where it names nothing.
fn duplicate(fd: c_int) -> Option<OwnedFd> {
    // SAFETY: plain system call with value arguments; a closed descriptor answers an error.
    let own = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 0) };
    // SAFETY: `own` is a descriptor the call above opened, held by nothing else.
    (own >= 0).then(|| unsafe { OwnedFd::from_raw_fd(own) })
}

/// Whether `fd` is an IPv4 socket bound to `port` that listens.
pub(crate) fn listens_on(fd: c_int, port: u16) -> bool {
    port_of(fd, libc::getsockname) == Some(port) && option_of(fd, libc::SO_ACCEPTCONN) == Some(1)
}

/// A call that reads one end of a socket: `getsockname` or `getpeername`.
pub(crate) type ReadsAnEnd =
    unsafe extern "C" fn(c_int, *mut libc::sockaddr, *mut libc::socklen_t) -> c_int;

/// The IPv4 port of the end of `fd` that `end` reads, or `None` where `fd` has none.
pub(crate) fn port_of(fd: c_int, end: ReadsAnEnd) -> Option<u16> {
    address_of(fd, end).map(|at| at.port())
}

/// The IPv4 address of the end of `fd` that `end` reads, or `None` where `fd` has none.
pub(crate) fn address_of(fd: c_int, end: ReadsAnEnd) -> Option<SocketAddrV4> {
    // SAFETY: an all-zero `sockaddr_in` is a valid value of the plain C struct.
    let mut at: libc::sockaddr_in = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: `at` and `len` are live and writable, and `len` is `at`'s size; a descriptor
    // that is no socket answers an error, and one of another family names it.
    let named = unsafe { end(fd, (&mut at as *mut libc::sockaddr_in).cast(), &mut len) } == 0;
    (named && c_int::from(at.sin_family) == libc::AF_INET).then(|| {
        let ip = Ipv4Addr::from(u32::from_be(at.sin_addr.s_addr));
        SocketAddrV4::new(ip, u16::from_be(at.sin_port))
    })
}

/// Set the socket option `option` of `fd` at `SOL_SOCKET`: whether the kernel took it.
fn set_option(fd: c_int, option: c_int, value: c_int) -> bool {
    // SAFETY: `value` is a live `c_int` and the length passed is its size.
    let rc = unsafe {
        libc::setsockopt(
            fd,
            libc::SOL_SOCKET,
            option,
            (&value as *const c_int).cast(),
            core::mem::size_of::<c_int>() as libc::socklen_t,
        )
    };
    rc == 0
}

/// `fd`'s two buffers, or `None` where `fd` is no socket.
fn buffers_of(fd: c_int) -> Option<SocketBuffers> {
    Some(SocketBuffers {
        send: option_of(fd, libc::SO_SNDBUF)?,
        receive: option_of(fd, libc::SO_RCVBUF)?,
    })
}

/// The socket option `option` of `fd` at `SOL_SOCKET`, or `None` where the kernel refuses it.
pub(crate) fn option_of(fd: c_int, option: c_int) -> Option<c_int> {
    let mut value: c_int = 0;
    let mut len = core::mem::size_of::<c_int>() as libc::socklen_t;
    // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            option,
            (&mut value as *mut c_int).cast(),
            &mut len,
        )
    };
    (rc == 0).then_some(value)
}
