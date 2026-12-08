// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `link-policy-table`: the Markdown tables of the link policy measurement, one per scenario, and
//! the summary of the four questions it answers.
//!
//! The table `scripts/measure-link-policies.sh` prints, as `scripts/wz-verify.sh link_policy_table
//! <OUT_DIR>`, and the selftest Layer C0 of `scripts/run-ci.sh` runs. It is the port of the script
//! of the same name, whose selftest output it gave byte for byte; that script is deleted, and the
//! rule is this file's.
//!
//! # The rule
//!
//! A measurement's directory holds `runs.jsonl`, one run a line, and `meta.json`, the commit, host,
//! command and repeats it was taken at (absent, each is `?`). The tables are one per scenario, a
//! row per link policy row and library, the control (`P`) first: the runs and their errors, then
//! each measured value as its median and range over the runs that hold it, with how many held it
//! when not all did. The summary answers the four questions per row and library; the runs that
//! could not be set up are listed last. A directory without `runs.jsonl` is refused, exit 2, and a
//! line of it that is not JSON, exit 1.
//!
//! # Differences from the script
//!
//! 1. A run is a JSON value of `wz_corpus::py::J`, which holds integers; a measured value that
//!    is not an integer is read as absent. The selftest's runs hold integers only; the medians
//!    and the waits it computes are real numbers, formatted as the script formats them.
//! 2. A failing check prints `got` and `want` in Python's notation for the kinds the checks
//!    compare (numbers, strings, lists of strings, booleans, `None`).
//! 3. A run's field that is a list or an object where the table prints its text is printed as
//!    JSON, where the script prints Python's `str()` of it.
//! 4. A line or a `meta.json` that is not JSON is named with serde_json's reason, where the script
//!    gives `JSONDecodeError`'s; a `meta.json` that is not JSON is a one-line refusal, exit 1,
//!    where the script ends in a traceback, exit 1.

use std::collections::BTreeMap;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{self, J};

#[cfg(test)]
use crate::gate::{lane_file, LaneRun};
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &["the results directory the command line names"],
};

const ROW_ORDER: [&str; 7] = ["P", "R0", "R1", "R2", "R3", "R4", "R5"];
const MODES: [&str; 2] = ["client", "peer"];
const SCENARIOS: [&str; 6] = ["S0", "S1", "S2", "S3", "S4", "S5"];

