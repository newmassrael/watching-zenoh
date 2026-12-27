// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A close that waits for the session's threads under one deadline and leaves the session closing
//! where they have not ended by then (`held-close`): what a program whose close has a deadline asks
//! for ([`Session::hold_close`]).
//!
//! The ordinary close waits for the calls of the session in flight on other threads however long
//! they take, so a program whose callback never returns never has its close back. This one marks
//! the session closing as [`Session::begin_closing`] does, sets one deadline for the whole close,
//! has the session's threads end ([`HeldClose::quiet`]), and leaves the session closing where they
//! have not by then: nothing of it is let go of, nothing new is written, asked, declared or kept on
//! it, no read task is armed or started, and the close asked again goes on from there under the same
//! deadline. Only a session whose threads ended is closed, by [`Session::close`], which then finds
//! none to wait for.

use core::sync::atomic::Ordering;

use wz_capi_port::{EngineCallbacks, EngineDeliveries as _};
use wz_runtime_coop::ClockSource;

#[cfg(feature = "threads")]
use super::{held, lock, os, ReadTask};
use super::{CoopLinks, EngineState, Session};

/// How long a close that keeps the session closing waits for its threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseWithin {
    /// This many milliseconds from the call that marks the session closing, counted on the
    /// session's clock over every call of the close.
    Ms(u32),
    /// For as long as they take.
    Forever,
}

/// What a session that still owes its program refuses a close that waits for its threads for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseRefusing {
    /// For nothing: the close ends what is owed.
    Nothing,
    /// A get whose end was not handed out, or a query not yet answered
    /// ([`Session::is_settled`]).
    Unsettled,
    /// A query the program keeps past its callback.
    KeptQueries,
}

/// Why [`Session::hold_close`] did not hold the close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldCloseRefused {
    /// Another call of the close is under way on another thread; nothing done.
    UnderWay,
    /// The caller is in a call of the session's own, which the close would wait for; nothing
    /// done.
    Inside,
    /// The session still owes its program what the close was told to refuse for: it is left
    /// closing, as a close that stops at what is still owed leaves it, with no deadline set.
    Unsettled,
}

