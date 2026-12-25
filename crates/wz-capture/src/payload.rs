// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! R311y617 (§1.1f) — the PAYLOAD sub-decoder: the last of the five analysis
//! planes, and the first that reads ABOVE zenoh.
//!
//! Every layer under this one stops at the keyexpr. The payload was a byte
//! count and nothing else — [`crate::agg`] sums it, [`crate::report`] prints
//! the sum, and no reader could ask what is IN it. A capture of a fleet
//! publishing JSON was, to this tool, a capture of some bytes.
//!
//! ## The rule this module exists to enforce
//!
//! **The encoding is the SENDER'S CLAIM, and a claim is checked before it is
//! believed.**
//!
//! A zenoh `Put` carries an encoding id: the publisher's statement about what
//! it put on the wire. Nothing validates it — not the router, not the peer, not
//! the protocol. A sub-decoder that renders bytes as JSON because the header
//! said `application/json` produces a CONFIDENT MISREAD on exactly the traffic
//! worth looking at, and this crate's whole reason to exist is that a confident
//! misread is worse than no answer (R311y607).
//!
//! So every rendering here is earned. [`crate::payload::Verdict::Text`] means the bytes ARE
//! valid UTF-8; [`crate::payload::Verdict::Json`] means they parsed; and a payload that does
//! not match its own declaration is [`crate::payload::Verdict::NotAsDeclared`], carrying the
//! byte offset where the claim broke. That verdict is not a failure of this
//! module — it is a FINDING, and the most interesting one it can produce,
//! because a publisher whose payload disagrees with its own encoding is a bug
//! the differential oracle exists to catch.
//!
//! ## Where the encoding names come from
//!
//! [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`] — the wire table, hoisted
//! down to `wz-codecs` in this round precisely so this module can reach it
//! without a second transcription. The table index IS the wire id, and the
//! `zenoh-pico` oracle pins it entry for entry against the real library, so a
//! name printed here is the name the publisher's own stack would print.
//!
//! An id the table does not have is [`crate::payload::Encoding::Unknown`]. Not "probably
//! bytes": unknown, counted, and rendered opaque.
//!
//! ## No allocation to decide, no dependency to parse
//!
//! The JSON check is a hand-written scanner over the byte slice — this crate
//! has zero third-party dependencies by charter, and a validator is a hundred
//! lines. It answers WELL-FORMED or the offset where it stopped; it does not
//! build a tree, because nothing here needs one and a tree would be the first
//! allocation in a hot path over every payload in a capture.

// Both are the CENSUS half's, and the census needs a record to judge -- so
// they are gated exactly as it is. The decision half above (naming an encoding,
// validating bytes) allocates nothing and composes in a build with no network
// codecs at all, which is the arm Layer C1bt pins it in.
#[cfg(feature = "network-codecs")]
use alloc::string::String;
#[cfg(feature = "network-codecs")]
use alloc::vec::Vec;

use wz_codecs::encoding_ids::ENCODING_ID_TO_STR;

use crate::value_limit::{ValueLimit, ValueSize};

/// R311y914 — the CBOR walk's two public types, named from HERE.
///
/// `crate::payload_cbor` is private for the same reason `crate::payload_builtin`
/// is: this module is the one a caller reads. But [`Verdict::Cbor`] carries a
/// [`CborSummary`], so a consumer matching on it needs a path to write — and a
/// type reachable only through a variant is a type they cannot name in a
/// signature. The same shape [`formats`] uses for the built-in decoders.
///
/// Both module names are CODE SPANS and not links, which is this crate's own
/// rule for a private item named from a public doc: rustdoc counts such a link
/// as broken, and Layer C1bz counts it against a budget of zero. This paragraph
/// was written with the link form and the pre-push hook refused the push.
pub use crate::payload_cbor::{CborKind, CborSummary};

/// What a payload's declared encoding says about its BYTES.
///
/// Derived from the table name rather than from a second list of ids, so a
/// table entry added upstream lands in the right shape without an edit here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The bytes should be valid UTF-8 (`text/*`, `zenoh/string`, and the
    /// text-shaped `application/*` entries).
    Utf8Text,
    /// The bytes should be one well-formed JSON value.
    Json,
    /// R311y914 (item 433) — the bytes should be one well-formed CBOR data
    /// item.
    ///
    /// Its own shape rather than [`Shape::Binary`], and that distinction is the
    /// whole of item 433's symptom: `Binary` makes [`inspect`] answer
    /// [`Verdict::Opaque`], `Opaque` is consistent with every claim, and so
    /// `crate::payload_decode::judge_claim` could never refute an
    /// `application/cbor` label. An unrefuted label VETOES the operator's rule,
    /// so a cbor topic was one no rule could be applied to at all — a state
    /// strictly worse than having no decoder.
    Cbor,
    /// The bytes are not text and nothing is claimed about their structure.
    Binary,
    /// The declared id is not in the table, so nothing is claimed at all.
    Unclaimed,
}

/// A declared encoding, named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding<'a> {
    /// A table entry, plus the optional schema suffix the wire word carries.
    Known {
        /// The wire id — the table index.
        id: u16,
        /// The table name, e.g. `application/json`.
        name: &'static str,
        /// The schema after the `;`, when the packed word said one is present:
        /// its bytes, which need not be UTF-8 (upstream holds a schema as bytes,
        /// `commons/zenoh-protocol/src/core/encoding.rs` @ `pub schema: Option<ZSlice>,`).
        schema: Option<&'a [u8]>,
    },
    /// An id no table entry answers to.
    ///
    /// Reported rather than folded into the default: a publisher using an id
    /// this build does not know is a fact about the capture, and calling it
    /// `zenoh/bytes` would erase it.
    Unknown {
        /// The wire id, as read.
        id: u16,
    },
    /// The record carried no encoding field at all, which on the wire means
    /// the default (`zenoh/bytes`, id 0).
    Absent,
}

impl<'a> Encoding<'a> {
    /// Read the WIRE WORD — `(id << 1) | has_schema`, the packing
    /// `wz_capi_core::encoding_ids` documents — plus the schema it points at.
    pub fn from_packed(packed_id: u32, schema: Option<&'a [u8]>) -> Self {
        let id = (packed_id >> 1) as u16;
        match ENCODING_ID_TO_STR.get(id as usize) {
            Some(name) => Encoding::Known {
                id,
                name,
                // The schema is taken from the STORED field rather than
                // synthesised from the flag: the low bit says one should be
                // there, and a record whose flag and field disagree must not
                // be made to look consistent here.
                schema,
            },
            None => Encoding::Unknown { id },
        }
    }

    /// The table name, or `None` for an unknown id.
    pub fn name(&self) -> Option<&'static str> {
        match self {
            Encoding::Known { name, .. } => Some(name),
            Encoding::Absent => ENCODING_ID_TO_STR.first().copied(),
            Encoding::Unknown { .. } => None,
        }
    }

    /// What this declaration claims about the bytes.
    pub fn shape(&self) -> Shape {
        let Some(name) = self.name() else {
            return Shape::Unclaimed;
        };
        shape_of(name)
    }
}

/// The name-to-shape rule, in one place.
///
/// Conservative on purpose. `application/json5` and `application/json-seq` are
/// NOT [`Shape::Json`]: json5 admits comments and trailing commas that a strict
/// scanner rejects, and a json-seq body is several values with a separator
/// between them. Judging either with a strict validator would manufacture a
/// [`crate::payload::Verdict::NotAsDeclared`] against a publisher that did nothing wrong — a
/// false finding, which is worse here than a missing one because this plane
/// exists to produce findings.
pub(crate) fn shape_of(name: &str) -> Shape {
    match name {
        "application/json" | "text/json" => Shape::Json,
        // R311y914 — the ONE table name whose bytes are CBOR. There is no
        // `application/cbor-seq` in the table, and if one arrives upstream it
        // must NOT be folded in here for the reason `application/json-seq` is
        // not folded into `Shape::Json`: a sequence is several data items, and a
        // scanner that requires exactly one would manufacture a
        // `NotAsDeclared` finding against a publisher that did nothing wrong.
        "application/cbor" => Shape::Cbor,
        "zenoh/string" => Shape::Utf8Text,
        // Everything the table spells `text/*` is text by definition, and these
        // `application/*` entries are text formats whose bytes a reader can
        // legitimately be shown as characters.
        "application/yaml"
        | "application/xml"
        | "application/x-www-form-urlencoded"
        | "application/sql"
        | "application/json-patch+json"
        | "application/json-seq"
        | "application/jsonpath"
        | "application/jwt"
        | "application/yang"
        | "application/soap+xml"
        | "application/openmetrics-text" => Shape::Utf8Text,
        other if other.starts_with("text/") => Shape::Utf8Text,
        _ => Shape::Binary,
    }
}

/// Why a payload does not match what it declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mismatch {
    /// Declared as text, and the bytes are not valid UTF-8.
    NotUtf8 {
        /// Byte offset of the first invalid sequence.
        at: usize,
    },
    /// Declared as JSON, and the scan stopped.
    NotJson {
        /// Byte offset where the scan stopped.
        at: usize,
        /// What was wrong there, in one phrase.
        reason: &'static str,
    },
    /// R311y914 — declared as CBOR, and the walk stopped.
    NotCbor {
        /// Byte offset where the walk stopped.
        at: usize,
        /// What was wrong there, in one phrase.
        reason: &'static str,
    },
}

/// What one JSON payload turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JsonSummary {
    /// The kind of the top-level value.
    pub top_level: JsonKind,
    /// Deepest nesting reached.
    pub depth: usize,
}

/// The six JSON value kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JsonKind {
    Object,
    Array,
    String,
    Number,
    Bool,
    Null,
}

/// What this module concluded about one payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict<'a> {
    /// Nothing to look at.
    Empty,
    /// Valid UTF-8, and here it is.
    Text(&'a str),
    /// One well-formed JSON value.
    Json(JsonSummary),
    /// R311y914 — one well-formed CBOR data item.
    Cbor(CborSummary),
    /// Declared binary (or unknown): the bytes are shown as bytes and nothing
    /// is claimed about them.
    Opaque {
        /// How many bytes.
        bytes: usize,
    },
    /// R311y622 (§1.1o) — the payload slot holds an SHM DESCRIPTOR and the
    /// data it stands for never traversed the network
    /// (`body_ext_id::SHM`, `zextunit!(0x2, true)`).
    ///
    /// A NAMED ABSENCE, and the reason it must exist rather than the bytes
    /// being judged: a descriptor is a handle into a segment on the sender's
    /// host, so inspecting it against a declared `application/json` produces a
    /// CONTRADICTION against a publisher that did nothing wrong. Reading an
    /// observer's own reach limit as a sender's defect is the worst answer
    /// available here -- worse than silence, because it is confident.
    NotOnTheWire {
        /// The name the sender declared for data this capture does not hold.
        declared: &'static str,
        /// Bytes of DESCRIPTOR in the payload slot -- not bytes of data.
        descriptor_bytes: usize,
    },
    /// The payload was let go of before this plane read it, to stay inside the
    /// capture's byte ceiling. Like [`Self::NotOnTheWire`] a named absence:
    /// nothing agreed with the declaration and nothing contradicted it.
    Retired {
        /// The name the sender declared.
        declared: &'static str,
        /// How many bytes it was.
        bytes: usize,
    },
    /// The payload does not match its own declaration.
    ///
    /// The FINDING this plane exists to produce.
    NotAsDeclared {
        /// The name the sender declared.
        declared: &'static str,
        /// Where the claim broke.
        reason: Mismatch,
    },
}

impl Verdict<'_> {
    /// `true` when the bytes matched what the record said they were.
    ///
    /// An [`Verdict::Opaque`] payload counts as consistent: nothing was claimed
    /// beyond "bytes", so nothing can contradict it.
    ///
    /// R311y622 — [`Verdict::NotOnTheWire`] does NOT, nor does
    /// [`Verdict::Retired`]. A descriptor agreed with
    /// nothing, and answering `true` here would let a caller checking "did
    /// everything verify" get a yes for traffic it never saw.
    pub fn is_consistent(&self) -> bool {
        matches!(
            self,
            Verdict::Empty
                | Verdict::Text(_)
                | Verdict::Json(_)
                | Verdict::Cbor(_)
                | Verdict::Opaque { .. }
        )
    }
}

/// Judge one payload against one declaration.
///
/// The entry point. Never renders a payload as its declared type without
/// checking it first, and never falls back to a looser rendering when the check
/// fails — a fallback would turn a finding into a shrug.
pub fn inspect<'a>(encoding: Encoding<'_>, bytes: &'a [u8]) -> Verdict<'a> {
    if bytes.is_empty() {
        return Verdict::Empty;
    }
    match encoding.shape() {
        Shape::Utf8Text => match core::str::from_utf8(bytes) {
            Ok(text) => Verdict::Text(text),
            Err(e) => Verdict::NotAsDeclared {
                declared: encoding.name().unwrap_or("text"),
                reason: Mismatch::NotUtf8 {
                    at: e.valid_up_to(),
                },
            },
        },
        Shape::Json => match scan_json(bytes) {
            Ok(summary) => Verdict::Json(summary),
            Err((at, reason)) => Verdict::NotAsDeclared {
                declared: encoding.name().unwrap_or("application/json"),
                reason: Mismatch::NotJson { at, reason },
            },
        },
        Shape::Cbor => match crate::payload_cbor::scan_cbor(bytes) {
            Ok(summary) => Verdict::Cbor(summary),
            Err((at, reason)) => Verdict::NotAsDeclared {
                declared: encoding.name().unwrap_or("application/cbor"),
                reason: Mismatch::NotCbor { at, reason },
            },
        },
        Shape::Binary | Shape::Unclaimed => Verdict::Opaque { bytes: bytes.len() },
    }
}

// ── the JSON scanner ────────────────────────────────────────────────────────
//
// Hand-written because this crate carries no third-party dependencies, and a
// validator is the small half of a parser: it answers well-formed-or-where, and
// builds nothing. RFC 8259 grammar, with the two rules a naive scanner gets
// wrong -- a leading zero is not a number prefix (`01` is two tokens, so the
// document has trailing input), and a control character below 0x20 is illegal
// INSIDE a string even though it is legal whitespace outside one.

struct Scanner<'a> {
    b: &'a [u8],
    /// R311y910 (open-debt item 432) — the SAME bytes as [`Self::b`], as text.
    ///
    /// [`scan`] validates UTF-8 before the walk starts, because RFC 8259 §8.1
    /// requires a JSON text to be encoded in it, so this field exists exactly
    /// when the walk does. Two consequences, and the second is why it is a
    /// field rather than a local:
    ///
    /// * the check is in ONE place, at the top, instead of at each of the
    ///   several points that used to ask `from_utf8` about a range and have to
    ///   decide what a failure meant;
    /// * every range this walk names is bounded by STRUCTURAL bytes — a quote,
    ///   a brace, a bracket, a digit, a literal's first letter — all of which
    ///   are ASCII, so slicing this `str` by those offsets can never split a
    ///   character. That is what lets the emitting half hand out `&str`
    ///   directly and carry the guarantee in the type instead of in a branch
    ///   whose failure arm nothing could reach.
    t: &'a str,
    i: usize,
    depth: usize,
    max_depth: usize,
    /// R311y909 — the rows this walk is BUILDING, or `None` when it is only
    /// validating.
    ///
    /// One grammar with two outputs rather than two grammars: [`scan_json`]
    /// answers well-formed-or-where for [`inspect`], and [`walk_json`] answers
    /// the same question and hands back the fields. A second reader would be a
    /// second opinion about what JSON is, and this crate has measured what a
    /// second notion of a boundary costs (`crate::agg`'s framing, three times).
    emit: Option<Emit>,
}

/// R311y909 — the emitting half of [`Scanner`]: the rows so far, the path of
/// the value being walked, and the member count of the container just closed.
///
/// # Why `String` and `Vec` are spelled in full here
///
/// The two `use alloc::…` lines at the top of this file are gated on
/// `network-codecs`, and the comment above them is the reason: the DECISION
/// half of this module allocates nothing and has to compose in a build with no
/// network codecs at all. This half does allocate — but it is reached from
/// [`formats`], which is ungated, so it cannot be gated either. Naming the
/// types in full keeps that narrow gate exactly as narrow as its comment
/// claims, instead of widening it and leaving the claim false. Layer C1cf is
/// what measures the difference, and it caught this in the shape it names:
/// a cfg-gated import behind an ungated signature.
struct Emit {
    fields: alloc::vec::Vec<formats::PayloadField>,
    /// The path of the value currently being walked — `$`, `$.sensor.temp`,
    /// `$.readings.0`.
    path: alloc::string::String,
    /// How many members or elements the container that just returned held.
    /// Read by [`Scanner::fill`] the moment that container's row is written,
    /// which is the only point at which it is about that container.
    members: usize,
    /// How much of a string's row is written.
    limit: ValueLimit,
}

/// How many bytes the character `content` holds at `at` is spelled in, and how
/// many it has in UTF-8. `content` is what a JSON string holds between its
/// quotes, which the scanner has already found well-formed; an escaped
/// surrogate pair is one character, and an escaped half with no other half
/// counts as the three bytes of its code point.
fn json_character(content: &str, at: usize) -> (usize, usize) {
    let bytes = content.as_bytes();
    let unit = |at: usize| {
        content
            .get(at..at + 6)
            .and_then(|escape| escape.strip_prefix("\\u"))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok())
    };
    match (bytes[at], unit(at)) {
        (b'\\', Some(0xd800..=0xdbff)) => match unit(at + 6) {
            Some(0xdc00..=0xdfff) => (12, 4),
            _ => (6, 3),
        },
        (b'\\', Some(code)) => (6, char::from_u32(code).map_or(3, char::len_utf8)),
        (b'\\', None) => (2, 1),
        (lead, _) => {
            let width = match lead {
                0x00..=0x7f => 1,
                0xc0..=0xdf => 2,
                0xe0..=0xef => 3,
                _ => 4,
            };
            (width, width)
        }
    }
}

/// The source text of the JSON string `raw`, quotes included, cut to the
/// characters `limit` keeps, and the string's size: its length is the UTF-8
/// length of the text it spells, not of its spelling. Cut between two
/// characters as the source spells them, so an escape is never cut in two.
fn json_string_within(
    raw: &str,
    limit: ValueLimit,
) -> (alloc::borrow::Cow<'_, str>, Option<ValueSize>) {
    let (Some(max), Some(content)) = (
        limit.max(),
        raw.strip_prefix('"').and_then(|raw| raw.strip_suffix('"')),
    ) else {
        return (raw.into(), None);
    };
    let (mut at, mut whole) = (0usize, 0usize);
    let mut kept: Option<(usize, usize)> = None;
    while at < content.len() {
        let (spelled, bytes) = json_character(content, at);
        if kept.is_none() && whole + bytes > max {
            kept = Some((at, whole));
        }
        at += spelled;
        whole += bytes;
    }
    match kept {
        None => (raw.into(), limit.size(whole, whole)),
        Some((end, bytes)) => (
            alloc::format!("\"{}\"", &content[..end]).into(),
            limit.size(whole, bytes),
        ),
    }
}

/// R311y909 — the root of a JSON field path.
///
/// JSONPath's own root symbol, so a reader who has seen one anywhere else
/// already knows what it means, and — the reason it is a symbol at all — so
/// that every row is ROOTED. An unrooted scheme makes the document's own row
/// pathless and collides a top-level member named `$` with it; rooted, the
/// document is `$`, that member is `$.$`, and the two are told apart.
pub(crate) const JSON_ROOT_PATH: &str = "$";

/// The separator between path segments. Shared with the protobuf decoder's
/// `2.1` form on purpose: `--payload-name` keys on one path syntax, and a
/// second one would be a second thing for a reader to hold.
const JSON_PATH_SEP: char = '.';

/// R311y910 (open-debt item 431) — what a `.` inside a member KEY is written
/// with, so nesting and a dotted key are told apart.
///
/// It escapes itself as well, or `{"a\\.b": 1}` and `{"a.b": 1}` would collide
/// one level down from the collision this closes — the ordinary way an escape
/// scheme is got wrong.
const JSON_PATH_ESCAPE: char = '\\';

/// R311y910 (open-debt item 432) — what a body that is not UTF-8 is told.
///
/// RFC 8259 §8.1: "JSON text exchanged between systems that are not part of a
/// closed ecosystem MUST be encoded using UTF-8." A capture is the definition
/// of not-a-closed-ecosystem, so this is a requirement of the format and not a
/// strictness this reader chose.
const JSON_NOT_UTF8: &str = "not UTF-8, which RFC 8259 requires of a JSON text";

/// Guard against a document whose nesting would recurse this scanner off the
/// stack. 128 is deeper than any zenoh payload observed and shallow enough to
/// be safe on the MCU profile this crate also builds for; a document deeper
/// than that is REPORTED, not silently accepted.
pub(crate) const MAX_JSON_DEPTH: usize = 128;

/// R311y909 — the word a row leads with, one per [`JsonKind`].
///
/// A TOTAL match rather than a `_ =>` fallback, on this crate's own rule for
/// wire-name functions: a seventh kind must be named here rather than silently
/// rendered as whichever string happened to be the default.
/// The typed reading of one JSON value, from its source text: its kind as
/// [`json_kind_word`] names it and, for a leaf, the value as JSON text. A
/// string, a `true`, a `false` and a `null` are their own source text. A
/// number is too, except an integer outside the range a JSON reader holds
/// exactly, which is its digits in a string by the integer rule every typed
/// value keeps ([`crate::proto_decode_json`]). A container has a kind and no
/// value: its members are the rows below it.
fn json_typed(kind: JsonKind, raw: &str) -> formats::TypedValue {
    let json = match kind {
        JsonKind::Object | JsonKind::Array => None,
        JsonKind::Number if !json_number_is_exact(raw) => Some(alloc::format!("\"{raw}\"")),
        _ => Some(alloc::string::String::from(raw)),
    };
    formats::TypedValue {
        ty: Some(alloc::string::String::from(json_kind_word(kind))),
        json,
        enum_number: None,
    }
}

/// Whether a JSON number's source text is a value every JSON reader holds
/// exactly: one with a fraction or an exponent is read as a double whatever is
/// done here, and an integer is exact up to 2^53 - 1.
fn json_number_is_exact(raw: &str) -> bool {
    if raw.contains(['.', 'e', 'E']) {
        return true;
    }
    let digits = raw.trim_start_matches('-');
    matches!(digits.parse::<u64>(), Ok(v) if v <= wz_session_core::json::MAX_EXACT_INTEGER)
}

const fn json_kind_word(kind: JsonKind) -> &'static str {
    match kind {
        JsonKind::Object => "object",
        JsonKind::Array => "array",
        JsonKind::String => "string",
        JsonKind::Number => "number",
        JsonKind::Bool => "bool",
        JsonKind::Null => "null",
    }
}

type ScanErr = (usize, &'static str);

/// R311y891 — is `bytes` a well-formed JSON document, by THIS crate's scanner?
///
/// Exposed crate-internally so [`crate::report`]'s emitter can be judged by the
/// validator this crate already ships instead of by a second reading of RFC
/// 8259 typed into a test. That matters here for one reason: a test that
/// asserted "the escaped form appears in the output" is a test about a
/// SPELLING, and it passes over a document whose next field is malformed for
/// some other reason. This answers the property.
///
/// The offset and the reason ride the error because a bare `false` about a
/// 4 KB document is not diagnosable.
///
/// `cfg(test)` because the only caller that should ever exist is a test: a
/// PRODUCTION consumer validating this crate's own emit would be asking the
/// writer whether the writer was right.
#[cfg(test)]
pub(crate) fn json_wellformed(bytes: &[u8]) -> Result<(), ScanErr> {
    scan_json(bytes).map(|_| ())
}

/// The one walk, with or without an emitter.
///
/// # The encoding is checked BEFORE the grammar (R311y910, item 432)
///
/// RFC 8259 §8.1 makes UTF-8 part of what a JSON text IS, and this scanner used
/// to ignore that: [`Scanner::string`] admits any byte from 0x20 up that is not
/// a quote or a backslash, and outside a string every legal byte is ASCII
/// already. So a body carrying raw Latin-1 inside a string parsed cleanly and
/// [`inspect`] answered [`Verdict::Json`] — "it parsed" — about bytes that are
/// not a JSON text at all.
///
/// That verdict is LOAD-BEARING rather than cosmetic, which is why the omission
/// mattered: `payload_decode::judge_claim` uses it to decide whether a
/// publisher's `application/json` label survives being weighed against its own
/// bytes, and a label that survives VETOES the operator's rule and hides the
/// data behind it. So the reader could be talked out of decoding a topic by a
/// body it should have refuted.
///
/// The check is here and not in `string` because the requirement is about the
/// TEXT, not about one token, and because one pass at the top is what lets the
/// emitting half hold a `&str` (see [`Scanner::t`]). The offset is
/// `Utf8Error::valid_up_to`, so the answer is still "where", which is what the
/// Text arm of `inspect` has always given for the same failure.
fn scan(bytes: &[u8], emit: Option<Emit>) -> Result<(JsonSummary, Option<Emit>), ScanErr> {
    let text = core::str::from_utf8(bytes).map_err(|e| (e.valid_up_to(), JSON_NOT_UTF8))?;
    let mut s = Scanner {
        b: bytes,
        t: text,
        i: 0,
        depth: 0,
        max_depth: 0,
        emit,
    };
    s.ws();
    let top = s.value()?;
    s.ws();
    if s.i != s.b.len() {
        return Err((s.i, "trailing input after the top-level value"));
    }
    Ok((
        JsonSummary {
            top_level: top,
            depth: s.max_depth,
        },
        s.emit,
    ))
}

fn scan_json(bytes: &[u8]) -> Result<JsonSummary, ScanErr> {
    scan(bytes, None).map(|(summary, _)| summary)
}

/// R311y909 — the same walk, EMITTING: one row per JSON value, in reading
/// order, each with the byte range it was decoded from.
///
/// # What the rows are, and what a path means
///
/// Every value gets a row, containers included, so a reader sees the shape
/// before the leaves: `$` names the document, `$.sensor` the member under it,
/// `$.readings.0` the first element of an array under `readings`. A container's
/// row carries how many members it holds and its children follow it, which is
/// the order [`crate::payload_builtin::Protobuf`] already emits in.
///
/// # The span is the VALUE, not the member
///
/// A member's row spans its value's bytes and not the `"key": ` in front of
/// them. Two reasons, and the first is the one that decides it: an array
/// element has no key, so a member-wide span would make the same field mean
/// two different byte ranges depending on what contained it. The second is that
/// the key is not lost — it IS the last segment of the path.
///
/// # Names come from the path, never from [`formats::PayloadField::name`]
///
/// JSON carries its own names, which protobuf does not, and it would be easy to
/// read that as licence to fill `name` in. It is not: that field's contract is
/// "the DECLARED name, from `FormatMap::field_name`", and a decoder writing it
/// would make one field mean two provenances. A JSON name is on the wire, so it
/// belongs where the wire put it — in the path.
///
/// # A `.` inside a key is ESCAPED (R311y910, item 431)
///
/// `{"a.b": 1}` yields `$.a\.b` and `{"a":{"b":1}}` yields `$.a.b`, so a path
/// names exactly one value and a `--payload-name` declaration can be exact. The
/// backslash escapes itself, so a key that really contains one is not the next
/// collision. R311y909 shipped this as a caveat and registered it; the reason it
/// had to close rather than stay a caveat is that the rows were distinguishable
/// only by their SPANS, and a declaration cannot read a span.
///
/// # Under a limit
///
/// A string longer than `limit` keeps its first characters
/// ([`crate::value_limit`]). The document is read to its end all the same: JSON
/// states no length, and a string ends where its closing quote is found.
pub(crate) fn walk_json(
    bytes: &[u8],
    limit: ValueLimit,
) -> Result<alloc::vec::Vec<formats::PayloadField>, ScanErr> {
    let emit = Emit {
        fields: alloc::vec::Vec::new(),
        path: alloc::string::String::from(JSON_ROOT_PATH),
        members: 0,
        limit,
    };
    let (_, emit) = scan(bytes, Some(emit))?;
    Ok(emit.expect("the walk was handed an emitter").fields)
}

impl<'a> Scanner<'a> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn expect(&mut self, c: u8, what: &'static str) -> Result<(), ScanErr> {
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err((self.i, what))
        }
    }

    fn literal(&mut self, word: &[u8], kind: JsonKind) -> Result<JsonKind, ScanErr> {
        if self.b[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(kind)
        } else {
            Err((self.i, "not a JSON value"))
        }
    }

    /// R311y909 — reserve this value's row BEFORE walking it, so a container
    /// lands above its children rather than below them.
    ///
    /// The placeholder is overwritten by [`Self::fill`]. A walk that errors
    /// leaves it behind, which costs nothing: an error abandons the whole
    /// document, and [`walk_json`] returns the error rather than the rows.
    fn reserve(&mut self) -> Option<usize> {
        let e = self.emit.as_mut()?;
        let at = e.fields.len();
        e.fields.push(formats::PayloadField {
            path: alloc::string::String::new(),
            name: None,
            value: alloc::string::String::new(),
            start: 0,
            end: 0,
            typed: None,
            size: None,
        });
        Some(at)
    }

    /// Write the reserved row, now that the value's extent and kind are known.
    ///
    /// R311y910 — the source text is taken from [`Self::t`] and not decoded
    /// here. Before item 432 closed, this read `from_utf8` over a byte range
    /// and had to answer for a failure it could not diagnose; the encoding is
    /// now settled once, in [`scan`], so there is no second decision and no arm
    /// whose failure case is unreachable-but-written.
    fn fill(&mut self, slot: Option<usize>, start: usize, kind: JsonKind) {
        let Some(slot) = slot else { return };
        let end = self.i;
        // Both offsets sit on structural ASCII bytes, so this cannot split a
        // character -- the guarantee `Self::t` documents.
        let raw: &'a str = &self.t[start..end];
        let Some(e) = self.emit.as_mut() else { return };
        let (raw, size) = match kind {
            JsonKind::String => json_string_within(raw, e.limit),
            _ => (raw.into(), None),
        };
        let value = match kind {
            JsonKind::Object => alloc::format!("object {} member(s)", e.members),
            JsonKind::Array => alloc::format!("array {} element(s)", e.members),
            JsonKind::Null => alloc::string::String::from("null"),
            // A string, a number or a bool IS its source text, so the row shows
            // it verbatim -- escapes included, because what the publisher wrote
            // is what a reader comparing against the capture will see.
            _ => alloc::format!("{} {raw}", json_kind_word(kind)),
        };
        let path = e.path.clone();
        e.fields[slot] = formats::PayloadField {
            path,
            name: None,
            value,
            start,
            end,
            typed: Some(json_typed(kind, &raw)),
            size,
        };
    }

    /// Record how many members the container that just closed held.
    fn closed(&mut self, members: usize) {
        if let Some(e) = self.emit.as_mut() {
            e.members = members;
        }
    }

    /// Extend the path by one object key, whose string began at `key_at` and
    /// which the cursor has just walked past. `None` when not emitting.
    fn push_key(&mut self, key_at: usize) -> Option<usize> {
        // `string()` has consumed both quotes, so the key's own text is the
        // range between them -- and both ends are a `"`, which is ASCII, so
        // slicing `t` here is on character boundaries by construction.
        //
        // R311y910 — the key arrives as `&str` rather than as bytes this method
        // has to decode. It used to fall back to a placeholder name for a key
        // that was not UTF-8, which was the honest answer while such a key
        // could get here; item 432 made it unreachable by refusing the document
        // in `scan`, and a fallback nothing can reach is worse than no fallback
        // -- it reads as a case that happens.
        let key: &'a str = &self.t[key_at + 1..self.i - 1];
        let e = self.emit.as_mut()?;
        let mark = e.path.len();
        e.path.push(JSON_PATH_SEP);
        // R311y910 (open-debt item 431) — a `.` INSIDE a key is escaped, so a
        // path names exactly one value.
        //
        // R311y909 shipped the ambiguity and registered it: `{"a.b":1}` and
        // `{"a":{"b":1}}` both produced `$.a.b`, so a `--payload-name`
        // declaration keyed on that path could rename a field the operator
        // never meant. The rows were still distinguishable by their spans, which
        // is why it was a caveat rather than a wrong answer -- but a DECLARATION
        // cannot read a span.
        //
        // The segment is the key's SOURCE text, which is the rule `Self::fill`
        // already follows for a string VALUE: what the publisher wrote is what
        // a reader comparing this against the capture bytes will see. So a JSON
        // escape inside a key arrives here as its two source characters and the
        // backslash rule below doubles it. Unpretty, and reversible.
        //
        // Escaping rather than a second syntax (`$.["a.b"]`) is the choice, and
        // the reason is that `formats::FormatMap::field_name` matches a path by
        // STRING EQUALITY. So an operator who writes the escape gets an exact
        // match with no parser to teach, and this crate keeps one path syntax
        // shared with the protobuf walk's `2.1` -- which was the whole point of
        // the separator being `.` in the first place.
        for c in key.chars() {
            if c == JSON_PATH_SEP || c == JSON_PATH_ESCAPE {
                e.path.push(JSON_PATH_ESCAPE);
            }
            e.path.push(c);
        }
        Some(mark)
    }

    /// Extend the path by one array index. `None` when not emitting.
    fn push_index(&mut self, index: usize) -> Option<usize> {
        let e = self.emit.as_mut()?;
        let mark = e.path.len();
        e.path.push(JSON_PATH_SEP);
        e.path.push_str(&alloc::format!("{index}"));
        Some(mark)
    }

    /// Undo a [`Self::push_key`] / [`Self::push_index`].
    fn pop_segment(&mut self, mark: Option<usize>) {
        if let (Some(e), Some(mark)) = (self.emit.as_mut(), mark) {
            e.path.truncate(mark);
        }
    }

    fn value(&mut self) -> Result<JsonKind, ScanErr> {
        let start = self.i;
        let slot = self.reserve();
        let kind = self.value_inner()?;
        self.fill(slot, start, kind);
        Ok(kind)
    }

    fn value_inner(&mut self) -> Result<JsonKind, ScanErr> {
        match self.peek() {
            None => Err((self.i, "expected a value, found end of input")),
            Some(b'{') => self.object(),
            Some(b'[') => self.array(),
            Some(b'"') => {
                self.string()?;
                Ok(JsonKind::String)
            }
            Some(b't') => self.literal(b"true", JsonKind::Bool),
            Some(b'f') => self.literal(b"false", JsonKind::Bool),
            Some(b'n') => self.literal(b"null", JsonKind::Null),
            Some(c) if c == b'-' || c.is_ascii_digit() => self.number(),
            Some(_) => Err((self.i, "not a JSON value")),
        }
    }

    fn enter(&mut self) -> Result<(), ScanErr> {
        self.depth += 1;
        if self.depth > MAX_JSON_DEPTH {
            return Err((self.i, "nesting deeper than this scanner accepts"));
        }
        if self.depth > self.max_depth {
            self.max_depth = self.depth;
        }
        Ok(())
    }

    fn object(&mut self) -> Result<JsonKind, ScanErr> {
        self.enter()?;
        self.i += 1; // '{'
        self.ws();
        if self.peek() == Some(b'}') {
            self.i += 1;
            self.depth -= 1;
            self.closed(0);
            return Ok(JsonKind::Object);
        }
        let mut members = 0usize;
        loop {
            self.ws();
            let key_at = self.i;
            self.string()?;
            let mark = self.push_key(key_at);
            self.ws();
            self.expect(b':', "expected ':' after an object key")?;
            self.ws();
            self.value()?;
            self.pop_segment(mark);
            members += 1;
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    self.depth -= 1;
                    self.closed(members);
                    return Ok(JsonKind::Object);
                }
                _ => return Err((self.i, "expected ',' or '}' in an object")),
            }
        }
    }

    fn array(&mut self) -> Result<JsonKind, ScanErr> {
        self.enter()?;
        self.i += 1; // '['
        self.ws();
        if self.peek() == Some(b']') {
            self.i += 1;
            self.depth -= 1;
            self.closed(0);
            return Ok(JsonKind::Array);
        }
        let mut elements = 0usize;
        loop {
            self.ws();
            let mark = self.push_index(elements);
            self.value()?;
            self.pop_segment(mark);
            elements += 1;
            self.ws();
            match self.peek() {
                Some(b',') => self.i += 1,
                Some(b']') => {
                    self.i += 1;
                    self.depth -= 1;
                    self.closed(elements);
                    return Ok(JsonKind::Array);
                }
                _ => return Err((self.i, "expected ',' or ']' in an array")),
            }
        }
    }

    fn string(&mut self) -> Result<(), ScanErr> {
        self.expect(b'"', "expected a string")?;
        loop {
            match self.peek() {
                None => return Err((self.i, "unterminated string")),
                Some(b'"') => {
                    self.i += 1;
                    return Ok(());
                }
                Some(b'\\') => {
                    self.i += 1;
                    match self.peek() {
                        Some(b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') => self.i += 1,
                        Some(b'u') => {
                            self.i += 1;
                            for _ in 0..4 {
                                match self.peek() {
                                    Some(c) if c.is_ascii_hexdigit() => self.i += 1,
                                    _ => return Err((self.i, "\\u needs four hex digits")),
                                }
                            }
                        }
                        _ => return Err((self.i, "unknown escape")),
                    }
                }
                // RFC 8259 §7: the characters that must be escaped are the
                // quote, the reverse solidus, and everything below 0x20. A
                // literal newline inside a string is the common producer bug
                // this catches.
                Some(c) if c < 0x20 => {
                    return Err((self.i, "unescaped control character in a string"))
                }
                Some(_) => self.i += 1,
            }
        }
    }

    fn number(&mut self) -> Result<JsonKind, ScanErr> {
        let start = self.i;
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        match self.peek() {
            // A leading zero admits no more digits: `01` is not a JSON number,
            // and a scanner that accepted it would then report the document as
            // valid rather than as having trailing input.
            Some(b'0') => self.i += 1,
            Some(c) if c.is_ascii_digit() => {
                while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                    self.i += 1;
                }
            }
            _ => return Err((self.i, "expected a digit")),
        }
        if self.peek() == Some(b'.') {
            self.i += 1;
            let before = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == before {
                return Err((self.i, "a fraction needs at least one digit"));
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            let before = self.i;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.i += 1;
            }
            if self.i == before {
                return Err((self.i, "an exponent needs at least one digit"));
            }
        }
        debug_assert!(self.i > start);
        Ok(JsonKind::Number)
    }
}

