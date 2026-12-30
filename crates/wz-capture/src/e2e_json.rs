// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The two VERDICT documents of the end-to-end protection doors: what building
//! a frame did, and what opening one found.
//!
//! They live beside the types that make the facts ([`crate::e2e_frame`]) rather
//! than in the C ABI crate, for the reason the other documents do: one
//! rendering, and a second consumer would not get to invent another.
//!
//! # `e2e_wrap`
//!
//! ```text
//! {"document":{"name":"e2e_wrap","revision":2},"ok":true,
//!  "profile":"demo-a","frame":"c2bf56b4...","payload_offset":16,"payload_bytes":4,
//!  "fields":[{"name":"crc","offset":0,"bytes":4,"raw":N,"value":N},
//!            {"name":"ident","offset":8,"bytes":4,"raw":N,"value":N,
//!             "parts":[{"name":"domain","value":3},...]}, ...],
//!  "crc_computed":N,
//!  "crc_fed":[{"item":"length","bytes":2,"hex":"0014"},{"item":"@payload","bytes":4},...],
//!  "length_field":20}
//! ```
//!
//! `raw` is the integer on the wire and `value` the logical value the parts are
//! cut from (`raw` with the `xor` undone). `crc_fed` lists, in feeding order,
//! exactly what went into the CRC, with the bytes of every header field so a
//! caller can check the arithmetic one step at a time; the body is counted and
//! not repeated, the bytes before the header (`@lead`) as the ones after it.
//!
//! The body is the caller's bytes or, when the values text has an `@body` member
//! ([`crate::e2e_body`]), the bytes the protobuf writer builds from the schema
//! and field values that member describes. In that case the document also has
//! `body_message`, the message the body is an instance of; it is ABSENT when the
//! body was bytes, so a frame built from bytes reads exactly as it did at
//! revision 1 but for the revision number.
//!
//! # `e2e_open`
//!
//! The same `profile`, `payload_offset`, `payload_bytes`, `fields` and
//! `crc_fed`, and in place of `frame` and the written values the facts a
//! receiver needs: `crc_ok`, `crc_computed`, and three about the length that
//! are INFORMATION and not part of the CRC verdict: `length_field` (what the
//! field holds), `length_expected` (what the profile's rule gives for this
//! frame) and `length_matches_frame`.
//!
//! From revision 2 the body may also be READ by its schema
//! ([`open_body_document`]): the document then has `body_message` after
//! `profile`, and `body` last, holding `decoded` and the typed listing of the
//! body's fields ([`crate::proto_decode_json`]) or the place and the reason the
//! body is not a message of that schema. A frame opened without a schema reads
//! exactly as it did at revision 1 but for the revision number.
//!
//! From revision 3 the header may also be compared with the values a caller
//! EXPECTS ([`open_expecting_document`]): the document then has `expectation`,
//! last, with `ok`, `checked` and the `differences`, each naming the field, the
//! part when there is one, the value expected and the value the frame carries.
//! The expected text is the one the wrap door takes for its values, and may state
//! a subset of the fields and of a split field's parts. A frame opened by either
//! earlier door reads as it did but for the revision number.
//!
//! # A refusal
//!
//! `{"document":{...},"ok":false,"profile_path":"/fields/0/bytes","reason":"...",
//! "message":"profile /fields/0/bytes: ..."}`. The input that was refused is
//! named by the key that locates the place: `profile_path` or `profile_offset`
//! for the profile text, `values_path` or `values_offset` for the values text and
//! `expected_path` or `expected_offset` for the expected text
//! (`_offset` when the text is not JSON, `_path` otherwise), and neither for a
//! refusal that is about no text (a body too long for the length field, a frame
//! shorter than the header). The key is ABSENT where it does not apply and never
//! `null`: a top-level `null` is what this ABI reserves for a plane it cannot
//! feed. `message` is the one-line form.
//!
//! A refusal that is about the BODY of an `e2e_wrap` carries `"stage":"body"`
//! (absent on every other): the `@body` member is not what it should be
//! (`values_path` is then a pointer into it, `/@body/files/0/name`), the body
//! is also given as bytes, or the protobuf writer refused it. The writer's
//! refusal is its own diagnostic in its own keys ([`crate::proto_encode_json`]):
//! `file`, `line` and `column` for the schema, `values_path` for a value that
//! does not fit, with `field` and `expected` when the value was for a
//! particular field. The pointer is a place in the text the caller passed, so
//! it starts with `/@body/values`; no frame is built around a body that was
//! not.
//!
//! The open door that reads the body carries `"stage":"body"` the same way, on
//! a refusal of its body description (`body_path` or `body_offset`) or of the
//! schema it names (the writer's `file`, `line` and `column`).
//!
//! # Integers
//!
//! A value that can reach 2^53 is a decimal string beyond it and a number
//! below, by the same rule every document here keeps
//! ([`wz_session_core::json::u64_into`]): a 7- or 8-byte field is therefore a
//! number or a string depending on its VALUE, and a consumer asks which before it
//! reads. Offsets and byte counts are always numbers.

