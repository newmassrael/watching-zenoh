// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one word a put's lane is kept against (`docs/size/steps/s3-6-put-lane.md` 2.2): every write
//! of a table a lane reads moves it, so a lane built at one value of the word stands for as long as
//! the word holds it, and a put that finds it moved decides again.
//!
//! A table is written only through this module: a table held whole in a [`Watched`] gives a
//! `&mut` only to [`Watched::write`], and a table written through its own atomics takes a
//! [`Writing`] in each of its writers, which only [`LaneEpoch::writing`] makes. A writer that
//! does not move the word is refused by the types, not by a list of the writes to remember.
//!
//! The word is a generation over a count of the writes under way: a write's start adds one to the
//! count and its end takes it away and moves the generation, so a write that lies inside another
//! leaves the word moved and the count above zero until both end. A lane stands only where the
//! count is zero and the word is the one it was built at (`LaneEpoch::stands`).
//!
//! The word lies apart from every table it watches, where a put reads it with nothing of the session
//! held: a word inside the tables would be read through a shared borrow while their holder keeps
//! them mutably. The tables reach it through what they tell of their subscribers' rows
//! ([`LaneTold`], their [`RowsPublished`]), so its telling moves it, and a lane is read off that
//! handle alone: tables not yet told where the word lies keep no lane that stands.
//!
//! Only [`LaneEpoch::writing`] makes a [`Writing`]:
//!
//! ```compile_fail,E0451
//! use wz_session_core::lane_epoch::Writing;
//! let _ = Writing { epoch: todo!(), _here: core::marker::PhantomData };
//! ```
//!
//! and a watched table gives no `&mut` but through [`Watched::write`]:
//!
//! ```compile_fail,E0594
//! use wz_session_core::lane_epoch::Watched;
//! let mut table = Watched::new(3_u32);
//! *table = 4;
//! ```
//!
//! and a count of a table's writes moves no word but the one [`LaneCount::tell`] names:
//!
//! ```compile_fail,E0451
//! use wz_session_core::lane_epoch::LaneCount;
//! let _ = LaneCount { count: core::cell::Cell::new(0) };
//! ```
//!
//! and no handle names the word but the one [`LaneEpoch::told`] makes:
//!
//! ```compile_fail,E0451
//! use wz_session_core::lane_epoch::LaneTold;
//! use wz_session_core::session_tables::Unpublished;
//! let _ = LaneTold { epoch: None, rows: Unpublished };
//! ```

use core::cell::Cell;
use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::atomic64::AtomicU64;
use crate::session_tables::RowsPublished;

/// The bits of the word that count the writes under way.
const WRITERS: u64 = 0xFFFF;
/// One generation, past the count.
const STEP: u64 = WRITERS + 1;

/// The word every write of a table a lane reads moves.
#[derive(Debug, Default)]
pub struct LaneEpoch {
    word: AtomicU64,
}

impl LaneEpoch {
    /// The first generation, with no write under way.
    pub const fn new() -> Self {
        Self {
            word: AtomicU64::new(0),
        }
    }

    /// The word now: what a lane built from the tables read after it is kept at.
    #[inline]
    pub fn now(&self) -> u64 {
        self.word.load(Ordering::Acquire)
    }

    /// Whether a lane kept at `at` stands: no write under way, and none since it was read.
    #[inline]
    pub fn stands(&self, at: u64) -> bool {
        at & WRITERS == 0 && self.now() == at
    }

    /// A write of a watched table begins: the word is moved until the [`Writing`] answered is
    /// dropped, and moved again then.
    #[inline]
    pub fn writing(&self) -> Writing<'_> {
        self.word.fetch_add(1, Ordering::AcqRel);
        Writing {
            epoch: self,
            _here: PhantomData,
        }
    }

    /// A write no reader sees under way, ended: one generation on, the count left as it is. Also
    /// what a holder of the tables answers a change a lane stands on with where that change is
    /// not yet written through a watched table.
    #[inline]
    pub fn moved(&self) {
        self.word.fetch_add(STEP, Ordering::Release);
    }

    /// The handle a session's tables tell their subscribers' rows through
    /// ([`crate::session_tables::SessionTables::publish_rows_to`]), each telling moving this word
    /// around what `rows` is told.
    ///
    /// # Safety
    /// The word stays where it is, and outlives the tables the answer is handed to.
    pub unsafe fn told<P>(&self, rows: P) -> LaneTold<P> {
        LaneTold {
            epoch: Some(NonNull::from(self)),
            rows,
        }
    }
}

/// Where a session's tables tell their subscribers' rows ([`RowsPublished`]) beside the reader
/// `rows` they are told to: every telling moves the word ([`LaneEpoch::told`]), and the word is
/// read through this alone ([`Self::now`]). Tables made and not yet told where the word lies hold
/// one of none, whose word never stands.
pub struct LaneTold<P> {
    epoch: Option<NonNull<LaneEpoch>>,
    rows: P,
}

