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
//!   (`crate::session_timers::RowTimers`), which a read waits for through their one bound.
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
mod walk;
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub use walk::HandedRx;
#[cfg(all(
    feature = "storage-profile",
    any(feature = "session-unicast", feature = "session-multicast")
))]
pub use walk::{FaceRead, FaceRx, ReadInput, ThroughInput, Walked};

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

/// The bit of the marks word set while a row of the table owes the parts of a link it lost to the
/// send place of another row's face ([`FaceMarks::owes_parts`]). The table's first row, which
/// every table holds for its life, carries it for the whole table, so the session reads one word
/// to know whether any row does; no other row's word holds it.
const OWES_PARTS_BIT: u64 = 0b1000;

// The table's mark lies in a word every row has already, apart from the bits of a row's own marks.
const _: () =
    assert!(OWES_PARTS_BIT & (RESTS_BIT | RowKind::Face.bits() | RowKind::Group.bits()) == 0);

/// The marks a walk of a table of faces reads off each row with no lock held: the row's kind and
/// whether its face rests (a face the read passes over: no pump, no dial, no life to look at, no
/// chain staged), in one word written under the session's lock, which every change of a row's face
/// or rest is made under, so its writers come one at a time. When a face that does not rest is
/// looked at is its life's entry of the session's timers, not a mark.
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

    /// Whether the row's face rests.
    #[inline(always)]
    pub fn rests(&self) -> bool {
        self.marks.load(Ordering::Acquire) & RESTS_BIT != 0
    }

    /// Mark the row as holding `kind`, its rest and the table's mark kept. Under the session's
    /// lock.
    #[inline(always)]
    pub fn set_kind(&self, kind: RowKind) {
        let kept = self.marks.load(Ordering::Acquire) & (RESTS_BIT | OWES_PARTS_BIT);
        self.marks.store(kind.bits() | kept, Ordering::Release);
    }

    /// Whether a row of the table owes the parts of a link it lost to another row's send place,
    /// read off the table's first row ([`OWES_PARTS_BIT`]).
    #[inline(always)]
    pub fn owes_parts(&self) -> bool {
        self.marks.load(Ordering::Acquire) & OWES_PARTS_BIT != 0
    }

    /// Mark on the table's first row whether a row of the table owes the parts of a link it lost
    /// to another row's send place, the row's kind and rest kept. Under the session's lock.
    pub fn set_owes_parts(&self, owes: bool) {
        let word = self.marks.load(Ordering::Acquire);
        let word = if owes {
            word | OWES_PARTS_BIT
        } else {
            word & !OWES_PARTS_BIT
        };
        self.marks.store(word, Ordering::Release);
    }

    /// Mark whether the row's face rests, its kind kept. Under the session's lock.
    #[inline(always)]
    pub fn set_rests(&self, rests: bool) {
        let word = self.marks.load(Ordering::Acquire);
        let word = if rests {
            word | RESTS_BIT
        } else {
            word & !RESTS_BIT
        };
        self.marks.store(word, Ordering::Release);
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
        let free = FaceMarks::<W>::new(RowKind::Free, true);
        assert!(
            !free.walked_to() && free.rests(),
            "a row past it rests and holds no face"
        );
        free.set_kind(RowKind::Face);
        assert_eq!(free.kind(), RowKind::Face);
        assert!(
            free.rests(),
            "a face given to a row keeps its rest until it is woken"
        );
        free.set_rests(false);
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
        assert!(!dial.owes_parts(), "no row of a new table owes parts");
        dial.set_owes_parts(true);
        assert!(dial.owes_parts());
        assert_eq!(
            dial.kind(),
            RowKind::Face,
            "the table's mark leaves the first row's kind"
        );
        assert!(dial.walked_to() && !dial.rests());
        dial.set_rests(true);
        dial.set_kind(RowKind::Face);
        assert!(
            dial.owes_parts() && dial.rests(),
            "a rest and a kind written keep the table's mark"
        );
        dial.set_owes_parts(false);
        assert!(!dial.owes_parts());
        assert!(
            dial.rests() && dial.kind() == RowKind::Face,
            "the mark let go of keeps the rest and the kind"
        );
    }

    #[test]
    fn a_rows_kind_and_rest_are_written_apart_in_one_word() {
        marks_keep_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        marks_keep_apart::<core::sync::atomic::AtomicU64>();
    }
}
