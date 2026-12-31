// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Zephyr profile's network seam: UDP over Zephyr's own BSD sockets.
//!
//! R2916. zenoh-pico's Zephyr port networks through the sockets Zephyr's net
//! stack provides (`vendor/zenoh-pico/src/system/zephyr/network.c`), so it
//! reaches whatever interface the board's Zephyr drivers bring up. This
//! profile used to reuse lwIP `NO_SYS` instead, which has no netif over
//! Zephyr's device drivers: a wz image on real Zephyr hardware could only talk
//! to its own loopback. [`ZephyrUdpSocket`] is the socket.
//!
//! The link itself is not written here. [`DatagramSocket`] is the seam a platform's socket
//! implements, and the link over it is the one link body of `wz_runtime_coop`
//! (`wz_runtime_coop::link_body::LinkBody`), shared with every other stack that has BSD sockets
//! under a cooperative loop: its outbound half the session core's
//! [`BoxedLinkDriver`](wz_session_core::link::BoxedLinkDriver), its inbound half the cooperative
//! drive loop's [`SessionDatagramLink`](wz_runtime_coop::session_drive::SessionDatagramLink). The
//! stacks over this socket are `crate::links::ZephyrLinks` on the heap profile and `ZephyrStack`
//! on the slot one.
//!
//! Zephyr's net stack runs its RX path on its own threads, so there is no
//! input path for the drive loop to pump. What the loop's thread owes it is
//! the CPU: [`SessionDatagramLink::service`](wz_runtime_coop::session_drive::SessionDatagramLink::service)
//! waits on the link's socket for up to
//! one millisecond (`poll` with a timeout), so the net threads get to run between
//! iterations and a datagram that arrives is taken the moment it is queued, not at
//! the end of a sleep.

#[cfg(feature = "alloc")]
use alloc::vec::Vec;
use core::ffi::{c_int, c_void};
use core::mem::size_of;

use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};

use wz_runtime_coop::datagram_loss::{socket_rows, DatagramLoss, LossRows};
use wz_runtime_coop::group_transport::{GroupInterface, GroupSend, GroupTransport};
pub use wz_runtime_coop::link_storage::{RxRegion, TxRegion};
use wz_runtime_coop::udp_link::Received;
pub use wz_runtime_coop::udp_link::{DatagramSocket, SERVICE_WAIT_MS, UDP_RX_CAPACITY};
use wz_session_core::group_locator::sent_by_own;
use wz_session_core::link::{LinkCause, LinkCauseKind, LostCause};
use zephyr_sys::errno;
use zephyr_sys::socket::{
    bind, getsockname, poll, recvfrom, socket, IpMreqn, PollFd, SockLen, Sockaddr, SockaddrIn,
    SockaddrIn6, SockaddrStorage, AF_INET, AF_INET6, IPPROTO_IP, IPPROTO_UDP, IP_ADD_MEMBERSHIP,
    IP_DROP_MEMBERSHIP, IP_MULTICAST_TTL, MSG_DONTWAIT, MSG_TRUNC, POLLIN, SOCK_DGRAM,
};
#[cfg(wz_net_ipv6)]
use zephyr_sys::socket::{
    Ipv6Mreq, IPPROTO_IPV6, IPV6_ADD_MEMBERSHIP, IPV6_DROP_MEMBERSHIP, IPV6_MULTICAST_HOPS,
    IPV6_MULTICAST_IF,
};

use crate::calls::{hold_us, sendto, setsockopt};

extern "C" {
    /// `k_msleep(ms)` — a `static inline` in Zephyr's headers, so the board
    /// supplies it as a real symbol; the deploy's cooperative loop yields
    /// through the same seam.
    fn wz_yield_ms(ms: i32);

    /// The node's zenoh id: write up to `cap` bytes to `out` and return how many
    /// (1 to 16), or return 0 when the board has no identity to give. A board
    /// serves it from the link-layer address of the interface its sessions run
    /// on, which is unique per NIC and the same on every boot.
    fn wzApplicationGetZid(out: *mut u8, cap: usize) -> usize;

    /// Bound every blocking read of the socket `fd` by `ms` milliseconds (`SO_RCVTIMEO`). 0 on
    /// success, -1 when the image has no receive timeout or the stack refuses one. A board
    /// serves it from C because the option's struct is the C library's.
    fn wz_net_set_rcvtimeo_ms(fd: c_int, ms: c_int) -> c_int;

    /// Whether the `recvfrom` that just returned -1 did so because its timeout ran out (a quiet
    /// link), not because it failed. `errno` is out of the FFI's reach.
    fn wz_net_recv_timed_out() -> c_int;

    /// Whether the `socket` that just returned -1 did so because the image's stack has no
    /// socket of the family asked for: Zephyr's `net_context_get` sets `EPFNOSUPPORT` for an
    /// IPv6 socket on an image built without `CONFIG_NET_IPV6`
    /// (`subsys/net/ip/net_context.c`, "IPv6 disabled"), and `EAFNOSUPPORT` for a family it does
    /// not know. `errno` is a macro Rust cannot read, so the board answers it from C.
    fn wz_net_socket_family_refused() -> c_int;

    /// Have the socket `fd` wait in no call (`on` not 0), or wait again (`on` 0): 0 on success,
    /// -1 when the stack refuses. A board serves it from C because `zsock_fcntl` is a syscall
    /// wrapper Rust cannot name.
    pub(crate) fn wz_net_set_nonblocking(fd: c_int, on: c_int) -> c_int;
}

#[cfg(wz_net_ipv4)]
extern "C" {
    /// The board's own IPv4 address on the interface the sessions run on: write
    /// its four octets, most significant first, to `out[0..4]` and return 1, or
    /// return 0 while it has none (a DHCP lease not yet granted, a link not up).
    /// A board serves it from the net stack's interface, so the address is
    /// whatever the interface really holds, never a constant of the firmware.
    /// Defined by the board on an image with `CONFIG_NET_IPV4`.
    fn wzApplicationGetIpv4Address(out: *mut u8) -> i32;
}

#[cfg(wz_net_ipv6)]
extern "C" {
    /// The board's own global IPv6 address, preferred, on the interface the sessions run on:
    /// write its sixteen bytes to `out[0..16]` and return 1, or return 0 while it has none
    /// (autoconfiguration not done, a link not up). The IPv6 twin of
    /// `wzApplicationGetIpv4Address`, defined by the board on an image with `CONFIG_NET_IPV6`.
    fn wzApplicationGetIpv6Address(out: *mut u8) -> i32;
}

/// The longest zenoh id: 16 bytes.
pub const ZID_MAX: usize = 16;

/// How often [`await_board_ip`] asks the board again.
const ADDRESS_POLL_MS: u32 = 100;

/// The board's global IPv6 address, if its interface has one now. Only on an image whose stack
/// has IPv6 (`CONFIG_NET_IPV6`); the unspecified address is read as none, as for IPv4.
#[cfg(wz_net_ipv6)]
pub fn board_ipv6() -> Option<Ipv6Addr> {
    let mut octets = [0u8; 16];
    // SAFETY: the hook writes sixteen bytes through a pointer to a live local of that size.
    let have = unsafe { wzApplicationGetIpv6Address(octets.as_mut_ptr()) };
    let address = Ipv6Addr::from(octets);
    (have == 1 && !address.is_unspecified()).then_some(address)
}

/// The node's own address, of the family the image's Kconfig chose for it
/// (`CONFIG_WZ_NODE_IPV4` or `CONFIG_WZ_NODE_IPV6`): what the node binds its links on and
/// advertises as its locators.
pub fn board_ip() -> Option<IpAddr> {
    #[cfg(wz_node_ipv6)]
    {
        board_ipv6().map(IpAddr::V6)
    }
    #[cfg(all(not(wz_node_ipv6), wz_net_ipv4))]
    {
        board_ipv4().map(IpAddr::from)
    }
    // A stack with neither family (an lwIP image, whose Zephyr has no networking) has no address
    // of Zephyr's to give.
    #[cfg(all(not(wz_node_ipv6), not(wz_net_ipv4)))]
    {
        None
    }
}

/// Wait up to `budget_ms` for the board to have its own address, of the family the image chose
/// ([`board_ip`]), yielding to the net stack between asks, and return it. `None` is a board that
/// never got one (no DHCP server or router answered, no link): the caller reports that, since a
/// node with no address has nothing to listen on and no locator to advertise.
pub fn await_board_ip(budget_ms: u32) -> Option<IpAddr> {
    await_board(budget_ms, board_ip)
}

/// Ask `read` for the board's address until it has one or `budget_ms` has passed.
fn await_board<T>(budget_ms: u32, read: fn() -> Option<T>) -> Option<T> {
    let mut waited = 0;
    loop {
        if let Some(address) = read() {
            return Some(address);
        }
        if waited >= budget_ms {
            return None;
        }
        // SAFETY: the board's `k_msleep` seam; blocks this thread for the poll.
        unsafe { wz_yield_ms(ADDRESS_POLL_MS as i32) };
        waited += ADDRESS_POLL_MS;
    }
}

