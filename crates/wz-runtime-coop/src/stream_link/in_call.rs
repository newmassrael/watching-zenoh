// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A frame written whole in the call that sends it: the stream is handed the frame where the
//! session encoded it, and what it did not take is handed to it again once it has room, as
//! zenoh-pico's send does in its socket's write under its transmit lock
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`). Nothing of a frame is
//! left for another step, so no read and no service of the link writes.
//!
//! A stream that takes nothing for the session's `wait_before_close` ends its link
//! ([`LostCause::Timeout`]), as zenoh-pico's send fails at its socket's `SO_SNDTIMEO`: each byte it
//! takes gives it the whole wait again, so a peer that reads slowly is not cut off. The wait is made
//! under what the send holds, a transmit lock its session's other sends on the link wait behind,
//! and never what the link's reader steps under.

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

    /// Hand the stream `bytes`, of a frame published under `mark`, until it took them all, waiting
    /// for its room where it has none: the failure the link ends with, where the stream failed or
    /// took nothing for the link's whole wait.
    fn write_whole(&self, bytes: &[u8], mark: u8) -> Result<(), SocketFault> {
        #[cfg(not(feature = "quic"))]
        let _ = mark;
        let socket = self.stream_socket();
        let wait_us = self.stream().map_or(0, StreamState::write_wait_us);
        let mut left_us = wait_us;
        let mut rest = bytes;
        // A stream whose write waits is asked first, its write saying nothing of the room left.
        let mut ready = socket.writes_now();
        let mut asked = ready;
        let mut full = false;
        loop {
            if ready {
                #[cfg(feature = "quic")]
                let taken = socket.write_lane(rest, Priority::from_wire(mark))?;
                #[cfg(not(feature = "quic"))]
                let taken = socket.write(rest)?;
                rest = rest.get(taken..).unwrap_or_default();
                if rest.is_empty() {
                    self.tx.note_full(full);
                    return Ok(());
                }
                full = true;
                if taken > 0 {
                    left_us = wait_us;
                }
            }
            if left_us == 0 && asked {
                return Err(SocketFault::TAKES_NOTHING);
            }
            let (room, took_us) = socket.wait_writable(left_us);
            // Counted at least a tick, so a stream whose answer of room its writes do not bear out
            // still spends the wait.
            left_us = left_us.saturating_sub(took_us.max(SERVICE_WAIT_US));
            ready = room || socket.writes_now();
            asked = true;
        }
    }

    /// Write `frame`, published under `mark` and leading the ring, whole: its length.
    pub(super) fn write_frame(
        &self,
        _tx: &TxHold<'_, C>,
        frame: &[u8],
        mark: u8,
    ) -> Result<usize, SocketFault> {
        self.write_whole(frame, mark).map(|()| frame.len())
    }

    /// Write what was published behind the frame `through` says was written.
    pub(super) fn settle(&self, tx: &TxHold<'_, C>, through: &wz_session_core::tx_ring::Through) {
        if MANY && through.owes {
            self.write_owed(tx);
        }
    }

    /// Write every record the ring has published up to the first the session still writes, each
    /// whole; what was published is dropped on a link that has ended.
    #[inline(never)]
    pub(super) fn write_owed(&self, tx: &TxHold<'_, C>) -> Wrote {
        let region = tx.region();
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
            took = true;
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
        region.write_first(|record| match self.write_whole(record, mark) {
            Ok(()) => record.len(),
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
                    if let Err(e) = self.write_whole(rest, mark) {
                        *failed = Some(e);
                        return 0;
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

    // A link whose stream failed a write owes its session the step that ends it
    // (`Self::owes_its_end`), and nothing else: no frame is left for another step.
    pub(crate) fn owes_write(&self) -> bool {
        self.owes_its_end()
    }

    pub(crate) fn owes_write_if_free(&self) -> Option<bool> {
        Some(self.owes_its_end())
    }

    /// Room for a frame in `lane`, lent with `lend`. The stream is asked only where the last frame
    /// found it full (`TxHalf::met_full`), and for its writes' word where they say nothing of the
    /// room left (`StreamSocket::WRITES_NOW`): a message that may be dropped is then dropped before
    /// a byte of it is written. One that may not be and is lent its room asks nothing: it waits in
    /// its write, as zenoh-pico's waits. The link's send half is not held across the wait. A link
    /// that has ended answers room, so the send that follows reports the end.
    pub(super) fn room_for(
        &self,
        lend: bool,
        lane: TxLane,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let mut answer = RoomAnswer::at_once(LinkRoom::Free);
        let waits_in_write = lend && matches!(wait, RoomWait::Block { wait_us } if wait_us != 0);
        if !waits_in_write
            && (self.tx.met_full() || !self.stream_socket().writes_now())
            && !self.unwritable()
        {
            let (room, waited_us) = self.stream_socket().wait_writable(wait.wait_us());
            answer.waited_us = waited_us;
            if !room {
                answer.room = LinkRoom::Congested;
                return (answer, None);
            }
            self.tx.note_full(false);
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
        (answer, lent)
    }
}
