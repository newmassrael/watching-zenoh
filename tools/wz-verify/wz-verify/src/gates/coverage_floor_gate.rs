// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `coverage-floor`: the line, branch and function coverage of the cooperative engine's crates,
//! and of the modules a row names, held to a committed floor so that it can only rise.
//!
//! The gate Layer Vcov of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! coverage_floor_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. CI runs `--declared` and
//! `--selftest`; the coverage lane runs `--check` and `--fill` on the export it wrote. The lane's
//! crates are [`verify_plan::crates_of`]; JSON is read and written by `pyjson`, as Python's `json`
//! does.
//!
//! # The rule
//!
//! The line, branch and function coverage of the cooperative engine's crates, and of the modules a
//! row names, is held to a committed floor (`deploy/coverage_floor.json`) so that it can only rise.
//! A crate's figure is the sum over its source files, the files that hold only tests left out; a
//! module's is its file and its directory's. `--check` reads the coverage lane's `llvm-cov` export:
//! a measure below its floor by more than the tolerance, a row the export does not reach and a
//! crate of the lane with no row are findings, and a measure above its floor prints the row to
//! commit; `--fill` writes the measured rows, and `--declared` holds the table's rows to the lane's
//! crates and the tree's modules.
//!
//! # Differences from the script
//!
//! 1. The committed table and the tree `--declared` looks at are the corpus's; a table named by
//!    `--table`, an export and the output files are read and written on the disk, as the script
//!    does.
//! 2. An input the script dies on with a traceback (exit 1) is the exception's own line on stderr
//!    here, exit 1: a table named by `--table` that is not UTF-8, an export's file or function
//!    entry that is not an object, a count `int()` cannot take, and an output path that cannot be
//!    made or written.
//! 3. An export function whose `filenames` or `regions` (or its first region) is not a list,
//!    and a count written as a string beyond 64 bits: the script reads some of these shapes its
//!    own way and dies on the rest; the port refuses each with one line, exit 1. llvm-cov writes
//!    none of them.
//! 4. A legacy symbol's `$u...$` escape that names no Unicode scalar value stays as written; the
//!    script makes a surrogate of it or dies.
//! 5. A selftest case that fails is `AssertionError: <message>` on stderr, exit 1, where the
//!    script prints a traceback.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::Outside;
use wz_corpus::{py, Corpus};

use super::no_heap_ratchet_gate::pyjson::{self, dumps, float_repr, repr, str_of, Pj};
use super::no_heap_ratchet_gate::{os_error, path_str};
use super::unhonoured_kind_evidence_gate::decode_error;
#[cfg(test)]
use crate::gate::{lane_file, LaneRun};
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::pylib::verify_plan;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the coverage export --check or --fill names",
        "the location of the tree",
        "the table --table names",
    ],
};

const TABLE: &str = "deploy/coverage_floor.json";
const SCHEMA: &str = "wz-coverage-floor/2";
const SUMMARY_SCHEMA: &str = "wz-coverage-summary/1";
const EXPORT_TYPE: &str = "llvm.coverage.json.export";
/// The table's keys, sorted as the script names them.
const TABLE_KEYS: [&str; 5] = ["about", "crates", "modules", "schema", "tolerance"];
/// What a row is the floor of, by the table's key that holds it.
const KINDS: [(&str, &str); 2] = [("crates", "crate"), ("modules", "module")];
const MEASURES: [&str; 3] = ["lines", "branches", "functions"];
const NOUN: [&str; 3] = ["line", "branch", "function"];
/// The tolerance is in percentage points; a run's interleaving can move which lines a threaded
/// test reaches, never by whole points.
const MAX_TOLERANCE: i64 = 5;
const LAYER: &str = "Vcov";
const LEGACY_ESCAPES: [(&str, &str); 8] = [
    ("$SP$", "@"),
    ("$BP$", "*"),
    ("$RF$", "&"),
    ("$LT$", "<"),
    ("$GT$", ">"),
    ("$LP$", "("),
    ("$RP$", ")"),
    ("$C$", ","),
];

static LEGACY_HASH: LazyLock<Re> = LazyLock::new(|| Re::new(r"h[0-9a-f]{16}", pyre::NONE));
static LEGACY_UNICODE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\$u([0-9a-f]+)\$", pyre::NONE));

/// Each measure's (covered, counted), in `MEASURES` order.
type Tally = [(i128, i128); 3];

/// A row's floors, in `MEASURES` order: a number, or null for a row not filled yet.
type Row = [Pj; 3];

/// Rows by name, in the table's order.
type Rows = Vec<(String, Row)>;

/// The rows of each kind, in `KINDS` order.
type RowsByKind = Vec<(&'static str, Rows)>;

/// The most-run instantiation of each function, by its crate, file and line.
type Ran = BTreeMap<(String, String, i128), (i128, String)>;

/// What an export says of the crates.
#[derive(Debug, Default, PartialEq)]
struct Reading {
    /// Each crate's tally, in the table's order.
    tallies: Vec<(String, Tally)>,
    /// Each crate's functions no instantiation of which ran, as `path:line<TAB>name`.
    uncovered: Vec<(String, Vec<String>)>,
    /// Each source file's tally, by its path from the tree's root.
    files: BTreeMap<String, Tally>,
}

/// A table read: the tolerance and the rows of each kind.
#[derive(Debug)]
struct Table {
    tolerance: f64,
    crates: Rows,
    modules: Rows,
}

impl Table {
    fn rows(&self, kind: &str) -> &Rows {
        if kind == "crates" {
            &self.crates
        } else {
            &self.modules
        }
    }
}

/// One measure of one row, judged.
#[derive(Clone, Debug)]
struct Judged {
    name: String,
    measure: usize,
    outcome: &'static str,
    sentence: String,
    figure: Option<f64>,
    kind: &'static str,
}

/// Why a table or an export was not read: the script's `Refused`, or the line of the exception
/// that ends the script.
#[derive(Debug, PartialEq)]
enum Refusal {
    Refused(String),
    Crash(String),
}

/// Python's `a // b`.
fn floor_div(a: i128, b: i128) -> i128 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

/// The covered share in percent, rounded down to two places.
fn floor_percent(covered: i128, count: i128) -> f64 {
    floor_div(covered * 10000, count) as f64 / 100.0
}

/// Whether a path under a crate's `src/` holds only tests.
fn is_test_file(rest: &str) -> bool {
    let parts: Vec<&str> = rest.split('/').collect();
    let (name, dirs) = parts.split_last().unwrap_or((&"", &[]));
    dirs.contains(&"tests") || *name == "tests.rs" || name.ends_with("_tests.rs")
}

/// The crate a source file belongs to and its path from the tree's root, or none for a file
/// outside every crate's sources or one that holds only tests.
fn place(filename: &str, crates: &[String]) -> Option<(String, String)> {
    let norm = filename.replace('\\', "/");
    for krate in crates {
        let marker = format!("crates/{krate}/src/");
        let at = if norm.starts_with(&marker) {
            0
        } else {
            match norm.find(&format!("/{marker}")) {
                Some(at) => at + 1,
                None => continue,
            }
        };
        if is_test_file(&norm[at + marker.len()..]) {
            return None;
        }
        return Some((krate.clone(), norm[at..].to_string()));
    }
    None
}

/// A legacy Rust symbol's path without its hash; any other name as it is. A local function's
/// record carries its file in front of the symbol, which is dropped.
fn demangle(name: &str) -> String {
    let Some(at) = name.find("_ZN") else {
        return name.to_string();
    };
    let text: Vec<char> = name[at + 3..].chars().collect();
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < text.len() && text[i] != 'E' {
        let mut j = i;
        while j < text.len() && text[j].is_ascii_digit() {
            j += 1;
        }
        if j == i {
            return name.to_string();
        }
        let digits: String = text[i..j].iter().collect();
        let Ok(length) = digits.parse::<usize>() else {
            return name.to_string();
        };
        let end = j.saturating_add(length);
        if end > text.len() {
            return name.to_string();
        }
        parts.push(text[j..end].iter().collect());
        i = end;
    }
    if i >= text.len() || parts.is_empty() {
        return name.to_string();
    }
    if parts
        .last()
        .is_some_and(|last| LEGACY_HASH.fullmatch(last).is_some())
    {
        parts.pop();
    }
    parts
        .iter()
        .map(|part| unescape(part))
        .collect::<Vec<_>>()
        .join("::")
}

fn unescape(part: &str) -> String {
    let part = match part.strip_prefix('_') {
        Some(rest) if rest.starts_with('$') => rest,
        _ => part,
    };
    let mut part = part.replace("..", "::");
    for (escape, char) in LEGACY_ESCAPES {
        part = part.replace(escape, char);
    }
    LEGACY_UNICODE.sub(&part, |m| {
        u32::from_str_radix(m.g(1), 16)
            .ok()
            .and_then(char::from_u32)
            .map_or_else(|| m.whole().to_string(), |c| c.to_string())
    })
}

/// The name of a value's Python type.
fn type_name(value: &Pj) -> &'static str {
    match value {
        Pj::Null => "NoneType",
        Pj::Bool(_) => "bool",
        Pj::Int(_) => "int",
        Pj::Float(_) => "float",
        Pj::Str(_) => "str",
        Pj::List(_) => "list",
        Pj::Dict(_) => "dict",
    }
}

