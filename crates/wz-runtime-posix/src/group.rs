// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The host profile's multicast group seam: a group session's I/O over the host's own sockets.
//!
//! [`GroupSockets`] is the [`GroupTransport`] the shared group drive loop
//! (`wz-session-mcu`'s `group_drive`) runs on, beside lwIP's and Zephyr's, over any host socket
//! that can be a member of a group ([`MulticastSocket`]): the POSIX kernels' (laid from a link's
//! one plan, [`GroupSockets::laid`]) and Winsock's (`windows::group::WindowsGroupTransport`). It has the shape zenoh gives a
//! multicast link (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
//! `let ucast_sock = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))`): TWO sockets,
//! a RECEIVER on the group's port, which it can share with every other member on this host
//! ([`MulticastSocket::bind_shared`]), joined to the group and bound to it where the host binds one
//! (`multicast::Plan::link_bind_addr`) and to the wildcard address elsewhere, and
//! a SENDER of its own on a port the system picks, so the source a peer sees names this member and
//! no other, even when two members live on one host. One socket for both, as the Zephyr and lwIP
//! transports have, would send every member of a host from the group's port.
//!
//! Nothing allocates: the two sockets are handles and the receive buffer is an array of `RX`
//! bytes inside the value; size it to the batch the group advertises, since a datagram longer than
//! `RX` is truncated by the system and read by the loop as a bad frame.
//!
//! A member leaves the group by closing its receiver: the system drops the membership with the
//! socket on this host, where Zephyr's interface holds it.

use core::fmt;
use core::net::{IpAddr, Ipv4Addr, SocketAddr};

use wz_runtime_coop::group_transport::{GroupInterface, GroupSend, GroupTransport};
#[cfg(any(windows, test))]
use wz_runtime_coop::udp_link::unspecified_like;
use wz_runtime_coop::udp_link::{DatagramSocket, SERVICE_WAIT_MS};
use wz_session_core::group_locator::sent_by_own;

#[cfg(unix)]
use crate::net::{PosixNetError, PosixUdpSocket};

/// One datagram a group's socket read, with what the host told of its arrival
/// (`wz_dgram_dest`, the one reading both engines' group sockets take).
#[cfg(feature = "host-multicast")]
pub(crate) use wz_dgram_dest::Arrival;

wz_runtime_coop::with_heap_link_seams! {
    /// The number a host knows a socket by ([`MulticastSocket::number`]): a descriptor.
    #[cfg(all(feature = "host-multicast", not(windows)))]
    pub type SocketNumber = core::ffi::c_int;
    /// The number a host knows a socket by ([`MulticastSocket::number`]): Winsock's handle.
    #[cfg(all(feature = "host-multicast", windows))]
    pub type SocketNumber = windows_sys::Win32::Networking::WinSock::SOCKET;
}

/// What a group link's joined socket is to hear ([`MulticastSocket::bind_hearing`]): what was sent to
/// one of its groups and came by the interface it joined them on, or was sent on another interface
/// of this host that is on the same network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hears<'a> {
    /// The link's group.
    pub group: IpAddr,
    /// The groups it joins beside it.
    pub joins: &'a [IpAddr],
    /// The address an IPv4 link joins its groups by; `None` for one the host's routing joins, and
    /// for an IPv6 link.
    pub on: Option<Ipv4Addr>,
    /// The link's send socket, whose datagrams are not to be queued; `None` until it is made, and in
    /// a build whose receive drops them.
    pub own: Option<SocketAddr>,
}

/// The interface an IPv4 link joined its groups on, as the host knows it now.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct JoinedOn {
    pub(crate) index: u32,
    pub(crate) address: Ipv4Addr,
    /// The length of the address's prefix.
    pub(crate) prefix: u8,
}

#[cfg(any(target_os = "linux", target_os = "android"))]
impl JoinedOn {
    /// The mask of the address's subnet.
    pub(crate) const fn mask(self) -> u32 {
        match u32::MAX.checked_shl(32 - self.prefix as u32) {
            Some(mask) => mask,
            None => 0,
        }
    }
}

/// A failed socket call as a log tells it: the call by its name and the code the system left, both
/// read from the error and none of it formatted until [`CallText`] writes it, so a build that logs
/// a host's socket errors carries one writer of them and no derived `Debug` form.
pub trait CallFailure: Copy {
    /// The call that failed, as the error's variant names it.
    fn call(&self) -> &'static str;
    /// The code the system left, where the call left one.
    fn code(&self) -> Option<i32>;
}

/// The one text of a [`CallFailure`]: its call, then its code in parentheses where it has one
/// (`Bind(10048)`, `InterfaceFamily`).
#[derive(Clone, Copy)]
pub struct CallText<E>(pub E);

impl<E: CallFailure> fmt::Display for CallText<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0.call())?;
        match self.0.code() {
            Some(code) => {
                f.write_str("(")?;
                fmt::Display::fmt(&code, f)?;
                f.write_str(")")
            }
            None => Ok(()),
        }
    }
}

/// How many datagrams a group's receive half takes in one call of the host, and the slots of a
/// group's batch its buffer is cut into, on a host whose sockets take more than one at once
/// in a build with `group-rx-burst`: the `GROUP_RECEIVE_BURST` limit on Linux and Android
/// (`recvmmsg`), one elsewhere, whose sockets read a datagram a call, and in a build without it,
/// which reads a datagram a call on every host.
#[cfg(feature = "host-multicast")]
pub const GROUP_RX_SLOTS: usize = if cfg!(all(
    feature = "group-rx-burst",
    any(target_os = "linux", target_os = "android")
)) {
    wz_session_core::caps::GROUP_RECEIVE_BURST
} else {
    1
};

/// A host's datagram socket that can be a member of a multicast group: what [`GroupSockets`]
/// asks of it beyond the link's own seam. Each host answers with its own calls; the rules of the
/// two sockets and of the join are [`GroupSockets`]'s, written once. A member is opened by its
/// host's own calls, as [`MulticastSocket::bind_shared`] is, so its network is the host's (`()`).
pub trait MulticastSocket: DatagramSocket<Net = (), Error: CallFailure> {
    /// A socket bound to `at` that other sockets of this host may bind too, as every member of a
    /// group does.
    fn bind_shared(at: SocketAddr) -> Result<Self, Self::Error>;

    /// [`Self::bind_shared`] of a link's joined socket, which the host is to hand what `hears` says
    /// and no other group of the port, whatever other socket shares it. Asked before the socket joins
    /// any group, so none of another's datagrams is read. The provided form asks nothing: the host
    /// hands a socket no other, or its reader tells its own by each datagram's arrival
    /// ([`Self::receive_destination`]).
    fn bind_hearing(at: SocketAddr, hears: &Hears<'_>) -> Result<Self, Self::Error> {
        let _ = hears;
        Self::bind_shared(at)
    }

