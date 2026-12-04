// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! zenoh-pico's reading of a `_time` selector, for the build that carries exactly zenoh-pico's
//! behaviour (the zenoh-pico preset): what its cache reads of a query's range and asks of each
//! sample's time (`vendor/zenoh-pico/src/utils/time_range.c` @
//! `bool _z_time_range_from_str(const char *str, size_t len, _z_time_range_t *range) {`), and
//! the seconds its subscriber writes in a history get's range ([`age_seconds_text`]).
//!
//! Its bounds are `now(<duration>)` alone, no RFC3339 instant; a duration is the number C's
//! `strtod` reads at the head of the text, scaled by the unit its LAST character names, so the
//! text after the number is not looked at unless the number is zero; and a range resolves against
//! the query's moment in NTP64 words, as zenoh-pico's does. wz's own builds read zenoh's whole
//! grammar instead ([`crate::time_range`]).

use wz_session_core::ascii_split::{split_once, AsciiSep};
use wz_session_core::text_out::{FixedText, TextOut as _};

/// The number at the head of a text as C's `strtod` reads it: its value, `0.0` when no number
/// heads it. A C library hands its own reader, as zenoh-pico reads with it.
pub type HeadRead = fn(&str) -> f64;

/// One end of a range: unbounded, or the query's moment moved by an offset in seconds, the end in
/// the range or the first instant past it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PicoBound {
    /// The range extends without limit in this direction.
    Unbounded,
    /// The end is part of the range.
    Inclusive(f64),
    /// The end is the first instant outside the range.
    Exclusive(f64),
}

/// A range as zenoh-pico reads it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PicoRange {
    /// The lower end.
    pub start: PicoBound,
    /// The upper end.
    pub end: PicoBound,
}

/// What separates a range's two bounds.
const RANGE_SEPARATOR: AsciiSep<2> = AsciiSep::new(*b"..");

/// What separates a range's start from its span.
const SPAN_SEPARATOR: AsciiSep<1> = AsciiSep::of_char(';');

/// The multiplier of each unit, zenoh-pico's (`include/zenoh-pico/utils/time_range.h`).
const U_TO_SECS: f64 = 0.000_001;
const MS_TO_SECS: f64 = 0.001;
const M_TO_SECS: f64 = 60.0;
const H_TO_SECS: f64 = 3_600.0;
const D_TO_SECS: f64 = 86_400.0;
const W_TO_SECS: f64 = 604_800.0;

/// A duration in seconds, as zenoh-pico's `_z_time_range_parse_duration` reads one: the unit is the
/// last character (`u`, `ms`, `s`, `m`, `h`, `d`, `w`, none for seconds), the number is what
/// `read` reads at the head of the text, and a number of zero is refused, as zenoh-pico refuses
/// one whose reader stopped before the end of its string, which no duration of a range reaches.
/// An infinite result is refused.
// Out of line: every bound and the `;` form's span read one, and a copy inlined in each is larger
// than the call.
#[inline(never)]
fn duration(text: &str, read: HeadRead) -> Option<f64> {
    let bytes = text.as_bytes();
    let (multiplier, len) = match bytes.last()? {
        b'u' => (U_TO_SECS, bytes.len() - 1),
        b's' if bytes.len() > 1 && bytes.get(bytes.len() - 2) == Some(&b'm') => {
            (MS_TO_SECS, bytes.len() - 2)
        }
        b's' => (1.0, bytes.len() - 1),
        b'm' => (M_TO_SECS, bytes.len() - 1),
        b'h' => (H_TO_SECS, bytes.len() - 1),
        b'd' => (D_TO_SECS, bytes.len() - 1),
        b'w' => (W_TO_SECS, bytes.len() - 1),
        _ => (1.0, bytes.len()),
    };
    if len == 0 {
        return None;
    }
    let value = read(text);
    if value == 0.0 {
        return None;
    }
    let value = value * multiplier;
    (!value.is_infinite()).then_some(value)
}

