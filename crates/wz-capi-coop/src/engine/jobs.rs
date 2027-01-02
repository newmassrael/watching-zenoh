// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The periodic jobs' half of a session, reached through one table of functions that a job's start
//! states (`Session::start_ticker`, the only place that names the table). A shared body calls a
//! job's work through the table and never by name, so a program that starts no job links none of it:
//! its run, its stop and what a job owes its links. A session that never started one has no table,
//! and so nothing due, nothing to stop and no link owed a word.

use super::*;
use wz_capi_port::TickerId;
#[cfg(wz_beats_wait)]
use {super::push::PutOn, wz_capi_port::FilteredPut};

/// The look a job's owed face is given (`Session::pay_owed_beat`).
#[cfg(wz_beats_wait)]
type LookOwed<L, C, Abi> = fn(&Session<L, C, Abi>, usize, &direct::DirectFace<L, C, Abi>);

/// The faces of a put its job passes over, left out (`Session::beat_goes_to`).
#[cfg(wz_beats_wait)]
type GoesTo<L, C, Abi> = fn(&Session<L, C, Abi>, &EngineState<L, C, Abi>, &mut DroppedOn) -> bool;

/// What the periodic jobs of a session carry out, each of them on the session named.
pub(super) struct JobsFns<L, C, Abi>
where
    L: CoopLinks + 'static,
    C: ClockSource + Clone + 'static,
    Abi: EngineCallbacks,
{
    /// Run the jobs due by a reading of the clock (`Session::run_due_jobs`).
    pub(super) run: fn(&Session<L, C, Abi>, u64),
    /// Stop a job (`Session::stop_job`).
    pub(super) stop: fn(&Session<L, C, Abi>, TickerId),
    /// Leave out of the faces a put reaches those its job passes over (`Session::beat_goes_to`).
    #[cfg(wz_beats_wait)]
    pub(super) goes_to: GoesTo<L, C, Abi>,
    /// Owe the job each link that did not take its put (`Session::owe_the_short`).
    #[cfg(all(wz_beats_wait, not(wz_one_link)))]
    pub(super) fell_short: fn(&Session<L, C, Abi>, &DroppedOn) -> DroppedOn,
    /// Tell a job's put that its run passed a link over (`Session::tell_a_pass`).
    #[cfg(wz_beats_wait)]
    pub(super) tell: fn(&Session<L, C, Abi>, &PutOn<'_>, &mut FilteredPut),
    /// Look at a face a job owes its word (`Session::pay_owed_beat`).
    #[cfg(wz_beats_wait)]
    pub(super) look_owed: LookOwed<L, C, Abi>,
}

impl<L: CoopLinks + 'static, C: ClockSource + Clone + 'static, Abi: EngineCallbacks>
    Session<L, C, Abi>
{
    /// The one table of the periodic jobs. Nothing but [`Self::state_jobs`] names it.
    const JOBS: &'static JobsFns<L, C, Abi> = &JobsFns {
        run: Self::run_due_jobs,
        stop: Self::stop_job,
        #[cfg(wz_beats_wait)]
        goes_to: Self::beat_goes_to,
        #[cfg(all(wz_beats_wait, not(wz_one_link)))]
        fell_short: Self::owe_the_short,
        #[cfg(wz_beats_wait)]
        tell: Self::tell_a_pass,
        #[cfg(wz_beats_wait)]
        look_owed: Self::pay_owed_beat,
    };

    /// State the periodic jobs to this session, as a job's start does before it puts the job in the
    /// table: a thread that finds that job due, or holds its id, reads the table after it.
    pub(super) fn state_jobs(&self) {
        self.jobs_fns.state(Self::JOBS);
    }

    /// The periodic jobs' functions, where this session started one.
    #[inline(always)]
    pub(super) fn jobs_stated(&self) -> Option<&'static JobsFns<L, C, Abi>> {
        self.jobs_fns.get()
    }
}
