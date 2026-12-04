// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The acceptor of the `session-slot` profile: ONE listening socket that holds up
//! to `LANES` accepted sessions, and claims what a session needs BEFORE it answers
//! the peer that asked for it (fixed-memory step S6, exhaustion case R1).
//!
//! ## Why a listener, and why the claim comes first
//!
//! UDP has no connections: every peer that wants a session sends its `InitSyn` to
//! the one port the node listens on, and lwIP will not bind a second socket to
//! that port. A node that holds several sessions on one port therefore reads
//! them all from ONE socket and tells the peers apart by the address each
//! datagram came from, which is what upstream's UDP listener does with a link per
//! source address.
//!
//! The session is what answers a peer, so the answer cannot come before the
//! session exists: this listener never replies by itself. It reads the head of
//! the socket's queue and decides, for the peer that sent it:
//!
//! - a peer that already has a session (a lane): the datagram stays where it is
//!   for that session to read; the listener does nothing with it;
//! - a datagram that is not an `InitSyn` from a peer with no session: dropped
//!   and counted ([`ListenerCounts::strays`]), since a stray must not cost a
//!   slot;
//! - an `InitSyn` from a peer with no session: the listener RESERVES a lane,
//!   then offers the image the means to build the session ([`Admission`]).
//!   Whatever the image claims for it (a session slot, a pump cell, a task
//!   cell: see `SessionHost::open`) is claimed before the session can run, and a
//!   session that cannot run is never built, so nothing is sent. Only when the
//!   image says yes does the datagram stay at the head, now a peer with a
//!   session, for the new session to read and answer. When it says no, or no
//!   lane is free, the datagram is DROPPED and the refusal is COUNTED
//!   ([`ListenerCounts::refused`], by reason): the peer gets no `InitAck` and no
//!   `Close`, because a `Close` would need the very slot that was not there, and
//!   it retries on its own timer.
//!
//! Nothing here allocates: the lanes are a fixed table in the `static` the image
//! declares, the sessions' sockets are the one socket, and a refusal is a counter.
//!
//! ## The shared queue
//!
//! The sessions of one listener read from one receive queue, each taking only the
//! datagrams its own peer sent: its link's socket is the listener's read for that peer
//! alone ([`Admission::into_link`]), which leaves the others' datagrams where they are, and
//! its pump holds the [`LaneGuard`] that reserves the peer. That keeps the
//! in-place receive (a datagram is read where the socket's queue holds it, and a
//! frame a MAC lent is read where the controller wrote it) for accepted sessions
//! too, at one cost the image should know: the queue is one session's size, not N
//! of them, so a peer that sends faster than its session reads can crowd the
//! others' datagrams out (they are dropped and counted by the socket,
//! `rx_drop_count`). A session whose task has ended gives its lane back, so its
//! peer's datagrams are strays from then on and cannot hold the queue.
//!
//! Like the session table, the listener is `Sync` by the profile's rule (one
//! cooperative task on one core drives every session), not by anything a compiler
//! can check.

use core::cell::{Cell, OnceCell, RefCell};

use core::ops::Deref;

use wz_link_lwip::rx_sockets::SessionRxSocket;
use wz_link_lwip::LwipLink;
use wz_session_core::datagram_peer::is_init_syn;

use crate::datagram::LwipDatagram;
use crate::session_host::{DialRefused, OpenRefused};

/// A remote end as lwIP names it: the address word and the port.
type Peer = (u32, u16);

/// What a listener has decided, since it was placed. Every datagram it did not
/// leave for a session is in exactly one of these.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListenerCounts {
    /// `InitSyn`s whose session was built and left at the head to be read.
    pub admitted: u32,
    /// `InitSyn`s dropped because every lane was taken.
    pub refused_no_lane: u32,
    /// `InitSyn`s dropped because the session table had no slot.
    pub refused_no_session_slot: u32,
    /// `InitSyn`s dropped because the pump table had no cell.
    pub refused_no_pump_cell: u32,
    /// `InitSyn`s dropped because the task table refused the session's task.
    pub refused_no_task_cell: u32,
    /// `InitSyn`s dropped because the stack could not make the session's link: the image's table
    /// of frame buffers had none free.
    pub refused_no_link: u32,
    /// `InitSyn`s dropped because the node's sessions offer a width of sequence numbers the
    /// build's `sn-resolution` domain leaves out: no session of the node can be accepted until
    /// its parameters change.
    pub refused_sn_resolution: u32,
    /// Datagrams from a peer with no session that were not an `InitSyn`.
    pub strays: u32,
}

