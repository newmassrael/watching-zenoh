// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The positional codecs of the wire (`codecs/wire/`), read and written as their documents say.
//!
//! A value is the record view of the codec (SCE ADR 0102): what the encoding derives of it, a
//! length, a tag, a fixed bit, the bit that says a field is there, is no field of the record, and
//! the encode writes it from the rest. A carrier of flags of which some are derived is held by the
//! others, each a field `<carrier>_<flag>`; one of none is held whole.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use sce_forge_runtime::codec::{CodecError, SceCursor, SceSink, VecSink};

use super::source::{
    attribute, bound, elements, is, number, numbered, only, required, Node, Source,
};
use super::value::{greatest, Datum, Enum, Field, Record, Type, Union};

/// The field of a record that holds the codec's variant.
const ARM: &str = "arm";
/// The case of the tags no arm names.
const OTHER: &str = "other";

/// What a declaration refers to: a field or an input by its name, or one flag of a carrier.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    field: String,
    flag: Option<String>,
}

#[derive(Debug)]
pub(super) struct Wire {
    pub(super) name: String,
    inputs: Vec<String>,
    entries: Vec<Entry>,
    variant: Option<Variant>,
    /// What the encoding derives from the rest of the value.
    derived: BTreeSet<Part>,
}

#[derive(Debug)]
struct Entry {
    id: String,
    gate: Option<Gate>,
    form: Form,
}

/// When a field is there: when one of these is set, or clear for one that is negated.
#[derive(Debug)]
struct Gate(Vec<(Part, bool)>);

#[derive(Debug)]
enum Form {
    Integer {
        size: Size,
        greatest: u64,
        flags: Vec<Flag>,
    },
    Octets {
        length: Length,
        greatest: usize,
        text: bool,
    },
    Body {
        of: Body,
        /// The field that states how many octets the body takes.
        within: Option<Part>,
    },
    List {
        of: Arc<Wire>,
        until: Until,
        most: usize,
    },
}

/// Where a list ends.
#[derive(Debug)]
enum Until {
    /// At the end of the octets.
    End,
    /// Before the first tag that none of the entry's arms names.
    Unmatched,
    /// After the first entry whose first octet has this flag clear.
    Clear(Flag),
}

#[derive(Debug)]
enum Size {
    Bytes(usize),
    Vle,
}

#[derive(Debug)]
enum Length {
    Rest,
    /// What a part states, and this much more.
    Stated(Part, u64),
}

#[derive(Clone, Debug)]
struct Flag {
    carrier: String,
    name: String,
    bit: u32,
    width: u32,
    fixed: Option<u64>,
}

/// A codec another holds, and what the other tells it.
#[derive(Debug)]
struct Body {
    of: Arc<Wire>,
    /// Each input, with the part it is.
    inputs: Vec<(String, Part)>,
    /// The part that is the tag of the codec's variant.
    tag: Option<Part>,
}

#[derive(Debug)]
struct Variant {
    tag: Tag,
    arms: Vec<(u64, Arm)>,
    /// The tags that are refused, by the bits a mask leaves of them.
    refused: Vec<(u64, u64)>,
    other: Option<Arm>,
}

#[derive(Debug)]
struct Arm {
    alias: String,
    body: Body,
}

#[derive(Debug)]
enum Tag {
    /// These bits of the arm's first octet, which the arm reads again.
    Peek(Flag),
    /// What the codec's holder says.
    Told,
    /// The octet of this carrier, these flags of it left out.
    Carrier { id: String, except: u64 },
}

/// What a codec's holder tells it when it reads.
#[derive(Default)]
struct Told {
    inputs: BTreeMap<String, u64>,
    tag: Option<u64>,
    /// The parts the holder writes, which the record does not hold.
    written: Vec<(Part, u64)>,
}

impl Part {
    fn parse(text: &str) -> Self {
        let (field, flag) = match text.trim().split_once('.') {
            Some((field, flag)) => (field, Some(flag.to_string())),
            None => (text.trim(), None),
        };
        Part {
            field: field.to_string(),
            flag,
        }
    }
}

impl std::fmt::Display for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.field)?;
        self.flag.iter().try_for_each(|flag| write!(f, ".{flag}"))
    }
}

impl Flag {
    fn mask(&self) -> u64 {
        ones(self.width)
    }

    fn of(&self, carrier: u64) -> u64 {
        (carrier >> self.bit) & self.mask()
    }

    fn part(&self) -> Part {
        Part {
            field: self.carrier.clone(),
            flag: Some(self.name.clone()),
        }
    }

    /// The field of the record that holds it alone, and that field's type.
    fn field(&self) -> Field {
        Field {
            id: format!("{}_{}", self.carrier, self.name).to_ascii_lowercase(),
            of: match self.width {
                1 => Type::Bool,
                width => Type::Integer(narrowest(width)),
            },
            optional: false,
        }
    }

    fn datum(&self, carrier: u64) -> Datum {
        match (self.width, self.of(carrier)) {
            (1, bit) => Datum::Bool(bit == 1),
            (_, bits) => Datum::Integer(bits),
        }
    }
}

/// `width` bits, all set.
fn ones(width: u32) -> u64 {
    u64::MAX.checked_shr(64 - width).unwrap_or(0)
}

/// The greatest number of the narrowest unsigned integer that holds `width` bits.
fn narrowest(width: u32) -> u64 {
    ones(width.next_power_of_two().max(8))
}

// How a document becomes a codec.

impl Wire {
    pub(super) fn read(source: &Source) -> Result<Arc<Self>, String> {
        Wire::load(source).map_err(|why| source.wrong(why))
    }

    fn load(source: &Source) -> Result<Arc<Self>, String> {
        only(
            source.root(),
            &[
                "version",
                "kind",
                "default-endian",
                "encode-may-fail",
                "name",
            ],
        )?;
        let mut wire = Wire {
            name: source.name()?.to_string(),
            inputs: Vec::new(),
            entries: Vec::new(),
            variant: None,
            derived: BTreeSet::new(),
        };
        for node in source.body() {
            match node.tag_name().name() {
                "flag-inputs" => {
                    for input in elements(node) {
                        only(input, &["name", "width"])?;
                        if attribute(input, "width") != Some("1") {
                            return Err("an input of more than one bit is not read".to_string());
                        }
                        wire.inputs.push(required(input, "name")?.to_string());
                    }
                }
                "variant" => wire.variant = Some(wire.variant_of(source, node)?),
                _ => wire.entries.push(Entry::of(source, node)?),
            }
        }
        wire.derived = wire.deriving()?;
        Ok(Arc::new(wire))
    }

