// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The messages of the lower tester's adapter control port, and their SCE documents generated
//! from the file that defines them (docs/design/conformance-adapter-control.md).
//!
//! `ac.toml` defines what a lower tester component and its system adapter say to each other
//! about the test link where no message on the link says it. The documents in
//! `conformance/suite/ac/` are generated here from that file, so the messages have one
//! definition: the crate's tests hold the committed documents to [`documents()`] byte for byte.
//! A message is an event schema, which crosses the system adapter as its value and never leaves
//! the lower tester, so no codec is made of it.

use std::collections::BTreeSet;

use serde::Deserialize;

use crate::names::{is_feature_name, protocol_name};
use crate::tmp_codec::{alias, underlying, Document};

/// The committed messages, `conformance/suite/ac.toml`.
pub const AC: &str = include_str!("../../../conformance/suite/ac.toml");
/// The format `ac.toml` is written in.
pub const AC_FORMAT: &str = "wz-conformance-ac";
/// The version of [`AC_FORMAT`] this crate reads.
pub const AC_FORMAT_VERSION: u32 = 1;
/// The directory of the documents, from the checkout's root.
pub const DIRECTORY: &str = "conformance/suite/ac";

/// The messages of the adapter control port.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcFile {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "message", default)]
    pub messages: Vec<AcMessage>,
}

/// One message.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcMessage {
    pub name: String,
    pub from: AcSide,
    pub summary: String,
    #[serde(default)]
    pub fields: Vec<AcField>,
}

/// Who sends a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AcSide {
    /// A lower tester component, to its system adapter.
    Lower,
    /// The system adapter, to the component.
    Adapter,
}

/// One field of a message.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AcField {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: AcType,
    /// The values of an enum, numbered from 0 in their order; none for an integer.
    #[serde(default)]
    pub values: Vec<String>,
}

/// The type of a field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AcType {
    Uint8,
    Uint16,
    Uint32,
    Uint64,
    Enum,
}

impl AcType {
    /// The SCE type of an integer field; none for an enum, whose type is its document's.
    fn integer(self) -> Option<&'static str> {
        match self {
            AcType::Uint8 => Some("uint8"),
            AcType::Uint16 => Some("uint16"),
            AcType::Uint32 => Some("uint32"),
            AcType::Uint64 => Some("uint64"),
            AcType::Enum => None,
        }
    }
}

impl AcFile {
    /// The messages `text` defines, or why it does not read as `ac.toml`.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| format!("ac.toml: {e}"))
    }

    /// The committed messages.
    pub fn committed() -> Result<Self, String> {
        Self::parse(AC)
    }
}

fn name_check(out: &mut Vec<String>, at: &str, what: &str, name: &str) {
    if !is_feature_name(name) {
        out.push(format!(
            "{at}: {what} {name:?} is not lower-case words joined by hyphens"
        ));
    }
}

/// Every violation of the file's format: its format and version, a name that is not lower-case
/// words joined by hyphens or is given twice, a message with no summary or no field, an enum of no
/// value, and values listed for an integer.
pub fn check_ac(file: &AcFile) -> Vec<String> {
    let mut out = Vec::new();
    if file.format != AC_FORMAT || file.format_version != AC_FORMAT_VERSION {
        out.push(format!(
            "ac.toml: format {} version {}, not {AC_FORMAT} version {AC_FORMAT_VERSION}",
            file.format, file.format_version
        ));
    }
    let mut messages = BTreeSet::new();
    for m in &file.messages {
        let at = format!("ac.toml: message {}", m.name);
        name_check(&mut out, &at, "the name", &m.name);
        if !messages.insert(m.name.as_str()) {
            out.push(format!("{at}: is named twice"));
        }
        if m.summary.trim().is_empty() {
            out.push(format!("{at}: has no summary"));
        }
        if m.fields.is_empty() {
            out.push(format!(
                "{at}: has no field, and SCE makes no record of one"
            ));
        }
        let mut fields = BTreeSet::new();
        for f in &m.fields {
            let at = format!("{at}: field {}", f.name);
            name_check(&mut out, &at, "the name", &f.name);
            if !fields.insert(f.name.as_str()) {
                out.push(format!("{at}: is named twice"));
            }
            match (f.ty, f.values.is_empty()) {
                (AcType::Enum, true) => out.push(format!("{at}: is an enum of no value")),
                (AcType::Enum, false) => {
                    let mut values = BTreeSet::new();
                    for v in &f.values {
                        name_check(&mut out, &at, "the value", v);
                        if !values.insert(v.as_str()) {
                            out.push(format!("{at}: lists the value {v} twice"));
                        }
                    }
                }
                (_, false) => out.push(format!("{at}: lists values and is no enum")),
                (_, true) => {}
            }
        }
    }
    out
}

/// The stem of the document of the message `name`.
pub(crate) fn message_stem(name: &str) -> String {
    format!("ac_{}", protocol_name(name))
}

/// The stem of the document of the enum field `field` of the message `message`.
fn enum_stem(message: &str, field: &str) -> String {
    format!("{}_{}", message_stem(message), protocol_name(field))
}

