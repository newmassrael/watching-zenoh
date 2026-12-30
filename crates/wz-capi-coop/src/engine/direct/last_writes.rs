// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a session's close writes for the calls made before it, ahead of each link's Close and each
//! group's.
//!
//! The caller of each was answered: a value, a get or a reply that another thread left the program's
//! step, a declaration or a reply its link had no room for, and the Final left in its query's row. No
//! step comes after the close to send them, and a peer that finds the stream ended waits out its get
//! for the end of the answer. The links take them a batch at a time, so they are written for as long as
//! a link takes more. The room of a host's link comes while the close waits, which it does for as long
//! as it waits for a link's room at all (`wait_before_close`); that of a link the program carries comes of
//! the program's own calls after this one, so it is offered what it takes now and waited for never.
//! What is left then is counted lost and logged.

use super::*;
use wz_runtime_coop::session_drive::{CloseClock, LOOK_US};

/// How a close's last writes ended ([`Session::write_rows_left`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::engine) enum LastWrites {
    /// The links took all of it.
    Took,
    /// Some was left with no wait for the room of its link.
    Left,
    /// Some was left once the close's wait for room was over.
    Spent,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Send each link and group what the session's next steps would have sent for the calls made
    /// before its close, ahead of the Close (the module's head), waiting for room where a link's comes
    /// without the program, wherever the close is made, as the drain after it does
    /// (`Session::drain_links`). A close from inside a read, whose reader sits in the
    /// seat, leaves the groups' declarations, which end with the session.
    #[inline(always)]
    pub(in crate::engine) fn write_rows_left(&self) -> LastWrites {
        if !self.joins_any_group() && !self.program_drives() && !self.links_owe() {
            return LastWrites::Took;
        }
        cold_path();
        self.write_each_left()
    }

    #[inline(never)]
    fn write_each_left(&self) -> LastWrites {
        let mut clock = CloseClock::begun_at(self.read_out_clock_us());
        // A link that takes all the while a thread goes on replying ends at the bound too.
        let wait_us = self.close_wait_us();
        let bound_us = wait_us.max(LOOK_US);
        let mut taken = None;
        let mut passed = false;
        let ended = loop {
            // The send this close is made inside of holds its link's place, which is waited for below.
            #[cfg(feature = "app-transport")]
            if self.is_in_program_call() {
                break LastWrites::Left;
            }
            self.offer_rows();
            let now_us = clock.at(self.read_out_clock_us());
            if passed && !self.links_owe() {
                break LastWrites::Took;
            }
            // A link another thread sends on now says nothing: the next look reads it, within the
            // same bound, as its place comes free whoever makes the link's room.
            let took = self.taken_of_owing();
            if took.is_none() || taken == took {
                if took.is_some() && !self.room_comes() {
                    break LastWrites::Left;
                }
                let left_us = wait_us.saturating_sub(now_us);
                if left_us == 0 {
                    break LastWrites::Spent;
                }
                let rest_us = LOOK_US.min(left_us);
                super::super::sleep_idle(rest_us);
                clock.waited(rest_us);
            } else if now_us >= bound_us {
                break LastWrites::Spent;
            }
            taken = took.or(taken);
            passed = true;
            self.write_debts();
        };
        self.leave_unwritten(ended);
        ended
    }

    /// How long the close waits for a link's room: the session's `wait_before_close`.
    fn close_wait_us(&self) -> u64 {
        #[cfg(wz_owes_answers)]
        {
            self.owed_wait_us
        }
        #[cfg(not(wz_owes_answers))]
        {
            let held = self.lock_called();
            held.0.engine.config.tx_queue.wait_before_close_us
        }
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
        let rows = self.direct.slots().enumerate();
        rows.filter_map(|(at, face)| Some((at, face.filter(|face| Self::face_is_owed(face))?)))
    }

    fn links_owe(&self) -> bool {
        self.owed_rows().next().is_some()
    }

    /// Whether the link at place `at` is owed something still.
    #[cfg(any(feature = "listen", feature = "group"))]
    pub(in crate::engine) fn is_owed_at(&self, at: usize) -> bool {
        self.direct.get(at).is_some_and(Self::face_is_owed)
    }

    /// Offer each link and group the batches its send place holds, and each link's stack the rest of
    /// what it was handed.
    fn offer_rows(&self) {
        #[cfg(feature = "app-transport")]
        if self.program_drives() {
            for face in self.direct.slots().flatten() {
                self.write_left(face);
            }
        }
        #[cfg(wz_runtime_link_owes)]
        {
            let held = self.lock_called();
            // A link whose stack failed takes no more, which the count of what it took says.
            let _ = held.0.engine.transport.links.write_owed_now(&held.0.faces);
        }
    }

    /// Write what the links and the groups are owed past their batches, as far as each has room now.
    fn write_debts(&self) {
        #[cfg(feature = "group")]
        if self.joins_groups {
            if let Some(_seat) = self.seat.sit(self) {
                for (_, face) in self.direct.group_rows() {
                    if let Some(pump) = face.hold_slot().0.rx().group() {
                        self.answer_owed(&pump.notes());
                    }
                }
            }
        }
        // Declarations first, so no answer overtakes the one that names its key.
        #[cfg(wz_plans)]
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
    }

    /// A count that moves with each frame the links that are owed something take, and wraps. Each is
    /// read under its link's send place, which keeps what the count is read of from the sends: `None`
    /// while another thread has one, which is not waited for.
    fn taken_of_owing(&self) -> Option<u32> {
        #[cfg(any(wz_reads_on, wz_keeps_between))]
        let _turn = self.look_turn()?;
        #[cfg(all(wz_one_lock, not(any(wz_reads_on, wz_keeps_between))))]
        let _core = self.lock_called();
        let mut taken = 0_u32;
        for (_, face) in self.owed_rows() {
            let mut held = match wz_runtime_coop::faces::hold_written(face, false) {
                Lend::Lent(held) => held,
                Lend::Held => return None,
                Lend::Empty => continue,
            };
            if let Some(wire) = held.tx().and_then(|tx| tx.wire()) {
                taken = taken.wrapping_add(wire.actions.frames_numbered());
            }
        }
        Some(taken)
    }

    /// Whether the room of a link that is owed something comes without the program's own calls.
    fn room_comes(&self) -> bool {
        if !self.program_drives() {
            return true;
        }
        let held = self.lock_called();
        let comes = |at| {
            let link = &held.0.faces.face(at)?.link;
            let wire = wz_runtime_coop::faces::LinkWire::wire(link)?;
            Some(!wz_runtime_coop::faces::FaceWire::by_the_program(&wire))
        };
        self.owed_rows().any(|(at, _)| comes(at) == Some(true))
    }

    /// Count lost what no link takes any more of the replies held for it, whose callers were told that
    /// they went, and what each group was never told of the declarations, and say in the log that the close left something. What the links' own batches hold
    /// still is counted as they end.
    fn leave_unwritten(&self, ended: LastWrites) {
        #[cfg(all(feature = "group", feature = "link-facts"))]
        if self.joins_groups {
            let mut held = self.lock_called();
            let core = &mut held.0;
            let tables = tables_mut(&mut core.app);
            for group in crate::engine::groups_of(&core.faces).joins() {
                group.count_untold(tables);
            }
        }
        let mut links = 0_usize;
        let mut replies = 0_u32;
        for (at, face) in self.direct.slots().enumerate() {
            let Some(face) = face else {
                continue;
            };
            let owed = Self::face_is_owed(face);
            #[cfg(all(feature = "app-transport", wz_runtime_link_owes))]
            let owed = owed || (self.program_drives() && face.site.facts().owes_write());
            links = links.saturating_add(usize::from(owed));
            #[cfg(wz_owes_answers)]
            if ended != LastWrites::Took {
                let lost = self.answers_owed.let_go_at(at, &face.words.owes);
                replies = replies.saturating_add(lost);
                #[cfg(feature = "link-facts")]
                if lost != 0 {
                    let held = self.lock_called();
                    self.of_waited_link(&held.0, at, |link| link.count_refused_lost(lost));
                }
            }
            #[cfg(not(wz_owes_answers))]
            let _ = (at, ended, &mut replies);
        }
        if links != 0 {
            wz_session_core::diag_warn!(
                target: wz_session_core::diag::LINK_TARGET,
                "the close left {links} links what they had no room for, {replies} replies among it"
            );
        }
    }
}
