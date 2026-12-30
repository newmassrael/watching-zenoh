// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A SEGMENT PROFILE: the description of the header an application puts in
//! front of each piece when it splits one message of its own over several
//! samples published on one key, and what a reader and a writer do with it per
//! sample.
//!
//! The profile itself (its data model, the description it is read from and
//! every refusal of that description) is read once, when a node is handed it,
//! and is `wz-app-schema`'s (`segment_profile`), built for size; it is
//! re-exported here at the paths it had. What runs per sample is this module's:
//! [`recognise`] reads a payload as a piece, [`crc_over`] takes the CRC of a
//! piece in the profile's cover order, and [`place`] says where a piece sits in
//! its whole. [`roles`] reads a piece's roles with no allocation, for a node
//! that joins transfers into storage it was lent.

pub use wz_app_schema::segment_profile::*;
use wz_session_core::bounded::heap_rows;

use crate::e2e_crc::Digest;

/// Read `payload` as a piece of `profile`, or `None` when it is not one, or the heap has no room
/// for its fields' values.
///
/// What makes a payload a piece is the `equals` fields, and the CRC only when
/// there are none: a damaged piece of a known stream is a fact worth reporting,
/// so where marks exist the CRC is a verdict on the piece, not a condition.
pub fn recognise<'p>(profile: &SegmentProfile, payload: &'p [u8]) -> Option<Piece<'p>> {
    let (header, chunk) = payload.split_at_checked(profile.header_bytes())?;
    let fields = profile.fields();
    let mut values = heap_rows(fields.len()).ok()?;
    for field in fields {
        let value = field.read(header);
        if field.equals.is_some_and(|wanted| wanted != value) {
            return None;
        }
        values.push(value);
    }
    let crc = profile.crc().map(|spec| CrcReading {
        stated: values.get(spec.field).copied().unwrap_or_default(),
        computed: crc_over(profile, spec, header, chunk),
    });
    let fixed = fields.iter().any(|f| f.equals.is_some());
    if !fixed && !crc.is_some_and(|c| c.matches()) {
        return None;
    }
    Some(Piece { values, chunk, crc })
}

/// The CRC `spec` computes over `header` and `chunk`, fed in the order its
/// `cover` lists. The one place that order is applied: a reader checks a
/// piece with it and [`crate::segment_sender`] writes a piece's CRC with it.
pub fn crc_over(profile: &SegmentProfile, spec: &CrcSpec, header: &[u8], chunk: &[u8]) -> u64 {
    let fields = profile.fields();
    let mut digest = Digest::start(&spec.engine);
    for cover in &spec.cover {
        match cover {
            Cover::Field(i) => {
                if let Some(field) = fields.get(*i) {
                    digest.update(field.bytes_in(header));
                }
            }
            Cover::Chunk => digest.update(chunk),
        }
    }
    digest.finish()
}

/// Where `piece` sits in its whole under `profile`: `(total, offset)`, or
/// why it cannot sit anywhere.
pub fn place(profile: &SegmentProfile, piece: &Piece<'_>) -> Result<(u64, u64), Misplaced> {
    // A piece of another profile has no value where this one has a role: it reads as 0, a total
    // that is refused.
    let value = |index: usize| piece.values.get(index).copied().unwrap_or_default();
    let total = value(profile.total());
    let offset = scaled(profile, value(profile.offset()));
    if total == 0 {
        return Err(Misplaced::EmptyTotal);
    }
    if total > profile.total_max() {
        return Err(Misplaced::TotalPastMax);
    }
    if piece.chunk.is_empty() {
        return Err(Misplaced::EmptyChunk);
    }
    let end = offset.and_then(|offset| offset.checked_add(piece.chunk.len() as u64));
    match (offset, end) {
        (Some(offset), Some(end)) if end <= total => Ok((total, offset)),
        _ => Err(Misplaced::PastTotal),
    }
}

/// The byte offset an offset field's `value` names under `profile`; `None`
/// when an index scaled by the segment's bytes overflows, which no whole holds.
fn scaled(profile: &SegmentProfile, value: u64) -> Option<u64> {
    match (profile.offset_unit(), profile.segment_bytes()) {
        (OffsetUnit::Segments, Some(bytes)) => value.checked_mul(bytes),
        _ => Some(value),
    }
}

/// One piece's roles, read with no allocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Roles<'p> {
    /// The transfer field's value.
    pub transfer: u64,
    /// The total field's value.
    pub total: u64,
    /// The offset field's value, in the profile's [`OffsetUnit`].
    pub offset: u64,
    /// Whether the last field flags the transfer's last piece (any value but
    /// 0); `None` when the profile has no such field.
    pub last: Option<bool>,
    /// The bytes after the header.
    pub chunk: &'p [u8],
}

