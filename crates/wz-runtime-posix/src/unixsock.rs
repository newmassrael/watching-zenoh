// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host profile's Unix-domain stream sockets: what the cooperative engine's
//! `unixsock-stream/` links run over.
//!
//! The socket is the one of every family (`crate::sock_stream::PosixFamilySocket`);
//! [`PosixUnixListener`] is the accepting end of a path ([`FamilyListen`]) and
//! [`PosixUnixsockOpen`] what a stack opens both with ([`UnixsockOpen`]).
//!
//! A listener takes the path as upstream's does: it holds an exclusive `flock` on `<path>.lock`,
//! so one listener holds a path, and only then removes a socket file left at the path and binds
//! there (`io/zenoh-links/zenoh-link-unixsock_stream/src/unicast.rs` @
//! `let lock_file_path = format!("{path}.lock");`). Letting it go removes the socket file and
//! keeps the lock file, as wz's tokio engine keeps it: upstream's removal of the lock file lets a
//! process that opened it before the removal and one that makes it again after each hold a lock,
//! each on a file of its own, and so both bind the path.

#![cfg(unix)]

use alloc::ffi::CString;
use alloc::format;
use core::ffi::c_int;

use wz_runtime_coop::session_drive::WaitOn;
use wz_runtime_coop::sock_stream_link::FamilyListen;
use wz_runtime_coop::unixsock_link::UnixsockOpen;
use wz_runtime_coop::ClockSource;
use wz_session_core::entropy::EntropySource;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::net::{errno, open_socket};
use crate::sock_stream::{accept_on, bind_and_listen, connect_to, refused, PosixFamilySocket};

/// The address of the socket at `path` as the kernel reads it, and its length; `None` for a path
/// with a NUL or one longer than the kernel's address holds with its NUL.
fn socket_address(path: &str) -> Option<(libc::sockaddr_un, libc::socklen_t)> {
    // SAFETY: an all-zero `sockaddr_un` is a valid value of the plain C struct.
    let mut address: libc::sockaddr_un = unsafe { core::mem::zeroed() };
    if path.is_empty() || path.as_bytes().contains(&0) || path.len() >= address.sun_path.len() {
        return None;
    }
    address.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (slot, byte) in address.sun_path.iter_mut().zip(path.bytes()) {
        *slot = byte as libc::c_char;
    }
    let length = core::mem::offset_of!(libc::sockaddr_un, sun_path) + path.len() + 1;
    Some((address, libc::socklen_t::try_from(length).ok()?))
}

/// The accepting end of a path: the listening socket, the lock that holds the path, and the
/// path, whose socket file goes with the listener.
pub struct PosixUnixListener {
    /// The listening socket; negative until it is bound.
    fd: c_int,
    lock: c_int,
    path: CString,
}

impl FamilyListen for PosixUnixListener {
    type Socket = PosixFamilySocket;

    fn accept(&self) -> Result<Option<PosixFamilySocket>, LinkOpenError> {
        accept_on(self.fd)
    }

    // A listening descriptor polls readable while a connection is queued on it.
    fn input_wait(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.fd)
    }
}

impl Drop for PosixUnixListener {
    fn drop(&mut self) {
        if self.fd >= 0 {
            // SAFETY: the listening socket's own descriptor, closed once, and its path, NUL
            // terminated; the file is removed while the lock still holds the path.
            unsafe {
                libc::close(self.fd);
                libc::unlink(self.path.as_ptr());
            }
        }
        // SAFETY: the lock file's own descriptor, unlocked and closed once.
        unsafe {
            libc::flock(self.lock, libc::LOCK_UN);
            libc::close(self.lock);
        }
    }
}

/// The host's Unix-domain stream sockets as a stack's unixsock-stream links.
#[derive(Debug, Clone, Copy, Default)]
pub struct PosixUnixsockOpen;

impl UnixsockOpen for PosixUnixsockOpen {
    type Socket = PosixFamilySocket;
    type Listener = PosixUnixListener;

    fn connect(&self, path: &str) -> Result<PosixFamilySocket, LinkOpenError> {
        let (address, length) = socket_address(path).ok_or(LinkOpenError::Unsupported)?;
        connect_to(libc::AF_UNIX, &address, length)
    }

    fn listen(&self, path: &str) -> Result<PosixUnixListener, LinkOpenError> {
        let (address, length) = socket_address(path).ok_or(LinkOpenError::Unsupported)?;
        let socket_path = CString::new(path).map_err(|_| LinkOpenError::Unsupported)?;
        let lock_path =
            CString::new(format!("{path}.lock")).map_err(|_| LinkOpenError::Unsupported)?;
        // SAFETY: a NUL-terminated path live for the call; the mode is upstream's, the owner's.
        let lock = unsafe {
            libc::open(
                lock_path.as_ptr(),
                libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC,
                0o600 as libc::c_uint,
            )
        };
        if lock < 0 {
            return Err(refused(errno()));
        }
        // SAFETY: plain system call on the descriptor just opened.
        if unsafe { libc::flock(lock, libc::LOCK_EX | libc::LOCK_NB) } != 0 {
            // SAFETY: the descriptor just opened, closed once.
            unsafe { libc::close(lock) };
            return Err(LinkOpenError::AddressInUse);
        }
        // Owned from here, so an early return lets the lock go and closes what was opened.
        let mut listener = PosixUnixListener {
            fd: -1,
            lock,
            path: socket_path,
        };
        // The lock is this listener's, so a socket file at the path is one no listener holds.
        // SAFETY: a NUL-terminated path live for the call.
        unsafe { libc::unlink(listener.path.as_ptr()) };
        listener.fd = open_socket(libc::AF_UNIX, libc::SOCK_STREAM).map_err(refused)?;
        bind_and_listen(listener.fd, &address, length)?;
        Ok(listener)
    }

