// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A frame written whole in the call that sends it: the stream is handed the frame where the
//! session encoded it, and what it did not take is handed to it again once it has room, as
//! zenoh-pico's send does in its socket's write under its transmit lock
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`). Nothing of a frame is
//! left for another step, so no read and no service of the link writes.
//!
//! A frame whose stream takes no byte of it for the session's `wait_before_close`, or for as long
//! as its lease leaves where that is shorter, is let go and its link stands, as zenoh-pico keeps
//! the transport a send of it failed on
//! (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`): what it costs is the
//! session's expiry policy to settle. One the stream took in part ends the link
//! ([`LostCause::Timeout`]) after the whole `wait_before_close`, its peer reading the rest as no
//! frame. The lease does not end it sooner: a peer that reads again finds the bytes it was sent,
//! which count its lease anew, and neither upstream ends a write by the lease (zenoh's
//! link writer awaits it, `io/zenoh-transport/src/unicast/universal/link.rs` @
//! `link.send_batch(&mut batch, write_priority).await?;`, and its senders close the transport
//! after `wait_before_close`; zenoh-pico's blocks in `send`). Each byte it takes gives it the
//! whole wait again, so a peer that reads slowly is not cut off; one that takes none again is
//! asked once for each frame behind and waited for by none, as each such wait would keep the
//! session's other peers from its KeepAlives. The wait is made under what the
//! send holds, a transmit lock its session's other sends on the link wait behind, and never what
//! the link's reader steps under.
//!
//! The peer may leave inside that wait. A stream with a reader on another thread is told so by it
//! ([`StreamFlow::end_wait`]). In a build of one thread nothing else reads the link while the send
//! waits, so the send reads it ahead: the wait ends on the stream's input too, which is kept
//! behind what the link holds for its next receive, and looked through for the peer's Close, and
//! no further ([`super::ahead`]). Every form's wait ends as the peer ends its stream.
//! What is read ahead is handed over by the reads after the call, as the callbacks it may run are
//! the program's, which is inside its own send.

use core::sync::atomic::fence;

use super::ahead::Ahead;
use super::*;

