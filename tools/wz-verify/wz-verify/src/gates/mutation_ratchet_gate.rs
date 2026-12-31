// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `mutation-ratchet`: how much of a change to the code its tests notice, held so that it can
//! only grow.
//!
//! The gate Layers C0 and Cmut of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh mutation_ratchet_gate`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's. Layer
//! Cmut runs cargo-mutants itself and hands its outcomes to `--check` and `--rows`, which read them
//! and run nothing; the mutation workflow reads its scopes with `--parts-json`.
//!
//! # The rule
//!
//! How much of a change to the code its tests notice is held so that it can only grow. A scope of
//! `deploy/mutation_ratchet.json` names a crate and files of it; Layer Cmut hands each to
//! cargo-mutants, with the features its row is measured under beside the default ones, and the
//! outcomes to `--check` and `--rows`. A scope's kill rate (caught / (caught + missed)) falling
//! below its row, or its missed count rising above it, fails, and a null row fails with the commands
//! that fill it; a run that cannot be read as a measurement is refused rather than read as clean.
//! `--declared` holds the table's scopes to the tree, and `--parts`, `--parts-json`, `--argv` and
//! `--tool-version` give the lane its cut and its commands.
//!
//! # Differences from the script
//!
//! 1. The committed table and the package manifests are read from the corpus (README, case 12);
//!    Python reads the working tree. A table named by `--table` and the outcomes files are read
//!    from the filesystem, as Python reads them.
//! 2. The selftest's fixture tree is a corpus in memory and its outcomes files are texts in
//!    memory, where Python writes both to a temporary directory; a failed assertion prints
//!    `AssertionError: <message>` on stderr and exits 1 where Python prints a traceback.
//! 3. An outcome whose `summary` is a list or an object: Python dies with a `TypeError` (an
//!    unhashable key); the port reads it as a summary it does not know.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Args, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

#[cfg(test)]
use crate::gate::{lane_file, LaneRun};
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

use super::no_heap_ratchet_gate::pyjson::{self, Pj};
use super::no_heap_ratchet_gate::{os_error, path_str};
use super::nondefault_feature_legs_gate::manifest_features;
use super::unhonoured_kind_evidence_gate::decode_error;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the location of the tree",
        "the outcomes --check or --rows names",
        "the table --table names",
    ],
};

const TABLE: &str = "deploy/mutation_ratchet.json";
/// The directory of the workspace's members. cargo-mutants copies the workspace, whose root is the
/// repository's, so its arguments and outcomes name a file by its path in the tree.
const MEMBERS: &str = "crates";

static SCOPE_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[a-z0-9][a-z0-9-]*$", pyre::NONE));
static VERSION: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\d+\.\d+\.\d+$", pyre::NONE));
static GENERATED: LazyLock<Re> = LazyLock::new(|| Re::new(r"_generated\.rs$", pyre::NONE));
static PACKAGE_SECTION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\[package\][ \t]*$(.*?)(?=^\[|\Z)", pyre::MS));
static PACKAGE_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r#"^name\s*=\s*"([^"]+)""#, pyre::M));

const TABLE_KEYS: [&str; 2] = ["cargo_mutants_version", "scopes"];
const SCOPE_KEYS: [&str; 6] = [
    "features",
    "files",
    "package",
    "row",
    "timeout_multiplier",
    "why",
];
const COUNTS: [&str; 4] = ["caught", "missed", "unviable", "timeout"];
const ROW_KEYS: [&str; 5] = ["caught", "kill_rate", "missed", "timeout", "unviable"];
/// How cargo-mutants sums up the run of one mutant, and the count it falls in.
const SUMMARY: [(&str, &str); 4] = [
    ("CaughtMutant", "caught"),
    ("MissedMutant", "missed"),
    ("Unviable", "unviable"),
    ("Timeout", "timeout"),
];

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--declared"], "declared").help("check the table itself"),
    Arg::flag(&["--parts"], "parts").help("the scope names, one a line"),
    Arg::flag(&["--parts-json"], "parts_json").help("the scope names as a JSON array"),
    Arg::flag(&["--tool-version"], "tool_version").help("the pinned cargo-mutants version"),
    Arg::value(&["--argv"], "argv")
        .metavar("SCOPE")
        .help("cargo-mutants arguments for SCOPE, NUL-separated"),
    Arg::many(&["--check"], "check")
        .metavar("OUTCOMES")
        .help("judge outcomes files"),
    Arg::many(&["--rows"], "rows")
        .metavar("OUTCOMES")
        .help("print the rows they measure"),
    Arg::value(&["--table"], "table"),
    Arg::value(&["--expect"], "expect")
        .default("")
        .help("with --check: comma-separated scopes the run covered"),
    Arg::value(&["--output"], "output")
        .help("with --argv: the directory cargo-mutants writes mutants.out in"),
    Arg::value(&["--jobs"], "jobs")
        .int()
        .default("1")
        .help("with --argv: mutants built at once"),
])
.description("hold each mutation scope to its committed row")
.groups(&[Group {
    dests: &[
        "selftest",
        "declared",
        "parts",
        "parts_json",
        "tool_version",
        "argv",
        "check",
        "rows",
    ],
    required: true,
}]);

/// A scope's four counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    caught: i128,
    missed: i128,
    unviable: i128,
    timeout: i128,
}

impl Row {
    fn judged(&self) -> i128 {
        self.caught + self.missed
    }

    /// `round(caught / judged, 4)`.
    fn kill_rate(&self) -> f64 {
        py_round4(self.caught as f64 / self.judged() as f64)
    }

    fn as_json(&self) -> Pj {
        Pj::Dict(vec![
            ("caught".to_string(), Pj::Int(self.caught)),
            ("missed".to_string(), Pj::Int(self.missed)),
            ("unviable".to_string(), Pj::Int(self.unviable)),
            ("timeout".to_string(), Pj::Int(self.timeout)),
            ("kill_rate".to_string(), Pj::Float(self.kill_rate())),
        ])
    }
}

/// `round(x, 4)`: the double nearest the exact value rounded half-even to four places.
fn py_round4(x: f64) -> f64 {
    if !x.is_finite() {
        return x;
    }
    format!("{x:.4}").parse().unwrap_or(x)
}

/// `format(x, "g")`.
fn py_g(x: f64) -> String {
    if x.is_nan() {
        return "nan".to_string();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let sci = format!("{x:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((sci.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if (-4..6).contains(&exp) {
        trim(&format!("{x:.*}", (5 - exp) as usize))
    } else {
        let sign = if exp < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exp.abs())
    }
}

#[derive(Debug, Clone)]
struct Scope {
    name: String,
    package: String,
    files: Vec<String>,
    /// What the copy is built and tested with beside the package's default features.
    features: Vec<String>,
    timeout_multiplier: f64,
    row: Option<Row>,
}

#[derive(Debug, Clone)]
struct Table {
    version: String,
    scopes: Vec<Scope>,
}

impl Table {
    fn scope(&self, name: &str) -> Option<&Scope> {
        self.scopes.iter().find(|s| s.name == name)
    }

    fn owner_of(&self) -> BTreeMap<&str, &Scope> {
        let mut out = BTreeMap::new();
        for scope in &self.scopes {
            for file in &scope.files {
                out.insert(file.as_str(), scope);
            }
        }
        out
    }
}

