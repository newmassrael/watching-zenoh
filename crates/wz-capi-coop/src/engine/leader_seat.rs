// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Reads that lead and follow each other on the reader's seat (`concurrent-reads`): the session's
//! reads from several threads at once, as Leader/Followers.
//!
//! The read in the seat (`seat::ReaderSeat`) is the leader: it waits on the input of every face
//! no other read steps now, serves the session's own entry, and claims each face its pass owes a
//! step by that face's read slot, taken by a try. It lends each claimed row (`LentSet`) and stands
//! up, and the next read waiting for the seat, a follower until then, leads the next pass while
//! this one steps the faces it claimed with the seat free. A face is stepped by the read holding
//! its slot alone, so no face is stepped by two threads at once, and the reads step different
//! faces side by side.
//!
//! A read gives back the rows it stepped once their slots are let go of. Where the seat is free it
//! sits there for no time and takes them out of the rows lent itself, with what its turns came
//! to, so no read is woken: no read leads. Where a read leads, it marks them given back
//! (`ReturnedRows`) and wakes that read's wait only where the wait is to take them in before it
//! ends: a face with an entry the wait leaves out, input held, or a due before the wait's end.
//! The leader folds what was given back into the rows it knows as lent as it begins a pass, so a
//! row it reads as not lent is one no read's step holds: its wait never waits on a face another
//! read steps, which would find that face's input at once, again and again, and read none of it.
//!
//! What the leader owns rides in the seat with the buffer of its waits (`direct::ReaderOwn`), so
//! whichever read sits next reads what the last left.

use core::sync::atomic::{fence, AtomicBool, AtomicU64, Ordering};

use wz_runtime_coop::faces::{LentRows, RowsLent};

use wz_session_core::bounded::{rows_of, rows_of_mut};

use crate::arena::FACE_SLOT_WORDS;

/// The rows of the face table lent to the steps of reads that led a pass and stood up, as the
/// read in the seat knows them: a bit a row, by the row's place.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct LentSet {
    words: [u64; FACE_SLOT_WORDS],
}

impl LentSet {
    /// No row lent.
    pub(crate) const fn new() -> Self {
        Self {
            words: [0; FACE_SLOT_WORDS],
        }
    }

    /// Lend the row `at`, claimed by a read for its step.
    pub(crate) fn lend(&mut self, at: usize) {
        if let Some(word) = rows_of_mut(&mut self.words).get_mut(at / 64) {
            *word |= 1 << (at % 64);
        }
    }

    /// Whether the row `at` is lent.
    pub(crate) fn holds(&self, at: usize) -> bool {
        self.rows().holds(at)
    }

    /// Whether no row is lent: what a wait over every face asks, which the dial role's form, of
    /// one row, never keeps.
    #[cfg(any(test, feature = "listen", feature = "group"))]
    pub(crate) fn none(&self) -> bool {
        self.rows().none()
    }

    /// Take each row the reads gave back since the last fold (`returned`) out of the rows lent,
    /// each word swapped only where something was given back in it. Whether a row came back
    /// whose turn was not told to the seat (`ReturnedRows::give_back`'s `untold`), told once.
    pub(crate) fn fold(&mut self, returned: &ReturnedRows) -> bool {
        for (word, back) in rows_of_mut(&mut self.words)
            .iter_mut()
            .zip(rows_of(&returned.words))
        {
            if back.load(Ordering::Relaxed) != 0 {
                // Acquire: the slots of the rows given back were let go of before the bits were
                // set, so a try of their slots after this finds them free.
                *word &= !back.swap(0, Ordering::Acquire);
            }
        }
        returned.untold.load(Ordering::Relaxed) && returned.untold.swap(false, Ordering::Acquire)
    }

    /// Take the rows of `rows` out of the rows lent: given back by a read that sits in the seat,
    /// their slots let go of already.
    pub(crate) fn give_back(&mut self, rows: &LentSet) {
        for (word, back) in rows_of_mut(&mut self.words)
            .iter_mut()
            .zip(rows_of(&rows.words))
        {
            *word &= !back;
        }
    }

    /// The places of the rows lent, from the first.
    pub(crate) fn iter(&self) -> impl Iterator<Item = usize> + '_ {
        rows_of(&self.words)
            .iter()
            .enumerate()
            .flat_map(|(index, &word)| {
                let base = index.saturating_mul(u64::BITS as usize);
                let mut left = word;
                core::iter::from_fn(move || {
                    if left == 0 {
                        return None;
                    }
                    let bit = left.trailing_zeros() as usize;
                    left &= left.wrapping_sub(1);
                    Some(base.saturating_add(bit))
                })
            })
    }

    /// The rows lent, as a wait over the session's links passes them over.
    pub(crate) fn rows(&self) -> LentRows<'_> {
        LentRows::of(rows_of(&self.words))
    }
}

