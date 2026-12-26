// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `completeness`: the completeness scoreboard, four criteria each held to a ratchet row of
//! `deploy/completeness_ratchet.json`.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate's check as `scripts/wz-verify.sh
//! completeness_gate`, in place of its script. The script stays for the criterion that reads the
//! catalogue `WZ_FEATURE_CATALOGUE` names, which the port refuses, and for its selftest.
//!
//! The port of `scripts/lib/completeness_gate.py`, whose docstring states the criteria, where
//! each figure comes from and what the board does not claim. `--check`, `--report` and
//! `--selftest` print what the script prints, byte for byte, on a tree where the two readers
//! agree.
//!
//! Deliberate differences:
//!
//! 1. Criterion (b) reads a document outside the tree (`WZ_FEATURE_CATALOGUE`) against the
//!    validated declaration (`wz_config.load_decl`), which no port gives yet: with the variable
//!    set, `--check` and `--report` are refused with exit 2 and one line naming the script. Unset,
//!    which is how every lane runs it, (b) is NOT-MEASURED in both.
//! 2. "Today", which a notice's row carries, is the UTC date; the script's `date.today()` is the
//!    local one.
//! 3. The program lane's private-internals set (`pico_upstream_programs.private_internals`) is
//!    the paths of its `NOT_RUN` table whose reason is the private-layer one, held here as
//!    [`PRIVATE_INTERNALS`]; the script imports it. A change to that table is a change here.
//! 4. The vendored zenoh-pico programs are the files of the submodule's own HEAD
//!    (`Corpus::submodule`), where the script globs its working tree; a gate file and a contract
//!    gate's file exist when the tree tracks them.
//! 5. A ratchet table, store or run-ci.sh that cannot be read is refused with the corpus's or
//!    serde_json's message, where the script prints Python's (or a traceback). A selftest case that
//!    fails prints its values in the port's notation.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use wz_corpus::argparse::Group;

use crate::gate::{prog, Arg, Cli, Context, Gate, Origin, Reads, Report};
use crate::gates::logic_census_coverage_gate;
use crate::gates::workflow_cache_budget_gate::{iso_text, today};
use crate::gates::z8_expectation_gate::shlex_split;
use crate::text::{fnmatch, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &["WZ_FEATURE_CATALOGUE"],
    outside: &["the checkout of vendor/zenoh-pico", "the clock"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

pub const RATCHET: &str = "deploy/completeness_ratchet.json";
pub const RUNCI: &str = "scripts/run-ci.sh";
const CATALOGUE_ENV: &str = "WZ_FEATURE_CATALOGUE";
const INTEGRATION_TESTS: &str = "crates/wz-integration-tests/tests/it/files";
/// The store, whose inventory holds the atoms and the debt ids.
const STORE: &str = "docs/.atomic/workspace.atomic.json";
const PRESET_PREFIX: &str = "preset-";
const DEBT_PREFIX: &str = "debt-";
const STATES: [&str; 3] = ["locked", "ratchet", "local"];
const BETTER: [&str; 2] = ["lower", "higher"];

/// `pico_upstream_programs.private_internals()`: the programs its lane leaves out because they
/// reach zenoh-pico's private layer.
pub const PRIVATE_INTERNALS: [&str; 3] = [
    "tests/z_api_admin_space_test.c",
    "tests/z_api_source_info_test.c",
    "tests/z_api_timestamp_test.c",
];

static DATE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\d{4}-\d{2}-\d{2}$", pyre::NONE));
static PENDING_DEBT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^pending:[a-z0-9][a-z0-9-]*$", pyre::NONE));
static STORE_DEBT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^debt-[a-z0-9][a-z0-9-]*$", pyre::NONE));
static MACRO_BLOCK: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^upstream_tests! \{\n(.*?)^\}", pyre::MS));
static MACRO_ENTRY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*[a-z]+\s+[a-z0-9_]+\s*=>\s*"([^"]+)""#, pyre::M));
static DIRECT_RUN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"\brun_upstream_test\(\s*"([^"]+)""#, pyre::NONE));
static PINNED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bpinned\(\s*"([^"]+)"[^;]*?Control::(RunsBesideAZenohd|CannotLink)"#,
        pyre::NONE,
    )
});
static SWITCH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^(capability|policy|limit):([A-Za-z0-9_-]+)(?:=([a-z0-9-]+))?$",
        pyre::NONE,
    )
});
static FN_WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));
/// `runci_sandbox.FN_OPEN_RE`.
static FN_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_]*)\(\) \{", pyre::NONE));
/// `runci_plan.DISPATCH`.
static DISPATCH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^run_layer ([A-Za-z0-9]+) (layer_[a-z0-9_]+) \|\| overall=1$",
        pyre::M,
    )
});
/// `depth_axis_census.HEAD_TAG`.
static HEAD_TAG: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*([A-Za-z][A-Za-z0-9-]*)", pyre::NONE));

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--report"], "report"),
])
.description(
    "R4583 (no register item) -- the completeness scoreboard: wz's architecture is held to be",
)
.groups(&[Group {
    dests: &["check", "selftest", "report"],
    required: true,
}]);

/// A figure that cannot be read: never a silent pass.
type Fatal = String;

// ---- (a) upstream tests on wz ----

/// One upstream test suite: the integration-test files that run it on wz and, where the tree
/// vendors upstream, the directory of its programs and the globs of their names.
#[derive(Clone, Copy, Debug)]
pub struct Suite {
    pub key: &'static str,
    pub title: &'static str,
    pub files: &'static [&'static str],
    pub upstream_dir: &'static str,
    pub upstream_globs: &'static [&'static str],
    pub private_internals: bool,
}

pub const SUITES: [Suite; 2] = [
    Suite {
        key: "pico-api",
        title: "zenoh-pico API tests",
        files: &[
            "pico_upstream_api_tests_on_wz",
            "pico_local_delivery_upstream_tests_on_wz",
        ],
        upstream_dir: "vendor/zenoh-pico/tests",
        upstream_globs: &["z_api_*_test.c", "z_client_test.c"],
        private_internals: true,
    },
    Suite {
        key: "zenoh-c",
        title: "zenoh-c tests",
        files: &["zenoh_c_upstream_api_tests_on_wz"],
        upstream_dir: "",
        upstream_globs: &[],
        private_internals: false,
    },
];

/// What one test file declares about upstream programs.
#[derive(Debug, Default)]
pub struct Declared {
    pub runs: Vec<String>,
    pub pinned_control_runs: Vec<String>,
    pub pinned_neither: Vec<String>,
}

impl Declared {
    pub fn tests(&self) -> usize {
        self.runs.len() + self.pinned_control_runs.len() + self.pinned_neither.len()
    }
}

pub fn declared(source: &str) -> Declared {
    let mut out = Declared::default();
    for block in MACRO_BLOCK.finditer(source) {
        out.runs.extend(MACRO_ENTRY.findall(block.g(1)));
    }
    out.runs.extend(DIRECT_RUN.findall(source));
    for m in PINNED.finditer(source) {
        if m.g(2) == "RunsBesideAZenohd" {
            out.pinned_control_runs.push(m.g(1).to_string());
        } else {
            out.pinned_neither.push(m.g(1).to_string());
        }
    }
    out
}

/// The guarded run a line of run-ci.sh makes, from `_runci_guarded_test` on: the line itself, or
/// the command of a leg of a ledger (`_runci_leg <name> [--after <legs>] -- <command>`), whose
/// status the ledger reads.
fn guarded_run(words: &str) -> Option<&str> {
    if words.starts_with("_runci_guarded_test") {
        return Some(words);
    }
    let (_, command) = words.strip_prefix("_runci_leg ")?.split_once(" -- ")?;
    let command = py::strip(command);
    command
        .starts_with("_runci_guarded_test")
        .then_some(command)
}

/// The line of the guarded run of the lane invocation that runs every test of `stem`.
pub fn whole_file_guard(runci: &str, stem: &str) -> Result<usize, Fatal> {
    let lines: Vec<&str> = runci.split('\n').collect();
    let want = ["wz_test_args", "wz-integration-tests", stem];
    let mut found: Vec<usize> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if py::split_ws(line) != want {
            continue;
        }
        for (j, raw) in lines.iter().enumerate().skip(i + 1).take(3) {
            let words = py::strip(py::strip(raw).trim_end_matches('\\'));
            let Some(guarded) = guarded_run(words) else {
                continue;
            };
            shlex_split(guarded).map_err(|e| {
                format!("{RUNCI}:{}: the guard of {stem} does not read ({e})", j + 1)
            })?;
            found.push(j + 1);
            break;
        }
    }
    if found.len() != 1 {
        return Err(format!(
            "{RUNCI}: {} whole-file guarded run(s) of {stem}; one is read",
            found.len()
        ));
    }
    Ok(found[0])
}

/// The figures of one suite.
#[derive(Clone, Debug)]
pub struct SuiteReading {
    pub suite: Suite,
    pub wz_passes: usize,
    pub control_passes: usize,
    pub population: usize,
    pub lanes: Vec<String>,
    pub population_checked: bool,
}