#[derive(Debug, Default)]
struct Measure {
    counts: [i128; 4],
    missed: Vec<String>,
}

impl Measure {
    fn row(&self) -> Row {
        let [caught, missed, unviable, timeout] = self.counts;
        Row {
            caught,
            missed,
            unviable,
            timeout,
        }
    }
}

/// Package name -> the directory of the workspace member that is it.
fn package_dirs(tree: &Corpus) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (path, entry) in tree.entries_in(&[format!("{MEMBERS}/*/Cargo.toml")]) {
        let parts: Vec<&str> = path.split('/').collect();
        if !entry.is_blob() || parts.len() != 3 || parts[0] != MEMBERS || parts[2] != "Cargo.toml" {
            continue;
        }
        let Some(text) = tree
            .file(path)
            .and_then(|f| f.bytes().ok())
            .and_then(|b| std::str::from_utf8(b).ok())
            .map(py::universal_newlines)
        else {
            continue;
        };
        let Some(section) = PACKAGE_SECTION.search(&text) else {
            continue;
        };
        if let Some(name) = PACKAGE_NAME.search(section.g(1)) {
            out.insert(name.g(1).to_string(), parts[1].to_string());
        }
    }
    out
}

/// The features the member in `dir` declares; none where its manifest does not read, which its
/// scope's features are then refused by.
fn member_features(tree: &Corpus, dir: &str) -> BTreeSet<String> {
    tree.file(&format!("{MEMBERS}/{dir}/Cargo.toml"))
        .and_then(|f| f.bytes().ok())
        .and_then(|b| std::str::from_utf8(b).ok())
        .and_then(|text| manifest_features(text).ok())
        .map(|features| features.into_keys().collect())
        .unwrap_or_default()
}

fn is_number(value: &Pj) -> bool {
    matches!(value, Pj::Int(_) | Pj::Float(_))
}

/// `set(d) == keys`.
fn has_keys(value: &Pj, keys: &[&str]) -> bool {
    let Some(items) = value.as_dict() else {
        return false;
    };
    let mut have: Vec<&str> = items.iter().map(|(k, _)| k.as_str()).collect();
    have.sort_unstable();
    have.dedup();
    let mut want = keys.to_vec();
    want.sort_unstable();
    have == want
}

fn get<'p>(value: &'p Pj, key: &str) -> &'p Pj {
    static NONE: Pj = Pj::Null;
    value.get(key).unwrap_or(&NONE)
}

/// The row, or why it is not one.
fn parse_row(row: &Pj) -> Result<Row, String> {
    if !has_keys(row, &ROW_KEYS) {
        return Err(format!("has exactly the keys {}", ROW_KEYS.join(", ")));
    }
    let mut counts = [0i128; 4];
    for (slot, key) in counts.iter_mut().zip(COUNTS) {
        match get(row, key) {
            Pj::Int(n) if *n >= 0 => *slot = *n,
            _ => return Err("counts are non-negative integers".to_string()),
        }
    }
    let [caught, missed, unviable, timeout] = counts;
    let parsed = Row {
        caught,
        missed,
        unviable,
        timeout,
    };
    if parsed.judged() == 0 {
        return Err("judges no mutant (caught + missed is 0), so it holds nothing".to_string());
    }
    let rate = get(row, "kill_rate");
    let off = rate.number().map(|r| (r - parsed.kill_rate()).abs() > 5e-7);
    if !is_number(rate) || off != Some(false) {
        return Err(format!(
            "kill_rate {} is not caught / (caught + missed) to four places, {}",
            pyjson::repr(rate),
            pyjson::float_repr(parsed.kill_rate())
        ));
    }
    Ok(parsed)
}

/// What `load_table` answers: the table, what is wrong with it, and what is not done yet.
type Loaded = (Option<Table>, Vec<String>, Vec<String>);

fn load_table(doc: &Pj, tree: &Corpus) -> Loaded {
    let mut findings = Vec::new();
    let mut notes = Vec::new();
    if !has_keys(doc, &TABLE_KEYS) {
        return (
            None,
            vec![format!(
                "{TABLE} is an object with exactly the keys {}",
                TABLE_KEYS.join(", ")
            )],
            notes,
        );
    }
    let raw_version = get(doc, "cargo_mutants_version");
    let version = match raw_version.as_str() {
        Some(v) if VERSION.match_(v).is_some() => v.to_string(),
        _ => {
            findings.push(format!(
                "cargo_mutants_version {} is not a MAJOR.MINOR.PATCH version",
                pyjson::repr(raw_version)
            ));
            String::new()
        }
    };
    let raw = match get(doc, "scopes").as_dict() {
        Some(raw) if !raw.is_empty() => raw,
        _ => {
            findings
                .push("scopes declares no scope, and a table of none measures nothing".to_string());
            return (None, findings, notes);
        }
    };
    let packages = package_dirs(tree);
    let mut owner: BTreeMap<String, String> = BTreeMap::new();
    let mut scopes: Vec<Scope> = Vec::new();
    for (name, body) in raw {
        let place = format!("scope {name}");
        if SCOPE_NAME.match_(name).is_none() {
            findings.push(format!(
                "{place}: a scope name is lowercase letters, digits and '-', which a fleet unit carries"
            ));
        }
        if !has_keys(body, &SCOPE_KEYS) {
            findings.push(format!(
                "{place}: its keys are exactly {}",
                SCOPE_KEYS.join(", ")
            ));
            continue;
        }
        let package = get(body, "package");
        let files = get(body, "files");
        let multiplier = get(body, "timeout_multiplier");
        let why = get(body, "why");
        if !why.as_str().is_some_and(|w| !py::strip(w).is_empty()) {
            findings.push(format!(
                "{place}: why says what the scope measures and why these files"
            ));
        }
        let krate = package.as_str().and_then(|p| packages.get(p));
        if krate.is_none() {
            findings.push(format!(
                "{place}: no member of {MEMBERS}/ is the package {}",
                pyjson::repr(package)
            ));
        }
        let multiplier = match multiplier {
            Pj::Int(n) if *n > 0 => *n as f64,
            // Python's `multiplier <= 0` is false for a NaN, which it lets through.
            Pj::Float(f) if f.partial_cmp(&0.0).is_none_or(|o| o == Ordering::Greater) => *f,
            _ => {
                findings.push(format!(
                    "{place}: timeout_multiplier {} is not a positive number",
                    pyjson::repr(multiplier)
                ));
                0.0
            }
        };
        let files: &[Pj] = match files.as_list() {
            Some(list) if !list.is_empty() => list,
            _ => {
                findings.push(format!("{place}: files is a list of at least one file"));
                &[]
            }
        };
        let mut kept = Vec::new();
        for path in files {
            let Some(path) = path.as_str() else {
                findings.push(format!("{place}: {} is not a path", pyjson::repr(path)));
                continue;
            };
            kept.push(path.to_string());
            if let Some(dir) =
                krate.filter(|dir| !path.starts_with(&format!("{MEMBERS}/{dir}/src/")))
            {
                findings.push(format!(
                    "{place}: {path} is not under {MEMBERS}/{dir}/src/, the package's own source"
                ));
            } else if !path.ends_with(".rs") {
                findings.push(format!("{place}: {path} is not a Rust source file"));
            } else if GENERATED.search(path).is_some() {
                findings.push(format!(
                    "{place}: {path} is generated; a test it lacks is owed by the source it is \
                     generated from, so it is not a scope's file"
                ));
            } else if tree.file(path).is_none() {
                findings.push(format!("{place}: {path} does not exist"));
            }
            if let Some(first) = owner.get(path) {
                findings.push(format!(
                    "{place}: {path} is also in scope {first}, and a mutant is counted by one scope"
                ));
            } else {
                owner.insert(path.to_string(), name.clone());
            }
        }
        let mut features = Vec::new();
        match get(body, "features").as_list() {
            None => findings.push(format!(
                "{place}: features is a list, empty where the default features compile every body"
            )),
            Some(list) => {
                let declared = krate.map(|dir| member_features(tree, dir));
                for feature in list {
                    let known = feature.as_str().filter(|name| {
                        declared
                            .as_ref()
                            .is_none_or(|declared| declared.contains(*name))
                    });
                    match known {
                        Some(name) => features.push(name.to_string()),
                        None => findings.push(format!(
                            "{place}: {} is no feature of the package",
                            pyjson::repr(feature)
                        )),
                    }
                }
            }
        }
        let mut row = None;
        let raw_row = get(body, "row");
        if raw_row.is_null() {
            notes.push(format!("{place}: no row yet, never measured"));
        } else {
            match parse_row(raw_row) {
                Ok(parsed) => row = Some(parsed),
                Err(why_not) => findings.push(format!("{place}: its row {why_not}")),
            }
        }
        scopes.retain(|s| s.name != *name);
        scopes.push(Scope {
            name: name.clone(),
            package: package.as_str().unwrap_or("").to_string(),
            files: kept,
            features,
            timeout_multiplier: multiplier,
            row,
        });
    }
    (Some(Table { version, scopes }), findings, notes)
}