/// The board's IPv4 address, if its interface has one now.
///
/// The board answering 1 with 0.0.0.0 is read as no address: an unspecified
/// address is what a bound-to-nothing interface reports, and a link that names
/// itself `udp/0.0.0.0:<port>` is not one a peer can reach. Only on an image whose stack has
/// IPv4 (`CONFIG_NET_IPV4`).
#[cfg(wz_net_ipv4)]
pub fn board_ipv4() -> Option<[u8; 4]> {
    let mut octets = [0u8; 4];
    // SAFETY: the hook writes four bytes through a pointer to a live local.
    let have = unsafe { wzApplicationGetIpv4Address(octets.as_mut_ptr()) };
    (have == 1 && octets != [0; 4]).then_some(octets)
}

/// The node's zenoh id as the board gives it, 1 to [`ZID_MAX`] bytes, or `None`
/// when it has none. Never a constant of the firmware: two boards running the
/// same image must not claim the same id on one network.
#[cfg(feature = "alloc")]
pub fn board_zid() -> Option<Vec<u8>> {
    board_zid_fixed().map(|(id, len)| id[..len].to_vec())
}

/// [`board_zid`] with no allocator: the id's bytes in an array of [`ZID_MAX`], and how many of
/// them are the id. The one place the hook is called.
pub fn board_zid_fixed() -> Option<([u8; ZID_MAX], usize)> {
    let mut id = [0u8; ZID_MAX];
    // SAFETY: the hook writes at most `ZID_MAX` bytes through a pointer to a
    // live local of that size, and returns how many.
    let len = unsafe { wzApplicationGetZid(id.as_mut_ptr(), ZID_MAX) };
    (1..=ZID_MAX).contains(&len).then_some((id, len))
}

/// Wait up to `budget_ms` for the board to have an IPv4 address, as [`await_board_ip`] waits for
/// the address of the node's family: what an image whose interface is configured in IPv4 by its
/// own Kconfig reads.
#[cfg(wz_net_ipv4)]
pub fn await_board_ipv4(budget_ms: u32) -> Option<[u8; 4]> {
    await_board(budget_ms, board_ipv4)
}

/// Why a socket call failed. The error names the CALL. One that a standing link's loss is told by
/// keeps the `errno` the board read after it (`wz_net_errno`), and any other its return value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZephyrNetError {
    /// `socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP)` (or a stream's, or `AF_INET6`'s) returned this.
    /// An `AF_INET6` socket on an image without `CONFIG_NET_IPV6` is refused here.
    Socket(c_int),
    /// `socket` refused the family asked for: the image's stack was built without it (an IPv6
    /// socket on an image without `CONFIG_NET_IPV6`). No later call opens one.
    NoFamily,
    /// An IPv6 address whose scope is above 255: Zephyr's `sin6_scope_id` is one byte, so the
    /// stack cannot be told the interface, and the call is not made.
    ScopeTooWide(u32),
    /// A multicast interface named in the other family than the group's (an IPv4 address for an
    /// IPv6 group, an index for an IPv4 one), or an index above Zephyr's 255: no call was made.
    InterfaceFamily,
    /// `setsockopt` of a multicast egress option (`IP_MULTICAST_TTL`, `IPV6_MULTICAST_HOPS`,
    /// `IPV6_MULTICAST_IF`) returned this.
    MulticastOption(c_int),
    /// `bind` returned this.
    Bind(c_int),
    /// `getsockname` returned this when the port a bind on port 0 was given
    /// was read back.
    SockName(c_int),
    /// A bind on port 0 succeeded and the stack reported port 0 all the same,
    /// so there is no port for the link's locator to name.
    NoPortChosen,
    /// `sendto` took this many bytes of a datagram, short of all of it.
    Send(isize),
    /// `sendto` refused a datagram, or a stream's `send` failed, with this `errno`.
    SendRefused(c_int),
    /// `poll` failed with this `errno`.
    Poll(c_int),
    /// `recvfrom` returned this, and `errno` did not say the socket had nothing queued.
    Recv(isize),
    /// A stream's `recv` failed with this `errno`.
    RecvRefused(c_int),
    /// `setsockopt` returned this joining or leaving a multicast group. A stack
    /// built without IGMP refuses the join, and so does an interface address no
    /// interface holds.
    Membership(c_int),
    /// A stream's `connect` returned this: the other end did not take the
    /// connection, or the image has no TCP (`CONFIG_NET_TCP`).
    Connect(c_int),
    /// A stream's connect begun without waiting ended with this error (`SO_ERROR`), or the
    /// `getsockopt` that reads it failed with this `errno`.
    ConnectEnded(c_int),
    /// The board refused to switch a stream's socket to wait in no call, or back
    /// (`wz_net_set_nonblocking`).
    Blocking(c_int),
    /// A stream's `setsockopt(TCP_NODELAY)` returned this.
    NoDelay(c_int),
    /// A stream's `getpeername` returned this.
    PeerName(c_int),
    /// A listener's `setsockopt(SO_REUSEADDR)` returned this: the image has no
    /// `CONFIG_NET_CONTEXT_REUSEADDR`.
    ReuseAddr(c_int),
    /// A stream's or a listener's `setsockopt(SO_KEEPALIVE)` returned this, on an image built
    /// with `CONFIG_NET_TCP_KEEPALIVE`.
    KeepAlive(c_int),
    /// `listen` returned this: the image has no TCP (`CONFIG_NET_TCP`), or the socket was not
    /// bound.
    Listen(c_int),
    /// `accept` returned this although `poll` reported the listener readable: the stack had no
    /// descriptor to give the connection, or the peer gave up before it was taken.
    Accept(c_int),
}

/// What a link that ended by Zephyr's `errno` `code` is lost for: the kind of end the number names,
/// stated here with it because the session core reads a host's numbers and no other; a number that
/// names no kind, as it is.
pub(crate) fn cause_of_errno(code: c_int) -> LostCause {
    match wz_session_core::link::kind_of_socket_error!(errno, code) {
        LinkCauseKind::Other => LostCause::OsError(code),
        kind => LostCause::Stated(LinkCause::new(kind, code)),
    }
}

/// Zephyr's family number of `at`: [`AF_INET`] or [`AF_INET6`] (Zephyr's own values, not a host's).
pub(crate) fn family_of(at: &SocketAddr) -> c_int {
    match at {
        SocketAddr::V4(_) => AF_INET,
        SocketAddr::V6(_) => AF_INET6,
    }
}

/// The interface index Zephyr's IPv6 options take for `interface`: its own index, or 0 (the
/// socket's own or the default interface) for the routing's choice. Zephyr's indices are 1 to 255;
/// one above, or an IPv4 address, names no IPv6 interface.
#[cfg(any(wz_net_ipv6, test))]
pub(crate) fn interface_index(interface: GroupInterface) -> Result<c_int, ZephyrNetError> {
    match interface {
        GroupInterface::Routing => Ok(0),
        GroupInterface::Index(index) if index <= 255 => Ok(index as c_int),
        _ => Err(ZephyrNetError::InterfaceFamily),
    }
}

/// A socket of `at`'s family and of `kind` and `proto`: its descriptor, or why the stack gave
/// none. A family the image's stack was built without is [`ZephyrNetError::NoFamily`], read off
/// `errno` by the board (`wz_net_socket_family_refused`); any other refusal keeps the call's value.
pub(crate) fn open_socket(
    at: &SocketAddr,
    kind: c_int,
    proto: c_int,
) -> Result<c_int, ZephyrNetError> {
    // SAFETY: plain FFI with value arguments.
    let fd = unsafe { socket(family_of(at), kind, proto) };
    if fd >= 0 {
        return Ok(fd);
    }
    // SAFETY: reads the calling thread's `errno`, set by the `socket` above.
    if unsafe { wz_net_socket_family_refused() } != 0 {
        Err(ZephyrNetError::NoFamily)
    } else {
        Err(ZephyrNetError::Socket(fd))
    }
}

/// A socket address as Zephyr's stack reads and writes it, of either family: a
/// [`SockaddrStorage`] holding a [`SockaddrIn`] or a [`SockaddrIn6`], and the length of the one it
/// holds. The one conversion between it and [`SocketAddr`], both ways, which every call that
/// passes or reads an address here and in `stream` goes through, so a socket opens and names the
/// family its locator's address is, as zenoh-pico's Zephyr links open the family their locator
/// resolved to (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @
/// `socket(endpoint._iptcp->ai_family`).
pub(crate) struct RawAddr {
    storage: SockaddrStorage,
    len: SockLen,
}

