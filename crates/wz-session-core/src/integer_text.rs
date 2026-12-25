// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The decimal text of an integer read into the integer, as core's `FromStr` of its width reads
//! it: a sign or none, then digits alone, leading zeros taken, and a value past the width no
//! value. The one reader of every width in an image, over the digits an address's text is read by
//! ([`crate::address_text`]): core's is a body of its own for each width that reads one.

use crate::address_text::read_decimal;

/// The `u32` the whole of `text` writes, as `str::parse` reads one.
pub fn read_u32(text: &str) -> Option<u32> {
    u32::try_from(read_signed(text.as_bytes(), false)?).ok()
}

/// The `u32` the whole of `text` writes to C's `strtoul` in base 10: the white space of C's
/// `isspace` before it passed over, a sign taken, and no text after it zero, as `strtoul` answers
/// where it finds none. `None` for text `strtoul` would stop inside, whose rest it leaves unread,
/// and for a number the width does not hold.
pub fn read_c_u32(text: &str) -> Option<u32> {
    let mut text = text.as_bytes();
    while let [b' ' | b'\t'..=b'\r', rest @ ..] = text {
        text = rest;
    }
    if text.is_empty() {
        return Some(0);
    }
    u32::try_from(read_signed(text, true)?).ok()
}

/// The `i32` the whole of `text` writes, as `str::parse` reads one.
pub fn read_i32(text: &str) -> Option<i32> {
    i32::try_from(read_signed(text.as_bytes(), true)?).ok()
}

/// The integer the whole of `text` writes, a `-` before it read where `signed`.
// Out of line: every width's reader calls it.
#[inline(never)]
fn read_signed(text: &[u8], signed: bool) -> Option<i64> {
    let (negative, digits) = match text {
        [b'+', rest @ ..] => (false, rest),
        [b'-', rest @ ..] if signed => (true, rest),
        digits => (false, digits),
    };
    let magnitude = i64::try_from(read_decimal(digits)?).ok()?;
    Some(if negative {
        0i64.saturating_sub(magnitude)
    } else {
        magnitude
    })
}

#[cfg(test)]
mod tests {
    use super::{read_c_u32, read_i32, read_u32};

    /// A number is what `strtoul` makes of the whole text, and text it stops inside or a number
    /// past the width is none. Turned red by a reader that refuses no text or white space before
    /// the number, or takes the number a longer text begins with.
    #[test]
    fn a_number_is_read_where_strtoul_reads_the_whole_text() {
        for (text, number) in [
            ("", Some(0)),
            (" \t\n\u{b}\u{c}\r", Some(0)),
            ("250", Some(250)),
            (" \t\n\u{b}\u{c}\r250", Some(250)),
            ("+250", Some(250)),
            ("0250", Some(250)),
            ("-0", Some(0)),
            ("4294967295", Some(u32::MAX)),
            ("4294967296", None),
            ("99999999999999999999999999", None),
            ("-1", None),
            ("250ms", None),
            ("3x", None),
            ("0x10", None),
            ("1 2", None),
            ("250 ", None),
            ("ms", None),
            ("+", None),
            ("- 1", None),
            ("\u{a0}250", None),
        ] {
            assert_eq!(read_c_u32(text), number, "{text:?}");
        }
    }

    /// Each text is read as core's reader of the width reads it. Turned red by a reader that takes
    /// a sign its width has none of, a sign alone, a byte that is no digit, or a value past the
    /// width.
    #[test]
    fn an_integer_is_read_as_cores_reader_reads_it() {
        for text in [
            "",
            "+",
            "-",
            "0",
            "-0",
            "+0",
            "00",
            "7",
            "+7",
            "-7",
            "--7",
            "+-7",
            " 7",
            "7 ",
            "7x",
            "0x7",
            "1_000",
            "2147483647",
            "2147483648",
            "-2147483648",
            "-2147483649",
            "4294967295",
            "4294967296",
            "0000000000000000000000042",
            "18446744073709551615",
            "18446744073709551616",
            "99999999999999999999999999",
            "-99999999999999999999999999",
            "\u{0667}",
        ] {
            assert_eq!(read_u32(text), text.parse::<u32>().ok(), "{text:?}");
            assert_eq!(read_i32(text), text.parse::<i32>().ok(), "{text:?}");
        }
    }
}
