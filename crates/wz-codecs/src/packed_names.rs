// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A table of names held without a pointer: their texts one after another, and where each starts.
//!
//! A table of `&'static str` is a table of addresses, which the loader of a shared library
//! relocates when it maps the library, writing the table's pages in every process that loads it
//! whether or not the process reads a name (Drepper, *How To Write Shared Libraries*, section
//! 2.4.3, an array of pointers to strings). [`PackedNames`] is the same names as bytes and `u16`
//! starts, made when the library is compiled from the list its source writes, so a table its source
//! states as names is read in place and its pages stay shared.

/// The packed length of `names`: their lengths summed, the `LEN` of their [`PackedNames`].
pub const fn packed_len(names: &[&str]) -> usize {
    let mut len = 0;
    let mut rest = names;
    while let [name, tail @ ..] = rest {
        len += name.len();
        rest = tail;
    }
    len
}

/// `N` names: their `LEN` bytes of text, one name after another, and where each starts in the text
/// and how long it is, so that a name is found by its own entry. `ENDS` bytes of zero follow each
/// name, none unless it is stated: one makes each name a C string where it lies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedNames<const N: usize, const LEN: usize, const ENDS: usize = 0> {
    text: [u8; LEN],
    starts: [u16; N],
    lens: [u8; N],
}

impl<const N: usize, const LEN: usize, const ENDS: usize> PackedNames<N, LEN, ENDS> {
    /// `names` packed in their order. A `LEN` that is not their [`packed_len`] and `ENDS` for each,
    /// a text past what a `u16` start counts or a name past what a `u8` does, is refused where the
    /// table is made, which a `static` makes when the library is compiled.
    pub const fn new(names: [&str; N]) -> Self {
        assert!(
            LEN <= u16::MAX as usize,
            "the names' text is past what a start counts"
        );
        assert!(
            LEN == packed_len(&names) + N * ENDS,
            "LEN is not the names' packed length"
        );
        let mut text = [0u8; LEN];
        let mut starts = [0u16; N];
        let mut lens = [0u8; N];
        let mut at = 0;
        let mut i = 0;
        while i < N {
            // At most `LEN`, which the first assertion holds to a `u16`.
            starts[i] = at as u16;
            let bytes = names[i].as_bytes();
            assert!(bytes.len() <= u8::MAX as usize, "a name is past a byte");
            lens[i] = bytes.len() as u8;
            let mut j = 0;
            while j < bytes.len() {
                text[at] = bytes[j];
                at += 1;
                j += 1;
            }
            at += ENDS;
            i += 1;
        }
        Self { text, starts, lens }
    }

    /// How many names there are.
    pub const fn len(&self) -> usize {
        N
    }

    /// Whether there is no name.
    pub const fn is_empty(&self) -> bool {
        N == 0
    }

    /// The bytes of the name at `index`, `None` past the last.
    pub fn bytes(&self, index: usize) -> Option<&[u8]> {
        let start = usize::from(*self.starts.get(index)?);
        let len = usize::from(*self.lens.get(index)?);
        self.text.get(start..start.wrapping_add(len))
    }

    /// The text from the name at `index` on, `None` past the last: the name, and past it the
    /// `ENDS` zero bytes that end it.
    pub fn text_from(&self, index: usize) -> Option<&[u8]> {
        self.text.get(usize::from(*self.starts.get(index)?)..)
    }

    /// The name at `index` as text, `None` past the last. A reader of its bytes alone takes them from
    /// [`Self::bytes`], which does not check again that they are UTF-8.
    pub fn get(&self, index: usize) -> Option<&str> {
        // Each name's bytes are a whole `str` of the list the table was made of, so they are UTF-8.
        core::str::from_utf8(self.bytes(index)?).ok()
    }

    /// The names in their order.
    pub fn iter(&self) -> impl Iterator<Item = &str> + '_ {
        (0..N).filter_map(|index| self.get(index))
    }

    /// The index of the name that is `name`, the first when two are.
    pub fn position(&self, name: &str) -> Option<usize> {
        (0..N).position(|index| self.bytes(index) == Some(name.as_bytes()))
    }

    /// Whether a name is `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.position(name).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: [&str; 4] = ["zenoh/bytes", "", "text/plain", "\u{e9}t\u{e9}"];
    static NAMES: PackedNames<4, { packed_len(&LIST) }> = PackedNames::new(LIST);
    static ENDED: PackedNames<4, { packed_len(&LIST) + 4 }, 1> = PackedNames::new(LIST);
    static NONE: PackedNames<0, 0> = PackedNames::new([]);

    /// Each name reads back as the list wrote it, an empty one and one of more than a byte a
    /// character among them, and nothing past the last. Turned red by a start written after its
    /// name, or a length that is another's.
    #[test]
    fn each_name_reads_back_as_written() {
        assert_eq!(NAMES.len(), LIST.len());
        for (index, name) in LIST.iter().enumerate() {
            assert_eq!(NAMES.get(index), Some(*name), "{index}");
            assert_eq!(NAMES.bytes(index), Some(name.as_bytes()), "{index}");
        }
        assert_eq!(NAMES.get(LIST.len()), None);
        assert_eq!(NAMES.bytes(LIST.len()), None);
        assert!(NAMES.iter().eq(LIST.iter().copied()));
        assert_eq!(NAMES.position("text/plain"), Some(2));
        assert_eq!(NAMES.position("text/plai"), None);
        assert!(NAMES.contains("") && !NAMES.contains("zenoh"));
        assert!(NONE.is_empty() && NONE.get(0).is_none() && NONE.iter().next().is_none());
    }

    /// A table whose names end in a zero byte names what one without them does, and each name is a C
    /// string from its start on. Turned red by a zero byte counted into its name, or by a name that
    /// runs into the next.
    #[test]
    fn a_name_of_a_table_of_ended_names_is_a_c_string() {
        for (index, name) in LIST.iter().enumerate() {
            assert_eq!(ENDED.bytes(index), Some(name.as_bytes()), "{index}");
            let from = ENDED.text_from(index).expect("a name");
            let ended = core::ffi::CStr::from_bytes_until_nul(from).expect("a zero byte ends it");
            assert_eq!(ended.to_bytes(), name.as_bytes(), "{index}");
        }
        assert_eq!(ENDED.bytes(LIST.len()), None);
        assert_eq!(ENDED.text_from(LIST.len()), None);
        assert_eq!(
            NAMES.text_from(2).map(|from| &from[..4]),
            Some(&b"text"[..])
        );
    }
}
