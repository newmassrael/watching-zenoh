// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Building and opening a protected frame under a [`Profile`].
//!
//! Both directions are stateless functions of the profile and their input. The
//! only state a protected link has, the counter, is an input of [`build`] and
//! an output of [`open`]; what a receiver does with a SEQUENCE of counters is
//! [`crate::e2e_judge`]'s.
//!
//! # Build
//!
//! [`build`] takes the values of every field the mechanism does not compute
//! ([`Values`]: a number for a plain field, one number per part for a split
//! one, and the counter) and the body. It lays the fields out in wire order as
//! big-endian integers, computes the length from the body, feeds the CRC the
//! covered pieces in the profile's order, and writes the CRC. A value that does
//! not fit is REFUSED, never truncated: a field that silently lost its high
//! bits would be a frame about some other message.
//!
//! # Open
//!
//! [`open`] reads every field, undoes the `xor`, splits, and recomputes the CRC
//! over the received bytes. It reports three facts about the length, none of
//! which is a verdict: the value in the field, the value a sender using the
//! profile's rule would have written for this frame, and whether they agree.
//! The CRC takes the length field as it stands on the wire, never a length
//! recomputed from the frame. That is what keeps the two questions apart: a
//! sender that counts the length by another rule than the profile's still
//! produces frames whose CRC verifies, and shows only as
//! `length_matches_frame == false`; damage shows as `crc_ok == false`, with the
//! length facts clean unless the length field itself was hit. A consumer reads
//! the pair and can tell "the sender counts differently" from "bytes were
//! damaged" instead of reading both as damage.
//!
//! A frame that ends before its header does is the only thing [`open`]
//! refuses; every other defect is a fact in the result. The body is whatever
//! is not the header: the bytes after it, and the bytes before it when the
//! profile places the header after an offset ([`body`] joins the two). Its
//! extent is never taken from the length field.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::ffi::CStr;

use wz_app_schema::e2e_values::{check_fits, PartNames};
use wz_app_schema::layout_table::Order;
use wz_app_schema::refusal;
use wz_session_core::bounded::{heap_rows, heap_text_copy, CapacityFull};
use wz_session_core::byte_cells::zeroed_bytes;
use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, PieceOut, Pieces};

use crate::e2e_crc::Digest;
use crate::e2e_profile::{Cover, DocError, Field, Pointer, Profile, Refused};

pub use wz_app_schema::e2e_values::{Supplied, Values, ADDRESS};

/// Why a frame could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuildError {
    /// A value is missing, unknown, of the wrong shape, or does not fit; the
    /// path points into the values document.
    Values(DocError),
    /// The body is longer than the length field can describe.
    PayloadTooLong {
        /// The body's size.
        payload_bytes: usize,
        /// The length value that body would need.
        length: u64,
        /// The length field.
        field: String,
        /// The field's width in bytes.
        field_bytes: usize,
        /// The largest value the field holds.
        max: u64,
    },
    /// The body is shorter than the bytes the profile places before the
    /// header (`frame.header_offset`).
    PayloadShorterThanOffset {
        /// The body's size.
        payload_bytes: usize,
        /// The bytes of body the header follows.
        header_offset: usize,
    },
    /// The frame's whole size lies outside the profile's `frame` bounds.
    FrameSize {
        /// The frame's size.
        frame_bytes: usize,
        /// The fewest bytes the profile allows, when it bounds them.
        min_bytes: Option<usize>,
        /// The most bytes the profile allows, when it bounds them.
        max_bytes: Option<usize>,
    },
}

impl BuildError {
    /// The rule that refuses, in words of the program's image: no value of the call is in it, so a
    /// door tells it and takes no memory for it.
    pub fn sentence(&self) -> &'static CStr {
        match self {
            Self::Values(DocError::NoRoom) => c"no memory is left for the header's values",
            Self::Values(_) => c"the header values are not those the profile asks for",
            Self::PayloadTooLong { .. } => {
                c"the body is longer than the profile's length field can state"
            }
            Self::PayloadShorterThanOffset { .. } => {
                c"the body is shorter than the bytes the profile places before the header"
            }
            Self::FrameSize { .. } => c"the frame's size is outside the profile's frame bounds",
        }
    }
}

