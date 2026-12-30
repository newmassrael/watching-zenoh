// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A SEGMENT PROFILE: the description of the header an APPLICATION puts in
//! front of each piece when it splits one message of its own over several
//! samples published on one key, handed over by the caller.
//!
//! # What kind of splitting this is
//!
//! Not zenoh's. A transport `Fragment` chain is the protocol's, and the capture
//! crate joins it under `above_transport`. Some senders split ABOVE zenoh
//! instead: a message larger than they will put in one sample is cut into
//! chunks, and each chunk goes out as an ordinary `Put` on the message's own
//! key, its payload a small header (where the chunk sits in the whole, how
//! large the whole is, which transfer it belongs to, a check value) followed by
//! the chunk. To zenoh these are unrelated samples; only a reader that knows the header sees one
//! message, and only after the pieces are joined does the message's own
//! framing (an end-to-end protection header, a serialized body) start.
//!
//! # Why nothing is hard-coded
//!
//! For the reason [`crate::e2e_profile`] gives: this repository is public, and
//! a header's marks, widths and order are that deployment's. A profile is DATA,
//! declared once in the declaration text, and the workspace's tests run on
//! synthetic profiles deliberately unlike any deployed one.
//!
//! # The description
//!
//! ```text
//! {
//!   "name": "split-a",
//!   "segments": {
//!     "fields": [                          // wire order from byte 0, no gaps
//!       {"name": "mark",   "bytes": 2, "order": "little", "equals": "0x5A5A"},
//!       {"name": "origin", "bytes": 4, "order": "little"},
//!       {"name": "number", "bytes": 2, "order": "little"},
//!       {"name": "check",  "bytes": 4, "order": "little"},
//!       {"name": "size",   "bytes": 4, "order": "little"},
//!       {"name": "at",     "bytes": 4, "order": "little"}
//!     ],
//!     "crc": {"field": "check", "width": 32, "poly": "0x04C11DB7",
//!             "init": "0xFFFFFFFF", "refin": true, "refout": true,
//!             "xorout": "0xFFFFFFFF",
//!             "cover": ["mark", "origin", "number", "size", "at", "@chunk"]},
//!     "stream": ["origin"],
//!     "transfer": "number",
//!     "total": "size",
//!     "offset": "at",
//!     "total_max": 1048576
//!   }
//!
//!   // optional: "offset_unit": "segments", "segment_bytes": 1024,
//!   //           "last": "<field>"
//! }
//! ```
//!
//! * `fields[].bytes` is 1 to 8; `order` is `"big"` (the default) or
//!   `"little"`, and says how the field's bytes make its value. `equals`
//!   (optional) is a value the field MUST hold for a payload to be a piece at
//!   all: the marks a sender writes so a reader can tell its header from any
//!   other payload.
//! * `crc` (optional) is the CRC model of [`crate::crc_table`] and the field it
//!   is written to. `cover` is the feeding order: field names, each fed as its
//!   bytes stand on the wire, and `"@chunk"` for the bytes after the header.
//! * `stream` names the fields that, with the sender and the key, tell one
//!   stream of transfers from another (a value a sender draws when it starts,
//!   say); it may be empty. `transfer` names the field that numbers the
//!   messages of one stream: a piece with a new number ends the stream's
//!   previous transfer, joined or not. `total` is the length of the whole
//!   message in bytes and `offset` where this piece's chunk starts in it.
//! * `offset_unit` (optional) is `"bytes"`, the default, or `"segments"`: an
//!   offset that counts segments, the chunk's index, which a reader scales by
//!   `segment_bytes`. That key states a segment's bytes and is required with
//!   `"segments"` and refused without it, so a piece is placed by its profile
//!   alone.
//! * `last` (optional) names a field that holds 1 on a transfer's last piece
//!   and 0 on the others. A node that joins transfers into fixed storage
//!   refuses a piece whose flag disagrees with where its chunk ends.
//! * `total_max` is the largest whole this profile admits, at most
//!   [`MAX_TOTAL_BYTES`]. It is what bounds the memory a reader keeps for one
//!   transfer it is joining, so it is required rather than guessed.
//!
//! # What makes a payload a piece
//!
//! A payload at least as long as the header whose `equals` fields all hold
//! their values. The CRC is then a VERDICT on the piece, not a condition for
//! being one: a damaged piece of a known stream is a fact worth reporting, and
//! dropping it as "not a piece" would turn it into a hole nobody can explain.
//! A profile with no `equals` has nothing else to recognise a piece by, so
//! there the CRC is the condition, and a profile with neither is refused.
//!
//! A profile is read by the workspace's one JSON reader with the bounds and
//! the refusals of [`crate::e2e_profile`]: an unknown key, a repeated key, a
//! field that does not exist, a role given to two fields, a value that does
//! not fit its field, and every other inconsistency is refused with a JSON
//! pointer to the place.
//!
//! # Where it lives
//!
//! A segment profile is read once, when a node is handed it, so the data model
//! and its reader are this crate's, built for size; `wz_app_frame::segment_profile`
//! re-exports them. Reading a payload as a piece, the CRC over a piece and where
//! a piece sits run per sample and are `wz-app-frame`'s functions of a
//! profile; the small accessors they read the profile by are `#[inline]`, so
//! their code is made where they are called.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{heap_rows, push_heap_row};
use wz_session_core::byte_cells::zeroed_bytes;
use wz_session_core::json5::Json5Value;
use wz_session_core::text_out::Hex;

