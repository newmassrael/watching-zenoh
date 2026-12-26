// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `z8-expectation`: the tables of what upstream's tests and example programs must still do
//! against the patched graph, and the verdicts that hold a measurement to them.
//!
//! `scripts/run-ci.sh` runs this gate as `scripts/wz-verify.sh z8_expectation_gate`, in place of
//! its script. The script stays for `--check` and `--check-examples`, which grade a report a lane
//! wrote, and for the modules that import it (`scripts/host-bench/ap_matrix`, `z8_upstream_suite`),
//! until they are ported.
//!
//! The port of `scripts/lib/z8_expectation_gate.py`, whose docstring states both tables and every
//! verdict. `--selftest` (the parsers and the verdicts on text, and the committed tables) and
//! `--names` print what the script prints.
//!
//! Deliberate differences:
//!
//! 1. `--check REPORT` and `--check-examples REPORT` grade a report a measurement lane writes
//!    under its artifact directory, outside the tree; the corpus has no view of such a file. The
//!    port reads the committed table as the script does (and reports its errors the same way),
//!    then refuses with exit 1, naming the script the lane keeps running. The grading itself
//!    ([`judge`], [`grade_examples`]) is ported whole and held by the tests.
//! 2. An uncaught exception of the script (a selftest assertion, a committed table the selftest
//!    cannot parse) prints a Python traceback; the port prints its last line, the exception's
//!    class and message, on stderr, with the same exit code 1.
//! 3. A count is read as ASCII decimal digits; `str.isdigit` also takes the other Unicode digits,
//!    which `int` then refuses or reads, and which no table writes.
//! 4. A table missing from the tree is reported with the text of the `OSError` Python raises for
//!    a file that is not there, whatever the reason the corpus could not read it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Docstring, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "docs/z8-examples-expected.tsv",
        "docs/z8-expected-coop.tsv",
        "docs/z8-expected.tsv",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

/// The table of the test bridge on the tokio engine, from the root.
pub const EXPECTED: &str = "docs/z8-expected.tsv";
/// The table of the test bridge on the cooperative engine, from the root.
pub const COOP_EXPECTED: &str = "docs/z8-expected-coop.tsv";
/// The table of each engine the test bridge measures the family on.
pub const TABLES: [(&str, &str); 2] = [("tokio", EXPECTED), ("coop", COOP_EXPECTED)];
/// What the line of a report that names its engine begins with.
pub const ENGINE_LINE: &str = "# engine: ";
/// The table of the examples bridge, from the root.
pub const EXAMPLES_EXPECTED: &str = "docs/z8-examples-expected.tsv";

pub const STATUSES: [&str; 5] = ["pass", "fail", "empty", "no-compile", "unmeasured"];
pub const EXAMPLE_STATUSES: [&str; 4] = ["same", "differs", "no-compile", "unmeasured"];
/// The words of a role or a text that the harness replaces.
pub const PLACEHOLDERS: [&str; 2] = ["{ep}", "{port}"];
/// The separator of the roles and of the observations of a row.
pub const SEPARATOR: &str = " ; ";

/// The order of the measured verdicts of a scenario, worst first.
fn example_rank(status: &str) -> Option<u8> {
    match status {
        "no-compile" => Some(0),
        "differs" => Some(1),
        "same" => Some(2),
        _ => None,
    }
}

/// Python's `repr` of a tuple of `str`s with more than one item.
fn tuple_repr(items: &[&str]) -> String {
    let inner: Vec<String> = items.iter().map(|s| py_str(s)).collect();
    format!("({})", inner.join(", "))
}

/// `str.isdigit` of a count (difference 3).
fn is_count(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

/// One row of the test table: `(status, min_passed, lane, reason)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub status: String,
    pub minimum: u64,
    pub lane: bool,
    pub reason: String,
}

/// `name -> row` of the test table, in the table's order; a malformed row is an error.
pub fn parse_table(text: &str) -> Result<Vec<(String, Row)>, String> {
    let mut rows: Vec<(String, Row)> = Vec::new();
    for (index, line) in py::splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(py::strip).collect();
        if cells.len() != 5 {
            return Err(format!(
                "line {number}: {} cells, 5 expected (name, status, min_passed, lane, reason)",
                cells.len()
            ));
        }
        let (name, status, minimum, lane, reason) =
            (cells[0], cells[1], cells[2], cells[3], cells[4]);
        if !STATUSES.contains(&status) {
            return Err(format!(
                "line {number}: status {} is not one of {}",
                py_str(status),
                tuple_repr(&STATUSES)
            ));
        }
        if !is_count(minimum) {
            return Err(format!(
                "line {number}: min_passed {} is not a count",
                py_str(minimum)
            ));
        }
        if lane != "yes" && lane != "no" {
            return Err(format!(
                "line {number}: lane {} is not yes or no",
                py_str(lane)
            ));
        }
        if rows.iter().any(|(n, _)| n == name) {
            return Err(format!("line {number}: {name} is graded twice"));
        }
        rows.push((
            name.to_string(),
            Row {
                status: status.to_string(),
                minimum: minimum.parse().unwrap_or(0),
                lane: lane == "yes",
                reason: reason.to_string(),
            },
        ));
    }
    Ok(rows)
}

/// `name -> (status, min_passed)` of the test table.
pub fn parse_expected(text: &str) -> Result<BTreeMap<String, (String, u64)>, String> {
    Ok(parse_table(text)?
        .into_iter()
        .map(|(name, row)| (name, (row.status, row.minimum)))
        .collect())
}

/// The files the hosted lane runs (every file with `all_rows`), in the order of the table.
pub fn lane_names(text: &str, all_rows: bool) -> Result<Vec<String>, String> {
    Ok(parse_table(text)?
        .into_iter()
        .filter(|(_, row)| row.lane || all_rows)
        .map(|(name, _)| name)
        .collect())
}

static PASSED: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bpassed=(\d+)", pyre::NONE));

/// `name -> (status, passed)` of a measurement report.
pub fn parse_report(text: &str) -> BTreeMap<String, (String, u64)> {
    let mut rows = BTreeMap::new();
    for line in py::splitlines(text) {
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() < 2 {
            continue;
        }
        let passed = cells
            .get(2)
            .and_then(|cell| PASSED.search(cell))
            .map_or(0, |m| m.g(1).parse().unwrap_or(0));
        rows.insert(cells[0].to_string(), (cells[1].to_string(), passed));
    }
    rows
}

