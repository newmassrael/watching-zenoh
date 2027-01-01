// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The rest of a frame its stream did not take, in a build whose sends wait for no stream
//! (`keeps-rest`): the one place it is kept and written on from. The rest stays in the record the
//! frame was encoded in, no byte of it copied, and is written from there by the next step that
//! finds the stream room: a send behind it, or the turn of the session the stream's room woke.
//! Until then the link has no room for another frame, which whoever asks it is answered
//! ([`LinkRoom::Congested`]).
//!
//! All it asks of a stream is how many bytes a write took ([`super::StreamSocket::write`]), so a
//! socket of the host's and a transport the program supplies are written on alike. A build without
//! it writes each frame whole in the call that sends it (`super::in_call`).

use wz_session_core::tx_ring::Clear;

use super::*;
#[cfg(wz_waits_in_call)]
use crate::session_drive::ReadBy;

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Whether the link owes the stream anything (a frame or the rest of one, or a unit of the
    /// framing's own). A send half another holder has now may be writing what is owed, and is
    /// answered as owing: a question that waits for nothing never takes for paid a debt a send
    /// beside it is paying.
    pub(super) fn owes(&self) -> bool {
        match self.tx.try_hold() {
            Some(tx) => self.owes_held(&tx),
            None => true,
        }
    }

    /// [`Self::owes`], under `tx`, the hold of the send half: a record of its ring the stream may
    /// take now, or a unit of the framing's own. Out of line: every step that asks whether the link
    /// owes its stream asks here, one body for all.
    #[inline(never)]
    pub(super) fn owes_held(&self, tx: &TxHold<'_, C>) -> bool {
        (tx.region().owes() && !tx.region().parked()) || self.framing().owes_control()
    }

    /// No rest is told apart from what else the ring owes ([`Self::owes_held`]), which every step
    /// of the link writes.
    pub(super) fn rest_leads(&self) -> bool {
        false
    }

    /// Whether a write to the stream returns without waiting for it: always for a stream that
    /// writes without waiting ([`StreamSocket::WRITES_NOW`]), and for one that does not only while
    /// it says it has room now. A write is made under the holds a send is made under, so one that
    /// could wait for the peer is left published for the next step instead. Never while the link
    /// awaits the answer to its opening request: what it is handed waits until the answer
    /// upgrades it.
    pub(super) fn may_write(&self) -> bool {
        !self.framing().opening()
            && (self.stream_socket().writes_now() || self.stream_socket().wait_writable(0).0)
    }

    /// Write the framing's own units, once no record is begun before them: `true` once nothing
    /// of them is left (or the stream failed, which ends the link). `took` is set once the
    /// stream takes a byte of them.
    pub(super) fn write_control(&self, tx: &TxHold<'_, C>, took: &mut bool) -> bool {
        match self.framing().write_control(&mut |bytes| {
            let taken = self.stream_socket().write(bytes)?;
            *took |= taken > 0;
            Ok(taken)
        }) {
            Ok(done) => done,
            Err(e) => {
                self.fail(tx, e);
                true
            }
        }
    }

    /// Write what the ring has published, record after record in the order the session was lent
    /// them, and then the framing's own units, without waiting: done once nothing is left to
    /// write now (or the link has ended, which drops what was published), not done when the
    /// stream took less than all of it (or would not take bytes without waiting), the rest the
    /// ring's one tail, written first by the next step that finds the stream room; and whether
    /// the stream took bytes of it. A record published behind one the session still writes waits
    /// for it. Out of line: every step of the link writes through it, one body for all of them.
    #[inline(never)]
    pub(super) fn write_owed(&self, tx: &TxHold<'_, C>) -> Wrote {
        // Every write of what is owed writes what was parked too.
        tx.ring_moves().unpark();
        let mut took = false;
        loop {
            if self.unwritable() {
                self.discard(tx);
                return Wrote { done: true, took };
            }
            // A unit of the framing's own the stream took part of is finished before a record
            // starts: a frame's bytes inside it would make the stream no unit the peer reads.
            if self.framing().control_begun() {
                if !(self.may_write() && self.write_control(tx, &mut took)) {
                    return Wrote { done: false, took };
                }
                continue;
            }
            #[cfg(feature = "quic")]
            let Some(mark) = tx.region().first_mark() else {
                let done = !self.framing().owes_control()
                    || self.may_write() && self.write_control(tx, &mut took);
                return Wrote { done, took };
            };
            #[cfg(not(feature = "quic"))]
            if !tx.region().owes() {
                let done = !self.framing().owes_control()
                    || self.may_write() && self.write_control(tx, &mut took);
                return Wrote { done, took };
            }
            if !self.may_write() {
                return Wrote { done: false, took };
            }
            let mut failed = None;
            let mut short = false;
            // A stream whose writes may stand (`StreamSocket::write_posted`) leaves the rest of
            // the record standing (`None`) where the stack has no room for it; any other takes
            // what it has room for in the call, the rest written by the next step that finds it.
            #[cfg(feature = "posted-writes")]
            let written = tx.ring_moves().write_first_posted(|rest: &[u8]| {
                // SAFETY: the first published record stays the ring's first, its bytes where they
                // lie, while a write of its rest stands (`TxRegion::write_first_posted`), and
                // nothing writes a published record's bytes; every write of the link to the stream
                // goes through this walk or leads the ring, so none is made while a record is
                // owed; what is published is dropped only once the stream ended what stood
                // (`Self::discard`), and the ring goes after the stream (the field order of
                // `StreamFlow`).
                #[cfg(feature = "quic")]
                let written = if self.stream_socket().completes_from_buffer() {
                    unsafe { self.stream_socket().write_posted(rest) }
                } else {
                    self.stream_socket()
                        .write_lane(rest, Priority::from_wire(mark))
                        .map(Some)
                };
                #[cfg(not(feature = "quic"))]
                let written = unsafe { self.stream_socket().write_posted(rest) };
                match written {
                    Ok(Some(taken)) => {
                        short = taken < rest.len();
                        took |= taken > 0;
                        Some(taken)
                    }
                    Ok(None) => {
                        short = true;
                        None
                    }
                    Err(e) => {
                        failed = Some(e);
                        Some(0)
                    }
                }
            });
            #[cfg(all(not(feature = "posted-writes"), feature = "quic"))]
            let written = tx.ring_moves().write_first(|rest| {
                match self
                    .stream_socket()
                    .write_lane(rest, Priority::from_wire(mark))
                {
                    Ok(taken) => {
                        short = taken < rest.len();
                        took |= taken > 0;
                        taken
                    }
                    Err(e) => {
                        failed = Some(e);
                        0
                    }
                }
            });
            #[cfg(all(
                not(feature = "posted-writes"),
                not(feature = "quic"),
                not(any(test, wz_link_parks))
            ))]
            let written =
                tx.ring_moves()
                    .write_first(|rest| match self.stream_socket().write(rest) {
                        Ok(taken) => {
                            short = taken < rest.len();
                            took |= taken > 0;
                            taken
                        }
                        Err(e) => {
                            failed = Some(e);
                            0
                        }
                    });
            // Every record published one after another goes to the stream in one write.
            #[cfg(all(
                not(feature = "posted-writes"),
                not(feature = "quic"),
                any(test, wz_link_parks)
            ))]
            let written = tx.ring_moves().write_published(|parts| {
                let handed = parts
                    .iter()
                    .fold(0usize, |sum, part| sum.saturating_add(part.len()));
                match self.stream_socket().write_gather(parts) {
                    Ok(taken) => {
                        short = taken < handed;
                        took |= taken > 0;
                        taken
                    }
                    Err(e) => {
                        failed = Some(e);
                        0
                    }
                }
            });
            if took {
                tx.note_took();
            }
            // A record no write can leave ends the link as a write the stream failed does.
            if written.is_err() {
                failed = Some(SocketFault::RING_BROKEN);
            }
            if let Some(e) = failed {
                self.fail(tx, e);
                return Wrote { done: true, took };
            }
            if short {
                return Wrote { done: false, took };
            }
        }
    }

    /// The record `slot` names: a slot's name says nothing more, as no write waits.
    #[inline(always)]
    pub(super) fn record_of(slot: TxSlot) -> (TxSlot, bool) {
        (slot, false)
    }

    /// Write `frame`, published under `mark` and leading the ring, as far as the stream takes it
    /// without waiting: how many bytes it took. None where a unit of the framing's own the stream
    /// took part of goes first ([`Self::settle`]).
    pub(super) fn write_frame(
        &self,
        _tx: &TxHold<'_, C>,
        frame: &[u8],
        mark: u8,
        _last: bool,
    ) -> Result<usize, SocketFault> {
        if self.framing().control_begun() || !self.may_write() {
            return Ok(0);
        }
        #[cfg(feature = "quic")]
        return self
            .stream_socket()
            .write_lane(frame, Priority::from_wire(mark));
        #[cfg(not(feature = "quic"))]
        {
            let _ = mark;
            self.stream_socket().write(frame)
        }
    }

    /// Write what a frame just published (`through`) leaves to write now: a unit of the framing's
    /// own the stream took part of, or one owed once the frame is written whole, and what was
    /// published behind the frame. A stream that took part of the frame, or none, has no room now:
    /// the rest is written by the next step that finds it room, or left standing on the stack now
    /// by a stream whose writes may stand, whose completion is that room.
    pub(super) fn settle(&self, tx: &TxHold<'_, C>, through: &wz_session_core::tx_ring::Through) {
        let short = through.taken.is_some_and(|taken| taken < through.published);
        if self.framing().control_begun()
            || (short && self.stream_socket().completes_from_buffer())
            || (!short && (through.owes || self.framing().owes_control()))
        {
            self.write_owed(tx);
        }
    }

    /// Whether a frame may not go to the stream now whatever room it has: before the answer to the
    /// link's opening request, and behind a unit of the framing's own.
    #[cfg(any(
        wz_link_parks,
        all(
            test,
            wz_many_records,
            not(any(feature = "quic", feature = "posted-writes"))
        )
    ))]
    pub(super) fn holds_frames_back(&self) -> bool {
        self.framing().opening() || self.framing().owes_control()
    }

    /// Write what is owed as far as the stream takes it, unless a send holds the send half now:
    /// that send writes it, and the caller, the link's reader, does not wait for it.
    pub(super) fn write_rest(&self) {
        if let Some(tx) = self.tx.try_hold() {
            if self.owes_held(&tx) {
                self.write_owed(&tx);
            }
        }
    }

    /// [`Self::write_rest`] on a link about to end, with what was left to leave later.
    pub(super) fn write_rest_last(&self) {
        if let Some(tx) = self.tx.try_hold() {
            self.write_owed(&tx);
        }
    }

    /// Wait a tick of the link's service for the stream's room and write on, on a link that owes
    /// its stream: `false`, nothing waited for, on one that owes nothing, and on one that awaits
    /// its opening answer, which writes nothing until it arrives.
    pub(super) fn waited_to_write(&self) -> bool {
        if !self.owes() || self.framing().opening() {
            return false;
        }
        if self.stream_socket().wait_writable(SERVICE_WAIT_US).0 {
            if let Some(tx) = self.tx.try_hold() {
                self.write_owed(&tx);
            }
        }
        true
    }

    // A link that awaits the answer to its opening request writes nothing whatever room the
    // stream has, so what it owes is no reason to wait for room: a wait on room would end at
    // once, and again, until the answer its receive reads (`Self::open`) arrived.
    //
    // A link whose socket failed a write owes its session the step that ends it
    // (`Self::owes_its_end`): a sender told so wakes the reader, whose wait for input the end of a
    // datagram socket would never end, and the reader's wait for room ends at once on a stream that
    // failed.
    //
    // A datagram socket takes each datagram whole at its send, so a datagram link's ring owes
    // nothing. One with a datagram kept for its socket's room, by it, its session or a sender, owes
    // that, and one left what the program's next step writes owes it.
    pub(crate) fn owes_write(&self) -> bool {
        #[cfg(feature = "app-link")]
        let kept = self.tx.keeps_for_room() || self.tx.keeps_for_step();
        #[cfg(not(feature = "app-link"))]
        let kept = self.tx.keeps_for_room();
        if kept {
            return true;
        }
        self.owes_its_end() || (!self.framing().opening() && self.owes())
    }

    pub(crate) fn took_owed(&self) -> bool {
        self.tx.take_took()
    }

    // A datagram is taken whole as it is sent, so a datagram link owes nothing.
    #[cfg(feature = "reader-never-waits")]
    pub(crate) fn takes_nothing_ms(&self, now_ms: u64) -> u32 {
        self.stream().map_or(0, |state| {
            state.nothing_taken_ms(now_ms, self.tx.owes_untaken())
        })
    }

    // A datagram socket's stack counts nothing of its peer.
    pub(crate) fn peer_counts(&self) -> Option<crate::session_drive::PeerCounts> {
        self.stream()?;
        self.stream_socket().peer_counts()
    }

    // The peer's end, read here, is read again by the close's turns; what the stack counts of it is
    // read once, so its first turn tells what moved since and not that it was first asked.
    pub(crate) fn silent_for(&self, silent_us: u64) {
        let Some(state) = self.stream() else {
            return;
        };
        let Some(mut reading) = self.free_reading() else {
            return;
        };
        // A thread stopped in the middle of a send has the half for as long: the close is told nothing
        // of the silence, and counts it from its first turn.
        let Some(tx) = self.tx.try_hold() else {
            return;
        };
        if self.read_peer(reading.right.lend()) != PeerRead::Quiet {
            return;
        }
        // What a close that ended counted lies in the same word.
        if close_ended(state.close_due_us(&tx)) {
            return;
        }
        if let Some(counts) = self.stream_socket().peer_counts() {
            state.counted(&tx, counts);
            state.silent_for(&tx, silent_us);
        }
    }

    // A send half another holder has is that holder's to tell of as it lets go. One that is free
    // answers what its last holder found of the ring as it let go, read with no hold of it: what
    // a send left owed is known where it wrote, as a write under a transmit lock knows it.
    pub(crate) fn owes_write_if_free(&self) -> Option<bool> {
        if self.owes_its_end() {
            return Some(true);
        }
        if self.framing().opening() {
            return Some(false);
        }
        self.tx
            .owed_if_free()
            .map(|owed| owed || self.framing().owes_control())
    }

    // The question of room now (`Self::room_for` waits on it): the link writes what its ring has
    // published as far as the stream takes it now, and has room while its ring has room for a frame
    // as long as the longest: a stream that is full shows as a ring that is. A ring that owes the stream nothing
    // is held only by the frames the session holds lent, which the session's own sends settle (a
    // message joins its open batch, or the batch is sent and its room lent again, as zenoh-pico
    // appends to the batch its one write buffer holds or flushes it first), so a message that may
    // join one has room. One that asks for bytes of its own (`lend`) has room where it is lent
    // them, so a ring whose every frame is lent has none for it whatever it owes: told there was, its
    // sender would write nothing and wait for nothing. The question waits for the send half
    // whatever its message, as a send does: the half is a ring, not a transmit lock. Its holders are
    // a send on the link, which the place the link's sends are made under (the face's or the
    // session's) keeps from standing beside this question, and the read's writes, which never wait.
    // A message that finds no room is the sender's to wait for, with none of the session's holds:
    // nothing of it is numbered or written yet. A link that writes nothing more, one whose write the
    // question itself met failing among them, answers so (`LinkRoom::Gone`): a frame built for it would
    // be one its link did not write. With `lend` the room is taken as it is found, lent under the same
    // hold that found it.
    pub(super) fn room_now(&self, lend: bool, lane: TxLane) -> (RoomAnswer, Option<TxLent>) {
        let free = RoomAnswer::at_once(LinkRoom::Free);
        let tx = self.tx.hold();
        #[cfg(wz_room_promises)]
        if !self.room_past_promises(&tx, lane) {
            return (RoomAnswer::at_once(LinkRoom::Congested), None);
        }
        // One take of the ring answers whether it owes the stream and lends, where the framing owes
        // nothing of its own: the walk of what is owed has nothing to write then.
        if lend
            && !self.framing().owes_control()
            && !self.framing().control_begun()
            && !self.unwritable()
        {
            match tx.region().lend_clear(usize::MAX, self.headroom(), lane) {
                Clear::Granted(lent) => return (free, Some(lent)),
                Clear::Full => return (RoomAnswer::at_once(LinkRoom::Congested), None),
                Clear::Owed => {}
            }
        }
        self.room_owed(&tx, lend, lane)
    }

    // The room of a link that may owe its stream, which is written first (`Self::room_now`).
    // Out of line: a send whose link owes nothing is lent its room in one take of the ring.
    #[inline(never)]
    fn room_owed(
        &self,
        tx: &TxHold<'_, C>,
        lend: bool,
        lane: TxLane,
    ) -> (RoomAnswer, Option<TxLent>) {
        let free = RoomAnswer::at_once(LinkRoom::Free);
        self.write_owed(tx);
        if self.unwritable() {
            return (RoomAnswer::at_once(LinkRoom::Gone), None);
        }
        let (room, lent) = if lend {
            let lent = tx.region().lend_for(usize::MAX, self.headroom(), lane);
            (lent.is_some(), lent)
        } else {
            (tx.region().has_room_for(lane) || !self.owes_held(tx), None)
        };
        if room {
            (free, lent)
        } else {
            (RoomAnswer::at_once(LinkRoom::Congested), None)
        }
    }

    // Room the ring lacks waited for on the stream within `wait_us`, which only a session whose one
    // thread runs this one link asks (`SessionRuntime::LINKS_WAIT_FOR_ROOM`): with nothing beside
    // the send, the wait holds up no read and no other send, and the stream takes what the link
    // owes as its peer reads, as zenoh-pico's send waits in its socket's write. The ring is let go
    // of across the wait. Each wait counts at least a tick of the link's service, so a stream whose
    // answer of room its writes do not bear out still spends the wait, and no more than is left of
    // it. Bytes the session holds lent come back by its own send, so where the link owes nothing there
    // is no wait. Every other session asks with no wait, its owner waiting with the session's holds let
    // go of.
    pub(super) fn room_for(
        &self,
        lend: bool,
        lane: TxLane,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let wait_us = wait.wait_us();
        let now = self.room_now(lend, lane);
        if now.0.room != LinkRoom::Congested || wait_us == 0 || (lend && !self.owes()) {
            return now;
        }
        self.room_waited(lend, lane, wait_us)
    }

    /// The room of [`Self::room_for`] that the first ask did not find, waited for within `wait_us`,
    /// more than zero.
    // Out of line: the wait and the asks of it would lie on the frame of each send that finds room.
    #[cold]
    #[inline(never)]
    fn room_waited(&self, lend: bool, lane: TxLane, wait_us: u64) -> (RoomAnswer, Option<TxLent>) {
        let mut waited_us = 0u64;
        loop {
            let left_us = wait_us.saturating_sub(waited_us);
            let took_us = self.wait_writable_ahead(left_us);
            waited_us = waited_us.saturating_add(took_us.max(SERVICE_WAIT_US).min(left_us));
            let (answer, lent) = self.room_now(lend, lane);
            if answer.room != LinkRoom::Congested || waited_us >= wait_us || (lend && !self.owes())
            {
                // The send that waited is one its link failed, however the link ended.
                #[cfg(wz_waits_in_call)]
                if waited_us > 0 && self.unwritable() {
                    self.tx.hold().note_ended_a_wait();
                }
                let answer = RoomAnswer {
                    room: answer.room,
                    waited_us,
                };
                return (answer, lent);
            }
        }
    }

    /// The wait of [`Self::room_for`] for the stream's room, `left_us` at most: how long it took.
    /// Where the one thread that sends is the one that reads the link, the link is read ahead
    /// meanwhile and the wait ends as its peer leaves, the link then failed.
    fn wait_writable_ahead(&self, left_us: u64) -> u64 {
        #[cfg(wz_waits_in_call)]
        if Self::READS_AHEAD {
            let mut took_us = 0u64;
            while let Some(input) = self.read_ahead(ReadBy::Sender) {
                let left_us = left_us.saturating_sub(took_us);
                let (woke, waited_us) = self.stream_socket().wait_to_write(left_us, input);
                took_us = took_us.saturating_add(waited_us);
                match woke {
                    WriteWake::Input if left_us > 0 => {}
                    WriteWake::PeerLeft => {
                        self.fail(&self.tx.hold(), SocketFault::PEER_LEFT);
                        break;
                    }
                    _ => break,
                }
            }
            return took_us;
        }
        self.stream_socket().wait_writable(left_us).1
    }
}

