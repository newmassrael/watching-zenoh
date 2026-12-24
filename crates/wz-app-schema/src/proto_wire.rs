// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The protobuf wire format, one value at a time: what a tag, a varint, a fixed width and a
//! length-delimited run are, and the one way each is refused.
//!
//! Two readers walk it. The typed reader of a payload (`wz_app_frame::proto_decode`) runs per
//! sample and is built for speed; the reader of a compiled descriptor (`proto_descriptor`) runs
//! once and is built for size. The steps are `#[inline]`, so each reader compiles them at its own
//! level, and what a refusal says is written here once, out of both readers' way.

use alloc::string::String;
use core::fmt;

use wz_session_core::text_out::{show, PieceOut, Pieces};
use wz_session_core::{put_pieces, sentence};

use crate::proto_types::MAX_FIELD_NUMBER;

/// How many messages deep a reader walks: a message inside a message is one
/// level. The writer's values may nest about thirty messages
/// (the writer's `MAX_VALUES_DEPTH` counts an array or a map as a
/// level too), so every message it can build reads back.
pub const MAX_DECODE_DEPTH: usize = 64;

/// The wire type of a varint.
pub const WIRE_VARINT: u64 = 0;
/// The wire type of eight bytes.
pub const WIRE_I64: u64 = 1;
/// The wire type of a run of bytes behind its length.
pub const WIRE_LEN: u64 = 2;
/// The wire type of four bytes.
pub const WIRE_I32: u64 = 5;

/// Why bytes are not a message of the schema, and where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WireError {
    /// The byte the reader stopped at, counted from the start of the bytes it
    /// was handed.
    pub offset: usize,
    /// The full name of the schema field being read (`pkg.Pose.label`), when
    /// the problem is inside one the schema knows.
    pub field: Option<String>,
    /// What is wrong, in a sentence.
    pub reason: String,
}

wz_session_core::nested_pieces!(WireError);

impl Pieces for WireError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        out.put("byte ");
        self.offset.put_to(out);
        if let Some(field) = &self.field {
            put_pieces!(out, " (", field, ")");
        }
        put_pieces!(out, ": ", self.reason);
    }
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

impl WireError {
    /// This refusal, blamed on the field `name` says unless a field inside that one is already.
    #[must_use]
    pub fn inside(mut self, name: impl FnOnce() -> String) -> Self {
        self.field.get_or_insert_with(name);
        self
    }
}