/// One bound, as zenoh-pico's `_z_time_range_parse_time_bound` reads it: empty is unbounded,
/// `now()` the moment itself and `now(<duration>)` the moment moved; anything else is refused.
// Out of line: a range reads a bound at three sites, and a copy inlined at each is larger than the
// call.
#[inline(never)]
fn bound(text: &str, inclusive: bool, read: HeadRead) -> Option<PicoBound> {
    if text.is_empty() {
        return Some(PicoBound::Unbounded);
    }
    let offset = match text.strip_prefix("now(")?.strip_suffix(')')? {
        "" => 0.0,
        offset => duration(offset, read)?,
    };
    Some(if inclusive {
        PicoBound::Inclusive(offset)
    } else {
        PicoBound::Exclusive(offset)
    })
}

/// The range `text` names, as zenoh-pico reads a `_time` value: `[a..b]` with each bracket
/// inclusive pointing in and exclusive pointing out, or `[a;d]`, a bounded start and a duration
/// after it. `None` for a value zenoh-pico refuses, which filters nothing.
// Out of line: the cache's answer is generic over its time filter, and the reading is one body
// whatever answer calls it.
#[inline(never)]
pub fn parse(text: &str, read: HeadRead) -> Option<PicoRange> {
    let bytes = text.as_bytes();
    if bytes.len() < 4 {
        return None;
    }
    let inclusive_start = match bytes.first()? {
        b'[' => true,
        b']' => false,
        _ => return None,
    };
    let inclusive_end = match bytes.last()? {
        b']' => true,
        b'[' => false,
        _ => return None,
    };
    // Both brackets are one byte, so the text between them is a text.
    let inner = text.get(1..text.len() - 1)?;
    if let Some((from, to)) = split_once(inner, RANGE_SEPARATOR) {
        let start = bound(from, inclusive_start, read)?;
        let end = bound(to, inclusive_end, read)?;
        return Some(PicoRange { start, end });
    }
    let (from, span) = split_once(inner, SPAN_SEPARATOR)?;
    let start = bound(from, inclusive_start, read)?;
    let (PicoBound::Inclusive(from) | PicoBound::Exclusive(from)) = start else {
        return None;
    };
    let span = duration(span, read)?;
    let end = if inclusive_end {
        PicoBound::Inclusive(from + span)
    } else {
        PicoBound::Exclusive(from + span)
    };
    Some(PicoRange { start, end })
}

/// `base` moved by `offset` seconds in NTP64 words, as zenoh-pico's
/// `_z_time_range_resolve_offset` moves it: whole seconds and the fraction rounded to the nearest
/// 2^-32 of a second, wrapping as its unsigned arithmetic does.
// Out of line: a range resolves its two ends through it, and a copy inlined at each is larger than
// the call.
#[inline(never)]
pub fn resolve(base: u64, offset: f64) -> u64 {
    if offset == 0.0 {
        return base;
    }
    let magnitude = if offset < 0.0 { -offset } else { offset };
    // A conversion out of range saturates here where C's is undefined; a range resolved there
    // names no instant a sample has.
    let seconds = magnitude as u32;
    let fraction = magnitude - f64::from(seconds);
    let fraction = (fraction * 4_294_967_296.0 + 0.5) as u32;
    let moved = (u64::from(seconds) << 32) | u64::from(fraction);
    if offset < 0.0 {
        base.wrapping_sub(moved)
    } else {
        base.wrapping_add(moved)
    }
}

/// One end of a range resolved at a query's moment: unbounded, or an NTP64 word in the range or
/// the first one past it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResolvedBound {
    /// The range extends without limit in this direction.
    Unbounded,
    /// The end is part of the range.
    Inclusive(u64),
    /// The end is the first instant outside the range.
    Exclusive(u64),
}

/// A range resolved at a query's moment, what each sample's time is compared with: its offsets are
/// resolved once for the query and not once for each sample, which is the answer zenoh-pico's
/// `_z_time_range_contains_at_time` gives for every sample of one query, as it resolves at the
/// one moment the query was read at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedRange {
    /// The lower end.
    pub start: ResolvedBound,
    /// The upper end.
    pub end: ResolvedBound,
}

