// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A value of a message and the type its document gives it.

use std::any::Any;
use std::sync::Arc;

use sce_rust_runtime::json::Value;
use sce_rust_runtime::test::{canonical, Message, TestValue};

use super::source::{elements, is, number, octets, required, Source};

/// A value of one of the profile's types.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Datum {
    Integer(u64),
    Bool(bool),
    Text(String),
    Octets(Vec<u8>),
    /// A variant of an enum, by its declared name.
    Variant(String),
    List(Vec<Datum>),
    /// Every field of the record, an absent one as none.
    Record(Vec<(String, Option<Datum>)>),
    /// The case of a union, by its variant, and its record.
    Case(String, Box<Datum>),
}

impl Datum {
    /// The form the test log gives it.
    pub(super) fn canonical(&self) -> Value {
        match self {
            Datum::Integer(number) => canonical::integer(*number),
            Datum::Bool(held) => canonical::boolean(*held),
            Datum::Text(text) => canonical::text(text),
            Datum::Octets(octets) => canonical::bytes(octets),
            Datum::Variant(name) => canonical::enumerated(name),
            Datum::List(items) => canonical::list(items.iter().map(Datum::canonical)),
            Datum::Record(fields) => canonical::record(
                fields
                    .iter()
                    .map(|(id, held)| (id.as_str(), held.as_ref().map(Datum::canonical))),
            ),
            Datum::Case(variant, record) => {
                canonical::union_case(variant, Some(record.canonical()))
            }
        }
    }

    /// The field `id` of a record, where it is there.
    pub(super) fn field(&self, id: &str) -> Option<&Datum> {
        let Datum::Record(fields) = self else {
            return None;
        };
        let (_, held) = fields.iter().find(|(field, _)| field == id)?;
        held.as_ref()
    }
}

/// The value of a message, and the record it is of.
struct Held {
    record: String,
    value: Datum,
}

impl TestValue for Held {
    fn as_any(&self) -> &dyn Any {
        &self.value
    }

    fn type_name(&self) -> &str {
        &self.record
    }

    fn canonical(&self) -> Value {
        self.value.canonical()
    }
}

/// The message of the record `record` that holds `value`.
pub(super) fn message(record: &str, value: Datum) -> Message {
    Message {
        event: record.to_string(),
        value: Arc::new(Held {
            record: record.to_string(),
            value,
        }),
    }
}

