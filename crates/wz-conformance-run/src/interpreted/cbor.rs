// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The codecs of the test management protocol (`tmp/`), read and written as their documents say:
//! CBOR (RFC 8949) in the deterministic form SCE's encodes have.

use sce_forge_runtime::cbor::{
    read_bool, read_bytes, read_map_len, read_text, read_uint, read_uint_upto, skip, write_bool,
    write_bytes, write_map_head, write_text, write_uint,
};
use sce_forge_runtime::codec::{CodecError, SceCursor, VecSink};

use super::source::{attribute, number, required, Source};
use super::value::{Datum, Field, Record, Type};

#[derive(Debug)]
pub(super) struct Cbor {
    /// The record of the message, and the key of each of its fields in the message's map.
    record: std::sync::Arc<Record>,
    keys: Vec<u64>,
}

impl Cbor {
    pub(super) fn read(source: &Source) -> Result<Self, String> {
        Cbor::load(source).map_err(|why| source.wrong(why))
    }

    fn load(source: &Source) -> Result<Self, String> {
        let (mut fields, mut keys) = (Vec::new(), Vec::new());
        for entry in source.data() {
            // The octets the codec reads from are no entry of it.
            let Some(key) = attribute(entry, "key") else {
                continue;
            };
            let (of, optional) = Type::parse(source, required(entry, "type")?)?;
            if keys
                .last()
                .is_some_and(|last| *last >= number(key).unwrap_or(0))
            {
                return Err("its keys are not in ascending order".to_string());
            }
            keys.push(number(key)?);
            let id = required(entry, "id")?.to_string();
            fields.push(Field { id, of, optional });
        }
        let name = source.name()?.to_string();
        Ok(Cbor {
            record: std::sync::Arc::new(Record { name, fields }),
            keys,
        })
    }

    pub(super) fn name(&self) -> &str {
        &self.record.name
    }

    pub(super) fn record(&self) -> std::sync::Arc<Record> {
        std::sync::Arc::clone(&self.record)
    }

    pub(super) fn decode(&self, octets: &[u8]) -> Result<Datum, String> {
        let mut from = SceCursor::new(octets);
        let keys = &self.keys;
        let value = fields(&self.record, &mut from, |from| {
            let key = read_uint(from)?;
            Ok(keys.iter().position(|held| *held == key))
        });
        let value = value.map_err(|why| format!("{}: {why}", self.name()))?;
        match from.remaining() {
            0 => Ok(value),
            left => Err(format!("{}: {left} octets are left after it", self.name())),
        }
    }

    pub(super) fn encode(&self, value: &Datum) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let fields = self.record.fields.iter().zip(&self.keys);
        let held = held(fields.map(|(field, key)| (field, *key)), value);
        let held = held.map_err(|why| format!("{}: {why}", self.name()))?;
        let Ok(()) = write_map_head(&mut VecSink::new(&mut out), held.len() as u64);
        for (field, key, value) in held {
            let Ok(()) = write_uint(&mut VecSink::new(&mut out), key);
            write(&field.of, value, &mut out)
                .map_err(|why| format!("{}: {}: {why}", self.name(), field.id))?;
        }
        Ok(out)
    }
}

/// The fields of a record that `value` holds, each with what `fields` gives beside it.
fn held<'a, K>(
    fields: impl Iterator<Item = (&'a Field, K)>,
    value: &'a Datum,
) -> Result<Vec<(&'a Field, K, &'a Datum)>, String> {
    let mut out = Vec::new();
    for (field, beside) in fields {
        match value.field(&field.id) {
            Some(held) => out.push((field, beside, held)),
            None if field.optional => {}
            None => return Err(format!("no {}", field.id)),
        }
    }
    Ok(out)
}