// ── the census plane ────────────────────────────────────────────────────────

/// What one declared encoding carried across a capture.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EncodingRow {
    /// The declared name, or `id <n>` for an id the table does not answer to.
    pub declared: String,
    /// Payloads carrying this declaration.
    pub payloads: usize,
    /// Of those, how many the bytes agreed with.
    pub consistent: usize,
    /// Of those, how many CONTRADICTED the declaration.
    pub not_as_declared: usize,
    /// R311y622 (§1.1o) — of those, how many carried an SHM DESCRIPTOR instead
    /// of the data. Its own column because it is neither: nothing agreed and
    /// nothing contradicted, because there was nothing here to read.
    pub descriptors: usize,
    /// Of those, how many had been let go of before they were read, to stay
    /// inside the capture's byte ceiling ([`Verdict::Retired`]).
    pub retired: usize,
    /// Payload bytes under this declaration.
    pub bytes: u64,
}

/// One payload that contradicted its own declaration, kept rather than counted.
///
/// Carried individually for the reason [`crate::agg::UnresolvedAlias`] is: "9
/// payloads did not match" is not actionable, and the keyexpr plus the offset
/// says whether one publisher is broken or a whole topic is.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contradiction {
    /// The keyexpr it travelled under, when the capture could resolve one.
    pub keyexpr: Option<String>,
    /// What the record declared.
    pub declared: String,
    /// Where the claim broke.
    pub reason: Mismatch,
}

/// R2765 (open debt 788) — WHICH message row a record sat in: its list, the
/// direction it travelled, and its place in the list.
///
/// # Why the place is the row's produced-index
///
/// Every walk that keys a row holds the row itself, and a list numbers its
/// rows as it produces them ([`crate::messages::Row::produced`]): one number a
/// row, untouched by a front trim, the same in every walk over one dissection.
/// So the place is that number and nothing is translated or invented.
///
/// It was the message's first byte (`FlowDissection::message_at`) until the
/// selector's soundness oracle found two rows of one datagram list under one
/// key. A row anchored at a PACKET has a packet index where a stream row has a
/// byte, and the byte inside its unit added to that index named a place that
/// is no place: a message 3 bytes into packet 9 and the first message of packet
/// 12 summed to the same 12, and the verdicts of the two rows were folded as
/// one row's.
///
/// ⛔ THE LIST INDEX IS LOAD-BEARING and a flow key would not do. A TCP flow
/// and a UDP flow may carry the identical 5-tuple, which
/// [`crate::node::ObservedLink::list`] records as the reason a grouping keyed
/// by flow hands one session's rows to the other.
// R2766 (open debt 788) — GATED AS ITS CONSUMERS ARE, and gate 2h taught this
// file the rule twice in one round. Every reader of these types is behind
// `network-codecs`: the impl below, the census that holds them, and
// `fields_json`'s `push_selected`. A type left ungated compiles in
// combinations where nothing can reach it, and `-D dead-code` is right to
// refuse a field no build can read.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct RowKey {
    list: usize,
    direction: usize,
    produced: usize,
}

#[cfg(feature = "network-codecs")]
impl RowKey {
    /// The key's three coordinates: the list, the direction and the row's
    /// produced-index. For a structure that keeps rows by them in arrays and so
    /// has to take them apart ([`crate::verdict_column`]).
    pub(crate) const fn parts(&self) -> (usize, usize, usize) {
        (self.list, self.direction, self.produced)
    }

    /// The key [`Self::parts`] took apart.
    pub(crate) const fn from_parts(list: usize, direction: usize, produced: usize) -> Self {
        Self {
            list,
            direction,
            produced,
        }
    }

    /// The key of the same row, its list where `moves` says it stands now.
    pub(crate) fn relisted(self, moves: &crate::list_moves::ListMoves) -> Self {
        Self {
            list: moves.list(self.list),
            ..self
        }
    }

    /// The key of `row`, a row of the list at `list`.
    ///
    /// ⚠ IT TAKES THE LIST INDEX AND NOT A [`crate::node::ListContext`], even
    /// though the producing walk holds one. A context also carries node
    /// identity, which a row key has no use for, and the consuming side has no
    /// context at all — it would have had to build an `unattributed` one just
    /// to pass a number, and that constructor MEANS "this caller knows no
    /// node". A signature that demands what it does not use teaches the wrong
    /// thing at every call site.
    pub fn of(list: usize, row: &crate::messages::Row<'_>) -> Self {
        Self {
            list,
            direction: crate::agg::dir_index(row.direction),
            produced: Self::place(row),
        }
    }

    /// A row's produced-index as a key's place. A list that has produced more
    /// rows than an address can count has none it could hold.
    fn place(row: &crate::messages::Row<'_>) -> usize {
        usize::try_from(row.produced()).unwrap_or(usize::MAX)
    }

    /// The row's produced-index in its list.
    #[cfg(feature = "dissect")]
    pub(crate) const fn produced(&self) -> u64 {
        self.produced as u64
    }
}

/// R2765 (open debt 788) — the selector's answers for one row's records, and
/// the row's own answer folded out of them.
///
/// # The fold, and whose decision it is
///
/// Any `Yes` makes the row yes, all `No` makes it no, anything else is
/// undecided. That is the CONSUMER's rule and not a convenience: a row may
/// carry several records, and the reassembled coordinates of a record exist
/// only inside a reader, so a row-per-record rendering would have to invent a
/// coordinate for every one of them.
///
/// # Two absences, kept apart
///
/// [`Self::folded`] answers `None` when this row had NO record to judge, and
/// `Some(Truth::Unknown)` when records were judged and the capture could not
/// decide. Those are different facts — "nothing was asked here" against "we
/// asked and could not tell" — and a renderer that folded both into one null
/// would let a reader read a gap as a measured exclusion.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone, Default)]
pub struct RowVerdict {
    // R2766 (open debt 788) — FULLY QUALIFIED, and the neighbours below that
    // write a bare `Vec` are not a precedent: they sit inside the
    // `network-codecs` block where the import reaches. This struct carries no
    // cfg of its own, so it compiles in every combination — including the ones
    // that never bring `Vec` into scope. Gate 2h is what said so; the default
    // lane compiles this file with the import present and sees nothing.
    records: alloc::vec::Vec<crate::filter::Truth>,
}

#[cfg(feature = "network-codecs")]
impl RowVerdict {
    /// Bytes the verdict holds beyond the slot it sits in: its answers.
    #[cfg(any(test, feature = "dissect"))]
    pub(crate) fn owned_bytes(&self) -> usize {
        wz_session_core::heap_account::vec_bytes(&self.records)
    }

    /// Every record's answer, in walk order.
    ///
    /// The consumer asked for this beside the folded verdict, so a detail pane
    /// can say WHICH record matched. It is not extra work: it is what the fold
    /// is computed from.
    pub fn records(&self) -> &[crate::filter::Truth] {
        &self.records
    }

    /// The row's answer, or `None` when no record on it was judged.
    pub fn folded(&self) -> Option<crate::filter::Truth> {
        fold_records(self.records.iter().copied())
    }

    /// One more record's answer for this row.
    ///
    /// `pub(crate)` for the plane that judges the exchanges: a row can carry a
    /// `Request` and a `Push` in one batch, and each plane records the records it
    /// owns into the SAME type so the fold stays one function.
    pub(crate) fn record(&mut self, truth: crate::filter::Truth) {
        self.records.push(truth);
    }
}

/// The row fold over any number of records: any `Yes` makes the row yes, all
/// `No` makes it no, anything else is undecided, and no record at all is `None`.
///
/// One function for [`RowVerdict::folded`] and for a row whose records were
/// judged by TWO planes (`crate::fields_json::RowJudgement`), so the rule the
/// consumer set is written once and a row cannot fold one way in a document
/// built from one plane and another way in a document built from two.
#[cfg(feature = "network-codecs")]
pub(crate) fn fold_records(
    records: impl IntoIterator<Item = crate::filter::Truth>,
) -> Option<crate::filter::Truth> {
    use crate::filter::Truth;
    let mut judged = false;
    let mut every_no = true;
    for truth in records {
        match truth {
            Truth::Yes => return Some(Truth::Yes),
            Truth::No => {}
            Truth::Unknown => every_no = false,
        }
        judged = true;
    }
    match (judged, every_no) {
        (false, _) => None,
        (true, true) => Some(Truth::No),
        (true, false) => Some(Truth::Unknown),
    }
}

/// Every payload in a capture, judged against its own declaration.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Default, Clone)]
pub struct PayloadCensus {
    /// R2765 (open debt 788) — the selector's answer for each message ROW this
    /// walk reached, so a document renderer can say WHICH rows were picked and
    /// not only how many records were.
    ///
    /// # Why it is collected here and not by a walk of its own
    ///
    /// [`Self::observe_message`] already computes `filter.matches(..)` over a
    /// `RecordView` it built to this plane's rules. A second walk that judged
    /// rows for the renderer would build a second `RecordView`, and two
    /// spellings of one record's verdict is precisely the failure the consumer
    /// asked us to avoid on its side of the wire. Keeping the value that is
    /// already in hand costs one map insert per record.
    ///
    /// # Why every census caller carries it
    ///
    /// Named rather than hidden: a caller that wants totals and no document
    /// pays for this map. The alternatives were worse — a mode flag gives one
    /// type two behaviours a reader has to know about, and a separate walk is
    /// the second spelling above.
    ///
    /// # Which records it holds
    ///
    /// Every record [`crate::agg::classify`] gives a kind except a `Request`:
    /// a `Push`, and a `Response` carrying a `Reply` or an `Err`, whether or not
    /// the record has a payload. A `Request` and the `ResponseFinal` that closes
    /// it are one exchange, judged once by [`crate::exchange::ExchangeTable`],
    /// which holds the rows of both. A document that wants every row reads the two
    /// together (`crate::fields_json::RowJudgement`).
    row_verdicts: crate::verdict_column::VerdictColumn,
    rows: alloc::collections::BTreeMap<String, EncodingRow>,
    contradictions: Vec<Contradiction>,
    payloads: usize,
    unknown_ids: usize,
    descriptors: usize,
    retired: usize,
    gaps: crate::agg::ThroughputGaps,
    selection: crate::filter::Selection,
    /// R311y638 (§1.1r) — where the capture began, for the `elapsed` term. Set
    /// only by [`payloads_where`], the entry point that has the whole capture.
    capture_origin_ms: Option<u64>,
}

#[cfg(feature = "network-codecs")]
impl PayloadCensus {
    /// An empty census.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every declaration seen, most payloads first.
    pub fn rows(&self) -> Vec<&EncodingRow> {
        let mut rows: Vec<&EncodingRow> = self.rows.values().collect();
        rows.sort_by(|a, b| {
            b.payloads
                .cmp(&a.payloads)
                .then_with(|| b.bytes.cmp(&a.bytes))
                .then_with(|| a.declared.cmp(&b.declared))
        });
        rows
    }

    /// The payloads that contradicted their own declaration.
    ///
    /// A NON-EMPTY answer is the point of this plane, not a failure of it.
    pub fn contradictions(&self) -> &[Contradiction] {
        &self.contradictions
    }

    /// Payloads judged.
    pub fn payloads(&self) -> usize {
        self.payloads
    }

    /// Payloads whose declared id is not in this build's table.
    pub fn unknown_ids(&self) -> usize {
        self.unknown_ids
    }

    /// R2765 (open debt 788) — the selector's answer for one message row, or
    /// `None` for a row this walk never reached.
    ///
    /// ⚠ THAT `None` IS A THIRD ABSENCE, beneath the two
    /// [`RowVerdict::folded`] already separates. A row the walk never reached
    /// carried nothing this plane judges at all — a handshake, a keepalive, a
    /// declaration, a `Close` — and saying "undecided" about it would claim a
    /// question was asked.
    ///
    /// A row whose only records are a `Request` or a `ResponseFinal` is `None`
    /// here as well, for a different reason: those are the exchange plane's
    /// ([`crate::exchange::ExchangeTable::row_verdict`]).
    pub fn row_verdict(&self, key: &RowKey) -> Option<&RowVerdict> {
        self.row_verdicts.get(key)
    }

    /// R311y622 (§1.1o) — payloads whose slot held an SHM DESCRIPTOR, so the
    /// data never traversed the network and this plane could not judge it.
    ///
    /// A NAMED absence rather than a gap or a finding. Not a gap, because
    /// nothing was lost in transit and no reader could ever have seen it from a
    /// capture; not a finding, because the publisher did nothing wrong. It is
    /// the honest third answer, and without it an SHM capture reads as either
    /// clean or broken, both of which are false.
    pub fn descriptors(&self) -> usize {
        self.descriptors
    }

    /// Payloads the capture had let go of before this plane read them. A census
    /// a live handle keeps counts each payload as it arrives, so none is counted
    /// here unless more arrived between two calls than the ceiling holds, or the
    /// census is asked for the first time.
    pub fn retired(&self) -> usize {
        self.retired
    }

    /// Traffic this plane could not read at all — the same shape
    /// [`crate::agg::ThroughputTable::gaps`] carries, for the same reason.
    pub fn gaps(&self) -> crate::agg::ThroughputGaps {
        self.gaps
    }

    /// R311y618 (§1.1q) — what the selector did to the PAYLOADS it was shown.
    ///
    /// One verdict per payload, so this is directly comparable with
    /// [`Self::payloads`]: the unit here is the record, as in the throughput
    /// plane, and NOT the exchange as in [`crate::exchange`]. A payload is
    /// judged on its own because it is complete on its own — everything a
    /// predicate can ask about it travels in the same record.
    pub fn selection(&self) -> crate::filter::Selection {
        self.selection
    }

    /// R311y618 (§1.1q) — the same census, over the payloads a selector picks.
    ///
    /// A rejected payload is not inspected, not counted and not a finding. That
    /// last one is the consequence worth stating: a selector NARROWS what this
    /// plane will report a contradiction about, so a reader who asks
    /// `key == app/**` and sees no findings has learned nothing about the rest
    /// of the capture. [`Self::selection`] is what makes that legible, and it is
    /// why the report renders it beside the finding count rather than under it.
    ///
    /// R2457 (open-debt item 702) — `spaces` is the CAPTURE's and is handed in.
    /// See [`crate::agg::SpaceOwner`] for why one instance per flow was the
    /// wrong unit.
    pub fn observe_flow_where<'r>(
        &mut self,
        frames: impl IntoIterator<Item = crate::messages::Row<'r>>,
        filter: &crate::filter::Filter,
        ctx: crate::node::ListContext<'_>,
        spaces: &mut crate::agg::KeyexprSpaces,
    ) {
        for frame in frames {
            self.observe_frame_where(&frame, filter, ctx, spaces);
        }
    }

    /// R2510 (open-debt item 713) — ONE frame, which is what the loop above
    /// always was.
    ///
    /// Split out for [`payloads_grouped`], which walks the capture's frames in
    /// CAPTURE order rather than list by list; `crate::agg` carries the argument
    /// and `crate::Dissection::message_frames_in_capture_order` is the walk. This
    /// plane resolves a keyexpr per payload, so list order cost it the same
    /// thing: a publisher whose id was declared on the session's OTHER link had
    /// its topic left blank on a finding against it.
    /// R2757 (open debt 790) — `ctx` is NEW HERE, and the asymmetry it ends is
    /// older than this round: `crate::agg` and `crate::exchange` took a list
    /// index at this door and this one did not, so the three frame-level doors
    /// disagreed about what a caller must know. They take the same value now.
    pub fn observe_frame_where(
        &mut self,
        frame: &crate::messages::Row<'_>,
        filter: &crate::filter::Filter,
        ctx: crate::node::ListContext<'_>,
        spaces: &mut crate::agg::KeyexprSpaces,
    ) {
        #[cfg(feature = "dissect")]
        self.observe_frame_selecting(frame, filter, ctx, spaces, None, None);
        #[cfg(not(feature = "dissect"))]
        self.observe_frame_selecting(frame, filter, ctx, spaces, None);
    }

    /// [`Self::observe_frame_where`], handing every payload the selector says
    /// `yes` to to `sink` INSTEAD of tallying it: the walk a plane makes that
    /// wants the payloads themselves ([`crate::field_values`]). The selector is
    /// judged, the keyexpr resolved and the payload found by the very lines the
    /// census uses, so the payloads one selector picks are the census's.
    ///
    /// `judging` is where the selector's `e2e` terms read a published sample's
    /// verdict ([`crate::e2e_plane`]): the judge, handed every such sample in
    /// the order this walk meets it, or the judgements a judge made already;
    /// `None` where the plane was handed no declarations, and then those terms
    /// are undecided over a sample.
    pub(crate) fn observe_frame_selecting(
        &mut self,
        frame: &crate::messages::Row<'_>,
        filter: &crate::filter::Filter,
        ctx: crate::node::ListContext<'_>,
        spaces: &mut crate::agg::KeyexprSpaces,
        #[cfg(feature = "dissect")] sink: Option<PayloadSink<'_, '_>>,
        judging: Option<crate::e2e_plane::E2eReading<'_>>,
    ) {
        use wz_session_core::passive::Carried;

        let batch = match &frame.carried {
            Carried::Batch(batch) => batch,
            #[cfg(feature = "reassembly")]
            Carried::Reassembled { batch, .. } => batch,
            // Matched by name for the reason R311y614 matched them by name
            // in the throughput plane: a new `Carried` variant must fail to
            // compile here rather than join the silent set.
            Carried::Undecompressible => {
                self.gaps.undecompressible_batches += 1;
                return;
            }
            #[cfg(feature = "reassembly")]
            Carried::FragmentWithoutResolution => {
                self.gaps.unresolvable_fragments += 1;
                return;
            }
            Carried::Nothing => return,
            #[cfg(feature = "reassembly")]
            Carried::Fragment { .. } => return,
        };
        #[cfg(feature = "dissect")]
        self.observe_batch(spaces, frame, batch, filter, ctx, sink, judging);
        #[cfg(not(feature = "dissect"))]
        self.observe_batch(spaces, frame, batch, filter, ctx, judging);
    }

    // Eight: the frame's batch, what its records are read with, and the judge.
    #[allow(clippy::too_many_arguments)]
    fn observe_batch(
        &mut self,
        spaces: &mut crate::agg::KeyexprSpaces,
        frame: &crate::messages::Row<'_>,
        batch: &wz_session_core::network_message::BatchParse,
        filter: &crate::filter::Filter,
        ctx: crate::node::ListContext<'_>,
        #[cfg(feature = "dissect")] mut sink: Option<PayloadSink<'_, '_>>,
        mut judging: Option<crate::e2e_plane::E2eReading<'_>>,
    ) {
        if batch.halt.is_some() {
            self.gaps.halted_batches += 1;
            self.gaps.unparsed_bytes += batch.unparsed_bytes;
        }
        // R311y641 (§1.1n) — paired with the bytes each record came from, so
        // this plane can say WHERE a record was and not only that it was.
        let envelope = crate::field_path::envelope_for(filter, frame, ctx);
        for (record, (message, span)) in batch.records().enumerate() {
            let at = crate::field_path::RecordAt::new(frame, record, span, envelope.as_ref());
            let seen = Seen {
                at,
                record,
                #[cfg(feature = "dissect")]
                sink: sink.as_deref_mut(),
            };
            self.observe_message(
                spaces,
                frame,
                message,
                seen,
                filter,
                ctx,
                judging.as_mut().map(|reading| reading.reborrow()),
            );
        }
    }

    // Seven: what a record is read with, and the judge of its frame.
    #[allow(clippy::too_many_arguments)]
    fn observe_message(
        &mut self,
        spaces: &mut crate::agg::KeyexprSpaces,
        frame: &crate::messages::Row<'_>,
        message: &wz_session_core::network_message::NetworkMessage,
        #[cfg(feature = "dissect")] seen: Seen<'_, '_, '_>,
        #[cfg(not(feature = "dissect"))] seen: Seen<'_>,
        filter: &crate::filter::Filter,
        ctx: crate::node::ListContext<'_>,
        judging: Option<crate::e2e_plane::E2eReading<'_>>,
    ) {
        use wz_session_core::network_message::NetworkMessage;
        let (at, record) = (seen.at, seen.record);
        #[cfg(feature = "dissect")]
        let sink = seen.sink;
        let span = at.span;

        let direction = frame.direction;
        if let NetworkMessage::Declare(d) = message {
            spaces.absorb(direction, d);
            return;
        }
        // A final carries no payload and is no row this plane judges, and it
        // closes its query's replies for every holder of pieces: the judge's,
        // and a walk that takes payloads. It travels the way the replies did.
        if let NetworkMessage::ResponseFinal(f) = message {
            let from_low = crate::agg::dir_index(direction) == 0;
            if let Some(judge) = judging.and_then(crate::e2e_plane::E2eReading::judge) {
                judge.close(ctx.list(), from_low, u64::from(f.request_id));
            }
            #[cfg(feature = "dissect")]
            if let Some(sink) = sink {
                sink(Sighting::Final(FinalSeen {
                    row: RowKey::of(ctx.list(), frame),
                    record,
                    from_low,
                    request: u64::from(f.request_id),
                }));
            }
            return;
        }
        // The kind comes from the throughput plane's classifier, so a payload
        // that arrived inside a `Response` answers `kind == reply` here exactly
        // as it does there; deriving it locally is the second spelling that
        // would let the two planes disagree about one record.
        let Some((keyexpr_body, counts, kind)) = crate::agg::classify(message, at.unread) else {
            return;
        };
        let payload = carried_payload(message);
        // A `Request` is half of an EXCHANGE, and the exchange plane judges it
        // together with the `ResponseFinal` that closes it, because only that
        // plane knows how the exchange turned out. What this plane keeps of a
        // `Request` is its payload, when it carries one; a `Query` or a `Del`
        // has none, so there is nothing here for it. A walk that takes the
        // payloads asks for no row's verdict, and one kept for every row it ever
        // read would grow with the capture.
        let judges_row = !matches!(message, NetworkMessage::Request(_));
        #[cfg(feature = "dissect")]
        let judges_row = judges_row && sink.is_none();
        if !judges_row && payload.is_none() {
            return;
        }
        // The key the record is read under: the wire's, or the key a
        // declaration fixed for an id the wire did not answer, when the walk
        // was given any (see `PayloadFold::fix_key_ids`).
        let read = spaces.resolve_or_fixed(direction, keyexpr_body).ok();
        #[cfg(feature = "dissect")]
        let fixed = read.as_ref().is_some_and(|(_, fixed)| *fixed);
        let keyexpr = read.map(|(keyexpr, _)| keyexpr);
        let payload_bytes = crate::agg::sized_payload(&counts);
        // Walked only for a selector that names a path: see `Filter::reads_tree`.
        let tree = at.tree(frame);
        let names = crate::filter::MessageNames::of(frame, Some(message.name()));
        // What the end-to-end judge made of the record. A `Push` carrying a
        // `put` and a `Reply` carrying one are read, as the field document
        // reads them ([`sample_carrier`]); every other record carries no frame,
        // which is decided whatever the declarations say. A sample is judged
        // here, before the selector is asked, so every sample of a slot is
        // judged in the order this walk meets it. A walk that reads judgements
        // a judge made already reads the ones of this record: its list, its
        // row's produced-index and its place in the row's batch.
        let carrier = sample_carrier(message);
        let judge_only = judging
            .as_ref()
            .is_some_and(crate::e2e_plane::E2eReading::judges_only);
        let place = u32::try_from(record).unwrap_or(u32::MAX);
        let e2e = match (payload, carrier) {
            (Some((_, _, bytes, shm)), Some(carrier)) => judging.and_then(|judging| {
                let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(keyexpr_body);
                judging.read(crate::e2e_plane::Sample {
                    list: ctx.list(),
                    produced: frame.produced(),
                    record: place,
                    packet: ctx.place().and_then(|(_, packet)| packet),
                    keyexpr: keyexpr.as_deref(),
                    missed: keyexpr
                        .is_none()
                        .then(|| (u64::from(id), suffix.filter(|s| !s.is_empty()))),
                    payload: bytes,
                    slot: Slot::of(frame, bytes.len() + at.unread, shm),
                    sender: ctx.zid(direction),
                    observed_at_ns: frame.observed_at_ns,
                    round_trip_ns: ctx.round_trip_ns(direction),
                    from_low: crate::agg::dir_index(direction) == 0,
                    carrier,
                })
            }),
            _ => Some(crate::e2e_words::E2eWords::NONE),
        };
        // The judge of a capture's frames counts nothing and keeps no verdict:
        // what it was walked for is the judgement above.
        if judge_only {
            return;
        }
        // R311y618 — asked after resolution and before the bytes are inspected.
        let truth = filter.matches(&crate::filter::RecordView {
            e2e,
            tree: tree.as_ref(),
            row: ctx.row_facts(names.as_slice(), direction),
            direction,
            keyexpr: keyexpr.as_deref(),
            kind: crate::filter::Record::Is(kind),
            payload_bytes,
            // The bytes the `bytes` term counted, from the same classifier
            // module, so the two terms cannot disagree about a record.
            value: crate::agg::payload_content(frame, message, at.unread),
            // R2757 (open debt 790) — the node plane's answer, asked with the
            // same `direction` this record already carries.
            zid: ctx.zid(direction),
            receiver_zid: ctx.zid(direction.peer()),
            unit_offset: crate::agg::record_unit_offset(frame, span),
            // R311y644 (§1.1p) — the census of clock-offset witnesses belongs
            // to the throughput plane, so this one reads the axis and does not
            // count what it cannot own.
            source_delay_ms: crate::agg::source_delay_ms(
                frame.observed_at_ms,
                crate::agg::source_timestamp(message),
            )
            .unwrap_or(None),
            observed_at_ns: frame.observed_at_ns,
            elapsed_ms: crate::agg::elapsed_since(self.capture_origin_ms, frame.observed_at_ms),
            // R311y636 (§1.1v) — as in `agg`: this plane inspects one payload
            // and correlates nothing, so an outcome term over it is undecidable
            // rather than false.
            outcome: None,
        });
        // R2765 (open debt 788) — recorded ABOVE the `Yes` early return below,
        // which is the whole of the correctness here. Below it only `Yes`
        // records would ever be seen, so every row would fold to `Yes` and a
        // verdict that says yes to everything is not a selection.
        //
        // And ABOVE the payload test as well. This was recorded only for a
        // record that carried a payload, so a `Push` carrying a `Del` and a
        // `Reply` carrying one never had a row verdict, and every selector said
        // `unjudged` of rows whose kind this very classifier names: the
        // `unjudged` word is for a row that carries no record at all.
        if judges_row {
            self.row_verdicts
                .record(RowKey::of(ctx.list(), frame), truth);
        }
        // The tally below counts PAYLOADS, as it always has: a record with no
        // payload is a row to judge and not a payload to count, and the
        // census documents that carry this tally keep their numbers.
        let Some((_, declared, bytes, shm)) = payload else {
            return;
        };
        self.selection.record(truth);
        if truth != crate::filter::Truth::Yes {
            return;
        }
        let encoding = match declared {
            Some(e) => Encoding::from_packed(
                e.packed_id,
                e.schema
                    .as_option()
                    .map(|s| s.as_bytes().into_inner().as_slice()),
            ),
            None => Encoding::Absent,
        };
        // A walk that wants the payloads takes them here, judged and resolved by
        // the lines above, and the census tally below is not this walk's.
        #[cfg(feature = "dissect")]
        if let Some(sink) = sink {
            // The id and suffix of a reference neither the wire nor a fixed id
            // answered: a reader that joins pieces keys their stream by it.
            let (id, suffix) = wz_session_core::wireexpr_resolve::id_and_suffix(keyexpr_body);
            sink(Sighting::Payload(SelectedPayload {
                row: RowKey::of(ctx.list(), frame),
                record,
                keyexpr: keyexpr.as_deref(),
                fixed,
                missed: keyexpr
                    .is_none()
                    .then(|| (u64::from(id), suffix.filter(|s| !s.is_empty()))),
                from_low: crate::agg::dir_index(direction) == 0,
                declared: encoding,
                bytes,
                unread: at.unread,
                slot: Slot::of(frame, bytes.len() + at.unread, shm),
                observed_at_ns: frame.observed_at_ns,
                carrier,
            }));
            return;
        }
        // R311y622 (§1.1o) — the marker is read BEFORE the bytes are, because
        // the bytes are not the data. `inspect` would judge a descriptor
        // against the declaration and manufacture a finding against a publisher
        // that did nothing wrong.
        let declared = encoding.name().unwrap_or("zenoh/bytes");
        let whole = bytes.len() + at.unread;
        let verdict = match Slot::of(frame, whole, shm) {
            Slot::Elsewhere => Verdict::NotOnTheWire {
                declared,
                descriptor_bytes: whole,
            },
            Slot::Retired => Verdict::Retired {
                declared,
                bytes: whole,
            },
            // The whole payload: this census asks for its rows whole
            // ([`PayloadFold`]'s `reading`).
            Slot::Here => inspect(encoding, bytes),
        };
        self.record(encoding, keyexpr, whole as u64, verdict);
    }

    fn record(
        &mut self,
        encoding: Encoding<'_>,
        keyexpr: Option<String>,
        bytes: u64,
        verdict: Verdict<'_>,
    ) {
        use alloc::string::ToString;

        self.payloads += 1;
        let declared = match encoding {
            Encoding::Known { name, .. } => name.to_string(),
            Encoding::Absent => "zenoh/bytes (undeclared)".to_string(),
            Encoding::Unknown { id } => {
                self.unknown_ids += 1;
                alloc::format!("id {id} (unknown to this build)")
            }
        };
        let row = self
            .rows
            .entry(declared.clone())
            .or_insert_with(|| EncodingRow {
                declared: declared.clone(),
                ..Default::default()
            });
        row.payloads += 1;
        row.bytes += bytes;
        match verdict {
            Verdict::NotAsDeclared { reason, .. } => {
                row.not_as_declared += 1;
                self.contradictions.push(Contradiction {
                    keyexpr,
                    declared,
                    reason,
                });
            }
            // R311y622 (§1.1o) — NOT `consistent`. A descriptor agreed with
            // nothing: this plane never saw the data, and counting it as
            // verified would let an SHM-heavy capture report a clean bill of
            // health for traffic nobody inspected.
            Verdict::NotOnTheWire { .. } => {
                row.descriptors += 1;
                self.descriptors += 1;
            }
            Verdict::Retired { .. } => {
                row.retired += 1;
                self.retired += 1;
            }
            _ => row.consistent += 1,
        }
    }
}

/// R311y639 (§4.30) — the SHM-marker predicate moved to [`crate::agg`], which
/// is where the classification it shares a rule with lives. It was private here
/// while the throughput plane read the same four carriers and never asked, so
/// this plane refused to judge a descriptor as data and that one reported the
/// descriptor slot's length as a byte total. One function, one answer.
#[cfg(feature = "network-codecs")]
use crate::agg::carries_shm_marker;

/// Whether a record's payload stands in its slot, for a reader of its bytes.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The bytes are the payload.
    Here,
    /// The payload rides shared memory: the bytes are a descriptor of it.
    Elsewhere,
    /// The row let go of its body: the bytes are a stand-in of its length.
    Retired,
}

#[cfg(feature = "network-codecs")]
impl Slot {
    /// Of the `len` bytes in the payload slot of a record of `frame`, which carry
    /// a descriptor when `shm`.
    fn of(frame: &wz_session_core::passive::PassiveFrame, len: usize, shm: bool) -> Self {
        // A descriptor first: whether its own bytes stand changes nothing of
        // where the payload is.
        if shm {
            Self::Elsewhere
        } else if frame.payload_let_go(len) {
            Self::Retired
        } else {
            Self::Here
        }
    }

    /// Whether the bytes are the payload.
    pub(crate) fn is_here(self) -> bool {
        self == Self::Here
    }
}

/// One payload a selector said `yes` to, as the payload plane found it: what
/// [`PayloadCensus::observe_frame_selecting`] hands its sink.
///
/// Read only by the values door (`field_values`), which the `dissect` feature
/// builds, so the sink and what it is handed are built with it.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
pub(crate) struct SelectedPayload<'a> {
    /// The row that carried it.
    pub(crate) row: RowKey,
    /// Its place among the records of that row's batch, from 0.
    pub(crate) record: usize,
    /// The key the record is read under, or `None` when its id named no
    /// binding the wire made and none a declaration fixed.
    pub(crate) keyexpr: Option<&'a str>,
    /// Whether `keyexpr` is a key a declaration fixed for an id the wire did
    /// not answer.
    pub(crate) fixed: bool,
    /// The id and suffix of the reference, when `keyexpr` is `None`.
    pub(crate) missed: Option<(u64, Option<&'a str>)>,
    /// Whether the record travelled from the low end of its list.
    pub(crate) from_low: bool,
    /// The encoding the sample declared.
    pub(crate) declared: Encoding<'a>,
    /// The bytes of the payload's slot, which are the payload where `slot` says
    /// they are: its first bytes, where the row was read by its front.
    pub(crate) bytes: &'a [u8],
    /// How many bytes of the slot follow them.
    pub(crate) unread: usize,
    /// Whether the payload is in its slot.
    pub(crate) slot: Slot,
    /// The capture's instant for the row, where it has one.
    pub(crate) observed_at_ns: Option<u64>,
    /// What carried it when a piece of a split message may ride in it (a
    /// `Push`'s put, or a reply's put inside a `Response`), and `None` for
    /// every other payload, which no stream of pieces is joined from.
    pub(crate) carrier: Option<crate::segment_chain::Carrier>,
}

/// What a walk that takes payloads is handed, in the order the walk meets them:
/// a payload the selector said `yes` to, or a query's `ResponseFinal`, which
/// closes the streams of pieces its replies were joined in. A final is handed
/// whatever the selector says of it: it ends state, it is no record.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
pub(crate) enum Sighting<'a> {
    /// A payload the selector picked.
    Payload(SelectedPayload<'a>),
    /// A query's final.
    Final(FinalSeen),
}

/// A `ResponseFinal` as the payload plane met it.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
pub(crate) struct FinalSeen {
    /// The row that carried it.
    pub(crate) row: RowKey,
    /// Its place among the records of that row's batch, from 0.
    pub(crate) record: usize,
    /// Whether it travelled from the low end of its list, which is the way the
    /// replies it closes travelled.
    pub(crate) from_low: bool,
    /// The request id it echoes.
    pub(crate) request: u64,
}

/// What carried `message`'s payload, when it is one a piece of a split message
/// may ride in: a `Push` carrying a `put`, or a `Response` whose `Reply`
/// carries a `put`, named by the request id it echoes. `None` for every other
/// record: a request's put and an error's payload are not samples of the key,
/// and the field document joins no piece out of them either.
#[cfg(feature = "network-codecs")]
pub(crate) fn sample_carrier(
    message: &wz_session_core::network_message::NetworkMessage,
) -> Option<crate::segment_chain::Carrier> {
    use crate::segment_chain::Carrier;
    use wz_codecs::push::PushOwnedVariant;
    use wz_codecs::reply::ReplyOwnedVariant;
    use wz_codecs::response::ResponseOwnedVariant;
    use wz_session_core::network_message::NetworkMessage;

    match message {
        NetworkMessage::Push(p) => match &p.body {
            PushOwnedVariant::CodecZenohMsgPut(_) | PushOwnedVariant::Default { .. } => {
                Some(Carrier::Push)
            }
            PushOwnedVariant::CodecZenohMsgDel(_) => None,
        },
        NetworkMessage::Response(r) => match &r.body {
            ResponseOwnedVariant::CodecZenohReply(reply)
            | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                ReplyOwnedVariant::CodecZenohMsgPut(_) | ReplyOwnedVariant::Default { .. } => {
                    Some(Carrier::Reply {
                        request: u64::from(r.request_id),
                    })
                }
                ReplyOwnedVariant::CodecZenohMsgDel(_) => None,
            },
            ResponseOwnedVariant::CodecZenohErr(_) => None,
        },
        _ => None,
    }
}

/// What [`PayloadCensus::observe_message`] is told about the record beside the
/// message itself: where it sits, its place in the batch, and the sink of a walk
/// that takes payloads. One value so the walk's parameters stay within bound.
/// Only a build with `dissect` has a walk that takes payloads.
#[cfg(feature = "network-codecs")]
struct Seen<'r, #[cfg(feature = "dissect")] 's, #[cfg(feature = "dissect")] 'f> {
    at: crate::field_path::RecordAt<'r>,
    record: usize,
    #[cfg(feature = "dissect")]
    sink: Option<PayloadSink<'s, 'f>>,
}

