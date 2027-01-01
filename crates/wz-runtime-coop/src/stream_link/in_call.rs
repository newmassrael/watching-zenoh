// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A frame written whole in the call that sends it: the stream is handed the frame where the
//! session encoded it, and what it did not take is handed to it again once it has room, as
//! zenoh-pico's send does in its socket's write under its transmit lock
//! (`vendor/zenoh-pico/src/link/link.c` @ `z_result_t _z_link_send_wbuf(`). No read and no service
//! of the link writes, but for the rest of a frame the stream took in part.
//!
//! A send waits for a stream that takes nothing as long as a message that may not be dropped does,
//! or for as long as its lease leaves where that is shorter; each byte the stream takes gives it the
//! whole wait again. What the end of the wait costs is the message and never the link: a link ends
//! for its time by its lease alone (`wz_session_core::drive`), as zenoh-pico keeps the transport a
//! send of it failed on (`vendor/zenoh-pico/src/transport/common/tx.c` @
//! `_Z_RETURN_IF_ERR(_z_link_send_wbuf(ztc->_link, &ztc->_wbuf, NULL));`). A frame the stream took no
//! byte of is let go, for the session's expiry policy to settle. One it took in part was sent, and
//! its rest stays first in the ring (`RoomFound::rest_left`), as a peer that reads again reads it where
//! it stopped: the session's read writes the rest on as the stream takes it
//! (`BoxedLinkDriver::leaves_rest`), and the next send of the link, its KeepAlive or its close before
//! anything of its own, and until it is written the link has no room. The rest is not waited for
//! under the lease, as the wait is made under what the send holds, a transmit lock its session's
//! other sends wait behind, so the session's other peers would miss its KeepAlives. A stream that
//! took nothing for a whole wait is asked once for each frame behind and waited for by none, for the
//! same reason. A frame that may be dropped waits for nothing in its write: its message waited what
//! it may, once in all, as it asked for the link's room. Nor does a send wait in the write of what
//! was answered sent before it, a batch in front of its message or a record of the ring: it is offered
//! once, and the message waits for the room behind it as its own policy says. A batch its sender
//! keeps is not begun on a stream that takes nothing now, and stays that sender's
//! ([`StreamFlow::takes_now`]). The wait never holds what the link's reader steps under. The Close of
//! a link waits for nothing in its call: who closes a session tells every link its end first,
//! holding the session, and waits for all of them side by side after it ([`StreamFlow::close_turn`]).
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

/// The bit of a lent slot's name that says the frame it is for may be dropped
/// ([`StreamFlow::room_for`]). The ring's records are numbered from zero, far below it.
const DROPPABLE: u32 = 1 << 31;

/// What a turn of a wait for the stream's room that a close may cut short came to
/// ([`StreamFlow::wait_turn`]).
enum Turn {
    /// What ended it, of a turn that is the wait's last or found input.
    Woke(WriteWake),
    /// Its time, the wait having more.
    More,
    /// The last of what the session's close had left.
    CloseSpent,
}

impl<P: PlacedSockets, C: CellFlag> StreamFlow<P, C> {
    /// Whether a published record leads the ring unwritten: the rest of a frame its stream took in
    /// part, one published behind a frame the session still writes, which leaves with that frame, or
    /// one left for a later write.
    pub(super) fn owes_held(&self, tx: &TxHold<'_, C>) -> bool {
        (MANY || self.found().rest_left())
            && tx.region().owes()
            && (self.found().rest_left() || !tx.region().parked())
    }

    /// Whether the rest of a frame leads the ring, which any step of the link that may write
    /// writes on.
    pub(super) fn rest_leads(&self) -> bool {
        self.found().rest_left()
    }

    /// [`Self::rest_leads`] of a link that writes on: none that writes nothing more has a rest whose
    /// room is waited for.
    pub(crate) fn leaves_rest(&self) -> bool {
        self.rest_leads() && !self.unwritable()
    }

    /// What the last frame found of the stream's room (`RoomFound`).
    pub(super) fn found(&self) -> &tx_half::RoomFound {
        &self.error.state.room
    }

