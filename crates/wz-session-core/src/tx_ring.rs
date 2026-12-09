// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transmit ring of one link (`docs/design/link-tx-ring.md`): the bytes a session writes its
//! batches into and its link writes to the wire from, in records whose bounds the ring keeps beside
//! its bytes, at most [`RING_RECORDS`] at once. A record's bytes are what the link writes: a link
//! whose framing puts a head in front of each batch (a stream's length, a WebSocket header) seals
//! it into the record's first bytes, and publishes the part that goes on the wire.
//!
//! One writer and one reader share it, on one thread or two. The writer reserves a record,
//! contiguous, behind the newest record or, where the end of the ring is too short, at its front
//! ([`TxRing::reserve`]); it writes its batch there in place, for as many calls as the batch stays
//! open ([`TxRing::bytes_mut`]), and publishes it ([`TxRing::commit`], [`TxRing::publish`]). It may
//! hold several reservations, as a session holds the batch it keeps open and a frame that leaves
//! meanwhile. A commit has no failure path: everything that can be refused is refused at the
//! reservation, before a byte is accepted into it.
//!
//! Records leave in the order they were reserved: the reader takes the first record once it is
//! published, whole ([`TxRing::take_record`]) or as far as the wire takes it
//! ([`TxRing::take_record_part`]), and what the wire did not take stays first, the ring's one tail.
//! A record a datagram wire carries whole and at once is sent as it is published, out of its turn
//! ([`TxRing::take_now`]); its bytes come back in turn.
//!
//! The bounds are moved under a hold that each side takes for a few loads and stores and never
//! across a call of its own; the bytes are written and read outside it, a reservation and the
//! record the reader takes lying in parts of the ring the bounds give to one side alone.

use core::cell::UnsafeCell;
use core::cmp::min;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::byte_cells::CellFlag;
use crate::link::SESSION_TX_SLOTS;

/// The most records a ring holds at once: the reservations a session holds on its link at once
/// ([`SESSION_TX_SLOTS`]), and the record a stream link owes the rest of.
pub const RING_RECORDS: usize = SESSION_TX_SLOTS + 1;

/// What became of a record. `Gone` first, so a book of no record is all zero bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Sent out of turn or let go: its bytes come back once the records before it are taken.
    Gone,
    /// The writer's, being written.
    Reserved,
    /// The reader's to take, its wire bytes `from .. end` of the record.
    Published { from: usize, end: usize },
}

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