// The stream whose writes stand and the helpers that hand it frames are the link's tests'
// (`super::super::tests`), which a build without this module tests a link dropped over too.
#[cfg(all(test, feature = "posted-writes"))]
mod tests {
    use super::super::tests::{batch, ring_is_free, send_frame, sending, Sending};
    use super::*;

    /// A frame the stream has no room for is left standing on its stack from where it lies in the
    /// ring, once, as the send finds no room: a frame sent behind it waits, the stream is handed the
    /// same bytes again and nothing else is written meanwhile, and once the write completes the walk
    /// takes it and writes the next. Turned red by a walk that writes a stream whose writes may
    /// stand in the call (`write_owed` handing the record to `ErasedSocket::write`), which leaves
    /// none standing, or by a send whose short write leaves its rest for a later step
    /// (`hand_over`).
    #[test]
    fn a_frame_the_stream_has_no_room_for_stands_where_it_lies_until_it_completes() {
        let link = sending();
        let stream = link.held::<Sending>();
        stream.takes.set(Some(3));
        assert_eq!(send_frame(&link, b"first"), LinkSendOutcome::Sent);
        assert_eq!(stream.posts.get(), 1, "the rest left standing by the send");
        assert_eq!(*stream.sent.borrow(), batch(b"first")[..3].to_vec());
        assert_eq!(stream.stood_for(), Some(batch(b"first")[3..].to_vec()));
        assert!(link.owes());

        assert_eq!(send_frame(&link, b"next"), LinkSendOutcome::Sent);
        link.service();
        assert_eq!(
            stream.posts.get(),
            1,
            "a write stands: none is posted again"
        );
        assert_eq!(
            *stream.sent.borrow(),
            batch(b"first")[..3].to_vec(),
            "nothing written meanwhile"
        );

        stream.takes.set(None);
        stream.complete();
        link.service();
        let mut whole = batch(b"first");
        whole.extend(batch(b"next"));
        assert_eq!(*stream.sent.borrow(), whole);
        assert_eq!(
            stream.moved_under.get(),
            0,
            "every call was handed the bytes the write stood for"
        );
        assert!(!link.owes());
    }

    /// A link that ends while a write of a record stands ends that write before it drops what was
    /// published: the bytes the write stood for are as they were when it is ended, and the ring
    /// lends its whole room after. Turned red by a link that drops what was published with the write
    /// still standing (`StreamFlow::discard` not asking `end_posted_write`), whose ring lends the
    /// record's bytes again while the stack may still read them.
    #[test]
    fn a_link_that_ends_while_a_write_stands_ends_it_before_it_drops_the_ring() {
        let link = sending();
        let stream = link.held::<Sending>();
        stream.takes.set(Some(0));
        assert_eq!(send_frame(&link, b"stand"), LinkSendOutcome::Sent);
        assert_eq!(stream.posts.get(), 1, "the frame stands whole");
        link.close(wz_session_core::link::CloseWait::Room);
        assert_eq!(
            stream.ended_with.borrow().as_deref(),
            Some(&batch(b"stand")[..]),
            "ended with its bytes where they lay"
        );
        assert_eq!(stream.stood_for(), None);
        assert!(!link.owes());
        assert!(ring_is_free(&link));
    }
}
