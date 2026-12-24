// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! ONE DIRECTION OF A STREAM A LAYER BELOW DECRYPTED, kept in pieces.
//!
//! The bytes exist nowhere in the capture, so the dissection owns the one copy
//! of them its messages are read again from. They are kept in pieces of a
//! bounded size and let go of from the front a piece at a time: a direction held
//! to a byte ceiling gives up a unit for every unit that arrives, and one run of
//! memory would move all that stays each time and hold twice what it was.

use alloc::borrow::Cow;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// The most bytes one piece holds, and so the most a released front can leave
/// behind.
const PIECE: usize = 64 * 1024;

/// One direction's plaintext from absolute stream offset [`Self::from`] on.
#[derive(Debug, Default)]
pub(crate) struct Plaintext {
    /// The pieces in stream order, each with the offset of its first byte. Each
    /// but the last is full, and none is empty.
    pieces: VecDeque<(usize, Vec<u8>)>,
    from: usize,
    end: usize,
}

impl Plaintext {
    /// The offset of the first byte held.
    pub(crate) fn from(&self) -> usize {
        self.from
    }

    /// One past the last byte appended.
    pub(crate) fn end(&self) -> usize {
        self.end
    }

    /// Bytes held.
    pub(crate) fn len(&self) -> usize {
        self.end - self.from
    }

    /// Append the next bytes of the stream.
    pub(crate) fn append(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            let at = self.end;
            let room = match self.pieces.back() {
                Some((_, piece)) if piece.len() < PIECE => PIECE - piece.len(),
                _ => {
                    self.pieces.push_back((at, Vec::new()));
                    PIECE
                }
            };
            let Some((_, piece)) = self.pieces.back_mut() else {
                return;
            };
            let (now, rest) = bytes.split_at(bytes.len().min(room));
            let needed = piece.len() + now.len();
            if needed > piece.capacity() {
                // Doubling, as a `Vec` grows, and never past the piece's size.
                let to = needed.max(2 * piece.len()).min(PIECE);
                piece.reserve_exact(to - piece.len());
            }
            piece.extend_from_slice(now);
            self.end += now.len();
            bytes = rest;
        }
    }

    /// Bytes `from..to` of the stream, when all of them are held: borrowed out of
    /// one piece, gathered where they span several.
    pub(crate) fn get(&self, from: usize, to: usize) -> Option<Cow<'_, [u8]>> {
        if from < self.from || to > self.end || from > to {
            return None;
        }
        if from == to {
            return Some(Cow::Borrowed(&[]));
        }
        let first = self
            .pieces
            .partition_point(|(at, _)| *at <= from)
            .checked_sub(1)?;
        let (at, piece) = self.pieces.get(first)?;
        if let Some(whole) = piece.get(from - at..to - at) {
            return Some(Cow::Borrowed(whole));
        }
        let mut gathered = Vec::with_capacity(to - from);
        for (at, piece) in self.pieces.iter().skip(first) {
            if *at >= to {
                break;
            }
            let span = from.saturating_sub(*at)..(to - at).min(piece.len());
            gathered.extend_from_slice(piece.get(span)?);
        }
        (gathered.len() == to - from).then_some(Cow::Owned(gathered))
    }

    /// Let go of the bytes before stream offset `at`, and say how many went. A
    /// piece `at` falls in stays until its last byte goes.
    pub(crate) fn release_before(&mut self, at: usize) -> usize {
        let at = at.clamp(self.from, self.end);
        let gone = at - self.from;
        self.from = at;
        while self
            .pieces
            .front()
            .is_some_and(|(first, piece)| first + piece.len() <= at)
        {
            let _ = self.pieces.pop_front();
        }
        gone
    }

    /// Bytes held on the heap.
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.pieces.capacity() * core::mem::size_of::<(usize, Vec<u8>)>()
            + self
                .pieces
                .iter()
                .map(|(_, piece)| piece.capacity())
                .sum::<usize>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The stream the tests append: byte `n` of it is `n` folded into a byte, by a
    /// factor no piece size is a multiple of.
    fn stream(len: usize) -> Vec<u8> {
        (0..len).map(|n| (n % 251) as u8).collect()
    }

    #[test]
    fn a_read_gives_the_bytes_appended_wherever_the_pieces_end() {
        let whole = stream(3 * PIECE + 100);
        let mut held = Plaintext::default();
        for part in whole.chunks(40_000) {
            held.append(part);
        }
        assert_eq!(
            (held.from(), held.end(), held.len()),
            (0, whole.len(), whole.len())
        );
        for (from, to) in [
            (0, 0),
            (0, 10),
            (PIECE - 5, PIECE),
            (PIECE - 5, PIECE + 5),
            (10, 3 * PIECE + 50),
            (3 * PIECE, whole.len()),
        ] {
            assert_eq!(held.get(from, to).as_deref(), Some(&whole[from..to]));
        }
        assert!(matches!(held.get(5, 10), Some(Cow::Borrowed(_))));
        assert_eq!(held.get(0, whole.len() + 1), None, "past the end");
        assert_eq!(held.get(10, 5), None, "backwards");
    }

    #[test]
    fn a_released_front_is_gone_and_leaves_at_most_a_piece_behind() {
        let whole = stream(5 * PIECE);
        let mut held = Plaintext::default();
        let mut released = 0;
        for (round, part) in whole.chunks(1_000).enumerate() {
            held.append(part);
            let keep_from = ((round + 1) * 1_000).saturating_sub(10_000);
            released += held.release_before(keep_from);
            assert!(
                held.allocated_bytes() <= held.len() + 2 * PIECE + 1_024,
                "{} bytes allocated for {} held",
                held.allocated_bytes(),
                held.len()
            );
        }
        assert_eq!(released, held.from());
        assert_eq!(held.get(held.from() - 1, held.end()), None);
        assert_eq!(
            held.get(held.from(), held.end()).as_deref(),
            Some(&whole[held.from()..])
        );
        assert_eq!(
            held.release_before(0),
            0,
            "nothing comes back or goes twice"
        );
        assert_eq!(held.release_before(usize::MAX), held.end() - released);
        assert_eq!(held.len(), 0);
        held.append(b"on");
        assert_eq!(
            held.get(held.end() - 2, held.end()).as_deref(),
            Some(&b"on"[..])
        );
    }
}
