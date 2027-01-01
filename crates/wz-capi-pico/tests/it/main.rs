// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The integration tests of this crate, as ONE test executable.
//!
//! Every file of `files/` was a test file of `tests/` and so an executable of its own,
//! linked against the whole dependency tree; they are modules of this one now, and the test of a
//! file is `files::<name>::<test>` (`cargo test --features object-pool --test wz_capi_pico_it files::<name>::`
//! runs one file; the target requires the door its harness reserves through). The
//! files that must be their own process (a global allocator, a test table that sets more than the
//! features a file requires) stay in `tests/`. A file that required features carries them as an
//! inner `cfg` attribute at its top. See `scripts/lib/merge_tests.py`.
//!
//! Every test of `files/` opens with its program's permit (`programs::admit`), which holds the
//! tests running at once to the share of the process pools the harness reserved for them.

use wz_test_panics as _;

#[cfg(feature = "call-cause")]
use wz_capi_pico::{call_cause, link_cause};

mod files;

mod programs;
// What `files/storage_of_the_programs` and its system twin open their sessions with.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "entropy-source",
    feature = "peer",
    feature = "link-tcp"
))]
mod storage;

// The storage of a door as short by a byte, for the files of the doors that lay an object in one.
#[path = "../support/short_storage.rs"]
mod short_storage;

// The program's references to its transports, which the files that play a program over the
// transport doors call through. A file that named it by `#[path]` would load it again in a build
// that holds two of them, which rustc refuses ("file is loaded as a module multiple times"), so it
// is loaded here once and the files `use` it.
#[cfg(all(
    feature = "app-transport",
    feature = "peer",
    feature = "query",
    feature = "queryable"
))]
#[path = "../support/program_transports.rs"]
mod program_transports;

// A zenoh-pico peer's Join and the members a session lists, for the file of the transport doors
// under the model and the file of a session's groups, each in the form it builds in.
#[cfg(all(
    feature = "multicast-transport",
    feature = "app-transport",
    feature = "peer",
    feature = "query",
    feature = "queryable",
    any(
        all(feature = "multi-thread", feature = "model"),
        all(
            feature = "session-groups",
            feature = "time-base",
            feature = "session-step",
            feature = "config-drive"
        )
    )
))]
mod group_peers;

// The simulated world the files that play a program step their sessions in, on the program's
// time; loaded here once, as `program_transports` is.
#[cfg(all(
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/program_world.rs"]
mod world;

// A program whose transport carries nothing, for the file that reads what a session leaves with it.
#[cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "app-transport-lend",
    feature = "memory-provider",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    feature = "single-thread",
    feature = "model"
))]
#[path = "../support/still_program.rs"]
mod still_program;

// The search, the waits and the lent handles of the files whose subject is the order of threads.
#[cfg(all(feature = "model", feature = "multi-thread"))]
#[path = "../support/model_runs.rs"]
mod model_runs;

// The streams of that world, over the program's transport.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/program_streams.rs"]
mod streams;

// The readers of what the sessions of that world sent.
#[cfg(all(
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/program_wire.rs"]
mod wire;

// The node a client of that world dials, for the file of the build that has no second session to dial.
#[cfg(all(
    feature = "link-tcp",
    not(feature = "peer"),
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive"
))]
#[path = "../support/played_node.rs"]
mod played_node;

// A publisher of that world whose samples a subscriber hears, for the files that read what a put
// costs.
#[cfg(all(
    feature = "link-tcp",
    feature = "peer",
    feature = "app-transport",
    feature = "time-base",
    feature = "session-step",
    feature = "config-drive",
    any(feature = "multi-thread", feature = "single-thread")
))]
#[path = "../support/heard_publisher.rs"]
mod heard_publisher;
