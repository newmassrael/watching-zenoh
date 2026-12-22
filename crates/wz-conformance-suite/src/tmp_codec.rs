// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The SCE codec documents of the test management protocol, generated from the files that define
//! it.
//!
//! The protocol is defined once, by `tmp.toml` (its messages, results, procedures and bounds),
//! `asp.toml` (the primitives a command and an indication carry) and `pics.toml` (the answers a
//! hello-reply carries). Every codec of it, both executors' and every upper tester's, is generated
//! by SCE from the documents in `conformance/suite/tmp/`, and those documents are generated here
//! from the three files, so the encoding has one definition: the crate's tests hold the committed
//! documents to [`documents()`] byte for byte.
//!
//! The shape is what SCE's CBOR codec writes (its format 2): a codec is one map of fixed keys, a
//! record a map keyed by its fields' names, and a union a map of one entry keyed by its case. So
//! each direction of the protocol is one codec whose key 0 holds the union of the messages that
//! direction sends, each message a record, and a command or an indication holds the union of the
//! primitives, each case the record of the primitive's parameters. The bound of a whole message,
//! which the stream framing reads a length against, is the largest encoding of the two codecs
//! ([`largest_message()`]), and `tmp.toml` states it so that a reader sees it where the other bounds
//! are.

use std::collections::BTreeMap;

use crate::names::{module_parameter, protocol_name};
use crate::structure::{FieldType, Parameter, ParameterType, PrimitiveKind, Side, Structure};
use crate::{AnswerKind, Suite};

/// The directory of the documents, from the checkout's root.
pub const DIRECTORY: &str = "conformance/suite/tmp";

/// One generated document: its file is `<stem>.scxml` in [`DIRECTORY`], and its stem is the name of
/// every unit SCE makes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub stem: String,
    pub text: String,
}

/// The type of a field of a record.
#[derive(Debug, Clone)]
enum Ty {
    U64,
    I64,
    Bool,
    Text(u64),
    Bytes(u64),
    Enum(String),
    Record(String),
    Union(String),
}

#[derive(Debug, Clone)]
struct Field {
    id: String,
    ty: Ty,
    optional: bool,
}

#[derive(Debug, Clone)]
struct Case {
    variant: String,
    number: u64,
    record: Option<String>,
}

#[derive(Debug, Clone)]
enum Def {
    Enum { variants: Vec<(String, u64)> },
    Record { fields: Vec<Field> },
    Union { tag: String, cases: Vec<Case> },
    Cbor { union: String },
    Frame { max: u64 },
}

/// The documents in the order they are made, each with the sentence that says what it is.
struct Model {
    order: Vec<(String, String)>,
    defs: BTreeMap<String, Def>,
}

impl Model {
    fn add(&mut self, stem: String, what: String, def: Def) -> Result<(), String> {
        if self.defs.insert(stem.clone(), def).is_some() {
            return Err(format!("the document {stem} is made twice"));
        }
        self.order.push((stem, what));
        Ok(())
    }

    fn def(&self, stem: &str) -> &Def {
        &self.defs[stem]
    }

    /// The records, unions and enums a field of this type names.
    fn names(ty: &Ty) -> Option<&str> {
        match ty {
            Ty::Enum(s) | Ty::Record(s) | Ty::Union(s) => Some(s),
            _ => None,
        }
    }
}

/// The length of a CBOR head that carries `n` in its shortest form (RFC 8949 section 4.2.1).
fn head(n: u64) -> u64 {
    match n {
        0..=23 => 1,
        24..=0xff => 2,
        0x100..=0xffff => 3,
        0x1_0000..=0xffff_ffff => 5,
        _ => 9,
    }
}

fn len(text: &str) -> u64 {
    text.len() as u64
}

