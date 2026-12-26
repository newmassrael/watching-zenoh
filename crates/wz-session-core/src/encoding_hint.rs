// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! An [`EncodingHint`] from an encoding label and back, under the
//! rule each upstream library assigns a wire id by.
//!
//! ## Why it lives here
//!
//! The id table (`wz_codecs::encoding_ids`) is wire vocabulary; these conversions are what every
//! C ABI needs over it, and the id they produce is what goes on the WIRE. They lived in
//! `wz-capi-core`, the session model both C ABIs share, beside the table until R311y617 moved the
//! table down. They moved down too when the pico ABI over the cooperative engine
//! (`docs/capi-pico-on-coop-engine.md`) had to reach them without the tokio engine that crate
//! sits on, and they sit beside the type they build. `wz-capi-core::encoding_ids` re-exports this
//! module, so every caller reads the one implementation.
//!
//! ## The id lives PACKED, because that is what wz already had
//!
//! [`EncodingHint::packed_id`](crate::sample::EncodingHint::packed_id) is the WIRE word — `(id << 1) | has_schema` — and both conversions
//! below produce and consume exactly that, so the schema-present flag can never disagree with the
//! schema actually stored.

use alloc::string::String;

use wz_codecs::encoding_ids::{
    lookup_id, ENCODING_ID_DEFAULT, ENCODING_ID_UNKNOWN, ENCODING_NAMES, SCHEMA_SEPARATOR,
};

use crate::sample::{EncodingHint, EncodingRef};

/// [`SCHEMA_SEPARATOR`] as the byte a text is split at.
const SEPARATOR: u8 = {
    assert!(SCHEMA_SEPARATOR.is_ascii());
    SCHEMA_SEPARATOR as u8
};

/// Which upstream's encoding string rules to apply.
///
/// # R311y564 — the two references disagree about BOTH halves
///
/// A C probe was compiled once and linked against the real `libzenohc.so`
/// and the real `libzenohpico.so`, and handed eleven labels. They split on
/// two independent rules:
///
/// | label | zenoh-c renders | zenoh-pico renders |
/// |---|---|---|
/// | `text/pla` | `text/pla` (id 65535) | `text/plain` (id 4) |
/// | `wz/unknown` | `wz/unknown` (id 65535) | `zenoh/bytes;wz/unknown` (id 0) |
///
/// So zenoh-c matches the prefix EXACTLY and files an unrecognised label
/// under a sentinel id carrying the whole string, while zenoh-pico matches
/// by `strncmp` PREFIX and files the leftover under the default id. Neither
/// is a wz choice: each ABI has to answer what the library it stands in for
/// answers, and the id is what goes on the WIRE, so this is not a rendering
/// preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingDialect {
    /// zenoh-pico's rules. wz's own wire path uses them.
    Pico,
    /// zenoh-c's rules, for the `wz-capi-c` drop-in.
    ZenohC,
}

/// Pack an `(id, schema)` pair into the wire word.
///
/// The schema-present bit is DERIVED here rather than passed in, so it cannot
/// disagree with the schema actually stored.
pub fn hint_from_parts(id: u16, schema: &str) -> EncodingHint {
    hint_from_schema_bytes(id, schema.as_bytes())
}

/// [`hint_from_parts`] for a schema given as bytes, which need not be UTF-8:
/// what the wire carries and zenoh-pico's setter takes
/// (`z_encoding_set_schema_from_substr` copies the bytes it is handed).
pub fn hint_from_schema_bytes(id: u16, schema: &[u8]) -> EncodingHint {
    ref_from_schema_bytes(id, schema).to_hint()
}

/// [`hint_from_schema_bytes`] read where the schema lies: nothing is copied, so a C ABI that keeps
/// the encoding in room of its own builds it with no allocation.
pub fn ref_from_schema_bytes(id: u16, schema: &[u8]) -> EncodingRef<'_> {
    let has_schema = !schema.is_empty();
    EncodingRef {
        packed_id: (u32::from(id) << 1) | u32::from(has_schema),
        schema: has_schema.then_some(schema),
    }
}

/// What zenoh 1.10.2 renders in place of a schema that is not UTF-8
/// (`zenoh/src/api/encoding.rs` @ `std::str::from_utf8(schema).unwrap_or("unknown(non-utf8)")`),
/// and so what zenoh-c's `z_encoding_to_string` prints, since it renders
/// through the same conversion.
pub const NON_UTF8_SCHEMA: &str = "unknown(non-utf8)";

