// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read half of a face's row: the columns the read of a face keeps under the face's own read
//! slot, apart from the session's lock, and that the reads of the other faces look at with no lock
//! held. Each column is one word of the row ([`WordCell`]: an atomic where reads run on several
//! threads, a cell where one thread makes them all), written by the one holder of its fact and
//! read with a load, so no copy of any of them is kept anywhere else: a read of several faces
//! waits on the rows themselves.
//!
//! - The face's dues, its life's and its pump's, are entries of the session's timers
//!   (`crate::session_timers::RowTimers`), which a read's wait reads off each row it walks.
//! - [`FaceMarks`]: what a walk of many rows reads to pass a row over: whether the row holds a
//!   face or a group's session ([`RowKind`]), and whether the face rests. A table of one face, the
//!   dial role's, has nothing to pass over and keeps none.
//!
//! The session half of the row (its number, its life, its peer's tables) is
//! `crate::face_row`'s, under the session's lock.
//!
//! The walk of the face's read (`FaceRead::walk`) is the one body every read of a face steps its
//! receive through, each record it reads handed to the session by its sink (`EventSink`).

use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

// A group's step walks its datagrams by the walk a link's are walked by: built with either session.
#[cfg(all(
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub(crate) mod walk;
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub use walk::HandedRx;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub use walk::{
    FaceRead, FaceRx, ReadInput, StoppedAt, TakeEnd, ThroughInput, WalkBeside, Walked,
    WALKS_OF_A_BUFFER,
};

/// What a row of a table of faces holds, as a walk of the rows reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// No face: the walk passes the row over.
    Free,
    /// A face, whose life the read looks at and whose pump it steps.
    Face,
    /// A group's session, which the read steps where its walk reaches the row.
    Group,
}

impl RowKind {
    /// The kind's bits in the marks word.
    const fn bits(self) -> u64 {
        match self {
            Self::Free => 0,
            Self::Face => 1,
            Self::Group => 2,
        }
    }

    /// The kind the marks word `word` holds, a bit a kind ([`Self::bits`]): a caller that asks
    /// after one kind tests that bit alone.
    const fn of_bits(word: u64) -> Self {
        if word & Self::Group.bits() != 0 {
            Self::Group
        } else if word & Self::Face.bits() != 0 {
            Self::Face
        } else {
            Self::Free
        }
    }
}

/// The bit of the marks word set while the face rests.
const RESTS_BIT: u64 = 0b100;

/// The bits of the marks word that name the row's kind ([`RowKind::bits`]).
const KIND_BITS: u64 = RowKind::Face.bits() | RowKind::Group.bits();

/// The bit of the marks word set once the row it lies in is made whole ([`FaceMarks::made`]): a
/// row laid in zeroed memory reads its word zero, unmade and holding nothing, until its maker sets
/// it, so a table whose rows lie in such memory keeps no column of its own saying which are made.
const MADE_BIT: u64 = 0b10_0000;

// Every other mark keeps its bits apart from the made bit.
const _: () = assert!(MADE_BIT & (RESTS_BIT | KIND_BITS) == 0);

/// The marks a walk of a table of faces reads off each row with no lock held: the row's kind and
/// whether its face rests (a face the read passes over: no pump, no dial, no life to look at, no
/// chain staged), in one word written under the session's lock, which every change of a row's face
/// or rest is made under, so its writers come one at a time, and each writes the bits it changes by
/// read-modify-write and never stores the word whole. When a face that does not rest is looked at is
/// its life's entry of the session's timers, not a mark.
pub struct FaceMarks<W> {
    marks: W,
}

impl<W: WordCell> FaceMarks<W> {
    /// The marks of a row holding `kind`, resting or not.
    pub fn new(kind: RowKind, rests: bool) -> Self {
        Self {
            marks: W::new(Self::word(kind, rests)),
        }
    }

    /// The marks word of `kind` and `rests`.
    #[inline(always)]
    const fn word(kind: RowKind, rests: bool) -> u64 {
        if rests {
            kind.bits() | RESTS_BIT
        } else {
            kind.bits()
        }
    }

    /// What the row holds.
    #[inline(always)]
    pub fn kind(&self) -> RowKind {
        RowKind::of_bits(self.marks.load(Ordering::Acquire))
    }

    /// Whether a walk of the rows reaches the row: it holds a face or a group's session.
    #[inline(always)]
    pub fn walked_to(&self) -> bool {
        self.kind() != RowKind::Free
    }

    /// Whether a read's pass turns the row: it holds a face that does not rest, or a group's
    /// session, which rests for its life and is turned.
    #[inline(always)]
    pub fn turned(&self) -> bool {
        let word = self.marks.load(Ordering::Acquire);
        word & RowKind::Group.bits() != 0
            || word & (RowKind::Face.bits() | RESTS_BIT) == RowKind::Face.bits()
    }