fn header(what: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!--\n  \
         SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial\n  \
         SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael\n\
         -->\n\
         <!--\n  {what}\n  Generated by crates/wz-conformance-suite (src/ac.rs) from\n  \
         conformance/suite/ac.toml; do not edit.\n-->\n\
         <scxml xmlns=\"http://www.w3.org/2005/07/scxml\"\n       \
         xmlns:sce=\"http://sce.dev/ext\"\n       version=\"1.0\"\n"
    )
}

fn render_enum(stem: &str, message: &AcMessage, field: &AcField) -> String {
    let mut s = header(&format!(
        "The values of the field {} of the adapter control message {}.",
        field.name, message.name
    ));
    let largest = u64::try_from(field.values.len().saturating_sub(1)).unwrap_or(u64::MAX);
    s += &format!(
        "       sce:kind=\"enum\"\n       name=\"{stem}\"\n       \
         sce:underlying-type=\"{}\">\n  <datamodel>\n    <data id=\"variants\">\n",
        underlying(largest)
    );
    for (number, value) in field.values.iter().enumerate() {
        s += &format!(
            "      <sce:variant name=\"{}\" value=\"{number}\"/>\n",
            protocol_name(value)
        );
    }
    s += "    </data>\n  </datamodel>\n</scxml>\n";
    s
}

fn render_message(stem: &str, message: &AcMessage) -> String {
    let sender = match message.from {
        AcSide::Lower => "a lower tester component sends to its system adapter",
        AcSide::Adapter => "the system adapter delivers to a lower tester component",
    };
    let mut s = header(&format!(
        "The adapter control message {}, which {sender}.",
        message.name
    ));
    s += &format!(
        "       sce:kind=\"event-schema\"\n       name=\"{stem}\"\n       \
         sce:event-name=\"ac.{}\">\n",
        protocol_name(&message.name)
    );
    for f in message.fields.iter().filter(|f| f.ty == AcType::Enum) {
        let of = enum_stem(&message.name, &f.name);
        s += &format!(
            "  <sce:import kind=\"enum\" src=\"{of}.scxml\" as=\"{}\"/>\n",
            alias(&of)
        );
    }
    s += "  <datamodel>\n";
    for f in &message.fields {
        let ty = match f.ty.integer() {
            Some(integer) => integer.to_string(),
            None => format!("enum:{}", alias(&enum_stem(&message.name, &f.name))),
        };
        s += &format!(
            "    <data id=\"{}\" sce:type=\"{ty}\" sce:direction=\"in\"/>\n",
            protocol_name(&f.name)
        );
    }
    s += "  </datamodel>\n</scxml>\n";
    s
}

/// The documents of the messages, in the order they are made: each message's enums, then the
/// message.
pub fn documents(file: &AcFile) -> Result<Vec<Document>, String> {
    let mut made: Vec<Document> = Vec::new();
    let mut add = |stem: String, text: String| {
        if made.iter().any(|d| d.stem == stem) {
            return Err(format!("the document {stem} is made twice"));
        }
        made.push(Document { stem, text });
        Ok(())
    };
    for m in &file.messages {
        for f in m.fields.iter().filter(|f| f.ty == AcType::Enum) {
            let stem = enum_stem(&m.name, &f.name);
            let text = render_enum(&stem, m, f);
            add(stem, text)?;
        }
        let stem = message_stem(&m.name);
        let text = render_message(&stem, m);
        add(stem, text)?;
    }
    Ok(made)
}