type Column = (&'static str, &'static [&'static str]);

const STREAM_COLUMNS: &[Column] = &[
    ("block ok", &["block", "ok"]),
    ("block delivered", &["block", "delivered"]),
    ("block lost", &["block", "lost"]),
    ("drop ok", &["drop", "ok"]),
    ("drop delivered", &["drop", "delivered"]),
    ("drop lost", &["drop", "lost"]),
    ("block wait p50 us", &["block", "p50_us"]),
    ("block wait p99 us", &["block", "p99_us"]),
    ("block wait max us", &["block", "max_us"]),
];
const FILL: &[Column] = &[("fill ms", &["fill_ms"])];
const S3_COLUMNS: &[Column] = &[
    ("reconnect ms", &["reconnect_ms"]),
    ("peers back ms", &["peers_back_ms"]),
    ("rel lost", &["rel", "lost"]),
    ("rel missed reported", &["rel", "missed_reported"]),
];
const S4_COLUMNS: &[Column] = &[
    (
        "2nd sub drop64 delivered",
        &["second_subscriber_drop64", "delivered"],
    ),
    ("2nd sub drop64 lost", &["second_subscriber_drop64", "lost"]),
];
/// S5 runs `rel` and `be` through the impaired group instead of the two streams.
const GROUP_COLUMNS: &[Column] = &[
    ("rel sent", &["s5", "rel", "sent"]),
    ("rel received", &["s5", "rel", "received"]),
    ("rel missed reported", &["s5", "missed_reported"]),
    ("rel lost", &["s5", "rel", "lost"]),
    ("rel disorder", &["s5", "rel", "disorder"]),
    ("be received", &["s5", "be", "received"]),
    ("be lost", &["s5", "be", "lost"]),
    ("be disorder", &["s5", "be", "disorder"]),
];

/// A number a run carries, or one computed from them: Python's `int` or `float`.
#[derive(Clone, Copy, Debug)]
enum Num {
    I(i64),
    F(f64),
}

impl Num {
    fn f(self) -> f64 {
        match self {
            Num::I(i) => i as f64,
            Num::F(f) => f,
        }
    }

    /// Python's `repr`.
    fn repr(self) -> String {
        match self {
            Num::I(i) => i.to_string(),
            Num::F(f) if f.fract() == 0.0 && f.abs() < 1e16 => format!("{f:.1}"),
            Num::F(f) => f.to_string(),
        }
    }
}

impl PartialEq for Num {
    fn eq(&self, other: &Num) -> bool {
        self.f() == other.f()
    }
}

/// Python's truth value of a JSON value.
fn truthy(v: &J) -> bool {
    match v {
        J::Null => false,
        J::Bool(b) => *b,
        J::Int(i) => *i != 0,
        J::Str(s) => !s.is_empty(),
        J::List(l) => !l.is_empty(),
        J::Dict(d) => !d.is_empty(),
    }
}

/// `str()` of a JSON value, for the kinds a run's fields hold.
fn text(v: &J) -> String {
    match v {
        J::Null => "None".to_string(),
        J::Bool(true) => "True".to_string(),
        J::Bool(false) => "False".to_string(),
        J::Int(i) => i.to_string(),
        J::Str(s) => s.clone(),
        other => py::dumps(other, py::Dump::DEFAULT),
    }
}

fn has(run: &J, key: &str) -> bool {
    run.get(key).is_some()
}

/// `run.get(key, default)`, as `str()` prints it.
fn get_text(run: &J, key: &str, default: &str) -> String {
    run.get(key).map_or_else(|| default.to_string(), text)
}

/// The number at `path` in a run, None when the run does not carry one.
fn value(run: &J, path: &[&str]) -> Option<Num> {
    let mut node = run;
    for key in path {
        node = node.get(key)?;
    }
    match node {
        J::Int(i) => Some(Num::I(*i)),
        _ => None,
    }
}

fn median(values: &[Num]) -> Num {
    let mut ordered = values.to_vec();
    ordered.sort_by(|a, b| a.f().total_cmp(&b.f()));
    let middle = ordered.len() / 2;
    if ordered.len() % 2 == 1 {
        return ordered[middle];
    }
    Num::F((ordered[middle - 1].f() + ordered[middle].f()) / 2.0)
}

fn number(n: Num) -> String {
    match n {
        Num::F(f) if f.fract() != 0.0 => format!("{f:.1}"),
        Num::F(f) => format!("{}", f.trunc() as i64),
        Num::I(i) => i.to_string(),
    }
}

/// `median (min-max)` of the values, `-` for none; `[k of n]` when only k of the row's n
/// runs carry a value.
fn cell(values: &[Num], runs: usize) -> String {
    if values.is_empty() {
        return "-".to_string();
    }
    let mut out = number(median(values));
    let first_by = |better: fn(f64, f64) -> bool| {
        values
            .iter()
            .copied()
            .reduce(|best, v| if better(v.f(), best.f()) { v } else { best })
            .unwrap_or(values[0])
    };
    let low = first_by(|v, best| v < best);
    let high = first_by(|v, best| v > best);
    if low != high {
        out.push_str(&format!(" ({}-{})", number(low), number(high)));
    }
    if values.len() < runs {
        out.push_str(&format!(" [{} of {runs}]", values.len()));
    }
    out
}

fn row_name(run: &J) -> String {
    if run.get("library").and_then(J::as_str) == Some("zenoh-pico") {
        "P".to_string()
    } else {
        get_text(run, "row", "?")
    }
}

fn row_key(name: &str) -> (usize, String) {
    match ROW_ORDER.iter().position(|r| *r == name) {
        Some(at) => (at, String::new()),
        None => (ROW_ORDER.len(), name.to_string()),
    }
}

fn mode_key(mode: &str) -> usize {
    MODES.iter().position(|m| *m == mode).unwrap_or(MODES.len())
}

fn columns_of(scenario: &str) -> Vec<Column> {
    if scenario == "S5" {
        return GROUP_COLUMNS.to_vec();
    }
    let extra: &[Column] = match scenario {
        "S1" | "S2" => FILL,
        "S3" => S3_COLUMNS,
        "S4" => S4_COLUMNS,
        _ => &[],
    };
    STREAM_COLUMNS.iter().chain(extra).copied().collect()
}

fn values(runs: &[&J], path: &[&str]) -> Vec<Num> {
    runs.iter().filter_map(|run| value(run, path)).collect()
}

/// The Markdown lines of one scenario's table, and the reasons of the runs it skipped.
fn table(scenario: &str, runs: &[J]) -> Vec<String> {
    let mut groups: Vec<((String, String), Vec<&J>)> = Vec::new();
    let mut skipped: BTreeMap<String, String> = BTreeMap::new();
    for run in runs {
        if run.get("scenario").and_then(J::as_str) != Some(scenario) {
            continue;
        }
        if let Some(why) = run.get("skipped") {
            skipped.insert(get_text(run, "mode", "?"), text(why));
            continue;
        }
        let key = (row_name(run), get_text(run, "mode", "?"));
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, group)) => group.push(run),
            None => groups.push((key, vec![run])),
        }
    }
    if groups.is_empty() && skipped.is_empty() {
        return Vec::new();
    }
    let columns = columns_of(scenario);
    let ended = groups
        .iter()
        .flat_map(|(_, group)| group.iter())
        .any(|run| run.get("publisher_exit").is_some_and(truthy));
    let mut titles: Vec<&str> = vec!["row", "mode", "runs"];
    titles.extend(columns.iter().map(|(title, _)| *title));
    titles.push("session kept");
    if ended {
        titles.push("publisher ended");
    }
    let mut lines = vec![
        format!("### {scenario}"),
        String::new(),
        format!("| {} |", titles.join(" | ")),
        format!("|{}", "---|".repeat(titles.len())),
    ];
    groups.sort_by_key(|((name, mode), _)| (row_key(name), mode_key(mode)));
    for ((name, mode), group) in &groups {
        let measured: Vec<&J> = group
            .iter()
            .copied()
            .filter(|run| !has(run, "error"))
            .collect();
        let errors = group.len() - measured.len();
        let mut count = measured.len().to_string();
        if errors > 0 {
            count.push_str(&format!(" ({errors} error)"));
        }
        let mut cells = vec![name.clone(), mode.clone(), count];
        for (_, path) in &columns {
            cells.push(cell(&values(&measured, path), measured.len()));
        }
        let kept = measured
            .iter()
            .filter(|run| matches!(run.get("session_kept"), Some(J::Bool(true))))
            .count();
        cells.push(format!("{kept} of {}", measured.len()));
        if ended {
            let gone: Vec<&J> = measured
                .iter()
                .filter_map(|run| run.get("publisher_exit").filter(|e| truthy(e)))
                .collect();
            let mut how: Vec<String> = gone
                .iter()
                .filter(|e| matches!(e, J::Dict(_)))
                .map(|e| get_text(e, "text", "?"))
                .collect();
            how.sort();
            how.dedup();
            let mut ended_cell = format!("{} of {}", gone.len(), measured.len());
            if !how.is_empty() {
                ended_cell.push_str(&format!(" ({})", how.join(", ")));
            }
            cells.push(ended_cell);
        }
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    for (mode, why) in &skipped {
        lines.push(String::new());
        lines.push(format!("{mode} mode: no run ({why})"));
    }
    lines.push(String::new());
    lines
}