static FAILED: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bignored=\d+ \[([^\]]+)\]", pyre::NONE));

/// `name -> the tests a report says failed` of each row that names them (`[a, b]` after its counts).
pub fn failed_tests(text: &str) -> BTreeMap<String, String> {
    let mut rows = BTreeMap::new();
    for line in py::splitlines(text) {
        if line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if let Some(found) = cells.get(2).and_then(|cell| FAILED.search(cell)) {
            rows.insert(cells[0].to_string(), found.g(1).to_string());
        }
    }
    rows
}

/// The engines a report says it measured: one, in a report a measurement wrote whole.
pub fn report_engines(text: &str) -> Vec<&str> {
    py::splitlines(text)
        .into_iter()
        .filter_map(|line| line.strip_prefix(ENGINE_LINE))
        .map(py::strip)
        .collect()
}

/// Why a report is not graded against the table of `engine`: it measured another, or it does not
/// say which.
pub fn engine_findings(text: &str, engine: &str) -> Vec<String> {
    let named = report_engines(text);
    if named == [engine] {
        return Vec::new();
    }
    let said = if named.is_empty() {
        "the report names no engine".to_string()
    } else {
        format!("the report measured the engine {}", named.join(" and "))
    };
    vec![format!(
        "{said}, and this is the table of the engine {engine}: nothing of it is graded"
    )]
}

/// Where the two engines' tables name other files or put them in another lane.
pub fn pair_findings(tokio: &str, coop: &str) -> Result<Vec<String>, String> {
    let lanes = |text: &str| -> Result<BTreeMap<String, bool>, String> {
        Ok(parse_table(text)?
            .into_iter()
            .map(|(name, row)| (name, row.lane))
            .collect())
    };
    let (tokio, coop) = (lanes(tokio)?, lanes(coop)?);
    let mut found = Vec::new();
    for (engine, held, other) in [("tokio", &tokio, &coop), ("coop", &coop, &tokio)] {
        for name in held.keys().filter(|n| !other.contains_key(*n)) {
            found.push(format!("{name}: in the table of the engine {engine} alone"));
        }
    }
    for (name, lane) in &tokio {
        if coop.get(name).is_some_and(|other| other != lane) {
            found.push(format!(
                "{name}: the two engines' tables give it another lane"
            ));
        }
    }
    found.sort();
    Ok(found)
}

/// `(failures, notes, files graded)` of a report of the test bridge against the table of
/// `engine`: a report of another engine fails whole, and none of its rows is read.
pub fn judge(
    text: &str,
    engine: &str,
    expected: &BTreeMap<String, (String, u64)>,
) -> (Vec<String>, Vec<String>, usize) {
    let refused = engine_findings(text, engine);
    if !refused.is_empty() {
        return (refused, Vec::new(), 0);
    }
    let measured = parse_report(text);
    if measured.is_empty() {
        return (vec!["the report grades no file".to_string()], Vec::new(), 0);
    }
    let scope: BTreeMap<String, (String, u64)> = expected
        .iter()
        .filter(|(name, _)| measured.contains_key(*name))
        .map(|(name, row)| (name.clone(), row.clone()))
        .collect();
    let (failures, notes) = grade(&scope, &measured);
    // A count below its row does not say which test went, and the run's log stays on its machine.
    let failed = failed_tests(text);
    let failures = failures
        .into_iter()
        .map(|failure| {
            let name = failure.split(':').next().unwrap_or_default();
            match failed.get(name) {
                Some(tests) => format!("{failure}; failed: {tests}"),
                None => failure,
            }
        })
        .collect();
    (failures, notes, scope.len())
}

/// `(failures, notes)`: a file below its row, and a file above it.
pub fn grade(
    expected: &BTreeMap<String, (String, u64)>,
    measured: &BTreeMap<String, (String, u64)>,
) -> (Vec<String>, Vec<String>) {
    let mut failures = Vec::new();
    let mut notes = Vec::new();
    for (name, (status, minimum)) in expected {
        let Some((got_status, passed)) = measured.get(name) else {
            failures.push(format!("{name}: not measured, and the table grades it"));
            continue;
        };
        if status == "unmeasured" {
            // A row holds only what a reading that ended can say: a file cut at its bound judged no
            // more than the tests it reached, and the table has no status for it.
            let setting = if STATUSES.contains(&got_status.as_str()) {
                format!("set its row to `{got_status} {passed}`")
            } else {
                "no reading to set its row from".to_string()
            };
            notes.push(format!(
                "{name}: measured {got_status} ({passed} tests pass); {setting}"
            ));
            continue;
        }
        if got_status != status {
            if (status == "fail" || status == "empty") && got_status == "pass" {
                notes.push(format!(
                    "{name}: now passes ({passed} tests); set its row to `pass {passed}`"
                ));
                continue;
            }
            if status == "no-compile" {
                notes.push(format!(
                    "{name}: compiles now and is {got_status} ({passed} tests pass); set its row"
                ));
                continue;
            }
            failures.push(format!(
                "{name}: expected {status}, measured {got_status} ({passed} passed)"
            ));
            continue;
        }
        if passed < minimum {
            failures.push(format!(
                "{name}: {passed} tests pass, the row holds {minimum}"
            ));
        } else if passed > minimum {
            notes.push(format!(
                "{name}: {passed} tests pass, the row holds {minimum}; raise it"
            ));
        }
    }
    for name in measured.keys().filter(|n| !expected.contains_key(*n)) {
        notes.push(format!("{name}: measured, and the table does not grade it"));
    }
    (failures, notes)
}

/// One program of a scenario: `stand` stays up to the end, `run` is waited for `seconds`.
#[derive(Clone, Debug, PartialEq)]
pub struct Role {
    pub name: String,
    pub mode: String,
    pub seconds: f64,
    pub program: String,
    pub args: Vec<String>,
}

/// What a role must show: `=` or `>=` a count of lines that contain `text`, or `exit` a status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observation {
    pub role: String,
    pub op: String,
    pub count: i64,
    pub text: String,
}

/// One row of the examples table.
#[derive(Clone, Debug, PartialEq)]
pub struct Scenario {
    pub roles: Vec<Role>,
    pub observations: Vec<Observation>,
    pub status: String,
    pub lane: bool,
    pub reason: String,
}

