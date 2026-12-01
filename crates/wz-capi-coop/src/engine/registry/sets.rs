// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What builds the set columns of the row each face's record holds ([`RowHold`]) where that record
//! lies, as the face is made, in each of the three forms of the session's tables. A set goes with
//! its face's record; a face that takes the place after it is built a set of its own there.
//!
//! - In the session's region (neither `wz_face_spans` nor `wz_on_use`): the region keeps each place's
//!   row and the rows of its tables; a face's set is written over the row's zero bytes and its
//!   tables placed over the place's rows by the region's walk of that row's description alone, so
//!   the open places no set and a set's tables are placed as its face is made.
//! - Lent from the session's arena (`wz_face_spans`): the open reserves one span of rows for each place
//!   a face that has a peer may take, written by nothing until a face takes the place, so on a host
//!   the pages of the places no face took stay unresident. A face's set is lent its rows from its
//!   place's span, and keeps what its peer writes by its own choice in the session's pools, which
//!   its key arena's directory names; the span is the place's, so a set lent it after the place's
//!   last face went overwrites only what that face's set held, which went with it.
//! - On use (`wz_on_use`): each table of a set counted from the rows the open counted for a face,
//!   taking its memory at its first row, every key counted against the session's key budget.
//!
//! The dial role's face of a session that dials nothing never has a peer: its set holds no rows
//! and takes nothing of the pools, and the spans are the other places'.

use core::mem::MaybeUninit;
#[cfg(not(wz_on_use))]
use core::ptr::NonNull;

#[cfg(not(any(wz_face_spans, wz_on_use)))]
use super::described::{row_places, FaceRowRows};
use super::{FaceRow, RowHold};
#[cfg(any(wz_face_spans, wz_on_use))]
use crate::arena::FacePeers;
#[cfg(wz_face_spans)]
use wz_session_core::bounded::{Arena, LendRefused};
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::KeySpace;
#[cfg(wz_face_spans)]
use wz_session_core::key_arena::LentKeys;
use wz_session_core::limits::SessionLimits;
#[cfg(wz_on_use)]
use wz_session_core::on_use::BudgetKeys;
#[cfg(any(wz_face_spans, wz_on_use))]
use wz_session_core::peer_tables::PeerRows;

/// What builds the set of each face of the session as its record is made: see the module
/// documentation.
pub(in crate::engine) struct SetSource {
    /// The first span of the places' rows, one span of [`Self::span`] bytes for each place a
    /// face with a peer may take, in place order.
    #[cfg(wz_face_spans)]
    spans: NonNull<u8>,
    /// The bytes of one place's span: a set's description's lines and its peer's row to compose
    /// keys in, on the arena's alignment.
    #[cfg(wz_face_spans)]
    span: usize,
    /// The rows the region keeps for its places' sets, one `FaceRowRows` for each place, in
    /// place order.
    #[cfg(not(any(wz_face_spans, wz_on_use)))]
    rows: NonNull<FaceRowRows>,
    /// The session's key arena, which a set's tables keep their keys in.
    #[cfg(not(wz_on_use))]
    keys: KeySpace,
    /// The session's key budget, which a set's tables count their keys against.
    #[cfg(wz_on_use)]
    keys: BudgetKeys,
    /// The rows of each set's peer tables.
    #[cfg(any(wz_face_spans, wz_on_use))]
    peer: PeerRows,
    /// The session limits a set's tables are held to.
    limits: SessionLimits,
    /// Whether the dial role's face has a peer: `false` for a session that dials nothing.
    #[cfg(any(wz_face_spans, wz_on_use))]
    dial: bool,
    /// How many places the session's faces take: one for each set the plan counts. Read by the
    /// tests that build a face table of their own; the session's table counts its own places.
    #[cfg(all(test, any(wz_face_spans, wz_on_use)))]
    places: usize,
}

