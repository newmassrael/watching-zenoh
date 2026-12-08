// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `resource-budget`: the resource budget of an image is a committed figure, and a change that
//! moves it moves the row.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! resource_budget_gate`, in place of its script. The script stays for `--measure`, which reads a
//! kit run's serial log, and for the modules that import it (`scripts/kit-lane.sh`), until they are
//! ported.
//!
//! The port of the static modes of `scripts/lib/resource_budget_gate.py`, whose docstring states
//! what each row of `deploy/resource_budget.json` holds: `--check` (the table covers the stack
//! gate's population, copies its figure, and a measured peak lies under the static chain and the
//! declared stack), `--selftest` (the rules and the kit-run rules over tables wrong in each way)
//! and `--list` (the keys).
//!
//! Deliberate differences:
//!
//! 1. `--measure KEY --log LOG [--result JSON ...]` is the kit lane's: it reads a serial log and
//!    the harness's result files, which are no files of the tree. Its argument error (no `--log`)
//!    is the script's; past it the port ends with one line naming the script on stderr, exit 2.
//!    The rules it applies are ported whole, since the selftest drives them. `--result` is read
//!    as one value where the script appends each: no mode the port runs reads it.
//! 2. The population is the images whose worst chain `stack_frame_gate.py` commits (`peak`).
//!    The Rust port of that gate holds no figure, so the figures are read from the script's own
//!    syntax (`stack_frame_gate::committed_peaks`), where a reading is committed with its reason.
//!    A script whose table cannot be read, or an image of it the Rust table lacks, is refused with
//!    `resource-budget: FAIL -- <why>` on stderr, exit 1, as is a table that cannot be read or
//!    parsed (the script ends in a traceback).
//! 3. A row that is not a JSON object is read as an empty one, where the script ends in a
//!    traceback; a number past 64 bits is not an int.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde_json::{json, Map, Value};
use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::py::{self, py_repr, py_repr_str, J};
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::stack_frame_gate::{committed_peaks, declared_stack, IMAGES};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "deploy/mcu-freertos-demo/src/main.rs",
        "deploy/mcu-freertos-demo/src/two_session/main.rs",
        "deploy/resource_budget.json",
        "deploy/zephyr-admin-node/overlays/t2g_admin_fixed_tls.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_batching.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_fixed.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_get.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_heap.conf",
        "deploy/zephyr-admin-node/overlays/t2g_client_tls.conf",
        "deploy/zephyr-admin-node/overlays/t2g_fixed.conf",
        "scripts/lib/stack_frame_gate.py",
    ],
    env: &[],
    outside: &[],
};

const TABLE: &str = "deploy/resource_budget.json";
const STACK_SCRIPT: &str = "scripts/lib/stack_frame_gate.py";

/// The keys every row carries, in the script's order, and whether each is a text (else an int).
const ROW_KEYS: [(&str, bool); 8] = [
    ("built_as", true),
    ("static_chain_bytes", false),
    ("peak_stack_bytes", false),
    ("peak_stack_tolerance_bytes", false),
    ("get_median_us", false),
    ("get_median_tolerance_pct", false),
    ("measured", true),
    ("evidence", true),
];

/// The keys a row may carry, each a text.
const OPTIONAL_KEYS: [&str; 2] = ["chain_misses", "latency_source"];

/// The bound `stack_bound_gate.py` computes, committed for the images it holds.
const BOUND_KEY: &str = "static_bound_bytes";
/// The table's object of image key to the reason the kit does not run it.
const OFF_KIT_KEY: &str = "not_measured_on_the_kit";

const LATENCY_SOURCES: [&str; 3] = ["rest-probe", "getter-line", "none"];

/// The keys a row of an image with no latency to hold leaves out.
const LATENCY_KEYS: [&str; 2] = ["get_median_us", "get_median_tolerance_pct"];

/// The line the firmware prints when its stack high-water mark moves.
static STACK_LINE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"stack: peak (\d+) of (\d+) bytes", pyre::NONE));
/// The line an image that asks prints when every query has ended.
static GETTER_LINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"ZEPHYR-WZ-GET done clean=(true|false) .*?\bmedian_us=(\d+)",
        pyre::NONE,
    )
});

/// Image key to its committed worst chain.
type Images = BTreeMap<String, i64>;
/// Image key to its declared stack, in bytes.
type Declared = BTreeMap<String, i64>;

static EMPTY: LazyLock<Map<String, Value>> = LazyLock::new(Map::new);

/// The keys `row` must carry: all of them, but for the median of an image whose latency is "none".
fn required_keys(row: &Map<String, Value>) -> Vec<(&'static str, bool)> {
    let none = row.get("latency_source").and_then(Value::as_str) == Some("none");
    ROW_KEYS
        .iter()
        .copied()
        .filter(|(field, _)| !(none && LATENCY_KEYS.contains(field)))
        .collect()
}