use alloc::string::String;
use core::fmt::Write as _;

use wz_session_core::doc_out::{DocOut, JsonOut};
use wz_session_core::json::{escape_into, u64_into};
use wz_session_core::json5::Json5Value;

use crate::doc_revision::{envelope, E2E_OPEN, E2E_WRAP};
use crate::e2e_body::{self, Description, Scan, SchemaRef, BODY_KEY, BODY_VALUES_PATH};
use crate::e2e_frame::{self, BuildError, FieldReport, Values};
use crate::e2e_profile::{read_json, Cover, DocError, Profile, LEAD, PAYLOAD};
use crate::proto_decode::{DecodedField, LinkedSchema, Value};
use crate::proto_decode_json;
use crate::proto_encode::EncodeError;
use crate::proto_encode_json::push_refusal;

/// Which text a refusal is about.
#[derive(Clone, Copy)]
enum Source {
    Profile,
    Values,
    /// The open door's body description.
    Body,
    /// The expectation the open-expecting door compares the header with.
    Expected,
}

impl Source {
    fn word(self) -> &'static str {
        match self {
            Self::Profile => "profile",
            Self::Values => "values",
            Self::Body => "body",
            Self::Expected => "expected",
        }
    }
}

/// The key a refusal that is about the body carries, so a reader can tell it
/// from one about the header: present on those only, absent on every other.
const BODY_STAGE: &str = ",\"stage\":\"body\"";

/// A refusal of text, with the place it is at.
fn refuse_text(head: &str, source: Source, error: &DocError) -> String {
    refuse_text_at(head, "", source, error)
}

/// [`refuse_text`] with `stage` written between `ok` and the place, which is
/// empty for the header and [`BODY_STAGE`] for the body.
fn refuse_text_at(head: &str, stage: &str, source: Source, error: &DocError) -> String {
    let word = source.word();
    let (position, reason, message) = match error {
        DocError::Syntax { offset, expected } => {
            let reason = alloc::format!("the text is not JSON: expected {expected}");
            let message = alloc::format!("{word} at byte {offset}: {reason}");
            (
                alloc::format!(",\"{word}_offset\":{offset}"),
                reason,
                message,
            )
        }
        DocError::Invalid { path, reason } => {
            let mut position = alloc::format!(",\"{word}_path\":");
            escape_into(path, &mut position);
            let message = if path.is_empty() {
                alloc::format!("{word}: {reason}")
            } else {
                alloc::format!("{word} {path}: {reason}")
            };
            (position, reason.clone(), message)
        }
        DocError::NoRoom => {
            let reason = alloc::format!("{error}");
            let message = alloc::format!("{word}: {reason}");
            (String::new(), reason, message)
        }
    };
    let mut out = alloc::format!("{{{head},\"ok\":false{stage}{position},\"reason\":");
    escape_into(&reason, &mut out);
    out.push_str(",\"message\":");
    escape_into(&message, &mut out);
    out.push('}');
    out
}

/// A refusal of the body's writer, with the place in the values text it is at.
///
/// The writer's own diagnostic, in its own words and keys (`proto_encode_json`
/// keeps the one rendering), with the pointer moved to where the body's values
/// sit in the text the caller passed.
fn refuse_writer(head: &str, error: &EncodeError) -> String {
    let mut out = alloc::format!("{{{head},\"ok\":false{BODY_STAGE}");
    push_refusal(error, BODY_VALUES_PATH, &mut out);
    out.push('}');
    out
}

/// A refusal that is about no text.
fn refuse_plain(head: &str, reason: &str) -> String {
    let mut out = alloc::format!("{{{head},\"ok\":false,\"reason\":");
    escape_into(reason, &mut out);
    out.push_str(",\"message\":");
    escape_into(reason, &mut out);
    out.push('}');
    out
}

