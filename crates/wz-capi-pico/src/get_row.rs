// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get keeps in its place beside its row of the session's pending gets while it is in
//! flight ([`GetRecord`]). A place is one the session lends for each get it holds pending
//! (`MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`), and the session's table holds as many
//! rows of pending gets as it lays places out, so a build with either kind of get has them. The
//! record is the get's context for its life: the engine's one callback of the get reads it, and its
//! drop gives the place back.
//!
//! An advanced subscriber's gets take rows of the table and keep nothing in a place: the engine's
//! row holds their callback, which names the subscriber and the tag of what their end runs
//! (`ReplyCallback::of_owner`). So a build with the advanced plane and no get of the program's lays
//! its places out empty, for the rows they count.

#[cfg(feature = "query")]
use core::mem::ManuallyDrop;

/// One get's record in its place: a get the program asked (`z_get`, a querier's get, a liveliness
/// get), its closure, its reply gate and its registration on its token, whose drop is the get's
/// end (`crate::get::GetPlace`).
#[cfg(feature = "query")]
pub(crate) struct GetRecord {
    pub(crate) program: ManuallyDrop<crate::get::GetPlace>,
}

/// A place where no get of the program's is built: nothing, laid out for the rows of the session's
/// pending gets it counts, which the advanced subscriber's gets take.
#[cfg(not(feature = "query"))]
pub(crate) type GetRecord = ();
