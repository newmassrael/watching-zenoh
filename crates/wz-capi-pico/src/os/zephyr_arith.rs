// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pure arithmetic of the image host layers: pico's `system/zephyr/system.c` clock rules over
//! the integers a `struct timespec` or a `struct timeval` holds, and its FreeRTOS rules over a count
//! of the kernel's ticks (`vendor/zenoh-pico/src/system/freertos/system.c` @
//! `return *instant > *epoch ? (*instant - *epoch) * portTICK_PERIOD_MS : 0;`), with no kernel in sight, so that a host build tests
//! what only an image runs (as `arith` is for the Windows layer).
//!
//! A reading is `(seconds, sub)`, where `sub` counts `sub_per_second` parts of a second: 1e9 for a
//! timespec's nanoseconds, 1e6 for a timeval's microseconds. Everything is computed in 64 bits,
//! where pico computes in a 32-bit `long` and overflows past 35 minutes of microseconds.

use super::Unit;

// The nanoseconds of a timespec, which only the Zephyr layer reads.
#[cfg(any(all(feature = "os-zephyr", not(feature = "os-host")), test))]
const NANOS_PER_SECOND: i64 = 1_000_000_000;

/// How many of `unit` make a second.
pub fn units_per_second(unit: Unit) -> i64 {
    match unit {
        Unit::Micro => 1_000_000,
        Unit::Milli => 1_000,
        Unit::Second => 1,
    }
}

/// The signed time from `then` to `now` in `unit`, saturating, truncated toward zero: a
/// sub-second difference of the other sign than the seconds borrows a second, so 1.9 s to 2.1 s is
/// no whole second, where pico's difference of the seconds alone reads one.
pub fn elapsed(now: (i64, i64), then: (i64, i64), sub_per_second: i64, unit: Unit) -> i64 {
    let per_second = units_per_second(unit);
    let secs = now.0.saturating_sub(then.0);
    let sub = now.1.saturating_sub(then.1);
    let (secs, sub) = if secs > 0 && sub < 0 {
        (secs.saturating_sub(1), sub.saturating_add(sub_per_second))
    } else if secs < 0 && sub > 0 {
        (secs.saturating_add(1), sub.saturating_sub(sub_per_second))
    } else {
        (secs, sub)
    };
    // A unit is never finer than the reading's parts, so the scale is one or more; a scale of
    // none would be a reading of no parts, which says nothing below a second.
    let scale = sub_per_second.checked_div(per_second).unwrap_or(0);
    let part = sub.checked_div(scale).unwrap_or(0);
    secs.saturating_mul(per_second).saturating_add(part)
}

/// A negative time as none, as pico's monotonic `zp_clock_elapsed_*_since` clamp it.
pub fn clamped(elapsed: i64) -> u64 {
    elapsed.max(0).unsigned_abs()
}

/// A timespec reading `(seconds, nanoseconds)` moved FORWARD by `duration` of `unit`, with pico's
/// one carry: the nanoseconds start below a second and gain less than one. A reading moved past
/// the largest seconds is the largest reading, its last nanosecond, never one moved back.
#[cfg(any(all(feature = "os-zephyr", not(feature = "os-host")), test))]
pub(crate) fn advance(reading: (i64, i64), unit: Unit, duration: u64) -> (i64, i64) {
    let per_second = units_per_second(unit).unsigned_abs();
    // `units_per_second` is one or more, so neither division refuses.
    let whole = duration.checked_div(per_second).unwrap_or(0);
    let left = duration.checked_rem(per_second).unwrap_or(0);
    let scale = NANOS_PER_SECOND
        .unsigned_abs()
        .checked_div(per_second)
        .unwrap_or(0);
    // What is left of a second, in nanoseconds: below a second, so it is an `i64`.
    let part = left.wrapping_mul(scale);
    // The reading's nanoseconds and `part` are each below a second, so their sum fits, and one
    // carry brings it back below a second.
    let mut nanos = reading.1.wrapping_add(part as i64);
    let mut carry = 0;
    if nanos >= NANOS_PER_SECOND {
        carry = 1;
        nanos = nanos.wrapping_sub(NANOS_PER_SECOND);
    }
    match reading
        .0
        .checked_add_unsigned(whole)
        .and_then(|secs| secs.checked_add(carry))
    {
        Some(secs) => (secs, nanos),
        None => (i64::MAX, NANOS_PER_SECOND.saturating_sub(1)),
    }
}

