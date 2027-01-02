// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The periodic jobs of a session, as the session's state holds them: a relation of the jobs' rows,
//! each with its period and its next due, which an engine with no task of its own to run them in
//! keeps under the session's lock and runs as the session is stepped.
//!
//! A job is due a whole period after its start or its last run ended, never less: the time handed in
//! names the millisecond that has begun, so the period is counted from the end of it
//! ([`deadline_after`]), as zenoh-pico's executor runs a sleeping job once the millisecond of its
//! time has passed (`vendor/zenoh-pico/src/runtime/executor.c` @
//! `if (zp_clock_elapsed_ms_since(&now, &wake_up_time) > 0) {`). It runs when the session is stepped after its time, and the wait a step
//! makes is cut short to its time ([`JobTable::next_due_ms`]). A job runs outside the
//! session's lock, because what it does (publish a beacon, say) takes that lock:
//! [`JobTable::take_next_due`] moves the due ones out under it one at a time, and
//! [`JobTable::rearm`] puts each back after its run. The
//! job is its runner's while it runs, so a run clones nothing and a job stopped meanwhile is let go
//! of by its runner once the run is over. Its row stands until then, so a stop made on another
//! thread waits until the row is free ([`JobTable::holds`]).
//!
//! What a job sends restates the present, so a link that has not written what it holds yet is passed
//! over by it ([`JobTable::to_link`]) and the job owes that link its word: one debt for each link,
//! however often it was passed over, which says what is newest when it is paid. The link's room makes
//! it due ([`JobTable::come_due`]), one job at a time, and the run that pays goes to the links it
//! owes and no other. Jobs of one period fall due together for ever, each put back a period after its
//! run, so with less room than jobs a link given to whoever comes first is found full by the same ones
//! every time: it goes to the jobs in turn, the one after the job that had it last, as round robin
//! does. The jobs a link is owed by are told of none of its loss: the next period forgets it.

use core::cell::Cell;

use crate::bounded::{BoundedVec, CapacityFull, SeqsGrow, Static};
use crate::caps::MAX_TICKERS;
use crate::dues::deadline_after;

/// The id of one periodic job, given by the engine that starts it.
pub type JobId = u64;

/// The due of a job a link it owes has room for: before every due of a period, which is counted from the
/// end of a millisecond ([`deadline_after`]) and so is two or more.
const READY_MS: u64 = 1;

/// How the relation counts the changes of the jobs' dues: what an engine that reads the session's
/// due off such a count reads ([`MoveCount`]), or nothing ([`NoMoves`]).
pub trait DueMoves: Default {
    /// The jobs' dues may change now.
    fn moved(&mut self);
}

/// No count of the changes: the session's due is read at every wait.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoMoves;

impl DueMoves for NoMoves {
    #[inline(always)]
    fn moved(&mut self) {}
}

/// The changes of the jobs' dues since the relation was made, a count that moves at every change
/// and only then reads equal.
#[derive(Debug, Default, Clone, Copy)]
pub struct MoveCount(u32);

impl DueMoves for MoveCount {
    #[inline]
    fn moved(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

/// One periodic job's row, which an engine that lends the table its rows sizes them by
/// ([`JobTable::over`]).
pub struct JobRow<J, H, const N: usize = 0> {
    id: JobId,
    period_ms: u64,
    /// When it is next due; [`u64::MAX`] while it runs, so it is never run alongside itself.
    due_ms: u64,
    job: Held<J, N>,
    /// Stopped while it ran, or ended by its run: its row stands until its runner has let it go.
    stopped: bool,
    /// A link the job owes its word has room for it: it is due at once ([`READY_MS`]).
    ready: bool,
    /// The links the job owes its word. While it runs, a link still in its run's own set
    /// ([`Held::Runs`]) and in this one is none the run goes to.
    owed: Cell<Links<N>>,
    /// What the row holds beside the job, let go of with the row.
    hold: H,
}

/// Links by their places: a bit for each of the `16 * N` a build's session holds, none in a build
/// whose jobs pass no link over.
// Words of two bytes: the first lie in the room a row leaves beside its marks on every target.
#[derive(Clone, Copy)]
struct Links<const N: usize>([u16; N]);

impl<const N: usize> Links<N> {
    const NONE: Self = Self([0; N]);
    const EVERY: Self = Self([u16::MAX; N]);

    fn has(&self, at: usize) -> bool {
        (self.0.get(at / 16)).is_some_and(|word| word & (1 << (at % 16)) != 0)
    }

    fn with(mut self, at: usize, named: bool) -> Self {
        if let Some(word) = self.0.get_mut(at / 16) {
            let bit = 1 << (at % 16);
            *word = if named { *word | bit } else { *word & !bit };
        }
        self
    }

    /// The links of this set that are not of `other`.
    fn less(mut self, other: Self) -> Self {
        for (word, out) in self.0.iter_mut().zip(other.0) {
            *word &= !out;
        }
        self
    }

    fn is_none(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }
}

/// Whether a put of a job's run goes on a link ([`JobTable::to_link`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToLink {
    /// It goes. The link is the job's of this word, which the turn after is counted from.
    Goes(u32),
    /// The link is passed over, and the job owes it its word.
    Owed,
    /// The run pays what the job owes, and it owes this link nothing.
    NotItsRun,
}

/// A row's job, which its runner holds while it runs it.
enum Held<J, const N: usize> {
    /// It waits for its due.
    Waits(J),
    /// A thread runs it.
    Runs {
        /// The thread's word.
        by: usize,
        /// When its period is due, where the run pays what the job owes before it; `u64::MAX` for the
        /// period's own run.
        due_ms: u64,
        /// The links the run has not come to: each is given to it or passed over at its first put
        /// there, and its other puts go as that one did.
        ahead: Cell<Links<N>>,
    },
}

impl<J, const N: usize> Held<J, N> {
    /// The job, where it waits.
    fn waiting(self) -> Option<J> {
        match self {
            Self::Waits(job) => Some(job),
            Self::Runs { .. } => None,
        }
    }

