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
//! published, as far as the wire takes it ([`TxRing::take_record_part`]), and what the wire did not
//! take stays first, the ring's one tail.
//! A record a datagram wire carries whole and at once is sent as it is published, out of its turn
//! ([`TxRing::take_now`]); its bytes come back in turn.
//!
//! The bounds are moved under a hold that each side takes for a few loads and stores and never
//! across a call of its own; the bytes are written and read outside it, a reservation and the
//! record the reader takes lying in parts of the ring the bounds give to one side alone. The book
//! says whose each record is, the one reader's included: a reader takes the oldest record only
//! where it is published and no other takes of it, so nothing beside the book is held.

use core::cell::UnsafeCell;
use core::cmp::min;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

// A turn of a side's wait for the hold, which in the model checker's search gives way to the side
// that has it.
#[cfg(not(feature = "model"))]
use core::hint::spin_loop;
#[cfg(feature = "model")]
use wz_host_sync::spin_loop;

use crate::byte_cells::CellFlag;
use crate::caps::LINK_TX_BATCHES;
#[cfg(feature = "link-loss-count")]
use crate::link::LostFrames;
use crate::link::{Carried, SESSION_TX_SLOTS};

mod book;

/// What a writer says of the record it hands back: the mark its reader reads before it takes it
/// ([`TxRing::first_mark`]), and what the frame carries, which is counted where the record is
/// dropped unwritten ([`TxRing::take_unwritten`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marked {
    pub(crate) mark: u8,
    pub(crate) carried: Carried,
}

impl Marked {
    /// Marked `mark`, of a frame that carries `carried`.
    pub const fn of(mark: u8, carried: Carried) -> Self {
        Self { mark, carried }
    }
}

/// Marked, of a frame that carries no message of the session's.
impl From<u8> for Marked {
    fn from(mark: u8) -> Self {
        Self::of(mark, Carried::NONE)
    }
}

/// The book of a ring's records, one place for each record it may hold.
type Book = book::Book<RING_RECORDS>;

/// The most records a ring holds at once. Where the ring holds the session's batches alone, the
/// link lent every frame and one conduit writing at a time (`wz_ring_of_batches`), as many as it
/// holds batches ([`LINK_TX_BATCHES`]): at one the batch the session writes is the one the link
/// writes out, as zenoh-pico's transport keeps one write buffer, and past one the batches a window
/// filled wait there to leave together. Otherwise the reservations a session holds on its link at
/// once ([`SESSION_TX_SLOTS`]), and the record a stream link owes the rest of.
pub const RING_RECORDS: usize = if cfg!(wz_ring_of_batches) {
    LINK_TX_BATCHES
} else {
    SESSION_TX_SLOTS + 1
};

// A ring holds at least the record it writes.
const _: () = assert!(RING_RECORDS >= 1);

/// A reservation of the writer's ([`TxRing::reserve`]): ended by its commit or its abort, which
/// take it. Kept across the calls a batch stays open. It is the writer's hold on its bytes itself:
/// not `Clone`, and borrowing the bytes the ring is laid over for `'a`, so while one lives its
/// record is reserved and no other ring is laid over those bytes.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a reservation holds bytes of the ring until it is committed or aborted"]
pub struct Reservation<'a> {
    /// The address of the ring's bytes, so a reservation of one ring opens nothing of another.
    ring: usize,
    index: usize,
    at: usize,
    room: usize,
    bytes: PhantomData<&'a mut [u8]>,
}

impl Reservation<'_> {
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

/// What [`TxRing::hand_through`] did with a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Through {
    /// The frame's wire bytes: written through, published, or both.
    pub published: usize,
    /// The bytes of them the writer's `write` took; `None` where it was not handed them, the
    /// record not leading.
    pub taken: Option<usize>,
    /// Whether a published record waits to be taken once the call returns: the rest of this one,
    /// or one behind it.
    pub owes: bool,
}

/// A published record whose bytes do not lie in the ring: no write can leave it, so its link
/// ends as one whose wire failed a write, and the record is let go unwritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RingBroken;

