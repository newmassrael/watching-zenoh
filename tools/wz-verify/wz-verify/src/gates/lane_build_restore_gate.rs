// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Layer C0f: a lane that builds one artifact under several feature statements says which of
//! three shapes it is, and a lane that restores its opening statement restores that one.
//!
//! The gate Layer C0f of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! lane_build_restore_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A lane that builds one artifact under several feature statements says which of three shapes it
//! is, and a lane that restores its opening statement restores that one. cargo uplifts every
//! feature variant of one artifact to one path, so the last build wins for every leg after it;
//! [`USAGE_DOC`] states the derived population (every `cargo build` of every function of
//! `scripts/run-ci.sh`, grouped by package and by what selects the artifact) and the three shapes,
//! and [`DECLARED`] holds each member's, both ways.
//!
//! # Differences from the script
//! 1. The script read is the corpus's file at the path given (relative to the root, or absolute
//!    under it), where the script reads the disk; a path outside the tree cannot be read here.
//!    A missing file is reported in `OSError`'s words; a file that is not UTF-8 is read with
//!    replacement, where the script dies with a traceback.
//! 2. A failing selftest check prints its own line on stderr and exits 1, where the script dies
//!    with an `AssertionError` traceback (exit 1); a passing one prints the same line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py::{is_space, normpath, split_ws, universal_newlines};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &["the location of the tree"],
};

const RUN_CI: &str = "scripts/run-ci.sh";
static FUNCTION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_]*)\(\) \{", pyre::NONE));
/// A function opened on a line of its own, at any depth: a lane's helper is opened inside it.
static WRAPPER_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_]*)\(\) \{$", pyre::NONE));
/// A body that runs cargo with the caller's words and nothing else, in a directory or not.
static CARGO_FORWARD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^(?:\(cd [^\s()&;|]+ && cargo "\$@"\)|cargo "\$@")$"#,
        pyre::NONE,
    )
});
/// Where one command of a shell line ends.
static COMMAND_END: LazyLock<Re> = LazyLock::new(|| Re::new(r"&&|\|\||\)|;|\||`", pyre::NONE));
/// The flags that pick which artifact a build writes; one that takes a value ends in `=`.
const SELECTOR_VALUE: [&str; 6] = [
    "--target=",
    "--bin=",
    "--example=",
    "--target-dir=",
    "--profile=",
    "--test=",
];
const SELECTOR_FLAG: [&str; 6] = [
    "--bins",
    "--lib",
    "--examples",
    "--tests",
    "--release",
    "--all-targets",
];
const SHAPES: [&str; 3] = ["restores", "staged", "compiles"];