impl SuiteReading {
    pub fn shortfall(&self) -> usize {
        self.control_passes.saturating_sub(self.wz_passes)
    }
}

/// The directory of the test records (`scripts/lib/test_sets.py`).
pub const TEST_SETS: &str = "deploy/test-sets";
const TEST_SETS_SEP: &str = " :: ";

/// The keys of a row table's rows (`scripts/lib/row_table.py`): a row is `"<key>" = "<value>"`
/// on one line, and a key holds no quote (the record's writer escapes one).
fn row_keys(text: &str) -> impl Iterator<Item = &str> {
    text.split('\n')
        .filter_map(|line| line.strip_prefix('"'))
        .filter_map(|rest| rest.split_once("\" = \"").map(|(key, _)| key))
}

/// The names a layer's record and its pending files hold, less the names `removed.toml` lets go
/// (`test_sets.recorded`).
pub fn recorded(corpus: &Corpus, layer: &str) -> Result<BTreeSet<String>, Fatal> {
    let mut paths = vec![format!("{TEST_SETS}/{layer}.txt")];
    paths.extend(corpus.glob(&format!("{TEST_SETS}/pending/{layer}.*.txt"))?);
    let mut names = BTreeSet::new();
    for path in &paths {
        if let Some(text) = corpus.text(path).map_err(|e| e.to_string())? {
            names.extend(
                row_keys(text)
                    .filter_map(|k| k.split_once(TEST_SETS_SEP).map(|(_, n)| n.to_string())),
            );
        }
    }
    if let Some(text) = corpus
        .text(&format!("{TEST_SETS}/removed.toml"))
        .map_err(|e| e.to_string())?
    {
        for key in row_keys(text) {
            if let Some((l, name)) = key.split_once(TEST_SETS_SEP) {
                if l == layer {
                    names.remove(name);
                }
            }
        }
    }
    Ok(names)
}

/// The names the test records of some layers hold (`recorded`, over each layer).
pub type RecordedNames<'a> = dyn Fn(&[String]) -> Result<BTreeSet<String>, Fatal> + 'a;

/// How many of a record's names are tests of the integration test file `stem`.
pub fn file_tests(stem: &str, names: &BTreeSet<String>) -> usize {
    let prefix = format!("files::{stem}::");
    names
        .iter()
        .filter(|n| {
            n.strip_prefix("wz-integration-tests|")
                .and_then(|rest| rest.split_once('|'))
                .is_some_and(|(_, test)| test.starts_with(&prefix))
        })
        .count()
}

/// The figures of one suite: `sources` maps a file stem to its text, `upstream` lists the
/// upstream program names when the tree holds them, `private` the programs neither count holds,
/// and `recorded(layers)` the names the test records of those layers hold, of which the file's
/// must be as many as it declares.
pub fn read_suite(
    suite: &Suite,
    runci: &str,
    sources: &BTreeMap<String, String>,
    lanes: &Lanes,
    upstream: Option<&[String]>,
    private: &BTreeSet<String>,
    recorded: &RecordedNames<'_>,
) -> Result<SuiteReading, Fatal> {
    let mut runs: BTreeSet<String> = BTreeSet::new();
    let mut control: BTreeSet<String> = BTreeSet::new();
    let mut everything: BTreeSet<String> = BTreeSet::new();
    let mut lane_set: BTreeSet<String> = BTreeSet::new();
    for stem in suite.files {
        let Some(source) = sources.get(*stem) else {
            return Err(format!(
                "{INTEGRATION_TESTS}/{stem}.rs is missing: the suite lost its lane"
            ));
        };
        let decl = declared(source);
        if decl.tests() == 0 {
            return Err(format!(
                "{stem}.rs declares no upstream program: the reader lost its subject"
            ));
        }
        let line = whole_file_guard(runci, stem)?;
        let layers: Vec<String> = lanes
            .of_line(line)
            .into_iter()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let names = recorded(&layers)?;
        let tests = file_tests(stem, &names);
        if tests == 0 {
            // A record is written only from what a run of the layer that passed printed: main's
            // hosted runs keep theirs and a landing carries them, so the remedy is a run that passes.
            let (named, remedy) = if layers.is_empty() {
                (
                    "no layer".to_string(),
                    "no layer runs the file's guard, so no run can record its tests".to_string(),
                )
            } else {
                let named = layers.join(", ");
                let remedy = format!(
                    "the next landing carries what a hosted run of main in which {named} passed \
                     ran (scripts/land.sh), so while none has passed its red is what to repay"
                );
                (named, remedy)
            };
            if names.is_empty() && !layers.is_empty() {
                // What was never measured is not what a record lost, and neither is a count.
                return Err(format!(
                    "no run of {named} was ever recorded, so {stem} is not measured ({TEST_SETS}): {remedy}"
                ));
            }
            return Err(format!(
                "the test record of {named} holds no test of {stem} ({TEST_SETS}): {remedy}"
            ));
        }
        if tests != decl.tests() {
            return Err(format!(
                "the test record of {} holds {tests} test(s) of {stem} and the file declares {}",
                layers.join(", "),
                decl.tests()
            ));
        }
        lane_set.extend(layers);
        let stray: BTreeSet<&String> = decl.runs.iter().filter(|r| private.contains(*r)).collect();
        if !stray.is_empty() {
            let stray: Vec<&str> = stray.into_iter().map(String::as_str).collect();
            return Err(format!(
                "{stem}.rs runs {} on wz, which the program lane leaves out as reaching the original's private layer; classify it once",
                stray.join(", ")
            ));
        }
        runs.extend(decl.runs.iter().cloned());
        control.extend(decl.runs.iter().cloned());
        control.extend(
            decl.pinned_control_runs
                .iter()
                .filter(|p| !private.contains(*p))
                .cloned(),
        );
        everything.extend(decl.runs.iter().cloned());
        everything.extend(decl.pinned_control_runs.iter().cloned());
        everything.extend(decl.pinned_neither.iter().cloned());
    }
    let mut checked = false;
    if let Some(upstream) = upstream.filter(|u| !u.is_empty()) {
        let have: BTreeSet<&String> = upstream.iter().collect();
        let missing: Vec<&str> = have
            .iter()
            .filter(|p| !everything.contains(**p))
            .map(|p| p.as_str())
            .collect();
        let extra: Vec<&str> = everything
            .iter()
            .filter(|p| !have.contains(p))
            .map(String::as_str)
            .collect();
        if !missing.is_empty() || !extra.is_empty() {
            fn or_nothing(v: &[&str]) -> String {
                if v.is_empty() {
                    "nothing".to_string()
                } else {
                    v.join(", ")
                }
            }
            return Err(format!(
                "{}: upstream has {} that no file declares, and the files declare {} upstream does not have",
                suite.title,
                or_nothing(&missing),
                or_nothing(&extra)
            ));
        }
        checked = true;
    }
    Ok(SuiteReading {
        suite: *suite,
        wz_passes: runs.len(),
        control_passes: control.len(),
        population: everything.len(),
        lanes: lane_set.into_iter().collect(),
        population_checked: checked,
    })
}

// ---- (b) a deployment's feature catalogue ----

/// None when `switch` names a switch of the declaration that a build naming nothing leaves off,
/// else why not. `default_on(cap, abi)` is `wz_config.default_on`.
pub fn switch_verdict(
    switch: Option<&Value>,
    decl: &Value,
    default_on: &dyn Fn(&Value, &str) -> bool,
) -> Option<String> {
    let Some(switch) = switch.and_then(Value::as_str).filter(|s| !s.is_empty()) else {
        return Some("names no switch".to_string());
    };
    let Some(m) = SWITCH.match_(switch) else {
        return Some(format!(
            "`{switch}` is not `capability:<id>`, `policy:<id>[=<value>]` or `limit:<ID>`"
        ));
    };
    let (kind, sid, value) = (m.g(1), m.g(2), m.get(3));
    let list = |key: &str| -> Vec<Value> {
        decl.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let by_id = |items: Vec<Value>| {
        items
            .into_iter()
            .find(|x| x.get("id").and_then(Value::as_str) == Some(sid))
    };
    match kind {
        "capability" => {
            let Some(cap) = decl.get("caps").and_then(|c| c.get(sid)) else {
                return Some(format!("no capability `{sid}`"));
            };
            if value.is_some() {
                return Some(format!("capability `{sid}` takes no value"));
            }
            let on: Vec<&str> = cap
                .get("abis")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|abi| default_on(cap, abi))
                .collect();
            (!on.is_empty())
                .then(|| format!("capability `{sid}` is on by default for {}", on.join(", ")))
        }
        "policy" => {
            let Some(pol) = by_id(list("policies")) else {
                return Some(format!("no policy `{sid}`"));
            };
            let (value, legal): (&str, Vec<Value>) =
                if pol.get("kind").and_then(Value::as_str) == Some("bool") {
                    (value.unwrap_or("on"), vec!["off".into(), "on".into()])
                } else {
                    let Some(value) = value else {
                        return Some(format!(
                            "policy `{sid}` is a choice: name the value that carries the feature"
                        ));
                    };
                    let choices = pol.get("choices").and_then(Value::as_array).cloned();
                    (value, choices.unwrap_or_default())
                };
            if !legal.iter().any(|v| v.as_str() == Some(value)) {
                return Some(format!("policy `{sid}` has no value `{value}`"));
            }
            if pol.get("default").and_then(Value::as_str) == Some(value) {
                return Some(format!("`{sid}={value}` is the policy's default"));
            }
            None
        }
        _ => {
            let Some(lim) = by_id(list("limits")) else {
                return Some(format!("no limit `{sid}`"));
            };
            if value.is_some() {
                return Some(format!("limit `{sid}` takes no value"));
            }
            let default = lim.get("default");
            if !default.is_some_and(is_zero) {
                return Some(format!(
                    "limit `{sid}` defaults to {}, not 0 (off)",
                    py_text(default)
                ));
            }
            None
        }
    }
}