impl SetSource {
    /// What builds the sets of the faces `peers` counts, one for each of its sets' places, the
    /// first the dial role's: the span of every place a face with a peer may take lent from `arena`
    /// whole now and written by none of this, each set's keys kept in `keys`, whose directory names
    /// the session's pools what its peer writes lies in, its peer's tables of `peers`' rows, held
    /// to `limits`. Refused when the arena has not the spans, which one reserved by the plan that
    /// counts the sets always has.
    #[cfg(wz_face_spans)]
    pub(super) fn reserved(
        arena: &mut Arena,
        keys: KeySpace,
        peers: &FacePeers,
        limits: SessionLimits,
    ) -> Result<Self, LendRefused> {
        let span = super::set_peer_bytes(peers.rows).and_then(Arena::span);
        let places = peers.sets();
        let peered = places.saturating_sub(usize::from(!peers.dial));
        let spans = arena.lend_span(span.and_then(|span| span.checked_mul(peered)))?;
        Ok(Self {
            spans,
            span: span.unwrap_or(0),
            keys,
            peer: peers.rows,
            limits,
            dial: peers.dial,
            #[cfg(all(test, wz_face_spans))]
            places,
        })
    }

    /// What builds the sets of the faces `peers` counts, one for each of its sets' places, the
    /// first the dial role's: each table of a set counted from `peers`' rows of its peer's tables
    /// and taking its memory at its first row, every key counted against `keys`, held to
    /// `limits`. Takes nothing.
    #[cfg(wz_on_use)]
    pub(super) fn counted(keys: BudgetKeys, peers: &FacePeers, limits: SessionLimits) -> Self {
        Self {
            keys,
            peer: peers.rows,
            limits,
            dial: peers.dial,
            #[cfg(test)]
            places: peers.sets(),
        }
    }

    /// What builds the sets of the region's places, the rows of each set's tables the
    /// `FaceRowRows` of its place at `rows`, one for each place in place order: each set's keys
    /// kept in `keys`, held to `limits`. Takes nothing: the region keeps the rows.
    ///
    /// # Safety
    /// `rows` points at the `FACE_SETS` `FaceRowRows` of the session's region, which nothing but
    /// the sets this builds reaches and which outlive every set; `keys` is the region's key
    /// arena's space.
    #[cfg(not(any(wz_face_spans, wz_on_use)))]
    pub(super) unsafe fn region(
        rows: NonNull<FaceRowRows>,
        keys: KeySpace,
        limits: SessionLimits,
    ) -> Self {
        Self { rows, keys, limits }
    }

    /// How many places the session's faces take.
    #[cfg(all(test, any(wz_face_spans, wz_on_use)))]
    pub(super) fn places(&self) -> usize {
        self.places
    }

    /// Where the span of place `at` starts: none for a place whose face has no peer.
    #[cfg(all(test, wz_face_spans))]
    pub(super) fn span_start(&self, at: usize) -> Option<usize> {
        let index = at.checked_sub(usize::from(!self.dial))?;
        Some(self.spans.as_ptr() as usize + index * self.span)
    }

    /// What each pool of the session's peers' rows holds now, read through its key arena: read by
    /// the tests of faces beside the dial role's.
    #[cfg(all(test, wz_face_spans, any(feature = "listen", feature = "group")))]
    pub(super) fn pool_counts(&self) -> Option<wz_session_core::peer_tables::PeerPoolCounts> {
        wz_session_core::peer_tables::peer_pool_counts(self.keys)
    }

