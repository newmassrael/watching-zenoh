// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pure arithmetic of the Windows host layer: pico's `system/windows/system.c`
//! rules over the integers the Win32 calls return, with no Win32 in sight.
//!
//! zenoh-pico's results here are `unsigned long`, which is 32 bits on Windows (LLP64),
//! so every result in this file is a `u32` and the Windows backend returns it as the
//! `c_ulong` it is. Keeping the rules in a file a Linux build compiles and tests is
//! the point: a rule written from the C source and checked only on a Windows runner
//! would be checked once, at the end.

use super::Unit;

/// 100 ns `FILETIME` ticks between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_EPOCH: i64 = 116_444_736_000_000_000;
const TICKS_PER_SECOND: i64 = 10_000_000;
const TICKS_PER_MILLI: i64 = 10_000;

/// The longest finite block `SleepConditionVariableSRW` is asked for. `INFINITE` is
/// `u32::MAX`, so a deadline about 49.7 days away would otherwise read as "never time
/// out": pico's `(DWORD)remaining` has that edge, and wz clamps just below it. The
/// condvar wait is the multi-threaded arm's, and so is this.
#[cfg(any(feature = "multi-thread", test))]
pub const MAX_FINITE_WAIT_MS: u32 = u32::MAX - 1;

/// How many of `unit` make a second.
pub fn units_per_second(unit: Unit) -> f64 {
    match unit {
        Unit::Micro => 1_000_000.0,
        Unit::Milli => 1_000.0,
        Unit::Second => 1.0,
    }
}

/// Elapsed `unit`s between two performance-counter readings, in pico's own
/// arithmetic: a double product and quotient, the whole part, and zero when the
/// interval is not positive (`system.c:268-304`). A zero `frequency` is "hardware
/// without a counter", which pico reports as 0.
pub fn ticks_elapsed(instant: i64, epoch: i64, frequency: i64, unit: Unit) -> u32 {
    if frequency == 0 {
        return 0;
    }
    let mut elapsed = instant.wrapping_sub(epoch) as f64 * units_per_second(unit);
    elapsed /= frequency as f64;
    if elapsed > 0.0 {
        // A float-to-int `as` saturates, where the C cast is undefined above range.
        elapsed as u32
    } else {
        0
    }
}

/// The counter ticks `duration` `unit`s make (`system.c:324-358`): a double product
/// over the units per second, truncated.
pub fn ticks_advance(duration: u32, frequency: i64, unit: Unit) -> i64 {
    (f64::from(duration) * frequency as f64 / units_per_second(unit)) as i64
}

/// The counter reading `reading` moved forward by `duration` `unit`s: the largest reading past
/// what an `i64` holds, never one moved back, as pico's wrapping `LARGE_INTEGER` addition would.
pub fn ticks_advanced(reading: i64, duration: u32, frequency: i64, unit: Unit) -> i64 {
    reading.saturating_add(ticks_advance(duration, frequency, unit))
}

/// The counter reading of `nanos` on a counter of `frequency` ticks a second, truncated: what
/// the clock of a model run, kept in nanoseconds, reads as on this host's counter. The product is
/// taken in 128 bits, so no reading of a run overflows it; past `i64::MAX` ticks it saturates.
#[cfg(any(feature = "model", test))]
pub(crate) fn ticks_of_nanos(nanos: u64, frequency: i64) -> i64 {
    let ticks = u128::from(nanos) * u128::from(frequency.unsigned_abs()) / 1_000_000_000;
    i64::try_from(ticks).unwrap_or(i64::MAX)
}

/// The milliseconds a wait until the counter reading `deadline` should block for,
/// given the reading `now` (`system.c:210-221`): the interval in milliseconds, zero
/// when `deadline` is not in the future, and never `INFINITE`.
#[cfg(any(feature = "multi-thread", test))]
pub fn remaining_millis(deadline: i64, now: i64, frequency: i64) -> u32 {
    let remaining = deadline.wrapping_sub(now) as f64 / frequency as f64 * 1000.0;
    if remaining > 0.0 {
        (remaining as u32).min(MAX_FINITE_WAIT_MS)
    } else {
        0
    }
}

