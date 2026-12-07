// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transmit ring of one transport (`docs/design/link-tx-ring.md`): the bytes a session writes
//! its batches into and its link writes to the wire from, in records of
//! `[length: u16 LE][payload]`, the length being zenoh's stream framing
//! ([`STREAM_BATCH_LENGTH_BYTES`]), so a stream link writes the records as they lie and a datagram
//! link writes each payload alone.
//!
//! One writer and one reader share it, on one thread or two. The writer holds at most one
//! reservation, contiguous, at the write cursor or, where the end of the ring is too short, at its
//! front ([`TxRing::reserve`]); it writes its batch there in place, for as many calls as the batch
//! stays open ([`TxRing::bytes_mut`]), and publishes it ([`TxRing::commit`]). A commit has no
//! failure path: everything that can be refused is refused at the reservation, before a byte is
//! accepted into it. The reader takes the published bytes as one contiguous span and says how much
//! of it the wire took ([`TxRing::take_published`]), or takes them record by record, a record
//! whole ([`TxRing::take_record`]) or as far as the wire takes its payload
//! ([`TxRing::take_record_part`]); what it did not take stays first, the ring's one tail. A ring
//! is read in spans or in records, not both.
//!
//! The cursors are moved under a hold that each side takes for a few loads and stores and never
//! across a call of its own; the bytes are written and read outside it, the reservation and the
//! span the reader takes lying in parts of the ring the cursors give to one side alone.
//!
//! [`STREAM_BATCH_LENGTH_BYTES`]: crate::link::STREAM_BATCH_LENGTH_BYTES

use core::cell::UnsafeCell;
use core::cmp::min;
use core::marker::PhantomData;
use core::ptr::NonNull;
use core::sync::atomic::Ordering;

use crate::byte_cells::CellFlag;
use crate::link::STREAM_BATCH_LENGTH_BYTES;

/// The bytes of a record's length, in front of its payload.
const LENGTH: usize = STREAM_BATCH_LENGTH_BYTES;

/// The most payload one record holds: what its length can say.
pub const MAX_RECORD_PAYLOAD: usize = u16::MAX as usize;

/// Where the cursors stand. Published records lie from `read` to `write`, or, once a record was
/// committed at the front, from `read` to `wrapped_end` and then from the front to `write`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Cursors {
    read: usize,
    write: usize,
    wrapped_end: Option<usize>,
    /// The one reservation the writer holds: where its record starts, and its payload's room.
    reserved: Option<(usize, usize)>,
    /// How many bytes of the first record's payload a reader of records has taken
    /// ([`TxRing::take_record_part`]).
    part: usize,
}

impl Cursors {
    fn is_empty(&self) -> bool {
        self.wrapped_end.is_none() && self.read == self.write
    }

    /// The reader past the back part goes on at the front, and a ring it emptied with no
    /// reservation held starts over at its first byte, so a record may take every byte of it.
    fn settle(&mut self) {
        if self.wrapped_end == Some(self.read) {
            self.wrapped_end = None;
            self.read = 0;
        }
        if self.reserved.is_none() && self.is_empty() {
            self.read = 0;
            self.write = 0;
            self.part = 0;
        }
    }

    /// The published span the reader takes next: of the back part while the ring has wrapped,
    /// of the front after it.
    fn span(&self) -> (usize, usize) {
        (self.read, self.wrapped_end.unwrap_or(self.write))
    }

    /// Where a record of `need` bytes, its length included, starts in a ring of `len` bytes:
    /// behind the write cursor where the bytes there hold it, at the front where they do not and
    /// the front holds it before the bytes the reader has not taken; `None` otherwise.
    fn place(&self, len: usize, need: usize) -> Option<usize> {
        match self.wrapped_end {
            None if len.checked_sub(self.write)? >= need => Some(self.write),
            None if need <= self.read => Some(0),
            Some(_) if self.read.checked_sub(self.write)? >= need => Some(self.write),
            _ => None,
        }
    }
}

/// The writer's reservation ([`TxRing::reserve`]): ended by its commit or its abort, which take
/// it. Kept across the calls a batch stays open; one at a time.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a reservation holds the ring's writer until it is committed or aborted"]
pub struct Reservation {
    /// The address of the ring's bytes, so a reservation of one ring opens nothing of another.
    ring: usize,
    at: usize,
    room: usize,
}