    /// Whether [`Self::bind_hearing`] has the host hand an IPv4 link its own datagrams alone, so that
    /// its reader judges none.
    #[cfg(feature = "host-multicast")]
    const HEARS_ITS_OWN: bool = false;

    /// Join `group` on `interface`, the one the system's routing picks for
    /// [`GroupInterface::Routing`].
    fn join_group(&self, group: IpAddr, interface: GroupInterface) -> Result<(), Self::Error>;

    /// Send multicast datagrams out of `interface`.
    fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), Self::Error>;

    /// Send multicast datagrams out of the interface the system's routing picks, of a socket whose
    /// egress nothing named: nothing to ask where a socket starts on it, as it does on a POSIX
    /// host, and [`GroupInterface::Routing`] where it does not.
    #[inline(always)]
    fn send_by_routing(&self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// The hop limit of the multicast datagrams this socket sends, in the option of its family.
    fn set_multicast_hops(&self, hops: u8) -> Result<(), Self::Error>;

    /// The address a datagram this socket sends to `to` leaves from, as the system's routing
    /// picks it under the socket's multicast interface: the socket is connected to `to` to learn
    /// it, so it is asked of a socket that sends nothing after.
    fn source_toward(&self, to: SocketAddr) -> Result<SocketAddr, Self::Error>;

    /// The error of an interface named in the other family than the group's, which is answered
    /// before any socket is opened.
    fn interface_family() -> Self::Error;

    /// Make a receive that passes no flag of its own return at once. A send never waits, whatever
    /// the socket was made: one that finds no room fails, which [`Self::found_no_room`] tells apart
    /// (`DatagramSocket::send_to`).
    fn make_nonblocking(&self) -> Result<(), Self::Error>;

    /// Ask the host for a receive buffer of `bytes` bytes: one it holds to less, or refuses, leaves the
    /// socket as open as it was, and what it holds is read back ([`DatagramSocket::receive_room`]).
    /// The provided form asks nothing.
    #[cfg(feature = "host-multicast")]
    fn ask_receive_buffer(&self, _bytes: u32) {}

    /// Whether this host's sockets tell, with each datagram, the address it was sent to
    /// ([`Self::receive_destination`]): what lets several group links share a port, each keeping
    /// its own group's datagrams, and a socket bound to the wildcard keep its group's alone. A
    /// host that does not is one where they may not.
    #[cfg(feature = "host-multicast")]
    const GIVES_DESTINATION: bool = false;

    /// Whether this host hands a socket the datagrams of a group, of either family, only where that
    /// socket joined it, and only those of the interface it joined it on, with nothing asked of it:
    /// what lets group links share a port with nothing read of where a datagram was sent.
    #[cfg(feature = "host-multicast")]
    const HANDS_OWN_GROUPS: bool = false;

    /// Whether this host hands a socket the datagrams of an IPv6 group it joined whichever interface
    /// brought them, so that a link tells the ones of its own membership by the arrival of each
    /// ([`Self::receive_destination`]). The provided form is a host that hands it no other.
    #[cfg(feature = "host-multicast")]
    const OWN_GROUPS_BY_ARRIVAL: bool = false;

    /// Ask the host to tell, with every datagram this socket reads from now on, the address it was
    /// sent to and the interface it arrived on, and, where the host can, to hand the socket only
    /// the datagrams of the groups it joined. Asked before the socket joins any group, so none of
    /// a group's datagrams is read without it. The provided form asks nothing.
    #[cfg(feature = "host-multicast")]
    fn receive_destination(&self) -> Result<(), Self::Error> {
        Ok(())
    }

    /// [`DatagramSocket::try_recv`], with what the host told of the datagram's arrival. The
    /// provided form tells nothing.
    #[cfg(feature = "host-multicast")]
    fn try_recv_to(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, Self::Error> {
        Ok(self
            .try_recv(buf)?
            .map(|got| Arrival::untold(got.len, got.from, got.cut)))
    }

    /// A scouting socket's receive: [`Self::try_recv_to`] where a socket bound to the wildcard is
    /// asked its datagrams' destinations ([`Self::GIVES_DESTINATION`]), else the plain receive.
    #[cfg(feature = "host-multicast")]
    fn try_recv_scouted(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, Self::Error> {
        if Self::GIVES_DESTINATION {
            return self.try_recv_to(buf);
        }
        Ok(self
            .try_recv(buf)?
            .map(|got| Arrival::untold(got.len, got.from, got.cut)))
    }

    /// [`DatagramSocket::recv_waiting`], with what the host told of the datagram's arrival. The
    /// provided form tells nothing.
    #[cfg(feature = "host-multicast")]
    fn recv_waiting_to(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, Self::Error> {
        Ok(self
            .recv_waiting(buf)?
            .map(|got| Arrival::untold(got.len, got.from, got.cut)))
    }

    /// Whether this host's sockets take several datagrams in one call ([`Self::recv_burst`]). A
    /// host whose sockets do not reads a datagram a call, the provided form.
    #[cfg(feature = "group-rx-burst")]
    const RECEIVES_BURSTS: bool = false;

    /// Up to [`GROUP_RX_SLOTS`] datagrams queued on the socket in one call of the host: the `i`th
    /// into the `i`th of the slots of `width` bytes `buf` is cut into, told to `each` with `i` as
    /// [`Self::try_recv_to`] tells one, in the order taken. How many were taken, 0 when none is
    /// queued. `wait`: the first waits as [`Self::recv_waiting_to`] does, the rest are taken only
    /// where queued already. `told`: each is told with its arrival, else with none. The provided
    /// form takes one, into the first slot.
    #[cfg(feature = "group-rx-burst")]
    fn recv_burst(
        &mut self,
        buf: &mut [u8],
        width: usize,
        wait: bool,
        told: bool,
        mut each: impl FnMut(usize, Arrival),
    ) -> Result<usize, Self::Error> {
        let _ = told;
        let Some(slot) = buf.get_mut(..width) else {
            return Ok(0);
        };
        let one = if wait {
            self.recv_waiting_to(slot)?
        } else {
            self.try_recv_to(slot)?
        };
        Ok(one.map_or(0, |arrival| {
            each(0, arrival);
            1
        }))
    }

    /// Make a receive that passes no flag of its own wait, for at most the socket's receive
    /// timeout, where [`Self::make_nonblocking`] made it return at once; a receive that asks not
    /// to wait still does not. `true` when the socket took it. The provided form takes none, and
    /// a socket that does not is never waited on in its receive.
    #[cfg(feature = "host-multicast")]
    fn make_receive_wait(&self) -> bool {
        false
    }

    wz_runtime_coop::with_heap_link_seams! {
        /// The number the host knows this socket by, by which a group's receive half reaches the
        /// socket its link sends from. `None`, the provided answer, for a socket of no host.
        #[cfg(feature = "host-multicast")]
        fn number(&self) -> Option<SocketNumber> {
            None
        }

        /// Whether the host puts a socket under the number of another ([`Self::take_number`]).
        #[cfg(feature = "host-multicast")]
        const TAKES_NUMBERS: bool = false;

        /// Whether `error`, from a join of a group, says that the socket is a member of it on that
        /// interface already.
        #[cfg(all(feature = "host-multicast", any(windows, test)))]
        fn is_member_already(error: &Self::Error) -> bool {
            let _ = error;
            false
        }

        /// [`Self::set_multicast_interface`] of the socket the host knows by `number`.
        ///
        /// # Safety
        ///
        /// `number` is of a socket of this type that is open and stays so for the call.
        #[cfg(all(feature = "host-multicast", any(windows, test)))]
        unsafe fn leave_by(number: SocketNumber, interface: GroupInterface) -> Result<(), Self::Error> {
            let _ = (number, interface);
            Err(Self::interface_family())
        }

        /// Put this socket under `number`, in the place of the one there, which is closed, its mode
        /// of waiting kept: whoever sends, reads or waits by the number does so on this one from
        /// here on. A wait begun before is still on the one closed, and a set that held that one
        /// holds neither. `false`, the one there untouched, where the host refused.
        ///
        /// # Safety
        ///
        /// `number` is of a socket of this type that is open and stays so for the call.
        #[cfg(feature = "host-multicast")]
        unsafe fn take_number(self, number: SocketNumber) -> bool {
            let _ = number;
            false
        }
    }

    /// Whether this host's other members of a group observe what the socket sends, in the option
    /// of its family (`IP_MULTICAST_LOOP`, `IPV6_MULTICAST_LOOP`). Every POSIX build has it, the
    /// plan of a link applying the loopback policy in each.
    #[cfg(any(feature = "host-multicast", unix))]
    fn set_multicast_loopback(&self, on: bool) -> Result<(), Self::Error>;

    /// Have the host queue on this socket what `hears` says, in the place of what it was bound with
    /// ([`Self::bind_hearing`]), now that the link's send socket is made (`Hears::own`): `true` when
    /// the host took it. The provided form takes none, and a socket that does not leaves its
    /// receive to drop what that socket sent.
    #[cfg(feature = "group-own-source-filter")]
    fn hear(&self, hears: &Hears<'_>) -> bool {
        let _ = hears;
        false
    }

    /// Mark what the socket sends with the traffic class `class`, given as written and not shifted
    /// into the DSCP bits, in the option of its family (`IP_TOS`, `IPV6_TCLASS`): `Ok(false)`
    /// where the platform has no such option for the socket's family, and nothing was set.
    #[cfg(feature = "host-multicast")]
    fn set_traffic_class(&self, class: u32) -> Result<bool, Self::Error>;

    /// Whether `error`, from a send of a socket made non-blocking, says the socket had no room
    /// for the datagram (or a signal cut the call short): nothing was sent, and the same datagram
    /// may be offered again.
    fn found_no_room(error: &Self::Error) -> bool;

    /// Wait up to `timeout_us` microseconds for the socket to take another datagram: `true` once
    /// it will, or once it has failed, which the send that follows reports; `false` when the time
    /// is up first.
    fn wait_writable(&self, timeout_us: u64) -> bool;

    wz_runtime_coop::with_heap_link_seams! {
        /// What a thread other than the one that owns the socket waits on for the room
        /// [`Self::wait_writable`] waits for: the socket's handle, a value. `None` when the
        /// platform names none.
        #[cfg(feature = "host-multicast")]
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn>;

    }
}

/// A multicast group session's I/O over two sockets `S` of the host.
pub struct GroupSockets<S: MulticastSocket, const RX: usize> {
    /// The joined receiver, `None` once the session has released its link.
    ingress: Option<S>,
    /// The sender, on a port of its own.
    egress: Option<S>,
    /// The group and its port, where every datagram is sent.
    group: SocketAddr,
    rx: [u8; RX],
    /// The failure that ended the link, of the receiver or of the sender: the one carrier state
    /// both halves of the value answer by.
    failure: Option<S::Error>,
    /// How many datagrams the receiver cut to `rx`, which the group reads none of.
    cut: u32,
}

/// The wildcard address of `group`'s family on `port`: what a group's receiver and sender bind,
/// as upstream zenoh binds its group socket to the unspecified address of the group's family
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
/// `IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),`).
#[cfg(any(windows, test))]
fn wildcard(group: &SocketAddr, port: u16) -> SocketAddr {
    SocketAddr::new(unspecified_like(group.ip()), port)
}

/// The sender of a group: a socket on a port the system picks, bound to the unicast address its
/// datagrams leave `interface` from, as upstream's link binds its send socket
/// (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @ `let ucast_sock = Socket::new(domain, Type::DGRAM, Some(Protocol::UDP))`),
/// so the source of every datagram it sends is one the receiver can tell as its own. It sends with
/// the hop limit `hops` when one is stated and the system's own otherwise (no option is set then).
/// A routing that names no source for the group sends nothing either, and the sender then binds
/// the wildcard.
#[cfg(any(windows, test))]
fn sender<S: MulticastSocket>(
    group: &SocketAddr,
    interface: GroupInterface,
    hops: Option<u8>,
) -> Result<S, S::Error> {
    let probe = S::bind(&(), wildcard(group, 0))?;
    probe.set_multicast_interface(interface)?;
    let mut local = probe.source_toward(*group).unwrap_or(wildcard(group, 0));
    drop(probe);
    local.set_port(0);
    let egress = S::bind(&(), local)?;
    egress.set_multicast_interface(interface)?;
    if let Some(hops) = hops {
        egress.set_multicast_hops(hops)?;
    }
    Ok(egress)
}

impl<S: MulticastSocket, const RX: usize> GroupSockets<S, RX> {
    /// Join `group` (an IPv4 or an IPv6 group, and its port) on `interface`, which is also the one
    /// the node sends out of ([`GroupInterface::Routing`]: the one the system's routing picks for
    /// the group). `hops` is the hop limit of what it sends when one is stated; `None` leaves the
    /// system's own (1: one subnet), as zenoh sets `IP_MULTICAST_TTL` only when its endpoint
    /// states `ttl` (`io/zenoh-links/zenoh-link-udp/src/multicast.rs` @
    /// `if let Some(ttl_str) = config.get(UDP_MULTICAST_TTL)`). A stated `ttl` is applied to an
    /// IPv6 group too (`IPV6_MULTICAST_HOPS`), where zenoh 1.10.2 only warns that it cannot, as
    /// the AP's group socket does (`wz_host_net::multicast`). An IPv4 group is joined with IGMP,
    /// an IPv6 one with MLD, each on sockets of the group's family. An interface named in the other
    /// family is [`MulticastSocket::interface_family`], before a socket is opened.
    #[cfg(any(windows, test))]
    pub fn join(
        group: SocketAddr,
        interface: GroupInterface,
        hops: Option<u8>,
    ) -> Result<Self, S::Error> {
        if !interface.names_for(&group) {
            return Err(S::interface_family());
        }
        let ingress = S::bind_shared(wildcard(&group, group.port()))?;
        ingress.join_group(group.ip(), interface)?;
        let egress = sender::<S>(&group, interface, hops)?;
        Ok(Self {
            ingress: Some(ingress),
            egress: Some(egress),
            group,
            rx: [0; RX],
            failure: None,
            cut: 0,
        })
    }

    /// The group and port this transport sends to and receives on.
    pub fn group(&self) -> SocketAddr {
        self.group
    }

    /// The port of the sender: the source every peer sees this member's datagrams from.
    pub fn sender_port(&self) -> Option<u16> {
        self.egress.as_ref().map(|socket| socket.local().port())
    }

    /// The failure that ended the link, if one has: a receive that failed, or a send the socket
    /// refused for good. The seam the loop reads returns a datagram or nothing, and a failed socket
    /// must not read as a quiet group.
    pub fn failure(&self) -> Option<S::Error> {
        self.failure
    }

    /// How many datagrams were longer than the receive array, which the socket cut to it and the
    /// group read none of.
    pub fn cut(&self) -> u32 {
        self.cut
    }
}

#[cfg(test)]
impl<S: MulticastSocket, const RX: usize> GroupSockets<S, RX> {
    /// A transport made as [`Self::join`] makes it but for the membership, which is the one step
    /// that needs a multicast route on the host: what the rest of the transport does is the same
    /// whether or not the group was joined. Its port is the one the system gave the receiver.
    pub(crate) fn unjoined(group: SocketAddr, hops: Option<u8>) -> Result<Self, S::Error> {
        let ingress = S::bind_shared(wildcard(&group, 0))?;
        let egress = sender::<S>(&group, GroupInterface::Routing, hops)?;
        Ok(Self {
            group: SocketAddr::new(group.ip(), ingress.local().port()),
            ingress: Some(ingress),
            egress: Some(egress),
            rx: [0; RX],
            failure: None,
            cut: 0,
        })
    }
}

/// A host's group transport laid from a link's one plan: the joined socket and the sender
/// [`crate::multicast::lay_link`] made, aimed at the group they were laid for. Its interface is the
/// plan's, as zenoh-pico's POSIX link joins and sends on the one interface it names
/// (`vendor/zenoh-pico/src/link/transport/udp/udp_multicast_posix.c` @
/// `static unsigned int __get_ip_from_iface(`), and zenoh's joins and sends on the first the host
/// names where the locator names none.
#[cfg(any(feature = "host-multicast", unix))]
impl<S: MulticastSocket, const RX: usize> GroupSockets<S, RX> {
    /// The transport of `link`'s two sockets, receiving into an array of `RX` bytes.
    pub fn laid(link: crate::multicast::LinkSockets<S>) -> Self {
        Self {
            ingress: Some(link.read),
            egress: Some(link.write),
            group: link.group,
            rx: [0; RX],
            failure: None,
            cut: 0,
        }
    }
}

/// The POSIX kernels' socket as a group's member: `SO_REUSEADDR` and `SO_REUSEPORT` on the
/// receiver, IGMP (`IP_ADD_MEMBERSHIP`) and MLD (`IPV6_JOIN_GROUP`) for the join.
#[cfg(unix)]
impl MulticastSocket for PosixUdpSocket {
    fn bind_shared(at: SocketAddr) -> Result<Self, PosixNetError> {
        PosixUdpSocket::bind_shared(at)
    }

    fn join_group(&self, group: IpAddr, interface: GroupInterface) -> Result<(), PosixNetError> {
        PosixUdpSocket::join_group(self, group, interface)
    }

    fn set_multicast_interface(&self, interface: GroupInterface) -> Result<(), PosixNetError> {
        PosixUdpSocket::set_multicast_interface(self, interface)
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    fn bind_hearing(at: SocketAddr, hears: &Hears<'_>) -> Result<Self, PosixNetError> {
        PosixUdpSocket::bind_hearing(at, hears)
    }

    #[cfg(all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android")
    ))]
    const HEARS_ITS_OWN: bool = true;

    fn set_multicast_hops(&self, hops: u8) -> Result<(), PosixNetError> {
        PosixUdpSocket::set_multicast_hops(self, hops)
    }

    fn source_toward(&self, to: SocketAddr) -> Result<SocketAddr, PosixNetError> {
        PosixUdpSocket::source_toward(self, to)
    }

    fn interface_family() -> PosixNetError {
        PosixNetError::InterfaceFamily
    }

    fn make_nonblocking(&self) -> Result<(), PosixNetError> {
        PosixUdpSocket::make_nonblocking(self)
    }

    #[cfg(feature = "host-multicast")]
    fn ask_receive_buffer(&self, bytes: u32) {
        PosixUdpSocket::ask_receive_buffer(self, bytes);
    }

    #[cfg(all(
        feature = "group-destinations",
        any(target_os = "linux", target_os = "android", target_os = "macos")
    ))]
    const GIVES_DESTINATION: bool = true;

    // `inet6_mc_check` compares the group's address with the socket's memberships and not the
    // interface the datagram came by, whatever `IPV6_MULTICAST_ALL` says, where the IPv4
    // `ip_mc_sf_allow` compares both.
    #[cfg(all(
        feature = "host-multicast",
        any(target_os = "linux", target_os = "android")
    ))]
    const OWN_GROUPS_BY_ARRIVAL: bool = true;

    #[cfg(any(
        all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android")
        ),
        all(feature = "group-destinations", target_os = "macos")
    ))]
    fn receive_destination(&self) -> Result<(), PosixNetError> {
        PosixUdpSocket::receive_destination(self)
    }

    #[cfg(any(
        all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android")
        ),
        all(feature = "group-destinations", target_os = "macos")
    ))]
    fn try_recv_to(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, PosixNetError> {
        self.receive_to(buf, false)
    }

    // A receive that passes no flag waits for the socket's receive timeout, as `recv_waiting`'s.
    #[cfg(any(
        all(
            feature = "host-multicast",
            any(target_os = "linux", target_os = "android")
        ),
        all(feature = "group-destinations", target_os = "macos")
    ))]
    fn recv_waiting_to(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, PosixNetError> {
        self.receive_to(buf, true)
    }

    #[cfg(all(
        feature = "group-rx-burst",
        any(target_os = "linux", target_os = "android")
    ))]
    const RECEIVES_BURSTS: bool = true;

    #[cfg(all(
        feature = "group-rx-burst",
        any(target_os = "linux", target_os = "android")
    ))]
    fn recv_burst(
        &mut self,
        buf: &mut [u8],
        width: usize,
        wait: bool,
        told: bool,
        each: impl FnMut(usize, Arrival),
    ) -> Result<usize, PosixNetError> {
        self.receive_burst(buf, width, wait, told, each)
    }

    // A receive that asks not to wait passes `MSG_DONTWAIT`, which holds whatever the socket's
    // mode, so only the receive that passes no flag waits.
    #[cfg(all(feature = "host-multicast", unix))]
    fn make_receive_wait(&self) -> bool {
        PosixUdpSocket::make_receive_wait(self)
    }

    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "host-multicast")]
        fn number(&self) -> Option<SocketNumber> {
            Some(PosixUdpSocket::number(self))
        }

        #[cfg(feature = "host-multicast")]
        const TAKES_NUMBERS: bool = true;

        #[cfg(feature = "host-multicast")]
        unsafe fn take_number(self, number: SocketNumber) -> bool {
            // SAFETY: the caller's.
            unsafe { PosixUdpSocket::take_number(self, number) }
        }
    }

    fn set_multicast_loopback(&self, on: bool) -> Result<(), PosixNetError> {
        PosixUdpSocket::set_multicast_loopback(self, on)
    }

    #[cfg(all(
        feature = "group-own-source-filter",
        any(target_os = "linux", target_os = "android")
    ))]
    fn hear(&self, hears: &Hears<'_>) -> bool {
        PosixUdpSocket::hear(self, hears)
    }

    #[cfg(feature = "host-multicast")]
    fn set_traffic_class(&self, class: u32) -> Result<bool, PosixNetError> {
        PosixUdpSocket::set_traffic_class(self, class)
    }

    // `EWOULDBLOCK` is `EAGAIN` on every POSIX kernel this crate is built for.
    fn found_no_room(error: &PosixNetError) -> bool {
        matches!(error, PosixNetError::Send(sent, errno)
            if *sent < 0 && matches!(*errno, libc::EAGAIN | libc::EINTR))
    }

    fn wait_writable(&self, timeout_us: u64) -> bool {
        PosixUdpSocket::wait_writable(self, timeout_us)
    }

    wz_runtime_coop::with_heap_link_seams! {
        #[cfg(feature = "host-multicast")]
        fn room_wait(&self) -> Option<wz_runtime_coop::session_drive::WaitOn> {
            PosixUdpSocket::room_wait(self)
        }

    }
}

