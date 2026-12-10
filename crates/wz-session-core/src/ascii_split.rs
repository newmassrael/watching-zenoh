// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Text cut at separators of ASCII bytes, by their bytes.
//!
//! A separator of the wire's grammars (`;`, `=`, `/`, `..`) is ASCII, and an ASCII byte of
//! UTF-8 text is a whole character, so the place a byte scan finds it is a character's boundary and
//! the text on each side of it is text. `str`'s own patterns search by character: the searchers a
//! `char` and a `&str` pattern take carry the text's general case (a separator of several bytes,
//! a cut that may fall inside a character) and a panic for a slice off a character's boundary.
//! The cuts here are checked ones (`split_at_checked`, `str::get`), which at a place a byte scan
//! found always succeed, so no panic path is left and no searcher is linked.

/// A separator of `N` ASCII bytes: a const of the grammar that names it, so a separator that is
/// not ASCII, or is empty, stops the build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsciiSep<const N: usize>([u8; N]);

impl<const N: usize> AsciiSep<N> {
    /// The separator of `bytes`, evaluated where a const is made.
    ///
    /// # Panics
    /// When `bytes` is empty or holds a byte past ASCII, which in a const is a build error.
    pub const fn new(bytes: [u8; N]) -> Self {
        assert!(N > 0, "a separator holds a byte");
        let mut rest = bytes.as_slice();
        while let [byte, tail @ ..] = rest {
            assert!(byte.is_ascii(), "a separator is ASCII");
            rest = tail;
        }
        Self(bytes)
    }
}

impl AsciiSep<1> {
    /// The separator of the one character `separator`, evaluated where a const is made.
    ///
    /// # Panics
    /// When `separator` is past ASCII, which in a const is a build error.
    pub const fn of_char(separator: char) -> Self {
        assert!(separator.is_ascii(), "a separator is ASCII");
        Self::new([separator as u8])
    }
}

/// `text` cut at the first `separator` into what lies before it and what lies after it, the
/// separator in neither; `None` when `text` holds none.
pub fn split_once<const N: usize>(text: &str, separator: AsciiSep<N>) -> Option<(&str, &str)> {
    let at = text
        .as_bytes()
        .windows(N)
        .position(|window| *window == separator.0)?;
    let (before, rest) = text.split_at_checked(at)?;
    Some((before, rest.get(N..)?))
}

/// The pieces of `text` between its `separator`s, in order, as `str::split` yields them: one
/// piece for a text that holds none, and an empty piece on each side of a separator at either end
/// or between two that touch.
pub fn split<const N: usize>(text: &str, separator: AsciiSep<N>) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    core::iter::from_fn(move || {
        let current = rest?;
        match split_once(current, separator) {
            Some((piece, after)) => {
                rest = Some(after);
                Some(piece)
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

/// `text` cut at the last `separator` into what lies before it and what lies after it, the
/// separator in neither; `None` when `text` holds none.
pub fn rsplit_once<const N: usize>(text: &str, separator: AsciiSep<N>) -> Option<(&str, &str)> {
    let at = text
        .as_bytes()
        .windows(N)
        .rposition(|window| *window == separator.0)?;
    let (before, rest) = text.split_at_checked(at)?;
    Some((before, rest.get(N..)?))
}

/// The pieces of `text` between its `separator`s, from its end, as `str::rsplit` yields them:
/// [`split`]'s pieces in the reverse order.
pub fn rsplit<const N: usize>(text: &str, separator: AsciiSep<N>) -> impl Iterator<Item = &str> {
    let mut rest = Some(text);
    core::iter::from_fn(move || {
        let current = rest?;
        match rsplit_once(current, separator) {
            Some((before, piece)) => {
                rest = Some(before);
                Some(piece)
            }
            None => {
                rest = None;
                Some(current)
            }
        }
    })
}

#[cfg(all(test, feature = "alloc"))]
mod tests {
    use super::*;
    use alloc::vec::Vec;

    const SEMI: AsciiSep<1> = AsciiSep::of_char(';');
    const DOTS: AsciiSep<2> = AsciiSep::new(*b"..");

    /// A cut is the one `str::split_once` makes, for a separator of one byte and of two, around
    /// text that is not ASCII. Turned red by a cut that keeps the separator on either side, or
    /// cuts at its last match.
    #[test]
    fn a_cut_is_the_one_str_makes() {
        for text in ["a;b", ";", "a;", ";b", "a;b;c", "", "ab", "é;ü", "ü"] {
            assert_eq!(split_once(text, SEMI), text.split_once(';'), "{text:?}");
        }
        for text in [
            "1..2", "..", "1..", "..2", "1...2", "1.2", "", "é..ü", "1..2..3",
        ] {
            assert_eq!(split_once(text, DOTS), text.split_once(".."), "{text:?}");
        }
    }

    /// The pieces are the ones `str::split` yields, the empty ones at either end and between two
    /// separators included. Turned red by a split that drops an empty piece or the last one.
    #[test]
    fn the_pieces_are_the_ones_str_yields() {
        for text in ["a;b;c", "", ";", ";;", "a;", ";a", "a", "é;;ü;"] {
            let ours: Vec<&str> = split(text, SEMI).collect();
            let strs: Vec<&str> = text.split(';').collect();
            assert_eq!(ours, strs, "{text:?}");
        }
    }

    /// A cut from the end is the one `str::rsplit_once` makes, and the pieces from the end the
    /// ones `str::rsplit` yields, for a separator of one byte and of two. Turned red by a cut at
    /// the first match, or pieces that drop an empty one or the first.
    #[test]
    fn the_cuts_from_the_end_are_the_ones_str_makes() {
        for text in ["a;b", ";", "a;", ";b", "a;b;c", "", "ab", "é;ü", "ü"] {
            assert_eq!(rsplit_once(text, SEMI), text.rsplit_once(';'), "{text:?}");
        }
        for text in ["1..2", "..", "1...2", "1..2..3", "é..ü", ""] {
            assert_eq!(rsplit_once(text, DOTS), text.rsplit_once(".."), "{text:?}");
        }
        for text in ["a;b;c", "", ";", ";;", "a;", ";a", "a", "é;;ü;"] {
            let ours: Vec<&str> = rsplit(text, SEMI).collect();
            let strs: Vec<&str> = text.rsplit(';').collect();
            assert_eq!(ours, strs, "{text:?}");
        }
    }
}
