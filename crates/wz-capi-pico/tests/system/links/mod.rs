// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What the files that open sessions on the links of this host share: the share of the process
//! pools and its permits, the sessions, and the time they run on.

#[path = "../../it/programs.rs"]
pub(crate) mod programs;
pub(crate) mod scratch;
pub(crate) mod session;

// The program's transport of the simulated world, which carries a session's bytes on whatever
// thread runs it, and the world its doors name, for the file whose session runs over it as well.
#[cfg(all(
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../../support/program_streams.rs"]
pub(crate) mod streams;
#[cfg(all(
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../../support/program_world.rs"]
pub(crate) mod world;
#[cfg(all(
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive"
))]
pub(crate) use world::program_time;
#[cfg(not(all(
    feature = "link-tcp",
    feature = "link-settings",
    feature = "app-transport",
    feature = "session-step",
    feature = "config-drive"
)))]
#[path = "../../support/program_time.rs"]
pub(crate) mod program_time;
