// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The RUNS of a message's bytes that have arrived, a fixed number of them at most, and a piece
//! put where it stands in the message.
//!
//! A sender puts its pieces in their turn and one link keeps it, so the bytes that arrived are one
//! run but for what was lost; a bound on the runs is a bound on the gaps kept track of, and a
//! piece that would open one more gap is taken for lost as well.
//!
//! A node of a transfer protocol and a subscriber of a segmented message join their pieces here,
//! each in the room it has for the message: what a piece is of, and where it stands, is theirs to
//! say.

/// The most runs kept.
pub const MAX_RUNS: usize = 8;

/// What a piece did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Added {
    /// Some of its bytes are new.
    New,
    /// Every byte of it had arrived, and those that did are kept.
    Held,
    /// It would be one run too many: nothing changed.
    Full,
    /// It does not lie in the room there is: nothing changed.
    Outside,
}

/// Runs of bytes, in their order, no two of which touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Runs {
    runs: [(usize, usize); MAX_RUNS],
    len: usize,
}

impl Runs {
    /// No byte has arrived.
    pub const NONE: Self = Self {
        runs: [(0, 0); MAX_RUNS],
        len: 0,
    };

    #[inline]
    fn kept(&self) -> &[(usize, usize)] {
        self.runs.get(..self.len).unwrap_or_default()
    }

    /// How many bytes have arrived from the first on, with none missing between.
    #[inline]
    pub fn front(&self) -> usize {
        match self.kept().first() {
            Some((0, end)) => *end,
            _ => 0,
        }
    }

    /// How many bytes have arrived.
    pub fn bytes(&self) -> usize {
        self.kept().iter().map(|(start, end)| end - start).sum()
    }

    /// Put the piece `chunk` at `start` of the message `room` holds.
    ///
    /// A piece some of whose bytes had arrived is put whole: two pieces that overlap are of one
    /// message, and say the same of it.
    #[inline]
    pub fn put(&mut self, room: &mut [u8], start: usize, chunk: &[u8]) -> Added {
        let held = room.get_mut(start..);
        let Some(held) = held.and_then(|rest| rest.get_mut(..chunk.len())) else {
            return Added::Outside;
        };
        // The room holds the piece, so its end is one of the room's places.
        let added = self.add(start, start + chunk.len());
        if added == Added::New {
            held.copy_from_slice(chunk);
        }
        added
    }

    /// The bytes from `start` up to `end` arrived.
    #[inline]
    fn add(&mut self, start: usize, end: usize) -> Added {
        match self.runs.first_mut() {
            // A piece in its turn, of a message that has lost none.
            Some(run) if self.len == 1 && run.1 == start && start < end => {
                run.1 = end;
                Added::New
            }
            _ => self.add_anywhere(start, end),
        }
    }

    /// A message's first piece, one after a piece that was lost, or one that is late.
    #[inline(never)]
    fn add_anywhere(&mut self, start: usize, end: usize) -> Added {
        let kept = self.kept();
        // The runs it touches are the ones from `first` up to `past`.
        let first = kept.iter().take_while(|run| run.1 < start).count();
        let past = kept.iter().take_while(|run| run.0 <= end).count();
        let touched = kept.get(first..past).unwrap_or_default();
        let run = match (touched.first(), touched.last()) {
            (Some(low), Some(high)) => {
                let joined = (start.min(low.0), end.max(high.1));
                if *low == joined {
                    return Added::Held;
                }
                joined
            }
            _ if self.len == MAX_RUNS => return Added::Full,
            _ => (start, end),
        };
        // The runs before it, it, and the ones after the last it touches, laid out afresh: no
        // place of the table is reached but by walking it.
        let after = kept.iter().skip(past.max(first));
        let laid = kept
            .iter()
            .take(first)
            .chain(core::iter::once(&run))
            .chain(after);
        let mut runs = [(0, 0); MAX_RUNS];
        let len = runs
            .iter_mut()
            .zip(laid)
            .map(|(slot, run)| *slot = *run)
            .count();
        *self = Self { runs, len };
        Added::New
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(added: &[(usize, usize)]) -> Runs {
        let mut runs = Runs::NONE;
        for (start, end) in added {
            assert_eq!(runs.add(*start, *end), Added::New, "{start}..{end}");
        }
        runs
    }

    #[test]
    fn runs_that_touch_are_one() {
        let mut runs = after(&[(0, 4), (4, 8), (12, 16)]);
        assert_eq!(runs.kept(), [(0, 8), (12, 16)]);
        assert_eq!((runs.front(), runs.bytes()), (8, 12));
        assert_eq!(runs.add(8, 12), Added::New);
        assert_eq!(runs.kept(), [(0, 16)]);
        assert_eq!((runs.front(), runs.bytes()), (16, 16));
    }

    #[test]
    fn a_run_may_join_several_and_one_before_the_first_is_kept_in_its_place() {
        let mut runs = after(&[(20, 24), (4, 8), (12, 16), (30, 34)]);
        assert_eq!(runs.kept(), [(4, 8), (12, 16), (20, 24), (30, 34)]);
        assert_eq!(
            (runs.front(), runs.bytes()),
            (0, 16),
            "the first byte is missing"
        );
        assert_eq!(runs.add(6, 22), Added::New);
        assert_eq!(runs.kept(), [(4, 24), (30, 34)]);
    }

    #[test]
    fn bytes_that_had_arrived_are_held() {
        let mut runs = after(&[(0, 8), (12, 16)]);
        for (start, end) in [(0, 8), (2, 6), (12, 13)] {
            assert_eq!(runs.add(start, end), Added::Held, "{start}..{end}");
        }
        assert_eq!(runs.add(7, 9), Added::New, "one byte of it is new");
        assert_eq!(runs.kept(), [(0, 9), (12, 16)]);
    }

    #[test]
    fn a_piece_is_put_where_it_stands_and_one_outside_the_room_changes_nothing() {
        let mut runs = Runs::NONE;
        let mut room = [0u8; 6];
        assert_eq!(runs.put(&mut room, 0, &[1, 2]), Added::New);
        assert_eq!(runs.put(&mut room, 2, &[3, 4]), Added::New);
        assert_eq!((room, runs.front()), ([1, 2, 3, 4, 0, 0], 4));
        assert_eq!(runs.put(&mut room, 1, &[9, 9]), Added::Held);
        for (start, chunk) in [(5, &[8, 8][..]), (7, &[8]), (usize::MAX, &[8])] {
            assert_eq!(runs.put(&mut room, start, chunk), Added::Outside, "{start}");
        }
        assert_eq!(runs.put(&mut room, 4, &[]), Added::Held, "no byte is new");
        assert_eq!((room, runs.front()), ([1, 2, 3, 4, 0, 0], 4));
        assert_eq!(runs.put(&mut room, 4, &[5, 6]), Added::New);
        assert_eq!((room, runs.front()), ([1, 2, 3, 4, 5, 6], 6));
    }

    #[test]
    fn one_gap_too_many_is_not_kept_and_a_filled_one_makes_room() {
        let mut runs = Runs::NONE;
        for n in 0..MAX_RUNS {
            assert_eq!(runs.add(n * 4, n * 4 + 2), Added::New);
        }
        let full = runs;
        assert_eq!(runs.add(1000, 1001), Added::Full);
        assert_eq!(runs, full);
        assert_eq!(runs.add(2, 4), Added::New, "it fills a gap");
        assert_eq!(runs.add(1000, 1001), Added::New);
    }
}
