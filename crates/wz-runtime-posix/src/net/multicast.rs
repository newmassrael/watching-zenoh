// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The calls a host's UDP socket makes as a member of a multicast group: the join, the
//! interface and hop limit it sends with, its loopback, traffic class and own-source filter, and
//! the interface a group with no routing answer is joined on. Apart from `net`, whose unicast
//! socket they are made on, so that a build's bytes for its groups are read as its groups'.

use core::ffi::{c_int, c_uint};
use core::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use wz_runtime_coop::group_transport::GroupInterface;
#[cfg(any(target_os = "linux", target_os = "android"))]
use wz_session_core::group_locator::GROUP_JOIN_CAPACITY;

use super::{
    bound_at, call_at, name_of, poll_writable, set_nonblocking, set_option, PosixNetError,
    PosixUdpSocket,
};
#[cfg(any(
    all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android")
    ),
    all(feature = "group-destinations", target_os = "macos")
))]
use crate::group::Arrival;
#[cfg(all(
    feature = "group-rx-burst",
    any(target_os = "linux", target_os = "android")
))]
use crate::group::GROUP_RX_SLOTS;
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::group::{Hears, JoinedOn};
#[cfg(any(target_os = "linux", target_os = "android"))]
use crate::interfaces;

/// The option that joins an IPv6 group: RFC 3493's `IPV6_JOIN_GROUP`, which Linux and Android
/// spell `IPV6_ADD_MEMBERSHIP` (the same number), and which zenoh-pico's POSIX link sets
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `IPPROTO_IPV6, IPV6_JOIN_GROUP`).
#[cfg(any(target_os = "linux", target_os = "android"))]
const IPV6_JOIN: c_int = libc::IPV6_ADD_MEMBERSHIP;
/// See the Linux form of this constant.
#[cfg(any(target_os = "nto", target_os = "macos"))]
const IPV6_JOIN: c_int = libc::IPV6_JOIN_GROUP;

