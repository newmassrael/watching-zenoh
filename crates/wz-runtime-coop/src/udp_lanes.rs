// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one socket a listener of the slot profile is bound to, read by the link of every peer it
//! admitted: a [`SharedPort`] holds the socket and a lane for each peer, and the link of a peer
//! holds a [`LaneSocket`], which is lent only the datagrams its lane's peer sent and leaves the
//! others' at the head of the queue for theirs.
//!
//! UDP has no connections: every peer that opens a session sends its `InitSyn` to the one port,
//! and a stack binds one socket to a port, so the node reads them all from that socket and tells
//! the peers apart by the address each datagram came from, as upstream's UDP listener keeps a link
//! per source address. The heap profile sorts what it reads into rows for each peer
//! (`udp_link::UdpPort`). The slot profile keeps no rows: its socket lends each datagram where it
//! queued it ([`DatagramSocket::lend_recv`]), and a link that is not the datagram's leaves it
//! there. A port therefore holds a socket that lends, and one that does not is refused where it is
//! given ([`SharedPort::listen`]).
//!
//! The queue is one socket's, not one for each lane: a peer that sends faster than its session
//! reads can crowd the others' datagrams out, which the socket drops and counts. A lane is held
//! for as long as its session runs ([`LaneHold`], which the session's pump holds), so a peer whose
//! session has ended has no lane, and its link, though a handle may keep it, is lent nothing.
//!
//! What a datagram from a peer with no lane opens, and what a node claims before it admits one, is
//! the listener's (`wz_session_mcu::slot_listener`): this module is the socket the lanes share.
//!
//! A port is `Sync` by the profile's rule, as the session table is: one cooperative task on one
//! core reaches every session the port admitted, never from an interrupt.

use core::cell::{Cell, OnceCell};
use core::ffi::c_int;
use core::net::SocketAddr;

use wz_session_core::link::LostCause;

use crate::datagram_loss::DatagramLoss;
use crate::session_drive::PostedRead;
use crate::udp_link::{DatagramSocket, Received};

/// One lane of a [`SharedPort`]: the peer whose link reads through it, or none while it is free.
pub struct PortLane(Cell<Option<SocketAddr>>);

impl PortLane {
    /// A lane no peer holds.
    pub const fn free() -> Self {
        Self(Cell::new(None))
    }
}

/// The socket a listener is bound to and its lanes, `L` the lanes: `[PortLane; N]` where an
/// image declares a port of `N` lanes in a `static`, and `[PortLane]` where a link and a lane's
/// hold name it whatever its number of lanes.
pub struct SharedPort<S, L: ?Sized = [PortLane]> {
    socket: OnceCell<S>,
    lanes: L,
}

// SAFETY: the profile's rule, the module's last paragraph. The port is reached by the one
// cooperative task that drives the sessions it admitted, never from an interrupt, so no two
// threads reach it; `Sync` is what a `static` needs of it.
unsafe impl<S, L: ?Sized> Sync for SharedPort<S, L> {}

impl<S, const N: usize> SharedPort<S, [PortLane; N]> {
    /// A port with no socket and every lane free, for a `static`.
    pub const fn new() -> Self {
        const {
            assert!(N <= u16::MAX as usize, "a port names its lanes by a u16");
        }
        Self {
            socket: OnceCell::new(),
            lanes: [const { PortLane::free() }; N],
        }
    }
}

