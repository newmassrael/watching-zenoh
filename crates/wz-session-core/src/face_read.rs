// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The read half of a face's row: the columns the read of a face keeps under the face's own read
//! slot, apart from the session's lock, and that the reads of the other faces look at with no lock
//! held. Each column is one word of the row ([`WordCell`]: an atomic where reads run on several
//! threads, a cell where one thread makes them all), written by the one holder of its fact and
//! read with a load, so no copy of any of them is kept anywhere else: a read of several faces
//! waits on the rows themselves.
//!
//! - [`FaceDue`]: when the face's life and its pump are next due. Every face has it; a read
//!   waits for the earliest of them.
//! - [`FaceMarks`]: what a walk of many rows reads to pass a row over: whether the row holds a
//!   face or a group's session ([`RowKind`]), whether the face rests, and until when its last look
//!   found it quiet. A table of one face, the dial role's, has nothing to pass over and keeps none.
//!
//! The session half of the row (its number, its life, its peer's tables) is
//! `crate::face_row`'s, under the session's lock.
//!
//! The walk of the face's read (`FaceRead::walk`) is the one body every read of a face steps its
//! receive through, each record it reads handed to the session by one hand (`RecordHand`).

use core::sync::atomic::Ordering;

use crate::runtime_cell::WordCell;

#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
mod walk;
#[cfg(all(feature = "storage-profile", feature = "session-unicast"))]
pub use walk::{FaceRead, FaceRx, HandSink, ReadInput, RecordHand, Walked};

/// When a face is next due, on the session's clock in microseconds: by its life (the link's
/// dial, handshake, departure and backoff, which a look at the life moves) and by its pump (the
/// link's lease, keep-alive and batch deadlines, which a step of the pump moves). `u64::MAX` is
/// never. Written by the holder of the face's read slot, read by any reader.
pub struct FaceDue<W> {
    life_us: W,
    pump_us: W,
}

impl<W: WordCell> FaceDue<W> {
    /// A face due at no time: no life to look at, no pump written.
    pub fn never() -> Self {
        Self {
            life_us: W::new(u64::MAX),
            pump_us: W::new(u64::MAX),
        }
    }

    /// When the face's life is next to be looked at.
    #[inline(always)]
    pub fn life_us(&self) -> u64 {
        self.life_us.load(Ordering::Relaxed)
    }

    /// Have the face's life looked at no later than `due_us`.
    #[inline(always)]
    pub fn set_life_us(&self, due_us: u64) {
        self.life_us.store(due_us, Ordering::Relaxed);
    }

    /// When the face's pump is next due: 0 for a pump not stepped yet.
    #[inline(always)]
    pub fn pump_us(&self) -> u64 {
        self.pump_us.load(Ordering::Relaxed)
    }

    /// Have the face's pump stepped no later than `due_us`.
    #[inline(always)]
    pub fn set_pump_us(&self, due_us: u64) {
        self.pump_us.store(due_us, Ordering::Relaxed);
    }

    /// Have the face's pump stepped no later than `due_us`, an earlier due the word holds kept:
    /// what a sender on another thread that made the pump due writes, beside the holder of the
    /// read slot, which writes the due a step leaves (`Self::set_pump_us`).
    pub fn lower_pump_us(&self, due_us: u64) {
        let mut held = self.pump_us.load(Ordering::Relaxed);
        while due_us < held {
            match self
                .pump_us
                .compare_exchange(held, due_us, Ordering::Relaxed, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(now) => held = now,
            }
        }
    }

    /// When the face is next due by its life or its pump: the earlier of the two.
    #[inline(always)]
    pub fn earliest_us(&self) -> u64 {
        self.life_us().min(self.pump_us())
    }
}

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

    /// The kind the marks word `word` holds.
    const fn of_bits(word: u64) -> Self {
        match word & KIND_BITS {
            1 => Self::Face,
            2 => Self::Group,
            _ => Self::Free,
        }
    }
}

/// The bits of the marks word the row's kind lies in.
const KIND_BITS: u64 = 0b11;
/// The bit of the marks word set while the face rests.
const RESTS_BIT: u64 = 0b100;
/// The quiet word of a face not found quiet: no reading of the clock is before it.
const NOT_QUIET: u64 = 0;

/// The marks a walk of a table of faces reads off each row with no lock held: the row's kind and
/// whether its face rests (a quiet face the read passes over while it turns another: no pump, no
/// dial, no life to look at, no chain staged), in one word written under the session's lock, which
/// every change of a row's face or rest is made under, so its writers come one at a time; and until
/// when the face's last look found it quiet (its link up, nothing owed), in a word of its own
/// written by the holder of the face's read slot.
pub struct FaceMarks<W> {
    marks: W,
    quiet_until_us: W,
}

