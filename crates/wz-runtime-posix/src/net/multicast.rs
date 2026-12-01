// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls a host's UDP socket makes as a member of a multicast group: the join, the
//! interface and hop limit it sends with, its loopback, traffic class and own-source filter, and
//! the interface a group with no routing answer is joined on. Apart from `net`, whose unicast
//! socket they are made on, so that a build's bytes for its groups are read as its groups'.

use core::ffi::{c_int, c_uint};
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use wz_runtime_coop::group_transport::GroupInterface;

use super::{call_at, name_of, set_option, PosixNetError, PosixUdpSocket};
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
use super::{errno, RawAddr};
#[cfg(feature = "host-multicast")]
use super::{poll_writable, set_nonblocking};
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
use crate::group::Arrival;

/// The option that joins an IPv6 group: RFC 3493's `IPV6_JOIN_GROUP`, which Linux and Android
/// spell `IPV6_ADD_MEMBERSHIP` (the same number), and which zenoh-pico's POSIX link sets
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `IPPROTO_IPV6, IPV6_JOIN_GROUP`).
#[cfg(any(target_os = "linux", target_os = "android"))]
const IPV6_JOIN: c_int = libc::IPV6_ADD_MEMBERSHIP;
/// See the Linux form of this constant.
#[cfg(any(target_os = "nto", target_os = "macos"))]
const IPV6_JOIN: c_int = libc::IPV6_JOIN_GROUP;

/// The most instructions an `OwnSourceFilter` holds: an IPv6 source's, read as four words.
#[cfg(all(feature = "host-multicast", target_os = "linux"))]
const OWN_FILTER_MOST: usize = 12;

/// A classic socket filter that drops a UDP datagram whose source address and port are `own`'s
/// and keeps every other (`PosixUdpSocket::drop_sent_by`): the source compared where the kernel
/// holds it, the packet's own bytes, as upstream's link compares it with its send socket's address
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `if self.unicast_addr == addr {`). At a
/// UDP socket's filter the packet begins at its UDP header, whose first two bytes are the source
/// port, and the network header is read past `SKF_NET_OFF`: an IPv4 source at its byte 12, an
/// IPv6 source at its bytes 8 to 24.
#[cfg(all(feature = "host-multicast", target_os = "linux"))]
pub(super) struct OwnSourceFilter {
    code: [libc::sock_filter; OWN_FILTER_MOST],
    len: u16,
}

#[cfg(all(feature = "host-multicast", target_os = "linux"))]
impl OwnSourceFilter {
    /// What a kept datagram keeps of itself: the whole of it.
    pub(super) const KEEP: u32 = u32::MAX;

    /// The filter of `own`, or `None` where the source alone does not tell `own`'s datagrams
    /// (an IPv6 address with a scope, which a receive compares by the interface too, as
    /// `sent_by_own` does) or no datagram has it (the unspecified address, port zero).
    pub(super) fn of(own: SocketAddr) -> Option<Self> {
        if own.ip().is_unspecified() || own.port() == 0 {
            return None;
        }
        // The source as the words a filter loads, each read in the network's order, how many of
        // them there are, and where in the network header they start.
        let (words, count, at): ([u32; 4], usize, u32) = match own {
            SocketAddr::V4(v4) => ([u32::from(*v4.ip()), 0, 0, 0], 1, 12),
            SocketAddr::V6(v6) if v6.scope_id() == 0 => {
                let bits = u128::from(*v6.ip());
                let words = [
                    (bits >> 96) as u32,
                    (bits >> 64) as u32,
                    (bits >> 32) as u32,
                    bits as u32,
                ];
                (words, 4, 8)
            }
            SocketAddr::V6(_) => return None,
        };
        let net = libc::SKF_NET_OFF as u32;
        let load_half = (libc::BPF_LD | libc::BPF_H | libc::BPF_ABS) as u16;
        let load_word = (libc::BPF_LD | libc::BPF_W | libc::BPF_ABS) as u16;
        let equal = (libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K) as u16;
        let ret = (libc::BPF_RET | libc::BPF_K) as u16;
        let op = |code: u16, jf: usize, k: u32| libc::sock_filter {
            code,
            jt: 0,
            jf: u8::try_from(jf).unwrap_or(u8::MAX),
            k,
        };
        // Each comparison that fails jumps to the last instruction, which keeps the datagram; the
        // one before it drops a datagram every comparison matched.
        let keep_at = 2 * count + 3;
        let mut code = [op(ret, 0, Self::KEEP); OWN_FILTER_MOST];
        let mut len = 0usize;
        let mut put = |instruction: libc::sock_filter| {
            if let Some(slot) = code.get_mut(len) {
                *slot = instruction;
            }
            len += 1;
        };
        put(op(load_half, 0, 0));
        put(op(equal, keep_at - 2, u32::from(own.port())));
        for (n, word) in words.iter().take(count).enumerate() {
            let offset = net.wrapping_add(at).wrapping_add(4 * n as u32);
            put(op(load_word, 0, offset));
            put(op(equal, keep_at - 4 - 2 * n, *word));
        }
        put(op(ret, 0, 0));
        put(op(ret, 0, Self::KEEP));
        Some(Self {
            code,
            len: u16::try_from(len).ok()?,
        })
    }