use crate::crc_table::{width_mask, Crc};
use crate::e2e_profile::{
    field_called, read_crc_object, read_field_head, read_json, read_own_name, Covered, CrcFields,
    DocError, Members, Pointer, MAX_FIELDS,
};
use crate::json_doc::{kept_text, Refused};
pub use crate::layout_table::Order;
use crate::message_layout::{read_equals, read_order};
use crate::refusal;

/// The largest whole message a segment profile may admit, in bytes.
///
/// A reader joining a transfer holds its whole message until it closes, so
/// this is the ceiling on what one open transfer can make it hold.
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// The key under which a definition's JSON names itself a segment profile.
///
/// What tells `#name={"name":..,"segments":{..}}` from an end-to-end profile
/// definition, which has no such key.
pub const SEGMENTS_KEY: &str = "segments";

/// The `cover` entry that stands for the chunk.
pub const CHUNK: &str = "@chunk";

/// What a piece's offset field counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OffsetUnit {
    /// Bytes: the offset is where the chunk starts. The default.
    #[default]
    Bytes,
    /// Segments: the offset is the chunk's index, every chunk before it
    /// [`SegmentProfile::segment_bytes`] long.
    Segments,
}

/// One header field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The field's name, unique within the profile.
    pub name: String,
    /// Width on the wire, 1 to 8 bytes.
    pub bytes: usize,
    /// Offset from the start of the payload.
    pub offset: usize,
    /// How the bytes make the value.
    pub order: Order,
    /// The value the field must hold for the payload to be a piece.
    pub equals: Option<u64>,
}

impl Field {
    /// The field's value in `header`, which holds at least the whole header.
    #[inline]
    pub fn read(&self, header: &[u8]) -> u64 {
        self.order.read(self.bytes_in(header))
    }

    /// The field's bytes in `header`: all of them in one that holds the whole header, and what
    /// of them a shorter one holds.
    #[inline]
    pub fn bytes_in<'h>(&self, header: &'h [u8]) -> &'h [u8] {
        let rest = header.get(self.offset..).unwrap_or_default();
        rest.get(..self.bytes).unwrap_or(rest)
    }

    /// The largest value the field's bytes hold.
    #[inline]
    pub fn max_value(&self) -> u64 {
        width_mask((self.bytes * 8) as u8)
    }

    /// Write `value` into the field's bytes of `header`, which holds at least
    /// the whole header: the inverse of [`Self::read`]. Bits past the field's
    /// width are not written, so a caller that must not lose them checks
    /// [`Self::max_value`] first.
    #[inline]
    pub fn write(&self, header: &mut [u8], value: u64) {
        let rest = header.get_mut(self.offset..).unwrap_or_default();
        let bytes = self.bytes.min(rest.len());
        if let Some(at) = rest.get_mut(..bytes) {
            self.order.write(at, value);
        }
    }
}

/// What the CRC is taken over, in feeding order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// The wire bytes of the field at this index of [`SegmentProfile::fields`].
    Field(usize),
    /// The bytes after the header.
    Chunk,
}

