// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The zenoh ENCODING id table — the wire vocabulary, hoisted here in R311y617.
//!
//! ## Why it moved
//!
//! The table INDEX is the wire value, so this is protocol vocabulary in exactly
//! the sense [`crate::wire_const`] is, and it lived in `wz-capi-core` only
//! because the C ABIs needed it first. That crate sits on `wz-runtime-tokio`,
//! which put the table out of reach of every `no_std` consumer — including
//! `wz-capture`, whose payload sub-decoder has to name the encoding a Put
//! DECLARES before it can say whether the bytes match the declaration.
//!
//! The alternative was a second transcription, which is the one thing the
//! table's own documentation refuses: two copies of one wire table drift
//! silently, invisible to every test either crate writes about itself and
//! visible to every peer. So the table moved DOWN to the crate both halves
//! already depend on, and `wz_capi_core::encoding_ids` re-exports it — the
//! pico oracle (`wz-capi-pico/tests/pico_pure_function_oracle.rs`, which feeds
//! entry `i` to the REAL `libzenohpico.so` and asserts pico assigns id `i`)
//! keeps its grip on the SAME constant rather than on a copy of it.
//!
//! ## What did NOT move
//!
//! `EncodingHint` construction and `EncodingDialect` stay in `wz-capi-core`.
//! They are ABI-shaped: the dialect exists because zenoh-c and zenoh-pico
//! disagree about how to render an unrecognised label, which is a question
//! about the two C libraries and not about the wire.

use crate::packed_names::{packed_len, PackedNames};

/// zenoh-pico's `ENCODING_VALUES_ID_TO_STR` (`src/api/encoding.c:89`), 53
/// entries, index = encoding id.
///
/// Order IS the contract — the index is what goes on the wire — so it is
/// pinned entry-for-entry against `libzenohpico.so` rather than eyeballed. A
/// `from_str -> to_string` round trip reads this table in BOTH directions and
/// is therefore invariant under any permutation, which a damage probe
/// demonstrated by swapping two entries and staying green; the oracle test
/// feeds entry `i` to the REAL pico and asserts pico assigns it id `i`, which
/// is the only non-circular check. Read at run time through [`ENCODING_NAMES`].
pub const ENCODING_ID_TO_STR: [&str; 53] = [
    "zenoh/bytes",
    "zenoh/string",
    "zenoh/serialized",
    "application/octet-stream",
    "text/plain",
    "application/json",
    "text/json",
    "application/cdr",
    "application/cbor",
    "application/yaml",
    "text/yaml",
    "text/json5",
    "application/python-serialized-object",
    "application/protobuf",
    "application/java-serialized-object",
    "application/openmetrics-text",
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/bmp",
    "image/webp",
    "application/xml",
    "application/x-www-form-urlencoded",
    "text/html",
    "text/xml",
    "text/css",
    "text/javascript",
    "text/markdown",
    "text/csv",
    "application/sql",
    "application/coap-payload",
    "application/json-patch+json",
    "application/json-seq",
    "application/jsonpath",
    "application/jwt",
    "application/mp4",
    "application/soap+xml",
    "application/yang",
    "audio/aac",
    "audio/flac",
    "audio/mp4",
    "audio/ogg",
    "audio/vorbis",
    "video/h261",
    "video/h263",
    "video/h264",
    "video/h265",
    "video/h266",
    "video/mp4",
    "video/ogg",
    "video/raw",
    "video/vp8",
    "video/vp9",
];

/// [`ENCODING_ID_TO_STR`] packed ([`crate::packed_names`]): what a reader at run time reads an id's
/// text from, so the library holds no table of the texts' addresses. Each text ends in a zero byte
/// in a build that hands one out as a C string (`encoding-names-ended`).
pub static ENCODING_NAMES: PackedNames<
    { ENCODING_ID_TO_STR.len() },
    { packed_len(&ENCODING_ID_TO_STR) + ENCODING_ID_TO_STR.len() * NAME_ENDS },
    NAME_ENDS,
