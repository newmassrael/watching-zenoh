// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y579 (G3 + G6-serde) — the LEAF-SCALAR field walker: a decode that
//! reports, for every scalar on the wire, the byte span it came from.
//!
//! ## What was missing
//!
//! Sub-codec granularity is already free. `SceCursor::remaining()` is public,
//! so calling `MsgPut::decode` by hand and differencing the cursor yields that
//! message's exact span — which is how the R311y577 measurement derived
//! `header [0..1) keyexpr [1..9) body [9..16)`. What no amount of cursor
//! differencing yields is a span for a scalar INSIDE a leaf codec: the VLE
//! `sn`, the length prefix in front of a payload, the `zid` bytes. The
//! generated decode reads them and returns the values; the offsets die inside
//! the function.
//!
//! A dissector needs those offsets. "Byte 14 is where this key expression's
//! length prefix says 9" is the difference between a decode and a dissection.
//!
//! ## Why a walker rather than a span-emitting codegen template
//!
//! The other route is upstream: teach the SCE Rust codec template to emit a
//! parallel `decode_spans`. That is the better long-run answer and it is not
//! available here — `vendor/sce` is read-only from wz sessions (`CLAUDE.md`,
//! External references), so a template change cannot be made, tested, or
//! pinned from this workspace.
//!
//! What makes the walker safe is not care, it is the DIFFERENTIAL GATE. A
//! hand-written mirror of a generated decode is exactly the kind of code that
//! rots the moment the generator changes. So no walker is trusted on its own:
//! `tests` below drives every walker and the generated codec over the same
//! bytes and rejects any disagreement in (a) the values, (b) the total byte
//! count consumed, and (c) whether the leaf spans TILE the consumed range with
//! no gap and no overlap. A regenerated codec that shifts a field reds the
//! gate rather than silently producing spans that point at the wrong bytes.
//!
//! ## G6-serde
//!
//! [`Field`] is wz's own type, so unlike the codegen'd `*Owned` mirrors (whose
//! derive set is SCE's and whose tree is read-only here — see
//! [`crate::inbound::InboundFrame`]'s note) it can carry whatever derives a
//! consumer needs. It derives `Debug` + `Clone` + `PartialEq` always,
//! `serde::Serialize` + `Deserialize` under the `dissect-serde` feature, and
//! renders to JSON via [`to_json`] with NO serde dependency at all — a
//! `no_std` + `alloc` build that cannot take a serde dep still gets a
//! machine-readable dissection out.
//!
//! This is the view-model layer G6 asked for, and it is where serde CAN land:
//! the wz side of the boundary. It does not put serde on the codec structs and
//! does not claim to.
//!
//! ## Coordinate space
//!
//! Every [`Span`] in one dissection is in ONE coordinate space, chosen by the
//! caller via the `base` passed to [`SpanCursor::with_base`] /
//! [`dissect_batch`]. Pass the byte offset of this message within the capture
//! and every span — including the ones nested inside a batch record inside a
//! frame — reads as a capture offset directly. Pass `0` and they are
//! message-relative. The walker never mixes the two.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use sce_forge_runtime::codec::{CodecError, SceCursor};
use wz_codecs::whatami::WhatAmI;

/// A half-open byte range `[start, end)` in the dissection's coordinate space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(
    feature = "dissect-serde",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Span {
    /// First byte of the field.
    pub start: usize,
    /// One past the last byte of the field.
    pub end: usize,
}

impl Span {
    /// Width in bytes. Zero for a field that occupies no wire bytes (an empty
    /// ext body, a zero-length payload).
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// `true` when the field occupies no wire bytes. Present because clippy
    /// asks for it next to `len`, and because "the field is there but empty"
    /// is a real wire state a consumer renders differently from absent.
    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }
}

/// The value a walked field carries, and — as importantly — whether its span
/// is its OWN bytes or an alias of another field's.
///
/// The distinction is load-bearing: [`Bits`](FieldValue::Bits) and
/// [`Flag`](FieldValue::Flag) are decoded from a carrier byte some other field
/// already claims, so counting them in the tiling would double-count that byte.
/// [`is_alias`](FieldValue::is_alias) is the single predicate that separates
/// the two, and the tiling gate is written against it rather than against a
/// list of variant names that a new variant could silently fall outside of.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "dissect-serde",
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum FieldValue {
    /// A multi-bit subfield of a carrier byte (a MID, a 2-bit encoding
    /// selector). ALIASES the carrier's span.
    Bits(u64),
    /// A single bit of a carrier byte. ALIASES the carrier's span.
    Flag(bool),
    /// A decoded unsigned scalar. Carried rather than left to the span
    /// because for a VLE field the span's raw bytes are NOT the value — that
    /// gap is the whole reason this module exists.
    Uint(u64),
    /// Raw bytes, carried owned so a dissection outlives the buffer it was
    /// read from (the same reason the inbound path owns its payloads).
    Bytes(Vec<u8>),
    /// A ZenohId: the raw wire bytes of a `zid` field, carried owned like
    /// [`Bytes`](FieldValue::Bytes) and OWNING their span the same way.
    ///
    /// A zid is an identity with a canonical text, not opaque bytes,
    /// and the two were one variant until a consumer found the text wrong. A
    /// `Bytes` field is written as the hex of its span, per byte in wire order,
    /// and that is right for a payload and wrong for a zid: zenoh prints a zid
    /// as the little-endian id read as a `u128`, i.e. the bytes REVERSED
    /// ([`zid_to_zenoh_hex`](crate::zid_hex::zid_to_zenoh_hex)). Rendering it
    /// through a generic bytes arm made this document and every other place that
    /// names a node disagree about one identity.
    ///
    /// The bytes are still the wire's, and still what the span names, so a
    /// consumer drawing the field on a hex column highlights the right cells and
    /// reads the identity text beside them. Only the JSON word and its `value`
    /// are decided by the variant: `kind` is `zid` and `value` is zenoh's
    /// spelling.
    Zid(Vec<u8>),
    /// UTF-8 text the decode validated.
    Text(String),
    /// A sub-structure walked into its own fields. The parent's span covers
    /// exactly the children's.
    Nested(Vec<Field>),
    /// A sub-structure whose SPAN is known but whose interior this build does
    /// not walk. An honest terminal: the bytes are accounted for and the
    /// consumer is told they were not broken down, which is different from
    /// claiming there was nothing inside.
    Opaque,
    /// What a carrier byte's bits MEAN, resolved from a table this build holds
    /// rather than read off the wire. ALIASES the carrier's span, like
    /// [`Bits`](FieldValue::Bits) and [`Flag`](FieldValue::Flag), and for the
    /// same reason: the bytes belong to a field that already claims them.
    ///
    /// Distinct from `Bits` because it is a DERIVED reading and a consumer is
    /// entitled to know which of the two it has — an id is what the sender
    /// wrote, a label is what this build makes of it, and a later build may
    /// name what this one could not. Distinct from
    /// [`Text`](FieldValue::Text) because that is UTF-8 the decode VALIDATED
    /// out of the wire; nothing about a label came from the wire but the bits
    /// it was looked up from.
    ///
    /// `Cow` for the reason [`Field::name`] is one: `Deserialize` cannot borrow
    /// a `&'static str`. Every producer hands in a `&'static str`, so the
    /// producing path allocates nothing.
    Label(Cow<'static, str>),
}

impl FieldValue {
    /// `true` when this value was decoded from bytes another field already
    /// claims, so its span must not be counted toward the tiling.
    pub fn is_alias(&self) -> bool {
        matches!(
            self,
            FieldValue::Bits(_) | FieldValue::Flag(_) | FieldValue::Label(_)
        )
    }

    /// The word [`to_json`] writes as this value's `kind`, written ONCE.
    ///
    /// R2182 (open-debt item 555). Literals in an exhaustive match, which is
    /// `RefusedUnder::name`'s shape one crate over and for the reason that one
    /// gives: a variant added with someone else's word compiles, lands, and
    /// silently shares it.
    ///
    /// THE EMITTER CALLS THIS, so the word on the wire and the word in the
    /// walk below are one thing rather than two that agree. Before this round
    /// they were two: the arms of `push_json` spelled the words and the only
    /// walk that collected them lived inside `mod tests`, where no consumer
    /// surface could reach it — so `fields[].kind` went out as a closed set
    /// nothing declared, and the consuming surface that switches on it was
    /// missing `opaque` outright.
    pub fn kind_word(&self) -> &'static str {
        match self {
            FieldValue::Bits(_) => "bits",
            FieldValue::Flag(_) => "flag",
            FieldValue::Uint(_) => "uint",
            FieldValue::Bytes(_) => "bytes",
            FieldValue::Zid(_) => "zid",
            FieldValue::Text(_) => "text",
            FieldValue::Opaque => "opaque",
            FieldValue::Label(_) => "label",
            FieldValue::Nested(_) => "nested",
        }
    }

    /// Every word [`Self::kind_word`] can return, WALKED rather than written
    /// down, in the order `next_kind` chains them.
    ///
    /// A code span rather than a link, because that successor is private: the
    /// walk is the public fact and the chain is how it is built. Rendering it
    /// as a link makes the doc build FAIL on this crate's `warnings = "deny"`,
    /// which Layer C1bz counts (538 -> 539 on the first run of this round).
    ///
    /// The population `wz-capture`'s `doc_revision` declares the `fields.kind`
    /// family from, and the reason it is a walk: a list would widen only when
    /// someone remembered, and a vocabulary that widens in silence is the whole
    /// of item 552.
    ///
    /// ⚠ R2182 — this used to end "a variant added later joins this at
    /// `cargo build`", and that was wrong in the direction that costs: the
    /// exhaustive match below forces a new variant to HAVE a successor and
    /// forces nothing to have it AS one, so a variant nobody chains to is
    /// simply not walked. Measured, with a ninth variant carrying only the
    /// arms the compiler demands: 1644 tests here and 653 in `wz-capture`
    /// stayed green while this reported eight words for a nine-word type.
    /// What holds the walk to the type is the test
    /// `the_kind_walk_reaches_every_variant_the_derive_knows`, which compares
    /// it against the variant list `serde`'s derive writes.
    pub fn kind_words() -> Vec<&'static str> {
        Self::kind_representatives()
            .iter()
            .map(Self::kind_word)
            .collect()
    }

    /// ONE VALUE OF EACH KIND, in the order `next_kind` chains them — the walk
    /// [`Self::kind_words`] reports the words of.
    ///
    /// R2184 (open-debt item 556). The vocabulary alone is not enough for the
    /// axis that round declares: which keys arrive BESIDE `kind` is a property
    /// of the rendering, so deriving it needs a value to render and not only a
    /// word. Held here rather than rebuilt by each caller for the reason the
    /// walk above is: a second chain is a second answer about which variants
    /// exist, and `wz-capture` — which owns the document contract — cannot see
    /// this crate's `mod tests`.
    ///
    /// The payloads are FURNITURE. Only the discriminant is read, so the
    /// cheapest value of each shape is handed back, and a caller must not
    /// conclude anything from the numbers or the emptiness inside them.
    pub fn kind_representatives() -> Vec<Self> {
        let mut out = Vec::new();
        let mut cursor = Some(FieldValue::Bits(0));
        while let Some(value) = cursor {
            cursor = value.next_kind();
            out.push(value);
        }
        out
    }

    /// One representative of the variant after this one, in a fixed order.
    ///
    /// Exhaustive on purpose: a new [`FieldValue`] variant does not compile
    /// until it is given a successor here. That is HALF of what
    /// [`Self::kind_words`] needs, and R2182 found it had been mistaken for
    /// all of it — the arm the compiler demands makes the new variant a SOURCE
    /// of the chain and never a destination, so one nothing points at is left
    /// out of the walk in silence. The other half is supplied by
    /// `the_kind_walk_reaches_every_variant_the_derive_knows`: a variant added
    /// here needs a PREDECESSOR before it is in the vocabulary at all, and the
    /// compiler will not ask for one. The payloads are FURNITURE
    /// — only the discriminant is read — so the cheapest value of each shape is
    /// handed in.
    fn next_kind(&self) -> Option<Self> {
        Some(match self {
            FieldValue::Bits(_) => FieldValue::Flag(true),
            FieldValue::Flag(_) => FieldValue::Uint(0),
            FieldValue::Uint(_) => FieldValue::Bytes(Vec::new()),
            FieldValue::Bytes(_) => FieldValue::Zid(Vec::new()),
            FieldValue::Zid(_) => FieldValue::Text(String::new()),
            FieldValue::Text(_) => FieldValue::Opaque,
            FieldValue::Opaque => FieldValue::Label(Cow::Borrowed("")),
            FieldValue::Label(_) => FieldValue::Nested(Vec::new()),
            FieldValue::Nested(_) => return None,
        })
    }
}

/// One named field of a dissected message, with the bytes it came from.
///
/// # The field-name vocabulary, and where each name comes from
///
/// R311y595. A consumer that RENDERS the tree needs none of this — the JSON
/// shape is closed and a new walker cannot change it: `name`, `start`, `end`,
/// `selector_path` (the selector's name for the node, or `null`: see
/// [`to_json`]),
/// `kind`, and then AT MOST ONE further key chosen by the `kind` word —
/// `value` for the six scalar words, `fields` for `nested`, and none at all for
/// `opaque`, whose span is the whole answer.
///
/// ⚠ R2182 (open-debt item 555) — that sentence used to read "`name` / `start`
/// / `end` / `kind` / `value`, recursively", which is what an author sees on
/// seven of the eight arms. It was wrong about `nested` and wrong about
/// `opaque`, and the consuming surface that reads this tree was missing
/// `opaque` outright. It is now held by
/// `the_field_object_carries_one_key_per_kind_word`, which DERIVES the map by
/// rendering every arm rather than reading it here — the arms are what this
/// paragraph is a summary of, and a summary nothing measures is how the old
/// one stayed wrong. A consumer that LOOKS A NAME UP needs more than the shape,
/// because
/// then it is depending on a specific string, and the three sources those
/// strings come from have very different stability:
///
/// | source | count | who decides |
/// |---|---:|---|
/// | a generated codec's struct field | 50 | the wire spec, via `out/wz-codecs` |
/// | zenoh's own flag letters and variant names | 27 | the wire spec |
/// | **wz's own vocabulary** | **26** | **this crate** |
///
/// Only the third is a wz decision, and it is enumerated here so that keying on
/// one is an informed choice rather than an accident. `scripts/lib/`
/// `dissect_name_census.py` holds the same three sets and FAILS Layer C0 if a
/// walker invents a name outside them, if a codec field goes unwalked without a
/// declared reason, or if either allowlist goes stale.
///
/// The twenty-six, with why each is not simply the codec's name:
///
/// * `hdr` — a nested record's header byte, where the codec's field is `header`
/// * `ext` — one entry of an extension chain; the codec models the chain
/// * `ext_id` — the extension id bits, split out of the entry header: the FOUR
///   bits zenoh's `iext::ID_MASK` gives it, not the five a `& 0x1F` reads
/// * `ext_name` — what the entry's eid MEANS in the carrier it was read from
///   ([`crate::ext_name`]). Not a codec field and not read off the wire — a table
///   lookup, which is why it is a [`Label`](FieldValue::Label) rather than
///   [`Text`](FieldValue::Text), and why it is ABSENT rather than guessed when the
///   carrier declares no such extension
/// * `mapping` — zenoh-protocol's `WireExpr::mapping`, which the wire carries as
///   the M bit of the header holding the key expression (1 the sender's ids, 0
///   the receiver's); wz's codec encodes it as the local/nonlocal variant TAG
///   rather than as a field. ABSENT on a `DeclareKeyExpr`, whose header has no M
///   bit to read it from
/// * `has_schema` — the packed encoding's bit 0, surfaced as a flag
/// * `zid_len_m1` — the zid length is stored minus one, and the name says what
///   the bytes hold rather than what they mean
/// * `locator_entry` — one locator record. **Not** `locator`: [`Field::find`] is
///   first-match-by-name, so a group sharing its leaf's name shadows it (R311y585)
/// * `keyexprs` / `subscribers` / `queryables` / `tokens` — the Declare body's
///   four groups
/// * `current` / `future` — Interest mode bits
/// * `restricted` — an Interest options bit
/// * `what` — Scout's what-am-I-looking-for bits
/// * `rest` — trailing bytes a walker read but does not name further
/// * `unparsed` — bytes after a halt; the best-effort marker, not a wire field
/// * `shm_descriptor` — the `Put` / `Err` payload slot when the body ext chain
///   carries the SHM marker. **Not** `payload`, and the split is the point:
///   the codec's field IS the payload, these bytes are an ADDRESS, and sharing
///   one name is exactly what let a reader take one for the other (R311y597).
///   In a `Put` it sits inside a `slice_entry`, the slice whose kind is
///   shared-memory
/// * `slice_entry` — one element of a sliced `Put` payload, held apart from the
///   `slices` aggregate by the same shadowing rule as `locator_entry`
/// * `linkstate` — an OAM ZBuf body walked as a `LinkstateList`; the codec
///   names the body `value`, and only the OAM id says which body it is
/// * `linkstate_entry` — one `Linkstate` record, held apart from the
///   `link_states` aggregate by the same shadowing rule as `locator_entry`
/// * `source_info` / `responder_id` / `query_body` / `wire_expr` / `qos` /
///   `shm` — the `ExtZbuf` bodies `walk_ext_zbuf_body` reads. On `linkstate`'s
///   rule: the codec models an extension body as `value`, and only the carrier
///   plus the eid says which structure those bytes hold
/// * `eid` — the entity id inside `source_info` / `responder_id`. No generated
///   codec in this tree declares it; both bodies are hand-encoded
/// * `priority_sn` / `priority` — one row of `Join`'s `qos` table and which
///   priority it is. The row is upstream's own `PrioritySn`; the priority is
///   POSITIONAL, so it is emitted from the index rather than read off the wire
/// * `alice_segment` / `alice_challenge` / `bob_segment` — the establishment
///   `shm` handshake's fields, named as upstream's own `InitSyn` / `InitAck`
///   structs name them; no generated codec in this tree declares them
///
/// ⚠ Two codec fields have no walker and are carried by name in the census.
/// R311y597 closed nine of the eleven at once by landing the `linkstate`
/// walker — the census's stale-declaration rule FORCED them out rather than
/// leaving them to be noticed, which is the behaviour it was built for.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "dissect-serde",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Field {
    /// Wire name of the field, matching the generated codec's struct field
    /// where one exists so a reader can move between the two without a
    /// translation table.
    ///
    /// A `Cow` rather than a bare `&'static str` for ONE reason: `Deserialize`
    /// cannot be derived for a `&'static str` (there is no borrow from `'de`
    /// that lives forever), and a view model that only serializes OUT is half
    /// of what G6 asked for. Every walker still hands in a `&'static str`, so
    /// the producing path allocates nothing; only a name read back off the
    /// wire becomes owned.
    pub name: Cow<'static, str>,
    /// The bytes this field was decoded from.
    pub span: Span,
    /// What was decoded.
    pub value: FieldValue,
}

impl Field {
    /// Collect the spans of every NON-alias terminal under this field, in
    /// wire order. A [`Nested`](FieldValue::Nested) contributes its children
    /// rather than itself, so the result is the flat tiling of the field's
    /// bytes; the tiling gate compares it against the range the codec
    /// consumed.
    pub fn leaf_spans(&self, out: &mut Vec<Span>) {
        match &self.value {
            FieldValue::Nested(children) => {
                for child in children {
                    child.leaf_spans(out);
                }
            }
            v if v.is_alias() => {}
            _ => out.push(self.span),
        }
    }

    /// Depth-first search for the first field with this name, this field
    /// included. Consumers reach for one field ("what is the sn?") far more
    /// often than they walk the whole tree.
    pub fn find(&self, name: &str) -> Option<&Field> {
        if self.name == name {
            return Some(self);
        }
        if let FieldValue::Nested(children) = &self.value {
            for child in children {
                if let Some(hit) = child.find(name) {
                    return Some(hit);
                }
            }
        }
        None
    }
}

/// Wrap `fields` as one named parent spanning `[start, end)`.
fn group(name: &'static str, start: usize, end: usize, fields: Vec<Field>) -> Field {
    Field {
        name: name.into(),
        span: Span { start, end },
        value: FieldValue::Nested(fields),
    }
}

/// A bit-derived field aliasing `carrier`'s span.
fn flag(name: &'static str, carrier: Span, set: bool) -> Field {
    Field {
        name: name.into(),
        span: carrier,
        value: FieldValue::Flag(set),
    }
}

/// A multi-bit subfield aliasing `carrier`'s span.
fn bits(name: &'static str, carrier: Span, value: u64) -> Field {
    Field {
        name: name.into(),
        span: carrier,
        value: FieldValue::Bits(value),
    }
}

/// A table-resolved reading of `carrier`'s bits, aliasing its span.
fn label(name: &'static str, carrier: Span, value: &'static str) -> Field {
    Field {
        name: name.into(),
        span: carrier,
        value: FieldValue::Label(Cow::Borrowed(value)),
    }
}

/// A cursor that reads exactly what the generated codecs read, and records
/// where each read came from.
///
/// It OWNS an [`SceCursor`] rather than re-implementing the primitives, so
/// the VLE reader here is the same VLE reader the codec uses — a walker
/// cannot disagree with the codec about how many bytes a VLE occupies,
/// because it is not a second implementation.
#[derive(Clone)]
pub struct SpanCursor<'a> {
    cur: SceCursor<'a>,
    /// The length of what is walked, [`Self::absent`] included.
    len: usize,
    base: usize,
    /// Bytes at the end of what is walked that `cur` does not hold
    /// ([`Front`](crate::unit_front::Front)). Only [`Self::content`] and
    /// [`Self::skip`] step over them, and every other read that reaches them
    /// answers as at the end of a buffer.
    absent: usize,
    /// The most bytes kept of a content field that runs into the absent ones.
    keep: usize,
}

impl<'a> SpanCursor<'a> {
    /// Wrap `buf` with spans reported relative to its first byte.
    pub fn new(buf: &'a [u8]) -> Self {
        Self::with_base(buf, 0)
    }

    /// Wrap `buf` with spans reported relative to `base` — the offset of
    /// `buf[0]` in whatever coordinate space the caller wants the dissection
    /// expressed in (a capture offset, a stream offset, a frame offset).
    pub fn with_base(buf: &'a [u8], base: usize) -> Self {
        Self {
            cur: SceCursor::new(buf),
            len: buf.len(),
            base,
            absent: 0,
            keep: usize::MAX,
        }
    }

    /// Wrap a run of which only the first bytes are at hand, with spans as
    /// [`Self::with_base`] reports them over the whole of it.
    pub(crate) fn over(front: crate::unit_front::Front<'a>, base: usize) -> Self {
        Self {
            cur: SceCursor::new(front.bytes),
            len: front.bytes.len().saturating_add(front.absent),
            base,
            absent: front.absent,
            keep: front.keep,
        }
    }

    /// Current absolute offset. Derived from the cursor's own `remaining()`
    /// on every call rather than tracked in a counter, so a sub-codec decode
    /// that advances the cursor behind this type's back cannot desync it.
    pub fn offset(&self) -> usize {
        // The cursor never holds more than the buffer it was made over.
        self.base
            .saturating_add(self.len.saturating_sub(self.remaining()))
    }

    /// Bytes left to read, the absent ones included.
    pub fn remaining(&self) -> usize {
        self.cur.remaining().saturating_add(self.absent)
    }

    /// The next byte without consuming it — the peek-byte variant dispatch
    /// every envelope codec performs before decoding its body.
    pub fn peek_u8(&self) -> Result<u8, CodecError> {
        let [byte] = *self.peek_array::<1>()?;
        Ok(byte)
    }

    /// Read one byte.
    pub fn u8(&mut self, name: &'static str) -> Result<(u8, Field), CodecError> {
        let start = self.offset();
        let [v] = *self.peek_array::<1>()?;
        self.cur.advance(1)?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v as u64),
            },
        ))
    }

    /// Read a little-endian `u16` — the `batch_size` shape shared by INIT and
    /// JOIN.
    pub fn u16_le(&mut self, name: &'static str) -> Result<(u16, Field), CodecError> {
        let start = self.offset();
        let v = u16::from_le_bytes(*self.peek_array::<2>()?);
        self.cur.advance(2)?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v as u64),
            },
        ))
    }

    /// Read a base-128 VLE `u64`.
    pub fn vle_u64(&mut self, name: &'static str) -> Result<(u64, Field), CodecError> {
        let start = self.offset();
        let v = self.cur.read_vle_u64()?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v),
            },
        ))
    }

    /// Read a base-128 VLE field that REFUSES a value wider than 16 bits —
    /// upstream's `Zenoh080Bounded<u16>` shape.
    ///
    /// R311y597 introduced it for `LinkstateWeight.weight` on the rule that a
    /// dissector must not accept what its own codec rejects. The rule is
    /// right; the premise under it was not. That codec's refusal was itself
    /// the defect — upstream reads a weight on the PLAIN `Zenoh080`
    /// (`zenoh/src/net/codec/linkstate.rs:125`), which truncates — so R311y880
    /// moved the field to [`Self::vle_u16_truncated`] on both sides of the
    /// codegen boundary at once.
    ///
    /// The field that selects it is a key expression's scope, which upstream
    /// reads as `Zenoh080Bounded::<ExprId>` ([`walk_wireexpr`]). A call site is
    /// not free — `scripts/lib/narrow_vle_read_census.py` reds until someone
    /// names the upstream codec that decides the field.
    pub fn vle_u16(&mut self, name: &'static str) -> Result<(u16, Field), CodecError> {
        let start = self.offset();
        let v = self.cur.read_vle_u16()?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v as u64),
            },
        ))
    }

    /// Read a base-128 VLE field whose WIRE width is a full zint but whose
    /// VALUE width is 16 bits — the OAM `id` in both namespaces (R311y879) and
    /// the linkstate `weight` (R311y880).
    ///
    /// The third reader rather than a flag on one of the two above, because
    /// these fields agree with NEITHER. [`Self::vle_u16`] refuses a value past
    /// 16 bits, in a message stock zenoh reads to the end; [`Self::vle_u64`]
    /// renders the wide value, which is a number no peer computes. Upstream does the third
    /// thing — reads the zint whole and keeps its low 16 bits
    /// ([`wz_codecs::wire_const::zint_as_u16`]) — so the span covers every wire
    /// byte while the rendered value is what the receiving peer will act on.
    ///
    /// It reads the SHAPE, not a field: which field's name applies is the
    /// caller's knowledge, which is why the two per-field accessors
    /// (`oam_id_from_wire`, `linkstate_weight_from_wire`) live beside the shape
    /// rather than being called from here.
    pub fn vle_u16_truncated(&mut self, name: &'static str) -> Result<(u16, Field), CodecError> {
        let start = self.offset();
        let v = wz_codecs::wire_const::zint_as_u16(self.cur.read_vle_u64()?);
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v as u64),
            },
        ))
    }

    /// Read a base-128 VLE `u32` — the `Encoding.packed_id` width.
    pub fn vle_u32(&mut self, name: &'static str) -> Result<(u32, Field), CodecError> {
        let start = self.offset();
        let v = self.cur.read_vle_u32()?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Uint(v as u64),
            },
        ))
    }

    /// Read `n` raw bytes.
    pub fn bytes(&mut self, name: &'static str, n: usize) -> Result<Field, CodecError> {
        self.owned_bytes(name, n, FieldValue::Bytes)
    }

    /// The next `n` bytes, as a field called `name` whose value `value` makes of them.
    fn owned_bytes(
        &mut self,
        name: &'static str,
        n: usize,
        value: fn(Vec<u8>) -> FieldValue,
    ) -> Result<Field, CodecError> {
        let start = self.offset();
        let raw = self.cur.peek_slice(n)?.to_vec();
        self.cur.advance(n)?;
        Ok(Field {
            name: name.into(),
            span: Span {
                start,
                end: self.offset(),
            },
            value: value(raw),
        })
    }

    /// Read `n` bytes of what the message carries for the application.
    ///
    /// The one read that a run held by its front ([`Self::over`]) can end in:
    /// where the field runs past the bytes at hand, the span covers all `n` and
    /// the value is the first `keep` of them, so a value shorter than its span
    /// says it was not read whole. `NeedMoreBytes` where the front does not
    /// reach that far.
    pub fn content(&mut self, name: &'static str, n: usize) -> Result<Field, CodecError> {
        let start = self.offset();
        let kept = if n <= self.cur.remaining() {
            n
        } else {
            n.min(self.keep)
        };
        let raw = self.cur.peek_slice(kept)?.to_vec();
        self.skip(n)?;
        Ok(Field {
            name: name.into(),
            span: Span {
                start,
                end: self.offset(),
            },
            value: FieldValue::Bytes(raw),
        })
    }

    /// Step over `n` bytes, absent ones included.
    fn skip(&mut self, n: usize) -> Result<(), CodecError> {
        let here = n.min(self.cur.remaining());
        let absent = self
            .absent
            .checked_sub(n.saturating_sub(here))
            .ok_or(CodecError::NeedMoreBytes)?;
        self.cur.advance(here)?;
        self.absent = absent;
        Ok(())
    }

    /// The next `N` bytes without consuming them, as an array: a peek of a length the
    /// compiler knows.
    fn peek_array<const N: usize>(&self) -> Result<&'a [u8; N], CodecError> {
        self.cur
            .peek_slice(N)?
            .first_chunk::<N>()
            .ok_or(CodecError::NeedMoreBytes)
    }

    /// Read a ZenohId of `n` wire bytes, as a field called `name`.
    ///
    /// The one constructor of a [`FieldValue::Zid`], so the seven
    /// places a codec names a `zid` cannot each choose whether it is an identity
    /// or opaque bytes. The bytes and the span are exactly what
    /// [`Self::bytes`] returns; only the variant differs. The name is a
    /// parameter, like every other `Cursor` reader's, so the field-name census
    /// reads the literal at each call site instead of a name buried here.
    ///
    /// A zid longer than [`CREDENTIAL_ZID_BYTES`] is refused with
    /// `LengthOutOfRange`, as the codecs refuse it (`sce:max-size="16"` on
    /// every zid field of `sources/codecs`) and as zenoh does. Five of the
    /// seven places take the length from a four-bit nibble and cannot exceed
    /// it; the timestamp and the linkstate entry take a VLE count, and before
    /// this check they showed a zid of any length that no session decodes.
    /// Every reader of a zid field ([`crate::zid_hex::zid_to_zenoh_hex`]
    /// first) reads at most sixteen bytes, so a longer one printed as a zid
    /// that did not name its own bytes.
    ///
    /// [`CREDENTIAL_ZID_BYTES`]: crate::credential_identity::CREDENTIAL_ZID_BYTES
    pub fn zid(&mut self, name: &'static str, n: usize) -> Result<Field, CodecError> {
        if n > crate::credential_identity::CREDENTIAL_ZID_BYTES {
            return Err(CodecError::LengthOutOfRange);
        }
        self.owned_bytes(name, n, FieldValue::Zid)
    }

    /// Read every remaining byte.
    pub fn tail(&mut self, name: &'static str) -> Result<Field, CodecError> {
        self.bytes(name, self.remaining())
    }

    /// The bytes left that are at hand, WITHOUT consuming them.
    ///
    /// What a walker needs when the SHAPE of a body is decided by counting its
    /// records before naming them — [`walk_pubkey_challenge_body`] reads one,
    /// two or three ZBufs and each count is a different stage of the same
    /// handshake, so the names cannot be chosen until the count is known.
    /// Peeking is what lets that decision be made without a second cursor that
    /// could disagree with this one about where the body ends.
    fn peek_rest(&self) -> Result<&[u8], CodecError> {
        self.cur.peek_slice(self.cur.remaining())
    }

    /// Read `n` bytes as UTF-8, rejecting invalid sequences exactly as the
    /// generated string decode does.
    pub fn text(&mut self, name: &'static str, n: usize) -> Result<Field, CodecError> {
        let start = self.offset();
        let raw = self.cur.peek_slice(n)?;
        let s = core::str::from_utf8(raw).map_err(|_| CodecError::InvalidUtf8)?;
        let owned = String::from(s);
        self.cur.advance(n)?;
        Ok(Field {
            name: name.into(),
            span: Span {
                start,
                end: self.offset(),
            },
            value: FieldValue::Text(owned),
        })
    }

    /// Run `f` and wrap whatever it walked as one named parent field.
    pub fn nested<F>(&mut self, name: &'static str, f: F) -> Result<Field, CodecError>
    where
        F: FnOnce(&mut Self) -> Result<Vec<Field>, CodecError>,
    {
        let start = self.offset();
        let children = f(self)?;
        Ok(group(name, start, self.offset(), children))
    }

    /// Delegate to a generated codec's own `decode` and record ONLY the span
    /// it consumed.
    ///
    /// The escape hatch that keeps this module honest about its coverage: a
    /// structure nobody has written a walker for is still accounted for byte
    /// for byte, and is reported as [`Opaque`](FieldValue::Opaque) rather than
    /// as a leaf that was fully understood.
    pub fn opaque<T, F>(&mut self, name: &'static str, f: F) -> Result<(T, Field), CodecError>
    where
        F: FnOnce(&mut SceCursor<'a>) -> Result<T, CodecError>,
    {
        let start = self.offset();
        let v = f(&mut self.cur)?;
        Ok((
            v,
            Field {
                name: name.into(),
                span: Span {
                    start,
                    end: self.offset(),
                },
                value: FieldValue::Opaque,
            },
        ))
    }
}

// ── Shared leaf walkers ──────────────────────────────────────────────

/// Whether a walked extension chain carried an entry with the given id.
///
/// Reads the walker's OWN output rather than re-parsing the bytes, and looks
/// only at the chain's DIRECT entries — deliberately not [`Field::find`],
/// which is first-match-by-name across the whole subtree and would happily
/// match a field nested inside something else.
///
/// Matches on the EID — the header with only the chain flag dropped, so the
/// mandatory and encoding bits are part of it — and not on the 4-bit id. That
/// is [`crate::ext_header::ext_eid`]'s whole reason for existing (R311y505): two
/// different extensions may share an id and be told apart by their encoding, so
/// matching a capability by id alone accepts an UNRELATED extension as the one
/// asked for. The aggregation layer already matched this way
/// (`wz-capture/src/agg.rs`, `ext_eid(body_ext_id::SHM | EXT_FLAG_M)`); this
/// function is what brought the field layer into agreement with it.
fn chain_carries_ext_eid(chain: &[Field], eid: u8) -> bool {
    chain.iter().any(|entry| match &entry.value {
        FieldValue::Nested(leaves) => leaves.iter().any(|f| {
            f.name == "header"
                && match &f.value {
                    FieldValue::Uint(raw) => crate::ext_header::ext_eid(*raw as u8) == eid,
                    _ => false,
                }
        }),
        _ => false,
    })
}

/// The `Put` / `Err` payload slot, which is NOT always a payload.
///
/// R311y597 — when the body ext chain carries the SHM marker
/// ([`crate::ext_header::body_ext_id::SHM`]) the sender put a DESCRIPTOR here
/// in place of the data, and the data itself never traversed the network.
/// Rendering those bytes as `payload` made a reader take an address for
/// content, which is precisely the misreading this module exists to prevent —
/// and it is worse than showing nothing, because nothing is visibly nothing.
///
/// The interior is deliberately NOT walked, and that is a decision rather than
/// a gap this round ran out of time for. TWO INCOMPATIBLE LAYOUTS reach this
/// slot and nothing on the wire discriminates them: wz emits its own scoped
/// `VLE(length) VLE(segment_id) VLE(generation)`
/// (`extshm::encode_shm_descriptor`, live from `push_build.rs`), while stock
/// zenoh emits a `ShmBufInfo` carrying a `MetadataDescriptor` plus a
/// `ChunkDescriptor`. ANY bytes parse as three VLEs, so guessing wz's layout
/// on zenoh's traffic would emit confident wrong fields — the same defect
/// wearing a different name. [`FieldValue::Opaque`] states what is true: the
/// span is accounted for and the interior was not broken down.
/// The SHM marker's full identity, as stock zenoh puts it on the wire:
/// `zenoh::put::ext::Shm` / `zenoh::err::ext::Shm` are `zextunit!(0x2, true)`,
/// so the byte is the id, the MANDATORY flag, and the `Unit` encoding — `0x12`.
///
/// Written as the composition rather than as `0x12` so the three facts it is
/// made of stay legible, and derived through
/// [`ext_eid`](crate::ext_header::ext_eid) so it is a comparison key rather than
/// a byte that happens to match one. The bare id `0x02` — which is what the
/// field layer used to look for, and what both of its witnesses used to build —
/// is a DIFFERENT extension identity that stock zenoh never sends here.
const SHM_MARKER_EID: u8 = crate::ext_header::ext_eid(
    crate::ext_header::body_ext_id::SHM
        | crate::ext_header::EXT_FLAG_M
        | crate::ext_header::EXT_ENC_UNIT,
);

fn payload_or_shm_descriptor(
    c: &mut SpanCursor<'_>,
    n: usize,
    is_shm: bool,
) -> Result<Field, CodecError> {
    if is_shm {
        let (_, field) = c.opaque("shm_descriptor", |cur| {
            cur.peek_slice(n)?;
            cur.advance(n)
        })?;
        Ok(field)
    } else {
        c.content("payload", n)
    }
}

/// `ExtEntry` — a TLV entry: one header byte then the body its encoding
/// selects.
///
/// # The header byte's four fields, and the one this walker used to get wrong
///
/// zenoh's `iext` (`commons/zenoh-protocol/src/common/extension.rs`) splits the
/// byte four ways: the id in bits 0..3 (`ID_MASK = 0x0F`, four bits and no
/// more), the MANDATORY flag in bit 4 (`FLAG_M`), the 2-bit body encoding in
/// bits 5..6, and the chain continuation in bit 7.
///
/// This walker reported `header & 0x1F` under the name `ext_id`, folding the
/// mandatory flag into the id, and never surfaced that flag as a field at all.
/// Both halves of that were live defects rather than cosmetic ones:
///
/// * Every MANDATORY extension came out `0x10` too high — `NodeId` (`0x3`) read
///   as `19`, `WireExprExt` (`0x0f`) as `31`.
/// * `zenoh::put::ext::Shm` is `zextunit!(0x2, true)`, so the marker whose whole
///   job is to say "the payload slot holds an ADDRESS, not the data" is `0x12`
///   on the wire. The SHM check compared the mis-masked id against a bare
///   `0x02` and therefore never matched real traffic, so
///   `payload_or_shm_descriptor` called the descriptor a `payload` — exactly
///   the misreading R311y597 closed, reopened by the layer below it. Both
///   existing witnesses built the marker as `0x02`, a byte stock zenoh never
///   sends, so the fixtures agreed with the mistake.
/// * The mandatory bit is what the R311y630 admission rule
///   ([`crate::ext_admit`]) turns on, so a reader could not see the input to a
///   decision the participant seam makes.
///
/// # Why the CARRIER is a parameter
///
/// An extension id means nothing without the chain it was read from —
/// [`crate::ext_header::body_ext_id`] states that rule in prose, and the field
/// layer was the one consumer that could not act on it because it walked every
/// chain through one context-free function. `0x3` is `NodeId` on a `Push`,
/// `ResponderId` on a `Response`, `Attachment` on a `Put`, the VALUE on a
/// `Query` and `Auth` on an `Init`. With the carrier in hand the entry carries
/// an `ext_name` ([`crate::ext_name`]), so a reader is told `timeout` instead of
/// being handed `ext_id 6` and left to look it up.
///
/// An id the carrier does not declare gets NO `ext_name` field rather than a
/// guessed one; see [`crate::ext_name::ext_name`] for why that is the ordinary
/// answer in a chain and not the error case.
pub fn walk_ext_entry(
    c: &mut SpanCursor<'_>,
    carrier_kind: crate::ext_name::ExtCarrier,
) -> Result<(bool, Field), CodecError> {
    let ExtEntryHead {
        start,
        header,
        z,
        enc,
        mut fields,
    } = walk_ext_entry_head(c, carrier_kind)?;
    match enc {
        // ExtUnit — no body bytes at all.
        0 => {}
        // ExtZint — a single VLE. The number is the whole body, so a reading
        // of it ALIASES that span rather than replacing it (R311y898): unlike
        // a ZBuf body, there is nothing here a walked group could stand in
        // for, and the packed value stays visible beside its sub-fields.
        1 => {
            let (v, f) = c.vle_u64("value")?;
            let span = f.span;
            fields.push(f);
            if let Some(read) = walk_ext_z64_body(carrier_kind, header, v, span) {
                fields.extend(read);
            }
        }
        // ExtZbuf — a VLE length then that many bytes. Anything else falls
        // through to the codec's own default arm, which is ExtUnit.
        2 => {
            let (n, f) = c.vle_u64("value_len")?;
            fields.push(f);
            let at = c.offset();
            let value = c.bytes("value", n as usize)?;
            let walked = match &value.value {
                FieldValue::Bytes(raw) => walk_ext_zbuf_body(carrier_kind, header, raw, at),
                _ => None,
            };
            fields.push(walked.unwrap_or(value));
        }
        _ => {}
    }
    Ok((z, group("ext", start, c.offset(), fields)))
}

/// What every extension entry starts with: its header byte, the four named
/// bit-ranges of it and, when the carrier declares the id, the extension's name.
/// The body that follows is the caller's, and it is a different one for the
/// entry of a Query's chain that comes after a shared-memory marker
/// ([`walk_query_ext_chain`]), which is why this is not inside
/// [`walk_ext_entry`].
struct ExtEntryHead {
    start: usize,
    header: u8,
    z: bool,
    enc: u8,
    fields: Vec<Field>,
}

fn walk_ext_entry_head(
    c: &mut SpanCursor<'_>,
    carrier_kind: crate::ext_name::ExtCarrier,
) -> Result<ExtEntryHead, CodecError> {
    let start = c.offset();
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let z = (header & crate::ext_header::EXT_FLAG_Z) != 0;
    let enc = (header >> 5) & 0x03;
    let mut fields = alloc::vec![
        header_field,
        bits("ext_id", carrier, crate::ext_header::ext_id(header) as u64),
        flag("m", carrier, crate::ext_header::ext_mandatory(header)),
        bits("encoding", carrier, enc as u64),
        flag("z", carrier, z),
    ];
    if let Some(name) = crate::ext_name::ext_name(carrier_kind, header) {
        fields.push(label("ext_name", carrier, name));
    }
    Ok(ExtEntryHead {
        start,
        header,
        z,
        enc,
        fields,
    })
}

/// The ZBuf extension bodies this build can READ, walked into their fields
/// instead of left as an opaque `value`.
///
/// # The gap this closes
///
/// R311y890. [`crate::ext_name`] made the field layer able to NAME an
/// extension — a reader is told `source_info` instead of `ext_id 1`. It could
/// not READ one: every `ExtZbuf` body, whatever it was, came back as
/// `value: <hex>`. So the surface told a reader precisely which structure it
/// was looking at and then handed over the bytes of it, which is a stranger
/// state than not knowing at all. A `source_info` is where the ORIGIN of a
/// sample is — the publisher's zid, its entity id, its sequence number — and
/// on the analysis surface that is not a detail of the extension, it is the
/// answer to "who sent this".
///
/// # Why exactly these twelve, and not the others
///
/// A walker here is a second implementation of a layout, so it is written only
/// where this tree already holds the FIRST one and a test can judge the two
/// against each other:
///
/// | body | the layout's SSOT in this tree |
/// |---|---|
/// | `source_info` | [`crate::source_info_ext::encode_source_info_ext_body`] |
/// | `responder_id` | [`crate::response_build::encode_responder_ext_body`] |
/// | `query_body` | [`crate::query_value_ext::encode_query_value_ext_body`] |
/// | `wire_expr` | [`crate::declare_ext_keyexpr::build_ext_keyexpr`] |
/// | `timestamp` | the generated `Timestamp` codec, via [`walk_timestamp`] |
/// | `qos` (Join) | `crate::multicast_join::qos_sns` |
/// | `shm` (Init) | `crate::extshm::encode_shm_init_syn_body` / `..._ack_body` |
///
/// | `auth` (Init / Open) | `crate::auth_dispatch::AuthDispatch::mux`, via [`walk_auth_body`] |
/// | `usrpwd` (Auth) | `wz-auth`'s usrpwd `encode_open_syn` |
/// | `pubkey` (Auth) | `wz-auth`'s `pubkey` method `encode_init_syn` / `..._ack` / `..._open_syn` |
/// | `multi_link` (Init) | the same, `.transmute()`d onto `0x4` by `crate::extmultilink` |
/// | `multi_link_syn` (Open) | the `Open` half of that transmute |
///
/// The ZBuf rows that stay `value` are not an oversight, and since R311y896
/// their reasons are NOT written here. They live one per row in
/// `dissect::tests`'s `OPAQUE_ZBUF_BODIES`, which a sweep holds against
/// [`zbuf_body_walker`] in both directions — because this paragraph is exactly
/// what went stale, three rows out of three, and a reason nothing reads is a
/// reason nothing can contradict.
///
/// ⚠ R311y894 — that last reason used to cover THREE rows, and for two of them
/// it was false. `Join`'s ZBuf `qos` has been written by
/// `crate::multicast_join::qos_sns` since R311y227 and read back by
/// `decode_join_qos`; the establishment `shm` has been written by
/// `crate::extshm` for as long as `session-extshm` has existed. Both met the
/// rule and were excluded anyway, so the most ordinary multicast question a
/// capture is opened to answer — which per-priority SN is each peer announcing
/// — came back as hex. A false reason does not merely fail to close a gap; it
/// points at the wrong side of it, and this one pointed at upstream while the
/// producers sat two modules away.
///
/// ⚠⚠ R311y896 — and the THIRD row was false as well, so the reason was wrong
/// about every row it was written for. `auth` was called "the negotiated
/// method's challenge bytes", which is what a method's sub-ext holds and NOT
/// what the extension carries: the `0x3` body is an ext CHAIN keyed by method
/// id, written here by `crate::auth_dispatch::AuthDispatch::mux` and read back
/// by its `demux`, and read upstream as a `Vec<ZExtUnknown>`. That is the one
/// structure this module already had a walker for, so the row was excluded for
/// being opaque while being the least opaque of them. The lesson the two
/// rounds share: a reason of the form "X is opaque" describes the body one
/// level DOWN from the one it was filed against, and nothing checks which
/// level a sentence is about.
///
/// ⚠⚠⚠ R311y897 — and the level below THAT one was the same story. The four
/// remaining rows excused as "the METHOD's own format, not the protocol's"
/// (`usrpwd`, `pubkey`, and the two `multi_link` halves that carry pubkey's
/// bytes under another id) were each a sequence of [`crate::vle::write_zbuf`]
/// records with a producer and a consumer in this tree. The sentence was true
/// of what is INSIDE those records — an HMAC tag, an RSA modulus — and was
/// filed against the framing around them, which is the identical mistake one
/// level further down. The sweep below now covers these rows too, so the
/// remaining opaque set is `Join`'s producer-less `shm` and the three
/// `attachment` rows, whose bytes really are structureless by contract.
///
/// # Declining, rather than failing
///
/// A body that does not walk cleanly comes back as `None` and the caller keeps
/// the raw `value`. Two shapes decline, and the second is the one a length
/// check alone misses: a body too short for what it announces, and a body that
/// parses whole and leaves bytes over. Both mean "not the structure this build
/// thought", and neither may kill the envelope around it — the rule
/// [`walk_oam`]'s linkstate body established (R311y597).
fn walk_ext_zbuf_body(
    carrier_kind: crate::ext_name::ExtCarrier,
    header: u8,
    body: &[u8],
    base: usize,
) -> Option<Field> {
    let name = crate::ext_name::ext_name(carrier_kind, header)?;
    let (group_name, walk) = zbuf_body_walker(carrier_kind, name)?;
    let end = base.saturating_add(body.len());
    let mut c = SpanCursor::with_base(body, base);
    let fields = walk(&mut c).ok()?;
    if c.remaining() != 0 {
        return None;
    }
    Some(group(group_name, base, end, fields))
}

/// One ZBuf body walker: the cursor in, its fields out. Every walker below
/// shares it, which is what lets [`zbuf_body_walker`] be a lookup.
type ZbufBodyWalker = fn(&mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError>;

/// One Z64 body walker: the decoded value and the span it aliases in, its
/// sub-fields out. `None` is DECLINE — a value upstream itself rejects
/// (R311y898) — and takes no cursor because a Z64 body is already read: the
/// walker reads BITS of a number, not bytes off the wire, which is why nothing
/// here can consume more than the ext entry did.
type Z64BodyWalker = fn(u64, Span) -> Option<Vec<Field>>;

/// One dispatch hit — the group name the body is filed under, and the walker.
///
/// A FUNCTION rather than a bare tuple, and that is not style. The field-name
/// census (`scripts/lib/dissect_name_census.py`) reads this crate's field
/// vocabulary out of `name("literal"` call shapes; written as tuples, the eight
/// group names below would vanish from the gate that exists to decide them —
/// measured, when this dispatch was first split out of the walk.
const fn walked(name: &'static str, walk: ZbufBodyWalker) -> (&'static str, ZbufBodyWalker) {
    (name, walk)
}

/// The two carriers that run an establishment handshake, and therefore the two
/// that declare the `0x3` auth extension (`init.rs:156` / `open.rs:121`).
///
/// Named rather than spelled inline so the arm it guards fits one line, which
/// is what the census's arm-provenance rule can see.
const fn is_establishment(carrier: crate::ext_name::ExtCarrier) -> bool {
    matches!(
        carrier,
        crate::ext_name::ExtCarrier::Init | crate::ext_name::ExtCarrier::Open
    )
}

/// The walker this build has for one ZBuf row, and the group name it files the
/// result under — or `None` when the row is deliberately left an opaque
/// `value`.
///
/// # Why the dispatch is a VALUE and not a `match` inside the walk
///
/// R311y896, open-debt item 389. Which rows stay opaque, and why, used to be a
/// prose paragraph beside the `match` — and the paragraph was wrong about
/// every row it named. R311y894 found two of the three false and this round
/// found the third; each had stood for hundreds of rounds, because a sentence
/// beside an arm is not read by anything.
///
/// Split out, the dispatch is something a test can ASK, without having to hand
/// it a body the layout would accept: `dissect::tests`'s
/// `every_zbuf_row_is_either_walked_or_declared_opaque` sweeps every ZBuf row
/// `crate::ext_name` declares and requires each to be walked here XOR listed in
/// that test's `OPAQUE_ZBUF_BODIES` with a reason. So an upstream row nobody
/// decided about reds, and — the shape this class actually fails in — a row
/// that GAINS a walker while the "it is opaque because…" entry still stands
/// reds too, on the round the walker lands rather than three hundred later.
///
/// # The two spellings that are load-bearing
///
/// Every arm names its group with a LITERAL so the field-name census
/// (`scripts/lib/dissect_name_census.py`) can see it. Resolving the group name
/// from `ext_name`'s return value would be shorter and would make eight names
/// invisible to the gate that exists to decide them.
///
/// R311y893 (open-debt item 376) — the MATCHED name is `crate::ext_name`'s own
/// constant, not a second spelling of it. The two sides are a contract between
/// modules and the compiler could not see it: renaming a row left the arm
/// unmatched and the body quietly back to `value`. The group name beside it
/// stays a literal, because that half belongs to the field vocabulary rather
/// than to the table.
fn zbuf_body_walker(
    carrier_kind: crate::ext_name::ExtCarrier,
    name: &str,
) -> Option<(&'static str, ZbufBodyWalker)> {
    let hit: (&'static str, ZbufBodyWalker) = match name {
        crate::ext_name::SOURCE_INFO => walked("source_info", walk_source_info_body),
        crate::ext_name::RESPONDER_ID => walked("responder_id", walk_responder_id_body),
        crate::ext_name::QUERY_BODY => walked("query_body", walk_query_value_body),
        crate::ext_name::WIRE_EXPR => walked("wire_expr", walk_ext_wireexpr_body),
        crate::ext_name::TIMESTAMP => walked("timestamp", walk_timestamp),
        // R311y894 — the ONE arm that needs the carrier as well as the name.
        // `qos` names ten rows of `ext_name`'s table and nine of them are a
        // UNIT marker or a Z64 word, which never reach this function; the
        // guard is therefore redundant TODAY and load-bearing the day an
        // eleventh row arrives, which is the same reason the eid rather than
        // the bare id is the table's key.
        crate::ext_name::JOIN_QOS if carrier_kind == crate::ext_name::ExtCarrier::Join => {
            walked("qos", walk_join_qos_body)
        }
        // R311y894 — and here the guard is load-bearing TODAY: `Join` declares
        // its own `shm` at the same id with the same encoding, and that one is
        // still a row nothing in this tree writes.
        crate::ext_name::SHM_INIT if carrier_kind == crate::ext_name::ExtCarrier::Init => {
            walked("shm", walk_shm_init_body)
        }
        // R311y896 — the one body that is itself a CHAIN, so the walk is this
        // module's own chain walker one level down rather than a field layout.
        // The guard admits BOTH establishment carriers because both declare the
        // extension, and it is what keeps a `Put`'s `attachment` — USER bytes
        // at the same id `0x3` — out: those bytes can parse as a chain, so no
        // remainder check downstream would catch the misreading.
        crate::ext_name::AUTH if is_establishment(carrier_kind) => walked("auth", walk_auth_body),
        // R311y897 — the METHOD bodies one level inside that chain. The four
        // guards below are REDUNDANT today and are written anyway, on the
        // `qos` arm's rule: `crate::ext_name` already separates these rows by
        // carrier before the dispatch is asked (`0x2 | ZBuf` resolves to
        // `shm` on an `Init` and to `usrpwd` only on `Auth`), so removing all
        // four reds nothing — MEASURED, not assumed. What the guard buys is
        // the day a carrier declares a row that spells the same name, which is
        // exactly how `shm` came to need one.
        crate::ext_name::AUTH_USRPWD if carrier_kind == crate::ext_name::ExtCarrier::Auth => {
            walked("usrpwd", walk_auth_usrpwd_body)
        }
        crate::ext_name::AUTH_PUBKEY if carrier_kind == crate::ext_name::ExtCarrier::Auth => {
            walked("pubkey", walk_pubkey_challenge_body)
        }
        // R311y897 — the SAME bytes under zenoh's `.transmute()`d id `0x4`,
        // which is why they share the walker rather than copying it.
        crate::ext_name::MULTI_LINK if carrier_kind == crate::ext_name::ExtCarrier::Init => {
            walked("multi_link", walk_pubkey_challenge_body)
        }
        crate::ext_name::MULTI_LINK_SYN if carrier_kind == crate::ext_name::ExtCarrier::Open => {
            walked("multi_link_syn", walk_pubkey_challenge_body)
        }
        _ => return None,
    };
    Some(hit)
}

/// The Z64 extension bodies this build can READ, decoded into their sub-fields
/// beside the packed `value`.
///
/// # The gap this closes
///
/// R311y898. Every walker above reads a ZBuf body, and after four rounds of
/// them the ZBuf axis is decided row by row — walked, or listed in
/// `OPAQUE_ZBUF_BODIES` with a reason. The `ExtZint` arm of
/// [`walk_ext_entry`] never had a walker at ALL, so it was not one undecided
/// row but a whole ENCODING nobody had asked the question of, and the rows
/// behind it are not scalars:
///
/// * `qos` — the QoS byte, which every network message and three transport
///   messages carry. Priority, congestion control and the express flag are
///   packed into six bits, and the surface rendered `value: 28`. "What
///   priority was this published at" is the most ordinary question a capture
///   is opened with, and it was one number away from being answerable.
/// * `target` (`Request`) — which queryables a query is FOR. Three named
///   values, rendered as `value: 2`.
/// * `queryable_info` (`DeclareQueryable`) — the completeness flag and hop
///   distance a BestMatching route is chosen by, packed one and sixteen bits
///   into the same number.
///
/// The rest of the Z64 rows genuinely ARE the number they carry;
/// `dissect::tests`'s `SCALAR_Z64_BODIES` says so one row at a time and
/// [`every_z64_row_is_either_walked_or_declared_scalar`] holds that set
/// against [`z64_body_walker`] both ways round, exactly as the ZBuf sweep
/// does. The prose-paragraph form of that list is what went stale three rows
/// out of three on the other axis (R311y894 / y896 / y897), so this axis is
/// born with the set rather than the paragraph.
///
/// # Where each layout's first implementation is
///
/// | body | this tree's SSOT | upstream |
/// |---|---|---|
/// | `qos` priority / express | [`crate::sample::QosLevel`] | `network/mod.rs` `QoSType` |
/// | `qos` congestion | ⚠ PARTIAL — see below | the same |
/// | `qos` on Frame / Fragment / TransportOam | priority ONLY | `transport/mod.rs:270` `QoSType<ID>` |
/// | `target` | ⚠ PARTIAL — [`crate::query_mode::QueryTarget`] | `zenoh-codec` `network/request.rs:59-67` |
/// | `queryable_info` | [`crate::queryable_info`] | `zenoh-codec` `network/declare.rs:562-578` |
///
/// ⚠ ONE of these (two until R2946) reads a value this tree's own typed enum CANNOT NAME, and
/// the walker follows the WIRE rather than the enum — an observer that
/// re-rendered a peer's bytes through a narrower vocabulary would report a
/// message nobody sent:
///
/// * (closed, R2946 / open-debt item 403) congestion has THREE states
///   upstream — `Drop`, `Block`, and `BlockFirst` at bit 5
///   (`QoSType::{D_FLAG, E_FLAG, F_FLAG}`, `get_congestion_control`'s
///   `(false, true)` arm). [`crate::qos::CongestionControl`] used to have two,
///   so a `BlockFirst` byte decoded here as `BlockFirst` and through
///   `QosLevel::congestion()` as `Drop`; it has three now, and the walker
///   delegates to it. `a_qos_byte_that_blocks_only_the_first_is_read_as_neither_drop_nor_block`
///   pins that the two readers AGREE.
/// * `target` has three values upstream and `QueryTarget` carries the two
///   that a wz `get` can ASK for; `BestMatching` (0) is upstream's DEFAULT
///   and omitted from the wire when unset, so a capture from any other
///   implementation can still carry it explicitly.
///
/// # Bits nobody reads are NAMED, not dropped
///
/// A reading covers a MASK of the value, never all 64 bits, and upstream
/// silently discards the remainder — `From<ZExtZ64> for QoSType` is
/// `ext.value as u8`, and `queryable_info` reads bit 0 plus bits 8..24. A
/// walker that showed six clean sub-fields for a value with bit 40 set would
/// be the [`walk_oam`] failure in miniature: every field correct and the
/// message misreported. So the leftover appears as `undefined_bits` whenever
/// it is non-zero, and a reader can see there was something the reading did
/// not account for.
fn walk_ext_z64_body(
    carrier_kind: crate::ext_name::ExtCarrier,
    header: u8,
    value: u64,
    span: Span,
) -> Option<Vec<Field>> {
    let name = crate::ext_name::ext_name(carrier_kind, header)?;
    let (_, walker) = z64_body_walker(carrier_kind, name)?;
    walker(value, span)
}

/// The reading of a Z64 extension its carrier OMITTED, where the protocol
/// fixes what the omission means: the group a wire entry's reading would be
/// filed under, holding what [`z64_body_walker`] reads out of
/// `default_value`, then `from_default` set, all at a span of no width at
/// `at`.
///
/// An absent extension is not an unknown to a receiver. Upstream starts a
/// `DeclareQueryable` from the default and replaces it only when the entry is
/// there (`commons/zenoh-codec/src/network/declare.rs` @
/// `let mut ext_info = queryable::ext::QueryableInfoType::DEFAULT;`), and
/// routes on that value. A tree that showed nothing left a reader to know the
/// default; one that showed it as a wire reading would claim bytes nobody
/// sent. So the walker is the one a wire entry gets, the value is the one a
/// receiver acts on, and `from_default` says where it came from. Every field
/// a reading emits aliases its carrier, so a span of no width leaves the
/// tiling the wire's.
///
/// `None` where the carrier names no Z64 reading for `header`.
fn defaulted_z64(
    carrier_kind: crate::ext_name::ExtCarrier,
    header: u8,
    default_value: u64,
    at: usize,
) -> Option<Field> {
    let name = crate::ext_name::ext_name(carrier_kind, header)?;
    let (group_name, walker) = z64_body_walker(carrier_kind, name)?;
    let span = Span { start: at, end: at };
    let mut fields = walker(default_value, span)?;
    fields.push(flag("from_default", span, true));
    Some(group(group_name, at, at, fields))
}

/// WHICH walker a `(carrier, name)` Z64 row selects, or `None` when this build
/// reads the value as the scalar it is.
///
/// The Z64 twin of [`zbuf_body_walker`], and public to this module for the
/// same reason: the sweep asks the DISPATCH, not the walk. A walker that
/// declines a body (`target` at value 7) is indistinguishable from an absent
/// one once the answer is `None`, so a sweep driven through
/// [`walk_ext_z64_body`] would need a valid value per row and would pass every
/// row whose layout the author guessed wrong.
///
/// The group name is returned so the sweep can pin the SET of walkers the
/// dispatch is reachable at (R311y897's anti-vacuity shape) rather than a
/// count that weakens every time a row gains a reading.
fn z64_body_walker(
    carrier: crate::ext_name::ExtCarrier,
    name: &str,
) -> Option<(&'static str, Z64BodyWalker)> {
    use crate::ext_name::ExtCarrier as C;
    let hit: (&'static str, Z64BodyWalker) = match (carrier, name) {
        // `qos` is Z64 on every carrier that declares it EXCEPT `Init` and
        // `Open`, where it is a UNIT presence marker, and `Join`, where it is
        // the ZBuf per-priority table `walk_join_qos_body` reads. Same name,
        // three encodings, which is why the dispatch is keyed on both.
        // R311y911 (open-debt item 412) — the TRANSPORT carriers read a
        // NARROWER qos than the network ones, and it is not a matter of what a
        // receiver happens to consult: upstream gives them a DIFFERENT TYPE.
        // `transport::ext::QoSType<ID>` (`transport/mod.rs:270-286`) has one
        // constructor argument, one accessor `priority()`, and
        // `P_MASK = 0b0000_0111`. There is no `congestion_control()` and no
        // `is_express()` on it at all — those belong to
        // `network::ext::QoSType`, which has all three plus the D/E/F flags.
        //
        // So a `Frame/qos` reported as `[priority, congestion, express]` was
        // naming two fields upstream does not define for that carrier, from
        // bits its sender never sets (`pipeline.rs:350` is
        // `QoSType::new(priority)`, one argument) and its receiver never reads
        // (`unicast/universal/rx.rs:85`, `:135` and `multicast/rx.rs:151`,
        // `:192` — three receivers, `priority()` in every one).
        (C::Frame | C::Fragment | C::TransportOam, "qos") => ("qos", read_transport_qos_z64),
        (
            C::Push
            | C::Request
            | C::Response
            | C::ResponseFinal
            | C::Declare
            | C::Interest
            | C::NetworkOam,
            "qos",
        ) => ("qos", read_qos_z64),
        (C::Request, "target") => ("target", read_target_z64),
        (C::DeclareQueryable, "queryable_info") => ("queryable_info", read_queryable_info_z64),
        // The NARROWED rows (R311y899, item 408): read whole by nobody, so
        // the reading is what a receiver acts on plus what it threw away. Each
        // is silent on a value that fits, which is why the dispatch and not
        // the walk is what a sweep must ask.
        (C::Push | C::Interest | C::Declare | C::Request, "node_id") => {
            ("node_id", read_node_id_z64)
        }
        (C::Init | C::Join, "patch") => ("patch", read_patch_z64),
        (C::Request, "budget") => ("budget", read_budget_z64),
        _ => return None,
    };
    Some(hit)
}

/// The QoS byte: priority in the low three bits, congestion across bits 3 and
/// 5, express at bit 4.
///
/// Never declines. Upstream's `From<ZExtZ64> for QoSType` is `ext.value as u8`
/// — it accepts any value and truncates — so a reading that refused would hide
/// the QoS of a message the peer beside it accepted. The bits above the six
/// defined ones come back as `undefined_bits` instead.
fn read_qos_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    /// Priority, `nodrop`, express, `blockfirst` — the six bits a reading here
    /// accounts for (`QoSType::{P_MASK, D_FLAG, E_FLAG, F_FLAG}`).
    const READ_MASK: u64 = 0x3F;
    const D_FLAG: u64 = 0x08;
    const E_FLAG: u64 = 0x10;
    const F_FLAG: u64 = 0x20;

    let priority = crate::qos::Priority::from_wire((value & 0x07) as u8);
    // Upstream's `get_congestion_control` in its own order: `D` set means
    // `Block` whatever `F` says, `F` alone means `BlockFirst`, neither means
    // `Drop`. R2946 (open-debt item 403) — the product's type names all three
    // now, so the walker delegates to its decoder rather than keeping a second
    // table that could drift from it.
    let congestion =
        crate::qos::CongestionControl::from_flags(value & D_FLAG != 0, value & F_FLAG != 0).name();
    let mut out = alloc::vec![
        label("priority", span, priority.name()),
        label("congestion", span, congestion),
        flag("express", span, value & E_FLAG != 0),
    ];
    if value & !READ_MASK != 0 {
        out.push(bits("undefined_bits", span, value & !READ_MASK));
    }
    Some(out)
}

/// R311y911 (open-debt item 412) — the TRANSPORT `qos` byte: priority in the
/// low three bits, and NOTHING ELSE DEFINED.
///
/// # Why this is a second walker and not a flag on the first
///
/// `Frame`, `Fragment` and `TransportOam` carry
/// `transport::ext::QoSType<ID>`, which is a different type from the network
/// messages' `network::ext::QoSType` and a strictly narrower one: one
/// constructor argument, one accessor, `P_MASK = 0b0000_0111`
/// (`zenoh-protocol/src/transport/mod.rs:270-286`). The congestion and express
/// bits are not bits this receiver ignores — they are bits that carrier's type
/// does not have.
///
/// [`read_qos_z64`] reported all three for every carrier, so a capture of an
/// ordinary Frame printed `congestion=Drop, express=false`: two fields upstream
/// does not define here, with values that came from a sender which never chose
/// them (`pipeline.rs:350` constructs `QoSType::new(priority)`) and a receiver
/// which never reads them. A default rendered as a reading is the failure this
/// module exists to avoid, and it is the same one item 408 closed one carrier
/// over.
///
/// # Why it was invisible in this tree
///
/// wz's own frame encoder writes the same zero, so every self-witness agreed.
/// The round that first fed this walker FOREIGN bytes found it on the first
/// run — which is the argument for foreign witnesses stated as a measurement
/// rather than as a preference.
///
/// # No `read_as`, deliberately
///
/// The narrowed rows of item 408 emit `read_as` because their reading is a
/// NUMBER a receiver acts on. Here the reading is a NAME — `priority` is a
/// label — so a `read_as` beside it would be the same three bits a second time.
/// What the narrowing discards is named the way every other row names it.
fn read_transport_qos_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    /// `transport::ext::QoSType::P_MASK` — the three bits, and the whole of
    /// what this carrier's type defines.
    const READ_MASK: u64 = 0x07;

    let priority = crate::qos::Priority::from_wire((value & READ_MASK) as u8);
    let mut out = alloc::vec![label("priority", span, priority.name())];
    if value & !READ_MASK != 0 {
        out.push(bits("undefined_bits", span, value & !READ_MASK));
    }
    Some(out)
}

/// A `Request`'s `target`: which matching queryables the query is for.
///
/// DECLINES an unknown value, and that is upstream's own behaviour rather than
/// a choice made here — `zenoh-codec`'s `network/request.rs:59-67` returns
/// `DidntRead` for anything but `0`, `1`, `2`, so the whole message is
/// rejected. A reading that invented a fourth target would describe a query
/// no peer would run.
fn read_target_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    let named = TARGET_WORDS.get(usize::try_from(value).ok()?)?;
    Some(alloc::vec![label("target", span, named)])
}

/// The `target` label's words, indexed by the wire value, written once: the
/// walker reads them and [`crate::dissect_schema`] declares them.
pub(crate) const TARGET_WORDS: [&str; 3] = ["BestMatching", "All", "AllComplete"];

/// A `DeclareQueryable`'s `queryable_info`: the complete flag at bit 0 and the
/// hop distance at bits 8..24, which is exactly what
/// [`crate::queryable_info`]'s `COMPLETE_FLAG` / `DISTANCE_SHIFT` pack and
/// upstream's `network/declare.rs:575-576` unpacks.
///
/// Never declines: upstream masks the flag out of the low byte and shifts the
/// distance out with `as u16`, accepting every value. The seven other bits of
/// the low byte and everything above bit 23 are what upstream drops, so they
/// come back named.
fn read_queryable_info_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    /// Bit 0 plus bits 8..24 — the flag and the `u16` distance.
    const READ_MASK: u64 = 0x00FF_FF01;

    let mut out = alloc::vec![
        flag("complete", span, value & 0x01 != 0),
        bits("distance", span, (value >> 8) & 0xFFFF),
    ];
    if value & !READ_MASK != 0 {
        out.push(bits("undefined_bits", span, value & !READ_MASK));
    }
    Some(out)
}

/// The reading a Z64 row gets when its RECEIVER is narrower than the wire.
///
/// # The gap this closes
///
/// R311y899, open-debt item 408. [`SCALAR_Z64_BODIES`] declared eleven rows
/// with one sentence between them — "the number is the whole of it" — and for
/// seven of them upstream says otherwise in a single line each. None of the
/// three conversions REJECTS a wider value; each silently keeps a prefix of
/// it:
///
/// | row | upstream | keeps |
/// |---|---|---|
/// | `node_id` (Push / Interest / Declare / Request) | `NodeIdType::from`, `network/mod.rs:594-600` | low 16 |
/// | `patch` (Init / Join) | `PatchType::from`, `transport/mod.rs:344-348` | low 8 |
/// | `budget` (Request) | `zenoh-codec` `network/request.rs:216-219` | low 32, AND zero means ABSENT |
///
/// So a capture carrying `node_id: 70000` was REPORTED as 70000 while every
/// participant in it routed on 4464 — a number the report showed and nobody on
/// the wire ever acted on. That is the [`walk_oam`] failure again, one
/// encoding over: not a field left unread, but a field read and misreported,
/// which is the worse of the two because it looks like an answer.
///
/// The walked rows already had the counterpart — `undefined_bits`, "bits no
/// reading covers" — and the scalar rows had nothing, because a table saying
/// the value IS the answer has no room for a remainder.
///
/// # What it emits, and why only sometimes
///
/// * `read_as` — the value a conforming receiver acts on.
/// * `undefined_bits` — what the narrowing discarded, the same name the
///   walked rows use for the same fact.
/// * `absent_to_receiver` — the third outcome, and `budget` is the row that
///   has it: `BudgetType` is a `NonZeroU32`, so a low word of zero collapses
///   the whole extension to `None` and the query runs with NO reply budget.
///   It cannot be derived from `undefined_bits`, because a literal `0` on the
///   wire discards nothing and still means it.
///
/// Nothing at all is emitted when the receiver acts on the value AS WRITTEN,
/// which is the ordinary case and would otherwise restate every `node_id` in
/// a capture. The presence of these fields is therefore a FINDING, and the
/// tests carry the control leg that says so.
///
/// # Why the row is still listed as READ
///
/// [`readable_ext_bodies_line`] is driven by [`z64_body_walker`], so these
/// rows join `EXT BODIES READ` even though most values leave them silent.
/// That is the same rule `target` already lives under — a walker that
/// declines a body is a reading that had nothing to say, not an absent one —
/// and the alternative is a self-report that answers "do you open this?" with
/// "sometimes".
fn narrowed_z64(value: u64, width: u32, zero_is_absent: bool, span: Span) -> Option<Vec<Field>> {
    let mask = if width >= 64 {
        u64::MAX
    } else {
        // At least one, since `width` is below 64.
        (1u64 << width).saturating_sub(1)
    };
    let read_as = value & mask;
    let discarded = value & !mask;
    let absent = zero_is_absent && read_as == 0;
    if discarded == 0 && !absent {
        return None;
    }
    let mut out = Vec::new();
    if discarded != 0 {
        out.push(bits("read_as", span, read_as));
        out.push(bits("undefined_bits", span, discarded));
    }
    if absent {
        out.push(flag("absent_to_receiver", span, true));
    }
    Some(out)
}

/// The routing-context node id — `ext.value as u16` on both sides of this
/// wire. This tree's [`crate::ext_nodeid::read_source`] performs the identical
/// narrowing, so a wider value is one no participant acts on.
fn read_node_id_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    narrowed_z64(value, crate::ext_nodeid::NODE_ID_BITS, false, span)
}

/// The protocol patch LEVEL — a `u8` newtype upstream, and the one row where
/// the two implementations narrow DIFFERENTLY: stock zenoh truncates
/// (`Self(ext.value as u8)`), while [`crate::extpatch::peer_patch`]
/// deliberately SATURATES so a peer announcing something newer than `u8::MAX`
/// does not wrap to `NO_PATCH`. This reading follows the reference reader, and
/// `a_patch_level_wider_than_a_byte_is_read_as_upstream_reads_it` pins the
/// disagreement so it reds on the round either side moves.
fn read_patch_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    narrowed_z64(value, crate::extpatch::PATCH_BITS, false, span)
}

/// The reply budget — narrowed to a `u32` AND collapsed to "no budget" when
/// that word is zero, because `BudgetType` is a `NonZeroU32`. Both halves
/// matter: a wire value of `1 << 32` reads as four billion replies and buys
/// the sender none at all.
fn read_budget_z64(value: u64, span: Span) -> Option<Vec<Field>> {
    narrowed_z64(value, crate::request_build::BUDGET_BITS, true, span)
}

/// Every extension BODY this build READS at `enc`, as `<Carrier>/<name>` rows
/// in sorted order — the answer to "what does this dissector actually open".
///
/// # The gap this closes
///
/// R311y898, open-debt item 398. R311y895 made the reader able to ask which
/// pcap LINK TYPES this build decodes, for a measured reason: an unread capture
/// reports `messages decoded: 0`, and so does a capture with no zenoh traffic
/// in it, so a reader who cannot ask has no way to tell "I opened the wrong
/// file" from "there was nothing there". The extension layer has the identical
/// shape one level in — a body nobody walks renders as `value: <hex>` or
/// `value: <n>`, which reads as "there was nothing structured here" — and it
/// had no such question, because both dispatch tables are private to this
/// module.
///
/// # Driven BY the dispatch, never beside it
///
/// The rows come from `crate::ext_name` and the decision from
/// `zbuf_body_walker` / `z64_body_walker`, so this cannot drift from what
/// the walker does: a body that gains a reading appears here on the same
/// commit, and one that loses it disappears. A hand-kept list would be the
/// third copy of a fact this module has already had go stale twice
/// (`OPAQUE_ZBUF_BODIES`' prose ancestor, and `wz-analyze`'s "SIX link types"
/// comment R311y895 replaced).
///
/// Unknown encodings render EMPTY rather than panicking: `EXT_ENC_UNIT` has no
/// body to read, and a caller asking about it should be told "nothing", which
/// is true.
pub fn readable_ext_bodies_line(enc: u8) -> String {
    use core::fmt::Write as _;
    let mut rows: Vec<String> = Vec::new();
    for carrier in crate::ext_name::ALL_CARRIERS {
        for (_, _, row_enc, name) in crate::ext_name::rows(*carrier) {
            if *row_enc != enc {
                continue;
            }
            let reads = match enc {
                crate::ext_header::EXT_ENC_ZBUF => zbuf_body_walker(*carrier, name).is_some(),
                crate::ext_header::EXT_ENC_Z64 => z64_body_walker(*carrier, name).is_some(),
                _ => false,
            };
            if !reads {
                continue;
            }
            let mut row = String::new();
            let _ = write!(row, "{carrier:?}/{name}");
            if !rows.contains(&row) {
                rows.push(row);
            }
        }
    }
    rows.sort_unstable();
    rows.join(", ")
}

/// The `0x3` auth extension's body — the inner chain of per-method sub-exts,
/// walked with this module's own chain walker one level down.
///
/// # Why this body is a chain and not a value
///
/// zenoh's auth extension is a MULTIPLEXER: every configured method
/// contributes a `ZExtUnknown` keyed by its `auth::id`, the set is encoded as
/// an ext chain, and the receiver demultiplexes by that id
/// (`establishment/ext/auth/mod.rs`, the `ztake!` macro). This tree writes the
/// same shape — `crate::auth_dispatch::AuthDispatch::mux` runs
/// `AuthSubExt::into_ext_entry` over its methods, `crate::ext_chain::encode_ext_chain`s
/// them, and wraps the result with `crate::extauth::encode_auth_ext` — and
/// reads it back through `..::demux`, which walks the same bytes where they
/// lie. So the layout has a producer AND a consumer in this tree, which is
/// the rule [`walk_ext_zbuf_body`] admits a walker under.
///
/// # The chain is read as the wire says
///
/// The protocol bounds the chain by nothing, so it is read until an entry's `Z`
/// flag is clear, as every chain here is ([`walk_ext_chain_z`]), and as the
/// participant's demultiplex walks it.
///
/// # The sub-ext bodies, and the sentence that used to stop here
///
/// This doc said a sub-ext's own ZBuf body "stays opaque … the METHOD's
/// private format rather than the protocol's — the boundary this module
/// already draws at `attachment`". R311y897 measured it and it was false, in
/// the shape R311y894 and R311y896 already found twice: the sentence described
/// a layer BELOW the one it was excusing. `attachment` is user bytes with no
/// declared structure anywhere; a usrpwd OpenSyn is
/// [`crate::vle::write_zbuf`] twice and a pubkey body is that same primitive
/// one to three times, both with a producer AND a consumer in this tree — the
/// rule [`walk_ext_zbuf_body`] admits a walker under. The private part of the
/// method is what is INSIDE the ZBufs (an HMAC tag, an RSA modulus), and no
/// walker here claims to read that.
///
/// So the chain layer answers WHICH methods were offered and at which stage,
/// and [`walk_auth_usrpwd_body`] / [`walk_pubkey_challenge_body`] answer what
/// each one put on the wire.
fn walk_auth_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Auth)
}

/// One zenoh `ZBuf` — a VLE length then that many bytes — as its two fields.
///
/// The length is emitted rather than swallowed because the walk must TILE the
/// body: a field per byte range, with none left unaccounted for.
fn read_zbuf_field(
    c: &mut SpanCursor<'_>,
    len_name: &'static str,
    name: &'static str,
    out: &mut Vec<Field>,
) -> Result<(), CodecError> {
    let (n, len) = c.vle_u64(len_name)?;
    out.push(len);
    let n = usize::try_from(n).map_err(|_| CodecError::NeedMoreBytes)?;
    out.push(c.bytes(name, n)?);
    Ok(())
}

/// How many whole zenoh `ZBufs` `body` is, or `None` when it is not a whole
/// number of them.
///
/// Counted with [`crate::vle::read_zbuf`] — the producer's own read twin —
/// rather than with a length scan written here, so this cannot disagree with
/// the codec about where one record ends and the next begins.
fn zbuf_record_count(body: &[u8]) -> Option<usize> {
    let mut cursor = SceCursor::new(body);
    let mut count = 0usize;
    while cursor.remaining() != 0 {
        crate::vle::read_zbuf(&mut cursor)?;
        count = count.saturating_add(1);
    }
    Some(count)
}

/// The usrpwd method's OpenSyn body — `{user, hmac}`, two zenoh `ZBufs`.
///
/// Written by the usrpwd method's `encode_open_syn` and read back by its
/// `decode_open_syn` (the `wz-auth` crate, built on this one), both over the
/// [`crate::vle::write_zbuf`] / [`crate::vle::read_zbuf`] SSOT. The test that
/// holds this walker to that producer is `wz-auth`'s, since this crate cannot
/// name the method (`scripts/lib/layer_direction_gate.py`).
///
/// # Why this is the protocol's shape and not the method's secret
///
/// The METHOD's private part is what is inside the second ZBuf: an
/// HMAC-SHA3-256 tag over the InitAck nonce, which nothing here interprets.
/// The FRAMING around it is zenoh `Zenoh080`'s two-ZBuf encoding, identical to
/// the one `attachment` deliberately does not get — and the difference is that
/// this one is declared, produced and consumed in this tree, while an
/// attachment's bytes have no declared structure at all.
///
/// # What a capture could not show before
///
/// WHICH user a peer authenticated as. The chain layer already named the
/// method and the stage; the credential's owner was thirty-odd bytes of hex,
/// so a capture of a rejected handshake could not distinguish a wrong password
/// from a wrong username.
fn walk_auth_usrpwd_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::with_capacity(4);
    read_zbuf_field(c, "user_len", "user", &mut out)?;
    read_zbuf_field(c, "hmac_len", "hmac", &mut out)?;
    Ok(out)
}

/// The mutual RSA challenge-response body — one, two or three zenoh `ZBufs`,
/// and the COUNT is which stage of the handshake this is.
///
/// Three carriers share it, because zenoh gives them the same bytes:
/// the `pubkey` method's sub-ext inside the `0x3` auth chain, and `Init`'s /
/// `Open`'s `0x4` multilink ext, which zenoh produces by `.transmute()`-ing
/// the pubkey FSM's payload onto a different id with no re-framing
/// (`crate::extmultilink`). One walker rather than three is therefore the
/// honest encoding of one fact.
///
/// # The layouts, and why the count separates them exactly
///
/// `wz-auth`'s `pubkey` method writes a public key as
/// [`crate::vle::write_zbuf`] of `n.to_bytes_le()` then of `e.to_bytes_le()`
/// (zenoh's `ZPublicKey` `WCodec`), and a ciphertext as one more:
///
/// * InitSyn — `{n, e}`, two records: the initiator's own key.
/// * InitAck — `{n, e, challenge}`, three: the acceptor's key plus the nonce
///   it encrypted under the initiator's.
/// * OpenSyn — `{challenge}`, one: that nonce re-encrypted the other way.
///
/// Nothing in the body says which; the message's own direction does, and that
/// is not in this function's reach. It does not need to be. A ZBuf's length
/// prefix fixes where it ends, so reading records until the body is exhausted
/// yields a count that is exact — the same argument
/// [`walk_shm_init_body`] makes from the other end, with a count in place of a
/// length.
///
/// # Declining rather than guessing
///
/// A body that is not a whole number of records, or is more than three, gets
/// no reading at all: [`walk_ext_zbuf_body`] hands the reader the raw bytes,
/// which is the honest answer to "not the structure this build thought".
fn walk_pubkey_challenge_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::with_capacity(6);
    match zbuf_record_count(c.peek_rest()?).ok_or(CodecError::NeedMoreBytes)? {
        1 => read_zbuf_field(c, "challenge_len", "challenge", &mut out)?,
        2 => {
            read_zbuf_field(c, "pubkey_n_len", "pubkey_n", &mut out)?;
            read_zbuf_field(c, "pubkey_e_len", "pubkey_e", &mut out)?;
        }
        3 => {
            read_zbuf_field(c, "pubkey_n_len", "pubkey_n", &mut out)?;
            read_zbuf_field(c, "pubkey_e_len", "pubkey_e", &mut out)?;
            read_zbuf_field(c, "challenge_len", "challenge", &mut out)?;
        }
        0 => return Err(CodecError::NeedMoreBytes),
        _ => return Err(CodecError::TooManyElements),
    }
    Ok(out)
}

/// `Join`'s mandatory ZBuf `qos` body — the per-priority next-SN table
/// `crate::multicast_join::qos_sns` writes: `Priority::NUM`
/// `(reliable, best_effort)` VLE pairs, `Control` (0) first, and nothing else.
///
/// A code span rather than an intra-doc link, and the reason is the one
/// R311y893 wrote beside `crate::ext_name`'s constants: that producer is
/// private and sits behind `session-multicast` + `transport-qos`, neither of
/// which `dissect` selects, so the link is unresolved in every build a reader
/// would run — and Layer C1bz counts exactly that.
///
/// # Why a multicast diagnosis cannot do without it
///
/// A qos JOIN puts the DECOY `{0, 0}` in the base `next_sn` fields (zenoh
/// `multicast/link.rs` sets `next_sn = PrioritySn::DEFAULT` when the real
/// numbers ride the extension) and every per-priority baseline a receiver
/// seeds from lives HERE. Left opaque, a capture of a qos group showed two
/// zeros where the announcement was and thirty-odd hex bytes where the answer
/// was — which reads as a peer announcing that it has sent nothing.
///
/// # The priority is POSITIONAL, so it is emitted rather than read
///
/// Nothing in the body says which priority a pair belongs to; the index is
/// the whole of it. `priority` therefore aliases the pair's own span — the
/// bytes that evidence it — and carries the band's NAME
/// ([`crate::qos::Priority::name`], `Control` … `Background`), the label the
/// Z64 `qos` reading emits, and NOT the discriminant
/// ([`crate::qos::Priority::wire_byte`], 0 … 7).
///
/// R311y898 moved it from the number to the name. This walker used to emit
/// the discriminant, on the argument that a name would be a table with no
/// adjudicator behind it; the adjudicator exists (`qos`'s own test pins the
/// eight names to the zenoh-pico constants), and one field name holding two
/// value kinds made a consumer ask which walker had produced a row. The
/// number is not a field of the row. Its position among the `priority_sn`
/// siblings is the discriminant, and `Priority::from_wire` maps it back.
///
/// # Why the count is exact, and declining is the alternative
///
/// The pair count is fixed at [`crate::qos::Priority::NUM`] by the protocol,
/// not read from the body, so a table that is short runs the cursor off the
/// end and one that is long leaves bytes over. Both decline through
/// [`walk_ext_zbuf_body`]'s own remainder check and the reader gets the raw
/// `value` — the honest answer to "not the structure this build thought",
/// against a table silently missing a priority.
fn walk_join_qos_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::with_capacity(crate::qos::Priority::NUM);
    for priority in 0..crate::qos::Priority::NUM {
        let start = c.offset();
        let (_, reliable) = c.vle_u64("next_sn_reliable")?;
        let (_, best_effort) = c.vle_u64("next_sn_best_effort")?;
        let span = Span {
            start,
            end: c.offset(),
        };
        out.push(group(
            "priority_sn",
            span.start,
            span.end,
            // R311y898 — the BAND'S NAME, not its discriminant. This emitted
            // `bits` until the Z64 `qos` reading landed a second `priority`
            // emitter carrying a label, and one field name holding two value
            // KINDS is a consumer that must know which walker produced it.
            // Unified upward rather than down: `crate::qos::Priority::name` is
            // pinned to the zenoh-pico constants by `qos`'s own test, so the
            // name has an adjudicator behind it.
            alloc::vec![
                label(
                    "priority",
                    span,
                    crate::qos::Priority::from_wire(priority as u8).name(),
                ),
                reliable,
                best_effort
            ],
        ));
    }
    Ok(out)
}

/// `Init`'s ZBuf `shm` body — the SHM establishment handshake, whose two
/// halves ride one eid: `InitSyn { alice_segment }`, one VLE, and
/// `InitAck { alice_challenge, bob_segment }`, two.
///
/// Produced by `crate::extshm::encode_shm_init_syn_body` and
/// `encode_shm_init_ack_body` (code spans, not links: `session-extshm` is not
/// among `dissect`'s features, so the link would be unresolved in the builds a
/// reader runs). The field names are upstream's own struct fields
/// (`zenoh-transport` `unicast/establishment/ext/shm.rs`), which is what lets
/// a reader move between the capture and that source without a translation.
///
/// # Which half, told by LENGTH — and why that is exact rather than a guess
///
/// Nothing in the body says which half it is; the Init message's `A` flag does,
/// and that flag is not in this function's reach. It does not need to be. A VLE
/// occupies a number of bytes fixed by its own leading bits, so after reading
/// the first one the cursor is either empty — and the body was one VLE, the SYN
/// — or it is not, and the ACK's second VLE must then finish it exactly. Both
/// cannot hold, because the alternative would need a zero-byte VLE.
///
/// The rename in the second branch is deliberate: the same wire position is
/// Alice's SEGMENT in one half and the challenge AGAINST that segment in the
/// other, and a reader told `alice_segment` on an ACK would have the direction
/// of the handshake backwards.
fn walk_shm_init_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (_, first) = c.vle_u64("alice_segment")?;
    if c.remaining() == 0 {
        return Ok(alloc::vec![first]);
    }
    let (_, bob_segment) = c.vle_u64("bob_segment")?;
    Ok(alloc::vec![
        Field {
            name: "alice_challenge".into(),
            ..first
        },
        bob_segment,
    ])
}

/// The `source_info` ext body — the `(zid, eid, sn)` triple
/// [`crate::source_info_ext::encode_source_info_ext_body`] writes: a leading
/// byte whose HIGH nibble holds `zid_len - 1`, the zid, then two VLEs.
///
/// The zid length rides the high nibble exactly as `Scout` / `Hello`'s `cbyte`
/// carries it, which is why the alias is the same `zid_len_m1` rather than a
/// second name for one wire convention.
fn walk_source_info_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = walk_zid_prefixed(c)?;
    let (_, eid) = c.vle_u64("eid")?;
    out.push(eid);
    let (_, sn) = c.vle_u64("sn")?;
    out.push(sn);
    Ok(out)
}

/// The `responder_id` ext body — [`crate::response_build::encode_responder_ext_body`].
///
/// The same leading byte and zid as `source_info`, and then it STOPS: a
/// responder is an entity, not a sample, so there is no `sn`. A walker that
/// shared one function with `source_info` would read the next extension's
/// header as this one's sequence number.
fn walk_responder_id_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = walk_zid_prefixed(c)?;
    let (_, eid) = c.vle_u64("eid")?;
    out.push(eid);
    Ok(out)
}

/// The `[(zid_len - 1) << 4] ++ zid` prefix both identity ext bodies open with.
fn walk_zid_prefixed(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (byte, hdr) = c.u8("hdr")?;
    let carrier = hdr.span;
    let len_m1 = ((byte >> 4) & 0x0F) as u64;
    let mut out = alloc::vec![hdr, bits("zid_len_m1", carrier, len_m1)];
    out.push(c.zid("zid", (len_m1 as usize).saturating_add(1))?);
    Ok(out)
}

/// The Query VALUE ext body — [`crate::query_value_ext::encode_query_value_ext_body`]:
/// an `Encoding` then the payload, which runs to the end of the ZBuf.
///
/// This is the ext R311y505's table calls the one "a reader that looks only at
/// the message body never finds": a `Query` carries its value HERE, not in a
/// field of the message, so a dissector that leaves this body opaque cannot
/// show a query's payload at all.
fn walk_query_value_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = alloc::vec![c.nested("encoding", walk_encoding)?];
    out.push(c.tail("payload")?);
    Ok(out)
}

/// The `Declare` common `wire_expr` ext body —
/// [`crate::declare_ext_keyexpr::build_ext_keyexpr`]: an inner header byte,
/// the mapping id as a VLE, and the suffix filling the rest.
///
/// NOT [`walk_wireexpr`], and the difference is the whole reason this is its
/// own walker: the message-level wireexpr length-prefixes its suffix, while
/// this body's suffix is simply the remainder. Reusing the other walker would
/// read the first suffix byte as a length.
fn walk_ext_wireexpr_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (inner, hdr) = c.u8("hdr")?;
    let carrier = hdr.span;
    let has_suffix = (inner & 0x01) != 0;
    let mut out = alloc::vec![
        hdr,
        // `is_local` IS the mapping — the same fact `walk_wireexpr` records
        // from the carrier message's M flag, so it is recorded under the same
        // name rather than under a second one meaning the same thing.
        bits("mapping", carrier, ((inner & 0x02) != 0) as u64),
        flag("n", carrier, has_suffix),
    ];
    // Upstream reads this scope plain, as an `ExprLen`, and so truncates a
    // wider one rather than refusing it
    // (`commons/zenoh-codec/src/network/declare.rs` @
    // `let scope: ExprLen = self.codec.read(&mut zeader)?;`): the span covers
    // every wire byte and the value is the one a peer acts on.
    let (_, id) = c.vle_u16_truncated("id")?;
    out.push(id);
    if has_suffix {
        let n = c.remaining();
        out.push(c.text("suffix", n)?);
    }
    Ok(out)
}

/// The Z-terminated ext chain: entries until one clears the Z bit, the cursor
/// empties, or `max` entries have been read.
///
/// R311y589 — this walker is now an EXACT mirror of the generated decode
/// again, and the two-branch tail below is the whole reason it had to be
/// rewritten rather than merely un-patched.
///
/// R311y582 (A1) recorded a divergence here: the generator dropped the
/// post-loop overflow check on the `entry-flag` path even though the SCXML
/// declared `on-overflow="reject"`, so the codec left the loop on the `max`
/// bound with the last entry still saying "continue" and read the NEXT FIELD
/// out of chain bytes. wz refused instead, and carried compensating checks at
/// its own participant seams. SCE landed the fix (`ec3b032984`), so both are
/// gone — but the fix also DISTINGUISHES two reasons the loop can stop with
/// the flag still set, and a walker that collapsed them would now disagree
/// with the codec on the second:
///
/// The protocol bounds a chain by nothing: upstream reads entries until one's
/// `Z` flag is clear, and so does this. What a node stores of a chain is its
/// deployment's capacity, a fact of the storing decode and not of the wire, so
/// the dissector, which judges the wire, has no cap. One way is left for the
/// loop to stop with the flag still set:
///
/// | loop stopped with the flag set   | cursor | reported as     |
/// |----------------------------------|--------|-----------------|
/// | the peer's frame ended mid-chain | empty  | `NeedMoreBytes` |
///
/// It is a failure R311y582's report did not name and SCE found while
/// measuring: for `MsgPut` it is masked (`payload_len` then hits EOF), but a
/// codec whose chain is its LAST field — `Interest` is exactly that shape —
/// reported a truncated chain as a finished one.
///
/// Pinned by `a_chain_past_the_node_capacity_is_read_as_the_wire_says` against
/// the wire judge (the heap decode) and the walker together, so the mirror
/// claim is a MEASURED one rather than an inspection of two loops that look
/// alike.
fn walk_ext_chain_z(
    c: &mut SpanCursor<'_>,
    carrier_kind: crate::ext_name::ExtCarrier,
) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::new();
    let mut more = false;
    // Each entry takes at least its header byte, so the walk ends with the cursor.
    while c.remaining() != 0 {
        let (z, f) = walk_ext_entry(c, carrier_kind)?;
        out.push(f);
        more = z;
        if !z {
            break;
        }
    }
    if more {
        return Err(CodecError::NeedMoreBytes);
    }
    Ok(out)
}

/// A Query's ext chain: it ends at the entry whose Z flag is clear, as every
/// other chain does ([`walk_ext_chain_z`]), and the entry after a shared-memory
/// marker that carries the value is read in its sliced shape
/// ([`walk_query_sliced_value`]).
///
/// The generated chain tells each entry whether the one before it was the
/// marker by that entry's whole identity, the header without its continuation
/// flag (`out/wz-codecs/query.rs`, `_prev_extensions_after_shm`), and this does
/// the same: the marker is the one value `body_ext_id::QUERY_SHM` (`0x04`, a
/// unit extension that is not mandatory), as upstream reads it
/// (`commons/zenoh-codec/src/zenoh/mod.rs` @
/// `let ext_shm = if iext::eid(self.header) == SID {`). An entry that shares
/// only the 4-bit id, a mandatory unit or a zint or a ZBuf at identifier 4, is
/// an unknown extension there and here. The chain has no cap and one failure
/// row, those of [`walk_ext_chain_z`].
fn walk_query_ext_chain(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::new();
    let mut more = false;
    let mut after_shm = false;
    while c.remaining() != 0 {
        let header = c.peek_u8()?;
        // The codec's own rule (`query_ext_entry.scxml`): the value's entry, told by its
        // identity, is read in its sliced shape right after the marker; any other ZBuf is plain.
        let sliced = after_shm
            && crate::ext_header::ext_eid(header) == crate::ext_header::body_eid::QUERY_VALUE;
        let (z, field) = if sliced {
            walk_query_sliced_value(c)?
        } else {
            walk_ext_entry(c, crate::ext_name::ExtCarrier::Query)?
        };
        out.push(field);
        more = z;
        after_shm = crate::ext_header::ext_eid(header) == crate::ext_header::body_ext_id::QUERY_SHM;
        if !z {
            break;
        }
    }
    if more {
        return Err(CodecError::NeedMoreBytes);
    }
    Ok(out)
}

/// The value entry of a Query's chain when a shared-memory marker came before
/// it: a declared length, an encoding, a count of slices and the slices, which
/// is how upstream writes a value that is a list of slices: its extension codec
/// hands the payload to the same sliced reader a Put's payload goes through.
///
/// The declared length is read and does not end the body: upstream computes it
/// from the logical length of each buffer, which is not the length of the
/// descriptor written, so it runs past the frame. The generated body mirrors
/// that (`query_value_zbuf.scxml`) and so does this. The encoding is named
/// `value_encoding` because `encoding` is already the header's bit-range in this
/// entry.
fn walk_query_sliced_value(c: &mut SpanCursor<'_>) -> Result<(bool, Field), CodecError> {
    let ExtEntryHead {
        start,
        z,
        mut fields,
        ..
    } = walk_ext_entry_head(c, crate::ext_name::ExtCarrier::Query)?;
    let (_, len_field) = c.vle_u64("value_len")?;
    fields.push(len_field);
    fields.push(c.nested("value_encoding", walk_encoding)?);
    let (count, count_field) = c.vle_u32("slice_count")?;
    fields.push(count_field);
    fields.push(c.nested("slices", |c| walk_zbuf_slices(c, count))?);
    Ok((z, group("ext", start, c.offset(), fields)))
}

/// `Timestamp` — an NTP64 VLE plus a length-prefixed ZID.
pub fn walk_timestamp(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (_, time) = c.vle_u64("time")?;
    let (n, zid_len) = c.vle_u64("zid_len")?;
    let zid = c.zid("zid", n as usize)?;
    Ok(alloc::vec![time, zid_len, zid])
}

/// `Encoding` — a VLE `packed_id` whose bit 0 gates a length-prefixed schema.
///
/// The schema is bytes on the wire and upstream reads it without a UTF-8 check
/// (`commons/zenoh-protocol/src/core/encoding.rs` @ `pub schema: Option<ZSlice>,`):
/// a UTF-8 schema is the `schema` text leaf, and any other the `schema_bytes`
/// bytes leaf, so a frame upstream accepts is walked rather than declined and
/// each path keeps one kind (`dissect_schema`).
pub fn walk_encoding(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (packed, packed_field) = c.vle_u32("packed_id")?;
    let carrier = packed_field.span;
    let mut out = alloc::vec![
        packed_field,
        flag("has_schema", carrier, (packed & 0x1) != 0),
        bits("id", carrier, (packed >> 1) as u64),
    ];
    if (packed & 0x1) != 0 {
        let (n, len) = c.vle_u64("schema_len")?;
        out.push(len);
        let n = n as usize;
        let utf8 = c
            .peek_rest()
            .ok()
            .and_then(|rest| rest.get(..n))
            .is_some_and(|raw| core::str::from_utf8(raw).is_ok());
        out.push(if utf8 {
            c.text("schema", n)?
        } else {
            c.bytes("schema_bytes", n)?
        });
    }
    Ok(out)
}

/// `Wireexpr` — a VLE mapping id, plus a length-prefixed suffix when the
/// parent's N flag is set. The local and nonlocal variants have identical
/// layouts and differ only in which mapping table the id resolves against,
/// so `mapping` is recorded as a field rather than duplicated as a second
/// walker.
///
/// `mapping` is the M bit of the header that carries the key expression
/// (1 names the ids the sender declared, 0 the ids the receiver declared), and
/// it is `None` where that header has no such bit: the walker then records no
/// `mapping` node at all. A `DeclareKeyExpr` is the one case — bit 6 of its
/// header is reserved — and filling the node from the codec's literal arm
/// would report a decoder's choice as something read off the wire.
///
/// The id is the scope, an `ExprId`, which upstream reads bounded
/// (`commons/zenoh-codec/src/core/wire_expr.rs` @
/// `let zodec = Zenoh080Bounded::<ExprId>::new();`): a wider one is refused
/// there, so the walk refuses it too (`VleWidthOverflow`), and the record
/// halts where upstream stops reading the batch.
pub fn walk_wireexpr(
    c: &mut SpanCursor<'_>,
    n: u8,
    mapping: Option<u8>,
) -> Result<Vec<Field>, CodecError> {
    let (_, id) = c.vle_u16("id")?;
    let span = id.span;
    let mut out = alloc::vec![id];
    if let Some(bit) = mapping {
        out.push(Field {
            name: "mapping".into(),
            span,
            value: FieldValue::Bits(bit as u64),
        });
    }
    if (n & 0x01) != 0 {
        let (len, len_field) = c.vle_u64("suffix_len")?;
        out.push(len_field);
        out.push(c.text("suffix", len as usize)?);
    }
    Ok(out)
}

// ── Zenoh-layer body walkers ─────────────────────────────────────────

/// `MsgPut` (zenoh MID 0x01).
pub fn walk_msg_put(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("t", carrier, (header & 0x20) != 0),
        flag("e", carrier, (header & 0x40) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x20) != 0 {
        out.push(c.nested("timestamp", walk_timestamp)?);
    }
    if (header & 0x40) != 0 {
        out.push(c.nested("encoding", walk_encoding)?);
    }
    let mut is_shm = false;
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            let chain = walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Put)?;
            is_shm = chain_carries_ext_eid(&chain, SHM_MARKER_EID);
            Ok(chain)
        })?);
    }
    if is_shm {
        // The marker changes the payload's whole layout, not only what its
        // bytes mean: a count of slices, then that many elements
        // (`commons/zenoh-codec/src/zenoh/put.rs` @
        // `let codec = Zenoh080Sliced::<u32>::new(ext_shm.is_some());`).
        let (count, count_field) = c.vle_u32("slice_count")?;
        out.push(count_field);
        out.push(c.nested("slices", |c| walk_zbuf_slices(c, count))?);
    } else {
        let (n, len) = c.vle_u64("payload_len")?;
        out.push(len);
        out.push(c.content("payload", n as usize)?);
    }
    Ok(out)
}

/// The elements of a sliced payload, `count` of them, as the wire reads them.
/// The protocol bounds the count only by its `u32` width, so every element it
/// names is read, and an element the frame cuts short reports its own
/// truncation, as the view and the heap decode do. How many slices a node
/// stores is its deployment's capacity, which the dissector does not judge.
/// Each element takes at least two bytes (its kind and its length), so a count
/// the frame cannot hold stops at the first element past the frame's end.
fn walk_zbuf_slices(c: &mut SpanCursor<'_>, count: u32) -> Result<Vec<Field>, CodecError> {
    let mut out = Vec::new();
    for _ in 0..count {
        out.push(c.nested("slice_entry", walk_zbuf_slice)?);
    }
    Ok(out)
}

/// One element of a sliced payload: a kind, a length and that many bytes.
///
/// A shared-memory slice's bytes are a descriptor, and that is reported as one
/// ([`FieldValue::Opaque`] under `shm_descriptor`, the name
/// [`payload_or_shm_descriptor`] explains) rather than as `bytes`: they are an
/// address, and a reader that took them for content would be misled. Any other
/// kind, the unknown ones included, keeps its bytes as `bytes`; whether the
/// host refuses an unknown kind is its decision and not the codec's, which
/// reads any kind.
fn walk_zbuf_slice(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (kind, kind_field) = c.vle_u32("kind")?;
    let (n, len_field) = c.vle_u64("len")?;
    let n = n as usize;
    let body = if crate::put_payload::slice_kind(kind) == crate::put_payload::SLICE_KIND_SHM_PTR {
        let (_, field) = c.opaque("shm_descriptor", |cur| {
            cur.peek_slice(n)?;
            cur.advance(n)
        })?;
        field
    } else {
        c.bytes("bytes", n)?
    };
    Ok(alloc::vec![kind_field, len_field, body])
}

/// `MsgDel` (zenoh MID 0x02).
pub fn walk_msg_del(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("t", carrier, (header & 0x20) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x20) != 0 {
        out.push(c.nested("timestamp", walk_timestamp)?);
    }
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Del)
        })?);
    }
    Ok(out)
}

/// `Query` (zenoh MID 0x03). Its ext chain ends at the entry whose Z flag is
/// clear (until R3046 it consumed to the end of the cursor it was handed, which
/// two queries in one frame could not survive), and its value is read in the
/// sliced shape when a shared-memory marker precedes it
/// (`walk_query_ext_chain`).
pub fn walk_query(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("c", carrier, (header & 0x20) != 0),
        flag("p", carrier, (header & 0x40) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x20) != 0 {
        let (mode, f) = c.vle_u64("consolidation")?;
        let span = f.span;
        out.push(f);
        out.extend(consolidation_name(span, mode));
    }
    if (header & 0x40) != 0 {
        let (n, len) = c.vle_u64("parameters_len")?;
        out.push(len);
        out.push(c.bytes("parameters", n as usize)?);
    }
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| walk_query_ext_chain(c))?);
    }
    Ok(out)
}

/// `Reply` (zenoh MID 0x04) — a consolidation z64 plus an inner put / del.
pub fn walk_reply(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("c", carrier, (header & 0x20) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x20) != 0 {
        let (mode, f) = c.vle_u64("consolidation")?;
        let span = f.span;
        out.push(f);
        out.extend(consolidation_name(span, mode));
    }
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Reply)
        })?);
    }
    out.push(walk_put_or_del_body(c)?);
    Ok(out)
}

/// The mode a `Query`'s or a `Reply`'s consolidation field names, as a label
/// beside the field: [`crate::query_mode::ConsolidationMode::wire_word`], which
/// reads the value on zenoh's numbering.
///
/// The field is a z64, as upstream reads it
/// (`commons/zenoh-codec/src/zenoh/query.rs` @
/// `let v: u64 = self.read(&mut *reader)?;`, which the Reply's decoder calls
/// too), so a value of 0x80 or more spans its continuation bytes and the field
/// after it starts where upstream's does.
///
/// ABSENT for a value zenoh's decoder does not number, as `whatami_name` is for
/// a role code, and the raw `consolidation` beside it still says what the
/// sender wrote. The label aliases the field and owns none of it, so the tiling
/// is unchanged.
///
/// The value is read on one numbering, not per sender: nothing in the message
/// says which implementation wrote it. A stock zenoh-pico sender writes its API
/// enum one slot low (`query_mode`'s `wire_byte` states the measurement), and
/// its value reads here as the mode a zenoh receiver applies to it.
fn consolidation_name(span: Span, mode: u64) -> Option<Field> {
    let consolidation_word = crate::query_mode::ConsolidationMode::wire_word(mode)?;
    Some(label("consolidation_name", span, consolidation_word))
}

/// `Err` (zenoh MID 0x05).
pub fn walk_err(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("e", carrier, (header & 0x40) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x40) != 0 {
        out.push(c.nested("encoding", walk_encoding)?);
    }
    let mut is_shm = false;
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            let chain = walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Err)?;
            is_shm = chain_carries_ext_eid(&chain, SHM_MARKER_EID);
            Ok(chain)
        })?);
    }
    let (n, len) = c.vle_u64("payload_len")?;
    out.push(len);
    out.push(payload_or_shm_descriptor(c, n as usize, is_shm)?);
    Ok(out)
}

/// The put/del inner-body dispatch shared by `Push` and `Reply`: peek the
/// body's own header byte, mask its MID, and walk the arm. The generated
/// codecs' default arm decodes an `MsgPut` regardless of the tag, so the
/// walker does too — a body whose MID this build does not know is still
/// walked as a put, and mis-decoding it is the codec's documented behaviour,
/// not a divergence introduced here.
fn walk_put_or_del_body(c: &mut SpanCursor<'_>) -> Result<Field, CodecError> {
    match c.peek_u8()? & 0x1F {
        2 => c.nested(BodyName::Del.name(), walk_msg_del),
        _ => c.nested(BodyName::Put.name(), walk_msg_put),
    }
}

// ── Network-layer envelope walkers ───────────────────────────────────

/// `Push` (network MID 0x1D).
pub fn walk_push(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let n = (header >> 5) & 0x1;
    let m = (header >> 6) & 0x1;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("n", carrier, n != 0),
        flag("m", carrier, m != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    out.push(c.nested("keyexpr", |c| walk_wireexpr(c, n, Some(m)))?);
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Push)
        })?);
    }
    out.push(walk_put_or_del_body(c)?);
    Ok(out)
}

/// `Request` (network MID 0x1C).
pub fn walk_request(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let n = (header >> 5) & 0x1;
    let m = (header >> 6) & 0x1;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("n", carrier, n != 0),
        flag("m", carrier, m != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    // A `RequestId`, read bounded upstream: a wider one is refused there and here.
    let (_, rid) = c.vle_u32("rid")?;
    out.push(rid);
    out.push(c.nested("keyexpr", |c| walk_wireexpr(c, n, Some(m)))?);
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Request)
        })?);
    }
    // Query is the codec's default arm here, not MsgPut.
    out.push(match c.peek_u8()? & 0x1F {
        1 => c.nested(BodyName::Put.name(), walk_msg_put)?,
        2 => c.nested(BodyName::Del.name(), walk_msg_del)?,
        _ => c.nested(BodyName::Query.name(), walk_query)?,
    });
    Ok(out)
}

/// `Response` (network MID 0x1B).
pub fn walk_response(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let n = (header >> 5) & 0x1;
    let m = (header >> 6) & 0x1;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("n", carrier, n != 0),
        flag("m", carrier, m != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    // A `RequestId`, read bounded upstream: a wider one is refused there and here.
    let (_, rid) = c.vle_u32("request_id")?;
    out.push(rid);
    out.push(c.nested("keyexpr", |c| walk_wireexpr(c, n, Some(m)))?);
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Response)
        })?);
    }
    out.push(match c.peek_u8()? & 0x1F {
        5 => c.nested(BodyName::Err.name(), walk_err)?,
        _ => c.nested(BodyName::Reply.name(), walk_reply)?,
    });
    Ok(out)
}

/// `ResponseFinal` (network MID 0x1A) — a pure correlation marker.
pub fn walk_response_final(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    // A `RequestId`, read bounded upstream: a wider one is refused there and here.
    let (_, rid) = c.vle_u32("request_id")?;
    out.push(rid);
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::ResponseFinal)
        })?);
    }
    Ok(out)
}

/// `InterestBody` — the C/F-gated inner record of an `Interest`.
pub fn walk_interest_body(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        flag("keyexprs", carrier, (header & 0x01) != 0),
        flag("subscribers", carrier, (header & 0x02) != 0),
        flag("queryables", carrier, (header & 0x04) != 0),
        flag("tokens", carrier, (header & 0x08) != 0),
        flag("restricted", carrier, (header & 0x10) != 0),
        flag("n", carrier, (header & 0x20) != 0),
    ];
    if (header & 0x10) != 0 {
        let n = (header >> 5) & 0x1;
        // The options byte's M bit (bit 6, upstream's `InterestOptions::MAPPING`)
        // chooses the table, as the M bit of a Push header does, and the
        // generated `interest_body` decoder dispatches its wireexpr arm on the
        // same bit, so this node and the planes that resolve the key agree.
        let m = (header >> 6) & 0x1;
        out.push(c.nested("keyexpr", move |c| walk_wireexpr(c, n, Some(m)))?);
    }
    Ok(out)
}

/// `Interest` (network MID 0x19).
pub fn walk_interest(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("current", carrier, (header & 0x20) != 0),
        flag("future", carrier, (header & 0x40) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    let (_, id) = c.vle_u64("interest_id")?;
    out.push(id);
    if (header & 0x20) != 0 || (header & 0x40) != 0 {
        out.push(c.nested("body", walk_interest_body)?);
    }
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Interest)
        })?);
    }
    Ok(out)
}

/// `Oam` (network MID 0x1F) — the body encoding lives in the header's bits
/// 5..6, exactly as an `ExtEntry`'s does.
pub fn walk_oam(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let enc = (header >> 5) & 0x03;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        bits("encoding", carrier, enc as u64),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    // The VALUE is 16 bits wide even though the WIRE encoding is a full zint,
    // and the id SELECTS the body's meaning below, so truncating here rather
    // than at the match is the whole difference between naming a topology
    // advertisement and calling it opaque bytes. See `oam_id_from_wire`.
    let (oam_id, id) = c.vle_u16_truncated("id")?;
    out.push(id);
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::NetworkOam)
        })?);
    }
    match enc {
        1 => {
            let (_, f) = c.vle_u64("value")?;
            out.push(f);
        }
        2 => {
            let (n, len) = c.vle_u64("value_len")?;
            out.push(len);
            // R311y597 — the OAM id selects the body's meaning. Only
            // `OAM_LINKSTATE_ID` on a ZBuf body is a topology advertisement;
            // every other id keeps the opaque `value`, because walking bytes
            // whose shape this build does not know is how a dissector starts
            // inventing structure.
            let start = c.offset();
            let value = c.bytes("value", n as usize)?;
            out.push(match (oam_id, &value.value) {
                (wz_codecs::wire_const::OAM_LINKSTATE_ID, FieldValue::Bytes(body)) => {
                    walk_linkstate_body(body, start).unwrap_or(value)
                }
                _ => value,
            });
        }
        _ => {}
    }
    Ok(out)
}

/// A `Declare` inner body. The nine sub-MIDs reduce to four layouts:
/// header + id + keyexpr (DECL_KEXPR / DECL_SUBSCRIBER / DECL_TOKEN), the
/// same plus an ext chain (DECL_QUERYABLE), header + id (+ ext chain)
/// (UNDECL_*), and a bare header (DECL_FINAL).
fn walk_declare_body(c: &mut SpanCursor<'_>) -> Result<Field, CodecError> {
    /// header + VLE id + a wireexpr. `has_m_bit` says whether bit 6 of the
    /// header IS this body's M flag, which names the table the key expression's
    /// scope indexes: the subscriber, queryable and token declarations have it,
    /// and a `DeclareKeyExpr` does not (the bit is reserved there), so for that
    /// one the key expression gets no `mapping` node and the `m` flag is the
    /// raw value of the reserved bit.
    fn id_and_keyexpr(c: &mut SpanCursor<'_>, has_m_bit: bool) -> Result<Vec<Field>, CodecError> {
        let (header, header_field) = c.u8("header")?;
        let carrier = header_field.span;
        let n = (header >> 5) & 0x1;
        let m = (header >> 6) & 0x1;
        let mut out = alloc::vec![
            header_field,
            bits("mid", carrier, (header & 0x1F) as u64),
            flag("n", carrier, n != 0),
            flag("m", carrier, m != 0),
            flag("z", carrier, (header & 0x80) != 0),
        ];
        // A `DeclareKeyExpr`'s id is an `ExprId` upstream reads plain, so a
        // wider one is truncated (`wire_id::declared_expr_id`); the others are
        // entity ids, read whole.
        let id = if has_m_bit {
            c.vle_u64("id")?.1
        } else {
            c.vle_u16_truncated("id")?.1
        };
        out.push(id);
        let mapping = has_m_bit.then_some(m);
        out.push(c.nested("keyexpr", move |c| walk_wireexpr(c, n, mapping))?);
        Ok(out)
    }

    /// header + VLE id + an optional Z-gated ext chain.
    fn id_and_exts(c: &mut SpanCursor<'_>, with_exts: bool) -> Result<Vec<Field>, CodecError> {
        let (header, header_field) = c.u8("header")?;
        let carrier = header_field.span;
        let mut out = alloc::vec![
            header_field,
            bits("mid", carrier, (header & 0x1F) as u64),
            flag("z", carrier, (header & 0x80) != 0),
        ];
        // `with_exts` is clear only for an `UndeclareKeyExpr`, whose id is the
        // truncated `ExprId` its declaration's is.
        let id = if with_exts {
            c.vle_u64("id")?.1
        } else {
            c.vle_u16_truncated("id")?.1
        };
        out.push(id);
        if with_exts && (header & 0x80) != 0 {
            out.push(c.nested("extensions", |c| {
                // The `Undeclare*` bodies' own chain — `declare::common::ext`,
                // whose one row is `WireExprExt` at `0x0f`, NOT the `Declare`
                // message's QoS / Timestamp / NodeId space.
                walk_ext_chain_z(c, crate::ext_name::ExtCarrier::DeclareCommon)
            })?);
        }
        Ok(out)
    }

    match c.peek_u8()? & 0x1F {
        0 => c.nested(BodyName::DeclKexpr.name(), |c| id_and_keyexpr(c, false)),
        1 => c.nested(BodyName::UndeclKexpr.name(), |c| id_and_exts(c, false)),
        2 => c.nested(BodyName::DeclSubscriber.name(), |c| id_and_keyexpr(c, true)),
        3 => c.nested(BodyName::UndeclSubscriber.name(), |c| id_and_exts(c, true)),
        4 => c.nested(BodyName::DeclQueryable.name(), |c| {
            let mut out = id_and_keyexpr(c, true)?;
            let info_header = crate::queryable_info::QUERYABLE_INFO_EXT_HEADER;
            let mut carries_info = false;
            // The queryable body is the one decl arm carrying its own ext
            // chain; its Z bit is the header bit already recorded above.
            if let Some(Field {
                value: FieldValue::Uint(h),
                ..
            }) = out.first()
            {
                if (*h as u8 & 0x80) != 0 {
                    out.push(c.nested("extensions", |c| {
                        let chain =
                            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::DeclareQueryable)?;
                        carries_info =
                            chain_carries_ext_eid(&chain, crate::ext_header::ext_eid(info_header));
                        Ok(chain)
                    })?);
                }
            }
            // Matched on the eid, as upstream's reader matches it: an entry it
            // would skip leaves the info at the default it routes on.
            if !carries_info {
                out.extend(defaulted_z64(
                    crate::ext_name::ExtCarrier::DeclareQueryable,
                    info_header,
                    crate::queryable_info::pack(crate::queryable_info::QueryableInfo::DEFAULT),
                    c.offset(),
                ));
            }
            Ok(out)
        }),
        5 => c.nested(BodyName::UndeclQueryable.name(), |c| id_and_exts(c, true)),
        6 => c.nested(BodyName::DeclToken.name(), |c| id_and_keyexpr(c, true)),
        7 => c.nested(BodyName::UndeclToken.name(), |c| id_and_exts(c, true)),
        // DECL_FINAL (0x1A) and the codec's default arm, which is also
        // DECL_FINAL: a lone header byte.
        _ => c.nested(BodyName::DeclFinal.name(), |c| {
            let (header, header_field) = c.u8("header")?;
            let carrier = header_field.span;
            Ok(alloc::vec![
                header_field,
                bits("mid", carrier, (header & 0x1F) as u64),
                flag("z", carrier, (header & 0x80) != 0),
            ])
        }),
    }
}

/// `Declare` (network MID 0x1E).
pub fn walk_declare(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, (header & 0x1F) as u64),
        flag("i", carrier, (header & 0x20) != 0),
        flag("z", carrier, (header & 0x80) != 0),
    ];
    if (header & 0x20) != 0 {
        let (_, f) = c.vle_u64("interest_id")?;
        out.push(f);
    }
    if (header & 0x80) != 0 {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, crate::ext_name::ExtCarrier::Declare)
        })?);
    }
    out.push(walk_declare_body(c)?);
    Ok(out)
}

// ── Batch + transport entry points ───────────────────────────────────

/// Why a batch dissection stopped short of the payload's end.
///
/// Mirrors [`crate::network_message::BatchHalt`] in shape and reason; kept a
/// distinct type because its offsets are in the DISSECTION's coordinate
/// space (`base` added), while `BatchHalt`'s are payload-relative by
/// contract. Conflating the two would put two coordinate systems behind one
/// field name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    feature = "dissect-serde",
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum DissectHalt {
    /// A network MID with no walker in this build. Its length is unknowable,
    /// so the walk stopped rather than guessing.
    UnknownMid {
        /// The masked MID (`header & 0x1F`).
        mid: u8,
        /// Absolute offset of that header byte.
        offset: usize,
    },
    /// A record failed to walk. `NeedMoreBytes` here is the ordinary shape of
    /// a truncated capture, not necessarily corruption.
    Error {
        /// Absolute offset of the failing record's first byte.
        offset: usize,
        /// The decoder's own error, carried so a consumer can tell a
        /// truncation from a malformed field.
        #[cfg_attr(feature = "dissect-serde", serde(with = "codec_error_serde"))]
        error: CodecError,
    },
}

/// Serialize [`CodecError`] as its stable variant NAME.
///
/// The error stays the runtime's own typed enum — a consumer matching on
/// `NeedMoreBytes` to tell a truncated capture from a corrupt one needs the
/// type, not a string. What it cannot be is serde-derived: the enum belongs to
/// `sce_forge_runtime`, which carries no serde feature and is read-only from
/// here. So the mapping is written out, by name rather than by discriminant,
/// so a future variant inserted mid-enum cannot silently renumber a persisted
/// dissection. An unknown name reads back as `NeedMoreBytes`, the only variant
/// whose meaning ("there was not enough here") stays true of a record this
/// build could not otherwise account for.
#[cfg(feature = "dissect-serde")]
mod codec_error_serde {
    use sce_forge_runtime::codec::CodecError;

    fn name(e: &CodecError) -> &'static str {
        match e {
            CodecError::NeedMoreBytes => "NeedMoreBytes",
            CodecError::VleWidthOverflow => "VleWidthOverflow",
            CodecError::InvalidUtf8 => "InvalidUtf8",
            CodecError::BufferOverflow => "BufferOverflow",
            CodecError::TooManyElements => "TooManyElements",
            CodecError::LengthOutOfRange => "LengthOutOfRange",
            // `CodecError` is `#[non_exhaustive]`, so a variant added upstream
            // after this build lands here. It serializes under its own name
            // rather than borrowing an existing one: mislabelling a new error
            // as `NeedMoreBytes` would tell a consumer the capture was
            // truncated when it was not.
            _ => "Unrecognised",
        }
    }

    pub fn serialize<S: serde::Serializer>(e: &CodecError, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(name(e))
    }

    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<CodecError, D::Error> {
        use serde::Deserialize as _;
        let s = alloc::string::String::deserialize(d)?;
        Ok(match s.as_str() {
            "VleWidthOverflow" => CodecError::VleWidthOverflow,
            "InvalidUtf8" => CodecError::InvalidUtf8,
            "BufferOverflow" => CodecError::BufferOverflow,
            // A chain past its depth is refused as a list past its count, so a
            // dissection written under the name the runtime used for it before
            // reads back as that refusal.
            "TooManyElements" | "TlvChainOverflow" => CodecError::TooManyElements,
            "LengthOutOfRange" => CodecError::LengthOutOfRange,
            _ => CodecError::NeedMoreBytes,
        })
    }
}

/// The outcome of a best-effort batch dissection.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(
    feature = "dissect-serde",
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct BatchDissection {
    /// Every record walked before the walk stopped, in wire order.
    pub records: Vec<Field>,
    /// `None` when the whole payload walked.
    pub halt: Option<DissectHalt>,
    /// Bytes from the halt offset to the end of the payload; `0` when the
    /// walk consumed everything.
    pub unparsed_bytes: usize,
}

impl BatchDissection {
    /// `true` when the entire payload walked with no halt.
    pub fn is_complete(&self) -> bool {
        self.halt.is_none()
    }
}

/// Walk ONE network record at the cursor, or report that its MID has no
/// walker here.
///
/// The MID set is [`crate::network_message`]'s, and deliberately so: a build
/// that can DECODE a record should be able to DISSECT it, and the gate in
/// `tests` asserts the two sets are equal rather than trusting this comment.
/// R311y585 (A6) — `Scout`: version, a packed cbyte, and an I-gated ZID.
///
/// The scouting messages live on a MID space the batch walk never reaches
/// (`wire_const::S_MID_SCOUT` / `S_MID_HELLO`, disjoint from the transport
/// MIDs), so until now `dissect` covered transport + network + zenoh and
/// stopped. R311y584 made that gap reachable: UDP datagrams now arrive at the
/// observer, and a scouting datagram is most of what a multicast capture
/// contains.
pub fn walk_scout(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (_, version) = c.u8("version")?;
    let (cbyte, cbyte_field) = c.u8("cbyte")?;
    let carrier = cbyte_field.span;
    let mut out = alloc::vec![
        version,
        cbyte_field,
        bits("what", carrier, (cbyte & 0x07) as u64),
        flag("what_router", carrier, what_has(cbyte, WhatAmI::Router)),
        flag("what_peer", carrier, what_has(cbyte, WhatAmI::Peer)),
        flag("what_client", carrier, what_has(cbyte, WhatAmI::Client)),
        flag("i", carrier, (cbyte & 0x08) != 0),
        bits("zid_len_m1", carrier, ((cbyte >> 4) & 0x0F) as u64),
    ];
    // I-gated, and the LENGTH rides the same carrier: `(cbyte >> 4) + 1`.
    if (cbyte & 0x08) != 0 {
        out.push(c.zid("zid", (((cbyte >> 4) & 0x0F) as usize).saturating_add(1))?);
    }
    Ok(out)
}

/// R311y585 (A6) — `Hello`: version, cbyte, an ALWAYS-present ZID, and an
/// L-gated locator list.
///
/// `l` comes from the scouting HEADER byte (`FLAG_S_HELLO_L`), not from the
/// body — the same shape as `Declare`'s sub-MID, and the reason this takes a
/// parameter where [`walk_scout`] does not.
pub fn walk_hello(c: &mut SpanCursor<'_>, l: bool) -> Result<Vec<Field>, CodecError> {
    let (_, version) = c.u8("version")?;
    let (cbyte, cbyte_field) = c.u8("cbyte")?;
    let carrier = cbyte_field.span;
    let mut out = alloc::vec![
        version,
        cbyte_field,
        bits("whatami", carrier, (cbyte & 0x03) as u64),
    ];
    out.extend(whatami_name(carrier, WhatAmI::from_wire(cbyte)));
    out.push(bits("zid_len_m1", carrier, ((cbyte >> 4) & 0x0F) as u64));
    out.push(c.zid("zid", (((cbyte >> 4) & 0x0F) as usize).saturating_add(1))?);
    if l {
        let (n, count) = c.vle_u64("num_locators")?;
        out.push(count);
        for _ in 0..n {
            out.push(walk_locator_entry(c)?);
        }
    }
    Ok(out)
}

/// The role word a `whatami` code MEANS, as a label aliasing its carrier, or
/// nothing when the code names no role.
///
/// A consumer asked for the word because the code alone left every reader to
/// carry the code-to-role table, and that table is a fact of the protocol, so
/// it belongs to this decoder. Both wire forms go through [`WhatAmI`], the one
/// type that owns them: the 2-bit handshake code of `Hello`, `Init` and `Join`
/// (`WhatAmI::from_wire`) and the one-hot byte of a linkstate record
/// (`WhatAmI::try_from`). The word is upstream's `WhatAmI::to_str`.
///
/// ABSENT rather than a placeholder word when the code is outside the set
/// (`0b11` in two bits; anything but 1, 2 or 4 in a byte): upstream refuses
/// such a message at decode, so there is no role to name, and the raw
/// `whatami` beside it still says what the sender wrote. `ext_name` keeps the
/// same rule for an id its carrier does not define.
fn whatami_name(carrier: Span, role: Option<WhatAmI>) -> Option<Field> {
    role.map(|r| label("whatami_name", carrier, r.to_str()))
}

/// Whether a `Scout`'s `what` matcher (the cbyte's low three bits) asks for
/// `role`. The matcher is one-hot in the role's API byte, as upstream's
/// `WhatAmIMatcher` is (`core/whatami.rs`: `Router = 0b001`, `Peer = 0b010`,
/// `Client = 0b100`), so one AND per role reads it.
fn what_has(cbyte: u8, role: WhatAmI) -> bool {
    cbyte & 0x07 & role.to_api() != 0
}

/// One `Locator` record: a VLE length then that many UTF-8 bytes.
///
/// R311y597 — lifted out of [`walk_hello`] because linkstate carries the SAME
/// record, and a second inline copy is how the two would drift apart on the
/// next change to either.
///
/// The GROUP is named apart from its leaf on purpose: [`Field::find`] returns
/// the first match by name, so a group called `locator` shadows the string
/// field inside it and a consumer asking for the locator gets a nested node
/// instead of the text.
fn walk_locator_entry(c: &mut SpanCursor<'_>) -> Result<Field, CodecError> {
    let start = c.offset();
    let (len, len_field) = c.vle_u64("locator_len")?;
    let text = c.text("locator", len as usize)?;
    Ok(group(
        "locator_entry",
        start,
        c.offset(),
        alloc::vec![len_field, text],
    ))
}

/// One `Linkstate` record — a node's advertised identity and its adjacency.
///
/// `options` is a presence bitfield and every optional field below is gated on
/// one of its bits, so which fields APPEAR is itself the information; the bits
/// are not surfaced separately because the field's presence already carries
/// them and naming four flags would add vocabulary that says nothing new.
///
/// ⚠ `psid` occurs at TWO depths with two meanings — the record's own
/// peer-local id, and one per entry of `links` naming a neighbour. That is the
/// codec's own naming, kept rather than corrected, but it means
/// `find("psid")` answers with the record's own (the outermost, first match).
fn walk_linkstate_entry(c: &mut SpanCursor<'_>) -> Result<Field, CodecError> {
    let start = c.offset();
    let (options, options_field) = c.u8("options")?;
    let mut fields = alloc::vec![options_field];
    let (_, psid) = c.vle_u64("psid")?;
    fields.push(psid);
    let (_, sn) = c.vle_u64("sn")?;
    fields.push(sn);
    if (options & 0x01) != 0 {
        let (n, len) = c.vle_u64("zid_len")?;
        fields.push(len);
        fields.push(c.zid("zid", n as usize)?);
    }
    if (options & 0x02) != 0 {
        let (role, w) = c.u8("whatami")?;
        let carrier = w.span;
        fields.push(w);
        fields.extend(whatami_name(carrier, WhatAmI::try_from(role).ok()));
    }
    if (options & 0x04) != 0 {
        let (n, count) = c.vle_u64("num_locators")?;
        fields.push(count);
        let lstart = c.offset();
        let mut entries = Vec::new();
        for _ in 0..n {
            entries.push(walk_locator_entry(c)?);
        }
        fields.push(group("locators", lstart, c.offset(), entries));
    }
    let (link_count, links_len) = c.vle_u64("links_len")?;
    fields.push(links_len);
    let links_start = c.offset();
    let mut links = Vec::new();
    for _ in 0..link_count {
        let (_, p) = c.vle_u64("psid")?;
        links.push(p);
    }
    fields.push(group("links", links_start, c.offset(), links));
    // The weights repeat is counted by `links_len`, NOT by a length of its
    // own — one weight per link, gated by a separate options bit.
    if (options & 0x08) != 0 {
        let w_start = c.offset();
        let mut weights = Vec::new();
        for _ in 0..link_count {
            // Truncating, not refusing: upstream reads the weight on the plain
            // `Zenoh080` (`zenoh/src/net/codec/linkstate.rs:125`), so the wire
            // width is a full zint and the value width is 16 bits
            // (`wire_const::linkstate_weight_from_wire`). A refusing read here
            // cost the reader the whole ENVELOPE, because `walk_linkstate_body`
            // declines on any parse error.
            let (_, w) = c.vle_u16_truncated("weight")?;
            weights.push(w);
        }
        fields.push(group("weights", w_start, c.offset(), weights));
    }
    Ok(group("linkstate_entry", start, c.offset(), fields))
}

/// The `LinkstateList` body an `OAM_LINKSTATE` carries: a count then that many
/// records.
///
/// R311y597 — this is the walker `dissect.rs` used to say it did not have.
/// The decoders existed (`out/wz-codecs/linkstate{,_link,_list,_weight}.rs`)
/// and `walk_oam` rendered the whole body as an opaque `value`, so a capture
/// could carry a full topology advertisement and show a reader a byte blob.
///
/// ⚠ The heapless caps the CODEC carries (`HeaplessVec<_, 64>` on locators,
/// links and weights) are NOT mirrored here. A walker reads a capture on a
/// host, and refusing a 65-link router's advertisement would hide exactly the
/// large topology an analyst opened the capture for. The divergence is
/// deliberate and one-directional: this walker accepts advertisements the
/// codec would refuse, never the reverse.
/// Walk an `OAM_LINKSTATE` ZBuf body, or decline.
///
/// R311y597 — declining rather than failing is the whole contract. Before this
/// walker existed `walk_oam` could not fail on a body at all: it read `n` bytes
/// and was done. A walker that propagates a parse error would make a message
/// that used to dissect stop dissecting, so a truncated advertisement, a
/// future zenoh's extra field, or an id collision would cost the reader the
/// ENVELOPE too — the transport framing, the extensions, everything — over a
/// body it could have shown as bytes.
///
/// Partial success also declines: a body that parses but leaves bytes over is
/// not a link-state list this build understands, and rendering the prefix as
/// a topology while silently dropping the tail is the confident-wrong-answer
/// failure again.
fn walk_linkstate_body(body: &[u8], base: usize) -> Option<Field> {
    let mut c = SpanCursor::with_base(body, base);
    let fields = walk_linkstate_list(&mut c).ok()?;
    if c.remaining() != 0 {
        return None;
    }
    Some(group(
        "linkstate",
        base,
        base.saturating_add(body.len()),
        fields,
    ))
}

fn walk_linkstate_list(c: &mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError> {
    let (n, count) = c.vle_u64("num_link_states")?;
    let mut out = alloc::vec![count];
    let start = c.offset();
    let mut entries = Vec::new();
    for _ in 0..n {
        entries.push(walk_linkstate_entry(c)?);
    }
    out.push(group("link_states", start, c.offset(), entries));
    Ok(out)
}

/// R311y585 (A6) — dissect ONE scouting datagram, header byte included.
///
/// A separate entry point from [`dissect_transport_message`] because the MID
/// space is separate: `0x01` is `Scout` here and `Init` there. Handing a
/// scouting datagram to the transport dispatcher does not fail, it decodes
/// the wrong message — which is exactly the confident-wrong-answer failure a
/// dissector exists to avoid, and the reason this is not a new arm on the
/// existing walk.
pub fn dissect_scouting_message(bytes: &[u8], base: usize) -> Result<Option<Field>, CodecError> {
    let mut c = SpanCursor::with_base(bytes, base);
    let start = c.offset();
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mid = header & 0x1F;
    let l = (header & wz_codecs::wire_const::FLAG_S_HELLO_L) != 0;
    let mut fields = alloc::vec![header_field, bits("mid", carrier, mid as u64),];
    // R2629 (open-debt item 744) — the WORD comes from `MessageName`, on the
    // rule the transport and network dispatchers already follow. These two were
    // literals for as long as no document rendered a scouting row, which is what
    // kept them out of the declared vocabulary: a word no consumer could receive
    // needed no declaration.
    let (name, body) = match mid {
        wz_codecs::wire_const::S_MID_SCOUT => (MessageName::Scout.name(), walk_scout(&mut c)?),
        wz_codecs::wire_const::S_MID_HELLO => {
            fields.push(flag("l", carrier, l));
            (MessageName::Hello.name(), walk_hello(&mut c, l)?)
        }
        // NOT an error: a byte that is not a scouting MID means these bytes
        // are not a scouting message, which the caller decides what to do
        // about. Mirrors `walk_network_record`'s absence-vs-failure split.
        _ => return Ok(None),
    };
    fields.extend(body);
    Ok(Some(group(name, start, c.offset(), fields)))
}

/// Every MESSAGE this dissector names — transport, network and scouting — as
/// ONE closed vocabulary joined to the wire.
///
/// R2629 (open-debt item 744) — `Scout` and `Hello` joined, from the THIRD MID
/// space. They were literals in [`dissect_scouting_message`] for as long as no
/// document rendered a scouting row, which is what made the omission invisible:
/// a word no consumer could receive needed no declaration. The field document
/// renders those rows now and reads each row's word off its MID byte, where
/// `0x01` is `Init` on a session and `Scout` on the scouting group — so the
/// space is part of the question, and [`Self::scouting_mid`] is its own
/// accessor for the same reason `Oam` has two.
///
/// R2223 (open-debt item 573) — the list existed and was unreachable. It lived
/// as `MESSAGE_NAMES` in `wz-integration-tests`, a `publish = false` crate no
/// consumer links, and its own doc claimed to be "every transport MID
/// (`wire_const::T_MID_*`) plus every network one, checked against them rather
/// than extended by one" while NOTHING in the tree checked it. R2050 is what
/// that cost: `Join` was missing for as long as every witness read a TCP
/// unicast capture, because a Join is a multicast announcement and no capture
/// carried one. An omission invisible until traffic reveals it is the exact
/// shape a vocabulary declaration exists to end.
///
/// # Why a type and not a `&[&str]`
///
/// A slice is a list somebody remembers to extend. Here every arm below is
/// exhaustive over this enum, so a variant added later does not compile until
/// it has a name and an answer in each of the three MID spaces — and
/// [`Self::of_transport`] / [`Self::of_network`] / [`Self::of_scouting`] are
/// then a SECOND opinion
/// about which byte carries it, independent of the dispatchers' own arms.
/// `the_message_vocabulary_is_the_one_the_dispatchers_produce` is the joint: it
/// asks both walkers about all thirty-two values a 5-bit MID can take and holds
/// the answers against this type. A walker that learns a message this type does
/// not know fails there, which is the R2050 direction; a variant this type
/// knows that no walker produces fails there too.
///
/// ⚠ THE CHAIN IS NOT THE POPULATION. `next` makes a new variant a SOURCE of
/// the walk and never forces it to be a DESTINATION, so one nothing chains to
/// is simply not walked — R2183's measurement on [`FieldValue`], which stayed
/// green for a nine-variant type reporting eight words. What holds this walk to
/// the type is that byte-domain probe, which never consults the chain.
///
/// `Oam` carries BOTH MIDs — `T_MID_OAM` (0x00) and `N_MID_OAM` (0x1F) — which
/// is why the two accessors are separate `Option`s rather than one MID field.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MessageName {
    /// Transport OAM (`wire_const::T_MID_OAM`), and the network one.
    Oam,
    /// `wire_const::T_MID_INIT`.
    Init,
    /// `wire_const::T_MID_OPEN`.
    Open,
    /// `wire_const::T_MID_CLOSE`.
    Close,
    /// `wire_const::T_MID_KEEP_ALIVE`.
    KeepAlive,
    /// `wire_const::T_MID_FRAME`.
    Frame,
    /// `wire_const::T_MID_FRAGMENT`.
    Fragment,
    /// `wire_const::T_MID_JOIN`.
    Join,
    /// `wire_const::N_MID_INTEREST`.
    Interest,
    /// `wire_const::N_MID_RESPONSE_FINAL`.
    ResponseFinal,
    /// `wire_const::N_MID_RESPONSE`.
    Response,
    /// `wire_const::N_MID_REQUEST`.
    Request,
    /// `wire_const::N_MID_PUSH`.
    Push,
    /// `wire_const::N_MID_DECLARE`.
    Declare,
    /// `wire_const::S_MID_SCOUT`, in the SCOUTING space.
    Scout,
    /// `wire_const::S_MID_HELLO`, in the SCOUTING space.
    Hello,
}

impl MessageName {
    /// The first variant of the walk, so a caller can start one without naming
    /// a member.
    const FIRST: Self = Self::Oam;

    /// The word every rendering prints for this message.
    ///
    /// The dispatchers name their groups through this, so the tree, the field
    /// document's `carried` listing and the vocabulary a consumer is handed
    /// cannot spell one message three ways.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Oam => "Oam",
            Self::Init => "Init",
            Self::Open => "Open",
            Self::Close => "Close",
            Self::KeepAlive => "KeepAlive",
            Self::Frame => "Frame",
            Self::Fragment => "Fragment",
            Self::Join => "Join",
            Self::Interest => "Interest",
            Self::ResponseFinal => "ResponseFinal",
            Self::Response => "Response",
            Self::Request => "Request",
            Self::Push => "Push",
            Self::Declare => "Declare",
            Self::Scout => "Scout",
            Self::Hello => "Hello",
        }
    }

    /// The TRANSPORT MID that carries this message, or `None` for one the
    /// transport space does not carry — a batched record or a scouting message.
    ///
    /// Every arm names a `wire_const` constant rather than a literal byte: the
    /// binding is the compiler's, so a constant renamed or removed in
    /// `wz-codecs` fails this file rather than leaving a number behind that
    /// nothing joins to the wire spec.
    pub const fn transport_mid(self) -> Option<u8> {
        Some(match self {
            Self::Oam => wz_codecs::wire_const::T_MID_OAM,
            Self::Init => wz_codecs::wire_const::T_MID_INIT,
            Self::Open => wz_codecs::wire_const::T_MID_OPEN,
            Self::Close => wz_codecs::wire_const::T_MID_CLOSE,
            Self::KeepAlive => wz_codecs::wire_const::T_MID_KEEP_ALIVE,
            Self::Frame => wz_codecs::wire_const::T_MID_FRAME,
            Self::Fragment => wz_codecs::wire_const::T_MID_FRAGMENT,
            Self::Join => wz_codecs::wire_const::T_MID_JOIN,
            Self::Interest
            | Self::ResponseFinal
            | Self::Response
            | Self::Request
            | Self::Push
            | Self::Declare
            | Self::Scout
            | Self::Hello => return None,
        })
    }

    /// The NETWORK MID that carries this message inside a `Frame` batch, or
    /// `None` for one no batch carries.
    pub const fn network_mid(self) -> Option<u8> {
        Some(match self {
            Self::Oam => wz_codecs::wire_const::N_MID_OAM,
            Self::Interest => wz_codecs::wire_const::N_MID_INTEREST,
            Self::ResponseFinal => wz_codecs::wire_const::N_MID_RESPONSE_FINAL,
            Self::Response => wz_codecs::wire_const::N_MID_RESPONSE,
            Self::Request => wz_codecs::wire_const::N_MID_REQUEST,
            Self::Push => wz_codecs::wire_const::N_MID_PUSH,
            Self::Declare => wz_codecs::wire_const::N_MID_DECLARE,
            Self::Init
            | Self::Open
            | Self::Close
            | Self::KeepAlive
            | Self::Frame
            | Self::Fragment
            | Self::Join
            | Self::Scout
            | Self::Hello => return None,
        })
    }

    /// R2629 (open-debt item 744) — the SCOUTING MID that carries this message,
    /// or `None` for one that travels on a session.
    ///
    /// A third accessor rather than a flag on the other two: the scouting space
    /// reuses the transport space's numbers (`S_MID_SCOUT` and `T_MID_INIT` are
    /// both `0x01`), so a byte alone never names a message and the caller has
    /// to say which space it read the byte in.
    pub const fn scouting_mid(self) -> Option<u8> {
        Some(match self {
            Self::Scout => wz_codecs::wire_const::S_MID_SCOUT,
            Self::Hello => wz_codecs::wire_const::S_MID_HELLO,
            Self::Oam
            | Self::Init
            | Self::Open
            | Self::Close
            | Self::KeepAlive
            | Self::Frame
            | Self::Fragment
            | Self::Join
            | Self::Interest
            | Self::ResponseFinal
            | Self::Response
            | Self::Request
            | Self::Push
            | Self::Declare => return None,
        })
    }

    /// The next message in the walk, so [`Self::all`] visits every arm without
    /// a list. Exhaustive: a variant added later does not compile until it has
    /// a successor.
    const fn next(self) -> Option<Self> {
        Some(match self {
            Self::Oam => Self::Init,
            Self::Init => Self::Open,
            Self::Open => Self::Close,
            Self::Close => Self::KeepAlive,
            Self::KeepAlive => Self::Frame,
            Self::Frame => Self::Fragment,
            Self::Fragment => Self::Join,
            Self::Join => Self::Interest,
            Self::Interest => Self::ResponseFinal,
            Self::ResponseFinal => Self::Response,
            Self::Response => Self::Request,
            Self::Request => Self::Push,
            Self::Push => Self::Declare,
            Self::Declare => Self::Scout,
            Self::Scout => Self::Hello,
            Self::Hello => return None,
        })
    }

    /// Every message, walked.
    pub fn all() -> Vec<Self> {
        let mut out = Vec::new();
        let mut cursor = Some(Self::FIRST);
        while let Some(v) = cursor {
            out.push(v);
            cursor = v.next();
        }
        out
    }

    /// Every word [`Self::name`] can return, in walk order.
    ///
    /// The population `wz-capture`'s `doc_revision` declares the
    /// `fields.message` family from.
    pub fn names() -> Vec<&'static str> {
        Self::all().iter().map(|m| m.name()).collect()
    }

    /// Which message a TRANSPORT MID carries, or `None` for a byte this build
    /// does not name.
    ///
    /// Derived from [`Self::transport_mid`] rather than written as a second
    /// table, so the two directions cannot disagree.
    pub fn of_transport(mid: u8) -> Option<Self> {
        Self::all()
            .into_iter()
            .find(|m| m.transport_mid() == Some(mid))
    }

    /// Which message a NETWORK MID carries, or `None` for a byte this build
    /// does not name.
    pub fn of_network(mid: u8) -> Option<Self> {
        Self::all()
            .into_iter()
            .find(|m| m.network_mid() == Some(mid))
    }

    /// R2629 (open-debt item 744) — which message a SCOUTING MID carries, or
    /// `None` for a byte this build does not name in that space.
    pub fn of_scouting(mid: u8) -> Option<Self> {
        Self::all()
            .into_iter()
            .find(|m| m.scouting_mid() == Some(mid))
    }

    /// The message this WORD names, or `None` for a word that is not one.
    ///
    /// Allocation-free, because the caller is a tree walk asking it per node.
    pub fn named(word: &str) -> Option<Self> {
        let mut cursor = Some(Self::FIRST);
        while let Some(v) = cursor {
            if v.name() == word {
                return Some(v);
            }
            cursor = v.next();
        }
        None
    }
}

/// Every BODY a network message carries, as ONE closed vocabulary joined to
/// the tree.
///
/// A network message is an envelope around a body: a `Push` around a `put` or a
/// `del`, a `Declare` around one of nine declarations, a `Request` around a
/// `query` (or a `put`/`del`), a `Response` around a `reply` or an `err`. The
/// walkers name the body's branch of the tree through this type, and
/// [`Field::body`] reads the name back off the tree, so the branch a walker
/// builds, the word a document prints and the vocabulary a consumer is handed
/// cannot spell one body three ways. It is [`MessageName`]'s rule for the level
/// below.
///
/// The word is the BRANCH's name and nothing finer. A `Response` names `reply`,
/// and the `put` or `del` that reply carries is a branch of the `reply` branch,
/// not a second answer here.
///
/// # What is not a body
///
/// The other direct branches of a message (`keyexpr`, `extensions`, an
/// `Interest`'s restriction `body`) are not bodies: none of them carries the
/// message's own MID, and [`Field::body`] is defined by that. An `Interest` has
/// no body in this sense, and neither has any transport message.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BodyName {
    /// A `MsgPut` (zenoh MID 0x01), carried by a `Push`, a `Request` or a `Reply`.
    Put,
    /// A `MsgDel` (zenoh MID 0x02), carried by a `Push`, a `Request` or a `Reply`.
    Del,
    /// A `Query` (zenoh MID 0x03), carried by a `Request`.
    Query,
    /// A `Reply` (zenoh MID 0x04), carried by a `Response`.
    Reply,
    /// An `Err` (zenoh MID 0x05), carried by a `Response`.
    Err,
    /// `DeclareKeyExpr`, carried by a `Declare`.
    DeclKexpr,
    /// `UndeclareKeyExpr`, carried by a `Declare`.
    UndeclKexpr,
    /// `DeclareSubscriber`, carried by a `Declare`.
    DeclSubscriber,
    /// `UndeclareSubscriber`, carried by a `Declare`.
    UndeclSubscriber,
    /// `DeclareQueryable`, carried by a `Declare`.
    DeclQueryable,
    /// `UndeclareQueryable`, carried by a `Declare`.
    UndeclQueryable,
    /// `DeclareToken`, carried by a `Declare`.
    DeclToken,
    /// `UndeclareToken`, carried by a `Declare`.
    UndeclToken,
    /// `DeclareFinal`, carried by a `Declare`: a lone header byte, and the one
    /// declaration that names no key.
    DeclFinal,
}

impl BodyName {
    /// The first variant of the walk, so a caller can start one without naming
    /// a member.
    const FIRST: Self = Self::Put;

    /// The word the tree's branch, the field document and the declared
    /// vocabulary all print for this body.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Put => "put",
            Self::Del => "del",
            Self::Query => "query",
            Self::Reply => "reply",
            Self::Err => "err",
            Self::DeclKexpr => "decl_kexpr",
            Self::UndeclKexpr => "undecl_kexpr",
            Self::DeclSubscriber => "decl_subscriber",
            Self::UndeclSubscriber => "undecl_subscriber",
            Self::DeclQueryable => "decl_queryable",
            Self::UndeclQueryable => "undecl_queryable",
            Self::DeclToken => "decl_token",
            Self::UndeclToken => "undecl_token",
            Self::DeclFinal => "decl_final",
        }
    }

    /// The next body in the walk, so [`Self::all`] visits every arm without a
    /// list. Exhaustive: a variant added later does not compile until it has a
    /// successor.
    const fn next(self) -> Option<Self> {
        Some(match self {
            Self::Put => Self::Del,
            Self::Del => Self::Query,
            Self::Query => Self::Reply,
            Self::Reply => Self::Err,
            Self::Err => Self::DeclKexpr,
            Self::DeclKexpr => Self::UndeclKexpr,
            Self::UndeclKexpr => Self::DeclSubscriber,
            Self::DeclSubscriber => Self::UndeclSubscriber,
            Self::UndeclSubscriber => Self::DeclQueryable,
            Self::DeclQueryable => Self::UndeclQueryable,
            Self::UndeclQueryable => Self::DeclToken,
            Self::DeclToken => Self::UndeclToken,
            Self::UndeclToken => Self::DeclFinal,
            Self::DeclFinal => return None,
        })
    }

    /// Every body, walked.
    pub fn all() -> Vec<Self> {
        let mut out = Vec::new();
        let mut cursor = Some(Self::FIRST);
        while let Some(v) = cursor {
            out.push(v);
            cursor = v.next();
        }
        out
    }

    /// Every word [`Self::name`] can return, in walk order.
    ///
    /// The population `wz-capture`'s `doc_revision` declares the `fields.body`
    /// family from.
    pub fn names() -> Vec<&'static str> {
        Self::all().iter().map(|b| b.name()).collect()
    }

    /// The body this WORD names, or `None` for a word that is not one.
    ///
    /// Allocation-free, because the caller is a tree walk asking it per branch.
    pub fn named(word: &str) -> Option<Self> {
        let mut cursor = Some(Self::FIRST);
        while let Some(v) = cursor {
            if v.name() == word {
                return Some(v);
            }
            cursor = v.next();
        }
        None
    }
}

impl Field {
    /// The body this network message carries: the direct branch of this node
    /// that carries the message's OWN `mid`, named through [`BodyName`]. `None`
    /// for a node with no such branch.
    ///
    /// Every body walker opens with its header byte and records the MID under it
    /// (`mid`), and nothing else a message nests does: the key expression, the
    /// extension chain and an `Interest`'s restriction are branches too, and none
    /// of them has a `mid`. So the rule is the tree's own shape and not a list of
    /// which messages carry which bodies, and a message with no body (a `Frame`,
    /// a `ResponseFinal`, an `Interest`) answers `None` without being named.
    ///
    /// ⚠ A branch that carries a `mid` and whose name is not a [`BodyName`] also
    /// answers `None`. That cannot happen while the walkers name their bodies
    /// through the type, and a test over every body the codecs can build holds
    /// it there.
    pub fn body(&self) -> Option<BodyName> {
        self.body_field()
            .and_then(|branch| BodyName::named(&branch.name))
    }

    /// The branch [`Self::body`] names: the body node itself, for a reader that
    /// wants what the body holds and not only which body it is. The same rule,
    /// so the two never disagree about which branch is the body; `None` where
    /// that answers `None` for want of a branch with a `mid`.
    pub fn body_field(&self) -> Option<&Field> {
        let FieldValue::Nested(children) = &self.value else {
            return None;
        };
        children.iter().find(|branch| {
            matches!(
                &branch.value,
                FieldValue::Nested(inner) if inner.iter().any(|f| f.name == "mid")
            )
        })
    }
}

pub fn walk_network_record(c: &mut SpanCursor<'_>) -> Result<Option<Field>, CodecError> {
    use wz_codecs::wire_const;
    let mid = c.peek_u8()? & 0x1F;
    // R2223 (item 573) — the WORD comes from `MessageName`, once per arm, on
    // `push_json`'s rule about `kind`: seven arms each spelling their own
    // literal is seven places for the emitted name to differ from the
    // vocabulary a consumer is handed. The mid → arm map here and
    // `MessageName::of_network` stay SEPARATE opinions on purpose — deriving
    // one from the other would make
    // `the_message_vocabulary_is_the_one_the_dispatchers_produce` compare a
    // table with itself.
    let f = match mid {
        wire_const::N_MID_PUSH => c.nested(MessageName::Push.name(), walk_push)?,
        wire_const::N_MID_REQUEST => c.nested(MessageName::Request.name(), walk_request)?,
        wire_const::N_MID_RESPONSE => c.nested(MessageName::Response.name(), walk_response)?,
        wire_const::N_MID_RESPONSE_FINAL => {
            c.nested(MessageName::ResponseFinal.name(), walk_response_final)?
        }
        wire_const::N_MID_INTEREST => c.nested(MessageName::Interest.name(), walk_interest)?,
        wire_const::N_MID_DECLARE => c.nested(MessageName::Declare.name(), walk_declare)?,
        wire_const::N_MID_OAM => c.nested(MessageName::Oam.name(), walk_oam)?,
        _ => return Ok(None),
    };
    Ok(Some(f))
}

/// What the HEAD of a batch says about its first network message, read from
/// bytes that may stop anywhere after it: the bytes of a fragment chain that
/// never completed are the head of a batch and nothing more, and
/// [`dissect_batch`] gives up a record it cannot walk to its end.
///
/// `message` is the first byte's network MID, named, or `None` for a MID that
/// names no network message. `keyexpr` is the key expression a `Push`, a
/// `Request` or a `Response` names right after its header (a `Request` and a
/// `Response` after their request id), as the wire wrote it, when the bytes
/// reach the end of it; `None` for every other message and for bytes that stop
/// inside it. Nothing after the key is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchHead {
    /// The first message's name.
    pub message: Option<MessageName>,
    /// The key expression it names, as written.
    pub keyexpr: Option<HeadKeyexpr>,
}

/// A key expression as a message head wrote it: the id, the table the `M` bit
/// named (1 the sender's, 0 the receiver's), and the suffix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeadKeyexpr {
    /// The numeric id, `0` when the key is written out in full.
    pub id: u64,
    /// The `M` bit.
    pub mapping: u8,
    /// The suffix, when the `N` flag said there is one.
    pub suffix: Option<String>,
}

/// Read [`BatchHead`] off `payload`; `None` for no bytes.
pub fn batch_head(payload: &[u8]) -> Option<BatchHead> {
    let first = *payload.first()?;
    let message = MessageName::of_network(first & 0x1F);
    let keyexpr = match message {
        Some(MessageName::Push) => head_keyexpr(payload, false).ok(),
        Some(MessageName::Request | MessageName::Response) => head_keyexpr(payload, true).ok(),
        _ => None,
    };
    Some(BatchHead { message, keyexpr })
}

/// The key expression right after a message's header, and after its request id
/// when `with_request_id`, read by the walker every field tree uses.
fn head_keyexpr(payload: &[u8], with_request_id: bool) -> Result<HeadKeyexpr, CodecError> {
    let mut c = SpanCursor::with_base(payload, 0);
    let (header, _) = c.u8("header")?;
    if with_request_id {
        c.vle_u32("rid")?;
    }
    let (n, m) = ((header >> 5) & 0x1, (header >> 6) & 0x1);
    let mut key = HeadKeyexpr {
        id: 0,
        mapping: m,
        suffix: None,
    };
    for part in walk_wireexpr(&mut c, n, Some(m))? {
        match (part.name.as_ref(), &part.value) {
            ("id", FieldValue::Uint(id)) => key.id = *id,
            ("suffix", FieldValue::Text(text)) => key.suffix = Some(String::from(&**text)),
            _ => {}
        }
    }
    Ok(key)
}

/// Dissect a `Frame.payload` batch BEST-EFFORT: keep every record that walks
/// and report where the walk stopped.
///
/// The observer contract, mirroring
/// [`crate::network_message::parse_frame_payload_best_effort`]: a record this
/// build cannot read does not invalidate the ones before it. Never returns
/// `Err`; an empty payload is an empty, complete dissection.
pub fn dissect_batch(payload: &[u8], base: usize) -> BatchDissection {
    dissect_records(SpanCursor::with_base(payload, base), false).0
}

/// [`dissect_batch`] of a payload held by its front. It halts where the front
/// ends unless what runs past it is the last record's payload, and says of a
/// halt what the whole payload might not: a caller whose answer has one reads
/// the whole.
pub fn dissect_batch_front(payload: crate::unit_front::Front<'_>, base: usize) -> BatchDissection {
    dissect_records(SpanCursor::over(payload, base), false).0
}

/// The records from `c` on, and how many bytes they and a halted remainder
/// take: all that is left, or, with `ends_at_transport`, the bytes before the
/// batch's next transport message.
///
/// A `Frame`'s payload is read as the tail of its unit. A sender puts a message
/// of the other reliability into an open batch behind a second `Frame` header;
/// that header ends this `Frame`, and is no record of it nor a remainder, as
/// [`crate::network_message::BatchParse::next_message_at`] says for the decoder.
fn dissect_records(mut c: SpanCursor<'_>, ends_at_transport: bool) -> (BatchDissection, usize) {
    let base = c.offset();
    let whole = c.remaining();
    let mut records = Vec::new();
    let mut halt = None;
    let mut covered = whole;
    while c.remaining() > 0 {
        let offset = c.offset();
        if ends_at_transport
            && c.peek_u8()
                .is_ok_and(|b| crate::network_message::is_transport_mid(b & 0x1F))
        {
            covered = offset.saturating_sub(base);
            break;
        }
        match walk_network_record(&mut c) {
            Ok(Some(f)) => records.push(f),
            Ok(None) => {
                let mid = match c.peek_u8() {
                    Ok(b) => b & 0x1F,
                    Err(error) => {
                        halt = Some(DissectHalt::Error { offset, error });
                        break;
                    }
                };
                halt = Some(DissectHalt::UnknownMid { mid, offset });
                break;
            }
            Err(error) => {
                halt = Some(DissectHalt::Error { offset, error });
                break;
            }
        }
    }
    let unparsed_bytes = match halt {
        Some(DissectHalt::UnknownMid { offset, .. }) | Some(DissectHalt::Error { offset, .. }) => {
            base.saturating_add(whole).saturating_sub(offset)
        }
        None => 0,
    };
    (
        BatchDissection {
            records,
            halt,
            unparsed_bytes,
        },
        covered,
    )
}

/// Dissect ONE transport message — the shape [`crate::inbound::parse_inbound`]
/// consumes: a header byte carrying `(flags << 5) | mid`, the per-MID body,
/// and the Z-gated ext chain.
///
/// A `Frame`'s payload is descended into as a batch, because a frame's whole
/// point is the records it carries. A `Fragment`'s is NOT: its payload is a
/// slice of a message the reassembler has not yet completed, and walking it
/// would produce field spans for a record that does not begin there.
/// Which extension vocabulary a TRANSPORT message's chain is read against.
///
/// The transport space is where the carrier matters most, because the same id
/// is a different extension in nearly every message: `0x2` is `Shm` on `Init`
/// (a `ZBuf`), `Shm` on `Open` (a `Z64`), `Shm` on `Join` (a mandatory `ZBuf`)
/// and `First` on a `Fragment` (a `Unit`). One context-free table would have to
/// pick one and be wrong three times.
///
/// `0x00` is upstream's transport OAM (`transport/mod.rs` `id::OAM`), mapped
/// here even though this build's dispatch has no arm for that mid yet — the
/// vocabulary is a property of the wire, not of how far the dispatch has got,
/// and a mapping that waited for the arm would be a second place to forget.
///
/// An unrecognised mid gets [`ExtCarrier::TransportPlain`](crate::ext_name::ExtCarrier::TransportPlain),
/// whose row set is empty, so its entries are id-and-encoding only. That is the
/// honest answer: this build does not know what message it is looking at, so it
/// cannot know what its extensions are called.
fn transport_carrier(mid: u8) -> crate::ext_name::ExtCarrier {
    use crate::ext_name::ExtCarrier;
    use wz_codecs::wire_const;
    match mid {
        0x00 => ExtCarrier::TransportOam,
        wire_const::T_MID_INIT => ExtCarrier::Init,
        wire_const::T_MID_OPEN => ExtCarrier::Open,
        wire_const::T_MID_JOIN => ExtCarrier::Join,
        wire_const::T_MID_FRAME => ExtCarrier::Frame,
        wire_const::T_MID_FRAGMENT => ExtCarrier::Fragment,
        // `Close` and `KeepAlive` declare no extension upstream, and so does
        // anything this build does not recognise.
        _ => ExtCarrier::TransportPlain,
    }
}

/// The word upstream spells for one 2-bit resolution code.
///
/// R2270 (open-debt item 576). `sn_res` is a single byte holding TWO
/// independent resolutions, and the reader was handed the byte and nothing
/// else -- `10` is not a value a person reads. Upstream's own vocabulary is
/// `Bits { U8 = 0b00, U16 = 0b01, U32 = 0b10, U64 = 0b11 }` with the strings
/// `"8bit" / "16bit" / "32bit" / "64bit"` already written next to it
/// (`zenoh-protocol`, `src/core/resolution.rs`), so nothing here invents a
/// spelling.
///
/// ⛔ TOTAL over two bits by construction: four codes, four words, and the last
/// arm is `_` rather than `0b11` precisely so there is no unclassified case to
/// fall through to. Upstream transmutes the same two bits straight into `Bits`,
/// which is the same totality claim written as an unsafe cast. A `label` and
/// not a `bits` child because the codes are in bijection with the words, so the
/// human-readable form loses nothing -- and `bits` children would have repeated
/// the complaint this closes, `0..3` being no more readable than `10`.
fn sn_res_word(code: u8) -> &'static str {
    let [bits8, bits16, bits32, bits64] = SN_RES_WORDS;
    match code & 0b11 {
        0 => bits8,
        1 => bits16,
        2 => bits32,
        _ => bits64,
    }
}

/// The resolution words, indexed by the two-bit code, written once: the walker
/// reads them and [`crate::dissect_schema`] declares them.
pub(crate) const SN_RES_WORDS: [&str; 4] = ["8bit", "16bit", "32bit", "64bit"];

/// The body INIT and JOIN both carry behind the `S` flag: `sn_res`, the two
/// resolutions it codes, then a little-endian `batch_size`.
///
/// R2270 (item 576) -- ONE function because the two call sites were duplicated
/// byte for byte, and the sharpest half of that item is that fixing INIT alone
/// leaves JOIN an opaque number and makes the reader's guarantee ASYMMETRIC.
/// Sharing the emitter makes the asymmetry unrepresentable rather than merely
/// avoided once.
///
/// The raw `sn_res` field is KEPT. The children alias its span, the way
/// `whatami` and `zid_len` alias `cbyte`'s, so nothing about where the bytes
/// came from is restated or lost.
fn sn_res_and_batch(c: &mut SpanCursor<'_>) -> Result<alloc::vec::Vec<Field>, CodecError> {
    let (sn_res, sn_res_field) = c.u8("sn_res")?;
    let carrier = sn_res_field.span;
    let (_, batch) = c.u16_le("batch_size")?;
    Ok(alloc::vec![
        sn_res_field,
        // Both children ALWAYS, whatever the byte holds. Code `0b00` is `8bit`,
        // a resolution a sender really chooses and not an absence, so emitting
        // only the non-zero ones would make "the sender chose 8-bit"
        // indistinguishable from "this capture did not carry the field". The
        // second thing is already said, and said better: when `S` is clear
        // there is no `sn_res` field at all.
        label("sn_res_frame_sn", carrier, sn_res_word(sn_res)),
        label("sn_res_request_id", carrier, sn_res_word(sn_res >> 2)),
        batch,
    ])
}

pub fn dissect_transport_message(bytes: &[u8], base: usize) -> Result<Field, CodecError> {
    walk_transport_message(SpanCursor::with_base(bytes, base))
}

/// [`dissect_transport_message`] of a message held by its front. A tree it
/// answers is the whole message's, but for the bytes of one payload that ends
/// it ([`SpanCursor::content`]). Refused where anything else runs past the
/// front, and the caller then reads the whole.
pub fn dissect_transport_front(
    message: crate::unit_front::Front<'_>,
    base: usize,
) -> Result<Field, CodecError> {
    walk_transport_message(SpanCursor::over(message, base))
}

fn walk_transport_message(mut c: SpanCursor<'_>) -> Result<Field, CodecError> {
    use wz_codecs::wire_const;
    let start = c.offset();
    let (header, header_field) = c.u8("header")?;
    let carrier = header_field.span;
    let mid = header & 0x1F;
    let has_ext = (header & 0x80) != 0;
    let mut out = alloc::vec![
        header_field,
        bits("mid", carrier, mid as u64),
        flag("z", carrier, has_ext),
    ];
    // WHERE the ext chain sits is a per-MID property of the wire, and the arms
    // below disagree about it: FRAME, FRAGMENT and OAM write theirs BEFORE the
    // body, every other MID after it. Each arm that reads its own chain says so
    // HERE, rather than the trailing walk carrying a list of MIDs to skip — a
    // list is a second place to remember, and the arm that forgets to join it
    // walks its chain twice.
    let mut chain_walked = false;
    let name = match mid {
        wire_const::T_MID_OAM => {
            // The body's encoding lives in header bits 5..6, exactly as an
            // ExtEntry's does: upstream reads `header & iext::ENC_MASK`
            // (`zenoh-codec/src/transport/oam.rs`), the same two bits every
            // other transport MID spends on flags.
            let enc = (header & wire_const::FLAG_T_OAM_ENC) >> 5;
            out.push(bits("encoding", carrier, enc as u64));
            // `OamId` is a `u16` upstream and upstream reaches it by
            // TRUNCATION, not by refusal (`oam_id_from_wire`). R311y878 read
            // it with the refusing `vle_u16` on the belief that a wide zint is
            // a message zenoh rejects; `uint_impl!(u16)` says otherwise, and
            // the belief cost the whole message rather than one field.
            let (_, id) = c.vle_u16_truncated("id")?;
            out.push(id);
            if has_ext {
                out.push(c.nested("extensions", |c| {
                    walk_ext_chain_z(c, transport_carrier(mid))
                })?);
                chain_walked = true;
            }
            match enc {
                // Unit — no body bytes at all.
                0 => {}
                1 => {
                    let (_, f) = c.vle_u64("value")?;
                    out.push(f);
                }
                2 => {
                    let (n, len) = c.vle_u64("value_len")?;
                    out.push(len);
                    out.push(c.bytes("value", n as usize)?);
                }
                // The reserved 0b11, which upstream refuses outright. The
                // remainder becomes an opaque `body` rather than being left
                // unread — the same answer the `_` MID arm below gives, and
                // for the same reason: no capture byte may go unaccounted
                // for, and the encoding bits are already on the tree so a
                // reader can see WHY it is opaque.
                _ => out.push(c.tail("body")?),
            }
            MessageName::Oam.name()
        }
        wire_const::T_MID_INIT => {
            out.push(flag("a", carrier, (header & 0x20) != 0));
            out.push(flag("s", carrier, (header & 0x40) != 0));
            let (_, version) = c.u8("version")?;
            out.push(version);
            let (cbyte, cbyte_field) = c.u8("cbyte")?;
            let cb_span = cbyte_field.span;
            out.push(cbyte_field);
            out.push(bits("whatami", cb_span, (cbyte & 0x03) as u64));
            out.extend(whatami_name(cb_span, WhatAmI::from_wire(cbyte)));
            out.push(bits(
                "zid_len",
                cb_span,
                (((cbyte >> 4) & 0xF).saturating_add(1)) as u64,
            ));
            out.push(c.zid("zid", (((cbyte >> 4) & 0xF) as usize).saturating_add(1))?);
            if (header & 0x40) != 0 {
                out.extend(sn_res_and_batch(&mut c)?);
            }
            if (header & 0x20) != 0 {
                let (n, len) = c.vle_u64("cookie_len")?;
                out.push(len);
                out.push(c.bytes("cookie", n as usize)?);
            }
            MessageName::Init.name()
        }
        wire_const::T_MID_OPEN => {
            out.push(flag("a", carrier, (header & 0x20) != 0));
            out.push(flag("t", carrier, (header & 0x40) != 0));
            let (_, lease) = c.vle_u64("lease")?;
            out.push(lease);
            let (_, isn) = c.vle_u64("initial_sn")?;
            out.push(isn);
            // OPEN's cookie rides the SYN (A clear), not the ACK — the
            // generated codec's gate is `(a & 1) == 0`, inverted from INIT's.
            if (header & 0x20) == 0 {
                let (n, len) = c.vle_u64("cookie_len")?;
                out.push(len);
                out.push(c.bytes("cookie", n as usize)?);
            }
            MessageName::Open.name()
        }
        wire_const::T_MID_CLOSE => {
            // R311y839 — the SCOPE flag, rendered for the same reason JOIN's
            // `t`/`s` and FRAME's `r` are: it is a header bit a reader has to act
            // on. zenoh's receiver branches `delete()` vs `del_link(link)` on it
            // (`io/zenoh-transport/src/unicast/universal/rx.rs:60-73`), so a
            // capture that shows only `reason` cannot tell a session teardown from
            // one link of an aggregate going away.
            out.push(flag("s", carrier, (header & 0x20) != 0));
            let (_, reason) = c.u8("reason")?;
            out.push(reason);
            MessageName::Close.name()
        }
        wire_const::T_MID_KEEP_ALIVE => MessageName::KeepAlive.name(),
        wire_const::T_MID_JOIN => {
            out.push(flag("t", carrier, (header & 0x20) != 0));
            out.push(flag("s", carrier, (header & 0x40) != 0));
            let (_, version) = c.u8("version")?;
            out.push(version);
            let (cbyte, cbyte_field) = c.u8("cbyte")?;
            let cb_span = cbyte_field.span;
            out.push(cbyte_field);
            out.push(bits("whatami", cb_span, (cbyte & 0x03) as u64));
            out.extend(whatami_name(cb_span, WhatAmI::from_wire(cbyte)));
            out.push(bits(
                "zid_len",
                cb_span,
                (((cbyte >> 4) & 0xF).saturating_add(1)) as u64,
            ));
            out.push(c.zid("zid", (((cbyte >> 4) & 0xF) as usize).saturating_add(1))?);
            if (header & 0x40) != 0 {
                out.extend(sn_res_and_batch(&mut c)?);
            }
            let (_, lease) = c.vle_u64("lease")?;
            out.push(lease);
            let (_, r) = c.vle_u64("next_sn_reliable")?;
            out.push(r);
            let (_, b) = c.vle_u64("next_sn_best_effort")?;
            out.push(b);
            MessageName::Join.name()
        }
        wire_const::T_MID_FRAME | wire_const::T_MID_FRAGMENT => {
            out.push(flag("r", carrier, (header & 0x20) != 0));
            if mid == wire_const::T_MID_FRAGMENT {
                out.push(flag("m", carrier, (header & 0x40) != 0));
            }
            let (_, sn) = c.vle_u64("sn")?;
            out.push(sn);
            if has_ext {
                out.push(c.nested("extensions", |c| {
                    walk_ext_chain_z(c, transport_carrier(mid))
                })?);
                chain_walked = true;
            }
            if mid == wire_const::T_MID_FRAME {
                let payload_start = c.offset();
                // The payload is the tail of the unit up to the batch's next
                // transport message, which is not this Frame's to dissect.
                let (batch, covered) = dissect_records(c.clone(), true);
                // A batch that halted keeps its walked records AND the raw
                // remainder, so no capture byte goes unaccounted for.
                let mut children = batch.records;
                c.skip(covered.saturating_sub(batch.unparsed_bytes))?;
                if batch.unparsed_bytes > 0 {
                    children.push(
                        c.bytes(crate::dissect_schema::BATCH_REMAINDER, batch.unparsed_bytes)?,
                    );
                }
                out.push(group("payload", payload_start, c.offset(), children));
            } else {
                out.push(c.content("payload", c.remaining())?);
            }
            if mid == wire_const::T_MID_FRAME {
                MessageName::Frame.name()
            } else {
                MessageName::Fragment.name()
            }
        }
        _ => {
            out.push(c.tail("body")?);
            "Unknown"
        }
    };
    // The transport ext chain trails the body of every MID whose arm did not
    // already read it — see `chain_walked` above.
    if has_ext && !chain_walked {
        out.push(c.nested("extensions", |c| {
            walk_ext_chain_z(c, transport_carrier(mid))
        })?);
    }
    Ok(group(name, start, c.offset(), out))
}

/// Read ONE bare network message: the first byte is a network header and no
/// `Frame` envelope stands around it.
///
/// This is the reader a lowlatency session's data messages go through. It is
/// ONE function for both consumers: the field document's rows (`wz-capture`'s
/// `MidSpace::Network`) and [`dissect_message`], so a message cannot read one
/// way in a session's document and another when a caller hands it over by
/// itself.
///
/// `Ok(None)` is [`walk_network_record`]'s "not a network MID of mine" and is
/// not an error, on the rule that function states. A message that walks and
/// leaves bytes behind is [`MessageReadError::TrailingBytes`]: the session
/// reader hands a lowlatency unit over whole as ONE message, so a remainder
/// means the span was not one message, and rendering the prefix as a message
/// while dropping the tail is the confident-wrong-answer failure again.
///
/// Upstream's sender writes one message per unit
/// (`io/zenoh-transport/src/unicast/lowlatency/link.rs` @ `send_with_link(`), so
/// the remainder does not arise from a conforming peer, although its receiver
/// would read several out of one unit
/// (`io/zenoh-transport/src/unicast/lowlatency/rx.rs` @ `while reader.can_read() {`).
/// Splitting a unit into messages is the session reader's decision and is not
/// made here: a second splitter would be a second opinion about where one
/// message ends.
pub fn dissect_network_message(
    bytes: &[u8],
    base: usize,
) -> Result<Option<Field>, MessageReadError> {
    walk_network_message(SpanCursor::with_base(bytes, base))
}

/// [`dissect_network_message`] of a message held by its front, as
/// [`dissect_transport_front`] reads one.
pub fn dissect_network_front(
    message: crate::unit_front::Front<'_>,
    base: usize,
) -> Result<Option<Field>, MessageReadError> {
    walk_network_message(SpanCursor::over(message, base))
}

fn walk_network_message(mut cursor: SpanCursor<'_>) -> Result<Option<Field>, MessageReadError> {
    let field = walk_network_record(&mut cursor).map_err(MessageReadError::Codec)?;
    if field.is_some() && cursor.remaining() != 0 {
        return Err(MessageReadError::TrailingBytes {
            remaining: cursor.remaining(),
        });
    }
    Ok(field)
}

/// Why [`dissect_network_message`] or [`dissect_message`] declined bytes.
///
/// `non_exhaustive` so a refusal learned later is an addition and not a break.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MessageReadError {
    /// The walk itself failed: the bytes end inside a field, a length does not
    /// fit, and so on. The same error [`dissect_transport_message`] returns.
    Codec(CodecError),
    /// A bare network message walked to its end with `remaining` bytes left
    /// over.
    TrailingBytes {
        /// How many bytes follow the message.
        remaining: usize,
    },
    /// The vocabulary names this MID as a network message and the network
    /// walker declined it. The two are held to the same MID set by
    /// `the_message_vocabulary_is_the_one_the_dispatchers_produce`, so this is
    /// the answer for a build where they have come apart, given instead of the
    /// transport reading, which for these bytes would be the wrong one.
    NetworkMidNotWalked {
        /// The 5-bit MID.
        mid: u8,
    },
}

/// What a reader that is handed ONE message, with no stream or batch around
/// it, is told about the session the message came out of.
///
/// # Why a message needs this at all
///
/// A session's field document reads a message in the light of its framing: on
/// a lowlatency link there is no `Frame`, so the unit's first byte is a
/// network header, and the same byte read as a transport header is a MID the
/// transport space does not name (`Unknown`). Upstream's lowlatency reader
/// dispatches on the first byte this way, `KEEP_ALIVE` and `CLOSE` as
/// transport messages and everything else as a network message
/// (`commons/zenoh-codec/src/transport/mod.rs` @ `id::KEEP_ALIVE => TransportBodyLowLatency::KeepAlive(codec.read(&mut *reader)?),`).
/// [`dissect_transport_message`] has no session and so cannot make that
/// choice; this is how a caller who holds the session's facts gives them.
///
/// # Only what changes how a MESSAGE reads is here
///
/// `compression` wraps a whole BATCH (a one-byte batch header, then lz4), and
/// what a message reader is handed has already been taken out of its batch.
/// `qos`, `patch` and the sizes judge a message; none of them changes which
/// bytes belong to which field. Adding one here would claim an effect it does
/// not have, so a capability enters this type when reading starts to depend on
/// it and not before.
///
/// `Default` is the context-free reading: nothing is known.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MessageContext {
    /// Whether the session carries its post-handshake messages bare.
    ///
    /// `Some(true)`: LowLatency was negotiated, so a message whose first byte
    /// is a network MID is read as a network message. `Some(false)`: it was
    /// negotiated away. `None`: not known (no Init pair was seen, or the
    /// caller does not say). The last two read exactly as
    /// [`dissect_transport_message`] does, which is the only reading that does
    /// not claim a fact the caller did not give.
    pub lowlatency: Option<bool>,
}

/// Read ONE message in the light of its session's [`MessageContext`].
///
/// With no lowlatency the answer is [`dissect_transport_message`]'s, byte for
/// byte. With it, a first byte in the NETWORK MID space is read by
/// [`dissect_network_message`] and every other first byte by the transport
/// reader, which is how `Init`, `Open`, `Close` and `KeepAlive` stay readable
/// from the same context as the data.
///
/// # Why the MID alone decides, and not the position in the session
///
/// The session fold asks more: a direction reads bare only after its OWN
/// `Open`, and the question is asked per direction. A single message carries
/// neither, and the context a caller holds is the flow's value at the END of
/// the capture. What makes the MID enough is that the two spaces do not
/// overlap. Transport MIDs are `0x00..=0x07` and network ones `0x19..=0x1F`,
/// and upstream marks it as load-bearing
/// (`commons/zenoh-protocol/src/transport/mod.rs` @ `// WARNING: it's crucial that these IDs do NOT collide with the IDs`),
/// so on a lowlatency session a first byte in one space cannot be a message of
/// the other. Messages the session would read the same way in both places
/// agree byte for byte, and the cross-check test holds that against a real
/// session's document.
///
/// # Where this deliberately differs from the fold
///
/// A first byte in NEITHER space (`0x08..=0x18`), or a transport MID that no
/// lowlatency link carries after its handshake (`Frame`, `Fragment`, `Join`,
/// `Oam`), is read by the transport reader here. The fold, which knows the
/// message came after the direction's `Open`, declines such a row. Here there
/// is no `Open` to be after, and the transport reading is the one the
/// context-free door gives for the same bytes.
pub fn dissect_message(
    bytes: &[u8],
    base: usize,
    context: MessageContext,
) -> Result<Field, MessageReadError> {
    if context.lowlatency == Some(true) {
        if let Some(mid) = bytes.first().map(|b| b & 0x1F) {
            if MessageName::of_network(mid).is_some() {
                return dissect_network_message(bytes, base)?
                    .ok_or(MessageReadError::NetworkMidNotWalked { mid });
            }
        }
    }
    dissect_transport_message(bytes, base).map_err(MessageReadError::Codec)
}

#[cfg(test)]
mod message_context_tests {
    use super::*;
    use crate::passive::{Direction, FlowContext, PassiveSession};

    const LEAN: MessageContext = MessageContext {
        lowlatency: Some(true),
    };

    /// The context of a session that really negotiated LowLatency, read off the
    /// fold after it was driven through the handshake: `FlowContext`'s
    /// capability cells are private to the fold, and the context a caller holds
    /// is the one the fold produced, so the test builds no other kind.
    ///
    /// Both Inits offer LowLatency (extension id 5, a unit); with `opened` the
    /// two Opens follow, which is what puts each direction on the bare framing.
    /// The wire bytes are laid out from the transport layout: an Init is a
    /// header, a version, a one-byte-zid `cbyte` and the extension chain, an
    /// InitAck adds an empty cookie, an Open is a header, a lease and an initial
    /// sequence number.
    fn session_context(opened: bool) -> FlowContext {
        let framed = |body: &[u8]| {
            let mut wire = (body.len() as u16).to_le_bytes().to_vec();
            wire.extend_from_slice(body);
            wire
        };
        let mut session = PassiveSession::new();
        session.push(Direction::A, &framed(&[0x81, 9, 2, 1, 0x05]));
        session.push(Direction::B, &framed(&[0xA1, 9, 2, 2, 0, 0x05]));
        let mut order = alloc::vec![Direction::A, Direction::B];
        if opened {
            session.push(Direction::A, &framed(&[0x02, 10, 0, 0]));
            session.push(Direction::B, &framed(&[0x22, 10, 0]));
            order.extend([Direction::A, Direction::B]);
        }
        for direction in order {
            session
                .next_frame(direction)
                .expect("a handshake frame the fixture wrote");
        }
        let context = session.context();
        assert_eq!(context.lowlatency(), Some(true), "both Inits offered it");
        assert_eq!(
            context.lowlatency_active(Direction::A) && context.lowlatency_active(Direction::B),
            opened,
            "bare framing is in force once, and only once, both Opens went by"
        );
        context
    }

    /// 64 bytes with `first` in front: long enough that every walker reaches its
    /// own name rather than running out of body, and zero behind it so the walk
    /// is the cheapest complete one each arm accepts.
    fn starting_with(first: u8) -> Vec<u8> {
        let mut bytes = alloc::vec![0u8; 64];
        bytes[0] = first;
        bytes
    }

    /// `field` with every span moved `by` bytes on, so a reading at one base can
    /// be held against the reading at another without trusting either.
    fn shifted(field: &Field, by: usize) -> Field {
        Field {
            name: field.name.clone(),
            span: Span {
                start: field.span.start + by,
                end: field.span.end + by,
            },
            value: match &field.value {
                FieldValue::Nested(children) => {
                    FieldValue::Nested(children.iter().map(|child| shifted(child, by)).collect())
                }
                other => other.clone(),
            },
        }
    }

    /// The smallest complete message of each of three network MIDs, laid out
    /// byte by byte from the wire layout and not through a walker.
    ///
    /// `ResponseFinal` is a header and a VLE request id; `Push` a header, a
    /// keyexpr id with no suffix, and a Put body that is a header and an empty
    /// payload; `Request` a header, a VLE request id, a keyexpr id, and a Query
    /// body that is a bare header.
    fn small_network_messages() -> [(&'static str, Vec<u8>); 3] {
        [
            ("ResponseFinal", alloc::vec![0x1A, 0x07]),
            ("Push", alloc::vec![0x1D, 0x00, 0x01, 0x00]),
            ("Request", alloc::vec![0x1C, 0x05, 0x00, 0x03]),
        ]
    }

    #[test]
    fn a_lowlatency_context_reads_a_network_message_by_name() {
        for (name, bytes) in small_network_messages() {
            let read = dissect_message(&bytes, 0, LEAN)
                .unwrap_or_else(|why| panic!("{name} was declined: {why:?}"));
            assert_eq!(read.name, name, "{bytes:02x?}");
            assert_eq!(
                read.span,
                Span {
                    start: 0,
                    end: bytes.len()
                },
                "the message spans its own bytes"
            );
            // And the context-free reading of the same bytes is the failure
            // this reader exists for: a MID the transport space does not name.
            let blind = dissect_transport_message(&bytes, 0).expect("the transport reader walks");
            assert_eq!(blind.name, "Unknown", "{name}");
        }
    }

    #[test]
    fn without_lowlatency_every_first_byte_reads_as_the_transport_reader_reads_it() {
        for context in [
            MessageContext::default(),
            MessageContext {
                lowlatency: Some(false),
            },
        ] {
            for first in 0u8..=255 {
                let bytes = starting_with(first);
                assert_eq!(
                    dissect_message(&bytes, 3, context),
                    dissect_transport_message(&bytes, 3).map_err(MessageReadError::Codec),
                    "first byte {first:#04x}, {context:?}"
                );
            }
        }
    }

    #[test]
    fn with_lowlatency_the_mid_space_decides_the_reader() {
        for first in 0u8..=255 {
            let bytes = starting_with(first);
            let mid = first & 0x1F;
            let read = dissect_message(&bytes, 0, LEAN);
            if let Some(network) = MessageName::of_network(mid) {
                // A network MID is NEVER handed to the transport reader: the
                // zero body leaves bytes behind and is declined for them, and
                // the one thing it must not be is an `Unknown` group.
                match read {
                    Ok(field) => assert_eq!(field.name, network.name(), "{first:#04x}"),
                    Err(MessageReadError::TrailingBytes { remaining }) => {
                        assert!(remaining > 0, "{first:#04x}")
                    }
                    Err(MessageReadError::Codec(_)) => {}
                    other => panic!("{first:#04x} was read as {other:?}"),
                }
            } else {
                assert_eq!(
                    read,
                    dissect_transport_message(&bytes, 0).map_err(MessageReadError::Codec),
                    "{first:#04x}"
                );
            }
        }
    }

    #[test]
    fn the_handshake_and_housekeeping_messages_read_the_same_in_a_lowlatency_context() {
        // Init, Open, Close and KeepAlive: the messages of a lowlatency
        // session a caller hands over from the SAME context as its data.
        for (name, bytes) in [
            ("Init", alloc::vec![0x01u8, 9, 2, 1]),
            ("Open", alloc::vec![0x22u8, 10, 0]),
            ("Close", alloc::vec![0x03u8, 1]),
            ("KeepAlive", alloc::vec![0x04u8]),
        ] {
            let with = dissect_message(&bytes, 0, LEAN).expect(name);
            let without = dissect_transport_message(&bytes, 0).expect(name);
            assert_eq!(with.name, name);
            assert_eq!(with, without, "{name}");
        }
    }

    #[test]
    fn every_span_follows_the_base() {
        for (name, bytes) in small_network_messages() {
            let at_zero = dissect_message(&bytes, 0, LEAN).expect(name);
            let at_1000 = dissect_message(&bytes, 1000, LEAN).expect(name);
            assert_eq!(at_1000, shifted(&at_zero, 1000), "{name}");
            assert_ne!(at_1000, at_zero, "{name}: the base did nothing");
        }
    }

    #[test]
    fn a_network_message_with_bytes_after_it_is_declined_not_truncated() {
        let (_, mut bytes) = small_network_messages()[0].clone();
        bytes.push(0xEE);
        assert_eq!(
            dissect_message(&bytes, 0, LEAN),
            Err(MessageReadError::TrailingBytes { remaining: 1 })
        );
        // Context-free, the same bytes are an unnamed transport MID and are
        // read to their end: the decline belongs to the network reading.
        let blind = dissect_message(&bytes, 0, MessageContext::default()).expect("walks");
        assert_eq!(blind.name, "Unknown");
        assert_eq!(blind.span.end, bytes.len());
    }

    #[test]
    fn no_bytes_is_a_codec_failure_in_every_context() {
        for context in [
            MessageContext::default(),
            MessageContext {
                lowlatency: Some(false),
            },
            LEAN,
        ] {
            assert!(
                matches!(
                    dissect_message(&[], 0, context),
                    Err(MessageReadError::Codec(_))
                ),
                "{context:?}"
            );
        }
    }

    #[test]
    fn the_network_reader_declines_a_byte_outside_the_network_space() {
        assert_eq!(dissect_network_message(&[0x04], 0), Ok(None));
    }

    /// THE ONE PLACE THE TWO READERS ARE HELD TO EACH OTHER. The session fold
    /// asks `FlowContext::reads_bare_network` per direction and per `Open`;
    /// [`dissect_message`] cannot, so it asks which MID space the byte is in.
    /// The doc of [`dissect_message`] claims exactly where the answers part,
    /// and this derives it over every byte rather than asserting the sentence.
    #[test]
    fn the_single_message_reader_parts_from_the_fold_only_where_its_doc_says() {
        let lean = session_context(true);
        let mut parted = alloc::collections::BTreeSet::new();
        for header in 0u8..=255 {
            let mid = header & 0x1F;
            let fold = lean.reads_bare_network(Direction::A, header);
            assert_eq!(
                fold,
                lean.reads_bare_network(Direction::B, header),
                "both directions are past their Open"
            );
            let reader = MessageName::of_network(mid).is_some();
            assert!(
                !reader || fold,
                "{header:#04x}: the single-message reader would read bare a byte the fold \
                 reads as a transport message"
            );
            if fold && !reader {
                parted.insert(mid);
            }
        }
        // Init and Open, which a caller hands over beside the data; Oam, Frame,
        // Fragment and Join, which no lowlatency link carries after its
        // handshake; and every MID in neither space. Written out, not derived.
        let documented: alloc::collections::BTreeSet<u8> = [0u8, 1, 2, 5, 6, 7]
            .into_iter()
            .chain(0x08..=0x18)
            .collect();
        assert_eq!(parted, documented);

        // And where they part, the single-message reader gives the transport
        // reading, which is what its doc promises.
        for mid in &documented {
            let bytes = starting_with(*mid);
            assert_eq!(
                dissect_message(&bytes, 0, LEAN),
                dissect_transport_message(&bytes, 0).map_err(MessageReadError::Codec),
                "{mid:#04x}"
            );
        }

        // A session whose Inits are folded and whose Opens have not gone by
        // reads nothing bare: the fold's answer is `false` for every byte, which
        // is the position information the single-message reader has no way to be
        // given.
        let before_open = session_context(false);
        for direction in [Direction::A, Direction::B] {
            assert!((0u8..=255).all(|h| !before_open.reads_bare_network(direction, h)));
        }
    }
}

// ── Rendering ────────────────────────────────────────────────────────

/// Render a dissection as JSON, with NO serde dependency.
///
/// The `dissect-serde` feature gives a consumer serde's whole ecosystem; this
/// function gives a `no_std` + `alloc` build that cannot take that dependency
/// the same machine-readable output. Both exist because G6's measured failure
/// was a consumer unable to get a decode into a log at all — a dissector that
/// can only print through a dependency the target cannot link has not solved
/// it.
///
/// Byte fields render as lowercase hex. String content routes through
/// [`crate::json::escape_into`], the workspace's escaper SSOT.
///
/// # `selector_path`, the name a selector gives the node
///
/// Every field object carries `selector_path`: the dotted path a selector's
/// path term names this node by, from the root of the tree rendered here, in
/// the normalised view [`crate::dissect_schema`] defines (an extension entry is
/// named by what it is, the `extensions` chain is not a level). `null` where
/// that view names no such node: the `extensions` container, and a walked
/// extension body named like its entry. A consumer reads the path and does not
/// rebuild the view, so a filter written from a row and the field the row
/// shows are not read by two decoders.
///
/// Not `path`: the field document already spells a decoded payload field's
/// place in its schema with that key, and one key with two meanings in one
/// document is a lookup that finds the wrong object.
pub fn to_json(field: &Field) -> String {
    let mut out = crate::doc_out::JsonOut::default();
    write_tree(field, &mut out);
    crate::doc_out::DocOut::finish(out)
}

/// [`to_json`]'s tree, written through any [`crate::doc_out::DocOut`]: the one
/// writer of a field tree, in whichever encoding the document it stands in is.
pub fn write_tree<W: crate::doc_out::DocOut>(field: &Field, out: &mut W) {
    let paths = crate::dissect_schema::node_paths(field);
    push_tree(field, &paths, out);
}

fn push_tree<W: crate::doc_out::DocOut>(
    field: &Field,
    paths: &crate::dissect_schema::NodePaths,
    out: &mut W,
) {
    out.open_map();
    out.key("name");
    out.text(&field.name);
    out.key("start");
    out.uint(field.span.start as u64);
    out.key("end");
    out.uint(field.span.end as u64);
    out.key("selector_path");
    out.opt_text(paths.of(field));
    // R2182 (open-debt item 555) — THE WORD COMES FROM THE VOCABULARY WALK,
    // written once here rather than once per arm. Eight arms each spelling
    // their own literal is eight places for the emitted word to differ from the
    // one `FieldValue::kind_words` reports, and the family `doc_revision`
    // declares is only worth anything while the two cannot differ.
    //
    // What each arm still owns is the COMPANION KEY, which is a function of the
    // word and not the same fact: `opaque` has none — its span is the whole
    // answer — `nested` carries `fields`, and the other seven carry `value`. That
    // map is pinned by `the_field_object_carries_one_key_per_kind_word`; see
    // its doc for why this round declares the WORDS to a consumer and files the
    // per-word key map as its own item rather than declaring half an axis.
    out.key("kind");
    out.text(field.value.kind_word());
    match &field.value {
        // The two integer arms write through `json::u64_into`: a number up to
        // 2^53 - 1, the same digits in a string beyond it. A `Uint` is a decoded
        // protocol scalar and ranges over all of `u64` (an NTP64 timestamp, a
        // 64-bit id, a VLE field), which a reader on doubles or on `int64`
        // silently loses. `Bits` is at most one carrier byte and can never reach
        // the line, but it takes the same door so that the rule has no exception
        // for a reader to learn.
        FieldValue::Bits(v) => {
            out.key("value");
            out.uint_exact(*v);
        }
        FieldValue::Flag(b) => {
            out.key("value");
            out.bool(*b);
        }
        FieldValue::Uint(v) => {
            out.key("value");
            out.uint_exact(*v);
        }
        FieldValue::Bytes(b) => {
            out.key("value");
            out.hex(b);
        }
        // A zid's `value` is the identity text, zenoh's spelling, and
        // not the hex of its span: the span still names the raw wire bytes, and
        // a consumer that wants THOSE reads them from the capture at
        // `start..end`. Written through the one recipe, so this document and
        // every other place that names a node cannot spell a zid two ways.
        FieldValue::Zid(z) => {
            out.key("value");
            out.text(&crate::zid_hex::zid_to_zenoh_hex(z));
        }
        FieldValue::Text(s) => {
            out.key("value");
            out.text(s);
        }
        FieldValue::Opaque => {}
        FieldValue::Label(s) => {
            out.key("value");
            out.text(s);
        }
        FieldValue::Nested(children) => {
            out.key("fields");
            out.open_array();
            for child in children {
                push_tree(child, paths, out);
            }
            out.close_array();
        }
    }
    out.close_map();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// THE BODY VOCABULARY IS THE ONE THE ENVELOPE WALKERS PRODUCE, over the
    /// whole domain of a body's MID, and `Field::body` reads every one of them.
    ///
    /// # The population
    ///
    /// A body's first byte holds its MID in five bits, so the population is all
    /// thirty-two values behind each of the four envelopes that carry a body
    /// (`Push`, `Request`, `Response`, `Declare`), asked of the real walker and
    /// answered by whatever its dispatch does with the byte, including its
    /// default arms. That is a second opinion on [`BodyName`]: the walkers
    /// build their branches through the type, and this holds that no walker
    /// reaches a branch the type does not name, and that no variant of the type
    /// is one nothing builds.
    ///
    /// The bytes after the two are zeros, which decode as zero-valued zints and
    /// zero-length slices: the cheapest complete body each walker accepts.
    #[test]
    fn the_body_vocabulary_is_the_one_the_envelope_walkers_produce() {
        use wz_codecs::wire_const;
        let mut reached: Vec<&'static str> = Vec::new();
        // `(envelope MID, offset of the body's first byte)`: a one-byte header,
        // then the ids and the id-only key expression of that envelope, which
        // are one zero byte each.
        for (envelope, body_at) in [
            (wire_const::N_MID_PUSH, 2usize),
            (wire_const::N_MID_REQUEST, 3),
            (wire_const::N_MID_RESPONSE, 3),
            (wire_const::N_MID_DECLARE, 1),
        ] {
            for sub in 0u8..32 {
                let mut bytes = alloc::vec![0u8; 64];
                bytes[0] = envelope;
                bytes[body_at] = sub;
                let mut c = SpanCursor::with_base(&bytes, 0);
                let field = walk_network_record(&mut c)
                    .unwrap_or_else(|e| {
                        panic!("envelope {envelope:#04x}, body mid {sub:#04x} did not walk: {e:?}")
                    })
                    .expect("the envelope's own MID is a network message");
                let body = field.body().unwrap_or_else(|| {
                    panic!(
                        "envelope {envelope:#04x}, body mid {sub:#04x}: no branch that \
                         carries a mid is named by `BodyName`: {field:?}"
                    )
                });
                reached.push(body.name());
            }
        }
        reached.sort_unstable();
        reached.dedup();
        let mut vocabulary = BodyName::names();
        vocabulary.sort_unstable();
        assert_eq!(
            reached, vocabulary,
            "the walkers build exactly the branches `BodyName` names"
        );
    }

    /// `Field::body` is the branch that carries the message's OWN `mid`, and
    /// nothing else a message nests.
    ///
    /// The tree is built by hand so each clause has its own subject: a key
    /// expression and an extension chain beside the body (nested, no `mid`),
    /// then a message with only those, then a branch that carries a `mid` under
    /// a name the vocabulary does not hold.
    #[test]
    fn a_message_names_the_branch_that_carries_its_own_mid() {
        let at = Span { start: 0, end: 1 };
        let header = flag("z", at, false);
        let mid = bits("mid", at, 1);
        let branch = |name: &'static str, with_mid: bool| {
            let mut inner = alloc::vec![header.clone()];
            if with_mid {
                inner.push(mid.clone());
            }
            group(name, 0, 1, inner)
        };
        let message = |branches: Vec<Field>| group("Push", 0, 1, branches);

        let both = message(alloc::vec![
            branch("keyexpr", false),
            branch("extensions", false),
            branch("del", true),
        ]);
        assert_eq!(both.body(), Some(BodyName::Del));

        let none = message(alloc::vec![
            branch("keyexpr", false),
            branch("extensions", false),
        ]);
        assert_eq!(
            none.body(),
            None,
            "a message with no such branch has no body"
        );

        let unnamed = message(alloc::vec![branch("keyexpr", false), branch("other", true)]);
        assert_eq!(
            unnamed.body(),
            None,
            "a branch with a mid under a name the vocabulary lacks is not named"
        );

        assert_eq!(
            bits("mid", at, 1).body(),
            None,
            "a leaf has no branches to carry a body"
        );
    }

    /// Every word of the body vocabulary names itself back, and none repeats.
    #[test]
    fn every_body_word_names_itself_back_and_none_repeats() {
        for body in BodyName::all() {
            assert_eq!(BodyName::named(body.name()), Some(body), "{}", body.name());
        }
        let mut names = BodyName::names();
        let words = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), words, "a word is spelled by two bodies");
        assert_eq!(BodyName::named("body"), None);
        assert_eq!(BodyName::named("keyexpr"), None);
    }

    /// R2223 (open-debt item 573) — THE MESSAGE VOCABULARY IS DERIVED FROM THE
    /// DISPATCHERS OVER THE WHOLE MID DOMAIN, never read off a list.
    ///
    /// # What went wrong before, and why a list could not have caught it
    ///
    /// R2050 found `Join` missing from the message-name list every witness in
    /// this workspace shared. The reason it stayed missing is the reason a list
    /// is the wrong instrument: every witness read a TCP unicast capture, a
    /// Join is a multicast announcement, and so the hole was invisible until
    /// traffic carried one. A population taken from captures is a population
    /// taken from what somebody happened to observe.
    ///
    /// # The population, and it cannot be short
    ///
    /// A MID is five bits. So the population is all thirty-two values, asked of
    /// BOTH dispatchers, and the answer is whatever they do with it — not what
    /// [`MessageName`] says they should. That makes this a genuine second
    /// opinion: `walk_network_record`'s `match` and `MessageName::of_network`
    /// are separate tables, and this is the only thing that joins them.
    ///
    /// It also supplies what a successor chain structurally cannot. R2183
    /// measured a nine-variant `FieldValue` walking eight words, because
    /// `next` forces a new variant to HAVE a successor and not to BE one. Here
    /// the walk is checked against something outside itself: a variant nothing
    /// chains to is absent from [`MessageName::names`] while the dispatcher
    /// still produces its word, and the comparison below is what fails.
    #[test]
    fn the_message_vocabulary_is_the_one_the_dispatchers_produce() {
        // Long enough that every arm reaches its own name rather than running
        // out of body: zeros decode as zero-valued zints and zero-length
        // slices, which is the cheapest complete message each walker accepts.
        let mut bytes = alloc::vec![0u8; 64];

        // ── The TRANSPORT half ───────────────────────────────────────────
        //
        // The `_` arm is not a failure: it reads the remainder as an opaque
        // body and names the group `Unknown`, which is the emitted way of
        // saying "this build does not name this MID". So `Unknown` is the
        // UNCLAIMED verdict here, and every other word is a claim.
        let mut transport: Vec<(u8, &str)> = Vec::new();
        for mid in 0u8..32 {
            bytes[0] = mid;
            let field = dissect_transport_message(&bytes, 0)
                .unwrap_or_else(|e| panic!("mid {mid:#04x} did not walk: {e:?}"));
            let name = match MessageName::named(&field.name) {
                Some(m) => m.name(),
                None => {
                    assert_eq!(
                        field.name, "Unknown",
                        "the transport dispatcher names mid {mid:#04x} {:?}, which is \
                         neither a `MessageName` nor the `Unknown` catch-all. A word \
                         a consumer receives with no declared vocabulary behind it is \
                         the whole of item 573",
                        field.name
                    );
                    continue;
                }
            };
            transport.push((mid, name));
        }
        let expected_transport: Vec<(u8, &str)> = (0u8..32)
            .filter_map(|mid| MessageName::of_transport(mid).map(|m| (mid, m.name())))
            .collect();
        assert_eq!(
            transport, expected_transport,
            "the transport dispatcher and `MessageName::transport_mid` disagree about \
             which MIDs carry which message. Both are tables; this is the only thing \
             that joins them, and a walker that learned a message the vocabulary does \
             not know is R2050 happening again"
        );

        // ── The NETWORK half ─────────────────────────────────────────────
        //
        // `walk_network_record` peeks the MID before consuming anything and
        // answers `Ok(None)` for one it does not name, so the CLAIM is exact
        // whatever the body does afterwards. A claimed MID whose zero body the
        // walker refuses still counts as claimed and simply carries no word
        // here — recorded rather than skipped, so the assertion below can say
        // which arms this probe read the name of.
        let mut network: Vec<(u8, Option<&str>)> = Vec::new();
        for mid in 0u8..32 {
            bytes[0] = mid;
            let mut c = SpanCursor::with_base(&bytes, 0);
            match walk_network_record(&mut c) {
                Ok(None) => {}
                Ok(Some(field)) => {
                    let m = MessageName::named(&field.name).unwrap_or_else(|| {
                        panic!(
                            "the network dispatcher names mid {mid:#04x} {:?}, which no \
                             `MessageName` variant carries",
                            field.name
                        )
                    });
                    network.push((mid, Some(m.name())));
                }
                Err(_) => network.push((mid, None)),
            }
        }
        let expected_network: Vec<u8> = (0u8..32)
            .filter(|mid| MessageName::of_network(*mid).is_some())
            .collect();
        let claimed: Vec<u8> = network.iter().map(|(mid, _)| *mid).collect();
        assert_eq!(
            claimed, expected_network,
            "the network dispatcher and `MessageName::network_mid` disagree about which \
             MIDs it walks"
        );
        for (mid, word) in &network {
            if let Some(word) = word {
                assert_eq!(
                    Some(*word),
                    MessageName::of_network(*mid).map(|m| m.name()),
                    "the network dispatcher names mid {mid:#04x} differently from the \
                     vocabulary"
                );
            }
        }

        // ── The SCOUTING half ────────────────────────────────────────────
        //
        // R2629 (open-debt item 744). `dissect_scouting_message` reads the
        // header and answers `Ok(None)` for a MID outside its space before any
        // body, so the claim is exact here as it is for the network walker. It
        // is asked SEPARATELY because its space reuses the transport numbers:
        // folded into the transport half, `0x01` would have to be two messages.
        let mut scouting: Vec<(u8, Option<&str>)> = Vec::new();
        for mid in 0u8..32 {
            bytes[0] = mid;
            match dissect_scouting_message(&bytes, 0) {
                Ok(None) => {}
                Ok(Some(field)) => {
                    let m = MessageName::named(&field.name).unwrap_or_else(|| {
                        panic!(
                            "the scouting dispatcher names mid {mid:#04x} {:?}, which no \
                             `MessageName` variant carries",
                            field.name
                        )
                    });
                    scouting.push((mid, Some(m.name())));
                }
                Err(_) => scouting.push((mid, None)),
            }
        }
        let expected_scouting: Vec<u8> = (0u8..32)
            .filter(|mid| MessageName::of_scouting(*mid).is_some())
            .collect();
        let claimed: Vec<u8> = scouting.iter().map(|(mid, _)| *mid).collect();
        assert_eq!(
            claimed, expected_scouting,
            "the scouting dispatcher and `MessageName::scouting_mid` disagree about which \
             MIDs it walks"
        );
        // Every claimed MID must have produced a WORD, or the comparison below
        // compares nothing: a zero body is a complete SCOUT and a complete
        // locator-less HELLO, so a refusal here is a walker change to read.
        assert!(
            scouting.iter().all(|(_, word)| word.is_some()),
            "a scouting MID walked without a name, so this half graded no word: \
             {scouting:?}"
        );
        for (mid, word) in &scouting {
            if let Some(word) = word {
                assert_eq!(
                    Some(*word),
                    MessageName::of_scouting(*mid).map(|m| m.name()),
                    "the scouting dispatcher names mid {mid:#04x} differently from the \
                     vocabulary"
                );
            }
        }

        // ── AND EVERY VARIANT IS REACHED BY A DISPATCHER ─────────────────
        //
        // The direction the two comparisons above cannot cover on their own: a
        // variant that no walker produces is a word declared to a consumer for
        // a message that cannot arrive, which is the same defect as an
        // undeclared word with the sign flipped.
        let mut reached: Vec<&str> = transport
            .iter()
            .map(|(_, name)| *name)
            .chain(
                expected_network
                    .iter()
                    .filter_map(|mid| MessageName::of_network(*mid).map(|m| m.name())),
            )
            .chain(
                expected_scouting
                    .iter()
                    .filter_map(|mid| MessageName::of_scouting(*mid).map(|m| m.name())),
            )
            .collect();
        reached.sort_unstable();
        reached.dedup();
        let mut walked = MessageName::names();
        walked.sort_unstable();
        assert_eq!(
            reached, walked,
            "the dispatchers produce one set of message names and `MessageName::names` \
             walks another. A word only the walk knows is a declaration with no message \
             behind it; a word only a dispatcher knows is an undeclared vocabulary"
        );
    }

    /// Flatten every non-alias terminal span under `field`, in wire order.
    fn leaves(field: &Field) -> Vec<Span> {
        let mut out = Vec::new();
        field.leaf_spans(&mut out);
        out
    }

    /// The tiling invariant: the leaf spans cover `[start, end)` exactly —
    /// contiguous, in order, no gap, no overlap. Anything else means a field
    /// is pointing at bytes that belong to another field, which is the exact
    /// failure a hand-written walker is prone to.
    #[track_caller]
    fn assert_tiles(field: &Field, start: usize, end: usize) {
        let spans = leaves(field);
        let mut cursor = start;
        for (i, span) in spans.iter().enumerate() {
            assert_eq!(
                span.start, cursor,
                "leaf {i} starts at {} but the previous leaf ended at {cursor}: {spans:?}",
                span.start
            );
            assert!(
                span.end >= span.start,
                "leaf {i} is inverted: {span:?} in {spans:?}"
            );
            cursor = span.end;
        }
        assert_eq!(
            cursor, end,
            "the leaves end at {cursor} but the message ends at {end}: {spans:?}"
        );
        assert_eq!(
            field.span,
            Span { start, end },
            "the parent span disagrees with the walked range"
        );
    }

    #[test]
    fn span_cursor_reports_absolute_offsets() {
        // A VLE that occupies two bytes is where the raw span and the value
        // part company — the gap this module exists to close.
        let buf = [0x80u8, 0x01, 0xAA];
        let mut c = SpanCursor::with_base(&buf, 1000);
        let (v, f) = c.vle_u64("sn").unwrap();
        assert_eq!(v, 128);
        assert_eq!(
            f.span,
            Span {
                start: 1000,
                end: 1002
            }
        );
        let tail = c.tail("rest").unwrap();
        assert_eq!(
            tail.span,
            Span {
                start: 1002,
                end: 1003
            }
        );
    }

    #[test]
    fn flag_and_bits_alias_their_carrier_and_leave_the_tiling_alone() {
        let carrier = Span { start: 4, end: 5 };
        let f = group(
            "hdr",
            4,
            5,
            alloc::vec![
                Field {
                    name: "header".into(),
                    span: carrier,
                    value: FieldValue::Uint(0xA5),
                },
                bits("mid", carrier, 0x05),
                flag("z", carrier, true),
            ],
        );
        assert_eq!(leaves(&f), alloc::vec![carrier]);
    }

    #[test]
    fn to_json_escapes_and_hexes() {
        let f = group(
            "m",
            0,
            2,
            alloc::vec![
                Field {
                    name: "payload".into(),
                    span: Span { start: 0, end: 1 },
                    value: FieldValue::Bytes(alloc::vec![0x0f, 0xff]),
                },
                Field {
                    name: "suffix".into(),
                    span: Span { start: 1, end: 2 },
                    value: FieldValue::Text(String::from("a\"b")),
                },
            ],
        );
        let json = to_json(&f);
        assert!(json.contains(r#""value":"0fff""#), "{json}");
        assert!(json.contains(r#""value":"a\"b""#), "{json}");
        assert!(
            json.starts_with(
                r#"{"name":"m","start":0,"end":2,"selector_path":"m","kind":"nested""#
            ),
            "{json}"
        );
        assert!(json.contains(r#""selector_path":"m.suffix""#), "{json}");
    }

    #[test]
    fn find_reaches_a_nested_field() {
        let f = group(
            "Frame",
            0,
            3,
            alloc::vec![group(
                "payload",
                0,
                3,
                alloc::vec![Field {
                    name: "sn".into(),
                    span: Span { start: 0, end: 3 },
                    value: FieldValue::Uint(7),
                }]
            )],
        );
        assert_eq!(f.find("sn").map(|x| x.span.end), Some(3));
        assert!(f.find("nope").is_none());
    }

    /// A request id and a scope are read at the widths upstream bounds them
    /// to: the widest of each reads, and one past it is refused, as upstream
    /// refuses it, rather than shown as a number no peer accepts.
    #[test]
    fn a_rid_or_a_scope_past_its_upstream_width_is_refused() {
        let final_with = |rid: u64| concat(&[alloc::vec![0x1Au8], vle(rid)]);
        let widest = final_with(u64::from(u32::MAX));
        let fields = walk_response_final(&mut SpanCursor::new(&widest)).expect("u32::MAX reads");
        let f = group("ResponseFinal", 0, widest.len(), fields);
        assert_eq!(uint(&f, "request_id"), u64::from(u32::MAX));
        assert_eq!(
            walk_response_final(&mut SpanCursor::new(&final_with(u64::from(u32::MAX) + 1))).err(),
            Some(CodecError::VleWidthOverflow)
        );

        let fields = walk_wireexpr(&mut SpanCursor::new(&vle(65_535)), 0, Some(1))
            .expect("the widest scope reads");
        let f = group("keyexpr", 0, 3, fields);
        assert_eq!(uint(&f, "id"), 65_535);
        assert_eq!(
            walk_wireexpr(&mut SpanCursor::new(&vle(65_536)), 0, Some(1)).err(),
            Some(CodecError::VleWidthOverflow)
        );
    }

    /// The scope a declaration's key expression extension carries is read
    /// plain upstream, which truncates: the span holds every wire byte and the
    /// value is the low 16 bits.
    #[test]
    fn an_ext_scope_past_its_width_reads_truncated_as_upstream_reads_it() {
        // inner header 0x02 (local, no suffix), then the id 0x1_0007.
        let body = concat(&[alloc::vec![0x02u8], vle(0x1_0007)]);
        let fields = walk_ext_wireexpr_body(&mut SpanCursor::new(&body)).expect("reads");
        let f = group("wire_expr", 0, body.len(), fields);
        assert_eq!(uint(&f, "id"), 7);
        assert_eq!(f.find("id").map(|id| id.span.end), Some(body.len()));
    }

    // ── The differential gate ────────────────────────────────────────
    //
    // Every walker below is checked against the GENERATED codec over the same
    // bytes. Three claims per fixture, and a walker that is merely
    // self-consistent fails all three:
    //
    //   1. the two consumed the SAME number of bytes;
    //   2. the walker's leaf spans TILE that range — contiguous, ordered, no
    //      gap, no overlap;
    //   3. the values the walker reports equal the codec's own fields, and
    //      each sub-codec's span RE-DECODES standalone consuming exactly its
    //      own width (which is what makes it that field's bytes rather than a
    //      plausible range).
    //
    // The fixtures are built from the wire spec, not from wz's message
    // builders: a fixture minted by the encoder under test can agree with a
    // decoder that shares its mistake. `hand_written_vle_anchors_the_width`
    // pins the one primitive both sides DO share against bytes typed out here.

    /// Encode `v` as a base-128 VLE through the runtime's own writer — the
    /// same SSOT both the codec and the walker read with.
    fn vle(v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        crate::vle::encode_vle_u64_into(&mut out, v);
        out
    }

    fn ext_unit(id: u8, more: bool) -> Vec<u8> {
        alloc::vec![id | if more { 0x80 } else { 0 }]
    }

    fn ext_zint(id: u8, more: bool, v: u64) -> Vec<u8> {
        let mut out = alloc::vec![id | 0x20 | if more { 0x80 } else { 0 }];
        out.extend(vle(v));
        out
    }

    fn ext_zbuf(id: u8, more: bool, body: &[u8]) -> Vec<u8> {
        let mut out = alloc::vec![id | 0x40 | if more { 0x80 } else { 0 }];
        out.extend(vle(body.len() as u64));
        out.extend_from_slice(body);
        out
    }

    fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
        let mut out = Vec::new();
        for p in parts {
            out.extend_from_slice(p);
        }
        out
    }

    fn timestamp(time: u64, zid: &[u8]) -> Vec<u8> {
        concat(&[vle(time), vle(zid.len() as u64), zid.to_vec()])
    }

    fn encoding(id: u32, schema: Option<&str>) -> Vec<u8> {
        let packed = (u64::from(id) << 1) | u64::from(schema.is_some());
        let mut out = vle(packed);
        if let Some(s) = schema {
            out.extend(vle(s.len() as u64));
            out.extend_from_slice(s.as_bytes());
        }
        out
    }

    fn wireexpr(id: u64, suffix: Option<&str>) -> Vec<u8> {
        let mut out = vle(id);
        if let Some(s) = suffix {
            out.extend(vle(s.len() as u64));
            out.extend_from_slice(s.as_bytes());
        }
        out
    }

    /// A `MsgPut` body: header, then whichever optional records its flags
    /// announce, then the length-prefixed payload.
    fn msg_put(
        ts: Option<(u64, &[u8])>,
        enc: Option<(u32, Option<&str>)>,
        exts: &[Vec<u8>],
        payload: &[u8],
    ) -> Vec<u8> {
        let mut header = 0x01u8;
        if ts.is_some() {
            header |= 0x20;
        }
        if enc.is_some() {
            header |= 0x40;
        }
        if !exts.is_empty() {
            header |= 0x80;
        }
        let mut out = alloc::vec![header];
        if let Some((t, z)) = ts {
            out.extend(timestamp(t, z));
        }
        if let Some((i, s)) = enc {
            out.extend(encoding(i, s));
        }
        for e in exts {
            out.extend_from_slice(e);
        }
        out.extend(vle(payload.len() as u64));
        out.extend_from_slice(payload);
        out
    }

    /// A `MsgPut` whose chain carries the shared-memory marker: the payload is
    /// then a count of slices and that many `(kind, length, bytes)` elements,
    /// and the inline length-prefixed payload is not there at all. `exts` must
    /// contain the marker; the builder does not add it, so a test that wants a
    /// marker-less sliced body cannot be written by accident.
    fn msg_put_sliced(exts: &[Vec<u8>], slices: &[(u64, &[u8])]) -> Vec<u8> {
        let mut out = alloc::vec![0x01u8 | 0x80];
        for e in exts {
            out.extend_from_slice(e);
        }
        out.extend(vle(slices.len() as u64));
        for (kind, bytes) in slices {
            out.extend(vle(*kind));
            out.extend(vle(bytes.len() as u64));
            out.extend_from_slice(bytes);
        }
        out
    }

    fn msg_del(ts: Option<(u64, &[u8])>, exts: &[Vec<u8>]) -> Vec<u8> {
        let mut header = 0x02u8;
        if ts.is_some() {
            header |= 0x20;
        }
        if !exts.is_empty() {
            header |= 0x80;
        }
        let mut out = alloc::vec![header];
        if let Some((t, z)) = ts {
            out.extend(timestamp(t, z));
        }
        for e in exts {
            out.extend_from_slice(e);
        }
        out
    }

    /// Drive the walker and the generated codec over the same bytes and
    /// reject any disagreement. Returns the walked field so the caller can
    /// assert on individual values.
    #[track_caller]
    fn agree(
        name: &'static str,
        bytes: &[u8],
        codec_consumed: impl FnOnce(&[u8]) -> usize,
        walk: impl FnOnce(&mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError>,
    ) -> Field {
        let by_codec = codec_consumed(bytes);
        let mut c = SpanCursor::new(bytes);
        let fields = match walk(&mut c) {
            Ok(f) => f,
            Err(e) => panic!("{name}: the walker rejected a fixture the codec accepted: {e:?}"),
        };
        let by_walker = c.offset();
        assert_eq!(
            by_walker, by_codec,
            "{name}: the walker consumed {by_walker} bytes, the codec {by_codec}"
        );
        let f = group(name, 0, by_walker, fields);
        assert_tiles(&f, 0, by_walker);
        f
    }

    /// `field` must be a BITS subfield holding this value. Distinct from
    /// [`uint`] on purpose: a subfield of a carrier byte and a field of its own
    /// are different things on the wire, and a helper that accepted either
    /// would let a walker demote one to the other unnoticed.
    #[track_caller]
    fn bits_of(root: &Field, name: &str) -> u64 {
        match root.find(name).map(|f| &f.value) {
            Some(FieldValue::Bits(v)) => *v,
            other => panic!("{name} is not a bits subfield: {other:?}"),
        }
    }

    /// `field` must hold this table-resolved word.
    ///
    /// R2270 (item 576) -- the KIND is asserted alongside the value, the same
    /// reason `bits_of` gives: a walker that demoted a `Label` to a `Bits`
    /// would hand the reader back the opaque number that item was filed about,
    /// and an accessor that only compared the payload would not notice.
    #[track_caller]
    fn label_of(root: &Field, name: &str) -> String {
        match root.find(name).map(|f| &f.value) {
            Some(FieldValue::Label(v)) => v.as_ref().into(),
            other => panic!("{name} is not a label subfield: {other:?}"),
        }
    }

    /// `field` must hold this unsigned value.
    #[track_caller]
    fn uint(root: &Field, name: &str) -> u64 {
        match root.find(name).map(|f| &f.value) {
            Some(FieldValue::Uint(v)) => *v,
            other => panic!("{name} is not a uint: {other:?}"),
        }
    }

    /// R311y597 — the linkstate walker, judged against the CODEC's own encode
    /// rather than against a hand-laid byte string.
    ///
    /// Building the fixture by hand would test the walker against my reading
    /// of the layout, which is the thing under test. Encoding through
    /// `LinkstateList` means the bytes are the codec's, so a walker that
    /// disagrees with the codec fails here instead of agreeing with a mistake.
    #[test]
    fn an_oam_linkstate_body_is_walked_into_its_topology() {
        use sce_forge_runtime::codec::BoundedList as HeldList;
        use wz_codecs::lent::{Linkstate, LinkstateList, Locator};
        use wz_codecs::linkstate_link::LinkstateLink;
        use wz_codecs::linkstate_weight::LinkstateWeight;

        let mut locators = HeldList::new();
        locators
            .push(Locator {
                locator_len: 9,
                locator: wz_codecs::Text::try_from("tcp/1.2.3").unwrap(),
            })
            .unwrap();
        let mut links = HeldList::new();
        links.push(LinkstateLink { psid: 7 }).unwrap();
        links.push(LinkstateLink { psid: 9 }).unwrap();
        let mut weights = HeldList::new();
        weights.push(LinkstateWeight { weight: 100 }).unwrap();
        weights.push(LinkstateWeight { weight: 300 }).unwrap();

        let zid = [0xAAu8, 0xBB];
        let mut states = HeldList::new();
        states
            .push(Linkstate {
                // zid | whatami | locators | weights
                options: 0x01 | 0x02 | 0x04 | 0x08,
                psid: 3,
                sn: 42,
                zid_len: Some(zid.len() as u64).into(),
                zid: Some(sce_forge_runtime::codec::Bytes::try_from(&zid[..]).unwrap()).into(),
                whatami: Some(1).into(),
                num_locators: Some(1).into(),
                locators: Some(wz_codecs::Bounded::new(locators).unwrap()).into(),
                links_len: 2,
                options_h: wz_codecs::linkstate::LinkstateOptionsH::H {
                    links_weights: sce_forge_runtime::codec::Aligned::new(
                        wz_codecs::Bounded::new(links).unwrap(),
                        wz_codecs::Bounded::new(weights).unwrap(),
                    )
                    .expect("one weight per link"),
                },
            })
            .unwrap();
        let list = LinkstateList {
            num_link_states: 1,
            link_states: wz_codecs::Bounded::new(states).unwrap(),
        };
        let body = list.encode_to_vec();

        // Wrap it as the OAM carries it: header (MID 0x1F, ZBuf encoding),
        // VLE id = OAM_LINKSTATE_ID, VLE body length, body.
        let mut wire = alloc::vec![0x1Fu8 | 0x40];
        wire.extend(vle(wz_codecs::wire_const::OAM_LINKSTATE_ID as u64));
        wire.extend(vle(body.len() as u64));
        wire.extend_from_slice(&body);

        let mut c = SpanCursor::new(&wire);
        let fields = walk_oam(&mut c).expect("an OAM-LINKSTATE must walk");
        let root = group("Oam", 0, wire.len(), fields);

        assert_eq!(c.remaining(), 0, "the walker left bytes unread");
        assert_tiles(&root, 0, wire.len());
        assert!(
            root.find("value").is_none(),
            "a topology advertisement must not stay an opaque `value`",
        );

        let entry = root
            .find("linkstate_entry")
            .expect("one record must be named");
        assert_eq!(uint(entry, "psid"), 3, "the record's OWN psid, outermost");
        assert_eq!(uint(entry, "sn"), 42);
        assert_eq!(uint(entry, "whatami"), 1);
        assert_eq!(
            label_of(entry, "whatami_name"),
            "router",
            "a linkstate role is the one-hot API byte, 1 = router",
        );
        assert_eq!(raw(entry, "zid"), zid.to_vec());
        assert_eq!(
            entry.find("locator").map(|f| &f.value),
            Some(&FieldValue::Text("tcp/1.2.3".into())),
        );

        // The neighbour ids live under `links`, and asking the RECORD for
        // `psid` must still answer with its own — the shadowing the doc warns
        // about, pinned rather than left to the reader.
        let links_group = entry.find("links").expect("links group");
        let neighbours: Vec<u64> = match &links_group.value {
            FieldValue::Nested(v) => v
                .iter()
                .map(|f| match f.value {
                    FieldValue::Uint(n) => n,
                    _ => panic!("a link entry must be a uint"),
                })
                .collect(),
            other => panic!("links is not a group: {other:?}"),
        };
        assert_eq!(neighbours, alloc::vec![7, 9]);

        // 300 does not fit a single VLE byte, so a walker reading weights at
        // the wrong width would still read 100 correctly and fail here.
        let weights_group = entry.find("weights").expect("weights group");
        let read: Vec<u64> = match &weights_group.value {
            FieldValue::Nested(v) => v
                .iter()
                .map(|f| match f.value {
                    FieldValue::Uint(n) => n,
                    _ => panic!("a weight must be a uint"),
                })
                .collect(),
            other => panic!("weights is not a group: {other:?}"),
        };
        assert_eq!(read, alloc::vec![100, 300]);
    }

    /// The linkstate walk DECLINES rather than failing — the envelope must
    /// survive a body this build cannot read.
    ///
    /// Two shapes, and the second is the one a length check alone would miss:
    /// a body too short for the records it announces, and a body that parses
    /// completely but leaves bytes over. Both are "not a link-state list this
    /// build understands", and both must come back as `value`.
    #[test]
    fn an_unparsable_linkstate_body_declines_instead_of_killing_the_envelope() {
        for (body, label) in [
            (
                alloc::vec![7u8, 8, 9],
                "announces 7 records and carries none",
            ),
            (
                alloc::vec![0u8, 0xFF],
                "parses as an empty list, tail left over",
            ),
        ] {
            let mut wire = alloc::vec![0x1Fu8 | 0x40];
            wire.extend(vle(wz_codecs::wire_const::OAM_LINKSTATE_ID as u64));
            wire.extend(vle(body.len() as u64));
            wire.extend_from_slice(&body);

            let mut c = SpanCursor::new(&wire);
            let fields = walk_oam(&mut c)
                .unwrap_or_else(|e| panic!("{label}: the envelope must still walk, got {e:?}"));
            let root = group("Oam", 0, wire.len(), fields);
            assert_eq!(raw(&root, "value"), body, "{label}");
            assert!(
                root.find("linkstate").is_none(),
                "{label}: a declined body must not be shown as a topology",
            );
            assert_eq!(c.remaining(), 0, "{label}");
        }
    }

    /// The CONTROL: an OAM with a DIFFERENT id keeps its opaque `value`.
    /// Without this leg, walking every ZBuf body as a linkstate would pass.
    #[test]
    fn an_oam_that_is_not_linkstate_keeps_its_opaque_value() {
        let payload = [0xDEu8, 0xAD, 0xBE, 0xEF];
        let other_id = wz_codecs::wire_const::OAM_LINKSTATE_ID as u64 + 1;
        let mut wire = alloc::vec![0x1Fu8 | 0x40];
        wire.extend(vle(other_id));
        wire.extend(vle(payload.len() as u64));
        wire.extend_from_slice(&payload);

        let mut c = SpanCursor::new(&wire);
        let fields = walk_oam(&mut c).expect("walk");
        let root = group("Oam", 0, wire.len(), fields);

        assert_eq!(raw(&root, "value"), payload.to_vec());
        assert!(
            root.find("linkstate").is_none(),
            "only the linkstate id selects the topology walk",
        );
    }

    /// The OAM `id` is a `u16` in BOTH namespaces
    /// (`zenoh-protocol/src/network/oam.rs:16` and
    /// `zenoh-protocol/src/transport/oam.rs:16` each declare
    /// `pub type OamId = u16;`), and upstream's reader reaches it by
    /// TRUNCATION, not by refusal: both codecs read `let id: OamId =
    /// self.codec.read(..)` on the plain `Zenoh080`, whose derive is
    /// `let x: u64 = self.read(reader)?; Ok(x as $uint)`
    /// (`zenoh-codec/src/core/zint.rs`, `uint_impl!(u16)`). The codec that
    /// REFUSES an out-of-range zint is `Zenoh080Bounded<u16>`, a different
    /// codec, and neither OAM arm selects it.
    ///
    /// wz disagreed with that in BOTH directions at once, which is why one
    /// number could not describe the bug. The network walker read the field
    /// as `vle_u64` and rendered an id no peer ever computes. The transport
    /// walker (R311y878) read it as the refusing `vle_u16` and failed the
    /// whole message — so a capture stock zenoh reads fine became, to this
    /// dissector, a message with no fields at all.
    ///
    /// The third leg is the one that shows why width is not cosmetic: an id
    /// of `0x1_0001` truncates to `OAM_LINKSTATE_ID`, so a conforming peer
    /// walks the body as a topology advertisement. A walker that keeps the
    /// full width calls the same bytes opaque and the reader never learns
    /// what the network was told.
    #[test]
    fn an_oam_id_wider_than_u16_is_truncated_the_way_upstream_truncates_it() {
        let payload = alloc::vec![0xDEu8, 0xAD, 0xBE, 0xEF];
        // 0x1_0002 -> the low 16 bits are 2, which is NOT the linkstate id,
        // so this leg measures the width alone.
        let wide = 0x1_0002u64;

        // NETWORK (MID 0x1F).
        let mut wire = alloc::vec![0x1Fu8 | 0x40];
        wire.extend(vle(wide));
        wire.extend(vle(payload.len() as u64));
        wire.extend_from_slice(&payload);
        let mut c = SpanCursor::new(&wire);
        let fields = walk_oam(&mut c).expect("the network walker must read it");
        let root = group("Oam", 0, wire.len(), fields);
        assert_eq!(
            uint(&root, "id"),
            2,
            "the network walker rendered an id the receiving peer never sees",
        );
        assert_eq!(raw(&root, "value"), payload);
        assert_eq!(c.remaining(), 0);
        assert_tiles(&root, 0, wire.len());

        // TRANSPORT (MID 0x00) — same field, same truncation, and here the
        // refusing read cost the whole message rather than one number.
        let t = concat(&[
            alloc::vec![0x40u8],
            vle(wide),
            vle(payload.len() as u64),
            payload.clone(),
        ]);
        let f = dissect_transport_message(&t, 0)
            .expect("upstream reads this message; the walker must too");
        assert_eq!(f.name, "Oam");
        assert_eq!(uint(&f, "id"), 2);
        assert_tiles(&f, 0, t.len());

        // The id SELECTS the body's meaning, so truncating late is the same
        // as not truncating at all: `0x1_0001` IS `OAM_LINKSTATE_ID` to
        // every conforming reader.
        let aliased = wz_codecs::wire_const::OAM_LINKSTATE_ID as u64 + 0x1_0000;
        let empty_list = alloc::vec![0x00u8];
        let mut wire = alloc::vec![0x1Fu8 | 0x40];
        wire.extend(vle(aliased));
        wire.extend(vle(empty_list.len() as u64));
        wire.extend_from_slice(&empty_list);
        let mut c = SpanCursor::new(&wire);
        let fields = walk_oam(&mut c).expect("walk");
        let root = group("Oam", 0, wire.len(), fields);
        assert_eq!(
            uint(&root, "id"),
            wz_codecs::wire_const::OAM_LINKSTATE_ID as u64
        );
        assert!(
            root.find("value").is_none(),
            "an id that aliases onto linkstate must select the topology walk",
        );
        assert!(
            root.find("linkstate").is_some(),
            "the topology must be named"
        );
    }

    #[track_caller]
    fn text(root: &Field, name: &str) -> String {
        match root.find(name).map(|f| &f.value) {
            Some(FieldValue::Text(v)) => v.clone(),
            other => panic!("{name} is not text: {other:?}"),
        }
    }

    #[track_caller]
    fn raw(root: &Field, name: &str) -> Vec<u8> {
        match root.find(name).map(|f| &f.value) {
            // THE NAME DECIDES THE VARIANT, both ways. A field named
            // `zid` must be a `Zid` and any other name must be `Bytes`, so every
            // test here that reads a `zid` through this helper is also a check
            // that the walker under test emits an identity and not opaque bytes.
            // That is the population of emission sites (`Cursor::zid`'s seven
            // callers), taken from the tests that already build one message of
            // each shape rather than from a list this file would have to keep.
            Some(FieldValue::Zid(v)) if name == "zid" => v.clone(),
            Some(FieldValue::Bytes(v)) if name != "zid" => v.clone(),
            other => panic!(
                "{name} is not the variant its name asks for (`zid` is a Zid, \
                 anything else Bytes): {other:?}"
            ),
        }
    }

    /// The SHM marker's header byte AS STOCK ZENOH EMITS IT.
    ///
    /// `zenoh::put::ext::Shm` and `zenoh::err::ext::Shm` are both
    /// `zextunit!(0x2, true)`, and `iext::id()` folds the mandatory flag into
    /// the byte, so what a real sender puts here is `0x12`.
    ///
    /// This constant exists because R311y597's and R311y605's fixtures used the
    /// BARE `0x02` — a byte stock zenoh never sends — so both witnesses passed
    /// while the walker could not recognise the marker on any real capture.
    /// Building the byte from its three named parts is what stops that
    /// recurring: a fixture that drops the mandatory flag now has to drop a
    /// visible term.
    const SHM_MARKER_BYTE: u8 = crate::ext_header::body_ext_id::SHM | crate::ext_header::EXT_FLAG_M;

    /// R311y597 — an SHM-marked `Put` must NOT present its descriptor as
    /// `payload`.
    ///
    /// The two assertions are different claims and both are needed. That the
    /// bytes are named `shm_descriptor` is what stops a reader taking an
    /// address for content. That they are `Opaque` rather than `Bytes` is what
    /// stops the OTHER misreading — a consumer seeing decoded-looking bytes and
    /// concluding the interior was understood, when wz and stock zenoh put
    /// incompatible layouts here and nothing on the wire tells them apart.
    #[test]
    fn an_shm_marked_put_does_not_call_its_descriptor_a_payload() {
        let descriptor = [0x04u8, 0x07, 0x00];
        let marked = msg_put_sliced(
            &[ext_unit(SHM_MARKER_BYTE, false)],
            &[(
                u64::from(crate::put_payload::SLICE_KIND_SHM_PTR),
                &descriptor,
            )],
        );

        let mut w = SpanCursor::new(&marked);
        let fields = walk_msg_put(&mut w).expect("an SHM-marked put must still walk");
        let root = group("MsgPut", 0, marked.len(), fields);

        assert!(
            root.find("payload").is_none(),
            "the descriptor must not be reachable under the name `payload`",
        );
        assert!(
            root.find("payload_len").is_none(),
            "a sliced put has no inline length: the count and the elements replace it",
        );
        assert_eq!(uint(&root, "slice_count"), 1);
        let shm = root
            .find("shm_descriptor")
            .expect("the descriptor must be named");
        assert_eq!(
            shm.value,
            FieldValue::Opaque,
            "the interior must not be claimed as understood",
        );
        assert_eq!(
            shm.span.end - shm.span.start,
            descriptor.len(),
            "the span must still account for every byte",
        );
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");
    }

    /// A sliced `Put` is walked as its codec reads it: the same elements in the
    /// same order, ending at the same byte. A RAW slice keeps its bytes, a
    /// shared-memory slice reports an opaque descriptor, and a kind this node
    /// does not know keeps its bytes too, because the codec reads any kind and
    /// refusing one is the host's decision.
    #[test]
    fn a_sliced_put_is_walked_to_the_same_end_the_codec_reads_to() {
        let raw_kind = u64::from(crate::put_payload::SLICE_KIND_RAW);
        let shm_kind = u64::from(crate::put_payload::SLICE_KIND_SHM_PTR);
        let marked = msg_put_sliced(
            &[ext_unit(SHM_MARKER_BYTE, false)],
            &[
                (raw_kind, b"hi"),
                (shm_kind, &[0x04, 0x07, 0x00]),
                (7, b"odd"),
            ],
        );

        let mut w = SpanCursor::new(&marked);
        let root = group(
            "MsgPut",
            0,
            marked.len(),
            walk_msg_put(&mut w).expect("a sliced put walks"),
        );
        assert_eq!(uint(&root, "slice_count"), 3);
        let FieldValue::Nested(entries) = &root.find("slices").expect("slices").value else {
            panic!("the slices are a group");
        };
        assert_eq!(entries.len(), 3);
        assert_eq!(raw(&entries[0], "bytes"), b"hi".to_vec());
        assert_eq!(
            entries[1].find("shm_descriptor").map(|f| &f.value),
            Some(&FieldValue::Opaque)
        );
        assert!(entries[1].find("bytes").is_none());
        assert_eq!(uint(&entries[2], "kind"), 7);
        assert_eq!(raw(&entries[2], "bytes"), b"odd".to_vec());

        let mut c = SceCursor::new(&marked);
        let m = wz_codecs::lent::MsgPut::decode(&mut c).expect("the codec reads it too");
        let slices = match &m.extensions_has_0x12 {
            wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 { slices, .. } => {
                Some(slices.len())
            }
            wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { .. } => None,
        };
        assert_eq!(slices, Some(3));
        assert_eq!(
            w.remaining(),
            c.remaining(),
            "the walker and the codec must stop at the same byte"
        );
    }

    /// The protocol bounds a Put's slices only by their `u32` count, so the
    /// walker reads past the four a node stores exactly as the wire judge (the
    /// generated view, which stores nothing) does for an observer, whose read
    /// judges no extension: the marker is mandatory, and a participant built
    /// without shared memory refuses the Put for it at any count, and a cut element reports its
    /// own truncation in both. The control is the storing decode at `Node`,
    /// which holds four slices: it refuses the five the view accepts with
    /// `CapacityExceeded`, the one refusal a storing form adds (ADR 0077
    /// section 7), and four fit there too.
    #[test]
    fn a_sliced_put_past_the_node_capacity_is_read_as_the_wire_says() {
        let marker = [ext_unit(SHM_MARKER_BYTE, false)];
        let slice =
            |n: usize| -> Vec<(u64, &'static [u8])> { (0..n).map(|_| (0u64, &b"a"[..])).collect() };
        let answers = |bytes: &[u8]| {
            let walked = walk_msg_put(&mut SpanCursor::new(bytes)).err();
            let wire =
                wz_codecs::msg_put::MsgPutView::decode(&mut SceCursor::new(bytes).observing())
                    .err();
            (walked, wire)
        };
        let stored =
            |bytes: &[u8]| wz_codecs::lent::MsgPut::decode(&mut SceCursor::new(bytes)).err();

        let four = msg_put_sliced(&marker, &slice(4));
        assert_eq!(answers(&four), (None, None), "four slices are a Put");
        assert_eq!(
            wz_codecs::msg_put::MsgPutView::decode(&mut SceCursor::new(&four)).err(),
            (!cfg!(feature = "transport-shm")).then_some(CodecError::ChainEntryRefused),
            "a participant takes the marker only where it is built with shared memory"
        );
        assert_eq!(stored(&four), None, "a node stores four slices");

        let five = msg_put_sliced(&marker, &slice(5));
        assert_eq!(answers(&five), (None, None), "five slices are a Put too");
        assert_eq!(
            stored(&five),
            Some(CodecError::CapacityExceeded),
            "a node stores four slices and refuses the fifth as storage"
        );

        // A count of five whose fifth element is cut short: the truncation is
        // what both report, since no count is refused.
        let mut cut = msg_put_sliced(&marker, &slice(5));
        cut.truncate(cut.len() - 1);
        let (walked, wire) = answers(&cut);
        assert!(walked.is_some(), "a cut element is refused");
        assert_eq!(
            walked, wire,
            "the walker reports the truncation the view reports"
        );
    }

    /// The header byte's four fields, split the way zenoh splits them.
    ///
    /// The walker reported `header & 0x1F` as `ext_id`, so the MANDATORY flag
    /// was folded into the id and never appeared as a field of its own. That is
    /// what made the two SHM legs above pass on a byte no sender emits: their
    /// `0x02` was the only value the mis-masked id could still match.
    ///
    /// Asserted on the MANDATORY marker specifically, because a non-mandatory
    /// extension has the same id under either mask and cannot fail here.
    #[test]
    fn a_mandatory_extensions_id_is_four_bits_and_its_flag_is_its_own_field() {
        let marked = msg_put_sliced(&[ext_unit(SHM_MARKER_BYTE, false)], &[]);
        let mut w = SpanCursor::new(&marked);
        let root = group(
            "MsgPut",
            0,
            marked.len(),
            walk_msg_put(&mut w).expect("walk"),
        );

        assert_eq!(
            bits_of(&root, "ext_id"),
            crate::ext_header::body_ext_id::SHM as u64,
            "the id field is four bits; the mandatory flag is not part of it",
        );
        let m = root
            .find("ext")
            .and_then(|e| e.find("m"))
            .expect("the mandatory flag must be a field");
        assert_eq!(
            m.value,
            FieldValue::Flag(true),
            "the mandatory bit is the input to the R311y630 admission rule and \
             must be readable",
        );
    }

    /// The wire's own extension NAME, for the two `Request` extensions that
    /// answer opposite questions about a query.
    ///
    /// `Budget` (`0x5`) and `Timeout` (`0x6`) are both `zextz64`, so before the
    /// carrier reached the entry walker they rendered as `ext_id 5, value 3` and
    /// `ext_id 6, value 3` — every byte accounted for, and nothing that told a
    /// reader which of "stop after three replies" and "stop after three
    /// milliseconds" they were looking at.
    #[test]
    fn a_requests_budget_and_timeout_are_named_not_just_numbered() {
        let query = concat(&[alloc::vec![0x03u8], vle(0)]);
        let bytes = concat(&[
            alloc::vec![0x1Cu8 | 0x80],
            vle(7),
            wireexpr(0, None),
            ext_zint(0x5, true, 3),
            ext_zint(0x6, false, 3),
            query,
        ]);

        let f = agree(
            "Request",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Request::decode(&mut c).expect("codec rejected");
                b.len() - c.remaining()
            },
            walk_request,
        );

        let named: Vec<(String, u64)> = f
            .find("extensions")
            .and_then(|e| match &e.value {
                FieldValue::Nested(entries) => Some(entries),
                _ => None,
            })
            .expect("the chain must be walked")
            .iter()
            .map(|entry| {
                let name = match entry.find("ext_name").map(|f| &f.value) {
                    Some(FieldValue::Label(s)) => alloc::string::String::from(s.as_ref()),
                    other => panic!("an entry carried no ext_name: {other:?}"),
                };
                (name, uint(entry, "value"))
            })
            .collect();

        assert_eq!(
            named,
            alloc::vec![
                (alloc::string::String::from("budget"), 3),
                (alloc::string::String::from("timeout"), 3),
            ],
            "the two extensions must be told apart by name, not left as ids",
        );
    }

    /// The CARRIER decides the name, and `0x3` is the case that proves it: the
    /// same id is `node_id` on a `Push` and `responder_id` on a `Response`.
    ///
    /// One walker with no carrier could only ever answer one of these, so this
    /// is the leg that fails if the carrier is ever dropped back out of the
    /// entry walker — which a single-carrier test would not notice.
    #[test]
    fn one_id_is_named_by_the_message_it_was_read_from() {
        // `NodeId` is `zextz64!(0x3, true)`, so its header byte carries the
        // mandatory flag. Writing the fixture without it produced `None` here,
        // which is the corrected key catching a fixture written against the old
        // one — the same mistake, one round later, in this very test.
        let push = concat(&[
            alloc::vec![0x1Du8 | 0x80],
            wireexpr(1, None),
            ext_zint(0x3 | crate::ext_header::EXT_FLAG_M, false, 9),
            msg_put(None, None, &[], b"x"),
        ]);
        let mut w = SpanCursor::new(&push);
        let f = group("Push", 0, push.len(), walk_push(&mut w).expect("walk"));
        assert_eq!(
            f.find("ext_name").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("node_id"))),
        );

        // The same id, the same z64 encoding would be WRONG here: upstream's
        // `ResponderId` is a ZBuf, so the byte differs in its encoding bits too
        // and a reader keyed on the id alone would call this a node id.
        let response = concat(&[
            alloc::vec![0x1Bu8 | 0x80],
            vle(1),
            wireexpr(0, None),
            ext_zbuf(0x3, false, &[0xAA, 0xBB]),
            concat(&[
                alloc::vec![0x04u8],
                alloc::vec![0x01u8],
                msg_put(None, None, &[], b"v"),
            ]),
        ]);
        let mut w = SpanCursor::new(&response);
        let f = group(
            "Response",
            0,
            response.len(),
            walk_response(&mut w).expect("walk"),
        );
        assert_eq!(
            f.find("ext_name").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("responder_id"))),
        );
    }

    /// An extension this build has no name for carries NO `ext_name` field —
    /// not an empty one and not a guessed one.
    ///
    /// A chain is exactly where a later-vintage peer puts something this reader
    /// has never heard of, so the absent case is the ordinary one. A reader
    /// handed a synthesised placeholder could not tell a real extension from
    /// this build's ignorance of a newer one.
    #[test]
    fn an_extension_this_build_cannot_name_carries_no_name() {
        let push = concat(&[
            alloc::vec![0x1Du8 | 0x80],
            wireexpr(1, None),
            ext_zint(0x0A, false, 1),
            msg_put(None, None, &[], b"x"),
        ]);
        let mut w = SpanCursor::new(&push);
        let f = group("Push", 0, push.len(), walk_push(&mut w).expect("walk"));
        assert!(
            f.find("ext_name").is_none(),
            "an unnameable extension must not be handed a plausible name",
        );
        // But it is still ACCOUNTED FOR: the id and the value are there.
        assert_eq!(bits_of(&f, "ext_id"), 0x0A);
    }

    /// R311y505's rule reaching the field layer: the SHM marker is matched by
    /// its full IDENTITY, so a different extension that merely shares the id
    /// does not make the walker rename a payload.
    ///
    /// The bare `0x02` UNIT byte this builds is precisely what the two legs
    /// above used to build. It is not zenoh's SHM marker, so the payload must
    /// stay a payload — and that is what makes those legs' `0x12` a real
    /// discriminator rather than a value the walker would accept either way.
    #[test]
    fn an_ext_sharing_the_shm_id_without_its_flag_is_not_the_marker() {
        let body = b"real data";
        let plain = msg_put(
            None,
            None,
            &[ext_unit(crate::ext_header::body_ext_id::SHM, false)],
            body,
        );

        let mut w = SpanCursor::new(&plain);
        let root = group(
            "MsgPut",
            0,
            plain.len(),
            walk_msg_put(&mut w).expect("walk"),
        );

        assert_eq!(
            raw(&root, "payload"),
            body.to_vec(),
            "only the mandatory UNIT marker means the slot holds an address",
        );
        assert!(root.find("shm_descriptor").is_none());
        // And this build does not NAME it either, which is the same judgement
        // reached twice rather than two judgements that happen to agree:
        // `ext_name` and the SHM check are both keyed on the eid, so a table
        // that ignored the mandatory bit would have called these bytes `shm`
        // while the slot beside them stayed a `payload`.
        assert!(
            root.find("ext_name").is_none(),
            "upstream declares no non-mandatory `0x2` UNIT extension on a Put",
        );
    }

    /// The CONTROL for the leg above: the same message shape with a chain that
    /// carries no SHM marker is still a payload. Without this, renaming every
    /// payload unconditionally would pass.
    #[test]
    fn a_put_without_the_shm_marker_still_has_a_payload() {
        let body = b"real data";
        let plain = msg_put(None, None, &[ext_unit(0x01, false)], body);

        let mut w = SpanCursor::new(&plain);
        let fields = walk_msg_put(&mut w).expect("walk");
        let root = group("MsgPut", 0, plain.len(), fields);

        assert_eq!(raw(&root, "payload"), body.to_vec());
        assert!(
            root.find("shm_descriptor").is_none(),
            "an unmarked put must not claim an SHM descriptor",
        );
    }

    /// R311y605 (F3) — `walk_err`'s SHM path, which was UNWITNESSED.
    ///
    /// `payload_or_shm_descriptor` was applied to both `walk_msg_put` and
    /// `walk_err` in R311y597 and only the Put got a test. The Err arm is the
    /// same three lines over a DIFFERENT header layout — Err has no `T`
    /// timestamp bit, so its `E` and `Z` bits sit where Put's `E` and `Z` do
    /// but the body in between differs, and a walker that read Put's shape
    /// here would find the chain at the wrong offset and report no marker.
    /// That failure mode is silent: no marker means the descriptor is called a
    /// payload, which is exactly the misreading R311y597 closed for Put.
    #[test]
    fn an_shm_marked_err_does_not_call_its_descriptor_a_payload_either() {
        let descriptor = [0x04u8, 0x07, 0x00];
        // Err: MID 0x05, Z set (the chain carries the marker), E clear.
        let marked = concat(&[
            alloc::vec![0x05u8 | 0x80],
            ext_unit(SHM_MARKER_BYTE, false),
            vle(descriptor.len() as u64),
            descriptor.to_vec(),
        ]);

        let mut w = SpanCursor::new(&marked);
        let fields = walk_err(&mut w).expect("an SHM-marked err must still walk");
        let root = group("Err", 0, marked.len(), fields);

        assert!(
            root.find("payload").is_none(),
            "the descriptor must not be reachable under the name `payload`",
        );
        let shm = root
            .find("shm_descriptor")
            .expect("the descriptor must be named");
        assert_eq!(shm.value, FieldValue::Opaque);
        assert_eq!(shm.span.end - shm.span.start, descriptor.len());
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");

        // CONTROL: the same shape with a non-SHM ext id is still a payload, so
        // an arm that renamed every Err payload unconditionally fails here.
        let body = b"real data";
        let plain = concat(&[
            alloc::vec![0x05u8 | 0x80],
            ext_unit(0x01, false),
            vle(body.len() as u64),
            body.to_vec(),
        ]);
        let mut w = SpanCursor::new(&plain);
        let fields = walk_err(&mut w).expect("walk");
        let root = group("Err", 0, plain.len(), fields);
        assert_eq!(raw(&root, "payload"), body.to_vec());
        assert!(root.find("shm_descriptor").is_none());
    }

    /// R311y605 (F4) — the linkstate walker reads a topology past what a node
    /// stores, PINNED.
    ///
    /// The protocol bounds the list by nothing (its count is a `u64`), so the
    /// walker reads every entry, as the wire judge (the generated view, which
    /// stores nothing) does: refusing to render a large topology would hide
    /// exactly what an analyst opened the capture for. The storing decode at
    /// `Node` holds 64 entries and refuses the 65th as `CapacityExceeded`, the
    /// one refusal a storing form adds, and only for a frame the view accepts
    /// (ADR 0077 section 7).
    ///
    /// All three are asserted on the SAME bytes, so a future round that put a
    /// cap back into the walker reds here.
    #[test]
    fn the_linkstate_walker_reads_a_topology_a_node_does_not_store() {
        use wz_codecs::lent::LinkstateList;

        // 65 entries: one past the codec's cap. Only the COUNT prefix is
        // hand-written — each record's bytes come from the `Linkstate` codec's
        // own encode, because the list codec cannot ENCODE 65 either and a
        // hand-laid record would test the walker against my reading of the
        // layout (the first attempt at this fixture omitted `links_len` and the
        // walker was right to refuse it).
        const N: usize = 65;
        let one = wz_codecs::lent::Linkstate {
            options: 0,
            psid: 7,
            sn: 1,
            zid_len: Default::default(),
            zid: Default::default(),
            whatami: Default::default(),
            num_locators: Default::default(),
            locators: Default::default(),
            links_len: 0,
            options_h: wz_codecs::linkstate::LinkstateOptionsH::NotH {
                links: wz_codecs::Bounded::new(sce_forge_runtime::codec::BoundedList::new())
                    .unwrap(),
            },
        }
        .encode_to_vec();
        let mut body = vle(N as u64);
        for _ in 0..N {
            body.extend_from_slice(&one);
        }

        // The wire judge reads it; the storing decode at `Node` refuses it as storage.
        let mut c = SceCursor::new(&body);
        wz_codecs::linkstate_list::LinkstateListView::decode(&mut c)
            .expect("a 65-entry advertisement is a LinkStateList");
        assert_eq!(c.remaining(), 0, "the wire judge left bytes unread");
        assert_eq!(
            LinkstateList::decode(&mut SceCursor::new(&body)).err(),
            Some(CodecError::CapacityExceeded),
            "a node stores 64 entries and refuses the 65th as storage"
        );

        // The WALKER reads it, and reads all 65.
        let mut w = SpanCursor::new(&body);
        let fields = walk_linkstate_list(&mut w).expect("the walker must accept it");
        let root = group("linkstate", 0, w.offset(), fields);
        let entries = match root.find("link_states").map(|f| &f.value) {
            Some(FieldValue::Nested(v)) => v.len(),
            other => panic!("link_states is not nested: {other:?}"),
        };
        assert_eq!(
            entries, N,
            "the walker must render every entry, not the codec's first 64"
        );
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");

        // CONTROL: at 64 the node stores it too, so the refusal above is the
        // capacity and not the storing decode reading a different layout.
        let mut body64 = vle(64);
        for _ in 0..64usize {
            body64.extend_from_slice(&one);
        }
        let mut c = SceCursor::new(&body64);
        let by_codec = LinkstateList::decode(&mut c).expect("a node stores 64 entries");
        assert_eq!(by_codec.link_states.len(), 64);
        let mut w = SpanCursor::new(&body64);
        walk_linkstate_list(&mut w).expect("the walker reads 64 too");
        assert_eq!(w.remaining(), 0);
    }

    /// A link weight wider than `u16` must TRUNCATE, the way upstream truncates
    /// it, rather than cost the reader the whole topology.
    ///
    /// `zenoh/src/net/codec/linkstate.rs:125` reads the weight as
    /// `let w: u16 = codec.read(reader)?` on the plain `Zenoh080`, whose
    /// `uint_impl!(u16)` derive is `let x: u64 = self.read(reader)?;
    /// Ok(x as u16)`. It TRUNCATES; the codec that REFUSES an out-of-range zint
    /// is `Zenoh080Bounded<u16>`, and this field does not select it.
    #[test]
    fn a_link_weight_wider_than_u16_is_truncated_the_way_upstream_truncates_it() {
        use wz_codecs::lent::LinkstateList;

        // count=1 / options=WGT / psid=3 / sn=0 / links_len=1 / links=[5] /
        // weights=[65537]. 65537 is VLE 0x81 0x80 0x04 and truncates to 1.
        let body: Vec<u8> = alloc::vec![0x01, 0x08, 0x03, 0x00, 0x01, 0x05, 0x81, 0x80, 0x04];

        let mut w = SpanCursor::new(&body);
        let fields = walk_linkstate_list(&mut w).expect("the walker must read what upstream reads");
        let root = group("linkstate", 0, w.offset(), fields);
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");
        let weights = root
            .find("weights")
            .expect("the WGT block must be rendered");
        let got = match &weights.value {
            FieldValue::Nested(v) => match v.first().map(|f| &f.value) {
                Some(FieldValue::Uint(n)) => *n,
                other => panic!("weight is not a uint: {other:?}"),
            },
            other => panic!("weights is not nested: {other:?}"),
        };
        assert_eq!(
            got, 1,
            "65537 truncates to 1, which is the weight every peer folds in"
        );

        // The whole ENVELOPE is what a refusing read costs: `walk_linkstate_body`
        // declines on any parse error, so one wide field turns a full topology
        // advertisement back into the opaque blob R311y597 closed.
        assert!(
            walk_linkstate_body(&body, 0).is_some(),
            "a wide weight must not cost the reader the topology"
        );

        // The generated CODEC is the routing consumer's reader and must accept
        // what upstream folds into its own routing table. It holds the WIRE
        // value — the field's two widths are two facts, and the codec owns the
        // first one.
        let mut c = SceCursor::new(&body);
        let list = LinkstateList::decode(&mut c).expect("upstream decodes this advertisement");
        let wz_codecs::linkstate::LinkstateOptionsH::H { links_weights } =
            &list.link_states[0].options_h
        else {
            panic!("WGT set => weights present");
        };
        let ws = links_weights.second();
        assert_eq!(ws[0].weight, 65537, "the codec reads the zint whole");
        assert_eq!(
            wz_codecs::wire_const::linkstate_weight_from_wire(ws[0].weight),
            1,
            "the VALUE width is applied once, by name, at the consumer boundary"
        );
    }

    /// A sub-codec's span really is that field's bytes: slicing the message at
    /// the span and decoding it STANDALONE must succeed and consume exactly
    /// the span's width. A span that merely starts in the right place passes
    /// the tiling gate and fails this one.
    #[track_caller]
    fn span_redecodes(
        bytes: &[u8],
        span: Span,
        decode: impl FnOnce(&[u8]) -> Result<usize, CodecError>,
    ) {
        let slice = &bytes[span.start..span.end];
        match decode(slice) {
            Ok(consumed) => assert_eq!(
                consumed,
                span.len(),
                "the span is {} bytes but a standalone decode consumed {consumed}",
                span.len()
            ),
            Err(e) => panic!("the span did not re-decode standalone: {e:?}"),
        }
    }

    #[test]
    fn hand_written_vle_anchors_the_width() {
        // 0x80 0x01 is 128 in base-128 VLE: two bytes for a value one byte
        // could hold in raw form. Typed out here rather than produced by the
        // encoder, so the one primitive the walker and the codec share is
        // anchored against something outside both.
        let bytes = [0x80u8, 0x01, 0xEE];
        let mut c = SpanCursor::new(&bytes);
        let (v, f) = c.vle_u64("sn").unwrap();
        assert_eq!(v, 128);
        assert_eq!(f.span, Span { start: 0, end: 2 });
        assert_eq!(vle(128), alloc::vec![0x80, 0x01]);
    }

    #[test]
    fn msg_put_agrees_field_for_field() {
        let zid = [0xAA, 0xBB, 0xCC, 0xDD];
        // The payload is 200 bytes on purpose: `payload_len` then encodes as a
        // TWO-byte VLE. Every scalar in this module is a candidate for being
        // mis-walked as a fixed-width byte, and a fixture whose every value is
        // below 128 cannot tell the two apart — the first damage probe of this
        // gate passed for exactly that reason. Values that straddle the
        // continuation boundary are what give the gate its teeth.
        let payload = alloc::vec![0x5Au8; 200];
        let bytes = msg_put(
            Some((0x0123_4567, &zid)),
            Some((7, Some("json"))),
            &[ext_zint(0x1, true, 500), ext_zbuf(0x4, false, &[9, 9])],
            &payload,
        );
        let f = agree(
            "MsgPut",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let m = wz_codecs::lent::MsgPut::decode(&mut c).expect("codec rejected fixture");
                // Cross-check the codec's own view while it is in scope.
                let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    payload: decoded_payload,
                    ..
                } = &m.extensions_has_0x12
                else {
                    panic!("an inline put carries a payload");
                };
                assert_eq!(decoded_payload.len(), payload.len());
                assert_eq!(m.payload_len, Some(200).into());
                assert_eq!(m.timestamp.as_option().unwrap().time, 0x0123_4567);
                assert_eq!(m.timestamp.as_option().unwrap().zid, &zid);
                assert_eq!(
                    m.encoding
                        .as_option()
                        .unwrap()
                        .schema
                        .as_option()
                        .map(|s| s.into_inner().as_slice()),
                    Some(&b"json"[..])
                );
                b.len() - c.remaining()
            },
            walk_msg_put,
        );
        assert_eq!(uint(&f, "payload_len"), 200);
        assert_eq!(raw(&f, "payload"), payload);
        assert_eq!(uint(&f, "time"), 0x0123_4567);
        assert_eq!(raw(&f, "zid"), zid.to_vec());
        assert_eq!(text(&f, "schema"), "json");
        // The encoding's packed id is (7 << 1) | 1 — the walker splits the
        // carrier into id + has_schema, so the split must reproduce 7.
        assert!(matches!(
            f.find("id").map(|x| &x.value),
            Some(FieldValue::Bits(7))
        ));

        // Every sub-codec span re-decodes standalone.
        let ts = f.find("timestamp").unwrap().span;
        span_redecodes(&bytes, ts, |s| {
            let mut c = SceCursor::new(s);
            wz_codecs::lent::Timestamp::decode(&mut c)?;
            Ok(s.len() - c.remaining())
        });
        let enc = f.find("encoding").unwrap().span;
        span_redecodes(&bytes, enc, |s| {
            let mut c = SceCursor::new(s);
            wz_codecs::lent::Encoding::decode(&mut c)?;
            Ok(s.len() - c.remaining())
        });
        let ext = f.find("ext").unwrap().span;
        span_redecodes(&bytes, ext, |s| {
            let mut c = SceCursor::new(s);
            wz_codecs::lent::ExtEntry::decode(&mut c)?;
            Ok(s.len() - c.remaining())
        });
    }

    #[test]
    fn msg_put_agrees_with_every_optional_absent() {
        // The all-flags-clear arm: a walker that unconditionally reads an
        // optional record would consume more than the codec here.
        let bytes = msg_put(None, None, &[], b"");
        let f = agree(
            "MsgPut",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::MsgPut::decode(&mut c).expect("codec rejected fixture");
                b.len() - c.remaining()
            },
            walk_msg_put,
        );
        assert_eq!(uint(&f, "payload_len"), 0);
        assert!(f.find("timestamp").is_none());
        assert!(f.find("encoding").is_none());
    }

    /// The capacity a node stores of each chain, read back OUT of every lent
    /// form's list type at the `Node` profile, equals
    /// [`crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH`].
    ///
    /// The walker has no cap: the protocol bounds a chain by nothing, and the
    /// dissector reads it to the entry whose `Z` flag is clear. The constant is
    /// what the tests that build a chain one entry past a node's storage use to
    /// size it, so a deploy file with another capacity reds here rather than
    /// leaving those tests building a chain that fits.
    #[test]
    fn the_node_chain_capacities_match_the_constant() {
        use crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH;

        /// Recover the const-generic capacity from the field's own type.
        fn cap<const N: usize, const MAX: usize, const MIN: usize>(
            _: &wz_codecs::Maybe<
                sce_forge_runtime::codec::Bounded<
                    sce_forge_runtime::codec::BoundedList<
                        wz_codecs::lent::ExtEntry<'_>,
                        N,
                        sce_forge_runtime::portable::Inline,
                    >,
                    MAX,
                    MIN,
                >,
            >,
        ) -> usize {
            N
        }

        /// The same, for a Put, whose chain is held in the arm of its payload's
        /// layout.
        fn cap_put<const N: usize, Slices, Payload>(
            _: &wz_codecs::msg_put::MsgPutExtensionsHas0x12<
                sce_forge_runtime::codec::BoundedList<
                    wz_codecs::lent::ExtEntry<'_>,
                    N,
                    sce_forge_runtime::portable::Inline,
                >,
                Slices,
                Payload,
            >,
        ) -> usize {
            N
        }

        // The network layer.
        assert_eq!(
            cap(&wz_codecs::lent::Push::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Request::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Response::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::ResponseFinal::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Oam::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Interest::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Declare::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );

        // The zenoh-payload layer.
        assert_eq!(
            cap_put(&wz_codecs::lent::MsgPut::default().extensions_has_0x12),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::MsgDel::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Reply::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::Err::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );

        // The four Declare sub-bodies that carry a chain. The first census for
        // this round missed all four; naming them here is what keeps the next
        // reader from repeating it.
        assert_eq!(
            cap(&wz_codecs::lent::DeclQueryable::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::UndeclSubscriber::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::UndeclQueryable::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
        assert_eq!(
            cap(&wz_codecs::lent::UndeclToken::default().extensions),
            NETWORK_EXT_CHAIN_DEPTH
        );
    }

    /// R311y589 — the three rows the entry-flag chain can end on, asserted
    /// against the WIRE JUDGE (the generated view, which stores nothing) and the
    /// WALKER together so "the walker reads the wire as the protocol does" is a
    /// measurement rather than an inspection of two loops that look alike. The
    /// storing decode at `Node` is asserted beside them as the control on what a
    /// node adds: `CapacityExceeded`, and only for a frame the view accepts (ADR
    /// 0077 section 7).
    ///
    /// | row | chain ends because | cursor | walker and view | `Node` |
    /// |-----|--------------------|--------|-----------------|--------|
    /// | 1 | the wire's terminator, one entry past what a node stores | empty | `Ok`, real payload | `CapacityExceeded` |
    /// | 2 | the peer's frame ended mid-chain | empty | `NeedMoreBytes` | — |
    /// | 3 | the wire's terminator, AT what a node stores | empty | `Ok`, real payload | `Ok` |
    ///
    /// Row 3 is the CONTROL on row 1: a storing decode that refused every chain
    /// would satisfy row 1's `CapacityExceeded` and prove nothing. Row 2 is the
    /// DISCRIMINATOR — a failure on this path that R311y582's report to SCE
    /// never named, and the one the pre-fix codec answered `Ok` on.
    #[test]
    fn a_chain_past_the_node_capacity_is_read_as_the_wire_says() {
        let cap = crate::ext_chain::NETWORK_EXT_CHAIN_DEPTH;
        let payload = [0xAAu8, 0xBB, 0xCC];

        // ── Row 1: ONE more extension than a node stores, derived from the
        //    capacity rather than written out. The protocol bounds a chain by
        //    nothing, so the walker and the view read it to the entry whose Z is
        //    clear and then the payload. The filler is id 1 throughout, which no
        //    carrier reads as the shared-memory marker; the last entry is id 3.
        let mut exts: Vec<Vec<u8>> = (0..cap).map(|_| ext_unit(0x1, true)).collect();
        exts.push(ext_unit(0x3, false));
        let over = msg_put(None, None, &exts, &payload);

        let mut w = SpanCursor::new(&over);
        let fields = walk_msg_put(&mut w).expect("a chain past a node's storage is still a chain");
        let root = group("MsgPut", 0, over.len(), fields);
        assert_eq!(raw(&root, "payload"), payload.to_vec());
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");
        {
            let mut c = SceCursor::new(&over);
            let view = wz_codecs::msg_put::MsgPutView::decode(&mut c)
                .expect("the wire judge reads a chain past a node's storage");
            let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 { payload: got, .. } =
                &view.extensions_has_0x12
            else {
                panic!("a chain without the marker leaves the payload inline");
            };
            assert_eq!(got.into_inner(), &payload[..]);
            assert_eq!(c.remaining(), 0, "the wire judge left bytes unread");
        }
        assert_eq!(
            wz_codecs::lent::MsgPut::decode(&mut SceCursor::new(&over)).err(),
            Some(CodecError::CapacityExceeded),
            "a node stores {cap} entries and refuses the next as storage"
        );

        // ── Row 2: the chain is the LAST field and its final entry still says
        //    "continue". `Interest` is exactly that shape, which is why it is
        //    the fixture and `MsgPut` is not: on `MsgPut` a short chain is
        //    masked, because reading `payload_len` hits EOF and fails anyway.
        //    Here nothing follows, so before `ec3b032984` the decode reported a
        //    truncated chain as a FINISHED one — `Ok` with three extensions and
        //    an empty cursor. The chain stops below what a node stores, so the
        //    refusal is the truncation, `NeedMoreBytes`, and not storage.
        let short = concat(&[
            alloc::vec![0x19u8 | 0x80], // Interest, Z set, no C/F body
            vle(5),
            ext_unit(1, true),
            ext_unit(2, true),
            ext_unit(3, true), // says "continue" — and then the frame ends
        ]);
        assert!(
            short.len() < cap + 5,
            "row 2 must stop BELOW what a node stores, or its refusal could be storage"
        );

        let mut w = SpanCursor::new(&short);
        assert_eq!(
            walk_interest(&mut w).err(),
            Some(CodecError::NeedMoreBytes),
            "the walker reported a truncated chain as a finished one"
        );
        {
            let mut c = SceCursor::new(&short);
            assert_eq!(
                wz_codecs::interest::InterestView::decode(&mut c).err(),
                Some(CodecError::NeedMoreBytes),
                "the wire judge reported a truncated chain as a finished one"
            );
        }

        // ── Row 3, THE CONTROL: the chain fills what a node stores EXACTLY and
        //    the last entry clears Z, so the wire itself terminated it. The field
        //    after the chain must still read its own bytes, and the storing
        //    decode at `Node` holds it: row 1's `CapacityExceeded` is the entry
        //    past the capacity, not a refusal of every chain.
        // R311y597 — the filler ids must carry no meaning, because the row is
        // about chain DEPTH. `1..=cap` used to be the range and it contains
        // `0x2`, which in a Put body is the SHM marker's id: the row was
        // building an SHM Put by accident and asserting its descriptor was a
        // payload.
        //
        // The escape it reached for was `(i + 0x10) & 0x1F`, and THAT was worse
        // rather than better — `0x10` is the MANDATORY flag, so `i = 2` produced
        // `0x12`, which is not merely the SHM id but the marker's complete
        // header byte as stock zenoh emits it. It only looked safe because the
        // walker was masking the id with `0x1F` and so read `0x12` as id 18:
        // two defects cancelling, and the fixture certifying the pair.
        //
        // So the filler ids are now chosen by ASKING the table, rather than by
        // arithmetic hoped to land clear of it. A byte the `Put` carrier names
        // nothing for is meaningless by construction, and stays meaningless when
        // upstream adds an extension — the loop moves instead of the comment
        // going stale.
        //
        // The SHM id is left out of the candidates even though the table names
        // nothing for the BARE byte `0x02`. The walker matches the marker on
        // its whole identity (`0x12`) and so reads that byte as a filler, but
        // `msg_put`'s codec matches on the 4-bit id alone and would read the
        // payload after it as a count of slices (open-debt item 860). The row
        // is about chain depth, so it keeps clear of the one input on which the
        // walker and the codec are known to disagree.
        let meaningless: Vec<u8> = (0x00u8..=0x0f)
            .filter(|id| *id != crate::ext_header::body_ext_id::SHM)
            .filter(|id| crate::ext_name::ext_name(crate::ext_name::ExtCarrier::Put, *id).is_none())
            .take(cap)
            .collect();
        assert_eq!(
            meaningless.len(),
            cap,
            "the Put carrier no longer leaves {cap} unassigned UNIT ids; the filler \
             must be chosen from a wider space, not from an assigned one"
        );
        let exact: Vec<Vec<u8>> = meaningless
            .iter()
            .enumerate()
            .map(|(i, id)| ext_unit(*id, i + 1 != cap))
            .collect();
        let ok = msg_put(None, None, &exact, &payload);

        let mut w = SpanCursor::new(&ok);
        let fields = walk_msg_put(&mut w).expect("a chain terminated at a node's capacity walks");
        let root = group("MsgPut", 0, ok.len(), fields);
        assert_eq!(raw(&root, "payload"), payload.to_vec());
        assert_eq!(w.remaining(), 0, "the walker left bytes unread");
        {
            let mut c = SceCursor::new(&ok);
            let m = wz_codecs::lent::MsgPut::decode(&mut c)
                .expect("a node stores a chain of its capacity");
            let wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                extensions,
                payload: got,
            } = &m.extensions_has_0x12
            else {
                panic!("a chain without the marker leaves the payload inline");
            };
            assert_eq!(extensions.as_ref().map_or(0, |e| e.inner().len()), cap);
            assert_eq!(got.into_inner(), &payload[..]);
            assert_eq!(c.remaining(), 0, "the codec left bytes unread");
        }
    }

    #[test]
    fn push_agrees_including_the_keyexpr_suffix() {
        // N set (suffix present), M set (local mapping), Z set (ext chain).
        let long_suffix = alloc::string::String::from_utf8(alloc::vec![b'k'; 130]).unwrap();
        let bytes = concat(&[
            alloc::vec![0x1Du8 | 0x20 | 0x40 | 0x80],
            wireexpr(300, Some(&long_suffix)),
            ext_zint(0x1, false, 2),
            msg_put(None, None, &[], b"x"),
        ]);
        let f = agree(
            "Push",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let p = wz_codecs::lent::Push::decode(&mut c).expect("codec rejected fixture");
                assert_eq!(p.header, 0x1D | 0x20 | 0x40 | 0x80);
                assert!(b.len() - c.remaining() > 130);
                b.len() - c.remaining()
            },
            walk_push,
        );
        assert_eq!(uint(&f, "id"), 300);
        assert_eq!(text(&f, "suffix"), long_suffix);
        assert_eq!(uint(&f, "suffix_len"), 130);
        assert_eq!(raw(&f, "payload"), b"x".to_vec());
        // The keyexpr's span is the wireexpr's own bytes and nothing else.
        let ke = f.find("keyexpr").unwrap().span;
        span_redecodes(&bytes, ke, |s| {
            let mut c = SceCursor::new(s);
            wz_codecs::lent::Wireexpr::decode(&mut c, 1, 1)?;
            Ok(s.len() - c.remaining())
        });
        // The suffix's own span is 130 bytes wide, so a walker that read the
        // length prefix as a single byte would land 129 bytes short of it.
        assert_eq!(f.find("suffix").unwrap().span.len(), 130);
    }

    #[test]
    fn push_agrees_with_a_del_body_and_no_suffix() {
        let bytes = concat(&[
            alloc::vec![0x1Du8],
            wireexpr(11, None),
            msg_del(Some((42, &[1, 2])), &[]),
        ]);
        let f = agree(
            "Push",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Push::decode(&mut c).expect("codec rejected fixture");
                b.len() - c.remaining()
            },
            walk_push,
        );
        assert_eq!(uint(&f, "id"), 11);
        assert!(f.find("suffix").is_none());
        assert!(f.find("del").is_some(), "the del arm was not taken");
        assert_eq!(uint(&f, "time"), 42);
    }

    #[test]
    fn request_agrees_with_a_query_body() {
        let params = alloc::vec![b'p'; 150];
        let query = concat(&[
            alloc::vec![0x03u8 | 0x20 | 0x40],
            alloc::vec![0x02u8],
            vle(params.len() as u64),
            params.clone(),
        ]);
        let bytes = concat(&[
            alloc::vec![0x1Cu8 | 0x20],
            vle(9001),
            wireexpr(0, Some("k/e")),
            query,
        ]);
        let f = agree(
            "Request",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let r = wz_codecs::lent::Request::decode(&mut c).expect("codec rejected");
                assert_eq!(r.rid, 9001);
                b.len() - c.remaining()
            },
            walk_request,
        );
        assert_eq!(uint(&f, "rid"), 9001);
        assert_eq!(text(&f, "suffix"), "k/e");
        assert_eq!(uint(&f, "consolidation"), 2);
        assert_eq!(label_of(&f, "consolidation_name"), "Monotonic");
        assert_eq!(raw(&f, "parameters"), params);
        assert_eq!(uint(&f, "parameters_len"), 150);
    }

    #[test]
    fn response_agrees_with_a_reply_body() {
        let reply = concat(&[
            alloc::vec![0x04u8 | 0x20],
            alloc::vec![0x01u8],
            msg_put(None, None, &[], b"v"),
        ]);
        let bytes = concat(&[
            alloc::vec![0x1Bu8 | 0x20 | 0x40],
            vle(77),
            wireexpr(2, Some("r")),
            reply,
        ]);
        let f = agree(
            "Response",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let r = wz_codecs::lent::Response::decode(&mut c).expect("codec rejected");
                assert_eq!(r.request_id, 77);
                b.len() - c.remaining()
            },
            walk_response,
        );
        assert_eq!(uint(&f, "request_id"), 77);
        assert!(f.find("reply").is_some(), "the reply arm was not taken");
        assert_eq!(uint(&f, "consolidation"), 1);
        assert_eq!(label_of(&f, "consolidation_name"), "None");
        assert_eq!(raw(&f, "payload"), b"v".to_vec());
    }

    /// Every consolidation value a `Query` or a `Reply` can carry reads as the
    /// word of the mode zenoh numbers it, and a value zenoh does not number
    /// keeps its raw value and gets no word. Each leg names the word it
    /// expects, so a table shifted by one slot (pico's numbering) reds here.
    /// The values at and past 0x80 are z64s of two bytes or more, and the
    /// tiling assertion holds the field to all of them.
    #[test]
    fn a_consolidation_byte_is_named_as_zenoh_numbers_it() {
        for (byte, word) in [
            (0u64, Some("Auto")),
            (1, Some("None")),
            (2, Some("Monotonic")),
            (3, Some("Latest")),
            (4, None),
            (0x7F, None),
            (0x80, None),
            (0xFF, None),
            (0x4000, None),
            (u64::MAX, None),
        ] {
            let query = concat(&[alloc::vec![0x03u8 | 0x20], vle(byte)]);
            let reply = concat(&[
                alloc::vec![0x04u8 | 0x20],
                vle(byte),
                msg_put(None, None, &[], b"v"),
            ]);
            type Walk = fn(&mut SpanCursor<'_>) -> Result<Vec<Field>, CodecError>;
            for (name, bytes, walk) in [
                ("Query", &query, walk_query as Walk),
                ("Reply", &reply, walk_reply as Walk),
            ] {
                let mut c = SpanCursor::new(bytes);
                let fields = walk(&mut c).expect("the walker rejected the fixture");
                let f = group(name, 0, c.offset(), fields);
                assert_tiles(&f, 0, bytes.len());
                assert_eq!(uint(&f, "consolidation"), byte, "{name} {byte:#04x}");
                match word {
                    Some(w) => {
                        assert_eq!(label_of(&f, "consolidation_name"), w, "{name} {byte:#04x}")
                    }
                    None => assert!(
                        f.find("consolidation_name").is_none(),
                        "{name} {byte:#04x} must carry no word"
                    ),
                }
            }
        }
    }

    /// A consolidation value of 0x80 or more is read as the z64 upstream reads
    /// (`commons/zenoh-codec/src/zenoh/query.rs` @
    /// `let v: u64 = self.read(&mut *reader)?;`, called for the Reply too):
    /// the field spans its continuation byte, the Query's parameters and the
    /// Reply's put start after it, and the generated codec ends where the
    /// walker does. A one-byte reader takes `0x01` for the parameters' length
    /// and the put's header, so the parameters and the payload would differ.
    #[test]
    fn a_consolidation_value_past_one_byte_is_read_as_upstream_reads_it() {
        const MODE: u64 = 0x80;
        let params = b"k=v".to_vec();
        let query = concat(&[
            alloc::vec![0x03u8 | 0x20 | 0x40],
            vle(MODE),
            vle(params.len() as u64),
            params.clone(),
        ]);
        let f = agree(
            "Query",
            &query,
            |b| {
                let mut c = SceCursor::new(b);
                let q = wz_codecs::lent::Query::decode(&mut c).expect("codec rejected");
                assert_eq!(
                    q.consolidation,
                    Some(MODE).into(),
                    "the codec's Query value"
                );
                assert_eq!(q.parameters_len, Some(params.len() as u64).into());
                b.len() - c.remaining()
            },
            walk_query,
        );
        assert_eq!(uint(&f, "consolidation"), MODE);
        let mode = f.find("consolidation").expect("the field is walked");
        assert_eq!(mode.span.end - mode.span.start, 2, "the z64 of 0x80");
        assert!(f.find("consolidation_name").is_none());
        assert_eq!(uint(&f, "parameters_len"), params.len() as u64);
        assert_eq!(raw(&f, "parameters"), params);

        let reply = concat(&[
            alloc::vec![0x04u8 | 0x20],
            vle(MODE),
            msg_put(None, None, &[], b"v"),
        ]);
        let f = agree(
            "Reply",
            &reply,
            |b| {
                let mut c = SceCursor::new(b);
                let r = wz_codecs::lent::Reply::decode(&mut c).expect("codec rejected");
                assert_eq!(
                    r.consolidation,
                    Some(MODE).into(),
                    "the codec's Reply value"
                );
                b.len() - c.remaining()
            },
            walk_reply,
        );
        assert_eq!(uint(&f, "consolidation"), MODE);
        assert!(f.find("consolidation_name").is_none());
        assert_eq!(raw(&f, "payload"), b"v".to_vec());
        assert!(
            crate::query_mode::ConsolidationMode::from_wire_byte(MODE).is_none(),
            "upstream applies Auto to a value it does not number, which wz \
             spells as no named mode"
        );
    }

    #[test]
    fn response_agrees_with_an_err_body() {
        let err = concat(&[
            alloc::vec![0x05u8 | 0x40],
            encoding(3, None),
            vle(2),
            b"no".to_vec(),
        ]);
        let bytes = concat(&[alloc::vec![0x1Bu8], vle(1), wireexpr(0, None), err]);
        let f = agree(
            "Response",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Response::decode(&mut c).expect("codec rejected");
                b.len() - c.remaining()
            },
            walk_response,
        );
        assert!(f.find("err").is_some(), "the err arm was not taken");
        assert_eq!(raw(&f, "payload"), b"no".to_vec());
    }

    #[test]
    fn response_final_agrees() {
        let bytes = concat(&[
            alloc::vec![0x1Au8 | 0x80],
            vle(4242),
            ext_unit(0x2, true),
            ext_zint(0x3, false, 1),
        ]);
        let f = agree(
            "ResponseFinal",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let r = wz_codecs::lent::ResponseFinal::decode(&mut c).expect("codec rejected");
                assert_eq!(r.request_id, 4242);
                assert_eq!(r.extensions.as_option().unwrap().len(), 2);
                b.len() - c.remaining()
            },
            walk_response_final,
        );
        assert_eq!(uint(&f, "request_id"), 4242);
        // Both entries are present and the chain stopped where Z cleared.
        let exts = f.find("extensions").unwrap();
        match &exts.value {
            FieldValue::Nested(v) => assert_eq!(v.len(), 2, "{v:?}"),
            other => panic!("extensions is not nested: {other:?}"),
        }
    }

    #[test]
    fn interest_agrees_with_a_restricted_body() {
        // C set so the body is present; the body's 0x10 restricts it to a
        // keyexpr, and its own 0x20 says that keyexpr carries a suffix.
        let bytes = concat(&[
            alloc::vec![0x19u8 | 0x20],
            vle(5),
            alloc::vec![0x10u8 | 0x20 | 0x01],
            wireexpr(1, Some("z")),
        ]);
        let f = agree(
            "Interest",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                let i = wz_codecs::lent::Interest::decode(&mut c).expect("codec rejected");
                assert_eq!(i.interest_id, 5);
                b.len() - c.remaining()
            },
            walk_interest,
        );
        assert_eq!(uint(&f, "interest_id"), 5);
        assert_eq!(text(&f, "suffix"), "z");
    }

    #[test]
    fn oam_agrees_across_its_three_body_encodings() {
        for (enc, body, label) in [
            (0u8, Vec::new(), "unit"),
            (1u8, vle(300), "zint"),
            (2u8, concat(&[vle(3), alloc::vec![7, 8, 9]]), "zbuf"),
        ] {
            let bytes = concat(&[alloc::vec![0x1Fu8 | (enc << 5)], vle(1), body]);
            let f = agree(
                "Oam",
                &bytes,
                |b| {
                    let mut c = SceCursor::new(b);
                    wz_codecs::lent::Oam::decode(&mut c).expect("codec rejected fixture");
                    b.len() - c.remaining()
                },
                walk_oam,
            );
            assert_eq!(uint(&f, "id"), 1, "{label}");
            if enc == 1 {
                assert_eq!(uint(&f, "value"), 300, "{label}");
            }
            if enc == 2 {
                assert_eq!(raw(&f, "value"), alloc::vec![7, 8, 9], "{label}");
            }
        }
    }

    #[test]
    fn declare_agrees_across_every_sub_mid() {
        // (sub-MID, body bytes, a field the walker must surface)
        let cases: [(u8, Vec<u8>, &str); 9] = [
            (0, concat(&[vle(1), wireexpr(0, Some("a"))]), "suffix"),
            (1, vle(2), "id"),
            (2, concat(&[vle(3), wireexpr(0, Some("b"))]), "suffix"),
            (3, vle(4), "id"),
            (4, concat(&[vle(5), wireexpr(0, Some("c"))]), "suffix"),
            (5, vle(6), "id"),
            (6, concat(&[vle(7), wireexpr(0, Some("d"))]), "suffix"),
            (7, vle(8), "id"),
            (26, Vec::new(), "header"),
        ];
        for (sub_mid, body, must_have) in cases {
            // 0x20 on the sub-header is the wireexpr's N flag for the arms
            // that carry one, and inert for the ones that do not.
            let sub_header = if body.is_empty() {
                sub_mid
            } else {
                sub_mid | 0x20
            };
            let bytes = concat(&[
                alloc::vec![0x1Eu8 | 0x20],
                vle(99),
                alloc::vec![sub_header],
                body,
            ]);
            let f = agree(
                "Declare",
                &bytes,
                |b| {
                    let mut c = SceCursor::new(b);
                    wz_codecs::lent::Declare::decode(&mut c)
                        .unwrap_or_else(|e| panic!("codec rejected sub-MID {sub_mid}: {e:?}"));
                    b.len() - c.remaining()
                },
                walk_declare,
            );
            assert_eq!(uint(&f, "interest_id"), 99, "sub-MID {sub_mid}");
            assert!(
                f.find(must_have).is_some(),
                "sub-MID {sub_mid} did not surface {must_have}: {f:?}"
            );
        }
    }

    /// Whether the generated codec decoded this declaration's key expression
    /// into its `WireexprLocal` arm, which is the arm the codec files an `M=1`
    /// reference under.
    fn declared_arm_is_local(declare: &wz_codecs::lent::Declare<'_>) -> bool {
        use wz_codecs::lent::DeclareVariant as V;
        let keyexpr = match &declare.body {
            V::CodecZenohDeclKexpr(b) => &b.keyexpr,
            V::CodecZenohDeclSubscriber(b) => &b.keyexpr,
            V::CodecZenohDeclQueryable(b) => &b.keyexpr,
            V::CodecZenohDeclToken(b) => &b.keyexpr,
            other => panic!("not a declaration that names a key expression: {other:?}"),
        };
        matches!(
            keyexpr.body,
            wz_codecs::lent::WireexprVariant::WireexprLocal(_)
        )
    }

    /// `mapping` IS THE M BIT OF THE HEADER THAT CARRIES THE KEY EXPRESSION, on
    /// every message that has one, and it is the arm the generated codec files
    /// the same bytes under.
    ///
    /// Upstream reads a set M as `Mapping::Sender`, the ids the sender declared,
    /// and a clear one as `Mapping::Receiver`, the ids the receiver declared
    /// (`commons/zenoh-codec/src/network/push.rs` @ `wire_expr.mapping = if imsg::has_flag(self.header, flag::M) {`,
    /// and the flag's own definition,
    /// `commons/zenoh-protocol/src/network/push.rs` @ `if M==1 then key expr mapping is the one declared by the sender, else it is the one declared by the receiver`).
    /// This tree's codec files an `M=1` reference under `WireexprLocal` (the
    /// sender's own ids), so the value the walk records is `1` for it and `0`
    /// for `WireexprNonlocal`. The bit is not inverted anywhere on that path:
    /// each row below reads the same bytes three ways, the header bit it set,
    /// the walker's node, and the codec's arm, and they have to agree for both
    /// settings of the bit. The Push, Request and Response rows are the
    /// network messages; the three declarations are the ones whose header has
    /// the bit (`commons/zenoh-codec/src/network/declare.rs` @ `wire_expr.mapping = if imsg::has_flag(self.header, subscriber::flag::M) {`).
    #[test]
    fn mapping_is_the_m_bit_of_the_header_that_carries_the_key_expression() {
        use wz_codecs::lent::WireexprVariant;
        let is_local =
            |w: &wz_codecs::lent::Wireexpr<'_>| matches!(w.body, WireexprVariant::WireexprLocal(_));
        for m in 0u8..=1 {
            let want = u64::from(m);

            let push = concat(&[
                alloc::vec![0x1Du8 | 0x20 | (m << 6)],
                wireexpr(7, Some("k")),
                msg_put(None, None, &[], b"x"),
            ]);
            let f = agree(
                "Push",
                &push,
                |b| {
                    let mut c = SceCursor::new(b);
                    let p = wz_codecs::lent::Push::decode(&mut c).expect("codec rejected");
                    assert_eq!(is_local(&p.keyexpr), m == 1, "Push M={m}: the codec's arm");
                    b.len() - c.remaining()
                },
                walk_push,
            );
            assert_eq!(bits_of(&f, "mapping"), want, "Push M={m}");

            let request = concat(&[
                alloc::vec![0x1Cu8 | 0x20 | (m << 6)],
                vle(9),
                wireexpr(7, Some("k")),
                concat(&[
                    alloc::vec![0x03u8 | 0x20 | 0x40],
                    alloc::vec![0x02u8],
                    vle(1),
                    b"p".to_vec(),
                ]),
            ]);
            let f = agree(
                "Request",
                &request,
                |b| {
                    let mut c = SceCursor::new(b);
                    let r = wz_codecs::lent::Request::decode(&mut c).expect("codec rejected");
                    assert_eq!(
                        is_local(&r.keyexpr),
                        m == 1,
                        "Request M={m}: the codec's arm"
                    );
                    b.len() - c.remaining()
                },
                walk_request,
            );
            assert_eq!(bits_of(&f, "mapping"), want, "Request M={m}");

            let response = concat(&[
                alloc::vec![0x1Bu8 | 0x20 | (m << 6)],
                vle(77),
                wireexpr(7, Some("k")),
                concat(&[
                    alloc::vec![0x04u8 | 0x20],
                    alloc::vec![0x01u8],
                    msg_put(None, None, &[], b"v"),
                ]),
            ]);
            let f = agree(
                "Response",
                &response,
                |b| {
                    let mut c = SceCursor::new(b);
                    let r = wz_codecs::lent::Response::decode(&mut c).expect("codec rejected");
                    assert_eq!(
                        is_local(&r.keyexpr),
                        m == 1,
                        "Response M={m}: the codec's arm"
                    );
                    b.len() - c.remaining()
                },
                walk_response,
            );
            assert_eq!(bits_of(&f, "mapping"), want, "Response M={m}");

            // An Interest's restricted key: the M bit is bit 6 of the body's
            // options byte, not of the Interest header (whose bit 6 is FUTURE),
            // and upstream reads it the same way
            // (`commons/zenoh-codec/src/network/interest.rs` @ `we.mapping = if options.mapping() {`).
            let interest = concat(&[
                alloc::vec![0x19u8 | 0x20],
                vle(5),
                alloc::vec![0x01u8 | 0x10 | 0x20 | (m << 6)],
                wireexpr(7, Some("k")),
            ]);
            let f = agree(
                "Interest",
                &interest,
                |b| {
                    let mut c = SceCursor::new(b);
                    let i = wz_codecs::lent::Interest::decode(&mut c).expect("codec rejected");
                    let Some(wz_codecs::interest::InterestHeaderCOrF::C { body }) =
                        &i.header_c_or_f
                    else {
                        panic!("C set: the C arm holds the body");
                    };
                    let keyexpr = body.keyexpr.as_option().expect("R set: a key");
                    assert_eq!(is_local(keyexpr), m == 1, "Interest M={m}: the codec's arm");
                    b.len() - c.remaining()
                },
                walk_interest,
            );
            assert_eq!(bits_of(&f, "mapping"), want, "Interest M={m}");

            for (sub_mid, name) in [(2u8, "subscriber"), (4, "queryable"), (6, "token")] {
                let bytes = concat(&[
                    alloc::vec![0x1Eu8 | 0x20],
                    vle(99),
                    alloc::vec![sub_mid | 0x20 | (m << 6)],
                    vle(5),
                    wireexpr(7, Some("k")),
                ]);
                let f = agree(
                    "Declare",
                    &bytes,
                    |b| {
                        let mut c = SceCursor::new(b);
                        let d = wz_codecs::lent::Declare::decode(&mut c).expect("codec rejected");
                        assert_eq!(
                            declared_arm_is_local(&d),
                            m == 1,
                            "decl_{name} M={m}: the codec's arm"
                        );
                        b.len() - c.remaining()
                    },
                    walk_declare,
                );
                assert_eq!(bits_of(&f, "mapping"), want, "decl_{name} M={m}");
                assert_eq!(
                    f.find("m").map(|f| f.value.clone()),
                    Some(FieldValue::Flag(m == 1)),
                    "decl_{name}: the `m` flag beside it reads the same bit"
                );
            }
        }
    }

    /// A DECLARED KEY EXPRESSION HAS NO `mapping`, because the wire has no bit
    /// to read one from.
    ///
    /// Bit 6 of a `DeclareKeyExpr` header is reserved, and the flag module of
    /// that message holds only N and Z
    /// (`commons/zenoh-protocol/src/network/declare.rs` @ `// pub const X: u8 = 1 << 6; // 0x40 Reserved`).
    /// Upstream's `WireExpr` codec drops the field on the way out
    /// (`commons/zenoh-codec/src/core/wire_expr.rs` @ `mapping: _,`) and puts
    /// the default back on the way in
    /// (`commons/zenoh-codec/src/core/wire_expr.rs` @ `mapping: Mapping::DEFAULT,`),
    /// which is `Receiver`
    /// (`commons/zenoh-protocol/src/network/mod.rs` @ `pub const DEFAULT: Self = Self::Receiver;`).
    /// This tree's generated decoder instead passes the `WireexprLocal` arm as
    /// a literal, so the codec answers `Local` for every `DeclareKeyExpr`
    /// whatever bit 6 holds, and the walker used to copy that into a
    /// `mapping` node of value 1 beside an `m` node of value 0. The two
    /// upstreams disagree about the constant and neither puts it on the wire,
    /// so the node would have been a decoder's choice reported as a
    /// measurement; it is absent now.
    ///
    /// The `m` flag stays, as the raw value of the reserved bit: a conforming
    /// sender leaves it clear, and a capture that sets it is worth seeing. Both
    /// settings are walked, and both must give the same tree shape.
    #[test]
    fn a_declared_key_expression_carries_no_mapping_because_the_wire_has_none() {
        for bit6 in 0u8..=1 {
            let bytes = concat(&[
                alloc::vec![0x1Eu8 | 0x20],
                vle(99),
                // MID 0 (DeclareKeyExpr), N set, and the reserved bit 6 as given.
                alloc::vec![0x20u8 | (bit6 << 6)],
                vle(1),
                wireexpr(7, Some("k")),
            ]);
            let f = agree(
                "Declare",
                &bytes,
                |b| {
                    let mut c = SceCursor::new(b);
                    let d = wz_codecs::lent::Declare::decode(&mut c).expect("codec rejected");
                    assert!(
                        declared_arm_is_local(&d),
                        "bit 6 = {bit6}: the generated decoder pins `Local` for a \
                         DeclareKeyExpr, which is why its arm cannot be reported"
                    );
                    b.len() - c.remaining()
                },
                walk_declare,
            );
            let keyexpr = f.find("keyexpr").expect("the declared key expression");
            assert!(
                keyexpr.find("mapping").is_none(),
                "bit 6 = {bit6}: no node may stand for a mapping the wire does not carry: {keyexpr:?}"
            );
            assert_eq!(uint(keyexpr, "id"), 7, "the scope id is still walked");
            assert_eq!(text(keyexpr, "suffix"), "k", "and so is the suffix");
            assert_eq!(
                f.find("m").map(|f| f.value.clone()),
                Some(FieldValue::Flag(bit6 == 1)),
                "the `m` flag is the raw reserved bit"
            );
        }
    }

    #[test]
    fn a_frame_dissects_its_batch_in_capture_coordinates() {
        // Two records in one frame, dissected at a non-zero base so a span
        // that was silently message-relative would land in the wrong place.
        const BASE: usize = 4096;
        let record_a = concat(&[
            alloc::vec![0x1Du8],
            wireexpr(1, None),
            msg_put(None, None, &[], b"aa"),
        ]);
        let record_b = concat(&[alloc::vec![0x1Au8], vle(3)]);
        let payload = concat(&[record_a.clone(), record_b.clone()]);
        let frame = concat(&[alloc::vec![0x05u8 | 0x20], vle(1_000_000), payload.clone()]);

        let f = dissect_transport_message(&frame, BASE).expect("frame did not dissect");
        assert_eq!(f.name, "Frame");
        assert_tiles(&f, BASE, BASE + frame.len());
        assert_eq!(uint(&f, "sn"), 1_000_000);

        // The batch the dissection found must be the batch the decoder finds.
        let decoded = crate::network_message::parse_frame_payload(&payload)
            .expect("the strict batch parse rejected the payload");
        let records = match &f.find("payload").unwrap().value {
            FieldValue::Nested(v) => v.clone(),
            other => panic!("the frame payload was not descended into: {other:?}"),
        };
        assert_eq!(records.len(), decoded.len(), "record count disagrees");
        assert_eq!(records[0].name, "Push");
        assert_eq!(records[1].name, "ResponseFinal");

        // Each record's span is a capture offset that slices back to exactly
        // that record's bytes.
        let header_len = 1 + vle(1_000_000).len();
        assert_eq!(header_len, 4, "a 1e6 sn must occupy a 3-byte VLE");
        assert_eq!(
            records[0].span,
            Span {
                start: BASE + header_len,
                end: BASE + header_len + record_a.len()
            }
        );
        assert_eq!(
            records[1].span,
            Span {
                start: BASE + header_len + record_a.len(),
                end: BASE + frame.len()
            }
        );
        assert_eq!(uint(&records[1], "request_id"), 3);
    }

    /// A unit of two Frames, the second behind its own header because its
    /// sender put a message of the other reliability into the open batch: the
    /// first Frame's dissection ends where that header begins, with its own
    /// record and no remainder, and the second dissects from there on its own.
    #[test]
    fn a_frame_ends_at_the_next_frame_header_of_its_unit() {
        let record_a = concat(&[alloc::vec![0x1Au8], vle(3)]);
        let record_b = concat(&[alloc::vec![0x1Au8], vle(4)]);
        let first = concat(&[alloc::vec![0x05u8 | 0x20], vle(1), record_a.clone()]);
        let second = concat(&[alloc::vec![0x05u8], vle(2), record_b]);
        let unit = concat(&[first.clone(), second]);

        let f = dissect_transport_message(&unit, 0).expect("the first Frame dissects");
        assert_eq!(f.name, "Frame");
        assert_eq!(
            f.span,
            Span {
                start: 0,
                end: first.len()
            }
        );
        let payload = f.find("payload").expect("the payload");
        assert_eq!(
            payload.span,
            Span {
                start: first.len() - record_a.len(),
                end: first.len()
            }
        );
        let records = match &payload.value {
            FieldValue::Nested(v) => v.clone(),
            other => panic!("the frame payload was not descended into: {other:?}"),
        };
        assert_eq!(records.len(), 1, "one record and no remainder: {records:?}");
        assert_eq!(records[0].name, "ResponseFinal");
        assert_eq!(uint(&records[0], "request_id"), 3);

        let g = dissect_transport_message(&unit[first.len()..], first.len())
            .expect("the second Frame dissects");
        assert_eq!(g.name, "Frame");
        assert_eq!(uint(&g, "sn"), 2);
        assert_eq!(
            g.span,
            Span {
                start: first.len(),
                end: unit.len()
            }
        );
    }

    #[test]
    fn a_truncated_batch_keeps_what_it_read_and_says_where_it_stopped() {
        let good = concat(&[alloc::vec![0x1Au8], vle(1)]);
        // A Push header with nothing after it: the walk reads one record then
        // runs out of bytes.
        let payload = concat(&[good.clone(), alloc::vec![0x1Du8]]);
        let d = dissect_batch(&payload, 0);
        assert_eq!(d.records.len(), 1, "{d:?}");
        assert!(!d.is_complete());
        assert!(
            matches!(
                d.halt,
                Some(DissectHalt::Error {
                    offset,
                    error: CodecError::NeedMoreBytes
                }) if offset == good.len()
            ),
            "{:?}",
            d.halt
        );
        assert_eq!(d.unparsed_bytes, 1);

        // The best-effort DECODER halts in the same place for the same reason.
        let parsed = crate::network_message::parse_frame_payload_best_effort(&payload);
        assert_eq!(parsed.messages.len(), d.records.len());
        assert_eq!(parsed.unparsed_bytes, d.unparsed_bytes);
    }

    #[test]
    fn the_dissector_and_the_decoder_recognise_the_same_mid_set() {
        // A mechanical set-equality gate rather than a comment claiming the
        // two lists match: for every one of the 32 network MIDs, a build that
        // can DECODE it must be able to DISSECT it and vice versa. Driven off
        // the code, so adding a codec-* arm to one side alone reds this.
        let mut decoder_known = Vec::new();
        let mut dissector_known = Vec::new();
        // Both walks read network messages and nothing else: the reassembled
        // payload's, which a transport MID halts as an unknown record does.
        for mid in 0u8..32 {
            let payload = [mid];
            let parsed = crate::network_message::parse_reassembled_payload_best_effort(&payload);
            let decodes = !matches!(
                parsed.halt,
                Some(crate::network_message::BatchHalt::UnknownMid { .. })
            );
            let d = dissect_batch(&payload, 0);
            let dissects = !matches!(d.halt, Some(DissectHalt::UnknownMid { .. }));
            if decodes {
                decoder_known.push(mid);
            }
            if dissects {
                dissector_known.push(mid);
            }
        }
        assert_eq!(
            decoder_known, dissector_known,
            "the decoder knows {decoder_known:?} but the dissector knows {dissector_known:?}"
        );
        assert_eq!(
            decoder_known.len(),
            7,
            "the network MID set is 7 wide (PUSH/REQUEST/RESPONSE/RESPONSE_FINAL/DECLARE/INTEREST/OAM), got {decoder_known:?}"
        );
    }

    #[test]
    fn transport_messages_agree_with_parse_inbound() {
        use crate::inbound::{parse_inbound, InboundFrame};

        // INIT-ACK: A and S set, a 4-byte zid, a cookie.
        let zid = [0xA0u8, 0xA1, 0xA2, 0xA3];
        let cookie = [0xC0u8, 0xC1];
        let cbyte = (((zid.len() - 1) as u8) << 4) | 0x01;
        let init = concat(&[
            alloc::vec![0x01u8 | 0x20 | 0x40],
            alloc::vec![0x09u8, cbyte],
            zid.to_vec(),
            alloc::vec![0x00u8, 0x00, 0x10],
            vle(cookie.len() as u64),
            cookie.to_vec(),
        ]);
        let f = dissect_transport_message(&init, 0).expect("init did not dissect");
        assert_eq!(f.name, "Init");
        assert_tiles(&f, 0, init.len());
        assert_eq!(f.span.end, init.len(), "the walk left bytes unread");
        assert_eq!(raw(&f, "zid"), zid.to_vec());
        assert_eq!(raw(&f, "cookie"), cookie.to_vec());
        assert_eq!(uint(&f, "batch_size"), 0x1000);
        match parse_inbound(&init).expect("parse_inbound rejected the init") {
            InboundFrame::Init { body, is_ack, .. } => {
                assert!(is_ack);
                assert_eq!(body.zid.as_ref(), &zid);
                assert_eq!(body.s.map(|s| s.batch_size), Some(0x1000));
                assert_eq!(
                    body.cookie.as_option().map(|c| c.as_ref()),
                    Some(&cookie[..])
                );
            }
            other => panic!("not an Init: {other:?}"),
        }

        // OPEN-SYN: A clear, so the cookie is present.
        let open = concat(&[
            alloc::vec![0x02u8],
            vle(10_000),
            vle(1),
            vle(cookie.len() as u64),
            cookie.to_vec(),
        ]);
        let f = dissect_transport_message(&open, 0).expect("open did not dissect");
        assert_eq!(f.name, "Open");
        assert_tiles(&f, 0, open.len());
        assert_eq!(uint(&f, "lease"), 10_000);
        assert_eq!(uint(&f, "initial_sn"), 1);
        assert_eq!(raw(&f, "cookie"), cookie.to_vec());

        // CLOSE with a trailing ext chain — the ext chain follows the body
        // for every MID except FRAME / FRAGMENT, which read theirs first.
        let close = concat(&[alloc::vec![0x03u8 | 0x80, 0x02], ext_zint(0x1, false, 6)]);
        let f = dissect_transport_message(&close, 0).expect("close did not dissect");
        assert_eq!(f.name, "Close");
        assert_tiles(&f, 0, close.len());
        assert_eq!(uint(&f, "reason"), 2);
        match parse_inbound(&close).expect("parse_inbound rejected the close") {
            InboundFrame::Close {
                reason,
                session,
                extensions,
                ..
            } => {
                assert_eq!(reason, 2);
                assert_eq!(extensions.len(), 1);
                assert!(!session, "S is clear on this header, so the scope is link");
            }
            other => panic!("not a Close: {other:?}"),
        }

        // R311y839 — the SCOPE flag, on both settings of the same header. It is
        // the field zenoh's receiver branches on (`delete()` vs
        // `del_link(link)`), so a dissection that omits it cannot tell a session
        // teardown from one link of an aggregate leaving. Asserted through the
        // rendered tree AND the decode, because the two are separate readers and
        // this round wired the bit into both.
        for (header, expected) in [(0x03u8, false), (0x03u8 | 0x20, true)] {
            let bytes = alloc::vec![header, 0x00];
            let f = dissect_transport_message(&bytes, 0).expect("close did not dissect");
            assert_eq!(f.name, "Close");
            match f.find("s").map(|field| &field.value) {
                Some(FieldValue::Flag(set)) => assert_eq!(
                    *set, expected,
                    "dissected scope flag for header 0x{header:02X}",
                ),
                other => panic!("Close has no `s` scope flag: {other:?}"),
            }
            match parse_inbound(&bytes).expect("parse_inbound rejected the close") {
                InboundFrame::Close { session, .. } => {
                    assert_eq!(session, expected, "decoded scope for header 0x{header:02X}",)
                }
                other => panic!("not a Close: {other:?}"),
            }
        }

        // KEEP_ALIVE — an empty body, so the whole message is its header.
        let ka = [0x04u8];
        let f = dissect_transport_message(&ka, 0).expect("keepalive did not dissect");
        assert_eq!(f.name, "KeepAlive");
        assert_tiles(&f, 0, 1);

        // FRAGMENT — the payload is NOT descended into: it is a slice of a
        // message that does not begin there.
        let frag = concat(&[
            alloc::vec![0x06u8 | 0x20 | 0x40],
            vle(3),
            alloc::vec![0xDE, 0xAD],
        ]);
        let f = dissect_transport_message(&frag, 0).expect("fragment did not dissect");
        assert_eq!(f.name, "Fragment");
        assert_tiles(&f, 0, frag.len());
        assert_eq!(uint(&f, "sn"), 3);
        assert_eq!(raw(&f, "payload"), alloc::vec![0xDE, 0xAD]);
        assert!(
            matches!(
                f.find("payload").map(|x| &x.value),
                Some(FieldValue::Bytes(_))
            ),
            "a fragment payload must stay raw"
        );
    }

    /// Drive `dissect_transport_message` and the generated BODY codec over the
    /// same bytes and reject any disagreement on how much they consumed.
    ///
    /// The transport twin of [`agree`], and it has to be its own helper: a
    /// transport message's header byte is the DISSECTOR's to read, while the
    /// generated body codecs start after it and take the header's flag bits as
    /// arguments. Returns the walked field so the caller can assert values.
    #[track_caller]
    fn agree_transport(
        name: &'static str,
        bytes: &[u8],
        body_consumed: impl FnOnce(u8, &[u8]) -> usize,
    ) -> Field {
        let by_codec = 1 + body_consumed(bytes[0], &bytes[1..]);
        let f = match dissect_transport_message(bytes, 0) {
            Ok(f) => f,
            Err(e) => panic!("{name}: the walker rejected a fixture the codec accepted: {e:?}"),
        };
        assert_eq!(f.name, name, "the walker named it {}", f.name);
        assert_eq!(
            f.span.end, by_codec,
            "{name}: the walker consumed {} bytes, the codec {by_codec}",
            f.span.end
        );
        assert_tiles(&f, 0, by_codec);
        f
    }

    /// R311y605 — the three TRANSPORT MIDs whose walkers had no codec in the
    /// build, judged against the codecs the census now forces `dissect` to
    /// select.
    ///
    /// Join is the one that mattered: ten hand-walked fields, TWO header flags
    /// with unrelated meanings one bit apart (`S` at 0x40 gates the optional
    /// `sn_res` / `batch_size` pair, `T` at 0x20 changes the lease's unit), and
    /// before this round not one test anywhere in the dissect suite. The
    /// fixtures are the CODEC's own encode rather than hand-laid bytes, so a
    /// walker that disagrees with the codec fails here instead of agreeing with
    /// my reading of the layout.
    /// R2270 (open-debt item 576) — `sn_res` codes TWO resolutions, and both
    /// come out named, in INIT and in JOIN alike.
    ///
    /// ⛔ THE FIXTURE'S BYTE IS THE WHOLE POINT. `0x09` puts `0b01` in the low
    /// pair and `0b10` in the high one, so the two fields DIFFER. The capture
    /// this item was filed from carried `0b1010`, where both pairs read `0b10`
    /// — and against that byte an implementation that shifted by 0 and 2 and
    /// one that swapped them give the SAME answer. A fixture with no
    /// discriminating power is the population-of-zero green wearing a test's
    /// clothes, so the assertion below would hold for a walker that had the
    /// layout backwards.
    ///
    /// ⛔ AND ZERO IS A VALUE, not an absence. The `8bit` leg exists because
    /// code `0b00` is a resolution a sender really picks; emitting the children
    /// only when the byte is non-zero would make "the sender chose 8-bit"
    /// indistinguishable from "the field was not carried". The second is said
    /// elsewhere and better — an S-clear JOIN has no `sn_res` field at all,
    /// which the test below this one asserts and which must stay true.
    #[test]
    fn sn_res_names_both_resolutions_in_init_and_in_join() {
        // INIT, S set so the capability pair is present. `A` clear.
        let init = wz_codecs::init_body::InitBody {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xB0u8, 0xB1, 0xB2, 0xB3] as &[u8])
                .unwrap(),
            s: Some(wz_codecs::init_body::InitBodyS {
                sn_res: 0x09,
                batch_size: 0x2000,
            }),
            cookie_len: Default::default(),
            cookie: Default::default(),
        };
        let mut bytes = alloc::vec![wz_codecs::wire_const::T_MID_INIT | 0x40];
        bytes.extend_from_slice(&init.encode_to_vec());
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected the init");
        // The raw byte SURVIVES: the children are a reading of it, not a
        // replacement for it.
        assert_eq!(uint(&f, "sn_res"), 0x09);
        assert_eq!(label_of(&f, "sn_res_frame_sn"), "16bit");
        assert_eq!(label_of(&f, "sn_res_request_id"), "32bit");
        // The children ALIAS the byte's span, the way `whatami` aliases
        // `cbyte`'s -- a reader following either child lands on the byte it was
        // read from.
        let raw_span = f.find("sn_res").expect("sn_res").span;
        assert_eq!(f.find("sn_res_frame_sn").expect("frame_sn").span, raw_span);
        assert_eq!(f.find("sn_res_request_id").expect("req_id").span, raw_span);

        // JOIN, the SAME byte. Item 576's sharpest point: a fix applied to INIT
        // alone leaves this one an opaque number.
        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: Some(wz_codecs::join::JoinS {
                sn_res: 0x09,
                batch_size: 0x1000,
            }),
            lease: 10_000,
            next_sn_reliable: 7,
            next_sn_best_effort: 9,
        };
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_JOIN_S];
        bytes.extend_from_slice(&join.encode_to_vec());
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected the join");
        assert_eq!(uint(&f, "sn_res"), 0x09);
        assert_eq!(label_of(&f, "sn_res_frame_sn"), "16bit");
        assert_eq!(label_of(&f, "sn_res_request_id"), "32bit");

        // Code `0b00` in BOTH pairs -- present, named, and read as `8bit`.
        let zeroed = wz_codecs::join::Join {
            s: Some(wz_codecs::join::JoinS {
                sn_res: 0x00,
                batch_size: 0x1000,
            }),
            ..join
        };
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_JOIN_S];
        bytes.extend_from_slice(&zeroed.encode_to_vec());
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected the zeroed join");
        assert_eq!(uint(&f, "sn_res"), 0x00);
        assert_eq!(label_of(&f, "sn_res_frame_sn"), "8bit");
        assert_eq!(label_of(&f, "sn_res_request_id"), "8bit");

        // Every code the two bits can hold reaches a word, and the four words
        // are DISTINCT -- that bijection is what makes the human-readable form
        // lossless, and it is the reason these are `label` children and not a
        // second copy of the number.
        let words: alloc::vec::Vec<&str> = (0u8..4).map(sn_res_word).collect();
        assert_eq!(words, alloc::vec!["8bit", "16bit", "32bit", "64bit"]);
        let mut unique = words.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 4, "the code -> word map must be injective");
        // ...and the high bits of the byte never leak into a pair's reading.
        assert_eq!(sn_res_word(0xFC), "8bit");
    }

    #[test]
    fn the_transport_walkers_agree_with_their_generated_codecs() {
        use sce_forge_runtime::codec::SceCursor;

        // JOIN with S set, so the optional capability pair is present. Encoded
        // by the codec; the header byte is the dissector's half and is written
        // here because the body codec does not own it.
        let join = wz_codecs::join::Join {
            version: 0x09,
            // whatami = peer (0x01) in the low bits, zid_len-1 = 3 in the high.
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: Some(wz_codecs::join::JoinS {
                sn_res: 0x00,
                batch_size: 0x1000,
            }),
            lease: 10_000,
            next_sn_reliable: 7,
            next_sn_best_effort: 9,
        };
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_JOIN_S];
        bytes.extend_from_slice(&join.encode_to_vec());
        let f = agree_transport("Join", &bytes, |header, body| {
            let s = u8::from(header & wz_codecs::wire_const::FLAG_T_JOIN_S != 0);
            let mut c = SceCursor::new(body);
            let j = wz_codecs::join::Join::decode(&mut c, s).expect("codec rejected the join");
            assert_eq!(j.zid, &[0xA0, 0xA1, 0xA2, 0xA3]);
            assert_eq!(j.s.map(|s| s.batch_size), Some(0x1000));
            assert_eq!(j.next_sn_reliable, 7);
            body.len() - c.remaining()
        });
        assert_eq!(uint(&f, "version"), 0x09);
        assert_eq!(raw(&f, "zid"), alloc::vec![0xA0, 0xA1, 0xA2, 0xA3]);
        assert_eq!(uint(&f, "batch_size"), 0x1000);
        assert_eq!(uint(&f, "lease"), 10_000);
        assert_eq!(uint(&f, "next_sn_reliable"), 7);
        assert_eq!(uint(&f, "next_sn_best_effort"), 9);
        assert_eq!(bits_of(&f, "whatami"), 0x01);
        assert_eq!(label_of(&f, "whatami_name"), "peer");
        assert_eq!(bits_of(&f, "zid_len"), 4);

        // JOIN with S CLEAR — the discriminating arm. The walker must NOT read
        // the two optionals, and the codec agrees on the shorter body. Without
        // this leg a walker that read them unconditionally would still pass the
        // leg above.
        let minimal = wz_codecs::join::Join { s: None, ..join };
        let mut bytes = alloc::vec![wz_codecs::wire_const::T_MID_JOIN];
        bytes.extend_from_slice(&minimal.encode_to_vec());
        let f = agree_transport("Join", &bytes, |header, body| {
            let s = u8::from(header & wz_codecs::wire_const::FLAG_T_JOIN_S != 0);
            let mut c = SceCursor::new(body);
            wz_codecs::join::Join::decode(&mut c, s).expect("codec rejected the minimal join");
            body.len() - c.remaining()
        });
        assert!(
            f.find("batch_size").is_none(),
            "an S-clear JOIN must not carry batch_size"
        );
        assert!(
            f.find("sn_res").is_none(),
            "an S-clear JOIN must not carry sn_res"
        );

        // FRAGMENT — R and M set, no Z, so the codec's `sn` + tail payload is
        // the whole body. The walker must leave the payload RAW: it is a slice
        // of a message that does not begin there.
        let frag = wz_codecs::fragment::Fragment {
            sn: 3,
            payload: sce_forge_runtime::codec::Bytes::try_from(&[0xDEu8, 0xAD] as &[u8]).unwrap(),
        };
        let mut bytes = alloc::vec![
            wz_codecs::wire_const::T_MID_FRAGMENT
                | wz_codecs::wire_const::FLAG_T_FRAGMENT_R
                | wz_codecs::wire_const::FLAG_T_FRAGMENT_M
        ];
        bytes.extend_from_slice(&frag.encode_to_vec());
        let f = agree_transport("Fragment", &bytes, |_, body| {
            let mut c = SceCursor::new(body);
            let fr = wz_codecs::fragment::Fragment::decode(&mut c).expect("codec rejected");
            assert_eq!(fr.sn, 3);
            assert_eq!(fr.payload, &[0xDE, 0xAD]);
            body.len() - c.remaining()
        });
        assert_eq!(uint(&f, "sn"), 3);
        assert_eq!(raw(&f, "payload"), alloc::vec![0xDE, 0xAD]);

        // KEEP_ALIVE — an empty body. The codec consuming ZERO bytes is the
        // whole claim: a walker that read one would disagree here.
        let bytes = alloc::vec![wz_codecs::wire_const::T_MID_KEEP_ALIVE];
        agree_transport("KeepAlive", &bytes, |_, body| {
            let mut c = SceCursor::new(body);
            wz_codecs::keep_alive::KeepAlive::decode(&mut c).expect("codec rejected");
            body.len() - c.remaining()
        });
    }

    /// R311y605 — the T flag changes the lease's UNIT, and the dissector does
    /// NOT project it.
    ///
    /// Recorded as a test rather than as a comment because it is a real
    /// divergence between two of wz's own readers of the same byte:
    /// [`crate::join_decode::decode_join`] returns milliseconds (it projects
    /// `T`), and the walker reports the raw VLE. Both are right for their
    /// consumer — a field tree must show what is ON the wire, at the offset it
    /// occupies — and an analyst reading `lease` off a dissection of a pico
    /// beacon is reading seconds. Pinned so it is a decision rather than a
    /// surprise.
    #[test]
    fn a_t_flagged_join_dissects_its_lease_in_the_wire_unit() {
        use wz_codecs::wire_const::{FLAG_T_JOIN_T, T_MID_JOIN};

        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xB0u8] as &[u8]).unwrap(),
            s: None,
            // 10 SECONDS on the wire, which is the pico default beacon's form.
            lease: 10,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
        };
        let mut bytes = alloc::vec![T_MID_JOIN | FLAG_T_JOIN_T];
        bytes.extend_from_slice(&join.encode_to_vec());

        let f = dissect_transport_message(&bytes, 0).expect("join did not dissect");
        assert_eq!(
            uint(&f, "lease"),
            10,
            "the dissection reports the wire VLE, unprojected"
        );
        assert!(
            f.find("t").is_some(),
            "the T flag must be surfaced, or the unit is unknowable from the tree"
        );
        // The decoder projects the same bytes to milliseconds.
        let decoded = crate::join_decode::decode_join(&bytes).expect("decode_join rejected it");
        assert_eq!(decoded.lease, 10_000);
    }

    #[test]
    fn to_json_round_trips_through_serde_when_the_feature_is_on() {
        let bytes = msg_put(None, None, &[], b"j");
        let mut c = SpanCursor::new(&bytes);
        let fields = walk_msg_put(&mut c).unwrap();
        let f = group("MsgPut", 0, c.offset(), fields);

        // The serde-free path is always available.
        let json = to_json(&f);
        assert!(json.contains(r#""name":"payload""#), "{json}");
        assert!(json.contains(r#""value":"6a""#), "{json}");

        #[cfg(feature = "dissect-serde")]
        {
            let encoded = serde_json::to_string(&f).expect("serde could not serialize a Field");
            let back: Field = serde_json::from_str(&encoded).expect("serde could not read it back");
            assert_eq!(back, f);
        }
        // Without the feature the assertion above is not compiled, so say so
        // rather than letting a green run read as though it had been checked.
        #[cfg(not(feature = "dissect-serde"))]
        {
            assert!(
                !json.is_empty(),
                "the serde-free JSON path is the only one this build compiled"
            );
        }
    }

    /// The whole best-effort outcome — halt included — survives a serde round
    /// trip, which is what exercises the hand-written `CodecError` mapping.
    /// A derive alone would have failed to compile against
    /// `sce_forge_runtime`'s enum; the round trip proves the mapping is also
    /// correct in both directions.
    #[cfg(feature = "dissect-serde")]
    #[test]
    fn a_halted_dissection_round_trips_including_its_error() {
        let payload = concat(&[alloc::vec![0x1Au8], vle(1), alloc::vec![0x1Du8]]);
        let d = dissect_batch(&payload, 0);
        assert!(matches!(
            d.halt,
            Some(DissectHalt::Error {
                error: CodecError::NeedMoreBytes,
                ..
            })
        ));
        let encoded = serde_json::to_string(&d).expect("serde could not serialize the dissection");
        assert!(encoded.contains("NeedMoreBytes"), "{encoded}");
        let back: BatchDissection =
            serde_json::from_str(&encoded).expect("serde could not read it back");
        assert_eq!(back, d);
    }

    /// R311y585 (A6) — Scout and Hello walk, and the two are told apart by a
    /// MID space that OVERLAPS the transport one.
    ///
    /// `0x01` is `Scout` here and `Init` there, and the codecs will happily
    /// decode a scouting datagram as a transport message: nothing errors, the
    /// wrong tree appears. That is why `dissect_scouting_message` is a
    /// separate entry point rather than another arm on the transport walk,
    /// and this leg pins the distinction by feeding the SAME bytes to both.
    #[test]
    fn scouting_messages_walk_and_do_not_share_the_transport_mid_space() {
        // Scout: header 0x01, version 0x09, cbyte = what(1) | I | zid_len_m1(3),
        // then a 4-byte zid.
        let cbyte = 0x01 | 0x08 | (3 << 4);
        let wire = alloc::vec![0x01u8, 0x09, cbyte, 0xAA, 0xBB, 0xCC, 0xDD];
        let f = dissect_scouting_message(&wire, 0)
            .expect("walker")
            .expect("0x01 is a scouting MID");
        assert_eq!(f.name, "Scout");
        assert_eq!(uint(&f, "version"), 0x09);
        assert_eq!(raw(&f, "zid"), alloc::vec![0xAA, 0xBB, 0xCC, 0xDD]);
        assert_tiles(&f, 0, wire.len());

        // The SAME bytes handed to the transport dispatcher decode as an
        // Init — a confident wrong answer, which is the whole reason the two
        // spaces need separate entry points.
        let as_transport = dissect_transport_message(&wire, 0);
        assert!(
            as_transport.is_ok(),
            "the transport walk is expected to ACCEPT these bytes, wrongly"
        );
        assert_ne!(as_transport.expect("transport").name, "Scout");
    }

    /// Hello's locator list is gated by a flag on the HEADER byte, not by
    /// anything in the body — so the walker takes it as a parameter, and a
    /// header without `L` must not consume the bytes that follow.
    #[test]
    fn hello_reads_its_locator_list_only_when_the_header_says_so() {
        let cbyte = 0x01 | (3 << 4); // whatami=1, zid_len_m1=3
        let mut with_l = alloc::vec![0x02u8 | 0x20, 0x09, cbyte, 1, 2, 3, 4];
        with_l.push(1); // num_locators
        with_l.push(3); // locator_len
        with_l.extend_from_slice(b"tcp");
        let f = dissect_scouting_message(&with_l, 0)
            .expect("walker")
            .expect("0x02 is a scouting MID");
        assert_eq!(f.name, "Hello");
        assert_eq!(uint(&f, "num_locators"), 1);
        assert_eq!(text(&f, "locator"), "tcp");
        assert_tiles(&f, 0, with_l.len());

        // Same body, L clear: the walk stops after the zid and the trailing
        // bytes are NOT read as locators.
        let without_l = alloc::vec![0x02u8, 0x09, cbyte, 1, 2, 3, 4, 1, 3, b't'];
        let g = dissect_scouting_message(&without_l, 0)
            .expect("walker")
            .expect("scouting MID");
        assert!(g.find("num_locators").is_none());
        assert_eq!(g.span.end, 7, "the walk must stop after the zid");
    }

    /// The role WORDS: a `Scout`'s `what` is a set, read as one flag per role,
    /// and a `whatami` code is one role, read as its word. Both alias the
    /// cbyte, so the tiling is unchanged, and the raw code stays beside them.
    ///
    /// The encodings are upstream's, and they differ: `what` is one-hot in the
    /// API byte (`WhatAmIMatcher`, router 0b001, peer 0b010, client 0b100) and
    /// the handshake code is two bits (`zenoh-codec` `scouting/hello.rs`,
    /// router 0b00, peer 0b01, client 0b10). A table that read one as the
    /// other would name a peer as a router and every assertion below would
    /// still find a word, so each leg names the word it expects.
    #[test]
    fn scouting_roles_are_read_as_their_words() {
        fn flag_is(f: &Field, name: &str) -> bool {
            match f.find(name).map(|x| &x.value) {
                Some(FieldValue::Flag(b)) => *b,
                other => panic!("{name} is not a flag: {other:?}"),
            }
        }
        // Scout asking for peers and clients, no zid.
        let scout = alloc::vec![0x01u8, 0x09, 0b110];
        let f = dissect_scouting_message(&scout, 0)
            .expect("walker")
            .expect("scouting MID");
        assert_eq!(bits_of(&f, "what"), 0b110);
        assert!(!flag_is(&f, "what_router"));
        assert!(flag_is(&f, "what_peer"));
        assert!(flag_is(&f, "what_client"));
        assert_tiles(&f, 0, scout.len());

        for (code, word) in [(0b00u8, "router"), (0b01, "peer"), (0b10, "client")] {
            let hello = alloc::vec![0x02u8, 0x09, code, 1];
            let g = dissect_scouting_message(&hello, 0)
                .expect("walker")
                .expect("scouting MID");
            assert_eq!(label_of(&g, "whatami_name"), word, "code {code:#04b}");
            assert_eq!(bits_of(&g, "whatami"), u64::from(code));
            assert_tiles(&g, 0, hello.len());
        }

        // 0b11 names no role: upstream refuses it at decode. The code stays,
        // the word is absent rather than invented.
        let reserved = alloc::vec![0x02u8, 0x09, 0b11, 1];
        let h = dissect_scouting_message(&reserved, 0)
            .expect("walker")
            .expect("scouting MID");
        assert_eq!(bits_of(&h, "whatami"), 0b11);
        assert!(h.find("whatami_name").is_none());
    }

    /// A byte that is not a scouting MID is an ABSENCE, not a failure — the
    /// caller decides what those bytes were.
    #[test]
    fn a_non_scouting_mid_is_reported_as_absence() {
        assert_eq!(dissect_scouting_message(&[0x1F, 0x00], 0), Ok(None));
    }

    /// Transport OAM (MID 0x00) is a transport message like any other, and
    /// stock zenoh's decoder dispatches it (`zenoh-codec/src/transport/mod.rs`
    /// `id::OAM => TransportBody::OAM`). Its wire shape is NOT the shape the
    /// other transport MIDs have: the encoding of its body lives in header
    /// bits 5..6 rather than in flags, and its ext chain is written BEFORE the
    /// body (`zenoh-codec/src/transport/oam.rs` writes header, id, extensions,
    /// payload in that order) — the opposite of every trailing-chain arm the
    /// transport walker already has.
    #[test]
    fn transport_oam_walks_its_id_extensions_and_encoded_body() {
        // ENC_ZBUF (0b10 << 5) with Z set, an id that needs two VLE bytes so a
        // fixed-width read cannot pass by accident, the MANDATORY `qos`
        // extension upstream declares for this carrier, then the ZBuf body.
        let body = alloc::vec![0xDEu8, 0xAD, 0xBE, 0xEF];
        let wire = concat(&[
            alloc::vec![0x40u8 | 0x80],
            vle(300),
            ext_zint(0x1 | 0x10, false, 7),
            vle(body.len() as u64),
            body.clone(),
        ]);
        let f = dissect_transport_message(&wire, 0).expect("oam did not dissect");
        assert_eq!(f.name, "Oam");
        assert_tiles(&f, 0, wire.len());
        assert_eq!(uint(&f, "id"), 300);
        assert_eq!(bits_of(&f, "encoding"), 2);
        assert_eq!(
            f.find("ext_name").map(|x| x.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("qos"))),
            "the OAM ext chain must be walked against its own carrier",
        );
        // The BODY's `value`, reached as a direct child: an ext entry names its
        // own body `value` too, and it sits earlier in the tree, so a
        // depth-first `find` would answer with the extension's 7 and call that
        // a pass. The distinction is the whole point of walking the chain
        // before the body.
        let body_value = match &f.value {
            FieldValue::Nested(kids) => kids
                .iter()
                .find(|k| k.name == "value")
                .map(|k| k.value.clone()),
            other => panic!("the Oam group is not nested: {other:?}"),
        };
        assert_eq!(body_value, Some(FieldValue::Bytes(body.clone())));

        // ENC_UNIT: no body bytes at all, so the message ends at the id.
        let unit = concat(&[alloc::vec![0x00u8], vle(1)]);
        let f = dissect_transport_message(&unit, 0).expect("unit oam did not dissect");
        assert_eq!(f.name, "Oam");
        assert_eq!(bits_of(&f, "encoding"), 0);
        assert!(f.find("value").is_none(), "a Unit body carries no value");
        assert_tiles(&f, 0, unit.len());

        // ENC_Z64: a single VLE body, read as a number and not as bytes.
        let z64 = concat(&[alloc::vec![0x20u8], vle(2), vle(1_000)]);
        let f = dissect_transport_message(&z64, 0).expect("z64 oam did not dissect");
        assert_eq!(f.name, "Oam");
        assert_eq!(bits_of(&f, "encoding"), 1);
        assert_eq!(uint(&f, "value"), 1_000);
        assert_tiles(&f, 0, z64.len());

        // The RESERVED 0b11 encoding: upstream refuses it, and the DECODER
        // agrees (`InboundParseError::ReservedEncoding`). The dissector does
        // not — a reader holding a capture is owed the bytes and the reason,
        // so the remainder becomes an opaque `body` and the tiling still
        // covers every byte. That difference between the two readers is the
        // point: a participant must refuse what an observer must still show.
        let reserved = concat(&[alloc::vec![0x60u8], vle(3), alloc::vec![0xAAu8, 0xBB]]);
        let f = dissect_transport_message(&reserved, 0).expect("reserved oam did not dissect");
        assert_eq!(f.name, "Oam");
        assert_eq!(bits_of(&f, "encoding"), 3);
        assert_eq!(raw(&f, "body"), alloc::vec![0xAAu8, 0xBB]);
        assert_tiles(&f, 0, reserved.len());
        assert!(matches!(
            crate::inbound::parse_inbound(&reserved),
            Err(crate::parse_error::InboundParseError::ReservedEncoding)
        ));
    }

    // ── R311y890: the ZBuf extension BODIES ──────────────────────────────
    //
    // Before this round the field layer could NAME an extension and not read
    // one: `ext_name` said `source_info` and the bytes under it came back as
    // `value: "20a1b2c3072a"`. Every test below fails against that state, and
    // fails by finding a `value` where a structure should be.
    //
    // Each fixture is minted by the encoder that IS the layout in this tree,
    // so the walker — a second implementation of that layout — is judged
    // against the producer rather than against its author's reading. That is
    // the same rule the linkstate walker was landed under (R311y597).

    /// `source_info` — the origin triple a sample carries, walked.
    ///
    /// Three assertions, each failing a different way. The triple must be READ
    /// (a walker that named the group and left the bytes under it would still
    /// satisfy a `find("source_info").is_some()` check); the entry must no
    /// longer carry a `value` (showing the same bytes twice is how a reader
    /// takes one field for two); and `agree` re-checks the TILING, which is
    /// what catches a body walked at the wrong base offset.
    #[test]
    fn a_source_info_ext_body_is_walked_into_the_origin_triple() {
        let zid = [0xA1u8, 0xB2, 0xC3];
        let body = crate::source_info_ext::encode_source_info_ext_body(&zid, 7, 42)
            .expect("a zid of 1 to 16 bytes");
        let bytes = msg_put(None, None, &[ext_zbuf(0x01, false, &body)], b"x");
        let f = agree(
            "MsgPut",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::MsgPut::decode(&mut c).expect("codec rejected fixture");
                b.len() - c.remaining()
            },
            walk_msg_put,
        );

        let si = f
            .find("source_info")
            .expect("the origin triple must be named");
        assert_eq!(raw(si, "zid"), zid.to_vec());
        assert_eq!(uint(si, "eid"), 7);
        assert_eq!(uint(si, "sn"), 42);
        assert_eq!(bits_of(si, "zid_len_m1"), 2, "3-byte zid is stored as 2");
        assert!(
            si.find("value").is_none(),
            "a walked body must not also be shown as opaque bytes",
        );
    }

    /// `responder_id` — the SAME leading byte and zid, and then it STOPS.
    ///
    /// The discriminator is the absence: this body has no `sn`, so a walker
    /// that reused `source_info`'s would read the byte AFTER the extension as
    /// one. It cannot be caught by asserting the zid and the eid — both are
    /// correct in that failure — so what pins it is `agree`, which compares
    /// the walker's consumed length against the codec's and reds the moment
    /// the walk runs one VLE past the entry.
    #[test]
    fn a_responder_id_ext_body_stops_where_source_info_would_read_an_sn() {
        let zid = [0x0Du8, 0x0E];
        let body = crate::response_build::encode_responder_ext_body(&zid, 11);
        let reply = concat(&[
            alloc::vec![0x04u8 | 0x20],
            alloc::vec![0x01u8],
            msg_put(None, None, &[], b"v"),
        ]);
        let bytes = concat(&[
            alloc::vec![0x1Bu8 | 0x20 | 0x40 | 0x80],
            vle(77),
            wireexpr(2, Some("r")),
            ext_zbuf(0x03, false, &body),
            reply,
        ]);
        let f = agree(
            "Response",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Response::decode(&mut c).expect("codec rejected fixture");
                b.len() - c.remaining()
            },
            walk_response,
        );

        let rid = f
            .find("responder_id")
            .expect("the responder identity must be named");
        assert_eq!(raw(rid, "zid"), zid.to_vec());
        assert_eq!(uint(rid, "eid"), 11);
        assert!(
            rid.find("sn").is_none(),
            "a responder is an entity, not a sample -- it carries no sn",
        );
        assert!(rid.find("value").is_none());
    }

    /// R3046 -- a Query's chain ends at the entry whose Z flag is clear, so the
    /// bytes of the NEXT message in the frame stay where they are, for the walker
    /// and for the generated codec alike. Before it both read every byte left as
    /// entries, and two queries in one frame ended in a chain overflow.
    #[test]
    fn a_query_chain_ends_at_its_last_entry_and_leaves_the_next_message() {
        let next = alloc::vec![0xfcu8, 0x01, 0x00, 0x00];
        let bytes = concat(&[
            alloc::vec![0x03u8 | 0x80],
            ext_zbuf(0x05, false, b"hi"),
            next.clone(),
        ]);

        let mut w = SpanCursor::new(&bytes);
        walk_query(&mut w).expect("the walker rejected a query followed by another message");
        assert_eq!(
            w.remaining(),
            next.len(),
            "the walker read into the next message"
        );

        let mut c = SceCursor::new(&bytes);
        wz_codecs::lent::Query::decode(&mut c).expect("the codec rejected it");
        assert_eq!(
            c.remaining(),
            next.len(),
            "the codec read into the next message"
        );
    }

    /// R3046 -- the value of a Query that follows a shared-memory marker is walked
    /// as a count and a list of slices, to the same end the codec reads to, with
    /// the length it declares read and not used. The bytes are the query upstream's
    /// router sent a wz queryable for `z_get_shm`: the marker (`0x84`), then the
    /// value (`0x43`) declaring 1026 bytes over eleven, a default encoding, one
    /// slice of kind `SHM_PTR` and its seven-byte descriptor.
    #[test]
    fn a_query_value_after_the_shm_marker_is_walked_as_slices() {
        let bytes = [
            0xa3u8, 0x03, 0x84, 0x43, 0x82, 0x08, 0x00, 0x01, 0x01, 0x07, 0x80, 0x08, 0xf2, 0x9e,
            0x01, 0x00, 0x00,
        ];
        let f = agree(
            "Query",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Query::decode(&mut c).expect("codec rejected");
                b.len() - c.remaining()
            },
            walk_query,
        );

        assert_eq!(uint(&f, "value_len"), 1026, "the declared length is read");
        assert_eq!(uint(&f, "slice_count"), 1);
        assert!(
            f.find("value_encoding").is_some(),
            "the encoding precedes the slices and is named apart from the header's"
        );
        let shm = f
            .find("shm_descriptor")
            .expect("the descriptor must be named");
        assert_eq!(shm.value, FieldValue::Opaque);
        assert_eq!(shm.span.end - shm.span.start, 7);
        assert!(
            f.find("value").is_none(),
            "a list of slices is not a run of bytes called `value`"
        );
    }

    /// An extension that shares only the shared-memory marker's 4-bit id does not
    /// put the value after it in the sliced shape, for the walker and for the
    /// codec alike. Upstream tells the marker by the header without its
    /// continuation flag, which is the one byte `0x04`
    /// (`commons/zenoh-codec/src/zenoh/mod.rs` @
    /// `let ext_shm = if iext::eid(self.header) == SID {`); an id-4 extension of
    /// any other shape is an unknown extension it skips. Both used to take the
    /// id alone, so each of these read the plain value that follows as slices.
    #[test]
    fn a_query_value_after_an_extension_of_the_markers_id_is_a_plain_value() {
        let mut body = encoding(0, None);
        body.extend_from_slice(b"v");
        let value = ext_zbuf(0x03, false, &body);
        for (name, lookalike) in [
            ("mandatory unit 0x14", ext_unit(0x14, true)),
            ("optional zint 0x24", ext_zint(0x04, true, 0)),
            ("mandatory zint 0x34", ext_zint(0x14, true, 0)),
            ("optional zbuf 0x44", ext_zbuf(0x04, true, &[])),
            ("mandatory zbuf 0x54", ext_zbuf(0x14, true, &[])),
        ] {
            let bytes = concat(&[alloc::vec![0x03u8 | 0x80], lookalike, value.clone()]);
            let f = agree(
                "Query",
                &bytes,
                |b| {
                    let mut c = SceCursor::new(b);
                    wz_codecs::lent::Query::decode(&mut c)
                        .unwrap_or_else(|e| panic!("{name}: the codec rejected it: {e:?}"));
                    b.len() - c.remaining()
                },
                walk_query,
            );
            let qb = f.find("query_body").unwrap_or_else(|| {
                panic!("{name}: the value is read as a plain value and named `query_body`")
            });
            assert_eq!(raw(qb, "payload"), b"v".to_vec(), "{name}");
            assert!(f.find("slice_count").is_none(), "{name}: no slices");
        }
    }

    /// `query_body` — the ext a reader that looks only at the message body
    /// never finds.
    ///
    /// A `Query` carries its VALUE in an extension, not in a field, so a
    /// dissector that leaves this body opaque cannot show a query's payload at
    /// all. The `schema` leg is deliberate: it makes the walk cross the
    /// encoding's OWN optional field before reaching the payload, so an
    /// encoding walked at the wrong width takes the schema's bytes for the
    /// payload and the two assertions disagree.
    #[test]
    fn a_query_value_ext_body_is_walked_into_its_encoding_and_payload() {
        let mut body = encoding(7, Some("json"));
        body.extend_from_slice(b"{\"k\":1}");
        let bytes = concat(&[alloc::vec![0x03u8 | 0x80], ext_zbuf(0x03, false, &body)]);

        let mut c = SpanCursor::new(&bytes);
        let f = group(
            "Query",
            0,
            bytes.len(),
            walk_query(&mut c).expect("the walker rejected its own fixture"),
        );
        assert_eq!(c.remaining(), 0, "the chain left bytes unread");
        assert_tiles(&f, 0, bytes.len());

        let qb = f.find("query_body").expect("the query VALUE must be named");
        assert_eq!(text(qb, "schema"), "json");
        assert_eq!(raw(qb, "payload"), b"{\"k\":1}".to_vec());
        assert!(qb.find("value").is_none());
    }

    /// `wire_expr` — the `Declare` common keyexpr ext, whose suffix is the
    /// REMAINDER of the body rather than a length-prefixed string.
    ///
    /// That difference is the reason it has its own walker, and it is what
    /// this test discriminates: reusing `walk_wireexpr` here would read the
    /// suffix's first byte (`'d'` = 100) as a length and run off the end.
    #[test]
    fn a_declare_keyexpr_ext_body_is_walked_rather_than_shown_as_hex() {
        let entry = crate::declare_ext_keyexpr::build_ext_keyexpr("demo/sub")
            .expect("the ext builder rejected a literal keyexpr");
        let body = match &entry.body {
            wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZbuf(z) => {
                z.value.as_slice().to_vec()
            }
            other => panic!("the keyexpr ext is not a ZBuf: {other:?}"),
        };
        let mut wire = alloc::vec![crate::declare_ext_keyexpr::KEYEXPR_EXT_HEADER];
        wire.extend(vle(body.len() as u64));
        wire.extend_from_slice(&body);

        let mut c = SpanCursor::new(&wire);
        let chain = walk_ext_chain_z(&mut c, crate::ext_name::ExtCarrier::DeclareCommon)
            .expect("the chain must walk");
        // `extensions`, the name the walkers give a chain -- the field-name
        // census reads this file whole, tests included, so a name invented in
        // a fixture is an invention it reds on. It caught this one.
        let f = group("extensions", 0, wire.len(), chain);
        assert_eq!(c.remaining(), 0);
        assert_tiles(&f, 0, wire.len());

        let we = f.find("wire_expr").expect("the keyexpr body must be named");
        assert_eq!(text(we, "suffix"), "demo/sub");
        assert_eq!(uint(we, "id"), 0, "a literal keyexpr is mapping id 0");
        assert_eq!(bits_of(we, "mapping"), 1, "a fresh literal is LOCAL");
        assert!(we.find("value").is_none());
    }

    /// `timestamp` — the network extension, walked with the SAME walker as the
    /// in-body one.
    ///
    /// Grounded in upstream rather than in the resemblance: zenoh's
    /// `WCodec<(&ext::TimestampType<ID>, bool)>` writes a `ZExtZBufHeader`
    /// and then `self.write(writer, &tstamp.timestamp)` — the ordinary
    /// `Timestamp` codec, which is `zint(time)` then the length-prefixed id
    /// (`zenoh-codec/src/network/mod.rs`, `zenoh-codec/src/core/timestamp.rs`).
    /// So this is one layout with two carriers, not two layouts that look
    /// alike, and it may share one walker.
    #[test]
    fn a_timestamp_ext_body_is_walked_with_the_in_body_walker() {
        let zid = [0x11u8, 0x22, 0x33, 0x44];
        let bytes = concat(&[
            alloc::vec![0x1Du8 | 0x80],
            wireexpr(1, None),
            ext_zbuf(0x02, false, &timestamp(0x0123_4567, &zid)),
            msg_put(None, None, &[], b"x"),
        ]);
        let f = agree(
            "Push",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Push::decode(&mut c).expect("codec rejected fixture");
                b.len() - c.remaining()
            },
            walk_push,
        );

        let ts = f
            .find("extensions")
            .and_then(|e| e.find("timestamp"))
            .expect("the extension timestamp must be named");
        assert_eq!(uint(ts, "time"), 0x0123_4567);
        assert_eq!(raw(ts, "zid"), zid.to_vec());
        assert!(ts.find("value").is_none());
    }

    /// A ZID FIELD IS AN IDENTITY: `kind` is `zid`, `value` is zenoh's
    /// spelling, and the span still names the raw wire bytes.
    ///
    /// The zid is `01 02 03 04` on purpose. A palindrome (`0a0a0a0a`) reads the
    /// same reversed, so a renderer with the order wrong passes every test
    /// written with one — which is how a consumer's fixtures hid this. Here the
    /// per-byte wire spelling (`01020304`) and zenoh's (`4030201`, the
    /// little-endian id read as a `u128`) differ in length as well as in digits,
    /// so neither the order nor the leading-zero rule can be wrong unseen.
    ///
    /// The expected text is a literal worked out by hand from the recipe, and
    /// the raw bytes are read back OUT OF THE INPUT at the span, so the test
    /// does not grade the renderer against the function it calls.
    #[test]
    fn a_zid_field_reaches_the_document_as_zenohs_spelling_over_its_raw_span() {
        let zid = [0x01u8, 0x02, 0x03, 0x04];
        let bytes = timestamp(0x0123_4567, &zid);
        let mut c = SpanCursor::new(&bytes);
        let fields = walk_timestamp(&mut c).expect("the timestamp walks");
        let field = fields
            .iter()
            .find(|f| f.name == "zid")
            .expect("a timestamp names its zid");

        assert_eq!(field.value, FieldValue::Zid(zid.to_vec()), "an identity");
        assert_eq!(
            &bytes[field.span.start..field.span.end],
            &zid[..],
            "the span names the raw wire bytes, not the identity text"
        );
        let json = to_json(field);
        assert!(json.contains("\"kind\":\"zid\""), "the word: {json}");
        assert!(
            json.contains("\"value\":\"4030201\""),
            "zenoh's spelling: {json}"
        );
        assert!(
            !json.contains("01020304"),
            "the per-byte wire spelling must not be what a zid prints: {json}"
        );
    }

    /// The two walkers whose zid length is a VLE count, and not a four-bit
    /// nibble, refuse a zid past sixteen bytes, as the generated codec of the
    /// same body does. Before the refusal a timestamp of a twenty-byte zid
    /// walked: its zid printed as the first sixteen bytes, and a selector
    /// term written from that print did not name the field it was read from
    /// (the `selector_term` fuzz target's soundness oracle found it).
    #[test]
    fn a_zid_longer_than_sixteen_bytes_is_refused_as_the_codec_refuses_it() {
        for (n, walks) in [(16usize, true), (17, false), (20, false)] {
            let zid: Vec<u8> = (1..=n as u8).collect();
            let bytes = timestamp(0x0123_4567, &zid);
            let walked = walk_timestamp(&mut SpanCursor::new(&bytes));
            let decoded = wz_codecs::timestamp::Timestamp::decode(&mut SceCursor::new(&bytes));
            assert_eq!(walked.is_ok(), walks, "the timestamp walk of {n} bytes");
            assert_eq!(decoded.is_ok(), walks, "the codec of {n} bytes");
            if !walks {
                assert_eq!(walked.unwrap_err(), CodecError::LengthOutOfRange);
            }

            // A linkstate entry with only its zid present (options P), its
            // psid and sn, and no links (`links_len` is always read).
            let entry = concat(&[
                alloc::vec![0x01],
                vle(7),
                vle(9),
                vle(n as u64),
                zid,
                vle(0),
            ]);
            let walked = walk_linkstate_entry(&mut SpanCursor::new(&entry));
            assert_eq!(walked.is_ok(), walks, "the linkstate walk of {n} bytes");
            if !walks {
                assert_eq!(walked.unwrap_err(), CodecError::LengthOutOfRange);
            }
        }
    }

    // ── R311y894: `Join`'s ZBuf `qos`, the per-priority next-SN table ─────
    //
    // The module doc above listed this body among the three left opaque
    // because upstream "declares a layout this tree does not yet encode".
    // For `qos` that reason was FALSE, and the falsity is why the body
    // stayed unread: `crate::multicast_join::qos_sns` has written
    // it since R311y227 and `decode_join_qos` reads it back, so the layout
    // has a producer HERE to be judged against — the very condition the
    // reason said was missing.

    /// The sixteen numbers a JOIN qos table carries, `(reliable,
    /// best_effort)` per priority with `Control` (0) first.
    ///
    /// Every one of them is distinct, so a walker that transposes a pair or
    /// reads the table backwards fails on a VALUE rather than on a count.
    /// Two are above 127, so a reader that took these for fixed-width bytes
    /// cannot pass either.
    const JOIN_QOS_TABLE: [(u64, u64); 8] = [
        (10, 11),
        (20, 21),
        (30, 31),
        (40, 41),
        (200, 201),
        (60, 61),
        (70, 71),
        (300, 301),
    ];

    /// A JOIN carrying `pairs` as its mandatory ZBuf `qos` extension.
    ///
    /// The base body is the CODEC's own encode and the ext body is the
    /// tree's own VLE encoder, laid in the order
    /// `crate::multicast_join::qos_sns` writes. `Z` is set on the
    /// transport header because the chain only exists when it is, and the
    /// ext header is `0x51` — id `0x1`, MANDATORY, ZBuf — which is the eid
    /// `crate::ext_name` matches on.
    ///
    /// The base `next_sn` pair is the `{0, 0}` DECOY a qos beacon writes
    /// (zenoh `multicast/link.rs` sets `next_sn = PrioritySn::DEFAULT` when
    /// the real SNs ride the ext), so a walker that reported the base pair
    /// as the table would show two zeros here and fail on every entry.
    fn join_with_qos_ext(pairs: &[(u64, u64)]) -> Vec<u8> {
        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: None,
            lease: 10_000,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
        };
        let mut body = Vec::new();
        for (r, b) in pairs {
            body.extend(vle(*r));
            body.extend(vle(*b));
        }
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_Z];
        bytes.extend_from_slice(&join.encode_to_vec());
        bytes.extend(ext_zbuf(0x01 | crate::ext_header::EXT_FLAG_M, false, &body));
        bytes
    }

    /// A qos JOIN shaped THE WAY ZENOH-PICO EMITS ONE: the `qos` entry carries
    /// the chain-MORE bit and a `patch` Z64 follows it.
    ///
    /// R311y895. `_z_join_encode` writes the qos header as
    /// `_Z_MSG_EXT_ID_JOIN_QOS | _Z_MSG_EXT_MORE(has_patch)`
    /// (`vendor/zenoh-pico/src/protocol/codec/transport.c:73`) and then emits
    /// `_Z_MSG_EXT_ID_JOIN_PATCH` when `Z_FEATURE_FRAGMENTATION` is on, which
    /// it is by default. So the ONE-ENTRY chain every other fixture here uses
    /// is not the shape a real pico beacon has, and this is the shape the
    /// walker will meet first in the field.
    fn join_with_qos_then_patch(pairs: &[(u64, u64)], patch: u64) -> Vec<u8> {
        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: None,
            lease: 10_000,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
        };
        let mut body = Vec::new();
        for (r, b) in pairs {
            body.extend(vle(*r));
            body.extend(vle(*b));
        }
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_Z];
        bytes.extend_from_slice(&join.encode_to_vec());
        bytes.extend(ext_zbuf(0x01 | crate::ext_header::EXT_FLAG_M, true, &body));
        bytes.extend(ext_zint(0x07, false, patch));
        bytes
    }

    /// The pico shape walks: the table is read AND the chained `patch` after it
    /// is still named and read.
    ///
    /// The discriminator is the SECOND entry. A body walker that consumed one
    /// byte too many would eat the patch header and the chain would end early
    /// — which the one-entry fixtures cannot see, because there is nothing
    /// after them to lose.
    #[test]
    fn a_pico_shaped_join_walks_the_qos_table_and_the_patch_chained_after_it() {
        let bytes = join_with_qos_then_patch(&JOIN_QOS_TABLE, 1);
        let f =
            dissect_transport_message(&bytes, 0).expect("the walker rejected a pico-shaped JOIN");
        assert_eq!(
            f.span.end,
            bytes.len(),
            "the walk must account for every byte of the datagram",
        );
        let exts = f.find("extensions").expect("the chain must be walked");

        let qos = exts.find("qos").expect("the SN table must still be walked");
        let rows: Vec<&Field> = match &qos.value {
            FieldValue::Nested(children) => children
                .iter()
                .filter(|c| c.name == "priority_sn")
                .collect(),
            other => panic!("the qos body must be a group of pairs, not {other:?}"),
        };
        assert_eq!(rows.len(), crate::qos::Priority::NUM);
        assert_eq!(uint(rows[0], "next_sn_reliable"), JOIN_QOS_TABLE[0].0);
        assert_eq!(uint(rows[7], "next_sn_best_effort"), JOIN_QOS_TABLE[7].1);

        // The chain's entries are groups named `ext`; what each one IS is the
        // `ext_name` LABEL inside it, not a field bearing that name. Asserting
        // `find("patch")` would look for a name this dissector never emits.
        let entries: Vec<&Field> = match &exts.value {
            FieldValue::Nested(children) => children.iter().filter(|c| c.name == "ext").collect(),
            other => panic!("the chain must be a group of entries, not {other:?}"),
        };
        let names: Vec<Option<FieldValue>> = entries
            .iter()
            .map(|e| e.find("ext_name").map(|n| n.value.clone()))
            .collect();
        assert_eq!(
            names,
            alloc::vec![
                Some(FieldValue::Label(Cow::Borrowed("qos"))),
                Some(FieldValue::Label(Cow::Borrowed("patch"))),
            ],
            "both chain entries must survive: the walked body and the one after it",
        );
    }

    /// The table is READ, and read as sixteen numbers rather than as hex.
    ///
    /// Three ways to fail, each a different defect. The pairs must carry the
    /// values the producer wrote (a walker off by one VLE reds on the first
    /// entry); the entry must no longer also show `value` (two renderings of
    /// three dozen bytes is how a reader takes one field for another); and
    /// the walk must TILE the datagram, which is what catches a body walked
    /// at the wrong base offset.
    #[test]
    fn a_join_qos_ext_body_is_walked_into_the_per_priority_sn_table() {
        let bytes = join_with_qos_ext(&JOIN_QOS_TABLE);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a qos JOIN");
        assert_eq!(
            f.span.end,
            bytes.len(),
            "the walk must account for every byte of the datagram",
        );

        let qos = f
            .find("extensions")
            .and_then(|e| e.find("qos"))
            .expect("the per-priority SN table must be named");
        assert!(
            qos.find("value").is_none(),
            "a walked body must not also be shown as opaque bytes",
        );

        let pairs: Vec<&Field> = match &qos.value {
            FieldValue::Nested(children) => children
                .iter()
                .filter(|c| c.name == "priority_sn")
                .collect(),
            other => panic!("the qos body must be a group of pairs, not {other:?}"),
        };
        assert_eq!(
            pairs.len(),
            crate::qos::Priority::NUM,
            "one SN pair per priority",
        );
        // The eight band names in WIRE order, typed out rather than derived
        // from `Priority::name` — an expectation read off the function under
        // test would agree with it however it was renumbered (R311y898).
        const BANDS: [&str; crate::qos::Priority::NUM] = [
            "Control",
            "RealTime",
            "InteractiveHigh",
            "InteractiveLow",
            "DataHigh",
            "Data",
            "DataLow",
            "Background",
        ];
        for (priority, (expected, pair)) in JOIN_QOS_TABLE.iter().zip(pairs.iter()).enumerate() {
            assert_eq!(
                pair.find("priority").map(|f| f.value.clone()),
                Some(FieldValue::Label(Cow::Borrowed(BANDS[priority]))),
                "the table is positional and runs Control (0) first",
            );
            assert_eq!(uint(pair, "next_sn_reliable"), expected.0);
            assert_eq!(uint(pair, "next_sn_best_effort"), expected.1);
        }
    }

    /// The CONTROL: a table that is not eight pairs must stay opaque.
    ///
    /// Both directions, because a length check alone catches only one. Seven
    /// pairs runs the walker off the end of the body; nine leaves two VLEs
    /// over after a walk that parsed whole. Either means "not the structure
    /// this build thought", and the honest answer to that is the raw bytes —
    /// not a table with a priority missing, and not one silently truncated.
    #[test]
    fn a_join_qos_body_that_is_not_eight_pairs_stays_opaque() {
        for pair_count in [7usize, 9] {
            let pairs: Vec<(u64, u64)> = (0..pair_count as u64).map(|i| (i, i + 1)).collect();
            let bytes = join_with_qos_ext(&pairs);
            let f = dissect_transport_message(&bytes, 0)
                .expect("a mis-sized qos body may not kill the envelope around it");
            assert_eq!(f.span.end, bytes.len(), "the envelope must still tile");
            let ext = f
                .find("extensions")
                .expect("the chain must still be walked");
            assert!(
                ext.find("priority_sn").is_none(),
                "{pair_count} pairs is not the JOIN qos table and must not be read as one",
            );
            assert!(
                ext.find("value").is_some(),
                "a body that does not walk must come back as raw bytes",
            );
        }
    }

    // ── R311y894: the establishment `shm`, the SECOND body the false reason
    // hid. `crate::extshm::encode_shm_init_syn_body` /
    // `encode_shm_init_ack_body` have produced this layout for as long as the
    // `session-extshm` feature has existed, so it met the walker rule too.

    /// A minimal `Init` — no A, no S — carrying `exts` as its chain.
    ///
    /// Hand-laid, like every envelope in this suite; what has to come from a
    /// producer is the extension BODY, which is the thing under test.
    fn init_with_exts(exts: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_INIT | wz_codecs::wire_const::FLAG_T_Z];
        bytes.push(0x09);
        bytes.push((3 << 4) | 0x01);
        bytes.extend_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]);
        for e in exts {
            bytes.extend_from_slice(e);
        }
        bytes
    }

    /// The `Init` chain entry for an `shm` ZBuf body — `0x42`, id `0x2`,
    /// OPTIONAL, ZBuf.
    fn init_shm_ext(body: &[u8]) -> Vec<u8> {
        ext_zbuf(0x02, false, body)
    }

    /// The InitSyn half — one VLE, the segment the initiator offers.
    #[test]
    fn an_init_shm_syn_body_is_walked_into_the_segment_it_offers() {
        let bytes = init_with_exts(&[init_shm_ext(&vle(0x0001_2345))]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an shm Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        let shm = f
            .find("extensions")
            .and_then(|e| e.find("shm"))
            .expect("the establishment shm body must be walked");
        assert_eq!(uint(shm, "alice_segment"), 0x0001_2345);
        assert!(
            shm.find("value").is_none(),
            "a walked body must not also be shown as opaque bytes",
        );
    }

    /// The InitAck half — the challenge the acceptor read out of that segment,
    /// then its own segment.
    ///
    /// The two halves share one eid and one carrier and are told apart by
    /// nothing but their LENGTH, which is why this leg and the one above are
    /// both needed: a walker that always read one VLE would pass the first and
    /// leave a byte over here, and one that always read two would fail the
    /// first outright.
    #[test]
    fn an_init_shm_ack_body_is_walked_into_the_challenge_and_the_segment() {
        let mut body = vle(0xDEAD_BEEF);
        body.extend(vle(0x77));
        let bytes = init_with_exts(&[init_shm_ext(&body)]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an shm Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        let shm = f
            .find("extensions")
            .and_then(|e| e.find("shm"))
            .expect("the establishment shm body must be walked");
        assert_eq!(uint(shm, "alice_challenge"), 0xDEAD_BEEF);
        assert_eq!(uint(shm, "bob_segment"), 0x77);
        assert!(
            shm.find("alice_segment").is_none(),
            "an ACK offers no segment of Alice's"
        );
        assert!(shm.find("value").is_none());
    }

    /// The CONTROL for the CARRIER, and it is what the guard on the arm buys.
    ///
    /// `Join` declares its own `shm` at the SAME id `0x2` with the SAME ZBuf
    /// encoding, and its layout is not this one — it is the row R311y605's
    /// rule still excludes, because nothing in this tree writes it. A dispatch
    /// keyed on the name alone would read a JOIN's opaque blob as a
    /// segment id and report a handshake that never happened.
    #[test]
    fn a_join_shm_body_is_not_read_as_the_establishment_one() {
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_JOIN | wz_codecs::wire_const::FLAG_T_Z];
        let join = wz_codecs::join::Join {
            version: 0x09,
            cbyte: (3 << 4) | 0x01,
            zid: sce_forge_runtime::codec::Bytes::try_from(&[0xA0u8, 0xA1, 0xA2, 0xA3] as &[u8])
                .unwrap(),
            s: None,
            lease: 10_000,
            next_sn_reliable: 0,
            next_sn_best_effort: 0,
        };
        bytes.extend_from_slice(&join.encode_to_vec());
        bytes.extend(ext_zbuf(
            0x02 | crate::ext_header::EXT_FLAG_M,
            false,
            &vle(0x0001_2345),
        ));
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a JOIN");
        let ext = f.find("extensions").expect("the chain must be walked");
        assert!(
            ext.find("alice_segment").is_none(),
            "a JOIN's shm is a different extension and must not be read as the Init one",
        );
        assert!(
            ext.find("value").is_some(),
            "it must come back as raw bytes"
        );
    }

    /// The walker agrees with THIS TREE'S producer, not with a reading of it.
    ///
    /// The two legs above lay their bodies with the shared `vle` helper, which
    /// makes them a test of the layout as I understand it. This one never lays
    /// a byte: the bodies come from `crate::extshm`'s encoders and the expected
    /// numbers from its decoders, so a walker that agreed with my reading and
    /// not with the producer fails HERE and nowhere else.
    #[cfg(feature = "session-extshm")]
    #[test]
    fn the_shm_walker_agrees_with_this_trees_establishment_producer() {
        let syn = crate::extshm::encode_shm_init_syn_body(0x0001_2345);
        let bytes = init_with_exts(&[init_shm_ext(&syn)]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a produced Init");
        let shm = f
            .find("extensions")
            .and_then(|e| e.find("shm"))
            .expect("the produced InitSyn body must be walked");
        assert_eq!(
            uint(shm, "alice_segment"),
            u64::from(
                crate::extshm::decode_shm_init_syn_body(&syn).expect("the producer's own decoder")
            ),
        );

        let ack = crate::extshm::encode_shm_init_ack_body(0xDEAD_BEEF, 0x77);
        let bytes = init_with_exts(&[init_shm_ext(&ack)]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a produced Init");
        let shm = f
            .find("extensions")
            .and_then(|e| e.find("shm"))
            .expect("the produced InitAck body must be walked");
        let (challenge, segment) =
            crate::extshm::decode_shm_init_ack_body(&ack).expect("the producer's own decoder");
        assert_eq!(uint(shm, "alice_challenge"), challenge);
        assert_eq!(uint(shm, "bob_segment"), u64::from(segment));
    }

    /// The CONTROL for the LENGTH: three VLEs is neither half, so it declines.
    #[test]
    fn an_init_shm_body_of_three_vles_stays_opaque() {
        let mut body = vle(1);
        body.extend(vle(2));
        body.extend(vle(3));
        let bytes = init_with_exts(&[init_shm_ext(&body)]);
        let f = dissect_transport_message(&bytes, 0).expect("a mis-sized body may not kill Init");
        let ext = f.find("extensions").expect("the chain must be walked");
        assert!(ext.find("alice_segment").is_none());
        assert!(ext.find("alice_challenge").is_none());
        assert!(
            ext.find("value").is_some(),
            "it must come back as raw bytes"
        );
    }

    /// The CONTROL, and it is what makes the five tests above discriminators
    /// rather than a walker that decodes whatever it is handed.
    ///
    /// `attachment` is USER bytes. The protocol says there is no structure
    /// there, so inventing one would be worse than showing hex — and it sits
    /// at `0x3` on a `Put`, the SAME id `responder_id` occupies on a
    /// `Response`. A dispatch keyed on the eid alone instead of on the
    /// carrier's name for it would walk this body as an identity and report a
    /// zid that nobody sent.
    #[test]
    fn an_attachment_ext_body_is_still_shown_as_bytes() {
        let att = b"\x20user-supplied";
        let bytes = msg_put(None, None, &[ext_zbuf(0x03, false, att)], b"x");
        let mut c = SpanCursor::new(&bytes);
        let f = group(
            "MsgPut",
            0,
            bytes.len(),
            walk_msg_put(&mut c).expect("walk"),
        );
        assert_eq!(
            f.find("ext_name").map(|n| n.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("attachment"))),
        );
        assert_eq!(raw(&f, "value"), att.to_vec());
        assert!(
            f.find("responder_id").is_none() && f.find("source_info").is_none(),
            "an opaque body must not be walked as an identity that shares its id",
        );
    }

    /// The DAMAGE PROBE: a body that does not walk cleanly DECLINES — the
    /// entry keeps its raw `value` and the message around it still parses.
    ///
    /// Two shapes, and the second is the one a length check alone misses: a
    /// body too short for the zid it announces, and a body that parses whole
    /// and leaves a byte over. Both mean "not the structure this build
    /// thought", and neither may kill the envelope — the rule the linkstate
    /// body established (R311y597).
    #[test]
    fn an_ext_body_that_does_not_walk_cleanly_stays_an_opaque_value() {
        let mut trailing = crate::source_info_ext::encode_source_info_ext_body(&[0xAA], 1, 2)
            .expect("a zid of 1 to 16 bytes");
        trailing.push(0xFF);
        for (body, label) in [
            (
                alloc::vec![0x20u8, 0xA1],
                "announces a 3-byte zid, carries 1",
            ),
            (trailing, "parses whole, one byte left over"),
        ] {
            let bytes = msg_put(None, None, &[ext_zbuf(0x01, false, &body)], b"x");
            let mut c = SpanCursor::new(&bytes);
            let f = group(
                "MsgPut",
                0,
                bytes.len(),
                walk_msg_put(&mut c)
                    .unwrap_or_else(|e| panic!("{label}: the envelope must still walk: {e:?}")),
            );
            assert_tiles(&f, 0, bytes.len());
            assert_eq!(raw(&f, "value"), body, "{label}");
            assert!(
                f.find("source_info").is_none(),
                "{label}: a declined body must not be shown as an origin triple",
            );
            assert_eq!(raw(&f, "payload"), b"x".to_vec(), "{label}");
        }
    }

    // ── R311y896: the auth ext body — the THIRD row the "opaque bytes" reason
    // hid, and it is false in the same shape R311y894 measured. The `0x3` body
    // is not a method's challenge bytes; it is an ext CHAIN of per-method
    // sub-extensions (`crate::auth_dispatch::AuthDispatch::mux` writes it,
    // `..::demux` reads it, and zenoh's own `establishment/ext/auth/mod.rs`
    // reads it as `Vec<ZExtUnknown>`), which is the one structure this
    // dissector already had a walker for.

    /// The `Init` chain entry for an `auth` ZBuf body — `0x43`, id `0x3`,
    /// OPTIONAL, ZBuf.
    fn init_auth_ext(body: &[u8]) -> Vec<u8> {
        ext_zbuf(0x03, false, body)
    }

    /// The ZBuf rows this build deliberately leaves as an opaque `value`, one
    /// row per `(carrier, upstream name)`, each with the reason.
    ///
    /// R311y896, open-debt item 389. These sentences used to be a paragraph in
    /// [`walk_ext_zbuf_body`]'s doc, where nothing could disagree with them —
    /// and they were wrong about `qos`, about `shm` and about `auth`, which is
    /// every row the paragraph ever covered. Here they are a SET, and
    /// [`every_zbuf_row_is_either_walked_or_declared_opaque`] holds the set
    /// against the dispatch both ways round.
    ///
    /// A reason here is still a human judgement — nothing machine-checks that
    /// "the protocol declares no structure" is TRUE. What the sweep removes is
    /// the other half of the failure: a judgement that was right when written
    /// and has since been overtaken now reds, on the round it is overtaken.
    const OPAQUE_ZBUF_BODIES: &[(crate::ext_name::ExtCarrier, &str, &str)] = &[
        (
            crate::ext_name::ExtCarrier::Join,
            "shm",
            "a DIFFERENT extension sharing `0x2` and the ZBuf encoding with the \
             establishment `shm`; upstream declares a layout and nothing in \
             this tree writes it, so a walker would be judged against nothing \
             but its author's reading (R311y605)",
        ),
        (
            crate::ext_name::ExtCarrier::Open,
            "shm_body",
            "two layouts under one identity: the OpenSyn body is the challenge \
             and the handoff counters, the OpenAck body the counters alone \
             (`crate::extshm`), and a ZBuf body walker is handed the body and \
             not the A flag that tells them apart",
        ),
        (
            crate::ext_name::ExtCarrier::Init,
            "region_name",
            "the region's name as its bytes with no framing of their own \
             (`crate::extregion`), so the value IS the reading",
        ),
        (
            crate::ext_name::ExtCarrier::Push,
            "ts_stack",
            "the interception stack `crate::ts_stack` reads; no dissector \
             walker is written for it yet, so the row renders as its bytes \
             until one is",
        ),
        (
            crate::ext_name::ExtCarrier::Request,
            "ts_stack",
            "as on `Push`",
        ),
        (
            crate::ext_name::ExtCarrier::Response,
            "ts_stack",
            "as on `Push`",
        ),
        (
            crate::ext_name::ExtCarrier::Put,
            "attachment",
            "USER bytes: the protocol declares no structure there, so walking \
             it would be inventing one",
        ),
        (
            crate::ext_name::ExtCarrier::Del,
            "attachment",
            "USER bytes, as on `Put`",
        ),
        (
            crate::ext_name::ExtCarrier::Query,
            "attachment",
            "USER bytes, as on `Put`",
        ),
    ];

    /// EVERY ZBuf row upstream declares is DECIDED: walked by
    /// [`zbuf_body_walker`], or listed in [`OPAQUE_ZBUF_BODIES`] with a reason.
    /// Never both, never neither, and no listed row that does not exist.
    ///
    /// # The three failures this reds on
    ///
    /// * A row `crate::ext_name` gains — a newer zenoh declaring an extension
    ///   this tree has never seen — with nobody deciding what to do about it.
    ///   Today that row would simply render as hex and no one would be told.
    /// * A row that GAINS a walker while its "it is opaque because…" entry
    ///   still stands. This is the shape the class actually fails in: R311y894
    ///   and R311y896 between them found all three of the paragraph's rows
    ///   false, each after hundreds of rounds. With this sweep the stale
    ///   sentence reds on the round the walker lands.
    /// * A row that LOSES its walker, or an opaque entry naming a row upstream
    ///   no longer declares — the same drift read from the other end.
    ///
    /// # Why it asks the dispatch and not the walk
    ///
    /// [`walk_ext_zbuf_body`] returns `None` both for "no walker" and for "the
    /// walker declined these bytes", so a sweep driven through it would need a
    /// VALID body per layout to tell those apart, and would quietly pass every
    /// row for which the author guessed the layout wrong. Asking
    /// [`zbuf_body_walker`] needs no body at all.
    #[test]
    fn every_zbuf_row_is_either_walked_or_declared_opaque() {
        let mut seen: Vec<(crate::ext_name::ExtCarrier, &str)> = Vec::new();
        let mut groups: Vec<&'static str> = Vec::new();
        for carrier in crate::ext_name::ALL_CARRIERS {
            for (_, _, enc, name) in crate::ext_name::rows(*carrier) {
                if *enc != crate::ext_header::EXT_ENC_ZBUF {
                    continue;
                }
                seen.push((*carrier, name));
                if let Some((group_name, _)) = zbuf_body_walker(*carrier, name) {
                    if !groups.contains(&group_name) {
                        groups.push(group_name);
                    }
                }
                let walked = zbuf_body_walker(*carrier, name).is_some();
                let opaque = OPAQUE_ZBUF_BODIES
                    .iter()
                    .any(|(c, n, _)| c == carrier && n == name);
                assert!(
                    walked != opaque,
                    "{carrier:?}/{name}: a ZBuf row must be walked XOR declared \
                     opaque — this one is {}",
                    if walked {
                        "BOTH: it walks and OPAQUE_ZBUF_BODIES still says it \
                         does not, which is the R311y894/R311y896 defect"
                    } else {
                        "NEITHER: nobody decided what this build does with it, \
                         so it renders as hex and says nothing"
                    },
                );
            }
        }
        // ANTI-VACUITY, and a SET rather than a count (R311y897). The old form
        // was `zbuf_rows >= OPAQUE.len() + 5`, which WEAKENS every time a row
        // stops being opaque — exactly the direction this file moves in. The
        // set of group names the dispatch is reachable at says the same thing
        // and cannot be satisfied by an accident: a walker no row selects any
        // more drops out of it, and a new one has to be admitted here on
        // purpose.
        groups.sort_unstable();
        assert_eq!(
            groups,
            alloc::vec![
                "auth",
                "multi_link",
                "multi_link_syn",
                "pubkey",
                "qos",
                "query_body",
                "responder_id",
                "shm",
                "source_info",
                "timestamp",
                "usrpwd",
                "wire_expr",
            ],
            "the sweep must reach every WALKED ZBuf row too, not only the \
             opaque ones",
        );
        // And no entry names a row upstream does not declare — the drift read
        // from the other end, which the loop above cannot see.
        for (carrier, name, why) in OPAQUE_ZBUF_BODIES {
            assert!(
                seen.contains(&(*carrier, name)),
                "{carrier:?}/{name} is declared opaque but is not a ZBuf row of \
                 that carrier any more",
            );
            assert!(!why.is_empty(), "{carrier:?}/{name}: a row needs a reason");
        }
    }

    /// R2052 (open-debt item 377) — THE OPAQUE REASON AND THE PRODUCER, HELD
    /// AGAINST EACH OTHER.
    ///
    /// # What the sweep above cannot see
    ///
    /// [`every_zbuf_row_is_either_walked_or_declared_opaque`] reds when a row
    /// GAINS A WALKER while [`OPAQUE_ZBUF_BODIES`] still says it has none. That
    /// is the LAST step of the failure, not the first. Item 377 names the first:
    /// a row whose reason is "nothing in this tree writes it" becomes false the
    /// day an ENCODER appears, and the walker is owed from that day — but the
    /// sweep only notices once someone has already written the walker.
    ///
    /// R311y894 measured the cost of that gap. Two of the three rows the
    /// paragraph then carried had had producers for HUNDREDS of rounds --
    /// `multicast_join::qos_sns` since R311y227 and
    /// `extshm::encode_shm_init_*_body` for as long as `session-extshm` existed
    /// -- and both sat excluded under a reason that was already false. Nobody
    /// found it by running anything; someone read the code.
    ///
    /// # What this checks instead
    ///
    /// The one row left whose reason is about ABSENCE of a producer is
    /// `Join/shm`. Its producer, if it ever appears, is `encode_join` -- that
    /// is the only thing in this tree that builds a Join. So the check is:
    /// derive the SET of extension ids `encode_join` actually emits, FROM ITS
    /// BYTES, and assert no `Join` row declared opaque is in it.
    ///
    /// Derived rather than declared, and by the DISSECTOR rather than by a
    /// second reader: a pinned literal would be one more thing to go stale, and
    /// that is the defect this test exists for.
    ///
    /// # Why the cfg is not a population-zero hole
    ///
    /// It looks like one twice over, and the second one WAS real until this
    /// round fixed it.
    ///
    /// The cfg itself is right: the claim is "nothing in this tree WRITES it",
    /// and only a build that HAS the writer can falsify it. A configuration
    /// without `session-multicast` has no `encode_join` to contradict the
    /// reason, so the gate's scope is exactly the claim's scope.
    ///
    /// ⚠ But a correctly-scoped gate still has to be RUN, and this one at first
    /// was not. MEASURED: `cargo test -p wz-session-core` (default features)
    /// reported zero occurrences of this test's name, and `cargo test
    /// --workspace` is not this tree's command at all — `no_std` and
    /// `http-send` unify into a `compile_error!`. Layer C1bn's `dissect-serde`
    /// arm does not select `session-multicast` either. So the test existed and
    /// ran nowhere, which is open-debt item 386's shape a third time in that
    /// lane. C1bn now carries a MULTICAST-UNION arm that selects the producer's
    /// features and pins this test BY NAME, exactly as R311y897 had to do for
    /// the auth walkers.
    ///
    /// # The cfg does not name the SECOND axis, and must not
    ///
    /// R2449 — one of the ids `encode_join` can emit is conditional on a
    /// feature this cfg deliberately does NOT list: the patch announcement
    /// rides `transport-fragmentation`. Adding it here would be the wrong
    /// repair twice over — it would narrow the LINKAGE below (the opaque-row
    /// claim is about builds that can produce a Join at all, not only ones that
    /// can chain), and it would hide the disagreement this test is now able to
    /// see. The expected set is derived from the capability instead, at the
    /// assertion, so this test is correct in every build that compiles it
    /// rather than in the one its author measured. Both arms of that
    /// derivation are reached: Layer C1bn's multicast-union arm runs the
    /// no-chain arm, and pre-push gate 2h's `wz-session-core` leg (which names
    /// `transport-fragmentation`) runs the chaining one.
    #[cfg(all(
        feature = "session-multicast",
        feature = "codec-join",
        feature = "transport-qos"
    ))]
    #[test]
    fn no_join_row_declared_opaque_is_one_encode_join_emits() {
        use crate::multicast_join::encode_join;
        use crate::multicast_params::MulticastParams;
        use crate::sn::MulticastTxConduits;
        use wz_codecs::whatami::WhatAmI;

        let base = MulticastParams {
            whatami: WhatAmI::Peer,
            zid: crate::session_zid::SessionZid::from_array([0x01, 0x02, 0x03, 0x04]),
            lease_ms: 5_000,
            join_interval_ms: 1,
            seq_num_res: 0x02,
            req_id_res: 0x02,
            batch_size: 2_048,
            is_qos: false,
            compression: false,
            tx_queue: crate::session_init_params::TxQueueConf::of_snapshot(
                &crate::policy::SessionPolicy::defaults(),
                &crate::limits::SessionLimits::BUILD,
            ),
            link_rx: crate::session_init_params::LinkRxConf::default(),
            max_sessions: None,
            policy: crate::policy::SessionPolicy::defaults(),
            limits: crate::limits::SessionLimits::BUILD,
        };

        // BOTH configurations, because the extension is `is_qos`-gated and a
        // sweep of one of them would be a sweep of half the producer.
        let mut emitted: alloc::vec::Vec<u64> = alloc::vec::Vec::new();
        for is_qos in [false, true] {
            let mut params = base.clone();
            params.is_qos = is_qos;
            let tx = MulticastTxConduits::new(crate::sn::mask_from_res(params.seq_num_res));
            let dgram = encode_join(&params, &tx);
            let walked = dissect_transport_message(&dgram, 0)
                .expect("the walker rejected a JOIN this tree produced");
            assert_eq!(
                walked.span.end,
                dgram.len(),
                "the walk must account for every byte the producer wrote, or \
                 the ids below are read out of a partial parse"
            );
            if let Some(exts) = walked.find("extensions") {
                if let FieldValue::Nested(children) = &exts.value {
                    for child in children {
                        if child.name != "ext" {
                            continue;
                        }
                        match child.find("ext_id").map(|f| &f.value) {
                            Some(FieldValue::Bits(id)) | Some(FieldValue::Uint(id)) => {
                                if !emitted.contains(id) {
                                    emitted.push(*id);
                                }
                            }
                            other => panic!("an ext entry with no readable id: {other:?}"),
                        }
                    }
                }
            }
        }
        emitted.sort_unstable();

        // WHETHER THE PATCH ID IS OWED IS DERIVED FROM THE CAPABILITY, not
        // spelled as a second copy of the producer's feature name. `encode_join`
        // announces this node's protocol level only in a build that can emit the
        // chain-boundary markers the level promises, so the honest expected set
        // is a FUNCTION of that capability -- and the capability is something to
        // ask the emitter rather than to declare: hand
        // [`crate::frame_encode::multicast_frame_or_fragments`] a frame past the
        // MTU and count the datagrams. One means this build passes an oversize
        // frame through and owes no announcement; more than one means it chains
        // and does. Deriving it also holds the two against each other, which a
        // feature name cannot: a build that announces a level it cannot chain,
        // or chains without announcing, reds here.
        //
        // R2449 -- this replaces a literal that was right for ONE build. R2417
        // added the announcement and the pin `[0x01, 0x07]` in one commit and
        // gated its SIBLING tests on the capability
        // (`multicast_join::tests::a_beacon_announces_this_nodes_patch_level` is
        // `#[cfg(all(transport-fragmentation, reassembly))]`) -- but not this
        // pin, whose own `#[cfg]` names only the three features the LINKAGE
        // below needs. MEASURED at `2941cdd8`, same test, same commit, two
        // builds: `dissect,session-multicast,codec-join,transport-qos` fails
        // `left: [1] right: [1, 7]`, and that set plus `transport-fragmentation`
        // passes. So `encode_join` neither gained nor lost an extension; the pin
        // was a single literal for a set that varies. Layer C1bn selects the
        // first of those two and had been red every completed run since R2417,
        // while pre-push gate 2h's `wz-session-core` leg selects the second and
        // stayed green -- which is why no local gate ever contradicted it.
        //
        // Retyping the literal as `[0x01]` would be the same defect mirrored:
        // right in this lane and wrong in every build that can chain. That is
        // also what the paragraph above means by derived rather than declared.
        let mut probe_tx = MulticastTxConduits::new(crate::sn::mask_from_res(base.seq_num_res));
        let chains = crate::frame_encode::multicast_frame_or_fragments(
            alloc::vec![0xAA; 4_096],
            0,
            true,
            128,
            &mut probe_tx,
            None,
        )
        .len()
            > 1;

        // ANTI-VACUITY, and it is the whole instrument: if the walk saw NO
        // extension at all then "no opaque row is emitted" would be true of a
        // blind test. The qos configuration above must contribute one, so `0x01`
        // is in the expected set unconditionally and no build of this test can
        // reach the linkage below on an empty walk.
        // R2417 — `0x07` is the id the patch announcement rides: a `EXT_ENC_Z64`
        // row of `ext_name::JOIN` ("patch") and NOT a `OPAQUE_ZBUF_BODIES` row,
        // so the walker below already renders it by name rather than as hex, and
        // no walker is owed. The `span.end` assertion above is what proves that
        // rather than the row table alone: the dissector accounted for every
        // byte of the chain, MORE bit included.
        let mut expected = alloc::vec![0x01u64];
        if chains {
            expected.push(0x07);
        }
        assert_eq!(
            emitted, expected,
            "the SET of extension ids `encode_join` emits is not the set this \
             build owes. It is a set rather than a count because either \
             direction matters: one FEWER means this test can no longer see an \
             extension and its conclusion below is vacuous, one MORE means this \
             tree started writing a Join extension it did not write before -- \
             and if that id is a row of OPAQUE_ZBUF_BODIES, that row's reason is \
             now false and a walker is owed. `expected` is DERIVED from whether \
             this build chains an oversize frame, so a mismatch on `0x07` alone \
             is the announcement and the capability disagreeing: either a level \
             is announced whose chain markers this build cannot emit (a patch-1 \
             receiver then refuses the chain) or a build that chains announces \
             nothing. Read the derivation above before touching either side -- \
             re-pinning a literal is what put this test in one build's terms",
        );

        // THE LINKAGE. Every `Join` row declared opaque must be an id the
        // producer does NOT emit -- which is what its reason claims.
        for (carrier, name, why) in OPAQUE_ZBUF_BODIES {
            if *carrier != crate::ext_name::ExtCarrier::Join {
                continue;
            }
            let id = crate::ext_name::rows(*carrier)
                .iter()
                .find(|(_, _, enc, n)| *enc == crate::ext_header::EXT_ENC_ZBUF && n == name)
                .map(|(id, _, _, _)| u64::from(*id))
                .unwrap_or_else(|| panic!("Join/{name} is not a ZBuf row of that carrier"));
            assert!(
                !emitted.contains(&id),
                "Join/{name} is declared opaque because \"{why}\" -- and \
                 `encode_join` now EMITS id {id:#x}. The reason is false as of \
                 this build: a walker is owed, and until it lands a reader sees \
                 hex for a body this tree writes itself. This is item 377's \
                 failure caught at the ENCODER rather than hundreds of rounds \
                 later at the walker.",
            );
        }
    }

    // ── R311y898: the Z64 AXIS. Every walker above reads a ZBuf body. The
    // `ExtZint` arm of `walk_ext_entry` has never had one, so a Z64 extension
    // renders as `value: <n>` whatever structure that number holds — and three
    // of the rows upstream declares are not scalars at all.

    /// A `Push` carrying one `qos` Z64 ext with this packed value, walked.
    fn push_with_qos(packed: u64) -> Field {
        let push = concat(&[
            alloc::vec![0x1Du8 | 0x80],
            wireexpr(1, None),
            ext_zint(0x1, true, packed),
            ext_zint(0x3 | crate::ext_header::EXT_FLAG_M, false, 9),
            msg_put(None, None, &[], b"x"),
        ]);
        let mut w = SpanCursor::new(&push);
        let f = group("Push", 0, push.len(), walk_push(&mut w).expect("walk"));
        assert_tiles(&f, 0, push.len());
        f
    }

    /// The `qos` entry of a walked chain under `parent`.
    fn qos_entry(parent: &Field) -> &Field {
        entry_named(
            parent.find("extensions").expect("the chain must be walked"),
            "qos",
        )
        .expect("the qos entry must be named")
    }

    /// R311y898 — the QoS byte is a BITFIELD, and until this round the field
    /// layer handed over the packed number.
    ///
    /// This is the most ordinary question a capture is opened with — what
    /// priority, whether the publisher blocks on congestion, whether the
    /// sample jumped the queue — and all three sat inside `value: 28`.
    #[test]
    fn a_pushs_qos_z64_is_read_into_priority_congestion_and_express() {
        // DataHigh(4) | nodrop(1<<3) | express(1<<4) == 0x1C.
        let f = push_with_qos(0x1C);
        let qos = qos_entry(&f);
        assert_eq!(
            qos.find("priority").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("DataHigh"))),
            "the priority sub-field must be READ, not left inside `value`",
        );
        assert_eq!(
            qos.find("congestion").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("Block"))),
        );
        assert_eq!(
            qos.find("express").map(|f| f.value.clone()),
            Some(FieldValue::Flag(true)),
        );
        // The packed value stays visible: a Z64 body IS its bytes, so the
        // reading aliases the span rather than replacing it.
        assert_eq!(
            qos.find("value").map(|f| f.value.clone()),
            Some(FieldValue::Uint(0x1C)),
        );
        // And the whole message still tiles, which is what says the aliasing
        // claim is true rather than intended.
        assert_eq!(
            qos.find("priority").map(|f| f.span),
            qos.find("value").map(|f| f.span),
        );
    }

    /// The three-way congestion field.
    ///
    /// Upstream congestion is TWO bits: `D_FLAG` (3) means `Block` whatever
    /// else is set, and `F_FLAG` (5) ALONE means `BlockFirst` — block for the
    /// first message with this strategy, drop the rest
    /// (`commons/zenoh-protocol/src/network/mod.rs`, `QoSType::
    /// get_congestion_control`, whose `(false, true)` arm is that value).
    ///
    /// Until R2946 this pinned a DIVERGENCE: the product's
    /// [`crate::qos::CongestionControl`] had two variants, so
    /// `QosLevel::congestion()` called this byte `Drop` while the walker said
    /// `BlockFirst`. The product gained the third variant (open-debt item 403),
    /// the divergence assertion redded as it said it would, and it now pins
    /// the opposite — that the product's decoder and the walker AGREE, which a
    /// regression of either reader breaks.
    #[test]
    fn a_qos_byte_that_blocks_only_the_first_is_read_as_neither_drop_nor_block() {
        // Data(5) | F_FLAG(1<<5), with bit 3 CLEAR — the arm a one-bit reading
        // cannot see.
        let f = push_with_qos(0x25);
        let qos = qos_entry(&f);
        assert_eq!(
            qos.find("congestion").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("BlockFirst"))),
            "bit 5 alone is upstream's BlockFirst, not Drop",
        );
        assert_eq!(
            crate::sample::QosLevel::from_raw(0x25).congestion(),
            crate::qos::CongestionControl::BlockFirst,
            "the product's own decoder names the byte the walker names",
        );
        // The CONTROL that says bit 3 still dominates, which is upstream's
        // `(true, _)` arm and not a symmetry a reader would guess.
        let both = push_with_qos(0x2D);
        assert_eq!(
            qos_entry(&both).find("congestion").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("Block"))),
        );
    }

    /// R311y913 (open-debt item 411) — `budget` IS THE ONLY ROW WITH A THIRD
    /// OUTCOME, AND NOW THAT IS A PINNED SET RATHER THAN ONE READING.
    ///
    /// # What was wrong with knowing it
    ///
    /// `absent_to_receiver` was attached to `budget` because a `NonZeroU32` was
    /// VISIBLE in one line of upstream's codec while somebody was reading it.
    /// Nothing swept the other rows for the same property, so "the only row
    /// with a third outcome is `budget`" was an observation and not a measured
    /// set — the shape item 47 calls being wider than the evidence.
    ///
    /// # The upstream sweep that settled it
    ///
    /// Every ext-arm assignment across upstream's whole network + transport
    /// codec set is one of nineteen shapes, and exactly ONE is a fallible
    /// constructor: `ext_limit = ext::BudgetType::new(l.value as u32)`
    /// (`zenoh-codec/src/network/request.rs:218`, `BudgetType = NonZeroU32`).
    /// Every other arm is `Some(x)` — where the optionality is the extension's
    /// PRESENCE and not a value meaning absent — or a bare value going through
    /// a narrowing type, which truncates rather than absents and is item 408's
    /// axis. `NonZeroUsize` occurs three times in that crate and none is an ext
    /// body; the SHM one (`core/shm.rs:126`) is `.ok_or(DidntRead)?`, a
    /// REFUSAL, which is a fourth outcome a row would have to be named for.
    ///
    /// # Why a test and not a script
    ///
    /// The sweep's input is the machine-local Rust reference, and `CLAUDE.md`
    /// forbids a committed gate naming a path to it. What is IN this tree is
    /// the conclusion, so that is what gets pinned: the set of rows whose zero
    /// means absent is exactly `{budget}`. A second row acquiring it reds here
    /// and has to be argued for, which is the property a one-off sweep cannot
    /// leave behind.
    #[test]
    fn budget_is_the_only_narrowed_row_whose_zero_means_absent() {
        // Driven off the DISPATCH, so a row added to `z64_body_walker` without
        // a thought about this axis cannot escape the sweep.
        let mut absent_rows: Vec<&'static str> = Vec::new();
        let mut narrowed_rows: Vec<&'static str> = Vec::new();
        for carrier in crate::ext_name::ALL_CARRIERS {
            for (_, _, enc, name) in crate::ext_name::rows(*carrier) {
                if *enc != crate::ext_header::EXT_ENC_Z64 {
                    continue;
                }
                let Some((group, walker)) = z64_body_walker(*carrier, name) else {
                    continue;
                };
                let fields = walker(0, Span { start: 0, end: 1 });
                let absent = fields
                    .as_deref()
                    .unwrap_or_default()
                    .iter()
                    .any(|f| f.name == "absent_to_receiver");
                if absent && !absent_rows.contains(&group) {
                    absent_rows.push(group);
                }
                if !narrowed_rows.contains(&group) {
                    narrowed_rows.push(group);
                }
            }
        }
        // ANTI-VACUITY: the sweep must have reached the narrowed rows at all.
        assert!(
            narrowed_rows.contains(&"budget")
                && narrowed_rows.contains(&"node_id")
                && narrowed_rows.contains(&"patch"),
            "the dispatch sweep did not reach the narrowed rows: {narrowed_rows:?}",
        );
        assert_eq!(
            absent_rows,
            alloc::vec!["budget"],
            "exactly one row's zero means ABSENT to a receiver, and it is \
             `budget` (`BudgetType = NonZeroU32`). A second row here needs the \
             upstream line that makes its zero an absence rather than a value",
        );
    }

    /// Bits no reading covers are NAMED, and this is the leg that separates a
    /// walker from a plausible one.
    ///
    /// Upstream's `From<ZExtZ64> for QoSType` is `ext.value as u8`, so it
    /// accepts any value and silently drops everything above the byte. A
    /// reading that showed three clean sub-fields for a value with bit 40 set
    /// would be every field correct and the message misreported — the
    /// [`walk_oam`] failure in miniature.
    #[test]
    fn a_qos_value_with_bits_no_reading_covers_says_so() {
        // Data(5) plus bit 6 (undefined in the byte) and bit 40 (outside it).
        let packed = 0x05 | 0x40 | (1u64 << 40);
        let f = push_with_qos(packed);
        let qos = qos_entry(&f);
        assert_eq!(
            qos.find("priority").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("Data"))),
            "the defined bits are still read",
        );
        assert_eq!(
            qos.find("undefined_bits").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0x40 | (1u64 << 40))),
            "everything the reading did not account for must be named",
        );

        // The CONTROL: a value the reading covers WHOLLY grows no such field,
        // so the name is a signal and not decoration.
        assert!(
            push_with_qos(0x05).find("undefined_bits").is_none(),
            "a fully-read value must not carry an undefined_bits field",
        );
    }

    /// R311y911 (open-debt item 412) — A TRANSPORT `qos` NAMES PRIORITY AND
    /// NOTHING ELSE, AND THE NETWORK CARRIERS ARE UNTOUCHED.
    ///
    /// # The discriminator is the PAIR, on ONE value
    ///
    /// `0x1D` is priority Data with the D and E bits set. On a network carrier
    /// those are `congestion=Block` and `express=true` and must stay so; on a
    /// transport carrier `transport::ext::QoSType<ID>` has neither accessor, so
    /// they are `undefined_bits`. Asserting only the Frame half would pass over
    /// a change that narrowed EVERY carrier — which would be the same defect
    /// pointing the other way, since a `Push`'s congestion really is read.
    ///
    /// # And the absences are asserted, not inferred from a count
    ///
    /// `congestion` and `express` must be ABSENT rather than zero: a reader
    /// handed `congestion=Drop` on a Frame is being shown a default as a
    /// reading, which is the whole of what item 412 was.
    #[test]
    fn a_transport_qos_reports_only_the_priority_its_carrier_type_defines() {
        const PACKED: u64 = 0x05 | 0x08 | 0x10;

        // `Frame`: Z for extensions, R for reliable, one qos ext, then a batch
        // holding one record so the payload arm is real rather than empty.
        let frame = concat(&[
            alloc::vec![0x05u8 | 0x20 | 0x80],
            vle(7),
            ext_zint(0x1 | crate::ext_header::EXT_FLAG_M, false, PACKED),
            alloc::vec![0x1Au8],
            vle(3),
        ]);
        let f = dissect_transport_message(&frame, 0).expect("frame did not dissect");
        assert_eq!(f.name, "Frame");
        assert_tiles(&f, 0, frame.len());
        let qos = qos_entry(&f);
        assert_eq!(
            qos.find("priority").map(|x| x.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("Data"))),
            "the three bits the carrier's own type defines are read",
        );
        assert!(
            qos.find("congestion").is_none(),
            "`transport::ext::QoSType` has no congestion accessor, so a \
             capture must not be shown one: {qos:?}",
        );
        assert!(qos.find("express").is_none(), "nor an express one: {qos:?}",);
        assert_eq!(
            qos.find("undefined_bits").map(|x| x.value.clone()),
            Some(FieldValue::Bits(0x18)),
            "and the bits the narrowing discarded are NAMED rather than \
             rendered as fields",
        );

        // `Fragment` shares the type, so it shares the reading.
        let frag = concat(&[
            alloc::vec![0x06u8 | 0x20 | 0x80],
            vle(3),
            ext_zint(0x1 | crate::ext_header::EXT_FLAG_M, false, PACKED),
            alloc::vec![0xDEu8, 0xAD],
        ]);
        let g = dissect_transport_message(&frag, 0).expect("fragment did not dissect");
        assert_eq!(g.name, "Fragment");
        let frag_qos = qos_entry(&g);
        assert!(
            frag_qos.find("congestion").is_none() && frag_qos.find("express").is_none(),
            "Fragment carries the same narrow type: {frag_qos:?}",
        );

        // THE CONTROL, and it is the half that stops the fix over-reaching: the
        // SAME value on a network carrier still reads all three, because
        // `network::ext::QoSType` defines all three and its receiver acts on
        // them.
        let push = push_with_qos(PACKED);
        let push_qos = qos_entry(&push);
        assert_eq!(
            push_qos.find("congestion").map(|x| x.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("Block"))),
            "a Push's congestion is a real reading and must be kept",
        );
        assert_eq!(
            push_qos.find("express").map(|x| x.value.clone()),
            Some(FieldValue::Flag(true)),
            "and so is its express bit",
        );
        assert!(
            push_qos.find("undefined_bits").is_none(),
            "the network reading covers this value wholly: {push_qos:?}",
        );
    }

    /// A `Request` carrying `node_id` then one `target` Z64 ext, and a bare
    /// `Query` body — the codec's default arm, which reads its lone header
    /// byte and nothing more.
    fn request_with_target(packed: u64) -> Vec<u8> {
        concat(&[
            alloc::vec![0x1Cu8 | 0x80],
            vle(7),
            wireexpr(0, None),
            ext_zint(0x3 | crate::ext_header::EXT_FLAG_M, true, 9),
            ext_zint(0x4 | crate::ext_header::EXT_FLAG_M, false, packed),
            alloc::vec![0x03u8],
        ])
    }

    /// A `Request`'s `target` — which matching queryables the query is FOR,
    /// three named values that rendered as `value: 2`.
    #[test]
    fn a_requests_target_is_read_as_the_queryables_it_selects() {
        for (packed, named) in [(0u64, "BestMatching"), (1, "All"), (2, "AllComplete")] {
            let bytes = request_with_target(packed);
            let f = agree(
                "Request",
                &bytes,
                |b| {
                    let mut c = SceCursor::new(b);
                    wz_codecs::lent::Request::decode(&mut c).expect("codec rejected");
                    b.len() - c.remaining()
                },
                walk_request,
            );
            let chain = f.find("extensions").expect("the chain must be walked");
            let target = entry_named(chain, "target").expect("the target entry must be named");
            assert_eq!(
                target.find("target").map(|f| f.value.clone()),
                Some(FieldValue::Label(Cow::Borrowed(named))),
                "target {packed} must be named",
            );
        }
    }

    /// The DECLINE arm, which is upstream's own behaviour and not a choice
    /// made here: `zenoh-codec`'s `network/request.rs` returns `DidntRead` for
    /// any target but `0`, `1`, `2`, so the whole `Request` is rejected. A
    /// reading that invented a fourth target would describe a query no peer
    /// would run — and, per [`walk_oam`]'s rule, declining must not kill the
    /// envelope around it either.
    #[test]
    fn a_target_value_upstream_rejects_is_not_given_a_name() {
        let bytes = request_with_target(7);
        let f = agree(
            "Request",
            &bytes,
            |b| {
                let mut c = SceCursor::new(b);
                wz_codecs::lent::Request::decode(&mut c).expect("codec rejected");
                b.len() - c.remaining()
            },
            walk_request,
        );
        let chain = f.find("extensions").expect("the chain must be walked");
        let entry = entry_named(chain, "target").expect("the entry is still NAMED");
        assert!(
            entry.find("target").is_none(),
            "an unnamed target value must not be given one",
        );
        assert_eq!(
            entry.find("value").map(|f| f.value.clone()),
            Some(FieldValue::Uint(7)),
            "and the raw value must survive the decline",
        );
    }

    /// A `DeclareQueryable`'s `queryable_info`: the complete flag at bit 0 and
    /// the hop distance at bits 8..24 — the two inputs a BestMatching route is
    /// chosen by, packed into one number.
    #[test]
    fn a_declare_queryables_info_is_read_into_complete_and_distance() {
        // complete | (distance 300 << 8). 300 straddles the byte, so a reading
        // that shifted by the wrong width lands somewhere visible.
        let packed = 0x01 | (300u64 << 8);
        let bytes = concat(&[
            alloc::vec![0x1Eu8 | 0x20],
            vle(99),
            alloc::vec![0x04u8 | 0x20 | 0x80],
            vle(5),
            wireexpr(0, Some("c")),
            ext_zint(0x01, false, packed),
        ]);
        let mut w = SpanCursor::new(&bytes);
        let f = group(
            "Declare",
            0,
            bytes.len(),
            walk_declare(&mut w).expect("walk"),
        );
        assert_tiles(&f, 0, bytes.len());
        let info = entry_named(
            f.find("extensions").expect("the chain must be walked"),
            "queryable_info",
        )
        .expect("the queryable_info entry must be named");
        assert_eq!(
            info.find("complete").map(|f| f.value.clone()),
            Some(FieldValue::Flag(true)),
        );
        assert_eq!(
            info.find("distance").map(|f| f.value.clone()),
            Some(FieldValue::Bits(300)),
        );
        // Read off the wire, so nothing says it came from the default, and no
        // defaulted group stands beside it.
        assert!(info.find("from_default").is_none());
        assert!(
            f.find("queryable_info").is_none(),
            "a sent extension must not also be shown as its default",
        );
        // The path a selector writes reads it where it reads the default.
        let complete = crate::dissect_schema::matching(&f, &QINFO_COMPLETE_PATH);
        assert_eq!(complete.len(), 1, "one reading at the path");
        assert_eq!(complete[0].value, FieldValue::Flag(true));
        assert!(
            crate::dissect_schema::matching(
                &f,
                &[
                    "Declare",
                    "decl_queryable",
                    "queryable_info",
                    "from_default"
                ],
            )
            .is_empty(),
            "the path of the marker must answer absent for a sent extension",
        );
    }

    /// The selector path of a queryable's completeness flag, which the wire's
    /// reading and the default's must both answer to.
    const QINFO_COMPLETE_PATH: [&str; 4] =
        ["Declare", "decl_queryable", "queryable_info", "complete"];

    /// A `Declare` carrying one `DeclareQueryable` whose body chain is `exts`,
    /// with no chain (Z clear) when `exts` is empty, walked and tiled.
    fn declare_queryable_with(exts: &[Vec<u8>]) -> Field {
        let z: u8 = if exts.is_empty() { 0 } else { 0x80 };
        let mut parts = alloc::vec![
            alloc::vec![0x1Eu8],
            alloc::vec![0x04u8 | 0x20 | z],
            vle(5),
            wireexpr(0, Some("c")),
        ];
        parts.extend(exts.iter().cloned());
        let bytes = concat(&parts);
        let mut w = SpanCursor::new(&bytes);
        let f = group(
            "Declare",
            0,
            bytes.len(),
            walk_declare(&mut w).expect("walk"),
        );
        assert_tiles(&f, 0, bytes.len());
        f
    }

    /// What an omitted `queryable_info` must show: the reading every receiver
    /// acts on (incomplete, distance 0), marked as the default's, at no width
    /// where the declaration ends, and at the path the wire's reading has.
    fn assert_default_queryable_info(f: &Field) {
        let end = f.span.end;
        let at_end = Span { start: end, end };
        let info = f
            .find("queryable_info")
            .expect("the omitted extension must be shown as its default");
        assert_eq!(info.span, at_end, "a default spans no wire bytes");
        for (name, want) in [
            ("complete", FieldValue::Flag(false)),
            ("distance", FieldValue::Bits(0)),
            ("from_default", FieldValue::Flag(true)),
        ] {
            let leaf = info.find(name).unwrap_or_else(|| panic!("{name} missing"));
            assert_eq!(leaf.value, want, "{name}");
            assert_eq!(leaf.span, at_end, "{name} spans no wire bytes");
        }
        assert!(
            info.find("undefined_bits").is_none(),
            "the default packs to zero, so nothing is left unread",
        );
        let complete = crate::dissect_schema::matching(f, &QINFO_COMPLETE_PATH);
        assert_eq!(complete.len(), 1, "one reading at the path");
        assert_eq!(complete[0].value, FieldValue::Flag(false));
    }

    /// A `DeclareQueryable` with no extension chain: upstream's reader leaves
    /// the info at its default and routes on that, so the tree shows it.
    #[test]
    fn a_declare_queryable_without_a_chain_shows_the_default_info() {
        let f = declare_queryable_with(&[]);
        assert!(f.find("extensions").is_none(), "the fixture sends no chain");
        assert_default_queryable_info(&f);
    }

    /// Z set, but the chain holds only an extension this carrier does not
    /// declare. Upstream skips it and the info stays the default, so the
    /// default is shown exactly as for a body with no chain at all.
    #[test]
    fn a_declare_queryable_whose_chain_lacks_the_info_shows_the_default_info() {
        let f = declare_queryable_with(&[ext_zint(0x02, false, 7)]);
        let chain = f.find("extensions").expect("the chain must be walked");
        assert!(
            entry_named(chain, "queryable_info").is_none(),
            "the fixture's chain must not carry the info",
        );
        assert_default_queryable_info(&f);
    }

    /// A `Push` whose routing-context `node_id` carries `packed`.
    fn push_with_node_id(packed: u64) -> Field {
        let push = concat(&[
            alloc::vec![0x1Du8 | 0x80],
            wireexpr(1, None),
            ext_zint(0x1, true, 0x05),
            ext_zint(0x3 | crate::ext_header::EXT_FLAG_M, false, packed),
            msg_put(None, None, &[], b"x"),
        ]);
        let mut w = SpanCursor::new(&push);
        let f = group("Push", 0, push.len(), walk_push(&mut w).expect("walk"));
        assert_tiles(&f, 0, push.len());
        f
    }

    /// The entry named `name` of a walked chain under `parent`.
    fn named_entry<'a>(parent: &'a Field, name: &str) -> &'a Field {
        entry_named(
            parent.find("extensions").expect("the chain must be walked"),
            name,
        )
        .unwrap_or_else(|| panic!("the {name} entry must be named"))
    }

    /// R311y899, item 408 — a value the REPORT shows and no receiver ever
    /// acts on.
    ///
    /// `node_id` was declared scalar because "the number is the whole of it",
    /// and upstream says otherwise in one line: `From<ZExtZ64> for NodeIdType`
    /// is `node_id: ext.value as u16`
    /// (`commons/zenoh-protocol/src/network/mod.rs:594-600`). It does not
    /// REJECT a wider value, it silently keeps the low sixteen bits — and this
    /// tree's own [`crate::ext_nodeid::read_source`] does the identical
    /// `v as u16`. So a capture carrying 70000 was reported as 70000 while
    /// every participant in it routed on 4464.
    #[test]
    fn a_node_id_wider_than_a_u16_reports_what_a_receiver_acts_on() {
        // 70000 == 0x1_1170: a u16 reader keeps 0x1170 and drops 0x1_0000.
        let f = push_with_node_id(70_000);
        let node = named_entry(&f, "node_id");
        assert_eq!(
            node.find("value").map(|f| f.value.clone()),
            Some(FieldValue::Uint(70_000)),
            "the WIRE value stays visible — the reading aliases it",
        );
        assert_eq!(
            node.find("read_as").map(|f| f.value.clone()),
            Some(FieldValue::Bits(4_464)),
            "upstream's `as u16` and this tree's `read_source` BOTH act on \
             4464; 70000 is a number nobody in this capture ever saw",
        );
        assert_eq!(
            node.find("undefined_bits").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0x1_0000)),
            "what the narrowing discarded is NAMED, not dropped — the scalar \
             counterpart of the walked rows' own field",
        );
        // The CONTROL, and it is what separates a reading from decoration: a
        // value that FITS grows neither field, so their presence is a finding.
        let fits = push_with_node_id(9);
        let node = named_entry(&fits, "node_id");
        assert!(
            node.find("read_as").is_none(),
            "a value a receiver acts on whole must not be restated",
        );
        assert!(node.find("undefined_bits").is_none());
    }

    /// The same disease on the establishment carrier, plus a DIVERGENCE the
    /// two implementations already carry.
    ///
    /// Upstream `PatchType` is a `u8` newtype and `From<ZExtZ64>` is
    /// `Self(ext.value as u8)` (`transport/mod.rs:344-348`), so a peer
    /// announcing 256 is read by stock zenoh as announcing `NONE`. This
    /// tree's [`crate::extpatch::peer_patch`] SATURATES instead
    /// (`u8::try_from(..).unwrap_or(u8::MAX)`), deliberately and with its
    /// reason written down. The walker follows the WIRE's own reference
    /// reader, exactly as `read_qos_z64` does for the third congestion state,
    /// and the second half of this test pins the disagreement so it reds on
    /// the round either side moves.
    #[test]
    fn a_patch_level_wider_than_a_byte_is_read_as_upstream_reads_it() {
        let bytes = init_with_exts(&[ext_zint(
            crate::ext_header::establishment_ext_id::PATCH,
            false,
            256,
        )]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a patch Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        let patch = named_entry(&f, "patch");
        assert_eq!(
            patch.find("read_as").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0)),
            "`Self(ext.value as u8)` truncates: a peer announcing 256 is read \
             by stock zenoh as announcing NOTHING",
        );
        assert_eq!(
            patch.find("undefined_bits").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0x100)),
        );
        // The DIVERGENCE: this tree reads the same bytes as `u8::MAX`. If this
        // line reds, one of the two moved — decide which, then move this
        // walker to match whichever is the reference reader.
        let entry = wz_codecs::ext_entry::ExtEntryOwned {
            header: crate::extpatch::PATCH_EXT_ID | crate::ext_header::EXT_ENC_Z64,
            body: wz_codecs::ext_entry::ExtEntryOwnedVariant::CodecZenohExtZint(
                wz_codecs::ext_zint::ExtZint { value: 256 },
            ),
        };
        assert_eq!(
            crate::extpatch::peer_patch(&[entry]),
            u8::MAX,
            "this pins the DIVERGENCE: wz saturates where upstream truncates, \
             so the same byte means `newest known` here and `none` there",
        );
    }

    /// A `Request` carrying one `budget` Z64 ext and a bare `Query` body.
    fn request_with_budget(packed: u64) -> Field {
        let bytes = concat(&[
            alloc::vec![0x1Cu8 | 0x80],
            vle(7),
            wireexpr(0, None),
            ext_zint(0x5, false, packed),
            alloc::vec![0x03u8],
        ]);
        let mut w = SpanCursor::new(&bytes);
        let f = group(
            "Request",
            0,
            bytes.len(),
            walk_request(&mut w).expect("walk"),
        );
        assert_tiles(&f, 0, bytes.len());
        f
    }

    /// The narrowing whose zero is not a zero.
    ///
    /// `BudgetType` is `NonZeroU32` and the codec builds it with
    /// `ext::BudgetType::new(l.value as u32)`
    /// (`zenoh-codec/src/network/request.rs:216-219`), so the value is
    /// narrowed AND a low word of zero collapses the whole extension to
    /// `None` — the receiver runs the query with NO reply budget at all.
    /// Reporting `value: 4294967296` for that is the widest possible miss:
    /// the number says "four billion replies" and the peer accepts every one.
    #[test]
    fn a_budget_that_narrows_to_zero_is_no_budget_at_all() {
        let f = request_with_budget(1u64 << 32);
        let budget = named_entry(&f, "budget");
        assert_eq!(
            budget.find("read_as").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0)),
        );
        assert_eq!(
            budget.find("undefined_bits").map(|f| f.value.clone()),
            Some(FieldValue::Bits(1u64 << 32)),
        );
        assert_eq!(
            budget.find("absent_to_receiver").map(|f| f.value.clone()),
            Some(FieldValue::Flag(true)),
            "`NonZeroU32::new(0)` is `None`: the peer reads this Request as \
             carrying no budget, which is the OPPOSITE of a huge one",
        );
        // A literal zero is the SAME finding with nothing truncated, which is
        // why the flag cannot be derived from `undefined_bits`.
        let zero = request_with_budget(0);
        let budget = named_entry(&zero, "budget");
        assert_eq!(
            budget.find("absent_to_receiver").map(|f| f.value.clone()),
            Some(FieldValue::Flag(true)),
        );
        assert!(
            budget.find("undefined_bits").is_none(),
            "nothing was discarded — only the zero-means-absent rule bit",
        );
        // The CONTROL: an ordinary budget grows none of the three.
        let ok = request_with_budget(100);
        let budget = named_entry(&ok, "budget");
        assert!(budget.find("read_as").is_none());
        assert!(budget.find("undefined_bits").is_none());
        assert!(budget.find("absent_to_receiver").is_none());
    }

    /// The `qos` dispatch REACHES the transport carriers, which the network
    /// tests above cannot show: `Frame` declares `qos` MANDATORY and writes its
    /// ext chain BEFORE the batch, so a dispatch keyed only on the network
    /// carriers would leave every frame in a capture unread.
    ///
    /// ⚠ R311y911 (open-debt item 412) — this test was
    /// `a_frames_mandatory_qos_is_read_like_a_pushs` and asserted that a
    /// Frame's `express` flag came back `true`. It was a faithful test of the
    /// code as it then stood, and the claim in its NAME was the defect: a Frame
    /// carries `transport::ext::QoSType<ID>`, which has no express accessor and
    /// no congestion accessor, so a Frame's qos is NOT read like a Push's. What
    /// the test was really guarding — that the dispatch reaches this carrier at
    /// all — is kept, and the reading it asserts is now the narrow one. The
    /// three-field claim lives in
    /// `a_transport_qos_reports_only_the_priority_its_carrier_type_defines`,
    /// which holds both carriers against each other on one value.
    #[test]
    fn a_frames_mandatory_qos_is_reached_by_the_dispatch() {
        let record = concat(&[
            alloc::vec![0x1Du8],
            wireexpr(1, None),
            msg_put(None, None, &[], b"aa"),
        ]);
        // RealTime(1) | bit 4 == 0x11. On a network carrier bit 4 is `express`;
        // here it is outside `P_MASK` and therefore undefined.
        let frame = concat(&[
            alloc::vec![0x05u8 | 0x20 | 0x80],
            vle(1_000_000),
            ext_zint(0x1 | crate::ext_header::EXT_FLAG_M, false, 0x11),
            record,
        ]);
        let f = dissect_transport_message(&frame, 0).expect("frame did not dissect");
        assert_tiles(&f, 0, frame.len());
        let qos = qos_entry(&f);
        assert_eq!(
            qos.find("priority").map(|f| f.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("RealTime"))),
            "the dispatch reached this carrier, which is what this test is for",
        );
        assert_eq!(
            qos.find("undefined_bits").map(|f| f.value.clone()),
            Some(FieldValue::Bits(0x10)),
            "and bit 4 is named rather than rendered as an `express` reading",
        );
    }

    /// The Z64 rows this build reads AS the number they carry, one row per
    /// `(carrier, upstream name)`, each with the reason.
    ///
    /// R311y898, the Z64 twin of [`OPAQUE_ZBUF_BODIES`], and born as a SET for
    /// the reason that set exists: the paragraph form of the same list went
    /// stale three rows out of three on the ZBuf axis, each time by describing
    /// a layer one level away from the row it was filed against.
    ///
    /// "Scalar" here means the value IS the answer — a nonce, a version, a
    /// count, a millisecond budget — so `value: <n>` is already the whole
    /// reading and a sub-field would be inventing one.
    const SCALAR_Z64_BODIES: &[(crate::ext_name::ExtCarrier, &str, &str)] = &[
        (
            crate::ext_name::ExtCarrier::Init,
            "qos_link",
            "upstream declares `QoSLink = zextz64!(0x1, false)` and no codec \
             anywhere packs or unpacks it — the value is carried whole. \
             NOTE this is NOT the QoS byte: `Init` puts a UNIT presence marker \
             at the same id, which is why the dispatch is keyed on the \
             encoding as well as the name",
        ),
        (
            crate::ext_name::ExtCarrier::Open,
            "remote_bound",
            "the side of a region boundary the sender puts the receiver on, \
             a `Bound` sent as its discriminant (`crate::extbound`). Rendered \
             as that number: no walker names the two values yet, as `target`'s \
             does",
        ),
        (
            crate::ext_name::ExtCarrier::Request,
            "timeout",
            "how long it will wait — milliseconds",
        ),
        (
            crate::ext_name::ExtCarrier::Auth,
            "usrpwd",
            "the usrpwd InitAck CHALLENGE — upstream stores this z64 straight \
             into `state.nonce` and echoes it back \
             (`establishment/ext/auth/usrpwd.rs`), so the number is the whole \
             of it. The method's OTHER two encodings on this same id are a \
             UNIT offer and the ZBuf {user, hmac} R311y897 walked",
        ),
    ];

    /// EVERY Z64 row upstream declares is DECIDED: read by
    /// [`z64_body_walker`], or listed in [`SCALAR_Z64_BODIES`] with a reason.
    /// Never both, never neither, and no listed row that does not exist.
    ///
    /// The Z64 twin of
    /// [`every_zbuf_row_is_either_walked_or_declared_opaque`], and it reds on
    /// the same three drifts: a row `crate::ext_name` gains with nobody
    /// deciding about it, a row that GAINS a reading while its "it is just the
    /// number" entry still stands, and a row that loses its reading or is
    /// listed after upstream stopped declaring it.
    ///
    /// This axis had no such gate for its whole life because it had no walker
    /// either — a whole ENCODING nobody had asked the question of, which is
    /// the state the ZBuf axis was in before R311y890.
    /// The NARROWED rows, each paired with the module that OWNS its width.
    ///
    /// R311y901, open-debt item 410. The widths used to be three literals in
    /// the walkers — `16`, `8`, `32` — asserting what upstream casts to, with
    /// one doc sentence per row as the only thing measuring the assertion. A
    /// literal cannot be wrong in a way anything notices: if upstream widened
    /// `NodeIdType` to `u32` the report would be sixteen bits wrong and every
    /// test in this workspace would stay green.
    ///
    /// The fix is not a comparison, it is a REMOVAL: each width now comes from
    /// the module that performs the narrowing, so the walker and its pair
    /// cannot disagree — there is one constant, not two numbers that happen to
    /// match. This table is what the gate below sweeps, and it names the pair
    /// so a reader can see WHICH module each width belongs to.
    ///
    /// ⚠ The pairs are three DIFFERENT kinds of thing, which is why this binds
    /// the WIDTH and never the narrowing rule:
    ///
    /// | row | pair | rule |
    /// |---|---|---|
    /// | `node_id` | READER [`crate::ext_nodeid::read_source`] | truncates, same as here |
    /// | `patch` | READER [`crate::extpatch::peer_patch`] | **SATURATES** — deliberately different |
    /// | `budget` | PRODUCER [`crate::request_build::RequestQueryBuilder::request_budget`] | nothing in this tree reads one |
    ///
    /// A gate that bound the rules by value equality would turn `patch`'s
    /// intended divergence into a false red, and would have no pair at all to
    /// bind `budget` to.
    const NARROWED_ROWS: &[(&str, u32, Z64BodyWalker)] = &[
        ("node_id", crate::ext_nodeid::NODE_ID_BITS, read_node_id_z64),
        ("patch", crate::extpatch::PATCH_BITS, read_patch_z64),
        ("budget", crate::request_build::BUDGET_BITS, read_budget_z64),
    ];

    /// EVERY narrowed row reads at exactly the width its owning module
    /// declares — silent one below the boundary, and naming what it discarded
    /// one above.
    ///
    /// The boundary is COMPUTED from the pair's constant, never written here,
    /// so this test cannot drift from the walkers the way the literals could
    /// drift from their pairs. Both sides are asserted because only the pair
    /// of them pins a width: a walker that never spoke would satisfy the
    /// `inside` leg, and one that always spoke would satisfy the `outside` leg.
    #[test]
    fn every_narrowed_row_reads_at_the_width_its_owning_module_declares() {
        let span = Span { start: 0, end: 1 };
        let mut covered: Vec<&str> = Vec::new();
        for (name, bits, walker) in NARROWED_ROWS {
            let bits = *bits;
            assert!(
                bits > 0 && bits < 64,
                "{name}: a width of {bits} has no boundary inside a u64, so \
                 this row's legs would be about nothing",
            );
            let inside = (1u64 << bits) - 1;
            let outside = 1u64 << bits;

            // INSIDE — a receiver acts on this value as written, so R311y899's
            // rule says the reading must say nothing at all.
            let quiet = walker(inside, span);
            let spoke: Vec<&str> = quiet
                .iter()
                .flatten()
                .map(|f| f.name.as_ref())
                .filter(|n| *n == "read_as" || *n == "undefined_bits")
                .collect();
            assert!(
                spoke.is_empty(),
                "{name}: the widest value that FITS in {bits} bit(s) ({inside}) \
                 was reported as narrowed {spoke:?}. Every conforming message \
                 would carry a false finding",
            );

            // OUTSIDE — one bit past the boundary the pair acts at.
            let loud = walker(outside, span).unwrap_or_else(|| {
                panic!(
                    "{name}: a value one bit past the {bits}-bit boundary \
                     ({outside}) produced NO reading, so the dissector reports \
                     a number no receiver acts on"
                )
            });
            let discarded = loud
                .iter()
                .find(|f| f.name == "undefined_bits")
                .unwrap_or_else(|| {
                    panic!(
                        "{name}: {outside} exceeds the {bits} bit(s) its module \
                         narrows to and no `undefined_bits` was emitted; fields \
                         were {:?}",
                        loud.iter().map(|f| f.name.as_ref()).collect::<Vec<&str>>()
                    )
                });
            assert_eq!(
                discarded.value,
                FieldValue::Bits(outside),
                "{name}: the discarded bits must be exactly what lies above \
                 the {bits}-bit boundary",
            );
            covered.push(name);
        }
        // ANTI-VACUITY as a SET, not a count (R311y897's shape): a count still
        // reads as three if one row silently swapped for another.
        assert_eq!(
            covered,
            ["node_id", "patch", "budget"],
            "the narrowed-row sweep did not cover the rows it declares",
        );
    }

    #[test]
    fn every_z64_row_is_either_walked_or_declared_scalar() {
        let mut seen: Vec<(crate::ext_name::ExtCarrier, &str)> = Vec::new();
        let mut walked_rows: Vec<String> = Vec::new();
        for carrier in crate::ext_name::ALL_CARRIERS {
            for (_, _, enc, name) in crate::ext_name::rows(*carrier) {
                if *enc != crate::ext_header::EXT_ENC_Z64 {
                    continue;
                }
                seen.push((*carrier, name));
                let walked = z64_body_walker(*carrier, name).is_some();
                if walked {
                    walked_rows.push(alloc::format!("{carrier:?}/{name}"));
                }
                let scalar = SCALAR_Z64_BODIES
                    .iter()
                    .any(|(c, n, _)| c == carrier && n == name);
                assert!(
                    walked != scalar,
                    "{carrier:?}/{name}: a Z64 row must be read XOR declared \
                     scalar — this one is {}",
                    if walked {
                        "BOTH: it has a reading and SCALAR_Z64_BODIES still \
                         says the number is the whole of it"
                    } else {
                        "NEITHER: nobody decided what this build does with it, \
                         so it renders as one number and says nothing"
                    },
                );
            }
        }
        // ANTI-VACUITY as a SET of ROWS, not of walker names and not a count.
        // The row set is the stronger pin of the two: `qos` is read on TEN
        // carriers and a group-name set would still be satisfied with nine, so
        // a dispatch that quietly dropped `Frame` — the carrier every batch in
        // a capture goes through — would pass.
        walked_rows.sort_unstable();
        assert_eq!(
            walked_rows,
            alloc::vec![
                "Declare/node_id",
                "Declare/qos",
                "DeclareQueryable/queryable_info",
                "Fragment/qos",
                "Frame/qos",
                "Init/patch",
                "Interest/node_id",
                "Interest/qos",
                "Join/patch",
                "NetworkOam/qos",
                "Push/node_id",
                "Push/qos",
                "Request/budget",
                "Request/node_id",
                "Request/qos",
                "Request/target",
                "Response/qos",
                "ResponseFinal/qos",
                "TransportOam/qos",
            ],
            "the sweep must reach every READ Z64 row too, not only the scalar \
             ones",
        );
        // And no entry names a row upstream does not declare — the drift read
        // from the other end, which the loop above cannot see.
        for (carrier, name, why) in SCALAR_Z64_BODIES {
            assert!(
                seen.contains(&(*carrier, name)),
                "{carrier:?}/{name} is declared scalar but is not a Z64 row of \
                 that carrier any more",
            );
            assert!(!why.is_empty(), "{carrier:?}/{name}: a row needs a reason");
        }
    }

    /// The rendering is the DISPATCH read back, both ways round, for both
    /// encodings that have walkers — the invariant that lets a consumer's help
    /// text be pinned to it instead of to a second list (R311y898, item 398).
    #[test]
    fn the_readable_ext_bodies_line_is_the_dispatch_read_back() {
        for (enc, name) in [
            (crate::ext_header::EXT_ENC_ZBUF, "ZBuf"),
            (crate::ext_header::EXT_ENC_Z64, "Z64"),
        ] {
            let line = readable_ext_bodies_line(enc);
            let mut rendered: Vec<&str> = line.split(", ").collect();
            let mut from_dispatch: Vec<String> = Vec::new();
            for carrier in crate::ext_name::ALL_CARRIERS {
                for (_, _, row_enc, row) in crate::ext_name::rows(*carrier) {
                    if *row_enc != enc {
                        continue;
                    }
                    let reads = if enc == crate::ext_header::EXT_ENC_ZBUF {
                        zbuf_body_walker(*carrier, row).is_some()
                    } else {
                        z64_body_walker(*carrier, row).is_some()
                    };
                    if reads {
                        from_dispatch.push(alloc::format!("{carrier:?}/{row}"));
                    }
                }
            }
            assert!(
                !from_dispatch.is_empty(),
                "{name}: the dispatch reads nothing, so this test asserts nothing",
            );
            from_dispatch.sort_unstable();
            rendered.sort_unstable();
            let expected: Vec<&str> = from_dispatch.iter().map(String::as_str).collect();
            assert_eq!(
                rendered, expected,
                "{name}: the rendering and the dispatch must be one fact",
            );
        }
        // A UNIT extension has no body, so the honest answer is nothing — and
        // it must be EMPTY rather than a panic or a stale row, because a
        // consumer asking "what do you read at this encoding" is entitled to
        // "nothing" as an answer.
        assert_eq!(
            readable_ext_bodies_line(crate::ext_header::EXT_ENC_UNIT),
            "",
            "a UNIT row carries no body to read",
        );
    }

    /// The `ext_name` label of every `ext` group DIRECTLY under `parent`, in
    /// chain order.
    ///
    /// Enumerated rather than searched on purpose: `Field::find` answers with
    /// the first match anywhere below, and a chain is a SEQUENCE whose second
    /// entry is exactly what a mux test is about.
    fn ext_names_in_order(parent: &Field) -> Vec<String> {
        let FieldValue::Nested(children) = &parent.value else {
            return Vec::new();
        };
        children
            .iter()
            .filter(|f| f.name == "ext")
            .map(|f| match f.find("ext_name").map(|n| &n.value) {
                Some(FieldValue::Label(l)) => String::from(l.as_ref()),
                _ => String::from("<unnamed>"),
            })
            .collect()
    }

    /// Whether `parent` has a DIRECT child by this name — the check
    /// `Field::find` cannot make, because a walked auth chain legitimately
    /// contains a `value` several levels down (a pubkey sub-ext body is opaque
    /// and stays so) while the walked entry itself must have none.
    fn has_direct_child(parent: &Field, name: &str) -> bool {
        match &parent.value {
            FieldValue::Nested(children) => children.iter().any(|f| f.name == name),
            _ => false,
        }
    }

    /// The `ext` group whose `ext_name` is `name`, at the TOP level of a walked
    /// chain.
    fn entry_named<'a>(parent: &'a Field, name: &str) -> Option<&'a Field> {
        let FieldValue::Nested(children) = &parent.value else {
            return None;
        };
        children.iter().find(|f| {
            f.name == "ext"
                && matches!(
                    f.find("ext_name").map(|n| &n.value),
                    Some(FieldValue::Label(l)) if l.as_ref() == name,
                )
        })
    }

    /// The auth ext multiplexes N methods into ONE extension, so the body is a
    /// chain and its entries are the methods.
    ///
    /// usrpwd's InitSyn is a UNIT marker and pubkey's is a ZBuf: two encodings
    /// riding one chain, which is why the sub-entry table is keyed on the eid
    /// rather than on the bare method id.
    #[test]
    fn an_auth_ext_body_is_walked_into_the_method_sub_chain_it_multiplexes() {
        let mut body = alloc::vec![0x02u8 | crate::ext_header::EXT_FLAG_Z];
        body.extend(ext_zbuf(0x01, false, b"\xAA\xBB"));
        let bytes = init_with_exts(&[init_auth_ext(&body)]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an auth Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        let auth = f
            .find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("the auth body must be walked into its method sub-chain");
        assert_eq!(
            ext_names_in_order(auth),
            alloc::vec![String::from("usrpwd"), String::from("pubkey")],
            "both methods this chain carries must be named",
        );
        assert!(
            !has_direct_child(auth, "value"),
            "a walked body must not also be shown as opaque bytes",
        );
    }

    /// One method id, three encodings, and the encoding is what says WHICH
    /// STAGE of the handshake this is.
    ///
    /// usrpwd contributes a UNIT at InitSyn, a Z64 nonce at InitAck and a ZBuf
    /// {user, hmac} at OpenSyn (zenoh `auth/usrpwd.rs` `mod ext`), all on id
    /// `0x2`. A reader handed only "usrpwd" cannot tell an offer from a
    /// challenge; the value is the half that says so, and it must survive.
    #[test]
    fn an_auth_sub_ext_carries_the_stage_its_encoding_names() {
        let mut body = alloc::vec![0x02u8 | crate::ext_header::EXT_ENC_Z64];
        body.extend(vle(0x0BAD_F00D));
        let bytes = init_with_exts(&[init_auth_ext(&body)]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an auth Init");
        let auth = f
            .find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("the auth body must be walked");
        let usrpwd = entry_named(auth, "usrpwd").expect("the usrpwd sub-ext must be named");
        assert_eq!(bits_of(usrpwd, "encoding"), 1, "a Z64 sub-ext");
        assert_eq!(
            uint(usrpwd, "value"),
            0x0BAD_F00D,
            "the InitAck nonce must reach the reader",
        );
    }

    /// An `Open` carrying an auth chain, built once for the two tests below.
    ///
    /// R2059 (item 401) — a helper because the two cases differ ONLY in the
    /// sub-ext body, which is the whole point: same carrier, same id, same
    /// encoding, and the body decides whether the walk happens.
    fn open_with_auth_sub(method_id: u8, body: &[u8]) -> alloc::vec::Vec<u8> {
        let mut bytes =
            alloc::vec![wz_codecs::wire_const::T_MID_OPEN | wz_codecs::wire_const::FLAG_T_Z];
        bytes.extend(vle(10_000));
        bytes.extend(vle(7));
        bytes.extend(vle(0));
        bytes.extend(ext_zbuf(0x03, false, &ext_zbuf(method_id, false, body)));
        bytes
    }

    /// The CARRIER control. `Open` declares the same auth ext at the same id
    /// with the same encoding (`open.rs:121`), so both carriers must walk it —
    /// a guard written against `Init` alone would leave half the handshake
    /// opaque, and the OpenSyn half is the one carrying the credential.
    ///
    /// # R2059 (open-debt item 401): what this test used to assert
    ///
    /// Its body was `vle(4) ++ "user"` — ONE ZBuf record. Upstream's OpenSyn
    /// usrpwd body is `{user, hmac}`, TWO records
    /// (`io/zenoh-transport/src/unicast/establishment/ext/auth/usrpwd.rs:230`,
    /// whose `WCodec` writes `user` then `hmac`), and
    /// [`walk_auth_usrpwd_body`] reads exactly two. So the walker DECLINED this
    /// fixture and the entry came back opaque — while the test stayed green,
    /// because the only thing it asserted was the method NAME.
    ///
    /// A test named "walked the same way" that could not tell walked from
    /// declined is the defect item 401 recorded, and it is the same shape
    /// R2059 found one round earlier in `a_hello_without_locators_decodes`:
    /// a fixture that BUILDS the interesting case and then asserts about
    /// something else. The body is now a real OpenSyn and the assertion is the
    /// Init sibling's, which is what "the same way" has to mean.
    #[test]
    fn an_open_carriers_auth_body_is_walked_the_same_way() {
        let body = concat(&[
            zbuf_record(b"alice"),
            zbuf_record(&[0x01, 0x02, 0x03, 0x04]),
        ]);
        let bytes = open_with_auth_sub(0x02, &body);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an auth Open");
        let auth = f
            .find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("an Open's auth body must be walked too");
        assert_eq!(
            ext_names_in_order(auth),
            alloc::vec![String::from("usrpwd")],
        );

        // The half the old assertion could not reach: the SAME fields the
        // `Init` carrier yields, from the same bytes.
        let walked = sub_ext_body(auth, "usrpwd");
        assert_eq!(raw(walked, "user"), b"alice".to_vec());
        assert_eq!(raw(walked, "hmac"), alloc::vec![0x01, 0x02, 0x03, 0x04]);
    }

    /// R2059 (open-debt item 401) — and the DECLINE case, said out loud.
    ///
    /// A usrpwd body of one record is not an OpenSyn: upstream's has two, so
    /// the walker refuses rather than reporting a `user` and inventing an
    /// absent `hmac`. That refusal is correct and it was INVISIBLE — the old
    /// carrier test carried exactly these bytes and nothing recorded what
    /// happened to them, so the next reader had every reason to read it as
    /// walked.
    ///
    /// Asserting the refusal is what keeps the sibling above honest: if the
    /// walker ever started accepting a short body, that test would keep passing
    /// on its own two-record fixture and this one would red.
    #[test]
    fn a_usrpwd_body_of_one_record_is_declined_rather_than_half_read() {
        let body = zbuf_record(b"user");
        let bytes = open_with_auth_sub(0x02, &body);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected an auth Open");
        let auth = f
            .find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("the chain is still walked; it is the BODY that declines");
        let usrpwd = entry_named(auth, "usrpwd").expect("the method is still named");

        assert!(
            has_direct_child(usrpwd, "value"),
            "a declined body is shown as the bytes it is: {usrpwd:?}"
        );
        assert!(
            !has_direct_child(usrpwd, "user") && !has_direct_child(usrpwd, "hmac"),
            "half a record set must not be reported as a credential: {usrpwd:?}"
        );
    }

    /// The DISCRIMINATOR for the carrier guard, and it is sharper than a
    /// different-length body: these attachment bytes ARE a well-formed ext
    /// chain.
    ///
    /// `0x3` is `Attachment` on a `Put` and `Auth` on an `Init`. A dispatch
    /// keyed on the eid alone would read USER bytes as an auth handshake and
    /// report methods nobody negotiated — and because the bytes parse, no
    /// remainder check would catch it.
    #[test]
    fn user_attachment_bytes_that_parse_as_a_chain_are_not_read_as_auth() {
        let att = alloc::vec![0x02u8 | crate::ext_header::EXT_FLAG_Z, 0x01];
        let bytes = msg_put(None, None, &[ext_zbuf(0x03, false, &att)], b"x");
        let mut c = SpanCursor::new(&bytes);
        let f = group(
            "MsgPut",
            0,
            bytes.len(),
            walk_msg_put(&mut c).expect("walk"),
        );
        assert_eq!(
            f.find("ext_name").map(|n| n.value.clone()),
            Some(FieldValue::Label(Cow::Borrowed("attachment"))),
        );
        assert_eq!(raw(&f, "value"), att);
        assert!(
            f.find("auth").is_none(),
            "an attachment that happens to parse as a chain is still user bytes",
        );
    }

    /// The DAMAGE PROBE: an auth body that is not a clean chain DECLINES —
    /// the entry keeps its raw `value` and the Init around it still parses.
    ///
    /// Two shapes, and the second is the one a parse alone misses: a chain
    /// whose last entry still asks for more, and a chain that terminates
    /// properly and leaves a byte over.
    #[test]
    fn an_auth_body_that_is_not_a_clean_chain_stays_an_opaque_value() {
        for (body, label) in [
            (
                alloc::vec![0x02u8 | crate::ext_header::EXT_FLAG_Z],
                "the Z bit promises an entry that is not there",
            ),
            (alloc::vec![0x02u8, 0xFF], "terminates, one byte left over"),
        ] {
            let bytes = init_with_exts(&[init_auth_ext(&body)]);
            let f = dissect_transport_message(&bytes, 0)
                .unwrap_or_else(|e| panic!("{label}: the envelope must still walk: {e:?}"));
            let ext = f.find("extensions").expect("the chain must be walked");
            assert_eq!(raw(ext, "value"), body, "{label}");
            assert!(
                ext.find("auth").is_none(),
                "{label}: a declined body must not be shown as a method chain",
            );
        }
    }

    /// The walker judged against THIS TREE'S OWN producer rather than against
    /// a hand-laid byte string — the rule every other body in
    /// [`walk_ext_zbuf_body`] is held to.
    ///
    /// `AuthSubExt::into_ext_entry` + `encode_ext_chain` + `encode_auth_ext` is
    /// the exact path `AuthDispatch::mux` takes, so a divergence between the
    /// two layouts reds here rather than on a capture.
    #[cfg(feature = "session-extauth")]
    #[test]
    fn the_auth_walker_agrees_with_this_trees_own_mux() {
        use crate::auth_dispatch::{id, AuthSubExt};
        let inner = alloc::vec![
            AuthSubExt::Unit
                .into_ext_entry(id::USRPWD)
                .expect("usrpwd unit"),
            AuthSubExt::Zbuf(alloc::vec![0xAA, 0xBB, 0xCC])
                .into_ext_entry(id::PUBKEY)
                .expect("pubkey zbuf"),
        ];
        let outer = crate::extauth::encode_auth_ext(&crate::ext_chain::encode_ext_chain(&inner))
            .expect("the auth ext");
        let bytes = init_with_exts(&[crate::ext_chain::encode_ext_chain(&[outer])]);
        let f = dissect_transport_message(&bytes, 0).expect("the walker rejected a muxed Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        let auth = f
            .find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("the producer's own body must walk");
        assert_eq!(
            ext_names_in_order(auth),
            alloc::vec![String::from("usrpwd"), String::from("pubkey")],
        );
        let pubkey = entry_named(auth, "pubkey").expect("the pubkey sub-ext");
        assert_eq!(raw(pubkey, "value"), alloc::vec![0xAA, 0xBB, 0xCC]);
    }

    // ── R311y897: the METHOD bodies one level inside that chain ──────────
    //
    // The four rows the "it is the METHOD's own format, not the protocol's"
    // reason covered. That sentence is true of what is INSIDE each record and
    // was filed against the FRAMING around them, which is the same level
    // confusion R311y894 and R311y896 each found one level up.

    /// One zenoh `ZBuf` record, built through the producer's own
    /// [`crate::vle::write_zbuf`] rather than by hand — so a test cannot
    /// disagree with the encoder about the framing it is asserting on.
    fn zbuf_record(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        crate::vle::write_zbuf(&mut out, bytes);
        out
    }

    /// The walked body group under a named sub-ext of a walked auth chain.
    fn sub_ext_body<'a>(auth: &'a Field, method: &str) -> &'a Field {
        let entry = entry_named(auth, method)
            .unwrap_or_else(|| panic!("the {method} sub-ext must be named"));
        assert!(
            !has_direct_child(entry, "value"),
            "{method}: a walked body must not also be shown as opaque bytes",
        );
        entry
            .find(method)
            .unwrap_or_else(|| panic!("{method}'s body must be walked"))
    }

    /// An `Init` whose auth chain carries ONE sub-ext.
    fn init_with_auth_sub(id: u8, body: &[u8]) -> Vec<u8> {
        init_with_exts(&[init_auth_ext(&ext_zbuf(id, false, body))])
    }

    /// The walked `auth` group of such an `Init`.
    fn auth_of(bytes: &[u8]) -> Field {
        let f = dissect_transport_message(bytes, 0).expect("the walker rejected an auth Init");
        assert_eq!(f.span.end, bytes.len(), "the walk must tile the datagram");
        f.find("extensions")
            .and_then(|e| e.find("auth"))
            .expect("the auth body must be walked")
            .clone()
    }

    /// The credential a capture is opened to read: WHICH user authenticated.
    ///
    /// Before this walker the chain layer named the method and the stage and
    /// then handed over the whole `{user, hmac}` as hex, so a capture of a
    /// rejected handshake could not tell a wrong password from a wrong user.
    #[test]
    fn a_usrpwd_open_syn_body_is_walked_into_the_user_and_the_hmac() {
        let body = concat(&[
            zbuf_record(b"alice"),
            zbuf_record(&[0x01, 0x02, 0x03, 0x04]),
        ]);
        let auth = auth_of(&init_with_auth_sub(0x02, &body));
        let walked = sub_ext_body(&auth, "usrpwd");
        assert_eq!(raw(walked, "user"), b"alice".to_vec());
        assert_eq!(raw(walked, "hmac"), alloc::vec![0x01, 0x02, 0x03, 0x04]);
    }

    // The same body produced by this tree's own usrpwd method, rather than laid
    // out by hand, is walked by `wz-auth`'s `tests/dissect_usrpwd.rs`: the
    // method is that crate's and this one never names it.

    /// The pubkey / multilink body's COUNT is which stage of the mutual
    /// challenge-response this is, and the three counts are three namings.
    ///
    /// `wz-auth`'s `pubkey` method writes `{n, e}` at InitSyn,
    /// `{n, e, challenge}` at InitAck and `{challenge}` at OpenSyn, all through
    /// the same [`crate::vle::write_zbuf`] this test builds with.
    #[test]
    fn a_pubkey_body_is_named_by_the_stage_its_record_count_says() {
        let n = alloc::vec![0xA1, 0xA2, 0xA3, 0xA4];
        let e = alloc::vec![0x01, 0x00, 0x01];
        let ct = alloc::vec![0xC0, 0xC1, 0xC2, 0xC3, 0xC4];
        // OpenSyn — one record.
        let auth = auth_of(&init_with_auth_sub(0x01, &zbuf_record(&ct)));
        let walked = sub_ext_body(&auth, "pubkey");
        assert_eq!(raw(walked, "challenge"), ct);
        assert!(
            walked.find("pubkey_n").is_none(),
            "a one-record body is the re-encrypted challenge, not a key",
        );
        // InitSyn — two records.
        let auth = auth_of(&init_with_auth_sub(
            0x01,
            &concat(&[zbuf_record(&n), zbuf_record(&e)]),
        ));
        let walked = sub_ext_body(&auth, "pubkey");
        assert_eq!(raw(walked, "pubkey_n"), n);
        assert_eq!(raw(walked, "pubkey_e"), e);
        assert!(
            walked.find("challenge").is_none(),
            "an InitSyn offers a key and carries no challenge yet",
        );
        // InitAck — three records, and the challenge is the LAST one.
        let auth = auth_of(&init_with_auth_sub(
            0x01,
            &concat(&[zbuf_record(&n), zbuf_record(&e), zbuf_record(&ct)]),
        ));
        let walked = sub_ext_body(&auth, "pubkey");
        assert_eq!(raw(walked, "pubkey_n"), n);
        assert_eq!(raw(walked, "pubkey_e"), e);
        assert_eq!(raw(walked, "challenge"), ct);
    }

    /// The `0x4` multilink ext carries the SAME bytes under a different id —
    /// zenoh `.transmute()`s the pubkey FSM's payload onto it with no
    /// re-framing — so the reading must be the same on both carriers.
    ///
    /// Two carriers rather than one because `Init` and `Open` spell the row
    /// differently (`multi_link` / `multi_link_syn`), and a guard written for
    /// one would leave the other half of the exchange as hex.
    #[test]
    fn a_multilink_body_reads_as_the_pubkey_bytes_it_transmutes() {
        let n = alloc::vec![0x11, 0x22, 0x33];
        let e = alloc::vec![0x01, 0x00, 0x01];
        let init = init_with_exts(&[ext_zbuf(
            0x04,
            false,
            &concat(&[zbuf_record(&n), zbuf_record(&e)]),
        )]);
        let f = dissect_transport_message(&init, 0).expect("the walker rejected a multilink Init");
        assert_eq!(f.span.end, init.len(), "the walk must tile the datagram");
        let walked = f
            .find("extensions")
            .and_then(|e| e.find("multi_link"))
            .expect("an Init's multilink body must be walked");
        assert_eq!(raw(walked, "pubkey_n"), n);
        assert_eq!(raw(walked, "pubkey_e"), e);

        let ct = alloc::vec![0xD0, 0xD1];
        let mut open =
            alloc::vec![wz_codecs::wire_const::T_MID_OPEN | wz_codecs::wire_const::FLAG_T_Z];
        open.extend(vle(10_000));
        open.extend(vle(7));
        open.extend(vle(0));
        open.extend(ext_zbuf(0x04, false, &zbuf_record(&ct)));
        let f = dissect_transport_message(&open, 0).expect("the walker rejected a multilink Open");
        let walked = f
            .find("extensions")
            .and_then(|e| e.find("multi_link_syn"))
            .expect("an Open's multilink body must be walked too");
        assert_eq!(raw(walked, "challenge"), ct);
    }

    /// The DISCRIMINATOR, and it is the NAME TABLE rather than the arm guard.
    ///
    /// The same eid `0x42` is the establishment `shm` on an `Init` and the
    /// usrpwd method on the auth chain, and both are ZBuf bodies that parse —
    /// so a reading keyed on the eid alone would report a segment id where a
    /// username is. What separates them is `crate::ext_name`'s per-carrier
    /// row set, which resolves the name BEFORE [`zbuf_body_walker`] is asked.
    ///
    /// Stated this way because it was MEASURED: dropping the `Auth` guard from
    /// the `usrpwd` arm reds nothing at all, so a doc calling this test the
    /// discriminator for that guard would have been claiming more than it
    /// checks. The guard is kept for the reason the arm says; this test is
    /// about the table.
    #[test]
    fn the_same_eid_reads_as_shm_on_an_init_and_as_usrpwd_on_the_auth_chain() {
        let body = concat(&[zbuf_record(b"alice"), zbuf_record(&[0xAB])]);
        let auth = auth_of(&init_with_auth_sub(0x02, &body));
        assert_eq!(
            raw(sub_ext_body(&auth, "usrpwd"), "user"),
            b"alice".to_vec()
        );

        let direct = init_with_exts(&[ext_zbuf(0x02, false, &body)]);
        let f = dissect_transport_message(&direct, 0).expect("the envelope must still walk");
        let ext = f.find("extensions").expect("the chain must be walked");
        assert!(
            ext.find("usrpwd").is_none(),
            "an Init's own 0x2 is the establishment shm, not a credential",
        );
    }

    /// The DAMAGE PROBE. Four shapes that must DECLINE — the entry keeps its
    /// raw `value` and the message around it still parses.
    ///
    /// The last two are the ones a length check alone misses: bodies that are
    /// a whole number of records, but not a number either layout has.
    #[test]
    fn a_method_body_that_is_not_its_layout_stays_an_opaque_value() {
        let rec = zbuf_record(&[0xAA, 0xBB]);
        for (id, method, body, label) in [
            (
                0x02u8,
                "usrpwd",
                rec.clone(),
                "usrpwd is TWO records and this is one",
            ),
            (
                0x02,
                "usrpwd",
                concat(&[rec.clone(), rec.clone(), alloc::vec![0x00]]),
                "two records and a byte left over",
            ),
            (
                0x01,
                "pubkey",
                concat(&[rec.clone(), rec.clone(), rec.clone(), rec.clone()]),
                "four records is no stage of the exchange",
            ),
            (
                0x01,
                "pubkey",
                alloc::vec![0x05, 0x01],
                "a record announcing more bytes than are there",
            ),
        ] {
            let bytes = init_with_auth_sub(id, &body);
            let f = dissect_transport_message(&bytes, 0)
                .unwrap_or_else(|e| panic!("{label}: the envelope must still walk: {e:?}"));
            let auth = f
                .find("extensions")
                .and_then(|e| e.find("auth"))
                .unwrap_or_else(|| panic!("{label}: the chain must still walk"));
            let entry = entry_named(auth, method).unwrap_or_else(|| panic!("{label}: the sub-ext"));
            assert_eq!(raw(entry, "value"), body, "{label}");
            assert!(
                entry.find(method).is_none(),
                "{label}: a declined body must not be shown as a layout",
            );
        }
    }

    /// The word `to_json` writes as this field's `kind`, read back off the
    /// WIRE rather than off the enum, because the wire is the surface a
    /// consumer branches on and the two are only the same thing while
    /// something checks that they are.
    fn kind_word_on_the_wire(value: FieldValue) -> String {
        use alloc::string::ToString as _;
        // The name is drawn from the vocabulary the dissect-name census
        // already accepts: that census scans `name:` literals across the whole
        // file, tests included, and is over-inclusive on purpose.
        let json = to_json(&Field {
            name: "m".into(),
            span: Span { start: 0, end: 1 },
            value,
        });
        let opener = "\"kind\":\"";
        let at = json.find(opener).expect("every field names its kind");
        let rest = &json[at + opener.len()..];
        let end = rest.find('"').expect("the kind word is quoted");
        rest[..end].to_string()
    }

    /// The text a scalar field's `value` is written as: everything between the
    /// `"value":` key and the closing brace of the field object.
    fn value_text_on_the_wire(value: FieldValue) -> String {
        use alloc::string::ToString as _;
        let json = to_json(&Field {
            name: "m".into(),
            span: Span { start: 0, end: 1 },
            value,
        });
        let opener = "\"value\":";
        let at = json.find(opener).expect("a scalar field carries a value");
        json[at + opener.len()..json.len() - 1].to_string()
    }

    /// A decoded integer is a bare number while every JSON reader holds it
    /// exactly (up to 2^53 - 1) and its digits in a string beyond that.
    ///
    /// A `uint` ranges over all of `u64` -- an NTP64 timestamp, a 64-bit id, a
    /// VLE scalar -- and a reader on doubles loses the low bits above 2^53 where
    /// one on `int64` falls to its default above 2^63; both are silent. The
    /// expectations are spelled out as the digits a reader sees, not read back
    /// from the constant the writer compares against, and the line is probed on
    /// BOTH sides so an off-by-one in either direction reddens.
    ///
    /// This one writer serves the field document, the analyzer and the C ABI's
    /// transport-message door, which is why the rule is pinned here.
    #[test]
    fn a_uint_past_the_exact_integer_line_is_written_as_a_string() {
        for (value, expected) in [
            (0u64, "0"),
            (9_007_199_254_740_991, "9007199254740991"),
            (9_007_199_254_740_992, "\"9007199254740992\""),
            (u64::MAX, "\"18446744073709551615\""),
        ] {
            assert_eq!(
                value_text_on_the_wire(FieldValue::Uint(value)),
                expected,
                "uint {value}"
            );
        }
        // `bits` is one carrier byte and can never reach the line; it takes the
        // same door so that the rule has no exception for a reader to learn.
        assert_eq!(value_text_on_the_wire(FieldValue::Bits(255)), "255");
        assert_eq!(
            value_text_on_the_wire(FieldValue::Bits(u64::MAX)),
            "\"18446744073709551615\"",
        );
        // The kind word is unchanged: a consumer branches on it.
        assert_eq!(kind_word_on_the_wire(FieldValue::Uint(u64::MAX)), "uint");
    }

    /// The kind vocabulary as MEASURED off the wire, in walk order -- written
    /// down only after an empty table made the test print what `to_json`
    /// actually writes, so this is a record and not a wish.
    const FIELD_VALUE_KINDS: [&str; 9] = [
        "bits", "flag", "uint", "bytes", "zid", "text", "opaque", "label", "nested",
    ];

    /// One representative per variant, in the order [`FieldValue::kind_words`]
    /// chains them, so the tests below can RENDER each arm.
    ///
    /// R2182 (open-debt item 555) — this used to carry its own `next_field_value`
    /// successor chain beside the emitter's eight literals. Both moved into the
    /// library as [`FieldValue::kind_word`] and `FieldValue::next_kind` when the
    /// field document gained a declared `kind` family: a vocabulary a consumer
    /// is handed cannot be walked only by a `mod tests`.
    ///
    /// ⚠ R2184 (open-debt item 556) — and the WALK moved too, for the same
    /// reason one round later. `wz-capture` needs to RENDER each arm to derive
    /// which keys arrive beside the word, and it cannot see this module, so it
    /// would have had to rebuild the chain. A second walk is a second answer
    /// about which variants exist — the defect R2183 measured on the words —
    /// so this is now a thin alias over [`FieldValue::kind_representatives`].
    fn field_value_representatives() -> Vec<FieldValue> {
        FieldValue::kind_representatives()
    }

    /// Each variant reaches the wire under a word of its own. The enum's own
    /// documentation makes this a promise -- `Label` says a consumer "is
    /// entitled to know which of the two it has" against `Bits` -- and until
    /// this test that promise was kept only by the arms happening to spell
    /// eight different words. Copying one arm onto another stayed green.
    ///
    /// ⚠ R2182 — `push_json` NOW CALLS [`FieldValue::kind_word`], so "off the
    /// wire" no longer means "from a second spelling". What it still means, and
    /// why this stays: the walk could name eight words none of which reached the
    /// document, and the distinctness below is a property of `kind_word`'s arms
    /// that no exhaustive match can hold. [`FIELD_VALUE_KINDS`] remains the
    /// written-down record, so a word RENAMED in the library fails here rather
    /// than only where a revision pin happens to be compiled in.
    #[test]
    fn every_field_value_kind_word_is_its_own() {
        use alloc::string::ToString as _;
        let walked: Vec<String> = field_value_representatives()
            .into_iter()
            .map(kind_word_on_the_wire)
            .collect();
        assert_eq!(
            walked,
            FIELD_VALUE_KINDS
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>(),
            "the walk read {walked:?} off the wire",
        );
        assert_eq!(
            walked,
            FieldValue::kind_words()
                .iter()
                .map(|k| k.to_string())
                .collect::<Vec<_>>(),
            "the vocabulary walk and the document disagree; `doc_revision` \
             declares the family from the walk, so a word it reports that never \
             reaches a document is one a consumer would wait for forever",
        );
        let distinct: alloc::collections::BTreeSet<&String> = walked.iter().collect();
        assert_eq!(
            distinct.len(),
            walked.len(),
            "two variants share a kind word, so a consumer cannot tell them apart: {walked:?}",
        );
    }

    /// R2182 (open-debt item 555, same seam) — THE WALK REACHES EVERY VARIANT,
    /// held against a population A DERIVE produced rather than one this file
    /// wrote down.
    ///
    /// # The hole this closes, measured before it was written
    ///
    /// `FieldValue::next_kind` is an exhaustive match, so a new variant cannot
    /// compile without being GIVEN a successor. Its doc read that as "a walk
    /// over the type", and `kind_words`' doc as "a variant added later joins
    /// this at `cargo build`". Both were wrong in the one direction that
    /// matters: the compiler forces a new variant to HAVE a successor and
    /// forces nothing to POINT AT it, so a variant reachable from nowhere is
    /// simply absent from the chain.
    ///
    /// MEASURED on 2026-08-29, before this test existed: a ninth variant
    /// carrying only the three arms the compiler demands — `kind_word`,
    /// `next_kind`, `push_json` — left 1644 `wz-session-core` tests and 653
    /// `wz-capture` tests green while the declared `fields.kind` family named
    /// eight words for a type that had nine. That is item 555's own failure
    /// reappearing one layer beneath the fix for it, which is why it is paid
    /// here rather than filed.
    ///
    /// # Where the population comes from, and why it must not be a list
    ///
    /// From `serde`'s derive. An externally tagged enum's `Deserialize` refuses
    /// an unknown variant with a message that NAMES every variant it would have
    /// accepted, and the derive macro writes that list off the enum itself: it
    /// cannot omit one, and it widens at `cargo build` — the property the walk's
    /// doc claimed and did not have. `Debug`, derived likewise, is what names
    /// the variant each walked representative IS.
    ///
    /// So neither side of the comparison below is written by a person. A gate
    /// whose expected side were a hand-written list would be a third copy of
    /// this vocabulary and the second one able to go stale in silence.
    ///
    /// # Failure directions, including the one that reads as success
    ///
    /// A variant the walk never reaches fails here. So does a message this
    /// cannot read: the derived set is checked for plausibility BEFORE it is
    /// compared, because a population this failed to parse would arrive empty
    /// and an empty expected set makes any walk correct — the "a population of
    /// zero reports green" trap, which is the one failure a gate must not have.
    #[cfg(feature = "dissect-serde")]
    #[test]
    fn the_kind_walk_reaches_every_variant_the_derive_knows() {
        use alloc::string::ToString as _;

        let raw = serde_json::from_str::<FieldValue>(r#"{"NotAVariantOfThisEnum":null}"#)
            .expect_err("an unknown variant must not deserialize")
            .to_string();
        // `unknown variant `X`, expected one of `Bits`, `Flag`, … at line 1 column N`
        let listed = raw
            .split("expected one of ")
            .nth(1)
            .unwrap_or_else(|| panic!("serde no longer names the variants it expected: {raw}"));
        let listed = listed.split(" at line ").next().unwrap_or(listed);
        let declared: alloc::collections::BTreeSet<String> = listed
            .split(',')
            .map(|s| s.trim().trim_matches('`').to_string())
            .filter(|s| !s.is_empty())
            .collect();
        assert!(
            declared.len() > 1,
            "the derive was read as naming {declared:?}. A population that small \
             is this test failing to parse serde's message, not an enum with one \
             variant, and comparing against it would pass by having nothing to \
             compare: {raw}"
        );

        let walked: alloc::collections::BTreeSet<String> = field_value_representatives()
            .iter()
            .map(|v| {
                let shown = alloc::format!("{v:?}");
                shown
                    .split(['(', ' ', '{'])
                    .next()
                    .unwrap_or(&shown)
                    .to_string()
            })
            .collect();
        assert_eq!(
            walked, declared,
            "the `kind` walk does not cover `FieldValue`. A variant the derive \
             knows and `next_kind` chains to nobody is a word `kind_words` never \
             reports, so `doc_revision` declares a family missing it and a \
             consumer switching on `fields[].kind` meets it with no arm — item \
             555 exactly. Give the new variant a PREDECESSOR in `next_kind`; \
             giving it a successor is what the compiler already made you do",
        );
    }

    /// R2182 (open-debt item 555) — WHICH KEY ACCOMPANIES EACH `kind` WORD,
    /// DERIVED FROM THE RENDERING AND PINNED.
    ///
    /// # The judgment this records, and the measurement behind it
    ///
    /// Item 555 asked for the `fields[].kind` vocabulary and this round declares
    /// it. While deriving the population from the artifact a second asymmetry
    /// was measured and it is NOT the same fact: `opaque` is the one word whose
    /// object carries no companion at all, `nested` carries `fields`, and the
    /// other six carry `value`. A consumer handed the eight words and no map
    /// writes an `opaque` arm and reads `value` out of an object that has none.
    ///
    /// # Why it is not declared to the consumer in this round
    ///
    /// Because it is not a property of `opaque`, and declaring it as one would
    /// be an exception rather than an axis. MEASURED on the same day: the field
    /// document's OTHER discriminant family, `payload_decode.state`, has the
    /// same shape — eight words across six distinct companion sets
    /// (`no_rules` / `no_payload` / `keyexpr_unresolved` carry nothing,
    /// `no_rule` carries `keyexpr`, `decoded` carries four more, and so on). So
    /// "which keys accompany which value" is a THIRD axis of the document
    /// contract, beside the key set and the vocabulary, with a population of at
    /// least two families in this document alone. It is filed as its own item
    /// with that measurement, and generalising `ValueFamily` for one cell of it
    /// would leave nine families carrying an empty default nothing checks —
    /// which is exactly the hole R2181 had just finished closing on `planes`.
    ///
    /// # What IS held here, so the judgment is not prose
    ///
    /// The map, derived by rendering every arm and reading the keys the object
    /// actually carries. An arm that gains, loses or renames a companion fails
    /// here — including the emitter starting to write `"value":null` for
    /// `opaque`, which would look like a tidy-up and is a contract change.
    #[test]
    fn the_field_object_carries_one_key_per_kind_word() {
        use alloc::string::ToString as _;
        /// The companion of each word, in walk order. `""` is "no companion at
        /// all", which is `opaque`'s answer and the reason this test exists.
        const COMPANIONS: [&str; 9] = [
            "value", "value", "value", "value", "value", "value", "", "value", "fields",
        ];

        let mut seen: Vec<(String, String)> = Vec::new();
        for value in field_value_representatives() {
            let word = value.kind_word().to_string();
            let json = to_json(&Field {
                name: "m".into(),
                span: Span { start: 0, end: 1 },
                value,
            });
            // The keys AFTER `kind`, which is what "companion" means: `name`,
            // `start` and `end` are the envelope every field object carries
            // whatever its value is.
            let after = json
                .split("\"kind\":")
                .nth(1)
                .expect("every field names its kind");
            let companions: Vec<&str> = keys_of(after);
            assert!(
                companions.len() <= 1,
                "{word} carries {companions:?}; a word with two companions is a \
                 shape this pin cannot express, and a consumer switching on \
                 `kind` would need to be told about both"
            );
            seen.push((word, companions.first().unwrap_or(&"").to_string()));
        }
        let expected: Vec<(String, String)> = FIELD_VALUE_KINDS
            .iter()
            .zip(COMPANIONS.iter())
            .map(|(k, c)| (k.to_string(), c.to_string()))
            .collect();
        assert_eq!(
            seen.len(),
            FIELD_VALUE_KINDS.len(),
            "the walk rendered {} arms for {} words",
            seen.len(),
            FIELD_VALUE_KINDS.len()
        );
        assert_eq!(
            seen, expected,
            "the key a `kind` word arrives with moved. That is a parse contract \
             a C consumer reads by hand, because no document declares it yet \
             (the open item this test's doc names); moving it silently is the \
             same class of break item 555 was filed for one axis over"
        );
    }

    /// The keys of the FIRST JSON object opening in `s`, at its top level.
    ///
    /// Deliberately tiny and deliberately here: `wz-capture` owns the general
    /// scanners this crate must not grow a second opinion about, and what is
    /// wanted is one object's own keys.
    fn keys_of(s: &str) -> Vec<&str> {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let (mut i, mut depth) = (0usize, 0i32);
        while i < b.len() {
            match b[i] {
                b'{' | b'[' => depth += 1,
                b'}' | b']' => {
                    depth -= 1;
                    if depth < 0 {
                        break;
                    }
                }
                b'"' if depth == 0 => {
                    let start = i + 1;
                    let mut j = start;
                    while j < b.len() && b[j] != b'"' {
                        j += if b[j] == b'\\' { 2 } else { 1 };
                    }
                    if j < b.len() && b.get(j + 1) == Some(&b':') {
                        out.push(&s[start..j]);
                    }
                    i = j;
                }
                _ => {}
            }
            i += 1;
        }
        out
    }

    /// R2057 (open-debt item 437) — UPSTREAM'S TYPE PARTITION PER EXT NAME,
    /// held against THIS TREE'S WALKER PARTITION.
    ///
    /// # The gap
    ///
    /// [`zbuf_body_walker`] and [`z64_body_walker`] dispatch by NAME, with the
    /// carrier used only as a guard. Upstream does not work that way: the same
    /// ext name can be a DIFFERENT RUST TYPE depending on which message carries
    /// it, and a walker that spans such a split reports fields the carrier's
    /// own type does not define. Open-debt item 412 was exactly that instance —
    /// `Frame/qos` read as `[priority, congestion, express]` when
    /// `transport::ext::QoSType` has only `priority()` — and it was found BY
    /// ACCIDENT, on the first round that fed the walker foreign bytes.
    ///
    /// The dispatch has been right ever since. What was missing, and what item
    /// 437 records as "nothing measures that today", is anything that would
    /// catch the NEXT one.
    ///
    /// # Why the shape is a pinned conclusion and not a gate over upstream
    ///
    /// The input is a machine-local Rust checkout that no clone and no CI
    /// runner has, so it cannot be read at test time — a gate whose input is
    /// absent must fail rather than skip, and this one would then be red
    /// everywhere. Items 407 and 411 set the precedent: read upstream ONCE,
    /// pin the CONCLUSION in the repository with its citations, and let the
    /// derived side move against it. So [`UPSTREAM_TYPE_GROUPS`] is a reading
    /// of zenoh at the pin below, and everything it is compared to is derived
    /// from this tree at run time.
    ///
    /// # What actually reds
    ///
    /// Both directions, and neither is the interesting one alone. A name that
    /// becomes walked by a second carrier with no row here reds — that is the
    /// case item 437 is about, a new split arriving unexamined. A row naming a
    /// name that is no longer multi-carrier reds too, because a pin that has
    /// stopped pointing at anything is how this table would rot quietly.
    /// And for each row the PARTITIONS must match: carriers upstream gives one
    /// type must share one walker, and carriers it splits must not.
    #[test]
    fn every_ext_name_more_than_one_carrier_walks_matches_upstreams_type_split() {
        use crate::ext_name::ExtCarrier as C;
        use alloc::collections::{BTreeMap, BTreeSet};

        /// Which walker a carrier gets for a name, as an identity that cannot
        /// collide across the two encodings.
        ///
        /// The LABEL cannot serve here: both `qos` arms of [`z64_body_walker`]
        /// return `"qos"`, which is the whole point of the split. The address
        /// is what says two carriers are read by the same code.
        type WalkerId = (u8, usize);
        type WalkedBy = Vec<(C, WalkerId)>;
        fn walker_of(carrier: C, name: &str) -> Option<WalkerId> {
            if let Some((_, f)) = zbuf_body_walker(carrier, name) {
                return Some((crate::ext_header::EXT_ENC_ZBUF, f as usize));
            }
            z64_body_walker(carrier, name)
                .map(|(_, f)| (crate::ext_header::EXT_ENC_Z64, f as usize))
        }

        // ── DERIVED: name -> the carriers that walk it, with which walker ────
        let mut by_name: BTreeMap<&str, WalkedBy> = BTreeMap::new();
        for carrier in crate::ext_name::ALL_CARRIERS {
            for (_, _, _, name) in crate::ext_name::rows(*carrier) {
                if let Some(id) = walker_of(*carrier, name) {
                    let seen = by_name.entry(name).or_default();
                    if !seen.iter().any(|(c, _)| c == carrier) {
                        seen.push((*carrier, id));
                    }
                }
            }
        }
        let multi: BTreeSet<&str> = by_name
            .iter()
            .filter(|(_, v)| v.len() > 1)
            .map(|(k, _)| *k)
            .collect();

        // ── ANTI-VACUITY ────────────────────────────────────────────────────
        // Everything below is an assertion about a population, and the two
        // ways this could be green over nothing are an empty population and a
        // population with no split in it. `qos` is named because it is the
        // known three-way case; without it the "carriers upstream splits must
        // not share a walker" half would be a claim about zero carriers.
        assert!(
            multi.contains("qos"),
            "the one name known to be split upstream is not even multi-carrier \
             here, so this gate is asserting nothing: {multi:?}"
        );
        assert!(
            UPSTREAM_TYPE_GROUPS.iter().any(|row| row.groups.len() > 1),
            "no pinned row splits, so every partition check below compares a \
             single group with itself"
        );

        // ── THE PIN, BOTH DIRECTIONS ────────────────────────────────────────
        let pinned: BTreeSet<&str> = UPSTREAM_TYPE_GROUPS.iter().map(|r| r.ext).collect();
        assert_eq!(
            multi, pinned,
            "the set of ext names walked by more than one carrier has moved. A \
             name on the left and not the right is a split nobody has asked \
             upstream about -- item 437's whole subject. A name on the right \
             and not the left is a pin that has stopped pointing at anything"
        );

        // ── THE PARTITIONS ──────────────────────────────────────────────────
        for row in UPSTREAM_TYPE_GROUPS {
            let walked = by_name.get(row.ext).expect("multi == pinned, above");

            let mut upstream_of: BTreeMap<C, usize> = BTreeMap::new();
            for (index, group) in row.groups.iter().enumerate() {
                for carrier in *group {
                    assert!(
                        upstream_of.insert(*carrier, index).is_none(),
                        "{} names {carrier:?} in two upstream groups",
                        row.ext
                    );
                }
            }
            let derived: BTreeSet<C> = walked.iter().map(|(c, _)| *c).collect();
            let claimed: BTreeSet<C> = upstream_of.keys().copied().collect();
            assert_eq!(
                derived, claimed,
                "{} is walked by a different set of carriers than {} was read \
                 for ({})",
                row.ext, row.ext, row.cite
            );

            for (a, id_a) in walked {
                for (b, id_b) in walked {
                    let same_upstream = upstream_of[a] == upstream_of[b];
                    let same_walker = id_a == id_b;
                    assert_eq!(
                        same_walker,
                        same_upstream,
                        "{}: {a:?} and {b:?} {} upstream ({}), and this tree {} \
                         walker. A walker spanning an upstream split reports \
                         fields the narrower type does not define, which is \
                         what item 412 was",
                        row.ext,
                        if same_upstream {
                            "share a type"
                        } else {
                            "have different types"
                        },
                        row.cite,
                        if same_walker {
                            "gives them ONE"
                        } else {
                            "gives them a DIFFERENT"
                        },
                    );
                }
            }
        }
    }

    /// One ext name's upstream type map, read from the zenoh checkout at the
    /// pin in [`UPSTREAM_TYPE_GROUPS`]'s own doc.
    struct UpstreamTypeGroups {
        /// The ext name, as `ext_name`'s table spells it.
        ///
        /// Spelled `ext` and not `name`, which is not style: Layer C0's
        /// dissect-name census harvests every `name: "..."` literal in this
        /// crate -- doc comments and tests included, deliberately, because a
        /// test writing one is how it once reported a walker that did not
        /// exist. A row here is a claim about upstream, not a field a walker
        /// emits, so it must not enter that vocabulary.
        ext: &'static str,
        /// The carriers, partitioned by the Rust type upstream gives the ext at
        /// that position. One group means one type everywhere.
        groups: &'static [&'static [crate::ext_name::ExtCarrier]],
        /// Where it was read, so the next reader re-checks rather than trusts.
        cite: &'static str,
    }

    /// R2057 (item 437) — every ext name this tree walks from more than one
    /// carrier, with the type upstream gives it at each.
    ///
    /// READ DIRECTLY from `zenoh` at `49c8a53`, not remembered. The paths below
    /// are relative to that checkout's `commons/zenoh-protocol/src/`.
    ///
    /// The interesting row is the first one, and it is the reason the rest are
    /// here: `qos` is THREE types, not one and not two. The Join case had been
    /// known since before item 412 (a different ENCODING, ZBuf against Z64),
    /// and item 412 found the second split a layer under it — same encoding,
    /// different type, different field count. A table with only the rows that
    /// split would not have said that the other six do NOT, which is the half
    /// that makes a new arrival visible.
    const UPSTREAM_TYPE_GROUPS: &[UpstreamTypeGroups] = &[
        UpstreamTypeGroups {
            ext: "qos",
            groups: &[
                &[
                    crate::ext_name::ExtCarrier::Push,
                    crate::ext_name::ExtCarrier::Request,
                    crate::ext_name::ExtCarrier::Response,
                    crate::ext_name::ExtCarrier::ResponseFinal,
                    crate::ext_name::ExtCarrier::Declare,
                    crate::ext_name::ExtCarrier::Interest,
                    crate::ext_name::ExtCarrier::NetworkOam,
                ],
                &[
                    crate::ext_name::ExtCarrier::Frame,
                    crate::ext_name::ExtCarrier::Fragment,
                    crate::ext_name::ExtCarrier::TransportOam,
                ],
                &[crate::ext_name::ExtCarrier::Join],
            ],
            cite: "network::ext::QoSType<ID> (network/mod.rs:398) for the seven \
                   network carriers; transport::ext::QoSType<ID> \
                   (transport/mod.rs:270) for frame.rs:83, fragment.rs:90 and \
                   transport/oam.rs:61; Box<[PrioritySn; Priority::NUM]> for \
                   join.rs:127. ResponseFinal shares Response's `ext` module -- \
                   response.rs has exactly one",
        },
        UpstreamTypeGroups {
            ext: "timestamp",
            groups: &[&[
                crate::ext_name::ExtCarrier::Push,
                crate::ext_name::ExtCarrier::Request,
                crate::ext_name::ExtCarrier::Response,
                crate::ext_name::ExtCarrier::ResponseFinal,
                crate::ext_name::ExtCarrier::Declare,
                crate::ext_name::ExtCarrier::Interest,
                crate::ext_name::ExtCarrier::NetworkOam,
            ]],
            cite: "network::ext::TimestampType<ID> at push.rs:62, \
                   request.rs:81, response.rs:67, declare.rs:71, \
                   interest.rs:191 and network/oam.rs:71 -- one alias, six \
                   sites",
        },
        UpstreamTypeGroups {
            ext: "node_id",
            groups: &[&[
                crate::ext_name::ExtCarrier::Push,
                crate::ext_name::ExtCarrier::Request,
                crate::ext_name::ExtCarrier::Declare,
                crate::ext_name::ExtCarrier::Interest,
            ]],
            cite: "network::ext::NodeIdType<ID> at push.rs:65, request.rs:84, \
                   declare.rs:74 and interest.rs:194",
        },
        UpstreamTypeGroups {
            ext: "patch",
            groups: &[&[
                crate::ext_name::ExtCarrier::Init,
                crate::ext_name::ExtCarrier::Join,
            ]],
            cite: "transport::ext::PatchType<ID> at init.rs:175 and join.rs:138",
        },
        UpstreamTypeGroups {
            ext: "source_info",
            groups: &[&[
                crate::ext_name::ExtCarrier::Put,
                crate::ext_name::ExtCarrier::Del,
                crate::ext_name::ExtCarrier::Query,
                crate::ext_name::ExtCarrier::Err,
            ]],
            cite: "zenoh::ext::SourceInfoType<ID> at put.rs:68, del.rs:57, \
                   query.rs:98 and err.rs:63",
        },
        // `responder_id` is walked by `Response` alone: `ResponseFinal`'s struct
        // carries `ext_qos` and `ext_tstamp` only
        // (`commons/zenoh-protocol/src/network/response.rs` @ `pub ext_tstamp: Option<ext::TimestampType>,`),
        // so it is no longer a name more than one carrier walks.
        UpstreamTypeGroups {
            ext: "auth",
            groups: &[&[
                crate::ext_name::ExtCarrier::Init,
                crate::ext_name::ExtCarrier::Open,
            ]],
            cite: "init.rs:156 and open.rs:121 each declare their OWN \
                   `pub type Auth = zextzbuf!(0x3, false)`. Two declarations \
                   rather than one shared alias, and identical -- so ONE walker \
                   is right, but the reason is that the expansions agree and \
                   not that a single type is named",
        },
    ];
}
