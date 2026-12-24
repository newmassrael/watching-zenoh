// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two places a stream link's storage is, which the program's stack receives into and the
//! session parses where they lie.
//!
//! The storage is halved. The stack writes one place, lent to it ([`Places::lend`]), while the
//! session reads the other ([`Places::reading`]), neither holding the table's lock; every change of
//! what is lent, held and read is made under it. A place goes free whole, once nothing of it is
//! unread, being read or lent, and the next bytes land at its front. The old call, which hands its
//! bytes in, fills the same places ([`Places::push`]).
//!
//! What the places hold is offsets alone: the storage is the row's, reached by the pointer each
//! copy is handed, and no reference to a byte of it is made here, as the stack may be writing one
//! place meanwhile.

/// One of the two places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    A,
    B,
}

impl Side {
    const fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }
}

/// A place: how many bytes it takes, and the run of them held unread.
#[derive(Debug, Clone, Copy)]
struct Place {
    size: usize,
    from: usize,
    to: usize,
}

impl Place {
    const fn of(size: usize) -> Self {
        Self {
            size,
            from: 0,
            to: 0,
        }
    }

    const fn held(&self) -> usize {
        self.to.saturating_sub(self.from)
    }

    const fn behind(&self) -> usize {
        self.size.saturating_sub(self.to)
    }
}

/// A run of a link's storage: where it starts, and its length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) at: usize,
    pub(super) len: usize,
}

/// A loan out: its name, and how many bytes were lent, behind what the last place holds.
#[derive(Debug, Clone, Copy)]
struct Loan {
    id: u64,
    len: usize,
}

/// The two places of a stream link, over the storage of its row.
#[derive(Debug)]
pub(super) struct Places {
    a: Place,
    b: Place,
    /// The place the oldest unread byte lies in, or where the next would land.
    front: Side,
    /// The place written last: the one lent, while a loan is out.
    last: Side,
    /// The session reads the front place where it lies.
    being_read: bool,
    loan: Option<Loan>,
}

impl Places {
    /// The places of `bytes` of storage, holding nothing.
    pub(super) const fn over(bytes: usize) -> Self {
        let second = bytes / 2;
        Self {
            a: Place::of(bytes.saturating_sub(second)),
            b: Place::of(second),
            front: Side::A,
            last: Side::A,
            being_read: false,
            loan: None,
        }
    }

    const fn place(&self, side: Side) -> &Place {
        match side {
            Side::A => &self.a,
            Side::B => &self.b,
        }
    }

    fn place_mut(&mut self, side: Side) -> &mut Place {
        match side {
            Side::A => &mut self.a,
            Side::B => &mut self.b,
        }
    }

    /// Where the byte `n` of the place at `side` lies in the storage.
    const fn offset(&self, side: Side, n: usize) -> usize {
        match side {
            Side::A => n,
            Side::B => self.a.size.saturating_add(n),
        }
    }

    /// Whether nothing of the place at `side` is unread, being read or lent.
    fn is_free(&self, side: Side) -> bool {
        self.place(side).held() == 0
            && !(self.being_read && self.front == side)
            && !(self.loan.is_some() && self.last == side)
    }

    /// Whether the places hold no unread byte.
    pub(super) const fn is_empty(&self) -> bool {
        self.a.held() == 0 && self.b.held() == 0
    }

    /// Whether neither the stack nor the session reaches a byte of the storage.
    pub(super) const fn is_idle(&self) -> bool {
        self.loan.is_none() && !self.being_read
    }

    pub(super) const fn is_lent(&self) -> bool {
        self.loan.is_some()
    }

    /// Each place that went free takes its next bytes at its front, and the front is the place the
    /// oldest unread byte lies in: with none in it, the one written last.
    fn settle(&mut self) {
        for side in [Side::A, Side::B] {
            if self.is_free(side) {
                let place = self.place_mut(side);
                place.from = 0;
                place.to = 0;
            }
        }
        if !self.being_read && self.place(self.front).held() == 0 {
            self.front = self.last;
        }
    }

    /// Where the next loan would lie: a free place whole, the one written last before the other so
    /// that a link whose reader keeps up stays in the same few cache lines; else behind what the
    /// one written last holds, where half of it or more is left. `None` while a loan is out.
    fn next(&self) -> Option<(Side, Span)> {
        if self.loan.is_some() {
            return None;
        }
        let other = self.last.other();
        let (side, from) = if self.is_free(self.last) {
            (self.last, 0)
        } else if self.is_free(other) && self.place(other).size != 0 {
            (other, 0)
        } else {
            (self.last, self.place(self.last).to)
        };
        let size = self.place(side).size;
        let len = size.saturating_sub(from);
        (len != 0 && len >= size.saturating_sub(len)).then(|| {
            let at = self.offset(side, from);
            (side, Span { at, len })
        })
    }

    /// Whether [`Self::lend`] would lend now, or a loan is out already.
    pub(super) fn has_room(&self) -> bool {
        self.loan.is_some() || self.next().is_some()
    }