/// `payload` read as a piece of `profile` with no allocation, or `None` when it
/// is not one or when its CRC, which the profile has, does not match.
///
/// Stricter than [`recognise`], which reports a damaged piece of a known stream
/// for a capture to show: a node that joins a piece into a message it hands on
/// has no use for one it cannot trust.
pub fn roles<'p>(profile: &SegmentProfile, payload: &'p [u8]) -> Option<Roles<'p>> {
    let (header, chunk) = payload.split_at_checked(profile.header_bytes())?;
    let fields = profile.fields();
    if fields
        .iter()
        .any(|f| f.equals.is_some_and(|wanted| wanted != f.read(header)))
    {
        return None;
    }
    // Every role names a field of the profile's.
    let read = |index: usize| fields.get(index).map_or(0, |field| field.read(header));
    if let Some(spec) = profile.crc() {
        if read(spec.field) != crc_over(profile, spec, header, chunk) {
            return None;
        }
    }
    Some(Roles {
        transfer: read(profile.transfer()),
        total: read(profile.total()),
        offset: read(profile.offset()),
        last: profile.last().map(|i| read(i) != 0),
        chunk,
    })
}

/// A SYNTHETIC segment profile and a builder of its pieces, for the capture
/// crate's tests and for the fixtures other crates' tests build captures from.
///
/// Deliberately unlike any deployed header: a big-endian mark, a little-endian
/// stream value, a one-byte transfer number, three-byte little-endian size and
/// offset, and a big-endian CRC-16 over everything but itself, chunk last.
///
/// Behind `fixtures` alone: no test of this crate builds a piece, and a
/// `cfg(test)` arm would not reach the crates whose tests do.
#[cfg(feature = "fixtures")]
pub mod synthetic {
    use alloc::vec::Vec;

    use crate::e2e_crc::{Crc, CrcParams, Digest};

    /// The profile's name.
    pub const NAME: &str = "demo-split";

    /// The profile description, on one line as a declaration needs it.
    pub const PROFILE: &str = concat!(
        r#"{"name":"demo-split","segments":{"fields":["#,
        r#"{"name":"mark","bytes":2,"equals":"0xA5C3"},"#,
        r#"{"name":"origin","bytes":2,"order":"little"},"#,
        r#"{"name":"number","bytes":1},"#,
        r#"{"name":"size","bytes":3,"order":"little"},"#,
        r#"{"name":"at","bytes":3,"order":"little"},"#,
        r#"{"name":"check","bytes":2}],"#,
        r#""crc":{"field":"check","width":16,"poly":"0x8005","init":"0x0000","#,
        r#""refin":true,"refout":true,"xorout":"0x0000","#,
        r#""cover":["mark","origin","number","size","at","@chunk"]},"#,
        r#""stream":["origin"],"transfer":"number","total":"size","offset":"at","#,
        r#""total_max":4096}}"#
    );

    /// How many bytes the header spans.
    pub const HEADER_BYTES: usize = 13;

    /// One piece: `chunk` at `at` of a whole of `size` bytes, transfer
    /// `number` of stream `origin`. Its CRC is computed from the model's
    /// parameters directly, not by the reader under test.
    pub fn piece(origin: u16, number: u8, size: u32, at: u32, chunk: &[u8]) -> Vec<u8> {
        let mut covered = Vec::new();
        covered.extend_from_slice(&0xA5C3u16.to_be_bytes());
        covered.extend_from_slice(&origin.to_le_bytes());
        covered.push(number);
        covered.extend_from_slice(&size.to_le_bytes()[..3]);
        covered.extend_from_slice(&at.to_le_bytes()[..3]);
        let crc = Crc::new(CrcParams {
            width: 16,
            poly: 0x8005,
            init: 0,
            refin: true,
            refout: true,
            xorout: 0,
        })
        .expect("a valid CRC model");
        let mut digest = Digest::start(&crc);
        digest.update(&covered);
        digest.update(chunk);
        let check = digest.finish() as u16;
        let mut out = covered;
        out.extend_from_slice(&check.to_be_bytes());
        out.extend_from_slice(chunk);
        out
    }
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use super::{
        place, recognise, roles, Cover, Field, Misplaced, OffsetUnit, Order, Piece, Roles,
        SegmentProfile,
    };
    use crate::e2e_profile::DocError;

    /// Every byte distinct and the top bit set, so a byte out of place or a
    /// sign carried down shows.
    const VALUE: u64 = 0x8877_6655_4433_2211;

