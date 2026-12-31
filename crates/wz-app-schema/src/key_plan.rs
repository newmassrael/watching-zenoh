// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The fields of a message that say which INSTANCE of it a sample is, read from a description and
//! resolved against the message's schema: their numbers, and the values each may take.
//!
//! A description is read once, when a keyer is made. What it says, how an instance is numbered and
//! what each sample is judged by are `wz-app-frame`'s `instance_key`, which reads a payload's
//! fields by the plan made here and re-exports what a caller names of it at the path it had there.

use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use wz_session_core::bounded::{heap_box, push_heap_row, CapacityFull};
use wz_session_core::json5::Json5Value;
use wz_session_core::put_pieces;
use wz_session_core::text_out::{show, PieceOut, Pieces, StrDebug};

use crate::json_doc::{describe, kept_text, read_json, DocError, Pointer, Refused};
use crate::proto_types::{
    message_called, EnumInfo, FieldKind, Fld, Label, Msg, ProtoDiagnostic, ScalarKind, Syntax,
};
use crate::proto_wire::MAX_DECODE_DEPTH;
use crate::refusal;

/// How long the reports of drops are apart when the description does not say.
pub const DEFAULT_REPORT_INTERVAL_MS: u64 = 1_000;

/// What the build allows one keyer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most key fields a message names: the build's `INSTANCE_KEY_FIELDS`.
    pub fields: usize,
    /// The most instances, the product of the lists' lengths: the build's
    /// `INSTANCES_PER_MESSAGE`.
    pub instances: usize,
}

/// One value a key field may take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyValue {
    /// The value of an integer field, or the number of an enumeration value.
    Integer(i128),
    /// The value of a string field, compared byte for byte.
    Text(String),
}

wz_session_core::nested_pieces!(KeyValue);

impl Pieces for KeyValue {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Integer(v) => v.put_to(out),
            Self::Text(s) => StrDebug(s).put_to(out),
        }
    }
}

impl fmt::Display for KeyValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// Why a keyer was not made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewError {
    /// The schema files are refused.
    Schema(ProtoDiagnostic),
    /// The description is refused, at the place its path names.
    Description(DocError),
    /// More key fields than the build allows.
    TooManyFields {
        /// The fields the description names.
        fields: usize,
        /// The most the build allows.
        limit: usize,
    },
    /// The lists make more instances than the build allows.
    TooManyInstances {
        /// The most the build allows.
        limit: usize,
    },
}

impl NewError {
    /// Whether it is the heap's refusal, which says nothing of the schema or the description.
    pub fn is_no_room(&self) -> bool {
        match self {
            Self::Schema(why) => why.is_no_room(),
            Self::Description(why) => why.is_no_room(),
            Self::TooManyFields { .. } | Self::TooManyInstances { .. } => false,
        }
    }
}

impl<T> From<CapacityFull<T>> for NewError {
    fn from(full: CapacityFull<T>) -> Self {
        Self::Description(full.into())
    }
}

/// A refusal on its way out of the description's reader: one word, as [`Refused`] is, and none
/// where the heap had no room for it.
struct Unmade(Option<Box<NewError>>);

impl From<NewError> for Unmade {
    fn from(why: NewError) -> Self {
        Self(heap_box(|| why).ok())
    }
}

impl From<Unmade> for NewError {
    fn from(unmade: Unmade) -> Self {
        match unmade.0 {
            Some(why) => *why,
            None => CapacityFull(()).into(),
        }
    }
}

impl From<Refused> for Unmade {
    fn from(refused: Refused) -> Self {
        NewError::Description(refused.into()).into()
    }
}

impl<T> From<CapacityFull<T>> for Unmade {
    fn from(_: CapacityFull<T>) -> Self {
        Self(None)
    }
}

wz_session_core::nested_pieces!(NewError);

impl Pieces for NewError {
    fn put_to(&self, out: &mut dyn PieceOut) {
        match self {
            Self::Schema(d) => put_pieces!(out, "schema: ", d),
            Self::Description(e) => put_pieces!(out, "description: ", e),
            Self::TooManyFields { fields, limit } => put_pieces!(
                out,
                fields,
                " key fields are named, and the build allows at most ",
                limit
            ),
            Self::TooManyInstances { limit } => put_pieces!(
                out,
                "the lists make more than the ",
                limit,
                " instances the build allows"
            ),
        }
    }
}

impl fmt::Display for NewError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        show(self, f)
    }
}

/// One key field, resolved against the schema.
#[derive(Debug, Clone)]
pub struct KeyField {
    /// The field numbers along the path, the holder's first.
    pub numbers: Vec<u64>,
    /// Whether an absent field is a fact rather than its default value.
    pub presence: bool,
    /// The position of the value the field reads as when it is not on the wire, when it is listed.
    pub default: Option<usize>,
    /// The list, in the order given: a value's position is its index here.
    pub values: Vec<KeyValue>,
}