/// An int as Python reads one: a JSON integer, or a bool (which Python's `int` holds).
fn int_value(value: &Value) -> Option<i64> {
    match value {
        Value::Bool(b) => Some(i64::from(*b)),
        Value::Number(n) => n.as_i64(),
        _ => None,
    }
}

/// `isinstance(value, kind)` for a text or an int (a bool is an int).
fn is_kind(value: &Value, text: bool) -> bool {
    if text {
        value.is_string()
    } else {
        int_value(value).is_some()
    }
}

fn kind_name(text: bool) -> &'static str {
    if text {
        "str"
    } else {
        "int"
    }
}

/// `repr` of a JSON value.
fn repr(value: Option<&Value>) -> String {
    match value {
        None => "None".to_string(),
        Some(Value::Number(n)) if !n.is_i64() && !n.is_u64() => n.to_string(),
        Some(v) => py_repr(&J::from_serde(v)),
    }
}

fn int_of(row: &Map<String, Value>, field: &str) -> i64 {
    row.get(field).and_then(int_value).unwrap_or(0)
}

/// Every way `table` fails to hold the population.
fn problems(table: &Value, images: &Images, declared: &Declared) -> Vec<String> {
    let mut out = Vec::new();
    if images.is_empty() {
        return vec![
            "the stack gate commits no worst chain, so this table has no population (a population \
             of zero is green about nothing)"
                .to_string(),
        ];
    }
    let schema = table.get("schema");
    let schema_one = match schema {
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        _ => false,
    };
    if !schema_one {
        out.push(format!("schema is {}, this reader reads 1", repr(schema)));
    }
    let Some(rows) = table.get("images").and_then(Value::as_object) else {
        out.push("`images` is not an object".to_string());
        return out;
    };
    let off_kit = match table.get(OFF_KIT_KEY) {
        None => &*EMPTY,
        Some(Value::Object(o)) => o,
        Some(_) => {
            out.push(format!("`{OFF_KIT_KEY}` is not an object"));
            return out;
        }
    };
    let mut off_keys: Vec<&String> = off_kit.keys().collect();
    off_keys.sort();
    for key in off_keys {
        let reason = off_kit[key].as_str().map_or("", py::strip);
        if reason.is_empty() {
            out.push(format!("{key}: `{OFF_KIT_KEY}` gives no reason"));
        }
        if !images.contains_key(key) {
            out.push(format!(
                "{key}: declared in `{OFF_KIT_KEY}` and the stack gate commits no worst chain for it"
            ));
        }
        if rows.contains_key(key) {
            out.push(format!(
                "{key}: declared in `{OFF_KIT_KEY}` and has a row: it is one or the other"
            ));
        }
    }
    for key in images.keys() {
        if !rows.contains_key(key) && !off_kit.contains_key(key) {
            out.push(format!(
                "{key}: the stack gate commits a worst chain for this image and the table has no row"
            ));
        }
    }
    let row_keys: BTreeSet<&String> = rows.keys().collect();
    for key in &row_keys {
        if !images.contains_key(*key) {
            out.push(format!(
                "{key}: a row with no committed worst chain in the stack gate behind it"
            ));
        }
    }
    for key in row_keys.into_iter().filter(|k| images.contains_key(*k)) {
        let row = rows[key].as_object().unwrap_or(&EMPTY);
        out.extend(row_problems(
            key,
            row,
            images[key],
            declared.get(key).copied(),
        ));
    }
    out
}