impl RawAddr {
    /// `at` in the stack's form, for a call that reads an address (`bind`, `connect`, `sendto`).
    /// An IPv6 scope above 255 has no form ([`ZephyrNetError::ScopeTooWide`]). The flow label has
    /// none either: Zephyr's IPv6 socket address carries no such field.
    pub(crate) fn of(at: SocketAddr) -> Result<Self, ZephyrNetError> {
        let mut raw = Self::empty();
        raw.set(at)?;
        Ok(raw)
    }

    /// Write `at` in the stack's form into this address, as [`RawAddr::of`] makes one. The send
    /// path writes into an address of its own frame: a `Result` holding a whole address, which
    /// `of` returns, is a second copy of it in the frame of every call on the image's deepest
    /// stack path, the engine's turn into the socket's send.
    pub(crate) fn set(&mut self, at: SocketAddr) -> Result<(), ZephyrNetError> {
        let target = (&mut self.storage as *mut SockaddrStorage).cast::<u8>();
        let len = match at {
            SocketAddr::V4(v4) => {
                let sin = SockaddrIn {
                    sin_family: AF_INET as u16,
                    sin_port: v4.port().to_be(),
                    sin_addr: u32::from_ne_bytes(v4.ip().octets()),
                };
                // SAFETY: the storage is as large as the largest address and 4-aligned, as a
                // `SockaddrIn` is, so writing one at its start is in bounds and aligned.
                unsafe { core::ptr::write(target.cast::<SockaddrIn>(), sin) };
                size_of::<SockaddrIn>()
            }
            SocketAddr::V6(v6) => {
                let scope = u8::try_from(v6.scope_id())
                    .map_err(|_| ZephyrNetError::ScopeTooWide(v6.scope_id()))?;
                let sin6 = SockaddrIn6 {
                    sin6_family: AF_INET6 as u16,
                    sin6_port: v6.port().to_be(),
                    sin6_addr: v6.ip().octets(),
                    sin6_scope_id: scope,
                };
                // SAFETY: as for the IPv4 form: the storage holds an IPv6 address and is aligned
                // for it.
                unsafe { core::ptr::write(target.cast::<SockaddrIn6>(), sin6) };
                size_of::<SockaddrIn6>()
            }
        };
        self.len = len as SockLen;
        Ok(())
    }

    /// Room for an address of either family, for a call that writes one (`recvfrom`,
    /// `getsockname`, `getpeername`, `accept`).
    pub(crate) fn empty() -> Self {
        Self {
            storage: SockaddrStorage::default(),
            len: size_of::<SockaddrStorage>() as SockLen,
        }
    }

    /// The address, for a call that reads it.
    pub(crate) fn as_ptr(&self) -> *const Sockaddr {
        (&self.storage as *const SockaddrStorage).cast()
    }

    /// The address, for a call that writes it.
    pub(crate) fn as_mut_ptr(&mut self) -> *mut Sockaddr {
        (&mut self.storage as *mut SockaddrStorage).cast()
    }

    /// The length a call reads.
    pub(crate) fn size(&self) -> SockLen {
        self.len
    }

    /// The length a call that writes the address reads as the room it has and sets to the length
    /// it wrote.
    pub(crate) fn size_mut(&mut self) -> &mut SockLen {
        &mut self.len
    }

    /// The address the stack wrote, or `None` for another family (no socket here has one) or a
    /// length short of the family's form.
    pub(crate) fn to_socket_addr(&self) -> Option<SocketAddr> {
        let source = (&self.storage as *const SockaddrStorage).cast::<u8>();
        match c_int::from(self.storage.ss_family) {
            AF_INET if self.len as usize >= size_of::<SockaddrIn>() => {
                // SAFETY: the stack wrote an `AF_INET` address, which is a `SockaddrIn`, at the
                // start of storage aligned for it.
                let sin = unsafe { core::ptr::read(source.cast::<SockaddrIn>()) };
                Some(SocketAddr::V4(SocketAddrV4::new(
                    Ipv4Addr::from(sin.sin_addr.to_ne_bytes()),
                    u16::from_be(sin.sin_port),
                )))
            }
            AF_INET6 if self.len as usize >= size_of::<SockaddrIn6>() => {
                // SAFETY: the stack wrote an `AF_INET6` address, which is a `SockaddrIn6`, at the
                // start of storage aligned for it.
                let sin6 = unsafe { core::ptr::read(source.cast::<SockaddrIn6>()) };
                Some(SocketAddr::V6(SocketAddrV6::new(
                    Ipv6Addr::from(sin6.sin6_addr),
                    u16::from_be(sin6.sin6_port),
                    0,
                    u32::from(sin6.sin6_scope_id),
                )))
            }
            _ => None,
        }
    }
}

/// The address a `getsockname` or `getpeername` of `fd` reports: the call's return value when it
/// fails, -1 when it names a family other than the two.
pub(crate) fn name_of(
    fd: c_int,
    call: unsafe extern "C" fn(c_int, *mut Sockaddr, *mut SockLen) -> c_int,
) -> Result<SocketAddr, c_int> {
    let mut name = RawAddr::empty();
    // SAFETY: `name`'s storage and length are live and writable, and the length is its size.
    let rc = unsafe { call(fd, name.as_mut_ptr(), name.size_mut()) };
    if rc != 0 {
        return Err(rc);
    }
    name.to_socket_addr().ok_or(-1)
}

/// One UDP socket on Zephyr's net stack, of the family of the address it is bound to, bound to an
/// explicit local address — the address the link's locator names, as zenoh-pico listens on
/// `udp/<ip>:<port>`. A bind on port 0 lets the stack choose, and
/// [`ZephyrUdpSocket::local`] then names the port it chose, never the 0. An IPv6 socket opens
/// only on an image built with `CONFIG_NET_IPV6`.
pub struct ZephyrUdpSocket {
    fd: c_int,
    local: SocketAddr,
    /// A blocking read of this socket gives up after [`SERVICE_WAIT_MS`] (`SO_RCVTIMEO` took), so
    /// [`Self::recv_waiting`] waits for a datagram and takes it in one call, as zenoh-pico's
    /// reads do. False on an image without the option: the wait is then `poll`'s.
    times_out: bool,
    /// The descriptor's close, shared with every wait made on it from another thread
    /// (`crate::fd`).
    _close: crate::fd::FdClose,
}

impl ZephyrUdpSocket {
    /// Open a UDP socket of `at`'s family and bind it to `at`; port 0 has the stack choose one,
    /// as a dialling link needs.
    pub fn bind(at: SocketAddr) -> Result<Self, ZephyrNetError> {
        let local = RawAddr::of(at)?;
        let fd = open_socket(&at, SOCK_DGRAM, IPPROTO_UDP)?;
        // Owned from here, so an early return closes it.
        // SAFETY: plain FFI with value arguments, on the descriptor just opened.
        let times_out = unsafe { wz_net_set_rcvtimeo_ms(fd, SERVICE_WAIT_MS) } == 0;
        let mut this = Self {
            fd,
            local: at,
            times_out,
            _close: crate::fd::FdClose::new(fd),
        };
        // SAFETY: `local` is a live socket address of the length passed.
        let rc = unsafe { bind(fd, local.as_ptr(), local.size()) };
        if rc != 0 {
            return Err(ZephyrNetError::Bind(rc));
        }
        if at.port() == 0 {
            // The locators the link reports and the source every reply comes
            // from name this port; keeping the 0 that was asked for would
            // render `udp/<ip>:0` for a link that has a real one.
            this.local.set_port(this.chosen_port()?);
        }
        Ok(this)
    }

    /// The port the stack bound this socket to.
    fn chosen_port(&self) -> Result<u16, ZephyrNetError> {
        match name_of(self.fd, getsockname)
            .map_err(ZephyrNetError::SockName)?
            .port()
        {
            0 => Err(ZephyrNetError::NoPortChosen),
            port => Ok(port),
        }
    }

    /// The address and port this socket is bound to.
    pub fn local(&self) -> SocketAddr {
        self.local
    }

    /// Join the multicast `group` on `interface`: an IPv4 group with IGMP
    /// (`IP_ADD_MEMBERSHIP`) on the interface that holds an address, an IPv6 one with MLD
    /// (`IPV6_ADD_MEMBERSHIP`) on the interface of an index, either on the socket's own or the
    /// default interface for [`GroupInterface::Routing`], as zenoh-pico's Zephyr link joins on the
    /// default interface (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_zephyr.c` @
    /// `net_if_ipv6_maddr_join(ifa, mcast);`). An IPv6 group joins only on an image whose stack
    /// has IPv6; on another it is [`ZephyrNetError::NoFamily`], with no call made.
    ///
    /// The membership belongs to the INTERFACE, not to this socket: Zephyr's
    /// handler calls `net_ipv4_igmp_join` (`net_ipv6_mld_join`) on the interface it resolves,
    /// so closing the socket does not leave the group (see [`Self::leave_group`], which
    /// [`ZephyrGroupTransport`] calls when it drops).
    pub fn join_group(
        &self,
        group: IpAddr,
        interface: GroupInterface,
    ) -> Result<(), ZephyrNetError> {
        self.membership(true, group, interface)
    }