/// Python's truth of a value.
fn truthy(value: &Pj) -> bool {
    match value {
        Pj::Null => false,
        Pj::Bool(b) => *b,
        Pj::Int(n) => *n != 0,
        Pj::Float(f) => *f != 0.0,
        Pj::Str(s) => !s.is_empty(),
        Pj::List(items) => !items.is_empty(),
        Pj::Dict(items) => !items.is_empty(),
    }
}

fn no_get(value: &Pj) -> String {
    format!(
        "AttributeError: '{}' object has no attribute 'get'",
        type_name(value)
    )
}

/// `(value or {})`, read with `.get`: none for a falsy value.
fn object_or_empty(value: Option<&Pj>) -> Result<Option<&Pj>, String> {
    match value {
        Some(v) if truthy(v) => match v {
            Pj::Dict(_) => Ok(Some(v)),
            other => Err(no_get(other)),
        },
        _ => Ok(None),
    }
}

/// `(value or [])` iterated, each item read with `.get`.
fn entries_of(value: Option<&Pj>) -> Result<&[Pj], String> {
    let items = match value {
        Some(v) if truthy(v) => match v {
            Pj::List(items) => items.as_slice(),
            Pj::Dict(_) | Pj::Str(_) => return Err(no_get(&Pj::s(""))),
            other => {
                return Err(format!(
                    "TypeError: '{}' object is not iterable",
                    type_name(other)
                ))
            }
        },
        _ => &[],
    };
    match items.iter().find(|item| !matches!(item, Pj::Dict(_))) {
        Some(item) => Err(no_get(item)),
        None => Ok(items),
    }
}

/// `(value or [])` of a function record, which llvm-cov writes as a list.
fn list_or_empty<'p>(value: Option<&'p Pj>, what: &str) -> Result<&'p [Pj], String> {
    match value {
        Some(v) if truthy(v) => match v {
            Pj::List(items) => Ok(items),
            other => Err(format!(
                "the export's function {what} is a {}, not a list",
                type_name(other)
            )),
        },
        _ => Ok(&[]),
    }
}

/// `int(value)` of a count or a line an export holds.
fn int_of(value: &Pj) -> Result<i128, String> {
    match value {
        Pj::Int(n) => Ok(*n),
        Pj::Bool(b) => Ok(i128::from(*b)),
        Pj::Float(f) if f.is_nan() => {
            Err("ValueError: cannot convert float NaN to integer".to_string())
        }
        Pj::Float(f) if f.is_infinite() => {
            Err("OverflowError: cannot convert float infinity to integer".to_string())
        }
        Pj::Float(f) => Ok(f.trunc() as i128),
        Pj::Str(s) => py::int(s).map(i128::from).ok_or_else(|| {
            format!(
                "ValueError: invalid literal for int() with base 10: {}",
                repr(value)
            )
        }),
        other => Err(format!(
            "TypeError: int() argument must be a string, a bytes-like object or a real number, \
             not '{}'",
            type_name(other)
        )),
    }
}

/// `int(d.get(key, 0))`.
fn count_of(object: Option<&Pj>, key: &str) -> Result<i128, String> {
    object.and_then(|o| o.get(key)).map_or(Ok(0), int_of)
}

fn read_export(doc: &Pj, crates: &[String]) -> Result<Reading, Refusal> {
    if doc.get("type").and_then(Pj::as_str) != Some(EXPORT_TYPE) {
        return Err(Refusal::Refused(format!(
            "the export is not an {EXPORT_TYPE} document"
        )));
    }
    let data = match doc.get("data").and_then(Pj::as_list) {
        Some([first @ Pj::Dict(_), ..]) => first,
        _ => {
            return Err(Refusal::Refused(
                "the export holds no data object".to_string(),
            ))
        }
    };
    let mut reading = Reading {
        tallies: crates.iter().map(|c| (c.clone(), [(0, 0); 3])).collect(),
        uncovered: crates.iter().map(|c| (c.clone(), Vec::new())).collect(),
        files: BTreeMap::new(),
    };
    for entry in entries_of(data.get("files")).map_err(Refusal::Crash)? {
        let filename = entry.get("filename").map_or(String::new(), str_of);
        let Some((krate, path)) = place(&filename, crates) else {
            continue;
        };
        let summary = object_or_empty(entry.get("summary")).map_err(Refusal::Crash)?;
        let mut tally = [(0, 0); 3];
        for (slot, measure) in tally.iter_mut().zip(MEASURES) {
            let figures =
                object_or_empty(summary.and_then(|s| s.get(measure))).map_err(Refusal::Crash)?;
            *slot = (
                count_of(figures, "covered").map_err(Refusal::Crash)?,
                count_of(figures, "count").map_err(Refusal::Crash)?,
            );
        }
        let own = reading.files.entry(path).or_insert([(0, 0); 3]);
        add(own, &tally);
        if let Some((_, total)) = reading.tallies.iter_mut().find(|(c, _)| *c == krate) {
            add(total, &tally);
        }
    }
    let mut ran = Ran::new();
    for function in entries_of(data.get("functions")).map_err(Refusal::Crash)? {
        let filenames =
            list_or_empty(function.get("filenames"), "filenames").map_err(Refusal::Crash)?;
        let regions = list_or_empty(function.get("regions"), "regions").map_err(Refusal::Crash)?;
        let Some(first) = regions.first().filter(|_| !filenames.is_empty()) else {
            continue;
        };
        let Pj::List(first) = first else {
            return Err(Refusal::Crash(format!(
                "the export's function region is a {}, not a list",
                type_name(first)
            )));
        };
        if first.len() < 6 {
            continue;
        }
        let index = match &first[5] {
            Pj::Int(index) => usize::try_from(*index).ok(),
            Pj::Bool(b) => Some(usize::from(*b)),
            _ => None,
        };
        let path = index
            .and_then(|i| filenames.get(i))
            .unwrap_or(&filenames[0]);
        let Some((krate, path)) = place(&str_of(path), crates) else {
            continue;
        };
        let key = (krate, path, int_of(&first[0]).map_err(Refusal::Crash)?);
        let count = count_of(Some(function), "count").map_err(Refusal::Crash)?;
        if ran.get(&key).is_none_or(|best| count > best.0) {
            let name = function.get("name").map_or(String::new(), str_of);
            ran.insert(key, (count, demangle(&name)));
        }
    }
    for ((krate, path, line), (count, name)) in ran {
        if count == 0 {
            if let Some((_, list)) = reading.uncovered.iter_mut().find(|(c, _)| *c == krate) {
                list.push(format!("{path}:{line}\t{name}"));
            }
        }
    }
    Ok(reading)
}

fn add(total: &mut Tally, tally: &Tally) {
    for (sum, (covered, count)) in total.iter_mut().zip(tally) {
        sum.0 += covered;
        sum.1 += count;
    }
}

/// Each module's measures: the sum over its file and the files of its directory.
fn module_tallies(reading: &Reading, modules: &[&String]) -> Vec<(String, Tally)> {
    modules
        .iter()
        .map(|module| {
            let directory = match module.strip_suffix(".rs") {
                Some(stem) => format!("{stem}/"),
                None => format!("{module}/"),
            };
            let mut tally = [(0, 0); 3];
            for (path, own) in &reading.files {
                if path == *module || path.starts_with(&directory) {
                    add(&mut tally, own);
                }
            }
            ((*module).clone(), tally)
        })
        .collect()
}

fn module_names(table: &Table) -> Vec<&String> {
    table.modules.iter().map(|(name, _)| name).collect()
}

fn tallies_of(reading: &Reading, table: &Table, kind: &str) -> Vec<(String, Tally)> {
    if kind == "crates" {
        return reading.tallies.clone();
    }
    module_tallies(reading, &module_names(table))
}