/// The POSIX kernels' socket in a scouting window's wait: a `pollfd` of the set `poll` is handed.
#[cfg(all(unix, feature = "host-multicast"))]
impl crate::scouting::ReadableAmong for PosixUdpSocket {
    type Entry = libc::pollfd;

    fn readable_entry(&self) -> libc::pollfd {
        PosixUdpSocket::readable_entry(self)
    }

    fn wait_readable_among(set: &mut [libc::pollfd], timeout_ms: core::ffi::c_int) {
        PosixUdpSocket::wait_readable_among(set, timeout_ms)
    }

    fn ignore_entry(entry: &mut libc::pollfd) {
        PosixUdpSocket::ignore_entry(entry)
    }

    fn try_recv_told(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, PosixNetError> {
        MulticastSocket::try_recv_scouted(self, buf)
    }
}

impl<S: MulticastSocket, const RX: usize> GroupTransport for GroupSockets<S, RX> {
    fn open(&mut self) -> bool {
        self.ingress.is_some() && self.egress.is_some()
    }

    fn close(&mut self) {
        // Closing the receiver is leaving the group.
        self.ingress = None;
        self.egress = None;
    }

    fn service(&self) {
        // The system runs the stack: all this thread owes it is the wait, which a datagram cuts
        // short and which is a tick otherwise, so a node holding sessions beside this one does
        // not wait on the group for longer than it would on a stream.
        if let Some(socket) = &self.ingress {
            socket.wait_readable(SERVICE_WAIT_MS);
        }
    }

