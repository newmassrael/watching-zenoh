// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workflow-cache-budget`: every hosted cache key class is declared, owned and budgeted.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! workflow_cache_budget_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. It is run with no argument
//! or with `--selftest` alone.
//!
//! # The rule
//!
//! Every hosted cache key class is declared, owned and budgeted in `.github/cache-classes.json`.
//! Over every cache use in the workflows and the composite actions they call: each use falls in
//! exactly one declared class and each class has a use; the jobs that save a class are its declared
//! owners and the jobs that only read a shared key are its declared readers; a key that names a
//! commit or a run is refused unless its class allows it; and the declared sizes stay under the
//! repository's cache cap.
//!
//! # Differences from the script
//!
//! 1. The workflows and actions are the corpus's `.github/workflows/*.yml` and
//!    `.github/actions/**/action.yml`, not a glob of the disk: a file git ignores is not read.
//! 2. A `generation_suffix` or `stale_patterns` entry is held to the `regex` crate's syntax,
//!    not to Python's `re.compile`, and a refused one is worded with that crate's error. Every
//!    entry the registry carries is valid to both.
//! 3. Any other argument prints `usage: wz-verify workflow_cache_budget_gate [--selftest]`,
//!    the script's `sys.argv[0]` as `run-ci.sh` runs it, whatever path it was run by.
//! 4. A value of a type the script does not expect where it would raise (a workflow that is not
//!    a mapping, a step that is not one) is read as absent, where the script dies.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{self, Y};
use wz_corpus::{Corpus, Tracer};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &["GITHUB_ACTIONS"],
    outside: &["the clock"],
};

pub const REGISTRY: &str = ".github/cache-classes.json";
pub const PRUNE_WORKFLOW: &str = ".github/workflows/cache-prune.yml";
const MAIN_ONLY: &str = "github.ref == 'refs/heads/main'";
/// Every spelling that makes a key move with a commit or a run.
const RUN_SCOPED: [&str; 10] = [
    "github.sha",
    "github.run_id",
    "github.run_number",
    "github.run_attempt",
    "github.event.after",
    "github.event.head_commit",
    "github.event.pull_request.head.sha",
    "github.head_ref",
    "GITHUB_SHA",
    "GITHUB_RUN_ID",
];
const CLASS_FIELDS: [&str; 13] = [
    "id",
    "kind",
    "prefixes",
    "owners",
    "budget_mb",
    "measured_mb",
    "measured_on",
    "churn",
    "generation_suffix",
    "keep",
    "protect",
    "evict_priority",
    "allow_run_scoped",
];
const KINDS: [&str; 2] = ["actions-cache", "rust-cache"];
const CHURN: [&str; 3] = ["pinned", "manifest", "run"];
const TARGET_FRACTION: f64 = 0.85;
const EVICT_JOB: &str = "evict-superseded";
const EVICTING_WORKFLOWS: [&str; 3] = ["ci.yml", "nightly.yml", "platform.yml"];
/// The events whose run on the default branch the eviction job may take: a push, or a workflow's
/// schedule (nightly.yml and platform.yml run on a schedule alone). Neither reaches a pull request.
const MAIN_EVENTS: [&str; 2] = ["push", "schedule"];
const SPEC_OUTPUT: &str = "${{ steps.cache-series.outputs.spec }}";

static EXPR: LazyLock<Re> = LazyLock::new(|| Re::new(r"\$\{\{(.*?)\}\}", pyre::NONE));
static PRIMARY_KEY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\s*steps\.([\w-]+)\.outputs\.cache-primary-key\s*",
        pyre::NONE,
    )
});
static ISO_DATE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\d{4}-\d{2}-\d{2}", pyre::NONE));

// ── Python's view of a value ────────────────────────────────────────────────

const NULL: Y = Y::Null;

/// `d.get(key)`, absent and not a mapping alike read as None.
fn get<'y>(y: &'y Y, key: &str) -> &'y Y {
    y.get(key).unwrap_or(&NULL)
}

/// `key in d`.
fn has(y: &Y, key: &str) -> bool {
    y.get(key).is_some()
}

/// `repr(value)`.
fn repr(y: &Y) -> String {
    match y {
        Y::Str(s) => py_str(s),
        other => other.py_str(),
    }
}

/// The number a value is to `isinstance(v, (int, float))` (a bool is an int to Python).
fn number(y: &Y) -> Option<f64> {
    match y {
        Y::Int(s) | Y::Float(s) => s.parse().ok(),
        Y::Bool(b) => Some(f64::from(u8::from(*b))),
        _ => None,
    }
}

/// Whether `isinstance(v, int)` (a bool included).
fn is_int(y: &Y) -> bool {
    matches!(y, Y::Int(_) | Y::Bool(_))
}

/// The items of a list (or a mapping's keys, as `list()` and `for` read one).
fn items(y: &Y) -> Vec<&Y> {
    match y {
        Y::List(items) => items.iter().collect(),
        Y::Map(items) => items.iter().map(|(k, _)| k).collect(),
        _ => Vec::new(),
    }
}

/// `a == b` as Python compares the values `json.load` and `yaml.safe_load` make: a mapping
/// whatever its order, a number whatever its type.
fn py_eq(a: &Y, b: &Y) -> bool {
    match (a, b) {
        (Y::Map(x), Y::Map(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.iter().any(|(k2, v2)| py_eq(k, k2) && py_eq(v, v2)))
        }
        (Y::List(x), Y::List(y)) => x.len() == y.len() && x.iter().zip(y).all(|(a, b)| py_eq(a, b)),
        (Y::Str(x), Y::Str(y)) => x == y,
        (Y::Null, Y::Null) => true,
        _ => match (number(a), number(b)) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        },
    }
}

/// `str(value)` of what may be absent.
fn s(y: &Y) -> String {
    y.py_str()
}

/// `str(value or "")`.
fn s_or_empty(y: &Y) -> String {
    if y.truthy() {
        y.py_str()
    } else {
        String::new()
    }
}

/// A mapping's items, none for anything else.
fn pairs(y: &Y) -> &[(Y, Y)] {
    match y {
        Y::Map(items) => items,
        _ => &[],
    }
}

/// A string as a value.
fn ys(text: &str) -> Y {
    Y::Str(text.to_string())
}

/// `{k: v, ...}` of string pairs.
fn ymap(entries: &[(&str, &str)]) -> Y {
    Y::Map(entries.iter().map(|(k, v)| (ys(k), ys(v))).collect())
}

fn sorted_repr(set: &BTreeSet<String>) -> String {
    py_str_list(&set.iter().collect::<Vec<_>>())
}

// ── JSON, as `json.loads` builds it ─────────────────────────────────────────

/// Python's `repr` of a float.
pub fn py_float(f: f64) -> String {
    if f.is_nan() {
        return "nan".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let sci = format!("{f:e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if (-4..16).contains(&exp) {
        let point = exp + 1;
        let body = if point <= 0 {
            format!("0.{}{digits}", "0".repeat((-point) as usize))
        } else if point as usize >= digits.len() {
            format!("{digits}{}.0", "0".repeat(point as usize - digits.len()))
        } else {
            format!(
                "{}.{}",
                &digits[..point as usize],
                &digits[point as usize..]
            )
        };
        format!("{sign}{body}")
    } else {
        let m = if digits.len() > 1 {
            format!("{}.{}", &digits[..1], &digits[1..])
        } else {
            digits.clone()
        };
        let e = if exp < 0 {
            format!("-{:02}", -exp)
        } else {
            format!("+{exp:02}")
        };
        format!("{sign}{m}e{e}")
    }
}

/// `format(x, "g")`.
pub fn fmt_g(f: f64) -> String {
    if f == 0.0 {
        return if f.is_sign_negative() {
            "-0".into()
        } else {
            "0".into()
        };
    }
    if !f.is_finite() {
        return py_float(f);
    }
    let sci = format!("{f:.5e}");
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if (-4..6).contains(&exp) {
        let decimals = (5 - exp).max(0) as usize;
        let fixed = format!("{f:.decimals$}");
        if fixed.contains('.') {
            fixed
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        } else {
            fixed
        }
    } else {
        let m = if mantissa.contains('.') {
            mantissa.trim_end_matches('0').trim_end_matches('.')
        } else {
            mantissa
        };
        let e = if exp < 0 {
            format!("-{:02}", -exp)
        } else {
            format!("+{exp:02}")
        };
        format!("{m}e{e}")
    }
}

struct Json<'t> {
    text: &'t [u8],
    at: usize,
}