    /// The instructions written.
    #[cfg(test)]
    pub(super) fn program(&self) -> &[libc::sock_filter] {
        self.code.get(..usize::from(self.len)).unwrap_or_default()
    }
}

/// Whether `address` is an IPv6 unicast link-local address (`fe80::/10`), which names an
/// interface only with its zone.
pub(super) fn unicast_link_local(address: &Ipv6Addr) -> bool {
    let [first, second, ..] = address.octets();
    first == 0xfe && second & 0xc0 == 0x80
}

/// The index of the interface that holds `address`, an IPv6 address read back without its zone:
/// `None` when no interface holds it. Listed by `getifaddrs`, as the interface walk lists
/// them.
fn zone_of(address: Ipv6Addr) -> Option<u32> {
    let mut list: *mut libc::ifaddrs = core::ptr::null_mut();
    // SAFETY: `list` is a live pointer the call fills; it is freed below whenever the call succeeds.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut at = list;
    while !at.is_null() {
        // SAFETY: `at` is an entry of the list `getifaddrs` returned, live until `freeifaddrs`.
        let entry = unsafe { &*at };
        if !entry.ifa_addr.is_null() && !entry.ifa_name.is_null() {
            // SAFETY: a non-null `ifa_addr` points at a socket address whose family field is valid.
            let family = unsafe { (*entry.ifa_addr).sa_family } as c_int;
            if family == libc::AF_INET6 {
                // SAFETY: an `AF_INET6` address is a `sockaddr_in6`.
                let sin6 = unsafe { &*(entry.ifa_addr as *const libc::sockaddr_in6) };
                if Ipv6Addr::from(sin6.sin6_addr.s6_addr) == address {
                    // SAFETY: a non-null `ifa_name` is the interface's NUL-terminated name, live
                    // until `freeifaddrs`.
                    let index = unsafe { libc::if_nametoindex(entry.ifa_name) };
                    if index != 0 {
                        found = Some(index);
                        break;
                    }
                }
            }
        }
        at = entry.ifa_next;
    }
    // SAFETY: `list` is the list `getifaddrs` returned, freed once.
    unsafe { libc::freeifaddrs(list) };
    found
}

impl PosixUdpSocket {
    /// A socket bound to `at` that other sockets of this host may bind too, as every member of a
    /// multicast group does (zenoh-pico sets both options on its group listener
    /// unconditionally).
    pub fn bind_shared(at: SocketAddr) -> Result<Self, PosixNetError> {
        Self::open(at, true)
    }

    /// The address a datagram this socket sends to `to` leaves from, learned by connecting the
    /// socket to `to`: the kernel picks the source then, as it would for each send, under the
    /// socket's multicast interface.
    pub fn source_toward(&self, to: SocketAddr) -> Result<SocketAddr, PosixNetError> {
        call_at(self.fd, to, libc::connect).map_err(PosixNetError::Connect)?;
        let mut source = name_of(self.fd, libc::getsockname).map_err(PosixNetError::SockName)?;
        // A socket bound to no interface reads its link-local source back with no zone (scope 0),
        // which a bind of that source refuses (EINVAL): the zone is the interface that holds it.
        if let SocketAddr::V6(v6) = &mut source {
            if v6.scope_id() == 0 && unicast_link_local(v6.ip()) {
                let zone = zone_of(*v6.ip()).ok_or(PosixNetError::SockName(libc::EADDRNOTAVAIL))?;
                v6.set_scope_id(zone);
            }
        }
        Ok(source)
    }

