// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The book of a ring's records: `R` places, the ring's [`RING_RECORDS`](super::RING_RECORDS). A
//! record names its own turn, so the book holds nothing beside its records and a place whose record
//! is gone is free at once, whatever is held around it.

use crate::link::Carried;
#[cfg(feature = "link-loss-count")]
use crate::link::LostFrames;

use super::Marked;

/// Whose a record is. `Gone` first, so a book of no record is all zero bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Nobody's: sent, taken whole or let go, its place free.
    Gone,
    /// The writer's, being written.
    Reserved,
    /// The reader's to take.
    Published,
    /// The reader's, which takes of it now.
    Taking,
}

/// A record: the bytes `at .. end` of the ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    /// The first of its bytes: of those lent the writer while it is reserved, of those left to
    /// take once it is published.
    at: u32,
    end: u32,
    /// Its turn, one past the newest record's when it was reserved. Turns are compared as they
    /// wrap: each record lies behind the one before it and none passes the oldest, so the turns of
    /// the records held at once span no more than the ring has bytes.
    turn: u32,
    /// What the writer marked it with as it handed it back.
    mark: u8,
    state: State,
    /// What the writer handed back in it, for the count of what is dropped unwritten.
    carried: Carried,
}

impl Record {
    const NONE: Self = Self {
        at: 0,
        end: 0,
        turn: 0,
        mark: 0,
        state: State::Gone,
        carried: Carried::NONE,
    };

    /// The bytes of it, as places of the ring.
    fn span(&self) -> (usize, usize) {
        (self.at as usize, self.end as usize)
    }

    /// Whether the record waits for the reader or is being taken.
    fn published(&self) -> bool {
        matches!(self.state, State::Published | State::Taking)
    }

    /// Whether the record was reserved before `other`.
    fn before(&self, other: &Self) -> bool {
        self.turn.wrapping_sub(other.turn) > u32::MAX / 2
    }
}

/// The records of the ring, each at the place it was reserved at until it is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Book<const R: usize> {
    records: [Record; R],
    /// What was dropped unwritten of the records handed back, since it was last taken
    /// ([`Self::take_unwritten`]).
    #[cfg(feature = "link-loss-count")]
    unwritten: LostFrames,
}

impl<const R: usize> Book<R> {
    /// No record held.
    pub(super) const EMPTY: Self = Self {
        records: [Record::NONE; R],
        #[cfg(feature = "link-loss-count")]
        unwritten: LostFrames::NONE,
    };

    /// The records held, each with its place.
    fn held(&self) -> impl Iterator<Item = (usize, &Record)> {
        self.records
            .iter()
            .enumerate()
            .filter(|(_, record)| record.state != State::Gone)
    }

    /// The oldest record held, with its place.
    fn oldest(&self) -> Option<(usize, &Record)> {
        self.held()
            .reduce(|old, next| if next.1.before(old.1) { next } else { old })
    }

    /// The newest record held.
    fn newest(&self) -> Option<&Record> {
        self.held()
            .map(|(_, record)| record)
            .reduce(|new, next| if new.before(next) { next } else { new })
    }

    /// The record held next behind `record`.
    fn behind(&self, record: &Record) -> Option<&Record> {
        self.held()
            .map(|(_, behind)| behind)
            .filter(|behind| record.before(behind))
            .reduce(|old, next| if next.before(old) { next } else { old })
    }

    /// Where a record of `need` bytes starts in a ring of `len` bytes: behind the newest record
    /// where the bytes there hold it, at the front where they do not and the front holds it before
    /// the oldest record; at the front of an empty ring; `None` otherwise, and where every place
    /// of the book holds a record.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn place(&self, len: usize, need: usize) -> Option<usize> {
        if need > len || !self.has_places(1) {
            return None;
        }
        let (Some((_, oldest)), Some(newest)) = (self.oldest(), self.newest()) else {
            return Some(0);
        };
        let ((tail, _), (newest_at, head)) = (oldest.span(), newest.span());
        if newest_at >= tail {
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
        R.wrapping_sub(self.held().count()) >= records
    }

    /// Whether a record waits for the reader, or is being taken.
    pub(super) fn any_published(&self) -> bool {
        self.held().any(|(_, record)| record.published())
    }

    /// Whether the writer holds a reserved record.
    pub(super) fn any_reserved(&self) -> bool {
        self.held()
            .any(|(_, record)| record.state == State::Reserved)
    }

