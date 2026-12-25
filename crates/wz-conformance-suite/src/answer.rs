// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A wz build's PICS, read from its conformance statement.
//!
//! The statement, which a build derives from the configuration it was built with, lists every
//! capability of the build's ABI with whether the build has it, every limit and policy with its
//! value, and the ABI's protocol facts. The answer file says which of those answers which PICS
//! item; [`answer()`] applies it. An item whose value the implementation reads from its
//! configuration when a session opens is answered by the test environment's PIXIT instead
//! ([`resolve()`]).
//! The catalogue is what the answer file is checked against: the capabilities, limits, policies
//! and protocol facts `deploy/wz-config.toml` declares.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{
    AnswerFile, AnswerKind, CitedAnswers, PicsProforma, WZ_CONFIG, WZ_RUST_MANIFEST,
    WZ_RUST_UPPER_TESTER_MANIFEST,
};

/// The `abi` of a row that answers for zenoh's Rust API.
pub(crate) const RUST_API: &str = "rust";

/// The committed pin of the protocol facts, `crates/wz-conformance-suite/facts_pin.toml`.
pub const FACTS_PIN: &str = include_str!("../facts_pin.toml");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinFile {
    pin: Vec<Pin>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    catalog_version: u64,
    facts_digest: String,
}

/// Every violation of the facts pin against a declaration: the pin's versions increase, and its
/// last row is the declaration's catalogue version with the digest of the declaration's facts.
/// The facts moving while the version stays is the violation the pin exists for.
pub fn check_facts_pin(pin_text: &str, declaration: &str) -> Vec<String> {
    let mut out = Vec::new();
    let pins: PinFile = match toml::from_str(pin_text) {
        Ok(pins) => pins,
        Err(e) => return vec![format!("facts_pin.toml: {e}")],
    };
    let catalogue = match Catalogue::parse(declaration) {
        Ok(catalogue) => catalogue,
        Err(e) => return vec![e],
    };
    let version = toml::from_str::<toml::Table>(declaration)
        .ok()
        .and_then(|t| t.get("catalog_version").and_then(toml::Value::as_integer))
        .and_then(|v| u64::try_from(v).ok());
    let Some(version) = version else {
        return vec!["the declaration has no catalog_version that is a count".to_string()];
    };
    for pair in pins.pin.windows(2) {
        if pair[1].catalog_version <= pair[0].catalog_version {
            out.push(format!(
                "facts_pin.toml: catalogue version {} follows {}; the rows increase",
                pair[1].catalog_version, pair[0].catalog_version
            ));
        }
    }
    let digest = facts_digest(&catalogue.facts);
    match pins.pin.last() {
        None => out.push("facts_pin.toml: pins nothing".to_string()),
        Some(last) if last.catalog_version == version && last.facts_digest != digest => {
            out.push(format!(
                "the protocol facts changed and catalog_version is still {version}: raise it, \
                 and pin the facts at the new version with {digest}"
            ))
        }
        Some(last) if last.catalog_version < version => out.push(format!(
            "catalog_version is {version} and the facts are pinned at {}: add the row \
             catalog_version = {version}, facts_digest = {digest}",
            last.catalog_version
        )),
        Some(last) if last.catalog_version > version => out.push(format!(
            "facts_pin.toml pins catalogue version {}, which the declaration ({version}) has not \
             reached",
            last.catalog_version
        )),
        Some(_) => {}
    }
    out
}

/// A capability of the declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueCapability {
    /// The ABIs whose statements list it.
    pub abis: Vec<String>,
    /// Whether a build that names nothing has it.
    pub default_on: bool,
}

/// A policy of the declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CataloguePolicy {
    /// Every value it can take: its choices, or `off` and `on` for a bool.
    pub values: Vec<String>,
    pub default: String,
    /// Its value in each original's own build that has one other than `default`.
    pub original_defaults: BTreeMap<String, String>,
    /// The capability whose code it turns on: a build without it runs the first of `values`.
    pub capability: Option<String>,
}

/// The original each answered ABI stands in for, whose policy values its build opens at.
const ORIGINALS: &[(&str, &str)] = &[
    ("pico", "zenoh-pico"),
    ("c", "zenoh-c"),
    (RUST_API, "zenoh"),
];

impl CataloguePolicy {
    /// The value a build of `abi` that states none runs it at, where `capabilities` says what the
    /// build has: the rule a build's own statement is made by (`crates/wz-conformance-build`).
    fn unstated(&self, abi: &str, capabilities: &BTreeMap<String, bool>) -> String {
        if let (Some(capability), Some(first)) = (&self.capability, self.values.first()) {
            if capabilities.get(capability) == Some(&false) {
                return first.clone();
            }
        }
        ORIGINALS
            .iter()
            .find(|(of, _)| *of == abi)
            .and_then(|(_, original)| self.original_defaults.get(*original))
            .unwrap_or(&self.default)
            .clone()
    }
}

/// A protocol fact of the declaration: what a session of an ABI states that no switch moves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueFact {
    /// The fact's value for each ABI that has it.
    pub values: BTreeMap<String, String>,
    /// Each file of this tree, with a text that must occur in it.
    pub holds: Vec<(String, String)>,
    /// Each file of this tree, with a text that must not occur in it.
    pub lacks: Vec<(String, String)>,
}

/// A `holds` or `lacks` entry, `<file of this tree> @ <text>`, as its two halves.
fn fact_entry(id: &str, entry: &str) -> Result<(String, String), String> {
    match entry.split_once(" @ ") {
        Some((path, text)) if !path.is_empty() && !text.is_empty() && !path.starts_with('/') => {
            Ok((path.to_string(), text.to_string()))
        }
        _ => Err(format!(
            "protocol fact {id}: {entry:?} is not <file of this tree> @ <text>"
        )),
    }
}