    fn variant_of(&self, source: &Source, node: Node<'_>) -> Result<Variant, String> {
        only(node, &["tag", "tag-except"])?;
        let peeks = elements(node).find(|child| is(*child, "peek-byte"));
        let tag = match (attribute(node, "tag"), peeks) {
            (Some(tag), Some(peek)) => {
                let part = Part::parse(tag);
                let flags = flags_of(required(peek, "id")?, peek)?;
                let flag = flags.into_iter().find(|flag| flag.part() == part);
                Tag::Peek(flag.ok_or_else(|| format!("{tag} is no flag of the octet it reads"))?)
            }
            (Some(tag), None) => {
                let except = attribute(node, "tag-except").map(Part::parse);
                let carrier = self.flags_of_carrier(tag)?;
                let left_out = |flag: &&Flag| Some(flag.part()) == except;
                let bits = carrier.iter().filter(left_out);
                Tag::Carrier {
                    id: tag.to_string(),
                    except: bits.fold(0, |bits, flag| bits | (flag.mask() << flag.bit)),
                }
            }
            (None, _) => Tag::Told,
        };
        let mut variant = Variant {
            tag,
            arms: Vec::new(),
            refused: Vec::new(),
            other: None,
        };
        for child in elements(node) {
            match child.tag_name().name() {
                "peek-byte" => {}
                "arm" => {
                    only(child, &["value", "type", "default"])?;
                    let value = number(required(child, "value")?)?;
                    variant.arms.push((value, Arm::of(source, child)?));
                }
                "refuse" => {
                    only(child, &["mask", "value"])?;
                    let refused = (
                        number(required(child, "mask")?)?,
                        number(required(child, "value")?)?,
                    );
                    variant.refused.push(refused);
                }
                "default" => {
                    only(child, &["type"])?;
                    if !matches!(variant.tag, Tag::Carrier { .. }) {
                        return Err("a catch-all arm of a tag no field holds".to_string());
                    }
                    variant.other = Some(Arm::of(source, child)?);
                }
                other => return Err(format!("<{other}> is no part of a variant this reads")),
            }
        }
        Ok(variant)
    }

    fn flags_of_carrier(&self, id: &str) -> Result<&[Flag], String> {
        match self.entry(id) {
            Some(Entry {
                form: Form::Integer { flags, .. },
                ..
            }) => Ok(flags),
            _ => Err(format!("{id} is no carrier before it is read")),
        }
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    /// What the encoding derives.
    fn deriving(&self) -> Result<BTreeSet<Part>, String> {
        let mut derived = BTreeSet::new();
        for entry in &self.entries {
            match &entry.form {
                Form::Integer { flags, .. } => {
                    let fixed = flags.iter().filter(|flag| flag.fixed.is_some());
                    derived.extend(fixed.map(Flag::part));
                }
                Form::Octets {
                    length: Length::Stated(by, _),
                    ..
                } => {
                    derived.insert(by.clone());
                }
                Form::Body { of, within } => {
                    derived.extend(within.clone());
                    let said = of.inputs.iter().filter(|(input, _)| of.of.says(input));
                    derived.extend(said.map(|(_, part)| part.clone()));
                }
                Form::Octets { .. } | Form::List { .. } => {}
            }
        }
        // A gate of one flag says that its field is there, which the record says itself; a field
        // derived whole says nothing back.
        for entry in &self.entries {
            let whole = Part {
                field: entry.id.clone(),
                flag: None,
            };
            if let (Some(Gate(parts)), false) = (&entry.gate, derived.contains(&whole)) {
                if let [(part, _)] = &parts[..] {
                    derived.insert(part.clone());
                }
            }
        }
        if let Some(Variant {
            tag: Tag::Carrier { id, except },
            ..
        }) = &self.variant
        {
            let covered = self.flags_of_carrier(id)?.iter();
            let covered = covered.filter(|flag| (flag.mask() << flag.bit) & except == 0);
            derived.extend(covered.map(Flag::part));
        }
        Ok(derived)
    }

    /// Whether a value of this codec says the input itself, by holding or not the field it gates.
    fn says(&self, input: &str) -> bool {
        self.gated_by(input).is_some()
    }

    /// The field `input` alone gates, and whether it is there when the input is clear.
    fn gated_by(&self, input: &str) -> Option<(&Entry, bool)> {
        self.entries.iter().find_map(|entry| match &entry.gate {
            Some(Gate(parts)) => match &parts[..] {
                [(part, negated)]
                    if part.field == input && part.flag.is_none() && self.holds(entry, &[]) =>
                {
                    Some((entry, *negated))
                }
                _ => None,
            },
            None => None,
        })
    }

    /// Whether the record holds `entry` whole.
    fn holds(&self, entry: &Entry, written: &[Part]) -> bool {
        let derived = |part: &Part| self.derived.contains(part) || written.contains(part);
        let whole = Part {
            field: entry.id.clone(),
            flag: None,
        };
        !derived(&whole)
            && match &entry.form {
                Form::Integer { flags, .. } => !flags.iter().any(|flag| derived(&flag.part())),
                _ => true,
            }
    }

    /// The flags of `flags` the record holds each as a field, of a carrier it does not hold whole.
    fn held<'a>(
        &'a self,
        flags: &'a [Flag],
        written: &'a [Part],
    ) -> impl Iterator<Item = &'a Flag> {
        let whole = |flag: &Flag| Part {
            field: flag.carrier.clone(),
            flag: None,
        };
        flags.iter().filter(move |flag| {
            let parts = [flag.part(), whole(flag)];
            !parts
                .iter()
                .any(|part| self.derived.contains(part) || written.contains(part))
        })
    }

    /// The record view of the codec, the parts `written` being its holder's.
    pub(super) fn record(&self) -> Result<Arc<Record>, String> {
        self.view(&[])
    }

    fn view(&self, written: &[Part]) -> Result<Arc<Record>, String> {
        let mut fields = Vec::new();
        for entry in &self.entries {
            if !self.holds(entry, written) {
                if let Form::Integer { flags, .. } = &entry.form {
                    fields.extend(self.held(flags, written).map(Flag::field));
                }
                continue;
            }
            fields.push(Field {
                id: entry.id.clone(),
                of: entry.form.of()?,
                optional: entry.gate.is_some(),
            });
        }
        if let Some(variant) = &self.variant {
            let mut cases = Vec::new();
            for (value, arm) in &variant.arms {
                let written = variant.written(arm, *value)?;
                let parts: Vec<Part> = written.into_iter().map(|(part, _)| part).collect();
                cases.push((arm.alias.clone(), arm.body.of.view(&parts)?));
            }
            if let (Some(arm), Tag::Carrier { id, .. }) = (&variant.other, &variant.tag) {
                let tag = self.entry(id).map(|entry| entry.form.of()).transpose()?;
                let mut fields = vec![Field {
                    id: id.clone(),
                    of: tag.ok_or("a tag of no field")?,
                    optional: false,
                }];
                let body = arm.body.of.view(&[])?;
                fields.extend(body.fields.iter().map(|field| Field {
                    id: field.id.clone(),
                    of: field.of.clone(),
                    optional: field.optional,
                }));
                let name = format!("{}_{OTHER}", self.name);
                cases.push((OTHER.to_string(), Arc::new(Record { name, fields })));
            }
            fields.push(Field {
                id: ARM.to_string(),
                of: Type::Union(Arc::new(Union {
                    tag: ARM.to_string(),
                    tags: Arc::new(Enum {
                        name: format!("{}_{ARM}_tag", self.name),
                        is_derived: true,
                        variants: (0u64..)
                            .zip(&cases)
                            .map(|(at, (case, _))| (case.clone(), at))
                            .collect(),
                    }),
                    cases,
                })),
                optional: false,
            });
        }
        Ok(Arc::new(Record {
            name: self.name.clone(),
            fields,
        }))
    }
}