/// Python's `x == 0` of a JSON value (`False` and `0.0` are equal to it).
fn is_zero(value: &Value) -> bool {
    match value {
        Value::Bool(b) => !b,
        Value::Number(n) => n.as_f64() == Some(0.0),
        _ => false,
    }
}

/// `str()` of a JSON value.
fn py_text(value: Option<&Value>) -> String {
    py::py_str(value.map(py::J::from_serde).as_ref())
}

/// `repr()` of a JSON value; `None` for an absent one.
fn py_repr_of(value: Option<&Value>) -> String {
    match value {
        Some(v) => py::py_repr(&py::J::from_serde(v)),
        None => "None".to_string(),
    }
}

/// The catalogue's figure.
#[derive(Debug)]
pub struct CatalogueReading {
    pub accepted: usize,
    pub total: usize,
    pub refused: Vec<(String, String)>,
    pub ratchet: Option<i64>,
}

pub fn read_catalogue(
    doc: &Value,
    decl: &Value,
    default_on: &dyn Fn(&Value, &str) -> bool,
) -> Result<CatalogueReading, Fatal> {
    let Some(features) = doc.get("features").and_then(Value::as_array) else {
        return Err("the catalogue is not a JSON object with a `features` list".to_string());
    };
    if features.is_empty() {
        return Err("the catalogue lists no feature: nothing would be measured".to_string());
    }
    let mut refused = Vec::new();
    for (i, entry) in features.iter().enumerate() {
        let Some(feature) = entry.get("feature").and_then(Value::as_str) else {
            return Err(format!(
                "catalogue entry {i} is not an object with a `feature` name"
            ));
        };
        if let Some(why) = switch_verdict(entry.get("switch"), decl, default_on) {
            refused.push((feature.to_string(), why));
        }
    }
    let ratchet =
        match doc.get("ratchet") {
            None | Some(Value::Null) => None,
            Some(r) => match r.get("accepted").and_then(int_of) {
                Some(n) => Some(n),
                None => return Err(
                    "the catalogue's `ratchet` is not `{\"accepted\": <int>, \"read\": <date>}`"
                        .to_string(),
                ),
            },
        };
    Ok(CatalogueReading {
        accepted: features.len() - refused.len(),
        total: features.len(),
        refused,
        ratchet,
    })
}

/// The catalogue's figure against the ratchet the catalogue itself carries.
pub fn catalogue_judgement(cat: &CatalogueReading, today: &str) -> (Vec<String>, Vec<String>) {
    let row = format!(
        "{{\"accepted\": {}, \"read\": {}}}",
        cat.accepted,
        json_str(today)
    );
    let Some(was) = cat.ratchet else {
        return (
            vec![],
            vec![format!(
                "b: the catalogue carries no ratchet; add `\"ratchet\": {row}` to it"
            )],
        );
    };
    let accepted = cat.accepted as i64;
    if accepted < was {
        return (
            vec![format!(
                "b: {accepted} feature(s) accepted, fewer than the catalogue's ratchet {was}"
            )],
            vec![],
        );
    }
    if accepted > was {
        return (
            vec![],
            vec![format!(
                "b: {accepted} accepted, more than {was}; write {row} into the catalogue's ratchet"
            )],
        );
    }
    (vec![], vec![])
}

fn json_str(s: &str) -> String {
    py::dumps(&py::J::s(s), py::Dump::DEFAULT)
}

// ---- (d) structural contracts ----

/// A file that enforces a contract, and the text by which a lane of run-ci.sh runs it.
#[derive(Clone, Copy, Debug)]
pub struct ContractGate {
    pub path: &'static str,
    pub needle: &'static str,
}

/// A contract and the gates that enforce it.
#[derive(Clone, Copy, Debug)]
pub struct Contract {
    pub key: &'static str,
    pub gates: &'static [ContractGate],
}

const fn cg(path: &'static str, needle: &'static str) -> ContractGate {
    ContractGate { path, needle }
}

pub const CONTRACTS: [Contract; 4] = [
    Contract {
        key: "layer-direction",
        gates: &[cg(
            "tools/wz-verify/wz-verify/src/gates/layer_direction_gate.rs",
            "scripts/wz-verify.sh layer_direction_gate --check",
        )],
    },
    Contract {
        key: "hourglass-c-abi",
        gates: &[
            cg(
                "scripts/lib/feature_public_surface_census.py",
                "scripts/lib/feature_public_surface_census.py --check",
            ),
            cg(
                "crates/wz-integration-tests/tests/it/files/pico_abi_symbol_census.rs",
                "wz_test_args wz-integration-tests pico_abi_symbol_census",
            ),
            cg(
                "crates/wz-integration-tests/tests/it/files/zenoh_c_abi_symbol_census.rs",
                "wz_test_args wz-integration-tests zenoh_c_abi_symbol_census",
            ),
            cg(
                "scripts/lib/capi_c_abi_pin.py",
                "python3 scripts/lib/capi_c_abi_pin.py",
            ),
            cg(
                "scripts/lib/abi_stamp_gate.py",
                "python3 scripts/lib/abi_stamp_gate.py",
            ),
        ],
    },
    Contract {
        key: "no-allocation-in-operation",
        gates: &[
            cg(
                "scripts/lib/no_allocator_link_gate.py",
                "scripts/lib/no_allocator_link_gate.py --population",
            ),
            cg(
                "crates/wz-session-lwip/tests/session_slot_allocations.rs",
                "wz_test_args wz-session-lwip session_slot_allocations",
            ),
            cg(
                "crates/wz-session-lwip/tests/rx_frame_allocations.rs",
                "wz_test_args wz-session-lwip rx_frame_allocations",
            ),
            cg(
                "crates/wz-session-lwip/tests/tx_allocations.rs",
                "wz_test_args wz-session-lwip tx_allocations",
            ),
        ],
    },
    Contract {
        key: "lock-order",
        gates: &[cg(
            "crates/wz-runtime-tokio/src/sync/lock_order.rs",
            "WZ_LOCK_ORDER=panic",
        )],
    },
];

/// `runci_sandbox.functions`: `(name, first, last)`, 1-based and inclusive, of every
/// column-0 `name() {` ... column-0 `}` block.
pub fn functions(text: &str) -> Vec<(String, usize, usize)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let Some(m) = FN_OPEN.match_(lines[i]) else {
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < lines.len() && lines[j] != "}" {
            j += 1;
        }
        if j < lines.len() {
            out.push((m.g(1).to_string(), i + 1, j + 1));
        }
        i = j + 1;
    }
    out
}

/// The lanes that reach each line of run-ci.sh: those whose dispatched function is the line's
/// enclosing function or calls it, directly or through other functions.
pub struct Lanes {
    lines: Vec<String>,
    fns: Vec<(String, usize, usize)>,
    reach: BTreeMap<String, BTreeSet<String>>,
}

impl Lanes {
    pub fn new(runci: &str) -> Lanes {
        let fns = functions(runci);
        let lines: Vec<String> = runci.split('\n').map(String::from).collect();
        let names: BTreeSet<&str> = fns.iter().map(|(n, _, _)| n.as_str()).collect();
        let mut calls: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
        for (name, lo, hi) in &fns {
            let mut called = BTreeSet::new();
            for line in &lines[*lo..hi - 1] {
                if py::lstrip(line).starts_with('#') {
                    continue;
                }
                for word in FN_WORD.findall(line) {
                    if names.contains(word.as_str()) && word != *name {
                        called.insert(word);
                    }
                }
            }
            calls.insert(name.as_str(), called);
        }
        let mut reach: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for m in DISPATCH.finditer(runci) {
            let (lane, root) = (m.g(1), m.g(2));
            let mut seen: BTreeSet<String> = BTreeSet::new();
            let mut frontier = vec![root.to_string()];
            while let Some(f) = frontier.pop() {
                if !seen.insert(f.clone()) {
                    continue;
                }
                if let Some(next) = calls.get(f.as_str()) {
                    frontier.extend(next.iter().cloned());
                }
            }
            for f in seen {
                reach.entry(f).or_default().insert(lane.to_string());
            }
        }
        Lanes { lines, fns, reach }
    }