/// `(function, package, shape, why)`: one row per member; the shapes are the docstring's.
const DECLARED: &[(&str, &str, &str, &str)] = &[
    (
        "layer_z_zenohd_interop",
        "wz-ap-demo",
        "restores",
        "the session-extqos and session-extshm legs rebuild the demo, then the opening set returns",
    ),
    (
        "layer_c1ay_cargo_test_router_hat",
        "wz-ap-demo",
        "compiles",
        "three one-feature demo builds close the lane; nothing runs after them",
    ),
    (
        "layer_c1k_cargo_test_scouting_static",
        "wz-runtime-coop",
        "compiles",
        "library builds of the static scouting plane, with and without alloc",
    ),
    (
        "layer_c1z_cargo_test_storage_driver",
        "wz",
        "compiles",
        "one facade build per storage feature closes the lane",
    ),
    (
        "layer_e3_router_multi_peer",
        "wz-ap-demo",
        "staged",
        "the multi-peer legs, then the routing-routes build and every leg after it",
    ),
    (
        "layer_e6f_adminspace_metrics",
        "wz-ap-demo",
        "staged",
        "metrics, transport-stats and resource-snapshot builds, each with the legs after it",
    ),
    (
        "layer_e6g_adminspace_read",
        "wz-ap-demo",
        "staged",
        "the read-deny leg, then the config-file leg on the zenoh-config build",
    ),
    (
        "layer_e6h_adminspace_config_hotreload",
        "wz-ap-demo",
        "staged",
        "the hot-reload leg, then every config-file leg on the zenoh-config build",
    ),
    (
        "layer_e6i_storage_host_adminspace_read_deny",
        "wz-ap-demo",
        "staged",
        "the tokio storage host's leg, then the same script's legs on the cooperative engine's",
    ),
    (
        "layer_e6j_admin_permit_per_get_one_session",
        "wz-ap-demo",
        "staged",
        "the tokio storage host's leg, then the same script on the cooperative engine's",
    ),
    (
        "layer_e7b_router_connect_reconcile",
        "wz-ap-demo",
        "staged",
        "the reconcile legs, then the feature-off negative on its own build",
    ),
    (
        "layer_e8t_router_hat_hlc_stamp_pico",
        "wz-ap-demo",
        "staged",
        "the time-hlc legs, the config-file legs, then the negative twin without time-hlc",
    ),
    (
        "_layer_g_target",
        "wz",
        "compiles",
        "cross builds for bare-metal targets; the host runs none of them",
    ),
    (
        "_layer_g_target",
        "wz-runtime-coop",
        "compiles",
        "cross builds for bare-metal targets; the host runs none of them",
    ),
    (
        "_layer_g_target",
        "wz-session-core",
        "compiles",
        "cross builds for bare-metal targets; the host runs none of them",
    ),
];

/// What the script prints on stderr for a usage error: its docstring.
pub const USAGE_DOC: Docstring = r#"R311y843 (no register item) wrote Layer C0f for one lane; this is that check for every lane,
which is item 212 in the UNREGISTERED set (no store `debt-` id): "C0f knows only
`layer_z_zenohd_interop`, and nobody swept the other lanes for an opening/restore pair".

THE CLASS. cargo uplifts every feature variant of one artifact to ONE path (R311y269), so a lane
that builds a package twice with two feature statements leaves whichever came last at that path,
and every leg after it runs that one. Layer Z opens with a large feature set, rebuilds for two
one-leg variants, and then RESTATES the opening list to restore it. The two lists are one fact
written twice; R311y842 added `zenoh-config` to the opening line only, and every leg past the
restore ran a demo without it. The duplication cannot be removed (`feature_closure.py`'s A4-5
scraper reads the literal line, so a shell variable there would drop the whole set from the
closure); what can be removed is the silence.

THE POPULATION, derived. Every function of `scripts/run-ci.sh`, every `cargo build` in it (a
continued line is one line, and one line may hold several builds; a build spelled through a
function whose whole body is `cargo "$@"`, in a directory or not, is a cargo build too), grouped by package and by
what selects the artifact (`--target`, `--bin`, `--example`, `--release`, `--target-dir`, ...).
A build that makes a feature statement (`--features`, `--no-default-features`) is one of the
group's builds; a build that makes none is the crate's own default, restates nothing and cannot
drift. A group whose builds make at least two different statements is a member.

