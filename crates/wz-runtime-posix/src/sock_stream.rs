// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's connected sockets of a family other than IP's: what the cooperative engine's
//! links of every such family run over (`wz_runtime_coop::sock_stream_link`).
//!
//! [`PosixFamilySocket`] is the one socket of every family ([`FamilySocket`]): once connected or
//! accepted it never blocks, as the host's TCP socket does not (`crate::stream`), and a family's
//! addresses are its own business, so a dial ([`connect_to`]), a listener ([`bind_and_listen`])
//! and an accept ([`accept_on`]) are written here once for every family.

#![cfg(unix)]

use core::ffi::c_int;

use wz_runtime_coop::session_drive::WaitOn;
use wz_runtime_coop::sock_stream_link::FamilySocket;
use wz_runtime_coop::ClockSource;
use wz_session_core::link::LostCause;
use wz_session_core::transport_refusal::LinkOpenError;

#[cfg(target_os = "macos")]
use crate::net::set_no_sigpipe;
use crate::net::{
    errno, open_socket, poll_writable, set_close_on_exec, set_nonblocking, PosixNetError,
};
use crate::stream::SEND_FLAGS;

/// The connections that may queue on a listener before the kernel refuses new ones, as on a
/// host's TCP port (`crate::stream::PosixTcpListener`).
const BACKLOG: c_int = 8;

/// The longest a dial waits for a connect the kernel answers later, in microseconds: the connect
/// timeout of a zenoh-pico session.
const CONNECT_WAIT_US: u64 = 10_000_000;

/// A failed open as the stack's refusal of the link: no descriptor left is worth a later try, a
/// family the host does not have is no link at all.
pub(crate) fn refused(errno: c_int) -> LinkOpenError {
    match errno {
        libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM => LinkOpenError::Exhausted,
        libc::EAFNOSUPPORT => LinkOpenError::Unsupported,
        _ => LinkOpenError::Refused,
    }
}

/// One connected socket of a family other than IP's on the host: a Unix-domain stream socket, a
/// vsock socket.
pub struct PosixFamilySocket {
    fd: c_int,
}

impl PosixFamilySocket {
    /// The socket's descriptor, which the family reads the addresses of its ends from.
    #[cfg(all(feature = "vsock", target_os = "linux"))]
    pub(crate) fn fd(&self) -> c_int {
        self.fd
    }

    /// The error a connect under way ended with, read once it ended: `0` when it was made.
    fn connect_error(&self) -> c_int {
        let mut error: c_int = 0;
        let mut length = core::mem::size_of::<c_int>() as libc::socklen_t;
        // SAFETY: `error` and `length` are live and sized for an int option.
        let read = unsafe {
            libc::getsockopt(
                self.fd,
                libc::SOL_SOCKET,
                libc::SO_ERROR,
                (&mut error as *mut c_int).cast(),
                &mut length,
            )
        };
        if read == 0 {
            error
        } else {
            errno()
        }
    }
}

impl FamilySocket for PosixFamilySocket {
    type Error = PosixNetError;

    const WRITES_NOW: bool = true;

    fn lost_cause_of(error: &PosixNetError) -> LostCause {
        LostCause::OsError(error.errno().unwrap_or(0))
    }

    // One `send` on the non-blocking descriptor, as the host's TCP socket sends: a buffer with no
    // room is `EAGAIN`, nothing taken, and a peer that closed the stream an error, not a SIGPIPE.
    fn write(&self, bytes: &[u8]) -> Result<usize, PosixNetError> {
        loop {
            // SAFETY: `bytes` is live and readable for its length.
            let sent =
                unsafe { libc::send(self.fd, bytes.as_ptr().cast(), bytes.len(), SEND_FLAGS) };
            if sent >= 0 {
                return Ok(sent.unsigned_abs());
            }
            match errno() {
                libc::EINTR => continue,
                libc::EAGAIN => return Ok(0),
                other => return Err(PosixNetError::Write(other)),
            }
        }
    }