impl Model {
    /// The largest encoding of a value of `ty`: every number at the longest head its type
    /// takes, every text and byte string at its bound, every optional field present.
    fn size(&self, ty: &Ty) -> u64 {
        match ty {
            Ty::U64 | Ty::I64 => 9,
            Ty::Bool => 1,
            Ty::Text(n) | Ty::Bytes(n) => head(*n) + n,
            Ty::Enum(stem) => match self.def(stem) {
                Def::Enum { variants } => head(variants.iter().map(|v| v.1).max().unwrap_or(0)),
                _ => unreachable!("an enum type names an enum"),
            },
            Ty::Record(stem) => self.record_size(stem),
            Ty::Union(stem) => self.union_size(stem),
        }
    }

    fn record_size(&self, stem: &str) -> u64 {
        match self.def(stem) {
            Def::Record { fields } => {
                head(fields.len() as u64)
                    + fields
                        .iter()
                        .map(|f| head(len(&f.id)) + len(&f.id) + self.size(&f.ty))
                        .sum::<u64>()
            }
            _ => unreachable!("a record type names a record"),
        }
    }

    fn union_size(&self, stem: &str) -> u64 {
        match self.def(stem) {
            // A map of one entry, keyed by the case's name; a case of no record holds the empty map.
            Def::Union { cases, .. } => {
                1 + cases
                    .iter()
                    .map(|c| {
                        head(len(&c.variant))
                            + len(&c.variant)
                            + c.record.as_deref().map_or(1, |r| self.record_size(r))
                    })
                    .max()
                    .unwrap_or(0)
            }
            _ => unreachable!("a union type names a union"),
        }
    }

    /// The largest encoding of a codec's map: its head, key 0 and the union under it.
    fn codec_size(&self, union: &str) -> u64 {
        1 + 1 + self.union_size(union)
    }

    /// Whether a value of `ty` can hold a byte string, which every backend but one holds in a
    /// type with no bound, so that a codec reaching one declares that its encode may refuse.
    fn reaches_bytes(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Bytes(_) => true,
            Ty::Record(stem) => match self.def(stem) {
                Def::Record { fields } => fields.iter().any(|f| self.reaches_bytes(&f.ty)),
                _ => false,
            },
            Ty::Union(stem) => match self.def(stem) {
                Def::Union { cases, .. } => cases.iter().any(|c| {
                    c.record
                        .as_ref()
                        .is_some_and(|r| self.reaches_bytes(&Ty::Record(r.clone())))
                }),
                _ => false,
            },
            _ => false,
        }
    }
}

fn parameter_type(structure: &Structure, record: &str, p: &Parameter) -> Ty {
    let limits = &structure.tmp.limits;
    match p.kind {
        ParameterType::Uint | ParameterType::Handle | ParameterType::Duration => Ty::U64,
        ParameterType::Int => Ty::I64,
        ParameterType::Bool => Ty::Bool,
        ParameterType::Text => Ty::Text(limits.text),
        ParameterType::Keyexpr => Ty::Text(limits.keyexpr),
        ParameterType::Bytes => Ty::Bytes(limits.bytes),
        ParameterType::Enum => Ty::Enum(format!("{record}_{}", protocol_name(&p.name))),
    }
}

/// The record of a primitive's or a procedure's parameters, with an enum of each enum
/// parameter's values; none for no parameter.
fn parameter_record(
    model: &mut Model,
    structure: &Structure,
    record: String,
    what: String,
    owner: &str,
    parameters: &[Parameter],
) -> Result<Option<String>, String> {
    if parameters.is_empty() {
        return Ok(None);
    }
    for p in parameters.iter().filter(|p| p.kind == ParameterType::Enum) {
        let variants = p
            .values
            .iter()
            .zip(0u64..)
            .map(|(v, n)| (protocol_name(v), n))
            .collect();
        model.add(
            format!("{record}_{}", protocol_name(&p.name)),
            format!(
                "The values of the parameter {} of {owner}, numbered from 0 in their order.",
                p.name
            ),
            Def::Enum { variants },
        )?;
    }
    let fields = parameters
        .iter()
        .map(|p| Field {
            id: protocol_name(&p.name),
            ty: parameter_type(structure, &record, p),
            optional: p.optional,
        })
        .collect();
    model.add(record.clone(), what, Def::Record { fields })?;
    Ok(Some(record))
}