static ROLE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^([a-z][a-z0-9_]*):(stand|run)(?::(\d+(?:\.\d+)?))?=(z_[a-z0-9_]+)(?:\s+(.*))?$",
        pyre::NONE,
    )
});
static OBSERVATION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^([a-z][a-z0-9_]*)\s+(?:(>=|=)(\d+)\s+(\S.*)|exit\s+(-?\d+))$",
        pyre::NONE,
    )
});
static BRACED: LazyLock<Re> = LazyLock::new(|| Re::new(r"\{[a-z_]+\}", pyre::NONE));
static NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"[a-z][a-z0-9_]*", pyre::NONE));

/// Python's `shlex.split`: POSIX words, quotes and backslashes as a POSIX shell reads them, no
/// comments.
pub fn shlex_split(text: &str) -> Result<Vec<String>, String> {
    const QUOTES: [char; 2] = ['\'', '"'];
    let is_space = |c: char| matches!(c, ' ' | '\t' | '\r' | '\n');
    let mut words = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    // ' ' between words, 'a' in a word, a quote inside it, '\\' after a backslash.
    let mut state = ' ';
    let mut escaped_state = 'a';
    for c in text.chars() {
        match state {
            ' ' | 'a' => {
                if is_space(c) {
                    if !token.is_empty() || quoted {
                        words.push(std::mem::take(&mut token));
                        quoted = false;
                    }
                    state = ' ';
                } else if c == '\\' {
                    escaped_state = 'a';
                    state = '\\';
                } else if QUOTES.contains(&c) {
                    quoted = true;
                    state = c;
                } else {
                    token.push(c);
                    state = 'a';
                }
            }
            '\\' => {
                if QUOTES.contains(&escaped_state) && c != '\\' && c != escaped_state {
                    token.push('\\');
                }
                token.push(c);
                state = escaped_state;
            }
            quote => {
                if c == quote {
                    state = 'a';
                } else if c == '\\' && quote == '"' {
                    escaped_state = quote;
                    state = '\\';
                } else {
                    token.push(c);
                }
            }
        }
    }
    if QUOTES.contains(&state) {
        return Err("No closing quotation".to_string());
    }
    if state == '\\' {
        return Err("No escaped character".to_string());
    }
    if !token.is_empty() || quoted {
        words.push(token);
    }
    Ok(words)
}

/// Refuse a word in braces that is not a placeholder.
fn check_placeholders(text: &str, number: usize) -> Result<(), String> {
    for word in BRACED.findall(text) {
        if !PLACEHOLDERS.contains(&word.as_str()) {
            return Err(format!(
                "line {number}: {word} is not one of the placeholders {}",
                tuple_repr(&PLACEHOLDERS)
            ));
        }
    }
    Ok(())
}

/// `float(seconds)` of the digits the role pattern took.
fn seconds(text: &str) -> f64 {
    text.parse().unwrap_or(0.0)
}

fn parse_roles(cell: &str, number: usize) -> Result<Vec<Role>, String> {
    let mut roles: Vec<Role> = Vec::new();
    for part in cell.split(SEPARATOR).map(py::strip) {
        let Some(m) = ROLE.match_(part) else {
            return Err(format!(
                "line {number}: role {} is neither `NAME:stand=PROGRAM ARGS` nor \
                 `NAME:run:SECONDS=PROGRAM ARGS`",
                py_str(part)
            ));
        };
        let (name, mode, secs, program, rest) = (m.g(1), m.g(2), m.get(3), m.g(4), m.get(5));
        if mode == "run" && secs.is_none() {
            return Err(format!(
                "line {number}: the run role {name} does not say how many seconds it may run"
            ));
        }
        if mode == "stand" && secs.is_some() {
            return Err(format!(
                "line {number}: the stand role {name} runs to the end of the scenario and takes no \
                 seconds"
            ));
        }
        if roles.iter().any(|role| role.name == name) {
            return Err(format!("line {number}: the role {name} is declared twice"));
        }
        let args = shlex_split(rest.unwrap_or(""))?;
        check_placeholders(&args.join(" "), number)?;
        roles.push(Role {
            name: name.to_string(),
            mode: mode.to_string(),
            seconds: secs.filter(|s| !s.is_empty()).map_or(0.0, seconds),
            program: program.to_string(),
            args,
        });
    }
    Ok(roles)
}

fn parse_observations(
    cell: &str,
    roles: &[Role],
    number: usize,
) -> Result<Vec<Observation>, String> {
    let names: BTreeSet<&str> = roles.iter().map(|r| r.name.as_str()).collect();
    let mut out = Vec::new();
    for part in cell.split(SEPARATOR).map(py::strip) {
        let Some(m) = OBSERVATION.match_(part) else {
            return Err(format!(
                "line {number}: observation {} is none of `ROLE =N TEXT`, `ROLE >=N TEXT`, \
                 `ROLE exit N`",
                py_str(part)
            ));
        };
        let role = m.g(1);
        if !names.contains(role) {
            return Err(format!(
                "line {number}: the observation names the role {role}, which the row does not \
                 declare"
            ));
        }
        if let Some(code) = m.get(5) {
            out.push(Observation {
                role: role.to_string(),
                op: "exit".to_string(),
                count: code.parse().unwrap_or(0),
                text: String::new(),
            });
            continue;
        }
        let text = m.g(4);
        check_placeholders(text, number)?;
        out.push(Observation {
            role: role.to_string(),
            op: m.g(2).to_string(),
            count: m.g(3).parse().unwrap_or(0),
            text: text.to_string(),
        });
    }
    Ok(out)
}

/// `name -> Scenario` of the examples table, in the table's order; a malformed row is an error.
pub fn parse_examples_table(text: &str) -> Result<Vec<(String, Scenario)>, String> {
    let mut rows: Vec<(String, Scenario)> = Vec::new();
    for (index, line) in py::splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(py::strip).collect();
        if cells.len() != 6 {
            return Err(format!(
                "line {number}: {} cells, 6 expected (name, roles, observe, status, lane, reason)",
                cells.len()
            ));
        }
        let (name, roles_cell, observe_cell, status, lane, reason) =
            (cells[0], cells[1], cells[2], cells[3], cells[4], cells[5]);
        if NAME.fullmatch(name).is_none() {
            return Err(format!(
                "line {number}: the name {} is not a word of lower-case letters, digits and `_`",
                py_str(name)
            ));
        }
        if !EXAMPLE_STATUSES.contains(&status) {
            return Err(format!(
                "line {number}: status {} is not one of {}",
                py_str(status),
                tuple_repr(&EXAMPLE_STATUSES)
            ));
        }
        if lane != "yes" && lane != "no" {
            return Err(format!(
                "line {number}: lane {} is not yes or no",
                py_str(lane)
            ));
        }
        if rows.iter().any(|(n, _)| n == name) {
            return Err(format!("line {number}: {name} is declared twice"));
        }
        let roles = parse_roles(roles_cell, number)?;
        let observations = parse_observations(observe_cell, &roles, number)?;
        rows.push((
            name.to_string(),
            Scenario {
                roles,
                observations,
                status: status.to_string(),
                lane: lane == "yes",
                reason: reason.to_string(),
            },
        ));
    }
    Ok(rows)
}

