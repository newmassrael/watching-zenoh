// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The structure the abstract test suite is written to: its test configurations, its test
//! purposes, the abstract service primitives the upper tester offers, and the test management
//! protocol that carries them.
//!
//! None of it says how a test is executed; that is the abstract test suite's, in the SCE test
//! profile. What is held here is that each part names only what exists: a purpose names
//! requirements, words of them, a configuration and primitives that exist; a selection names
//! support items of the PICS; a primitive's parameters and the protocol's fields have one name each, a name the
//! protocol's codec documents can spell; and the protocol has the messages its rules speak of.

use std::collections::BTreeSet;
use std::ops::Range;

use serde::Deserialize;

use crate::names::is_feature_name;
use crate::selection::{is_item_id, Selection};
use crate::words::{find, overlap, plain};
use crate::{AnswerKind, Aspect, Requirement, Strength, Suite, FORMAT_VERSION};

/// The format names this module reads.
pub const CONFIGURATIONS_FORMAT: &str = "wz-conformance-configurations";
pub const PURPOSES_FORMAT: &str = "wz-conformance-purposes";
pub const ASP_FORMAT: &str = "wz-conformance-asp";
pub const TMP_FORMAT: &str = "wz-conformance-tmp";

/// The version of the purposes' format this module reads. Since its second version a purpose quotes
/// what it asks of each requirement, where the first named the requirement alone; since its third
/// each purpose is a file of its own.
pub const PURPOSES_FORMAT_VERSION: u32 = 3;

/// The version of the primitives' and the protocol's formats this module reads. Their second
/// version names a parameter and a field and keys neither: the protocol's records are keyed by
/// name.
pub const ASP_FORMAT_VERSION: u32 = 2;
pub const TMP_FORMAT_VERSION: u32 = 2;

/// The committed configurations, `conformance/suite/configurations.toml`.
pub const CONFIGURATIONS: &str = include_str!("../../../conformance/suite/configurations.toml");

/// The committed `conformance/suite/purposes.toml`.
pub const PURPOSES: &str = include_str!("../../../conformance/suite/purposes.toml");

/// The committed purposes, by their path under `conformance/suite/`, in the order of the paths.
pub const PURPOSE_FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/purposes.rs"));

/// The committed primitives, `conformance/suite/asp.toml`.
pub const ASP: &str = include_str!("../../../conformance/suite/asp.toml");

/// The committed test management protocol, `conformance/suite/tmp.toml`.
pub const TMP: &str = include_str!("../../../conformance/suite/tmp.toml");

/// The messages the protocol's rules name, which the protocol must therefore have.
const RULE_MESSAGES: &[&str] = &[
    "hello",
    "hello-reply",
    "command",
    "confirm",
    "indication",
    "reset",
];

/// A zenoh role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Client,
    Peer,
    Router,
}

/// The kind of link a lower tester component is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    Stream,
    Datagram,
    Multicast,
}

/// Which end of the link a lower tester component is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    Dials,
    Accepts,
    /// It accepts on a link that little of what is not read fills.
    AcceptsNarrow,
    Group,
}

/// One lower tester component of a configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LowerComponent {
    pub name: String,
    pub role: Role,
    pub link: LinkKind,
    pub end: End,
}

/// One test configuration.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Configuration {
    pub id: String,
    pub summary: String,
    pub iut: Role,
    pub selection: Option<String>,
    pub lower: Vec<LowerComponent>,
}

/// The configurations file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigurationFile {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "configuration")]
    pub configurations: Vec<Configuration>,
}

/// What a purpose asks of one requirement.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The requirement's id.
    pub of: String,
    /// The words of the requirement the verdict rests on, each quoted as the requirement has them,
    /// with ` ... ` for what is between the first and the last of a long part.
    pub words: Vec<String>,
}

/// What the verdict `fail` of a test case says of the implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailSays {
    /// It breaks a requirement.
    RequirementBroken,
    /// It does not follow a recommendation: what the case judges is a requirement of the strength
    /// `SHOULD`.
    RecommendationNotFollowed,
}

/// One test purpose, which is a file of its own.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Purpose {
    /// The name of its file.
    #[serde(skip)]
    pub id: String,
    /// The part of the purposes it is of: the directory of its file.
    #[serde(skip)]
    pub part: String,
    pub asks: Vec<Ask>,
    pub configuration: String,
    pub selection: Option<String>,
    pub primitives: Vec<String>,
    pub with: String,
    pub when: String,
    pub then: String,
}

