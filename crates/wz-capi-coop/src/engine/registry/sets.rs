// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What builds the set of tables each face's record holds ([`FaceSet`]) where that record lies,
//! as the face is made, in the two forms whose tables the session makes at run time. A set goes
//! with its face's record; a face that takes the place after it is built a set of its own there.
//!
//! - Lent from the session's arena (`wz_lent`): the open reserves one span of rows for each place
//!   a face that has a peer may take, written by nothing until a face takes the place, so on a host
//!   the pages of the places no face took stay unresident. A face's set is lent its rows from its
//!   place's span, and keeps what its peer writes by its own choice in the session's pools; the
//!   span is the place's, so a set lent it after the place's last face went overwrites only what
//!   that face's set held, which went with it.
//! - On use (`wz_on_use`): each table of a set counted from the rows the open counted for a face,
//!   taking its memory at its first row, every key counted against the session's key budget.
//!
//! The dial role's face of a session that dials nothing never has a peer: its set holds no rows
//! and takes nothing of the pools, and the spans are the other places'.

use core::mem::MaybeUninit;
#[cfg(wz_lent)]
use core::ptr::NonNull;

#[cfg(wz_on_use)]
use super::Gets;
use super::{FaceSet, FaceTables};
use crate::arena::FacePeers;
#[cfg(wz_lent)]
use wz_session_core::bounded::{Arena, LendRefused};
#[cfg(wz_lent)]
use wz_session_core::key_arena::{KeySpace, LentKeys};
use wz_session_core::limits::SessionLimits;
#[cfg(wz_on_use)]
use wz_session_core::on_use::BudgetKeys;
#[cfg(wz_lent)]
use wz_session_core::peer_tables::PeerPools;
use wz_session_core::peer_tables::PeerRows;
use wz_session_core::slot_observer::RequesterRows;

/// What builds the set of each face of the session as its record is made: see the module
/// documentation.
pub(in crate::engine) struct SetSource {
    /// The first span of the places' rows, one span of [`Self::span`] bytes for each place a
    /// face with a peer may take, in place order.
    #[cfg(wz_lent)]
    spans: NonNull<u8>,
    /// The bytes of one place's span: a set's description's lines and its peer's row to compose
    /// keys in, on the arena's alignment.
    #[cfg(wz_lent)]
    span: usize,
    /// The session's key arena, which a set's tables keep their keys in.
    #[cfg(wz_lent)]
    keys: KeySpace,
    /// The session's key budget, which a set's tables count their keys against.
    #[cfg(wz_on_use)]
    keys: BudgetKeys,
    /// The session's pools of what its peers write by their own choice, which every set with a
    /// peer keeps its rows in.
    #[cfg(wz_lent)]
    pools: PeerPools,
    /// The rows of each set's gets.
    gets: RequesterRows,
    /// The rows of each set's peer tables.
    peer: PeerRows,
    /// The session limits a set's tables are held to.
    limits: SessionLimits,
    /// Whether the dial role's face has a peer: `false` for a session that dials nothing.
    dial: bool,
    /// How many places the session's faces take: one for each set the plan counts.
    places: usize,
}

impl SetSource {
    /// What builds the sets of the faces `peers` counts, one for each of its sets' places, the
    /// first the dial role's: the span of every place a face with a peer may take lent from `arena`
    /// whole now and written by none of this, each set's keys kept in `keys` and what its peer
    /// writes in `pools`, its gets of `gets` rows and its peer's tables of `peers`' rows, held to
    /// `limits`. Refused when the arena has not the spans, which one reserved by the plan that
    /// counts the sets always has.
    #[cfg(wz_lent)]
    pub(super) fn reserved(
        arena: &mut Arena,
        keys: KeySpace,
        pools: PeerPools,
        gets: RequesterRows,
        peers: &FacePeers,
        limits: SessionLimits,
    ) -> Result<Self, LendRefused> {
        let span = FaceTables::arena_bytes(gets, peers.rows).and_then(Arena::span);
        let places = peers.sets();
        let peered = places.saturating_sub(usize::from(!peers.dial));
        let spans = arena.lend_span(span.and_then(|span| span.checked_mul(peered)))?;
        Ok(Self {
            spans,
            span: span.unwrap_or(0),
            keys,
            pools,
            gets,
            peer: peers.rows,
            limits,
            dial: peers.dial,
            places,
        })
    }

    /// What builds the sets of the faces `peers` counts, one for each of its sets' places, the
    /// first the dial role's: each table of a set counted from `gets` rows of its gets and `peers`'
    /// rows of its peer's tables and taking its memory at its first row, every key counted against
    /// `keys`, held to `limits`. Takes nothing.
    #[cfg(wz_on_use)]
    pub(super) fn counted(
        keys: BudgetKeys,
        gets: RequesterRows,
        peers: &FacePeers,
        limits: SessionLimits,
    ) -> Self {
        Self {
            keys,
            gets,
            peer: peers.rows,
            limits,
            dial: peers.dial,
            places: peers.sets(),
        }
    }

