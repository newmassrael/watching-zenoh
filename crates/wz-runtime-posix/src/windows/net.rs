// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows host's datagram seam: UDP over Winsock, IPv4 and IPv6.
//!
//! [`WindowsUdpSocket`] is the socket `wz_runtime_coop::udp_link` is written against
//! ([`DatagramSocket`]), as the POSIX half's `PosixUdpSocket` is; the session's link over it is
//! `stream_link::StreamFlow`. Nothing here allocates: the socket is a handle, the address it is
//! bound to and the wait its blocking reads are bounded by.
//!
//! Winsock has no `MSG_DONTWAIT`, so a read of a socket that blocks, which must not wait, asks
//! `WSAPoll` first and reads only what it reports; a socket made non-blocking (the sockets of a
//! group are) is read at once, `WSAEWOULDBLOCK` being nothing queued, as the stream seam reads.
//! The bounded read of the drive loop is the same poll with the wait the link armed. On the heap
//! profile a socket a session's waits hold keeps one overlapped receive standing on the session's
//! completion port instead ([`DatagramSocket::COMPLETES_INTO_BUFFER`]): into the buffer its link
//! owns, or of no bytes behind a read in the call.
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
    bound_at, close_as, in6_addr, in_addr, last_error, name_of, open_socket, poll_readable,
    set_flag, set_option, RawAddr, WindowsNetError,
};