    /// The lanes that reach line `lineno` (1-based); none for a comment or a line outside
    /// every function.
    pub fn of_line(&self, lineno: usize) -> Vec<String> {
        let line = self.lines.get(lineno - 1).map_or("", String::as_str);
        if py::lstrip(line).starts_with('#') {
            return Vec::new();
        }
        let enclosing = self
            .fns
            .iter()
            .find(|(_, lo, hi)| *lo <= lineno && lineno <= *hi)
            .map(|(name, _, _)| name.as_str());
        match enclosing.filter(|name| !name.is_empty()) {
            Some(name) => self
                .reach
                .get(name)
                .map(|lanes| lanes.iter().cloned().collect())
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }
}

/// The lanes that run `gate`; none when its file is missing or no lane names it.
pub fn gate_lanes(
    gate: &ContractGate,
    runci: &str,
    lanes: &Lanes,
    exists: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    if !exists(gate.path) {
        return Vec::new();
    }
    let mut out: BTreeSet<String> = BTreeSet::new();
    for (i, line) in runci.split('\n').enumerate() {
        if line.contains(gate.needle) {
            out.extend(lanes.of_line(i + 1));
        }
    }
    out.into_iter().collect()
}

/// Each contract with each of its gates and the lanes that run it.
pub type ContractReading = Vec<(Contract, Vec<(ContractGate, Vec<String>)>)>;

pub fn read_contracts(
    contracts: &[Contract],
    runci: &str,
    lanes: &Lanes,
    exists: &dyn Fn(&str) -> bool,
) -> ContractReading {
    contracts
        .iter()
        .map(|c| {
            let gates = c
                .gates
                .iter()
                .map(|g| (*g, gate_lanes(g, runci, lanes, exists)))
                .collect();
            (*c, gates)
        })
        .collect()
}

// ---- the ratchet ----

/// An integer of JSON (`isinstance(v, int) and not isinstance(v, bool)`).
fn int_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => {
            let text = n.to_string();
            let digits = text.strip_prefix('-').unwrap_or(&text);
            if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
                text.parse().ok()
            } else {
                None
            }
        }
        _ => None,
    }
}

/// What is wrong with one row of the table, before any figure is compared.
pub fn row_problems(name: &str, row: &Value, known_debt: &dyn Fn(&str) -> bool) -> Vec<String> {
    if !row.is_object() {
        return vec![format!("{name}: the row is not an object")];
    }
    let state = row.get("state").and_then(Value::as_str);
    let Some(state) = state.filter(|s| STATES.contains(s)) else {
        return vec![format!(
            "{name}: state {} is not one of {}",
            py_repr_of(row.get("state")),
            STATES.join(", ")
        )];
    };
    if state == "local" {
        return if name.starts_with("b.") {
            vec![]
        } else {
            vec![format!("{name}: only criterion (b) is local")]
        };
    }
    let mut out = Vec::new();
    if !row
        .get("better")
        .and_then(Value::as_str)
        .is_some_and(|b| BETTER.contains(&b))
    {
        out.push(format!(
            "{name}: better {} is not one of {}",
            py_repr_of(row.get("better")),
            BETTER.join(", ")
        ));
    }
    let value = row.get("value").and_then(int_of);
    let target_raw = row.get("target").filter(|t| !t.is_null());
    let target = target_raw.and_then(int_of);
    if value.is_none() {
        out.push(format!(
            "{name}: value {} is not an integer",
            py_repr_of(row.get("value"))
        ));
    }
    if target_raw.is_some() && target.is_none() {
        out.push(format!(
            "{name}: target {} is not an integer or null",
            py_repr_of(target_raw)
        ));
    }
    if !row
        .get("read")
        .and_then(Value::as_str)
        .is_some_and(|r| DATE.match_(r).is_some())
    {
        out.push(format!(
            "{name}: read {} is not a YYYY-MM-DD date",
            py_repr_of(row.get("read"))
        ));
    }
    if !out.is_empty() {
        return out;
    }
    let value = value.unwrap_or_default();
    let debt = row.get("debt").filter(|d| !d.is_null());
    let target_text = target.map_or("None".to_string(), |t| t.to_string());
    if state == "locked" {
        if target != Some(value) {
            out.push(format!(
                "{name}: a locked row holds its target; value {value}, target {target_text}"
            ));
        }
        if debt.is_some() {
            out.push(format!("{name}: a locked row carries no debt"));
        }
    } else if let Some(target) = target.filter(|t| *t != value) {
        match debt.and_then(Value::as_str) {
            None => out.push(format!(
                "{name}: short of its target {target}, so it names its debt (`debt-<id>` or `pending:<slug>`)"
            )),
            Some(debt) if STORE_DEBT.match_(debt).is_some() => {
                if !known_debt(debt) {
                    out.push(format!(
                        "{name}: debt `{debt}` is not in the store's inventory"
                    ));
                }
            }
            Some(debt) if PENDING_DEBT.match_(debt).is_none() => out.push(format!(
                "{name}: debt {} is neither `debt-<id>` nor `pending:<slug>`",
                py::py_repr_str(debt)
            )),
            Some(_) => {}
        }
    }
    out
}

/// Each figure's reading, by name, in the order the board reads them (the order a figure with no
/// row is named in).
pub type Readings = Vec<(String, i64)>;

/// `readings.get(name)`.
fn reading(readings: &Readings, name: &str) -> Option<i64> {
    readings.iter().find(|(n, _)| n == name).map(|(_, v)| *v)
}

/// `(failures, notices)` of `readings` against the table `rows`.
pub fn judge(
    rows: &serde_json::Map<String, Value>,
    readings: &Readings,
    known_debt: &dyn Fn(&str) -> bool,
    today: &str,
) -> (Vec<String>, Vec<String>) {
    let mut failures = Vec::new();
    let mut notices = Vec::new();
    for (name, value) in readings {
        if !rows.contains_key(name) {
            failures.push(format!("{name} = {value} has no row in {RATCHET}"));
        }
    }
    let mut names: Vec<&String> = rows.keys().collect();
    names.sort();
    for name in names {
        let row = &rows[name.as_str()];
        let problems = row_problems(name, row, known_debt);
        if !problems.is_empty() {
            failures.extend(problems);
            continue;
        }
        let state = row.get("state").and_then(Value::as_str).unwrap_or("");
        if state == "local" {
            continue;
        }
        let Some(now) = reading(readings, name) else {
            failures.push(format!(
                "{name}: the row names a figure this gate does not read"
            ));
            continue;
        };
        let was = row.get("value").and_then(int_of).unwrap_or_default();
        let target = row.get("target").and_then(int_of);
        if state == "locked" {
            if Some(now) != target {
                let target = target.map_or("None".to_string(), |t| t.to_string());
                failures.push(format!("{name}: locked at {target} and reads {now}"));
            }
            continue;
        }
        let lower = row.get("better").and_then(Value::as_str) == Some("lower");
        if (lower && now > was) || (!lower && now < was) {
            failures.push(format!("{name}: reads {now}, worse than its ratchet {was}"));
            continue;
        }
        if now != was {
            let mut tighter = py::J::from_serde(row);
            tighter.set("value", py::J::Int(now));
            tighter.set("read", py::J::s(today));
            let how = py::Dump {
                sort_keys: true,
                ..py::Dump::DEFAULT
            };
            notices.push(format!(
                "{name}: reads {now}, better than {was}; commit the row {}",
                py::dumps(&tighter, how)
            ));
        }
        if let Some(target) = target.filter(|t| *t == now) {
            notices.push(format!(
                "{name}: meets its target {target}; lock it (state `locked`, debt null)"
            ));
        }
    }
    (failures, notices)
}

// ---- reading the tree ----

/// Every figure the board reads.
pub struct Board {
    pub suites: Vec<SuiteReading>,
    pub partial: Vec<String>,
    pub unplaced: Vec<String>,
    pub contracts: ContractReading,
}

impl Board {
    pub fn readings(&self) -> Readings {
        let mut out = Readings::new();
        for s in &self.suites {
            out.push((format!("a.{}.shortfall", s.suite.key), s.shortfall() as i64));
            out.push((format!("a.{}.wz-passes", s.suite.key), s.wz_passes as i64));
        }
        out.push(("c.partial-atoms".to_string(), self.partial.len() as i64));
        out.push((
            "c.logic-census-unplaced".to_string(),
            self.unplaced.len() as i64,
        ));
        let unenforced = self
            .contracts
            .iter()
            .filter(|(_, gates)| gates.iter().any(|(_, lanes)| lanes.is_empty()))
            .count();
        out.push(("d.contracts-unenforced".to_string(), unenforced as i64));
        out
    }
}

/// The store's inventory, or why it cannot be read.
fn inventory(corpus: &Corpus) -> Result<&serde_json::Map<String, Value>, String> {
    let data = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => return Err(format!("{STORE} is missing")),
        Err(e) => return Err(e.to_string()),
    };
    data.get("inventory_entries")
        .and_then(Value::as_object)
        .ok_or_else(|| format!("{STORE} holds no `inventory_entries` mapping."))
}