/// Where a walk that takes payloads puts them: a borrow for the call of a
/// closure that may itself borrow for longer. Two lifetimes, because a `&mut`
/// holds its object's lifetime fixed and a reborrow for one record must not
/// demand the closure live only as long.
#[cfg(all(feature = "network-codecs", feature = "dissect"))]
pub(crate) type PayloadSink<'s, 'f> = &'s mut (dyn FnMut(Sighting<'_>) + 'f);

/// The declared encoding and the bytes a record carries, with its keyexpr.
///
/// R311y622 (§1.1s) — `Err` bodies ARE folded in now, and the note that used to
/// stand here justified excluding them by saying it "would put a row on a topic
/// that published nothing". That reason does not describe this plane: its rows
/// are keyed by the DECLARED ENCODING NAME, never by a keyexpr, so an error
/// body adds to `text/plain` and puts a row on no topic at all. The exclusion
/// rested on a description of a data structure this plane does not have.
///
/// What DOES describe it: an `Err` carries `encoding` and `payload` — the same
/// two fields a `MsgPut` does (`out/wz-codecs/err.rs:34-40`) — so a responder
/// can declare `application/json` on an error and send bytes that are not JSON,
/// which is a contradiction of exactly the kind this plane exists to name. It
/// was unreachable here, and so was the `err` term of the filter language: the
/// vocabulary had [`RecordKind::Err`](crate::filter::RecordKind) all along and
/// this plane could never produce one, so `kind == err` was a question with a
/// permanent answer.
#[cfg(feature = "network-codecs")]
#[allow(clippy::type_complexity)]
fn carried_payload(
    message: &wz_session_core::network_message::NetworkMessage,
) -> Option<(
    &wz_session_core::wire::parts::WireexprOwnedVariant,
    Option<&wz_session_core::wire::parts::EncodingOwned>,
    &[u8],
    bool,
)> {
    use wz_codecs::push::PushOwnedVariant;
    use wz_codecs::reply::ReplyOwnedVariant;
    use wz_codecs::request::RequestOwnedVariant;
    use wz_codecs::response::ResponseOwnedVariant;
    use wz_session_core::network_message::NetworkMessage;

    // A free fn rather than a closure: the two borrows must carry the CALLER's
    // lifetime, and a closure's inferred one is tied to the call.
    fn put<'a>(
        k: &'a wz_session_core::wire::parts::WireexprOwnedVariant,
        p: &'a wz_session_core::wire::parts::MsgPutOwned,
    ) -> (
        &'a wz_session_core::wire::parts::WireexprOwnedVariant,
        Option<&'a wz_session_core::wire::parts::EncodingOwned>,
        &'a [u8],
        bool,
    ) {
        (
            k,
            p.encoding.as_option(),
            crate::agg::put_bytes(p),
            crate::agg::put_payload_is_elsewhere(p),
        )
    }
    match message {
        NetworkMessage::Push(p) => match &p.body {
            PushOwnedVariant::CodecZenohMsgPut(m) | PushOwnedVariant::Default { body: m, .. } => {
                Some(put(&p.keyexpr.body, m))
            }
            PushOwnedVariant::CodecZenohMsgDel(_) => None,
        },
        NetworkMessage::Request(r) => match &r.body {
            RequestOwnedVariant::CodecZenohMsgPut(m) => Some(put(&r.keyexpr.body, m)),
            _ => None,
        },
        NetworkMessage::Response(r) => match &r.body {
            ResponseOwnedVariant::CodecZenohReply(reply)
            | ResponseOwnedVariant::Default { body: reply, .. } => match &reply.body {
                ReplyOwnedVariant::CodecZenohMsgPut(m)
                | ReplyOwnedVariant::Default { body: m, .. } => Some(put(&r.keyexpr.body, m)),
                // A reply carrying a Del has no payload to judge.
                ReplyOwnedVariant::CodecZenohMsgDel(_) => None,
            },
            ResponseOwnedVariant::CodecZenohErr(e) => Some((
                &r.keyexpr.body,
                e.encoding.as_option(),
                e.payload.as_slice(),
                carries_shm_marker(wz_session_core::held_list::HeldList::entries(&e.extensions)),
            )),
        },
        _ => None,
    }
}

/// Judge every payload in a dissection.
///
/// The production entry point, shaped like [`crate::agg::aggregate`] and
/// [`crate::exchange::exchanges`]: one walk per plane, each resolving keyexprs
/// against its own per-flow id spaces.
#[cfg(feature = "network-codecs")]
pub fn payloads(dissection: &crate::Dissection) -> PayloadCensus {
    payloads_where(dissection, &crate::filter::Filter::any())
}

/// R311y618 (§1.1q) — the same census, over the payloads a selector picks.
///
/// The third and last plane to take a [`crate::filter::Filter`], which closes
/// the gap R311y616 left: one compiled selector now narrows every plane of a
/// report, and [`crate::filter::Selection`] rides on each so no plane's totals
/// can be read without the count of what the selector could not judge.
#[cfg(feature = "network-codecs")]
pub fn payloads_where(
    dissection: &crate::Dissection,
    filter: &crate::filter::Filter,
) -> PayloadCensus {
    payloads_grouped(
        dissection,
        filter,
        &crate::node::session_grouping(dissection),
    )
}

/// R2457 (open-debt item 702) — the same census, against a grouping the caller
/// already has.
///
/// This plane resolves the keyexpr a payload was published under, so a per-flow
/// id space cost it the same thing it cost `crate::agg`: a sample published on
/// the second link of a `max_links: 2` session had no literal to be filed
/// under. `crate::agg::aggregate_grouped` carries the ordering argument.
#[cfg(feature = "network-codecs")]
pub fn payloads_grouped(
    dissection: &crate::Dissection,
    filter: &crate::filter::Filter,
    grouping: &crate::node::SessionGrouping,
) -> PayloadCensus {
    // R311y721 — see `agg::aggregate_where`: the dissection's enumeration.
    // R2457 — `.enumerate()`, because the grouping is keyed by list index.
    // R2510 (open-debt item 713) — and in CAPTURE order, which is the same
    // single pass this plane always made, walked the way `crate::agg`'s module
    // heading states it. List order left a publisher's topic blank on a finding
    // against that publisher whenever the id was declared on the session's other
    // link; `crate::agg::aggregate_grouped` carries the whole argument.
    payloads_read_by(dissection, filter, grouping, None)
}

/// [`payloads_grouped`], with the capture read by `map` where one is given
/// ([`PayloadFold::read_by`]): the walk of a document that was handed
/// declarations, whose selector's `e2e` terms are then decided.
#[cfg(feature = "network-codecs")]
pub(crate) fn payloads_read_by(
    dissection: &crate::Dissection,
    filter: &crate::filter::Filter,
    grouping: &crate::node::SessionGrouping,
    map: Option<&formats::FormatMap<'_>>,
) -> PayloadCensus {
    let mut fold = PayloadFold::begin(dissection, filter, grouping);
    if let Some(map) = map {
        fold.read_by(map);
    }
    crate::ordered_fold::fold_whole_capture(&mut fold, dissection, grouping);
    fold.census()
}

/// The payload plane's fold over a capture in capture order, as a value that can
/// be kept and continued. See `crate::agg::AggFold`.
#[cfg(feature = "network-codecs")]
#[derive(Debug, Clone)]
pub(crate) struct PayloadFold {
    census: PayloadCensus,
    spaces: crate::agg::KeyexprSpaces,
    filter: crate::filter::Filter,
    /// The end-to-end judge the selector's `e2e` terms read a sample by, kept
    /// with the fold so the two begin again together; `None` until a walk
    /// hands the fold declarations ([`Self::read_by`]).
    e2e: Option<crate::e2e_plane::E2eJudging>,
    /// The judgements a judge kept for the whole capture, which the `e2e` terms
    /// read instead of judging here ([`Self::read_judged`]): the walk shares
    /// one judge with every other reader of the same declarations. Set only
    /// for the call that feeds the fold, so the judge's table is not shared
    /// while it grows.
    judged: Option<crate::e2e_plane::E2eTable>,
    /// Whether this fold is the judge of a capture's frames and nothing else
    /// ([`Self::judging_everything`]).
    judge_only: bool,
}

#[cfg(feature = "network-codecs")]
impl PayloadFold {
    /// A fold that has taken no message.
    pub(crate) fn begin(
        dissection: &crate::Dissection,
        filter: &crate::filter::Filter,
        grouping: &crate::node::SessionGrouping,
    ) -> Self {
        // The selector's `zid` terms are read against THIS capture's zids first;
        // see `crate::agg::aggregate_grouped`.
        let resolved = grouping.resolve(filter);
        let mut census = PayloadCensus::new();
        census.capture_origin_ms = dissection.capture_origin_ms();
        Self {
            census,
            spaces: crate::agg::KeyexprSpaces::new(),
            filter: resolved.filter().clone(),
            e2e: None,
            judged: None,
            judge_only: false,
        }
    }

    /// Read the capture by `map`, from the first message on: a reference the
    /// wire does not answer is read under the key `map` fixes for its id, as
    /// the field document reads it, and where the selector names an `e2e`
    /// term every published sample is judged end to end under `map`'s profile
    /// rules, so those terms are decided over a sample. A selector that names
    /// none pays nothing for the judge.
    pub(crate) fn read_by(&mut self, map: &formats::FormatMap<'_>) {
        self.spaces.fix_key_ids(map.key_bindings());
        if self.filter.reads_e2e() {
            self.e2e = Some(crate::e2e_plane::E2eJudging::new(map.judging_rules()));
        }
    }

    /// [`Self::read_by`] for a walk whose `e2e` terms read the judgements a
    /// judge of the whole capture kept under the same declarations
    /// ([`crate::e2e_plane::E2eMemory`]) instead of judging a second time.
    #[cfg(feature = "dissect")]
    pub(crate) fn read_by_judged(
        &mut self,
        map: &formats::FormatMap<'_>,
        judged: Option<crate::e2e_plane::E2eTable>,
    ) {
        self.spaces.fix_key_ids(map.key_bindings());
        if self.filter.reads_e2e() {
            self.judged = judged;
        }
    }

    /// Hand the fold the judgements its `e2e` terms read for the call that
    /// feeds it next, or take them back (`None`) once the call is over, so the
    /// judge that keeps them is the only holder while they grow.
    #[cfg(feature = "dissect")]
    pub(crate) fn read_judged(&mut self, judged: Option<crate::e2e_plane::E2eTable>) {
        if self.filter.reads_e2e() {
            self.judged = judged;
        }
    }

    /// The payload plane as the judge of a capture's frames and nothing else:
    /// every published sample a profile rule of `map` covers judged in capture
    /// order and kept by the record that carried it, with no census counted
    /// and no verdict kept. Keys a declaration fixes are read as every walk by
    /// `map` reads them.
    #[cfg(feature = "dissect")]
    pub(crate) fn judging_everything(
        dissection: &crate::Dissection,
        grouping: &crate::node::SessionGrouping,
        map: &formats::FormatMap<'_>,
    ) -> Self {
        let mut fold = Self::begin(dissection, &crate::filter::Filter::any(), grouping);
        fold.spaces.fix_key_ids(map.key_bindings());
        fold.e2e = Some(crate::e2e_plane::E2eJudging::new(map.judging_rules()));
        fold.judge_only = true;
        fold
    }

    /// The judgements this fold's judge kept, when it has one.
    #[cfg(feature = "dissect")]
    pub(crate) fn judgements(&self) -> Option<&crate::e2e_plane::E2eTable> {
        self.e2e
            .as_ref()
            .map(crate::e2e_plane::E2eJudging::judgements)
    }

    /// The transfers this fold's judge met, when it has one.
    #[cfg(feature = "dissect")]
    pub(crate) fn transfers(&self) -> Option<&crate::transfer_ledger::TransferLedger> {
        self.e2e
            .as_ref()
            .map(crate::e2e_plane::E2eJudging::transfers)
    }

    /// Have the judge ask `ids` the number of the row each transfer it met since
    /// the last call began on.
    #[cfg(feature = "dissect")]
    pub(crate) fn number_transfers(&mut self, ids: &dyn crate::fields_json::RowCoordinates) {
        if let Some(judge) = self.e2e.as_mut() {
            judge.number_rows(ids);
        }
    }

    /// Let the judge forget the judgements of the rows no list holds any more.
    #[cfg(feature = "dissect")]
    pub(crate) fn forget_judged_not_held(&mut self, dissection: &crate::Dissection) {
        if let Some(judge) = self.e2e.as_mut() {
            judge.forget_not_held(dissection);
        }
    }

    /// Read a reference the wire does not answer under the key a declaration
    /// fixed for its id ([`crate::agg::KeyexprSpaces::fix_key_ids`]), from the
    /// first message on. A fold that reads payloads by declarations calls it
    /// before it takes any; the census door, which reads no declarations, never
    /// does, so its counts stay the wire's.
    #[cfg(feature = "dissect")]
    pub(crate) fn fix_key_ids<'k>(&mut self, bindings: impl IntoIterator<Item = (u64, &'k str)>) {
        self.spaces.fix_key_ids(bindings);
    }

    /// Give the key ids this fold knows to one that begins again over the same
    /// lists ([`Self::know`]).
    #[cfg(feature = "dissect")]
    pub(crate) fn into_known(self) -> crate::agg::KeyexprSpaces {
        self.spaces
    }

    /// Begin knowing the ids `known` declares, each from the packet that declared
    /// it on: the declarations whose rows a ceiling took are in no list this fold
    /// will read. Before [`Self::fix_key_ids`], whose ids it replaces.
    #[cfg(feature = "dissect")]
    pub(crate) fn know(&mut self, known: crate::agg::KeyexprSpaces) {
        self.spaces = known;
    }

    /// The census as it stands, for a caller that keeps folding.
    pub(crate) fn census(&self) -> PayloadCensus {
        self.census.clone()
    }

    /// The most bytes this fold's selector reads of a payload
    /// ([`crate::filter::Filter::payload_bytes_read`]): what a plane that takes
    /// the payloads itself ([`Self::feed_selecting`]) has to be fed at least.
    #[cfg(feature = "dissect")]
    pub(crate) fn judged_payload_bytes(&self) -> usize {
        self.filter.payload_bytes_read()
    }

    /// The census as it stands, read in place by a caller that asks it for rows
    /// and needs no copy to keep.
    #[cfg(feature = "dissect")]
    pub(crate) fn census_so_far(&self) -> &PayloadCensus {
        &self.census
    }

    /// How many rows the plane holds a verdict for: what it keeps that grows
    /// with the messages it has taken.
    pub(crate) fn kept_entries(&self) -> usize {
        self.census.row_verdicts.len()
    }

    /// Give up the verdicts of the rows `keep` says no to: the rows no list
    /// holds any more, which nothing will ask for again.
    pub(crate) fn forget_rows(&mut self, keep: &impl Fn(&RowKey) -> bool) {
        self.census.row_verdicts.retain(keep);
    }

    /// Bytes the plane holds that follow the row count: the verdict it keeps for
    /// every record it judged, which is what the census adds to a handle per row.
    #[cfg(feature = "dissect")]
    pub(crate) fn memory(&self) -> usize {
        self.census.row_verdicts.memory()
            + wz_session_core::heap_account::vec_bytes(&self.census.contradictions)
    }
}

#[cfg(feature = "network-codecs")]
impl crate::ordered_fold::OrderedFold for PayloadFold {
    fn relist(&mut self, moves: &crate::list_moves::ListMoves) {
        let Self {
            census,
            spaces,
            filter: _,
            e2e,
            // The judge's own, handed in for the call that relists and naming
            // the lists as they stand in it already.
            judged: _,
            judge_only: _,
        } = self;
        let PayloadCensus {
            row_verdicts,
            rows: _,
            contradictions: _,
            payloads: _,
            unknown_ids: _,
            descriptors: _,
            retired: _,
            gaps: _,
            selection: _,
            capture_origin_ms: _,
        } = census;
        row_verdicts.relist(moves);
        spaces.relist(moves);
        if let Some(judging) = e2e {
            judging.relist(moves);
        }
    }

    fn let_go(&mut self, list: usize) {
        if let Some(judging) = &mut self.e2e {
            judging.let_go(list);
        }
    }

    fn settle(&mut self) {
        self.census.row_verdicts.settle();
        #[cfg(feature = "dissect")]
        if let Some(judging) = &mut self.e2e {
            judging.settle();
        }
    }

    fn moving_facts(&self) -> crate::filter::MovingFacts {
        self.filter.moving_facts()
    }

    fn regroups(&self) -> bool {
        !self.filter.reads_zid()
    }

    fn reads_tree(&self) -> bool {
        self.filter.reads_tree()
    }

    /// A payload is read against the encoding it declares, from end to end. A
    /// plane that feeds this one through [`Self::feed_selecting`] says for itself
    /// how much of one it takes.
    fn payload_bytes_read(&self) -> usize {
        usize::MAX
    }

    fn feed(
        &mut self,
        flow: &crate::link::FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &crate::node::SessionGrouping,
    ) {
        #[cfg(feature = "dissect")]
        self.feed_selecting(flow, list, packet, frame, message, grouping, None);
        #[cfg(not(feature = "dissect"))]
        self.feed_selecting(flow, list, packet, frame, message, grouping);
    }
}

#[cfg(feature = "network-codecs")]
impl PayloadFold {
    /// [`crate::ordered_fold::OrderedFold::feed`], handing the payloads the
    /// selector picks to `sink` instead of tallying them (see
    /// [`PayloadCensus::observe_frame_selecting`]): the walk a plane that wants
    /// the payloads makes, through the same placement as the census's.
    // Eight: the fold's own seven and the sink.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn feed_selecting(
        &mut self,
        flow: &crate::link::FlowKey,
        list: usize,
        packet: usize,
        frame: &crate::messages::Row<'_>,
        message: Option<&[u8]>,
        grouping: &crate::node::SessionGrouping,
        #[cfg(feature = "dissect")] sink: Option<PayloadSink<'_, '_>>,
    ) {
        self.spaces.enter_flow(grouping.owners(list));
        // R2513 — see `crate::agg::KeyexprSpaces::at_packet`.
        self.spaces.at_packet(packet);
        let judge_only = self.judge_only;
        let judging = match (&mut self.e2e, &self.judged) {
            (Some(judge), _) => Some(if judge_only {
                crate::e2e_plane::E2eReading::JudgeOnly(judge)
            } else {
                crate::e2e_plane::E2eReading::Judge(judge)
            }),
            (None, Some(table)) => Some(crate::e2e_plane::E2eReading::Read(table)),
            (None, None) => None,
        };
        // Placed, so the selector's row terms read this frame's flow and
        // packet: the walk is in capture order and holds both. Holding the
        // transport message's bytes, so a path term reads the `Frame` around a
        // record.
        let ctx = grouping
            .context(list)
            .placed(*flow, Some(packet), frame.produced())
            .holding(message);
        #[cfg(feature = "dissect")]
        self.census.observe_frame_selecting(
            frame,
            &self.filter,
            ctx,
            &mut self.spaces,
            sink,
            judging,
        );
        #[cfg(not(feature = "dissect"))]
        self.census
            .observe_frame_selecting(frame, &self.filter, ctx, &mut self.spaces, judging);
    }
}

// R311y617 -- the census half needs the network codecs to have a record to
// judge, so the fixtures below are gated while the language tests above are not.
// R311y617 -- the fixture builders, `pub(crate)` for the same reason
// `exchange::tests` is: `report::tests` needs a capture that CARRIES declared
// payloads, and a second Put-with-encoding builder there is the copy that
// drifts. The cost is `cfg(test)` visibility widening to the crate
// -> [[feedback_cfg_test_is_a_widener_not_a_gate]].
#[cfg(all(test, feature = "network-codecs"))]
pub(crate) mod tests_support {
    use super::*;
    use crate::exchange::tests as fx;

