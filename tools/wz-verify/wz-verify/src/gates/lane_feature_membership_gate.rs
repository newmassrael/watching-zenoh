// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-feature-membership`: an e2e test must not run against a binary that lacks a feature its own
//! `#[ignore]` note declares, every ignored test must be selected by some lane, and every owner a note
//! names (`Layer <X> runs via`) must be a registered layer that selects the test.
//!
//! The gate Layer C0s of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! lane_feature_membership_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's. run-ci.sh's builds are
//! read by [`feature_closure::cargo_builds`], its helper calls by [`retarget_test_refs::expand`],
//! the test files by [`test_sources::files`], and a feature closure is `cargo tree` through the
//! corpus ([`feature_closure::closure`]).
//!
//! # The rule
//!
//! An e2e test does not run against a binary that lacks a feature its own `#[ignore]` note
//! declares, every ignored test is selected by some lane, and every owner a note names (`Layer <X>
//! runs via`) is a registered layer that selects the test. The lanes' builds and their feature
//! closures are read from `scripts/run-ci.sh` and `cargo tree`; a test selected by a lane whose
//! build lacks a feature the test's cfg sites need, an ignored test no lane selects, and an owner
//! that does not select its test are findings.
//!
//! # Differences from the script
//!
//! 1. The test files, the manifests and the cfg sites are the corpus's, where the script walks
//!    the disk (`rglob`, `glob`): an ignored file is read there and not here.
//! 2. An input the script cannot read ends it with a traceback, exit 1: a run-ci.sh or a test file
//!    that is missing or not UTF-8, a `cargo tree` that fails, and a `--skip` that ends a command
//!    (an `IndexError`). Here each is one line on stderr naming it, exit 1, and nothing on stdout.
//! 3. An offset is a byte offset where the script's is a character offset; offsets are only
//!    compared with offsets of the same text, which order the same either way.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use super::crossimpl_corpus::unescape_rust_string;
use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::{feature_closure, retarget_test_refs, test_sources};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const TESTS_DIR: &str = "crates/wz-integration-tests/tests";
const RUN_CI: &str = "scripts/run-ci.sh";
const CRATES: &str = "crates";

static IGNORE_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"#\[ignore\s*=\s*"((?:[^"\\]|\\.)*)"\]"#, pyre::S));
static FN_AFTER: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:#\[[^\]]*\]\s*|\s)*(?:pub\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z0-9_]+)",
        pyre::S,
    )
});
/// `--features a,b` in a note, attributed to the nearest preceding real package name.
static NOTE_FEATURES: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--features\s+([A-Za-z0-9_,\-]+)", pyre::NONE));
/// The one phrase a note uses to name its owning lane.
static OWNER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"Layer\s+([A-Za-z0-9]+)\s+runs\s+via", pyre::NONE));
static RUN_LAYER: LazyLock<Re> = LazyLock::new(|| Re::new(r"^run_layer\s+(\S+)\s+(\S+)", pyre::M));
static NOTE_TOKEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"[a-z][a-z0-9_-]*", pyre::NONE));
static LAYER_FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(layer_[a-z0-9_]+)\(\)\s*\{", pyre::M));
static CARGO_TEST: LazyLock<Re> = LazyLock::new(|| Re::new(r"cargo test\b[^\n]*", pyre::NONE));
static FOR_LOOP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bfor\s+([A-Za-z_][A-Za-z0-9_]*)\s+in\s+([^;]*?);\s*do\b",
        pyre::NONE,
    )
});
/// A scalar filled by a producer of cargo's words: a profile's resolved arguments, a build's,
/// or a run-ci.sh helper that prints them.
static RESOLVED_FEATURES: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"\b([A-Za-z_][A-Za-z0-9_]*)="\$\((?:[^)]*--(?:resolve-features|resolve-build|build-cargo-args"#,
            r"|bench-cargo-args|default-on-engine)\b|\s*pico_[a-z_]*args\b)",
        ),
        pyre::NONE,
    )
});
static MAPFILE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bmapfile\s+-t\s+([A-Za-z_][A-Za-z0-9_]*)\s*<<<\s*"?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"?"#,
        pyre::NONE,
    )
});
static READ_ARRAY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bread\s+-r\s+-a\s+([A-Za-z_][A-Za-z0-9_]*)\s*<<<\s*"?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"?"#,
        pyre::NONE,
    )
});
/// A scalar filled with the modules of one half of a lane's sweep, by the gate that parts it.
static HALF_MODULES: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"\b([A-Za-z_][A-Za-z0-9_]*)="\$\(\s*python3\s+scripts/lib/layer_e_oracle_scope_gate\.py"#,
            r"\s+--library-modules\s*\)",
        ),
        pyre::NONE,
    )
});
/// The head of a loop that reads lines into one name.
static READ_LOOP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bwhile\s+read\s+-r\s+([A-Za-z_][A-Za-z0-9_]*)\s*;\s*do\b",
        pyre::NONE,
    )
});
/// The end of a loop, with the scalar it reads where it reads one.
static READ_LOOP_END: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bdone\b(?:\s*<<<\s*"?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"?)?"#,
        pyre::NONE,
    )
});
/// A variable appended to an array: the array, then the variable.
static APPENDED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\b([A-Za-z_][A-Za-z0-9_]*)\+=\(\s*"\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"\s*\)"#,
        pyre::NONE,
    )
});
static ARRAY_EXPANSION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\$\{([A-Za-z_][A-Za-z0-9_]*)\[@\]\}$", pyre::NONE));
static SCALAR_EXPANSION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?$", pyre::NONE));
/// A redirection ends the command, as a shell operator does.
static REDIRECTION: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\d*(>>?|<|&>)", pyre::NONE));
static CFG_FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"feature\s*=\s*"([^"]+)""#, pyre::NONE));
static MANIFEST_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^name\s*=\s*"([^"]+)""#, pyre::NONE));