/// The records of the ring, oldest first, in a circle of [`RING_RECORDS`] places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Book {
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
    fn place(&self, len: usize, need: usize) -> Option<usize> {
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

    /// Whether a record in `state` is in the book.
    fn any(&self, state: impl Fn(&State) -> bool) -> bool {
        (0..self.count).any(|nth| self.nth(nth).is_some_and(|record| state(&record.state)))
    }

    /// Whether no record is published, waiting for the reader.
    fn none_published(&self) -> bool {
        !self.any(|state| matches!(state, State::Published { .. }))
    }

    /// Whether the writer holds a reserved record.
    fn any_reserved(&self) -> bool {
        self.any(|state| *state == State::Reserved)
    }

    /// Book a record of `want` bytes in a ring of `len`: its place and where it starts.
    fn reserve(&mut self, len: usize, want: usize) -> Option<(usize, usize)> {
        self.settle();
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
    fn reserved(&self, index: usize) -> Option<(usize, usize)> {
        self.live(index)
            .filter(|record| record.state == State::Reserved)
            .map(|record| (record.at, record.room))
    }

    /// Whether `reservation` names a record the writer holds.
    fn holds(&self, reservation: &Reservation) -> bool {
        self.reserved(reservation.index) == Some((reservation.at, reservation.room))
    }

    /// Whether `reservation` is the oldest record.
    fn leads(&mut self, reservation: &Reservation) -> bool {
        self.settle();
        self.count > 0 && self.first == reservation.index && self.holds(reservation)
    }

    /// Where what is left of the oldest record's wire bytes lies, how many of them the reader has
    /// taken and its mark, where it is published.
    #[inline(never)]
    fn first(&mut self) -> Option<(usize, usize, usize, u8)> {
        self.settle();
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
    fn publish(&mut self, reservation: &Reservation, from: usize, end: usize, mark: u8) -> usize {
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
    fn forget(&mut self, reservation: &Reservation) {
        if !self.holds(reservation) {
            return;
        }
        if let Some(record) = self.records.get_mut(reservation.index) {
            record.state = State::Gone;
        }
        self.settle();
    }

    /// The reader took `taken` more bytes of the oldest record, `whole` where that is the rest.
    fn took(&mut self, taken: usize, whole: bool) {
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

/// A reservation of the writer's ([`TxRing::reserve`]): ended by its commit or its abort, which
/// take it. Kept across the calls a batch stays open.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a reservation holds bytes of the ring until it is committed or aborted"]
pub struct Reservation {
    /// The address of the ring's bytes, so a reservation of one ring opens nothing of another.
    ring: usize,
    index: usize,
    at: usize,
    room: usize,
}

impl Reservation {
    /// The bytes the record may hold.
    pub fn room(&self) -> usize {
        self.room
    }

    /// The record's place among the ring's ([`TxRing::resume`]).
    pub fn index(&self) -> usize {
        self.index
    }
}

/// What [`TxRing::reserve_clear`] found: a ring that owes its reader a published record, which
/// reserved nothing, or one that owes none and granted the reservation or had no room for it.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a granted reservation holds bytes of the ring until it is committed or aborted"]
pub enum Clear<T> {
    /// A published record waits to be taken: nothing was reserved.
    Owed,
    /// Nothing is owed, and the reservation was granted.
    Granted(T),
    /// Nothing is owed, and the ring has no room for the reservation, or it asked for none.
    Full,
}

/// What [`TxRing::publish_through`] did with a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Through {
    /// The bytes published ([`TxRing::publish_marked`]).
    pub published: usize,
    /// The bytes of them the writer's `write` took; `None` where it was not handed them, the
    /// record not leading or another reader taking.
    pub taken: Option<usize>,
    /// Whether a published record waits to be taken once the call returns: the rest of this one,
    /// or one behind it.
    pub owes: bool,
}

/// A bipartite ring of records over bytes lent for `'a`, shared by one writer and one reader.
/// `F` is the flag its holds are kept in: an atomic where the two sides are two threads, a cell
/// where they are one or where one lock of their holder already keeps them apart.
pub struct TxRing<'a, F: CellFlag> {
    base: NonNull<u8>,
    len: usize,
    book: UnsafeCell<Book>,
    /// Whether a side is moving the bounds now.
    held: F,
    /// Whether a reader is taking a record now.
    reading: F,
    bytes: PhantomData<&'a mut [u8]>,
}

impl<F: CellFlag> core::fmt::Debug for TxRing<'_, F> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("TxRing")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

// SAFETY: the bounds are reached only under the hold, taken with acquire order and let go with
// release order, so each side sees the other's moves whole; the bytes a side reaches outside the
// hold are a reservation (the writer's alone until its commit) and the record the reader takes
// (the reader's alone, one reader at a time by `reading`, until it is taken). A flag that is not
// shared between threads (a cell) makes the ring neither `Send` nor `Sync`.
unsafe impl<F: CellFlag + Sync> Sync for TxRing<'_, F> {}
// SAFETY: as above; the bytes are lent for `'a` to the ring alone.
unsafe impl<F: CellFlag + Send> Send for TxRing<'_, F> {}

impl<'a, F: CellFlag> TxRing<'a, F> {
    /// An empty ring over `bytes`.
    pub fn over(bytes: &'a mut [u8]) -> Self {
        let len = bytes.len();
        // SAFETY: the bytes are borrowed mutably for `'a`, so they are the ring's alone and stay
        // where they are while it lives.
        unsafe { Self::over_raw(NonNull::from(bytes).cast::<u8>(), len) }
    }

    /// An empty ring over the `len` bytes at `base`: what a holder of bytes it gives back itself
    /// (a link's transmit memory, of the heap or of a table) lays its ring over.
    ///
    /// # Safety
    ///
    /// The `len` bytes at `base` are valid for reads and writes, stay where they are and are
    /// reached by nothing but the ring for `'a`.
    pub unsafe fn over_raw(base: NonNull<u8>, len: usize) -> Self {
        Self {
            len,
            base,
            book: UnsafeCell::new(Book {
                records: [Record::NONE; RING_RECORDS],
                first: 0,
                count: 0,
                part: 0,
            }),
            held: F::new(false),
            reading: F::new(false),
            bytes: PhantomData,
        }
    }

    /// The bytes the ring is laid over.
    pub fn capacity(&self) -> usize {
        self.len
    }

    /// The most bytes one record of this ring holds: all of them.
    pub fn max_record(&self) -> usize {
        self.len
    }

    /// Nothing published is left to take.
    #[inline(never)]
    pub fn is_empty(&self) -> bool {
        self.with_book(|book| book.none_published())
    }

    /// Whether the writer holds a reservation.
    #[inline(never)]
    pub fn holds_reservation(&self) -> bool {
        self.with_book(|book| book.any_reserved())
    }

    /// Whether a reservation of `want` bytes would be granted now. Changes nothing.
    #[inline(never)]
    pub fn has_room(&self, want: usize) -> bool {
        let len = self.len;
        want != 0 && self.with_book(|book| book.place(len, want).is_some())
    }

    fn address(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// Whether `reservation` is one the writer of this ring holds.
    #[inline(never)]
    fn holds(&self, reservation: &Reservation) -> bool {
        reservation.ring == self.address() && self.with_book(|book| book.holds(reservation))
    }

    /// Move the bounds with `f`, under the hold: a side waits only for the other's few loads and
    /// stores, never for a call. Every operation that takes the hold is out of line, so a link
    /// that calls it from several of its steps holds one body of the hold for each operation.
    fn with_book<R>(&self, f: impl FnOnce(&mut Book) -> R) -> R {
        self.take_hold();
        // SAFETY: the hold is this side's until the store below, so nothing else reaches the
        // bounds, and `f` is handed no way back to the ring.
        let answer = f(unsafe { &mut *self.book.get() });
        self.held.store(false, Ordering::Release);
        answer
    }

    /// Take the hold, waiting out the other side's few loads and stores. One body for every
    /// operation, each of which inlined the flag's exchange and its wait.
    #[inline(never)]
    fn take_hold(&self) {
        while !self.held.take() {
            core::hint::spin_loop();
        }
    }

    /// The ring's bytes `from .. to`, or none where they are not inside it.
    ///
    /// # Safety
    ///
    /// No other reference to those bytes lives while the answer does: they are a reservation of
    /// the writer's or the record the reader takes.
    #[allow(clippy::mut_from_ref)]
    unsafe fn part(&self, from: usize, to: usize) -> &mut [u8] {
        if from > to || to > self.len {
            return &mut [];
        }
        // SAFETY: `from .. to` lies inside the `len` bytes lent for `'a` at `base` (checked
        // above), and the caller holds them alone.
        unsafe {
            core::slice::from_raw_parts_mut(self.base.as_ptr().add(from), to.wrapping_sub(from))
        }
    }

    /// Reserve a record of `want` bytes, contiguous: behind the newest record where the bytes
    /// there hold it, at the front where they do not and the front holds it before the oldest
    /// record, and refused otherwise, as it is where the ring holds [`RING_RECORDS`] records
    /// already and for a `want` of nothing. A refusal changes nothing.
    #[inline(never)]
    pub fn reserve(&self, want: usize) -> Option<Reservation> {
        if want == 0 {
            return None;
        }
        let len = self.len;
        let (index, at) = self.with_book(|book| book.reserve(len, want))?;
        Some(Reservation {
            ring: self.address(),
            index,
            at,
            room: want,
        })
    }

    /// The reservation of the record at `index` ([`Reservation::index`]), where the writer
    /// reserved it and has neither published nor let it go: what a writer that named its
    /// reservation by its place, as a link names the slot it lent its session, takes it back by.
    ///
    /// # Safety
    ///
    /// No other [`Reservation`] of that record lives: the one the writer was given was handed
    /// back by the name it was lent under, and is not used again.
    #[inline(never)]
    pub unsafe fn resume(&self, index: usize) -> Option<Reservation> {
        let (at, room) = self.with_book(|book| book.reserved(index))?;
        Some(Reservation {
            ring: self.address(),
            index,
            at,
            room,
        })
    }

    /// [`Self::resume`], with the record's bytes handed to `f` before the reservation is answered:
    /// a writer that seals its frame as it hands it back finds the record reserved once, where
    /// [`Self::bytes_mut`] would take the hold to ask again. `f` runs outside the hold.
    ///
    /// # Safety
    ///
    /// As [`Self::resume`].
    #[inline(never)]
    pub unsafe fn resume_with<T>(
        &self,
        index: usize,
        f: impl FnOnce(&mut [u8]) -> T,
    ) -> Option<(Reservation, T)> {
        let (at, room) = self.with_book(|book| book.reserved(index))?;
        // SAFETY: the record is reserved, and by the caller's word no other reservation of it
        // lives: its bytes are the writer's alone until it publishes or lets it go, which takes the
        // reservation answered here.
        let answer = f(unsafe { self.part(at, at.saturating_add(room)) });
        let reservation = Reservation {
            ring: self.address(),
            index,
            at,
            room,
        };
        Some((reservation, answer))
    }

    /// The bytes of `reservation`, written for as many calls as the batch in it stays open: none
    /// for a reservation this ring does not hold.
    pub fn bytes_mut<'r>(&'r self, reservation: &'r mut Reservation) -> &'r mut [u8] {
        if !self.holds(reservation) {
            return &mut [];
        }
        // SAFETY: the bytes are a reservation of the writer's, which no reader reaches until it is
        // published, and the borrow of the reservation, which is not `Clone`, is the only way to
        // them.
        unsafe {
            self.part(
                reservation.at,
                reservation.at.saturating_add(reservation.room),
            )
        }
    }

    /// Where the bytes of `reservation` start, for a writer that hands them on as a pointer: null
    /// for a reservation of another ring. Reaches nothing, so it takes no hold; what is written
    /// through it is the writer's to keep inside the reservation.
    pub fn start(&self, reservation: &Reservation) -> *mut u8 {
        if reservation.ring != self.address() {
            return core::ptr::null_mut();
        }
        self.base.as_ptr().wrapping_add(reservation.at)
    }

    /// The bytes of `reservation` as they are written: none for a reservation this ring does not
    /// hold.
    pub fn bytes<'r>(&'r self, reservation: &'r Reservation) -> &'r [u8] {
        if !self.holds(reservation) {
            return &[];
        }
        // SAFETY: as [`Self::bytes_mut`]'s; the reservation is borrowed shared here, so no write
        // through `bytes_mut` lives beside this read.
        unsafe {
            self.part(
                reservation.at,
                reservation.at.saturating_add(reservation.room),
            )
        }
    }

    /// Whether `reservation` is the oldest record, which nothing reserved before it holds back: a
    /// record published now leaves first.
    #[inline(never)]
    pub fn leads(&self, reservation: &Reservation) -> bool {
        reservation.ring == self.address() && self.with_book(|book| book.leads(reservation))
    }

    /// The mark of the first record, where it is published: what its writer marked it with
    /// ([`Self::publish_marked`]), read before it is taken.
    #[inline(never)]
    pub fn first_mark(&self) -> Option<u8> {
        self.with_book(|book| book.first().map(|first| first.3))
    }

    /// Publish the first `len` bytes of `reservation`: [`Self::publish`] from its first byte.
    pub fn commit(&self, reservation: Reservation, len: usize) -> usize {
        self.publish(reservation, 0, len)
    }

    /// Publish bytes `from .. end` of `reservation`, cut to what it holds, as the record's wire
    /// bytes, to leave once the records reserved before it have: the bytes published. The newest
    /// record gives back the room behind `end`. A span of no byte publishes nothing and lets the
    /// reservation go, as [`Self::abort`] does, and so does a reservation this ring does not hold.
    /// Never refused.
    pub fn publish(&self, reservation: Reservation, from: usize, end: usize) -> usize {
        self.publish_marked(reservation, from, end, 0)
    }

    /// [`Self::publish`], the record marked with `mark` for its reader ([`Self::first_mark`]): a
    /// link that writes each record to a wire of its own picking (a QUIC stream per priority)
    /// marks which.
    #[inline(never)]
    pub fn publish_marked(
        &self,
        reservation: Reservation,
        from: usize,
        end: usize,
        mark: u8,
    ) -> usize {
        let end = min(end, reservation.room);
        let from = min(from, end);
        if from == end {
            self.abort(reservation);
            return 0;
        }
        if reservation.ring != self.address() {
            return 0;
        }
        self.with_book(|book| book.publish(&reservation, from, end, mark))
    }

    /// [`Self::publish_marked`], and where the record then leads (nothing reserved or published
    /// before it waits) and no reader is taking, its wire bytes handed to `write` at once, the
    /// writer the ring's one reader for that call: a link that writes each frame as it is handed
    /// back does not walk the ring from its first record again to find the one it just published.
    /// `write` answers how many bytes it took, counted as [`Self::take_record_part`] counts them,
    /// the rest staying first. Two takes of the hold, where the publish and a reader's take are
    /// three, and a reader's question whether anything is owed one more.
    #[inline(never)]
    pub fn publish_through(
        &self,
        reservation: Reservation,
        from: usize,
        end: usize,
        mark: u8,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> Through {
        let end = min(end, reservation.room);
        let from = min(from, end);
        if from == end || reservation.ring != self.address() {
            self.abort(reservation);
            return Through {
                published: 0,
                taken: None,
                owes: self.first_mark().is_some(),
            };
        }
        let reading = self.reading.take();
        let (published, first, owes) = self.with_book(|book| {
            let published = book.publish(&reservation, from, end, mark);
            let first = book.first();
            let leads = published != 0 && book.first == reservation.index;
            (
                published,
                first.filter(|_| reading && leads),
                first.is_some(),
            )
        });
        let Some((at, to, _, _)) = first else {
            if reading {
                self.reading.store(false, Ordering::Release);
            }
            return Through {
                published,
                taken: None,
                owes,
            };
        };
        // SAFETY: the record is published and the oldest: the writer reaches none of it, and
        // `reading` makes this the one reader until it is let go below.
        let rest: &[u8] = unsafe { self.part(at, to) };
        let taken = min(write(rest), rest.len());
        let whole = taken == rest.len();
        let owes = self.with_book(|book| {
            book.took(taken, whole);
            book.first().is_some()
        });
        self.reading.store(false, Ordering::Release);
        Through {
            published,
            taken: Some(taken),
            owes,
        }
    }

    /// [`Self::reserve`] where no published record waits for the reader, both asked under one take
    /// of the hold: [`Clear::Owed`], nothing reserved, where one waits. A link that writes what it
    /// owes before it lends asks it this way, and walks what it owes only where it owes.
    #[inline(never)]
    pub fn reserve_clear(&self, want: usize) -> Clear<Reservation> {
        let len = self.len;
        let booked = self.with_book(|book| {
            if book.first().is_some() {
                return None;
            }
            Some(if want == 0 {
                None
            } else {
                book.reserve(len, want)
            })
        });
        match booked {
            None => Clear::Owed,
            Some(None) => Clear::Full,
            Some(Some((index, at))) => Clear::Granted(Reservation {
                ring: self.address(),
                index,
                at,
                room: want,
            }),
        }
    }

    /// Let `reservation` go, publishing nothing of it.
    pub fn abort(&self, reservation: Reservation) {
        self.forget(&reservation);
    }

    /// Hand `send` bytes `from .. end` of `reservation`, cut to what it holds, and let the record
    /// go: a record a datagram wire carries whole and at once leaves as it is published, out of
    /// its turn, and its bytes come back in turn. `None`, nothing sent, for a span of no byte and
    /// a reservation this ring does not hold, which is let go either way.
    pub fn take_now<T>(
        &self,
        reservation: Reservation,
        from: usize,
        end: usize,
        send: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        let end = min(end, reservation.room);
        let from = min(from, end);
        let sent = (from < end && self.holds(&reservation)).then(|| {
            let at = reservation.at;
            // SAFETY: the bytes are the reservation's, the writer's alone until it lets it go
            // below.
            send(unsafe { self.part(at.saturating_add(from), at.saturating_add(end)) })
        });
        self.forget(&reservation);
        sent
    }

    /// The record of `reservation` is gone, its bytes back once the records before it are.
    #[inline(never)]
    fn forget(&self, reservation: &Reservation) {
        if reservation.ring != self.address() {
            return;
        }
        self.with_book(|book| book.forget(reservation));
    }

    /// Hand `send` the wire bytes of the first record, where it is published and the reader has
    /// taken none of it, and take the record when it answers that it was sent: the bytes taken.
    pub fn take_record(&self, send: impl FnOnce(&[u8]) -> bool) -> usize {
        self.take_first(|rest, part| {
            if part == 0 && send(rest) {
                rest.len()
            } else {
                0
            }
        })
    }

    /// Hand `write` what is left of the first record's wire bytes, where it is published, and
    /// count as many as it answers it took, no more than it was handed: once they are taken whole,
    /// the record is taken and the next one is first. What a stream link writes its records by, a
    /// short write leaving the rest of one record, the ring's one tail, first. The bytes taken;
    /// zero where the first record is not published or another reader is taking.
    pub fn take_record_part(&self, write: impl FnOnce(&[u8]) -> usize) -> usize {
        self.take_first(|rest, _| write(rest))
    }

    /// Hand `f` what is left of the first record's wire bytes and the reader's progress in them,
    /// and count as many as it answers, no more than it was handed.
    fn take_first(&self, f: impl FnOnce(&[u8], usize) -> usize) -> usize {
        let Some((from, to, part)) = self.begin_take() else {
            return 0;
        };
        // SAFETY: the record is published and the oldest: the writer reaches none of it, and
        // `reading` makes this the one reader until `end_take` lets it go.
        let rest: &[u8] = unsafe { self.part(from, to) };
        let taken = min(f(rest, part), rest.len());
        self.end_take(taken, taken == rest.len());
        taken
    }

    /// Where what is left of the first record's wire bytes lies and how many of them the reader
    /// has taken, the reader becoming the one reader until [`Self::end_take`]: none, and no reader
    /// held, where the first record is not published or another reader is taking.
    #[inline(never)]
    fn begin_take(&self) -> Option<(usize, usize, usize)> {
        if !self.reading.take() {
            return None;
        }
        let first = self
            .with_book(|book| book.first())
            .map(|(from, to, part, _)| (from, to, part));
        if first.is_none() {
            self.reading.store(false, Ordering::Release);
        }
        first
    }

    /// The reader took `taken` more bytes of the first record, `whole` where that is the rest,
    /// and is no longer the one reader.
    #[inline(never)]
    fn end_take(&self, taken: usize, whole: bool) {
        self.with_book(|book| book.took(taken, whole));
        self.reading.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::Cell;
    use std::vec::Vec;

    use super::{Clear, Through, TxRing, RING_RECORDS};

    type Ring<'a> = TxRing<'a, Cell<bool>>;

    /// Reserve `payload.len()` bytes, write `payload` and commit it whole.
    fn put(ring: &Ring<'_>, payload: &[u8]) {
        let mut reserved = ring.reserve(payload.len()).expect("room for the record");
        ring.bytes_mut(&mut reserved).copy_from_slice(payload);
        assert_eq!(ring.commit(reserved, payload.len()), payload.len());
    }

    /// Take the first record whole, answering its bytes.
    fn next_record(ring: &Ring<'_>) -> Option<Vec<u8>> {
        let mut seen = None;
        ring.take_record(|bytes| {
            seen = Some(bytes.to_vec());
            true
        });
        seen
    }

    /// A commit publishes the bytes written and no more than the reservation held, and the reader
    /// takes them as they lie. Turned red by a commit that publishes the whole room.
    #[test]
    fn a_record_is_published_as_written() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        let mut reserved = ring.reserve(8).expect("room");
        ring.bytes_mut(&mut reserved)[..3].copy_from_slice(b"abc");
        assert_eq!(ring.commit(reserved, 3), 3, "published as written");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"abc"[..]));
        assert!(ring.is_empty());
    }

    /// A reservation the free bytes do not hold is refused and changes nothing, as are a
    /// reservation of nothing, one past the ring and one more than the book holds records. Turned
    /// red by a reservation that runs over the bytes the reader has not taken.
    #[test]
    fn a_reservation_past_the_free_bytes_is_refused_and_changes_nothing() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"0123456789ab");
        assert!(
            ring.reserve(5).is_none(),
            "4 bytes are free behind the record"
        );
        assert!(!ring.holds_reservation());
        let held = ring
            .reserve(4)
            .expect("CONTROL: 4 bytes hold a record of 4");
        ring.abort(held);
        assert!(ring.reserve(0).is_none());
        assert_eq!(next_record(&ring).as_deref(), Some(&b"0123456789ab"[..]));
        assert!(ring.reserve(17).is_none());
        let mut held = Vec::new();
        for _ in 0..RING_RECORDS {
            held.push(ring.reserve(1).expect("a place in the book"));
        }
        assert!(
            ring.reserve(1).is_none(),
            "every place of the book holds a record"
        );
        for reserved in held {
            ring.abort(reserved);
        }
        assert!(
            ring.reserve(16).is_some(),
            "CONTROL: the ring is whole again"
        );
    }

    /// Where the end is too short a record is reserved at the front, but only where the front
    /// holds it before the oldest record; the reader takes the back first and the front after.
    /// Turned red by a front reservation over untaken bytes, or a reader that takes the front
    /// before the back.
    #[test]
    fn a_record_wraps_to_the_front_only_where_the_front_is_free() {
        let mut bytes = [0u8; 12];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"aaaaa");
        put(&ring, b"bbbb");
        assert!(
            ring.reserve(4).is_none(),
            "3 bytes left at the end, and the front is untaken"
        );
        assert_eq!(next_record(&ring).as_deref(), Some(&b"aaaaa"[..]));
        put(&ring, b"cccc");
        assert_eq!(
            next_record(&ring).as_deref(),
            Some(&b"bbbb"[..]),
            "the back first"
        );
        assert_eq!(
            next_record(&ring).as_deref(),
            Some(&b"cccc"[..]),
            "then the front"
        );
    }

    /// Records leave in the order they were reserved, whatever order they are published in: a
    /// record published behind one still being written waits for it. Turned red by a reader that
    /// takes records in the order they were published.
    #[test]
    fn records_leave_in_the_order_they_were_reserved() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        let mut open = ring.reserve(8).expect("the open batch");
        let mut meanwhile = ring.reserve(4).expect("a frame that leaves meanwhile");
        ring.bytes_mut(&mut meanwhile)[..1].copy_from_slice(b"k");
        ring.commit(meanwhile, 1);
        assert_eq!(next_record(&ring), None, "behind the open batch");
        ring.bytes_mut(&mut open)[..2].copy_from_slice(b"ab");
        ring.commit(open, 2);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"ab"[..]));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"k"[..]));
        assert!(ring.is_empty());
    }

    /// A record let go before one published behind it is passed over, and its bytes come back.
    /// Turned red by a reader held by a record let go.
    #[test]
    fn a_record_let_go_is_passed_over() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let open = ring.reserve(8).expect("room");
        put(&ring, b"next");
        ring.abort(open);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"next"[..]));
        assert!(ring.reserve(16).is_some(), "every byte is back");
    }

    /// A record sent at once leaves out of its turn, ahead of a record reserved before it, and
    /// its bytes come back in turn. Turned red by a send that waits its turn, or bytes given back
    /// while a record before them lives.
    #[test]
    fn a_record_sent_at_once_leaves_out_of_turn() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let mut open = ring.reserve(8).expect("the open batch");
        let mut datagram = ring.reserve(4).expect("a datagram");
        let behind = ring.reserve(4).expect("a record behind it");
        ring.bytes_mut(&mut datagram)[..3].copy_from_slice(b"dgm");
        let mut wire = Vec::new();
        assert_eq!(
            ring.take_now(datagram, 1, 3, |sent| wire.extend_from_slice(sent)),
            Some(())
        );
        assert_eq!(wire, b"gm");
        assert!(!ring.has_room(1), "its bytes wait behind the open batch");
        ring.abort(behind);
        ring.bytes_mut(&mut open)[..1].copy_from_slice(b"o");
        ring.commit(open, 1);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"o"[..]));
        assert!(ring.reserve(16).is_some(), "every byte is back");
        let nothing = Ring::over(&mut [0u8; 4]).reserve(2).expect("room");
        assert_eq!(ring.take_now(nothing, 0, 2, |_| ()), None, "another ring's");
    }

    /// The oldest record leads, and a record reserved behind it does not until the records before
    /// it are gone; the first record's mark is read as it was published. Turned red by a record
    /// that leads with another before it, or a mark lost at the publish.
    #[test]
    fn the_oldest_record_leads_and_carries_its_mark() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let open = ring.reserve(4).expect("room");
        let mut next = ring.reserve(4).expect("room");
        assert!(ring.leads(&open));
        assert!(!ring.leads(&next), "behind the open record");
        ring.bytes_mut(&mut next)[..1].copy_from_slice(b"n");
        ring.abort(open);
        assert!(ring.leads(&next));
        assert_eq!(ring.first_mark(), None, "not published yet");
        ring.publish_marked(next, 0, 1, 5);
        assert_eq!(ring.first_mark(), Some(5));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"n"[..]));
        assert_eq!(ring.first_mark(), None);
    }

    /// The reader takes the bytes published, from where the writer sealed the head of its frame to
    /// its end. Turned red by a reader that starts at the record's first byte.
    #[test]
    fn a_record_is_written_from_where_it_was_sealed() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let mut held = ring.reserve(8).expect("room");
        ring.bytes_mut(&mut held)[..5].copy_from_slice(b"--hdr");
        assert_eq!(ring.publish(held, 2, 5), 3);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"hdr"[..]));
    }

    /// A commit is taken whatever the ring holds, and a commit of nothing publishes nothing and
    /// lets the reservation go. Turned red by a commit that answers a refusal or holds the bytes.
    #[test]
    fn a_commit_is_never_refused() {
        let mut bytes = [0u8; 8];
        let ring = Ring::over(&mut bytes);
        let mut last = ring.reserve(4).expect("room");
        put(&ring, b"full");
        assert!(!ring.has_room(1), "nothing more is reserved");
        ring.bytes_mut(&mut last).copy_from_slice(b"last");
        assert_eq!(ring.commit(last, 4), 4, "taken with the ring full");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"last"[..]));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"full"[..]));
        let empty = ring.reserve(4).expect("room");
        assert_eq!(ring.commit(empty, 0), 0);
        assert!(ring.is_empty());
        assert!(!ring.holds_reservation());
    }

    /// The newest record gives back the room it did not publish, so the next one is placed right
    /// behind it. Turned red by a record that keeps its whole reservation.
    #[test]
    fn the_newest_record_gives_back_what_it_did_not_publish() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let mut batch = ring.reserve(16).expect("the whole ring");
        ring.bytes_mut(&mut batch)[..4].copy_from_slice(b"four");
        ring.commit(batch, 4);
        assert!(ring.reserve(12).is_some(), "twelve bytes behind it");
    }

    /// A wire that takes part of a record keeps its place in it, and the record is taken only once
    /// it is written whole, the next one first after it. Turned red by a part read that loses its
    /// place, or a record taken before its end.
    #[test]
    fn a_record_taken_in_part_is_finished_before_the_next() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"abcdef");
        put(&ring, b"gh");
        let mut wire = Vec::new();
        let mut write = |most: usize| {
            ring.take_record_part(|rest| {
                let n = most.min(rest.len());
                wire.extend_from_slice(&rest[..n]);
                n
            })
        };
        assert_eq!(write(4), 4);
        assert_eq!(write(0), 0, "a wire that takes nothing moves nothing");
        assert_eq!(write(9), 2, "the rest of the first record, not the next");
        assert_eq!(write(9), 2);
        assert_eq!(write(9), 0, "nothing is left to take");
        assert!(ring.is_empty());
        assert_eq!(wire, b"abcdefgh");
        put(&ring, b"ij");
        assert_eq!(ring.take_record_part(|_| 1), 1);
        assert_eq!(
            ring.take_record(|_| true),
            0,
            "a record begun is not taken whole"
        );
    }

    /// A record the wire would not take is left whole, first. Turned red by a record taken that
    /// was not sent.
    #[test]
    fn a_record_not_sent_stays_first() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"held");
        assert_eq!(ring.take_record(|_| false), 0);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"held"[..]));
    }

    /// The room a reservation would find is answered as the reservation would be, and asking it
    /// reserves nothing. Turned red by an answer of room past the free bytes, or one that holds a
    /// reservation.
    #[test]
    fn room_is_answered_as_a_reservation_would_be() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        assert!(ring.has_room(16));
        assert!(!ring.has_room(17));
        assert!(!ring.has_room(0));
        put(&ring, b"0123456789");
        assert!(!ring.has_room(7), "6 bytes are free behind the record");
        assert!(ring.has_room(6));
        assert!(!ring.holds_reservation());
    }

    /// A reservation of one ring, or one already ended, opens, publishes and lets go of nothing of
    /// another. Turned red by a ring that takes a reservation it did not grant.
    #[test]
    fn a_reservation_of_another_ring_opens_nothing() {
        let mut mine = [0u8; 16];
        let mut theirs = [0u8; 16];
        let ring = Ring::over(&mut mine);
        let other = Ring::over(&mut theirs);
        let mut foreign = other.reserve(4).expect("room");
        assert!(ring.bytes_mut(&mut foreign).is_empty());
        assert_eq!(ring.commit(foreign, 4), 0);
        assert!(other.holds_reservation(), "still the other ring's");
        let held = ring.reserve(4).expect("room");
        // SAFETY: `held` is not used again: the one taken back stands for it.
        let again = unsafe { ring.resume(held.index()) }.expect("reserved");
        assert_eq!(again, held);
        assert_eq!(ring.commit(again, 4), 4);
        // SAFETY: as above; the record is published, so nothing is taken back.
        assert!(unsafe { ring.resume(0) }.is_none());
    }

    /// A record published as it leads is handed to the writer's `write` at once and taken as far as
    /// it took, the rest first; one published behind a record still reserved is not handed over and
    /// is not owed until that record goes. Turned red by a record written through out of its turn,
    /// a part write that loses the rest, or an answer of nothing owed with the rest still there.
    #[test]
    fn a_record_that_leads_is_written_through_as_it_is_published() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        let mut open = ring.reserve(8).expect("the open batch");
        let mut behind = ring.reserve(4).expect("a frame behind it");
        ring.bytes_mut(&mut behind)[..2].copy_from_slice(b"kk");
        let mut handed = 0;
        assert_eq!(
            ring.publish_through(behind, 0, 2, 0, |_| {
                handed += 1;
                2
            }),
            Through {
                published: 2,
                taken: None,
                owes: false
            },
            "behind the open batch, which is not published"
        );
        assert_eq!(handed, 0);
        ring.bytes_mut(&mut open)[..4].copy_from_slice(b"open");
        let mut wire = Vec::new();
        assert_eq!(
            ring.publish_through(open, 0, 4, 0, |rest| {
                wire.extend_from_slice(&rest[..3]);
                3
            }),
            Through {
                published: 4,
                taken: Some(3),
                owes: true
            },
            "the rest of it, and the frame behind it"
        );
        assert_eq!(wire, b"ope");
        assert_eq!(
            next_record(&ring),
            None,
            "a record begun is not taken whole"
        );
        assert_eq!(ring.take_record_part(|rest| rest.len()), 1);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"kk"[..]));
        assert!(ring.is_empty());
        let mut last = ring.reserve(4).expect("room");
        ring.bytes_mut(&mut last)[..1].copy_from_slice(b"z");
        assert_eq!(
            ring.publish_through(last, 0, 1, 0, |rest| rest.len()),
            Through {
                published: 1,
                taken: Some(1),
                owes: false
            },
            "CONTROL: written whole, nothing is left"
        );
        assert!(ring.is_empty() && ring.reserve(32).is_some());
    }

    /// A reservation is granted at one ask only where nothing published waits for the reader, and
    /// one refused for that reserves nothing. Turned red by a reservation granted ahead of what is
    /// owed, or a ring that owes nothing answered as owing.
    #[test]
    fn a_reservation_is_asked_clear_of_what_is_owed() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let held = ring.reserve(4).expect("room");
        assert!(
            matches!(ring.reserve_clear(16), Clear::Full),
            "a reserved record is not owed, and holds its room"
        );
        ring.abort(held);
        put(&ring, b"owed");
        assert_eq!(ring.reserve_clear(4), Clear::Owed);
        assert!(!ring.holds_reservation(), "nothing reserved");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"owed"[..]));
        assert_eq!(ring.reserve_clear(0), Clear::Full, "a want of nothing");
        let Clear::Granted(granted) = ring.reserve_clear(16) else {
            panic!("CONTROL: an empty ring grants the whole of it");
        };
        assert_eq!(granted.room(), 16);
        ring.abort(granted);
    }

    /// A record taken back by its place is handed to the writer with its bytes, the same bytes a
    /// write through the reservation reaches. Turned red by bytes of another record, or a record
    /// no longer reserved taken back.
    #[test]
    fn a_record_taken_back_is_handed_over_with_its_bytes() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"ab");
        let held = ring.reserve(4).expect("room behind it");
        let index = held.index();
        // SAFETY: `held` is not used again: the one taken back stands for it.
        let (mut again, len) = unsafe {
            ring.resume_with(index, |room| {
                room.copy_from_slice(b"cdef");
                room.len()
            })
        }
        .expect("reserved");
        assert_eq!(len, 4);
        assert_eq!(ring.bytes_mut(&mut again), b"cdef");
        assert_eq!(again.index(), held.index());
        assert_eq!(ring.commit(again, 4), 4);
        // SAFETY: as above; the record is published, so nothing is taken back.
        assert!(unsafe { ring.resume_with(index, |_| ()) }.is_none());
        assert_eq!(next_record(&ring).as_deref(), Some(&b"ab"[..]));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"cdef"[..]));
    }

    /// One writer and one reader on two threads pass every record, in order, through a ring far
    /// shorter than what passes. Turned red by a reader that reads bytes the writer still writes.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_writer_and_a_reader_on_two_threads_pass_every_record_in_order() {
        use core::sync::atomic::AtomicBool;
        let mut bytes = [0u8; 64];
        let ring = TxRing::<AtomicBool>::over(&mut bytes);
        let records: u32 = 2_000;
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for n in 0..records {
                    let payload = n.to_le_bytes();
                    loop {
                        if let Some(mut held) = ring.reserve(payload.len()) {
                            ring.bytes_mut(&mut held).copy_from_slice(&payload);
                            ring.commit(held, payload.len());
                            break;
                        }
                        std::thread::yield_now();
                    }
                }
            });
            let mut next = 0u32;
            let mut wire = Vec::new();
            while next < records {
                ring.take_record_part(|rest| {
                    let n = rest.len().min(3);
                    wire.extend_from_slice(&rest[..n]);
                    n
                });
                while wire.len() >= 4 {
                    let word: [u8; 4] = wire[..4].try_into().expect("four bytes");
                    assert_eq!(u32::from_le_bytes(word), next);
                    wire.drain(..4);
                    next += 1;
                }
            }
        });
        assert!(ring.is_empty());
    }

    /// A reservation starts where its bytes lie, and a reservation of another ring starts nowhere
    /// in this one. Turned red by a start that ignores where the record lies, or one that answers
    /// for another ring's reservation.
    #[test]
    fn a_reservation_starts_where_its_bytes_lie() {
        let mut bytes = [0u8; 16];
        let mut others = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let other = Ring::over(&mut others);
        put(&ring, b"abcd");
        let mut reserved = ring.reserve(4).expect("room behind the record");
        let at = ring.bytes_mut(&mut reserved).as_mut_ptr();
        assert_eq!(ring.start(&reserved), at, "behind the first record");
        assert!(other.start(&reserved).is_null());
        ring.abort(reserved);
    }
}
