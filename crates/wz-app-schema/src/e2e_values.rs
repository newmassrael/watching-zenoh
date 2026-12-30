// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The VALUES a protected frame is built from, and what a receiver expects of one: a number for a
//! plain field, one number per part for a split one, and the node's address the derived ones are
//! computed from.
//!
//! They are read and judged against a profile when a sender or a receiver is made, not for each
//! frame: each value is resolved to what its field carries ([`Values::resolve`]), or to the bits a
//! receiver judges ([`Values::expected`]), by one body. `wz-app-frame`'s `e2e_frame` writes and
//! opens the frames, and re-exports what a caller states values with at the path it had there.

use alloc::string::String;
use alloc::vec::Vec;

use wz_session_core::bounded::{heap_rows, push_heap_row};
use wz_session_core::json5::Json5Value;
use wz_session_core::put_pieces;
use wz_session_core::text_out::{PieceOut, Pieces};

use crate::e2e_profile::{ExpectedField, Field, Part, Profile};
use crate::json_doc::{kept_text, read_json, DocError, Pointer, Refused};
use crate::refusal;

/// What the caller supplies for one field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Supplied {
    /// The value of a plain field.
    Whole(u64),
    /// The value of each part of a split field, by part name.
    Parts(Vec<(String, u64)>),
}

/// The values of the fields a frame is built from.
///
/// Everything the mechanism does not compute: the CRC and the length are left
/// out, and giving one is refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Values {
    entries: Vec<(String, Supplied)>,
    /// The node's address, for the fields and parts the profile derives from
    /// it (`derive`); `None` when the caller stated none.
    address: Option<u64>,
}

/// The member of a values text that states the node's address. A field name
/// cannot begin with `@`, so it never names a field.
pub const ADDRESS: &str = "@address";

impl Values {
    /// No values yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// State the node's address, which the profile's derived fields and parts
    /// are computed from.
    pub fn address(mut self, address: u64) -> Self {
        self.address = Some(address);
        self
    }

    /// The node's address, when it was stated.
    pub fn stated_address(&self) -> Option<u64> {
        self.address
    }

    /// Supply a plain field.
    pub fn whole(mut self, field: &str, value: u64) -> Self {
        self.entries.push((field.into(), Supplied::Whole(value)));
        self
    }

    /// [`Self::whole`], or the heap's refusal where it has no room for the field.
    pub fn try_whole(mut self, field: &str, value: u64) -> Result<Self, Refused> {
        let entry = (kept_text(field)?, Supplied::Whole(value));
        push_heap_row(&mut self.entries, entry)?;
        Ok(self)
    }

    /// Supply the parts of a split field.
    pub fn parts(mut self, field: &str, parts: &[(&str, u64)]) -> Self {
        let parts = parts.iter().map(|&(n, v)| (n.into(), v)).collect();
        self.entries.push((field.into(), Supplied::Parts(parts)));
        self
    }

    /// Read the values from JSON: an object whose keys are field names, each
    /// either an unsigned integer or, for a split field, an object of
    /// integers keyed by part name.
    ///
    /// ```text
    /// {"counter": 258,
    ///  "ident": {"domain": 3, "version": 7, "msg": 4660},
    ///  "cell": {"kind": 1, "result": 0, "sender": "0x0ABCDEF"}}
    /// ```
    ///
    /// Whether the names exist, and whether each value fits, is judged against
    /// a profile when a frame is built from them.
    pub fn parse(text: &str) -> Result<Self, DocError> {
        Self::from_tree(&read_json(text)?, &[])
    }

    /// The values of a tree already read, leaving out the members named in
    /// `reserved`: those belong to the caller (the wrap door's `@body`), which
    /// reads them itself. A reserved key still counts in the check that no key
    /// appears twice, so a repeat of one is refused here and not resolved
    /// silently.
    pub fn from_tree(root: &Json5Value, reserved: &[&str]) -> Result<Self, DocError> {
        Self::read(root, reserved).map_err(DocError::from)
    }

    #[inline(never)]
    fn read(root: &Json5Value, reserved: &[&str]) -> Result<Self, Refused> {
        let doc = Pointer::text("");
        let entries = doc.object(root)?;
        doc.check_distinct(entries)?;
        let mut out = heap_rows(entries.len())?;
        let mut address = None;
        for (name, value) in entries
            .iter()
            .filter(|(n, _)| !reserved.contains(&n.as_str()))
        {
            let here = doc.key(name);
            if name == ADDRESS {
                address = Some(here.read_uint(value)?);
                continue;
            }
            let supplied = match value {
                Json5Value::Object(parts) => {
                    here.check_distinct(parts)?;
                    let mut list = heap_rows(parts.len())?;
                    for (part, v) in parts {
                        list.push((kept_text(part)?, here.key(part).read_uint(v)?));
                    }
                    Supplied::Parts(list)
                }
                other => Supplied::Whole(here.read_uint(other)?),
            };
            out.push((kept_text(name)?, supplied));
        }
        Ok(Self {
            entries: out,
            address,
        })
    }