/// The scenarios the hosted lane runs (every scenario with `all_rows`), in the order of the table.
pub fn example_lane_names(text: &str, all_rows: bool) -> Result<Vec<String>, String> {
    Ok(parse_examples_table(text)?
        .into_iter()
        .filter(|(_, row)| row.lane || all_rows)
        .map(|(name, _)| name)
        .collect())
}

/// `name -> status` of a report of the examples bridge.
pub fn parse_examples_report(text: &str) -> BTreeMap<String, String> {
    let mut rows = BTreeMap::new();
    for line in py::splitlines(text) {
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').collect();
        if cells.len() >= 2 {
            rows.insert(cells[0].to_string(), cells[1].to_string());
        }
    }
    rows
}

/// `(failures, notes)` of a report of the examples bridge against `name -> status` of the table.
pub fn grade_examples(
    expected: &BTreeMap<String, String>,
    measured: &BTreeMap<String, String>,
) -> (Vec<String>, Vec<String>) {
    let mut failures = Vec::new();
    let mut notes = Vec::new();
    for (name, status) in expected {
        let Some(got) = measured.get(name) else {
            failures.push(format!("{name}: not measured, and the table grades it"));
            continue;
        };
        if status == "unmeasured" {
            if got == "control" {
                notes.push(format!(
                    "{name}: the stock arm does not show the row; mend the row before it is set"
                ));
            } else {
                notes.push(format!("{name}: measured {got}; set its row to `{got}`"));
            }
            continue;
        }
        if got == "control" {
            failures.push(format!(
                "{name}: the stock arm does not show the row, so the row judges nothing: the row or \
                 the host is wrong"
            ));
            continue;
        }
        let Some(rank) = example_rank(got) else {
            failures.push(format!(
                "{name}: measured {}, which is no verdict of a scenario",
                py_str(got)
            ));
            continue;
        };
        // A row's status outside the ranks is a `KeyError` in the script; the table parser
        // admits only `unmeasured` besides them, which returned above.
        let held = example_rank(status).unwrap_or(0);
        if rank < held {
            failures.push(format!("{name}: expected {status}, measured {got}"));
        } else if rank > held {
            notes.push(format!(
                "{name}: now {got}, the row holds {status}; set its row to `{got}`"
            ));
        }
    }
    for name in measured.keys().filter(|n| !expected.contains_key(*n)) {
        notes.push(format!(
            "{name}: measured, and the table does not declare it"
        ));
    }
    (failures, notes)
}

/// A table of the tree, or the line the script prints when it cannot be read.
fn table_text<'c>(cx: &'c Context, rel: &str) -> Result<&'c str, String> {
    let shown = cx.root().join(rel).display().to_string();
    let missing = || format!("[Errno 2] No such file or directory: {}", py_str(&shown));
    let corpus = cx.corpus().map_err(|_| missing())?;
    match corpus.text(rel) {
        Ok(Some(text)) => Ok(text),
        _ => Err(missing()),
    }
}

/// The test bridge's selftest, on text: `Err` is the failed assertion.
fn selftest_tests() -> Result<(), String> {
    let text = concat!(
        "# a comment\n",
        "keyexpr\tpass\t15\tyes\tall of it\n",
        "routing\tfail\t6\tyes\tthe linkstate query of a peer\n",
        "open_time\tempty\t0\tyes\tignored upstream\n",
        "regions\tfail\t1\tno\tslow\n",
        "zenoh-ext.lib\tunmeasured\t0\tyes\tnot measured yet\n",
        "zenoh-ext.advanced\tno-compile\t0\tno\tthe graph lacks the task crate\n",
    );
    let fail = |what: &str| Err(format!("AssertionError: {what}"));
    let rows = parse_table(text)?;
    let routing = rows.iter().find(|(n, _)| n == "routing").map(|(_, r)| r);
    if routing.map(|r| (r.status.as_str(), r.minimum, r.reason.as_str()))
        != Some(("fail", 6, "the linkstate query of a peer"))
    {
        return fail("the routing row");
    }
    if lane_names(text, false)? != ["keyexpr", "routing", "open_time", "zenoh-ext.lib"] {
        return fail("the lane's names");
    }
    if lane_names(text, true)?
        != [
            "keyexpr",
            "routing",
            "open_time",
            "regions",
            "zenoh-ext.lib",
            "zenoh-ext.advanced",
        ]
    {
        return fail("every name");
    }
    let mut table = parse_expected(text)?;
    table.remove("regions");
    for bad in [
        "a\tpass\n",
        "a\tmaybe\t1\tyes\tx\n",
        "a\tpass\tmany\tyes\tx\n",
        "a\tpass\t1\tsometimes\tx\n",
        "a\tpass\t1\tyes\tx\na\tpass\t1\tyes\tx\n",
    ] {
        if parse_expected(bad).is_ok() {
            return fail(&format!("accepted {}", py_str(bad)));
        }
    }
    let report = parse_report(concat!(
        "# features: unstable\n",
        "keyexpr\tpass\tran=15 passed=15 ignored=0\n",
        "routing\tfail\tran=8 passed=6 ignored=2 [gossip_regression_1]\n",
        "open_time\tempty\tran=0 passed=0 ignored=6\n",
        "zenoh-ext.lib\tno-compile\terror[E0432]: unresolved import\n",
        "zenoh-ext.advanced\tno-compile\terror[E0432]: unresolved import\n",
    ));
    let row = |name: &str| report.get(name).map(|(s, p)| (s.as_str(), *p));
    if row("routing") != Some(("fail", 6)) || row("zenoh-ext.lib") != Some(("no-compile", 0)) {
        return fail("the report's rows");
    }
    let with = |changes: &[(&str, &str, u64)]| {
        let mut changed = report.clone();
        for (name, status, passed) in changes {
            changed.insert(name.to_string(), (status.to_string(), *passed));
        }
        changed
    };
    let (failures, notes) = grade(&table, &report);
    if !failures.is_empty()
        || notes
            != ["zenoh-ext.lib: measured no-compile (0 tests pass); set its row to `no-compile 0`"]
    {
        return fail("the unmeasured row is a note");
    }
    // A reading that was cut sets no row: the table refuses the status it would be told to write.
    let (failures, notes) = grade(&table, &with(&[("zenoh-ext.lib", "timeout", 0)]));
    if !failures.is_empty()
        || notes
            != ["zenoh-ext.lib: measured timeout (0 tests pass); no reading to set its row from"]
    {
        return fail("a reading that was cut sets no row");
    }
    let (failures, _) = grade(
        &table,
        &with(&[("keyexpr", "pass", 14), ("routing", "fail", 5)]),
    );
    if failures.len() != 2 {
        return fail("two files below their rows");
    }
    let (failures, _) = grade(&table, &with(&[("keyexpr", "fail", 15)]));
    if failures != ["keyexpr: expected pass, measured fail (15 passed)"] {
        return fail("a file that broke");
    }
    let (failures, notes) = grade(
        &table,
        &with(&[("routing", "pass", 8), ("keyexpr", "pass", 16)]),
    );
    if !failures.is_empty() || notes.len() != 3 {
        return fail("a file above its row");
    }
    let (failures, notes) = grade(&table, &with(&[("zenoh-ext.advanced", "fail", 3)]));
    if !failures.is_empty()
        || !notes
            .iter()
            .any(|n| n.starts_with("zenoh-ext.advanced: compiles now and is fail"))
    {
        return fail("a file that compiles now");
    }
    let (failures, _) = grade(&table, &with(&[("keyexpr", "no-compile", 0)]));
    if failures != ["keyexpr: expected pass, measured no-compile (0 passed)"] {
        return fail("a file that stopped compiling");
    }
    let only = BTreeMap::from([("keyexpr".to_string(), ("pass".to_string(), 15))]);
    let (failures, _) = grade(&table, &only);
    if failures.is_empty() || !failures[0].contains("not measured") {
        return fail("a row not measured");
    }
    Ok(())
}

