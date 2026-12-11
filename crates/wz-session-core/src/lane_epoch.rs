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

use core::marker::PhantomData;
use core::ops::{Deref, DerefMut};
use core::sync::atomic::Ordering;

use crate::atomic64::AtomicU64;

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
    use super::{LaneEpoch, Watched};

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
}