impl<W: WordCell> FaceMarks<W> {
    /// The marks of a row holding `kind`, resting or not, not found quiet.
    pub fn new(kind: RowKind, rests: bool) -> Self {
        Self {
            marks: W::new(Self::word(kind, rests)),
            quiet_until_us: W::new(NOT_QUIET),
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

    /// Mark the row as holding `kind`, its rest kept. Under the session's lock.
    #[inline(always)]
    pub fn set_kind(&self, kind: RowKind) {
        let rests = self.rests();
        self.marks.store(Self::word(kind, rests), Ordering::Release);
    }

    /// Mark whether the row's face rests, its kind kept. Under the session's lock.
    #[inline(always)]
    pub fn set_rests(&self, rests: bool) {
        let kind = self.kind();
        self.marks.store(Self::word(kind, rests), Ordering::Release);
    }

    /// Until when the face's last look found it quiet, on the session's clock in microseconds;
    /// `None` where it did not.
    #[inline(always)]
    pub fn quiet_until_us(&self) -> Option<u64> {
        let until_us = self.quiet_until_us.load(Ordering::Acquire);
        (until_us != NOT_QUIET).then_some(until_us)
    }

    /// Show what the face's look found of its steps with no look: until `until_us`, or none. A
    /// quiet until 0 is none, no reading of the clock coming before it. By the holder of the
    /// face's read slot.
    #[inline(always)]
    pub fn mark_quiet(&self, until_us: Option<u64>) {
        self.quiet_until_us
            .store(until_us.unwrap_or(NOT_QUIET), Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::cell::Cell;

    fn due_moves<W: WordCell>() {
        let due = FaceDue::<W>::never();
        assert_eq!(due.earliest_us(), u64::MAX, "a face never due");
        due.set_pump_us(0);
        assert_eq!(
            due.earliest_us(),
            0,
            "a pump not stepped yet is due at once"
        );
        due.set_pump_us(700);
        due.set_life_us(500);
        assert_eq!(due.earliest_us(), 500, "the life's due where it is earlier");
        assert_eq!((due.life_us(), due.pump_us()), (500, 700));
        due.set_life_us(u64::MAX);
        assert_eq!(
            due.earliest_us(),
            700,
            "the pump's due once the life is due at no time"
        );
    }

    fn lowered_due_keeps_the_earlier<W: WordCell>() {
        let due = FaceDue::<W>::never();
        due.lower_pump_us(500);
        assert_eq!(due.pump_us(), 500, "a due lowered from never");
        due.lower_pump_us(700);
        assert_eq!(due.pump_us(), 500, "a later due leaves the earlier one");
        due.set_pump_us(900);
        due.lower_pump_us(800);
        assert_eq!(
            due.pump_us(),
            800,
            "an earlier due than the step left is kept"
        );
    }

    /// A due another thread lowers keeps whichever is earlier, the word's or its own. Turned red
    /// by a lowering that stores its due whatever the word held (`FaceDue::lower_pump_us`).
    #[test]
    fn a_lowered_pump_due_keeps_the_earlier() {
        lowered_due_keeps_the_earlier::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        lowered_due_keeps_the_earlier::<core::sync::atomic::AtomicU64>();
    }

    #[test]
    fn a_faces_due_is_the_earlier_of_its_life_and_its_pump() {
        due_moves::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        due_moves::<core::sync::atomic::AtomicU64>();
    }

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
    }

    #[test]
    fn a_rows_kind_and_rest_are_written_apart_in_one_word() {
        marks_keep_apart::<Cell<u64>>();
        #[cfg(target_has_atomic = "64")]
        marks_keep_apart::<core::sync::atomic::AtomicU64>();
    }

    #[test]
    fn a_quiet_mark_holds_its_deadline_until_it_is_cleared() {
        let marks = FaceMarks::<Cell<u64>>::new(RowKind::Face, false);
        assert_eq!(
            marks.quiet_until_us(),
            None,
            "a face not looked at is not quiet"
        );
        marks.mark_quiet(Some(1_500));
        assert_eq!(marks.quiet_until_us(), Some(1_500));
        assert!(!marks.rests(), "the quiet mark leaves the rest alone");
        marks.mark_quiet(None);
        assert_eq!(
            marks.quiet_until_us(),
            None,
            "a step that ended the link clears it"
        );
        marks.mark_quiet(Some(0));
        assert_eq!(marks.quiet_until_us(), None, "a quiet until 0 is none");
    }
}
