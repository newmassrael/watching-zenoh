// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The descriptions of the application's half, of the registry and of one set of face tables, in
//! the two forms that lay them out at the open: one list of lines for each (`RegionLines`), which
//! a region of the build's shape places over the rows it lays out beside them (`placed`) and a
//! plan walks, each line lent the arena's next span (`PartsAt::init`, `FaceRow::lend_set_at`).
//! The tables' own descriptions are the session core's (`SessionTables::places`,
//! `SlotObserverOf::places`, `PeerTables::places`, `GetLegs::places`); these join them at the
//! offsets the application's half, the registry and a set keep them at, so where a table lies and
//! how many rows it is lent is one fact, read by both forms. The legs of the session's gets are
//! the session's state's gets' part, one relation for every face, described at that part's place,
//! so neither a set nor the registry describes them.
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
#[cfg(any(feature = "query", wz_face_spans))]
use wz_session_core::bounded::RowCount;
#[cfg(wz_lent)]
use wz_session_core::bounded::RowCounts;
#[cfg(wz_face_spans)]
use wz_session_core::bounded::SeqPlace;
#[cfg(feature = "query")]
use wz_session_core::bounded::ZeroEmpty;
use wz_session_core::face_row::FACE_ROW_LINES;
#[cfg(feature = "query")]
use wz_session_core::get_legs::{GetLegs, GetLegsRows, GET_LEGS_LINES};
#[cfg(wz_face_spans)]
use wz_session_core::peer_tables::PeerRows;
use wz_session_core::peer_tables::PeerTableRows;
#[cfg(wz_face_spans)]
use wz_session_core::pubsub::SubscriberPeer;
#[cfg(feature = "query")]
use wz_session_core::session_tables::PendingGetHandle;
use wz_session_core::session_tables::SESSION_TABLE_LINES;
#[cfg(all(feature = "query", wz_lent))]
use wz_session_core::slot_observer::RequesterRows;
use wz_session_core::slot_observer::SLOT_OBSERVER_LINES;

#[cfg(wz_face_spans)]
use super::Departed;
use super::{App, AppHold, FaceRow};
#[cfg(feature = "query")]
use super::{FaceId, Legs};
use crate::engine::CoopTables;
#[cfg(feature = "query")]
use crate::RowPolicy;

/// The rows a region keeps for the legs of the session's gets: its queries' and, with
/// `liveliness-get`, its snapshots'.
#[cfg(feature = "query")]
pub(super) struct LegRows {
    queries: GetLegsRows<FaceId, PendingGetHandle, { super::QUERY_LEGS }>,
    #[cfg(feature = "liveliness-get")]
    snapshots: GetLegsRows<FaceId, PendingGetHandle, { super::SNAPSHOT_LEGS }>,
}

// SAFETY: each field is rows of `MaybeUninit` (`ZeroEmpty`), holding no value until placed.
#[cfg(feature = "query")]
unsafe impl ZeroEmpty for LegRows {}

/// The lines the legs of the session's gets take in a description: a relation of legs each for
/// its queries and its snapshots, none in a build that asks nothing.
#[cfg(all(feature = "query", not(feature = "liveliness-get")))]
pub(super) const LEG_LINES: usize = GET_LEGS_LINES;
#[cfg(all(feature = "query", feature = "liveliness-get"))]
pub(super) const LEG_LINES: usize = 2 * GET_LEGS_LINES;

/// The description of the session's legs at `at` and, in a region, their [`LegRows`] at
/// `rows`: each relation of legs, lent by a plan the count of its kind of leg on every face
/// (`RowCount::Queries` and `RowCount::LivelinessGets`, `crate::arena::GetTables::legs`). A leg
/// keeps no key and the relations state no quota (the session's table of gets bounds them), so
/// nothing holds them to the limits after.
#[cfg(feature = "query")]
pub(super) const fn legs_places(at: usize, rows: usize) -> RegionLines<LEG_LINES> {
    let lines = RegionLines::EMPTY.with(
        &GetLegs::<FaceId, PendingGetHandle, RowPolicy, { super::QUERY_LEGS }>::places(
            at.wrapping_add(offset_of!(Legs, queries)),
            rows.wrapping_add(offset_of!(LegRows, queries)),
            RowCount::Queries,
        ),
        0,
    );
    #[cfg(feature = "liveliness-get")]
    let lines = lines.with(
        &GetLegs::<FaceId, PendingGetHandle, RowPolicy, { super::SNAPSHOT_LEGS }>::places(
            at.wrapping_add(offset_of!(Legs, snapshots)),
            rows.wrapping_add(offset_of!(LegRows, snapshots)),
            RowCount::LivelinessGets,
        ),
        0,
    );
    lines
}

/// The rows a region keeps for one face's row: its peer's stagings and the Finals owed to its
/// peer's queries. A plan keeps none, and reads no line's offset into them.
pub(super) struct FaceRowRows {
    peer: PeerTableRows,
    #[cfg(feature = "queryable")]
    finals: wz_session_core::reply_stage::FinalStageRows,
}

/// The description of a face's row at `at` and, in a region, its `FaceRowRows` at `rows`: the
/// session core's description of the row ([`FaceRow::places`]), its peer's tables' lines and its
/// Finals' where the build answers queries, each lent by a plan the count of the face's rows that
/// holds it.
pub(super) const fn row_places(at: usize, rows: usize) -> RegionLines<FACE_ROW_LINES> {
    #[cfg(feature = "queryable")]
    let finals = Some(rows.wrapping_add(offset_of!(FaceRowRows, finals)));
    #[cfg(not(feature = "queryable"))]
    let finals = None;
    FaceRow::places(at, rows.wrapping_add(offset_of!(FaceRowRows, peer)), finals)
}

