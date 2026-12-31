// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The run's logical clock, and the clock a live run's inputs are timed by.
//!
//! The test profile's run counts `NOW` in microseconds from 0 at the start of a test case, and
//! advances it to the next instant something can happen at (docs/SCE_TEST_PROFILE.md section 12.4
//! of SCE). A live run is timed by a [`Clock`] the test system gives, and its logical 0 is what
//! that clock reads as the test case starts, which [`RunClock`] keeps. [`WallClock`] is the host's
//! monotonic clock; a test system that keeps a timeline of its own gives that one instead.

use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant as WallInstant};

use sce_rust_runtime::test::Instant;

/// What a live run's inputs are timed by.
///
/// The adapter reads it when the run asks for its next input, and the thread of each link reads
/// it when octets arrive or leave, so one clock is read from several threads.
pub trait Clock: Send + Sync {
    /// The time since the clock's 0. It never goes back.
    fn elapsed(&self) -> Duration;

    /// The time since the clock's 0, or none where that is still to come, as it is of a
    /// [`RunClock`] before its test case starts.
    fn begun(&self) -> Option<Duration> {
        Some(self.elapsed())
    }

    /// The logical instant of now.
    fn now(&self) -> Instant {
        instant_of(self.elapsed())
    }
}

/// The time from the run's logical 0 to `at`; none for an instant before it.
pub fn time_of(at: Instant) -> Duration {
    Duration::from_micros(u64::try_from(at).unwrap_or(0))
}

/// The logical instant `elapsed` after the run's logical 0: its whole microseconds, rounded
/// down, so that an instant is never ahead of the time it stands for; the latest instant for a
/// time past it.
pub fn instant_of(elapsed: Duration) -> Instant {
    Instant::try_from(elapsed.as_micros()).unwrap_or(Instant::MAX)
}

/// A clock read from the logical 0 of a run, which is where it stands as the test case starts.
///
/// Before that its time is 0: what a stream had brought by then is an input at 0.
pub struct RunClock {
    clock: Arc<dyn Clock>,
    zero: OnceLock<Duration>,
}

impl RunClock {
    /// The clock of a run timed by `clock` whose test case has not started.
    pub fn over(clock: Arc<dyn Clock>) -> Self {
        RunClock {
            clock,
            zero: OnceLock::new(),
        }
    }

    /// What the clock of the test system reads.
    pub fn reading(&self) -> Duration {
        self.clock.elapsed()
    }

    /// Start the run's time, where it has not started: what the clock of the test system read at
    /// the run's logical 0.
    pub fn begin(&self) -> Duration {
        *self.zero.get_or_init(|| self.clock.elapsed())
    }
}

impl Clock for RunClock {
    fn elapsed(&self) -> Duration {
        self.begun().unwrap_or_default()
    }

    fn begun(&self) -> Option<Duration> {
        let zero = self.zero.get()?;
        Some(self.clock.elapsed().saturating_sub(*zero))
    }
}

/// The host's monotonic clock, from the instant it is made.
#[derive(Clone, Copy, Debug)]
pub struct WallClock {
    epoch: WallInstant,
}

impl WallClock {
    /// The clock whose 0 is now.
    pub fn starting_now() -> Self {
        WallClock {
            epoch: WallInstant::now(),
        }
    }

    /// The wall instant the clock's 0 is.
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
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    /// A clock that moves a second each time it is read.
    #[derive(Default)]
    struct Leaping(AtomicU64);

    impl Clock for Leaping {
        fn elapsed(&self) -> Duration {
            Duration::from_secs(self.0.fetch_add(1, Ordering::SeqCst))
        }
    }

    #[test]
    fn a_run_s_time_is_read_from_where_its_clock_stood_as_it_began() {
        let clock = RunClock::over(Arc::new(Leaping::default()));
        assert_eq!(clock.reading(), Duration::ZERO);
        assert_eq!(clock.begun(), None);
        assert_eq!(clock.elapsed(), Duration::ZERO);
        assert_eq!(
            clock.begin(),
            Duration::from_secs(1),
            "read by none of them"
        );
        assert_eq!(clock.begin(), Duration::from_secs(1), "it begins once");
        assert_eq!(clock.elapsed(), Duration::from_secs(1));
        assert_eq!(clock.begun(), Some(Duration::from_secs(2)));
        assert_eq!(clock.now(), 3_000_000);
    }

    #[test]
    fn an_instant_and_its_time_are_one_and_none_is_before_the_start() {
        assert_eq!(time_of(7), Duration::from_micros(7));
        assert_eq!(instant_of(time_of(7)), 7);
        assert_eq!(time_of(-7), Duration::ZERO);
    }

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
