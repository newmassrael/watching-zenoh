// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The periodic jobs of a session, as the session's state holds them: a relation of the jobs' rows,
//! each with its period and its next due, which an engine with no task of its own to run them in
//! keeps under the session's lock and runs as the session is stepped.
//!
//! A job is due when the session is stepped after its time, and the wait a step makes is cut short
//! to its time ([`PeriodicJobs::next_due_ms`]). A job runs outside the session's lock, because what
//! it does (publish a beacon, say) takes that lock: [`PeriodicJobs::take_next_due`] moves the due
//! ones out under it one at a time, and [`PeriodicJobs::rearm`] puts each back after its run. The
//! job is its runner's while it runs, so a run clones nothing and a job stopped meanwhile is let go
//! of by its runner once the run is over. Its row stands until then, so a stop made on another
//! thread waits until the row is free ([`PeriodicJobs::holds`]).
//!
//! The job (`J`) and what its row holds beside it (`H`, let go of with the row) are the engine's
//! types. The table keeps its earliest due as each change leaves it, so a reading of the due is a
//! load, and an engine that writes the session's due only where it moved compares that due itself.

use crate::bounded::{BoundedVec, CapacityFull, Static};
use crate::caps::MAX_TICKERS;

/// The id of one periodic job, given by the engine that starts it.
pub type JobId = u64;

/// A due no job holds.
const NEVER: u64 = u64::MAX;

/// Where one job's run stands.
enum Run<J> {
    /// Waiting for its due, the row holding the job.
    Waiting(J),
    /// Its runner holds the job.
    Running,
    /// Stopped while it ran, or ended by its run: its row stands until its runner has let it go.
    Stopped,
}

/// One periodic job's row.
struct Entry<J, H> {
    id: JobId,
    period_ms: u64,
    /// When it is next due; [`NEVER`] while it runs, so it is never run alongside itself.
    due_ms: u64,
    run: Run<J>,
    /// What the row holds beside the job, let go of with the row.
    hold: H,
}

/// A job a full relation refused ([`PeriodicJobs::start`]), handed back with its row's hold, for
/// its taker to let go of with no lock held. Nothing reads them: they are held only to be dropped,
/// the job before its hold, in the order a stopped job's taker lets them go.
pub struct Refused<J, H> {
    _job: Option<J>,
    _hold: H,
}

/// What a stop found ([`PeriodicJobs::stop`]).
#[must_use]
pub enum Stopped<J, H> {
    /// No job of the id is held.
    Not,
    /// The job was waiting for its run: handed out with its row's hold, its row free, for its taker
    /// to let go of with no lock held.
    Taken(J, H),
    /// The job runs now: its row stands until that run has ended and the job has been let go of
    /// ([`PeriodicJobs::holds`]).
    Running,
}

/// The session's periodic jobs, in a table of the build's rows (`MAX_TICKERS`) that lies in the
/// session itself: no start takes memory.
pub struct PeriodicJobs<J, H> {
    entries: BoundedVec<Entry<J, H>, MAX_TICKERS, Static>,
    /// The jobs the table holds at once, at most the build's.
    rows: usize,
    /// The earliest due of the waiting jobs, [`NEVER`] where none waits: written by every change
    /// that moves it, in the walk the change makes.
    earliest_ms: u64,
}

impl<J, H> PeriodicJobs<J, H> {
    /// A table that holds `rows` jobs, at most the build's: no start takes memory.
    pub fn reserved(rows: usize) -> Self {
        Self {
            entries: BoundedVec::new_static(),
            rows: rows.min(MAX_TICKERS),
            earliest_ms: NEVER,
        }
    }

    /// Hold a job `id`, first due `period_ms` after `now_ms`. A period under a millisecond is
    /// raised to one. Refused, holding nothing, when every row of the table holds a job, as an
    /// engine with no periodic jobs refuses one: the job and its hold are handed back for the
    /// taker to let go of with no lock held, as a stopped one is ([`Stopped::Taken`]), since
    /// what the job holds may take the session's lock as it goes.
    pub fn start(
        &mut self,
        id: JobId,
        period_ms: u64,
        tick: J,
        hold: H,
        now_ms: u64,
    ) -> Result<(), Refused<J, H>> {
        // The rows are at most the build's (`Self::reserved`): read so here, a push that passes
        // this has room by the table's own bound as well, and no refusal of it is built.
        if self.entries.len() >= self.rows.min(MAX_TICKERS) {
            return Err(Refused {
                _job: Some(tick),
                _hold: hold,
            });
        }
        let period_ms = period_ms.max(1);
        let due_ms = now_ms.saturating_add(period_ms);
        self.entries
            .push(Entry {
                id,
                period_ms,
                due_ms,
                run: Run::Waiting(tick),
                hold,
            })
            .map_err(|CapacityFull(Entry { run, hold, .. })| Refused {
                _job: match run {
                    Run::Waiting(tick) => Some(tick),
                    Run::Running | Run::Stopped => None,
                },
                _hold: hold,
            })?;
        self.earliest_ms = self.earliest_ms.min(due_ms);
        Ok(())
    }