THE RULE. Every member is declared, here, as one of three shapes, and the declaration is held
both ways (a member with none fails, and so does a declaration that names no member):

  `restores` -- the lane rebuilds an earlier statement after one-leg variants; its FIRST and LAST
               statements must be one set (Layer Z's invariant, now for any lane that declares it).
  `staged`   -- each build is followed only by the legs that need it, up to the next build, and
               no leg after a later build needs an earlier one back: nothing is restated.
  `compiles` -- the builds prove that each statement compiles; no leg of the lane runs that
               artifact after them.

A new lane that grows a second statement for one artifact is a member with no declaration, so it
fails until its author says which of the three it is, which is the question the restore line's
author never had to answer.

WHAT THIS DOES NOT REACH, stated: a lane that runs an artifact it did not build (it inherits
whichever lane ran last), and whether a `staged` lane's legs really need only the build in front
of them, which is the declaration's claim and is read by a person, not here.

Usage:
    wz-verify lane_build_restore_gate --check [scripts/run-ci.sh]
    wz-verify lane_build_restore_gate --selftest
Exit: 0 every member declared and every restore restores; 1 otherwise; 2 the script is unreadable.
"#;

/// What one build states: `(no-default-features, features)`.
type Statement = (bool, BTreeSet<String>);

/// `(function, package) -> shape`.
type Declared = BTreeMap<(String, String), String>;

/// `(function, package, selector) -> [(line, statement)]`.
type Groups = BTreeMap<(String, String, String), Vec<(usize, Statement)>>;

fn declared() -> Declared {
    DECLARED
        .iter()
        .map(|(f, p, shape, _)| ((f.to_string(), p.to_string()), shape.to_string()))
        .collect()
}

/// `[(first physical line, text)]` with backslash continuations joined.
fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut pending = String::new();
    let mut start = 0;
    for (index, line) in text.split('\n').enumerate() {
        let number = index + 1;
        if pending.is_empty() {
            start = number;
        }
        if let Some(head) = line.strip_suffix('\\') {
            pending.push_str(head);
            pending.push(' ');
            continue;
        }
        out.push((start, format!("{pending}{line}")));
        pending.clear();
    }
    if !pending.is_empty() {
        out.push((start, pending));
    }
    out
}

/// `(--flag, value)` for a `--flag value` or `--flag=value` token at `index`.
fn option_value<'t>(tokens: &[&'t str], index: usize) -> Option<(&'static str, &'t str)> {
    let token = tokens[index];
    for flag in SELECTOR_VALUE.iter().chain(&["--features="]) {
        let flag: &'static str = flag;
        let name = &flag[..flag.len() - 1];
        if let Some(value) = token.strip_prefix(flag) {
            return Some((name, value));
        }
        if token == name && index + 1 < tokens.len() {
            return Some((name, tokens[index + 1]));
        }
    }
    None
}

/// `(packages, selector, statement)` of one `cargo build ...` command; no statement when the
/// build makes no feature statement.
fn parse_build(command: &str) -> (Vec<String>, String, Option<Statement>) {
    let tokens = split_ws(command);
    let mut packages: Vec<String> = tokens
        .windows(2)
        .filter(|pair| pair[0] == "-p")
        .map(|pair| pair[1].to_string())
        .collect();
    packages.extend(
        tokens
            .iter()
            .filter_map(|t| t.strip_prefix("--package="))
            .map(str::to_string),
    );
    let mut features: Option<&str> = None;
    let no_default = tokens.contains(&"--no-default-features");
    let mut selector: Vec<String> = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if SELECTOR_FLAG.contains(token) {
            selector.push(token.to_string());
            continue;
        }
        let Some((name, value)) = option_value(&tokens, index) else {
            continue;
        };
        if name == "--features" {
            features = Some(value);
        } else {
            selector.push(format!("{name}={value}"));
        }
    }
    selector.sort();
    let selector = selector.join(" ");
    if features.is_none() && !no_default {
        return (packages, selector, None);
    }
    let names = features
        .unwrap_or_default()
        .trim_matches(['"', '\''])
        .split(',')
        .filter(|f| !f.is_empty())
        .map(str::to_string)
        .collect();
    (packages, selector, Some((no_default, names)))
}

/// Every stating build, grouped.
/// The functions of the script whose whole body runs cargo with the caller's words, as a lane's
/// `_c1ay_cargo() { (cd crates && cargo "$@") }` does: a build spelled through one is a cargo
/// build, and the lane that spells it so builds the artifact all the same.
fn cargo_wrappers(text: &str) -> BTreeSet<String> {
    let lines: Vec<&str> = text.split('\n').map(str::trim).collect();
    lines
        .windows(3)
        .filter_map(|w| {
            let name = WRAPPER_OPEN.match_(w[0])?.g(1).to_string();
            (CARGO_FORWARD.match_(w[1]).is_some() && w[2] == "}").then_some(name)
        })
        .collect()
}