/// A union and the enum of its cases, which numbers each case.
fn add_union(
    model: &mut Model,
    stem: &str,
    what: String,
    tag_what: String,
    cases: Vec<Case>,
) -> Result<(), String> {
    // SCE's record view writes the tag beside the case's fields, so a field under the tag's key
    // would be written twice in one object (SCE ADR 0092, item 1.1).
    for c in &cases {
        let Some(record) = &c.record else { continue };
        if let Some(Def::Record { fields }) = model.defs.get(record) {
            if fields.iter().any(|f| f.id == TAG_KEY) {
                return Err(format!(
                    "the union {stem}, case {}: the record {record} declares the field {TAG_KEY}, the key the union's tag is written under",
                    c.variant
                ));
            }
        }
    }
    let tag = format!("{stem}_kind");
    let variants = cases
        .iter()
        .map(|c| (c.variant.clone(), c.number))
        .collect();
    model.add(tag.clone(), tag_what, Def::Enum { variants })?;
    model.add(stem.to_string(), what, Def::Union { tag, cases })
}

fn field_type(structure: &Structure, kind: FieldType) -> Ty {
    let limits = &structure.tmp.limits;
    match kind {
        FieldType::Uint => Ty::U64,
        FieldType::Int => Ty::I64,
        FieldType::Bool => Ty::Bool,
        FieldType::Text => Ty::Text(limits.text),
        FieldType::Bytes => Ty::Bytes(limits.bytes),
        FieldType::Result => Ty::Enum(RESULT.to_string()),
        FieldType::Pics => Ty::Record(PICS.to_string()),
        FieldType::Request => Ty::Union(REQUEST.to_string()),
        FieldType::Indication => Ty::Union(REPORT.to_string()),
        FieldType::Procedure => Ty::Union(COMPOUND.to_string()),
    }
}

/// The key a union's tag is written under in SCE's record view, the one every union of SCE's own
/// documents uses; no case's record may declare a field of this name.
const TAG_KEY: &str = "kind";

const RESULT: &str = "tmp_result";
const PICS: &str = "tmp_pics";
const REQUEST: &str = "tmp_request";
const REPORT: &str = "tmp_report";
const COMPOUND: &str = "tmp_compound";
const FRAME: &str = "tmp_stream_frame";