impl ListenerCounts {
    /// `InitSyn`s answered with nothing, whatever table said no.
    pub fn refused(&self) -> u32 {
        self.refused_no_lane
            .saturating_add(self.refused_no_session_slot)
            .saturating_add(self.refused_no_pump_cell)
            .saturating_add(self.refused_no_task_cell)
            .saturating_add(self.refused_no_link)
            .saturating_add(self.refused_sn_resolution)
    }
}

/// What one [`SessionListener::accept_pass`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AcceptPass {
    /// Sessions admitted (at most one per pass: the new session reads its
    /// `InitSyn` before anything behind it is looked at).
    pub admitted: u32,
    /// `InitSyn`s dropped for want of a lane or a table cell.
    pub refused: u32,
    /// Strays dropped.
    pub strays: u32,
}

/// What the image is given for an `InitSyn` it may admit: the listener's socket the
/// new session reads and sends through, and the lane that keeps the session's peer
/// apart from the others'. The socket goes into the session's link and the lane into
/// its pump ([`Self::into_link`], `SessionHost::admit`); dropping the admission, which
/// is what a refusal does, gives the lane back.
pub struct Admission {
    /// The listener's socket the session reads and sends through.
    socket: &'static RefCell<SessionRxSocket>,
    /// The lane the session reads its datagrams through.
    pub lane: LaneGuard,
}

impl Admission {
    /// The socket the admitted session's link reads and sends through, the listener's,
    /// lent to the session only its own peer's datagrams, and the lane the session holds
    /// for as long as it runs. `link` is the handle lwIP is polled through.
    pub fn into_link<L: Deref<Target = LwipLink> + Clone>(
        self,
        link: L,
    ) -> (LwipDatagram<L>, LaneGuard) {
        (
            LwipDatagram::listened(link, self.socket, self.lane.peer),
            self.lane,
        )
    }

    /// The peer that sent the `InitSyn`, as lwIP names it (the address word in
    /// network byte order, and the port).
    pub fn peer(&self) -> (u32, u16) {
        self.lane.peer
    }
}

/// The table the lanes live in, with its capacity erased: a lane gives itself
/// back through this when it drops.
trait LaneTable {
    fn release(&self, index: usize);
}

/// One accepted session's claim on a lane of its listener: the peer the session
/// belongs to, to which the session's link is bound, and which is how the
/// session picks its datagrams out of the one queue (its socket lends it only a
/// datagram whose source is [`peer`](Self::peer) and leaves the others').
/// Dropping it frees the lane, so the table is free again exactly when the
/// session's task ends: its pump holds it.
pub struct LaneGuard {
    table: &'static dyn LaneTable,
    index: usize,
    peer: Peer,
}

impl LaneGuard {
    /// The peer this lane belongs to.
    pub fn peer(&self) -> (u32, u16) {
        self.peer
    }
}

impl Drop for LaneGuard {
    fn drop(&mut self) {
        self.table.release(self.index);
    }
}

/// The listener an image declares: one socket, up to `LANES` accepted sessions.
///
/// ```ignore
/// static LISTENER: SessionListener<3> = SessionListener::new();
/// LISTENER.listen(bind_session_rx(&link, 7447)?)?;
/// // once per executor pass, from a task or the firmware's tick:
/// LISTENER.accept_pass(&link, &mut |admission| host.admit(admission, ..).map(drop));
/// ```
///
/// `LANES` is how many sessions the listener can have open at once. An image whose
/// session table also holds sessions it dialled declares the listener with the
/// number it accepts at most; the session table still bounds the sum.
pub struct SessionListener<const LANES: usize> {
    socket: OnceCell<RefCell<SessionRxSocket>>,
    peers: [Cell<Option<Peer>>; LANES],
    counts: Cell<ListenerCounts>,
    /// The most lanes that have belonged to a session at once: zero-sized unless the build keeps
    /// the mark (`pool-monitor`), so the listener is the size it was.
    high: Cell<wz_session_core::pool_gauge::HighWater>,
}