/// The ticks from `epoch` to `instant` of a counter at `hz`, in `unit`, truncated. The counter
/// wraps, so the distance is read modulo its width, and one past half of it is a reading before
/// `epoch`, which reads none, as pico's `zp_clock_elapsed_ms_since` clamps it; pico reads a
/// counter that wrapped between the two as none too.
#[cfg(any(
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    test
))]
pub(crate) fn ticks_elapsed(instant: u32, epoch: u32, hz: u32, unit: Unit) -> u64 {
    let ticks = instant.wrapping_sub(epoch);
    if ticks > u32::MAX / 2 {
        return 0;
    }
    // A tick count times the units of a second fits 64 bits (2^32 by 10^6).
    u64::from(ticks)
        .saturating_mul(units_per_second(unit).unsigned_abs())
        .checked_div(u64::from(hz))
        .unwrap_or(0)
}

/// The ticks of a counter at `hz` that `duration` of `unit` lasts, rounded up when `at_least`
/// (a sleep lasts no less than it is asked) and down otherwise (a deadline moved as pico's
/// `pdMS_TO_TICKS` moves it), and the most ticks a count holds past them.
#[cfg(any(
    all(
        feature = "os-lwip",
        not(any(feature = "os-host", feature = "os-zephyr"))
    ),
    test
))]
pub(crate) fn ticks_of(duration: u64, unit: Unit, hz: u32, at_least: bool) -> u32 {
    let scaled = u128::from(duration).saturating_mul(u128::from(hz));
    let per_second = u128::from(units_per_second(unit).unsigned_abs());
    let ticks = if at_least {
        scaled.div_ceil(per_second)
    } else {
        scaled.checked_div(per_second).unwrap_or(0)
    };
    u32::try_from(ticks).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NS: i64 = 1_000_000_000;
    const US: i64 = 1_000_000;

    #[test]
    fn a_timespec_difference_is_read_in_each_unit() {
        let then = (10, 250_000_000);
        let now = (11, 750_000_000);
        assert_eq!(elapsed(now, then, NS, Unit::Micro), 1_500_000);
        assert_eq!(elapsed(now, then, NS, Unit::Milli), 1_500);
        assert_eq!(elapsed(now, then, NS, Unit::Second), 1);
    }

    #[test]
    fn the_sub_second_part_borrows_from_the_seconds() {
        assert_eq!(
            elapsed((2, 100_000_000), (1, 900_000_000), NS, Unit::Milli),
            200
        );
        assert_eq!(
            elapsed((2, 100_000), (1, 900_000), US, Unit::Micro),
            200_000
        );
        assert_eq!(
            elapsed((2, 100_000_000), (1, 900_000_000), NS, Unit::Second),
            0,
            "1.9 s to 2.1 s"
        );
        assert_eq!(elapsed((1, 900_000), (2, 100_000), US, Unit::Second), 0);
    }

    #[test]
    fn a_reading_before_its_epoch_is_negative_and_clamps_to_none() {
        let back = elapsed((5, 0), (6, 0), NS, Unit::Milli);
        assert_eq!(back, -1_000);
        assert_eq!(clamped(back), 0);
        assert_eq!(clamped(1_234), 1_234);
    }

    #[test]
    fn a_difference_past_sixty_four_bits_saturates() {
        assert_eq!(elapsed((i64::MAX, 0), (0, 0), NS, Unit::Micro), i64::MAX);
    }

    #[test]
    fn a_timeval_is_read_in_microseconds() {
        assert_eq!(elapsed((10, 500_000), (9, 0), US, Unit::Milli), 1_500);
        assert_eq!(elapsed((10, 500_000), (9, 0), US, Unit::Micro), 1_500_000);
        assert_eq!(elapsed((10, 500_000), (9, 0), US, Unit::Second), 1);
    }

    #[test]
    fn advancing_carries_one_second_out_of_the_nanoseconds() {
        assert_eq!(
            advance((1, 999_000_000), Unit::Milli, 2),
            (2, 1_000_000),
            "999 ms and 2 ms carry into the next second"
        );
        assert_eq!(advance((0, 0), Unit::Milli, 1_500), (1, 500_000_000));
        assert_eq!(advance((0, 0), Unit::Micro, 2_000_001), (2, 1_000));
        assert_eq!(advance((5, 7), Unit::Second, 3), (8, 7));
    }

    /// A reading moved past the largest seconds, by the seconds or by the carry, is the largest
    /// reading. Turned red by a saturated seconds that keeps the reading's own nanoseconds.
    #[test]
    fn advancing_past_the_largest_seconds_saturates() {
        assert_eq!(
            advance((100, 5), Unit::Second, u64::MAX),
            (i64::MAX, NS - 1)
        );
        assert_eq!(
            advance((i64::MAX, 900_000_000), Unit::Milli, 200),
            (i64::MAX, NS - 1)
        );
        assert_eq!(advance((i64::MAX - 1, 7), Unit::Second, 1), (i64::MAX, 7));
    }

    /// A kernel's tick count is read in each unit at its rate. Turned red by a rate read as
    /// milliseconds whatever it is (pico's `portTICK_PERIOD_MS`, which a rate above 1 kHz makes 0).
    #[test]
    fn ticks_are_read_in_each_unit_at_their_rate() {
        assert_eq!(ticks_elapsed(2_500, 1_000, 1_000, Unit::Milli), 1_500);
        assert_eq!(ticks_elapsed(2_500, 1_000, 1_000, Unit::Micro), 1_500_000);
        assert_eq!(ticks_elapsed(2_500, 1_000, 1_000, Unit::Second), 1);
        assert_eq!(ticks_elapsed(30, 10, 10_000, Unit::Micro), 2_000);
        assert_eq!(ticks_elapsed(130, 10, 100, Unit::Milli), 1_200);
        assert_eq!(ticks_elapsed(1_034, 10, 1_024, Unit::Milli), 1_000);
        assert_eq!(ticks_elapsed(11, 10, 1_024, Unit::Micro), 976);
    }

    /// A time read over many ticks is out by less than a unit, whatever the rate: each reading is
    /// worked out of the whole count and none of the last reading's. Turned red by a tick's length
    /// rounded once and multiplied.
    #[test]
    fn no_error_gathers_over_ticks_at_a_rate_no_unit_divides() {
        for hz in [100_u32, 300, 1_024] {
            for seconds in [1_u32, 60, 86_400] {
                let ticks = hz * seconds;
                assert_eq!(
                    ticks_elapsed(ticks, 0, hz, Unit::Milli),
                    u64::from(seconds) * 1_000,
                    "{seconds} s at {hz} Hz"
                );
                assert_eq!(
                    ticks_of(u64::from(seconds) * 1_000, Unit::Milli, hz, true),
                    ticks,
                    "a sleep of {seconds} s at {hz} Hz"
                );
            }
        }
    }

    /// A count that wrapped between the two readings reads the ticks between them, and a reading
    /// before its epoch reads none. Turned red by a plain difference of the two.
    #[test]
    fn a_wrapped_tick_count_is_read_across_the_wrap_and_one_behind_as_none() {
        assert_eq!(ticks_elapsed(5, u32::MAX - 4, 1_000, Unit::Milli), 10);
        assert_eq!(ticks_elapsed(1_000, 2_000, 1_000, Unit::Milli), 0);
    }

    /// A sleep's ticks are rounded up, so no sleep is shorter than asked, and a deadline's down, as
    /// pico moves it; a duration past the count's ticks is the most it holds. Turned red by a sleep
    /// of less than a tick that sleeps none.
    #[test]
    fn a_sleep_rounds_its_ticks_up_and_a_deadline_down() {
        assert_eq!(ticks_of(1, Unit::Micro, 1_000, true), 1);
        assert_eq!(ticks_of(1, Unit::Micro, 1_000, false), 0);
        assert_eq!(ticks_of(1_500, Unit::Micro, 1_000, true), 2);
        assert_eq!(ticks_of(1_500, Unit::Micro, 1_000, false), 1);
        assert_eq!(ticks_of(3, Unit::Second, 100, true), 300);
        assert_eq!(ticks_of(0, Unit::Milli, 1_000, true), 0);
        assert_eq!(ticks_of(u64::MAX, Unit::Milli, 1_000, true), u32::MAX);
    }
}
