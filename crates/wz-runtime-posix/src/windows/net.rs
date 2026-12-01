// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's datagram seam: UDP over Winsock, IPv4 and IPv6.
//!
//! [`WindowsUdpSocket`] is the socket `wz_runtime_coop::udp_link` is written against
//! ([`DatagramSocket`]), as the POSIX half's `PosixUdpSocket` is; the session's link over it is
//! that module's `DatagramFlow`. Nothing here allocates: the socket is a handle, the address it is
//! bound to and the wait its blocking reads are bounded by.
//!
//! Winsock has no `MSG_DONTWAIT`, so a read of a socket that blocks, which must not wait, asks
//! `WSAPoll` first and reads only what it reports; a socket made non-blocking (the sockets of a
//! group are) is read at once, `WSAEWOULDBLOCK` being nothing queued, as the stream seam reads.
//! The bounded read of the drive loop is the same poll with the wait the link armed, but on a
//! socket whose receive was made to wait (a group's joined socket, read by a reader of its own),
//! where it is the one `recvfrom`, bounded by `SO_RCVTIMEO`, as zenoh-pico reads its group socket
//! (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
//! `SOL_SOCKET, SO_RCVTIMEO, (char *)&tv, sizeof(tv)`).
//!
//! Two answers of Winsock differ from a POSIX stack's and are made the same here: a datagram longer
//! than the buffer is the buffer's length and not an error, and the report of an unreachable port a
//! send brings back is turned off, where Windows would hand it to the next receive as a reset
//! connection and fail a read that has a datagram behind it.

use core::ffi::c_int;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};
use core::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use windows_sys::Win32::Networking::WinSock as ws;
use wz_runtime_coop::datagram_loss::DatagramLoss;
use wz_runtime_coop::group_transport::GroupInterface;
use wz_runtime_coop::udp_link::{DatagramSocket, Received, SERVICE_WAIT_MS};

#[cfg(feature = "host-multicast")]
use crate::group::Arrival;

use super::{
    close, in6_addr, in_addr, last_error, name_of, open_socket, poll_readable, set_flag,
    set_option, RawAddr, WindowsNetError,
};

/// One UDP socket on the host, of the family of the address it is bound to, whose bounded read
/// waits as long as its link armed it to ([`SERVICE_WAIT_MS`] until it says otherwise).
pub struct WindowsUdpSocket {
    socket: ws::SOCKET,
    local: SocketAddr,
    wait_ms: AtomicI32,
    /// Whether every call of the socket returns at once (`make_nonblocking`): set before the
    /// socket is handed to another thread, and cleared only by the one reader of a socket whose
    /// receive was made to wait, when its first receive that waits turns it back to blocking.
    nonblocking: AtomicBool,
    /// Whether a receive that waits is the one `recvfrom`, bounded by `SO_RCVTIMEO`
    /// (`make_receive_wait`), rather than a poll and the read of what it reported.
    receive_waits: AtomicBool,
    /// The event a wait names the socket by, associated once a wait names it.
    event: super::SocketEvent,
    /// The `WSARecvMsg` of the socket's provider as a word, once the destination of each
    /// datagram was asked for (`receive_destination`); 0 before, when a receive tells none.
    #[cfg(feature = "host-multicast")]
    recv_msg: core::sync::atomic::AtomicUsize,
}

/// Turn off the report of an unreachable port on a datagram socket (`SIO_UDP_CONNRESET`): the
/// code when the system refuses.
fn ignore_unreachable_reports(socket: ws::SOCKET) -> Result<(), i32> {
    let off: i32 = 0;
    let mut returned: u32 = 0;
    // SAFETY: the input is a live `BOOL` of the length passed; no output, no overlapped call.
    let rc = unsafe {
        ws::WSAIoctl(
            socket,
            ws::SIO_UDP_CONNRESET,
            (&off as *const i32).cast(),
            core::mem::size_of::<i32>() as u32,
            core::ptr::null_mut(),
            0,
            &mut returned,
            core::ptr::null_mut(),
            None,
        )
    };
    if rc == 0 {
        Ok(())
    } else {
        Err(last_error())
    }
}

impl WindowsUdpSocket {
    /// A socket of `at`'s family bound to `at`, opened by Winsock's own calls: what every stack
    /// of these sockets binds through ([`DatagramSocket::bind`]), whose network is the host's.
    pub fn bind(at: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::open(at, false)
    }

    /// A socket bound to `at`; `shared` sets `SO_REUSEADDR` first, which is what lets a group's
    /// receiver bind the port another member on this host already holds. Windows has no
    /// `SO_REUSEPORT`: its `SO_REUSEADDR` is both, as zenoh-pico's Windows group listener sets it
    /// alone (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_windows.c` @
    /// `SOL_SOCKET, SO_REUSEADDR`).
    fn open(at: SocketAddr, shared: bool) -> Result<Self, WindowsNetError> {
        let socket = open_socket(&at, ws::SOCK_DGRAM, ws::IPPROTO_UDP)?;
        // Owned from here, so an early return closes it.
        let mut this = Self {
            socket,
            local: at,
            wait_ms: AtomicI32::new(SERVICE_WAIT_MS),
            nonblocking: AtomicBool::new(false),
            receive_waits: AtomicBool::new(false),
            event: super::SocketEvent::new(),
            #[cfg(feature = "host-multicast")]
            recv_msg: core::sync::atomic::AtomicUsize::new(0),
        };
        ignore_unreachable_reports(socket).map_err(WindowsNetError::ResetReport)?;
        if shared {
            set_flag(socket, ws::SOL_SOCKET, ws::SO_REUSEADDR)
                .map_err(WindowsNetError::ReuseAddr)?;
        }
        let local = RawAddr::of(at);
        // SAFETY: `local` is a live socket address of the length passed.
        if unsafe { ws::bind(socket, local.as_ptr(), local.size()) } != 0 {
            return Err(WindowsNetError::Bind(last_error()));
        }
        if at.port() == 0 {
            // The locators the link reports and the source every reply comes from name this
            // port; keeping the 0 that was asked for would render `udp/<ip>:0` for a link that
            // has a real one.
            this.local.set_port(this.chosen_port()?);
        }
        Ok(this)
    }

    /// The address a datagram this socket sends to `to` leaves from, learned by connecting the
    /// socket to `to`: the stack picks the source then, as it would for each send, under the
    /// socket's multicast interface.
    pub fn source_toward(&self, to: SocketAddr) -> Result<SocketAddr, WindowsNetError> {
        let peer = RawAddr::of(to);
        // SAFETY: `peer` is a live socket address of the length passed.
        if unsafe { ws::connect(self.socket, peer.as_ptr(), peer.size()) } != 0 {
            return Err(WindowsNetError::Connect(last_error()));
        }
        name_of(self.socket, ws::getsockname).map_err(WindowsNetError::SockName)
    }

    /// A socket bound to `at` that other sockets of this host may bind too, as every member of a
    /// multicast group does (zenoh-pico sets the option on its group listener unconditionally).
    pub fn bind_shared(at: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::open(at, true)
    }

