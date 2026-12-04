// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The descriptions of the application's half, of the registry and of one set of face tables, in
//! the two forms that lay them out at the open: one list of lines for each (`RegionLines`), which
//! a region of the build's shape places over the rows it lays out beside them (`placed`) and a
//! plan walks, each line lent the arena's next span (`PartsAt::init`, `FaceRow::lend_set_at`).
//! The tables' own descriptions are the session core's (`SessionTables::places`,
//! `SlotObserverOf::places`, `PeerTables::places`); these join them at the offsets the
//! application's half, the registry and a set keep them at, so where a table lies and how many rows
//! it is lent is one fact, read by both forms. A get's legs are a column of its row in the
//! application's tables, so no line describes them apart.
//!
//! A plan walks the application's half's lines and then the registry's at the open, from one
//! lender, and each face's set when the face is made in its place's span (`sets::SetSource`), so
//! the pages of the places no face takes stay unwritten.
//!
//! A set describes no reply stage: this engine's queryable answers outside the session's lock into
//! a stage of its own (`crate::arena`'s `peer_rows`), so a face's stage holds no row in either
//! form and refuses and counts a reply staged there.

use core::mem::offset_of;

#[cfg(wz_face_spans)]
use wz_session_core::bounded::seq_bytes;
use wz_session_core::bounded::RegionLines;
use wz_session_core::face_row::FACE_ROW_LINES;
#[cfg(wz_face_spans)]
use wz_session_core::peer_tables::PeerRows;
use wz_session_core::peer_tables::PeerTableRows;
#[cfg(wz_face_spans)]
use wz_session_core::pubsub::SubscriberPeer;
use wz_session_core::session_tables::SESSION_TABLE_LINES;
use wz_session_core::slot_observer::SLOT_OBSERVER_LINES;

use super::{App, AppHold, FaceRow};
use crate::engine::CoopTables;

/// The rows a region keeps for one face's row: its peer's stagings, which the face's set lends its
/// peer's tables as it is built (`PeerTables::lend_rows`). Its peer's queries owe their Finals in
/// the rows of the queryables' plane (`query::FinalHolds`), so it keeps none of them. A plan keeps
/// none.
pub(super) struct FaceRowRows {
    pub(super) peer: PeerTableRows,
}

/// The description of a face's row from its start: the session core's description of the row
/// ([`FaceRow::places`]). A plan lends each of its peer's tables' lines the arena's next span, the
/// count of the face's rows that holds it (`FaceRow::lend_set_at`, `set_peer_bytes`), and reads
/// no line's offset into rows; on the region policy it names the tables' handles to the key arena
/// alone, the set lending the tables their rows itself.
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

/// The lines of the application's half's description (`AppHold::places`), at most: its lists'
/// and its tables'.
pub(super) const APP_LINES: usize = SLOT_OBSERVER_LINES + SESSION_TABLE_LINES;

/// Where a region keeps the rows of each part of the application's half's description, from the
/// start of what the description describes. A plan keeps none: it lends each line the arena's next
/// span and reads no line's offset into them (`Self::LENT`).
pub(super) struct AppRowsAt {
    /// The application's lists' rows (an `ObserverRegionRows`).
    pub(super) app: usize,
    /// The application's tables' rows (a `SessionRows`).
    pub(super) tables: usize,
}

impl AppHold {
    /// The description of an application's half at `at` and, in a region, its rows where `rows`
    /// says: its lists' lines and its tables' (the session's own tokens among their rows), and the
    /// handle each keeps to the key arena.
    pub(super) const fn places(at: usize, rows: AppRowsAt) -> RegionLines<APP_LINES> {
        let app = at.wrapping_add(offset_of!(Self, app));
        RegionLines::EMPTY
            .with(&App::places(app, rows.app), 0)
            .with(
                &CoopTables::places(app.wrapping_add(offset_of!(App, tables)), rows.tables),
                0,
            )
    }
}
