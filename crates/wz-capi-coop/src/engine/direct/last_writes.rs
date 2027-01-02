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
use wz_runtime_coop::session_drive::{hears_within_us, RestClock, LOOK_US};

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
    clock: RestClock,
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
    /// Whether the rest before this look ended as room came: what a group has no room for is offered it
    /// again then, and as the close begins.
    room_came: bool,
    /// Whether the rest before this look ended as what it named had room.
    room_told: bool,
    /// The links and groups with no room yet for what a batch window left on them
    /// ([`Session::end_batching`]).
    #[cfg(wz_windows_wait)]
    windows: room_wait::Unsettled,
    /// The link that owes its stack some of it still.
    #[cfg(all(wz_window_waits, any(wz_face_places, wz_send_lock)))]
    window_debt: Option<usize>,
}

/// The most groups one rest names: with more, each rest is a look.
#[cfg(any(feature = "group", wz_window_waits))]
const NAMED_GROUPS: usize = 4;

/// What one rest of the close names: each link's room, those groups' and the bell of the session's waits.
#[cfg(any(feature = "group", wz_window_waits))]
type NamedRooms = crate::engine::WaitsOf<{ wz_session_core::caps::MAX_FACES + NAMED_GROUPS + 2 }>;

/// What a look at the links finds the close to do ([`Session::look_at_owed`]).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::engine) enum NextLook {
    /// Offer them more at once.
    Now,
    /// Offer them more after a rest of these microseconds: what is waited for tells nobody that it came.
    After(u64),
    /// Offer them more once one has room, and after these microseconds at most
    /// ([`Session::rest_for_room`]).
    Room(u64),
    /// Never: the rest is lost.
    Never,
}

impl LinksWait {
    /// A wait of `given_us` that begins as the session's clock reads `clock_us`.
    pub(in crate::engine) fn begun_at(clock_us: u64, given_us: u64) -> Self {
        Self {
            clock: RestClock::begun_at(clock_us, super::super::host_us),
            given_us,
            seen: None,
            heard_us: 0,
            looked: false,
            groups: 0,
            room_came: true,
            room_told: false,
            #[cfg(wz_windows_wait)]
            windows: room_wait::Unsettled::none(0),
            #[cfg(all(wz_window_waits, any(wz_face_places, wz_send_lock)))]
            window_debt: None,
        }
    }

    /// Whether a link owes its stack some of what a batch window held.
    fn owes_window(&self) -> bool {
        #[cfg(all(wz_window_waits, any(wz_face_places, wz_send_lock)))]
        let owes = self.window_debt.is_some();
        #[cfg(not(all(wz_window_waits, any(wz_face_places, wz_send_lock))))]
        let owes = false;
        owes
    }

    /// Whether the link or the group at place `at` is waited for by the end of a batch window.
    #[cfg(any(feature = "group", wz_window_waits))]
    fn ends_window_at(&self, at: usize) -> bool {
        #[cfg(wz_windows_wait)]
        let keeps = self.windows.contains(at);
        #[cfg(not(wz_windows_wait))]
        let keeps = false;
        #[cfg(all(wz_window_waits, any(wz_face_places, wz_send_lock)))]
        let keeps = keeps || self.window_debt == Some(at);
        let _ = at;
        keeps
    }

    /// `groups` wait for the room of their links, which a look at the links says nothing of.
    #[cfg(wz_lays_on_groups)]
    pub(in crate::engine) fn wait_for_groups(&mut self, groups: usize) {
        self.groups = groups;
    }