    /// Join `group` on `interface`: an IPv4 group through `IP_ADD_MEMBERSHIP` on the interface
    /// that holds an address, an IPv6 one through `IPV6_ADD_MEMBERSHIP` (MLD) on the interface of
    /// an index, either on the one the system's routing picks for [`GroupInterface::Routing`]. An
    /// interface named in the other family than the group's is
    /// [`WindowsNetError::InterfaceFamily`], before the system is asked.
    pub fn join_group(
        &self,
        group: IpAddr,
        interface: GroupInterface,
    ) -> Result<(), WindowsNetError> {
        match (group, interface) {
            (IpAddr::V4(group), GroupInterface::Routing | GroupInterface::V4(_)) => {
                let interface = match interface {
                    GroupInterface::V4(address) => address,
                    _ => Ipv4Addr::UNSPECIFIED,
                };
                let request = ws::IP_MREQ {
                    imr_multiaddr: in_addr(group),
                    imr_interface: in_addr(interface),
                };
                set_option(self.socket, ws::IPPROTO_IP, ws::IP_ADD_MEMBERSHIP, &request)
                    .map_err(WindowsNetError::Membership)
            }
            (IpAddr::V6(group), GroupInterface::Routing | GroupInterface::Index(_)) => {
                let index = match interface {
                    GroupInterface::Index(index) => index,
                    _ => 0,
                };
                let request = ws::IPV6_MREQ {
                    ipv6mr_multiaddr: in6_addr(group),
                    ipv6mr_interface: index,
                };
                set_option(
                    self.socket,
                    ws::IPPROTO_IPV6,
                    ws::IPV6_ADD_MEMBERSHIP,
                    &request,
                )
                .map_err(WindowsNetError::Membership)
            }
            _ => Err(WindowsNetError::InterfaceFamily),
        }
    }

    /// Send multicast datagrams out of `interface`: the interface that holds an IPv4 address
    /// (`IP_MULTICAST_IF`), the interface of an index (`IPV6_MULTICAST_IF`), or, for the routing's
    /// choice, the one the system picks, which needs no option.
    pub fn set_multicast_interface(
        &self,
        interface: GroupInterface,
    ) -> Result<(), WindowsNetError> {
        match (self.local, interface) {
            (_, GroupInterface::Routing) => Ok(()),
            (SocketAddr::V4(_), GroupInterface::V4(address)) => set_option(
                self.socket,
                ws::IPPROTO_IP,
                ws::IP_MULTICAST_IF,
                &in_addr(address),
            )
            .map_err(WindowsNetError::MulticastOption),
            (SocketAddr::V6(_), GroupInterface::Index(index)) => {
                set_option(self.socket, ws::IPPROTO_IPV6, ws::IPV6_MULTICAST_IF, &index)
                    .map_err(WindowsNetError::MulticastOption)
            }
            _ => Err(WindowsNetError::InterfaceFamily),
        }
    }

    /// The hop limit of the multicast datagrams this socket sends, in the option of its family:
    /// `IP_MULTICAST_TTL` or `IPV6_MULTICAST_HOPS`, each a `DWORD` on Windows (the system's
    /// default is 1: one subnet).
    pub fn set_multicast_hops(&self, hops: u8) -> Result<(), WindowsNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (ws::IPPROTO_IP, ws::IP_MULTICAST_TTL),
            SocketAddr::V6(_) => (ws::IPPROTO_IPV6, ws::IPV6_MULTICAST_HOPS),
        };
        set_option(self.socket, level, name, &u32::from(hops))
            .map_err(WindowsNetError::MulticastOption)
    }

    /// Make every call of this socket return at once (`ioctlsocket(FIONBIO)`): a send that finds
    /// no room fails with `WSAEWOULDBLOCK` rather than wait for it, and a read that finds nothing
    /// queued says so with no poll before it.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn make_nonblocking(&self) -> Result<(), WindowsNetError> {
        super::set_nonblocking(self.socket, true).map_err(WindowsNetError::NonBlocking)?;
        self.nonblocking.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Make a receive that waits ([`DatagramSocket::recv_waiting`]) the one `recvfrom`, bounded by
    /// the socket's receive timeout (`SO_RCVTIMEO`, armed here at the wait the socket holds):
    /// `true` when the system took the option, `false` with the receive left to wait in a poll.
    /// A socket made non-blocking is turned back to blocking by its first receive that waits and
    /// not here: Winsock has no flag that keeps one read from waiting, so a socket reads at once in
    /// one call or waits in one call, and one whose reader waits on it beside other links, in
    /// `WSAPoll`, never waits in its receive and keeps the read of a non-blocking socket.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn make_receive_wait(&self) -> bool {
        if self
            .arm_receive_timeout(self.wait_ms.load(Ordering::Relaxed))
            .is_err()
        {
            return false;
        }
        self.receive_waits.store(true, Ordering::Relaxed);
        true
    }

    /// Name this socket to a wait over several links again after its receive waited in its
    /// `recvfrom`, which ended the event's association to block (`Self::waits_in_receive`): the
    /// event a wait named it by is associated anew, which makes the socket non-blocking again and,
    /// where a datagram is queued, sets the event at once, so a wait over the event made after it
    /// is woken by the input. Unassociated, the event is set by nothing, or stays set by what came
    /// before the association ended, and such a wait would sleep to its bound or never sleep. A
    /// socket no wait named has no event to put back, and the next receive that waits ends the
    /// association again.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn rest_input_wait(&self) {
        if self.nonblocking.load(Ordering::Relaxed) {
            return;
        }
        if self.event.select_again(self.socket, ws::FD_READ) {
            self.nonblocking.store(true, Ordering::Relaxed);
        }
    }

    /// Whether this host's other members of a group observe what this socket sends:
    /// `IP_MULTICAST_LOOP` or `IPV6_MULTICAST_LOOP`, each a `DWORD` on Windows.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn set_multicast_loopback(&self, on: bool) -> Result<(), WindowsNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (ws::IPPROTO_IP, ws::IP_MULTICAST_LOOP),
            SocketAddr::V6(_) => (ws::IPPROTO_IPV6, ws::IPV6_MULTICAST_LOOP),
        };
        set_option(self.socket, level, name, &u32::from(on))
            .map_err(WindowsNetError::MulticastOption)
    }

    /// Mark what this IPv4 socket sends with the traffic class `class`, as written (`IP_TOS`, a
    /// `DWORD`). An IPv6 socket is not marked here, as upstream leaves it unmarked on Windows:
    /// `Ok(false)`, and nothing is set.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn set_traffic_class(&self, class: u32) -> Result<bool, WindowsNetError> {
        match self.local {
            SocketAddr::V4(_) => set_option(self.socket, ws::IPPROTO_IP, ws::IP_TOS, &class)
                .map(|()| true)
                .map_err(WindowsNetError::MulticastOption),
            SocketAddr::V6(_) => Ok(false),
        }
    }

    /// Wait up to `timeout_us` microseconds for this socket to take another datagram.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn wait_writable(&self, timeout_us: u64) -> bool {
        super::poll_writable(
            self.socket,
            i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX),
        )
    }

    /// This socket as an entry of a set waited on for a datagram ([`Self::wait_readable_among`]).
    #[cfg(feature = "host-multicast")]
    pub(crate) fn readable_entry(&self) -> ws::WSAPOLLFD {
        ws::WSAPOLLFD {
            fd: self.socket,
            events: ws::POLLRDNORM,
            revents: 0,
        }
    }

    /// Wait up to `timeout_ms` milliseconds for any socket of `set` to have a datagram: one
    /// `WSAPoll` over the set, made once by the caller with the sockets it watches. `WSAPoll`
    /// refuses an empty set at once, so with none the thread sleeps the time instead, as a POSIX
    /// `poll` of no descriptor does.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn wait_readable_among(set: &mut [ws::WSAPOLLFD], timeout_ms: c_int) {
        if set.is_empty() {
            // SAFETY: a plain system call with a value argument.
            unsafe {
                windows_sys::Win32::System::Threading::Sleep(u32::try_from(timeout_ms).unwrap_or(0))
            };
            return;
        }
        // SAFETY: `set` is live for the call and its length is the count passed; every socket is
        // one the caller holds open for the call, and the timeout bounds the wait. A failed wait
        // returns early, and the read that follows reports the error.
        unsafe { ws::WSAPoll(set.as_mut_ptr(), set.len() as u32, timeout_ms) };
    }

    /// Leave `entry` out of every wait of its set: `WSAPoll` passes over an entry whose socket
    /// reads as a negative value, as `INVALID_SOCKET` does, and reports nothing for it.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn ignore_entry(entry: &mut ws::WSAPOLLFD) {
        entry.fd = ws::INVALID_SOCKET;
    }

    /// The port the system bound this socket to.
    fn chosen_port(&self) -> Result<u16, WindowsNetError> {
        match name_of(self.socket, ws::getsockname)
            .map_err(WindowsNetError::SockName)?
            .port()
        {
            0 => Err(WindowsNetError::NoPortChosen),
            port => Ok(port),
        }
    }

    /// Bound a receive of this socket that blocks by `ms` milliseconds (`SO_RCVTIMEO`, a `DWORD`
    /// on Windows, never 0, which would be no bound): the code when the system refuses.
    fn arm_receive_timeout(&self, ms: c_int) -> Result<(), i32> {
        set_option(
            self.socket,
            ws::SOL_SOCKET,
            ws::SO_RCVTIMEO,
            &ms.unsigned_abs().max(1),
        )
    }

    /// Whether a receive of this socket waits in its `recvfrom`: one whose receive was made to
    /// wait, turned back to blocking here when it was made non-blocking, its event's association
    /// ended first, as a socket under one cannot block. A socket the system refuses to turn waits
    /// in a poll from then on.
    fn waits_in_receive(&self) -> bool {
        if !self.receive_waits.load(Ordering::Relaxed) {
            return false;
        }
        if !self.nonblocking.load(Ordering::Relaxed) {
            return true;
        }
        if !self.event.let_go(self.socket) || super::set_nonblocking(self.socket, false).is_err() {
            self.receive_waits.store(false, Ordering::Relaxed);
            return false;
        }
        self.nonblocking.store(false, Ordering::Relaxed);
        true
    }

    /// One `recvfrom` into `buf`, made once the socket has reported input or on a socket that
    /// does not block: the length and source, `Ok(None)` when the read answered "nothing yet",
    /// any other failure as an error. A datagram longer than `buf` is the buffer's length, as a
    /// POSIX stack truncates it (the session reads it as a bad frame); Winsock fills the buffer
    /// and says `WSAEMSGSIZE`. A datagram whose source is named in a family other than the two is
    /// an error: there is no end to judge it by.
    fn receive(&self, buf: &mut [u8]) -> Result<Option<Received>, WindowsNetError> {
        self.event.before_read(self.socket);
        let mut src = RawAddr::empty();
        let room = i32::try_from(buf.len()).unwrap_or(i32::MAX);
        // SAFETY: `buf` and `src` are live and writable for the lengths given.
        let got = unsafe {
            ws::recvfrom(
                self.socket,
                buf.as_mut_ptr(),
                room,
                0,
                src.as_mut_ptr(),
                src.size_mut(),
            )
        };
        let got = if got == ws::SOCKET_ERROR {
            match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR | ws::WSAETIMEDOUT => return Ok(None),
                ws::WSAEMSGSIZE => room,
                other => return Err(WindowsNetError::Recv(other)),
            }
        } else {
            got
        };
        let from = src
            .to_socket_addr()
            .ok_or(WindowsNetError::Recv(ws::WSAEAFNOSUPPORT))?;
        Ok(Some((got as usize, from)))
    }
}

