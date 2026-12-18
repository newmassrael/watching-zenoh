// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What builds the set columns of the row each face's record holds ([`RowHold`]) where that record
//! lies, as the face is made, in each of the three forms of the session's tables. A set goes with
//! its face's record; a face that takes the place after it is built a set of its own there.
//!
//! - In the session's region (neither `wz_face_spans` nor `wz_on_use`): the region keeps each place's
//!   row; a face's set is written over the row's zero bytes and handed the region's key arena, so
//!   the open builds no set and walks nothing.
//! - Lent from the session's arena (`wz_face_spans`): the open reserves one run of the places a face
//!   may take, written by nothing until a face takes a place, so on a host the pages of the places
//!   no face took stay unresident. A face's set is written over its row's zero bytes and handed
//!   the session's key arena, whose directory names the session's pools what its peer writes by
//!   its own choice lies in: a set holds no row of its own beside its place.
//! - On use (`wz_on_use`): each table of a set counted from the rows the open counted for a face,
//!   taking its memory at its first row, every key counted against the session's key budget. The
//!   dial role's face of a session that dials nothing never has a peer: its set is counted no rows.

use core::mem::MaybeUninit;
#[cfg(wz_face_spans)]
use core::ptr::NonNull;

use super::{FaceRow, RowHold};
#[cfg(any(all(test, wz_face_spans), wz_on_use))]
use crate::arena::FacePeers;
#[cfg(all(test, wz_face_spans))]
use wz_session_core::bounded::LendRefused;
#[cfg(wz_face_spans)]
use wz_session_core::bounded::{Arena, At, Laid};
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::KeySpace;
#[cfg(not(wz_on_use))]
use wz_session_core::key_arena::LentKeys;
use wz_session_core::limits::SessionLimits;
#[cfg(wz_on_use)]
use wz_session_core::on_use::BudgetKeys;
#[cfg(wz_on_use)]
use wz_session_core::peer_tables::PeerRows;

/// What builds the set of each face of the session as its record is made: see the module
/// documentation.
pub(in crate::engine) struct SetSource {
    /// Where the first place of the face table lies. Each place lies [`Self::stride`] bytes after the
    /// one before.
    #[cfg(wz_face_spans)]
    first: NonNull<u8>,
    /// The bytes from one place to the next: a place, on the arena's alignment.
    #[cfg(wz_face_spans)]
    stride: usize,
    /// How many places there are.
    #[cfg(wz_face_spans)]
    count: usize,
    /// The session's key arena, which a set's tables keep their keys in.
    #[cfg(not(wz_on_use))]
    keys: KeySpace,
    /// The session's key budget, which a set's tables count their keys against.
    #[cfg(wz_on_use)]
    keys: BudgetKeys,
    /// The rows of each set's peer tables.
    #[cfg(wz_on_use)]
    peer: PeerRows,
    /// The session limits a set's tables are held to.
    limits: SessionLimits,
    /// Whether the dial role's face has a peer: `false` for a session that dials nothing.
    #[cfg(wz_on_use)]
    dial: bool,
    /// How many places the session's faces take: one for each set the plan counts. Read by the
    /// tests that build a face table of their own; the session's table counts its own places.
    #[cfg(all(test, any(wz_face_spans, all(wz_on_use, feature = "std"))))]
    places: usize,
}

impl SetSource {
    /// What builds the sets of the faces `peers` counts, one for each of its sets' places, the
    /// first the dial role's: every place, of `header` bytes, lent from `arena` as one run now and
    /// written by none of this; each set's keys kept in `keys`, whose directory names the session's
    /// pools what its peer writes lies in, held to `limits`. Refused when the arena has not the
    /// run, which one reserved by the plan that counts the places
    /// (`ArenaPlan::lay_face_rows`) always has. The tests' form; an open lends the places as its
    /// plan laid them out ([`Self::laid`]).
    #[cfg(all(test, wz_face_spans))]
    pub(super) fn reserved(
        arena: &mut Arena,
        keys: KeySpace,
        peers: &FacePeers,
        limits: SessionLimits,
        header: usize,
    ) -> Result<Self, LendRefused> {
        let stride = Arena::span(header);
        let count = peers.sets();
        let first = arena.lend_span(stride.and_then(|stride| stride.checked_mul(count)))?;
        Ok(Self {
            first,
            stride: stride.unwrap_or(0),
            count,
            keys,
            limits,
            #[cfg(test)]
            places: count,
        })
    }

