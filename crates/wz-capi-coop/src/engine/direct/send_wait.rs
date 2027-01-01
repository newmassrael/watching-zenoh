// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A program's wait until what its session was handed so far was taken by the links' sockets
//! (`Session::send_wait`), a barrier over what each link and group still holds of it.
//!
//! A send that returned left its message in one of three places: in the link's socket, in what the link
//! keeps for its socket's room, or in what the session holds for the link (a declaration, an answer, a
//! put, the batch a program keeps open). The wait goes over the links and the groups one after another
//! and passes each once a look at it, made with its send place held so that no send is half way,
//! finds nothing in the last two. What another thread is writing there holds the place, so it is waited
//! for like the rest. Of what a stream keeps the look takes the mark of the writes counted by then
//! (`SiteFacts::write_mark`) and waits until a writer drained that many, which it tells as it leaves
//! nothing owed: a program that goes on sending on a full link may be told late, and never early.
//!
//! The wait writes nothing of its own past the open batch: a session's read task writes what is held as
//! room comes, and a session the program steps is stepped by the wait's caller between two looks.

use super::*;
use wz_runtime_coop::session_drive::{CloseClock, LOOK_US};

/// How much of what a link's stack was handed before a look is to be drained.
#[cfg(wz_runtime_link_owes)]
type Handed = WriteMark;
/// A link of this build hands its stack each frame whole, so none is left to be drained.
#[cfg(not(wz_runtime_link_owes))]
type Handed = core::convert::Infallible;

/// Whether the link of `actions` has no room yet for what a batch window left on it, which is offered
/// it by the look that asks.
#[cfg(wz_windows_wait)]
pub(in crate::engine) fn holds_window<C: ClockSource + 'static, D: ?Sized + DynSink>(
    actions: &LinkActions<C, D>,
) -> bool {
    actions
        .batch_flush_after(0, u64::MAX)
        .is_ok_and(wz_session_core::session_actions::WindowSent::keeps)
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Wait until every link and group wrote what the session was handed before this call, for
    /// `given_ms` of the session's clock at most: how many of them hold some of it still, and `None`
    /// for a session closed before the call. A link or a group that ends meanwhile holds nothing any
    /// more, nor does any once the session closes: what they had not written is counted lost.
    ///
    /// `step` steps the session once, waiting for nothing, as its program does; it is made between two
    /// looks, and one refused, the session's read task or another thread's step serving it, is none.
    ///
    /// With `given_ms` 0, and from inside a call of the session's into the program, whose thread is
    /// the one that would write or hear the rest, each is looked at once and nothing is waited for.
    pub fn send_wait(&self, given_ms: u32, step: &dyn Fn()) -> Option<usize> {
        // The frames below hold the place the call is made from, which no look may take.
        if self.is_in_program_call() {
            return Some(1);
        }
        if self.shut().is_some() {
            return None;
        }
        self.send_open_batch();
        let given_us = if self.delivers_here() {
            0
        } else {
            u64::from(given_ms).saturating_mul(1_000)
        };
        let mut clock = CloseClock::begun_at(self.read_out_clock_us());
        let mut rows = self.direct.slots().flatten();
        let mut row = rows.next();
        let mut handed = None;
        loop {
            while let Some(face) = row.filter(|face| !self.wrote_all(face, &mut handed)) {
                let left_us = given_us.saturating_sub(clock.at(self.read_out_clock_us()));
                if self.shut().is_some() {
                    return Some(0);
                }
                if left_us == 0 {
                    let rest = rows.filter(|face| !self.wrote_all(face, &mut None));
                    return Some(rest.count().saturating_add(1));
                }
                // The step waits for nothing, so the wait below is the one the time given is counted
                // by.
                step();
                if self.wrote_all(face, &mut handed) {
                    break;
                }
                let rest_us = LOOK_US.min(left_us);
                super::super::sleep_idle(rest_us);
                clock.waited(rest_us);
            }
            if row.is_none() {
                return Some(0);
            }
            handed = None;
            row = rows.next();
        }
    }

    /// How many receivers the session knows now: the far end of each link that is up, and the members
    /// of each group; `None` for a closed session, and inside a call of its links into the program.
    pub fn receivers_known(&self) -> Option<usize> {
        let core = self.live()?;
        let links = Self::faces_up_in(&core.0);
        #[cfg(feature = "group")]
        let links = groups_of(&core.0.faces)
            .joins()
            .fold(links, |known, group| {
                known.saturating_add(group.members().count())
            });
        Some(links)
    }

    /// The messages every link and group of the session lost since it opened, as
    /// [`Self::session_counts`] counts them, read of a closed session too; `None` inside a call of the
    /// session's links into the program.
    pub fn messages_lost(&self) -> Option<u64> {
        if self.is_in_program_call() {
            return None;
        }
        Some(self.totals_of(&self.lock_called().0).lost_messages)
    }

    /// Write what the program's open batch holds, the batch left open, where it opened one.
    fn send_open_batch(&self) {
        if self.batching.load(Ordering::SeqCst) == 0 {
            return;
        }
        let step = wz_capi_port::BatchStep::Flush;
        // What a link failed of it is counted lost, and what one keeps of it is waited for by the looks
        // below, within the time given and not what its messages would wait.
        let _ = self.window_pass(
            Some(step),
            &BatchSteps::within(u64::MAX),
            #[cfg(wz_windows_wait)]
            None,
            #[cfg(wz_close_hands_on)]
            None,
        );
    }

    /// Whether the link or the group of `face` holds nothing more of what it was handed before the first
    /// look at it, which `handed` keeps the mark of between two looks. A face at rest, or whose link is
    /// not up yet, holds nothing.
    fn wrote_all(&self, face: &DirectFace<L, C, Abi>, handed: &mut Option<Handed>) -> bool {
        #[cfg(wz_runtime_link_owes)]
        if let Some(mark) = *handed {
            return face.site.facts().drained_to(mark);
        }
        #[cfg(not(wz_runtime_link_owes))]
        let _ = handed;
        #[cfg(any(wz_reads_on, wz_keeps_between))]
        let Some(_turn) = self.look_turn() else {
            return false;
        };
        #[cfg(all(wz_one_lock, not(any(wz_reads_on, wz_keeps_between))))]
        let _core = self.lock_called();
        let mut held = match wz_runtime_coop::faces::hold_written(face, false) {
            Lend::Lent(held) => held,
            Lend::Held => return false,
            Lend::Empty => return true,
        };
        let up = match held.tx().map(|tx| &tx.part) {
            None => return true,
            Some(RowTx::Link(session)) => {
                #[cfg(feature = "fragment-pacing")]
                if session.actions.link_keeps_paced() {
                    return false;
                }
                #[cfg(wz_windows_wait)]
                if holds_window(&session.actions) {
                    return false;
                }
                session.actions.is_established()
            }
            #[cfg(feature = "group")]
            Some(RowTx::Group(group)) => {
                if !group.is_live() {
                    return true;
                }
                if group.holds_unsent() {
                    return false;
                }
                #[cfg(wz_windows_wait)]
                if group.holds_window() {
                    return false;
                }
                true
            }
        };
        // Read with the place held: a send that takes a mark off the word does so under it, before it
        // sends what the mark names.
        let debts = face.words.owes.word();
        let unsent = debts.holds_unsent(up);
        #[cfg(wz_runtime_link_owes)]
        let unsent = unsent || {
            let owes = (up || debts.link_over()) && face.site.facts().owes_write();
            if owes {
                *handed = Some(face.site.facts().write_mark());
            }
            owes
        };
        !unsent
    }
}
