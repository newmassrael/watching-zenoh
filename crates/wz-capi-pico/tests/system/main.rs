// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable
//! (`docs/design/system-test-place.md`): the links a session opens on the host's sockets, the
//! multicast groups it joins there, the pages of the process a session's open and its faces write,
//! and the layout the host's C compiler gives the reference headers. A test of a file is
//! `files::<name>::<test>`, and opens with its program's permit (`programs::admit`) as the tests of
//! `tests/it` do.
//!
//! The files are of different builds. The links' needs the doors it states them through and the
//! share of the pools the harness reserves before `main`; the pages' is read in builds without
//! those doors, where no share is reserved, so that what an open is read to write holds the pools'
//! part. So each module here carries the build it is of.

use wz_test_panics as _;

mod files;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
mod port;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../it/programs.rs"]
mod programs;
/// The permit of a build that reserves no share: a test opens on the pools as the library makes
/// them, and none is held back.
#[cfg(not(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
)))]
mod unshared {
    /// What a test holds while it runs.
    #[must_use = "a program runs while it holds its permit"]
    pub(crate) struct Permit;

    /// The permit each test of `files/` opens with.
    pub(crate) fn admit() -> Permit {
        Permit
    }
}
#[cfg(not(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
)))]
use unshared as programs;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
mod session;
// The program's transport of the simulated world, which carries a session's bytes on whatever
// thread runs it, and the world its doors name.
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/program_streams.rs"]
mod streams;
#[cfg(all(
    target_os = "linux",
    feature = "object-pool",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/program_world.rs"]
mod world;