fn model(suite: &Suite, structure: &Structure) -> Result<Model, String> {
    let mut model = Model {
        order: Vec::new(),
        defs: BTreeMap::new(),
    };
    let tmp = &structure.tmp;
    model.add(
        RESULT.to_string(),
        "The results of the test management protocol (tmp.toml), by their codes.".to_string(),
        Def::Enum {
            variants: tmp
                .results
                .iter()
                .map(|r| (protocol_name(&r.name), r.code))
                .collect(),
        },
    )?;
    model.add(
        PICS.to_string(),
        "The PICS answers of a hello-reply: one optional field per item of pics.toml.".to_string(),
        Def::Record {
            fields: suite
                .pics
                .items
                .iter()
                .map(|item| Field {
                    id: module_parameter(&item.id),
                    ty: match item.answer {
                        AnswerKind::Support => Ty::Bool,
                        AnswerKind::Value => Ty::U64,
                    },
                    optional: true,
                })
                .collect(),
        },
    )?;
    for (kind, word, prefix, stem) in [
        (PrimitiveKind::Request, "request", "tmp_req", REQUEST),
        (PrimitiveKind::Indication, "indication", "tmp_ind", REPORT),
    ] {
        let mut cases = Vec::new();
        for p in structure.asp.primitives.iter().filter(|p| p.kind == kind) {
            let record = format!("{prefix}_{}", protocol_name(&p.id.to_ascii_lowercase()));
            let record = parameter_record(
                &mut model,
                structure,
                record,
                format!(
                    "The parameters of the {word} primitive {} (asp.toml).",
                    p.id
                ),
                &format!("{} (asp.toml)", p.id),
                &p.parameters,
            )?;
            cases.push(Case {
                variant: module_parameter(&p.id),
                number: p.code,
                record,
            });
        }
        add_union(
            &mut model,
            stem,
            format!("The {word} primitives of asp.toml, one case each, numbered by their codes."),
            format!("The cases of {stem}: the {word} primitives' codes."),
            cases,
        )?;
    }
    let mut cases = Vec::new();
    for p in &tmp.procedures {
        let record = parameter_record(
            &mut model,
            structure,
            format!("tmp_proc_{}", protocol_name(&p.name)),
            format!(
                "The parameters of the compound procedure {} (tmp.toml).",
                p.name
            ),
            &format!("the procedure {} (tmp.toml)", p.name),
            &p.parameters,
        )?;
        cases.push(Case {
            variant: protocol_name(&p.name),
            number: p.code,
            record,
        });
    }
    add_union(
        &mut model,
        COMPOUND,
        "The compound procedures of tmp.toml, one case each, numbered by their codes.".to_string(),
        format!("The cases of {COMPOUND}: the procedures' codes."),
        cases,
    )?;
    let mut largest = 0;
    for (side, word) in [(Side::Lower, "lower"), (Side::Upper, "upper")] {
        let mut cases = Vec::new();
        for m in tmp.messages.iter().filter(|m| m.from == side) {
            let mut record = None;
            if !m.fields.is_empty() {
                let stem = format!("tmp_msg_{}", protocol_name(&m.name));
                let fields = m
                    .fields
                    .iter()
                    .map(|f| Field {
                        id: protocol_name(&f.name),
                        ty: field_type(structure, f.kind),
                        optional: f.optional,
                    })
                    .collect();
                model.add(
                    stem.clone(),
                    format!(
                        "The fields of the message {} of the test management protocol (tmp.toml).",
                        m.name
                    ),
                    Def::Record { fields },
                )?;
                record = Some(stem);
            }
            cases.push(Case {
                variant: protocol_name(&m.name),
                number: m.kind,
                record,
            });
        }
        let message = format!("tmp_{word}_message");
        add_union(
            &mut model,
            &message,
            format!(
                "The messages the {word} tester sends (tmp.toml), one case each, numbered by their kinds."
            ),
            format!("The cases of {message}: the messages' kinds."),
            cases,
        )?;
        largest = largest.max(model.codec_size(&message));
        model.add(
            format!("tmp_{word}"),
            format!("What the {word} tester sends: one CBOR map whose key 0 holds the message."),
            Def::Cbor { union: message },
        )?;
    }
    model.add(
        FRAME.to_string(),
        "A message on a stream link: its length, 32 bits big-endian, then the message.".to_string(),
        Def::Frame { max: largest },
    )?;
    Ok(model)
}

/// The largest encoding of a message of either direction, which is the bound of a stream frame's
/// body and what `tmp.toml` must state as `limits.message`.
pub fn largest_message(suite: &Suite, structure: &Structure) -> Result<u64, String> {
    let model = model(suite, structure)?;
    match model.def(FRAME) {
        Def::Frame { max } => Ok(*max),
        _ => unreachable!("the frame is a frame"),
    }
}