/// The selftest of the engines' tables and reports, on text: `Err` is the failed assertion.
fn selftest_engines() -> Result<(), String> {
    let fail = |what: &str| Err(format!("AssertionError: {what}"));
    let row = "acl\tpass\tran=10 passed=10 ignored=0\n";
    for (engine, other) in [("tokio", "coop"), ("coop", "tokio")] {
        let own = format!("# engine: {engine}\n# features: x\n{row}");
        if !engine_findings(&own, engine).is_empty() {
            return fail("a report of the table's engine");
        }
        let others = format!("# engine: {other}\n{row}");
        if engine_findings(&others, engine)
            != [format!(
                "the report measured the engine {other}, and this is the table of the engine \
                 {engine}: nothing of it is graded"
            )]
        {
            return fail("a report of the other engine");
        }
        // Two reports joined, the control's report, and a report that does not say.
        for text in [
            format!("# engine: {engine}\n{row}# engine: {other}\n{row}"),
            format!("# engine: upstream\n{row}"),
            row.to_string(),
        ] {
            if engine_findings(&text, engine).len() != 1 {
                return fail(&format!("accepted {} for {engine}", py_str(&text)));
            }
        }
    }
    let expected = parse_expected("acl\tunmeasured\t0\tyes\tx\nqos\tpass\t2\tyes\tx\n")?;
    if judge(&format!("# engine: coop\n{row}"), "coop", &expected)
        != (
            vec![],
            vec!["acl: measured pass (10 tests pass); set its row to `pass 10`".to_string()],
            1,
        )
    {
        return fail("a report judged by its own engine's table");
    }
    let (failures, notes, scope) = judge(&format!("# engine: tokio\n{row}"), "coop", &expected);
    if failures.len() != 1 || !notes.is_empty() || scope != 0 {
        return fail("the rows of the other engine's report are not read");
    }
    if judge("# engine: coop\n", "coop", &expected).0 != ["the report grades no file"] {
        return fail("a report of no file");
    }
    let below = "# engine: coop\nacl\tfail\tran=3 passed=2 ignored=0 [m::c] 1x boom\n\
                 qos\tfail\tran=2 passed=0 ignored=0 [m::a, m::b] 2x [x] boom\n";
    if judge(below, "coop", &expected).0
        != ["qos: expected pass, measured fail (0 passed); failed: m::a, m::b"]
    {
        return fail("a file below its row that says which of its tests failed");
    }
    let both = "acl\tpass\t10\tyes\tx\nqos\tpass\t2\tyes\tx\n";
    let same = "qos\tunmeasured\t0\tyes\ty\nacl\tfail\t0\tyes\ty\n";
    if !pair_findings(both, same)?.is_empty() {
        return fail("two tables of the same files");
    }
    let apart = "acl\tpass\t10\tno\tx\nshm\tpass\t1\tyes\tx\n";
    if pair_findings(both, apart)?
        != [
            "acl: the two engines' tables give it another lane",
            "qos: in the table of the engine tokio alone",
            "shm: in the table of the engine coop alone",
        ]
    {
        return fail("two tables of other files");
    }
    Ok(())
}