impl Json<'_> {
    fn ws(&mut self) {
        while self.at < self.text.len()
            && matches!(self.text[self.at], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.at += 1;
        }
    }

    fn fail<T>(&self, what: &str) -> Result<T, String> {
        Err(format!("{what} at char {}", self.at))
    }

    fn eat(&mut self, word: &str) -> bool {
        if self.text[self.at..].starts_with(word.as_bytes()) {
            self.at += word.len();
            true
        } else {
            false
        }
    }

    fn value(&mut self) -> Result<Y, String> {
        self.ws();
        let Some(&c) = self.text.get(self.at) else {
            return self.fail("Expecting value");
        };
        match c {
            b'{' => {
                self.at += 1;
                let mut out: Vec<(Y, Y)> = Vec::new();
                self.ws();
                if self.eat("}") {
                    return Ok(Y::Map(out));
                }
                loop {
                    self.ws();
                    if self.text.get(self.at) != Some(&b'"') {
                        return self.fail("Expecting property name enclosed in double quotes");
                    }
                    let key = self.string()?;
                    self.ws();
                    if !self.eat(":") {
                        return self.fail("Expecting ':' delimiter");
                    }
                    let value = self.value()?;
                    match out
                        .iter_mut()
                        .find(|(k, _)| matches!(k, Y::Str(s) if *s == key))
                    {
                        Some(slot) => slot.1 = value,
                        None => out.push((Y::Str(key), value)),
                    }
                    self.ws();
                    if self.eat(",") {
                        continue;
                    }
                    if self.eat("}") {
                        return Ok(Y::Map(out));
                    }
                    return self.fail("Expecting ',' delimiter");
                }
            }
            b'[' => {
                self.at += 1;
                let mut out = Vec::new();
                self.ws();
                if self.eat("]") {
                    return Ok(Y::List(out));
                }
                loop {
                    out.push(self.value()?);
                    self.ws();
                    if self.eat(",") {
                        continue;
                    }
                    if self.eat("]") {
                        return Ok(Y::List(out));
                    }
                    return self.fail("Expecting ',' delimiter");
                }
            }
            b'"' => Ok(Y::Str(self.string()?)),
            _ if self.eat("true") => Ok(Y::Bool(true)),
            _ if self.eat("false") => Ok(Y::Bool(false)),
            _ if self.eat("null") => Ok(Y::Null),
            _ if self.eat("NaN") => Ok(Y::Float("nan".into())),
            _ if self.eat("Infinity") => Ok(Y::Float("inf".into())),
            _ if self.eat("-Infinity") => Ok(Y::Float("-inf".into())),
            _ => self.number(),
        }
    }

    fn number(&mut self) -> Result<Y, String> {
        let start = self.at;
        let digits = |j: &mut usize, t: &[u8]| {
            let from = *j;
            while *j < t.len() && t[*j].is_ascii_digit() {
                *j += 1;
            }
            *j > from
        };
        let mut j = self.at;
        if self.text.get(j) == Some(&b'-') {
            j += 1;
        }
        if self.text.get(j) == Some(&b'0') {
            j += 1;
        } else if !digits(&mut j, self.text) {
            return self.fail("Expecting value");
        }
        let mut float = false;
        if self.text.get(j) == Some(&b'.') && self.text.get(j + 1).is_some_and(u8::is_ascii_digit) {
            j += 1;
            digits(&mut j, self.text);
            float = true;
        }
        if matches!(self.text.get(j), Some(b'e' | b'E')) {
            let mut k = j + 1;
            if matches!(self.text.get(k), Some(b'+' | b'-')) {
                k += 1;
            }
            if digits(&mut k, self.text) {
                j = k;
                float = true;
            }
        }
        self.at = j;
        let text = std::str::from_utf8(&self.text[start..j]).unwrap_or("0");
        if float {
            Ok(Y::Float(py_float(text.parse::<f64>().unwrap_or(0.0))))
        } else {
            let negative = text.starts_with('-');
            let magnitude = text.trim_start_matches('-').trim_start_matches('0');
            let magnitude = if magnitude.is_empty() { "0" } else { magnitude };
            Ok(Y::Int(if negative && magnitude != "0" {
                format!("-{magnitude}")
            } else {
                magnitude.to_string()
            }))
        }
    }

    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out: Vec<u16> = Vec::new();
        let mut buf = String::new();
        loop {
            let Some(&c) = self.text.get(self.at) else {
                return self.fail("Unterminated string starting");
            };
            match c {
                b'"' => {
                    self.at += 1;
                    buf.push_str(&String::from_utf16_lossy(&out));
                    return Ok(buf);
                }
                b'\\' => {
                    let e = self.text.get(self.at + 1).copied().unwrap_or(b'?');
                    self.at += 2;
                    let ch = match e {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            let hex = self
                                .text
                                .get(self.at..self.at + 4)
                                .and_then(|h| std::str::from_utf8(h).ok())
                                .and_then(|h| u16::from_str_radix(h, 16).ok());
                            let Some(unit) = hex else {
                                return self.fail("Invalid \\uXXXX escape");
                            };
                            self.at += 4;
                            out.push(unit);
                            continue;
                        }
                        _ => return self.fail("Invalid \\escape"),
                    };
                    let mut units = [0u16; 2];
                    out.extend_from_slice(ch.encode_utf16(&mut units));
                }
                _ => {
                    let rest = std::str::from_utf8(&self.text[self.at..]).unwrap_or("");
                    let ch = rest.chars().next().unwrap_or('\u{fffd}');
                    let mut units = [0u16; 2];
                    out.extend_from_slice(ch.encode_utf16(&mut units));
                    self.at += ch.len_utf8().max(1);
                }
            }
        }
    }
}

/// `json.loads(text)`, as a value of the shape `yaml.safe_load` gives (a float carrying the
/// text Python's `str()` writes).
pub fn json_loads(text: &str) -> Result<Y, String> {
    let mut parser = Json {
        text: text.as_bytes(),
        at: 0,
    };
    let value = parser.value()?;
    parser.ws();
    if parser.at != parser.text.len() {
        return parser.fail("Extra data");
    }
    Ok(value)
}

// ── dates ───────────────────────────────────────────────────────────────────

