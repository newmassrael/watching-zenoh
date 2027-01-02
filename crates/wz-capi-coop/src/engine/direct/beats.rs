// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a periodic job of the session sends, behind everything else its links carry.
//!
//! A job's put (a publisher's heartbeat, a member's keep-alive) restates the present: one that finds
//! its link behind is worth nothing beside a newer one, and one that takes a place in the link's store
//! takes it from a value nothing says again. So it goes on a link that owes its stack nothing and
//! passes any other over (`Session::beat_passes`): of the jobs' puts a link keeps one at most. The put
//! answers that it found no room, for a job that counts what it told, and the job owes the link its
//! word (`wz_session_core::periodic_jobs`).
//!
//! The link's room brings the run that pays, and no clock: the face is marked as one a put waits for
//! (`owed::OwedAnswers::ask_puts`), and the reader's look at it has the job whose turn the link is come
//! due (`Session::look_for_beats`). The mark of a link that ended is dropped with what was owed it,
//! and a link that never has room keeps its own alone: the others are told at each period.

use super::super::owed::BEATS;
use super::super::push::PutOn;
use super::super::seat;
use super::*;
use core::sync::atomic::Ordering;
use wz_capi_port::FilteredPut;
use wz_session_core::periodic_jobs::ToLink;

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// Whether a periodic job may owe a link its word.
    #[inline(always)]
    pub(in crate::engine) fn owes_beats(&self) -> bool {
        self.looks_owed.any(BEATS, Ordering::Acquire)
    }

    /// Leave out of `reached`, the faces `put` goes to, each the periodic job that makes it on this
    /// thread passes over: whether any was left out. Under the hold `core` is.
    #[inline(always)]
    pub(in crate::engine) fn beat_passes(
        &self,
        core: &EngineState<L, C, Abi>,
        put: &PutOn<'_>,
        reached: &mut DroppedOn,
    ) -> bool {
        put.restates() && self.goes_by_job(core, reached)
    }

    /// [`Self::beat_goes_to`], by the table of the session's jobs: nothing is left out where no job
    /// started.
    #[inline(always)]
    fn goes_by_job(&self, core: &EngineState<L, C, Abi>, reached: &mut DroppedOn) -> bool {
        self.jobs_stated()
            .is_some_and(|jobs| (jobs.goes_to)(self, core, reached))
    }

    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn beat_goes_to(
        &self,
        core: &EngineState<L, C, Abi>,
        reached: &mut DroppedOn,
    ) -> bool {
        let jobs = &core.engine.tickers;
        let me = seat::this_thread();
        if !jobs.runs_on(me) {
            return false;
        }
        let mut left_out = false;
        reached.narrow(false, |at| {
            let Some(face) = self.direct.get(at) else {
                return true;
            };
            let turn = &face.words.beat_turn;
            let behind = face.site.facts().owes_write();
            let goes = match jobs.to_link(me, at, behind, turn.load(Ordering::Relaxed)) {
                Some(ToLink::Goes(job)) => {
                    turn.store(job, Ordering::Relaxed);
                    true
                }
                None => true,
                Some(ToLink::Owed) => {
                    self.looks_owed.set(BEATS, true);
                    false
                }
                Some(ToLink::NotItsRun) => false,
            };
            left_out |= !goes;
            goes
        });
        left_out
    }

    /// What a test set to run once the links a put that `restates` goes to are given to it, and before its
    /// first leg (`Takes::beat_given`).
    #[cfg(all(test, feature = "std", wz_face_places))]
    pub(in crate::engine) fn beat_is_given(&self, restates: bool) {
        if let Some(run) = restates.then(|| self.takes.beat_given.take()).flatten() {
            run();
        }
    }

    /// The links of `short` did not take the put this thread makes for the job it runs: between the look
    /// that gave them to it and its send, another thread's send took their room or their place. The job
    /// owes each its word, so what it is told is what the links took. Those of `short` it owes none, a
    /// group among them, whose put goes on as any other does. With nothing of the session held.
    #[cfg(not(wz_one_link))]
    #[inline(always)]
    pub(in crate::engine) fn beat_fell_short(&self, short: &DroppedOn) -> DroppedOn {
        match self.jobs_stated() {
            Some(jobs) => (jobs.fell_short)(self, short),
            // A session that started no job owes none of them a word.
            None => *short,
        }
    }

    /// [`Self::beat_fell_short`] of a session that started a job.
    #[cfg(not(wz_one_link))]
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn owe_the_short(&self, short: &DroppedOn) -> DroppedOn {
        let mut left = DroppedOn::none(short.as_of());
        let Some(core) = self.live() else {
            return left;
        };
        let me = seat::this_thread();
        let mut from = 0;
        while let Some(at) = short.next_from(from) {
            from = at.saturating_add(1);
            if core.0.engine.tickers.fell_short(me, at) {
                self.looks_owed.set(BEATS, true);
            } else {
                left.insert(at);
            }
        }
        left
    }

    /// [`Self::beat_fell_short`] of the one face at place `at`, dropped behind another send there.
    #[cfg(any(wz_face_places, all(wz_dial_alone, not(wz_one_link))))]
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn beat_dropped_at(&self, at: usize) {
        let mut short = DroppedOn::none(0);
        short.insert(at);
        let _ = self.beat_fell_short(&short);
    }

    /// [`Self::beat_passes`] of the dial role's one face, asked before anything is taken for `put`.
    #[cfg(any(wz_dial_alone, wz_one_link))]
    pub(in crate::engine) fn beat_passes_dial(&self, put: &PutOn<'_>) -> bool {
        if !put.restates() {
            return false;
        }
        let mut reached = DroppedOn::none(0);
        reached.insert(0);
        self.live()
            .is_some_and(|core| self.goes_by_job(&core.0, &mut reached))
    }

    /// The faces up that `put` goes to where a periodic job's run makes it and passes any over, asked
    /// with nothing of the session held and of its router; none where it goes wherever it reaches.
    #[cfg(feature = "router")]
    pub(in crate::engine) fn beat_faces(&self, put: &PutOn<'_>) -> Option<DroppedOn> {
        if !put.restates() {
            return None;
        }
        let mut faces = self.linked_faces();
        self.live()
            .is_some_and(|core| self.goes_by_job(&core.0, &mut faces))
            .then_some(faces)
    }

    /// What `put`, which came to `made`, is answered: that it found no room, where its job's run
    /// passed a link over, whoever else took it.
    #[inline(always)]
    pub(in crate::engine) fn told_of_a_pass(
        &self,
        put: &PutOn<'_>,
        mut made: FilteredPut,
    ) -> FilteredPut {
        if self.owes_beats() {
            if let Some(jobs) = self.jobs_stated() {
                (jobs.tell)(self, put, &mut made);
            }
        }
        made
    }

    /// [`Self::told_of_a_pass`] where some job is owed a word.
    // Out of line: no put of a session that owes none carries it in its door.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn tell_a_pass(&self, put: &PutOn<'_>, made: &mut FilteredPut) {
        if put.restates() && matches!(made, FilteredPut::Sent(Ok(_))) && self.passed_over_here() {
            *made = FilteredPut::Sent(Err(FanoutError::NoRoom));
        }
    }

    #[cold]
    #[inline(never)]
    fn passed_over_here(&self) -> bool {
        self.live()
            .is_some_and(|core| core.0.engine.tickers.passed_over(seat::this_thread()))
    }

    /// Mark each face a job owes its word, under the hold `core` is, a run just over: whether any is
    /// marked, for the caller to have the reader look once it let go ([`Self::wake_for_beats`]). None
    /// owed, no put and no look asks after one.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn mark_for_beats(&self, core: &EngineState<L, C, Abi>) -> bool {
        let mut any = false;
        for (at, face) in self.direct.slots().enumerate() {
            let Some(face) = face else { continue };
            if core.engine.tickers.owes_link(at) {
                self.answers_owed.ask_puts(&face.words.owes, false);
                any = true;
            }
        }
        if !any {
            self.looks_owed.set(BEATS, false);
        }
        any
    }

    /// Have the reader look at each face marked, nothing of the session held.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn wake_for_beats(&self) {
        for face in self.direct.slots().flatten() {
            if face.words.owes.word().puts_wait() {
                self.look_again(face, false);
            }
        }
    }

    /// What the look at `face`, whose mark the reader took, comes to for the jobs that owe it: the one
    /// whose turn it is comes due where its link owes its stack nothing now, and none owes a link that
    /// went (`Self::look_for_beats`). One that owes still is looked at again once it has room.
    #[inline(always)]
    pub(super) fn look_at_owed_beat(&self, at: usize, face: &DirectFace<L, C, Abi>) {
        if let Some(jobs) = self.jobs_stated() {
            (jobs.look_owed)(self, at, face);
        }
    }

    /// [`Self::look_at_owed_beat`] of a session that started a job.
    #[cold]
    #[inline(never)]
    pub(in crate::engine) fn pay_owed_beat(&self, at: usize, face: &DirectFace<L, C, Abi>) {
        let facts = face.site.facts();
        if !facts.read().established {
            self.look_for_beats(at, None);
        // Asked for room, the link writes what it owes first.
        } else if self.has_room(at) && !facts.owes_write() {
            self.look_for_beats(at, Some(face.words.beat_turn.load(Ordering::Relaxed)));
        } else if facts.owes_write() {
            self.look_again(face, false);
        } else {
            // Another send holds it, whose holder wakes the reader as it lets go (`Self::has_room`).
            self.answers_owed.ask_puts(&face.words.owes, false);
        }
    }

    /// The link at place `at` has room for what the jobs owe it: the one whose turn it is, after the
    /// turn `after`, comes due now. One that went, `None`, is owed nothing. Made by the reader's look,
    /// with nothing of the session held.
    fn look_for_beats(&self, at: usize, after: Option<u32>) {
        let Some(mut core) = self.live() else {
            return;
        };
        match after {
            Some(after) => {
                core.0.engine.tickers.come_due(at, after);
            }
            None => core.0.engine.tickers.forget_link(at),
        }
        #[cfg(feature = "threads")]
        let wakes = self.job_due_in_a_wait(&core.0).is_some();
        self.end_held(core);
        // The seat waits by the dues as they stood.
        #[cfg(feature = "threads")]
        if let Some(waker) = self.reader_wake.as_ref().filter(|_| wakes) {
            waker.wake_by_ref();
        }
    }
}

#[cfg(all(test, target_pointer_width = "64"))]
mod tests {
    use super::super::super::{JobHold, JOB_LINKS};
    use super::*;
    use wz_session_core::periodic_jobs::JobRow;

    /// What a job owes its links lies in the room its row has beside its marks, and whose run it is in the
    /// room of the job moved out, so no row of a session of at most forty-eight links is wider than one of
    /// a job that owes none. Turned red by a set or a word of the run kept beside the job.
    #[test]
    fn what_a_job_owes_widens_no_row() {
        let plain = size_of::<(u64, u64, u64, Option<Tick>, bool, JobHold)>();
        let row = size_of::<JobRow<Tick, JobHold, JOB_LINKS>>();
        assert!(JOB_LINKS > 3 || row <= plain, "{row} past {plain}");
    }
}
