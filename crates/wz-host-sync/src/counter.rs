// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The Windows performance counter's ticks as the nanoseconds of the monotonic clock: plain
//! integers with no Win32 in sight, so a Linux build tests the rule a Windows build uses. And the
//! time a waiter's timer is set to, of the same kind.

use core::sync::atomic::{AtomicU64, Ordering};

/// Nanoseconds in a second.
const NANOS_PER_SECOND: u64 = 1_000_000_000;

/// The highest counter frequency whose conversion is exact: a remainder below it, times
/// `NANOS_PER_SECOND`, stays inside a `u64`. About 18.4 GHz, far above any counter Windows
/// reports (10 MHz on current hosts, the TSC's frequency on older ones).
#[cfg(test)]
const EXACT_UP_TO: u64 = u64::MAX / NANOS_PER_SECOND;

/// A counter's frequency as the one word a reading is scaled by. Where the frequency divides a
/// second evenly (the 10 MHz of current Windows: 100 ns a tick) the word keeps the nanoseconds of a
/// tick and a reading is one multiplication; any other keeps the frequency and a reading is the two
/// divisions of `ticks_to_ns`. Either is the exact quotient of the 128-bit product. The low bit
/// tells the two apart; the word of no frequency is zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Scale(u64);

impl Scale {
    /// No frequency: the word before the first reading, and the scale of a counter that reports
    /// none, whose readings stand still.
    pub(crate) const NONE: Self = Self(0);

    /// The scale of a counter of `per_second` ticks a second.
    pub(crate) fn of(per_second: i64) -> Self {
        match u64::try_from(per_second) {
            Ok(0) | Err(_) => Self::NONE,
            Ok(per_second) if NANOS_PER_SECOND.is_multiple_of(per_second) => {
                Self(((NANOS_PER_SECOND / per_second) << 1) | 1)
            }
            // Below 2^63, so the shift keeps every bit.
            Ok(per_second) => Self(per_second << 1),
        }
    }

    /// The nanoseconds of a tick, where they are whole.
    #[cfg(test)]
    fn whole_ns(self) -> Option<u64> {
        (self.0 & 1 == 1).then_some(self.0 >> 1)
    }

    /// The nanoseconds `ticks` counter ticks make. A count below zero, or a scale of no frequency,
    /// reads as time stood still, which the monotonic contract allows; a count past the `u64` of
    /// nanoseconds (584 years) wraps as the truncation of the wide quotient does.
    pub(crate) fn ns(self, ticks: i64) -> u64 {
        let Ok(ticks) = u64::try_from(ticks) else {
            return 0;
        };
        if self.0 & 1 == 1 {
            ticks.wrapping_mul(self.0 >> 1)
        } else {
            ticks_to_ns(ticks, self.0 >> 1)
        }
    }
}

/// The scale `kept` holds, made at the first reading from the frequency `frequency` asks the
/// host for and kept for every reading after, since a counter's frequency is fixed at boot: a
/// reading then asks the host for its count alone. Threads that make it at once store the same
/// word. A frequency of none is not kept, and is asked for again at the next reading.
#[inline]
pub(crate) fn kept_scale(kept: &AtomicU64, frequency: impl FnOnce() -> i64) -> Scale {
    let scale = Scale(kept.load(Ordering::Relaxed));
    if scale != Scale::NONE {
        return scale;
    }
    first_scale(kept, frequency)
}

/// `kept_scale` at the first reading, apart from the path every later reading takes.
#[cold]
#[inline(never)]
fn first_scale(kept: &AtomicU64, frequency: impl FnOnce() -> i64) -> Scale {
    let scale = Scale::of(frequency());
    kept.store(scale.0, Ordering::Relaxed);
    scale
}

/// The nanoseconds `ticks` counter ticks make at `per_second` ticks a second, `0` with no
/// frequency. Whole seconds and the remainder are scaled apart: the exact quotient of the 128-bit
/// product for any frequency up to `EXACT_UP_TO`, without the 128-bit division a 32-bit host
/// runs as a long loop. A count past the `u64` of nanoseconds wraps as that division's
/// truncation did.
fn ticks_to_ns(ticks: u64, per_second: u64) -> u64 {
    if per_second == 0 {
        return 0;
    }
    let whole = ticks / per_second;
    let part = ticks % per_second;
    whole
        .wrapping_mul(NANOS_PER_SECOND)
        .wrapping_add(part.saturating_mul(NANOS_PER_SECOND) / per_second)
}