/// Days from 1970-01-01 to a proleptic Gregorian date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// `date.fromisoformat` of a `YYYY-MM-DD` text, as days from the epoch.
fn iso_days(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let num = |r: std::ops::Range<usize>| -> Option<i64> {
        let part = &text[r];
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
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

/// A date of days from the epoch, as `date.isoformat` writes it.
pub fn iso_text(days: i64) -> String {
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

/// Today, in UTC, as days from the epoch, read from the clock through `tracer`.
pub fn today(tracer: &Tracer) -> i64 {
    let secs = tracer
        .now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    (secs / 86_400) as i64
}

// ── the rules ───────────────────────────────────────────────────────────────

/// The documents: each workflow and action, by path.
pub type Docs = BTreeMap<String, Y>;

/// One cache use of a workflow job.
#[derive(Clone, Debug)]
pub struct Row {
    pub file: String,
    pub job: String,
    pub step: String,
    pub owner: String,
    pub kind: &'static str,
    pub template: String,
    pub cond: String,
    pub role: &'static str,
    pub explicit: bool,
    pub paths: String,
}

/// The key's text before its first `${{`.
fn literal_prefix(template: &str) -> &str {
    match template.find("${{") {
        Some(cut) => &template[..cut],
        None => template,
    }
}

fn is_false(value: &Y) -> bool {
    py::strip(&s(value)).to_lowercase() == "false"
}

/// Job name -> its steps, with local composite actions expanded in place.
fn job_steps<'d>(doc: &'d Y, docs: &'d Docs) -> Vec<(String, Vec<&'d Y>)> {
    fn expand<'d>(steps: Vec<&'d Y>, docs: &'d Docs, out: &mut Vec<&'d Y>) {
        for step in steps {
            let uses = s_or_empty(get(step, "uses"));
            if uses.starts_with("./.github/actions/") {
                let path = format!("{}/action.yml", uses[2..].trim_end_matches('/'));
                let comp = docs.get(&path).unwrap_or(&NULL);
                let runs = get(comp, "runs");
                expand(items(get(runs, "steps")), docs, out);
            } else {
                out.push(step);
            }
        }
    }
    let jobs = get(doc, "jobs");
    if !matches!(jobs, Y::Map(_)) {
        return Vec::new();
    }
    pairs(jobs)
        .iter()
        .filter(|(_, job)| matches!(job, Y::Map(_)))
        .map(|(name, job)| {
            let mut out = Vec::new();
            expand(items(get(job, "steps")), docs, &mut out);
            (s(name), out)
        })
        .collect()
}

/// The inputs that decide a rust-cache entry's path list, in one comparable string.
fn rust_cache_paths(w: &Y) -> String {
    let entries = |value: &Y| -> Vec<String> {
        py::splitlines(&s_or_empty(value))
            .into_iter()
            .map(py::strip)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect()
    };
    let mut listed = entries(get(w, "workspaces"));
    if listed.is_empty() {
        listed.push(".".to_string());
    }
    let workspaces: Vec<String> = listed
        .iter()
        .map(|entry| {
            let (root, target) = entry.split_once("->").unwrap_or((entry.as_str(), ""));
            let target = py::strip(target);
            let target = if target.is_empty() { "target" } else { target };
            format!("{} -> {target}", py::strip(root))
        })
        .collect();
    let or_true = |key: &str| {
        w.get(key)
            .map_or("true".to_string(), |v| s(v).to_lowercase())
    };
    format!(
        "workspaces [{}]; cache-targets {}; cache-bin {}; cache-directories {}",
        workspaces.join(", "),
        or_true("cache-targets"),
        or_true("cache-bin"),
        py_str_list(&entries(get(w, "cache-directories")))
    )
}

/// One row per cache use: path, job, role (save|read), key template, condition.
pub fn derive_uses(docs: &Docs) -> Vec<Row> {
    let mut rows = Vec::new();
    for (path, doc) in docs {
        if !path.starts_with(".github/workflows/") {
            continue;
        }
        let base = path.rsplit('/').next().unwrap_or(path);
        for (job, steps) in job_steps(doc, docs) {
            let mut keys_by_id: Vec<(&Y, String)> = Vec::new();
            for step in &steps {
                let uses = s_or_empty(get(step, "uses"));
                let w = get(step, "with");
                if uses.starts_with("actions/cache/restore@") && get(step, "id").truthy() {
                    let key = s_or_empty(get(w, "key"));
                    let id = get(step, "id");
                    match keys_by_id.iter_mut().find(|(k, _)| py_eq(k, id)) {
                        Some(slot) => slot.1 = key,
                        None => keys_by_id.push((id, key)),
                    }
                }
            }
            let resolve = |template: &str| -> String {
                EXPR.sub(template, |m| match PRIMARY_KEY.fullmatch(m.g(1)) {
                    Some(mm) => keys_by_id
                        .iter()
                        .find(|(k, _)| py_eq(k, &ys(mm.g(1))))
                        .map_or_else(|| m.whole().to_string(), |(_, v)| v.clone()),
                    None => m.whole().to_string(),
                })
            };
            for step in &steps {
                let uses = s_or_empty(get(step, "uses"));
                let w = get(step, "with");
                let name = [get(step, "name"), get(step, "id")]
                    .into_iter()
                    .find(|v| v.truthy())
                    .map_or_else(|| uses.clone(), s);
                let mut row = Row {
                    file: base.to_string(),
                    job: job.clone(),
                    step: name,
                    owner: format!("{base}:{job}"),
                    kind: "",
                    template: String::new(),
                    cond: String::new(),
                    role: "",
                    explicit: true,
                    paths: String::new(),
                };
                if uses.starts_with("Swatinem/rust-cache@") {
                    let (shared, key) = (get(w, "shared-key"), get(w, "key"));
                    row.template = if shared.truthy() {
                        format!("v0-rust-{}-", s(shared))
                    } else if key.truthy() {
                        format!("v0-rust-{}-{job}-", s(key))
                    } else {
                        format!("v0-rust-{job}-")
                    };
                    let save_if = get(w, "save-if");
                    row.kind = "rust-cache";
                    row.cond = if matches!(save_if, Y::Null) {
                        String::new()
                    } else {
                        s(save_if)
                    };
                    row.role = if is_false(save_if) { "read" } else { "save" };
                    row.explicit = !matches!(save_if, Y::Null);
                    row.paths = rust_cache_paths(w);
                } else if uses.starts_with("actions/cache/save@") {
                    row.kind = "actions-cache";
                    row.template = resolve(&s_or_empty(get(w, "key")));
                    row.cond = s_or_empty(get(step, "if"));
                    row.role = "save";
                } else if uses.starts_with("actions/cache/restore@") {
                    row.kind = "actions-cache";
                    row.template = s_or_empty(get(w, "key"));
                    row.role = "read";
                } else {
                    continue;
                }
                rows.push(row);
            }
        }
    }
    rows
}

/// The class whose longest prefix starts the key, or why there is none.
fn classify<'r>(template: &str, classes: &[&'r Y]) -> Result<&'r Y, String> {
    let lit = literal_prefix(template);
    let mut best: Vec<(usize, &Y)> = Vec::new();
    for &cls in classes {
        for p in items(get(cls, "prefixes")) {
            let p = s(p);
            if lit.starts_with(&p) {
                best.push((p.chars().count(), cls));
            }
        }
    }
    let Some(top) = best.iter().map(|(n, _)| *n).max() else {
        return Err("matches no declared class".to_string());
    };
    let winners: BTreeSet<String> = best
        .iter()
        .filter(|(n, _)| *n == top)
        .map(|(_, c)| s(get(c, "id")))
        .collect();
    if winners.len() > 1 {
        return Err(format!(
            "matches several classes at the same depth: {}",
            sorted_repr(&winners)
        ));
    }
    Ok(best
        .iter()
        .find(|(n, _)| *n == top)
        .map(|(_, c)| *c)
        .expect("a winner"))
}

fn measured_days(cls: &Y) -> Option<i64> {
    match get(cls, "measured_on") {
        Y::Str(value) if ISO_DATE.fullmatch(value).is_some() => iso_days(value),
        _ => None,
    }
}

/// Classes whose `measured_mb` is older than `measure_max_age_days`; announced, not failed.
pub fn stale_measurements(reg: &Y, today: i64) -> Vec<String> {
    let mut out = Vec::new();
    let limit = get(reg, "measure_max_age_days");
    if !is_int(limit) {
        return out;
    }
    let limit_n = number(limit).unwrap_or(0.0) as i64;
    for cls in items(get(reg, "classes")) {
        let Some(when) = measured_days(cls) else {
            continue;
        };
        let age = today - when;
        if age > limit_n {
            out.push(format!(
                "class `{}` measured_mb {} is {age} days old (measured {}, period {} days); \
                 re-read it with `python3 scripts/lib/cache_prune.py --measure --repo <owner>/<repo>`",
                s(get(cls, "id")),
                s(get(cls, "measured_mb")),
                iso_text(when),
                s(limit)
            ));
        }
    }
    out
}

/// Whether Python would compile `pattern`, and its error.
fn regex_error(pattern: &str) -> Option<String> {
    regex::Regex::new(pattern).err().map(|e| e.to_string())
}