/// The canonical form of the facts' values: each fact by id, each with its ABIs' values by ABI,
/// as `id:abi=value,abi=value` joined by `;`. What holds a fact is evidence and is left out; a
/// change of it is not a change of the fact.
pub fn facts_canonical(facts: &BTreeMap<String, CatalogueFact>) -> String {
    facts
        .iter()
        .map(|(id, fact)| {
            let values: Vec<String> = fact
                .values
                .iter()
                .map(|(abi, value)| format!("{abi}={value}"))
                .collect();
            format!("{id}:{}", values.join(","))
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// `sha256:` and the lowercase hex SHA-256 of [`facts_canonical`].
pub fn facts_digest(facts: &BTreeMap<String, CatalogueFact>) -> String {
    sha256(&facts_canonical(facts))
}

/// `sha256:` and the lowercase hex SHA-256 of `text`.
pub(crate) fn sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    let hash = Sha256::digest(text.as_bytes());
    let mut out = String::from("sha256:");
    for byte in hash {
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The ABIs a protocol fact can name, the ones whose libraries carry their statement.
const FACT_ABIS: &[&str] = &["pico", "c"];

/// The capabilities, limits, policies and protocol facts of the build declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalogue {
    pub capabilities: BTreeMap<String, CatalogueCapability>,
    /// Each limit with its default.
    pub limits: BTreeMap<String, u64>,
    pub policies: BTreeMap<String, CataloguePolicy>,
    pub facts: BTreeMap<String, CatalogueFact>,
    /// The features of wz's crate of zenoh's Rust API, each with what it turns on.
    pub rust_features: BTreeMap<String, Vec<String>>,
}

/// The features of a crate's manifest, each with what it turns on.
fn features(manifest: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    #[derive(Deserialize)]
    struct Manifest {
        features: BTreeMap<String, Vec<String>>,
    }
    toml::from_str::<Manifest>(manifest)
        .map(|manifest| manifest.features)
        .map_err(|e| format!("the manifest of the Rust API's crate: {e}"))
}

fn rows<'a>(table: &'a toml::Table, key: &str) -> Result<&'a [toml::Value], String> {
    table
        .get(key)
        .and_then(toml::Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("the declaration has no [[{key}]] rows"))
}

fn text<'a>(row: &'a toml::Value, kind: &str, key: &str) -> Result<&'a str, String> {
    row.get(key)
        .and_then(toml::Value::as_str)
        .ok_or_else(|| format!("a [[{kind}]] row has no text `{key}`"))
}

fn optional_text(row: &toml::Value, key: &str) -> Option<String> {
    row.get(key)
        .and_then(toml::Value::as_str)
        .map(str::to_string)
}

fn texts(row: &toml::Value, kind: &str, key: &str) -> Result<Vec<String>, String> {
    let list = row
        .get(key)
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("a [[{kind}]] row has no list `{key}`"))?;
    list.iter()
        .map(|v| {
            v.as_str()
                .map(str::to_string)
                .ok_or_else(|| format!("a [[{kind}]] row's `{key}` holds a value that is no text"))
        })
        .collect()
}

impl Catalogue {
    /// Reads the catalogue from a declaration's text, which names no feature of the Rust API's
    /// crate. A declaration without protocol facts has
    /// none; one with a fact that names no ABI's value, names nothing that holds it, or has an
    /// entry that is not `<file> @ <text>`, is refused.
    pub fn parse(declaration: &str) -> Result<Catalogue, String> {
        let table: toml::Table =
            toml::from_str(declaration).map_err(|e| format!("the declaration: {e}"))?;
        let mut capabilities = BTreeMap::new();
        for row in rows(&table, "capability")? {
            let id = text(row, "capability", "id")?;
            let default_on = row.get("default").and_then(toml::Value::as_str) != Some("off");
            let abis = texts(row, "capability", "abis")?;
            capabilities.insert(id.to_string(), CatalogueCapability { abis, default_on });
        }
        let mut limits = BTreeMap::new();
        for row in rows(&table, "limit")? {
            let id = text(row, "limit", "id")?;
            let default = row
                .get("default")
                .and_then(toml::Value::as_integer)
                .and_then(|v| u64::try_from(v).ok())
                .ok_or_else(|| format!("limit {id} has no default that is a count"))?;
            limits.insert(id.to_string(), default);
        }
        let mut policies = BTreeMap::new();
        for row in rows(&table, "policy")? {
            let id = text(row, "policy", "id")?;
            let values = match text(row, "policy", "kind")? {
                "bool" => vec!["off".to_string(), "on".to_string()],
                "choice" => texts(row, "policy", "choices")?,
                other => {
                    return Err(format!(
                        "policy {id} is of kind {other}, not bool or choice"
                    ))
                }
            };
            let default = text(row, "policy", "default")?.to_string();
            let original_defaults = match row.get("original_default") {
                None => BTreeMap::new(),
                Some(own) => own.clone().try_into().map_err(|e| {
                    format!("policy {id}: `original_default` is no value for each original: {e}")
                })?,
            };
            let policy = CataloguePolicy {
                values,
                default,
                original_defaults,
                capability: optional_text(row, "capability"),
            };
            policies.insert(id.to_string(), policy);
        }
        let mut facts = BTreeMap::new();
        let fact_rows = match table.get("protocol_fact") {
            None => &[][..],
            Some(_) => rows(&table, "protocol_fact")?,
        };
        for row in fact_rows {
            let id = text(row, "protocol_fact", "id")?;
            let values: BTreeMap<String, String> = FACT_ABIS
                .iter()
                .filter_map(|abi| optional_text(row, abi).map(|v| ((*abi).to_string(), v)))
                .collect();
            if values.is_empty() {
                return Err(format!("protocol fact {id} names a value for no ABI"));
            }
            let entries = |key: &str| -> Result<Vec<(String, String)>, String> {
                if row.get(key).is_none() {
                    return Ok(Vec::new());
                }
                texts(row, "protocol_fact", key)?
                    .iter()
                    .map(|entry| fact_entry(id, entry))
                    .collect()
            };
            let fact = CatalogueFact {
                values,
                holds: entries("holds")?,
                lacks: entries("lacks")?,
            };
            if fact.holds.is_empty() && fact.lacks.is_empty() {
                return Err(format!(
                    "protocol fact {id} names nothing of this tree that holds it"
                ));
            }
            facts.insert(id.to_string(), fact);
        }
        Ok(Catalogue {
            capabilities,
            limits,
            policies,
            facts,
            rust_features: BTreeMap::new(),
        })
    }