    /// A `Push` under `keyexpr` carrying `payload` DECLARED as `encoding_id`.
    pub(crate) fn push_declaring(
        keyexpr: &'static str,
        encoding_id: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                // The `E` bit, which the codec's own `Default` does not set
                // because a bare Put carries no encoding. NAMED rather than
                // spelled: this fixture's first draft wrote `0x02` -- the wrong
                // one of the three PUT flags -- and the record stopped decoding
                // rather than merely losing its encoding (R311y617 added
                // `FLAG_Z_PUT_E` on the strength of exactly that).
                header: wz_codecs::lent::MsgPut::default().header
                    | wz_codecs::wire_const::FLAG_Z_PUT_E,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (encoding_id as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A `Push` under `keyexpr` whose Put carries the encoding the caller
    /// describes, or NO encoding field at all.
    ///
    /// `Some((id, schema))` writes the wire word `(id << 1) | has_schema` and the
    /// schema after it, so an id the table lacks and a schema-bearing encoding
    /// are both reachable; `None` clears the `E` bit, which on the wire means the
    /// default (`zenoh/bytes`) and is a different fact from carrying that name.
    /// [`push_declaring`] cannot say either.
    ///
    /// `dissect`, because the field document's tests are what ask for it; a
    /// builder no build of this module's own tests calls is dead code there.
    #[cfg(feature = "dissect")]
    pub(crate) fn push_with_encoding(
        keyexpr: &'static str,
        encoding: Option<(u16, Option<&str>)>,
        payload: &[u8],
    ) -> Vec<u8> {
        push_with_schema_bytes(
            keyexpr,
            encoding.map(|(id, schema)| (id, schema.map(str::as_bytes))),
            payload,
        )
    }

    /// [`push_with_encoding`] with the schema given as bytes, which need not be
    /// UTF-8: upstream accepts any.
    #[cfg(feature = "dissect")]
    pub(crate) fn push_with_schema_bytes(
        keyexpr: &'static str,
        encoding: Option<(u16, Option<&[u8]>)>,
        payload: &[u8],
    ) -> Vec<u8> {
        let (header, encoding) = match encoding {
            Some((id, schema)) => (
                wz_codecs::lent::MsgPut::default().header | wz_codecs::wire_const::FLAG_Z_PUT_E,
                Some(wz_codecs::lent::Encoding {
                    packed_id: (u32::from(id) << 1) | u32::from(schema.is_some()),
                    schema_len: schema.map(|s| s.len() as u64).into(),
                    schema: schema
                        .map(|s| wz_codecs::Bytes::try_from(s).unwrap())
                        .into(),
                }),
            ),
            None => (wz_codecs::lent::MsgPut::default().header, None),
        };
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                header,
                encoding: encoding.into(),
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A `Push` whose payload travels as SLICES, every one of them plain bytes.
    ///
    /// The layout a Put takes when it names shared memory, with no slice that
    /// actually is: a publisher whose ZBuf is partly shared memory and partly not
    /// sends the mixed form, and this is its all-inline case. The payload is a
    /// payload and `payload_decode` has never found it, because the dissector
    /// names the slots `slices`/`bytes` and not `payload`. `dissect` for the
    /// reason [`push_with_encoding`] gives.
    #[cfg(feature = "dissect")]
    pub(crate) fn push_with_raw_slices(
        keyexpr: &'static str,
        encoding_id: u16,
        parts: &[&[u8]],
    ) -> Vec<u8> {
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header
                    | wz_codecs::wire_const::FLAG_Z_PUT_E
                    | wz_codecs::wire_const::FLAG_Z_PUT_Z,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: u32::from(encoding_id) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                slice_count: Some(parts.len() as u32).into(),
                // The marker is the chain's whole content, held by its place.
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 {
                    extensions: Default::default(),
                    slices: wz_codecs::Bounded::new(
                        wz_codecs::BoundedList::try_from_iter(parts.iter().map(|bytes| {
                            wz_codecs::lent::ZbufSlice {
                                kind: u32::from(wz_session_core::put_payload::SLICE_KIND_RAW),
                                len: bytes.len() as u64,
                                bytes: wz_codecs::Bytes::try_from(*bytes).unwrap(),
                            }
                        }))
                        .expect("the slices fit the list"),
                    )
                    .unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R2510 (open-debt item 713) — [`push_declaring`] keyed by an ALIAS rather
    /// than by a literal.
    ///
    /// `push_declaring` writes `sender_space(0, Some(keyexpr))`, which is a
    /// literal every reader resolves with no table at all. That is right for the
    /// encoding assertions it serves and it is exactly wrong for an ordering
    /// question: a literal resolves whatever order the fold walks in, so a
    /// fixture built on it cannot fail. This one names `alias_id` and nothing
    /// else, so the keyexpr on the resulting contradiction is the TABLE's answer.
    ///
    /// ⚠ AND IT CARRIES NO `FLAG_N_N`, which is the difference that matters:
    /// that bit says "the wireexpr carries an inline keyexpr suffix"
    /// (`wz_codecs::wire_const::FLAG_N_N`), so setting it on an alias tells the
    /// decoder to read a suffix that is not there and the record stops decoding
    /// ENTIRELY. Measured here: the first draft copied the flag from
    /// `push_declaring`, whose keyexpr does carry a suffix, and the census read
    /// ZERO payloads. It is the same trap `push_declaring`'s own comment records
    /// about the three PUT flags, on a different header -- which is why the
    /// guard below asserts `payloads() == 1` before it asserts anything about a
    /// keyexpr: an undecodable fixture would otherwise read as an unresolved one.
    pub(crate) fn push_declaring_aliased(
        alias_id: wz_session_core::wire_id::ExprId,
        encoding_id: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        wz_codecs::lent::Push {
            keyexpr: fx::sender_space(alias_id, None),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header
                    | wz_codecs::wire_const::FLAG_Z_PUT_E,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (encoding_id as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R311y622 (§1.1s) — a `Response` carrying an `Err` whose payload is
    /// DECLARED as `encoding_id`.
    ///
    /// The sibling of [`push_declaring`] on the other half of the plane's
    /// reach. `exchange::tests::response_err` exists and is deliberately not
    /// reused: it carries no encoding, and an error body with no declaration is
    /// the one shape this plane could never have a finding about.
    pub(crate) fn err_declaring(
        keyexpr: &'static str,
        encoding_id: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        wz_codecs::lent::Response {
            header: wz_codecs::lent::Response::default().header | wz_codecs::wire_const::FLAG_N_N,
            request_id: 7,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::ResponseVariant::CodecZenohErr(wz_codecs::lent::Err {
                header: wz_codecs::lent::Err::default().header
                    | wz_codecs::wire_const::FLAG_Z_ERR_E,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (encoding_id as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                payload_len: payload.len() as u64,
                payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R311y622 (§1.1o) — a `Push` whose payload slot holds an SHM DESCRIPTOR:
    /// the body ext chain carries `zextunit!(0x2, true)`.
    ///
    /// The bytes handed in are deliberately NOT the declared type, because that
    /// is the shape that made the plane dangerous: judged as data they
    /// contradict the declaration, and the finding names a publisher that did
    /// nothing wrong.
    pub(crate) fn push_with_shm_descriptor(
        keyexpr: &'static str,
        encoding_id: u16,
        descriptor: &[u8],
    ) -> Vec<u8> {
        // The marker makes the payload SLICED, which is how a descriptor reaches
        // the wire: one slice of kind SHM_PTR whose bytes are the descriptor, and
        // no inline pair. The arm holds the marker by its place, the chain's
        // whole content here.
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header
                    | wz_codecs::wire_const::FLAG_Z_PUT_E
                    | wz_codecs::wire_const::FLAG_Z_PUT_Z,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (encoding_id as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                slice_count: Some(1).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::Has0x12 {
                    extensions: Default::default(),
                    slices: wz_codecs::Bounded::new(
                        wz_codecs::BoundedList::try_from_iter(core::iter::once(
                            wz_codecs::lent::ZbufSlice {
                                kind: u32::from(wz_session_core::put_payload::SLICE_KIND_SHM_PTR),
                                len: descriptor.len() as u64,
                                bytes: wz_codecs::Bytes::try_from(descriptor).unwrap(),
                            },
                        ))
                        .expect("one slice"),
                    )
                    .unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R311y622 (§1.1o) — THE DISCRIMINATOR'S fixture: an `Err` whose body ext
    /// shares the SHM marker's 4-BIT ID FIELD and is a DIFFERENT extension, told
    /// apart by its encoding bits exactly as zenoh tells `QoS` from `QoSLink`.
    ///
    /// A ZBuf at id `0x2` with no mandatory bit. Nothing in this fixture is an
    /// SHM descriptor, and a matcher that read the id column alone would call
    /// it one — silencing a payload this plane could have judged, which is the
    /// R311y505 defect pointed the other way.
    ///
    /// It is an `Err` and not a `Put` since the Put's payload layout became a
    /// function of its chain: a Put picks sliced or inline by the 4-bit id of
    /// its extensions, exactly as upstream's decoder does
    /// (`commons/zenoh-codec/src/zenoh/put.rs` @ `match iext::eid(ext) {`), so a
    /// Put cannot carry a different extension at that id. The `Err` carrier has
    /// no such gate, and there the identity rule is still the whole question.
    pub(crate) fn err_with_foreign_body_ext(
        keyexpr: &'static str,
        encoding_id: u16,
        payload: &[u8],
    ) -> Vec<u8> {
        let foreign = wz_codecs::lent::ExtEntry {
            header: wz_session_core::ext_header::body_ext_id::SHM
                | wz_session_core::ext_header::EXT_ENC_ZBUF,
            body: wz_codecs::lent::ExtEntryVariant::CodecZenohExtZbuf(wz_codecs::lent::ExtZbuf {
                value_len: 1,
                value: wz_codecs::Bytes::try_from(&[0xABu8] as &[u8]).unwrap(),
            }),
        };
        wz_codecs::lent::Response {
            header: wz_codecs::lent::Response::default().header | wz_codecs::wire_const::FLAG_N_N,
            request_id: 7,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::ResponseVariant::CodecZenohErr(wz_codecs::lent::Err {
                header: wz_codecs::lent::Err::default().header
                    | wz_codecs::wire_const::FLAG_Z_ERR_E
                    | wz_codecs::wire_const::FLAG_Z_ERR_Z,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (encoding_id as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                extensions: Some(
                    wz_codecs::Bounded::new(
                        wz_codecs::BoundedList::try_from_iter(core::iter::once(foreign))
                            .expect("one entry"),
                    )
                    .unwrap(),
                )
                .into(),
                payload_len: payload.len() as u64,
                payload: wz_codecs::Bytes::try_from(payload).unwrap(),
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// A dissection carrying one A-to-B `Push` per entry.
    pub(crate) fn dissect_pushes(records: &[(&'static str, u16, Vec<u8>)]) -> crate::Dissection {
        let stamped: Vec<(bool, Option<u64>, Vec<u8>)> = records
            .iter()
            .map(|(k, id, p)| (true, Some(1), push_declaring(k, *id, p)))
            .collect();
        fx::dissect(&stamped)
    }
}

/// R311y699 ([REDACTED-REQ]) — a payload format this crate does not know, decoded by
/// somebody who does, selected BY KEY EXPRESSION.
///
/// # Why the mapping is the requirement and the format is the example
///
/// The requirement reads "decode a user-defined format (nanopb / e2e) by key
/// expression mapping". The format list is parenthetical and the deployments
/// differ; what is not optional is that the SELECTION is by keyexpr, because a
/// capture carries many topics and one payload shape per topic is the only
/// thing that makes a schema-less decoder safe to apply at all. A decoder run
/// over the wrong topic does not fail — it produces fields.
///
/// So this crate owns the MAP, and the seam stays open: a consumer with a
/// proprietary format implements [`formats::PayloadFormat`] and never patches
/// a binary here.
///
/// # R311y856 — and the BUILT-IN moved here, which reverses half of a rule
///
/// This doc used to end "so this crate owns the map and never a format",
/// arguing that a decoder is exactly the kind of thing that grows a third-party
/// dependency an MCU profile cannot carry. The rule is right and it did not
/// cover the decoder it was excluding: `formats::Protobuf` is a schemaless walk
/// over base-128 varints written by hand, and it takes NO dependency at all.
///
/// What the misplacement cost was measured by `analysis_surface_parity.py`. The
/// built-ins sat in `wz-analyze`, the command line, so the C ABI -- the surface
/// a program LINKS -- could not decode a payload at all, and the seam it was
/// told to reach (`FormatMap`) was public with nothing on that side able to
/// take one. Moving the decoder beside the map is what R311y851 did for the
/// census emit, for the same reason and in the same words: one implementation
/// beside the type, and neither consumer owning it.
///
/// It is UNGATED, deliberately. A `dissect`-gated built-in would be the tidier
/// dependency story and would move these tests into a lane that `cargo test -p
/// wz-capture` does not run, which is this workspace's most-paid-for failure
/// shape -- and it would buy nothing an MCU build does not already get from the
/// linker dropping a decoder no call site names.
pub mod formats {
    use alloc::borrow::ToOwned;
    use alloc::string::String;
    use alloc::vec::Vec;

    use crate::payload_run::PayloadRun;
    use crate::rule_list::RuleList;
    use crate::value_limit::{ValueLimit, ValueSize};

    /// One field a format decoder recovered, with the bytes it came from.
    ///
    /// The span is relative to the PAYLOAD, not to the message: a decoder is
    /// handed a payload slice and knows nothing about where that slice sat. The
    /// caller that sliced it is the one that can add its base, and it is the
    /// only one that can — the same rule R311y677 settled for the field layer's
    /// three coordinate spaces.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct PayloadField {
        /// A path a reader can key on, e.g. `1` or `3.2` for a nested field.
        pub path: String,
        /// R311y720 (PF4) — the DECLARED name for this path, where a
        /// deployment gave one.
        ///
        /// `None` as a decoder of the WIRE returns it, and that is the
        /// invariant worth stating: protobuf's wire format carries no names, so
        /// such a decoder filling this in would be inventing one. A decoder
        /// that read a SCHEMA ([`crate::proto_decode`]) returns the schema's
        /// name, which is not invented. A declaration
        /// ([`FormatMap::field_name`]) is applied afterwards and wins over
        /// either.
        pub name: Option<String>,
        /// What the decoder made of it, rendered.
        pub value: String,
        /// First byte of the field, within the payload.
        pub start: usize,
        /// One past the last.
        pub end: usize,
        /// The field AS ITS TYPE READS IT, from a decoder that knows the type:
        /// one reading by a schema ([`crate::proto_decode`]), a described
        /// record (a `#name=layout` definition), or a format whose wire says
        /// each value's kind (JSON, CBOR, text). `None` from a walk that knows
        /// only the wire and not what it holds (protobuf without a schema).
        ///
        /// Beside `value` and not in place of it, so `value` keeps one meaning
        /// in every row of every document: the text a person reads. A
        /// consumer that plots or compares a field reads this, and never parses
        /// `value` to get a number back -- a second reader of the display
        /// grammar, wrong exactly where the wire hides the type (a `sint32`, a
        /// `double`, a packed run).
        pub typed: Option<TypedValue>,
        /// How long a string or byte string is whole, and whether `value` and
        /// `typed` hold less of it than that: from a decoder given a limit
        /// ([`PayloadFormat::decode_within`]). `None` without a limit, and for
        /// a value that is neither.
        pub size: Option<ValueSize>,
    }

    /// What a decoder that knows a field's type made of it.
    ///
    /// Every member is `None` where it does not apply, so a document writes the
    /// same keys for every field: a nested message has a type and no value (its
    /// fields are the rows below it), and a field the schema does not know has
    /// neither.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct TypedValue {
        /// The type as the schema writes it: a scalar keyword (`sint32`), an
        /// enum's or a message's full name, `map<K, V>` for a map entry, or a
        /// described record's type spelling (`u16le`). `None` for a field the
        /// schema does not know.
        pub ty: Option<String>,
        /// The value as JSON text, in protobuf's JSON mapping
        /// ([`crate::proto_decode_json`]): a number (in a string past 2^53 - 1),
        /// `"NaN"` and the two infinities, `true` / `false`, a string, standard
        /// base64 for bytes, and an enum value's name (its number when the enum
        /// names none). `None` for a message, a map entry, and a field the
        /// schema does not know.
        ///
        /// JSON text and not a number type, so this record stays `Eq` and the
        /// one rendering of a decoded value ([`crate::proto_decode_json`]) is
        /// the one every document writes.
        pub json: Option<String>,
        /// An enum value's number, beside its name in `json`. `None` for
        /// anything but an enum.
        pub enum_number: Option<i32>,
    }

    /// Why a payload did not decode.
    ///
    /// Three answers and not one, because a reader acts differently on each: a
    /// format that says "these are not my bytes" is a mapping question, a
    /// truncation is a capture question, and a malformed field is a sender
    /// question.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum PayloadFormatError {
        /// The bytes ran out mid-field, at this offset.
        Truncated(usize),
        /// A field this decoder could not read, and why.
        Malformed { at: usize, why: String },
        /// These bytes are not this format at all. Distinct from a malformed
        /// field: it means the MAPPING is wrong, not the traffic.
        NotThisFormat,
        /// The payload could not be read again from where it stood: a fact about
        /// what the capture holds, and none about these bytes.
        NotHeld,
    }

    impl core::fmt::Display for PayloadFormatError {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match self {
                Self::Truncated(at) => write!(f, "the payload ends inside a field at byte {at}"),
                Self::Malformed { at, why } => write!(f, "byte {at}: {why}"),
                Self::NotThisFormat => {
                    write!(f, "these bytes are not this format -- check the mapping")
                }
                Self::NotHeld => write!(f, "the capture no longer holds all of the payload"),
            }
        }
    }

    /// The field paths a deployment's declarations say hold a MESSAGE: those it
    /// names a field under.
    ///
    /// A declaration `demo/**:7.5=x_cm` says that field 7 holds a field 5, which
    /// only a message (or a map's entry) does, and the declarations
    /// [`crate::proto_schema::declarations_from_proto`] writes for a message
    /// field are exactly such lines. It is the one thing about a field's TYPE
    /// the declaration text carries, and it is the thing a schema-less reader
    /// cannot tell from the bytes: see [`PayloadFormat::decode_declared`].
    pub struct MessagePaths<'m> {
        holds_a_message: &'m dyn Fn(&str) -> bool,
    }

    impl<'m> MessagePaths<'m> {
        /// The paths for which `holds_a_message` answers `true`.
        pub fn new(holds_a_message: &'m dyn Fn(&str) -> bool) -> Self {
            Self { holds_a_message }
        }

        /// No path is declared to hold a message.
        pub fn none() -> MessagePaths<'static> {
            MessagePaths {
                holds_a_message: &|_| false,
            }
        }

        /// Whether the declarations name a field under `path`.
        pub fn contains(&self, path: &str) -> bool {
            (self.holds_a_message)(path)
        }
    }

    /// A decoder for one payload format.
    ///
    /// R311y856 — the built-in ones are [`Protobuf`] and live here, beside the
    /// map, so both consumption surfaces reach them (see the module doc). The
    /// trait stays public for the reason it always was: a consumer with a
    /// proprietary format implements this and never patches a binary here.
    pub trait PayloadFormat {
        /// The name a reader types on the command line.
        fn name(&self) -> &str;
        /// Decode `payload`, or say why not.
        fn decode(&self, payload: &[u8]) -> Result<Vec<PayloadField>, PayloadFormatError>;

        /// Decode `payload` knowing which paths the declarations say hold a
        /// message ([`MessagePaths`]).
        ///
        /// A format whose wire format already says what a value is has no use
        /// for that, which is what the default states: it is [`Self::decode`].
        /// [`Protobuf`] does: a string and a nested message are both wire type
        /// 2, and a message whose bytes happen to be printable reads as text
        /// unless something says it is a message. A default rather than a
        /// required method for the reason [`Self::encodings`] gives.
        fn decode_declared(
            &self,
            payload: &[u8],
            messages: &MessagePaths<'_>,
        ) -> Result<Vec<PayloadField>, PayloadFormatError> {
            let _ = messages;
            self.decode(payload)
        }

        /// [`Self::decode_declared`], keeping at most `limit` of each string and
        /// byte string and saying each one's size ([`PayloadField::size`]).
        ///
        /// Every format this crate ships reads under the limit
        /// ([`crate::value_limit`]). The default reads each value whole and
        /// says no size, which is a truthful answer from a format written
        /// before there was a limit: its rows carry nothing that calls a value
        /// cut. A default for the reason [`Self::encodings`] gives.
        fn decode_within(
            &self,
            payload: &[u8],
            messages: &MessagePaths<'_>,
            limit: ValueLimit,
        ) -> Result<Vec<PayloadField>, PayloadFormatError> {
            let _ = limit;
            self.decode_declared(payload, messages)
        }

        /// [`Self::decode_within`] of a payload read where it stands
        /// ([`PayloadRun`]), which a format that steps over a value reads no
        /// further than it goes.
        ///
        /// By default the payload is put together and read whole, which is what a
        /// format has to do whose reading goes over every byte.
        fn decode_run(
            &self,
            payload: &PayloadRun<'_>,
            messages: &MessagePaths<'_>,
            limit: ValueLimit,
        ) -> Result<Vec<PayloadField>, PayloadFormatError> {
            payload
                .with_whole(|whole| self.decode_within(whole, messages, limit))
                .ok_or(PayloadFormatError::NotHeld)?
        }

        /// R311y873 — the ENCODINGS this format is for, by their table name in
        /// [`wz_codecs::encoding_ids::ENCODING_ID_TO_STR`], or `None` when this
        /// format declines to say.
        ///
        /// # Why a format is asked at all
        ///
        /// A rule is keyed on a key expression and an encoding travels on the
        /// SAMPLE, so one keyexpr legitimately carries two of them. Without
        /// this, `payload_decode::decode_payload` walked a JSON body
        /// with a varint reader because a rule said `demo/**=protobuf` — and
        /// what came back blamed the bytes, which were exactly what their
        /// publisher said they were.
        ///
        /// # Why NAMES and not ids
        ///
        /// `shape_of` settled this for the plane above: derived from the
        /// table name rather than from a second list of ids, so an entry added
        /// upstream lands correctly without an edit here.
        ///
        /// # Why a default, and what declining means
        ///
        /// This trait is an extension point a consumer implements for a
        /// proprietary format without patching this crate, so a required method
        /// would break every such implementation on a version bump. `None` is
        /// therefore the behaviour that was there before: the format is applied
        /// to whatever the rule covers. It is an opt-out that is stated rather
        /// than one taken by omission — a format that names its encodings is
        /// asking to be protected from a mapping that contradicts the wire.
        fn encodings(&self) -> Option<&[&str]> {
            None
        }

        /// The BODY SCHEMA the rule that installed this format names
        /// (`protobuf@pkg.Pose`, `demo-a@pkg.Pose`), and whether the payload is
        /// read by it, or `None` for a format no schema is named for.
        ///
        /// What a row reports as `schema` and `typed`, so a consumer can tell a
        /// field read by its type from one walked by the wire without testing
        /// every field. A default for the reason [`Self::encodings`] gives.
        fn body_schema(&self) -> Option<BodySchema<'_>> {
            None
        }

        /// Whether the fields this format returns carry their TYPE
        /// ([`PayloadField::typed`]): a described record does, a schema that
        /// was read does, a walk of the wire does not.
        ///
        /// Asked of the format and not read off the fields, because a message
        /// with no fields is still a typed reading. The default is the answer
        /// for the body schema, where there is one, and `false` otherwise; a
        /// format that knows its types without a schema says so.
        fn reads_types(&self) -> bool {
            self.body_schema().is_some_and(|schema| schema.read)
        }

        /// The type hash of the body schema, in the spelling of the type system
        /// it belongs to, or `None` where it has none or none is computed:
        /// the `RIHS01_<hex>` of a `cdr` rule's ROS type. What a row reports as
        /// `type_hash`, beside `schema`, so a consumer compares it with the
        /// hash a publisher's key carries. A default for the reason
        /// [`Self::encodings`] gives.
        fn type_hash(&self) -> Option<&str> {
            None
        }
    }

    /// The body schema a rule names. See [`PayloadFormat::body_schema`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct BodySchema<'s> {
        /// The message's full name, package included, as the rule wrote it.
        pub message: &'s str,
        /// `true` when the declarations carry a schema file that defines it, so
        /// the payload is read by its types; `false` when the name is only
        /// carried.
        pub read: bool,
    }

    /// Why a mapping rule was refused.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum FormatMapError {
        /// The pattern carries a wildcard and this build's keyexpr matcher has
        /// none.
        ///
        /// REFUSED rather than matched literally, which is the rule
        /// [`crate::filter`] settled for the same matcher and the same reason:
        /// with the wildcard features off a `**` token degrades to a literal
        /// chunk, so `demo/**` quietly stops matching `demo/a`. For a filter
        /// that silently empties an answer; here it would silently leave a
        /// payload undecoded while the reader believes their rule is live.
        WildcardUnsupported(String),
        /// The pattern is not a key expression, and the first place it stops
        /// being one.
        ///
        /// The judgement is [`wz_session_core::keyexpr_canon::validate_keyexpr`],
        /// the validator the C drop-in's `z_view_keyexpr_from_str` asks as well.
        /// This variant used to carry the pattern alone because the check behind
        /// it refused an empty pattern and a leading or trailing `/` and nothing
        /// else, so it had no place to name; `demo//pose`, `a?b`, `**x`, `a*b`,
        /// `demo/**/**` and `demo/$*/pose` all installed here and are refused by
        /// the constructor that every other consumer of a key expression uses.
        NotAKeyexpr(String, wz_session_core::keyexpr_canon::KeyexprRefusal),
        /// The KEY of a declaration carries a `:` or an `=` that is not quoted,
        /// so the line does not say which of its separators it means.
        ///
        /// The reader splits a line at the LAST unquoted `=` and then the last
        /// unquoted `:`, so `a:b:c=x` is the name `x` for path `c` under the
        /// topic `a:b` -- or it was meant as a rule about `a:b:c`, or a name for
        /// path `b:c` under `a`. The dialect's writer quotes every reserved
        /// character in every field (`escape_field`), so a line that leaves one
        /// bare in the key was not written by it, and a reader who guessed would
        /// do what R311y923 recorded: install a declaration that means something
        /// other than what its author typed, silently. `demo/temp\:c=protobuf`
        /// is the rule about `demo/temp:c`, and says so.
        ///
        /// Only the KEY is held to it. A path or a name carrying a bare `:` is
        /// not ambiguous -- the last `:` of the scope has already been taken as
        /// the one that separates them.
        UnquotedSeparator {
            /// The key as the line wrote it, quotes and all.
            key: String,
            /// The byte offset of the bare separator within `key`.
            offset: usize,
            /// Which separator.
            separator: char,
        },
        /// R311y720 (PF4) — a field-name declaration with an empty path or an
        /// empty name.
        ///
        /// Refused rather than stored: a declaration naming nothing, or naming
        /// a field the empty string, would render as a blank beside a field
        /// number and read as "this reader knows the name and it is nothing".
        EmptyFieldName(String),
        /// R311y856 — the line is not a declaration in either spelling.
        ///
        /// Carried as a variant of its own rather than reported as an empty
        /// pattern, because the two send a reader to different places: an empty
        /// pattern is a declaration with a hole in it, and this is text that is
        /// not a declaration at all.
        NotADeclaration(String),
        /// R311y856 — a format name this build carries no decoder for.
        ///
        /// The refusal `--payload-format` has made since R311y699, moved onto
        /// the map so that EVERY surface makes it. A fallback to "render the
        /// bytes" would leave a reader who typed `protobufff` believing their
        /// rule was live.
        ///
        /// R2114 (open-debt item 237) — it carries the names that WERE
        /// available, because that set is no longer a constant: it is what this
        /// build ships plus what this run described, and a message naming only
        /// the first half would tell a deployment its own format does not exist.
        NoSuchFormat(String, Vec<String>),
        /// R2114 (open-debt item 237) — a definition of a name already taken,
        /// by a built-in or by an earlier definition.
        FormatNameTaken(String),
        /// R2114 (open-debt item 237) — a definition whose LAYOUT could not be
        /// read, with the reason from the layout grammar.
        BadLayout(String, crate::payload_described::LayoutError),
        /// A definition whose value is an end-to-end profile description
        /// (`#name={...}`) that could not be read, with the place in it.
        BadE2eProfile(String, crate::e2e_profile::DocError),
        /// A definition whose value is a segment profile description
        /// (`#name={"name":..,"segments":{..}}`) that could not be read, with
        /// the place in it.
        BadSegmentProfile(String, crate::e2e_profile::DocError),
        /// A definition whose value is a transfer protocol
        /// (`#name={"name":..,"transfer":{..}}`) that could not be read, with
        /// the place in it.
        BadTransferProtocol(String, crate::e2e_profile::DocError),
        /// A definition whose value is a key table
        /// (`#name={"name":..,"keys":{..}}`) that could not be read, with the
        /// place in it.
        BadKeyTable(String, crate::e2e_profile::DocError),
        /// A rule whose format token names a transfer protocol or a key table
        /// and cannot be read as a channel of one, or whose pattern the channel
        /// cannot be told on: the token, and why.
        BadTransferChannel(String, String),
        /// A description (an end-to-end or segment profile, a transfer protocol
        /// or a key table) declared under one name that names itself another.
        ProfileNamedElsewhere {
            /// The name the `#name=` line gave.
            declared: String,
            /// The name the description gave itself.
            described: String,
        },
        /// A rule whose format token names a body schema that is not a message
        /// name (`profile@pkg.Message`), that the declared schema files do not
        /// define, or that follows a format no schema is read by.
        BadBodySchema(String, crate::e2e_rule::SchemaRefusal),
        /// A schema file line (`#@<file>=<text>`) whose text is not one JSON
        /// string, or a second file under a name already declared.
        BadSchemaFile(String, String),
        /// The declared schema files, read together for the rule whose token is
        /// carried, were refused by the schema reader: its diagnostic, with the
        /// file, line and column where there is one.
        ///
        /// Boxed: the diagnostic is the largest thing this enum would carry
        /// inline, and every declaration call returns this type, so it would
        /// set the size of every `Result` for one rare refusal.
        SchemaRefused(
            String,
            alloc::boxed::Box<crate::proto_schema::ProtoDiagnostic>,
        ),
        /// A key binding (`#%<id>=<keyexpr>`) of the id `0`, carried with the
        /// key it named. The wire's id `0` names no table, so a reference
        /// written with it is never looked up and the binding could not apply.
        KeyIdZero(String),
        /// A second key binding of an id already bound. A reference to it would
        /// read as either key, so the second is refused rather than either
        /// winning.
        KeyIdBound(u64),
    }

    impl core::fmt::Display for FormatMapError {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            match self {
                Self::EmptyFieldName(p) => write!(
                    f,
                    "the field-name declaration for `{p}` has an empty path or \
                     an empty name"
                ),
                Self::WildcardUnsupported(p) => write!(
                    f,
                    "this build's keyexpr matcher has no wildcards, so the \
                     pattern `{p}` cannot be answered (feature `filter-wildcards`)"
                ),
                Self::NotAKeyexpr(p, why) => write!(f, "`{p}` is not a key expression: {why}"),
                Self::UnquotedSeparator {
                    key,
                    offset,
                    separator,
                } => write!(
                    f,
                    "the key `{key}` carries a `{separator}` at byte {offset} that is not \
                     quoted, so the line does not say whether it separates the key from \
                     the rest or belongs to it -- write `\\{separator}` for a key that \
                     contains one"
                ),
                Self::NotADeclaration(line) => write!(
                    f,
                    "`{line}` is not a declaration -- expected \
                     `<keyexpr>=<format>`, `<keyexpr>:<path>=<name>`, \
                     `#<format>=<layout>` or `#@<file>=\"<schema text>\"`"
                ),
                Self::NoSuchFormat(name, available) => write!(
                    f,
                    "no decoder is named `{name}` (available: {})",
                    available.join(", ")
                ),
                Self::FormatNameTaken(name) => write!(
                    f,
                    "`{name}` is already a format name here, so a definition of \
                     it would change what every rule using that name means"
                ),
                Self::BadLayout(name, why) => {
                    write!(
                        f,
                        "the layout described for `{name}` is not readable: {why}"
                    )
                }
                Self::BadE2eProfile(name, why) => {
                    write!(
                        f,
                        "the end-to-end profile described for `{name}` is not readable: {why}"
                    )
                }
                Self::BadSegmentProfile(name, why) => {
                    write!(
                        f,
                        "the segment profile described for `{name}` is not readable: {why}"
                    )
                }
                Self::BadTransferProtocol(name, why) => {
                    write!(
                        f,
                        "the transfer protocol described for `{name}` is not readable: {why}"
                    )
                }
                Self::BadKeyTable(name, why) => {
                    write!(
                        f,
                        "the key table described for `{name}` is not readable: {why}"
                    )
                }
                Self::BadTransferChannel(token, why) => {
                    write!(f, "the transfer channel `{token}` is refused: {why}")
                }
                Self::ProfileNamedElsewhere {
                    declared,
                    described,
                } => write!(
                    f,
                    "the profile is declared as `{declared}` and its description names \
                     itself `{described}`: one profile has one name, so make them the same"
                ),
                Self::BadBodySchema(token, why) => {
                    write!(f, "the body schema in `{token}` is refused: {why}")
                }
                Self::BadSchemaFile(name, why) => {
                    write!(f, "the schema file `{name}` is refused: {why}")
                }
                Self::SchemaRefused(token, why) => write!(
                    f,
                    "the declared schema files cannot be read for `{token}`: {why}"
                ),
                Self::KeyIdZero(keyexpr) => write!(
                    f,
                    "the key id 0 cannot be bound (to `{keyexpr}`): a reference written with \
                     id 0 names no table and is never looked up"
                ),
                Self::KeyIdBound(id) => write!(
                    f,
                    "the key id {id} is already bound: a reference to it would read as either \
                     key, so bind each id once"
                ),
            }
        }
    }

    impl FormatMapError {
        /// The pattern and the place it stopped being a key expression, for the
        /// refusal that has one, so a surface renders `chunk`, `offset` and
        /// `reason` from the validator's own answer instead of reading them out
        /// of [`core::fmt::Display`].
        pub fn keyexpr_refusal(
            &self,
        ) -> Option<(&str, &wz_session_core::keyexpr_canon::KeyexprRefusal)> {
            match self {
                Self::NotAKeyexpr(pattern, why) => Some((pattern, why)),
                _ => None,
            }
        }
    }

    /// Which format decodes the payloads of which key expressions.
    ///
    /// Rules are tried IN INSERTION ORDER and the first match wins, so a
    /// reader can put a specific topic ahead of a wildcard covering its
    /// subtree. Stated because the alternative — longest-pattern-wins — is the
    /// other reasonable rule and a reader must not have to guess which one this
    /// is.
    /// R2114 (open-debt item 237) — what a rule points AT.
    ///
    /// A format this build ships is borrowed for `'a` (they are all
    /// `&'static`); one the deployment DESCRIBED is owned by the map, because
    /// it did not exist until a line of text was read. An index and not a
    /// reference: a map holding a reference into its own `Vec` is
    /// self-referential, and the index keeps every rule the same size.
    enum RuleTarget<'a> {
        Builtin(&'a dyn PayloadFormat),
        Described(usize),
        /// An end-to-end protection profile bound to the rule, with the body
        /// schema the rule names. Owned by the map like a described format, for
        /// the same reason, and an index for the same one.
        E2e(usize),
        /// `protobuf` with a body schema (`protobuf@pkg.Pose`), owned by the
        /// map for the reason a profile rule's format is.
        Schema(usize),
        /// `cdr` with the ROS type the rule names (`cdr@pkg/msg/Type`), owned
        /// by the map for the reason a profile rule's format is.
        Cdr(usize),
        /// An ENCODING RULE (`<keyexpr>=encoding`): the built-in a sample is
        /// read with is the one its declared encoding names. It never competes
        /// with the other rules for a key: it is consulted only for a key no
        /// other rule covers, whatever the order the two were declared in, so a
        /// key rule always wins ([`FormatMap::encoding_rule_for`]).
        Encoding,
    }

    /// One `.proto` file a deployment declared with `#@<file>="<text>"`.
    struct SchemaFileDef {
        /// The name other files import it by.
        name: String,
        /// The value as the line wrote it, so the declaration reads back byte
        /// for byte as it was typed.
        written: String,
        /// The file's text, the JSON string read.
        text: String,
    }

    /// One end-to-end profile a deployment registered with `#name={...}`.
    struct E2eProfileDef {
        /// The name rules refer to it by.
        name: String,
        /// The description as the line wrote it, so the declaration reads back
        /// byte for byte as it was typed.
        text: String,
        profile: alloc::rc::Rc<crate::e2e_profile::Profile>,
    }

    /// One segment profile a deployment registered with
    /// `#name={"name":..,"segments":{..}}` ([`crate::segment_profile`]).
    struct SegmentProfileDef {
        /// The name segment rules refer to it by.
        name: String,
        /// The description as the line wrote it, so the declaration reads back
        /// byte for byte as it was typed.
        text: String,
        profile: crate::segment_profile::SegmentProfile,
    }

    /// One transfer protocol a deployment registered with
    /// `#name={"name":..,"transfer":{..}}` ([`crate::transfer_protocol`]).
    struct TransferProtocolDef {
        /// The description as the line wrote it.
        text: String,
        protocol: alloc::sync::Arc<crate::transfer_protocol::TransferProtocol>,
    }

    /// One key table a deployment registered with
    /// `#name={"name":..,"keys":{..}}`.
    struct KeyTableDef {
        /// The description as the line wrote it.
        text: String,
        table: alloc::sync::Arc<wz_app_frame::key_table::KeyTable>,
    }

    /// What a key is bound to by a TRANSFER rule (`pattern=protocol@channel`):
    /// one channel of a transfer protocol, and the keys its targets name.
    #[derive(Debug, Clone)]
    pub struct TransferBinding {
        /// Which of the declared protocols it is, which tells the transfers of
        /// two protocols apart.
        pub protocol_at: usize,
        /// The protocol.
        pub protocol: alloc::sync::Arc<crate::transfer_protocol::TransferProtocol>,
        /// The channel, as it stands in the protocol's channels.
        pub channel: usize,
        /// The table the protocol's targets are read by, when it states any.
        pub keys: Option<alloc::sync::Arc<wz_app_frame::key_table::KeyTable>>,
    }

    impl TransferBinding {
        /// What the protocol calls `value` in `role`: a result or a reason by
        /// its name, a target by its key.
        pub fn called(&self, role: crate::transfer_protocol::Role, value: u64) -> Option<&str> {
            use crate::transfer_protocol::{result_called, Role};
            match role {
                Role::Result => result_called(self.protocol.results(), value),
                Role::Reason => self.protocol.reasons().called(value),
                Role::Target => self.keys.as_ref()?.key(value),
                _ => None,
            }
        }

        /// How the rule's format token is written.
        fn token(&self) -> String {
            alloc::format!(
                "{}{}{}",
                self.protocol.name(),
                crate::e2e_rule::SCHEMA_MARK,
                self.protocol.channel_name(self.channel)
            )
        }
    }

    /// What [`FormatMap::transfer_for`] found.
    pub struct TransferRuleMatch<'m> {
        /// The handle, for a ledger of what was used.
        pub id: DeclarationId,
        /// Which transfer rule it was. Its `index` counts the TRANSFER rules,
        /// in the order they were declared.
        pub rule: MatchedRule,
        /// What it binds the key to.
        pub binding: &'m TransferBinding,
    }

    /// What [`FormatMap::segment_for`] found: the segment rule that covers a
    /// key, the handle the run's ledger records, and the profile it names.
    pub struct SegmentRuleMatch<'m> {
        /// The handle, for a ledger of what was used.
        pub id: DeclarationId,
        /// Which segment rule it was. Its `index` counts the SEGMENT rules, in
        /// the order they were declared, because they are a list of their own:
        /// see [`FormatMap::segment_for`].
        pub rule: MatchedRule,
        /// The profile the rule names.
        pub profile: &'m crate::segment_profile::SegmentProfile,
    }

    /// Which key a payload a segment rule may cover was published on.
    #[derive(Debug, Clone, Copy)]
    pub enum SegmentKey<'k> {
        /// The resolved key expression.
        Resolved(&'k str),
        /// A reference the capture cannot resolve. Only a rule whose pattern is
        /// `**` covers it: that pattern covers every key, so it covers this one
        /// whatever it turns out to be, and any other pattern cannot be tested
        /// against a key nobody knows.
        Unresolved,
    }

    /// The position of the first of the segment rules `rules` that covers
    /// `key` (see [`SegmentKey`]), for [`FormatMap::segment_for`] and its owned
    /// copy alike.
    pub(crate) fn first_segment_covering<T>(
        rules: &RuleList<T>,
        key: SegmentKey<'_>,
    ) -> Option<usize> {
        match key {
            SegmentKey::Resolved(keyexpr) => rules.first_covering(keyexpr, |_| true),
            SegmentKey::Unresolved => rules.first_spelled("**"),
        }
    }

    #[derive(Default)]
    pub struct FormatMap<'a> {
        rules: RuleList<RuleTarget<'a>>,
        /// R311y720 (PF4) — declared field names: (keyexpr pattern, field
        /// path, name). See [`FormatMap::name_field`] for why they are
        /// declared rather than derived.
        names: crate::payload_names::FieldNames,
        /// R2114 (open-debt item 237) — the formats this run DESCRIBED, owned
        /// here because nothing else outlives them.
        described: Vec<crate::payload_described::DescribedFormat>,
        /// The end-to-end profiles this run registered, owned here for the
        /// reason `described` is.
        e2e_profiles: Vec<E2eProfileDef>,
        /// The rules whose target is a profile: (index into `e2e_profiles`, the
        /// bound format). One entry per RULE, because two rules may name one
        /// profile with different body schemas.
        e2e_rules: Vec<(usize, crate::e2e_rule::E2eFormat)>,
        /// The `.proto` files this run declared, in the order of the text.
        schema_files: Vec<SchemaFileDef>,
        /// Those files read together, once, by the first rule that names a
        /// message in them; dropped when a file is declared after it, so a rule
        /// installed later reads every file. Rules hold their own handle, so a
        /// rule installed earlier keeps the set it was resolved against.
        schema_set: Option<alloc::rc::Rc<crate::proto_decode::SchemaSet>>,
        /// The `protobuf@pkg.Msg` rules' formats, one per rule.
        schema_rules: Vec<crate::payload_typed::SchemaProtobuf>,
        /// The declared ROS definition files read together, once, by the first
        /// `cdr@` rule, and dropped when a file is declared after it, as
        /// `schema_set` is.
        ros_set: Option<alloc::rc::Rc<crate::ros_msg::TypeSet>>,
        /// The `cdr@pkg/msg/Type` rules' formats, one per rule.
        cdr_rules: Vec<CdrFormat>,
        /// The segment profiles this run registered, owned here for the reason
        /// `described` is.
        segment_profiles: Vec<SegmentProfileDef>,
        /// The SEGMENT rules: (pattern, index into `segment_profiles`), in the
        /// order they were declared.
        ///
        /// A list of their own and not entries of `rules`, because a segment
        /// rule does not compete with a format rule for a key. It describes a
        /// layer UNDER the key's format: a payload it recognises is a piece of a
        /// message, and the key's own rule (a format, an end-to-end profile)
        /// reads the message once the pieces are joined. Were it a format rule,
        /// first-match-wins would make a key either split or framed, and a
        /// split message is both.
        segment_rules: RuleList<usize>,
        /// The fixed key ids: (id, key expression), in the order declared, at
        /// most one per id. See [`DeclarationKind::KeyBinding`].
        key_bindings: Vec<(u64, String)>,
        /// The transfer protocols this run registered.
        transfer_protocols: Vec<TransferProtocolDef>,
        /// The key tables this run registered.
        key_tables: Vec<KeyTableDef>,
        /// The TRANSFER rules: (pattern, what it binds), in the order they were
        /// declared. A list of their own for the reason `segment_rules` is: a
        /// message of a channel says where pieces of another message stand, and
        /// the key's own rule may still read it.
        transfer_rules: RuleList<TransferBinding>,
        /// How much of one string or byte string is read, which is no
        /// declaration: the caller says it of the documents it asks for, and
        /// no text of the map's carries it.
        value_limit: ValueLimit,
        /// Where a payload that has to be read whole and came in pieces is put
        /// together ([`Self::lend_buffer`]).
        room: core::cell::RefCell<Vec<u8>>,
    }

    /// R311y726 — a handle to ONE declaration installed in a [`FormatMap`].
    ///
    /// # Why a handle and not an index
    ///
    /// R311y725 needed to answer "which declarations applied to this capture"
    /// and recorded it INSIDE the map, as a `Cell<bool>` beside each rule. That
    /// made a type which is pure configuration carry state belonging to one RUN
    /// — two analyses sharing a map would have seen each other's marks, and a
    /// map consulted once could never be consulted again as if it were fresh.
    ///
    /// The fix is not to move the flags somewhere else and keep the arithmetic:
    /// a bare `usize` handed out here would be a positional index into a private
    /// `Vec`, which a caller can compute with, compare against `patterns()`, or
    /// hold past a mutation that shifts it. This is opaque — it can be stored,
    /// compared and looked up, and nothing else — so the ONE thing a caller may
    /// do with it is remember it and hand it back.
    ///
    /// Ordered, because the natural ledger of "which of these were used" is a
    /// set, and a set wants an order.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub struct DeclarationId(usize);

    /// R311y726 — which flag a declaration was installed through.
    ///
    /// Named here rather than in the reader, because the DISTINCTION is a
    /// property of the map: a rule says which decoder reads a topic's payload
    /// and a name says what one path inside it is called, and the two fail to
    /// apply for different reasons. What each one is SPELLED as on a command
    /// line belongs to the reader, and stays there.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub enum DeclarationKind {
        /// A keyexpr pattern mapped to a payload format.
        FormatRule,
        /// A field path under a keyexpr pattern given a name.
        FieldName,
        /// R2114 (open-debt item 237) — a format the DEPLOYMENT described.
        ///
        /// A third kind and not a rule, because it binds nothing to traffic: it
        /// can be declared and never referenced, which is a finding a rule
        /// cannot have. That is why it carries a handle of its own — see
        /// [`FormatMap::declarations`].
        FormatDefinition,
        /// A `.proto` file the deployment declared (`#@<file>="<text>"`), which
        /// a rule naming a body schema reads. A kind of its own and not a
        /// format definition: it names a file, not a format, and no rule refers
        /// to it by its name.
        SchemaFile,
        /// A keyexpr pattern mapped to a SEGMENT profile
        /// ([`crate::segment_profile`]): written as a format rule is
        /// (`pattern=name`), and a kind of its own because it does not compete
        /// with the format rules for a key. It says how a message published on
        /// the key may be split into pieces; the key's format rule still says
        /// what the joined message is.
        SegmentRule,
        /// A key expression bound to a numeric key id (`#%<id>=<keyexpr>`), for
        /// a sender whose ids are fixed in advance and never declared on the
        /// wire. A reference the wire's tables cannot answer is read under the
        /// bound key (with its suffix appended), so the rules above apply to it;
        /// a reference the wire does answer is read as the wire says.
        KeyBinding,
        /// A transfer protocol the deployment described
        /// ([`crate::transfer_protocol`]): how it moves a message larger than a
        /// sample.
        TransferProtocol,
        /// A table of the keys a transfer protocol's targets name, by number.
        KeyTable,
        /// A keyexpr pattern bound to a channel of a transfer protocol
        /// (`pattern=protocol@channel`): written as a format rule is, and not
        /// competing with one, as a segment rule does not.
        TransferChannel,
    }

    impl DeclarationKind {
        /// Every kind, so the vocabulary a consumer switches on and a test's
        /// walk of it are one list.
        pub const ALL: [Self; 9] = [
            Self::FormatRule,
            Self::FieldName,
            Self::FormatDefinition,
            Self::SchemaFile,
            Self::SegmentRule,
            Self::KeyBinding,
            Self::TransferProtocol,
            Self::KeyTable,
            Self::TransferChannel,
        ];

        /// The word a machine reads for this kind: the `kind` of a line in
        /// `wz_dissect_declarations_diagnose`'s verdict. Exhaustive, so a kind
        /// added to the enum cannot reach a consumer without one.
        pub const fn word(self) -> &'static str {
            match self {
                Self::FormatRule => "format_rule",
                Self::FieldName => "field_name",
                Self::FormatDefinition => "format_definition",
                Self::SchemaFile => "schema_file",
                Self::SegmentRule => "segment_rule",
                Self::KeyBinding => "key_binding",
                Self::TransferProtocol => "transfer_protocol",
                Self::KeyTable => "key_table",
                Self::TransferChannel => "transfer_channel",
            }
        }
    }

    /// R311y726 — one installed declaration, as a reader would have to see it
    /// to be told anything about it.
    ///
    /// `text` is the declaration in the syntax it was DECLARED in, rendered by
    /// the map rather than rebuilt by every caller that wants to name one. A
    /// caller that assembled `"{pattern}:{path}={name}"` for itself would be a
    /// second opinion about how a declaration is spelled, which drifts from the
    /// parser that accepted it.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Declaration {
        /// The handle, for a ledger of what was used.
        pub id: DeclarationId,
        /// Which flag installed it.
        pub kind: DeclarationKind,
        /// How the reader wrote it.
        pub text: String,
    }

    /// The format rule that WON for a key expression, as a reader of a row is
    /// told it.
    ///
    /// # What `index` counts
    ///
    /// The position among the FORMAT RULES, from 0, in the order they are tried,
    /// which is the order they were declared in. Rules are the only declarations
    /// that compete, so this is the number that answers "which of my overlapping
    /// rules decided this": a field-name declaration or a format definition
    /// between two rules in the text does not move it. It is NOT the line
    /// number of the declaration text, which a map built from calls and not from
    /// text does not have, and it is NOT [`DeclarationId`], which is one counter
    /// over rules, names and definitions together and opaque on purpose.
    /// `wz_dissect_declarations_diagnose` reports it as `rule_index` on each
    /// rule line, so a consumer joins a row to its line without counting.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct MatchedRule {
        /// Position among the format rules, from 0, in the order tried.
        pub index: usize,
        /// The rule's key expression, as the operator means it: quotes removed,
        /// the way [`FormatMap::patterns`] hands it back.
        pub pattern: String,
    }

    /// The byte offsets of every SEPARATOR in a field path, in order.
    ///
    /// The one place the path syntax is read. Every shipped decoder writes the
    /// same one: segments joined by `.`, and a `.` or a `\` that is part of a
    /// segment written with a `\` before it (protobuf's `3.2`, the JSON walk's
    /// `$.a\.b.0`, the CBOR walk's `$.\i7`). The CBOR walk keeps a copy of the
    /// two characters; `path_depth_and_parent_hold_for_real_json_and_cbor_walks`
    /// walks documents with dotted keys through both and reads the result back
    /// through this, which is what holds the copies to each other. A `\` quotes
    /// the character after it whatever that is, so `\.` is a dot inside a
    /// segment and the `\i` of `\i7` is read past harmlessly.
    ///
    /// Scanned left to right for the reason `rsplit_once_unescaped` gives:
    /// whether a character is quoted is a fact about what precedes it.
    fn path_separators(path: &str) -> impl Iterator<Item = usize> + '_ {
        let mut quoted = false;
        path.char_indices().filter_map(move |(at, c)| {
            if quoted {
                quoted = false;
                None
            } else if c == super::JSON_PATH_ESCAPE {
                quoted = true;
                None
            } else {
                (c == super::JSON_PATH_SEP).then_some(at)
            }
        })
    }

    /// How deeply a decoded field is nested: 0 for a top-level field, 1 for a
    /// field inside a top-level one, and so on.
    ///
    /// Read off the path, in this one place, so a consumer never parses the path
    /// grammar to indent a tree. A JSON or CBOR document is rooted at `$`, so
    /// the document's own row is depth 0 and its members depth 1; a protobuf
    /// message has no root row, so its first-level fields are depth 0. The depth
    /// of a row is the number of its ancestors that are rows, which is what an
    /// indented listing draws.
    pub fn path_depth(path: &str) -> usize {
        path_separators(path).count()
    }

    /// The path of the field this one is nested in, or `None` at depth 0.
    ///
    /// Everything before the last separator: `3.2.1` is inside `3.2`, and
    /// `$.a\.b` is inside `$` because its dot is quoted.
    pub fn path_parent(path: &str) -> Option<&str> {
        path_separators(path).last().map(|at| &path[..at])
    }

    /// What [`FormatMap::matching_rule`] found: the rule, the handle the run's
    /// ledger records, and the format it points at.
    pub struct RuleMatch<'m> {
        /// The handle, for a ledger of what was used.
        pub id: DeclarationId,
        /// Which rule it was.
        pub rule: MatchedRule,
        /// The format the rule points at.
        pub format: &'m dyn PayloadFormat,
    }

    /// What [`FormatMap::e2e_for_keyexpr`] found: the profile rule that won, the
    /// handle the run's ledger records, and the bound format.
    pub struct E2eRuleMatch<'m> {
        /// The handle, for a ledger of what was used.
        pub id: DeclarationId,
        /// Which rule it was.
        pub rule: MatchedRule,
        /// The profile, and the body schema the rule names.
        pub format: &'m crate::e2e_rule::E2eFormat,
    }

    /// The checks a key expression meets on its way into a rule or a name, in
    /// ONE place so the two doors that take one cannot drift.
    ///
    /// The judgement is [`wz_session_core::keyexpr_canon::validate_keyexpr`]. It
    /// is not a copy of it: the C drop-in's constructors ask the same function,
    /// which is the whole of the owner's decision that wz has one validator.
    /// Refuse a description of more than one line: a declaration is a line.
    fn one_line(text: &str) -> Result<(), crate::e2e_profile::DocError> {
        if text.contains(['\n', '\r']) {
            return Err(crate::e2e_profile::DocError::invalid(
                "",
                "a description in a declaration is one line",
            ));
        }
        Ok(())
    }

    /// Refuse a description declared as `declared` that names itself another.
    fn named_as(declared: &str, described: &str) -> Result<(), FormatMapError> {
        if declared != described {
            return Err(FormatMapError::ProfileNamedElsewhere {
                declared: declared.to_owned(),
                described: described.to_owned(),
            });
        }
        Ok(())
    }

    pub(crate) fn require_keyexpr(pattern: &str) -> Result<(), FormatMapError> {
        wz_session_core::keyexpr_canon::validate_keyexpr(pattern)
            .map_err(|why| FormatMapError::NotAKeyexpr(pattern.to_owned(), why))?;
        if pattern.contains('*') && !cfg!(feature = "filter-wildcards") {
            return Err(FormatMapError::WildcardUnsupported(pattern.to_owned()));
        }
        Ok(())
    }

    impl<'a> FormatMap<'a> {
        /// An empty map, which decodes nothing.
        pub fn new() -> Self {
            Self {
                rules: RuleList::default(),
                names: crate::payload_names::FieldNames::default(),
                described: Vec::new(),
                e2e_profiles: Vec::new(),
                e2e_rules: Vec::new(),
                schema_files: Vec::new(),
                schema_set: None,
                schema_rules: Vec::new(),
                ros_set: None,
                cdr_rules: Vec::new(),
                segment_profiles: Vec::new(),
                segment_rules: RuleList::default(),
                key_bindings: Vec::new(),
                transfer_protocols: Vec::new(),
                key_tables: Vec::new(),
                transfer_rules: RuleList::default(),
                value_limit: ValueLimit::NONE,
                room: core::cell::RefCell::default(),
            }
        }

        /// Put a payload that has to be read whole and came in pieces together in
        /// `buffer`, which a caller that keeps one between walks lends: it grows to
        /// the longest such payload and [`Self::take_buffer`] gives it back. A map
        /// that was lent none has one of its own, taken when it first needs it.
        pub fn lend_buffer(&self, buffer: Vec<u8>) {
            self.room.replace(buffer);
        }

        /// The buffer payloads were put together in, for the next walk.
        pub fn take_buffer(&self) -> Vec<u8> {
            self.room.take()
        }

        /// Read at most `limit` of each string and byte string of the payloads
        /// this map's rules decode.
        pub fn limit_values(&mut self, limit: ValueLimit) {
            self.value_limit = limit;
        }

        /// The limit the payloads are read under.
        pub fn value_limit(&self) -> ValueLimit {
            self.value_limit
        }

        /// R311y726 — every declaration installed, rules first, each with the
        /// handle it answers to.
        ///
        /// The population a caller's own "which of these applied" ledger is
        /// diffed against. Rules and names share ONE id space so that ledger is
        /// one set rather than two that can disagree about which is which.
        pub fn declarations(&self) -> Vec<Declaration> {
            let mut out = Vec::with_capacity(self.rules.len() + self.names.len());
            // R311y884 — both halves spelled by `declaration_text`, the mirror of
            // `parse_declaration`. The rule half used to be the bare `pattern`,
            // which carries no `=` and so is not a declaration by the reader's
            // own grammar; `Declaration::text` says "How the reader wrote it"
            // and it now is.
            // R2111 (open-debt item 462) — QUOTED on the way out, because this
            // side holds patterns as the operator means them and
            // `declaration_text` writes the text spelling. Without it a
            // colon-bearing pattern would be reported as a line that reads back
            // as a different declaration, which is the round-trip contract
            // `parse_declaration(&declaration_text(d)) == d` broken by the very
            // patterns this round makes expressible.
            for (at, (pattern, target)) in self.rules.iter().enumerate() {
                let (pattern, format) = (
                    escape_field(pattern),
                    escape_field(&self.target_token(target)),
                );
                out.push(Declaration {
                    id: DeclarationId(at),
                    kind: DeclarationKind::FormatRule,
                    text: declaration_text(&DeclarationText::Rule {
                        pattern: &pattern,
                        format: &format,
                    }),
                });
            }
            for (at, declared) in self.names.iter().enumerate() {
                let (pattern, path, name) = (
                    escape_field(&declared.pattern),
                    escape_field(&declared.path),
                    escape_field(&declared.name),
                );
                out.push(Declaration {
                    id: DeclarationId(self.rules.len() + at),
                    kind: DeclarationKind::FieldName,
                    text: declaration_text(&DeclarationText::Name {
                        pattern: &pattern,
                        path: &path,
                        name: &name,
                    }),
                });
            }
            // R2114 (open-debt item 237) — the DEFINITIONS, last so the two id
            // ranges above are unchanged by this axis existing. A definition
            // gets a handle for a reason the other two kinds do not have: it
            // can be written and never referenced, and "you described a format
            // and no rule uses it" is exactly the finding this ledger is for.
            for (at, described) in self.described.iter().enumerate() {
                let (name, layout) = (escape_field(described.name()), described.layout_text());
                out.push(Declaration {
                    id: DeclarationId(self.rules.len() + self.names.len() + at),
                    kind: DeclarationKind::FormatDefinition,
                    text: declaration_text(&DeclarationText::Definition {
                        name: &name,
                        layout: &layout,
                    }),
                });
            }
            // The end-to-end profiles, after the described formats for the same
            // reason the definitions come after the rules: the ranges above do
            // not move.
            for (at, profile) in self.e2e_profiles.iter().enumerate() {
                let name = escape_field(&profile.name);
                out.push(Declaration {
                    id: DeclarationId(
                        self.rules.len() + self.names.len() + self.described.len() + at,
                    ),
                    kind: DeclarationKind::FormatDefinition,
                    text: declaration_text(&DeclarationText::Definition {
                        name: &name,
                        layout: &profile.text,
                    }),
                });
            }
            // The schema files, last, for the reason the profiles follow the
            // described formats.
            let first_file = self.first_schema_file_id();
            for (at, file) in self.schema_files.iter().enumerate() {
                let name = escape_field(&file.name);
                out.push(Declaration {
                    id: DeclarationId(first_file + at),
                    kind: DeclarationKind::SchemaFile,
                    text: declaration_text(&DeclarationText::SchemaFile {
                        name: &name,
                        text: &file.written,
                    }),
                });
            }
            // The segment profiles and then the segment rules, after every
            // range above for the reason each of those follows the one before.
            let first_profile = self.first_segment_profile_id();
            for (at, profile) in self.segment_profiles.iter().enumerate() {
                let name = escape_field(&profile.name);
                out.push(Declaration {
                    id: DeclarationId(first_profile + at),
                    kind: DeclarationKind::FormatDefinition,
                    text: declaration_text(&DeclarationText::Definition {
                        name: &name,
                        layout: &profile.text,
                    }),
                });
            }
            let first_rule = self.first_segment_rule_id();
            for (at, (pattern, profile_at)) in self.segment_rules.iter().enumerate() {
                let (pattern, format) = (
                    escape_field(pattern),
                    escape_field(&self.segment_profiles[*profile_at].name),
                );
                out.push(Declaration {
                    id: DeclarationId(first_rule + at),
                    kind: DeclarationKind::SegmentRule,
                    text: declaration_text(&DeclarationText::Rule {
                        pattern: &pattern,
                        format: &format,
                    }),
                });
            }
            // The key bindings, last, for the same reason.
            let first_binding = self.first_key_binding_id();
            for (at, (id, keyexpr)) in self.key_bindings.iter().enumerate() {
                let keyexpr = escape_field(keyexpr);
                out.push(Declaration {
                    id: DeclarationId(first_binding + at),
                    kind: DeclarationKind::KeyBinding,
                    text: declaration_text(&DeclarationText::KeyBinding {
                        id: *id,
                        keyexpr: &keyexpr,
                    }),
                });
            }
            // The transfer protocols, the key tables and the transfer rules,
            // after the key bindings.
            let described = self
                .transfer_protocols
                .iter()
                .map(|p| {
                    let kind = DeclarationKind::TransferProtocol;
                    (kind, p.protocol.name(), &p.text)
                })
                .chain(
                    self.key_tables
                        .iter()
                        .map(|t| (DeclarationKind::KeyTable, t.table.name(), &t.text)),
                );
            let first = self.first_transfer_protocol_id();
            for (at, (kind, name, text)) in described.enumerate() {
                out.push(Declaration {
                    id: DeclarationId(first + at),
                    kind,
                    text: declaration_text(&DeclarationText::Definition {
                        name: &escape_field(name),
                        layout: text,
                    }),
                });
            }
            let first = self.first_transfer_rule_id();
            for (at, (pattern, binding)) in self.transfer_rules.iter().enumerate() {
                out.push(Declaration {
                    id: DeclarationId(first + at),
                    kind: DeclarationKind::TransferChannel,
                    text: declaration_text(&DeclarationText::Rule {
                        pattern: &escape_field(pattern),
                        format: &escape_field(&binding.token()),
                    }),
                });
            }
            out
        }

        /// The handle of the first transfer protocol: after the key bindings.
        fn first_transfer_protocol_id(&self) -> usize {
            self.first_key_binding_id() + self.key_bindings.len()
        }

        /// The handle of the first key table: after the transfer protocols.
        fn first_key_table_id(&self) -> usize {
            self.first_transfer_protocol_id() + self.transfer_protocols.len()
        }

        /// The handle of the first transfer rule: after the key tables.
        fn first_transfer_rule_id(&self) -> usize {
            self.first_key_table_id() + self.key_tables.len()
        }

        /// Whether a capture's samples are judged in capture order: a rule binds
        /// a key to an end-to-end profile or to a channel of a transfer.
        pub fn judges_samples(&self) -> bool {
            self.has_e2e_rules() || self.has_transfer_rules()
        }

        /// Whether any rule binds a key to a channel of a transfer protocol.
        pub fn has_transfer_rules(&self) -> bool {
            !self.transfer_rules.is_empty()
        }

        /// The transfer rule that covers `keyexpr`: the first declared.
        pub fn transfer_for(&self, keyexpr: &str) -> Option<TransferRuleMatch<'_>> {
            let at = self.transfer_rules.first_covering(keyexpr, |_| true)?;
            let (pattern, binding) = &self.transfer_rules[at];
            Some(TransferRuleMatch {
                id: DeclarationId(self.first_transfer_rule_id() + at),
                rule: MatchedRule {
                    index: at,
                    pattern: pattern.clone(),
                },
                binding,
            })
        }

        /// Every transfer rule, in the order declared.
        pub fn transfer_rules(&self) -> &[(String, TransferBinding)] {
            &self.transfer_rules
        }

        /// The handles of the definitions the transfer rule `rule` reads by,
        /// its protocol's and its key table's, for a run's ledger of what
        /// applied; none for a handle that is not a transfer rule's.
        pub fn transfer_definitions_of(&self, rule: DeclarationId) -> Vec<DeclarationId> {
            let Some((_, binding)) = rule
                .0
                .checked_sub(self.first_transfer_rule_id())
                .and_then(|at| self.transfer_rules.get(at))
            else {
                return Vec::new();
            };
            let protocol = self.first_transfer_protocol_id() + binding.protocol_at;
            let table = binding.keys.as_ref().and_then(|keys| {
                let at = self
                    .key_tables
                    .iter()
                    .position(|t| t.table.name() == keys.name())?;
                Some(self.first_key_table_id() + at)
            });
            [Some(protocol), table]
                .into_iter()
                .flatten()
                .map(DeclarationId)
                .collect()
        }

        /// The handle of the first key binding: after the segment rules.
        fn first_key_binding_id(&self) -> usize {
            self.first_segment_rule_id() + self.segment_rules.len()
        }

        /// Every fixed key id this map binds, with its key expression, in the
        /// order declared.
        pub fn key_bindings(&self) -> impl Iterator<Item = (u64, &str)> {
            self.key_bindings.iter().map(|(id, k)| (*id, k.as_str()))
        }

        /// The declarations a walk that READS KEYS AND JOINS PIECES depends on,
        /// as the lines that declare them: the segment profiles, the segment
        /// rules, the key bindings and all a transfer is read by, as
        /// [`Self::declarations`] lists them.
        /// Two maps with the same
        /// text key every reference and join every piece alike, so a walk kept
        /// between calls may go on under the second when it was begun under the
        /// first, and must begin again when the texts differ.
        pub fn keying_text(&self) -> String {
            self.declarations()
                .into_iter()
                .filter(|d| {
                    matches!(
                        d.kind,
                        DeclarationKind::KeyBinding
                            | DeclarationKind::SegmentRule
                            | DeclarationKind::TransferProtocol
                            | DeclarationKind::KeyTable
                            | DeclarationKind::TransferChannel
                    ) || (d.id.0 >= self.first_segment_profile_id()
                        && d.id.0 < self.first_segment_rule_id())
                })
                .map(|d| d.text)
                .collect::<Vec<_>>()
                .join("\n")
        }

        /// The handle of the binding of the key id `id`, for a run's ledger of
        /// what applied; `None` when no binding names it.
        pub fn key_binding_of(&self, id: u64) -> Option<DeclarationId> {
            let at = self
                .key_bindings
                .iter()
                .position(|(bound, _)| *bound == id)?;
            Some(DeclarationId(self.first_key_binding_id() + at))
        }

        /// Bind the key id `id` to `keyexpr`, for a sender that uses the id
        /// without declaring it (see [`DeclarationKind::KeyBinding`]).
        ///
        /// Refused: the id `0`, which on the wire names no table and so is
        /// never looked up; a second binding of an id already bound, because a
        /// reference to it would read as either key; and a key that is not a
        /// key expression.
        pub fn bind_key_id(&mut self, id: u64, keyexpr: &str) -> Result<(), FormatMapError> {
            if id == 0 {
                return Err(FormatMapError::KeyIdZero(keyexpr.to_owned()));
            }
            if self.key_bindings.iter().any(|(bound, _)| *bound == id) {
                return Err(FormatMapError::KeyIdBound(id));
            }
            wz_session_core::keyexpr_canon::validate_keyexpr(keyexpr)
                .map_err(|why| FormatMapError::NotAKeyexpr(keyexpr.to_owned(), why))?;
            self.key_bindings.push((id, keyexpr.to_owned()));
            Ok(())
        }

        /// The handle of the first segment profile: after the schema files.
        fn first_segment_profile_id(&self) -> usize {
            self.first_schema_file_id() + self.schema_files.len()
        }

        /// The handle of the first segment rule: after the segment profiles.
        fn first_segment_rule_id(&self) -> usize {
            self.first_segment_profile_id() + self.segment_profiles.len()
        }

        /// Whether any rule covers keys with a segment profile. A caller that
        /// joins pieces skips the work of finding them when none does.
        pub fn has_segment_rules(&self) -> bool {
            !self.segment_rules.is_empty()
        }

        /// The segment rule that covers `key`: the FIRST, in the order the
        /// segment rules were declared, whose pattern covers it. Segment rules
        /// are tried among themselves and never against the format rules (see
        /// `segment_rules`); an unresolved key is covered only by `**`
        /// ([`SegmentKey::Unresolved`]).
        pub fn segment_for(&self, key: SegmentKey<'_>) -> Option<SegmentRuleMatch<'_>> {
            let at = first_segment_covering(&self.segment_rules, key)?;
            let (pattern, profile_at) = &self.segment_rules[at];
            Some(SegmentRuleMatch {
                id: DeclarationId(self.first_segment_rule_id() + at),
                rule: MatchedRule {
                    index: at,
                    pattern: pattern.clone(),
                },
                profile: &self.segment_profiles[*profile_at].profile,
            })
        }

        /// The handle of the segment profile a segment rule names, for a run's
        /// ledger of what applied; `None` for a handle that is not a segment
        /// rule's.
        pub fn segment_profile_of(&self, rule: DeclarationId) -> Option<DeclarationId> {
            let at = rule.0.checked_sub(self.first_segment_rule_id())?;
            let (_, profile_at) = self.segment_rules.get(at)?;
            Some(DeclarationId(self.first_segment_profile_id() + profile_at))
        }

        /// The handle of the first schema file: every other kind's range comes
        /// before it.
        fn first_schema_file_id(&self) -> usize {
            self.rules.len() + self.names.len() + self.described.len() + self.e2e_profiles.len()
        }

        /// The format one rule points at, whether shipped, described, an
        /// end-to-end profile or `protobuf` with a body schema.
        fn target_format<'s>(&'s self, target: &'s RuleTarget<'a>) -> &'s dyn PayloadFormat {
            match target {
                RuleTarget::Builtin(f) => *f,
                RuleTarget::Described(at) => &self.described[*at],
                RuleTarget::E2e(at) => &self.e2e_rules[*at].1,
                RuleTarget::Schema(at) => &self.schema_rules[*at],
                RuleTarget::Cdr(at) => &self.cdr_rules[*at],
                RuleTarget::Encoding => &ByEncoding,
            }
        }

        /// The format token one rule is written with: the format's name, and for
        /// a rule that names a body schema also the schema.
        fn target_token(&self, target: &RuleTarget<'a>) -> String {
            match target {
                RuleTarget::E2e(at) => self.e2e_rules[*at].1.token(),
                RuleTarget::Schema(at) => self.schema_rules[*at].token(),
                RuleTarget::Cdr(at) => self.cdr_rules[*at].token(),
                other => self.target_format(other).name().to_owned(),
            }
        }

        /// Whether the rule `rule` reads its payload by the declared schema
        /// files, so every one of them applied when it did: the files are read
        /// together, and a message's imports are files too.
        pub fn reads_schema_files(&self, rule: DeclarationId) -> bool {
            match self.rules.get(rule.0) {
                Some((
                    _,
                    target @ (RuleTarget::Schema(_) | RuleTarget::E2e(_) | RuleTarget::Cdr(_)),
                )) => self
                    .target_format(target)
                    .body_schema()
                    .is_some_and(|schema| schema.read),
                _ => false,
            }
        }

        /// The handles of the schema files the rule `rule` read its payload by,
        /// for a run's ledger of what applied: every `.proto` file for a rule
        /// read by a `.proto` schema, every ROS definition file for a `cdr`
        /// rule, and none for a rule that read by no file. A kind's files are
        /// read together, so a rule that read one read them all.
        pub fn schema_files_read_by(
            &self,
            rule: DeclarationId,
        ) -> impl Iterator<Item = DeclarationId> + '_ {
            let ros = matches!(self.rules.get(rule.0), Some((_, RuleTarget::Cdr(_))));
            let reads = self.reads_schema_files(rule);
            let first = self.first_schema_file_id();
            self.schema_files
                .iter()
                .enumerate()
                .filter(move |(_, f)| reads && crate::ros_msg::is_definition_file(&f.name) == ros)
                .map(move |(at, _)| DeclarationId(first + at))
        }

        /// The handles of every schema file, for a run's ledger of what applied.
        pub fn schema_file_ids(&self) -> impl Iterator<Item = DeclarationId> {
            let first = self.first_schema_file_id();
            (first..first + self.schema_files.len()).map(DeclarationId)
        }

        /// Declare a `.proto` file: its import name and its text as ONE JSON
        /// string (`written`), so a file of many lines is one declaration line.
        ///
        /// Two DIFFERENT files under one name are refused here, because imports
        /// are resolved by name. The same file declared again is the same
        /// declaration and installs nothing new: two declaration texts the
        /// `.proto` door wrote for two topics of one schema concatenate. The
        /// text itself is read with the other files when a rule first names a
        /// message, so a file may import one declared after it.
        pub fn define_schema_file(
            &mut self,
            name: &str,
            written: &str,
        ) -> Result<(), FormatMapError> {
            let bad = |why: &str| FormatMapError::BadSchemaFile(name.to_owned(), why.to_owned());
            if name.is_empty() {
                return Err(FormatMapError::NotADeclaration(written.to_owned()));
            }
            let text = match wz_session_core::json5::parse(written) {
                Ok(wz_session_core::json5::Json5Value::String(text)) => text,
                Ok(_) => return Err(bad("the text after `=` is not one JSON string")),
                Err(e) => return Err(bad(&alloc::format!("the text after `=` is not JSON: {e}"))),
            };
            if let Some(known) = self.schema_files.iter().find(|f| f.name == name) {
                return if known.text == text {
                    Ok(())
                } else {
                    Err(bad(
                        "a different file of this name is already declared, and an import \
                         names one file",
                    ))
                };
            }
            // A ROS definition file is read here, alone, so a file that is not
            // one is refused at its own line whether or not a rule names one of
            // its types. Its name says every type it defines, so no two files
            // can define one type, and the files read together later (`ros_types`)
            // cannot be refused for anything this does not find.
            if crate::ros_msg::is_definition_file(name) {
                crate::ros_msg::TypeSet::read(&[crate::ros_msg::DefinitionFile {
                    name,
                    text: &text,
                }])
                .map_err(|why| bad(&why))?;
            }
            self.schema_files.push(SchemaFileDef {
                name: name.to_owned(),
                written: written.to_owned(),
                text,
            });
            self.schema_set = None;
            self.ros_set = None;
            Ok(())
        }

        /// Take `set` as the declared schema files read, in place of reading
        /// them when a rule first names a message.
        ///
        /// For the `.proto` door, which linked the same files to write the text
        /// it is checking here: `set` must be what the files declared so far
        /// read to, and a file declared after it discards it, as it discards a
        /// set this map read for itself.
        pub(crate) fn adopt_schema_set(&mut self, set: crate::proto_decode::SchemaSet) {
            self.schema_set = Some(alloc::rc::Rc::new(set));
        }

        /// The message `message` in the declared schema files, or `None` when
        /// the declarations carry none (the name is then only carried, as a
        /// profile rule's has always been).
        fn link_body(
            &mut self,
            token: &str,
            message: &str,
        ) -> Result<Option<crate::payload_typed::LinkedBody>, FormatMapError> {
            // A ROS definition file is read by its own reader (`link_ros`).
            let is_proto = |f: &&SchemaFileDef| !crate::ros_msg::is_definition_file(&f.name);
            if !self.schema_files.iter().any(|f| is_proto(&f)) {
                return Ok(None);
            }
            let set = match &self.schema_set {
                Some(set) => set.clone(),
                None => {
                    let files: Vec<crate::proto_schema::ProtoFile<'_>> = self
                        .schema_files
                        .iter()
                        .filter(is_proto)
                        .map(|f| crate::proto_schema::ProtoFile {
                            name: &f.name,
                            text: f.text.as_bytes(),
                        })
                        .collect();
                    let set = crate::proto_schema::read_set(&files).map_err(|why| {
                        FormatMapError::SchemaRefused(token.to_owned(), alloc::boxed::Box::new(why))
                    })?;
                    let set = alloc::rc::Rc::new(set);
                    self.schema_set = Some(set.clone());
                    set
                }
            };
            let found = set.message(message).map_err(|why| {
                FormatMapError::BadBodySchema(token.to_owned(), crate::e2e_rule::SchemaRefusal(why))
            })?;
            Ok(Some(crate::payload_typed::LinkedBody {
                set,
                message: found,
            }))
        }

        /// The declared ROS definition files read together, with `type_name`
        /// checked among them: defined, and every message it reaches defined.
        /// Refused, naming the file and line, the type or the field, when the
        /// text declares no definition file, when one cannot be read, and when
        /// the type is not defined: a CDR payload is not read without its
        /// definition, because nothing on the wire says what its bytes are.
        fn link_ros(
            &mut self,
            token: &str,
            type_name: &str,
        ) -> Result<alloc::rc::Rc<crate::ros_msg::TypeSet>, FormatMapError> {
            let refused = |why: String| {
                FormatMapError::BadBodySchema(token.to_owned(), crate::e2e_rule::SchemaRefusal(why))
            };
            if !self
                .schema_files
                .iter()
                .any(|f| crate::ros_msg::is_definition_file(&f.name))
            {
                return Err(refused(alloc::format!(
                    "no declared definition file (`#@<package>/msg/<Type>.msg=\"...\"`) \
                     defines {type_name}"
                )));
            }
            let set = self.ros_types().map_err(refused)?;
            set.check(type_name).map_err(refused)?;
            Ok(set)
        }

        /// The declared ROS definition files read together, once, and kept
        /// until a file is declared after them.
        fn ros_types(&mut self) -> Result<alloc::rc::Rc<crate::ros_msg::TypeSet>, String> {
            if let Some(set) = &self.ros_set {
                return Ok(set.clone());
            }
            let files: Vec<crate::ros_msg::DefinitionFile<'_>> = self
                .schema_files
                .iter()
                .filter(|f| crate::ros_msg::is_definition_file(&f.name))
                .map(|f| crate::ros_msg::DefinitionFile {
                    name: &f.name,
                    text: &f.text,
                })
                .collect();
            let set = alloc::rc::Rc::new(crate::ros_msg::TypeSet::read(&files)?);
            self.ros_set = Some(set.clone());
            Ok(set)
        }

        /// Every type the declared ROS definition file `file` defines,
        /// explicit and derived, in the order rosidl adds them, each with its
        /// RIHS01 hash, or `None` where the type reaches one no declared file
        /// defines. Empty for a name that is not a declared definition file.
        pub fn definition_types(&mut self, file: &str) -> Vec<(String, Option<String>)> {
            // Each file was read alone when it was declared, and nothing else
            // refuses them read together (`define_schema_file`), so an error
            // here cannot arise and an empty list is not hiding one.
            let Ok(set) = self.ros_types() else {
                return Vec::new();
            };
            set.types_of_file(file)
                .unwrap_or_default()
                .iter()
                .map(|name| {
                    let hash = crate::ros_type_hash::type_hash(&set, name).ok();
                    (name.clone(), hash)
                })
                .collect()
        }

        /// A `cdr` rule: the type it names, read by the declared definitions.
        fn insert_cdr(
            &mut self,
            pattern: &str,
            token: &str,
            type_name: Option<&str>,
        ) -> Result<(), FormatMapError> {
            let Some(type_name) = type_name else {
                return Err(FormatMapError::BadBodySchema(
                    token.to_owned(),
                    crate::e2e_rule::SchemaRefusal(String::from(
                        "`cdr` reads a payload by its ROS type: write cdr@<package>/msg/<Type>",
                    )),
                ));
            };
            let set = self.link_ros(token, type_name)?;
            self.push_rule(pattern, RuleTarget::Cdr(self.cdr_rules.len()))?;
            self.cdr_rules
                .push(CdrFormat::new(type_name.to_owned(), set));
            Ok(())
        }

        /// Whether `name` is already a format name: shipped, described, or a
        /// profile. One namespace, because a rule names a format by it.
        fn format_name_taken(&self, name: &str) -> bool {
            builtin(name).is_some()
                || name == ENCODING_TOKEN
                || name == CDR_TOKEN
                || self.described.iter().any(|d| d.name() == name)
                || self.e2e_profiles.iter().any(|p| p.name == name)
                || self.segment_profiles.iter().any(|p| p.name == name)
                || self.transfer_protocol_named(name).is_some()
                || self.key_table_named(name).is_some()
        }

        /// R2114 (open-debt item 237) — DEFINE a format from a layout the
        /// deployment wrote.
        ///
        /// A name this build already ships is REFUSED rather than shadowed. A
        /// deployment that redefined `json` would make every rule in every
        /// other config file mean something else on this run only, and the
        /// reader of a report would have no way to tell which `json` decoded
        /// their bytes.
        ///
        /// A value that begins with `{` is not a record layout but an
        /// end-to-end protection PROFILE ([`crate::e2e_profile`]), and defines
        /// one: the profile description must be one line and name itself as
        /// `name` does. The record-layout grammar has no `{`, so the first
        /// character tells the two apart.
        pub fn define(&mut self, name: &str, layout: &str) -> Result<(), FormatMapError> {
            if name.is_empty() {
                return Err(FormatMapError::NotADeclaration(name.to_owned()));
            }
            if self.format_name_taken(name) {
                return Err(FormatMapError::FormatNameTaken(name.to_owned()));
            }
            if layout.starts_with(E2E_PROFILE_OPEN) {
                if crate::segment_profile::SegmentProfile::is_segment_profile(layout) {
                    return self.define_segment_profile(name, layout);
                }
                if crate::transfer_protocol::TransferProtocol::is_transfer_protocol(layout) {
                    return self.define_transfer_protocol(name, layout);
                }
                if wz_app_frame::key_table::KeyTable::is_key_table(layout) {
                    return self.define_key_table(name, layout);
                }
                return self.define_e2e_profile(name, layout);
            }
            let described = crate::payload_described::DescribedFormat::parse(name, layout)
                .map_err(|why| FormatMapError::BadLayout(name.to_owned(), why))?;
            self.described.push(described);
            Ok(())
        }

        /// Register an end-to-end protection profile under `name`.
        ///
        /// `text` is the profile description of [`crate::e2e_profile`], and it
        /// must be ONE line: a declaration is a line, and a multi-line text
        /// would be reported back (`declarations`) as something that does not
        /// read as the declaration it came from. Its own `name` must equal
        /// `name`, so the description and the registration cannot disagree about
        /// what the profile is called.
        fn define_e2e_profile(&mut self, name: &str, text: &str) -> Result<(), FormatMapError> {
            let bad = |why| FormatMapError::BadE2eProfile(name.to_owned(), why);
            if text.contains(['\n', '\r']) {
                return Err(bad(crate::e2e_profile::DocError::invalid(
                    "",
                    "a profile description in a declaration is one line",
                )));
            }
            let profile = crate::e2e_profile::Profile::parse(text).map_err(bad)?;
            if profile.name() != name {
                return Err(FormatMapError::ProfileNamedElsewhere {
                    declared: name.to_owned(),
                    described: profile.name().to_owned(),
                });
            }
            self.e2e_profiles.push(E2eProfileDef {
                name: name.to_owned(),
                text: text.to_owned(),
                profile: alloc::rc::Rc::new(profile),
            });
            Ok(())
        }

        /// Register a segment profile under `name`, on the terms an end-to-end
        /// profile is registered on: one line, and named as the line names it.
        /// A description that cannot be read is refused with the place in it,
        /// so a declaration text that carries a wrong profile is told so rather
        /// than installed without it.
        fn define_segment_profile(&mut self, name: &str, text: &str) -> Result<(), FormatMapError> {
            let bad = |why| FormatMapError::BadSegmentProfile(name.to_owned(), why);
            if text.contains(['\n', '\r']) {
                return Err(bad(crate::e2e_profile::DocError::invalid(
                    "",
                    "a profile description in a declaration is one line",
                )));
            }
            let profile = crate::segment_profile::SegmentProfile::parse(text).map_err(bad)?;
            if profile.name() != name {
                return Err(FormatMapError::ProfileNamedElsewhere {
                    declared: name.to_owned(),
                    described: profile.name().to_owned(),
                });
            }
            self.segment_profiles.push(SegmentProfileDef {
                name: name.to_owned(),
                text: text.to_owned(),
                profile,
            });
            Ok(())
        }

        /// Register a transfer protocol under `name`, on the terms a segment
        /// profile is registered on.
        fn define_transfer_protocol(
            &mut self,
            name: &str,
            text: &str,
        ) -> Result<(), FormatMapError> {
            let bad = |why| FormatMapError::BadTransferProtocol(name.to_owned(), why);
            one_line(text).map_err(bad)?;
            let protocol = crate::transfer_protocol::TransferProtocol::parse(text).map_err(bad)?;
            named_as(name, protocol.name())?;
            self.transfer_protocols.push(TransferProtocolDef {
                text: text.to_owned(),
                protocol: alloc::sync::Arc::new(protocol),
            });
            Ok(())
        }

        /// Register a key table under `name`, on the same terms.
        fn define_key_table(&mut self, name: &str, text: &str) -> Result<(), FormatMapError> {
            let bad = |why| FormatMapError::BadKeyTable(name.to_owned(), why);
            one_line(text).map_err(bad)?;
            let table = wz_app_frame::key_table::KeyTable::parse(text).map_err(bad)?;
            named_as(name, table.name())?;
            self.key_tables.push(KeyTableDef {
                text: text.to_owned(),
                table: alloc::sync::Arc::new(table),
            });
            Ok(())
        }

        /// The position of the transfer protocol called `name`, if one is.
        fn transfer_protocol_named(&self, name: &str) -> Option<usize> {
            self.transfer_protocols
                .iter()
                .position(|p| p.protocol.name() == name)
        }

        /// The key table called `name`, if one is.
        fn key_table_named(&self, name: &str) -> Option<&KeyTableDef> {
            self.key_tables.iter().find(|t| t.table.name() == name)
        }

        /// Whether a rule's format `token` names a transfer protocol or a key
        /// table, alone or before a `@`, so that the line is a transfer rule
        /// or is refused as one. A described format whose whole name is the
        /// token still means what it did.
        fn names_a_transfer(&self, token: &str) -> bool {
            let name = token
                .split_once(crate::e2e_rule::SCHEMA_MARK)
                .map_or(token, |(name, _)| name);
            !self.described.iter().any(|d| d.name() == token)
                && (self.transfer_protocol_named(name).is_some()
                    || self.key_table_named(name).is_some())
        }

        /// Bind every key matching `pattern` to the channel `token` names.
        fn push_transfer_rule(&mut self, pattern: &str, token: &str) -> Result<(), FormatMapError> {
            require_keyexpr(pattern)?;
            let binding = self
                .transfer_binding(pattern, token)
                .map_err(|why| FormatMapError::BadTransferChannel(token.to_owned(), why))?;
            self.transfer_rules.push(pattern.to_owned(), binding);
            Ok(())
        }

        /// The channel `token` names, for the keys `pattern` covers, or why it
        /// names none.
        fn transfer_binding(&self, pattern: &str, token: &str) -> Result<TransferBinding, String> {
            let (name, channel) = match token.split_once(crate::e2e_rule::SCHEMA_MARK) {
                Some((name, channel)) => (name, channel),
                None => (token, ""),
            };
            let Some(protocol_at) = self.transfer_protocol_named(name) else {
                return Err(alloc::format!(
                    "`{name}` is a key table, which a transfer protocol reads its targets by"
                ));
            };
            let protocol = &self.transfer_protocols[protocol_at].protocol;
            let Some(channel) = protocol.channel(channel) else {
                let channels: Vec<String> = (0..protocol.channels().len())
                    .map(|at| protocol.channel_name(at))
                    .map(|called| alloc::format!("{name}{}{called}", crate::e2e_rule::SCHEMA_MARK))
                    .collect();
                return Err(alloc::format!(
                    "a key is bound to one of the protocol's channels: {}",
                    channels.join(", ")
                ));
            };
            if pattern.contains('*') && !protocol.layout(&protocol.channels()[channel]).is_marked()
            {
                return Err(String::from(
                    "a pattern covers keys that carry other messages, and no field of the \
                     channel's layout holds a fixed value (`equals`) to tell its own by: bind \
                     each key",
                ));
            }
            let keys = match protocol.target_keys() {
                None => None,
                Some(table) => match self.key_table_named(table) {
                    Some(def) => Some(def.table.clone()),
                    None => {
                        return Err(alloc::format!(
                            "the protocol reads its targets by the key table `{table}`, and no \
                             line declares one (`#{table}={{\"name\":\"{table}\",\
                             \"keys\":{{..}}}}`)"
                        ))
                    }
                },
            };
            Ok(TransferBinding {
                protocol_at,
                protocol: protocol.clone(),
                channel,
                keys,
            })
        }

        /// Bind every key matching `pattern` to the segment profile at
        /// `profile_at`, after the pattern checks every rule meets.
        fn push_segment_rule(
            &mut self,
            pattern: &str,
            profile_at: usize,
        ) -> Result<(), FormatMapError> {
            require_keyexpr(pattern)?;
            self.segment_rules.push(pattern.to_owned(), profile_at);
            Ok(())
        }

        /// The position of the segment profile called `name`, if one is.
        fn segment_profile_named(&self, name: &str) -> Option<usize> {
            self.segment_profiles.iter().position(|p| p.name == name)
        }

        /// R2114 (open-debt item 237) — every format name a rule may use on
        /// this map: what this build ships, plus what this run described.
        ///
        /// DERIVED from the two populations rather than kept as a third list,
        /// so a refusal that says "it has: ..." cannot go stale.
        pub fn format_names(&self) -> Vec<String> {
            let mut out: Vec<String> = BUILTIN_NAMES.iter().map(|n| (*n).into()).collect();
            out.extend(self.described.iter().map(|d| d.name().into()));
            out.extend(self.e2e_profiles.iter().map(|p| p.name.clone()));
            out.extend(self.segment_profiles.iter().map(|p| p.name.clone()));
            out
        }

        /// Map every keyexpr matching `pattern` to a format by NAME, resolved
        /// against [`FormatMap::format_names`].
        ///
        /// The one entry point that can reach a described format, because a
        /// caller cannot hold a reference to one -- the map owns it.
        ///
        /// A token `profile` or `profile@schema` whose profile part names a
        /// registered end-to-end profile binds the rule to it, carrying the
        /// body schema when one is written. The whole token is tried against the
        /// shipped and described names first, so a described format whose name
        /// happens to hold an `@` still means what it always did.
        pub fn insert_named(&mut self, pattern: &str, format: &str) -> Result<(), FormatMapError> {
            // A segment profile's name makes the line a SEGMENT rule, which goes
            // to its own list: see `segment_rules`. The names share one
            // namespace (`format_name_taken`), so this cannot shadow a format.
            if let Some(profile_at) = self.segment_profile_named(format) {
                return self.push_segment_rule(pattern, profile_at);
            }
            // A channel of a transfer protocol, for the same reason.
            if self.names_a_transfer(format) {
                return self.push_transfer_rule(pattern, format);
            }
            // The encoding token names no format: see `RuleTarget::Encoding`.
            // `format_name_taken` refuses a definition of that name, so this
            // shadows nothing.
            if format == ENCODING_TOKEN {
                return self.push_rule(pattern, RuleTarget::Encoding);
            }
            let target = match self.described.iter().position(|d| d.name() == format) {
                Some(at) => RuleTarget::Described(at),
                None => match builtin(format) {
                    Some(f) => RuleTarget::Builtin(f),
                    None => return self.insert_e2e(pattern, format),
                },
            };
            self.push_rule(pattern, target)
        }

        /// [`Self::insert_named`] for a token that names no shipped or described
        /// format: `protobuf@schema`, a registered profile with or without a
        /// body schema, or an unknown name.
        ///
        /// A body schema is looked up in the declared schema files
        /// ([`crate::payload_typed`]) before anything is installed, so a rule
        /// whose schema is refused leaves the map as it was.
        fn insert_e2e(&mut self, pattern: &str, token: &str) -> Result<(), FormatMapError> {
            let (name, schema) = match token.split_once(crate::e2e_rule::SCHEMA_MARK) {
                Some((name, schema)) => (name, Some(schema)),
                None => (token, None),
            };
            let refused = |why: crate::e2e_rule::SchemaRefusal| {
                FormatMapError::BadBodySchema(token.to_owned(), why)
            };
            if name == CDR_TOKEN {
                return self.insert_cdr(pattern, token, schema);
            }
            if let (Some(shipped), Some(schema)) = (builtin(name), schema) {
                if shipped.name() != Protobuf.name() {
                    return Err(refused(crate::e2e_rule::SchemaRefusal(alloc::format!(
                        "a body schema is read by `protobuf`, `cdr` and the end-to-end \
                         profiles, and `{name}` reads none"
                    ))));
                }
                crate::e2e_rule::check_schema(schema).map_err(refused)?;
                let linked = self.link_body(token, schema)?;
                self.push_rule(pattern, RuleTarget::Schema(self.schema_rules.len()))?;
                self.schema_rules
                    .push(crate::payload_typed::SchemaProtobuf::new(
                        schema.to_owned(),
                        linked,
                    ));
                return Ok(());
            }
            let Some(profile_at) = self.e2e_profiles.iter().position(|p| p.name == name) else {
                return Err(FormatMapError::NoSuchFormat(
                    token.to_owned(),
                    self.format_names(),
                ));
            };
            let bound = crate::e2e_rule::E2eFormat::new(
                self.e2e_profiles[profile_at].profile.clone(),
                schema.map(str::to_owned),
            )
            .map_err(refused)?;
            let linked = match schema {
                Some(schema) => self.link_body(token, schema)?,
                None => None,
            };
            let bound = bound.linked(linked);
            // The rule first and the bound format after, so a pattern that is
            // refused leaves no orphan format behind for a later rule's index to
            // collide with.
            self.push_rule(pattern, RuleTarget::E2e(self.e2e_rules.len()))?;
            self.e2e_rules.push((profile_at, bound));
            Ok(())
        }

        /// Map every keyexpr matching `pattern` to `format`.
        pub fn insert(
            &mut self,
            pattern: &str,
            format: &'a dyn PayloadFormat,
        ) -> Result<(), FormatMapError> {
            self.push_rule(pattern, RuleTarget::Builtin(format))
        }

        /// The pattern checks both entry points share.
        fn push_rule(
            &mut self,
            pattern: &str,
            target: RuleTarget<'a>,
        ) -> Result<(), FormatMapError> {
            require_keyexpr(pattern)?;
            // R2111 (open-debt item 462) — the `contains(':')` refusal that
            // stood here is GONE, and its removal is the item. R311y923 added
            // it so a colon-bearing pattern would not install and read back as
            // the other spelling, which was right while the grammar had no way
            // to write one; it made the refusal loud instead of silent, and
            // left the capability missing. Upstream permits `:` in a key
            // expression, so a wz that cannot declare a format for
            // `demo/temp:c` is a replacement with a hole. Quoting closes it,
            // and `declarations()` writes the pattern back quoted.
            self.rules.push(pattern.to_owned(), target);
            Ok(())
        }

        /// The format for this key expression, if a rule covers it.
        ///
        /// Matching is ZENOH'S OWN (`keyexpr_matches`), not a glob
        /// written here — a second dialect would disagree with the router about
        /// `**` at exactly the interesting cases, which is the argument
        /// [`crate::filter`] already makes for the selector language.
        /// R311y726 — the handle rides along, so a caller that wants to know
        /// which rules applied records it instead of asking a second time.
        ///
        /// R2114 (open-debt item 237) — the returned reference is tied to
        /// `&self` and no longer to `'a`, because a DESCRIBED format lives in
        /// the map. Callers hold a `&'a FormatMap<'a>`, so at every one of them
        /// the two lifetimes are the same and nothing had to change.
        pub fn for_keyexpr(&self, keyexpr: &str) -> Option<(DeclarationId, &dyn PayloadFormat)> {
            let at = self.first_rule_covering(keyexpr)?;
            Some((DeclarationId(at), self.target_format(&self.rules[at].1)))
        }

        /// The rule that WON for this key expression: the first in the order
        /// they were declared that covers it, with which one it was.
        ///
        /// Both this and [`Self::for_keyexpr`] ask `first_rule_covering`, so the
        /// rule a row reports and the format that decoded it come out of one
        /// comparison and cannot name different rules. Matching a second time to
        /// find out which rule fired would be a second opinion on an overlap,
        /// and an overlap is the only case where the answer matters. The pattern
        /// is copied here and not in `for_keyexpr`, which sits on the path every
        /// sample takes and needs only the format.
        pub fn matching_rule(&self, keyexpr: &str) -> Option<RuleMatch<'_>> {
            let at = self.first_rule_covering(keyexpr)?;
            let (pattern, target) = &self.rules[at];
            Some(RuleMatch {
                id: DeclarationId(at),
                rule: MatchedRule {
                    index: at,
                    pattern: pattern.clone(),
                },
                format: self.target_format(target),
            })
        }