impl Purpose {
    /// The purpose the file at `path`, `purposes/<part>/<id>.toml`, holds as `text`.
    fn read(path: &str, text: &str) -> Result<Purpose, String> {
        let named = path
            .strip_prefix("purposes/")
            .and_then(|path| path.strip_suffix(".toml"))
            .and_then(|path| path.split_once('/'))
            .filter(|(_, id)| !id.contains('/'));
        let Some((part, id)) = named else {
            return Err(format!("{path}: is not purposes/<part>/<id>.toml"));
        };
        let purpose: Purpose = toml::from_str(text).map_err(|e| format!("{path}: {e}"))?;
        Ok(Purpose {
            id: id.to_string(),
            part: part.to_string(),
            ..purpose
        })
    }

    /// Where the purpose stands among those of its part: by the name before its number, and then
    /// by the number.
    fn place(&self) -> (String, u32) {
        let (name, number) = self.id.rsplit_once('-').unwrap_or((&self.id, ""));
        (name.to_string(), number.parse().unwrap_or(u32::MAX))
    }

    /// What the verdict `fail` of its test case says, by the strength of what it asks of
    /// `suite`. [`check_structure`] refuses a purpose of which it would say either.
    pub fn fail_says(&self, suite: &Suite) -> FailSays {
        let of_should = |requirement: &Requirement| {
            requirement.strength == Strength::Should
                && self.asks.iter().any(|ask| ask.of == requirement.id)
        };
        if suite.all_requirements().any(of_should) {
            FailSays::RecommendationNotFollowed
        } else {
            FailSays::RequirementBroken
        }
    }

    /// The parts of `requirement`'s text, [`plain`], that the purpose asks, with each quote of it
    /// that names no part of its own.
    pub(crate) fn asked_of(&self, requirement: &Requirement) -> (Vec<Range<usize>>, Vec<String>) {
        let text = plain(&requirement.text);
        let mut parts: Vec<Range<usize>> = Vec::new();
        let mut violations = Vec::new();
        let quotes = self.asks.iter().filter(|ask| ask.of == requirement.id);
        for quote in quotes.flat_map(|ask| &ask.words) {
            let found = match find(&text, quote) {
                Ok(part) if parts.iter().any(|of| overlap(of, &part)) => {
                    Err("the purpose quotes the words twice")
                }
                found => found,
            };
            match found {
                Ok(part) => parts.push(part),
                Err(why) => violations.push(format!(
                    "{}: of {}, {why}: {quote:?}",
                    self.id, requirement.id
                )),
            }
        }
        (parts, violations)
    }
}

/// What holds for every purpose, `purposes.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PurposesFile {
    pub format: String,
    pub format_version: u32,
    /// The parts of the purposes, in the suite's order.
    pub parts: Vec<String>,
}

/// Whether a primitive is asked of the upper tester or reported by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrimitiveKind {
    Request,
    Indication,
}

/// The type of a primitive's parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParameterType {
    Uint,
    Int,
    Bool,
    Text,
    Bytes,
    Keyexpr,
    Handle,
    Enum,
    Duration,
}

/// A parameter of a primitive or of a compound procedure.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ParameterType,
    #[serde(default)]
    pub values: Vec<String>,
    #[serde(default)]
    pub optional: bool,
}

/// One abstract service primitive.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Primitive {
    pub id: String,
    pub code: u64,
    pub kind: PrimitiveKind,
    pub selection: Option<String>,
    pub summary: String,
    pub parameters: Vec<Parameter>,
}

/// The primitives file.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AspFile {
    pub format: String,
    pub format_version: u32,
    #[serde(rename = "primitive")]
    pub primitives: Vec<Primitive>,
}

/// Which tester sends a protocol message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Lower,
    Upper,
}

/// The type of a protocol message's field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Uint,
    Int,
    Bool,
    Text,
    Bytes,
    /// One of the protocol's results, by its code.
    Result,
    /// The PICS answers: one optional field per item of the proforma.
    Pics,
    /// One request primitive with its parameters.
    Request,
    /// One indication primitive with its parameters.
    Indication,
    /// One compound procedure with its parameters.
    Procedure,
}

/// A field of a protocol message.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    #[serde(default)]
    pub optional: bool,
}

/// A protocol message.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub name: String,
    pub kind: u64,
    pub from: Side,
    pub fields: Vec<Field>,
}

/// A result a confirm carries.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResultCode {
    pub code: u64,
    pub name: String,
    pub summary: Option<String>,
}

