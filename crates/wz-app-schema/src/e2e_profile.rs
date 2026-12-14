// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A PROFILE: the description of an end-to-end protection header that the
//! CALLER hands over, so that this library owns the mechanism and the caller
//! owns the constants.
//!
//! # What kind of header this is
//!
//! A protected frame is a fixed run of header fields followed by a body (a
//! serialized message). The header carries a length, an identifier, a CRC, a
//! message cell and a counter, in an order and at widths that differ from one
//! profile to the next; the CRC is taken over some of those fields and the
//! body in an order that is FIXED by the profile and is generally not the wire
//! order. A receiver judges each frame: CRC, then counter, then timeout
//! (`wz_app_frame::e2e_judge`). `wz_app_frame::e2e_frame` builds and opens such frames.
//!
//! # Why nothing is hard-coded
//!
//! This repository is public and the masks, bit meanings and header shapes of
//! a deployed protocol are that deployment's. So a profile is DATA, passed on
//! every call, and the workspace's tests run on synthetic profiles whose
//! widths, orders, masks and names are deliberately unlike any real one. The
//! only fixed constants are the published CRC definitions in
//! `wz_app_frame::e2e_crc`'s tests.
//!
//! # The description
//!
//! ```text
//! {
//!   "name": "demo-a",
//!   "fields": [                     // wire order, no gaps; each a big-endian unsigned integer
//!     {"name": "crc",     "bytes": 4},
//!     {"name": "length",  "bytes": 2},
//!     {"name": "counter", "bytes": 2},
//!     {"name": "ident",   "bytes": 4, "xor": "0x0F0F0F0F",
//!        "split": [{"name": "domain",  "lsb": 24, "width": 8},
//!                  {"name": "version", "lsb": 16, "width": 8},
//!                  {"name": "msg",     "lsb": 0,  "width": 16}]}
//!   ],
//!   "crc": {"field": "crc", "width": 32, "poly": "0xF4ACFB13", "init": "0xFFFFFFFF",
//!           "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
//!           "cover": ["length", "ident", "@payload", "counter"]},
//!   "length": {"field": "length", "counts": "frame"},
//!   "counter": {"field": "counter", "max_gap": 10, "timeout_ms": 1000},
//!   "slot": {"message": ["ident"], "by_zid": true}
//! }
//! ```
//!
//! * `fields[].bytes` is 1 to 8. `xor` (optional) is XORed into the field on
//!   the wire; `split` (optional) names bit ranges of the field's logical
//!   value, `lsb` counting from the least significant bit. On BUILD the parts
//!   are OR-ed at their `lsb`, then XORed with `xor`, then written; on OPEN the
//!   field is read, XORed, then split. The order matters and is the whole
//!   point of keeping the two apart. A bit no part owns is written as the
//!   `xor`'s bit and read by nothing: no part holds it, and a receiver judges
//!   a split identifier in the bits its parts own ([`Field::owned_bits`]).
//! * `crc.cover` is the FEEDING ORDER: field names, and `"@payload"` for the
//!   body. The CRC field itself is never covered, and there is no zero-fill
//!   step. Each covered field is fed as it stands ON THE WIRE (after `xor`), big
//!   endian, at its own width.
//! * `length.counts` is `"frame"` (the value is header plus body) or
//!   `"frame_minus"` with `"fields": [...]` (header plus body less the widths
//!   of the listed fields). Which of them a sender used is not on the wire, so
//!   opening reports the length as INFORMATION beside the CRC verdict.
//! * `counter` names the field the judge reads, the largest forward step it
//!   accepts and the silence it tolerates. A `timeout_ms` of 0 states no limit
//!   on the silence: a receiver never reports a timeout on a stream of the
//!   profile, which is what a message sent on an event, with no period, needs.
//!   A periodic message's profile states its limit (see `wz_app_frame::e2e_judge`).
//! * `slot` (optional) says which frames of a CAPTURE share one counter, for
//!   the pipeline that keeps a judge per slot (`e2e_slots`, in the capture
//!   crate); the stateless doors ignore it. A slot is the key expression the
//!   frame was published under, the sender, and the logical values of the
//!   `message` fields (none by default, so one key carries one message). `by_zid`
//!   (default true) keeps two senders' counters apart; a deployment whose
//!   receiver keeps one counter per message regardless of sender says `false`.
//!   A `message` field may not be the crc, length or counter field: each of
//!   those varies from frame to frame, and a slot that moved with the counter
//!   would judge nothing.
//!
//! # What a receiver judges by, and what a sender derives
//!
//! ```text
//!   "fields": [ ...
//!     {"name": "cell", "bytes": 4,
//!      "split": [{"name": "kind",   "lsb": 29, "width": 3},
//!                {"name": "result", "lsb": 26, "width": 3},
//!                {"name": "sender", "lsb": 0,  "width": 26,
//!                 "derive": {"from": "address", "mask": "0x3FFFF00", "xor": "0x15"}}]} ],
//!   "counter": {"field": "counter", "max_gap": 6, "timeout_ms": 1000, "max_gap_ceiling": 20},
//!   "judge": {"ident": "ident", "length": true, "counter_errors": "joined",
//!             "out_of_range": "keeps_baseline"},
//!   "cell": {"field": "cell", "kind": "kind", "result": "result", "sender": "sender"}
//! ```
//!
//! * `derive` (optional, on a plain field or on a part) takes the value from
//!   the node's address instead of from the caller: `(address & mask) ^ xor`,
//!   the mask and the xor fitting the field's or the part's own bits. The
//!   sender writes it and a receiver expecting the field computes it the same
//!   way. A split field has no `derive` of its own; a field the mechanism gives
//!   its value (crc, length, counter) has none at all. A value COMPOSED of
//!   several catalogue values and XORed with a constant needs no new word: it
//!   is a `split` with an `xor`.
//! * `max` (optional, on a plain field or on a part) is the largest value a
//!   node states there, where a deployment admits fewer values than the bits
//!   hold. A sender refuses a value above it, in its values text or in a
//!   frame's message cell, and so does a receiver in its expected values; a
//!   received frame is judged by `judge.expect`, not by `max`. A split
//!   field states it part by part, and a derived value and the crc, length
//!   and counter fields have none.
//! * `counter.max_gap_ceiling` (optional) bounds the `max_gap` a receiver may
//!   be given in place of the profile's own, and the profile's own as well.
//! * `counter.baseline` (optional) is the counter every stream of a receiver
//!   holds as accepted before its first frame, a value the counter field
//!   holds: the first frame is then judged as a step from it, as every later
//!   one is, instead of becoming the baseline unjudged. A deployment whose
//!   receivers start from a known counter (for instance the field's largest
//!   value, so that a sender's first counter 0 is the step of one) states it.
//! * `judge` (optional) states the rules a receiver applies beyond the CRC.
//!   `ident` names a field whose logical value must equal the receiver's
//!   expected one, and `length: true` makes the length field's agreement with
//!   the frame part of integrity too: a frame that fails either is an
//!   integrity error, as a CRC mismatch is, and moves no state.
//!   `expect` (optional) lists more header fields a receiver judges against its
//!   expected values, each `{"field": name}` for the whole field (the bits its
//!   parts own, for a split one) or `{"field": name, "parts": [...]}` for some
//!   parts of a split field: a frame whose value differs is an integrity error
//!   too. The crc, length and counter fields and the `ident` field have rules of
//!   their own and are refused, as is a field or a part listed twice.
//!   `counter_errors` is `apart` (a repetition and a step out of range are
//!   reported as themselves) or `joined` (both as one counter error).
//!   `out_of_range` is `moves_baseline` (a step above the gap moves the
//!   baseline to the frame) or `keeps_baseline`. Each default is the judge's
//!   behaviour with no `judge` object: CRC only, apart, moves. The first intact
//!   frame of a stream is the baseline unless `counter.baseline` gives one.
//! * `counter.judge` (optional, default true) set to `false` states a counter
//!   that is read and not judged: a receiver reports it and its step beside the
//!   verdict and keeps it as the stream's last counter, and a frame whose
//!   integrity holds is fine whatever its counter, the same counter again and
//!   a stream's first frame included. Such a counter has no rule to judge by,
//!   so `max_gap`, `timeout_ms`, `max_gap_ceiling` and `baseline` are
//!   refused beside it, and a receiver given a `max_gap` of its own is too.
//! * `frame` (optional) bounds a frame's whole size: `min_bytes` and
//!   `max_bytes`, each optional, at least the header's end and the first at
//!   most the second. A sender refuses to build a frame outside them, and a
//!   receiver judges one an integrity failure.
//! * `frame.header_offset` (optional, default 0) places the header that many
//!   bytes into the frame, after the first bytes of the body: a frame is then
//!   those bytes, the header, and the rest of the body. Every field's
//!   `offset` counts from the start of the frame. `crc.cover` names the bytes
//!   before the header `"@lead"` and the bytes after it `"@payload"`; a
//!   profile whose header starts the frame has no lead to cover. A sender
//!   refuses a body shorter than the offset, and a receiver judges a frame
//!   that ends before the header does as too short.
//! * `cell` (optional) names the parts of one split field that carry the
//!   frame's kind, its result and its sender identity, at least one of them. A
//!   receiver reads the sender for demultiplexing and reports the other two.
//!
//! Integers are JSON numbers (plain decimal) or strings (decimal, or `0x` and
//! hex digits), so a 64-bit value survives a reader that holds numbers as
//! doubles. The text is read by the workspace's one JSON reader,
//! [`wz_session_core::json5`], which reads JSON5 and so admits what JSON5
//! admits (comments, trailing commas, single-quoted strings, unquoted keys);
//! the document is then checked strictly. Nesting deeper than
//! [`MAX_JSON_DEPTH`] levels is refused before the reader sees it, because that
//! reader recurses once per level and a document a person chose must not be
//! able to exhaust the stack of the program that linked this library. An
//! unknown key, a key that
//! appears twice, a width that does not fit, overlapping parts, a `cover` that
//! names no field, an unsupported CRC width, a CRC field narrower than the CRC
//! and every other malformed shape is REFUSED with a JSON pointer to the place
//! ([`DocError::Invalid`]) or, when the text is not JSON at all, the byte
//! offset ([`DocError::Syntax`]).
//!
//! # What a profile deliberately cannot say
//!
//! Computed fields (CRC, length) and judged fields (counter) carry no `xor` and
//! no `split`: the mechanism gives them a meaning, and a transformation on top
//! of that meaning would be a second, unchecked one. A rule that depends on a
//! value (for instance "a result is forced to zero when the kind is a query")
//! is the caller's: it decides the part values it passes.
//!
//! # Where it lives
//!
//! A profile is read once, when a node is handed it, so the data model and its
//! reader are this crate's, built for size; `wz_app_frame::e2e_profile` names
//! this module. What runs per frame under a profile (building, opening and
//! judging a frame, the CRC digest) is `wz-app-frame`'s; the small accessors it
//! reads the profile by are `#[inline]`, so their code is made where they are
//! called.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::json5::Json5Value;
use wz_session_core::text_out::{CharDebug, Hex};