impl Entry {
    fn of(source: &Source, node: Node<'_>) -> Result<Self, String> {
        let id = required(node, "id")?.to_string();
        let gate = attribute(node, "present-if").map(|text| {
            let part = |text: &str| {
                let text = text.trim();
                let clear = text.strip_prefix('!');
                (Part::parse(clear.unwrap_or(text)), clear.is_some())
            };
            Gate(text.split("||").map(part).collect())
        });
        let body = |known: &[&str]| -> Result<(Arc<Wire>, &str), String> {
            only(
                node,
                &[&["id", "type", "byte", "present-if"], known].concat(),
            )?;
            let alias = required(node, "type")?;
            Ok((Wire::read(&source.imported(alias, "codec")?)?, alias))
        };
        let form = match node.tag_name().name() {
            "flags" => {
                only(node, &["id", "type", "byte", "bit-size", "present-if"])?;
                Form::Integer {
                    size: Size::of(node)?,
                    greatest: integer(node)?,
                    flags: flags_of(&id, node)?,
                }
            }
            "field" => Form::field(node)?,
            "embed" => {
                let (_, alias) = body(&["length-from"])?;
                Form::Body {
                    of: Body::of(source, alias)?,
                    within: attribute(node, "length-from").map(Part::parse),
                }
            }
            "repeat" => {
                let (of, _) = body(&["until-eof", "until", "max-count"])?;
                let until = match (attribute(node, "until-eof"), attribute(node, "until")) {
                    (Some("true"), None) => Until::End,
                    (None, Some("unmatched")) => Until::Unmatched,
                    _ => return Err(format!("the list {id} ends in no way this reads")),
                };
                let most = bound(node, "max-count")?;
                Form::List { of, until, most }
            }
            "tlv-chain" => {
                let (of, _) = body(&["max-depth", "terminate-on", "entry-flag-name"])?;
                if required(node, "terminate-on")? != "entry-flag" {
                    return Err(format!("the chain {id} ends in no way this reads"));
                }
                let name = required(node, "entry-flag-name")?;
                let flag = of.first_flags().iter().find(|flag| flag.name == name);
                let flag = flag.ok_or_else(|| format!("no entry of {id} says {name} first"))?;
                Form::List {
                    until: Until::Clear(flag.clone()),
                    most: bound(node, "max-depth")?,
                    of,
                }
            }
            other => return Err(format!("<{other}> is no part of a codec this reads")),
        };
        Ok(Entry { id, gate, form })
    }
}

impl Wire {
    /// The flags of the codec's first octet, if it begins with a carrier of one.
    fn first_flags(&self) -> &[Flag] {
        match self.entries.first() {
            Some(Entry {
                gate: None,
                form:
                    Form::Integer {
                        size: Size::Bytes(1),
                        flags,
                        ..
                    },
                ..
            }) => flags,
            _ => &[],
        }
    }
}

fn integer(node: Node<'_>) -> Result<u64, String> {
    let of = required(node, "type")?;
    greatest(of).ok_or_else(|| format!("{of} is no integer this reads"))
}

/// The flags of the carrier `carrier`, which `node` declares.
fn flags_of(carrier: &str, node: Node<'_>) -> Result<Vec<Flag>, String> {
    let flags = elements(node).map(|flag| {
        only(flag, &["name", "bit", "width", "fixed"])?;
        let small = |name| -> Result<Option<u32>, String> {
            let number = numbered(flag, name)?;
            let small = number.map(|number| u32::try_from(number).ok().filter(|n| *n <= 64));
            small
                .map(|small| small.ok_or_else(|| format!("{name} is past an integer's bits")))
                .transpose()
        };
        Ok(Flag {
            carrier: carrier.to_string(),
            name: required(flag, "name")?.to_string(),
            bit: small("bit")?.ok_or("a flag of no bit")?,
            width: small("width")?.unwrap_or(1),
            fixed: numbered(flag, "fixed")?,
        })
    });
    flags.collect()
}

impl Size {
    fn of(node: Node<'_>) -> Result<Self, String> {
        match required(node, "bit-size")? {
            "vle" => Ok(Size::Vle),
            "8" => Ok(Size::Bytes(1)),
            "16" => Ok(Size::Bytes(2)),
            other => Err(format!("an integer of the size {other} is not read")),
        }
    }

    fn read(&self, greatest: u64, from: &mut SceCursor<'_>) -> Result<u64, String> {
        match self {
            Size::Bytes(bytes) => {
                let octets = take(from, *bytes)?;
                let octets = octets.iter().rev();
                Ok(octets.fold(0, |number, octet| (number << 8) | u64::from(*octet)))
            }
            Size::Vle => match from.read_vle_u64().map_err(cut)? {
                number if number > greatest => Err(format!("{number} is past {greatest}")),
                number => Ok(number),
            },
        }
    }

    fn write(&self, number: u64, greatest: u64, to: &mut Vec<u8>) -> Result<(), String> {
        if number > greatest {
            return Err(format!("{number} is past {greatest}"));
        }
        match self {
            Size::Bytes(bytes) => to.extend_from_slice(&number.to_le_bytes()[..*bytes]),
            Size::Vle => {
                let Ok(()) = VecSink::new(to).write_vle_u64(number);
            }
        }
        Ok(())
    }
}

