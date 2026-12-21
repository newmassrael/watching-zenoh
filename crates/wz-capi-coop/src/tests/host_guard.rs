// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The guard of the tests whose subject is the host's threads: the one place a lib test module
//! reads the wall clock or sleeps (`docs/deterministic-tests/counting-tests.md`, section 4.3), so
//! every other module waits through it. A test on the host waits for the event the step before
//! brought about, and [`STALL`] only names one that never comes: no verdict is a time. A count of
//! the engine's work is the simulated world's (`tests::sim`), never a host test's.

use std::time::{Duration, Instant};

/// How long a wait for an event of the host's threads may take before the test calls the run
/// stalled: a guard against a hang, never a verdict.
pub(super) const STALL: Duration = Duration::from_secs(20);

/// Wait until `done`, which the step before brought about; past [`STALL`] the run stalled. The
/// sessions are stepped by threads of their own, so the test only looks.
pub(super) fn until(what: &str, mut done: impl FnMut() -> bool) {
    let stalled = Instant::now() + STALL;
    while !done() {
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}
