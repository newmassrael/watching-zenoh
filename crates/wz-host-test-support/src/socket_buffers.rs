// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel buffers of this process's own TCP sockets, for the tests that read back what a
//! session gave the socket it listens on (`SO_SNDBUF`, `SO_RCVBUF`), and for those that state how
//! much the streams of a run hold. The sockets are found among the descriptors `/dev/fd` lists.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::time::{Duration, Instant};

use libc::c_int;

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

/// The buffers of this process's socket that listens on `port` of IPv4, once one does, within
/// five seconds: a session may bind its listeners behind its open.
pub fn of_listener(port: u16) -> SocketBuffers {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let found = descriptors().find(|&fd| listens_on(fd, port));
        if let Some(buffers) = found.and_then(buffers_of) {
            return buffers;
        }
        assert!(Instant::now() < deadline, "nothing listens on port {port}");
        std::thread::sleep(Duration::from_millis(20));
    }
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
fn descriptors() -> impl Iterator<Item = c_int> {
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
fn listens_on(fd: c_int, port: u16) -> bool {
    port_of(fd, libc::getsockname) == Some(port) && option_of(fd, libc::SO_ACCEPTCONN) == Some(1)
}

/// A call that reads one end of a socket: `getsockname` or `getpeername`.
type ReadsAnEnd = unsafe extern "C" fn(c_int, *mut libc::sockaddr, *mut libc::socklen_t) -> c_int;

/// The IPv4 port of the end of `fd` that `end` reads, or `None` where `fd` has none.
fn port_of(fd: c_int, end: ReadsAnEnd) -> Option<u16> {
    // SAFETY: an all-zero `sockaddr_in` is a valid value of the plain C struct.
    let mut at: libc::sockaddr_in = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: `at` and `len` are live and writable, and `len` is `at`'s size; a descriptor
    // that is no socket answers an error, and one of another family names it.
    let named = unsafe { end(fd, (&mut at as *mut libc::sockaddr_in).cast(), &mut len) } == 0;
    (named && c_int::from(at.sin_family) == libc::AF_INET).then(|| u16::from_be(at.sin_port))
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
fn option_of(fd: c_int, option: c_int) -> Option<c_int> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A listener's buffers are found by its port and read as the kernel holds them for the sizes
    /// it was asked for; one asked for nothing reads otherwise (the CONTROL). Turned red by a
    /// search that finds another socket or reads the wrong option.
    #[test]
    fn a_listeners_buffers_are_read_by_its_port() {
        let wanted = asked(8192, 16384);
        let own = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
        let port = own.local_addr().expect("its port").port();
        assert_ne!(of_listener(port), wanted, "CONTROL: the kernel's own");
        let sized = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
        for (option, bytes) in [(libc::SO_SNDBUF, 8192), (libc::SO_RCVBUF, 16384)] {
            assert!(set_option(sized.as_raw_fd(), option, bytes));
        }
        let port = sized.local_addr().expect("its port").port();
        assert_eq!(of_listener(port), wanted);
    }

    /// Every socket of a port is asked for the size, the listener and both ends of a connection
    /// to it, and no socket of another port is (the CONTROL). Turned red by a search that leaves
    /// out an end or takes a socket by anything but the port.
    #[test]
    fn the_sockets_of_a_port_are_held_to_the_size_asked() {
        const HELD: c_int = 8192;
        let connection = || {
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
            let at = listener.local_addr().expect("its port");
            let dialled = std::net::TcpStream::connect(at).expect("a connection");
            let (accepted, _) = listener.accept().expect("the connection is taken");
            (listener, dialled, accepted, at.port())
        };
        let (listener, dialled, accepted, port) = connection();
        let (_other, other_dialled, other_accepted, _) = connection();
        assert_eq!(hold_sockets_of(port, HELD), 3);
        let wanted = asked(HELD, HELD);
        let held = |fd: c_int| buffers_of(fd).expect("a socket's buffers");
        assert_eq!(held(listener.as_raw_fd()), wanted, "the listener");
        assert_eq!(held(dialled.as_raw_fd()), wanted, "the end that dialled");
        assert_eq!(held(accepted.as_raw_fd()), wanted, "the end accepted");
        assert_ne!(held(other_dialled.as_raw_fd()), wanted, "CONTROL");
        assert_ne!(held(other_accepted.as_raw_fd()), wanted, "CONTROL");
    }
}