    /// A host has no carrier to read here; what ends a group is one of its sockets failing. An
    /// interface that went away leaves the receiver silent on a POSIX kernel, and the sender's
    /// next send is refused (`ENODEV`, `ENETUNREACH`): that send ends the link, as upstream's
    /// link ends at a failed write as at a failed read (`io/zenoh-transport/src/multicast/link.rs`
    /// @ `tracing::debug!("TX task failed: {}", e);`).
    fn carrier_up(&self) -> bool {
        self.failure.is_none()
    }

    // A sleep of the host, which a paced group's sender waits out its gap with.
    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        crate::hold_for(timeout_us)
    }

    fn send_to_group(&mut self, datagram: &[u8]) {
        // Best-effort, as the trait says: multicast UDP has no acknowledgement and the next
        // cadence retries.
        let _ = self.try_send_to_group(datagram);
    }

    fn try_send_to_group(&mut self, datagram: &[u8]) -> GroupSend {
        let Some(socket) = &self.egress else {
            return GroupSend::Failed;
        };
        match socket.send_to(self.group, datagram) {
            Ok(()) => GroupSend::Sent,
            Err(e) if S::found_no_room(&e) => GroupSend::Full,
            // A refusal that loses the datagram alone, as the one table of refused datagram sends
            // reads it.
            Err(e) if S::lost_datagram(&e).is_some() => GroupSend::Failed,
            Err(e) => {
                wz_session_core::diag_warn!(
                    "group {}: its socket refused a send for good, which ends the link: {}",
                    wz_session_core::text_out::AddrText(self.group),
                    CallText(e)
                );
                self.failure = Some(e);
                GroupSend::Lost
            }
        }
    }

