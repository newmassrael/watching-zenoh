// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The one place a test whose subject is the host reads the wall clock, sleeps or bounds a wait
//! (`docs/design/flake-zero.md`, section 5.4; the gate `host_test_rule_gate` refuses every other).
//!
//! [`until`] returns what came and never that it did not: a caller is handed no time to judge and no
//! answer a loaded host could change. An event that never comes ends the run as a stall, which names
//! the event and is no outcome of the test. So the event is one the code under test says (a count it
//! keeps, a message it sends, a child's end), and a test that holds that something comes at once
//! reads the event that says so, never how long it took.

use std::fmt::Display;
use std::time::{Duration, Instant};

/// How long an event of the host may take before the run is called stalled: a guard against a hang,
/// never a verdict.
pub const STALL: Duration = Duration::from_secs(20);

/// What one look finds: whether the event came, or what it brought.
pub trait Look {
    /// What the event brings the test.
    type Came;

    /// What came, or None while nothing has.
    fn came(self) -> Option<Self::Came>;
}

impl Look for bool {
    type Came = ();

    fn came(self) -> Option<()> {
        // Built only where the event came: a unit, so nothing is dropped where it did not.
        self.then_some(())
    }
}

impl<T> Look for Option<T> {
    type Came = T;

    fn came(self) -> Option<T> {
        self
    }
}

/// Look until the event `what` names came, and return what it brought:
/// `until("the read's end", || read.is_finished())`, `until("the answer", || rx.try_recv().ok())`,
/// `until("the child's exit", || child.try_wait().unwrap())`. Panics as a stall past [`STALL`];
/// `what` is written only then, so it can carry the state of the run.
#[track_caller]
pub fn until<L: Look>(what: impl Display, look: impl FnMut() -> L) -> L::Came {
    until_within(STALL, what, look)
}

#[track_caller]
fn until_within<L: Look>(
    stall: Duration,
    what: impl Display,
    mut look: impl FnMut() -> L,
) -> L::Came {
    let stalled = Instant::now() + stall;
    loop {
        if let Some(came) = look().came() {
            return came;
        }
        assert!(Instant::now() < stalled, "STALL: waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn until_returns_what_the_event_brought_after_as_many_looks_as_it_took() {
        let mut looks = 0;
        let came = until("the third look", || {
            looks += 1;
            (looks == 3).then_some(looks)
        });
        assert_eq!((came, looks), (3, 3));
        until("a fact", || true);
    }

    /// An event there already is taken however little time is left for it.
    #[test]
    fn until_looks_before_it_reads_the_clock() {
        assert_eq!(until_within(Duration::ZERO, "an answer", || Some(7)), 7);
    }

    #[test]
    #[should_panic(expected = "STALL: waiting for what never comes")]
    fn until_calls_an_event_that_never_comes_a_stall() {
        until_within(Duration::ZERO, "what never comes", || false);
    }
}
