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
        }
    }

    /// A payload of `len` bytes that begins with `first` and is read on from
    /// `rest`; without one, what is not at hand is not there to read.
    pub fn in_pieces(first: &'p [u8], len: usize, rest: Option<&'p dyn PayloadPieces>) -> Self {
        Self {
            first: first.get(..len).unwrap_or(first),
            len,
            rest,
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

    /// All of the payload together: what a decoder that reads it from end to end
    /// pays for.
    pub fn whole(&self) -> Option<Cow<'p, [u8]>> {
        self.at(0, self.len)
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

#[cfg(test)]
mod tests {
    use super::{PayloadPieces, PayloadRun};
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
            assert_eq!(run.whole().as_deref(), Some(&payload[..]), "{at_hand}");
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
    fn bytes_that_are_not_there_are_not_made_up() {
        let run = PayloadRun::in_pieces(b"abc", 5, None);
        assert_eq!(run.up_to(3).as_deref(), Some(&b"abc"[..]));
        assert_eq!(run.at(2, 2), None);
        assert_eq!(run.from(3), None);
        assert_eq!(run.whole(), None);
        assert_eq!(run.from(5).as_deref(), Some(&b""[..]));
        // No more than the payload is taken for it.
        let run = PayloadRun::in_pieces(b"abcdef", 5, None);
        assert_eq!(run.whole().as_deref(), Some(&b"abcde"[..]));
        assert!(PayloadRun::together(b"").is_empty());
    }
}