/// A compound stimulus the upper tester runs locally.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Procedure {
    pub code: u64,
    pub name: String,
    pub summary: String,
    pub parameters: Vec<Parameter>,
}

/// The bounds of the protocol's values: of a text, a key expression and a byte string, in bytes,
/// and of a whole message's encoding, which a stream frame's length is read against.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    pub text: u64,
    pub keyexpr: u64,
    pub bytes: u64,
    pub message: u64,
}

/// The test management protocol.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TmpFile {
    pub format: String,
    pub format_version: u32,
    pub version: u64,
    pub encoding: String,
    pub stream_length_prefix: String,
    pub limits: Limits,
    #[serde(rename = "message")]
    pub messages: Vec<Message>,
    #[serde(rename = "result")]
    pub results: Vec<ResultCode>,
    #[serde(rename = "procedure", default)]
    pub procedures: Vec<Procedure>,
}

/// The configurations, the purposes, the primitives and the protocol.
#[derive(Debug, Clone)]
pub struct Structure {
    pub configurations: ConfigurationFile,
    pub parts: PurposesFile,
    /// The purposes in the suite's order: part by part, and in a part by the name before their
    /// number and then by the number.
    pub purposes: Vec<Purpose>,
    pub asp: AspFile,
    pub tmp: TmpFile,
}

impl Structure {
    /// Reads the structure from the texts of its files; a text not of its format's shape is
    /// refused with the file's name.
    pub fn parse(
        configurations: &str,
        parts: &str,
        purpose_files: &[(&str, &str)],
        asp: &str,
        tmp: &str,
    ) -> Result<Structure, String> {
        let parts: PurposesFile =
            toml::from_str(parts).map_err(|e| format!("purposes.toml: {e}"))?;
        let purposes = purpose_files
            .iter()
            .map(|(path, text)| Purpose::read(path, text));
        let mut purposes = purposes.collect::<Result<Vec<_>, _>>()?;
        purposes.sort_by_cached_key(|purpose| {
            let part = parts.parts.iter().position(|part| *part == purpose.part);
            (part.unwrap_or(usize::MAX), purpose.place())
        });
        Ok(Structure {
            configurations: toml::from_str(configurations)
                .map_err(|e| format!("configurations.toml: {e}"))?,
            parts,
            purposes,
            asp: toml::from_str(asp).map_err(|e| format!("asp.toml: {e}"))?,
            tmp: toml::from_str(tmp).map_err(|e| format!("tmp.toml: {e}"))?,
        })
    }

    /// The structure as committed in `conformance/suite/`.
    pub fn committed() -> Result<Structure, String> {
        Structure::parse(CONFIGURATIONS, PURPOSES, PURPOSE_FILES, ASP, TMP)
    }

    /// The purpose `id`.
    pub fn purpose(&self, id: &str) -> Option<&Purpose> {
        self.purposes.iter().find(|purpose| purpose.id == id)
    }
}

fn format_check(
    out: &mut Vec<String>,
    at: &str,
    (format, version): (&str, u32),
    (want, want_version): (&str, u32),
) {
    if format != want || version != want_version {
        out.push(format!(
            "{at}: format {format} version {version}, not {want} version {want_version}"
        ));
    }
}

/// A name of the protocol (a message, a field, a parameter, an enum parameter's value, a
/// procedure, a result) is lower-case words joined by hyphens, so that its spelling in the codec
/// documents, each hyphen an underscore, is an identifier and no two names share it.
fn name_check(out: &mut Vec<String>, at: &str, what: &str, name: &str) {
    if !is_feature_name(name) {
        out.push(format!(
            "{at}: {what} {name:?} is not lower-case words joined by hyphens"
        ));
    }
}

fn id_check<'a>(out: &mut Vec<String>, at: &str, id: &'a str, seen: &mut BTreeSet<&'a str>) {
    if !is_item_id(id) {
        out.push(format!(
            "{at}: the id is not upper-case words joined by single hyphens, the first not PICS"
        ));
    }
    if !seen.insert(id) {
        out.push(format!("{at}: the id is stated twice"));
    }
}

fn selection_check(out: &mut Vec<String>, at: &str, text: &str, suite: &Suite) {
    match Selection::parse(text) {
        Err(e) => out.push(format!("{at}: selection {text:?} does not parse: {e}")),
        Ok(selection) => {
            for id in selection.items() {
                match suite.pics_item(id) {
                    None => out.push(format!("{at}: selection names {id}, which is no PICS item")),
                    Some(item) if item.answer != AnswerKind::Support => out.push(format!(
                        "{at}: selection names {id}, which is answered with a value"
                    )),
                    Some(_) => {}
                }
            }
        }
    }
}

