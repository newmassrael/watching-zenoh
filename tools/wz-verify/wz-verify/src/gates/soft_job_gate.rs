// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `soft-job gate`: every soft site of a workflow (`continue-on-error`, or a step that turns its
//! command's failure into a warning) is declared in `deploy/soft_jobs.json` with a promise and an
//! expiry, and keeps it.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate's check as `scripts/wz-verify.sh
//! soft_job_gate`, in place of its script. The script stays for `--hosted` and `--hosted-last`,
//! which ask GitHub, and for its selftest.
//!
//! The port of `scripts/lib/soft_job_gate.py` in its pure modes: `--check [--today YYYY-MM-DD]`
//! and `--selftest`, whose hosted arms drive the hosted reading over fixtures. `--hosted` and
//! `--hosted-last` ask GitHub's API through `gh`; they stay with the script, and the port refuses
//! them with exit 2.
//!
//! `--check` also fails a workflow file larger than `WORKFLOW_SIZE_CEILING` (OVERSIZE): GitHub
//! starts no run of a workflow file over 500 KB, so every verdict of its jobs is lost at once. The
//! script's docstring carries the citation and the measurement.
//!
//! And it fails the workflows a push to main starts when they can hold more than
//! `PUSH_JOB_CEILING` runners at once (PUSH_JOBS: the width of the order `needs` puts on their
//! jobs, a matrix row a job) or when the longest `needs` chain of their jobs by
//! `timeout-minutes` passes `PUSH_MINUTES_CEILING` (PUSH_TIME): a push that asks for more
//! runners than it gets queues for hours, and every landing behind it is replaced unjudged. The
//! script's docstring carries the owner's decision and the run that measured it.
//!
//! Deliberate differences:
//!
//! 1. The workflows and the declaration file are read from the corpus (README, case 12); Python
//!    reads the working tree. A workflow that is not UTF-8 is read with its invalid bytes
//!    replaced; Python dies on it.
//! 2. `--check` with no `--today` judges the expiry against today in UTC; Python's `date.today()`
//!    is the machine's local date, so the two disagree in the hours the zones are a day apart.
//!    `--today` removes the difference.
//! 3. The text of an error the YAML reader or the JSON reader gives (a workflow that is not YAML,
//!    a declaration file that is not JSON) is the Rust reader's, not PyYAML's or `json`'s. The
//!    declaration file is read as `json.loads` reads bytes, so a BOM before it is no error.
//! 4. A job key the YAML reads as no string (`1:`) is its `str()` here; Python keeps the value,
//!    which no declaration's `job` string equals. A matrix value is compared as Python compares
//!    it (`1 == 1.0 == True`); an `exclude` or `include` that is a number makes the job's names
//!    unrenderable here, and `steps` that is a number reads as no steps, where Python dies on
//!    either.
//! 5. A number of the declaration file that is no integer is held as its text, so its `repr` in
//!    a FIELD message is quoted (`'1.5'` where Python writes `1.5`).
//! 6. A failed selftest arm prints Rust's rendering of what it read on its `read:` line.
//! 7. A run id or count of `--hosted` or `--hosted-last` is held to ASCII digits; one with another
//!    script's digit, which Python's `isdigit` takes, is a usage error here.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py::{self, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{self, Y};
use wz_corpus::Tracer;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".github/workflows", "deploy/soft_jobs.json"],
    env: &[],
    outside: &["the clock"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const WORKFLOWS_DIR: &str = ".github/workflows";
const DECLARATIONS: &str = "deploy/soft_jobs.json";

const MAX_TERM_DAYS: i64 = 90;
/// GitHub's 500 KB per workflow file, in the bytes a run of ci.yml measured it at.
const WORKFLOW_SIZE_LIMIT: usize = 512_000;
/// The largest workflow file OVERSIZE passes: about 30 KB, a few jobs, under the limit.
const WORKFLOW_SIZE_CEILING: usize = 480_000;
/// The most runners one push to main may hold at once (the owner's decision the script cites).
const PUSH_JOB_CEILING: usize = 6;
/// The most minutes the longest `needs` chain of a push's jobs may take, by the same decision.
const PUSH_MINUTES_CEILING: i64 = 60;
/// GitHub's `timeout-minutes` of a job that declares none.
const DEFAULT_JOB_MINUTES: i64 = 360;
/// How a job's `if` names its run in a workflow a push starts that has a night (a dispatch with
/// the `night` input), in the words `lanes_gate.py` (CADENCE) holds it to: a push job, a
/// push-only job, a job of the night.
const PUSH_RUN: &str = "(github.event_name != 'workflow_dispatch' || !inputs.night)";
const PUSH_ONLY: &str = "github.event_name == 'push'";
const NIGHTLY_RUN: &str = "(github.event_name == 'workflow_dispatch' && inputs.night)";
const SOON_DAYS: i64 = 14;
const MIN_PROSE: usize = 20;

const EXIT_OK: u8 = 0;
const EXIT_FAIL: u8 = 1;
const EXIT_USAGE: u8 = 2;
const EXIT_NOT_MEASURED: u8 = 3;

const KIND_COE: &str = "continue-on-error";
const KIND_SWALLOW: &str = "warning-swallow";
const KINDS: [&str; 2] = [KIND_COE, KIND_SWALLOW];

const REQUIRED: [(&str, &str); 10] = [
    ("workflow", "str"),
    ("job", "str"),
    ("step", "str-or-null"),
    ("kind", "str"),
    ("why_soft", "prose"),
    ("gate_when", "prose"),
    ("promote_after_green", "int>=1"),
    ("allowed_consecutive_red", "int>=0"),
    ("declared", "date"),
    ("expires", "date"),
];
const OPTIONAL: [&str; 3] = ["observe_only", "note", "renewals"];
const RENEWAL_KEYS: [&str; 3] = ["on", "until", "why"];

const GREEN: &str = "G";
const RED: &str = "R";
const NOT_RUN: &str = "-";
const UNREAD: &str = "?";

/// The text reader marks a soft step that has no name with this.
const NAMELESS_STEP: &str = "";

const GROUP_RUN: &str = "##[group]Run ";
const SECTION_ENDS: [&str; 3] = [
    "Post job cleanup.",
    "Evaluate and set job outputs",
    "Cleaning up orphan processes",
];
const FRAME_STEPS: [&str; 2] = ["Set up job", "Complete job"];

/// `hosted_cancelled_kind.JOB_PASS` and `JOB_FAIL`.
const JOB_PASS: [&str; 3] = ["success", "skipped", "neutral"];
const JOB_FAIL: [&str; 3] = ["failure", "timed_out", "startup_failure"];

fn re(pattern: &str) -> Re {
    Re::new(pattern, pyre::NONE)
}

static SWALLOW: LazyLock<Re> = LazyLock::new(|| re(r#"\|\|\s*echo\s+["']?::warning"#));
static COE_LINE: LazyLock<Re> =
    LazyLock::new(|| re(r"^(\s*)(?:-\s+)?continue-on-error:\s*(.*?)\s*(?:#.*)?$"));
static JOB_KEY: LazyLock<Re> = LazyLock::new(|| re(r"^  ([A-Za-z_][A-Za-z0-9_-]*):\s*(?:#.*)?$"));
static ITEM: LazyLock<Re> = LazyLock::new(|| re(r"^(\s*)-(?:\s|$)"));
static ITEM_NAME: LazyLock<Re> = LazyLock::new(|| re(r"^\s*-\s+name:\s*(.*)$"));
static NAME_LINE: LazyLock<Re> = LazyLock::new(|| re(r"^\s*name:\s*(.*)$"));
static JOBS_LINE: LazyLock<Re> = LazyLock::new(|| re(r"^jobs:\s*(?:#.*)?$"));
static MATRIX_EXPR: LazyLock<Re> =
    LazyLock::new(|| re(r"\$\{\{\s*matrix\.([A-Za-z0-9_-]+)\s*\}\}"));
static ANY_EXPR: LazyLock<Re> = LazyLock::new(|| re(r"\$\{\{.*?\}\}"));
static DATE: LazyLock<Re> = LazyLock::new(|| re(r"^\d{4}-\d{2}-\d{2}$"));
static LOG_STAMP: LazyLock<Re> =
    LazyLock::new(|| re(r"^﻿?\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?Z ?"));
static TRAILING_COMMENT: LazyLock<Re> = LazyLock::new(|| re(r"\s+#.*$"));

// ---------------------------------------------------------------------------------------------
// Dates, as days from the epoch.

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// A date of days from the epoch, as `date.isoformat` writes it.
fn iso(days: i64) -> String {
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// `date.fromisoformat` of `YYYY-MM-DD`.
fn from_iso(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<i64> {
        text.get(r)
            .filter(|s| s.bytes().all(|c| c.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
    };
    let (y, m, d) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let last = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return None,
    };
    if y < 1 || d < 1 || d > last {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

/// `_date`: an ISO date written as one, or none.
fn date_str(text: &str) -> Option<i64> {
    DATE.match_(text)?;
    from_iso(text)
}

fn date_of(value: Option<&J>) -> Option<i64> {
    match value {
        Some(J::Str(s)) => date_str(s),
        _ => None,
    }
}

/// Today, in UTC, as days from the epoch, read from the clock through `tracer`.
fn today_utc(tracer: &Tracer) -> i64 {
    let secs = tracer
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    i64::try_from(secs / 86_400).unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Python values.

/// `repr(v)` of a value of the declaration file, `None` for one that is not there.
fn repr_j(value: Option<&J>) -> String {
    match value {
        None => "None".to_string(),
        Some(v) => py::py_repr(v),
    }
}

/// `repr` of an optional string.
fn repr_opt(value: Option<&str>) -> String {
    value.map_or_else(|| "None".to_string(), py::py_repr_str)
}

/// A YAML value as a number Python compares by value, if it is one.
fn number(value: &Y) -> Option<f64> {
    match value {
        Y::Bool(b) => Some(f64::from(u8::from(*b))),
        Y::Int(s) | Y::Float(s) => s.parse().ok(),
        _ => None,
    }
}

/// `a == b` of two YAML values, as Python compares them.
fn py_eq(a: &Y, b: &Y) -> bool {
    if let (Some(x), Some(y)) = (number(a), number(b)) {
        return x == y;
    }
    match (a, b) {
        (Y::List(x), Y::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| py_eq(p, q)),
        (Y::Map(x), Y::Map(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| lookup(y, k).is_some_and(|w| py_eq(v, w)))
        }
        _ => a == b,
    }
}

/// `d.get(key)` of a mapping's items, keys compared as Python compares them.
fn lookup<'y>(items: &'y [(Y, Y)], key: &Y) -> Option<&'y Y> {
    items.iter().find(|(k, _)| py_eq(k, key)).map(|(_, v)| v)
}

/// `value or []` iterated, keeping the items that are mappings: a truthy value that is no list
/// iterates its keys or characters, none of which is a mapping.
fn mapping_items(value: Option<&Y>) -> Vec<&Y> {
    match value {
        Some(Y::List(list)) => list.iter().filter(|v| matches!(v, Y::Map(_))).collect(),
        _ => Vec::new(),
    }
}

fn str_of(value: Option<&Y>) -> Option<&str> {
    value.and_then(Y::as_str)
}

// ---------------------------------------------------------------------------------------------
// Reading the workflows.

/// A soft site.
#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub workflow: String,
    pub job: String,
    pub step: Option<String>,
    pub kind: &'static str,
    pub line: usize,
    pub instances: Option<Vec<String>>,
    pub anchor: Option<String>,
}

/// A site's key, and a declaration's: workflow, job, step and kind, each a string or none.
pub type Key = [Option<String>; 4];

impl Site {
    pub fn key(&self) -> Key {
        [
            Some(self.workflow.clone()),
            Some(self.job.clone()),
            self.step.clone(),
            Some(self.kind.to_string()),
        ]
    }

    pub fn label(&self) -> String {
        let place = if self.line > 0 {
            format!("{}:{}", self.workflow, self.line)
        } else {
            self.workflow.clone()
        };
        let what = match &self.step {
            Some(step) => format!("job {} / step {}", self.job, py::py_repr_str(step)),
            None => format!("job {}", self.job),
        };
        format!("{place} {what} ({})", self.kind)
    }
}

/// `repr` of a key, as Python writes the tuple.
fn key_repr(key: &[Option<String>]) -> String {
    let parts: Vec<String> = key.iter().map(|k| repr_opt(k.as_deref())).collect();
    format!("({})", parts.join(", "))
}

#[derive(Debug, Default)]
pub struct Scan {
    pub sites: Vec<(Key, Site)>,
    pub problems: Vec<String>,
    pub workflows: usize,
}

impl Scan {
    fn site(&self, key: &Key) -> Option<&Site> {
        self.sites.iter().find(|(k, _)| k == key).map(|(_, s)| s)
    }
}

/// `_is_soft` of a text.
fn soft_text(value: &str) -> bool {
    let low = py::strip(value).to_lowercase();
    !(low.is_empty() || low == "false")
}

/// `_is_soft` of a YAML value.
fn soft_value(value: Option<&Y>) -> bool {
    match value {
        None | Some(Y::Null) | Some(Y::Bool(false)) => false,
        Some(Y::Str(s)) => soft_text(s),
        Some(_) => true,
    }
}

/// `_unquote`.
fn unquote(raw: &str) -> String {
    let s = py::strip(raw);
    let inner = |quote: char| s.strip_prefix(quote).and_then(|t| t.strip_suffix(quote));
    if let Some(inner) = inner('\'') {
        return inner.replace("''", "'");
    }
    if let Some(inner) = inner('"') {
        return match py::json_loads(s.as_bytes()) {
            Ok(serde_json::Value::String(text)) => text,
            _ => inner.to_string(),
        };
    }
    TRAILING_COMMENT.sub_str(s, "")
}

/// `_indent`: the line's leading spaces.
fn indent(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ').count()
}

/// `_meaningful`.
fn meaningful(line: &str) -> bool {
    let stripped = py::strip(line);
    !stripped.is_empty() && !stripped.starts_with('#')
}

/// One soft line the text reader found: job, step (none at job level), kind and line.
pub type TextSite = (Option<String>, Option<String>, &'static str, usize);

/// `text_sites`: the soft lines of the text, and the problems of placing them.
pub fn text_sites(rel: &str, text: &str) -> (Vec<TextSite>, Vec<String>) {
    let lines = py::splitlines(text);
    let mut in_jobs = Vec::with_capacity(lines.len());
    let mut inside = false;
    for line in &lines {
        if JOBS_LINE.match_(line).is_some() {
            inside = true;
        } else if !(line.is_empty() || line.starts_with(' ') || line.starts_with('#')) {
            inside = false;
        }
        in_jobs.push(inside);
    }
    let job_of = |i: usize| -> Option<String> {
        (0..=i).rev().find_map(|j| {
            JOB_KEY
                .match_(lines[j])
                .filter(|_| in_jobs[j])
                .map(|m| m.g(1).to_string())
        })
    };
    let step_name = |start: usize| -> String {
        if let Some(m) = ITEM_NAME.match_(lines[start]) {
            return unquote(m.g(1));
        }
        let base = indent(lines[start]);
        for line in &lines[start + 1..] {
            if !meaningful(line) {
                continue;
            }
            if indent(line) <= base {
                break;
            }
            if let Some(m) = NAME_LINE.match_(line) {
                if indent(line) == base + 2 {
                    return unquote(m.g(1));
                }
            }
        }
        NAMELESS_STEP.to_string()
    };
    enum Owner {
        Step(usize),
        Job(String),
    }
    let owner = |i: usize, through: bool| -> Option<Owner> {
        if ITEM.match_(lines[i]).is_some() {
            return Some(Owner::Step(i));
        }
        let mut threshold = indent(lines[i]);
        for j in (0..i).rev() {
            if !meaningful(lines[j]) || indent(lines[j]) >= threshold {
                continue;
            }
            if ITEM.match_(lines[j]).is_some() {
                return Some(Owner::Step(j));
            }
            if let Some(m) = JOB_KEY.match_(lines[j]) {
                if in_jobs[j] {
                    return Some(Owner::Job(m.g(1).to_string()));
                }
            }
            if !through {
                return None;
            }
            threshold = indent(lines[j]);
        }
        None
    };
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if !in_jobs[i] || py::lstrip(line).starts_with('#') {
            continue;
        }
        let mut hits = Vec::new();
        if let Some(m) = COE_LINE.match_(line) {
            if soft_text(&unquote(m.g(2))) {
                hits.push((KIND_COE, false));
            }
        }
        if SWALLOW.is_match(line) {
            hits.push((KIND_SWALLOW, true));
        }
        for (kind, through) in hits {
            match owner(i, through) {
                Some(Owner::Job(job)) if kind != KIND_SWALLOW => {
                    found.push((Some(job), None, kind, i + 1));
                }
                Some(Owner::Step(start)) => {
                    found.push((job_of(start), Some(step_name(start)), kind, i + 1));
                }
                _ => problems.push(format!(
                    "READERS {rel}:{}: a {kind} line the text reader cannot place on a job or a \
                     step, so the YAML parse may not see it either",
                    i + 1
                )),
            }
        }
    }
    (found, problems)
}

/// `itertools.product` of the axes' values, as rows of `(axis, value)`.
fn product(axes: &[(&Y, &[Y])]) -> Vec<Vec<(Y, Y)>> {
    let mut rows: Vec<Vec<(Y, Y)>> = vec![Vec::new()];
    for (axis, values) in axes {
        let mut next = Vec::new();
        for row in &rows {
            for value in values.iter() {
                let mut grown = row.clone();
                grown.push(((*axis).clone(), value.clone()));
                next.push(grown);
            }
        }
        rows = next;
    }
    rows
}

/// `matrix_rows`: the rows of the job's matrix as GitHub expands them, each its `(key, value)`
/// pairs: one empty row for a job with no matrix, none for a matrix this reader cannot expand.
pub fn matrix_rows(job: &Y) -> Option<Vec<Vec<(Y, Y)>>> {
    let strategy = job.get("strategy");
    let matrix = match strategy {
        Some(Y::Map(_)) => strategy.and_then(|s| s.get("matrix")),
        _ => None,
    }
    .filter(|m| !matches!(m, Y::Null));
    let mut combos: Vec<Vec<(Y, Y)>> = vec![Vec::new()];
    if let Some(matrix) = matrix {
        let Y::Map(entries) = matrix else {
            return None;
        };
        let reserved = |k: &Y| matches!(k, Y::Str(s) if s == "include" || s == "exclude");
        let mut axes: Vec<(&Y, &[Y])> = Vec::new();
        for (k, v) in entries {
            if reserved(k) {
                continue;
            }
            let Y::List(values) = v else {
                return None;
            };
            match axes.iter_mut().find(|(a, _)| py_eq(a, k)) {
                Some(slot) => slot.1 = values,
                None => axes.push((k, values)),
            }
        }
        combos = if axes.is_empty() {
            Vec::new()
        } else {
            product(&axes)
        };
        let is_axis = |k: &Y| axes.iter().any(|(a, _)| py_eq(a, k));
        for exc in iterate(matrix.get("exclude"))? {
            let Y::Map(exc) = exc else {
                return None;
            };
            combos.retain(|c| {
                !exc.iter()
                    .all(|(k, v)| py_eq(lookup(c, k).unwrap_or(&Y::Null), v))
            });
        }
        let base = combos.len();
        for inc in iterate(matrix.get("include"))? {
            let Y::Map(inc) = inc else {
                return None;
            };
            let mut matched = false;
            for c in combos.iter_mut().take(base) {
                let fits = inc
                    .iter()
                    .filter(|(k, _)| is_axis(k))
                    .all(|(k, v)| py_eq(lookup(c, k).unwrap_or(&Y::Null), v));
                if fits {
                    for (k, v) in inc.iter().filter(|(k, _)| !is_axis(k)) {
                        match c.iter_mut().find(|(ck, _)| py_eq(ck, k)) {
                            Some(slot) => slot.1 = v.clone(),
                            None => c.push((k.clone(), v.clone())),
                        }
                    }
                    matched = true;
                }
            }
            if !matched {
                combos.push(inc.clone());
            }
        }
    }
    Some(combos)
}

/// `render_instances`: the job's run names, one per matrix row, or none when one cannot be
/// rendered.
pub fn render_instances(job_key: &str, job: &Y) -> Option<Vec<String>> {
    let combos = matrix_rows(job)?;
    let template = job.get("name");
    let mut names = Vec::new();
    for c in &combos {
        let rendered = match template {
            Some(Y::Str(template)) => MATRIX_EXPR.sub(template, |m| {
                match c
                    .iter()
                    .find(|(k, _)| matches!(k, Y::Str(s) if s == m.g(1)))
                {
                    Some((_, v)) => v.py_str(),
                    None => m.whole().to_string(),
                }
            }),
            _ if !c.is_empty() => {
                let values: Vec<String> = c.iter().map(|(_, v)| v.py_str()).collect();
                format!("{job_key} ({})", values.join(", "))
            }
            _ => job_key.to_string(),
        };
        if ANY_EXPR.is_match(&rendered) {
            return None;
        }
        names.push(rendered);
    }
    Some(names)
}

/// `value or []` as a loop reads it: a list's items, nothing for a falsy value; a truthy value
/// of another shape yields no mapping (a dict's keys, a str's characters), which the caller
/// refuses, and a number, which Python cannot iterate, is refused here too.
fn iterate(value: Option<&Y>) -> Option<Vec<&Y>> {
    match value {
        None => Some(Vec::new()),
        Some(v) if !v.truthy() => Some(Vec::new()),
        Some(Y::List(list)) => Some(list.iter().collect()),
        Some(_) => None,
    }
}

/// `step_anchor`: what the job log prints after `##[group]Run ` for this step.
pub fn step_anchor(step: &Y) -> Option<String> {
    if let Some(run) = str_of(step.get("run")) {
        return py::splitlines(run)
            .into_iter()
            .find(|line| !py::strip(line).is_empty())
            .map(|line| py::strip(line).to_string());
    }
    str_of(step.get("uses")).map(|uses| py::strip(uses).to_string())
}

/// `anchor_regex`: the anchor with each expression in it matching anything.
fn anchor_regex(anchor: &str) -> Re {
    let mut parts = Vec::new();
    let mut last = 0;
    for m in ANY_EXPR.finditer(anchor) {
        parts.push(pyre::escape(&anchor[last..m.start()]));
        last = m.end();
    }
    parts.push(pyre::escape(&anchor[last..]));
    re(&parts.join(".*?"))
}

/// The counts of a key list, in the order each key first appears.
fn counter<T: PartialEq + Clone>(items: impl IntoIterator<Item = T>) -> Vec<(T, usize)> {
    let mut out: Vec<(T, usize)> = Vec::new();
    for item in items {
        match out.iter_mut().find(|(k, _)| *k == item) {
            Some(slot) => slot.1 += 1,
            None => out.push((item, 1)),
        }
    }
    out
}

/// `list((a - b).elements())`.
fn minus_elements<T: PartialEq + Clone>(a: &[(T, usize)], b: &[(T, usize)]) -> Vec<T> {
    let mut out = Vec::new();
    for (k, n) in a {
        let theirs = b.iter().find(|(j, _)| j == k).map_or(0, |(_, m)| *m);
        for _ in theirs..*n {
            out.push(k.clone());
        }
    }
    out
}

type Triple = (Option<String>, Option<String>, String);

fn triple_repr(t: &Triple) -> String {
    format!(
        "({}, {}, {})",
        repr_opt(t.0.as_deref()),
        repr_opt(t.1.as_deref()),
        py::py_repr_str(&t.2)
    )
}

/// `scan_workflow`: the soft sites of one workflow, into `scan`; an error is a text that reads as
/// no YAML.
pub fn scan_workflow(rel: &str, text: &str, scan: &mut Scan) -> Result<(), String> {
    let doc = yaml::safe_load(text).map_err(|e| format!("{rel} is not YAML: {e}"))?;
    scan.workflows += 1;
    let mut parsed: Vec<Site> = Vec::new();
    if let Some(Y::Map(jobs)) = doc.get("jobs") {
        for (key, job) in jobs {
            if !matches!(job, Y::Map(_)) {
                continue;
            }
            let job_key = key.py_str();
            let instances = render_instances(&job_key, job);
            let steps = mapping_items(job.get("steps"));
            let anchors: Vec<Option<String>> = steps.iter().copied().map(step_anchor).collect();
            let mut job_sites = Vec::new();
            if soft_value(job.get("continue-on-error")) {
                job_sites.push(Site {
                    workflow: rel.to_string(),
                    job: job_key.clone(),
                    step: None,
                    kind: KIND_COE,
                    line: 0,
                    instances: instances.clone(),
                    anchor: None,
                });
            }
            for (idx, step) in steps.iter().enumerate() {
                let mut kinds = Vec::new();
                if soft_value(step.get("continue-on-error")) {
                    kinds.push(KIND_COE);
                }
                if str_of(step.get("run")).is_some_and(|run| SWALLOW.is_match(run)) {
                    kinds.push(KIND_SWALLOW);
                }
                if kinds.is_empty() {
                    continue;
                }
                let name = match str_of(step.get("name")) {
                    Some(name) if !py::strip(name).is_empty() => name.to_string(),
                    _ => {
                        scan.problems.push(format!(
                            "NAMELESS {rel}: job {job_key}, step #{} is soft and has no `name:`; \
                             a declaration keys on the name, so give it one",
                            idx + 1
                        ));
                        continue;
                    }
                };
                if ANY_EXPR.is_match(&name) {
                    scan.problems.push(format!(
                        "UNREADABLE {rel}: job {job_key}, step {}: the jobs API names a step by \
                         its rendered name, which a declaration cannot spell",
                        py::py_repr_str(&name)
                    ));
                }
                let anchor = anchors[idx].clone();
                let shared =
                    anchor.is_some() && anchors.iter().filter(|a| **a == anchor).count() > 1;
                if anchor.is_none() || shared {
                    let why = if anchor.is_none() {
                        "missing"
                    } else {
                        "shared by another step of the job"
                    };
                    scan.problems.push(format!(
                        "UNREADABLE {rel}: job {job_key}, step {}: its log anchor {} is {why}, so \
                         the hosted reading cannot find its section",
                        py::py_repr_str(&name),
                        repr_opt(anchor.as_deref())
                    ));
                }
                for kind in kinds {
                    job_sites.push(Site {
                        workflow: rel.to_string(),
                        job: job_key.clone(),
                        step: Some(name.clone()),
                        kind,
                        line: 0,
                        instances: instances.clone(),
                        anchor: anchor.clone(),
                    });
                }
            }
            if !job_sites.is_empty() && instances.is_none() {
                scan.problems.push(format!(
                    "UNREADABLE {rel}: job {job_key} has soft sites and a run name this reader \
                     cannot render from its matrix, so no hosted job matches it"
                ));
            }
            parsed.extend(job_sites);
        }
    }
    let (text_found, text_problems) = text_sites(rel, text);
    scan.problems.extend(text_problems);
    let text_keys = counter(
        text_found
            .iter()
            .filter(|(_, s, _, _)| s.as_deref() != Some(NAMELESS_STEP))
            .map(|(j, s, k, _)| (j.clone(), s.clone(), k.to_string())),
    );
    let yaml_keys = counter(
        parsed
            .iter()
            .map(|s| (Some(s.job.clone()), s.step.clone(), s.kind.to_string())),
    );
    let same = text_keys.len() == yaml_keys.len()
        && text_keys
            .iter()
            .all(|(k, n)| yaml_keys.iter().any(|(j, m)| j == k && m == n));
    if !same {
        let text_only: Vec<String> = minus_elements(&text_keys, &yaml_keys)
            .iter()
            .map(triple_repr)
            .collect();
        let yaml_only: Vec<String> = minus_elements(&yaml_keys, &text_keys)
            .iter()
            .map(triple_repr)
            .collect();
        scan.problems.push(format!(
            "READERS {rel}: the text scan and the YAML parse disagree on the soft sites (text \
             only: [{}]; YAML only: [{}])",
            text_only.join(", "),
            yaml_only.join(", ")
        ));
    }
    for mut site in parsed {
        let key = site.key();
        if scan.site(&key).is_some() {
            scan.problems.push(format!(
                "UNREADABLE {rel}: two soft steps of job {} are named {}; a declaration cannot \
                 tell them apart",
                site.job,
                repr_opt(site.step.as_deref())
            ));
            continue;
        }
        site.line = text_found
            .iter()
            .find(|(j, s, k, _)| {
                j.as_deref() == Some(site.job.as_str()) && *s == site.step && *k == site.kind
            })
            .map_or(0, |(_, _, _, line)| *line);
        scan.sites.push((key, site));
    }
    Ok(())
}

/// `scan_tree`: every workflow, in path order.
pub fn scan_tree(texts: &BTreeMap<String, String>) -> Scan {
    let mut scan = Scan::default();
    for (rel, text) in texts {
        if let Err(e) = scan_workflow(rel, text, &mut scan) {
            scan.problems.push(format!("EMPTY {e}"));
        }
    }
    if scan.workflows == 0 {
        scan.problems.push(format!(
            "EMPTY no workflow under {WORKFLOWS_DIR} was read; a gate that cannot see its subject \
             must not pass"
        ));
    }
    scan
}

// ---------------------------------------------------------------------------------------------
// The declarations.

/// `_shape_ok`.
fn shape_ok(kind: &str, value: Option<&J>) -> bool {
    match kind {
        "str" => matches!(value, Some(J::Str(s)) if !py::strip(s).is_empty()),
        "str-or-null" => matches!(value, Some(J::Null)) || shape_ok("str", value),
        "prose" => matches!(value, Some(J::Str(s)) if py::strip(s).chars().count() >= MIN_PROSE),
        "date" => date_of(value).is_some(),
        _ => {
            let floor: i64 = kind
                .strip_prefix("int>=")
                .and_then(|f| f.parse().ok())
                .unwrap_or_else(|| panic!("ValueError: {kind}"));
            matches!(value, Some(J::Int(n)) if *n >= floor)
        }
    }
}

/// `expiry_of`: the date the declaration lapses on, its last renewal's, else its own.
pub fn expiry_of(decl: &J) -> Option<i64> {
    if let Some(J::List(renewals)) = decl.get("renewals") {
        if let Some(last @ J::Dict(_)) = renewals.last() {
            return date_of(last.get("until"));
        }
    }
    date_of(decl.get("expires"))
}

fn dict_keys(value: &J) -> Vec<&str> {
    match value {
        J::Dict(items) => items.iter().map(|(k, _)| k.as_str()).collect(),
        _ => Vec::new(),
    }
}

/// `check_declaration`.
pub fn check_declaration(i: usize, decl: &J, today: i64) -> Vec<String> {
    if !matches!(decl, J::Dict(_)) {
        return vec![format!("FIELD declaration #{}: not an object", i + 1)];
    }
    let tag = format!(
        "declaration #{} ({} / {})",
        i + 1,
        py::py_str(decl.get("job")),
        repr_j(decl.get("step"))
    );
    let mut out = Vec::new();
    for (key, kind) in REQUIRED {
        match decl.get(key) {
            None => out.push(format!("FIELD {tag}: `{key}` is missing")),
            Some(value) if !shape_ok(kind, Some(value)) => out.push(format!(
                "FIELD {tag}: `{key}` is not {kind} (read {})",
                py::py_repr(value)
            )),
            Some(_) => {}
        }
    }
    for key in dict_keys(decl) {
        if !REQUIRED.iter().any(|(k, _)| *k == key) && !OPTIONAL.contains(&key) {
            out.push(format!(
                "FIELD {tag}: `{key}` is not a field this file knows"
            ));
        }
    }
    let kind = decl.get("kind").and_then(J::as_str);
    if !kind.is_some_and(|k| KINDS.contains(&k)) {
        out.push(format!(
            "FIELD {tag}: `kind` is one of {}",
            py_str_list(&KINDS)
        ));
    }
    let step_none = matches!(decl.get("step"), None | Some(J::Null));
    if kind == Some(KIND_SWALLOW) && step_none {
        out.push(format!(
            "FIELD {tag}: a warning-swallow is a step, so `step` names it"
        ));
    }
    if let Some(note) = decl.get("note") {
        if !shape_ok("str", Some(note)) {
            out.push(format!("FIELD {tag}: `note` is empty"));
        }
    }
    if let Some(obs) = decl.get("observe_only") {
        let good = match obs {
            J::Dict(items) => {
                !items.is_empty() && items.iter().all(|(_, v)| shape_ok("prose", Some(v)))
            }
            _ => false,
        };
        if !good {
            out.push(format!(
                "FIELD {tag}: `observe_only` maps an instance name to why it is only observed"
            ));
        }
    }
    let declared = date_of(decl.get("declared"));
    let expires = date_of(decl.get("expires"));
    if let (Some(declared), Some(expires)) = (declared, expires) {
        if expires < declared {
            out.push(format!(
                "TERM {tag}: expires {}, before it was declared ({})",
                iso(expires),
                iso(declared)
            ));
        } else if expires - declared > MAX_TERM_DAYS {
            out.push(format!(
                "TERM {tag}: expires {} days after it was declared; a term is at most \
                 {MAX_TERM_DAYS} days",
                expires - declared
            ));
        }
    }
    if let Some(renewals) = decl.get("renewals") {
        let list: &[J] = match renewals {
            J::List(list) if !list.is_empty() => list,
            _ => {
                out.push(format!(
                    "FIELD {tag}: `renewals` is a non-empty list of {{on, until, why}}"
                ));
                &[]
            }
        };
        let mut current = expires;
        for (n, ren) in list.iter().enumerate() {
            let rtag = format!("{tag}, renewal #{}", n + 1);
            let keys: BTreeSet<&str> = dict_keys(ren).into_iter().collect();
            let want: BTreeSet<&str> = RENEWAL_KEYS.into_iter().collect();
            if !matches!(ren, J::Dict(_)) || keys != want {
                out.push(format!(
                    "FIELD {rtag}: a renewal is exactly {{on, until, why}}"
                ));
                current = None;
                continue;
            }
            let (Some(on), Some(until)) = (date_of(ren.get("on")), date_of(ren.get("until")))
            else {
                out.push(format!("FIELD {rtag}: `on` and `until` are ISO dates"));
                current = None;
                continue;
            };
            if !shape_ok("prose", ren.get("why")) {
                out.push(format!(
                    "TERM {rtag}: a renewal says why the site is still soft"
                ));
            }
            if let Some(cur) = current {
                if until <= cur {
                    out.push(format!(
                        "TERM {rtag}: until {} does not extend the expiry {}",
                        iso(until),
                        iso(cur)
                    ));
                }
            }
            if declared.is_some_and(|d| on < d) {
                out.push(format!(
                    "TERM {rtag}: made on {}, before the site was declared",
                    iso(on)
                ));
            }
            if until - on > MAX_TERM_DAYS {
                out.push(format!(
                    "TERM {rtag}: reaches {} days past the day it was made; a term is at most \
                     {MAX_TERM_DAYS} days",
                    until - on
                ));
            }
            current = Some(until);
        }
    }
    if let Some(lapse) = expiry_of(decl) {
        if today > lapse {
            out.push(format!(
                "EXPIRED {tag}: lapsed on {}. Make it a gate (remove the soft marker and this \
                 declaration), or renew it with a reason under `renewals`",
                iso(lapse)
            ));
        }
    }
    out
}

/// `decl_key`: a value that is no string and not null is its `repr`.
pub fn decl_key(decl: &J) -> Key {
    ["workflow", "job", "step", "kind"].map(|k| match decl.get(k) {
        None | Some(J::Null) => None,
        Some(J::Str(s)) => Some(s.clone()),
        Some(other) => Some(py::py_repr(other)),
    })
}

/// `check`: the problems, the scan and the declarations that are objects.
pub fn check(
    texts: &BTreeMap<String, String>,
    doc: Option<&J>,
    today: i64,
) -> (Vec<String>, Scan, Vec<J>) {
    let scan = scan_tree(texts);
    let mut problems = scan.problems.clone();
    let mut decls = Vec::new();
    let sites = match doc {
        Some(doc @ J::Dict(_)) => match doc.get("sites") {
            Some(J::List(sites)) => Some((doc, sites)),
            _ => None,
        },
        _ => None,
    };
    let Some((doc, sites)) = sites else {
        problems.push(format!(
            "FIELD {DECLARATIONS}: an object with a `sites` list"
        ));
        return (problems, scan, decls);
    };
    for key in dict_keys(doc) {
        if key != "about" && key != "sites" {
            problems.push(format!(
                "FIELD {DECLARATIONS}: top-level `{key}` is not a field this file knows"
            ));
        }
    }
    let mut by_key: Vec<(Key, Vec<usize>)> = Vec::new();
    for (i, decl) in sites.iter().enumerate() {
        problems.extend(check_declaration(i, decl, today));
        if matches!(decl, J::Dict(_)) {
            decls.push(decl.clone());
            let key = decl_key(decl);
            match by_key.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1.push(i),
                None => by_key.push((key, vec![i])),
            }
        }
    }
    for (key, idxs) in &by_key {
        if idxs.len() > 1 {
            let entries: Vec<String> = idxs.iter().map(|i| (i + 1).to_string()).collect();
            problems.push(format!(
                "DUPLICATE {}: declared by entries [{}]",
                key_repr(key),
                entries.join(", ")
            ));
        }
    }
    let loose = |prefix: &[Option<String>]| -> Option<&Key> {
        by_key
            .iter()
            .rev()
            .find(|(k, _)| k[..3] == *prefix)
            .map(|(k, _)| k)
    };
    for (key, site) in &scan.sites {
        if by_key.iter().any(|(k, _)| k == key) {
            continue;
        }
        match loose(&key[..3]) {
            Some(declared) => problems.push(format!(
                "KIND {}: declared as {}, but the site is {}",
                site.label(),
                declared[3].as_deref().unwrap_or("None"),
                site.kind
            )),
            None => problems.push(format!(
                "UNDECLARED {}: a soft site with no entry in {DECLARATIONS}; say why it is soft, \
                 when it becomes a gate and when the declaration expires",
                site.label()
            )),
        }
    }
    for (key, _) in &by_key {
        let sited = scan
            .sites
            .iter()
            .any(|(k, _)| k == key || k[..3] == key[..3]);
        if sited {
            continue;
        }
        problems.push(format!(
            "ORPHAN {}: declared, but no such soft site is in the workflows (promoted, renamed or \
             removed); delete the declaration or correct it",
            key_repr(key)
        ));
    }
    for decl in &decls {
        let Some(site) = scan.site(&decl_key(decl)) else {
            continue;
        };
        let (Some(J::Dict(obs)), Some(instances)) = (decl.get("observe_only"), &site.instances)
        else {
            continue;
        };
        for (name, _) in obs {
            if !instances.contains(name) {
                problems.push(format!(
                    "UNREADABLE {}: observe-only {} is not one of the job's instances {}",
                    site.label(),
                    py::py_repr_str(name),
                    py_str_list(instances)
                ));
            }
        }
    }
    (problems, scan, decls)
}

/// Python's `f"{n:,}"`: the digits in groups of three, joined by commas.
fn grouped(n: usize) -> String {
    let mut groups = Vec::new();
    let mut rest = n;
    while rest >= 1000 {
        groups.push(format!("{:03}", rest % 1000));
        rest /= 1000;
    }
    groups.push(rest.to_string());
    groups.reverse();
    groups.join(",")
}

/// `oversize`: the OVERSIZE problems of workflow files, given each file's size in bytes by its
/// path.
pub fn oversize(sizes: &BTreeMap<String, usize>) -> Vec<String> {
    let mut problems = Vec::new();
    for (rel, &size) in sizes {
        if size <= WORKFLOW_SIZE_CEILING {
            continue;
        }
        let past = if size > WORKFLOW_SIZE_LIMIT {
            format!(
                "past GitHub's limit of {}, so no run of it starts",
                grouped(WORKFLOW_SIZE_LIMIT)
            )
        } else {
            format!(
                "{} bytes under GitHub's limit of {}",
                grouped(WORKFLOW_SIZE_LIMIT - size),
                grouped(WORKFLOW_SIZE_LIMIT)
            )
        };
        problems.push(format!(
            "OVERSIZE {rel}: {} bytes, over the ceiling of {} ({past}); move jobs to another \
             workflow, a reusable workflow or a composite action",
            grouped(size),
            grouped(WORKFLOW_SIZE_CEILING)
        ));
    }
    problems
}

/// `_triggers`: the events that start a workflow, each with its filters. The key `on` is read as
/// PyYAML reads it, the boolean `True`.
fn triggers(doc: &Y) -> Vec<(String, Y)> {
    let Y::Map(items) = doc else {
        return Vec::new();
    };
    let on = lookup(items, &Y::Str("on".to_string())).or_else(|| lookup(items, &Y::Bool(true)));
    match on {
        Some(Y::Str(event)) => vec![(event.clone(), Y::Null)],
        Some(Y::List(events)) => events.iter().map(|e| (e.py_str(), Y::Null)).collect(),
        Some(Y::Map(events)) => events
            .iter()
            .map(|(event, filters)| (event.py_str(), filters.clone()))
            .collect(),
        _ => Vec::new(),
    }
}

/// `starts_on_push_to_main`: whether a push to main starts the workflow, a `push` trigger whose
/// filters let main's branch through (one of tags alone, or of branches that are not main, does
/// not).
pub fn starts_on_push_to_main(doc: &Y) -> bool {
    if !matches!(doc, Y::Map(_)) {
        return false;
    }
    let events = triggers(doc);
    let Some((_, push)) = events.iter().find(|(event, _)| event == "push") else {
        return false;
    };
    if !matches!(push, Y::Map(_)) {
        return true;
    }
    if let Some(Y::List(branches)) = push.get("branches") {
        return branches
            .iter()
            .any(|b| matches!(b.as_str(), Some("main" | "*" | "**")));
    }
    if let Some(Y::List(ignored)) = push.get("branches-ignore") {
        return !ignored.iter().any(|b| b.as_str() == Some("main"));
    }
    push.get("tags").is_none()
}

/// `on_push_run`: whether a push runs the job: a job whose `if` names the night alone does
/// not; one that names neither run, or both, is counted.
fn on_push_run(job: &Y) -> bool {
    let cond = match job.get("if") {
        Some(value) if value.truthy() => value.py_str(),
        _ => String::new(),
    };
    !(cond.contains(NIGHTLY_RUN) && !cond.contains(PUSH_RUN) && !cond.contains(PUSH_ONLY))
}

/// `_needs`: the jobs a job names in `needs`.
fn needs_of(job: &Y) -> Vec<String> {
    match job.get("needs") {
        Some(Y::Str(one)) => vec![one.clone()],
        Some(Y::List(many)) => many.iter().map(Y::py_str).collect(),
        _ => Vec::new(),
    }
}

/// `_minutes`: a job's `timeout-minutes`, GitHub's default when it declares no integer.
fn minutes_of(job: &Y) -> i64 {
    match job.get("timeout-minutes") {
        Some(Y::Int(text)) => text.parse().unwrap_or(DEFAULT_JOB_MINUTES),
        _ => DEFAULT_JOB_MINUTES,
    }
}

type Needs = BTreeMap<String, Vec<String>>;

/// One step of `_earlier`'s walk: the jobs `job` waits for, or the job met twice on a path.
fn walk_earlier(
    job: &str,
    needs: &Needs,
    path: &mut BTreeSet<String>,
    out: &mut BTreeMap<String, BTreeSet<String>>,
) -> Result<BTreeSet<String>, String> {
    if let Some(done) = out.get(job) {
        return Ok(done.clone());
    }
    if path.contains(job) {
        return Err(job.to_string());
    }
    path.insert(job.to_string());
    let mut got = BTreeSet::new();
    for n in &needs[job] {
        if needs.contains_key(n) {
            got.insert(n.clone());
            got.extend(walk_earlier(n, needs, path, out)?);
        }
    }
    path.remove(job);
    out.insert(job.to_string(), got.clone());
    Ok(got)
}

/// `_earlier`: each job's jobs it waits for, directly or through others, walked in the jobs'
/// order; the error names the job a walk of `needs` met twice.
fn earlier_of(
    order: &[String],
    needs: &Needs,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut out = BTreeMap::new();
    for job in order {
        walk_earlier(job, needs, &mut BTreeSet::new(), &mut out)?;
    }
    Ok(out)
}

/// One augmenting search of `widest`'s matching.
fn augment(u: usize, later: &[Vec<usize>], taken: &mut [Option<usize>], seen: &mut [bool]) -> bool {
    for &v in &later[u] {
        if seen[v] {
            continue;
        }
        seen[v] = true;
        let free = match taken[v] {
            None => true,
            Some(w) => augment(w, later, taken, seen),
        };
        if free {
            taken[v] = Some(u);
            return true;
        }
    }
    false
}

/// `widest`: the most runners the jobs (`rows[job]` runners each) can hold at once, the width
/// of the order `earlier` puts on them: the runners less a largest matching of each runner to
/// one that waits for it (Dilworth's theorem).
pub fn widest(
    rows: &BTreeMap<String, usize>,
    earlier: &BTreeMap<String, BTreeSet<String>>,
) -> usize {
    let nodes: Vec<&String> = rows
        .iter()
        .flat_map(|(job, &n)| std::iter::repeat_n(job, n))
        .collect();
    let later: Vec<Vec<usize>> = nodes
        .iter()
        .map(|u| {
            (0..nodes.len())
                .filter(|&v| earlier.get(nodes[v]).is_some_and(|e| e.contains(*u)))
                .collect()
        })
        .collect();
    let mut taken = vec![None; nodes.len()];
    let mut matched = 0;
    for u in 0..nodes.len() {
        if augment(u, &later, &mut taken, &mut vec![false; nodes.len()]) {
            matched += 1;
        }
    }
    nodes.len() - matched
}

/// One step of `longest`'s walk: the longest chain ending at `job`.
fn walk_longest(
    job: &str,
    jobs: &BTreeMap<String, &Y>,
    needs: &Needs,
    pushed: &BTreeSet<String>,
    best: &mut BTreeMap<String, (i64, Vec<String>)>,
) -> (i64, Vec<String>) {
    if let Some(done) = best.get(job) {
        return done.clone();
    }
    let mut before: (i64, Vec<String>) = (0, Vec::new());
    let named: BTreeSet<&String> = needs[job].iter().collect();
    for n in named {
        if needs.contains_key(n) {
            let got = walk_longest(n, jobs, needs, pushed, best);
            if got.0 > before.0 {
                before = got;
            }
        }
    }
    if pushed.contains(job) {
        before.0 += minutes_of(jobs[job]);
        before.1.push(job.to_string());
    }
    best.insert(job.to_string(), before.clone());
    before
}

/// `longest`: (minutes, jobs) of the longest `needs` chain by `timeout-minutes`, of the jobs a
/// push runs; a job it skips takes no time and still orders the jobs around it.
fn longest(
    jobs: &BTreeMap<String, &Y>,
    needs: &Needs,
    pushed: &BTreeSet<String>,
) -> (i64, Vec<String>) {
    let mut best = BTreeMap::new();
    let mut top: (i64, Vec<String>) = (0, Vec::new());
    for job in needs.keys() {
        let got = walk_longest(job, jobs, needs, pushed, &mut best);
        if got.0 > top.0 {
            top = got;
        }
    }
    top
}

/// `push_load`: the PUSH_JOBS and PUSH_TIME problems of the workflows (texts by path) a push to
/// main starts, the most runners they can hold at once and the longest chain of their jobs in
/// minutes.
pub fn push_load(texts: &BTreeMap<String, String>) -> (Vec<String>, usize, i64) {
    let mut problems = Vec::new();
    let mut widths: Vec<(&str, usize)> = Vec::new();
    let mut minutes = 0;
    for (rel, text) in texts {
        let Ok(doc) = yaml::safe_load(text) else {
            continue;
        };
        if !starts_on_push_to_main(&doc) {
            continue;
        }
        let mut order: Vec<String> = Vec::new();
        let mut jobs: BTreeMap<String, &Y> = BTreeMap::new();
        if let Some(Y::Map(raw)) = doc.get("jobs") {
            for (key, job) in raw {
                if matches!(job, Y::Map(_)) {
                    let key = key.py_str();
                    if jobs.insert(key.clone(), job).is_none() {
                        order.push(key);
                    }
                }
            }
        }
        let pushed: BTreeSet<String> = jobs
            .iter()
            .filter(|(_, job)| on_push_run(job))
            .map(|(key, _)| key.clone())
            .collect();
        let mut rows = BTreeMap::new();
        for key in &pushed {
            let count = match matrix_rows(jobs[key]) {
                Some(combos) => combos.len(),
                None => {
                    problems.push(format!(
                        "PUSH_JOBS {rel} [{key}]: a matrix this reader cannot expand, so the \
                         runners a push holds cannot be counted; write its rows out"
                    ));
                    1
                }
            };
            rows.insert(key.clone(), count);
        }
        let needs: Needs = jobs
            .iter()
            .map(|(key, job)| (key.clone(), needs_of(job)))
            .collect();
        let earlier = match earlier_of(&order, &needs) {
            Ok(earlier) => earlier,
            Err(job) => {
                problems.push(format!(
                    "PUSH_JOBS {rel}: job {job} is on a cycle of `needs`, so no run of it starts"
                ));
                continue;
            }
        };
        widths.push((rel.as_str(), widest(&rows, &earlier)));
        let (took, chain) = longest(&jobs, &needs, &pushed);
        minutes = minutes.max(took);
        if took > PUSH_MINUTES_CEILING {
            problems.push(format!(
                "PUSH_TIME {rel}: the longest chain of a push run's jobs by `timeout-minutes` is \
                 {took} min ({}), over the ceiling of {PUSH_MINUTES_CEILING}; a job that declares \
                 none counts GitHub's {DEFAULT_JOB_MINUTES}",
                chain.join(" -> ")
            ));
        }
    }
    let runners: usize = widths.iter().map(|(_, width)| width).sum();
    if runners > PUSH_JOB_CEILING {
        let each: Vec<String> = widths
            .iter()
            .map(|(rel, width)| format!("{rel} {width}"))
            .collect();
        problems.push(format!(
            "PUSH_JOBS a push to main can hold {runners} runners at once ({}), over the ceiling \
             of {PUSH_JOB_CEILING}; move the jobs whose lanes can wait to the night",
            each.join(", ")
        ));
    }
    (problems, runners, minutes)
}

/// The workflows the tree holds.
struct Tree {
    /// Each workflow's text, by its path.
    texts: BTreeMap<String, String>,
    /// Each workflow file's size in bytes, by its path.
    sizes: BTreeMap<String, usize>,
    /// The parsed declaration file, none when it is not there.
    doc: Option<J>,
}

/// `read_tree` and `workflow_sizes`: the workflows and the declaration file; an error is a
/// declaration file that is not JSON.
fn read_tree(cx: &Context) -> Result<Tree, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let mut texts = BTreeMap::new();
    let mut sizes = BTreeMap::new();
    let prefix = format!("{WORKFLOWS_DIR}/");
    for path in corpus.under(WORKFLOWS_DIR) {
        let Some(name) = path.strip_prefix(&prefix) else {
            continue;
        };
        if name.contains('/') || !(name.ends_with(".yml") || name.ends_with(".yaml")) {
            continue;
        }
        let Some(file) = corpus.file(&path) else {
            continue;
        };
        let size = file.bytes().map_err(|e| e.to_string())?.len();
        sizes.insert(file.path().to_string(), size);
        let text = file.text().map_err(|e| e.to_string())?;
        texts.insert(file.path().to_string(), py::universal_newlines(text));
    }
    let doc = match corpus.file(DECLARATIONS) {
        Some(file) => {
            let bytes = file.bytes().map_err(|e| e.to_string())?;
            let value =
                py::json_loads(bytes).map_err(|e| format!("{DECLARATIONS} is not JSON: {e}"))?;
            Some(J::from_serde(&value))
        }
        None => None,
    };
    Ok(Tree { texts, sizes, doc })
}

fn run_check(cx: &Context, today: i64) -> Report {
    let mut report = Report::default();
    let Tree { texts, sizes, doc } = match read_tree(cx) {
        Ok(read) => read,
        Err(e) => {
            report.err(format!("soft-job gate FAIL: {e}"));
            report.code = EXIT_FAIL;
            return report;
        }
    };
    if doc.is_none() {
        report.err(format!("soft-job gate FAIL: {DECLARATIONS} is missing"));
        report.code = EXIT_FAIL;
        return report;
    }
    let (mut problems, scan, decls) = check(&texts, doc.as_ref(), today);
    problems.extend(oversize(&sizes));
    let (load, runners, minutes) = push_load(&texts);
    problems.extend(load);
    if !problems.is_empty() {
        report.err(format!("soft-job gate FAIL: {} problem(s)", problems.len()));
        for p in &problems {
            report.err(format!("    {p}"));
        }
        report.code = EXIT_FAIL;
        return report;
    }
    let lapses: Vec<(Option<i64>, &J)> = decls.iter().map(|d| (expiry_of(d), d)).collect();
    for (lapse, decl) in &lapses {
        if let Some(lapse) = lapse {
            if lapse - today <= SOON_DAYS {
                report.out(format!(
                    "  soft-job gate: {} / {} lapses on {}, {} day(s) from now",
                    py::py_str(decl.get("job")),
                    repr_j(decl.get("step")),
                    iso(*lapse),
                    lapse - today
                ));
            }
        }
    }
    report.out(format!(
        "  soft-job gate: a push to main holds at most {runners} of {PUSH_JOB_CEILING} runner(s) \
         at once, its longest chain of jobs {minutes} of {PUSH_MINUTES_CEILING} min"
    ));
    let nearest = lapses.iter().filter_map(|(l, _)| *l).min();
    report.out(format!(
        "  soft-job gate: {} soft site(s) in {} workflow(s), each declared; nearest expiry {}",
        scan.sites.len(),
        scan.workflows,
        nearest.map_or_else(|| "none".to_string(), iso)
    ));
    report.code = EXIT_OK;
    report
}

// ---------------------------------------------------------------------------------------------
// The hosted reading, over what the API answers (the answers come to the script through `gh`).

/// `normalize_log`: a job log's lines, each without its time stamp.
pub fn normalize_log(raw: &[u8]) -> Vec<String> {
    let text = py::decode_replace(raw);
    text.split('\n')
        .map(|line| LOG_STAMP.sub_str(line.trim_end_matches('\r'), ""))
        .collect()
}

/// `step_section`: the lines of the one step whose group opens with `Run <anchor>`, or none.
pub fn step_section(lines: &[String], anchor: &str) -> Option<Vec<String>> {
    let rx = anchor_regex(anchor);
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            line.strip_prefix(GROUP_RUN)
                .is_some_and(|rest| rx.fullmatch(py::strip(rest)).is_some())
        })
        .map(|(i, _)| i)
        .collect();
    let [start] = starts[..] else {
        return None;
    };
    let mut end = start + 1;
    while end < lines.len()
        && !lines[end].starts_with(GROUP_RUN)
        && !SECTION_ENDS.contains(&lines[end].as_str())
    {
        end += 1;
    }
    Some(lines[start..end].to_vec())
}

/// `hosted_cancelled_kind.job_started`.
fn job_started(job: &J) -> bool {
    let runner = match job.get("runner_name") {
        None | Some(J::Null) | Some(J::Bool(false)) | Some(J::Int(0)) => String::new(),
        Some(J::Str(s)) => s.clone(),
        Some(other) => py::py_str(Some(other)),
    };
    if !py::strip(&runner).is_empty() {
        return true;
    }
    match job.get("steps") {
        Some(J::List(steps)) => steps.iter().any(|s| {
            matches!(s, J::Dict(_))
                && !matches!(s.get("conclusion"), None | Some(J::Null))
                && s.get("conclusion").and_then(J::as_str) != Some("skipped")
        }),
        _ => false,
    }
}

/// `_ran_a_step`.
fn ran_a_step(job: &J) -> bool {
    let Some(J::List(steps)) = job.get("steps") else {
        return false;
    };
    for s in steps {
        let name = match s.get("name") {
            None | Some(J::Null) => String::new(),
            Some(J::Str(n)) => n.clone(),
            Some(other) => py::py_str(Some(other)),
        };
        if FRAME_STEPS.contains(&name.as_str()) || name.starts_with("Post ") {
            continue;
        }
        let c = s.get("conclusion");
        if !matches!(c, None | Some(J::Null)) && c.and_then(J::as_str) != Some("skipped") {
            return true;
        }
    }
    false
}

fn is(value: Option<&J>, text: &str) -> bool {
    value.and_then(J::as_str) == Some(text)
}

fn one_of(value: Option<&J>, set: &[&str]) -> bool {
    value.and_then(J::as_str).is_some_and(|v| set.contains(&v))
}

/// A job's log lines, or why they could not be read.
pub type Log<'a> = &'a mut dyn FnMut(&J) -> Result<Vec<String>, String>;

/// `read_site`: the reading of one site in one job of one run, and its detail.
pub fn read_site(site: &Site, job: Option<&J>, log: Log) -> (&'static str, String) {
    let Some(job) = job else {
        return (NOT_RUN, "no such job in this run".to_string());
    };
    if !is(job.get("status"), "completed") {
        return (UNREAD, format!("the job is {}", repr_j(job.get("status"))));
    }
    let c = job.get("conclusion");
    if is(c, "skipped") || (is(c, "cancelled") && !job_started(job)) {
        return (NOT_RUN, format!("job {}", py::py_str(c)));
    }
    let Some(step) = &site.step else {
        if one_of(c, &JOB_PASS) {
            let has_steps = matches!(job.get("steps"), Some(J::List(s)) if !s.is_empty());
            if has_steps && !ran_a_step(job) {
                return (NOT_RUN, "every step of the job was skipped".to_string());
            }
            return (GREEN, format!("job {}", py::py_str(c)));
        }
        if one_of(c, &JOB_FAIL) || is(c, "cancelled") {
            return (RED, format!("job {}", py::py_str(c)));
        }
        return (
            UNREAD,
            format!(
                "job concluded {}, which this reader does not know",
                repr_j(c)
            ),
        );
    };
    let steps: Vec<&J> = match job.get("steps") {
        Some(J::List(steps)) => steps
            .iter()
            .filter(|s| matches!(s, J::Dict(_)) && is(s.get("name"), step))
            .collect(),
        _ => Vec::new(),
    };
    let [only] = steps[..] else {
        return (
            UNREAD,
            format!(
                "the jobs API lists {} step(s) named {}",
                steps.len(),
                py::py_repr_str(step)
            ),
        );
    };
    let sc = only.get("conclusion");
    if is(sc, "skipped") {
        return (NOT_RUN, "step skipped".to_string());
    }
    if matches!(sc, None | Some(J::Null)) {
        return (UNREAD, "the step has no conclusion".to_string());
    }
    if one_of(sc, &["failure", "cancelled", "timed_out"]) {
        return (RED, format!("step {}", py::py_str(sc)));
    }
    let Some(anchor) = &site.anchor else {
        return (UNREAD, "the step has no log anchor".to_string());
    };
    let lines = match log(job.get("id").unwrap_or(&J::Null)) {
        Ok(lines) => lines,
        Err(e) => return (UNREAD, e),
    };
    let Some(section) = step_section(&lines, anchor) else {
        return (UNREAD, format!("no single log group `Run {anchor}`"));
    };
    let marks: &[&str] = if site.kind == KIND_COE {
        &["##[error]"]
    } else {
        &["##[error]", "##[warning]"]
    };
    if let Some(hit) = section
        .iter()
        .find(|line| marks.iter().any(|m| line.starts_with(m)))
    {
        return (RED, hit.chars().take(160).collect());
    }
    (
        GREEN,
        format!(
            "step {}, and its log section carries no error",
            py::py_str(sc)
        ),
    )
}

/// `judge`: the state, the detail and the leading greens of one instance; the readings newest
/// first, with the runs it did not run in left out.
pub fn judge(readings: &[&str], allowance: i64, promote: i64) -> (&'static str, String, i64) {
    let g = readings.iter().take_while(|r| **r == GREEN).count();
    let r = readings[g..].iter().take_while(|r| **r == RED).count();
    let i = g + r;
    let unknown = readings.get(i) == Some(&UNREAD);
    let (g, r) = (g as i64, r as i64);
    if g >= promote {
        return ("OK", format!("{g} consecutive green"), g);
    }
    if r > allowance {
        let more = if unknown { "+" } else { "" };
        if g == 0 {
            return (
                "FAIL",
                format!("red on {r}{more} consecutive run(s); allows {allowance}"),
                g,
            );
        }
        return (
            "FAIL",
            format!(
                "recovering: {g} of {promote} green run(s) since {r}{more} consecutive red; allows \
                 {allowance}"
            ),
            g,
        );
    }
    if unknown {
        return (
            "UNREAD",
            "an unread run hides whether the red streak is within the allowance".to_string(),
            g,
        );
    }
    if readings.is_empty() {
        return ("NOT-READ", "no run read this instance".to_string(), g);
    }
    if r > 0 {
        return (
            "OK",
            format!("{r} consecutive red, within the allowance of {allowance}"),
            g,
        );
    }
    ("OK", format!("{g} consecutive green"), g)
}

/// `promote_edit`.
fn promote_edit(site: &Site) -> String {
    if site.kind == KIND_SWALLOW {
        return format!(
            "drop the `|| echo \"::warning...\"` of the step's run line ({}:{}) so the command's \
             failure fails the step, and delete its declaration in {DECLARATIONS}",
            site.workflow, site.line
        );
    }
    format!(
        "delete `continue-on-error: true` at {}:{}, say in the comment above it that it is gated, \
         and delete its declaration in {DECLARATIONS}",
        site.workflow, site.line
    )
}

fn int_of(value: Option<&J>) -> i64 {
    match value {
        Some(J::Int(n)) => *n,
        _ => 0,
    }
}

/// The jobs of a run, or why they could not be read.
pub type Jobs<'a> = &'a mut dyn FnMut(&J) -> Result<Vec<J>, String>;

/// `hosted_report`: the reading of every declared site, as the lines Python prints to stdout and
/// stderr in their order, and the exit code.
pub fn hosted_report(
    entries: &[(Site, J)],
    runs_by_wf: &BTreeMap<String, Vec<J>>,
    fetch_jobs: Jobs,
    fetch_log: Log,
) -> (u8, String) {
    let mut out = String::new();
    let mut say = |line: String| {
        out.push_str(&line);
        out.push('\n');
    };
    let mut jobs_cache: Vec<(J, Result<Vec<J>, String>)> = Vec::new();
    let mut log_cache: Vec<(J, Result<Vec<String>, String>)> = Vec::new();
    let with_soft_steps: BTreeSet<(String, String)> = entries
        .iter()
        .filter(|(s, _)| s.step.is_some())
        .map(|(s, _)| (s.workflow.clone(), s.job.clone()))
        .collect();
    let (mut failed, mut unread, mut read_any) = (0, 0, 0);
    let no_runs = Vec::new();
    for (site, decl) in entries {
        let runs = runs_by_wf.get(&site.workflow).unwrap_or(&no_runs);
        let allowance = int_of(decl.get("allowed_consecutive_red"));
        let promote = int_of(decl.get("promote_after_green"));
        let observe: Vec<(String, J)> = match decl.get("observe_only") {
            Some(J::Dict(items)) => items.clone(),
            _ => Vec::new(),
        };
        say(format!(
            "soft-job {}: allows {allowance} red, a gate after {promote} green",
            site.label()
        ));
        let mut states = Vec::new();
        let mut greens = Vec::new();
        for inst in site.instances.iter().flatten() {
            let mut readings: Vec<&str> = Vec::new();
            for run in runs {
                let rid = run.get("id").cloned().unwrap_or(J::Null);
                if !jobs_cache.iter().any(|(k, _)| *k == rid) {
                    let got = fetch_jobs(&rid);
                    jobs_cache.push((rid.clone(), got));
                }
                let jobs = &jobs_cache
                    .iter()
                    .find(|(k, _)| *k == rid)
                    .expect("cached above")
                    .1;
                let Ok(jobs) = jobs else {
                    readings.push(UNREAD);
                    continue;
                };
                let matching: Vec<&J> = jobs.iter().filter(|j| is(j.get("name"), inst)).collect();
                if matching.len() > 1 {
                    readings.push(UNREAD);
                    continue;
                }
                let mut log_of = |jid: &J| -> Result<Vec<String>, String> {
                    if !log_cache.iter().any(|(k, _)| k == jid) {
                        let got = fetch_log(jid);
                        log_cache.push((jid.clone(), got));
                    }
                    log_cache
                        .iter()
                        .find(|(k, _)| k == jid)
                        .expect("cached above")
                        .1
                        .clone()
                };
                let (reading, _) = read_site(site, matching.first().copied(), &mut log_of);
                if reading != NOT_RUN {
                    readings.push(reading);
                }
            }
            let (mut state, mut detail, g) = judge(&readings, allowance, promote);
            if let Some((_, why)) = observe.iter().find(|(k, _)| k == inst) {
                state = "OBSERVED";
                detail = format!("observe-only: {}", py::py_str(Some(why)));
            } else {
                states.push(state);
                greens.push(g);
            }
            if readings.iter().any(|x| *x == GREEN || *x == RED) {
                read_any += 1;
            }
            let shown = if readings.is_empty() {
                "(none)".to_string()
            } else {
                readings.concat()
            };
            say(format!("    {inst}: {shown}  {state}: {detail}"));
        }
        if states.contains(&"FAIL") {
            failed += 1;
        } else if states.contains(&"UNREAD") {
            unread += 1;
        }
        if !observe.is_empty() {
            let mut names: Vec<&str> = observe.iter().map(|(k, _)| k.as_str()).collect();
            names.sort_unstable();
            say(format!(
                "    promotion held: observe-only instance(s) {}",
                py_str_list(&names)
            ));
        } else if site.step.is_none()
            && with_soft_steps.contains(&(site.workflow.clone(), site.job.clone()))
        {
            say(
                "    promotion held: the job still has soft steps; they are promoted first"
                    .to_string(),
            );
        } else if !greens.is_empty() && greens.iter().all(|g| *g >= promote) {
            say(format!(
                "    promote: {promote} consecutive green main run(s) on every instance; {}",
                promote_edit(site)
            ));
        }
    }
    let failures: Vec<(&J, &String)> = jobs_cache
        .iter()
        .filter_map(|(rid, got)| got.as_ref().err().map(|e| (rid, e)))
        .collect();
    for (rid, e) in &failures {
        say(format!(
            "soft-job hosted: run {} NOT-MEASURED: {e}",
            py::py_str(Some(rid))
        ));
    }
    if failed > 0 {
        say(format!(
            "soft-job hosted FAIL: {failed} soft site(s) broke their promise"
        ));
        return (EXIT_FAIL, out);
    }
    if unread > 0 || !failures.is_empty() || read_any == 0 {
        let what = if read_any == 0 {
            "nothing was read".to_string()
        } else {
            format!("{unread} site(s) could not be read")
        };
        say(format!("soft-job hosted NOT-MEASURED: {what}"));
        return (EXIT_NOT_MEASURED, out);
    }
    say("soft-job hosted: every declared site within its promise".to_string());
    (EXIT_OK, out)
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const FX: &str = ".github/workflows/fx.yml";

const FIXTURE_WF: &str = "name: Fixture\non:\n  push:\n    branches: [main]\njobs:\n  plain:\n    name: plain (${{ matrix.os }})\n    runs-on: ${{ matrix.os }}\n    continue-on-error: true\n    strategy:\n      matrix:\n        include:\n          - os: ubuntu-22.04\n          - os: windows-latest\n    steps:\n      - name: build\n        run: cargo build\n      - name: observed probe\n        continue-on-error: true\n        run: |\n          # what the probe asks\n          bash probe.sh\n      - name: settled\n        continue-on-error: false\n        run: bash settled.sh\n  packed:\n    runs-on: ubuntu-22.04\n    strategy:\n      matrix:\n        arch: [x64, x86]\n    steps:\n      - name: dry run\n        run: cargo publish --dry-run || echo \"::warning::dry run failed\"\n";

fn jd(items: Vec<(&str, J)>) -> J {
    J::Dict(items.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

/// `_fixture_decls`.
fn fixture_decls() -> J {
    let d = |job: &str, step: Option<&str>, kind: &str, extra: Vec<(&str, J)>| -> J {
        let mut base = jd(vec![
            ("workflow", J::s(FX)),
            ("job", J::s(job)),
            ("step", step.map_or(J::Null, J::s)),
            ("kind", J::s(kind)),
            (
                "why_soft",
                J::s("a fixture site, soft while it is brought up"),
            ),
            (
                "gate_when",
                J::s("two consecutive green main runs on every row"),
            ),
            ("promote_after_green", J::Int(2)),
            ("allowed_consecutive_red", J::Int(1)),
            ("declared", J::s("2026-11-21")),
            ("expires", J::s("2026-12-21")),
        ]);
        for (k, v) in extra {
            base.set(k, v);
        }
        base
    };
    jd(vec![
        ("about", J::s("fixture")),
        (
            "sites",
            J::List(vec![
                d("plain", None, KIND_COE, vec![]),
                d(
                    "plain",
                    Some("observed probe"),
                    KIND_COE,
                    vec![(
                        "observe_only",
                        jd(vec![(
                            "plain (windows-latest)",
                            J::s("a fixture row observed only, for the arm"),
                        )]),
                    )],
                ),
                d("packed", Some("dry run"), KIND_SWALLOW, vec![]),
            ]),
        ),
    ])
}

/// The declarations of a fixture document, to edit.
fn sites_mut(doc: &mut J) -> &mut Vec<J> {
    match doc {
        J::Dict(items) => match items.iter_mut().find(|(k, _)| k == "sites") {
            Some((_, J::List(sites))) => sites,
            _ => panic!("a fixture document has its sites"),
        },
        _ => panic!("a fixture document is a dict"),
    }
}

/// `del d[key]`.
fn remove(decl: &mut J, key: &str) {
    if let J::Dict(items) = decl {
        items.retain(|(k, _)| k != key);
    }
}

/// The arms of the selftest: each its name, whether it held and what it read, if it says.
type Arms = Vec<(String, bool, Option<String>)>;

fn arm(arms: &mut Arms, name: &str, ok: bool, detail: impl std::fmt::Debug) {
    arms.push((name.to_string(), ok, Some(format!("{detail:?}"))));
}

/// An arm that says nothing of what it read.
fn bare(arms: &mut Arms, name: &str, ok: bool) {
    arms.push((name.to_string(), ok, None));
}

fn texts_of(wf: &str) -> BTreeMap<String, String> {
    BTreeMap::from([(FX.to_string(), wf.to_string())])
}

/// `_selftest_static`.
fn selftest_static(arms: &mut Arms) {
    let today = days_from_civil(2026, 11, 21);
    let run = |doc: &J, wf: &str, when: i64| check(&texts_of(wf), Some(doc), when).0;
    let has = |problems: &[String], word: &str| problems.iter().any(|p| p.starts_with(word));

    let got = run(&fixture_decls(), FIXTURE_WF, today);
    arm(
        arms,
        "control: a declared tree is clean",
        got.is_empty(),
        &got,
    );
    let scan = scan_tree(&texts_of(FIXTURE_WF));
    let key = |job: &str, step: Option<&str>, kind: &str| -> Key {
        [
            Some(FX.to_string()),
            Some(job.to_string()),
            step.map(str::to_string),
            Some(kind.to_string()),
        ]
    };
    let site = scan.site(&key("plain", None, KIND_COE));
    arm(
        arms,
        "a job-level site carries its line",
        site.is_some_and(|s| s.line == 9),
        site,
    );
    arm(
        arms,
        "a matrix of include rows renders the job's names",
        site.is_some_and(|s| {
            s.instances.as_deref()
                == Some(
                    &[
                        "plain (ubuntu-22.04)".to_string(),
                        "plain (windows-latest)".to_string(),
                    ][..],
                )
        }),
        site,
    );
    let packed = scan.site(&key("packed", Some("dry run"), KIND_SWALLOW));
    arm(
        arms,
        "an axis matrix and no name render as key (value)",
        packed.is_some_and(|s| {
            s.instances.as_deref()
                == Some(&["packed (x64)".to_string(), "packed (x86)".to_string()][..])
        }),
        packed,
    );
    let probe = scan.site(&key("plain", Some("observed probe"), KIND_COE));
    arm(
        arms,
        "a step's anchor is its script's first line",
        probe.is_some_and(|s| s.anchor.as_deref() == Some("# what the probe asks")),
        probe,
    );
    arm(
        arms,
        "continue-on-error: false is no site",
        scan.sites.len() == 3,
        &scan.sites,
    );

    let mut doc = fixture_decls();
    sites_mut(&mut doc).remove(2);
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "UNDECLARED: a soft site with no entry",
        has(&got, "UNDECLARED"),
        &got,
    );

    let mut doc = fixture_decls();
    let mut extra = sites_mut(&mut doc)[0].clone();
    extra.set("job", J::s("settled-job"));
    sites_mut(&mut doc).push(extra);
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "ORPHAN: an entry with no site",
        has(&got, "ORPHAN"),
        &got,
    );

    let mut doc = fixture_decls();
    let twin = sites_mut(&mut doc)[0].clone();
    sites_mut(&mut doc).push(twin);
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "DUPLICATE: two entries of one site",
        has(&got, "DUPLICATE"),
        &got,
    );

    let mut doc = fixture_decls();
    remove(&mut sites_mut(&mut doc)[0], "gate_when");
    let got = run(&doc, FIXTURE_WF, today);
    arm(arms, "FIELD: a missing field", has(&got, "FIELD"), &got);
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[0].set("allowed_consecutive_red", J::Bool(true));
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "FIELD: a bool is not a count",
        has(&got, "FIELD"),
        &got,
    );
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[0].set("expire", J::s("2026-12-01"));
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "FIELD: a field this file does not know",
        has(&got, "FIELD"),
        &got,
    );
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[0].set("why_soft", J::s("soft"));
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "FIELD: prose too short to be a reason",
        has(&got, "FIELD"),
        &got,
    );

    let mut doc = fixture_decls();
    sites_mut(&mut doc)[2].set("kind", J::s(KIND_COE));
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "KIND: the swallow declared as continue-on-error",
        has(&got, "KIND"),
        &got,
    );

    let after = days_from_civil(2026, 12, 22);
    let got = run(&fixture_decls(), FIXTURE_WF, after);
    arm(arms, "EXPIRED: past the expiry", has(&got, "EXPIRED"), &got);
    let mut doc = fixture_decls();
    let renewal = |why: &str| {
        J::List(vec![jd(vec![
            ("on", J::s("2026-12-20")),
            ("until", J::s("2027-01-20")),
            ("why", J::s(why)),
        ])])
    };
    for decl in sites_mut(&mut doc).iter_mut() {
        decl.set(
            "renewals",
            renewal("the fix is under review, two runs pending"),
        );
    }
    let got = run(&doc, FIXTURE_WF, after);
    arm(
        arms,
        "a renewal with a reason extends the term",
        got.is_empty(),
        &got,
    );
    sites_mut(&mut doc)[0].set("renewals", renewal(""));
    let got = run(&doc, FIXTURE_WF, after);
    arm(
        arms,
        "TERM: a renewal with no reason",
        has(&got, "TERM"),
        &got,
    );
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[0].set(
        "renewals",
        J::List(vec![jd(vec![
            ("on", J::s("2026-12-20")),
            ("until", J::s("2026-12-01")),
            ("why", J::s("a renewal that shortens the term")),
        ])]),
    );
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "TERM: a renewal that does not extend",
        has(&got, "TERM"),
        &got,
    );
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[0].set("expires", J::s("2027-03-01"));
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "TERM: a term past the maximum",
        has(&got, "TERM"),
        &got,
    );

    let nameless = FIXTURE_WF.replace(
        "      - name: observed probe\n        continue-on-error: true\n",
        "      - continue-on-error: true\n",
    );
    let got = run(&fixture_decls(), &nameless, today);
    arm(
        arms,
        "NAMELESS: a soft step with no name",
        has(&got, "NAMELESS") && !has(&got, "READERS"),
        &got,
    );
    let shared = FIXTURE_WF.replace(
        "      - name: settled\n        continue-on-error: false\n        run: bash settled.sh\n",
        "      - name: settled\n        run: |\n          # what the probe asks\n          true\n",
    );
    let got = run(&fixture_decls(), &shared, today);
    arm(
        arms,
        "UNREADABLE: two steps of a job share a log anchor",
        has(&got, "UNREADABLE"),
        &got,
    );
    let mut doc = fixture_decls();
    sites_mut(&mut doc)[1].set(
        "observe_only",
        jd(vec![(
            "plain (macos-latest)",
            J::s("a row the job does not have, for the arm"),
        )]),
    );
    let got = run(&doc, FIXTURE_WF, today);
    arm(
        arms,
        "UNREADABLE: an observe-only key that is no instance",
        has(&got, "UNREADABLE"),
        &got,
    );
    let hidden = FIXTURE_WF.replace(
        "          bash probe.sh\n",
        "          bash probe.sh\n          cat <<EOF\n          continue-on-error: true\n          EOF\n",
    );
    let got = run(&fixture_decls(), &hidden, today);
    arm(
        arms,
        "READERS: a soft line the parse does not see",
        has(&got, "READERS"),
        &got,
    );
    let expr = FIXTURE_WF.replace(
        "        continue-on-error: false\n",
        "        continue-on-error: ${{ matrix.os == 'x' }}\n",
    );
    let got = run(&fixture_decls(), &expr, today);
    arm(
        arms,
        "an expression value is a site",
        has(&got, "UNDECLARED") && !has(&got, "READERS"),
        &got,
    );
    let got = check(&BTreeMap::new(), Some(&fixture_decls()), today).0;
    arm(arms, "EMPTY: no workflow read", has(&got, "EMPTY"), &got);

    let ci = format!("{WORKFLOWS_DIR}/ci.yml");
    let sizes = |files: &[(&str, usize)]| -> BTreeMap<String, usize> {
        files
            .iter()
            .map(|&(rel, size)| (rel.to_string(), size))
            .collect()
    };
    let nightly = format!("{WORKFLOWS_DIR}/nightly.yml");
    let got = oversize(&sizes(&[
        (ci.as_str(), 431_179),
        (nightly.as_str(), 93_582),
    ]));
    arm(
        arms,
        "control: workflow files under the size ceiling",
        got.is_empty(),
        &got,
    );
    let got = oversize(&sizes(&[(ci.as_str(), WORKFLOW_SIZE_CEILING)]));
    arm(
        arms,
        "control: a workflow file at the size ceiling exactly",
        got.is_empty(),
        &got,
    );
    let got = oversize(&sizes(&[
        (ci.as_str(), WORKFLOW_SIZE_CEILING + 1),
        (FX, 10_000),
    ]));
    arm(
        arms,
        "OVERSIZE: a workflow file one byte over the ceiling, and only it",
        got.len() == 1
            && got[0].starts_with(&format!("OVERSIZE {ci}: 480,001 bytes"))
            && got[0].contains("31,999 bytes under GitHub's limit"),
        &got,
    );
    let got = oversize(&sizes(&[(ci.as_str(), 517_361)]));
    arm(
        arms,
        "OVERSIZE: a workflow file past GitHub's limit says no run starts",
        got.len() == 1
            && got[0].contains("517,361 bytes")
            && got[0].contains("no run of it starts"),
        &got,
    );
    let a = format!("{WORKFLOWS_DIR}/a.yml");
    let b = format!("{WORKFLOWS_DIR}/b.yaml");
    let got = oversize(&sizes(&[(b.as_str(), 500_000), (a.as_str(), 490_000)]));
    let named: Vec<&str> = got
        .iter()
        .map(|p| p.split_once(':').map_or(p.as_str(), |(head, _)| head))
        .collect();
    arm(
        arms,
        "OVERSIZE: each workflow file over the ceiling is named, in path order",
        named == [format!("OVERSIZE {a}"), format!("OVERSIZE {b}")],
        &got,
    );

    let px = format!("{WORKFLOWS_DIR}/push.yml");
    let one = |text: String| -> BTreeMap<String, String> { BTreeMap::from([(px.clone(), text)]) };
    let base = vec![
        push_job("a", Some(20), None, None, Some("[0, 1]")),
        push_job("b", Some(30), None, None, None),
        push_job("c", Some(30), None, None, None),
        push_job("d", Some(30), None, None, None),
        push_job("g", Some(30), None, None, None),
        push_job("e", Some(5), Some("a"), Some("${{ !cancelled() }}"), None),
        push_job(
            "f",
            Some(10),
            Some("[a, b, c, d, e, g]"),
            Some("always()"),
            None,
        ),
    ];
    let with = |extra: String| -> Vec<String> {
        let mut jobs = base.clone();
        jobs.push(extra);
        jobs
    };
    let got = push_load(&one(push_wf(&base, PUSH_ON)));
    arm(
        arms,
        "control: a push of six runners at once and a 40-minute chain",
        got == (Vec::new(), 6, 40),
        &got,
    );
    let got = push_load(&one(push_wf(
        &with(push_job("h", Some(30), None, None, None)),
        PUSH_ON,
    )));
    arm(
        arms,
        "PUSH_JOBS: a seventh job a push starts beside the others",
        got.0.len() == 1
            && got.0[0].starts_with("PUSH_JOBS a push to main can hold 7 runners")
            && got.0[0].contains(&format!("({px} 7)")),
        &got,
    );
    let got = push_load(&one(push_wf(
        &with(push_job("h", Some(30), Some("b"), None, None)),
        PUSH_ON,
    )));
    arm(
        arms,
        "control: a job that waits for another holds no runner beside it, at 60 minutes exactly",
        got == (Vec::new(), 6, 60),
        &got,
    );
    let nightly_too =
        "  push:\n    branches: [main]\n  workflow_dispatch:\n    inputs:\n      night:\n        \
                       type: boolean\n";
    let got = push_load(&one(push_wf(
        &with(push_job("h", Some(30), None, Some(NIGHTLY_RUN), None)),
        nightly_too,
    )));
    arm(
        arms,
        "control: a job of the night alone is not counted",
        got == (Vec::new(), 6, 40),
        &got,
    );
    let got = push_load(&one(push_wf(
        &with(push_job("h", Some(30), None, None, None)),
        nightly_too,
    )));
    arm(
        arms,
        "PUSH_JOBS: a job that names neither run is counted",
        got.0.len() == 1 && got.0[0].starts_with("PUSH_JOBS a push to main can hold 7"),
        &got,
    );
    let mut texts = one(push_wf(&base, PUSH_ON));
    texts.insert(
        format!("{WORKFLOWS_DIR}/night.yml"),
        push_wf(
            &[
                push_job("n1", Some(30), None, None, None),
                push_job("n2", Some(30), None, None, None),
            ],
            "  schedule:\n    - cron: \"13 0 * * *\"\n",
        ),
    );
    texts.insert(
        format!("{WORKFLOWS_DIR}/tags.yml"),
        push_wf(
            &[push_job("t1", Some(30), None, None, None)],
            "  push:\n    tags: ['v*']\n",
        ),
    );
    texts.insert(
        format!("{WORKFLOWS_DIR}/side.yml"),
        push_wf(
            &[push_job("s1", Some(30), None, None, None)],
            "  push:\n    branches: [next]\n",
        ),
    );
    let got = push_load(&texts);
    arm(
        arms,
        "control: workflows a push to main does not start are not counted",
        got == (Vec::new(), 6, 40),
        &got,
    );
    let py2 = format!("{WORKFLOWS_DIR}/push2.yml");
    let mut texts = one(push_wf(&base, PUSH_ON));
    texts.insert(
        py2.clone(),
        push_wf(&[push_job("p", Some(5), None, None, None)], PUSH_ON),
    );
    let got = push_load(&texts);
    arm(
        arms,
        "PUSH_JOBS: the workflows a push starts are summed",
        got.0.len() == 1
            && got.0[0].contains(&format!("can hold 7 runners at once ({px} 6, {py2} 1)")),
        &got,
    );
    let slow: Vec<String> = base
        .iter()
        .map(|j| j.replace("timeout-minutes: 5\n", "timeout-minutes: 45\n"))
        .collect();
    let got = push_load(&one(push_wf(&slow, PUSH_ON)));
    arm(
        arms,
        "PUSH_TIME: a chain past 60 minutes is named job by job",
        got.0.len() == 1
            && got.0[0].starts_with(&format!("PUSH_TIME {px}: "))
            && got.0[0].contains("is 75 min (a -> e -> f)"),
        &got,
    );
    let mut bare = vec![push_job("b", None, None, None, None)];
    bare.extend(base.iter().filter(|j| !j.starts_with("  b:")).cloned());
    let got = push_load(&one(push_wf(&bare, PUSH_ON)));
    arm(
        arms,
        "PUSH_TIME: a job with no timeout counts GitHub's 360 minutes",
        got.0.len() == 1
            && got.0[0].contains("is 370 min (b -> f)")
            && got.0[0].contains("GitHub's 360"),
        &got,
    );
    let mut loose = vec![push_job(
        "a",
        Some(20),
        None,
        None,
        Some("${{ fromJSON('[0, 1]') }}"),
    )];
    loose.extend(base.iter().skip(1).cloned());
    let got = push_load(&one(push_wf(&loose, PUSH_ON)));
    arm(
        arms,
        "PUSH_JOBS: a matrix this reader cannot expand is named",
        got.0.len() == 1 && got.0[0].starts_with(&format!("PUSH_JOBS {px} [a]: a matrix")),
        &got,
    );
    let got = push_load(&one(push_wf(
        &[
            push_job("x", Some(5), Some("y"), None, None),
            push_job("y", Some(5), Some("x"), None, None),
        ],
        PUSH_ON,
    )));
    arm(
        arms,
        "PUSH_JOBS: a cycle of needs is named",
        got.0.len() == 1
            && got.0[0].starts_with(&format!("PUSH_JOBS {px}: job "))
            && got.0[0].contains("is on a cycle of `needs`"),
        &got,
    );
}

