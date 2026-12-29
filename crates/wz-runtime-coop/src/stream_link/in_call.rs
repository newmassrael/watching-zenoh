// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A frame written whole in the call that sends it: the stream is handed the frame where the
//! session encoded it, and what it did not take is handed to it again once it has room, as
//! zenoh-pico's send does in its socket's write under its transmit lock
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`). No read and no service
//! of the link writes.
//!
//! A send waits for a stream that takes nothing as long as a message that may not be dropped does,
//! or for as long as its lease leaves where that is shorter; each byte the stream takes gives it the
//! whole wait again. What the end of the wait costs is the message and never the link: a link ends
//! for its time by its lease alone (`wz_session_core::drive`), as zenoh-pico keeps the transport a
//! send of it failed on (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`). A frame the stream took no
//! byte of is let go, for the session's expiry policy to settle. One it took in part was sent, and
//! its rest stays first in the ring (`TxHalf::rest_left`), as a peer that reads again reads it where
//! it stopped: the next send of the link, its KeepAlive or its close writes the rest on before
//! anything of its own, and until it is written the link has no room. The rest is not waited for
//! under the lease, as the wait is made under what the send holds, a transmit lock its session's
//! other sends wait behind, so the session's other peers would miss its KeepAlives. A stream that
//! took nothing for a whole wait is asked once for each frame behind and waited for by none, for the
//! same reason. The wait never holds what the link's reader steps under.
//!
//! The peer may leave inside that wait. A stream with a reader on another thread is told so by it
//! ([`StreamFlow::end_wait`]). In a build of one thread nothing else reads the link while the send
//! waits, so the send reads it ahead: the wait ends on the stream's input too, which is kept
//! behind what the link holds for its next receive, and looked through for the peer's Close, and
//! no further ([`StreamFlow::read_ahead`]). Every form's wait ends as the peer ends its stream.
//! What is read ahead is handed over by the reads after the call, as the callbacks it may run are
//! the program's, which is inside its own send.

use core::sync::atomic::fence;

use wz_session_core::wire_const::T_MID_CLOSE;

use super::*;