impl Form {
    fn field(node: Node<'_>) -> Result<Self, String> {
        let of = required(node, "type")?;
        let plain = ["id", "type", "byte", "bit-size", "present-if"];
        let sized = ["length-field", "length-arith", "max-size"];
        if greatest(of).is_some() {
            only(node, &plain)?;
            return Ok(Form::Integer {
                size: Size::of(node)?,
                greatest: integer(node)?,
                flags: Vec::new(),
            });
        }
        only(node, &[&plain[..], &sized[..]].concat())?;
        let length = match required(node, "bit-size")? {
            "tail" => Length::Rest,
            "length-ref" => {
                let more = attribute(node, "length-arith").unwrap_or("+0");
                let more = more.strip_prefix('+').ok_or("a length less than stated")?;
                Length::Stated(Part::parse(required(node, "length-field")?), number(more)?)
            }
            other => return Err(format!("octets of the size {other} are not read")),
        };
        Ok(Form::Octets {
            length,
            greatest: bound(node, "max-size")?,
            text: match of {
                "string" => true,
                "bytes" => false,
                _ => return Err(format!("{of} is no type of a field this reads")),
            },
        })
    }

    fn of(&self) -> Result<Type, String> {
        Ok(match self {
            Form::Integer { greatest, .. } => Type::Integer(*greatest),
            Form::Octets { greatest, text, .. } if *text => Type::Text(*greatest),
            Form::Octets { greatest, .. } => Type::Octets(*greatest),
            Form::Body { of, .. } => Type::Record(of.of.view(&[])?),
            Form::List { of, until, most } => {
                let written = match until {
                    Until::Clear(flag) => vec![flag.part()],
                    Until::End | Until::Unmatched => Vec::new(),
                };
                Type::List(Arc::new(Type::Record(of.view(&written)?)), *most)
            }
        })
    }
}

impl Body {
    /// The codec the import `alias` names, with what the import binds.
    fn of(source: &Source, alias: &str) -> Result<Self, String> {
        let of = Wire::read(&source.imported(alias, "codec")?)?;
        let (mut inputs, mut tag) = (Vec::new(), None);
        for bind in elements(source.import_node(alias)?) {
            match bind.tag_name().name() {
                "flag-bind" => {
                    only(bind, &["input", "source"])?;
                    let input = required(bind, "input")?.to_string();
                    inputs.push((input, Part::parse(required(bind, "source")?)));
                }
                "variant-dispatch" => {
                    only(bind, &["flag"])?;
                    tag = Some(Part::parse(required(bind, "flag")?));
                }
                other => return Err(format!("<{other}> binds nothing this reads")),
            }
        }
        let bound: Vec<&String> = inputs.iter().map(|(input, _)| input).collect();
        if of.inputs.iter().any(|input| !bound.contains(&input)) {
            return Err(format!("{alias} is told less than it asks"));
        }
        Ok(Body { of, inputs, tag })
    }

    fn told(&self, known: &BTreeMap<Part, u64>) -> Result<Told, String> {
        let of = |part: &Part| read(known, part);
        let inputs = self
            .inputs
            .iter()
            .map(|(input, part)| Ok((input.clone(), of(part)?)));
        Ok(Told {
            inputs: inputs.collect::<Result<_, String>>()?,
            tag: self.tag.as_ref().map(of).transpose()?,
            written: Vec::new(),
        })
    }
}

impl Arm {
    fn of(source: &Source, node: Node<'_>) -> Result<Self, String> {
        let alias = required(node, "type")?;
        let body = Body::of(source, alias)?;
        // What an arm says of an input would have to be written before the arm is chosen.
        if !body.inputs.is_empty() {
            return Err(format!("the arm {alias} is told an input"));
        }
        Ok(Arm {
            alias: alias.to_string(),
            body,
        })
    }
}

impl Variant {
    /// The part of the body of `arm` that the variant writes, since it reads its tag there.
    fn written(&self, arm: &Arm, value: u64) -> Result<Vec<(Part, u64)>, String> {
        let Tag::Peek(peek) = &self.tag else {
            return Ok(Vec::new());
        };
        let flags = arm.body.of.first_flags().iter();
        let mut flags = flags.filter(|flag| (flag.bit, flag.width) == (peek.bit, peek.width));
        let flag = flags
            .next()
            .ok_or_else(|| format!("{} says its tag nowhere in its first octet", arm.alias))?;
        Ok(vec![(flag.part(), value)])
    }

    fn arm_of(&self, tag: u64) -> Option<&Arm> {
        let (_, arm) = self.arms.iter().find(|(value, _)| *value == tag)?;
        Some(arm)
    }

    /// The tag of the arm `alias`.
    fn value_of(&self, alias: &str) -> Option<u64> {
        let (value, _) = self.arms.iter().find(|(_, arm)| arm.alias == alias)?;
        Some(*value)
    }

    fn refuses(&self, tag: u64) -> bool {
        self.refused
            .iter()
            .any(|(mask, value)| tag & mask == *value)
    }
}

// How octets become a value.

fn cut(error: CodecError) -> String {
    match error {
        CodecError::NeedMoreBytes => "the octets end inside it".to_string(),
        other => format!("{other:?}"),
    }
}

/// What `part` was read to be.
fn read(known: &BTreeMap<Part, u64>, part: &Part) -> Result<u64, String> {
    let held = known.get(part).copied();
    held.ok_or_else(|| format!("{part} is asked before it is read"))
}

fn take<'a>(from: &mut SceCursor<'a>, octets: usize) -> Result<&'a [u8], String> {
    let taken = from.peek_slice(octets).map_err(cut)?;
    from.advance(octets).map_err(cut)?;
    Ok(taken)
}

impl Wire {
    /// The value `octets` hold, all of them.
    pub(super) fn decode(&self, octets: &[u8]) -> Result<Datum, String> {
        self.whole(octets, &Told::default())
    }

    fn whole(&self, octets: &[u8], told: &Told) -> Result<Datum, String> {
        let mut from = SceCursor::new(octets);
        let value = self.value(&mut from, told)?;
        match from.remaining() {
            0 => Ok(value),
            left => Err(format!("{}: {left} octets are left after it", self.name)),
        }
    }

    fn value(&self, from: &mut SceCursor<'_>, told: &Told) -> Result<Datum, String> {
        let read = self.fields(from, told).map(Datum::Record);
        read.map_err(|why| format!("{}: {why}", self.name))
    }