#[cfg(feature = "host-multicast")]
impl WindowsUdpSocket {
    /// Ask Winsock for each datagram's destination and arrival interface (`IP_PKTINFO`,
    /// `IPV6_PKTINFO`), and take the extension function that reads them (`WSARecvMsg`, which
    /// `WSAIoctl(SIO_GET_EXTENSION_FUNCTION_POINTER)` hands, so the library imports nothing more
    /// from `ws2_32`). Asked before the socket joins any group.
    pub(crate) fn receive_destination(&self) -> Result<(), WindowsNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (ws::IPPROTO_IP, ws::IP_PKTINFO),
            SocketAddr::V6(_) => (ws::IPPROTO_IPV6, ws::IPV6_PKTINFO),
        };
        set_flag(self.socket, level, name).map_err(WindowsNetError::MulticastOption)?;
        let mut function: ws::LPFN_WSARECVMSG = None;
        let id = ws::WSAID_WSARECVMSG;
        let mut returned: u32 = 0;
        // SAFETY: the input is a live GUID and the output a live function pointer, each of the
        // length passed; no overlapped call.
        let rc = unsafe {
            ws::WSAIoctl(
                self.socket,
                ws::SIO_GET_EXTENSION_FUNCTION_POINTER,
                (&id as *const windows_sys::core::GUID).cast(),
                core::mem::size_of_val(&id) as u32,
                (&mut function as *mut ws::LPFN_WSARECVMSG).cast(),
                core::mem::size_of::<ws::LPFN_WSARECVMSG>() as u32,
                &mut returned,
                core::ptr::null_mut(),
                None,
            )
        };
        match function {
            Some(function) if rc == 0 => {
                self.recv_msg.store(function as usize, Ordering::Release);
                Ok(())
            }
            _ => Err(WindowsNetError::MulticastOption(last_error())),
        }
    }

    /// Take one datagram into `buf` with its source and what Winsock's control messages say of
    /// where it was sent; `wait` as [`DatagramSocket::recv_waiting`] waits, else as
    /// [`DatagramSocket::try_recv`] does not. A socket that was not asked for destinations reads
    /// as `recvfrom` does, telling none.
    pub(crate) fn receive_to(
        &self,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, WindowsNetError> {
        let ready = if wait {
            self.waits_in_receive()
                || poll_readable(self.socket, self.wait_ms.load(Ordering::Relaxed))
        } else {
            self.nonblocking.load(Ordering::Relaxed) || poll_readable(self.socket, 0)
        };
        if !ready {
            return Ok(None);
        }
        self.receive_to_within(buf, &mut [0u64; CONTROL_WORDS])
    }

    /// One `WSARecvMsg` into `buf` and the control buffer `control`: a buffer too small for the
    /// destination's message has Winsock cut the messages short (`MSG_CTRUNC`), read as no
    /// destination, since the one kept may not be the one sent.
    pub(crate) fn receive_to_within(
        &self,
        buf: &mut [u8],
        control: &mut [u64],
    ) -> Result<Option<Arrival>, WindowsNetError> {
        let recv_msg = self.recv_msg.load(Ordering::Acquire);
        if recv_msg == 0 {
            return Ok(self
                .receive(buf)?
                .map(|(len, from)| Arrival::untold(len, from)));
        }
        // SAFETY: a non-zero word is the `WSARecvMsg` this socket's provider handed, stored as
        // such by `receive_destination`.
        let recv_msg: unsafe extern "system" fn(
            ws::SOCKET,
            *mut ws::WSAMSG,
            *mut u32,
            *mut windows_sys::Win32::System::IO::OVERLAPPED,
            ws::LPWSAOVERLAPPED_COMPLETION_ROUTINE,
        ) -> i32 = unsafe { core::mem::transmute(recv_msg) };
        self.event.before_read();
        let mut src = RawAddr::empty();
        let mut data = ws::WSABUF {
            len: u32::try_from(buf.len()).unwrap_or(u32::MAX),
            buf: buf.as_mut_ptr(),
        };
        let control_len = core::mem::size_of_val(control);
        let mut msg = ws::WSAMSG {
            name: src.as_mut_ptr(),
            namelen: *src.size_mut(),
            lpBuffers: &mut data,
            dwBufferCount: 1,
            Control: ws::WSABUF {
                len: u32::try_from(control_len).unwrap_or(u32::MAX),
                buf: control.as_mut_ptr().cast(),
            },
            dwFlags: 0,
        };
        let mut got: u32 = 0;
        // SAFETY: every buffer `msg` names is live and writable for the length it gives; no
        // overlapped call.
        let rc = unsafe { recv_msg(self.socket, &mut msg, &mut got, core::ptr::null_mut(), None) };
        let got = if rc == ws::SOCKET_ERROR {
            match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR | ws::WSAETIMEDOUT => return Ok(None),
                ws::WSAEMSGSIZE => data.len,
                other => return Err(WindowsNetError::Recv(other)),
            }
        } else {
            got
        };
        *src.size_mut() = msg.namelen;
        let from = src
            .to_socket_addr()
            .ok_or(WindowsNetError::Recv(ws::WSAEAFNOSUPPORT))?;
        let written = usize::try_from(msg.Control.len)
            .unwrap_or(0)
            .min(control_len);
        let (to, interface) = if msg.dwFlags & ws::MSG_CTRUNC != 0 {
            (None, None)
        } else {
            // SAFETY: `control` is a live buffer of `control_len` bytes, of which Winsock wrote
            // the first `written`.
            destination_in(unsafe {
                core::slice::from_raw_parts(control.as_ptr().cast::<u8>(), written)
            })
        };
        Ok(Some(Arrival {
            len: got as usize,
            from,
            to,
            interface,
        }))
    }
}

