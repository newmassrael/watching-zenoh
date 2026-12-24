// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host's vsock sockets: what the cooperative engine's `vsock/` links run over, between a
//! virtual machine and its host or another machine of the host, on Linux, where upstream's link
//! runs (`io/zenoh-links/zenoh-link-vsock/src/lib.rs` @ `#[cfg(target_os = "linux")]`).
//!
//! The socket is the one of every family (`crate::sock_stream::PosixFamilySocket`);
//! [`PosixVsockListener`] is the accepting end of an address ([`FamilyListen`]) and
//! [`PosixVsockOpen`] what a stack opens both with, and reads each end's address with
//! ([`VsockOpen`]). A host whose kernel has no vsock transport refuses every socket, so every dial
//! and listener is refused there as unsupported.

#![cfg(target_os = "linux")]

use core::ffi::c_int;

use wz_runtime_coop::session_drive::{VsockLocator, WaitOn};
use wz_runtime_coop::sock_stream_link::FamilyListen;
use wz_runtime_coop::vsock_link::VsockOpen;
use wz_session_core::transport_refusal::LinkOpenError;

use crate::net::open_socket;
use crate::sock_stream::{accept_on, bind_and_listen, connect_to, refused, PosixFamilySocket};

/// The kernel's address of `at`, and its length.
fn socket_address(at: VsockLocator) -> (libc::sockaddr_vm, libc::socklen_t) {
    // SAFETY: an all-zero `sockaddr_vm` is a valid value of the plain C struct.
    let mut address: libc::sockaddr_vm = unsafe { core::mem::zeroed() };
    address.svm_family = libc::AF_VSOCK as libc::sa_family_t;
    address.svm_cid = at.cid;
    address.svm_port = at.port;
    (
        address,
        core::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t,
    )
}

/// The address of `fd`'s own end, or of its peer's when `peer`; `None` when the kernel gives
/// none of the family.
fn address_of(fd: c_int, peer: bool) -> Option<VsockLocator> {
    // SAFETY: an all-zero `sockaddr_vm` is a valid value of the plain C struct.
    let mut address: libc::sockaddr_vm = unsafe { core::mem::zeroed() };
    let mut length = core::mem::size_of::<libc::sockaddr_vm>() as libc::socklen_t;
    let at = (&mut address as *mut libc::sockaddr_vm).cast();
    // SAFETY: `address` and `length` are live and sized for a vsock address.
    let read = unsafe {
        if peer {
            libc::getpeername(fd, at, &mut length)
        } else {
            libc::getsockname(fd, at, &mut length)
        }
    };
    (read == 0 && c_int::from(address.svm_family) == libc::AF_VSOCK).then_some(VsockLocator {
        cid: address.svm_cid,
        port: address.svm_port,
    })
}

/// The accepting end of a vsock address: the listening socket, closed with the listener.
pub struct PosixVsockListener {
    fd: c_int,
}

impl FamilyListen for PosixVsockListener {
    type Socket = PosixFamilySocket;

    fn accept(&self) -> Result<Option<PosixFamilySocket>, LinkOpenError> {
        accept_on(self.fd)
    }

    // A listening descriptor polls readable while a connection is queued on it.
    fn input_wait(&self) -> Option<WaitOn> {
        crate::net::wait_on(self.fd)
    }
}

impl Drop for PosixVsockListener {
    fn drop(&mut self) {
        // SAFETY: the listening socket's own descriptor, closed once.
        unsafe { libc::close(self.fd) };
    }
}

/// The host's vsock sockets as a stack's vsock links.
#[derive(Debug, Clone, Copy, Default)]
pub struct PosixVsockOpen;

impl VsockOpen for PosixVsockOpen {
    type Socket = PosixFamilySocket;
    type Listener = PosixVsockListener;

    fn connect(&self, at: VsockLocator) -> Result<PosixFamilySocket, LinkOpenError> {
        let (address, length) = socket_address(at);
        connect_to(libc::AF_VSOCK, &address, length)
    }

    fn listen(&self, at: VsockLocator) -> Result<PosixVsockListener, LinkOpenError> {
        let (address, length) = socket_address(at);
        let fd = open_socket(libc::AF_VSOCK, libc::SOCK_STREAM).map_err(refused)?;
        // Owned from here, so an early return closes it.
        let listener = PosixVsockListener { fd };
        bind_and_listen(fd, &address, length)?;
        Ok(listener)
    }

    fn local_of(&self, socket: &PosixFamilySocket) -> Option<VsockLocator> {
        address_of(socket.fd(), false)
    }

