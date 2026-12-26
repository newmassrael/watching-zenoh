// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Where the words another file quotes from a requirement stand in the requirement's text.
//!
//! A requirement's text is written once, and what a purpose asks of it, or what nothing asks, is
//! said by quoting it. A quote is some words as the text has them, or the words a longer part
//! begins and ends with, with ` ... ` for what is between.

use std::ops::Range;

/// What stands in a quote for the words it leaves out.
const LEFT_OUT: &str = " ... ";

/// `text` with one space where it has any run of white space.
pub(crate) fn plain(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of `text`, which is [`plain`], that `quote` quotes, or why it quotes none.
pub(crate) fn find(text: &str, quote: &str) -> Result<Range<usize>, &'static str> {
    let quote = plain(quote);
    let mut parts = quote.split(LEFT_OUT);
    let begins = once(text, 0, parts.next().unwrap_or_default())?;
    let Some(last) = parts.next() else {
        return Ok(begins);
    };
    if parts.next().is_some() {
        return Err("the quote leaves words out twice");
    }
    let ends = once(text, begins.end, last)?;
    Ok(begins.start..ends.end)
}

/// The one place at or after `from` where `text` has `words`, no word of them cut.
fn once(text: &str, from: usize, words: &str) -> Result<Range<usize>, &'static str> {
    if words.is_empty() {
        return Err("the quote has no words");
    }
    let cuts = |at: usize| {
        let before = text[..at].chars().next_back();
        let after = text[at..].chars().next();
        [before, after]
            .iter()
            .all(|of| of.is_some_and(char::is_alphanumeric))
    };
    let mut places = text[from..]
        .match_indices(words)
        .map(|(at, _)| from + at..from + at + words.len())
        .filter(|place| !cuts(place.start) && !cuts(place.end));
    match (places.next(), places.next()) {
        (Some(place), None) => Ok(place),
        (None, _) => Err("the requirement does not have the words"),
        (Some(_), Some(_)) => Err("the requirement has the words more than once"),
    }
}

/// Whether two parts of one text have a byte in common.
pub(crate) fn overlap(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Init is id 0x1, Open is id 0x10. A unit has no body, and Open has one.";

    #[test]
    fn a_quote_is_found_where_the_text_has_its_words() {
        for (quote, part) in [
            ("Init is id", "Init is id"),
            (
                "Init\n  is ... no body,",
                "Init is id 0x1, Open is id 0x10. A unit has no body,",
            ),
            ("id 0x1, ... id 0x10.", "id 0x1, Open is id 0x10."),
            ("A unit ... Open", "A unit has no body, and Open"),
        ] {
            assert_eq!(find(TEXT, quote).map(|at| &TEXT[at]), Ok(part), "{quote}");
        }
        assert_eq!(plain(" one\n two  three "), "one two three");
    }

    #[test]
    fn a_word_is_not_cut() {
        assert_eq!(find(TEXT, "0x1"), Ok(11..14));
        assert_eq!(
            find(TEXT, "ni"),
            Err("the requirement does not have the words")
        );
    }

    #[test]
    fn a_quote_of_no_one_part_is_refused() {
        for (quote, why) in [
            (" ", "the quote has no words"),
            ("Init ... ", "the requirement does not have the words"),
            ("Close", "the requirement does not have the words"),
            ("Open", "the requirement has the words more than once"),
            (
                "Init ... Open",
                "the requirement has the words more than once",
            ),
            (
                "no body ... A unit",
                "the requirement does not have the words",
            ),
            (
                "Init ... Open is ... body",
                "the quote leaves words out twice",
            ),
        ] {
            assert_eq!(find(TEXT, quote), Err(why), "{quote}");
        }
    }

    #[test]
    fn parts_that_touch_have_nothing_in_common() {
        assert!(overlap(&(0..3), &(2..5)));
        assert!(overlap(&(2..3), &(0..5)));
        assert!(!overlap(&(0..3), &(3..5)));
    }
}
