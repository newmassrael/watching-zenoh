// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close writes for the calls made before it, ahead of each link's Close and each
//! group's.
//!
//! The caller of each was answered: a value, a get or a reply that another thread left the program's
//! step, a declaration or a reply its link had no room for, and the Final left in its query's row. No
//! step comes after the close to send them, and a peer that finds the stream ended waits out its get
//! for the end of the answer. The links take them a batch at a time, so they are written for as long as
//! a link takes more.
//!
//! The room of a host's link, or of its group's, comes while the close waits. The whole close waits for
//! its links once, for the linger of a link's close (`LINK_CLOSE_LINGER_US`), whatever a send before it
//! waited for in vain and whatever its link's `wait_before_close` is, which bounds one send's wait: what
//! these writes leave of it is the drain's after them (`Session::drain_links`). It ends sooner where no
//! group waits, whose members say no word of what they took, and each peer still owed something is gone
//! or was silent for the lease it said. The room of a link the program carries comes of the program's own
//! calls after this one, and that of a link to a session this same thread steps of that one's steps, so
//! each is offered what it takes now and waited for never.
//!
//! What is left then, or as a link ends under a session that stands, is counted lost as the link goes
//! (`Session::count_what_stays`), beside what the link itself never wrote, and said in the log once: for
//! the whole close, and for each link that ended under a session that stands
//! (`EngineState::say_never_left`).

use super::*;
#[cfg(feature = "link-facts")]
use crate::engine::FaceWires;
use wz_runtime_coop::session_drive::{CloseClock, LOOK_US};

/// Whether the build's links may be owed something past their batches (`Session::face_is_owed`): not
/// one that sends each declaration as it is made and keeps no answer.
const LINKS_ARE_OWED: bool = !cfg!(all(wz_told_at_once, not(wz_owes_answers)));

/// What the links that are owed something at the close came to, as one look at them finds.
#[derive(Clone, Copy)]
struct Owing {
    /// A count that moves with each frame one of them takes, and wraps.
    frames: u32,
    /// A count that moves with each byte the peer of one took or sent, and wraps.
    heard: u32,
    /// The longest any of their peers is silent as it lives, in microseconds; `None` where one said no
    /// lease, or its link's stack tells nothing of it.
    lease_us: Option<u64>,
}

/// The close's wait for the links that are owed something, look by look.
pub(in crate::engine) struct LinksWait {
    clock: CloseClock,
    /// How long the close waits for its links from here.
    given_us: u64,
    /// What the last look found, where it found the links' places free.
    seen: Option<Owing>,
    /// When a link was last found to have taken something, or its peer to have.
    heard_us: u64,
    /// Whether a look was made: what the links take at once they are offered whatever is left.
    looked: bool,
    /// The groups that wait for their links' room, as the last writes left them ([`Session::write_debts`]).
    groups: usize,
    /// Whether the rest before this look ended as a group's room came: what a group has no room for is
    /// offered it again then, and as the close begins.
    room_came: bool,
}

/// What a look at the links finds the close to do ([`Session::look_at_owed`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum NextLook {
    /// Offer them more at once.
    Now,
    /// Offer them more after a rest of these microseconds.
    After(u64),
    /// Never: the rest is lost.
    Never,
}

impl LinksWait {
    /// A wait of `given_us` that begins as the session's clock reads `clock_us`.
    pub(in crate::engine) fn begun_at(clock_us: u64, given_us: u64) -> Self {
        Self {
            clock: CloseClock::begun_at(clock_us),
            given_us,
            seen: None,
            heard_us: 0,
            looked: false,
            groups: 0,
            room_came: true,
        }
    }

    /// `groups` wait for the room of their links, which a look at the links says nothing of.
    #[cfg(wz_lays_on_groups)]
    pub(in crate::engine) fn wait_for_groups(&mut self, groups: usize) {
        self.groups = groups;
    }

    /// The close rested for `us` between two looks.
    pub(in crate::engine) fn rested(&mut self, us: u64) {
        self.clock.waited(us);
    }

    /// What is left of the close's wait for its links, in microseconds, its clock reading `clock_us`.
    pub(in crate::engine) fn left_us(&mut self, clock_us: u64) -> u64 {
        self.given_us.saturating_sub(self.clock.at(clock_us))
    }