/// The header's fields as a JSON array under `key`, shared by the two verdict
/// documents here (`"fields"`) and by the capture row's block (`"header"`).
///
/// The text ends where the member goes, after the comma that separates it from
/// the one before: the key is written with no separator of its own.
pub(crate) fn push_fields(profile: &Profile, reports: &[FieldReport], key: &str, out: &mut String) {
    JsonOut::value_onto(out, |w| write_fields(profile, reports, key, w));
}

/// [`push_fields`] through any [`DocOut`]: the member `key` and its array.
pub(crate) fn write_fields<W: DocOut>(
    profile: &Profile,
    reports: &[FieldReport],
    key: &str,
    out: &mut W,
) {
    out.key(key);
    out.open_array();
    for report in reports {
        let field = &profile.fields()[report.index];
        out.open_map();
        out.key("name");
        out.text(&field.name);
        out.key("offset");
        out.uint(field.offset as u64);
        out.key("bytes");
        out.uint(field.bytes as u64);
        out.key("raw");
        out.uint_exact(report.raw);
        out.key("value");
        out.uint_exact(report.value);
        if !field.parts.is_empty() {
            out.key("parts");
            out.open_array();
            for (j, part) in field.parts.iter().enumerate() {
                out.open_map();
                out.key("name");
                out.text(&part.name);
                out.key("value");
                out.uint_exact(report.parts[j]);
                out.close_map();
            }
            out.close_array();
        }
        out.close_map();
    }
    out.close_array();
}

/// The `crc_fed` member, written as [`push_fields`] writes its own: after the
/// comma that separates it from the member before.
fn push_fed(profile: &Profile, frame: &[u8], payload_bytes: usize, out: &mut String) {
    JsonOut::value_onto(out, |w| write_fed(profile, frame, payload_bytes, w));
}

/// [`push_fed`] through any [`DocOut`]: the member `crc_fed` and its array.
fn write_fed<W: DocOut>(profile: &Profile, frame: &[u8], payload_bytes: usize, out: &mut W) {
    out.key("crc_fed");
    out.open_array();
    for item in &profile.crc().cover {
        match *item {
            Cover::Field(index) => {
                let field = &profile.fields()[index];
                out.open_map();
                out.key("item");
                out.text(&field.name);
                out.key("bytes");
                out.uint(field.bytes as u64);
                out.key("hex");
                out.hex(&frame[field.offset..field.offset + field.bytes]);
                out.close_map();
            }
            Cover::Payload => {
                out.open_map();
                out.key("item");
                out.text(PAYLOAD);
                out.key("bytes");
                out.uint(payload_bytes as u64);
                out.close_map();
            }
            Cover::Lead => {
                out.open_map();
                out.key("item");
                out.text(LEAD);
                out.key("bytes");
                out.uint(profile.header_offset() as u64);
                out.close_map();
            }
        }
    }
    out.close_array();
}

/// The `e2e_wrap` document for building a frame from `profile_text`,
/// `values_text` and the body: `payload` as it is, or, when `values_text` has an
/// `@body` member ([`crate::e2e_body`]), the bytes the protobuf writer builds
/// from the schema and values it describes (and `payload` then empty).
///
/// The first problem found is the one reported, in this order: the profile, the
/// values text (its shape, then the body's description, then the body's writer),
/// then the header values against the profile. The body is therefore built, or
/// refused, before a header value that names no field is, because the header
/// cannot be finished until the body's bytes are known.
pub fn wrap_document(profile_text: &str, values_text: &str, payload: &[u8]) -> String {
    let head = envelope(E2E_WRAP);
    let profile = match Profile::parse(profile_text) {
        Ok(p) => p,
        Err(e) => return refuse_text(&head, Source::Profile, &e),
    };
    settled(wrap_profiled(&head, &profile, values_text, payload, None))
}

/// A header value the SENDER supplies in place of the values text
/// ([`crate::e2e_sender::Sender`] supplies the counter it keeps).
pub(crate) struct Supplies<'a> {
    /// The header field.
    pub field: &'a str,
    /// Its value.
    pub value: u64,
}

/// The wrap of an already read profile with one header value supplied by the
/// sender: `Ok` is the success document and `Err` a refusal, so a caller that
/// keeps state can tell the two apart without reading the text it was handed.
/// A values text that states the supplied field itself is refused: there is no
/// rule for which of the two would win.
pub(crate) fn wrap_supplied(
    profile: &Profile,
    values_text: &str,
    payload: &[u8],
    supplies: Supplies<'_>,
) -> Result<String, String> {
    wrap_profiled(
        &envelope(E2E_WRAP),
        profile,
        values_text,
        payload,
        Some(supplies),
    )
}

