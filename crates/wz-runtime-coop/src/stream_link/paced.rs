// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pacing of a datagram link's fragments (`fragment-pacing`): the link keeps a fragment that is
//! not due yet in its ring, behind which every later frame waits, and writes it once its session
//! tells it a time at or past its due.

use core::cell::Cell;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::fragment_pacing::FragmentPacer;
use wz_session_core::link::{
    LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot,
};

use super::{DatagramPeer, StreamFlow};
use crate::erased_socket::PlacedSockets;

/// How many frames a link that paces its fragments keeps at once, at most: as many as its ring
/// holds records, each kept frame lying in the record it was lent, so the ring is the writer's
/// queue and a sender waits for room only while the ring is full (`fragment-pacing`).
pub const PACED_FRAMES: usize = wz_session_core::tx_ring::RING_RECORDS;

/// A frame a link that paces its fragments keeps: the slot it lies in and where in it.
#[derive(Clone, Copy)]
struct KeptFrame {
    slot: TxSlot,
    start: u32,
    len: u32,
}

/// The queue of a datagram link's writer under the `datagram-fragment-pacing` policy: the frames
/// handed to it that are not due yet, in the order they were handed, each still in the slot it
/// was encoded in, and the time its session told it last. The link reads no clock: a frame comes
/// due by the time its session tells it (`BoxedLinkDriver::pace_to`), or that a hold of its
/// socket took.
pub(super) struct Paced {
    /// The pacer, where the link's session paces; `None` paces nothing.
    pacer: Cell<Option<FragmentPacer>>,
    /// The time the session told last, in its microseconds, moved on by each hold.
    told_us: Cell<u64>,
    kept: [Cell<Option<KeptFrame>>; PACED_FRAMES],
    /// Where the first kept frame lies in `kept`, and how many there are.
    first: Cell<usize>,
    count: Cell<usize>,
    /// Whether a kept frame's write ended the link's writer: every later send is answered so.
    gone: Cell<bool>,
}

impl Paced {
    pub(super) const fn new() -> Self {
        Self {
            pacer: Cell::new(None),
            told_us: Cell::new(0),
            kept: [const { Cell::new(None) }; PACED_FRAMES],
            first: Cell::new(0),
            count: Cell::new(0),
            gone: Cell::new(false),
        }
    }

    fn front(&self) -> Option<KeptFrame> {
        if self.count.get() == 0 {
            return None;
        }
        self.kept.get(self.first.get()).and_then(Cell::get)
    }

    fn pop(&self) {
        if let Some(cell) = self.kept.get(self.first.get()) {
            cell.set(None);
        }
        self.first
            .set(self.first.get().wrapping_add(1) % PACED_FRAMES);
        self.count.set(self.count.get().saturating_sub(1));
    }

    /// Keep `frame` behind the others; `false` where the queue is full.
    fn push(&self, frame: KeptFrame) -> bool {
        let count = self.count.get();
        if count >= PACED_FRAMES {
            return false;
        }
        if let Some(cell) = self
            .kept
            .get(self.first.get().wrapping_add(count) % PACED_FRAMES)
        {
            cell.set(Some(frame));
        }
        self.count.set(count.saturating_add(1));
        true
    }
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Pace the link's fragments as `pacer` says (`BoxedLinkDriver::pace_fragments`): a datagram
    /// link does, as its session tells it the time; a stream's writes no datagram and paces none.
    pub(crate) fn pace_fragments(&self, pacer: FragmentPacer) -> bool {
        let Some(peer) = self.datagram() else {
            return false;
        };
        peer.paced.pacer.set(Some(pacer));
        true
    }

    /// The session's time is `now_us` (`BoxedLinkDriver::pace_to`): the frames kept that are due
    /// by then are written. A time earlier than one told before moves nothing back.
    pub(crate) fn pace_to(&self, now_us: u64) {
        let Some(peer) = self.datagram() else {
            return;
        };
        let told_us = peer.paced.told_us.get().max(now_us);
        peer.paced.told_us.set(told_us);
        self.write_due(peer);
    }

    /// When the first frame kept is due (`BoxedLinkDriver::paced_due_us`).
    pub(crate) fn paced_due_us(&self) -> Option<u64> {
        let peer = self.datagram()?;
        let mut pacer = peer.paced.pacer.get()?;
        let first = peer.paced.front()?;
        let head = self.kept_head(first);
        let told_us = peer.paced.told_us.get();
        Some(told_us.saturating_add(pacer.wait_before(&head, told_us)))
    }

    /// The first byte of the kept frame `frame`, the header that names it a fragment or not:
    /// none for a frame of no bytes, which is no fragment.
    fn kept_head(&self, frame: KeptFrame) -> [u8; 1] {
        let at = usize::try_from(frame.start).unwrap_or(usize::MAX);
        [self.tx.hold().region().byte(frame.slot, at).unwrap_or(0)]
    }