/// Whether the ring may hold a record behind the one written: frames published out of the order
/// they were lent in, or left for a later write.
const MANY: bool = wz_session_core::tx_ring::RING_RECORDS > 1;

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Whether a published record leads the ring unwritten: one published behind a frame the
    /// session still writes, which leaves with that frame, or one left for a later write.
    pub(super) fn owes_held(&self, tx: &TxHold<'_, C>) -> bool {
        MANY && tx.region().owes() && !tx.region().parked()
    }

    /// Wait for the stream's room, `left_us` at most and no longer than a write of the link's waits
    /// whole for a frame its stream began (`begun`) or did not, and not at all once such a wait was
    /// spent (`TxHalf::note_spent`): whether it has some, or the failure of a link whose peer left
    /// in the wait, and how long the wait took, which `left_us` is less by.
    // The one wait for room, a write's and a question's: out of line, so each asks by a call.
    #[inline(never)]
    fn wait_room(&self, left_us: &mut u64, begun: bool) -> (Result<bool, SocketFault>, u64) {
        let spent = self.tx.wait_spent();
        let told = StreamState::<C>::TOLD_BESIDE && !spent;
        if told {
            self.tx.note_waits();
            // A store and a load of two words, as `Self::end_wait`'s are: with a fence on each
            // side, either the wait read here is none or that call finds this sender waiting.
            fence(Ordering::SeqCst);
        }
        let whole_us = self.stream().map_or(0, |state| state.write_wait_us(begun));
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
            true => self.look_ahead(false).map(|_| true),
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
                WriteWake::Input if Self::READS_AHEAD => {
                    ahead = self.look_ahead(true).map(|found| found == Ahead::Added);
                }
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
    /// until it took them all, waiting for its room where it has none: how many it took, them all or,
    /// of a frame it took no byte of for the link's whole wait, none. The failure the link ends with
    /// is the stream's, its peer's leaving, or the wait spent with the frame begun.
    fn write_whole(&self, bytes: &[u8], begun: bool, mark: u8) -> Result<usize, SocketFault> {
        let mut waited = false;
        let written = self.write_waiting(bytes, begun, mark, &mut waited);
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
        mark: u8,
        waited: &mut bool,
    ) -> Result<usize, SocketFault> {
        #[cfg(not(feature = "quic"))]
        let _ = mark;
        let socket = self.stream_socket();
        begun |= socket.takes_uncounted();
        let mut rest = bytes;
        let mut left_us = u64::MAX;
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
                    self.tx.note_full(full);
                    return Ok(bytes.len());
                }
                full = true;
                if taken > 0 {
                    // Each byte taken gives the link its whole wait again.
                    self.tx.note_full(true);
                    begun = true;
                    left_us = u64::MAX;
                }
            }
            *waited = true;
            if left_us == 0 || !self.wait_room(&mut left_us, begun).0? {
                self.tx.note_spent();
                return match begun {
                    true => Err(SocketFault::TAKES_NOTHING),
                    false => Ok(0),
                };
            }
            ready = true;
        }
    }

    /// Write `frame`, published under `mark` and leading the ring, whole: its length, or none where
    /// the stream took no byte of it ([`Self::hand_over`] then lets it go).
    pub(super) fn write_frame(
        &self,
        _tx: &TxHold<'_, C>,
        frame: &[u8],
        mark: u8,
    ) -> Result<usize, SocketFault> {
        self.write_whole(frame, false, mark)
    }

    /// Write what was published behind the frame `through` says was written.
    pub(super) fn settle(&self, tx: &TxHold<'_, C>, through: &wz_session_core::tx_ring::Through) {
        if MANY && through.owes {
            self.write_owed(tx);
        }
    }

    /// Write every record the ring has published up to the first the session still writes, each
    /// whole; what was published is dropped on a link that has ended, and behind a frame the stream
    /// took nothing of. A ring of one record owes nothing past a call: the frame it holds is written
    /// whole in the call that hands it over, or dropped there.
    #[cfg_attr(wz_many_records, inline(never))]
    pub(super) fn write_owed(&self, tx: &TxHold<'_, C>) -> Wrote {
        if !MANY {
            return Wrote {
                done: true,
                took: false,
            };
        }
        let region = tx.ring_moves();
        region.unpark();
        let mut took = false;
        if self.unwritable() {
            self.discard(tx);
            return Wrote { done: true, took };
        }
        while MANY {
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
        region.write_first(|record| match self.write_whole(record, false, mark) {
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
            let mut written = 0usize;
            for record in records {
                if let Some(rest) = record.get(passed..).filter(|rest| !rest.is_empty()) {
                    match self.write_whole(rest, rest.len() < record.len(), mark) {
                        // The walk lets go of it with every record left.
                        Ok(0) => return 0,
                        Ok(_) => {}
                        Err(e) => {
                            *failed = Some(e);
                            return 0;
                        }
                    }
                }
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

    /// Room for a frame in `lane`, lent with `lend`. The stream is asked only where the last frame
    /// found it full (`TxHalf::met_full`), and for its writes' word where they say nothing of the
    /// room left (`StreamSocket::WRITES_NOW`): a message that may be dropped is then dropped before
    /// a byte of it is written. A question that lends nothing and waits for nothing always asks: its
    /// sender is told whether a send would wait. A frame that asks for bytes and is lent none has no room, whatever the
    /// stream says. One that may not be dropped and is lent its room asks nothing: it waits in
    /// its write, as zenoh-pico's waits. The link's send half is not held across the wait, which is a
    /// write's ([`Self::wait_room`]). A link that has ended answers room, so the send that follows
    /// reports the end.
    pub(super) fn room_for(
        &self,
        lend: bool,
        lane: TxLane,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let mut answer = RoomAnswer::at_once(LinkRoom::Free);
        let waits_in_write = lend && matches!(wait, RoomWait::Block { wait_us } if wait_us != 0);
        let asks = !lend && wait.wait_us() == 0;
        if !waits_in_write
            && (asks || self.tx.met_full() || !self.stream_socket().writes_now())
            && !self.unwritable()
        {
            let (room, waited_us) = self.wait_room(&mut wait.wait_us(), false);
            answer.waited_us = waited_us;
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