    /// Leave a group [`Self::join_group`] joined, on the interface it was joined on.
    pub fn leave_group(
        &self,
        group: IpAddr,
        interface: GroupInterface,
    ) -> Result<(), ZephyrNetError> {
        self.membership(false, group, interface)
    }

    fn membership(
        &self,
        join: bool,
        group: IpAddr,
        interface: GroupInterface,
    ) -> Result<(), ZephyrNetError> {
        match (group, interface) {
            (IpAddr::V4(group), GroupInterface::Routing | GroupInterface::V4(_)) => {
                let address = match interface {
                    GroupInterface::V4(address) => address,
                    _ => Ipv4Addr::UNSPECIFIED,
                };
                let mreqn = IpMreqn {
                    imr_multiaddr: u32::from_ne_bytes(group.octets()),
                    imr_address: u32::from_ne_bytes(address.octets()),
                    imr_ifindex: 0,
                };
                let option = if join {
                    IP_ADD_MEMBERSHIP
                } else {
                    IP_DROP_MEMBERSHIP
                };
                self.set(IPPROTO_IP, option, &mreqn)
                    .map_err(ZephyrNetError::Membership)
            }
            (IpAddr::V6(group), GroupInterface::Routing | GroupInterface::Index(_)) => {
                self.membership_v6(join, group, interface)
            }
            _ => Err(ZephyrNetError::InterfaceFamily),
        }
    }

    /// The IPv6 half of [`Self::membership`], on an image whose stack has IPv6.
    #[cfg(wz_net_ipv6)]
    fn membership_v6(
        &self,
        join: bool,
        group: Ipv6Addr,
        interface: GroupInterface,
    ) -> Result<(), ZephyrNetError> {
        let mreq = Ipv6Mreq {
            ipv6mr_multiaddr: group.octets(),
            ipv6mr_ifindex: interface_index(interface)?,
        };
        let option = if join {
            IPV6_ADD_MEMBERSHIP
        } else {
            IPV6_DROP_MEMBERSHIP
        };
        self.set(IPPROTO_IPV6, option, &mreq)
            .map_err(ZephyrNetError::Membership)
    }

    /// The IPv6 half of [`Self::membership`] on an image whose stack has no IPv6: no group of
    /// that family is joined, and no symbol of it is referenced.
    #[cfg(not(wz_net_ipv6))]
    fn membership_v6(
        &self,
        _join: bool,
        _group: Ipv6Addr,
        _interface: GroupInterface,
    ) -> Result<(), ZephyrNetError> {
        Err(ZephyrNetError::NoFamily)
    }

    /// Send multicast datagrams out of `interface`: Zephyr has the interface option for IPv6
    /// alone (`IPV6_MULTICAST_IF`, an index); an IPv4 socket sends out of the interface its
    /// route picks, as [`GroupInterface::Routing`] does for either.
    pub fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), ZephyrNetError> {
        match (self.local, interface) {
            (_, GroupInterface::Routing) | (SocketAddr::V4(_), GroupInterface::V4(_)) => Ok(()),
            (SocketAddr::V6(_), GroupInterface::Index(_)) => self.multicast_if_v6(interface),
            _ => Err(ZephyrNetError::InterfaceFamily),
        }
    }

    #[cfg(wz_net_ipv6)]
    fn multicast_if_v6(&self, interface: GroupInterface) -> Result<(), ZephyrNetError> {
        let index = interface_index(interface)?;
        self.set(IPPROTO_IPV6, IPV6_MULTICAST_IF, &index)
            .map_err(ZephyrNetError::MulticastOption)
    }

    #[cfg(not(wz_net_ipv6))]
    fn multicast_if_v6(&self, _interface: GroupInterface) -> Result<(), ZephyrNetError> {
        Err(ZephyrNetError::NoFamily)
    }

    /// The hop limit of the multicast datagrams this socket sends, in the option of its family:
    /// `IP_MULTICAST_TTL` or `IPV6_MULTICAST_HOPS`, each an `int`.
    pub fn set_multicast_hops(&self, hops: u8) -> Result<(), ZephyrNetError> {
        let hops = c_int::from(hops);
        match self.local {
            SocketAddr::V4(_) => self
                .set(IPPROTO_IP, IP_MULTICAST_TTL, &hops)
                .map_err(ZephyrNetError::MulticastOption),
            SocketAddr::V6(_) => self.multicast_hops_v6(hops),
        }
    }

    #[cfg(wz_net_ipv6)]
    fn multicast_hops_v6(&self, hops: c_int) -> Result<(), ZephyrNetError> {
        self.set(IPPROTO_IPV6, IPV6_MULTICAST_HOPS, &hops)
            .map_err(ZephyrNetError::MulticastOption)
    }

    #[cfg(not(wz_net_ipv6))]
    fn multicast_hops_v6(&self, _hops: c_int) -> Result<(), ZephyrNetError> {
        Err(ZephyrNetError::NoFamily)
    }

    /// Set the socket option `name` of `level` to `value`, of exactly its size, which is the one
    /// length each option here accepts: the call's value when the stack refuses.
    fn set<T>(&self, level: c_int, name: c_int, value: &T) -> Result<(), c_int> {
        // SAFETY: `value` is a live `T` and the length passed is its size.
        let rc = unsafe {
            setsockopt(
                self.fd,
                level,
                name,
                (value as *const T).cast::<c_void>(),
                size_of::<T>() as SockLen,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(rc)
        }
    }

    /// Send one datagram to `to`. A short or refused send is an error:
    /// UDP either takes the whole datagram or none of it.
    ///
    /// The send waits for nothing, as each socket of the link's does: a stack with no buffer for the
    /// datagram refuses it (`ENOBUFS`), and how long it is offered again is its sender's to say
    /// ([`DatagramSocket::wait_to_send`]). Asked to wait, Zephyr tries for ten seconds unless its
    /// image says otherwise, and holds the thread for all of it (`CONFIG_NET_SOCKET_MAX_SEND_WAIT`).
    /// Asked not to, a stack without the fix of deploy/zephyr-patches/0004 still allocates the
    /// datagram's packet with a wait of its own, a second at most.
    pub fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ZephyrNetError> {
        let mut dest = RawAddr::empty();
        dest.set(to)?;
        // SAFETY: `bytes` and `dest` are live for the call, lengths match.
        let sent = unsafe {
            sendto(
                self.fd,
                bytes.as_ptr() as *const c_void,
                bytes.len(),
                MSG_DONTWAIT,
                dest.as_ptr(),
                dest.size(),
            )
        };
        if sent == bytes.len() as isize {
            Ok(())
        } else if sent < 0 {
            Err(ZephyrNetError::SendRefused(crate::calls::errno()))
        } else {
            Err(ZephyrNetError::Send(sent))
        }
    }

    /// Block until a datagram is queued or `timeout_ms` has passed, and return at once when one
    /// already is. The wait the drive loop makes in place of a sleep: the net stack's own threads
    /// get the CPU while this one waits, as they do in a sleep, but a datagram that arrives wakes
    /// the loop where a sleep would have held it for the rest of the tick. A failed `poll` is
    /// the same as a quiet socket here: the receive that follows reads and reports the error.
    pub fn wait_readable(&self, timeout_ms: c_int) {
        let mut pfd = PollFd {
            fd: self.fd,
            events: POLLIN,
            revents: 0,
        };
        // SAFETY: one live `pollfd`; the timeout bounds the wait. The receive that follows reads
        // whatever the wait found, and says itself when nothing is queued.
        let _ = unsafe { poll(&mut pfd, 1, timeout_ms) };
    }

    /// Whether `Self::recv_waiting` can wait: a blocking read of this socket gives up after
    /// `SERVICE_WAIT_MS`.
    pub fn times_out(&self) -> bool {
        self.times_out
    }

    /// Wait up to the socket's receive timeout for a datagram and take it into `buf` in the same
    /// call: `Ok(None)` when the timeout ran out, else what it took, told cut where it was longer
    /// than `buf` (`read_outcome`). One pass through the
    /// stack where [`Self::wait_readable`] and [`Self::try_recv`] make two, which is what
    /// zenoh-pico's read does. Only for a socket whose [`Self::times_out`] is true: without the
    /// timeout the read would block for ever.
    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, ZephyrNetError> {
        debug_assert!(
            self.times_out,
            "a read without a timeout would block for ever"
        );
        let mut src = RawAddr::empty();
        // SAFETY: `buf` and `src` are live and writable for the lengths given.
        let got = unsafe {
            recvfrom(
                self.fd,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                MSG_TRUNC,
                src.as_mut_ptr(),
                src.size_mut(),
            )
        };
        // SAFETY: reads the calling thread's `errno`, set by the `recvfrom` above when it failed.
        let quiet = got < 0 && unsafe { wz_net_recv_timed_out() } != 0;
        read_outcome(got, quiet, &src, buf.len())
    }

    /// Take one queued datagram into `buf` without blocking: `Ok(None)` when
    /// nothing is queued, else what it took, told cut where it was longer than `buf`.
    ///
    /// One pass through the stack: `recvfrom` asked not to wait (`MSG_DONTWAIT`), its "nothing
    /// queued" told apart from a failure by `errno`, which the board reads
    /// (`wz_net_recv_timed_out`). A `poll` of no time before it made every datagram cross the
    /// socket layer twice, where zenoh-pico's read crosses it once.
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, ZephyrNetError> {
        let mut src = RawAddr::empty();
        // SAFETY: `buf` and `src` are live and writable for the lengths given.
        let got = unsafe {
            recvfrom(
                self.fd,
                buf.as_mut_ptr() as *mut c_void,
                buf.len(),
                MSG_DONTWAIT | MSG_TRUNC,
                src.as_mut_ptr(),
                src.size_mut(),
            )
        };
        // SAFETY: reads the calling thread's `errno`, set by the `recvfrom` above when it failed.
        let quiet = got < 0 && unsafe { wz_net_recv_timed_out() } != 0;
        read_outcome(got, quiet, &src, buf.len())
    }
}

