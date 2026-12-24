// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The first characters of a text, read without reading the rest of it.
//!
//! A reader that shows the start of a long text has no use for its end, and
//! must not cut a character in two. What it does not read it does not judge:
//! the bytes past the prefix are not checked for being UTF-8, so a text whose
//! end is not one is refused by a reader of the whole and read by this one.

/// The longest text of whole characters in the first `max` bytes of `run`,
/// or all of `run` when it is no longer than that.
///
/// # Errors
///
/// The offset in `run` of the first byte that is not UTF-8, among the bytes
/// read. A character that `max` cuts is left out and is no error; one that
/// `run` itself ends inside is.
pub fn utf8_prefix(run: &[u8], max: usize) -> Result<&str, usize> {
    let (read, cut) = match run.get(..max) {
        Some(prefix) if prefix.len() < run.len() => (prefix, true),
        _ => (run, false),
    };
    match core::str::from_utf8(read) {
        Ok(text) => Ok(text),
        Err(e) if cut && e.error_len().is_none() => {
            let whole = read.get(..e.valid_up_to()).unwrap_or_default();
            core::str::from_utf8(whole).map_err(|e| e.valid_up_to())
        }
        Err(e) => Err(e.valid_up_to()),
    }
}

#[cfg(test)]
mod tests {
    use super::utf8_prefix;

    #[test]
    fn a_text_within_the_limit_is_read_whole_and_checked_whole() {
        assert_eq!(utf8_prefix(b"abc", 3), Ok("abc"));
        assert_eq!(utf8_prefix(b"abc", 9), Ok("abc"));
        assert_eq!(utf8_prefix(b"ab\xff", 9), Err(2));
        // The run itself ends inside a character: nothing was cut off it.
        assert_eq!(utf8_prefix(b"ab\xc3", 3), Err(2));
    }

    #[test]
    fn a_character_the_limit_cuts_is_left_out() {
        let text = "a\u{e9}\u{20ac}\u{1f600}".as_bytes();
        let kept: [&str; 11] = [
            "",
            "a",
            "a",
            "a\u{e9}",
            "a\u{e9}",
            "a\u{e9}",
            "a\u{e9}\u{20ac}",
            "a\u{e9}\u{20ac}",
            "a\u{e9}\u{20ac}",
            "a\u{e9}\u{20ac}",
            "a\u{e9}\u{20ac}\u{1f600}",
        ];
        for (max, want) in kept.iter().enumerate() {
            assert_eq!(utf8_prefix(text, max), Ok(*want), "at {max}");
        }
    }

    #[test]
    fn what_lies_past_the_limit_is_not_judged_and_what_lies_before_it_is() {
        assert_eq!(utf8_prefix(b"abc\xff", 3), Ok("abc"));
        assert_eq!(utf8_prefix(b"a\xffcd", 3), Err(1));
    }
}