    fn fields(
        &self,
        from: &mut SceCursor<'_>,
        told: &Told,
    ) -> Result<Vec<(String, Option<Datum>)>, String> {
        let written: Vec<Part> = told.written.iter().map(|(part, _)| part.clone()).collect();
        let inputs = told
            .inputs
            .iter()
            .map(|(input, value)| (Part::parse(input), *value));
        let mut known: BTreeMap<Part, u64> = inputs.collect();
        let mut fields = Vec::new();
        for entry in &self.entries {
            let held = self.holds(entry, &written);
            if !entry.is_there(&known)? {
                if held {
                    fields.push((entry.id.clone(), None));
                }
                continue;
            }
            let of = |why: String| format!("{}: {why}", entry.id);
            if let Form::Integer {
                size,
                greatest,
                flags,
            } = &entry.form
            {
                let number = size.read(*greatest, from).map_err(of)?;
                known.insert(Part::parse(&entry.id), number);
                for flag in flags {
                    let bits = flag.of(number);
                    if flag.fixed.is_some_and(|fixed| fixed != bits) {
                        return Err(format!("{} is {bits:#x}", flag.part()));
                    }
                    known.insert(flag.part(), bits);
                }
                if held {
                    fields.push((entry.id.clone(), Some(Datum::Integer(number))));
                } else {
                    let parts = self.held(flags, &written);
                    fields.extend(parts.map(|flag| (flag.field().id, Some(flag.datum(number)))));
                }
                continue;
            }
            let value = entry.form.value(from, &known).map_err(of)?;
            fields.push((entry.id.clone(), Some(value)));
        }
        if let Some(variant) = &self.variant {
            let arm = self.arm(variant, from, &known, told)?;
            fields.push((ARM.to_string(), Some(arm)));
        }
        Ok(fields)
    }

    fn arm(
        &self,
        variant: &Variant,
        from: &mut SceCursor<'_>,
        known: &BTreeMap<Part, u64>,
        told: &Told,
    ) -> Result<Datum, String> {
        let tag = match &variant.tag {
            Tag::Peek(flag) => flag.of(u64::from(from.peek_u8().map_err(cut)?)),
            Tag::Told => told.tag.ok_or("nothing tells it its tag")?,
            Tag::Carrier { id, except } => read(known, &Part::parse(id))? & !except,
        };
        if let Some(arm) = variant.arm_of(tag) {
            let mut told = arm.body.told(known)?;
            told.written = variant.written(arm, tag)?;
            let body = arm.body.of.value(from, &told)?;
            return Ok(Datum::Case(arm.alias.clone(), Box::new(body)));
        }
        let (Some(arm), Tag::Carrier { id, .. }, false) =
            (&variant.other, &variant.tag, variant.refuses(tag))
        else {
            return Err(format!("the tag {tag:#x} is refused"));
        };
        let mut fields = vec![(id.clone(), Some(Datum::Integer(tag)))];
        fields.extend(arm.body.of.fields(from, &arm.body.told(known)?)?);
        Ok(Datum::Case(
            OTHER.to_string(),
            Box::new(Datum::Record(fields)),
        ))
    }

    /// Whether the next octet begins a value of this codec, a variant that reads its tag there.
    fn begins(&self, from: &SceCursor<'_>) -> bool {
        match (&self.variant, from.peek_u8()) {
            (
                Some(
                    variant @ Variant {
                        tag: Tag::Peek(flag),
                        ..
                    },
                ),
                Ok(first),
            ) => variant.arm_of(flag.of(u64::from(first))).is_some(),
            _ => false,
        }
    }
}