fn is_number(value: &Pj) -> bool {
    matches!(value, Pj::Int(_) | Pj::Float(_))
}

fn number(value: &Pj) -> f64 {
    match value {
        Pj::Int(n) => *n as f64,
        Pj::Float(f) => *f,
        _ => f64::NAN,
    }
}

/// Whether an object's keys are exactly `want`.
fn has_keys(value: &Pj, want: &[&str]) -> bool {
    value.as_dict().is_some_and(|pairs| {
        let mut keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        let mut want = want.to_vec();
        want.sort_unstable();
        keys == want
    })
}

/// The rows of one kind of a table, each finding of a malformed one added to `findings`.
fn rows_of(raw: &Pj, kind: &str, findings: &mut Vec<String>) -> Rows {
    let mut rows = Rows::new();
    let Some(raw) = raw.as_dict() else {
        findings.push(format!("`{kind}` is not an object of rows"));
        return rows;
    };
    for (name, row) in raw {
        if !has_keys(row, &MEASURES) {
            findings.push(format!(
                "{name}: a row has exactly the keys {}",
                MEASURES.join(", ")
            ));
            continue;
        }
        let values: Row = MEASURES.map(|measure| row.get(measure).cloned().unwrap_or(Pj::Null));
        for (measure, value) in MEASURES.iter().zip(&values) {
            if value.is_null() {
                continue;
            }
            let v = number(value);
            if !is_number(value) || !(0.0..=100.0).contains(&v) {
                findings.push(format!(
                    "{name} {measure}: a floor is null or a percent from 0 to 100, not {}",
                    repr(value)
                ));
            } else if (v * 100.0 - (v * 100.0).round_ties_even()).abs() > 1e-6 {
                findings.push(format!(
                    "{name} {measure}: the floor {} has more than two decimal places, which no \
                     row --fill writes has",
                    str_of(value)
                ));
            }
        }
        rows.push((name.clone(), values));
    }
    rows
}

/// The crate whose sources `module` is a file of, or none when it names none.
fn module_crate(module: &str) -> Option<&str> {
    let parts: Vec<&str> = module.split('/').collect();
    if parts.len() < 4
        || parts[0] != "crates"
        || parts[2] != "src"
        || is_test_file(&parts[3..].join("/"))
    {
        return None;
    }
    Some(parts[1])
}

/// `json.loads(text, object_pairs_hook=refuse_duplicates)`.
fn load_doc(text: &str) -> Result<Pj, String> {
    let refuse: pyjson::Hook = &|pairs: &[(String, Pj)]| {
        let mut seen = std::collections::BTreeSet::new();
        for (key, _) in pairs {
            if !seen.insert(key.as_str()) {
                return Err(format!("the key {key} is written twice"));
            }
        }
        Ok(())
    };
    pyjson::loads(text, Some(refuse)).map_err(|e| match e {
        pyjson::Error::Decode(message) => format!("the table is not JSON: {message}"),
        pyjson::Error::Hook(message) => message,
    })
}

/// The tolerance and the rows of a table; refused with every finding when it is not one.
fn load_table(text: &str) -> Result<Table, String> {
    let doc = load_doc(text)?;
    if !has_keys(&doc, &TABLE_KEYS) {
        return Err(format!(
            "the table is an object with exactly the keys {}",
            TABLE_KEYS.join(", ")
        ));
    }
    let field = |key: &str| doc.get(key).cloned().unwrap_or(Pj::Null);
    let mut findings = Vec::new();
    if field("schema").as_str() != Some(SCHEMA) {
        findings.push(format!("the schema is not {SCHEMA}"));
    }
    let tolerance = field("tolerance");
    let t = number(&tolerance);
    if !is_number(&tolerance) || !(0.0..MAX_TOLERANCE as f64).contains(&t) {
        findings.push(format!(
            "`tolerance` is a number of percentage points from 0 up to, not including, \
             {MAX_TOLERANCE}"
        ));
    }
    let crates_raw = field("crates");
    if crates_raw.as_dict().is_none_or(|rows| rows.is_empty()) {
        findings.push("`crates` holds no crate, and a table of none holds nothing".to_string());
    }
    let crates = rows_of(&crates_raw, "crates", &mut findings);
    let modules = rows_of(&field("modules"), "modules", &mut findings);
    for (module, _) in &modules {
        match module_crate(module) {
            Some(owner) if module.ends_with(".rs") => {
                if !crates.iter().any(|(c, _)| c == owner) {
                    findings.push(format!(
                        "{module}: a module of {owner}, which the table has no row for, so the \
                         export is not read for it"
                    ));
                }
            }
            _ => findings.push(format!(
                "{module}: a module is the path of a source file under crates/<crate>/src/"
            )),
        }
    }
    if !findings.is_empty() {
        return Err(findings.join("; "));
    }
    Ok(Table {
        tolerance: t,
        crates,
        modules,
    })
}

fn judge(reading: &Reading, table: &Table) -> Vec<Judged> {
    let mut out = Vec::new();
    let tolerance = table.tolerance;
    for (kind, noun) in KINDS {
        let tallies = tallies_of(reading, table, kind);
        for (name, row) in table.rows(kind) {
            let judged = |measure: usize, outcome: &'static str, sentence: String, figure| Judged {
                name: name.clone(),
                measure,
                outcome,
                sentence,
                figure,
                kind,
            };
            let tally = tallies.iter().find(|(n, _)| n == name).map(|(_, t)| *t);
            let Some(tally) = tally.filter(|t| t[0].1 != 0) else {
                out.push(judged(
                    0,
                    "FAIL",
                    format!(
                        "the export holds no line of the {noun}'s sources: its tests did not run \
                         under the instrumented build, or the export left them out"
                    ),
                    None,
                ));
                continue;
            };
            for (m, (covered, count)) in tally.iter().enumerate() {
                if *count == 0 {
                    // A module with no branch has no branch to cover; a crate with none was not
                    // built with branch coverage.
                    if kind == "modules" && m != 0 {
                        out.push(judged(
                            m,
                            "PASS",
                            format!("the {noun} has no {}", NOUN[m]),
                            None,
                        ));
                        continue;
                    }
                    let why = if m == 1 {
                        " (no branch region: the build was not made with branch coverage, \
                         -Zcoverage-options=branch)"
                    } else {
                        ""
                    };
                    out.push(judged(
                        m,
                        "FAIL",
                        format!("the export counts no {}{why}", NOUN[m]),
                        None,
                    ));
                    continue;
                }
                let figure = floor_percent(*covered, *count);
                let shown = format!("{figure:.2}% ({covered} of {count})");
                if row[m].is_null() {
                    out.push(judged(
                        m,
                        "NOT-MEASURED",
                        format!("{shown}; the row is not filled yet"),
                        Some(figure),
                    ));
                    continue;
                }
                let floor = number(&row[m]);
                let (outcome, sentence) = if figure < floor - tolerance - 1e-9 {
                    (
                        "FAIL",
                        format!(
                            "{shown} is below its floor {floor:.2}% by more than the tolerance \
                             of {} point(s)",
                            float_repr(tolerance)
                        ),
                    )
                } else if figure > floor + 1e-9 {
                    (
                        "PASS",
                        format!("{shown} is above its floor {floor:.2}%: commit the tighter row"),
                    )
                } else {
                    ("PASS", format!("{shown}, floor {floor:.2}%"))
                };
                out.push(judged(m, outcome, sentence, Some(figure)));
            }
        }
    }
    out
}

/// The rows a reading writes, by kind: each measure's figure where it is above the row or the
/// row is not filled, and the row as it is otherwise.
fn filled_rows(judged: &[Judged], table: &Table) -> RowsByKind {
    let mut out: RowsByKind = KINDS
        .iter()
        .map(|(kind, _)| (*kind, table.rows(kind).clone()))
        .collect();
    for item in judged {
        let Some(figure) = item.figure else {
            continue;
        };
        let row = out
            .iter_mut()
            .find(|(k, _)| *k == item.kind)
            .and_then(|(_, rows)| rows.iter_mut().find(|(n, _)| *n == item.name));
        if let Some((_, row)) = row {
            let floor = &row[item.measure];
            if floor.is_null() || figure > number(floor) {
                row[item.measure] = Pj::Float(figure);
            }
        }
    }
    out
}

fn row_json(row: &Row) -> Pj {
    Pj::dict(
        MEASURES
            .iter()
            .zip(row.iter())
            .map(|(m, v)| (*m, v.clone())),
    )
}