    fn wait_for_room(&self, timeout_us: u64) -> bool {
        match &self.egress {
            Some(socket) => socket.wait_writable(timeout_us),
            // Released: the send that follows fails.
            None => true,
        }
    }

    fn recv_with(&mut self, f: &mut dyn FnMut(&[u8], SocketAddr)) -> bool {
        let Some(socket) = &mut self.ingress else {
            return false;
        };
        // What the sender sends comes back on the receiver while the loopback is on, and is
        // dropped here.
        let own = self.egress.as_ref().map(DatagramSocket::local);
        loop {
            match socket.try_recv(&mut self.rx) {
                Ok(Some(got)) if got.cut => self.cut = self.cut.saturating_add(1),
                Ok(Some(got)) if own.is_some_and(|own| sent_by_own(own, got.from)) => {}
                Ok(Some(got)) => {
                    f(&self.rx[..got.len], got.from);
                    return true;
                }
                Ok(None) => return false,
                Err(e) => {
                    self.failure = Some(e);
                    return false;
                }
            }
        }
    }

    // The sender, while the group holds it.
    fn source_addr(&self) -> Option<SocketAddr> {
        self.egress.as_ref().map(DatagramSocket::local)
    }

    // The host's sockets share one walk of its NICs, which the sender asks while the group holds
    // it; a group that let its link go cannot say.
    fn interfaces_of(&self, address: IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        self.egress
            .as_ref()
            .is_some_and(|socket| socket.interfaces_of(address, each))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use core::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    use wz_codegen_build::{enter_network, libtest_name, NetworkRun};
    const GROUP: [u8; 4] = [239, 255, 77, 3];

    /// An IPv6 group of site-local scope, unassigned: one no test host uses for anything else.
    const GROUP_V6: Ipv6Addr = Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0x7a, 0x7703);