fn write(of: &Type, value: &Datum, out: &mut Vec<u8>) -> Result<(), String> {
    let past = |most: usize| format!("it is past the {most} octets of its type");
    let Ok(()) = match (of, value) {
        (Type::Integer(greatest), Datum::Integer(number)) if number <= greatest => {
            write_uint(&mut VecSink::new(out), *number)
        }
        (Type::Bool, Datum::Bool(set)) => write_bool(&mut VecSink::new(out), *set),
        (Type::Text(most), Datum::Text(text)) => {
            if text.len() > *most {
                return Err(past(*most));
            }
            write_text(&mut VecSink::new(out), text)
        }
        (Type::Octets(most), Datum::Octets(octets)) => {
            if octets.len() > *most {
                return Err(past(*most));
            }
            write_bytes(&mut VecSink::new(out), octets)
        }
        (Type::Enum(of), Datum::Variant(name)) => {
            let variant = of.variants.iter().find(|(variant, _)| variant == name);
            let (_, value) = variant.ok_or_else(|| format!("{name} is no variant of it"))?;
            write_uint(&mut VecSink::new(out), *value)
        }
        (Type::Union(of), Datum::Case(variant, value)) => {
            let record = of.case(variant);
            let record = record.ok_or_else(|| format!("{variant} is no case of it"))?;
            let Ok(()) = write_map_head(&mut VecSink::new(out), 1);
            let Ok(()) = write_text(&mut VecSink::new(out), variant);
            return write(&Type::Record(record.clone()), value, out);
        }
        (Type::Record(record), value @ Datum::Record(_)) => {
            let mut held = held(record.fields.iter().map(|field| (field, ())), value)?;
            held.sort_by_key(|(field, ..)| (field.id.len(), field.id.as_str()));
            let Ok(()) = write_map_head(&mut VecSink::new(out), held.len() as u64);
            for (field, (), value) in held {
                let Ok(()) = write_text(&mut VecSink::new(out), &field.id);
                write(&field.of, value, out).map_err(|why| format!("{}: {why}", field.id))?;
            }
            Ok(())
        }
        _ => return Err("holds a value of another type".to_string()),
    };
    Ok(())
}

fn refused(error: CodecError) -> String {
    format!("{error:?}")
}

