// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The holes a [`SnVerdict::Gap`](super::SnVerdict::Gap) leaves in one direction's
//! SN rings, kept so a frame that arrives late into one is told apart from a stale
//! one ([`SnVerdict::Reordered`](super::SnVerdict::Reordered)).
//!
//! A hole is the run of SNs a gap skipped. A late frame that fills an SN in the
//! middle of a run splits it, so a hole is held as one or more runs, each kept as
//! its first SN and its length: a run of 2^62 SNs costs what a run of one does,
//! and an SN filled once is no longer in any run, so a second copy of it is not
//! a second fill.
//!
//! The runs live in a fixed array, ordered from the oldest hole to the newest
//! and, within a hole, from its oldest SN to its newest. That order is what the
//! bound drops by: when the array is full the first run (the oldest SNs of the
//! oldest hole) leaves tracking, and its SNs are counted in
//! [`SnAccounting::untracked`]. A run also leaves when its conduit's last frame
//! moves more than the ring's backward window past it: the observer reads an SN
//! there as ahead of the conduit, as a participant does ([`crate::sn::wire::precedes`]),
//! so no frame could be judged to fill it, and its SNs are counted in
//! [`SnAccounting::unfilled`].

use super::SnAccounting;

/// Runs one direction keeps, over all its conduits.
pub(super) const SN_HOLE_RUNS: usize = 8;

/// A run of SNs one hole still lacks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Run {
    /// The hole's identity: the `hole` of the gap that opened it.
    hole: u64,
    /// The run's first SN, reduced to the ring.
    first: u64,
    /// SNs in the run, at least one.
    len: u64,
    /// The conduit's index within the direction (`super::sn_conduit`).
    conduit: usize,
}

/// What a late frame filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Fill {
    /// The hole the frame's SN was in.
    pub(super) hole: u64,
    /// SNs of that hole still tracked once the frame filled its own.
    pub(super) remaining: u64,
}

/// One direction's open holes. See the module note.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SnHoles {
    runs: [Run; SN_HOLE_RUNS],
    /// How many of [`Self::runs`] are held, from the front.
    used: usize,
    /// The ring mask the runs were opened under. A run is a range of a ring, so a
    /// ring of another width leaves it meaningless.
    mask: Option<u64>,
}

impl SnHoles {
    /// The runs held.
    fn held(&self) -> &[Run] {
        self.runs.get(..self.used).unwrap_or(&[])
    }

    /// Judge the next frames under `mask`: runs opened under another ring are
    /// retired first.
    pub(super) fn ring(&mut self, mask: u64, acc: &mut SnAccounting) {
        if self.mask != Some(mask) {
            self.retire(acc);
            self.mask = Some(mask);
        }
    }

    /// Every run leaves tracking unfilled: the sender's SNs started again, or
    /// the ring they were numbered on is gone.
    pub(super) fn retire(&mut self, acc: &mut SnAccounting) {
        for run in self.held() {
            acc.pending = acc.pending.saturating_sub(run.len);
            acc.unfilled = acc.unfilled.saturating_add(run.len);
        }
        self.used = 0;
    }

    /// A gap on `conduit` skipped `len` SNs from `first`: hole `hole` opens.
    pub(super) fn open(
        &mut self,
        conduit: usize,
        hole: u64,
        first: u64,
        len: u64,
        acc: &mut SnAccounting,
    ) {
        if len == 0 {
            return;
        }
        if self.used >= SN_HOLE_RUNS {
            self.drop_oldest(acc);
        }
        let at = self.used;
        self.insert(
            at,
            Run {
                hole,
                first,
                len,
                conduit,
            },
        );
        acc.pending = acc.pending.saturating_add(len);
    }