/// `depth_axis_census.partial_atoms`: the atoms the inventory grades PARTIAL, by id.
pub fn partial_atoms(corpus: &Corpus) -> Result<Vec<String>, String> {
    let entries = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => {
            return Err(format!(
                "the inventory store {STORE} could not be read ({STORE} is missing)"
            ))
        }
        Err(e) => {
            return Err(format!(
                "the inventory store {STORE} could not be read ({e})"
            ))
        }
    }
    .get("inventory_entries")
    .and_then(Value::as_object)
    .ok_or_else(|| format!("{STORE} holds no `inventory_entries` mapping."))?;
    let mut out = Vec::new();
    let mut complete = 0;
    for (id, entry) in entries {
        if id.starts_with(PRESET_PREFIX) || id.starts_with(DEBT_PREFIX) {
            continue;
        }
        let reason = entry.get("reason").and_then(Value::as_str).unwrap_or("");
        let head = HEAD_TAG.match_(reason).map(|m| m.g(1).to_uppercase());
        match head.as_deref() {
            Some("PARTIAL") => out.push(id.clone()),
            Some("COMPLETE") => complete += 1,
            _ => {}
        }
    }
    if out.is_empty() && complete == 0 {
        return Err("no atom is graded PARTIAL and none is graded COMPLETE either. Every axis below would report zero of zero, which reads exactly like a clean surface.".to_string());
    }
    out.sort();
    Ok(out)
}

/// The vendored upstream programs of a suite, by stem; none when the tree holds none.
fn upstream_programs(corpus: &Corpus, suite: &Suite) -> Result<Option<Vec<String>>, Fatal> {
    if suite.upstream_globs.is_empty() {
        return Ok(None);
    }
    let Some((module, dir)) = suite.upstream_dir.rsplit_once('/') else {
        return Ok(None);
    };
    let Some(sub) = corpus.submodule(module).map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let prefix = format!("{dir}/");
    let mut found: BTreeSet<String> = BTreeSet::new();
    for path in sub.entries().keys() {
        let Some(name) = path.strip_prefix(&prefix).filter(|n| !n.contains('/')) else {
            continue;
        };
        if suite.upstream_globs.iter().any(|g| fnmatch(g, name)) {
            let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
            found.insert(stem.to_string());
        }
    }
    Ok((!found.is_empty()).then(|| found.into_iter().collect()))
}

/// The board of the tree.
pub fn read_board(corpus: &Corpus) -> Result<Board, Fatal> {
    let runci = match corpus.text(RUNCI) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => return Err(format!("{RUNCI} is missing")),
        Err(e) => return Err(e.to_string()),
    };
    let lanes = Lanes::new(&runci);
    let private_all: BTreeSet<String> = PRIVATE_INTERNALS
        .iter()
        .map(|p| {
            let name = py::basename(p);
            name.rsplit_once('.').map_or(name, |(s, _)| s).to_string()
        })
        .collect();
    let recorded_of = |layers: &[String]| -> Result<BTreeSet<String>, Fatal> {
        let mut out = BTreeSet::new();
        for layer in layers {
            out.extend(recorded(corpus, layer)?);
        }
        Ok(out)
    };
    let mut suites = Vec::new();
    for suite in &SUITES {
        let mut sources = BTreeMap::new();
        for stem in suite.files {
            let path = format!("{INTEGRATION_TESTS}/{stem}.rs");
            if let Ok(Some(text)) = corpus.text(&path) {
                sources.insert(stem.to_string(), py::universal_newlines(text));
            }
        }
        let upstream = upstream_programs(corpus, suite)?;
        let private = if suite.private_internals {
            private_all.clone()
        } else {
            BTreeSet::new()
        };
        suites.push(read_suite(
            suite,
            &runci,
            &sources,
            &lanes,
            upstream.as_deref(),
            &private,
            &recorded_of,
        )?);
    }
    let partial =
        partial_atoms(corpus).map_err(|e| format!("the PARTIAL atoms could not be read: {e}"))?;
    let (unplaced, _) = logic_census_coverage_gate::coverage(corpus)
        .map_err(|e| format!("the logic census could not be read: {e}"))?;
    let exists = |p: &str| corpus.file(p).is_some();
    let contracts = read_contracts(&CONTRACTS, &runci, &lanes, &exists);
    Ok(Board {
        suites,
        partial,
        unplaced,
        contracts,
    })
}

/// The debt ids the store's inventory holds.
fn store_debt_ids(corpus: &Corpus) -> Result<BTreeSet<String>, Fatal> {
    let entries = inventory(corpus)
        .map_err(|e| format!("the inventory could not be read for the debt ids ({e})"))?;
    Ok(entries
        .keys()
        .filter(|id| id.starts_with(DEBT_PREFIX))
        .cloned()
        .collect())
}

fn load_rows(corpus: &Corpus) -> Result<serde_json::Map<String, Value>, Fatal> {
    let data = match corpus.json(RATCHET) {
        Ok(Some(data)) => data,
        Ok(None) => {
            return Err(format!(
                "{RATCHET} could not be read ({RATCHET} is missing)"
            ))
        }
        Err(e) => return Err(format!("{RATCHET} could not be read ({e})")),
    };
    match data.get("figures").and_then(Value::as_object) {
        Some(rows) if !rows.is_empty() => Ok(rows.clone()),
        _ => Err(format!("{RATCHET} holds no `figures` object")),
    }
}

fn fatal(message: &str) -> Report {
    Report::refused(format!("completeness: FAIL -- {message}"))
}

/// `--check`, with the catalogue's reading when one is named.
pub fn check(corpus: &Corpus, today: &str, catalogue: Option<&CatalogueReading>) -> Report {
    let (board, rows, debt_ids) = match read_board(corpus)
        .and_then(|b| load_rows(corpus).map(|r| (b, r)))
        .and_then(|(b, r)| store_debt_ids(corpus).map(|d| (b, r, d)))
    {
        Ok(all) => all,
        Err(e) => return fatal(&e),
    };
    let readings = board.readings();
    let known = |d: &str| debt_ids.contains(d);
    let (mut failures, mut notices) = judge(&rows, &readings, &known, today);
    for (contract, gates) in &board.contracts {
        for (gate, lanes) in gates {
            if lanes.is_empty() {
                failures.push(format!(
                    "d: contract `{}`: `{}` is missing or no lane of {RUNCI} runs it (by `{}`)",
                    contract.key, gate.path, gate.needle
                ));
            }
        }
    }
    if let Some(cat) = catalogue {
        let (cat_failures, cat_notices) = catalogue_judgement(cat, today);
        failures.extend(cat_failures);
        notices.extend(cat_notices);
    }
    let mut report = Report::default();
    for notice in &notices {
        report.out(format!("  notice: {notice}"));
    }
    if !failures.is_empty() {
        report.err("completeness: FAIL");
        for failure in &failures {
            report.err(format!("  - {failure}"));
        }
        report.code = 1;
        return report;
    }
    let measured = match catalogue {
        None => "NOT-MEASURED".to_string(),
        Some(cat) => format!("{}/{} accepted", cat.accepted, cat.total),
    };
    report.out(format!(
        "completeness: ok -- {} figure(s) held to {RATCHET}; (b) {measured}",
        readings.len()
    ));
    report
}

