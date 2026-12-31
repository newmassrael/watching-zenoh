// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The frames a datagram link keeps in its ring: a fragment that is not due yet (`fragment-pacing`),
//! and a datagram the socket had no room for as it was handed (`multicast-send-hold`), on the link of
//! a group whose session asks it and on a unicast link over the program's transport (`app-link`).
//! Every later frame waits behind a kept one, and the link writes what it keeps once its session
//! tells it a time at or past its due. A kept frame's sender was answered sent, so it leaves the
//! queue only as the socket takes it, or with the link.

use core::cell::Cell;

use wz_session_core::byte_cells::CellFlag;
use wz_session_core::fragment_pacing::FragmentPacer;
use wz_session_core::link::{
    LinkDropCause, LinkRoom, LinkSendOutcome, RoomAnswer, RoomWait, TxSlot,
};

#[cfg(wz_room_promises)]
use wz_session_core::link::records::TxLane;
#[cfg(wz_room_promises)]
use wz_session_core::qos::Priority;

use super::datagram::{most_us, NO_ROOM};
use super::{DatagramPeer, StreamFlow, SERVICE_WAIT_US};
use crate::atomic::{AtomicBool, AtomicU8, Ordering};
use crate::erased_socket::PlacedSockets;
use crate::udp_link::SERVICE_WAIT_MS;

/// How many frames a link that paces its fragments keeps at once, at most: as many as its ring
/// holds records, each kept frame lying in the record it was lent, so the ring is the writer's
/// queue and a sender waits for room only while the ring is full (`fragment-pacing`).
pub const PACED_FRAMES: usize = wz_session_core::tx_ring::RING_RECORDS;

// `Paced::count` counts them in a byte.
const _: () = assert!(PACED_FRAMES <= u8::MAX as usize);

/// Where in the ring the record `ahead` places past `from` lies, for `from` in the ring and
/// `ahead` at most its length: the count wraps at the ring's end. Written without a remainder,
/// which a build whose ring holds one record would take of one.
const fn ring_index(from: usize, ahead: usize) -> usize {
    let at = from.wrapping_add(ahead);
    match at.checked_sub(PACED_FRAMES) {
        Some(wrapped) => wrapped,
        None => at,
    }
}

/// A frame the link keeps: the slot it lies in and where in it.
#[derive(Clone, Copy)]
struct KeptFrame {
    slot: TxSlot,
    start: u32,
    len: u32,
}

/// The queue of a datagram link's writer: the frames handed to it that are not due yet, or that
/// its socket had no room for, in the order they were handed, each still in the slot it was
/// encoded in, and the time its session told it last. The link reads no clock: a frame comes
/// due by the time its session tells it (`BoxedLinkDriver::pace_to`), or that a hold of its
/// socket took.
pub(super) struct Paced {
    /// The pacer, where the link's session paces; `None` paces nothing.
    pacer: Cell<Option<FragmentPacer>>,
    /// The time the session told last, in its microseconds, moved on by each hold.
    told_us: Cell<u64>,
    kept: [Cell<Option<KeptFrame>>; PACED_FRAMES],
    /// Where the first kept frame lies in `kept`.
    first: Cell<usize>,
    /// How many frames are kept: written as the rest is, by a sender or a step that holds the
    /// link's sends, and a word because the link's reader asks it with nothing of them held
    /// ([`Self::keeps_any`]).
    count: AtomicU8,
    /// Whether a kept frame's write ended the link's writer: every later send is answered so.
    gone: Cell<bool>,
    /// Whether the link keeps a frame its socket had no room for as it was handed
    /// (`multicast-send-hold`), whose sender would be answered that it was lost.
    #[cfg(feature = "multicast-send-hold")]
    holds: Cell<bool>,
    /// Whether the socket had no room for the first kept frame when it was last offered it: a
    /// word, as what the link's reader waits for is read off it (`StreamFlow::room_wait`).
    refused: AtomicBool,
    /// Whether a frame the socket had no room for is offered again once it has (`app-link`), which
    /// the read of the link waits for, and not at the tick. No session paces such a link
    /// (`SessionLinks::GROUPS_HOLD`), so nothing it keeps has a time of its own.
    #[cfg(feature = "app-link")]
    by_room: Cell<bool>,
}

