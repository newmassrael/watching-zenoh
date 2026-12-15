// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The book of a ring that holds several records at once ([`RING_RECORDS`]).

use super::{Reservation, State, RING_RECORDS};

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

/// The records of the ring, oldest first, in a circle of [`RING_RECORDS`] places. Settled at every
/// take of the hold: the oldest and the newest record are not gone, as each change that leaves a
/// record gone settles the book before it lets the hold go (`Book::forget`, `Book::took`,
/// `Book::hand_back`), so a question of the book reads it as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Book {
    records: [Record; RING_RECORDS],
    /// The place of the oldest record, always below [`RING_RECORDS`].
    first: usize,
    count: usize,
    /// How many wire bytes of the first record the reader has taken.
    part: usize,
}

/// `at` steps on from `from` round a circle of [`RING_RECORDS`] places, `from` below it and `at`
/// at most it: a subtraction where a remainder would divide.
fn round(from: usize, at: usize) -> usize {
    let place = from.wrapping_add(at);
    if place >= RING_RECORDS {
        place.wrapping_sub(RING_RECORDS)
    } else {
        place
    }
}

impl Book {
    /// No record held.
    pub(super) const EMPTY: Self = Self {
        records: [Record::NONE; RING_RECORDS],
        first: 0,
        count: 0,
        part: 0,
    };

    /// The place of the record `nth` from the oldest, `nth` at most [`RING_RECORDS`].
    fn index(&self, nth: usize) -> usize {
        round(self.first, nth)
    }

    /// The record at place `index`, where it holds one now.
    fn live(&self, index: usize) -> Option<&Record> {
        let record = self.records.get(index)?;
        (round(index, RING_RECORDS.wrapping_sub(self.first)) < self.count).then_some(record)
    }

    /// The record `nth` from the oldest, where there is one.
    fn nth(&self, nth: usize) -> Option<&Record> {
        if nth >= self.count {
            return None;
        }
        self.records.get(self.index(nth))
    }

    /// Records whose bytes nothing reads any more give them back: from the oldest end, and from
    /// the newest, which nothing lies behind.
    #[inline(never)]
    fn settle(&mut self) {
        while self
            .nth(0)
            .is_some_and(|record| record.state == State::Gone)
        {
            self.first = self.index(1);
            self.count = self.count.wrapping_sub(1);
            self.part = 0;
        }
        while self
            .nth(self.count.wrapping_sub(1))
            .is_some_and(|record| record.state == State::Gone)
        {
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
    #[inline(never)]
    pub(super) fn place(&self, len: usize, need: usize) -> Option<usize> {
        if need > len || self.count >= RING_RECORDS {
            return None;
        }
        let (Some(oldest), Some(newest)) = (self.nth(0), self.nth(self.count.wrapping_sub(1)))
        else {
            return Some(0);
        };
        let tail = oldest.at;
        let head = newest.at.checked_add(newest.room)?;
        if newest.at >= tail {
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
        self.count.saturating_add(records) <= RING_RECORDS
    }

    /// Whether a record in `state` is in the book.
    fn any(&self, state: impl Fn(&State) -> bool) -> bool {
        (0..self.count).any(|nth| self.nth(nth).is_some_and(|record| state(&record.state)))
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
    #[inline(never)]
    pub(super) fn reserved(&self, index: usize) -> Option<(usize, usize)> {
        self.live(index)
            .filter(|record| record.state == State::Reserved)
            .map(|record| (record.at, record.room))
    }

    /// Where the reserved record at place `index` starts, how long it is and whether it is the
    /// oldest record: a record that leads while it is reserved leads until it is published, as only
    /// the records before it could take that from it.
    pub(super) fn lead_reserved(&self, index: usize) -> Option<(usize, usize, bool)> {
        let (at, room) = self.reserved(index)?;
        Some((at, room, self.count > 0 && self.first == index))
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
        self.count > 0 && self.first == reservation.index && self.holds(reservation)
    }

    /// Where what is left of the oldest record's wire bytes lies, how many of them the reader has
    /// taken and its mark, where it is published.
    #[inline(never)]
    pub(super) fn first(&self) -> Option<(usize, usize, usize, u8)> {
        let part = self.part;
        let record = self.nth(0)?;
        match record.state {
            State::Published { from, end } => Some((
                record.at.saturating_add(from).saturating_add(part),
                record.at.saturating_add(end),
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
    pub(super) fn published_run(&self, run: &mut [(usize, usize); RING_RECORDS]) -> usize {
        let mut part = self.part;
        let mut spans = 0;
        for nth in 0..self.count {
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
                record.at.saturating_add(from).saturating_add(part),
                record.at.saturating_add(end),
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
        while taken != 0 {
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
            if let Some(record) = self.records.get_mut(self.first) {
                record.state = State::Gone;
            }
            self.part = 0;
        } else {
            self.part = self.part.saturating_add(taken);
        }
        self.settle();
    }
}
