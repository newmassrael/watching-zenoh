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
#[cfg(not(any(wz_face_spans, wz_on_use)))]
use core::ptr::addr_of_mut;
#[cfg(not(wz_on_use))]
use core::ptr::NonNull;

#[cfg(not(any(wz_face_spans, wz_on_use)))]
use super::described::{FaceRowRows, ROW_LINES};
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
    /// Where the first place of the face table lies. Each place lies [`Self::stride`] bytes after the one
    /// before, right after the span its set is lent its rows from, so a face's place and its
    /// rows lie in one run; the dial role's place has no span where its face has no peer.
    #[cfg(wz_face_spans)]
    first: NonNull<u8>,
    /// The bytes from one place to the next: a span and a place.
    #[cfg(wz_face_spans)]
    stride: usize,
    /// The bytes of one place's span: a set's description's lines and its peer's row to compose
    /// keys in, on the arena's alignment.
    #[cfg(wz_face_spans)]
    span: usize,
    /// How many places there are.
    #[cfg(wz_face_spans)]
    count: usize,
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
    /// first the dial role's: every place, of `header` bytes, and the span of each place a face
    /// with a peer may take, lent from `arena` as one run now and written by none of this, each
    /// place right after its span, so a face's place and its rows lie together; each set's keys
    /// kept in `keys`, whose directory names the session's pools what its peer writes lies in,
    /// its peer's tables of `peers`' rows, held to `limits`. Refused when the arena has not the
    /// run, which one reserved by the plan that counts the places and the spans
    /// (`ArenaPlan::lay_face_rows`, the peers' tables) always has.
    #[cfg(wz_face_spans)]
    pub(super) fn reserved(
        arena: &mut Arena,
        keys: KeySpace,
        peers: &FacePeers,
        limits: SessionLimits,
        header: usize,
    ) -> Result<Self, LendRefused> {
        let span = super::set_peer_bytes(peers.rows).and_then(Arena::span);
        let count = peers.sets();
        let stride = span
            .zip(Arena::span(header))
            .and_then(|(span, header)| span.checked_add(header));
        // The dial role's span is the run's first, so a dial role without a peer leaves it out
        // and its place starts the run.
        let lead = if peers.dial { span } else { Some(0) };
        let run = stride
            .and_then(|stride| stride.checked_mul(count))
            .zip(span)
            .map(|(all, span)| all.saturating_sub(span))
            .zip(lead)
            .and_then(|(run, lead)| run.checked_add(lead));
        let run = arena.lend_span(run)?;
        // SAFETY: `lead` is no more than the run's bytes: a span, the run then holding the dial
        // role's place after it, or none.
        let first = unsafe { NonNull::new_unchecked(run.as_ptr().add(lead.unwrap_or(0))) };
        Ok(Self {
            first,
            stride: stride.unwrap_or(0),
            span: span.unwrap_or(0),
            count,
            keys,
            peer: peers.rows,
            limits,
            dial: peers.dial,
            #[cfg(test)]
            places: count,
        })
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
        self.peered(at)
            .then(|| self.first.as_ptr() as usize + at * self.stride - self.span)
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
        // SAFETY: place `at` has a peer, so its span was lent at the open in the run, right
        // before the place, each span and place on the arena's alignment (`stride` and `span` are
        // multiples of it, the run's start the arena's); the session's arena outlives every set,
        // and the face that held the place before went with its set, so nothing else reaches the
        // span's bytes.
        let mut arena = unsafe {
            Arena::over(
                NonNull::new_unchecked(
                    self.first
                        .as_ptr()
                        .add(at.saturating_mul(self.stride))
                        .sub(self.span),
                ),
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
        // SAFETY: the lines are the row's description from its start, which on the region policy
        // names its tables' handles to the key arena alone; the handles hold no key, as written
        // above; the key arena is the region's, which outlives the row.
        unsafe {
            wz_session_core::key_arena::place_region(
                NonNull::new_unchecked(row).cast::<u8>(),
                self.keys,
                &ROW_LINES,
            )
        };
        // SAFETY: `at` is a place of the region, so its rows are the `at`th of the array `self.rows`
        // points at, of the region's provenance (`Self::region`), apart from the row; no set holds a
        // value in them (the place's last set dropped what it held where it lay), and only this
        // set's tables reach them from now on.
        unsafe {
            let rows = self.rows.as_ptr().add(at);
            FaceRow::peer_at(row).lend_rows(NonNull::new_unchecked(addr_of_mut!((*rows).peer)));
        }
    }
}
