// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The book of a ring's records: `R` places, the ring's [`RING_RECORDS`](super::RING_RECORDS). A
//! ring of one place is the same book, its one record the oldest and the newest, and every
//! question of it folds to that one record where `R` is one.

use super::{Reservation, State};

/// A record's place: `room` bytes from `at`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    at: usize,
    room: usize,
    /// What the writer marked the record with as it published it ([`TxRing::publish_marked`]).
    mark: u8,
    state: State,
}

impl Record {
    const NONE: Self = Self {
        at: 0,
        room: 0,
        mark: 0,
        state: State::Gone,
    };
}

/// The records of the ring, oldest first, in a circle of `R` places. Settled at every
/// take of the hold: the oldest and the newest record are not gone, as each change that leaves a
/// record gone settles the book before it lets the hold go (`Book::forget`, `Book::took`,
/// `Book::hand_back`), so a question of the book reads it as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Book<const R: usize> {
    records: [Record; R],
    /// The place of the oldest record, always below `R`.
    first: usize,
    count: usize,
    /// How many wire bytes of the first record the reader has taken.
    part: usize,
}

impl<const R: usize> Book<R> {
    /// No record held.
    pub(super) const EMPTY: Self = Self {
        records: [Record::NONE; R],
        first: 0,
        count: 0,
        part: 0,
    };

    // A book of one place is the ring of one batch, the form every image of one write buffer
    // builds: each question below answers it from constants where its place, its oldest record and
    // where that record starts can only be the first, so the compiler folds the book to the one
    // record it is, with no walk and no bounds to check.

    /// `at` steps on from `from` round the circle of `R` places, `from` below it and `at` at most
    /// it: a subtraction where a remainder would divide. Always the one place of a book of one.
    fn round(from: usize, at: usize) -> usize {
        if R == 1 {
            return 0;
        }
        let place = from.wrapping_add(at);
        if place >= R {
            place.wrapping_sub(R)
        } else {
            place
        }
    }

    /// The place of the oldest record.
    fn oldest(&self) -> usize {
        if R == 1 {
            0
        } else {
            self.first
        }
    }

    /// Where `record` starts: at the front, in a book of one place.
    fn start(record: &Record) -> usize {
        if R == 1 {
            0
        } else {
            record.at
        }
    }

    /// The place of the record `nth` from the oldest, `nth` at most `R`.
    fn index(&self, nth: usize) -> usize {
        Self::round(self.oldest(), nth)
    }

    /// The record at place `index`, where it holds one now.
    fn live(&self, index: usize) -> Option<&Record> {
        let record = self.records.get(index)?;
        (Self::round(index, R.wrapping_sub(self.oldest())) < self.count).then_some(record)
    }

    /// The record `nth` from the oldest, where there is one.
    fn nth(&self, nth: usize) -> Option<&Record> {
        if nth >= self.count {
            return None;
        }
        self.records.get(self.index(nth))
    }

    /// Whether the record `nth` from the oldest is gone.
    fn gone(&self, nth: usize) -> bool {
        self.nth(nth)
            .is_some_and(|record| record.state == State::Gone)
    }