/// No row lent, in the type of the leader's waits: a wait that lends none, the open's, takes it
/// so that the build holds one body of the wait for both (`CoopEngine::link_wait`).
pub(crate) const NONE_LENT: LentRows<'static> = LentRows::of(&[]);

/// The rows the reads gave back to the read in the seat since it last folded them in
/// (`LentSet::fold`): a bit a row, set by whichever read stepped it; and when the wait of the read
/// leading now ends, which a read that gives a row back reads to know whether to wake it.
pub(crate) struct ReturnedRows {
    words: [AtomicU64; FACE_SLOT_WORDS],
    /// Whether a row came back whose turn the read that made it could not tell the seat.
    untold: AtomicBool,
    /// When the wait of the read in the seat ends, on the session's clock in microseconds, while
    /// it waits with rows lent; `0` while none does.
    wait_ends_us: AtomicU64,
}

impl ReturnedRows {
    /// No row given back, and no read waiting.
    pub(crate) fn new() -> Self {
        Self {
            words: core::array::from_fn(|_| AtomicU64::new(0)),
            untold: AtomicBool::new(false),
            wait_ends_us: AtomicU64::new(0),
        }
    }

    /// Give back the rows of `rows`, whose slots the caller let go of already, `untold` where
    /// what their turns came to does not reach the seat. When the wait of the read in the seat
    /// ends where one waits with rows lent: the caller wakes it where a row given back is to be in
    /// that wait. Of this and a wait begun at once (`Self::begin_wait`), one reads the other.
    pub(crate) fn give_back(&self, rows: &LentSet, untold: bool) -> Option<u64> {
        for (back, &word) in rows_of(&self.words).iter().zip(rows_of(&rows.words)) {
            if word != 0 {
                // Release: the slots were let go of before, which a fold reads after.
                back.fetch_or(word, Ordering::Release);
            }
        }
        if untold {
            self.untold.store(true, Ordering::Release);
        }
        fence(Ordering::SeqCst);
        match self.wait_ends_us.load(Ordering::Relaxed) {
            0 => None,
            ends_us => Some(ends_us),
        }
    }

    /// A wait of the read in the seat begins with rows lent, ending at `ends_us`: whether a row
    /// was given back since the read last folded them in, whose wait is then to end at once.
    pub(crate) fn begin_wait(&self, ends_us: u64) -> bool {
        self.wait_ends_us.store(ends_us.max(1), Ordering::Relaxed);
        fence(Ordering::SeqCst);
        rows_of(&self.words)
            .iter()
            .any(|word| word.load(Ordering::Relaxed) != 0)
    }