    /// What the close does as its links take no more and something beside them is waited for still, its
    /// clock reading `clock_us`: rests a look, while any of its wait is left.
    #[cfg(wz_put_rings)]
    pub(in crate::engine) fn a_look_more(&mut self, clock_us: u64) -> NextLook {
        match self.left_us(clock_us) {
            0 => NextLook::Never,
            left_us => NextLook::After(LOOK_US.min(left_us)),
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Send each link and group what the session's next steps would have sent for the calls made
    /// before its close, ahead of the Close (the module's head), waiting for room where a link's comes
    /// without the program, wherever the close is made, as the drain after it does
    /// (`Session::drain_links`): what is left then of the `given_us` the close waits for its links. A
    /// close from inside a read, whose reader sits in the seat, leaves the groups' declarations, which
    /// end with the session.
    #[inline(always)]
    pub(in crate::engine) fn write_rows_left(&self, given_us: u64, by: &mut HoldersWait) -> u64 {
        let writes = self.joins_any_group() || self.program_drives() || self.links_owe();
        if !writes {
            return given_us;
        }
        // The links of a session a close before this one released hold nothing of it since.
        #[cfg(feature = "threads")]
        if self.standing.released() {
            return given_us;
        }
        cold_path();
        self.write_each_left(given_us, by)
    }

    #[inline(never)]
    fn write_each_left(&self, given_us: u64, by: &mut HoldersWait) -> u64 {
        let mut wait = LinksWait::begun_at(self.read_out_clock_us(), given_us);
        loop {
            #[cfg(test)]
            self.takes.last_offers.fetch_add(1, Ordering::Relaxed);
            self.offer_rows(by);
            // What is left is counted as its link goes, here or by the thread that kept the close waiting.
            if by.is_spent() {
                break;
            }
            // What a group is owed no row says: it is looked at once.
            let looked = wait.looked || !self.joins_any_group();
            if looked && wait.groups == 0 && !self.links_owe() {
                break;
            }
            #[cfg(test)]
            self.takes.last_looks.fetch_add(1, Ordering::Relaxed);
            match self.look_at_owed(&mut wait, by) {
                NextLook::Now => {}
                NextLook::After(us) => {
                    #[cfg(feature = "group")]
                    let us = if wait.groups == 0 {
                        super::super::sleep_idle(us);
                        us
                    } else {
                        self.rest_for_groups(&mut wait, us)
                    };
                    #[cfg(not(feature = "group"))]
                    super::super::sleep_idle(us);
                    wait.rested(us);
                }
                NextLook::Never => {
                    #[cfg(not(feature = "link-facts"))]
                    self.leave_unwritten(wait.groups);
                    break;
                }
            }
            wait.groups = self.write_debts(core::mem::take(&mut wait.room_came), by);
        }
        #[cfg(all(feature = "group", feature = "link-facts"))]
        self.count_untold_groups(by);
        wait.left_us(self.read_out_clock_us())
    }

    /// How long the close waits for its links in all, in microseconds: the linger of one link's close,
    /// or, in a build whose links linger for nothing, a send's wait for room.
    pub(in crate::engine) fn close_wait_us(&self) -> u64 {
        const LINGER_US: u64 = wz_session_core::caps::LINK_CLOSE_LINGER_US as u64;
        if LINGER_US != 0 {
            return LINGER_US;
        }
        #[cfg(wz_owes_answers)]
        let wait_us = self.owed_wait_us;
        #[cfg(not(wz_owes_answers))]
        let wait_us = {
            let held = self.lock_called();
            held.0.engine.config.tx_queue.wait_before_close_us
        };
        // A link that takes all the while is written on for a look.
        wait_us.max(LOOK_US)
    }

    /// The waits of a close that begins now and is given `given_us` for all of them (`HoldersWait`): no
    /// end to them in a build whose links linger for nothing and are each held to a wait of their own.
    /// Whether the session's lock is given up with them is `gives_up`.
    #[cfg(wz_close_waits_place)]
    pub(in crate::engine) fn close_waits(
        &self,
        given_us: u64,
        #[cfg(wz_close_hands_on)] gives_up: bool,
    ) -> HoldersWait {
        let given_us = if wz_session_core::caps::LINK_CLOSE_LINGER_US == 0 {
            u64::MAX
        } else {
            given_us
        };
        HoldersWait::of_close(
            self.read_out_clock_us(),
            given_us,
            #[cfg(wz_close_hands_on)]
            gives_up,
        )
    }

    /// Look at the links that are owed something, just offered what they take: whether the close offers
    /// them more, and when.
    pub(in crate::engine) fn look_at_owed(
        &self,
        wait: &mut LinksWait,
        by: &mut HoldersWait,
    ) -> NextLook {
        // The send this close is made inside of holds its link's place, which is waited for below.
        #[cfg(feature = "app-transport")]
        if self.is_in_program_call() {
            return NextLook::Never;
        }
        let now_us = wait.clock.at(self.read_out_clock_us());
        let left_us = wait.given_us.saturating_sub(now_us);
        if core::mem::replace(&mut wait.looked, true) && left_us == 0 {
            return NextLook::Never;
        }
        let after = NextLook::After(LOOK_US.min(left_us));
        // A link another thread sends on now says nothing: the next look reads it, within the same
        // bound, as its place comes free whoever makes the link's room.
        let Some(owing) = self.owing_now() else {
            return after;
        };
        let Some(seen) = wait.seen.replace(owing) else {
            wait.heard_us = now_us;
            return NextLook::Now;
        };
        let took = owing.frames != seen.frames;
        if took || owing.heard != seen.heard {
            wait.heard_us = now_us;
        }
        if took {
            return NextLook::Now;
        }
        // A group's room comes by itself, and says no word of the wait that a lease could be read of.
        if wait.groups != 0 {
            return after;
        }
        if !self.room_comes(by) {
            return NextLook::Never;
        }
        let silent_us = now_us.saturating_sub(wait.heard_us);
        if owing.lease_us.is_some_and(|lease_us| silent_us >= lease_us) {
            #[cfg(all(wz_runtime_link_owes, any(feature = "listen", feature = "group")))]
            self.tell_owed_silent(silent_us);
            return NextLook::Never;
        }
        after
    }

    /// Tell each link that is owed something that its peer was silent for `silent_us`, so the drain
    /// after these writes does not wait for its lease anew (`Self::tell_silences`).
    #[cfg(all(wz_runtime_link_owes, any(feature = "listen", feature = "group")))]
    fn tell_owed_silent(&self, silent_us: u64) {
        use wz_runtime_coop::session_drive::SessionDatagramLink;
        #[cfg(feature = "threads")]
        let seat = self.seat.sit_after_a_mark(self);
        #[cfg(not(feature = "threads"))]
        let seat = self.seat.sit(self);
        if seat.is_none() {
            return;
        }
        self.close_rows(&mut HoldersWait::none(), |face, read| {
            if let Some(pump) = pump_of(read).filter(|_| Self::face_is_owed(face)) {
                #[cfg(all(wz_send_lock, wz_in_place))]
                let _send = self.send_held();
                // The first reads away what the peer said before it fell silent, which no read of the
                // session's took since the close began.
                for _ in 0..2 {
                    SessionDatagramLink::silent_for(pump.link(), silent_us);
                }
            }
            true
        });
    }

    #[inline(always)]
    fn joins_any_group(&self) -> bool {
        #[cfg(feature = "group")]
        let joins = self.joins_groups;
        #[cfg(not(feature = "group"))]
        let joins = false;
        joins
    }

    /// Whether `face` owes its peer what the session keeps past its link: a declaration, a reply or the
    /// end of an answer. What a group owes its members its notes say apart.
    #[inline(always)]
    fn face_is_owed(face: &DirectFace<L, C, Abi>) -> bool {
        // Read of no word where a link is owed nothing past its batches: a read of one is made however
        // little is made of it.
        if !LINKS_ARE_OWED {
            return false;
        }
        #[cfg(feature = "group")]
        if face.words.read.marks.kind() == RowKind::Group {
            return false;
        }
        let debts = face.words.owes.word();
        #[cfg(not(wz_told_at_once))]
        if debts.told() {
            return true;
        }
        #[cfg(wz_owes_answers)]
        if debts.answers_left() {
            return true;
        }
        let _ = debts;
        false
    }

    /// The rows owed something (`Self::face_is_owed`), each with its place.
    fn owed_rows(&self) -> impl Iterator<Item = (usize, &DirectFace<L, C, Abi>)> + '_ {
        // A look at a row reads its word, so none is looked at in a build whose links are owed nothing.
        let looked_at = if LINKS_ARE_OWED { usize::MAX } else { 0 };
        let rows = self.direct.slots().enumerate().take(looked_at);
        rows.filter_map(|(at, face)| Some((at, face.filter(|face| Self::face_is_owed(face))?)))
    }

    fn links_owe(&self) -> bool {
        self.owed_rows().next().is_some()
    }

    /// Offer each link and group the batches its send place holds, and each link's stack the rest of
    /// what it was handed.
    fn offer_rows(&self, by: &mut HoldersWait) {
        #[cfg(feature = "app-transport")]
        if self.program_drives() {
            for face in self.direct.slots().flatten() {
                self.write_left_by(face, by);
            }
        }
        #[cfg(wz_runtime_link_owes)]
        if let Some(held) = self.lock_by(by) {
            // A link whose stack failed takes no more, which the count of what it took says.
            let _ = held.0.engine.transport.links.write_owed_now(&held.0.faces);
        }
    }

    /// Rest between two looks for the room of the groups that wait for it, `us` at most where a link is
    /// owed something too, and else for all that is left of the close's wait: how long the rest was
    /// bounded at. A group whose room no wait of the stack lasts until (`LinkWaits::parks_for_room`)
    /// is looked at each `us`. The link of each socket named is held until the rest ends: a close made
    /// by another thread may take the group apart meanwhile.
    #[cfg(feature = "group")]
    #[cold]
    #[inline(never)]
    fn rest_for_groups(&self, wait: &mut LinksWait, us: u64) -> u64 {
        use wz_runtime_coop::session_drive::{LinkWait, LinkWaits};
        use wz_session_core::bounded::{BoundedVec, Static};
        /// The most groups one rest waits for: with more, each rest is a look.
        const MOST: usize = 4;
        let mut rooms = BoundedVec::<LinkWait, MOST, Static>::new_static();
        let mut named = !self.links_owe();
        let mut asks = false;
        #[cfg(wz_waits_beside)]
        let mut links = crate::engine::HeldLinks::none(self);
        #[cfg(wz_waits_beside)]
        let mut holds = |at| links.hold(at);
        #[cfg(not(wz_waits_beside))]
        let holds = |_: usize| true;
        if let Some(held) = self.unreleased() {
            for group in crate::engine::groups_of(&held.0.faces).joins() {
                if !group.waits_for_room() {
                    continue;
                }
                match self.rooms.room_of(group.at()) {
                    Some(on) if self.rooms.waits().parks_for_room(on) && holds(group.at()) => {
                        named &= rooms.push(LinkWait::room(on)).is_ok();
                    }
                    _ => {
                        named = false;
                        asks = true;
                    }
                }
            }
        }
        if rooms.is_empty() {
            super::super::sleep_idle(us);
            wait.room_came = true;
            return us;
        }
        let us = if named {
            wait.left_us(self.read_out_clock_us())
        } else {
            us
        };
        #[cfg(all(test, feature = "std", feature = "app-transport", feature = "group"))]
        if let Some(came) = super::super::passed_in_the_world(self.rooms.waits(), &rooms, us) {
            wait.room_came = came || asks;
            return us;
        }
        wait.room_came = self.rooms.waits().wait_ready(&mut rooms, us) != 0 || asks;
        us
    }

    /// Write what the links and the groups are owed past their batches, as far as each has room now, and
    /// how many groups wait for more, whose room comes without the program's own calls. What a group had
    /// no room for is offered again where `room_came`, and by no other look
    /// (`GroupNotes::waits_for_room`).
    fn write_debts(&self, room_came: bool, by: &mut HoldersWait) -> usize {
        #[cfg(not(feature = "group"))]
        let _ = room_came;
        #[cfg(not(wz_close_hands_on))]
        let _ = by;
        #[cfg(not(feature = "group"))]
        let waiting = 0;
        #[cfg(feature = "group")]
        let mut waiting = 0_usize;
        #[cfg(feature = "group")]
        if self.joins_groups {
            if let Some(_seat) = self.seat.sit(self) {
                for (_, face) in self.direct.group_rows() {
                    // A read that holds the row still says what it owes as its step ends.
                    #[cfg(wz_close_hands_on)]
                    let Some(slot) = face.try_slot() else {
                        continue;
                    };
                    #[cfg(not(wz_close_hands_on))]
                    let slot = face.hold_slot();
                    // What another holder of the place keeps from it goes ahead of the Close.
                    if let Some(pump) = slot.0.rx().group() {
                        if room_came {
                            self.hear_room(face.at(), pump);
                        }
                        #[cfg(wz_close_hands_on)]
                        let waits = self.pay_group_by(face, pump, by);
                        #[cfg(not(wz_close_hands_on))]
                        let _behind = self.answer_owed(
                            #[cfg(wz_read_leaves)]
                            face,
                            &pump.notes(),
                        );
                        if !(self.program_drives() && pump.by_the_program()) {
                            #[cfg(all(test, any(feature = "multicast-send-hold", wz_send_lock)))]
                            (self.takes.group_leave_waits).fetch_add(1, Ordering::Relaxed);
                            #[cfg(not(wz_close_hands_on))]
                            let waits = pump.waits_for_room(self.place_turn().key());
                            waiting = waiting.saturating_add(usize::from(waits));
                            let notes = pump.notes();
                            if waits
                                && !notes.waits_for_room()
                                && !self.group_has_room(face.at(), pump.program_link())
                            {
                                notes.room_lacks();
                            }
                        }
                    }
                }
            }
        }
        // Declarations first, so no answer overtakes the one that names its key.
        #[cfg(wz_close_hands_on)]
        self.write_told_by(by);
        #[cfg(all(wz_plans, not(wz_close_hands_on)))]
        for (at, face) in self.owed_rows() {
            if face.words.owes.owes_told() {
                let _ = self.write_told_of(at, self.program_drives(), None);
            }
        }
        #[cfg(all(not(wz_plans), not(wz_told_at_once)))]
        if self
            .owed_rows()
            .any(|(_, face)| face.words.owes.owes_told())
        {
            self.write_told();
        }
        #[cfg(wz_owes_answers)]
        self.send_answers_owed();
        waiting
    }

    /// What the group of the row `face` is owed, said under the row's send place and the session, each
    /// waited for as `by` says: whether the group waits for its link's room to be told the rest. One whose
    /// place another thread holds still waits for none here: what it is owed is counted as it goes.
    /// `pump` is the group's, its row's read slot held.
    #[cfg(all(wz_close_hands_on, feature = "group"))]
    fn pay_group_by(
        &self,
        face: &DirectFace<L, C, Abi>,
        pump: &crate::engine::group::GroupPump<SinkOf<L>, C, GroupOf<L>, Abi>,
        by: &mut HoldersWait,
    ) -> bool {
        let Some(mut place) = self.group_place_to_close(face, by).flatten() else {
            return false;
        };
        let Some(tx) = place.tx() else {
            return false;
        };
        if self.shut().is_none() {
            let Some(mut held) = self.lock_by(by) else {
                return false;
            };
            self.pay_group(&mut held.0, &pump.notes(), tx, true);
        }
        pump.waits_for_room_of(tx)
    }

    /// Write each link what it is owed of the declarations, under one hold of the session waited for as
    /// `by` says, each place tried (`Self::write_told_decided`).
    #[cfg(wz_close_hands_on)]
    fn write_told_by(&self, by: &mut HoldersWait) {
        if !(self.owed_rows()).any(|(_, face)| face.words.owes.owes_told()) {
            return;
        }
        let Some(mut held) = self.lock_by(by) else {
            return;
        };
        let (_untold, _) = self.write_told_decided(&mut held.0, None);
        let _ = self.note_owing(&mut held.0);
        drop(held);
        // A topology list is written in the order of the faces, under a hold of its own.
        #[cfg(feature = "gossip")]
        for at in _untold.places() {
            let _ = self.write_told_of(at, false, None);
        }
    }

    /// What the links that are owed something came to (`Owing`). Each is read under its link's send
    /// place, which keeps what the counts are read of from the sends: `None` while another thread has one,
    /// which is not waited for. One that failed takes and says nothing more, and holds the close no
    /// longer than the others do.
    fn owing_now(&self) -> Option<Owing> {
        let mut owing = Owing {
            frames: 0,
            heard: 0,
            lease_us: Some(0),
        };
        if !LINKS_ARE_OWED {
            return Some(owing);
        }
        #[cfg(any(wz_reads_on, wz_keeps_between))]
        let _turn = self.look_turn()?;
        #[cfg(all(wz_one_lock, not(any(wz_reads_on, wz_keeps_between))))]
        let _core = self.lock_called();
        for (_, face) in self.owed_rows() {
            let mut held = match wz_runtime_coop::faces::hold_written(face, false) {
                Lend::Lent(held) => held,
                Lend::Held => return None,
                Lend::Empty => continue,
            };
            #[cfg(wz_runtime_link_owes)]
            let counts = {
                let Some(link) = held.link() else {
                    continue;
                };
                if link.facts.fact_write_owed_now().is_err() {
                    continue;
                }
                let counts = link.facts.fact_peer_counts();
                counts.map(|counts| counts.acked.wrapping_add(counts.came))
            };
            // A link no count is read of says nothing the wait could go by.
            #[cfg(not(wz_runtime_link_owes))]
            let counts = None::<u32>;
            let Some(wire) = held.tx().and_then(|tx| tx.wire()) else {
                continue;
            };
            owing.frames = owing.frames.wrapping_add(wire.actions.frames_numbered());
            #[cfg(wz_runtime_link_owes)]
            if let Some(counts) = counts {
                owing.heard = owing.heard.wrapping_add(counts);
            }
            let lease_us = wire.actions.adopted_lease_ms().saturating_mul(1_000);
            owing.lease_us = match (owing.lease_us, counts) {
                (Some(longest_us), Some(_)) if lease_us != 0 => Some(longest_us.max(lease_us)),
                _ => None,
            };
        }
        Some(owing)
    }

    /// Whether the room of a link that is owed something comes while the close waits: of its peer's
    /// reading alone, and of no call of the program's.
    fn room_comes(&self, by: &mut HoldersWait) -> bool {
        if !LINKS_ARE_OWED {
            return false;
        }
        let Some(held) = self.lock_by(by) else {
            return false;
        };
        let comes = |at| {
            let link = &held.0.faces.face(at)?.link;
            let wire = wz_runtime_coop::faces::LinkWire::wire(link)?;
            let carried =
                self.program_drives() && wz_runtime_coop::faces::FaceWire::by_the_program(&wire);
            #[cfg(wz_reads_out_beside)]
            let carried = {
                use wz_runtime_coop::faces::LeavesOwing;
                carried || super::super::LeftToSteps(&self.reading_out).leaves(&wire)
            };
            Some(!carried)
        };
        self.owed_rows().any(|(at, _)| comes(at) == Some(true))
    }

    /// Count lost what each group was never told of the declarations and of its ends. Left to the thread
    /// that finishes the close (`seat::LEFT_UNTOLD`) where `by` gives the session up.
    #[cfg(all(feature = "group", feature = "link-facts"))]
    pub(in crate::engine) fn count_untold_groups(&self, by: &mut HoldersWait) {
        if self.joins_groups {
            let Some(mut held) = self.lock_by(by) else {
                #[cfg(wz_close_hands_on)]
                let _again = self.seat.leave(crate::engine::seat::LEFT_UNTOLD);
                return;
            };
            let core = &mut held.0;
            let left = core.count_untold_groups();
            core.engine.transport.links.retire_never_left(left);
        }
    }

    /// Let go of what no link takes any more of what was held for it, whose callers were told that it
    /// went, and say in the log that the close left something, the `groups` that waited for room among
    /// the links.
    #[cfg(not(feature = "link-facts"))]
    fn leave_unwritten(&self, groups: usize) {
        let mut links = groups;
        let mut messages = 0_u32;
        for (at, face) in self.owed_rows() {
            links = links.saturating_add(1);
            #[cfg(wz_owes_answers)]
            {
                let lost = self.answers_owed.let_go_at(at, &face.words.owes);
                messages = messages.saturating_add(lost);
            }
            #[cfg(not(wz_owes_answers))]
            let _ = (at, face, &mut messages);
        }
        say_left(links, messages);
    }

    /// Count what the session holds still for the link of `face`, whose send part is `actions` and
    /// which it is about to let go of, as never left (`LinkTx::sends_nowhere`): the answers and the puts
    /// held for its room, and, where the session `closes` with it, the Finals left in their queries' rows
    /// and the declarations its peer was not told, which the next link of a session that stands is told.
    /// Under the session's lock, and under the link's send place where the session closes: what is staged
    /// for the link, and what a link that stands holds unwritten, is reached under that place alone.
    #[cfg(feature = "link-facts")]
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn count_what_stays(
        &self,
        core: &mut EngineState<L, C, Abi>,
        face: &DirectFace<L, C, Abi>,
        actions: &LinkHandle<C, SinkOf<L>>,
        closes: bool,
    ) {
        // A stream that ended under a declaration unmarked what its face is owed.
        if !closes && !Self::face_is_owed(face) {
            return;
        }
        #[cfg(test)]
        self.takes.stays_counted.fetch_add(1, Ordering::Relaxed);
        #[cfg(any(wz_owes_answers, not(wz_told_at_once)))]
        let at = face.at();
        let tx = &actions.link.tx;
        tx.sends_nowhere(closes, || {
            // What was staged for the link was ahead of all it was not handed yet. That of a link lost over
            // a session that stands was counted by the step that found it ended, whose write it failed.
            if closes {
                actions.lose_staged();
            }
            // Declarations first, as they would have left.
            #[cfg(not(wz_told_at_once))]
            if closes {
                core.send_owed_nowhere(at, actions);
            }
            #[cfg(wz_owes_answers)]
            {
                use crate::engine::owed::Sent;
                let mark = &face.words.owes;
                #[cfg(wz_put_rings)]
                while let Some(hand) = self.answers_owed.first_laid(at, mark, Default::default()) {
                    let _ = send_put_laid(actions, &hand, RoomAsk::Tries);
                    hand.sent();
                }
                while let Some(of) = self.answers_owed.first_at(at) {
                    let _ = (self.answers_owed).send_first_at(at, mark, &of, |written, bytes| {
                        let _ = send_owed(actions, written, bytes, RoomAsk::Tries);
                        Sent::Took
                    });
                    if !closes {
                        self.plane.note_stale();
                    }
                }
                let ends = |of: &wz_session_core::query_plane::UnsentFinal| {
                    let _ = send_final_reserved(actions, of.rid(), of.qos(), RoomAsk::Tries);
                };
                while let Some(of) = mark.first_refused() {
                    ends(&of);
                    self.answers_owed.pop_refused(mark);
                }
                let owed_end = || self.plane.with_holds(|holds| holds.row_final_at(at));
                while let Some(row) = closes.then(owed_end).flatten() {
                    // The replies their maker was refused, which it makes no more.
                    if row.unsaid != 0 {
                        actions.count_refused_lost(row.unsaid);
                    }
                    ends(&row.of);
                    self.plane.with_holds(|holds| {
                        holds.refused_said(&row.of);
                        holds.final_left(&row.of)
                    });
                }
            }
        });
        #[cfg(wz_told_at_once)]
        let _ = (core, closes);
    }

    /// Say what the close left, once the last row of the released session let go of its link
    /// (`EngineState::say_never_left`).
    #[cfg(feature = "link-facts")]
    pub(in crate::engine) fn say_what_the_close_left(&self, by: &mut HoldersWait) {
        let Some(mut held) = self.lock_by(by) else {
            return;
        };
        let core = &mut held.0;
        if core.engine.released && !core.holds_a_link() {
            core.say_never_left();
        }
    }
}

/// Say in the log what a close left its `links` that they took no more of, `messages` that their
/// callers were told went among it.
#[cfg(not(feature = "link-facts"))]
pub(in crate::engine) fn say_left(links: usize, messages: u32) {
    if links != 0 {
        wz_session_core::diag_warn!(
            target: wz_session_core::diag::LINK_TARGET,
            "the close left {links} links what they had no room for, {messages} messages among it"
        );
    }
}