    /// Wait for the stream's room, `left_us` at most and no longer than a write of the link's waits
    /// whole, and not at all once such a wait was
    /// spent (`RoomFound::note_spent`): whether it has some, or the failure of a link whose peer left
    /// in the wait, and how long the wait took, which `left_us` is less by. A close of the session
    /// that begins beside the wait, or began before it, gives it what is left of its own time: past
    /// that the link is lost, as the close would lose it, and the sender lets go of what the close
    /// waits for (`wz_session_core::close_time`).
    // The one wait for room, a write's and a question's: out of line, so each asks by a call.
    #[inline(never)]
    fn wait_room(&self, left_us: &mut u64) -> (Result<bool, SocketFault>, u64) {
        let spent = self.found().wait_spent();
        let told = StreamState::<C>::TOLD_BESIDE && !spent;
        if told {
            self.found().note_waits();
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
            true => self.look_ahead(false).map(|_| true),
            false => Ok(false),
        };
        let room = loop {
            let input = match ahead {
                Ok(input) => input,
                Err(fault) => break Err(fault),
            };
            let woke = match StreamState::<C>::TOLD_BESIDE {
                true => match self.wait_turn(wait_us, &mut took_us, watched, input) {
                    Turn::Woke(woke) => woke,
                    Turn::More => continue,
                    Turn::CloseSpent => break Err(SocketFault::CLOSE_SPENT),
                },
                // No close cuts this wait short, so its one turn is all that is left of it.
                false => {
                    let left = wait_us.saturating_sub(took_us);
                    let (woke, waited_us) = self.wait_once(left, watched, input);
                    took_us = took_us.saturating_add(waited_us);
                    woke
                }
            };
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
            self.found().note_full(true);
        }
        if room == Ok(false) && wait_us == whole_us {
            self.found().note_spent();
        }
        // Counted at least a tick, so a stream whose answer of room its writes do not bear out
        // still spends the wait.
        *left_us = wait_us.saturating_sub(took_us.max(SERVICE_WAIT_US));
        (room, took_us)
    }

    /// One turn of the wait of `wait_us` for the stream's room ([`Self::wait_room`]) that a close of
    /// the session beside it may cut short, `took_us` of it spent before, which the turn adds its own
    /// time to: for what [`Self::wait_once`] waits for.
    // Out of line: what the wait asks of every turn is the same all through it, so the compiler makes
    // the loop once for each of its answers, the stack's wait in every one.
    #[inline(never)]
    fn wait_turn(&self, wait_us: u64, took_us: &mut u64, watched: bool, input: bool) -> Turn {
        let left = wait_us.saturating_sub(*took_us);
        let turn_us = self.turn_us(left);
        let (woke, waited_us) = self.wait_once(turn_us, watched, input);
        *took_us = took_us.saturating_add(waited_us);
        let over = self.close_over(waited_us);
        match woke {
            // A question that waits for nothing is answered, and asks no more of the link.
            WriteWake::Spent if over && wait_us > 0 => Turn::CloseSpent,
            WriteWake::Spent if turn_us < left => Turn::More,
            woke => Turn::Woke(woke),
        }
    }

    /// Wait in the stack for the stream's room, `turn_us` at most: for room alone, or where
    /// `watched` for the peer's leaving too and, where `input`, for its input. What ended the wait,
    /// and how long it took.
    #[inline(always)]
    fn wait_once(&self, turn_us: u64, watched: bool, input: bool) -> (WriteWake, u64) {
        let socket = self.stream_socket();
        let (woke, waited_us) = match watched {
            true => socket.wait_to_write(turn_us, input),
            false => {
                let (room, waited_us) = socket.wait_writable(turn_us);
                (WriteWake::of_room(room), waited_us)
            }
        };
        // A turn that ended for its time took all of it, whatever its clock says.
        let waited_us = match woke {
            WriteWake::Spent => waited_us.max(turn_us),
            _ => waited_us,
        };
        (woke, waited_us)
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
        if self.found().waits() {
            self.stream_socket().shutdown();
        }
    }