/// The refusal document for a profile text that is not one.
pub(crate) fn profile_refusal(error: &DocError) -> String {
    refuse_text(&envelope(E2E_WRAP), Source::Profile, error)
}

/// A refused profile text in another document's envelope `head`: the same
/// place keys (`profile_path`, `profile_offset`) and words, so a profile is
/// refused alike by every door that takes one. Only the structural report,
/// which exists with `dissect`, takes a profile in another envelope.
#[cfg(feature = "dissect")]
pub(crate) fn profile_refusal_in(head: &str, error: &DocError) -> String {
    refuse_text(head, Source::Profile, error)
}

/// A refusal that is about no text, in the `e2e_wrap` envelope.
pub(crate) fn plain_refusal(reason: &str) -> String {
    refuse_plain(&envelope(E2E_WRAP), reason)
}

/// Either side of a wrap result, as the document it is.
fn settled(result: Result<String, String>) -> String {
    match result {
        Ok(document) | Err(document) => document,
    }
}

/// The body of [`wrap_document`] once the profile is read.
fn wrap_profiled(
    head: &str,
    profile: &Profile,
    values_text: &str,
    payload: &[u8],
    supplies: Option<Supplies<'_>>,
) -> Result<String, String> {
    match e2e_body::scan(values_text) {
        Scan::Plain => match Values::parse(values_text) {
            Ok(values) => wrap_frame(head, profile, &values, payload, None, supplies),
            Err(e) => Err(refuse_text(head, Source::Values, &e)),
        },
        Scan::Refused(e) => Err(refuse_text_at(head, BODY_STAGE, Source::Values, &e)),
        Scan::Body(tree) => wrap_described(head, profile, &tree, payload, supplies),
    }
}

/// The wrap of a values text that carries an `@body` member: the header values
/// are its other members, and the body is built from what the member describes.
fn wrap_described(
    head: &str,
    profile: &Profile,
    tree: &Json5Value,
    payload: &[u8],
    supplies: Option<Supplies<'_>>,
) -> Result<String, String> {
    let values = match Values::from_tree(tree, &[BODY_KEY]) {
        Ok(v) => v,
        Err(e) => return Err(refuse_text(head, Source::Values, &e)),
    };
    let description = match Description::read(tree) {
        Ok(d) => d,
        Err(e) => return Err(refuse_text_at(head, BODY_STAGE, Source::Values, &e)),
    };
    if !payload.is_empty() {
        return Err(refuse_text_at(
            head,
            BODY_STAGE,
            Source::Values,
            &e2e_body::given_twice(),
        ));
    }
    // The writer's refusal ends the call: there is no path on which a frame is
    // finished around a body the writer refused.
    let body = match description.encode() {
        Ok(bytes) => bytes,
        Err(e) => return Err(refuse_writer(head, &e)),
    };
    wrap_frame(
        head,
        profile,
        &values,
        &body,
        Some(description.message()),
        supplies,
    )
}

/// Build the frame around `payload` and render the success, or the refusal of
/// the header values. `body_message` is the schema message the body was built
/// from, when it was built here. `supplies` is the header value the sender adds
/// to the ones the caller wrote; it is judged HERE, with the header values and
/// after the body, which is where the order the doors document puts them.
fn wrap_frame(
    head: &str,
    profile: &Profile,
    values: &Values,
    payload: &[u8],
    body_message: Option<&str>,
    supplies: Option<Supplies<'_>>,
) -> Result<String, String> {
    let supplied;
    let values = match supplies {
        None => values,
        Some(s) => {
            if values.states(s.field) {
                let path = crate::e2e_profile::child("", s.field);
                let error = DocError::invalid(
                    path,
                    "the sender supplies this field, so the values text must not state it",
                );
                return Err(refuse_text(head, Source::Values, &error));
            }
            supplied = values.clone().whole(s.field, s.value);
            &supplied
        }
    };
    let built = match e2e_frame::build(profile, values, payload) {
        Ok(b) => b,
        Err(BuildError::Values(e)) => return Err(refuse_text(head, Source::Values, &e)),
        Err(e) => return Err(refuse_plain(head, &alloc::format!("{e}"))),
    };

    let mut out = alloc::format!("{{{head},\"ok\":true,\"profile\":");
    escape_into(profile.name(), &mut out);
    if let Some(message) = body_message {
        out.push_str(",\"body_message\":");
        escape_into(message, &mut out);
    }
    out.push_str(",\"frame\":\"");
    wz_session_core::doc_out::hex_onto(&built.bytes, &mut out);
    let _ = write!(
        out,
        "\",\"payload_offset\":{},\"payload_bytes\":{},",
        built.payload_offset, built.payload_bytes
    );
    push_fields(profile, &built.fields, "fields", &mut out);
    out.push_str(",\"crc_computed\":");
    u64_into(built.crc, &mut out);
    out.push(',');
    push_fed(profile, &built.bytes, built.payload_bytes, &mut out);
    out.push_str(",\"length_field\":");
    u64_into(built.length, &mut out);
    out.push('}');
    Ok(out)
}