/// What is wrong with one image's row.
fn row_problems(
    key: &str,
    row: &Map<String, Value>,
    chain_of_gate: i64,
    declared: Option<i64>,
) -> Vec<String> {
    let mut out = Vec::new();
    let needed = required_keys(row);
    for &(field, text) in &needed {
        match row.get(field) {
            None => out.push(format!("{key}: no `{field}`")),
            Some(v) if !is_kind(v, text) || v.is_boolean() => {
                out.push(format!("{key}: `{field}` is not a {}", kind_name(text)))
            }
            Some(Value::String(s)) if py::strip(s).is_empty() => {
                out.push(format!("{key}: `{field}` is empty"))
            }
            Some(v) if !text && int_value(v).is_some_and(|n| n <= 0) => {
                out.push(format!("{key}: `{field}` is not positive"))
            }
            Some(_) => {}
        }
    }
    let mut unread: Vec<&String> = row
        .keys()
        .filter(|f| {
            !needed.iter().any(|(n, _)| n == f)
                && !OPTIONAL_KEYS.contains(&f.as_str())
                && f.as_str() != BOUND_KEY
        })
        .collect();
    unread.sort();
    for field in unread {
        out.push(format!("{key}: `{field}` is a key nothing reads"));
    }
    for field in OPTIONAL_KEYS {
        if let Some(v) = row.get(field) {
            if v.as_str().is_none_or(|s| py::strip(s).is_empty()) {
                out.push(format!("{key}: `{field}` is not a non-empty str"));
            }
        }
    }
    let source = row.get("latency_source");
    if source.is_some_and(|s| s.as_str().is_none_or(|s| !LATENCY_SOURCES.contains(&s))) {
        let sources: Vec<String> = LATENCY_SOURCES.iter().map(|s| py_repr_str(s)).collect();
        out.push(format!(
            "{key}: `latency_source` is {}, one of ({})",
            repr(source),
            sources.join(", ")
        ));
    }
    if needed
        .iter()
        .any(|&(f, text)| row.get(f).is_none_or(|v| !is_kind(v, text)))
    {
        return out;
    }
    let (peak, chain) = (
        int_of(row, "peak_stack_bytes"),
        int_of(row, "static_chain_bytes"),
    );
    if chain != chain_of_gate {
        out.push(format!(
            "{key}: static_chain_bytes is {chain} and the stack gate commits {chain_of_gate}: they \
             move together or not at all"
        ));
    }
    if row.contains_key("chain_misses") {
        if peak <= chain {
            out.push(format!(
                "{key}: `chain_misses` says the firmware's reading is over the static chain, and \
                 the reading is {peak} against a chain of {chain}: remove the key"
            ));
        }
        if let Some(stack) = declared.filter(|stack| peak * 4 > stack * 3) {
            out.push(format!(
                "{key}: the chain is not a bound for this image, so the reading {peak} must leave a \
                 quarter of the declared stack {stack} free"
            ));
        }
    } else if peak > chain {
        out.push(format!(
            "{key}: the firmware reached {peak} bytes of stack and the static chain is {chain}: the \
             chain misses a path the image takes"
        ));
    }
    if let Some(stack) = declared.filter(|stack| peak > *stack) {
        out.push(format!(
            "{key}: the measured peak {peak} is over the declared stack {stack}"
        ));
    }
    if let Some(bound) = row.get(BOUND_KEY) {
        match bound.as_i64().filter(|b| *b > 0 && !bound.is_boolean()) {
            None => out.push(format!("{key}: `{BOUND_KEY}` is not a positive int")),
            Some(bound) => {
                if bound < peak {
                    out.push(format!(
                        "{key}: the measured peak {peak} is above `{BOUND_KEY}` {bound}: a bound \
                         the measurement exceeds is a hole in the model"
                    ));
                }
                if bound < chain {
                    out.push(format!(
                        "{key}: `{BOUND_KEY}` {bound} is under the direct chain {chain}, which it \
                         contains"
                    ));
                }
                if let Some(stack) = declared.filter(|stack| bound * 4 > stack * 3) {
                    out.push(format!(
                        "{key}: `{BOUND_KEY}` {bound} is over three quarters of the declared stack \
                         {stack}"
                    ));
                }
            }
        }
    }
    let tolerance = int_of(row, "get_median_tolerance_pct");
    if needed.iter().any(|(f, _)| *f == "get_median_tolerance_pct")
        && !(1..100).contains(&tolerance)
    {
        out.push(format!(
            "{key}: get_median_tolerance_pct is not between 0 and 100"
        ));
    }
    out
}

/// The last `stack: peak N of M bytes` of a log.
fn last_stack_line(log: &str) -> Option<(i64, i64)> {
    STACK_LINE
        .finditer(log)
        .last()
        .map(|m| (py::int(m.g(1)).unwrap_or(0), py::int(m.g(2)).unwrap_or(0)))
}

/// The median of the GET round trips over the result files, in microseconds, and how many answers
/// were wrong.
fn get_medians_us(results: &[Value]) -> Option<(f64, i64)> {
    let mut samples: Vec<f64> = Vec::new();
    let mut bad = 0;
    for result in results {
        for field in ["get_status_ms", "get_config_ms"] {
            if let Some(ms) = result.get(field).and_then(Value::as_array) {
                samples.extend(ms.iter().filter_map(Value::as_f64).map(|ms| 1000.0 * ms));
            }
        }
        bad += result
            .get("get_status_bad")
            .and_then(int_value)
            .unwrap_or(0)
            + result
                .get("get_config_bad")
                .and_then(int_value)
                .unwrap_or(0);
    }
    if samples.is_empty() {
        return None;
    }
    samples.sort_by(f64::total_cmp);
    let n = samples.len();
    let median = if n % 2 == 1 {
        samples[n / 2]
    } else {
        (samples[n / 2 - 1] + samples[n / 2]) / 2.0
    };
    Some((median, bad))
}