impl<S, const N: usize> Default for SharedPort<S, [PortLane; N]> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: DatagramSocket + 'static, const N: usize> SharedPort<S, [PortLane; N]> {
    /// Start reading `socket`, bound on the port the node accepts on. Once: a port that has a
    /// socket hands the new one back. A socket that does not lend its datagrams where it queued
    /// them is refused when this is compiled, since a link could not leave another's at the head.
    pub fn listen(&self, socket: S) -> Result<(), S> {
        const {
            assert!(
                S::LENT_CAPACITY.is_some(),
                "a port's links leave each other's datagrams where the socket queued them, which a socket that lends none cannot"
            );
        }
        self.socket.set(socket)
    }

    /// How many peers the port can hold at once.
    pub const fn capacity(&self) -> usize {
        N
    }

    /// A lane held for `peer` from now on, and the socket of the link that reads through it: the
    /// port's, lent only `peer`'s datagrams. `None` when every lane is held, or when the port has
    /// no socket yet. A peer that holds a lane already is given a second: whether it should is the
    /// listener's to ask first ([`Self::holds`]).
    pub fn reserve(&'static self, peer: SocketAddr) -> Option<(LaneHold<S>, LaneSocket<S>)> {
        let socket = self.socket.get()?;
        let port: &'static SharedPort<S> = self;
        let index = port.lanes.iter().position(|lane| lane.0.get().is_none())?;
        let lane = u16::try_from(index).ok()?;
        port.lanes.get(index)?.0.set(Some(peer));
        Some((
            LaneHold { port, lane },
            LaneSocket::Lane { socket, port, lane },
        ))
    }
}

impl<S: DatagramSocket + 'static, L: ?Sized + AsRef<[PortLane]>> SharedPort<S, L> {
    /// The socket, once the port has one.
    pub fn socket(&self) -> Option<&S> {
        self.socket.get()
    }

    /// How many lanes a peer holds now.
    pub fn in_use(&self) -> usize {
        self.lanes
            .as_ref()
            .iter()
            .filter(|lane| lane.0.get().is_some())
            .count()
    }

    /// Whether `peer` holds a lane: its datagrams are its link's to read.
    pub fn holds(&self, peer: SocketAddr) -> bool {
        self.lanes
            .as_ref()
            .iter()
            .any(|lane| lane.0.get() == Some(peer))
    }

    /// What `look` makes of the datagram at the head of the queue and its source, the datagram
    /// left where it is: `Ok(None)` when nothing is queued or the port has no socket.
    pub fn head<R>(
        &self,
        look: impl FnOnce(&[u8], SocketAddr) -> R,
    ) -> Result<Option<R>, S::Error> {
        let Some(socket) = self.socket.get() else {
            return Ok(None);
        };
        let mut look = Some(look);
        let mut seen = None;
        socket.lend_recv(&mut |datagram, from| {
            seen = look.take().map(|look| look(datagram, from));
            false
        })?;
        Ok(seen)
    }

    /// Take the datagram at the head of the queue off it, unread: `Ok(false)` when nothing is
    /// queued.
    pub fn drop_head(&self) -> Result<bool, S::Error> {
        match self.socket.get() {
            Some(socket) => socket.lend_recv(&mut |_, _| true),
            None => Ok(false),
        }
    }
}

impl<S> SharedPort<S> {
    /// The peer that holds `lane`, `None` while it is free.
    fn peer(&self, lane: u16) -> Option<SocketAddr> {
        self.lanes
            .get(usize::from(lane))
            .and_then(|lane| lane.0.get())
    }
}

/// A peer's claim on a lane of a [`SharedPort`]: while it is held the peer's datagrams are its
/// link's, and dropping it frees the lane, whose peer's datagrams are then no link's. A session's
/// pump holds it, so the lane is free again when the session's task ends, whoever keeps the
/// session's slot.
pub struct LaneHold<S: 'static> {
    port: &'static SharedPort<S>,
    lane: u16,
}

impl<S: 'static> LaneHold<S> {
    /// The peer this lane is held for.
    pub fn peer(&self) -> Option<SocketAddr> {
        self.port.peer(self.lane)
    }
}

impl<S: 'static> Drop for LaneHold<S> {
    fn drop(&mut self) {
        if let Some(lane) = self.port.lanes.get(usize::from(self.lane)) {
            lane.0.set(None);
        }
    }
}

