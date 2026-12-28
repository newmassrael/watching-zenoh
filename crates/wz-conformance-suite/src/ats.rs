// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The parts of the abstract test suite that the proformas and the purposes decide, written from
//! them: the feature model the suite selects its test cases by, and the test suite document.
//!
//! The suite is a set of SCE test profile documents under `conformance/suite/ats/`. Two of them
//! state nothing a test author decides, so they are written here and held equal to what is
//! committed. The feature model is one feature per PICS support item. The test suite holds one
//! module parameter per PICS value item and per PIXIT item, and one execution per purpose the
//! suite realises, selected by the purpose's selection and its configuration's. Each such purpose
//! has its test case under `cases/` ([`check_cases`]), which names the configuration whose main
//! test component carries the purpose out. The
//! profile's selections are negation-free (SCE ADR 0057: a presence condition is a name, `all`
//! or `any`), so a selection the suite realises may not use `not`.
//!
//! `ats/ats.toml` says which purposes the suite realises so far, whole parts or single purposes,
//! and the guard each test case runs under.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::ac::{message_stem, AcFile, AcSide};
use crate::documents::{document, imported};
use crate::names::{feature_name, module_parameter};
use crate::selection::Selection;
use crate::structure::{Configuration, Purpose, Structure};
use crate::{AnswerKind, PixitKind, Suite};

/// The format name and the one version of `ats/ats.toml` this module reads.
pub const ATS_FORMAT: &str = "wz-conformance-ats";
pub const ATS_FORMAT_VERSION: u32 = 2;

/// The committed `conformance/suite/ats/ats.toml`.
pub const ATS: &str = include_str!("../../../conformance/suite/ats/ats.toml");

/// The committed feature model, `conformance/suite/ats/pics_features.scxml`.
pub const FEATURES_DOCUMENT: &str =
    include_str!("../../../conformance/suite/ats/pics_features.scxml");

/// The committed test suite, `conformance/suite/ats/zenoh_conformance.scxml`.
pub const SUITE_DOCUMENT: &str =
    include_str!("../../../conformance/suite/ats/zenoh_conformance.scxml");

/// The file name of the feature model, as the suite imports it.
pub const FEATURES_FILE: &str = "pics_features.scxml";

/// The directory of the test case documents, under `ats/`.
pub const CASES_DIR: &str = "cases";

/// What the suite realises so far.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtsFile {
    pub format: String,
    pub format_version: u32,
    /// The parts of the purposes the suite realises whole: every purpose of a part named here has
    /// its test case.
    pub parts: Vec<String>,
    /// The purposes the suite realises one by one, by id, each of a part it does not realise
    /// whole. No purpose that is neither here nor of a part in `parts` has a test case.
    #[serde(default)]
    pub purposes: Vec<String>,
    /// The guard of a test case (SCE test profile P11), a duration in whole microseconds.
    pub guard: String,
    /// The guard of a test case that needs another, by purpose id.
    #[serde(default)]
    pub guards: BTreeMap<String, String>,
}

impl AtsFile {
    /// Reads the file from its text.
    pub fn parse(text: &str) -> Result<AtsFile, String> {
        toml::from_str(text).map_err(|e| format!("ats/ats.toml: {e}"))
    }

    /// The file as committed.
    pub fn committed() -> Result<AtsFile, String> {
        AtsFile::parse(ATS)
    }

    /// Whether the suite realises the purpose `id` of the part `part`.
    pub fn realises(&self, part: &str, id: &str) -> bool {
        self.parts.iter().any(|p| p == part) || self.purposes.iter().any(|p| p == id)
    }
}

/// A module parameter of the suite, with the default its declaration states.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleParameter {
    pub id: String,
    pub ty: String,
    pub value: String,
}

/// The name of a purpose's test case: its id in lower case, each hyphen an underscore.
pub fn case_name(purpose_id: &str) -> String {
    purpose_id.to_ascii_lowercase().replace('-', "_")
}