/// `--report`, with the catalogue's reading when one is named.
pub fn board_report(corpus: &Corpus, catalogue: Option<&CatalogueReading>) -> Report {
    let (board, rows) = match read_board(corpus).and_then(|b| load_rows(corpus).map(|r| (b, r))) {
        Ok(both) => both,
        Err(e) => return fatal(&e),
    };
    let readings = board.readings();
    let line = |name: &str| {
        let row = rows.get(name);
        let field = |key: &str| row.and_then(|r| r.get(key));
        let now = reading(&readings, name).map_or("-".to_string(), |n| n.to_string());
        let value = field("value").map_or("-".to_string(), |v| py_text(Some(v)));
        let target = field("target")
            .filter(|t| !t.is_null())
            .map_or("-".to_string(), |t| py_text(Some(t)));
        let state = field("state").map_or("NO ROW".to_string(), |s| py_text(Some(s)));
        let debt = field("debt")
            .filter(|d| truthy(d))
            .map_or(String::new(), |d| py_text(Some(d)));
        format!("    {name:<28} {now:>5} {value:>8} {target:>7}  {state:<8} {debt}")
    };
    let mut r = Report::default();
    r.out(format!("completeness scoreboard ({RATCHET})"));
    r.out(format!(
        "    {:<28} {:>5} {:>8} {:>7}  {:<8} debt",
        "figure", "now", "ratchet", "target", "state"
    ));
    r.out("(a) upstream tests on wz: what the original passes, wz passes too");
    for s in &board.suites {
        let pop = if s.population_checked {
            ""
        } else {
            "; population not cross-checked"
        };
        let lanes = if s.lanes.is_empty() {
            "none".to_string()
        } else {
            s.lanes.join(", ")
        };
        r.out(format!(
            "  {}: wz {}, original {}, {} declared (lanes {lanes}{pop})",
            s.suite.title, s.wz_passes, s.control_passes, s.population
        ));
        r.out(line(&format!("a.{}.shortfall", s.suite.key)));
        r.out(line(&format!("a.{}.wz-passes", s.suite.key)));
    }
    r.out("(b) a deployment's feature catalogue as default-off switches");
    match catalogue {
        None => r.out(format!("    NOT-MEASURED ({CATALOGUE_ENV} unset)")),
        Some(cat) => {
            r.out(format!(
                "    accepted {}/{}; refused {}",
                cat.accepted,
                cat.total,
                cat.refused.len()
            ));
            for (feature, why) in &cat.refused {
                r.out(format!("      - {feature}: {why}"));
            }
        }
    }
    r.out("(c) upstream debt");
    let partial = if board.partial.is_empty() {
        String::new()
    } else {
        format!("  [{}]", board.partial.join(", "))
    };
    r.out(format!("{}{partial}", line("c.partial-atoms")));
    r.out(line("c.logic-census-unplaced"));
    r.out("(d) structural contracts");
    r.out(line("d.contracts-unenforced"));
    for (contract, gates) in &board.contracts {
        let dead: Vec<&str> = gates
            .iter()
            .filter(|(_, lanes)| lanes.is_empty())
            .map(|(g, _)| g.path)
            .collect();
        let lanes: BTreeSet<&String> = gates.iter().flat_map(|(_, ls)| ls).collect();
        let state = if dead.is_empty() {
            let lanes: Vec<&str> = lanes.into_iter().map(String::as_str).collect();
            format!("lanes {}", lanes.join(", "))
        } else {
            format!("DEAD: {}", dead.join(", "))
        };
        r.out(format!(
            "    {:<28} {} gate(s); {state}",
            contract.key,
            gates.len()
        ));
    }
    r
}

/// Python's truth of a JSON value.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

// ---- selftest ----

pub const RUNCI_SAMPLE: &str = r#"helper_runs() {
    python3 scripts/lib/alpha_gate.py --check
}
orphan() {
    python3 scripts/lib/beta_gate.py --check
}
layer_x_lane() {
    # python3 scripts/lib/gamma_gate.py --check
    helper_runs || return 1
    wz_test_args wz-integration-tests one_file
    _runci_guarded_test "X one file" \
        cargo test -p wz-integration-tests "${WZ_TEST_ARGS[@]}" -- --ignored || return 1
    wz_test_args wz-integration-tests two_guards
    _runci_guarded_test X cargo test || return 1
    wz_test_args wz-integration-tests two_guards
    _runci_guarded_test X cargo test || return 1
    wz_test_args wz-integration-tests one_file one_test
    _runci_guarded_test X cargo test || return 1
}
python3 scripts/lib/delta_gate.py --check
run_layer X layer_x_lane || overall=1
"#;

pub const RUST_SAMPLE: &str = r#"macro_rules! upstream_tests {
    ($( $kind:ident $fn_name:ident => $prog:literal ; )+) => {};
}
upstream_tests! {
    alone runs_a => "z_a";
    routed runs_b => "z_b", WITH_X;
}
fn pinned_c() {
    pinned(
        "z_c",
        &Build::default(),
        &["_z_private"],
        Control::RunsBesideAZenohd,
    );
}
fn pinned_d() {
    pinned("z_d", &WITH_HOOKS, &["_z_x"], Control::CannotLink(&["_z_x"]));
}
fn direct() {
    run_upstream_test("z_e");
}
"#;

/// What `expect` prints of a value when a case fails.
trait Shown {
    fn shown(&self) -> String;
}

impl Shown for bool {
    fn shown(&self) -> String {
        let text = if *self { "True" } else { "False" };
        text.to_string()
    }
}

impl Shown for usize {
    fn shown(&self) -> String {
        self.to_string()
    }
}

impl Shown for i64 {
    fn shown(&self) -> String {
        self.to_string()
    }
}

impl Shown for String {
    fn shown(&self) -> String {
        py::py_repr_str(self)
    }
}

impl Shown for Vec<String> {
    fn shown(&self) -> String {
        py_str_list(self)
    }
}

impl<A: Shown, B: Shown> Shown for (A, B) {
    fn shown(&self) -> String {
        format!("({}, {})", self.0.shown(), self.1.shown())
    }
}

impl<A: Shown, B: Shown, C: Shown, D: Shown> Shown for (A, B, C, D) {
    fn shown(&self) -> String {
        format!(
            "({}, {}, {}, {})",
            self.0.shown(),
            self.1.shown(),
            self.2.shown(),
            self.3.shown()
        )
    }
}

/// The selftest's cases, printed as the script prints them.
struct Cases {
    report: Report,
    failures: Vec<String>,
}

impl Cases {
    fn expect<T: Shown + PartialEq>(&mut self, name: &str, got: T, want: T) {
        if got == want {
            self.report.out(format!("  selftest -- {name}: ok"));
        } else {
            self.report.out(format!(
                "  selftest -- {name}: FAIL got {} want {}",
                got.shown(),
                want.shown()
            ));
            self.failures.push(name.to_string());
        }
    }
}