pub fn check_registry(reg: &Y) -> Vec<String> {
    let mut fails = Vec::new();
    let classes_y = get(reg, "classes");
    let classes: Vec<&Y> = match classes_y {
        Y::List(items) if !items.is_empty() => items.iter().collect(),
        _ => return vec![format!("{REGISTRY}: no classes")],
    };
    for key in ["cap_mb", "target_mb"] {
        if number(get(reg, key)).is_none() {
            fails.push(format!("{REGISTRY}: `{key}` must be a number"));
        }
    }
    let age = get(reg, "measure_max_age_days");
    if !matches!(age, Y::Int(_)) || number(age).unwrap_or(0.0) < 1.0 {
        fails.push(format!(
            "{REGISTRY}: `measure_max_age_days` must be a positive integer; it is the period \
             after which a class's `measured_mb` is announced as stale"
        ));
    }
    if !fails.is_empty() {
        return fails;
    }
    let mut ids: BTreeSet<String> = BTreeSet::new();
    let mut total = 0.0;
    for cls in &classes {
        let cid = if has(cls, "id") {
            s(get(cls, "id"))
        } else {
            "<no id>".to_string()
        };
        for field in CLASS_FIELDS {
            if !has(cls, field) {
                fails.push(format!("{REGISTRY}: class `{cid}` lacks `{field}`"));
            }
        }
        if !ids.insert(cid.clone()) {
            fails.push(format!("{REGISTRY}: class id `{cid}` is declared twice"));
        }
        let kind = get(cls, "kind");
        if !kind.as_str().is_some_and(|k| KINDS.contains(&k)) {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` kind must be one of {}",
                py_tuple(&KINDS)
            ));
        }
        if !get(cls, "churn")
            .as_str()
            .is_some_and(|c| CHURN.contains(&c))
        {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` churn must be one of {}",
                py_tuple(&CHURN)
            ));
        }
        if !get(cls, "prefixes").truthy() {
            fails.push(format!("{REGISTRY}: class `{cid}` declares no key prefix"));
        }
        let budget_y = get(cls, "budget_mb");
        let Some(budget) = number(budget_y).filter(|b| *b > 0.0) else {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` budget_mb must be a positive number"
            ));
            continue;
        };
        total += budget;
        let meas = get(cls, "measured_mb");
        if !matches!(meas, Y::Null) {
            match number(meas) {
                None => fails.push(format!(
                    "{REGISTRY}: class `{cid}` measured_mb must be a number or null"
                )),
                Some(m) if m > budget => fails.push(format!(
                    "{REGISTRY}: class `{cid}` measured {} MB exceeds its {} MB budget",
                    s(meas),
                    s(budget_y)
                )),
                Some(_) => {}
            }
        }
        if measured_days(cls).is_none() {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` measured_on must be a YYYY-MM-DD date, found {}",
                repr(get(cls, "measured_on"))
            ));
        }
        let idle = get(cls, "idle_days");
        if !matches!(idle, Y::Null)
            && (!matches!(idle, Y::Int(_)) || number(idle).unwrap_or(0.0) < 1.0)
        {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` idle_days must be a positive integer"
            ));
        }
        let keep = get(cls, "keep");
        if !is_int(keep) || number(keep).unwrap_or(0.0) < 1.0 {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` keep must be an integer >= 1"
            ));
        }
        if let Y::Str(gs) = get(cls, "generation_suffix") {
            if let Some(e) = regex_error(gs) {
                fails.push(format!(
                    "{REGISTRY}: class `{cid}` generation_suffix is not a regex: {e}"
                ));
            }
        }
        let hundred = Y::Int("100".into());
        let protect = get(cls, "protect").truthy();
        let priority_100 = py_eq(get(cls, "evict_priority"), &hundred);
        if protect && !priority_100 {
            fails.push(format!(
                "{REGISTRY}: protected class `{cid}` must carry evict_priority 100"
            ));
        }
        if !protect && priority_100 {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` has evict_priority 100 but is not protected"
            ));
        }
        for pat in items(get(cls, "stale_patterns")) {
            if let Some(e) = regex_error(&s(pat)) {
                fails.push(format!(
                    "{REGISTRY}: class `{cid}` stale_patterns entry {} is not a regex: {e}",
                    repr(pat)
                ));
            }
        }
        if get(cls, "churn").as_str() == Some("run") && !get(cls, "allow_run_scoped").truthy() {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` churns per run but does not allow a run-scoped key"
            ));
        }
        if kind.as_str() == Some("actions-cache") && get(cls, "readers").truthy() {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` is actions-cache; `readers` applies to rust-cache only"
            ));
        }
    }
    for (i, a) in classes.iter().enumerate() {
        for (j, b) in classes.iter().enumerate() {
            if i == j {
                continue;
            }
            for pa in items(get(a, "prefixes")) {
                for pb in items(get(b, "prefixes")) {
                    let (pa, pb) = (s(pa), s(pb));
                    if pa.starts_with(&pb) {
                        fails.push(format!(
                            "{REGISTRY}: prefix `{pa}` of `{}` sits inside `{pb}` of `{}`",
                            s(get(a, "id")),
                            s(get(b, "id"))
                        ));
                    }
                }
            }
        }
    }
    let target = get(reg, "target_mb");
    let cap = get(reg, "cap_mb");
    let target_n = number(target).unwrap_or(0.0);
    if target_n > number(cap).unwrap_or(0.0) * TARGET_FRACTION {
        fails.push(format!(
            "{REGISTRY}: target_mb {} is over 85 percent of cap_mb {}; with no headroom GitHub's \
             LRU eviction runs and it cannot tell the RocksDB engine from a target directory",
            s(target),
            s(cap)
        ));
    }
    if total > target_n {
        fails.push(format!(
            "{REGISTRY}: the class budgets sum to {} MB, over target_mb {}",
            fmt_g(total),
            s(target)
        ));
    }
    fails
}

pub fn check_uses(rows: &[Row], reg: &Y) -> Vec<String> {
    let mut fails = Vec::new();
    let classes = items(get(reg, "classes"));
    let mut savers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut readers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut saver_prefix: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut saver_paths: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    for r in rows {
        let where_ = format!("{} [{}] `{}`", r.file, r.job, r.step);
        let cls = match classify(&r.template, &classes) {
            Ok(cls) => cls,
            Err(why) => {
                fails.push(format!(
                    "{where_}: cache key `{}` {why}. Declare its class in {REGISTRY} with an \
                     owner, a size budget and its churn.",
                    r.template
                ));
                continue;
            }
        };
        let cid = s(get(cls, "id"));
        used.insert(cid.clone());
        let kind = get(cls, "kind");
        if kind.as_str() != Some(r.kind) {
            fails.push(format!(
                "{where_}: a {} use in class `{cid}`, which is {}",
                r.kind,
                s(kind)
            ));
        }
        let hit: Vec<&str> = RUN_SCOPED
            .iter()
            .copied()
            .filter(|t| r.template.contains(t))
            .collect();
        if !hit.is_empty() && !get(cls, "allow_run_scoped").truthy() {
            fails.push(format!(
                "{where_}: the key names {}, which makes it move with a commit or a run; class \
                 `{cid}` does not allow that. A key per push writes a new entry per push.",
                py_str_list(&hit)
            ));
        }
        if r.role == "save" {
            savers
                .entry(cid.clone())
                .or_default()
                .insert(r.owner.clone());
            let lp = literal_prefix(&r.template).to_string();
            saver_prefix
                .entry(cid.clone())
                .or_default()
                .insert(lp.clone());
            if r.kind == "rust-cache" {
                saver_paths.entry(lp).or_default().insert(r.paths.clone());
            }
            if r.kind == "rust-cache" && !r.explicit {
                fails.push(format!(
                    "{where_}: rust-cache without `save-if`; state `{MAIN_ONLY}` for a saver or \
                     `false` for a reader"
                ));
            } else if !r.cond.contains(MAIN_ONLY) {
                fails.push(format!(
                    "{where_}: a save that is not limited to the default branch (`{MAIN_ONLY}`); \
                     a branch run writes an entry no other ref can read"
                ));
            }
        } else if r.kind == "rust-cache" {
            readers.entry(cid).or_default().insert(r.owner.clone());
        }
    }
    let empty = BTreeSet::new();
    for cls in &classes {
        let cid = s(get(cls, "id"));
        if !used.contains(&cid) {
            fails.push(format!(
                "{REGISTRY}: class `{cid}` has no cache use in any workflow; remove it"
            ));
            continue;
        }
        let want: BTreeSet<String> = items(get(cls, "owners")).into_iter().map(s).collect();
        let have = savers.get(&cid).unwrap_or(&empty);
        if *have != want {
            fails.push(format!(
                "class `{cid}` owners: declared {}, workflows save with {} (extra {}, missing {})",
                sorted_repr(&want),
                sorted_repr(have),
                sorted_repr(&have.difference(&want).cloned().collect()),
                sorted_repr(&want.difference(have).cloned().collect())
            ));
        }
        if get(cls, "kind").as_str() == Some("rust-cache") {
            let want_r: BTreeSet<String> = items(get(cls, "readers")).into_iter().map(s).collect();
            let have_r = readers.get(&cid).unwrap_or(&empty);
            if *have_r != want_r {
                fails.push(format!(
                    "class `{cid}` readers: declared {}, workflows read with {} (extra {}, missing {})",
                    sorted_repr(&want_r),
                    sorted_repr(have_r),
                    sorted_repr(&have_r.difference(&want_r).cloned().collect()),
                    sorted_repr(&want_r.difference(have_r).cloned().collect())
                ));
            }
        }
    }
    for r in rows {
        if r.kind != "rust-cache" || r.role != "read" {
            continue;
        }
        let Ok(cls) = classify(&r.template, &classes) else {
            continue;
        };
        let cid = s(get(cls, "id"));
        let lp = literal_prefix(&r.template);
        let prefixes = saver_prefix.get(&cid).unwrap_or(&empty);
        if !prefixes.contains(lp) {
            fails.push(format!(
                "{} [{}] `{}`: reads `{}`, which no saver of class `{cid}` writes (savers write \
                 {}); a restore from a key nobody saves never warms",
                r.file,
                r.job,
                r.step,
                r.template,
                sorted_repr(prefixes)
            ));
            continue;
        }
        let saved = saver_paths.get(lp).unwrap_or(&empty);
        if !saved.is_empty() && !saved.contains(&r.paths) {
            fails.push(format!(
                "{} [{}] `{}`: restores `{}` with {}, but its savers write {}. actions/cache \
                 stamps an entry with a hash of its path list and a restore matches only its own \
                 stamp, so this reader finds nothing under a key that matches; list the saver's \
                 workspaces, in its order",
                r.file,
                r.job,
                r.step,
                r.template,
                r.paths,
                sorted_repr(saved)
            ));
        }
    }
    fails
}

/// The value of a mapping's `True` key (YAML's `on:`).
fn get_true(y: &Y) -> Option<&Y> {
    pairs(y)
        .iter()
        .find(|(k, _)| py_eq(k, &Y::Bool(true)))
        .map(|(_, v)| v)
}

pub fn check_prune(doc: Option<&Y>) -> Vec<String> {
    let Some(doc) = doc else {
        return vec![format!(
            "{PRUNE_WORKFLOW} is missing: with the budgets in {REGISTRY} nothing removes a \
             superseded generation, an orphan key or an entry on a dead ref"
        )];
    };
    let mut fails = Vec::new();
    let on = get_true(doc).unwrap_or_else(|| get(doc, "on"));
    let triggers: BTreeSet<String> = match on {
        Y::Map(items) => items.iter().map(|(k, _)| s(k)).collect(),
        Y::Str(one) => BTreeSet::from([one.clone()]),
        other => items(other).into_iter().map(s).collect(),
    };
    let allowed: BTreeSet<String> = ["schedule", "workflow_dispatch", "workflow_run"]
        .iter()
        .map(|t| t.to_string())
        .collect();
    let outside: BTreeSet<String> = triggers.difference(&allowed).cloned().collect();
    if !outside.is_empty() {
        fails.push(format!(
            "{PRUNE_WORKFLOW}: triggers {}; a token that can delete caches runs only from \
             schedule, workflow_dispatch and workflow_run",
            sorted_repr(&outside)
        ));
    }
    if triggers.intersection(&allowed).next().is_none() {
        fails.push(format!("{PRUNE_WORKFLOW}: no trigger, so it never runs"));
    }
    if let Y::Map(_) = on {
        let wr = get(on, "workflow_run");
        if matches!(wr, Y::Map(_)) && !py_eq(get(wr, "branches"), &Y::List(vec![ys("main")])) {
            fails.push(format!(
                "{PRUNE_WORKFLOW}: workflow_run must be limited to `branches: [main]`"
            ));
        }
    }
    let top = get(doc, "permissions");
    if !py_eq(top, &Y::Map(Vec::new())) && !py_eq(top, &ymap(&[("contents", "read")])) {
        fails.push(format!(
            "{PRUNE_WORKFLOW}: workflow-level permissions must be `{{}}` or contents: read, \
             found {}; the write scope belongs to the one job that needs it",
            repr(top)
        ));
    }
    let jobs = get(doc, "jobs");
    let job_pairs = pairs(jobs);
    if job_pairs.len() != 1 {
        let names: BTreeSet<String> = job_pairs.iter().map(|(k, _)| s(k)).collect();
        fails.push(format!(
            "{PRUNE_WORKFLOW}: expected exactly one job, found {}",
            sorted_repr(&names)
        ));
    }
    let want = ymap(&[("actions", "write"), ("contents", "read")]);
    for (name, job) in job_pairs {
        let name = s(name);
        let perms = get(job, "permissions");
        if !py_eq(perms, &want) {
            fails.push(format!(
                "{PRUNE_WORKFLOW} [{name}]: job permissions must be exactly `actions: write` + \
                 `contents: read`, found {}",
                repr(perms)
            ));
        }
        if !get(job, "timeout-minutes").truthy() {
            fails.push(format!("{PRUNE_WORKFLOW} [{name}]: no timeout-minutes"));
        }
        let runs: Vec<String> = items(get(job, "steps"))
            .into_iter()
            .map(|step| s_or_empty(get(step, "run")))
            .collect();
        if !runs.join("\n").contains("cache_prune.py") {
            fails.push(format!(
                "{PRUNE_WORKFLOW} [{name}]: no step runs scripts/lib/cache_prune.py"
            ));
        }
    }
    fails
}

/// Rule 8: the job that deletes superseded generations right after the saves.
pub fn check_evict(docs: &Docs, rows: &[Row]) -> Vec<String> {
    let mut fails = Vec::new();
    let mut scripts: BTreeMap<&str, String> = BTreeMap::new();
    for base in EVICTING_WORKFLOWS {
        let path = format!(".github/workflows/{base}");
        let doc = docs.get(&path).unwrap_or(&NULL);
        let jobs = get(doc, "jobs");
        if !matches!(doc, Y::Map(_)) || !matches!(jobs, Y::Map(_)) {
            fails.push(format!(
                "{path}: not read, so its `{EVICT_JOB}` job cannot be checked"
            ));
            continue;
        }
        let savers: BTreeSet<String> = rows
            .iter()
            .filter(|r| r.file == base && r.role == "save")
            .map(|r| r.job.clone())
            .collect();
        let job = get(jobs, EVICT_JOB);
        if !matches!(job, Y::Map(_)) {
            fails.push(format!(
                "{path}: no `{EVICT_JOB}` job; the superseded generations of its {} saving \
                 job(s) stay until cache-prune.yml runs after the whole run",
                savers.len()
            ));
            continue;
        }
        let needs: BTreeSet<String> = match get(job, "needs") {
            Y::Str(one) => BTreeSet::from([one.clone()]),
            other => items(other).into_iter().map(s).collect(),
        };
        if needs != savers {
            fails.push(format!(
                "{path} [{EVICT_JOB}]: needs {} but the jobs that save are {} (extra {}, missing {})",
                sorted_repr(&needs),
                sorted_repr(&savers),
                sorted_repr(&needs.difference(&savers).cloned().collect()),
                sorted_repr(&savers.difference(&needs).cloned().collect())
            ));
        }
        let perms = get(job, "permissions");
        if !py_eq(perms, &ymap(&[("actions", "write")])) {
            fails.push(format!(
                "{path} [{EVICT_JOB}]: permissions must be exactly `actions: write`, found {}",
                repr(perms)
            ));
        }
        let cond = s_or_empty(get(job, "if"));
        let main_event = MAIN_EVENTS
            .iter()
            .any(|e| cond.contains(&format!("github.event_name == '{e}'")));
        if !main_event || !cond.contains(MAIN_ONLY) {
            fails.push(format!(
                "{path} [{EVICT_JOB}]: `if` must require `github.event_name == 'push'` or \
                 `== 'schedule'`, and `{MAIN_ONLY}`; a pull request, a fork's included, must \
                 never get this token"
            ));
        }
        let steps: Vec<&Y> = items(get(job, "steps"))
            .into_iter()
            .filter(|step| matches!(step, Y::Map(_)))
            .collect();
        if steps.len() != 1 || has(steps[0], "uses") || !get(steps[0], "run").truthy() {
            fails.push(format!(
                "{path} [{EVICT_JOB}]: must be one inline `run` step and no `uses`: a \
                 checkout or an action would put code beside a token that can delete caches"
            ));
        } else {
            let env = get(steps[0], "env");
            let mut lines = vec![s(get(steps[0], "run"))];
            for k in ["SAVERS_JQ", "EVICT_JQ"] {
                lines.push(format!("{k}={}", s(get(env, k))));
            }
            scripts.insert(base, lines.join("\n"));
        }
        for name in &savers {
            let sj = get(jobs, name);
            let spec = get(get(sj, "outputs"), "cache_spec");
            if spec.as_str() != Some(SPEC_OUTPUT) {
                fails.push(format!(
                    "{path} [{name}]: a saving job without `outputs.cache_spec: {SPEC_OUTPUT}`; \
                     `{EVICT_JOB}` cannot know its series"
                ));
            }
            let spec_steps: Vec<&Y> = items(get(sj, "steps"))
                .into_iter()
                .filter(|step| {
                    matches!(step, Y::Map(_)) && get(step, "id").as_str() == Some("cache-series")
                })
                .collect();
            let want = format!("--saver-spec \"{base}:${{GITHUB_JOB}}\"");
            if spec_steps.len() != 1 || !s_or_empty(get(spec_steps[0], "run")).contains(&want) {
                fails.push(format!(
                    "{path} [{name}]: needs one step `id: cache-series` running \
                     `cache_prune.py {want}`, the pruner's own series definition"
                ));
            }
        }
    }
    let distinct: BTreeSet<&String> = scripts.values().collect();
    if distinct.len() > 1 {
        let names: Vec<&str> = scripts.keys().copied().collect();
        fails.push(format!(
            "the `{EVICT_JOB}` script differs between {}; it is one rule, written once and \
             copied verbatim, since the job may run no file of the repository",
            py_str_list(&names)
        ));
    }
    fails
}

pub fn check(docs: &Docs, reg: &Y, prune: Option<&Y>) -> (Vec<String>, usize) {
    let mut fails = check_registry(reg);
    let rows = derive_uses(docs);
    if fails.is_empty() {
        fails.extend(check_uses(&rows, reg));
    }
    fails.extend(check_prune(prune));
    if docs.keys().any(|p| {
        EVICTING_WORKFLOWS
            .iter()
            .any(|b| p.ends_with(&format!("/{b}")))
    }) {
        fails.extend(check_evict(docs, &rows));
    }
    (fails, rows.len())
}

// ── the tree ────────────────────────────────────────────────────────────────

/// What the gate reads: the documents, the registry, the prune workflow; or why it cannot.
fn load_tree(corpus: &Corpus) -> Result<(Docs, Y), String> {
    let mut docs = Docs::new();
    for (path, entry) in corpus.entries() {
        if !entry.is_blob() {
            continue;
        }
        let workflow = path
            .strip_prefix(".github/workflows/")
            .is_some_and(|name| !name.contains('/') && name.ends_with(".yml"));
        let action = path.starts_with(".github/actions/") && (path.ends_with("/action.yml"));
        if !workflow && !action {
            continue;
        }
        let text = corpus
            .text(path)
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let doc = yaml::safe_load(text).map_err(|e| format!("{path}: {e}"))?;
        docs.insert(
            path.clone(),
            if doc.truthy() {
                doc
            } else {
                Y::Map(Vec::new())
            },
        );
    }
    let text = corpus
        .text(REGISTRY)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {}",
                py_str(REGISTRY)
            )
        })?;
    let reg = json_loads(text).map_err(|e| format!("json.decoder.JSONDecodeError: {e}"))?;
    Ok((docs, reg))
}

fn run_check(corpus: &Corpus) -> Report {
    let (docs, reg) = match load_tree(corpus) {
        Ok(read) => read,
        Err(message) => return Report::refused(message),
    };
    let prune = docs.get(PRUNE_WORKFLOW);
    let (fails, seen) = check(&docs, &reg, prune);
    let classes = items(get(&reg, "classes"));
    let total: f64 = classes
        .iter()
        .map(|c| c.get("budget_mb").map_or(0.0, |b| number(b).unwrap_or(0.0)))
        .sum();
    let mut report = Report::default();
    report.out(format!(
        "workflow-cache-budget: {seen} cache use(s), {} class(es), budgets {} MB of target {} MB \
         (cap {} MB)",
        classes.len(),
        fmt_g(total),
        s(get(&reg, "target_mb")),
        s(get(&reg, "cap_mb"))
    ));
    if seen == 0 {
        report.err(
            "workflow-cache-budget FAIL: parsed ZERO cache uses. This repository has dozens, so \
             the reader stopped reading; a green here would grade nothing.",
        );
        report.code = 1;
        return report;
    }
    let tracer = corpus.tracer();
    let github = tracer.var("GITHUB_ACTIONS").is_ok_and(|v| v == "true");
    for notice in stale_measurements(&reg, today(tracer)) {
        report.out(format!("workflow-cache-budget NOTICE: {notice}"));
        if github {
            report.out(format!("::warning title=stale cache measurement::{notice}"));
        }
    }
    if !fails.is_empty() {
        report.err("workflow-cache-budget FAIL:");
        for f in fails {
            report.err(format!("  - {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(
        "workflow-cache-budget: OK -- every key class is declared and owned, no commit-scoped key \
         outside its allow-list, every save is main-only, budgets fit the target, pruner is scoped",
    );
    report
}

// ── the selftest's fixtures ─────────────────────────────────────────────────

/// The value at `path` (a mapping's string key, or a list's index), for a fixture's mutation.
fn at<'y>(y: &'y mut Y, path: &[&str]) -> &'y mut Y {
    let mut cur = y;
    for key in path {
        cur = match cur {
            Y::Map(items) => {
                &mut items
                    .iter_mut()
                    .find(|(k, _)| matches!(k, Y::Str(s) if s == key))
                    .unwrap_or_else(|| panic!("a fixture has the key {key}"))
                    .1
            }
            Y::List(items) => &mut items[key.parse::<usize>().expect("a list index")],
            _ => panic!("a fixture path ends at {key}"),
        };
    }
    cur
}

/// `d[key] = value`.
fn set(y: &mut Y, key: &str, value: Y) {
    if let Y::Map(items) = y {
        match items
            .iter_mut()
            .find(|(k, _)| matches!(k, Y::Str(s) if s == key))
        {
            Some(slot) => slot.1 = value,
            None => items.push((ys(key), value)),
        }
    }
}

/// `del d[key]` / `d.pop(key)`.
fn del(y: &mut Y, key: &str) {
    if let Y::Map(items) = y {
        items.retain(|(k, _)| !matches!(k, Y::Str(s) if s == key));
    }
}

fn push(y: &mut Y, value: Y) {
    if let Y::List(items) = y {
        items.push(value);
    }
}

fn load(text: &str) -> Y {
    yaml::safe_load(text).expect("a fixture is YAML")
}

const FIXTURE_REGISTRY: &str = r#"{
  "cap_mb": 1000, "target_mb": 800, "measure_max_age_days": 10,
  "classes": [
    {"id": "engine", "kind": "actions-cache", "prefixes": ["eng-"], "owners": ["a.yml:j"],
     "budget_mb": 100, "measured_mb": 50, "measured_on": "2026-11-14", "churn": "pinned",
     "generation_suffix": null, "keep": 1, "protect": true, "evict_priority": 100,
     "allow_run_scoped": false},
    {"id": "apt", "kind": "actions-cache", "prefixes": ["apt-"], "owners": ["a.yml:j"],
     "budget_mb": 100, "measured_mb": 50, "measured_on": "2026-11-14", "churn": "run",
     "generation_suffix": null, "keep": 1, "protect": false, "evict_priority": 10,
     "allow_run_scoped": true},
    {"id": "rust-main", "kind": "rust-cache", "prefixes": ["v0-rust-main-"], "owners": ["a.yml:j"],
     "budget_mb": 100, "measured_mb": 50, "measured_on": "2026-11-14", "churn": "pinned",
     "generation_suffix": null, "keep": 1, "protect": false, "evict_priority": 10,
     "allow_run_scoped": false, "readers": ["a.yml:r"]}
  ]
}"#;

const FIXTURE_WORKFLOW: &str = r#"jobs:
  j:
    steps:
      - id: e
        uses: actions/cache/restore@v4
        name: re
        with: {path: p, key: 'eng-${{ x }}'}
      - uses: actions/cache/save@v4
        name: se
        if: "github.ref == 'refs/heads/main'"
        with: {path: p, key: '${{ steps.e.outputs.cache-primary-key }}'}
      - id: a
        uses: actions/cache/restore@v4
        name: ra
        with: {path: p, key: 'apt-${{ runner.os }}'}
      - uses: actions/cache/save@v4
        name: sa
        if: "always() && github.ref == 'refs/heads/main'"
        with: {path: p, key: '${{ steps.a.outputs.cache-primary-key }}-${{ github.run_id }}'}
      - uses: Swatinem/rust-cache@v2
        name: rs
        with: {shared-key: main, save-if: "${{ github.ref == 'refs/heads/main' }}"}
  r:
    steps:
      - uses: Swatinem/rust-cache@v2
        name: rr
        with: {shared-key: main, save-if: 'false'}
"#;

const FIXTURE_PRUNE: &str = r#"true:
  schedule:
    - cron: '0 3 * * *'
  workflow_dispatch: null
permissions: {}
jobs:
  prune:
    timeout-minutes: 10
    permissions: {actions: write, contents: read}
    steps:
      - run: python3 scripts/lib/cache_prune.py --apply
"#;

const WF: &str = ".github/workflows/a.yml";

fn fixture() -> (Docs, Y, Y) {
    let docs = Docs::from([(WF.to_string(), load(FIXTURE_WORKFLOW))]);
    let reg = json_loads(FIXTURE_REGISTRY).expect("the fixture registry is JSON");
    (docs, reg, load(FIXTURE_PRUNE))
}

type Mutation = fn(&mut Docs, &mut Y, &mut Y);

fn wf(d: &mut Docs) -> &mut Y {
    d.get_mut(WF).expect("the fixture workflow")
}

/// The selftest's cases over the fixture: a label, its mutation (none for the prune workflow's
/// absence) and the phrase a failure must carry (none for clean).
fn cases() -> Vec<(&'static str, Option<Mutation>, Option<&'static str>)> {
    let cases: [(&'static str, Option<Mutation>, Option<&'static str>); 24] = [
        ("a coherent fixture is clean", Some(|_, _, _| {}), None),
        (
            "a cache key in no declared class",
            Some(|d, _, _| {
                push(
                    at(wf(d), &["jobs", "j", "steps"]),
                    load("{uses: actions/cache/restore@v4, name: x, with: {key: 'mystery-${{ x }}'}}"),
                )
            }),
            Some("matches no declared class"),
        ),
        (
            "a commit-scoped key outside its allow-list",
            Some(|d, _, _| {
                *at(wf(d), &["jobs", "j", "steps", "1", "with", "key"]) =
                    ys("eng-${{ github.sha }}")
            }),
            Some("move with a commit or a run"),
        ),
        (
            "a run-scoped key IN the allow-listed class stays clean",
            Some(|_, _, _| {}),
            None,
        ),
        (
            "a save not limited to the default branch",
            Some(|d, _, _| del(at(wf(d), &["jobs", "j", "steps", "1"]), "if")),
            Some("not limited to the default branch"),
        ),
        (
            "rust-cache with no save-if",
            Some(|d, _, _| del(at(wf(d), &["jobs", "j", "steps", "4", "with"]), "save-if")),
            Some("rust-cache without `save-if`"),
        ),
        (
            "a reader that became a second saver",
            Some(|d, _, _| {
                *at(wf(d), &["jobs", "r", "steps", "0", "with", "save-if"]) =
                    ys("${{ github.ref == 'refs/heads/main' }}")
            }),
            Some("owners: declared"),
        ),
        (
            "a declared reader that left",
            Some(|d, _, _| del(at(wf(d), &["jobs"]), "r")),
            Some("readers: declared"),
        ),
        (
            "a reader of a key nobody saves",
            Some(|d, r, _| {
                *at(wf(d), &["jobs", "r", "steps", "0", "with", "shared-key"]) = ys("other");
                push(at(r, &["classes", "2", "prefixes"]), ys("v0-rust-other-"));
            }),
            Some("no saver"),
        ),
        (
            "a reader whose path list differs from its saver's",
            Some(|d, _, _| {
                set(
                    at(wf(d), &["jobs", "j", "steps", "4", "with"]),
                    "workspaces",
                    ys("crates -> target\nvendor/sce -> target\n"),
                );
                set(
                    at(wf(d), &["jobs", "r", "steps", "0", "with"]),
                    "workspaces",
                    ys("crates -> target\n"),
                );
            }),
            Some("hash of its path list"),
        ),
        (
            "a reader with the saver's path list, spelled with the default target, stays clean",
            Some(|d, _, _| {
                for (job, step) in [("j", "4"), ("r", "0")] {
                    set(
                        at(wf(d), &["jobs", job, "steps", step, "with"]),
                        "workspaces",
                        ys("crates\nvendor/sce -> target"),
                    );
                }
            }),
            None,
        ),
        (
            "a declared class with no use",
            Some(|_, r, _| {
                let mut ghost = at(r, &["classes", "0"]).clone();
                set(&mut ghost, "id", ys("ghost"));
                set(&mut ghost, "prefixes", Y::List(vec![ys("ghost-")]));
                set(&mut ghost, "protect", Y::Bool(false));
                set(&mut ghost, "evict_priority", Y::Int("10".into()));
                push(at(r, &["classes"]), ghost);
            }),
            Some("has no cache use"),
        ),
        (
            "budgets over the target",
            Some(|_, r, _| *at(r, &["classes", "0", "budget_mb"]) = Y::Int("700".into())),
            Some("sum to"),
        ),
        (
            "a target with no headroom under the cap",
            Some(|_, r, _| *at(r, &["target_mb"]) = Y::Int("950".into())),
            Some("no headroom"),
        ),
        (
            "a measured size over its budget",
            Some(|_, r, _| *at(r, &["classes", "0", "measured_mb"]) = Y::Int("150".into())),
            Some("exceeds its"),
        ),
        (
            "a class with no measurement date",
            Some(|_, r, _| del(at(r, &["classes", "1"]), "measured_on")),
            Some("lacks `measured_on`"),
        ),
        (
            "a measurement date that is not a date",
            Some(|_, r, _| *at(r, &["classes", "1", "measured_on"]) = ys("14 Nov")),
            Some("must be a YYYY-MM-DD date"),
        ),
        (
            "no staleness period",
            Some(|_, r, _| del(r, "measure_max_age_days")),
            Some("measure_max_age_days"),
        ),
        (
            "an idle period that is not positive",
            Some(|_, r, _| set(at(r, &["classes", "1"]), "idle_days", Y::Int("0".into()))),
            Some("idle_days must be"),
        ),
        ("no prune workflow", None, Some("is missing")),
        (
            "prune triggered by pull_request",
            Some(|_, _, p| {
                if let Y::Map(items) = p {
                    if let Some((_, on)) = items.iter_mut().find(|(k, _)| *k == Y::Bool(true)) {
                        set(on, "pull_request", Y::Null);
                    }
                }
            }),
            Some("triggers"),
        ),
        (
            "prune with a wider token",
            Some(|_, _, p| {
                *at(p, &["jobs", "prune", "permissions"]) =
                    ymap(&[("actions", "write"), ("contents", "write")])
            }),
            Some("job permissions must be exactly"),
        ),
        (
            "prune with workflow-level write",
            Some(|_, _, p| *at(p, &["permissions"]) = ymap(&[("actions", "write")])),
            Some("workflow-level permissions"),
        ),
        (
            "a composite action's cache is read too",
            Some(|d, _, _| {
                push(
                    at(wf(d), &["jobs", "j", "steps"]),
                    load("{uses: ./.github/actions/c}"),
                );
                d.insert(
                    ".github/actions/c/action.yml".to_string(),
                    load("runs: {steps: [{uses: actions/cache/save@v4, name: cs, with: {key: zzz-1}}]}"),
                );
            }),
            Some("matches no declared class"),
        ),
    ];
    cases.to_vec()
}

fn evict_docs() -> Docs {
    let saver = |base: &str| {
        load(&format!(
            "outputs: {{cache_spec: '{SPEC_OUTPUT}'}}\nsteps:\n  - id: cache-series\n    run: \
             'python3 scripts/lib/cache_prune.py --saver-spec \"{base}:${{GITHUB_JOB}}\"'\n  - uses: \
             Swatinem/rust-cache@v2\n    name: rs\n    with: {{shared-key: main, save-if: \
             \"${{{{ github.ref == 'refs/heads/main' }}}}\"}}\n"
        ))
    };
    let evict = |needs: &str| {
        load(&format!(
            "needs: [{needs}]\nif: \"always() && github.event_name == 'push' && github.ref == \
             'refs/heads/main'\"\npermissions: {{actions: write}}\nsteps:\n  - run: gh api ...\n    \
             env: {{SAVERS_JQ: s, EVICT_JQ: e}}\n"
        ))
    };
    let workflow = |job: &str, base: &str| {
        Y::Map(vec![(
            ys("jobs"),
            Y::Map(vec![(ys(job), saver(base)), (ys(EVICT_JOB), evict(job))]),
        )])
    };
    Docs::from([
        (
            ".github/workflows/ci.yml".to_string(),
            workflow("j", "ci.yml"),
        ),
        (
            ".github/workflows/nightly.yml".to_string(),
            workflow("n", "nightly.yml"),
        ),
        (
            ".github/workflows/platform.yml".to_string(),
            workflow("leg", "platform.yml"),
        ),
    ])
}

type EvictMutation = fn(&mut Docs);

fn evict_job<'d>(d: &'d mut Docs, file: &str) -> &'d mut Y {
    at(
        d.get_mut(&format!(".github/workflows/{file}"))
            .expect("a fixture workflow"),
        &["jobs", EVICT_JOB],
    )
}

fn evict_cases() -> Vec<(&'static str, EvictMutation, Option<&'static str>)> {
    let cases: [(&'static str, EvictMutation, Option<&'static str>); 11] = [
        (
            "an eviction job that waits for exactly the savers stays clean",
            |_| {},
            None,
        ),
        (
            "an eviction job that does not wait for a saver",
            |d| set(evict_job(d, "ci.yml"), "needs", Y::List(Vec::new())),
            Some("missing ['j']"),
        ),
        (
            "an eviction job with a wider token",
            |d| {
                set(
                    evict_job(d, "ci.yml"),
                    "permissions",
                    ymap(&[("actions", "write"), ("contents", "read")]),
                )
            },
            Some("exactly `actions: write`"),
        ),
        (
            "an eviction job that also runs on a pull request",
            |d| {
                set(
                    evict_job(d, "ci.yml"),
                    "if",
                    ys("always() && github.ref == 'refs/heads/main'"),
                )
            },
            Some("must never get this token"),
        ),
        (
            "an eviction job that takes its workflow's scheduled run on the default branch",
            |d| {
                set(
                    evict_job(d, "platform.yml"),
                    "if",
                    ys("always() && github.event_name == 'schedule' && github.ref == 'refs/heads/main'"),
                )
            },
            None,
        ),
        (
            "an eviction job that takes a manual dispatch",
            |d| {
                set(
                    evict_job(d, "platform.yml"),
                    "if",
                    ys(
                        "always() && github.event_name == 'workflow_dispatch' && github.ref == \
                        'refs/heads/main'",
                    ),
                )
            },
            Some("must never get this token"),
        ),
        (
            "an eviction job that checks the repository out",
            |d| {
                if let Y::List(steps) = at(evict_job(d, "ci.yml"), &["steps"]) {
                    steps.insert(0, load("{uses: actions/checkout@v4}"));
                }
            },
            Some("no `uses`"),
        ),
        (
            "a saver that hands over no series",
            |d| {
                del(
                    at(
                        d.get_mut(".github/workflows/ci.yml").expect("ci"),
                        &["jobs", "j"],
                    ),
                    "outputs",
                )
            },
            Some("without `outputs.cache_spec"),
        ),
        (
            "two workflows whose eviction scripts differ",
            |d| {
                set(
                    at(evict_job(d, "platform.yml"), &["steps", "0"]),
                    "run",
                    ys("gh api something else"),
                )
            },
            Some("script differs"),
        ),
        (
            "a workflow with savers and no eviction job",
            |d| {
                del(
                    at(
                        d.get_mut(".github/workflows/platform.yml")
                            .expect("platform"),
                        &["jobs"],
                    ),
                    EVICT_JOB,
                )
            },
            Some("no `evict-superseded` job"),
        ),
        (
            "an evicting workflow that is not read",
            |d| {
                d.remove(".github/workflows/nightly.yml");
            },
            Some("nightly.yml: not read"),
        ),
    ];
    cases.to_vec()
}