impl BuildError {
    /// Whether it is the heap's refusal, which says nothing of the values or the body.
    pub fn is_no_room(&self) -> bool {
        matches!(self, Self::Values(why) if why.is_no_room())
    }
}

impl<T> From<CapacityFull<T>> for BuildError {
    fn from(full: CapacityFull<T>) -> Self {
        Self::Values(full.into())
    }
}

wz_session_core::nested_pieces!(BuildError);

impl Pieces for BuildError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Values(e) => put_pieces!(out, e),
            Self::PayloadTooLong {
                payload_bytes,
                length,
                field,
                field_bytes,
                max,
            } => put_pieces!(
                out,
                "a body of ",
                payload_bytes,
                " bytes makes the length ",
                length,
                ", which does not \
                 fit the ",
                field_bytes,
                "-byte length field `",
                field,
                "` (largest ",
                max,
                ")"
            ),
            Self::PayloadShorterThanOffset {
                payload_bytes,
                header_offset,
            } => put_pieces!(
                out,
                "a body of ",
                payload_bytes,
                " bytes is shorter than the ",
                header_offset,
                " bytes the \
                 profile places before the header"
            ),
            Self::FrameSize {
                frame_bytes,
                min_bytes,
                max_bytes,
            } => {
                put_pieces!(
                    out,
                    "a frame of ",
                    frame_bytes,
                    " bytes is outside the profile's frame"
                );
                match (min_bytes, max_bytes) {
                    (Some(min), Some(max)) => put_pieces!(out, " of ", min, " to ", max, " bytes"),
                    (Some(min), None) => put_pieces!(out, " of at least ", min, " bytes"),
                    (None, Some(max)) => put_pieces!(out, " of at most ", max, " bytes"),
                    (None, None) => {}
                }
            }
        }
    }
}

impl From<Refused> for BuildError {
    fn from(refused: Refused) -> Self {
        Self::Values(refused.into())
    }
}

impl core::fmt::Display for BuildError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// Why a frame could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenError {
    /// There is not even a whole header.
    ShortFrame {
        /// The frame's size.
        have: usize,
        /// The header's size.
        need: usize,
    },
    /// The frame ends before the header the profile places after some bytes
    /// of the body (`frame.header_offset`) does.
    ShortOfHeaderEnd {
        /// The frame's size.
        have: usize,
        /// The bytes of body before the header.
        header_offset: usize,
        /// Where the header ends.
        need: usize,
    },
}

wz_session_core::nested_pieces!(OpenError);

impl Pieces for OpenError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::ShortFrame { have, need } => put_pieces!(
                out,
                "the frame is ",
                have,
                " bytes and the header alone is ",
                need
            ),
            Self::ShortOfHeaderEnd {
                have,
                header_offset,
                need,
            } => put_pieces!(
                out,
                "the frame is ",
                have,
                " bytes and its header, after ",
                header_offset,
                " bytes of the \
                 body, ends at byte ",
                need
            ),
        }
    }
}

impl core::fmt::Display for OpenError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        show(self, f)
    }
}

/// One field of a built or opened frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldReport {
    /// Index into [`Profile::fields`].
    pub index: usize,
    /// The integer on the wire.
    pub raw: u64,
    /// The logical value: `raw` with the `xor` undone, which is what the parts
    /// are cut from.
    pub value: u64,
    /// The value of each part, in the order the profile declares them; empty
    /// for a plain field.
    pub parts: Vec<u64>,
}

/// A frame [`build`] made, with every step it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltFrame {
    /// The frame: the bytes of the body the profile places before the header
    /// ([`Profile::header_offset`], none by default), the header, then the
    /// rest of the body.
    pub bytes: Vec<u8>,
    /// Every header field, in wire order.
    pub fields: Vec<FieldReport>,
    /// The CRC that was written.
    pub crc: u64,
    /// The length that was written.
    pub length: u64,
    /// Where the body after the header starts.
    pub payload_offset: usize,
    /// The size of the body after the header.
    pub payload_bytes: usize,
}