/// The Unix seconds and the milliseconds of a `FILETIME`, which is what the CRT's
/// `ftime` reports as `time` and `millitm`.
pub fn unix_time_of_filetime(filetime: u64) -> (i64, u16) {
    let since_epoch = (filetime as i64).wrapping_sub(FILETIME_UNIX_EPOCH);
    (
        since_epoch.div_euclid(TICKS_PER_SECOND),
        (since_epoch.rem_euclid(TICKS_PER_SECOND) / TICKS_PER_MILLI) as u16,
    )
}

/// The `FILETIME` of whole Unix seconds, or `None` before 1601 or past what 64 bits
/// hold.
pub fn filetime_of_unix_secs(secs: i64) -> Option<u64> {
    let ticks = secs
        .checked_mul(TICKS_PER_SECOND)?
        .checked_add(FILETIME_UNIX_EPOCH)?;
    u64::try_from(ticks).ok()
}

/// Wall time as pico's `z_time_t` carries it for these rules: whole Unix seconds and
/// the milliseconds within the second.
pub type Stamp = (i64, u16);

/// The signed milliseconds from `then` to `now`, saturating.
fn wall_millis(now: Stamp, then: Stamp) -> i64 {
    now.0
        .saturating_sub(then.0)
        .saturating_mul(1000)
        .saturating_add(i64::from(now.1).saturating_sub(i64::from(then.1)))
}

/// `elapsed` as this host's 32-bit `unsigned long`: a negative interval is none and one past
/// the type's range its largest value. pico's arithmetic wraps in that type, so a
/// stamp in the future, as a clock the host set back leaves one, reads there as a huge
/// interval, which a timeout compares as long expired.
fn clamped_u32(elapsed: i64) -> u32 {
    u32::try_from(elapsed.max(0)).unwrap_or(u32::MAX)
}

/// Milliseconds elapsed on the wall clock (`system.c:377-383`), clamped (`clamped_u32`).
pub fn wall_elapsed_ms(now: Stamp, then: Stamp) -> u32 {
    clamped_u32(wall_millis(now, then))
}

/// Microseconds elapsed on the wall clock: the milliseconds times 1000 (`system.c:375`),
/// clamped.
pub fn wall_elapsed_us(now: Stamp, then: Stamp) -> u32 {
    clamped_u32(wall_millis(now, then).saturating_mul(1000))
}

/// Whole seconds elapsed on the wall clock (`system.c:385-391`), clamped: the interval's own,
/// so 1.9 s to 2.1 s is none, where pico's difference of the seconds alone reads one.
pub fn wall_elapsed_s(now: Stamp, then: Stamp) -> u32 {
    clamped_u32(wall_millis(now, then).checked_div(1000).unwrap_or(0))
}

/// How many bytes `%Y-%m-%dT%H:%M:%SZ` takes, terminator included: twenty characters
/// and the NUL.
pub const ISO_LOCAL_BYTES: usize = 21;