/// A file's text as `path.read_text(encoding="utf-8")` reads it, or the error's text.
fn read_text(bytes: Result<Vec<u8>, String>) -> Result<String, String> {
    let bytes = bytes?;
    match std::str::from_utf8(&bytes) {
        Ok(text) => Ok(py::universal_newlines(text)),
        Err(e) => Err(decode_error(&bytes, e)),
    }
}

fn parse_json(text: Result<String, String>) -> Result<Pj, String> {
    pyjson::loads(&text?, None).map_err(|e| e.to_string())
}

fn read_table(shown: &str, bytes: Result<Vec<u8>, String>, tree: &Corpus) -> Loaded {
    match parse_json(read_text(bytes)) {
        Ok(doc) => load_table(&doc, tree),
        Err(err) => (
            None,
            vec![format!("{shown} is unreadable ({err})")],
            Vec::new(),
        ),
    }
}

/// Where a mutant is and what it changes, as a line a person can act on.
fn describe(mutant: &Pj) -> String {
    if let Pj::Str(name) = get(mutant, "name") {
        if !name.is_empty() {
            return name.clone();
        }
    }
    let dict_or_empty = |v: &Pj| {
        if v.as_dict().is_some() {
            v.clone()
        } else {
            Pj::Dict(Vec::new())
        }
    };
    let span = dict_or_empty(get(mutant, "span"));
    let start = dict_or_empty(get(&span, "start"));
    let function = dict_or_empty(get(mutant, "function"));
    let or_mark = |v: Option<&Pj>| v.map_or("?".to_string(), pyjson::str_of);
    let place = format!(
        "{}:{}:{}",
        pyjson::str_of(get(mutant, "file")),
        or_mark(start.get("line")),
        or_mark(start.get("column"))
    );
    let function_name = get(&function, "function_name");
    let within = if truthy(function_name) {
        format!(" in {}", pyjson::str_of(function_name))
    } else {
        String::new()
    };
    format!(
        "{place}: {} replaced with {}{within}",
        or_mark(mutant.get("genre")),
        pyjson::repr(get(mutant, "replacement"))
    )
}

/// Python's truth of a JSON value.
fn truthy(value: &Pj) -> bool {
    match value {
        Pj::Null => false,
        Pj::Bool(b) => *b,
        Pj::Int(n) => *n != 0,
        Pj::Float(f) => *f != 0.0,
        Pj::Str(s) => !s.is_empty(),
        Pj::List(l) => !l.is_empty(),
        Pj::Dict(d) => !d.is_empty(),
    }
}