    /// `conduit`'s last frame is now `last` on the ring of `mask`: the SNs of
    /// its runs that fell out of the backward window leave tracking unfilled.
    ///
    /// Run after every frame that moves the conduit forward. A step moves it at
    /// most half the ring, and every SN held was inside the backward window
    /// before it, so each distance below is at most the mask and reads true.
    pub(super) fn age(&mut self, conduit: usize, last: u64, mask: u64, acc: &mut SnAccounting) {
        let window = mask.wrapping_sub(crate::sn::wire::half(mask));
        let mut i = 0;
        while i < self.used {
            let Some(run) = self.runs.get_mut(i) else {
                break;
            };
            if run.conduit != conduit {
                i = i.saturating_add(1);
                continue;
            }
            let last_sn = run.first.wrapping_add(run.len.saturating_sub(1)) & mask;
            let newest_behind = last.wrapping_sub(last_sn) & mask;
            let oldest_behind = newest_behind.saturating_add(run.len.saturating_sub(1));
            if newest_behind == 0 || newest_behind > window {
                let len = run.len;
                acc.pending = acc.pending.saturating_sub(len);
                acc.unfilled = acc.unfilled.saturating_add(len);
                self.remove(i);
                continue;
            }
            if oldest_behind > window {
                let cut = oldest_behind.saturating_sub(window);
                run.first = run.first.wrapping_add(cut) & mask;
                run.len = run.len.saturating_sub(cut);
                acc.pending = acc.pending.saturating_sub(cut);
                acc.unfilled = acc.unfilled.saturating_add(cut);
            }
            i = i.saturating_add(1);
        }
    }

    /// A frame on `conduit` carried `sn`, behind the conduit's last frame on the
    /// ring of `mask`: the hole it fills, if a run holds it.
    pub(super) fn fill(
        &mut self,
        conduit: usize,
        sn: u64,
        mask: u64,
        acc: &mut SnAccounting,
    ) -> Option<Fill> {
        let sn = sn & mask;
        let (i, run) = self.held().iter().enumerate().find_map(|(i, run)| {
            (run.conduit == conduit && (sn.wrapping_sub(run.first) & mask) < run.len)
                .then_some((i, *run))
        })?;
        acc.pending = acc.pending.saturating_sub(1);
        // `offset < len`, so every count below is of SNs still in the run.
        let offset = sn.wrapping_sub(run.first) & mask;
        let after = run.len.saturating_sub(offset).saturating_sub(1);
        match (offset, after) {
            (0, 0) => self.remove(i),
            (0, _) => {
                if let Some(held) = self.runs.get_mut(i) {
                    held.first = sn.wrapping_add(1) & mask;
                    held.len = after;
                }
            }
            (_, 0) => {
                if let Some(held) = self.runs.get_mut(i) {
                    held.len = offset;
                }
            }
            _ => {
                if let Some(held) = self.runs.get_mut(i) {
                    held.len = offset;
                }
                // The newer half goes right after the older one, which keeps the
                // order the bound drops by. With no room the first run leaves
                // and everything behind it moves up one: when that run is this
                // one's older half, the newer half takes its place.
                let at = if self.used >= SN_HOLE_RUNS {
                    self.drop_oldest(acc);
                    i
                } else {
                    i.saturating_add(1)
                };
                self.insert(
                    at,
                    Run {
                        hole: run.hole,
                        first: sn.wrapping_add(1) & mask,
                        len: after,
                        conduit,
                    },
                );
            }
        }
        let remaining = self
            .held()
            .iter()
            .filter(|r| r.hole == run.hole)
            .fold(0u64, |n, r| n.saturating_add(r.len));
        Some(Fill {
            hole: run.hole,
            remaining,
        })
    }

    /// The first run leaves tracking: its SNs are no longer judged.
    fn drop_oldest(&mut self, acc: &mut SnAccounting) {
        if let Some(run) = self.held().first().copied() {
            acc.pending = acc.pending.saturating_sub(run.len);
            acc.untracked = acc.untracked.saturating_add(run.len);
            self.remove(0);
        }
    }

    fn remove(&mut self, i: usize) {
        if let Some(tail) = self.runs.get_mut(i..self.used) {
            tail.rotate_left(1);
            self.used = self.used.saturating_sub(1);
        }
    }