/// The window a latency must lie in: the row's median plus or minus its tolerance.
fn latency_window(row: &Map<String, Value>) -> (f64, f64) {
    let median = int_of(row, "get_median_us") as f64;
    let tolerance = int_of(row, "get_median_tolerance_pct") as f64;
    (
        median * (100.0 - tolerance) / 100.0,
        median * (100.0 + tolerance) / 100.0,
    )
}

/// Where a kit run lies outside `row`.
fn measure_problems(
    row: &Map<String, Value>,
    declared: Option<i64>,
    log: &str,
    results: &[Value],
) -> Vec<String> {
    let mut out = Vec::new();
    match last_stack_line(log) {
        None => out.push(
            "the log has no `stack: peak N of M bytes` line: the firmware did not say what it used"
                .to_string(),
        ),
        Some((used, size)) => {
            let (peak, tolerance) = (
                int_of(row, "peak_stack_bytes"),
                int_of(row, "peak_stack_tolerance_bytes"),
            );
            if !(peak - tolerance..=peak + tolerance).contains(&used) {
                out.push(format!(
                    "the stack peak is {used} bytes, the row holds {peak} +/- {tolerance}"
                ));
            }
            if let Some(stack) = declared.filter(|stack| size != *stack) {
                out.push(format!(
                    "the firmware says its stack is {size} bytes and the image declares {stack}"
                ));
            }
        }
    }
    let median = int_of(row, "get_median_us");
    let tolerance = int_of(row, "get_median_tolerance_pct");
    match row.get("latency_source").and_then(Value::as_str) {
        Some("none") => {
            if !results.is_empty() {
                out.push(
                    "this row holds no latency: result files of a GET probe are not its instrument"
                        .to_string(),
                );
            }
        }
        Some("getter-line") => {
            if !results.is_empty() {
                out.push(
                    "this row's latency is the image's own getter line: result files of the REST \
                     probe are not its instrument"
                        .to_string(),
                );
            }
            match GETTER_LINE.finditer(log).last() {
                None => out.push(
                    "the log has no `ZEPHYR-WZ-GET done` line: the image did not say how its \
                     queries went"
                        .to_string(),
                ),
                Some(hit) => {
                    let value = py::int(hit.g(2)).unwrap_or(0) as f64;
                    if hit.g(1) != "true" {
                        out.push(
                            "the getter says its run was not clean: a latency of unanswered queries \
                             is not one"
                                .to_string(),
                        );
                    }
                    let (low, high) = latency_window(row);
                    if !(low..=high).contains(&value) {
                        out.push(format!(
                            "the getter's median is {value} us, the row holds {median} us +/- \
                             {tolerance} percent ({low:.0} to {high:.0})"
                        ));
                    }
                }
            }
        }
        _ if !results.is_empty() => match get_medians_us(results) {
            None => out.push("the result files hold no GET round trip".to_string()),
            Some((value, bad)) => {
                if bad != 0 {
                    out.push(format!(
                        "{bad} answer(s) of the kit's queries were wrong: a latency of wrong \
                         answers is not one"
                    ));
                }
                let (low, high) = latency_window(row);
                if !(low..=high).contains(&value) {
                    out.push(format!(
                        "the GET median is {value:.0} us, the row holds {median} us +/- {tolerance} \
                         percent ({low:.0} to {high:.0})"
                    ));
                }
            }
        },
        _ => {}
    }
    out
}

/// The population: the images whose worst chain the stack gate commits.
fn population(cx: &Context) -> Result<Images, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let source = match corpus.text(STACK_SCRIPT) {
        Ok(Some(source)) => source,
        Ok(None) => return Err(format!("{STACK_SCRIPT}: not a file of the tree")),
        Err(e) => return Err(format!("{STACK_SCRIPT}: {e}")),
    };
    let peaks = committed_peaks(source).map_err(|e| format!("{STACK_SCRIPT}: {e}"))?;
    Ok(peaks
        .into_iter()
        .filter_map(|(key, peak)| peak.map(|peak| (key, peak)))
        .collect())
}

fn declared_stacks(cx: &Context, images: &Images) -> Result<Declared, String> {
    images
        .keys()
        .map(|key| {
            let image = IMAGES.iter().find(|image| image.key == key).ok_or_else(|| {
                format!("resource-budget: FAIL -- {key} is an image of {STACK_SCRIPT} that stack_frame_gate::IMAGES lacks")
            })?;
            declared_stack(image, cx).map(|stack| (key.clone(), stack))
        })
        .collect()
}

fn read_table(cx: &Context) -> Result<Value, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    match corpus.text(TABLE) {
        Ok(Some(text)) => py::json_loads(text.as_bytes()).map_err(|e| format!("{TABLE}: {e}")),
        Ok(None) => Err(format!("{TABLE}: not a file of the tree")),
        Err(e) => Err(format!("{TABLE}: {e}")),
    }
}