/// Build a hint from an `id;schema` string exactly as zenoh-pico's
/// `_z_encoding_convert_from_substr` does (`src/api/encoding.c:154`).
///
/// The split is on the FIRST separator, and an unrecognised prefix is NOT an
/// error: the whole string becomes the schema under the default id. That
/// fallback is why `z_encoding_from_str` has no invalid input.
pub fn hint_from_str(s: &str) -> EncodingHint {
    hint_from_str_in(s, EncodingDialect::Pico)
}

/// [`hint_from_str`] over bytes, as zenoh-pico's `z_encoding_from_substr`
/// reads them: the same rule, and a schema that is not UTF-8 is kept as its
/// bytes rather than refused. The table's names are ASCII, so a prefix that is
/// not UTF-8 names no id and the whole input is the schema under the default
/// id, which is the fallback a text input that names no id takes too.
pub fn hint_from_bytes(s: &[u8]) -> EncodingHint {
    ref_from_bytes(s).to_hint()
}

/// [`hint_from_bytes`] read where the bytes lie: the id the prefix names and the schema as a
/// part of `s`, so the label is parsed with no allocation. The rule is the text one: the split is
/// on the first separator, a prefix the table names takes its id, and otherwise the whole input is
/// the schema under the default id.
pub fn ref_from_bytes(s: &[u8]) -> EncodingRef<'_> {
    ref_and_split_from_bytes(s).0
}

/// [`ref_from_bytes`], and where the schema first has a separator when the split of the text met it:
/// that of a text kept whole. No byte of any other schema was looked at.
pub fn ref_and_split_from_bytes(s: &[u8]) -> (EncodingRef<'_>, SchemaSplit) {
    let end = name_end(s);
    ref_and_split_at(s, end, s.get(..end).and_then(lookup_id))
}

/// How many bytes of `s` are its name: those before its first separator, or all of them.
#[inline(always)]
pub fn name_end(s: &[u8]) -> usize {
    separator_at(s).unwrap_or(s.len())
}

/// [`ref_and_split_from_bytes`] of a text whose name ends at `end` ([`name_end`]) and has the id
/// `id`, `None` for one the table does not name.
pub fn ref_and_split_at(s: &[u8], end: usize, id: Option<u16>) -> (EncodingRef<'_>, SchemaSplit) {
    match id {
        Some(id) => {
            let schema = s.get(end.wrapping_add(1)..).unwrap_or_default();
            (ref_from_schema_bytes(id, schema), SchemaSplit::UNKNOWN)
        }
        None => (
            ref_from_schema_bytes(ENCODING_ID_DEFAULT, s),
            SchemaSplit::at(end),
        ),
    }
}

/// Where a schema first has a separator, in a word its holder keeps beside it: zero where nobody
/// looked, else one past the separator's place, or one past the schema's length where it has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SchemaSplit(usize);

impl SchemaSplit {
    /// Nobody looked for a separator.
    pub const UNKNOWN: Self = Self(0);

    /// The split of `schema`, looked for.
    pub fn of(schema: &[u8]) -> Self {
        Self::at(name_end(schema))
    }

    /// The split at `place`, a place in a text or its length, so one past it does not wrap.
    const fn at(place: usize) -> Self {
        Self(place.wrapping_add(1))
    }

    /// The word [`Self::word`] gave.
    pub const fn of_word(word: usize) -> Self {
        Self(word)
    }

    /// The word a holder keeps: [`Self::UNKNOWN`]'s is zero, and one of a schema is at most one past
    /// its length.
    pub const fn word(self) -> usize {
        self.0
    }

    /// Of a schema of `len` bytes, how many lie before its separator, and where the bytes past it
    /// start and how many they are: all before and none past where it has none. Read of a split that
    /// is known.
    pub const fn halves(self, len: usize) -> (usize, usize, usize) {
        (self.0.wrapping_sub(1), self.0, len.saturating_sub(self.0))
    }
}