/// The fields of the map of `record`, whose keys `key` reads: the field a key names, or none for
/// one it does not know, whose value is stepped over.
fn fields(
    record: &Record,
    from: &mut SceCursor<'_>,
    key: impl Fn(&mut SceCursor<'_>) -> Result<Option<usize>, CodecError>,
) -> Result<Datum, String> {
    let mut found: Vec<Option<Datum>> = record.fields.iter().map(|_| None).collect();
    for _ in 0..read_map_len(from).map_err(refused)? {
        let Some(at) = key(from).map_err(refused)? else {
            skip(from).map_err(refused)?;
            continue;
        };
        let field = &record.fields[at];
        let value = read(&field.of, from).map_err(|why| format!("{}: {why}", field.id))?;
        if found[at].replace(value).is_some() {
            return Err(format!("{} is there twice", field.id));
        }
    }
    let held = record.fields.iter().zip(found).map(|(field, value)| {
        if value.is_none() && !field.optional {
            return Err(format!("no {}", field.id));
        }
        Ok((field.id.clone(), value))
    });
    Ok(Datum::Record(held.collect::<Result<_, _>>()?))
}

fn read(of: &Type, from: &mut SceCursor<'_>) -> Result<Datum, String> {
    match of {
        Type::Integer(greatest) => read_uint_upto(from, *greatest).map(Datum::Integer),
        Type::Bool => read_bool(from).map(Datum::Bool),
        Type::Text(most) => read_text(from, Some(*most)).map(|text| Datum::Text(text.to_string())),
        Type::Octets(most) => {
            read_bytes(from, Some(*most)).map(|octets| Datum::Octets(octets.to_vec()))
        }
        Type::Enum(of) => {
            let value = read_uint(from).map_err(refused)?;
            let variant = of.variants.iter().find(|(_, held)| *held == value);
            let (name, _) = variant.ok_or_else(|| format!("{value} is no variant of it"))?;
            Ok(Datum::Variant(name.clone()))
        }
        Type::Union(of) => {
            if read_map_len(from).map_err(refused)? != 1 {
                return Err("a union of not one case".to_string());
            }
            let variant = read_text(from, None).map_err(refused)?.to_string();
            let record = of.case(&variant);
            let record = record.ok_or_else(|| format!("{variant} is no case of it"))?;
            let value = read(&Type::Record(record.clone()), from);
            return value.map(|value| Datum::Case(variant, Box::new(value)));
        }
        Type::Record(record) => {
            return fields(record, from, |from| {
                let id = read_text(from, None)?;
                Ok(record.fields.iter().position(|field| field.id == id))
            });
        }
        Type::List(..) => return Err("a list is not read".to_string()),
    }
    .map_err(refused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upper() -> Cbor {
        Cbor::read(&Source::read("tmp/tmp_upper.scxml", "codec").unwrap()).unwrap()
    }

    /// The octets of a text of fewer than 24 bytes.
    fn text(text: &str) -> Vec<u8> {
        let mut octets = vec![0x60 | u8::try_from(text.len()).unwrap()];
        octets.extend(text.bytes());
        octets
    }

    /// A message of the upper tester: the map of the one key 0, the union of the one variant, and
    /// the record's map of `count` fields.
    fn said(variant: &str, count: u8, fields: &[Vec<u8>]) -> Vec<u8> {
        let mut octets = vec![0xa1, 0x00, 0xa1];
        octets.extend(text(variant));
        octets.push(0xa0 | count);
        octets.extend(fields.concat());
        octets
    }

    fn confirm() -> Vec<u8> {
        let fields = [
            text("answer"),
            vec![0x42, 1, 2],
            text("handle"),
            vec![0x18, 200],
            text("result"),
            vec![5],
            text("sequence_number"),
            vec![1],
        ];
        said("confirm", 4, &fields)
    }

    #[test]
    fn a_message_is_read_and_written_in_one_form() {
        let codec = upper();
        assert_eq!(codec.name(), "tmp_upper");
        let value = codec.decode(&confirm()).unwrap();
        let Some(Datum::Case(variant, record)) = value.field("pdu") else {
            panic!("a message: {value:?}");
        };
        assert_eq!(variant, "confirm");
        assert_eq!(
            record.field("result"),
            Some(&Datum::Variant("failed".to_string()))
        );
        assert_eq!(record.field("handle"), Some(&Datum::Integer(200)));
        assert_eq!(record.field("answer"), Some(&Datum::Octets(vec![1, 2])));
        assert_eq!(record.field("detail"), None);
        assert_eq!(codec.encode(&value).as_deref(), Ok(&confirm()[..]));
    }

    #[test]
    fn a_field_no_document_names_is_stepped_over() {
        let fields = [
            text("later"),
            vec![0x82, 0x01, 0x61, 0x78],
            text("result"),
            vec![0],
            text("sequence_number"),
            vec![1],
        ];
        let value = upper().decode(&said("confirm", 3, &fields)).unwrap();
        let Some(Datum::Case(_, record)) = value.field("pdu") else {
            panic!("a message");
        };
        assert_eq!(
            record.field("result"),
            Some(&Datum::Variant("ok".to_string()))
        );
        assert_eq!(record.field("later"), None);
    }

    #[test]
    fn octets_that_are_no_message_are_refused() {
        let (result, number) = (text("result"), text("sequence_number"));
        let codec = upper();
        for (octets, why) in [
            (vec![0xa0], "no pdu"),
            (vec![0xa1], "NeedMoreBytes"),
            (vec![0xa1, 0x00, 0xa0], "not one case"),
            (said("other", 0, &[]), "other is no case"),
            (
                said("confirm", 1, &[result.clone(), vec![0]]),
                "no sequence_number",
            ),
            (
                said(
                    "confirm",
                    2,
                    &[result.clone(), vec![0], result.clone(), vec![0]],
                ),
                "result is there twice",
            ),
            (
                said("confirm", 2, &[result.clone(), vec![0x17], number, vec![1]]),
                "23 is no variant",
            ),
            (said("confirm", 1, &[result, vec![0x61, 0x78]]), "result:"),
            ([confirm(), vec![0]].concat(), "1 octets are left"),
        ] {
            let refused = codec.decode(&octets).unwrap_err();
            assert!(refused.contains(why), "{why}: {refused}");
        }
    }

    #[test]
    fn a_value_past_its_type_is_not_written() {
        let codec = upper();
        let refused = |id: &str, to: Option<Datum>| {
            let mut value = codec.decode(&confirm()).unwrap();
            let Datum::Record(message) = &mut value else {
                panic!("a record");
            };
            let Some(Datum::Case(_, record)) = &mut message[0].1 else {
                panic!("a message");
            };
            let Datum::Record(fields) = &mut **record else {
                panic!("a record");
            };
            fields.iter_mut().find(|(field, _)| field == id).unwrap().1 = to;
            codec.encode(&value).expect_err(id)
        };
        for (id, to, why) in [
            ("sequence_number", None, "no sequence_number"),
            (
                "result",
                Some(Datum::Variant("x".to_string())),
                "x is no variant",
            ),
            ("result", Some(Datum::Integer(1)), "another type"),
            (
                "detail",
                Some(Datum::Text("x".repeat(256))),
                "past the 255 octets",
            ),
            (
                "answer",
                Some(Datum::Octets(vec![0; 4097])),
                "past the 4096 octets",
            ),
        ] {
            let said = refused(id, to);
            assert!(said.contains(why), "{id}: {said}");
        }
    }

    #[test]
    fn the_keys_of_a_message_ascend() {
        let body = r#"<data id="a" sce:type="uint8" sce:key="1"/>
                      <data id="b" sce:type="uint8" sce:key="0"/>"#;
        let source = super::super::source::tests::written("tmp", "codec", "", body);
        assert!(Cbor::read(&source).unwrap_err().contains("ascending"));
    }
}