/// `cargo build`, or `<wrapper> build` for each of `wrappers`.
fn build_re(wrappers: &BTreeSet<String>) -> Re {
    let names: Vec<&str> = std::iter::once("cargo")
        .chain(wrappers.iter().map(String::as_str))
        .collect();
    Re::new(&format!(r"\b(?:{}) build\b", names.join("|")), pyre::NONE)
}

fn builds(text: &str) -> Groups {
    let mut found = Groups::new();
    let build = build_re(&cargo_wrappers(text));
    let mut function: Option<String> = None;
    for (number, line) in logical_lines(text) {
        if let Some(opened) = FUNCTION.match_(&line) {
            function = Some(opened.g(1).to_string());
            continue;
        }
        if line.starts_with('}') {
            function = None;
            continue;
        }
        let Some(function) = &function else {
            continue;
        };
        if line.trim_start_matches(is_space).starts_with('#') {
            continue;
        }
        let starts: Vec<usize> = build.finditer(&line).iter().map(|m| m.start()).collect();
        for (i, &start) in starts.iter().enumerate() {
            let end = starts.get(i + 1).copied().unwrap_or(line.len());
            let piece = &line[start..end];
            let command = COMMAND_END
                .search(piece)
                .map_or(piece, |m| &piece[..m.start()]);
            let (packages, selector, statement) = parse_build(command);
            let Some(statement) = statement else {
                continue;
            };
            for package in packages {
                found
                    .entry((function.clone(), package, selector.clone()))
                    .or_default()
                    .push((number, statement.clone()));
            }
        }
    }
    found
}

fn distinct(seq: &[(usize, Statement)]) -> usize {
    seq.iter().map(|(_, s)| s).collect::<BTreeSet<_>>().len()
}

/// The groups whose builds make at least two different statements.
fn members(found: &Groups) -> Groups {
    found
        .iter()
        .filter(|(_, seq)| distinct(seq) >= 2)
        .map(|(key, seq)| (key.clone(), seq.clone()))
        .collect()
}

fn spell(statement: &Statement) -> String {
    let (no_default, names) = statement;
    let head = if *no_default {
        "--no-default-features "
    } else {
        ""
    };
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let body = if names.is_empty() {
        "(none)".to_string()
    } else {
        names.join(",")
    };
    format!("{head}{body}")
}

fn judge(groups: &Groups, declared: &Declared) -> Vec<String> {
    let mut problems = Vec::new();
    let shapes = format!(
        "({})",
        SHAPES
            .iter()
            .map(|s| py_str(s))
            .collect::<Vec<_>>()
            .join(", ")
    );
    for ((function, package), shape) in declared {
        if !SHAPES.contains(&shape.as_str()) {
            problems.push(format!(
                "{function} / {package} is declared `{shape}`, not one of {shapes}"
            ));
        }
    }
    let mut seen: BTreeSet<(String, String)> = BTreeSet::new();
    for ((function, package, selector), seq) in groups {
        seen.insert((function.clone(), package.clone()));
        let where_ = if selector.is_empty() {
            format!("{function} / {package}")
        } else {
            format!("{function} / {package} [{selector}]")
        };
        let Some(shape) = declared.get(&(function.clone(), package.clone())) else {
            let lines: Vec<String> = seq.iter().map(|(n, _)| n.to_string()).collect();
            problems.push(format!(
                "{where_} builds {} times with {} different feature statements (lines {}) and \
                 declares no shape: say whether it restores, is staged or only compiles, in \
                 tools/wz-verify/wz-verify/src/gates/lane_build_restore_gate.rs",
                seq.len(),
                distinct(seq),
                lines.join(", ")
            ));
            continue;
        };
        if shape == "restores" {
            let (first_line, first) = &seq[0];
            let (last_line, last) = &seq[seq.len() - 1];
            if first != last {
                problems.push(format!(
                    "{where_} opens with one feature statement and restores a DIFFERENT one, so \
                     every leg past the restore runs a build the lane did not mean\n      opened   \
                     (line {first_line}): {}\n      restored (line {last_line}): {}\n      fix: \
                     make the restore line's statement identical to the opening line's",
                    spell(first),
                    spell(last)
                ));
            }
        }
    }
    for (function, package) in declared.keys() {
        if !seen.contains(&(function.clone(), package.clone())) {
            problems.push(format!(
                "{function} / {package} is declared but builds no two different statements any \
                 more: drop the row"
            ));
        }
    }
    problems
}