/// The examples bridge's selftest, on text: `Err` is the failed assertion.
fn selftest_examples() -> Result<(), String> {
    let text = concat!(
        "# scenarios\n",
        "put_sub\tsub:stand=z_sub -l {ep} --no-multicast-scouting ; put:run:10=z_put -e {ep}\t",
        "sub =1 >> [Subscriber] Received PUT ('demo/example/zenoh-rs-put': 'Put from Rust!') ; put exit 0\t",
        "same\tyes\tmeasured\n",
        "pub_sub\tsub:stand=z_sub -l {ep} ; pub:run:6=z_pub -e {ep} -p 'a b;c'\t",
        "sub >=3 Received PUT ('demo/example/zenoh-rs-pub': '[\tdiffers\tno\tthe count\n",
        "scout\tsub:stand=z_sub -l {ep} ; scout:run:5=z_scout\tscout >=1 locators: [tcp/127.0.0.1:{port}]\t",
        "unmeasured\tno\tnot measured\n",
        "forward\tf:stand=z_forward -l {ep} ; put:run:10=z_put -e {ep}\tf exit 0\tno-compile\tyes\tthe task crate\n",
    );
    let fail = |what: &str| Err(format!("AssertionError: {what}"));
    let rows = parse_examples_table(text)?;
    let names: Vec<&str> = rows.iter().map(|(n, _)| n.as_str()).collect();
    if names != ["put_sub", "pub_sub", "scout", "forward"] {
        return fail("the scenarios in order");
    }
    let strings = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let put_sub = &rows[0].1;
    let roles = vec![
        Role {
            name: "sub".into(),
            mode: "stand".into(),
            seconds: 0.0,
            program: "z_sub".into(),
            args: strings(&["-l", "{ep}", "--no-multicast-scouting"]),
        },
        Role {
            name: "put".into(),
            mode: "run".into(),
            seconds: 10.0,
            program: "z_put".into(),
            args: strings(&["-e", "{ep}"]),
        },
    ];
    if put_sub.roles != roles {
        return fail("the put_sub roles");
    }
    let observations = vec![
        Observation {
            role: "sub".into(),
            op: "=".into(),
            count: 1,
            text: ">> [Subscriber] Received PUT ('demo/example/zenoh-rs-put': 'Put from Rust!')"
                .into(),
        },
        Observation {
            role: "put".into(),
            op: "exit".into(),
            count: 0,
            text: String::new(),
        },
    ];
    if put_sub.observations != observations {
        return fail("the put_sub observations");
    }
    let pub_sub = &rows[1].1;
    if pub_sub.roles[1].args != strings(&["-e", "{ep}", "-p", "a b;c"]) {
        return fail("a quoted argument is one word");
    }
    if pub_sub.observations[0].op != ">=" || pub_sub.observations[0].count != 3 {
        return fail("an at-least observation");
    }
    if example_lane_names(text, false)? != ["put_sub", "forward"]
        || example_lane_names(text, true)? != ["put_sub", "pub_sub", "scout", "forward"]
    {
        return fail("the lane's scenarios");
    }
    for bad in BAD_SCENARIOS {
        if parse_examples_table(bad).is_ok() {
            return fail(&format!("accepted {}", py_str(bad)));
        }
    }
    parse_examples_table("a\ts:run:5=z_scout\ts >=1 Hello { zid: x }\tunmeasured\tno\tx\n")?;
    let expected: BTreeMap<String, String> = rows
        .iter()
        .map(|(n, row)| (n.clone(), row.status.clone()))
        .collect();
    let report = parse_examples_report(concat!(
        "# arms: stock wz\nput_sub\tsame\tsub =1: stock 1, wz 1\npub_sub\tdiffers\tsub >=3: stock 5, wz 0\n",
        "scout\tcontrol\tscout >=1: stock 0\nforward\tno-compile\tz_forward: error[E0432]\n",
    ));
    let map = |items: &[(&str, &str)]| -> BTreeMap<String, String> {
        items
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    if report
        != map(&[
            ("put_sub", "same"),
            ("pub_sub", "differs"),
            ("scout", "control"),
            ("forward", "no-compile"),
        ])
    {
        return fail("the examples report");
    }
    let with = |changes: &[(&str, &str)]| {
        let mut changed = report.clone();
        for (name, status) in changes {
            changed.insert(name.to_string(), status.to_string());
        }
        changed
    };
    let (failures, notes) = grade_examples(&expected, &report);
    if !failures.is_empty()
        || notes != ["scout: the stock arm does not show the row; mend the row before it is set"]
    {
        return fail("an unmeasured control is a note");
    }
    let (failures, _) = grade_examples(
        &expected,
        &with(&[("put_sub", "differs"), ("pub_sub", "no-compile")]),
    );
    if failures
        != [
            "pub_sub: expected differs, measured no-compile",
            "put_sub: expected same, measured differs",
        ]
    {
        return fail("two scenarios below their rows");
    }
    let (failures, notes) = grade_examples(
        &expected,
        &with(&[
            ("pub_sub", "same"),
            ("forward", "differs"),
            ("scout", "same"),
        ]),
    );
    if !failures.is_empty()
        || notes
            != [
                "forward: now differs, the row holds no-compile; set its row to `differs`",
                "pub_sub: now same, the row holds differs; set its row to `same`",
                "scout: measured same; set its row to `same`",
            ]
    {
        return fail("scenarios above their rows");
    }
    let (failures, _) = grade_examples(&expected, &with(&[("put_sub", "control")]));
    if failures.is_empty()
        || !failures[0].starts_with("put_sub: the stock arm does not show the row")
    {
        return fail("a control on a graded row");
    }
    let (failures, _) = grade_examples(&expected, &with(&[("put_sub", "timeout")]));
    if failures != ["put_sub: measured 'timeout', which is no verdict of a scenario"] {
        return fail("a measurement that is no verdict");
    }
    let (failures, notes) = grade_examples(
        &map(&[("put_sub", "same")]),
        &map(&[("put_sub", "same"), ("other", "same")]),
    );
    if !failures.is_empty() || notes != ["other: measured, and the table does not declare it"] {
        return fail("a scenario the table does not declare");
    }
    let (failures, _) = grade_examples(&expected, &map(&[("put_sub", "same")]));
    if failures.is_empty() || !failures.iter().all(|f| f.contains("not measured")) {
        return fail("scenarios not measured");
    }
    Ok(())
}

/// The rows the examples parser must refuse.
const BAD_SCENARIOS: &[&str] = &[
    "a\tsub:stand=z_sub\tsub exit 0\tsame\tyes\n",
    "A\tsub:stand=z_sub\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub exit 0\tmaybe\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub exit 0\tsame\tsometimes\tx\n",
    "a\tsub:run=z_sub\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand:3=z_sub\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=sub\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub ; sub:run:1=z_put\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub -l {prot}\tsub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tpub exit 0\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub ~1 text\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub =1\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub =1 at {where}\tsame\tyes\tx\n",
    "a\tsub:stand=z_sub\tsub exit 0\tsame\tyes\tx\na\tsub:stand=z_sub\tsub exit 0\tsame\tyes\tx\n",
];

/// `--selftest`: both bridges' cases, then the committed tables parse.
fn selftest(cx: &Context) -> Report {
    let result = selftest_tests()
        .and_then(|()| selftest_engines())
        .and_then(|()| selftest_examples())
        .map_err(|e| {
            if e.starts_with("AssertionError") {
                e
            } else {
                format!("ValueError: {e}")
            }
        })
        .and_then(|()| {
            let table = |rel| table_text(cx, rel).map_err(|e| format!("FileNotFoundError: {e}"));
            let unpaired = pair_findings(table(EXPECTED)?, table(COOP_EXPECTED)?)
                .map_err(|e| format!("ValueError: {e}"))?;
            if !unpaired.is_empty() {
                return Err(format!("AssertionError: {}", unpaired.join("; ")));
            }
            parse_examples_table(table(EXAMPLES_EXPECTED)?)
                .map_err(|e| format!("ValueError: {e}"))?;
            Ok(())
        });
    let mut report = Report::default();
    match result {
        Ok(()) => report.out("z8-expectation selftest: OK"),
        Err(message) => {
            report.code = 1;
            report.err(message);
        }
    }
    report
}

/// `--names [--examples] [--all]`: `tests` is the table of the test bridge.
fn names(cx: &Context, tests: &str, examples: bool, all: bool) -> Report {
    let table = if examples { EXAMPLES_EXPECTED } else { tests };
    let shown = cx.root().join(table).display().to_string();
    let names = table_text(cx, table)
        .map_err(|e| format!("{shown}: {e}"))
        .and_then(|text| {
            let found = if examples {
                example_lane_names(text, all)
            } else {
                lane_names(text, all)
            };
            found.map_err(|e| format!("{shown}: {e}"))
        });
    match names {
        Ok(names) => {
            let mut report = Report::default();
            report.out(names.join("\n"));
            report
        }
        Err(message) => Report::refused(format!("z8-expectation: {message}")),
    }
}

/// `--check` and `--check-examples` up to the report, which the corpus cannot read
/// (difference 1).
fn check_report(cx: &Context, tests: &str, examples: bool, report: &str) -> Report {
    let (prefix, table) = if examples {
        ("z8-examples-expectation", EXAMPLES_EXPECTED)
    } else {
        ("z8-expectation", tests)
    };
    let shown = cx.root().join(table).display().to_string();
    let parsed = table_text(cx, table)
        .map_err(|e| format!("{shown}: {e}"))
        .and_then(|text| {
            let parsed = if examples {
                parse_examples_table(text).map(|_| ())
            } else {
                parse_table(text).map(|_| ())
            };
            parsed.map_err(|e| format!("{shown}: {e}"))
        });
    let mut out = Report {
        code: 1,
        ..Report::default()
    };
    match parsed {
        Err(message) => out.out(format!("{prefix}: {message}")),
        Ok(()) => out.err(format!(
            "{prefix}: {report} is a report a measurement lane wrote outside the tree, which this \
             port does not read; run scripts/lib/z8_expectation_gate.py there"
        )),
    }
    out
}

const CLI: Cli = Cli::new(&[
    Arg::value(&["--check"], "check").metavar("REPORT"),
    Arg::value(&["--check-examples"], "check_examples").metavar("REPORT"),
    Arg::flag(&["--names"], "names"),
    Arg::flag(&["--examples"], "examples").help("--names: the scenarios of the examples table"),
    Arg::flag(&["--all"], "all").help("--names: every row, the lane's and the others"),
    Arg::value(&["--engine"], "engine")
        .metavar("{tokio,coop}")
        .default("tokio")
        .help("--names, --check: the table of the family on this engine"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description(DOC)
.raw_description();

/// The script's docstring, which its help prints as written.
const DOC: Docstring = r##"R3934 (no register item) -- Z8 (docs/zenoh-api-on-the-engine.md, section 6): what upstream's tests,
its ecosystem crate and its example programs must still do against the patched graph.

`z8_upstream_suite.py` measures the graph in two bridges, and each writes a report that nobody would
compare with anything unless this gate did: a measurement that is not compared drifts, and a repair
that breaks a file passes every gate that does not run the file.

THE TEST BRIDGE (`measure`) runs the integration tests of upstream's `zenoh` and the tests of its
ecosystem crate `zenoh-ext` (the names that begin with `zenoh-ext.`) and writes one row per file.
`docs/z8-expected.tsv` holds, for each, the outcome it has and the fewest tests that pass in it:

    name <TAB> status <TAB> min_passed <TAB> lane <TAB> reason

  * `pass`        the file compiles, runs at least `min_passed` tests and none fails;
  * `fail`        the file compiles and some test fails, as recorded; the gate holds `min_passed`,
                  so a test that used to pass and does not is a failure, and the reason says what
                  the others wait for;
  * `empty`       the file runs no test, as recorded (its tests are ignored upstream);
  * `no-compile`  the file does not compile against the graph, as recorded; the reason names what
                  the graph lacks;
  * `unmeasured`  the row is declared and no measurement has set it yet: whatever is measured is a
                  note that says what to set it to, never a failure.

THE EXAMPLES BRIDGE (`examples-run`) builds upstream's example programs twice, against upstream's
own crates (`stock`, the control) and against the family (`wz`), runs each scenario of
`docs/z8-examples-expected.tsv` on both, and writes one row per scenario. A row of that table
declares the scenario and its verdict:

    name <TAB> roles <TAB> observe <TAB> status <TAB> lane <TAB> reason

`roles` are started in order, separated by ` ; `: `NAME:stand=PROGRAM ARGS` starts a program that
stays up until the scenario ends (it is given a moment to come up before the next one starts), and
`NAME:run:SECONDS=PROGRAM ARGS` starts one and waits for it to end, stopping it after SECONDS.
`observe` is what the scenario must show, separated by ` ; `: `ROLE =N TEXT` (exactly N lines of
the role's output contain TEXT), `ROLE >=N TEXT` (at least N do) and `ROLE exit N` (the role ended
by itself with status N). `{ep}` in an argument or a text is the scenario's endpoint
(`tcp/127.0.0.1:<port>`, a port free when the scenario starts) and `{port}` that port. The
statuses of a scenario:

  * `same`        both arms show every observation, the lines each observation selects have the
                  same shape on both (digits and identities aside) and every role ends the same way;
  * `differs`     the stock arm shows the row and the wz arm does not, or shows it differently;
  * `no-compile`  a program of the scenario does not compile against the family;
  * `unmeasured`  as for the tests.

A measured `control` (the stock arm itself does not show the row) fails a graded row: the row, or
the host it ran on, is wrong, and it judges nothing until it is mended. A file or a scenario that
does better than its row is not a failure and is reported as a line to raise: the row is raised in
the commit that made it better, so that the next regression is seen.

THE ENGINES. The test bridge measures the family on either of its engines, and each has a table of
its own: `docs/z8-expected.tsv` for the tokio engine, `docs/z8-expected-coop.tsv` for the cooperative
one (`--engine coop`), which holds the same files in the same lane. A report names the engine it
measured in its first line (`# engine: coop`), and it is graded only against that engine's table: a
report of the other engine, of upstream's own crates, or of no engine it says, is refused whole.

    z8_expectation_gate.py --names [--engine coop] [--all]
                                                          the rows the hosted lane runs (or all)
    z8_expectation_gate.py --names --examples [--all]     the scenarios it runs (or all)
    z8_expectation_gate.py [--engine coop] --check REPORT.tsv
                                                          grade the report of the test bridge
    z8_expectation_gate.py --check-examples REPORT.tsv    grade the report of the examples bridge
    z8_expectation_gate.py --selftest                     the parsers and the verdicts, on text
"##;

/// The gate.
pub struct Z8Expectation;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &Z8Expectation;

impl Gate for Z8Expectation {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/z8_expectation_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The rows and scenarios the Z8 and Z8c lanes run, every one.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[
            &["--names", "--all"],
            &["--names", "--engine", "coop", "--all"],
            &["--names", "--examples", "--all"],
        ]
    }

    /// The static lane runs the selftest, which holds the committed tables; `--check REPORT`
    /// grades a measurement.
    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    fn check(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let engine = args.value("engine").unwrap_or("tokio");
        let Some((_, tests)) = TABLES.iter().find(|(name, _)| *name == engine) else {
            let message = format!(
                "argument --engine: invalid choice: {} (choose from 'tokio', 'coop')",
                py_str(engine)
            );
            return CLI.error(prog, &message).into();
        };
        if args.flag("selftest") {
            return selftest(cx);
        }
        if engine != "tokio" && (args.flag("examples") || args.value("check_examples").is_some()) {
            return CLI
                .error(
                    prog,
                    "the examples bridge has one table, of the family on its default engine",
                )
                .into();
        }
        if args.flag("names") {
            return names(cx, tests, args.flag("examples"), args.flag("all"));
        }
        if let Some(report) = args.value("check") {
            return check_report(cx, tests, false, report);
        }
        if let Some(report) = args.value("check_examples") {
            return check_report(cx, tests, true, report);
        }
        Report {
            stdout: CLI.help(prog),
            stderr: String::new(),
            code: 2,
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::{
        grade, grade_examples, parse_examples_table, parse_expected, parse_report,
        selftest_engines, selftest_examples, selftest_tests, shlex_split, BAD_SCENARIOS, CLI,
        TABLES,
    };
    use std::collections::BTreeMap;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "z8_expectation_gate");
    }

    #[test]
    fn z8_expectation_gate_test_bridge_cases_hold() {
        assert_eq!(selftest_tests(), Ok(()));
    }

    /// Red when a report is judged against the table of an engine it did not measure.
    #[test]
    fn z8_expectation_gate_engine_cases_hold() {
        assert_eq!(selftest_engines(), Ok(()));
    }

    #[test]
    fn z8_expectation_gate_examples_bridge_cases_hold() {
        assert_eq!(selftest_examples(), Ok(()));
    }

    #[test]
    fn z8_expectation_gate_refuses_each_malformed_scenario() {
        for bad in BAD_SCENARIOS {
            assert!(parse_examples_table(bad).is_err(), "{bad:?}");
        }
        assert_eq!(
            parse_examples_table("a\tsub:stand=z_sub -l {prot}\tsub exit 0\tsame\tyes\tx\n")
                .unwrap_err(),
            "line 1: {prot} is not one of the placeholders ('{ep}', '{port}')"
        );
        assert_eq!(
            parse_expected("a\tmaybe\t1\tyes\tx\n").unwrap_err(),
            "line 1: status 'maybe' is not one of ('pass', 'fail', 'empty', 'no-compile', 'unmeasured')"
        );
    }

    #[test]
    fn z8_expectation_gate_grades_a_file_below_and_above_its_row() {
        let table = parse_expected(
            "c\tunmeasured\t0\tyes\tx\nk\tpass\t15\tyes\tx\nn\tunmeasured\t0\tyes\tx\n",
        )
        .unwrap();
        let report = parse_report(concat!(
            "c\ttimeout\tran=2 passed=1\nk\tpass\tran=16 passed=16\n",
            "n\tfail\tran=2 passed=1\nz\tpass\t\n",
        ));
        let (failures, notes) = grade(&table, &report);
        assert!(failures.is_empty());
        assert_eq!(
            notes,
            [
                "c: measured timeout (1 tests pass); no reading to set its row from",
                "k: 16 tests pass, the row holds 15; raise it",
                "n: measured fail (1 tests pass); set its row to `fail 1`",
                "z: measured, and the table does not grade it",
            ]
        );
        let expected = BTreeMap::from([("s".to_string(), "same".to_string())]);
        let measured = BTreeMap::from([("s".to_string(), "differs".to_string())]);
        assert_eq!(
            grade_examples(&expected, &measured).0,
            ["s: expected same, measured differs"]
        );
    }

    #[test]
    fn z8_expectation_gate_splits_words_as_shlex_does() {
        assert_eq!(
            shlex_split("-p 'a b;c' \"x\\\"y\" a\\ b ''").unwrap(),
            ["-p", "a b;c", "x\"y", "a b", ""]
        );
        assert_eq!(shlex_split("").unwrap(), Vec::<String>::new());
        assert_eq!(shlex_split("'open").unwrap_err(), "No closing quotation");
        assert_eq!(shlex_split("end\\").unwrap_err(), "No escaped character");
    }

    #[test]
    fn z8_expectation_gate_parses_as_its_argparse_does() {
        let prog = "z8_expectation_gate.py";
        let parse = |args: &[&str]| {
            let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            CLI.parse(prog, &argv)
        };
        assert!(parse(&["--sel"]).expect("parses").flag("selftest"));
        let refused = parse(&["--che"]).expect_err("--che is ambiguous");
        assert!(refused
            .stderr
            .ends_with("error: ambiguous option: --che could match --check, --check-examples\n"));
        let args = parse(&["--check-e", "r.tsv"]).expect("parses");
        assert_eq!(args.value("check_examples"), Some("r.tsv"));
        assert_eq!(args.value("engine"), Some("tokio"));
        let args = parse(&["--names", "--engine", "coop"]).expect("parses");
        assert_eq!(args.value("engine"), Some("coop"));
        assert_eq!(
            TABLES.map(|(engine, _)| engine).join(","),
            "tokio,coop",
            "the engines the help and the refusal name"
        );
        let help = CLI.help(prog);
        assert!(help.starts_with("usage: z8_expectation_gate.py [-h]"));
        assert!(help.ends_with("  --selftest\n"));
    }
}
