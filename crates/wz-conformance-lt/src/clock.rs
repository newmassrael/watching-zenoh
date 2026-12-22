// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run's logical clock, and the clock a live run's inputs are timed by.
//!
//! The test profile's run counts `NOW` in microseconds of a logical clock from 0 at the start of
//! a test case, and advances it to the next instant something can happen at
//! (docs/SCE_TEST_PROFILE.md section 12.4 of SCE). A live run's inputs are timed by a [`Clock`]:
//! the time since the run's logical 0, read as a logical instant by [`instant_of`].
//! [`WallClock`] is the host's monotonic clock from the instant a test case starts; a test system
//! that keeps a timeline of its own gives that one instead.

use std::time::{Duration, Instant as WallInstant};

use sce_rust_runtime::test::Instant;

/// What a live run's inputs are timed by: the time since the run's logical 0.
///
/// The adapter reads it when the run asks for its next input, and the thread of each link reads
/// it when octets arrive or leave, so one clock is read from several threads.
pub trait Clock: Send + Sync {
    /// The time since the run's logical 0. It never goes back.
    fn elapsed(&self) -> Duration;

    /// The logical instant of now.
    fn now(&self) -> Instant {
        instant_of(self.elapsed())
    }
}

/// The logical instant `elapsed` after the run's logical 0: its whole microseconds, rounded
/// down, so that an instant is never ahead of the time it stands for; the latest instant for a
/// time past it.
pub fn instant_of(elapsed: Duration) -> Instant {
    Instant::try_from(elapsed.as_micros()).unwrap_or(Instant::MAX)
}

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
}

impl Clock for WallClock {
    fn elapsed(&self) -> Duration {
        self.epoch.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_instant_is_the_whole_microseconds_since_the_epoch_rounded_down() {
        assert_eq!(instant_of(Duration::ZERO), 0);
        assert_eq!(instant_of(Duration::from_nanos(999)), 0);
        assert_eq!(instant_of(Duration::from_nanos(1_999)), 1);
        assert_eq!(instant_of(Duration::from_secs(2)), 2_000_000);
    }

    #[test]
    fn a_time_past_the_last_instant_is_the_last_instant() {
        assert_eq!(instant_of(Duration::MAX), Instant::MAX);
    }
}
