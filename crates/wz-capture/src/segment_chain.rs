// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The JOINING STATE of a capture's application-level pieces: one transfer
//! per stream, a verdict per piece.
//!
//! The state itself is `wz-app-frame`'s ([`wz_app_frame::segment_chain`],
//! re-exported here at the path it has always had), so a node that receives
//! such pieces joins them with the same rules a capture is read by. What stays
//! here is the field walker's: the verdict of each piece kept by the row it
//! came in and its place among that row's pieces, under the frontier of a
//! `PieceLedger`, so that a row read again behind it is answered from what was
//! kept and joins nothing a second time.
//!
//! # Order, and a walk that goes on between calls
//!
//! Pieces are joined in the order they are handed in, which is the order the
//! document walks the rows: one list at a time, in capture order within it.
//! The sender is per list, so one stream never spans two lists.

pub use wz_app_frame::segment_chain::*;

#[cfg(feature = "dissect")]
use alloc::collections::{BTreeMap, BTreeSet};
#[cfg(feature = "dissect")]
use alloc::vec::Vec;

#[cfg(feature = "dissect")]
use crate::list_moves::ListMoves;
#[cfg(feature = "dissect")]
use crate::transfer_ledger::Begun;

/// What is kept of one piece: the ledger's verdict, and where the transfer it
/// joined began (`None` for a piece that joined none).
#[cfg(feature = "dissect")]
pub(crate) type PieceJudged = (Verdict, Option<Begun>);

/// The joining state of the field walker: a [`SegmentLedger`], and the verdicts
/// kept by row. It reads as the ledger it holds (`Deref`), so a walker joins a
/// piece through it as through the ledger.
#[cfg(feature = "dissect")]
#[derive(Debug, Clone, Default)]
pub struct JudgedSegments {
    ledger: SegmentLedger,
    /// What was made of each piece joined, by its list, its row's
    /// produced-index and its place among the pieces of that row.
    judged: BTreeMap<(usize, u64, u32), PieceJudged>,
    /// Where each transfer the ledger keeps began, by the part that began it
    /// ([`Taken::begun`]). Kept beside the ledger, which says which part it was
    /// and knows nothing of rows; one it no longer keeps leaves in time.
    begun: BTreeMap<u64, Begun>,
    /// What each `ResponseFinal` closed, kept by the same key as a piece's
    /// verdict: a final read again behind the frontier is answered from here
    /// and ends nothing a second time.
    closed: BTreeMap<(usize, u64, u32), Vec<Ended>>,
}

#[cfg(feature = "dissect")]
impl core::ops::Deref for JudgedSegments {
    type Target = SegmentLedger;

    fn deref(&self) -> &SegmentLedger {
        &self.ledger
    }
}

#[cfg(feature = "dissect")]
impl core::ops::DerefMut for JudgedSegments {
    fn deref_mut(&mut self) -> &mut SegmentLedger {
        &mut self.ledger
    }
}

#[cfg(feature = "dissect")]
impl JudgedSegments {
    /// A ledger that has joined nothing and kept nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Name every list something is kept of by where `moves` says it stands now.
    fn relist(&mut self, moves: &ListMoves) {
        let Self {
            ledger,
            judged,
            begun: _,
            closed,
        } = self;
        ledger.renumber_lists(|list| moves.list(list));
        *judged = core::mem::take(judged)
            .into_iter()
            .map(|((list, produced, ordinal), piece)| {
                ((moves.list(list), produced, ordinal), piece)
            })
            .collect();
        *closed = core::mem::take(closed)
            .into_iter()
            .map(|((list, produced, ordinal), ended)| {
                ((moves.list(list), produced, ordinal), ended)
            })
            .collect();
    }

    /// What was kept for the piece at `ordinal` of the row `produced` of
    /// `list`.
    pub(crate) fn recall(&self, list: usize, produced: u64, ordinal: u32) -> Option<PieceJudged> {
        self.judged.get(&(list, produced, ordinal)).cloned()
    }

    /// Keep `judged` for the piece at `ordinal` of the row `produced` of
    /// `list`.
    pub(crate) fn remember(
        &mut self,
        list: usize,
        produced: u64,
        ordinal: u32,
        judged: &PieceJudged,
    ) {
        self.judged
            .insert((list, produced, ordinal), judged.clone());
    }

    /// Where the transfer the piece just joined is of began: `here` when that
    /// piece began it, and what was kept when an earlier one did. `None` for a
    /// piece that joined no transfer.
    pub(crate) fn began(&mut self, taken: &Taken, here: impl FnOnce() -> Begun) -> Option<Begun> {
        let part = taken.begun?;
        if let Some(begun) = self.begun.get(&part) {
            return Some(*begun);
        }
        // A stream keeps one transfer, so what is kept past a multiple of the
        // streams is of transfers no piece can join any more.
        if self.begun.len() > 2 * self.ledger.streams() + 64 {
            let kept: BTreeSet<u64> = self.ledger.begun().collect();
            self.begun.retain(|part, _| kept.contains(part));
        }
        let begun = here();
        self.begun.insert(part, begun);
        Some(begun)
    }