fn format_rows(rows: &RowsByKind) -> String {
    let parts: Vec<String> = rows
        .iter()
        .map(|(kind, rows)| {
            let body: Vec<String> = rows
                .iter()
                .map(|(name, row)| {
                    format!(
                        "    {}: {}",
                        dumps(&Pj::s(name.as_str())),
                        dumps(&row_json(row))
                    )
                })
                .collect();
            if body.is_empty() {
                format!("  \"{kind}\": {{}}")
            } else {
                format!("  \"{kind}\": {{\n{}\n  }}", body.join(",\n"))
            }
        })
        .collect();
    parts.join(",\n")
}

/// `json.dumps(value, indent=2)` of a value at `depth`.
fn dumps_indented(value: &Pj, depth: usize) -> String {
    let pad = |d: usize| " ".repeat(2 * d);
    match value {
        Pj::List(items) if !items.is_empty() => {
            let body: Vec<String> = items
                .iter()
                .map(|v| format!("{}{}", pad(depth + 1), dumps_indented(v, depth + 1)))
                .collect();
            format!("[\n{}\n{}]", body.join(",\n"), pad(depth))
        }
        Pj::Dict(items) if !items.is_empty() => {
            let body: Vec<String> = items
                .iter()
                .map(|(k, v)| {
                    format!(
                        "{}{}: {}",
                        pad(depth + 1),
                        dumps(&Pj::s(k.as_str())),
                        dumps_indented(v, depth + 1)
                    )
                })
                .collect();
            format!("{{\n{}\n{}}}", body.join(",\n"), pad(depth))
        }
        other => dumps(other),
    }
}

fn summary_of(reading: &Reading, table: &Table) -> Pj {
    let shape = |tallies: &[(String, Tally)]| {
        Pj::dict(tallies.iter().map(|(name, tally)| {
            let measures = MEASURES.iter().zip(tally).map(|(m, (c, n))| {
                let percent = if *n != 0 {
                    Pj::Float(floor_percent(*c, *n))
                } else {
                    Pj::Null
                };
                (
                    *m,
                    Pj::dict([
                        ("covered", Pj::Int(*c)),
                        ("count", Pj::Int(*n)),
                        ("percent", percent),
                    ]),
                )
            });
            (name.as_str(), Pj::dict(measures))
        }))
    };
    Pj::dict([
        ("schema", Pj::s(SUMMARY_SCHEMA)),
        ("crates", shape(&reading.tallies)),
        (
            "modules",
            shape(&module_tallies(reading, &module_names(table))),
        ),
    ])
}

fn write_out(path: &str, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| os_error(&e, &path_str(path)))
}

fn crate_names(table: &Table) -> Vec<String> {
    table.crates.iter().map(|(name, _)| name.clone()).collect()
}

fn read_both(doc: &Pj, table_text: &str) -> Result<(Table, Reading), Refusal> {
    let table = load_table(table_text).map_err(Refusal::Refused)?;
    let reading = read_export(doc, &crate_names(&table))?;
    Ok((table, reading))
}

/// The exit code of a check in which no row fails and one is not filled yet: no pass, and no
/// failure of the export either, which was read and judged whole.
const UNMEASURED: u8 = 3;

fn check(
    doc: &Pj,
    table_text: &str,
    summary_out: Option<&str>,
    uncovered_out: Option<&str>,
) -> Report {
    let mut report = Report::default();
    let (table, reading) = match read_both(doc, table_text) {
        Ok(read) => read,
        Err(Refusal::Refused(error)) => {
            report.err(format!("  coverage-floor FAIL: {error}"));
            report.code = 1;
            return report;
        }
        Err(Refusal::Crash(error)) => return Report::refused(error),
    };
    if let Some(path) = summary_out {
        let text = dumps_indented(&summary_of(&reading, &table), 0) + "\n";
        if let Err(e) = write_out(path, &text) {
            return Report::refused(e);
        }
    }
    if let Some(path) = uncovered_out {
        let lines: Vec<String> = reading
            .uncovered
            .iter()
            .flat_map(|(krate, entries)| entries.iter().map(move |e| format!("{krate}\t{e}")))
            .collect();
        let mut text = format!("# functions no test reached: {}\n", lines.len());
        for line in &lines {
            text.push_str(line);
            text.push('\n');
        }
        if let Err(e) = write_out(path, &text) {
            return Report::refused(e);
        }
    }
    let judged = judge(&reading, &table);
    for item in &judged {
        let line = format!(
            "  coverage-floor {} {} {}: {}",
            item.outcome, item.name, MEASURES[item.measure], item.sentence
        );
        if item.outcome == "FAIL" {
            report.err(line);
        } else {
            report.out(line);
        }
    }
    for (krate, entries) in &reading.uncovered {
        report.out(format!(
            "  coverage-floor: {krate}: {} function(s) no test reached",
            entries.len()
        ));
    }
    let failed = judged.iter().any(|i| i.outcome == "FAIL");
    let unmeasured = judged.iter().any(|i| i.outcome == "NOT-MEASURED");
    if !failed && (unmeasured || judged.iter().any(|i| i.sentence.contains("tighter"))) {
        report.out(format!(
            "  coverage-floor: the rows this reading writes, to commit in {TABLE}:"
        ));
        report.out(format_rows(&filled_rows(&judged, &table)));
    }
    if failed {
        report.code = 1;
    } else if unmeasured {
        report.err(format!(
            "  coverage-floor NOT-MEASURED: a row is not filled yet (Layer {LAYER} reads no pass \
             from it)"
        ));
        report.code = UNMEASURED;
    }
    report
}

/// The rows an export writes, or none with the reason; and the notes of what it does not write.
type Filled = (Option<RowsByKind>, Vec<String>);

/// `fill`: Err carries the line of an exception that ends the script.
fn fill(doc: &Pj, table_text: &str) -> Result<Filled, String> {
    let (table, reading) = match read_both(doc, table_text) {
        Ok(read) => read,
        Err(Refusal::Refused(error)) => return Ok((None, vec![error])),
        Err(Refusal::Crash(error)) => return Err(error),
    };
    let judged = judge(&reading, &table);
    let mut notes: Vec<String> = judged
        .iter()
        .filter(|i| i.outcome == "FAIL")
        .map(|i| format!("{} {}: {}", i.name, MEASURES[i.measure], i.sentence))
        .collect();
    for i in &judged {
        let Some(figure) = i.figure else {
            continue;
        };
        let floor = table
            .rows(i.kind)
            .iter()
            .find(|(n, _)| *n == i.name)
            .map(|(_, row)| &row[i.measure]);
        if floor.is_some_and(|f| !f.is_null() && figure < number(f)) {
            notes.push(format!(
                "{} {}: kept at its floor, above this reading",
                i.name, MEASURES[i.measure]
            ));
        }
    }
    Ok((Some(filled_rows(&judged, &table)), notes))
}

/// `--declared`: the table well formed, its crates the coverage lane's, each with its sources,
/// and each module a file of the tree.
fn declared(corpus: &Corpus, table_text: &str, plan_crates: &[&str]) -> Vec<String> {
    let table = match load_table(table_text) {
        Ok(table) => table,
        Err(error) => return vec![error],
    };
    let rows = &table.crates;
    let mut findings: Vec<String> = plan_crates
        .iter()
        .filter(|krate| !rows.iter().any(|(c, _)| c == *krate))
        .map(|krate| format!("{krate}: the coverage lane tests it and the table has no row for it"))
        .collect();
    findings.extend(
        rows.iter()
            .filter(|(krate, _)| !plan_crates.contains(&krate.as_str()))
            .map(|(krate, _)| {
                format!("{krate}: a row of the table, and the coverage lane tests no such crate")
            }),
    );
    findings.extend(
        rows.iter()
            .filter(|(krate, _)| !corpus.holds_under(&py::normpath(&format!("crates/{krate}/src"))))
            .map(|(krate, _)| {
                format!("{krate}: crates/{krate}/src is not a directory of the tree")
            }),
    );
    findings.extend(
        table
            .modules
            .iter()
            .filter(|(module, _)| corpus.file(&py::normpath(module)).is_none())
            .map(|(module, _)| format!("{module}: no such source file in the tree")),
    );
    findings
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--declared"], "declared").help("check the table and its crates"),
    Arg::value(&["--check"], "check")
        .metavar("EXPORT")
        .help("judge an llvm-cov export"),
    Arg::value(&["--fill"], "fill")
        .metavar("EXPORT")
        .help("print the rows an export writes"),
    Arg::value(&["--table"], "table"),
    Arg::value(&["--summary-out"], "summary_out"),
    Arg::value(&["--uncovered-out"], "uncovered_out"),
])
.description("hold the coverage of each crate to its floor")
.groups(&[Group {
    dests: &["selftest", "declared", "check", "fill"],
    required: true,
}]);

