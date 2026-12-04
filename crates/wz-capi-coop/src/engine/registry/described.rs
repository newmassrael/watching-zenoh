// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What lays out one set of face tables at the open. Where faces come and go (`wz_face_spans`), the
//! set's description: one list of lines (`RegionLines`), the session core's description of a
//! face's row (`FaceRow::places`), which a plan walks as each face is made in its place's span,
//! each line lent the arena's next span (`FaceRow::lend_set_at`, `sets::SetSource`), so the pages
//! of the places no face takes stay unwritten. Where the region keeps its one face's set, the rows
//! it keeps for it: a region walks no description, each of its sets lending its tables their rows
//! and the key arena itself.
//!
//! A set describes no reply stage: this engine's queryable answers outside the session's lock into
//! a stage of its own (`crate::arena`'s `peer_rows`), so a face's stage holds no row in either
//! form and refuses and counts a reply staged there.

#[cfg(wz_face_spans)]
use wz_session_core::bounded::{seq_bytes, RegionLines};
#[cfg(wz_face_spans)]
use wz_session_core::face_row::FACE_ROW_LINES;
#[cfg(wz_face_spans)]
use wz_session_core::peer_tables::PeerRows;
#[cfg(not(wz_face_spans))]
use wz_session_core::peer_tables::PeerTableRows;
#[cfg(wz_face_spans)]
use wz_session_core::pubsub::SubscriberPeer;

#[cfg(wz_face_spans)]
use super::FaceRow;

/// The rows a region keeps for one face's row: its peer's stagings, which the face's set lends its
/// peer's tables as it is built (`PeerTables::lend_rows`). Its peer's queries owe their Finals in
/// the rows of the queryables' plane (`query::FinalHolds`), so it keeps none of them.
#[cfg(not(wz_face_spans))]
pub(super) struct FaceRowRows {
    pub(super) peer: PeerTableRows,
}

/// The description of a face's row from its start: the lines `FaceRow::lend_set_at` lends a
/// face's set and `set_peer_bytes` counts.
#[cfg(wz_face_spans)]
pub(super) const ROW_LINES: RegionLines<FACE_ROW_LINES> = FaceRow::places(0, 0, None);

/// The bytes of an arena a set's peer's tables take, `peer` rows of them: the set's description's
/// lines of the peer's counts and the row the peer's side composes keys in, which no line names,
/// the whole of what a set is lent (`FaceRow::lend_set_at`). What a plan reports as a face's peer
/// tables (`crate::arena::ArenaPart::PeerTables`) and the span of each place a face's set is lent
/// its rows from (`sets::SetSource`). `None` past the address space.
#[cfg(wz_face_spans)]
pub(crate) const fn set_peer_bytes(peer: PeerRows) -> Option<usize> {
    match (
        seq_bytes(ROW_LINES.seq_lines(), &peer.counts()),
        SubscriberPeer::<crate::FacePolicy>::compose_bytes(),
    ) {
        (Some(lines), Some(compose)) => lines.checked_add(compose),
        _ => None,
    }
}