    fn get(&self, field: &str) -> Option<&Supplied> {
        self.entries
            .iter()
            .find(|(n, _)| n == field)
            .map(|(_, s)| s)
    }

    /// Whether the caller supplied `field`, whole or by its parts.
    pub fn states(&self, field: &str) -> bool {
        self.get(field).is_some()
    }

    /// What was supplied, in the order it was stated.
    pub fn entries(&self) -> &[(String, Supplied)] {
        &self.entries
    }

    /// Refuse a name that is no field of `profile`, that of a field the mechanism computes, and
    /// one supplied twice.
    #[inline(never)]
    pub fn check_names(&self, profile: &Profile) -> Result<(), Refused> {
        let doc = Pointer::text("");
        for (i, (name, _)) in self.entries.iter().enumerate() {
            let at = doc.key(name);
            let Some(index) = profile.field_index(name) else {
                return Err(at.refuse_named("no field is called `", name, "`"));
            };
            if let Some(role) = computed(profile, index) {
                return Err(refusal![
                    at,
                    "the ",
                    role,
                    " field `",
                    name,
                    "` is computed: leave it out"
                ]);
            }
            let twice = |(earlier, _): &(String, Supplied)| earlier == name;
            if self.entries.iter().take(i).any(twice) {
                return Err(at.refuse_named("the field `", name, "` is supplied twice"));
            }
        }
        Ok(())
    }

    /// Each field's logical value and the values of its parts, in the profile's order, for a
    /// frame whose length is `length`; the CRC's value is 0.
    #[inline(never)]
    pub fn resolve(&self, profile: &Profile, length: u64) -> Result<Vec<(u64, Vec<u64>)>, Refused> {
        let mut resolved = heap_rows(profile.fields().len())?;
        for (index, field) in profile.fields().iter().enumerate() {
            let mut parts = Vec::new();
            let value = match computed(profile, index) {
                Some("length") => length,
                Some(_) => 0,
                None => self.value_of(field, None, &mut parts)?,
            };
            resolved.push((value, parts));
        }
        Ok(resolved)
    }

    /// What a receiver expects of the field or the parts `judged` names in a frame built from
    /// these values: the bits judged, and the value they must hold. Only what is judged need be
    /// stated; a derived value is computed from the address.
    ///
    /// Refused as a build refuses the field: a value missing, of the wrong shape, or that does
    /// not fit; a value for a derived field or part; a derived one with no address. The CRC and
    /// the length have no value to expect.
    #[inline(never)]
    pub fn expected(
        &self,
        profile: &Profile,
        judged: &ExpectedField,
    ) -> Result<(u64, u64), Refused> {
        let doc = Pointer::text("");
        let Some(field) = profile.fields().get(judged.field) else {
            return Err(no_field(judged.field));
        };
        let at = doc.key(&field.name);
        if judged.parts.is_empty() {
            if computed(profile, judged.field).is_some() {
                let why = "` is computed: it has no value to expect";
                return Err(at.refuse_named("the field `", &field.name, why));
            }
            let mask = field.owned_bits();
            let value = self.value_of(field, None, &mut Vec::new())?;
            return Ok((mask, value & mask));
        }
        let (mut mask, mut value) = (0, 0);
        for &part in &judged.parts {
            let Some(spec) = field.parts.get(part) else {
                return Err(refusal![
                    at,
                    "the field `",
                    field.name,
                    "` has no part ",
                    part
                ]);
            };
            mask |= spec.max_value() << spec.lsb;
            value |= self.value_of(field, Some(part), &mut Vec::new())?;
        }
        Ok((mask, value))
    }

