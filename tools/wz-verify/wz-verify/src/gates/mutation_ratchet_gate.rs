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
//! cargo-mutants, with the features the scope is measured under beside the default ones, and what
//! the run left to `--check` and `--rows`. The scope's row is the list of the mutants its tests
//! still miss, by name: a mutant missed that the list does not hold fails, a listed one that is
//! caught or no longer made is named as a line to take off, and a null list fails with the commands
//! that fill it. A run that cannot be read as a measurement is refused rather than read as clean.
//!
//! The verdict is of one mutant at a time, so a run of some of a scope's mutants is judged as
//! soundly as a run of all: a scope of `shards` N is N parts, each cargo-mutants' `--shard K/N`,
//! and one mutant added to a file, which moves others from shard to shard, moves no verdict.
//!
//! A mutant's name is its file, what is changed and the function it is in, with no line or column,
//! which an edit above it moves. Of several of one name the second and later say which they are
//! (`#2`), by their order in the file: a shard sees its own alone, so a count of them would let two
//! shards miss one each where the list holds one. The order is read from cargo-mutants' own listing
//! of the whole scope, which the lane writes beside each run (`--argv PART --listing`).
//!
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
/// Test code cargo-mutants does not know for test code: it passes over `cfg(test)` alone.
static HIDDEN_TEST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[cfg\(all\((?:[^\]]*[,\s])?test\b", pyre::NONE));
static PACKAGE_SECTION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\[package\][ \t]*$(.*?)(?=^\[|\Z)", pyre::MS));
static PACKAGE_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r#"^name\s*=\s*"([^"]+)""#, pyre::M));

const TABLE_KEYS: [&str; 2] = ["cargo_mutants_version", "scopes"];
const SCOPE_KEYS: [&str; 7] = [
    "features",
    "files",
    "missed",
    "package",
    "shards",
    "timeout_multiplier",
    "why",
];
const COUNTS: [&str; 4] = ["caught", "missed", "unviable", "timeout"];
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
    Arg::flag(&["--parts"], "parts").help("the parts, one a line, each with its files"),
    Arg::flag(&["--parts-json"], "parts_json").help("the parts as a JSON array"),
    Arg::flag(&["--tool-version"], "tool_version").help("the pinned cargo-mutants version"),
    Arg::value(&["--argv"], "argv")
        .metavar("PART")
        .help("cargo-mutants arguments for PART, NUL-separated"),
    Arg::flag(&["--listing"], "listing")
        .help("with --argv: the arguments that list every mutant of the part's scope as JSON"),
    Arg::many(&["--check"], "check")
        .metavar("PART=DIR")
        .help("judge parts by the directory each wrote: listed.json and mutants.out/outcomes.json"),
    Arg::many(&["--rows"], "rows")
        .metavar("PART=DIR")
        .help("print the list each scope's parts measure"),
    Arg::value(&["--table"], "table"),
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
    /// How many parts its mutants are run in.
    shards: usize,
    /// The names of the mutants its tests still miss; none where it was never measured.
    missed: Option<BTreeSet<String>>,
}

impl Scope {
    /// The names of its parts, in the order of cargo-mutants' shards.
    fn parts(&self) -> Vec<String> {
        if self.shards == 1 {
            return vec![self.name.clone()];
        }
        (0..self.shards)
            .map(|k| format!("{}-shard-{k}-of-{}", self.name, self.shards))
            .collect()
    }
}

/// One run of cargo-mutants: the mutants of a scope, or the shard of them its name says.
#[derive(Debug, Clone, Copy)]
struct Part<'t> {
    scope: &'t Scope,
    shard: usize,
}

#[derive(Debug, Clone)]
struct Table {
    version: String,
    scopes: Vec<Scope>,
}

impl Table {
    fn part(&self, name: &str) -> Option<Part<'_>> {
        self.scopes.iter().find_map(|scope| {
            let shard = scope.parts().iter().position(|part| part == name)?;
            Some(Part { scope, shard })
        })
    }
}

/// What one part's run says of its mutants, each by its name in a row.
#[derive(Debug, Default)]
struct Measure {
    counts: [usize; 4],
    caught: BTreeSet<String>,
    /// Each missed mutant and the line it is at.
    missed: BTreeMap<String, String>,
    /// Every mutant of the scope, those of its other parts too.
    listed: BTreeSet<String>,
}

