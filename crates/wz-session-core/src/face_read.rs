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

/// The bits of the marks word that name the row's kind ([`RowKind::bits`]).
const KIND_BITS: u64 = RowKind::Face.bits() | RowKind::Group.bits();

/// The bit of the marks word a read sets on the table's first row when it found the session's send
/// lock held, for the lock's holder to wake the session's reader as it lets go
/// ([`FaceMarks::leave_send_tell`], [`FaceMarks::take_send_tell`]). Set and cleared by any
/// thread with no lock held, so every other write of the word is a read-modify-write.
const SEND_TELL_BIT: u64 = 0b1_0000;

// The tell lies in the same word as the table's other mark, apart from every bit of it.
const _: () = assert!(SEND_TELL_BIT & (OWES_PARTS_BIT | RESTS_BIT | KIND_BITS) == 0);

/// The bit of the marks word a read sets on the table's first row when it sorted input of a `udp/`
/// link off the socket the link shares with its port, for a row the pass's walk had passed
/// ([`FaceMarks::leave_sort_tell`], [`FaceMarks::take_sort_tell`]): the pass turns that row
/// before it ends. Set and cleared by any thread with no lock held, as the send lock's tell is.
const SORT_TELL_BIT: u64 = 0b100_0000;

// The tell lies in the same word as the table's other marks, apart from every bit of them.
const _: () =
    assert!(SORT_TELL_BIT & (SEND_TELL_BIT | OWES_PARTS_BIT | RESTS_BIT | KIND_BITS) == 0);

/// The bit of the marks word a read sets on the table's first row when it took a new source off the
/// socket a `udp/` link shares with its port, which the port's entries the reader's seat keeps
/// wait on no longer ([`FaceMarks::leave_port_tell`], [`FaceMarks::take_port_tell`]): the next
/// wait writes them anew. Set and cleared by any thread with no lock held, as the send lock's tell
/// is.
const PORT_TELL_BIT: u64 = 0b1000_0000;

// The tell lies in the same word as the table's other marks, apart from every bit of them.
const _: () = assert!(
    PORT_TELL_BIT
        & (SORT_TELL_BIT | SEND_TELL_BIT | OWES_PARTS_BIT | RESTS_BIT | KIND_BITS | MADE_BIT)
        == 0
);

/// The bit of the marks word set once the row it lies in is made whole ([`FaceMarks::made`]): a
/// row laid in zeroed memory reads its word zero, unmade and holding nothing, until its maker sets
/// it, so a table whose rows lie in such memory keeps no column of its own saying which are made.
const MADE_BIT: u64 = 0b10_0000;

// Every other mark keeps its bits apart from the made bit.
const _: () = assert!(
    MADE_BIT & (SORT_TELL_BIT | SEND_TELL_BIT | OWES_PARTS_BIT | RESTS_BIT | KIND_BITS) == 0
);