/// A file the script reads with `read_text(encoding="utf-8")`: the text, or the line the
/// script prints (an `OSError`) or dies with (a `UnicodeDecodeError`).
enum Read {
    Text(String),
    OsError(String),
    NotUtf8(String),
}

/// A table `--table` names, read from the disk.
const TABLE_GIVEN: &str = "the table --table names";
/// The coverage export a mode names, read from the disk.
const EXPORT: &str = "the coverage export --check or --fill names";

fn read_disk(given: Outside<'_>, path: &str) -> Read {
    match given.read(path) {
        Err(e) => Read::OsError(os_error(&e, &path_str(path))),
        Ok(bytes) => match std::str::from_utf8(&bytes) {
            Ok(text) => Read::Text(py::universal_newlines(text)),
            Err(e) => Read::NotUtf8(decode_error(&bytes, e)),
        },
    }
}

/// The parent directories of an output path, made as `mkdir(parents=True, exist_ok=True)`.
fn make_parent(path: &str) -> Result<(), String> {
    let parent = py::dirname(path);
    if parent.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(&parent).map_err(|e| os_error(&e, &path_str(&parent)))
}

fn selftest_report(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let mut cases = 0;
    for (_, case) in CASES {
        match case(corpus) {
            Ok(n) => cases += n,
            Err(message) => {
                report.err(format!("AssertionError: {message}"));
                report.code = 1;
                return report;
            }
        }
    }
    report.out(format!("coverage_floor_gate selftest: {cases} cases pass"));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CoverageFloor;

/// The gate.
pub struct CoverageFloor;

impl Gate for CoverageFloor {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify coverage_floor_gate")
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

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let corpus = || {
            cx.corpus()
                .map_err(|e| Report::refused(format!("  coverage-floor FAIL: {e}")))
        };
        if args.flag("selftest") {
            return match corpus() {
                Ok(corpus) => selftest_report(corpus),
                Err(report) => report,
            };
        }
        let table_text = match args.value("table") {
            None => {
                let corpus = match corpus() {
                    Ok(corpus) => corpus,
                    Err(report) => return report,
                };
                let shown = format!("{}/{TABLE}", cx.root().display());
                match corpus.text(TABLE) {
                    Ok(Some(text)) => py::universal_newlines(text),
                    _ => {
                        return Report::refused(format!(
                            "  coverage-floor FAIL: {shown} cannot be read: [Errno 2] No such \
                             file or directory: {}",
                            py::py_repr_str(&shown)
                        ))
                    }
                }
            }
            Some(path) => match read_disk(cx.tracer().outside(TABLE_GIVEN), path) {
                Read::Text(text) => text,
                Read::OsError(e) => {
                    return Report::refused(format!(
                        "  coverage-floor FAIL: {} cannot be read: {e}",
                        path_str(path)
                    ))
                }
                Read::NotUtf8(e) => return Report::refused(format!("UnicodeDecodeError: {e}")),
            },
        };
        if args.flag("declared") {
            let corpus = match corpus() {
                Ok(corpus) => corpus,
                Err(report) => return report,
            };
            let plan = verify_plan::crates_of("coverage", verify_plan::UNITS)
                .expect("the coverage lane is one of the plan's lanes");
            let findings = declared(corpus, &table_text, &plan);
            let mut report = Report::default();
            for finding in &findings {
                report.err(format!("  coverage-floor FAIL: {finding}"));
            }
            if !findings.is_empty() {
                report.code = 1;
                return report;
            }
            let Ok(table) = load_table(&table_text) else {
                return report;
            };
            let rows: Vec<&Row> = KINDS
                .iter()
                .flat_map(|(kind, _)| table.rows(kind).iter().map(|(_, row)| row))
                .collect();
            let measured = rows
                .iter()
                .flat_map(|row| row.iter())
                .filter(|value| !value.is_null())
                .count();
            report.out(format!(
                "  coverage-floor: {} crate(s) and {} module(s) declared, {measured} of {} \
                 floor(s) measured",
                table.crates.len(),
                table.modules.len(),
                rows.len() * MEASURES.len()
            ));
            return report;
        }
        let checking = args.value("check");
        let Some(path) = checking.or_else(|| args.value("fill")) else {
            return Report::refused("  coverage-floor FAIL: no mode was given");
        };
        let unread = |error: String| {
            Report::refused(format!(
                "  coverage-floor FAIL: the export {} cannot be read: {error}",
                path_str(path)
            ))
        };
        let doc = match read_disk(cx.tracer().outside(EXPORT), path) {
            Read::Text(text) => match pyjson::loads(&text, None) {
                Ok(doc) => doc,
                Err(pyjson::Error::Decode(e) | pyjson::Error::Hook(e)) => return unread(e),
            },
            Read::OsError(e) | Read::NotUtf8(e) => return unread(e),
        };
        if checking.is_some() {
            let outs = [args.value("summary_out"), args.value("uncovered_out")];
            for out in outs.iter().flatten() {
                if let Err(e) = make_parent(out) {
                    return Report::refused(e);
                }
            }
            return check(&doc, &table_text, outs[0], outs[1]);
        }
        let (rows, notes) = match fill(&doc, &table_text) {
            Ok(filled) => filled,
            Err(error) => return Report::refused(error),
        };
        let mut report = Report::default();
        let Some(rows) = rows else {
            for note in &notes {
                report.err(format!("  coverage-floor FAIL: {note}"));
            }
            report.code = 1;
            return report;
        };
        for note in &notes {
            report.err(format!("  coverage-floor NOTE: {note}"));
        }
        report.out(format_rows(&rows));
        report
    }

    fn cli(&self) -> Cli {
        CLI
    }

    /// The coverage lane's judgement and fill of the export it wrote: here one in which every
    /// source of every row of the committed table is covered whole, since a row the export does not
    /// reach is a finding.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        let tree = Context::new(crate::gate::this_repository());
        let text = tree.corpus().and_then(|corpus| corpus.text(TABLE));
        let table = load_table(text.ok().flatten().expect("the committed table"))
            .expect("the committed table reads");
        let whole = |path: String| fixture_file(&path, (1, 1), (1, 1), (1, 1));
        let crates = table.crates.iter();
        let files = crates
            .map(|(name, _)| whole(format!("/r/crates/{name}/src/lib.rs")))
            .chain(
                table
                    .modules
                    .iter()
                    .map(|(path, _)| whole(format!("/r/{path}"))),
            )
            .collect();
        let doc = fixture_export(files, Vec::new(), EXPORT_TYPE);
        let export = lane_file(scratch, "export.json", &dumps(&doc));
        let summary = scratch.join("summary.json").display().to_string();
        let uncovered = scratch.join("uncovered.txt").display().to_string();
        vec![
            LaneRun::of(&[
                "--check",
                &export,
                "--summary-out",
                &summary,
                "--uncovered-out",
                &uncovered,
            ])
            .unmeasured_with(UNMEASURED),
            LaneRun::of(&["--fill", &export]),
        ]
    }
}

// ---------------------------------------------------------------------------------------------
// The selftest.

macro_rules! ensure {
    ($cond:expr, $($msg:tt)+) => {
        if !$cond {
            return Err(format!($($msg)+));
        }
    };
}

type Case = fn(&Corpus) -> Result<usize, String>;

/// The selftest's groups of cases, in its order; each returns how many cases it counted.
const CASES: &[(&str, Case)] = &[
    ("reading", case_reading),
    ("uncovered", case_uncovered),
    ("held", case_held),
    ("fall", case_fall),
    ("rise", case_rise),
    ("not_filled", case_not_filled),
    ("no_line_no_branch", case_no_line_no_branch),
    ("bad_exports", case_bad_exports),
    ("malformed_tables", case_malformed_tables),
    ("module_sum", case_module_sum),
    ("module_not_filled", case_module_not_filled),
    ("module_falls", case_module_falls),
    ("module_no_branch", case_module_no_branch),
    ("module_rows", case_module_rows),
    ("declared", case_declared),
];

const A_LIB: &str = "/r/crates/wz-a/src/lib.rs";
const DOOR: &str = "crates/wz-a/src/door.rs";

fn mangle(parts: &[&str]) -> String {
    let body: String = parts
        .iter()
        .map(|part| format!("{}{part}", part.chars().count()))
        .collect();
    format!("_ZN{body}E")
}