fn judge_text(text: &str) -> Report {
    let mut report = Report::default();
    let found = builds(text);
    let groups = members(&found);
    if groups.is_empty() || found.is_empty() {
        report.err(format!(
            "  Layer C0f FAIL: read {} stating build group(s) and {} member(s) in the lanes, so \
             either the lanes were restructured or this reader stopped matching them",
            found.len(),
            groups.len()
        ));
        report.code = 1;
        return report;
    }
    let declared = declared();
    let problems = judge(&groups, &declared);
    for problem in &problems {
        report.err(format!("  Layer C0f FAIL: {problem}"));
    }
    if !problems.is_empty() {
        report.code = 1;
        return report;
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (function, package, _) in groups.keys() {
        if let Some(shape) = declared.get(&(function.clone(), package.clone())) {
            *counts.entry(shape.as_str()).or_default() += 1;
        }
    }
    let breakdown: Vec<String> = SHAPES
        .iter()
        .map(|s| format!("{} {s}", counts.get(s).copied().unwrap_or(0)))
        .collect();
    report.out(format!(
        "  C0f: {} lane build group(s) restate a feature statement; {}; every restore restores \
         its opening statement",
        groups.len(),
        breakdown.join(", ")
    ));
    report
}

/// The corpus path of the script named on the command line.
fn corpus_path(corpus: &Corpus, path: &str) -> String {
    if let Some(root) = corpus.root() {
        let prefix = format!("{}/", root.display());
        if let Some(relative) = path.strip_prefix(&prefix) {
            return normpath(relative);
        }
    }
    normpath(path)
}

fn check(corpus: &Corpus, path: &str) -> Report {
    let text = match corpus.text(&corpus_path(corpus, path)) {
        Ok(Some(text)) => universal_newlines(text),
        Ok(None) => {
            let mut report = Report::default();
            report.err(format!(
                "  Layer C0f FAIL: cannot read {path}: [Errno 2] No such file or directory: \
                 {}",
                py_str(path)
            ));
            report.code = 2;
            return report;
        }
        Err(e) => {
            let mut report = Report::default();
            report.err(format!("  Layer C0f FAIL: cannot read {path}: {e}"));
            report.code = 2;
            return report;
        }
    };
    judge_text(&text)
}

// ---- the selftest ----------------------------------------------------------------------------

const SCRIPT: &str = concat!(
    "layer_x() {
    (cd crates && car",
    "go build -p demo --features a,b --quiet) || return 1
    # car",
    "go build -p demo --features nope
    (cd crates && car",
    "go build -p demo --features q --quiet) || return 1
    (cd crates \\
        && car",
    "go build -p demo --features b,a --quiet \\
        && car",
    "go build -p probe --quiet) || return 1
}
layer_y() {
    (cd crates && car",
    "go build -p demo --no-default-features \\
        --features a --quiet) || return 1
    (cd crates && car",
    "go build -p demo --quiet) || return 1
    (cd crates && car",
    "go build -p demo --features a --quiet) || return 1
    car",
    "go build -p lib --target thumbv7em --features a
    car",
    "go build -p lib --target=thumbv6m --features b
}"
);

macro_rules! ensure {
    ($cond:expr, $($what:tt)+) => {
        if !$cond {
            return Err(format!($($what)+));
        }
    };
}

fn statement(no_default: bool, names: &[&str]) -> Statement {
    (no_default, names.iter().map(|n| n.to_string()).collect())
}

fn key(function: &str, package: &str, selector: &str) -> (String, String, String) {
    (
        function.to_string(),
        package.to_string(),
        selector.to_string(),
    )
}

fn rows(items: &[(&str, &str, &str)]) -> Declared {
    items
        .iter()
        .map(|(f, p, s)| ((f.to_string(), p.to_string()), s.to_string()))
        .collect()
}

fn statements(found: &Groups, k: &(String, String, String)) -> Vec<Statement> {
    found
        .get(k)
        .map(|seq| seq.iter().map(|(_, s)| s.clone()).collect())
        .unwrap_or_default()
}

fn selftest_checks() -> Result<(), String> {
    let found = builds(SCRIPT);
    let got = statements(&found, &key("layer_x", "demo", ""));
    ensure!(
        got == vec![
            statement(false, &["a", "b"]),
            statement(false, &["q"]),
            statement(false, &["a", "b"]),
        ],
        "layer_x's demo builds: {got:?}"
    );
    ensure!(
        !found.contains_key(&key("layer_x", "probe", "")),
        "a build with no statement was read as one"
    );
    let got = statements(&found, &key("layer_y", "demo", ""));
    ensure!(
        got == vec![statement(true, &["a"]), statement(false, &["a"])],
        "layer_y's demo builds: {got:?}"
    );
    let groups = members(&found);
    let keys: Vec<&(String, String, String)> = groups.keys().collect();
    ensure!(
        keys == [&key("layer_x", "demo", ""), &key("layer_y", "demo", "")],
        "members: {keys:?}"
    );

    let restores = rows(&[
        ("layer_x", "demo", "restores"),
        ("layer_y", "demo", "staged"),
    ]);
    let problems = judge(&groups, &restores);
    ensure!(problems.is_empty(), "{problems:?}");
    let drifted = members(&builds(
        &SCRIPT.replace("--features a,b --quiet", "--features a,b,c --quiet"),
    ));
    let problems = judge(&drifted, &restores);
    ensure!(
        problems.len() == 1 && problems[0].contains("restores a DIFFERENT one"),
        "{problems:?}"
    );
    let nodef = judge(
        &groups,
        &rows(&[
            ("layer_x", "demo", "staged"),
            ("layer_y", "demo", "restores"),
        ]),
    );
    ensure!(
        nodef.len() == 1 && nodef[0].contains("layer_y"),
        "{nodef:?}"
    );
    let missing = judge(&groups, &rows(&[("layer_x", "demo", "restores")]));
    ensure!(
        missing.len() == 1 && missing[0].contains("declares no shape"),
        "{missing:?}"
    );
    let mut stale = restores.clone();
    stale.insert(
        ("layer_gone".to_string(), "demo".to_string()),
        "staged".to_string(),
    );
    ensure!(judge(&groups, &stale).len() == 1, "a stale row");
    let mut odd = restores.clone();
    odd.insert(
        ("layer_y".to_string(), "demo".to_string()),
        "swapped".to_string(),
    );
    ensure!(
        judge(&groups, &odd)
            .iter()
            .any(|p| p.contains("not one of")),
        "an unknown shape"
    );

    let (_, selector, stated) = parse_build(concat!(
        "car",
        "go build -p lib --target=thumbv6m --release --features=b"
    ));
    ensure!(
        selector == "--release --target=thumbv6m" && stated == Some(statement(false, &["b"])),
        "{selector:?} {stated:?}"
    );
    ensure!(
        DECLARED
            .iter()
            .all(|(_, _, shape, _)| SHAPES.contains(shape)),
        "a declared shape is unknown"
    );
    Ok(())
}

fn selftest() -> Report {
    match selftest_checks() {
        Ok(()) => {
            let mut report = Report::default();
            report.out("lane-build-restore selftest: OK");
            report
        }
        Err(failure) => Report::refused(format!("lane-build-restore selftest: FAIL -- {failure}")),
    }
}

/// The gate.
pub struct LaneBuildRestoreGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneBuildRestoreGate;

impl Gate for LaneBuildRestoreGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify lane_build_restore_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--check", RUN_CI]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, RUN_CI),
            Err(e) => {
                let mut report = Report::default();
                report.err(format!("  Layer C0f FAIL: cannot read {RUN_CI}: {e}"));
                report.code = 2;
                report
            }
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: `--selftest` alone, or `--check` and at most one path.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [only] if only == "--selftest" => self.selftest(cx),
            [mode] if mode == "--check" => self.check(cx),
            [mode, path] if mode == "--check" => match cx.corpus() {
                Ok(corpus) => check(corpus, path),
                Err(e) => {
                    let mut report = Report::default();
                    report.err(format!("  Layer C0f FAIL: cannot read {path}: {e}"));
                    report.code = 2;
                    report
                }
            },
            _ => {
                let mut report = Report::default();
                report.err(USAGE_DOC);
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "lane_build_restore_gate");
    }

    #[test]
    fn lane_build_restore_gate_selftest_holds() {
        assert_eq!(selftest_checks(), Ok(()));
    }

    #[test]
    fn lane_build_restore_gate_reports_a_drifted_restore_over_a_corpus() {
        let script = "layer_z_zenohd_interop() {\n    \
            cargo build -p wz-ap-demo --features session-extqos,session-extshm\n    \
            cargo build -p wz-ap-demo --features session-extqos\n}\n";
        let corpus = Corpus::in_memory([("scripts/run-ci.sh", script)]);
        let report = check(&corpus, "scripts/run-ci.sh");
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .contains("layer_z_zenohd_interop / wz-ap-demo opens with one feature statement"));
        assert!(report.stderr.contains("declared but builds no two"));
    }

    #[test]
    fn lane_build_restore_gate_reads_a_build_spelled_through_a_cargo_wrapper() {
        let script = "layer_x() {\n    \
            _x_cargo() {\n        (cd crates && cargo \"$@\")\n    }\n    \
            _x_quiet() {\n        (cd crates && cargo \"$@\" --quiet)\n    }\n    \
            _runci_leg a -- _x_cargo build -p p --features a --quiet\n    \
            _runci_leg b --after a -- _x_cargo build -p p --features b\n    \
            _x_quiet build -p q --features a\n    \
            _x_quiet build -p q --features b\n}\n";
        // Red if a wrapper that forwards cargo is not read, or one that adds words is.
        assert_eq!(
            cargo_wrappers(script).into_iter().collect::<Vec<_>>(),
            ["_x_cargo"]
        );
        let found = builds(script);
        let keys: Vec<(&str, &str, usize)> = found
            .iter()
            .map(|((f, p, _), seq)| (f.as_str(), p.as_str(), distinct(seq)))
            .collect();
        assert_eq!(keys, [("layer_x", "p", 2)]);
    }

    #[test]
    fn lane_build_restore_gate_names_a_missing_script_as_python_does() {
        let corpus = Corpus::in_memory([("x", "")]);
        let report = check(&corpus, "nope.sh");
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                2,
                "  Layer C0f FAIL: cannot read nope.sh: [Errno 2] No such file or directory: \
                 'nope.sh'\n"
            )
        );
    }

    #[test]
    fn lane_build_restore_gate_refuses_a_population_of_nothing() {
        let report = judge_text("layer_a() {\n    cargo build -p x\n}\n");
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("read 0 stating build group(s)"));
    }
}