/// A bipartite ring of records over bytes lent for `'a`, shared by one writer and one reader.
/// `F` is the flag its hold is kept in: an atomic where the two sides are two threads, a cell
/// where they are one or where one lock of their holder already keeps them apart.
pub struct TxRing<'a, F: CellFlag> {
    base: NonNull<u8>,
    len: usize,
    book: UnsafeCell<Book>,
    /// Whether a side is moving the bounds now.
    held: F,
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
// (the reader's alone, one reader at a time by the record's state, until it is left). A flag that is not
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
            book: UnsafeCell::new(Book::EMPTY),
            held: F::new(false),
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
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn is_empty(&self) -> bool {
        self.with_book(|book| !book.any_published())
    }

    /// Whether the writer holds a reservation.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn holds_reservation(&self) -> bool {
        self.with_book(|book| book.any_reserved())
    }

    /// Whether a published record waits behind a reservation the writer still holds.
    pub fn holds_back(&self) -> bool {
        self.with_book(|book| book.published_behind_reserved())
    }

    /// Whether a reservation of `want` bytes would be granted now. Changes nothing.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn has_room(&self, want: usize) -> bool {
        let len = self.len;
        want != 0 && self.with_book(|book| book.place(len, want).is_some())
    }

    /// Whether `records` reservations of up to `each` bytes would be granted now, one after
    /// another: a free place of the book for each, and their bytes together where one record of
    /// them would start, so each lies behind the one before it. Changes nothing. What a link asks
    /// before it promises room for frames it has not reserved yet, and every other reservation
    /// asks past them, so the room promised stays theirs.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn has_room_for_records(&self, records: usize, each: usize) -> bool {
        let len = self.len;
        let need = records.saturating_mul(each);
        need != 0
            && self.with_book(|book| book.has_places(records) && book.place(len, need).is_some())
    }

    fn address(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// Whether `reservation` is one of this ring's. It is reserved while it lives, so the book is
    /// not asked.
    fn granted(&self, reservation: &Reservation<'_>) -> bool {
        reservation.ring == self.address()
    }

    /// The reservation of the record at place `index`, its `room` bytes from `at`.
    fn reservation(&self, index: usize, at: usize, room: usize) -> Reservation<'a> {
        Reservation {
            ring: self.address(),
            index,
            at,
            room,
            bytes: PhantomData,
        }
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
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    fn take_hold(&self) {
        while !self.held.take() {
            spin_loop();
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
        if !self.holds(from, to) {
            return &mut [];
        }
        // SAFETY: `from .. to` lies inside the `len` bytes lent for `'a` at `base` (checked
        // above), and the caller holds them alone.
        unsafe {
            core::slice::from_raw_parts_mut(self.base.as_ptr().add(from), to.wrapping_sub(from))
        }
    }

    /// Whether the bytes `from .. to` lie in the ring.
    fn holds(&self, from: usize, to: usize) -> bool {
        from <= to && to <= self.len
    }

    /// Reserve a record of `want` bytes, contiguous: behind the newest record where the bytes
    /// there hold it, at the front where they do not and the front holds it before the oldest
    /// record, and refused otherwise, as it is where the ring holds [`RING_RECORDS`] records
    /// already and for a `want` of nothing. A refusal changes nothing.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn reserve(&self, want: usize) -> Option<Reservation<'a>> {
        if want == 0 {
            return None;
        }
        let len = self.len;
        let (index, at) = self.with_book(|book| book.reserve(len, want))?;
        Some(self.reservation(index, at, want))
    }

    /// The reservation of the record at `index` ([`Reservation::index`]), where the writer
    /// reserved it and has neither published nor let it go: what a writer that named its
    /// reservation by its place, as a link names the slot it lent its session, takes it back by.
    ///
    /// # Safety
    ///
    /// No other [`Reservation`] of that record lives: the one the writer was given was handed
    /// back by the name it was lent under, and is not used again.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub unsafe fn resume(&self, index: usize) -> Option<Reservation<'a>> {
        let (at, end) = self.with_book(|book| book.reserved(index))?;
        Some(self.reservation(index, at, end.saturating_sub(at)))
    }

    /// The bytes of `reservation`, written for as many calls as the batch in it stays open: none
    /// for a reservation of another ring. Takes no hold, as the reservation itself is the writer's
    /// hold on them.
    pub fn bytes_mut<'r>(&'r self, reservation: &'r mut Reservation<'_>) -> &'r mut [u8] {
        if !self.granted(reservation) {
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
    pub fn start(&self, reservation: &Reservation<'_>) -> *mut u8 {
        if !self.granted(reservation) {
            return core::ptr::null_mut();
        }
        self.base.as_ptr().wrapping_add(reservation.at)
    }

    /// The bytes of `reservation` as they are written: none for a reservation of another ring.
    pub fn bytes<'r>(&'r self, reservation: &'r Reservation<'_>) -> &'r [u8] {
        if !self.granted(reservation) {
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

    /// The mark of the first record, where it is published: what its writer marked it with
    /// ([`Self::publish_marked`]), read before it is taken.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn first_mark(&self) -> Option<u8> {
        self.with_book(|book| book.first_mark())
    }

    /// Publish the first `len` bytes of `reservation`: [`Self::publish`] from its first byte.
    pub fn commit(&self, reservation: Reservation<'_>, len: usize) -> usize {
        self.publish(reservation, 0, len)
    }

    /// Publish bytes `from .. end` of `reservation` as the record's wire bytes, to leave once the
    /// records reserved before it have: the bytes published. The room around them comes back. A
    /// span of no byte publishes nothing and lets the reservation go, as [`Self::abort`] does, and
    /// so does one that ends past what the reservation holds, refused whole; one of another ring
    /// publishes nothing either.
    pub fn publish(&self, reservation: Reservation<'_>, from: usize, end: usize) -> usize {
        self.publish_marked(reservation, from, end, 0)
    }

    /// [`Self::publish`], the record marked with `mark` for its reader ([`Self::first_mark`]): a
    /// link that writes each record to a wire of its own picking (a QUIC stream per priority)
    /// marks which.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn publish_marked(
        &self,
        reservation: Reservation<'_>,
        from: usize,
        end: usize,
        mark: u8,
    ) -> usize {
        if !self.granted(&reservation) {
            return 0;
        }
        // Cut to the reservation, the frame would reach its reader as bytes no reader can read.
        if end > reservation.room {
            self.with_book(|book| book.leave(reservation.index, 0, 0));
            return 0;
        }
        let from = min(from, end);
        let at = reservation.at;
        self.with_book(|book| {
            book.hand_back(
                reservation.index,
                at.saturating_add(from),
                at.saturating_add(end),
                mark,
            )
        });
        end.saturating_sub(from)
    }

    /// Hand the reservation at `index` back as a frame: `seal` is handed its bytes and whether
    /// the record leads (nothing reserved or published before it waits) and answers the wire bytes
    /// `from .. end` among them, and where it leads those bytes go to `write` from where they lie before the record is
    /// handed back, the writer taking what no reader can reach, as the oldest record is reserved.
    /// `write` answers how many it took, and the record is left with the rest: let go where it took
    /// them whole, published otherwise, the rest first. A record that does not lead is published to
    /// leave in its turn. Two takes of the hold either way; a frame the stream takes as it is handed
    /// back is never walked as the first record. What became of it; `None`, nothing published, where
    /// `index` names no reservation, and where `seal` refuses the frame (`None`, no byte, or bytes
    /// past the reservation's), the reservation then let go.
    ///
    /// # Safety
    ///
    /// No other [`Reservation`] of that record lives: the one the writer was given was handed
    /// back by the name it was lent under, and is not used again.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub unsafe fn hand_through(
        &self,
        index: usize,
        mark: impl Into<Marked>,
        seal: impl FnOnce(&mut [u8], bool) -> Option<(usize, usize)>,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> Option<Through> {
        let (at, until, leads) = self.with_book(|book| {
            let (at, until) = book.reserved(index)?;
            Some((at, until, book.leads(index)))
        })?;
        // SAFETY: the record is reserved, and by the caller's word no other reservation of it
        // lives: its bytes are the writer's alone until it is handed back below.
        let bytes = unsafe { self.part(at, until) };
        let sealed = seal(bytes, leads)
            .and_then(|(from, end)| Some((from, bytes.get(from..end)?)))
            .filter(|(_, rest)| !rest.is_empty());
        let Some((from, rest)) = sealed else {
            self.with_book(|book| book.leave(index, 0, 0));
            return None;
        };
        let taken = leads.then(|| min(write(rest), rest.len()));
        // Every sum is of bytes of the record, inside the ring.
        let from = at.wrapping_add(from);
        let owes = self.with_book(|book| {
            book.hand_back(
                index,
                from.wrapping_add(taken.unwrap_or(0)),
                from.wrapping_add(rest.len()),
                mark,
            )
        });
        Some(Through {
            published: rest.len(),
            taken,
            owes,
        })
    }

    /// [`Self::reserve`] where no published record waits for the reader, both asked under one take
    /// of the hold: [`Clear::Owed`], nothing reserved, where one waits. A link that writes what it
    /// owes before it lends asks it this way, and walks what it owes only where it owes.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn reserve_clear(&self, want: usize) -> Clear<Reservation<'a>> {
        let len = self.len;
        let booked = self.with_book(|book| {
            if book.first_mark().is_some() {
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
            Some(Some((index, at))) => Clear::Granted(self.reservation(index, at, want)),
        }
    }

    /// Let `reservation` go, publishing nothing of it: its bytes are back once the records before it
    /// are gone.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn abort(&self, reservation: Reservation<'_>) {
        if self.granted(&reservation) {
            self.with_book(|book| book.leave(reservation.index, 0, 0));
        }
    }

    /// Hand `send` bytes `from .. end` of `reservation`, cut to what it holds, and let the record
    /// go: a record a datagram wire carries whole and at once leaves as it is published, out of
    /// its turn, and its bytes come back in turn. `None`, nothing sent, for a span of no byte and
    /// a reservation of another ring; one of this ring is let go either way.
    pub fn take_now<T>(
        &self,
        reservation: Reservation<'_>,
        from: usize,
        end: usize,
        send: impl FnOnce(&[u8]) -> T,
    ) -> Option<T> {
        let end = min(end, reservation.room);
        let from = min(from, end);
        let sent = (from < end && self.granted(&reservation)).then(|| {
            let at = reservation.at;
            // SAFETY: the bytes are the reservation's, the writer's alone until it lets it go
            // below.
            send(unsafe { self.part(at.saturating_add(from), at.saturating_add(end)) })
        });
        self.abort(reservation);
        sent
    }

    /// Drop unwritten the first record, where it is published and no reader takes of it: how many
    /// bytes were left of it, none where they do not lie in the ring.
    pub fn drop_first(&self) -> Option<usize> {
        let (from, to) = self.with_book(Book::drop_first)?;
        Some(if self.holds(from, to) {
            to.saturating_sub(from)
        } else {
            0
        })
    }

    /// The published record at `index` ([`Reservation::index`]) carries `carried` from here on
    /// ([`Carried::ANSWERED`]); one gone meanwhile is left gone.
    #[cfg(feature = "link-loss-count")]
    pub fn carries(&self, index: usize, carried: Carried) {
        self.with_book(|book| book.carries(index, carried));
    }

    /// The frames handed back that were dropped unwritten since this was last asked, and what
    /// they carried.
    #[cfg(feature = "link-loss-count")]
    pub fn take_unwritten(&self) -> LostFrames {
        self.with_book(Book::take_unwritten)
    }

    /// Hand `write` what is left of the first record's wire bytes, where it is published, and
    /// count as many as it answers it took, no more than it was handed: once they are taken whole,
    /// the record is taken and the next one is first. What a stream link writes its records by, a
    /// short write leaving the rest of one record, the ring's one tail, first. The bytes taken;
    /// zero where the first record is not published or another reader is taking; [`RingBroken`],
    /// the record let go unwritten, where its bytes do not lie in the ring.
    pub fn take_record_part(
        &self,
        write: impl FnOnce(&[u8]) -> usize,
    ) -> Result<usize, RingBroken> {
        let Some((index, from, to)) = self.begin_take() else {
            return Ok(0);
        };
        if !self.holds(from, to) {
            self.with_book(|book| book.drop_unwritten(index));
            return Err(RingBroken);
        }
        // SAFETY: the record is published and the oldest: the writer reaches none of it, and it is
        // marked as taken of, which makes this the one reader until `end_take` leaves it.
        let rest: &[u8] = unsafe { self.part(from, to) };
        let taken = min(write(rest), rest.len());
        self.end_take(index, from.wrapping_add(taken), to);
        Ok(taken)
    }

    /// The first record's place and what is left of its wire bytes, this reader the one reader until
    /// [`Self::end_take`]: none where the first record is not published or another reader is taking.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    fn begin_take(&self) -> Option<(usize, usize, usize)> {
        self.with_book(|book| book.take())
    }

    /// The record at `index` is left with the bytes `at .. end`, gone where that is none, and this
    /// reader is no longer the one reader.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    fn end_take(&self, index: usize, at: usize, end: usize) {
        self.with_book(|book| book.leave(index, at, end));
    }

    /// Hand `write` what is left of every published record from the first on, oldest first, as
    /// many as lie published before the first one still reserved, and count as many bytes as it
    /// answers it took, no more than it was handed, across them: each record taken whole is let
    /// go and the next is first, and the one a short write ends in keeps its rest first, as
    /// [`Self::take_record_part`] leaves it. What a stream link writes by where its stack takes
    /// several records in one call, so the records a window published leave in one write. The
    /// bytes taken; zero where the first record is not published or another reader is taking;
    /// [`RingBroken`], nothing taken, where a record of the run does not lie in the ring, which
    /// [`Self::take_record_part`] then lets go as it reaches it.
    #[cfg_attr(not(wz_ring_of_batches), inline(never))]
    pub fn take_records_part(
        &self,
        write: impl FnOnce(&[&[u8]]) -> usize,
    ) -> Result<usize, RingBroken> {
        let mut bounds = [(0usize, 0usize); RING_RECORDS];
        let count = self.with_book(|book| book.take_run(&mut bounds));
        if count == 0 {
            return Ok(0);
        }
        if !bounds
            .iter()
            .take(count)
            .all(|&(from, to)| self.holds(from, to))
        {
            self.with_book(|book| book.leave_run(0));
            return Err(RingBroken);
        }
        let none: &[u8] = &[];
        let mut parts = [none; RING_RECORDS];
        let mut handed = 0usize;
        for (part, &(from, to)) in parts.iter_mut().zip(bounds.iter().take(count)) {
            // SAFETY: each span is what is left of a published record from the oldest on: the
            // writer reaches none of them, and the oldest is marked as taken of, which makes this
            // the one reader until the run is left below. The spans lie in records of their own, so none overlaps another.
            *part = unsafe { self.part(from, to) };
            handed = handed.saturating_add(part.len());
        }
        let taken = min(write(parts.get(..count).unwrap_or_default()), handed);
        self.with_book(|book| book.leave_run(taken));
        Ok(taken)
    }
}

