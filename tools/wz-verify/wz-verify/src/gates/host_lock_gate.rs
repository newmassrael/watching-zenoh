// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `host-lock`: a crate the cooperative C ABI links holds the host's lock (`wz-host-sync`), never
//! `std`'s.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh host_lock_gate`. It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A crate the cooperative C ABI links holds the host's lock (`wz-host-sync`'s `Mutex`, `Condvar`
//! and `RwLock`), never `std`'s, because `std` boxes its lock on first take on hosts where the lock
//! is a pthread object, and the library takes no memory once a session is open. The population is
//! the union of what `cargo tree -e normal` resolves for `wz-capi-pico` under its cooperative
//! documentation sets, the host's and the Zephyr image's: their `src/**.rs` without what exists
//! only in a test build. A name of `std`'s lock outside the one file that chooses it is a finding.
//!
//! # Differences from the script
//!
//! 1. A crate's sources are the tracked `.rs` files under its `src`, where the script walks the
//!    disk; a crate with none is "no source directory".
//! 2. The workspace's metadata is [`cargo_workspaces::metadata`] of `crates`, as the script asks
//!    `cargo_workspaces.metadata` for it, and the trees are the corpus's `cargo tree` runs, each
//!    answered once per process.
//! 3. The selftest's fixture workspace is an in-memory tree whose metadata names its manifests
//!    relative to the root.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde_json::{json, Value};
use wz_corpus::py::{self, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::doc_feature_sets::documentation_sets;
use crate::gates::rust_comments::strip_comments;
use crate::gates::subsystem_spawn_gate::{cfg_test_files, cfg_test_spans};
use crate::pylib::cargo_workspaces;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// The library whose graph is the population.
pub(crate) const LIBRARY: &str = "wz-capi-pico";
/// Its documentation sets that are the cooperative engine's, one a system.
const FEATURE_SETS: [&str; 2] = ["host", "zephyr"];
/// The crate the lock comes from; a population without it measured nothing.
const DOOR: &str = "wz-host-sync";

/// A file allowed to name `std`'s lock: its path, how many places, and the reason.
type Allowed = [(&'static str, usize, &'static str)];

const ALLOWED: &Allowed = &[
    (
        "crates/wz-host-sync/src/model.rs",
        1,
        "the model checker of a build with the `model` feature, which only a crate's tests turn \
         on: the state of the schedule it searches is held under `std`'s lock and condition \
         variable, outside the threads it schedules, whose locks are the crate's own",
    ),
    (
        "crates/wz-session-core/src/session_actions.rs",
        1,
        "the link set of `transport-multilink` (`LinkSet`, the one name every route borrows), \
         which only the tokio runtime builds (it needs `std` and an RSA handshake): the \
         cooperative C ABI's graph never selects the feature",
    ),
];

const STD_SYNC: &str = r"(?<![\w])std\s*::\s*sync";
const LOCKS: &str = r"(?:Mutex|Condvar|RwLock|Barrier)\b";
/// The inside of a brace, one level of nested braces allowed.
const BRACED: &str = r"(?:[^{}]|\{[^{}]*\})";

/// What names `std`'s lock, or hides that a later line does.
static PATTERNS: LazyLock<Vec<Re>> = LazyLock::new(|| {
    [
        format!(r"{STD_SYNC}\s*::\s*{LOCKS}"),
        format!(r"{STD_SYNC}\s*::\s*\{{{BRACED}*?\b{LOCKS}{BRACED}*\}}"),
        format!(r"{STD_SYNC}\s+as\s+[A-Za-z_]\w*"),
        format!(r"{STD_SYNC}\s*::\s*\{{{BRACED}*?\bself\b{BRACED}*\}}"),
        format!(r"{STD_SYNC}\s*::\s*\*"),
        format!(r"\buse\s+{STD_SYNC}\s*;"),
    ]
    .iter()
    .map(|p| Re::new(p, pyre::NONE))
    .collect()
});

fn packages(meta: &Value) -> &[Value] {
    meta.get("packages")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

fn text_of<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The features of each of `LIBRARY`'s `FEATURE_SETS` documentation sets.
fn library_feature_sets(meta: &Value) -> Result<Vec<Vec<String>>, String> {
    let Some(package) = packages(meta)
        .iter()
        .find(|p| text_of(p, "name") == LIBRARY)
    else {
        return Err(format!(
            "{LIBRARY} is not a workspace member; nothing was measured"
        ));
    };
    let sets: BTreeMap<String, Vec<String>> = documentation_sets(&J::from_serde(package))
        .map_err(|e| format!("{LIBRARY}'s documentation sets: {e}"))?
        .into_iter()
        .collect();
    if let Some(missing) = FEATURE_SETS.iter().find(|name| !sets.contains_key(**name)) {
        return Err(format!(
            "{LIBRARY} declares no `{missing}` documentation set"
        ));
    }
    Ok(FEATURE_SETS
        .iter()
        .map(|name| sets[*name].clone())
        .collect())
}

/// `cargo tree` of `LIBRARY`'s normal dependencies under `features`, one package a line.
fn library_tree(corpus: &Corpus, features: &[String]) -> Result<String, String> {
    let joined = features.join(",");
    let mut args = vec![
        // An answer the machine keeps while no manifest moves.
        "--locked",
        "-p",
        LIBRARY,
        "-e",
        "normal",
        "--prefix",
        "none",
        "-f",
        "{p}",
        "--no-default-features",
    ];
    if !features.is_empty() {
        args.extend(["--features", joined.as_str()]);
    }
    let run = corpus.cargo_tree("", &args).map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let rc = run.code.map_or("None".to_string(), |c| c.to_string());
        let head: String = py::strip(&run.stderr).chars().take(400).collect();
        return Err(format!("`cargo tree` failed (rc={rc}): {head}"));
    }
    Ok(run.stdout.clone())
}

/// The `library_tree` of every cooperative set, one after the other: the union of the graphs.
pub(crate) fn cooperative_tree(corpus: &Corpus, meta: &Value) -> Result<String, String> {
    let mut out = String::new();
    for features in library_feature_sets(meta)? {
        out.push_str(&library_tree(corpus, &features)?);
    }
    Ok(out)
}

/// A path of the metadata as a path of the tree: relative to the corpus's root.
fn tree_path(corpus: &Corpus, path: &str) -> String {
    let root = corpus.root().map(|r| r.display().to_string());
    match root.and_then(|root| path.strip_prefix(&format!("{root}/")).map(str::to_string)) {
        Some(rel) => rel,
        None => path.to_string(),
    }
}

/// `{crate: its src directory}` of the workspace members `tree` names, by name.
fn population(
    corpus: &Corpus,
    meta: &Value,
    tree: &str,
) -> Result<BTreeMap<String, String>, String> {
    let ids: Vec<&str> = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let named: Vec<&str> = tree
        .lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect();
    let mut crates = BTreeMap::new();
    for package in packages(meta) {
        if !ids.contains(&text_of(package, "id")) {
            continue;
        }
        let name = text_of(package, "name");
        let manifest = text_of(package, "manifest_path");
        let src = match manifest.rsplit_once('/') {
            Some((dir, _)) => format!("{dir}/src"),
            None => "src".to_string(),
        };
        if named.contains(&name) {
            crates.insert(name.to_string(), tree_path(corpus, &src));
        }
    }
    if !crates.contains_key(DOOR) {
        return Err(format!(
            "{LIBRARY}'s graph does not reach {DOOR}; nothing was measured"
        ));
    }
    Ok(crates)
}

/// A place production code names `std`'s lock: path, line, the text.
type Place = (String, usize, String);

/// Every place production code of `crates` names `std`'s lock or hides that it does.
fn places(corpus: &Corpus, crates: &BTreeMap<String, String>) -> Result<Vec<Place>, String> {
    let mut found = Vec::new();
    for (name, src) in crates {
        let prefix = format!("{src}/");
        let mut files: Vec<&str> = corpus
            .files_in(&[format!("{prefix}**/*.rs")])
            .map(|f| f.path())
            .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
            .collect();
        if files.is_empty() {
            return Err(format!("{name}: no source directory at {src}"));
        }
        files.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        let test_only = cfg_test_files(corpus, &files);
        for path in files {
            if test_only.contains(path) {
                continue;
            }
            let text = match corpus.read(path) {
                Ok(Some(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
                Ok(None) => continue,
                Err(e) => return Err(format!("{path}: {e}")),
            };
            let stripped = strip_comments(&text, true);
            let skip = cfg_test_spans(&stripped);
            let mut seen = Vec::new();
            for pattern in PATTERNS.iter() {
                for m in pattern.finditer(&stripped) {
                    let at = m.start();
                    if seen.contains(&at) || skip.iter().any(|(a, b)| (*a..=*b).contains(&at)) {
                        continue;
                    }
                    seen.push(at);
                    let line = stripped[..at].matches('\n').count() + 1;
                    let words: Vec<&str> = m.whole().split_whitespace().collect();
                    found.push((path.to_string(), line, words.join(" ")));
                }
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The findings against `allowed`, the population's size and how many places were found.
fn grade(
    corpus: &Corpus,
    meta: &Value,
    tree: &str,
    allowed: &[(&str, usize, &str)],
) -> Result<(Vec<String>, usize, usize), String> {
    let mut findings = Vec::new();
    for (rel, _, reason) in allowed {
        if py::strip(reason).is_empty() {
            findings.push(format!("the allowed file {rel} states no reason"));
        }
    }
    let crates = population(corpus, meta, tree)?;
    let found = places(corpus, &crates)?;
    let mut counted: BTreeMap<&str, usize> = BTreeMap::new();
    for (rel, line, text) in &found {
        if let Some((allowed_rel, _, _)) = allowed.iter().find(|(a, _, _)| a == rel) {
            *counted.entry(*allowed_rel).or_default() += 1;
            continue;
        }
        findings.push(format!(
            "{rel}:{line} names `std`'s lock ({text}); hold `wz_host_sync::{{Mutex, Condvar, \
             RwLock}}` (or `wz_platform::os`'s), which takes no memory when first taken on any \
             host, where `std`'s boxes a pthread object on macOS"
        ));
    }
    let mut by_path: Vec<(&str, usize)> =
        allowed.iter().map(|(rel, want, _)| (*rel, *want)).collect();
    by_path.sort();
    for (rel, want) in by_path {
        let have = counted.get(rel).copied().unwrap_or(0);
        if have > want {
            findings.push(format!(
                "the allowed file {rel} names `std`'s lock in {have} places and the list allows \
                 {want}: a lock past the door"
            ));
        } else if have < want {
            findings.push(format!(
                "the allowed file {rel} names `std`'s lock in {have} places and the list allows \
                 {want}; lower its count, or take it off ALLOWED at 0"
            ));
        }
    }
    Ok((findings, crates.len(), found.len()))
}

fn check(corpus: &Corpus) -> Report {
    let graded = cargo_workspaces::metadata(corpus, "crates").and_then(|run| {
        let meta = run.json()?;
        let tree = cooperative_tree(corpus, meta)?;
        grade(corpus, meta, &tree, ALLOWED)
    });
    let (findings, crates, found) = match graded {
        Ok(graded) => graded,
        Err(e) => return Report::refused(format!("host-lock: FAIL -- cannot grade: {e}")),
    };
    let mut report = Report::default();
    if !findings.is_empty() {
        report.err("host-lock: FAIL");
        for line in &findings {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "host-lock: OK -- {crates} crate(s) the cooperative C ABI links, {found} place(s) naming \
         `std`'s lock, each counted in one of {} allowed file(s)",
        ALLOWED.len()
    ));
    report
}

const DOOR_SRC: &str = "pub struct Mutex<T>(std::sync::Mutex<T>);\n";
const SHELL: &str = concat!(
    "use std::sync::{Arc, OnceLock};\n",
    "use std::sync::atomic::{AtomicBool, Ordering};\n",
    "use wz_host_sync::{Mutex, MutexGuard};\n",
    "// std::sync::Mutex in a comment is prose.\n",
    "pub fn quoted() -> &'static str {\n    \"std::sync::Mutex\"\n}\n",
    "pub fn guard(m: &std::sync::MutexGuard<'_, u8>) -> u8 {\n    **m\n}\n",
    "#[cfg(test)]\nmod tests {\n    use std::sync::{Condvar, Mutex};\n}\n",
    "#[cfg(all(feature = \"x\", test))]\nmod more;\n"
);
const TEST_FILE: &str = "use std::sync::Mutex;\n";

/// A fixture workspace: its tree, the metadata it reads as and the tree of the library.
fn fixture(door: &str, shell_extra: &str, door_in_tree: bool) -> (Corpus, Value, String) {
    let shell = format!("{SHELL}{shell_extra}");
    let corpus = Corpus::in_memory([
        (
            format!("crates/{DOOR}/src/lib.rs"),
            "mod std_lock;\n".to_string(),
        ),
        (format!("crates/{DOOR}/src/std_lock.rs"), door.to_string()),
        ("crates/shell/src/lib.rs".to_string(), shell),
        (
            "crates/shell/src/more.rs".to_string(),
            TEST_FILE.to_string(),
        ),
        (
            "crates/tokio-only/src/lib.rs".to_string(),
            "static L: std::sync::Mutex<()> = std::sync::Mutex::new(());\n".to_string(),
        ),
    ]);
    let package = |name: &str| {
        json!({"name": name, "id": format!("{name} 0.1.0"),
               "manifest_path": format!("crates/{name}/Cargo.toml"), "dependencies": []})
    };
    let names = [DOOR, "shell", "tokio-only"];
    let meta = json!({
        "packages": names.iter().map(|n| package(n)).collect::<Vec<_>>(),
        "workspace_members": names.iter().map(|n| format!("{n} 0.1.0")).collect::<Vec<_>>(),
    });
    let mut lines = vec![
        format!("{LIBRARY} v0.1.0 (/x)"),
        "shell v0.1.0 (/x)".to_string(),
    ];
    if door_in_tree {
        lines.push(format!("{DOOR} v0.1.0 (/x)"));
        lines.push(format!("{DOOR} v0.1.0 (/x) (*)"));
    }
    (corpus, meta, lines.join("\n"))
}

/// A row: its name, the door's source, what the shell adds, and a substring its one finding
/// carries (none for no finding).
type Row = (&'static str, &'static str, &'static str, Option<String>);

fn rows() -> Vec<Row> {
    let shell = "crates/shell/src/lib.rs";
    let at = SHELL.matches('\n').count() + 1;
    let line = format!("{shell}:{at} ");
    let door_more: &'static str = concat!(
        "pub struct Mutex<T>(std::sync::Mutex<T>);\n",
        "pub struct Condvar(std::sync::Condvar);\n"
    );
    let some = |s: &str| Some(s.to_string());
    vec![
        ("agrees", DOOR_SRC, "", None),
        (
            "a path",
            DOOR_SRC,
            "static L: std::sync::Mutex<u8> = todo!();\n",
            Some(line.clone()),
        ),
        (
            "a use",
            DOOR_SRC,
            "use std::sync::Condvar;\n",
            some("(std::sync::Condvar)"),
        ),
        (
            "a leading root",
            DOOR_SRC,
            "use ::std::sync::RwLock;\n",
            some("(std::sync::RwLock)"),
        ),
        (
            "a barrier",
            DOOR_SRC,
            "use std::sync::Barrier;\n",
            some("(std::sync::Barrier)"),
        ),
        (
            "a use tree",
            DOOR_SRC,
            "use std::sync::{Arc, Mutex};\n",
            some("(std::sync::{Arc, Mutex})"),
        ),
        (
            "a nested use tree",
            DOOR_SRC,
            "use std::sync::{\n    atomic::{AtomicU8, Ordering},\n    RwLock,\n};\n",
            Some(line),
        ),
        (
            "a rename",
            DOOR_SRC,
            "use std::sync as s;\n",
            some("(std::sync as s)"),
        ),
        (
            "a rename in a use tree",
            DOOR_SRC,
            "use std::sync::{self as s, Arc};\n",
            some("(std::sync::{self as s, Arc})"),
        ),
        (
            "a glob",
            DOOR_SRC,
            "use std::sync::*;\n",
            some("(std::sync::*)"),
        ),
        (
            "the module",
            DOOR_SRC,
            "use std::sync;\n",
            some("(use std::sync;)"),
        ),
        (
            "one more in the door",
            door_more,
            "",
            some("in 2 places and the list allows 1: a lock past the door"),
        ),
        (
            "the door no longer names it",
            "pub struct Mutex<T>(T);\n",
            "",
            some("in 0 places and the list allows 1;"),
        ),
    ]
}

fn list_repr(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| py::py_repr_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

/// The failures of the fixture rows and of the refused inputs, and how many rows there are.
fn fixture_failures() -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let allowed = [("crates/wz-host-sync/src/std_lock.rs", 1, "the door")];
    let rows = rows();
    for (name, door, extra, want) in &rows {
        let (corpus, meta, tree) = fixture(door, extra, true);
        let (findings, crates, found) = match grade(&corpus, &meta, &tree, &allowed) {
            Ok(graded) => graded,
            Err(e) => {
                failures.push(format!("{name}: cannot grade: {e}"));
                continue;
            }
        };
        match want {
            None => {
                if !findings.is_empty() {
                    failures.push(format!(
                        "{name}: want no finding, got {}",
                        list_repr(&findings)
                    ));
                }
                if (crates, found) != (2, 1) {
                    failures.push(format!(
                        "{name}: want 2 crates and the door's 1 place, got {crates} and {found}"
                    ));
                }
            }
            Some(want) if findings.len() != 1 || !findings[0].contains(want.as_str()) => {
                failures.push(format!(
                    "{name}: want one finding carrying {}, got {}",
                    py::py_repr_str(want),
                    list_repr(&findings)
                ));
            }
            Some(_) => {}
        }
    }
    let (corpus, meta, tree) = fixture(DOOR_SRC, "", false);
    if grade(&corpus, &meta, &tree, &allowed).is_ok() {
        failures.push("a graph without the door is graded; it measured nothing".to_string());
    }
    let (corpus, meta, tree) = fixture(DOOR_SRC, "", true);
    let with_shell = [allowed[0], ("crates/shell/src/lib.rs", 0, " ")];
    let findings = grade(&corpus, &meta, &tree, &with_shell)
        .map(|g| g.0)
        .unwrap_or_default();
    if !findings.iter().any(|f| f.contains("states no reason")) {
        failures.push(format!(
            "an allowed file with no reason is refused, got {}",
            list_repr(&findings)
        ));
    }
    (failures, rows.len())
}

/// The failures of `ALLOWED` against the tree.
fn allowed_failures(corpus: &Corpus) -> Vec<String> {
    let mut failures = Vec::new();
    for (rel, count, reason) in ALLOWED {
        if corpus.file(rel).is_none() {
            failures.push(format!("ALLOWED names {rel}, which is not a file"));
        }
        if *count < 1 {
            failures.push(format!(
                "ALLOWED entry {rel} allows no place; take it off the list"
            ));
        }
        if py::strip(reason).is_empty() {
            failures.push(format!("ALLOWED entry {rel} states no reason"));
        }
    }
    failures
}

fn selftest(corpus: &Corpus) -> Report {
    let (mut failures, rows) = fixture_failures();
    failures.extend(allowed_failures(corpus));
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in &failures {
            report.err(format!("host-lock: SELFTEST FAIL -- {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "host-lock: selftest OK -- {rows} fixture rows and the refused inputs"
    ));
    report
}

struct HostLock;

pub const GATE: &dyn Gate = &HostLock;

impl Gate for HostLock {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify host_lock_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("host-lock: FAIL -- cannot grade: {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => selftest(corpus),
            Err(e) => Report::refused(format!("host-lock: SELFTEST FAIL -- {e}")),
        }
    }

    /// The script's own argv reading: exactly one of the two modes.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report::refused(format!(
                    "usage: {} --check | --selftest (a mode is required; there is no default)",
                    prog(self)
                ));
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "host_lock_gate");
    }

    #[test]
    fn host_lock_gate_fixture_rows_hold() {
        let (failures, rows) = fixture_failures();
        assert!(failures.is_empty(), "{failures:#?}");
        assert_eq!(rows, 13);
    }

    #[test]
    fn host_lock_gate_names_a_place_with_its_line_and_text() {
        let (corpus, meta, tree) = fixture(DOOR_SRC, "use std::sync::{Arc,\n    Mutex};\n", true);
        let allowed = [("crates/wz-host-sync/src/std_lock.rs", 1, "the door")];
        let (findings, crates, found) = grade(&corpus, &meta, &tree, &allowed).unwrap();
        assert_eq!((crates, found), (2, 2));
        assert_eq!(
            findings,
            [concat!(
                "crates/shell/src/lib",
                ".rs:17 names `std`'s lock (std::sync::{Arc, Mutex}); ",
                "hold `wz_host_sync::{Mutex, Condvar, RwLock}` (or `wz_platform::os`'s), which ",
                "takes no memory when first taken on any host, where `std`'s boxes a pthread ",
                "object on macOS"
            )]
        );
    }

    #[test]
    fn host_lock_gate_holds_its_allowed_files_to_the_tree() {
        let corpus = Corpus::in_memory([
            ("crates/wz-host-sync/src/model.rs", ""),
            ("crates/wz-session-core/src/session_actions.rs", ""),
        ]);
        assert!(allowed_failures(&corpus).is_empty());
        let empty = Corpus::in_memory([("README.md", "")]);
        assert_eq!(allowed_failures(&empty).len(), 2);
        let report = selftest(&corpus);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "host-lock: selftest OK -- 13 fixture rows and the refused inputs\n"
        );
    }

    #[test]
    fn host_lock_gate_reads_the_population_from_the_metadata_and_the_tree() {
        let (corpus, meta, tree) = fixture(DOOR_SRC, "", true);
        let crates = population(&corpus, &meta, &tree).unwrap();
        assert_eq!(
            crates.into_iter().collect::<Vec<_>>(),
            [
                ("shell".to_string(), "crates/shell/src".to_string()),
                (DOOR.to_string(), format!("crates/{DOOR}/src")),
            ]
        );
        let meta = json!({"packages": [{"name": "other"}]});
        assert_eq!(
            library_feature_sets(&meta).unwrap_err(),
            "wz-capi-pico is not a workspace member; nothing was measured"
        );
    }

    #[test]
    fn host_lock_gate_names_its_usage() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify host_lock_gate --check | --selftest (a mode is required; there is no \
             default)\n"
        );
    }
}