    /// Hand the stream `bytes`, of a frame published under `mark` and begun already where `begun`,
    /// until it took them all, waiting for its room where it has none: how many it took. What it did
    /// not take of a frame it began is told as left (`RoomFound::rest_left`), and of a frame it did not
    /// begin it took none. With `offered` the bytes are handed over as far as the stream takes them
    /// now, and waited for by whoever asks for the room they hold. The failure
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
            self.found().note_ended_a_wait();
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
                    self.found().note_whole(full);
                    return Ok(bytes.len());
                }
                full = true;
                if taken > 0 {
                    // Each byte taken gives the link its whole wait again.
                    self.found().note_full(true);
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
            self.found().note_spent();
        }
        if begun {
            // Nothing makes room for a peer told gone.
            if self.stream().is_some_and(StreamState::waits_no_more) {
                return Err(SocketFault::PEER_LEFT);
            }
            self.found().note_rest(true);
        }
        Ok(bytes.len().saturating_sub(rest.len()))
    }

    /// Write `frame`, published under `mark` and leading the ring, whole: its length, less where
    /// its stream left a rest of it, or none where the stream took no byte of it
    /// ([`Self::hand_over`] then lets it go). The link's `last` frame, its Close, waits for no
    /// room here: what the stream does not take of it stays first in the ring, for the turns of the
    /// link's close to write. A link that writes nothing more waits with it, as none of its turns
    /// writes. Nor does a frame that may be dropped, whose sender waited what it may as it asked for
    /// the frame's room, or a batch its sender keeps (`Self::hand_frame`), which goes to a stream that
    /// has room for some of it: what the stream does not take stays there too, answered sent, as a
    /// batch pushed to upstream's queue is
    /// (`io/zenoh-transport/src/common/pipeline.rs` @ `self.s_out.move_batch(batch);`), for
    /// whoever writes the link's rest next. Either is `left`.
    pub(super) fn write_frame(
        &self,
        _tx: &TxHold<'_, C>,
        frame: &[u8],
        mark: u8,
        left: bool,
    ) -> Result<usize, SocketFault> {
        let left = left && !self.unwritable();
        let taken = self.write_whole(frame, false, left, mark)?;
        // Nothing makes room for a peer told gone.
        if left && taken == 0 && !self.stream().is_some_and(StreamState::waits_no_more) {
            self.found().note_rest(true);
        }
        Ok(taken)
    }

    /// Write what was published with the frame `through` tells of. One behind others of the ring leaves
    /// with them, and they are waited for as it is where it `waits`, its sender's wait being the
    /// write's; what stands behind it is another's.
    pub(super) fn settle(
        &self,
        tx: &TxHold<'_, C>,
        through: &wz_session_core::tx_ring::Through,
        waits: bool,
    ) {
        // The stream has just taken what it takes now of a frame it left the rest of.
        let short = through.taken.is_some_and(|taken| taken < through.published);
        if MANY && through.owes && !short {
            self.write_records_owed(tx, waits && through.taken.is_none());
        }
    }

    /// Write what the ring owes as far as the stream takes it now ([`Self::write_records_owed`]).
    #[inline(always)]
    pub(super) fn write_owed(&self, tx: &TxHold<'_, C>) -> Wrote {
        self.write_records_owed(tx, false)
    }

    /// Write every record the ring has published up to the first the session still writes, as far as
    /// the stream takes them now, or each whole as a write of it waits where the caller `waits` for them:
    /// not done where it leaves some, which stands as a rest does. Each was answered sent, so none is
    /// let go for want of room, and none is waited for by a send of another: whoever asks for the
    /// room they hold waits for it ([`Self::write_rest_within`]). What was published is dropped on a
    /// link that has ended. A ring of one record owes nothing past a call but a rest.
    // Out of line: every step of the link that writes what it owes shares it.
    #[inline(never)]
    fn write_records_owed(&self, tx: &TxHold<'_, C>, waits: bool) -> Wrote {
        let mut took = false;
        if !MANY && !self.found().rest_left() {
            return Wrote { done: true, took };
        }
        let region = tx.ring_moves();
        region.unpark();
        if self.unwritable() {
            self.discard(tx);
            return Wrote { done: true, took };
        }
        let mut any = false;
        while MANY || self.found().rest_left() {
            let Some(mark) = region.first_mark() else {
                break;
            };
            let mut failed = None;
            let written = self.write_records(region, (mark, waits), &mut failed);
            if written.is_err() {
                failed = Some(SocketFault::RING_BROKEN);
            }
            if let Some(e) = failed {
                self.fail(tx, e);
                break;
            }
            took = written != Ok(0);
            any |= took;
            if !took {
                self.found().note_rest(true);
            }
            if self.found().rest_left() {
                return Wrote {
                    done: false,
                    took: any,
                };
            }
        }
        Wrote { done: true, took }
    }

    /// Write the ring's first published record, marked `mark`, as `waits` says.
    #[cfg(not(all(
        any(test, wz_link_parks),
        not(any(feature = "quic", feature = "posted-writes"))
    )))]
    fn write_records(
        &self,
        region: &TxRegion<C>,
        (mark, waits): (u8, bool),
        failed: &mut Option<SocketFault>,
    ) -> Result<usize, wz_session_core::tx_ring::RingBroken> {
        let rest = self.found().rest_left();
        region.write_first(
            |record| match self.write_whole(record, rest, rest || !waits, mark) {
                Ok(taken) => taken,
                Err(e) => {
                    *failed = Some(e);
                    0
                }
            },
        )
    }

    /// Write every record published one after another from the ring's first, marked `mark`, in one
    /// write of the stream, and what it did not take of them a record at a time, as `waits` says.
    #[cfg(all(
        any(test, wz_link_parks),
        not(any(feature = "quic", feature = "posted-writes"))
    ))]
    fn write_records(
        &self,
        region: &TxRegion<C>,
        (mark, waits): (u8, bool),
        failed: &mut Option<SocketFault>,
    ) -> Result<usize, wz_session_core::tx_ring::RingBroken> {
        let mut rest_leads = self.found().rest_left();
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
                self.found().note_whole(true);
            }
            let mut written = 0usize;
            for record in records {
                if let Some(rest) = record.get(passed..).filter(|rest| !rest.is_empty()) {
                    let begun = rest_leads || rest.len() < record.len();
                    match self.write_whole(rest, begun, rest_leads || !waits, mark) {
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
                rest_leads = false;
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

    /// Whether the stream takes some of a frame now, no rest left before it: asked for a batch its
    /// sender keeps, which stays its sender's where there is no room to begin it. A link that writes
    /// nothing more says so to the hand-over.
    pub(super) fn takes_now(&self) -> bool {
        let now = RoomWait::Drop { wait_us: 0 };
        if self.found().rest_left() && self.write_rest_within(now).room == LinkRoom::Congested {
            return false;
        }
        if self.unwritable() {
            return true;
        }
        let room = self.wait_room(&mut 0).0;
        match room {
            Ok(false) if !self.found().wait_spent() => self.found().note_full(true),
            Err(fault) => self.fail_waiting(fault),
            _ => {}
        }
        room != Ok(false)
    }

    /// The record `slot` names, and whether the frame lent in it may be dropped ([`DROPPABLE`]).
    #[inline(always)]
    pub(super) fn record_of(slot: TxSlot) -> (TxSlot, bool) {
        (TxSlot(slot.0 & !DROPPABLE), slot.0 & DROPPABLE != 0)
    }

    /// Write on the rest that leads the ring for a sender that asks for the room it holds: free once
    /// it is written or the link has ended, congested once the stream took none of it for `wait`.
    /// Each byte it takes gives a sender of what may not be dropped that wait again; one of what may
    /// waits no longer than that in all.
    #[cold]
    #[inline(never)]
    fn write_rest_within(&self, wait: RoomWait) -> RoomAnswer {
        let mut answer = RoomAnswer::at_once(LinkRoom::Free);
        let mut left_us = wait.wait_us();
        let mut asked = false;
        while self.found().rest_left() && !self.unwritable() {
            if self.write_owed(&self.tx.hold()).took {
                if let RoomWait::Block { wait_us } = wait {
                    left_us = wait_us;
                }
                asked = false;
            }
            if !self.found().rest_left() || self.unwritable() {
                // The peer's leaving ends the wait as room does, and the write behind it says which.
                if asked && self.unwritable() {
                    self.found().note_ended_a_wait();
                }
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
                Err(fault) => self.fail_waiting(fault),
            }
        }
        answer
    }

    /// The link failed with `fault` in a wait for the stream's room.
    #[cold]
    #[inline(never)]
    fn fail_waiting(&self, fault: SocketFault) {
        self.fail(&self.tx.hold(), fault);
        self.found().note_ended_a_wait();
    }

    /// Room for a frame in `lane`, lent with `lend`. The stream is asked only where the last frame
    /// found it full (`RoomFound::met_full`), and for its writes' word where they say nothing of the
    /// room left (`StreamSocket::WRITES_NOW`): a message that may be dropped is then dropped before
    /// a byte of it is written. A question that lends nothing and waits for nothing always asks: its
    /// sender is told whether a send would wait. A frame that asks for bytes and is lent none has no room, whatever the
    /// stream says. One that may not be dropped and is lent its room asks nothing: it waits in
    /// its write, as zenoh-pico's waits. The link's send half is not held across the wait, which is a
    /// write's ([`Self::wait_room`]). The rest of a frame the stream took in part goes first, and
    /// the link has no room until it is written ([`Self::write_rest_within`]). The slot lent for a
    /// frame that may be dropped says so ([`DROPPABLE`]): this was the one wait of it. A link that writes
    /// nothing more, one that failed in this question among them, answers so ([`LinkRoom::Gone`]): a
    /// frame built for it would be one its link did not write.
    pub(super) fn room_for(
        &self,
        lend: bool,
        lane: TxLane,
        wait: RoomWait,
    ) -> (RoomAnswer, Option<TxLent>) {
        let mut answer = RoomAnswer::at_once(LinkRoom::Free);
        // What may be dropped waits once in all, and what may not again with each byte taken.
        let wait_left = |answer: &RoomAnswer| match wait {
            RoomWait::Drop { wait_us } => RoomWait::Drop {
                wait_us: wait_us.saturating_sub(answer.waited_us),
            },
            RoomWait::Block { .. } => wait,
        };
        // A turn more only where other frames the ring holds take the room, which it waits for.
        loop {
            if self.found().rest_left() {
                let rest = self.write_rest_within(wait_left(&answer));
                answer.room = rest.room;
                answer.waited_us = answer.waited_us.saturating_add(rest.waited_us);
                if rest.room == LinkRoom::Congested {
                    return (answer, None);
                }
            }
            // Read of a stream found full alone, which few frames meet.
            let waits_in_write =
                || lend && matches!(wait, RoomWait::Block { wait_us } if wait_us != 0);
            let asks = !lend && wait.wait_us() == 0;
            if (asks || self.found().met_full() || !self.stream_socket().writes_now())
                && !waits_in_write()
                && !self.unwritable()
            {
                let mut left_us = wait_left(&answer).wait_us();
                let (room, waited_us) = self.wait_room(&mut left_us);
                answer.waited_us = answer.waited_us.saturating_add(waited_us);
                match room {
                    Ok(true) => self.found().note_full(false),
                    Ok(false) => {
                        answer.room = LinkRoom::Congested;
                        return (answer, None);
                    }
                    Err(fault) => self.fail_waiting(fault),
                }
            }
            if self.unwritable() {
                answer.room = LinkRoom::Gone;
                return (answer, None);
            }
            if !lend && !cfg!(wz_room_promises) {
                return (answer, None);
            }
            let tx = self.tx.hold();
            #[cfg(wz_room_promises)]
            if !self.room_past_promises(&tx, lane) {
                if MANY && self.leaves_rest() {
                    continue;
                }
                answer.room = LinkRoom::Congested;
                return (answer, None);
            }
            if !lend {
                return (answer, None);
            }
            let mut lent = tx.region().lend_for(usize::MAX, self.headroom(), lane);
            // Records left for a later write leave now, for their room.
            if MANY && lent.is_none() && tx.region().owes() {
                self.write_owed(&tx);
                lent = tx.region().lend_for(usize::MAX, self.headroom(), lane);
                if lent.is_none() && self.leaves_rest() {
                    continue;
                }
            }
            if lent.is_none() {
                answer.room = match self.unwritable() {
                    true => LinkRoom::Gone,
                    false => LinkRoom::Congested,
                };
            }
            if let (Some(lent), RoomWait::Drop { .. }) = (&mut lent, wait) {
                lent.grant.slot.0 |= DROPPABLE;
            }
            return (answer, lent);
        }
    }
}