use crate::crc_table::{width_mask, Crc, CrcParams, CrcParamsError, SUPPORTED_WIDTHS};
use crate::judge_config::{CounterRules, JudgeConfig};
use crate::refusal;

// The reader of such documents, the pointer a reader walks one with and the refusal it gives are
// re-exported here, where the profile readers have always named them.
pub use crate::json_doc::{
    array, at, check_distinct, check_keys, child, key_names, object, optional, read_bool,
    read_json, read_string, read_uint, required, DocError, Entries, Members, Pointer, Refused,
    MAX_JSON_DEPTH,
};

/// Most fields a profile may declare.
pub const MAX_FIELDS: usize = 32;
/// Most parts one field may be split into (a part is at least one bit).
pub const MAX_PARTS: usize = 64;
/// Longest profile, field and part name, in bytes.
pub const MAX_NAME_BYTES: usize = 64;
/// The `cover` entry that stands for the body after the header.
pub const PAYLOAD: &str = "@payload";
/// The `cover` entry that stands for the body before the header, which a
/// profile with a `frame.header_offset` has.
pub const LEAD: &str = "@lead";
/// The source a derived value is taken from. The node's address is the only one
/// today; the profile names it, so that a later source is a new word and not a
/// new reading of an old one.
pub const ADDRESS_SOURCE: &str = "address";

/// A value the profile derives from the node's address instead of taking it
/// from the caller: `(address & mask) ^ xor`. The sender writes it and the
/// receiver expects it; the address is runtime data and the rule is the
/// profile's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Derive {
    /// The bits of the address the value keeps.
    pub mask: u64,
    /// XORed into the kept bits.
    pub xor: u64,
}

impl Derive {
    /// The value for `address`. It fits the field or part the rule is on,
    /// because the mask and the xor were refused when they did not.
    #[inline]
    pub fn apply(&self, address: u64) -> u64 {
        (address & self.mask) ^ self.xor
    }
}

/// One named bit range of a field's logical value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part<N = String> {
    /// The part's name, unique within its field.
    pub name: N,
    /// Bit position of the part's least significant bit.
    pub lsb: u8,
    /// How many bits the part spans.
    pub width: u8,
    /// The rule the part's value is derived by; `None` when the caller
    /// supplies it.
    pub derive: Option<Derive>,
    /// The largest value a node states in the part (`max`), when it is below
    /// what the bits hold; `None` for every value they hold.
    pub max: Option<u64>,
}

impl Part {
    /// The largest value the part holds.
    #[inline]
    pub fn max_value(&self) -> u64 {
        width_mask(self.width)
    }

    /// The largest value a node states in the part: its `max`, or what its
    /// bits hold.
    #[inline]
    pub fn largest(&self) -> u64 {
        self.max.unwrap_or_else(|| self.max_value())
    }
}

/// One header field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The field's name, unique within the profile.
    pub name: String,
    /// Width on the wire, 1 to 8 bytes.
    pub bytes: usize,
    /// Offset from the start of the frame.
    pub offset: usize,
    /// XORed into the logical value to give the wire value; 0 for none.
    pub xor: u64,
    /// The named bit ranges of the logical value; empty for a plain integer.
    pub parts: Vec<Part>,
    /// The rule a plain field's value is derived by; `None` when the caller
    /// supplies it. A split field derives part by part instead.
    pub derive: Option<Derive>,
    /// The largest value a node states in a plain field (`max`), when it is
    /// below what the bytes hold; `None` for every value they hold. A split
    /// field bounds its values part by part.
    pub max: Option<u64>,
}

impl Field {
    /// The largest value the field holds.
    #[inline]
    pub fn max_value(&self) -> u64 {
        width_mask((self.bytes * 8) as u8)
    }

    /// The largest value a node states in the plain field: its `max`, or
    /// what its bytes hold.
    #[inline]
    pub fn largest(&self) -> u64 {
        self.max.unwrap_or_else(|| self.max_value())
    }

    /// The bits of the logical value that mean something: every bit of a plain
    /// field, and the bits the parts own of a split one. A sender writes the
    /// others as the `xor` gives them and another sender may write them
    /// otherwise, so nothing that judges the field reads them.
    #[inline]
    pub fn owned_bits(&self) -> u64 {
        if self.parts.is_empty() {
            return self.max_value();
        }
        self.parts
            .iter()
            .fold(0, |owned, part| owned | (part.max_value() << part.lsb))
    }
}