    /// Whether the job waits for its due.
    #[inline(always)]
    fn waits(&self) -> bool {
        matches!(self, Self::Waits(_))
    }
}

impl<J, H, const N: usize> JobRow<J, H, N> {
    /// The links the job owes its word, of a run under way those it passed over.
    fn owes(&self) -> Links<N> {
        match &self.job {
            Held::Waits(_) => self.owed.get(),
            Held::Runs { ahead, .. } => self.owed.get().less(ahead.get()),
        }
    }
}

/// A job a full relation refused ([`JobTable::start`]), handed back with its row's hold, for
/// its taker to let go of with no lock held. Nothing reads them: they are held only to be dropped,
/// the job before its hold, in the order a stopped job's taker lets them go.
pub struct Refused<J, H> {
    _job: Option<J>,
    _hold: H,
}

/// What a stop found ([`JobTable::stop`]).
#[must_use]
pub enum Stopped<J, H> {
    /// No job of the id is held.
    Not,
    /// The job was waiting for its run: handed out with its row's hold, its row free, for its taker
    /// to let go of with no lock held.
    Taken(J, H),
    /// The job runs now: its row stands until that run has ended and the job has been let go of
    /// ([`JobTable::holds`]).
    Running,
}

/// The session's periodic jobs, in a table of the build's rows (`MAX_TICKERS`) that lies in the
/// session itself, or beside what else it lends its tables by the policy `P`: no start takes
/// memory.
pub struct JobTable<J, H, M: DueMoves = NoMoves, P: SeqsGrow = Static, const N: usize = 0> {
    entries: BoundedVec<JobRow<J, H, N>, MAX_TICKERS, P>,
    /// The jobs the table holds at once, at most the build's.
    rows: u32,
    /// Where the next id is looked for ([`Self::next_id`]).
    next: u32,
    /// The changes of the jobs' dues, as the engine counts them.
    moves: M,
}

impl<J, H, P: SeqsGrow, const N: usize> JobTable<J, H, MoveCount, P, N> {
    /// The count of the changes of the jobs' dues: what the session's due is read off.
    #[inline]
    pub fn moves(&self) -> u32 {
        self.moves.0
    }
}

impl<J, H, M: DueMoves, P: SeqsGrow, const N: usize> JobTable<J, H, M, P, N> {
    /// A table over `entries`, rows that hold no job, that holds `rows` jobs, at most the
    /// build's: no start takes memory. The rows are written as jobs start and not here.
    pub fn over(entries: BoundedVec<JobRow<J, H, N>, MAX_TICKERS, P>, rows: usize) -> Self {
        Self {
            entries,
            // Past what the word holds the build's bound is the lower one anyway.
            rows: u32::try_from(rows.min(MAX_TICKERS)).unwrap_or(u32::MAX),
            next: 1,
            moves: M::default(),
        }
    }

    /// An id for a job to start under ([`Self::start`]): one no row holds, counted up from the
    /// table's last, so a count that went round gives no living job's id.
    pub fn next_id(&mut self) -> JobId {
        loop {
            let id = JobId::from(self.next);
            self.next = self.next.wrapping_add(1);
            if !self.holds(id) {
                return id;
            }
        }
    }

    /// Hold a job `id`, first due `period_ms` after the millisecond `now_ms` ends (`deadline_after`). A
    /// period under a millisecond is raised to one. Refused, holding nothing, when every row of the table holds a job, as an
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
        // The rows are at most the build's (`Self::over`): read so here, a push that passes
        // this has room by the table's own bound as well, and no refusal of it is built.
        if self.entries.len() >= (self.rows as usize).min(MAX_TICKERS) {
            return Err(Refused {
                _job: Some(tick),
                _hold: hold,
            });
        }
        self.moves.moved();
        let period_ms = period_ms.max(1);
        self.entries
            .push(JobRow {
                id,
                period_ms,
                due_ms: deadline_after(now_ms, period_ms),
                job: Held::Waits(tick),
                stopped: false,
                ready: false,
                owed: Cell::new(Links::NONE),
                hold,
            })
            .map_err(|CapacityFull(JobRow { job, hold, .. })| Refused {
                _job: job.waiting(),
                _hold: hold,
            })
    }

    /// End job `id`. A job waiting for its run frees its row and is handed out for its taker to
    /// let go of with no lock held, as what it holds may take the session's lock as it goes. A job
    /// that runs now is marked stopped and keeps its row until its runner has let it go
    /// ([`Self::rearm`], [`Self::let_go`]).
    pub fn stop(&mut self, id: JobId) -> Stopped<J, H> {
        self.moves.moved();
        // One walk: the row found is the one a waiting job is taken from.
        let Some((at, entry)) = self
            .entries
            .iter_mut()
            .enumerate()
            .find(|(_, entry)| entry.id == id)
        else {
            return Stopped::Not;
        };
        if !entry.job.waits() {
            entry.stopped = true;
            return Stopped::Running;
        }
        match self.entries.take(at) {
            Some(JobRow {
                job: Held::Waits(tick),
                hold,
                ..
            }) => Stopped::Taken(tick, hold),
            _ => Stopped::Not,
        }
    }

    /// Whether job `id` still holds its row: waiting, running, or stopped and not yet let go of.
    pub fn holds(&self, id: JobId) -> bool {
        self.entries.iter().any(|entry| entry.id == id)
    }

    /// Close the table with its session: its count of rows goes to none, the one mark of the close
    /// (`is_closed`), so no job starts, comes due or is put back after its run from here
    /// on, and no row is written. A job waiting for its run is taken from its row by the close's
    /// walk one at a time ([`Self::take_closed`]), or by a stop made meanwhile; a job that runs now
    /// keeps its row until its runner has let it go ([`Self::let_go`]), so a stop of it waits for
    /// that whether or not the session closed, and returns only once the job no longer runs.
    pub fn close(&mut self) {
        self.moves.moved();
        self.rows = 0;
    }