/// Every name the documents give a definition, a field or an enum value: the names the TTCN-3
/// export writes as they are written.
pub fn written_names(file: &AcFile) -> Vec<String> {
    let mut out = Vec::new();
    for m in &file.messages {
        out.push(message_stem(&m.name));
        for f in &m.fields {
            out.push(protocol_name(&f.name));
            if f.ty == AcType::Enum {
                out.push(enum_stem(&m.name, &f.name));
                out.extend(f.values.iter().map(|v| protocol_name(v.as_str())));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use sce_build::ttcn3_export::names::RESERVED;

    use super::*;

    fn edited(from: &str, to: &str) -> AcFile {
        assert!(AC.contains(from), "ac.toml holds no {from:?}");
        AcFile::parse(&AC.replacen(from, to, 1)).expect("the edited file reads")
    }

    #[test]
    fn the_committed_file_holds_its_format() {
        let file = AcFile::committed().expect("ac.toml reads");
        assert_eq!(check_ac(&file), Vec::<String>::new());
        let names: Vec<&str> = file.messages.iter().map(|m| m.name.as_str()).collect();
        let expected = [
            "split-next-write",
            "join-next-write",
            "hold-reads",
            "close-link",
            "link-closed",
        ];
        assert_eq!(names, expected);
    }

    #[test]
    fn the_committed_documents_are_their_generation() {
        let made = documents(&AcFile::committed().unwrap()).expect("the messages generate");
        let dir = wz_codegen_build::data_dir("conformance/suite/ac");
        // With the variable set the test writes what differs, which is how the documents are
        // regenerated after an edit of ac.toml.
        let bless = std::env::var_os("WZ_BLESS_AC_DOCUMENTS").is_some();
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
            "{} documents are not their generation (WZ_BLESS_AC_DOCUMENTS=1 writes them):\n{shown}",
            differ.len()
        );
    }

    #[test]
    fn a_message_is_an_event_schema_and_an_enum_is_numbered_in_order() {
        let made = documents(&AcFile::committed().unwrap()).unwrap();
        let stems: Vec<&str> = made.iter().map(|d| d.stem.as_str()).collect();
        assert_eq!(
            stems,
            [
                "ac_split_next_write",
                "ac_join_next_write",
                "ac_hold_reads_step",
                "ac_hold_reads",
                "ac_close_link_how",
                "ac_close_link",
                "ac_link_closed_how",
                "ac_link_closed"
            ]
        );
        let split = &made[0].text;
        assert!(split.contains("sce:kind=\"event-schema\""), "{split}");
        assert!(
            split.contains("sce:event-name=\"ac.split_next_write\""),
            "{split}"
        );
        assert!(
            split.contains("<data id=\"first_octets\" sce:type=\"uint16\" sce:direction=\"in\"/>"),
            "{split}"
        );
        assert!(
            split.contains("<data id=\"gap_us\" sce:type=\"uint32\" sce:direction=\"in\"/>"),
            "{split}"
        );
        let how = &made[6].text;
        assert!(how.contains("sce:underlying-type=\"uint8\""), "{how}");
        assert!(
            how.contains("<sce:variant name=\"eof\" value=\"0\"/>\n      <sce:variant name=\"reset\" value=\"1\"/>"),
            "{how}"
        );
        let closed = &made[7].text;
        assert!(
            closed.contains("<sce:import kind=\"enum\" src=\"ac_link_closed_how.scxml\" as=\"AcLinkClosedHow\"/>"),
            "{closed}"
        );
        assert!(
            closed.contains(
                "<data id=\"how\" sce:type=\"enum:AcLinkClosedHow\" sce:direction=\"in\"/>"
            ),
            "{closed}"
        );
    }

    #[test]
    fn a_file_off_its_format_is_refused_by_name() {
        let file = edited("format_version = 1", "format_version = 2");
        assert_eq!(
            check_ac(&file),
            ["ac.toml: format wz-conformance-ac version 2, not wz-conformance-ac version 1"]
        );

        let mut file = AcFile::committed().unwrap();
        let twin = file.messages[0].clone();
        file.messages.push(twin);
        file.messages[3].fields.clear();
        file.messages[4].name = "Link-Closed".to_string();
        file.messages[4].summary = " ".to_string();
        let fields = &mut file.messages[4].fields;
        fields[0].values = vec!["eof".to_string(), "eof".to_string(), "Reset".to_string()];
        fields.push(AcField {
            name: "how".to_string(),
            ty: AcType::Enum,
            values: Vec::new(),
        });
        fields.push(AcField {
            name: "count".to_string(),
            ty: AcType::Uint8,
            values: vec!["one".to_string()],
        });
        assert_eq!(
            check_ac(&file),
            [
                "ac.toml: message close-link: has no field, and SCE makes no record of one",
                "ac.toml: message Link-Closed: the name \"Link-Closed\" is not lower-case words joined by hyphens",
                "ac.toml: message Link-Closed: has no summary",
                "ac.toml: message Link-Closed: field how: lists the value eof twice",
                "ac.toml: message Link-Closed: field how: the value \"Reset\" is not lower-case words joined by hyphens",
                "ac.toml: message Link-Closed: field how: is named twice",
                "ac.toml: message Link-Closed: field how: is an enum of no value",
                "ac.toml: message Link-Closed: field count: lists values and is no enum",
                "ac.toml: message split-next-write: is named twice",
            ]
        );
    }

    #[test]
    fn a_type_the_format_has_not_is_refused_as_the_file_is_read() {
        let err = AcFile::parse(&AC.replacen("type = \"uint16\"", "type = \"int16\"", 1))
            .expect_err("no int16");
        assert!(err.starts_with("ac.toml:"), "{err}");
    }

    #[test]
    fn a_document_made_twice_is_refused() {
        let mut file = AcFile::committed().unwrap();
        file.messages[0].name = "link-closed-how".to_string();
        assert_eq!(
            documents(&file).unwrap_err(),
            "the document ac_link_closed_how is made twice"
        );
    }

    #[test]
    fn no_written_name_is_a_word_the_ttcn3_export_reserves() {
        let reserved_written = |file: &AcFile| -> Vec<String> {
            written_names(file)
                .into_iter()
                .filter(|n| RESERVED.contains(&n.as_str()))
                .collect()
        };
        assert_eq!(
            reserved_written(&AcFile::committed().unwrap()),
            Vec::<String>::new()
        );
        let file = edited("{ name = \"first-octets\"", "{ name = \"at\"");
        assert_eq!(reserved_written(&file), ["at"]);
    }
}