    /// Join `group` on `interface`: an IPv4 group through `IP_ADD_MEMBERSHIP` on the interface
    /// that holds an address, an IPv6 one through `IPV6_JOIN_GROUP` (MLD) on the interface of an
    /// index, either on the one the kernel's routing picks for [`GroupInterface::Routing`]. An
    /// interface named in the other family than the group's is
    /// [`PosixNetError::InterfaceFamily`], before the kernel is asked.
    pub fn join_group(
        &self,
        group: IpAddr,
        interface: GroupInterface,
    ) -> Result<(), PosixNetError> {
        match (group, interface) {
            (IpAddr::V4(group), GroupInterface::Routing | GroupInterface::V4(_)) => {
                let interface = match interface {
                    GroupInterface::V4(address) => address,
                    _ => Ipv4Addr::UNSPECIFIED,
                };
                // `ip_mreq`, which every kernel here takes and Neutrino has no wider form of: the
                // group and the address of the interface (the kernel's choice when it is the
                // unspecified one). Linux's `ip_mreqn` is this plus an interface index this code
                // never sets.
                let request = libc::ip_mreq {
                    imr_multiaddr: libc::in_addr {
                        s_addr: u32::from_ne_bytes(group.octets()),
                    },
                    imr_interface: libc::in_addr {
                        s_addr: u32::from_ne_bytes(interface.octets()),
                    },
                };
                set_option(self.fd, libc::IPPROTO_IP, libc::IP_ADD_MEMBERSHIP, &request)
                    .map_err(PosixNetError::Membership)
            }
            (IpAddr::V6(group), GroupInterface::Routing | GroupInterface::Index(_)) => {
                let index = match interface {
                    GroupInterface::Index(index) => index,
                    _ => 0,
                };
                // SAFETY: an all-zero `ipv6_mreq` is a valid value of it; both fields are set below.
                let mut request: libc::ipv6_mreq = unsafe { core::mem::zeroed() };
                request.ipv6mr_multiaddr.s6_addr = group.octets();
                // `c_uint` on Linux, Neutrino and macOS, `c_int` on Android: an index fits either.
                request.ipv6mr_interface = index as _;
                set_option(self.fd, libc::IPPROTO_IPV6, IPV6_JOIN, &request)
                    .map_err(PosixNetError::Membership)
            }
            _ => Err(PosixNetError::InterfaceFamily),
        }
    }

