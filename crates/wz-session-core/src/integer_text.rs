// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The decimal text of an integer read into the integer, as core's `FromStr` of its width reads
//! it: a sign or none, then digits alone, leading zeros taken, and a value past the width no
//! value. The one reader of every width in an image, over the digits an address's text is read by
//! ([`crate::address_text`]): core's is a body of its own for each width that reads one.

use crate::address_text::read_decimal;

/// The `u32` the whole of `text` writes, as `str::parse` reads one.
pub fn read_u32(text: &str) -> Option<u32> {
    u32::try_from(read_signed(text, false)?).ok()
}

/// The `i32` the whole of `text` writes, as `str::parse` reads one.
pub fn read_i32(text: &str) -> Option<i32> {
    i32::try_from(read_signed(text, true)?).ok()
}

/// The integer the whole of `text` writes, a `-` before it read where `signed`.
// Out of line: every width's reader calls it.
#[inline(never)]
fn read_signed(text: &str, signed: bool) -> Option<i64> {
    let (negative, digits) = match text.as_bytes() {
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
    use super::{read_i32, read_u32};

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