impl PicoBound {
    /// The end resolved at `now`, an NTP64 word.
    fn resolve_at(self, now: u64) -> ResolvedBound {
        match self {
            PicoBound::Unbounded => ResolvedBound::Unbounded,
            PicoBound::Inclusive(offset) => ResolvedBound::Inclusive(resolve(now, offset)),
            PicoBound::Exclusive(offset) => ResolvedBound::Exclusive(resolve(now, offset)),
        }
    }
}

impl PicoRange {
    /// Whether the range filters anything: a range unbounded at both ends is no filter, as
    /// zenoh-pico's cache asks no sample of it.
    pub fn filters(&self) -> bool {
        self.start != PicoBound::Unbounded || self.end != PicoBound::Unbounded
    }

    /// The range resolved at `now`, an NTP64 word.
    pub fn resolve_at(&self, now: u64) -> ResolvedRange {
        ResolvedRange {
            start: self.start.resolve_at(now),
            end: self.end.resolve_at(now),
        }
    }
}

impl ResolvedRange {
    /// Whether a sample stamped `sample`, an NTP64 word, lies in the range.
    pub fn contains(&self, sample: u64) -> bool {
        let start_holds = match self.start {
            ResolvedBound::Unbounded => true,
            ResolvedBound::Inclusive(word) => word <= sample,
            ResolvedBound::Exclusive(word) => word < sample,
        };
        start_holds
            && match self.end {
                ResolvedBound::Unbounded => true,
                ResolvedBound::Inclusive(word) => word >= sample,
                ResolvedBound::Exclusive(word) => word > sample,
            }
    }
}