    /// Whether a published record lies behind one still reserved, and so waits for its writer.
    pub(super) fn published_behind_reserved(&self) -> bool {
        self.held()
            .filter(|(_, record)| record.state == State::Reserved)
            .any(|(_, reserved)| {
                self.held()
                    .any(|(_, record)| record.published() && reserved.before(record))
            })
    }

    /// Book a record of `want` bytes in a ring of `len`: its place and where it starts.
    pub(super) fn reserve(&mut self, len: usize, want: usize) -> Option<(usize, usize)> {
        let at = self.place(len, want)?;
        // A record is named in 32 bits: a ring longer than they count lends none past them.
        let (first, end) = (
            u32::try_from(at).ok()?,
            u32::try_from(at.checked_add(want)?).ok()?,
        );
        let turn = self
            .newest()
            .map_or(0, |newest| newest.turn.wrapping_add(1));
        let (index, record) = self
            .records
            .iter_mut()
            .enumerate()
            .find(|(_, record)| record.state == State::Gone)?;
        *record = Record {
            at: first,
            end,
            turn,
            mark: 0,
            state: State::Reserved,
            carried: Carried::NONE,
        };
        Some((index, at))
    }

    /// The bytes `at .. end` of the record reserved at place `index`.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn reserved(&self, index: usize) -> Option<(usize, usize)> {
        self.records
            .get(index)
            .filter(|record| record.state == State::Reserved)
            .map(Record::span)
    }

    /// Whether the record at place `index` is the oldest held. One that leads while it is reserved
    /// leads until it is handed back, as only the records before it could take that from it.
    pub(super) fn leads(&self, index: usize) -> bool {
        self.oldest().is_some_and(|(oldest, _)| oldest == index)
    }

    /// The mark of the oldest record, where it is published.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn first_mark(&self) -> Option<u8> {
        self.oldest()
            .filter(|(_, record)| record.published())
            .map(|(_, record)| record.mark)
    }

    /// The bytes `at .. end` are what is left of the record at place `index`, the reader's to
    /// take; of none left, the record is gone. Every end of a hold on a record is this: a
    /// reservation published or let go, a frame its writer wrote through, a take.
    pub(super) fn leave(&mut self, index: usize, at: usize, end: usize) {
        if let Some(record) = self.records.get_mut(index) {
            // Of a record's own bytes, which its reservation named in 32 bits.
            record.at = at as u32;
            record.end = end as u32;
            record.state = if at < end {
                State::Published
            } else {
                State::Gone
            };
        }
    }

    /// The record at place `index` is let go of unwritten, as a record handed back that no write
    /// can leave is: what it carried is counted ([`Self::take_unwritten`]).
    pub(super) fn drop_unwritten(&mut self, index: usize) {
        #[cfg(feature = "link-loss-count")]
        if let Some(record) = self.records.get(index) {
            let left = record.end.saturating_sub(record.at);
            let behind = core::iter::successors(self.behind(record), |record| self.behind(record));
            let mut unwritten = self.unwritten;
            unwritten.add(
                record.carried,
                left as usize,
                behind.map(|held| held.carried),
            );
            self.unwritten = unwritten;
        }
        self.leave(index, 0, 0);
    }

    /// Drop unwritten the oldest record, where it is published and no reader takes of it
    /// ([`Self::drop_unwritten`]): the bytes left of it.
    pub(super) fn drop_first(&mut self) -> Option<(usize, usize)> {
        let (index, at, end) = self.take()?;
        self.drop_unwritten(index);
        Some((at, end))
    }

    /// The published record at place `index` carries `carried` from here on: what its writer
    /// answers for itself is told so ([`Carried::ANSWERED`]), and told back once it answers that
    /// the record was sent. A record gone meanwhile is left gone.
    #[cfg(feature = "link-loss-count")]
    pub(super) fn carries(&mut self, index: usize, carried: Carried) {
        if let Some(record) = self.records.get_mut(index) {
            if record.published() {
                record.carried = carried;
            }
        }
    }

    /// What was dropped unwritten since this was last asked.
    #[cfg(feature = "link-loss-count")]
    pub(super) fn take_unwritten(&mut self) -> LostFrames {
        core::mem::replace(&mut self.unwritten, LostFrames::NONE)
    }

    /// [`Self::leave`] of the writer, the record marked as `marked` says: whether the oldest record
    /// is now published, which the reader is owed.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub(super) fn hand_back(
        &mut self,
        index: usize,
        at: usize,
        end: usize,
        marked: impl Into<Marked>,
    ) -> bool {
        let Marked { mark, carried } = marked.into();
        if let Some(record) = self.records.get_mut(index) {
            record.mark = mark;
            record.carried = carried;
        }
        self.leave(index, at, end);
        self.first_mark().is_some()
    }

    /// The oldest record, where it is published and no reader takes of it, taken of from now until
    /// it is left ([`Self::leave`]): its place and what is left of it.
    pub(super) fn take(&mut self) -> Option<(usize, usize, usize)> {
        let (index, _) = self.oldest()?;
        let record = self.records.get_mut(index)?;
        if record.state != State::Published {
            return None;
        }
        record.state = State::Taking;
        let (at, end) = record.span();
        Some((index, at, end))
    }

    /// [`Self::take`], and what is left of each record published behind it, oldest first, up to
    /// the first still reserved, into `run`: how many. Only the oldest is marked as taken of,
    /// which keeps every other reader off those behind it.
    pub(super) fn take_run(&mut self, run: &mut [(usize, usize); R]) -> usize {
        if self.take().is_none() {
            return 0;
        }
        let mut spans = 0usize;
        let mut next = self.oldest().map(|(_, record)| record);
        for span in run {
            let Some(record) = next.filter(|record| record.published()) else {
                break;
            };
            *span = record.span();
            spans = spans.saturating_add(1);
            next = self.behind(record);
        }
        spans
    }

    /// The reader took `taken` bytes of the run [`Self::take_run`] answered, from the oldest
    /// record on: each record whose rest they cover is gone, and the one they end inside keeps the
    /// rest first.
    pub(super) fn leave_run(&mut self, mut taken: usize) {
        for _ in 0..R {
            let Some((index, (at, end))) = self
                .oldest()
                .filter(|(_, record)| record.published())
                .map(|(index, record)| (index, record.span()))
            else {
                return;
            };
            let from = end.min(at.saturating_add(taken));
            self.leave(index, from, end);
            taken = taken.saturating_sub(from.saturating_sub(at));
            if taken == 0 {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Book;

    /// A book of one place: the ring of one batch.
    type One = Book<1>;

    /// In a book of one place the record is the writer's until it is handed back and the reader's
    /// until it took the whole of it: nothing else is reserved in either, and the part taken
    /// leaves first. Turned red by a `Book::place` that answers while the one place is held, or by
    /// a `Book::leave` that gives back a record taken in part.
    #[test]
    fn the_one_record_is_the_writers_then_the_readers_then_free() {
        let mut book = One::EMPTY;
        assert_eq!(book.place(8, 9), None, "longer than the ring");
        assert_eq!(book.reserve(8, 8), Some((0, 0)));
        assert!(book.any_reserved() && !book.any_published());
        assert_eq!(book.reserved(0), Some((0, 8)));
        assert!(book.leads(0));
        assert_eq!(book.place(8, 1), None, "the writer's");
        assert!(!book.has_places(1), "no other place");
        assert_eq!(book.take(), None, "nothing for the reader yet");
        assert!(book.hand_back(0, 2, 7, 3), "owed");
        assert!(!book.any_reserved() && book.any_published());
        assert_eq!(book.reserved(0), None, "the writer's no more");
        assert_eq!(book.place(8, 1), None, "the reader's");
        assert_eq!(book.first_mark(), Some(3));
        assert_eq!(book.take(), Some((0, 2, 7)));
        assert_eq!(book.take(), None, "one reader at a time");
        assert_eq!(book.first_mark(), Some(3), "owed until it is taken whole");
        book.leave(0, 4, 7);
        assert_eq!(book.take(), Some((0, 4, 7)), "the rest, first");
        book.leave(0, 7, 7);
        assert_eq!(book.take(), None);
        assert_eq!(book.first_mark(), None);
        assert_eq!(book.place(8, 8), Some(0), "free");
        assert!(book.has_places(1));
    }

    /// A record handed back with no byte left is free and owes nothing; one the wire took part of
    /// keeps its rest first. Turned red by a `Book::hand_back` that publishes a record of no byte.
    #[test]
    fn a_record_with_nothing_left_is_free() {
        let mut book = One::EMPTY;
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        assert!(!book.hand_back(0, 4, 4, 0), "written through whole");
        assert_eq!(book.place(8, 8), Some(0));
        assert_eq!(book.reserve(8, 4), Some((0, 0)));
        assert!(book.hand_back(0, 2, 4, 0), "the rest is owed");
        assert_eq!(book.take(), Some((0, 2, 4)));
    }

    /// The run of a book of one place is its one published record, and a take across it frees
    /// the place. Turned red by a `Book::take_run` that answers a span past the book.
    #[test]
    fn the_run_of_one_place_is_its_record() {
        let mut book = One::EMPTY;
        let mut run = [(0, 0); 1];
        assert_eq!(book.take_run(&mut run), 0);
        assert_eq!(book.reserve(8, 6), Some((0, 0)));
        assert!(book.hand_back(0, 1, 6, 0));
        assert_eq!(book.take_run(&mut run), 1);
        assert_eq!(run, [(1, 6)]);
        assert_eq!(book.take(), None, "the run is taken of");
        book.leave_run(0);
        assert_eq!(book.take_run(&mut run), 1, "nothing taken, the same run");
        book.leave_run(5);
        assert_eq!(book.take(), None);
        assert_eq!(book.place(8, 8), Some(0));
    }

    /// A place whose record is gone is reserved again while the records around it are held, and
    /// the record there is the newest whatever its place. Turned red by a turn read off the place,
    /// or by a gone record that keeps its place until those before it go.
    #[test]
    fn a_freed_place_holds_the_newest_record() {
        let mut book = Book::<3>::EMPTY;
        assert_eq!(book.reserve(16, 4), Some((0, 0)));
        assert_eq!(book.reserve(16, 4), Some((1, 4)));
        assert_eq!(book.reserve(16, 4), Some((2, 8)));
        assert!(!book.has_places(1));
        book.leave(1, 0, 0);
        assert!(book.has_places(1) && !book.has_places(2));
        assert_eq!(book.reserve(16, 4), Some((1, 12)), "behind the newest");
        assert!(book.leads(0) && !book.leads(1) && !book.leads(2));
        book.leave(0, 0, 0);
        assert!(book.leads(2), "reserved before the one at place 1");
        book.leave(2, 0, 0);
        assert!(book.leads(1));
    }

    /// A published record is held back by a record reserved before it and by none reserved after,
    /// whatever is published in front of both. Turned red by an answer that reads the oldest record
    /// alone, or one that counts any reserved record.
    #[test]
    fn a_published_record_waits_for_those_reserved_before_it() {
        let mut book = Book::<4>::EMPTY;
        assert_eq!(book.reserve(16, 4), Some((0, 0)));
        assert_eq!(book.reserve(16, 4), Some((1, 4)));
        assert_eq!(book.reserve(16, 4), Some((2, 8)));
        assert!(!book.published_behind_reserved(), "nothing published");
        book.hand_back(0, 0, 4, 0);
        assert!(!book.published_behind_reserved(), "published in front");
        book.hand_back(2, 8, 12, 0);
        assert!(
            book.published_behind_reserved(),
            "behind the one at place 1"
        );
        book.hand_back(1, 4, 8, 0);
        assert!(!book.published_behind_reserved(), "none reserved");
        assert_eq!(book.reserve(16, 4), Some((3, 12)));
        assert!(
            !book.published_behind_reserved(),
            "reserved behind them all"
        );
    }

    /// What a record carried is counted once as it is dropped with its frame, whichever way it goes:
    /// by a discard, which stops at the first record still reserved, or alone. A record sent, one
    /// let go by its writer and one its writer answers for count nothing, and what was taken is
    /// not counted again. Turned red by a discard that forgets what a record carried, or one that
    /// counts a record its sender counts too.
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn what_a_dropped_record_carried_is_counted_once() {
        use super::super::Marked;
        use crate::link::{Carried, LostFrames};

        let mut book = Book::<4>::EMPTY;
        let lost = |frames, messages| LostFrames {
            frames,
            messages,
            bytes: 4 * u64::from(frames),
            #[cfg(feature = "link-loss-detail")]
            framed_data: 0,
        };
        for (index, messages) in [(0, 3), (1, 5), (2, 7)] {
            assert_eq!(book.reserve(16, 4), Some((index, index * 4)));
            let at = index * 4;
            let carried = Marked::of(0, Carried::messages(messages));
            book.hand_back(index, at, at + 4, carried);
        }
        assert_eq!(book.reserve(16, 4), Some((3, 12)));
        book.leave(0, 4, 4);
        assert_eq!(
            book.take_unwritten(),
            LostFrames::NONE,
            "the first was sent"
        );
        book.carries(1, Carried::ANSWERED);
        assert_eq!(book.drop_first(), Some((4, 8)));
        assert_eq!(book.drop_first(), Some((8, 12)));
        assert_eq!(book.drop_first(), None, "the last is its writer's still");
        assert_eq!(
            book.take_unwritten(),
            lost(1, 7),
            "the second is answered for"
        );
        assert_eq!(book.take_unwritten(), LostFrames::NONE, "taken once");
        book.carries(3, Carried::messages(9));
        book.hand_back(3, 12, 16, Marked::of(0, Carried::messages(1)));
        book.drop_unwritten(3);
        assert_eq!(book.take_unwritten(), lost(1, 1));
        for (carried, frames) in [(Carried::NONE, 0), (Carried::messages(0), 1)] {
            assert_eq!(book.reserve(16, 4), Some((0, 0)));
            book.hand_back(0, 0, 4, Marked::of(0, carried));
            book.drop_unwritten(0);
            let of = LostFrames {
                bytes: 0,
                ..lost(frames, 0)
            };
            assert_eq!(
                book.take_unwritten(),
                of,
                "a chain's stop is a frame lost and no message, and a KeepAlive is no loss"
            );
        }
        assert_eq!(book.reserve(16, 16), Some((0, 0)), "every place is free");
        book.leave(0, 0, 0);
        assert_eq!(
            book.take_unwritten(),
            LostFrames::NONE,
            "its writer let it go"
        );
    }

    /// What is left of a message's fragments is counted with the message, by the last of them, and not at
    /// all where that is not held: the message is its sender's to count then, and no message behind it
    /// takes the bytes for its own, a frame's, another chain's or a chain's that another priority's
    /// fragments lie between. Turned red by a fragment whose bytes are counted whatever becomes of its
    /// message, by one whose bytes never are, and by a chain told from another by neither its first
    /// fragment nor its priority (`Carried::is_counted`).
    #[cfg(feature = "link-loss-count")]
    #[test]
    fn what_is_left_of_a_fragment_is_counted_with_its_message() {
        use super::super::Marked;
        use crate::link::{Carried, ChainPlace::*};
        use crate::qos::Priority;

        let of = |place| Carried::fragment(place, Priority::Data);
        let other = |place| Carried::fragment(place, Priority::RealTime);
        let small = Carried::messages(1);
        let cases: [(&str, &[Carried], (u32, u64)); 8] = [
            ("whole", &[of(First), of(Later), of(Last)], (1, 12)),
            ("begun before", &[of(Later), of(Last)], (1, 8)),
            ("cut", &[of(First), of(Later)], (0, 0)),
            ("cut behind another", &[small, of(First)], (1, 4)),
            ("cut ahead of a frame", &[of(First), small], (1, 4)),
            (
                "cut ahead of a chain",
                &[of(Later), of(First), of(Later), of(Last)],
                (1, 12),
            ),
            (
                "whole between another's",
                &[of(First), other(First), of(Last), other(Last)],
                (2, 16),
            ),
            (
                "cut between another's",
                &[of(First), other(First), other(Last), of(First)],
                (1, 8),
            ),
        ];
        for (case, carried, lost) in cases {
            let mut book = Book::<4>::EMPTY;
            for (index, &carried) in carried.iter().enumerate() {
                let at = index * 4;
                assert_eq!(book.reserve(16, 4), Some((index, at)));
                book.hand_back(index, at, at + 4, Marked::of(0, carried));
            }
            while book.drop_first().is_some() {}
            let counted = book.take_unwritten();
            assert_eq!((counted.messages, counted.bytes), lost, "{case}");
            assert_eq!(counted.frames as usize, carried.len(), "{case}");
        }
    }

    /// Turns are compared as they wrap: the record reserved after the last turn is the newest.
    /// Turned red by turns compared as numbers.
    #[test]
    fn a_turn_past_the_last_is_the_newest() {
        let mut book = Book::<2>::EMPTY;
        assert_eq!(book.reserve(16, 4), Some((0, 0)));
        book.records[0].turn = u32::MAX;
        assert_eq!(book.reserve(16, 4), Some((1, 4)));
        assert_eq!(book.records[1].turn, 0);
        assert!(book.leads(0) && !book.leads(1));
        assert_eq!(book.place(16, 4), None, "both places are held");
        book.leave(0, 0, 0);
        assert_eq!(book.place(16, 8), Some(8), "behind the newest");
    }
}