    /// Send multicast datagrams out of `interface`: the interface that holds an IPv4 address
    /// (`IP_MULTICAST_IF`), the interface of an index (`IPV6_MULTICAST_IF`), or, for the routing's
    /// choice, the one the kernel picks, which needs no option.
    pub fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), PosixNetError> {
        match (self.local, interface) {
            (_, GroupInterface::Routing) => Ok(()),
            (SocketAddr::V4(_), GroupInterface::V4(address)) => {
                let address = libc::in_addr {
                    s_addr: u32::from_ne_bytes(address.octets()),
                };
                set_option(self.fd, libc::IPPROTO_IP, libc::IP_MULTICAST_IF, &address)
                    .map_err(PosixNetError::MulticastOption)
            }
            (SocketAddr::V6(_), GroupInterface::Index(index)) => set_option(
                self.fd,
                libc::IPPROTO_IPV6,
                libc::IPV6_MULTICAST_IF,
                &(index as c_uint),
            )
            .map_err(PosixNetError::MulticastOption),
            _ => Err(PosixNetError::InterfaceFamily),
        }
    }

    /// The hop limit of the multicast datagrams this socket sends, in the option of its family:
    /// `IP_MULTICAST_TTL` or `IPV6_MULTICAST_HOPS` (the kernel's default is 1: one subnet).
    pub fn set_multicast_hops(&self, hops: u8) -> Result<(), PosixNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_MULTICAST_TTL),
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_HOPS),
        };
        set_option(self.fd, level, name, &c_int::from(hops)).map_err(PosixNetError::MulticastOption)
    }

    /// Make every call of this socket return at once: a send that finds no room fails with
    /// `EAGAIN` rather than wait for it.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn make_nonblocking(&self) -> Result<(), PosixNetError> {
        set_nonblocking(self.fd, true).map_err(PosixNetError::NonBlocking)
    }

    /// Make a receive that passes no flag wait again, up to the socket's receive timeout: `true`
    /// when the kernel took it.
    #[cfg(all(feature = "host-multicast", unix))]
    pub(crate) fn make_receive_wait(&self) -> bool {
        set_nonblocking(self.fd, false).is_ok()
    }

    /// Whether this host's other members of a group observe what this socket sends:
    /// `IP_MULTICAST_LOOP` or `IPV6_MULTICAST_LOOP`, as the socket's family names it.
    pub(crate) fn set_multicast_loopback(&self, on: bool) -> Result<(), PosixNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_MULTICAST_LOOP),
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_LOOP),
        };
        set_option(self.fd, level, name, &c_int::from(on)).map_err(PosixNetError::MulticastOption)
    }

    /// Have the kernel drop every datagram `own` sent before it is queued on this socket, with a
    /// socket filter (`SO_ATTACH_FILTER`, `OwnSourceFilter`) that reads the source's address and
    /// port in the packet: `true` when the kernel took it. A group's own datagrams, which come back
    /// on its joined socket while the loopback is on, then never wake its receive, where a receive
    /// that drops them pays a system call, the source's conversion and a reading of the clock for
    /// each. An `own` the filter cannot tell (one with an IPv6 scope, or the unspecified address)
    /// is left to the receive, and nothing is set.
    #[cfg(all(feature = "host-multicast", target_os = "linux"))]
    pub(crate) fn drop_sent_by(&self, own: SocketAddr) -> bool {
        let Some(mut filter) = OwnSourceFilter::of(own) else {
            return false;
        };
        let program = libc::sock_fprog {
            len: filter.len,
            filter: filter.code.as_mut_ptr(),
        };
        // The kernel copies the program in the call, so it need not outlive it.
        set_option(self.fd, libc::SOL_SOCKET, libc::SO_ATTACH_FILTER, &program).is_ok()
    }

    /// Mark what this socket sends with the traffic class `class`, as written: `IP_TOS` on an
    /// IPv4 socket, `IPV6_TCLASS` on an IPv6 one. `Ok(false)` where the kernel's IPv6 socket is
    /// not marked here (Neutrino), and nothing is set.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn set_traffic_class(&self, class: u32) -> Result<bool, PosixNetError> {
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_TOS),
            #[cfg(not(target_os = "nto"))]
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_TCLASS),
            #[cfg(target_os = "nto")]
            SocketAddr::V6(_) => return Ok(false),
        };
        set_option(self.fd, level, name, &(class as c_int))
            .map(|()| true)
            .map_err(PosixNetError::MulticastOption)
    }

    /// Wait up to `timeout_us` microseconds for this socket to take another datagram.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn wait_writable(&self, timeout_us: u64) -> bool {
        poll_writable(self.fd, timeout_us)
    }
}

/// The words of a receive's control buffer: room for one destination message of either family,
/// `in6_pktinfo` being the larger, with its header and alignment, and to spare.
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
const CONTROL_WORDS: usize = 16;

#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
impl PosixUdpSocket {
    /// Ask the kernel for each datagram's destination and arrival interface (`IP_PKTINFO`, which
    /// on macOS is the value of `IP_RECVPKTINFO`; `IPV6_RECVPKTINFO`), and on Linux and Android
    /// to hand the socket only the datagrams of the groups it joined itself (`IP_MULTICAST_ALL`,
    /// `IPV6_MULTICAST_ALL` off), which the kernel otherwise copies to every socket on the port.
    pub(crate) fn receive_destination(&self) -> Result<(), PosixNetError> {
        let on: c_int = 1;
        let (level, name) = match self.local {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_PKTINFO),
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_RECVPKTINFO),
        };
        set_option(self.fd, level, name, &on).map_err(PosixNetError::MulticastOption)?;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let off: c_int = 0;
            let (level, name) = match self.local {
                SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_MULTICAST_ALL),
                SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_ALL),
            };
            set_option(self.fd, level, name, &off).map_err(PosixNetError::MulticastOption)?;
        }
        Ok(())
    }

    /// Take one datagram into `buf`, passing `flags` (`MSG_DONTWAIT` for a read that must not
    /// wait), with its source and what the kernel's control messages say of where it was sent.
    pub(crate) fn receive_to(
        &self,
        buf: &mut [u8],
        flags: c_int,
    ) -> Result<Option<Arrival>, PosixNetError> {
        self.receive_to_within(buf, flags, &mut [0u64; CONTROL_WORDS])
    }

    /// [`Self::receive_to`] into the control buffer `control`: a buffer too small for the
    /// destination's message has the kernel cut the messages short (`MSG_CTRUNC`), which is read
    /// as no destination, since the one kept may not be the one sent.
    pub(crate) fn receive_to_within(
        &self,
        buf: &mut [u8],
        flags: c_int,
        control: &mut [u64],
    ) -> Result<Option<Arrival>, PosixNetError> {
        let mut src = RawAddr::empty();
        let mut iov = libc::iovec {
            iov_base: buf.as_mut_ptr().cast(),
            iov_len: buf.len(),
        };
        // SAFETY: an all-zero `msghdr` is a valid value of it; its pointers are set below.
        let mut msg: libc::msghdr = unsafe { core::mem::zeroed() };
        msg.msg_name = src.as_mut_ptr().cast();
        msg.msg_namelen = src.size();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.as_mut_ptr().cast();
        msg.msg_controllen = core::mem::size_of_val(control) as _;
        // SAFETY: every buffer `msg` names is live and writable for the length it gives.
        let got = unsafe { libc::recvmsg(self.fd, &mut msg, flags) };
        if got < 0 {
            return match errno() {
                libc::EAGAIN | libc::EINTR => Ok(None),
                other => Err(PosixNetError::Recv(other)),
            };
        }
        *src.size_mut() = msg.msg_namelen;
        let from = src
            .to_socket_addr()
            .ok_or(PosixNetError::Recv(libc::EAFNOSUPPORT))?;
        let (to, interface) = if msg.msg_flags & libc::MSG_CTRUNC != 0 {
            (None, None)
        } else {
            // SAFETY: `msg` is the header the kernel filled, its control buffer still live.
            unsafe { destination_of(&msg) }
        };
        Ok(Some(Arrival {
            len: got as usize,
            from,
            to,
            interface,
        }))
    }
}