/// The CRC of a segment profile.
#[derive(Debug, Clone)]
pub struct CrcSpec {
    /// Index of the field the CRC is written to.
    pub field: usize,
    /// The engine, built from the profile's parameters once, when the profile
    /// is read, in a block of its own that the profile's readers pass up by
    /// its pointer.
    pub engine: Box<Crc>,
    /// What is fed, in this order.
    pub cover: Vec<Cover>,
}

/// A validated segment profile.
#[derive(Debug, Clone)]
pub struct SegmentProfile {
    name: String,
    fields: Vec<Field>,
    header_bytes: usize,
    crc: Option<CrcSpec>,
    stream: Vec<usize>,
    transfer: usize,
    total: usize,
    offset: usize,
    offset_unit: OffsetUnit,
    segment_bytes: Option<u64>,
    last: Option<usize>,
    total_max: u64,
}

/// What the CRC said about one piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CrcReading {
    /// The value the piece's CRC field holds.
    pub stated: u64,
    /// The value computed over what the profile covers.
    pub computed: u64,
}

impl CrcReading {
    /// Whether the two agree.
    #[inline]
    pub fn matches(&self) -> bool {
        self.stated == self.computed
    }
}

/// One payload read as a piece.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece<'p> {
    /// The value of every field, in the profile's order.
    pub values: Vec<u64>,
    /// The bytes after the header.
    pub chunk: &'p [u8],
    /// What the CRC said, when the profile has one.
    pub crc: Option<CrcReading>,
}

/// Why a piece cannot be placed in a whole, though it is a piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misplaced {
    /// The whole it claims is empty.
    EmptyTotal,
    /// The whole it claims is larger than the profile admits.
    TotalPastMax,
    /// It carries no chunk.
    EmptyChunk,
    /// Its chunk runs past the end of the whole it claims.
    PastTotal,
}

impl Misplaced {
    /// The word a machine reads for this reason.
    pub const fn word(self) -> &'static str {
        match self {
            Self::EmptyTotal => "empty_total",
            Self::TotalPastMax => "total_past_max",
            Self::EmptyChunk => "empty_chunk",
            Self::PastTotal => "past_total",
        }
    }
}

impl SegmentProfile {
    /// Whether `text` is a segment profile definition rather than another kind
    /// of profile: a JSON object with a [`SEGMENTS_KEY`] member. Text that is
    /// not a JSON object answers `false` and is left to the other reader, whose
    /// refusal then names it.
    pub fn is_segment_profile(text: &str) -> bool {
        matches!(
            read_json(text),
            Ok(Json5Value::Object(entries)) if entries.iter().any(|(k, _)| k == SEGMENTS_KEY)
        )
    }

    /// Read and validate a segment profile from JSON text.
    pub fn parse(text: &str) -> Result<Self, DocError> {
        Self::from_tree(&read_json(text)?)
    }

    /// Read and validate a segment profile from a document already read, as [`Self::parse`]
    /// reads the document of its text: a profile that stands inside a larger document is read
    /// where it stands, with no text written and read again.
    pub fn from_tree(root: &Json5Value) -> Result<Self, DocError> {
        let mut made = Self::NOTHING;
        made.read(root)?;
        Ok(made)
    }

    /// A profile nothing was read into.
    const NOTHING: Self = Self {
        name: String::new(),
        fields: Vec::new(),
        header_bytes: 0,
        crc: None,
        stream: Vec::new(),
        transfer: 0,
        total: 0,
        offset: 0,
        offset_unit: OffsetUnit::Bytes,
        segment_bytes: None,
        last: None,
        total_max: 0,
    };

    /// The header every piece of a sender starts from: the `equals` values and those
    /// `values_text` states written, every other byte 0.
    ///
    /// # Errors
    ///
    /// The refusal of a values text that states a field the profile or the mechanism writes, names
    /// a field the profile does not have, holds a value past its field, or leaves one of the
    /// caller's fields out, at its place.
    pub fn stated_header(&self, values_text: &str) -> Result<Vec<u8>, DocError> {
        self.state(values_text).map_err(DocError::from)
    }