    fn insert(&mut self, i: usize, run: Run) {
        let end = self.used.saturating_add(1);
        if let Some(tail) = self.runs.get_mut(i..end) {
            tail.rotate_right(1);
            if let Some(slot) = tail.first_mut() {
                *slot = run;
            }
            self.used = end;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use alloc::vec::Vec;

    /// The ring of a 7-bit resolution: half is 63, and an SN up to 64 behind
    /// the last frame is still behind it.
    const MASK: u64 = 0x7F;

    fn opened(runs: &[(u64, u64, u64)]) -> (SnHoles, SnAccounting) {
        let mut holes = SnHoles::default();
        let mut acc = SnAccounting::default();
        holes.ring(MASK, &mut acc);
        for &(hole, first, len) in runs {
            holes.open(0, hole, first, len, &mut acc);
        }
        (holes, acc)
    }

    fn runs(holes: &SnHoles) -> Vec<(u64, u64, u64)> {
        holes
            .held()
            .iter()
            .map(|r| (r.hole, r.first, r.len))
            .collect()
    }

    /// A fill in the middle splits the run, the two halves stay in SN order, and
    /// an SN filled once is in no run, so a second copy of it fills nothing.
    #[test]
    fn a_fill_inside_a_run_splits_it_and_is_not_counted_twice() {
        let (mut holes, mut acc) = opened(&[(1, 10, 5)]);
        assert_eq!(acc.pending, 5);
        assert_eq!(
            holes.fill(0, 12, MASK, &mut acc),
            Some(Fill {
                hole: 1,
                remaining: 4
            })
        );
        assert_eq!(runs(&holes), vec![(1, 10, 2), (1, 13, 2)]);
        assert_eq!(holes.fill(0, 12, MASK, &mut acc), None);
        assert_eq!(acc.pending, 4);
    }

    /// The two ends of a run shrink it, and the last SN empties it.
    #[test]
    fn a_fill_at_either_end_shrinks_the_run_and_the_last_one_ends_it() {
        let (mut holes, mut acc) = opened(&[(1, 10, 2)]);
        let fill = holes.fill(0, 11, MASK, &mut acc).expect("in the run");
        assert_eq!(fill.remaining, 1);
        assert_eq!(runs(&holes), vec![(1, 10, 1)]);
        let fill = holes.fill(0, 10, MASK, &mut acc).expect("in the run");
        assert_eq!(fill.remaining, 0);
        assert!(runs(&holes).is_empty());
        assert_eq!(acc.pending, 0);
    }

    /// A run is a range of ONE conduit's ring: the same SN on another conduit
    /// fills nothing.
    #[test]
    fn another_conduits_sn_fills_nothing() {
        let (mut holes, mut acc) = opened(&[(1, 10, 3)]);
        assert_eq!(holes.fill(1, 11, MASK, &mut acc), None);
        assert_eq!(acc.pending, 3);
    }

    /// A run that crosses the ring's seam holds the SNs on both sides of it.
    #[test]
    fn a_run_across_the_seam_holds_both_sides() {
        let (mut holes, mut acc) = opened(&[(1, MASK, 2)]);
        let fill = holes.fill(0, 0, MASK, &mut acc).expect("0 follows the top");
        assert_eq!(fill.remaining, 1);
        assert_eq!(runs(&holes), vec![(1, MASK, 1)]);
        assert_eq!(holes.fill(0, 1, MASK, &mut acc), None);
    }

    /// The bound: a ninth hole drops the oldest run, its SNs are counted as
    /// untracked, and a late frame for one of them fills nothing.
    #[test]
    fn past_the_bound_the_oldest_run_leaves_tracking_and_is_counted() {
        let every: Vec<(u64, u64, u64)> = (0..=SN_HOLE_RUNS as u64)
            .map(|n| (n + 1, n * 4, 2))
            .collect();
        let (mut holes, mut acc) = opened(&every);
        assert_eq!(holes.held().len(), SN_HOLE_RUNS);
        assert_eq!(acc.untracked, 2);
        assert_eq!(acc.pending, 2 * SN_HOLE_RUNS as u64);
        assert_eq!(holes.fill(0, 0, MASK, &mut acc), None, "hole 1 is gone");
        assert_eq!(holes.held().first().map(|r| r.hole), Some(2));
    }

    /// A split with no room drops the first run; when that is the split run's
    /// own older half, the newer half takes its place and the fill still names
    /// its hole.
    #[test]
    fn a_split_with_no_room_drops_the_oldest_half() {
        let mut every = vec![(1, 0, 5)];
        every.extend((1..SN_HOLE_RUNS as u64).map(|n| (n + 1, 10 + n * 4, 1)));
        let (mut holes, mut acc) = opened(&every);
        assert_eq!(acc.untracked, 0);
        let fill = holes.fill(0, 2, MASK, &mut acc).expect("in hole 1");
        assert_eq!(
            fill,
            Fill {
                hole: 1,
                remaining: 2
            }
        );
        assert_eq!(acc.untracked, 2, "SNs 0 and 1 left tracking");
        assert_eq!(runs(&holes).first(), Some(&(1, 3, 2)));
        assert_eq!(holes.held().len(), SN_HOLE_RUNS);
    }

    /// A split with no room behind another hole drops that hole's run and
    /// keeps both halves of this one, in order.
    #[test]
    fn a_split_with_no_room_keeps_the_order_the_bound_drops_by() {
        let mut every: Vec<(u64, u64, u64)> = (0..SN_HOLE_RUNS as u64 - 1)
            .map(|n| (n + 1, n * 2, 1))
            .collect();
        every.push((SN_HOLE_RUNS as u64, 40, 5));
        let (mut holes, mut acc) = opened(&every);
        holes.fill(0, 42, MASK, &mut acc).expect("in the last hole");
        assert_eq!(acc.untracked, 1, "hole 1's one SN left");
        let tail: Vec<_> = runs(&holes).into_iter().rev().take(2).collect();
        assert_eq!(tail, vec![(8, 43, 2), (8, 40, 2)]);
    }

    /// The backward window: once the conduit's last frame is more than 64
    /// behind an SN of a run on this ring, that SN would read as ahead, so it
    /// leaves tracking unfilled, oldest first.
    #[test]
    fn a_run_the_window_has_passed_leaves_unfilled_oldest_first() {
        let (mut holes, mut acc) = opened(&[(1, 1, 3)]);
        // SN 1 is 65 behind 66, SNs 2 and 3 are 64 and 63 behind it.
        holes.age(0, 66, MASK, &mut acc);
        assert_eq!(runs(&holes), vec![(1, 2, 2)]);
        assert_eq!((acc.unfilled, acc.pending), (1, 2));
        holes.age(0, 70, MASK, &mut acc);
        assert!(runs(&holes).is_empty());
        assert_eq!((acc.unfilled, acc.pending), (3, 0));
    }

    /// Aging one conduit leaves another's runs alone.
    #[test]
    fn aging_one_conduit_leaves_another_alone() {
        let (mut holes, mut acc) = opened(&[(1, 1, 3)]);
        holes.age(1, 100, MASK, &mut acc);
        assert_eq!(runs(&holes), vec![(1, 1, 3)]);
        assert_eq!(acc.unfilled, 0);
    }

    /// A ring of another width, or a sender that starts again, retires every
    /// run unfilled.
    #[test]
    fn a_new_ring_retires_every_run_unfilled() {
        let (mut holes, mut acc) = opened(&[(1, 1, 3), (2, 9, 1)]);
        holes.ring(MASK, &mut acc);
        assert_eq!(holes.held().len(), 2, "the same ring keeps them");
        holes.ring(0x3FFF, &mut acc);
        assert!(holes.held().is_empty());
        assert_eq!((acc.unfilled, acc.pending), (4, 0));
    }
}