    /// Write the kept frames due by the time told, in the order they were handed: the first one
    /// not due yet stops the walk, and every frame behind it waits for it, as a writer's queue
    /// keeps its order.
    fn write_due(&self, peer: &DatagramPeer) {
        let Some(mut pacer) = peer.paced.pacer.get() else {
            return;
        };
        let told_us = peer.paced.told_us.get();
        while let Some(first) = peer.paced.front() {
            let mut asked = pacer;
            if asked.wait_before(&self.kept_head(first), told_us) > 0 {
                break;
            }
            pacer = asked;
            peer.paced.pop();
            self.write_kept(peer, first);
            pacer.wrote(told_us);
        }
        peer.paced.pacer.set(Some(pacer));
    }

    /// Write every kept frame now, the pacing set aside: what a link does before its Close, after
    /// which no time is told it.
    pub(crate) fn write_kept_now(&self) {
        let Some(peer) = self.datagram() else {
            return;
        };
        while let Some(first) = peer.paced.front() {
            peer.paced.pop();
            self.write_kept(peer, first);
        }
    }

    /// Write the kept frame `frame` to the socket. The session was answered when it handed the
    /// frame over; a write that ends the link's writer is answered to its next send instead.
    fn write_kept(&self, peer: &DatagramPeer, frame: KeptFrame) {
        let (start, len) = (frame.start as usize, frame.len as usize);
        let written = self
            .tx
            .hold()
            .region()
            .send_now(frame.slot, start, len, |bytes| {
                self.send_datagram(peer, bytes)
            });
        if written == Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone)) {
            peer.paced.gone.set(true);
        }
    }

    /// The answer to a frame handed back in slot `slot` at `start .. start + len`, on a link
    /// that paces its fragments: `None` to write it now, as a link that paces nothing does, where
    /// nothing is kept and the frame is due; else it is kept behind what is, and answered as
    /// sent, or refused as a frame outside its slot is.
    pub(super) fn keep_paced(
        &self,
        peer: &DatagramPeer,
        slot: TxSlot,
        start: usize,
        len: usize,
    ) -> Option<LinkSendOutcome> {
        let mut pacer = peer.paced.pacer.get()?;
        if peer.paced.gone.get() {
            self.tx.hold().region().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone));
        }
        let (Ok(at), Ok(long)) = (u32::try_from(start), u32::try_from(len)) else {
            self.tx.hold().region().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        };
        let frame = KeptFrame {
            slot,
            start: at,
            len: long,
        };
        let told_us = peer.paced.told_us.get();
        if peer.paced.front().is_none() && pacer.wait_before(&self.kept_head(frame), told_us) == 0 {
            // Written now: the pacer's run counts it.
            pacer.wrote(told_us);
            peer.paced.pacer.set(Some(pacer));
            return None;
        }
        // A frame past its slot would be refused only at its write, after the session was told
        // it was sent: it is refused now, as a frame written at once is.
        let fits = start
            .checked_add(len)
            .and_then(|end| end.checked_sub(1))
            .is_some_and(|last| self.tx.hold().region().byte(slot, last).is_some());
        if !fits {
            self.tx.hold().region().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        }
        if !peer.paced.push(frame) {
            // Each kept frame lies in a record of the ring, which holds no more than the queue,
            // so a frame handed back finds room; one that does not is written now, not lost.
            return None;
        }
        Some(LinkSendOutcome::Sent)
    }

    /// The room the link's ring has, waited for within `wait` on a link that paces its
    /// fragments, `None` on one whose session paces none: the first kept frame's due ends a wait for room its write frees, and the socket
    /// holds the sender until then (`DatagramSocket::hold_for`), each hold moving the time told
    /// on by what it took. A ring full of frames the session holds lent waits for none of its own:
    /// the session's own sends settle them. A socket that cannot hold answers congestion at once.
    pub(super) fn wait_paced(&self, peer: &DatagramPeer, wait: RoomWait) -> Option<RoomAnswer> {
        peer.paced.pacer.get()?;
        let budget_us = match wait {
            RoomWait::Drop { wait_us } | RoomWait::Block { wait_us } => wait_us,
        };
        let mut waited_us = 0u64;
        loop {
            self.write_due(peer);
            if peer.paced.gone.get() {
                return Some(RoomAnswer {
                    room: LinkRoom::Gone,
                    waited_us,
                });
            }
            if self.tx.hold().region().has_room() {
                return Some(RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us,
                });
            }
            let Some(due_us) = self.paced_due_us() else {
                return Some(RoomAnswer {
                    room: LinkRoom::Free,
                    waited_us,
                });
            };
            let left_us = budget_us.saturating_sub(waited_us);
            let step_us = left_us.min(due_us.saturating_sub(peer.paced.told_us.get()));
            if step_us == 0 {
                return Some(RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us,
                });
            }
            let (held, took_us) = self.datagram_socket().hold_for(step_us);
            if !held {
                return Some(RoomAnswer {
                    room: LinkRoom::Congested,
                    waited_us,
                });
            }
            // A hold that took no time is counted a microsecond, so the wait always ends.
            let took_us = took_us.max(1);
            waited_us = waited_us.saturating_add(took_us);
            peer.paced
                .told_us
                .set(peer.paced.told_us.get().saturating_add(took_us));
        }
    }
}
