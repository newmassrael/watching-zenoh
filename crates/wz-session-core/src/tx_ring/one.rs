// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The book of a ring that holds one record ([`super::RING_RECORDS`]): the batch the session writes
//! and its link then writes out, reserved again once the link wrote the whole of it.

use super::{Reservation, State};

/// The ring's one record, at the front of its bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Book {
    room: usize,
    /// What the writer marked the record with as it published it.
    mark: u8,
    state: State,
    /// How many wire bytes of the record the reader has taken, the record published.
    part: usize,
}

impl Book {
    /// No record held.
    pub(super) const EMPTY: Self = Self {
        room: 0,
        mark: 0,
        state: State::Gone,
        part: 0,
    };

    /// Whether no record waits for the reader.
    pub(super) fn none_published(&self) -> bool {
        !matches!(self.state, State::Published { .. })
    }

    /// Whether the record is the writer's.
    pub(super) fn any_reserved(&self) -> bool {
        self.state == State::Reserved
    }

    /// Where a record of `need` bytes goes in a ring of `len`: its front, once the record is gone.
    pub(super) fn place(&self, len: usize, need: usize) -> Option<usize> {
        (need <= len && self.state == State::Gone).then_some(0)
    }

    /// Reserve the record, `want` bytes: its place among the ring's records, and where it starts.
    pub(super) fn reserve(&mut self, len: usize, want: usize) -> Option<(usize, usize)> {
        let at = self.place(len, want)?;
        self.room = want;
        self.state = State::Reserved;
        Some((0, at))
    }

    /// Where the reserved record starts, and its bytes; the one place `index` names.
    pub(super) fn reserved(&self, _index: usize) -> Option<(usize, usize)> {
        self.any_reserved().then_some((0, self.room))
    }

    /// Whether `reservation` is the record's.
    pub(super) fn holds(&self, reservation: &Reservation) -> bool {
        self.any_reserved() && reservation.room == self.room
    }

    /// Whether `reservation` is the record's, which nothing waits before.
    pub(super) fn leads(&self, reservation: &Reservation) -> bool {
        self.holds(reservation)
    }

    /// The published record: the wire bytes the reader has not taken, how many it has, and the
    /// mark.
    pub(super) fn first(&self) -> Option<(usize, usize, usize, u8)> {
        match self.state {
            State::Published { from, end } => {
                Some((from.saturating_add(self.part), end, self.part, self.mark))
            }
            _ => None,
        }
    }

    /// Publish `reservation`'s wire bytes `from .. end`: how many.
    pub(super) fn publish(
        &mut self,
        reservation: &Reservation,
        from: usize,
        end: usize,
        mark: u8,
    ) -> usize {
        if !self.holds(reservation) {
            return 0;
        }
        self.hand_over(from, end, mark);
        end.saturating_sub(from)
    }

    /// The reserved record becomes its wire bytes `from .. end`, the reader's to take; none of
    /// them, and it is gone.
    pub(super) fn hand_over(&mut self, from: usize, end: usize, mark: u8) {
        self.part = 0;
        self.mark = mark;
        self.state = if from < end {
            State::Published { from, end }
        } else {
            State::Gone
        };
    }

    /// Let the record go.
    pub(super) fn let_go(&mut self) {
        self.state = State::Gone;
    }

    /// Let `reservation`'s record go.
    pub(super) fn forget(&mut self, reservation: &Reservation) {
        if self.holds(reservation) {
            self.let_go();
        }
    }

    /// The reader took `taken` more bytes of the published record, `whole` where that is the rest.
    pub(super) fn took(&mut self, taken: usize, whole: bool) {
        if whole {
            self.let_go();
        } else {
            self.part = self.part.saturating_add(taken);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Book, Reservation};

    fn held(room: usize) -> Reservation {
        Reservation {
            ring: 0,
            index: 0,
            at: 0,
            room,
        }
    }

    /// The one record is the writer's until it is handed over and the reader's until it took the
    /// whole of it: nothing else is reserved in either, and the part taken leaves first. Turned
    /// red by a `Book::place` that answers while the record is held, or by `Book::took` that gives
    /// back a record taken in part.
    #[test]
    fn the_one_record_is_the_writers_then_the_readers_then_free() {
        let mut book = Book::EMPTY;
        assert_eq!(book.place(8, 9), None, "longer than the ring");
        assert_eq!(book.reserve(8, 8), Some((0, 0)));
        assert!(book.any_reserved() && book.none_published());
        assert_eq!(book.reserved(0), Some((0, 8)));
        assert_eq!(book.place(8, 1), None, "the writer's");
        assert_eq!(book.first(), None, "nothing for the reader yet");
        assert!(book.holds(&held(8)) && book.leads(&held(8)));
        assert_eq!(book.publish(&held(8), 2, 7, 3), 5);
        assert!(!book.any_reserved() && !book.none_published());
        assert_eq!(book.place(8, 1), None, "the reader's");
        assert_eq!(book.first(), Some((2, 7, 0, 3)));
        book.took(2, false);
        assert_eq!(book.first(), Some((4, 7, 2, 3)), "the rest, first");
        book.took(3, true);
        assert_eq!(book.first(), None);
        assert_eq!(book.place(8, 8), Some(0), "free");
    }

    /// A record let go, or handed over with none of its bytes left, is free; a reservation that is
    /// no longer the record's publishes and lets go of nothing. Turned red by `Book::hand_over`
    /// publishing an empty record, or by a `Book::publish` that does not ask `Book::holds`.
    #[test]
    fn a_record_with_nothing_left_is_free() {
        let mut book = Book::EMPTY;
        assert_eq!(book.publish(&held(4), 0, 4, 0), 0, "never reserved");
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        book.forget(&held(5));
        assert!(book.any_reserved(), "another reservation's");
        book.forget(&held(4));
        assert_eq!(book.place(8, 8), Some(0));
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        book.hand_over(4, 4, 0);
        assert_eq!(book.place(8, 8), Some(0));
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        book.hand_over(1, 4, 0);
        assert_eq!(book.first(), Some((1, 4, 0, 0)));
    }
}
