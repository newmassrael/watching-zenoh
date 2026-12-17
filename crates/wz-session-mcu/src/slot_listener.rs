// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The acceptor of the slot profile, written once for every stack whose datagram socket lends each
//! datagram where it queued it: ONE listening socket that holds up to `LANES` accepted sessions,
//! and claims what a session needs BEFORE it answers the peer that asked for it (fixed-memory step
//! S6, exhaustion case R1).
//!
//! ## Why a listener, and why the claim comes first
//!
//! UDP has no connections: every peer that wants a session sends its `InitSyn` to the one port the
//! node listens on, and a stack binds one socket to a port. A node that holds several sessions on
//! one port therefore reads them all from ONE socket and tells the peers apart by the address each
//! datagram came from, as upstream's UDP listener does with a link per source address. The socket
//! and its lanes are the engine's (`wz_runtime_coop::udp_lanes`); what a datagram from a peer with
//! no lane opens is this listener's.
//!
//! The session is what answers a peer, so the answer cannot come before the session exists: this
//! listener never replies by itself. It looks at the head of the socket's queue and decides, for
//! the peer that sent it:
//!
//! - a peer that already has a session (a lane): the datagram stays where it is for that session to
//!   read; the listener does nothing with it;
//! - a datagram that is not an `InitSyn` from a peer with no session: dropped and counted
//!   ([`ListenerCounts::strays`]), since a stray must not cost a slot;
//! - an `InitSyn` from a peer with no session: the listener RESERVES a lane, then offers the image
//!   the means to build the session ([`Admission`]). Whatever the image claims for it (a session
//!   slot, a pump cell, a task cell: `crate::slot_host`) is claimed before the session can run,
//!   and a session that cannot run is never built, so nothing is sent. Only when the image says
//!   yes does the datagram stay at the head, now a peer with a session, for the new session to read
//!   and answer. When it says no, or no lane is free, the datagram is DROPPED and the refusal is
//!   COUNTED ([`ListenerCounts::refused`], by reason): the peer gets no `InitAck` and no `Close`,
//!   because a `Close` would need the very slot that was not there, and it retries on its own
//!   timer.
//!
//! Nothing here allocates: the lanes are a fixed table in the `static` the image declares, the
//! sessions' sockets are the one socket, and a refusal is a counter. Like the session table, the
//! listener is `Sync` by the profile's rule (one cooperative task on one core drives every
//! session), not by anything a compiler can check.

use core::cell::Cell;
use core::net::SocketAddr;

use wz_runtime_coop::udp_lanes::{LaneHold, LaneOf, LaneSocket, PortLane, SharedPort};
use wz_runtime_coop::udp_link::DatagramSocket;
use wz_session_core::datagram_peer::is_init_syn;
use wz_session_core::pool_gauge::{HighWater, PoolGauge, PoolList, PoolStat};

use crate::slot_host::{DialRefused, OpenRefused};

/// What a listener has decided, since it was placed. Every datagram it did not leave for a session
/// is in exactly one of these.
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
    /// Every count zero, for a `static`.
    const NONE: Self = Self {
        admitted: 0,
        refused_no_lane: 0,
        refused_no_session_slot: 0,
        refused_no_pump_cell: 0,
        refused_no_task_cell: 0,
        refused_no_link: 0,
        refused_sn_resolution: 0,
        strays: 0,
    };

    /// `InitSyn`s answered with nothing, whatever table said no.
    pub fn refused(&self) -> u32 {
        self.refused_no_lane
            .saturating_add(self.refused_no_session_slot)
            .saturating_add(self.refused_no_pump_cell)
            .saturating_add(self.refused_no_task_cell)
            .saturating_add(self.refused_no_link)
            .saturating_add(self.refused_sn_resolution)
    }

    /// Count a refusal by the table that said no.
    fn refusal(&mut self, why: &DialRefused) {
        let count = match why {
            DialRefused::Link(_) => &mut self.refused_no_link,
            DialRefused::Open(OpenRefused::SessionSlot) => &mut self.refused_no_session_slot,
            DialRefused::Open(OpenRefused::PumpCell) => &mut self.refused_no_pump_cell,
            DialRefused::Open(OpenRefused::Task(_)) => &mut self.refused_no_task_cell,
            DialRefused::Open(OpenRefused::SnResolution(_)) => &mut self.refused_sn_resolution,
        };
        *count = count.saturating_add(1);
    }
}