    #[inline(never)]
    fn state(&self, values_text: &str) -> Result<Vec<u8>, Refused> {
        let root = read_json(values_text)?;
        let doc = Pointer::text("");
        let entries = doc.named(&root)?;
        let mut header = zeroed_bytes(self.header_bytes).ok_or(Refused::NO_ROOM)?;
        for field in &self.fields {
            if let Some(value) = field.equals {
                field.write(&mut header, value);
            }
        }
        for (key, value) in entries {
            let at = doc.key(key);
            let Some(index) = self.fields.iter().position(|f| f.name == *key) else {
                return Err(at.refuse_named("the profile has no field called `", key, "`"));
            };
            if let Some(why) = self.written_by(index) {
                return Err(refusal![
                    at,
                    "the field `",
                    key,
                    "` ",
                    why,
                    ": it cannot be stated"
                ]);
            }
            let value = at.read_uint(value)?;
            let field = &self.fields[index];
            if value > field.max_value() {
                return Err(refusal![
                    at,
                    Hex(value),
                    " does not fit the field's ",
                    field.bytes,
                    " bytes"
                ]);
            }
            field.write(&mut header, value);
        }
        for (index, field) in self.fields.iter().enumerate() {
            let stated = entries.iter().any(|(key, _)| *key == field.name);
            if !stated && self.written_by(index).is_none() {
                return Err(doc.key(&field.name).refuse_named(
                    "the field `",
                    &field.name,
                    "` is not stated: every field the profile and the mechanism do not write \
                     needs a value",
                ));
            }
        }
        Ok(header)
    }

    /// What writes the field at `index`, as a refusal says it, where that is not the caller.
    #[inline(never)]
    fn written_by(&self, index: usize) -> Option<&'static str> {
        Some(if self.fields.get(index)?.equals.is_some() {
            "holds the profile's fixed value (`equals`)"
        } else if index == self.transfer {
            "is the transfer field, which the sender numbers"
        } else if index == self.total {
            "is the total field, which holds the message's length"
        } else if index == self.offset {
            "is the offset field, which holds where each chunk starts"
        } else if self.last == Some(index) {
            "is the last field, which flags the last piece"
        } else if self.crc.as_ref().is_some_and(|crc| crc.field == index) {
            "is the crc field, which holds the computed CRC"
        } else {
            return None;
        })
    }

    /// Read `root` into this profile, which has nothing yet.
    // Out of line, so the reader stays one body of this crate, which runs once and is built for
    // size, and is not made again inside a door that is built for speed. What is read goes where
    // it stays as it is read: a refusal then lets go of it in one place, not at every step.
    #[inline(never)]
    fn read(&mut self, root: &Json5Value) -> Result<(), Refused> {
        let doc = Pointer::text("");
        let members = doc.members(root, "name, segments")?;
        self.name = kept_text(read_own_name(&members)?)?;

        let path = Pointer::text("/segments");
        let body = path.members(
            members.required(SEGMENTS_KEY)?,
            "fields, crc, stream, transfer, total, offset, offset_unit, segment_bytes, last, \
             total_max",
        )?;
        read_fields(&body, &mut self.fields)?;
        self.header_bytes = self.fields.iter().map(|f| f.bytes).sum();
        if let Some(value) = body.get("crc") {
            self.crc = Some(read_crc(value, &path.key("crc"), &self.fields)?);
        }
        if self.crc.is_none() && self.fields.iter().all(|f| f.equals.is_none()) {
            return Err(path.refuse(
                "the profile has no `equals` field and no `crc`: nothing would tell a piece \
                 from any other payload",
            ));
        }

        // The roles. Each names one field, none of them the CRC's, none of them
        // a field with a fixed value, and no field takes two.
        let mut taken = Taken {
            fields: &self.fields,
            roles: Vec::new(),
        };
        if let Some(crc) = &self.crc {
            push_heap_row(&mut taken.roles, (crc.field, "crc"))?;
        }
        self.transfer = taken.member(&body, "transfer")?;
        self.total = taken.member(&body, "total")?;
        self.offset = taken.member(&body, "offset")?;
        if let Some(value) = body.get("stream") {
            let at = path.key("stream");
            for (i, item) in at.array(value)?.iter().enumerate() {
                let here = at.index(i);
                let name = here.read_string(item)?;
                push_heap_row(&mut self.stream, taken.claim(name, "stream", &here)?)?;
            }
        }
        if body.get("last").is_some() {
            self.last = Some(taken.member(&body, "last")?);
        }
        self.total_max = read_bytes(&body, "total_max", "`total_max` is")?;
        (self.offset_unit, self.segment_bytes) = read_unit(&body)?;
        Ok(())
    }

    /// The profile's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The header fields in wire order.
    #[inline]
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }

    /// How many bytes the header spans.
    #[inline]
    pub fn header_bytes(&self) -> usize {
        self.header_bytes
    }

    /// The CRC, when the profile has one.
    #[inline]
    pub fn crc(&self) -> Option<&CrcSpec> {
        self.crc.as_ref()
    }

    /// The indices of the fields that tell one stream of transfers from another.
    #[inline]
    pub fn stream(&self) -> &[usize] {
        &self.stream
    }

    /// The index of the field that numbers the transfers of a stream.
    #[inline]
    pub fn transfer(&self) -> usize {
        self.transfer
    }

    /// The index of the field that holds the whole message's length.
    #[inline]
    pub fn total(&self) -> usize {
        self.total
    }

    /// The index of the field that holds where the chunk starts.
    #[inline]
    pub fn offset(&self) -> usize {
        self.offset
    }

    /// What the offset field counts.
    #[inline]
    pub fn offset_unit(&self) -> OffsetUnit {
        self.offset_unit
    }

    /// The bytes of a segment an offset in [`OffsetUnit::Segments`] is scaled by;
    /// `None` for an offset in bytes.
    #[inline]
    pub fn segment_bytes(&self) -> Option<u64> {
        self.segment_bytes
    }

    /// The index of the field that flags a transfer's last piece, when the
    /// profile has one.
    #[inline]
    pub fn last(&self) -> Option<usize> {
        self.last
    }

    /// The largest whole message this profile admits.
    #[inline]
    pub fn total_max(&self) -> u64 {
        self.total_max
    }
}