    /// The wildcard IPv4 address on `port`.
    fn any_v4(port: u16) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port)
    }

    fn get_int(fd: core::ffi::c_int, level: core::ffi::c_int, name: core::ffi::c_int) -> i32 {
        let mut value: core::ffi::c_int = -1;
        let mut len = core::mem::size_of::<core::ffi::c_int>() as libc::socklen_t;
        // SAFETY: `value` and `len` are live and writable, and `len` is `value`'s size.
        let rc = unsafe {
            libc::getsockopt(
                fd,
                level,
                name,
                (&mut value as *mut core::ffi::c_int).cast(),
                &mut len,
            )
        };
        assert_eq!(rc, 0);
        value
    }

    /// A socket call's failure is written by its call and its code, the text the derived `Debug`
    /// writes of an error of one code, and by its call alone where it left none: every variant's
    /// call is the name `Debug` gives it. Turned red by a call named otherwise than its variant,
    /// a code dropped or one written of a variant that left none.
    #[test]
    fn a_failed_call_is_written_by_its_call_and_its_code() {
        let every = [
            PosixNetError::Socket(1),
            PosixNetError::ReceiveTimeout(1),
            PosixNetError::Bind(1),
            PosixNetError::NonBlocking(1),
            PosixNetError::ReuseAddr(1),
            PosixNetError::ReusePort(1),
            PosixNetError::Membership(1),
            PosixNetError::InterfaceFamily,
            PosixNetError::MulticastOption(1),
            PosixNetError::Listen(1),
            PosixNetError::SockName(1),
            PosixNetError::NoInterface,
            PosixNetError::Send(-1, 2),
            PosixNetError::Poll(1),
            PosixNetError::Recv(1),
            PosixNetError::Connect(1),
            PosixNetError::NoDelay(1),
            PosixNetError::PeerName(1),
            PosixNetError::Write(1),
            PosixNetError::Buffer(1),
            PosixNetError::KeepAlive(1),
            PosixNetError::BindDevice(1),
        ];
        for failure in every {
            let debug = std::format!("{failure:?}");
            let text = std::format!("{}", CallText(failure));
            assert!(
                debug.starts_with(failure.call()),
                "{debug} named {}",
                failure.call()
            );
            let rest = &debug[failure.call().len()..];
            assert!(rest.is_empty() || rest.starts_with('('), "{debug}");
            match failure.code() {
                Some(code) => assert_eq!(text, std::format!("{}({code})", failure.call())),
                None => assert_eq!(text, failure.call()),
            }
        }
        assert_eq!(
            std::format!("{}", CallText(PosixNetError::Bind(98))),
            "Bind(98)"
        );
        assert_eq!(
            std::format!("{}", CallText(PosixNetError::Send(-1, 7))),
            "Send(7)"
        );
        assert_eq!(
            std::format!("{}", CallText(PosixNetError::InterfaceFamily)),
            "InterfaceFamily"
        );
    }

    #[test]
    fn two_receivers_may_share_the_groups_port() {
        // The members of one host all bind the group's port; without the two reuse options the
        // second bind is refused.
        let first = PosixUdpSocket::bind_shared(any_v4(0)).expect("a first receiver");
        let port = first.local().port();
        PosixUdpSocket::bind_shared(any_v4(port)).expect("a second receiver on the same port");
        match PosixUdpSocket::bind(any_v4(port)) {
            Err(PosixNetError::Bind(e)) => assert_eq!(e, libc::EADDRINUSE),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("a plain bind took a port a shared one holds"),
        }
    }

    #[test]
    fn a_group_that_is_not_one_is_not_joined() {
        // A unicast address is no group: the kernel refuses the membership, and the transport
        // does not come up half-made.
        let unicast = SocketAddr::from(([10, 0, 0, 1], 0));
        match GroupSockets::<PosixUdpSocket, 64>::join(unicast, GroupInterface::Routing, None) {
            Err(PosixNetError::Membership(e)) => assert_eq!(e, libc::EINVAL),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("joined a unicast address"),
        }
        // The same for an IPv6 unicast address, which MLD refuses as IGMP does an IPv4 one.
        let unicast = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
        match GroupSockets::<PosixUdpSocket, 64>::join(unicast, GroupInterface::Routing, None) {
            Err(PosixNetError::Membership(e)) => assert_eq!(e, libc::EINVAL),
            Err(other) => panic!("a different error: {other:?}"),
            Ok(_) => panic!("joined a unicast address"),
        }
    }

    /// An interface named in the other family than the group's is refused before a socket opens.
    #[test]
    fn a_group_given_an_interface_of_the_other_family_is_refused_before_any_socket() {
        let v6 = SocketAddr::from((GROUP_V6, 0));
        let v4 = SocketAddr::from((GROUP, 0));
        for (group, interface) in [
            (v6, GroupInterface::V4(Ipv4Addr::LOCALHOST)),
            (v4, GroupInterface::Index(1)),
        ] {
            assert!(matches!(
                GroupSockets::<PosixUdpSocket, 64>::join(group, interface, None),
                Err(PosixNetError::InterfaceFamily)
            ));
        }
    }

    /// The shared helper at this module's size: a transport made as `join` makes it but for the
    /// membership.
    fn unjoined(group: SocketAddr, hops: Option<u8>) -> GroupSockets<PosixUdpSocket, 64> {
        GroupSockets::<PosixUdpSocket, 64>::unjoined(group, hops).expect("an unjoined transport")
    }

    /// A transport laid from a link's plan holds the two sockets the plan laid and the group they
    /// were laid for: open, aimed at the group on the joined socket's port, sending from the link's
    /// sender, and let go of as a whole. Turned red by a transport that opens sockets of its own,
    /// or aims at another group or port.
    #[test]
    fn a_transport_laid_from_its_links_plan_holds_the_links_sockets() {
        // The plan joins the group on the host's interface, which takes a multicast route the
        // host need not have: the network made for it has one.
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_transport_laid_from_its_links_plan_holds_the_links_sockets),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        let link = crate::multicast::lay_link::<PosixUdpSocket>(
            IpAddr::from(GROUP),
            0,
            &crate::multicast::SocketConfig::default(),
        )
        .expect("a link laid on the host's interface");
        let (read, write, group) = (link.read.local(), link.write.local(), link.group);
        let mut transport = GroupSockets::<PosixUdpSocket, 64>::laid(link);
        assert!(transport.open());
        assert_eq!(transport.group(), group);
        assert_eq!(group, SocketAddr::new(IpAddr::from(GROUP), read.port()));
        assert_eq!(transport.sender_port(), Some(write.port()));
        transport.close();
        assert!(!transport.open());
    }

    /// An IPv6 group's sockets are of its family, and its hop limit is the IPv6 option's.
    #[test]
    fn an_ipv6_groups_sockets_are_of_its_family_with_the_hop_limit_asked_for() {
        let transport = unjoined(SocketAddr::from((GROUP_V6, 0)), Some(3));
        let ingress = transport.ingress.as_ref().expect("a receiver");
        let egress = transport.egress.as_ref().expect("a sender");
        assert!(ingress.local().is_ipv6() && egress.local().is_ipv6());
        assert_eq!(
            get_int(egress.fd(), libc::IPPROTO_IPV6, libc::IPV6_MULTICAST_HOPS),
            3
        );
    }

    /// A group that states no hop limit leaves the option where the kernel left it, on either
    /// family: the sender reads what a socket nobody set reads, as zenoh's does when its endpoint
    /// states no `ttl`.
    #[test]
    fn a_group_that_states_no_hop_limit_leaves_the_kernels_own() {
        for (group, level, name) in [
            (
                SocketAddr::from((GROUP, 0)),
                libc::IPPROTO_IP,
                libc::IP_MULTICAST_TTL,
            ),
            (
                SocketAddr::from((GROUP_V6, 0)),
                libc::IPPROTO_IPV6,
                libc::IPV6_MULTICAST_HOPS,
            ),
        ] {
            let untouched = PosixUdpSocket::bind(wildcard(&group, 0)).expect("a socket nobody set");
            let kernels = get_int(untouched.fd(), level, name);
            let transport = unjoined(group, None);
            let egress = transport.egress.as_ref().expect("a sender");
            assert_eq!(get_int(egress.fd(), level, name), kernels, "{group}");
        }
    }

    #[test]
    fn the_sender_has_a_port_of_its_own_and_the_hop_limit_asked_for() {
        let a = unjoined(SocketAddr::from((GROUP, 0)), Some(5));
        let b = unjoined(SocketAddr::from((GROUP, 0)), Some(1));
        assert_ne!(
            a.sender_port(),
            b.sender_port(),
            "two members of one host are told apart by their sender's port"
        );
        assert_ne!(
            a.sender_port(),
            Some(a.group().port()),
            "a member does not send from the group's port"
        );
        let egress = a.egress.as_ref().expect("a sender");
        assert_eq!(
            get_int(egress.fd(), libc::IPPROTO_IP, libc::IP_MULTICAST_TTL),
            5
        );
        let other = b.egress.as_ref().expect("a sender");
        assert_eq!(
            get_int(other.fd(), libc::IPPROTO_IP, libc::IP_MULTICAST_TTL),
            1
        );
    }

    /// A sender binds the address its datagrams leave from, which the routing names on a socket
    /// connected toward the group: the loopback address for a destination on the loopback. A
    /// wildcard sender would name no source its datagrams carry.
    #[test]
    fn the_sender_binds_the_source_its_datagrams_leave_from() {
        let toward = SocketAddr::from((Ipv4Addr::LOCALHOST, 9));
        let egress =
            sender::<PosixUdpSocket>(&toward, GroupInterface::Routing, None).expect("a sender");
        assert_eq!(egress.local().ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_ne!(egress.local().port(), 0);
    }

    /// What the group's own sender sends comes back on its receiver while the loopback is on, and
    /// a receive drops it and reads on to a member's datagram in the same call. The CONTROL is the
    /// member's datagram, taken with its source.
    #[test]
    fn a_group_drops_what_its_own_sender_sent() {
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let ingress = PosixUdpSocket::bind(loopback).expect("a receiver");
        let egress = PosixUdpSocket::bind(loopback).expect("a sender");
        let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
        let group = ingress.local();
        let mut transport = GroupSockets::<PosixUdpSocket, 64> {
            ingress: Some(ingress),
            egress: Some(egress),
            group,
            rx: [0; 64],
            failure: None,
            cut: 0,
        };
        transport.send_to_group(b"own");
        member.send_to(group, b"member").expect("sent");
        let mut seen = None;
        for _ in 0..100_000 {
            if transport.recv_with(&mut |bytes, src| seen = Some((bytes.to_vec(), src))) {
                break;
            }
        }
        assert_eq!(
            seen,
            Some((b"member".to_vec(), member.local())),
            "the member's datagram, past the one its own sender sent"
        );
        assert!(!transport.recv_with(&mut |_, _| panic!("its own datagram was dropped")));
    }

    /// A member's datagram longer than the receive array is cut by the socket, counted as cut and
    /// lent to nobody; the receive reads on to the next member's datagram in the same call. The
    /// CONTROL is that next datagram, lent whole with its source. Turned red by a receive that
    /// lends the head of a cut datagram, or that counts it as anything else.
    #[test]
    fn a_group_reads_none_of_a_datagram_longer_than_its_array() {
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let ingress = PosixUdpSocket::bind(loopback).expect("a receiver");
        let egress = PosixUdpSocket::bind(loopback).expect("a sender");
        let member = PosixUdpSocket::bind(loopback).expect("a member's socket");
        let group = ingress.local();
        let mut transport = GroupSockets::<PosixUdpSocket, 8> {
            ingress: Some(ingress),
            egress: Some(egress),
            group,
            rx: [0; 8],
            failure: None,
            cut: 0,
        };
        member.send_to(group, b"longer than eight").expect("sent");
        member.send_to(group, b"member").expect("sent");
        let mut seen = None;
        for _ in 0..100_000 {
            if transport.recv_with(&mut |bytes, src| seen = Some((bytes.to_vec(), src))) {
                break;
            }
        }
        assert_eq!(
            seen,
            Some((b"member".to_vec(), member.local())),
            "CONTROL: the next datagram, past the cut one"
        );
        assert_eq!(transport.cut(), 1, "the cut one is counted as cut");
        assert!(
            transport.failure().is_none(),
            "a cut datagram is no failure"
        );
    }

    /// A send the sender refuses for good ends the link: the carrier reads down, and the failure
    /// is the send's. A datagram refused as longer than the socket sends, or by the host for a
    /// reason of its own (one to the broadcast address from a socket that did not ask to
    /// broadcast, `EACCES`), is lost alone (the CONTROL), and the carrier stays up. The refusal for
    /// good is that of a socket that has ended (`datagram_loss::end_socket`). Turned red by a
    /// `send_to_group` that drops its send's error, or one that ends the link at a refusal the
    /// table reads as the datagram's loss alone.
    #[test]
    fn a_send_the_sender_refuses_for_good_ends_the_group() {
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let ingress = PosixUdpSocket::bind(loopback).expect("a receiver");
        let egress = PosixUdpSocket::bind(loopback).expect("a sender");
        let group = ingress.local();
        let mut transport = GroupSockets::<PosixUdpSocket, 64> {
            ingress: Some(ingress),
            egress: Some(egress),
            group,
            rx: [0; 64],
            failure: None,
            cut: 0,
        };
        transport.send_to_group(&std::vec![0u8; 65_508]);
        assert!(
            transport.carrier_up() && transport.failure().is_none(),
            "CONTROL: a datagram too long is lost alone"
        );
        transport.group = SocketAddr::from((Ipv4Addr::BROADCAST, group.port()));
        transport.send_to_group(b"refused");
        assert!(
            transport.carrier_up() && transport.failure().is_none(),
            "CONTROL: a datagram the host refuses is lost alone"
        );
        crate::datagram_loss::end_socket(transport.egress.as_ref().expect("a sender"));
        transport.send_to_group(b"ended");
        assert!(
            !transport.carrier_up(),
            "a send refused for good ends the link"
        );
        assert!(
            matches!(transport.failure(), Some(PosixNetError::Send(_, code)) if code == libc::ENOTSOCK),
            "{:?}",
            transport.failure()
        );
    }

    /// The NICs `ask` names, each as named, or `None` where it could not say.
    fn named(
        ask: impl FnOnce(&mut dyn FnMut(&str)) -> bool,
    ) -> Option<std::vec::Vec<std::string::String>> {
        let mut names = std::vec::Vec::new();
        let answered = ask(&mut |name: &str| names.push(std::string::String::from(name)));
        answered.then_some(names)
    }

    /// A group names the NICs that hold an address as the host's sockets name them, while it holds
    /// its sender, and cannot say once it let its link go. The CONTROL is a socket of the host's
    /// asked the same, which names the loopback's NIC. Turned red by a transport that leaves the
    /// call to the provided answer.
    #[test]
    fn a_group_of_two_sockets_names_the_nics_of_an_address_as_the_hosts_sockets_do() {
        let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let ingress = PosixUdpSocket::bind(loopback).expect("a receiver");
        let egress = PosixUdpSocket::bind(loopback).expect("a sender");
        let control = PosixUdpSocket::bind(loopback).expect("a socket of the host's");
        let group = ingress.local();
        let mut transport = GroupSockets::<PosixUdpSocket, 64> {
            ingress: Some(ingress),
            egress: Some(egress),
            group,
            rx: [0; 64],
            failure: None,
            cut: 0,
        };
        let address = IpAddr::V4(Ipv4Addr::LOCALHOST);
        let host = named(|each| control.interfaces_of(address, each));
        assert!(
            host.as_ref().is_some_and(|names| !names.is_empty()),
            "the host names the loopback's NIC: {host:?}"
        );
        assert_eq!(named(|each| transport.interfaces_of(address, each)), host);
        transport.close();
        assert_eq!(
            named(|each| transport.interfaces_of(address, each)),
            None,
            "a group that let its link go"
        );
    }

    #[test]
    fn a_released_transport_sends_and_receives_nothing_and_does_not_open_again() {
        let mut transport = unjoined(SocketAddr::from((GROUP, 0)), None);
        assert!(transport.open());
        transport.close();
        assert!(!transport.open());
        transport.send_to_group(b"x");
        assert!(!transport.recv_with(&mut |_, _| panic!("a datagram from a closed group")));
        assert!(
            transport.carrier_up(),
            "a released link is not a failed one"
        );
    }

    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_datagram_one_member_sends_reaches_another_with_the_senders_own_port() {
        if enter_network(
            "multicast-loopback",
            &libtest_name!(a_datagram_one_member_sends_reaches_another_with_the_senders_own_port),
            &[],
        ) == NetworkRun::RanInChild
        {
            return;
        }
        // Both members bind the same port (the second only because both are shared) and the group
        // has a loopback: a member hears its own and every other's.
        let probe = PosixUdpSocket::bind_shared(any_v4(0)).expect("a port");
        let port = probe.local().port();
        let group = SocketAddr::from((GROUP, port));
        let mut a = GroupSockets::<PosixUdpSocket, 256>::join(group, GroupInterface::Routing, None)
            .expect("member a");
        let mut b = GroupSockets::<PosixUdpSocket, 256>::join(group, GroupInterface::Routing, None)
            .expect("member b");
        let a_port = a.sender_port().expect("a sender");
        a.send_to_group(b"hello group");
        let mut seen = None;
        for _ in 0..200 {
            b.service();
            if b.recv_with(&mut |bytes, src| seen = Some((bytes.to_vec(), src))) {
                break;
            }
        }
        let (bytes, src) = seen.expect("the datagram reached the other member");
        assert_eq!(bytes, b"hello group");
        assert_eq!(
            src.port(),
            a_port,
            "the source names the member that sent it"
        );
    }
}