// SAFETY: it names a word that is `Sync`, which outlives the tables told (`LaneEpoch::told`).
unsafe impl<P: Send> Send for LaneTold<P> {}
// SAFETY: as `Send`; a shared handle reads the word alone, as telling takes it mutably.
unsafe impl<P: Sync> Sync for LaneTold<P> {}

impl<P: Default> Default for LaneTold<P> {
    fn default() -> Self {
        Self {
            epoch: None,
            rows: P::default(),
        }
    }
}

impl<P> LaneTold<P> {
    /// The word a lane is read off now: one a write is under way at, which never stands, where the
    /// tables were not told where the word lies, so no lane read before that stands after it.
    #[inline]
    pub fn now(&self) -> u64 {
        self.word().map_or(WRITERS, LaneEpoch::now)
    }

    fn word(&self) -> Option<&LaneEpoch> {
        // SAFETY: the word outlives the tables that hold this (`LaneEpoch::told`).
        self.epoch.map(|epoch| unsafe { epoch.as_ref() })
    }

    /// Tell `rows` with the word moved around the telling where a reader reads the rows told
    /// while the tables are held (`hands_rows`, the handle's [`RowsPublished::HANDS_ROWS`]), and
    /// once after it where none does: a write no reader reads the rows of has no state under way
    /// for one to see, and a lane read before the telling still stands on what the lock's holder
    /// has not let go of.
    #[inline]
    fn telling(&mut self, hands_rows: bool, tell: impl FnOnce(&mut P)) {
        // SAFETY: as `Self::word`; read off the address, so the telling below borrows `rows`.
        let epoch = self.epoch.map(|epoch| unsafe { &*epoch.as_ptr() });
        if hands_rows {
            let _writing = epoch.map(LaneEpoch::writing);
            tell(&mut self.rows);
        } else {
            tell(&mut self.rows);
            if let Some(epoch) = epoch {
                epoch.moved();
            }
        }
    }
}

// SAFETY: all zero bytes and `Default` are a handle of no word, which moves none, and `rows` of
// its own all zero bytes or `Default`, which tells no one by `P`'s own contract.
unsafe impl<Row, P: RowsPublished<Row>> RowsPublished<Row> for LaneTold<P> {
    const TOLD: bool = true;
    const HANDS_ROWS: bool = P::HANDS_ROWS;

    fn written(&mut self, place: usize, row: NonNull<Row>) {
        self.telling(<P as RowsPublished<Row>>::HANDS_ROWS, |rows| {
            rows.written(place, row)
        });
    }

    fn withdrawn(&mut self, place: usize) {
        self.telling(<P as RowsPublished<Row>>::HANDS_ROWS, |rows| {
            rows.withdrawn(place)
        });
    }

    fn gated(&mut self, open: bool) {
        self.telling(<P as RowsPublished<Row>>::HANDS_ROWS, |rows| {
            rows.gated(open)
        });
    }
}

/// The count of the writes of a table that keeps its own count, which a reader under the session's
/// lock compares as it reads the table: counted only through [`Self::wrote`], which moves the word
/// once after, a generation on, so a writer of the table that counts its write moves the word too.
/// No reader reads such a table with nothing held, so a write of it has no state under way for one
/// to see. A count told no word ([`Default`]) moves none, and a build without `put-lanes`, which
/// keeps no lane, holds the count alone.
#[derive(Debug, Default)]
pub struct LaneCount {
    count: Cell<u64>,
    #[cfg(feature = "put-lanes")]
    epoch: Option<NonNull<LaneEpoch>>,
}

// SAFETY: it names a word that is `Sync`, which outlives the count (`LaneCount::tell`).
#[cfg(feature = "put-lanes")]
unsafe impl Send for LaneCount {}

impl LaneCount {
    /// The count of the table's writes. Wraps; only its change is read.
    #[inline]
    pub fn get(&self) -> u64 {
        self.count.get()
    }

    /// Count one write of the table, and move the word it was told.
    // Out of line where it moves a word: a table is written at many sites, each of which would
    // carry the move.
    #[cfg_attr(feature = "put-lanes", inline(never))]
    #[cfg_attr(not(feature = "put-lanes"), inline)]
    pub fn wrote(&self) {
        self.count.set(self.count.get().wrapping_add(1));
        #[cfg(feature = "put-lanes")]
        if let Some(epoch) = self.epoch {
            // SAFETY: the word outlives the count (`Self::tell`).
            unsafe { epoch.as_ref() }.moved();
        }
    }

