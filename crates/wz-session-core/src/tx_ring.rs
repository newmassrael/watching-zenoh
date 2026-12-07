// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The transmit ring of one transport (`docs/design/link-tx-ring.md`): the bytes a session writes
//! its batches into and its link writes to the wire from, in records of
//! `[length: u16 LE][payload]`, the length being zenoh's stream framing
//! ([`STREAM_BATCH_LENGTH_BYTES`]), so a stream link writes the records as they lie and a datagram
//! link writes each payload alone.
//!
//! The writer holds at most one reservation, contiguous, at the write cursor or, where the end of
//! the ring is too short, at its front ([`TxRing::reserve`]); it writes its batch there in place,
//! for as many calls as the batch stays open ([`TxRing::reserved_mut`]), and publishes it
//! ([`TxRing::commit`]). A commit has no failure path: everything that can be refused is refused
//! at the reservation, before a byte is accepted into it. The reader takes the published bytes as
//! one contiguous span ([`TxRing::published`]) and says how much the wire took
//! ([`TxRing::consume`]); what it did not take stays first, the ring's one tail.
//!
//! [`STREAM_BATCH_LENGTH_BYTES`]: crate::link::STREAM_BATCH_LENGTH_BYTES

use core::cmp::min;

use crate::link::STREAM_BATCH_LENGTH_BYTES;

/// The bytes of a record's length, in front of its payload.
const LENGTH: usize = STREAM_BATCH_LENGTH_BYTES;

/// The most payload one record holds: what its length can say.
pub const MAX_RECORD_PAYLOAD: usize = u16::MAX as usize;

/// The one reservation a writer holds: where its record starts, and how many payload bytes it may
/// hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reserved {
    at: usize,
    room: usize,
}

/// A bipartite ring of records over borrowed bytes: published records lie from the read cursor to
/// the write cursor, or, once a record was reserved at the front, from the read cursor to the end
/// of the back part and then from the front to the write cursor.
#[derive(Debug)]
pub struct TxRing<'a> {
    bytes: &'a mut [u8],
    /// The first published byte the reader has not consumed.
    read: usize,
    /// One past the last published byte of the part the next record follows.
    write: usize,
    /// While the ring has wrapped, where the published bytes of its back part end: the reader
    /// takes `read .. end`, then the front from the first byte.
    wrapped_end: Option<usize>,
    reserved: Option<Reserved>,
}

impl<'a> TxRing<'a> {
    /// An empty ring over `bytes`.
    pub fn over(bytes: &'a mut [u8]) -> Self {
        Self {
            bytes,
            read: 0,
            write: 0,
            wrapped_end: None,
            reserved: None,
        }
    }

    /// The bytes the ring is laid over.
    pub fn capacity(&self) -> usize {
        self.bytes.len()
    }

    /// Nothing published is left to consume.
    pub fn is_empty(&self) -> bool {
        self.wrapped_end.is_none() && self.read == self.write
    }

    /// Whether the writer holds a reservation.
    pub fn holds_reservation(&self) -> bool {
        self.reserved.is_some()
    }

    /// Reserve a record of up to `want` payload bytes, contiguous: at the write cursor where the
    /// bytes behind it hold the record, at the front where they do not and the front holds it
    /// before the read cursor, and refused otherwise, as it is while another reservation is held,
    /// for a `want` of nothing and for one past [`MAX_RECORD_PAYLOAD`]. A refusal changes nothing.
    /// The payload's bytes, to write the batch into.
    pub fn reserve(&mut self, want: usize) -> Option<&mut [u8]> {
        if self.reserved.is_some() || want == 0 || want > MAX_RECORD_PAYLOAD {
            return None;
        }
        let need = want.checked_add(LENGTH)?;
        // An empty ring starts over at its front, so a record may take every byte of it.
        if self.is_empty() {
            self.read = 0;
            self.write = 0;
        }
        let at = match self.wrapped_end {
            None if self.bytes.len().checked_sub(self.write)? >= need => self.write,
            None if need <= self.read => 0,
            Some(_) if self.read.checked_sub(self.write)? >= need => self.write,
            _ => return None,
        };
        self.reserved = Some(Reserved { at, room: want });
        self.reserved_mut()
    }

    /// The payload's bytes of the reservation held, written for as many calls as the batch in it
    /// stays open; `None` without one.
    pub fn reserved_mut(&mut self) -> Option<&mut [u8]> {
        let reserved = self.reserved?;
        let from = reserved.at.checked_add(LENGTH)?;
        let to = from.checked_add(reserved.room)?;
        self.bytes.get_mut(from..to)
    }