    /// The close rested for `us` at most between two looks, until something came where `came`.
    pub(in crate::engine) fn rested(&mut self, us: u64, came: bool) {
        self.clock.rested(us, came);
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
    /// Close the program's batch window ahead of the session's end, within `given_us`, what is left of
    /// the close's time: what it holds was answered as sent, and waits for its links' room as a stop's
    /// does and no longer (`Session::window_wait_us`), while the read task still makes that room. What is
    /// left of the time then.
    ///
    /// Made where the window is closed and a stop that waited for no room left some of it held; a session
    /// with none waits for no send's place here.
    ///
    /// Each pass takes the places and the session as every step of the close does, in what `by` has left. A
    /// window on a link another thread has past that is left to it, as the rest of the close is, and what
    /// it held leaves ahead of that link's Close or is counted as the link goes.
    // Out of line: what a step of the windows notes would lie under all the close does after it.
    #[inline(never)]
    pub(in crate::engine) fn end_batching(&self, given_us: u64, by: &mut HoldersWait) -> u64 {
        if self.batching.load(Ordering::SeqCst) == 0 {
            return given_us;
        }
        // Counted from ahead of the first pass, which may wait for a place.
        let began_us = self.read_out_clock_us();
        let stop_us = self.lock_by(by).map(|held| Self::window_wait_us(&held.0));
        let within_us = stop_us.unwrap_or(0).min(given_us);
        let mut wait = LinksWait::begun_at(began_us, within_us);
        // A thread that waits for no room has none come by waiting here.
        #[cfg(wz_windows_wait)]
        let waits = !self.waits_for_no_room();
        #[cfg(not(wz_windows_wait))]
        let waits = true;
        let mut step = Some(BatchStep::Stop);
        let _ = self.word_window(BatchStep::Stop);
        loop {
            let left_us = wait.left_us(self.read_out_clock_us());
            let steps = BatchSteps::within(within_us);
            #[cfg(wz_windows_wait)]
            steps.spent_us.set(match left_us {
                _ if !waits => self.wait_before_drop_us,
                0 => u64::MAX,
                left_us => within_us.saturating_sub(left_us),
            });
            let owes = self.window_pass(
                step,
                &steps,
                #[cfg(wz_windows_wait)]
                None,
                #[cfg(wz_close_hands_on)]
                Some(by),
            );
            #[cfg(wz_windows_wait)]
            {
                wait.windows = room_wait::Unsettled::found(steps.found.get());
                step = steps.keeps().then_some(BatchStep::Flush);
            }
            #[cfg(not(wz_windows_wait))]
            {
                step = None;
            }
            #[cfg(all(wz_window_waits, any(wz_face_places, wz_send_lock)))]
            {
                let owes = owes.filter(|owes| owes.owing && !owes.failed);
                wait.window_debt = owes.map(|owes| owes.at);
            }
            #[cfg(not(all(wz_window_waits, any(wz_face_places, wz_send_lock))))]
            let _ = owes;
            if left_us == 0 || !waits || by.is_spent() || !(step.is_some() || wait.owes_window()) {
                break;
            }
            // Those whose every message may be dropped are given up sooner.
            #[cfg(wz_windows_wait)]
            let left_us = match steps.drops.get().is_empty() {
                true => left_us,
                false => {
                    let spent_us = within_us.saturating_sub(left_us);
                    left_us.min(self.wait_before_drop_us.saturating_sub(spent_us))
                }
            };
            // Room that came and was of no use is there at the next ask too.
            if core::mem::take(&mut wait.room_told) {
                let us = left_us.min(LOOK_US);
                super::super::sleep_idle(us);
                wait.rested(us, false);
            } else {
                self.rest_for_room(&mut wait, left_us, by);
            }
        }
        let left_us = wait.left_us(self.read_out_clock_us());
        given_us.saturating_sub(within_us.saturating_sub(left_us))
    }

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
                    super::super::sleep_idle(us);
                    wait.rested(us, false);
                }
                NextLook::Room(us) => self.rest_for_room(&mut wait, us, by),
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
        let heard = took || owing.heard != seen.heard;
        if heard {
            wait.heard_us = now_us;
        }
        if took {
            return NextLook::Now;
        }
        // Room that came and was of no use to what waits for it is there at the next ask too.
        let idle_room = core::mem::take(&mut wait.room_told) && !heard;
        let until = |us: u64| match idle_room {
            true => after,
            false => NextLook::Room(us.min(left_us)),
        };
        // A group's room comes by itself, and says no word of the wait that a lease could be read of. The
        // peers of the links beside it are heard meanwhile, so each is waited for from its last word; a
        // lease of naught is no link's.
        if wait.groups != 0 {
            let lease_us = owing.lease_us.filter(|&lease_us| lease_us != 0);
            return until(lease_us.map_or(left_us, hears_within_us));
        }
        if !self.room_comes(by) {
            return NextLook::Never;
        }
        let Some(lease_us) = owing.lease_us else {
            return until(left_us);
        };
        let silent_us = now_us.saturating_sub(wait.heard_us);
        if silent_us >= lease_us {
            #[cfg(all(wz_runtime_link_owes, any(feature = "listen", feature = "group")))]
            self.tell_owed_silent(silent_us);
            return NextLook::Never;
        }
        until(hears_within_us(lease_us).min(lease_us.saturating_sub(silent_us)))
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