> = PackedNames::new(ENCODING_ID_TO_STR);

/// How many zero bytes end each text of [`ENCODING_NAMES`].
const NAME_ENDS: usize = cfg!(feature = "encoding-names-ended") as usize;

/// zenoh-pico's `ENCODING_SCHEMA_SEPARATOR` (`src/api/encoding.c:25`).
pub const SCHEMA_SEPARATOR: char = ';';

/// zenoh-pico's `_Z_ENCODING_ID_DEFAULT` — `zenoh/bytes`, id 0.
pub const ENCODING_ID_DEFAULT: u16 = 0;

/// zenoh-c's sentinel for a label that names no table entry.
///
/// MEASURED, not assumed: `zc_internal_encoding_get_data` on the real
/// `libzenohc.so` reports `id=65535` for `wz/unknown` and for `text/pla`,
/// against `id=4` for `text/plain`.
pub const ENCODING_ID_UNKNOWN: u16 = 65535;

/// How many bits a place in [`NAMED_AT`] is.
const PLACE_BITS: u32 = 7;

/// A name's place in [`NAMED_AT`]: its last eight bytes and its length, spread by a multiplier that
/// keeps each name of [`ENCODING_ID_TO_STR`] at a place of its own, which the table's making asserts.
/// `None` for a text shorter than every name.
const fn place_of(text: &[u8]) -> Option<usize> {
    const SPREAD: u64 = 0xb44f_6eff_70c1_d14d;
    match text.last_chunk::<8>() {
        Some(tail) => {
            let key = u64::from_le_bytes(*tail) ^ text.len() as u64;
            Some((key.wrapping_mul(SPREAD) >> (u64::BITS - PLACE_BITS)) as usize)
        }
        None => None,
    }
}

/// The id of the name at each place, `u8::MAX`, which is no id, where there is none. A name that is
/// shorter than a place is reckoned from, or that meets another at its place, does not compile.
static NAMED_AT: [u8; 1 << PLACE_BITS] = {
    let mut ids = [u8::MAX; 1 << PLACE_BITS];
    assert!(
        ENCODING_ID_TO_STR.len() < u8::MAX as usize,
        "an id is a byte"
    );
    let mut id = 0;
    while id < ENCODING_ID_TO_STR.len() {
        match place_of(ENCODING_ID_TO_STR[id].as_bytes()) {
            Some(place) => {
                assert!(ids[place] == u8::MAX, "two names meet at one place");
                ids[place] = id as u8;
            }
            None => panic!("a name is too short to have a place"),
        }
        id += 1;
    }
    ids
};

/// Whether two texts of eight bytes or more are one, a word at a time: a name is too short for a
/// call to compare it by.
#[inline(always)]
fn is_same_name(name: &[u8], candidate: &[u8]) -> bool {
    // The last word ends the text, and begins inside the word before it where the length is no whole
    // number of words; the words before it are those that start in the bytes it leaves.
    name.len() == candidate.len()
        && name.last_chunk::<8>() == candidate.last_chunk::<8>()
        && name
            .as_chunks::<8>()
            .0
            .iter()
            .zip(candidate.as_chunks::<8>().0)
            .take(name.len().saturating_sub(1) / 8)
            .all(|(named, given)| u64::from_ne_bytes(*named) == u64::from_ne_bytes(*given))
}

/// The id of the name that is the whole of `candidate`: found at its place and compared there alone.
#[inline(always)]
pub fn id_of_name(candidate: &[u8]) -> Option<u16> {
    let id = *NAMED_AT.get(place_of(candidate)?)?;
    is_same_name(ENCODING_NAMES.bytes(usize::from(id))?, candidate).then_some(u16::from(id))
}