fn check(cx: &Context) -> Report {
    let images = match population(cx) {
        Ok(images) => images,
        Err(e) => return Report::refused(format!("resource-budget: FAIL -- {e}")),
    };
    let declared = if images.is_empty() {
        Declared::new()
    } else {
        match declared_stacks(cx, &images) {
            Ok(declared) => declared,
            Err(e) => return Report::refused(e),
        }
    };
    let table = match read_table(cx) {
        Ok(table) => table,
        Err(e) => return Report::refused(format!("resource-budget: FAIL -- {e}")),
    };
    let found = problems(&table, &images, &declared);
    let mut report = Report::default();
    for line in &found {
        report.err(format!("  resource-budget FAIL: {line}"));
    }
    if !found.is_empty() {
        report.code = 1;
        return report;
    }
    let rows = table
        .get("images")
        .and_then(Value::as_object)
        .unwrap_or(&EMPTY);
    let mut keys: Vec<&String> = rows.keys().collect();
    keys.sort();
    for key in keys {
        let row = rows[key].as_object().unwrap_or(&EMPTY);
        let stack = declared.get(key).copied().unwrap_or(0);
        let peak = int_of(row, "peak_stack_bytes");
        let not_a_bound = if row.contains_key("chain_misses") {
            " (the chain is not a bound here)"
        } else {
            ""
        };
        let source = row.get("latency_source").and_then(Value::as_str);
        let latency = if source == Some("none") {
            "no latency held".to_string()
        } else {
            format!(
                "GET {} us ({})",
                int_of(row, "get_median_us"),
                source.unwrap_or(LATENCY_SOURCES[0])
            )
        };
        report.out(format!(
            "  resource-budget: {key}: static chain {}{not_a_bound}, measured peak {peak} of \
             {stack} ({} bytes of margin), {latency}",
            int_of(row, "static_chain_bytes"),
            stack - peak
        ));
    }
    report.out(format!("  resource-budget: {} image(s) held", rows.len()));
    report
}

/// A value the selftest compares, shown as Python's `repr` shows it.
#[derive(PartialEq)]
enum Shown {
    Lines(Vec<String>),
    Bool(bool),
    Pair(Option<(i64, i64)>),
}

impl Shown {
    fn repr(&self) -> String {
        match self {
            Shown::Lines(lines) => format!(
                "[{}]",
                lines
                    .iter()
                    .map(|l| py_repr_str(l))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Shown::Bool(true) => "True".to_string(),
            Shown::Bool(false) => "False".to_string(),
            Shown::Pair(None) => "None".to_string(),
            Shown::Pair(Some((a, b))) => format!("({a}, {b})"),
        }
    }
}

/// `dict(base, **changes)`
fn with(base: &Value, changes: Value) -> Value {
    let mut out = base.clone();
    if let (Some(o), Value::Object(changes)) = (out.as_object_mut(), changes) {
        o.extend(changes);
    }
    out
}

/// `base` without `fields`.
fn without(base: &Value, fields: &[&str]) -> Value {
    let mut out = base.clone();
    if let Some(o) = out.as_object_mut() {
        o.retain(|k, _| !fields.contains(&k.as_str()));
    }
    out
}

fn obj(value: &Value) -> &Map<String, Value> {
    value.as_object().unwrap_or(&EMPTY)
}

/// The selftest's failures: each label whose value is not the wanted one.
#[derive(Default)]
struct Expect(Vec<String>);

impl Expect {
    fn eq(&mut self, label: &str, got: Shown, want: Shown) {
        if got != want {
            self.0
                .push(format!("{label}: got {}, want {}", got.repr(), want.repr()));
        }
    }

    fn lines(&mut self, label: &str, got: Vec<String>, want: &[&str]) {
        let want = want.iter().map(|w| (*w).to_string()).collect();
        self.eq(label, Shown::Lines(got), Shown::Lines(want));
    }