        /// The position of the first rule that covers `keyexpr`: the one place
        /// the first-match-wins rule is applied. An encoding rule is not one of
        /// the rules it picks from: see [`Self::encoding_rule_for`].
        fn first_rule_covering(&self, keyexpr: &str) -> Option<usize> {
            self.first_covering_of(keyexpr, false)
        }

        /// The first rule covering `keyexpr` among the encoding rules when
        /// `encoding` is set, and among the others when it is not, as its
        /// position among every rule.
        fn first_covering_of(&self, keyexpr: &str, encoding: bool) -> Option<usize> {
            self.rules.first_covering(keyexpr, |target| {
                matches!(target, RuleTarget::Encoding) == encoding
            })
        }

        /// The ENCODING RULE that covers `keyexpr`, when no other rule does:
        /// the first in the order declared, with which one it was. Its format is
        /// [`ByEncoding`], the token; the format a sample is read with is the
        /// one its declared encoding names ([`chosen_by_encoding`]).
        ///
        /// `None` when a rule that is not an encoding rule covers the key, in
        /// whichever order the two were declared: an operator's rule for a key
        /// is the operator's statement about it, and a publisher's label is
        /// read only where the operator made none.
        pub fn encoding_rule_for(&self, keyexpr: &str) -> Option<RuleMatch<'_>> {
            if self.first_rule_covering(keyexpr).is_some() {
                return None;
            }
            let at = self.first_covering_of(keyexpr, true)?;
            Some(RuleMatch {
                id: DeclarationId(at),
                rule: MatchedRule {
                    index: at,
                    pattern: self.rules[at].0.clone(),
                },
                format: &ByEncoding,
            })
        }

        /// What judging a record end to end needs of these declarations, owned,
        /// for a plane that keeps its judging between calls
        /// ([`crate::e2e_plane`]): every rule's pattern in the order tried, with
        /// the profile of each profile rule, the segment rules with their
        /// profiles and the transfer rules. Empty when no rule binds a key to a
        /// profile or a channel: then no record is a frame or a message of a
        /// transfer, which is decided, and nothing is copied.
        #[cfg(feature = "network-codecs")]
        pub(crate) fn judging_rules(&self) -> crate::e2e_plane::JudgingRules {
            if !self.judges_samples() {
                return crate::e2e_plane::JudgingRules::default();
            }
            // An encoding rule wins no key from a profile rule, so the judging
            // copy leaves it out rather than let it shadow one.
            let rules = self
                .rules
                .iter()
                .filter(|(_, target)| !matches!(target, RuleTarget::Encoding))
                .map(|(pattern, target)| {
                    let profile = match target {
                        RuleTarget::E2e(at) => Some(self.e2e_rules[*at].1.profile().clone()),
                        _ => None,
                    };
                    (pattern.clone(), profile)
                })
                .collect();
            let segments = self
                .segment_rules
                .iter()
                .map(|(pattern, at)| (pattern.clone(), self.segment_profiles[*at].profile.clone()))
                .collect();
            crate::e2e_plane::JudgingRules::new(rules, segments, self.transfer_rules.clone())
        }

        /// R2114 (open-debt item 237) — the DEFINITION one rule was resolved
        /// through, if it was resolved through one.
        ///
        /// So that a run's ledger of what applied marks the definition too: a
        /// described format whose rule fired has been used, and reporting it as
        /// unused would send a reader to delete the thing that decoded their
        /// payload.
        pub fn definition_of(&self, rule: DeclarationId) -> Option<DeclarationId> {
            match self.rules.get(rule.0)?.1 {
                RuleTarget::Described(at) => {
                    Some(DeclarationId(self.rules.len() + self.names.len() + at))
                }
                RuleTarget::E2e(at) => Some(DeclarationId(
                    self.rules.len()
                        + self.names.len()
                        + self.described.len()
                        + self.e2e_rules[at].0,
                )),
                // The schema files it read are marked through
                // `reads_schema_files`: a rule reads all of them, not one.
                RuleTarget::Builtin(_)
                | RuleTarget::Schema(_)
                | RuleTarget::Cdr(_)
                | RuleTarget::Encoding => None,
            }
        }

        /// The end-to-end profile rule that governs `keyexpr`, if the rule that
        /// WINS for it is one.
        ///
        /// The winning rule is the same one [`Self::matching_rule`] picks, from
        /// the same comparison, so a key covered by an earlier `json` rule is not
        /// a profile key even when a later profile rule also covers it. A caller
        /// that judges frames asks this and not a second pattern match of its own.
        pub fn e2e_for_keyexpr(&self, keyexpr: &str) -> Option<E2eRuleMatch<'_>> {
            let at = self.first_rule_covering(keyexpr)?;
            let (pattern, target) = &self.rules[at];
            let RuleTarget::E2e(rule_at) = target else {
                return None;
            };
            Some(E2eRuleMatch {
                id: DeclarationId(at),
                rule: MatchedRule {
                    index: at,
                    pattern: pattern.clone(),
                },
                format: &self.e2e_rules[*rule_at].1,
            })
        }

        /// Whether any rule binds a key to an end-to-end profile. A caller that
        /// judges frames skips the work of finding them when none does.
        pub fn has_e2e_rules(&self) -> bool {
            !self.e2e_rules.is_empty()
        }

        /// Whether anything was DECLARED. A caller renders nothing for an
        /// empty map rather than a heading with no rows under it.
        ///
        /// R2114 (open-debt item 237) — a lone DEFINITION counts. It decodes
        /// nothing on its own, so the tempting reading is that an empty rule
        /// list means nothing to render; but a deployment that described a
        /// format and forgot the rule has made exactly the mistake this run's
        /// "declared and never used" ledger exists to report, and skipping the
        /// render would take that finding away at the one moment it is true.
        pub fn is_empty(&self) -> bool {
            self.rules.is_empty()
                && self.described.is_empty()
                && self.e2e_profiles.is_empty()
                && self.segment_profiles.is_empty()
                && self.segment_rules.is_empty()
                && self.key_bindings.is_empty()
                && self.transfer_protocols.is_empty()
                && self.key_tables.is_empty()
                && self.transfer_rules.is_empty()
        }

        /// The patterns, in the order they are tried.
        pub fn patterns(&self) -> impl Iterator<Item = &str> {
            self.rules.iter().map(|(pattern, _)| pattern.as_str())
        }

        /// R311y720 (PF4) — DECLARE a name for one field path under one
        /// keyexpr pattern.
        ///
        /// # Why the names come from the caller and never from the decoder
        ///
        /// A schemaless walk recovers `1`, `3.2` and their spans, and that is
        /// the whole of what the bytes carry: protobuf's wire format has no
        /// names in it. The register carried this as PF4 -- "field 3 is 3, not
        /// `temperature`" -- and every way of closing it that ENDS in the
        /// analyzer is a way of inventing names, which on a plane whose whole
        /// output is findings is the worst kind of wrong.
        ///
        /// So the name arrives the way `--quic-port` arrives: DECLARED. The
        /// deployment that owns the schema says `demo/**:1=temperature`, this
        /// map carries it, and a reader sees `1 temperature` where a
        /// declaration covers the path and a bare `1` where none does. Nothing
        /// is guessed and nothing is silently renamed.
        ///
        /// Keyed by (pattern, path) rather than by path alone, because a field
        /// number means different things under different topics -- one
        /// deployment's `1` is a temperature and another's is a sequence
        /// number, and a global table would rename both.
        pub fn name_field(
            &mut self,
            pattern: &str,
            path: &str,
            name: &str,
        ) -> Result<(), FormatMapError> {
            require_keyexpr(pattern)?;
            // R2111 (item 462) — removed with its twin above, and for the same
            // reason. This door had the identical refusal, so BOTH spellings
            // were shut against a colon-bearing topic.
            if path.is_empty() || name.is_empty() {
                return Err(FormatMapError::EmptyFieldName(pattern.to_owned()));
            }
            self.names.push(pattern, path, name);
            Ok(())
        }

        /// The declared name for `path` under `keyexpr`, if one was given.
        ///
        /// First match wins, on the same rule [`Self::for_keyexpr`] states: a
        /// later, more specific declaration cannot quietly override an earlier
        /// one, so the order a reader typed is the order that applies.
        /// R311y726 — the handle rides along, for the reason
        /// [`Self::for_keyexpr`] states.
        pub fn field_name(&self, keyexpr: &str, path: &str) -> Option<(DeclarationId, &str)> {
            let at = self.names.first(keyexpr, path)?;
            Some((DeclarationId(self.rules.len() + at), self.names.at(at)))
        }

        /// Whether a field is declared UNDER `path` for `keyexpr`: a name whose
        /// path is `path`, a dot, and more. Such a declaration says the field at
        /// `path` holds a message ([`MessagePaths`]).
        ///
        /// Matched the way [`Self::field_name`] matches, by the pattern covering
        /// the keyexpr and by the text of the path, so the two cannot disagree
        /// about which declarations apply to a field.
        pub fn declares_under(&self, keyexpr: &str, path: &str) -> bool {
            self.names.any_under(keyexpr, path)
        }

        /// Whether any field name was declared. A caller that renders the
        /// declaration inventory needs this separately from [`Self::is_empty`]:
        /// names can be declared for a format the built-ins already cover.
        pub fn has_names(&self) -> bool {
            !self.names.is_empty()
        }
    }

    // R311y856 — the SHIPPED decoders, re-exported from the file that holds
    // them so a caller reads one module. See `crate::payload_builtin` for why
    // they moved out of `wz-analyze`.
    pub use crate::payload_builtin::{
        builtin, chosen_by_encoding, ByEncoding, Cbor, Json, Protobuf, Text, BUILTIN_NAMES,
        ENCODING_TOKEN,
    };
    pub use crate::payload_cdr::{CdrFormat, CDR_TOKEN};
    // `MessagePaths` is defined in this module, above `PayloadFormat`.
    // The end-to-end profile format a rule can bind a key to, re-exported for
    // the reason the others are: one module a caller reads.
    pub use crate::e2e_rule::E2eFormat;
    // R2114 (open-debt item 237) — the DESCRIBED format, re-exported the same
    // way and for the same reason: one module a caller reads. `TYPES` is public
    // because the usage text and the header both list the spellings, and a
    // second list would be a second opinion.
    pub use crate::payload_described::{
        readable_field_types_line, DescribedFormat, Kind, LayoutError, TYPES,
    };

    /// R311y856 — ONE SPELLING for a declaration, read here rather than by each
    /// surface that accepts one.
    ///
    /// # The failure this ends
    ///
    /// The two declarations a reader writes -- `demo/**=protobuf` and
    /// `demo/**:1=temperature` -- were parsed by `wz-analyze`'s argument reader
    /// and by nothing else. A SECOND consumption surface could therefore reach
    /// the format seam only by inventing a second dialect, and two dialects for
    /// one declaration disagree exactly where a deployment moves a rule out of
    /// a terminal and into a config file. [`FormatMap::declarations`] already
    /// RENDERS a name declaration as `{pattern}:{path}={name}`, so the
    /// canonical spelling existed and nothing could read it back.
    ///
    /// # How the two kinds are told apart
    ///
    /// A name declaration carries a `:` ahead of its `=`. That is the rule the
    /// command line committed to when it accepted
    /// `--payload-name demo/**:1=temperature`: a key expression is a `/`-joined
    /// run of chunks, and one carrying a `:` is not a key expression this
    /// workspace resolves. Stated because it is the whole of the
    /// discrimination, and a reader must not have to rediscover it from the
    /// parser.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum DeclarationText<'a> {
        /// `<keyexpr>=<format>` -- which decoder reads a topic's payload.
        Rule {
            /// The key expression pattern the rule covers.
            pattern: &'a str,
            /// The format name, which still has to name a decoder this build
            /// carries.
            format: &'a str,
        },
        /// `<keyexpr>:<path>=<name>` -- what one path inside it is called.
        Name {
            /// The key expression pattern the declaration covers.
            pattern: &'a str,
            /// The field path, e.g. `1` or `3.2`.
            path: &'a str,
            /// The name to render for that path.
            name: &'a str,
        },
        /// R2114 (open-debt item 237) — `#<name>=<layout>`, a format this
        /// DEPLOYMENT describes rather than one this build ships.
        ///
        /// It defines a name; a [`DeclarationText::Rule`] is still what binds
        /// that name to traffic. Two lines and not one because a profile is
        /// normally read by several topics, and folding them would make a
        /// deployment repeat its record layout once per rule.
        Definition {
            /// The name rules refer to it by, which may not be one this build
            /// already ships.
            name: &'a str,
            /// The record layout, in `crate::payload_described`'s grammar.
            layout: &'a str,
        },
        /// `#@<file>="<text>"` -- one `.proto` file, which a rule naming a body
        /// schema (`protobuf@pkg.Pose`) reads by its types.
        ///
        /// Told from a definition by BOTH marks: the name opens with
        /// [`crate::e2e_rule::SCHEMA_MARK`] and the value with `"`, the opening
        /// of a JSON string. A format definition reads the same as before this
        /// kind existed unless its name opens with `@` AND its layout's first
        /// field name opens with a quote.
        SchemaFile {
            /// The file's name, quoted as the dialect quotes a field, without
            /// the `@`.
            name: &'a str,
            /// The file's text as one JSON string, as written.
            text: &'a str,
        },
        /// `#%<id>=<keyexpr>` -- the key a fixed key id names
        /// ([`DeclarationKind::KeyBinding`]).
        ///
        /// Told from a definition by its name: [`KEY_ID_MARK`] and then decimal
        /// digits and nothing else. A format definition reads the same as before
        /// this kind existed unless its name is `%` followed by digits only.
        KeyBinding {
            /// The id, as the wire writes it in a reference.
            id: u64,
            /// The key expression, quoted as the dialect quotes a field.
            keyexpr: &'a str,
        },
    }

    impl DeclarationText<'_> {
        /// Which kind this is, in the vocabulary [`Declaration`] reports.
        pub fn kind(&self) -> DeclarationKind {
            match self {
                Self::Rule { .. } => DeclarationKind::FormatRule,
                Self::Name { .. } => DeclarationKind::FieldName,
                Self::Definition { .. } => DeclarationKind::FormatDefinition,
                Self::SchemaFile { .. } => DeclarationKind::SchemaFile,
                Self::KeyBinding { .. } => DeclarationKind::KeyBinding,
            }
        }
    }

    /// The character that, after the definition mark `#`, opens the name of a key binding
    /// (`#%7=demo/sensor`): `%` reads as "number", and the digits that follow
    /// are the id.
    pub const KEY_ID_MARK: char = '%';

    /// The character a JSON string opens with: what a schema file's value
    /// opens with ([`DeclarationText::SchemaFile`]).
    const SCHEMA_TEXT_OPEN: char = '"';

    /// R311y884 — how a declaration is WRITTEN, once.
    ///
    /// [`parse_declaration`] is the reader and this is its mirror, so the
    /// spelling has one definition instead of one per writer. Open-debt item
    /// 235 is what it closes: the same declaration was spelled in three places
    /// -- the parser above, [`FormatMap::declarations`], and `wz-analyze`'s
    /// refusal note -- and nothing compared them, so `FormatMap::declarations`
    /// reported a `FormatRule` as the bare pattern. That is documented as "How
    /// the reader wrote it" and it is not: it carries no `=`, so the reader's
    /// own grammar rejects it.
    ///
    /// Not a `Display` impl, because the round trip is the contract and a
    /// `Display` invites a `{:?}`-shaped near-miss to be used instead. The
    /// contract is asserted rather than described:
    /// `parse_declaration(&declaration_text(d)) == d`.
    pub fn declaration_text(d: &DeclarationText<'_>) -> String {
        match *d {
            DeclarationText::Rule { pattern, format } => alloc::format!("{pattern}={format}"),
            DeclarationText::Name {
                pattern,
                path,
                name,
            } => alloc::format!("{pattern}:{path}={name}"),
            DeclarationText::Definition { name, layout } => {
                alloc::format!("{DEFINE}{name}={layout}")
            }
            DeclarationText::SchemaFile { name, text } => {
                alloc::format!("{DEFINE}{}{name}={text}", crate::e2e_rule::SCHEMA_MARK)
            }
            DeclarationText::KeyBinding { id, keyexpr } => {
                alloc::format!("{DEFINE}{KEY_ID_MARK}{id}={keyexpr}")
            }
        }
    }

    /// The character that quotes the two the grammar reserves.
    ///
    /// R2111 (open-debt item 462) — and it is NOT chosen for being a character
    /// a key expression cannot carry, because MEASURED against upstream there
    /// is no such character. `zenoh-keyexpr`'s validator
    /// (`key_expr/borrowed.rs`, the `TryFrom<&str>` character loop) refuses
    /// exactly `#`, `?`, an unbound `$` and a bare `*`; every other byte is
    /// legal inside a chunk, backslash included.
    ///
    /// That measurement is what rules OUT the shape the register proposed —
    /// move the discriminator to a character canon rejects — twice over. It
    /// breaks every declaration already written, and it binds this grammar to
    /// an upstream fact that can widen: wz is zenoh's REPLACEMENT, so a canon
    /// that admits `#` tomorrow would force the same break again. Quoting is
    /// immune to that, because doubling resolves the ambiguity without needing
    /// any character to be unavailable.
    const ESCAPE: char = '\\';

    /// R2114 (open-debt item 237) — the character that marks a DEFINITION, at
    /// the head of a line and nowhere else.
    ///
    /// Quotable like every other reserved character, and that is the point: the
    /// note on [`ESCAPE`] rules out picking a discriminator for being one
    /// canon rejects, and a new spelling must not reintroduce that bet. `#`
    /// happens to be a character upstream refuses inside a chunk TODAY, so no
    /// declaration already written changes meaning; if canon widens tomorrow,
    /// `\#topic=cbor` is the rule about a topic named `#topic` and nothing
    /// breaks. The marker is read at position 0 only, so a `#` anywhere else
    /// needs no quoting to be itself.
    const DEFINE: char = '#';

    /// The character an end-to-end profile description begins with, and so the
    /// one that tells `#name={...}` from `#name=<record layout>`: the layout
    /// grammar has no `{`.
    const E2E_PROFILE_OPEN: char = '{';

    /// Write `s` so [`unescape_field`] reads it back, whatever it contains.
    ///
    /// All four of [`ESCAPE`], `:`, `=` and [`DEFINE`] are quoted, not just the
    /// one a given position needs. The alternative is a per-field rule ("`:`
    /// matters in a scope, `#` matters at the head of a line") and a reader
    /// would then have to know which field it is looking at to know what a
    /// backslash meant.
    pub(crate) fn escape_field(s: &str) -> String {
        let mut out = String::with_capacity(s.len());
        for c in s.chars() {
            if c == ESCAPE || c == ':' || c == '=' || c == DEFINE {
                out.push(ESCAPE);
            }
            out.push(c);
        }
        out
    }

    /// Read a quoted field back. `None` when the quoting is malformed.
    ///
    /// A trailing lone [`ESCAPE`] and a quote of anything other than the four
    /// reserved characters are both REFUSED rather than passed through. Passing
    /// them through would make `a\b` and `ab` the same declaration, so a
    /// pattern an operator typed would silently match a different topic — the
    /// class of failure this whole grammar's refusals exist for.
    fn unescape_field(s: &str) -> Option<String> {
        let mut out = String::with_capacity(s.len());
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            if c != ESCAPE {
                out.push(c);
                continue;
            }
            match chars.next() {
                Some(q) if q == ESCAPE || q == ':' || q == '=' || q == DEFINE => out.push(q),
                _ => return None,
            }
        }
        Some(out)
    }

    /// [`str::rsplit_once`] that ignores a separator the writer quoted.
    ///
    /// Scanning is LEFT to right even though the answer is the last match,
    /// because whether a character is quoted is a fact about what precedes it —
    /// a right-to-left scan cannot tell `\:` from a `:` after a quoted
    /// backslash (`\\:`), and would split the second one in the wrong place.
    fn rsplit_once_unescaped(s: &str, sep: char) -> Option<(&str, &str)> {
        let mut at = None;
        let mut quoted = false;
        for (i, c) in s.char_indices() {
            if quoted {
                quoted = false;
            } else if c == ESCAPE {
                quoted = true;
            } else if c == sep {
                at = Some(i);
            }
        }
        at.map(|i| (&s[..i], &s[i + sep.len_utf8()..]))
    }

    /// [`str::split_once`] that ignores a separator the writer quoted: the FIRST
    /// unquoted `sep`, where [`rsplit_once_unescaped`] answers the last.
    fn split_once_unescaped(s: &str, sep: char) -> Option<(&str, &str)> {
        let mut quoted = false;
        for (i, c) in s.char_indices() {
            if quoted {
                quoted = false;
            } else if c == ESCAPE {
                quoted = true;
            } else if c == sep {
                return Some((&s[..i], &s[i + sep.len_utf8()..]));
            }
        }
        None
    }

    /// Read one declaration line.
    ///
    /// The line is taken WHOLE and never trimmed: a pattern with a trailing
    /// space matches nothing, and silently trimming it would hide that from the
    /// reader who typed it.
    pub fn parse_declaration(line: &str) -> Result<DeclarationText<'_>, FormatMapError> {
        let bad = || FormatMapError::NotADeclaration(line.to_owned());
        // R2114 (open-debt item 237) — a DEFINITION, read before the two
        // spellings below because its marker is at position 0 and theirs are
        // separators anywhere. A quoted head (`\#a=cbor`) is not a definition,
        // and falls through to the rule branch with the quote intact for
        // `FormatMap::declare` to strip -- which is why this looks at the raw
        // line rather than at an unquoted one.
        if let Some(rest) = line.strip_prefix(DEFINE) {
            // An end-to-end profile description is JSON, and JSON may hold an
            // `=` inside a string, which the LAST-separator rule below would cut
            // at. So the name is what precedes the FIRST unquoted `=`, and the
            // line is a profile definition when what follows opens with `{`.
            // The record-layout grammar has no `{`, so no layout line changes
            // meaning.
            if let Some((name, value)) = split_once_unescaped(rest, '=') {
                // A key binding: `#%<digits>=<keyexpr>`. The digits are the
                // whole name, so `#%7x=...` stays a definition named `%7x`. A
                // run of digits too long for an id is a binding that names no
                // id, and is refused rather than read as a format's name.
                if let Some(digits) = name.strip_prefix(KEY_ID_MARK) {
                    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                        let id = digits.parse::<u64>().map_err(|_| bad())?;
                        if value.is_empty() {
                            return Err(bad());
                        }
                        return Ok(DeclarationText::KeyBinding { id, keyexpr: value });
                    }
                }
                // A schema file: `#@<file>="<text>"`. Split at the first `=`
                // for the profile's reason: the text is JSON and may hold one.
                if let Some(file) = name.strip_prefix(crate::e2e_rule::SCHEMA_MARK) {
                    if value.starts_with(SCHEMA_TEXT_OPEN) {
                        if file.is_empty() {
                            return Err(bad());
                        }
                        return Ok(DeclarationText::SchemaFile {
                            name: file,
                            text: value,
                        });
                    }
                }
                if value.starts_with(E2E_PROFILE_OPEN) {
                    if name.is_empty() {
                        return Err(bad());
                    }
                    return Ok(DeclarationText::Definition {
                        name,
                        layout: value,
                    });
                }
            }
            let (name, layout) = rsplit_once_unescaped(rest, '=').ok_or_else(bad)?;
            if name.is_empty() || layout.is_empty() {
                return Err(bad());
            }
            return Ok(DeclarationText::Definition { name, layout });
        }
        // R2111 (open-debt item 462) — the LAST UNQUOTED separator, at both
        // levels. `demo/temp\:c=cbor` is now a rule about the topic
        // `demo/temp:c`, which no spelling of this grammar could express
        // before: the `:` split ate it and the line read back as a field name
        // for `demo/temp`. The fields stay in QUOTED form here -- this type is
        // the text spelling, and [`FormatMap::declare`] is the boundary that
        // reads it back.
        let (scope, value) = rsplit_once_unescaped(line, '=').ok_or_else(bad)?;
        match rsplit_once_unescaped(scope, ':') {
            Some((pattern, path)) => {
                if pattern.is_empty() || path.is_empty() || value.is_empty() {
                    return Err(bad());
                }
                Ok(DeclarationText::Name {
                    pattern,
                    path,
                    name: value,
                })
            }
            None => {
                if scope.is_empty() || value.is_empty() {
                    return Err(bad());
                }
                Ok(DeclarationText::Rule {
                    pattern: scope,
                    format: value,
                })
            }
        }
    }

    /// R311y856 — one declaration that could not be installed, and WHERE.
    ///
    /// The line index rides along because a caller that hands over a whole
    /// declaration TEXT has no other way to point at the offending line, and
    /// making it bisect its own configuration is the failure R311y854 named
    /// when it gave the selector a diagnostic of its own.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DeclarationError {
        /// Which line, counting every line of the text from 0 -- blank ones
        /// included, so the number indexes what the caller sent.
        pub line: usize,
        /// The line itself, quoted back.
        pub text: String,
        /// Why it was refused.
        pub error: FormatMapError,
    }

    impl core::fmt::Display for DeclarationError {
        fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
            write!(f, "line {}: {}", self.line, self.error)
        }
    }

    impl<'a> FormatMap<'a> {
        /// R311y856 — install ONE declaration written in the canonical
        /// spelling.
        ///
        /// The format name is resolved against this build's [`builtin`]
        /// registry, and an unknown one is REFUSED rather than skipped: a rule
        /// silently dropped leaves the reader believing their decoder is live
        /// while every payload still renders as bytes. That is the refusal
        /// `--payload-format` has made since R311y699, moved here so both
        /// surfaces make it.
        pub fn declare(&mut self, line: &str) -> Result<DeclarationKind, FormatMapError> {
            self.declare_described(line).map(|read| read.kind)
        }

        /// [`Self::declare`], answering WHAT THE LINE WAS READ AS and not only
        /// which kind.
        ///
        /// The key as read (quotes removed) and, for a rule, its position among
        /// the rules. A reader who typed `a\=b=protobuf` and `a:b=protobuf` was
        /// told `installed: 1` for both and could not learn that the first is a
        /// rule about the topic `a=b` and the second names a field `b` under
        /// `a`; this is the answer `wz_dissect_declarations_diagnose` hands back
        /// per line. `declare` is a projection of it, so there is one reader of
        /// a line.
        pub fn declare_described(&mut self, line: &str) -> Result<DeclaredLine, FormatMapError> {
            // R2111 (open-debt item 462) — THE BOUNDARY. `parse_declaration`
            // answers in the TEXT spelling, where the reserved characters are
            // quoted; a `FormatMap` holds patterns as an operator means them.
            // Unquoting here rather than in the parser is what lets
            // `DeclarationText` keep borrowing the line, and it puts one
            // conversion between the two spellings instead of one per caller.
            let unquote = |s: &str| {
                unescape_field(s).ok_or_else(|| FormatMapError::NotADeclaration(line.to_owned()))
            };
            // The KEY is read quoted, and a bare separator in it is refused: see
            // `FormatMapError::UnquotedSeparator`.
            let key_is_quoted = |key: &str| match bare_separator(key) {
                Some((offset, separator)) => Err(FormatMapError::UnquotedSeparator {
                    key: key.to_owned(),
                    offset,
                    separator,
                }),
                None => Ok(()),
            };
            match parse_declaration(line)? {
                DeclarationText::Rule { pattern, format } => {
                    key_is_quoted(pattern)?;
                    let (pattern, format) = (unquote(pattern)?, unquote(format)?);
                    // A segment rule is written as a format rule is and counted
                    // among the segment rules, the list it lands in.
                    if self.segment_profile_named(&format).is_some() {
                        let index = self.segment_rules.len();
                        self.insert_named(&pattern, &format)?;
                        return Ok(DeclaredLine {
                            kind: DeclarationKind::SegmentRule,
                            pattern: Some(pattern),
                            rule_index: Some(index),
                            file: None,
                        });
                    }
                    // And a transfer rule among the transfer rules.
                    if self.names_a_transfer(&format) {
                        let index = self.transfer_rules.len();
                        self.insert_named(&pattern, &format)?;
                        return Ok(DeclaredLine {
                            kind: DeclarationKind::TransferChannel,
                            pattern: Some(pattern),
                            rule_index: Some(index),
                            file: None,
                        });
                    }
                    // The rule lands at the end, so its position is the count
                    // before it; a refusal leaves the count where it was.
                    let index = self.rules.len();
                    // R2114 (open-debt item 237) — resolved by NAME against the
                    // map, which is the only thing that can see a described
                    // format. `builtin` alone stood here, and that is precisely
                    // the door a deployment could not get through.
                    self.insert_named(&pattern, &format)?;
                    Ok(DeclaredLine {
                        kind: DeclarationKind::FormatRule,
                        pattern: Some(pattern),
                        rule_index: Some(index),
                        file: None,
                    })
                }
                DeclarationText::Definition { name, layout } => {
                    let name = unquote(name)?;
                    self.define(&name, layout)?;
                    let kind = if self.transfer_protocol_named(&name).is_some() {
                        DeclarationKind::TransferProtocol
                    } else if self.key_table_named(&name).is_some() {
                        DeclarationKind::KeyTable
                    } else {
                        DeclarationKind::FormatDefinition
                    };
                    Ok(DeclaredLine {
                        kind,
                        pattern: None,
                        rule_index: None,
                        file: None,
                    })
                }
                DeclarationText::SchemaFile { name, text } => {
                    let name = unquote(name)?;
                    self.define_schema_file(&name, text)?;
                    Ok(DeclaredLine {
                        kind: DeclarationKind::SchemaFile,
                        pattern: None,
                        rule_index: None,
                        file: Some(name),
                    })
                }
                DeclarationText::KeyBinding { id, keyexpr } => {
                    let keyexpr = unquote(keyexpr)?;
                    self.bind_key_id(id, &keyexpr)?;
                    // The key is what the line binds, so it is reported where
                    // a rule reports its pattern.
                    Ok(DeclaredLine {
                        kind: DeclarationKind::KeyBinding,
                        pattern: Some(keyexpr),
                        rule_index: None,
                        file: None,
                    })
                }
                DeclarationText::Name {
                    pattern,
                    path,
                    name,
                } => {
                    key_is_quoted(pattern)?;
                    let (pattern, path, name) = (unquote(pattern)?, unquote(path)?, unquote(name)?);
                    self.name_field(&pattern, &path, &name)?;
                    Ok(DeclaredLine {
                        kind: DeclarationKind::FieldName,
                        pattern: Some(pattern),
                        rule_index: None,
                        file: None,
                    })
                }
            }
        }

        /// R311y856 — install a whole declaration TEXT, one per line, and
        /// answer how many were installed.
        ///
        /// Blank lines are skipped and nothing else is: a line this reader does
        /// not understand STOPS the install and names itself, because the
        /// alternative is a map quietly smaller than the text that built it --
        /// which is the same silence [`FormatMap::declare`] refuses one
        /// declaration at a time.
        /// R2114 (open-debt item 237) — TWO PASSES, definitions first.
        ///
        /// So that a definition may sit anywhere in the text. The alternative
        /// is line order, and line order would have made the two consumption
        /// surfaces disagree: the command line collects its flags into groups
        /// before it builds a map, so a config file whose definition happens to
        /// be at the bottom would install there and fail here. One rule, both
        /// surfaces -- which is the property `analysis_surface_parity.py`
        /// exists to hold.
        pub fn declare_all(&mut self, text: &str) -> Result<usize, DeclarationError> {
            self.declare_all_described(text).map(|read| read.len())
        }

        /// [`Self::declare_all`], answering how every installed line was READ,
        /// in the order of the text.
        ///
        /// The order of the TEXT and not of installation: definitions are
        /// installed first (see above), and a list that followed that would
        /// hand a consumer the lines in an order it did not send them in. The
        /// number in each entry is the line's index counting every line of the
        /// text from 0, blank ones included, which is the number a
        /// [`DeclarationError`] carries for a refused one.
        pub fn declare_all_described(
            &mut self,
            text: &str,
        ) -> Result<Vec<(usize, DeclaredLine)>, DeclarationError> {
            let mut installed = Vec::new();
            for definitions_pass in [true, false] {
                for (at, line) in text.lines().enumerate() {
                    if line.is_empty() {
                        continue;
                    }
                    let bad = |error| DeclarationError {
                        line: at,
                        text: line.to_owned(),
                        error,
                    };
                    // A line that is not a declaration at all is refused on the
                    // FIRST pass, so the diagnostic points at the first bad
                    // line rather than at the first bad line that is not a
                    // definition.
                    // A schema file is installed with the definitions, so a
                    // rule naming a body schema finds every file wherever the
                    // text puts it.
                    let is_definition = matches!(
                        parse_declaration(line).map_err(bad)?,
                        DeclarationText::Definition { .. } | DeclarationText::SchemaFile { .. }
                    );
                    if is_definition != definitions_pass {
                        continue;
                    }
                    let read = self.declare_described(line).map_err(bad)?;
                    installed.push((at, read));
                }
            }
            installed.sort_by_key(|(at, _)| *at);
            Ok(installed)
        }
    }

    /// What one installed declaration line was READ as. See
    /// [`FormatMap::declare_described`].
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct DeclaredLine {
        /// Which kind of declaration the line was.
        pub kind: DeclarationKind,
        /// The key expression as read, with its quoting removed. `Some` for a
        /// rule and for a field name, `None` for a format definition, which has
        /// no key.
        pub pattern: Option<String>,
        /// A rule's position among the format rules, from 0, in the order they
        /// are tried: the number [`MatchedRule::index`] reports when it wins.
        /// A segment rule's position is among the SEGMENT rules, the list it is
        /// tried in. `Some` for a rule only.
        pub rule_index: Option<usize>,
        /// The name of the file a schema file line declares, as read. `Some`
        /// for that kind only.
        pub file: Option<String>,
    }

    /// The first `:` or `=` in a KEY, in its quoted form, that is not preceded by
    /// the quoting backslash, and where.
    ///
    /// Scanned left to right for the reason [`rsplit_once_unescaped`] gives: a
    /// backslash quotes the character after it, so whether a character is quoted
    /// is a fact about what precedes it.
    fn bare_separator(written: &str) -> Option<(usize, char)> {
        let mut quoted = false;
        for (at, c) in written.char_indices() {
            if quoted {
                quoted = false;
            } else if c == ESCAPE {
                quoted = true;
            } else if c == ':' || c == '=' {
                return Some((at, c));
            }
        }
        None
    }
}