impl Paced {
    pub(super) const fn new() -> Self {
        Self {
            pacer: Cell::new(None),
            told_us: Cell::new(0),
            kept: [const { Cell::new(None) }; PACED_FRAMES],
            first: Cell::new(0),
            count: AtomicU8::new(0),
            gone: Cell::new(false),
            #[cfg(feature = "multicast-send-hold")]
            holds: Cell::new(false),
            refused: AtomicBool::new(false),
            #[cfg(feature = "app-link")]
            by_room: Cell::new(false),
        }
    }

    /// Keep what the socket has no room for as it is handed from here on where `holds`. A group's
    /// link is the heap profile's.
    #[cfg(all(
        feature = "multicast-send-hold",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    pub(super) fn hold_refused(&self, holds: bool) {
        self.holds.set(holds);
    }

    /// Offer what the socket had no room for again once it has, where `by_room`.
    #[cfg(all(feature = "app-link", feature = "alloc", not(feature = "session-slot")))]
    pub(super) fn offer_by_room(&self, by_room: bool) {
        self.by_room.set(by_room);
    }

    /// Whether the link keeps a frame its socket had no room for.
    pub(super) fn refused(&self) -> bool {
        self.refused.load(Ordering::Acquire)
    }

    /// Whether the link keeps a frame now, read with nothing held.
    fn keeps_any(&self) -> bool {
        self.count.load(Ordering::Acquire) != 0
    }

    /// Whether the link keeps frames at all: it paces, or it holds what its socket refuses.
    fn keeps(&self) -> bool {
        self.pacer.get().is_some() || self.holds()
    }

    pub(super) fn holds(&self) -> bool {
        #[cfg(feature = "multicast-send-hold")]
        {
            self.holds.get()
        }
        #[cfg(not(feature = "multicast-send-hold"))]
        {
            false
        }
    }

    fn front(&self) -> Option<KeptFrame> {
        if !self.keeps_any() {
            return None;
        }
        self.kept.get(self.first.get()).and_then(Cell::get)
    }

    fn pop(&self) {
        if let Some(cell) = self.kept.get(self.first.get()) {
            cell.set(None);
        }
        self.first.set(ring_index(self.first.get(), 1));
        let count = self.count.load(Ordering::Relaxed);
        self.count.store(count.saturating_sub(1), Ordering::Release);
    }

    /// Keep `frame` behind the others; `false` where the queue is full.
    fn push(&self, frame: KeptFrame) -> bool {
        let count = self.count.load(Ordering::Relaxed);
        let ahead = usize::from(count);
        if ahead >= PACED_FRAMES {
            return false;
        }
        if let Some(cell) = self.kept.get(ring_index(self.first.get(), ahead)) {
            cell.set(Some(frame));
        }
        self.count.store(count.saturating_add(1), Ordering::Release);
        true
    }
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Pace the link's fragments as `pacer` says and answer whether the link keeps frames its
    /// session must tell it the time for (`BoxedLinkDriver::pace_fragments`): a datagram link that
    /// paces or holds what its socket refused does; a stream's writes no datagram and keeps none.
    pub(crate) fn pace_fragments(&self, pacer: Option<FragmentPacer>) -> bool {
        let Some(peer) = self.datagram() else {
            return false;
        };
        peer.paced.pacer.set(pacer);
        peer.paced.keeps()
    }