/// What a `recvfrom` asked with `MSG_TRUNC` that returned `got` took into a buffer of `room`
/// bytes and into `src`: nothing for a -1 that found nothing queued (`quiet`: `EAGAIN`, a timeout
/// that ran out or a read asked not to wait), a failed receive for any other -1, else the datagram
/// and its source. Asked so, Zephyr's `recvfrom` answers a datagram's whole length even where it
/// wrote only `room` bytes of it (`subsys/net/lib/sockets/sockets_inet.c`, `zsock_recv_dgram`:
/// `return (flags & ZSOCK_MSG_TRUNC) ? recv_len : read_len;`), so a longer one is told cut to the
/// buffer by the one call that took it.
fn read_outcome(
    got: isize,
    quiet: bool,
    src: &RawAddr,
    room: usize,
) -> Result<Option<Received>, ZephyrNetError> {
    let Ok(whole) = usize::try_from(got) else {
        return if quiet {
            Ok(None)
        } else {
            Err(ZephyrNetError::Recv(got))
        };
    };
    let from = src.to_socket_addr().ok_or(ZephyrNetError::Recv(-1))?;
    Ok(Some(Received::copied(whole, room, from)))
}

/// Zephyr's numbers for the rows of the one table of refused datagram sends.
const LOSS_ROWS: LossRows<c_int, 3, 4> = socket_rows(
    zephyr_sys::errno::EMSGSIZE,
    zephyr_sys::errno::EAGAIN,
    zephyr_sys::errno::ENOBUFS,
    [
        zephyr_sys::errno::EBADF,
        zephyr_sys::errno::ENOTSOCK,
        zephyr_sys::errno::EPIPE,
        zephyr_sys::errno::ENODEV,
    ],
);

/// The session's link driver reaches this socket through the shared seam. Each method is the
/// inherent one of the same name (an inherent method wins over a trait method of the same name,
/// so none of these calls itself).
impl DatagramSocket for ZephyrUdpSocket {
    type Error = ZephyrNetError;
    type Carried = wz_runtime_coop::erased_socket::Present;

    type Net = ();

    // zenoh-pico's Zephyr open of a unicast UDP link reads no interface of its endpoint
    // (`vendor/zenoh-pico/src/link/transport/udp/udp_zephyr.c` @ `_ZP_UNUSED(iface);`), so a
    // dial that names one binds as any other.
    const PASSES_OVER_INTERFACE: bool = true;

    fn bind(_net: &(), at: SocketAddr) -> Result<Self, ZephyrNetError> {
        ZephyrUdpSocket::bind(at)
    }

    fn local(&self) -> SocketAddr {
        ZephyrUdpSocket::local(self)
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), ZephyrNetError> {
        ZephyrUdpSocket::send_to(self, to, bytes)
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        ZephyrUdpSocket::wait_readable(self, timeout_ms);
    }

    // Zephyr says to no one that a buffer came free: its `poll` answers every datagram socket
    // writable at once (`subsys/net/lib/sockets/sockets_inet.c`, `zsock_poll_prepare_ctx`), and its
    // own waiting send sleeps between two tries (`send_check_and_wait`). So a wait holds the thread
    // for one tick of the loop's, after which the send that follows says whether there is one, and
    // an ask that may not wait is answered as `poll` answers it.
    fn wait_to_send(&self, timeout_us: u64) -> (bool, u64) {
        const TICK_US: u32 = SERVICE_WAIT_MS.unsigned_abs() * 1_000;
        match u32::try_from(timeout_us).unwrap_or(TICK_US).min(TICK_US) {
            0 => (true, 0),
            us => (true, u64::from(hold_us(us))),
        }
    }

    fn times_out(&self) -> bool {
        ZephyrUdpSocket::times_out(self)
    }

    const CAN_SET_RECEIVE_TIMEOUT: bool = true;

    // The image's Kconfig (`CONFIG_NET_IPV6`, read by build.rs): without it Zephyr refuses an
    // IPv6 socket, so what reads an endpoint for this stack reads IPv4 alone.
    const IPV6: bool = cfg!(wz_net_ipv6);

    /// Re-arm `SO_RCVTIMEO` through the board hook that armed it when the socket was opened. A
    /// socket whose first arming was refused takes none, because a read of it blocks for ever
    /// when the timeout is not there to end it.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        // SAFETY: plain FFI with value arguments, on the descriptor this socket owns.
        self.times_out && unsafe { wz_net_set_rcvtimeo_ms(self.fd, ms) } == 0
    }

    fn recv_waiting_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ZephyrNetError> {
        ZephyrUdpSocket::recv_waiting(self, buf)
    }

    fn try_recv_by(
        &self,
        _right: wz_runtime_coop::read_right::ReadRight<'_>,
        buf: &mut [u8],
    ) -> Result<Option<Received>, ZephyrNetError> {
        ZephyrUdpSocket::try_recv(self, buf)
    }

    fn lost_datagram(error: &ZephyrNetError) -> Option<DatagramLoss> {
        match *error {
            ZephyrNetError::SendRefused(code) => LOSS_ROWS.lost(code),
            // Sent short, which says nothing of the next.
            ZephyrNetError::Send(_) => Some(DatagramLoss::Refused),
            _ => None,
        }
    }

    /// A family the image's stack was built without, read off `errno` by the board when `socket`
    /// refused (`open_socket`), and an address the stack cannot name, stay refused: no retry
    /// opens either.
    fn refuses_address(error: &ZephyrNetError) -> bool {
        matches!(
            error,
            ZephyrNetError::NoFamily | ZephyrNetError::ScopeTooWide(_)
        )
    }

    // Zephyr's `poll` is a call any thread may make on a descriptor, so the owner of a session
    // waits for this socket outside its lock (the pico C ABI's read task) and the link never waits
    // in its own loop.
    wz_runtime_coop::with_heap_link_seams! {
        type Waits = crate::fd::ZephyrWaits;

        fn input_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            self._close.wait_on()
        }

    }

    fn lost_cause_of(error: &ZephyrNetError) -> Option<wz_session_core::link::LostCause> {
        match *error {
            ZephyrNetError::SendRefused(code) if LOSS_ROWS.lost(code).is_none() => {
                Some(cause_of_errno(code))
            }
            _ => None,
        }
    }

    fn local_toward(&self, _: core::net::SocketAddr) -> core::net::SocketAddr {
        DatagramSocket::local(self)
    }

    fn interfaces_of(&self, _: core::net::IpAddr, _: &mut dyn FnMut(&str)) -> bool {
        false
    }
}

/// Zephyr's datagram sockets as a stack of the slot profile's session host: the slot profile's one
/// stack (`wz_runtime_coop::ip_stack::IpStack`) at this socket and with no stream dial, made with
/// `ZephyrStack::new(local, rx, tx, NoDial)`, each link the one link body in the session's slot,
/// its receive buffer as long as the batch the session advertises and its frame buffer as long as
/// the largest frame it carries, each lent by a table the image declares. The drive loop pumps a
/// link through the link itself, because the kernel's threads run the net stack and there is no
/// input path of its own for the loop to advance. The sockets are the kernel's file descriptors,
/// counted by `CONFIG_ZVFS_OPEN_MAX`, so no pool of them is declared here.
#[cfg(feature = "session-slot")]
pub type ZephyrStack =
    wz_runtime_coop::ip_stack::IpStack<ZephyrUdpSocket, wz_runtime_coop::stream_link::NoDial>;