/// One UDP socket on the host, of the family of the address it is bound to, whose bounded read
/// waits as long as its link armed it to ([`SERVICE_WAIT_MS`] until it says otherwise).
pub struct WindowsUdpSocket {
    socket: ws::SOCKET,
    wait_ms: AtomicI32,
    /// Whether every call of the socket returns at once (`make_nonblocking`): set before the
    /// socket is handed to another thread.
    nonblocking: AtomicBool,
    /// The receive the socket keeps standing while a session's waits hold it.
    posted: super::Standing,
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
        let this = Self {
            socket,
            wait_ms: AtomicI32::new(SERVICE_WAIT_MS),
            nonblocking: AtomicBool::new(false),
            posted: super::Standing::datagram(socket),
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
    /// (`IP_MULTICAST_IF`), the interface of an index (`IPV6_MULTICAST_IF`), or the one the system's
    /// routing picks. An IPv4 socket asks for that one by the unspecified address: one that states
    /// no interface sends its group's datagrams out of the loopback, which no other host hears.
    pub fn set_multicast_interface(
        &self,
        interface: GroupInterface,
    ) -> Result<(), WindowsNetError> {
        match (bound_at(self.socket), interface) {
            (SocketAddr::V4(_), GroupInterface::Routing | GroupInterface::V4(_)) => {
                let address = match interface {
                    GroupInterface::V4(address) => address,
                    _ => Ipv4Addr::UNSPECIFIED,
                };
                set_option(
                    self.socket,
                    ws::IPPROTO_IP,
                    ws::IP_MULTICAST_IF,
                    &in_addr(address),
                )
                .map_err(WindowsNetError::MulticastOption)
            }
            (SocketAddr::V6(_), GroupInterface::Routing) => Ok(()),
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
        let (level, name) = match bound_at(self.socket) {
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

    /// Make a send of this socket that finds no room wait for it again, and a read of it ask
    /// before it reads.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn make_blocking(&self) -> Result<(), WindowsNetError> {
        super::set_nonblocking(self.socket, false).map_err(WindowsNetError::NonBlocking)?;
        self.nonblocking.store(false, Ordering::Relaxed);
        Ok(())
    }

    /// Whether this host's other members of a group observe what this socket sends:
    /// `IP_MULTICAST_LOOP` or `IPV6_MULTICAST_LOOP`, each a `DWORD` on Windows.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn set_multicast_loopback(&self, on: bool) -> Result<(), WindowsNetError> {
        let (level, name) = match bound_at(self.socket) {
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
        match bound_at(self.socket) {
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

    /// One `recvfrom` into `buf`, made once the socket has reported input or on a socket that
    /// does not block: what it took, `Ok(None)` when the read answered "nothing yet", any other
    /// failure as an error. A datagram longer than `buf` fills the buffer and the read says
    /// `WSAEMSGSIZE`: the buffer's length, told cut. A datagram whose source is named in a family
    /// other than the two is an error: there is no end to judge it by.
    fn receive(&self, buf: &mut [u8]) -> Result<Option<Received>, WindowsNetError> {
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
        let cut = if got == ws::SOCKET_ERROR {
            match last_error() {
                ws::WSAEWOULDBLOCK | ws::WSAEINTR => return Ok(None),
                ws::WSAEMSGSIZE => true,
                other => return Err(WindowsNetError::Recv(other)),
            }
        } else {
            false
        };
        let from = src
            .to_socket_addr()
            .ok_or(WindowsNetError::Recv(ws::WSAEAFNOSUPPORT))?;
        Ok(Some(if cut {
            Received::cut_to(buf.len(), from)
        } else {
            Received::whole(got as usize, from)
        }))
    }
}

#[cfg(feature = "host-multicast")]
impl WindowsUdpSocket {
    /// Ask Winsock for each datagram's destination and arrival interface, and keep the function
    /// that reads them (`wz_dgram_dest::ask_destination`). Asked before the socket joins any group.
    pub(crate) fn receive_destination(&self) -> Result<(), WindowsNetError> {
        let receiver = wz_dgram_dest::ask_destination(self.socket, bound_at(self.socket).is_ipv6())
            .map_err(WindowsNetError::MulticastOption)?;
        self.recv_msg.store(receiver.word(), Ordering::Release);
        Ok(())
    }

    /// Take one datagram into `buf` with its source and what Winsock's control messages say of
    /// where it was sent; `wait` as [`DatagramSocket::recv_waiting`] waits, else as
    /// [`DatagramSocket::try_recv`] does not. A socket that was not asked for destinations reads
    /// as `recvfrom` does, telling none.
    pub(crate) fn receive_to(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, WindowsNetError> {
        if wait {
            if !poll_readable(self.socket, self.wait_ms.load(Ordering::Relaxed)) {
                return Ok(None);
            }
            return self.receive_to_now(buf, true);
        }
        self.posted.read_in_call(right, || {
            if !self.nonblocking.load(Ordering::Relaxed) && !poll_readable(self.socket, 0) {
                return Ok(None);
            }
            self.receive_to_now(buf, false)
        })
    }

    /// One read of a datagram with what Winsock's control messages say of where it was sent,
    /// made once the socket has reported input or on a socket that does not block.
    fn receive_to_now(
        &self,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, WindowsNetError> {
        // SAFETY: the word is 0 or the one `receive_destination` stored from a receiver.
        let receiver =
            unsafe { wz_dgram_dest::Receiver::from_word(self.recv_msg.load(Ordering::Acquire)) };
        let Some(receiver) = receiver else {
            return Ok(self
                .receive(buf)?
                .map(|got| Arrival::untold(got.len, got.from, got.cut)));
        };
        receiver
            .recv(self.socket, buf, wait)
            .map_err(WindowsNetError::Recv)
    }
}

impl DatagramSocket for WindowsUdpSocket {
    type Error = WindowsNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    const RESOLVES: bool = true;

    fn resolve(
        name: &wz_runtime_coop::locator_text::NamedHost<'_>,
        found: &mut [SocketAddr],
    ) -> usize {
        super::resolve(name, found)
    }

    type Net = ();

    // zenoh-pico's Windows open of a unicast UDP link reads no interface of its endpoint
    // (`vendor/zenoh-pico/src/link/transport/udp/udp_windows.c` @ `_ZP_UNUSED(iface);`), so a
    // dial that names one binds as any other and the system routes it.
    const PASSES_OVER_INTERFACE: bool = true;

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, WindowsNetError> {
        Self::bind(at)
    }

    fn local(&self) -> SocketAddr {
        bound_at(self.socket)
    }

    // As the stream's (`WindowsTcpSocket`): the adapter table is `host-multicast`'s.
    #[cfg(feature = "host-multicast")]
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        crate::interfaces::interface_names_of_address(address, each)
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

    fn wait_readable_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        timeout_ms: c_int,
    ) {
        // A receive standing into the link's buffer would take the datagram the poll waits for.
        if self.posted.settle_read(right) {
            return;
        }
        poll_readable(self.socket, timeout_ms);
    }

    fn times_out(&self) -> bool {
        // The bounded read is a wait of the armed length and a read of what it reported.
        true
    }

    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = true;

    // As the POSIX socket holds (`crate::hold_for`).
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        crate::hold_for(timeout_us)
    }

    #[cfg(feature = "multicast-send-hold")]
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        crate::measured(|| {
            super::poll_writable(
                self.socket,
                i32::try_from(timeout_us.div_ceil(1_000)).unwrap_or(i32::MAX),
            )
        })
    }

    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "multicast-send-hold")]
        fn send_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
        }
    }

