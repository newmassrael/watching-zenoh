// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A payload as a decoder is handed it: its first bytes, how long it is, and
//! where the rest stands.
//!
//! A payload can be megabytes that came in many pieces, and a reader that writes
//! the first bytes of each value ([`crate::value_limit`]) goes to few of them. A
//! decoder that steps over a value by its length asks here for the bytes it goes
//! to next; one that has to read the payload from end to end asks for all of it,
//! and only then is it put together.

use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

/// The place one payload is put together in for a reader that goes over every
/// byte of it: a buffer a walk lends to one payload after another.
#[derive(Debug, Default)]
pub(crate) struct Room {
    bytes: RefCell<Vec<u8>>,
    /// Whether `bytes` are the payload's, put together by an earlier reader.
    holds: Cell<bool>,
}

#[cfg(feature = "dissect")]
impl Room {
    /// The room `buffer` gives, holding no payload.
    pub(crate) fn of(buffer: Vec<u8>) -> Self {
        Self {
            bytes: RefCell::new(buffer),
            holds: Cell::new(false),
        }
    }

    /// The buffer back, for the next payload.
    pub(crate) fn into_buffer(self) -> Vec<u8> {
        self.bytes.into_inner()
    }
}

/// Where the bytes of a payload that are not at hand are read from.
pub trait PayloadPieces {
    /// The payload from its byte `at` on, as far as it stands together, which is
    /// at least one byte before its end. `None` when those bytes are not there to
    /// read.
    fn from(&self, at: usize) -> Option<Cow<'_, [u8]>>;
}

/// One payload, read where it stands.
#[derive(Clone, Copy)]
pub struct PayloadRun<'p> {
    first: &'p [u8],
    len: usize,
    rest: Option<&'p dyn PayloadPieces>,
    room: Option<&'p Room>,
}

impl core::fmt::Debug for PayloadRun<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("PayloadRun")
            .field("at_hand", &self.first.len())
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl<'p> PayloadRun<'p> {
    /// A payload whose bytes are all at hand.
    pub fn together(payload: &'p [u8]) -> Self {
        Self {
            first: payload,
            len: payload.len(),
            rest: None,
            room: None,
        }
    }

    /// A payload of `len` bytes that begins with `first` and is read on from
    /// `rest`; without one, what is not at hand is not there to read.
    pub fn in_pieces(first: &'p [u8], len: usize, rest: Option<&'p dyn PayloadPieces>) -> Self {
        Self {
            first: first.get(..len).unwrap_or(first),
            len,
            rest,
            room: None,
        }
    }

    /// The payload put together in `room` when a reader needs it whole. A room is
    /// one payload's: what holds it reads no other's.
    #[cfg(feature = "dissect")]
    pub(crate) fn in_room<'r>(self, room: &'r Room) -> PayloadRun<'r>
    where
        'p: 'r,
    {
        PayloadRun {
            room: Some(room),
            ..self
        }
    }

    /// How long the payload is.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether the payload has no byte.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The payload from its byte `at` on, as far as it stands together: at least
    /// one byte before its end and none at it. `None` past the end, and when the
    /// bytes are not there to read.
    pub fn from(&self, at: usize) -> Option<Cow<'p, [u8]>> {
        if at >= self.len {
            return (at == self.len).then_some(Cow::Borrowed(&[]));
        }
        match self.first.get(at..) {
            Some(here) if !here.is_empty() => Some(Cow::Borrowed(here)),
            _ => self.rest?.from(at).filter(|bytes| !bytes.is_empty()),
        }
    }

    /// The `len` bytes at `at` together, copied only where they stand in more
    /// than one piece. `None` when the payload ends before them, and when they are
    /// not there to read.
    pub fn at(&self, at: usize, len: usize) -> Option<Cow<'p, [u8]>> {
        if at.checked_add(len)? > self.len {
            return None;
        }
        let here = self.from(at)?;
        if here.len() >= len {
            return Some(match here {
                Cow::Borrowed(bytes) => Cow::Borrowed(&bytes[..len]),
                Cow::Owned(mut bytes) => {
                    bytes.truncate(len);
                    Cow::Owned(bytes)
                }
            });
        }
        let mut together = Vec::with_capacity(len);
        together.extend_from_slice(&here);
        while together.len() < len {
            let next = self.from(at + together.len())?;
            let take = next.len().min(len - together.len());
            together.extend_from_slice(&next[..take]);
        }
        Some(Cow::Owned(together))
    }

    /// The first `most` bytes of the payload together, all of it when it has no
    /// more.
    pub fn up_to(&self, most: usize) -> Option<Cow<'p, [u8]>> {
        self.at(0, most.min(self.len))
    }

    /// What `read` makes of all of the payload together, which a decoder that
    /// goes over every byte asks for: read where it stands when it is at hand, and
    /// put together once otherwise, however many readers ask. `None` when some of
    /// it is not there to read.
    pub fn with_whole<R>(&self, read: impl FnOnce(&[u8]) -> R) -> Option<R> {
        if self.first.len() == self.len {
            return Some(read(self.first));
        }
        let Some(room) = self.room else {
            return Some(read(&self.at(0, self.len)?));
        };
        if !room.holds.get() {
            let mut bytes = room.bytes.borrow_mut();
            bytes.clear();
            bytes.reserve_exact(self.len);
            while bytes.len() < self.len {
                let next = self.from(bytes.len())?;
                let take = next.len().min(self.len - bytes.len());
                bytes.extend_from_slice(&next[..take]);
            }
            room.holds.set(true);
        }
        Some(read(&room.bytes.borrow()))
    }
}

