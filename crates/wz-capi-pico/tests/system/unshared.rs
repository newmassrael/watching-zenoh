// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `links/` gives the files of this executable, in a build with no file that opens its
//! sessions through it: a permit that reserves no share, so a test opens on the pools as the
//! library makes them and none is held back.

/// What a test holds while it runs.
#[must_use = "a program runs while it holds its permit"]
pub(crate) struct Permit;

/// The permit each test of `files/` opens with.
pub(crate) fn admit() -> Permit {
    Permit
}