impl Entry {
    fn is_there(&self, known: &BTreeMap<Part, u64>) -> Result<bool, String> {
        let Some(Gate(parts)) = &self.gate else {
            return Ok(true);
        };
        for (part, clear) in parts {
            if (read(known, part)? == 0) == *clear {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

impl Form {
    /// The value of a field that is no integer.
    fn value(
        &self,
        from: &mut SceCursor<'_>,
        known: &BTreeMap<Part, u64>,
    ) -> Result<Datum, String> {
        match self {
            Form::Integer { size, greatest, .. } => size.read(*greatest, from).map(Datum::Integer),
            Form::Octets {
                length,
                greatest,
                text,
            } => {
                let length = match length {
                    Length::Rest => from.remaining(),
                    Length::Stated(by, more) => {
                        let stated = read(known, by)?.saturating_add(*more);
                        usize::try_from(stated).map_err(|e| e.to_string())?
                    }
                };
                if length > *greatest {
                    return Err(format!("{length} octets are past its {greatest}"));
                }
                let octets = take(from, length)?.to_vec();
                if *text {
                    let text = String::from_utf8(octets).map_err(|e| e.to_string())?;
                    return Ok(Datum::Text(text));
                }
                Ok(Datum::Octets(octets))
            }
            Form::Body { of, within } => {
                let told = of.told(known)?;
                match within {
                    None => of.of.value(from, &told),
                    Some(by) => {
                        let length =
                            usize::try_from(read(known, by)?).map_err(|e| e.to_string())?;
                        of.of.whole(take(from, length)?, &told)
                    }
                }
            }
            Form::List { of, until, most } => {
                let mut items = Vec::new();
                loop {
                    let ends = match until {
                        Until::End => from.remaining() == 0,
                        Until::Unmatched => !of.begins(from),
                        Until::Clear(_) => false,
                    };
                    if ends {
                        break;
                    }
                    if items.len() == *most {
                        return Err(format!("it holds more than {most}"));
                    }
                    let mut told = Told::default();
                    let more = match until {
                        Until::Clear(flag) => {
                            told.written = vec![(flag.part(), 0)];
                            flag.of(u64::from(from.peek_u8().map_err(cut)?)) != 0
                        }
                        Until::End | Until::Unmatched => true,
                    };
                    items.push(of.value(from, &told)?);
                    if !more {
                        break;
                    }
                }
                Ok(Datum::List(items))
            }
        }
    }
}

// How a value becomes octets.

/// What the encode finds each part to be. Two sources of one part must agree.
#[derive(Default)]
struct Found(BTreeMap<Part, u64>);

impl Found {
    fn is(&mut self, part: Part, value: u64) -> Result<(), String> {
        match self.0.get(&part) {
            Some(held) if *held != value => {
                Err(format!("{part} is said to be {held:#x} and {value:#x}"))
            }
            _ => {
                self.0.insert(part, value);
                Ok(())
            }
        }
    }

    fn all(&mut self, flags: &[Flag], carrier: u64) -> Result<(), String> {
        flags
            .iter()
            .try_for_each(|flag| self.is(flag.part(), flag.of(carrier)))
    }
}

fn integer_of(value: &Datum) -> Result<u64, String> {
    match value {
        Datum::Integer(number) => Ok(*number),
        _ => Err("holds a value of another type".to_string()),
    }
}

impl Wire {
    /// The octets of `value`.
    pub(super) fn encode(&self, value: &Datum) -> Result<Vec<u8>, String> {
        self.octets(value, &[])
    }

    fn octets(&self, value: &Datum, written: &[(Part, u64)]) -> Result<Vec<u8>, String> {
        self.write(value, written)
            .map_err(|why| format!("{}: {why}", self.name))
    }

    /// The tag of the arm `value` holds, for a holder that tells the codec its tag.
    fn tag_of(&self, value: &Datum) -> Option<u64> {
        match (&self.variant, value.field(ARM)) {
            (Some(variant), Some(Datum::Case(alias, _))) => variant.value_of(alias),
            _ => None,
        }
    }

    fn write(&self, value: &Datum, written: &[(Part, u64)]) -> Result<Vec<u8>, String> {
        let parts: Vec<Part> = written.iter().map(|(part, _)| part.clone()).collect();
        let mut found = Found::default();
        for (part, value) in written {
            found.is(part.clone(), *value)?;
        }
        let mut bodies: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        for entry in &self.entries {
            let id = entry.id.as_str();
            let of = |why: String| format!("{id}: {why}");
            if let Form::Integer { flags, .. } = &entry.form {
                for flag in flags {
                    if let Some(fixed) = flag.fixed {
                        found.is(flag.part(), fixed)?;
                    }
                }
            }
            if !self.holds(entry, &parts) {
                if let Form::Integer { flags, .. } = &entry.form {
                    for flag in self.held(flags, &parts) {
                        let field = flag.field().id;
                        let held = value.field(&field).ok_or_else(|| format!("no {field}"))?;
                        let bits = match held {
                            Datum::Bool(set) if flag.width == 1 => u64::from(*set),
                            Datum::Integer(bits) if flag.width > 1 => *bits,
                            _ => return Err(format!("{field}: holds a value of another type")),
                        };
                        found.is(flag.part(), bits)?;
                    }
                }
                continue;
            }
            let held = value.field(id);
            match &entry.gate {
                None if held.is_none() => return Err(format!("no {id}")),
                Some(Gate(gates)) => {
                    if let [(part, clear)] = &gates[..] {
                        found.is(part.clone(), u64::from(held.is_some() != *clear))?;
                    }
                }
                None => {}
            }
            let Some(held) = held else { continue };
            let octets = match &entry.form {
                Form::Integer {
                    size,
                    greatest,
                    flags,
                } => {
                    let number = integer_of(held).map_err(of)?;
                    found.all(flags, number)?;
                    let mut octets = Vec::new();
                    size.write(number, *greatest, &mut octets).map_err(of)?;
                    octets
                }
                form => form.octets(held, &mut found).map_err(of)?,
            };
            bodies.insert(id, octets);
        }
        let arm = match &self.variant {
            None => Vec::new(),
            Some(variant) => self.arm_octets(variant, value, &mut found)?,
        };
        let mut out = Vec::new();
        for entry in &self.entries {
            let held = bodies.get(entry.id.as_str());
            if self.holds(entry, &parts) {
                if let (Some(Gate(gates)), true) = (&entry.gate, entry.gate_is_joined()) {
                    let asked = entry.is_there(&found.0)?;
                    if asked != held.is_some() {
                        let gates: Vec<String> = gates.iter().map(|(p, _)| p.to_string()).collect();
                        let gates = gates.join(", ");
                        let there = if held.is_some() { "there" } else { "absent" };
                        return Err(format!("{} is {there} against {gates}", entry.id));
                    }
                }
                out.extend(held.into_iter().flatten());
                continue;
            }
            let Form::Integer {
                size,
                greatest,
                flags,
            } = &entry.form
            else {
                return Err(format!("{} is derived and no number", entry.id));
            };
            if !entry.is_there(&found.0)? {
                continue;
            }
            let number = match found.0.get(&Part::parse(&entry.id)) {
                Some(number) => *number,
                // A flag nothing said is of a body that is not there.
                None => flags.iter().try_fold(0, |number, flag| {
                    match found.0.get(&flag.part()).copied().unwrap_or(0) {
                        bits if bits > flag.mask() => {
                            let (part, width) = (flag.part(), flag.width);
                            Err(format!("{part} is {bits}, past its {width} bits"))
                        }
                        bits => Ok(number | (bits << flag.bit)),
                    }
                })?,
            };
            let wrote = size.write(number, *greatest, &mut out);
            wrote.map_err(|why| format!("{}: {why}", entry.id))?;
        }
        out.extend(arm);
        Ok(out)
    }

    fn arm_octets(
        &self,
        variant: &Variant,
        value: &Datum,
        found: &mut Found,
    ) -> Result<Vec<u8>, String> {
        let Some(Datum::Case(alias, body)) = value.field(ARM) else {
            return Err(format!("no {ARM}"));
        };
        let (arm, tag) = match (variant.value_of(alias), &variant.other, &variant.tag) {
            (Some(tag), ..) => (variant.arm_of(tag).ok_or("an arm of no tag")?, tag),
            (None, Some(other), Tag::Carrier { id, except }) if alias == OTHER => {
                let tag = body.field(id).ok_or_else(|| format!("no {id}"))?;
                let tag = integer_of(tag)?;
                if variant.arm_of(tag).is_some() || variant.refuses(tag) || tag & except != 0 {
                    return Err(format!("the tag {tag:#x} is not of the arm {OTHER}"));
                }
                (other, tag)
            }
            _ => return Err(format!("{alias} is no arm of it")),
        };
        if let Tag::Carrier { id, except } = &variant.tag {
            let flags = self.flags_of_carrier(id)?.iter();
            for flag in flags.filter(|flag| (flag.mask() << flag.bit) & except == 0) {
                found.is(flag.part(), flag.of(tag))?;
            }
        }
        if let (Some(part), Some(tag)) = (&arm.body.tag, arm.body.of.tag_of(body)) {
            found.is(part.clone(), tag)?;
        }
        arm.body.of.octets(body, &variant.written(arm, tag)?)
    }
}

impl Entry {
    /// Whether more than one part decides that it is there, so that none of them is derived.
    fn gate_is_joined(&self) -> bool {
        matches!(&self.gate, Some(Gate(parts)) if parts.len() > 1)
    }
}

impl Form {
    /// The octets of a field that is no integer, and what they say of the rest.
    fn octets(&self, value: &Datum, found: &mut Found) -> Result<Vec<u8>, String> {
        let past = |held: usize, most: usize| format!("it holds {held}, past its {most}");
        match (self, value) {
            (
                Form::Octets {
                    length,
                    greatest,
                    text,
                },
                value,
            ) => {
                let octets = match value {
                    Datum::Text(held) if *text => held.as_bytes().to_vec(),
                    Datum::Octets(held) if !text => held.clone(),
                    _ => return Err("holds a value of another type".to_string()),
                };
                if octets.len() > *greatest {
                    return Err(past(octets.len(), *greatest));
                }
                if let Length::Stated(by, more) = length {
                    let stated = (octets.len() as u64).checked_sub(*more);
                    let stated = stated.ok_or("it holds fewer octets than its length states")?;
                    found.is(by.clone(), stated)?;
                }
                Ok(octets)
            }
            (Form::Body { of, within }, value) => {
                for (input, part) in &of.inputs {
                    if let Some((entry, clear)) = of.of.gated_by(input) {
                        let set = value.field(&entry.id).is_some() != clear;
                        found.is(part.clone(), u64::from(set))?;
                    }
                }
                if let (Some(part), Some(tag)) = (&of.tag, of.of.tag_of(value)) {
                    found.is(part.clone(), tag)?;
                }
                let octets = of.of.octets(value, &[])?;
                if let Some(by) = within {
                    found.is(by.clone(), octets.len() as u64)?;
                }
                Ok(octets)
            }
            (Form::List { of, until, most }, Datum::List(items)) => {
                if items.len() > *most {
                    return Err(past(items.len(), *most));
                }
                if items.is_empty() && matches!(until, Until::Clear(_)) {
                    return Err("a chain of no entry has no encoding".to_string());
                }
                let mut out = Vec::new();
                for (at, item) in items.iter().enumerate() {
                    let written = match until {
                        Until::Clear(flag) => {
                            vec![(flag.part(), u64::from(at + 1 < items.len()))]
                        }
                        Until::End | Until::Unmatched => Vec::new(),
                    };
                    out.extend(of.octets(item, &written)?);
                }
                Ok(out)
            }
            (Form::List { .. } | Form::Integer { .. }, _) => {
                Err("holds a value of another type".to_string())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use wz_conformance_suite::documents::DOCUMENTS;

    use super::super::source::octets;
    use super::super::source::tests::written;
    use super::*;

    fn stream_batch() -> Arc<Wire> {
        Wire::read(&Source::read("codecs/wire/stream_batch.scxml", "codec").unwrap()).unwrap()
    }

    /// The octets of a batch of a stream link that holds `messages`, in hex.
    fn batch(messages: &str) -> Vec<u8> {
        let messages = octets(&messages.replace(' ', "")).unwrap();
        let mut batch = u16::try_from(messages.len())
            .unwrap()
            .to_le_bytes()
            .to_vec();
        batch.extend(messages);
        batch
    }

    fn messages(value: &Datum) -> &[Datum] {
        match value
            .field("batch")
            .and_then(|batch| batch.field("messages"))
        {
            Some(Datum::List(messages)) => messages,
            other => panic!("no messages: {other:?}"),
        }
    }

    /// The arm of a value of a variant, and the arm's record.
    fn arm(value: &Datum) -> (&str, &Datum) {
        match value.field(ARM) {
            Some(Datum::Case(alias, body)) => (alias, body),
            other => panic!("no arm: {other:?}"),
        }
    }

    /// A codec whose document's datamodel holds `body`.
    fn codec(body: &str) -> Result<Arc<Wire>, String> {
        let body = format!("<datamodel>{body}</datamodel>");
        Wire::read(&written("codecs/wire", "codec", "", &body))
    }

    #[test]
    fn every_codec_of_the_wire_is_read() {
        let mut read = 0;
        for (path, _) in DOCUMENTS {
            if path.starts_with("codecs/wire/") {
                let wire = Wire::read(&Source::read(path, "codec").unwrap()).unwrap();
                wire.record().unwrap();
                read += 1;
            }
        }
        assert_eq!(read, 57);
    }

    /// Octets of the wire as the protocol writes them, by hand.
    const MESSAGES: [&str; 13] = [
        // An InitSyn of a client, without and with its sizes.
        "01 09 32 01020304",
        "41 09 32 01020304 0a 0008",
        // An InitAck with a cookie and two extensions, a unit and bytes.
        "e1 09 70 a1b2c3d4e5f60718 0a 0008 02 c0c1 82 4e 01 bb",
        // An OpenSyn of a lease in seconds, an OpenAck of one in milliseconds.
        "42 0a 80 01 02 c0c1",
        "22 904e 05",
        // A Close of the session, a KeepAlive.
        "23 02",
        "04",
        // A Frame of a Push of a Put, and a KeepAlive after it.
        "25 05 3d 00 03 612f62 01 02 6869 04",
        // A Push whose key is a scope alone, of a Del.
        "05 05 1d 07 02",
        // A Declare of a subscriber.
        "25 06 1e 22 01 00 03 612f62",
        // An Interest of the current and the future, and a final one.
        "25 07 79 01 12 00 19 01",
        // A Fragment with more to follow.
        "66 07 aabbcc",
        // No message at all.
        "",
    ];

    #[test]
    fn what_is_read_of_a_batch_is_written_again() {
        let wire = stream_batch();
        for text in MESSAGES {
            let octets = batch(text);
            let value = wire
                .decode(&octets)
                .unwrap_or_else(|why| panic!("{text}: {why}"));
            assert_eq!(
                wire.encode(&value).as_deref(),
                Ok(&octets[..]),
                "{text}: {value:?}"
            );
        }
    }

    #[test]
    fn a_record_holds_what_the_encoding_does_not_derive() {
        let wire = stream_batch();
        let value = wire.decode(&batch(MESSAGES[2])).unwrap();
        let [message] = messages(&value) else {
            panic!("one message");
        };
        let (alias, init) = arm(message);
        assert_eq!(alias, "transport_init");
        assert_eq!(init.field("header_a"), None, "a cookie says it");
        assert_eq!(init.field("version"), Some(&Datum::Integer(9)));
        let identity = init.field("identity").unwrap();
        assert_eq!(identity.field("info_role"), Some(&Datum::Integer(0)));
        assert_eq!(identity.field("info_zid_len"), None);
        assert_eq!(init.field("cookie"), Some(&Datum::Octets(vec![0xc0, 0xc1])));
        assert_eq!(init.field("cookie_len"), None);
        let Some(Datum::List(extensions)) = init.field("extensions") else {
            panic!("extensions");
        };
        assert_eq!(extensions.len(), 2);
        assert_eq!(
            extensions[1].field("header_ext_id"),
            Some(&Datum::Integer(14))
        );
        assert_eq!(extensions[1].field("header_z"), None);
        let (alias, body) = arm(extensions[1].field("body").unwrap());
        assert_eq!(
            (alias, body.field("value")),
            ("body_zbuf", Some(&Datum::Octets(vec![0xbb])))
        );

        let value = wire.decode(&batch(MESSAGES[7])).unwrap();
        let [frame, after] = messages(&value) else {
            panic!("a frame, and the message after it");
        };
        assert_eq!(arm(after).0, "keep_alive");
        let (_, frame) = arm(frame);
        assert_eq!(frame.field("header_r"), Some(&Datum::Bool(true)));
        let Some(Datum::List(network)) = frame.field("messages") else {
            panic!("network messages");
        };
        let (alias, push) = arm(&network[0]);
        assert_eq!((alias, push.field("header_n")), ("push", None));
        let suffix = push.field("key").unwrap().field("suffix");
        assert_eq!(suffix, Some(&Datum::Text("a/b".to_string())));
    }

    #[test]
    fn a_decoded_value_is_of_the_record_of_its_codec() {
        fn held(of: &Type, value: &Datum) -> bool {
            match (of, value) {
                (Type::Record(record), Datum::Record(fields)) => {
                    let ids = fields.iter().map(|(id, _)| id);
                    record.fields.iter().map(|field| &field.id).eq(ids)
                        && record.fields.iter().zip(fields).all(|(field, (_, value))| {
                            value
                                .as_ref()
                                .map_or(field.optional, |value| held(&field.of, value))
                        })
                }
                (Type::Union(union), Datum::Case(variant, value)) => union
                    .case(variant)
                    .is_some_and(|record| held(&Type::Record(record.clone()), value)),
                (Type::List(of, _), Datum::List(items)) => items.iter().all(|item| held(of, item)),
                (Type::Integer(greatest), Datum::Integer(number)) => number <= greatest,
                (Type::Bool, Datum::Bool(_))
                | (Type::Text(_), Datum::Text(_))
                | (Type::Octets(_), Datum::Octets(_)) => true,
                _ => false,
            }
        }
        let wire = stream_batch();
        let record = Type::Record(wire.record().unwrap());
        for text in MESSAGES {
            let value = wire.decode(&batch(text)).unwrap();
            assert!(held(&record, &value), "{text}: {value:?}");
        }
    }

    #[test]
    fn octets_that_are_no_batch_are_refused_and_say_where() {
        let wire = stream_batch();
        let read = |octets: &[u8]| wire.decode(octets).unwrap_err();
        assert!(read(&[1]).contains("stream_batch: length: the octets end inside it"));
        assert!(read(&[2, 0, 4]).contains("batch: the octets end inside it"));
        assert!(read(&[1, 0, 4, 4]).contains("1 octets are left after it"));
        for (text, why) in [
            ("08", "the tag 0x8 is refused"),
            ("01 09 32 010203", "zid: the octets end inside it"),
            // An extension of the reserved encoding.
            ("e1 09 00 01 0a 0008 01 c0 6e", "the tag 0x3 is refused"),
            // A chain that says more follows, and none does.
            ("83 00 81", "extensions: the octets end inside it"),
            // A cookie longer than its bound.
            ("02 01 01 8110", "2049 octets are past its 1024"),
            // A length past its integer.
            ("02 01 01 808080 08", "is past 65535"),
            ("25 01 3d 00 01 ff 02", "utf-8"),
        ] {
            let said = read(&batch(text));
            assert!(said.contains(why), "{text}: {said}");
        }
    }

    #[test]
    fn a_value_the_codec_cannot_write_is_refused() {
        let wire = stream_batch();
        let changed = |text: &str, id: &str, to: Option<Datum>| {
            fn set(value: &mut Datum, id: &str, to: &Option<Datum>) {
                match value {
                    Datum::Record(fields) => {
                        for (field, value) in fields {
                            if field == id {
                                value.clone_from(to);
                            } else if let Some(value) = value {
                                set(value, id, to);
                            }
                        }
                    }
                    Datum::List(items) => items.iter_mut().for_each(|item| set(item, id, to)),
                    Datum::Case(_, value) => set(value, id, to),
                    _ => {}
                }
            }
            let mut value = wire.decode(&batch(text)).unwrap();
            set(&mut value, id, &to);
            wire.encode(&value).expect_err(id)
        };
        let ext = MESSAGES[2];
        for (text, id, to, why) in [
            (
                ext,
                "header_enc",
                Some(Datum::Integer(1)),
                "header.enc is said to be",
            ),
            (
                ext,
                "header_ext_id",
                Some(Datum::Integer(16)),
                "past its 4 bits",
            ),
            (ext, "version", Some(Datum::Integer(256)), "256 is past 255"),
            (ext, "version", None, "no version"),
            (ext, "version", Some(Datum::Bool(true)), "another type"),
            (
                MESSAGES[7],
                "header_r",
                Some(Datum::Integer(1)),
                "another type",
            ),
            (
                ext,
                "cookie",
                Some(Datum::Octets(vec![0; 1025])),
                "1025, past its 1024",
            ),
            (ext, "zid", Some(Datum::Octets(Vec::new())), "fewer octets"),
            (ext, "extensions", Some(Datum::List(Vec::new())), "no entry"),
            (ext, "body", Some(Datum::Text("x".to_string())), "no arm"),
            // The mode of an Interest says what it asks for is there.
            (
                MESSAGES[10],
                "spec",
                None,
                "against header.current, header.future",
            ),
        ] {
            let said = changed(text, id, to);
            assert!(said.contains(why), "{id}: {said}");
        }
        let unknown = Datum::Case("none".to_string(), Box::new(Datum::Record(Vec::new())));
        assert!(changed("04", ARM, Some(unknown)).contains("none is no arm"));
    }

    #[test]
    fn a_catch_all_arm_holds_the_tag_no_arm_names() {
        let path = "codecs/wire/net_ext_entry.scxml";
        let wire = Wire::read(&Source::read(path, "codec").unwrap()).unwrap();
        let octets = [0x4e, 1, 0xbb];
        let value = wire.decode(&octets).unwrap();
        let (alias, other) = arm(&value);
        assert_eq!(alias, OTHER);
        assert_eq!(other.field("header"), Some(&Datum::Integer(0x4e)));
        assert_eq!(wire.encode(&value).as_deref(), Ok(&octets[..]));
    }

    #[test]
    fn a_document_that_says_what_is_not_read_is_refused() {
        let field =
            |more: &str| format!(r#"<sce:field id="a" sce:type="uint8" sce:bit-size="8" {more}/>"#);
        assert!(codec(&field("")).is_ok());
        for (body, why) in [
            (field(r#"sce:scale="2""#), "states scale"),
            (field("").replace("\"8\"", "\"12\""), "the size 12"),
            (field("").replace("uint8", "int8"), "octets of the size 8"),
            ("<sce:other/>".to_string(), "<other>"),
            (
                r#"<sce:embed id="a" type="None"/>"#.to_string(),
                "nothing as None",
            ),
            (
                r#"<sce:flag-inputs><sce:flag-input name="x" width="2"/></sce:flag-inputs>"#
                    .to_string(),
                "more than one bit",
            ),
            (
                r#"<sce:variant tag="header"><sce:arm value="1" type="x"/></sce:variant>"#
                    .to_string(),
                "header is no carrier",
            ),
        ] {
            let said = codec(&body).unwrap_err();
            assert!(said.contains(why), "{body}: {said}");
        }
    }
}