    /// The catalogue of the committed `deploy/wz-config.toml`, with the features of the committed
    /// crate of zenoh's Rust API.
    pub fn committed() -> Result<Catalogue, String> {
        Ok(Catalogue {
            rust_features: features(WZ_RUST_MANIFEST)?,
            ..Catalogue::parse(WZ_CONFIG)?
        })
    }
}

/// The part of a conformance statement the PICS is answered from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    pub abi: String,
    /// Each capability of the ABI with whether the build has it.
    pub capabilities: BTreeMap<String, bool>,
    pub limits: BTreeMap<String, u64>,
    pub policies: BTreeMap<String, String>,
    /// Each protocol fact of the ABI with its value.
    pub facts: BTreeMap<String, String>,
}

impl Statement {
    /// The statement of a build of `abi` that states nothing: each capability the ABI exports at
    /// its default, each limit at its default, each policy at the value such a build runs it at,
    /// and the ABI's protocol facts.
    pub fn defaults(catalogue: &Catalogue, abi: &str) -> Statement {
        let capabilities: BTreeMap<String, bool> = catalogue
            .capabilities
            .iter()
            .filter(|(_, cap)| cap.abis.iter().any(|a| a == abi))
            .map(|(id, cap)| (id.clone(), cap.default_on))
            .collect();
        Statement {
            abi: abi.to_string(),
            limits: catalogue.limits.clone(),
            policies: catalogue
                .policies
                .iter()
                .map(|(id, policy)| (id.clone(), policy.unstated(abi, &capabilities)))
                .collect(),
            capabilities,
            facts: catalogue
                .facts
                .iter()
                .filter_map(|(id, fact)| fact.values.get(abi).map(|v| (id.clone(), v.clone())))
                .collect(),
        }
    }

    /// What a build of wz's crate of zenoh's Rust API with `features` states: each feature of the
    /// crate with whether the build has it, itself or by another, and each policy at the value
    /// upstream's build of the crate runs.
    ///
    /// Refused: a feature the crate has not, and a build that does not run the cooperative engine,
    /// which the Rust API's rows answer for (the tokio engine is the one of a build with both).
    pub fn of_rust_build(catalogue: &Catalogue, features: &[&str]) -> Result<Statement, String> {
        let known = &catalogue.rust_features;
        let mut on = BTreeSet::new();
        let mut asked: Vec<&str> = features.to_vec();
        while let Some(feature) = asked.pop() {
            let turns_on = known
                .get(feature)
                .ok_or_else(|| format!("the crate of the Rust API has no feature {feature}"))?;
            if on.insert(feature) {
                // An entry that is no feature of the crate is a dependency's.
                asked.extend(
                    turns_on
                        .iter()
                        .map(String::as_str)
                        .filter(|entry| known.contains_key(*entry)),
                );
            }
        }
        if on.contains("engine-tokio") || !on.contains("engine-coop") {
            return Err("the build does not run the cooperative engine".to_string());
        }
        Ok(Statement {
            capabilities: known
                .keys()
                .map(|id| (id.clone(), on.contains(id.as_str())))
                .collect(),
            limits: BTreeMap::new(),
            ..Statement::defaults(catalogue, RUST_API)
        })
    }

    /// What the build of wz's crate of zenoh's Rust API states that the suite's upper tester of it
    /// is linked with, by that program's manifest.
    ///
    /// Refused: as [`Statement::of_rust_build`], and a manifest that names no build of the crate.
    pub fn of_rust_upper_tester(catalogue: &Catalogue) -> Result<Statement, String> {
        let manifest: LinksRust = toml::from_str(WZ_RUST_UPPER_TESTER_MANIFEST)
            .map_err(|e| format!("the manifest of the upper tester of the Rust API: {e}"))?;
        let features: Vec<&str> = manifest
            .dependencies
            .zenoh
            .features
            .iter()
            .map(String::as_str)
            .collect();
        Statement::of_rust_build(catalogue, &features)
    }
}

/// The manifest of a program linked with the crate of the Rust API, as far as it is read here.
#[derive(Deserialize)]
struct LinksRust {
    dependencies: RustDependency,
}

#[derive(Deserialize)]
struct RustDependency {
    zenoh: RustBuild,
}

#[derive(Deserialize)]
struct RustBuild {
    features: Vec<String>,
}