/// `_push_wf`'s default trigger: a push to main.
const PUSH_ON: &str = "  push:\n    branches: [main]\n";

/// `_push_wf`: a workflow of the jobs' texts, started by `on`.
fn push_wf(jobs: &[String], on: &str) -> String {
    format!("name: Push\non:\n{on}jobs:\n{}", jobs.concat())
}

/// `_push_job`: one job's text; `needs` and `matrix` are YAML as written.
fn push_job(
    key: &str,
    minutes: Option<i64>,
    needs: Option<&str>,
    cond: Option<&str>,
    matrix: Option<&str>,
) -> String {
    let mut text = format!("  {key}:\n    runs-on: ubuntu-22.04\n");
    if let Some(minutes) = minutes {
        text.push_str(&format!("    timeout-minutes: {minutes}\n"));
    }
    if let Some(needs) = needs {
        text.push_str(&format!("    needs: {needs}\n"));
    }
    if let Some(cond) = cond {
        text.push_str(&format!("    if: {cond}\n"));
    }
    if let Some(matrix) = matrix {
        text.push_str(&format!(
            "    strategy:\n      matrix:\n        shard: {matrix}\n"
        ));
    }
    text
}

/// `_api_job`.
fn api_job(jid: i64, name: &str, conclusion: &str, steps: &[(&str, &str)], started: bool) -> J {
    jd(vec![
        ("id", J::Int(jid)),
        ("name", J::s(name)),
        ("status", J::s("completed")),
        ("conclusion", J::s(conclusion)),
        (
            "runner_name",
            if started {
                J::s("GitHub Actions 1")
            } else {
                J::Null
            },
        ),
        (
            "steps",
            J::List(
                steps
                    .iter()
                    .map(|(n, c)| {
                        jd(vec![
                            ("name", J::s(*n)),
                            ("status", J::s("completed")),
                            ("conclusion", J::s(*c)),
                        ])
                    })
                    .collect(),
            ),
        ),
        ("started_at", J::s("2026-11-21T00:00:00Z")),
        ("completed_at", J::s("2026-11-21T00:10:00Z")),
    ])
}