/// A multicast group session's I/O over Zephyr's own sockets: the
/// [`GroupTransport`] the shared group drive loop (`wz-session-mcu`'s
/// `group_drive`) runs on, the Zephyr counterpart of lwIP's.
///
/// One UDP socket bound to the wildcard address on the group's port, joined to
/// the group on the interface that holds `interface`, sending to the same
/// `(group, port)`: the shape of the lwIP group socket, so a peer sees the same
/// source port from either. The receive buffer is an array of `RX` bytes inside
/// the value, so a datagram costs no heap; size it to the batch the group
/// advertises. A datagram longer than `RX` is truncated by the stack, which the
/// loop reads as a bad frame.
///
/// UNVERIFIED ON A BOARD. Written against the Zephyr tree's own definitions
/// (the option numbers, the 12-byte payload and the interface-owned membership
/// are read from `include/zephyr/net/socket.h`, `net_ip.h` and
/// `subsys/net/lib/sockets/sockets_inet.c`), and it compiles for the target; it
/// has not run against a real IGMP exchange, which needs a board and a switch
/// that forwards the group. The firmware turns on `CONFIG_NET_IPV4_IGMP`, and for an IPv6
/// group `CONFIG_NET_IPV6` with its MLD (`CONFIG_NET_IPV6_MLD`, Zephyr's default with IPv6).
pub struct ZephyrGroupTransport<const RX: usize> {
    /// `None` once the session has released its link.
    socket: Option<ZephyrUdpSocket>,
    /// The group, IPv4 (IGMP) or IPv6 (MLD), and its port.
    group: SocketAddr,
    interface: GroupInterface,
    rx: [u8; RX],
    rx_error: Option<ZephyrNetError>,
    /// How many datagrams the socket cut to `rx`, which the group reads none of.
    cut: u32,
}

impl<const RX: usize> ZephyrGroupTransport<RX> {
    /// Bind the wildcard address of the group's family on the group's port, join `group` on
    /// `interface` (for IPv4 the board's own address, see `board_ipv4`; for IPv6 an index, or
    /// the routing's choice, which is the default interface), and send to it with the hop limit
    /// `hops` when one is stated; `None` leaves the stack's own, as zenoh sets the TTL only when
    /// its endpoint states `ttl` (the same rule as `wz_runtime_posix::group`). An interface named
    /// in the other family is [`ZephyrNetError::InterfaceFamily`], before a socket is opened, and
    /// an IPv6 group on an image without IPv6 [`ZephyrNetError::NoFamily`], from the bind.
    pub fn join(
        group: SocketAddr,
        interface: GroupInterface,
        hops: Option<u8>,
    ) -> Result<Self, ZephyrNetError> {
        if !interface.names_for(&group) {
            return Err(ZephyrNetError::InterfaceFamily);
        }
        // An IPv6 group on an image without IPv6 meets `NoFamily` at the bind, before any join.
        let wildcard = SocketAddr::new(
            wz_runtime_coop::udp_link::unspecified_like(group.ip()),
            group.port(),
        );
        let socket = ZephyrUdpSocket::bind(wildcard)?;
        socket.join_group(group.ip(), interface)?;
        // Joined: from here a failure leaves the group before the socket closes.
        let transport = Self {
            socket: Some(socket),
            group,
            interface,
            rx: [0; RX],
            rx_error: None,
            cut: 0,
        };
        if let Some(socket) = &transport.socket {
            socket.set_multicast_interface(interface)?;
            if let Some(hops) = hops {
                socket.set_multicast_hops(hops)?;
            }
        }
        Ok(transport)
    }

    /// The most recent receive failure, if the socket has failed: the seam the
    /// loop reads returns a datagram or nothing, and a failed socket must not
    /// read as a quiet group.
    pub fn rx_error(&self) -> Option<ZephyrNetError> {
        self.rx_error
    }

    /// How many datagrams were longer than the receive array, which the socket cut to it and the
    /// group read none of.
    pub fn cut(&self) -> u32 {
        self.cut
    }

    /// Leave the group and close the socket. The membership is the
    /// interface's, not the socket's: closing the socket alone would leave the
    /// interface in the group, and a re-join after a lost link would join a
    /// second time. Best-effort: a failed leave leaves nothing to do.
    fn leave(&mut self) {
        if let Some(socket) = self.socket.take() {
            let _ = socket.leave_group(self.group.ip(), self.interface);
        }
    }
}

impl<const RX: usize> GroupTransport for ZephyrGroupTransport<RX> {
    fn open(&mut self) -> bool {
        self.socket.is_some()
    }

    fn close(&mut self) {
        self.leave();
    }

    fn service(&self) {
        // Zephyr's net stack runs its own threads: all this thread owes it is
        // the CPU, as for the unicast link, and it gives it the same way. A transport that has
        // left its group holds no socket to wait on and yields one tick instead.
        match &self.socket {
            Some(socket) => socket.wait_readable(SERVICE_WAIT_MS),
            // SAFETY: the board's `k_msleep` seam; blocks this thread one tick.
            None => unsafe { wz_yield_ms(1) },
        }
    }

    /// The interface has a carrier while it holds an address: the board's
    /// answer is 0 for a link that is down or has no lease, which is the
    /// condition the loop must read as a lost link. Zephyr reports an interface
    /// going down through events this thread does not wait on, and the address
    /// hook is the one read the profile already has: the one of the group's family.
    ///
    /// A group whose socket is gone, closed or refused for good, has none.
    fn carrier_up(&self) -> bool {
        if self.socket.is_none() {
            return false;
        }
        // `join` makes no group of a family the image's stack has not: its bind is refused.
        match self.group {
            #[cfg(wz_net_ipv4)]
            SocketAddr::V4(_) => board_ipv4().is_some(),
            #[cfg(not(wz_net_ipv4))]
            SocketAddr::V4(_) => false,
            #[cfg(wz_net_ipv6)]
            SocketAddr::V6(_) => board_ipv6().is_some(),
            #[cfg(not(wz_net_ipv6))]
            SocketAddr::V6(_) => false,
        }
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        // Best-effort, as the trait says: multicast UDP has no acknowledgement
        // and the next cadence retries.
        let _ = self.try_send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        let Some(socket) = &self.socket else {
            return GroupSend::Failed;
        };
        let Err(error) = socket.send_to(self.group, datagram) else {
            return GroupSend::Sent;
        };
        let made = GroupSend::from(ZephyrUdpSocket::lost_datagram(&error));
        // A socket that sends no more is the group's no longer, and its carrier goes with it.
        if made == GroupSend::Lost {
            self.leave();
        }
        made
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let Some(socket) = &self.socket else {
            return false;
        };
        let group = joined_group(self.group, socket.local());
        loop {
            match socket.try_recv(&mut self.rx) {
                Ok(Some(got)) if got.cut => self.cut = self.cut.saturating_add(1),
                // The board's address is asked only of a datagram from the group's port, the one
                // this member's own come from.
                Ok(Some(got))
                    if got.from.port() == group.port()
                        && own_source(board_address(&group), group)
                            .is_some_and(|own| sent_by_own(own, got.from)) => {}
                Ok(Some(got)) => {
                    f(&self.rx[..got.len], got.from);
                    return true;
                }
                Ok(None) => return false,
                Err(e) => {
                    self.rx_error = Some(e);
                    return false;
                }
            }
        }
    }

    // The group on the port its socket was bound to, while the group holds the socket.
    fn group_addr(&self) -> Option<SocketAddr> {
        let socket = self.socket.as_ref()?;
        Some(joined_group(self.group, socket.local()))
    }

    // The one socket is bound to the wildcard address, so what a datagram carries as its source is
    // the board's address of the group's family on that socket's port (`own_source`).
    fn source_addr(&self) -> Option<SocketAddr> {
        own_source(board_address(&self.group), self.group_addr()?)
    }
}

/// The board's address of `group`'s family now, `None` while it has none or its stack lacks the
/// family.
fn board_address(group: &SocketAddr) -> Option<IpAddr> {
    match group {
        #[cfg(wz_net_ipv4)]
        SocketAddr::V4(_) => board_ipv4().map(|octets| IpAddr::V4(Ipv4Addr::from(octets))),
        #[cfg(not(wz_net_ipv4))]
        SocketAddr::V4(_) => None,
        #[cfg(wz_net_ipv6)]
        SocketAddr::V6(_) => board_ipv6().map(IpAddr::V6),
        #[cfg(not(wz_net_ipv6))]
        SocketAddr::V6(_) => None,
    }
}

/// `group` as a socket bound at `bound` joined it: on the port the socket was given, which a group
/// named on port 0 learns only from the bind.
/// An IPv6 group keeps its scope, the interface it was named on.
fn joined_group(mut group: SocketAddr, bound: SocketAddr) -> SocketAddr {
    group.set_port(bound.port());
    group
}