/// Where the first separator of `s` is, a word of bytes asked at once: an encoding is made of a text
/// at each put that states one, and a name is up to 35 bytes long.
#[inline(always)]
fn separator_at(s: &[u8]) -> Option<usize> {
    const WORD: usize = core::mem::size_of::<usize>();
    /// One in each byte, and the high bit of each.
    const ONES: usize = usize::MAX / 0xff;
    const HIGHS: usize = ONES << 7;
    let mut at = 0_usize;
    let mut rest = s;
    while let Some((word, after)) = rest.split_first_chunk::<WORD>() {
        // A byte of `other` is zero where the word holds the separator, and the lowest high bit set
        // is of the first such byte: a borrow marks only bytes after it.
        let other = usize::from_le_bytes(*word) ^ (ONES * SEPARATOR as usize);
        let found = other.wrapping_sub(ONES) & !other & HIGHS;
        if found != 0 {
            return Some(at.wrapping_add(found.trailing_zeros() as usize / 8));
        }
        // A place in the text, so it does not wrap.
        at = at.wrapping_add(WORD);
        rest = after;
    }
    let past = rest.iter().position(|byte| *byte == SEPARATOR)?;
    Some(at.wrapping_add(past))
}

/// [`hint_from_str`] in an explicit dialect.
///
/// The zenoh-c arm is not a variation on the pico one: an unrecognised prefix
/// takes [`ENCODING_ID_UNKNOWN`] with the WHOLE input as its schema, so the
/// label survives a round trip verbatim rather than acquiring a
/// `zenoh/bytes;` head. The empty input is the one shared special case — both
/// references report the default id for it.
pub fn hint_from_str_in(s: &str, dialect: EncodingDialect) -> EncodingHint {
    if dialect == EncodingDialect::ZenohC {
        if s.is_empty() {
            return hint_from_parts(ENCODING_ID_DEFAULT, "");
        }
        let (prefix, schema) = match s.split_once(SCHEMA_SEPARATOR) {
            Some((prefix, schema)) => (prefix, schema),
            None => (s, ""),
        };
        return match ENCODING_NAMES.position(prefix) {
            Some(id) => hint_from_parts(id as u16, schema),
            // The whole input, separator and all — that is what makes
            // `wz/unknown;x` render back as `wz/unknown;x`.
            None => hint_from_parts(ENCODING_ID_UNKNOWN, s),
        };
    }
    hint_from_bytes(s.as_bytes())
}

/// Render as zenoh-pico's `_z_encoding_convert_into_string` does: the id's table
/// entry, then `;schema` when a schema is present. An id past the table renders
/// as the empty prefix, which is pico's behaviour too (its bounds check leaves
/// `prefix` NULL and `prefix_len` 0).
pub fn hint_to_string(hint: &EncodingHint) -> String {
    hint_to_string_in(hint, EncodingDialect::Pico)
}

/// [`hint_to_string`] in an explicit dialect.
///
/// Under [`EncodingDialect::ZenohC`] the sentinel id renders its schema ALONE
/// — no table name and no separator — which is the half that makes the round
/// trip verbatim. Every recognised id renders identically in both dialects.
///
/// A schema that is not UTF-8 renders as zenoh renders it under
/// [`EncodingDialect::ZenohC`], [`NON_UTF8_SCHEMA`]. zenoh-pico copies the
/// bytes out as they are, which a `String` cannot hold: a pico ABI reads
/// [`hint_to_bytes`], and this answers the pico rendering with each invalid
/// sequence replaced, for a reader that wants text.
pub fn hint_to_string_in(hint: &EncodingHint, dialect: EncodingDialect) -> String {
    match String::from_utf8(hint_to_bytes_in(hint, dialect)) {
        Ok(text) => text,
        Err(bytes) => String::from_utf8_lossy(bytes.as_bytes()).into_owned(),
    }
}

/// zenoh-pico's `_z_encoding_convert_into_string`, byte for byte: the id's
/// table entry, then `;` and the schema's bytes as they are.
pub fn hint_to_bytes(hint: &EncodingHint) -> alloc::vec::Vec<u8> {
    hint_to_bytes_in(hint, EncodingDialect::Pico)
}

/// The rendering of `hint` in `dialect`, as the bytes that library hands out.
pub fn hint_to_bytes_in(hint: &EncodingHint, dialect: EncodingDialect) -> alloc::vec::Vec<u8> {
    parts_to_bytes_in(hint.packed_id, hint.schema.as_deref(), dialect)
}