/// What a put answers for a send that failed.
const TX_FAILED: i64 = -100;

const SUMMARY_QUESTIONS: [&str; 4] = [
    "block put max wait ms (S1)",
    "block delivered / sent (S1)",
    "drop ok / tx_failed / delivered (S1)",
    "rel lost / missed reported (S3)",
];

/// How many puts of a stream's run answered `code`, read from its `codes` text; None when the
/// run carries no answers.
fn code_count(stream: Option<&J>, code: i64) -> Option<i64> {
    let codes = stream
        .filter(|s| matches!(s, J::Dict(_)))?
        .get("codes")?
        .as_str()?;
    for part in codes.split(',') {
        let (name, count) = part.split_once(':').unwrap_or((part, ""));
        if name == code.to_string()
            && !count.is_empty()
            && count.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(count.parse().unwrap_or(i64::MAX));
        }
    }
    Some(0)
}

/// Python's `round()` of a float: to the nearest integer, a half to the even one.
fn py_round(x: f64) -> i64 {
    x.round_ties_even() as i64
}

/// The summary's four cells of one mode, from its S1 and S3 runs.
fn summary_cells(s1: &[&J], s3: &[&J]) -> Vec<String> {
    let (n1, n3) = (s1.len(), s3.len());
    let wait: Vec<Num> = values(s1, &["block", "max_us"])
        .into_iter()
        .map(|v| Num::I(py_round(v.f() / 1000.0)))
        .collect();
    let arrived = format!(
        "{} / {}",
        cell(&values(s1, &["block", "delivered"]), n1),
        cell(&values(s1, &["block", "sent"]), n1)
    );
    let failed: Vec<Num> = s1
        .iter()
        .filter_map(|run| code_count(run.get("drop"), TX_FAILED))
        .map(Num::I)
        .collect();
    let diffs: Vec<Num> = s1
        .iter()
        .filter_map(|run| {
            let ok = value(run, &["drop", "ok"])?;
            let delivered = value(run, &["drop", "delivered"])?;
            Some(match (ok, delivered) {
                (Num::I(a), Num::I(b)) => Num::I(a - b),
                (a, b) => Num::F(a.f() - b.f()),
            })
        })
        .collect();
    let verdict = if diffs.is_empty() {
        "-".to_string()
    } else if diffs.iter().all(|d| d.f() == 0.0) {
        "agrees".to_string()
    } else {
        format!("ok - delivered {}", cell(&diffs, n1))
    };
    let answers = format!(
        "{} / {} / {}; {verdict}",
        cell(&values(s1, &["drop", "ok"]), n1),
        cell(&failed, n1),
        cell(&values(s1, &["drop", "delivered"]), n1)
    );
    let redial = format!(
        "{} / {}",
        cell(&values(s3, &["rel", "lost"]), n3),
        cell(&values(s3, &["rel", "missed_reported"]), n3)
    );
    vec![cell(&wait, n1), arrived, answers, redial]
}