    fn try_read(&self, buf: &mut [u8]) -> Result<Option<usize>, PosixNetError> {
        // SAFETY: `buf` is live and writable for its length.
        let got = unsafe {
            libc::recv(
                self.fd,
                buf.as_mut_ptr().cast(),
                buf.len(),
                libc::MSG_DONTWAIT,
            )
        };
        if got < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(None),
                other => Err(PosixNetError::Recv(other)),
            };
        }
        Ok(Some(got.unsigned_abs()))
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        let mut pfd = libc::pollfd {
            fd: self.fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live `pollfd`; the timeout bounds the wait. A failed or interrupted wait is
        // a quiet socket here: the read that follows reads and reports the error.
        unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
    }

    // Timed on the host's monotonic clock, as the session's timers are.
    fn wait_writable(&self, timeout_us: u64) -> (bool, u64) {
        let started = crate::PosixClock.now_us();
        let room = poll_writable(self.fd, timeout_us);
        (room, crate::PosixClock.now_us().saturating_sub(started))
    }

    // The sending half alone, as a TCP stream's (`PosixTcpSocket::shutdown`).
    fn shutdown(&self) {
        // SAFETY: plain system call on this socket's own descriptor. A stream already shut is
        // not an error worth reporting here: the link is ending either way.
        unsafe { libc::shutdown(self.fd, libc::SHUT_WR) };
    }

    fn input_wait(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.fd)
    }

    fn room_wait(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.fd)
    }
}

impl Drop for PosixFamilySocket {
    fn drop(&mut self) {
        // SAFETY: `fd` is this socket's own descriptor, closed exactly once.
        unsafe { libc::close(self.fd) };
    }
}

/// A stream socket of `family` connected to `address`, of `length` bytes: made without blocking,
/// a connect the kernel answers later waited for within [`CONNECT_WAIT_US`].
pub(crate) fn connect_to<A>(
    family: c_int,
    address: &A,
    length: libc::socklen_t,
) -> Result<PosixFamilySocket, LinkOpenError> {
    let fd = open_socket(family, libc::SOCK_STREAM).map_err(refused)?;
    // Owned from here, so an early return closes it.
    let socket = PosixFamilySocket { fd };
    set_nonblocking(fd, true).map_err(refused)?;
    // SAFETY: `address` is a live socket address of its family, `length` bytes of it read.
    let connected = unsafe { libc::connect(fd, (address as *const A).cast(), length) };
    if connected == 0 {
        return Ok(socket);
    }
    match errno() {
        libc::EINPROGRESS | libc::EINTR => {
            if poll_writable(fd, CONNECT_WAIT_US) && socket.connect_error() == 0 {
                Ok(socket)
            } else {
                Err(LinkOpenError::Refused)
            }
        }
        other => Err(refused(other)),
    }
}

/// Bind the stream socket `fd` to `address`, of `length` bytes, and listen there:
/// [`LinkOpenError::AddressInUse`] when another socket holds it.
pub(crate) fn bind_and_listen<A>(
    fd: c_int,
    address: &A,
    length: libc::socklen_t,
) -> Result<(), LinkOpenError> {
    set_nonblocking(fd, true).map_err(refused)?;
    // SAFETY: `address` is a live socket address of the socket's family, `length` bytes of it.
    if unsafe { libc::bind(fd, (address as *const A).cast(), length) } != 0 {
        return Err(match errno() {
            libc::EADDRINUSE => LinkOpenError::AddressInUse,
            other => refused(other),
        });
    }
    // SAFETY: plain system call with value arguments.
    if unsafe { libc::listen(fd, BACKLOG) } != 0 {
        return Err(refused(errno()));
    }
    Ok(())
}

/// The connection waiting on the listening socket `fd`, taken without blocking: `Ok(None)` when
/// none waits, or when the one taken could not be set as a dialled socket is.
pub(crate) fn accept_on(fd: c_int) -> Result<Option<PosixFamilySocket>, LinkOpenError> {
    // SAFETY: a null address and length ask for no peer name; the descriptor is the caller's
    // listener's.
    let fd = unsafe { libc::accept(fd, core::ptr::null_mut(), core::ptr::null_mut()) };
    if fd < 0 {
        return match errno() {
            libc::EAGAIN | libc::EINTR | libc::ECONNABORTED => Ok(None),
            libc::EMFILE | libc::ENFILE | libc::ENOBUFS | libc::ENOMEM => {
                Err(LinkOpenError::Exhausted)
            }
            _ => Err(LinkOpenError::Unsupported),
        };
    }
    // Owned from here, so an early return closes it. The accepted socket is close-on-exec and
    // non-blocking, as a dialled one is, whatever the kernel's accept passed on; one whose setting
    // fails is a connection that gave up.
    let socket = PosixFamilySocket { fd };
    if set_close_on_exec(fd).is_err() || set_nonblocking(fd, true).is_err() {
        return Ok(None);
    }
    #[cfg(target_os = "macos")]
    if set_no_sigpipe(fd).is_err() {
        return Ok(None);
    }
    Ok(Some(socket))
}

/// The socket a link of any family of these holds, which the stack it wraps places as one of its
/// own links: what the composer of that stack states its place with beside the sockets of its
/// own. One type for every family, so one place holds them all.
pub type PosixSockStream = wz_runtime_coop::sock_stream_link::SockStream<PosixFamilySocket>;