/// What `%Y-%m-%dT%H:%M:%SZ` renders, NUL-terminated. `None` when a field cannot be
/// written in the width the format gives it, which a real `SYSTEMTIME` never produces
/// below the year 10000.
pub fn format_iso(
    year: u16,
    month: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
) -> Option<[u8; ISO_LOCAL_BYTES]> {
    if year > 9999 || month > 99 || day > 99 || hour > 99 || minute > 99 || second > 99 {
        return None;
    }
    // Each field is below 100 here, so each digit is below ten.
    let two = |v: u16| {
        [
            b'0'.wrapping_add((v / 10) as u8),
            b'0'.wrapping_add((v % 10) as u8),
        ]
    };
    let (yh, yl) = (two(year / 100), two(year % 100));
    let (mo, d, h, mi, s) = (two(month), two(day), two(hour), two(minute), two(second));
    Some([
        yh[0], yh[1], yl[0], yl[1], b'-', mo[0], mo[1], b'-', d[0], d[1], b'T', h[0], h[1], b':',
        mi[0], mi[1], b':', s[0], s[1], b'Z', 0,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 10 MHz counter, which is what `QueryPerformanceFrequency` reports on current
    /// Windows hosts.
    const F: i64 = 10_000_000;

    /// A model run's nanoseconds read on the counter as the ticks they make, truncated, and read
    /// back by the elapsed rule as the interval they were. Turned red by a scale of the wrong
    /// direction, or a product taken in 64 bits that wraps for a long run.
    #[test]
    fn a_model_runs_nanoseconds_are_the_counters_ticks() {
        assert_eq!(ticks_of_nanos(1_500_000_000, F), 15_000_000);
        assert_eq!(ticks_of_nanos(99, F), 0, "below one tick is none");
        assert_eq!(
            ticks_elapsed(ticks_of_nanos(60_000_000, F), 0, F, Unit::Milli),
            60
        );
        assert_eq!(
            ticks_of_nanos(u64::MAX, F),
            i64::try_from(u128::from(u64::MAX) * 10_000_000 / 1_000_000_000).expect("in range")
        );
        assert_eq!(ticks_of_nanos(u64::MAX, i64::MAX), i64::MAX, "saturated");
        assert_eq!(ticks_of_nanos(1_000_000_000, 0), 0, "no counter");
    }

    #[test]
    fn elapsed_ticks_are_picos_floor_and_clamp() {
        // 1.5 s of ticks.
        assert_eq!(ticks_elapsed(15_000_000, 0, F, Unit::Milli), 1_500);
        assert_eq!(ticks_elapsed(15_000_000, 0, F, Unit::Micro), 1_500_000);
        assert_eq!(
            ticks_elapsed(15_000_000, 0, F, Unit::Second),
            1,
            "1.5 s truncates to 1, it does not round to 2"
        );
        // Backwards is clamped, not wrapped.
        assert_eq!(ticks_elapsed(0, 15_000_000, F, Unit::Milli), 0);
        assert_eq!(ticks_elapsed(7, 7, F, Unit::Micro), 0);
        // No counter: pico reports 0.
        assert_eq!(ticks_elapsed(15_000_000, 0, 0, Unit::Milli), 0);
        // Beyond what an `unsigned long` holds saturates instead of being undefined.
        assert_eq!(ticks_elapsed(i64::MAX, 0, F, Unit::Micro), u32::MAX);
    }

    #[test]
    fn advancing_by_a_duration_is_the_ticks_it_makes() {
        assert_eq!(ticks_advance(1_500, F, Unit::Milli), 15_000_000);
        assert_eq!(ticks_advance(2, F, Unit::Second), 20_000_000);
        assert_eq!(ticks_advance(2_500, F, Unit::Micro), 25_000);
        // A counter that is not a round number of ticks per microsecond truncates.
        assert_eq!(ticks_advance(3, 3_000_000, Unit::Second), 9_000_000);
        assert_eq!(ticks_advance(1, 3_000_000, Unit::Micro), 3);
        assert_eq!(ticks_advance(1, 1, Unit::Micro), 0);
    }

    /// A counter reading moved past the largest `i64` is the largest reading. Turned red by a
    /// wrapping add, which moves it to a negative one, far in the past.
    #[test]
    fn advancing_a_counter_past_its_range_saturates() {
        assert_eq!(ticks_advanced(5, 2, F, Unit::Second), 20_000_005);
        assert_eq!(ticks_advanced(i64::MAX - 5, 2, F, Unit::Second), i64::MAX);
    }

    #[test]
    fn a_condvar_deadline_becomes_a_finite_block_in_milliseconds() {
        assert_eq!(remaining_millis(1_500_000, 0, F), 150);
        // Not in the future: do not block.
        assert_eq!(remaining_millis(100, 100, F), 0);
        assert_eq!(remaining_millis(0, 1_500_000, F), 0);
        // Far enough away that the milliseconds would reach INFINITE: clamped below it.
        assert_eq!(remaining_millis(i64::MAX, 0, F), MAX_FINITE_WAIT_MS);
        assert_ne!(MAX_FINITE_WAIT_MS, u32::MAX, "INFINITE is u32::MAX");
    }

    #[test]
    fn a_filetime_is_the_unix_time_ftime_reports() {
        assert_eq!(unix_time_of_filetime(FILETIME_UNIX_EPOCH as u64), (0, 0));
        // 1.5 s after the epoch.
        let t = FILETIME_UNIX_EPOCH as u64 + 15_000_000;
        assert_eq!(unix_time_of_filetime(t), (1, 500));
        // The milliseconds drop the sub-millisecond ticks.
        assert_eq!(unix_time_of_filetime(t + 9_999), (1, 500));
        // Before 1970 the seconds are negative and the milliseconds still positive.
        assert_eq!(
            unix_time_of_filetime(FILETIME_UNIX_EPOCH as u64 - 5_000_000),
            (-1, 500)
        );
    }

    #[test]
    fn unix_seconds_round_trip_through_a_filetime() {
        for secs in [0_i64, 1, 1_790_000_000, -86_400] {
            let ft = filetime_of_unix_secs(secs).expect("representable");
            assert_eq!(unix_time_of_filetime(ft), (secs, 0));
        }
        assert_eq!(filetime_of_unix_secs(-12_000_000_000), None, "before 1601");
        assert_eq!(filetime_of_unix_secs(i64::MAX), None, "overflow");
    }

    #[test]
    fn wall_elapsed_follows_the_unsigned_long_arithmetic() {
        // 2 s and a negative millisecond difference: 1.35 s.
        let (now, then) = ((100, 250), (98, 900));
        assert_eq!(wall_elapsed_ms(now, then), 1_350);
        assert_eq!(wall_elapsed_us(now, then), 1_350_000);
        assert_eq!(wall_elapsed_s(now, then), 1, "the interval's whole seconds");
        assert_eq!(wall_elapsed_s((2, 100), (1, 900)), 0, "1.9 s to 2.1 s");
    }

    /// A stamp in the future reads as no time elapsed in every unit, and an interval past a
    /// 32-bit `unsigned long` as its largest value. Turned red by the wrapping arithmetic of
    /// that type, which reads the one as a huge interval and the other as a short one.
    #[test]
    fn a_wall_interval_is_clamped_to_the_unsigned_long() {
        let now = (100, 250);
        let future = (now.0 + 3_600, now.1);
        assert_eq!(wall_elapsed_s(now, future), 0);
        assert_eq!(wall_elapsed_ms(now, future), 0);
        assert_eq!(wall_elapsed_us(now, future), 0);
        assert_eq!(wall_elapsed_us((5_000, 0), (0, 0)), u32::MAX, "5e9 us");
        assert_eq!(wall_elapsed_ms((5_000_000, 0), (0, 0)), u32::MAX, "5e9 ms");
    }

    #[test]
    fn the_local_time_renders_as_pico_formats_it() {
        let out = format_iso(2026, 10, 3, 9, 5, 7).expect("in range");
        assert_eq!(&out[..20], b"2026-10-03T09:05:07Z");
        assert_eq!(out[20], 0, "NUL-terminated");
        assert_eq!(out.len(), ISO_LOCAL_BYTES);
        assert_eq!(format_iso(10_000, 1, 1, 0, 0, 0), None);
        assert_eq!(format_iso(2026, 100, 1, 0, 0, 0), None);
    }
}