/// The offset's unit and, for one in segments, the segment's bytes: required
/// with `"segments"` and refused with `"bytes"`, so a value never stands
/// unread.
fn read_unit(body: &Members<'_>) -> Result<(OffsetUnit, Option<u64>), Refused> {
    let not = "an offset unit: write \"bytes\" or \"segments\"";
    let unit = match body.choice("offset_unit", "bytes, segments", not)? {
        0 => OffsetUnit::Bytes,
        _ => OffsetUnit::Segments,
    };
    let bytes = match (unit, body.get("segment_bytes")) {
        (OffsetUnit::Bytes, None) => None,
        (OffsetUnit::Bytes, Some(_)) => {
            return Err(body.key("segment_bytes").refuse(
                "`segment_bytes` scales an offset in segments, and this profile's offsets are \
                 in bytes",
            ))
        }
        (OffsetUnit::Segments, None) => {
            return Err(body.at().refuse(
                "an offset in segments needs `segment_bytes`, the bytes of the segments it \
                 counts",
            ))
        }
        (OffsetUnit::Segments, Some(_)) => {
            Some(read_bytes(body, "segment_bytes", "`segment_bytes` is")?)
        }
    };
    Ok((unit, bytes))
}

/// The member `key` of `body`, a number of bytes a message may have: 1 to [`MAX_TOTAL_BYTES`],
/// refused otherwise as what `what` says it is.
#[inline(never)]
pub(crate) fn read_bytes(body: &Members<'_>, key: &str, what: &str) -> Result<u64, Refused> {
    let bytes = body.uint(key)?;
    body.key(key)
        .check_range(bytes, MAX_TOTAL_BYTES, what, " bytes")
}

/// The roles of a profile's fields, as they are read.
struct Taken<'f> {
    fields: &'f [Field],
    /// The fields that have a role, and which.
    roles: Vec<(usize, &'static str)>,
}