    /// Move `epoch` at every write counted from here on.
    ///
    /// # Safety
    /// The word stays where it is, and outlives this count.
    #[cfg(feature = "put-lanes")]
    pub unsafe fn tell(&mut self, epoch: &LaneEpoch) {
        self.epoch = Some(NonNull::from(epoch));
    }
}

/// A write of a watched table under way, from [`LaneEpoch::writing`] alone: a writer of a table
/// held in its own atomics takes one, so no write of it leaves the word where it was.
#[derive(Debug)]
#[must_use = "the write ends, and the word moves, when this is dropped"]
pub struct Writing<'e> {
    epoch: &'e LaneEpoch,
    // A write ends on the thread it began on, as the lock it is made under is let go there.
    _here: PhantomData<*const ()>,
}

impl Drop for Writing<'_> {
    #[inline]
    fn drop(&mut self) {
        // One write fewer under way, one generation on.
        self.epoch.word.fetch_add(STEP - 1, Ordering::Release);
    }
}

/// A table a lane reads, held whole: read through a shared borrow, written only through
/// [`Self::write`].
#[derive(Debug, Default)]
pub struct Watched<T> {
    value: T,
}

impl<T> Watched<T> {
    /// `value`, watched.
    pub const fn new(value: T) -> Self {
        Self { value }
    }

    /// The table to write, with `epoch` moved until the answer is dropped.
    #[inline]
    pub fn write<'a>(&'a mut self, epoch: &'a LaneEpoch) -> Written<'a, T> {
        Written {
            _writing: epoch.writing(),
            value: &mut self.value,
        }
    }
}

impl<T> Deref for Watched<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        &self.value
    }
}

/// A watched table being written ([`Watched::write`]).
#[derive(Debug)]
pub struct Written<'a, T> {
    value: &'a mut T,
    _writing: Writing<'a>,
}

impl<T> Deref for Written<'_, T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        self.value
    }
}