/// The words of a receive's control buffer: room for one destination message of either family,
/// `IN6_PKTINFO` being the larger, with its header and alignment, and to spare.
#[cfg(feature = "host-multicast")]
const CONTROL_WORDS: usize = 16;

/// The destination address and arrival interface the control messages in `control` give, walked
/// as `WSA_CMSG_FIRSTHDR` and `WSA_CMSG_NXTHDR` walk them, every read bounded by the bytes
/// Winsock wrote.
#[cfg(feature = "host-multicast")]
fn destination_in(control: &[u8]) -> (Option<IpAddr>, Option<u32>) {
    let header = core::mem::size_of::<ws::CMSGHDR>();
    let header_align = core::mem::align_of::<ws::CMSGHDR>();
    // `WSA_CMSGDATA_ALIGN`: the natural alignment of the host's widest word.
    let data_align = core::mem::align_of::<usize>();
    let round = |n: usize, to: usize| n.div_ceil(to).saturating_mul(to);
    let mut at = 0usize;
    while let Some(raw) = control.get(at..at.saturating_add(header)) {
        // SAFETY: `raw` is `size_of::<CMSGHDR>()` bytes, read unaligned.
        let cmsg: ws::CMSGHDR = unsafe { core::ptr::read_unaligned(raw.as_ptr().cast()) };
        if cmsg.cmsg_len < header {
            break;
        }
        let data_at = at.saturating_add(round(header, data_align));
        let data_len = cmsg.cmsg_len.saturating_sub(round(header, data_align));
        let data = control.get(data_at..data_at.saturating_add(data_len));
        match (cmsg.cmsg_level, cmsg.cmsg_type, data) {
            (ws::IPPROTO_IP, ws::IP_PKTINFO, Some(data))
                if data.len() >= core::mem::size_of::<ws::IN_PKTINFO>() =>
            {
                // SAFETY: `data` holds a whole `IN_PKTINFO`, read unaligned.
                let info: ws::IN_PKTINFO =
                    unsafe { core::ptr::read_unaligned(data.as_ptr().cast()) };
                // SAFETY: every view of the address union is the same four bytes.
                let addr = unsafe { info.ipi_addr.S_un.S_addr };
                return (
                    Some(IpAddr::V4(Ipv4Addr::from(addr.to_ne_bytes()))),
                    Some(info.ipi_ifindex).filter(|index| *index != 0),
                );
            }
            (ws::IPPROTO_IPV6, ws::IPV6_PKTINFO, Some(data))
                if data.len() >= core::mem::size_of::<ws::IN6_PKTINFO>() =>
            {
                // SAFETY: `data` holds a whole `IN6_PKTINFO`, read unaligned.
                let info: ws::IN6_PKTINFO =
                    unsafe { core::ptr::read_unaligned(data.as_ptr().cast()) };
                // SAFETY: every view of the address union is the same sixteen bytes.
                let bytes = unsafe { info.ipi6_addr.u.Byte };
                return (
                    Some(IpAddr::V6(core::net::Ipv6Addr::from(bytes))),
                    Some(info.ipi6_ifindex).filter(|index| *index != 0),
                );
            }
            _ => {}
        }
        at = at.saturating_add(round(cmsg.cmsg_len, header_align));
    }
    (None, None)
}

impl DatagramSocket for WindowsUdpSocket {
    type Error = WindowsNetError;