    /// The logical value of `field`, the values of its parts put in `parts`; or what the part
    /// `only` alone gives it, the others then left out or not.
    #[inline(never)]
    fn value_of(
        &self,
        field: &Field,
        only: Option<usize>,
        parts: &mut Vec<u64>,
    ) -> Result<u64, Refused> {
        let doc = Pointer::text("");
        let at = doc.key(&field.name);
        let supplied = self.get(&field.name);
        if let Some(derive) = &field.derive {
            return match supplied {
                Some(_) => Err(derived(&at, field, None)),
                None => Ok(derive.apply(self.address_for(field, None)?)),
            };
        }
        let split = !field.parts.is_empty();
        let all_derived = || split && field.parts.iter().all(|part| part.derive.is_some());
        let given: &[(String, u64)] = match supplied {
            Some(Supplied::Parts(given)) if split => given,
            Some(Supplied::Parts(_)) => {
                let why = "` is not split: supply a number";
                return Err(at.refuse_named("the field `", &field.name, why));
            }
            Some(Supplied::Whole(value)) if !split => {
                check_fits(&at, *value, field, None)?;
                return Ok(*value);
            }
            Some(Supplied::Whole(_)) => {
                let why = "` is split into parts: supply an object";
                return Err(match only {
                    Some(_) => at.refuse_named("the field `", &field.name, why),
                    None => refusal![
                        at,
                        "the field `",
                        field.name,
                        why,
                        " with ",
                        PartNames(field)
                    ],
                });
            }
            None if only.is_some() || all_derived() => &[],
            None => {
                return Err(refusal![doc, "no value for the ", Called(field, None)]);
            }
        };
        for (i, (name, _)) in given.iter().enumerate() {
            let at = at.key(name);
            let Some(part) = field.parts.iter().find(|part| part.name == *name) else {
                return Err(refusal![
                    at,
                    "the field `",
                    field.name,
                    "` has no part called `",
                    name,
                    "`"
                ]);
            };
            if given.iter().take(i).any(|(earlier, _)| earlier == name) {
                return Err(at.refuse_named("the part `", name, "` is supplied twice"));
            }
            if part.derive.is_some() {
                return Err(derived(&at, field, Some(part)));
            }
        }
        let mut value = 0;
        for (i, part) in field.parts.iter().enumerate() {
            if only.is_some_and(|only| only != i) {
                continue;
            }
            let part_value = if let Some(derive) = &part.derive {
                derive.apply(self.address_for(field, Some(part))?)
            } else if let Some((_, given)) = given.iter().find(|(name, _)| *name == part.name) {
                check_fits(&at.key(&part.name), *given, field, Some(part))?;
                *given
            } else {
                return Err(refusal![at, "no value for the ", Called(field, Some(part))]);
            };
            value |= part_value << part.lsb;
            push_heap_row(parts, part_value)?;
        }
        Ok(value)
    }

    /// The node's address, which `field` or its `part` is derived from.
    fn address_for(&self, field: &Field, part: Option<&Part>) -> Result<u64, Refused> {
        self.address.ok_or_else(|| {
            refusal![
                Pointer::text(""),
                "no `@address` is stated, and the ",
                Called(field, part),
                " is derived from it"
            ]
        })
    }
}

/// Which field the mechanism computes `index` of `profile` is, as a refusal names it.
fn computed(profile: &Profile, index: usize) -> Option<&'static str> {
    if index == profile.crc().field {
        Some("crc")
    } else if index == profile.length().field {
        Some("length")
    } else {
        None
    }
}

/// A field, or its part, as a refusal names it.
struct Called<'f>(&'f Field, Option<&'f Part>);

wz_session_core::nested_pieces!(Called<'_>);

impl Pieces for Called<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        if let Some(part) = self.1 {
            put_pieces!(out, "part `", part.name, "` of `", self.0.name, "`");
        } else {
            put_pieces!(out, "field `", self.0.name, "`");
        }
    }
}

/// The names of the parts of a field, as a refusal lists them.
pub struct PartNames<'f>(pub &'f Field);

wz_session_core::nested_pieces!(PartNames<'_>);

impl Pieces for PartNames<'_> {
    fn put_to(&self, out: &mut dyn PieceOut) {
        let mut between = "";
        for part in &self.0.parts {
            put_pieces!(out, between, part.name);
            between = ", ";
        }
    }
}

/// Refused: a value stated at `at` for `field`, or its `part`, which the profile derives.
#[inline(never)]
fn derived(at: &Pointer<'_>, field: &Field, part: Option<&Part>) -> Refused {
    refusal![
        at,
        "the ",
        Called(field, part),
        " is derived from `@address`: leave it out"
    ]
}

/// Refused: an index past the profile's fields, which no index the profile names is.
#[inline(never)]
pub fn no_field(index: usize) -> Refused {
    refusal![Pointer::text(""), "the profile has no field ", index]
}

/// Refuse a `value` that cannot be stated at `at` for the plain `field`, or for the `part` of it:
/// it does not fit its bytes or its bits, or it is above its `max`.
#[inline(never)]
pub fn check_fits(
    at: &Pointer<'_>,
    value: u64,
    field: &Field,
    part: Option<&Part>,
) -> Result<(), Refused> {
    let (holds, largest, width, unit) = match part {
        Some(part) => (
            part.max_value(),
            part.largest(),
            usize::from(part.width),
            "-bit ",
        ),
        None => (field.max_value(), field.largest(), field.bytes, "-byte "),
    };
    if value <= largest.min(holds) {
        return Ok(());
    }
    let called = Called(field, part);
    Err(if value > holds {
        refusal![at, value, " does not fit the ", width, unit, called]
    } else {
        refusal![at, value, " is above the max ", largest, " of the ", called]
    })
}