/// The selftest's lines, in its order, and how many arms misbehaved.
fn selftest_lines() -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut bad = 0;
    let verdict = |label: &str, want: Option<&str>, got: &str, lines: &mut Vec<String>| {
        let ok = match want {
            None => got.is_empty(),
            Some(phrase) => got.contains(phrase),
        };
        lines.push(format!(
            "  {}  {label}: expected {}",
            if ok { "ok " } else { "BAD" },
            want.unwrap_or("clean")
        ));
        if !ok {
            lines.push(format!(
                "        got: {}",
                if got.is_empty() { "clean" } else { got }
            ));
        }
        ok
    };
    let cases = cases();
    for (label, mutate, want) in &cases {
        let (mut docs, mut reg, mut prune) = fixture();
        if let Some(mutate) = mutate {
            mutate(&mut docs, &mut reg, &mut prune);
        }
        let prune_arg = mutate.map(|_| &prune);
        let (fails, _) = check(&docs, &reg, prune_arg);
        if !verdict(label, *want, &fails.join("\n"), &mut lines) {
            bad += 1;
        }
    }
    let (_, reg, prune) = fixture();
    let empty = Docs::from([(WF.to_string(), load("jobs: {j: {steps: [{run: 'true'}]}}"))]);
    let (_, seen) = check(&empty, &reg, Some(&prune));
    if seen != 0 {
        lines.push("  BAD  a workflow with no cache use counted one".to_string());
        bad += 1;
    } else {
        lines.push("  ok   an empty population is seen as zero (main() FAILs on it)".to_string());
    }
    let evict = evict_cases();
    for (label, mutate, want) in &evict {
        let mut d = evict_docs();
        mutate(&mut d);
        let got = check_evict(&d, &derive_uses(&d)).join("\n");
        if !verdict(label, *want, &got, &mut lines) {
            bad += 1;
        }
    }
    let within = stale_measurements(&reg, days_from_civil(2026, 11, 24));
    let past = stale_measurements(&reg, days_from_civil(2026, 11, 25));
    let ok = within.is_empty()
        && past.len() == items(get(&reg, "classes")).len()
        && past[0].contains("11 days old");
    lines.push(format!(
        "  {}  a measurement 10 days old is current, 11 days old is announced",
        if ok { "ok " } else { "BAD" }
    ));
    if !ok {
        lines.push(format!(
            "        got within={} past={}",
            py_str_list(&within),
            py_str_list(&past)
        ));
        bad += 1;
    }
    let total = cases.len() + evict.len() + 2;
    lines.push(format!(
        "  {}/{total} arm(s) behaved as claimed",
        total - bad
    ));
    (lines, bad)
}