    /// The wait begun by [`Self::begin_wait`] ended: a row given back from now is folded in by the
    /// next pass, and wakes no wait.
    pub(crate) fn end_wait(&self) {
        self.wait_ends_us.store(0, Ordering::Relaxed);
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    extern crate std;

    use core::cell::UnsafeCell;
    use core::ptr::NonNull;
    use std::boxed::Box;
    use std::sync::{Condvar, Mutex, MutexGuard};
    use std::vec::Vec;

    use super::{LentSet, ReturnedRows, RowsLent, NONE_LENT};
    use crate::arena::MAX_FACE_SETS;
    use crate::engine::seat::{ReaderSeat, SeatMark, SeatMonitor};

    /// A row lent is held as lent until it is given back and folded in: the last row of the
    /// table, in the word it lies in. Turned red by a fold that misses a row given back, or a lend
    /// that marks the wrong bit.
    #[test]
    fn a_lent_row_stays_lent_until_given_back_and_folded() {
        let last = MAX_FACE_SETS - 1;
        let mut lent = LentSet::new();
        assert!(lent.none(), "CONTROL: nothing lent at first");
        lent.lend(last);
        assert!(lent.holds(last));
        assert!(!lent.none());
        let returned = ReturnedRows::new();
        lent.fold(&returned);
        assert!(lent.holds(last), "nothing given back yet");
        let mut back = LentSet::new();
        back.lend(last);
        assert_eq!(returned.give_back(&back, false), None, "no read waits");
        assert!(lent.holds(last), "given back, not yet folded");
        lent.fold(&returned);
        assert!(!lent.holds(last), "folded in: free again");
        assert!(lent.none());
    }

    /// A fold takes out only the rows given back, each once: a row lent again after its fold stays
    /// lent through the next. Turned red by a fold that clears a row not given back, or that reads
    /// one give-back twice.
    #[test]
    fn a_fold_takes_out_only_what_was_given_back() {
        let mut lent = LentSet::new();
        lent.lend(0);
        lent.lend(70);
        let returned = ReturnedRows::new();
        let mut back = LentSet::new();
        back.lend(70);
        returned.give_back(&back, false);
        lent.fold(&returned);
        assert!(lent.holds(0), "the row not given back stays lent");
        assert!(!lent.holds(70), "given back where the words reach it");
        lent.lend(70);
        lent.fold(&returned);
        assert_eq!(
            lent.holds(70),
            super::FACE_SLOT_WORDS > 1,
            "a give-back is folded in once"
        );
    }

    /// A row given back by a read that sits in the seat is free at once, and only that row. Turned
    /// red by a give-back that clears the wrong bits.
    #[test]
    fn a_row_given_back_in_the_seat_is_free_at_once() {
        let mut lent = LentSet::new();
        lent.lend(1);
        lent.lend(2);
        let mut back = LentSet::new();
        back.lend(2);
        lent.give_back(&back);
        assert!(lent.holds(1), "CONTROL: the row not given back");
        assert!(!lent.holds(2));
    }

    /// A row given back with its turn untold is folded as untold, once. Turned red by a fold that
    /// drops the mark or reads it twice.
    #[test]
    fn a_row_given_back_untold_is_folded_as_untold_once() {
        let mut lent = LentSet::new();
        lent.lend(3);
        let returned = ReturnedRows::new();
        let mut back = LentSet::new();
        back.lend(3);
        returned.give_back(&back, false);
        assert!(!lent.fold(&returned), "CONTROL: told, folded as told");
        lent.lend(3);
        returned.give_back(&back, true);
        assert!(lent.fold(&returned), "untold");
        assert!(!lent.holds(3));
        assert!(!lent.fold(&returned), "told once");
    }

    /// A read that gives a row back reads when the wait of the read in the seat ends while that
    /// read waits with rows lent, and nothing once it stopped waiting; a wait begun after a row was
    /// given back and before the leader folded it in is told so, and none before. Turned red by a
    /// give-back that never reads the wait's end, which leaves the leader asleep past a due it
    /// never saw, or a wait that misses a row given back as it began.
    #[test]
    fn a_give_back_and_a_wait_begun_beside_it_each_read_the_other() {
        let returned = ReturnedRows::new();
        let mut back = LentSet::new();
        back.lend(0);
        assert!(!returned.begin_wait(500), "CONTROL: nothing given back yet");
        assert_eq!(returned.give_back(&back, false), Some(500));
        returned.end_wait();
        assert_eq!(returned.give_back(&back, false), None, "the wait ended");
        assert!(returned.begin_wait(0), "given back before the wait began");
        assert_eq!(
            returned.give_back(&back, false),
            Some(1),
            "a wait that ends at once is still a wait"
        );
        LentSet::new().fold(&returned);
        returned.end_wait();
        assert!(!returned.begin_wait(9), "folded in: nothing given back");
    }

    /// The rows lent are named from the first, once each, across the words they lie in, and none
    /// that is not lent. CONTROL: a set with nothing lent names none. Turned red by a walk that
    /// skips the bit it clears, or that counts a word's rows from the wrong place.
    #[test]
    fn the_rows_lent_are_named_in_their_order() {
        assert_eq!(LentSet::new().iter().count(), 0, "CONTROL: nothing lent");
        let last = MAX_FACE_SETS - 1;
        let mut lent = LentSet::new();
        let mut rows: Vec<usize> = [last, 0, 63, 1]
            .into_iter()
            .filter(|&at| at <= last)
            .collect();
        if last >= 64 {
            rows.push(64);
        }
        for &at in &rows {
            lent.lend(at);
        }
        rows.sort_unstable();
        rows.dedup();
        assert_eq!(lent.iter().collect::<Vec<_>>(), rows);
    }

    /// A row past the table is never lent: a lend of it marks nothing.
    #[test]
    fn a_row_past_the_words_is_not_lent() {
        let mut lent = LentSet::new();
        let past = super::FACE_SLOT_WORDS * 64;
        lent.lend(past);
        assert!(lent.none());
        assert!(!lent.holds(past));
    }

    /// The rows none lent read as a set with nothing lent does: no row of the table, the first or
    /// the last, is passed over. Turned red by a word in `NONE_LENT`.
    #[test]
    fn the_rows_none_lent_pass_no_row_over() {
        let empty = LentSet::new();
        assert!(empty.none(), "CONTROL: a new set lends nothing");
        assert!(NONE_LENT.none());
        for at in [0, 63, 64, MAX_FACE_SETS - 1] {
            assert_eq!(NONE_LENT.holds(at), empty.holds(at), "row {at}");
            assert!(!NONE_LENT.holds(at), "row {at}");
        }
    }

    /// The rows of the test's table: each a slot, tried as a face's read slot is, and what its
    /// steps wrote, written with no lock but the slot.
    struct Rows {
        slots: [Mutex<()>; ROWS],
        steps: [UnsafeCell<usize>; ROWS],
        returned: ReturnedRows,
    }

    // SAFETY: a row's `steps` is written only by the read holding the row's slot.
    unsafe impl Sync for Rows {}

    const ROWS: usize = 3;
    const READS: usize = 3;
    const PASSES: usize = 6;

    /// The session's lock as the test's reads take it for the seat: a lock of the seat's mark and
    /// the condition paired with it.
    struct Monitor {
        mark: Mutex<SeatMark>,
        changed: Condvar,
    }

    impl SeatMonitor for Monitor {
        type Held<'a> = MutexGuard<'a, SeatMark>;

        fn hold(&self) -> Self::Held<'_> {
            self.mark
                .lock()
                .expect("no holder of the test's lock panics")
        }

        fn wait<'a>(&'a self, held: Self::Held<'a>) -> Self::Held<'a> {
            self.changed
                .wait(held)
                .expect("no holder of the test's lock panics")
        }

        fn tell(&self, _held: &Self::Held<'_>) {
            self.changed.notify_all();
        }
    }