    /// Records whose bytes nothing reads any more give them back: from the oldest end, and from
    /// the newest, which nothing lies behind. Each end gives back at most every place.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    fn settle(&mut self) {
        for _ in 0..R {
            if !self.gone(0) {
                break;
            }
            self.first = self.index(1);
            self.count = self.count.wrapping_sub(1);
            self.part = 0;
        }
        for _ in 0..R {
            if !self.gone(self.count.wrapping_sub(1)) {
                break;
            }
            self.count = self.count.wrapping_sub(1);
        }
        if self.count == 0 {
            self.first = 0;
            self.part = 0;
        }
    }

    /// Where a record of `need` bytes starts in a ring of `len` bytes: behind the newest record
    /// where the bytes there hold it, at the front where they do not and the front holds it before
    /// the oldest record; at the front of an empty ring; `None` otherwise, and where every place
    /// of the book holds a record.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn place(&self, len: usize, need: usize) -> Option<usize> {
        if need > len || self.count >= R {
            return None;
        }
        let (Some(oldest), Some(newest)) = (self.nth(0), self.nth(self.count.wrapping_sub(1)))
        else {
            return Some(0);
        };
        let tail = Self::start(oldest);
        let head = Self::start(newest).checked_add(newest.room)?;
        if Self::start(newest) >= tail {
            if len.checked_sub(head)? >= need {
                Some(head)
            } else {
                (need <= tail).then_some(0)
            }
        } else {
            (tail.checked_sub(head)? >= need).then_some(head)
        }
    }

    /// Whether the book has a free place for each of `records` more records.
    pub(super) fn has_places(&self, records: usize) -> bool {
        self.count.saturating_add(records) <= R
    }

    /// Whether a record in `state` is in the book.
    fn any(&self, state: impl Fn(&State) -> bool) -> bool {
        (0..R).any(|nth| self.nth(nth).is_some_and(|record| state(&record.state)))
    }

    /// Whether no record is published, waiting for the reader.
    pub(super) fn none_published(&self) -> bool {
        !self.any(|state| matches!(state, State::Published { .. }))
    }

    /// Whether the writer holds a reserved record.
    pub(super) fn any_reserved(&self) -> bool {
        self.any(|state| *state == State::Reserved)
    }

    /// Book a record of `want` bytes in a ring of `len`: its place and where it starts.
    pub(super) fn reserve(&mut self, len: usize, want: usize) -> Option<(usize, usize)> {
        let at = self.place(len, want)?;
        let index = self.index(self.count);
        *self.records.get_mut(index)? = Record {
            at,
            room: want,
            mark: 0,
            state: State::Reserved,
        };
        self.count = self.count.wrapping_add(1);
        Some((index, at))
    }

    /// Where the reserved record at place `index` starts and how long it is.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn reserved(&self, index: usize) -> Option<(usize, usize)> {
        self.live(index)
            .filter(|record| record.state == State::Reserved)
            .map(|record| (Self::start(record), record.room))
    }

    /// Where the reserved record at place `index` starts, how long it is and whether it is the
    /// oldest record: a record that leads while it is reserved leads until it is published, as only
    /// the records before it could take that from it. The one record of a book of one leads.
    pub(super) fn lead_reserved(&self, index: usize) -> Option<(usize, usize, bool)> {
        let (at, room) = self.reserved(index)?;
        Some((at, room, R == 1 || self.oldest() == index))
    }

    /// `reservation`, the oldest record, written through as the wire bytes `from .. end` of which
    /// the stream took `taken`: gone where it took them all, and published marked `mark` with
    /// those taken counted as the reader's otherwise. Whether a published record is owed after it.
    pub(super) fn hand_back(
        &mut self,
        reservation: &Reservation,
        from: usize,
        end: usize,
        mark: u8,
        taken: usize,
    ) -> bool {
        if self.leads(reservation) {
            if taken >= end.saturating_sub(from) {
                if let Some(record) = self.records.get_mut(reservation.index) {
                    record.state = State::Gone;
                }
                self.part = 0;
                self.settle();
            } else if self.publish(reservation, from, end, mark) != 0 {
                self.part = taken;
            }
        }
        self.first().is_some()
    }

    /// Whether `reservation` names a record the writer holds.
    pub(super) fn holds(&self, reservation: &Reservation) -> bool {
        self.reserved(reservation.index) == Some((reservation.at, reservation.room))
    }

    /// Whether `reservation` is the oldest record.
    pub(super) fn leads(&self, reservation: &Reservation) -> bool {
        self.count > 0 && self.oldest() == reservation.index && self.holds(reservation)
    }

    /// Where what is left of the oldest record's wire bytes lies, how many of them the reader has
    /// taken and its mark, where it is published.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn first(&self) -> Option<(usize, usize, usize, u8)> {
        let part = self.part;
        let record = self.nth(0)?;
        match record.state {
            State::Published { from, end } => Some((
                Self::start(record)
                    .saturating_add(from)
                    .saturating_add(part),
                Self::start(record).saturating_add(end),
                part,
                record.mark,
            )),
            _ => None,
        }
    }

    /// `reservation` published as the wire bytes `from .. end`, marked `mark`: the bytes
    /// published, none for a reservation the writer does not hold.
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
        let newest = self.index(self.count.wrapping_sub(1)) == reservation.index;
        if let Some(record) = self.records.get_mut(reservation.index) {
            record.state = State::Published { from, end };
            record.mark = mark;
            if newest {
                record.room = end;
            }
        }
        end.saturating_sub(from)
    }

    /// The record of `reservation` is gone, where the writer holds it.
    pub(super) fn forget(&mut self, reservation: &Reservation) {
        if !self.holds(reservation) {
            return;
        }
        if let Some(record) = self.records.get_mut(reservation.index) {
            record.state = State::Gone;
        }
        self.settle();
    }

    /// Where what is left of each published record lies, from the oldest on, into `run`: the
    /// records gone among them (sent out of their turn) passed over, up to the first that is not
    /// published or gone. How many spans were written.
    pub(super) fn published_run(&self, run: &mut [(usize, usize); R]) -> usize {
        let mut part = self.part;
        let mut spans = 0;
        for nth in 0..R {
            let Some(record) = self.nth(nth) else {
                break;
            };
            let State::Published { from, end } = record.state else {
                if record.state == State::Gone {
                    continue;
                }
                break;
            };
            let Some(span) = run.get_mut(spans) else {
                break;
            };
            *span = (
                Self::start(record)
                    .saturating_add(from)
                    .saturating_add(part),
                Self::start(record).saturating_add(end),
            );
            part = 0;
            spans = spans.saturating_add(1);
        }
        spans
    }

    /// The reader took `taken` bytes of the run [`Self::published_run`] answered, from the
    /// oldest record on: each record whose rest they cover is taken whole, and the one they end
    /// inside keeps the rest first.
    pub(super) fn took_run(&mut self, mut taken: usize) {
        for _ in 0..R {
            if taken == 0 {
                return;
            }
            let Some((from, to, _, _)) = self.first() else {
                return;
            };
            let rest = to.saturating_sub(from);
            if taken < rest {
                self.took(taken, false);
                return;
            }
            self.took(rest, true);
            taken = taken.saturating_sub(rest);
        }
    }

    /// The reader took `taken` more bytes of the oldest record, `whole` where that is the rest.
    pub(super) fn took(&mut self, taken: usize, whole: bool) {
        if whole {
            let oldest = self.oldest();
            if let Some(record) = self.records.get_mut(oldest) {
                record.state = State::Gone;
            }
            self.part = 0;
        } else {
            self.part = self.part.saturating_add(taken);
        }
        self.settle();
    }
}