/// The alias the suite imports a test case under: the words of the id, each capitalised.
pub fn case_alias(purpose_id: &str) -> String {
    purpose_id
        .split('-')
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            let mut chars = lower.chars();
            match chars.next() {
                Some(first) => first.to_ascii_uppercase().to_string() + chars.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// The path of a purpose's test case document, under `ats/`.
pub fn case_path(purpose_id: &str) -> String {
    format!("{CASES_DIR}/{}.scxml", case_name(purpose_id))
}

/// The presence condition (SCE ADR 0057) a selection is, over the features of its items: a name,
/// or `all` and `any` of conditions, nested operators of one kind written as one. A selection
/// that uses `not` has none.
pub fn presence_condition(selection: &Selection) -> Result<String, String> {
    match selection {
        Selection::Item(id) => Ok(feature_name(id)),
        Selection::Not(_) => Err("uses not, and a presence condition is negation-free".to_string()),
        Selection::And(..) => {
            operands(selection, true).map(|ops| format!("all({})", ops.join(", ")))
        }
        Selection::Or(..) => {
            operands(selection, false).map(|ops| format!("any({})", ops.join(", ")))
        }
    }
}

fn operands(selection: &Selection, and: bool) -> Result<Vec<String>, String> {
    match (selection, and) {
        (Selection::And(a, b), true) | (Selection::Or(a, b), false) => {
            let mut out = operands(a, and)?;
            out.extend(operands(b, and)?);
            Ok(out)
        }
        _ => Ok(vec![presence_condition(selection)?]),
    }
}

/// The smallest unsigned integer type of the profile that holds `max`.
fn unsigned_type(max: u64) -> &'static str {
    if max <= u64::from(u8::MAX) {
        "uint8"
    } else if max <= u64::from(u16::MAX) {
        "uint16"
    } else if max <= u64::from(u32::MAX) {
        "uint32"
    } else {
        "uint64"
    }
}

/// The module parameters of the suite: each PICS value item, then each PIXIT item, in proforma
/// order. The default is a placeholder the test system replaces with the implementation's answer
/// and the environment's: a value item's first admitted value, an integer PIXIT item's 0, a text
/// item's empty text and a choice item's first value. The type of an integer is the smallest that
/// holds what the item admits.
pub fn module_parameters(suite: &Suite) -> Result<Vec<ModuleParameter>, Vec<String>> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for item in suite
        .pics
        .items
        .iter()
        .filter(|i| i.answer == AnswerKind::Value)
    {
        let at = format!("pics.toml: {}", item.id);
        let typed = if item.values.is_empty() {
            item.min
                .map(|min| (unsigned_type(item.max.unwrap_or(u64::MAX)), min.to_string()))
                .ok_or_else(|| format!("{at}: a value item with neither values nor a range"))
        } else {
            item.values
                .iter()
                .map(|v| v.parse::<u64>())
                .collect::<Result<Vec<u64>, _>>()
                .map(|numbers| {
                    let max = numbers.iter().copied().max().unwrap_or(0);
                    (unsigned_type(max), item.values[0].clone())
                })
                .map_err(|_| {
                    format!(
                        "{at}: a value that is not an unsigned integer has no type of a module parameter"
                    )
                })
        };
        match typed {
            Ok((ty, value)) => out.push(ModuleParameter {
                id: module_parameter(&item.id),
                ty: ty.to_string(),
                value,
            }),
            Err(e) => errors.push(e),
        }
    }
    for item in &suite.pixit.items {
        let at = format!("pixit.toml: {}", item.id);
        let typed = match item.answer {
            PixitKind::Integer => {
                let of = unsigned_type(item.max.unwrap_or(u64::MAX));
                Ok((of.to_string(), "0".to_string()))
            }
            PixitKind::Text => item
                .max_bytes
                .map(|bound| (format!("string[{bound}]"), String::new()))
                .ok_or_else(|| format!("{at}: a text item states no max_bytes")),
            PixitKind::Choice => {
                let bound = item.values.iter().map(String::len).max().unwrap_or(0);
                item.values
                    .first()
                    .map(|first| (format!("string[{bound}]"), first.clone()))
                    .ok_or_else(|| format!("{at}: a choice item states no values"))
            }
        };
        match typed {
            Ok((ty, value)) => out.push(ModuleParameter {
                id: module_parameter(&item.id),
                ty,
                value,
            }),
            Err(e) => errors.push(e),
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!--
  SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
  SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
-->
"#;

/// The feature model: one feature per PICS support item, in proforma order.
pub fn feature_model(suite: &Suite) -> String {
    let mut out = String::from(HEADER);
    out.push_str(
        r#"<!-- Written by wz-conformance-suite (ats::feature_model) from pics.toml, one feature
     per support item. Its test holds this file equal to what pics.toml gives. -->
<scxml xmlns="http://www.w3.org/2005/07/scxml"
       xmlns:sce="http://sce.dev/ext"
       version="1.0" sce:kind="feature-model" name="pics_features">
"#,
    );
    for item in suite
        .pics
        .items
        .iter()
        .filter(|i| i.answer == AnswerKind::Support)
    {
        let _ = writeln!(out, r#"  <sce:feature name="{}"/>"#, feature_name(&item.id));
    }
    out.push_str("</scxml>\n");
    out
}

/// The test suite document: the feature model, the test case of every purpose the suite realises,
/// the module parameters, and an execution of each case, in purpose order, under its guard and
/// its selection.
pub fn suite_document(
    suite: &Suite,
    structure: &Structure,
    ats: &AtsFile,
) -> Result<String, Vec<String>> {
    let mut errors = check_ats(structure, ats);
    let parameters = module_parameters(suite).unwrap_or_else(|e| {
        errors.extend(e);
        Vec::new()
    });
    let mut executed = Vec::new();
    for execution in executions(structure, ats).unwrap_or_else(|e| {
        errors.extend(e);
        Vec::new()
    }) {
        let id = execution.purpose.id.as_str();
        let requires = execution.selection.as_ref().map(presence_condition);
        match requires.transpose() {
            Ok(requires) => executed.push((id, execution.guard, requires)),
            Err(e) => errors.push(format!("{id}: {e}")),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut out = String::from(HEADER);
    out.push_str(
        r#"<!-- Written by wz-conformance-suite (ats::suite_document) from pics.toml, pixit.toml,
     configurations.toml, the purposes and ats/ats.toml. Its test holds this file equal to
     what they give. A module parameter's value is a placeholder the test system replaces. -->
<scxml xmlns="http://www.w3.org/2005/07/scxml"
       xmlns:sce="http://sce.dev/ext"
       version="1.0" sce:kind="test-suite" name="zenoh_conformance">
"#,
    );
    let _ = writeln!(
        out,
        r#"  <sce:import kind="feature-model" src="{FEATURES_FILE}" as="Pics"/>"#
    );
    for (id, _, _) in &executed {
        let _ = writeln!(
            out,
            r#"  <sce:import kind="test-case" src="{}" as="{}"/>"#,
            case_path(id),
            case_alias(id)
        );
    }
    for p in &parameters {
        let _ = writeln!(
            out,
            r#"  <sce:module-parameter id="{}" type="{}" value="{}"/>"#,
            p.id, p.ty, p.value
        );
    }
    for (id, guard, requires) in &executed {
        let _ = write!(
            out,
            r#"  <sce:execute test-case="{}" guard="{guard}""#,
            case_alias(id)
        );
        if let Some(requires) = requires {
            let _ = write!(out, r#" requires="{requires}""#);
        }
        out.push_str("/>\n");
    }
    out.push_str("</scxml>\n");
    Ok(out)
}

/// One execution of the suite: a purpose it realises, and what decides whether and how its test
/// case runs.
#[derive(Debug, Clone)]
pub struct Execution<'a> {
    pub purpose: &'a Purpose,
    /// The configuration the purpose runs in.
    pub configuration: &'a Configuration,
    /// The configuration's selection and the purpose's own, both of which must hold; none when
    /// neither states one.
    pub selection: Option<Selection>,
    /// The guard of the test case, as `ats/ats.toml` writes it ([`guard_duration`]).
    pub guard: &'a str,
}

/// The executions of the suite, one per purpose it realises, in purpose order.
///
/// Refused: a purpose that runs in no configuration, and a selection that does not parse.
pub fn executions<'a>(
    structure: &'a Structure,
    ats: &'a AtsFile,
) -> Result<Vec<Execution<'a>>, Vec<String>> {
    let mut out = Vec::new();
    let mut errors = Vec::new();
    for (_, file) in &structure.purposes {
        for purpose in &file.purposes {
            if !ats.realises(&file.part, &purpose.id) {
                continue;
            }
            match execution_of(structure, ats, purpose) {
                Ok(execution) => out.push(execution),
                Err(e) => errors.push(format!("{}: {e}", purpose.id)),
            }
        }
    }
    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

fn execution_of<'a>(
    structure: &'a Structure,
    ats: &'a AtsFile,
    purpose: &'a Purpose,
) -> Result<Execution<'a>, String> {
    let configuration = structure
        .configurations
        .configurations
        .iter()
        .find(|c| c.id == purpose.configuration)
        .ok_or_else(|| {
            format!(
                "runs in {}, which is no configuration",
                purpose.configuration
            )
        })?;
    Ok(Execution {
        purpose,
        configuration,
        selection: selection_of(configuration, purpose)?,
        guard: ats.guards.get(&purpose.id).unwrap_or(&ats.guard),
    })
}

/// What selects a test case of `purpose`: the selection of `configuration`, in which it runs, and
/// its own.
pub(crate) fn selection_of(
    configuration: &Configuration,
    purpose: &Purpose,
) -> Result<Option<Selection>, String> {
    let mut joined: Option<Selection> = None;
    for text in configuration
        .selection
        .iter()
        .chain(purpose.selection.iter())
    {
        let parsed = Selection::parse(text)?;
        joined = Some(match joined {
            None => parsed,
            Some(left) => Selection::And(Box::new(left), Box::new(parsed)),
        });
    }
    Ok(joined)
}

/// The time a guard states: a duration of the profile, whole seconds, milliseconds or
/// microseconds, above zero; none for any other text.
pub fn guard_duration(text: &str) -> Option<Duration> {
    type Unit = fn(u64) -> Duration;
    let (digits, unit): (&str, Unit) = if let Some(digits) = text.strip_suffix("ms") {
        (digits, Duration::from_millis)
    } else if let Some(digits) = text.strip_suffix("us") {
        (digits, Duration::from_micros)
    } else {
        (text.strip_suffix('s')?, Duration::from_secs)
    };
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|count| *count > 0).map(unit)
}

/// The port type documents a system port of a test case may be of.
const TMP_PORT_FILE: &str = "tmp_port.scxml";
const WIRE_PORT_FILE: &str = "wire_port.scxml";
const GROUP_PORT_FILE: &str = "group_port.scxml";
const AC_PORT_FILE: &str = "ac_port.scxml";

/// What a test case needs of the test system that runs it, as its documents state it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaseNeeds {
    /// The system port of the test management protocol's channel, if the case has an upper
    /// tester.
    pub upper_tester: Option<String>,
    /// The system ports of its test links, in the order its configuration declares them.
    pub links: Vec<String>,
    /// The module parameters its components read, by id, each once, in the order they declare
    /// them.
    pub parameters: Vec<String>,
    /// The messages of `ac.toml` its components send their adapter control ports, by name, in that
    /// file's order: what the system adapter has to carry out for the case to be run.
    pub asks_adapter: Vec<String>,
}

/// What the test case of the purpose `id` needs.
///
/// Refused: a purpose the suite does not realise, and a document whose system port is of no port
/// type a test system carries.
pub fn case_needs(id: &str) -> Result<CaseNeeds, String> {
    let case = format!("ats/{}", case_path(id));
    if document(&case).is_none() {
        return Err(format!("{id}: the suite holds no test case of it"));
    }
    let [configuration] = &imports_of(&case, "test-configuration")?[..] else {
        return Err(format!("{case}: runs in no one configuration"));
    };
    let components = imports_of(configuration, "test-component")?;
    let texts = components.iter().map(|path| text_of(path));
    let mut needs = needs_of(
        text_of(configuration)?,
        &texts.collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|e| format!("{id}: {e}"))?;
    needs.asks_adapter = asked_of_adapter(&components)?;
    Ok(needs)
}

/// The messages of `ac.toml` the documents `components` have a template to send.
fn asked_of_adapter(components: &[String]) -> Result<Vec<String>, String> {
    let mut held = BTreeSet::new();
    for component in components {
        for template in imports_of(component, "test-template")? {
            held.extend(imports_of(&template, "event-schema")?);
        }
    }
    let messages = AcFile::committed()?.messages.into_iter();
    Ok(messages
        .filter(|message| message.from == AcSide::Lower)
        .map(|message| message.name)
        .filter(|name| held.contains(&format!("ac/{}.scxml", message_stem(name))))
        .collect())
}

fn text_of(path: &str) -> Result<&'static str, String> {
    document(path).ok_or_else(|| format!("{path}: is no document of the suite"))
}