/// A frame [`open`] read: its fields and the facts about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedFrame {
    /// Every header field, in wire order.
    pub fields: Vec<FieldReport>,
    /// The CRC field as received.
    pub crc_found: u64,
    /// The CRC recomputed over the received bytes.
    pub crc_computed: u64,
    /// Whether they agree.
    pub crc_ok: bool,
    /// The length field as received.
    pub length_found: u64,
    /// What the profile's length rule gives for this frame's body.
    pub length_expected: u64,
    /// Whether they agree. Information, not a verdict.
    pub length_matches_frame: bool,
    /// Where the body after the header starts.
    pub payload_offset: usize,
    /// The size of the body after the header: the frame less the header and
    /// the bytes before it.
    pub payload_bytes: usize,
}

impl OpenedFrame {
    /// The counter, as the judge reads it.
    pub fn counter(&self, profile: &Profile) -> u64 {
        self.fields
            .get(profile.counter().field)
            .map_or(0, |report| report.value)
    }
}

/// The value of `bytes`, most significant first: the inverse of `write_be`, and
/// a copy into the tail of a value's big-endian bytes for the same reason. A
/// field is at most 8 bytes wide (the profile refuses a wider one); of more,
/// the last 8 are read.
pub(crate) fn read_be(bytes: &[u8]) -> u64 {
    Order::Big.read(bytes)
}

/// Write the low `out.len()` bytes of `value`, most significant first. A field
/// is at most 8 bytes wide (the profile refuses a wider one), so this is a
/// copy of the tail of the value's own big-endian bytes, at most 8 of them: a
/// per-byte shift loop over a length the compiler cannot bound is vectorised
/// at every inlined call.
pub(crate) fn write_be(out: &mut [u8], value: u64) {
    Order::Big.write(out, value);
}

/// The bytes of `frame` `field` stands in. Every field lies inside the header
/// and no frame shorter than its header is opened ([`open_view`]) or built, so
/// for a field of the frame's profile the window is whole; of another, it is
/// what of it the frame holds.
pub(crate) fn window<'f>(frame: &'f [u8], field: &Field) -> &'f [u8] {
    let rest = frame.get(field.offset..).unwrap_or_default();
    rest.get(..field.bytes).unwrap_or(rest)
}

/// [`window`], to write.
pub(crate) fn window_mut<'f>(frame: &'f mut [u8], field: &Field) -> &'f mut [u8] {
    let rest = frame.get_mut(field.offset..).unwrap_or_default();
    let bytes = field.bytes.min(rest.len());
    rest.get_mut(..bytes).unwrap_or_default()
}

/// Feed one covered piece of `frame` to `digest`, as it stands on the wire.
pub(crate) fn feed(profile: &Profile, digest: &mut Digest<'_>, item: Cover, frame: &[u8]) {
    match item {
        Cover::Field(index) => {
            if let Some(field) = profile.fields().get(index) {
                digest.update(window(frame, field));
            }
        }
        Cover::Payload => digest.update(frame.get(profile.body_offset()..).unwrap_or_default()),
        Cover::Lead => digest.update(frame.get(..profile.header_offset()).unwrap_or(frame)),
    }
}

/// The body of `frame` with the header taken out: where it lies when the
/// header starts the frame, and the bytes before the header joined to the
/// ones after it when the profile places it after an offset. `None` for a
/// frame that ends before its header does. [`Profile::frame_offset_of`] says
/// where a byte of it sits in the frame.
pub fn body<'f>(profile: &Profile, frame: &'f [u8]) -> Option<Cow<'f, [u8]>> {
    let (before, rest) = frame.split_at_checked(profile.header_offset())?;
    let tail = rest.get(profile.header_bytes()..)?;
    if before.is_empty() {
        return Some(Cow::Borrowed(tail));
    }
    let mut joined = Vec::with_capacity(before.len() + tail.len());
    joined.extend_from_slice(before);
    joined.extend_from_slice(tail);
    Some(Cow::Owned(joined))
}