    fn peer_of(&self, socket: &PosixFamilySocket) -> Option<VsockLocator> {
        address_of(socket.fd(), true)
    }

    fn bound_of(&self, listener: &PosixVsockListener) -> Option<VsockLocator> {
        address_of(listener.fd, false)
    }
}

/// The links of a stack `S` with links over the host's vsock sockets beside them: what a
/// cooperative engine on this host dials and listens on `vsock/` locators with
/// (`PosixVsockLinks::<S>::new(links, PosixVsockOpen)`).
pub type PosixVsockLinks<S, N = wz_runtime_coop::link_cells::OneTask> =
    wz_runtime_coop::vsock_link::VsockLinks<S, PosixVsockOpen, N>;

// These run over the kernel's loopback transport (`vsock_loopback`), which a host without it
// refuses: each then fails by its name, as a host that cannot judge the link is not a pass.
#[cfg(test)]
mod tests {
    use super::*;
    use wz_runtime_coop::sock_stream_link::FamilySocket;
    use wz_session_core::locator::{VMADDR_CID_LOCAL, VMADDR_PORT_ANY};

    /// A listener on this machine at a port the kernel chooses, and the port it chose.
    fn listener() -> (PosixVsockListener, u32) {
        let listener = PosixVsockOpen
            .listen(VsockLocator {
                cid: VMADDR_CID_LOCAL,
                port: VMADDR_PORT_ANY,
            })
            .expect("a listener on the loopback transport (vsock_loopback)");
        let bound = PosixVsockOpen.bound_of(&listener).expect("its address");
        assert_eq!(bound.cid, VMADDR_CID_LOCAL);
        assert_ne!(bound.port, VMADDR_PORT_ANY, "the kernel chose a port");
        (listener, bound.port)
    }

    /// The socket of a connection to `at` once the kernel has answered it.
    fn connected(at: VsockLocator) -> Result<PosixFamilySocket, LinkOpenError> {
        let socket = PosixVsockOpen.connect(at)?;
        while !socket.connected()? {
            assert!(socket.wait_writable(10_000_000).0, "the kernel answers");
        }
        Ok(socket)
    }

    /// A dial to a listener on this machine reaches it: the dialled socket's peer is the
    /// listener's address, the accepted one's peer is this machine at the dialled socket's own
    /// port, and the two carry bytes both ways. Turned red by addresses read off the wrong end, or
    /// a dial that blocks.
    #[test]
    fn a_dial_reaches_a_listener_over_the_local_context() {
        let open = PosixVsockOpen;
        let (listener, port) = listener();
        let at = VsockLocator {
            cid: VMADDR_CID_LOCAL,
            port,
        };
        let dialled = connected(at).expect("the listener takes it");
        let accepted = loop {
            if let Some(accepted) = listener.accept().expect("a sound listener") {
                break accepted;
            }
            // SAFETY: plain system call with a value argument.
            unsafe { libc::usleep(1_000) };
        };
        assert_eq!(open.peer_of(&dialled), Some(at));
        // The kernel binds a dial to any context and reports it so, while the listener sees the
        // context the dial came from: the port is the one name both ends agree on.
        let own = open.local_of(&dialled).expect("the dial's own address");
        assert_eq!(
            open.peer_of(&accepted),
            Some(VsockLocator {
                cid: VMADDR_CID_LOCAL,
                port: own.port,
            })
        );
        assert_eq!(dialled.write(b"abc"), Ok(3));
        accepted.wait_readable(1_000);
        let mut got = [0u8; 8];
        assert_eq!(accepted.try_read(&mut got), Ok(Some(3)));
        assert_eq!(&got[..3], b"abc");
        assert_eq!(accepted.write(b"de"), Ok(2));
        dialled.wait_readable(1_000);
        assert_eq!(dialled.try_read(&mut got), Ok(Some(2)));
    }

    /// One listener holds a port, and a dial to a port no listener holds is refused. Turned red
    /// by a listener that shares its port, or a dial that makes a socket over nothing.
    #[test]
    fn one_listener_holds_a_port_and_a_dial_to_none_is_refused() {
        let open = PosixVsockOpen;
        let (listener, port) = listener();
        let at = VsockLocator {
            cid: VMADDR_CID_LOCAL,
            port,
        };
        assert!(matches!(open.listen(at), Err(LinkOpenError::AddressInUse)));
        drop(listener);
        assert!(matches!(connected(at), Err(LinkOpenError::Refused)));
    }
}