    pub(crate) fn links_owe(&self) -> bool {
        self.owed_rows().next().is_some()
    }

    /// Offer each link and group the batches its send place holds, and each link's stack the rest of
    /// what it was handed.
    fn offer_rows(&self, by: &mut HoldersWait) {
        // Where each write ends in its call no link is left owing one.
        #[cfg(not(any(feature = "app-transport", wz_runtime_link_owes)))]
        let _ = by;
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
        #[cfg(not(any(feature = "app-transport", wz_runtime_link_owes)))]
        let _ = by;
    }

    /// Rest between two looks until what waits for room has it, `most_us` at most: each link that is owed
    /// something and whose room comes while the close waits, and each group. One whose room no wait of the
    /// stack lasts until (`LinkRooms::parks_for_room`), or that waits for something else, a turn of its
    /// place, makes the rest a look. What each socket named belongs to is held until the rest ends: a close
    /// made by another thread may take it apart meanwhile. Where sends wait beside the session's reader the
    /// rest is one of their sleeps (`LinkRooms::rest_in_stack`).
    #[cfg(any(feature = "group", wz_window_waits))]
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn rest_for_room(
        &self,
        wait: &mut LinksWait,
        most_us: u64,
        by: &mut HoldersWait,
    ) {
        #[cfg(wz_window_waits)]
        use wz_runtime_coop::session_drive::LinkWait;
        #[cfg(not(wz_behind_waiters))]
        use wz_runtime_coop::session_drive::LinkWaits;
        let mut rooms = NamedRooms::new_static();
        // Ahead of the look at who owes: what leaves a link after it rings.
        #[cfg(wz_behind_waiters)]
        let seen = self.rooms.rings_now();
        // With no bell a sleep is a look, whatever it names.
        let mut named = cfg!(not(wz_behind_waiters)) || self.rooms.waits_apart();
        #[cfg(feature = "group")]
        let mut asks = false;
        #[cfg(wz_waits_beside)]
        let mut held = crate::engine::HeldLinks::none(self);
        // A close that gave the session up offers nothing more, so it rests for nothing.
        let Some(core) = self.lock_by(by) else {
            return;
        };
        if !core.0.engine.released {
            for (at, face) in self.direct.slots().enumerate() {
                if !(wait.ends_window_at(at) || face.is_some_and(Self::face_is_owed)) {
                    continue;
                }
                #[cfg(wz_window_waits)]
                {
                    use wz_runtime_coop::faces::RoomOwed;
                    if !self.room_comes_to(&core.0, at) {
                        continue;
                    }
                    let owed = self.room_named(
                        &core.0,
                        at,
                        #[cfg(feature = "threads")]
                        &mut held,
                    );
                    named &= matches!(owed, RoomOwed::On(on)
                        if self.rooms.parks_for_room(on) && rooms.push(LinkWait::room(on)).is_ok());
                }
                #[cfg(not(wz_window_waits))]
                {
                    let _ = at;
                    named = false;
                }
            }
            #[cfg(feature = "group")]
            for group in crate::engine::groups_of(&core.0.faces).joins() {
                let at = group.at();
                if !(group.waits_for_room() || wait.ends_window_at(at)) {
                    continue;
                }
                if !self.names_room_of(
                    at,
                    &mut rooms,
                    #[cfg(wz_waits_beside)]
                    &mut held,
                ) {
                    named = false;
                    asks = true;
                }
            }
        }
        drop(core);
        // Nothing named is nothing that ends a rest.
        let us = match named && !rooms.is_empty() {
            true => most_us,
            false => most_us.min(LOOK_US),
        };
        if rooms.is_empty() {
            super::super::sleep_idle(us);
            wait.room_came = true;
            wait.rested(us, false);
            return;
        }
        #[cfg(wz_behind_waiters)]
        let came = self.rooms.rest_in_stack(seen, &mut rooms, us);
        #[cfg(not(wz_behind_waiters))]
        let came = super::super::InStack(self.rooms.waits()).wait_ready(&mut rooms, us) != 0;
        wait.room_told = came;
        wait.room_came = came;
        #[cfg(feature = "group")]
        {
            wait.room_came |= asks;
        }
        wait.rested(us, came);
    }