/// `json.dumps(value, sort_keys=True)`, as an identity only.
fn canonical(value: &Pj) -> String {
    match value {
        Pj::Dict(items) => {
            let mut items: Vec<&(String, Pj)> = items.iter().collect();
            items.sort_by(|a, b| a.0.cmp(&b.0));
            let inner: Vec<String> = items
                .iter()
                .map(|(k, v)| format!("{}: {}", pyjson::dumps(&Pj::s(k.clone())), canonical(v)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        Pj::List(items) => {
            let inner: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", inner.join(", "))
        }
        other => pyjson::dumps(other),
    }
}

type Measures = BTreeMap<String, Measure>;

/// Add one outcomes file's mutants to `measures`; return why any of it is not a measurement.
fn read_outcomes(
    shown: &str,
    text: Result<String, String>,
    table: &Table,
    measures: &mut Measures,
    seen: &mut BTreeMap<String, String>,
) -> Vec<String> {
    let doc = match parse_json(text) {
        Ok(doc) => doc,
        Err(err) => {
            return vec![format!(
                "{shown} is unreadable ({err}), so the run it records measured nothing"
            )]
        }
    };
    let Some(all) = doc
        .get("outcomes")
        .and_then(Pj::as_list)
        .filter(|_| doc.as_dict().is_some())
    else {
        return vec![format!(
            "{shown} holds no outcomes list; it is not a cargo-mutants outcomes file"
        )];
    };
    let mut findings = Vec::new();
    let version = get(&doc, "cargo_mutants_version");
    if !version.is_null() && version.as_str() != Some(table.version.as_str()) {
        findings.push(format!(
            "{shown} was written by cargo-mutants {}, and the rows count the mutants of {}",
            pyjson::str_of(version),
            table.version
        ));
    }
    let outcomes: Vec<&Pj> = all.iter().filter(|o| o.as_dict().is_some()).collect();
    let baselines: Vec<&&Pj> = outcomes
        .iter()
        .filter(|o| get(o, "scenario").as_str() == Some("Baseline"))
        .collect();
    if baselines.len() != 1 {
        findings.push(format!(
            "{shown} holds {} baseline runs; one run of the unmutated tests is what gives a \
             caught mutant its meaning",
            baselines.len()
        ));
    } else if get(baselines[0], "summary").as_str() != Some("Success") {
        findings.push(format!(
            "{shown}: the unmutated tests did not pass (baseline {}), so no mutant's outcome \
             means anything",
            pyjson::repr(get(baselines[0], "summary"))
        ));
    }
    let owner = table.owner_of();
    for outcome in outcomes {
        let scenario = get(outcome, "scenario");
        if scenario.as_str() == Some("Baseline") {
            continue;
        }
        let mutant = scenario.get("Mutant").filter(|m| m.as_dict().is_some());
        let Some(mutant) = mutant.filter(|_| scenario.as_dict().is_some()) else {
            findings.push(format!(
                "{shown} holds a scenario this gate does not read: {}",
                pyjson::repr(scenario)
            ));
            continue;
        };
        let file = pyjson::str_of(get(mutant, "file"));
        let package = get(mutant, "package");
        let scope = owner
            .get(file.as_str())
            .filter(|scope| package.is_null() || package.as_str() == Some(scope.package.as_str()));
        let Some(scope) = scope else {
            findings.push(format!(
                "{shown}: {} (package {}) is in no scope of {TABLE}; the run mutated code the \
                 table does not declare",
                describe(mutant),
                pyjson::repr(package)
            ));
            continue;
        };
        let summary = get(outcome, "summary");
        let Some(count) = SUMMARY
            .iter()
            .position(|(s, _)| summary.as_str() == Some(s))
            .map(|at| SUMMARY[at].1)
        else {
            findings.push(format!(
                "{shown}: {} ended {}, which is none of {}",
                describe(mutant),
                pyjson::repr(summary),
                SUMMARY.map(|(s, _)| s).join(", ")
            ));
            continue;
        };
        let key = format!("{} {}", scope.name, canonical(mutant));
        if let Some(first) = seen.get(&key) {
            findings.push(format!(
                "{shown}: {} is counted again (first in {first}); a run given twice counts its \
                 mutants twice",
                describe(mutant)
            ));
            continue;
        }
        seen.insert(key, shown.to_string());
        let measure = measures.entry(scope.name.clone()).or_default();
        let slot = COUNTS.iter().position(|c| *c == count).unwrap_or(0);
        measure.counts[slot] += 1;
        if count == "missed" {
            measure.missed.push(describe(mutant));
        }
    }
    findings
}

/// One outcomes file to read: the path as Python prints it, and its text or why there is none.
type Outcomes = (String, Result<String, String>);

fn read_all(files: Vec<Outcomes>, table: &Table) -> (Measures, Vec<String>) {
    let mut measures = Measures::new();
    let mut seen = BTreeMap::new();
    let mut findings = Vec::new();
    for (shown, text) in files {
        findings.extend(read_outcomes(&shown, text, table, &mut measures, &mut seen));
    }
    (measures, findings)
}

fn row_line(name: &str, row: &Row) -> String {
    format!("scopes.{name}.row = {}", pyjson::dumps(&row.as_json()))
}

fn null_row(name: &str, row: &Row) -> String {
    format!(
        "scope {name} has no row in {TABLE}: it was never measured. Measure it with \
         `WZ_DECLINED_EXPECT= WZ_CMUT_PART={name} bash scripts/run-ci.sh --layer Cmut` (the \
         nightly job arms WZ_DECLINED_EXPECT empty the same way), print its row with \
         `bash scripts/wz-verify.sh mutation_ratchet_gate --rows <its outcomes.json>` and commit \
         that object as scopes.{name}.row. The row this run measured: {}",
        pyjson::dumps(&row.as_json())
    )
}

/// What fails and the tighter rows to commit, printing each scope's measurement and every
/// missed mutant on the way.
fn judge(
    table: &Table,
    measures: &Measures,
    expect: &[&str],
    report: &mut Report,
) -> (Vec<String>, Vec<String>) {
    let mut findings = Vec::new();
    let mut tighter = Vec::new();
    for name in expect {
        if table.scope(name).is_none() {
            findings.push(format!(
                "--expect names {name}, which is no scope of {TABLE}"
            ));
        } else if !measures.contains_key(*name) {
            findings.push(format!(
                "scope {name} ran and its outcomes hold no mutant of it: a run that mutated \
                 nothing is not a measurement"
            ));
        }
    }
    for (name, measure) in measures {
        let got = measure.row();
        let rate = if got.judged() != 0 {
            format!("{:.4}", got.kill_rate())
        } else {
            "none".to_string()
        };
        report.out(format!(
            "  Cmut {name}: caught {}, missed {}, unviable {}, timeout {}, kill rate {rate}",
            got.caught, got.missed, got.unviable, got.timeout
        ));
        let mut missed = measure.missed.clone();
        missed.sort();
        for line in missed {
            report.out(format!("    missed: {line}"));
        }
        if got.judged() == 0 {
            findings.push(format!(
                "scope {name}: no mutant was caught or missed (each was unviable or timed out), \
                 so its tests were never asked anything"
            ));
            continue;
        }
        let Some(row) = table.scope(name).and_then(|s| s.row) else {
            findings.push(null_row(name, &got));
            continue;
        };
        let mut worse = Vec::new();
        if got.missed > row.missed {
            worse.push(format!(
                "missed {} where the row holds {}",
                got.missed, row.missed
            ));
        }
        if got.caught * row.judged() < row.caught * got.judged() {
            worse.push(format!(
                "kill rate {:.4} where the row holds {:.4}",
                got.kill_rate(),
                row.kill_rate()
            ));
        }
        if !worse.is_empty() {
            findings.push(format!(
                "scope {name}: {}. Each missed mutant above is a test to write; a row is lowered \
                 only by a commit that says why",
                worse.join("; ")
            ));
        } else if got.missed < row.missed || got.caught * row.judged() > row.caught * got.judged() {
            tighter.push(row_line(name, &got));
        }
    }
    (findings, tighter)
}

/// The arguments of `cargo-mutants` for one scope, run from the workspace: the copy leaves out
/// what .gitignore names, the target directories among it, whatever the tool's default. It says each
/// mutant as it ends, a caught one and an unviable one too: by its own default a row of caught ones
/// prints nothing, and a run that prints nothing for long is stopped as one that stands still.
fn mutants_argv(scope: &Scope, output: &str, jobs: i64) -> Vec<String> {
    let mut argv: Vec<String> = vec!["mutants".into(), "--package".into(), scope.package.clone()];
    for path in &scope.files {
        argv.push("--file".into());
        argv.push(path.clone());
    }
    if !scope.features.is_empty() {
        argv.push("--features".into());
        argv.push(scope.features.join(","));
    }
    argv.extend([
        "--gitignore".to_string(),
        "true".to_string(),
        "--output".to_string(),
        output.to_string(),
        "--timeout-multiplier".to_string(),
        py_g(scope.timeout_multiplier),
        "--jobs".to_string(),
        jobs.to_string(),
        "--caught".to_string(),
        "--unviable".to_string(),
    ]);
    argv
}

fn fail_lines(report: &mut Report, findings: &[String]) {
    for finding in findings {
        report.err(format!("  mutation-ratchet FAIL: {finding}"));
    }
}

/// A table `--table` names, read from the disk.
const TABLE_GIVEN: &str = "the table --table names";
/// The mutation outcomes `--check` or `--rows` names, read from the disk.
const OUTCOMES: &str = "the outcomes --check or --rows names";

fn run(cx: &Context, args: &Args) -> Report {
    let mut report = Report::default();
    let tree = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(format!("  mutation-ratchet FAIL: {e}")),
    };
    let (shown, bytes) = match args.value("table") {
        Some(path) => (
            path_str(path),
            cx.tracer()
                .outside(TABLE_GIVEN)
                .read(path)
                .map_err(|e| os_error(&e, &path_str(path))),
        ),
        None => {
            let shown = format!("{}/{TABLE}", cx.root().display());
            let bytes = match tree.file(TABLE) {
                Some(file) => file.bytes().map(<[u8]>::to_vec).map_err(|e| e.to_string()),
                None => Err(format!(
                    "[Errno 2] No such file or directory: {}",
                    py::py_repr_str(&shown)
                )),
            };
            (shown, bytes)
        }
    };
    let (table, mut findings, notes) = read_table(&shown, bytes, tree);
    if args.flag("declared") {
        for note in notes {
            report.out(format!("  mutation-ratchet NOTE: {note}"));
        }
        let Some(table) = table.filter(|_| findings.is_empty()) else {
            fail_lines(&mut report, &findings);
            report.code = 1;
            return report;
        };
        let measured = table.scopes.iter().filter(|s| s.row.is_some()).count();
        let files: usize = table.scopes.iter().map(|s| s.files.len()).sum();
        report.out(format!(
            "  mutation-ratchet: {} scope(s) over {files} file(s), {measured} measured, \
             cargo-mutants {}",
            table.scopes.len(),
            table.version
        ));
        return report;
    }
    let Some(table) = table.filter(|_| findings.is_empty()) else {
        fail_lines(&mut report, &findings);
        report.err(format!(
            "  mutation-ratchet FAIL: {shown} is not a table this gate can use"
        ));
        report.code = 1;
        return report;
    };
    if args.flag("parts") {
        for scope in &table.scopes {
            let mut line = vec![scope.name.as_str()];
            line.extend(scope.files.iter().map(String::as_str));
            report.out(line.join(" "));
        }
        return report;
    }
    if args.flag("parts_json") {
        let names = Pj::List(table.scopes.iter().map(|s| Pj::s(s.name.clone())).collect());
        report.out(pyjson::dumps(&names));
        return report;
    }
    if args.flag("tool_version") {
        report.out(&table.version);
        return report;
    }
    if let Some(name) = args.value("argv") {
        let Some(scope) = table.scope(name) else {
            report.err(format!(
                "  mutation-ratchet FAIL: {name} is no scope of {shown}"
            ));
            report.code = 1;
            return report;
        };
        let jobs = args.int("jobs").unwrap_or(1);
        let output = args.value("output").unwrap_or("");
        if output.is_empty() || jobs < 1 {
            return CLI
                .error(
                    prog(GATE),
                    "--argv needs --output DIR and a --jobs of at least 1",
                )
                .into();
        }
        for arg in mutants_argv(scope, output, jobs) {
            report.stdout.push_str(&arg);
            report.stdout.push('\0');
        }
        return report;
    }
    let rows_mode = args.values("rows").is_some();
    let paths: Vec<String> = args
        .values("check")
        .or_else(|| args.values("rows"))
        .map(<[String]>::to_vec)
        .unwrap_or_default();
    let files: Vec<Outcomes> = paths
        .iter()
        .map(|p| {
            let shown = path_str(p);
            let text = read_text(
                cx.tracer()
                    .outside(OUTCOMES)
                    .read(p)
                    .map_err(|e| os_error(&e, &shown)),
            );
            (shown, text)
        })
        .collect();
    let (measures, read) = read_all(files, &table);
    findings.extend(read);
    if rows_mode {
        for (name, measure) in &measures {
            let got = measure.row();
            if got.judged() == 0 {
                findings.push(format!(
                    "scope {name}: no mutant was caught or missed, so it has no row to commit"
                ));
            } else {
                report.out(row_line(name, &got));
            }
        }
        fail_lines(&mut report, &findings);
        report.code = u8::from(!findings.is_empty() || measures.is_empty());
        return report;
    }
    let expect_arg = args.value("expect").unwrap_or("");
    let expect: Vec<&str> = expect_arg.split(',').filter(|e| !e.is_empty()).collect();
    let (judged, tighter) = judge(&table, &measures, &expect, &mut report);
    findings.extend(judged);
    for line in tighter {
        report.out(format!("  mutation-ratchet TIGHTER (commit it): {line}"));
    }
    fail_lines(&mut report, &findings);
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    if measures.is_empty() {
        report.err("  mutation-ratchet FAIL: the outcomes hold no mutant at all");
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  mutation-ratchet: {} scope(s) held to their rows",
        measures.len()
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

fn fixture_tree() -> Corpus {
    let leaf = "fn f() {}\n";
    Corpus::in_memory([
        (
            "crates/wz-demo/Cargo.toml",
            "[package]\nname = \"wz-demo\"\nversion = \"0.1.0\"\n\n[features]\nmore = []\nother = [\"more\"]\n\n[dependencies.decoy]\nname = \"decoy\"\n",
        ),
        ("crates/wz-demo/src/a.rs", leaf),
        ("crates/wz-demo/src/b.rs", leaf),
        ("crates/wz-demo/src/caps_generated.rs", leaf),
    ])
}

fn row_json(caught: i128, missed: i128) -> Pj {
    Row {
        caught,
        missed,
        unviable: 0,
        timeout: 0,
    }
    .as_json()
}

fn with(value: Pj, key: &str, new: Pj) -> Pj {
    let mut items = match value {
        Pj::Dict(items) => items,
        other => return other,
    };
    match items.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = new,
        None => items.push((key.to_string(), new)),
    }
    Pj::Dict(items)
}

fn strs(items: &[&str]) -> Pj {
    Pj::List(items.iter().map(|s| Pj::s(*s)).collect())
}

/// The fixture table, each (scope, attribute, value) edit applied.
fn fixture_scopes(edits: &[(&str, &str, Pj)]) -> Pj {
    let scope = |files: &[&str], multiplier: Pj, row: Pj| {
        Pj::Dict(vec![
            ("package".to_string(), Pj::s("wz-demo")),
            ("files".to_string(), strs(files)),
            ("features".to_string(), strs(&[])),
            ("timeout_multiplier".to_string(), multiplier),
            ("why".to_string(), Pj::s("fixture")),
            ("row".to_string(), row),
        ])
    };
    let mut scopes = vec![
        (
            "demo-a".to_string(),
            scope(&["crates/wz-demo/src/a.rs"], Pj::Int(3), row_json(8, 2)),
        ),
        (
            "demo-b".to_string(),
            scope(&["crates/wz-demo/src/b.rs"], Pj::Float(2.5), Pj::Null),
        ),
    ];
    for (name, attribute, value) in edits {
        if let Some(slot) = scopes.iter_mut().find(|(n, _)| n == name) {
            slot.1 = with(slot.1.clone(), attribute, value.clone());
        }
    }
    Pj::Dict(scopes)
}

fn fixture_doc(edits: &[(&str, &str, Pj)]) -> Pj {
    Pj::Dict(vec![
        ("cargo_mutants_version".to_string(), Pj::s("1.2.3")),
        ("scopes".to_string(), fixture_scopes(edits)),
    ])
}

fn fixture_table() -> Result<Table, String> {
    let (table, findings, _) = load_table(&fixture_doc(&[]), &fixture_tree());
    table.ok_or(format!("{findings:?}"))
}

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

fn case_package_dirs() -> Result<usize, String> {
    let dirs = package_dirs(&fixture_tree());
    ensure!(
        dirs == BTreeMap::from([("wz-demo".to_string(), "wz-demo".to_string())]),
        "{dirs:?}: the package name is read from [package] only"
    );
    Ok(1)
}

fn case_table_clean() -> Result<usize, String> {
    let (table, findings, notes) = load_table(&fixture_doc(&[]), &fixture_tree());
    ensure!(table.is_some() && findings.is_empty(), "{findings:?}");
    ensure!(
        notes == ["scope demo-b: no row yet, never measured"],
        "{notes:?}"
    );
    Ok(1)
}

fn case_table_refusals() -> Result<usize, String> {
    let tree = fixture_tree();
    let mut cases = 0;
    let edits: Vec<(&str, &str, Pj, &str, &str)> = vec![
        (
            "demo-a",
            "files",
            strs(&["crates/wz-demo/src/caps_generated.rs"]),
            "generated",
            "a generated file",
        ),
        (
            "demo-a",
            "files",
            strs(&["crates/wz-demo/src/gone.rs"]),
            "does not exist",
            "a missing file",
        ),
        (
            "demo-b",
            "files",
            strs(&["crates/wz-demo/src/a.rs"]),
            "also in scope",
            "a file in two scopes",
        ),
        (
            "demo-a",
            "files",
            strs(&["crates/wz-other/src/a.rs"]),
            "own source",
            "another crate's file",
        ),
        (
            "demo-a",
            "package",
            Pj::s("wz-nowhere"),
            "no member",
            "an unknown package",
        ),
        (
            "demo-a",
            "timeout_multiplier",
            Pj::Int(0),
            "timeout_multiplier",
            "a zero multiplier",
        ),
        (
            "demo-a",
            "timeout_multiplier",
            Pj::Bool(true),
            "timeout_multiplier",
            "a boolean multiplier",
        ),
        (
            "demo-a",
            "features",
            strs(&["more", "gone"]),
            "'gone' is no feature",
            "a feature the package does not declare",
        ),
        (
            "demo-a",
            "features",
            Pj::s("more"),
            "features is a list",
            "features that are no list",
        ),
        ("demo-a", "why", Pj::s(" "), "why", "an empty reason"),
        (
            "demo-a",
            "row",
            with(row_json(8, 2), "kill_rate", Pj::Float(0.9)),
            "kill_rate",
            "a rate its counts do not give",
        ),
        (
            "demo-a",
            "row",
            Pj::Dict(vec![
                ("caught".to_string(), Pj::Int(0)),
                ("missed".to_string(), Pj::Int(0)),
                ("unviable".to_string(), Pj::Int(5)),
                ("timeout".to_string(), Pj::Int(0)),
                ("kill_rate".to_string(), Pj::Float(0.0)),
            ]),
            "judges no mutant",
            "a row of only unviable mutants",
        ),
        (
            "demo-a",
            "row",
            with(row_json(8, 2), "caught", Pj::Int(-1)),
            "non-negative",
            "a negative count",
        ),
        (
            "demo-a",
            "row",
            Pj::Dict(vec![("caught".to_string(), Pj::Int(8))]),
            "exactly the keys",
            "a row missing keys",
        ),
    ];
    for (scope, attribute, value, needle, what) in edits {
        let (_, findings, _) = load_table(&fixture_doc(&[(scope, attribute, value)]), &tree);
        ensure!(
            findings.iter().any(|f| f.contains(needle)),
            "{what} was accepted: {findings:?}"
        );
        cases += 1;
    }
    let Pj::Dict(mut scopes) = fixture_scopes(&[]) else {
        return Err("the fixture's scopes are an object".to_string());
    };
    let first = scopes.remove(0);
    scopes.push(("Demo_A".to_string(), first.1));
    let bad_name = Pj::Dict(vec![
        ("cargo_mutants_version".to_string(), Pj::s("1.2.3")),
        ("scopes".to_string(), Pj::Dict(scopes)),
    ]);
    let (_, findings, _) = load_table(&bad_name, &tree);
    ensure!(
        findings.iter().any(|f| f.contains("lowercase")),
        "a scope name a unit cannot carry was accepted: {findings:?}"
    );
    cases += 1;
    let doc = Pj::Dict(vec![
        ("cargo_mutants_version".to_string(), Pj::s("1.2")),
        ("scopes".to_string(), fixture_scopes(&[])),
    ]);
    let (_, findings, _) = load_table(&doc, &tree);
    ensure!(
        findings.iter().any(|f| f.contains("MAJOR.MINOR.PATCH")),
        "{findings:?}"
    );
    cases += 1;
    let doc = Pj::Dict(vec![
        ("cargo_mutants_version".to_string(), Pj::s("1.2.3")),
        ("scopes".to_string(), Pj::Dict(Vec::new())),
    ]);
    let (_, findings, _) = load_table(&doc, &tree);
    ensure!(
        findings.iter().any(|f| f.contains("declares no scope")),
        "{findings:?}"
    );
    cases += 1;
    Ok(cases)
}

fn case_argv() -> Result<usize, String> {
    let table = fixture_table()?;
    let scope = |name: &str| table.scope(name).ok_or(format!("no fixture scope {name}"));
    let got = mutants_argv(scope("demo-b")?, "/w/out", 2);
    let want = [
        "mutants",
        "--package",
        "wz-demo",
        "--file",
        "crates/wz-demo/src/b.rs",
        "--gitignore",
        "true",
        "--output",
        "/w/out",
        "--timeout-multiplier",
        "2.5",
        "--jobs",
        "2",
        "--caught",
        "--unviable",
    ];
    ensure!(got == want, "{got:?}");
    ensure!(
        !mutants_argv(scope("demo-a")?, "/w/out", 1)
            .iter()
            .any(|a| a == "--in-place"),
        "--in-place in the arguments"
    );
    let edit = [("demo-a", "features", strs(&["more", "other"]))];
    let (table, findings, _) = load_table(&fixture_doc(&edit), &fixture_tree());
    let table = table.ok_or(format!("{findings:?}"))?;
    let scope = table.scope("demo-a").ok_or("no fixture scope demo-a")?;
    let got = mutants_argv(scope, "/w/out", 1);
    ensure!(
        findings.is_empty()
            && got
                .windows(2)
                .any(|pair| pair == ["--features", "more,other"]),
        "{findings:?} {got:?}"
    );
    Ok(2)
}

/// Writes the fixture outcomes files, each under a name of its own.
#[derive(Default)]
struct Writer {
    written: usize,
}

impl Writer {
    fn outcomes(
        &mut self,
        mutants: &[(i128, &str, &str)],
        baseline: Option<&str>,
        version: Option<&str>,
        file: &str,
    ) -> Outcomes {
        self.written += 1;
        let mut outcomes = Vec::new();
        if let Some(baseline) = baseline {
            outcomes.push(Pj::Dict(vec![
                ("scenario".to_string(), Pj::s("Baseline")),
                ("summary".to_string(), Pj::s(baseline)),
            ]));
        }
        for (line, summary, replacement) in mutants {
            let at = |column: i128| {
                Pj::Dict(vec![
                    ("line".to_string(), Pj::Int(*line)),
                    ("column".to_string(), Pj::Int(column)),
                ])
            };
            let mutant = Pj::Dict(vec![
                ("package".to_string(), Pj::s("wz-demo")),
                ("file".to_string(), Pj::s(file)),
                (
                    "function".to_string(),
                    Pj::Dict(vec![
                        ("function_name".to_string(), Pj::s("f")),
                        ("return_type".to_string(), Pj::s("-> u8")),
                    ]),
                ),
                (
                    "span".to_string(),
                    Pj::Dict(vec![
                        ("start".to_string(), at(5)),
                        ("end".to_string(), at(9)),
                    ]),
                ),
                ("replacement".to_string(), Pj::s(*replacement)),
                ("genre".to_string(), Pj::s("FnValue")),
            ]);
            outcomes.push(Pj::Dict(vec![
                (
                    "scenario".to_string(),
                    Pj::Dict(vec![("Mutant".to_string(), mutant)]),
                ),
                ("summary".to_string(), Pj::s(*summary)),
            ]));
        }
        let mut body = vec![("outcomes".to_string(), Pj::List(outcomes))];
        if let Some(version) = version {
            body.push(("cargo_mutants_version".to_string(), Pj::s(version)));
        }
        (
            format!("outcomes-{}.json", self.written),
            Ok(pyjson::dumps(&Pj::Dict(body))),
        )
    }

    fn plain(&mut self, mutants: &[(i128, &str, &str)]) -> Outcomes {
        self.outcomes(
            mutants,
            Some("Success"),
            Some("1.2.3"),
            "crates/wz-demo/src/a.rs",
        )
    }
}

fn mutants_run(
    caught: usize,
    missed: usize,
    unviable: usize,
    first: i128,
) -> Vec<(i128, &'static str, &'static str)> {
    let kinds = std::iter::repeat_n("CaughtMutant", caught)
        .chain(std::iter::repeat_n("MissedMutant", missed))
        .chain(std::iter::repeat_n("Unviable", unviable));
    kinds
        .enumerate()
        .map(|(i, kind)| (first + i as i128, kind, "0"))
        .collect()
}

fn judged_findings(
    table: &Table,
    files: Vec<Outcomes>,
    expect: &[&str],
) -> (Vec<String>, Vec<String>) {
    let (measures, mut found) = read_all(files, table);
    let (judged, tighter) = judge(table, &measures, expect, &mut Report::default());
    found.extend(judged);
    (found, tighter)
}

fn case_check_rows() -> Result<usize, String> {
    let table = fixture_table()?;
    let mut w = Writer::default();
    let tighter_of = |caught, missed| {
        vec![row_line(
            "demo-a",
            &Row {
                caught,
                missed,
                unviable: 0,
                timeout: 0,
            },
        )]
    };
    let (findings, tighter) =
        judged_findings(&table, vec![w.plain(&mutants_run(8, 2, 0, 1))], &["demo-a"]);
    ensure!(
        findings.is_empty() && tighter.is_empty(),
        "{findings:?} {tighter:?}"
    );
    let no_version = w.outcomes(
        &mutants_run(8, 2, 0, 1),
        Some("Success"),
        None,
        "crates/wz-demo/src/a.rs",
    );
    let (findings, _) = judged_findings(&table, vec![no_version], &["demo-a"]);
    ensure!(
        findings.is_empty(),
        "outcomes that do not state their version were refused: {findings:?}"
    );
    let (findings, _) = judged_findings(&table, vec![w.plain(&mutants_run(8, 3, 0, 1))], &[]);
    ensure!(
        findings
            .iter()
            .any(|f| f.contains("missed 3 where the row holds 2")),
        "{findings:?}"
    );
    let (findings, _) = judged_findings(&table, vec![w.plain(&mutants_run(7, 2, 0, 1))], &[]);
    ensure!(
        findings
            .iter()
            .any(|f| f.contains("kill rate 0.7778 where the row holds 0.8000")),
        "{findings:?}"
    );
    ensure!(
        !findings.iter().any(|f| f.contains("missed 2 where")),
        "an unchanged missed count was graded: {findings:?}"
    );
    let (findings, tighter) = judged_findings(&table, vec![w.plain(&mutants_run(9, 1, 0, 1))], &[]);
    ensure!(
        findings.is_empty() && tighter == tighter_of(9, 1),
        "{findings:?} {tighter:?}"
    );
    let (findings, tighter) = judged_findings(&table, vec![w.plain(&mutants_run(4, 1, 0, 1))], &[]);
    ensure!(
        findings.is_empty() && tighter == tighter_of(4, 1),
        "the same rate with fewer missed is a tighter row: {findings:?} {tighter:?}"
    );
    let b = w.outcomes(
        &mutants_run(3, 1, 0, 1),
        Some("Success"),
        Some("1.2.3"),
        "crates/wz-demo/src/b.rs",
    );
    let (findings, _) = judged_findings(&table, vec![b], &["demo-b"]);
    ensure!(
        findings.len() == 1
            && findings[0].contains("--rows")
            && findings[0].contains("WZ_CMUT_PART=demo-b"),
        "{findings:?}"
    );
    ensure!(
        findings[0].contains("\"caught\": 3"),
        "a null row's failure names the row to commit: {findings:?}"
    );
    Ok(7)
}

fn case_check_refusals() -> Result<usize, String> {
    let table = fixture_table()?;
    let mut w = Writer::default();
    let a = "crates/wz-demo/src/a.rs";
    let mut exploded = vec![(1, "Exploded", "0")];
    exploded.extend(mutants_run(8, 2, 0, 2));
    let cases: Vec<(Outcomes, &str, &str)> = vec![
        (
            w.outcomes(&mutants_run(8, 2, 0, 1), Some("Failure"), Some("1.2.3"), a),
            "did not pass",
            "a baseline that failed",
        ),
        (
            w.outcomes(&mutants_run(8, 2, 0, 1), None, Some("1.2.3"), a),
            "0 baseline runs",
            "no baseline",
        ),
        (
            w.outcomes(&mutants_run(8, 2, 0, 1), Some("Success"), Some("9.9.9"), a),
            "written by cargo-mutants 9.9.9",
            "another version",
        ),
        (
            w.outcomes(
                &mutants_run(8, 2, 0, 1),
                Some("Success"),
                Some("1.2.3"),
                "crates/wz-demo/src/c.rs",
            ),
            "no scope",
            "a file no scope declares",
        ),
        (w.plain(&exploded), "Exploded", "an unknown summary"),
        (
            w.plain(&mutants_run(0, 0, 4, 1)),
            "never asked",
            "a run of only unviable mutants",
        ),
    ];
    let mut count = 0;
    for (file, needle, what) in cases {
        let (findings, _) = judged_findings(&table, vec![file], &[]);
        ensure!(
            findings.iter().any(|f| f.contains(needle)),
            "{what} was read as a measurement: {findings:?}"
        );
        count += 1;
    }
    let twice = w.plain(&mutants_run(8, 2, 0, 1));
    let (findings, _) = judged_findings(&table, vec![twice.clone(), twice], &[]);
    ensure!(
        findings.iter().any(|f| f.contains("counted again")),
        "{findings:?}"
    );
    let (findings, _) = judged_findings(
        &table,
        vec![w.plain(&mutants_run(8, 2, 0, 1))],
        &["demo-a", "demo-b"],
    );
    ensure!(
        findings.iter().any(|f| f.contains("scope demo-b ran")),
        "a scope that ran and measured nothing passed: {findings:?}"
    );
    let (findings, _) =
        judged_findings(&table, vec![w.plain(&mutants_run(8, 2, 0, 1))], &["demo-z"]);
    ensure!(
        findings.iter().any(|f| f.contains("no scope of")),
        "{findings:?}"
    );
    Ok(count + 3)
}

fn case_missed_line() -> Result<usize, String> {
    let table = fixture_table()?;
    let mut w = Writer::default();
    let (measures, _) = read_all(vec![w.plain(&mutants_run(1, 1, 0, 1))], &table);
    let mut shown = Report::default();
    judge(&table, &measures, &[], &mut shown);
    ensure!(
        shown
            .stdout
            .contains("missed: crates/wz-demo/src/a.rs:2:5: FnValue replaced with '0' in f"),
        "{}",
        shown.stdout
    );
    Ok(1)
}

type Case = fn() -> Result<usize, String>;

const CASES: [Case; 7] = [
    case_package_dirs,
    case_table_clean,
    case_table_refusals,
    case_argv,
    case_check_rows,
    case_check_refusals,
    case_missed_line,
];

fn selftest() -> Report {
    let mut report = Report::default();
    let mut cases = 0;
    for case in CASES {
        match case() {
            Ok(n) => cases += n,
            Err(message) => {
                report.err(format!("AssertionError: {message}"));
                report.code = 1;
                return report;
            }
        }
    }
    report.out(format!(
        "mutation_ratchet_gate selftest: {cases} cases pass"
    ));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &MutationRatchet;

/// The gate.
pub struct MutationRatchet;

impl Gate for MutationRatchet {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify mutation_ratchet_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--declared"]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &["--declared".to_string()])
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            selftest()
        } else {
            run(cx, &args)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }

    /// Layer Cmut's reads of the table, and the workflow's.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[
            &["--tool-version"],
            &["--parts"],
            &["--parts-json"],
            &[
                "--argv",
                "session-core-sequence",
                "--output",
                "target/cmut/session-core-sequence/out",
                "--jobs",
                "2",
            ],
        ]
    }

    /// Layer Cmut's judgement of the outcomes cargo-mutants wrote, and the rows they measure: a
    /// run of the scope it expects that measures the scope's row of the tree's table.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        use serde_json::{json, Value};
        let cx = Context::new(crate::gate::this_repository());
        let text = cx
            .corpus()
            .expect("the tree's corpus reads")
            .text(TABLE)
            .expect("the table reads")
            .expect("the tree holds the table");
        let table: Value = serde_json::from_str(text).expect("the table is JSON");
        let scope = &table["scopes"]["session-core-sequence"];
        let file = scope["files"][0]
            .as_str()
            .filter(|path| path.starts_with(&format!("{MEMBERS}/")))
            .expect("the scope's first file is a member's");
        let count = |measure: &str| scope["row"][measure].as_u64().expect("the row counts it");
        let mutant = |line: u64, summary: &str| {
            let at = |column: u64| json!({"line": line, "column": column});
            json!({
                "scenario": {"Mutant": {
                    "package": scope["package"],
                    "file": file,
                    "function": {"function_name": "f", "return_type": "-> u8"},
                    "span": {"start": at(5), "end": at(9)},
                    "replacement": "0",
                    "genre": "FnValue",
                }},
                "summary": summary,
            })
        };
        let caught = count("caught");
        let mutants = (0..caught)
            .map(|at| mutant(at + 1, "CaughtMutant"))
            .chain((caught..caught + count("missed")).map(|at| mutant(at + 1, "MissedMutant")));
        let all: Vec<Value> =
            std::iter::once(json!({"scenario": "Baseline", "summary": "Success"}))
                .chain(mutants)
                .collect();
        let outcomes = lane_file(
            scratch,
            "outcomes.json",
            &json!({"outcomes": all, "cargo_mutants_version": table["cargo_mutants_version"]})
                .to_string(),
        );
        vec![
            LaneRun::of(&["--check", &outcomes, "--expect", "session-core-sequence"]),
            LaneRun::of(&["--rows", &outcomes]),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "mutation_ratchet_gate");
    }

    #[test]
    fn mutation_ratchet_reads_the_package_name_from_its_section() {
        assert_eq!(case_package_dirs(), Ok(1));
    }

    #[test]
    fn mutation_ratchet_loads_the_fixture_table_clean() {
        assert_eq!(case_table_clean(), Ok(1));
    }

    #[test]
    fn mutation_ratchet_refuses_each_broken_table() {
        assert_eq!(case_table_refusals(), Ok(17));
    }

    // CPython 3.12's `not _number(m) or m <= 0`: zero and below refused, and a NaN or an
    // infinity let through, since `nan <= 0` is false.
    #[test]
    fn mutation_ratchet_reads_a_float_multiplier_as_python_compares_it() {
        let tree = fixture_tree();
        let cases = [
            (0.0, true),
            (-0.0, true),
            (-0.5, true),
            (2.5, false),
            (f64::INFINITY, false),
            (f64::NAN, false),
        ];
        for (value, refused) in cases {
            let edit = [("demo-a", "timeout_multiplier", Pj::Float(value))];
            let (_, findings, _) = load_table(&fixture_doc(&edit), &tree);
            let named = findings.iter().any(|f| f.contains("timeout_multiplier"));
            assert_eq!(named, refused, "{value}: {findings:?}");
        }
    }

    #[test]
    fn mutation_ratchet_writes_the_cargo_mutants_arguments() {
        assert_eq!(case_argv(), Ok(2));
        assert_eq!(py_g(3.0), "3");
        assert_eq!(py_g(2.5), "2.5");
        assert_eq!(py_g(1234567.0), "1.23457e+06");
        assert_eq!(py_g(0.0001), "0.0001");
        assert_eq!(py_g(0.00001), "1e-05");
    }

    #[test]
    fn mutation_ratchet_judges_rows_tighter_and_worse() {
        assert_eq!(case_check_rows(), Ok(7));
        assert_eq!(py_round4(7.0 / 9.0), 0.7778);
        assert_eq!(py_round4(0.12345), 0.1235);
    }

    #[test]
    fn mutation_ratchet_refuses_what_is_not_a_measurement() {
        assert_eq!(case_check_refusals(), Ok(9));
    }

    #[test]
    fn mutation_ratchet_prints_each_missed_mutant() {
        assert_eq!(case_missed_line(), Ok(1));
    }

    #[test]
    fn mutation_ratchet_selftest_counts_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "mutation_ratchet_gate selftest: 38 cases pass\n"
        );
    }

    #[test]
    fn mutation_ratchet_parses_its_arguments_as_argparse_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = MutationRatchet.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report.stderr.ends_with(
            "wz-verify mutation_ratchet_gate: error: one of the arguments --selftest --declared --parts \
             --parts-json --tool-version --argv --check --rows is required\n"
        ));
        let report = MutationRatchet.main(&cx, &["--parts".to_string(), "--declared".to_string()]);
        assert!(report
            .stderr
            .ends_with("error: argument --declared: not allowed with argument --parts\n"));
    }
}