/// [`hint_to_bytes`] of an encoding read where it lies: its packed id and its schema's bytes, as
/// a received message or a C program's encoding holds them, with no hint made for them.
pub fn parts_to_bytes(packed_id: u32, schema: Option<&[u8]>) -> alloc::vec::Vec<u8> {
    parts_to_bytes_in(packed_id, schema, EncodingDialect::Pico)
}

/// [`parts_to_bytes`] in `dialect`: the one rendering every form of an encoding goes through.
pub fn parts_to_bytes_in(
    packed_id: u32,
    schema: Option<&[u8]>,
    dialect: EncodingDialect,
) -> alloc::vec::Vec<u8> {
    rendered_parts_in(packed_id, schema, dialect).concat()
}

/// The parts zenoh-pico renders an encoding as, in order: the id's table entry, the separator and
/// the schema's bytes, each empty where the encoding has none. For a door that writes them where
/// its string lies, with no buffer between.
pub fn rendered_parts(packed_id: u32, schema: Option<&[u8]>) -> [&[u8]; 3] {
    rendered_parts_in(packed_id, schema, EncodingDialect::Pico)
}

/// [`rendered_parts`] in `dialect`.
fn rendered_parts_in(
    packed_id: u32,
    schema: Option<&[u8]>,
    dialect: EncodingDialect,
) -> [&[u8]; 3] {
    let id = (packed_id >> 1) as usize;
    let unknown = dialect == EncodingDialect::ZenohC && id == usize::from(ENCODING_ID_UNKNOWN);
    let prefix = match ENCODING_NAMES.bytes(id) {
        Some(prefix) if !unknown => prefix,
        _ => &[],
    };
    let schema = match (schema, dialect) {
        (None | Some([]), _) => return [prefix, &[], &[]],
        (Some(schema), EncodingDialect::Pico) => schema,
        (Some(schema), EncodingDialect::ZenohC) => core::str::from_utf8(schema)
            .unwrap_or(NON_UTF8_SCHEMA)
            .as_bytes(),
    };
    [prefix, if unknown { &[] } else { &[SEPARATOR] }, schema]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A label read where it lies names the encoding the text rule names, and its schema is the
    /// part of the label after the separator, not a copy of it.
    #[test]
    fn a_label_read_where_it_lies_names_what_the_text_rule_names() {
        for label in [
            "text/plain",
            "text/plain;utf8",
            "zenoh/string;",
            "custom_id;custom_schema",
            "wz/unknown",
            "",
        ] {
            let read = ref_from_bytes(label.as_bytes());
            assert_eq!(read.to_hint(), hint_from_str(label), "{label}");
            if let Some(schema) = read.schema {
                let start = schema.as_ptr() as usize - label.as_ptr() as usize;
                assert!(
                    start + schema.len() <= label.len(),
                    "{label}: lies in the label"
                );
            }
        }
        let not_text = [
            b't', b'e', b'x', b't', b'/', b'p', b'l', b'a', b'i', b'n', b';', 0xff,
        ];
        assert_eq!(
            ref_from_bytes(&not_text),
            EncodingRef {
                packed_id: (4 << 1) | 1,
                schema: Some(&[0xff][..]),
            }
        );
    }

    /// The split a text kept whole is read with is the one its schema is found to have, and that of
    /// a text the table names is unknown, its schema not looked at. Turned red by the separator of a
    /// named text told as its schema's, or by one place off either way.
    #[test]
    fn a_text_kept_whole_tells_where_it_splits() {
        for (text, before, after) in [
            (
                &b"custom/x;v1;extra"[..],
                &b"custom/x"[..],
                &b"v1;extra"[..],
            ),
            (b"custom/x", b"custom/x", b""),
            (b"custom/x;", b"custom/x", b""),
            (b";v1", b"", b"v1"),
        ] {
            let (read, split) = ref_and_split_from_bytes(text);
            assert_eq!(read, ref_from_bytes(text));
            assert_eq!(read.schema, Some(text));
            assert_eq!(split, SchemaSplit::of(text));
            assert_eq!(split, SchemaSplit::of_word(split.word()));
            let (first, from, rest) = split.halves(text.len());
            assert_eq!(&text[..first], before);
            assert_eq!(rest, after.len());
            assert!(after.is_empty() || &text[from..] == after);
        }
        for text in [&b"text/plain;a;b"[..], b"text/plain", b"zenoh/bytes;a;b"] {
            let (read, split) = ref_and_split_from_bytes(text);
            assert_eq!(read, ref_from_bytes(text));
            assert_eq!(split, SchemaSplit::UNKNOWN);
        }
    }

    /// The one entry every witness in this repo keys off: `text/plain` is id 4,
    /// so the wire word is 8. Both ABIs' `text/plain` constant resolves through
    /// this, and a real zenoh-pico prints `with encoding: text/plain` for it.
    #[test]
    fn text_plain_is_id_four_and_packs_to_eight() {
        let hint = hint_from_str("text/plain");
        assert_eq!(hint.packed_id, 8);
        assert_eq!(hint.packed_id >> 1, 4);
        assert_eq!(hint.schema, None);
        assert_eq!(hint_to_string(&hint), "text/plain");
    }

    /// An unrecognised prefix is not an error — the whole string becomes the
    /// schema under id 0, which is why `z_encoding_from_str` cannot fail.
    #[test]
    fn an_unknown_label_falls_back_to_the_default_id_with_the_string_as_schema() {
        let hint = hint_from_str("not/a/real/encoding");
        // id 0 (`zenoh/bytes`) in the high bits, schema-present in bit 0.
        assert_eq!(hint.packed_id, 1);
        assert_eq!(hint.schema.as_deref(), Some(&b"not/a/real/encoding"[..]));
        assert_eq!(hint_to_string(&hint), "zenoh/bytes;not/a/real/encoding");
    }

    /// A text that begins with the separator names no encoding: it is kept whole as the default
    /// id's schema, its separator with it, and under zenoh-c's own id in that dialect; an empty text is
    /// the default id alone. Turned red by an empty prefix that finds the table's first name.
    #[test]
    fn a_text_that_begins_with_the_separator_is_kept_whole() {
        for text in [";", ";x", ";x;y"] {
            let read = ref_from_bytes(text.as_bytes());
            assert_eq!(read.packed_id, (u32::from(ENCODING_ID_DEFAULT) << 1) | 1);
            assert_eq!(read.schema, Some(text.as_bytes()), "{text}");
            assert_eq!(hint_from_str(text), read.to_hint(), "{text}");
            let whole = hint_from_str_in(text, EncodingDialect::ZenohC);
            assert_eq!(whole.packed_id >> 1, u32::from(ENCODING_ID_UNKNOWN));
            assert_eq!(whole.schema.as_deref(), Some(text.as_bytes()), "{text}");
        }
        let empty = ref_from_bytes(b"");
        assert_eq!(empty.packed_id, u32::from(ENCODING_ID_DEFAULT) << 1);
        assert_eq!(empty.schema, None);
    }

    /// The search of a word at once answers as one of a byte at a time, for a text of each length up
    /// to a few words, the separator at each place, twice or nowhere, among bytes that differ from it
    /// by a borrow or by the high bit. Turned red by a high bit that is not masked off, or by the
    /// bytes past the last whole word left out.
    #[test]
    fn the_separator_is_found_where_a_walk_of_each_byte_finds_it() {
        for filler in [0, SEPARATOR - 1, SEPARATOR + 1, SEPARATOR | 0x80, u8::MAX] {
            for len in 0..=3 * core::mem::size_of::<usize>() + 1 {
                let mut text = alloc::vec![filler; len];
                assert_eq!(separator_at(&text), None, "{filler} {len}");
                for first in 0..len {
                    text[first] = SEPARATOR;
                    assert_eq!(separator_at(&text), Some(first), "{filler} {len}");
                    text[len - 1] = SEPARATOR;
                    assert_eq!(separator_at(&text), Some(first), "{filler} {len}, twice");
                    text[len - 1] = filler;
                    text[first] = filler;
                }
            }
        }
    }

    /// The separator splits on the FIRST `;`, and the prefix is looked up.
    #[test]
    fn a_schema_suffix_keeps_the_prefixs_id() {
        let hint = hint_from_str("text/plain;utf8");
        assert_eq!(hint.packed_id, (4 << 1) | 1);
        assert_eq!(hint.schema.as_deref(), Some(&b"utf8"[..]));
        assert_eq!(hint_to_string(&hint), "text/plain;utf8");
    }

    /// A schema or a prefix of characters of more than one byte is split on the first `;` as
    /// an ASCII one is: the schema keeps its characters whole, and an unknown prefix leaves the
    /// whole text as the schema.
    #[test]
    fn a_multibyte_schema_or_prefix_splits_on_the_first_separator() {
        let hint = hint_from_str("text/plain;\u{e9};x");
        assert_eq!(hint.packed_id, (4 << 1) | 1);
        assert_eq!(hint.schema.as_deref(), Some("\u{e9};x".as_bytes()));
        let unknown = hint_from_str("\u{e9}/plain;x");
        assert_eq!(unknown.packed_id, 1);
        assert_eq!(unknown.schema.as_deref(), Some("\u{e9}/plain;x".as_bytes()));
    }

    /// A schema that is not UTF-8 is held as its bytes, renders byte for byte
    /// as zenoh-pico renders it, and as zenoh renders it under the zenoh-c
    /// dialect (`zenoh/src/api/encoding.rs` @ `std::str::from_utf8(schema).unwrap_or("unknown(non-utf8)")`).
    #[test]
    fn a_schema_that_is_not_utf8_is_kept_as_bytes_and_rendered_per_dialect() {
        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        let hint = hint_from_schema_bytes(4, raw);
        assert_eq!(hint.packed_id, (4 << 1) | 1);
        assert_eq!(hint.schema.as_deref(), Some(raw));
        assert_eq!(hint.schema_text(), None);

        let mut pico = b"text/plain;".to_vec();
        pico.extend_from_slice(raw);
        assert_eq!(hint_to_bytes(&hint), pico);
        assert_eq!(
            hint_to_string_in(&hint, EncodingDialect::ZenohC),
            "text/plain;unknown(non-utf8)"
        );
        // Under the sentinel id zenoh-c renders the schema alone.
        let custom = hint_from_schema_bytes(ENCODING_ID_UNKNOWN, raw);
        assert_eq!(
            hint_to_string_in(&custom, EncodingDialect::ZenohC),
            NON_UTF8_SCHEMA
        );
        // Read back from pico's rendering, it is the same hint.
        assert_eq!(hint_from_bytes(&pico), hint);
        // A prefix that names nothing keeps the whole input under the default id.
        let whole = hint_from_bytes(raw);
        assert_eq!(whole.packed_id, (u32::from(ENCODING_ID_DEFAULT) << 1) | 1);
        assert_eq!(whole.schema.as_deref(), Some(raw));
        // A UTF-8 schema is its own text in every rendering.
        let text = hint_from_parts(4, "utf8");
        assert_eq!(text.schema_text(), Some("utf8"));
        assert_eq!(hint_to_bytes(&text), b"text/plain;utf8".to_vec());
    }

    /// An encoding read where it lies renders as the hint of the same parts does, in each
    /// dialect: with no schema, an empty one, a UTF-8 one and one that is not UTF-8.
    #[test]
    fn parts_render_as_the_hint_of_the_same_parts() {
        let raw: &[u8] = &[0xFF, 0xFE, b'x'];
        let cases: [(u32, Option<&[u8]>); 5] = [
            (4 << 1, None),
            (4 << 1, Some(&[][..])),
            ((4 << 1) | 1, Some(&b"utf8"[..])),
            ((4 << 1) | 1, Some(raw)),
            ((u32::from(ENCODING_ID_UNKNOWN) << 1) | 1, Some(raw)),
        ];
        for (packed_id, schema) in cases {
            let hint = EncodingHint {
                packed_id,
                schema: schema.map(<[u8]>::to_vec),
            };
            for dialect in [EncodingDialect::Pico, EncodingDialect::ZenohC] {
                assert_eq!(
                    parts_to_bytes_in(packed_id, schema, dialect),
                    hint_to_bytes_in(&hint, dialect),
                    "{packed_id} {schema:?}"
                );
            }
            assert_eq!(
                rendered_parts(packed_id, schema).concat(),
                parts_to_bytes(packed_id, schema),
                "the parts are the rendering, {packed_id} {schema:?}"
            );
        }
        assert_eq!(
            parts_to_bytes((4 << 1) | 1, Some(&b"utf8"[..])),
            b"text/plain;utf8".to_vec()
        );
    }
}