    /// How many places the session's faces take.
    pub(super) fn places(&self) -> usize {
        self.places
    }

    /// Where the span of place `at` starts: none for a place whose face has no peer.
    #[cfg(all(test, wz_lent))]
    pub(super) fn span_start(&self, at: usize) -> Option<usize> {
        let index = at.checked_sub(usize::from(!self.dial))?;
        Some(self.spans.as_ptr() as usize + index * self.span)
    }

    /// The session's pools of what its peers write by their own choice.
    #[cfg(all(test, wz_lent))]
    pub(super) fn pools(&self) -> &PeerPools {
        &self.pools
    }

    /// Whether the face at place `at` has a peer: every face but the dial role's of a session that
    /// dials nothing.
    fn peered(&self, at: usize) -> bool {
        at != 0 || self.dial
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set of the face
    /// that takes place `at`: tables held to the session's limits, their keys in the session's
    /// key arena, lent their rows from the place's span and keeping what the face's peer writes in
    /// the session's pools; a set of no rows for a face with no peer. Never moved after: the set
    /// lies where its face's record does.
    #[cfg(wz_lent)]
    #[inline(never)]
    pub(super) fn build(&mut self, at: usize, place: &mut MaybeUninit<FaceSet>) {
        let set = place.as_mut_ptr().cast::<MaybeUninit<FaceTables>>();
        // SAFETY: a `FaceSet` is its set (`repr(transparent)` over `ManuallyDrop`, itself
        // transparent), so `set` is the place of a whole set, reached by nothing else; it is written
        // zero and then made a whole set by `rowless_over_zero`, whose peer's tables are those
        // bytes (`ZeroEmpty`), and neither unwinds.
        let set = unsafe {
            core::ptr::write_bytes(set, 0, 1);
            FaceTables::rowless_over_zero(&mut *set, &self.limits)
        };
        set.peer.keep_keys_in(LentKeys::from(self.keys));
        if !self.peered(at) {
            return;
        }
        // The spans are the places' of faces with a peer: the dial role's place is the first of
        // them unless its face has none.
        let index = at.saturating_sub(usize::from(!self.dial));
        set.peer.keep_rows_in(&mut self.pools);
        // SAFETY: the span of place `at` was lent to these spans at the open, one of `span` bytes
        // for each place a face with a peer takes, each starting on the arena's alignment (`span`
        // is a multiple of it, the first span's start the arena's); the session's arena outlives
        // every set, and the face that held the place before went with its set, so nothing else
        // reaches the span's bytes.
        let mut arena = unsafe {
            Arena::over(
                NonNull::new_unchecked(self.spans.as_ptr().add(index.saturating_mul(self.span))),
                self.span,
            )
        };
        let lent = set.lend(&mut arena, self.keys, self.gets, self.peer);
        debug_assert!(lent.is_ok(), "a place's span holds its set's rows");
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set of the face
    /// that takes place `at`: tables counted and taking their memory at their first row, held to
    /// the session's limits, every key counted against the session's key budget; tables counted to
    /// no row for a face with no peer.
    #[cfg(wz_on_use)]
    #[inline(never)]
    pub(super) fn build(&mut self, at: usize, place: &mut MaybeUninit<FaceSet>) {
        // SAFETY: a `FaceSet` is its set (`repr(transparent)` over `ManuallyDrop`, itself
        // transparent), so this is the place of a whole set, reached by nothing else.
        let set = unsafe { &mut *place.as_mut_ptr().cast::<MaybeUninit<FaceTables>>() };
        let set = FaceTables::rowless_in(set, &self.limits);
        let (gets, peer) = if self.peered(at) {
            (self.gets, self.peer)
        } else {
            (RequesterRows::default(), PeerRows::default())
        };
        set.count_rows(self.keys, gets, peer, &self.limits);
    }
}

#[cfg(wz_on_use)]
impl FaceTables {
    /// Count a set of no rows where it lies: its gets of `gets` rows and its peer's tables of
    /// `peer`, each taking its memory at its first row, every key counted against `keys`, the
    /// session's key budget, and held to `limits`.
    fn count_rows(
        &mut self,
        keys: BudgetKeys,
        gets: RequesterRows,
        peer: PeerRows,
        limits: &SessionLimits,
    ) {
        self.gets = Gets::counted(keys, gets, limits);
        self.peer.count_rows(keys, peer, limits);
    }
}