    /// Name in `rooms`, what one rest names, the room the face or the group at place `at` waits for, what
    /// it belongs to held by `held`: whether the rest lasts until it comes. Asked with the session held.
    #[cfg(any(
        feature = "group",
        all(feature = "send-wait", wz_windows_wait, wz_window_waits)
    ))]
    pub(in crate::engine) fn names_room_of<const N: usize>(
        &self,
        at: usize,
        rooms: &mut crate::engine::WaitsOf<N>,
        #[cfg(wz_waits_beside)] held: &mut crate::engine::HeldLinks<'_, Self>,
    ) -> bool {
        use wz_runtime_coop::session_drive::LinkWait;
        let on = self.rooms.room_of(at);
        let on = on.filter(|&on| self.rooms.parks_for_room(on));
        #[cfg(wz_waits_beside)]
        let on = on.filter(|_| held.hold(at));
        on.is_some_and(|on| rooms.push(LinkWait::room(on)).is_ok())
    }

    /// As above, in a build whose links and groups name no room: a look.
    #[cfg(not(any(feature = "group", wz_window_waits)))]
    pub(in crate::engine) fn rest_for_room(
        &self,
        wait: &mut LinksWait,
        most_us: u64,
        _: &mut HoldersWait,
    ) {
        let us = most_us.min(LOOK_US);
        super::super::sleep_idle(us);
        wait.rested(us, false);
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
                let _ = self.write_told_of(
                    at,
                    self.program_drives(),
                    None,
                    None,
                    super::StateTurn::default(),
                );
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
            let _ = self.write_told_of(at, false, None, None, super::StateTurn::default());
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
        self.owed_rows()
            .any(|(at, _)| self.room_comes_to(&held.0, at))
    }

    /// [`Self::room_comes`], of the link at place `at` alone.
    fn room_comes_to(&self, core: &EngineState<L, C, Abi>, at: usize) -> bool {
        let link = core.faces.face(at).map(|face| &face.link);
        let Some(wire) = link.and_then(wz_runtime_coop::faces::LinkWire::wire) else {
            return false;
        };
        let carried =
            self.program_drives() && wz_runtime_coop::faces::FaceWire::by_the_program(&wire);
        #[cfg(wz_reads_out_beside)]
        let carried = {
            use wz_runtime_coop::faces::LeavesOwing;
            carried || super::super::LeftToSteps(&self.reading_out).leaves(&wire)
        };
        !carried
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
            core.leave_behind(left);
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
        #[cfg(not(wz_told_at_once))]
        let at = face.at();
        let tx = &actions.link.tx;
        tx.sends_nowhere(closes, || {
            // What was staged for the link was ahead of all it was not handed yet. That of a link lost over
            // a session that stands was counted by the step that found it ended, whose write it failed.
            if closes {
                actions.lose_staged();
            }
            // Declarations first, as they would have left, unless the close counted them.
            #[cfg(not(wz_told_at_once))]
            if closes && !core.engine.untold_counted {
                core.send_owed_nowhere(at, actions);
            }
            #[cfg(wz_owes_answers)]
            self.count_answers(face, actions, closes);
        });
        #[cfg(wz_told_at_once)]
        let _ = (core, closes);
    }

    /// The answers and the puts of [`Self::count_what_stays`].
    // Out of line: the declarations' walk, the deepest of a close, lies under the caller's frame.
    #[cfg(all(feature = "link-facts", wz_owes_answers))]
    #[cold]
    #[inline(never)]
    fn count_answers(
        &self,
        face: &DirectFace<L, C, Abi>,
        actions: &LinkHandle<C, SinkOf<L>>,
        closes: bool,
    ) {
        use crate::engine::owed::Sent;
        let at = face.at();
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
        let owed_end = || self.plane.row_final(at, None);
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

    /// Count what each link that stands as the close lets go of the session's rows was not told of the
    /// declarations, which only the rows say: read past them, each declaration the peer was told would
    /// count as a retraction owed it, and the close tells no peer of those (`Session::let_go_of_rows`).
    /// A link whose send place another holds is not waited for, as the close may be made below a call that
    /// holds it: its messages are counted, and their bytes are not.
    #[cfg(all(feature = "link-facts", not(wz_told_at_once)))]
    pub(crate) fn count_untold_links(&self, by: &mut HoldersWait) {
        let Some(mut held) = self.lock_by(by) else {
            return;
        };
        let core = &mut held.0;
        // Once, by a close that gave up and is finished later as well.
        if core::mem::replace(&mut core.engine.untold_counted, true) {
            return;
        }
        if core.holds_a_link() {
            for (at, face) in self.direct.slots().enumerate() {
                let mut held = match face.map_or(Lend::Empty, |face| {
                    wz_runtime_coop::faces::hold_written(face, false)
                }) {
                    Lend::Lent(held) => held,
                    Lend::Held => {
                        let messages = core.count_owed(at);
                        let links = &mut core.engine.transport.links;
                        links.retire_lost(messages.into());
                        core.leave_behind(wz_session_core::link::NeverLeft {
                            messages: messages.into(),
                            ..Default::default()
                        });
                        continue;
                    }
                    Lend::Empty => continue,
                };
                if let Some(wire) = held.tx().and_then(|tx| tx.wire()) {
                    let actions = &wire.actions;
                    let tx = &actions.link.tx;
                    tx.sends_nowhere(false, || core.send_owed_nowhere(at, actions));
                }
            }
        }
    }

    /// Say what the close left, once the last row of the released session let go of its link
    /// (`EngineState::left_by_the_close`).
    #[cfg(feature = "link-facts")]
    pub(in crate::engine) fn say_what_the_close_left(&self, by: &mut HoldersWait) {
        if let Some(mut held) = self.lock_by(by) {
            let _ = Self::report_of(&mut held.0);
        }
    }

    /// What the session's close left: the numbers of its one line in the log, which is said by now
    /// where there is anything to say. The same at each call once it is over.
    #[cfg(feature = "link-facts")]
    pub fn close_report(&self) -> CloseReport {
        #[cfg(wz_close_hands_on)]
        {
            // No close came to release it, whoever holds it.
            if !self.standing.begun() {
                return CloseReport::Stands;
            }
            // The thread a close was left to may hold the session for as long as it is stopped: what it
            // has not finished is not over, and nothing waits for it. One that holds the session of a
            // close that ended does nothing of it, and is waited for no longer than one that runs takes.
            let over = self.standing.ended() && !self.seat.is_left(crate::engine::seat::LEFT_ROWS);
            let held = if over {
                self.lock_within(READER_LOOK_US * 1_000)
            } else {
                self.try_lock()
            };
            held.map_or(CloseReport::Pending, |mut held| {
                Self::report_of(&mut held.0)
            })
        }
        #[cfg(not(wz_close_hands_on))]
        Self::report_of(&mut self.lock_called().0)
    }

    /// [`Self::close_report`], under the session's lock.
    #[cfg(feature = "link-facts")]
    #[cold]
    #[inline(never)]
    fn report_of(core: &mut EngineState<L, C, Abi>) -> CloseReport {
        if !core.engine.released {
            return CloseReport::Stands;
        }
        if core.holds_a_link() {
            return CloseReport::Pending;
        }
        CloseReport::Over(core.left_by_the_close())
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