/// The classic socket filter of a group link's joined socket, run by the kernel on each datagram
/// before it is queued ([`GroupFilter::of`]).
#[cfg(any(target_os = "linux", target_os = "android"))]
pub(super) struct GroupFilter {
    code: [libc::sock_filter; GroupFilter::MOST],
    len: usize,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl GroupFilter {
    /// The most instructions one holds: an IPv4 link's, of as many groups as an endpoint can name.
    const MOST: usize = 16 + GROUP_JOIN_CAPACITY;
    /// What a kept datagram keeps of itself: the whole of it.
    pub(super) const KEEP: u32 = u32::MAX;

    /// `linux/filter.h`'s instructions the filter is written in.
    #[cfg(any(feature = "group-own-source-filter", test))]
    pub(super) const LOAD_HALF: u16 = 0x28;
    pub(super) const LOAD_WORD: u16 = 0x20;
    pub(super) const AND: u16 = 0x54;
    pub(super) const IF_EQUAL: u16 = 0x15;
    pub(super) const RETURN: u16 = 0x06;
    /// Where the packet's network header is read (`SKF_NET_OFF`), and what the kernel holds of the
    /// packet beside its bytes: how it came (`SKF_AD_PKTTYPE`) and the index of the interface it
    /// came by (`SKF_AD_IFINDEX`).
    pub(super) const NETWORK: u32 = 0xfff0_0000;
    pub(super) const CAME_AS: u32 = 0xffff_f004;
    pub(super) const CAME_BY: u32 = 0xffff_f008;
    /// A copy this host made of a datagram it sent, by the interface it sent it on
    /// (`PACKET_LOOPBACK`).
    pub(super) const LOOPED: u32 = 5;

    /// The filter that keeps what `hears` says, or `None` where none can say it: an IPv4 link's
    /// whose interface the host did not name, or of more groups than an endpoint can.
    ///
    /// An IPv4 link's keeps what was sent to one of its groups and came by the interface it joined
    /// them on, or was looped back by this host from an address of that interface's subnet: a member
    /// on another interface of the same network, whose datagram the kernel refuses where it comes in
    /// by the wire, as its source is an address of the host's own (`accept_local`, which it leaves
    /// off). An IPv6 link's keeps every datagram but its own, its reader judging the rest by their
    /// arrival.
    ///
    /// Either drops what `hears.own` sent, the source compared as upstream's link compares it with
    /// its send socket's address (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `if self.unicast_addr == addr {`).
    pub(super) fn of(hears: &Hears<'_>, on: Option<JoinedOn>) -> Option<Self> {
        let mut filter = Self {
            code: [Self::instruction(Self::RETURN, 0, 0, Self::KEEP); Self::MOST],
            len: 0,
        };
        match hears.group {
            IpAddr::V4(_) => {
                filter.drops_own(hears.own);
                filter.keeps_on(hears, on?)?;
            }
            IpAddr::V6(_) => {
                if !filter.drops_own(hears.own) {
                    return None;
                }
                filter.put(Self::RETURN, 0, 0, Self::KEEP);
            }
        }
        Some(filter)
    }

    const fn instruction(code: u16, jt: u8, jf: u8, k: u32) -> libc::sock_filter {
        libc::sock_filter { code, jt, jf, k }
    }

    /// Write one instruction; `jt` and `jf` are how many are passed over where a comparison holds
    /// and where it does not.
    fn put(&mut self, code: u16, jt: usize, jf: usize, k: u32) {
        let far = |over| u8::try_from(over).unwrap_or(u8::MAX);
        if let Some(slot) = self.code.get_mut(self.len) {
            *slot = Self::instruction(code, far(jt), far(jf), k);
        }
        self.len += 1;
    }

    /// Drop what `own` sent and go on past this with the rest: whether the source alone tells its
    /// datagrams, as it does not of an address with an IPv6 scope, which a receive compares by the
    /// interface too (`sent_by_own`), nor of one no datagram has.
    fn drops_own(&mut self, own: Option<SocketAddr>) -> bool {
        #[cfg(feature = "group-own-source-filter")]
        if let Some(own) = own.filter(|own| !own.ip().is_unspecified() && own.port() != 0) {
            // The source as the words a filter loads, each read in the network's order, and where
            // in the network header they start.
            let (words, at): ([u32; 4], u32) = match own {
                SocketAddr::V4(v4) => ([u32::from(*v4.ip()), 0, 0, 0], 12),
                SocketAddr::V6(v6) if v6.scope_id() == 0 => {
                    let bits = u128::from(*v6.ip());
                    let word = |down: u32| (bits >> down) as u32;
                    ([word(96), word(64), word(32), word(0)], 8)
                }
                SocketAddr::V6(_) => return false,
            };
            let count = if own.is_ipv4() { 1 } else { 4 };
            // A UDP socket's filter reads the packet from its UDP header, which the source port
            // opens. Each comparison that fails goes on past the drop.
            self.put(Self::LOAD_HALF, 0, 0, 0);
            self.put(Self::IF_EQUAL, 0, 2 * count + 1, u32::from(own.port()));
            for (n, word) in words.iter().take(count).enumerate() {
                self.put(Self::LOAD_WORD, 0, 0, Self::NETWORK + at + 4 * n as u32);
                self.put(Self::IF_EQUAL, 0, 2 * (count - n) - 1, *word);
            }
            self.put(Self::RETURN, 0, 0, 0);
            return true;
        }
        let _ = own;
        false
    }

    /// Keep what was sent to a group of `hears` and is of the link joined on `on`, and drop the
    /// rest. `None` for more groups than the filter has room for, or one of the other family.
    fn keeps_on(&mut self, hears: &Hears<'_>, on: JoinedOn) -> Option<()> {
        let groups = 1 + hears.joins.len();
        if groups > 1 + GROUP_JOIN_CAPACITY {
            return None;
        }
        self.put(Self::LOAD_WORD, 0, 0, Self::NETWORK + 16);
        for (n, group) in core::iter::once(&hears.group)
            .chain(hears.joins)
            .enumerate()
        {
            let IpAddr::V4(group) = group else {
                return None;
            };
            // Past the groups after it where it is this one, and to the drop where it is none.
            let after = groups - 1 - n;
            let none = if after == 0 { 8 } else { 0 };
            self.put(Self::IF_EQUAL, after, none, u32::from(*group));
        }
        let mask = on.mask();
        self.put(Self::LOAD_WORD, 0, 0, Self::CAME_BY);
        self.put(Self::IF_EQUAL, 5, 0, on.index);
        self.put(Self::LOAD_WORD, 0, 0, Self::CAME_AS);
        self.put(Self::IF_EQUAL, 0, 4, Self::LOOPED);
        self.put(Self::LOAD_WORD, 0, 0, Self::NETWORK + 12);
        self.put(Self::AND, 0, 0, mask);
        self.put(Self::IF_EQUAL, 0, 1, u32::from(on.address) & mask);
        self.put(Self::RETURN, 0, 0, Self::KEEP);
        self.put(Self::RETURN, 0, 0, 0);
        Some(())
    }

    /// The instructions written.
    pub(super) fn program(&mut self) -> &mut [libc::sock_filter] {
        self.code.get_mut(..self.len).unwrap_or_default()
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
        let mut source = to;
        name_of(self.fd, libc::getsockname, &mut source).map_err(PosixNetError::SockName)?;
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

    /// [`Self::bind_shared`] of a group link's joined socket, which is handed what `hears` says of
    /// the IPv4 groups it joins and no other datagram of its port.
    ///
    /// The kernel copies a datagram of a group to every socket of the port
    /// (`IP_MULTICAST_ALL`, which Linux leaves on) and the filter of each keeps its own
    /// ([`GroupFilter::of`]). Asked to choose by the memberships instead, it may hand a datagram that
    /// is one socket's to another that shares the port by `SO_REUSEPORT`: a link hears the network of
    /// another and not its own, whether each is bound to the group or to every address. A socket no filter could be given chooses by its memberships and
    /// shares the port by `SO_REUSEADDR` alone, which binds beside zenoh-pico's and zenoh's sockets,
    /// each of which sets both.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub(crate) fn bind_hearing(at: SocketAddr, hears: &Hears<'_>) -> Result<Self, PosixNetError> {
        if at.is_ipv6() {
            return Self::bind_shared(at);
        }
        let this = Self::unbound(at)?;
        let kept_apart = this.hear(hears);
        this.share_address()?;
        if kept_apart {
            this.share_port()?;
        } else {
            let off: c_int = 0;
            set_option(this.fd, libc::IPPROTO_IP, libc::IP_MULTICAST_ALL, &off)
                .map_err(PosixNetError::MulticastOption)?;
        }
        this.bind_at(at)
    }

    /// Have the kernel queue on this socket what `hears` says and nothing else, with a socket filter
    /// (`SO_ATTACH_FILTER`, [`GroupFilter`]) in the place of the one it had: `true` when the kernel
    /// took it. What it drops wakes no receive, which would pay a system call and a reading of the
    /// clock for each. One the filter cannot say is left to the receive, and nothing is set.
    // Out of line: the program is laid out in this frame, which a link's two sockets are made in none
    // of.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[inline(never)]
    pub(crate) fn hear(&self, hears: &Hears<'_>) -> bool {
        let on = hears.on.and_then(|on| self.joined_on(on));
        let Some(mut filter) = GroupFilter::of(hears, on) else {
            return false;
        };
        let code = filter.program();
        let Ok(len) = u16::try_from(code.len()) else {
            return false;
        };
        let program = libc::sock_fprog {
            len,
            filter: code.as_mut_ptr(),
        };
        // The kernel copies the program in the call, so it need not outlive it.
        set_option(self.fd, libc::SOL_SOCKET, libc::SO_ATTACH_FILTER, &program).is_ok()
    }

    /// The interface a join by `address` stands on, asked of the host on this IPv4 socket: none
    /// where the host names no one interface that holds it.
    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn joined_on(&self, address: Ipv4Addr) -> Option<JoinedOn> {
        let mut index = [0u32];
        let held =
            interfaces::interface_indices_of_address(IpAddr::V4(address), &mut index).ok()?;
        let index = index
            .first()
            .copied()
            .filter(|_| held.len == 1 && !held.more)?;
        Some(JoinedOn {
            index,
            address,
            prefix: interfaces::request::prefix_v4(self.fd, index, address)?,
        })
    }

    /// Send multicast datagrams out of `interface`: the interface that holds an IPv4 address
    /// (`IP_MULTICAST_IF`), the interface of an index (`IPV6_MULTICAST_IF`), or, for the routing's
    /// choice, the one the kernel picks, which needs no option.
    pub fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), PosixNetError> {
        match (bound_at(self.fd), interface) {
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
        let (level, name) = match bound_at(self.fd) {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_MULTICAST_TTL),
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_HOPS),
        };
        set_option(self.fd, level, name, &c_int::from(hops)).map_err(PosixNetError::MulticastOption)
    }

    /// Make every call of this socket return at once: a send that finds no room fails with
    /// `EAGAIN` rather than wait for it.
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
        let (level, name) = match bound_at(self.fd) {
            SocketAddr::V4(_) => (libc::IPPROTO_IP, libc::IP_MULTICAST_LOOP),
            SocketAddr::V6(_) => (libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_LOOP),
        };
        set_option(self.fd, level, name, &c_int::from(on)).map_err(PosixNetError::MulticastOption)
    }

    /// Mark what this socket sends with the traffic class `class`, as written: `IP_TOS` on an
    /// IPv4 socket, `IPV6_TCLASS` on an IPv6 one. `Ok(false)` where the kernel's IPv6 socket is
    /// not marked here (Neutrino), and nothing is set.
    #[cfg(feature = "host-multicast")]
    pub(crate) fn set_traffic_class(&self, class: u32) -> Result<bool, PosixNetError> {
        super::set_traffic_class(self.fd, bound_at(self.fd).is_ipv4(), class)
    }

    /// Wait up to `timeout_us` microseconds for this socket to take another datagram.
    pub(crate) fn wait_writable(&self, timeout_us: u64) -> bool {
        poll_writable(self.fd, timeout_us)
    }
}