    /// Publish the first `len` payload bytes of the reservation, no more than it holds, as one
    /// record, its length written in front: the bytes published, payload and length. A commit of
    /// no byte publishes nothing and lets the reservation go, as [`Self::abort`] does. Never
    /// refused.
    pub fn commit(&mut self, len: usize) -> usize {
        let Some(reserved) = self.reserved.take() else {
            return 0;
        };
        let len = min(len, reserved.room);
        let Ok(length) = u16::try_from(len) else {
            return 0;
        };
        if len == 0 {
            return 0;
        }
        let end = reserved.at.saturating_add(LENGTH).saturating_add(len);
        if let Some(place) = self
            .bytes
            .get_mut(reserved.at..reserved.at.saturating_add(LENGTH))
        {
            place.copy_from_slice(&length.to_le_bytes());
        }
        // A record reserved at the front while the back part ran on wraps the ring.
        if reserved.at != self.write {
            self.wrapped_end = Some(self.write);
        }
        self.write = end;
        self.settle();
        end.saturating_sub(reserved.at)
    }

    /// Let the reservation go, publishing nothing of it.
    pub fn abort(&mut self) {
        self.reserved = None;
    }

    /// The published bytes the reader takes next, contiguous: of the back part while the ring has
    /// wrapped, of the front after it. Records lie whole in it, the first perhaps begun.
    pub fn published(&self) -> &[u8] {
        let end = self.wrapped_end.unwrap_or(self.write);
        self.bytes.get(self.read..end).unwrap_or_default()
    }

    /// The wire took the first `n` bytes of [`Self::published`], no more than it holds: what is
    /// left of them is first in the next span.
    pub fn consume(&mut self, n: usize) {
        let n = min(n, self.published().len());
        self.read = self.read.saturating_add(n);
        self.settle();
    }

    /// The payload of the first record, where the reader stands at a record's start (a reader of
    /// whole records, a datagram link's, always does).
    pub fn record(&self) -> Option<&[u8]> {
        let span = self.published();
        let length = span.first_chunk::<LENGTH>()?;
        let len = usize::from(u16::from_le_bytes(*length));
        span.get(LENGTH..LENGTH.checked_add(len)?)
    }

    /// Consume the first record whole ([`Self::record`]): the bytes it took, nothing where no
    /// whole record is first.
    pub fn consume_record(&mut self) -> usize {
        let Some(len) = self.record().map(<[u8]>::len) else {
            return 0;
        };
        let whole = len.saturating_add(LENGTH);
        self.consume(whole);
        whole
    }