/// What the CRC is taken over, in feeding order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cover {
    /// The wire bytes of the field at this index of [`Profile::fields`].
    Field(usize),
    /// The body after the header.
    Payload,
    /// The body before the header ([`Profile::header_offset`]).
    Lead,
}

/// The CRC of a profile.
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

/// What the length field counts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LengthCounts {
    /// Header plus body.
    Frame,
    /// Header plus body less the widths of these fields (indices).
    FrameMinus(Vec<usize>),
}

/// The length field of a profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LengthSpec {
    /// Index of the field.
    pub field: usize,
    /// What it counts.
    pub counts: LengthCounts,
}

/// The counter field of a profile, with the rules a receiver applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CounterSpec {
    /// Index of the field.
    pub field: usize,
    /// Whether a receiver judges the counter (`counter.judge`); one that does
    /// not reads and keeps it, and no step of it is an error.
    pub judged: bool,
    /// The largest forward step that is not an error: the largest step the
    /// field can make for a counter that is not judged.
    pub max_gap: u64,
    /// The longest silence between valid receptions that is not an error; 0
    /// ([`JudgeConfig::NO_TIMEOUT`]) when no silence is, as for a counter that
    /// is not judged.
    pub timeout_ms: u64,
    /// The largest `max_gap` a receiver may be given in place of the profile's
    /// own; `None` for the largest step the counter field can make.
    pub max_gap_ceiling: Option<u64>,
    /// The counter a stream holds as accepted before its first frame, a value
    /// the field holds; `None` when the first intact frame becomes the
    /// baseline unjudged.
    pub baseline: Option<u64>,
}

/// Whether a repetition and a step out of range are reported as two kinds of
/// counter error or as one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CounterErrors {
    /// Each is reported as itself. The default.
    Apart,
    /// Both are reported as one counter error.
    Joined,
}

/// The rules a receiver judges a frame by, beyond the CRC and the counter step,
/// as the profile states them. [`Default`] is the judge's behaviour when a
/// profile states none of them.
///
/// The first intact frame of a stream is accepted as the baseline, with no
/// counter judgement, unless the counter states a baseline to step from
/// ([`CounterSpec::baseline`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JudgeRules {
    /// The field whose logical value must equal the receiver's expected one for
    /// a frame to be intact; `None` when the identifier is not judged.
    pub ident: Option<usize>,
    /// Whether the length field must equal what the profile's length rule gives
    /// for the frame for it to be intact.
    pub length: bool,
    /// How the two counter errors are reported.
    pub counter_errors: CounterErrors,
    /// Whether a step above the largest gap moves the baseline and the instant
    /// of the last valid reception to the frame.
    pub out_of_range_moves_baseline: bool,
}

impl Default for JudgeRules {
    fn default() -> Self {
        Self {
            ident: None,
            length: false,
            counter_errors: CounterErrors::Apart,
            out_of_range_moves_baseline: true,
        }
    }
}

/// A header field a receiver judges against the value it expects of it, beside
/// the identifier: the whole field, or some parts of a split one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpectedField {
    /// Index of the field.
    pub field: usize,
    /// Indices, in the field's parts, of the parts judged; empty when the whole
    /// field is, in the bits it owns ([`Field::owned_bits`]).
    pub parts: Vec<usize>,
}

/// The message cell: a split header field whose parts carry the frame's kind,
/// its result and the identity of its sender. A receiver reads the sender for
/// demultiplexing and reports the other two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellSpec {
    /// Index of the field.
    pub field: usize,
    /// Index, in the field's parts, of the kind; `None` when the cell has none.
    pub kind: Option<usize>,
    /// Index, in the field's parts, of the result; `None` when the cell has none.
    pub result: Option<usize>,
    /// Index, in the field's parts, of the sender identity; `None` when the cell
    /// has none.
    pub sender: Option<usize>,
}

/// Which frames of a capture share one counter: the part of the slot the
/// profile decides. The rest of a slot (the key expression and, unless
/// [`Self::by_zid`] is off, the sender) is the capture's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotSpec {
    /// Indices of the fields whose logical values tell one message from
    /// another on a shared key. Empty when a key carries one message.
    pub message: Vec<usize>,
    /// Whether two senders of one message keep separate counters.
    pub by_zid: bool,
}

impl Default for SlotSpec {
    /// One message per key, one counter per sender: the reading that cannot
    /// charge one sender with another's counter.
    fn default() -> Self {
        Self {
            message: Vec::new(),
            by_zid: true,
        }
    }
}

/// Where a profile places the header in a frame and the bounds it puts on a
/// frame's whole size. [`Default`] starts the frame with the header and bounds
/// nothing but what the header and the length field already do.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameSpec {
    /// How many bytes of the body come before the header.
    pub header_offset: usize,
    /// The fewest bytes a frame has; `None` when the header is the only floor.
    pub min_bytes: Option<usize>,
    /// The most bytes a frame has; `None` when only the length field bounds it.
    pub max_bytes: Option<usize>,
}

impl FrameSpec {
    /// Whether a frame of `frame_bytes` lies within the bounds.
    #[inline]
    pub fn admits(&self, frame_bytes: usize) -> bool {
        self.min_bytes.is_none_or(|min| frame_bytes >= min)
            && self.max_bytes.is_none_or(|max| frame_bytes <= max)
    }
}

/// A validated profile.
#[derive(Debug, Clone)]
pub struct Profile {
    name: String,
    fields: Vec<Field>,
    header_bytes: usize,
    crc: CrcSpec,
    length: LengthSpec,
    counter: CounterSpec,
    slot: SlotSpec,
    rules: JudgeRules,
    expect: Vec<ExpectedField>,
    cell: Option<CellSpec>,
    frame: FrameSpec,
}

impl Profile {
    /// Read and validate a profile from JSON text.
    pub fn parse(text: &str) -> Result<Self, DocError> {
        Self::from_tree(&read_json(text)?)
    }

    /// Read and validate a profile from a document already read, as [`Self::parse`] reads the
    /// document of its text: a profile that stands inside a larger document is read where it
    /// stands, with no text written and read again.
    pub fn from_tree(root: &Json5Value) -> Result<Self, DocError> {
        Self::read(root).map_err(DocError::from)
    }

    // Out of line, so the reader stays one body of this crate, which runs once and is built for
    // size, and is not made again inside a door that is built for speed.
    #[inline(never)]
    fn read(root: &Json5Value) -> Result<Self, Refused> {
        let doc = Pointer::text("");
        let members = doc.members(
            root,
            "name, fields, crc, length, counter, slot, judge, cell, frame",
        )?;
        let entries = members.entries();

        let name = String::from(read_own_name(&members)?);
        let mut fields = read_fields(doc.required(entries, "fields")?)?;
        let header_bytes = fields.iter().map(|f| f.bytes).sum();
        let frame = match optional(entries, "frame") {
            Some(value) => read_frame(value, header_bytes)?,
            None => FrameSpec::default(),
        };
        for field in &mut fields {
            field.offset += frame.header_offset;
        }

        let crc = read_crc(doc.required(entries, "crc")?, &fields, frame.header_offset)?;
        let length = read_length(doc.required(entries, "length")?, &fields)?;
        let counter = read_counter(doc.required(entries, "counter")?, &fields)?;
        let slot = match optional(entries, "slot") {
            Some(value) => read_slot(value, &fields, [crc.field, length.field, counter.field])?,
            None => SlotSpec::default(),
        };

        for (a, b, what) in [
            (crc.field, length.field, "crc and length"),
            (crc.field, counter.field, "crc and counter"),
            (length.field, counter.field, "length and counter"),
        ] {
            if a == b {
                return Err(refusal![
                    doc,
                    "the ",
                    what,
                    " are the same field `",
                    fields[a].name,
                    "`: each of them gives a field \
                     its own meaning"
                ]);
            }
        }

        let judged = [crc.field, length.field, counter.field];
        for index in judged {
            if fields[index].max.is_some() {
                return Err(judged_field(
                    &Pointer::text("/fields").index(index).key("max"),
                    &fields[index].name,
                    ", whose value the mechanism gives: leave `max` out",
                ));
            }
        }
        let (rules, expect) = match optional(entries, "judge") {
            Some(value) => read_rules(value, &fields, judged)?,
            None => (JudgeRules::default(), Vec::new()),
        };
        let cell = match optional(entries, "cell") {
            Some(value) => Some(read_cell(value, &fields)?),
            None => None,
        };

        Ok(Self {
            name,
            fields,
            header_bytes,
            crc,
            length,
            counter,
            slot,
            rules,
            expect,
            cell,
            frame,
        })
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

    /// The index of the field called `name`.
    pub fn field_index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }

