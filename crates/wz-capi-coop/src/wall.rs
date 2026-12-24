// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The wall clock a session's own clock tells ([`ClockSource::wall_ns`]), as the source of its
//! node's stamps: a clock of a simulated world tells one, and every other session stamps by the
//! host's.

use wz_session_core::epoch::{EpochSource, EpochUnavailable, SinceEpoch};

use crate::ClockSource;

/// A clock that tells the wall clock's time, read as an instant since the Unix epoch. It holds a
/// copy of the session's clock, so it lies in the session's state as every copy does.
pub(crate) struct ToldWall<C>(C);

/// The wall clock `clock` tells, or `None` where the session's is the host's.
#[inline(always)]
pub(crate) fn told_by<C: ClockSource + Clone>(clock: &C) -> Option<ToldWall<C>> {
    (C::tells_the_wall() && clock.wall_ns().is_some()).then(|| ToldWall(clock.clone()))
}

/// Refuse a session whose clock tells a wall clock's time, where `stamps` reads the host's. Only a
/// clock of a simulated world tells one, so this ends a test and no program's session.
#[cfg(feature = "router")]
#[inline(always)]
pub(crate) fn none_is_told_to<C: ClockSource + Clone>(clock: &C, stamps: &str) {
    assert!(
        told_by(clock).is_none(),
        "{stamps} stamps by the host's wall clock, and its session's clock tells another"
    );
}

impl<C: ClockSource> EpochSource for ToldWall<C> {
    fn try_since_epoch(&self) -> Result<SinceEpoch, EpochUnavailable> {
        const NANOS: u64 = 1_000_000_000;
        let ns = self.0.wall_ns().ok_or(EpochUnavailable)?;
        Ok(SinceEpoch {
            secs: ns / NANOS,
            nanos: (ns % NANOS) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct Host;

    impl ClockSource for Host {
        fn now_us(&self) -> u64 {
            7
        }
    }

    #[derive(Clone)]
    struct Told(Option<u64>);

    impl ClockSource for Told {
        fn now_us(&self) -> u64 {
            7
        }

        fn tells_the_wall() -> bool {
            true
        }

        fn wall_ns(&self) -> Option<u64> {
            self.0
        }
    }

    /// A clock of the host's tells no wall clock, nor does a value that tells none of a type that
    /// may; one that tells it is read as the instant it told.
    #[test]
    fn only_a_clock_that_tells_the_wall_is_a_source_of_stamps() {
        assert!(told_by(&Host).is_none());
        assert!(told_by(&Told(None)).is_none());
        let told = told_by(&Told(Some(3_000_000_007))).expect("the clock tells the wall");
        assert_eq!(told.try_since_epoch(), Ok(SinceEpoch { secs: 3, nanos: 7 }));
    }

    /// What stamps by the host's wall clock is refused a session of a world, and no other. Turned
    /// red by a router with no node's clock left to stamp a world's data by the host's.
    #[cfg(feature = "router")]
    #[test]
    #[should_panic(expected = "a router stamps by the host's wall clock")]
    fn what_stamps_by_the_hosts_wall_is_refused_a_session_of_a_world() {
        none_is_told_to(&Host, "CONTROL: a host's session");
        none_is_told_to(&Told(None), "CONTROL: a session outside a world");
        none_is_told_to(&Told(Some(1)), "a router");
    }

    /// A session's clock tells what the host's clock it is made with tells, on a program's time
    /// base too, which tells none of its own.
    #[cfg(feature = "time-base")]
    #[test]
    fn a_clock_on_a_time_base_tells_the_wall_of_the_clock_it_stands_in_for() {
        use crate::time_base::TimeBaseClock;
        use wz_node_time::time_base::{ProgramTime, TimeBaseHold, TimeBaseStorage};

        struct Still;
        impl ProgramTime for Still {
            fn now_ns(&self) -> u64 {
                5
            }
        }
        let storage = Box::leak(Box::new(TimeBaseStorage::new()));
        let base = TimeBaseHold::new(storage, Box::new(Still)).expect("a storage of its own");
        // SAFETY: `base` outlives every reading of the clocks.
        let (told, hosts) = unsafe {
            (
                TimeBaseClock::of(Some(&base), Told(Some(9))),
                TimeBaseClock::of(Some(&base), Host),
            )
        };
        assert_eq!(told.wall_ns(), Some(9));
        assert!(told_by(&told).is_some());
        assert!(told_by(&hosts).is_none());
        assert_eq!(TimeBaseClock::Host(Told(Some(9))).wall_ns(), Some(9));
    }
}
