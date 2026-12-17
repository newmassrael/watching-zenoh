// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The count a run of Pushes stands on (`repeats`) in a build whose reads keep no list of the
//! subscribers' rows: the session's tables move it as a subscriber's row is written and before it
//! goes. A read team's build counts the same changes in the lists it reads those rows from
//! (`published`).
//!
//! A read begins a call on a row it reached at a count with nothing of the session held: it counts
//! itself in as a reader ([`RowsMoved::read`]), reads the count, and begins the call on the row's
//! latch where the count did not move. A row told gone moves the count and then waits until no
//! reader is counted in, before the tables retire it and let its slot go. Both are sequentially
//! consistent, so a reader that read the count unmoved was counted in before the move, and the
//! wait outlasts its begin: the retirement then finds its call running and leaves the row to it.
//! A reader that came in after the move reads the count moved and begins nothing.

use core::ptr::NonNull;
use core::sync::atomic::{AtomicUsize, Ordering};

use wz_session_core::session_tables::RowsPublished;

/// The spins a row told gone waits for the readers counted in before it pauses between looks: a
/// reader is counted in for a read of the count and one change of a latch, so one on its core
/// leaves well inside them, and one still there was taken off its core, which a pause gives back.
const SPINS: usize = 64;

/// The count the session's tables move before a subscriber's row goes and after one is written,
/// and as their key gate is replaced, each with the session held.
pub(crate) struct RowsMoved {
    moves: AtomicUsize,
    /// The reads counted in to begin a call on a row they reached ([`Self::read`]).
    readers: AtomicUsize,
    /// The events a run of Pushes ends at before its next Push: each move of `moves`, and what
    /// the session tells besides ([`Self::cut`]).
    cuts: AtomicUsize,
}

impl RowsMoved {
    pub(in crate::engine) const fn new() -> Self {
        Self {
            moves: AtomicUsize::new(0),
            readers: AtomicUsize::new(0),
            cuts: AtomicUsize::new(0),
        }
    }

    /// How many events a run of Pushes ends at were told by now ([`Self::cut`]).
    #[inline]
    pub(in crate::engine) fn cuts(&self) -> usize {
        self.cuts.load(Ordering::SeqCst)
    }

    /// Tell a run of Pushes to end before its next Push, told after what it ends for is written.
    pub(in crate::engine) fn cut(&self) {
        self.cuts.fetch_add(1, Ordering::SeqCst);
    }

    /// The count, read with or without the session held.
    #[inline]
    pub(in crate::engine) fn now(&self) -> usize {
        self.moves.load(Ordering::SeqCst)
    }

    /// Count the calling read in until the reading is dropped: no row told gone after it came in
    /// is retired before it left.
    #[inline]
    pub(in crate::engine) fn read(&self) -> Reading<'_> {
        self.readers.fetch_add(1, Ordering::SeqCst);
        Reading(self)
    }

    /// The handle the tables move the count by, which names it where it stays.
    pub(in crate::engine) fn told(&self) -> MovedTo {
        MovedTo(Some(NonNull::from(self)))
    }

    fn moved(&self) {
        self.moves.fetch_add(1, Ordering::SeqCst);
        self.cut();
    }

    /// Wait until no read is counted in. Spun first, then paused between looks: the caller holds
    /// the session's lock, which no reader counted in takes.
    fn readers_left(&self) {
        let mut spins = 0..SPINS;
        while self.readers.load(Ordering::SeqCst) != 0 {
            if spins.next().is_some() {
                core::hint::spin_loop();
            } else {
                wz_platform::os::pause_us(1);
            }
        }
    }
}

/// A read counted in ([`RowsMoved::read`]), counted out when dropped.
pub(in crate::engine) struct Reading<'a>(&'a RowsMoved);

impl Reading<'_> {
    /// The count, read once the read was counted in.
    #[inline]
    pub(in crate::engine) fn moves(&self) -> usize {
        self.0.now()
    }
}

