// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A scouting window's sockets on a host: one ASK socket pinned to each interface that can carry
//! multicast and, with `scout-group-socket`, the socket joined to the scouting group, written once
//! over either host's sockets ([`MulticastSocket`]).
//!
//! The Scout leaves by an ask socket pinned to each interface, and the Hello comes back to the
//! socket the Scout left from, because both references' responders reply unicast to the asker:
//! zenoh-pico opens a link per interface when its config names none
//! (`vendor/zenoh-pico/src/session/scout.c` @
//! `_z_udp_unicast_interface_iterator_next(&iter)`), and reads on those links alone.
//!
//! The group socket (joined, bound on the group port) is a RECEIVE member beside them and not a
//! condition of the window, a behaviour zenoh-pico does not have, so a window opens it only under
//! the session's `scout-group-socket` policy: it hears a Hello sent to the group rather than to
//! the asker, and a host that lists no interface asks on it alone, as a floor. A window whose
//! group socket cannot be bound goes on with the ask sockets. With the policy off, or without the
//! switch, a window has its ask sockets alone, and one with none has no member and ends at once,
//! as zenoh-pico's scout fails with no link (`vendor/zenoh-pico/src/session/scout.c` @
//! `return _z_scout_links_size(&scout->_links) > 0 ? _Z_RES_OK : _Z_ERR_TRANSPORT_OPEN_FAILED;`).
//!
//! A Scout is sent when AT LEAST ONE ask socket sent it (pico's rule, `scout.c` @
//! `return sent ? _Z_RES_OK : _Z_ERR_TRANSPORT_TX_FAILED;`): a node with one dead interface among
//! four must still discover. The rules of the window itself (what a Scout says, which datagrams
//! answer it, when it is over) are the session's, pumped over these sockets by the engine.

use core::ffi::c_int;
use core::net::{IpAddr, SocketAddr};

use wz_runtime_coop::udp_link::{DatagramSocket, ReadDatagram};
use wz_session_core::bounded::{BoundedVec, Static};
use wz_session_core::caps::MAX_SCOUT_INTERFACES;
use wz_session_core::text_out::AddrText;

use crate::group::{Arrival, CallFailure, CallText, MulticastSocket};
use crate::interfaces::MulticastInterface;
use crate::multicast::{bind_scout_asker, Destinations};
#[cfg(feature = "scout-group-socket")]
use crate::multicast::{bind_scout_group, ScoutGroupSocket};

/// One socket of a window: where it reads, where the Scout goes from it, and whether it asks.
pub struct ScoutMember<S> {
    socket: S,
    /// Where the Scout is written from this member: the group, or in a test the responder.
    peer: SocketAddr,
    /// Whether the Scout is written from it: every ask member does, and the group's socket only
    /// when the window has no ask member.
    #[cfg(feature = "scout-group-socket")]
    asks: bool,
    /// The datagrams the window keeps of those the socket is handed: every one an ask member is
    /// sent, and the group's alone of what the group's socket is handed.
    keeps: Destinations,
    /// A read of the socket failed: the window reads it no more, and its entry of the set is out
    /// of the waits.
    lost: bool,
}

impl<S> ScoutMember<S> {
    /// An ask member reading `socket`, which writes its Scout to `peer`.
    pub fn new(socket: S, peer: SocketAddr) -> Self {
        Self {
            socket,
            peer,
            #[cfg(feature = "scout-group-socket")]
            asks: true,
            keeps: Destinations::unjudged(),
            lost: false,
        }
    }

    /// Whether the Scout is written from this member. A window without the group's socket holds
    /// ask members alone.
    fn asks(&self) -> bool {
        #[cfg(feature = "scout-group-socket")]
        {
            self.asks
        }
        #[cfg(not(feature = "scout-group-socket"))]
        {
            true
        }
    }
}

/// A host socket a window waits on among its other members for a datagram: an entry of a set made
/// once with the window's members, so a wait collects nothing.
pub trait ReadableAmong: DatagramSocket<Error: CallFailure> {
    /// The socket as an entry of the set: the system's poll entry for it.
    type Entry;
    /// The socket's entry, made when it joins the set.
    fn readable_entry(&self) -> Self::Entry;
    /// Wait up to `timeout_ms` milliseconds for any socket of `set` to have a datagram, returning
    /// at once when one has; with none to wait on, the time passes. A failed wait returns early:
    /// the read that follows finds what there is.
    fn wait_readable_among(set: &mut [Self::Entry], timeout_ms: c_int);
    /// Leave `entry` in the set but out of its waits: the socket of a member the window reads no
    /// more, whose error would otherwise end every wait at once.
    fn ignore_entry(entry: &mut Self::Entry);
    /// [`DatagramSocket::try_recv`], with what the host told of where the datagram was sent
    /// ([`MulticastSocket::try_recv_to`] on a host's socket), which a window keeps its group
    /// socket's datagrams by. The provided form tells nothing.
    fn try_recv_told(&mut self, buf: &mut [u8]) -> Result<Option<Arrival>, Self::Error> {
        Ok(self
            .try_recv(buf)?
            .map(|got| Arrival::untold(got.len, got.from, got.cut)))
    }
}

/// The rows a window holds its members in: one for each interface it asks on, and the group's
/// socket.
const MEMBER_ROWS: usize = MAX_SCOUT_INTERFACES + GROUP_ROWS;