/// The type of a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Type {
    /// An unsigned integer up to this one.
    Integer(u64),
    Bool,
    /// A text of at most this many bytes.
    Text(usize),
    Octets(usize),
    Enum(Arc<Enum>),
    List(Arc<Type>, usize),
    Record(Arc<Record>),
    Union(Arc<Union>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Enum {
    pub(super) name: String,
    /// Whether it is the tag of a codec's variant, which no document declares.
    pub(super) is_derived: bool,
    pub(super) variants: Vec<(String, u64)>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Record {
    pub(super) name: String,
    pub(super) fields: Vec<Field>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Field {
    pub(super) id: String,
    pub(super) of: Type,
    pub(super) optional: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Union {
    /// The name its tag is read by, and the tags.
    pub(super) tag: String,
    pub(super) tags: Arc<Enum>,
    /// The record of each case, by its variant; one of no field for a case that holds none.
    pub(super) cases: Vec<(String, Arc<Record>)>,
}

impl Record {
    pub(super) fn field(&self, id: &str) -> Option<&Field> {
        self.fields.iter().find(|field| field.id == id)
    }
}

impl Union {
    pub(super) fn case(&self, variant: &str) -> Option<&Arc<Record>> {
        let (_, record) = self.cases.iter().find(|(name, _)| name == variant)?;
        Some(record)
    }
}

/// The greatest number the unsigned integer type `name` holds.
pub(super) fn greatest(name: &str) -> Option<u64> {
    match name {
        "uint8" => Some(u64::from(u8::MAX)),
        "uint16" => Some(u64::from(u16::MAX)),
        "uint32" => Some(u64::from(u32::MAX)),
        "uint64" => Some(u64::MAX),
        _ => None,
    }
}

impl Type {
    /// The type `text` writes in the type grammar, a name in it being an import of `source`; and
    /// whether the value may be absent.
    pub(super) fn parse(source: &Source, text: &str) -> Result<(Type, bool), String> {
        if let Some(inner) = text
            .strip_prefix("optional<")
            .and_then(|rest| rest.strip_suffix('>'))
        {
            return Ok((Type::parse(source, inner)?.0, true));
        }
        let bounded = |of: &str| -> Option<Result<usize, String>> {
            let digits = text
                .strip_prefix(of)?
                .strip_prefix('[')?
                .strip_suffix(']')?;
            Some(number(digits).map(|bound| bound as usize))
        };
        let of = if let Some(greatest) = greatest(text) {
            Type::Integer(greatest)
        } else if text == "bool" {
            Type::Bool
        } else if let Some(bound) = bounded("string") {
            Type::Text(bound?)
        } else if let Some(bound) = bounded("bytes") {
            Type::Octets(bound?)
        } else if let Some(alias) = text.strip_prefix("enum:") {
            Type::Enum(Arc::new(Enum::read(&source.imported(alias, "enum")?)?))
        } else if let Some(alias) = text.strip_prefix("union:") {
            Type::Union(Arc::new(Union::read(&source.imported(alias, "union")?)?))
        } else if let Some(alias) = text.strip_prefix("record:") {
            let schema = source.imported(alias, "event-schema")?;
            Type::Record(Arc::new(Record::read(&schema)?))
        } else {
            return Err(source.wrong(format!("{text} is no type this reads")));
        };
        Ok((of, false))
    }

    /// The derived tags of the unions a value of this type holds at any depth, each once.
    pub(super) fn tags(&self) -> Vec<Arc<Enum>> {
        let mut tags = Vec::new();
        self.gather(&mut tags);
        tags
    }

    fn gather(&self, tags: &mut Vec<Arc<Enum>>) {
        match self {
            Type::List(of, _) => of.gather(tags),
            Type::Record(record) => {
                for field in &record.fields {
                    field.of.gather(tags);
                }
            }
            Type::Union(union) => {
                if union.tags.is_derived && !tags.contains(&union.tags) {
                    tags.push(union.tags.clone());
                }
                for (_, record) in &union.cases {
                    Type::Record(record.clone()).gather(tags);
                }
            }
            _ => {}
        }
    }

    /// The value the attribute `text` of a matcher or a variable writes in this type.
    pub(super) fn literal(&self, text: &str) -> Result<Datum, String> {
        let past = |bound: usize| format!("{text:?} is past the {bound} its type holds");
        match self {
            Type::Integer(greatest) => match text.parse() {
                Ok(number) if number <= *greatest => Ok(Datum::Integer(number)),
                _ => Err(format!("{text:?} is no integer of its type")),
            },
            Type::Bool => match text {
                "true" => Ok(Datum::Bool(true)),
                "false" => Ok(Datum::Bool(false)),
                _ => Err(format!("{text:?} is no truth value")),
            },
            Type::Text(bound) if text.len() > *bound => Err(past(*bound)),
            Type::Text(_) => Ok(Datum::Text(text.to_string())),
            Type::Octets(bound) => match octets(text)? {
                octets if octets.len() > *bound => Err(past(*bound)),
                octets => Ok(Datum::Octets(octets)),
            },
            Type::Enum(of) if of.variants.iter().any(|(name, _)| name == text) => {
                Ok(Datum::Variant(text.to_string()))
            }
            Type::Enum(_) => Err(format!("{text:?} is no variant of its enum")),
            Type::List(..) | Type::Record(_) | Type::Union(_) => {
                Err(format!("{text:?} is written where no scalar stands"))
            }
        }
    }
}

impl Enum {
    pub(super) fn read(source: &Source) -> Result<Self, String> {
        let variants = source
            .data()
            .flat_map(elements)
            .filter(|node| is(*node, "variant"));
        let variants = variants.map(|node| {
            let value = number(required(node, "value")?)?;
            Ok((required(node, "name")?.to_string(), value))
        });
        Ok(Enum {
            name: source.name()?.to_string(),
            is_derived: false,
            variants: variants
                .collect::<Result<_, String>>()
                .map_err(|e| source.wrong(e))?,
        })
    }
}

impl Union {
    fn read(source: &Source) -> Result<Self, String> {
        let tag = source.data().next();
        let tag = tag.ok_or_else(|| source.wrong("is a union of no tag"))?;
        let (Type::Enum(tags), false) = Type::parse(source, required(tag, "type")?)? else {
            return Err(source.wrong("has a tag of no enum"));
        };
        let cases = source
            .data()
            .flat_map(elements)
            .filter(|node| is(*node, "case"));
        let cases = cases.map(|node| {
            let variant = required(node, "variant")?;
            let record = source.imported(required(node, "record")?, "event-schema")?;
            Ok((variant.to_string(), Arc::new(Record::read(&record)?)))
        });
        Ok(Union {
            tag: required(tag, "id")?.to_string(),
            tags,
            cases: cases
                .collect::<Result<_, String>>()
                .map_err(|e| source.wrong(e))?,
        })
    }
}

impl Record {
    pub(super) fn read(source: &Source) -> Result<Self, String> {
        let fields = source.data().map(|node| {
            let (of, optional) = Type::parse(source, required(node, "type")?)?;
            let id = required(node, "id")?.to_string();
            Ok(Field { id, of, optional })
        });
        Ok(Record {
            name: source.name()?.to_string(),
            fields: fields
                .collect::<Result<_, String>>()
                .map_err(|e| source.wrong(e))?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::source::tests::written;
    use super::*;

    fn text(value: &Datum) -> String {
        sce_rust_runtime::json::write(&value.canonical())
    }

    #[test]
    fn a_value_has_the_canonical_form_of_the_log() {
        let record = Datum::Record(vec![
            ("a".to_string(), Some(Datum::Integer(u64::MAX))),
            ("b".to_string(), None),
            ("c".to_string(), Some(Datum::Octets(vec![0xab, 1]))),
            ("d".to_string(), Some(Datum::Bool(true))),
        ]);
        let value = Datum::Case("x".to_string(), Box::new(record.clone()));
        let list = Datum::List(vec![value, Datum::Variant("ok".to_string())]);
        let written = text(&list);
        for part in ["18446744073709551615", "AB01", "\"x\"", "ok", "true"] {
            assert!(written.contains(part), "{part} in {written}");
        }
        assert!(!written.contains("\"b\""), "{written}");
        assert_eq!(record.field("a"), Some(&Datum::Integer(u64::MAX)));
        assert_eq!((record.field("b"), record.field("z")), (None, None));
        assert_eq!(list.field("a"), None);
        let message = message("stream_batch", list.clone());
        assert_eq!(message.type_name(), "stream_batch");
        assert_eq!(message.value_as::<Datum>(), Some(&list));
    }

    #[test]
    fn a_type_reads_the_text_of_its_values_and_no_other() {
        let source = written("ats", "event-schema", "", "");
        let of = |text: &str| Type::parse(&source, text).unwrap();
        assert_eq!(of("optional<uint8>"), (Type::Integer(255), true));
        assert_eq!(
            of("string[4]").0.literal("abcd").unwrap(),
            Datum::Text("abcd".to_string())
        );
        assert_eq!(
            of("bytes[2]").0.literal("0102").unwrap(),
            Datum::Octets(vec![1, 2])
        );
        assert_eq!(
            of("uint64").0.literal("18446744073709551615").unwrap(),
            Datum::Integer(u64::MAX)
        );
        for (kind, wrong) in [
            ("uint8", "256"),
            ("uint8", "-1"),
            ("bool", "1"),
            ("string[4]", "abcde"),
            ("bytes[2]", "010203"),
            ("bytes[2]", "0"),
        ] {
            assert!(of(kind).0.literal(wrong).is_err(), "{kind} {wrong}");
        }
        for unknown in ["int8", "string", "bytes[x]", "enum:None"] {
            assert!(Type::parse(&source, unknown).is_err(), "{unknown}");
        }
    }

    #[test]
    fn an_enum_a_union_and_a_record_are_read_from_their_documents() {
        let body = r#"
            <sce:import kind="enum" src="tmp_result.scxml" as="Result"/>
            <sce:import kind="union" src="tmp_upper_message.scxml" as="Upper"/>
            <sce:import kind="event-schema" src="tmp_msg_confirm.scxml" as="Confirm"/>"#;
        let source = written("tmp", "event-schema", "", body);
        let (result, _) = Type::parse(&source, "enum:Result").unwrap();
        assert_eq!(result.literal("ok"), Ok(Datum::Variant("ok".to_string())));
        assert!(result.literal("fine").is_err());
        let (Type::Union(upper), _) = Type::parse(&source, "union:Upper").unwrap() else {
            panic!("a union");
        };
        let (Type::Record(confirm), _) = Type::parse(&source, "record:Confirm").unwrap() else {
            panic!("a record");
        };
        assert_eq!(upper.case("confirm"), Some(&confirm));
        assert_eq!(upper.case("none"), None);
        assert_eq!(
            (&*upper.tag, &*upper.tags.name),
            ("kind", "tmp_upper_message_kind")
        );
        assert!(Type::Union(upper.clone()).tags().is_empty());
        let handle = confirm.field("handle").unwrap();
        assert_eq!(
            (&handle.of, handle.optional),
            (&Type::Integer(u64::MAX), true)
        );
        assert!(Type::Record(confirm).literal("x").is_err());
    }
}