#[cfg(any(
    all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android")
    ),
    all(feature = "group-destinations", target_os = "macos")
))]
impl PosixUdpSocket {
    /// Ask the kernel for each datagram's destination and arrival interface, and on Linux and
    /// Android to hand the socket only the datagrams of the groups it joined itself
    /// (`wz_dgram_dest::ask_destination`).
    pub(crate) fn receive_destination(&self) -> Result<(), PosixNetError> {
        wz_dgram_dest::ask_destination(self.fd, bound_at(self.fd).is_ipv6())
            .map(|_| ())
            .map_err(PosixNetError::MulticastOption)
    }

    /// Take one datagram into `buf` with its source and what the kernel's control messages say of
    /// where it was sent; `wait` as [`DatagramSocket::recv_waiting`] waits, else as
    /// [`DatagramSocket::try_recv`] does not.
    pub(crate) fn receive_to(
        &self,
        buf: &mut [u8],
        wait: bool,
    ) -> Result<Option<Arrival>, PosixNetError> {
        wz_dgram_dest::Receiver::default()
            .recv(self.fd, buf, wait)
            .map_err(PosixNetError::Recv)
    }
}

#[cfg(all(
    feature = "group-rx-burst",
    any(target_os = "linux", target_os = "android")
))]
impl PosixUdpSocket {
    /// Up to `GROUP_RX_SLOTS` datagrams in one `recvmmsg`, each into its slot of `width` bytes of
    /// `buf` and told to `each` with its slot: with where it was sent
    /// (`wz_dgram_dest::Receiver::recv_burst`) where `told`, else with none (`super::Rooms`), a
    /// reading a build whose every link is told links no part of. `wait`: the first waits for the
    /// socket's receive timeout, the rest are taken only where queued already.
    pub(crate) fn receive_burst(
        &self,
        buf: &mut [u8],
        width: usize,
        wait: bool,
        told: bool,
        each: impl FnMut(usize, Arrival),
    ) -> Result<usize, PosixNetError> {
        #[cfg(feature = "group-destinations")]
        let _ = told;
        #[cfg(not(feature = "group-destinations"))]
        if !told {
            let mut each = each;
            let flags = if wait {
                libc::MSG_WAITFORONE
            } else {
                libc::MSG_DONTWAIT
            };
            return super::Rooms::<GROUP_RX_SLOTS>::new().take(
                self,
                buf,
                width,
                flags,
                |at, got| {
                    each(at, Arrival::untold(got.len, got.from, got.cut));
                },
            );
        }
        wz_dgram_dest::Receiver::default()
            .recv_burst::<GROUP_RX_SLOTS, { wz_dgram_dest::CONTROL_WORDS }>(
                self.fd, buf, width, wait, each,
            )
            .map_err(PosixNetError::Recv)
    }
}