    /// Whether the row's face rests.
    #[inline(always)]
    pub fn rests(&self) -> bool {
        self.marks.load(Ordering::Acquire) & RESTS_BIT != 0
    }

    /// Mark the row as holding `kind`, the word's other bits kept. Under the session's lock, which
    /// keeps the kind's bits from changing between the read and the write.
    #[inline(always)]
    pub fn set_kind(&self, kind: RowKind) {
        let was = self.marks.load(Ordering::Acquire) & KIND_BITS;
        self.marks
            .fetch_add(kind.bits().wrapping_sub(was), Ordering::AcqRel);
    }

    /// Mark whether the row's face rests, its kind kept. Under the session's lock.
    #[inline(always)]
    pub fn set_rests(&self, rests: bool) {
        let rested = self.rests();
        if rests && !rested {
            self.marks.fetch_add(RESTS_BIT, Ordering::AcqRel);
        } else if !rests && rested {
            self.marks.fetch_sub(RESTS_BIT, Ordering::AcqRel);
        }
    }

    /// Whether the row the word lies in was made whole (`MADE_BIT`): with acquire, so a reader
    /// that sees it reads every part its maker wrote before [`Self::set_made`].
    #[inline(always)]
    pub fn made(&self) -> bool {
        self.marks.load(Ordering::Acquire) & MADE_BIT != 0
    }

    /// Mark the row the word lies in made, every other part of it written: once, by its one maker,
    /// with release, the word's other bits kept.
    #[inline(always)]
    pub fn set_made(&self) {
        self.marks.fetch_add(MADE_BIT, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    fn marks_keep_apart<W: WordCell>() {
        let dial = FaceMarks::<W>::new(RowKind::Face, false);
        assert_eq!(dial.kind(), RowKind::Face);
        assert!(
            dial.walked_to() && !dial.rests(),
            "the dial role's row is walked, awake"
        );
        assert!(dial.turned());
        let free = FaceMarks::<W>::new(RowKind::Free, true);
        assert!(
            !free.walked_to() && free.rests(),
            "a row past it rests and holds no face"
        );
        assert!(!free.turned());
        free.set_kind(RowKind::Face);
        assert_eq!(free.kind(), RowKind::Face);
        assert!(
            free.rests(),
            "a face given to a row keeps its rest until it is woken"
        );
        assert!(!free.turned(), "and no pass turns it until then");
        free.set_rests(false);
        assert!(free.turned());
        assert_eq!(
            free.kind(),
            RowKind::Face,
            "a rest ended keeps the row's kind"
        );
        assert!(!free.rests());
        free.set_kind(RowKind::Free);
        assert!(!free.walked_to(), "a face that went leaves the row free");
        let group = FaceMarks::<W>::new(RowKind::Free, true);
        group.set_kind(RowKind::Group);
        assert_eq!(group.kind(), RowKind::Group);
        assert!(
            group.walked_to() && group.rests(),
            "a group's row is walked and rests"
        );
        assert!(group.turned(), "and is turned all the same");
        dial.set_rests(true);
        dial.set_kind(RowKind::Face);
        assert!(
            dial.rests() && dial.kind() == RowKind::Face,
            "a kind written keeps the rest"
        );
    }

    #[test]
    fn a_rows_kind_and_rest_are_written_apart_in_one_word() {
        marks_keep_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        marks_keep_apart::<core::sync::atomic::AtomicU64>();
    }

    fn made_mark_keeps_apart<W: WordCell>() {
        // The word of zero bytes: a row laid in zeroed memory, never made.
        let row = FaceMarks::<W>::new(RowKind::Free, false);
        assert!(
            !row.made() && !row.walked_to() && !row.rests(),
            "CONTROL: a zero word is a row unmade that holds nothing"
        );
        row.set_rests(true);
        assert!(
            !row.made(),
            "a rest written by the maker leaves the row unmade"
        );
        row.set_made();
        assert!(row.made(), "the maker's last write marks the row made");
        assert!(
            row.rests() && row.kind() == RowKind::Free,
            "the made mark leaves the rest and the kind"
        );
        row.set_kind(RowKind::Face);
        row.set_rests(false);
        assert!(row.made(), "every other mark keeps the made one");
        row.set_kind(RowKind::Free);
        assert!(row.made(), "a face let go of leaves its row made");
    }

    /// A row's made mark is a bit of its marks word apart from every other: a zero word reads
    /// unmade, and each other mark written before or after it leaves it. Turned red by a made bit
    /// that shares a bit with another mark (`MADE_BIT`), or by `set_made` storing the word whole.
    #[test]
    fn a_rows_made_mark_is_apart_from_its_other_marks() {
        made_mark_keeps_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        made_mark_keeps_apart::<core::sync::atomic::AtomicU64>();
    }
}
