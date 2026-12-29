// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of a place of its own a session did not get, a group it did not join
//! or a port it does not listen on: nothing else tells the program of one the session goes on
//! without. One body writes both, so the formatting is linked once.

/// Say in the log that `place`, a group or a port of the session, came to `what`, for `why`. A
/// caller asks whether the build's log is told at all first (`diag::Doublings::TELLS`), so a build
/// without it holds none of the words.
#[cold]
#[inline(never)]
pub(crate) fn tell(place: core::fmt::Arguments<'_>, what: &str, why: core::fmt::Arguments<'_>) {
    wz_session_core::diag_warn!("{place}: {what}: {why}");
}