/// The description of a face's row from its start: the lines `FaceRow::lend_set_at` lends a
/// face's set and `set_peer_bytes` counts.
#[cfg(wz_face_spans)]
pub(super) const ROW_LINES: RegionLines<FACE_ROW_LINES> = row_places(0, 0);

/// The bytes of an arena the legs of the session's gets take, `legs` rows of them
/// (`crate::arena::GetTables::legs`): the lines of the legs' own description, which the state's
/// gets' part is lent by (`PartsAt::init`). What a plan reports as the session's pending gets
/// (`crate::arena::ArenaPart::PendingGets`). `None` past the address space.
#[cfg(all(feature = "query", wz_lent))]
pub(crate) const fn leg_bytes(legs: RequesterRows) -> Option<usize> {
    seq_bytes(LEGS_LINES.seq_lines(), &legs.counts())
}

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

/// The lines of the description of what the faces that went owe (`Departed::places`), at most:
/// the owed tokens', a line in a build whose faces go. The registry describes no table: each face's set is the face's record's,
/// described by the set's own lines where it lies (`row_places`), and the legs of the session's
/// gets are the state's gets' part's (`legs_places`).
#[cfg(wz_face_spans)]
const DEPARTED_LINES: usize = cfg!(all(
    feature = "liveliness",
    any(feature = "listen", feature = "group")
)) as usize;

/// Where a region keeps the rows of each part of the application's half's description, from the
/// start of what the description describes. A plan keeps none: it lends each line the arena's next
/// span and reads no line's offset into them (`Self::LENT`).
pub(super) struct AppRowsAt {
    /// The application's lists' rows (an `ObserverRegionRows`).
    pub(super) app: usize,
    /// The application's tables' rows (a `SessionRows`).
    pub(super) tables: usize,
}

#[cfg(wz_lent)]
impl AppRowsAt {
    /// A plan's: no rows kept beside the application's half.
    const LENT: Self = Self { app: 0, tables: 0 };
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

#[cfg(wz_face_spans)]
impl Departed {
    /// The description of what the faces that went owe at `at`: the tokens owed where faces go.
    /// A session of the build's shape holds none, as its one face never goes, and keeps no row of
    /// them in its region.
    const fn places(at: usize) -> RegionLines<DEPARTED_LINES> {
        let lines = RegionLines::EMPTY;
        #[cfg(all(feature = "liveliness", any(feature = "listen", feature = "group")))]
        let lines = lines.seq(super::owed::Owed::place(
            at.wrapping_add(offset_of!(Self, owed)),
        ));
        // A build whose faces never go describes no table here: its place names nothing.
        #[cfg(not(all(feature = "liveliness", any(feature = "listen", feature = "group"))))]
        let _ = at;
        lines
    }
}

#[cfg(wz_lent)]
impl AppHold {
    /// The application's half's description from its start: the lines `PartsAt::init` lends
    /// first.
    pub(super) const LINES: RegionLines<APP_LINES> = Self::places(0, AppRowsAt::LENT);
}

#[cfg(wz_face_spans)]
impl Departed {
    /// The description of what the faces that went owe from its start: the lines
    /// `PartsAt::init` lends after the application's half's, or a region's open after its head.
    pub(super) const LINES: RegionLines<DEPARTED_LINES> = Self::places(0);
}

/// The bytes of one row of the tokens the faces that went owe: what a region whose faces come and
/// go lends after its head for each (`Departed::lent`), the application's half lying in the head.
/// None where the build describes no table of them.
#[cfg(all(wz_face_spans, not(wz_lent)))]
pub(crate) const fn departed_row_bytes() -> Option<usize> {
    stride_of(Departed::LINES.seq_lines(), RowCount::OwedTokens)
}

/// The legs' own description from their start: the lines `PartsAt::init` lends the state's gets'
/// part, after the departed part's, from the same lender.
#[cfg(all(feature = "query", wz_lent))]
pub(super) const LEGS_LINES: RegionLines<LEG_LINES> = legs_places(0, 0);

/// The bytes of an arena the lines of the application's half's description and of what the faces
/// that went owe take under `counts`, each line of a count `counts` leaves at none lent no row: a part of
/// what a plan reports of the registry (`crate::arena::ArenaPart`), the lines of the counts the
/// part names, so the parts add up to what the open's walks lend (`PartsAt::init`). `None`
/// past the address space.
#[cfg(wz_lent)]
pub(crate) const fn registry_bytes(counts: &RowCounts) -> Option<usize> {
    match (
        seq_bytes(AppHold::LINES.seq_lines(), counts),
        seq_bytes(Departed::LINES.seq_lines(), counts),
    ) {
        (Some(app), Some(departed)) => app.checked_add(departed),
        _ => None,
    }
}

/// The bytes of one row of the table of the two descriptions that `count` lends (the tokens
/// owed), the application's half's read first: what a plan reports as that table's row. None where
/// the build describes no table of that count.
#[cfg(wz_lent)]
pub(crate) const fn registry_row_bytes(count: RowCount) -> Option<usize> {
    match stride_of(AppHold::LINES.seq_lines(), count) {
        Some(stride) => Some(stride),
        None => stride_of(Departed::LINES.seq_lines(), count),
    }
}

/// The bytes of one row of the first of `lines` lent by `count`, none where no line is.
#[cfg(wz_face_spans)]
const fn stride_of(lines: &[SeqPlace], count: RowCount) -> Option<usize> {
    let mut rest = lines;
    while let [line, tail @ ..] = rest {
        if line.count as u8 == count as u8 {
            return Some(line.stride as usize);
        }
        rest = tail;
    }
    None
}
