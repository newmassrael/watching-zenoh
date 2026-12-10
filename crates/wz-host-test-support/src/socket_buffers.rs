// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The kernel buffers of this process's own TCP sockets, for the tests that read back what a
//! session gave the socket it listens on (`SO_SNDBUF`, `SO_RCVBUF`). Linux only: the sockets
//! are found among the descriptors `/proc/self/fd` lists.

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
    use std::os::fd::AsRawFd;

    let probe = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a probe socket");
    let fd = probe.as_raw_fd();
    for (option, bytes) in [(libc::SO_SNDBUF, send), (libc::SO_RCVBUF, receive)] {
        // SAFETY: `bytes` is a live `c_int` and the length passed is its size.
        let rc = unsafe {
            libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                option,
                (&bytes as *const c_int).cast(),
                core::mem::size_of::<c_int>() as libc::socklen_t,
            )
        };
        assert_eq!(rc, 0, "the probe's buffer is set");
    }
    buffers_of(fd).expect("the probe's buffers are read")
}

/// The buffers of this process's socket that listens on `port` of IPv4, once one does, within
/// five seconds: a session may bind its listeners behind its open.
pub fn of_listener(port: u16) -> SocketBuffers {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let found = std::fs::read_dir("/proc/self/fd")
            .expect("the process's descriptors")
            .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse::<c_int>().ok())
            .find(|&fd| listens_on(fd, port));
        if let Some(buffers) = found.and_then(buffers_of) {
            return buffers;
        }
        assert!(Instant::now() < deadline, "nothing listens on port {port}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether `fd` is an IPv4 socket bound to `port` that listens.
fn listens_on(fd: c_int, port: u16) -> bool {
    // SAFETY: an all-zero `sockaddr_in` is a valid value of the plain C struct.
    let mut at: libc::sockaddr_in = unsafe { core::mem::zeroed() };
    let mut len = core::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t;
    // SAFETY: `at` and `len` are live and writable, and `len` is `at`'s size; a descriptor
    // that is no socket answers an error, and one of another family names it.
    let named =
        unsafe { libc::getsockname(fd, (&mut at as *mut libc::sockaddr_in).cast(), &mut len) } == 0;
    named
        && c_int::from(at.sin_family) == libc::AF_INET
        && u16::from_be(at.sin_port) == port
        && option_of(fd, libc::SO_ACCEPTCONN) == Some(1)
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
        use std::os::fd::AsRawFd;

        let wanted = asked(8192, 16384);
        let own = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
        let port = own.local_addr().expect("its port").port();
        assert_ne!(of_listener(port), wanted, "CONTROL: the kernel's own");
        let sized = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a listener");
        for (option, bytes) in [(libc::SO_SNDBUF, 8192), (libc::SO_RCVBUF, 16384)] {
            let bytes: c_int = bytes;
            // SAFETY: `bytes` is a live `c_int` and the length passed is its size.
            let rc = unsafe {
                libc::setsockopt(
                    sized.as_raw_fd(),
                    libc::SOL_SOCKET,
                    option,
                    (&bytes as *const c_int).cast(),
                    core::mem::size_of::<c_int>() as libc::socklen_t,
                )
            };
            assert_eq!(rc, 0);
        }
        let port = sized.local_addr().expect("its port").port();
        assert_eq!(of_listener(port), wanted);
    }
}