    /// The header's size.
    #[inline]
    pub fn header_bytes(&self) -> usize {
        self.header_bytes
    }

    /// Where the header starts in a frame: how many bytes of the body come
    /// before it. 0 unless the profile states `frame.header_offset`.
    #[inline]
    pub fn header_offset(&self) -> usize {
        self.frame.header_offset
    }

    /// Where the body after the header starts in a frame: the header's end.
    #[inline]
    pub fn body_offset(&self) -> usize {
        self.frame.header_offset + self.header_bytes
    }

    /// Where the body's byte `at` sits in a frame: before the header when it is
    /// one of the bytes the header follows, after it otherwise.
    #[inline]
    pub fn frame_offset_of(&self, at: usize) -> usize {
        if at < self.frame.header_offset {
            at
        } else {
            at + self.header_bytes
        }
    }

    /// The bytes of a frame the body's bytes `start..end` span: from where its
    /// first byte sits to one past where its last one does, so a span that
    /// runs across the header's place takes the header in. An empty span sits
    /// where its start does.
    #[inline]
    pub fn frame_span_of(&self, start: usize, end: usize) -> (usize, usize) {
        let first = self.frame_offset_of(start);
        if end <= start {
            return (first, first);
        }
        (first, self.frame_offset_of(end - 1) + 1)
    }

    /// The CRC rules.
    #[inline]
    pub fn crc(&self) -> &CrcSpec {
        &self.crc
    }

    /// The length rules.
    #[inline]
    pub fn length(&self) -> &LengthSpec {
        &self.length
    }

    /// The counter rules.
    #[inline]
    pub fn counter(&self) -> &CounterSpec {
        &self.counter
    }

    /// What the profile says about which frames share a counter.
    #[inline]
    pub fn slot(&self) -> &SlotSpec {
        &self.slot
    }

    /// The rules a receiver judges a frame by beyond the CRC and the step.
    #[inline]
    pub fn rules(&self) -> &JudgeRules {
        &self.rules
    }

    /// The header fields a receiver judges against its expected values beside
    /// the identifier (`judge.expect`), in the order the profile lists them.
    #[inline]
    pub fn expected_fields(&self) -> &[ExpectedField] {
        &self.expect
    }

    /// The message cell, when the profile names one.
    #[inline]
    pub fn cell(&self) -> Option<&CellSpec> {
        self.cell.as_ref()
    }

    /// The bounds on a frame's whole size.
    #[inline]
    pub fn frame(&self) -> &FrameSpec {
        &self.frame
    }

    /// The largest `max_gap` a receiver may be given: the profile's ceiling, or
    /// the largest step the counter field can make when it states none.
    pub fn max_gap_limit(&self) -> u64 {
        self.counter
            .max_gap_ceiling
            .unwrap_or_else(|| self.counter_field().map_or(0, Field::max_value))
    }

    /// The counter's field, which the profile's reader made one of its fields.
    fn counter_field(&self) -> Option<&Field> {
        self.fields.get(self.counter.field)
    }

    /// What a judge of this profile's frames is configured with.
    pub fn judge_config(&self) -> JudgeConfig {
        let counter = &self.counter;
        JudgeConfig {
            counter_bytes: self.counter_field().map_or(0, |field| field.bytes),
            max_gap: counter.max_gap,
            timeout_ms: counter.timeout_ms,
        }
    }

    /// What a judge of this profile's frames does to its state.
    pub fn counter_rules(&self) -> CounterRules {
        CounterRules {
            judged: self.counter.judged,
            out_of_range_moves_baseline: self.rules.out_of_range_moves_baseline,
        }
    }

    /// The value the length field carries for a body of `payload_bytes`, the
    /// bytes before the header included.
    ///
    /// It may be larger than the length field can hold; the builder checks
    /// that and refuses with the numbers.
    #[inline]
    pub fn length_for(&self, payload_bytes: usize) -> u64 {
        let total = (self.header_bytes + payload_bytes) as u64;
        match &self.length.counts {
            LengthCounts::Frame => total,
            LengthCounts::FrameMinus(skipped) => {
                let fields = skipped.iter().filter_map(|&i| self.fields.get(i));
                let skipped: usize = fields.map(|field| field.bytes).sum();
                total - skipped as u64
            }
        }
    }
}

/// `name`, which stands at `path` as a string or as a member's key, as a name: a profile's, a
/// field's or a part's. Out of line: every kind of document reads its names through it.
#[inline(never)]
pub(crate) fn read_word<'n>(path: &Pointer<'_>, name: &'n str) -> Result<&'n str, Refused> {
    check_name(name, path)?;
    Ok(name)
}

/// The name of the document's object `of`.
#[inline(never)]
pub(crate) fn read_own_name<'v>(of: &Members<'v>) -> Result<&'v str, Refused> {
    read_word(&of.key("name"), of.string("name")?)
}

fn check_name(name: &str, path: &Pointer<'_>) -> Result<(), Refused> {
    if name.is_empty() {
        return Err(path.refuse("a name cannot be empty"));
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(refusal![
            path,
            "a name is at most ",
            MAX_NAME_BYTES,
            " bytes, this one is ",
            name.len()
        ]);
    }
    if let Some(c) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
    {
        return Err(refusal![
            path,
            "`",
            name,
            "` has the character ",
            CharDebug(c),
            ": a name is letters, digits, `_`, `-` and `.`"
        ]);
    }
    Ok(())
}

/// The name and the width of the field `field` describes, read
/// one way for every kind of profile: a name no earlier field has (`named`
/// answers whether one has it), and 1 to 8 bytes.
#[inline(never)]
pub(crate) fn read_field_head<'v>(
    field: &Members<'v>,
    named: &dyn Fn(&str) -> bool,
) -> Result<(&'v str, usize), Refused> {
    Ok((read_new_name(field, named)?, read_width(field)?))
}

/// How many bytes `field` states it has: 1 to 8.
#[inline(never)]
pub(crate) fn read_width(field: &Members<'_>) -> Result<usize, Refused> {
    let bytes = field.uint("bytes")?;
    let at = field.key("bytes");
    at.check_range(bytes, 8, "a field is", " bytes wide")
        .map(|bytes| bytes as usize)
}

/// The name of `field`, which no earlier field has: `named` answers whether one has it.
#[inline(never)]
pub(crate) fn read_new_name<'v>(
    field: &Members<'v>,
    named: &dyn Fn(&str) -> bool,
) -> Result<&'v str, Refused> {
    let name = read_own_name(field)?;
    if named(name) {
        let at = field.key("name");
        return Err(at.refuse_named("two fields are called `", name, "`"));
    }
    Ok(name)
}