/// Refused when `payload_bytes` of body cannot fill the bytes `profile` places
/// before the header.
pub(crate) fn lead_fits(profile: &Profile, payload_bytes: usize) -> Result<(), BuildError> {
    let header_offset = profile.header_offset();
    if payload_bytes >= header_offset {
        return Ok(());
    }
    Err(BuildError::PayloadShorterThanOffset {
        payload_bytes,
        header_offset,
    })
}

/// The CRC of `frame` as the profile feeds it: the covered pieces, in the
/// profile's order, each as it stands on the wire.
pub(crate) fn crc_over(profile: &Profile, frame: &[u8]) -> u64 {
    let mut digest = Digest::start(&profile.crc().engine);
    for &item in &profile.crc().cover {
        feed(profile, &mut digest, item, frame);
    }
    digest.finish()
}

/// Refused when a frame of `frame_bytes` lies outside `profile`'s `frame` bounds.
pub(crate) fn frame_size(profile: &Profile, frame_bytes: usize) -> Result<(), BuildError> {
    let bounds = profile.frame();
    if bounds.admits(frame_bytes) {
        return Ok(());
    }
    Err(BuildError::FrameSize {
        frame_bytes,
        min_bytes: bounds.min_bytes,
        max_bytes: bounds.max_bytes,
    })
}

/// Build the frame for `values` and `payload` under `profile`. The payload's
/// first `frame.header_offset` bytes, when the profile states one, come before
/// the header and the rest after it. A payload shorter than that offset, and a
/// frame outside the profile's `frame` bounds, are refused.
pub fn build(profile: &Profile, values: &Values, payload: &[u8]) -> Result<BuiltFrame, BuildError> {
    build_sized(profile, values, payload, true)
}

/// The header a sender stamps every frame from: [`build`] of no payload, which
/// neither the profile's `frame` bounds nor its header offset judge, as no
/// frame is ever that header alone unless a payload makes it one. The bytes
/// before the header, when the profile places some there, are zeros that
/// every frame's own bytes replace.
pub(crate) fn build_template(profile: &Profile, values: &Values) -> Result<BuiltFrame, BuildError> {
    build_sized(profile, values, &[], false)
}

/// What [`build_template`] refuses of `values`, judged without writing the header or computing
/// its CRC: a reader that only judges whether a sender could be made links neither.
pub(crate) fn check_template(profile: &Profile, values: &Values) -> Result<(), BuildError> {
    resolve_header(profile, values, 0, false).map(|_| ())
}

/// What a header carries before it is written.
struct Resolved {
    length: u64,
    /// Each field's logical value and parts, in the profile's order; the CRC's value is 0.
    fields: Vec<(u64, Vec<u64>)>,
}

/// What a frame of `values` and a payload of `payload_bytes` carries in its header, refused in
/// the order [`build`] refuses: the names `values` states, the length, the bounds when
/// `bounded`, then each field.
// Out of line: the header a sender stamps and the one its check judges are read by one body, once.
#[inline(never)]
fn resolve_header(
    profile: &Profile,
    values: &Values,
    payload_bytes: usize,
    bounded: bool,
) -> Result<Resolved, BuildError> {
    values.check_names(profile)?;
    let length = profile.length_for(payload_bytes);
    if let Some(length_field) = profile.fields().get(profile.length().field) {
        if length > length_field.max_value() {
            return Err(BuildError::PayloadTooLong {
                payload_bytes,
                length,
                field: heap_text_copy(&length_field.name).ok_or(CapacityFull(()))?,
                field_bytes: length_field.bytes,
                max: length_field.max_value(),
            });
        }
    }

    if bounded {
        lead_fits(profile, payload_bytes)?;
        frame_size(profile, profile.header_bytes() + payload_bytes)?;
    }

    Ok(Resolved {
        length,
        fields: values.resolve(profile, length)?,
    })
}