    /// [`Self::reserved`] over the span at `at` of `laid`, which the plan the arena was reserved
    /// by laid out for the places and which the open judged, before it took the arena, holds a
    /// place of `header` bytes for each of the plan's `count` sets (`ArenaPlan::face_sets`):
    /// every place is lent, none refused.
    #[cfg(wz_face_spans)]
    pub(super) fn laid(
        laid: &Laid,
        at: At,
        keys: KeySpace,
        count: usize,
        limits: SessionLimits,
        header: usize,
    ) -> Self {
        let stride = Arena::span(header).unwrap_or(0);
        Self {
            first: laid.span(at, stride.saturating_mul(count)),
            stride,
            count,
            keys,
            limits,
            #[cfg(test)]
            places: count,
        }
    }

    /// Where the places lie: the first, the bytes from one place to the next, and how many.
    #[cfg(wz_face_spans)]
    pub(super) fn places_at(&self) -> (NonNull<u8>, usize, usize) {
        (self.first, self.stride, self.count)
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
            #[cfg(all(test, feature = "std"))]
            places: peers.sets(),
        }
    }

    /// What builds the sets of the region's places: each set's keys kept in `keys`, the region's
    /// key arena's space, held to `limits`. Takes nothing: a set of the region holds no rows of
    /// its own beside its row.
    #[cfg(not(any(wz_face_spans, wz_on_use)))]
    pub(super) fn region(keys: KeySpace, limits: SessionLimits) -> Self {
        Self { keys, limits }
    }

    /// How many places the session's faces take.
    #[cfg(all(test, any(wz_face_spans, all(wz_on_use, feature = "std"))))]
    pub(super) fn places(&self) -> usize {
        self.places
    }

    /// What each pool of the session's peers' rows holds now, read through its key arena: read by
    /// the tests of faces beside the dial role's.
    #[cfg(all(test, wz_face_spans, any(feature = "listen", feature = "group")))]
    pub(super) fn pool_counts(&self) -> Option<wz_session_core::peer_tables::PeerPoolCounts> {
        wz_session_core::peer_tables::peer_pool_counts(self.keys)
    }

    /// Whether the face at place `at` has a peer: every face but the dial role's of a session that
    /// dials nothing.
    #[cfg(wz_on_use)]
    fn peered(&self, at: usize) -> bool {
        at != 0 || self.dial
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
    /// the row of the face that takes place `at`: its peer's tables written over zero bytes, held
    /// to the session's limits and handed the session's key arena, whose directory names the
    /// session's pools where the arena lent them. The record that holds the row writes the face's
    /// number and life into it.
    #[cfg(not(wz_on_use))]
    #[inline(never)]
    pub(super) fn build(&mut self, _at: usize, place: &mut MaybeUninit<RowHold>) {
        // SAFETY: a `RowHold` is its row, so this is the place of a row, reached by
        // nothing else. Its peer's tables are written zero and its other set columns by
        // `write_set_over_zero`, whose peer's tables are those bytes (`ZeroEmpty`); the row's
        // number and life are the record's to write, so only the peer's tables are referenced.
        // The key arena is the session's, which outlives the row.
        unsafe {
            let row = RowHold::row_at(place.as_mut_ptr());
            core::ptr::write_bytes(core::ptr::addr_of_mut!((*row).peer), 0, 1);
            FaceRow::write_set_over_zero(row, &self.limits);
            FaceRow::peer_at(row).keep_keys_in(LentKeys::from(self.keys));
        }
    }
}