/// The paths of the documents of the kind `kind` the document at `path` imports.
fn imports_of(path: &str, kind: &str) -> Result<Vec<String>, String> {
    let document = roxmltree::Document::parse(text_of(path)?);
    let document = document.map_err(|e| format!("{path}: is not XML: {e}"))?;
    let imports = document.root_element().children().filter(|node| {
        node.has_tag_name((SCE_NAMESPACE, "import")) && node.attribute("kind") == Some(kind)
    });
    imports
        .map(|import| {
            let src = import.attribute("src").unwrap_or_default();
            imported(path, src).ok_or_else(|| format!("{path}: imports {src:?}, outside the suite"))
        })
        .collect()
}

fn needs_of(configuration: &str, components: &[&str]) -> Result<CaseNeeds, String> {
    let parse = |text| roxmltree::Document::parse(text).map_err(|e| format!("is not XML: {e}"));
    let mut needs = CaseNeeds {
        upper_tester: None,
        links: Vec::new(),
        parameters: Vec::new(),
        asks_adapter: Vec::new(),
    };
    let mut controls = 0;
    let document = parse(configuration)?;
    let elements = |name: &'static str| {
        document
            .root_element()
            .children()
            .filter(move |node| node.has_tag_name((SCE_NAMESPACE, name)))
    };
    for port in elements("system-port") {
        let id = port.attribute("id").unwrap_or_default();
        let alias = port.attribute("type");
        let source = elements("import")
            .find(|import| import.attribute("as") == alias)
            .and_then(|import| import.attribute("src"))
            .and_then(|src| src.rsplit('/').next());
        match source {
            Some(TMP_PORT_FILE) if needs.upper_tester.is_none() => {
                needs.upper_tester = Some(id.to_string());
            }
            Some(WIRE_PORT_FILE | GROUP_PORT_FILE) => needs.links.push(id.to_string()),
            // The adapter of the link holds it, and it asks nothing of the environment.
            Some(AC_PORT_FILE) => controls += 1,
            _ => {
                return Err(format!(
                    "the system port {id:?} is neither the one channel to the upper tester nor a \
                     test link nor the adapter control port of one"
                ))
            }
        }
    }
    if controls > needs.links.len() {
        return Err(format!(
            "it has {controls} adapter control ports for {} test links",
            needs.links.len()
        ));
    }
    for component in components {
        let document = parse(component)?;
        let read = document.descendants().filter(|node| {
            node.tag_name().name() == "data"
                && node.attribute((SCE_NAMESPACE, "module-parameter")) == Some("true")
        });
        for id in read.filter_map(|node| node.attribute("id")) {
            if needs.parameters.iter().all(|parameter| parameter != id) {
                needs.parameters.push(id.to_string());
            }
        }
    }
    Ok(needs)
}