/// One ignored e2e test, as its note declares it.
#[derive(Debug)]
struct Row {
    target: String,
    func: String,
    /// What libtest names the test before `func` (`test_sources::libtest_prefix`).
    prefix: String,
    /// binary -> features, in the order the note names the binaries.
    requires: Vec<(String, BTreeSet<String>)>,
    orphaned: Vec<String>,
    owners: Vec<String>,
    line: usize,
}

/// A lane's `for VAR in NAMES; do`: its offset, the variable and the names.
type Loop = (usize, String, Vec<String>);

/// package -> the features of its latest build.
type Builds = BTreeMap<String, Vec<String>>;

#[derive(Clone, Debug)]
enum Event {
    Build(String, Vec<String>),
    Test(String),
}

struct Lane {
    events: Vec<(usize, Event)>,
    loops: Vec<Loop>,
    /// The arrays and scalars a command of it expands that select no test apart.
    unfiltered: BTreeSet<String>,
}

/// A filter: one name, or the names a `for` loop iterates or a command lists.
#[derive(Clone, Debug, PartialEq)]
enum Filter {
    One(String),
    Many(Vec<String>),
}

impl Filter {
    /// The names, any of which selects a test.
    fn into_names(self) -> Vec<String> {
        match self {
            Filter::One(one) => vec![one],
            Filter::Many(many) => many,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Invocation {
    package: Option<String>,
    kind: String,
    targets: Vec<String>,
    positive: Option<Filter>,
    skips: Vec<String>,
    exact: bool,
}

/// Why an invocation was not read: a filter this gate cannot name, or an input that ends the
/// script.
#[derive(Debug, PartialEq)]
enum Stop {
    Unexpressable(String),
    Crash(String),
}

/// The gate's findings, as the script's result dict holds them.
#[derive(Default)]
struct Res {
    tests: Vec<Row>,
    lanes: Vec<String>,
    graded: usize,
    selecting_lanes: usize,
    ungradable: usize,
    unclaimed: Vec<usize>,
    unexpressable: Vec<(String, String, String)>,
    violations: Vec<(usize, String, String, String, usize)>,
    owner_rows: usize,
    misowned: Vec<(usize, String, Vec<String>)>,
    unknown_owner: Vec<(usize, String)>,
    layers: usize,
}

/// A closure of a binary built with some features.
type Resolver<'a> = &'a dyn Fn(&str, &[String]) -> Result<BTreeSet<String>, String>;

/// Every line whose first non-space characters are `marker`, blanked.
fn strip_line_comments(text: &str, marker: &str) -> String {
    text.split('\n')
        .map(|line| {
            if py::lstrip(line).starts_with(marker) {
                ""
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

type Requirements = (Vec<(String, BTreeSet<String>)>, Vec<String>);

/// {binary: features} from one note, and the `--features` runs no real package precedes.
fn note_requirements(note: &str, packages: &BTreeSet<String>) -> Requirements {
    let mut requires: Vec<(String, BTreeSet<String>)> = Vec::new();
    let mut orphaned = Vec::new();
    for m in NOTE_FEATURES.finditer(note) {
        let binary = NOTE_TOKEN
            .finditer(&note[..m.start()])
            .iter()
            .filter(|t| packages.contains(t.whole()))
            .map(|t| t.whole().to_string())
            .next_back();
        let Some(binary) = binary else {
            orphaned.push(m.g(1).to_string());
            continue;
        };
        let features = m.g(1).split(',').map(str::to_string);
        match requires.iter_mut().find(|(b, _)| *b == binary) {
            Some((_, set)) => set.extend(features),
            None => requires.push((binary, features.collect())),
        }
    }
    (requires, orphaned)
}

/// The text of a tree file as `read_text` reads it, or the error that ends the script.
fn read_text(corpus: &Corpus, path: &str) -> Result<String, String> {
    match corpus.text(path) {
        Ok(Some(text)) => Ok(py::universal_newlines(text)),
        Ok(None) => Err(format!("{path}: no such file")),
        Err(e) => Err(e.to_string()),
    }
}

/// dir -> package name of every `crates/*/Cargo.toml`, by its first `name = "..."` line.
pub fn package_manifest_names(corpus: &Corpus, crates: &str) -> BTreeMap<String, String> {
    let prefix = format!("{crates}/");
    let mut names = BTreeMap::new();
    for file in corpus.files_in(&[format!("{prefix}*/Cargo.toml")]) {
        let Some(rest) = file.path().strip_prefix(&prefix) else {
            continue;
        };
        let Some(dir) = rest.strip_suffix("/Cargo.toml") else {
            continue;
        };
        if dir.contains('/') {
            continue;
        }
        let Ok(Some(text)) = corpus.text(file.path()) else {
            continue;
        };
        let text = py::universal_newlines(text);
        if let Some(m) = text.split('\n').find_map(|line| MANIFEST_NAME.match_(line)) {
            names.insert(dir.to_string(), m.g(1).to_string());
        }
    }
    names
}

fn ignored_tests(
    corpus: &Corpus,
    tests_dir: &str,
    packages: &BTreeSet<String>,
) -> Result<Vec<Row>, String> {
    let mut rows = Vec::new();
    for path in test_sources::files(corpus, tests_dir) {
        let text = strip_line_comments(&read_text(corpus, &path)?, "//");
        for m in IGNORE_ATTR.finditer(&text) {
            let note = m.g(1);
            let Some(fm) = FN_AFTER.match_(&text[m.end()..]) else {
                continue;
            };
            let (requires, orphaned) = note_requirements(note, packages);
            rows.push(Row {
                target: test_sources::stem(&path).to_string(),
                func: fm.g(1).to_string(),
                prefix: test_sources::libtest_prefix(&path),
                requires,
                orphaned,
                owners: OWNER.findall(&unescape_rust_string(note)),
                line: text[..m.start()].matches('\n').count() + 1,
            });
        }
    }
    Ok(rows)
}

/// {lane function: layer name} from run-ci.sh's `run_layer NAME fn` calls.
fn layer_names(run_ci: &str) -> HashMap<String, String> {
    let text = strip_line_comments(run_ci, "#");
    RUN_LAYER
        .finditer(&text)
        .iter()
        .map(|m| (m.g(2).to_string(), m.g(1).to_string()))
        .collect()
}

fn loop_vars(body: &str) -> Vec<Loop> {
    let mut out = Vec::new();
    for m in FOR_LOOP.finditer(body) {
        let names: Vec<String> = py::split_ws(m.g(2))
            .into_iter()
            .filter(|n| !n.is_empty() && !n.starts_with('-'))
            .map(str::to_string)
            .collect();
        if !names.is_empty() {
            out.push((m.start(), m.g(1).to_string(), names));
        }
    }
    out
}

/// The arrays a lane fills with a profile's resolved cargo arguments, and the scalars that hold
/// them.
fn cargo_arg_arrays(body: &str) -> BTreeSet<String> {
    let mut resolved: BTreeSet<String> = RESOLVED_FEATURES.findall(body).into_iter().collect();
    let mapped: Vec<String> = MAPFILE
        .finditer(body)
        .iter()
        .filter(|m| resolved.contains(m.g(2)))
        .map(|m| m.g(1).to_string())
        .collect();
    resolved.extend(mapped);
    let arrays: Vec<String> = READ_ARRAY
        .finditer(body)
        .iter()
        .filter(|m| resolved.contains(m.g(2)))
        .map(|m| m.g(1).to_string())
        .collect();
    resolved.extend(arrays);
    resolved
}

/// The arrays a lane fills with the modules of one half of its sweep, which one of its runs is handed
/// as filters and the other as `--skip`s. They select nothing apart: `layer_e_oracle_scope_gate.py`
/// holds that the halves part the sweep and that each is run by one job, so what the lane selects is
/// what its command selects without them.
fn half_arrays(body: &str) -> BTreeSet<String> {
    let modules: BTreeSet<String> = HALF_MODULES.findall(body).into_iter().collect();
    let mut arrays = BTreeSet::new();
    for head in READ_LOOP.finditer(body) {
        let rest = &body[head.end()..];
        let Some(end) = READ_LOOP_END.search(rest) else {
            continue;
        };
        if !modules.contains(end.g(1)) {
            continue;
        }
        for m in APPENDED.finditer(&rest[..end.start()]) {
            if m.g(2) == head.g(1) {
                arrays.insert(m.g(1).to_string());
            }
        }
    }
    arrays
}

/// The names `var` takes at offset `at`: the last loop declaring it before `at`.
fn resolve_loop_var<'l>(loops: &'l [Loop], var: &str, at: usize) -> Option<&'l Vec<String>> {
    loops
        .iter()
        .filter(|(start, name, _)| name == var && *start < at)
        .map(|(_, _, names)| names)
        .next_back()
}

/// One `cargo test` line, read as cargo and libtest read it.
fn parse_invocation(
    cmd: &str,
    loops: &[Loop],
    at: usize,
    arrays: &BTreeSet<String>,
) -> Result<Invocation, Stop> {
    let mut toks: Vec<String> = Vec::new();
    for t in py::split_ws(cmd) {
        if matches!(t, "|" | "||" | "&&" | ";") || t.starts_with('|') {
            break;
        }
        if REDIRECTION.match_(t).is_some() {
            break;
        }
        let mut clean = py::strip_chars(t, "\"'");
        let stop = clean.contains(')') || clean.contains(';');
        if stop {
            clean = clean.split(')').next().unwrap_or("");
            clean = clean.split(';').next().unwrap_or("");
        }
        if !clean.is_empty() {
            toks.push(clean.to_string());
        }
        if stop {
            break;
        }
    }
    let mut inv = Invocation {
        package: None,
        kind: "all".to_string(),
        targets: Vec::new(),
        positive: None,
        skips: Vec::new(),
        exact: toks.iter().any(|t| t == "--exact"),
    };
    let named = |m: Option<wz_corpus::pyre::Caps>| m.is_some_and(|m| arrays.contains(m.g(1)));
    let mut i = 2;
    while i < toks.len() {
        let t = toks[i].as_str();
        match t {
            "-p" | "--package" => {
                inv.package = toks.get(i + 1).cloned();
                i += 2;
            }
            "--test" => {
                inv.kind = "test".to_string();
                if let Some(target) = toks.get(i + 1) {
                    inv.targets.push(target.clone());
                }
                i += 2;
            }
            "--lib" | "--bins" | "--doc" | "--benches" | "--examples" => {
                inv.kind = t.trim_start_matches('-').to_string();
                i += 1;
            }
            "--bin" => {
                inv.kind = "bin".to_string();
                i += 2;
            }
            "--skip" => {
                let Some(skip) = toks.get(i + 1) else {
                    return Err(Stop::Crash(format!(
                        "`--skip` ends the command and names no test: {cmd}"
                    )));
                };
                inv.skips.push(py::strip_chars(skip, "\"'").to_string());
                i += 2;
            }
            "--" => i += 1,
            _ if named(ARRAY_EXPANSION.match_(t)) || named(SCALAR_EXPANSION.match_(t)) => i += 1,
            _ if t.starts_with('-') => {
                i += if matches!(
                    t,
                    "--features" | "--manifest-path" | "--target" | "--target-dir" | "--profile"
                ) {
                    2
                } else {
                    1
                };
            }
            _ => {
                let positive = py::strip_chars(t, "\"'");
                let named = if positive.chars().any(|c| "$`*?".contains(c)) {
                    let var = py::strip_chars(positive.trim_start_matches('$'), "{}");
                    let Some(names) = resolve_loop_var(loops, var, at) else {
                        return Err(Stop::Unexpressable(format!(
                            "filter {} is assembled at runtime and no `for {var} in ...` in \
                             this lane names its values; this gate cannot say which tests it \
                             selects",
                            py_str(positive)
                        )));
                    };
                    Filter::Many(names.clone())
                } else {
                    Filter::One(positive.to_string())
                };
                // libtest runs a test that any of its filters selects.
                inv.positive = Some(match inv.positive.take() {
                    None => named,
                    Some(before) => {
                        Filter::Many([before.into_names(), named.into_names()].concat())
                    }
                });
                i += 1;
            }
        }
    }
    Ok(inv)
}

/// Each lane as its ordered events, its loops and its profile arrays, in the order the lanes
/// are defined; a build is paired with a test by position, so a rebuild between two tests is
/// seen.
fn lane_table(run_ci: &str) -> Vec<(String, Lane)> {
    let text =
        strip_line_comments(&retarget_test_refs::expand(run_ci, false), "#").replace("\\\n", " ");
    let mut starts: Vec<(usize, Option<String>)> = LAYER_FN
        .finditer(&text)
        .iter()
        .map(|m| (m.start(), Some(m.g(1).to_string())))
        .collect();
    starts.push((text.len(), None));
    let mut lanes: Vec<(String, Lane)> = Vec::new();
    for pair in starts.windows(2) {
        let (begin, Some(name)) = &pair[0] else {
            continue;
        };
        let body = &text[*begin..pair[1].0];
        let mut events: Vec<(usize, Event)> = Vec::new();
        for (offset, package, feats) in feature_closure::cargo_builds(body) {
            if let Some(package) = package {
                let mut feats = feats;
                feats.sort();
                events.push((offset, Event::Build(package, feats)));
            }
        }
        for m in CARGO_TEST.finditer(body) {
            let cmd = py::split_ws(m.whole()).join(" ");
            if cmd.contains("--ignored") {
                events.push((m.start(), Event::Test(cmd)));
            }
        }
        if events.is_empty() {
            continue;
        }
        events.sort_by_key(|(offset, _)| *offset);
        let lane = Lane {
            events,
            loops: loop_vars(body),
            unfiltered: cargo_arg_arrays(body)
                .into_iter()
                .chain(half_arrays(body))
                .collect(),
        };
        match lanes.iter_mut().find(|(n, _)| n == name) {
            Some((_, slot)) => *slot = lane,
            None => lanes.push((name.clone(), lane)),
        }
    }
    lanes
}

/// (offset, invocation, the builds at that point) per `--ignored` test, in lane order.
fn lane_runs(events: &[(usize, Event)]) -> Vec<(usize, String, Builds)> {
    let mut state = Builds::new();
    let mut out = Vec::new();
    for (at, event) in events {
        match event {
            Event::Build(package, feats) => {
                state.insert(package.clone(), feats.clone());
            }
            Event::Test(cmd) => out.push((*at, cmd.clone(), state.clone())),
        }
    }
    out
}

/// Whether an invocation runs the test `func`, which libtest names `full`. The lane is read with
/// each `wz_test_args` call back in its one-file spelling (`--test <file> [<filter>]`,
/// `--exact <test>`), whose filter is the test's own name; a sweep's filter and every `--skip`
/// are libtest's, held to the whole name.
fn selects(
    func: &str,
    full: &str,
    retargeted: bool,
    positive: &Option<Filter>,
    skips: &[String],
    exact: bool,
) -> bool {
    let name = if retargeted { func } else { full };
    if let Some(positive) = positive {
        let candidates: &[String] = match positive {
            Filter::One(one) => std::slice::from_ref(one),
            Filter::Many(many) => many,
        };
        if exact {
            if !candidates.iter().any(|c| c == name) {
                return false;
            }
        } else if !candidates.iter().any(|c| name.contains(c.as_str())) {
            return false;
        }
    }
    !skips.iter().any(|s| full.contains(s.as_str()))
}

/// The text of a file as `read_text(errors="ignore")` reads it: invalid bytes dropped.
fn decode_ignore(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        out.push_str(chunk.valid());
    }
    py::universal_newlines(&out)
}

/// How many `feature = "X"` sites the `*.rs` files under `crates` carry, per feature.
fn cfg_site_counts(corpus: &Corpus, crates: &str) -> HashMap<String, usize> {
    let prefix = format!("{crates}/");
    let mut counts: HashMap<String, usize> = HashMap::new();
    for file in corpus.files_in(&[format!("{prefix}**/*.rs")]) {
        let path = file.path();
        if !path.starts_with(&prefix) || !path.ends_with(".rs") {
            continue;
        }
        let Ok(Some(bytes)) = corpus.read(path) else {
            continue;
        };
        let text = decode_ignore(bytes);
        if !text.contains("feature") {
            continue;
        }
        for name in CFG_FEATURE.findall(&text) {
            *counts.entry(name).or_default() += 1;
        }
    }
    counts
}

/// A parsed invocation, with its lane and the builds it runs against.
type Parsed = (String, Invocation, Builds);

fn check(
    corpus: &Corpus,
    tests_dir: &str,
    run_ci: &str,
    crates: &str,
    resolver: Resolver,
    packages: &BTreeSet<String>,
) -> Result<Res, String> {
    let rows = ignored_tests(corpus, tests_dir, packages)?;
    let run_ci_text = read_text(corpus, run_ci)?;
    let lanes = lane_table(&run_ci_text);
    let sites = cfg_site_counts(corpus, crates);
    let names = layer_names(&run_ci_text);
    let known: BTreeSet<&String> = names.values().collect();
    let mut res = Res {
        lanes: lanes.iter().map(|(name, _)| name.clone()).collect(),
        layers: known.len(),
        ..Res::default()
    };
    let mut parsed: Vec<Parsed> = Vec::new();
    for (lane, table) in &lanes {
        for (at, cmd, builds) in lane_runs(&table.events) {
            match parse_invocation(&cmd, &table.loops, at, &table.unfiltered) {
                Ok(inv) => parsed.push((lane.clone(), inv, builds)),
                Err(Stop::Unexpressable(why)) => res.unexpressable.push((lane.clone(), cmd, why)),
                Err(Stop::Crash(why)) => return Err(format!("{lane}: {why}")),
            }
        }
    }
    for (index, row) in rows.iter().enumerate() {
        for feats in &row.orphaned {
            res.unexpressable.push((
                format!("{}::{}", row.target, row.func),
                format!("--features {feats}"),
                "the note declares features but names no workspace package before the flag, \
                 so this gate cannot say which binary must carry them"
                    .to_string(),
            ));
        }
        let mut claimed: Vec<(&String, &Builds)> = Vec::new();
        for (lane, inv, builds) in &parsed {
            if !matches!(inv.kind.as_str(), "test" | "all") {
                continue;
            }
            if !matches!(inv.package.as_deref(), None | Some("wz-integration-tests")) {
                continue;
            }
            if !inv.targets.is_empty() && !inv.targets.contains(&row.target) {
                continue;
            }
            let full = format!("{}{}", row.prefix, row.func);
            let retargeted = !inv.targets.is_empty();
            if selects(
                &row.func,
                &full,
                retargeted,
                &inv.positive,
                &inv.skips,
                inv.exact,
            ) {
                claimed.push((lane, builds));
            }
        }
        if claimed.is_empty() {
            res.unclaimed.push(index);
            continue;
        }
        if !row.owners.is_empty() {
            res.owner_rows += 1;
            let selected: BTreeSet<&str> = claimed
                .iter()
                .map(|(lane, _)| names.get(*lane).unwrap_or(lane).as_str())
                .collect();
            for owner in &row.owners {
                if !known.contains(owner) {
                    res.unknown_owner.push((index, owner.clone()));
                } else if !selected.contains(owner.as_str()) {
                    res.misowned.push((
                        index,
                        owner.clone(),
                        selected.iter().map(|s| s.to_string()).collect(),
                    ));
                }
            }
        }
        for (lane, builds) in &claimed {
            for (binary, needed) in &row.requires {
                let Some(feats) = builds.get(binary) else {
                    res.ungradable += 1;
                    continue;
                };
                res.graded += 1;
                let closure = resolver(binary, feats)?;
                for f in needed.difference(&closure) {
                    if let Some(n) = sites.get(f).filter(|n| **n > 0) {
                        res.violations.push((
                            index,
                            (*lane).clone(),
                            binary.clone(),
                            f.clone(),
                            *n,
                        ));
                    }
                }
            }
        }
    }
    res.selecting_lanes = parsed
        .iter()
        .filter(|(_, inv, _)| {
            matches!(inv.kind.as_str(), "test" | "all")
                && matches!(inv.package.as_deref(), None | Some("wz-integration-tests"))
        })
        .map(|(lane, _, _)| lane)
        .collect::<BTreeSet<_>>()
        .len();
    res.tests = rows;
    Ok(res)
}

fn report(res: &Res) -> Report {
    let mut out = Report::default();
    let tests = res.tests.len();
    out.out(format!(
        "  lane-feature-membership: {tests} ignored e2e test(s) over {} lane(s) that can select \
         one ({} run cargo at all); {} (test, lane, binary) triple(s) graded",
        res.selecting_lanes,
        res.lanes.len(),
        res.graded
    ));
    let declaring = res.tests.iter().filter(|r| !r.requires.is_empty()).count();
    out.out(format!(
        "  lane-feature-membership: the FEATURE arm reaches {declaring} of {tests} test(s) \
         \u{2014} the rest declare no `<package> --features` in their note and are graded by lane \
         membership ALONE, which a green here does not cover"
    ));
    out.out(format!(
        "  lane-feature-membership: {} triple(s) UNGRADED \u{2014} the note names a binary the \
         lane does not build (it inherits whatever a prior lane left in target/); not a pass",
        res.ungradable
    ));
    out.out(format!(
        "  lane-feature-membership: the OWNER arm reaches {} of {tests} test(s) -- those whose \
         note says `Layer <X> runs via`; each named layer must exist (of {} registered) and select \
         the test",
        res.owner_rows, res.layers
    ));
    let mut bad = false;
    if res.owner_rows == 0 || res.layers == 0 {
        bad = true;
        out.out(format!(
            "  FAIL the owner arm read no declaring note or no `run_layer` call ({}, {}): the \
             reader stopped matching, which a green would hide",
            res.owner_rows, res.layers
        ));
    }
    for (index, owner) in &res.unknown_owner {
        bad = true;
        let row = &res.tests[*index];
        out.out(format!(
            "  FAIL {}::{} (line {}) says `Layer {owner} runs via`, and run-ci.sh registers no \
             layer of that name",
            row.target, row.func, row.line
        ));
    }
    for (index, owner, selected) in &res.misowned {
        bad = true;
        let row = &res.tests[*index];
        out.out(format!(
            "  FAIL {}::{} (line {}) says `Layer {owner} runs via`, but Layer {owner} does not \
             select it; the layer(s) that do: {}",
            row.target,
            row.func,
            row.line,
            selected.join(", ")
        ));
    }
    for (lane, cmd, why) in &res.unexpressable {
        bad = true;
        let head: String = cmd.chars().take(120).collect();
        out.out(format!("  FAIL {lane}: {why}\n       {head}"));
    }
    for index in &res.unclaimed {
        bad = true;
        let row = &res.tests[*index];
        out.out(format!(
            "  FAIL {}::{} is selected by NO --ignored invocation \u{2014} it runs nowhere",
            row.target, row.func
        ));
    }
    for (index, lane, binary, f, n) in &res.violations {
        bad = true;
        let row = &res.tests[*index];
        out.out(format!(
            "  FAIL {}::{} runs in {lane}, whose {binary} closure lacks `{f}` ({n} cfg site(s) \
             elide with it)",
            row.target, row.func
        ));
    }
    if !bad {
        out.out(
            "  lane-feature-membership: OK \u{2014} every ignored test runs against a binary \
             carrying every feature its own note declares, and every owner a note names is a \
             layer that runs it",
        );
    }
    out.code = u8::from(bad);
    out
}

fn tree(corpus: &Corpus) -> Report {
    let packages: BTreeSet<String> = package_manifest_names(corpus, CRATES)
        .into_values()
        .collect();
    // Each test a lane runs asks for its binary's closure again, and there are few closures.
    let known = RefCell::new(HashMap::new());
    let resolver = |package: &str, feats: &[String]| {
        let asked = (package.to_string(), feats.to_vec());
        if let Some(closure) = known.borrow().get(&asked) {
            return Ok(BTreeSet::clone(closure));
        }
        let closure = feature_closure::closure(corpus, package, feats)?;
        known.borrow_mut().insert(asked, closure.clone());
        Ok(closure)
    };
    match check(corpus, TESTS_DIR, RUN_CI, CRATES, &resolver, &packages) {
        Ok(res) => report(&res),
        Err(e) => Report::refused(format!("lane-feature-membership: FAIL -- {e}")),
    }
}

const FIXTURE_ALPHA: &str = concat!(
    "/// prose mentioning #[ignore = \"Layer X\"] must not count\n",
    "#[ignore = \"binary-dep e2e (demo --features needed,harmless,inert);\n",
    "            Layer A runs via --ignored\"]\n",
    "#[tokio::test]\n",
    "async fn alpha_needs_a_feature() {}\n",
    "#[ignore = \"binary-dep e2e (demo --features harmless); Layer A\"]\n",
    "fn alpha_is_fine() {}\n",
    "#[ignore = \"binary-dep e2e (demo --features harmless); Layer A\n",
    "            runs via --ignored\"]\n",
    "fn alpha_named_and_selected() {}\n",
    "#[ignore = \"binary-dep e2e (demo --features harmless); Layer C runs via --ignored\"]\n",
    "fn alpha_names_a_lane_that_skips_it() {}\n",
    "#[ignore = \"binary-dep e2e (demo --features harmless); Layer Q runs via --ignored\"]\n",
    "fn alpha_names_no_lane() {}\n",
);

const FIXTURE_BETA: &str = concat!(
    "#[ignore = \"binary-dep e2e (demo --features harmless); Layer B\"]\n",
    "fn beta_runs_nowhere() {}\n",
);

const FIXTURE_RUN_CI: &str = concat!(
    "# a comment: cargo test -p wz-integration-tests -- --ignored\n",
    "layer_a() {\n",
    "    (cd crates && cargo build -p demo --features harmless --quiet)\n",
    "    (cd crates && cargo test -p wz-integration-tests \\\n",
    "        --test alpha --quiet -- --ignored)\n",
    "}\n",
    "layer_c() {\n",
    "    (cd crates && cargo build -p demo --features harmless)\n",
    "    (cd crates && cargo test -p wz-integration-tests --test alpha alpha_is_fine -- --ignored --exact)\n",
    "}\n",
    "layer_d() {\n",
    "    (cd crates && cargo build -p demo --features harmless)\n",
    "    for leg in alpha_is_fine; do (cd crates && cargo test -p wz-integration-tests --test alpha -- --ignored --exact \"$leg\"); done\n",
    "}\n",
    "layer_e() {\n",
    "    (cd crates && cargo test -p wz-integration-tests --test beta \"$undeclared\" -- --ignored)\n",
    "}\n",
    "layer_f() {\n",
    "    (cd crates && cargo build -p demo --features harmless --quiet)\n",
    "    (cd crates \\\n",
    "        && cargo build -p demo --quiet --features \\\n",
    "            needed,harmless \\\n",
    "        && cargo build -p probe --quiet) || return 1\n",
    "    (cd crates && cargo test -p wz-integration-tests --test alpha alpha_needs_a_feature -- --ignored --exact)\n",
    "}\n",
    "layer_g() {\n",
    "    if ! resolved=\"$(python3 scripts/lib/wz_config.py --resolve-features pico \"$profile\")\"; then\n",
    "        return 1\n",
    "    fi\n",
    "    read -r -a args <<<\"$resolved\"\n",
    "    (cd crates && cargo test -p wz-integration-tests \"${args[@]}\" --test alpha alpha_is_fine -- --ignored --exact)\n",
    "    (cd crates && cargo test -p wz-integration-tests \"${other[@]}\" --test beta -- --ignored)\n",
    "}\n",
    "run_layer A layer_a || overall=1\n",
    "run_layer C layer_c || overall=1\n",
    "run_layer D layer_d || overall=1\n",
    "run_layer E layer_e || overall=1\n",
    "run_layer F layer_f || overall=1\n",
    "run_layer G layer_g || overall=1\n",
);

fn fixture_corpus() -> Corpus {
    Corpus::in_memory([
        ("tests/alpha.rs", FIXTURE_ALPHA),
        ("tests/beta.rs", FIXTURE_BETA),
        ("run-ci.sh", FIXTURE_RUN_CI),
        (
            "crates/lib.rs",
            "#[cfg(feature = \"needed\")] fn gated() {}\n",
        ),
    ])
}

fn fixture_check() -> Result<Res, String> {
    let identity = |_: &str, feats: &[String]| -> Result<BTreeSet<String>, String> {
        Ok(feats.iter().cloned().collect())
    };
    let packages: BTreeSet<String> = ["demo".to_string()].into();
    check(
        &fixture_corpus(),
        "tests",
        "run-ci.sh",
        "crates",
        &identity,
        &packages,
    )
}

/// Every arm of the selftest, as (name, held), in the script's order.
fn selftest_arms() -> Result<Vec<(&'static str, bool)>, String> {
    let res = fixture_check()?;
    let func = |index: usize| res.tests[index].func.as_str();
    let refused: Vec<&String> = res.unexpressable.iter().map(|(_, _, why)| why).collect();
    let misowned: Vec<(&str, &str)> = res
        .misowned
        .iter()
        .map(|(i, owner, _)| (func(*i), owner.as_str()))
        .collect();
    let unknown: Vec<(&str, &str)> = res
        .unknown_owner
        .iter()
        .map(|(i, owner)| (func(*i), owner.as_str()))
        .collect();
    let has_test = |name: &str| res.tests.iter().any(|r| r.func == name);
    Ok(vec![
        ("a note in prose is not an attribute", res.tests.len() == 6),
        (
            "a named owner that selects the test is accepted",
            res.owner_rows == 4
                && !misowned
                    .iter()
                    .any(|(f, _)| *f == "alpha_named_and_selected"),
        ),
        (
            "a named owner that exists and does not select it fails",
            misowned == [("alpha_names_a_lane_that_skips_it", "C")],
        ),
        (
            "a named owner no run_layer registers fails",
            unknown == [("alpha_names_no_lane", "Q")],
        ),
        (
            "a multi-line note is read",
            has_test("alpha_needs_a_feature"),
        ),
        (
            "a `for VAR in <names>` filter is RESOLVED, not refused",
            !refused.iter().any(|why| why.contains("leg")),
        ),
        (
            "a variable no loop declares is refused, not skipped",
            refused.len() == 2
                && refused
                    .iter()
                    .filter(|why| why.contains("undeclared"))
                    .count()
                    == 1,
        ),
        (
            "an array a profile's resolved features fill is cargo's options",
            res.selecting_lanes == 5 && !refused.iter().any(|why| why.contains("args")),
        ),
        (
            "an array no profile fills is a filter, and refused",
            refused.iter().filter(|why| why.contains("other")).count() == 1,
        ),
        (
            "a test no lane selects is a failure",
            res.unclaimed.iter().map(|i| func(*i)).collect::<Vec<_>>() == ["beta_runs_nowhere"],
        ),
        (
            "an absent feature WITH a cfg site fails",
            res.violations.iter().any(|v| v.3 == "needed"),
        ),
        (
            "an absent feature with NO cfg site is silent",
            res.violations.iter().all(|v| v.3 != "inert"),
        ),
        (
            "a comment is not an invocation",
            res.lanes.iter().any(|l| l == "layer_a") && res.lanes.len() == 6,
        ),
        (
            "a build chained by `&&` is read as its own build",
            !res.violations.iter().any(|v| v.1 == "layer_f") && has_test("alpha_needs_a_feature"),
        ),
    ])
}

fn selftest() -> Report {
    let arms = match selftest_arms() {
        Ok(arms) => arms,
        Err(e) => return Report::refused(format!("lane-feature-membership: FAIL -- {e}")),
    };
    let mut out = Report::default();
    let mut ok = true;
    for (name, passed) in &arms {
        out.out(format!(
            "  {} {name}",
            if *passed { "ok  " } else { "FAIL" }
        ));
        ok &= passed;
    }
    out.out(format!(
        "  lane-feature-membership selftest: {} ({} arm(s))",
        if ok { "OK" } else { "FAILED" },
        arms.len()
    ));
    out.code = u8::from(!ok);
    out
}

/// The gate.
pub struct LaneFeatureMembershipGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneFeatureMembershipGate;

impl Gate for LaneFeatureMembershipGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify lane_feature_membership_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => tree(corpus),
            Err(e) => Report::refused(format!("lane-feature-membership: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script reads no option but `--selftest`, anywhere in its argv; any other word is ignored.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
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
        assert_eq!(super::GATE.name(), "lane_feature_membership_gate");
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// The arms the script's selftest appends, one per shape that bit.
    const SELFTEST_ARMS: usize = 14;

    #[test]
    fn lane_feature_membership_gate_selftest_arms_all_hold() {
        let arms = selftest_arms().expect("the fixture reads");
        let failed: Vec<&str> = arms.iter().filter(|(_, ok)| !ok).map(|(n, _)| *n).collect();
        assert_eq!(failed, Vec::<&str>::new());
        assert_eq!(arms.len(), SELFTEST_ARMS);
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .ends_with("  lane-feature-membership selftest: OK (14 arm(s))\n"));
        assert!(report
            .stdout
            .starts_with("  ok   a note in prose is not an attribute\n"));
    }

    #[test]
    fn lane_feature_membership_gate_reports_each_finding_as_the_script_prints_it() {
        let res = fixture_check().expect("the fixture reads");
        let report = report(&res);
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "  lane-feature-membership: 6 ignored e2e test(s) over 5 lane(s) that can select one \
             (6 run cargo at all); 8 (test, lane, binary) triple(s) graded"
        );
        assert!(lines.contains(
            &"  FAIL alpha::alpha_names_a_lane_that_skips_it (line 11) says \
              `Layer C runs via`, but Layer C does not select it; the layer(s) that do: A"
        ));
        assert!(lines.contains(
            &"  FAIL alpha::alpha_names_no_lane (line 13) says `Layer Q runs via`, and run-ci.sh \
              registers no layer of that name"
        ));
        assert!(lines.contains(
            &"  FAIL alpha::alpha_needs_a_feature runs in layer_a, whose demo closure lacks \
              `needed` (1 cfg site(s) elide with it)"
        ));
        assert!(lines.contains(&"  FAIL beta::beta_runs_nowhere is selected by NO --ignored invocation \u{2014} it runs nowhere"));
        assert!(lines.contains(
            &"       cargo test -p wz-integration-tests --test beta \"$undeclared\" -- --ignored)"
        ));
    }

    /// Red if a scalar holding a build's resolved cargo arguments by `--default-on-engine` is read
    /// as a filter assembled at runtime.
    #[test]
    fn lane_feature_membership_gate_reads_an_engines_default_as_cargo_arguments() {
        let body = concat!(
            "    local coop\n",
            "    coop=\"$(python3 scripts/lib/wz_config.py --default-on-engine c coop)\" || return 1\n",
            "    other=\"$(python3 scripts/lib/wz_config.py --check)\"\n",
        );
        let arrays = cargo_arg_arrays(body);
        assert!(arrays.contains("coop"));
        assert!(!arrays.contains("other"));
        let inv = parse_invocation(
            "cargo test -p wz-capi-c $coop -- --ignored --quiet",
            &[],
            10,
            &arrays,
        )
        .expect("read");
        assert_eq!(inv.package.as_deref(), Some("wz-capi-c"));
        assert_eq!(inv.positive, None);
    }

    /// The half of a sweep a run is handed narrows nothing the lane selects, while an array filled
    /// with the lines of another program does. Turned red by a half's array read as a filter
    /// assembled at runtime, or by any array filled in a loop read as one.
    #[test]
    fn lane_feature_membership_gate_reads_a_half_of_a_sweep_as_the_sweep() {
        let body = concat!(
            "    local -a of_half=() other=() names=()\n",
            "    modules=\"$(python3 scripts/lib/layer_e_oracle_scope_gate.py --library-modules)\" || return 1\n",
            "    while read -r name; do\n",
            "        names+=(\"$name\")\n",
            "    done < <(ls)\n",
            "    while read -r module; do\n",
            "        [[ \"$half\" == library ]] || of_half+=(--skip)\n",
            "        of_half+=(\"$module\")\n",
            "        other+=(\"$half\")\n",
            "    done <<<\"$modules\"\n",
            "    while read -r name; do\n",
            "        names+=(\"$name\")\n",
            "    done <<<\"$listed\"\n",
        );
        let arrays = half_arrays(body);
        assert_eq!(arrays, ["of_half".to_string()].into());
        let read = |cmd: &str| parse_invocation(cmd, &[], body.len(), &arrays);
        let inv =
            read("cargo test -p p -- --ignored \"${of_half[@]}\" --skip zenohd").expect("read");
        assert_eq!(inv.positive, None);
        assert_eq!(inv.skips, strings(&["zenohd"]));
        assert!(matches!(
            read("cargo test -p p -- --ignored \"${names[@]}\""),
            Err(Stop::Unexpressable(_))
        ));
    }

    #[test]
    fn lane_feature_membership_gate_reads_an_invocation_as_cargo_does() {
        let arrays: BTreeSet<String> = ["args".to_string()].into();
        let loops: Vec<Loop> = vec![(0, "leg".to_string(), strings(&["a", "b"]))];
        let read = |cmd: &str| parse_invocation(cmd, &loops, 10, &arrays);
        let inv = read("cargo test -p wz-integration-tests ${args[@]} --test x --test y --skip s -- --ignored --exact \"$leg\"); done").expect("read");
        assert_eq!(inv.package.as_deref(), Some("wz-integration-tests"));
        assert_eq!(inv.kind, "test");
        assert_eq!(inv.targets, strings(&["x", "y"]));
        assert_eq!(inv.positive, Some(Filter::Many(strings(&["a", "b"]))));
        assert_eq!(inv.skips, strings(&["s"]));
        assert!(inv.exact);
        let piped =
            read("cargo test --lib -- --ignored 2>&1 | tee /dev/stderr | grep -q x").expect("read");
        assert_eq!((piped.kind.as_str(), &piped.positive), ("lib", &None));
        assert_eq!(
            read("cargo test -p p --test t \"$name\" -- --ignored"),
            Err(Stop::Unexpressable(
                "filter '$name' is assembled at runtime and no `for name in ...` in this lane \
                 names its values; this gate cannot say which tests it selects"
                    .to_string()
            ))
        );
        assert!(matches!(
            read("cargo test -p p -- --ignored --skip"),
            Err(Stop::Crash(_))
        ));
        // Red if a command's second filter is dropped: the tests it alone selects would be said to
        // run nowhere. A directory a flag names is no filter.
        let listed = read("cargo test -p p --target-dir t --test x -- c::one \"$leg\" d --ignored")
            .expect("read");
        assert_eq!(
            listed.positive,
            Some(Filter::Many(strings(&["c::one", "a", "b", "d"])))
        );
        assert!(selects(
            "d_test",
            "d_test",
            true,
            &listed.positive,
            &[],
            false
        ));
        assert!(!selects(
            "e_nor",
            "e_nor",
            true,
            &listed.positive,
            &[],
            false
        ));
        let one = |f: &str| Some(Filter::One(f.into()));
        assert!(selects("a_test", "a_test", true, &one("a_"), &[], false));
        assert!(!selects("a_test", "a_test", true, &one("a_"), &[], true));
        assert!(!selects(
            "a_test",
            "a_test",
            false,
            &None,
            &strings(&["test"]),
            false
        ));
        // Red if a `--skip` is held to the test's own name, not the module path libtest gives a
        // merged file's test: `--skip apfull` then runs every test of `apfull_x`.
        let merged = "files::apfull_x::coop_leg";
        assert!(!selects(
            "coop_leg",
            merged,
            false,
            &None,
            &strings(&["apfull"]),
            false
        ));
        assert!(selects("coop_leg", merged, false, &None, &[], false));
        // A retargeted one-file call names the test by its own name, `--exact` included.
        assert!(selects(
            "coop_leg",
            merged,
            true,
            &one("coop_leg"),
            &[],
            true
        ));
        // A sweep's `--exact` is the whole name.
        assert!(!selects(
            "coop_leg",
            merged,
            false,
            &one("coop_leg"),
            &[],
            true
        ));
        assert!(selects("coop_leg", merged, false, &one(merged), &[], true));
    }

    #[test]
    fn lane_feature_membership_gate_attributes_note_features_to_the_last_package() {
        let packages: BTreeSet<String> = ["wz-ap-demo".to_string()].into();
        let (requires, orphaned) = note_requirements(
            "needs a wz-ap-demo built with --features a,b and --features c; prose --features d",
            &packages,
        );
        assert_eq!(
            requires,
            vec![(
                "wz-ap-demo".to_string(),
                ["a", "b", "c", "d"].iter().map(|s| s.to_string()).collect()
            )]
        );
        assert!(orphaned.is_empty());
        let (none, orphaned) = note_requirements("built with --features x", &packages);
        assert!(none.is_empty());
        assert_eq!(orphaned, strings(&["x"]));
    }

    #[test]
    fn lane_feature_membership_gate_reads_manifest_names_one_level_down() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/Cargo.toml",
                "[package]\nname = \"wz-a\"\nname = \"later\"\n",
            ),
            ("crates/a/sub/Cargo.toml", "[package]\nname = \"nested\"\n"),
            ("crates/b/Cargo.toml", "[workspace]\n"),
        ]);
        assert_eq!(
            package_manifest_names(&corpus, "crates"),
            [("a".to_string(), "wz-a".to_string())].into()
        );
    }

    #[test]
    fn lane_feature_membership_gate_runs_the_selftest_on_its_flag_anywhere() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report =
            LaneFeatureMembershipGate.main(&cx, &["x".to_string(), "--selftest".to_string()]);
        assert_eq!(report.code, 0);
    }
}
