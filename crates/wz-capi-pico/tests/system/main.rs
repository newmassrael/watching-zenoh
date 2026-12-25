// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tests of this crate whose subject is the host itself, as one executable
//! (`docs/design/system-test-place.md`): the links a session opens on the host's sockets. A test of
//! a file is `files::<name>::<test>`, and opens with its program's permit (`programs::admit`) as the
//! tests of `tests/it` do.
#![cfg(all(
    target_os = "linux",
    feature = "os-host",
    feature = "peer",
    feature = "link-tcp",
    feature = "link-settings",
    feature = "config-policy",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "multi-thread"
))]

mod files;
mod port;
#[path = "../it/programs.rs"]
mod programs;
mod session;
// The program's transport of the simulated world, which carries a session's bytes on whatever
// thread runs it, and the world its doors name.
#[path = "../support/program_streams.rs"]
mod streams;
#[path = "../support/program_world.rs"]
mod world;