    /// Whether the table is closed ([`Self::close`]): it admits no row. A table reserved with
    /// none reads so too, and answers as a closed one, as it never holds a job to answer for.
    // One mark for the table rather than one in each row: the close writes a word, where a mark of
    // every row was a store into each, laid out row by row.
    #[inline(always)]
    fn is_closed(&self) -> bool {
        self.rows == 0
    }

    /// The next job of a closed table ([`Self::close`]) that waits for no run, with its row's
    /// hold, its row freed: taken under the session's lock, one at a time, for its taker to let
    /// go of with no lock held, as what it holds may take the session's lock as it goes. `None`
    /// once every row left is a running job's.
    pub fn take_closed(&mut self) -> Option<(J, H)> {
        let JobRow { job, hold, .. } = self
            .entries
            .take_next_where(&mut 0, |entry| entry.job.waits())?;
        Some((job.waiting()?, hold))
    }

    /// When the earliest job is next due, if any is waiting. A job that is running has no time.
    // One body: each wait that weighs the jobs' due inlined the scan of the rows. A running job's
    // due is `u64::MAX`, which no minimum takes, so the scan is one pass of the dues from that
    // word and only its answer tells it from a due.
    #[inline(never)]
    pub fn next_due_ms(&self) -> Option<u64> {
        self.earliest(|_| true)
    }

    /// When the earliest job due after `handed_ms` is next due, if any is waiting: those due by it
    /// were handed to another thread to run, and bound no wait of the thread that handed them on.
    /// An engine that hands jobs on, or takes them back, says so (`Self::dues_read_anew`).
    #[inline(never)]
    pub fn next_due_after(&self, handed_ms: u64) -> Option<u64> {
        self.earliest(|due_ms| due_ms > handed_ms)
    }

    /// The earliest due of the waiting jobs whose due `counts`.
    #[inline(always)]
    fn earliest(&self, counts: impl Fn(u64) -> bool) -> Option<u64> {
        if self.is_closed() {
            return None;
        }
        let earliest = self
            .entries
            .iter()
            .map(Self::due_of)
            .filter(|&due_ms| counts(due_ms))
            .fold(u64::MAX, u64::min);
        (earliest != u64::MAX).then_some(earliest)
    }

    /// When the job of `row` is due: its period's due, or at once where a link it owes has room.
    /// `u64::MAX` of one that runs.
    #[inline(always)]
    fn due_of(row: &JobRow<J, H, N>) -> u64 {
        if N != 0 && row.ready && row.due_ms != u64::MAX {
            READY_MS
        } else {
            row.due_ms
        }
    }

    /// What the jobs' dues are read by moved, and no job did: jobs were handed to another thread
    /// to run, or taken back ([`Self::next_due_after`]).
    pub fn dues_read_anew(&mut self) {
        self.moves.moved();
    }

    /// The job whose period has been due the longest at `now_ms`, else one a link it owes has room for
    /// ([`Self::next_due_ms`]), moved out of its row for its run on the thread of the word `runner`: a
    /// link that has room again and again holds no period back. One at a time and not all that are due: a
    /// job that stops another must find it not yet started.
    pub fn take_next_due(&mut self, now_ms: u64, runner: usize) -> Option<(JobId, J)> {
        let mut due_ms = self.next_due_ms().filter(|due_ms| *due_ms <= now_ms)?;
        if N != 0 && due_ms == READY_MS {
            let of_period = self.entries.iter().map(|entry| entry.due_ms).min();
            due_ms = of_period.filter(|of| *of <= now_ms).unwrap_or(due_ms);
        }
        let is_it =
            |entry: &JobRow<J, H, N>| entry.due_ms == due_ms || Self::due_of(entry) == due_ms;
        let at = self.entries.iter().position(is_it)?;
        let entry = self.entries.get_mut(at)?;
        // Due by its period, it goes to every link, whatever it owes; else to those it owes alone.
        let pays = entry.due_ms > now_ms;
        let not_its = if pays {
            Links::EVERY.less(entry.owed.get())
        } else {
            Links::NONE
        };
        let run = Held::Runs {
            by: runner,
            due_ms: if pays { entry.due_ms } else { u64::MAX },
            ahead: Cell::new(Links::EVERY),
        };
        let tick = core::mem::replace(&mut entry.job, run).waiting()?;
        entry.owed.set(not_its);
        entry.ready = false;
        entry.due_ms = u64::MAX;
        let id = entry.id;
        self.moves.moved();
        Some((id, tick))
    }