    const CAN_SET_RECEIVE_TIMEOUT: bool = true;

    /// A wait of no length is refused, where a POSIX socket would read it as "for ever": the link
    /// then waits the tick, which is what it asked for at most.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        if ms <= 0 {
            return false;
        }
        self.wait_ms.store(ms, Ordering::Relaxed);
        true
    }

    // A poll of the armed wait, and the read of what it reported. A datagram a receive standing
    // into the link's buffer completed with is that buffer's, which the link's next receive takes.
    fn recv_waiting_by(
        &self,
        mut right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, WindowsNetError> {
        if self.posted.settle_read(right.lend())
            || !poll_readable(self.socket, self.wait_ms.load(Ordering::Relaxed))
        {
            return Ok(None);
        }
        self.posted.read_in_call(right, || self.receive(buf))
    }

    // A socket that does not block is read at once and answers `WSAEWOULDBLOCK` when nothing is
    // queued: one call for each datagram, where a poll before the read made two. One that blocks
    // is asked first, so the read does not wait.
    fn try_recv_by(
        &self,
        right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, WindowsNetError> {
        self.posted.read_in_call(right, || {
            if !self.nonblocking.load(Ordering::Relaxed) && !poll_readable(self.socket, 0) {
                return Ok(None);
            }
            self.receive(buf)
        })
    }

    const COMPLETES_INTO_BUFFER: bool = super::Standing::POSTS;

    // A datagram longer than `buf` is the buffer's length, told cut, as `receive` reads one.
    unsafe fn recv_posted_by(
        &self,
        mut right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, WindowsNetError> {
        // SAFETY: the caller keeps the trait's contract for `buf`, which is what the receive
        // posted into it needs.
        let (got, cut) = match unsafe { self.posted.read(right.lend(), buf) } {
            None => return self.try_recv_by(right, buf),
            Some(Ok(None)) => return Ok(None),
            Some(Ok(Some(got))) => (got, false),
            Some(Err(ws::WSAEMSGSIZE)) => (buf.len(), true),
            Some(Err(code)) => return Err(WindowsNetError::Recv(code)),
        };
        let from = self
            .posted
            .source()
            .ok_or(WindowsNetError::Recv(ws::WSAEAFNOSUPPORT))?;
        Ok(Some(if cut {
            Received::cut_to(got, from)
        } else {
            Received::whole(got, from)
        }))
    }

    fn posted_read(&self) -> wz_runtime_coop::session_drive::PostedRead {
        self.posted.standing()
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

        // The socket itself, whose receive completes on the session's port.
        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            Some(wz_runtime_coop::session_drive::WaitOn::Socket(self.socket))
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
        // Out of every wait and every look by its handle first: the close may give its value to the next socket.
        self.posted.end();
        close_as(self.socket, "a datagram socket's drop");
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

    /// A dial whose endpoint names a NIC binds as one that names none, absent NIC or not, under
    /// either `udp-interface-bind`: zenoh-pico's Windows open passes the interface over, and so
    /// does zenoh on Windows, which binds no socket to a device. Turned red by a Windows socket
    /// that leaves the dial to bind out of the NIC, which this socket refuses, or that refuses a
    /// device it cannot bind to.
    #[test]
    fn a_dial_naming_a_nic_binds_as_one_that_names_none() {
        use wz_runtime_coop::udp_link::dial_socket;
        use wz_session_core::policy::UdpInterfaceBind;
        const { assert!(<WindowsUdpSocket as DatagramSocket>::PASSES_OVER_INTERFACE) };
        let node = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let peer = SocketAddr::new(node, 7447);
        for binding in [UdpInterfaceBind::Address, UdpInterfaceBind::Device] {
            let named = dial_socket::<WindowsUdpSocket>(
                &(),
                node,
                peer,
                "udp/127.0.0.1:7447#iface=wz-no-such-if0",
                binding,
            )
            .expect("a socket bound as any dial's");
            let unnamed =
                dial_socket::<WindowsUdpSocket>(&(), node, peer, "udp/127.0.0.1:7447", binding)
                    .expect("CONTROL");
            assert_eq!(named.local().ip(), unnamed.local().ip(), "{binding:?}");
            assert_ne!(named.local().port(), 0);
        }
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
        let (a, mut b) = pair();
        a.send_to(b.local(), b"ping").expect("a send");
        let mut buf = [0u8; 16];
        assert!(b.set_receive_timeout(500));
        let Received { len, from: src, .. } = b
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
        let mut b = WindowsUdpSocket::bind(LOOPBACK_V6).expect("a second IPv6 socket");
        assert_ne!(b.local().port(), 0, "the locator must name a real port");
        a.send_to(b.local(), b"ping6").expect("a send");
        let mut buf = [0u8; 16];
        assert!(b.set_receive_timeout(500));
        let Received { len, from: src, .. } = b
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("a datagram within the receive timeout");
        assert_eq!(&buf[..len], b"ping6");
        assert_eq!(src, a.local(), "the source is the sender's end");
    }

    #[test]
    fn a_quiet_socket_answers_nothing_yet_both_ways_and_does_not_block() {
        let mut socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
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
        let (a, mut b) = pair();
        a.send_to(b.local(), b"now").expect("a send");
        b.wait_readable(500);
        let mut buf = [0u8; 16];
        let Received { len, .. } = b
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
        let mut socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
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
        let (a, mut b) = pair();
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
        let Received { len, from: src, .. } = b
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

    /// A receive that waits waits in a poll: the receive timeout is the poll's alone, the option is
    /// left unarmed, and a non-blocking socket stays so. Turned red by a `set_receive_timeout` that
    /// arms `SO_RCVTIMEO`, or a `recv_waiting` that waits in its `recvfrom` (no poll is made).
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_receive_that_waits_waits_in_a_poll() {
        let (_a, mut b) = pair();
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
        let (_a, mut b) = pair();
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

    /// A datagram longer than the buffer fills it, and the read that says `WSAEMSGSIZE` gives the
    /// buffer's length told cut, with its source; one exactly as long after it is whole. Turned
    /// red by a receive that reads `WSAEMSGSIZE` as a whole datagram or as a failure.
    #[test]
    fn a_datagram_longer_than_the_buffer_is_told_cut_to_it() {
        let (a, mut b) = pair();
        a.send_to(b.local(), b"0123456789").expect("a send");
        a.send_to(b.local(), b"abcd").expect("a send");
        let mut buf = [0u8; 4];
        assert!(b.set_receive_timeout(500));
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(Some(Received::cut_to(4, a.local()))),
            "a long datagram is no error, and is told cut"
        );
        assert_eq!(&buf, b"0123");
        assert_eq!(
            b.recv_waiting(&mut buf),
            Ok(Some(Received::whole(4, a.local()))),
            "one as long as the buffer is whole"
        );
    }

    /// A send to a port nobody holds brings back an unreachable report; with the report turned
    /// off, the next receive of the sender takes the datagram queued behind it.
    #[test]
    fn an_unreachable_port_does_not_fail_the_senders_next_receive() {
        let (mut a, b) = pair();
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
        let Received { len, .. } = a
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

    /// The routing's choice is stated to the system as the unspecified address, over an interface
    /// named before it, which a socket whose egress nothing named asks for. Turned red by a routing's
    /// choice that leaves the option as it was.
    #[test]
    fn the_routings_egress_is_the_unspecified_address() {
        let socket = WindowsUdpSocket::bind(LOOPBACK).expect("an IPv4 socket");
        socket
            .set_multicast_interface(GroupInterface::V4(Ipv4Addr::LOCALHOST))
            .expect("the loopback's egress");
        let loopback = u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets());
        assert_eq!(
            option(&socket, ws::IPPROTO_IP, ws::IP_MULTICAST_IF),
            loopback
        );
        crate::group::MulticastSocket::send_by_routing(&socket).expect("the routing's egress");
        assert_eq!(option(&socket, ws::IPPROTO_IP, ws::IP_MULTICAST_IF), 0);
    }

    /// A scouting window's IPv4 asker is bound to the address it is handed, leaves by it, writes to
    /// the group and does not block; a group of the other family is refused. No datagram is sent, so
    /// the loopback is enough. Turned red by an asker bound to the wildcard, one left on the
    /// routing's interface, or one made for an IPv6 group.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn a_scouting_asker_is_bound_to_its_address_and_leaves_by_it() {
        use crate::multicast::{bind_scout_asker, MulticastError, PlanError};

        let group = IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224));
        let asker = bind_scout_asker::<WindowsUdpSocket>(group, 7446, Ipv4Addr::LOCALHOST.into())
            .expect("an asker on the loopback");
        assert_eq!(asker.peer, SocketAddr::new(group, 7446));
        assert_eq!(asker.socket.local().ip(), LOOPBACK.ip());
        assert_ne!(asker.socket.local().port(), 0);
        assert_eq!(
            option(&asker.socket, ws::IPPROTO_IP, ws::IP_MULTICAST_IF),
            u32::from_ne_bytes(Ipv4Addr::LOCALHOST.octets())
        );
        assert!(
            asker.socket.nonblocking.load(Ordering::Relaxed),
            "an asker does not block"
        );
        assert!(matches!(
            bind_scout_asker::<WindowsUdpSocket>(
                IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x1)),
                7446,
                Ipv4Addr::LOCALHOST.into()
            ),
            Err(MulticastError::Plan(PlanError::IfaceFamily))
        ));
    }

    /// An IPv6 asker is bound to the IPv6 wildcard and leaves by the index of its interface; index 0
    /// leaves it on the routing's, and an IPv4 group is refused. Windows numbers its loopback
    /// pseudo-interface 1. Turned red by an IPv6 asker bound to its address, one left on the
    /// routing's interface where its interface has an index, or one made for an IPv4 group.
    #[cfg(feature = "host-multicast")]
    #[test]
    fn an_ipv6_asker_leaves_by_its_interfaces_index() {
        use crate::interfaces::MulticastInterface;
        use crate::multicast::{bind_scout_asker, MulticastError, PlanError};

        const LOOPBACK_INDEX: u32 = 1;
        let group = IpAddr::V6(Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 0x1));
        let by = |index, address| MulticastInterface {
            index,
            address: IpAddr::V6(address),
        };
        let loopback = by(LOOPBACK_INDEX, Ipv6Addr::LOCALHOST);
        for (interface, egress) in [
            (loopback, LOOPBACK_INDEX),
            (by(0, Ipv6Addr::UNSPECIFIED), 0),
        ] {
            let asker = bind_scout_asker::<WindowsUdpSocket>(group, 7446, interface)
                .expect("an IPv6 asker");
            assert_eq!(asker.peer, SocketAddr::new(group, 7446));
            assert_eq!(asker.socket.local().ip(), IpAddr::V6(Ipv6Addr::UNSPECIFIED));
            assert_eq!(
                option(&asker.socket, ws::IPPROTO_IPV6, ws::IPV6_MULTICAST_IF),
                egress
            );
        }
        assert!(matches!(
            bind_scout_asker::<WindowsUdpSocket>(
                IpAddr::V4(Ipv4Addr::new(224, 0, 0, 224)),
                7446,
                loopback
            ),
            Err(MulticastError::Plan(PlanError::IfaceFamily))
        ));
    }

    /// `sender` sends to `group` on `member`'s port, and `member` reads that datagram within a
    /// second.
    fn the_member_hears_the_sender(
        member: &mut WindowsUdpSocket,
        sender: &WindowsUdpSocket,
        group: Ipv4Addr,
    ) {
        sender
            .send_to(SocketAddr::from((group, member.local().port())), b"group")
            .expect("a send to the group");
        let mut buf = [0u8; 16];
        assert!(member.set_receive_timeout(1000));
        let Received { len, .. } = member
            .recv_waiting(&mut buf)
            .expect("no error")
            .expect("the group's datagram");
        assert_eq!(&buf[..len], b"group");
    }

    /// A member joins a group on this host's loopback adapter, found by its type, and hears a
    /// datagram sent to the group out of that adapter by a sender bound to its address: the
    /// multicast path a group transport runs over, on the one adapter every host has, whatever the
    /// host routes. Turned red by a join or an egress that does not name the interface it is
    /// handed, which a host that routes no group refuses or does not carry.
    #[test]
    fn a_member_joined_on_the_loopback_hears_the_group() {
        let loopback = super::super::loopback_v4().expect("the host's loopback adapter");
        let group = Ipv4Addr::new(239, 255, 71, 23);
        let mut member =
            WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
                .expect("a member");
        member
            .join_group(IpAddr::V4(group), GroupInterface::V4(loopback))
            .expect("the join on the loopback");
        let sender = WindowsUdpSocket::bind(SocketAddr::from((loopback, 0))).expect("a sender");
        sender
            .set_multicast_interface(GroupInterface::V4(loopback))
            .expect("the loopback's egress");
        the_member_hears_the_sender(&mut member, &sender, group);
    }

    /// A join on the interface the routing picks is what the host's routing makes of it: where the
    /// host routes the group the member hears a datagram this host sends to it by the routing, and
    /// where it routes it nowhere the join is refused as having no route to it
    /// (`WSAEHOSTUNREACH`), the refusal a group link opened there reports. Which of the two the host
    /// gave is printed. Turned red by a join on the routing's interface refused for any other
    /// reason, or one taken whose member hears nothing.
    #[test]
    fn a_join_on_the_routings_interface_hears_the_group_or_finds_no_route() {
        let group = Ipv4Addr::new(239, 255, 71, 24);
        let mut member =
            WindowsUdpSocket::bind_shared(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
                .expect("a member");
        match member.join_group(IpAddr::V4(group), GroupInterface::Routing) {
            Err(refused) => {
                std::println!("this host routes no group: {refused:?}");
                assert_eq!(
                    refused,
                    WindowsNetError::Membership(ws::WSAEHOSTUNREACH),
                    "a join on the routing's interface is refused only for want of a route"
                );
            }
            Ok(()) => {
                std::println!("this host routes the group");
                let sender = WindowsUdpSocket::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)))
                    .expect("a sender");
                sender
                    .set_multicast_interface(GroupInterface::Routing)
                    .expect("the routing's egress");
                the_member_hears_the_sender(&mut member, &sender, group);
            }
        }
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
        use std::time::{Duration, Instant};
        use std::vec::Vec;
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits, PostedRead, WaitOn};

        /// `socket`'s entry, held by `waits`, read once in the call so a receive of no bytes
        /// stands for it: quiet until a datagram comes.
        fn quiet_entry(waits: &super::super::WindowsWaits, socket: &mut WindowsUdpSocket) -> LinkWait {
            let on = LinkWait::input(socket.input_wait().expect("a socket names itself"));
            waits.attach(on.on);
            assert_eq!(
                waits.wait_ready(&mut [on], 0),
                1,
                "CONTROL: the association marks the socket for its first read"
            );
            let mut buf = [0u8; 16];
            assert_eq!(socket.try_recv(&mut buf), Ok(None), "CONTROL: nothing was sent");
            on
        }

        /// A wait over a hundred quiet sockets and one a datagram came to answers that one alone,
        /// at its front, within a dequeue. CONTROL: the set alone is quiet for its time. Turned red
        /// by a wait over a set bounded at 64 sockets, which looks at the rest and answers all.
        #[test]
        fn a_wait_over_a_hundred_sockets_answers_the_one_a_datagram_came_to() {
            let waits = super::super::WindowsWaits::holding(101);
            let sender = WindowsUdpSocket::bind(LOOPBACK).expect("a sender");
            let mut sockets: Vec<WindowsUdpSocket> = (0..101)
                .map(|_| WindowsUdpSocket::bind(LOOPBACK).expect("a socket"))
                .collect();
            let mut set: Vec<LinkWait> = sockets.iter_mut().map(|s| quiet_entry(&waits, s)).collect();
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 50_000), 0, "CONTROL: quiet");
            assert!(started.elapsed() >= Duration::from_millis(40));
            let last = sockets.last().expect("a socket");
            let last_on = LinkWait::input(last.input_wait().expect("a socket names itself"));
            sender.send_to(last.local(), b"wake").expect("a send");
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 5_000_000), 1);
            assert!(started.elapsed() < Duration::from_secs(2));
            assert_eq!(set.first(), Some(&last_on));
        }

        /// A read in the call leaves a receive of no bytes standing that peeks: the wait after it
        /// is quiet until a datagram comes, and a second datagram queued behind the one read keeps
        /// the socket ready. Turned red by a receive of no bytes that takes the datagram it
        /// completes for (the read after it finds nothing), or a read that arms nothing.
        #[test]
        fn a_read_in_the_call_leaves_a_receive_standing_that_peeks() {
            let waits = super::super::WindowsWaits::holding(8);
            let (a, mut b) = pair();
            let on = quiet_entry(&waits, &mut b);
            assert_eq!(waits.wait_ready(&mut [on], 50_000), 0, "CONTROL: quiet");
            a.send_to(b.local(), b"one").expect("a send");
            a.send_to(b.local(), b"two").expect("a send");
            assert_eq!(waits.wait_ready(&mut [on], 5_000_000), 1);
            let mut buf = [0u8; 16];
            let Received { len, from: src, .. } = b.try_recv(&mut buf).expect("no error").expect("the first");
            assert_eq!((&buf[..len], src), (&b"one"[..], a.local()));
            assert_eq!(waits.wait_ready(&mut [on], 1_000_000), 1, "the second keeps it ready");
            let Received { len, .. } = b.try_recv(&mut buf).expect("no error").expect("the second");
            assert_eq!(&buf[..len], b"two");
            assert_eq!(waits.wait_ready(&mut [on], 50_000), 0, "nothing is left");
        }

        /// A receive posted into the link's buffer stands until a datagram comes, ends the wait
        /// when it does, and hands it over in that buffer with its source; a datagram longer than
        /// the buffer is the buffer's length, as a read in the call takes it. CONTROL: the receive
        /// posts and finds nothing. Turned red by a socket that reads in the call where a session
        /// holds it, or a long datagram read as a failed receive.
        #[test]
        fn a_posted_receive_completes_into_the_links_buffer_with_its_source() {
            const { assert!(WindowsUdpSocket::COMPLETES_INTO_BUFFER) };
            let waits = super::super::WindowsWaits::holding(8);
            let (a, mut b) = pair();
            let on = LinkWait::input(b.input_wait().expect("a socket names itself"));
            waits.attach(on.on);
            assert_eq!(waits.wait_ready(&mut [on], 0), 1, "CONTROL: the association");
            let mut buf = [0u8; 64];
            // SAFETY: the same buffer is handed again, untouched, and outlives the socket's read.
            assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "CONTROL");
            assert_eq!(b.posted_read(), PostedRead::Pending);
            a.send_to(b.local(), b"posted").expect("a send");
            assert_eq!(waits.wait_ready(&mut [on], 5_000_000), 1);
            assert_eq!(b.posted_read(), PostedRead::Done);
            // SAFETY: as above.
            assert_eq!(
                unsafe { b.recv_posted(&mut buf) },
                Ok(Some(Received::whole(6, a.local())))
            );
            assert_eq!(buf.get(..6), Some(&b"posted"[..]));
            let mut small = [0u8; 4];
            // SAFETY: as above, for the second buffer.
            assert_eq!(unsafe { b.recv_posted(&mut small) }, Ok(None));
            a.send_to(b.local(), b"0123456789").expect("a send");
            assert_eq!(waits.wait_ready(&mut [on], 5_000_000), 1);
            // SAFETY: as above.
            assert_eq!(
                unsafe { b.recv_posted(&mut small) },
                Ok(Some(Received::cut_to(4, a.local()))),
                "a long datagram completes cut to the buffer, and told so"
            );
            assert_eq!(&small, b"0123");
            drop(b);
        }

        /// A posted receive that hands a datagram over keeps its socket ready, though nothing
        /// stands for it then: the wait after answers at once, and once the read after it has
        /// posted again the socket is quiet. Turned red by a read that forgets the key of the
        /// socket it took a datagram of (the wait after it finds nothing ready and nothing
        /// standing to end it).
        #[test]
        fn a_posted_receive_that_took_a_datagram_keeps_its_socket_ready() {
            let waits = super::super::WindowsWaits::holding(8);
            let (a, mut b) = pair();
            let on = LinkWait::input(b.input_wait().expect("a socket names itself"));
            waits.attach(on.on);
            assert_eq!(waits.wait_ready(&mut [on], 0), 1, "CONTROL: the association");
            let mut buf = [0u8; 64];
            // SAFETY: the same buffer is handed again, untouched, and outlives the socket's read.
            assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "CONTROL");
            a.send_to(b.local(), b"one").expect("a send");
            assert_eq!(waits.wait_ready(&mut [on], 5_000_000), 1);
            // SAFETY: as above.
            assert_eq!(
                unsafe { b.recv_posted(&mut buf) },
                Ok(Some(Received::whole(3, a.local())))
            );
            assert_eq!(waits.wait_ready(&mut [on], 0), 1, "kept ready after the datagram");
            // SAFETY: as above.
            assert_eq!(unsafe { b.recv_posted(&mut buf) }, Ok(None), "posted again");
            assert_eq!(waits.wait_ready(&mut [on], 50_000), 0, "quiet with a receive standing");
            drop(b);
        }

        /// A socket dropped with the receive of no bytes its read in the call left standing, on a
        /// port no other thread dequeues, returns: its drop takes the cancelled receive off the
        /// port itself. Turned red by a drop that waits for the receive's status without dequeuing
        /// the port, which the system may write only as the packet is dequeued (the drop never
        /// returns).
        #[test]
        fn a_socket_dropped_with_a_receive_standing_returns() {
            let waits = super::super::WindowsWaits::holding(8);
            let mut socket = WindowsUdpSocket::bind(LOOPBACK).expect("a socket");
            let _on = quiet_entry(&waits, &mut socket);
            let (done, ended) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                drop(socket);
                done.send(()).expect("the test waits for it");
            });
            assert_eq!(
                ended.recv_timeout(Duration::from_secs(5)),
                Ok(()),
                "the drop returned"
            );
        }

        /// A drop on one thread while another dequeues the port returns once that thread has
        /// taken the cancelled receive, long before the other's bound, and the other's wait still
        /// ends for its own socket. Turned red by a drop that neither dequeues nor waits for the
        /// thread that does (it never returns), or a dequeuing thread that does not say it took a
        /// batch (the drop waits out the other's 10 s).
        #[test]
        fn a_drop_while_another_thread_dequeues_returns_once_that_thread_took_its_receive() {
            let waits = super::super::WindowsWaits::holding(8);
            let (mut kept, mut dropped) = pair();
            let kept_on = quiet_entry(&waits, &mut kept);
            let _dropped_on = quiet_entry(&waits, &mut dropped);
            let other = waits.clone();
            let waiting = std::thread::spawn(move || {
                let started = Instant::now();
                let found = other.wait_ready(&mut [kept_on], 10_000_000);
                (found, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(100));
            let (done, ended) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                drop(dropped);
                done.send(()).expect("the test waits for it");
            });
            assert_eq!(
                ended.recv_timeout(Duration::from_secs(5)),
                Ok(()),
                "the drop returned"
            );
            let sender = WindowsUdpSocket::bind(LOOPBACK).expect("a sender");
            sender.send_to(kept.local(), b"own").expect("a send");
            let (found, waited) = waiting.join().expect("the waiting thread");
            assert_eq!(found, 1, "its own socket ended it");
            assert!(waited >= Duration::from_millis(80), "CONTROL: {waited:?}");
            assert!(waited < Duration::from_secs(8), "{waited:?}");
        }

        /// A handle of another stack's beside a held socket is the bounded look: the wait ends
        /// within it and answers that handle alone. Turned red by a wait that sleeps its whole
        /// bound past an entry the port cannot tell of, or one that answers the quiet socket too.
        #[test]
        fn a_handle_of_another_stack_is_the_bounded_look_and_answered_alone() {
            let waits = super::super::WindowsWaits::holding(8);
            let (_a, mut b) = pair();
            let on = quiet_entry(&waits, &mut b);
            let elsewhere = LinkWait::input(WaitOn::AppLink(7));
            let mut set = [on, elsewhere];
            let started = Instant::now();
            assert_eq!(waits.wait_ready(&mut set, 5_000_000), 1);
            assert!(started.elapsed() < Duration::from_secs(1));
            assert_eq!(set.first(), Some(&elsewhere));
        }
    }
}