/// What is wrong with the bytes at the place a reader stopped.
#[derive(Clone, Copy)]
enum Fault<'w> {
    /// The bytes end inside this.
    Ends(&'w str),
    /// This does not fit 64 bits.
    Wide(&'w str),
    /// This goes on past ten bytes.
    Long(&'w str),
    /// A value of this width has this many bytes left.
    Short(usize, usize),
    /// A length of this many bytes has this many left.
    Past(u64, usize),
    /// A value of this wire type cannot be read.
    Wire(u64),
    /// Field number 0.
    Zero,
    /// This field number is above the largest.
    Above(u64),
    /// A string is not UTF-8.
    Text,
    /// One message too many is inside another.
    Deep,
}

/// The refusal of the bytes at `offset`, before the field it is in is known.
#[cold]
#[inline(never)]
fn refuse(offset: usize, fault: Fault<'_>) -> WireError {
    WireError {
        offset,
        field: None,
        reason: match fault {
            Fault::Ends(what) => sentence!["the bytes end inside ", what],
            Fault::Wide(what) => sentence![what, " does not fit 64 bits"],
            Fault::Long(what) => sentence![what, " is longer than ten bytes"],
            Fault::Short(width, left) => sentence![
                "the bytes end inside a ",
                width,
                "-byte value (",
                left,
                " left)"
            ],
            Fault::Past(len, left) => sentence![
                "a length of ",
                len,
                " byte(s) runs past the end of the message (",
                left,
                " left)"
            ],
            Fault::Wire(wire @ (3 | 4)) => sentence![
                "wire type ",
                wire,
                " is a group marker: groups are written with the deprecated group markers, \
                 which this reader does not walk"
            ],
            Fault::Wire(wire) => sentence!["wire type ", wire, " is not a wire type"],
            Fault::Zero => {
                String::from("field number 0 is no field: a tag must name a field from 1")
            }
            Fault::Above(number) => {
                sentence!["field number ", number, " is above the largest, 2^29 - 1"]
            }
            Fault::Text => String::from("a `string` field holds bytes that are not UTF-8"),
            Fault::Deep => sentence!["messages nest deeper than ", MAX_DECODE_DEPTH, " levels"],
        },
    }
}

/// One value as the wire carries it, before its type reads it.
#[derive(Clone, Copy)]
pub enum Raw<'b> {
    /// Wire type 0.
    Varint(u64),
    /// Wire type 1, read little-endian.
    Fixed64(u64),
    /// The covered bytes, and where they start in the message being read.
    Len(usize, &'b [u8]),
    /// Wire type 5, read little-endian.
    Fixed32(u32),
}

impl Raw<'_> {
    /// The wire type this value was read by.
    #[inline]
    pub const fn wire_type(self) -> u64 {
        match self {
            Self::Varint(_) => WIRE_VARINT,
            Self::Fixed64(_) => WIRE_I64,
            Self::Len(..) => WIRE_LEN,
            Self::Fixed32(_) => WIRE_I32,
        }
    }
}

/// One base-128 varint at `*at`, advancing it; `base` is where `bytes` start in what the reader
/// was handed, and `what` names the varint in a refusal.
///
/// # Errors
///
/// The bytes end inside it, or it does not fit 64 bits.
#[inline]
pub fn varint(bytes: &[u8], at: &mut usize, base: usize, what: &str) -> Result<u64, WireError> {
    let start = *at;
    let mut value = 0u64;
    for i in 0..10 {
        let Some(&byte) = bytes.get(*at) else {
            return Err(refuse(base + start, Fault::Ends(what)));
        };
        *at += 1;
        // The tenth byte may carry only the one bit left of a u64.
        if i == 9 && byte > 1 {
            return Err(refuse(base + start, Fault::Wide(what)));
        }
        value |= u64::from(byte & 0x7f) << (7 * i);
        if byte & 0x80 == 0 {
            return Ok(value);
        }
    }
    Err(refuse(base + start, Fault::Long(what)))
}

/// `width` bytes at `*at`, little-endian, advancing it.
///
/// # Errors
///
/// Fewer than `width` bytes are left.
#[inline]
pub fn fixed(bytes: &[u8], at: &mut usize, width: usize, base: usize) -> Result<u64, WireError> {
    let start = *at;
    let Some(raw) = start
        .checked_add(width)
        .and_then(|end| bytes.get(start..end))
    else {
        return Err(refuse(
            base + start,
            Fault::Short(width, bytes.len() - start),
        ));
    };
    *at = start + width;
    Ok(raw
        .iter()
        .rev()
        .fold(0u64, |acc, &b| (acc << 8) | u64::from(b)))
}

/// The tag at `*at`, advancing it: the number of the field it names and its wire type.
///
/// # Errors
///
/// It is no varint, or names a number no field has.
#[inline]
pub fn tag(bytes: &[u8], at: &mut usize, base: usize) -> Result<(u64, u64), WireError> {
    let start = *at;
    let tag = varint(bytes, at, base, "a tag")?;
    let number = tag >> 3;
    if number == 0 {
        return Err(refuse(base + start, Fault::Zero));
    }
    if number > MAX_FIELD_NUMBER {
        return Err(refuse(base + start, Fault::Above(number)));
    }
    Ok((number, tag & 0x07))
}

/// The length before a length-delimited value, at `*at`, advancing it to the value's first byte.
/// The message goes on for `beyond` bytes past `bytes`, for a reader that holds its first ones.
///
/// # Errors
///
/// It is no varint, or the message ends before the value does.
#[inline]
pub fn length(
    bytes: &[u8],
    at: &mut usize,
    base: usize,
    beyond: usize,
) -> Result<usize, WireError> {
    let length_at = *at;
    let len = varint(bytes, at, base, "a length")?;
    let left = bytes.len().saturating_sub(*at).saturating_add(beyond);
    match usize::try_from(len) {
        Ok(len) if len <= left => Ok(len),
        _ => Err(refuse(base + length_at, Fault::Past(len, left))),
    }
}

/// The value after a tag of wire type `wire`, at `*at`, advancing it.
///
/// # Errors
///
/// The bytes end inside it, or `wire` is a group's marker or no wire type.
#[inline]
pub fn value<'b>(
    bytes: &'b [u8],
    at: &mut usize,
    wire: u64,
    base: usize,
) -> Result<Raw<'b>, WireError> {
    match wire {
        WIRE_VARINT => varint(bytes, at, base, "a varint").map(Raw::Varint),
        WIRE_I64 => fixed(bytes, at, 8, base).map(Raw::Fixed64),
        WIRE_I32 => fixed(bytes, at, 4, base).map(|v| Raw::Fixed32(v as u32)),
        WIRE_LEN => {
            let len = length(bytes, at, base, 0)?;
            let start = *at;
            *at = start + len;
            Ok(Raw::Len(start, bytes.get(start..*at).unwrap_or_default()))
        }
        _ => Err(refuse(base + *at, Fault::Wire(wire))),
    }
}

/// The text of a `string` field, whose bytes `run` start at `from`.
///
/// # Errors
///
/// The bytes are not UTF-8, refused at the first that is not.
#[inline]
pub fn text(run: &[u8], from: usize) -> Result<&str, WireError> {
    core::str::from_utf8(run).map_err(|e| refuse(from + e.valid_up_to(), Fault::Text))
}

/// [`text`]'s first `limit` bytes, cut at a character
/// ([`wz_session_core::utf8_prefix::utf8_prefix`]).
///
/// # Errors
///
/// The bytes read are not UTF-8, refused at the first that is not. The bytes
/// past the limit are not read.
#[inline]
pub fn text_within(run: &[u8], from: usize, limit: usize) -> Result<&str, WireError> {
    wz_session_core::utf8_prefix::utf8_prefix(run, limit)
        .map_err(|at| refuse(from + at, Fault::Text))
}

/// How deep a message is that starts at `from` inside one `depth` deep.
///
/// # Errors
///
/// It is deeper than a reader walks ([`MAX_DECODE_DEPTH`]).
#[inline]
pub fn deeper(depth: usize, from: usize) -> Result<usize, WireError> {
    if depth + 1 >= MAX_DECODE_DEPTH {
        return Err(refuse(from, Fault::Deep));
    }
    Ok(depth + 1)
}