fn raises<T>(result: Result<T, Fatal>) -> String {
    result.err().unwrap_or_default()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// The script's `--selftest`.
pub fn selftest() -> Report {
    let mut c = Cases {
        report: Report::default(),
        failures: Vec::new(),
    };
    let none = BTreeSet::new();
    // (a)
    let decl = declared(RUST_SAMPLE);
    let mut runs = decl.runs.clone();
    runs.sort();
    c.expect(
        "macro entries and direct runs are what wz runs",
        runs,
        strings(&["z_a", "z_b", "z_e"]),
    );
    c.expect(
        "a pinned program the control runs",
        decl.pinned_control_runs.clone(),
        strings(&["z_c"]),
    );
    c.expect(
        "a pinned program neither links",
        decl.pinned_neither.clone(),
        strings(&["z_d"]),
    );
    c.expect("a file's tests count every declaration", decl.tests(), 5);
    let guard = whole_file_guard(RUNCI_SAMPLE, "one_file")
        .map(|l| l as i64)
        .unwrap_or(-1);
    c.expect("a whole-file guard is read with a quoted label", guard, 11);
    c.expect(
        "two whole-file guards are refused",
        raises(whole_file_guard(RUNCI_SAMPLE, "two_guards")).contains("2 whole-file"),
        true,
    );
    c.expect(
        "a file with no whole-file guard is refused",
        raises(whole_file_guard(RUNCI_SAMPLE, "absent")).contains("0 whole-file"),
        true,
    );
    let lanes = Lanes::new(RUNCI_SAMPLE);
    let suite = Suite {
        key: "s",
        title: "sample",
        files: &["one_file"],
        upstream_dir: "",
        upstream_globs: &[],
        private_internals: false,
    };
    let three = RUST_SAMPLE
        .replace("run_upstream_test(\"z_e\");", "")
        .replace(
            "pinned(\"z_d\", &WITH_HOOKS, &[\"_z_x\"], Control::CannotLink(&[\"_z_x\"]));",
            "",
        );
    let one = |text: &str| -> BTreeMap<String, String> {
        [("one_file".to_string(), text.to_string())].into()
    };
    let rec3 = |layers: &[String]| -> Result<BTreeSet<String>, Fatal> {
        if layers != ["X".to_string()] {
            return Ok(BTreeSet::new());
        }
        let mut out: BTreeSet<String> = (0..3)
            .map(|i| format!("wz-integration-tests|tests/it/main.rs|files::one_file::t{i}"))
            .collect();
        out.insert("wz-integration-tests|tests/it/main.rs|files::other::t0".to_string());
        out.insert("p|src/lib.rs|files::one_file::x".to_string());
        Ok(out)
    };
    let read = |sources: &BTreeMap<String, String>,
                upstream: Option<&[String]>,
                private: &BTreeSet<String>| {
        read_suite(
            &suite,
            RUNCI_SAMPLE,
            sources,
            &lanes,
            upstream,
            private,
            &rec3,
        )
    };
    let got = read(&one(&three), None, &none);
    let (wz, control, shortfall, got_lanes) = match &got {
        Ok(g) => (
            g.wz_passes,
            g.control_passes,
            g.shortfall(),
            g.lanes.clone(),
        ),
        Err(_) => (0, 0, 0, Vec::new()),
    };
    c.expect("wz passes the programs it runs", wz, 2);
    c.expect(
        "the original also passes the pinned program it runs",
        control,
        3,
    );
    c.expect(
        "the shortfall is what the original passes and wz does not",
        shortfall,
        1,
    );
    let z_c: BTreeSet<String> = ["z_c".to_string()].into();
    let private = read(&one(&three), None, &z_c)
        .map(|p| (p.wz_passes, p.control_passes, p.shortfall(), p.population))
        .unwrap_or((0, 0, 0, 0));
    c.expect(
        "a pinned program that reaches the private layer is counted on neither library",
        private,
        (2, 2, 0, 3),
    );
    let z_a: BTreeSet<String> = ["z_a".to_string()].into();
    c.expect(
        "a program classified private and run on wz is refused",
        raises(read(&one(&three), None, &z_a)).contains("private layer"),
        true,
    );
    c.expect(
        "the suite's lane is the lane of its guard",
        got_lanes,
        strings(&["X"]),
    );
    let empty = |_: &[String]| -> Result<BTreeSet<String>, Fatal> { Ok(BTreeSet::new()) };
    c.expect(
        "a file of a layer no run of which was recorded is refused as not measured",
        raises(read_suite(
            &suite,
            RUNCI_SAMPLE,
            &one(&three),
            &lanes,
            None,
            &none,
            &empty,
        ))
        .contains("no run of X was ever recorded, so one_file is not measured"),
        true,
    );
    let another = |_: &[String]| -> Result<BTreeSet<String>, Fatal> {
        Ok(BTreeSet::from([
            "wz-integration-tests|it|files::other::t".to_string()
        ]))
    };
    c.expect(
        "a file whose layer's test record holds none of its tests is refused as lost",
        raises(read_suite(
            &suite,
            RUNCI_SAMPLE,
            &one(&three),
            &lanes,
            None,
            &none,
            &another,
        ))
        .contains("the test record of X holds no test of one_file"),
        true,
    );
    c.expect(
        "a record that holds another number of the file's tests than it declares is refused",
        raises(read(&one(RUST_SAMPLE), None, &none))
            .contains("holds 3 test(s) of one_file and the file declares 5"),
        true,
    );
    c.expect(
        "a missing file is refused",
        raises(read(&BTreeMap::new(), None, &none)).contains("missing"),
        true,
    );
    c.expect(
        "an upstream program no file declares is refused",
        raises(read(
            &one(&three),
            Some(strings(&["z_a", "z_b", "z_c", "z_new"]).as_slice()),
            &none,
        ))
        .contains("z_new"),
        true,
    );
    c.expect(
        "a declared program upstream does not have is refused",
        raises(read(
            &one(&three),
            Some(strings(&["z_a", "z_b"]).as_slice()),
            &none,
        ))
        .contains("z_c"),
        true,
    );
    c.expect(
        "an upstream population the files cover is cross-checked",
        read(
            &one(&three),
            Some(strings(&["z_a", "z_b", "z_c"]).as_slice()),
            &none,
        )
        .is_ok_and(|r| r.population_checked),
        true,
    );

    // (b)
    let decl_sample = serde_json::json!({
        "caps": {"off-cap": {"id": "off-cap", "abis": ["pico", "c"], "default": "off"},
                 "on-cap": {"id": "on-cap", "abis": ["pico"]},
                 "half-cap": {"id": "half-cap", "abis": ["pico", "c"],
                              "default_off_abis": ["pico"]}},
        "policies": [{"id": "flag", "kind": "bool", "default": "off"},
                     {"id": "mode", "kind": "choice", "choices": ["a", "b"], "default": "a"}],
        "limits": [{"id": "QUOTA", "default": 0}, {"id": "TABLE", "default": 16}],
    });
    let default_on = |cap: &Value, abi: &str| -> bool {
        let off = cap
            .get("default_off_abis")
            .and_then(Value::as_array)
            .is_some_and(|l| l.iter().any(|a| a.as_str() == Some(abi)));
        !off && cap.get("default").and_then(Value::as_str).unwrap_or("on") == "on"
    };
    let verdict = |switch: Option<&str>| -> String {
        let value = switch.map(Value::from);
        switch_verdict(value.as_ref(), &decl_sample, &default_on).unwrap_or_default()
    };
    c.expect(
        "a default-off capability is accepted",
        verdict(Some("capability:off-cap")),
        String::new(),
    );
    c.expect(
        "a default-on capability is refused",
        verdict(Some("capability:on-cap")).contains("on by default"),
        true,
    );
    c.expect(
        "a capability off for one ABI only is refused",
        verdict(Some("capability:half-cap")).contains("for c"),
        true,
    );
    c.expect(
        "a bool policy carries a feature by `on`",
        verdict(Some("policy:flag")),
        String::new(),
    );
    c.expect(
        "a choice policy carries a feature by a value other than its default",
        verdict(Some("policy:mode=b")),
        String::new(),
    );
    c.expect(
        "a choice's default value carries nothing",
        verdict(Some("policy:mode=a")).contains("default"),
        true,
    );
    c.expect(
        "a choice named without its value is refused",
        verdict(Some("policy:mode")).contains("name the value"),
        true,
    );
    c.expect(
        "a value a policy does not have is refused",
        verdict(Some("policy:mode=z")).contains("no value"),
        true,
    );
    c.expect(
        "a limit at 0 is off",
        verdict(Some("limit:QUOTA")),
        String::new(),
    );
    c.expect(
        "a limit in force by default is refused",
        verdict(Some("limit:TABLE")).contains("not 0"),
        true,
    );
    c.expect(
        "an unknown switch is refused",
        verdict(Some("capability:nope")).contains("no capability"),
        true,
    );
    c.expect(
        "a feature with no switch is refused",
        verdict(None),
        "names no switch".to_string(),
    );
    c.expect(
        "a switch of no known kind is refused",
        verdict(Some("axis:x")).contains("is not"),
        true,
    );
    let doc = serde_json::json!({
        "features": [{"feature": "f1", "switch": "capability:off-cap"},
                     {"feature": "f2", "switch": null}],
        "ratchet": {"accepted": 2, "read": "2026-01-01"},
    });
    let cat = read_catalogue(&doc, &decl_sample, &default_on);
    c.expect(
        "the accepted fraction",
        cat.as_ref().map_or((0, 0), |cat| (cat.accepted, cat.total)),
        (1, 2),
    );
    c.expect(
        "fewer accepted than the catalogue's ratchet fails",
        cat.as_ref()
            .map_or(0, |cat| catalogue_judgement(cat, "2026-01-02").0.len()),
        1,
    );
    let empty = serde_json::json!({"features": []});
    c.expect(
        "an empty catalogue is refused",
        raises(read_catalogue(&empty, &decl_sample, &default_on)).contains("no feature"),
        true,
    );

    // (d)
    let present = [
        "scripts/lib/alpha_gate.py",
        "scripts/lib/beta_gate.py",
        "scripts/lib/gamma_gate.py",
        "scripts/lib/delta_gate.py",
    ];
    let exists = |p: &str| present.contains(&p);
    let live = |path: &'static str, needle: &'static str| {
        gate_lanes(&cg(path, needle), RUNCI_SAMPLE, &lanes, &exists)
    };
    c.expect(
        "a gate a lane reaches through a helper is live",
        live("scripts/lib/alpha_gate.py", "alpha_gate.py --check"),
        strings(&["X"]),
    );
    c.expect(
        "a gate in a function no lane calls is dead",
        live("scripts/lib/beta_gate.py", "beta_gate.py --check"),
        vec![],
    );
    c.expect(
        "a gate named only in a comment is dead",
        live("scripts/lib/gamma_gate.py", "gamma_gate.py --check"),
        vec![],
    );
    c.expect(
        "a gate outside every function is dead",
        live("scripts/lib/delta_gate.py", "delta_gate.py --check"),
        vec![],
    );
    c.expect(
        "a gate whose file is missing is dead",
        live("scripts/lib/gone_gate.py", "alpha_gate.py --check"),
        vec![],
    );
    c.expect(
        "every contract names a gate",
        CONTRACTS.iter().all(|k| !k.gates.is_empty()),
        true,
    );
    let keys: BTreeSet<&str> = CONTRACTS.iter().map(|k| k.key).collect();
    c.expect("contract keys are unique", keys.len(), CONTRACTS.len());

    // the ratchet
    let row = |overrides: Value| -> Value {
        let mut base = serde_json::json!({"state": "ratchet", "better": "lower", "value": 3,
            "target": 0, "read": "2026-01-01", "debt": "pending:x"});
        if let (Some(b), Some(o)) = (base.as_object_mut(), overrides.as_object()) {
            for (k, v) in o {
                b.insert(k.clone(), v.clone());
            }
        }
        base
    };
    let j = |rows: Value, readings: &[(&str, i64)]| -> (Vec<String>, Vec<String>) {
        let rows = rows.as_object().cloned().unwrap_or_default();
        let readings: Readings = readings.iter().map(|(k, v)| (k.to_string(), *v)).collect();
        judge(&rows, &readings, &|d: &str| d == "debt-known", "2026-01-02")
    };
    let nothing = (Vec::new(), Vec::new());
    let plain = || serde_json::json!({"f": row(serde_json::json!({}))});
    c.expect(
        "an unchanged figure passes",
        j(plain(), &[("f", 3)]),
        nothing.clone(),
    );
    c.expect("a worse figure fails", j(plain(), &[("f", 4)]).0.len(), 1);
    c.expect(
        "a higher-is-better figure that falls fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"better": "higher", "target": null, "debt": null}))}),
            &[("f", 2)],
        )
        .0
        .len(),
        1,
    );
    let (f, n) = j(plain(), &[("f", 1)]);
    let printed = n
        .first()
        .is_some_and(|n| n.contains("\"value\": 1") && n.contains("\"read\": \"2026-01-02\""));
    c.expect(
        "a better figure passes and prints the row to commit",
        (f, printed),
        (Vec::new(), true),
    );
    c.expect(
        "a figure at its target asks to be locked",
        j(plain(), &[("f", 0)])
            .1
            .last()
            .is_some_and(|n| n.contains("lock it")),
        true,
    );
    c.expect(
        "a locked figure that moves fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"state": "locked", "value": 0, "debt": null}))}),
            &[("f", 1)],
        )
        .0
        .len(),
        1,
    );
    c.expect(
        "a locked row off its target is refused",
        j(
            serde_json::json!({"f": row(serde_json::json!({"state": "locked", "value": 2, "debt": null}))}),
            &[("f", 2)],
        )
        .0
        .len(),
        1,
    );
    c.expect(
        "a figure with no row fails",
        j(serde_json::json!({}), &[("f", 0)]).0.len(),
        1,
    );
    c.expect("a row with no figure fails", j(plain(), &[]).0.len(), 1);
    c.expect(
        "a shortfall row without a debt fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"debt": null}))}),
            &[("f", 3)],
        )
        .0
        .len(),
        1,
    );
    c.expect(
        "a store debt id the store holds passes",
        j(
            serde_json::json!({"f": row(serde_json::json!({"debt": "debt-known"}))}),
            &[("f", 3)],
        ),
        nothing.clone(),
    );
    c.expect(
        "a store debt id the store lacks fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"debt": "debt-gone"}))}),
            &[("f", 3)],
        )
        .0
        .len(),
        1,
    );
    c.expect(
        "a debt of neither form fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"debt": "ZZ"}))}),
            &[("f", 3)],
        )
        .0
        .len(),
        1,
    );
    c.expect(
        "a local row is not compared",
        j(serde_json::json!({"b.x": {"state": "local"}}), &[]),
        nothing,
    );
    c.expect(
        "only criterion (b) is local",
        j(serde_json::json!({"a.x": {"state": "local"}}), &[])
            .0
            .len(),
        1,
    );
    c.expect(
        "a row whose date does not read fails",
        j(
            serde_json::json!({"f": row(serde_json::json!({"read": "soon"}))}),
            &[("f", 3)],
        )
        .0
        .len(),
        1,
    );
    let mut report = c.report;
    if c.failures.is_empty() {
        report.out("completeness selftest: OK");
    } else {
        report.out(format!(
            "completeness selftest: FAILED: {}",
            c.failures.join(", ")
        ));
        report.code = 1;
    }
    report
}

