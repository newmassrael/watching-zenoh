// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! How much of one value a document writes.
//!
//! # Why the limit is given to the decoder
//!
//! A message can carry one field of two megabytes beside ten of four bytes, and
//! a reader that lists messages wants the ten and the start of the one. Cutting
//! the written text would cost the whole of it first: a copy, a base64 or an
//! escape of every byte, the check that every byte is UTF-8, the digest of the
//! row. So the limit goes to the decoder, which keeps the first bytes of a value
//! and steps over the rest by the length its format wrote before it.
//!
//! # What is limited
//!
//! A string and a byte string, the two values whose size a sender chooses. Every
//! other value has a bounded text, and a container is its members, each held to
//! the limit by itself.
//!
//! # What a cut value says
//!
//! A value read under a limit carries its size ([`ValueSize`]): how long it is
//! whole, and whether what is written is less than that. A cut string ends at a
//! character. What was not read was not judged: a protobuf, CBOR or CDR string
//! that stops being UTF-8 past the limit is read and not refused.
//!
//! # What the limit does not save
//!
//! A format that does not write a length before a value has to be read to find
//! where the value ends: a JSON string, a `wstring` (whose length in UTF-8 no
//! count states), and the text of a protobuf field no schema names, which is
//! told from a nested message by its bytes. These are read through and not
//! copied.

use core::num::NonZeroUsize;

use wz_session_core::utf8_prefix::utf8_prefix;

/// The most bytes written of one string or byte string, or no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ValueLimit(Option<NonZeroUsize>);

/// The size of a value read under a [`ValueLimit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValueSize {
    /// How many bytes the whole value has: a byte string's own, a string's in
    /// UTF-8.
    pub whole_bytes: u64,
    /// Whether what was kept is less than the whole.
    pub cut: bool,
}

impl ValueLimit {
    /// No limit: every value is written whole.
    pub const NONE: Self = Self(None);

    /// At most `max` bytes of a value, and `0` for no limit.
    pub fn at_most(max: u64) -> Self {
        Self(NonZeroUsize::new(
            usize::try_from(max).unwrap_or(usize::MAX),
        ))
    }

    /// Whether there is a limit.
    pub fn is_set(self) -> bool {
        self.0.is_some()
    }

    /// The limit in bytes, `None` for none.
    pub fn max(self) -> Option<usize> {
        self.0.map(NonZeroUsize::get)
    }

    /// The size of a value of `whole` bytes of which `kept` were kept, which is
    /// said only under a limit.
    pub(crate) fn size(self, whole: usize, kept: usize) -> Option<ValueSize> {
        self.0.map(|_| ValueSize {
            whole_bytes: whole as u64,
            cut: kept < whole,
        })
    }

    /// The bytes kept of a byte string, and its size.
    pub(crate) fn of_bytes(self, whole: &[u8]) -> (&[u8], Option<ValueSize>) {
        self.of_bytes_front(whole, whole.len())
    }

    /// [`Self::of_bytes`] of a byte string of `whole` bytes that begins with
    /// `first`, at least the [`Self::reads`] first of them.
    pub(crate) fn of_bytes_front(self, first: &[u8], whole: usize) -> (&[u8], Option<ValueSize>) {
        let kept = self.max().and_then(|max| first.get(..max)).unwrap_or(first);
        (kept, self.size(whole, kept.len()))
    }

    /// The characters kept of a string of `whole` bytes that begins with `first`,
    /// at least the [`Self::reads`] first of them, and its size.
    ///
    /// # Errors
    ///
    /// The offset of the first byte that is not UTF-8, among the bytes read.
    pub(crate) fn of_utf8_front(
        self,
        first: &[u8],
        whole: usize,
    ) -> Result<(&str, Option<ValueSize>), usize> {
        let kept = utf8_prefix(first, self.max().unwrap_or(usize::MAX))?;
        Ok((kept, self.size(whole, kept.len())))
    }

    /// How many first bytes of a value say what is kept of it: the limit and one
    /// more, by which a value that goes on past the limit is told from one that
    /// ends there.
    pub(crate) fn reads(self) -> usize {
        self.max().map_or(usize::MAX, |max| max.saturating_add(1))
    }

    /// The characters kept of a string already known to be one, and its size.
    pub(crate) fn of_text(self, whole: &str) -> (&str, Option<ValueSize>) {
        let mut end = self.max().unwrap_or(usize::MAX).min(whole.len());
        while !whole.is_char_boundary(end) {
            end -= 1;
        }
        let kept = &whole[..end];
        (kept, self.size(whole.len(), kept.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::{ValueLimit, ValueSize};

    fn size(whole_bytes: u64, cut: bool) -> Option<ValueSize> {
        Some(ValueSize { whole_bytes, cut })
    }

    /// What is kept of a string whose bytes are all at hand.
    fn of_utf8(limit: ValueLimit, whole: &[u8]) -> Result<(&str, Option<ValueSize>), usize> {
        limit.of_utf8_front(whole, whole.len())
    }

    #[test]
    fn a_limit_of_zero_is_none_and_says_no_size() {
        let none = ValueLimit::at_most(0);
        assert_eq!(none, ValueLimit::NONE);
        assert!(!none.is_set());
        assert_eq!(none.of_bytes(b"abc"), (&b"abc"[..], None));
        assert_eq!(none.of_text("abc"), ("abc", None));
        assert_eq!(of_utf8(none, b"abc"), Ok(("abc", None)));
        assert_eq!(of_utf8(none, b"ab\xff"), Err(2));
    }

    #[test]
    fn a_value_of_the_limit_is_whole_and_one_byte_more_is_cut() {
        let three = ValueLimit::at_most(3);
        assert!(three.is_set());
        assert_eq!(three.of_bytes(b"abc"), (&b"abc"[..], size(3, false)));
        assert_eq!(three.of_bytes(b"abcd"), (&b"abc"[..], size(4, true)));
        assert_eq!(of_utf8(three, b"abcd"), Ok(("abc", size(4, true))));
        assert_eq!(three.of_text("abcd"), ("abc", size(4, true)));
        assert_eq!(three.of_text(""), ("", size(0, false)));
    }

    #[test]
    fn the_first_bytes_read_say_what_the_whole_says() {
        let text = "ab\u{e9}\u{20ac}cd".as_bytes();
        for max in 0..=text.len() as u64 + 2 {
            let limit = ValueLimit::at_most(max);
            for len in 0..=text.len() {
                let whole = &text[..len];
                let first = &whole[..limit.reads().min(len)];
                assert_eq!(limit.of_utf8_front(first, len), of_utf8(limit, whole));
                assert_eq!(limit.of_bytes_front(first, len), limit.of_bytes(whole));
            }
        }
    }

    #[test]
    fn a_string_is_cut_at_a_character() {
        // Two characters of two and three bytes.
        let text = "\u{e9}\u{20ac}";
        for (max, kept) in [(1, ""), (2, "\u{e9}"), (4, "\u{e9}")] {
            let limit = ValueLimit::at_most(max);
            assert_eq!(limit.of_text(text), (kept, size(5, true)), "at {max}");
            assert_eq!(of_utf8(limit, text.as_bytes()), Ok((kept, size(5, true))));
        }
    }
}