/// A payload read from place to place, which keeps the piece it read last: a
/// decoder that goes through many small values asks for each piece once.
pub(crate) struct PayloadReader<'p> {
    run: PayloadRun<'p>,
    /// The payload from its byte `at` on, as far as the last piece goes.
    here: Cow<'p, [u8]>,
    at: usize,
}

impl<'p> PayloadReader<'p> {
    pub(crate) fn new(run: PayloadRun<'p>) -> Self {
        Self {
            run,
            here: Cow::Borrowed(&[]),
            at: 0,
        }
    }

    /// How long the payload is.
    pub(crate) fn len(&self) -> usize {
        self.run.len()
    }

    /// Stand at the piece that holds byte `at`, and say where in it that is.
    fn stand(&mut self, at: usize) -> Option<usize> {
        let within = at.checked_sub(self.at).filter(|&i| i < self.here.len());
        if within.is_some() {
            return within;
        }
        self.here = self.run.from(at).filter(|here| !here.is_empty())?;
        self.at = at;
        Some(0)
    }

    /// Fill `out` with the bytes at `at`. `None` when the payload ends before
    /// them, and when they are not there to read.
    pub(crate) fn fill(&mut self, at: usize, out: &mut [u8]) -> Option<()> {
        let mut done = 0;
        while done < out.len() {
            let from = self.stand(at.checked_add(done)?)?;
            let here = &self.here[from..];
            let take = here.len().min(out.len() - done);
            out[done..done + take].copy_from_slice(&here[..take]);
            done += take;
        }
        Some(())
    }

    /// The `len` bytes at `at` together, copied only where the payload's bytes
    /// are not at hand or stand in more than one piece. `None` as [`Self::fill`]
    /// says it.
    pub(crate) fn span(&mut self, at: usize, len: usize) -> Option<Cow<'p, [u8]>> {
        if at.checked_add(len)? > self.len() {
            return None;
        }
        if len == 0 {
            return Some(Cow::Borrowed(&[]));
        }
        let from = self.stand(at)?;
        if self.here.len() - from >= len {
            return Some(match &self.here {
                Cow::Borrowed(here) => Cow::Borrowed(&here[from..from + len]),
                Cow::Owned(here) => Cow::Owned(here[from..from + len].to_vec()),
            });
        }
        let mut together = Vec::with_capacity(len);
        while together.len() < len {
            let from = self.stand(at + together.len())?;
            let here = &self.here[from..];
            together.extend_from_slice(&here[..here.len().min(len - together.len())]);
        }
        Some(Cow::Owned(together))
    }
}

#[cfg(feature = "dissect")]
impl PayloadPieces for crate::messages::LastPayload<'_> {
    fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
        crate::messages::LastPayload::from(self, at)
    }
}

impl crate::proto_decode::WireRun for PayloadRun<'_> {
    fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
        PayloadRun::from(self, at)
    }

    fn at(&self, at: usize, len: usize) -> Option<Cow<'_, [u8]>> {
        PayloadRun::at(self, at, len)
    }
}

/// The row a payload stands at the end of: where the rest of one that was read by
/// its front ([`crate::front`]) is read from.
#[cfg(feature = "dissect")]
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowEnd<'a> {
    messages: crate::messages::Messages<'a>,
    index: usize,
}

#[cfg(feature = "dissect")]
impl<'a> RowEnd<'a> {
    /// The end of the row at `index` of `messages`.
    pub(crate) fn of(messages: crate::messages::Messages<'a>, index: usize) -> Self {
        Self { messages, index }
    }