/// Whether the ring may hold a record behind the one written: frames published out of the order
/// they were lent in, or left for a later write.
const MANY: bool = wz_session_core::tx_ring::RING_RECORDS > 1;

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Whether the thread that sends is the one that reads the link, so a send that waits reads it
    /// ahead: where the link's cells are one thread's.
    const READS_AHEAD: bool = !<C::Count as wz_session_core::byte_cells::CountCell>::ATOMIC;

    /// Look for the peer's Close among the whole batches the link holds, for a send that waits for
    /// its stream's room, what the stream holds read behind them first where `reads`: whether the
    /// read added input, so that more of it is worth a wait, or the failure of a link whose peer
    /// left. None is read while the session is handed a batch of the buffer, nor where the buffer
    /// is full, the pool has none, or the link reads through or in places of the stream's own. A
    /// Close behind another message of its batch, or in a batch written compressed, is the next
    /// receive's to find.
    // Cold and apart: a send reaches it only to wait.
    #[cold]
    #[inline(never)]
    fn read_ahead(&self, reads: bool) -> Result<bool, SocketFault> {
        let socket = self.stream_socket();
        // A read the stream completes into the buffer takes the input the wait is to end on, so
        // such a stream is read before the wait too.
        let posts = socket.completes_into_buffer();
        let reads = reads || posts;
        if self.rx.out.get()
            || self.reads_in_place()
            || (!reads && self.rx.spent.get() == self.rx.held.get())
        {
            return Ok(false);
        }
        #[cfg(feature = "handshake-sieve")]
        if self.reading_through() {
            return Ok(false);
        }
        #[cfg(feature = "ws")]
        if self.framing().opening() {
            return Ok(false);
        }
        let Ok(mut reading) = self.rx.reading.try_borrow_mut() else {
            return Ok(false);
        };
        let Reading { buf, right } = &mut *reading;
        let Some((bytes, holders)) = buf.bytes_watched() else {
            return Ok(false);
        };
        let pooled = holders.is_some();
        // A payload may keep the bytes below what was read, which a move to the front would write.
        let shared = holders.is_some_and(|count| count.get(Ordering::Acquire) > 1);
        // One posted is ended here, or found done, in the room the receive that posted it left it,
        // which nothing moved since.
        if posts {
            socket.wait_readable_by(right.lend(), 0);
            if matches!(socket.posted_read(), PostedRead::Pending) {
                return Ok(false);
            }
        }
        let mut start = self.rx.spent.get();
        let mut held = self.rx.held.get();
        if start > 0 && held == bytes.len() && !shared {
            if let Some(whole) = bytes.get_mut(..held).filter(|_| start < held) {
                whole.copy_within(start.., 0);
            }
            held = held.saturating_sub(start);
            start = 0;
        }
        let room = bytes.get_mut(held..).unwrap_or_default();
        let asked = room.len();
        let read = match asked {
            0 => None,
            _ if reads => self.read_ended(right.lend(), room)?,
            _ => None,
        };
        if read == Some(0) {
            return Err(SocketFault::PEER_LEFT);
        }
        let more = match read {
            Some(got) => got == asked,
            None => self.rx.behind.get().more(),
        };
        held = held.saturating_add(read.unwrap_or(0));
        self.rx.spent.set(start);
        self.rx.held.set(held);
        let first = self.front_of(bytes, start, held, false);
        self.rx.behind.set(Behind::after(Some(first), more));
        let (mut at, mut unit) = (start, first);
        loop {
            at = match unit {
                Front::Skip(used) if used > 0 => at.saturating_add(used),
                Front::Batch {
                    at: body,
                    len,
                    used,
                } if used > 0 => {
                    let body = at.saturating_add(body);
                    let header = bytes.get(body).filter(|_| len > 0);
                    if header.is_some_and(|header| header & 0x1F == T_MID_CLOSE) {
                        return Err(SocketFault::PEER_LEFT);
                    }
                    at.saturating_add(used)
                }
                Front::Closed => return Err(SocketFault::PEER_LEFT),
                _ => break,
            };
            unit = self.front_of(bytes, at, held, false);
        }
        // As the receive leaves it: a pool's buffer that holds nothing of the link's goes back.
        if pooled && start == held {
            self.rx.spent.set(0);
            self.rx.held.set(0);
            buf.idle();
        }
        Ok(read.is_some())
    }

    /// Whether a published record leads the ring unwritten: the rest of a frame its stream took in
    /// part, one published behind a frame the session still writes, which leaves with that frame, or
    /// one left for a later write.
    pub(super) fn owes_held(&self, tx: &TxHold<'_, C>) -> bool {
        (MANY || self.tx.rest_left())
            && tx.region().owes()
            && (self.tx.rest_left() || !tx.region().parked())
    }

    /// Whether the rest of a frame leads the ring, which any step of the link that may write
    /// writes on.
    pub(crate) fn leaves_rest(&self) -> bool {
        self.tx.rest_left()
    }

    /// Wait for the stream's room, `left_us` at most and no longer than a write of the link's waits
    /// whole, and not at all once such a wait was
    /// spent (`TxHalf::note_spent`): whether it has some, or the failure of a link whose peer left
    /// in the wait, and how long the wait took, which `left_us` is less by.
    // The one wait for room, a write's and a question's: out of line, so each asks by a call.
    #[inline(never)]
    fn wait_room(&self, left_us: &mut u64) -> (Result<bool, SocketFault>, u64) {
        let spent = self.tx.wait_spent();
        let told = StreamState::<C>::TOLD_BESIDE && !spent;
        if told {
            self.tx.note_waits();
            // A store and a load of two words, as `Self::end_wait`'s are: with a fence on each
            // side, either the wait read here is none or that call finds this sender waiting.
            fence(Ordering::SeqCst);
        }
        let whole_us = self.stream().map_or(0, StreamState::write_wait_us);
        let wait_us = match spent {
            true => 0,
            false => whole_us.min(*left_us),
        };
        let mut took_us = 0u64;
        // A link whose peer was found gone has its Close left to send, to a peer that may read on:
        // that waits for room alone.
        let watched = self.lost().is_none();
        // The peer's Close may lie in what the link holds already.
        let mut ahead = match Self::READS_AHEAD && watched {
            true => self.read_ahead(false).map(|_| true),
            false => Ok(false),
        };
        let room = loop {
            let input = match ahead {
                Ok(input) => input,
                Err(fault) => break Err(fault),
            };
            let (socket, left) = (self.stream_socket(), wait_us.saturating_sub(took_us));
            let (woke, waited_us) = match watched {
                true => socket.wait_to_write(left, input),
                false => {
                    let (room, waited_us) = socket.wait_writable(left);
                    (WriteWake::of_room(room), waited_us)
                }
            };
            took_us = took_us.saturating_add(waited_us);
            match woke {
                WriteWake::Room => break Ok(true),
                WriteWake::Spent => break Ok(false),
                WriteWake::PeerLeft => break Err(SocketFault::PEER_LEFT),
                // Input the link has no room for, or cannot read now, is waited for no more, so
                // each turn of the wait but the last adds to what the link holds.
                WriteWake::Input if Self::READS_AHEAD => ahead = self.read_ahead(true),
                WriteWake::Input => ahead = Ok(false),
            }
        };
        if told {
            self.tx.note_full(true);
        }
        if room == Ok(false) && wait_us == whole_us {
            self.tx.note_spent();
        }
        // Counted at least a tick, so a stream whose answer of room its writes do not bear out
        // still spends the wait.
        *left_us = wait_us.saturating_sub(took_us.max(SERVICE_WAIT_US));
        (room, took_us)
    }

    /// End the wait for room a sender is in, the link's peer gone and its waits told to be none
    /// ([`StreamState::wait_no_more`]). The read that says so waits behind that sender for the
    /// session's sends, so the wait would else run to its bound for a peer that reads nothing more.
    /// Only the end of the stream's sending half ends a wait on the stream, and nothing more could
    /// be written behind the frame it waits with; a link no sender waits on keeps that half, for
    /// its Close.
    pub(super) fn end_wait(&self) {
        if !StreamState::<C>::TOLD_BESIDE {
            return;
        }
        // The other side of `Self::wait_room`'s.
        fence(Ordering::SeqCst);
        if self.tx.waits() {
            self.stream_socket().shutdown();
        }
    }

    /// Hand the stream `bytes`, of a frame published under `mark` and begun already where `begun`,
    /// until it took them all, waiting for its room where it has none: how many it took. What it did
    /// not take of a frame it began is told as left (`TxHalf::rest_left`), and of a frame it did not
    /// begin it took none. With `offered` the bytes are such a rest: they are handed over as far as
    /// the stream takes them now, and waited for by whoever asks for the room they hold. The failure
    /// the link ends with is the stream's, or its peer's leaving.
    fn write_whole(
        &self,
        bytes: &[u8],
        begun: bool,
        offered: bool,
        mark: u8,
    ) -> Result<usize, SocketFault> {
        let mut waited = false;
        let written = self.write_waiting(bytes, begun, offered, mark, &mut waited);
        if waited && written.is_err() {
            self.tx.note_ended_a_wait();
        }
        written
    }

    /// The walk of [`Self::write_whole`], `waited` set once it waits for the stream's room.
    #[inline(always)]
    fn write_waiting(
        &self,
        bytes: &[u8],
        mut begun: bool,
        offered: bool,
        mark: u8,
        waited: &mut bool,
    ) -> Result<usize, SocketFault> {
        #[cfg(not(feature = "quic"))]
        let _ = mark;
        let socket = self.stream_socket();
        begun |= socket.takes_uncounted();
        let whole_us = if offered { 0 } else { u64::MAX };
        let mut rest = bytes;
        let mut left_us = whole_us;
        let mut full = false;
        // A stream whose write waits is asked first, its write saying nothing of the room left.
        let mut ready = socket.writes_now();
        loop {
            if ready {
                #[cfg(feature = "quic")]
                let taken = socket.write_lane(rest, Priority::from_wire(mark))?;
                #[cfg(not(feature = "quic"))]
                let taken = socket.write(rest)?;
                rest = rest.get(taken..).unwrap_or_default();
                if rest.is_empty() {
                    self.tx.note_rest(false);
                    self.tx.note_full(full);
                    return Ok(bytes.len());
                }
                full = true;
                if taken > 0 {
                    // Each byte taken gives the link its whole wait again.
                    self.tx.note_full(true);
                    begun = true;
                    left_us = whole_us;
                }
                if left_us == 0 {
                    break;
                }
            }
            *waited = true;
            if !self.wait_room(&mut left_us).0? {
                break;
            }
            ready = true;
        }
        if !offered {
            self.tx.note_spent();
        }
        if begun {
            // Nothing makes room for a peer told gone.
            if self.stream().is_some_and(StreamState::waits_no_more) {
                return Err(SocketFault::PEER_LEFT);
            }
            self.tx.note_rest(true);
        }
        Ok(bytes.len().saturating_sub(rest.len()))
    }

    /// Write `frame`, published under `mark` and leading the ring, whole: its length, less where
    /// its stream left a rest of it, or none where the stream took no byte of it
    /// ([`Self::hand_over`] then lets it go).
    pub(super) fn write_frame(
        &self,
        _tx: &TxHold<'_, C>,
        frame: &[u8],
        mark: u8,
    ) -> Result<usize, SocketFault> {
        self.write_whole(frame, false, false, mark)
    }

    /// Write what was published behind the frame `through` says was written.
    pub(super) fn settle(&self, tx: &TxHold<'_, C>, through: &wz_session_core::tx_ring::Through) {
        // The stream has just taken what it takes now of a frame it left the rest of.
        let short = through.taken.is_some_and(|taken| taken < through.published);
        if MANY && through.owes && !short {
            self.write_owed(tx);
        }
    }

    /// Write every record the ring has published up to the first the session still writes, the rest
    /// of a frame first as far as the stream takes it now, and each behind it whole: not done where
    /// a rest is left. What was published is dropped on a link that has ended, and behind a frame
    /// the stream took nothing of where no rest led it. A ring of one record owes nothing past a call but a rest.
    // Out of line: every step of the link that writes what it owes shares it.
    #[inline(never)]
    pub(super) fn write_owed(&self, tx: &TxHold<'_, C>) -> Wrote {
        let mut took = false;
        if !MANY && !self.tx.rest_left() {
            return Wrote { done: true, took };
        }
        let region = tx.ring_moves();
        region.unpark();
        if self.unwritable() {
            self.discard(tx);
            return Wrote { done: true, took };
        }
        // What stands behind a rest was answered sent, so it stands until the stream takes it.
        let behind = self.tx.rest_left();
        let mut any = false;
        while MANY || self.tx.rest_left() {
            let Some(mark) = region.first_mark() else {
                break;
            };
            let mut failed = None;
            let written = self.write_records(region, mark, &mut failed);
            if written.is_err() {
                failed = Some(SocketFault::RING_BROKEN);
            }
            if let Some(e) = failed {
                self.fail(tx, e);
                break;
            }
            took = written != Ok(0);
            any |= took;
            if !took && behind {
                self.tx.note_rest(true);
            }
            if self.tx.rest_left() {
                return Wrote {
                    done: false,
                    took: any,
                };
            }
            if !took {
                self.discard(tx);
                break;
            }
        }
        Wrote { done: true, took }
    }

    /// Write the ring's first published record, marked `mark`.
    #[cfg(not(all(
        any(test, wz_link_parks),
        not(any(feature = "quic", feature = "posted-writes"))
    )))]
    fn write_records(
        &self,
        region: &TxRegion<C>,
        mark: u8,
        failed: &mut Option<SocketFault>,
    ) -> Result<usize, wz_session_core::tx_ring::RingBroken> {
        let rest = self.tx.rest_left();
        region.write_first(|record| match self.write_whole(record, rest, rest, mark) {
            Ok(taken) => taken,
            Err(e) => {
                *failed = Some(e);
                0
            }
        })
    }

    /// Write every record published one after another from the ring's first, marked `mark`, in one
    /// write of the stream, and what it did not take of them a record at a time.
    #[cfg(all(
        any(test, wz_link_parks),
        not(any(feature = "quic", feature = "posted-writes"))
    ))]
    fn write_records(
        &self,
        region: &TxRegion<C>,
        mark: u8,
        failed: &mut Option<SocketFault>,
    ) -> Result<usize, wz_session_core::tx_ring::RingBroken> {
        let mut offered = self.tx.rest_left();
        region.write_published(|records| {
            let mut passed = match self.stream_socket().writes_now() {
                true => match self.stream_socket().write_gather(records) {
                    Ok(taken) => taken,
                    Err(e) => {
                        *failed = Some(e);
                        return 0;
                    }
                },
                false => 0,
            };
            if passed > 0 {
                self.tx.note_rest(false);
                self.tx.note_full(true);
            }
            let mut written = 0usize;
            for record in records {
                if let Some(rest) = record.get(passed..).filter(|rest| !rest.is_empty()) {
                    let begun = offered || rest.len() < record.len();
                    match self.write_whole(rest, begun, offered, mark) {
                        // None of one it did not begin, which the walk leads with next.
                        Ok(taken) if taken < rest.len() => {
                            return written
                                .saturating_add(record.len())
                                .saturating_sub(rest.len())
                                .saturating_add(taken);
                        }
                        Ok(_) => {}
                        Err(e) => {
                            *failed = Some(e);
                            return 0;
                        }
                    }
                }
                offered = false;
                passed = passed.saturating_sub(record.len());
                written = written.saturating_add(record.len());
            }
            written
        })
    }

    /// No frame is held back from the stream: no framing of this build writes units of its own.
    #[cfg(any(
        wz_link_parks,
        all(
            test,
            wz_many_records,
            not(any(feature = "quic", feature = "posted-writes"))
        )
    ))]
    pub(super) fn holds_frames_back(&self) -> bool {
        false
    }

    /// Every send wrote its frame, so the link's reader has none to write.
    pub(super) fn write_rest(&self) {}

    /// As [`Self::write_rest`].
    pub(super) fn write_rest_last(&self) {}

    /// As [`Self::write_rest`]: no service waits for the stream's room.
    pub(super) fn waited_to_write(&self) -> bool {
        false
    }

    /// Write on the rest that leads the ring for a sender that asks for the room it holds: free once
    /// it is written or the link has ended, congested once the stream took none of it for `wait_us`,
    /// each byte it takes giving the sender that wait again.
    #[cold]
    #[inline(never)]
    fn write_rest_within(&self, wait_us: u64) -> RoomAnswer {
        let mut answer = RoomAnswer::at_once(LinkRoom::Free);
        let mut left_us = wait_us;
        let mut asked = false;
        while self.tx.rest_left() && !self.unwritable() {
            if self.write_owed(&self.tx.hold()).took {
                left_us = wait_us;
                asked = false;
            }
            if !self.tx.rest_left() || self.unwritable() {
                break;
            }
            if asked && left_us == 0 {
                answer.room = LinkRoom::Congested;
                break;
            }
            asked = true;
            let (room, waited_us) = self.wait_room(&mut left_us);
            answer.waited_us = answer.waited_us.saturating_add(waited_us);
            match room {
                Ok(true) => {}
                Ok(false) => {
                    answer.room = LinkRoom::Congested;
                    break;
                }
                Err(fault) => {
                    self.fail(&self.tx.hold(), fault);
                    self.tx.note_ended_a_wait();
                }
            }
        }
        answer
    }

    /// Room for a frame in `lane`, lent with `lend`. The stream is asked only where the last frame
    /// found it full (`TxHalf::met_full`), and for its writes' word where they say nothing of the
    /// room left (`StreamSocket::WRITES_NOW`): a message that may be dropped is then dropped before
    /// a byte of it is written. A frame that asks for bytes and is lent none has no room, whatever the
    /// stream says. One that may not be dropped and is lent its room asks nothing: it waits in
    /// its write, as zenoh-pico's waits. The link's send half is not held across the wait, which is a
    /// write's ([`Self::wait_room`]). The rest of a frame the stream took in part goes first, and
    /// the link has no room until it is written ([`Self::write_rest_within`]). A link that has ended
    /// answers room, so the send that follows reports the end.
    pub(super) fn room_for(
        &self,
        lend: bool,
        lane: TxLane,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let mut answer = match self.tx.rest_left() {
            true => self.write_rest_within(wait.wait_us()),
            false => RoomAnswer::at_once(LinkRoom::Free),
        };
        if answer.room == LinkRoom::Congested {
            return (answer, None);
        }
        let waits_in_write = lend && matches!(wait, RoomWait::Block { wait_us } if wait_us != 0);
        if !waits_in_write
            && (self.tx.met_full() || !self.stream_socket().writes_now())
            && !self.unwritable()
        {
            let (room, waited_us) = self.wait_room(&mut wait.wait_us());
            answer.waited_us = answer.waited_us.saturating_add(waited_us);
            match room {
                Ok(true) => self.tx.note_full(false),
                Ok(false) => {
                    answer.room = LinkRoom::Congested;
                    return (answer, None);
                }
                Err(fault) => {
                    self.fail(&self.tx.hold(), fault);
                    self.tx.note_ended_a_wait();
                }
            }
        }
        if !lend && !cfg!(wz_room_promises) {
            return (answer, None);
        }
        let tx = self.tx.hold();
        #[cfg(wz_room_promises)]
        if !self.room_past_promises(&tx, lane) {
            answer.room = LinkRoom::Congested;
            return (answer, None);
        }
        if !lend || self.unwritable() {
            return (answer, None);
        }
        let mut lent = tx.region().lend_for(usize::MAX, self.headroom(), lane);
        // Records left for a later write leave now, for their room.
        if MANY && lent.is_none() && tx.region().owes() {
            self.write_owed(&tx);
            lent = tx.region().lend_for(usize::MAX, self.headroom(), lane);
        }
        if lent.is_none() && !self.unwritable() {
            answer.room = LinkRoom::Congested;
        }
        (answer, lent)
    }
}