/// The id of the first name `start` begins, compared with each in turn; none for an empty one.
pub fn id_begun_by(start: &[u8]) -> Option<u16> {
    if start.is_empty() {
        return None;
    }
    (0..ENCODING_NAMES.len())
        .position(|id| {
            ENCODING_NAMES
                .bytes(id)
                .is_some_and(|name| name.starts_with(start))
        })
        .map(|id| id as u16)
}

/// The table index for `candidate`, or `None`.
///
/// zenoh-pico compares with `strncmp(schema, TABLE[i], len)` — a PREFIX compare
/// of exactly `len` bytes — so a candidate shorter than the table entry can
/// match it (`"text/j"` matches `"text/json"`). That is upstream's behaviour and
/// it is reproduced rather than corrected: a lookup that disagreed with pico
/// about which id a string means would put a different byte on the wire, which
/// is the one thing this module exists to prevent.
///
/// A whole name is found at its place; no name begins one before it, so the first entry it begins is
/// itself. Only a text that is no name is compared with each.
///
/// An empty candidate names no id, though every name starts with it: zenoh-pico looks up none
/// (`vendor/zenoh-pico/src/api/encoding.c` @ `if (pos != 0) {`), and so a text that begins with the
/// separator is kept whole.
pub fn lookup_id(candidate: &[u8]) -> Option<u16> {
    id_of_name(candidate).or_else(|| id_begun_by(candidate))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The packed table names each id as the authored one does, and the lookup reads it. Turned red
    /// by an id whose packed text is not its entry, or a lookup that reads another table.
    #[test]
    fn the_packed_table_is_the_authored_one() {
        assert!(ENCODING_NAMES.iter().eq(ENCODING_ID_TO_STR.iter().copied()));
        assert_eq!(ENCODING_NAMES.get(ENCODING_ID_TO_STR.len()), None);
        for (id, text) in ENCODING_ID_TO_STR.iter().enumerate() {
            assert_eq!(ENCODING_NAMES.get(id), Some(*text));
        }
        assert_eq!(lookup_id(b"text/plain"), Some(4));
        assert_eq!(
            lookup_id(b"text/j"),
            Some(6),
            "a prefix matches, as pico's strncmp does"
        );
        assert_eq!(lookup_id(b"wz/unknown"), None);
        assert_eq!(lookup_id(b""), None);
        assert_eq!(
            lookup_id(&[b't', b'e', 0xff]),
            None,
            "bytes that are no text"
        );
    }

    /// A candidate has the id a compare with every name in turn gives it, the first it begins, for each
    /// name, each start of one, each name with a byte more and each with one byte another. Turned red by a
    /// name at another's place, by a name that begins one before it, or by a byte no compare reads.
    #[test]
    fn a_look_up_answers_as_a_compare_with_each_name_in_turn() {
        let in_turn = |candidate: &[u8]| {
            ENCODING_ID_TO_STR
                .iter()
                .position(|name| name.as_bytes().starts_with(candidate))
                .map(|id| id as u16)
        };
        for name in ENCODING_ID_TO_STR.map(str::as_bytes) {
            for end in 1..=name.len() {
                let start = &name[..end];
                assert_eq!(lookup_id(start), in_turn(start));
                assert_eq!(id_begun_by(start), in_turn(start));
                // A name may begin another, so a start is looked for among the names themselves.
                let whole = ENCODING_ID_TO_STR
                    .iter()
                    .position(|name| name.as_bytes() == start)
                    .map(|id| id as u16);
                assert_eq!(id_of_name(start), whole, "{start:?}");
            }
            let mut longer = [b'x'; 64];
            longer[..name.len()].copy_from_slice(name);
            let longer = &longer[..name.len() + 1];
            assert_eq!(lookup_id(longer), None);
            assert_eq!(in_turn(longer), None);
            for at in 0..name.len() {
                let mut other = [0; 64];
                let other = &mut other[..name.len()];
                other.copy_from_slice(name);
                other[at] ^= 1;
                assert_eq!(lookup_id(other), in_turn(other), "{name:?} at {at}");
            }
        }
    }
}