    /// Lend the place the next bytes land in, by the name `id`; `None`, with nothing lent, while
    /// a loan is out and where neither place has room.
    pub(super) fn lend(&mut self, id: u64) -> Option<Span> {
        let (side, span) = self.next()?;
        self.last = side;
        self.loan = Some(Loan { id, len: span.len });
        Some(span)
    }

    /// Whether the loan named `id` is out.
    pub(super) fn lent_as(&self, id: u64) -> bool {
        self.loan.is_some_and(|loan| loan.id == id)
    }

    /// End the loan out, `taken` of its bytes held from here: `false`, with none held, for more
    /// than were lent.
    pub(super) fn end_loan(&mut self, taken: usize) -> bool {
        let Some(loan) = self.loan.take() else {
            return false;
        };
        let within = taken <= loan.len;
        if within {
            let last = self.last;
            let place = self.place_mut(last);
            place.to = place.to.saturating_add(taken);
        }
        self.settle();
        within
    }

    /// The bytes [`Self::push`] would hold now: behind what the place written last holds, and in
    /// the other where it is free.
    pub(super) fn room(&self) -> usize {
        if self.loan.is_some() {
            return 0;
        }
        let other = self.last.other();
        let beside = if self.is_free(other) {
            self.place(other).size
        } else {
            0
        };
        self.place(self.last).behind().saturating_add(beside)
    }

    /// Hold `bytes`, which the caller found room for ([`Self::room`]).
    ///
    /// # Safety
    /// `base` is the storage the places are of, valid for writes of every byte of it, and nothing
    /// but these places reaches it.
    pub(super) unsafe fn push(&mut self, base: *mut u8, bytes: &[u8]) {
        debug_assert!(bytes.len() <= self.room(), "the caller found room");
        let run = bytes.len().min(self.place(self.last).behind());
        let (behind, beside) = bytes.split_at(run);
        for (side, part) in [(self.last, behind), (self.last.other(), beside)] {
            if part.is_empty() {
                continue;
            }
            let to = self.place(side).to;
            // SAFETY: `part` fits behind `to` in its place (`Self::room`), which the caller's
            // storage holds and which no reader or loan reaches past `to`; the program's bytes lie
            // elsewhere, as no loan is out.
            unsafe {
                core::ptr::copy_nonoverlapping(
                    part.as_ptr(),
                    base.add(self.offset(side, to)),
                    part.len(),
                );
            }
            self.place_mut(side).to = to.saturating_add(part.len());
            self.last = side;
        }
        self.settle();
    }

    /// The oldest unread bytes that lie in one piece, which the session reads where they are until
    /// it says how many it read ([`Self::read`]); `None` when nothing is unread.
    pub(super) fn reading(&mut self) -> Option<Span> {
        let front = self.place(self.front);
        let len = front.held();
        if len == 0 {
            return None;
        }
        let at = self.offset(self.front, front.from);
        self.being_read = true;
        Some(Span { at, len })
    }

    /// The session reads no byte of the front place any more and read its oldest `n`.
    pub(super) fn read(&mut self, n: usize) {
        self.being_read = false;
        let front = self.front;
        let place = self.place_mut(front);
        place.from = place.from.saturating_add(n).min(place.to);
        self.settle();
    }

