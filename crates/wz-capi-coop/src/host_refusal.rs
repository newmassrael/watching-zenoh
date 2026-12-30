// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the library's log says of a place a session goes on without, a group it did not join, a port
//! it does not listen on, a link it had no face for or one taken off a port whose handshake ended:
//! nothing else tells the program of one. One body writes them all, so the formatting is linked once.

/// Say in the log that `place`, a group, a port or a link of the session, came to `what`, for `why`. A
/// caller asks whether the build's log is told at all first (`diag::Doublings::TELLS`), so a build
/// without it holds none of the words.
#[cold]
#[inline(never)]
pub(crate) fn tell(place: core::fmt::Arguments<'_>, what: &str, why: core::fmt::Arguments<'_>) {
    wz_session_core::diag_warn!("{place}: {what}: {why}");
}