fn read_fields(value: &Json5Value) -> Result<Vec<Field>, Refused> {
    let path = Pointer::text("/fields");
    let items = path.array(value)?;
    path.check_count(items.len(), MAX_FIELDS, "a profile", "fields")?;
    let mut fields: Vec<Field> = Vec::with_capacity(items.len());
    let mut offset = 0usize;
    for (i, item) in items.iter().enumerate() {
        let here = path.index(i);
        let field = here.members(item, "name, bytes, xor, split, derive, max")?;
        let entries = field.entries();

        let named = |name: &str| fields.iter().any(|f| f.name == name);
        let (name, bytes) = read_field_head(&field, &named)?;
        let bits = (bytes * 8) as u8;

        let xor = match optional(entries, "xor") {
            None => 0,
            Some(v) => {
                let xor_at = here.key("xor");
                let xor = xor_at.read_uint(v)?;
                if xor & !width_mask(bits) != 0 {
                    return Err(refusal![
                        xor_at,
                        "the xor ",
                        Hex(xor),
                        " does not fit the field's ",
                        bits,
                        " bits"
                    ]);
                }
                xor
            }
        };
        let mut parts = Vec::new();
        if let Some(v) = optional(entries, "split") {
            let mut keep = |_: &Pointer<'_>, part: Part<&str>| {
                parts.push(Part {
                    name: String::from(part.name),
                    lsb: part.lsb,
                    width: part.width,
                    derive: part.derive,
                    max: part.max,
                });
                Ok(())
            };
            read_split(v, &here.key("split"), bits, SPLIT_KEYS, &mut keep)?;
        }
        let derive = match optional(entries, "derive") {
            None => None,
            Some(_) if !parts.is_empty() => {
                return Err(split_field(
                    &here.key("derive"),
                    name,
                    "derives a value part by part, in the part's own `derive`",
                ))
            }
            Some(v) => Some(read_derive(v, &here.key("derive"), bits)?),
        };
        let max = read_max(entries, &here, bits, derive.is_some())?;
        if max.is_some() && !parts.is_empty() {
            return Err(split_field(
                &here.key("max"),
                name,
                "bounds its values part by part, in the part's own `max`",
            ));
        }

        fields.push(Field {
            name: String::from(name),
            bytes,
            offset,
            xor,
            parts,
            derive,
            max,
        });
        offset += bytes;
    }
    Ok(fields)
}

/// What a part of a profile's field states.
const SPLIT_KEYS: &str = "name, lsb, width, derive, max";

/// What is made of one part as it is read, where it stands.
type TakePart<'t> = dyn FnMut(&Pointer<'_>, Part<&str>) -> Result<(), Refused> + 't;

/// Hand `take` each part `value` splits a field of `bits` bits into, one that states no other key
/// than `keys` ([`crate::json_doc::key_names`]).
pub(crate) fn read_split(
    value: &Json5Value,
    path: &Pointer<'_>,
    bits: u8,
    keys: &str,
    take: &mut TakePart<'_>,
) -> Result<(), Refused> {
    let items = path.array(value)?;
    path.check_count(items.len(), MAX_PARTS, "a split", "parts")?;
    let mut claimed = 0u64;
    for (i, item) in items.iter().enumerate() {
        let here = path.index(i);
        let part = here.members(item, keys)?;
        let entries = part.entries();

        let name = read_own_name(&part)?;
        let called = |other: &Json5Value| match other {
            Json5Value::Object(of) => {
                matches!(optional(of, "name"), Some(Json5Value::String(other)) if other == name)
            }
            _ => false,
        };
        if items.iter().take(i).any(called) {
            let at = part.key("name");
            return Err(at.refuse_named("two parts of one field are called `", name, "`"));
        }
        let (lsb, width) = (part.uint("lsb")?, part.uint("width")?);
        if width == 0 {
            return Err(part.key("width").refuse("a part is at least 1 bit wide"));
        }
        if lsb >= u64::from(bits) || width > u64::from(bits) - lsb {
            return Err(refusal![
                here,
                "the part `",
                name,
                "` (lsb ",
                lsb,
                ", width ",
                width,
                ") does not fit the field's \
                 ",
                bits,
                " bits"
            ]);
        }
        let (lsb, width) = (lsb as u8, width as u8);
        let span = width_mask(width) << lsb;
        if claimed & span != 0 {
            return Err(refusal![
                here,
                "the part `",
                name,
                "` overlaps an earlier part of the same field"
            ]);
        }
        claimed |= span;
        let derive = match optional(entries, "derive") {
            None => None,
            Some(v) => Some(read_derive(v, &here.key("derive"), width)?),
        };
        let max = read_max(entries, &here, width, derive.is_some())?;
        let part = Part {
            name,
            lsb,
            width,
            derive,
            max,
        };
        take(&here, part)?;
    }
    Ok(())
}

/// The optional `max` of a field or a part `bits` wide: a value the bits
/// hold. A derived value is the address's, not one a node states, so it has
/// none.
fn read_max(
    entries: &Entries,
    path: &Pointer<'_>,
    bits: u8,
    derived: bool,
) -> Result<Option<u64>, Refused> {
    let Some(value) = optional(entries, "max") else {
        return Ok(None);
    };
    let at = path.key("max");
    if derived {
        return Err(at.refuse(
            "a derived value is the node's address, not a value a node states: leave `max` out",
        ));
    }
    let max = at.read_uint(value)?;
    let holds = width_mask(bits);
    if max > holds {
        return Err(refusal![
            at,
            "the max ",
            max,
            " does not fit the ",
            bits,
            " bits it bounds (largest ",
            holds,
            ")"
        ]);
    }
    Ok(Some(max))
}

/// A derivation rule, `{"from": "address", "mask": ..., "xor": ...}`, for a
/// value `bits` wide. The mask and the xor must fit those bits, so the derived
/// value always fits; a mask of zero would take nothing from the address and is
/// refused, since a constant is the caller's to state.
fn read_derive(value: &Json5Value, path: &Pointer<'_>, bits: u8) -> Result<Derive, Refused> {
    let entries = path.object(value)?;
    path.check_keys(entries, "from, mask, xor")?;
    let from_at = path.key("from");
    let from = from_at.read_string(path.required(entries, "from")?)?;
    if from != ADDRESS_SOURCE {
        return Err(refusal![
            from_at,
            "`",
            from,
            "` is not a source a value is derived from (expected `",
            ADDRESS_SOURCE,
            "`)"
        ]);
    }
    let fits = |key: &str, number: u64| -> Result<u64, Refused> {
        if number & !width_mask(bits) != 0 {
            return Err(refusal![
                path.key(key),
                "the ",
                key,
                " ",
                Hex(number),
                " does not fit the ",
                bits,
                " bits it derives"
            ]);
        }
        Ok(number)
    };
    let mask_at = path.key("mask");
    let mask = fits("mask", mask_at.read_uint(path.required(entries, "mask")?)?)?;
    if mask == 0 {
        return Err(
            mask_at.refuse("a mask of 0 takes nothing from the address: state the value itself")
        );
    }
    let xor = match optional(entries, "xor") {
        None => 0,
        Some(v) => fits("xor", path.key("xor").read_uint(v)?)?,
    };
    Ok(Derive { mask, xor })
}

/// A field the mechanism gives a meaning to (CRC, length, counter) carries no
/// transformation of its own.
fn plain(field: &Field, role: &str, path: &Pointer<'_>) -> Result<(), Refused> {
    if field.xor != 0 || !field.parts.is_empty() {
        return Err(refusal![
            path,
            "the ",
            role,
            " field `",
            field.name,
            "` carries an xor or a split: a ",
            role,
            " field is read \
             as a plain integer"
        ]);
    }
    if field.derive.is_some() {
        return Err(refusal![
            path,
            "the ",
            role,
            " field `",
            field.name,
            "` is derived from the address: a ",
            role,
            " field is given \
             its value by the mechanism"
        ]);
    }
    Ok(())
}