fn fixture_file(
    path: &str,
    lines: (i128, i128),
    branches: (i128, i128),
    functions: (i128, i128),
) -> Pj {
    let fig = |(covered, count): (i128, i128)| {
        Pj::dict([("covered", Pj::Int(covered)), ("count", Pj::Int(count))])
    };
    Pj::dict([
        ("filename", Pj::s(path)),
        (
            "summary",
            Pj::dict([
                ("lines", fig(lines)),
                ("branches", fig(branches)),
                ("functions", fig(functions)),
                ("regions", fig((1, 1))),
            ]),
        ),
    ])
}

fn fixture_function(name: &str, path: &str, line: i128, count: i128) -> Pj {
    let region = [line, 1, line + 3, 2, count, 0, 0, 0].map(Pj::Int);
    Pj::dict([
        ("name", Pj::s(name)),
        ("count", Pj::Int(count)),
        ("regions", Pj::List(vec![Pj::List(region.to_vec())])),
        ("filenames", Pj::List(vec![Pj::s(path)])),
    ])
}

fn fixture_export(files: Vec<Pj>, functions: Vec<Pj>, kind: &str) -> Pj {
    Pj::dict([
        ("type", Pj::s(kind)),
        ("version", Pj::s("2.0.1")),
        (
            "data",
            Pj::List(vec![Pj::dict([
                ("files", Pj::List(files)),
                ("functions", Pj::List(functions)),
            ])]),
        ),
    ])
}

fn fixture_table(rows: Pj, tolerance: Pj, schema: &str, modules: Option<Pj>) -> String {
    dumps(&Pj::dict([
        ("about", Pj::s("fixture")),
        ("schema", Pj::s(schema)),
        ("tolerance", tolerance),
        ("crates", rows),
        ("modules", modules.unwrap_or(Pj::Dict(Vec::new()))),
    ]))
}

/// `_table(rows)` with the default tolerance and schema.
fn table_of(rows: Pj, modules: Option<Pj>) -> String {
    fixture_table(rows, Pj::Float(0.1), SCHEMA, modules)
}

fn row(lines: Pj, branches: Pj, functions: Pj) -> Pj {
    Pj::dict([
        ("lines", lines),
        ("branches", branches),
        ("functions", functions),
    ])
}

fn floats(lines: f64, branches: f64, functions: f64) -> Pj {
    row(Pj::Float(lines), Pj::Float(branches), Pj::Float(functions))
}

fn empty_row() -> Pj {
    row(Pj::Null, Pj::Null, Pj::Null)
}

fn rows(items: &[(&str, Pj)]) -> Pj {
    Pj::dict(items.iter().map(|(name, row)| (*name, row.clone())))
}

fn held() -> Pj {
    floats(80.0, 50.0, 80.0)
}

fn b_held() -> Pj {
    floats(100.0, 50.0, 100.0)
}

fn fixture_doc() -> Pj {
    let files = vec![
        fixture_file(A_LIB, (80, 100), (5, 10), (8, 10)),
        fixture_file("/r/crates/wz-a/src/tests/x.rs", (50, 50), (2, 2), (5, 5)),
        fixture_file(
            "/r/crates/wz-a/src/declare/lent_tests.rs",
            (9, 9),
            (1, 1),
            (1, 1),
        ),
        fixture_file("/r/crates/wz-b/src/lib.rs", (10, 10), (2, 4), (2, 2)),
        fixture_file("/r/crates/wz-ab/src/lib.rs", (0, 999), (0, 99), (0, 9)),
        fixture_file(
            "/home/u/.cargo/registry/src/x/lib.rs",
            (0, 999),
            (0, 99),
            (0, 9),
        ),
    ];
    let drop = mangle(&[
        "_$LT$wz_a..bounded..BoundedVec$LT$T$GT$$u20$as$u20$core..ops..Drop$GT$",
        "drop",
        "h0123456789abcdef",
    ]);
    let functions = vec![
        fixture_function(
            &mangle(&["wz_a", "reached_by_one", "h1111111111111111"]),
            A_LIB,
            10,
            0,
        ),
        fixture_function(
            &mangle(&["wz_a", "reached_by_one", "h2222222222222222"]),
            A_LIB,
            10,
            3,
        ),
        fixture_function(
            &mangle(&["wz_a", "never", "h3333333333333333"]),
            A_LIB,
            20,
            0,
        ),
        fixture_function(&format!("crates/wz-a/src/lib.rs;{drop}"), A_LIB, 30, 0),
        fixture_function(
            &mangle(&["wz_a", "tests", "a_test", "h4444444444444444"]),
            "/r/crates/wz-a/src/tests/x.rs",
            5,
            0,
        ),
    ];
    fixture_export(files, functions, EXPORT_TYPE)
}

fn mod_doc() -> Pj {
    fixture_export(
        vec![
            fixture_file(A_LIB, (80, 100), (5, 10), (8, 10)),
            fixture_file("/r/crates/wz-a/src/door.rs", (6, 10), (1, 2), (2, 2)),
            fixture_file("/r/crates/wz-a/src/door/inner.rs", (4, 10), (1, 2), (1, 2)),
            fixture_file("/r/crates/wz-a/src/door/tests.rs", (10, 10), (1, 1), (1, 1)),
            fixture_file("/r/crates/wz-a/src/doorway.rs", (0, 10), (0, 2), (0, 1)),
            fixture_file("/r/crates/wz-a/src/flat.rs", (5, 5), (0, 0), (1, 1)),
        ],
        Vec::new(),
        EXPORT_TYPE,
    )
}

fn a_all() -> Pj {
    floats(70.37, 43.75, 75.0)
}

fn door_held() -> Pj {
    floats(50.0, 50.0, 75.0)
}

/// `check` of a document against a table: its status and what it printed, out then err.
fn run(doc: &Pj, table_text: &str) -> (u8, String) {
    let report = check(doc, table_text, None, None);
    (report.code, format!("{}{}", report.stdout, report.stderr))
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn filled_row<'r>(rows: &'r RowsByKind, kind: &str, name: &str) -> Option<&'r Row> {
    rows.iter()
        .find(|(k, _)| *k == kind)
        .and_then(|(_, rows)| rows.iter().find(|(n, _)| n == name))
        .map(|(_, row)| row)
}

fn row_values(row: &Pj) -> Row {
    MEASURES.map(|m| row.get(m).cloned().unwrap_or(Pj::Null))
}

/// The reading: only each crate's sources, its test files left out, a neighbour's name not taken.
fn case_reading(_: &Corpus) -> Result<usize, String> {
    let reading =
        read_export(&fixture_doc(), &strings(&["wz-a", "wz-b"])).map_err(|e| format!("{e:?}"))?;
    let want = vec![
        ("wz-a".to_string(), [(80, 100), (5, 10), (8, 10)]),
        ("wz-b".to_string(), [(10, 10), (2, 4), (2, 2)]),
    ];
    ensure!(reading.tallies == want, "{:?}", reading.tallies);
    Ok(1)
}

/// A function is uncovered when no instantiation of it ran; a test file's is not listed; a local
/// function's file prefix and the symbol's hash are dropped.
fn case_uncovered(_: &Corpus) -> Result<usize, String> {
    let reading =
        read_export(&fixture_doc(), &strings(&["wz-a", "wz-b"])).map_err(|e| format!("{e:?}"))?;
    let want = vec![
        (
            "wz-a".to_string(),
            strings(&[
                "crates/wz-a/src/lib.rs:20\twz_a::never",
                "crates/wz-a/src/lib.rs:30\t<wz_a::bounded::BoundedVec<T> as core::ops::Drop>::drop",
            ]),
        ),
        ("wz-b".to_string(), Vec::new()),
    ];
    ensure!(reading.uncovered == want, "{:?}", reading.uncovered);
    ensure!(
        demangle("_RNvCs1234_4wz_a5never") == "_RNvCs1234_4wz_a5never",
        "a v0 name is kept as it is"
    );
    ensure!(
        demangle("_ZN4wz_a3fooE") == "wz_a::foo"
            && demangle("_ZN4wz_a9truncated") == "_ZN4wz_a9truncated",
        "a legacy name demangles, a truncated one is kept"
    );
    ensure!(
        floor_percent(2, 3) == 66.66 && floor_percent(1, 1) == 100.0,
        "floor_percent rounds down to two places"
    );
    Ok(1)
}