/// One row per (row, library), the two modes side by side.
fn summary(runs: &[J]) -> Vec<String> {
    type Modes<'r> = BTreeMap<String, BTreeMap<String, Vec<&'r J>>>;
    let mut groups: Vec<((String, String), Modes)> = Vec::new();
    for run in runs {
        let scenario = run.get("scenario").and_then(J::as_str).unwrap_or("");
        if !(scenario == "S1" || scenario == "S3") || has(run, "error") || has(run, "skipped") {
            continue;
        }
        let key = (row_name(run), get_text(run, "library", "?"));
        let at = match groups.iter().position(|(k, _)| *k == key) {
            Some(at) => at,
            None => {
                groups.push((key, Modes::new()));
                groups.len() - 1
            }
        };
        groups[at]
            .1
            .entry(get_text(run, "mode", "?"))
            .or_default()
            .entry(scenario.to_string())
            .or_default()
            .push(run);
    }
    if groups.is_empty() {
        return Vec::new();
    }
    let mut titles = vec!["row".to_string(), "library".to_string()];
    for mode in MODES {
        titles.extend(SUMMARY_QUESTIONS.iter().map(|q| format!("{mode}: {q}")));
    }
    let mut lines = vec![
        "### Summary".to_string(),
        String::new(),
        "Each cell: the median of the repeats and their range; a drop cell says whether the puts \
         that answered Z_OK are the samples that arrived."
            .to_string(),
        String::new(),
        format!("| {} |", titles.join(" | ")),
        format!("|{}", "---|".repeat(titles.len())),
    ];
    groups.sort_by(|((a, la), _), ((b, lb), _)| (row_key(a), la).cmp(&(row_key(b), lb)));
    let none = Vec::new();
    for ((name, library), modes) in &groups {
        let mut cells = vec![name.clone(), library.clone()];
        for mode in MODES {
            let scenarios = modes.get(mode);
            let of = |s: &str| scenarios.and_then(|m| m.get(s)).unwrap_or(&none);
            cells.extend(summary_cells(of("S1"), of("S3")));
        }
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.push(String::new());
    lines
}

fn render(runs: &[J], meta: &J) -> String {
    let command = match meta.get("command") {
        Some(J::List(items)) => items.iter().map(text).collect::<Vec<_>>().join(" "),
        _ => String::new(),
    };
    let mut lines = vec![
        "## Link policy effects".to_string(),
        String::new(),
        format!("- commit: {}", get_text(meta, "commit", "?")),
        format!("- host: {}", get_text(meta, "host", "?")),
        format!("- command: {command}"),
        format!("- repeats: {}", get_text(meta, "repeats", "?")),
        String::new(),
    ];
    lines.extend(summary(runs));
    for scenario in SCENARIOS {
        lines.extend(table(scenario, runs));
    }
    let errors: Vec<&J> = runs.iter().filter(|run| has(run, "error")).collect();
    if !errors.is_empty() {
        lines.push("### Runs that could not be set up".to_string());
        lines.push(String::new());
        for run in errors {
            let error = run.get("error").unwrap_or(&J::Null);
            let first = if truthy(error) {
                py::splitlines(&text(error))
                    .first()
                    .map_or(String::new(), |l| l.to_string())
            } else {
                String::new()
            };
            lines.push(format!(
                "- {} {} {} #{}: {first}",
                row_name(run),
                get_text(run, "mode", "None"),
                get_text(run, "scenario", "None"),
                get_text(run, "repeat", "None")
            ));
        }
        lines.push(String::new());
    }
    lines.join("\n")
}

/// A value a check compares, with Python's `repr`.
#[derive(Debug, PartialEq)]
enum Py {
    None,
    Bool(bool),
    Num(Num),
    Str(String),
    Strs(Vec<String>),
}

impl Py {
    fn repr(&self) -> String {
        match self {
            Py::None => "None".to_string(),
            Py::Bool(b) => if *b { "True" } else { "False" }.to_string(),
            Py::Num(n) => n.repr(),
            Py::Str(s) => crate::text::py_str(s),
            Py::Strs(items) => crate::text::py_str_list(items),
        }
    }
}

fn s(v: &str) -> Py {
    Py::Str(v.to_string())
}

fn opt(v: Option<&str>) -> Py {
    v.map_or(Py::None, s)
}

fn d(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

fn ints(items: &[(&str, i64)]) -> J {
    d(items.iter().map(|(k, v)| (*k, J::Int(*v))).collect())
}

/// A run of row `row` of `library` in client mode, scenario S3.
fn s3_run(row: &str, library: &str, repeat: i64, fields: Vec<(&str, J)>) -> J {
    let mut run = vec![
        ("row", J::s(row)),
        ("library", J::s(library)),
        ("mode", J::s("client")),
        ("scenario", J::s("S3")),
        ("repeat", J::Int(repeat)),
    ];
    run.extend(fields);
    d(run)
}

fn s1_run(repeat: i64, block: J, drop: J) -> J {
    d(vec![
        ("row", J::s("R0")),
        ("library", J::s("wz")),
        ("mode", J::s("client")),
        ("scenario", J::s("S1")),
        ("repeat", J::Int(repeat)),
        ("block", block),
        ("drop", drop),
    ])
}

fn fixture() -> Vec<J> {
    vec![
        s3_run(
            "R0",
            "wz",
            1,
            vec![
                (
                    "block",
                    ints(&[
                        ("ok", 100),
                        ("delivered", 100),
                        ("lost", 0),
                        ("p50_us", 5),
                        ("p99_us", 50),
                        ("max_us", 900),
                    ]),
                ),
                ("session_kept", J::Bool(true)),
                ("reconnect_ms", J::Int(1200)),
            ],
        ),
        s3_run(
            "R0",
            "wz",
            2,
            vec![
                (
                    "block",
                    ints(&[
                        ("ok", 120),
                        ("delivered", 110),
                        ("lost", 10),
                        ("p50_us", 7),
                        ("p99_us", 70),
                        ("max_us", 1100),
                    ]),
                ),
                ("session_kept", J::Bool(false)),
                ("reconnect_ms", J::Null),
            ],
        ),
        s3_run("R0", "wz", 3, vec![("error", J::s("no match within 10 s"))]),
        s3_run(
            "R0",
            "zenoh-pico",
            1,
            vec![
                ("block", ints(&[("ok", 90)])),
                ("session_kept", J::Bool(true)),
                ("reconnect_ms", J::Int(800)),
            ],
        ),
        d(vec![
            ("row", J::s("R0")),
            ("library", J::s("wz")),
            ("mode", J::s("peer")),
            ("scenario", J::s("S4")),
            ("repeat", J::Int(1)),
            ("skipped", J::s("only a peer")),
        ]),
    ]
}

/// Every check of the script's selftest: its name, what was got and what was wanted.
fn checks() -> Vec<(&'static str, Py, Py)> {
    let n = |v: &[i64]| -> Vec<Num> { v.iter().map(|i| Num::I(*i)).collect() };
    let mut out = vec![
        (
            "odd median",
            Py::Num(median(&n(&[3, 1, 2]))),
            Py::Num(Num::I(2)),
        ),
        (
            "even median",
            Py::Num(median(&n(&[1, 2, 3, 4]))),
            Py::Num(Num::F(2.5)),
        ),
        (
            "cell with a range",
            s(&cell(&n(&[10, 30, 20]), 3)),
            s("20 (10-30)"),
        ),
        ("cell of one value", s(&cell(&n(&[7, 7]), 2)), s("7")),
        ("cell of a half", s(&cell(&n(&[1, 2]), 2)), s("1.5 (1-2)")),
        ("cell of no value", s(&cell(&[], 3)), s("-")),
        (
            "cell with a run missing",
            s(&cell(&n(&[4, 6]), 3)),
            s("5 (4-6) [2 of 3]"),
        ),
    ];
    let as_py = |v: Option<Num>| v.map_or(Py::None, Py::Num);
    out.push((
        "a bool is not a number",
        as_py(value(
            &d(vec![("session_kept", J::Bool(true))]),
            &["session_kept"],
        )),
        Py::None,
    ));
    out.push((
        "a missing path",
        as_py(value(&d(vec![("block", J::Null)]), &["block", "ok"])),
        Py::None,
    ));
    let fixture = fixture();
    let lines = table("S3", &fixture);
    let first_cell = |line: &str| line.split(" | ").next().unwrap_or("").to_string();
    let by_row: BTreeMap<String, String> = lines
        .iter()
        .filter(|l| l.starts_with("| R") || l.starts_with("| P"))
        .map(|l| {
            (
                first_cell(l).trim_start_matches(['|', ' ']).to_string(),
                l.clone(),
            )
        })
        .collect();
    out.push((
        "rows in order",
        Py::Strs(
            lines
                .iter()
                .filter(|l| l.starts_with("| "))
                .skip(1)
                .map(|l| first_cell(l))
                .collect(),
        ),
        Py::Strs(vec!["| P".to_string(), "| R0".to_string()]),
    ));
    let row = |name: &str| -> Vec<String> {
        by_row
            .get(name)
            .map_or("", String::as_str)
            .split(" | ")
            .map(str::to_string)
            .collect()
    };
    let wz = row("R0");
    let at = |cells: &[String], i: usize| opt(cells.get(i).map(String::as_str));
    out.push(("runs and errors", at(&wz, 2), s("2 (1 error)")));
    out.push(("block ok median and range", at(&wz, 3), s("110 (100-120)")));
    out.push(("block lost", at(&wz, 5), s("5 (0-10)")));
    out.push(("a stream with no drop", at(&wz, 6), s("-")));
    out.push((
        "reconnect missing in one run",
        at(&wz, 12),
        s("1200 [1 of 2]"),
    ));
    out.push((
        "session kept",
        opt(wz.last().map(|c| c.trim_end_matches([' ', '|']))),
        s("1 of 2"),
    ));
    let pico = row("P");
    out.push(("control's block ok", at(&pico, 3), s("90")));
    let s4 = table("S4", &fixture);
    out.push((
        "a skipped scenario names its reason",
        if s4.len() > 1 {
            s(&s4[s4.len() - 2])
        } else {
            Py::None
        },
        s("peer mode: no run (only a peer)"),
    ));
    out.push((
        "a scenario with no run prints nothing",
        Py::Strs(table("S0", &fixture)),
        Py::Strs(Vec::new()),
    ));
    out.push((
        "no publisher-ended column when every publisher ran to the end",
        Py::Bool(lines.join("\n").contains("publisher ended")),
        Py::Bool(false),
    ));
    let mut with_ended = fixture.clone();
    with_ended.push(s3_run(
        "R1",
        "wz",
        1,
        vec![
            ("block", ints(&[("delivered", 40)])),
            ("session_kept", J::Bool(false)),
            (
                "publisher_exit",
                d(vec![
                    ("code", J::Null),
                    ("signal", J::Int(13)),
                    ("text", J::s("signal: 13 (SIGPIPE)")),
                ]),
            ),
        ],
    ));
    let ended = table("S3", &with_ended);
    let r1: Vec<String> = ended
        .iter()
        .find(|l| l.starts_with("| R1"))
        .map_or("", String::as_str)
        .split(" | ")
        .map(str::to_string)
        .collect();
    out.push((
        "a publisher that ended is counted with how",
        opt(r1.last().map(|c| c.trim_end_matches([' ', '|']))),
        s("1 of 1 (signal: 13 (SIGPIPE))"),
    ));
    out.push((
        "the run whose publisher ended keeps what was delivered",
        at(&r1, 4),
        s("40"),
    ));
    let summarised = vec![
        s1_run(
            1,
            ints(&[("max_us", 1_500_000), ("delivered", 900), ("sent", 1000)]),
            d(vec![
                ("ok", J::Int(100)),
                ("codes", J::s("-100:20")),
                ("delivered", J::Int(100)),
            ]),
        ),
        s1_run(
            2,
            ints(&[("max_us", 2_500_000), ("delivered", 1000), ("sent", 1000)]),
            d(vec![
                ("ok", J::Int(90)),
                ("codes", J::s("-100:30,-73:1")),
                ("delivered", J::Int(85)),
            ]),
        ),
        d(vec![
            ("row", J::s("R0")),
            ("library", J::s("wz")),
            ("mode", J::s("client")),
            ("scenario", J::s("S3")),
            ("repeat", J::Int(1)),
            ("rel", ints(&[("lost", 12), ("missed_reported", 12)])),
        ]),
        d(vec![
            ("row", J::s("R0")),
            ("library", J::s("wz")),
            ("mode", J::s("client")),
            ("scenario", J::s("S3")),
            ("repeat", J::Int(2)),
            ("error", J::s("no match within 10 s")),
        ]),
    ];
    let rows: Vec<String> = summary(&summarised)
        .into_iter()
        .filter(|l| l.starts_with("| R0"))
        .collect();
    out.push((
        "one summary row a (row, library)",
        Py::Num(Num::I(rows.len() as i64)),
        Py::Num(Num::I(1)),
    ));
    let got: Vec<String> = rows
        .first()
        .map(|r| {
            r.trim_matches(['|', ' '])
                .split(" | ")
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let want = [
        "R0",
        "wz",
        "2000 (1500-2500)",
        "950 (900-1000) / 1000",
        "95 (90-100) / 25 (20-30) / 92.5 (85-100); ok - delivered 2.5 (0-5)",
        "12 / 12",
        "-",
        "- / -",
        "- / - / -; -",
        "- / -",
    ];
    out.push((
        "summary row",
        Py::Strs(got),
        Py::Strs(want.iter().map(|w| w.to_string()).collect()),
    ));
    let agree = s1_run(
        1,
        d(Vec::new()),
        d(vec![
            ("ok", J::Int(4)),
            ("codes", J::s("")),
            ("delivered", J::Int(4)),
        ]),
    );
    out.push((
        "answers that match what arrived agree",
        s(&summary_cells(&[&agree], &[])[2]),
        s("4 / 0 / 4; agrees"),
    ));
    out.push((
        "no tx_failed count without the run's answers",
        code_count(Some(&d(vec![("codes", J::Null)])), TX_FAILED)
            .map_or(Py::None, |c| Py::Num(Num::I(c))),
        Py::None,
    ));
    let meta = d(vec![
        ("commit", J::s("abc")),
        ("host", J::s("h")),
        ("command", J::strs(["x", "--rows", "R0"])),
        ("repeats", J::Int(3)),
    ]);
    out.push((
        "the error is listed",
        Py::Bool(render(&fixture, &meta).contains("- R0 client S3 #3: no match within 10 s")),
        Py::Bool(true),
    ));
    out
}

fn selftest() -> Report {
    let mut report = Report::default();
    for (name, got, want) in checks() {
        if got != want {
            report.code = 1;
            report.err(format!(
                "link-policy-table selftest FAIL: {name}: got {}, want {}",
                got.repr(),
                want.repr()
            ));
        }
    }
    if report.code == 0 {
        report.out("link-policy-table selftest: ok");
    }
    report
}

const CLI: Cli = Cli::new(&[
    Arg::optional(&[], "out", None)
        .help("the directory measure-link-policies.sh wrote runs.jsonl and meta.json to"),
    Arg::flag(&["--selftest"], "selftest"),
])
.description(
    "R4800 (debt-congestion-reliability-policies-unmeasured) -- the table of the link policy",
);

/// The directory a measurement wrote, read from the disk.
const RESULTS: &str = "the results directory the command line names";

/// `Path(out) / name` as Python writes it: empty and `.` segments dropped, so a trailing or
/// doubled slash with them.
fn joined(out: &str, name: &str) -> String {
    let mut segments: Vec<&str> = out
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    segments.push(name);
    let path = segments.join("/");
    if out.starts_with('/') {
        format!("/{path}")
    } else {
        path
    }
}

/// A JSON document of the measurement, or why it is not one.
fn document(bytes: &[u8]) -> Result<J, String> {
    py::json_loads(bytes).map(|value| J::from_serde(&value))
}

/// The tables of the measurement in `out`: its `runs.jsonl`, one run a line, and the
/// `meta.json` beside it, which may be absent.
fn results(cx: &Context, out: &str) -> Report {
    let given = cx.tracer().outside(RESULTS);
    let runs_path = joined(out, "runs.jsonl");
    let meta_path = joined(out, "meta.json");
    if !given.is_file(&runs_path) {
        let mut report = Report {
            code: 2,
            ..Report::default()
        };
        report.err(format!("link-policy-table: {runs_path} does not exist"));
        return report;
    }
    let meta = if given.is_file(&meta_path) {
        let parsed = given
            .read(&meta_path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| document(&bytes));
        match parsed {
            Ok(meta) => meta,
            Err(e) => {
                return Report::refused(format!("link-policy-table: {meta_path} is not JSON ({e})"))
            }
        }
    } else {
        J::Dict(Vec::new())
    };
    let text = match given.read(&runs_path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(e) => {
                return Report::refused(format!(
                    "link-policy-table: {runs_path} is not UTF-8 ({e})"
                ))
            }
        },
        Err(e) => return Report::refused(format!("link-policy-table: {runs_path}: {e}")),
    };
    let mut runs = Vec::new();
    for (number, line) in py::splitlines(&text).iter().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        match document(line.as_bytes()) {
            Ok(run) => runs.push(run),
            Err(e) => {
                return Report::refused(format!(
                    "link-policy-table: {runs_path}:{} is not JSON ({e})",
                    number + 1
                ))
            }
        }
    }
    let mut report = Report::default();
    report.out(render(&runs, &meta));
    report
}

/// The gate.
pub struct LinkPolicyTable;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LinkPolicyTable;

impl Gate for LinkPolicyTable {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify link_policy_table")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script's only run on the tree is its selftest.
    fn check(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, _cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        if args.value("out").is_none() {
            return CLI
                .error(prog, "name the results directory, or --selftest")
                .into();
        }
        results(cx, args.value("out").unwrap_or_default())
    }

    fn cli(&self) -> Cli {
        CLI
    }

    /// The table a measurement's script prints from the directory it wrote.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        lane_file(scratch, "meta.json", "{\"commit\": \"c\", \"repeats\": 1}");
        lane_file(
            scratch,
            "runs.jsonl",
            "{\"row\": \"R0\", \"library\": \"wz\", \"mode\": \"client\", \"scenario\": \"S0\", \
             \"repeat\": 1}\n",
        );
        vec![LaneRun::of(&[&scratch.display().to_string()])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "link_policy_table");
    }

    fn holds(prefix: &str) {
        let all = checks();
        let picked: Vec<_> = all
            .iter()
            .filter(|(name, _, _)| name.starts_with(prefix))
            .collect();
        assert!(!picked.is_empty(), "no check named {prefix}");
        for (name, got, want) in picked {
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn link_policy_table_takes_medians_and_ranges() {
        holds("odd median");
        holds("even median");
        holds("cell ");
    }

    #[test]
    fn link_policy_table_reads_only_numbers() {
        holds("a bool is not a number");
        holds("a missing path");
    }

    #[test]
    fn link_policy_table_lays_out_a_scenario() {
        holds("rows in order");
        holds("runs and errors");
        holds("block ok median and range");
        holds("block lost");
        holds("a stream with no drop");
        holds("reconnect missing in one run");
        holds("session kept");
        holds("control's block ok");
    }

    #[test]
    fn link_policy_table_names_skips_and_ended_publishers() {
        holds("a skipped scenario names its reason");
        holds("a scenario with no run prints nothing");
        holds("no publisher-ended column");
        holds("a publisher that ended is counted with how");
        holds("the run whose publisher ended keeps what was delivered");
    }

    #[test]
    fn link_policy_table_summarises_the_four_questions() {
        holds("one summary row a (row, library)");
        holds("summary row");
        holds("answers that match what arrived agree");
        holds("no tx_failed count without the run's answers");
    }

    #[test]
    fn link_policy_table_lists_the_runs_that_failed() {
        holds("the error is listed");
    }

    #[test]
    fn link_policy_table_selftest_and_argv() {
        assert_eq!(checks().len(), 27);
        assert_eq!(selftest().stdout, "link-policy-table selftest: ok\n");
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let run = |args: &[&str]| {
            let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            GATE.main(&cx, &argv)
        };
        let none = run(&[]);
        assert_eq!(
            (none.code, none.stderr.as_str()),
            (
                2,
                "usage: wz-verify link_policy_table [-h] [--selftest] [out]\nwz-verify \
                 link_policy_table: error: name the results directory, or --selftest\n"
            )
        );
        assert_eq!(run(&["--self"]).code, 0);
        assert_eq!(run(&["out", "--selftest"]).code, 0);
        assert!(run(&["a", "b"])
            .stderr
            .ends_with("error: unrecognized arguments: b\n"));
        assert!(Num::F(2.0).repr() == "2.0" && number(Num::F(92.5)) == "92.5");
    }

    fn results_of(files: &[(&str, &str)]) -> (Report, String) {
        let scratch = wz_corpus::scratch::TempDir::new("link-policy-table-").unwrap();
        let dir = scratch.path.join("out");
        std::fs::create_dir_all(&dir).unwrap();
        for (name, text) in files {
            std::fs::write(dir.join(name), text).unwrap();
        }
        let out = dir.to_string_lossy().into_owned();
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        (GATE.main(&cx, std::slice::from_ref(&out)), out)
    }

    #[test]
    fn link_policy_table_renders_the_runs_and_meta_a_directory_holds() {
        let runs = "{\"row\": \"R0\", \"library\": \"wz\", \"mode\": \"client\", \
                    \"scenario\": \"S3\", \"repeat\": 1, \"error\": \"no match\"}\n\n";
        let meta = "{\"commit\": \"abc\", \"host\": \"h\", \"command\": [\"x\", \"--rows\"], \
                    \"repeats\": 1}";
        let (report, _) = results_of(&[("runs.jsonl", runs), ("meta.json", meta)]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        let run = document(runs.lines().next().unwrap().as_bytes()).unwrap();
        let meta = document(meta.as_bytes()).unwrap();
        assert_eq!(report.stdout, format!("{}\n", render(&[run], &meta)));
        assert!(report
            .stdout
            .contains("- commit: abc\n- host: h\n- command: x --rows\n"));
        assert!(report.stdout.contains("- R0 client S3 #1: no match"));
    }

    #[test]
    fn link_policy_table_reads_a_directory_without_meta_as_unknown() {
        let (report, _) = results_of(&[("runs.jsonl", "")]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report
            .stdout
            .contains("- commit: ?\n- host: ?\n- command: \n- repeats: ?\n"));
    }

    #[test]
    fn link_policy_table_refuses_a_directory_without_runs_or_with_a_bad_line() {
        let (missing, out) = results_of(&[("meta.json", "{}")]);
        assert_eq!(
            (missing.code, missing.stderr),
            (
                2,
                format!("link-policy-table: {out}/runs.jsonl does not exist\n")
            )
        );
        let (bad, out) = results_of(&[("runs.jsonl", "{}\nnot json\n")]);
        assert_eq!(bad.code, 1);
        assert!(
            bad.stderr.starts_with(&format!(
                "link-policy-table: {out}/runs.jsonl:2 is not JSON ("
            )),
            "{}",
            bad.stderr
        );
        let (bad_meta, out) = results_of(&[("runs.jsonl", ""), ("meta.json", "[")]);
        assert_eq!(bad_meta.code, 1);
        assert!(bad_meta
            .stderr
            .starts_with(&format!("link-policy-table: {out}/meta.json is not JSON (")));
    }

    #[test]
    fn link_policy_table_joins_a_name_as_a_python_path() {
        assert_eq!(joined("/a/b/", "runs.jsonl"), "/a/b/runs.jsonl");
        assert_eq!(joined("a//./b", "runs.jsonl"), "a/b/runs.jsonl");
        assert_eq!(joined("", "meta.json"), "meta.json");
        assert_eq!(joined(".", "meta.json"), "meta.json");
        assert_eq!(joined("/", "meta.json"), "/meta.json");
    }
}