#[cfg(test)]
mod format_definition_tests {
    use super::formats::*;
    use alloc::string::{String, ToString};

    /// R2114 (open-debt item 237) — THE ROUND TRIP REACHES THE THIRD SPELLING.
    ///
    /// `parse_declaration(&declaration_text(d)) == d` is the contract the other
    /// two answer to, and a spelling added without it is one the map can render
    /// into a line that reads back as something else -- which is what item 462
    /// spent a round paying for.
    #[test]
    fn a_definition_reads_back_as_itself() {
        for line in [
            "#profile=a:u8",
            "#e2e-1=crc:u16be,counter:u8,data:rest",
            // A name carrying every character the grammar reserves, quoted.
            "#odd\\:name=a:u8",
            "#odd\\=name=a:u8",
            "#odd\\#name=a:u8",
            "#odd\\\\name=a:u8",
        ] {
            let parsed = parse_declaration(line).unwrap_or_else(|e| panic!("{line}: {e}"));
            assert!(
                matches!(parsed, DeclarationText::Definition { .. }),
                "{line} must read as a definition"
            );
            assert_eq!(declaration_text(&parsed), line, "{line} must write back");
        }
    }

    /// R2114 (open-debt item 237) — A QUOTED HEAD IS A TOPIC, NOT A DEFINITION.
    ///
    /// The marker is at position 0 and quotable, which is the property that
    /// keeps this grammar off the bet item 462 refused: `#` is a character
    /// upstream's keyexpr canon rejects TODAY, and if it ever admits one, a
    /// rule about that topic is still writable.
    #[test]
    fn a_quoted_marker_is_a_rule_about_a_topic_that_starts_with_it() {
        let parsed = parse_declaration("\\#topic=cbor").expect("a declaration");
        match parsed {
            DeclarationText::Rule { pattern, format } => {
                assert_eq!(pattern, "\\#topic");
                assert_eq!(format, "cbor");
            }
            other => panic!("expected a rule, got {other:?}"),
        }
    }