/// `_log`: a job log of these lines, stamped as the API serves it.
fn log_of(body: &[&str]) -> Vec<String> {
    let mut raw = String::from("\u{feff}");
    for (n, line) in body.iter().enumerate() {
        raw.push_str(&format!("2026-11-21T05:20:{n:02}.0000000Z {line}\r\n"));
    }
    normalize_log(raw.as_bytes())
}

/// `_selftest_hosted`.
fn selftest_hosted(arms: &mut Arms) -> Result<(), String> {
    let scan = scan_tree(&texts_of(FIXTURE_WF));
    let find = |job: &str, step: Option<&str>, kind: &str| -> Result<Site, String> {
        let key: Key = [
            Some(FX.to_string()),
            Some(job.to_string()),
            step.map(str::to_string),
            Some(kind.to_string()),
        ];
        scan.site(&key)
            .cloned()
            .ok_or_else(|| format!("KeyError({})", key_repr(&key)))
    };
    let job_site = find("plain", None, KIND_COE)?;
    let step_site = find("plain", Some("observed probe"), KIND_COE)?;
    let swallow = find("packed", Some("dry run"), KIND_SWALLOW)?;
    let no_log = |_: &J| -> Result<Vec<String>, String> { Err("no log in this arm".to_string()) };
    let reading = |site: &Site, job: &J| read_site(site, Some(job), &mut no_log.clone()).0;

    bare(
        arms,
        "job-level: failure is red",
        reading(&job_site, &api_job(1, "x", "failure", &[], true)) == RED,
    );
    bare(
        arms,
        "job-level: success is green",
        reading(&job_site, &api_job(1, "x", "success", &[], true)) == GREEN,
    );
    bare(
        arms,
        "job-level: skipped did not run",
        reading(&job_site, &api_job(1, "x", "skipped", &[], true)) == NOT_RUN,
    );
    bare(
        arms,
        "job-level: cancelled before it started did not run",
        reading(&job_site, &api_job(1, "x", "cancelled", &[], false)) == NOT_RUN,
    );
    bare(
        arms,
        "job-level: a row whose every step was skipped did not run",
        reading(
            &job_site,
            &api_job(
                1,
                "x",
                "success",
                &[("Set up job", "success"), ("build", "skipped")],
                true,
            ),
        ) == NOT_RUN,
    );
    bare(
        arms,
        "job-level: an unknown conclusion is unread",
        reading(&job_site, &api_job(1, "x", "stale", &[], true)) == UNREAD,
    );

    let masked = log_of(&[
        "##[group]Run cargo build",
        "ok",
        "##[endgroup]",
        "##[group]Run # what the probe asks",
        "probe: FAIL",
        "##[error]Process completed with exit code 1.",
        "Post job cleanup.",
        "##[warning]Node.js 20 is deprecated.",
    ]);
    let job = api_job(
        2,
        "plain (ubuntu-22.04)",
        "success",
        &[("build", "success"), ("observed probe", "success")],
        true,
    );
    let got = read_site(&step_site, Some(&job), &mut |_| Ok(masked.clone()));
    arm(
        arms,
        "step-level: a step the API calls success is red by its log",
        got.0 == RED,
        &got,
    );
    let clean = log_of(&[
        "##[group]Run # what the probe asks",
        "probe: PASS",
        "Post job cleanup.",
        "##[error]a post step",
    ]);
    let got = read_site(&step_site, Some(&job), &mut |_| Ok(clean.clone()));
    arm(
        arms,
        "step-level: the section ends before the post steps",
        got.0 == GREEN,
        &got,
    );
    let other = log_of(&["##[group]Run something else"]);
    let got = read_site(&step_site, Some(&job), &mut |_| Ok(other.clone()));
    arm(
        arms,
        "step-level: a missing anchor is unread, never green",
        got.0 == UNREAD,
        &got,
    );
    bare(
        arms,
        "step-level: a log that cannot be fetched is unread",
        reading(&step_site, &job) == UNREAD,
    );
    let skipped = api_job(
        2,
        "plain (ubuntu-22.04)",
        "success",
        &[("observed probe", "skipped")],
        true,
    );
    bare(
        arms,
        "step-level: a skipped step did not run",
        reading(&step_site, &skipped) == NOT_RUN,
    );
    let pjob = api_job(
        3,
        "packed (x64)",
        "success",
        &[("dry run", "success")],
        true,
    );
    let warned = log_of(&[
        "##[group]Run cargo publish --dry-run || echo \"::warning::dry run failed\"",
        "##[warning]dry run failed",
    ]);
    let got = read_site(&swallow, Some(&pjob), &mut |_| Ok(warned.clone()));
    arm(
        arms,
        "swallow: a warning in its section is red",
        got.0 == RED,
        &got,
    );

    let cases: [(&[&str], i64, &str); 7] = [
        (&[RED, GREEN], 1, "OK"),
        (&[RED, RED, GREEN], 1, "FAIL"),
        (&[GREEN, RED, RED], 0, "FAIL"),
        (&[GREEN, GREEN, RED, RED], 0, "OK"),
        (&[RED, UNREAD, RED], 2, "UNREAD"),
        (&[RED, RED, UNREAD], 1, "FAIL"),
        (&[], 1, "NOT-READ"),
    ];
    for (readings, allowance, want) in cases {
        let got = judge(readings, allowance, 2);
        let shown = if readings.is_empty() {
            "(none)".to_string()
        } else {
            readings.concat()
        };
        arm(
            arms,
            &format!("judge {shown} allowing {allowance}: {want}"),
            got.0 == want,
            &got,
        );
    }

    let entries = vec![
        (
            job_site.clone(),
            jd(vec![
                ("allowed_consecutive_red", J::Int(0)),
                ("promote_after_green", J::Int(2)),
            ]),
        ),
        (
            step_site.clone(),
            jd(vec![
                ("allowed_consecutive_red", J::Int(0)),
                ("promote_after_green", J::Int(2)),
                (
                    "observe_only",
                    jd(vec![(
                        "plain (windows-latest)",
                        J::s("observed only in this arm"),
                    )]),
                ),
            ]),
        ),
    ];
    let runs = BTreeMap::from([(
        FX.to_string(),
        vec![jd(vec![("id", J::Int(11))]), jd(vec![("id", J::Int(10))])],
    )]);
    let jobs = |prefix: i64, windows: &str| -> Vec<J> {
        vec![
            api_job(
                prefix,
                "plain (ubuntu-22.04)",
                "success",
                &[("observed probe", "success")],
                true,
            ),
            api_job(
                prefix + 1,
                "plain (windows-latest)",
                windows,
                &[("observed probe", "success")],
                true,
            ),
        ]
    };
    let logs: BTreeMap<i64, Vec<String>> = [100, 101, 200, 201]
        .into_iter()
        .map(|jid| {
            let said = if jid % 2 == 0 {
                "PASS"
            } else {
                "##[error]exit 1"
            };
            (jid, log_of(&["##[group]Run # what the probe asks", said]))
        })
        .collect();
    let report = |jobs_by_run: &BTreeMap<i64, Result<Vec<J>, String>>, ents: &[(Site, J)]| {
        let mut fetch_jobs = |rid: &J| -> Result<Vec<J>, String> {
            let J::Int(rid) = rid else {
                return Err("no such run".to_string());
            };
            jobs_by_run
                .get(rid)
                .cloned()
                .unwrap_or_else(|| Err(format!("KeyError({rid})")))
        };
        let mut fetch_log = |jid: &J| -> Result<Vec<String>, String> {
            match jid {
                J::Int(n) if logs.contains_key(n) => Ok(logs[n].clone()),
                other => Err(format!("job {}: no log", py::py_str(Some(other)))),
            }
        };
        hosted_report(ents, &runs, &mut fetch_jobs, &mut fetch_log)
    };
    let green = BTreeMap::from([
        (11, Ok(jobs(100, "success"))),
        (10, Ok(jobs(100, "success"))),
    ]);
    let (rc, text) = report(&green, &entries[..1]);
    arm(
        arms,
        "hosted: two green runs promote a site",
        rc == EXIT_OK && text.contains("promote:"),
        &text,
    );
    let (rc, text) = report(&green, &entries);
    arm(
        arms,
        "hosted: an observe-only row is shown, never fails, and holds the promotion",
        rc == EXIT_OK && text.contains("OBSERVED") && text.contains("observe-only instance"),
        &text,
    );
    arm(
        arms,
        "hosted: a job with a soft step holds the job's own promotion",
        text.contains("still has soft steps") && !text.contains("promote:"),
        &text,
    );
    let red = BTreeMap::from([
        (11, Ok(jobs(200, "failure"))),
        (10, Ok(jobs(100, "success"))),
    ]);
    let (rc, text) = report(&red, &entries);
    arm(
        arms,
        "hosted: a red past the allowance fails",
        rc == EXIT_FAIL && text.contains("FAIL"),
        &text,
    );
    let down: BTreeMap<i64, Result<Vec<J>, String>> = BTreeMap::from([
        (11, Err("network down".to_string())),
        (10, Err("network down".to_string())),
    ]);
    let (rc, text) = report(&down, &entries);
    arm(
        arms,
        "hosted: an unreadable run is NOT-MEASURED, never a pass",
        rc == EXIT_NOT_MEASURED,
        &text,
    );
    let empty = BTreeMap::from([(11, Ok(Vec::new())), (10, Ok(Vec::new()))]);
    let (rc, text) = report(&empty, &entries);
    arm(
        arms,
        "hosted: a reading of nothing is NOT-MEASURED",
        rc == EXIT_NOT_MEASURED,
        &text,
    );
    Ok(())
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut arms = Arms::new();
    selftest_static(&mut arms);
    let ran = selftest_hosted(&mut arms);
    for (name, ok, detail) in &arms {
        report.out(format!("  {}  {name}", if *ok { "ok " } else { "BAD" }));
        if let (false, Some(detail)) = (ok, detail) {
            report.out(format!("        read: {detail}"));
        }
    }
    if let Err(e) = ran {
        report.out(format!(
            "soft-job gate selftest FAIL: an arm could not run ({e})"
        ));
        report.code = EXIT_FAIL;
        return report;
    }
    let bad = arms.iter().filter(|(_, ok, _)| !ok).count();
    report.out(format!(
        "soft-job gate selftest: {}/{} arm(s) behaved as claimed",
        arms.len() - bad,
        arms.len()
    ));
    report.code = if bad > 0 || arms.is_empty() {
        EXIT_FAIL
    } else {
        EXIT_OK
    };
    report
}