impl Measure {
    fn judged(&self) -> usize {
        self.caught.len() + self.missed.len()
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

/// The names a scope's row holds, or why it is not one.
fn parse_missed(row: &Pj, files: &[String]) -> Result<BTreeSet<String>, String> {
    let list = row
        .as_list()
        .ok_or("is a list of mutants, or null where none was ever measured")?;
    let mut held = BTreeSet::new();
    for entry in list {
        let named = entry.as_str().filter(|name| {
            files.iter().any(|file| {
                name.strip_prefix(file.as_str())
                    .is_some_and(|rest| rest.starts_with(": "))
            })
        });
        let Some(name) = named else {
            return Err(format!(
                "names {}, which is no mutant of the scope's files",
                pyjson::repr(entry)
            ));
        };
        if !held.insert(name.to_string()) {
            return Err(format!("names {name} twice"));
        }
    }
    Ok(held)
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
            } else {
                match tree.file(path).map(|file| file.bytes()) {
                    None => findings.push(format!("{place}: {path} does not exist")),
                    Some(bytes) => {
                        let text = bytes.ok().and_then(|b| std::str::from_utf8(b).ok());
                        if text.is_some_and(|text| HIDDEN_TEST.search(text).is_some()) {
                            findings.push(format!(
                                "{place}: {path} holds test code under cfg(all(test, ..)), which \
                                 cargo-mutants mutates as if it shipped; give `test` a #[cfg(test)] \
                                 of its own beside the other condition"
                            ));
                        }
                    }
                }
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
        let shards = match get(body, "shards") {
            Pj::Int(n) if *n > 0 => usize::try_from(*n).unwrap_or(usize::MAX),
            other => {
                findings.push(format!(
                    "{place}: shards {} is not the count of parts its mutants are run in, 1 or more",
                    pyjson::repr(other)
                ));
                1
            }
        };
        let mut missed = None;
        let raw_missed = get(body, "missed");
        if raw_missed.is_null() {
            notes.push(format!("{place}: no row yet, never measured"));
        } else {
            match parse_missed(raw_missed, &kept) {
                Ok(parsed) => missed = Some(parsed),
                Err(why_not) => findings.push(format!("{place}: its missed list {why_not}")),
            }
        }
        scopes.retain(|s| s.name != *name);
        scopes.push(Scope {
            name: name.clone(),
            package: package.as_str().unwrap_or("").to_string(),
            files: kept,
            features,
            timeout_multiplier: multiplier,
            shards,
            missed,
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

/// A mutant's file, and where in it the change starts.
fn place_of(mutant: &Pj) -> (String, i128, i128) {
    let at = |key: &str| match get(get(get(mutant, "span"), "start"), key) {
        Pj::Int(n) => *n,
        _ => 0,
    };
    (
        pyjson::str_of(get(mutant, "file")),
        at("line"),
        at("column"),
    )
}

/// Where a mutant is and what it changes, as cargo-mutants says it.
fn describe(mutant: &Pj) -> String {
    if let Pj::Str(name) = get(mutant, "name") {
        if !name.is_empty() {
            return name.clone();
        }
    }
    let (file, line, column) = place_of(mutant);
    let function_name = get(get(mutant, "function"), "function_name");
    let within = if truthy(function_name) {
        format!(" in {}", pyjson::str_of(function_name))
    } else {
        String::new()
    };
    format!(
        "{file}:{line}:{column}: {} replaced with {}{within}",
        mutant.get("genre").map_or("?".to_string(), pyjson::str_of),
        pyjson::repr(get(mutant, "replacement"))
    )
}

/// The name a row holds for each mutant of `listing`, by what `describe` says of it.
fn names_of(listing: &Pj) -> Result<BTreeMap<String, String>, String> {
    let list = listing.as_list().ok_or("holds no list of mutants")?;
    let mut placed = Vec::new();
    for mutant in list {
        let said = describe(mutant);
        let (file, line, column) = place_of(mutant);
        let Some(change) = said.strip_prefix(&format!("{file}:{line}:{column}: ")) else {
            return Err(format!(
                "says {said}, which does not begin with the place of the mutant"
            ));
        };
        placed.push((format!("{file}: {change}"), line, column, said.clone()));
    }
    placed.sort();
    let mut names = BTreeMap::new();
    let mut before: Option<(String, usize)> = None;
    for (bare, _, _, said) in placed {
        let nth = match &before {
            Some((last, nth)) if *last == bare => nth + 1,
            _ => 1,
        };
        let name = if nth == 1 {
            bare.clone()
        } else {
            format!("{bare} #{nth}")
        };
        before = Some((bare, nth));
        if names.insert(said.clone(), name).is_some() {
            return Err(format!("lists {said} twice"));
        }
    }
    Ok(names)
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

/// What one part's run left: the listing of its scope's mutants and its outcomes, each with the
/// path it is read from.
struct Run {
    part: String,
    listed: (String, Result<String, String>),
    outcomes: (String, Result<String, String>),
}

/// What `run` measured, and why any of it is not a measurement. `seen` is every mutant counted
/// before it, with the part that counted it.
fn read_run(
    run: &Run,
    part: Part,
    version: &str,
    seen: &mut BTreeMap<String, String>,
) -> (Measure, Vec<String>) {
    let mut measure = Measure::default();
    let (shown, text) = &run.listed;
    let names = match parse_json(text.clone()).and_then(|doc| names_of(&doc)) {
        Ok(names) => names,
        Err(err) => {
            return (
                measure,
                vec![format!(
                    "{shown} is no listing of the scope's mutants ({err}), so nothing says which \
                     one an outcome is of"
                )],
            )
        }
    };
    measure.listed = names.values().cloned().collect();
    let (shown, text) = &run.outcomes;
    let doc = match parse_json(text.clone()) {
        Ok(doc) => doc,
        Err(err) => {
            return (
                measure,
                vec![format!(
                    "{shown} is unreadable ({err}), so the run it records measured nothing"
                )],
            )
        }
    };
    let Some(all) = doc.get("outcomes").and_then(Pj::as_list) else {
        return (
            measure,
            vec![format!(
                "{shown} holds no outcomes list; it is not a cargo-mutants outcomes file"
            )],
        );
    };
    let mut findings = Vec::new();
    let wrote = get(&doc, "cargo_mutants_version");
    if !wrote.is_null() && wrote.as_str() != Some(version) {
        findings.push(format!(
            "{shown} was written by cargo-mutants {}, and the rows name the mutants of {version}",
            pyjson::str_of(wrote),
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
    for outcome in outcomes {
        let scenario = get(outcome, "scenario");
        if scenario.as_str() == Some("Baseline") {
            continue;
        }
        let Some(mutant) = scenario.get("Mutant").filter(|m| m.as_dict().is_some()) else {
            findings.push(format!(
                "{shown} holds a scenario this gate does not read: {}",
                pyjson::repr(scenario)
            ));
            continue;
        };
        let said = describe(mutant);
        let (file, line, _) = place_of(mutant);
        let Some(name) = names
            .get(&said)
            .filter(|_| part.scope.files.contains(&file))
        else {
            findings.push(format!(
                "{shown}: {said} is no mutant of scope {} as its listing has them; the run \
                 mutated code the table does not declare",
                part.scope.name
            ));
            continue;
        };
        let summary = get(outcome, "summary");
        let Some(slot) = SUMMARY
            .iter()
            .find(|(word, _)| summary.as_str() == Some(word))
            .and_then(|(_, count)| COUNTS.iter().position(|c| c == count))
        else {
            findings.push(format!(
                "{shown}: {said} ended {}, which is none of {}",
                pyjson::repr(summary),
                SUMMARY.map(|(s, _)| s).join(", ")
            ));
            continue;
        };
        if let Some(first) = seen.insert(name.clone(), run.part.clone()) {
            findings.push(format!(
                "{shown}: {said} is counted again (first in {first}); a run given twice counts \
                 its mutants twice"
            ));
            continue;
        }
        measure.counts[slot] += 1;
        match COUNTS[slot] {
            "caught" => {
                measure.caught.insert(name.clone());
            }
            "missed" => {
                measure.missed.insert(name.clone(), line.to_string());
            }
            _ => {}
        }
    }
    (measure, findings)
}

fn names_json<'n>(names: impl IntoIterator<Item = &'n String>) -> String {
    let list = names.into_iter().map(|name| Pj::s(name.clone())).collect();
    pyjson::dumps(&Pj::List(list))
}

fn null_row(scope: &Scope, part: &str, measure: &Measure) -> String {
    format!(
        "scope {name} has no row in {TABLE}: it was never measured. Measure each of its {parts} \
         part(s) with `WZ_DECLINED_EXPECT= WZ_CMUT_PART=<part> bash scripts/run-ci.sh --layer \
         Cmut` (the nightly job arms WZ_DECLINED_EXPECT empty the same way), print its list with \
         `bash scripts/wz-verify.sh mutation_ratchet_gate --rows <part>=<its directory> ...` and \
         commit that as scopes.{name}.missed. What {part} missed of it: {missed}",
        name = scope.name,
        parts = scope.shards,
        missed = names_json(measure.missed.keys()),
    )
}

/// What fails of one part's run and the lines to take off its scope's row, printing its counts and
/// every missed mutant on the way.
fn judge(
    name: &str,
    part: Part,
    measure: &Measure,
    report: &mut Report,
) -> (Vec<String>, Option<String>) {
    let [caught, missed, unviable, timeout] = measure.counts;
    let rate = if measure.judged() != 0 {
        format!("{:.4}", caught as f64 / measure.judged() as f64)
    } else {
        "none".to_string()
    };
    report.out(format!(
        "  Cmut {name}: caught {caught}, missed {missed}, unviable {unviable}, timeout {timeout}, \
         kill rate {rate}"
    ));
    for (mutant, line) in &measure.missed {
        report.out(format!("    missed: {mutant} (line {line})"));
    }
    if measure.judged() == 0 {
        return (
            vec![format!(
                "{name}: no mutant was caught or missed (each was unviable or timed out, or there \
                 was none), so its tests were never asked anything"
            )],
            None,
        );
    }
    let scope = part.scope;
    let Some(held) = &scope.missed else {
        return (vec![null_row(scope, name, measure)], None);
    };
    let new: Vec<&String> = measure
        .missed
        .keys()
        .filter(|mutant| !held.contains(*mutant))
        .collect();
    let paid: Vec<&String> = held
        .iter()
        .filter(|mutant| measure.caught.contains(*mutant) || !measure.listed.contains(*mutant))
        .collect();
    let findings = if new.is_empty() {
        Vec::new()
    } else {
        vec![format!(
            "{name}: {} missed mutant(s) that scopes.{}.missed does not hold: {}. Each is a test \
             to write; a name is added only by a commit that says why",
            new.len(),
            scope.name,
            names_json(new)
        )]
    };
    let tighter = (!paid.is_empty()).then(|| {
        format!(
            "take off scopes.{}.missed what is caught now or no mutant any more: {}",
            scope.name,
            names_json(paid)
        )
    });
    (findings, tighter)
}

/// The list each scope's runs measure: one for a scope every part of which is among `measures`.
fn rows(table: &Table, measures: &BTreeMap<String, Measure>) -> (Vec<String>, Vec<String>) {
    let (mut lines, mut findings) = (Vec::new(), Vec::new());
    for scope in &table.scopes {
        let parts = scope.parts();
        let (held, gone): (Vec<&String>, Vec<&String>) =
            parts.iter().partition(|part| measures.contains_key(*part));
        if held.is_empty() {
            continue;
        }
        if !gone.is_empty() {
            findings.push(format!(
                "scope {}: {} of its {} parts are not given, so what it misses is not known: {}",
                scope.name,
                gone.len(),
                parts.len(),
                names_json(gone)
            ));
            continue;
        }
        let missed: BTreeSet<&String> = held
            .iter()
            .flat_map(|part| measures[*part].missed.keys())
            .collect();
        lines.push(format!(
            "scopes.{}.missed = {}",
            scope.name,
            names_json(missed)
        ));
    }
    (lines, findings)
}

/// The arguments of `cargo-mutants` for one part, run from the workspace: the copy leaves out
/// what .gitignore names, the target directories among it, whatever the tool's default. It says each
/// mutant as it ends, a caught one and an unviable one too: by its own default a row of caught ones
/// prints nothing, and a run that prints nothing for long is stopped as one that stands still.
fn mutants_argv(part: Part, output: &str, jobs: i64) -> Vec<String> {
    let scope = part.scope;
    let mut argv = files_argv(scope);
    if scope.shards > 1 {
        argv.push("--shard".into());
        argv.push(format!("{}/{}", part.shard, scope.shards));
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

/// What names the mutants of a scope to cargo-mutants, whatever is then asked of them.
fn files_argv(scope: &Scope) -> Vec<String> {
    let mut argv: Vec<String> = vec!["mutants".into(), "--package".into(), scope.package.clone()];
    for path in &scope.files {
        argv.push("--file".into());
        argv.push(path.clone());
    }
    argv
}

/// The arguments that print every mutant of a scope, whichever part runs it, as `names_of` reads
/// them. They are read out of the sources: nothing is built.
fn listing_argv(scope: &Scope) -> Vec<String> {
    let mut argv = files_argv(scope);
    argv.extend(["--list".to_string(), "--json".to_string()]);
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
        let measured = table.scopes.iter().filter(|s| s.missed.is_some()).count();
        let files: usize = table.scopes.iter().map(|s| s.files.len()).sum();
        report.out(format!(
            "  mutation-ratchet: {} scope(s) over {files} file(s) in {} part(s), {measured} \
             measured, cargo-mutants {}",
            table.scopes.len(),
            table.scopes.iter().map(|s| s.shards).sum::<usize>(),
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
            for part in scope.parts() {
                report.out(format!("{part} {}", scope.files.join(" ")));
            }
        }
        return report;
    }
    if args.flag("parts_json") {
        let parts: Vec<String> = table.scopes.iter().flat_map(Scope::parts).collect();
        report.out(names_json(&parts));
        return report;
    }
    if args.flag("tool_version") {
        report.out(&table.version);
        return report;
    }
    if let Some(name) = args.value("argv") {
        let Some(part) = table.part(name) else {
            report.err(format!(
                "  mutation-ratchet FAIL: {name} is no part of a scope of {shown}"
            ));
            report.code = 1;
            return report;
        };
        let said = |argv: Vec<String>| {
            argv.iter()
                .map(|arg| format!("{arg}\0"))
                .collect::<String>()
        };
        if args.flag("listing") {
            report.stdout.push_str(&said(listing_argv(part.scope)));
            return report;
        }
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
        report
            .stdout
            .push_str(&said(mutants_argv(part, output, jobs)));
        return report;
    }
    let rows_mode = args.values("rows").is_some();
    let given: Vec<String> = args
        .values("check")
        .or_else(|| args.values("rows"))
        .map(<[String]>::to_vec)
        .unwrap_or_default();
    let read = |path: String| {
        let shown = path_str(&path);
        let text = read_text(
            cx.tracer()
                .outside(OUTCOMES)
                .read(&path)
                .map_err(|e| os_error(&e, &shown)),
        );
        (shown, text)
    };
    let mut measures: BTreeMap<String, Measure> = BTreeMap::new();
    let mut seen = BTreeMap::new();
    for pair in given {
        let known = pair
            .split_once('=')
            .and_then(|(name, dir)| Some((name, table.part(name)?, dir)));
        let Some((name, part, dir)) = known else {
            findings.push(format!(
                "{pair} is not PART=DIR with a part of a scope of {TABLE}"
            ));
            continue;
        };
        let run = Run {
            part: name.to_string(),
            listed: read(format!("{dir}/listed.json")),
            outcomes: read(format!("{dir}/mutants.out/outcomes.json")),
        };
        let (measure, wrong) = read_run(&run, part, &table.version, &mut seen);
        findings.extend(wrong);
        if !rows_mode {
            let (judged, tighter) = judge(name, part, &measure, &mut report);
            findings.extend(judged);
            if let Some(line) = tighter {
                report.out(format!("  mutation-ratchet TIGHTER (commit it): {line}"));
            }
        }
        measures.insert(name.to_string(), measure);
    }
    if rows_mode {
        let (lines, missing) = rows(&table, &measures);
        for line in lines {
            report.out(line);
        }
        findings.extend(missing);
    }
    if measures.is_empty() && findings.is_empty() {
        findings.push("no part's run was given".to_string());
    }
    fail_lines(&mut report, &findings);
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    if !rows_mode {
        report.out(format!(
            "  mutation-ratchet: {} part(s) held to their rows",
            measures.len()
        ));
    }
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
        (
            "crates/wz-demo/src/apart.rs",
            "#[cfg(test)]\n#[cfg(feature = \"more\")]\nmod tests {}\n",
        ),
        (
            "crates/wz-demo/src/hidden.rs",
            "#[cfg(all(feature = \"more\", test))]\nmod tests {}\n",
        ),
    ])
}

/// The `nth` mutant of the fixture's runs in `file`, by the name a row holds it by.
fn named(file: &str, nth: usize) -> String {
    let name = format!("crates/wz-demo/src/{file}.rs: FnValue replaced with '0' in f");
    if nth == 1 {
        name
    } else {
        format!("{name} #{nth}")
    }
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
    let scope = |files: &[&str], multiplier: Pj, missed: Pj| {
        Pj::Dict(vec![
            ("package".to_string(), Pj::s("wz-demo")),
            ("files".to_string(), strs(files)),
            ("features".to_string(), strs(&[])),
            ("timeout_multiplier".to_string(), multiplier),
            ("why".to_string(), Pj::s("fixture")),
            ("shards".to_string(), Pj::Int(1)),
            ("missed".to_string(), missed),
        ])
    };
    let mut scopes = vec![
        (
            "demo-a".to_string(),
            scope(
                &["crates/wz-demo/src/a.rs"],
                Pj::Int(3),
                strs(&[&named("a", 1), &named("a", 2)]),
            ),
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

fn fixture_table(edits: &[(&str, &str, Pj)]) -> Result<Table, String> {
    let (table, findings, _) = load_table(&fixture_doc(edits), &fixture_tree());
    if !findings.is_empty() {
        return Err(format!("{findings:?}"));
    }
    table.ok_or("the fixture has no table".to_string())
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
            "demo-a",
            "files",
            strs(&[
                "crates/wz-demo/src/apart.rs",
                "crates/wz-demo/src/hidden.rs",
            ]),
            "hidden.rs holds test code",
            "a file whose tests would be mutated",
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
            "missed",
            Pj::Int(2),
            "is a list of mutants",
            "a count where the names are held",
        ),
        (
            "demo-a",
            "missed",
            strs(&[&named("b", 1)]),
            "no mutant of the scope's files",
            "a mutant of another scope's file",
        ),
        (
            "demo-a",
            "missed",
            strs(&[&named("a", 1), &named("a", 1)]),
            "twice",
            "a mutant named twice",
        ),
        (
            "demo-a",
            "shards",
            Pj::Int(0),
            "shards 0 is not the count",
            "a scope of no part",
        ),
        (
            "demo-a",
            "shards",
            Pj::Bool(true),
            "shards True is not the count",
            "a boolean count of parts",
        ),
    ];
    for (scope, attribute, value, needle, what) in edits {
        let (_, findings, _) = load_table(&fixture_doc(&[(scope, attribute, value)]), &tree);
        ensure!(
            findings.iter().any(|f| f.contains(needle)),
            "{what} was accepted: {findings:?}"
        );
        ensure!(
            !findings.iter().any(|f| f.contains("apart.rs")),
            "tests under a cfg(test) of their own were refused: {findings:?}"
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
    let table = fixture_table(&[])?;
    let part = table.part("demo-b").ok_or("no fixture part demo-b")?;
    let got = mutants_argv(part, "/w/out", 2);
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
    let edit = [("demo-a", "features", strs(&["more", "other"]))];
    let table = fixture_table(&edit)?;
    let part = table.part("demo-a").ok_or("no fixture part demo-a")?;
    let got = mutants_argv(part, "/w/out", 1);
    ensure!(
        got.windows(2)
            .any(|pair| pair == ["--features", "more,other"]),
        "{got:?}"
    );
    let table = fixture_table(&[("demo-a", "shards", Pj::Int(3))])?;
    let parts = table.scopes[0].parts();
    ensure!(
        parts
            == [
                "demo-a-shard-0-of-3",
                "demo-a-shard-1-of-3",
                "demo-a-shard-2-of-3"
            ]
            && table.part("demo-a").is_none(),
        "{parts:?}: a scope in shards is its shards and no part of its own name"
    );
    let part = table.part(&parts[1]).ok_or("no second shard")?;
    let got = mutants_argv(part, "/w/out", 1);
    ensure!(
        got.windows(2).any(|pair| pair == ["--shard", "1/3"]),
        "{got:?}"
    );
    let listing = listing_argv(part.scope);
    ensure!(
        listing.ends_with(&["--list".to_string(), "--json".to_string()])
            && !listing.iter().any(|arg| arg == "--shard"),
        "{listing:?}: the listing is of the whole scope, which numbers one name's mutants alike in \
         every shard"
    );
    Ok(3)
}

/// A mutant of the fixture's `file` at `line`.
fn mutant_at(file: &str, line: usize) -> Pj {
    let start = Pj::dict([("line", Pj::Int(line as i128)), ("column", Pj::Int(5))]);
    Pj::dict([
        ("package", Pj::s("wz-demo")),
        ("file", Pj::s(format!("crates/wz-demo/src/{file}.rs"))),
        ("function", Pj::dict([("function_name", Pj::s("f"))])),
        ("span", Pj::dict([("start", start)])),
        ("replacement", Pj::s("0")),
        ("genre", Pj::s("FnValue")),
    ])
}

/// An outcomes file of the mutants at the lines `ended` names, each with how it ended.
fn outcomes_of(
    file: &str,
    ended: &[(usize, &str)],
    baseline: Option<&str>,
    version: Option<&str>,
) -> String {
    let baseline = baseline
        .map(|summary| Pj::dict([("scenario", Pj::s("Baseline")), ("summary", Pj::s(summary))]));
    let mutants = ended.iter().map(|(line, summary)| {
        Pj::dict([
            ("scenario", Pj::dict([("Mutant", mutant_at(file, *line))])),
            ("summary", Pj::s(*summary)),
        ])
    });
    let all = Pj::List(baseline.into_iter().chain(mutants).collect());
    let mut body = vec![("outcomes", all)];
    if let Some(version) = version {
        body.push(("cargo_mutants_version", Pj::s(version)));
    }
    pyjson::dumps(&Pj::dict(body))
}

/// The run of `part` whose scope has a mutant of `file` at each line of `lines`, and which ended
/// those `ended` names.
fn run_over(
    part: &str,
    file: &str,
    lines: std::ops::RangeInclusive<usize>,
    ended: &[(usize, &str)],
) -> Run {
    let listed = Pj::List(lines.map(|line| mutant_at(file, line)).collect());
    let outcomes = outcomes_of(file, ended, Some("Success"), Some("1.2.3"));
    Run {
        part: part.to_string(),
        listed: ("listed.json".to_string(), Ok(pyjson::dumps(&listed))),
        outcomes: ("outcomes.json".to_string(), Ok(outcomes)),
    }
}

/// What fails of `runs` and the lines to take off, as a run of `--check` says them, with what each
/// part measured.
type Judged = (Vec<String>, Vec<String>, BTreeMap<String, Measure>);

fn judged(table: &Table, runs: &[Run]) -> Result<Judged, String> {
    let mut seen = BTreeMap::new();
    let (mut findings, mut tighter, mut measures) = (Vec::new(), Vec::new(), BTreeMap::new());
    for run in runs {
        let part = table
            .part(&run.part)
            .ok_or(format!("no fixture part {}", run.part))?;
        let (measure, wrong) = read_run(run, part, &table.version, &mut seen);
        findings.extend(wrong);
        let (new, paid) = judge(&run.part, part, &measure, &mut Report::default());
        findings.extend(new);
        tighter.extend(paid);
        measures.insert(run.part.clone(), measure);
    }
    Ok((findings, tighter, measures))
}

const CAUGHT: &str = "CaughtMutant";
const MISSED: &str = "MissedMutant";

fn case_check_rows() -> Result<usize, String> {
    let table = fixture_table(&[])?;
    let as_held = [(1, MISSED), (2, MISSED), (3, CAUGHT), (4, "Unviable")];
    let (findings, tighter, _) = judged(&table, &[run_over("demo-a", "a", 1..=4, &as_held)])?;
    ensure!(
        findings.is_empty() && tighter.is_empty(),
        "{findings:?} {tighter:?}"
    );
    let mut unsaid = run_over("demo-a", "a", 1..=4, &as_held);
    unsaid.outcomes.1 = Ok(outcomes_of("a", &as_held, Some("Success"), None));
    let (findings, _, _) = judged(&table, &[unsaid])?;
    ensure!(
        findings.is_empty(),
        "outcomes that do not state their version were refused: {findings:?}"
    );
    let below = as_held.map(|(line, summary)| (line + 100, summary));
    let (findings, tighter, _) = judged(&table, &[run_over("demo-a", "a", 101..=104, &below)])?;
    ensure!(
        findings.is_empty() && tighter.is_empty(),
        "lines added above the mutants moved their names: {findings:?} {tighter:?}"
    );
    let grown = [(1, MISSED), (2, MISSED), (3, MISSED)];
    let (findings, _, _) = judged(&table, &[run_over("demo-a", "a", 1..=3, &grown)])?;
    ensure!(
        findings.len() == 1
            && findings[0].contains(&names_json(&[named("a", 3)]))
            && findings[0].contains("1 missed mutant(s)"),
        "{findings:?}"
    );
    let swapped = [(1, CAUGHT), (2, MISSED), (3, MISSED)];
    let (findings, tighter, _) = judged(&table, &[run_over("demo-a", "a", 1..=3, &swapped)])?;
    ensure!(
        findings.len() == 1 && findings[0].contains(&names_json(&[named("a", 3)])),
        "as many are missed as the row holds, and one of them is new: {findings:?}"
    );
    ensure!(
        tighter.len() == 1 && tighter[0].contains(&names_json(&[named("a", 1)])),
        "{tighter:?}"
    );
    let paid = [(1, CAUGHT), (2, MISSED)];
    let (findings, tighter, _) = judged(&table, &[run_over("demo-a", "a", 1..=2, &paid)])?;
    ensure!(
        findings.is_empty()
            && tighter.len() == 1
            && tighter[0].ends_with(&names_json(&[named("a", 1)])),
        "{findings:?} {tighter:?}"
    );
    let (findings, tighter, _) = judged(&table, &[run_over("demo-a", "a", 1..=1, &[(1, MISSED)])])?;
    ensure!(
        findings.is_empty()
            && tighter.len() == 1
            && tighter[0].ends_with(&names_json(&[named("a", 2)])),
        "a name of no mutant is one to take off: {findings:?} {tighter:?}"
    );
    let (findings, _, _) = judged(
        &table,
        &[run_over("demo-b", "b", 1..=2, &[(1, CAUGHT), (2, MISSED)])],
    )?;
    ensure!(
        findings.len() == 1
            && findings[0].contains("--rows")
            && findings[0].contains("WZ_CMUT_PART=<part>")
            && findings[0].contains(&names_json(&[named("b", 2)])),
        "a null row's failure names what the run missed: {findings:?}"
    );
    Ok(8)
}

/// A scope in two shards, each judged by the mutants it ran.
fn case_shards() -> Result<usize, String> {
    let table = fixture_table(&[("demo-a", "shards", Pj::Int(2))])?;
    let shard = |k: usize, ended: &[(usize, &str)]| {
        run_over(&format!("demo-a-shard-{k}-of-2"), "a", 1..=4, ended)
    };
    let first = || shard(0, &[(1, MISSED), (3, CAUGHT)]);
    let (findings, tighter, measures) = judged(&table, &[first()])?;
    ensure!(
        findings.is_empty() && tighter.is_empty(),
        "a held mutant of the other shard was read as paid or gone: {findings:?} {tighter:?}"
    );
    let (lines, findings) = rows(&table, &measures);
    ensure!(
        lines.is_empty() && findings.len() == 1 && findings[0].contains("demo-a-shard-1-of-2"),
        "a scope's list was printed of one of its two shards: {lines:?} {findings:?}"
    );
    let (findings, _, _) = judged(&table, &[shard(1, &[(2, CAUGHT), (4, MISSED)])])?;
    ensure!(
        findings.len() == 1 && findings[0].contains(&names_json(&[named("a", 4)])),
        "two mutants of one name in two shards were read as one: {findings:?}"
    );
    let both = [first(), shard(1, &[(2, MISSED), (4, CAUGHT)])];
    let (findings, tighter, measures) = judged(&table, &both)?;
    ensure!(
        findings.is_empty() && tighter.is_empty(),
        "{findings:?} {tighter:?}"
    );
    let (lines, findings) = rows(&table, &measures);
    let want = names_json(&[named("a", 1), named("a", 2)]);
    ensure!(
        findings.is_empty() && lines == [format!("scopes.demo-a.missed = {want}")],
        "{lines:?} {findings:?}"
    );
    Ok(4)
}

fn case_check_refusals() -> Result<usize, String> {
    let table = fixture_table(&[])?;
    let held = [(1, MISSED), (2, MISSED), (3, CAUGHT)];
    let with_outcomes = |outcomes: String| {
        let mut run = run_over("demo-a", "a", 1..=3, &held);
        run.outcomes.1 = Ok(outcomes);
        run
    };
    let with_listing = |listed: Pj| {
        let mut run = run_over("demo-a", "a", 1..=3, &held);
        run.listed.1 = Ok(pyjson::dumps(&listed));
        run
    };
    let placeless = Pj::List(vec![with(mutant_at("a", 1), "name", Pj::s("replace f"))]);
    let cases: Vec<(Run, &str, &str)> = vec![
        (
            with_outcomes(outcomes_of("a", &held, Some("Failure"), Some("1.2.3"))),
            "did not pass",
            "a baseline that failed",
        ),
        (
            with_outcomes(outcomes_of("a", &held, None, Some("1.2.3"))),
            "0 baseline runs",
            "no baseline",
        ),
        (
            with_outcomes(outcomes_of("a", &held, Some("Success"), Some("9.9.9"))),
            "written by cargo-mutants 9.9.9",
            "another version",
        ),
        (
            with_outcomes("{}".to_string()),
            "holds no outcomes list",
            "a file of no outcomes",
        ),
        (
            run_over("demo-a", "c", 1..=1, &[(1, CAUGHT)]),
            "is no mutant of scope demo-a",
            "a file the scope does not declare",
        ),
        (
            run_over("demo-a", "a", 1..=1, &[(1, CAUGHT), (9, CAUGHT)]),
            "is no mutant of scope demo-a",
            "an outcome of no listed mutant",
        ),
        (
            run_over("demo-a", "a", 1..=2, &[(1, "Exploded"), (2, CAUGHT)]),
            "Exploded",
            "an unknown summary",
        ),
        (
            run_over("demo-a", "a", 1..=2, &[(1, "Unviable"), (2, "Timeout")]),
            "never asked",
            "a run that judged no mutant",
        ),
        (
            with_listing(Pj::Null),
            "holds no list of mutants",
            "a listing that is none",
        ),
        (
            with_listing(placeless),
            "does not begin with the place",
            "a mutant whose name says no place",
        ),
        (
            with_listing(Pj::List(vec![mutant_at("a", 1), mutant_at("a", 1)])),
            "twice",
            "a listing that holds a mutant twice",
        ),
    ];
    let count = cases.len();
    for (run, needle, what) in cases {
        let (findings, _, _) = judged(&table, &[run])?;
        ensure!(
            findings.iter().any(|f| f.contains(needle)),
            "{what} was read as a measurement: {findings:?}"
        );
    }
    let table = fixture_table(&[("demo-a", "shards", Pj::Int(2))])?;
    let twice = [0, 1].map(|k| run_over(&format!("demo-a-shard-{k}-of-2"), "a", 1..=3, &held));
    let (findings, _, _) = judged(&table, &twice)?;
    ensure!(
        findings.iter().any(|f| f.contains("counted again")),
        "{findings:?}"
    );
    Ok(count + 1)
}

fn case_missed_line() -> Result<usize, String> {
    let table = fixture_table(&[])?;
    let run = run_over("demo-a", "a", 1..=2, &[(1, CAUGHT), (2, MISSED)]);
    let part = table.part("demo-a").ok_or("no fixture part demo-a")?;
    let (measure, _) = read_run(&run, part, &table.version, &mut BTreeMap::new());
    let mut shown = Report::default();
    judge("demo-a", part, &measure, &mut shown);
    ensure!(
        shown.stdout.contains(&format!(
            "  Cmut demo-a: caught 1, missed 1, unviable 0, timeout 0, kill rate 0.5000\n    \
             missed: {} (line 2)\n",
            named("a", 2)
        )),
        "{}",
        shown.stdout
    );
    Ok(1)
}

type Case = fn() -> Result<usize, String>;

const CASES: [Case; 8] = [
    case_package_dirs,
    case_table_clean,
    case_table_refusals,
    case_argv,
    case_check_rows,
    case_shards,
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
                "session-core-sequence-shard-0-of-6",
                "--output",
                "target/cmut/session-core-sequence-shard-0-of-6/out",
                "--jobs",
                "2",
            ],
            &["--argv", "session-core-sequence-shard-0-of-6", "--listing"],
        ]
    }

    /// Layer Cmut's judgement of what a part's run wrote, and the list it measures: a run of a
    /// scope of the tree's table that misses what its row holds.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        use serde_json::{json, Value};
        const SCOPE: &str = "codecs-hand-written";
        let cx = Context::new(crate::gate::this_repository());
        let text = cx
            .corpus()
            .expect("the tree's corpus reads")
            .text(TABLE)
            .expect("the table reads")
            .expect("the tree holds the table");
        let table: Value = serde_json::from_str(text).expect("the table is JSON");
        let scope = &table["scopes"][SCOPE];
        let held = scope["missed"].as_array().expect("the scope is measured");
        let mutants: Vec<Value> = held
            .iter()
            .enumerate()
            .map(|(line, name)| {
                let name = name.as_str().expect("a row holds names");
                let (file, change) = name.split_once(": ").expect("a name begins with its file");
                json!({
                    "name": format!("{file}:{line}:5: {change}"),
                    "file": file,
                    "span": {"start": {"line": line, "column": 5}},
                })
            })
            .collect();
        let outcomes: Vec<Value> =
            std::iter::once(json!({"scenario": "Baseline", "summary": "Success"}))
                .chain(mutants.iter().map(
                    |mutant| json!({"scenario": {"Mutant": mutant}, "summary": "MissedMutant"}),
                ))
                .collect();
        std::fs::create_dir_all(scratch.join("mutants.out")).expect("a directory for the run");
        lane_file(scratch, "listed.json", &json!(mutants).to_string());
        lane_file(
            scratch,
            "mutants.out/outcomes.json",
            &json!({"outcomes": outcomes, "cargo_mutants_version": table["cargo_mutants_version"]})
                .to_string(),
        );
        let run = format!("{SCOPE}={}", scratch.display());
        vec![
            LaneRun::of(&["--check", &run]),
            LaneRun::of(&["--rows", &run]),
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
        assert_eq!(case_table_refusals(), Ok(19));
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
        assert_eq!(case_argv(), Ok(3));
        assert_eq!(py_g(3.0), "3");
        assert_eq!(py_g(2.5), "2.5");
        assert_eq!(py_g(1234567.0), "1.23457e+06");
        assert_eq!(py_g(0.0001), "0.0001");
        assert_eq!(py_g(0.00001), "1e-05");
    }

    #[test]
    fn mutation_ratchet_judges_a_mutant_by_its_name() {
        assert_eq!(case_check_rows(), Ok(8));
    }

    #[test]
    fn mutation_ratchet_judges_a_shard_by_the_mutants_it_ran() {
        assert_eq!(case_shards(), Ok(4));
    }

    #[test]
    fn mutation_ratchet_refuses_what_is_not_a_measurement() {
        assert_eq!(case_check_refusals(), Ok(12));
    }

    // The planner's lister (`runci_plan.py --scope-parts`) names the parts without this gate, and
    // `lane_verdicts.py --check` holds the workflow's list equal to what it names.
    #[test]
    fn mutation_ratchet_names_the_parts_the_nightly_workflow_runs() {
        let cx = Context::new(crate::gate::this_repository());
        let report = MutationRatchet.main(&cx, &["--parts-json".to_string()]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        let parts = report.stdout.trim().replace("\", \"", "\",\"");
        let workflow = cx
            .corpus()
            .expect("the tree's corpus reads")
            .text(".github/workflows/mutation.yml")
            .expect("the workflow reads")
            .expect("the tree holds the workflow");
        assert!(
            workflow.contains(&format!("{{\"mutants\":{parts}}}")),
            "{parts}"
        );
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
            "mutation_ratchet_gate selftest: 49 cases pass\n"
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