    /// R2114 (open-debt item 237) — A DEFINITION IS RESOLVED BY A RULE, AND THE
    /// TWO MAY BE WRITTEN IN EITHER ORDER.
    ///
    /// Order-independence is not a convenience: the command line collects its
    /// flags into groups before it builds a map, so a text whose definition sat
    /// last would install on one surface and fail on the other. One rule, both
    /// surfaces.
    ///
    /// The rule here is a plain key, not `demo/**`: what this measures is the
    /// ORDER the two lines are written in, and a wildcard would tie that to
    /// `filter-wildcards` — which the `--no-default-features` lane does not
    /// build, so the property would go unmeasured in exactly the build most
    /// likely to break it. Wildcard matching has its own test below, gated.
    #[test]
    fn a_definition_binds_whichever_side_of_its_rule_it_is_written_on() {
        for text in [
            "#profile=a:u8\ndemo/a=profile",
            "demo/a=profile\n#profile=a:u8",
        ] {
            let mut map = FormatMap::new();
            assert_eq!(
                map.declare_all(text).map_err(|e| e.to_string()),
                Ok(2),
                "{text}"
            );
            let (_, format) = map.for_keyexpr("demo/a").expect("the rule covers it");
            assert_eq!(format.name(), "profile", "{text}");
        }
    }

    /// An ENCODING RULE is a rule written as any rule is, read back as itself,
    /// and consulted only for a key no other rule covers, in either order; its
    /// token is refused as the name of a definition.
    /// Its rules are wildcards, which a build without `filter-wildcards` refuses.
    #[test]
    #[cfg(feature = "filter-wildcards")]
    fn an_encoding_rule_yields_every_key_another_rule_covers() {
        for (text, other_at) in [
            ("**=encoding\ndemo/a=json", 1),
            ("demo/a=json\n**=encoding", 0),
        ] {
            let mut map = FormatMap::new();
            map.declare_all(text).expect("two rules");
            assert!(map.encoding_rule_for("demo/a").is_none(), "{text}");
            let won = map.matching_rule("demo/a").expect("the json rule");
            assert_eq!((won.rule.index, won.format.name()), (other_at, "json"));
            let fallback = map.encoding_rule_for("other/b").expect("the encoding rule");
            assert_eq!(fallback.rule.pattern, "**");
            assert_eq!(fallback.format.name(), ENCODING_TOKEN);
            assert!(map.matching_rule("other/b").is_none(), "{text}");
            let texts: alloc::vec::Vec<String> =
                map.declarations().into_iter().map(|d| d.text).collect();
            assert!(texts.contains(&String::from("**=encoding")), "{texts:?}");
        }
        let mut map = FormatMap::new();
        let taken = map.declare("#encoding=a:u8").expect_err("the token's name");
        assert!(
            taken.to_string().contains("already a format name"),
            "{taken}"
        );
    }

    /// R2114 (open-debt item 237) — the refusals, each with the reason a reader
    /// acts on.
    #[test]
    fn a_definition_is_refused_for_reasons_a_reader_can_act_on() {
        let mut map = FormatMap::new();
        // A name this build already ships.
        let taken = map.declare("#json=a:u8").expect_err("a shipped name");
        assert!(
            taken.to_string().contains("already a format name"),
            "{taken}"
        );
        // The same name twice.
        map.declare("#p=a:u8").expect("the first");
        let again = map.declare("#p=b:u8").expect_err("a second definition");
        assert!(
            again.to_string().contains("already a format name"),
            "{again}"
        );
        // A layout the grammar cannot read, named with the format it was for.
        let bad = map.declare("#q=a:u24le").expect_err("an unknown type");
        assert!(
            bad.to_string().contains("`q`") && bad.to_string().contains("u24le"),
            "{bad}"
        );
        // And a rule naming nothing, whose message must list the DESCRIBED
        // names beside the shipped ones -- a deployment told only about the
        // built-ins would read it as "your format does not exist".
        let missing = map.declare("demo/**=nope").expect_err("an unknown format");
        assert!(
            missing.to_string().contains("available:") && missing.to_string().contains("p"),
            "the refusal must name what this RUN has: {missing}"
        );
    }

    /// R2114 (open-debt item 237) — a lone definition is not an EMPTY map.
    ///
    /// A deployment that described a format and forgot the rule has made
    /// exactly the mistake the "declared and never used" ledger reports, and a
    /// map that called itself empty would take the finding away at the one
    /// moment it is true.
    #[test]
    fn a_definition_with_no_rule_is_still_something_declared() {
        let mut map = FormatMap::new();
        map.declare("#p=a:u8").expect("a definition");
        assert!(!map.is_empty(), "a described format is a declaration");
        let declarations = map.declarations();
        assert_eq!(declarations.len(), 1);
        assert_eq!(declarations[0].kind, DeclarationKind::FormatDefinition);
        assert_eq!(declarations[0].text, "#p=a:u8");
    }

    /// R2114 (open-debt item 237) — the definition a rule resolved THROUGH has
    /// a handle, so a run's ledger can mark it used.
    ///
    /// Plain keys rather than `demo/**` for the same reason as the
    /// order-independence test above: the handle is what is being measured, and
    /// a wildcard would make the measurement need `filter-wildcards`.
    #[test]
    fn a_rule_points_back_at_the_definition_it_resolved_through() {
        let mut map = FormatMap::new();
        map.declare("#p=a:u8").expect("a definition");
        map.declare("demo/a=p").expect("a rule on it");
        map.declare("other/a=json").expect("a rule on a built-in");
        let (described, _) = map.for_keyexpr("demo/a").expect("covered");
        let (shipped, _) = map.for_keyexpr("other/a").expect("covered");
        let definition = map
            .definition_of(described)
            .expect("a described rule names its definition");
        assert!(
            map.definition_of(shipped).is_none(),
            "a built-in rule has no definition to name"
        );
        // And the handle is the DEFINITION's, so a ledger marking it lines up
        // with what `declarations()` reports.
        let listed = map.declarations();
        let row = listed
            .iter()
            .find(|d| d.id == definition)
            .expect("the handle is one of the reported declarations");
        assert_eq!(row.kind, DeclarationKind::FormatDefinition);
    }

    /// R2114 (open-debt item 237) — a described format DECODES through the map,
    /// with the pattern unquoted at the one boundary that unquotes.
    #[test]
    fn the_map_decodes_a_colon_bearing_topic_with_a_described_format() {
        let mut map = FormatMap::new();
        map.declare("#profile=counter:u16be,tail:rest")
            .expect("a definition");
        map.declare("demo/temp\\:c=profile").expect("a quoted rule");
        let (_, format) = map
            .for_keyexpr("demo/temp:c")
            .expect("the unquoted pattern covers the topic");
        let fields = format.decode(&[0x01, 0x2c, 0xff]).expect("a record");
        assert_eq!(fields[0].path, "counter");
        assert_eq!(fields[0].value, "300");
        assert_eq!(fields[1].value, "ff");
        // Round trip: what the map reports reads back as the same rule.
        let texts: alloc::vec::Vec<String> =
            map.declarations().into_iter().map(|d| d.text).collect();
        assert!(
            texts.contains(&String::from("demo/temp\\:c=profile")),
            "the rule is written back quoted: {texts:?}"
        );
    }
}

#[cfg(test)]
mod format_map_tests {
    use super::formats::*;
    use alloc::borrow::ToOwned;
    use alloc::string::ToString;

    /// A format that claims every byte, so a test can tell WHICH rule fired
    /// without depending on any real decoder.
    struct Marker(&'static str);

    impl PayloadFormat for Marker {
        fn name(&self) -> &str {
            self.0
        }
        fn decode(
            &self,
            payload: &[u8],
        ) -> Result<alloc::vec::Vec<PayloadField>, PayloadFormatError> {
            Ok(alloc::vec![PayloadField {
                path: alloc::string::String::from(self.0),
                name: None,
                size: None,
                value: alloc::format!("{} byte(s)", payload.len()),
                start: 0,
                end: payload.len(),
                typed: None,
            }])
        }
    }

    /// R311y699 ([REDACTED-REQ]) — the mapping is ZENOH'S keyexpr dialect, and the
    /// first matching rule wins.
    ///
    /// Both halves matter and a test of either alone would pass on a wrong
    /// build: a map that matched literally would answer `None` for `demo/a`
    /// under `demo/**`, and one that took the LAST match would hand a specific
    /// topic to the subtree's decoder.
    ///
    /// ⚠ Gated on the wildcard feature because in a build without it `insert`
    /// REFUSES `demo/**` — which is this module's own rule, measured: the first
    /// version of this test panicked in the `--no-default-features` lane, which
    /// is exactly the signal that the refusal is real rather than decorative.
    /// The insertion-order half runs in every build below.
    #[test]
    #[cfg(feature = "filter-wildcards")]
    fn a_rule_is_matched_by_zenohs_own_keyexpr_dialect_in_insertion_order() {
        let specific = Marker("specific");
        let subtree = Marker("subtree");
        let mut map = FormatMap::new();
        map.insert("demo/temperature", &specific)
            .expect("a literal");
        map.insert("demo/**", &subtree).expect("a wildcard");

        assert_eq!(
            map.for_keyexpr("demo/temperature").map(|(_, f)| f.name()),
            Some("specific"),
            "the specific rule is ahead of the subtree that also covers it"
        );
        assert_eq!(
            map.for_keyexpr("demo/pressure").map(|(_, f)| f.name()),
            Some("subtree"),
            "and `**` matches a sibling, which a literal comparison would not"
        );
        assert_eq!(
            map.for_keyexpr("other/thing").map(|(_, f)| f.name()),
            None,
            "a keyexpr no rule covers has no format"
        );
    }

    /// R311y884 — every declaration this map REPORTS must be one the reader can
    /// read back, and the two halves must be spelled by the same code.
    ///
    /// `Declaration::text` is documented as "How the reader wrote it", and for a
    /// `FieldName` it was: `{pattern}:{path}={name}`, the spelling
    /// `parse_declaration` accepts. For a `FormatRule` it was the bare pattern —
    /// no `=`, no format, and therefore not a declaration at all by the reader's
    /// own grammar. Three places spelled one thing (open-debt item 235): the
    /// parser, this render, and `wz-analyze`'s refusal note, and nothing
    /// compared them.
    ///
    /// A ROUND TRIP is the comparison, and it is stronger than any census of
    /// spellings: it asks the writer and the reader to agree on the same string
    /// without either being told what the string should look like.
    #[test]
    fn every_declaration_reported_can_be_read_back_by_the_parser() {
        let proto = Marker("protobuf");
        let mut map = FormatMap::new();
        map.insert("demo/temperature", &proto).expect("a literal");
        map.name_field("demo/temperature", "1", "celsius")
            .expect("a name");

        let declared = map.declarations();
        assert_eq!(declared.len(), 2, "one rule and one name: {declared:?}");
        for d in &declared {
            let back = parse_declaration(&d.text)
                .unwrap_or_else(|e| panic!("`{}` does not read back: {e:?}", d.text));
            assert_eq!(
                back.kind(),
                d.kind,
                "`{}` read back as a different kind",
                d.text
            );
        }
        // And the rule half spells what the reader typed, not half of it.
        let rule = declared
            .iter()
            .find(|d| d.kind == DeclarationKind::FormatRule)
            .expect("a rule");
        assert_eq!(rule.text, "demo/temperature=protobuf");
    }

    /// The round trip above holds for a pattern that carries the character the
    /// two spellings are told apart BY.
    ///
    /// `parse_declaration` decides which spelling it has by looking for a `:`
    /// in the scope, which is a bet that no pattern contains one. Nothing
    /// stated that bet and nothing tested it: the corpus above is
    /// `demo/temperature`, which cannot see it, and this build's pattern
    /// validation refuses an empty pattern and a leading or trailing `/` and
    /// nothing else -- so a colon-bearing pattern INSTALLS.
    ///
    /// Nothing installs that would read back as the other spelling.
    ///
    /// `parse_declaration` decides which spelling it has by looking for a `:`
    /// in the scope, which is a bet that no pattern contains one. Nothing
    /// stated that bet and nothing tested it: the corpus above is
    /// `demo/temperature`, which cannot see it, and pattern validation here
    /// refuses an empty pattern and a leading or trailing `/` and nothing else
    /// -- so before R311y923 a colon-bearing pattern INSTALLED, and
    /// `demo/temp:c=protobuf` was written as a rule and read back as a field
    /// name with nothing reporting it.
    ///
    /// Both surfaces are asserted, because a refusal that only one door makes
    /// is a door the other walks around: the typed API and the line reader
    /// each refuse, and the field-name spelling refuses on the same ground as
    /// the rule spelling.
    /// R2111 (open-debt item 462) — A COLON-BEARING TOPIC IS DECLARABLE, in
    /// BOTH spellings, and reads back as what it was.
    ///
    /// This test used to assert the opposite, and the assertion was right for
    /// its round: with no way to WRITE such a pattern, installing one produced
    /// a line that read back as a different declaration, so R311y923 refused it
    /// and made the loss loud. Loud is not closed. Upstream permits `:` inside
    /// a key expression -- measured in `zenoh-keyexpr`'s own character loop,
    /// which forbids only `#`, `?`, an unbound `$` and a bare `*` -- so a wz
    /// that cannot map a format onto `demo/temp:c` is a replacement with a hole
    /// in it, and item 462 is that hole.
    ///
    /// The round trip is the whole proof, and it is asserted in the direction
    /// that can fail silently: not "the line parses" but "what came back out of
    /// the map is the pattern that went in". A quoting bug that dropped the
    /// backslash would still parse -- as a declaration about a different topic.
    #[test]
    fn a_colon_bearing_pattern_declares_and_reads_back_as_itself() {
        let proto = Marker("protobuf");
        let mut map = FormatMap::new();

        // THE TYPED API takes it as the operator means it: no quoting, because
        // this side is not text.
        map.insert("demo/temp:c", &proto)
            .expect("a colon-bearing pattern is a rule this dialect can hold");
        map.name_field("demo/temp:c", "1", "celsius")
            .expect("and a field name under the same pattern");

        // THE TEXT SIDE quotes it, so each line reads back as its own kind
        // rather than as the other spelling.
        let out = map.declarations();
        assert_eq!(out.len(), 2, "one rule and one name: {out:?}");
        assert_eq!(out[0].text, "demo/temp\\:c=protobuf");
        assert_eq!(out[1].text, "demo/temp\\:c:1=celsius");
        for (d, want) in out
            .iter()
            .zip([DeclarationKind::FormatRule, DeclarationKind::FieldName])
        {
            let back = parse_declaration(&d.text)
                .unwrap_or_else(|e| panic!("`{}` does not read back: {e:?}", d.text));
            assert_eq!(
                back.kind(),
                want,
                "`{}` read back as the other spelling",
                d.text
            );
        }

        // AND THE LINE READER installs the same two from that text, landing on
        // the same patterns. This is the leg that would pass on a reader that
        // silently dropped the quote, so the PATTERN is compared and not just
        // the count.
        let mut round = FormatMap::new();
        for d in &out {
            round.declare(&d.text).unwrap_or_else(|e| {
                panic!("`{}` does not install: {e:?}", d.text);
            });
        }
        assert_eq!(
            round
                .declarations()
                .iter()
                .map(|d| d.text.clone())
                .collect::<alloc::vec::Vec<_>>(),
            out.iter()
                .map(|d| d.text.clone())
                .collect::<alloc::vec::Vec<_>>(),
            "the text a map writes must install into a map that writes the same text"
        );

        // MALFORMED QUOTING IS REFUSED rather than passed through: `a\b` and
        // `ab` must not be the same declaration, or an operator's pattern would
        // silently match a different topic.
        let mut bad = FormatMap::new();
        for line in ["demo/temp\\c=protobuf", "demo/temp\\=protobuf"] {
            assert!(
                bad.declare(line).is_err(),
                "`{line}` quotes nothing and must not install"
            );
        }
    }

    /// The UNQUOTED colon still resolves toward the name spelling, and that is
    /// a decision this round keeps rather than an ambiguity it left behind.
    ///
    /// R2111 (item 462) — `demo/temp:c=protobuf` is a well-formed FIELD NAME
    /// (pattern `demo/temp`, path `c`, name `protobuf`), and it must go on
    /// meaning that: every declaration written before this round is unquoted,
    /// so any other reading would break all of them. What the round adds is a
    /// way to say the OTHER thing -- `demo/temp\:c=protobuf` -- which no
    /// spelling could express before. Zero existing lines change meaning, which
    /// is the property that made quoting an extension rather than a break.
    #[test]
    fn an_unquoted_colon_still_reads_as_the_field_name_spelling() {
        let proto = Marker("protobuf");
        let mut map = FormatMap::new();

        assert_eq!(
            map.declare("demo/temp:c=protobuf"),
            Ok(DeclarationKind::FieldName),
            "the dialect reads an UNQUOTED colon in the scope as the name spelling"
        );
        let named = map.declarations();
        assert_eq!(named.len(), 1, "one name: {named:?}");
        assert_eq!(named[0].text, "demo/temp:c=protobuf");
        let back = parse_declaration(&named[0].text)
            .unwrap_or_else(|e| panic!("`{}` does not read back: {e:?}", named[0].text));
        assert_eq!(
            back.kind(),
            DeclarationKind::FieldName,
            "and it reads back as the kind it was installed as"
        );

        let mut map = FormatMap::new();
        // A topic with no colon at all is untouched by any of this.
        assert!(map.insert("demo/temp_c", &proto).is_ok());
        let declared = map.declarations();
        assert_eq!(declared.len(), 1, "one rule: {declared:?}");
        let back = parse_declaration(&declared[0].text)
            .unwrap_or_else(|e| panic!("`{}` does not read back: {e:?}", declared[0].text));
        assert_eq!(back.kind(), DeclarationKind::FormatRule);
    }

    /// R311y699 ([REDACTED-REQ]) — the FIRST matching rule wins, in a build of any
    /// feature set.
    ///
    /// Literal patterns only, so this runs where the wildcard test cannot. The
    /// ordering rule is the half a reader depends on when they put a specific
    /// topic ahead of a broader one, and leaving it gated would have meant the
    /// `--no-default-features` lane checked nothing about it.
    #[test]
    fn the_first_matching_rule_wins_whatever_the_matcher_can_do() {
        let first = Marker("first");
        let second = Marker("second");
        let mut map = FormatMap::new();
        map.insert("demo/temperature", &first).expect("a literal");
        map.insert("demo/temperature", &second).expect("a literal");
        assert_eq!(
            map.for_keyexpr("demo/temperature").map(|(_, f)| f.name()),
            Some("first"),
            "two rules covering one keyexpr resolve to the earlier"
        );
        assert_eq!(map.patterns().count(), 2, "and both are still installed");
    }

    /// R311y699 ([REDACTED-REQ]) — a payload with no rule is left ALONE, which is what
    /// makes a schema-less decoder safe to offer at all.
    ///
    /// A decoder run over the wrong topic does not fail: protobuf's wire format
    /// will read almost any bytes as fields. So the map is the safety, and an
    /// empty map decoding nothing is the property that says so.
    #[test]
    fn an_empty_map_decodes_nothing_and_says_it_is_empty() {
        let map = FormatMap::new();
        assert!(map.is_empty());
        assert!(map.for_keyexpr("demo/a").is_none());
    }

    /// R311y699 ([REDACTED-REQ]) — a pattern this build's matcher cannot answer is
    /// REFUSED, not matched literally.
    ///
    /// The same rule and the same reason as the selector language: with the
    /// wildcard features off, `demo/**` degrades to a literal chunk and the
    /// reader's rule silently covers nothing while they believe it is live.
    #[test]
    #[cfg_attr(
        feature = "filter-wildcards",
        ignore = "this build's matcher HAS wildcards; the refusal is unreachable"
    )]
    fn a_wildcard_pattern_is_refused_where_the_matcher_has_none() {
        let marker = Marker("m");
        let mut map = FormatMap::new();
        assert!(matches!(
            map.insert("demo/**", &marker),
            Err(FormatMapError::WildcardUnsupported(_))
        ));
    }

    /// R311y699 — a pattern that is not a key expression is refused by name.
    #[test]
    fn a_pattern_that_is_not_a_keyexpr_is_refused() {
        let marker = Marker("m");
        let mut map = FormatMap::new();
        for bad in ["", "/demo", "demo/"] {
            assert!(
                matches!(
                    map.insert(bad, &marker),
                    Err(FormatMapError::NotAKeyexpr(..))
                ),
                "{bad:?} must be refused"
            );
        }
    }

    /// ONE VALIDATOR: the six patterns the declaration reader used to install
    /// while the C drop-in's constructor refuses them are refused here, by the
    /// SAME function, and the refusal says where.
    ///
    /// Checked through all three ways a key reaches the map (a rule inserted by
    /// call, a rule declared in text, a name declared in text), because each had
    /// its own copy of the old check and any one of them could have kept it.
    #[cfg(feature = "filter-wildcards")]
    #[test]
    fn a_pattern_the_drop_in_refuses_is_refused_by_every_door_into_the_map() {
        use wz_session_core::keyexpr_canon::{validate_keyexpr, KeyexprFault};

        let marker = Marker("m");
        for (pattern, fault) in [
            ("demo//pose", KeyexprFault::EmptyChunk),
            ("a?b", KeyexprFault::SharpOrQuestionMark),
            ("**x", KeyexprFault::StarInChunk),
            ("a*b", KeyexprFault::StarInChunk),
            ("demo/**/**", KeyexprFault::DoubleStarAfterDoubleStar),
            ("demo/$*/pose", KeyexprFault::LoneDollarStar),
        ] {
            let want = validate_keyexpr(pattern).expect_err("the drop-in refuses it");
            assert_eq!(want.fault, fault, "{pattern}");
            let mut map = FormatMap::new();
            let by_call = map.insert(pattern, &marker).expect_err(pattern);
            let by_rule = map
                .declare(&alloc::format!("{pattern}=protobuf"))
                .expect_err(pattern);
            let by_name = map
                .declare(&alloc::format!("{pattern}:1=name"))
                .expect_err(pattern);
            for refusal in [by_call, by_rule, by_name] {
                let (shown, why) = refusal.keyexpr_refusal().unwrap_or_else(|| {
                    panic!("{pattern}: not a key-expression refusal: {refusal}")
                });
                assert_eq!((shown, *why), (pattern, want), "{pattern}");
            }
            assert!(map.is_empty(), "{pattern}: nothing may have installed");
        }
    }

    /// A refusal's SENTENCE names the chunk, the byte and the reason: it is what
    /// a person who typed the pattern reads.
    #[test]
    fn a_refused_pattern_says_which_chunk_which_byte_and_why() {
        let marker = Marker("m");
        let mut map = FormatMap::new();
        let sentence = map
            .insert("demo//pose", &marker)
            .expect_err("an empty chunk")
            .to_string();
        assert_eq!(
            sentence,
            "`demo//pose` is not a key expression: chunk 1, byte 5: empty chunk: `//`, \
             a leading `/` and a trailing `/` are not allowed"
        );
    }

    /// A key that leaves a `:` or an `=` bare is refused, because the line does
    /// not say whether that separator is the key's or the dialect's; the quoted
    /// spelling of the same key installs, and says what it is.
    #[test]
    fn a_bare_separator_in_a_key_is_refused_by_name_and_the_quoted_key_installs() {
        let mut map = FormatMap::new();
        for (line, key, offset, separator) in [
            ("a:b:c=x", "a:b", 1, ':'),
            ("a=b=protobuf", "a=b", 1, '='),
            ("demo/a:b:1=x", "demo/a:b", 6, ':'),
            // The backslash is itself quoted, so the colon after it is bare.
            ("a\\\\:b:1=x", "a\\\\:b", 3, ':'),
        ] {
            assert_eq!(
                map.declare(line),
                Err(FormatMapError::UnquotedSeparator {
                    key: key.to_owned(),
                    offset,
                    separator
                }),
                "{line}"
            );
        }
        assert!(map.is_empty(), "nothing installed from a refused line");

        // The same keys, quoted.
        let read = map.declare_described("a\\:b:c=x").expect("a quoted key");
        assert_eq!(read.kind, DeclarationKind::FieldName);
        assert_eq!(read.pattern.as_deref(), Some("a:b"));
        let read = map
            .declare_described("a\\=b=protobuf")
            .expect("a quoted key");
        assert_eq!(read.kind, DeclarationKind::FormatRule);
        assert_eq!(read.pattern.as_deref(), Some("a=b"));
        // A bare colon in the PATH or the NAME is not ambiguous and is not
        // refused: the last colon of the scope was already taken as the divider.
        map.declare("demo/a:1=temp:c").expect("a colon in a name");
    }

    /// Where a rule lands in the order they are tried is where the map says it
    /// is, and a refused line does not take a number.
    #[test]
    fn a_rule_reports_its_position_among_the_rules_and_a_refusal_takes_none() {
        let mut map = FormatMap::new();
        let index = |read: Result<DeclaredLine, FormatMapError>| read.map(|r| r.rule_index);
        assert_eq!(index(map.declare_described("demo/a=protobuf")), Ok(Some(0)));
        assert_eq!(index(map.declare_described("demo/a:1=name")), Ok(None));
        assert!(map.declare_described("demo//b=protobuf").is_err());
        assert!(map.declare_described("demo/b=nonesuch").is_err());
        assert_eq!(index(map.declare_described("demo/c=json")), Ok(Some(1)));
        let won = map.matching_rule("demo/c").expect("covered");
        assert_eq!((won.rule.index, won.rule.pattern.as_str()), (1, "demo/c"));
    }
}

#[cfg(all(test, feature = "network-codecs"))]
mod census_tests {
    use super::*;
    use crate::exchange::tests as fx;

    use super::tests_support::{err_declaring, push_declaring, push_declaring_aliased};

    fn census(records: &[(bool, Vec<u8>)]) -> PayloadCensus {
        let stamped: Vec<(bool, Option<u64>, Vec<u8>)> = records
            .iter()
            .map(|(d, r)| (*d, Some(1), r.clone()))
            .collect();
        payloads(&fx::dissect(&stamped))
    }

    const ID_JSON: u16 = 5;
    const ID_TEXT: u16 = 4;
    const ID_OCTETS: u16 = 3;

    /// THE ROW FOLD, in its four cases, and the one it must not confuse: no record
    /// at all is `None`, and a record that could not be decided is `Unknown`.
    #[test]
    fn the_row_fold_separates_no_record_from_an_undecided_one() {
        use crate::filter::Truth::{No, Unknown, Yes};
        assert_eq!(fold_records([]), None);
        assert_eq!(fold_records([No, No]), Some(No));
        assert_eq!(fold_records([No, Unknown]), Some(Unknown));
        assert_eq!(fold_records([Unknown]), Some(Unknown));
        assert_eq!(fold_records([No, Unknown, Yes]), Some(Yes));
        assert_eq!(fold_records([Yes, No]), Some(Yes));
    }

    /// THIS PLANE HOLDS THE ROW OF EVERY RECORD BUT A REQUEST, whether or not the
    /// record has a payload, and counts PAYLOADS exactly as it always has.
    ///
    /// The six records are a put, a del, a query, a request carrying a put, a
    /// reply carrying a put, and a close. A row verdict is held for the first
    /// two and the reply: the del has no payload and used to have no row, the
    /// request and the close are the exchange plane's. The tally stays three,
    /// the put, the request's put and the reply: the census documents carry it
    /// and none of them moves.
    #[test]
    fn the_payload_plane_holds_every_row_but_a_requests_and_counts_only_payloads() {
        let del =
            wz_codecs::lent::Push {
                header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
                keyexpr: fx::sender_space(0, Some("t/del")),
                body: wz_codecs::lent::PushVariant::CodecZenohMsgDel(
                    wz_codecs::lent::MsgDel::default(),
                ),
                ..Default::default()
            }
            .encode_to_vec();
        let stamped: Vec<(bool, Option<u64>, Vec<u8>)> = alloc::vec![
            (true, Some(1), push_declaring("t/put", ID_JSON, b"{}")),
            (true, Some(1), del),
            (
                true,
                Some(1),
                fx::request_query(7, fx::sender_space(0, Some("t/q")))
            ),
            (
                true,
                Some(1),
                fx::request_put(8, fx::sender_space(0, Some("t/p")), b"v")
            ),
            (
                false,
                Some(1),
                fx::response_reply(8, fx::sender_space(0, Some("t/p")), b"r")
            ),
            (false, Some(1), fx::response_final(8)),
        ];
        let d = fx::dissect(&stamped);
        let census = payloads_where(&d, &crate::filter::Filter::any());
        let held: Vec<bool> = d
            .message_frames_in_capture_order()
            .into_iter()
            .map(|(_, list, _, frame)| census.row_verdict(&RowKey::of(list, &frame)).is_some())
            .collect();
        assert_eq!(held, [true, true, false, false, true, false]);
        assert_eq!(
            census.selection().seen(),
            3,
            "a payload plane counts payloads: the put, the request's put and the reply"
        );
    }