/// The key fields of one message, as a description names them.
#[derive(Debug, Clone)]
pub struct KeyPlan {
    /// The message, by its index in the schema.
    pub message: usize,
    /// The key fields, in the order the description lists them.
    pub fields: Vec<KeyField>,
    /// How many instances their lists make.
    pub instances: usize,
    /// How long the reports of drops are apart.
    pub report_interval_ms: u64,
}

impl KeyPlan {
    /// Read `description` against the messages and the enums of a linked schema, within the
    /// build's `limits`.
    ///
    /// # Errors
    ///
    /// The description's refusal at its path, or a limit the description exceeds.
    pub fn read(
        messages: &[Msg],
        enums: &[EnumInfo],
        description: &str,
        limits: Limits,
    ) -> Result<Self, NewError> {
        read(messages, enums, description, limits).map_err(NewError::from)
    }
}

#[inline(never)]
fn read(
    messages: &[Msg],
    enums: &[EnumInfo],
    description: &str,
    limits: Limits,
) -> Result<KeyPlan, Unmade> {
    let doc = read_json(description)?;
    let root = Pointer::text("");
    let body = root.members(&doc, "message, fields, report_interval_ms")?;
    let name = body.string("message")?;
    let message =
        message_called(messages, enums, name).map_err(|why| refusal![body.key("message"), why])?;
    let mut plan = KeyPlan {
        message,
        fields: Vec::new(),
        instances: 1,
        report_interval_ms: DEFAULT_REPORT_INTERVAL_MS,
    };
    if let Some(value) = body.get("report_interval_ms") {
        let at = body.key("report_interval_ms");
        let interval = integer(value, &at)?;
        plan.report_interval_ms = u64::try_from(interval)
            .map_err(|_| refusal![at, interval, " is not a number of milliseconds"])?;
    }
    let at = body.key("fields");
    let listed = at.array(body.required("fields")?)?;
    if listed.is_empty() {
        return Err(at.refuse("a keyer names at least one key field").into());
    }
    if listed.len() > limits.fields {
        return Err(Unmade::from(NewError::TooManyFields {
            fields: listed.len(),
            limit: limits.fields,
        }));
    }
    for (i, entry) in listed.iter().enumerate() {
        let field = read_field(messages, message, entry, &at.index(i), limits)?;
        plan.instances = plan
            .instances
            .checked_mul(field.values.len())
            .filter(|&n| n <= limits.instances)
            .ok_or_else(|| too_many(limits))?;
        push_heap_row(&mut plan.fields, field)?;
    }
    Ok(plan)
}

/// The refusal of lists that make more instances than the build allows.
#[inline(never)]
fn too_many(limits: Limits) -> Unmade {
    Unmade::from(NewError::TooManyInstances {
        limit: limits.instances,
    })
}

/// An integer written as JSON number text: decimal or `0x` hex, with a sign.
fn integer_of(text: &str) -> Option<i128> {
    let (negative, body) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X"));
    let (digits, radix) = match hex {
        Some(hex) => (hex, 16),
        None => (body, 10),
    };
    // `from_str_radix` takes a sign, which stands before the prefix here and nowhere else.
    if digits.starts_with(['+', '-']) {
        return None;
    }
    let magnitude = i128::from(u64::from_str_radix(digits, radix).ok()?);
    Some(if negative { -magnitude } else { magnitude })
}

/// The integer `value` at `at` is.
#[inline(never)]
fn integer(value: &Json5Value, at: &Pointer<'_>) -> Result<i128, Refused> {
    match value {
        Json5Value::Number(text) => integer_of(text)
            .ok_or_else(|| refusal![at, "`", text, "` is not an integer of at most 64 bits"]),
        other => Err(refusal![at, "expected a number, found ", describe(other)]),
    }
}

/// The least and the greatest value an integer field holds.
type Bounds = (i128, i128);

/// The bounds of an integer scalar, or `None` for a scalar that is not one.
fn integer_bounds(kind: ScalarKind) -> Option<Bounds> {
    let (signed, bits) = match kind {
        ScalarKind::Int32 | ScalarKind::Sint32 | ScalarKind::Sfixed32 => (true, 32),
        ScalarKind::Int64 | ScalarKind::Sint64 | ScalarKind::Sfixed64 => (true, 64),
        ScalarKind::Uint32 | ScalarKind::Fixed32 => (false, 32),
        ScalarKind::Uint64 | ScalarKind::Fixed64 => (false, 64),
        _ => return None,
    };
    Some(match signed {
        true => (-(1 << (bits - 1)), (1 << (bits - 1)) - 1),
        false => (0, (1 << bits) - 1),
    })
}