    /// End job `id`. A job waiting for its run frees its row and is handed out for its taker to
    /// let go of with no lock held, as what it holds may take the session's lock as it goes. A job
    /// that runs now is marked stopped and keeps its row until its runner has let it go
    /// ([`Self::rearm`], [`Self::let_go`]).
    pub fn stop(&mut self, id: JobId) -> Stopped<J, H> {
        // One walk: the row found is the one a waiting job is taken from.
        let Some((at, entry)) = self
            .entries
            .iter_mut()
            .enumerate()
            .find(|(_, entry)| entry.id == id)
        else {
            return Stopped::Not;
        };
        if !matches!(entry.run, Run::Waiting(_)) {
            entry.run = Run::Stopped;
            return Stopped::Running;
        }
        match self.entries.take(at) {
            Some(Entry {
                run: Run::Waiting(tick),
                hold,
                due_ms,
                ..
            }) => {
                if due_ms == self.earliest_ms {
                    self.settle_earliest();
                }
                Stopped::Taken(tick, hold)
            }
            _ => Stopped::Not,
        }
    }

    /// Whether job `id` still holds its row: waiting, running, or stopped and not yet let go of.
    pub fn holds(&self, id: JobId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// Every job waiting for its run, handed out for its taker to let go of where it chooses: what
    /// a job holds may take the session's lock as it goes, so a close lets go of them after letting
    /// go of the lock. A job that runs now stays, marked stopped, its row standing until its runner
    /// has let it go ([`Self::let_go`]): a stop of it waits for that whether or not the session
    /// closed meanwhile, so no stop returns while its job still runs. No job starts after this.
    pub fn take_all(&mut self) -> Self {
        let mut taken = Self::reserved(0);
        while let Some(entry) = self
            .entries
            .take_next_where(&mut 0, |entry| matches!(entry.run, Run::Waiting(_)))
        {
            taken.earliest_ms = taken.earliest_ms.min(entry.due_ms);
            // The table it moves to is as large as this one.
            let _ = taken.entries.push(entry);
        }
        for running in self.entries.iter_mut() {
            running.run = Run::Stopped;
        }
        self.rows = 0;
        self.earliest_ms = NEVER;
        taken
    }

    /// When the earliest job is next due, if any is waiting. A job that is running has no time.
    #[inline]
    pub fn next_due_ms(&self) -> Option<u64> {
        (self.earliest_ms != NEVER).then_some(self.earliest_ms)
    }

    /// The earliest due as [`Self::next_due_ms`] reads it, `u64::MAX` where none waits: what an
    /// engine compares to tell whether the jobs' due moved.
    #[inline]
    pub fn earliest_ms(&self) -> u64 {
        self.earliest_ms
    }

    /// The earliest due read anew off the rows, after a change took the row that held it.
    // One body: the take and the stop that take the earliest row walk the rows here.
    #[inline(never)]
    fn settle_earliest(&mut self) {
        self.earliest_ms = self
            .entries
            .iter()
            .map(|entry| entry.due_ms)
            .min()
            .unwrap_or(NEVER);
    }

    /// The job that has been due the longest at `now_ms`, moved out for its run and its row marked
    /// as running. One at a time and not all that are due: a job that stops another must find it
    /// not yet started.
    pub fn take_next_due(&mut self, now_ms: u64) -> Option<(JobId, J)> {
        let entry = self
            .entries
            .iter_mut()
            .filter(|entry| entry.due_ms <= now_ms && matches!(entry.run, Run::Waiting(_)))
            .min_by_key(|entry| entry.due_ms)?;
        let Run::Waiting(tick) = core::mem::replace(&mut entry.run, Run::Running) else {
            return None;
        };
        entry.due_ms = NEVER;
        let id = entry.id;
        // The earliest waiting row is the one taken: no other is due before it.
        self.settle_earliest();
        Some((id, tick))
    }

    /// Job `id`'s run ended at `now_ms`, its runner handing `tick` back: it is put back, due one
    /// period on, when it `goes_on` and was not stopped. Otherwise it is handed out for its runner
    /// to let go of with no lock held, its row standing, marked stopped, until the runner tells the
    /// job is gone ([`Self::let_go`]): one that answered `false`, and one stopped while it ran. A
    /// row the close took is gone already, and its job is handed out all the same.
    #[must_use]
    pub fn rearm(&mut self, id: JobId, tick: J, goes_on: bool, now_ms: u64) -> Option<J> {
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return Some(tick);
        };
        if goes_on && matches!(entry.run, Run::Running) {
            entry.due_ms = now_ms.saturating_add(entry.period_ms);
            entry.run = Run::Waiting(tick);
            self.earliest_ms = self.earliest_ms.min(entry.due_ms);
            return None;
        }
        entry.run = Run::Stopped;
        Some(tick)
    }