#[cfg(test)]
mod tests {
    use alloc::format;
    use alloc::vec;

    use super::{check_fits, ExpectedField, Pointer, Profile, Values};

    /// `ident` is split into `sys` (12 bits) and the derived `tail` (8 bits), 4 bits of it left
    /// to neither; `kind` is 2 bytes of which a node states at most 999.
    const PROFILE: &str = r#"{
        "name": "syn-values",
        "fields": [
            {"name": "kind", "bytes": 2, "max": 999},
            {"name": "ident", "bytes": 3, "split": [
                {"name": "sys", "lsb": 12, "width": 12},
                {"name": "tail", "lsb": 0, "width": 8,
                 "derive": {"from": "address", "mask": "0xFF"}}]},
            {"name": "length", "bytes": 2},
            {"name": "counter", "bytes": 2},
            {"name": "crc", "bytes": 4}
        ],
        "crc": {"field": "crc", "width": 32, "poly": "0x04C11DB7", "init": "0xFFFFFFFF",
                "refin": true, "refout": true, "xorout": "0xFFFFFFFF",
                "cover": ["kind", "ident", "length", "counter", "@payload"]},
        "length": {"field": "length", "counts": "frame"},
        "counter": {"field": "counter", "max_gap": 2, "timeout_ms": 100}
    }"#;

    fn profile() -> Profile {
        Profile::parse(PROFILE).expect("the test profile is a profile")
    }

    /// A field is expected in the bits its parts own, a part in its own bits whatever the others
    /// of its field are, and several parts in the bits of each. Turned red by a part read for
    /// another, by a value put at bit 0, or by a part that asks for the rest of its field.
    #[test]
    fn what_is_expected_is_the_bits_judged_and_their_value() {
        let profile = profile();
        let judged = |parts: &[usize]| ExpectedField {
            field: 1,
            parts: parts.to_vec(),
        };
        let whole = Values::new()
            .parts("ident", &[("sys", 0xABC)])
            .address(0x1234);
        let sys = (0xFF_F000, 0xAB_C000);
        let tail = (0xFF, 0x34);
        let both = (sys.0 | tail.0, sys.1 | tail.1);
        assert_eq!(whole.expected(&profile, &judged(&[])), Ok(both));
        assert_eq!(whole.expected(&profile, &judged(&[0])), Ok(sys));
        assert_eq!(whole.expected(&profile, &judged(&[1, 0])), Ok(both));

        let address = Values::new().address(0x1234);
        assert_eq!(address.expected(&profile, &judged(&[1])), Ok(tail));
        let refused = address
            .expected(&profile, &judged(&[]))
            .expect_err("refused");
        assert_eq!(format!("{refused}"), "no value for the field `ident`");
        let refused = address
            .expected(&profile, &judged(&[1, 0]))
            .expect_err("refused");
        assert_eq!(
            format!("{refused}"),
            "/ident: no value for the part `sys` of `ident`"
        );
    }

    /// The values of a frame are each field's in the profile's order, the length the caller's and
    /// the CRC's 0. Turned red by a part left out of its field's list.
    #[test]
    fn a_frame_resolves_to_each_fields_value_and_parts() {
        let values = Values::new()
            .parts("ident", &[("sys", 0xABC)])
            .whole("kind", 7)
            .whole("counter", 9)
            .address(0x1234);
        assert_eq!(values.check_names(&profile()), Ok(()));
        assert_eq!(
            values.resolve(&profile(), 40),
            Ok(vec![
                (7, vec![]),
                (0xAB_C034, vec![0xABC, 0x34]),
                (40, vec![]),
                (9, vec![]),
                (0, vec![]),
            ])
        );
    }

    /// The largest value stated is the field's `max`, and one its bytes do not hold is refused
    /// for that. Turned red by either bound moved, or by the two refusals told as one.
    #[test]
    fn a_value_is_refused_above_its_max_and_past_its_bytes() {
        let profile = profile();
        let field = &profile.fields()[0];
        let at = Pointer::text("/kind");
        let said = |value| check_fits(&at, value, field, None).map_err(|e| format!("{e}"));
        assert_eq!(said(999), Ok(()));
        assert_eq!(
            said(1000),
            Err("/kind: 1000 is above the max 999 of the field `kind`".into())
        );
        assert_eq!(
            said(0x1_0000),
            Err("/kind: 65536 does not fit the 2-byte field `kind`".into())
        );
    }
}