#[cfg(test)]
mod tests {
    use super::{Book, Reservation};

    /// A book of one place: the ring of one batch.
    type One = Book<1>;

    fn held(room: usize) -> Reservation {
        Reservation {
            ring: 0,
            index: 0,
            at: 0,
            room,
        }
    }

    /// In a book of one place the record is the writer's until it is published and the reader's
    /// until it took the whole of it: nothing else is reserved in either, and the part taken
    /// leaves first. Turned red by a `Book::place` that answers while the one place is held, or by
    /// a `Book::took` that gives back a record taken in part.
    #[test]
    fn the_one_record_is_the_writers_then_the_readers_then_free() {
        let mut book = One::EMPTY;
        assert_eq!(book.place(8, 9), None, "longer than the ring");
        assert_eq!(book.reserve(8, 8), Some((0, 0)));
        assert!(book.any_reserved() && book.none_published());
        assert_eq!(book.reserved(0), Some((0, 8)));
        assert_eq!(book.place(8, 1), None, "the writer's");
        assert!(!book.has_places(1), "no other place");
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
        assert!(book.has_places(1));
    }

    /// In a book of one place a record let go, or written through whole, is free; one the wire
    /// took part of keeps its rest first; a reservation that is no longer the record's publishes
    /// and lets go of nothing. Turned red by a `Book::hand_back` that keeps a record taken whole,
    /// or by a `Book::publish` that does not ask `Book::holds`.
    #[test]
    fn a_record_with_nothing_left_is_free() {
        let mut book = One::EMPTY;
        assert_eq!(book.publish(&held(4), 0, 4, 0), 0, "never reserved");
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        book.forget(&held(5));
        assert!(book.any_reserved(), "another reservation's");
        book.forget(&held(4));
        assert_eq!(book.place(8, 8), Some(0));
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        assert!(!book.hand_back(&held(4), 0, 4, 0, 4), "taken whole");
        assert_eq!(book.place(8, 8), Some(0));
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        assert!(book.hand_back(&held(4), 1, 4, 0, 1), "the rest is owed");
        assert_eq!(book.first(), Some((2, 4, 1, 0)));
    }

    /// The run of a book of one place is its one published record, and a take across it frees
    /// the place. Turned red by a `Book::published_run` that answers a span past the book.
    #[test]
    fn the_run_of_one_place_is_its_record() {
        let mut book = One::EMPTY;
        let mut run = [(0, 0); 1];
        assert_eq!(book.published_run(&mut run), 0);
        assert_eq!(book.reserve(8, 6), Some((0, 0)));
        assert_eq!(book.publish(&held(6), 1, 6, 0), 5);
        assert_eq!(book.published_run(&mut run), 1);
        assert_eq!(run, [(1, 6)]);
        book.took_run(5);
        assert_eq!(book.first(), None);
        assert_eq!(book.place(8, 8), Some(0));
    }
}