/// The gate.
pub struct CompletenessGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CompletenessGate;

/// What a run with a catalogue named is told: (b) reads the validated declaration.
const CATALOGUE_SERVED_BY: &str =
    "WZ_FEATURE_CATALOGUE is served by scripts/lib/completeness_gate.py";

impl CompletenessGate {
    fn catalogue_named(&self, cx: &Context) -> Option<Report> {
        let named = cx
            .tracer()
            .var_os(CATALOGUE_ENV)
            .is_some_and(|v| !v.is_empty());
        named.then(|| {
            let mut report = Report::default();
            report.err(format!("{}: error: {CATALOGUE_SERVED_BY}", prog(self)));
            report.code = 2;
            report
        })
    }
}

impl Gate for CompletenessGate {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/completeness_gate.py")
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

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        if let Some(refused) = self.catalogue_named(cx) {
            return refused;
        }
        match cx.corpus() {
            Ok(corpus) => check(corpus, &iso_text(today(cx.tracer())), None),
            Err(e) => fatal(&e.to_string()),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest();
        }
        if args.flag("check") {
            return self.check(cx);
        }
        if let Some(refused) = self.catalogue_named(cx) {
            return refused;
        }
        match cx.corpus() {
            Ok(corpus) => board_report(corpus, None),
            Err(e) => fatal(&e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "completeness_gate");
    }

    #[test]
    fn completeness_gate_selftest_passes_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.ends_with("completeness selftest: OK\n"));
        assert_eq!(report.stdout.matches(": ok\n").count(), 59);
        assert!(!report.stdout.contains("FAIL"));
    }

    #[test]
    fn completeness_gate_reads_a_guard_that_is_a_leg_of_a_ledger() {
        let leg = "wz_test_args wz-integration-tests s\n\
                   _runci_leg s --after demo -- _runci_guarded_test S \"${w[@]}\" \\\n\
                   cargo test -p wz-integration-tests\n";
        assert_eq!(whole_file_guard(leg, "s"), Ok(2));
        let unguarded = "wz_test_args wz-integration-tests s\n\
                         _runci_leg s -- cargo test -p wz-integration-tests\n";
        assert!(raises(whole_file_guard(unguarded, "s")).contains("0 whole-file"));
        let named = "wz_test_args wz-integration-tests s\n\
                     _runci_leg _runci_guarded_test -- cargo test -p wz-integration-tests\n";
        assert!(raises(whole_file_guard(named, "s")).contains("0 whole-file"));
    }

    #[test]
    fn completeness_gate_reads_the_guard_and_its_lane() {
        assert_eq!(whole_file_guard(RUNCI_SAMPLE, "one_file"), Ok(11));
        let lanes = Lanes::new(RUNCI_SAMPLE);
        assert_eq!(lanes.of_line(11), ["X"]);
        assert_eq!(lanes.of_line(5), Vec::<String>::new());
        assert_eq!(lanes.of_line(8), Vec::<String>::new());
        assert_eq!(
            whole_file_guard(
                "wz_test_args wz-integration-tests s\n_runci_guarded_test 'open 1\n",
                "s"
            ),
            Err(
                "scripts/run-ci.sh:2: the guard of s does not read (No closing quotation)"
                    .to_string()
            )
        );
    }

    #[test]
    fn completeness_gate_judges_a_better_figure_with_the_row_to_commit() {
        let rows = serde_json::json!({"f": {"state": "ratchet", "better": "lower", "value": 3,
            "target": 0, "read": "2026-01-01", "debt": "pending:x"}});
        let readings: Readings = vec![("f".to_string(), 1)];
        let (failures, notices) = judge(
            rows.as_object().expect("an object"),
            &readings,
            &|_: &str| false,
            "2026-01-02",
        );
        assert!(failures.is_empty());
        assert_eq!(
            notices,
            ["f: reads 1, better than 3; commit the row {\"better\": \"lower\", \"debt\": \"pending:x\", \"read\": \"2026-01-02\", \"state\": \"ratchet\", \"target\": 0, \"value\": 1}"]
        );
    }

    #[test]
    fn completeness_gate_names_a_bad_row_with_python_reprs() {
        let row = serde_json::json!({"state": "nope"});
        assert_eq!(
            row_problems("a.x", &row, &|_: &str| false),
            ["a.x: state 'nope' is not one of locked, ratchet, local"]
        );
        let row = serde_json::json!({"state": "ratchet", "better": "up", "value": "3", "read": "2026-1-1"});
        assert_eq!(
            row_problems("a.x", &row, &|_: &str| false),
            [
                "a.x: better 'up' is not one of lower, higher",
                "a.x: value '3' is not an integer",
                "a.x: read '2026-1-1' is not a YYYY-MM-DD date"
            ]
        );
    }

    #[test]
    fn completeness_gate_asks_a_catalogue_without_a_ratchet_for_one() {
        let cat = CatalogueReading {
            accepted: 2,
            total: 3,
            refused: vec![("f".to_string(), "names no switch".to_string())],
            ratchet: None,
        };
        assert_eq!(
            catalogue_judgement(&cat, "2026-01-02"),
            (
                vec![],
                vec![
                    "b: the catalogue carries no ratchet; add `\"ratchet\": {\"accepted\": 2, \"read\": \"2026-01-02\"}` to it"
                        .to_string()
                ]
            )
        );
        let held = CatalogueReading {
            ratchet: Some(3),
            ..cat
        };
        assert_eq!(
            catalogue_judgement(&held, "2026-01-02").0,
            ["b: 2 feature(s) accepted, fewer than the catalogue's ratchet 3"]
        );
    }

    #[test]
    fn completeness_gate_reads_partial_atoms_from_the_store() {
        let store = r#"{"inventory_entries": {"a": {"reason": "PARTIAL: x"}, "b": {"reason": " complete"}, "debt-c": {"reason": "PARTIAL"}}}"#;
        let corpus = Corpus::in_memory([(STORE, store)]);
        assert_eq!(partial_atoms(&corpus), Ok(vec!["a".to_string()]));
        let empty = Corpus::in_memory([(STORE, r#"{"inventory_entries": {}}"#)]);
        assert!(partial_atoms(&empty)
            .unwrap_err()
            .starts_with("no atom is graded PARTIAL"));
    }
}