    fn holds(&mut self, label: &str, got: bool) {
        self.eq(label, Shown::Bool(got), Shown::Bool(true));
    }
}

fn base_row() -> Value {
    json!({
        "built_as": "x", "static_chain_bytes": 6808, "peak_stack_bytes": 5936,
        "peak_stack_tolerance_bytes": 16, "get_median_us": 400, "get_median_tolerance_pct": 30,
        "measured": "m", "evidence": "e",
    })
}

fn table_of(rows: Value) -> Value {
    json!({"schema": 1, "images": rows})
}

/// The table rules.
fn table_cases(x: &mut Expect) {
    let row = base_row();
    let images: Images = BTreeMap::from([("k".to_string(), 6808)]);
    let declared: Declared = BTreeMap::from([("k".to_string(), 9216)]);
    let mut case = |label: &str, table: Value, want: Option<&str>| {
        let found = problems(&table, &images, &declared);
        match want {
            None => x.lines(label, found, &[]),
            Some(want) => x.holds(label, found.iter().any(|p| p.contains(want))),
        }
    };
    case(
        "a table that holds its population is clean",
        table_of(json!({"k": row})),
        None,
    );
    case("an image with no row", table_of(json!({})), Some("no row"));
    case(
        "a row with no image behind it",
        table_of(json!({"k": row, "z": row})),
        Some("no committed worst chain"),
    );
    case(
        "a static figure that moved alone",
        table_of(json!({"k": with(&row, json!({"static_chain_bytes": 7000}))})),
        Some("move together"),
    );
    case(
        "a measured peak over the static chain",
        table_of(json!({"k": with(&row, json!({"peak_stack_bytes": 6900}))})),
        Some("misses a path"),
    );
    case(
        "a measured peak over the declared stack",
        table_of(
            json!({"k": with(&row, json!({"static_chain_bytes": 6808, "peak_stack_bytes": 9300}))}),
        ),
        Some("over the declared stack"),
    );
    let asker = with(
        &row,
        json!({"static_chain_bytes": 6808, "peak_stack_bytes": 6900,
               "chain_misses": "a call through a register", "latency_source": "getter-line"}),
    );
    case(
        "a named chain that misses a path, with room left",
        table_of(json!({"k": asker})),
        None,
    );
    case(
        "a named chain that misses nothing: the key outlived its reason",
        table_of(json!({"k": with(&asker, json!({"peak_stack_bytes": 5936}))})),
        Some("remove the key"),
    );
    case(
        "a named chain whose reading leaves less than a quarter of the stack",
        table_of(json!({"k": with(&asker, json!({"peak_stack_bytes": 7000}))})),
        Some("quarter"),
    );
    case(
        "an empty reason",
        table_of(json!({"k": with(&asker, json!({"chain_misses": " "}))})),
        Some("non-empty"),
    );
    case(
        "a latency source nothing reads",
        table_of(json!({"k": with(&row, json!({"latency_source": "guess"}))})),
        Some("latency_source"),
    );
    case(
        "a key nothing reads",
        table_of(json!({"k": with(&row, json!({"extra": 1}))})),
        Some("nothing reads"),
    );
    let nolatency = without(&row, &LATENCY_KEYS);
    case(
        "a row that holds no latency needs no median",
        table_of(json!({"k": with(&nolatency, json!({"latency_source": "none"}))})),
        None,
    );
    case(
        "a row that holds a latency needs its median",
        table_of(json!({"k": nolatency})),
        Some("no `get_median_us`"),
    );
    case(
        "a row that holds no latency and carries a median anyway",
        table_of(json!({"k": with(&row, json!({"latency_source": "none"}))})),
        Some("nothing reads"),
    );
    case(
        "a bound that holds",
        table_of(json!({"k": with(&row, json!({"static_bound_bytes": 6900}))})),
        None,
    );
    case(
        "a bound under the measured peak: a hole in the model",
        table_of(json!({"k": with(&row, json!({"static_bound_bytes": 5900}))})),
        Some("hole in the model"),
    );
    case(
        "a bound under the direct chain it contains",
        table_of(
            json!({"k": with(&row, json!({"peak_stack_bytes": 5000, "static_bound_bytes": 6800}))}),
        ),
        Some("under the direct chain"),
    );
    case(
        "a bound over three quarters of the stack",
        table_of(json!({"k": with(&row, json!({"static_bound_bytes": 7000}))})),
        Some("three quarters"),
    );
    case(
        "a bound that is not a number",
        table_of(json!({"k": with(&row, json!({"static_bound_bytes": "x"}))})),
        Some("positive int"),
    );
    case(
        "a missing figure",
        table_of(json!({"k": without(&row, &["get_median_us"])})),
        Some("no `get_median_us`"),
    );
    case(
        "a tolerance of nothing",
        table_of(json!({"k": with(&row, json!({"get_median_tolerance_pct": 0}))})),
        Some("between 0 and 100"),
    );
    case(
        "a wrong schema",
        json!({"schema": 2, "images": {"k": row}}),
        Some("schema"),
    );
    x.holds(
        "an empty population is a finding",
        !problems(
            &table_of(json!({"k": row})),
            &Images::new(),
            &Declared::new(),
        )
        .is_empty(),
    );
    let two: Images = BTreeMap::from([("k".to_string(), 6808), ("o".to_string(), 4012)]);
    let declared_two: Declared =
        BTreeMap::from([("k".to_string(), 9216), ("o".to_string(), 32768)]);
    let off = json!({"schema": 1, "images": {"k": row}, OFF_KIT_KEY: {"o": "a QEMU image: no kit reading"}});
    x.lines(
        "an image declared off the kit needs no row",
        problems(&off, &two, &declared_two),
        &[],
    );
    let has = |table: &Value, fragment: &str| {
        problems(table, &two, &declared_two)
            .iter()
            .any(|p| p.contains(fragment))
    };
    x.holds(
        "an image with a chain, no row and no declaration is a finding",
        has(&table_of(json!({"k": row})), "no row"),
    );
    x.holds(
        "a declaration with a row beside it is a finding",
        has(
            &with(&off, json!({"images": {"k": row, "o": row}})),
            "it is one or the other",
        ),
    );
    x.holds(
        "a declaration for an image with no committed chain is a finding",
        has(
            &with(&off, json!({OFF_KIT_KEY: {"o": "r", "z": "r"}})),
            "commits no worst chain for it",
        ),
    );
    x.holds(
        "a declaration without a reason is a finding",
        has(
            &with(&off, json!({OFF_KIT_KEY: {"o": " "}})),
            "gives no reason",
        ),
    );
}

/// The kit-run rules.
fn measure_cases(x: &mut Expect) {
    let row = base_row();
    let nolatency = with(
        &without(&row, &LATENCY_KEYS),
        json!({"latency_source": "none"}),
    );
    let peak_line = "stack: peak 5936 of 9216 bytes\n";
    x.lines(
        "a run is not held to a latency the row does not hold",
        measure_problems(obj(&nolatency), Some(9216), peak_line, &[]),
        &[],
    );
    x.holds(
        "a result file of a GET probe is not that row's instrument",
        measure_problems(
            obj(&nolatency),
            Some(9216),
            peak_line,
            &[json!({"get_status_ms": [0.4]})],
        )
        .iter()
        .any(|p| p.contains("holds no latency")),
    );
    let log = "boot\nstack: peak 5900 of 9216 bytes\nstack: peak 5944 of 9216 bytes\n";
    x.eq(
        "the last stack line is read",
        Shown::Pair(last_stack_line(log)),
        Shown::Pair(Some((5944, 9216))),
    );
    x.eq(
        "no stack line",
        Shown::Pair(last_stack_line("nothing")),
        Shown::Pair(None),
    );
    let inside = json!({"get_status_ms": [0.39, 0.40, 0.41], "get_config_ms": [0.40],
                        "get_status_bad": 0, "get_config_bad": 0});
    let r = obj(&row);
    x.lines(
        "a run inside the row",
        measure_problems(r, Some(9216), log, std::slice::from_ref(&inside)),
        &[],
    );
    let fails = |declared: i64, log: &str, results: &[Value]| {
        !measure_problems(r, Some(declared), log, results).is_empty()
    };
    x.holds(
        "a peak outside its tolerance",
        fails(
            9216,
            "stack: peak 6000 of 9216 bytes",
            std::slice::from_ref(&inside),
        ),
    );
    x.holds(
        "a wrong stack size",
        fails(8192, log, std::slice::from_ref(&inside)),
    );
    let slow = with(
        &inside,
        json!({"get_status_ms": [0.9], "get_config_ms": [0.9]}),
    );
    x.holds("a slow run", fails(9216, log, &[slow]));
    let fast = with(
        &inside,
        json!({"get_status_ms": [0.1], "get_config_ms": [0.1]}),
    );
    x.holds(
        "a run much faster than the row says the row is stale",
        fails(9216, log, &[fast]),
    );
    x.holds(
        "a wrong answer",
        fails(9216, log, &[with(&inside, json!({"get_status_bad": 1}))]),
    );
    x.holds(
        "no stack line",
        fails(9216, "boot", std::slice::from_ref(&inside)),
    );
    let getter_row = with(
        &row,
        json!({"get_median_us": 300, "get_median_tolerance_pct": 50, "peak_stack_bytes": 5944,
               "latency_source": "getter-line"}),
    );
    let g = obj(&getter_row);
    let ran = format!(
        "{log}ZEPHYR-WZ-GET done clean=true issued=2050 finished=2050 replies=2050 errors=0 \
         timeouts=0 refused=0 bytes=1 timed=2000 min_us=200 median_us=300 p99_us=1300 max_us=4000 \
         elapsed_us=7 resolution_us=100\n"
    );
    let getter_fails =
        |log: &str, results: &[Value]| !measure_problems(g, Some(9216), log, results).is_empty();
    x.lines(
        "a getter run inside the row",
        measure_problems(g, Some(9216), &ran, &[]),
        &[],
    );
    x.holds(
        "a getter run that was not clean",
        getter_fails(&ran.replace("clean=true", "clean=false"), &[]),
    );
    x.holds(
        "a getter run too slow",
        getter_fails(&ran.replace("median_us=300", "median_us=600"), &[]),
    );
    x.holds(
        "a getter run too fast: the row is stale",
        getter_fails(&ran.replace("median_us=300", "median_us=100"), &[]),
    );
    x.holds("a getter row with no getter line", getter_fails(log, &[]));
    x.holds(
        "a getter row given the REST probe's files",
        getter_fails(&ran, &[inside]),
    );
}

fn selftest() -> Report {
    let mut x = Expect::default();
    table_cases(&mut x);
    measure_cases(&mut x);
    let mut report = Report::default();
    for line in &x.0 {
        report.err(format!("  resource-budget selftest FAIL: {line}"));
    }
    if x.0.is_empty() {
        report.out("  resource-budget selftest: the rules hold over tables wrong in each way");
    } else {
        report.code = 1;
    }
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::value(&["--measure"], "measure").metavar("KEY"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--list"], "list"),
    Arg::value(&["--log"], "log"),
    Arg::value(&["--result"], "result"),
])
.description(
    "R3449 (no register item) -- the resource budget of an image is a figure that is committed, and a",
)
.groups(&[Group {
    dests: &["check", "measure", "selftest", "list"],
    required: true,
}]);

struct ResourceBudget;

pub const GATE: &dyn Gate = &ResourceBudget;

impl Gate for ResourceBudget {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/resource_budget_gate.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        if args.flag("list") {
            return match population(cx) {
                Ok(images) => {
                    let mut report = Report::default();
                    report.out(images.keys().cloned().collect::<Vec<_>>().join("\n"));
                    report
                }
                Err(e) => Report::refused(format!("resource-budget: FAIL -- {e}")),
            };
        }
        if args.value("measure").is_some_and(|key| !key.is_empty()) {
            if args.value("log").is_none() {
                return CLI.error(prog, "--measure needs --log").into();
            }
            let mut report = Report::refused(
                "resource_budget_gate.py: --measure reads a kit run's serial log and result files, \
                 which is the kit lane's; this port reads only the tree",
            );
            report.code = 2;
            return report;
        }
        check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "resource_budget_gate");
    }

    #[test]
    fn resource_budget_gate_table_rules_hold() {
        let mut x = Expect::default();
        table_cases(&mut x);
        assert!(x.0.is_empty(), "{:#?}", x.0);
    }

    #[test]
    fn resource_budget_gate_measure_rules_hold() {
        let mut x = Expect::default();
        measure_cases(&mut x);
        assert!(x.0.is_empty(), "{:#?}", x.0);
    }

    #[test]
    fn resource_budget_gate_selftest_prints_its_line() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  resource-budget selftest: the rules hold over tables wrong in each way\n"
        );
    }

    #[test]
    fn resource_budget_gate_names_a_wrong_schema_and_source_in_python_form() {
        let images: Images = BTreeMap::from([("k".to_string(), 6808)]);
        let declared: Declared = BTreeMap::from([("k".to_string(), 9216)]);
        let table = json!({"images": {"k": with(&base_row(), json!({"latency_source": 5}))}});
        let found = problems(&table, &images, &declared);
        assert_eq!(found[0], "schema is None, this reader reads 1");
        assert_eq!(
            found[2],
            "k: `latency_source` is 5, one of ('rest-probe', 'getter-line', 'none')"
        );
        assert_eq!(found[1], "k: `latency_source` is not a non-empty str");
        let truthy = json!({"schema": true, "images": {"k": base_row()}});
        assert!(problems(&truthy, &images, &declared).is_empty());
    }

    #[test]
    fn resource_budget_gate_reads_the_committed_peaks_of_the_stack_script() {
        let source = "IMAGES = (\n    Image(\n        key=\"a\",\n        unit=4,\n        # a note\n        peak=6956,\n    ),\n    Image(key=\"b\", unit=1),\n)\n";
        assert_eq!(
            committed_peaks(source).unwrap(),
            vec![("a".to_string(), Some(6956)), ("b".to_string(), None)]
        );
        assert!(committed_peaks("IMAGES = (Image(key=\"a\", peak=\"x\"),)\n").is_err());
        assert!(committed_peaks("OTHER = 1\n").is_err());
    }

    #[test]
    fn resource_budget_gate_refuses_the_kit_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let report = GATE.main(&cx, &argv(&["--measure", "k"]));
        assert_eq!(report.code, 2);
        assert!(report.stderr.ends_with("error: --measure needs --log\n"));
        let report = GATE.main(&cx, &argv(&["--measure", "k", "--log", "x"]));
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .starts_with("resource_budget_gate.py: --measure"));
    }
}
