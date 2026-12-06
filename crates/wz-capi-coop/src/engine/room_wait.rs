// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one wait of a send that may not be dropped for its links' room. Every form of such a send
//! calls it: a put's faces each sent apart (`CoopEngine::legs_unheld`), a plan written after the
//! session's lock (`CoopEngine::write_plan`), the dial role's one face
//! (`CoopEngine::on_dial_unheld`), and faces sent under the session's lock, as their one send
//! place or in the one-lock form (`CoopEngine::fan_out_unheld`). Each tries once, and what
//! differs between them is only what it lets go of before it waits, which its pass holds and lets
//! go of itself.

use super::*;
use wz_capi_port::EngineCallbacks;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    CoopEngine<L, C, Abi>
{
    /// Send by `pass` until its links had room or its wait is spent: each pass asks every link
    /// for room once, with no wait (`RoomAsk::Tries`), and puts the place of each face that had
    /// none in the set it is handed, numbered at `mark`; it is handed too what the passes before
    /// it found ([`Again`], `None` on the first). A pass that found room on every face ends the send. One
    /// that did not waits with nothing of the session or of any face held, on the session's clock,
    /// as a wait under a face's place or the session's lock would hold up the read that steps
    /// the link, which takes them to answer its peer, and two peers so held would wait on each
    /// other. The wait is the one a message that may not be dropped makes (`blocking_wait_us`),
    /// counted from the first pass that found no room; once it is spent the last pass asks again
    /// with the wait spent (`RoomAsk::Spent`), whose want of room is the message's expiry, which
    /// the session's `tx-expiry-keeps-session` policy settles. What the last pass came to.
    ///
    /// The session's reader waits for nothing: the room its links lack is made by the reads of
    /// peers that may be waiting for this reader's own, so a pass of the reader that found no room
    /// ends the send as `to_reader` answers it, the session kept whatever its expiry policy.
    ///
    /// Where other threads send, the send waits in the line of each face it waits on
    /// (`LinkRooms::waiting_on`) from its first wait until its wait is spent, and each wait is a
    /// look of a tick at most (`Self::look_for_room`). A pass passes over a face a wait ahead of
    /// the send's own stands on (`Self::passes_over`), as one with no room: the room a waiting
    /// send is owed is not taken by one that came after it. A send passed over on every face it
    /// waits on waits a tick for the line to move, as the generation ahead of it leaves by its own
    /// sends or expiries. Once its wait is spent the send is counted out of every line at once
    /// (`WaitingOnSet::leave_every_line`) and its last pass asks each face as a send in no line:
    /// its expiry is settled at its deadline whether or not the line ahead of it moved.
    pub(super) fn until_room<O>(
        &self,
        mark: u64,
        mut pass: impl FnMut(bool, Option<&Again>, &mut DroppedOn) -> O,
        to_reader: impl FnOnce(O) -> O,
    ) -> O {
        let mut spent = false;
        #[cfg(wz_behind_waiters)]
        let mut again: Option<WaitingOnSet<'_, L::Waits>> = None;
        #[cfg(not(wz_behind_waiters))]
        let mut again: Option<Again> = None;
        let mut deadline_us: Option<u64> = None;
        #[cfg(all(test, feature = "listen"))]
        let mut _counted = None;
        loop {
            let mut no_room = DroppedOn::none(mark);
            #[cfg(wz_behind_waiters)]
            let handed = again.as_deref();
            #[cfg(not(wz_behind_waiters))]
            let handed = again.as_ref();
            let out = pass(spent, handed, &mut no_room);
            #[cfg(wz_behind_waiters)]
            let behind = match again.as_mut() {
                Some(waiting) => {
                    waiting.went_on(&no_room);
                    waiting.behind_on(&no_room)
                }
                None => 0,
            };
            if no_room.is_empty() || spent {
                return out;
            }
            if self.reads_here() {
                return to_reader(out);
            }
            #[cfg(all(test, feature = "listen"))]
            if _counted.is_none() {
                _counted = Some(SlotWaiting::begin(&self.takes));
            }
            #[cfg(wz_behind_waiters)]
            let behind = if again.is_some() {
                behind
            } else {
                again
                    .insert(self.rooms.waiting_on(&no_room))
                    .behind_on(&no_room)
            };
            let Some(core) = self.live() else {
                return out;
            };
            let now_us = core.0.now_us();
            let deadline = *deadline_us.get_or_insert_with(|| {
                now_us.saturating_add(blocking_wait_us(
                    core.0.engine.config.tx_queue.wait_before_close_us,
                    core.0.engine.config.lease_ms,
                ))
            });
            let owing = core
                .0
                .engine
                .transport
                .links
                .owing_waits(&core.0.session.faces);
            drop(core);
            let left_us = deadline.saturating_sub(now_us);
            // Passed over on every face it waits on, the send waits a tick for the line to move: a
            // look at a link that has room would find it at once.
            #[cfg(wz_behind_waiters)]
            if behind == no_room.len() {
                sleep_ms(u32::try_from(ROOM_LOOK_MS).unwrap_or(1));
            } else if left_us > 0 {
                self.look_for_room(&no_room, &owing, left_us);
            }
            #[cfg(not(wz_behind_waiters))]
            if left_us > 0 {
                self.look_for_room(&no_room, &owing, left_us);
            }
            let Some(core) = self.live() else {
                return out;
            };
            core.0
                .engine
                .transport
                .links
                .write_owed_now(&core.0.session.faces);
            spent = core.0.now_us() >= deadline;
            drop(core);
            // A send whose wait is spent is owed no room any more, and holds no send behind it.
            #[cfg(wz_behind_waiters)]
            if let Some(waiting) = again.as_mut().filter(|_| spent) {
                waiting.leave_every_line();
            }
            #[cfg(not(wz_behind_waiters))]
            {
                again = Some(Again { faces: no_room });
            }
        }
    }

    /// The line of the face at place `at`, as a test reads it (`LinkRooms::line_of`).
    #[cfg(all(test, wz_behind_waiters))]
    pub(crate) fn line_of(&self, at: usize) -> (LineCount, LineCount, bool) {
        self.rooms.line_of(at)
    }

    /// A send's place in the line of the face at place `at`, as a test stands one there: counted
    /// in until it is dropped, as the wait of a send whose thread does not move.
    #[cfg(all(test, wz_behind_waiters))]
    pub(crate) fn waits_in_line(&self, at: usize) -> WaitingOnSet<'_, L::Waits> {
        let mut set = DroppedOn::none(0);
        set.insert(at);
        self.rooms.waiting_on(&set)
    }

    /// Whether a pass of a send that may not be dropped passes over the face at place `at` for
    /// another send's wait ahead of it there, standing in the faces' lines as `again` says
    /// (`LinkRooms::behind`): the face is then one it found no room on. Where no other thread
    /// sends, no send waits beside it. The session's reader is passed over on no face: it waits
    /// for nothing and stands in no line (`Self::until_room`), and the room its links lack is
    /// made by reads of peers that may wait for its own.
    #[inline(always)]
    pub(super) fn passes_over(&self, at: usize, again: Option<&Again>) -> bool {
        #[cfg(wz_behind_waiters)]
        {
            let behind =
                self.rooms.behind(at, again.map(|again| &again.line)) && !self.reads_here();
            #[cfg(test)]
            if behind {
                self.takes
                    .passed_behind
                    .fetch_add(1, core::sync::atomic::Ordering::Relaxed);
            }
            behind
        }
        #[cfg(not(wz_behind_waiters))]
        {
            let _ = (at, again);
            false
        }
    }

    /// Whether the calling thread is the session's reader: it sits in the reader's seat, or it
    /// hands out what a read read, its callbacks' sends among them, which a read that leads its
    /// pass does after it stood up from the seat (`leader_seat`).
    pub(super) fn reads_here(&self) -> bool {
        self.seat.sits_here() || self.deliveries.delivers_here()
    }

    /// Wait with nothing of the session or of any face held, within `left_us` (and
    /// `ROOM_LOOK_MS` where other threads' droppable sends would take the room), on the stack's
    /// own waits, whose time is the session's clock: for the first link that owes its stack
    /// (`owing`) to take bytes, the others looked at by the write that follows, or, where none
    /// owes, for the input of a face of `waited`, the faces the wait is for, as the slot it lacks
    /// is held by a frame another sender builds within its call. A link's readiness to be written
    /// is reported only once its stack takes a share of what it holds, below which the link would
    /// wait on its stack long after it could take bytes: past the look the waiter has every link
    /// write what it owes itself, as far as each stack takes it now, so a slot a stack took the
    /// bytes of is back. Where nothing names a wait, a tick passes, as nothing names the release.
    fn look_for_room(&self, waited: &DroppedOn, owing: &OwingWaits, left_us: u64) {
        let ms = left_us.div_ceil(1_000);
        #[cfg(wz_behind_waiters)]
        let ms = ms.min(ROOM_LOOK_MS);
        let ms = u32::try_from(ms).unwrap_or(u32::MAX);
        #[cfg(all(test, feature = "listen"))]
        self.takes.slot_wait(
            (0..crate::arena::MAX_FACE_SETS)
                .filter(|&at| waited.contains(at))
                .count(),
            ms,
        );
        if let Some(owing) = owing.first() {
            self.rooms
                .waits()
                .wait_room(owing.on, u64::from(ms).saturating_mul(1_000));
            return;
        }
        #[cfg(any(feature = "tx-held-wait", wz_behind_waiters))]
        if let Some(on) = self.rooms.wait_of_first(waited) {
            self.rooms
                .waits()
                .wait(&[wz_runtime_coop::session_drive::LinkWait::input(on)], ms);
            return;
        }
        #[cfg(not(any(feature = "tx-held-wait", wz_behind_waiters)))]
        let _ = waited;
        sleep_ms(1);
    }
}