    const RESOLVES: bool = true;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        super::resolve(name, found)
    }

    type Net = ();

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::bind(at)
    }

    fn local(&self) -> SocketAddr {
        self.local
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), WindowsNetError> {
        let Ok(len) = i32::try_from(bytes.len()) else {
            return Err(WindowsNetError::Send(ws::SOCKET_ERROR, ws::WSAEMSGSIZE));
        };
        let dest = RawAddr::of(to);
        // SAFETY: `bytes` and `dest` are live for the call, lengths match.
        let sent = unsafe {
            ws::sendto(
                self.socket,
                bytes.as_ptr(),
                len,
                0,
                dest.as_ptr(),
                dest.size(),
            )
        };
        if sent == len {
            Ok(())
        } else {
            Err(WindowsNetError::Send(sent, last_error()))
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        poll_readable(self.socket, timeout_ms);
    }

    fn times_out(&self) -> bool {
        // The bounded read is a wait of the armed length and a read of what it reported.
        true
    }

    const CAN_SET_RECEIVE_TIMEOUT: bool = true;

    /// A wait of no length is refused, where a POSIX socket would read it as "for ever": the link
    /// then waits the tick, which is what it asked for at most. On a socket whose receive waits in
    /// its `recvfrom` the option that bounds that receive is armed too.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        if ms <= 0 {
            return false;
        }
        if self.receive_waits.load(Ordering::Relaxed) && self.arm_receive_timeout(ms).is_err() {
            return false;
        }
        self.wait_ms.store(ms, Ordering::Relaxed);
        true
    }

    // The one `recvfrom` on a socket whose receive waits, a timeout being `WSAETIMEDOUT`, which
    // `receive` reads as nothing; a poll of the armed wait first on any other.
    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, WindowsNetError> {
        if !self.waits_in_receive()
            && !poll_readable(self.socket, self.wait_ms.load(Ordering::Relaxed))
        {
            return Ok(None);
        }
        self.receive(buf)
    }

    // A socket that does not block is read at once and answers `WSAEWOULDBLOCK` when nothing is
    // queued: one call for each datagram, where a poll before the read made two. One that blocks,
    // which a receive that waits may have turned it back to, is asked first, so the read does not
    // wait.
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, WindowsNetError> {
        if !self.nonblocking.load(Ordering::Relaxed) && !poll_readable(self.socket, 0) {
            return Ok(None);
        }
        self.receive(buf)
    }

    fn lost_datagram(error: &WindowsNetError) -> Option<DatagramLoss> {
        match *error {
            WindowsNetError::Send(_, code) => crate::datagram_loss::lost_datagram(code),
            _ => None,
        }
    }

    fn refuses_address(error: &WindowsNetError) -> bool {
        *error == WindowsNetError::Socket(ws::WSAEAFNOSUPPORT)
    }

    fn address_in_use(error: &WindowsNetError) -> bool {
        *error == WindowsNetError::Bind(ws::WSAEADDRINUSE)
    }

    wz_runtime_coop::with_heap_link_seams! {
        type Waits = super::WindowsWaits;

        // The socket's event: its association makes the socket non-blocking, which its reads
        // then rely on.
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            let on = self.event.wait_on(self.socket, ws::FD_READ);
            if matches!(on, wz_runtime_coop::session_drive::WaitOn::Event(_)) {
                self.nonblocking.store(true, Ordering::Relaxed);
            }
            Some(on)
        }

    }
}

wz_runtime_coop::with_heap_link_seams! {
    #[cfg(feature = "host-multicast")]
    impl WindowsUdpSocket {
        /// What a wait for room on this socket names it by.
        pub(crate) fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
        }
    }
}

impl Drop for WindowsUdpSocket {
    fn drop(&mut self) {
        close(self.socket);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::net::Ipv6Addr;

    /// The IPv4 loopback, on a port the system picks.
    const LOOPBACK: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

    /// The IPv6 loopback, on a port the system picks.
    const LOOPBACK_V6: SocketAddr = SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 0);

    fn pair() -> (WindowsUdpSocket, WindowsUdpSocket) {
        (
            WindowsUdpSocket::bind(LOOPBACK).expect("a first socket"),
            WindowsUdpSocket::bind(LOOPBACK).expect("a second socket"),
        )
    }

    /// A socket option of `socket` read back, as the `DWORD` Windows keeps it in.
    fn option(socket: &WindowsUdpSocket, level: i32, name: i32) -> u32 {
        let mut value: u32 = u32::MAX;
        let mut len = core::mem::size_of::<u32>() as i32;
        // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
        let rc = unsafe {
            ws::getsockopt(
                socket.socket,
                level,
                name,
                (&mut value as *mut u32).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0, "getsockopt answered {}", last_error());
        value
    }

    #[test]
    fn a_bind_on_port_zero_names_the_port_the_system_chose() {
        let socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
        assert_eq!(socket.local().ip(), LOOPBACK.ip());
        assert_ne!(
            socket.local().port(),
            0,
            "the locator must name a real port"
        );
    }

    #[test]
    fn a_datagram_sent_to_a_socket_is_taken_with_its_source() {
        let (a, b) = pair();
        a.send_to(b.local(), b"ping").expect("a send");
        let mut buf = [0u8; 16];
        assert!(b.set_receive_timeout(500));
        let (len, src) = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram within the receive timeout");
        assert_eq!(&buf[..len], b"ping");
        assert_eq!(
            src,
            a.local(),
            "the source is the sender's address and port"
        );
    }

    /// Needs the host's IPv6 loopback.
    #[test]
    fn an_ipv6_datagram_is_taken_with_its_source() {
        let a = WindowsUdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
        let b = WindowsUdpSocket::bind(LOOPBACK_V6).expect("a second IPv6 socket");
        assert_ne!(b.local().port(), 0, "the locator must name a real port");
        a.send_to(b.local(), b"ping6").expect("a send");
        let mut buf = [0u8; 16];
        assert!(b.set_receive_timeout(500));
        let (len, src) = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram within the receive timeout");
        assert_eq!(&buf[..len], b"ping6");
        assert_eq!(src, a.local(), "the source is the sender's end");
    }

    #[test]
    fn a_quiet_socket_answers_nothing_yet_both_ways_and_does_not_block() {
        let socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
        let mut buf = [0u8; 16];
        assert_eq!(socket.try_recv(&mut buf), Ok(None));
        let started = std::time::Instant::now();
        assert_eq!(socket.recv_waiting(&mut buf), Ok(None));
        let waited = started.elapsed();
        assert!(
            waited < std::time::Duration::from_millis(200),
            "a wait is bounded by the armed wait, took {waited:?}"
        );
    }

    #[test]
    fn a_queued_datagram_is_taken_without_waiting_and_then_nothing() {
        let (a, b) = pair();
        a.send_to(b.local(), b"now").expect("a send");
        b.wait_readable(500);
        let mut buf = [0u8; 16];
        let (len, ..) = b
            .try_recv(&mut buf)
            .expect("no error")
            .expect("a queued datagram");
        assert_eq!(&buf[..len], b"now");
        assert_eq!(b.try_recv(&mut buf), Ok(None), "and then nothing");
    }

    /// A socket that blocks is asked before its read, so a read that must not wait does not.
    /// Turned red by a `try_recv` that reads a socket that blocks with no poll first.
    #[test]
    fn a_blocking_socket_is_asked_before_a_read_that_must_not_wait() {
        let socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
        let mut buf = [0u8; 16];
        let polls = super::super::readable_polls();
        assert_eq!(
            socket.try_recv(&mut buf),
            Ok(None),
            "nothing queued, and no wait"
        );
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "the read of a socket that blocks polls first"
        );
    }