/// The due time of a waiter's timer that is to end `left_ns` nanoseconds from now, in the hundreds of
/// nanoseconds `SetWaitableTimer` counts, below zero for a time from now: rounded up, so the wait
/// does not end before its deadline, and held to the farthest the timer counts.
pub(crate) fn due_in(left_ns: u64) -> i64 {
    -i64::try_from(left_ns.div_ceil(100)).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A wait's timer is due at the first hundred nanoseconds not before its deadline, whatever the
    /// wait's length: neither before it, nor a millisecond or a tick of the system's timer after it.
    /// Turned red by a due time rounded down, or up to a coarser unit.
    #[test]
    fn a_timer_is_due_at_the_first_hundred_nanoseconds_not_before_its_deadline() {
        for (left_ns, due) in [
            (1, -1),
            (100, -1),
            (101, -2),
            (300_000, -3_000),
            (2_000_001, -20_001),
            (1_300_000_000, -13_000_000),
            (u64::MAX, -184_467_440_737_095_517),
        ] {
            assert_eq!(due_in(left_ns), due, "{left_ns} ns left");
        }
    }

    /// The exact conversion: one 128-bit product and division.
    fn wide(ticks: i64, per_second: i64) -> u64 {
        (u128::from(ticks as u64) * u128::from(NANOS_PER_SECOND) / u128::from(per_second as u64))
            as u64
    }

    #[test]
    fn ticks_convert_as_the_wide_division_did_at_every_frequency_up_to_the_bound() {
        let frequencies = [
            1,
            3,
            1_193_182,
            3_579_545,
            10_000_000,
            999_999_999,
            1_000_000_000,
            2_399_999_999,
            3_000_000_007,
            EXACT_UP_TO as i64,
        ];
        let counts = [
            0,
            1,
            2,
            9_999_999,
            10_000_000,
            10_000_001,
            1 << 31,
            (1 << 32) - 1,
            1 << 32,
            // Ten years of a 10 MHz counter: the plain 64-bit product would overflow.
            10 * 365 * 24 * 3600 * 10_000_000,
            i64::MAX / 2,
            i64::MAX - 1,
            i64::MAX,
        ];
        for per_second in frequencies {
            let scale = Scale::of(per_second);
            for ticks in counts {
                for ticks in [ticks, ticks.saturating_add(per_second - 1)] {
                    assert_eq!(
                        scale.ns(ticks),
                        wide(ticks, per_second),
                        "{ticks} ticks at {per_second} a second"
                    );
                }
            }
        }
    }

    /// A frequency that divides a second evenly keeps the whole nanoseconds of a tick, so a reading
    /// is one multiplication; another keeps its frequency. Turned red by a `Scale::of` that keeps
    /// the frequency of every counter, the 10 MHz one of current Windows among them.
    #[test]
    fn a_frequency_that_divides_a_second_scales_a_reading_by_one_multiplication() {
        assert_eq!(Scale::of(10_000_000).whole_ns(), Some(100));
        assert_eq!(Scale::of(1_000_000_000).whole_ns(), Some(1));
        assert_eq!(Scale::of(1).whole_ns(), Some(NANOS_PER_SECOND));
        assert_eq!(Scale::of(3_579_545).whole_ns(), None);
        assert_eq!(Scale::of(3_000_000_007).whole_ns(), None);
        assert_eq!(Scale::of(i64::MAX).whole_ns(), None);
    }

    #[test]
    fn the_remainder_of_a_second_keeps_its_share() {
        // The 10 MHz counter of current Windows: a hundred nanoseconds a tick.
        assert_eq!(Scale::of(10_000_000).ns(1), 100);
        assert_eq!(Scale::of(10_000_000).ns(25_000_003), 2_500_000_300);
        // A frequency that does not divide a second evenly rounds the remainder's share down.
        assert_eq!(Scale::of(3).ns(1), 333_333_333);
        assert_eq!(Scale::of(3).ns(5), 1_666_666_666);
    }

    #[test]
    fn a_counter_without_a_frequency_or_below_zero_stands_still() {
        assert_eq!(Scale::of(0), Scale::NONE);
        assert_eq!(Scale::of(-1), Scale::NONE);
        assert_eq!(Scale::NONE.ns(1_000), 0);
        assert_eq!(Scale::of(10_000_000).ns(-1), 0);
        assert_eq!(Scale::of(3).ns(-1), 0);
    }

    /// The frequency is asked for at the first reading and kept: three readings ask once, and read
    /// as its scale. A host that reports none is asked again at each reading. Turned red by a
    /// `kept_scale` that asks at every reading (no store in `first_scale`, or a load that does not
    /// read the kept word), or by one that keeps a frequency of none.
    #[test]
    fn the_frequency_is_asked_for_at_the_first_reading_alone() {
        let kept = AtomicU64::new(0);
        let mut asked = 0;
        for _ in 0..3 {
            let scale = kept_scale(&kept, || {
                asked += 1;
                10_000_000
            });
            assert_eq!(scale.ns(7), 700);
        }
        assert_eq!(asked, 1, "the frequency is fixed at boot");

        let none = AtomicU64::new(0);
        let mut asked = 0;
        for _ in 0..2 {
            let scale = kept_scale(&none, || {
                asked += 1;
                0
            });
            assert_eq!(scale.ns(7), 0, "time stands still with no frequency");
        }
        assert_eq!(asked, 2, "no frequency is not kept");
    }
}