/// The row the group's socket takes beside the ask members.
#[cfg(feature = "scout-group-socket")]
const GROUP_ROWS: usize = 1;
#[cfg(not(feature = "scout-group-socket"))]
const GROUP_ROWS: usize = 0;

/// The sockets a window holds, in rows of their own: as zenoh-pico's scout holds its links in a
/// vector of `Z_MAX_NUM_SCOUT_INTERFACES` (`vendor/zenoh-pico/src/session/scout.c` @
/// `#define _ZP_STATIC_VECTOR_TEMPLATE_SIZE Z_MAX_NUM_SCOUT_INTERFACES`), a window asks on at
/// most `MAX_SCOUT_INTERFACES` interfaces, and the interfaces past them are left out and counted.
/// A member that fails a read is read no more and its entry leaves the waits, where zenoh-pico logs
/// the failed link and reads it again: a socket in error is ready at every wait, and reading it
/// again would spin. The window goes on with the rest: one interface going down does not end a
/// window the others can still answer on.
pub struct ScoutMembers<S: ReadableAmong> {
    members: BoundedVec<ScoutMember<S>, MEMBER_ROWS, Static>,
    /// What the window waits on, one entry for each member and in the members' order: made with
    /// them, so a wait hands the set as it stands.
    readable: BoundedVec<S::Entry, MEMBER_ROWS, Static>,
    /// The ask members the bound left out.
    left_out: usize,
}

impl<S: MulticastSocket + ReadableAmong> ScoutMembers<S> {
    /// Open one ask socket for each of `interfaces`, up to the window's bound, and, when
    /// `on_group` (the session's `scout-group-socket` policy, which only a build with the switch
    /// can turn on), the group socket on `group:port` after them (`listening_on_group`); off, as
    /// zenoh-pico's scout, the window reads its ask sockets alone. An interface past the bound opens
    /// nothing and is counted ([`Self::left_out`]); a socket that cannot be opened is left out and
    /// the others stand. An ask socket leaves by its interface ([`bind_scout_asker`]).
    pub fn open(
        group: IpAddr,
        port: u16,
        interfaces: impl IntoIterator<Item = MulticastInterface>,
        on_group: bool,
    ) -> Self {
        let mut members = Self::empty();
        for interface in interfaces {
            members.open_asker(group, port, interface);
        }
        members.opened(group, port, on_group)
    }

    /// Open one more ask socket of the window, by `interface`, as [`Self::open`] opens each.
    ///
    /// Out of line: a window opens one by each interface of a walk and by the system's.
    #[inline(never)]
    pub fn open_asker(&mut self, group: IpAddr, port: u16, interface: MulticastInterface) {
        if !self.room_to_ask() {
            self.left_out = self.left_out.saturating_add(1);
            return;
        }
        // A refusal is the interface's alone: it is left out and the others stand.
        if let Ok(bound) = bind_scout_asker::<S>(group, port, interface) {
            self.ask_by(ScoutMember::new(bound.socket, bound.peer));
        }
    }

    /// The window whose ask sockets were opened ([`Self::open_asker`]), with the group socket
    /// after them where `on_group`, as [`Self::open`] ends.
    pub fn opened(self, group: IpAddr, port: u16, on_group: bool) -> Self {
        if self.left_out > 0 {
            wz_session_core::diag_warn!(
                "scout: the window asks on {MAX_SCOUT_INTERFACES} interface(s); {} left out",
                self.left_out
            );
        }
        #[cfg(feature = "scout-group-socket")]
        let members = match on_group.then(|| bind_scout_group::<S>(group, port)) {
            Some(Ok(joined)) => self.listening_on_group(joined),
            _ => self,
        };
        #[cfg(not(feature = "scout-group-socket"))]
        let members = {
            let _ = (group, port);
            self
        };
        #[cfg(not(feature = "scout-group-socket"))]
        debug_assert!(
            !on_group,
            "a build without the group socket holds scout-group-socket off"
        );
        wz_session_core::diag_debug!(
            "scout: asking on {} of {} socket(s)",
            members.askers(),
            members.members.len()
        );
        members
    }
}

impl<S: MulticastSocket + ReadableAmong> ScoutMembers<S> {
    /// Take out of the window, its socket closed, every ask member whose socket `keep` refuses:
    /// what a window sets on its sockets once they are open (a hop limit, the loopback), a socket
    /// that will not take it neither asking nor read, as zenoh's scout leaves out an interface
    /// whose socket refuses its hop limit (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `socket.set_multicast_ttl_v4(multicast_ttl).map_err(|err| {`).
    pub fn keep_askers(&mut self, mut keep: impl FnMut(&S) -> bool) {
        let mut at = 0;
        while at < self.members.len() {
            let refused = self
                .members
                .get(at)
                .is_some_and(|member| member.asks() && !keep(&member.socket));
            if refused {
                self.members.remove(at);
                self.readable.remove(at);
            } else {
                at += 1;
            }
        }
    }
}

impl<S: ReadableAmong> ScoutMembers<S> {
    /// A window of no member.
    pub fn empty() -> Self {
        Self {
            members: BoundedVec::new_static(),
            readable: BoundedVec::new_static(),
            left_out: 0,
        }
    }