impl<T> DerefMut for Written<'_, T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        self.value
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "put-lanes")]
    use super::LaneCount;
    use super::{LaneEpoch, LaneTold, Watched, STEP};
    use crate::session_tables::{RowsPublished, Unpublished};

    /// A thread that holds nothing reads the word while another holds the tables that tell through
    /// it mutably and moves it, as a put reads it beside the session's lock: the word lies apart
    /// from the tables, so the read borrows nothing the writer holds. Read by the interpreter too
    /// (`scripts/lib/verify_plan.py`, the unit `lane-word`). Turned red there by a word kept
    /// inside what the writer holds mutably.
    #[test]
    fn the_word_is_read_apart_while_the_tables_that_move_it_are_held() {
        struct Tables {
            told: LaneTold<Unpublished>,
        }
        let epoch = LaneEpoch::new();
        let at = epoch.now();
        // SAFETY: the word outlives the tables, both on this frame.
        let held = std::sync::Mutex::new(Tables {
            told: unsafe { epoch.told(Unpublished) },
        });
        std::thread::scope(|scope| {
            let reader = scope.spawn(|| (0..16).filter(|_| epoch.stands(at)).count());
            {
                let mut tables = held.lock().expect("no other holder");
                for _ in 0..4 {
                    RowsPublished::<u8>::gated(&mut tables.told, true);
                }
            }
            reader.join().expect("the reader ends");
        });
        assert!(!epoch.stands(at), "the writes moved the word");
        let tables = held.into_inner().expect("no other holder");
        assert!(epoch.stands(tables.told.now()));
    }

    #[test]
    fn a_handle_told_no_word_keeps_no_lane_that_stands() {
        let none = LaneTold::<Unpublished>::default();
        assert!(!LaneEpoch::new().stands(none.now()));
    }

    #[test]
    fn each_telling_of_the_rows_moves_the_word() {
        let epoch = LaneEpoch::new();
        // SAFETY: the word outlives the handle, both on this frame.
        let mut told = unsafe { epoch.told(Unpublished) };
        let at = told.now();
        assert!(epoch.stands(at), "CONTROL: the handle reads the word");
        let mut row = 0_u8;
        type Telling = fn(&mut LaneTold<Unpublished>, core::ptr::NonNull<u8>);
        let tellings: [(&str, Telling); 3] = [
            ("a row written", |told, row| {
                RowsPublished::<u8>::written(told, 0, row)
            }),
            ("a row withdrawn", |told, _| {
                RowsPublished::<u8>::withdrawn(told, 0)
            }),
            ("the gate replaced", |told, _| {
                RowsPublished::<u8>::gated(told, true)
            }),
        ];
        let mut at = at;
        for (what, tell) in tellings {
            tell(&mut told, core::ptr::NonNull::from(&mut row));
            assert!(!epoch.stands(at), "{what}");
            at = told.now();
            assert!(epoch.stands(at));
        }
    }

    /// A handle whose rows a reader reads while the tables are held moves the word around the
    /// telling, so a lane read while the row is told does not stand; one whose rows no reader
    /// reads moves it once after, a generation on. Turned red by a telling that moves the word
    /// after the rows are told for a handle a reader reads the rows of (`LaneTold::telling`).
    #[test]
    fn a_reader_of_the_rows_finds_a_write_under_way_while_one_is_told() {
        /// The word, read while a row is told.
        #[derive(Default)]
        struct Reads {
            word: Option<core::ptr::NonNull<LaneEpoch>>,
            seen: Option<u64>,
        }
        // SAFETY: `Default` reads nothing, and a telling reads the word alone, which the test
        // keeps on its frame past the handle.
        unsafe impl RowsPublished<u8> for Reads {
            const TOLD: bool = true;

            fn written(&mut self, _: usize, _: core::ptr::NonNull<u8>) {
                // SAFETY: the word outlives the handle, both on the test's frame.
                self.seen = self.word.map(|word| unsafe { word.as_ref() }.now());
            }

            fn withdrawn(&mut self, _: usize) {}

            fn gated(&mut self, _: bool) {}
        }
        let epoch = LaneEpoch::new();
        let mut row = 0_u8;
        let at = epoch.now();
        let reads = Reads {
            word: Some(core::ptr::NonNull::from(&epoch)),
            seen: None,
        };
        // SAFETY: the word outlives the handle, both on this frame.
        let mut told = unsafe { epoch.told(reads) };
        RowsPublished::<u8>::written(&mut told, 0, core::ptr::NonNull::from(&mut row));
        let during = told.rows.seen.expect("the row was told");
        assert!(!epoch.stands(during), "a write was under way");
        assert_eq!(
            epoch.now(),
            at + STEP,
            "one generation on, no write under way"
        );

        // SAFETY: as above.
        let mut counted = unsafe { epoch.told(Unpublished) };
        let at = counted.now();
        RowsPublished::<u8>::gated(&mut counted, true);
        assert_eq!(
            epoch.now(),
            at + STEP,
            "one generation on, no write under way"
        );
    }

    #[test]
    fn a_lane_read_before_a_write_does_not_stand_after_it() {
        let epoch = LaneEpoch::new();
        let at = epoch.now();
        assert!(epoch.stands(at), "CONTROL: nothing written since");
        drop(epoch.writing());
        assert!(!epoch.stands(at), "a write ended since the lane was read");
        assert!(epoch.stands(epoch.now()), "a lane read after it stands");
    }

    #[test]
    fn no_lane_stands_while_a_write_is_under_way() {
        let epoch = LaneEpoch::new();
        let writing = epoch.writing();
        let during = epoch.now();
        assert!(
            !epoch.stands(during),
            "a lane read during a write stands on nothing"
        );
        drop(writing);
        assert!(!epoch.stands(during));
    }

    #[test]
    fn a_write_inside_another_leaves_the_word_moved_until_both_end() {
        let epoch = LaneEpoch::new();
        let outer = epoch.writing();
        let inner = epoch.writing();
        drop(inner);
        let between = epoch.now();
        assert!(!epoch.stands(between), "the outer write is still under way");
        drop(outer);
        let after = epoch.now();
        assert!(epoch.stands(after));
        assert_ne!(after, between);
    }

    #[test]
    fn a_watched_table_moves_the_word_only_when_written() {
        let epoch = LaneEpoch::new();
        let mut table = Watched::new(3_u32);
        let at = epoch.now();
        assert_eq!(*table, 3, "a read moves nothing");
        assert!(epoch.stands(at));
        *table.write(&epoch) += 1;
        assert_eq!(*table, 4);
        assert!(!epoch.stands(at), "the write moved the word");
    }

    /// A count told the word moves it a generation at every write it counts, and one told none
    /// counts alone. Turned red by a count whose write leaves the word where it was
    /// (`LaneCount::wrote`).
    #[cfg(feature = "put-lanes")]
    #[test]
    fn a_count_told_the_word_moves_it_at_every_write() {
        let epoch = LaneEpoch::new();
        let alone = LaneCount::default();
        alone.wrote();
        assert_eq!(alone.get(), 1, "a count told no word counts");
        assert_eq!(epoch.now(), 0, "and moves no word");
        let mut count = LaneCount::default();
        // SAFETY: the word outlives the count, both on this frame.
        unsafe { count.tell(&epoch) };
        for writes in 1..=3 {
            let at = epoch.now();
            count.wrote();
            assert_eq!(count.get(), writes);
            assert!(!epoch.stands(at), "write {writes} moved the word");
            assert_eq!(
                epoch.now(),
                at + STEP,
                "a generation on, with no write under way"
            );
        }
    }
}