    /// Job `id`'s run ended at `now_ms`, its runner handing `tick` back: it is put back, due one
    /// period on, when it `goes_on` and was not stopped. Otherwise it is handed out for its runner
    /// to let go of with no lock held, its row standing, marked stopped, until the runner tells the
    /// job is gone ([`Self::let_go`]): one that answered `false`, and one stopped while it ran. A
    /// row the close took is gone already, and its job is handed out all the same.
    #[must_use]
    pub fn rearm(&mut self, id: JobId, tick: J, goes_on: bool, now_ms: u64) -> Option<J> {
        self.moves.moved();
        let closed = self.is_closed();
        let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) else {
            return Some(tick);
        };
        if !goes_on || entry.stopped || closed {
            entry.stopped = true;
            return Some(tick);
        }
        entry.owed.set(entry.owes());
        let kept_ms = match entry.job {
            Held::Runs { due_ms, .. } => due_ms,
            Held::Waits(_) => u64::MAX,
        };
        entry.due_ms = if kept_ms == u64::MAX {
            deadline_after(now_ms, entry.period_ms)
        } else {
            kept_ms
        };
        entry.job = Held::Waits(tick);
        None
    }

    /// The row whose job the thread of the word `runner` runs.
    fn run_by(&self, runner: usize) -> Option<&JobRow<J, H, N>> {
        (self.entries.iter())
            .find(|entry| matches!(entry.job, Held::Runs { by, .. } if by == runner))
    }

    /// Whether the thread of the word `runner` runs a job of the table.
    pub fn runs_on(&self, runner: usize) -> bool {
        self.run_by(runner).is_some()
    }

    /// Whose turn the link at place `at` is, whose last was the job of the word `after`: the next
    /// after it of those that owe the link their word and of `beside`.
    fn turn_of(&self, at: usize, after: u32, beside: Option<JobId>) -> Option<JobId> {
        (self.entries.iter())
            .filter(|entry| entry.owes().has(at))
            .map(|entry| entry.id)
            .chain(beside)
            .min_by_key(|id| (*id as u32).wrapping_sub(after).wrapping_sub(1))
    }

    /// Whether what the thread of the word `runner` puts for the job it runs goes on the link at place
    /// `at`, which holds something still to write where `behind` and whose last turn was the job's of
    /// the word `after`. A run's puts on one link all go as its first did. `None` on a thread that runs
    /// no job.
    pub fn to_link(&self, runner: usize, at: usize, behind: bool, after: u32) -> Option<ToLink> {
        let row = self.run_by(runner)?;
        let Held::Runs { ahead, .. } = &row.job else {
            return None;
        };
        let owed = row.owed.get();
        if ahead.get().has(at) {
            if owed.has(at) {
                return Some(ToLink::NotItsRun);
            }
            ahead.set(ahead.get().with(at, false));
            if behind || self.turn_of(at, after, Some(row.id)) != Some(row.id) {
                row.owed.set(owed.with(at, true));
                return Some(ToLink::Owed);
            }
        } else if owed.has(at) {
            return Some(ToLink::Owed);
        }
        Some(ToLink::Goes(row.id as u32))
    }

    /// The put the thread of the word `runner` makes for the job it runs did not go on the link at place
    /// `at`, though it was given it: another send took the room first. The job owes the link its word as
    /// if it was passed over, and whether it does: not one its run was never given ([`Self::to_link`]), as
    /// no group is, nor one past those a job keeps.
    pub fn fell_short(&self, runner: usize, at: usize) -> bool {
        let Some(row) = self.run_by(runner) else {
            return false;
        };
        let Held::Runs { ahead, .. } = &row.job else {
            return false;
        };
        if ahead.get().has(at) {
            return false;
        }
        let owed = row.owed.get().with(at, true);
        row.owed.set(owed);
        owed.has(at)
    }

    /// Whether the run under way on the thread of the word `runner` passed a link over, or fell short
    /// on one.
    pub fn passed_over(&self, runner: usize) -> bool {
        (self.run_by(runner)).is_some_and(|entry| !entry.owes().is_none())
    }

    /// Whether any job owes the link at place `at` its word.
    pub fn owes_link(&self, at: usize) -> bool {
        self.entries.iter().any(|entry| entry.owes().has(at))
    }

    /// The link at place `at`, whose last turn was the job's of the word `after`, has room: the job whose
    /// turn it is of those that owe it is due now, or as its run ends. Whether any was.
    pub fn come_due(&mut self, at: usize, after: u32) -> bool {
        let turn = self.turn_of(at, after, None);
        let Some(entry) = (self.entries.iter_mut()).find(|entry| Some(entry.id) == turn) else {
            return false;
        };
        entry.ready = true;
        self.moves.moved();
        true
    }

    /// The link at place `at` ended: no job owes it anything.
    pub fn forget_link(&self, at: usize) {
        for entry in self.entries.iter().filter(|entry| entry.owes().has(at)) {
            entry.owed.set(entry.owed.get().with(at, false));
        }
    }

    /// The runner of job `id` has let go of the job [`Self::rearm`] handed it: its row is free, and a
    /// stop waiting for it ([`Self::holds`]) returns. The row's hold is handed out, for the runner
    /// to let go of with no lock held.
    #[must_use]
    pub fn let_go(&mut self, id: JobId) -> H
    where
        H: Default,
    {
        self.moves.moved();
        self.entries
            .take_next_where(&mut 0, |entry| entry.id == id && entry.stopped)
            .map(|entry| entry.hold)
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::callbacks::PeriodicJob;
    use alloc::vec::Vec;

    /// The word of the thread that runs the jobs of a test.
    const ME: usize = 7;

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

    /// The relation as an engine that reads the session's due off its count holds it.
    type Tickers = JobTable<Job, Hold, MoveCount>;

    /// A relation that holds `rows` jobs, in rows of its own.
    fn jobs_of(rows: usize) -> Tickers {
        JobTable::over(BoundedVec::new_static(), rows)
    }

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

    /// The jobs handed on by a reading are left out of the due read past it, a job due later is not,
    /// and the count of the dues' changes says when the reading moved. CONTROL: the earliest due of
    /// all the jobs is the first one's. Turned red by a due that counts a job due at the reading
    /// itself, or by a reading that moves with no count.
    #[test]
    fn a_due_read_past_a_reading_leaves_out_the_jobs_due_by_it() {
        let mut tickers = jobs_of(2);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 30, job(), unowned(), 0).is_ok());
        let first = tickers.next_due_ms().expect("two jobs wait");
        let later = tickers.next_due_after(first).expect("one is due later");
        assert!(later > first, "CONTROL: the first is due before");
        assert_eq!(tickers.next_due_after(first - 1), Some(first));
        assert_eq!(tickers.next_due_after(later), None);
        let before = tickers.moves();
        tickers.dues_read_anew();
        assert_ne!(tickers.moves(), before, "the due is read anew");
    }

    /// A closed table is due no job, and hands out each waiting job once, one at a time, then
    /// none; what a job holds goes with it when its taker lets go of it. Turned red by a close that
    /// leaves a job, and what it holds, in the table of a session that runs none again, or that
    /// hands one out twice.
    #[test]
    fn a_closed_tables_jobs_are_handed_out_one_at_a_time_and_go_with_their_taker() {
        let mut tickers = jobs_of(2);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.start(2, 20, job(), unowned(), 0).is_ok());
        tickers.close();
        assert_eq!(
            tickers.next_due_ms(),
            None,
            "the closed table is due no job"
        );
        assert!(
            tickers.take_next_due(u64::MAX - 1, ME).is_none(),
            "and starts none"
        );
        let first = tickers.take_closed().expect("a waiting job");
        let second = tickers.take_closed().expect("the other waiting job");
        assert!(tickers.take_closed().is_none(), "each is handed out once");
        assert!(
            !tickers.holds(1) && !tickers.holds(2),
            "their rows are free"
        );
        assert_eq!(
            alloc::sync::Arc::strong_count(&held),
            2,
            "a job handed out still holds what it holds"
        );
        drop((first, second));
        assert_eq!(
            alloc::sync::Arc::strong_count(&held),
            1,
            "letting the jobs go lets it go"
        );
    }

    /// A stop made after the close takes the waiting job it names, and the close's walk does not
    /// find it again. Turned red by a close that leaves a closed job's row to a stop as running.
    #[test]
    fn a_stop_after_the_close_takes_its_waiting_job_from_the_walk() {
        let mut tickers = jobs_of(2);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        tickers.close();
        assert!(
            matches!(tickers.stop(1), Stopped::Taken(..)),
            "the stop takes it"
        );
        assert!(tickers.take_closed().is_none(), "the walk finds no job");
    }

    /// A count of ids that went round skips an id a row still holds. Turned red by an id handed out
    /// without looking at the rows.
    #[test]
    fn an_id_a_row_holds_is_not_given_again_after_the_count_goes_round() {
        let mut tickers = jobs_of(2);
        let first = tickers.next_id();
        assert!(tickers.start(first, 10, job(), unowned(), 0).is_ok());
        tickers.next = u32::MAX;
        assert_eq!(tickers.next_id(), JobId::from(u32::MAX));
        assert_eq!(tickers.next_id(), 0);
        assert_ne!(
            tickers.next_id(),
            first,
            "the first job's row still holds it"
        );
    }

    /// A start past the rows is refused and holds nothing; a row let go of takes a job again.
    #[test]
    fn a_start_past_the_tables_rows_is_refused_and_a_row_let_go_is_taken_again() {
        let mut tickers = jobs_of(2);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 20, job(), unowned(), 0).is_ok());
        assert!(
            tickers.start(3, 5, job(), unowned(), 0).is_err(),
            "both rows hold a job"
        );
        assert_eq!(
            tickers.next_due_ms(),
            Some(11),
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
        assert_eq!(tickers.next_due_ms(), Some(6));
    }

    /// A stop takes the row of its id from among the others and leaves theirs, and a stop of an id
    /// no row holds finds nothing. Turned red by a stop that takes another row than the one its
    /// walk found.
    #[test]
    fn a_stop_takes_its_own_row_from_among_the_others() {
        let mut tickers = jobs_of(3);
        for (id, period_ms) in [(1, 10), (2, 20), (3, 30)] {
            assert!(tickers.start(id, period_ms, job(), unowned(), 0).is_ok());
        }
        assert!(matches!(tickers.stop(2), Stopped::Taken(..)));
        assert!(!tickers.holds(2), "the stopped job's row is free");
        assert!(tickers.holds(1) && tickers.holds(3), "the others stand");
        assert!(matches!(tickers.stop(1), Stopped::Taken(..)));
        assert_eq!(tickers.next_due_ms(), Some(31), "the last job's due stands");
        assert!(matches!(tickers.stop(9), Stopped::Not));
        assert!(tickers.holds(3));
    }

    /// A table asked for more rows than the build holds takes the build's and refuses the start
    /// past them, holding nothing for it. Turned red by a start the full table could not hold that
    /// still answers `true`.
    #[test]
    fn a_start_past_the_builds_rows_is_refused() {
        let mut tickers = jobs_of(MAX_TICKERS + 1);
        for id in 0..MAX_TICKERS as u64 {
            assert!(tickers.start(id, 10, job(), unowned(), 0).is_ok());
        }
        assert!(tickers
            .start(MAX_TICKERS as u64, 5, job(), unowned(), 0)
            .is_err());
        assert_eq!(
            tickers.next_due_ms(),
            Some(11),
            "the refused job holds no row"
        );
    }

    /// The earliest due passes over a running job, and a table whose jobs all run, or that holds
    /// none, has no due. The CONTROL is the two jobs waiting. Turned red by a scan that takes a
    /// running job's `u64::MAX` as a due.
    #[test]
    fn the_earliest_due_passes_over_a_running_job() {
        let mut tickers = jobs_of(2);
        assert_eq!(tickers.next_due_ms(), None, "no job");
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 30, job(), unowned(), 0).is_ok());
        assert_eq!(tickers.next_due_ms(), Some(11), "CONTROL: both wait");
        let first = tickers.take_next_due(11, ME).expect("the first is due");
        assert_eq!(first.0, 1);
        assert_eq!(
            tickers.next_due_ms(),
            Some(31),
            "the running one has no time"
        );
        let second = tickers.take_next_due(31, ME).expect("the second is due");
        assert_eq!(second.0, 2);
        assert_eq!(tickers.next_due_ms(), None, "every job runs");
        assert!(tickers.rearm(1, first.1, true, 40).is_none());
        assert_eq!(tickers.next_due_ms(), Some(51), "put back a period on");
        assert!(tickers.rearm(2, second.1, true, 40).is_none());
    }

    /// Of two jobs due at once the one due the longest is moved out first, wherever its row lies,
    /// and the other after it. Turned red by a take of the first row due.
    #[test]
    fn the_job_due_the_longest_is_moved_out_first() {
        let mut tickers = jobs_of(2);
        assert!(tickers.start(1, 30, job(), unowned(), 0).is_ok());
        assert!(tickers.start(2, 10, job(), unowned(), 0).is_ok());
        let order = [40, 40, 40].map(|now_ms| tickers.take_next_due(now_ms, ME).map(|(id, _)| id));
        assert_eq!(order, [Some(2), Some(1), None]);
    }

    /// A table of no rows refuses every start.
    #[test]
    fn a_table_of_no_rows_refuses_every_start() {
        let mut tickers = jobs_of(0);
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
            let mut tickers = jobs_of(rows);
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

    /// A job is due once its period has passed from the end of the millisecond the reading named, at
    /// its start and after each run, whatever its period: at no reading before it. Turned red by a
    /// due counted from the reading itself, whose job comes up to a millisecond early.
    #[test]
    fn a_job_is_due_a_whole_period_after_the_reading_it_is_counted_from() {
        let mut tickers = jobs_of(1);
        assert!(tickers.start(1, 0, job(), unowned(), 7).is_ok());
        assert_eq!(tickers.next_due_ms(), Some(9), "a period of none is one");
        assert!(
            tickers.take_next_due(8, ME).is_none(),
            "its period has not passed"
        );
        let (id, tick) = tickers.take_next_due(9, ME).expect("due");
        assert!(tickers.rearm(id, tick, true, 20).is_none());
        assert!(tickers.take_next_due(21, ME).is_none(), "nor has the next");
        assert!(tickers.take_next_due(22, ME).is_some());
    }

    /// A job never runs before its whole period has passed, wherever in a millisecond it started and
    /// wherever its run ended, and is due within two milliseconds of it: every microsecond of one
    /// millisecond, the reading truncated to the millisecond as the engine's clock hands it.
    /// Turned red by a due counted from the reading itself (`deadline_after`), early at every place in
    /// the millisecond but its first.
    #[test]
    fn no_place_in_a_millisecond_shortens_a_jobs_period() {
        for period_ms in [1u64, 4_000] {
            for place_us in 0..1_000u64 {
                let started_us = 5_000 + place_us;
                let mut tickers = jobs_of(1);
                assert!(tickers
                    .start(1, period_ms, job(), unowned(), started_us / 1_000)
                    .is_ok());
                let mut counted_us = started_us;
                for run in 0..3 {
                    let whole_us = counted_us + period_ms * 1_000;
                    let due_us = tickers.next_due_ms().expect("a job waits") * 1_000;
                    assert!(
                        (whole_us..whole_us + 2_000).contains(&due_us),
                        "run {run} at place {place_us} of period {period_ms}: {due_us} us"
                    );
                    assert!(
                        tickers.take_next_due((whole_us - 1) / 1_000, ME).is_none(),
                        "run {run} at place {place_us}: a microsecond short of the period"
                    );
                    let (id, tick) = tickers.take_next_due(due_us / 1_000, ME).expect("due");
                    // The run ends at another place of its millisecond than it began.
                    counted_us = due_us + (place_us * 7 + 1) % 1_000;
                    assert!(tickers.rearm(id, tick, true, counted_us / 1_000).is_none());
                }
            }
        }
    }

    /// A due job is moved out for its run, its row holding none and no time meanwhile, and put
    /// back due one period after the run. Turned red by a run that clones the job: the row would
    /// still hold one, and a stop during the run would hand it out.
    #[test]
    fn a_job_is_moved_out_for_its_run_and_put_back_after_it() {
        let mut tickers = jobs_of(1);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.take_next_due(10, ME).is_none(), "not due yet");
        let (id, tick) = tickers.take_next_due(11, ME).expect("due at its period");
        assert_eq!(id, 1);
        assert_eq!(tickers.next_due_ms(), None, "a running job has no time");
        assert!(
            tickers.take_next_due(100, ME).is_none(),
            "nor is it run twice"
        );
        assert!(tick.call());
        assert!(
            tickers.rearm(id, tick, true, 15).is_none(),
            "a job that goes on is put back"
        );
        assert_eq!(tickers.next_due_ms(), Some(26), "one period after the run");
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
        let mut tickers = jobs_of(1);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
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
        let (id, tick) = tickers.take_next_due(63, ME).expect("due");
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
        let mut tickers = jobs_of(2);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.start(2, 50, job(), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
        tickers.close();
        let taken = tickers
            .take_closed()
            .expect("the waiting job is handed out");
        assert!(tickers.take_closed().is_none(), "the running one is not");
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

    /// A job that runs as the session closes, and that no stop named, is handed back to its runner
    /// when its run ends wanting to go on, its row standing until the runner lets it go, and the
    /// closed table is due nothing meanwhile. Turned red by a run's end that puts the job back
    /// into a closed table's row (`rearm` reading no close), or by a due read past the close.
    #[test]
    fn a_job_running_at_the_close_is_not_put_back_when_its_run_ends() {
        let mut tickers = jobs_of(2);
        let held = alloc::sync::Arc::new(());
        assert!(tickers.start(1, 10, holding(&held), unowned(), 0).is_ok());
        assert!(tickers.start(2, 50, job(), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
        tickers.close();
        assert_eq!(
            tickers.next_due_ms(),
            None,
            "the closed table is due no job"
        );
        assert!(
            tickers.take_next_due(u64::MAX - 1, ME).is_none(),
            "and starts none"
        );
        let back = tickers.rearm(id, tick, true, 12);
        assert!(back.is_some(), "the run's end hands the job back");
        assert_eq!(tickers.next_due_ms(), None, "and puts nothing back");
        assert!(
            tickers.holds(id),
            "its row stands until the runner lets it go"
        );
        drop(back);
        assert_eq!(alloc::sync::Arc::strong_count(&held), 1);
        let _ = tickers.let_go(id);
        assert!(!tickers.holds(id), "let go of, its row is free");
        assert!(
            tickers.take_closed().is_some(),
            "the waiting job is handed out"
        );
        assert!(tickers.take_closed().is_none());
    }

    /// A job whose run answers `false` frees its row and is handed back to its runner. Turned red
    /// by a run's end that leaves the row held.
    #[test]
    fn a_job_that_ends_frees_its_row_and_is_handed_back() {
        let mut tickers = jobs_of(1);
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
        assert!(tickers.rearm(id, tick, false, 11).is_some());
        assert_eq!(tickers.next_due_ms(), None);
        let _ = tickers.let_go(id);
        assert!(
            tickers.start(2, 10, job(), unowned(), 11).is_ok(),
            "the row is free"
        );
    }

    /// Every change of the jobs' dues moves the table's count, and a reading moves it not, so the
    /// session's due read off the count is read anew after each change and only then: a start, a
    /// job taken for its run, its rearm, a stop and the close each move it.
    /// Turned red by a change that leaves the count as it stood (`DueMoves::moved` left out of it),
    /// whose next due a hold would leave unread in the session's word.
    #[test]
    fn every_change_of_the_jobs_dues_moves_the_count() {
        /// That `tickers`' count moved past `seen`, which it is then.
        fn moved(tickers: &Tickers, seen: &mut u32, what: &str) {
            assert_ne!(tickers.moves(), *seen, "{what} left the count");
            *seen = tickers.moves();
        }
        let mut tickers = jobs_of(2);
        let mut seen = tickers.moves();
        assert!(tickers.start(1, 10, job(), unowned(), 0).is_ok());
        moved(&tickers, &mut seen, "a start");
        assert_eq!(tickers.next_due_ms(), Some(11));
        assert_eq!(tickers.moves(), seen, "a reading moved the count");
        let (id, tick) = tickers.take_next_due(11, ME).expect("due at its period");
        moved(&tickers, &mut seen, "a job taken for its run");
        assert!(tickers.rearm(id, tick, true, 10).is_none());
        moved(&tickers, &mut seen, "a rearm");
        assert!(matches!(tickers.stop(1), Stopped::Taken(..)));
        moved(&tickers, &mut seen, "a stop");
        tickers.close();
        moved(&tickers, &mut seen, "the close");
    }

    /// The relation of a session that holds at most sixteen links.
    type Owing = JobTable<Job, Hold, MoveCount, Static, 1>;

    /// `count` jobs of ids 1 on, of one period of ten milliseconds, each first due at 11.
    fn beats(count: u64) -> Owing {
        let mut tickers: Owing = JobTable::over(BoundedVec::new_static(), count as usize);
        for id in 1..=count {
            assert!(tickers.start(id, 10, job(), unowned(), 0).is_ok());
        }
        tickers
    }

    /// A link as a job's put finds it: whether it holds a put still to write, and whose turn it had.
    #[derive(Default)]
    struct Line {
        behind: bool,
        turn: u32,
        told: Vec<u64>,
    }

    /// Run the job due at `now_ms`, which puts once on each of `links`: its id and what it came to on
    /// each. `None` where none is due.
    fn run_one(tickers: &mut Owing, links: &mut [Line], now_ms: u64) -> Option<(u64, Vec<ToLink>)> {
        let (id, tick) = tickers.take_next_due(now_ms, ME)?;
        let mut went = Vec::new();
        for (at, link) in links.iter_mut().enumerate() {
            let to = tickers
                .to_link(ME, at, link.behind, link.turn)
                .expect("a run");
            if let ToLink::Goes(job) = to {
                (link.behind, link.turn) = (true, job);
                link.told.push(id);
            }
            went.push(to);
        }
        assert!(tickers.rearm(id, tick, true, now_ms).is_none());
        Some((id, went))
    }

    /// The link at place `at` wrote what it held: whether a job was owed it.
    fn drain(tickers: &mut Owing, links: &mut [Line], at: usize) -> bool {
        links[at].behind = false;
        tickers.come_due(at, links[at].turn)
    }

    /// Jobs of one period with room for one put at a time are each told in the period: a link's room
    /// brings the next, and none of them twice. With room once a period they have it in turn, so each
    /// is told within as many periods as there are jobs. Turned red by a debt that no room makes due,
    /// or by a link given to whichever job's row is first.
    #[test]
    fn a_link_with_less_room_than_jobs_goes_to_each_in_turn() {
        let mut tickers = beats(4);
        let mut links = [Line::default()];
        while run_one(&mut tickers, &mut links, 11).is_some() {}
        assert_eq!(links[0].told, [1], "it held one still to write");
        assert_eq!(tickers.next_due_ms(), Some(22), "no clock asks again");
        for now_ms in 12..15 {
            assert!(drain(&mut tickers, &mut links, 0));
            assert_eq!(tickers.next_due_ms(), Some(READY_MS), "at once");
            assert_eq!(
                tickers.next_due_after(now_ms),
                Some(22),
                "handed on, it bounds no wait"
            );
            assert!(run_one(&mut tickers, &mut links, now_ms).is_some());
            assert!(run_one(&mut tickers, &mut links, now_ms).is_none());
        }
        assert_eq!(links[0].told, [1, 2, 3, 4]);
        assert!(!drain(&mut tickers, &mut links, 0), "none is owed it");

        let mut tickers = beats(4);
        let mut links = [Line::default()];
        for period in 1..=4u64 {
            links[0].behind = false;
            while run_one(&mut tickers, &mut links, 11 * period).is_some() {}
        }
        let mut told = core::mem::take(&mut links[0].told);
        told.sort_unstable();
        assert_eq!(told, [1, 2, 3, 4], "each had its turn");
    }

    /// The run a link's room brings goes to the links the job owes and to no other, once for each, and
    /// the period stays where it stood. A link that never has room keeps its debt alone: it brings no
    /// run, and the other link is told by every job at every period. Turned red by a debt kept for the
    /// job as a whole, which has a job that owes the first link take the second again before the one
    /// that waits for it.
    #[test]
    fn what_a_job_owes_one_link_is_paid_on_that_link_alone() {
        let mut tickers = beats(3);
        // One never has room, one for a put at a time, and one for every put.
        let mut links = [Line::default(), Line::default(), Line::default()];
        links[0].behind = true;
        while run_one(&mut tickers, &mut links, 11).is_some() {
            links[2].behind = false;
        }
        assert_eq!(
            (&*links[1].told, &*links[2].told),
            (&[1][..], &[1, 2, 3][..])
        );
        for (now_ms, id) in [(12, 2), (13, 3)] {
            assert!(drain(&mut tickers, &mut links, 1));
            let (ran, went) = run_one(&mut tickers, &mut links, now_ms).expect("due");
            assert_eq!(ran, id);
            assert_eq!((went[0], went[2]), (ToLink::Owed, ToLink::NotItsRun));
            assert!(run_one(&mut tickers, &mut links, now_ms).is_none());
        }
        assert!(!drain(&mut tickers, &mut links, 1), "each was told once");
        assert_eq!(tickers.next_due_ms(), Some(22), "the period stands");
        assert!(links[0].told.is_empty() && tickers.owes_link(0));

        tickers.forget_link(0);
        assert!(!tickers.owes_link(0), "a link that ended is owed nothing");
        assert!(!drain(&mut tickers, &mut links, 0));
    }

    /// A link a run was given and did not take the put is owed it as one passed over is, and the run says
    /// so; the link's room brings the run that pays, to that link alone. Turned red by a run counted as
    /// told by the look before its send.
    #[test]
    fn a_link_that_did_not_take_the_put_is_owed_it() {
        let mut tickers = beats(1);
        assert!(!tickers.fell_short(ME, 0), "no run is under way");
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
        for at in 0..2 {
            assert_eq!(tickers.to_link(ME, at, false, 0), Some(ToLink::Goes(1)));
        }
        assert!(!tickers.passed_over(ME), "CONTROL: given both");
        assert!(!tickers.fell_short(ME + 1, 1), "not its thread");
        assert!(!tickers.fell_short(ME, 2), "not given to the run");
        let past = 16 * 16;
        assert_eq!(tickers.to_link(ME, past, false, 0), Some(ToLink::Goes(1)));
        assert!(!tickers.fell_short(ME, past), "past those a job keeps");
        assert!(!tickers.passed_over(ME), "CONTROL: owes none yet");
        assert!(tickers.fell_short(ME, 1) && tickers.passed_over(ME));
        assert!(tickers.rearm(id, tick, true, 11).is_none());
        assert!(!tickers.owes_link(0) && tickers.owes_link(1));
        assert!(tickers.come_due(1, 1));
        let _run = tickers.take_next_due(12, ME).expect("due at once");
        assert_eq!(tickers.to_link(ME, 0, false, 1), Some(ToLink::NotItsRun));
        assert_eq!(tickers.to_link(ME, 1, false, 1), Some(ToLink::Goes(1)));
        assert!(!tickers.passed_over(ME));
    }

    /// A job due by its period runs before one a link's room made due, whichever row is first, and a job
    /// that is both runs once, as its period's run does: to every link. Turned red by a link with room for
    /// a put at a time, whose jobs then hold back the period of one that owes nothing.
    #[test]
    fn a_period_is_not_held_back_by_what_is_owed() {
        let mut tickers = beats(2);
        let mut links = [Line::default()];
        while run_one(&mut tickers, &mut links, 11).is_some() {}
        assert_eq!(links[0].told, [1]);
        assert!(drain(&mut tickers, &mut links, 0), "job 2 is owed it");
        let (id, went) = run_one(&mut tickers, &mut links, 22).expect("due");
        assert_eq!((id, &*went), (1, &[ToLink::Owed][..]), "its period first");
        let (id, went) = run_one(&mut tickers, &mut links, 22).expect("due");
        assert_eq!((id, &*went), (2, &[ToLink::Goes(2)][..]));
        assert!(run_one(&mut tickers, &mut links, 22).is_none(), "both once");
        assert_eq!(tickers.next_due_ms(), Some(33));
    }

    /// A run's puts on one link go as its first did, so a job of several puts pays what it owes in one
    /// run; room that comes while the job runs makes it due as the run ends; and a run that made no put
    /// pays nothing on. Turned red by a second put weighed anew, which its own first put holds back for
    /// ever.
    #[test]
    fn a_runs_puts_on_a_link_go_as_its_first_did() {
        let mut tickers = beats(1);
        let (id, tick) = tickers.take_next_due(11, ME).expect("due");
        assert_eq!(tickers.to_link(ME + 1, 0, true, 0), None, "not its thread");
        assert_eq!(tickers.to_link(ME, 0, true, 0), Some(ToLink::Owed));
        assert_eq!(tickers.to_link(ME, 0, false, 0), Some(ToLink::Owed));
        assert!(tickers.passed_over(ME) && !tickers.passed_over(ME + 1));
        assert!(tickers.come_due(0, 0), "room came while it ran");
        assert!(tickers.rearm(id, tick, true, 13).is_none());

        let (id, tick) = tickers.take_next_due(13, ME).expect("due as it ended");
        assert_eq!(tickers.to_link(ME, 0, false, 0), Some(ToLink::Goes(1)));
        assert_eq!(tickers.to_link(ME, 0, true, 1), Some(ToLink::Goes(1)));
        assert!(!tickers.passed_over(ME));
        assert!(tickers.rearm(id, tick, true, 14).is_none());
        assert_eq!(
            tickers.next_due_ms(),
            Some(24),
            "the period it was put back for"
        );
        assert!(!tickers.come_due(0, 1), "it owes nothing");
    }
}