    /// The payload of `len` bytes the row ends in, or `None` when it is no longer
    /// there to read.
    pub(crate) fn payload(&self, len: usize) -> Option<crate::messages::LastPayload<'a>> {
        self.messages.last_payload(self.index, len)
    }
}

/// A payload handed over in pieces, for a decoder's tests: what it says of the
/// same bytes together is what it has to say of them so.
#[cfg(test)]
pub(crate) mod in_pieces {
    use super::{PayloadPieces, PayloadRun};
    use crate::value_limit::ValueLimit;
    use alloc::borrow::Cow;

    struct Pieces<'a> {
        payload: &'a [u8],
        piece: usize,
        /// Whether a piece is a copy, as one read out of a compressed batch is.
        copied: bool,
    }

    impl PayloadPieces for Pieces<'_> {
        fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
            let end = ((at / self.piece + 1) * self.piece).min(self.payload.len());
            let here = self.payload.get(at..end)?;
            Some(if self.copied {
                Cow::Owned(here.to_vec())
            } else {
                Cow::Borrowed(here)
            })
        }
    }

    /// Hand `read` the payload in pieces of several lengths, with none and with
    /// some of its bytes at hand.
    pub(crate) fn each_way(payload: &[u8], mut read: impl FnMut(&PayloadRun<'_>)) {
        for piece in [1, 3, 4, 7, 64] {
            for copied in [false, true] {
                let pieces = Pieces {
                    payload,
                    piece,
                    copied,
                };
                for at_hand in [0, payload.len().min(5)] {
                    let first = &payload[..at_hand];
                    read(&PayloadRun::in_pieces(first, payload.len(), Some(&pieces)));
                }
            }
        }
    }

    /// `read` says of `payload`, and of every front of it, the same in pieces as
    /// together, under no limit and under some.
    pub(crate) fn assert_reads_alike<R: PartialEq + core::fmt::Debug>(
        payload: &[u8],
        read: impl Fn(&PayloadRun<'_>, ValueLimit) -> R,
    ) {
        for end in 0..=payload.len() {
            let payload = &payload[..end];
            for limit in [0, 1, 3, 8].map(ValueLimit::at_most) {
                let together = read(&PayloadRun::together(payload), limit);
                each_way(payload, |run| {
                    let read = read(run, limit);
                    assert_eq!(read, together, "{payload:02x?} within {limit:?}: {run:?}");
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "dissect")]
    use super::Room;
    use super::{PayloadPieces, PayloadReader, PayloadRun};
    use alloc::borrow::Cow;
    use alloc::vec::Vec;
    use core::cell::Cell;

    /// A payload in pieces of three bytes, counting the pieces asked for.
    struct Threes<'a> {
        payload: &'a [u8],
        asked: Cell<usize>,
    }

    impl PayloadPieces for Threes<'_> {
        fn from(&self, at: usize) -> Option<Cow<'_, [u8]>> {
            self.asked.set(self.asked.get() + 1);
            let end = (at / 3 * 3 + 3).min(self.payload.len());
            self.payload.get(at..end).map(Cow::Borrowed)
        }
    }

    fn whole(run: &PayloadRun<'_>) -> Option<Vec<u8>> {
        run.with_whole(<[u8]>::to_vec)
    }

    #[cfg(feature = "dissect")]
    #[test]
    fn a_room_holds_one_payload_after_another_and_puts_each_together_once() {
        let (long, short): (Vec<u8>, Vec<u8>) = ((0..20).collect(), (40..49).collect());
        let mut buffer = Vec::new();
        for payload in [&long, &short, &long] {
            let pieces = Threes {
                payload,
                asked: Cell::new(0),
            };
            let room = Room::of(buffer);
            let run = PayloadRun::in_pieces(&payload[..2], payload.len(), Some(&pieces));
            let run = run.in_room(&room);
            assert_eq!(whole(&run).as_ref(), Some(payload));
            let asked = pieces.asked.get();
            assert_eq!(whole(&run).as_ref(), Some(payload));
            assert_eq!(pieces.asked.get(), asked, "put together a second time");
            // What a reader does with the whole may ask for it again.
            assert_eq!(
                run.with_whole(|_| whole(&run)).flatten().as_ref(),
                Some(payload)
            );
            buffer = room.into_buffer();
            assert_eq!(buffer.capacity(), long.len());
        }
        // A payload at hand needs no room, and one that is gone leaves none held.
        let room = Room::default();
        let run = PayloadRun::together(&long).in_room(&room);
        assert_eq!(whole(&run).as_ref(), Some(&long));
        let run = PayloadRun::in_pieces(b"abc", 5, None).in_room(&room);
        assert_eq!(whole(&run), None);
        assert_eq!(whole(&run), None);
    }

    #[test]
    fn a_payload_in_pieces_reads_as_the_one_it_is() {
        let payload: Vec<u8> = (0..20).collect();
        for at_hand in 0..=payload.len() {
            let pieces = Threes {
                payload: &payload,
                asked: Cell::new(0),
            };
            let run = PayloadRun::in_pieces(&payload[..at_hand], payload.len(), Some(&pieces));
            assert_eq!(run.len(), 20);
            assert_eq!(whole(&run).as_deref(), Some(&payload[..]), "{at_hand}");
            for at in 0..=payload.len() {
                for len in 0..=payload.len() - at {
                    assert_eq!(run.at(at, len).as_deref(), Some(&payload[at..at + len]));
                }
                assert_eq!(run.at(at, payload.len() - at + 1), None);
                let here = run.from(at).expect("the payload is there");
                assert_eq!(*here, payload[at..at + here.len()]);
                assert_eq!(here.is_empty(), at == payload.len());
            }
            assert_eq!(run.from(21), None);
        }
    }

    #[test]
    fn what_is_at_hand_asks_for_no_piece_and_the_rest_for_those_it_stands_in() {
        let payload: Vec<u8> = (0..20).collect();
        let pieces = Threes {
            payload: &payload,
            asked: Cell::new(0),
        };
        let run = PayloadRun::in_pieces(&payload[..7], payload.len(), Some(&pieces));
        assert_eq!(run.up_to(7).as_deref(), Some(&payload[..7]));
        assert!(matches!(run.at(2, 5), Some(Cow::Borrowed(_))));
        assert_eq!(pieces.asked.get(), 0);
        // One piece holds bytes 9 to 11.
        assert!(matches!(run.at(9, 3), Some(Cow::Borrowed(_))));
        assert_eq!(pieces.asked.get(), 1);
        assert_eq!(run.at(11, 2).as_deref(), Some(&payload[11..13]));
        assert_eq!(pieces.asked.get(), 3);
    }

    #[test]
    fn a_reader_reads_the_same_bytes_and_asks_for_a_piece_once() {
        let payload: Vec<u8> = (0..20).collect();
        for at in 0..=payload.len() {
            for len in 0..=payload.len() - at {
                let pieces = Threes {
                    payload: &payload,
                    asked: Cell::new(0),
                };
                let run = PayloadRun::in_pieces(&payload[..4], payload.len(), Some(&pieces));
                let mut reader = PayloadReader::new(run);
                let wanted = &payload[at..at + len];
                assert_eq!(reader.span(at, len).as_deref(), Some(wanted));
                let mut out = alloc::vec![0; len];
                assert_eq!(reader.fill(at, &mut out), Some(()));
                assert_eq!(out, wanted);
                assert_eq!(reader.span(at, payload.len() - at + 1), None);
            }
        }
        let pieces = Threes {
            payload: &payload,
            asked: Cell::new(0),
        };
        let mut reader =
            PayloadReader::new(PayloadRun::in_pieces(&[], payload.len(), Some(&pieces)));
        for (at, byte) in payload.iter().enumerate() {
            assert_eq!(reader.span(at, 1).as_deref(), Some(&[*byte][..]));
        }
        assert_eq!(pieces.asked.get(), 7);
        let mut gone = PayloadReader::new(PayloadRun::in_pieces(b"abc", 5, None));
        assert_eq!(gone.span(2, 2), None);
        assert_eq!(gone.fill(3, &mut [0]), None);
        assert_eq!(gone.span(1, 2).as_deref(), Some(&b"bc"[..]));
    }

    #[test]
    fn bytes_that_are_not_there_are_not_made_up() {
        let run = PayloadRun::in_pieces(b"abc", 5, None);
        assert_eq!(run.up_to(3).as_deref(), Some(&b"abc"[..]));
        assert_eq!(run.at(2, 2), None);
        assert_eq!(run.from(3), None);
        assert_eq!(whole(&run), None);
        assert_eq!(run.from(5).as_deref(), Some(&b""[..]));
        // No more than the payload is taken for it.
        let run = PayloadRun::in_pieces(b"abcdef", 5, None);
        assert_eq!(whole(&run).as_deref(), Some(&b"abcde"[..]));
        assert!(PayloadRun::together(b"").is_empty());
    }
}
