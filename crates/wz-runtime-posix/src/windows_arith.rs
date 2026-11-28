// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The pure arithmetic of the Windows host: a `FILETIME` as the time since the Unix epoch the
//! session core's wall clock reads.
//!
//! Plain integers the Win32 calls return, with no Win32 in sight, so a Linux build compiles and
//! tests the rules and a Windows build uses them: a rule checked only on a Windows runner would
//! be checked once, at the end.

/// 100 ns `FILETIME` intervals between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_EPOCH: u64 = 116_444_736_000_000_000;
/// 100 ns `FILETIME` intervals in a second.
const FILETIME_PER_SECOND: u64 = 10_000_000;

/// The seconds and nanoseconds since the Unix epoch of a `FILETIME` read as one 64-bit count of
/// 100 ns intervals since 1601: `None` for an instant before 1970, which a timestamp cannot carry
/// and which is refused rather than read as the epoch.
pub(crate) fn filetime_since_unix_epoch(intervals: u64) -> Option<(u64, u32)> {
    let since = intervals.checked_sub(FILETIME_UNIX_EPOCH)?;
    let secs = since / FILETIME_PER_SECOND;
    // Below 10^7 intervals of 100 ns, so below 10^9 nanoseconds and inside a `u32`.
    let nanos = ((since % FILETIME_PER_SECOND) * 100) as u32;
    Some((secs, nanos))
}

/// A `FILETIME`'s two 32-bit halves as the one count of 100 ns intervals they spell.
pub(crate) fn filetime_intervals(low: u32, high: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filetime_reads_as_the_time_since_the_unix_epoch() {
        assert_eq!(filetime_since_unix_epoch(FILETIME_UNIX_EPOCH), Some((0, 0)));
        // 1.5 s and 300 ns past the epoch.
        assert_eq!(
            filetime_since_unix_epoch(FILETIME_UNIX_EPOCH + 15_000_003),
            Some((1, 500_000_300))
        );
        // 2001-09-09T01:46:40Z, the Unix time 1_000_000_000.
        assert_eq!(
            filetime_since_unix_epoch(FILETIME_UNIX_EPOCH + 1_000_000_000 * FILETIME_PER_SECOND),
            Some((1_000_000_000, 0))
        );
    }

    #[test]
    fn a_filetime_before_1970_is_refused() {
        assert_eq!(filetime_since_unix_epoch(FILETIME_UNIX_EPOCH - 1), None);
        assert_eq!(filetime_since_unix_epoch(0), None);
    }

    #[test]
    fn the_two_halves_of_a_filetime_spell_one_count() {
        assert_eq!(filetime_intervals(0, 0), 0);
        assert_eq!(filetime_intervals(1, 0), 1);
        assert_eq!(filetime_intervals(0, 1), 1 << 32);
        assert_eq!(filetime_intervals(u32::MAX, u32::MAX), u64::MAX);
    }
}