fn nonempty(out: &mut Vec<String>, at: &str, field: &str, text: &str) {
    if text.trim().is_empty() {
        out.push(format!("{at}: {field} is empty"));
    }
}

fn parameters_check(out: &mut Vec<String>, at: &str, parameters: &[Parameter]) {
    let mut names = BTreeSet::new();
    for p in parameters {
        name_check(out, at, "parameter", &p.name);
        if !names.insert(p.name.as_str()) {
            out.push(format!("{at}: parameter {} is named twice", p.name));
        }
        let mut values = BTreeSet::new();
        for v in &p.values {
            name_check(out, at, "value", v);
            if !values.insert(v.as_str()) {
                out.push(format!(
                    "{at}: parameter {} has the value {v} twice",
                    p.name
                ));
            }
        }
        match (p.kind == ParameterType::Enum, p.values.is_empty()) {
            (true, true) => out.push(format!("{at}: enum parameter {} has no values", p.name)),
            (false, false) => out.push(format!(
                "{at}: parameter {} has values but is not an enum",
                p.name
            )),
            _ => {}
        }
    }
}

/// Every violation of the structure, against itself and against the requirements and the PICS.
pub fn check_structure(suite: &Suite, structure: &Structure) -> Vec<String> {
    let mut out = Vec::new();
    let configurations = &structure.configurations;
    format_check(
        &mut out,
        "configurations.toml",
        (&configurations.format, configurations.format_version),
        (CONFIGURATIONS_FORMAT, FORMAT_VERSION),
    );
    let mut seen = BTreeSet::new();
    for c in &configurations.configurations {
        let at = format!("configurations.toml: {}", c.id);
        id_check(&mut out, &at, &c.id, &mut seen);
        nonempty(&mut out, &at, "summary", &c.summary);
        if let Some(selection) = &c.selection {
            selection_check(&mut out, &at, selection, suite);
        }
        if c.lower.is_empty() {
            out.push(format!("{at}: has no lower tester component"));
        }
        let mut names = BTreeSet::new();
        for lt in &c.lower {
            if !names.insert(lt.name.as_str()) {
                out.push(format!("{at}: component {} is named twice", lt.name));
            }
            if (lt.link == LinkKind::Multicast) != (lt.end == End::Group) {
                out.push(format!(
                    "{at}: component {} is on a multicast link exactly when it is a group member",
                    lt.name
                ));
            }
        }
    }
    let configuration_ids: BTreeSet<&str> = configurations
        .configurations
        .iter()
        .map(|c| c.id.as_str())
        .collect();

    let asp = &structure.asp;
    format_check(
        &mut out,
        "asp.toml",
        (&asp.format, asp.format_version),
        (ASP_FORMAT, ASP_FORMAT_VERSION),
    );
    let mut seen = BTreeSet::new();
    let mut codes = BTreeSet::new();
    for p in &asp.primitives {
        let at = format!("asp.toml: {}", p.id);
        id_check(&mut out, &at, &p.id, &mut seen);
        nonempty(&mut out, &at, "summary", &p.summary);
        if p.code == 0 || !codes.insert(p.code) {
            out.push(format!("{at}: code {} is zero or used twice", p.code));
        }
        if let Some(selection) = &p.selection {
            selection_check(&mut out, &at, selection, suite);
        }
        parameters_check(&mut out, &at, &p.parameters);
    }
    let primitive_ids: BTreeSet<&str> = asp.primitives.iter().map(|p| p.id.as_str()).collect();

    let requirements: Vec<&Requirement> = suite.all_requirements().collect();
    let mut seen = BTreeSet::new();
    let parts = &structure.parts;
    format_check(
        &mut out,
        "purposes.toml",
        (&parts.format, parts.format_version),
        (PURPOSES_FORMAT, PURPOSES_FORMAT_VERSION),
    );
    let mut named = BTreeSet::new();
    for part in &parts.parts {
        if !named.insert(part.as_str()) {
            out.push(format!("purposes.toml: names the part {part} twice"));
        }
        if structure.purposes.iter().all(|tp| tp.part != *part) {
            out.push(format!("purposes.toml: no purpose is of the part {part}"));
        }
    }
    for tp in &structure.purposes {
        let at = format!("purposes/{}/{}", tp.part, tp.id);
        id_check(&mut out, &at, &tp.id, &mut seen);
        if !named.contains(tp.part.as_str()) {
            out.push(format!("{at}: purposes.toml does not name its part"));
        }
        if tp.asks.is_empty() {
            out.push(format!("{at}: asks nothing of any requirement"));
        }
        let mut asked = BTreeSet::new();
        for ask in &tp.asks {
            let id = &ask.of;
            if !asked.insert(id.as_str()) {
                out.push(format!("{at}: says twice what it asks of {id}"));
                continue;
            }
            if ask.words.is_empty() {
                out.push(format!("{at}: quotes no words of {id}"));
            }
            match requirements.iter().find(|r| r.id == *id) {
                Some(requirement) => {
                    let (_, violations) = tp.asked_of(requirement);
                    out.extend(
                        violations
                            .iter()
                            .map(|of| format!("purposes/{}/{of}", tp.part)),
                    );
                }
                None => out.push(format!("{at}: names {id}, which is no requirement")),
            }
        }
        // The form of the messages goes with any procedure; a second procedure is a second
        // thing a fail could be of.
        if tp.fail_says(suite) == FailSays::RecommendationNotFollowed {
            let binding = requirements.iter().filter(|r| {
                r.strength == Strength::Must
                    && r.aspect == Aspect::Procedure
                    && asked.contains(r.id.as_str())
            });
            out.extend(binding.map(|r| {
                format!(
                    "{at}: asks a recommendation and the procedure {}: a fail would not say which",
                    r.id
                )
            }));
        }
        if !configuration_ids.contains(tp.configuration.as_str()) {
            out.push(format!(
                "{at}: runs in {}, which is no configuration",
                tp.configuration
            ));
        }
        if let Some(selection) = &tp.selection {
            selection_check(&mut out, &at, selection, suite);
        }
        for id in &tp.primitives {
            if !primitive_ids.contains(id.as_str()) {
                out.push(format!("{at}: uses {id}, which is no primitive"));
            }
        }
        nonempty(&mut out, &at, "with", &tp.with);
        nonempty(&mut out, &at, "when", &tp.when);
        nonempty(&mut out, &at, "then", &tp.then);
    }

    let tmp = &structure.tmp;
    format_check(
        &mut out,
        "tmp.toml",
        (&tmp.format, tmp.format_version),
        (TMP_FORMAT, TMP_FORMAT_VERSION),
    );
    if tmp.encoding != "cbor" {
        out.push(format!("tmp.toml: encoding is {}, not cbor", tmp.encoding));
    }
    if tmp.stream_length_prefix != "u32-be" {
        out.push(format!(
            "tmp.toml: stream_length_prefix is {}, not u32-be",
            tmp.stream_length_prefix
        ));
    }
    let mut names = BTreeSet::new();
    let mut kinds = BTreeSet::new();
    for m in &tmp.messages {
        let at = format!("tmp.toml: message {}", m.name);
        name_check(&mut out, &at, "the message", &m.name);
        if !names.insert(m.name.as_str()) {
            out.push(format!("{at}: is named twice"));
        }
        if m.kind == 0 || !kinds.insert(m.kind) {
            out.push(format!("{at}: kind {} is zero or used twice", m.kind));
        }
        let mut fields = BTreeSet::new();
        for f in &m.fields {
            name_check(&mut out, &at, "field", &f.name);
            if !fields.insert(f.name.as_str()) {
                out.push(format!("{at}: field {} is named twice", f.name));
            }
        }
    }
    for wanted in RULE_MESSAGES {
        if !names.contains(wanted) {
            out.push(format!(
                "tmp.toml: has no message {wanted}, which its rules name"
            ));
        }
    }
    let mut result_codes = BTreeSet::new();
    let mut result_names = BTreeSet::new();
    for r in &tmp.results {
        name_check(&mut out, "tmp.toml", "result", &r.name);
        if !result_names.insert(r.name.as_str()) {
            out.push(format!("tmp.toml: result {} is named twice", r.name));
        }
        if !result_codes.insert(r.code) {
            out.push(format!("tmp.toml: result code {} is used twice", r.code));
        }
    }
    if !tmp.results.iter().any(|r| r.code == 0 && r.name == "ok") {
        out.push("tmp.toml: result 0 is not ok".to_string());
    }
    let mut procedure_codes = BTreeSet::new();
    let mut procedure_names = BTreeSet::new();
    for p in &tmp.procedures {
        let at = format!("tmp.toml: procedure {}", p.name);
        name_check(&mut out, &at, "the procedure", &p.name);
        if !procedure_names.insert(p.name.as_str()) {
            out.push(format!("{at}: is named twice"));
        }
        if p.code == 0 || !procedure_codes.insert(p.code) {
            out.push(format!("{at}: code {} is zero or used twice", p.code));
        }
        nonempty(&mut out, &at, "summary", &p.summary);
        parameters_check(&mut out, &at, &p.parameters);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(base: &str, from: &str, to: &str) -> String {
        assert!(base.contains(from), "the file holds no {from:?}");
        base.replacen(from, to, 1)
    }

    const FIRST: &str = "purposes/transport/TP-INIT-1.toml";

    /// What is refused of the committed files with `FIRST` as `purpose`, and of the others as they
    /// are given.
    fn violations(configurations: &str, purpose: &str, asp: &str, tmp: &str) -> Vec<String> {
        let files = [
            (FIRST, purpose),
            ("purposes/network/TP-PUSH-1.toml", push()),
        ];
        violations_of(configurations, PURPOSES, &files, asp, tmp)
    }

    fn violations_of(
        configurations: &str,
        parts: &str,
        files: &[(&str, &str)],
        asp: &str,
        tmp: &str,
    ) -> Vec<String> {
        let suite = Suite::committed().unwrap();
        let structure = Structure::parse(configurations, parts, files, asp, tmp)
            .expect("the edited files read");
        check_structure(&suite, &structure)
    }

    /// The committed purpose at `path`.
    fn text(path: &str) -> &'static str {
        let mut files = PURPOSE_FILES.iter();
        files.find(|(at, _)| *at == path).expect("a purpose").1
    }

    fn transport() -> &'static str {
        text(FIRST)
    }

    fn push() -> &'static str {
        text("purposes/network/TP-PUSH-1.toml")
    }

    fn refused(found: &[String], needle: &str) {
        assert!(
            found.iter().any(|v| v.contains(needle)),
            "no violation says {needle:?}: {found:?}"
        );
    }

    #[test]
    fn the_committed_structure_holds() {
        let suite = Suite::committed().unwrap();
        let structure = Structure::committed().unwrap();
        let found = check_structure(&suite, &structure);
        assert!(found.is_empty(), "{found:#?}");
        assert_eq!(structure.purposes.len(), PURPOSE_FILES.len());
    }

    /// Turned red by the order of the paths kept as the suite's.
    #[test]
    fn the_purposes_go_part_by_part_and_by_their_number() {
        let files = [
            ("purposes/network/TP-PUSH-1.toml", push()),
            ("purposes/transport/TP-INIT-10.toml", transport()),
            ("purposes/transport/TP-INIT-2.toml", transport()),
            ("purposes/transport/TP-CLOSE-3.toml", transport()),
        ];
        let structure = Structure::parse(CONFIGURATIONS, PURPOSES, &files, ASP, TMP).unwrap();
        let read = structure.purposes.iter();
        let read: Vec<(&str, &str)> = read.map(|p| (p.part.as_str(), p.id.as_str())).collect();
        assert_eq!(
            read,
            [
                ("transport", "TP-CLOSE-3"),
                ("transport", "TP-INIT-2"),
                ("transport", "TP-INIT-10"),
                ("network", "TP-PUSH-1"),
            ]
        );
        let found = structure.purpose("TP-PUSH-1").map(|p| p.part.as_str());
        assert_eq!(found, Some("network"));
        assert!(structure.purpose("TP-PUSH-2").is_none());
    }

    #[test]
    fn a_purpose_is_of_a_part_and_named_by_its_file_alone() {
        let read = |path: &str, text: &str| {
            Structure::parse(CONFIGURATIONS, PURPOSES, &[(path, text)], ASP, TMP).unwrap_err()
        };
        for path in [
            "purposes/TP-INIT-1.toml",
            "purposes/transport/more/TP-INIT-1.toml",
            "purposes/transport/TP-INIT-1",
        ] {
            let why = format!("{path}: is not purposes/<part>/<id>.toml");
            assert_eq!(read(path, transport()), why);
        }
        let stated = format!("id = \"TP-INIT-1\"\n{}", transport());
        let refusal = read(FIRST, &stated);
        assert!(refusal.starts_with(FIRST), "{refusal}");
        assert!(refusal.contains("unknown field `id`"), "{refusal}");

        let of = |parts: &str, files: &[(&str, &str)]| {
            violations_of(CONFIGURATIONS, parts, files, ASP, TMP)
        };
        let both = r#"["transport", "network"]"#;
        let first = [(FIRST, transport())];
        refused(&of(PURPOSES, &first), "no purpose is of the part network");
        let one = edit(PURPOSES, both, r#"["network"]"#);
        refused(
            &of(&one, &first),
            "purposes/transport/TP-INIT-1: purposes.toml does not name its part",
        );
        let twice = edit(PURPOSES, both, r#"["transport", "transport"]"#);
        refused(&of(&twice, &first), "names the part transport twice");
        let alone = edit(PURPOSES, both, r#"["transport"]"#);
        assert!(of(&alone, &first).is_empty());
    }

    #[test]
    fn a_purpose_names_what_exists() {
        let p = edit(transport(), "of = \"B-INIT-5\"", "of = \"B-NONE-1\"");
        refused(
            &violations(CONFIGURATIONS, &p, ASP, TMP),
            "names B-NONE-1, which is no requirement",
        );

        let p = edit(
            transport(),
            "configuration = \"CF-UC-IUT-DIALS\"",
            "configuration = \"CF-NONE\"",
        );
        refused(
            &violations(CONFIGURATIONS, &p, ASP, TMP),
            "runs in CF-NONE, which is no configuration",
        );

        let p = edit(
            transport(),
            "primitives = [\"SESSION-OPEN\"]",
            "primitives = [\"SESSION-JUMP\"]",
        );
        refused(
            &violations(CONFIGURATIONS, &p, ASP, TMP),
            "uses SESSION-JUMP, which is no primitive",
        );

        let in_both = [
            (FIRST, transport()),
            ("purposes/network/TP-INIT-1.toml", transport()),
        ];
        refused(
            &violations_of(CONFIGURATIONS, PURPOSES, &in_both, ASP, TMP),
            "TP-INIT-1: the id is stated twice",
        );
    }

    #[test]
    fn a_purpose_quotes_what_it_asks_of_each_requirement() {
        let first = "{ of = \"B-INIT-5\", words = [\"The node ... message on it.\"] }";
        for (instead, why) in [
            (
                "{ of = \"B-INIT-5\", words = [] }",
                "TP-INIT-1: quotes no words of B-INIT-5",
            ),
            (
                "{ of = \"B-INIT-3\", words = [\"The version byte\"] }",
                "TP-INIT-1: says twice what it asks of B-INIT-3",
            ),
            (
                "{ of = \"B-INIT-5\", words = [\"The node that closes a link\"] }",
                "TP-INIT-1: of B-INIT-5, the requirement does not have the words",
            ),
            (
                "{ of = \"B-INIT-5\", words = [\"The node ... a link\", \"opens a link\"] }",
                "TP-INIT-1: of B-INIT-5, the purpose quotes the words twice",
            ),
        ] {
            let p = edit(transport(), first, instead);
            refused(&violations(CONFIGURATIONS, &p, ASP, TMP), why);
        }
        let mut structure = Structure::committed().unwrap();
        let mut purposes = structure.purposes.iter_mut();
        let first = purposes.find(|purpose| purpose.id == "TP-INIT-1").unwrap();
        first.asks.clear();
        structure.parts.format_version = 1;
        let found = check_structure(&Suite::committed().unwrap(), &structure);
        refused(&found, "TP-INIT-1: asks nothing of any requirement");
        refused(&found, "version 1, not wz-conformance-purposes version 3");
    }

    /// The purposes that ask a recommendation, whose fail says no more than that it is not followed.
    /// Turned red by a purpose of a `SHOULD` read as one of a `MUST`, or the reverse.
    #[test]
    fn a_fail_of_a_purpose_of_a_recommendation_says_that_alone() {
        let suite = Suite::committed().unwrap();
        let structure = Structure::committed().unwrap();
        let recommended = structure
            .purposes
            .iter()
            .filter(|purpose| purpose.fail_says(&suite) == FailSays::RecommendationNotFollowed);
        let recommended: Vec<&str> = recommended.map(|purpose| purpose.id.as_str()).collect();
        assert_eq!(recommended, ["TP-KA-1", "TP-INT-7"]);
    }

    /// Turned red by a purpose let to ask a recommendation beside a procedure that binds.
    #[test]
    fn a_purpose_of_a_recommendation_asks_no_procedure_that_binds() {
        let path = "purposes/transport/TP-KA-1.toml";
        let p = edit(
            text(path),
            "{ of = \"B-KA-1\", words = [\"KeepAlive: the header byte alone\"] }",
            "{ of = \"B-LEASE-1\", words = [\"A node ... closes it.\"] }",
        );
        refused(
            &violations_of(CONFIGURATIONS, PURPOSES, &[(path, &p)], ASP, TMP),
            "TP-KA-1: asks a recommendation and the procedure B-LEASE-1",
        );
    }

    #[test]
    fn a_selection_names_support_items() {
        let c = edit(
            CONFIGURATIONS,
            "selection = \"T-MCAST\"",
            "selection = \"T-LEASE\"",
        );
        refused(
            &violations(&c, transport(), ASP, TMP),
            "selection names T-LEASE, which is answered with a value",
        );

        let a = edit(ASP, "selection = \"N-QUERYABLE\"", "selection = \"N-NONE\"");
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "selection names N-NONE, which is no PICS item",
        );
    }

    #[test]
    fn a_configuration_is_consistent() {
        let c = edit(
            CONFIGURATIONS,
            "link = \"multicast\", end = \"group\"",
            "link = \"stream\", end = \"group\"",
        );
        refused(
            &violations(&c, transport(), ASP, TMP),
            "on a multicast link exactly when it is a group member",
        );

        let c = edit(CONFIGURATIONS, "name = \"lt2\"", "name = \"lt1\"");
        refused(
            &violations(&c, transport(), ASP, TMP),
            "component lt1 is named twice",
        );
    }

    #[test]
    fn a_primitive_has_one_code_and_one_name_per_parameter() {
        let a = edit(ASP, "code = 2\n", "code = 1\n");
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "code 1 is zero or used twice",
        );

        let a = edit(ASP, "{ name = \"listen-on\"", "{ name = \"connect-to\"");
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "parameter connect-to is named twice",
        );

        let a = edit(ASP, "{ name = \"listen-on\"", "{ name = \"listen_on\"");
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "parameter \"listen_on\" is not lower-case words joined by hyphens",
        );

        let a = edit(
            ASP,
            "values = [\"drop\", \"block\"]",
            "values = [\"drop\", \"drop\"]",
        );
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "parameter congestion has the value drop twice",
        );

        let a = edit(
            ASP,
            "type = \"enum\", values = [\"client\", \"peer\", \"router\"]",
            "type = \"enum\"",
        );
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "enum parameter session-mode has no values",
        );

        let a = edit(
            ASP,
            "{ name = \"connect-to\", type = \"text\"",
            "{ name = \"connect-to\", type = \"text\", values = [\"x\"]",
        );
        refused(
            &violations(CONFIGURATIONS, transport(), &a, TMP),
            "has values but is not an enum",
        );
    }

    #[test]
    fn the_protocol_is_cbor_with_the_messages_its_rules_name() {
        let t = edit(TMP, "encoding = \"cbor\"", "encoding = \"json\"");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "encoding is json, not cbor",
        );

        let t = edit(TMP, "name = \"reset\"", "name = \"restart\"");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "has no message reset",
        );

        let t = edit(TMP, "kind = 2\n", "kind = 1\n");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "kind 1 is zero or used twice",
        );

        let t = edit(
            TMP,
            "{ name = \"suite\", type = \"text\" }",
            "{ name = \"tmp-version\", type = \"text\" }",
        );
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "message hello: field tmp-version is named twice",
        );

        let t = edit(TMP, "name = \"run-procedure\"", "name = \"Run\"");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "the message \"Run\" is not lower-case words joined by hyphens",
        );

        let t = edit(TMP, "name = \"failed\"", "name = \"unsupported\"");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "result unsupported is named twice",
        );

        let t = edit(TMP, "format_version = 2", "format_version = 1");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "not wz-conformance-tmp version 2",
        );

        let t = edit(TMP, "code = 0\nname = \"ok\"", "code = 0\nname = \"fine\"");
        refused(
            &violations(CONFIGURATIONS, transport(), ASP, &t),
            "result 0 is not ok",
        );
    }

    #[test]
    fn an_unknown_field_does_not_read() {
        let t = edit(TMP, "encoding = \"cbor\"", "encodng = \"cbor\"");
        let err = Structure::parse(CONFIGURATIONS, PURPOSES, PURPOSE_FILES, ASP, &t).unwrap_err();
        assert!(err.starts_with("tmp.toml:"), "{err}");
    }
}