    /// A window of the ask members `ask`, in their order, those past the bound left out
    /// ([`Self::ask_by`]); with none, there is no window.
    pub fn asking(ask: impl IntoIterator<Item = ScoutMember<S>>) -> Self {
        let mut this = Self::empty();
        for member in ask {
            this.ask_by(member);
        }
        this
    }

    /// Whether the window takes another ask member: it asks on at most `MAX_SCOUT_INTERFACES`.
    fn room_to_ask(&self) -> bool {
        self.askers() < MAX_SCOUT_INTERFACES
    }

    /// Take `member` as one that asks; past the bound it is dropped and counted, as zenoh-pico
    /// leaves out an interface past its scout's links (`vendor/zenoh-pico/src/session/scout.c` @
    /// `_Z_WARN("Scouting link limit reached, ignoring interface: %s", iface_name);`).
    pub fn ask_by(&mut self, member: ScoutMember<S>) {
        if !(self.room_to_ask() && self.admit(member)) {
            self.left_out = self.left_out.saturating_add(1);
        }
    }

    /// How many ask members the bound left out.
    pub fn left_out(&self) -> usize {
        self.left_out
    }

    /// The window with `group`'s socket, joined to the scouting group, as a member that reads what
    /// the group carries, keeping what `group` keeps; it writes the Scout to the group too when no
    /// member of the window asks, the floor a host that lists no interface still scouts on. Taken
    /// after the ask members, so that it is known whether one does.
    #[cfg(feature = "scout-group-socket")]
    pub fn listening_on_group(mut self, group: ScoutGroupSocket<S>) -> Self {
        let asks = self.askers() == 0;
        self.admit(ScoutMember {
            socket: group.socket,
            peer: group.peer,
            asks,
            keeps: group.keeps,
            lost: false,
        });
        self
    }

    /// Take `member` with its entry of the set the window waits on: whether there was a row for
    /// it. The two tables have one bound and one length, so the entry has a row where the member
    /// had one.
    fn admit(&mut self, member: ScoutMember<S>) -> bool {
        let entry = member.socket.readable_entry();
        self.members.push(member).is_ok() && self.readable.push(entry).is_ok()
    }

    /// Whether the window has no socket left to read: none was opened, or every one was lost.
    pub fn is_empty(&self) -> bool {
        self.members.iter().all(|member| member.lost)
    }

    /// How many of the members ask.
    pub fn askers(&self) -> usize {
        self.members.iter().filter(|member| member.asks()).count()
    }

    /// Hand `each` the address each member that writes the Scout is bound to, in the members'
    /// order: where a Scout of the window comes from, as a node of the group that answers it too
    /// passes over its own (`zenoh/src/net/runtime/orchestrator.rs` @
    /// `if local_addrs.contains(&peer) {`).
    pub fn each_asking_from(&self, mut each: impl FnMut(SocketAddr)) {
        for member in self.members.iter().filter(|member| member.asks()) {
            each(member.socket.local());
        }
    }

    /// Write `scout` from every ask member: whether at least one sent it.
    pub fn send(&self, scout: &[u8]) -> bool {
        let mut sent = false;
        for member in self.members.iter().filter(|member| member.asks()) {
            match member.socket.send_to(member.peer, scout) {
                Ok(()) => sent = true,
                Err(error) => {
                    wz_session_core::diag_debug!(
                        "scout: a Scout did not leave by {}: {}",
                        AddrText(member.peer),
                        CallText(error)
                    )
                }
            }
        }
        sent
    }

    /// Read one datagram from each member that has one into `buffer`, handing each to
    /// `on_datagram`, and say whether any had: zenoh-pico reads one datagram from each ready link
    /// a round (`vendor/zenoh-pico/src/session/scout.c` @
    /// `z_result_t ret = _z_scout_recv(scout, i, hellos, exit_on_first);`), so a socket that
    /// always has one, as a group socket anybody can send to may, cannot hold the others back,
    /// and no member need be read first. The window reads again while a round finds any. A member
    /// whose read fails is read no more ([`ReadableAmong::ignore_entry`]), and the others keep
    /// their places.
    pub fn drain(&mut self, buffer: &mut [u8], mut on_datagram: impl FnMut(&[u8])) -> bool {
        self.drain_while(buffer, |read| {
            // A datagram longer than the buffer is no answer the scout can read: none of it is.
            if let ReadDatagram::Whole(datagram) = read {
                on_datagram(datagram);
            }
            true
        })
    }