    /// The reader's seat holding `own`, made where it stays.
    fn seat(own: LentSet) -> Box<ReaderSeat<LentSet>> {
        let mut place = Box::<ReaderSeat<LentSet>>::new_uninit();
        // SAFETY: the box's place is aligned for a seat, holds none and does not move.
        unsafe { ReaderSeat::init_at(NonNull::from(&mut *place).cast(), own) };
        // SAFETY: written whole above.
        unsafe { place.assume_init() }
    }

    /// Reads on several threads lead and follow each other: the leader claims each row it does
    /// not hold as lent by a try of its slot, which never finds it held, stands up and steps the
    /// rows it claimed, then lets their slots go and gives them back. No row is stepped by two
    /// reads at once (a step writes its row with no lock but the slot, which a race detector
    /// reads), and every row given back is claimed again. Turned red by a read that gives a row
    /// back before it lets go of its slot, whose next leader then finds a row it reads as free
    /// held, or by a leader that claims a row still lent.
    #[test]
    fn a_row_read_as_not_lent_is_free_and_stepped_by_one_read_at_a_time() {
        let seat = seat(LentSet::new());
        let monitor = Monitor {
            mark: Mutex::new(SeatMark::new()),
            changed: Condvar::new(),
        };
        let rows = Rows {
            slots: core::array::from_fn(|_| Mutex::new(())),
            steps: core::array::from_fn(|_| UnsafeCell::new(0)),
            returned: ReturnedRows::new(),
        };
        let (seat, shared, monitor) = (&*seat, &rows, &monitor);
        std::thread::scope(|scope| {
            for _ in 0..READS {
                scope.spawn(move || {
                    let rows = shared;
                    for _ in 0..PASSES {
                        let mut claimed = Vec::new();
                        let mut mine = LentSet::new();
                        {
                            // A follower waits for the leader to stand up.
                            let Some(mut own) = seat.sit_while(monitor, || true) else {
                                continue;
                            };
                            own.fold(&rows.returned);
                            for at in 0..ROWS {
                                if own.holds(at) {
                                    continue;
                                }
                                let slot = rows.slots[at]
                                    .try_lock()
                                    .expect("a row read as not lent is free");
                                own.lend(at);
                                mine.lend(at);
                                claimed.push((at, slot));
                            }
                        }
                        for (at, _slot) in &claimed {
                            // SAFETY: the row's slot is held.
                            unsafe { *rows.steps[*at].get() += 1 };
                        }
                        drop(claimed);
                        rows.returned.give_back(&mine, false);
                    }
                });
            }
        });
        let steps: usize = rows
            .steps
            .iter()
            // SAFETY: every thread that wrote the rows has ended.
            .map(|step| unsafe { *step.get() })
            .sum();
        assert!(
            steps >= ROWS,
            "CONTROL: the first pass claims every row ({steps})"
        );
        assert!(steps <= ROWS * READS * PASSES);
    }
}