/// A clean reading at its floors passes; a reading within the tolerance below them passes.
fn case_held(_: &Corpus) -> Result<usize, String> {
    let doc = fixture_doc();
    let (status, shown) = run(
        &doc,
        &table_of(rows(&[("wz-a", held()), ("wz-b", b_held())]), None),
    );
    ensure!(
        status == 0 && !shown.contains("FAIL") && !shown.contains("tighter"),
        "{shown}"
    );
    let near = floats(80.05, 50.0, 80.0);
    let (status, shown) = run(
        &doc,
        &table_of(rows(&[("wz-a", near), ("wz-b", b_held())]), None),
    );
    ensure!(status == 0, "{shown}");
    Ok(1)
}

/// A fall past the tolerance fails, naming the crate and the measure.
fn case_fall(_: &Corpus) -> Result<usize, String> {
    let fallen = floats(81.0, 50.0, 80.0);
    let table = table_of(rows(&[("wz-a", fallen), ("wz-b", b_held())]), None);
    let (status, shown) = run(&fixture_doc(), &table);
    ensure!(status == 1 && shown.contains("FAIL wz-a lines"), "{shown}");
    Ok(1)
}

/// A rise passes and prints the tighter row, never a looser one.
fn case_rise(_: &Corpus) -> Result<usize, String> {
    let doc = fixture_doc();
    let risen = floats(70.0, 50.0, 80.0);
    let table = table_of(rows(&[("wz-a", risen), ("wz-b", b_held())]), None);
    let (status, shown) = run(&doc, &table);
    ensure!(
        status == 0 && shown.contains("tighter") && shown.contains("\"lines\": 80.0"),
        "{shown}"
    );
    let mixed = row(Pj::Float(90.0), Pj::Float(40.0), Pj::Null);
    let table = table_of(rows(&[("wz-a", mixed), ("wz-b", b_held())]), None);
    let (filled, notes) = fill(&doc, &table)?;
    let want = row_values(&floats(90.0, 50.0, 80.0));
    let got = filled
        .as_ref()
        .and_then(|r| filled_row(r, "crates", "wz-a"));
    ensure!(got == Some(&want), "{filled:?}");
    ensure!(
        notes.iter().any(|note| note.contains("kept at its floor")),
        "{notes:?}"
    );
    Ok(1)
}

/// A row not filled yet is NOT-MEASURED, never a pass, and the rows to commit are printed.
fn case_not_filled(_: &Corpus) -> Result<usize, String> {
    let table = table_of(rows(&[("wz-a", empty_row()), ("wz-b", b_held())]), None);
    let (status, shown) = run(&fixture_doc(), &table);
    ensure!(
        status == 3
            && shown.contains("NOT-MEASURED")
            && shown.contains("\"wz-a\": {\"lines\": 80.0"),
        "{shown}"
    );
    Ok(1)
}

/// A crate the export holds no line of fails; so does a crate with no branch counted.
fn case_no_line_no_branch(_: &Corpus) -> Result<usize, String> {
    let table = table_of(
        rows(&[("wz-a", held()), ("wz-b", b_held()), ("wz-c", empty_row())]),
        None,
    );
    let (status, shown) = run(&fixture_doc(), &table);
    ensure!(
        status == 1 && shown.contains("FAIL wz-c lines") && shown.contains("no line"),
        "{shown}"
    );
    let no_branch = fixture_export(
        vec![fixture_file(A_LIB, (80, 100), (0, 0), (8, 10))],
        Vec::new(),
        EXPORT_TYPE,
    );
    let (status, shown) = run(&no_branch, &table_of(rows(&[("wz-a", held())]), None));
    ensure!(status == 1 && shown.contains("branch coverage"), "{shown}");
    Ok(1)
}