    fn field(bytes: usize, order: Order) -> Field {
        Field {
            name: String::from("f"),
            bytes,
            offset: 1,
            order,
            equals: None,
        }
    }

    /// A segment profile whose CRC object is `crc`, every other part valid.
    fn with_crc(crc: &str) -> String {
        alloc::format!(
            concat!(
                r#"{{"name":"t","segments":{{"fields":["#,
                r#"{{"name":"mark","bytes":2,"equals":"0xA5C3"}},"#,
                r#"{{"name":"number","bytes":1}},"#,
                r#"{{"name":"size","bytes":2}},"#,
                r#"{{"name":"at","bytes":2}},"#,
                r#"{{"name":"check","bytes":2}}],"#,
                r#""crc":{},"transfer":"number","total":"size","offset":"at","#,
                r#""total_max":4096}}}}"#
            ),
            crc
        )
    }

    fn crc(field: &str, width: u8, cover: &str) -> String {
        alloc::format!(
            r#"{{"field":"{field}","width":{width},"poly":"0x8005","init":"0x0000","refin":true,"refout":true,"xorout":"0x0000","cover":{cover}}}"#
        )
    }

    fn refused(text: &str) -> (String, String) {
        match SegmentProfile::parse(text) {
            Err(DocError::Invalid { path, reason }) => (path, reason),
            other => panic!("expected a refusal with a place, got {other:?}"),
        }
    }