/// Holds `ats/ats.toml` to its format and to the purposes: a part it names has a purpose file and
/// is named once; a purpose it names is one of a part it does not realise whole, and is named
/// once; every guard is a duration; a guard of its own names a purpose the suite realises.
pub fn check_ats(structure: &Structure, ats: &AtsFile) -> Vec<String> {
    let mut out = Vec::new();
    let at = "ats/ats.toml";
    if ats.format != ATS_FORMAT || ats.format_version != ATS_FORMAT_VERSION {
        out.push(format!(
            "{at}: format {} version {}, not {ATS_FORMAT} version {ATS_FORMAT_VERSION}",
            ats.format, ats.format_version
        ));
    }
    let parts: BTreeSet<&str> = structure
        .purposes
        .iter()
        .map(|(_, f)| f.part.as_str())
        .collect();
    let mut seen = BTreeSet::new();
    for part in &ats.parts {
        if !parts.contains(part.as_str()) {
            out.push(format!(
                "{at}: realises the part {part}, which no purpose file is"
            ));
        }
        if !seen.insert(part.as_str()) {
            out.push(format!("{at}: names the part {part} twice"));
        }
    }
    if guard_duration(&ats.guard).is_none() {
        out.push(format!(
            "{at}: the guard {} is not a duration in s, ms or us above zero",
            ats.guard
        ));
    }
    let mut seen = BTreeSet::new();
    for id in &ats.purposes {
        let part = structure
            .purposes
            .iter()
            .find(|(_, f)| f.purposes.iter().any(|p| &p.id == id))
            .map(|(_, f)| f.part.as_str());
        match part {
            None => out.push(format!(
                "{at}: realises the purpose {id}, which no purpose file states"
            )),
            Some(part) if ats.parts.iter().any(|p| p == part) => out.push(format!(
                "{at}: realises the purpose {id}, whose part {part} it realises whole"
            )),
            Some(_) => {}
        }
        if !seen.insert(id.as_str()) {
            out.push(format!("{at}: names the purpose {id} twice"));
        }
    }
    let realised: BTreeSet<&str> = structure
        .purposes
        .iter()
        .flat_map(|(_, f)| {
            f.purposes
                .iter()
                .filter(move |p| ats.realises(&f.part, &p.id))
                .map(|p| p.id.as_str())
        })
        .collect();
    for (id, guard) in &ats.guards {
        if !realised.contains(id.as_str()) {
            out.push(format!(
                "{at}: a guard for {id}, which is no purpose the suite realises"
            ));
        }
        if guard_duration(guard).is_none() {
            out.push(format!(
                "{at}: the guard {guard} of {id} is not a duration in s, ms or us above zero"
            ));
        }
    }
    out
}

/// The namespace of SCE's extension elements and attributes.
const SCE_NAMESPACE: &str = "http://sce.dev/ext";

/// What [`check_imports`] found: how many imports it read, and every one that does not hold.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ImportCheck {
    pub imports: usize,
    pub violations: Vec<String>,
}

/// Every `<sce:import>` of the SCE documents under `dir`, at any depth, held to what it names: its
/// `src`, read from the importing document's directory, is a document whose root states the
/// `sce:kind` the import gives. A violation is named by the importing document's path below
/// `dir`. SCE refuses the same imports when it reads the suite; this finds them where no SCE build
/// reads the documents.
pub fn check_imports(dir: &Path) -> ImportCheck {
    let mut check = ImportCheck::default();
    let mut documents = Vec::new();
    scxml_files(dir, &mut documents, &mut check.violations);
    documents.sort();
    for path in &documents {
        let at = path.strip_prefix(dir).unwrap_or(path).display().to_string();
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) => {
                check.violations.push(format!("{at}: cannot be read: {e}"));
                continue;
            }
        };
        let document = match roxmltree::Document::parse(&text) {
            Ok(document) => document,
            Err(e) => {
                check.violations.push(format!("{at}: is not XML: {e}"));
                continue;
            }
        };
        let imports = document
            .root_element()
            .children()
            .filter(|node| node.has_tag_name((SCE_NAMESPACE, "import")));
        for import in imports {
            check.imports += 1;
            let (Some(kind), Some(src)) = (import.attribute("kind"), import.attribute("src"))
            else {
                check
                    .violations
                    .push(format!("{at}: an import that states no kind or no src"));
                continue;
            };
            let target = path.parent().unwrap_or(dir).join(src);
            match root_kind(&target) {
                Err(why) => check
                    .violations
                    .push(format!("{at}: imports {src}, which {why}")),
                Ok(found) if found != kind => check.violations.push(format!(
                    "{at}: imports {src} as kind {kind}, and its kind is {found}"
                )),
                Ok(_) => {}
            }
        }
    }
    check
}