    /// The reader past the back part goes on at the front, and a ring it emptied with no
    /// reservation held starts over at its first byte.
    fn settle(&mut self) {
        if self.wrapped_end == Some(self.read) {
            self.wrapped_end = None;
            self.read = 0;
        }
        if self.reserved.is_none() && self.is_empty() {
            self.read = 0;
            self.write = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::{TxRing, LENGTH, MAX_RECORD_PAYLOAD};

    /// Reserve `payload.len()` bytes, write `payload` and commit it whole.
    fn put(ring: &mut TxRing<'_>, payload: &[u8]) {
        ring.reserve(payload.len())
            .expect("room for the record")
            .copy_from_slice(payload);
        assert_eq!(ring.commit(payload.len()), payload.len() + LENGTH);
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

    /// A record's length is its payload's, little-endian, in front of it, and a commit publishes
    /// no more than the reservation held: a batch written short is published at its length.
    /// Turned red by a length written big-endian, or one counting the length's own bytes.
    #[test]
    fn a_record_is_its_payloads_length_then_the_payload() {
        let mut bytes = [0u8; 32];
        let mut ring = TxRing::over(&mut bytes);
        let room = ring.reserve(8).expect("room");
        room[..3].copy_from_slice(b"abc");
        assert_eq!(ring.commit(3), 3 + LENGTH, "published as written");
        assert_eq!(ring.published(), record(b"abc").as_slice());
        assert_eq!(ring.record(), Some(&b"abc"[..]));
        assert_eq!(ring.consume_record(), 3 + LENGTH);
        assert!(ring.is_empty());
    }

    /// A reservation the free bytes do not hold is refused and changes nothing, as are a second
    /// reservation while one is held, a reservation of nothing and one past what a length says.
    /// Turned red by a reservation that runs over the bytes the reader has not consumed.
    #[test]
    fn a_reservation_past_the_free_bytes_is_refused_and_changes_nothing() {
        let mut bytes = [0u8; 16];
        let mut ring = TxRing::over(&mut bytes);
        put(&mut ring, b"0123456789");
        assert!(
            ring.reserve(5).is_none(),
            "4 bytes are free behind the record"
        );
        assert_eq!(ring.published(), record(b"0123456789").as_slice());
        assert!(!ring.holds_reservation());
        assert!(
            ring.reserve(2).is_some(),
            "CONTROL: 4 bytes hold a record of 2"
        );
        assert!(ring.reserve(1).is_none(), "one reservation at a time");
        ring.abort();
        assert!(ring.reserve(0).is_none());
        let mut large = std::vec![0u8; MAX_RECORD_PAYLOAD + 2 * LENGTH];
        let mut ring = TxRing::over(&mut large);
        assert!(ring.reserve(MAX_RECORD_PAYLOAD + 1).is_none());
        assert!(ring.reserve(MAX_RECORD_PAYLOAD).is_some());
    }

    /// Where the end is too short a record is reserved at the front, but only where the front
    /// holds it before the bytes the reader has not consumed; the reader takes the back part
    /// first and the front after it. Turned red by a front reservation over unread bytes, or a
    /// reader that takes the front before the back.
    #[test]
    fn a_record_wraps_to_the_front_only_where_the_front_is_free() {
        let mut bytes = [0u8; 16];
        let mut ring = TxRing::over(&mut bytes);
        put(&mut ring, b"aaaa");
        put(&mut ring, b"bbbb");
        assert!(
            ring.reserve(4).is_none(),
            "4 bytes left at the end, and the front is unread"
        );
        assert_eq!(ring.consume_record(), 4 + LENGTH);
        put(&mut ring, b"cccc");
        assert_eq!(
            ring.published(),
            record(b"bbbb").as_slice(),
            "the back first"
        );
        assert_eq!(ring.consume_record(), 4 + LENGTH);
        assert_eq!(
            ring.published(),
            record(b"cccc").as_slice(),
            "then the front"
        );
        assert!(
            ring.reserve(8).is_some(),
            "the ten bytes behind the front record are free"
        );
    }

    /// A wire that takes part of the published bytes leaves the rest first: the ring's one tail,
    /// written before anything published after it. Turned red by a consume that drops the rest,
    /// or one past what was published.
    #[test]
    fn a_partial_consume_leaves_the_tail_first() {
        let mut bytes = [0u8; 32];
        let mut ring = TxRing::over(&mut bytes);
        put(&mut ring, b"first");
        ring.consume(3);
        put(&mut ring, b"next");
        let mut expected = record(b"first")[3..].to_vec();
        expected.extend_from_slice(&record(b"next"));
        assert_eq!(ring.published(), expected.as_slice());
        ring.consume(usize::MAX);
        assert!(ring.is_empty(), "no more than published is consumed");
    }

    /// A commit of no byte, and an abort, publish nothing and let the reservation go. Turned red
    /// by an empty record published, which a datagram link would send as an empty datagram.
    #[test]
    fn a_commit_of_nothing_publishes_nothing() {
        let mut bytes = [0u8; 16];
        let mut ring = TxRing::over(&mut bytes);
        assert!(ring.reserve(4).is_some());
        assert_eq!(ring.commit(0), 0);
        assert!(ring.is_empty() && !ring.holds_reservation());
        assert!(ring.reserve(4).is_some());
        ring.abort();
        assert!(ring.is_empty() && !ring.holds_reservation());
        assert_eq!(ring.commit(4), 0, "nothing to commit without a reservation");
    }

    /// A ring the reader empties starts over at its front, so a record may take every byte of
    /// it. Turned red by a ring that keeps its cursors where they were, which refuses below.
    #[test]
    fn an_emptied_ring_starts_over_at_its_front() {
        let mut bytes = [0u8; 16];
        let mut ring = TxRing::over(&mut bytes);
        put(&mut ring, b"0123456789");
        ring.consume(usize::MAX);
        assert!(ring.reserve(16 - LENGTH).is_some());
    }

    /// A batch reserved at the front stays open while the reader takes the whole back part: its
    /// commit publishes it at the front, and the reader goes on there. Turned red by a reader that
    /// stays at the end of the back part, or a commit that loses the record.
    #[test]
    fn a_batch_open_at_the_front_while_the_back_drains_is_published_there() {
        let mut bytes = [0u8; 16];
        let mut ring = TxRing::over(&mut bytes);
        put(&mut ring, b"aaaa");
        put(&mut ring, b"bbbb");
        ring.consume_record();
        ring.reserve(4)
            .expect("the front holds it")
            .copy_from_slice(b"cccc");
        ring.consume(usize::MAX);
        assert!(ring.published().is_empty(), "nothing published yet");
        assert_eq!(ring.commit(4), 4 + LENGTH);
        assert_eq!(ring.record(), Some(&b"cccc"[..]));
        ring.consume_record();
        assert!(ring.is_empty());
    }
}