impl Drop for Reading<'_> {
    #[inline]
    fn drop(&mut self) {
        self.0.readers.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Where the session's tables tell that their subscribers' rows moved: `None`, which tells no one,
/// until the engine names its count.
#[derive(Default)]
pub(crate) struct MovedTo(Option<NonNull<RowsMoved>>);

// SAFETY: it names a count that is `Sync`, a field of the engine that outlives the tables told.
unsafe impl Send for MovedTo {}
// SAFETY: as `Send`; a shared handle tells nothing, as telling takes it mutably.
unsafe impl Sync for MovedTo {}

impl MovedTo {
    fn count(&self) -> Option<&RowsMoved> {
        // SAFETY: the count is a field of the engine whose tables hold this handle, declared after
        // the engine's state so it outlives the tables (`Session::rows_moved`).
        self.0.map(|count| unsafe { count.as_ref() })
    }
}

// SAFETY: all zero bytes and `Default` are `None`, which tells no one.
unsafe impl<Row> RowsPublished<Row> for MovedTo {
    const TOLD: bool = true;

    fn written(&mut self, _: usize, _: NonNull<Row>) {
        if let Some(count) = self.count() {
            count.moved();
        }
    }

    fn withdrawn(&mut self, _: usize) {
        if let Some(count) = self.count() {
            count.moved();
            count.readers_left();
        }
    }

    fn gated(&mut self, _: bool) {
        if let Some(count) = self.count() {
            count.moved();
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use std::vec::Vec;
    use wz_session_core::row_callback::CallLatch;

    /// A step of one reader that begins a call on a row it reached, or of the tables that withdraw
    /// that row and let its slot go.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Step {
        /// The reader counts itself in, or, in the CONTROL, does nothing.
        CountIn,
        /// The reader reads the count, and stops where it moved.
        ReadCount,
        /// The reader begins its call on the row's latch.
        Begin,
        /// The reader counts itself out.
        CountOut,
        /// The tables move the count before the row goes.
        Move,
        /// The tables wait for the readers counted in: taken only where none is.
        WaitReaders,
        /// The tables retire the row, and let its slot go where no call runs.
        Retire,
    }

    const READER: [Step; 4] = [Step::CountIn, Step::ReadCount, Step::Begin, Step::CountOut];
    const TABLES: [Step; 3] = [Step::Move, Step::WaitReaders, Step::Retire];

    /// What one order of the steps came to.
    struct Run {
        /// A call was begun on a slot let go of, or on the row another wrote there.
        begun_on_a_slot_let_go: bool,
        /// A call was begun on the row and its slot was let go while it ran.
        let_go_under_a_call: bool,
    }

    /// Run the steps in `order` on a count and a latch of their own, the reader counted in where
    /// `counted`. `None` where the order has the tables pass their wait with a reader in.
    fn run(order: &[Step], counted: bool) -> Option<Run> {
        let moved = RowsMoved::new();
        let latch = CallLatch::new();
        let reached_at = moved.now();
        let mut reading = None;
        let (mut stopped, mut begun, mut let_go) = (false, false, false);
        let mut out = Run {
            begun_on_a_slot_let_go: false,
            let_go_under_a_call: false,
        };
        for step in order {
            match step {
                Step::CountIn => {
                    if counted {
                        reading = Some(moved.read());
                    }
                }
                Step::ReadCount => stopped = moved.now() != reached_at,
                Step::Begin => {
                    if !stopped {
                        out.begun_on_a_slot_let_go |= let_go;
                        begun = !let_go && latch.begin();
                    }
                }
                Step::CountOut => drop(reading.take()),
                Step::Move => moved.moved(),
                Step::WaitReaders => {
                    if moved.readers.load(Ordering::SeqCst) != 0 {
                        return None;
                    }
                    moved.readers_left();
                }
                Step::Retire => {
                    let_go = latch.retire();
                    out.let_go_under_a_call |= let_go && begun;
                }
            }
        }
        Some(out)
    }

    /// Every order of the reader's steps and the tables', each side's in its own order.
    fn orders() -> Vec<Vec<Step>> {
        fn go(at: [usize; 2], done: &mut Vec<Step>, out: &mut Vec<Vec<Step>>) {
            if at == [READER.len(), TABLES.len()] {
                out.push(done.clone());
                return;
            }
            for side in 0..2 {
                let steps: &[Step] = if side == 0 { &READER } else { &TABLES };
                if let Some(step) = steps.get(at[side]) {
                    let mut next = at;
                    next[side] += 1;
                    done.push(*step);
                    go(next, done, out);
                    done.pop();
                }
            }
        }
        let mut out = Vec::new();
        go([0, 0], &mut Vec::new(), &mut out);
        out
    }

    /// A read that begins a call on a row it reached, with nothing of the session held, against
    /// the tables withdrawing that row: in every order the two can take, no call is begun on a
    /// slot let go of, and no slot is let go of under a call begun on its row. The CONTROL is a
    /// reader that does not count itself in, which some order lets begin on a slot let go of.
    /// Turned red by a withdrawal that does not wait for the readers (`MovedTo::withdrawn`), a
    /// count read before the reader is counted in, or a reader counted out before its begin.
    #[test]
    fn a_call_begun_with_nothing_held_never_meets_a_slot_let_go() {
        let orders = orders();
        assert_eq!(
            orders.len(),
            35,
            "CONTROL: every order of four steps and three"
        );
        let mut ran = 0;
        for order in &orders {
            let Some(run) = run(order, true) else {
                continue;
            };
            ran += 1;
            assert!(
                !run.begun_on_a_slot_let_go,
                "begun on a slot let go: {order:?}"
            );
            assert!(!run.let_go_under_a_call, "let go under a call: {order:?}");
        }
        assert!(ran > 0, "CONTROL: orders the wait lets through");
        let raced = orders
            .iter()
            .filter_map(|order| run(order, false))
            .any(|run| run.begun_on_a_slot_let_go);
        assert!(
            raced,
            "CONTROL: a reader not counted in meets a slot let go"
        );
    }
}

/// The withdrawal's wait across host threads: a reader counted in on one thread, the withdrawal
/// spinning and pausing on another until it counts out. Every order of the two sides' steps runs
/// on one thread in `tests`.
#[cfg(test)]
mod host_tests {
    extern crate std;

    use super::*;

    /// A row told gone waits for a reader counted in on another thread, and goes on once it left;
    /// written and gated rows wait for none. Turned red by a withdrawal that returns with a reader
    /// in, or by a reading that never counts itself out.
    #[test]
    fn a_row_told_gone_waits_for_the_reader_counted_in() {
        use std::sync::atomic::AtomicBool;
        let moved = RowsMoved::new();
        let mut told = moved.told();
        let reading = moved.read();
        <MovedTo as RowsPublished<u8>>::written(&mut told, 0, NonNull::from(&0u8));
        <MovedTo as RowsPublished<u8>>::gated(&mut told, true);
        assert_eq!(
            reading.moves(),
            2,
            "CONTROL: written and gated moved the count"
        );
        let gone = AtomicBool::new(false);
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| {
                let mut told = moved.told();
                <MovedTo as RowsPublished<u8>>::withdrawn(&mut told, 0);
                gone.store(true, Ordering::SeqCst);
            });
            while moved.now() != 3 {
                std::thread::yield_now();
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(!gone.load(Ordering::SeqCst), "returned with a reader in");
            drop(reading);
            waiter.join().expect("the withdrawal returns");
        });
        assert!(gone.load(Ordering::SeqCst));
        assert_eq!(moved.readers.load(Ordering::SeqCst), 0, "counted out");
    }

    /// Each move of the rows cuts a run of Pushes, and a cut told besides moves no row, so the run
    /// after it stands on the rows it reached. Red on a move that cuts no run, or on a cut that
    /// moves the rows.
    #[test]
    fn every_move_cuts_a_run_and_a_cut_moves_no_row() {
        let moved = RowsMoved::new();
        let mut told = moved.told();
        <MovedTo as RowsPublished<u8>>::written(&mut told, 0, NonNull::from(&0u8));
        <MovedTo as RowsPublished<u8>>::gated(&mut told, true);
        <MovedTo as RowsPublished<u8>>::withdrawn(&mut told, 0);
        assert_eq!((moved.now(), moved.cuts()), (3, 3));
        moved.cut();
        assert_eq!((moved.now(), moved.cuts()), (3, 4));
    }
}