/// The number at the head of `text` as a decimal reader of the C library reads it, read by core:
/// an optional sign, digits with an optional fraction, and an optional exponent; `0.0` when no
/// number heads it. For a build whose C library's own reader is not named.
pub fn core_head(text: &str) -> f64 {
    let bytes = text.as_bytes();
    let digits_from = |mut at: usize| {
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
        at
    };
    let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let int_end = digits_from(end);
    let mut seen_digit = int_end > end;
    end = int_end;
    if bytes.get(end) == Some(&b'.') {
        let frac_end = digits_from(end + 1);
        seen_digit |= frac_end > end + 1;
        end = frac_end;
    }
    if !seen_digit {
        return 0.0;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        let exp_end = digits_from(end + 1 + sign);
        if exp_end > end + 1 + sign {
            end = exp_end;
        }
    }
    text.get(..end)
        .and_then(|head| head.parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// The places `%.17f` prints after the point.
const PLACES: u32 = 17;

/// The most bytes [`age_seconds_text`] writes: a `u64`'s twenty digits, the point and the places.
pub const AGE_SECONDS_BYTES: usize = 20 + 1 + PLACES as usize;

/// `ms` milliseconds as zenoh-pico's subscriber writes them in its history get's `_time`: the
/// `double` `ms * 0.001` printed `%.17f`, then its trailing zeros and a bare point left out
/// (`vendor/zenoh-pico/src/api/advanced_subscriber.c` @
/// `double max_age_s = (double)max_age_ms * _Z_TIME_RANGE_MS_TO_SECS;`,
/// `vendor/zenoh-pico/src/utils/time_range.c` @
/// `int len = snprintf(&buf[pos], buf_len - pos, "%.17f", bound->now_offset);`), so 100 ms is
/// `0.10000000000000001`. The places are the `double`'s exact value rounded to nearest, ties to
/// even, as a C library that prints a `double` exactly rounds it; they are worked out from its
/// bits, so no formatter of core's is linked and no C library's is asked.
// Out of line: a contract's arm is a body of its own, which an image of the other contract alone
// does not link (`AdvancedContract::linked`) and the cost gate reads by name.
#[inline(never)]
pub fn age_seconds_text(ms: u64) -> FixedText<AGE_SECONDS_BYTES> {
    const SCALE: u128 = 10u128.pow(PLACES);
    // As C converts the `uint64_t`: to the nearest `double`.
    let seconds = ms as f64 * MS_TO_SECS;
    let bits = seconds.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    let fraction_bits = bits & ((1 << 52) - 1);
    // The value is `mantissa * 2^exponent`; a subnormal has no implied leading one.
    let (mantissa, exponent) = if biased == 0 {
        (fraction_bits, -1074)
    } else {
        (fraction_bits | 1 << 52, biased - 1075)
    };
    let (mut whole, mut places) = if exponent >= 0 {
        // At most 2^64 ms of seconds is under 2^54, so the shift is of a bit or two.
        (u128::from(mantissa) << exponent, 0)
    } else {
        let shift = exponent.unsigned_abs();
        let (whole, part) = if shift < 64 {
            (mantissa >> shift, mantissa & ((1 << shift) - 1))
        } else {
            (0, mantissa)
        };
        // `part` is under 2^53 and the scale under 2^57, so the product fits.
        let scaled = u128::from(part) * SCALE;
        let places = if shift < 128 {
            let kept = scaled >> shift;
            let dropped = scaled & ((1 << shift) - 1);
            let half = 1u128 << (shift - 1);
            let up = dropped > half || (dropped == half && kept & 1 == 1);
            kept + u128::from(up)
        } else {
            // The scaled value is under 2^110 and this shifts it by 128 or more: under a half.
            0
        };
        (u128::from(whole), places)
    };
    if places == SCALE {
        whole += 1;
        places = 0;
    }
    let mut text = FixedText::new();
    text.push_u64(u64::try_from(whole).unwrap_or(u64::MAX));
    if places != 0 {
        // The seventeen places with their leading zeros, the trailing ones left out.
        let mut digits = [b'0'; PLACES as usize];
        let mut rest = u64::try_from(places).unwrap_or(0);
        for digit in digits.iter_mut().rev() {
            *digit = b'0' + (rest % 10) as u8;
            rest /= 10;
        }
        let shown = digits
            .iter()
            .rposition(|&digit| digit != b'0')
            .map_or(0, |last| last + 1);
        text.push_str(".");
        text.push_str(
            core::str::from_utf8(digits.get(..shown).unwrap_or_default()).unwrap_or_default(),
        );
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The seconds written for an age are what `%.17f` prints for `ms * 0.001`, trimmed: the
    /// values below are a C library's exact printing of each `double`. Turned red by the age
    /// written as the decimal of the milliseconds (`0.1` for 100 ms), by places cut instead of
    /// rounded (`1234.56700000000000727`), or by trailing zeros or a bare point kept.
    #[test]
    fn an_age_is_written_as_zenoh_picos_printf_writes_it() {
        for (ms, seconds) in [
            (1u64, "0.001"),
            (7, "0.007"),
            (100, "0.10000000000000001"),
            (123, "0.123"),
            (999, "0.999"),
            (1_000, "1"),
            (1_500, "1.5"),
            (59_999, "59.99900000000000233"),
            (1_234_567, "1234.56700000000000728"),
            (86_400_000, "86400"),
            (u64::MAX, "18446744073709552"),
        ] {
            assert_eq!(age_seconds_text(ms).prefix(), seconds, "{ms} ms");
        }
        assert!(
            !age_seconds_text(u64::MAX).overflowed(),
            "the longest age fits the text"
        );
    }

    const SEC: u64 = 1 << 32;

    /// zenoh-pico's forms: `now()` and `now(<duration>)` bounds, the units by their last
    /// character, the `;` form, and the brackets' inclusion.
    ///
    /// # Control
    ///
    /// Reading the unit from the first character after the number (`10ms` as minutes) reds the
    /// second assertion; admitting an RFC3339 bound reds the refusals.
    #[test]
    fn a_range_is_read_as_zenoh_pico_reads_it() {
        let read = |t: &str| parse(t, core_head);
        assert_eq!(
            read("[now(-10s)..now()]"),
            Some(PicoRange {
                start: PicoBound::Inclusive(-10.0),
                end: PicoBound::Inclusive(0.0),
            })
        );
        assert_eq!(
            read("]now(-10ms)..["),
            Some(PicoRange {
                start: PicoBound::Exclusive(-10.0 * MS_TO_SECS),
                end: PicoBound::Unbounded,
            })
        );
        assert_eq!(
            read("[now(-1h);30m["),
            Some(PicoRange {
                start: PicoBound::Inclusive(-3_600.0),
                end: PicoBound::Exclusive(-1_800.0),
            })
        );
        assert_eq!(
            read("[..now(2w)]").map(|r| r.end),
            Some(PicoBound::Inclusive(1_209_600.0))
        );
        for refused in [
            "[2022-06-30T01:02:03Z..]",
            "[now(0s)..]",
            "[now(s)..]",
            "[now(-1h)]",
            "[..;1h]",
            "(..)",
            "[.]",
        ] {
            assert_eq!(read(refused), None, "{refused}");
        }
    }

    /// The number is what the reader reads at the head of the duration: text after it that names
    /// no unit is not looked at, as zenoh-pico's `strtod` leaves it.
    ///
    /// # Control
    ///
    /// Refusing a duration with text after its number reds the assertion.
    #[test]
    fn text_after_the_number_is_left_unread() {
        assert_eq!(
            parse("[now(-5x)..]", core_head).map(|r| r.start),
            Some(PicoBound::Inclusive(-5.0))
        );
        assert_eq!(core_head("1.5e3s"), 1_500.0);
        assert_eq!(core_head("-.5"), -0.5);
        assert_eq!(core_head("x"), 0.0);
    }

    /// A range resolves at the query's moment in NTP64 words and holds the samples between its
    /// ends, each end in or out as its bracket says; unbounded at both ends it filters nothing.
    ///
    /// # Control
    ///
    /// Comparing an exclusive end as an inclusive one reds the edge assertions.
    #[test]
    fn membership_is_read_in_ntp64_words_at_the_querys_moment() {
        let now = 1_000 * SEC;
        let range = parse("[now(-10s)..now()[", core_head).unwrap();
        let resolved = range.resolve_at(now);
        assert_eq!(
            resolved,
            ResolvedRange {
                start: ResolvedBound::Inclusive(990 * SEC),
                end: ResolvedBound::Exclusive(1_000 * SEC),
            }
        );
        assert!(resolved.contains(990 * SEC));
        assert!(resolved.contains(999 * SEC));
        assert!(!resolved.contains(989 * SEC));
        assert!(!resolved.contains(1_000 * SEC), "the end is outside");
        assert_eq!(resolve(now, -0.5), now - SEC / 2);
        assert_eq!(resolve(now, 0.0), now);
        assert!(!parse("[..]", core_head).unwrap().filters());
        assert!(range.filters());
    }

    /// Each bound of a range is read from its own text, in both forms, with its own unit, and the
    /// `;` form's span is read as a duration added to the start, not as a bound.
    ///
    /// # Control
    ///
    /// A `bound` handed the other side's text reds the `..` assertions; reading the span as a
    /// bound (`now(..)` required) reds the `;` assertion.
    #[test]
    fn each_bound_of_a_range_reads_its_own_text() {
        assert_eq!(
            parse("[now(-2h)..now(-30m)]", core_head),
            Some(PicoRange {
                start: PicoBound::Inclusive(-7_200.0),
                end: PicoBound::Inclusive(-1_800.0),
            })
        );
        assert_eq!(
            parse("[now(1d)..now(2d)[", core_head),
            Some(PicoRange {
                start: PicoBound::Inclusive(86_400.0),
                end: PicoBound::Exclusive(172_800.0),
            })
        );
        assert_eq!(
            parse("]now(-90s);30s]", core_head),
            Some(PicoRange {
                start: PicoBound::Exclusive(-90.0),
                end: PicoBound::Inclusive(-60.0),
            })
        );
    }

    /// Each end of a resolved range moves the query's moment by its own offset, the fraction kept
    /// and a negative offset moving it back.
    ///
    /// # Control
    ///
    /// Dropping the fraction in `resolve` reds the quarter-second assertions; moving a negative
    /// offset forward reds the start.
    #[test]
    fn a_resolved_end_moves_by_its_own_offset() {
        let now = 1_000 * SEC;
        assert_eq!(resolve(now, 1.25), now + SEC + SEC / 4);
        assert_eq!(resolve(now, -1.25), now - SEC - SEC / 4);
        assert_eq!(
            parse("[now(-2s)..now(3s)]", core_head)
                .unwrap()
                .resolve_at(now),
            ResolvedRange {
                start: ResolvedBound::Inclusive(now - 2 * SEC),
                end: ResolvedBound::Inclusive(now + 3 * SEC),
            }
        );
    }
}