    /// A socket made non-blocking is read at once: nothing queued and a queued datagram are each
    /// one `recvfrom`, with no poll before it. Turned red by a `try_recv` that polls a socket that
    /// does not block.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_socket_made_non_blocking_is_read_with_no_poll_before_it() {
        let (a, b) = pair();
        b.make_nonblocking().expect("non-blocking");
        let mut buf = [0u8; 16];
        let polls = super::super::readable_polls();
        assert_eq!(b.try_recv(&mut buf), Ok(None), "nothing queued yet");
        assert_eq!(
            super::super::readable_polls(),
            polls,
            "a read of nothing polls nothing"
        );
        a.send_to(b.local(), b"now").expect("a send");
        b.wait_readable(500);
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "CONTROL: the wait polls"
        );
        let (len, src) = b
            .try_recv(&mut buf)
            .expect("no error")
            .expect("the queued datagram");
        assert_eq!(&buf[..len], b"now");
        assert_eq!(
            src,
            a.local(),
            "the source is the sender's address and port"
        );
        assert_eq!(b.try_recv(&mut buf), Ok(None), "and then nothing");
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "the reads of what is queued poll nothing"
        );
    }

    /// A socket whose receive was made to wait reads in its `recvfrom`, with no poll before it: a
    /// quiet socket waits the armed time out there, and a datagram that comes after is taken by
    /// the one call. CONTROL: before any receive waited, the socket is still non-blocking and a
    /// read that must not wait polls nothing. Turned red by a `recv_waiting` that polls a socket
    /// whose receive waits, by one that reads it while it still returns at once (the time not
    /// waited out), or by a `set_receive_timeout` that leaves the option unarmed.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_receive_made_to_wait_is_one_recvfrom_bounded_by_its_timeout() {
        use std::time::{Duration, Instant};

        let (a, b) = pair();
        b.make_nonblocking().expect("non-blocking");
        assert!(
            b.make_receive_wait(),
            "the system takes the receive timeout"
        );
        let mut buf = [0u8; 16];
        let polls = super::super::readable_polls();
        assert_eq!(b.try_recv(&mut buf), Ok(None), "CONTROL: nothing queued");
        assert_eq!(
            super::super::readable_polls(),
            polls,
            "CONTROL: still read at once, with no poll"
        );

        assert!(b.set_receive_timeout(300));
        assert_eq!(
            option(&b, ws::SOL_SOCKET, ws::SO_RCVTIMEO),
            300,
            "the receive is bounded by the option"
        );
        let started = Instant::now();
        assert_eq!(b.recv_waiting(&mut buf), Ok(None), "nothing was sent");
        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_millis(150),
            "the time was waited out in the receive, took {waited:?}"
        );
        assert!(
            waited < Duration::from_secs(3),
            "and bounded by it, took {waited:?}"
        );
        assert_eq!(
            super::super::readable_polls(),
            polls,
            "the wait polled nothing"
        );

        a.send_to(b.local(), b"now").expect("a send");
        assert!(b.set_receive_timeout(2_000));
        let (len, src) = b
            .recv_waiting(&mut buf)
            .expect("a receive that timed out leaves the socket readable")
            .expect("the datagram");
        assert_eq!(&buf[..len], b"now");
        assert_eq!(
            src,
            a.local(),
            "the source is the sender's address and port"
        );
        assert_eq!(
            super::super::readable_polls(),
            polls,
            "taken by the one recvfrom"
        );
    }

    /// Once a receive that waits turned the socket back to blocking, a read that must not wait asks
    /// it first and does not wait: nothing queued is answered at once, and a queued datagram is
    /// taken. Turned red by a `try_recv` that reads such a socket with no poll first (it would wait
    /// the armed receive timeout out), or by a turn to blocking that leaves the socket marked
    /// non-blocking.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_read_that_must_not_wait_asks_a_socket_turned_blocking_first() {
        use std::time::{Duration, Instant};

        let (a, b) = pair();
        b.make_nonblocking().expect("non-blocking");
        assert!(b.make_receive_wait());
        assert!(b.set_receive_timeout(20));
        let mut buf = [0u8; 16];
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(None),
            "the receive that turns the socket to blocking"
        );
        assert!(b.set_receive_timeout(3_000));
        let polls = super::super::readable_polls();
        let started = Instant::now();
        assert_eq!(b.try_recv(&mut buf), Ok(None), "nothing queued");
        assert!(
            started.elapsed() < Duration::from_millis(1_000),
            "and no wait, took {:?}",
            started.elapsed()
        );
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "the read asked the socket first"
        );
        a.send_to(b.local(), b"now").expect("a send");
        b.wait_readable(500);
        let (len, ..) = b
            .try_recv(&mut buf)
            .expect("no error")
            .expect("the queued datagram");
        assert_eq!(&buf[..len], b"now");
    }

    /// A socket whose receive was not made to wait keeps its wait in a poll: the receive timeout is
    /// the poll's alone, the option is left unarmed, and a non-blocking socket stays so. Turned red
    /// by a `set_receive_timeout` or a `recv_waiting` that takes every socket for one whose
    /// receive waits.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_receive_not_made_to_wait_waits_in_a_poll() {
        let (_a, b) = pair();
        b.make_nonblocking().expect("non-blocking");
        assert!(b.set_receive_timeout(30));
        assert_eq!(
            option(&b, ws::SOL_SOCKET, ws::SO_RCVTIMEO),
            0,
            "no receive timeout is armed"
        );
        let mut buf = [0u8; 16];
        let polls = super::super::readable_polls();
        assert_eq!(b.recv_waiting(&mut buf), Ok(None));
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "the wait is the poll's"
        );
        assert_eq!(b.try_recv(&mut buf), Ok(None));
        assert_eq!(
            super::super::readable_polls(),
            polls + 1,
            "still non-blocking: read at once"
        );
    }

    #[test]
    fn a_longer_wait_is_taken_and_a_quiet_socket_waits_it_out() {
        let (_a, b) = pair();
        assert!(b.set_receive_timeout(150));
        let started = std::time::Instant::now();
        let mut buf = [0u8; 16];
        assert_eq!(b.recv_waiting(&mut buf), Ok(None));
        let waited = started.elapsed();
        assert!(
            waited >= std::time::Duration::from_millis(120),
            "the wait is the armed 150 ms, took {waited:?}"
        );
        assert!(!b.set_receive_timeout(0), "a wait of no length is refused");
    }

    #[test]
    fn a_datagram_longer_than_the_buffer_is_truncated_to_it() {
        let (a, b) = pair();
        a.send_to(b.local(), b"0123456789").expect("a send");
        let mut buf = [0u8; 4];
        assert!(b.set_receive_timeout(500));
        let (len, src) = b
            .recv_waiting(&mut buf)
            .expect("a long datagram is no error")
            .expect("a datagram");
        assert_eq!(len, 4, "the buffer's length, as a POSIX stack truncates");
        assert_eq!(&buf, b"0123");
        assert_eq!(src, a.local());
    }

    /// A send to a port nobody holds brings back an unreachable report; with the report turned
    /// off, the next receive of the sender takes the datagram queued behind it.
    #[test]
    fn an_unreachable_port_does_not_fail_the_senders_next_receive() {
        let (a, b) = pair();
        let gone = {
            let closed = WindowsUdpSocket::bind(LOOPBACK).expect("a socket to close");
            closed.local()
        };
        a.send_to(gone, b"to nobody")
            .expect("a send to a closed port");
        std::thread::sleep(std::time::Duration::from_millis(50));
        b.send_to(a.local(), b"after").expect("a send");
        let mut buf = [0u8; 16];
        assert!(a.set_receive_timeout(500));
        let (len, ..) = a
            .recv_waiting(&mut buf)
            .expect("the report of the closed port is not a failed read")
            .expect("the datagram behind it");
        assert_eq!(&buf[..len], b"after");
    }

    #[test]
    fn binding_a_port_that_is_taken_is_a_bind_error() {
        let first = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
        match WindowsUdpSocket::bind(first.local()) {
            Err(WindowsNetError::Bind(e)) => assert_eq!(e, ws::WSAEADDRINUSE),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("a second bind on a taken port must fail"),
        }
    }

    #[test]
    fn a_shared_port_is_bound_twice() {
        let first = WindowsUdpSocket::bind_shared(LOOPBACK).expect("a shared socket");
        let second = WindowsUdpSocket::bind_shared(first.local()).expect("the same port again");
        assert_eq!(second.local(), first.local());
    }

    /// Only a socket the system has no family for is the family's refusal: a dial that meets it
    /// is not retried, any other failure is.
    #[test]
    fn only_a_missing_family_is_refused_for_its_family() {
        assert!(WindowsUdpSocket::refuses_address(&WindowsNetError::Socket(
            ws::WSAEAFNOSUPPORT
        )));
        assert!(!WindowsUdpSocket::refuses_address(
            &WindowsNetError::Socket(ws::WSAEMFILE)
        ));
        assert!(!WindowsUdpSocket::refuses_address(&WindowsNetError::Bind(
            ws::WSAEAFNOSUPPORT
        )));
    }

    /// A bind of a port another socket holds is refused as that, kept apart from a system with no
    /// socket to give and from a family it lacks. CONTROL: no socket left is `Exhausted`. Turned
    /// red by a refusal that names every failed bind one way.
    #[test]
    fn a_port_another_socket_holds_is_refused_as_in_use() {
        use wz_runtime_coop::udp_link::bind_refused;
        use wz_session_core::transport_refusal::LinkOpenError;

        let first = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
        let taken = WindowsUdpSocket::bind(first.local())
            .err()
            .expect("the port is held");
        assert_eq!(
            bind_refused::<WindowsUdpSocket>(taken),
            LinkOpenError::AddressInUse
        );
        assert_eq!(
            bind_refused::<WindowsUdpSocket>(WindowsNetError::Socket(ws::WSAEMFILE)),
            LinkOpenError::Exhausted,
            "CONTROL: no socket left"
        );
        assert_eq!(
            bind_refused::<WindowsUdpSocket>(WindowsNetError::Socket(ws::WSAEAFNOSUPPORT)),
            LinkOpenError::Unsupported
        );
    }

    #[test]
    fn an_interface_of_the_other_family_is_refused_before_the_system_is_asked() {
        let socket = WindowsUdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
        let v6_group = IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1));
        assert_eq!(
            socket.join_group(v6_group, GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            Err(WindowsNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.join_group(IpAddr::from([224, 0, 0, 224]), GroupInterface::Index(1)),
            Err(WindowsNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.set_multicast_interface(GroupInterface::Index(1)),
            Err(WindowsNetError::InterfaceFamily)
        );
        assert_eq!(
            socket.set_multicast_interface(GroupInterface::Routing),
            Ok(())
        );
    }

    /// A member joins a group on the interface the routing picks and hears a datagram this host
    /// sends to the group, the multicast path a group transport runs over. Not the loopback: the
    /// Windows loopback adapter carries no group.
    #[test]
    fn a_member_joined_on_the_routings_interface_hears_the_group() {
        let group = Ipv4Addr::new(239, 255, 71, 23);
        let member = WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
            .expect("a member");
        member
            .join_group(IpAddr::V4(group), GroupInterface::Routing)
            .expect("the join on the routing's interface");
        let sender =
            WindowsUdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0))).expect("a sender");
        sender
            .set_multicast_interface(GroupInterface::Routing)
            .expect("the routing's egress asks nothing");
        sender
            .send_to(SocketAddr::from((group, member.local().port())), b"group")
            .expect("a send to the group");
        let mut buf = [0u8; 16];
        assert!(member.set_receive_timeout(1000));
        let (len, ..) = member
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("the group's datagram");
        assert_eq!(&buf[..len], b"group");
    }

    /// The hop limit is set in the option of the socket's family, and read back from it.
    #[test]
    fn the_hop_limit_is_the_option_of_the_sockets_family() {
        let v4 = WindowsUdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
        v4.set_multicast_hops(4).expect("a hop limit");
        assert_eq!(option(&v4, ws::IPPROTO_IP, ws::IP_MULTICAST_TTL), 4);
        let v6 = WindowsUdpSocket::bind(LOOPBACK_V6).expect("an IPv6 socket");
        v6.set_multicast_hops(6).expect("a hop limit");
        assert_eq!(option(&v6, ws::IPPROTO_IPV6, ws::IPV6_MULTICAST_HOPS), 6);
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// The stack's waits name each socket to the system, the set's last one too: a datagram
        /// queued there ends the wait at once. A wait over more sockets than the set holds, or one
        /// that names a handle of another stack's, is the bounded look. CONTROL: a wait over quiet
        /// sockets that fill the set sleeps its time. Turned red by a set that keeps only the first
        /// socket, or one that waits on part of a larger set for the whole time.
        #[test]
        fn the_stacks_waits_name_each_socket_and_look_at_what_they_cannot() {
            use std::time::{Duration, Instant};
            use std::vec::Vec;
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};

            let waits = super::super::WindowsWaits;
            let (quiet, sender) = pair();
            let ready = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &WindowsUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its event"))
            };
            let mut set: Vec<LinkWait> = (0..crate::WAIT_SET_SOCKETS).map(|_| on(&quiet)).collect();

            let started = Instant::now();
            waits.wait(&set, 100);
            assert!(
                started.elapsed() >= Duration::from_millis(80),
                "CONTROL: quiet sockets that fill the set sleep the wait's time"
            );

            let started = Instant::now();
            waits.wait(&[on(&quiet), LinkWait::input(WaitOn::AppLink(7))], 5_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "a handle of another stack's is the bounded look, took {:?}",
                started.elapsed()
            );

            set.push(on(&quiet));
            let started = Instant::now();
            waits.wait(&set, 5_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "a wait past the set is the bounded look, took {:?}",
                started.elapsed()
            );

            set.pop();
            set.pop();
            set.push(on(&ready));
            sender.send_to(ready.local(), b"wake").expect("a send");
            let started = Instant::now();
            waits.wait(&set, 5_000);
            assert!(
                started.elapsed() < Duration::from_millis(2_500),
                "the datagram on the set's last socket ended the wait, took {:?}",
                started.elapsed()
            );
        }

        /// A socket whose receive waited in its `recvfrom` is out of the wait over its event, and
        /// naming its input again puts it back: a datagram queued after the receive sets the event
        /// once the socket is named again, and a read that must not wait takes it with no poll, the
        /// socket returning at once again. CONTROL: before it is named again, a wait over the
        /// event does not find the datagram. Turned red by a naming that leaves the association
        /// ended (`WindowsUdpSocket::rest_input_wait`, `SocketEvent::select_again`), or one that
        /// leaves the socket marked blocking.
        #[cfg(feature = "host-multicast")]
        #[test]
        fn a_socket_whose_receive_waited_is_named_to_its_wait_again() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};

            let waits = super::super::WindowsWaits;
            let (a, b) = pair();
            b.make_nonblocking().expect("non-blocking");
            let on = LinkWait::input(b.input_wait().expect("a socket names its event"));
            assert!(b.make_receive_wait());
            assert!(b.set_receive_timeout(20));
            let mut buf = [0u8; 16];
            assert_eq!(b.recv_waiting(&mut buf), Ok(None), "nothing was sent");

            a.send_to(b.local(), b"late").expect("a send");
            assert_eq!(
                waits.wait_ready(&mut [on], 200),
                0,
                "CONTROL: out of the wait, the datagram sets no event"
            );
            b.rest_input_wait();
            assert_eq!(
                waits.wait_ready(&mut [on], 5_000),
                1,
                "named again, the queued datagram sets the event"
            );
            let polls = super::super::readable_polls();
            let (len, _) = b
                .try_recv(&mut buf)
                .expect("no error")
                .expect("the queued datagram");
            assert_eq!(&buf[..len], b"late");
            assert_eq!(
                super::super::readable_polls(),
                polls,
                "read at once again, with no poll"
            );
        }

        /// A wait that tells what it found ready moves the socket with a datagram and the handle it
        /// cannot name to the front, and answers two: the quiet sockets stay behind. A set of quiet
        /// sockets alone answers none. Turned red by a wait that answers every entry, which would
        /// ask a quiet port for a connection after every wait.
        #[test]
        fn the_stacks_wait_moves_what_it_found_ready_to_the_front() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, WaitOn};

            let waits = super::super::WindowsWaits;
            let (quiet, sender) = pair();
            let ready = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &WindowsUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its event"))
            };
            let mut set = [on(&quiet), on(&quiet)];
            assert_eq!(
                waits.wait_ready(&mut set, 10),
                0,
                "CONTROL: quiet sockets alone are none ready"
            );

            let elsewhere = LinkWait::input(WaitOn::AppLink(7));
            sender.send_to(ready.local(), b"wake").expect("a send");
            // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
            waits.wait(&[on(&ready)], 5_000);
            let mut set = [on(&quiet), on(&ready), on(&quiet), elsewhere];
            let found = waits.wait_ready(&mut set, 5_000);
            assert_eq!(found, 2, "the socket with a datagram and the handle it cannot name");
            assert_eq!(set.get(..found), Some(&[on(&ready), elsewhere][..]));
        }

        /// A session's wake ends a wait over the sockets beside it once its waker is woken from
        /// another thread, and the wait that found it resets it: the next wait sleeps its time.
        /// CONTROL: before the waker is woken the wait sleeps too. Turned red by a wake never named
        /// to the wait, or one left set after the wait that found it.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_sessions_wake_ends_the_wait_beside_it_and_is_quiet_after() {
            use std::time::{Duration, Instant};
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake};

            let waits = super::super::WindowsWaits;
            let (quiet, _sender) = pair();
            let wake = waits.wake().expect("the system makes a wake");
            let set = [
                LinkWait::input(quiet.input_wait().expect("a socket names its event")),
                LinkWait::input(wake.on()),
            ];
            let started = Instant::now();
            waits.wait(&set, 50);
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "CONTROL: nothing woke it"
            );
            // SAFETY: the thread that takes the waker is joined before the wake is dropped.
            let waker = unsafe { wake.waker() };
            let waking = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(100));
                waker.wake();
            });
            let started = Instant::now();
            waits.wait(&set, 10_000);
            let waited = started.elapsed();
            waking.join().expect("the waking thread");
            assert!(
                waited < Duration::from_secs(5),
                "the wake ended the wait: {waited:?}"
            );
            let started = Instant::now();
            waits.wait(&set, 50);
            assert!(
                started.elapsed() >= Duration::from_millis(40),
                "the wait that found the wake reset it"
            );
        }

        /// Whether the event `on` names is set within `ms` milliseconds, asked of the system alone:
        /// nothing resets it, so it is as it was for the wait a test makes after.
        #[cfg(feature = "alloc")]
        fn set_within(on: wz_runtime_coop::session_drive::WaitOn, ms: u32) -> bool {
            use wz_runtime_coop::session_drive::WaitOn;
            let (WaitOn::Wake(handle) | WaitOn::Event(handle)) = on else {
                return false;
            };
            let handles = [handle as windows_sys::Win32::Foundation::HANDLE];
            // SAFETY: one live event for the call; the timeout bounds the wait.
            let got = unsafe { ws::WSAWaitForMultipleEvents(1, handles.as_ptr(), 0, ms, 0) };
            got == ws::WSA_WAIT_EVENT_0.unsigned_abs()
        }

        /// A wake set while no wait looks keeps its word until a wait finds it: that wait ends at
        /// once and answers the wake alone, even beside a set full of links, since wakes are named
        /// first. CONTROL: the wake stays set while no wait looks. Turned red by a wake named after
        /// the links, which a full set leaves out, or one a wait that did not find it reset.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wake_set_before_a_wait_keeps_its_word_until_one_finds_it() {
            use std::time::{Duration, Instant};
            use std::vec::Vec;
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake};

            let waits = super::super::WindowsWaits;
            let (quiet, _sender) = pair();
            let wake = waits.wake().expect("the system makes a wake");
            let mut set: Vec<LinkWait> = (0..crate::WAIT_SET_SOCKETS)
                .map(|_| LinkWait::input(quiet.input_wait().expect("a socket names its event")))
                .collect();
            set.push(LinkWait::input(wake.on()));
            wake.wake();
            assert!(set_within(wake.on(), 0), "CONTROL: the wake is set");
            assert!(set_within(wake.on(), 0), "CONTROL: and stays set while no wait looks");
            let started = Instant::now();
            let found = waits.wait_ready(&mut set, 5_000);
            assert!(
                started.elapsed() < Duration::from_millis(1_000),
                "the wake ended the wait at once, took {:?}",
                started.elapsed()
            );
            assert_eq!(found, 1, "the wake alone was found");
            assert_eq!(set.first(), Some(&LinkWait::input(wake.on())));
            assert!(!set_within(wake.on(), 0), "the wait that found the wake reset it");
        }

        /// A wait resets the wake it found set and no socket's event beside it, past an entry before
        /// the wake that it cannot name: a socket with a datagram keeps its event set for its link.
        /// Turned red by a wait that resets every event it was given, or a socket's event read as
        /// a wake.
        #[cfg(feature = "alloc")]
        #[test]
        fn a_wait_reads_the_ready_wake_and_no_socket_beside_it() {
            use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, SessionWake, WaitOn};

            let waits = super::super::WindowsWaits;
            let (_quiet, sender) = pair();
            let ready = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
            let on = |socket: &WindowsUdpSocket| {
                LinkWait::input(socket.input_wait().expect("a socket names its event"))
            };
            let wake = waits.wake().expect("the system makes a wake");
            sender.send_to(ready.local(), b"data").expect("a send");
            // The datagram has arrived once a wait on its socket alone ends; nothing reads it.
            waits.wait(&[on(&ready)], 5_000);
            assert_eq!(
                waits.wait_ready(&mut [on(&ready)], 0),
                1,
                "CONTROL: the datagram waits on its socket"
            );
            wake.wake();
            assert!(set_within(wake.on(), 5_000), "CONTROL: the wake is set");
            let elsewhere = LinkWait::input(WaitOn::AppLink(7));
            waits.wait(&[elsewhere, on(&ready), LinkWait::input(wake.on())], 5_000);
            assert_eq!(
                waits.wait_ready(&mut [on(&ready)], 0),
                1,
                "the socket keeps its datagram and its event"
            );
            assert_eq!(
                waits.wait_ready(&mut [LinkWait::input(wake.on())], 0),
                0,
                "the wake the wait found set was reset"
            );
        }
    }
}