fn build_sized(
    profile: &Profile,
    values: &Values,
    payload: &[u8],
    bounded: bool,
) -> Result<BuiltFrame, BuildError> {
    let Resolved {
        length,
        fields: resolved,
    } = resolve_header(profile, values, payload.len(), bounded)?;
    let fields = profile.fields();
    let crc_at = profile.crc().field;
    let (lead, header) = (profile.header_offset(), profile.header_bytes());
    let (before, after) = payload.split_at_checked(lead).unwrap_or((payload, &[]));
    // A payload short of the bytes before the header is built only as a template, its lead
    // filled with zeros.
    let mut bytes = zeroed_bytes(lead + header + after.len()).ok_or(CapacityFull(()))?;
    if let Some((front, back)) = bytes.split_at_mut_checked(lead + header) {
        if let Some(front) = front.get_mut(..before.len()) {
            front.copy_from_slice(before);
        }
        if let Some(back) = back.get_mut(..after.len()) {
            back.copy_from_slice(after);
        }
    }

    let mut reports: Vec<FieldReport> = heap_rows(fields.len())?;
    for (index, (field, (value, parts))) in fields.iter().zip(resolved).enumerate() {
        let raw = value ^ field.xor;
        write_be(window_mut(&mut bytes, field), raw);
        reports.push(FieldReport {
            index,
            raw,
            value,
            parts,
        });
    }

    let crc = crc_over(profile, &bytes);
    if let (Some(crc_field), Some(report)) = (fields.get(crc_at), reports.get_mut(crc_at)) {
        write_be(window_mut(&mut bytes, crc_field), crc);
        report.raw = crc;
        report.value = crc;
    }

    Ok(BuiltFrame {
        bytes,
        fields: reports,
        crc,
        length,
        payload_offset: lead + header,
        payload_bytes: after.len(),
    })
}

/// One header value a caller expected and the frame does not carry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// The header field.
    pub field: String,
    /// The part of it, when the field is split and the expectation named parts.
    pub part: Option<String>,
    /// What the caller expected.
    pub expected: u64,
    /// What the frame carries: the logical value, with the `xor` undone, as the
    /// values a frame is built from are.
    pub found: u64,
}

/// What [`expect`] found: how many values it compared and which of them differ.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expectation {
    /// The values compared: a plain field is one, each part named is one.
    pub checked: usize,
    /// The ones that differ, in the order the expectation states them.
    pub differences: Vec<Difference>,
}

/// Compare the header values `expected` states with the ones an opened frame
/// carries.
///
/// The expectation is read as the values a frame is built from are
/// ([`Values`]): a plain field is a number, a split field an object of numbers
/// keyed by part name, and what is compared is the LOGICAL value, with the `xor`
/// undone. Unlike a build, it may state a SUBSET: a Data ID is one part of a
/// split field, and a caller that knows only that part says only that part.
///
/// It is the same text the wrap door takes and is judged by the same rules where
/// they apply: a name that is no field, the CRC and the length (which are
/// judged by `crc_ok` and `length_matches_frame` and have nothing to expect), a
/// number for a split field, an object for a plain one, a part the field does
/// not have, a value stated twice, and a value that does not fit its field or
/// part, are refused with the path into the expected text. A value that cannot
/// fit can never match, so it is a mistake in the text and not a finding.
pub fn expect(
    profile: &Profile,
    expected: &Values,
    opened: &OpenedFrame,
) -> Result<Expectation, DocError> {
    compare(profile, expected, opened).map_err(DocError::from)
}