/// The marks a walk of a table of faces reads off each row with no lock held: the row's kind and
/// whether its face rests (a face the read passes over: no pump, no dial, no life to look at, no
/// chain staged), in one word written under the session's lock, which every change of a row's face
/// or rest is made under, so its writers come one at a time. A read sets the send lock's tell beside
/// them with no lock held ([`SEND_TELL_BIT`]), so they write the bits they change by
/// read-modify-write and never store the word whole. When a face that does not rest is looked at is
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

    /// Set or clear `bit`, a bit only writers under the session's lock change: by
    /// read-modify-write, so a bit another thread sets meanwhile stays.
    #[inline(always)]
    fn set_bit(&self, bit: u64, on: bool) {
        let set = self.marks.load(Ordering::Acquire) & bit != 0;
        if on && !set {
            self.marks.fetch_add(bit, Ordering::AcqRel);
        } else if !on && set {
            self.marks.fetch_sub(bit, Ordering::AcqRel);
        }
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
        self.set_bit(OWES_PARTS_BIT, owes);
    }

    /// Leave the session's send lock a tell, on the table's first row: a read found the lock held
    /// and returns. With no lock held; `SeqCst`, as the read's next try of the lock is ordered
    /// after it by a fence of its own.
    pub fn leave_send_tell(&self) {
        self.leave_tell(SEND_TELL_BIT);
    }

    /// Take the send lock's tell off the table's first row: whether this call cleared it, which
    /// one caller alone does for each tell left. One load where none is left.
    #[inline(always)]
    pub fn take_send_tell(&self) -> bool {
        self.take_tell(SEND_TELL_BIT)
    }

    /// Leave a tell on the table's first row that a read sorted input of a `udp/` link for a row
    /// the pass's walk had passed ([`SORT_TELL_BIT`]). With no lock held.
    pub fn leave_sort_tell(&self) {
        self.leave_tell(SORT_TELL_BIT);
    }

    /// Whether a tell of input sorted behind the pass's walk is left on the table's first row, the
    /// tell kept.
    #[inline(always)]
    pub fn sort_told(&self) -> bool {
        self.marks.load(Ordering::Acquire) & SORT_TELL_BIT != 0
    }

    /// Take the tell of input sorted behind the pass's walk off the table's first row: whether
    /// this call cleared it. One load where none is left.
    #[inline(always)]
    pub fn take_sort_tell(&self) -> bool {
        self.take_tell(SORT_TELL_BIT)
    }

    /// Leave a tell on the table's first row that a read took a new source off a `udp/` port's
    /// socket ([`PORT_TELL_BIT`]). With no lock held.
    pub fn leave_port_tell(&self) {
        self.leave_tell(PORT_TELL_BIT);
    }

    /// Whether a tell of a new source taken off a port's socket is left on the table's first row,
    /// the tell kept.
    #[inline(always)]
    pub fn port_told(&self) -> bool {
        self.marks.load(Ordering::Acquire) & PORT_TELL_BIT != 0
    }

    /// Take the tell of a new source taken off a port's socket off the table's first row: whether
    /// this call cleared it. One load where none is left.
    #[inline(always)]
    pub fn take_port_tell(&self) -> bool {
        self.take_tell(PORT_TELL_BIT)
    }

    /// Set `bit`, a tell any thread leaves with no lock held, the word's other bits kept.
    #[inline(always)]
    fn leave_tell(&self, bit: u64) {
        // A tell already left is not written again, so readers of the word keep its line.
        if self.marks.load(Ordering::SeqCst) & bit == 0 {
            self.marks.fetch_or(bit, Ordering::SeqCst);
        }
    }

    /// Take the tell `bit`: whether this call cleared it. One load where none is left.
    #[inline(always)]
    fn take_tell(&self, bit: u64) -> bool {
        self.marks.load(Ordering::SeqCst) & bit != 0
            && self.marks.fetch_and(!bit, Ordering::SeqCst) & bit != 0
    }

    /// Mark whether the row's face rests, its kind kept. Under the session's lock.
    #[inline(always)]
    pub fn set_rests(&self, rests: bool) {
        self.set_bit(RESTS_BIT, rests);
    }

    /// Whether the row the word lies in was made whole ([`MADE_BIT`]): with acquire, so a reader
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
        assert!(!dial.take_send_tell(), "no tell is left on a new table");
        dial.leave_send_tell();
        dial.leave_send_tell();
        assert!(
            dial.rests() && dial.kind() == RowKind::Face && !dial.owes_parts(),
            "a tell leaves the row's marks as they are"
        );
        dial.set_kind(RowKind::Group);
        dial.set_kind(RowKind::Face);
        dial.set_rests(false);
        dial.set_owes_parts(true);
        assert!(
            dial.take_send_tell(),
            "the marks written beside the tell keep it"
        );
        assert!(!dial.take_send_tell(), "a tell is taken once");
        assert!(
            dial.owes_parts() && !dial.rests() && dial.kind() == RowKind::Face,
            "the take leaves the row's marks"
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
        row.set_owes_parts(true);
        row.leave_send_tell();
        assert!(
            row.made() && row.take_send_tell() && row.owes_parts(),
            "every other mark keeps the made one"
        );
        row.set_kind(RowKind::Free);
        assert!(row.made(), "a face let go of leaves its row made");
    }

    fn sort_tell_keeps_apart<W: WordCell>() {
        let dial = FaceMarks::<W>::new(RowKind::Face, true);
        assert!(!dial.take_sort_tell(), "no sort is told on a new table");
        dial.leave_sort_tell();
        dial.leave_sort_tell();
        assert!(dial.sort_told(), "a tell left is told");
        assert!(dial.sort_told(), "a look at the tell keeps it");
        assert!(
            !dial.take_send_tell(),
            "a sort's tell is not the send lock's"
        );
        dial.leave_send_tell();
        dial.set_owes_parts(true);
        dial.set_rests(false);
        assert!(
            dial.take_sort_tell(),
            "the marks and the tell written beside it keep it"
        );
        assert!(!dial.take_sort_tell(), "a sort's tell is taken once");
        assert!(!dial.sort_told(), "a tell taken is no longer told");
        assert!(
            dial.take_send_tell()
                && dial.owes_parts()
                && !dial.rests()
                && dial.kind() == RowKind::Face,
            "the take leaves the send lock's tell and the row's marks"
        );
    }

    /// The tell of input sorted behind a pass's walk is a bit of the table's first row apart from
    /// the send lock's tell and the row's marks, left twice and taken once. Turned red by a sort
    /// tell that shares a bit with another mark (`SORT_TELL_BIT`), or a take that clears the word.
    #[test]
    fn a_sorts_tell_is_apart_from_the_send_tell_and_the_rows_marks() {
        sort_tell_keeps_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        sort_tell_keeps_apart::<core::sync::atomic::AtomicU64>();
    }

    fn port_tell_keeps_apart<W: WordCell>() {
        let dial = FaceMarks::<W>::new(RowKind::Face, true);
        assert!(!dial.port_told(), "no port is told on a new table");
        dial.leave_port_tell();
        dial.leave_port_tell();
        assert!(dial.port_told(), "a tell left is told");
        assert!(dial.port_told(), "a look at the tell keeps it");
        assert!(
            !dial.sort_told() && !dial.take_send_tell(),
            "a port's tell is neither a sort's nor the send lock's"
        );
        dial.leave_sort_tell();
        dial.set_owes_parts(true);
        dial.set_rests(false);
        dial.set_made();
        assert!(
            dial.take_port_tell(),
            "the marks and the tells written beside it keep it"
        );
        assert!(!dial.take_port_tell(), "a port's tell is taken once");
        assert!(!dial.port_told(), "a tell taken is no longer told");
        assert!(
            dial.take_sort_tell()
                && dial.owes_parts()
                && !dial.rests()
                && dial.made()
                && dial.kind() == RowKind::Face,
            "the take leaves the sort's tell and the row's marks"
        );
    }

    /// The tell of a new source a read took off a port's socket is a bit of the table's first row
    /// apart from the other tells and the row's marks, left twice and taken once. Turned red by a
    /// port tell that shares a bit with another mark (`PORT_TELL_BIT`), or a take that clears the
    /// word.
    #[test]
    fn a_ports_tell_is_apart_from_the_other_tells_and_the_rows_marks() {
        port_tell_keeps_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        port_tell_keeps_apart::<core::sync::atomic::AtomicU64>();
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
