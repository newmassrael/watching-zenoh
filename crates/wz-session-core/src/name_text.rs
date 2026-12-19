// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of names as one text and the end of each name in it ([`NameText`]), laid out when the
//! build is compiled (`docs/size/steps/reloc-free.md`, section 3.4).
//!
//! A table of `&str`, and a `match` that answers one, is a table of addresses: in a shared library
//! each is a word the loader writes at every load, beside the text it points into. The names of a
//! [`NameText`] are one array of bytes and the ends are numbers, so the table holds no address and
//! a name is read as a slice of the text, whose address the code that reads it takes.

/// The bytes of `names` together: the `LEN` of a [`NameText`] of them.
pub const fn text_len(names: &[&str]) -> usize {
    let (mut rest, mut len) = (names, 0usize);
    while let [name, tail @ ..] = rest {
        len = len.wrapping_add(name.len());
        rest = tail;
    }
    len
}

/// `N` names as one text of `LEN` bytes, each name the bytes between the end of the one before it
/// and its own end.
pub struct NameText<const N: usize, const LEN: usize> {
    text: [u8; LEN],
    ends: [u16; N],
}

impl<const N: usize, const LEN: usize> NameText<N, LEN> {
    /// The text of `names`, in their order. A `LEN` other than their bytes together
    /// ([`text_len`]), or one past a `u16`, is refused where the text is laid out, which is in a
    /// constant or a static, so the build stops there.
    pub const fn new(names: [&str; N]) -> Self {
        assert!(
            LEN == text_len(&names),
            "LEN is the bytes of the names together"
        );
        assert!(LEN <= u16::MAX as usize, "an end is a u16");
        let mut text = [0u8; LEN];
        let mut ends = [0u16; N];
        let mut place: &mut [u8] = &mut text;
        let mut marks: &mut [u16] = &mut ends;
        let (mut rest, mut at): (&[&str], usize) = (&names, 0);
        while let [name, tail @ ..] = rest {
            let mut bytes = name.as_bytes();
            while let [byte, more @ ..] = bytes {
                place = match place {
                    [cell, after @ ..] => {
                        *cell = *byte;
                        after
                    }
                    none => none,
                };
                bytes = more;
            }
            at = at.wrapping_add(name.len());
            marks = match marks {
                [mark, after @ ..] => {
                    *mark = at as u16;
                    after
                }
                none => none,
            };
            rest = tail;
        }
        Self { text, ends }
    }

    /// The name at `at`, `""` past the last. A `const fn`, so a constant reads a name of a text
    /// as code does.
    pub const fn get(&self, at: usize) -> &str {
        let start = match at.checked_sub(1) {
            None => 0,
            Some(before) => match end_at(&self.ends, before) {
                Some(end) => end,
                None => 0,
            },
        };
        let Some(end) = end_at(&self.ends, at) else {
            return "";
        };
        let Some((head, _)) = self.text.split_at_checked(end) else {
            return "";
        };
        match head.split_at_checked(start) {
            // SAFETY: `new` laid each name's bytes, whole, between the end before it and its own
            // end, so the bytes between two ends are one name's, which a `&str` held as UTF-8.
            Some((_, name)) => unsafe { core::str::from_utf8_unchecked(name) },
            None => "",
        }
    }
}

/// The end at `at` of `ends`, none past the last.
const fn end_at(ends: &[u16], at: usize) -> Option<usize> {
    match ends.split_at_checked(at) {
        Some((_, [end, ..])) => Some(*end as usize),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 4] = ["tout", "", "iface", "j\u{f6}in"];
    static TEXT: NameText<4, { text_len(&NAMES) }> = NameText::new(NAMES);
    // Numbers, not the names: a constant that holds a reference into a static stops clippy.
    const FOURTH_LEN: usize = TEXT.get(3).len();
    const PAST_LEN: usize = TEXT.get(4).len();

    /// Each name reads back as written, an empty one and one of more than one byte a character
    /// among them, and a place past the last reads as no name. Turned red by an end laid one byte
    /// off, or a name read from the end of the one before it.
    #[test]
    fn each_name_reads_back_as_written_and_none_past_the_last() {
        for (at, name) in NAMES.iter().enumerate() {
            assert_eq!(TEXT.get(at), *name, "{at}");
        }
        assert_eq!(TEXT.get(NAMES.len()), "");
        assert_eq!(TEXT.get(usize::MAX), "");
        assert_eq!(text_len(&NAMES), 4 + 5 + 5);
    }

    /// A constant reads a name of a text as code does, and none past the last. Turned red by a
    /// `get` that is no `const fn`, which does not compile, or one that reads otherwise there.
    #[test]
    fn a_constant_reads_the_name_code_reads() {
        assert_eq!(FOURTH_LEN, TEXT.get(3).len());
        assert_eq!(FOURTH_LEN, "j\u{f6}in".len());
        assert_eq!(PAST_LEN, 0);
    }
}
