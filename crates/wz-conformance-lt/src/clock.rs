// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run's logical clock on the wall clock.
//!
//! The test profile's run counts `NOW` in microseconds of a logical clock from 0 at the start of
//! a test case, and advances it to the next instant something can happen at
//! (docs/SCE_TEST_PROFILE.md section 12.4 of SCE). A live run's inputs come from the wall clock,
//! so this is the one place an instant of one is read as an instant of the other: an epoch taken
//! when the test case starts, and the logical instant of each time since it.

use std::time::{Duration, Instant as WallInstant};

use sce_rust_runtime::test::Instant;

/// The wall clock of one test case's run, from the instant it started.
#[derive(Clone, Copy, Debug)]
pub struct WallClock {
    epoch: WallInstant,
}

impl WallClock {
    /// The clock of a run that starts now.
    pub fn starting_now() -> Self {
        WallClock {
            epoch: WallInstant::now(),
        }
    }

    /// The wall instant the run's logical 0 is.
    pub fn epoch(&self) -> WallInstant {
        self.epoch
    }

    /// The logical instant `elapsed` after the epoch: its whole microseconds, rounded down, so
    /// that an instant is never ahead of the wall time it stands for; the latest instant for a
    /// time past it.
    pub fn instant_of(elapsed: Duration) -> Instant {
        Instant::try_from(elapsed.as_micros()).unwrap_or(Instant::MAX)
    }

    /// The logical instant of the wall clock now.
    pub fn now(&self) -> Instant {
        Self::instant_of(self.epoch.elapsed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instant_is_the_whole_microseconds_since_the_epoch_rounded_down() {
        assert_eq!(WallClock::instant_of(Duration::ZERO), 0);
        assert_eq!(WallClock::instant_of(Duration::from_nanos(999)), 0);
        assert_eq!(WallClock::instant_of(Duration::from_nanos(1_999)), 1);
        assert_eq!(WallClock::instant_of(Duration::from_secs(2)), 2_000_000);
    }

    #[test]
    fn a_time_past_the_last_instant_is_the_last_instant() {
        assert_eq!(WallClock::instant_of(Duration::MAX), Instant::MAX);
    }
}