    /// Let go of what was kept for the rows of `list` older than `first_held`,
    /// joined messages included.
    pub(crate) fn forget_before(&mut self, list: usize, first_held: u64) {
        let gone: Vec<(usize, u64, u32)> = self
            .judged
            .range((list, 0, 0)..(list, first_held, 0))
            .map(|(key, _)| *key)
            .collect();
        for key in gone {
            let _ = self.judged.remove(&key);
        }
        let gone: Vec<(usize, u64, u32)> = self
            .closed
            .range((list, 0, 0)..(list, first_held, 0))
            .map(|(key, _)| *key)
            .collect();
        for key in gone {
            let _ = self.closed.remove(&key);
        }
    }

    /// What was kept for the final at `ordinal` of the row `produced` of
    /// `list`.
    pub(crate) fn recall_close(
        &self,
        list: usize,
        produced: u64,
        ordinal: u32,
    ) -> Option<Vec<Ended>> {
        self.closed.get(&(list, produced, ordinal)).cloned()
    }

    /// Keep what the final at `ordinal` of the row `produced` of `list` ended.
    pub(crate) fn remember_close(
        &mut self,
        list: usize,
        produced: u64,
        ordinal: u32,
        ended: &[Ended],
    ) {
        self.closed
            .insert((list, produced, ordinal), ended.to_vec());
    }
}

/// Whether the ranges of a message still missing say its front is.
pub(crate) fn front_is_missing(missing: &[(u64, u64)]) -> bool {
    missing.first().is_some_and(|(from, _)| *from == 0)
}

/// The pieces the field walker joins, and how far it has joined each list.
///
/// A piece's verdict is a fact about the pieces of its stream before it, so a
/// walk that reads a row again behind the frontier answers from what was kept
/// and joins nothing a second time, and a walk that goes on from where the last
/// one stopped joins against the streams it left. The end-to-end counters are
/// not here: the payload plane judges them (`crate::e2e_plane`) and the walker
/// reads what it judged.
#[cfg(feature = "dissect")]
#[derive(Debug, Default, Clone)]
pub struct PieceLedger {
    segments: JudgedSegments,
    /// The produced-index of the first row not walked, of each list walked in
    /// the order a walk over the whole capture walks it.
    frontiers: BTreeMap<usize, u64>,
    /// The largest capture-order key among the rows a piece of which was joined,
    /// by the list and the direction it travelled, which no stream of pieces
    /// crosses.
    joined: BTreeMap<(usize, Option<bool>), (usize, u64)>,
    /// The lists that had a row whose pieces no walk read: one a ceiling took
    /// before a walk came to it, or one whose bytes were not to be had. A
    /// transfer met first by a later piece of it may have begun there.
    unread: BTreeSet<usize>,
}

#[cfg(feature = "dissect")]
impl PieceLedger {
    /// A ledger that has joined nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Name every list something is kept of by where `moves` says it stands now.
    pub(crate) fn relist(&mut self, moves: &ListMoves) {
        let Self {
            segments,
            frontiers,
            joined,
            unread,
        } = self;
        segments.relist(moves);
        *frontiers = core::mem::take(frontiers)
            .into_iter()
            .map(|(list, frontier)| (moves.list(list), frontier))
            .collect();
        *joined = core::mem::take(joined)
            .into_iter()
            .map(|((list, from_low), key)| ((moves.list(list), from_low), key))
            .collect();
        *unread = unread.iter().map(|list| moves.list(*list)).collect();
    }

    /// How far the list at `list` has been walked in order: the produced-index
    /// of the first row not walked.
    pub(crate) fn frontier(&self, list: usize) -> u64 {
        self.frontiers.get(&list).copied().unwrap_or_default()
    }

    /// The list at `list` has been walked in order up to the row `produced`; a
    /// row behind the frontier held moves nothing.
    pub(crate) fn walked_up_to(&mut self, list: usize, produced: u64) {
        let held = self.frontiers.entry(list).or_default();
        *held = produced.max(*held);
    }

    /// A piece the row at `key` of capture order carried was joined, or closed
    /// what was joined before it.
    pub(crate) fn joined_at(&mut self, list: usize, from_low: Option<bool>, key: (usize, u64)) {
        let held = self.joined.entry((list, from_low)).or_default();
        *held = key.max(*held);
    }

    /// Whether a piece of the row at `key`, travelling `list` in the direction
    /// `from_low` says, is joined after every piece it can be of one stream with.
    pub(crate) fn joins_next(
        &self,
        list: usize,
        from_low: Option<bool>,
        key: (usize, u64),
    ) -> bool {
        self.joined
            .get(&(list, from_low))
            .is_none_or(|joined| *joined < key)
    }

    /// Let go of what was kept of the rows of `list` older than `first_held`,
    /// the produced-index of the oldest row it holds. Rows it let go of that
    /// were not walked are rows nobody read.
    pub(crate) fn forget_before(&mut self, list: usize, first_held: u64) {
        if first_held > self.frontier(list) {
            self.unread.insert(list);
        }
        self.segments.forget_before(list, first_held);
    }

    /// The pieces of the row `produced` of `list` could not be read. A row
    /// behind the frontier was read when it was walked.
    pub(crate) fn row_unread(&mut self, list: usize, produced: u64) {
        if produced >= self.frontier(list) {
            self.unread.insert(list);
        }
    }

    /// Whether every row `list` ever held was read.
    pub(crate) fn read_whole(&self, list: usize) -> bool {
        !self.unread.contains(&list)
    }

    /// The joining state.
    pub(crate) fn segments(&self) -> &JudgedSegments {
        &self.segments
    }

    /// The joining state, to join one piece.
    pub(crate) fn segments_mut(&mut self) -> &mut JudgedSegments {
        &mut self.segments
    }
}