/// The engine a CRC object describes: its `width`, `poly`, `init`, `refin`,
/// `refout` and `xorout`, each refused at its own place. [`read_crc_object`]
/// checks the keys of the object and reads the rest of it (which field, what
/// is covered).
fn read_crc_engine(entries: &Entries, path: &Pointer<'_>) -> Result<Box<Crc>, Refused> {
    let width_at = path.key("width");
    let width = width_at.read_uint(path.required(entries, "width")?)?;
    if !u8::try_from(width).is_ok_and(|w| SUPPORTED_WIDTHS.contains(&w)) {
        return Err(refusal![
            width_at,
            "a CRC width of ",
            width,
            " bits is not supported (the engine implements 8, 16, 32 and 64)"
        ]);
    }
    let number = |key: &str| -> Result<u64, Refused> {
        path.key(key).read_uint(path.required(entries, key)?)
    };
    let flag = |key: &str| -> Result<bool, Refused> {
        path.key(key).read_bool(path.required(entries, key)?)
    };
    let params = CrcParams {
        width: width as u8,
        poly: number("poly")?,
        init: number("init")?,
        refin: flag("refin")?,
        refout: flag("refout")?,
        xorout: number("xorout")?,
    };
    Crc::boxed(params).map_err(|e| match e {
        CrcParamsError::UnsupportedWidth(_) => refusal![path.key("width"), e],
        CrcParamsError::DoesNotFit { what, .. } => refusal![path.key(what), e],
    })
}

/// A profile kind's header fields, as its CRC object and its roles read them.
pub(crate) trait CrcFields {
    /// The index of the field called `name`.
    fn index_of(&self, name: &str) -> Option<usize>;
    /// How many bytes the field at `index` spans.
    fn bytes_of(&self, index: usize) -> usize;
    /// Refuse, at `path`, the field at `index` as the one the CRC is
    /// written to, by the kind's own rule.
    fn may_hold_crc(&self, index: usize, path: &Pointer<'_>) -> Result<(), Refused>;
    /// The `cover` entry that stands for the bytes after the header.
    fn body(&self) -> &'static str;
    /// The `cover` entry that stands for the bytes before the header, for a
    /// kind whose header may follow some of them.
    fn lead(&self) -> Option<&'static str> {
        None
    }
}

impl CrcFields for &[Field] {
    fn index_of(&self, name: &str) -> Option<usize> {
        self.iter().position(|f| f.name == name)
    }

    fn bytes_of(&self, index: usize) -> usize {
        self[index].bytes
    }

    fn may_hold_crc(&self, index: usize, path: &Pointer<'_>) -> Result<(), Refused> {
        plain(&self[index], "crc", path)
    }

    fn body(&self) -> &'static str {
        PAYLOAD
    }

    fn lead(&self) -> Option<&'static str> {
        Some(LEAD)
    }
}

/// One entry of a CRC object's `cover`, as the shared reader reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Covered {
    /// The field at this index.
    Field(usize),
    /// The bytes after the header.
    Body,
    /// The bytes before the header ([`CrcFields::lead`]).
    Lead,
}

/// A CRC object once read: the field the CRC is written to, the engine, and
/// what is fed in that order.
pub(crate) struct CrcObject {
    pub(crate) field: usize,
    pub(crate) engine: Box<Crc>,
    pub(crate) cover: Vec<Covered>,
}

/// The index of the field `name` names, refused at `path` when no field has
/// it: one body for every kind of profile and every place that names a field.
#[inline(never)]
pub(crate) fn field_called(
    fields: &dyn CrcFields,
    name: &str,
    path: &Pointer<'_>,
) -> Result<usize, Refused> {
    fields
        .index_of(name)
        .ok_or_else(|| refusal![path, "no field is called `", name, "`"])
}

/// Refused: `name` is the crc, length or counter field, which the place `at` cannot take for
/// the reason `why` gives. Out of line, as the next refusals are: each is one body however many
/// places say it.
#[inline(never)]
fn judged_field(at: &Pointer<'_>, name: &str, why: &str) -> Refused {
    refusal![at, "`", name, "` is the crc, length or counter field", why]
}

/// Refused: `name`, which `what` introduces, is listed twice.
#[inline(never)]
fn listed_twice(at: &Pointer<'_>, what: &str, name: &str) -> Refused {
    refusal![at, what, name, "` is listed twice"]
}

/// Refused: the field `field` has no part called `part`.
#[inline(never)]
fn no_part(at: &Pointer<'_>, field: &str, part: &str) -> Refused {
    refusal![
        at,
        "the field `",
        field,
        "` has no part called `",
        part,
        "`"
    ]
}

/// Refused: the split field `name` states for itself what a split field states part by part, as
/// `how` says.
#[inline(never)]
fn split_field(at: &Pointer<'_>, name: &str, how: &str) -> Refused {
    refusal![at, "the field `", name, "` is split: a split field ", how]
}

/// Refused: `value`, the `key` of the counter `field`, lies outside `low` to the largest value
/// the field holds.
#[inline(never)]
fn off_the_counter(at: &Pointer<'_>, key: &str, low: u64, field: &Field, value: u64) -> Refused {
    refusal![
        at,
        key,
        " is ",
        low,
        " to ",
        field.max_value(),
        " for the ",
        field.bytes,
        "-byte counter `",
        field.name,
        "`, this one is ",
        value
    ]
}

/// The CRC object of every profile kind that carries one, read and refused
/// one way: the kinds differ only in their fields, the rule for the field
/// that holds the CRC, and the word for the body ([`CrcFields`]). Not
/// generic, so one body serves every kind.
pub(crate) fn read_crc_object(
    value: &Json5Value,
    path: &Pointer<'_>,
    fields: &dyn CrcFields,
) -> Result<CrcObject, Refused> {
    let entries = path.object(value)?;
    path.check_keys(
        entries,
        "field, width, poly, init, refin, refout, xorout, cover",
    )?;

    let field_at = path.key("field");
    let field_name = field_at.read_string(path.required(entries, "field")?)?;
    let field = field_called(fields, field_name, &field_at)?;
    fields.may_hold_crc(field, &field_at)?;

    let engine = read_crc_engine(entries, path)?;
    let width = engine.params().width;
    let bits = fields.bytes_of(field) * 8;
    if usize::from(width) > bits {
        return Err(refusal![
            field_at,
            "the crc field `",
            field_name,
            "` is ",
            bits,
            " bits wide, narrower than the ",
            width,
            "-bit CRC"
        ]);
    }

    let cover_at = path.key("cover");
    let items = cover_at.array(path.required(entries, "cover")?)?;
    if items.is_empty() {
        return Err(cover_at.refuse("the cover list is empty: the CRC would take no input"));
    }
    let (body, lead) = (fields.body(), fields.lead());
    let mut cover: Vec<Covered> = Vec::with_capacity(items.len());
    for (i, item) in items.iter().enumerate() {
        let here = cover_at.index(i);
        let name = here.read_string(item)?;
        let entry = if name == body {
            Covered::Body
        } else if lead == Some(name) {
            Covered::Lead
        } else {
            Covered::Field(field_called(fields, name, &here)?)
        };
        if entry == Covered::Field(field) {
            return Err(refusal![
                here,
                "the crc field `",
                name,
                "` is never covered: it holds the result"
            ]);
        }
        if cover.contains(&entry) {
            return Err(refusal![here, "`", name, "` is covered twice"]);
        }
        cover.push(entry);
    }
    Ok(CrcObject {
        field,
        engine,
        cover,
    })
}