    #[test]
    fn the_crc_object_is_read_with_the_chunk_word_and_refused_at_its_place() {
        let profile =
            SegmentProfile::parse(&with_crc(&crc("check", 16, r#"["@chunk","mark","size"]"#)))
                .expect("a valid profile");
        let spec = profile.crc().expect("the profile has a CRC");
        assert_eq!(spec.field, 4);
        assert_eq!(spec.cover, [Cover::Chunk, Cover::Field(0), Cover::Field(2)]);

        let cases: [(String, &str, &str); 7] = [
            (
                crc("nope", 16, r#"["@chunk"]"#),
                "/segments/crc/field",
                "no field is called `nope`",
            ),
            (
                crc("mark", 16, r#"["@chunk"]"#),
                "/segments/crc/field",
                "the crc field `mark` holds a fixed value (`equals`): it holds the result",
            ),
            (
                crc("check", 32, r#"["@chunk"]"#),
                "/segments/crc/field",
                "the crc field `check` is 16 bits wide, narrower than the 32-bit CRC",
            ),
            (
                crc("check", 16, "[]"),
                "/segments/crc/cover",
                "the cover list is empty: the CRC would take no input",
            ),
            (
                crc("check", 16, r#"["mark","check"]"#),
                "/segments/crc/cover/1",
                "the crc field `check` is never covered: it holds the result",
            ),
            (
                crc("check", 16, r#"["@chunk","@chunk"]"#),
                "/segments/crc/cover/1",
                "`@chunk` is covered twice",
            ),
            (
                crc("check", 16, r#"["@payload"]"#),
                "/segments/crc/cover/0",
                "no field is called `@payload`",
            ),
        ];
        for (object, path, reason) in cases {
            assert_eq!(
                refused(&with_crc(&object)),
                (String::from(path), String::from(reason)),
                "{object}"
            );
        }
    }

    #[test]
    fn a_field_writes_its_bytes_in_its_order_and_reads_them_back() {
        for order in [Order::Big, Order::Little] {
            for width in 1..=8usize {
                let f = field(width, order);
                let mut header = [0xEEu8; 10];
                f.write(&mut header, VALUE);
                for (i, &byte) in header[1..1 + width].iter().enumerate() {
                    let shift = match order {
                        Order::Big => 8 * (width - 1 - i),
                        Order::Little => 8 * i,
                    };
                    assert_eq!(
                        byte,
                        (VALUE >> shift) as u8,
                        "{order:?} width {width} byte {i}"
                    );
                }
                assert_eq!(
                    header[0], 0xEE,
                    "{order:?} width {width} wrote before the field"
                );
                assert!(
                    header[1 + width..].iter().all(|&b| b == 0xEE),
                    "{order:?} width {width} wrote past the field"
                );
                assert_eq!(
                    f.read(&header),
                    VALUE & f.max_value(),
                    "{order:?} width {width}"
                );
            }
        }
    }
    /// A profile with a mark, a one-byte number, two-byte size and offset, a
    /// one-byte flag and `extra` in place of its last keys, no CRC.
    fn flagged(extra: &str) -> String {
        alloc::format!(
            concat!(
                r#"{{"name":"t","segments":{{"fields":["#,
                r#"{{"name":"mark","bytes":1,"equals":"0x5A"}},"#,
                r#"{{"name":"number","bytes":1}},"#,
                r#"{{"name":"size","bytes":2}},"#,
                r#"{{"name":"at","bytes":2}},"#,
                r#"{{"name":"end","bytes":1}}],"#,
                r#""transfer":"number","total":"size","offset":"at","#,
                r#""total_max":4096{}}}}}"#
            ),
            extra
        )
    }

    /// A payload of `flagged`'s profile: its header, then `chunk`.
    fn payload(number: u8, size: u16, at: u16, end: u8, chunk: &[u8]) -> alloc::vec::Vec<u8> {
        let mut bytes = alloc::vec![0x5A, number];
        bytes.extend_from_slice(&size.to_be_bytes());
        bytes.extend_from_slice(&at.to_be_bytes());
        bytes.push(end);
        bytes.extend_from_slice(chunk);
        bytes
    }

    /// Turned red by a unit read wrong, a segment size taken without its unit
    /// or a unit without its size, or a last role not claimed like the others.
    #[test]
    fn the_offset_unit_its_segment_size_and_the_last_field_are_read_and_refused_at_their_place() {
        let plain = SegmentProfile::parse(&flagged("")).expect("a valid profile");
        assert_eq!(plain.offset_unit(), OffsetUnit::Bytes);
        assert_eq!((plain.segment_bytes(), plain.last()), (None, None));

        let indexed = SegmentProfile::parse(&flagged(
            r#","offset_unit":"segments","segment_bytes":16,"last":"end""#,
        ))
        .expect("a valid profile");
        assert_eq!(indexed.offset_unit(), OffsetUnit::Segments);
        assert_eq!(indexed.segment_bytes(), Some(16));
        assert_eq!(indexed.last(), Some(4));
        let bytes = SegmentProfile::parse(&flagged(r#","offset_unit":"bytes""#))
            .expect("bytes stated is the default");
        assert_eq!(bytes.offset_unit(), OffsetUnit::Bytes);

        let cases: [(&str, &str, &str); 7] = [
            (
                r#","offset_unit":"words""#,
                "/segments/offset_unit",
                "`words` is not an offset unit: write \"bytes\" or \"segments\"",
            ),
            (
                r#","offset_unit":"segments""#,
                "/segments",
                "an offset in segments needs `segment_bytes`, the bytes of the segments it counts",
            ),
            (
                r#","segment_bytes":16"#,
                "/segments/segment_bytes",
                "`segment_bytes` scales an offset in segments, and this profile's offsets are in bytes",
            ),
            (
                r#","offset_unit":"segments","segment_bytes":0"#,
                "/segments/segment_bytes",
                "`segment_bytes` is 1 to 67108864 bytes, this one is 0",
            ),
            (
                r#","last":"at""#,
                "/segments/last",
                "the field `at` is already the offset field: a field has one role",
            ),
            (
                r#","last":"mark""#,
                "/segments/last",
                "the field `mark` holds a fixed value (`equals`), so it cannot be the last field",
            ),
            (r#","last":"nope""#, "/segments/last", "no field is called `nope`"),
        ];
        for (extra, path, reason) in cases {
            assert_eq!(
                refused(&flagged(extra)),
                (String::from(path), String::from(reason)),
                "{extra}"
            );
        }
    }

    /// The refusals of a profile's bounds, byte order and fixed value, in their words at their
    /// place. Turned red by a word or a number of one changed.
    #[test]
    fn a_profiles_bounds_orders_and_fixed_values_are_refused_in_these_words() {
        let profile = |first: &str, total_max: u64| {
            alloc::format!(
                concat!(
                    r#"{{"name":"t","segments":{{"fields":["#,
                    r#"{{"name":"mark","bytes":1,"equals":"0x5A"}},{}"#,
                    r#"{{"name":"number","bytes":1}},"#,
                    r#"{{"name":"size","bytes":2}},"#,
                    r#"{{"name":"at","bytes":2}}],"#,
                    r#""transfer":"number","total":"size","offset":"at","#,
                    r#""total_max":{}}}}}"#
                ),
                first,
                total_max
            )
        };
        let cases: [(String, &str, &str); 4] = [
            (
                profile("", 0),
                "/segments/total_max",
                "`total_max` is 1 to 67108864 bytes, this one is 0",
            ),
            (
                profile(r#"{"name":"tag","bytes":1,"order":"middle"},"#, 4096),
                "/segments/fields/1/order",
                "`middle` is not a byte order: write \"big\" or \"little\"",
            ),
            (
                profile(r#"{"name":"tag","bytes":1,"equals":"0x1FF"},"#, 4096),
                "/segments/fields/1/equals",
                "0x1ff does not fit the field's 1 bytes",
            ),
            (
                String::from(concat!(
                    r#"{"name":"t","segments":{"fields":[],"#,
                    r#""transfer":"number","total":"size","offset":"at","total_max":4096}}"#
                )),
                "/segments/fields",
                "a segment profile has 1 to 32 fields, this one has 0",
            ),
        ];
        for (text, path, reason) in cases {
            assert_eq!(
                refused(&text),
                (String::from(path), String::from(reason)),
                "{text}"
            );
        }
    }

    /// Turned red by an index placed as a byte offset, an index whose
    /// scaling overflows placed anywhere, or a piece with no total placed.
    #[test]
    fn an_offset_in_segments_is_placed_at_the_index_times_the_segment_size() {
        let indexed =
            SegmentProfile::parse(&flagged(r#","offset_unit":"segments","segment_bytes":16"#))
                .expect("a valid profile");
        let bytes = payload(1, 40, 2, 0, &[7u8; 8]);
        let piece = recognise(&indexed, &bytes).expect("a piece");
        assert_eq!(place(&indexed, &piece), Ok((40, 32)));
        let past = payload(1, 40, 3, 0, &[7u8; 8]);
        let piece = recognise(&indexed, &past).expect("a piece");
        assert_eq!(place(&indexed, &piece), Err(Misplaced::PastTotal));

        let plain = SegmentProfile::parse(&flagged("")).expect("a valid profile");
        let piece = recognise(&plain, &bytes).expect("a piece");
        assert_eq!(place(&plain, &piece), Ok((40, 2)));

        let wide = SegmentProfile::parse(&flagged(
            r#","offset_unit":"segments","segment_bytes":67108864"#,
        ))
        .expect("a valid profile");
        let mut huge = payload(1, 40, 0, 0, &[7u8; 8]);
        huge[4..6].copy_from_slice(&u16::MAX.to_be_bytes());
        let piece = recognise(&wide, &huge).expect("a piece");
        assert_eq!(place(&wide, &piece), Err(Misplaced::PastTotal));

        // A piece with no value where the profile has its total: one of another profile's.
        let bare = Piece {
            values: alloc::vec![1],
            chunk: b"x",
            crc: None,
        };
        assert_eq!(place(&plain, &bare), Err(Misplaced::EmptyTotal));
    }

    /// Turned red by a reader that takes a short payload, a mark that differs
    /// or a CRC that does not match, or that reads a role from the wrong field.
    #[test]
    fn roles_are_read_without_allocating_and_only_from_a_trusted_piece() {
        let profile = SegmentProfile::parse(&flagged(r#","last":"end""#)).expect("a profile");
        let bytes = payload(9, 20, 8, 1, b"abcdefghijkl");
        assert_eq!(
            roles(&profile, &bytes),
            Some(Roles {
                transfer: 9,
                total: 20,
                offset: 8,
                last: Some(true),
                chunk: b"abcdefghijkl",
            })
        );
        let first = payload(9, 20, 0, 0, b"abcdefgh");
        assert_eq!(roles(&profile, &first).map(|r| r.last), Some(Some(false)));
        let plain = SegmentProfile::parse(&flagged("")).expect("a profile");
        assert_eq!(roles(&plain, &bytes).map(|r| r.last), Some(None));
        assert_eq!(roles(&profile, &bytes[..6]), None);
        let mut marked = bytes.clone();
        marked[0] = 0x5B;
        assert_eq!(roles(&profile, &marked), None);
        let header_only = payload(9, 20, 8, 1, b"");
        assert_eq!(
            roles(&profile, &header_only).map(|r| r.chunk.len()),
            Some(0)
        );

        let checked = SegmentProfile::parse(&with_crc(&crc(
            "check",
            16,
            r#"["mark","number","size","at","@chunk"]"#,
        )))
        .expect("a profile with a CRC");
        let mut piece = alloc::vec![0xA5, 0xC3, 4, 0, 3, 0, 0, 0, 0, b'x', b'y', b'z'];
        let spec = checked.crc().expect("a CRC");
        let crc = super::crc_over(&checked, spec, &piece[..9], &piece[9..]);
        checked.fields()[spec.field].write(&mut piece, crc);
        assert_eq!(roles(&checked, &piece).map(|r| r.transfer), Some(4));
        piece[10] ^= 1;
        assert_eq!(roles(&checked, &piece), None);
        assert!(recognise(&checked, &piece).is_some());
    }
}