/// One call of a close that waits for its session's threads: while it stands, another is refused.
pub struct HeldClose<
    'a,
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
> {
    session: &'a Session<L, C, Abi>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks> Drop
    for HeldClose<'_, L, C, Abi>
{
    fn drop(&mut self) {
        self.session.close_call.store(false, Ordering::Release);
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    HeldClose<'_, L, C, Abi>
{
    /// Wait, until the close's deadline, for the session's threads to end, for the calls of it in
    /// flight on other threads to return and for a start under way to end: whether they did.
    /// Looked at once however late it is, so a close asked again after its deadline closes a
    /// session that came to rest meanwhile. From a `true` on no thread of the library's reads the
    /// session, and [`Session::close`] waits for none.
    pub fn quiet(&self) -> bool {
        #[cfg(feature = "threads")]
        {
            let session = self.session;
            session.tell_run_over();
            let until_ms = session.close_until_ms.load(Ordering::Acquire);
            while !session.runs_let_go() {
                if session.now_ms() >= until_ms {
                    return false;
                }
                // A thread's end, which no condition of the session tells, is among what is
                // waited for, so the wait looks again rather than be told.
                os::sleep_ms(1);
            }
            true
        }
        #[cfg(not(feature = "threads"))]
        {
            // Every call of the session runs on the caller's thread, and none is below it.
            true
        }
    }
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Begin, or go on with, a close that waits for the session's threads under one deadline:
    /// refused with nothing done while another call of it is under way, and from a call of the
    /// session's own. Otherwise the session is marked closing as [`Self::begin_closing`] marks it,
    /// under the hold every get begins in, and the call that finds no deadline set refuses where
    /// the session owes its program what `refusing` names, the session left closing, or sets the
    /// deadline `within` says, which no later call moves, and ends the session's runs: from then on
    /// no read task is armed or started and no query kept. A closed session is held by nothing,
    /// and closed again.
    pub fn hold_close(
        &self,
        refusing: CloseRefusing,
        within: CloseWithin,
    ) -> Result<HeldClose<'_, L, C, Abi>, HoldCloseRefused> {
        if self.calls_here() {
            return Err(HoldCloseRefused::Inside);
        }
        // One call at a time: the mark taken here is given back as the call drops, a refusal's
        // below included.
        if self.close_call.swap(true, Ordering::AcqRel) {
            return Err(HoldCloseRefused::UnderWay);
        }
        let call = HeldClose { session: self };
        let core = self.lock_called();
        // Marked before what is owed is read, as `Session::close_if_settled` marks it, so no get
        // begins between the reading and the close.
        self.closing.store(true, Ordering::Release);
        // The call that begins the close is the one that finds no deadline set: one call stands at
        // a time, so the deadline read here moves under none.
        let begins = !self.close_held();
        if begins && self.owes_for(&core.0, refusing) {
            return Err(HoldCloseRefused::Unsettled);
        }
        if begins {
            let until_ms = match within {
                // Past zero, which is no deadline.
                CloseWithin::Ms(ms) => (core.0.engine.clock.now_us() / 1000)
                    .saturating_add(u64::from(ms))
                    .max(1),
                CloseWithin::Forever => u64::MAX,
            };
            self.close_until_ms.store(until_ms, Ordering::Release);
        }
        drop(core);
        // The session's run is over, once, as a stop ends it (`Session::stop_reader`): under the
        // reader's lock, where an arm or a start of a read task reads the deadline just set and
        // begins no other.
        #[cfg(feature = "threads")]
        if begins {
            let _reader = lock(&self.reader);
            self.end_run();
        }
        Ok(call)
    }

    /// Whether the session owes the program what `refusing` names, which a closed one never does:
    /// read under its lock, where every get begins, as [`Self::is_settled`] reads it.
    fn owes_for(&self, core: &EngineState<L, C, Abi>, refusing: CloseRefusing) -> bool {
        if core.engine.released {
            return false;
        }
        match refusing {
            CloseRefusing::Nothing => false,
            CloseRefusing::Unsettled => self.owes_the_program(core),
            CloseRefusing::KeptQueries => self.keeps_a_query(),
        }
    }

    /// Whether the program keeps a query past its callback; a build with no queryable keeps none.
    fn keeps_a_query(&self) -> bool {
        #[cfg(feature = "queryable")]
        {
            self.plane.with_holds(|holds| holds.keeps_a_query())
        }
        #[cfg(not(feature = "queryable"))]
        {
            false
        }
    }

    /// Whether the caller's thread is in a call of the session's own: a callback, or a body the ABI
    /// runs as one, a call its links make into the program, a turn of its read task, or an owner's
    /// turn of one of its faces.
    fn calls_here(&self) -> bool {
        if self.is_in_program_call() {
            return true;
        }
        #[cfg(feature = "threads")]
        {
            if self.delivers_here() {
                return true;
            }
            if lock(&self.reader).as_ref().is_some_and(ReadTask::runs_here) {
                return true;
            }
            #[cfg(wz_owners)]
            if self.owner_turns_here() {
                return true;
            }
            false
        }
        // A session of one thread has no read task and no owner's turn: only its callbacks.
        #[cfg(not(feature = "threads"))]
        {
            self.delivers_here()
        }
    }

    /// Whether nothing reads the session any more, its runs of read tasks being over, no call of it
    /// is in flight and no start opens its links: read in that order, so no thread that makes a
    /// call is left unread.
    #[cfg(feature = "threads")]
    fn runs_let_go(&self) -> bool {
        // A start that took the session's hold before the close marked it opens the links on its
        // own thread, and the close lets go of none of them under it.
        if self.links_held.load(Ordering::Acquire) == held::STARTING {
            return false;
        }
        #[cfg(wz_owners)]
        if self.pool().holds_session(self.pooled_at()) {
            return false;
        }
        #[cfg(feature = "link-tasks")]
        if !self.path_tasks_ended() {
            return false;
        }
        let read = match lock(&self.reader).as_ref() {
            None => true,
            Some(ReadTask::Own {
                thread,
                #[cfg(feature = "read-team")]
                team,
                ..
            }) => {
                #[cfg(feature = "read-team")]
                let team = team
                    .iter()
                    .flatten()
                    .all(|(thread, _)| thread.is_finished());
                #[cfg(not(feature = "read-team"))]
                let team = true;
                team && thread.is_finished()
            }
            // The program's own thread, which takes the task out as its run returns.
            Some(_) => false,
        };
        read && self.deliveries.at_rest()
    }
}