/// The `e2e_open` document for reading `frame` under `profile_text`.
pub fn open_document(profile_text: &str, frame: &[u8]) -> String {
    let head = envelope(E2E_OPEN);
    let profile = match Profile::parse(profile_text) {
        Ok(p) => p,
        Err(e) => return refuse_text(&head, Source::Profile, &e),
    };
    let opened = match e2e_frame::open(&profile, frame) {
        Ok(o) => o,
        Err(e) => return refuse_plain(&head, &alloc::format!("{e}")),
    };
    let mut out = opened_head(&head, &profile, frame, &opened, None);
    out.push('}');
    out
}

/// The `e2e_open` document for reading `frame` under `profile_text`, with its
/// BODY read by the schema `body_text` describes ([`crate::e2e_body`]'s schema
/// keys: `files`, `root_file`, `message`).
///
/// The document is [`open_document`]'s, and adds `body_message`, the message
/// the body was read as, and `body`: `{"decoded":true,"fields":[...]}` with the
/// typed listing ([`crate::proto_decode_json`]), or `{"decoded":false,
/// "offset":N,"field":"pkg.M.f","reason":"..."}` when the body is not a
/// message of the schema (`field` only when the problem is inside a field the
/// schema knows). Every offset is a place in the FRAME.
///
/// The body is read whatever the header says. Its extent is the frame less the
/// header, never the length field, which is information here as it is in
/// [`open_document`]: a frame whose CRC fails or whose length field disagrees
/// with the frame still has its bytes read, and the reader holding a failed
/// CRC is the one who most wants to see what the body says. A body that does
/// not decode is a fact about the frame and not a refusal of the call.
///
/// The first problem refused is the one reported, in this order: the profile,
/// the body description (`body_path` or `body_offset`, with `"stage":"body"`),
/// the schema (the writer's `file`, `line` and `column`, with
/// `"stage":"body"`), then a frame shorter than the header.
pub fn open_body_document(profile_text: &str, body_text: &str, frame: &[u8]) -> String {
    let head = envelope(E2E_OPEN);
    let profile = match Profile::parse(profile_text) {
        Ok(p) => p,
        Err(e) => return refuse_text(&head, Source::Profile, &e),
    };
    let tree = match read_json(body_text) {
        Ok(tree) => tree,
        Err(e) => return refuse_text_at(&head, BODY_STAGE, Source::Body, &e.into()),
    };
    let described = match SchemaRef::read_description(&tree) {
        Ok(d) => d,
        Err(e) => return refuse_text_at(&head, BODY_STAGE, Source::Body, &e),
    };
    let schema = match LinkedSchema::link(&described.files, described.root_file, described.message)
    {
        Ok(s) => s,
        Err(d) => return refuse_writer(&head, &EncodeError::Schema(d)),
    };
    let opened = match e2e_frame::open(&profile, frame) {
        Ok(o) => o,
        Err(e) => return refuse_plain(&head, &alloc::format!("{e}")),
    };
    let mut out = opened_head(&head, &profile, frame, &opened, Some(schema.message()));
    out.push_str(",\"body\":");
    // `open` refused a frame that ends before its header does, so the body is there.
    let body = e2e_frame::body(&profile, frame).unwrap_or_default();
    match schema.decode(&body) {
        Ok(mut fields) => {
            place_in_frame(&profile, &mut fields);
            out.push_str("{\"decoded\":true,\"fields\":");
            proto_decode_json::push_fields(&fields, 0, &mut out);
        }
        Err(e) => {
            let at = profile.frame_offset_of(e.offset);
            let _ = write!(out, "{{\"decoded\":false,\"offset\":{at}");
            if let Some(field) = &e.field {
                out.push_str(",\"field\":");
                escape_into(field, &mut out);
            }
            out.push_str(",\"reason\":");
            escape_into(&e.reason, &mut out);
        }
    }
    out.push_str("}}");
    out
}