/// The destination address and arrival interface the control messages of `msg` give, `None` for
/// either a message does not give.
///
/// # Safety
/// `msg` is a header `recvmsg` filled, whose control buffer is live.
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
unsafe fn destination_of(msg: &libc::msghdr) -> (Option<IpAddr>, Option<u32>) {
    // SAFETY: the caller's contract; each header the walk gives lies in the control buffer.
    let mut cmsg = unsafe { libc::CMSG_FIRSTHDR(msg) };
    while !cmsg.is_null() {
        // SAFETY: `cmsg` is a header of the buffer, which the kernel wrote.
        let (level, kind, len) =
            unsafe { ((*cmsg).cmsg_level, (*cmsg).cmsg_type, (*cmsg).cmsg_len) };
        // SAFETY: the data of a header lies right after it, in the buffer.
        let data = unsafe { libc::CMSG_DATA(cmsg) };
        let holds = |size: usize| {
            // SAFETY: `CMSG_LEN` only computes.
            let need = unsafe { libc::CMSG_LEN(size as c_uint) };
            wide(len) >= wide(need)
        };
        if level == libc::IPPROTO_IP
            && kind == libc::IP_PKTINFO
            && holds(size_of::<libc::in_pktinfo>())
        {
            // SAFETY: the message holds a whole `in_pktinfo`, read where it lies, unaligned.
            let info: libc::in_pktinfo = unsafe { core::ptr::read_unaligned(data.cast()) };
            return (
                Some(IpAddr::V4(Ipv4Addr::from(
                    info.ipi_addr.s_addr.to_ne_bytes(),
                ))),
                index_of(info.ipi_ifindex),
            );
        }
        if level == libc::IPPROTO_IPV6
            && kind == libc::IPV6_PKTINFO
            && holds(size_of::<libc::in6_pktinfo>())
        {
            // SAFETY: the message holds a whole `in6_pktinfo`, read where it lies, unaligned.
            let info: libc::in6_pktinfo = unsafe { core::ptr::read_unaligned(data.cast()) };
            return (
                Some(IpAddr::V6(Ipv6Addr::from(info.ipi6_addr.s6_addr))),
                index_of(info.ipi6_ifindex),
            );
        }
        // SAFETY: `cmsg` is a header of `msg`'s buffer.
        cmsg = unsafe { libc::CMSG_NXTHDR(msg, cmsg) };
    }
    (None, None)
}

/// A length as the kernel's field gives it, of whichever integer type the host's header declares
/// (`cmsg_len` is a `size_t` on some, a `socklen_t` on others); one past `usize` reads as 0.
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
fn wide(length: impl TryInto<usize>) -> usize {
    length.try_into().unwrap_or(0)
}

/// An interface index as the kernel's field gives it, of whichever integer type the host's header
/// declares; zero names none.
#[cfg(all(
    feature = "host-multicast",
    any(target_os = "linux", target_os = "android", target_os = "macos")
))]
fn index_of(index: impl TryInto<u32>) -> Option<u32> {
    index.try_into().ok().filter(|index| *index != 0)
}