    /// Have the link keep what its socket has no room for, as one opened so does
    /// (`Opening::of_group`).
    #[cfg(all(
        test,
        feature = "multicast-send-hold",
        feature = "alloc",
        not(feature = "session-slot")
    ))]
    pub(crate) fn hold_refused(&self) {
        if let Some(peer) = self.datagram() {
            peer.paced.hold_refused(true);
        }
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
        // What the last sender let the frames kept wait is none of a frame's no sender asked for.
        #[cfg(wz_sends_wait)]
        if !peer.paced.keeps_any() {
            peer.let_wait(0);
        }
    }

    /// When the first frame kept is due (`BoxedLinkDriver::paced_due_us`): one the socket had no
    /// room for is offered again at the tick a link is served by, or at no time
    /// (`NO_DUE`) where the link says it owes its stack a write until the socket has room
    /// (`Self::note_refused`).
    pub(crate) fn paced_due_us(&self) -> Option<u64> {
        let peer = self.datagram()?;
        let first = peer.paced.front()?;
        let told_us = peer.paced.told_us.get();
        if peer.paced.refused() {
            #[cfg(feature = "app-link")]
            if peer.paced.by_room.get() {
                return Some(wz_session_core::due_word::NO_DUE);
            }
            const TICK_US: u64 = SERVICE_WAIT_MS as u64 * 1_000;
            return Some(told_us.saturating_add(TICK_US));
        }
        let wait_us = peer.paced.pacer.get().map_or(0, |mut pacer| {
            pacer.wait_before(&self.kept_head(first), told_us)
        });
        Some(told_us.saturating_add(wait_us))
    }

    /// Whether the link keeps a frame (`BoxedLinkDriver::keeps_paced`).
    pub(crate) fn keeps_paced(&self) -> bool {
        self.datagram().is_some_and(|peer| peer.paced.keeps_any())
    }

    /// The first byte of the kept frame `frame`, the header that names it a fragment or not:
    /// none for a frame of no bytes, which is no fragment.
    fn kept_head(&self, frame: KeptFrame) -> [u8; 1] {
        let at = usize::try_from(frame.start).unwrap_or(usize::MAX);
        let head = self
            .tx
            .hold()
            .region()
            .read(frame.slot, at, 1, |bytes| bytes.first().copied())
            .flatten();
        [head.unwrap_or(0)]
    }

    /// Write the kept frames due by the time told, in the order they were handed: the first one
    /// not due yet, or that the socket has no room for, stops the walk, and every frame behind it
    /// waits for it, as a writer's queue keeps its order.
    pub(super) fn write_due(&self, peer: &DatagramPeer) {
        let told_us = peer.paced.told_us.get();
        while let Some(first) = peer.paced.front() {
            let mut pacer = peer.paced.pacer.get();
            if pacer
                .as_mut()
                .is_some_and(|pacer| pacer.wait_before(&self.kept_head(first), told_us) > 0)
                || !self.write_kept(peer, first)
            {
                break;
            }
            if let Some(pacer) = pacer.as_mut() {
                pacer.wrote(told_us);
            }
            peer.paced.pacer.set(pacer);
        }
    }

    /// Write every kept frame now, the pacing set aside: what a link does before its Close, after
    /// which no time is told it. One the socket still has no room for is lost with the link.
    pub(crate) fn write_kept_now(&self) {
        let Some(peer) = self.datagram() else {
            return;
        };
        while let Some(first) = peer.paced.front() {
            if !self.write_kept(peer, first) {
                self.let_go_kept(peer, first);
            }
        }
        // Nothing is kept for the socket's room any more.
        self.note_refused(peer, false);
    }

    /// Whether the first frame kept is one the socket had no room for as it was last offered, told
    /// the send half where the link's reader is to wait for that room (`TxHold::note_for_room`).
    fn note_refused(&self, peer: &DatagramPeer, refused: bool) {
        #[cfg(feature = "app-link")]
        if refused != peer.paced.refused() && peer.paced.by_room.get() {
            self.tx.hold().note_for_room(refused);
        }
        peer.paced.refused.store(refused, Ordering::Release);
    }

    /// Offer the first kept frame `frame` to the socket, and let go of it unless the socket had no
    /// room for it: whether it did. The session was answered when it handed the frame over, so one
    /// refused for want of room stays, whatever the link does with one it is handed; a write that
    /// ends the link's writer is answered to its next send instead.
    fn write_kept(&self, peer: &DatagramPeer, frame: KeptFrame) -> bool {
        let (start, len) = (frame.start as usize, frame.len as usize);
        let written = self.sent_with_room(peer, || {
            self.tx
                .hold()
                .region()
                .read(frame.slot, start, len, |bytes| {
                    self.send_datagram(peer, bytes)
                })
                .unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize))
        });
        let refused = written == NO_ROOM;
        self.note_refused(peer, refused);
        if refused {
            return false;
        }
        self.let_go_kept(peer, frame);
        if written == LinkSendOutcome::Dropped(LinkDropCause::WriterGone) {
            peer.paced.gone.set(true);
        }
        true
    }

    /// Give back the record of the first kept frame `frame`, kept no more.
    fn let_go_kept(&self, peer: &DatagramPeer, frame: KeptFrame) {
        peer.paced.pop();
        self.tx.hold().ring_moves().abort(frame.slot);
    }

    /// The answer to a frame handed back in slot `slot` at `start .. start + len`, on a link
    /// that keeps frames: `None` to write it now, as a link that keeps none does, where nothing is
    /// kept and the frame is due; else it is kept behind what is, and answered as sent, or refused
    /// as a frame outside its slot is. A link that holds what its socket refuses offers it here,
    /// where it lies, and keeps it once refused.
    pub(super) fn keep_paced(
        &self,
        peer: &DatagramPeer,
        slot: TxSlot,
        start: usize,
        len: usize,
    ) -> Option<LinkSendOutcome> {
        if !peer.paced.keeps() {
            return None;
        }
        if peer.paced.gone.get() {
            self.tx.hold().ring_moves().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::WriterGone));
        }
        let (Ok(at), Ok(long)) = (u32::try_from(start), u32::try_from(len)) else {
            self.tx.hold().ring_moves().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        };
        let frame = KeptFrame {
            slot,
            start: at,
            len: long,
        };
        let told_us = peer.paced.told_us.get();
        let mut pacer = peer.paced.pacer.get();
        let head = self.kept_head(frame);
        let due = pacer
            .as_mut()
            .is_none_or(|pacer| pacer.wait_before(&head, told_us) == 0);
        if peer.paced.front().is_none() && due {
            // Written now: the pacer's run counts it.
            if let Some(pacer) = pacer.as_mut() {
                pacer.wrote(told_us);
            }
            if !peer.paced.holds() {
                peer.paced.pacer.set(pacer);
                return None;
            }
            let written = self
                .tx
                .hold()
                .region()
                .read(slot, start, len, |bytes| self.send_datagram(peer, bytes));
            let refused = written == Some(NO_ROOM);
            self.note_refused(peer, refused);
            if !refused {
                peer.paced.pacer.set(pacer);
                self.tx.hold().ring_moves().abort(slot);
                return Some(written.unwrap_or(LinkSendOutcome::Dropped(LinkDropCause::Oversize)));
            }
        }
        // A frame past its slot would be refused only at its write, after the session was told
        // it was sent: it is refused now, as a frame written at once is.
        let fits = len > 0
            && self
                .tx
                .hold()
                .region()
                .read(slot, start, len, |_| ())
                .is_some();
        if !fits {
            self.tx.hold().ring_moves().abort(slot);
            return Some(LinkSendOutcome::Dropped(LinkDropCause::Oversize));
        }
        if !peer.paced.push(frame) {
            // Each kept frame lies in a record of the ring, which holds no more than the queue,
            // so a frame handed back finds room; one that does not is written now, not lost.
            return None;
        }
        Some(LinkSendOutcome::Sent)
    }

    /// Whether the link holds room it promised a sender.
    pub(super) fn promises_room(&self) -> bool {
        #[cfg(wz_room_promises)]
        {
            self.tx.hold().promised() > 0
        }
        #[cfg(not(wz_room_promises))]
        {
            false
        }
    }

    /// Whether the ring has room for a frame past those the link promised room.
    pub(super) fn has_room_past_promises(&self) -> bool {
        let tx = self.tx.hold();
        #[cfg(wz_room_promises)]
        if tx.promised() > 0 {
            let past = tx.promised().saturating_add(1);
            return tx
                .region()
                .has_room_for_frames(past, TxLane::of(Priority::DEFAULT));
        }
        tx.region().has_room()
    }

    /// The room the link's ring has, waited for within `wait` on a link that keeps frames,
    /// `None` on one that keeps none: the first kept frame's due ends a wait for room its write
    /// frees, and the socket holds the sender until then (`DatagramSocket::hold_for`), each hold
    /// moving the time told on by what it took. A ring full of frames the session holds lent waits
    /// for none of its own: the session's own sends settle them. A socket that cannot hold answers
    /// congestion at once. Behind a frame the socket had no room for, whatever the ring's room, the
    /// sender waits on the socket itself (`DatagramSocket::wait_to_send`), and an answer of room its
    /// send does not find spends a tick of the wait, as `Self::waited_for_room` counts one.
    pub(super) fn wait_paced(&self, peer: &DatagramPeer, wait: RoomWait) -> Option<RoomAnswer> {
        if !peer.paced.keeps() {
            return None;
        }
        let budget_us = most_us(wait);
        let mut waited_us = 0u64;
        // What the last answer of room took less than a tick.
        let mut short_us = 0u64;
        let room = loop {
            // A kept frame of a link that holds none it is handed for its socket waits in its write,
            // of the wait asked here.
            #[cfg(wz_sends_wait)]
            let let_us = peer.let_wait(budget_us.saturating_sub(waited_us));
            self.write_due(peer);
            #[cfg(wz_sends_wait)]
            {
                let in_writes_us = let_us.saturating_sub(peer.may_wait_us());
                waited_us = waited_us.saturating_add(u64::from(in_writes_us));
            }
            if peer.paced.gone.get() {
                break LinkRoom::Gone;
            }
            if peer.paced.refused() {
                waited_us = waited_us.saturating_add(short_us).min(budget_us);
                let left_us = budget_us.saturating_sub(waited_us);
                if left_us == 0 {
                    break LinkRoom::Congested;
                }
                let (ready, took_us) = self.datagram_socket().wait_writable(left_us);
                let before_us = waited_us;
                waited_us = self.told_on(peer, waited_us, took_us);
                short_us = SERVICE_WAIT_US.saturating_sub(waited_us.saturating_sub(before_us));
                if !ready {
                    break LinkRoom::Congested;
                }
                continue;
            }
            if self.has_room_past_promises() {
                break LinkRoom::Free;
            }
            let left_us = budget_us.saturating_sub(waited_us);
            let Some(due_us) = self.paced_due_us() else {
                // The rest of the ring is lent to the session's own sends, or promised.
                break if self.promises_room() {
                    LinkRoom::Congested
                } else {
                    LinkRoom::Free
                };
            };
            let step_us = left_us.min(due_us.saturating_sub(peer.paced.told_us.get()));
            if step_us == 0 {
                break LinkRoom::Congested;
            }
            let (held, took_us) = self.datagram_socket().hold_for(step_us);
            if !held {
                break LinkRoom::Congested;
            }
            waited_us = self.told_on(peer, waited_us, took_us);
        };
        Some(RoomAnswer { room, waited_us })
    }

    /// The time told moved on by the `took_us` a hold or a wait of the socket took, and what the
    /// sender waited in all past the `waited_us` before it: one that took no time is counted a
    /// microsecond, so a wait always ends.
    fn told_on(&self, peer: &DatagramPeer, waited_us: u64, took_us: u64) -> u64 {
        let took_us = took_us.max(1);
        peer.paced
            .told_us
            .set(peer.paced.told_us.get().saturating_add(took_us));
        waited_us.saturating_add(took_us)
    }
}

#[cfg(test)]
mod tests {
    use super::{ring_index, PACED_FRAMES};

    /// Red if the ring's index skips a record, runs past the ring's end or does not wrap there:
    /// from each record, each step ahead is the next record in turn, and a whole turn ends where
    /// it began, in a ring of one record as in a longer one.
    #[test]
    fn a_ring_index_steps_each_record_in_turn_and_wraps_at_the_end() {
        for from in 0..PACED_FRAMES {
            let mut at = from;
            for ahead in 0..=PACED_FRAMES {
                assert_eq!(ring_index(from, ahead), at, "{ahead} ahead of {from}");
                assert!(
                    at < PACED_FRAMES,
                    "{ahead} ahead of {from} lies past the ring"
                );
                let next = at.wrapping_add(1);
                at = if next == PACED_FRAMES { 0 } else { next };
            }
            assert_eq!(
                ring_index(from, PACED_FRAMES),
                from,
                "a whole turn from {from}"
            );
        }
    }
}