    // The kernel's random bytes; should they fail, the clock's, since a name only tells a link's
    // end apart in what the link reports.
    fn random_name(&self) -> [u8; 16] {
        let mut bytes = [0u8; 16];
        if crate::PosixEntropy.try_fill_bytes(&mut bytes).is_err() {
            let now = crate::PosixClock.now_us().to_ne_bytes();
            for (slot, byte) in bytes.iter_mut().zip(now.iter().cycle()) {
                *slot = *byte;
            }
        }
        bytes
    }
}

/// The links of a stack `S` with links over the host's Unix-domain stream sockets beside them:
/// what a cooperative engine on this host dials and listens on `unixsock-stream/` locators with
/// (`PosixUnixsockLinks::<S>::new(links, PosixUnixsockOpen)`).
pub type PosixUnixsockLinks<S, N = wz_runtime_coop::link_cells::OneTask> =
    wz_runtime_coop::unixsock_link::UnixsockLinks<S, PosixUnixsockOpen, N>;

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::string::String;
    use wz_runtime_coop::sock_stream_link::FamilySocket;

    /// A socket path no other test of this process uses.
    fn unique(tag: &str) -> String {
        use core::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        format!("/tmp/wz-sock-{}-{n}-{tag}", std::process::id())
    }

    fn exists(path: &str) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    /// One listener holds a path: a dial with none is refused, a second listener is refused, a
    /// dial finds the first and the two ends carry bytes both ways; once it is let go its socket
    /// file is gone, its lock file kept, and a dial is refused again. Turned red by a listener
    /// that takes no lock, or one that leaves its socket file behind.
    #[test]
    fn one_listener_holds_a_path_and_a_dial_reaches_it() {
        let open = PosixUnixsockOpen;
        let path = unique("one");
        assert!(matches!(open.connect(&path), Err(LinkOpenError::Refused)));
        let listener = open.listen(&path).expect("a listener");
        assert!(matches!(
            open.listen(&path),
            Err(LinkOpenError::AddressInUse)
        ));
        let dialled = open.connect(&path).expect("the listener takes it");
        let accepted = listener
            .accepted()
            .expect("a sound listener")
            .expect("the dial is queued");
        assert!(matches!(listener.accepted(), Ok(None)));
        assert_eq!(dialled.write(b"abc"), Ok(3));
        accepted.wait_readable(1_000);
        let mut got = [0u8; 8];
        assert_eq!(accepted.try_read(&mut got), Ok(Some(3)));
        assert_eq!(&got[..3], b"abc");
        assert_eq!(accepted.write(b"de"), Ok(2));
        dialled.wait_readable(1_000);
        assert_eq!(dialled.try_read(&mut got), Ok(Some(2)));
        assert_eq!(dialled.try_read(&mut got), Ok(None), "nothing more queued");
        drop(listener);
        assert!(!exists(&path), "the socket file goes with the listener");
        assert!(exists(&format!("{path}.lock")), "the lock file is kept");
        assert!(matches!(open.connect(&path), Err(LinkOpenError::Refused)));
        let _ = std::fs::remove_file(format!("{path}.lock"));
    }

    /// A socket file no listener holds the lock of is a stale one, which a listener replaces.
    /// Turned red by a listener that refuses a path for a file left behind.
    #[test]
    fn a_listener_replaces_a_stale_socket_file() {
        let open = PosixUnixsockOpen;
        let path = unique("stale");
        std::fs::write(&path, b"").expect("a file at the path");
        let listener = open.listen(&path).expect("the stale file is replaced");
        assert!(open.connect(&path).is_ok());
        drop(listener);
        let _ = std::fs::remove_file(format!("{path}.lock"));
    }

    /// A path the kernel's address cannot hold, or one with a NUL, is refused for good. Turned
    /// red by an address that cuts a long path short and reaches another socket.
    #[test]
    fn a_path_no_address_holds_is_refused_for_good() {
        let open = PosixUnixsockOpen;
        let long = format!("/tmp/{}", "a".repeat(200));
        assert!(matches!(
            open.connect(&long),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            open.listen(&long),
            Err(LinkOpenError::Unsupported)
        ));
        assert!(matches!(
            open.connect("/tmp/a\0b"),
            Err(LinkOpenError::Unsupported)
        ));
    }

    /// Two names drawn in a row are not the same. Turned red by a name drawn from nothing that
    /// moves.
    #[test]
    fn a_name_is_drawn_at_random() {
        let open = PosixUnixsockOpen;
        assert_ne!(open.random_name(), open.random_name());
    }
}
