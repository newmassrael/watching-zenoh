// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The RUNS of a message's bytes that have arrived, a fixed number of them at most.
//!
//! A sender puts its pieces in their turn and one link keeps it, so the bytes that arrived are one
//! run but for what was lost; a bound on the runs is a bound on the gaps kept track of, and a
//! piece that would open one more gap is taken for lost as well.

/// The most runs kept.
pub(super) const MAX_RUNS: usize = 8;

/// What adding a run did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Added {
    /// Some of its bytes are new.
    New,
    /// Every byte of it had arrived.
    Held,
    /// It would be one run too many: nothing changed.
    Full,
}

/// Runs of bytes, in their order, no two of which touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Runs {
    runs: [(usize, usize); MAX_RUNS],
    len: usize,
}

impl Runs {
    /// No byte has arrived.
    pub(super) const NONE: Self = Self {
        runs: [(0, 0); MAX_RUNS],
        len: 0,
    };

    #[inline]
    fn kept(&self) -> &[(usize, usize)] {
        self.runs.get(..self.len).unwrap_or_default()
    }

    /// How many bytes have arrived from the first on, with none missing between.
    #[inline]
    pub(super) fn front(&self) -> usize {
        match self.kept().first() {
            Some((0, end)) => *end,
            _ => 0,
        }
    }

    /// How many bytes have arrived.
    pub(super) fn bytes(&self) -> usize {
        self.kept().iter().map(|(start, end)| end - start).sum()
    }

    /// The bytes from `start` up to `end` arrived.
    #[inline]
    pub(super) fn add(&mut self, start: usize, end: usize) -> Added {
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