/// What one [`SessionListener::accept_pass`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AcceptPass {
    /// Sessions admitted (at most one per pass: the new session reads its `InitSyn` before
    /// anything behind it is looked at).
    pub admitted: u32,
    /// `InitSyn`s dropped for want of a lane or a table cell.
    pub refused: u32,
    /// Strays dropped.
    pub strays: u32,
}

/// What the image is given for an `InitSyn` it may admit: the socket the new session's link reads
/// and sends through, the listener's lent only its peer's datagrams, and the lane that keeps the
/// session's peer apart from the others'. The socket goes into the session's link and the lane
/// into its pump ([`Self::into_link`]); dropping the admission, which is what a refusal does,
/// gives the lane back.
pub struct Admission<S: DatagramSocket + 'static> {
    socket: LaneOf<S>,
    lane: LaneHold<S>,
    peer: SocketAddr,
}

impl<S: DatagramSocket + 'static> Admission<S> {
    /// The socket the admitted session's link reads and sends through, and the lane the session
    /// holds for as long as it runs.
    pub fn into_link(self) -> (LaneSocket<S>, LaneHold<S>) {
        self.into_link_beside()
    }

    /// [`Self::into_link`] for a stack whose links of their own hold a socket of another type
    /// `D` than the listener's: a `dtls/` stack, whose dials hold a sealed socket of their own and
    /// whose listener a sealed port (`wz_runtime_coop::dtls_slot::DtlsSocketOf`).
    pub fn into_link_beside<D>(self) -> (LaneSocket<S, D>, LaneHold<S>) {
        (self.socket.beside(), self.lane)
    }

    /// The peer that sent the `InitSyn`.
    pub fn peer(&self) -> SocketAddr {
        self.peer
    }
}

/// The listener an image declares: one socket, up to `LANES` accepted sessions.
///
/// ```ignore
/// static LISTENER: SessionListener<Socket, 3> = SessionListener::new();
/// LISTENER.listen(socket)?;
/// // once per executor pass, from a task or the firmware's tick:
/// LISTENER.accept_pass(&mut |admission| host.admit(admission, ..).map(drop));
/// ```
///
/// `LANES` is how many sessions the listener can have open at once. An image whose session table
/// also holds sessions it dialled declares the listener with the number it accepts at most; the
/// session table still bounds the sum.
pub struct SessionListener<S, const LANES: usize> {
    counts: Cell<ListenerCounts>,
    /// The most lanes that have belonged to a session at once: zero-sized unless the build keeps
    /// the mark (`pool-monitor`).
    high: Cell<HighWater>,
    port: SharedPort<S, [PortLane; LANES]>,
}

// SAFETY: the profile's rule, stated in the module's last paragraph. The listener is touched by
// the one cooperative task that drives its sessions, never from an interrupt, so no two threads
// reach it; `Sync` is what a `static` needs of it.
unsafe impl<S, const LANES: usize> Sync for SessionListener<S, LANES> {}

impl<S, const LANES: usize> SessionListener<S, LANES> {
    /// A listener with no socket and every lane free, for a `static`.
    pub const fn new() -> Self {
        Self {
            counts: Cell::new(ListenerCounts::NONE),
            high: Cell::new(HighWater::new()),
            port: SharedPort::new(),
        }
    }
}