    /// [`Self::drain`], each datagram longer than `buffer` handed on as the head of it the
    /// buffer took, told cut, and the round ended at the read `on_datagram` answers `false` to,
    /// which `buffer` is left as it was read.
    pub fn drain_while(
        &mut self,
        buffer: &mut [u8],
        mut on_datagram: impl FnMut(ReadDatagram<'_>) -> bool,
    ) -> bool {
        let mut any = false;
        for (member, entry) in self.members.iter_mut().zip(self.readable.iter_mut()) {
            if member.lost {
                continue;
            }
            match member
                .socket
                .try_recv_told(buffer)
                .map(|told| told.map(|arrival| member.keeps.judge(arrival)))
            {
                Ok(None) => {}
                // A datagram sent to no group the member keeps, which a socket bound to the
                // wildcard is handed: read past, and the window reads on.
                Ok(Some(None)) => any = true,
                // A read that says it wrote more than the buffer holds failed.
                Ok(Some(Some(got))) => match buffer.get(..got.len) {
                    Some(bytes) => {
                        any = true;
                        let read = if got.cut {
                            wz_session_core::diag_debug!(
                                "scout: a datagram longer than the buffer"
                            );
                            ReadDatagram::Cut(bytes)
                        } else {
                            ReadDatagram::Whole(bytes)
                        };
                        if !on_datagram(read) {
                            break;
                        }
                    }
                    None => {
                        wz_session_core::diag_debug!("scout: a member read past its buffer");
                        member.lost = true;
                        S::ignore_entry(entry);
                    }
                },
                Err(error) => {
                    wz_session_core::diag_debug!("scout: a member was lost: {}", CallText(error));
                    member.lost = true;
                    S::ignore_entry(entry);
                }
            }
        }
        any
    }

    /// Wait up to `timeout_ms` milliseconds for any member to have a datagram, returning at once
    /// when one has: a window that found nothing waits here rather than spin, and a Hello ends the
    /// wait as it arrives. The set waited on is the one made with the members.
    pub fn wait(&mut self, timeout_ms: c_int) {
        S::wait_readable_among(&mut self.readable, timeout_ms);
    }
}

/// What a window's group socket, alone in its window, read of two datagrams sent to its port from
/// a socket of this host: one to the loopback address of the group's family (`.0`), one to the
/// group (`.1`), read for `window_ms`. A socket bound to its group is never handed the first; one
/// bound to the wildcard is, and keeps the second alone by where each was sent.
#[cfg(all(test, feature = "scout-group-socket"))]
pub(crate) fn group_socket_reads<S: MulticastSocket + ReadableAmong>(
    group: IpAddr,
    port: u16,
    window_ms: u64,
) -> (bool, bool) {
    use std::time::{Duration, Instant};
    let mut members = ScoutMembers::<S>::open(group, port, core::iter::empty(), true);
    assert_eq!(members.askers(), 1, "the group's socket, alone, which asks");
    let (any, host) = match group {
        IpAddr::V4(_) => (
            IpAddr::V4(core::net::Ipv4Addr::UNSPECIFIED),
            IpAddr::V4(core::net::Ipv4Addr::LOCALHOST),
        ),
        IpAddr::V6(_) => (
            IpAddr::V6(core::net::Ipv6Addr::UNSPECIFIED),
            IpAddr::V6(core::net::Ipv6Addr::LOCALHOST),
        ),
    };
    let sender =
        S::bind(&(), SocketAddr::new(any, 0)).unwrap_or_else(|_| panic!("a sending socket"));
    for (to, payload) in [(host, &b"to-host"[..]), (group, &b"to-group"[..])] {
        sender
            .send_to(SocketAddr::new(to, port), payload)
            .unwrap_or_else(|_| panic!("sent to {to}"));
    }
    let mut read = (false, false);
    let mut buffer = [0u8; 64];
    let deadline = Instant::now() + Duration::from_millis(window_ms);
    while Instant::now() < deadline {
        members.wait(5);
        while members.drain(&mut buffer, |datagram| {
            read.0 |= datagram == b"to-host";
            read.1 |= datagram == b"to-group";
        }) {}
    }
    read
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::net::PosixUdpSocket;
    use alloc::vec::Vec;
    use core::net::{Ipv4Addr, Ipv6Addr};
    use wz_runtime_coop::udp_link::Received;

    fn loopback() -> PosixUdpSocket {
        PosixUdpSocket::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).expect("a loopback socket")
    }

    /// A member on a fresh loopback socket that writes its Scout to `peer`.
    fn asking(peer: SocketAddr) -> ScoutMember<PosixUdpSocket> {
        ScoutMember::new(loopback(), peer)
    }

    /// `socket` as a window's group socket writing to `peer`, keeping every datagram it is handed.
    #[cfg(feature = "scout-group-socket")]
    fn unjudged_group(
        socket: PosixUdpSocket,
        peer: SocketAddr,
    ) -> crate::multicast::ScoutGroupSocket<PosixUdpSocket> {
        crate::multicast::ScoutGroupSocket {
            socket,
            peer,
            keeps: Destinations::unjudged(),
        }
    }

    /// With no ask member the group socket asks; with ask members it only listens. Turned red by
    /// a group socket that asks beside an ask member, or stays silent when it is the only member.
    #[cfg(feature = "scout-group-socket")]
    #[test]
    fn the_group_socket_asks_only_when_nothing_else_can() {
        let responder = loopback();
        let alone = ScoutMembers::asking(Vec::new())
            .listening_on_group(unjudged_group(loopback(), responder.local()));
        assert_eq!(alone.askers(), 1);
        assert!(alone.send(b"scout"), "the group socket asked");

        let both = ScoutMembers::asking([asking(responder.local())])
            .listening_on_group(unjudged_group(loopback(), responder.local()));
        assert_eq!(
            both.askers(),
            1,
            "the ask socket asks, the group socket listens"
        );
        assert_eq!(both.members.len(), 2);
    }