/// The `sce:kind` the root of the document at `path` states, or why there is none.
fn root_kind(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot be read: {e}"))?;
    let document = roxmltree::Document::parse(&text).map_err(|e| format!("is not XML: {e}"))?;
    document
        .root_element()
        .attribute((SCE_NAMESPACE, "kind"))
        .map(str::to_owned)
        .ok_or_else(|| "states no sce:kind".to_owned())
}

/// Every `.scxml` file under `dir`, at any depth, into `found`; a directory that cannot be read
/// into `violations`.
fn scxml_files(dir: &Path, found: &mut Vec<PathBuf>, violations: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            violations.push(format!("{}: cannot be read: {e}", dir.display()));
            return;
        }
    };
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(e) => {
                violations.push(format!("{}: cannot be read: {e}", dir.display()));
                continue;
            }
        };
        if path.is_dir() {
            scxml_files(&path, found, violations);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("scxml") {
            found.push(path);
        }
    }
}

/// What [`check_cases`] found: how many test case documents it read, and every one that does not
/// hold.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CaseCheck {
    pub cases: usize,
    pub violations: Vec<String>,
}

/// Holds the test case documents under `dir`'s `cases/` to the purposes the suite realises: each
/// realised purpose has its document ([`case_path`]), whose root is a `test-case` named by the
/// purpose ([`case_name`]), and the directory holds no document of another purpose. A violation is
/// named by the document's path below `dir`.
pub fn check_cases(dir: &Path, structure: &Structure, ats: &AtsFile) -> CaseCheck {
    let mut check = CaseCheck::default();
    let mut expected = BTreeSet::new();
    for (_, file) in &structure.purposes {
        for purpose in &file.purposes {
            if !ats.realises(&file.part, &purpose.id) {
                continue;
            }
            expected.insert(case_name(&purpose.id));
            let at = case_path(&purpose.id);
            let text = match std::fs::read_to_string(dir.join(&at)) {
                Ok(text) => text,
                Err(e) => {
                    check.violations.push(format!(
                        "{at}: the test case of {}, which the suite realises, cannot be read: {e}",
                        purpose.id
                    ));
                    continue;
                }
            };
            check.cases += 1;
            let document = match roxmltree::Document::parse(&text) {
                Ok(document) => document,
                Err(e) => {
                    check.violations.push(format!("{at}: is not XML: {e}"));
                    continue;
                }
            };
            let root = document.root_element();
            let kind = root.attribute((SCE_NAMESPACE, "kind"));
            if kind != Some("test-case") {
                check.violations.push(format!(
                    "{at}: is of kind {}, and a purpose's case is a test-case",
                    kind.unwrap_or("none")
                ));
            }
            let name = case_name(&purpose.id);
            if root.attribute("name") != Some(name.as_str()) {
                check.violations.push(format!(
                    "{at}: is named {}, and the case of {} is named {name}",
                    root.attribute("name").unwrap_or("nothing"),
                    purpose.id
                ));
            }
        }
    }
    let mut found = Vec::new();
    let cases = dir.join(CASES_DIR);
    if cases.is_dir() {
        scxml_files(&cases, &mut found, &mut check.violations);
    }
    found.sort();
    for path in found {
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default();
        if !expected.contains(stem) {
            let at = path
                .strip_prefix(dir)
                .unwrap_or(&path)
                .display()
                .to_string();
            check.violations.push(format!(
                "{at}: is the case of no purpose the suite realises"
            ));
        }
    }
    check
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::structure::{LinkKind, ASP, CONFIGURATIONS, PURPOSE_FILES, TMP};

    fn edit(base: &str, from: &str, to: &str) -> String {
        assert!(base.contains(from), "the text holds no {from:?}");
        base.replacen(from, to, 1)
    }

    fn refused(found: &[String], needle: &str) {
        assert!(
            found.iter().any(|v| v.contains(needle)),
            "no violation says {needle:?}: {found:?}"
        );
    }

    const ATS_FIXTURE: &str = r#"
format = "wz-conformance-ats"
format_version = 2
parts = ["transport"]
guard = "60s"
"#;

    const ONE_PURPOSE: &str = r#"
format = "wz-conformance-ats"
format_version = 2
parts = []
purposes = ["TP-INIT-1"]
guard = "60s"
"#;

    fn committed() -> (Suite, Structure) {
        (Suite::committed().unwrap(), Structure::committed().unwrap())
    }

    #[test]
    fn the_committed_documents_import_what_is_there() {
        let check = check_imports(&wz_codegen_build::data_dir("conformance/suite/ats"));
        assert!(check.violations.is_empty(), "{:#?}", check.violations);
        assert!(check.imports >= 3, "{check:?}");
    }

    #[test]
    fn an_import_of_no_document_or_of_another_kind_is_refused() {
        let dir = wz_codegen_build::ScratchDir::new("ats-imports");
        let document = |name: &str, kind: &str, imports: &str| {
            let text = format!(
                "<scxml xmlns=\"http://www.w3.org/2005/07/scxml\" \
                 xmlns:sce=\"http://sce.dev/ext\" version=\"1.0\" \
                 sce:kind=\"{kind}\" name=\"{name}\">{imports}</scxml>"
            );
            std::fs::write(dir.path().join(format!("{name}.scxml")), text).unwrap();
        };
        document("schema", "event-schema", "");
        document(
            "port",
            "test-port-type",
            "<sce:import kind=\"codec\" src=\"schema.scxml\" as=\"S\"/>\
             <sce:import kind=\"codec\" src=\"absent.scxml\" as=\"A\"/>\
             <sce:import kind=\"event-schema\" src=\"schema.scxml\" as=\"E\"/>",
        );
        let check = check_imports(dir.path());
        assert_eq!(check.imports, 3);
        assert_eq!(check.violations.len(), 2, "{:#?}", check.violations);
        refused(
            &check.violations,
            "port.scxml: imports schema.scxml as kind codec, and its kind is event-schema",
        );
        refused(
            &check.violations,
            "port.scxml: imports absent.scxml, which cannot be read",
        );
    }

    #[test]
    fn the_committed_feature_model_is_what_the_pics_gives() {
        let (suite, _) = committed();
        assert_eq!(FEATURES_DOCUMENT, feature_model(&suite));
    }

    #[test]
    fn the_committed_suite_document_is_what_the_files_give() {
        let (suite, structure) = committed();
        let ats = AtsFile::committed().unwrap();
        let written =
            suite_document(&suite, &structure, &ats).expect("the committed files give a suite");
        assert_eq!(SUITE_DOCUMENT, written);
    }

    #[test]
    fn a_guard_is_a_time_above_zero_in_one_of_three_units() {
        for (text, time) in [
            ("60s", Some(Duration::from_secs(60))),
            ("250ms", Some(Duration::from_millis(250))),
            ("7us", Some(Duration::from_micros(7))),
            ("0s", None),
            ("s", None),
            ("60", None),
            ("+6s", None),
            ("99999999999999999999s", None),
        ] {
            assert_eq!(guard_duration(text), time, "{text}");
        }
    }

    #[test]
    fn the_needs_of_every_realised_case_are_read_from_its_documents() {
        let (_, structure) = committed();
        let ats = AtsFile::committed().unwrap();
        for execution in executions(&structure, &ats).unwrap() {
            let id = &execution.purpose.id;
            let needs = case_needs(id).unwrap();
            assert!(
                needs.upper_tester.is_some() && !needs.links.is_empty(),
                "{id}"
            );
            let name = case_name(id);
            assert_eq!(
                imports_of(&format!("ats/cases/{name}.scxml"), "test-configuration").unwrap(),
                [format!("ats/configurations/{name}_configuration.scxml")]
            );
            let configuration = format!("ats/configurations/{name}_configuration.scxml");
            let ports = imports_of(&configuration, "test-port-type").unwrap();
            let grouped = ports.iter().any(|port| port.ends_with(GROUP_PORT_FILE));
            let lower = &execution.configuration.lower;
            let on_group = lower.iter().any(|lt| lt.link == LinkKind::Multicast);
            assert_eq!(grouped, on_group, "{id}: a group's batches have no length");
        }
        let refused = imports_of("ats/cases/none.scxml", "test-component").unwrap_err();
        assert!(refused.contains("is no document"), "{refused}");
    }

    #[test]
    fn a_case_needs_its_ports_and_the_parameters_its_components_read() {
        let needs = case_needs("TP-OPEN-1").unwrap();
        assert_eq!(needs.upper_tester.as_deref(), Some("ut"));
        assert_eq!(needs.links, ["link"]);
        assert_eq!(
            needs.parameters,
            [
                "X_LT_LOCATORS",
                "T_FSN_RES",
                "T_RID_RES",
                "T_BATCH_UNICAST",
                "T_LEASE"
            ]
        );
        assert_eq!(
            case_needs("TP-INIT-1").unwrap().parameters,
            ["X_LT_LOCATORS"]
        );
        let refused = case_needs("TP-KA-9").unwrap_err();
        assert!(refused.contains("holds no test case"), "{refused}");
    }

    #[test]
    fn a_system_port_no_test_system_carries_is_refused() {
        let configuration = text_of("ats/configurations/tp_init_1_configuration.scxml").unwrap();
        let other = edit(
            configuration,
            "../ports/wire_port.scxml",
            "../ports/x.scxml",
        );
        let refused = needs_of(&other, &[]).unwrap_err();
        assert!(refused.contains("\"link\" is neither"), "{refused}");
        let twice = edit(
            configuration,
            r#"id="link" type="WirePort""#,
            r#"id="link" type="TmpPort""#,
        );
        assert!(needs_of(&twice, &[]).is_err());
    }

    #[test]
    fn an_adapter_control_port_is_of_a_test_link_and_is_no_need() {
        let needs = case_needs("TP-BATCH-1").unwrap();
        assert_eq!(needs.links, ["link"]);
        assert_eq!(needs.parameters, case_needs("TP-SN-1").unwrap().parameters);
        let configuration = text_of("ats/configurations/tp_batch_1_configuration.scxml").unwrap();
        let without = edit(
            configuration,
            r#"  <sce:system-port id="link" type="WirePort"/>"#,
            "",
        );
        let refused = needs_of(&without, &[]).unwrap_err();
        assert!(
            refused.contains("1 adapter control ports for 0"),
            "{refused}"
        );
    }

    #[test]
    fn a_case_says_what_it_asks_of_the_adapter() {
        let ids = AtsFile::committed().unwrap().purposes;
        let asked = ids.iter().filter_map(|id| {
            let asked = case_needs(id).unwrap().asks_adapter;
            (!asked.is_empty()).then(|| (id.as_str(), asked.join(" ")))
        });
        // The cases that only hear of their link's end ask nothing.
        assert_eq!(
            asked.collect::<Vec<_>>(),
            [
                ("TP-OPEN-3", "join-next-write".to_string()),
                ("TP-BATCH-1", "split-next-write".to_string()),
                ("TP-CLOSE-9", "close-link".to_string()),
                ("TP-FRAG-18", "hold-reads".to_string()),
            ]
        );
    }

    #[test]
    fn the_committed_ats_file_holds() {
        let (_, structure) = committed();
        let found = check_ats(&structure, &AtsFile::committed().unwrap());
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn the_feature_model_has_one_feature_per_support_item() {
        let (suite, _) = committed();
        let model = feature_model(&suite);
        assert!(model.contains(r#"<sce:feature name="t-unicast"/>"#));
        assert!(model.contains(r#"<sce:feature name="n-queryable"/>"#));
        assert!(
            !model.contains(r#"name="t-lease""#),
            "a value item is a module parameter, not a feature"
        );
    }

    #[test]
    fn a_case_is_named_from_its_purpose() {
        assert_eq!(case_name("TP-INIT-1"), "tp_init_1");
        assert_eq!(case_alias("TP-INIT-1"), "TpInit1");
        assert_eq!(case_path("TP-KA-1"), "cases/tp_ka_1.scxml");
    }

    #[test]
    fn a_selection_is_written_as_a_presence_condition() {
        let s = Selection::parse("T-UNICAST and T-INITIATOR and T-STREAM-LINK").unwrap();
        assert_eq!(
            presence_condition(&s).unwrap(),
            "all(t-unicast, t-initiator, t-stream-link)"
        );
        let s = Selection::parse("T-UNICAST and (T-MCAST or T-PATCH)").unwrap();
        assert_eq!(
            presence_condition(&s).unwrap(),
            "all(t-unicast, any(t-mcast, t-patch))"
        );
        let s = Selection::parse("T-MCAST").unwrap();
        assert_eq!(presence_condition(&s).unwrap(), "t-mcast");
        let s = Selection::parse("T-UNICAST and not T-MCAST").unwrap();
        assert!(presence_condition(&s)
            .unwrap_err()
            .contains("negation-free"));
    }

    #[test]
    fn a_realised_part_gives_one_execution_per_purpose() {
        let (suite, structure) = committed();
        let ats = AtsFile::parse(ATS_FIXTURE).unwrap();
        let doc = suite_document(&suite, &structure, &ats).unwrap();
        assert!(doc.contains(
            r#"<sce:import kind="test-case" src="cases/tp_init_1.scxml" as="TpInit1"/>"#
        ));
        assert!(doc.contains(
            r#"<sce:execute test-case="TpInit1" guard="60s" requires="all(t-unicast, t-initiator, t-stream-link)"/>"#
        ));
        assert!(
            doc.contains(r#"<sce:execute test-case="TpJoin1" guard="60s" requires="t-mcast"/>"#)
        );
        let (_, transport) = structure
            .purposes
            .iter()
            .find(|(_, file)| file.part == "transport")
            .unwrap();
        assert_eq!(
            doc.matches("<sce:execute ").count(),
            transport.purposes.len()
        );
        assert!(!doc.contains("TpPush1"), "a part not realised has no case");
    }

    #[test]
    fn a_purpose_selection_joins_its_configuration_s() {
        let (suite, structure) = committed();
        let ats = AtsFile::parse(&edit(ATS_FIXTURE, r#"["transport"]"#, r#"["network"]"#)).unwrap();
        let doc = suite_document(&suite, &structure, &ats).unwrap();
        assert!(doc.contains(
            r#"<sce:execute test-case="TpReq1" guard="60s" requires="all(t-unicast, t-initiator, t-stream-link, n-queryable)"/>"#
        ));
    }

    #[test]
    fn a_guard_of_its_own_replaces_the_default() {
        let (suite, structure) = committed();
        let text = format!("{ATS_FIXTURE}\n[guards]\n\"TP-KA-1\" = \"120s\"\n");
        let ats = AtsFile::parse(&text).unwrap();
        let doc = suite_document(&suite, &structure, &ats).unwrap();
        assert!(doc.contains(r#"<sce:execute test-case="TpKa1" guard="120s""#));
        assert!(doc.contains(r#"<sce:execute test-case="TpInit1" guard="60s""#));
    }

    #[test]
    fn a_realised_selection_with_not_is_refused() {
        let (suite, _) = committed();
        let configurations = edit(
            CONFIGURATIONS,
            r#"selection = "T-MCAST""#,
            r#"selection = "T-MCAST and not T-PATCH""#,
        );
        let structure = Structure::parse(&configurations, PURPOSE_FILES, ASP, TMP).unwrap();
        let ats = AtsFile::parse(ATS_FIXTURE).unwrap();
        refused(
            &suite_document(&suite, &structure, &ats).unwrap_err(),
            "TP-JOIN-1: uses not, and a presence condition is negation-free",
        );
        // The part that holds the purpose is not realised, so nothing reads its selection.
        let ats = AtsFile::parse(&edit(ATS_FIXTURE, r#"["transport"]"#, "[]")).unwrap();
        assert!(suite_document(&suite, &structure, &ats).is_ok());
    }

    #[test]
    fn the_ats_file_is_held_to_its_form() {
        let (_, structure) = committed();
        let check = |text: &str| check_ats(&structure, &AtsFile::parse(text).unwrap());
        refused(
            &check(&edit(ATS_FIXTURE, r#"["transport"]"#, r#"["scouting"]"#)),
            "realises the part scouting, which no purpose file is",
        );
        refused(
            &check(&edit(
                ATS_FIXTURE,
                r#"["transport"]"#,
                r#"["transport", "transport"]"#,
            )),
            "names the part transport twice",
        );
        refused(
            &check(&edit(ATS_FIXTURE, r#""60s""#, r#""60""#)),
            "the guard 60 is not a duration",
        );
        refused(
            &check(&edit(ATS_FIXTURE, r#""60s""#, r#""0ms""#)),
            "the guard 0ms is not a duration",
        );
        refused(
            &check(&format!(
                "{ATS_FIXTURE}\n[guards]\n\"TP-PUSH-1\" = \"5s\"\n"
            )),
            "a guard for TP-PUSH-1, which is no purpose the suite realises",
        );
        refused(
            &check(&format!("{ATS_FIXTURE}\n[guards]\n\"TP-KA-1\" = \"5 s\"\n")),
            "the guard 5 s of TP-KA-1 is not a duration",
        );
        refused(
            &check(&edit(
                ATS_FIXTURE,
                "format_version = 2",
                "format_version = 1",
            )),
            "not wz-conformance-ats version 2",
        );
        assert!(check(ATS_FIXTURE).is_empty());
    }

    #[test]
    fn a_realised_purpose_gives_its_execution_alone() {
        let (suite, structure) = committed();
        let ats = AtsFile::parse(ONE_PURPOSE).unwrap();
        assert!(check_ats(&structure, &ats).is_empty());
        let doc = suite_document(&suite, &structure, &ats).unwrap();
        assert!(doc.contains(
            r#"<sce:import kind="test-case" src="cases/tp_init_1.scxml" as="TpInit1"/>"#
        ));
        assert!(doc.contains(
            r#"<sce:execute test-case="TpInit1" guard="60s" requires="all(t-unicast, t-initiator, t-stream-link)"/>"#
        ));
        assert_eq!(doc.matches("<sce:execute ").count(), 1);
        assert!(!doc.contains("TpInit2"), "a purpose not named has no case");
    }

    #[test]
    fn a_purpose_named_alone_is_held_to_the_purposes() {
        let (_, structure) = committed();
        let check = |text: &str| check_ats(&structure, &AtsFile::parse(text).unwrap());
        refused(
            &check(&edit(ONE_PURPOSE, r#"["TP-INIT-1"]"#, r#"["TP-INIT-0"]"#)),
            "realises the purpose TP-INIT-0, which no purpose file states",
        );
        refused(
            &check(&edit(
                ONE_PURPOSE,
                r#"["TP-INIT-1"]"#,
                r#"["TP-INIT-1", "TP-INIT-1"]"#,
            )),
            "names the purpose TP-INIT-1 twice",
        );
        refused(
            &check(&edit(ONE_PURPOSE, "parts = []", r#"parts = ["transport"]"#)),
            "realises the purpose TP-INIT-1, whose part transport it realises whole",
        );
        assert!(check(&format!(
            "{ONE_PURPOSE}\n[guards]\n\"TP-INIT-1\" = \"5s\"\n"
        ))
        .is_empty());
        refused(
            &check(&format!(
                "{ONE_PURPOSE}\n[guards]\n\"TP-INIT-2\" = \"5s\"\n"
            )),
            "a guard for TP-INIT-2, which is no purpose the suite realises",
        );
    }

    #[test]
    fn the_committed_cases_are_the_realised_purposes() {
        let (_, structure) = committed();
        let ats = AtsFile::committed().unwrap();
        let check = check_cases(
            &wz_codegen_build::data_dir("conformance/suite/ats"),
            &structure,
            &ats,
        );
        assert!(check.violations.is_empty(), "{:#?}", check.violations);
        assert_eq!(check.cases, SUITE_DOCUMENT.matches("<sce:execute ").count());
        assert!(check.cases >= 1, "{check:?}");
    }

    #[test]
    fn a_missing_misnamed_or_unrealised_case_is_refused() {
        let (_, structure) = committed();
        let dir = wz_codegen_build::ScratchDir::new("ats-cases");
        std::fs::create_dir_all(dir.path().join(CASES_DIR)).unwrap();
        let case = |file: &str, kind: &str, name: &str| {
            let text = format!(
                "<scxml xmlns=\"http://www.w3.org/2005/07/scxml\" \
                 xmlns:sce=\"http://sce.dev/ext\" version=\"1.0\" \
                 sce:kind=\"{kind}\" name=\"{name}\"/>"
            );
            std::fs::write(dir.path().join(CASES_DIR).join(file), text).unwrap();
        };
        case("tp_init_1.scxml", "test-case", "tp_init_one");
        case("tp_init_3.scxml", "test-component", "tp_init_3");
        case("tp_ka_1.scxml", "test-case", "tp_ka_1");
        let ats = AtsFile::parse(&edit(
            ONE_PURPOSE,
            r#"["TP-INIT-1"]"#,
            r#"["TP-INIT-1", "TP-INIT-2", "TP-INIT-3"]"#,
        ))
        .unwrap();
        let check = check_cases(dir.path(), &structure, &ats);
        assert_eq!(check.cases, 2, "{check:?}");
        assert_eq!(check.violations.len(), 4, "{:#?}", check.violations);
        refused(
            &check.violations,
            "cases/tp_init_1.scxml: is named tp_init_one, and the case of TP-INIT-1 is named tp_init_1",
        );
        refused(
            &check.violations,
            "cases/tp_init_2.scxml: the test case of TP-INIT-2, which the suite realises, cannot be read",
        );
        refused(
            &check.violations,
            "cases/tp_init_3.scxml: is of kind test-component, and a purpose's case is a test-case",
        );
        refused(
            &check.violations,
            "cases/tp_ka_1.scxml: is the case of no purpose the suite realises",
        );
    }

    #[test]
    fn a_module_parameter_takes_the_smallest_type_that_holds_its_values() {
        let (suite, _) = committed();
        let params = module_parameters(&suite).unwrap();
        let get = |id: &str| params.iter().find(|p| p.id == id).unwrap().clone();
        assert_eq!(get("T_VERSION").ty, "uint8");
        assert_eq!(get("T_VERSION").value, "9");
        assert_eq!(get("T_FSN_RES").ty, "uint8");
        assert_eq!(get("T_FSN_RES").value, "8");
        assert_eq!(get("T_BATCH_UNICAST").ty, "uint16");
        assert_eq!(get("T_BATCH_UNICAST").value, "1");
        assert_eq!(get("T_LEASE").ty, "uint32");
        assert_eq!(get("X_IUT_LEASE").ty, "uint32");
        assert_eq!(get("X_TIMER_TOLERANCE_MS").ty, "uint16");
        assert_eq!(get("T_FRAG_MAX").ty, "uint64", "no max is no upper bound");
        assert_eq!(get("X_IUT_FRAG_MAX").ty, "uint64");
        assert_eq!(get("X_IUT_LOCATORS").ty, "string[255]");
        assert_eq!(get("X_IUT_LOCATORS").value, "");
        assert_eq!(get("X_TEST_METHOD").ty, "string[11]");
        assert_eq!(get("X_TEST_METHOD").value, "coordinated");
        assert!(
            params.iter().all(|p| p.id != "T_UNICAST"),
            "a support item is a feature"
        );
    }

    #[test]
    fn an_item_with_no_type_of_a_module_parameter_is_refused() {
        let suite = Suite::parse(
            crate::REQUIREMENT_FILES,
            &edit(crate::PICS, r#"values = ["9"]"#, r#"values = ["nine"]"#),
            crate::PIXIT,
        )
        .unwrap();
        refused(
            &module_parameters(&suite).unwrap_err(),
            "pics.toml: T-VERSION: a value that is not an unsigned integer",
        );
        let suite = Suite::parse(
            crate::REQUIREMENT_FILES,
            crate::PICS,
            &edit(crate::PIXIT, "max_bytes = 255\n", ""),
        )
        .unwrap();
        refused(
            &module_parameters(&suite).unwrap_err(),
            "pixit.toml: X-IUT-LOCATORS: a text item states no max_bytes",
        );
    }
}