    /// The runner of job `id` has let go of the job [`Self::rearm`] handed it: its row is free, and a
    /// stop waiting for it ([`Self::holds`]) returns. The row's hold is handed out, for the runner
    /// to let go of with no lock held.
    #[must_use]
    pub fn let_go(&mut self, id: JobId) -> H
    where
        H: Default,
    {
        self.entries
            .take_next_where(&mut 0, |entry| {
                entry.id == id && matches!(entry.run, Run::Stopped)
            })
            .map(|entry| entry.hold)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callbacks::PeriodicJob;

    /// A job that goes on, holding a count of what it was made with until it is let go of.
    struct Job {
        _held: Option<alloc::sync::Arc<()>>,
    }

    impl PeriodicJob for Job {
        fn call(&self) -> bool {
            true
        }
    }

    /// What a job's row holds beside it, as a build whose jobs no column owns holds.
    #[derive(Default)]
    struct Hold;

    /// The relation as the engine holds it.
    type Tickers = PeriodicJobs<Job, Hold>;

    /// What a job's row holds beside it: nothing.
    fn unowned() -> Hold {
        Hold
    }

    /// A job that goes on.
    fn job() -> Job {
        Job { _held: None }
    }

    /// A job that goes on and holds a count of `held` until it is let go of.
    fn holding(held: &alloc::sync::Arc<()>) -> Job {
        Job {
            _held: Some(alloc::sync::Arc::clone(held)),
        }
    }

    /// Every job is handed out at once and the table holds none after; what a job holds goes
    /// with the jobs handed out, when their taker lets go of them. Turned red by a close that
    /// leaves a job, and what it holds, in the table of a session that runs none again.
    #[test]
    fn every_job_is_handed_out_and_goes_with_its_taker() {
        let mut tickers = Tickers::reserved(2);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.start(2, 20, job(), unowned(), 0).is_ok());
        let taken = tickers.take_all();
        assert_eq!(tickers.next_due_ms(), None, "the table holds no job");
        assert_eq!(
            alloc::sync::Arc::strong_count(&held),
            2,
            "a job handed out still holds what it holds"
        );
        drop(taken);
        assert_eq!(
            alloc::sync::Arc::strong_count(&held),
            1,
            "letting the jobs go lets it go"
        );
    }