    /// Each ask member names the address it is bound to, in order, and the group's socket that only
    /// listens names none. Turned red by a window that names a listening member, or leaves out an
    /// asker.
    #[test]
    fn a_window_names_the_addresses_its_scouts_leave_from() {
        let responder = loopback();
        let (a, b) = (asking(responder.local()), asking(responder.local()));
        let expected = [a.socket.local(), b.socket.local()];
        let members = ScoutMembers::asking([a, b]);
        #[cfg(feature = "scout-group-socket")]
        let members = members.listening_on_group(unjudged_group(loopback(), responder.local()));
        let mut named = Vec::new();
        members.each_asking_from(|at| named.push(at));
        assert_eq!(named, expected);
    }

    /// A window joins the scouting group only when it is asked to (the session's
    /// `scout-group-socket` policy): off, as zenoh-pico's scout, it holds its ask socket alone;
    /// on, the group's socket beside it wherever the host lets one be bound. Turned red by an
    /// `open` that joins the group whatever `on_group` says, or never does.
    #[cfg(feature = "scout-group-socket")]
    #[test]
    fn a_window_joins_the_group_only_when_asked_to() {
        let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 75));
        let off = ScoutMembers::<PosixUdpSocket>::open(
            group,
            47_475,
            [Ipv4Addr::LOCALHOST.into()],
            false,
        );
        assert_eq!(off.members.len(), 1, "the ask socket alone");
        assert_eq!(off.askers(), 1);
        // Whether this host lets a group socket be bound at all, on a port of its own.
        let binds = bind_scout_group::<PosixUdpSocket>(group, 47_474).is_ok();
        let on =
            ScoutMembers::<PosixUdpSocket>::open(group, 47_475, [Ipv4Addr::LOCALHOST.into()], true);
        assert_eq!(
            on.members.len(),
            1 + usize::from(binds),
            "the group's socket beside the ask socket where it binds"
        );
        assert_eq!(on.askers(), 1, "the group's socket listens");
    }

    /// A window leaves out an ask member whose socket refuses what it is set, and keeps the one that
    /// takes it: a window whose every ask member was refused asks nobody. Turned red by a refusal
    /// that left the socket asking, or a window that dropped a socket that took it.
    #[test]
    fn a_window_leaves_out_an_ask_member_its_options_refuse() {
        let peer = SocketAddr::from((Ipv4Addr::LOCALHOST, 9));
        let mut kept = ScoutMembers::asking([ScoutMember::new(loopback(), peer)]);
        kept.keep_askers(|_| true);
        assert!(
            !kept.is_empty(),
            "CONTROL: a member that takes its options asks"
        );
        let mut refused = ScoutMembers::asking([ScoutMember::new(loopback(), peer)]);
        refused.keep_askers(|_| false);
        assert!(refused.is_empty(), "the refused member is no member");
        assert_eq!(refused.askers(), 0);
        assert!(!refused.send(b"scout"), "nobody left to ask with");
    }

    /// A window of no member is no window: nothing to ask with.
    #[test]
    fn a_window_of_no_member_asks_nobody() {
        let none = ScoutMembers::<PosixUdpSocket>::asking(Vec::new());
        assert!(none.is_empty());
        assert!(!none.send(b"scout"), "nobody to ask with");
    }

    /// Without the group's socket a window holds the ask sockets its addresses gave and nothing
    /// else, and one given no address has no member, as zenoh-pico's scout opens no link then.
    /// Turned red by a window that joins the group without the switch.
    #[cfg(not(feature = "scout-group-socket"))]
    #[test]
    fn a_window_without_the_group_socket_holds_its_ask_sockets_alone() {
        let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 77));
        assert!(
            ScoutMembers::<PosixUdpSocket>::open(group, 47_477, core::iter::empty(), false)
                .is_empty()
        );
        let members = ScoutMembers::<PosixUdpSocket>::open(
            group,
            47_477,
            [Ipv4Addr::LOCALHOST.into()],
            false,
        );
        assert_eq!(members.members.len(), 1);
        assert_eq!(members.askers(), 1);
    }

    /// A Scout is sent when one ask member sent it, past one that cannot: a member whose peer is an
    /// address nothing can be sent to.
    #[test]
    fn a_scout_is_sent_when_one_member_sent_it() {
        let mut responder = loopback();
        let dead = asking(SocketAddr::from(([0, 0, 0, 0], 0)));
        let members = ScoutMembers::asking([dead, asking(responder.local())]);
        assert!(members.send(b"scout"));
        let mut got = [0u8; 16];
        let Received { len, .. } = responder
            .recv_waiting(&mut got)
            .expect("no error")
            .expect("the Scout arrived");
        assert_eq!(&got[..len], b"scout");
        let dead_alone = ScoutMembers::asking([asking(SocketAddr::from(([0, 0, 0, 0], 0)))]);
        assert!(!dead_alone.send(b"scout"), "no member sent it");
    }

    /// Every datagram waiting on every member is read, each whole, one from each member a round,
    /// and a window with nothing waiting reads nothing; the wait returns at once when a datagram is queued and is waited out
    /// when none is.
    #[test]
    fn the_window_reads_every_member_and_waits_for_the_next_datagram() {
        let a = loopback();
        let b = loopback();
        let (a_at, b_at) = (a.local(), b.local());
        let mut members =
            ScoutMembers::asking([ScoutMember::new(a, a_at), ScoutMember::new(b, b_at)]);
        let mut buffer = [0u8; 64];
        assert!(!members.drain(&mut buffer, |_| panic!("nothing was sent")));

        let started = std::time::Instant::now();
        members.wait(50);
        assert!(
            started.elapsed() >= std::time::Duration::from_millis(40),
            "nothing queued"
        );

        let sender = loopback();
        sender.send_to(a_at, b"hello a").expect("sent");
        sender.send_to(b_at, b"hello b").expect("sent");
        sender.send_to(b_at, b"again b").expect("sent");
        let started = std::time::Instant::now();
        members.wait(5_000);
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "a datagram queued"
        );
        let mut seen = Vec::new();
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(seen.len(), 2, "one datagram from each member a round");
        while members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())) {}
        seen.sort();
        assert_eq!(
            seen,
            [
                b"again b".to_vec(),
                b"hello a".to_vec(),
                b"hello b".to_vec()
            ]
        );
        assert!(!members.is_empty(), "no member was lost");
    }

    /// A member's socket for the window's reads alone: it hands out what the test queued, and
    /// fails every read once it is broken.
    struct Scripted {
        queued: core::cell::RefCell<Vec<&'static str>>,
        broken: core::cell::Cell<bool>,
        /// Each read says it wrote one byte more than the buffer holds.
        overstates: bool,
        /// What the socket is in the window's set: the port of its member, so the set's order can
        /// be read against the members'.
        id: u16,
    }

    impl ReadableAmong for Scripted {
        type Entry = u16;

        fn readable_entry(&self) -> u16 {
            self.id
        }

        fn wait_readable_among(_set: &mut [u16], _timeout_ms: c_int) {}

        fn ignore_entry(entry: &mut u16) {
            *entry = 0;
        }
    }

    impl DatagramSocket for Scripted {
        type Error = Broken;
        type Carried = wz_runtime_coop::erased_socket::Present;

        wz_runtime_coop::with_heap_link_seams! {
            type Waits = wz_runtime_coop::session_drive::NoWaits;
        }

        type Net = ();

        fn bind(_net: &(), _at: SocketAddr) -> Result<Self, Broken> {
            Err(Broken)
        }

        fn local(&self) -> SocketAddr {
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0))
        }

        fn send_to(&self, _to: SocketAddr, _bytes: &[u8]) -> Result<(), Broken> {
            Ok(())
        }

        fn wait_readable(&self, _timeout_ms: c_int) {}

        fn times_out(&self) -> bool {
            false
        }

        fn recv_waiting_by(
            &self,
            right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Broken> {
            self.try_recv_by(right, buf)
        }

        fn try_recv_by(
            &self,
            _right: wz_runtime_coop::read_right::ReadRight<'_>,
            buf: &mut [u8],
        ) -> Result<Option<Received>, Broken> {
            if self.broken.get() {
                return Err(Broken);
            }
            let Some(datagram) = self.queued.borrow_mut().pop() else {
                return Ok(None);
            };
            let bytes = datagram.as_bytes();
            let len = bytes.len().min(buf.len());
            buf[..len].copy_from_slice(&bytes[..len]);
            if self.overstates {
                return Ok(Some(Received::whole(buf.len() + 1, self.local())));
            }
            Ok(Some(Received::copied(bytes.len(), buf.len(), self.local())))
        }
    }

    /// The failure of every call of a broken `Scripted` socket: a read, with no code.
    #[derive(Debug, Clone, Copy)]
    struct Broken;

    impl CallFailure for Broken {
        fn call(&self) -> &'static str {
            "Recv"
        }

        fn code(&self) -> Option<i32> {
            None
        }
    }

    /// A member over a `Scripted` socket at `port`, which writes its Scout there.
    fn scripted(
        port: u16,
        broken: bool,
        overstates: bool,
        queued: &[&'static str],
    ) -> ScoutMember<Scripted> {
        let socket = Scripted {
            queued: core::cell::RefCell::new(queued.to_vec()),
            broken: core::cell::Cell::new(broken),
            overstates,
            id: port,
        };
        ScoutMember::new(socket, SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
    }

    /// The members' places and the set's entries, in the set's order.
    fn places(members: &ScoutMembers<Scripted>) -> (Vec<u16>, Vec<u16>) {
        let peers = members
            .members
            .iter()
            .map(|member| member.peer.port())
            .collect();
        (peers, members.readable.iter().copied().collect())
    }

    /// A member whose read fails is read no more and its entry leaves the waits, even when its
    /// socket has a datagram again; the others are read as before, every member in its place, and
    /// a window whose every member was lost is empty. Turned red by a drain that reads a lost
    /// member again, leaves its entry in the waits, or moves a member.
    #[test]
    fn a_member_whose_read_fails_is_read_no_more_and_left_out_of_the_waits() {
        let mut members = ScoutMembers::asking([
            scripted(1, true, false, &[]),
            scripted(2, false, false, &["two"]),
            scripted(3, true, false, &[]),
            scripted(4, false, false, &["four"]),
            scripted(5, true, false, &[]),
            scripted(6, false, false, &[]),
        ]);
        let mut buffer = [0u8; 16];
        let mut seen = Vec::new();
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(seen, [b"two".to_vec(), b"four".to_vec()]);
        assert_eq!(
            places(&members),
            ((1..=6).collect(), alloc::vec![0, 2, 0, 4, 0, 6]),
            "each lost member's entry out of the waits, every member in its place"
        );
        assert!(!members.is_empty());

        members.members[0].socket.broken.set(false);
        members.members[0].socket.queued.borrow_mut().push("one");
        members.members[1].socket.queued.borrow_mut().push("again");
        seen.clear();
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(
            seen,
            [b"again".to_vec()],
            "the lost member is not read again"
        );

        for k in [1, 3, 5] {
            members.members[k].socket.broken.set(true);
        }
        assert!(!members.drain(&mut buffer, |_| panic!("no member reads")));
        assert!(members.is_empty(), "every member was lost");
    }

    /// A round reads one datagram from each member that has one, so a member with many queued
    /// does not hold back another; the next rounds read the rest. Turned red by a drain that
    /// empties a member before it reads the next.
    #[test]
    fn a_round_reads_one_datagram_from_each_member() {
        // A `Scripted` socket hands its queue out from the back.
        let mut members = ScoutMembers::asking([
            scripted(1, false, false, &["c", "b", "a"]),
            scripted(2, false, false, &["x"]),
        ]);
        let mut buffer = [0u8; 16];
        let mut round = || {
            let mut seen = Vec::new();
            members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec()));
            seen
        };
        assert_eq!(round(), [b"a".to_vec(), b"x".to_vec()]);
        assert_eq!(round(), [b"b".to_vec()]);
        assert_eq!(round(), [b"c".to_vec()]);
        assert!(round().is_empty());
    }

    /// A round whose reader wants no more ends there: the buffer is left as that datagram was
    /// read and the members behind are not read. Turned red by a round that reads on past a
    /// reader's `false`.
    #[test]
    fn a_round_ends_at_the_datagram_its_reader_takes() {
        let mut members = ScoutMembers::asking([
            scripted(1, false, false, &["a"]),
            scripted(2, false, false, &["x"]),
        ]);
        let mut buffer = [0u8; 16];
        assert!(members.drain_while(&mut buffer, |_| false));
        assert_eq!(buffer[0], b'a');
        let mut seen = Vec::new();
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(seen, [b"x".to_vec()], "the member behind it was not read");
    }

    /// A member whose read says it wrote more than the buffer holds hands nothing on and is read
    /// no more, as one whose read failed; the others are read and keep their places. Turned red by
    /// a drain that hands on a datagram cut at the buffer's end, or reads the member again.
    #[test]
    fn a_member_whose_read_overstates_its_length_is_read_no_more() {
        let mut members = ScoutMembers::asking([
            scripted(1, false, false, &["one"]),
            scripted(2, false, true, &["again", "two"]),
            scripted(3, false, false, &["three"]),
        ]);
        let mut buffer = [0u8; 16];
        let mut seen = Vec::new();
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(seen, [b"one".to_vec(), b"three".to_vec()]);
        assert_eq!(
            places(&members),
            (alloc::vec![1, 2, 3], alloc::vec![1, 0, 3])
        );
        assert!(!members.drain(&mut buffer, |_| panic!(
            "the member that overstated is not read"
        )));
    }

    /// A datagram longer than the buffer, which the socket tells cut, is handed on to nobody and
    /// costs its member nothing: the member stays and its next datagram is read. Turned red by a
    /// drain that hands on the head of a cut datagram, or loses the member for it.
    #[test]
    fn a_datagram_cut_to_the_buffer_is_handed_to_nobody_and_the_member_stays() {
        // A `Scripted` socket hands its queue out from the back.
        let mut members =
            ScoutMembers::asking([scripted(1, false, false, &["two", "far too long"])]);
        let mut buffer = [0u8; 8];
        let mut seen = Vec::new();
        assert!(
            members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())),
            "a round that read a cut datagram read one, so the window reads on"
        );
        assert!(seen.is_empty(), "the cut datagram is handed to nobody");
        assert!(members.drain(&mut buffer, |datagram| seen.push(datagram.to_vec())));
        assert_eq!(seen, [b"two".to_vec()], "the member is read on");
        assert_eq!(places(&members), (alloc::vec![1], alloc::vec![1]));
    }

    /// A window asks on at most `MAX_SCOUT_INTERFACES` members: one past the bound is left out
    /// and counted, the first ones kept in their order, each with its entry of the set. Turned red
    /// by a window that keeps a member past the bound, or does not count the one it left out.
    #[test]
    fn a_window_keeps_the_bound_of_ask_members_and_counts_the_rest() {
        let bound = MAX_SCOUT_INTERFACES;
        let port = |k: usize| u16::try_from(k + 1).expect("a bound of a few rows");
        let at = |port: u16| SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let members = ScoutMembers::asking((0..=bound).map(|k| {
            let socket = Scripted {
                queued: core::cell::RefCell::new(Vec::new()),
                broken: core::cell::Cell::new(false),
                overstates: false,
                id: port(k),
            };
            ScoutMember::new(socket, at(port(k)))
        }));
        assert_eq!(members.askers(), bound);
        assert_eq!(members.left_out(), 1);
        let kept: Vec<u16> = members.readable.iter().copied().collect();
        assert_eq!(kept, (0..bound).map(port).collect::<Vec<_>>());
    }

    /// An address past the window's bound opens no socket: the window holds the bound's ask
    /// sockets and counts the rest. Turned red by a window that opens a socket it cannot keep, or
    /// asks on more interfaces than the bound.
    #[test]
    fn an_address_past_the_bound_opens_no_socket() {
        let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 76));
        let locals = core::iter::repeat_n(Ipv4Addr::LOCALHOST.into(), MAX_SCOUT_INTERFACES + 2);
        let members = ScoutMembers::<PosixUdpSocket>::open(group, 47_476, locals, false);
        assert_eq!(members.askers(), MAX_SCOUT_INTERFACES);
        assert_eq!(members.left_out(), 2);
        assert!(members.members.len() <= MAX_SCOUT_INTERFACES + GROUP_ROWS);
    }

    /// A window asks from a socket bound to each address it is handed, and from none of an
    /// address the group's family refuses: an IPv4 address for an IPv6 group asks nothing. Turned
    /// red by an ask socket bound elsewhere than its address, or one made for the other family.
    #[test]
    fn an_ask_socket_is_bound_to_the_address_it_is_handed() {
        let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 79));
        let members = ScoutMembers::<PosixUdpSocket>::open(
            group,
            47_479,
            [Ipv4Addr::LOCALHOST.into()],
            false,
        );
        let askers: Vec<SocketAddr> = members
            .members
            .iter()
            .filter(|member| member.asks())
            .map(|member| member.socket.local())
            .collect();
        assert_eq!(askers.len(), 1, "one ask socket");
        assert_eq!(askers[0].ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));

        let v6 = IpAddr::V6(Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0, 0x231));
        let members =
            ScoutMembers::<PosixUdpSocket>::open(v6, 47_479, [Ipv4Addr::LOCALHOST.into()], false);
        assert!(
            members
                .members
                .iter()
                .all(|member| member.socket.local().ip() != IpAddr::V4(Ipv4Addr::LOCALHOST)),
            "no socket of an IPv4 address for an IPv6 group"
        );
    }

    /// A window opened by addresses of either family asks an IPv6 group by its IPv6 address alone:
    /// the IPv4 one, which no IPv6 group can leave by, opens nothing. Needs the host's IPv6
    /// stack. Turned red by a window that asked an IPv6 group by no IPv6 address, or by an
    /// IPv4 one.
    #[test]
    fn a_window_asks_an_ipv6_group_by_its_ipv6_addresses() {
        let v6 = IpAddr::V6(Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0, 0x231));
        let members = ScoutMembers::<PosixUdpSocket>::open(
            v6,
            47_480,
            [
                Ipv4Addr::LOCALHOST.into(),
                MulticastInterface {
                    index: 0,
                    address: IpAddr::V6(Ipv6Addr::LOCALHOST),
                },
            ],
            false,
        );
        let askers: Vec<SocketAddr> = members
            .members
            .iter()
            .filter(|member| member.asks())
            .map(|member| member.socket.local())
            .collect();
        assert_eq!(askers.len(), 1, "one ask socket");
        assert_eq!(askers[0].ip(), IpAddr::V6(Ipv6Addr::UNSPECIFIED));
    }

    /// A host's window is opened on the scouting group: whatever the host lists, every member it
    /// keeps asks the group and none is asked twice, and the group socket asks only when no
    /// interface could. A host without a multicast route may keep no member at all.
    #[test]
    fn a_window_opened_on_the_host_asks_the_group() {
        let group = IpAddr::V4(Ipv4Addr::new(239, 255, 91, 78));
        let mut held = [MulticastInterface::EMPTY; MAX_SCOUT_INTERFACES];
        let kept =
            crate::interfaces::multicast_interface_addresses(false, &mut held).unwrap_or_default();
        let locals = held.iter().take(kept.len).copied();
        let members = ScoutMembers::<PosixUdpSocket>::open(
            group,
            47_478,
            locals,
            cfg!(feature = "scout-group-socket"),
        );
        for member in members.members.iter() {
            assert_eq!(member.peer, SocketAddr::new(group, 47_478));
        }
        assert!(members.askers() <= kept.len.max(1));
    }
}

/// The group socket as the host joins it: the host's multicast is this module's subject.
#[cfg(all(test, unix, feature = "scout-group-socket"))]
mod host_group_tests {
    use super::*;
    use crate::net::PosixUdpSocket;
    use core::net::Ipv4Addr;

    /// A window's group socket reads its group and not a datagram sent to the host's address on its
    /// port, which a socket bound to its group is never handed. Turned red by a group socket bound
    /// to the wildcard here. CONTROL: the datagram sent to the group is read.
    #[test]
    #[ignore = "environment-dependent: needs a multicast route on this host (Layer M runs it)"]
    fn a_group_socket_reads_its_group_and_not_a_datagram_sent_to_the_host() {
        let free = std::net::UdpSocket::bind("0.0.0.0:0")
            .and_then(|probe| probe.local_addr())
            .expect("a free port")
            .port();
        let (to_host, to_group) = group_socket_reads::<PosixUdpSocket>(
            IpAddr::V4(Ipv4Addr::new(239, 255, 91, 78)),
            free,
            500,
        );
        assert!(to_group, "CONTROL: the datagram sent to the group is read");
        assert!(!to_host, "a datagram sent to the host's address is not");
    }
}