/// One key field of the description, resolved against the message.
#[inline(never)]
fn read_field(
    messages: &[Msg],
    message: usize,
    entry: &Json5Value,
    path: &Pointer<'_>,
    limits: Limits,
) -> Result<KeyField, Unmade> {
    let body = path.members(entry, "path, values")?;
    let mut field = KeyField {
        numbers: Vec::new(),
        presence: false,
        default: None,
        values: Vec::new(),
    };
    let named = body.string("path")?;
    let bounds = resolve(messages, message, named, &body.key("path"), &mut field)?;
    let at = body.key("values");
    let listed = at.array(body.required("values")?)?;
    if listed.is_empty() {
        return Err(at.refuse("a key field lists at least one value").into());
    }
    for (i, item) in listed.iter().enumerate() {
        list(item, &at.index(i), bounds, limits, &mut field.values)?;
    }
    field.default = field.values.iter().position(|value| match value {
        KeyValue::Integer(value) => *value == 0,
        KeyValue::Text(text) => text.is_empty(),
    });
    Ok(field)
}

/// List the values the item `item` of a list stands for: a text where `bounds` is of no integer,
/// one integer, or the integers of a range.
#[inline(never)]
fn list(
    item: &Json5Value,
    at: &Pointer<'_>,
    bounds: Option<Bounds>,
    limits: Limits,
    values: &mut Vec<KeyValue>,
) -> Result<(), Unmade> {
    let Some(bounds) = bounds else {
        let Json5Value::String(text) = item else {
            let found = describe(item);
            return Err(refusal![at, "a string field's value is a string, found ", found].into());
        };
        return add(KeyValue::Text(kept_text(text)?), at, limits, values);
    };
    let (low, high) = match item {
        Json5Value::Number(_) => {
            let value = integer(item, at)?;
            in_bounds(value, bounds, at)?;
            (value, value)
        }
        Json5Value::Object(_) => {
            let body = at.members(item, "range")?;
            let range = body.key("range");
            let [low, high] = range.array(body.required("range")?)? else {
                let why = "a range is two integers, the lowest and the highest value";
                return Err(range.refuse(why).into());
            };
            let (low_at, high_at) = (range.index(0), range.index(1));
            let (low, high) = (integer(low, &low_at)?, integer(high, &high_at)?);
            in_bounds(low, bounds, &low_at)?;
            in_bounds(high, bounds, &high_at)?;
            if low > high {
                return Err(refusal![
                    range,
                    "the range starts at ",
                    low,
                    ", above where it ends, ",
                    high
                ]
                .into());
            }
            // Refused before it is written out, so a wide range costs nothing.
            if high - low >= limits.instances as i128 {
                return Err(too_many(limits));
            }
            (low, high)
        }
        other => {
            return Err(refusal![
                at,
                "an integer field's value is a number or {\"range\": [low, high]}, found ",
                describe(other)
            ]
            .into())
        }
    };
    for value in low..=high {
        add(KeyValue::Integer(value), at, limits, values)?;
    }
    Ok(())
}

/// Put `value` behind `values`, none of which it is.
#[inline(never)]
fn add(
    value: KeyValue,
    at: &Pointer<'_>,
    limits: Limits,
    values: &mut Vec<KeyValue>,
) -> Result<(), Unmade> {
    if values.contains(&value) {
        return Err(refusal![at, "the value ", value, " is listed twice"].into());
    }
    if values.len() == limits.instances {
        return Err(too_many(limits));
    }
    push_heap_row(values, value)?;
    Ok(())
}

#[inline(never)]
fn in_bounds(value: i128, (min, max): Bounds, at: &Pointer<'_>) -> Result<(), Refused> {
    match (min..=max).contains(&value) {
        true => Ok(()),
        false => Err(refusal![
            at,
            value,
            " does not fit the field, whose values are ",
            min,
            " to ",
            max
        ]),
    }
}