impl<S, const LANES: usize> Default for SessionListener<S, LANES> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: DatagramSocket + 'static, const LANES: usize> SessionListener<S, LANES> {
    /// Start listening on `socket`, bound on the port the node accepts on. Once: a listener that
    /// already has a socket hands the new one back.
    pub fn listen(&self, socket: S) -> Result<(), S> {
        self.port.listen(socket)
    }

    /// The socket the listener reads, once it listens.
    pub fn socket(&self) -> Option<&S> {
        self.port.socket()
    }

    /// How many sessions the listener can hold open.
    pub const fn capacity(&self) -> usize {
        LANES
    }

    /// How many lanes belong to a session now.
    pub fn in_use(&self) -> usize {
        self.port.in_use()
    }

    /// What the listener has decided so far.
    pub fn counts(&self) -> ListenerCounts {
        self.counts.get()
    }

    /// How many `InitSyn`s were answered with nothing, whichever table said no.
    pub fn refused(&self) -> u32 {
        self.counts.get().refused()
    }

    fn count(&self, bump: impl FnOnce(&mut ListenerCounts)) {
        let mut counts = self.counts.get();
        bump(&mut counts);
        self.counts.set(counts);
    }

    /// Decide what to do with what has arrived, as far as it can be decided without a session to
    /// read it: let the socket take in what reached it (a stack with no threads queues a datagram
    /// only when its input path is polled, which a wait of no time does), then look at the head of
    /// the queue until something is left for a session to read.
    ///
    /// `admit` is offered an [`Admission`] for each `InitSyn` from a peer with no session and
    /// answers whether it built the session. It must claim everything the session needs before it
    /// returns `Ok`, and build nothing it does not keep: that is the whole of the
    /// claim-before-answer rule, since the listener sends nothing itself and a session that does
    /// not exist cannot. Call it once per executor pass. A socket whose read fails ends the pass,
    /// and the next pass reads it again.
    pub fn accept_pass(
        &'static self,
        admit: &mut dyn FnMut(Admission<S>) -> Result<(), DialRefused>,
    ) -> AcceptPass {
        let mut pass = AcceptPass::default();
        let Some(socket) = self.port.socket() else {
            return pass;
        };
        socket.wait_readable(0);
        loop {
            let Ok(Some((peer, init_syn))) = self
                .port
                .head(|datagram, from| (from, is_init_syn(datagram)))
            else {
                return pass;
            };
            if self.port.holds(peer) {
                // A peer with a session: its session reads the datagram.
                return pass;
            }
            if !init_syn {
                if self.port.drop_head().is_err() {
                    return pass;
                }
                self.count(|counts| counts.strays = counts.strays.saturating_add(1));
                pass.strays = pass.strays.saturating_add(1);
                continue;
            }
            let Some((lane, socket)) = self.port.reserve_lane(peer) else {
                if self.port.drop_head().is_err() {
                    return pass;
                }
                self.count(|counts| {
                    counts.refused_no_lane = counts.refused_no_lane.saturating_add(1);
                });
                pass.refused = pass.refused.saturating_add(1);
                continue;
            };
            #[cfg(feature = "pool-monitor")]
            {
                let mut mark = self.high.get();
                mark.note(self.in_use());
                self.high.set(mark);
            }
            match admit(Admission { socket, lane, peer }) {
                Ok(()) => {
                    self.count(|counts| counts.admitted = counts.admitted.saturating_add(1));
                    pass.admitted = pass.admitted.saturating_add(1);
                    return pass;
                }
                Err(why) => {
                    if self.port.drop_head().is_err() {
                        return pass;
                    }
                    self.count(|counts| counts.refusal(&why));
                    pass.refused = pass.refused.saturating_add(1);
                }
            }
        }
    }
}

/// The lanes say their state as a pool (`pool-monitor`): the lanes, those that belong to a
/// session, the most that did at once where the build keeps the mark, and the `InitSyn`s dropped
/// for want of a lane. The `InitSyn`s another table refused are those tables'.
impl<S: DatagramSocket + 'static, const LANES: usize> PoolGauge for SessionListener<S, LANES> {
    fn pool_stat(&self, name: &'static str) -> PoolStat {
        PoolStat {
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
impl<S: DatagramSocket + 'static, const LANES: usize> PoolList for SessionListener<S, LANES> {
    fn visit_pools(&self, visit: &mut dyn FnMut(PoolStat)) {
        visit(PoolGauge::pool_stat(self, "listener-lanes"));
    }
}

#[cfg(test)]
mod tests;