impl Reservation {
    /// The payload bytes the record may hold.
    pub fn room(&self) -> usize {
        self.room
    }
}

/// A bipartite ring of records over bytes lent for `'a`, shared by one writer and one reader.
/// `F` is the flag its holds are kept in: an atomic where the two sides are two threads, a cell
/// where they are one or where one lock of their holder already keeps them apart.
pub struct TxRing<'a, F: CellFlag> {
    base: NonNull<u8>,
    len: usize,
    cursors: UnsafeCell<Cursors>,
    /// Whether a side is moving the cursors now.
    held: F,
    /// Whether a reader is taking the published span now.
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

// SAFETY: the cursors are reached only under the hold, taken with acquire order and let go with
// release order, so each side sees the other's moves whole; the bytes a side reaches outside the
// hold are the reservation (the writer's alone until its commit) and the span the reader took (the
// reader's alone, one reader at a time by `reading`, until its consume). A flag that is not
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
            cursors: UnsafeCell::new(Cursors {
                read: 0,
                write: 0,
                wrapped_end: None,
                reserved: None,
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

    /// The most payload one record of this ring holds: its bytes less a length, no more than a
    /// length says.
    pub fn max_record(&self) -> usize {
        min(self.len.saturating_sub(LENGTH), MAX_RECORD_PAYLOAD)
    }

    /// Nothing published is left to take.
    pub fn is_empty(&self) -> bool {
        self.with_cursors(|at| at.is_empty())
    }

    /// Whether the writer holds a reservation.
    pub fn holds_reservation(&self) -> bool {
        self.with_cursors(|at| at.reserved.is_some())
    }

    /// Whether a reservation of `want` payload bytes would be granted now: no reservation is held
    /// and the free bytes hold the record. Changes nothing.
    pub fn has_room(&self, want: usize) -> bool {
        if want == 0 || want > MAX_RECORD_PAYLOAD {
            return false;
        }
        let Some(need) = want.checked_add(LENGTH) else {
            return false;
        };
        let len = self.len;
        self.with_cursors(|at| {
            let mut free = *at;
            free.settle();
            at.reserved.is_none() && free.place(len, need).is_some()
        })
    }

    fn address(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// Whether `reservation` is the one this ring's writer holds.
    fn holds(&self, reservation: &Reservation) -> bool {
        let held = Some((reservation.at, reservation.room));
        reservation.ring == self.address() && self.with_cursors(|at| at.reserved == held)
    }

    /// Move the cursors with `f`, under the hold: a side waits only for the other's few loads and
    /// stores, never for a call.
    fn with_cursors<R>(&self, f: impl FnOnce(&mut Cursors) -> R) -> R {
        while !self.held.take() {
            core::hint::spin_loop();
        }
        // SAFETY: the hold is this side's until the store below, so nothing else reaches the
        // cursors, and `f` is handed no way back to the ring.
        let answer = f(unsafe { &mut *self.cursors.get() });
        self.held.store(false, Ordering::Release);
        answer
    }

    /// The ring's bytes `from .. to`, or none where they are not inside it.
    ///
    /// # Safety
    ///
    /// No other reference to those bytes lives while the answer does: they are the writer's
    /// reservation or the reader's span.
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

    /// Reserve a record of up to `want` payload bytes, contiguous: at the write cursor where the
    /// bytes behind it hold the record, at the front where they do not and the front holds it
    /// before the bytes the reader has not taken, and refused otherwise, as it is while another
    /// reservation is held, for a `want` of nothing and for one past [`MAX_RECORD_PAYLOAD`]. A
    /// refusal changes nothing.
    pub fn reserve(&self, want: usize) -> Option<Reservation> {
        if want == 0 || want > MAX_RECORD_PAYLOAD {
            return None;
        }
        let need = want.checked_add(LENGTH)?;
        let len = self.len;
        let base = self.address();
        self.with_cursors(|at| {
            if at.reserved.is_some() {
                return None;
            }
            at.settle();
            let start = at.place(len, need)?;
            at.reserved = Some((start, want));
            Some(Reservation {
                ring: base,
                at: start,
                room: want,
            })
        })
    }

    /// The payload bytes of `reservation`, written for as many calls as the batch in it stays
    /// open: none for a reservation this ring does not hold.
    pub fn bytes_mut<'r>(&'r self, reservation: &'r mut Reservation) -> &'r mut [u8] {
        if !self.holds(reservation) {
            return &mut [];
        }
        let (at, room) = (reservation.at, reservation.room);
        let from = at.saturating_add(LENGTH);
        // SAFETY: the bytes are the ring's one reservation, which no reader span reaches until the
        // commit, and the borrow of the reservation, which is not `Clone`, is the only way to them.
        unsafe { self.part(from, from.saturating_add(room)) }
    }

    /// The payload bytes of `reservation` as they are written: none for a reservation this ring
    /// does not hold.
    pub fn bytes<'r>(&'r self, reservation: &'r Reservation) -> &'r [u8] {
        if !self.holds(reservation) {
            return &[];
        }
        let from = reservation.at.saturating_add(LENGTH);
        // SAFETY: as [`Self::bytes_mut`]'s; the reservation is borrowed shared here, so no write
        // through `bytes_mut` lives beside this read.
        unsafe { self.part(from, from.saturating_add(reservation.room)) }
    }

    /// Publish the first `len` payload bytes of `reservation`, no more than it holds, as one
    /// record, its length written in front: the bytes published, payload and length. A commit of
    /// no byte publishes nothing and lets the reservation go, as [`Self::abort`] does, and so does
    /// a reservation this ring does not hold. Never refused.
    pub fn commit(&self, reservation: Reservation, len: usize) -> usize {
        let (at, room) = (reservation.at, reservation.room);
        let len = min(len, room);
        let Ok(length) = u16::try_from(len) else {
            self.abort(reservation);
            return 0;
        };
        if len == 0 {
            self.abort(reservation);
            return 0;
        }
        if !self.holds(&reservation) {
            return 0;
        }
        // SAFETY: the length's bytes lie in front of the payload, inside the reservation, which is
        // still the writer's alone.
        unsafe { self.part(at, at.saturating_add(LENGTH)) }.copy_from_slice(&length.to_le_bytes());
        let end = at.saturating_add(LENGTH).saturating_add(len);
        self.with_cursors(|cursors| {
            cursors.reserved = None;
            // A record reserved at the front while the back part ran on wraps the ring.
            if at != cursors.write {
                cursors.wrapped_end = Some(cursors.write);
            }
            cursors.write = end;
            cursors.settle();
        });
        end.saturating_sub(at)
    }

    /// Let `reservation` go, publishing nothing of it.
    pub fn abort(&self, reservation: Reservation) {
        if reservation.ring != self.address() {
            return;
        }
        let held = Some((reservation.at, reservation.room));
        self.with_cursors(|cursors| {
            if cursors.reserved == held {
                cursors.reserved = None;
                cursors.settle();
            }
        });
    }

    /// Hand `write` the published bytes the reader takes next, contiguous, records whole in them
    /// and the first perhaps begun, and consume as many as it answers it took, no more than it was
    /// handed: what is left is first in the next span. Nothing is handed while another reader is
    /// taking a span; the bytes taken, zero then.
    pub fn take_published(&self, write: impl FnOnce(&[u8]) -> usize) -> usize {
        self.take(write)
    }

    /// Hand `send` the payload of the first published record, where the reader stands at a
    /// record's start (a reader of whole records, a datagram link's, always does), and consume
    /// the record whole when it answers that it was sent: the bytes taken, record and length.
    pub fn take_record(&self, send: impl FnOnce(&[u8]) -> bool) -> usize {
        self.take(|span| {
            let Some(length) = span.first_chunk::<LENGTH>() else {
                return 0;
            };
            let len = usize::from(u16::from_le_bytes(*length));
            let Some(whole) = LENGTH.checked_add(len) else {
                return 0;
            };
            match span.get(LENGTH..whole) {
                Some(payload) if send(payload) => whole,
                _ => 0,
            }
        })
    }

    /// Hand `write` what is left of the first published record's payload, where the reader stands
    /// at a record's start, and count as many bytes of it as it answers it took, no more than it
    /// was handed: once the payload is taken whole, the record is consumed and the next one is
    /// first. What a stream link writes its records by, a short write leaving the rest of one
    /// record, the ring's one tail, first. The bytes of the payload taken; zero where no record is
    /// published or another reader is taking.
    pub fn take_record_part(&self, write: impl FnOnce(&[u8]) -> usize) -> usize {
        let mut taken = 0;
        self.take_at(|span, part| {
            let Some(length) = span.first_chunk::<LENGTH>() else {
                return (0, part);
            };
            let len = usize::from(u16::from_le_bytes(*length));
            let Some(whole) = LENGTH.checked_add(len) else {
                return (0, part);
            };
            let Some(rest) = span
                .get(LENGTH..whole)
                .and_then(|payload| payload.get(part..))
            else {
                return (0, part);
            };
            taken = min(write(rest), rest.len());
            let part = part.saturating_add(taken);
            if part >= len {
                (whole, 0)
            } else {
                (0, part)
            }
        });
        taken
    }

    fn take(&self, f: impl FnOnce(&[u8]) -> usize) -> usize {
        self.take_at(|span, part| (f(span), part))
    }

    /// Hand `f` the published span and the reader's progress in its first record, and consume as
    /// many bytes of the span as it answers, no more than it was handed, its progress kept as it
    /// answers: the bytes consumed.
    fn take_at(&self, f: impl FnOnce(&[u8], usize) -> (usize, usize)) -> usize {
        if !self.reading.take() {
            return 0;
        }
        let (from, to, part) = self.with_cursors(|at| {
            at.settle();
            let (from, to) = at.span();
            (from, to, at.part)
        });
        // SAFETY: `from .. to` is published and not yet taken: the writer reserves none of it, and
        // `reading` makes this the one reader until it is let go below.
        let span: &[u8] = unsafe { self.part(from, to) };
        let (taken, part) = f(span, part);
        let taken = min(taken, span.len());
        self.with_cursors(|at| {
            at.read = at.read.saturating_add(taken);
            at.part = part;
            at.settle();
        });
        self.reading.store(false, Ordering::Release);
        taken
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use core::cell::Cell;

    use super::{TxRing, LENGTH, MAX_RECORD_PAYLOAD};

    type Ring<'a> = TxRing<'a, Cell<bool>>;

    /// Reserve `payload.len()` bytes, write `payload` and commit it whole.
    fn put(ring: &Ring<'_>, payload: &[u8]) {
        let mut reserved = ring.reserve(payload.len()).expect("room for the record");
        ring.bytes_mut(&mut reserved).copy_from_slice(payload);
        assert_eq!(ring.commit(reserved, payload.len()), payload.len() + LENGTH);
    }

    /// A record as it lies in the ring.
    fn record(payload: &[u8]) -> std::vec::Vec<u8> {
        let mut bytes = u16::try_from(payload.len())
            .expect("a short payload")
            .to_le_bytes()
            .to_vec();
        bytes.extend_from_slice(payload);
        bytes
    }

    /// The published span the reader would take next, taking none of it.
    fn peek(ring: &Ring<'_>) -> std::vec::Vec<u8> {
        let mut seen = std::vec::Vec::new();
        ring.take_published(|span| {
            seen.extend_from_slice(span);
            0
        });
        seen
    }

    /// Take the first record whole, answering its payload.
    fn next_record(ring: &Ring<'_>) -> Option<std::vec::Vec<u8>> {
        let mut seen = None;
        ring.take_record(|payload| {
            seen = Some(payload.to_vec());
            true
        });
        seen
    }

    /// A record's length is its payload's, little-endian, in front of it, and a commit publishes
    /// no more than the reservation held: a batch written short is published at its length.
    /// Turned red by a length written big-endian, or one counting the length's own bytes.
    #[test]
    fn a_record_is_its_payloads_length_then_the_payload() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        let mut reserved = ring.reserve(8).expect("room");
        ring.bytes_mut(&mut reserved)[..3].copy_from_slice(b"abc");
        assert_eq!(ring.commit(reserved, 3), 3 + LENGTH, "published as written");
        assert_eq!(peek(&ring), record(b"abc"));
        assert_eq!(next_record(&ring).as_deref(), Some(&b"abc"[..]));
        assert!(ring.is_empty());
    }

    /// A reservation the free bytes do not hold is refused and changes nothing, as are a second
    /// reservation while one is held, a reservation of nothing and one past what a length says.
    /// Turned red by a reservation that runs over the bytes the reader has not taken.
    #[test]
    fn a_reservation_past_the_free_bytes_is_refused_and_changes_nothing() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"0123456789");
        assert!(
            ring.reserve(5).is_none(),
            "4 bytes are free behind the record"
        );
        assert_eq!(peek(&ring), record(b"0123456789"));
        assert!(!ring.holds_reservation());
        let held = ring
            .reserve(2)
            .expect("CONTROL: 4 bytes hold a record of 2");
        assert!(ring.reserve(1).is_none(), "one reservation at a time");
        ring.abort(held);
        assert!(ring.reserve(0).is_none());
        let mut large = std::vec![0u8; MAX_RECORD_PAYLOAD + 2 * LENGTH];
        let ring = Ring::over(&mut large);
        assert!(ring.reserve(MAX_RECORD_PAYLOAD + 1).is_none());
        assert!(ring.reserve(MAX_RECORD_PAYLOAD).is_some());
    }

    /// Where the end is too short a record is reserved at the front, but only where the front
    /// holds it before the bytes the reader has not taken; the reader takes the back part first
    /// and the front after it. Turned red by a front reservation over untaken bytes, or a reader
    /// that takes the front before the back.
    #[test]
    fn a_record_wraps_to_the_front_only_where_the_front_is_free() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"aaaa");
        put(&ring, b"bbbb");
        assert!(
            ring.reserve(4).is_none(),
            "4 bytes left at the end, and the front is untaken"
        );
        assert_eq!(next_record(&ring).as_deref(), Some(&b"aaaa"[..]));
        put(&ring, b"cccc");
        assert_eq!(peek(&ring), record(b"bbbb"), "the back first");
        assert_eq!(next_record(&ring).as_deref(), Some(&b"bbbb"[..]));
        assert_eq!(peek(&ring), record(b"cccc"), "then the front");
        assert!(
            ring.reserve(8).is_some(),
            "the ten bytes behind the front record are free"
        );
    }

    /// A wire that takes part of the published bytes leaves the rest first: the ring's one tail,
    /// written before anything published after it. Turned red by a take that drops the rest, or
    /// one past what was handed.
    #[test]
    fn a_partial_take_leaves_the_tail_first() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"first");
        assert_eq!(ring.take_published(|_| 3), 3);
        put(&ring, b"next");
        let mut expected = record(b"first")[3..].to_vec();
        expected.extend_from_slice(&record(b"next"));
        assert_eq!(peek(&ring), expected);
        assert_eq!(ring.take_published(|_| usize::MAX), expected.len());
        assert!(ring.is_empty(), "no more than handed is taken");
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

    /// A reservation's bytes read back as written, and a record holds the ring's bytes less its
    /// length. Turned red by a read that starts at the length rather than the payload.
    #[test]
    fn a_reservation_reads_back_what_was_written() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        assert_eq!(ring.max_record(), 16 - LENGTH);
        let mut held = ring.reserve(4).expect("room");
        ring.bytes_mut(&mut held).copy_from_slice(b"wxyz");
        assert_eq!(ring.bytes(&held), b"wxyz");
        ring.abort(held);
    }

    /// A reader of records that the wire takes in part keeps its place in the first record, and
    /// the record is consumed only once its payload is taken whole, the next one first after it.
    /// Turned red by a part read that loses its place, or a record consumed before its end.
    #[test]
    fn a_record_taken_in_part_is_finished_before_the_next() {
        let mut bytes = [0u8; 32];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"abcdef");
        put(&ring, b"gh");
        let mut wire = std::vec::Vec::new();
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
    }

    /// The room a reservation would find is answered as the reservation would be, and asking it
    /// reserves nothing. Turned red by an answer of room past the free bytes, or one that holds
    /// a reservation.
    #[test]
    fn room_is_answered_as_a_reservation_would_be() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        assert!(ring.has_room(16 - LENGTH));
        assert!(!ring.has_room(16 - LENGTH + 1));
        assert!(!ring.has_room(0));
        put(&ring, b"0123456789");
        assert!(!ring.has_room(3), "4 bytes are free behind the record");
        assert!(ring.has_room(2));
        assert!(!ring.holds_reservation());
        let held = ring.reserve(1).expect("room");
        assert!(!ring.has_room(1), "one reservation at a time");
        ring.abort(held);
    }

    /// A reservation of one ring opens, commits and aborts nothing of another, even where the
    /// other holds one at the same place. Turned red by a reservation matched by its place alone,
    /// which would hand two writers the same bytes.
    #[test]
    fn a_reservation_of_another_ring_opens_nothing() {
        let (mut one, mut two) = ([0u8; 16], [0u8; 16]);
        let (one, two) = (Ring::over(&mut one), Ring::over(&mut two));
        let mut foreign = one.reserve(4).expect("room");
        let held = two.reserve(4).expect("room");
        assert!(two.bytes_mut(&mut foreign).is_empty());
        assert_eq!(two.commit(foreign, 4), 0);
        assert!(
            two.holds_reservation(),
            "the other ring's reservation stays"
        );
        assert!(one.holds_reservation());
        two.abort(held);
        assert!(!two.holds_reservation());
    }

    /// A commit of no byte, and an abort, publish nothing and let the reservation go. Turned red
    /// by an empty record published, which a datagram link would send as an empty datagram.
    #[test]
    fn a_commit_of_nothing_publishes_nothing() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        let held = ring.reserve(4).expect("room");
        assert_eq!(ring.commit(held, 0), 0);
        assert!(ring.is_empty() && !ring.holds_reservation());
        let held = ring.reserve(4).expect("room");
        ring.abort(held);
        assert!(ring.is_empty() && !ring.holds_reservation());
    }

    /// A ring the reader empties starts over at its front, so a record may take every byte of
    /// it, a ring of one batch included. Turned red by a ring that keeps its cursors where they
    /// were, which refuses below.
    #[test]
    fn an_emptied_ring_starts_over_at_its_front() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        for _ in 0..3 {
            put(&ring, &[7u8; 16 - LENGTH]);
            assert!(ring.reserve(1).is_none(), "full");
            assert_eq!(ring.take_published(|span| span.len()), 16);
        }
    }

    /// A batch reserved at the front stays open while the reader takes the whole back part: its
    /// commit publishes it at the front, and the reader goes on there. Turned red by a reader that
    /// stays at the end of the back part, or a commit that loses the record.
    #[test]
    fn a_batch_open_at_the_front_while_the_back_drains_is_published_there() {
        let mut bytes = [0u8; 16];
        let ring = Ring::over(&mut bytes);
        put(&ring, b"aaaa");
        put(&ring, b"bbbb");
        assert!(next_record(&ring).is_some());
        let mut open = ring.reserve(4).expect("the front holds it");
        ring.bytes_mut(&mut open).copy_from_slice(b"cccc");
        assert!(next_record(&ring).is_some());
        assert!(peek(&ring).is_empty(), "nothing published yet");
        assert_eq!(ring.commit(open, 4), 4 + LENGTH);
        assert_eq!(next_record(&ring).as_deref(), Some(&b"cccc"[..]));
        assert!(ring.is_empty());
    }

    /// One writer and one reader on two threads: every record is taken once, whole and in the
    /// order it was committed, through a ring a few records long that wraps many times. Turned red
    /// by a reservation that reaches bytes the reader has not taken (a record read torn), or a
    /// cursor moved outside the hold.
    #[cfg(target_has_atomic = "8")]
    #[test]
    fn a_writer_and_a_reader_on_two_threads_pass_every_record_in_order() {
        use core::sync::atomic::AtomicBool;
        const RECORDS: u32 = 20_000;
        let mut bytes = [0u8; 64];
        let ring = TxRing::<AtomicBool>::over(&mut bytes);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for n in 0..RECORDS {
                    let payload = n.to_le_bytes().repeat(1 + (n % 5) as usize);
                    let mut reserved = loop {
                        if let Some(reserved) = ring.reserve(payload.len()) {
                            break reserved;
                        }
                        std::thread::yield_now();
                    };
                    ring.bytes_mut(&mut reserved).copy_from_slice(&payload);
                    ring.commit(reserved, payload.len());
                }
            });
            let mut next = 0u32;
            while next < RECORDS {
                if ring.is_empty() {
                    std::thread::yield_now();
                }
                ring.take_record(|payload| {
                    let expected = next.to_le_bytes().repeat(1 + (next % 5) as usize);
                    assert_eq!(payload, expected.as_slice(), "record {next}");
                    next += 1;
                    true
                });
            }
        });
        assert!(ring.is_empty());
    }
}