/// One PICS item's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PicsAnswer {
    Support(bool),
    Value(String),
    /// The implementation reads it from its configuration; the PIXIT item named here states it
    /// for one test environment.
    Configured(String),
    /// The statement cannot answer it; the text says what it lacks.
    Unanswered(String),
}

/// An item's answer in the item's own words: a support item's `yes` or `no`, a value item's
/// value. `None` for a word a support item does not take.
fn worded(kind: AnswerKind, word: &str) -> Option<PicsAnswer> {
    match kind {
        AnswerKind::Support => match word {
            "yes" => Some(PicsAnswer::Support(true)),
            "no" => Some(PicsAnswer::Support(false)),
            _ => None,
        },
        AnswerKind::Value => Some(PicsAnswer::Value(word.to_string())),
    }
}

/// The PICS of the build `statement` describes, by item id, read through `answers`.
///
/// Refused: an answer row the proforma has no item for, a statement that lacks a capability,
/// limit, policy or protocol fact a row reads, a policy or fact value the row's map does not
/// name, and a row that answers in none of the ways. [`crate::check_answers`] refuses all of
/// these for the committed rows before any statement is read; here they are refused again
/// because a statement is an input.
pub fn answer(
    proforma: &PicsProforma,
    answers: &AnswerFile,
    statement: &Statement,
) -> Result<BTreeMap<String, PicsAnswer>, String> {
    let mut out = BTreeMap::new();
    for row in answers.answers.iter().filter(|r| r.abi == statement.abi) {
        let item = proforma
            .items
            .iter()
            .find(|i| i.id == row.item)
            .ok_or_else(|| format!("{} is no PICS item", row.item))?;
        let value = if let Some(cap) = &row.capability {
            let supported = statement
                .capabilities
                .get(cap)
                .ok_or_else(|| format!("the statement has no capability {cap}"))?;
            PicsAnswer::Support(*supported)
        } else if let Some(limit) = &row.limit {
            let value = statement
                .limits
                .get(limit)
                .ok_or_else(|| format!("the statement has no limit {limit}"))?;
            PicsAnswer::Value(value.to_string())
        } else if let Some(policy) = &row.policy {
            let value = statement
                .policies
                .get(policy)
                .ok_or_else(|| format!("the statement has no policy {policy}"))?;
            let mapped = row.map.get(value).ok_or_else(|| {
                format!(
                    "{}: the map names no answer for {policy} = {value}",
                    row.item
                )
            })?;
            worded(item.answer, mapped).ok_or_else(|| {
                format!(
                    "{}: {policy} = {value} is no answer the item takes",
                    row.item
                )
            })?
        } else if let Some(fact) = &row.fact {
            let value = statement
                .facts
                .get(fact)
                .ok_or_else(|| format!("the statement has no protocol fact {fact}"))?;
            let word = if row.map.is_empty() {
                value
            } else {
                row.map.get(value).ok_or_else(|| {
                    format!("{}: the map names no answer for {fact} = {value}", row.item)
                })?
            };
            worded(item.answer, word).ok_or_else(|| {
                format!("{}: {fact} = {value} is no answer the item takes", row.item)
            })?
        } else if let Some(pixit) = &row.pixit {
            PicsAnswer::Configured(pixit.clone())
        } else if let Some(fixed) = &row.fixed {
            worded(item.answer, fixed)
                .ok_or_else(|| format!("{}: {fixed} is no answer the item takes", row.item))?
        } else if let Some(why) = &row.unanswered {
            PicsAnswer::Unanswered(why.clone())
        } else {
            return Err(format!("{}: the row answers in none of the ways", row.item));
        };
        out.insert(row.item.clone(), value);
    }
    Ok(out)
}

/// The PICS of the implementation `answers` is of, by item id: a value it reads from its
/// configuration is the PIXIT item's to state ([`resolve()`]).
///
/// Refused: a row the proforma has no item for, an answer the item does not take, and a row that
/// answers in none of the ways.
pub fn answer_cited(
    proforma: &PicsProforma,
    answers: &CitedAnswers,
) -> Result<BTreeMap<String, PicsAnswer>, String> {
    let mut out = BTreeMap::new();
    for row in &answers.answers {
        let item = proforma
            .items
            .iter()
            .find(|i| i.id == row.item)
            .ok_or_else(|| format!("{} is no PICS item", row.item))?;
        let value = match (&row.answer, &row.pixit) {
            (Some(word), None) if item.takes(word) => worded(item.answer, word),
            (Some(word), None) => {
                return Err(format!("{}: {word} is no answer the item takes", row.item))
            }
            (None, Some(pixit)) => Some(PicsAnswer::Configured(pixit.clone())),
            _ => None,
        };
        let value =
            value.ok_or_else(|| format!("{}: the row answers in none of the ways", row.item))?;
        out.insert(row.item.clone(), value);
    }
    Ok(out)
}

/// The value each PIXIT item has where nothing is configured, by the answers cited of upstream's
/// libraries.
///
/// Refused: a cited answer file that does not read, and two that take another value for one item.
pub fn configured_by_default() -> Result<BTreeMap<String, String>, String> {
    defaults_of(&CitedAnswers::committed()?)
}