    /// Move the oldest bytes into `out`, as many as it holds: how many were moved.
    ///
    /// # Safety
    /// As [`Self::push`], for reads.
    pub(super) unsafe fn take_into(&mut self, base: *const u8, out: &mut [u8]) -> usize {
        let mut taken = 0usize;
        while let Some(rest) = out.get_mut(taken..).filter(|rest| !rest.is_empty()) {
            let Some(span) = self.reading() else { break };
            let n = span.len.min(rest.len());
            // SAFETY: the span lies in the caller's storage, its bytes held, which no loan
            // reaches; `out` is the caller's own and lies elsewhere.
            unsafe { core::ptr::copy_nonoverlapping(base.add(span.at), rest.as_mut_ptr(), n) };
            self.read(n);
            taken = taken.saturating_add(n);
        }
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lend the next place, receive `n` bytes into it and end the loan, as a stack would.
    fn receive(places: &mut Places, n: usize) -> Option<Span> {
        let span = places.lend(1)?;
        assert!(places.end_loan(n), "{n} of {}", span.len);
        Some(span)
    }

    fn span(at: usize, len: usize) -> Option<Span> {
        Some(Span { at, len })
    }

    /// The two places are the whole storage, an odd byte in the first. Turned red by a half that
    /// drops the odd byte, which a call of the whole bound needs.
    #[test]
    fn the_places_are_the_whole_storage() {
        for bytes in [0usize, 1, 2, 7, 8] {
            let mut places = Places::over(bytes);
            assert_eq!(places.room(), bytes, "{bytes}");
            assert_eq!(places.lend(1).is_some(), bytes != 0, "{bytes}");
        }
    }

    /// A reader that keeps up is lent the same front each time. Turned red by a place freed later
    /// than the read that emptied it, and by a loan that alternates between the places.
    #[test]
    fn a_reader_that_keeps_up_is_lent_one_front() {
        let mut places = Places::over(16);
        for _ in 0..4 {
            assert_eq!(receive(&mut places, 3), span(0, 8));
            assert_eq!(places.reading(), span(0, 3));
            places.read(3);
            assert!(places.is_empty() && places.is_idle());
        }
    }

    /// While one place is read the other is lent, then what is left behind the last, and none once
    /// less than half of it is. Turned red by a loan of a place being read, of bytes held, or of a
    /// sliver.
    #[test]
    fn the_next_place_is_the_free_one_then_half_or_more_behind_the_last() {
        let mut places = Places::over(16);
        assert_eq!(receive(&mut places, 5), span(0, 8));
        assert_eq!(places.reading(), span(0, 5));
        assert_eq!(receive(&mut places, 4), span(8, 8), "the other place");
        assert_eq!(receive(&mut places, 1), span(12, 4), "half of it is left");
        assert_eq!(places.lend(1), None, "three bytes are less than half");
        assert!(!places.has_room());
        places.read(5);
        assert!(places.has_room(), "the place read to its end is free");
        assert_eq!(places.reading(), span(8, 5), "in the order they came");
        assert_eq!(places.lend(1), span(0, 8));
    }

    /// A loan behind held bytes keeps its place when they are read out, and what lands in it is
    /// read from where it lies. Turned red by a place set back to its front under a loan.
    #[test]
    fn a_place_read_out_under_its_own_loan_stays_where_it_is() {
        let mut places = Places::over(8);
        assert_eq!(receive(&mut places, 1), span(0, 4));
        assert_eq!(places.reading(), span(0, 1));
        assert_eq!(receive(&mut places, 1), span(4, 4));
        assert_eq!(places.lend(2), span(5, 3));
        places.read(1);
        assert_eq!(places.reading(), span(4, 1));
        places.read(1);
        assert_eq!(places.reading(), None);
        assert!(!places.is_idle(), "the loan is out");
        assert!(places.end_loan(3));
        assert_eq!(places.reading(), span(5, 3));
        places.read(3);
        assert_eq!(places.lend(3), span(4, 4), "free, from its front");
    }

    /// A loan is one at a time and ends once; more than was lent is not held. Turned red by a
    /// second loan out, or an overrun counted as held.
    #[test]
    fn a_loan_is_one_at_a_time_and_holds_no_more_than_was_lent() {
        let mut places = Places::over(8);
        assert_eq!(places.lend(7), span(0, 4));
        assert_eq!(places.lend(8), None);
        assert!(places.lent_as(7) && !places.lent_as(8));
        assert_eq!(places.room(), 0, "a call of the program's own is refused");
        assert!(!places.end_loan(5));
        assert!(places.is_empty() && !places.is_lent());
        assert!(!places.end_loan(0), "ended already");
        assert_eq!(places.lend(9), span(0, 4), "given back whole");
    }

    /// A loan given back with nothing in it leaves the order as it was. Turned red by a front that
    /// follows the place last lent past bytes unread in the other.
    #[test]
    fn a_place_given_back_empty_passes_no_unread_byte() {
        let mut places = Places::over(8);
        assert_eq!(receive(&mut places, 2), span(0, 4));
        assert_eq!(receive(&mut places, 0), span(4, 4));
        assert_eq!(receive(&mut places, 3), span(4, 4));
        assert_eq!(places.reading(), span(0, 2));
        places.read(2);
        assert_eq!(places.reading(), span(4, 3));
    }

    /// Bytes handed in fill both places in order, up to every byte of the storage, and are read
    /// back as they came whatever the reads' lengths. Turned red by a copy to the wrong offset, a
    /// room that counts a place being read, or a front that skips.
    #[test]
    fn bytes_handed_in_are_read_back_in_order_over_both_places() {
        let mut storage = [0u8; 7];
        let mut places = Places::over(storage.len());
        let mut next_in = 0u8;
        let mut next_out = 0u8;
        for (hand, read) in [
            (7usize, 3usize),
            (0, 3),
            (4, 5),
            (2, 7),
            (7, 1),
            (0, 6),
            (7, 7),
        ] {
            let hand = hand.min(places.room());
            let bytes: alloc::vec::Vec<u8> = (0..hand)
                .map(|_| {
                    next_in += 1;
                    next_in
                })
                .collect();
            // SAFETY: the storage is the places', and this test's alone.
            unsafe { places.push(storage.as_mut_ptr(), &bytes) };
            let mut out = [0u8; 7];
            // SAFETY: as above.
            let n = unsafe { places.take_into(storage.as_ptr(), &mut out[..read]) };
            for byte in &out[..n] {
                next_out += 1;
                assert_eq!(*byte, next_out);
            }
        }
        assert_eq!(next_in, next_out, "all of them");
        assert!(
            next_in > 20,
            "more than the storage went through: {next_in}"
        );
        assert_eq!(
            places.room(),
            storage.len(),
            "empty, it holds the whole bound"
        );
    }
}
