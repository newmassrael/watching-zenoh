// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get keeps in its row of the session's pending gets while it is in flight: one record
//! whose kind says what finishes the get ([`GetRecord`]). A row is a place the session lends for
//! each get it holds pending (`MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`), laid out for
//! the largest kind the build has, so a build without the advanced plane lays out the program's
//! kind alone. The record is the get's context for its life: the engine's one callback of the get
//! reads it, and its drop gives the row back.

#[cfg(feature = "advanced")]
use core::ffi::c_void;
#[cfg(feature = "advanced")]
use core::ptr::NonNull;

#[cfg(feature = "advanced")]
use wz_ext_pubsub::advanced_subscriber::{GetRows, RecoveryGet, TakenRow};

#[cfg(feature = "advanced")]
use crate::object_slot::{Kind, Slot};
#[cfg(feature = "advanced")]
use crate::session::EngineHold;

/// One get's record in its row, of the kind that finishes it.
pub(crate) enum GetRecord {
    /// A get the program asked (`z_get`, a querier's get, a liveliness get): its closure, its
    /// reply gate and its registration on its token, whose drop is the get's end
    /// (`crate::get::GetPlace`).
    #[cfg(feature = "query")]
    Program(crate::get::GetPlace),
    /// A get of an advanced subscriber's (its history, a late publisher's, a source's recovery): a
    /// count of the subscriber, what its end runs on the subscriber's machine, and its fan
    /// (`RecoveryGet`).
    #[cfg(feature = "advanced")]
    Recovery(RecoveryGet),
}

impl GetRecord {
    /// The program's get this record holds; none for an advanced subscriber's.
    #[cfg(feature = "query")]
    pub(crate) fn program(&self) -> Option<&crate::get::GetPlace> {
        match self {
            Self::Program(get) => Some(get),
            #[cfg(feature = "advanced")]
            Self::Recovery(_) => None,
        }
    }
}

/// The rows an advanced subscriber's gets keep their records in: rows of its session's pending
/// gets, taken as a get the program asks takes one (`Kind::Get`), so asking such a get takes no
/// memory and a session with no row left ends it before it starts.
#[cfg(feature = "advanced")]
pub(crate) fn recovery_rows() -> GetRows<EngineHold> {
    // SAFETY: `take_recovery_row` writes the record whole in a place of the session's that no one
    // else holds, or hands it back unwritten; the place stands until `give_back_recovery_row`
    // gives it back, once, which drops the record there. Neither reads the context, and neither
    // takes a lock the engine holds as it lets a callback go: a place goes back under the lender's
    // own.
    unsafe { GetRows::lent(take_recovery_row, give_back_recovery_row, core::ptr::null()) }
}

/// Lay `record` out in a row of `engine`'s session's pending gets; `record` back when none is
/// free.
#[cfg(feature = "advanced")]
fn take_recovery_row(
    _context: *const c_void,
    engine: &EngineHold,
    record: RecoveryGet,
) -> Result<TakenRow, RecoveryGet> {
    let Some(slot) = Slot::<GetRecord>::take_entity(engine, Kind::Get) else {
        return Err(record);
    };
    // SAFETY: the place is sized and aligned for a record and holds none, and a whole one is
    // written there.
    let row = unsafe {
        slot.fill_in_place(|at| {
            at.write(GetRecord::Recovery(record));
        })
    };
    // SAFETY: the row was filled just above and nothing else reaches it yet; a place is never
    // null.
    unsafe {
        let at = NonNull::new_unchecked(row).cast::<c_void>();
        match &mut *row {
            GetRecord::Recovery(record) => Ok(TakenRow {
                record: NonNull::from(record),
                row: at,
            }),
            #[cfg(feature = "query")]
            GetRecord::Program(_) => unreachable!("the row was written as a recovery get's"),
        }
    }
}

/// Give back the row `take_recovery_row` laid a record out in, the record dropped there.
///
/// # Safety
/// `row` is such a row, given back once, with nothing left reading it.
#[cfg(feature = "advanced")]
unsafe fn give_back_recovery_row(_context: *const c_void, row: NonNull<c_void>) {
    // SAFETY: the caller's: a filled record in a place of its session's, dropped once, here.
    unsafe { crate::object_slot::release_entity(row.as_ptr().cast::<GetRecord>()) };
}
