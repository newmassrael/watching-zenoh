// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a get of the program's keeps in its place beside its row of the session's pending gets
//! while it is in flight ([`GetRecord`]). A place is one the session lends for each get it holds
//! pending (`MAX_PENDING_QUERIES`, `MAX_PENDING_LIVELINESS_GETS`). The record is the get's context
//! for its life: the engine's one callback of the get reads it, and its drop gives the place back.
//!
//! An advanced subscriber's gets keep nothing in a place: the engine's row of each holds its
//! callback, which names the subscriber and the tag of what its end runs
//! (`wz_capi_port::MadeReply::of_owner`), so a build without the program's gets lays out no place for them.

use core::mem::ManuallyDrop;

/// One get's record in its place: a get the program asked (`z_get`, a querier's get, a liveliness
/// get), its closure, its reply gate and its registration on its token, whose drop is the get's
/// end (`crate::get::GetPlace`).
pub(crate) struct GetRecord {
    pub(crate) program: ManuallyDrop<crate::get::GetPlace>,
}