/// The source every datagram this member sends to `group` carries: its one socket is bound to the
/// group's port, and a datagram leaves from the board's address `board` of the group's family.
/// What comes back from there is its own, which the receive drops as upstream's link drops what
/// its send socket sent.
fn own_source(board: Option<IpAddr>, group: SocketAddr) -> Option<SocketAddr> {
    board
        .filter(|ip| ip.is_ipv4() == group.is_ipv4())
        .map(|ip| SocketAddr::new(ip, group.port()))
}

impl<const RX: usize> Drop for ZephyrGroupTransport<RX> {
    fn drop(&mut self) {
        // A transport dropped while its session still held it leaves too.
        self.leave();
    }
}

// The conversion between an address and Zephyr's form is arithmetic on structs this crate
// declares, so it is witnessed on the host; the socket calls it feeds are witnessed on target.
#[cfg(test)]
mod tests {
    use super::*;

    use crate::calls::in_memory::{break_stream, holds, make_room, stream};

    /// The board's address hook, which the carrier of a group is read by: an interface that is up.
    #[no_mangle]
    extern "C" fn wzApplicationGetIpv4Address(out: *mut u8) -> i32 {
        // SAFETY: the caller's pointer is to four live, writable octets.
        unsafe { out.cast::<[u8; 4]>().write([192, 0, 2, 1]) };
        1
    }

    /// A datagram socket of the stack in memory with buffers for `room` bytes, which it closes.
    fn bound(room: usize) -> ZephyrUdpSocket {
        let fd = stream(room, false);
        ZephyrUdpSocket {
            fd,
            local: SocketAddr::from(([192, 0, 2, 1], 7446)),
            times_out: true,
            _close: crate::fd::FdClose::new(fd),
        }
    }

    /// A datagram the stack has no buffer for is refused at once, as one with no room for it now,
    /// and the next leaves once the stack has one: the wait for that is the link's, bounded by what
    /// its sender may wait, and never the stack's own, which lasts seconds
    /// (`CONFIG_NET_SOCKET_MAX_SEND_WAIT`). Turned red by a send that lets the stack wait
    /// (`ZephyrUdpSocket::send_to`), which the stack in memory refuses.
    #[test]
    fn a_datagram_the_stack_has_no_buffer_for_is_refused_at_once() {
        let socket = bound(8);
        let peer = SocketAddr::from(([192, 0, 2, 2], 7447));
        assert_eq!(socket.send_to(peer, b"first"), Ok(()));
        let refused = socket.send_to(peer, b"second").expect_err("no buffer");
        assert_eq!(refused, ZephyrNetError::SendRefused(errno::ENOBUFS));
        assert_eq!(
            ZephyrUdpSocket::lost_datagram(&refused),
            Some(DatagramLoss::NoRoom)
        );
        make_room(socket.fd, 100);
        assert_eq!(socket.send_to(peer, b"second"), Ok(()));
    }

    /// A wait for a buffer is one tick of the loop's, counted as long as the kernel held it, so a
    /// sender spends its own wait by the kernel's clock whatever the kernel's tick, and it is asked
    /// for no more than the sender has left; an ask that may not wait holds nothing. Turned red by
    /// the provided answer (`DatagramSocket::wait_to_send`), which has a link offer its datagram
    /// again at once for as long as its sender may wait, or by a hold counted as what it was asked.
    #[test]
    fn a_wait_for_a_buffer_is_a_tick_counted_as_the_kernel_held_it() {
        let socket = bound(0);
        assert_eq!(socket.wait_to_send(5_000_000), (true, 10_000));
        assert_eq!(socket.wait_to_send(u64::MAX), (true, 10_000));
        assert_eq!(socket.wait_to_send(400), (true, 10_000));
        assert_eq!(holds(), [1_000, 1_000, 400]);
        assert_eq!(socket.wait_to_send(0), (true, 0));
        assert_eq!(holds(), [0_u32; 0]);
    }

    /// A group tells its sender what the socket made of each datagram: taken, refused for want of a
    /// buffer and left to be offered again, or refused for good, which ends the group's link: its
    /// carrier is down and it sends nothing more. Turned red by the provided form, which answers
    /// that every datagram left (`GroupTransport::try_send_to_group`), or a link that outlives its
    /// socket.
    #[test]
    fn a_group_says_what_its_socket_made_of_each_datagram() {
        let socket = bound(8);
        let fd = socket.fd;
        let mut group = ZephyrGroupTransport::<64> {
            socket: Some(socket),
            group: SocketAddr::from(([224, 0, 0, 224], 7446)),
            interface: GroupInterface::Routing,
            rx: [0; 64],
            rx_error: None,
            cut: 0,
        };
        assert_eq!(group.try_send_to_group(b"first"), GroupSend::Sent);
        assert_eq!(group.try_send_to_group(b"second"), GroupSend::Full);
        make_room(fd, 100);
        assert_eq!(group.try_send_to_group(b"second"), GroupSend::Sent);
        break_stream(fd, errno::ENETDOWN);
        assert_eq!(group.try_send_to_group(b"third"), GroupSend::Failed);
        assert!(group.carrier_up(), "the interface may come back");
        break_stream(fd, errno::ENODEV);
        assert_eq!(group.try_send_to_group(b"fourth"), GroupSend::Lost);
        assert!(!group.open());
        assert!(!group.carrier_up());
        assert_eq!(group.try_send_to_group(b"fifth"), GroupSend::Failed);
    }

    /// A dial over Zephyr's sockets passes over the NIC its endpoint names and binds as one that
    /// names none, as zenoh-pico's Zephyr open does. Turned red (no build) by the constant set
    /// otherwise on this platform's socket.
    #[test]
    fn a_dial_passes_over_the_nic_its_endpoint_names() {
        const { assert!(<ZephyrUdpSocket as DatagramSocket>::PASSES_OVER_INTERFACE) };
    }