/// The gate.
pub struct WorkflowCacheBudget;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WorkflowCacheBudget;

impl Gate for WorkflowCacheBudget {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify workflow_cache_budget_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run_check(corpus),
            Err(e) => Report::refused(e.to_string()),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let (lines, bad) = selftest_lines();
        let mut report = Report::default();
        for line in lines {
            report.out(line);
        }
        report.code = u8::from(bad > 0);
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        if !argv.is_empty() {
            let mut report = Report::default();
            report.err(format!("usage: {} [--selftest]", prog(self)));
            report.code = 2;
            return report;
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "workflow_cache_budget_gate");
    }

    #[test]
    fn every_selftest_arm_behaves_as_claimed() {
        let (lines, bad) = selftest_lines();
        assert_eq!(bad, 0, "{}", lines.join("\n"));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  37/37 arm(s) behaved as claimed")
        );
    }

    #[test]
    fn the_coherent_fixture_derives_its_uses() {
        let (docs, _, _) = fixture();
        let rows = derive_uses(&docs);
        let got: Vec<(&str, &str, &str)> = rows
            .iter()
            .map(|r| (r.job.as_str(), r.role, r.template.as_str()))
            .collect();
        assert_eq!(
            got,
            [
                ("j", "read", "eng-${{ x }}"),
                ("j", "save", "eng-${{ x }}"),
                ("j", "read", "apt-${{ runner.os }}"),
                ("j", "save", "apt-${{ runner.os }}-${{ github.run_id }}"),
                ("j", "save", "v0-rust-main-"),
                ("r", "read", "v0-rust-main-"),
            ]
        );
        assert_eq!(
            rows[4].paths,
            "workspaces [. -> target]; cache-targets true; cache-bin true; cache-directories []"
        );
    }

    #[test]
    fn json_and_numbers_read_as_python_reads_them() {
        let v = json_loads(r#"{"a": 5.4, "b": 1e3, "c": -0, "a": 2, "s": "é\n"}"#).unwrap();
        assert_eq!(s(get(&v, "a")), "2");
        assert_eq!(s(get(&v, "b")), "1000.0");
        assert_eq!(s(get(&v, "c")), "0");
        assert_eq!(get(&v, "s"), &ys("\u{e9}\n"));
        assert_eq!(py_float(5.4), "5.4");
        assert_eq!(py_float(1e16), "1e+16");
        assert_eq!(py_float(0.0001), "0.0001");
        assert_eq!(py_float(0.00001), "1e-05");
        assert_eq!(fmt_g(8300.0), "8300");
        assert_eq!(fmt_g(8300.5), "8300.5");
        assert_eq!(fmt_g(1234567.0), "1.23457e+06");
        assert!(py_eq(&load("{a: 1, b: [x]}"), &load("{b: [x], a: 1.0}")));
    }

    #[test]
    fn dates_are_read_and_written_as_the_calendar_has_them() {
        assert_eq!(iso_days("1970-01-01"), Some(0));
        assert_eq!(iso_text(iso_days("2026-11-14").unwrap()), "2026-11-14");
        assert_eq!(iso_days("2026-02-29"), None);
        assert_eq!(
            iso_days("2024-02-29").map(iso_text).as_deref(),
            Some("2024-02-29")
        );
        assert_eq!(iso_days("0000-01-01"), None);
        assert_eq!(
            iso_days("2026-11-25").unwrap() - iso_days("2026-11-14").unwrap(),
            11
        );
    }

    #[test]
    fn the_registry_rules_word_their_findings_as_the_script_does() {
        let (_, mut reg, _) = fixture();
        *at(&mut reg, &["classes", "0", "measured_mb"]) = Y::Float("150.5".into());
        *at(&mut reg, &["classes", "1", "kind"]) = ys("other");
        let fails = check_registry(&reg);
        assert!(fails.contains(
            &".github/cache-classes.json: class `engine` measured 150.5 MB exceeds its 100 MB budget"
                .to_string()
        ));
        assert!(fails.contains(
            &".github/cache-classes.json: class `apt` kind must be one of ('actions-cache', 'rust-cache')"
                .to_string()
        ));
        assert_eq!(
            check_registry(&load("{classes: []}")),
            [".github/cache-classes.json: no classes"]
        );
    }

    #[test]
    fn any_argument_but_selftest_is_refused_with_the_scripts_usage() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = WorkflowCacheBudget.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify workflow_cache_budget_gate [--selftest]\n"
        );
    }
}