// SAFETY: the profile's rule, stated in the module's last paragraph. The listener is
// touched by the one cooperative task that drives its sessions, never from an
// interrupt, so no two threads reach it; `Sync` is what a `static` needs of it.
unsafe impl<const LANES: usize> Sync for SessionListener<LANES> {}

impl<const LANES: usize> LaneTable for SessionListener<LANES> {
    fn release(&self, index: usize) {
        self.peers[index].set(None);
    }
}

impl<const LANES: usize> SessionListener<LANES> {
    /// A listener with no socket and every lane free, for a `static`.
    pub const fn new() -> Self {
        Self {
            socket: OnceCell::new(),
            peers: [const { Cell::new(None) }; LANES],
            counts: Cell::new(ListenerCounts {
                admitted: 0,
                refused_no_lane: 0,
                refused_no_session_slot: 0,
                refused_no_pump_cell: 0,
                refused_no_task_cell: 0,
                refused_no_link: 0,
                refused_sn_resolution: 0,
                strays: 0,
            }),
            high: Cell::new(wz_session_core::pool_gauge::HighWater::new()),
        }
    }

    /// Start listening on `socket`, a session socket bound on the port the node
    /// accepts on. Once: a listener that already has a socket hands the new one
    /// back.
    pub fn listen(&'static self, socket: SessionRxSocket) -> Result<(), SessionRxSocket> {
        self.socket
            .set(RefCell::new(socket))
            .map_err(RefCell::into_inner)
    }

    /// How many sessions the listener can hold open.
    pub const fn capacity(&self) -> usize {
        LANES
    }

    /// How many lanes belong to a session now.
    pub fn in_use(&self) -> usize {
        self.peers
            .iter()
            .filter(|lane| lane.get().is_some())
            .count()
    }

    /// What the listener has decided so far.
    pub fn counts(&self) -> ListenerCounts {
        self.counts.get()
    }

    /// How many `InitSyn`s were answered with nothing, whichever table said no.
    pub fn refused(&self) -> u32 {
        self.counts.get().refused()
    }

    /// How many datagrams the listening socket dropped because its queue was full
    /// (`LwipUdpSocket::rx_drop_count`), `0` before it listens.
    pub fn rx_drops(&self) -> u32 {
        self.socket
            .get()
            .map_or(0, |socket| socket.borrow().rx_drop_count())
    }

    fn count(&self, bump: impl FnOnce(&mut ListenerCounts)) {
        let mut counts = self.counts.get();
        bump(&mut counts);
        self.counts.set(counts);
    }

    fn lane_of(&self, peer: Peer) -> Option<usize> {
        self.peers.iter().position(|lane| lane.get() == Some(peer))
    }

    fn reserve(&'static self, peer: Peer) -> Option<LaneGuard> {
        let index = self.peers.iter().position(|lane| lane.get().is_none())?;
        self.peers[index].set(Some(peer));
        #[cfg(feature = "pool-monitor")]
        {
            let mut mark = self.high.get();
            mark.note(self.in_use());
            self.high.set(mark);
        }
        Some(LaneGuard {
            table: self,
            index,
            peer,
        })
    }

    /// Drop the datagram at the head of the queue, unread.
    fn drop_head(socket: &RefCell<SessionRxSocket>) {
        socket.borrow_mut().consume_recv();
    }