    /// A member's own source is the board's address of the group's family on the group's port;
    /// a board with none, or with one of the other family only, names none. A member of another
    /// board on the same port is not this one.
    #[test]
    fn a_members_own_source_is_the_boards_address_on_the_groups_port() {
        let group = SocketAddr::from((Ipv4Addr::new(224, 0, 0, 224), 7446));
        let board = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 5));
        let own = own_source(Some(board), group).expect("a source");
        assert_eq!(own, SocketAddr::new(board, 7446));
        assert!(sent_by_own(own, SocketAddr::new(board, 7446)));
        assert!(!sent_by_own(
            own,
            SocketAddr::from((Ipv4Addr::new(192, 0, 2, 6), 7446))
        ));
        assert_eq!(own_source(None, group), None);
        assert_eq!(
            own_source(Some(IpAddr::V6(Ipv6Addr::LOCALHOST)), group),
            None
        );
    }

    /// A group named on port 0 is joined on the port its wildcard socket was given, and so is
    /// the source its member's datagrams carry; a group named on its port keeps it, and an IPv6
    /// group its scope. The CONTROL
    /// is the group named on its port. Turned red by a group read as named (`joined_group`),
    /// which labels the group and its source on port 0.
    #[test]
    fn a_group_named_on_port_0_is_joined_on_the_port_its_socket_was_given() {
        let named = SocketAddr::from((Ipv4Addr::new(224, 0, 0, 224), 0));
        let bound = SocketAddr::from((Ipv4Addr::UNSPECIFIED, 40_123));
        let joined = joined_group(named, bound);
        assert_eq!(
            joined,
            SocketAddr::from((Ipv4Addr::new(224, 0, 0, 224), 40_123))
        );
        let board = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 5));
        assert_eq!(
            own_source(Some(board), joined),
            Some(SocketAddr::new(board, 40_123))
        );
        let on_port = SocketAddr::from((Ipv4Addr::new(224, 0, 0, 224), 7446));
        assert_eq!(
            joined_group(on_port, SocketAddr::from((Ipv4Addr::UNSPECIFIED, 7446))),
            on_port,
            "CONTROL: named on its port"
        );
        // An IPv6 group named on an interface's scope keeps it; the source is the board's IPv6
        // address on the bound port, and an IPv4 board address names none.
        let scoped = SocketAddr::V6(core::net::SocketAddrV6::new(
            Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1),
            0,
            0,
            2,
        ));
        let bound_v6 = SocketAddr::from((Ipv6Addr::UNSPECIFIED, 40_124));
        let joined_v6 = joined_group(scoped, bound_v6);
        assert_eq!(
            joined_v6,
            SocketAddr::V6(core::net::SocketAddrV6::new(
                Ipv6Addr::new(0xff02, 0, 0, 0, 0, 0, 0, 1),
                40_124,
                0,
                2,
            ))
        );
        let board_v6 = IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 5));
        assert_eq!(
            own_source(Some(board_v6), joined_v6),
            Some(SocketAddr::new(board_v6, 40_124))
        );
        assert_eq!(own_source(Some(board), joined_v6), None);
    }

    /// Whether a stack of `S` opens IPv6 sockets, through a function so that the assertion is on
    /// its answer and not on a constant.
    fn opens_ipv6<S: DatagramSocket>() -> bool {
        S::IPV6
    }

    /// The socket opens IPv6 addresses exactly when the image's stack has IPv6: a host build names
    /// no family to build.rs and is an IPv4 image, and one that names `WZ_NET_IPV6=1` is not.
    #[test]
    fn the_socket_opens_ipv6_only_on_an_image_whose_stack_has_it() {
        assert_eq!(opens_ipv6::<ZephyrUdpSocket>(), cfg!(wz_net_ipv6));
    }

    /// A datagram `sendto` refused is lost alone, one too long and one the stack had no buffer for
    /// told apart, each read in Zephyr's own `errno` numbers, and so is one sent short; the codes of
    /// a socket that sends no more end the link, for the code. Turned red by rows in a host's
    /// numbers, a refusal not read through them, or a code that names no ended socket read as the
    /// socket's end.
    #[test]
    fn a_refused_send_loses_the_datagram_alone_unless_zephyrs_code_names_an_ended_socket() {
        let lost = |code| ZephyrUdpSocket::lost_datagram(&ZephyrNetError::SendRefused(code));
        assert_eq!(lost(122), Some(DatagramLoss::Oversize));
        assert_eq!(lost(11), Some(DatagramLoss::NoRoom));
        assert_eq!(lost(105), Some(DatagramLoss::NoRoom));
        // EPERM, ENETUNREACH, ENETDOWN, EHOSTUNREACH, and Linux's EMSGSIZE, which is not Zephyr's.
        for code in [1, 114, 115, 118, 90] {
            assert_eq!(lost(code), Some(DatagramLoss::Refused), "{code}");
        }
        assert_eq!(
            ZephyrUdpSocket::lost_datagram(&ZephyrNetError::Send(3)),
            Some(DatagramLoss::Refused),
            "a short send"
        );
        let cause = |code| ZephyrUdpSocket::lost_cause_of(&ZephyrNetError::SendRefused(code));
        assert_eq!(cause(1), None);
        // EBADF, ENODEV, ENOTSOCK.
        for code in [9, 19, 108] {
            assert_eq!(lost(code), None, "{code}: the socket has ended");
            assert_eq!(cause(code), Some(LostCause::OsError(code)));
        }
        let shut = LostCause::Stated(LinkCause::new(LinkCauseKind::Reset, 32));
        assert_eq!(lost(32), None, "EPIPE: the socket has ended");
        assert_eq!(cause(32), Some(shut));
    }

    /// An address goes into Zephyr's form and comes back as it was, on either family: Zephyr's
    /// own family numbers, the port in network order, the scope of a link-local end in its one
    /// byte, and the length of the form the family is.
    #[test]
    fn an_address_round_trips_through_zephyrs_form_on_either_family() {
        let scoped = SocketAddr::V6(SocketAddrV6::new(
            Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1),
            7446,
            0,
            2,
        ));
        for (at, family, size) in [
            (SocketAddr::from(([10, 0, 0, 2], 7447)), 1, 8),
            (SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)), 2, 24),
            (scoped, 2, 24),
        ] {
            let raw = RawAddr::of(at).expect("an address Zephyr can name");
            assert_eq!(family_of(&at), family);
            assert_eq!(c_int::from(raw.storage.ss_family), family);
            assert_eq!(raw.size(), size);
            assert_eq!(raw.to_socket_addr(), Some(at));
        }
        let raw = RawAddr::of(SocketAddr::from(([10, 0, 0, 2], 0x1f90))).expect("IPv4");
        // SAFETY: the storage holds the `SockaddrIn` just written, aligned for it.
        let sin = unsafe { core::ptr::read(raw.as_ptr().cast::<SockaddrIn>()) };
        assert_eq!(sin.sin_port, 0x1f90u16.to_be(), "the port in network order");
        assert_eq!(sin.sin_addr.to_ne_bytes(), [10, 0, 0, 2]);
    }

    /// An IPv6 option is given the index Zephyr takes: 0 for the routing's choice, the index for
    /// one of 1 to 255; an index past Zephyr's and an IPv4 address name no IPv6 interface.
    #[test]
    fn an_ipv6_interface_is_the_index_zephyr_takes() {
        assert_eq!(interface_index(GroupInterface::Routing), Ok(0));
        assert_eq!(interface_index(GroupInterface::Index(1)), Ok(1));
        assert_eq!(interface_index(GroupInterface::Index(255)), Ok(255));
        assert_eq!(
            interface_index(GroupInterface::Index(256)),
            Err(ZephyrNetError::InterfaceFamily)
        );
        assert_eq!(
            interface_index(GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            Err(ZephyrNetError::InterfaceFamily)
        );
    }

    /// A family the image lacks and an address it cannot name are the refusals no retry mends;
    /// a socket the stack had none of now is not.
    #[test]
    fn a_missing_family_is_refused_for_good_and_a_full_table_is_not() {
        assert!(ZephyrUdpSocket::refuses_address(&ZephyrNetError::NoFamily));
        assert!(ZephyrUdpSocket::refuses_address(
            &ZephyrNetError::ScopeTooWide(300)
        ));
        assert!(!ZephyrUdpSocket::refuses_address(&ZephyrNetError::Socket(
            -1
        )));
        assert!(!ZephyrUdpSocket::refuses_address(&ZephyrNetError::Bind(-1)));
    }

    /// What Zephyr's form cannot carry is refused or left behind, never sent wrong: a scope above
    /// its one byte is refused, a flow label is dropped, and a family other than the two names no
    /// end.
    #[test]
    fn what_zephyrs_form_cannot_carry_is_refused_or_left_behind() {
        let wide = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 7447, 0, 256));
        assert!(matches!(
            RawAddr::of(wide),
            Err(ZephyrNetError::ScopeTooWide(256))
        ));
        let labelled = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::LOCALHOST, 7447, 0x1234, 0));
        assert_eq!(
            RawAddr::of(labelled).expect("an address").to_socket_addr(),
            Some(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447)))
        );
        assert_eq!(RawAddr::empty().to_socket_addr(), None);
        let mut short = RawAddr::of(SocketAddr::from((Ipv6Addr::LOCALHOST, 7447))).expect("IPv6");
        *short.size_mut() = 8;
        assert_eq!(
            short.to_socket_addr(),
            None,
            "a length short of the family's form names no end"
        );
    }

    /// A receive that found nothing queued is nothing, any other failed receive is a failure, and
    /// one that took a datagram is its length and the source the stack wrote: the one reading of a
    /// `recvfrom` that waits and of one asked not to.
    ///
    /// A datagram longer than the buffer, whose whole length the stack answers when asked with
    /// `MSG_TRUNC`, is the buffer's length and told cut; one exactly as long is whole. Turned red by
    /// a reading that takes the answered length for the bytes written, or leaves the cut out.
    #[test]
    fn a_datagram_answered_longer_than_the_buffer_is_told_cut_to_it() {
        let from = SocketAddr::from(([10, 0, 2, 2], 7447));
        let src = RawAddr::of(from).expect("an address Zephyr can name");
        assert_eq!(
            read_outcome(9, false, &src, 8),
            Ok(Some(Received::cut_to(8, from)))
        );
        assert_eq!(
            read_outcome(65_487, false, &src, 1500),
            Ok(Some(Received::cut_to(1500, from)))
        );
        assert_eq!(
            read_outcome(8, false, &src, 8),
            Ok(Some(Received::whole(8, from)))
        );
    }

    /// A receive that found nothing queued is nothing, any other failed receive is a failure, and
    /// one that took a datagram is its length and the source the stack wrote: the one reading of a
    /// `recvfrom` that waits and of one asked not to.
    #[test]
    fn a_quiet_receive_is_nothing_and_any_other_failed_one_is_a_failure() {
        let from = SocketAddr::from(([10, 0, 2, 2], 7447));
        let src = RawAddr::of(from).expect("an address Zephyr can name");
        assert_eq!(read_outcome(-1, true, &src, 8), Ok(None));
        assert_eq!(
            read_outcome(-1, false, &src, 8),
            Err(ZephyrNetError::Recv(-1))
        );
        assert_eq!(
            read_outcome(8, false, &src, 8),
            Ok(Some(Received::whole(8, from)))
        );
        assert_eq!(
            read_outcome(0, false, &src, 8),
            Ok(Some(Received::whole(0, from)))
        );
        assert_eq!(
            read_outcome(8, false, &RawAddr::empty(), 8),
            Err(ZephyrNetError::Recv(-1)),
            "a datagram whose source the stack left unwritten names no end"
        );
    }
}