/// Move fields decoded from a frame's body, and the fields of the messages
/// they hold, to where their bytes lie in the frame: past the header, or
/// before it for a profile that places the header after an offset.
fn place_in_frame(profile: &Profile, fields: &mut [DecodedField]) {
    for field in fields {
        (field.start, field.end) = profile.frame_span_of(field.start, field.end);
        if let Value::Message(inner) = &mut field.value {
            place_in_frame(profile, inner);
        }
    }
}

/// The `e2e_open` document for reading `frame` under `profile_text`, with the
/// header values `expected_text` states compared against what the frame carries
/// ([`e2e_frame::expect`]).
///
/// The document is [`open_document`]'s and adds `expectation`, last:
///
/// ```text
/// "expectation":{"ok":false,"checked":2,
///                "differences":[{"field":"ident","part":"msg","expected":6721,"found":6720}]}
/// ```
///
/// `ok` is that there is no difference, `checked` how many values were compared
/// (a plain field is one, each part named is one), and each difference names the
/// field, the part when the field is split and the expectation named one (the key
/// is ABSENT otherwise, never `null`), what was expected and what the frame
/// carries, both as the logical value. It is a fact about the frame like
/// `crc_ok`: a frame that differs is still a successful answer.
///
/// The first problem refused is the one reported, in this order: the profile, the
/// expected text (`expected_offset` when it is not JSON, `expected_path` when it
/// is JSON and not a set of values), a frame shorter than the header, then the
/// expected values against the profile (`expected_path`).
pub fn open_expecting_document(profile_text: &str, expected_text: &str, frame: &[u8]) -> String {
    let head = envelope(E2E_OPEN);
    let profile = match Profile::parse(profile_text) {
        Ok(p) => p,
        Err(e) => return refuse_text(&head, Source::Profile, &e),
    };
    let expected = match Values::parse(expected_text) {
        Ok(v) => v,
        Err(e) => return refuse_text(&head, Source::Expected, &e),
    };
    let opened = match e2e_frame::open(&profile, frame) {
        Ok(o) => o,
        Err(e) => return refuse_plain(&head, &alloc::format!("{e}")),
    };
    let found = match e2e_frame::expect(&profile, &expected, &opened) {
        Ok(found) => found,
        Err(e) => return refuse_text(&head, Source::Expected, &e),
    };
    let mut out = opened_head(&head, &profile, frame, &opened, None);
    let _ = write!(
        out,
        ",\"expectation\":{{\"ok\":{},\"checked\":{},\"differences\":[",
        found.differences.is_empty(),
        found.checked
    );
    for (i, difference) in found.differences.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str("{\"field\":");
        escape_into(&difference.field, &mut out);
        if let Some(part) = &difference.part {
            out.push_str(",\"part\":");
            escape_into(part, &mut out);
        }
        out.push_str(",\"expected\":");
        u64_into(difference.expected, &mut out);
        out.push_str(",\"found\":");
        u64_into(difference.found, &mut out);
        out.push('}');
    }
    out.push_str("]}}");
    out
}

/// An opened frame's document, without its closing brace: the facts both open
/// doors report, and `body_message` when the body is read by a schema.
fn opened_head(
    head: &str,
    profile: &Profile,
    frame: &[u8],
    opened: &e2e_frame::OpenedFrame,
    body_message: Option<&str>,
) -> String {
    let mut out = alloc::format!("{{{head},\"ok\":true,\"profile\":");
    escape_into(profile.name(), &mut out);
    if let Some(message) = body_message {
        out.push_str(",\"body_message\":");
        escape_into(message, &mut out);
    }
    let _ = write!(
        out,
        ",\"payload_offset\":{},\"payload_bytes\":{},",
        opened.payload_offset, opened.payload_bytes
    );
    push_fields(profile, &opened.fields, "fields", &mut out);
    let _ = write!(out, ",\"crc_ok\":{},\"crc_computed\":", opened.crc_ok);
    u64_into(opened.crc_computed, &mut out);
    out.push(',');
    push_fed(profile, frame, opened.payload_bytes, &mut out);
    out.push_str(",\"length_field\":");
    u64_into(opened.length_found, &mut out);
    out.push_str(",\"length_expected\":");
    u64_into(opened.length_expected, &mut out);
    let _ = write!(
        out,
        ",\"length_matches_frame\":{}",
        opened.length_matches_frame
    );
    out
}
