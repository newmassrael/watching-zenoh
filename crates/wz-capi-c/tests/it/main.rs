// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The integration tests of this crate, as ONE test executable.
//!
//! Every file of `files/` was a test file of `tests/` and so an executable of its own,
//! linked against the whole dependency tree; they are modules of this one now, and the test of a
//! file is `files::<name>::<test>` (`cargo test --test wz_capi_c_it files::<name>::` runs one file). The
//! files that must be their own process (a global allocator, a test table that sets more than the
//! features a file requires) stay in `tests/`. A file that required features carries them as an
//! inner `cfg` attribute at its top. See `scripts/lib/merge_tests.py`.

mod files;

// The owner of a session a test opened, which every file of `files/` that opens one holds it in:
// every build has one, `open_refusals` holding it on either engine.
mod opened;

// The listener that binds port 0 and the endpoint its dialler is told, which the files of
// `files/` share. Gated as the files that use it are, so a build without them compiles no helper
// it does not call; a file that moves to it widens the gate to its own.
#[cfg(all(feature = "interceptors", feature = "peer"))]
mod listening;

// The node that answers a Scout with a Hello of the test's choosing, which the scouting files
// share. Gated as they are.
#[cfg(all(feature = "peer", feature = "scout"))]
mod scout_stand_in;