    /// ANTI-VACUITY: the fixture really does put a DECLARED encoding on the
    /// wire and the decoder really reads it back. Without this leg every
    /// assertion below would pass on a capture whose encodings all decoded as
    /// absent -- the shape R311y613 found in the network census.
    #[test]
    fn the_fixture_puts_a_declared_encoding_on_the_wire() {
        let c = census(&[(true, push_declaring("t/json", ID_JSON, b"{\"a\":1}"))]);
        assert_eq!(c.payloads(), 1, "the record decoded and carried a payload");
        let rows = c.rows();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].declared, "application/json",
            "the declaration survived the wire round trip"
        );
        assert_eq!(rows[0].bytes, 7);
        assert!(c.gaps().is_clean(), "{:?}", c.gaps());
    }

    /// THE FINDING, end to end through real packets: a publisher whose bytes
    /// contradict its own encoding is named, with the keyexpr and the offset.
    #[test]
    fn a_publisher_contradicting_its_own_encoding_is_named_with_its_keyexpr() {
        let c = census(&[
            (true, push_declaring("app/good", ID_JSON, b"{\"ok\":true}")),
            (true, push_declaring("app/bad", ID_JSON, b"not json at all")),
            (true, push_declaring("app/text", ID_TEXT, b"plain words")),
        ]);
        assert_eq!(c.payloads(), 3);

        let bad = c.contradictions();
        assert_eq!(bad.len(), 1, "exactly one payload contradicted itself");
        assert_eq!(bad[0].keyexpr.as_deref(), Some("app/bad"));
        assert_eq!(bad[0].declared, "application/json");
        assert!(matches!(bad[0].reason, Mismatch::NotJson { at: 0, .. }));

        let json_row = c
            .rows()
            .into_iter()
            .find(|r| r.declared == "application/json")
            .expect("a json row");
        assert_eq!(json_row.payloads, 2);
        assert_eq!(json_row.consistent, 1);
        assert_eq!(json_row.not_as_declared, 1);
    }

    /// R2510 (open-debt item 713) — the guard above, on the axis it could not
    /// reach: the contradicting publisher's keyexpr was declared on the OTHER
    /// LINK of its session.
    ///
    /// Its sibling keys every record literally, so the keyexpr it names is on
    /// the record itself and no table is consulted. Here the record names `id 7`
    /// and nothing else, and `id 7 -> demo/temp` went out on the session's other
    /// link -- EARLIER on the wire (it is packet 4 and this is packet 5) and
    /// LATER in the walk, because `Dissection::message_lists` yields the stream
    /// lists in `flows()` order.
    ///
    /// So `Some("demo/temp")` is the whole claim. `None` is what this plane said
    /// before R2510: a finding against a publisher, with the topic left blank,
    /// in a capture that names it. That is the shape item 713's consumer report
    /// described one plane over, where it arrived as `"cause":"no_declaration"`.
    ///
    /// The contradiction is the vehicle rather than the subject -- it is simply
    /// the only output of this plane that carries a keyexpr at all, `EncodingRow`
    /// being keyed by the declared encoding. The subject is WHEN the keyexpr
    /// resolves.
    #[test]
    fn a_contradicting_publisher_is_named_with_a_keyexpr_its_sibling_link_declared() {
        let c = payloads(
            &crate::agg::tests::multilink_session_declaring_on_the_later_link_carrying(
                push_declaring_aliased(7, ID_JSON, b"not json at all"),
            ),
        );

        assert_eq!(c.payloads(), 1, "the aliased record was read at all");
        let bad = c.contradictions();
        assert_eq!(
            bad.len(),
            1,
            "the payload contradicts its declaration whatever the keyexpr says: {bad:?}"
        );
        assert_eq!(
            bad[0].keyexpr.as_deref(),
            Some("demo/temp"),
            "the sibling link's declaration names this publisher's topic; a \
             finding with no topic is the false blank item 713 is about"
        );
        assert_eq!(bad[0].declared, "application/json");
    }

    /// R311y622 (§1.1o) — a payload the capture does not HOLD is named, not
    /// judged. The failure this refuses is a FALSE FINDING against an innocent
    /// publisher.
    ///
    /// With SHM negotiated, zenoh puts a DESCRIPTOR in the payload slot and
    /// marks the body `zextunit!(0x2, true)`; the data stays in a segment on the
    /// sender's host and never traverses the network. Judged as data, that
    /// descriptor disagrees with whatever the record declared — so the one
    /// plane built to catch a lying publisher would have accused a correct one,
    /// on every SHM capture, confidently.
    ///
    /// `contradictions()` empty is therefore the load-bearing assertion, and
    /// `descriptors()` is the answer that replaces it. The row's `consistent`
    /// column is asserted at zero for the same reason from the other side:
    /// nothing was verified either.
    /// R2170 (open-debt item 546, the same seam) — WHAT `descriptors` CANNOT
    /// SAY, asserted rather than described in a comment.
    ///
    /// This plane counts descriptors per declared-encoding ROW and for the run.
    /// Both counts are honest AS COUNTS and neither can name a MESSAGE: a row
    /// reading `payloads 2, descriptors 1` leaves both of its records equally
    /// suspected. That is why rendering the number beside a row as though it
    /// identified one would be a false statement, and it is the residue item
    /// 546 named — the same seam as the field-layer lie, because both come from
    /// an aggregate answer standing in for a per-message one.
    ///
    /// The boundary is EXHIBITED here rather than asserted about: the test
    /// builds exactly that ambiguous row, then shows the per-message door
    /// telling the two records apart. A round that later tried to attribute the
    /// count to one record would have to delete this test to do it.
    #[test]
    fn the_descriptor_count_is_a_row_total_and_cannot_name_which_record() {
        let c = census(&[
            (
                true,
                tests_support::push_declaring("shm/topic", ID_JSON, br#"{"a":1}"#),
            ),
            (
                true,
                tests_support::push_with_shm_descriptor("shm/topic", ID_JSON, &[0x01, 0x00, 0x2A]),
            ),
        ]);

        assert_eq!(c.payloads(), 2, "two records were read");
        let rows = c.rows();
        let row = rows
            .iter()
            .find(|r| r.declared == "application/json")
            .expect("both records declared json, so they share one row");
        assert_eq!(row.payloads, 2, "and they landed on the SAME row");
        assert_eq!(
            row.descriptors, 1,
            "exactly one of the two was a descriptor"
        );

        // THE BOUNDARY, stated as the thing the row does NOT determine: from
        // `payloads 2, descriptors 1` alone, either record could have been the
        // descriptor. The row is consistent with both attributions, which is
        // precisely why it must not be read as naming one.
        assert!(
            row.descriptors < row.payloads,
            "the count is strictly inside the row, so it selects a SUBSET and \
             names no member: attributing it to a record needs the per-message \
             plane, which is `payload_decode::decode_payload`"
        );
        assert_eq!(
            c.descriptors(),
            row.descriptors,
            "the run total is the same aggregate one level up, with the same \
             limit"
        );
    }

    #[test]
    fn a_payload_the_capture_does_not_hold_is_named_rather_than_judged() {
        let c = census(&[(
            true,
            tests_support::push_with_shm_descriptor("shm/topic", ID_JSON, &[0x01, 0x00, 0x2A]),
        )]);

        assert_eq!(c.payloads(), 1, "the record was read");
        assert_eq!(c.descriptors(), 1, "and its data was not on the wire");
        assert!(
            c.contradictions().is_empty(),
            "a descriptor is not a publisher's mistake: {:?}",
            c.contradictions()
        );
        let row = c.rows()[0];
        assert_eq!(row.declared, "application/json");
        assert_eq!(row.descriptors, 1);
        assert_eq!(row.consistent, 0, "nothing was verified either");
        assert_eq!(row.not_as_declared, 0);
    }

    /// THE SECOND DISCRIMINATOR, and it gates the half a probe found ungated:
    /// an extension sharing the marker's 4-BIT ID FIELD but carrying a
    /// DIFFERENT ENCODING is a DIFFERENT extension, and the payload under it is
    /// still judged.
    ///
    /// The R311y505 defect pointed the other way. That round measured a real
    /// `zenohd --features shared-memory` whose `Shm` ZBuf was read as wz's UNIT
    /// offer because the match looked at the id column; here the same slip
    /// would make an observer call an ordinary payload a descriptor and stop
    /// judging it, which silences findings rather than fabricating them — the
    /// quieter failure, and the harder one to notice.
    ///
    /// Written because a falsify probe replacing `ext_eid` with `ext_id`
    /// left every test passing. The doc on `carries_shm_marker` claimed the
    /// match was on identity; nothing was checking that it was.
    #[test]
    fn an_extension_sharing_the_id_field_is_not_the_shm_marker() {
        let c = census(&[(
            true,
            tests_support::err_with_foreign_body_ext("shm/topic", ID_JSON, &[0x01, 0x00, 0x2A]),
        )]);

        assert_eq!(
            c.descriptors(),
            0,
            "a ZBuf at id 0x2 is not the mandatory UNIT marker"
        );
        assert_eq!(
            c.contradictions().len(),
            1,
            "so the payload under it is still judged, and it does contradict"
        );
    }

    /// THE DISCRIMINATOR, and the reason the page above is about the MARKER and
    /// not about SHM-looking bytes: the SAME payload with NO marker on it IS a
    /// contradiction.
    ///
    /// Without this leg a plane that had simply stopped judging short binary
    /// payloads would satisfy the assertions above. The two captures differ by
    /// one extension entry and nothing else.
    #[test]
    fn the_same_bytes_without_the_marker_are_still_a_contradiction() {
        let c = census(&[(
            true,
            push_declaring("shm/topic", ID_JSON, &[0x01, 0x00, 0x2A]),
        )]);

        assert_eq!(c.descriptors(), 0, "no marker, no descriptor");
        assert_eq!(
            c.contradictions().len(),
            1,
            "the same bytes, judged, do contradict `application/json`"
        );
    }

    /// R311y622 (§1.1s) — an ERROR body that contradicts its own declared
    /// encoding is a finding, with the keyexpr it answered for.
    ///
    /// Unreachable before this round. The plane read `Push`, `Request` and the
    /// `Reply` half of `Response`, and skipped `Err` on the strength of a note
    /// saying a row would land "on a topic that published nothing" — which the
    /// rows cannot do, being keyed by the declared ENCODING NAME. So a
    /// responder could declare `application/json` on an error and send bytes
    /// that are not JSON, and the one plane built to catch that never looked.
    ///
    /// The keyexpr is asserted beside the reason because an error's keyexpr is
    /// what makes the finding actionable: it names WHICH query the responder
    /// answered badly.
    #[test]
    fn an_error_body_that_contradicts_its_declaration_is_a_finding() {
        let d = fx::dissect(&[(
            false,
            Some(1),
            err_declaring("q/answered/badly", ID_JSON, b"not json at all"),
        )]);
        let c = payloads(&d);

        assert_eq!(c.payloads(), 1, "the error body IS a payload to judge");
        let finding = match c.contradictions() {
            [one] => one,
            other => panic!("exactly one finding, got {other:?}"),
        };
        assert_eq!(finding.declared, "application/json");
        assert_eq!(finding.keyexpr.as_deref(), Some("q/answered/badly"));
    }

    /// THE CONTROL, and the reason the page above is about the CLAIM rather
    /// than about errors: an error body whose bytes match what it declared is
    /// not a finding. Without this, a plane that reported every error as a
    /// contradiction would satisfy the assertion above.
    #[test]
    fn an_error_body_that_keeps_its_declaration_is_not_a_finding() {
        let d = fx::dissect(&[(
            false,
            Some(1),
            err_declaring("q/answered/well", ID_JSON, b"{\"code\":404}"),
        )]);
        let c = payloads(&d);

        assert_eq!(c.payloads(), 1);
        assert!(
            c.contradictions().is_empty(),
            "the bytes ARE json: {:?}",
            c.contradictions()
        );
    }

    /// R311y622 (§1.1s) — `kind == err` was a question this plane could never
    /// answer yes to, and now it can.
    ///
    /// The filter vocabulary carried [`crate::filter::RecordKind::Err`] all
    /// along; the payload plane simply never produced a record of that kind, so
    /// the term was permanently false here. A selector language with a word
    /// that cannot match is worse than one without it — a reader who asks for
    /// error payloads and gets none learns the wrong thing.
    ///
    /// One capture with BOTH kinds on it, because a selector that admitted
    /// everything would satisfy a single-kind fixture just as well.
    #[test]
    fn the_err_term_selects_error_payloads_and_leaves_the_rest() {
        let records = &[
            (
                true,
                Some(1),
                push_declaring("app/data", ID_JSON, b"{\"ok\":true}"),
            ),
            (
                false,
                Some(2),
                err_declaring("app/data", ID_JSON, b"{\"code\":500}"),
            ),
        ];
        let d = fx::dissect(records);

        let errs = payloads_where(&d, &crate::filter::Filter::parse("kind == err").unwrap());
        assert_eq!(errs.payloads(), 1, "the error body, and only it");
        assert_eq!(errs.selection().rejected, 1, "the push was rejected");
        assert_eq!(errs.selection().undecided, 0);

        let rest = payloads_where(&d, &crate::filter::Filter::parse("kind == put").unwrap());
        assert_eq!(rest.payloads(), 1, "and the put is still reachable");
    }

    /// R311y621 (§1.4i) — a body this build cannot decompress is counted, and
    /// is NOT a contradiction.
    ///
    /// The two are the sharpest pair on this plane and the reason it carries
    /// both counters. A CONTRADICTION is a payload this census read perfectly
    /// and found to disagree with its own declaration — a finding about the
    /// SENDER. An undecompressible batch is a payload it never saw — a fact
    /// about the READER. Folding the second into the first would let a build
    /// missing a feature publish findings against a publisher that did nothing
    /// wrong.
    #[test]
    fn a_batch_this_build_cannot_decompress_is_a_gap_and_not_a_finding() {
        let c = payloads(&crate::datagram_tests::compressed_session_dissection());

        let gaps = c.gaps();
        assert_eq!(gaps.undecompressible_batches, 1);
        assert_eq!(gaps.halted_batches, 0);
        assert_eq!(gaps.unparsed_bytes, 0);
        assert_eq!(gaps.unresolvable_fragments, 0);
        assert!(!gaps.is_clean(), "the shortfall must be visible at all");
        assert_eq!(c.payloads(), 0, "no payload was readable");
        assert!(
            c.contradictions().is_empty(),
            "a payload this plane never read cannot disagree with anything: {:?}",
            c.contradictions()
        );
    }

    /// R311y621 (§1.4i) — the same plane, for a capture that began mid-session.
    ///
    /// `unknown_ids` is pinned at zero beside the counter and means what it
    /// says: an encoding id this build cannot NAME is a different shortfall
    /// from a payload it never received, and a capture that started mid-chain
    /// must not be reported as one carrying unfamiliar encodings.
    #[cfg(feature = "reassembly")]
    #[test]
    fn a_fragment_with_no_resolution_is_a_gap_and_not_an_unknown_encoding() {
        let c = payloads(&crate::datagram_tests::midsession_fragment_dissection());

        let gaps = c.gaps();
        assert_eq!(gaps.unresolvable_fragments, 1);
        assert_eq!(gaps.undecompressible_batches, 0);
        assert_eq!(gaps.halted_batches, 0);
        assert_eq!(gaps.unparsed_bytes, 0);
        assert!(!gaps.is_clean(), "the shortfall must be visible at all");
        assert_eq!(c.payloads(), 0);
        assert_eq!(
            c.unknown_ids(),
            0,
            "an unnameable encoding is not the same shortfall as an unread one"
        );
    }

    /// Bytes declared as bytes are never a finding, however unreadable they
    /// are -- the plane reports contradictions, not opinions about content.
    #[test]
    fn binary_payloads_are_never_a_contradiction() {
        let c = census(&[(
            true,
            push_declaring("bin/blob", ID_OCTETS, &[0xFF, 0x00, 0xFE, 0x01]),
        )]);
        assert_eq!(c.payloads(), 1);
        assert!(c.contradictions().is_empty());
        assert_eq!(c.rows()[0].declared, "application/octet-stream");
        assert_eq!(c.rows()[0].consistent, 1);
    }

    /// A record with NO encoding field is the wire default, and it is labelled
    /// as undeclared rather than silently merged with publishers that really
    /// did declare `zenoh/bytes`.
    #[test]
    fn an_absent_encoding_is_labelled_undeclared_rather_than_merged() {
        let c = census(&[(
            true,
            fx::request_query(1, fx::sender_space(0, Some("q/nothing"))),
        )]);
        // A Query carries no payload at all, so nothing is judged.
        assert_eq!(c.payloads(), 0, "a query is not a payload");

        let c = census(&[(true, push_no_encoding("bare/topic", b"raw"))]);
        assert_eq!(c.payloads(), 1);
        assert_eq!(c.rows()[0].declared, "zenoh/bytes (undeclared)");
        assert!(c.contradictions().is_empty());
    }

    fn push_no_encoding(keyexpr: &'static str, payload: &[u8]) -> Vec<u8> {
        wz_codecs::lent::Push {
            header: wz_codecs::lent::Push::default().header | wz_codecs::wire_const::FLAG_N_N,
            keyexpr: fx::sender_space(0, Some(keyexpr)),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                payload_len: Some(payload.len() as u64).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(payload).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec()
    }

    /// R311y618 (§1.4j) — an id NOT in this build's table, arriving off the
    /// WIRE rather than through `Encoding::from_packed`.
    ///
    /// The unit tests above already build an unknown id by hand, which proves
    /// the constructor and nothing about the census: until this test there was
    /// no capture in the suite that DROVE `unknown_ids`, so the counter was a
    /// claim -> [[feedback_negative_arm_makes_the_positive_a_claim]]. The id is
    /// picked from ABOVE the table's 53 entries rather than from a gap inside
    /// it, on the R311y605 rule that a fixture reaching for a small spare id
    /// tends to collide with a real one later.
    #[test]
    fn an_encoding_id_the_wire_carries_and_this_build_cannot_name_is_counted() {
        const ID_ABOVE_THE_TABLE: u16 = 200;
        assert!(
            ENCODING_ID_TO_STR.len() < ID_ABOVE_THE_TABLE as usize,
            "the fixture's id must be outside the table for this test to mean anything"
        );
        let c = census(&[
            (
                true,
                push_declaring("odd/topic", ID_ABOVE_THE_TABLE, b"\x01\x02"),
            ),
            (true, push_declaring("known/topic", ID_JSON, b"{}")),
        ]);
        assert_eq!(c.payloads(), 2);
        assert_eq!(c.unknown_ids(), 1);
        let unknown = c
            .rows()
            .into_iter()
            .find(|r| r.declared.starts_with("id 200"))
            .expect("the unknown id gets its own row rather than joining another");
        assert_eq!(unknown.payloads, 1);
        assert_eq!(unknown.bytes, 2);
        assert_eq!(
            unknown.not_as_declared, 0,
            "a claim this build cannot read is not a claim it can refute"
        );
        assert!(
            c.rows()
                .iter()
                .any(|r| r.declared == "application/json" && r.consistent == 1),
            "the control: a known id in the same capture is still named"
        );
    }

    // R311y618 (§1.1q) — the selector reaches the payload plane too.

    fn census_where(records: &[(bool, Vec<u8>)], selector: &str) -> (PayloadCensus, PayloadCensus) {
        let stamped: Vec<(bool, Option<u64>, Vec<u8>)> = records
            .iter()
            .map(|(d, r)| (*d, Some(1), r.clone()))
            .collect();
        let d = fx::dissect(&stamped);
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        (payloads_where(&d, &filter), payloads(&d))
    }

    /// The same, with the instant each record was CAPTURED at.
    ///
    /// [`census_where`] stamps everything `Some(1)`, which is enough for a
    /// plane that never asks the time and useless for one that does. The
    /// observer's clock is sticky (`passive.rs:984`), so a capture that must
    /// reach the filter with no time at all is unstamped THROUGHOUT.
    fn census_where_at(
        records: &[(bool, Option<u64>, Vec<u8>)],
        selector: &str,
    ) -> (PayloadCensus, PayloadCensus) {
        let d = fx::dissect(records);
        let filter = crate::filter::Filter::parse(selector).expect("the selector must compile");
        (payloads_where(&d, &filter), payloads(&d))
    }

    /// A capture with one good payload, one that contradicts itself, and one on
    /// a different topic.
    fn three_payloads() -> Vec<(bool, Vec<u8>)> {
        alloc::vec![
            (true, push_declaring("app/good", ID_JSON, b"{\"ok\":1}")),
            (true, push_declaring("app/bad", ID_JSON, b"not json")),
            (true, push_declaring("other/x", ID_TEXT, b"words")),
        ]
    }

    /// ANTI-VACUITY: the identity filter IS the unfiltered census.
    #[test]
    fn the_identity_filter_is_the_unfiltered_census() {
        let (filtered, plain) = census_where(&three_payloads(), "");
        assert_eq!(filtered.payloads(), plain.payloads());
        assert_eq!(
            filtered.contradictions().len(),
            plain.contradictions().len()
        );
        assert_eq!(filtered.rows().len(), plain.rows().len());
        assert_eq!(filtered.selection().matched, 3);
        assert!(filtered.selection().is_decisive());
    }

    /// The consequence worth naming: a selector narrows what this plane can
    /// report a FINDING about. The contradiction is real and unfiltered it is
    /// reported; under a selector that excludes its topic the census is silent
    /// about it, and `selection` is the only thing that says so.
    #[test]
    fn a_selector_narrows_what_a_finding_can_be_about() {
        let (t, plain) = census_where(&three_payloads(), "key == other/x");
        assert_eq!(
            plain.contradictions().len(),
            1,
            "the control: the capture really does contain one contradiction"
        );
        assert_eq!(t.payloads(), 1);
        assert_eq!(t.rows().len(), 1);
        assert_eq!(t.rows()[0].declared, "text/plain");
        assert!(
            t.contradictions().is_empty(),
            "the finding is outside the selection and is not reported"
        );
        assert_eq!(
            t.selection(),
            crate::filter::Selection {
                matched: 1,
                rejected: 2,
                undecided: 0
            }
        );
    }

    /// The payload plane reads the same bytes the throughput plane does: a
    /// `value` term over the push the census is about, and over a reply
    /// carried by a `Response`, which this plane judges as a record of its own.
    #[test]
    fn a_value_term_reads_the_payload_this_plane_inspects() {
        let capture = alloc::vec![
            (true, push_declaring("t/one", ID_TEXT, b"pushed words")),
            (true, push_declaring("t/two", ID_TEXT, b"other text")),
            (
                false,
                fx::response_reply(1, fx::sender_space(0, Some("t/reply")), b"replied words"),
            ),
        ];
        let (t, plain) = census_where(&capture, r#"value contains "words""#);
        assert_eq!(plain.payloads(), 3, "the control: all three are inspected");
        assert_eq!(t.payloads(), 2);
        assert_eq!(
            t.selection(),
            crate::filter::Selection {
                matched: 2,
                rejected: 1,
                undecided: 0
            }
        );
    }

    /// The `kind` a payload answers to comes from the THROUGHPUT plane's
    /// classifier, so a payload carried by a `Response` is a `reply` here
    /// exactly as it is there — one classification, asked from two planes.
    #[test]
    fn a_payload_carried_by_a_response_answers_kind_reply() {
        let capture = alloc::vec![
            (true, push_declaring("t/push", ID_TEXT, b"pushed")),
            (
                false,
                fx::response_reply(1, fx::sender_space(0, Some("t/reply")), b"replied"),
            ),
        ];
        let (replies, plain) = census_where(&capture, "kind == reply");
        assert_eq!(plain.payloads(), 2, "the control: both carry a payload");
        assert_eq!(replies.payloads(), 1);
        assert_eq!(replies.rows()[0].bytes, 7);
        let (puts, _) = census_where(&capture, "kind == put");
        assert_eq!(puts.payloads(), 1);
        assert_eq!(puts.rows()[0].bytes, 6);
    }

    /// A payload whose keyexpr the capture never bound leaves a `key` term
    /// UNDECIDED, so the census under that selector is a floor and says so.
    #[test]
    fn an_unresolvable_payload_keyexpr_is_undecided() {
        let unnamed = wz_codecs::lent::Push {
            keyexpr: fx::sender_space(77, None),
            body: wz_codecs::lent::PushVariant::CodecZenohMsgPut(wz_codecs::lent::MsgPut {
                header: wz_codecs::lent::MsgPut::default().header
                    | wz_codecs::wire_const::FLAG_Z_PUT_E,
                encoding: Some(wz_codecs::lent::Encoding {
                    packed_id: (ID_TEXT as u32) << 1,
                    schema_len: Default::default(),
                    schema: Default::default(),
                })
                .into(),
                payload_len: Some(2).into(),
                extensions_has_0x12: wz_codecs::msg_put::MsgPutExtensionsHas0x12::NotHas0x12 {
                    extensions: None,
                    payload: wz_codecs::Bytes::try_from(b"hi" as &[u8]).unwrap(),
                },
                ..Default::default()
            }),
            ..Default::default()
        }
        .encode_to_vec();
        let (t, plain) = census_where(&alloc::vec![(true, unnamed)], "key == app/topic");
        assert_eq!(plain.payloads(), 1, "the control: the record decoded");
        assert_eq!(t.payloads(), 0);
        assert_eq!(t.selection().undecided, 1);
        assert!(!t.selection().is_decisive());
    }

    // R311y620 (§1.4k) — the three fields R311y618 left undriven on this
    // plane. One field per page, for the reason the other two planes now spell
    // out: a page carrying several terms is satisfied by any one of them.

    /// A `dir` term, against one topic and one encoding flowing both ways.
    ///
    /// Same key, same encoding, same size on each side is deliberate — the
    /// only thing left that can separate them is the direction.
    #[test]
    fn the_payload_view_answers_a_direction_term_off_the_wire() {
        let records = alloc::vec![
            (true, push_declaring("both/ways", ID_TEXT, b"aaaa")),
            (false, push_declaring("both/ways", ID_TEXT, b"bbbb")),
        ];

        let (from_b, plain) = census_where(&records, "dir == b");
        assert_eq!(plain.payloads(), 2, "the control: both were seen");
        assert_eq!(from_b.payloads(), 1);
        assert_eq!(from_b.selection().rejected, 1);

        let (from_a, _) = census_where(&records, "dir == a");
        assert_eq!(from_a.payloads(), 1);
        assert_eq!(from_a.selection().rejected, 1);
    }

    /// A `bytes` term, against payloads of different sizes under one encoding.
    ///
    /// The surviving row's `bytes` names which record survived, so a term that
    /// admitted the wrong one cannot read as a pass on the count alone.
    #[test]
    fn the_payload_view_answers_a_bytes_term_off_the_wire() {
        let records = alloc::vec![
            (true, push_declaring("sized/topic", ID_TEXT, b"ab")),
            (true, push_declaring("sized/topic", ID_TEXT, b"abcdefghij")),
        ];

        let (heavy, plain) = census_where(&records, "bytes > 5");
        assert_eq!(plain.payloads(), 2, "the control: both were seen");
        assert_eq!(heavy.payloads(), 1);
        assert_eq!(heavy.rows()[0].bytes, 10, "the ten-byte one, not the two");
        assert_eq!(heavy.selection().rejected, 1);

        let (light, _) = census_where(&records, "bytes <= 5");
        assert_eq!(light.rows()[0].bytes, 2);
    }

    /// A `time` term, against payloads carrying capture instants.
    #[test]
    fn the_payload_view_answers_a_time_term_off_the_wire() {
        let records = alloc::vec![
            (
                true,
                Some(1_000),
                push_declaring("clocked/topic", ID_TEXT, b"early")
            ),
            (
                true,
                Some(3_000),
                push_declaring("clocked/topic", ID_TEXT, b"late!!!!")
            ),
        ];

        let (late, plain) = census_where_at(&records, "time >= 2000");
        assert_eq!(plain.payloads(), 2, "the control: both were seen");
        assert_eq!(late.payloads(), 1);
        assert_eq!(late.rows()[0].bytes, 8, "the one stamped 3000");
        assert_eq!(late.selection().rejected, 1);
        assert_eq!(late.selection().undecided, 0);

        let (early, _) = census_where_at(&records, "time < 2000");
        assert_eq!(early.rows()[0].bytes, 5);
    }

    /// A capture with no clock leaves a `time` term undecided here too.
    ///
    /// The arm that keeps the one above from being free: a plane substituting a
    /// plausible instant would answer `time > 0` with a confident No for every
    /// payload, and a reader would take "nothing was published" off a capture
    /// that merely never said when.
    #[test]
    fn an_unclocked_payload_leaves_a_time_term_undecided() {
        let records = alloc::vec![
            (true, None, push_declaring("dark/topic", ID_TEXT, b"one")),
            (true, None, push_declaring("dark/topic", ID_TEXT, b"two")),
        ];

        let (asked, plain) = census_where_at(&records, "time > 0");
        assert_eq!(plain.payloads(), 2, "the control: the records decoded");
        assert_eq!(
            asked.selection(),
            crate::filter::Selection {
                matched: 0,
                rejected: 0,
                undecided: 2
            },
            "a question the capture cannot answer is not a No"
        );
        assert_eq!(asked.payloads(), 0);
        assert!(asked.rows().is_empty(), "and no row was invented");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(name: &'static str) -> Encoding<'static> {
        let id = ENCODING_ID_TO_STR
            .iter()
            .position(|e| *e == name)
            .expect("the table must carry this name") as u16;
        Encoding::Known {
            id,
            name,
            schema: None,
        }
    }

    /// The table this module reads is the WIRE table, reached without a second
    /// transcription. Anchored on the two entries whose ids the protocol pins
    /// rather than on the length alone, so a reordering fails here.
    #[test]
    fn the_encoding_table_is_the_wire_table_and_the_index_is_the_id() {
        assert_eq!(ENCODING_ID_TO_STR[0], "zenoh/bytes");
        assert_eq!(ENCODING_ID_TO_STR[4], "text/plain");
        assert_eq!(ENCODING_ID_TO_STR[5], "application/json");
        // The packed word is `(id << 1) | has_schema`, so the id must survive
        // the shift rather than being read raw.
        assert_eq!(
            Encoding::from_packed(5 << 1, None).name(),
            Some("application/json")
        );
        assert_eq!(
            Encoding::from_packed((5 << 1) | 1, Some(&b"v2"[..])),
            Encoding::Known {
                id: 5,
                name: "application/json",
                schema: Some(&b"v2"[..])
            }
        );
    }

    /// An id past the table is UNKNOWN and stays unknown — never quietly the
    /// default. A publisher using an id this build does not know is a fact
    /// about the capture.
    #[test]
    fn an_id_outside_the_table_is_reported_rather_than_defaulted() {
        let e = Encoding::from_packed(9999 << 1, None);
        assert_eq!(e, Encoding::Unknown { id: 9999 });
        assert_eq!(e.name(), None);
        assert_eq!(e.shape(), Shape::Unclaimed);
        // And it renders opaque rather than being guessed at.
        assert_eq!(inspect(e, b"{}"), Verdict::Opaque { bytes: 2 });
    }

    /// THE RULE: a payload that contradicts its own declaration is a NAMED
    /// finding with an offset — not a fallback rendering, and not silence.
    #[test]
    fn a_payload_that_contradicts_its_declaration_is_a_finding_with_an_offset() {
        // Declared JSON, is not JSON.
        let v = inspect(known("application/json"), b"{\"a\": }");
        match v {
            Verdict::NotAsDeclared {
                declared,
                reason: Mismatch::NotJson { at, .. },
            } => {
                assert_eq!(declared, "application/json");
                assert_eq!(at, 6, "the offset points at the offending byte");
            }
            other => panic!("expected a finding, got {other:?}"),
        }
        assert!(!v.is_consistent());

        // Declared text, is not UTF-8.
        let v = inspect(known("text/plain"), &[b'o', b'k', 0xFF, 0xFE]);
        assert_eq!(
            v,
            Verdict::NotAsDeclared {
                declared: "text/plain",
                reason: Mismatch::NotUtf8 { at: 2 }
            }
        );

        // And the same bytes under a BINARY declaration are not a finding:
        // nothing was claimed, so nothing is contradicted.
        let v = inspect(known("application/octet-stream"), &[0xFF, 0xFE]);
        assert_eq!(v, Verdict::Opaque { bytes: 2 });
        assert!(v.is_consistent());
    }

    /// A rendering is EARNED: text comes back only when the bytes really are
    /// UTF-8, JSON only when it really parses.
    #[test]
    fn a_rendering_is_only_produced_after_the_claim_is_checked() {
        assert_eq!(
            inspect(known("text/plain"), b"hello"),
            Verdict::Text("hello")
        );
        assert_eq!(
            inspect(known("zenoh/string"), "온도".as_bytes()),
            Verdict::Text("온도")
        );
        assert_eq!(
            inspect(known("application/json"), b"{\"a\":[1,2,{\"b\":null}]}"),
            Verdict::Json(JsonSummary {
                top_level: JsonKind::Object,
                depth: 3
            })
        );
        assert_eq!(inspect(known("text/plain"), b""), Verdict::Empty);
    }

    /// The JSON scanner, against the grammar rather than against itself. Each
    /// row names what RFC 8259 says, and the rejects carry an offset.
    #[test]
    fn the_json_scanner_follows_rfc_8259_rather_than_being_permissive() {
        for (ok, kind) in [
            (&b"null"[..], JsonKind::Null),
            (b"true", JsonKind::Bool),
            (b"-0.5e+10", JsonKind::Number),
            (b"0", JsonKind::Number),
            (b"\"a\\u00e9b\"", JsonKind::String),
            (b"[]", JsonKind::Array),
            (b"{}", JsonKind::Object),
            (b"  { \"k\" : [ 1 , 2 ] } ", JsonKind::Object),
        ] {
            let got = scan_json(ok).unwrap_or_else(|e| panic!("{:?} rejected: {e:?}", ok));
            assert_eq!(got.top_level, kind, "{ok:?}");
        }

        for (bad, why) in [
            (&b"01"[..], "a leading zero admits no more digits"),
            (b"{\"a\":1,}", "no trailing comma"),
            (b"[1 2]", "a separator is required"),
            (b"\"unterminated", "a string must close"),
            (b"{'a':1}", "single quotes are not JSON"),
            (b"1.", "a fraction needs a digit"),
            (b"1e", "an exponent needs a digit"),
            (b"nul", "a literal must be complete"),
            (b"", "an empty document is not a value"),
            (b"{\"a\":\"b\nc\"}", "a raw control character in a string"),
        ] {
            let e = scan_json(bad);
            assert!(e.is_err(), "{why}: {bad:?} was accepted");
            let (at, _) = e.unwrap_err();
            assert!(at <= bad.len(), "{why}: offset out of range");
        }
    }

    /// R311y910 (open-debt item 432) — A DECLARED JSON PAYLOAD THAT IS NOT
    /// UTF-8 IS `NotAsDeclared`, NOT `Json`.
    ///
    /// # Why this is a defect and not a strictness
    ///
    /// RFC 8259 §8.1 makes UTF-8 part of what a JSON text IS, and this module's
    /// TEXT arm has always enforced it — `Verdict::Text` is a `from_utf8` and
    /// `Mismatch::NotUtf8` is the answer when it fails. The JSON arm did not,
    /// because the only place a non-ASCII byte can survive the grammar is
    /// inside a string and `Scanner::string` admitted anything from 0x20 up.
    /// So one module answered the same question two ways depending on which
    /// name the publisher used.
    ///
    /// # What the wrong answer was load-bearing FOR
    ///
    /// `Verdict::Json` means "it parsed", and `payload_decode::judge_claim`
    /// reads exactly that to decide whether a publisher's label survives being
    /// weighed against its bytes. A label that survives VETOES the operator's
    /// `--payload-format` rule and the data stays hidden. So this was not a
    /// cosmetic verdict: a body that is not JSON could protect a false
    /// `application/json` claim and cost the reader the topic.
    ///
    /// The control below is what stops the fix over-reaching: a MULTI-BYTE key
    /// that is valid UTF-8 must still be `Json`, which an ASCII-only check
    /// would have broken and which no existing fixture covered.
    #[test]
    fn a_declared_json_body_that_is_not_utf8_is_a_finding_and_not_a_parse() {
        let bad = [b'{', b'"', 0xFF, b'"', b':', b'1', b'}'];
        let declared = Encoding::Known {
            id: 5,
            name: "application/json",
            schema: None,
        };
        match inspect(declared, &bad) {
            Verdict::NotAsDeclared {
                declared: name,
                reason: Mismatch::NotJson { at, reason },
            } => {
                assert_eq!(name, "application/json");
                assert_eq!(at, 2, "byte 2 is the 0xFF");
                assert!(reason.contains("UTF-8"), "{reason}");
            }
            other => panic!("a body that is not UTF-8 is not a JSON text: {other:?}"),
        }
        // THE CONTROL, and it is the half a blanket ASCII check would break:
        // a multi-byte key is valid UTF-8 and therefore valid JSON.
        let good = "{\"온도\":21}".as_bytes();
        assert!(
            matches!(inspect(declared, good), Verdict::Json(_)),
            "a multi-byte key is a JSON text"
        );
        // And the two arms of this module now agree: the same bytes declared as
        // TEXT have always been `NotAsDeclared`, and JSON was the outlier.
        let as_text = Encoding::Known {
            id: 2,
            name: "zenoh/string",
            schema: None,
        };
        assert!(
            matches!(
                inspect(as_text, &bad),
                Verdict::NotAsDeclared {
                    reason: Mismatch::NotUtf8 { .. },
                    ..
                }
            ),
            "the text arm was already right, which is what made JSON the outlier"
        );
    }

    /// R311y914 (open-debt item 433) — A `application/cbor` LABEL CAN NOW BE
    /// REFUTED, which is the symptom the item was registered for.
    ///
    /// # Why the refusal is the interesting half
    ///
    /// `shape_of` answered [`Shape::Binary`] for `application/cbor`, so
    /// [`inspect`] answered [`Verdict::Opaque`], and `Opaque` is consistent with
    /// every claim there is. `payload_decode::judge_claim` reads exactly that:
    /// a claim it cannot REFUTE it treats as a veto over the operator's rule. So
    /// the state before this round was not "a cbor body renders as a byte count"
    /// — it was "a `--payload-format` rule cannot be applied to a cbor topic at
    /// all", which is strictly worse than having no decoder.
    ///
    /// Both directions are asserted because only the pair distinguishes the fix
    /// from a shape that refuses everything: bytes that ARE one CBOR item must
    /// come back [`Verdict::Cbor`], or the new arm would veto the honest
    /// publisher instead of the dishonest one.
    #[test]
    fn a_declared_cbor_body_is_judged_and_a_wrong_one_is_a_finding() {
        let declared = Encoding::Known {
            id: 8,
            name: "application/cbor",
            schema: None,
        };
        // {"a": 1} -- one well-formed data item.
        let good = [0xa1, 0x61, 0x61, 0x01];
        match inspect(declared, &good) {
            Verdict::Cbor(summary) => {
                assert_eq!(summary.top_level, CborKind::Map);
                assert_eq!(summary.depth, 1);
            }
            other => panic!("one well-formed CBOR map is not a finding: {other:?}"),
        }
        // A JSON document under a cbor label. `{` is 0x7b, which reads as major
        // type 3 with additional information 27 -- a text string whose LENGTH is
        // the next eight bytes -- and the document holds six. So the walk stops
        // at byte 1 reading the argument, not at the end reading content, and
        // the offset is asserted because that distinction is the diagnosis a
        // reader is handed.
        let json = br#"{"a":1}"#;
        match inspect(declared, json) {
            Verdict::NotAsDeclared {
                declared: name,
                reason: Mismatch::NotCbor { at, .. },
            } => {
                assert_eq!(name, "application/cbor");
                assert_eq!(at, 1, "the eight-byte length argument starts at byte 1");
            }
            other => panic!("a JSON body under a cbor label is a finding: {other:?}"),
        }
        // AND THE STATE THIS ROUND LEFT: `Opaque` is what the same call used to
        // answer, and it is what `judge_claim` reads as "cannot be refuted".
        assert!(
            !matches!(inspect(declared, json), Verdict::Opaque { .. }),
            "an `application/cbor` label that cannot be refuted vetoes the \
             operator's rule -- item 433's actual symptom"
        );
    }

    /// R311y914 — AND A CBOR VERDICT IS CONSISTENT, which is not the same claim.
    ///
    /// [`Verdict::is_consistent`] is what a caller asking "did everything
    /// verify" reads. A new verdict arm that fell through to `false` would make
    /// every honest cbor publisher look like a finding — the mirror of the
    /// defect above, and the one a test of `inspect` alone would miss.
    #[test]
    fn a_well_formed_cbor_verdict_counts_as_consistent() {
        let declared = Encoding::Known {
            id: 8,
            name: "application/cbor",
            schema: None,
        };
        assert!(inspect(declared, &[0xa1, 0x61, 0x61, 0x01]).is_consistent());
        assert!(!inspect(declared, br#"{"a":1}"#).is_consistent());
    }

    /// Nesting deeper than the scanner accepts is REPORTED, not accepted and
    /// not a stack overflow. The guard exists because this crate also builds
    /// for the MCU profile.
    #[test]
    fn a_document_deeper_than_the_scanner_accepts_is_refused_by_name() {
        let over = MAX_JSON_DEPTH + 5;
        let mut deep = alloc::vec![b'['; over];
        deep.push(b'1');
        deep.extend(core::iter::repeat_n(b']', over));
        let (_, reason) = scan_json(&deep).expect_err("must refuse");
        assert!(reason.contains("nesting"), "{reason}");

        // And a document AT the limit still parses, so the guard is a ceiling
        // rather than a blanket refusal.
        let mut ok = alloc::vec![b'['; MAX_JSON_DEPTH];
        ok.push(b'1');
        ok.extend(core::iter::repeat_n(b']', MAX_JSON_DEPTH));
        assert_eq!(scan_json(&ok).expect("at the limit").depth, MAX_JSON_DEPTH);
    }

    /// The shapes that must NOT be judged by a strict JSON scanner, because a
    /// false finding is worse than a missing one on a plane whose output IS
    /// findings.
    #[test]
    fn the_json_adjacent_encodings_are_not_judged_as_strict_json() {
        // `text/json5` is what the table spells it -- a name this test got
        // wrong first, which is why it reads the table rather than a literal.
        for name in ["text/json5", "application/json-seq", "application/jsonpath"] {
            assert_eq!(known(name).shape(), Shape::Utf8Text, "{name}");
            // json5 with a trailing comma is a legitimate json5 document; it
            // must come back as text, not as a contradiction.
            assert!(
                inspect(known(name), b"{a: 1,}").is_consistent(),
                "{name} produced a false finding"
            );
        }
        assert_eq!(known("application/json").shape(), Shape::Json);
        assert_eq!(known("text/json").shape(), Shape::Json);
    }
}