    /// Decide what to do with what has arrived, as far as it can be decided
    /// without a session to read it: drive lwIP's input path, then look at the
    /// head of the socket's queue until something is left for a session to read.
    ///
    /// `admit` is offered an [`Admission`] for each `InitSyn` from a peer with no
    /// session and answers whether it built the session. It must claim everything
    /// the session needs before it returns `Ok`, and build nothing it does not
    /// keep: that is the whole of the claim-before-answer rule, since the
    /// listener sends nothing itself and a session that does not exist cannot.
    /// Call it once per executor pass.
    pub fn accept_pass(
        &'static self,
        link: &LwipLink,
        admit: &mut dyn FnMut(Admission) -> Result<(), DialRefused>,
    ) -> AcceptPass {
        let mut pass = AcceptPass::default();
        let Some(socket) = self.socket.get() else {
            return pass;
        };
        link.poll_loopback();
        link.check_timeouts();
        loop {
            let head = socket.borrow().peek_recv().map(|datagram| {
                (
                    (datagram.src_addr, datagram.src_port),
                    is_init_syn(datagram.data),
                )
            });
            let Some((peer, init_syn)) = head else {
                return pass;
            };
            if self.lane_of(peer).is_some() {
                // A peer with a session: its session reads the datagram.
                return pass;
            }
            if !init_syn {
                Self::drop_head(socket);
                self.count(|counts| counts.strays = counts.strays.saturating_add(1));
                pass.strays += 1;
                continue;
            }
            let Some(lane) = self.reserve(peer) else {
                Self::drop_head(socket);
                self.count(|counts| {
                    counts.refused_no_lane = counts.refused_no_lane.saturating_add(1);
                });
                pass.refused += 1;
                continue;
            };
            match admit(Admission { socket, lane }) {
                Ok(()) => {
                    self.count(|counts| counts.admitted = counts.admitted.saturating_add(1));
                    pass.admitted += 1;
                    return pass;
                }
                Err(why) => {
                    Self::drop_head(socket);
                    self.count(|counts| match why {
                        DialRefused::Link(_) => {
                            counts.refused_no_link = counts.refused_no_link.saturating_add(1);
                        }
                        DialRefused::Open(OpenRefused::SessionSlot) => {
                            counts.refused_no_session_slot =
                                counts.refused_no_session_slot.saturating_add(1);
                        }
                        DialRefused::Open(OpenRefused::PumpCell) => {
                            counts.refused_no_pump_cell =
                                counts.refused_no_pump_cell.saturating_add(1);
                        }
                        DialRefused::Open(OpenRefused::Task(_)) => {
                            counts.refused_no_task_cell =
                                counts.refused_no_task_cell.saturating_add(1);
                        }
                        DialRefused::Open(OpenRefused::SnResolution(_)) => {
                            counts.refused_sn_resolution =
                                counts.refused_sn_resolution.saturating_add(1);
                        }
                    });
                    pass.refused += 1;
                }
            }
        }
    }
}

/// The lanes say their state as a pool (`pool-monitor`): the lanes, those that belong to a
/// session, the most that did at once where the build keeps the mark, and the `InitSyn`s dropped
/// for want of a lane. The `InitSyn`s another table refused are those tables'.
impl<const LANES: usize> wz_session_core::pool_gauge::PoolGauge for SessionListener<LANES> {
    fn pool_stat(&self, name: &'static str) -> wz_session_core::pool_gauge::PoolStat {
        wz_session_core::pool_gauge::PoolStat {
            name,
            capacity: u32::try_from(LANES).unwrap_or(u32::MAX),
            in_use: u32::try_from(self.in_use()).unwrap_or(u32::MAX),
            high_water: self.high.get().get(),
            refused: u64::from(self.counts.get().refused_no_lane),
        }
    }
}

/// The listener lists its lanes as `listener-lanes`; a node lists it with its session host as
/// `(&host, &listener)`.
impl<const LANES: usize> wz_session_core::pool_gauge::PoolList for SessionListener<LANES> {
    fn visit_pools(&self, visit: &mut dyn FnMut(wz_session_core::pool_gauge::PoolStat)) {
        visit(wz_session_core::pool_gauge::PoolGauge::pool_stat(
            self,
            "listener-lanes",
        ));
    }
}

impl<const LANES: usize> Default for SessionListener<LANES> {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::ListenerCounts;

    /// An `InitSyn` dropped for the node's width of sequence numbers is one the listener answered
    /// with nothing, beside those a table refused.
    #[test]
    fn a_refusal_of_the_width_counts_among_the_refused() {
        let counts = ListenerCounts {
            refused_no_lane: 1,
            refused_sn_resolution: 2,
            ..ListenerCounts::default()
        };
        assert_eq!(counts.refused(), 3);
    }

    /// An `InitSyn` dropped because the stack had no buffer for its session's link is one the
    /// listener answered with nothing too.
    #[test]
    fn a_refusal_of_the_link_counts_among_the_refused() {
        let counts = ListenerCounts {
            refused_no_session_slot: 1,
            refused_no_link: 4,
            ..ListenerCounts::default()
        };
        assert_eq!(counts.refused(), 5);
    }
}