// The tests lay several records in a ring; a ring of batches holds as many as the build names.
#[cfg(all(test, not(wz_ring_of_batches)))]
mod tests {
    extern crate std;

    use core::cell::Cell;
    use std::vec::Vec;

    use super::{Clear, RingBroken, Through, TxRing, RING_RECORDS};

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
        ring.take_record_part(|bytes| {
            seen = Some(bytes.to_vec());
            bytes.len()
        })
        .expect("a record in the ring");
        seen
    }

    /// Records asked for together would be granted where each has a free place of the book and
    /// their bytes lie in one run, behind the newest record or at the front, so each lies behind
    /// the one before it; none are asked for by a question of no record. Turned red by a question
    /// that counts the bytes alone and not the book's places, or that asks for one record's bytes.
    #[test]
    fn records_asked_for_together_fit_where_their_places_and_bytes_are_free() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        assert!(ring.has_room_for_records(2, 8), "an empty ring holds both");
        assert!(!ring.has_room_for_records(3, 8), "three run past its bytes");
        assert!(!ring.has_room_for_records(0, 8), "no record is asked for");
        put(&ring, b"0123");
        assert!(ring.has_room_for_records(1, 8), "CONTROL: 12 bytes behind");
        assert!(
            !ring.has_room_for_records(2, 8),
            "16 bytes past the 12 behind"
        );
        assert_eq!(next_record(&ring).as_deref(), Some(&b"0123"[..]));
        let mut held = Vec::new();
        for _ in 1..RING_RECORDS {
            held.push(ring.reserve(1).expect("a place in the book"));
        }
        assert!(ring.has_room_for_records(1, 1), "CONTROL: one place left");
        assert!(
            !ring.has_room_for_records(2, 1),
            "the bytes hold two, the book one more"
        );
        for reserved in held {
            ring.abort(reserved);
        }
    }

    /// Every record published from the first on is handed to one write, oldest first, and what
    /// the write took is counted across them: the records it took whole are let go, the one it
    /// ended inside keeps its rest first, and a record still reserved ends the run. Turned red by
    /// a run of the first record alone, or by a take counted against the first record only.
    #[test]
    fn published_records_leave_in_one_write_and_are_taken_across_it() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"ab");
        put(&ring, b"cde");
        let mut held = ring.reserve(4).expect("room behind them");
        let mut handed: Vec<Vec<u8>> = Vec::new();
        let taken = ring
            .take_records_part(|parts| {
                handed = parts.iter().map(|part| part.to_vec()).collect();
                3
            })
            .expect("records in the ring");
        assert_eq!(
            handed,
            [b"ab".to_vec(), b"cde".to_vec()],
            "both published records, and not the reserved one"
        );
        assert_eq!(taken, 3, "the first whole and one byte of the second");
        ring.bytes_mut(&mut held)[..2].copy_from_slice(b"fg");
        assert_eq!(ring.commit(held, 2), 2);
        let taken = ring
            .take_records_part(|parts| {
                handed = parts.iter().map(|part| part.to_vec()).collect();
                parts.iter().map(|part| part.len()).sum()
            })
            .expect("records in the ring");
        assert_eq!(
            handed,
            [b"de".to_vec(), b"fg".to_vec()],
            "the rest of the record the first write ended inside leads"
        );
        assert_eq!(taken, 4);
        assert!(ring.is_empty(), "every record taken whole is let go");
        assert_eq!(
            ring.take_records_part(|_| unreachable!("nothing is published")),
            Ok(0)
        );
    }

    /// A record sent out of its turn between two published ones is no part of the run: the write
    /// is handed the two around it. Turned red by a run that stops at the gone record, or hands
    /// its bytes.
    #[test]
    fn a_record_sent_out_of_turn_is_passed_over_by_the_run() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"ab");
        let datagram = ring.reserve(2).expect("room for a datagram");
        let mut last = ring.reserve(2).expect("room behind it");
        assert_eq!(ring.take_now(datagram, 0, 2, |_| ()), Some(()));
        ring.bytes_mut(&mut last).copy_from_slice(b"yz");
        assert_eq!(ring.commit(last, 2), 2);
        let mut handed: Vec<Vec<u8>> = Vec::new();
        let taken = ring
            .take_records_part(|parts| {
                handed = parts.iter().map(|part| part.to_vec()).collect();
                parts.iter().map(|part| part.len()).sum()
            })
            .expect("records in the ring");
        assert_eq!(handed, [b"ab".to_vec(), b"yz".to_vec()]);
        assert_eq!(taken, 4);
        assert!(ring.is_empty());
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

    /// A commit that ends past what its reservation holds publishes nothing and lets the
    /// reservation go: cut, its frame would reach the reader as bytes no reader can read. Turned
    /// red by a commit cut to the reservation.
    #[test]
    fn a_commit_past_its_reservation_is_refused_whole() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let reserved = ring.reserve(4).expect("room");
        assert_eq!(ring.commit(reserved, 5), 0, "refused, not cut to 4");
        assert_eq!(ring.first_mark(), None, "nothing published");
        assert!(ring.is_empty(), "the reservation let go");
        let held = ring.reserve(4).expect("room");
        assert_eq!(
            ring.commit(held, 4),
            4,
            "CONTROL: a commit of its whole room"
        );
    }

    /// A published record whose bytes do not lie in the ring is answered broken to the reader,
    /// whether it takes the first record or the run, and let go unwritten, the next record first
    /// after it; no write is handed it. Turned red by a take that hands such a record as no byte,
    /// which a wire takes whole by taking nothing.
    #[test]
    fn a_record_past_the_ring_is_answered_broken_and_let_go() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let broken = ring.reserve(4).expect("room").index();
        put(&ring, b"next");
        ring.with_book(|book| book.hand_back(broken, 0, 17, 0));
        assert_eq!(
            ring.take_records_part(|_| unreachable!("no write of a broken run")),
            Err(RingBroken)
        );
        assert_eq!(
            ring.take_record_part(|_| unreachable!("no write of a broken record")),
            Err(RingBroken)
        );
        assert_eq!(next_record(&ring).as_deref(), Some(&b"next"[..]));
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
        let mut theirs = [0u8; 4];
        let other = Ring::over(&mut theirs);
        let foreign = other.reserve(2).expect("room");
        assert_eq!(ring.take_now(foreign, 0, 2, |_| ()), None, "another ring's");
    }

    /// The first record's mark is read as it was published, once it is, and none while a record
    /// reserved is first. Turned red by a mark lost at the publish, or read of a record the writer
    /// still holds.
    #[test]
    fn the_first_record_carries_its_mark() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let open = ring.reserve(4).expect("room");
        let mut next = ring.reserve(4).expect("room");
        ring.bytes_mut(&mut next)[..1].copy_from_slice(b"n");
        ring.abort(open);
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
            .expect("a record in the ring")
        };
        assert_eq!(write(4), 4);
        assert_eq!(write(0), 0, "a wire that takes nothing moves nothing");
        assert_eq!(write(9), 2, "the rest of the first record, not the next");
        assert_eq!(write(9), 2);
        assert_eq!(write(9), 0, "nothing is left to take");
        assert!(ring.is_empty());
        assert_eq!(wire, b"abcdefgh");
    }

    /// One reader takes at a time: while it takes of the first record another finds nothing to
    /// take, the record stays owed, and a reservation behind it leaves in its turn. Turned red by a
    /// take that does not mark the record it takes of.
    #[test]
    fn one_reader_takes_at_a_time() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"ab");
        let behind = ring.reserve(2).expect("room behind it").index();
        let taken = ring.take_record_part(|rest| {
            assert_eq!(ring.take_record_part(<[u8]>::len), Ok(0), "another reader");
            assert_eq!(ring.take_records_part(|_| 1), Ok(0), "nor of the run");
            assert_eq!(ring.first_mark(), Some(0), "owed still");
            // SAFETY: the reservation is handed back once, by its place, and not used again.
            let through = unsafe { ring.hand_through(behind, 0, |_, _| Some((0, 2)), |_| 2) };
            assert_eq!(through.and_then(|through| through.taken), None, "in turn");
            rest.len()
        });
        assert_eq!(taken, Ok(2));
        assert_eq!(ring.take_record_part(<[u8]>::len), Ok(2), "the next");
        assert!(ring.is_empty());
    }

    /// The bytes the reader took of a record come back while its rest is still owed. Turned red by
    /// a record that holds its whole room until it is taken whole.
    #[test]
    fn the_bytes_taken_of_a_record_come_back_before_its_rest() {
        let mut bytes = [0u8; 8];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"abcdefgh");
        assert!(!ring.has_room(1));
        assert_eq!(ring.take_record_part(|_| 4), Ok(4));
        assert!(ring.has_room(4) && !ring.has_room(5));
        put(&ring, b"ijkl");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"efgh"[..]));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"ijkl"[..]));
    }

    /// A record the wire would not take is left whole, first. Turned red by a record taken that
    /// was not sent.
    #[test]
    fn a_record_not_sent_stays_first() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"held");
        assert_eq!(ring.take_record_part(|_| 0), Ok(0));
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

    /// A frame that leads is handed to the writer's `write` from its reservation and taken as far
    /// as it took, the rest published first; one behind a record still reserved is published, not
    /// handed over, and not owed until that record goes; one taken whole leaves no record. Turned
    /// red by a frame written through out of its turn, a part write that loses the rest, or a
    /// frame written whole that the ring keeps.
    #[test]
    fn a_leading_frame_is_written_from_its_reservation() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        let open = ring.reserve(8).expect("the open batch").index();
        let behind = ring.reserve(4).expect("a frame behind it").index();
        let mut handed = 0;
        // SAFETY: each reservation is handed back once, by its place, and not used again.
        let through = unsafe {
            ring.hand_through(
                behind,
                0,
                |room, leads| {
                    assert!(!leads, "behind the open batch");
                    room[..2].copy_from_slice(b"kk");
                    Some((0, 2))
                },
                |_| {
                    handed += 1;
                    2
                },
            )
        };
        assert_eq!(
            through,
            Some(Through {
                published: 2,
                taken: None,
                owes: false
            }),
            "behind the open batch, which is not published"
        );
        assert_eq!(handed, 0);
        let mut wire = Vec::new();
        // SAFETY: as above.
        let through = unsafe {
            ring.hand_through(
                open,
                0,
                |room, leads| {
                    assert!(leads, "the oldest");
                    room[..4].copy_from_slice(b"open");
                    Some((0, 4))
                },
                |rest| {
                    wire.extend_from_slice(&rest[..3]);
                    3
                },
            )
        };
        assert_eq!(
            through,
            Some(Through {
                published: 4,
                taken: Some(3),
                owes: true
            }),
            "the rest of it, and the frame behind it"
        );
        assert_eq!(wire, b"ope");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"n"[..]), "the rest");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"kk"[..]));
        assert!(ring.is_empty());
        let last = ring.reserve(4).expect("room").index();
        let mut wire = Vec::new();
        // SAFETY: as above.
        let through = unsafe {
            ring.hand_through(
                last,
                0,
                |room, _| {
                    room[1] = b'z';
                    Some((1, 2))
                },
                |rest| {
                    wire.extend_from_slice(rest);
                    rest.len()
                },
            )
        };
        assert_eq!(
            through,
            Some(Through {
                published: 1,
                taken: Some(1),
                owes: false
            }),
            "CONTROL: written whole, nothing is left"
        );
        assert_eq!(wire, b"z");
        assert!(ring.is_empty() && !ring.holds_reservation());
        assert!(ring.reserve(32).is_some(), "the whole ring back");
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

    /// A frame the seal refuses, or that holds no byte, is let go with nothing published or
    /// written, as is one past its reservation, and a place that names no reservation hands nothing
    /// back. Turned red by a refused frame that keeps its room, or a record let
    /// go handed back again.
    #[test]
    fn a_frame_refused_at_its_hand_over_is_let_go() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let mut written = 0;
        let refused = ring.reserve(16).expect("the whole ring").index();
        // SAFETY: each reservation is handed back once, by its place, and not used again; the
        // third call names one let go, which no reservation stands for.
        unsafe {
            assert_eq!(
                ring.hand_through(
                    refused,
                    0,
                    |_, _| None,
                    |_| {
                        written += 1;
                        0
                    }
                ),
                None
            );
            let empty = ring.reserve(16).expect("let go whole").index();
            assert_eq!(
                ring.hand_through(
                    empty,
                    0,
                    |_, _| Some((3, 3)),
                    |_| {
                        written += 1;
                        0
                    }
                ),
                None,
                "a frame of no byte"
            );
            assert_eq!(written, 0);
            assert!(!ring.holds_reservation() && ring.is_empty());
            assert_eq!(
                ring.hand_through(empty, 0, |_, _| Some((0, 1)), |_| 1),
                None,
                "let go already"
            );
            let kept = ring
                .reserve(16)
                .expect("CONTROL: the whole ring again")
                .index();
            assert_eq!(
                ring.hand_through(kept, 0, |_, _| Some((0, 17)), |rest| rest.len()),
                None,
                "past the reservation"
            );
            assert!(ring.has_room(16), "let go as one the seal refuses");
        }
    }

    /// A frame behind records let go out of their order leads once the last of them goes, and is
    /// written through. Turned red by a record let go that still counts as the oldest.
    #[test]
    fn a_frame_leads_once_the_records_before_it_are_let_go() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let first = ring.reserve(4).expect("room");
        let second = ring.reserve(4).expect("room");
        let third = ring.reserve(4).expect("room").index();
        ring.abort(second);
        ring.abort(first);
        let mut wire = Vec::new();
        // SAFETY: the reservation is handed back once, by its place, and not used again.
        let through = unsafe {
            ring.hand_through(
                third,
                0,
                |room, _| {
                    room.copy_from_slice(b"wxyz");
                    Some((0, 4))
                },
                |rest| {
                    wire.extend_from_slice(rest);
                    rest.len()
                },
            )
        };
        assert_eq!(
            through,
            Some(Through {
                published: 4,
                taken: Some(4),
                owes: false
            })
        );
        assert_eq!(wire, b"wxyz");
        assert!(ring.is_empty() && !ring.holds_reservation());
    }

    /// The writer and the reader on threads of their own, in every schedule and every store each
    /// step may read that the model checker searches.
    #[cfg(feature = "model")]
    mod schedules {
        use super::*;
        use std::sync::atomic::{AtomicUsize as Seen, Ordering};
        use std::sync::Arc;
        use wz_host_sync::atomic::AtomicBool;
        use wz_host_sync::model::{check, scope, switch_point};

        /// Take up to three bytes of the first record, read twice while they are the reader's.
        fn take_part(ring: &TxRing<'_, AtomicBool>, wire: &mut Vec<u8>) -> usize {
            ring.take_record_part(|rest| {
                let part = &rest[..rest.len().min(3)];
                let first = part.to_vec();
                switch_point();
                assert_eq!(part, first, "the writer reaches none of what is taken");
                wire.extend_from_slice(part);
                part.len()
            })
            .expect("a record in the ring")
        }

        /// One writer and one reader pass every record, in order, through a ring shorter than what
        /// passes. The CONTROLs are that a reservation was refused for want of room in some
        /// schedule, and that every record found room the reader made in another. Turned red by a
        /// reader that reads bytes the writer still writes.
        #[test]
        fn a_writer_and_a_reader_on_two_threads_pass_every_record_in_order() {
            const RECORDS: u32 = 3;
            let runs = Arc::new([Seen::new(0), Seen::new(0)]);
            let counted = Arc::clone(&runs);
            check(move || {
                let mut bytes = [0u8; 8];
                let ring = TxRing::<AtomicBool>::over(&mut bytes);
                let mut wire = Vec::new();
                let written = scope(|threads| {
                    let writer = threads.spawn(|| {
                        (0..RECORDS)
                            .take_while(|n| {
                                let payload = n.to_le_bytes();
                                let Some(mut held) = ring.reserve(payload.len()) else {
                                    return false;
                                };
                                ring.bytes_mut(&mut held).copy_from_slice(&payload);
                                assert_eq!(ring.commit(held, payload.len()), payload.len());
                                true
                            })
                            .count()
                    });
                    for _ in 0..2 {
                        take_part(&ring, &mut wire);
                    }
                    writer.join()
                });
                while !ring.is_empty() {
                    take_part(&ring, &mut wire);
                }
                let sent: Vec<u8> = (0..RECORDS)
                    .take(written)
                    .flat_map(u32::to_le_bytes)
                    .collect();
                assert_eq!(wire, sent, "every record written, in order");
                counted[usize::from(written == RECORDS as usize)].fetch_add(1, Ordering::Relaxed);
            });
            assert!(
                runs.iter().all(|seen| seen.load(Ordering::Relaxed) > 0),
                "CONTROL: {runs:?}"
            );
        }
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

/// The writer and the reader on two threads, read by the interpreter alone (the `miri` lane), which
/// runs its threads one at a time by a seeded order and tells a byte one side reads while the other
/// writes it with nothing between them: a fact of the memory the model checker, which sees the
/// atomics and not the bytes, cannot see. Clippy compiles it too, so it is kept.
#[cfg(all(test, not(wz_ring_of_batches), target_has_atomic = "8"))]
#[cfg(any(miri, clippy))]
mod interpreted {
    extern crate std;

    use core::sync::atomic::AtomicBool;

    use super::TxRing;

    /// Turned red by a side that reaches a record's bytes outside its turn of them.
    #[test]
    fn a_writer_and_a_reader_on_two_threads_race_on_no_byte() {
        const RECORDS: u32 = 24;
        let mut bytes = [0u8; 16];
        let ring = TxRing::<AtomicBool>::over(&mut bytes);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for n in 0..RECORDS {
                    let payload = n.to_le_bytes();
                    let mut held = loop {
                        match ring.reserve(payload.len()) {
                            Some(held) => break held,
                            None => std::thread::yield_now(),
                        }
                    };
                    ring.bytes_mut(&mut held).copy_from_slice(&payload);
                    ring.commit(held, payload.len());
                }
            });
            for n in 0..RECORDS {
                let mut taken = 0;
                while taken == 0 {
                    taken = ring
                        .take_record_part(|rest| {
                            if !rest.is_empty() {
                                assert_eq!(rest, n.to_le_bytes());
                            }
                            rest.len()
                        })
                        .expect("a record in the ring");
                    std::thread::yield_now();
                }
            }
        });
        assert!(ring.is_empty());
    }
}