impl Taken<'_> {
    /// Give the field the member `role` of `body` names that role, and answer which it is.
    fn member(&mut self, body: &Members<'_>, role: &'static str) -> Result<usize, Refused> {
        self.claim(body.string(role)?, role, &body.key(role))
    }

    /// Give the field called `name` the role `role`, and answer which it is, refusing a field that
    /// already has one or that holds a fixed value (a role names a field whose value varies from
    /// piece to piece or from sender to sender).
    #[inline(never)]
    fn claim(
        &mut self,
        name: &str,
        role: &'static str,
        path: &Pointer<'_>,
    ) -> Result<usize, Refused> {
        let index = field_called(&self.fields, name, path)?;
        if let Some((_, earlier)) = self.roles.iter().find(|(i, _)| *i == index) {
            return Err(refusal![
                path,
                "the field `",
                name,
                "` is already the ",
                *earlier,
                " field: a field has one role"
            ]);
        }
        if self.fields[index].equals.is_some() {
            return Err(refusal![
                path,
                "the field `",
                name,
                "` holds a fixed value (`equals`), so it cannot be the ",
                role,
                " field"
            ]);
        }
        push_heap_row(&mut self.roles, (index, role))?;
        Ok(index)
    }
}

#[inline(never)]
fn read_fields(body: &Members<'_>, fields: &mut Vec<Field>) -> Result<(), Refused> {
    let path = body.key("fields");
    let items = path.array(body.required("fields")?)?;
    path.check_count(items.len(), MAX_FIELDS, "a segment profile", "fields")?;
    let mut offset = 0usize;
    for (i, item) in items.iter().enumerate() {
        let here = path.index(i);
        let field = here.members(item, "name, bytes, order, equals")?;

        let named = |name: &str| fields.iter().any(|f| f.name == name);
        let (name, bytes) = read_field_head(&field, &named)?;
        let order = read_order(&field)?;
        let equals = read_equals(&field, bytes)?;
        let read = Field {
            name: kept_text(name)?,
            bytes,
            offset,
            order,
            equals,
        };
        push_heap_row(fields, read)?;
        offset += bytes;
    }
    Ok(())
}

impl CrcFields for &[Field] {
    fn index_of(&self, name: &str) -> Option<usize> {
        self.iter().position(|f| f.name == name)
    }

    fn bytes_of(&self, index: usize) -> usize {
        self[index].bytes
    }

    fn may_hold_crc(&self, index: usize, path: &Pointer<'_>) -> Result<(), Refused> {
        if self[index].equals.is_some() {
            return Err(refusal![
                path,
                "the crc field `",
                self[index].name,
                "` holds a fixed value (`equals`): it holds the result"
            ]);
        }
        Ok(())
    }

    fn body(&self) -> &'static str {
        CHUNK
    }
}

fn read_crc(value: &Json5Value, path: &Pointer<'_>, fields: &[Field]) -> Result<CrcSpec, Refused> {
    let crc = read_crc_object(value, path, &fields)?;
    let mut cover = heap_rows(crc.cover.len())?;
    for (i, entry) in crc.cover.into_iter().enumerate() {
        cover.push(match entry {
            Covered::Field(index) => Cover::Field(index),
            Covered::Body => Cover::Chunk,
            // A segment's header starts it, so this kind names no lead
            // (`CrcFields::lead`) and the reader gives none.
            Covered::Lead => {
                return Err(path
                    .key("cover")
                    .index(i)
                    .refuse("a segment has no bytes before its header"))
            }
        });
    }
    Ok(CrcSpec {
        field: crc.field,
        engine: crc.engine,
        cover,
    })
}

#[cfg(test)]
mod tests {
    use alloc::string::String;

    use super::{Field, Order};

    /// A field is read and written in its own bytes of a whole header, and only in what of them a
    /// shorter header holds, as a field of that many bytes. Turned red by `Field::bytes_in` or `write` reaching past the field
    /// or past the header.
    #[test]
    fn a_field_reads_and_writes_its_own_bytes_and_what_a_short_header_holds() {
        let field = Field {
            name: String::from("total"),
            bytes: 2,
            offset: 1,
            order: Order::Big,
            equals: None,
        };
        let mut header = [9u8, 0, 0, 9];
        field.write(&mut header, 0x0102);
        assert_eq!(header, [9, 1, 2, 9]);
        assert_eq!(field.bytes_in(&header), &[1, 2]);
        assert_eq!(field.read(&header), 0x0102);
        assert_eq!(field.bytes_in(&header[..2]), &[1]);
        assert_eq!(field.read(&header[..1]), 0);
        let mut short = [7u8, 7];
        field.write(&mut short, 0x0304);
        assert_eq!(short, [7, 4]);
    }
}