    /// Whether the face at place `at` has a peer: every face but the dial role's of a session that
    /// dials nothing.
    #[cfg(any(wz_face_spans, wz_on_use))]
    fn peered(&self, at: usize) -> bool {
        at != 0 || self.dial
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set columns of
    /// the row of the face that takes place `at`: tables held to the session's limits, their keys
    /// in the session's key arena, whose directory names the session's pools what the face's peer
    /// writes lies in, lent their rows from the place's span; a set of no rows for a face with no
    /// peer. Never moved after: the row lies where its face's record does, which writes the face's
    /// number and life into it.
    #[cfg(wz_face_spans)]
    #[inline(never)]
    pub(super) fn build(&mut self, at: usize, place: &mut MaybeUninit<RowHold>) {
        // SAFETY: a `RowHold` of this form is its row, so this is the place of a row, reached by
        // nothing else. Its peer's tables are written zero and its other set columns by
        // `write_set_over_zero`, whose peer's tables are those bytes (`ZeroEmpty`); the row's
        // number and life are the record's to write, so only the peer's tables are referenced.
        let row = unsafe {
            let row = RowHold::row_at(place.as_mut_ptr());
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*row).peer), 0, 1);
            FaceRow::write_set_over_zero(row, &self.limits);
            FaceRow::peer_at(row).keep_keys_in(LentKeys::from(self.keys));
            row
        };
        if !self.peered(at) {
            return;
        }
        // The spans are the places' of faces with a peer: the dial role's place is the first of
        // them unless its face has none.
        let index = at.saturating_sub(usize::from(!self.dial));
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
        // SAFETY: the row's peer's tables were written above and hold no row, reached by this
        // alone; `ROW_LINES` is the row's description from its start, and the key arena is the
        // session's, which outlives every row.
        let lent = unsafe {
            FaceRow::lend_set_at(
                NonNull::new_unchecked(row),
                &super::described::ROW_LINES,
                &mut arena,
                self.keys,
                self.peer,
            )
        };
        debug_assert!(lent.is_ok(), "a place's span holds its set's rows");
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set columns of
    /// the row of the face that takes place `at`: tables counted and taking their memory at their
    /// first row, held to the session's limits, every key counted against the session's key
    /// budget; tables counted to no row for a face with no peer. The record that holds the row
    /// writes the face's number and life into it.
    #[cfg(wz_on_use)]
    #[inline(never)]
    pub(super) fn build(&mut self, at: usize, place: &mut MaybeUninit<RowHold>) {
        let peer = if self.peered(at) {
            self.peer
        } else {
            PeerRows::default()
        };
        // SAFETY: a `RowHold` of this form is its row, so this is the place of a row, reached by
        // nothing else, whose set columns `count_set_at` writes whole.
        unsafe {
            FaceRow::count_set_at(
                RowHold::row_at(place.as_mut_ptr()),
                self.keys,
                peer,
                &self.limits,
            );
        }
    }

    /// Build in `place`, which is overwritten without dropping what it held, the set columns of
    /// the row of the face that takes place `at` of the region: its peer's tables written over
    /// zero bytes and held to the session's limits, then placed over the rows the region keeps for
    /// the place and joined to the region's key arena by the walk of the row's description alone.
    /// The record that holds the row writes the face's number and life into it.
    #[cfg(not(any(wz_face_spans, wz_on_use)))]
    #[inline(never)]
    pub(super) fn build(&mut self, at: usize, place: &mut MaybeUninit<RowHold>) {
        // SAFETY: a `RowHold` is its row, so this is the place of a row of the region, reached by
        // nothing else. Its peer's tables are written zero and its other set columns by
        // `write_set_over_zero`, whose peer's tables are those bytes (`ZeroEmpty`); the row's
        // number and life are the record's to write, so only the peer's tables are referenced.
        let row = unsafe {
            let row = RowHold::row_at(place.as_mut_ptr());
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*row).peer), 0, 1);
            FaceRow::write_set_over_zero(row, &self.limits);
            row
        };
        // The place's rows lie after every place of the region (`RegistryRows`), so their offset
        // from the row is positive. Counted in bytes: a build that keeps no row for a set has
        // rows of no size.
        let rows = (self.rows.as_ptr() as usize)
            .wrapping_add(at.wrapping_mul(core::mem::size_of::<FaceRowRows>()));
        let lines = row_places(0, rows.wrapping_sub(row as usize));
        // SAFETY: the lines are the row's description from its start over the place's rows, which
        // only this set's tables reach (`Self::region`); the tables hold no value and the key
        // handles no key, as written above; the key arena is the region's, which outlives the row.
        unsafe {
            wz_session_core::key_arena::place_region(
                NonNull::new_unchecked(row).cast::<u8>(),
                self.keys,
                &lines,
            )
        };
    }
}