/// The `crc` object of a profile whose header starts `header_offset` bytes
/// into the frame: a cover of the bytes before the header is refused when
/// there are none.
fn read_crc(
    value: &Json5Value,
    fields: &[Field],
    header_offset: usize,
) -> Result<CrcSpec, Refused> {
    let path = Pointer::text("/crc");
    let crc = read_crc_object(value, &path, &fields)?;
    let mut cover = Vec::with_capacity(crc.cover.len());
    for (i, entry) in crc.cover.into_iter().enumerate() {
        cover.push(match entry {
            Covered::Field(index) => Cover::Field(index),
            Covered::Body => Cover::Payload,
            Covered::Lead if header_offset == 0 => {
                return Err(refusal![
                    path.key("cover").index(i),
                    "`",
                    LEAD,
                    "` is the body before the header, and this profile's header \
                     starts the frame: frame.header_offset is 0"
                ])
            }
            Covered::Lead => Cover::Lead,
        });
    }
    Ok(CrcSpec {
        field: crc.field,
        engine: crc.engine,
        cover,
    })
}

fn read_length(value: &Json5Value, fields: &[Field]) -> Result<LengthSpec, Refused> {
    let path = Pointer::text("/length");
    let entries = path.object(value)?;
    path.check_keys(entries, "field, counts, fields")?;

    let field_at = path.key("field");
    let field_name = field_at.read_string(path.required(entries, "field")?)?;
    let field = field_called(&fields, field_name, &field_at)?;
    plain(&fields[field], "length", &field_at)?;

    let counts_at = path.key("counts");
    let counts = counts_at.read_string(path.required(entries, "counts")?)?;
    let listed = optional(entries, "fields");
    let counts = match (counts, listed) {
        ("frame", None) => LengthCounts::Frame,
        ("frame", Some(_)) => return Err(path.key("fields").refuse(
            "`fields` belongs to `frame_minus`: a length that counts the frame subtracts nothing",
        )),
        ("frame_minus", None) => {
            return Err(path
                .refuse("`frame_minus` needs `fields`: the fields whose widths are not counted"))
        }
        ("frame_minus", Some(v)) => {
            let list_at = path.key("fields");
            let items = list_at.array(v)?;
            if items.is_empty() {
                return Err(list_at
                    .refuse("the list is empty: use `frame` for a length that subtracts nothing"));
            }
            let mut skipped: Vec<usize> = Vec::with_capacity(items.len());
            for (i, item) in items.iter().enumerate() {
                let here = list_at.index(i);
                let name = here.read_string(item)?;
                let index = field_called(&fields, name, &here)?;
                if skipped.contains(&index) {
                    return Err(listed_twice(&here, "`", name));
                }
                skipped.push(index);
            }
            LengthCounts::FrameMinus(skipped)
        }
        (other, _) => {
            return Err(refusal![
                counts_at,
                "`",
                other,
                "` is not a length rule (expected `frame` or `frame_minus`)"
            ])
        }
    };
    Ok(LengthSpec { field, counts })
}

fn read_slot(
    value: &Json5Value,
    fields: &[Field],
    judged: [usize; 3],
) -> Result<SlotSpec, Refused> {
    let path = Pointer::text("/slot");
    let entries = path.object(value)?;
    path.check_keys(entries, "message, by_zid")?;

    let by_zid = match optional(entries, "by_zid") {
        Some(v) => path.key("by_zid").read_bool(v)?,
        None => true,
    };
    let mut message: Vec<usize> = Vec::new();
    if let Some(v) = optional(entries, "message") {
        let list_at = path.key("message");
        for (i, item) in list_at.array(v)?.iter().enumerate() {
            let here = list_at.index(i);
            let name = here.read_string(item)?;
            let index = field_called(&fields, name, &here)?;
            if judged.contains(&index) {
                return Err(judged_field(
                    &here,
                    name,
                    ": it changes from frame to frame, so a slot keyed on it would never see \
                     a second frame",
                ));
            }
            if message.contains(&index) {
                return Err(listed_twice(&here, "`", name));
            }
            message.push(index);
        }
    }
    Ok(SlotSpec { message, by_zid })
}

fn read_counter(value: &Json5Value, fields: &[Field]) -> Result<CounterSpec, Refused> {
    let path = Pointer::text("/counter");
    let entries = path.object(value)?;
    path.check_keys(
        entries,
        "field, judge, max_gap, timeout_ms, max_gap_ceiling, baseline",
    )?;

    let field_at = path.key("field");
    let field_name = field_at.read_string(path.required(entries, "field")?)?;
    let field = field_called(&fields, field_name, &field_at)?;
    plain(&fields[field], "counter", &field_at)?;

    let judged = match optional(entries, "judge") {
        Some(v) => path.key("judge").read_bool(v)?,
        None => true,
    };
    // A rule stated beside a counter nobody judges would be read as in force: refused, not
    // ignored. With none of them stated, the two optional ones read as absent below.
    let rules = ["max_gap", "timeout_ms", "max_gap_ceiling", "baseline"];
    if let Some(key) = rules
        .into_iter()
        .find(|key| !judged && optional(entries, key).is_some())
    {
        return Err(path.key(key).refuse_named(
            "`",
            key,
            "` is a rule of a judged counter, and this counter's `judge` is false",
        ));
    }

    let gap_at = path.key("max_gap");
    // A counter that is not judged takes every step its field makes.
    let max_gap = if judged {
        gap_at.read_uint(path.required(entries, "max_gap")?)?
    } else {
        fields[field].max_value()
    };
    // The forward step between two counters is 1 to 2^bits - 1, so a bound
    // outside that range could not mean what it says.
    if max_gap == 0 || max_gap > fields[field].max_value() {
        return Err(off_the_counter(
            &gap_at,
            "max_gap",
            1,
            &fields[field],
            max_gap,
        ));
    }
    // Required, 0 included: a stream with no limit states it, so a profile that
    // forgot the key is still refused rather than read as never timing out.
    let timeout_ms = if judged {
        path.key("timeout_ms")
            .read_uint(path.required(entries, "timeout_ms")?)?
    } else {
        JudgeConfig::NO_TIMEOUT
    };
    let max_gap_ceiling = match optional(entries, "max_gap_ceiling") {
        None => None,
        Some(v) => {
            let ceiling_at = path.key("max_gap_ceiling");
            let ceiling = ceiling_at.read_uint(v)?;
            if ceiling == 0 || ceiling > fields[field].max_value() {
                return Err(off_the_counter(
                    &ceiling_at,
                    "max_gap_ceiling",
                    1,
                    &fields[field],
                    ceiling,
                ));
            }
            if max_gap > ceiling {
                return Err(refusal![
                    gap_at,
                    "max_gap ",
                    max_gap,
                    " is above the profile's max_gap_ceiling ",
                    ceiling
                ]);
            }
            Some(ceiling)
        }
    };
    let baseline = match optional(entries, "baseline") {
        None => None,
        Some(v) => {
            let baseline_at = path.key("baseline");
            let baseline = baseline_at.read_uint(v)?;
            if baseline > fields[field].max_value() {
                return Err(off_the_counter(
                    &baseline_at,
                    "baseline",
                    0,
                    &fields[field],
                    baseline,
                ));
            }
            Some(baseline)
        }
    };
    Ok(CounterSpec {
        field,
        judged,
        max_gap,
        timeout_ms,
        max_gap_ceiling,
        baseline,
    })
}