/// Let `field` be the one `path` names in `message`: its numbers, and whether it has presence.
/// What it holds is answered: the bounds of an integer, or `None` for a string.
#[inline(never)]
fn resolve(
    messages: &[Msg],
    message: usize,
    path: &str,
    at: &Pointer<'_>,
    field: &mut KeyField,
) -> Result<Option<Bounds>, Refused> {
    if path.split('.').any(str::is_empty) {
        let why = "` is not a field path: names joined by single dots";
        return Err(at.refuse_named("`", path, why));
    }
    if path.split('.').count() > MAX_DECODE_DEPTH {
        return Err(refusal![
            at,
            "`",
            path,
            "` goes more than ",
            MAX_DECODE_DEPTH,
            " messages deep, past what a payload is read to"
        ]);
    }
    let mut holder = messages.get(message);
    let mut names = path.split('.').peekable();
    while let (Some(name), Some(of)) = (names.next(), holder) {
        let Some(found) = of.fields.iter().find(|f| f.name == name) else {
            return Err(refusal![
                at,
                "the message `",
                of.full_name,
                "` has no field `",
                name,
                "`"
            ]);
        };
        if found.label == Label::Repeated {
            let why = "` is repeated: a key field holds one value";
            return Err(at.refuse_named("`", name, why));
        }
        push_heap_row(&mut field.numbers, found.number)?;
        if names.peek().is_none() {
            field.presence = found.label != Label::Implicit
                || found.oneof.is_some()
                || of.syntax == Syntax::Proto2;
            return held(found, at);
        }
        holder = match found.kind {
            FieldKind::Message(inner) => messages.get(inner),
            _ => None,
        };
        if holder.is_none() {
            let why = "` is not a message field, so no field is inside it";
            return Err(at.refuse_named("`", name, why));
        }
    }
    // `split` yields at least one name, and the loop returns at the last.
    Err(at.refuse_named("`", path, "` names no field"))
}

/// The bounds of the integer `field` holds, or `None` for a string; any other field is no key.
fn held(field: &Fld, at: &Pointer<'_>) -> Result<Option<Bounds>, Refused> {
    let scalar = match field.kind {
        FieldKind::Enum(_) => ScalarKind::Int32,
        FieldKind::Scalar(ScalarKind::String) => return Ok(None),
        FieldKind::Scalar(scalar) => scalar,
        _ => {
            let why = "` is a message, a map or a group: a key field is an integer, an \
                       enumeration or a string";
            return Err(at.refuse_named("`", &field.name, why));
        }
    };
    let bounds = integer_bounds(scalar).ok_or_else(|| {
        refusal![
            at,
            "`",
            field.name,
            "` is a ",
            scalar.keyword(),
            ": a key field is an integer, an enumeration or a string"
        ]
    })?;
    Ok(Some(bounds))
}

#[cfg(test)]
mod tests {
    use super::{integer_bounds, integer_of, CapacityFull, Limits, NewError, ScalarKind, Unmade};

    #[test]
    fn the_heaps_refusal_is_told_apart_from_the_descriptions() {
        let lost: Unmade = CapacityFull(()).into();
        assert!(NewError::from(lost).is_no_room());
        assert!(NewError::from(CapacityFull(7u8)).is_no_room());
        let limits = Limits {
            fields: 1,
            instances: 1,
        };
        let read = super::KeyPlan::read(&[], &[], "{message: \"M\"}", limits);
        assert!(read.is_err_and(|refused| !refused.is_no_room()));
    }

    /// A number is decimal or hex, its sign before either; what is neither, or past 64 bits, is
    /// none. Turned red by a sign `integer_of` takes behind the prefix, or by the bound moved.
    #[test]
    fn a_number_is_a_sign_and_digits_of_at_most_64_bits() {
        for (text, value) in [
            ("7", Some(7)),
            ("-7", Some(-7)),
            ("+0x1F", Some(31)),
            ("-0XfF", Some(-255)),
            ("18446744073709551615", Some(i128::from(u64::MAX))),
            ("18446744073709551616", None),
            ("", None),
            ("-", None),
            ("0x", None),
            ("--7", None),
            ("0x-7", None),
            ("+-7", None),
            ("1.5", None),
            ("1e3", None),
        ] {
            assert_eq!(integer_of(text), value, "{text}");
        }
    }

    /// Every integer scalar holds what its Rust type does, and no other scalar has bounds. Turned
    /// red by a width or a sign of `integer_bounds`.
    #[test]
    fn an_integer_scalar_is_bounded_by_its_width_and_sign() {
        let signed = |min: i64, max: i64| Some((i128::from(min), i128::from(max)));
        let unsigned = |max: u64| Some((0, i128::from(max)));
        let int32 = signed(i64::from(i32::MIN), i64::from(i32::MAX));
        assert_eq!(integer_bounds(ScalarKind::Int32), int32);
        assert_eq!(integer_bounds(ScalarKind::Sfixed32), int32);
        assert_eq!(
            integer_bounds(ScalarKind::Sint64),
            signed(i64::MIN, i64::MAX)
        );
        assert_eq!(
            integer_bounds(ScalarKind::Fixed32),
            unsigned(u64::from(u32::MAX))
        );
        assert_eq!(integer_bounds(ScalarKind::Uint64), unsigned(u64::MAX));
        assert_eq!(integer_bounds(ScalarKind::Bool), None);
        assert_eq!(integer_bounds(ScalarKind::Double), None);
    }
}