/// The socket of a datagram link of a stack whose node listens on `udp/` on the slot profile: a
/// socket of the link's own (a dial's) or its peer's lane of a port ([`SharedPort`]). Every
/// datagram link of such a stack holds one, so the session slot holds one type of socket either
/// way; each call is a match on the two, and the constants are the platform socket's.
pub enum LaneSocket<S: 'static> {
    /// A socket of the link's own.
    Own(S),
    /// The port's socket, read through the lane of the link's peer.
    Lane {
        /// The port's socket.
        socket: &'static S,
        /// The port, whose lane names the peer.
        port: &'static SharedPort<S>,
        /// The lane of the link's peer.
        lane: u16,
    },
}

impl<S: DatagramSocket + 'static> DatagramSocket for LaneSocket<S> {
    type Error = S::Error;

    type Net = S::Net;

    const CAN_SET_RECEIVE_TIMEOUT: bool = S::CAN_SET_RECEIVE_TIMEOUT;

    const COMPLETES_INTO_BUFFER: bool = S::COMPLETES_INTO_BUFFER;

    const LENT_CAPACITY: Option<usize> = S::LENT_CAPACITY;

    #[cfg(feature = "dtls")]
    const LINK: crate::udp_link::DatagramLink = S::LINK;

    type Carried = S::Carried;

    const IPV6: bool = S::IPV6;

    const RESOLVES: bool = S::RESOLVES;

    /// A socket of its own: a lane is made by its port's listener and never bound.
    fn bind(net: &S::Net, at: SocketAddr) -> Result<Self, S::Error> {
        S::bind(net, at).map(Self::Own)
    }

    // A dial's socket is one of its own, placed as the socket under it places one.
    #[cfg(feature = "udp-iface")]
    fn bind_on_interface(
        net: &S::Net,
        name: &str,
        toward: SocketAddr,
    ) -> Result<Self, wz_session_core::transport_refusal::LinkOpenError> {
        S::bind_on_interface(net, name, toward).map(Self::Own)
    }

    // A lane's end is the address the node answers its peer from, on the port's port.
    fn local(&self) -> SocketAddr {
        match self {
            Self::Own(socket) => socket.local(),
            Self::Lane { socket, port, lane } => match port.peer(*lane) {
                Some(peer) => socket.local_toward(peer),
                None => socket.local(),
            },
        }
    }

    fn local_toward(&self, peer: SocketAddr) -> SocketAddr {
        match self {
            Self::Own(socket) => socket.local_toward(peer),
            Self::Lane { socket, .. } => socket.local_toward(peer),
        }
    }

    fn interfaces_of(&self, address: core::net::IpAddr, each: &mut dyn FnMut(&str)) -> bool {
        match self {
            Self::Own(socket) => socket.interfaces_of(address, each),
            Self::Lane { socket, .. } => socket.interfaces_of(address, each),
        }
    }

    fn send_to(&self, to: SocketAddr, bytes: &[u8]) -> Result<(), S::Error> {
        match self {
            Self::Own(socket) => socket.send_to(to, bytes),
            Self::Lane { socket, .. } => socket.send_to(to, bytes),
        }
    }

    fn wait_readable(&self, timeout_ms: c_int) {
        match self {
            Self::Own(socket) => socket.wait_readable(timeout_ms),
            Self::Lane { socket, .. } => socket.wait_readable(timeout_ms),
        }
    }

    // A blocking read of the port's socket would take another lane's datagram: a lane waits and
    // is then lent what is its own.
    fn times_out(&self) -> bool {
        match self {
            Self::Own(socket) => socket.times_out(),
            Self::Lane { .. } => false,
        }
    }

    // A hold takes nothing off the port's socket, so a lane holds as that socket does.
    #[cfg(feature = "fragment-pacing")]
    const HOLDS: bool = S::HOLDS;

    #[cfg(feature = "fragment-pacing")]
    fn hold_for(&self, timeout_us: u64) -> (bool, u64) {
        match self {
            Self::Own(socket) => socket.hold_for(timeout_us),
            Self::Lane { socket, .. } => socket.hold_for(timeout_us),
        }
    }

    // The port's socket is every lane's, so no lane sets its receive timeout.
    fn set_receive_timeout(&self, ms: c_int) -> bool {
        match self {
            Self::Own(socket) => socket.set_receive_timeout(ms),
            Self::Lane { .. } => false,
        }
    }

    fn lost_cause_of(error: &S::Error) -> Option<LostCause> {
        S::lost_cause_of(error)
    }

    fn lost_datagram(error: &S::Error) -> Option<DatagramLoss> {
        S::lost_datagram(error)
    }

    fn recv_waiting(&self, buf: &mut [u8]) -> Result<Option<Received>, S::Error> {
        match self {
            Self::Own(socket) => socket.recv_waiting(buf),
            Self::Lane { .. } => self.try_recv(buf),
        }
    }

    // A lane's datagram copied out of the queue, as much of it as `buf` holds, and told cut when
    // that is not all of it.
    fn try_recv(&self, buf: &mut [u8]) -> Result<Option<Received>, S::Error> {
        match self {
            Self::Own(socket) => socket.try_recv(buf),
            Self::Lane { .. } => {
                let mut got = None;
                self.lend_recv(&mut |datagram, from| {
                    let taken = Received::copied(datagram.len(), buf.len(), from);
                    if let (Some(to), Some(bytes)) =
                        (buf.get_mut(..taken.len), datagram.get(..taken.len))
                    {
                        to.copy_from_slice(bytes);
                    }
                    got = Some(taken);
                    true
                })?;
                Ok(got)
            }
        }
    }

    unsafe fn recv_posted(&self, buf: &mut [u8]) -> Result<Option<Received>, S::Error> {
        match self {
            // SAFETY: the caller's contract for this socket is the platform socket's, passed on.
            Self::Own(socket) => unsafe { socket.recv_posted(buf) },
            Self::Lane { .. } => self.try_recv(buf),
        }
    }

    fn posted_read(&self) -> PostedRead {
        match self {
            Self::Own(socket) => socket.posted_read(),
            Self::Lane { .. } => PostedRead::None,
        }
    }

    // A lane is lent the head only when its peer sent it; another lane's stays where it is, and
    // the lane finds nothing queued for it. A lane no peer holds is lent nothing.
    fn lend_recv(&self, f: &mut dyn FnMut(&[u8], SocketAddr) -> bool) -> Result<bool, S::Error> {
        match self {
            Self::Own(socket) => socket.lend_recv(f),
            Self::Lane { socket, port, lane } => {
                let Some(peer) = port.peer(*lane) else {
                    return Ok(false);
                };
                let mut lent = false;
                socket.lend_recv(&mut |datagram, from| {
                    if from != peer {
                        return false;
                    }
                    lent = true;
                    f(datagram, from)
                })?;
                Ok(lent)
            }
        }
    }

    // A lane's datagram stays in the port's queue until the lane takes it, so a wait on the
    // socket ends for it as for any other: the lane holds none apart.
    fn holds_datagram(&self) -> bool {
        match self {
            Self::Own(socket) => socket.holds_datagram(),
            Self::Lane { .. } => false,
        }
    }

    // A lane's datagram stays on the socket until the lane takes it, so its reader is woken by its
    // wait on the socket alone.
    #[cfg(feature = "udp-listen")]
    fn wake_on_input(&self, waker: &core::task::Waker) {
        match self {
            Self::Own(socket) => socket.wake_on_input(waker),
            Self::Lane { .. } => {}
        }
    }

    // A lane takes no source: the port it shares answers for its own.
    #[cfg(feature = "udp-listen")]
    fn holds_port_source(&self) -> bool {
        match self {
            Self::Own(socket) => socket.holds_port_source(),
            Self::Lane { .. } => false,
        }
    }

    fn refuses_address(error: &S::Error) -> bool {
        S::refuses_address(error)
    }

    fn address_in_use(error: &S::Error) -> bool {
        S::address_in_use(error)
    }

    fn resolve(name: &crate::locator_text::NamedHost<'_>, found: &mut [SocketAddr]) -> usize {
        S::resolve(name, found)
    }
}

#[cfg(test)]
mod tests;