/// An export that is none is refused.
fn case_bad_exports(_: &Corpus) -> Result<usize, String> {
    let doc = fixture_doc();
    let other = match &doc {
        Pj::Dict(items) => Pj::Dict(
            items
                .iter()
                .map(|(k, v)| {
                    let v = if k == "type" {
                        Pj::s("llvm.other")
                    } else {
                        v.clone()
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        _ => return Err("the fixture export is an object".to_string()),
    };
    let no_data = Pj::dict([("type", Pj::s(EXPORT_TYPE)), ("data", Pj::List(Vec::new()))]);
    let mut cases = 0;
    for bad in [other, no_data, Pj::List(Vec::new())] {
        let (status, shown) = run(&bad, &table_of(rows(&[("wz-a", held())]), None));
        ensure!(status == 1 && shown.contains("FAIL"), "{shown}");
        cases += 1;
    }
    Ok(cases)
}

/// A malformed table is refused, each shape by name.
fn case_malformed_tables(_: &Corpus) -> Result<usize, String> {
    let a = || rows(&[("wz-a", held())]);
    let one = |lines: Pj| row(lines, Pj::Float(1.0), Pj::Float(1.0));
    let tables: [(String, &str); 10] = [
        (
            fixture_table(a(), Pj::Float(0.1), "other/1", None),
            "schema",
        ),
        (fixture_table(a(), Pj::Int(7), SCHEMA, None), "tolerance"),
        (
            fixture_table(a(), Pj::Bool(true), SCHEMA, None),
            "tolerance",
        ),
        (table_of(Pj::Dict(Vec::new()), None), "holds no crate"),
        (
            table_of(
                rows(&[("wz-a", Pj::dict([("lines", Pj::Float(1.0))]))]),
                None,
            ),
            "exactly the keys",
        ),
        (
            table_of(rows(&[("wz-a", one(Pj::Float(101.0)))]), None),
            "percent from 0 to 100",
        ),
        (
            table_of(rows(&[("wz-a", one(Pj::Float(80.123)))]), None),
            "two decimal",
        ),
        (
            table_of(rows(&[("wz-a", one(Pj::s("80")))]), None),
            "percent from 0 to 100",
        ),
        (r#"{"about": 1, "about": 2}"#.to_string(), "written twice"),
        ("not json".to_string(), "not JSON"),
    ];
    let doc = fixture_doc();
    let mut cases = 0;
    for (text, needle) in &tables {
        let (status, shown) = run(&doc, text);
        ensure!(
            status == 1 && shown.contains(needle),
            "a table with {} was used: {shown}",
            py::py_repr_str(needle)
        );
        cases += 1;
    }
    Ok(cases)
}

/// A module is its file and its directory's files, without the files that hold only tests and
/// without a file whose name only begins like it.
fn case_module_sum(_: &Corpus) -> Result<usize, String> {
    let doc = mod_doc();
    let reading = read_export(&doc, &strings(&["wz-a"])).map_err(|e| format!("{e:?}"))?;
    let door = DOOR.to_string();
    let got = module_tallies(&reading, &[&door]);
    let want = vec![(door.clone(), [(10, 20), (2, 4), (3, 4)])];
    ensure!(got == want, "{got:?}");
    let table = table_of(
        rows(&[("wz-a", a_all())]),
        Some(rows(&[(DOOR, door_held())])),
    );
    let (status, shown) = run(&doc, &table);
    ensure!(status == 0 && !shown.contains("FAIL"), "{shown}");
    Ok(1)
}

/// A module's row not filled is NOT-MEASURED and its row is printed; --fill writes it.
fn case_module_not_filled(_: &Corpus) -> Result<usize, String> {
    let doc = mod_doc();
    let table = table_of(
        rows(&[("wz-a", a_all())]),
        Some(rows(&[(DOOR, empty_row())])),
    );
    let (status, shown) = run(&doc, &table);
    let line = format!("\"{DOOR}\": {{\"lines\": 50.0, \"branches\": 50.0, \"functions\": 75.0}}");
    ensure!(status == 3 && shown.contains(&line), "{shown}");
    let (filled, _notes) = fill(&doc, &table)?;
    let want = row_values(&door_held());
    let got = filled.as_ref().and_then(|r| filled_row(r, "modules", DOOR));
    ensure!(got == Some(&want), "{filled:?}");
    Ok(1)
}

/// A module that falls past the tolerance fails though its crate holds.
fn case_module_falls(_: &Corpus) -> Result<usize, String> {
    let table = table_of(
        rows(&[("wz-a", a_all())]),
        Some(rows(&[(DOOR, floats(60.0, 50.0, 75.0))])),
    );
    let (status, shown) = run(&mod_doc(), &table);
    ensure!(
        status == 1 && shown.contains(&format!("FAIL {DOOR} lines")),
        "{shown}"
    );
    Ok(1)
}

/// A module with no branch has none to cover; a module the export holds no line of fails.
fn case_module_no_branch(_: &Corpus) -> Result<usize, String> {
    let doc = mod_doc();
    let flat = "crates/wz-a/src/flat.rs";
    let table = table_of(
        rows(&[("wz-a", a_all())]),
        Some(rows(&[(flat, floats(100.0, 0.0, 100.0))])),
    );
    let (status, shown) = run(&doc, &table);
    ensure!(status == 0 && shown.contains("has no branch"), "{shown}");
    let table = table_of(
        rows(&[("wz-a", a_all())]),
        Some(rows(&[("crates/wz-a/src/gone.rs", empty_row())])),
    );
    let (status, shown) = run(&doc, &table);
    ensure!(
        status == 1 && shown.contains("no line of the module"),
        "{shown}"
    );
    Ok(1)
}

/// A module is a source file of a crate of the table, and not a file of tests.
fn case_module_rows(_: &Corpus) -> Result<usize, String> {
    let doc = mod_doc();
    let modules: [(Pj, &str); 5] = [
        (
            rows(&[("crates/wz-z/src/a.rs", empty_row())]),
            "has no row for",
        ),
        (
            rows(&[("crates/wz-a/a.rs", empty_row())]),
            "path of a source file",
        ),
        (
            rows(&[("crates/wz-a/src/door_tests.rs", empty_row())]),
            "path of a source file",
        ),
        (
            rows(&[("crates/wz-a/src/door", empty_row())]),
            "path of a source file",
        ),
        (
            rows(&[(DOOR, Pj::dict([("lines", Pj::Float(1.0))]))]),
            "exactly the keys",
        ),
    ];
    let mut cases = 0;
    for (modules, needle) in modules {
        let (status, shown) = run(&doc, &table_of(rows(&[("wz-a", a_all())]), Some(modules)));
        ensure!(
            status == 1 && shown.contains(needle),
            "a module row with {} was used: {shown}",
            py::py_repr_str(needle)
        );
        cases += 1;
    }
    Ok(cases)
}

/// --declared ties the table to the lane's crates and to the tree.
fn case_declared(corpus: &Corpus) -> Result<usize, String> {
    let clean = table_of(
        rows(&[
            ("wz-session-core", empty_row()),
            ("wz-capi-coop", empty_row()),
        ]),
        None,
    );
    let found = declared(corpus, &clean, &["wz-session-core", "wz-capi-coop"]);
    ensure!(found.is_empty(), "{found:?}");
    let found = declared(corpus, &clean, &["wz-session-core"]);
    ensure!(
        found.iter().any(|f| f.contains("tests no such crate")),
        "{found:?}"
    );
    let found = declared(
        corpus,
        &clean,
        &["wz-session-core", "wz-capi-coop", "wz-session-mcu"],
    );
    ensure!(found.iter().any(|f| f.contains("has no row")), "{found:?}");
    let gone = table_of(rows(&[("wz-no-such-crate", empty_row())]), None);
    let found = declared(corpus, &gone, &["wz-no-such-crate"]);
    ensure!(
        found.iter().any(|f| f.contains("not a directory")),
        "{found:?}"
    );
    let with_modules = table_of(
        rows(&[
            ("wz-session-core", empty_row()),
            ("wz-capi-coop", empty_row()),
        ]),
        Some(rows(&[
            ("crates/wz-capi-coop/src/lib.rs", empty_row()),
            ("crates/wz-capi-coop/src/no_such_module.rs", empty_row()),
        ])),
    );
    let found = declared(corpus, &with_modules, &["wz-session-core", "wz-capi-coop"]);
    ensure!(
        found == ["crates/wz-capi-coop/src/no_such_module.rs: no such source file in the tree"],
        "{found:?}"
    );
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "coverage_floor_gate");
    }

    /// The tree the selftest's --declared case looks at: the two crates it names, one with the
    /// module it names.
    fn tree() -> Corpus {
        Corpus::in_memory([
            ("crates/wz-session-core/src/lib.rs", ""),
            ("crates/wz-capi-coop/src/lib.rs", ""),
        ])
    }

    fn case(name: &str) -> Result<usize, String> {
        let (_, case) = CASES
            .iter()
            .find(|(n, _)| *n == name)
            .expect("a case of that name");
        case(&tree())
    }

    #[test]
    fn coverage_floor_gate_reads_each_crates_sources_and_lists_what_no_test_ran() {
        assert_eq!(case("reading"), Ok(1));
        assert_eq!(case("uncovered"), Ok(1));
    }

    #[test]
    fn coverage_floor_gate_holds_a_floor_within_its_tolerance_and_prints_a_rise() {
        assert_eq!(case("held"), Ok(1));
        assert_eq!(case("fall"), Ok(1));
        assert_eq!(case("rise"), Ok(1));
        assert_eq!(case("not_filled"), Ok(1));
        assert_eq!(case("no_line_no_branch"), Ok(1));
    }

    #[test]
    fn coverage_floor_gate_refuses_a_malformed_export_or_table() {
        assert_eq!(case("bad_exports"), Ok(3));
        assert_eq!(case("malformed_tables"), Ok(10));
    }

    #[test]
    fn coverage_floor_gate_holds_a_module_to_its_own_row() {
        assert_eq!(case("module_sum"), Ok(1));
        assert_eq!(case("module_not_filled"), Ok(1));
        assert_eq!(case("module_falls"), Ok(1));
        assert_eq!(case("module_no_branch"), Ok(1));
        assert_eq!(case("module_rows"), Ok(5));
    }

    #[test]
    fn coverage_floor_gate_ties_the_table_to_the_lane_and_the_tree() {
        assert_eq!(case("declared"), Ok(1));
    }

    #[test]
    fn coverage_floor_gate_selftest_counts_every_case() {
        let report = selftest_report(&tree());
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "coverage_floor_gate selftest: 30 cases pass\n"
        );
    }

    #[test]
    fn coverage_floor_gate_writes_the_summary_as_json_with_two_spaces() {
        let doc = fixture_export(
            vec![fixture_file(A_LIB, (1, 2), (0, 0), (1, 1))],
            Vec::new(),
            EXPORT_TYPE,
        );
        let table = load_table(&table_of(rows(&[("wz-a", empty_row())]), None)).expect("a table");
        let reading = read_export(&doc, &crate_names(&table)).expect("a reading");
        let text = dumps_indented(&summary_of(&reading, &table), 0);
        assert!(
            text.starts_with(concat!(
                "{\n  \"schema\": \"wz-coverage-summary/1\",\n  \"crates\": {\n",
                "    \"wz-a\": {\n      \"lines\": {\n        \"covered\": 1,\n",
                "        \"count\": 2,\n        \"percent\": 50.0\n      },\n"
            )),
            "{text}"
        );
        assert!(text.contains("\"percent\": null"), "{text}");
        assert!(text.ends_with("\n  },\n  \"modules\": {}\n}"), "{text}");
    }

    #[test]
    fn coverage_floor_gate_refuses_an_export_entry_the_script_dies_on() {
        let doc = fixture_export(vec![Pj::s("not an object")], Vec::new(), EXPORT_TYPE);
        let report = check(&doc, &table_of(rows(&[("wz-a", held())]), None), None, None);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "AttributeError: 'str' object has no attribute 'get'\n"
        );
        let count = Pj::dict([("covered", Pj::Null), ("count", Pj::Int(1))]);
        let entry = Pj::dict([
            ("filename", Pj::s(A_LIB)),
            ("summary", Pj::dict([("lines", count)])),
        ]);
        let doc = fixture_export(vec![entry], Vec::new(), EXPORT_TYPE);
        let report = check(&doc, &table_of(rows(&[("wz-a", held())]), None), None, None);
        assert_eq!(report.code, 1);
        assert!(
            report.stderr.starts_with("TypeError: int() argument"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn coverage_floor_gate_reads_its_modes_as_the_script_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let gate = CoverageFloor;
        let none = gate.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert!(
            none.stderr.contains("one of the arguments"),
            "{}",
            none.stderr
        );
        let table = gate.main(
            &cx,
            &strings(&[
                "--fill",
                "/nonexistent/x.json",
                "--table",
                "/nonexistent/t.json",
            ]),
        );
        assert_eq!(table.code, 1);
        assert_eq!(
            table.stderr,
            "  coverage-floor FAIL: /nonexistent/t.json cannot be read: [Errno 2] No such file \
             or directory: '/nonexistent/t.json'\n"
        );
        let both = gate.main(&cx, &strings(&["--check", "a", "--fill", "b"]));
        assert_eq!(both.code, 2);
        assert!(
            both.stderr.contains("not allowed with argument"),
            "{}",
            both.stderr
        );
    }
}