fn compare(
    profile: &Profile,
    expected: &Values,
    opened: &OpenedFrame,
) -> Result<Expectation, Refused> {
    let (crc_at, length_at) = (profile.crc().field, profile.length().field);
    let mut checked = 0;
    let mut differences = Vec::new();
    let doc = Pointer::text("");
    for (i, (name, supplied)) in expected.entries().iter().enumerate() {
        let path = doc.key(name);
        let found = profile
            .fields()
            .iter()
            .enumerate()
            .find(|(_, f)| f.name == *name);
        let Some((index, field)) = found else {
            return Err(refusal![path, "no field is called `", name, "`"]);
        };
        if index == crc_at || index == length_at {
            let (role, judged_by) = if index == crc_at {
                ("crc", "crc_ok")
            } else {
                ("length", "length_matches_frame")
            };
            return Err(refusal![
                path,
                "the ",
                role,
                " field `",
                name,
                "` is judged by `",
                judged_by,
                "`: leave it out"
            ]);
        }
        if expected
            .entries()
            .iter()
            .take(i)
            .any(|(earlier, _)| earlier == name)
        {
            return Err(refusal![path, "the field `", name, "` is stated twice"]);
        }
        let Some(report) = opened.fields.get(index) else {
            return Err(read_elsewhere(&path));
        };
        match supplied {
            Supplied::Whole(value) => {
                if !field.parts.is_empty() {
                    return Err(refusal![
                        path,
                        "the field `",
                        name,
                        "` is split into parts: state an object with some of ",
                        PartNames(field)
                    ]);
                }
                check_fits(&path, *value, field, None)?;
                checked += 1;
                if *value != report.value {
                    differences.push(Difference {
                        field: name.clone(),
                        part: None,
                        expected: *value,
                        found: report.value,
                    });
                }
            }
            Supplied::Parts(given) => {
                if field.parts.is_empty() {
                    return Err(refusal![
                        path,
                        "the field `",
                        name,
                        "` is not split: state a number"
                    ]);
                }
                for (j, (part_name, value)) in given.iter().enumerate() {
                    let at = path.key(part_name);
                    let stated = field.parts.iter().enumerate();
                    let Some((position, part)) =
                        stated.into_iter().find(|(_, p)| &p.name == part_name)
                    else {
                        return Err(refusal![
                            at,
                            "the field `",
                            name,
                            "` has no part called `",
                            part_name,
                            "`"
                        ]);
                    };
                    if given
                        .iter()
                        .take(j)
                        .any(|(earlier, _)| earlier == part_name)
                    {
                        return Err(refusal![at, "the part `", part_name, "` is stated twice"]);
                    }
                    check_fits(&at, *value, field, Some(part))?;
                    let Some(&found) = report.parts.get(position) else {
                        return Err(read_elsewhere(&at));
                    };
                    checked += 1;
                    if *value != found {
                        differences.push(Difference {
                            field: name.clone(),
                            part: Some(part_name.clone()),
                            expected: *value,
                            found,
                        });
                    }
                }
            }
        }
    }
    Ok(Expectation {
        checked,
        differences,
    })
}

/// Refused: the opened frame has no value where the profile has the one
/// stated at `at`, so it was read under another profile.
#[inline(never)]
fn read_elsewhere(at: &Pointer<'_>) -> Refused {
    at.refuse("the opened frame was read under another profile: it has no such value")
}

/// A frame read where it lies: the facts [`open`] reports about it, and its fields read from the
/// frame's own bytes when they are asked for. What a receiver that judges every frame reads, so
/// it keeps no copy of any field; [`open`] is this with every field written out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenedView<'f> {
    frame: &'f [u8],
    /// The CRC field as received.
    pub crc_found: u64,
    /// The CRC recomputed over the received bytes.
    pub crc_computed: u64,
    /// Whether they agree.
    pub crc_ok: bool,
    /// The length field as received.
    pub length_found: u64,
    /// What the profile's length rule gives for this frame's body.
    pub length_expected: u64,
    /// Whether they agree. Information, not a verdict.
    pub length_matches_frame: bool,
    /// Where the body after the header starts.
    pub payload_offset: usize,
    /// The size of the body after the header: the frame less the header and
    /// the bytes before it.
    pub payload_bytes: usize,
}

impl OpenedView<'_> {
    /// The frame's whole size.
    pub fn frame_bytes(&self) -> usize {
        self.frame.len()
    }

    /// The integer the field at `index` holds on the wire; 0 for an index past the profile's
    /// fields, which no index the profile names is.
    pub fn raw(&self, profile: &Profile, index: usize) -> u64 {
        profile
            .fields()
            .get(index)
            .map_or(0, |field| read_be(window(self.frame, field)))
    }

    /// The logical value of the field at `index`: its integer with the `xor` undone; 0 as
    /// [`Self::raw`] reads it.
    pub fn value(&self, profile: &Profile, index: usize) -> u64 {
        profile
            .fields()
            .get(index)
            .map_or(0, |field| self.logical(field))
    }

    /// The value of part `part` of the split field at `index`; 0 for a field or a part the
    /// profile does not have.
    pub fn part(&self, profile: &Profile, index: usize, part: usize) -> u64 {
        let Some(field) = profile.fields().get(index) else {
            return 0;
        };
        field.parts.get(part).map_or(0, |part| {
            (self.logical(field) >> part.lsb) & part.max_value()
        })
    }

    /// The logical value of `field`, one of the profile's.
    fn logical(&self, field: &Field) -> u64 {
        read_be(window(self.frame, field)) ^ field.xor
    }

    /// The counter, as the judge reads it.
    pub fn counter(&self, profile: &Profile) -> u64 {
        self.value(profile, profile.counter().field)
    }
}