fn defaults_of(cited: &[(&'static str, CitedAnswers)]) -> Result<BTreeMap<String, String>, String> {
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (file, answers) in cited {
        for row in &answers.answers {
            let (Some(pixit), Some(default)) = (&row.pixit, &row.default) else {
                continue;
            };
            let first = out.entry(pixit.clone()).or_insert_with(|| default.clone());
            if first != default {
                return Err(format!(
                    "{file}: {pixit} is {default} by default, and {first} in another file"
                ));
            }
        }
    }
    Ok(out)
}

/// `pics` with each configured answer replaced by the value one test environment's PIXIT states
/// for it (`pixit`, by PIXIT item id).
///
/// Refused: a configured answer whose PIXIT item the environment does not state, and a stated
/// value the PICS item does not admit. The other answers pass unchanged.
pub fn resolve(
    proforma: &PicsProforma,
    pics: &BTreeMap<String, PicsAnswer>,
    pixit: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, PicsAnswer>, String> {
    let mut out = BTreeMap::new();
    for (id, answer) in pics {
        let resolved = match answer {
            PicsAnswer::Configured(from) => {
                let value = pixit.get(from).ok_or_else(|| {
                    format!("{id} is configured, and the environment states no {from}")
                })?;
                let item = proforma
                    .items
                    .iter()
                    .find(|i| i.id == *id)
                    .ok_or_else(|| format!("{id} is no PICS item"))?;
                let admitted = match item.answer {
                    AnswerKind::Support => value == "yes" || value == "no",
                    AnswerKind::Value => item.admits(value),
                };
                if !admitted {
                    return Err(format!("{id}: {from} = {value} is not an answer it admits"));
                }
                worded(item.answer, value).ok_or_else(|| format!("{id}: {value} is no answer"))?
            }
            other => other.clone(),
        };
        out.insert(id.clone(), resolved);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::{CitedAnswers, Suite};

    #[test]
    fn the_unconfigured_values_are_those_every_cited_file_agrees_on() {
        let defaults = configured_by_default().unwrap();
        assert_eq!(defaults["X-IUT-LEASE"], "10000");
        assert_eq!(defaults["X-IUT-BATCH-MCAST"], "8192");
        let mut cited = CitedAnswers::committed().unwrap();
        let (file, last) = cited.last_mut().unwrap();
        let lease = last.answers.iter_mut().find(|row| row.item == "T-LEASE");
        let lease = lease.unwrap();
        assert_eq!(lease.pixit.as_deref(), Some("X-IUT-LEASE"), "{file}");
        lease.default = Some("1".into());
        let why = format!("{file}: X-IUT-LEASE is 1 by default, and 10000 in another file");
        assert_eq!(defaults_of(&cited), Err(why));
    }

    fn committed() -> (PicsProforma, AnswerFile, Catalogue) {
        (
            Suite::committed().unwrap().pics,
            AnswerFile::committed_wz().unwrap(),
            Catalogue::committed().unwrap(),
        )
    }

    #[test]
    fn the_catalogue_reads_the_declaration() {
        let catalogue = Catalogue::committed().unwrap();
        let mcast = &catalogue.capabilities["multicast-transport"];
        assert!(mcast.abis.iter().any(|a| a == "pico"));
        assert!(mcast.default_on);
        assert!(!catalogue.capabilities["admin-space"].default_on);
        assert_eq!(catalogue.limits["PICO_UNICAST_BATCH_BYTES"], 2048);
        let sn = &catalogue.policies["sn-resolution"];
        assert_eq!(sn.default, "bits-32");
        assert!(sn.values.iter().any(|v| v == "bits-8"));
        let interest = &catalogue.policies["interest-answer"];
        assert_eq!(interest.capability.as_deref(), Some("interest-answer"));
        assert_eq!(interest.original_defaults["zenoh-c"], "on");
        assert_eq!(
            catalogue.policies["targeted-query"].values,
            ["off".to_string(), "on".to_string()]
        );
        assert_eq!(catalogue.facts["patch"].values["pico"], "1");
        assert!(!catalogue.facts["batch-compression"]
            .values
            .contains_key("c"));
    }

    #[test]
    fn every_protocol_fact_is_held_by_the_files_it_names() {
        // The facts name files across the crates, so the test declares the directory whole.
        let root = wz_codegen_build::data_dir("crates");
        let catalogue = Catalogue::committed().unwrap();
        assert!(!catalogue.facts.is_empty());
        let read = |id: &str, path: &str| {
            let within = path
                .strip_prefix("crates/")
                .unwrap_or_else(|| panic!("{id}: {path} is outside the declared crates/"));
            std::fs::read_to_string(root.join(within))
                .unwrap_or_else(|e| panic!("{id}: {path}: {e}"))
        };
        for (id, fact) in &catalogue.facts {
            for (path, text) in &fact.holds {
                assert!(
                    read(id, path).contains(text.as_str()),
                    "{id}: {text:?} is gone from {path}"
                );
            }
            for (path, text) in &fact.lacks {
                assert!(
                    !read(id, path).contains(text.as_str()),
                    "{id}: {text:?} is in {path}"
                );
            }
        }
    }

    #[test]
    fn a_malformed_protocol_fact_is_refused() {
        let base = crate::WZ_CONFIG;
        let no_check = base.replacen(
            "holds = [\"crates/wz-session-core/src/extpatch.rs @ pub const CURRENT_PATCH: u8 = 1;\"]\n",
            "",
            1,
        );
        assert_ne!(no_check, base);
        let err = Catalogue::parse(&no_check).unwrap_err();
        assert!(
            err.contains("names nothing of this tree that holds it"),
            "{err}"
        );

        let no_at = base.replacen(
            "crates/wz-session-core/src/extpatch.rs @ pub const",
            "crates/wz-session-core/src/extpatch.rs pub const",
            1,
        );
        assert_ne!(no_at, base);
        let err = Catalogue::parse(&no_at).unwrap_err();
        assert!(err.contains("is not <file of this tree> @ <text>"), "{err}");

        let no_abi = base.replacen("pico = \"1\"\nc = \"1\"\n", "", 1);
        assert_ne!(no_abi, base);
        let err = Catalogue::parse(&no_abi).unwrap_err();
        assert!(err.contains("names a value for no ABI"), "{err}");
    }

    #[test]
    fn the_facts_are_pinned_at_the_catalogue_version() {
        let found = check_facts_pin(FACTS_PIN, crate::WZ_CONFIG);
        assert!(found.is_empty(), "{found:#?}");
    }

    #[test]
    fn a_fact_that_moves_without_the_catalogue_version_is_refused() {
        let base = crate::WZ_CONFIG;
        let moved = base.replacen(
            "id = \"patch\"\npico = \"1\"",
            "id = \"patch\"\npico = \"0\"",
            1,
        );
        assert_ne!(moved, base);
        let found = check_facts_pin(FACTS_PIN, &moved);
        assert!(
            found
                .iter()
                .any(|v| v.contains("the protocol facts changed and catalog_version is still 2")),
            "{found:#?}"
        );

        let raised = moved.replacen("catalog_version = 2\n", "catalog_version = 3\n", 1);
        assert_ne!(raised, moved);
        let found = check_facts_pin(FACTS_PIN, &raised);
        assert!(
            found
                .iter()
                .any(|v| v.contains("add the row catalog_version = 3")),
            "{found:#?}"
        );

        let digest = facts_digest(&Catalogue::parse(&raised).unwrap().facts);
        let pinned =
            format!("{FACTS_PIN}\n[[pin]]\ncatalog_version = 3\nfacts_digest = \"{digest}\"\n");
        let found = check_facts_pin(&pinned, &raised);
        assert!(
            found.is_empty(),
            "a new row for the new version settles it: {found:#?}"
        );

        let backwards =
            format!("{FACTS_PIN}\n[[pin]]\ncatalog_version = 1\nfacts_digest = \"{digest}\"\n");
        let found = check_facts_pin(&backwards, base);
        assert!(
            found.iter().any(|v| v.contains("the rows increase")),
            "{found:#?}"
        );
    }

    #[test]
    fn the_facts_canonical_form_is_by_id_then_abi() {
        let catalogue = Catalogue::committed().unwrap();
        let canonical = facts_canonical(&catalogue.facts);
        assert!(
            canonical.starts_with("batch-compression:pico=no;patch:c=1,pico=1;"),
            "{canonical}"
        );
        let mut moved = catalogue.facts.clone();
        moved
            .get_mut("patch")
            .unwrap()
            .values
            .insert("c".into(), "0".into());
        assert_ne!(facts_digest(&moved), facts_digest(&catalogue.facts));
        let mut evidence = catalogue.facts.clone();
        evidence.get_mut("patch").unwrap().holds.clear();
        assert_eq!(
            facts_digest(&evidence),
            facts_digest(&catalogue.facts),
            "what holds a fact is not the fact"
        );
    }

    #[test]
    fn a_policy_nobody_states_is_the_original_s_and_folds_without_its_capability() {
        let catalogue = Catalogue::committed().unwrap();
        let of = |policy: &str, abi, capabilities: &[(&str, bool)]| {
            let has = capabilities.iter().map(|(id, on)| (id.to_string(), *on));
            catalogue.policies[policy].unstated(abi, &has.collect())
        };
        let built = [("interest-answer", true)];
        assert_eq!(of("interest-answer", "c", &built), "on");
        assert_eq!(of("interest-answer", RUST_API, &[]), "on");
        assert_eq!(of("interest-answer", "pico", &built), "off");
        let without = [("interest-answer", false)];
        assert_eq!(of("interest-answer", "c", &without), "off");
        assert_eq!(of("sn-resolution", "c", &[]), "bits-32");
    }

    /// zenoh-pico answers no Interest, and wz's pico library has the policy that answers off,
    /// whatever capability its build has.
    #[test]
    fn a_support_item_is_answered_by_the_policy_that_decides_it() {
        let (pics, answers, catalogue) = committed();
        let mut pico = Statement::defaults(&catalogue, "pico");
        let interest = |statement: &Statement| {
            answer(&pics, &answers, statement).map(|pics| pics["N-INTEREST"].clone())
        };
        assert_eq!(interest(&pico), Ok(PicsAnswer::Support(false)));
        let state = |statement: &mut Statement, value: &str| {
            let policy = statement.policies.get_mut("interest-answer").unwrap();
            *policy = value.to_string();
        };
        state(&mut pico, "on");
        assert_eq!(interest(&pico), Ok(PicsAnswer::Support(true)));
        state(&mut pico, "ajar");
        let why = "N-INTEREST: the map names no answer for interest-answer = ajar";
        assert_eq!(interest(&pico), Err(why.to_string()));

        let mut worded = answers.clone();
        for row in &mut worded.answers {
            if row.item == "N-INTEREST" && row.abi == "c" {
                row.map.insert("on".into(), "maybe".into());
            }
        }
        let c = Statement::defaults(&catalogue, "c");
        let why = "N-INTEREST: interest-answer = on is no answer the item takes";
        assert_eq!(answer(&pics, &worded, &c), Err(why.to_string()));
    }

    #[test]
    fn a_default_pico_build_answers_from_its_statement() {
        let (pics, answers, catalogue) = committed();
        let pico = answer(&pics, &answers, &Statement::defaults(&catalogue, "pico")).unwrap();
        assert_eq!(pico.len(), pics.items.len(), "every item answered once");
        assert_eq!(pico["T-FSN-RES"], PicsAnswer::Value("32".into()));
        assert_eq!(pico["T-BATCH-UNICAST"], PicsAnswer::Value("2048".into()));
        assert_eq!(pico["T-LEASE"], PicsAnswer::Value("10000".into()));
        assert_eq!(pico["T-MCAST"], PicsAnswer::Support(true));
        assert_eq!(pico["T-UNICAST"], PicsAnswer::Support(true));
        assert_eq!(pico["T-VERSION"], PicsAnswer::Value("9".into()));
        assert_eq!(pico["T-PATCH"], PicsAnswer::Support(true));
        assert_eq!(pico["T-COMPRESSION"], PicsAnswer::Support(false));
        assert_eq!(pico["N-QUERY"], PicsAnswer::Support(true));
        assert_eq!(pico["T-ROLE-ROUTER"], PicsAnswer::Support(false));
        assert_eq!(pico["T-STREAM-LINK"], PicsAnswer::Support(true));
        assert_eq!(pico["T-RID-RES"], PicsAnswer::Value("32".into()));
        assert!(
            !pico
                .values()
                .any(|a| matches!(a, PicsAnswer::Unanswered(_))),
            "every item of a default pico build is answered: {pico:#?}"
        );
    }

    #[test]
    fn a_default_zenoh_c_build_answers_from_its_statement() {
        let (pics, answers, catalogue) = committed();
        let c = answer(&pics, &answers, &Statement::defaults(&catalogue, "c")).unwrap();
        assert_eq!(c.len(), pics.items.len(), "every item answered once");
        assert_eq!(c["T-ROLE-ROUTER"], PicsAnswer::Support(true));
        assert_eq!(c["T-COMPRESSION"], PicsAnswer::Support(true));
        assert_eq!(c["T-PATCH"], PicsAnswer::Support(true));
        assert_eq!(
            c["T-BATCH-UNICAST"],
            PicsAnswer::Configured("X-IUT-BATCH-UNICAST".into())
        );
    }

    /// A build of the Rust API is a drop-in for upstream's default build, which has the same links,
    /// so the two answer every item alike.
    #[test]
    fn a_rust_build_answers_as_upstream_s_does() {
        let (pics, answers, catalogue) = committed();
        let statement = Statement::of_rust_build(
            &catalogue,
            &["engine-coop", "transport_tcp", "transport_udp"],
        )
        .unwrap();
        let rust = answer(&pics, &answers, &statement).unwrap();
        let cited = CitedAnswers::committed().unwrap();
        let (_, upstream) = cited
            .iter()
            .find(|(_, cited)| cited.implementation == "zenoh")
            .expect("upstream's answers");
        assert_eq!(rust, answer_cited(&pics, upstream).unwrap());
    }

    /// zenoh-c opens the sessions of the crate, built with the features its default build has too, so
    /// it answers as the crate does, and wz's C library, a drop-in for it, answers alike.
    #[test]
    fn a_zenoh_c_build_answers_as_upstream_s_does() {
        let (pics, answers, catalogue) = committed();
        let cited = CitedAnswers::committed().unwrap();
        let upstream = |name| {
            let of = cited.iter().find(|(_, cited)| cited.implementation == name);
            answer_cited(&pics, &of.expect("upstream's answers").1).unwrap()
        };
        let wz = answer(&pics, &answers, &Statement::defaults(&catalogue, "c")).unwrap();
        assert_eq!(wz, upstream("zenoh-c"));
        assert_eq!(upstream("zenoh-c"), upstream("zenoh"));
    }

    #[test]
    fn the_upper_tester_s_build_of_the_rust_api_has_the_links_of_the_configurations() {
        let (pics, answers, catalogue) = committed();
        let of = |statement| answer(&pics, &answers, &statement).unwrap();
        let links = ["T-DGRAM-LINK", "T-MCAST", "T-STREAM-LINK"];
        let rust = of(Statement::of_rust_upper_tester(&catalogue).unwrap());
        assert_eq!(
            links.map(|item| &rust[item]),
            [&PicsAnswer::Support(true); 3]
        );
        assert_eq!(rust["T-ROLE-ROUTER"], PicsAnswer::Support(true));
        let streams = ["engine-coop", "transport_tcp"];
        let streams = of(Statement::of_rust_build(&catalogue, &streams).unwrap());
        assert_eq!(
            links.map(|item| &streams[item]),
            [false, false, true].map(PicsAnswer::Support).each_ref()
        );
    }

    #[test]
    fn a_rust_build_has_what_its_features_bring() {
        let catalogue = Catalogue::committed().unwrap();
        let app = Statement::of_rust_build(&catalogue, &["app-transport"]).unwrap();
        assert!(app.capabilities["engine-coop"], "by app-transport");
        assert!(!app.capabilities["transport_udp"]);

        let refused =
            |features: &[&str]| Statement::of_rust_build(&catalogue, features).unwrap_err();
        assert_eq!(
            refused(&["engine-coop", "no-such-link"]),
            "the crate of the Rust API has no feature no-such-link"
        );
        for other in [
            &["transport_tcp"][..],
            &["engine-coop", "engine-tokio"],
            &["default"],
        ] {
            assert_eq!(
                refused(other),
                "the build does not run the cooperative engine",
                "{other:?}"
            );
        }
    }

    #[test]
    fn a_cited_answer_file_answers_every_item() {
        let (pics, _, _) = committed();
        let cited = CitedAnswers::committed().unwrap();
        let of = |name| &cited.iter().find(|(file, _)| *file == name).unwrap().1;
        let zenoh = answer_cited(&pics, of("answers/zenoh.toml")).unwrap();
        assert_eq!(zenoh.len(), pics.items.len());
        assert_eq!(zenoh["T-ROLE-ROUTER"], PicsAnswer::Support(true));
        assert_eq!(zenoh["T-FSN-RES"], PicsAnswer::Value("32".into()));
        assert_eq!(
            zenoh["T-LEASE"],
            PicsAnswer::Configured("X-IUT-LEASE".into())
        );
        let pico = answer_cited(&pics, of("answers/zenoh-pico.toml")).unwrap();
        assert_eq!(pico["T-ROLE-ROUTER"], PicsAnswer::Support(false));
    }

    #[test]
    fn a_cited_row_that_answers_nothing_the_item_takes_is_refused() {
        let (pics, _, _) = committed();
        let refused = |edit: &dyn Fn(&mut crate::CitedAnswer)| {
            let (_, mut answers) = CitedAnswers::committed().unwrap().remove(0);
            edit(&mut answers.answers[0]);
            answer_cited(&pics, &answers).unwrap_err()
        };
        let unknown = refused(&|row| row.item = "T-NONE".into());
        assert_eq!(unknown, "T-NONE is no PICS item");
        let maybe = refused(&|row| row.answer = Some("maybe".into()));
        assert!(maybe.contains("maybe is no answer the item takes"));
        let silent = refused(&|row| row.answer = None);
        assert!(silent.contains("answers in none of the ways"), "{silent}");
        let both = refused(&|row| row.pixit = Some("X-IUT-LEASE".into()));
        assert!(both.contains("answers in none of the ways"), "{both}");
    }

    #[test]
    fn a_configured_answer_is_resolved_from_the_environment() {
        let (pics, answers, catalogue) = committed();
        let c = answer(&pics, &answers, &Statement::defaults(&catalogue, "c")).unwrap();
        let env: BTreeMap<String, String> = [
            ("X-IUT-BATCH-UNICAST", "2048"),
            ("X-IUT-BATCH-MCAST", "8192"),
            ("X-IUT-LEASE", "10000"),
            ("X-IUT-KA-PER-LEASE", "4"),
            ("X-IUT-FRAG-MAX", "1048576"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let resolved = resolve(&pics, &c, &env).unwrap();
        assert_eq!(
            resolved["T-BATCH-UNICAST"],
            PicsAnswer::Value("2048".into())
        );
        assert_eq!(resolved["T-ROLE-ROUTER"], c["T-ROLE-ROUTER"]);
        assert!(!resolved
            .values()
            .any(|a| matches!(a, PicsAnswer::Configured(_))));

        let mut missing = env.clone();
        missing.remove("X-IUT-LEASE");
        let err = resolve(&pics, &c, &missing).unwrap_err();
        assert!(err.contains("states no X-IUT-LEASE"), "{err}");

        let mut wide = env;
        wide.insert("X-IUT-BATCH-UNICAST".into(), "70000".into());
        let err = resolve(&pics, &c, &wide).unwrap_err();
        assert!(err.contains("X-IUT-BATCH-UNICAST = 70000"), "{err}");
    }

    #[test]
    fn a_stated_value_moves_the_answer() {
        let (pics, answers, catalogue) = committed();
        let mut st = Statement::defaults(&catalogue, "pico");
        st.policies.insert("sn-resolution".into(), "bits-8".into());
        st.limits.insert("PICO_UNICAST_BATCH_BYTES".into(), 512);
        st.capabilities.insert("multicast-transport".into(), false);
        st.facts.insert("patch".into(), "0".into());
        let pico = answer(&pics, &answers, &st).unwrap();
        assert_eq!(pico["T-FSN-RES"], PicsAnswer::Value("8".into()));
        assert_eq!(pico["T-BATCH-UNICAST"], PicsAnswer::Value("512".into()));
        assert_eq!(pico["T-MCAST"], PicsAnswer::Support(false));
        assert_eq!(pico["T-PATCH"], PicsAnswer::Support(false));
    }

    #[test]
    fn a_statement_that_lacks_what_a_row_reads_is_refused() {
        let (pics, answers, catalogue) = committed();
        let mut st = Statement::defaults(&catalogue, "pico");
        st.capabilities.remove("multicast-transport");
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(err.contains("no capability multicast-transport"), "{err}");

        let mut st = Statement::defaults(&catalogue, "pico");
        st.limits.remove("PICO_LEASE_MS");
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(err.contains("no limit PICO_LEASE_MS"), "{err}");

        let mut st = Statement::defaults(&catalogue, "pico");
        st.policies.insert("sn-resolution".into(), "bits-12".into());
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(err.contains("sn-resolution = bits-12"), "{err}");

        let mut st = Statement::defaults(&catalogue, "pico");
        st.facts.remove("patch");
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(err.contains("no protocol fact patch"), "{err}");

        let mut st = Statement::defaults(&catalogue, "pico");
        st.facts.insert("patch".into(), "2".into());
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(err.contains("patch = 2"), "{err}");

        let mut st = Statement::defaults(&catalogue, "pico");
        st.facts.insert("batch-compression".into(), "maybe".into());
        let err = answer(&pics, &answers, &st).unwrap_err();
        assert!(
            err.contains("batch-compression = maybe is no answer"),
            "{err}"
        );
    }

    #[test]
    fn a_statement_of_another_abi_answers_nothing() {
        let (pics, answers, catalogue) = committed();
        let none = answer(&pics, &answers, &Statement::defaults(&catalogue, "core")).unwrap();
        assert!(none.is_empty());
    }
}
