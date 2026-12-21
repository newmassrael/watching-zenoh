// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of names kept as one text, each name followed by a NUL, and the end of each name in
//! it: a name is cut out of the text by two numbers. A table of the names themselves holds an
//! address of each, which the loader of a shared library relocates, each in a page it writes; a
//! table of numbers is read where it lies. The text and the ends are made as the build compiles.

/// The bytes the text of `parts` takes: each part and the NUL after it.
pub(crate) const fn text_len(parts: &[&str]) -> usize {
    let mut len: usize = 0;
    let mut rest = parts;
    while let [part, tail @ ..] = rest {
        len = len.saturating_add(part.len()).saturating_add(1);
        rest = tail;
    }
    len
}

/// The text of `parts`, in their order, each followed by a NUL. A length other than theirs
/// ([`text_len`]) fails the build.
pub(crate) const fn text_of<const LEN: usize>(parts: &[&str]) -> [u8; LEN] {
    assert!(
        text_len(parts) == LEN,
        "the text of the names is not as long as the names"
    );
    let mut text = [0; LEN];
    let mut at: usize = 0;
    let mut rest = parts;
    while let [part, tail @ ..] = rest {
        let mut bytes = part.as_bytes();
        while let [byte, more @ ..] = bytes {
            if let Some((_, [cell, ..])) = text.split_at_mut_checked(at) {
                *cell = *byte;
            }
            at = at.saturating_add(1);
            bytes = more;
        }
        // The NUL: the cell holds it already.
        at = at.saturating_add(1);
        rest = tail;
    }
    text
}

/// Where each of `parts` ends in their text ([`text_of`]): the place of the NUL after it. A
/// text past what an end counts fails the build.
pub(crate) const fn ends_of<const N: usize>(parts: &[&str; N]) -> [u16; N] {
    let mut ends = [0; N];
    let mut at: usize = 0;
    let mut end: usize = 0;
    let mut rest: &[&str] = parts;
    while let [part, tail @ ..] = rest {
        end = end.saturating_add(part.len());
        assert!(
            end <= u16::MAX as usize,
            "the text of the names is past what an end counts"
        );
        if let Some((_, [cell, ..])) = ends.split_at_mut_checked(at) {
            *cell = end as u16;
        }
        at = at.saturating_add(1);
        end = end.saturating_add(1);
        rest = tail;
    }
    ends
}

/// `bytes` as the text they are; empty where they are not one, which a text of names made of
/// texts and NULs ([`text_of`]) never is.
pub(crate) const fn as_text(bytes: &'static [u8]) -> &'static str {
    match core::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => "",
    }
}

/// Name `at` of `text`, whose names end where `ends` says ([`text_of`], [`ends_of`]); empty
/// past the last.
#[inline]
pub(crate) const fn name_at(text: &'static str, ends: &[u16], at: usize) -> &'static str {
    let Some((before, from)) = ends.split_at_checked(at) else {
        return "";
    };
    let Some(end) = from.first() else {
        return "";
    };
    let start = match before.last() {
        Some(end) => (*end as usize).saturating_add(1),
        None => 0,
    };
    let Some((head, _)) = text.split_at_checked(*end as usize) else {
        return "";
    };
    match head.split_at_checked(start) {
        Some((_, name)) => name,
        None => "",
    }
}

#[cfg(test)]
mod tests {
    use super::{as_text, ends_of, name_at, text_len, text_of};

    const PARTS: [&str; 3] = ["one\0a", "", "three"];
    const BYTES: [u8; text_len(&PARTS)] = text_of(&PARTS);
    const TEXT: &str = as_text(&BYTES);
    const ENDS: [u16; 3] = ends_of(&PARTS);

    /// Each name is cut out whole, an empty one too, each after the one before and a NUL; past
    /// the last there is none. Turned red by an end that counts the NUL, a start that does not
    /// skip it, or a name read past the table.
    #[test]
    fn each_name_is_cut_out_of_the_one_text_by_its_end() {
        assert_eq!(TEXT, "one\0a\0\0three\0");
        assert_eq!(ENDS, [5, 6, 12]);
        for (at, part) in PARTS.iter().enumerate() {
            assert_eq!(name_at(TEXT, &ENDS, at), *part, "{at}");
        }
        assert_eq!(name_at(TEXT, &ENDS, PARTS.len()), "");
        assert_eq!(name_at(TEXT, &ENDS, usize::MAX), "");
    }

    /// No names make an empty text and no ends, and a text that is not one reads empty.
    #[test]
    fn no_names_make_no_text() {
        const NONE: [&str; 0] = [];
        assert_eq!(text_len(&NONE), 0);
        assert_eq!(text_of::<0>(&NONE), [0u8; 0]);
        assert_eq!(ends_of(&NONE), [0u16; 0]);
        assert_eq!(name_at("", &[], 0), "");
        assert_eq!(as_text(&[0xff]), "");
    }
}