/// Read `frame` under `profile`, where it lies.
pub fn open_view<'f>(profile: &Profile, frame: &'f [u8]) -> Result<OpenedView<'f>, OpenError> {
    let lead = profile.header_offset();
    let need = profile.body_offset();
    // The one refusal of a frame: past it every field lies whole inside the frame.
    let Some(payload_bytes) = frame.len().checked_sub(need) else {
        let have = frame.len();
        return Err(if lead == 0 {
            OpenError::ShortFrame { have, need }
        } else {
            OpenError::ShortOfHeaderEnd {
                have,
                header_offset: lead,
                need,
            }
        });
    };
    let view = OpenedView {
        frame,
        crc_found: 0,
        crc_computed: 0,
        crc_ok: false,
        length_found: 0,
        length_expected: 0,
        length_matches_frame: false,
        payload_offset: need,
        payload_bytes,
    };
    let crc_found = view.raw(profile, profile.crc().field);
    let crc_computed = crc_over(profile, frame);
    let length_found = view.raw(profile, profile.length().field);
    let length_expected = profile.length_for(lead + payload_bytes);
    Ok(OpenedView {
        crc_found,
        crc_computed,
        crc_ok: crc_found == crc_computed,
        length_found,
        length_expected,
        length_matches_frame: length_found == length_expected,
        ..view
    })
}

/// Read `frame` under `profile`, every field written out: [`open_view`] with its fields.
pub fn open(profile: &Profile, frame: &[u8]) -> Result<OpenedFrame, OpenError> {
    let view = open_view(profile, frame)?;
    let fields: Vec<FieldReport> = profile
        .fields()
        .iter()
        .enumerate()
        .map(|(index, field)| FieldReport {
            index,
            raw: view.raw(profile, index),
            value: view.value(profile, index),
            parts: (0..field.parts.len())
                .map(|part| view.part(profile, index, part))
                .collect(),
        })
        .collect();
    Ok(OpenedFrame {
        fields,
        crc_found: view.crc_found,
        crc_computed: view.crc_computed,
        crc_ok: view.crc_ok,
        length_found: view.length_found,
        length_expected: view.length_expected,
        length_matches_frame: view.length_matches_frame,
        payload_offset: view.payload_offset,
        payload_bytes: view.payload_bytes,
    })
}

#[cfg(test)]
mod tests {
    use super::{read_be, write_be};
    use crate::e2e_crc::width_mask;

    /// Every byte distinct and the top bit set, so a byte out of place or a
    /// sign carried down shows.
    const VALUE: u64 = 0x8877_6655_4433_2211;

    #[test]
    fn write_be_lays_every_width_most_significant_byte_first() {
        for width in 1..=8usize {
            let mut out = [0xEEu8; 10];
            write_be(&mut out[1..1 + width], VALUE);
            for (i, &byte) in out[1..1 + width].iter().enumerate() {
                let wanted = (VALUE >> (8 * (width - 1 - i))) as u8;
                assert_eq!(byte, wanted, "width {width}, byte {i}");
            }
            assert_eq!(out[0], 0xEE, "width {width} wrote before the field");
            assert!(
                out[1 + width..].iter().all(|&b| b == 0xEE),
                "width {width} wrote past the field"
            );
            let low = VALUE & width_mask((width * 8) as u8);
            assert_eq!(read_be(&out[1..1 + width]), low, "width {width}");
        }
    }
}