// ---------------------------------------------------------------------------------------------
// The gate.

/// `str.isdigit()` of an argument, of ASCII digits.
fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn usage() -> Report {
    let mut report = Report::default();
    report.err(
        "usage: soft_job_gate.py --check [--today YYYY-MM-DD] | --selftest | --hosted <run-id>... \
         | --hosted-last [N]",
    );
    report.code = EXIT_USAGE;
    report
}

/// A hosted mode, which reads GitHub's API and stays with the script.
fn refuse(mode: &str) -> Report {
    let mut report = Report::default();
    report.err(format!(
        "soft_job_gate.py: error: {mode} is served by scripts/lib/soft_job_gate.py"
    ));
    report.code = EXIT_USAGE;
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SoftJobGate;

/// The gate.
pub struct SoftJobGate;

impl Gate for SoftJobGate {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/soft_job_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check(&self, cx: &Context) -> Report {
        run_check(cx, today_utc(cx.tracer()))
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
        match argv[..] {
            ["--selftest"] => selftest(),
            ["--check"] => run_check(cx, today_utc(cx.tracer())),
            ["--check", "--today", day] => match date_str(day) {
                Some(day) => run_check(cx, day),
                None => usage(),
            },
            ["--hosted", ref ids @ ..] if !ids.is_empty() && ids.iter().copied().all(is_digits) => {
                refuse("--hosted")
            }
            ["--hosted-last"] => refuse("--hosted-last"),
            ["--hosted-last", n] if is_digits(n) && py::int(n).is_some_and(|n| n > 0) => {
                refuse("--hosted-last")
            }
            _ => usage(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "soft_job_gate");
    }

    fn arms_of(f: impl FnOnce(&mut Arms)) -> Arms {
        let mut arms = Arms::new();
        f(&mut arms);
        arms
    }

    fn all_hold(arms: &Arms) {
        for (name, ok, detail) in arms {
            assert!(ok, "{name}: read {detail:?}");
        }
    }

    #[test]
    fn soft_job_gate_static_arms_hold() {
        let arms = arms_of(selftest_static);
        assert_eq!(arms.len(), 41);
        all_hold(&arms);
    }

    #[test]
    fn soft_job_gate_hosted_arms_hold() {
        let mut arms = Arms::new();
        assert_eq!(selftest_hosted(&mut arms), Ok(()));
        assert_eq!(arms.len(), 25);
        all_hold(&arms);
    }

    #[test]
    fn soft_job_gate_selftest_counts_every_arm() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("soft-job gate selftest: 66/66 arm(s) behaved as claimed\n"));
        assert!(report
            .stdout
            .starts_with("  ok   control: a declared tree is clean\n"));
    }

    #[test]
    fn soft_job_gate_words_a_duplicate_and_a_kind_as_python_does() {
        let mut doc = fixture_decls();
        let twin = sites_mut(&mut doc)[2].clone();
        sites_mut(&mut doc).push(twin);
        let got = check(
            &texts_of(FIXTURE_WF),
            Some(&doc),
            days_from_civil(2026, 11, 21),
        )
        .0;
        assert_eq!(
            got,
            ["DUPLICATE ('.github/workflows/fx.yml', 'packed', 'dry run', 'warning-swallow'): declared by entries [3, 4]"]
        );
        let mut doc = fixture_decls();
        sites_mut(&mut doc)[2].set("kind", J::s(KIND_COE));
        let got = check(
            &texts_of(FIXTURE_WF),
            Some(&doc),
            days_from_civil(2026, 11, 21),
        )
        .0;
        assert!(got.contains(
            &"KIND .github/workflows/fx.yml:33 job packed / step 'dry run' (warning-swallow): declared as continue-on-error, but the site is warning-swallow".to_string()
        ), "{got:?}");
    }

    #[test]
    fn soft_job_gate_dates_are_pythons() {
        assert_eq!(
            date_str("2026-11-21").map(iso).as_deref(),
            Some("2026-11-21")
        );
        assert_eq!(date_str("2026-02-29"), None);
        assert_eq!(
            date_str("2024-02-29").map(iso).as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(date_str("2026-11-21\n"), None);
        assert_eq!(
            days_from_civil(2026, 12, 22) - days_from_civil(2026, 11, 21),
            31
        );
    }

    #[test]
    fn soft_job_gate_refuses_the_hosted_modes_and_states_its_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let argv = |a: &[&str]| -> Vec<String> { a.iter().map(|s| s.to_string()).collect() };
        let hosted = GATE.main(&cx, &argv(&["--hosted", "123"]));
        assert_eq!(hosted.code, 2);
        assert_eq!(
            hosted.stderr,
            "soft_job_gate.py: error: --hosted is served by scripts/lib/soft_job_gate.py\n"
        );
        let last = GATE.main(&cx, &argv(&["--hosted-last", "3"]));
        assert_eq!(last.code, 2);
        assert!(last.stderr.contains("--hosted-last is served by"));
        let bad = GATE.main(&cx, &argv(&["--hosted-last", "0"]));
        assert!(bad.stderr.starts_with("usage: soft_job_gate.py --check"));
        let none = GATE.main(&cx, &argv(&[]));
        assert_eq!(none.code, 2);
        assert!(none.stderr.starts_with("usage: "));
    }

    #[test]
    fn soft_job_gate_renders_a_matrix_with_includes_and_excludes() {
        let doc = yaml::safe_load(
            "jobs:\n  j:\n    strategy:\n      matrix:\n        os: [a, b]\n        v: [1, 2]\n        exclude:\n          - os: b\n            v: 2\n        include:\n          - os: a\n            extra: x\n          - os: c\n",
        )
        .unwrap();
        let job = doc.get("jobs").and_then(|j| j.get("j")).unwrap();
        assert_eq!(
            render_instances("j", job),
            Some(vec![
                "j (a, 1, x)".to_string(),
                "j (a, 2, x)".to_string(),
                "j (b, 1)".to_string(),
                "j (c)".to_string()
            ])
        );
    }
}