/// The `judge` object: which header fields, besides the CRC, make a frame
/// intact, and how the counter errors are reported and what they move.
fn read_rules(
    value: &Json5Value,
    fields: &[Field],
    judged: [usize; 3],
) -> Result<(JudgeRules, Vec<ExpectedField>), Refused> {
    let path = Pointer::text("/judge");
    let entries = path.object(value)?;
    path.check_keys(
        entries,
        "ident, length, counter_errors, out_of_range, expect",
    )?;
    let mut rules = JudgeRules::default();
    if let Some(v) = optional(entries, "ident") {
        let here = path.key("ident");
        let name = here.read_string(v)?;
        let index = field_called(&fields, name, &here)?;
        if judged.contains(&index) {
            return Err(judged_field(
                &here,
                name,
                ", each judged by a rule of its own: the identifier is another field",
            ));
        }
        rules.ident = Some(index);
    }
    if let Some(v) = optional(entries, "length") {
        rules.length = path.key("length").read_bool(v)?;
    }
    if let Some(v) = optional(entries, "counter_errors") {
        let here = path.key("counter_errors");
        let not = "a way to report counter errors (expected `apart` or `joined`)";
        rules.counter_errors = match here.choose(v, "apart, joined", not)? {
            0 => CounterErrors::Apart,
            _ => CounterErrors::Joined,
        };
    }
    if let Some(v) = optional(entries, "out_of_range") {
        let here = path.key("out_of_range");
        let not = "what a step out of range does (expected `moves_baseline` or `keeps_baseline`)";
        rules.out_of_range_moves_baseline =
            here.choose(v, "moves_baseline, keeps_baseline", not)? == 0;
    }
    let expect = match optional(entries, "expect") {
        Some(v) => read_expect(&path.key("expect"), v, fields, judged, rules.ident)?,
        None => Vec::new(),
    };
    Ok((rules, expect))
}

/// The `judge.expect` list: the header fields, or parts of them, a receiver
/// judges against its expected values beside the identifier.
fn read_expect(
    list_at: &Pointer<'_>,
    value: &Json5Value,
    fields: &[Field],
    judged: [usize; 3],
    ident: Option<usize>,
) -> Result<Vec<ExpectedField>, Refused> {
    let mut expect: Vec<ExpectedField> = Vec::new();
    for (i, item) in list_at.array(value)?.iter().enumerate() {
        let here = list_at.index(i);
        let named = here.object(item)?;
        here.check_keys(named, "field, parts")?;
        let field_at = here.key("field");
        let name = field_at.read_string(here.required(named, "field")?)?;
        let index = field_called(&fields, name, &field_at)?;
        if judged.contains(&index) {
            return Err(judged_field(
                &field_at,
                name,
                ", each judged by a rule of its own",
            ));
        }
        if ident == Some(index) {
            return Err(refusal![
                field_at,
                "`",
                name,
                "` is the identifier, which `ident` judges"
            ]);
        }
        if expect.iter().any(|earlier| earlier.field == index) {
            return Err(listed_twice(&field_at, "the field `", name));
        }
        let field = &fields[index];
        let mut parts: Vec<usize> = Vec::new();
        if let Some(v) = optional(named, "parts") {
            let parts_at = here.key("parts");
            if field.parts.is_empty() {
                return Err(refusal![
                    parts_at,
                    "the field `",
                    name,
                    "` is not split: leave `parts` out to judge it whole"
                ]);
            }
            let list = parts_at.array(v)?;
            if list.is_empty() {
                return Err(parts_at.refuse(
                    "name at least one part, or leave `parts` out to judge the whole field",
                ));
            }
            for (j, item) in list.iter().enumerate() {
                let part_at = parts_at.index(j);
                let part_name = part_at.read_string(item)?;
                let Some(position) = field.parts.iter().position(|p| p.name == part_name) else {
                    return Err(no_part(&part_at, name, part_name));
                };
                if parts.contains(&position) {
                    return Err(listed_twice(&part_at, "the part `", part_name));
                }
                parts.push(position);
            }
        }
        expect.push(ExpectedField {
            field: index,
            parts,
        });
    }
    Ok(expect)
}

/// The `frame` object: where the header starts, and the bounds on a frame's
/// whole size, each at least the header's end, the least at most the most.
fn read_frame(value: &Json5Value, header_bytes: usize) -> Result<FrameSpec, Refused> {
    let path = Pointer::text("/frame");
    let entries = path.object(value)?;
    path.check_keys(entries, "header_offset, min_bytes, max_bytes")?;
    let header_offset = match optional(entries, "header_offset") {
        None => 0,
        Some(v) => {
            let here = path.key("header_offset");
            let at = here.read_uint(v)?;
            // The header's end is an index into a frame.
            match usize::try_from(at)
                .ok()
                .filter(|at| at.checked_add(header_bytes).is_some())
            {
                Some(at) => at,
                None => return Err(refusal![here, "the header offset ", at, " is too large"]),
            }
        }
    };
    let header_end = header_offset + header_bytes;
    let bound = |key: &str| -> Result<Option<usize>, Refused> {
        let Some(v) = optional(entries, key) else {
            return Ok(None);
        };
        let here = path.key(key);
        let bytes = here.read_uint(v)?;
        match usize::try_from(bytes) {
            Ok(bytes) if bytes >= header_end => Ok(Some(bytes)),
            _ if header_offset == 0 => Err(refusal![
                here,
                key,
                " is at least the header's ",
                header_bytes,
                " bytes, this one is ",
                bytes
            ]),
            _ => Err(refusal![
                here,
                key,
                " is at least the ",
                header_end,
                " bytes up to the header's end, this one \
                 is ",
                bytes
            ]),
        }
    };
    let spec = FrameSpec {
        header_offset,
        min_bytes: bound("min_bytes")?,
        max_bytes: bound("max_bytes")?,
    };
    if let (Some(min), Some(max)) = (spec.min_bytes, spec.max_bytes) {
        if min > max {
            return Err(refusal![
                path.key("min_bytes"),
                "min_bytes ",
                min,
                " is above max_bytes ",
                max,
                ": no frame would fit"
            ]);
        }
    }
    Ok(spec)
}

/// The `cell` object: a split field and which of its parts are the kind, the
/// result and the sender identity.
fn read_cell(value: &Json5Value, fields: &[Field]) -> Result<CellSpec, Refused> {
    let path = Pointer::text("/cell");
    let entries = path.object(value)?;
    path.check_keys(entries, "field, kind, result, sender")?;
    let field_at = path.key("field");
    let field_name = field_at.read_string(path.required(entries, "field")?)?;
    let field = field_called(&fields, field_name, &field_at)?;
    let parts = &fields[field].parts;
    if parts.is_empty() {
        return Err(refusal![
            field_at,
            "the cell field `",
            field_name,
            "` is not split: a cell names parts of a split field"
        ]);
    }
    let mut taken: Vec<usize> = Vec::with_capacity(3);
    let mut part = |key: &str| -> Result<Option<usize>, Refused> {
        let Some(v) = optional(entries, key) else {
            return Ok(None);
        };
        let here = path.key(key);
        let name = here.read_string(v)?;
        let Some(index) = parts.iter().position(|p| p.name == name) else {
            return Err(no_part(&here, field_name, name));
        };
        if taken.contains(&index) {
            return Err(refusal![
                here,
                "the part `",
                name,
                "` is named twice in the cell"
            ]);
        }
        taken.push(index);
        Ok(Some(index))
    };
    let kind = part("kind")?;
    let result = part("result")?;
    let sender = part("sender")?;
    if kind.is_none() && result.is_none() && sender.is_none() {
        return Err(path.refuse("a cell names at least one of `kind`, `result` and `sender`"));
    }
    Ok(CellSpec {
        field,
        kind,
        result,
        sender,
    })
}