    /// A start past the rows is refused and holds nothing; a row let go of takes a job again.
    #[test]
    fn a_start_past_the_tables_rows_is_refused_and_a_row_let_go_is_taken_again() {
        let mut tickers = Tickers::reserved(2);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 20, job(), unowned(), 0).is_ok());
        assert!(
            tickers.start(3, 5, job(), unowned(), 0).is_err(),
            "both rows hold a job"
        );
        assert_eq!(
            tickers.next_due_ms(),
            Some(10),
            "the refused job holds no row"
        );
        assert!(
            matches!(tickers.stop(1), Stopped::Taken(..)),
            "a waiting job is handed out"
        );
        assert!(
            tickers.start(3, 5, job(), unowned(), 0).is_ok(),
            "the row let go of is taken again"
        );
        assert_eq!(tickers.next_due_ms(), Some(5));
    }

    /// A stop takes the row of its id from among the others and leaves theirs, and a stop of an id
    /// no row holds finds nothing. Turned red by a stop that takes another row than the one its
    /// walk found.
    #[test]
    fn a_stop_takes_its_own_row_from_among_the_others() {
        let mut tickers = Tickers::reserved(3);
        for (id, period_ms) in [(1, 10), (2, 20), (3, 30)] {
            assert!(tickers.start(id, period_ms, job(), unowned(), 0).is_ok());
        }
        assert!(matches!(tickers.stop(2), Stopped::Taken(..)));
        assert!(!tickers.holds(2), "the stopped job's row is free");
        assert!(tickers.holds(1) && tickers.holds(3), "the others stand");
        assert!(matches!(tickers.stop(1), Stopped::Taken(..)));
        assert_eq!(tickers.next_due_ms(), Some(30), "the last job's due stands");
        assert!(matches!(tickers.stop(9), Stopped::Not));
        assert!(tickers.holds(3));
    }

    /// A table asked for more rows than the build holds takes the build's and refuses the start
    /// past them, holding nothing for it. Turned red by a start the full table could not hold that
    /// still answers `true`.
    #[test]
    fn a_start_past_the_builds_rows_is_refused() {
        let mut tickers = Tickers::reserved(MAX_TICKERS + 1);
        for id in 0..MAX_TICKERS as u64 {
            assert!(tickers.start(id, 10, job(), unowned(), 0).is_ok());
        }
        assert!(tickers
            .start(MAX_TICKERS as u64, 5, job(), unowned(), 0)
            .is_err());
        assert_eq!(
            tickers.next_due_ms(),
            Some(10),
            "the refused job holds no row"
        );
    }

    /// A table of no rows refuses every start.
    #[test]
    fn a_table_of_no_rows_refuses_every_start() {
        let mut tickers = Tickers::reserved(0);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_err());
        assert_eq!(tickers.next_due_ms(), None);
    }

    /// A refused job is handed back whole, not let go of in the table: its taker lets it go
    /// once the session's lock is let go of, since what it holds may take that lock. Turned red
    /// by a refusal that drops the job where it is refused.
    #[test]
    fn a_refused_job_is_handed_back_for_its_taker_to_let_go() {
        let held = alloc::sync::Arc::new(());
        for rows in [0, 1] {
            let mut tickers = Tickers::reserved(rows);
            if rows == 1 {
                assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
            }
            let refused = tickers.start(2, 10, holding(&held), unowned(), 0);
            assert!(refused.is_err(), "{rows} rows, every one taken");
            assert_eq!(
                alloc::sync::Arc::strong_count(&held),
                2,
                "the refused job still holds what it holds"
            );
            drop(refused);
            assert_eq!(
                alloc::sync::Arc::strong_count(&held),
                1,
                "its taker let it go"
            );
        }
    }

    /// A due job is moved out for its run, its row holding none and no time meanwhile, and put
    /// back due one period after the run. Turned red by a run that clones the job: the row would
    /// still hold one, and a stop during the run would hand it out.
    #[test]
    fn a_job_is_moved_out_for_its_run_and_put_back_after_it() {
        let mut tickers = Tickers::reserved(1);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.take_next_due(9).is_none(), "not due yet");
        let (id, tick) = tickers.take_next_due(10).expect("due at its period");
        assert_eq!(id, 1);
        assert_eq!(tickers.next_due_ms(), None, "a running job has no time");
        assert!(tickers.take_next_due(100).is_none(), "nor is it run twice");
        assert!(tick.call());
        assert!(
            tickers.rearm(id, tick, true, 15).is_none(),
            "a job that goes on is put back"
        );
        assert_eq!(tickers.next_due_ms(), Some(25), "one period after the run");
        assert_eq!(alloc::sync::Arc::strong_count(&held), 2, "the row holds it");
        assert!(
            matches!(tickers.stop(1), Stopped::Taken(..)),
            "the row held the job again"
        );
        assert_eq!(alloc::sync::Arc::strong_count(&held), 1);
    }

    /// A job stopped while it runs keeps its row until its runner has let it go, which is what a
    /// stop on another thread waits on; the run's end hands the job back and not into the row,
    /// whichever thread stopped it (one inside the run returns at once by the session's join).
    /// Turned red by a stop that frees the row while the run still holds the job, or by a run's end
    /// that puts a stopped job back into its row.
    #[test]
    fn a_job_stopped_while_it_runs_holds_its_row_until_its_runner_lets_it_go() {
        let mut tickers = Tickers::reserved(1);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(10).expect("due");
        assert!(
            matches!(tickers.stop(id), Stopped::Running),
            "its runner holds the job"
        );
        assert!(tickers.holds(id), "its row stands while the run holds it");
        assert!(
            tickers.start(2, 50, job(), unowned(), 10).is_err(),
            "and takes no other job"
        );
        let back = tickers.rearm(id, tick, true, 12);
        assert!(back.is_some(), "a stopped job is handed back to its runner");
        assert!(
            tickers.holds(id),
            "its row stands until the runner lets it go"
        );
        drop(back);
        assert_eq!(
            alloc::sync::Arc::strong_count(&held),
            1,
            "its runner let it go"
        );
        let _ = tickers.let_go(id);
        assert!(!tickers.holds(id), "the row is free once the job is gone");
        assert!(
            tickers.start(2, 50, job(), unowned(), 12).is_ok(),
            "and takes a job again"
        );
        let (id, tick) = tickers.take_next_due(62).expect("due");
        assert!(
            matches!(tickers.stop(id), Stopped::Running),
            "a stop made while it runs again"
        );
        assert!(
            tickers.rearm(id, tick, true, 63).is_some(),
            "is handed back to its runner"
        );
    }

    /// A job that runs as the session closes keeps its row, marked stopped, while the waiting ones
    /// are handed out; its runner gets it back and lets it go, and only then is the row free, which
    /// a stop made meanwhile waits on. Turned red by a close that takes the running job's row, which
    /// let a waiting stop return while the job still ran.
    #[test]
    fn a_job_running_at_the_close_holds_its_row_until_its_runner_lets_it_go() {
        let mut tickers = Tickers::reserved(2);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.start(2, 50, job(), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(10).expect("due");
        let taken = tickers.take_all();
        assert!(taken.holds(2), "the waiting job is handed out");
        assert!(!tickers.holds(2));
        assert!(tickers.holds(id), "the running one keeps its row");
        assert!(
            matches!(tickers.stop(id), Stopped::Running),
            "a stop after the close still finds it running"
        );
        assert!(
            tickers.start(3, 10, job(), unowned(), 10).is_err(),
            "and no job starts after the close"
        );
        let back = tickers.rearm(id, tick, true, 12);
        assert!(back.is_some(), "the close stopped it: handed back");
        assert!(
            tickers.holds(id),
            "its row stands until the runner lets it go"
        );
        drop(back);
        assert_eq!(alloc::sync::Arc::strong_count(&held), 1);
        let _ = tickers.let_go(id);
        assert!(!tickers.holds(id), "let go of, its row is free");
        drop(taken);
    }

    /// A job whose run answers `false` frees its row and is handed back to its runner. Turned red
    /// by a run's end that leaves the row held.
    #[test]
    fn a_job_that_ends_frees_its_row_and_is_handed_back() {
        let mut tickers = Tickers::reserved(1);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(10).expect("due");
        assert!(tickers.rearm(id, tick, false, 11).is_some());
        assert_eq!(tickers.next_due_ms(), None);
        let _ = tickers.let_go(id);
        assert!(
            tickers.start(2, 10, job(), unowned(), 11).is_ok(),
            "the row is free"
        );
    }

    /// The earliest due the table keeps is the earliest a walk of its rows reads after every change:
    /// a start under it lowers it, the take of the earliest job and the stop of a waiting one read
    /// the next, a rearm lowers it to the job put back, and the close leaves none. Turned red by a
    /// change that leaves the kept due where it stood (a take or a stop that does not read the rows
    /// again), whose wait would end at a due no job holds or run past one.
    #[test]
    fn the_earliest_due_follows_every_change() {
        /// That `tickers`' kept due is the one its rows hold, and is `want`.
        fn earliest(tickers: &Tickers, want: Option<u64>, what: &str) {
            let walked = tickers
                .entries
                .iter()
                .map(|entry| entry.due_ms)
                .filter(|due| *due != NEVER)
                .min();
            assert_eq!(
                tickers.next_due_ms(),
                walked,
                "{what}: the kept due is the rows'"
            );
            assert_eq!(tickers.next_due_ms(), want, "{what}");
        }
        let mut tickers = Tickers::reserved(3);
        earliest(&tickers, None, "an empty table");
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 20, job(), unowned(), 0).is_ok());
        earliest(&tickers, Some(10), "two starts");
        let (id, tick) = tickers.take_next_due(10).expect("due at its period");
        earliest(&tickers, Some(20), "the earliest job taken for its run");
        assert!(tickers.rearm(id, tick, true, 15).is_none());
        earliest(&tickers, Some(20), "a rearm past the next due");
        assert!(matches!(tickers.stop(2), Stopped::Taken(..)));
        earliest(&tickers, Some(25), "the stop of the earliest waiting job");
        assert!(tickers.start(3, 5, job(), unowned(), 16).is_ok());
        earliest(&tickers, Some(21), "a start under the earliest");
        assert!(matches!(tickers.stop(1), Stopped::Taken(..)));
        earliest(&tickers, Some(21), "the stop of a job past the earliest");
        let (id, tick) = tickers.take_next_due(21).expect("due");
        earliest(&tickers, None, "the last waiting job taken");
        assert!(tickers.rearm(id, tick, true, 22).is_none());
        earliest(&tickers, Some(27), "a rearm into an empty due");
        drop(tickers.take_all());
        earliest(&tickers, None, "the close");
    }
}