/// The name of an import of `stem`: the stem's words, each capitalised.
fn alias(stem: &str) -> String {
    stem.split('_')
        .map(|w| {
            let mut chars = w.chars();
            chars.next().map_or_else(String::new, |c| {
                c.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

fn type_text(ty: &Ty) -> String {
    match ty {
        Ty::U64 => "uint64".to_string(),
        Ty::I64 => "int64".to_string(),
        Ty::Bool => "bool".to_string(),
        Ty::Text(n) => format!("string[{n}]"),
        Ty::Bytes(n) => format!("bytes[{n}]"),
        Ty::Enum(s) => format!("enum:{}", alias(s)),
        Ty::Record(s) => format!("record:{}", alias(s)),
        Ty::Union(s) => format!("union:{}", alias(s)),
    }
}

fn kind_word(def: &Def) -> &'static str {
    match def {
        Def::Enum { .. } => "enum",
        Def::Record { .. } => "event-schema",
        Def::Union { .. } => "union",
        Def::Cbor { .. } | Def::Frame { .. } => "codec",
    }
}

fn underlying(max: u64) -> &'static str {
    match max {
        0..=0xff => "uint8",
        0x100..=0xffff => "uint16",
        0x1_0000..=0xffff_ffff => "uint32",
        _ => "uint64",
    }
}

fn render(model: &Model, stem: &str, what: &str) -> String {
    let mut s = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!--\n  \
         SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n  \
         SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n\
         -->\n",
    );
    s += &format!(
        "<!--\n  {what}\n  Generated by crates/wz-conformance-suite (src/tmp_codec.rs) from\n  \
         conformance/suite/tmp.toml, asp.toml and pics.toml; do not edit.\n-->\n"
    );
    s += "<scxml xmlns=\"http://www.w3.org/2005/07/scxml\"\n       \
          xmlns:sce=\"http://sce.dev/ext\"\n       version=\"1.0\"\n";
    let imports = |stems: Vec<&str>| {
        let mut seen: Vec<&str> = Vec::new();
        for x in stems {
            if !seen.contains(&x) {
                seen.push(x);
            }
        }
        seen.iter()
            .map(|x| {
                format!(
                    "  <sce:import kind=\"{}\" src=\"{x}.scxml\" as=\"{}\"/>\n",
                    kind_word(model.def(x)),
                    alias(x)
                )
            })
            .collect::<String>()
    };
    match model.def(stem) {
        Def::Enum { variants } => {
            let max = variants.iter().map(|v| v.1).max().unwrap_or(0);
            s += &format!(
                "       sce:kind=\"enum\"\n       name=\"{stem}\"\n       \
                 sce:underlying-type=\"{}\">\n  <datamodel>\n    <data id=\"variants\">\n",
                underlying(max)
            );
            for (name, value) in variants {
                s += &format!("      <sce:variant name=\"{name}\" value=\"{value}\"/>\n");
            }
            s += "    </data>\n  </datamodel>\n</scxml>\n";
        }
        Def::Record { fields } => {
            s += &format!(
                "       sce:kind=\"event-schema\"\n       name=\"{stem}\"\n       \
                 sce:event-name=\"tmp.{}\">\n",
                stem.strip_prefix("tmp_").unwrap_or(stem)
            );
            s += &imports(fields.iter().filter_map(|f| Model::names(&f.ty)).collect());
            s += "  <datamodel>\n";
            for f in fields {
                let ty = type_text(&f.ty);
                let ty = if f.optional {
                    format!("optional&lt;{ty}&gt;")
                } else {
                    ty
                };
                s += &format!(
                    "    <data id=\"{}\" sce:type=\"{ty}\" sce:direction=\"in\"/>\n",
                    f.id
                );
            }
            s += "  </datamodel>\n</scxml>\n";
        }
        Def::Union { tag, cases } => {
            s += &format!("       sce:kind=\"union\"\n       name=\"{stem}\">\n");
            s += &imports(
                std::iter::once(tag.as_str())
                    .chain(cases.iter().filter_map(|c| c.record.as_deref()))
                    .collect(),
            );
            s += &format!(
                "  <datamodel>\n    <data id=\"{TAG_KEY}\" sce:type=\"enum:{}\">\n",
                alias(tag)
            );
            for c in cases {
                match &c.record {
                    Some(r) => {
                        s += &format!(
                            "      <sce:case variant=\"{}\" record=\"{}\"/>\n",
                            c.variant,
                            alias(r)
                        )
                    }
                    None => s += &format!("      <sce:case variant=\"{}\"/>\n", c.variant),
                }
            }
            s += "    </data>\n  </datamodel>\n</scxml>\n";
        }
        Def::Cbor { union } => {
            let may_fail = model.reaches_bytes(&Ty::Union(union.clone()));
            s += "       sce:kind=\"codec\"\n       sce:encoding=\"cbor\"\n       \
                  sce:codec-format=\"2\"\n";
            if may_fail {
                s += "       sce:encode-may-fail=\"true\"\n";
            }
            s += &format!("       name=\"{stem}\">\n");
            s += &imports(vec![union.as_str()]);
            s += &format!(
                "  <datamodel>\n    <data id=\"raw\" sce:type=\"bytes\" sce:direction=\"in\"/>\n    \
                 <data id=\"pdu\" sce:type=\"union:{}\" sce:key=\"0\" sce:direction=\"out\"/>\n  \
                 </datamodel>\n</scxml>\n",
                alias(union)
            );
        }
        Def::Frame { max } => {
            s += &format!(
                "       sce:kind=\"codec\"\n       sce:default-endian=\"big\"\n       \
                 name=\"{stem}\">\n  <datamodel>\n    \
                 <sce:field id=\"body_length\" sce:type=\"uint32\" sce:byte=\"0\" sce:bit-size=\"32\"/>\n    \
                 <sce:field id=\"body\" sce:type=\"bytes\" sce:byte=\"4\" sce:bit-size=\"length-ref\"\n               \
                 sce:length-field=\"body_length\" sce:max-size=\"{max}\"/>\n  </datamodel>\n</scxml>\n"
            );
        }
    }
    s
}

/// The codec documents of the protocol, in the order they are made.
pub fn documents(suite: &Suite, structure: &Structure) -> Result<Vec<Document>, String> {
    let model = model(suite, structure)?;
    Ok(model
        .order
        .iter()
        .map(|(stem, what)| Document {
            stem: stem.clone(),
            text: render(&model, stem, what),
        })
        .collect())
}

/// Every name the documents give a definition, a field, an enum value or a union case: the names
/// the TTCN-3 export writes as they are written.
pub fn written_names(suite: &Suite, structure: &Structure) -> Result<Vec<String>, String> {
    let model = model(suite, structure)?;
    let mut out = Vec::new();
    for (stem, _) in &model.order {
        out.push(stem.clone());
        match model.def(stem) {
            Def::Enum { variants } => out.extend(variants.iter().map(|v| v.0.clone())),
            Def::Record { fields } => out.extend(fields.iter().map(|f| f.id.clone())),
            Def::Union { cases, .. } => out.extend(cases.iter().map(|c| c.variant.clone())),
            Def::Cbor { .. } => out.push("pdu".to_string()),
            Def::Frame { .. } => {}
        }
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// Every violation of the protocol's codec: a document made twice, and a stated message bound
/// that is not the largest encoding of a message.
pub fn check_tmp_codec(suite: &Suite, structure: &Structure) -> Vec<String> {
    let limits = &structure.tmp.limits;
    let mut out = Vec::new();
    for (name, value) in [
        ("text", limits.text),
        ("keyexpr", limits.keyexpr),
        ("bytes", limits.bytes),
    ] {
        if value == 0 {
            out.push(format!("tmp.toml: limits.{name} is 0"));
        }
    }
    match largest_message(suite, structure) {
        Err(e) => out.push(format!("tmp.toml: {e}")),
        Ok(largest) if largest != limits.message => out.push(format!(
            "tmp.toml: limits.message is {}, but the largest message encodes to {largest} bytes",
            limits.message
        )),
        Ok(_) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::{ASP, CONFIGURATIONS, PURPOSE_FILES, TMP};

    fn committed() -> (Suite, Structure) {
        (Suite::committed().unwrap(), Structure::committed().unwrap())
    }

    fn edited(asp: &str, tmp: &str) -> Structure {
        Structure::parse(CONFIGURATIONS, PURPOSE_FILES, asp, tmp).expect("the edited files read")
    }

    fn edit(base: &str, from: &str, to: &str) -> String {
        assert!(base.contains(from), "the file holds no {from:?}");
        base.replacen(from, to, 1)
    }

    #[test]
    fn the_committed_documents_are_their_generation() {
        let (suite, structure) = committed();
        let made = documents(&suite, &structure).expect("the protocol generates");
        let dir = wz_codegen_build::data_dir("conformance/suite/tmp");
        // With the variable set the test writes what differs, which is how the documents are
        // regenerated after an edit of the protocol's files.
        let bless = std::env::var_os("WZ_BLESS_TMP_CODEC").is_some();
        let mut differ = Vec::new();
        for d in &made {
            let path = dir.join(format!("{}.scxml", d.stem));
            if std::fs::read_to_string(&path).ok().as_deref() != Some(d.text.as_str()) {
                if bless {
                    std::fs::write(&path, &d.text).unwrap();
                } else {
                    differ.push(d);
                }
            }
        }
        let mut extra = Vec::new();
        for entry in std::fs::read_dir(&dir).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            if !made.iter().any(|d| format!("{}.scxml", d.stem) == name) {
                extra.push(name);
            }
        }
        assert!(
            extra.is_empty(),
            "{DIRECTORY} holds files the generation does not make: {extra:?}"
        );
        let shown: String = differ
            .iter()
            .map(|d| format!("==> {DIRECTORY}/{}.scxml\n{}", d.stem, d.text))
            .collect();
        assert!(
            differ.is_empty(),
            "{} documents are not their generation (WZ_BLESS_TMP_CODEC=1 writes them):\n{shown}",
            differ.len()
        );
    }

    #[test]
    fn the_committed_protocol_holds_its_codec() {
        let (suite, structure) = committed();
        let found = check_tmp_codec(&suite, &structure);
        assert!(found.is_empty(), "{found:#?}");
        assert_eq!(
            largest_message(&suite, &structure).unwrap(),
            structure.tmp.limits.message
        );
    }

    #[test]
    fn a_message_bound_that_is_not_the_largest_encoding_is_refused() {
        let (suite, structure) = committed();
        let largest = largest_message(&suite, &structure).unwrap();
        let tmp = edit(
            TMP,
            &format!("message = {largest}\n"),
            &format!("message = {}\n", largest - 1),
        );
        let found = check_tmp_codec(&suite, &edited(ASP, &tmp));
        assert!(
            found.iter().any(|v| v.contains(&format!(
                "limits.message is {}, but the largest message encodes to {largest} bytes",
                largest - 1
            ))),
            "{found:?}"
        );
    }

    /// The words SCE's TTCN-3 export refuses as a name, read from the pinned source so that this
    /// list is the export's and not a copy of it.
    fn reserved() -> Vec<String> {
        let path = wz_codegen_build::data("vendor/sce/sce-build/src/ttcn3_export/names.rs");
        let text = std::fs::read_to_string(path).unwrap();
        let start = text
            .find("pub const RESERVED: &[&str] = &[")
            .expect("the export states its reserved words");
        let body = &text[start..];
        let body = &body[..body.find("\n];").expect("the list ends")];
        let words: Vec<String> = body
            .lines()
            .skip(1)
            .filter(|l| !l.trim_start().starts_with("//"))
            .filter_map(|l| {
                l.trim()
                    .strip_prefix('"')?
                    .strip_suffix("\",")
                    .map(String::from)
            })
            .collect();
        assert!(words.iter().any(|w| w == "timeout"), "{words:?}");
        words
    }

    fn reserved_written(structure: &Structure, reserved: &[String]) -> Vec<String> {
        let suite = Suite::committed().unwrap();
        written_names(&suite, structure)
            .unwrap()
            .into_iter()
            .filter(|n| reserved.contains(n))
            .collect()
    }

    #[test]
    fn no_written_name_is_a_word_the_ttcn3_export_reserves() {
        let reserved = reserved();
        let (_, structure) = committed();
        assert_eq!(
            reserved_written(&structure, &reserved),
            Vec::<String>::new()
        );
        let asp = edit(ASP, "name = \"query-timeout\"", "name = \"timeout\"");
        assert_eq!(
            reserved_written(&edited(&asp, TMP), &reserved),
            vec!["timeout".to_string()]
        );
    }

    #[test]
    fn a_case_whose_record_declares_the_tag_key_is_refused() {
        let asp = edit(ASP, "{ name = \"sample-kind\"", "{ name = \"kind\"");
        let suite = Suite::committed().unwrap();
        let err = documents(&suite, &edited(&asp, TMP)).unwrap_err();
        assert_eq!(
            err,
            "the union tmp_report, case SAMPLE: the record tmp_ind_sample declares the field \
             kind, the key the union's tag is written under"
        );
    }

    #[test]
    fn a_document_made_twice_is_refused() {
        // GET's enum parameter target is the document tmp_req_get_target, which a request
        // primitive GET-TARGET would make again as its record.
        let asp = format!(
            "{ASP}\n[[primitive]]\nid = \"GET-TARGET\"\ncode = 35\nkind = \"request\"\n\
             summary = \"x\"\nparameters = [{{ name = \"session\", type = \"handle\" }}]\n"
        );
        let suite = Suite::committed().unwrap();
        let err = documents(&suite, &edited(&asp, TMP)).unwrap_err();
        assert_eq!(err, "the document tmp_req_get_target is made twice");
    }

    #[test]
    fn a_size_counts_the_shortest_cbor_heads() {
        for (n, want) in [
            (0, 1),
            (23, 1),
            (24, 2),
            (255, 2),
            (256, 3),
            (65_535, 3),
            (65_536, 5),
            (u64::from(u32::MAX), 5),
            (u64::from(u32::MAX) + 1, 9),
        ] {
            assert_eq!(head(n), want, "the head of {n}");
        }
        let (suite, structure) = committed();
        let model = model(&suite, &structure).unwrap();
        // A map of one entry: the key sequence_number (a text of 15 bytes) and a uint64.
        assert_eq!(model.record_size("tmp_msg_reset"), 1 + 1 + 15 + 9);
    }

    #[test]
    fn a_codec_refuses_on_encode_where_it_reaches_a_byte_string() {
        let (suite, structure) = committed();
        let model = model(&suite, &structure).unwrap();
        assert!(model.reaches_bytes(&Ty::Union(REQUEST.to_string())));
        assert!(!model.reaches_bytes(&Ty::Union(COMPOUND.to_string())));
        let docs = documents(&suite, &structure).unwrap();
        let lower = docs.iter().find(|d| d.stem == "tmp_lower").unwrap();
        assert!(lower.text.contains("sce:encode-may-fail=\"true\""));
    }

    #[test]
    fn a_parameter_is_a_field_of_its_type_and_an_enum_is_numbered_in_order() {
        let (suite, structure) = committed();
        let docs = documents(&suite, &structure).unwrap();
        let text = |stem: &str| docs.iter().find(|d| d.stem == stem).unwrap().text.clone();
        let mode = text("tmp_req_session_open_session_mode");
        for line in [
            "<sce:variant name=\"client\" value=\"0\"/>",
            "<sce:variant name=\"peer\" value=\"1\"/>",
            "<sce:variant name=\"router\" value=\"2\"/>",
        ] {
            assert!(mode.contains(line), "{mode}");
        }
        let open = text("tmp_req_session_open");
        assert!(open
            .contains("<data id=\"session_mode\" sce:type=\"enum:TmpReqSessionOpenSessionMode\""));
        assert!(open.contains(
            "<data id=\"connect_to\" sce:type=\"optional&lt;string[255]&gt;\" sce:direction=\"in\"/>"
        ));
        let request = text("tmp_request");
        assert!(
            request.contains("<sce:case variant=\"SESSION_OPEN\" record=\"TmpReqSessionOpen\"/>")
        );
        let tag = text("tmp_request_kind");
        assert!(tag.contains("<sce:variant name=\"SESSION_OPEN\" value=\"1\"/>"));
    }
}
