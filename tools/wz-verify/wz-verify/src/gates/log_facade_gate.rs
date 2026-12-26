// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `log-facade`: a crate a library without a logger can link reaches the `log` facade only through
//! the session core's diagnostics (`wz_session_core::diag`).
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh log_facade_gate`. It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A crate that a library without a logger can link reaches the `log` facade only through the
//! session core's diagnostics (`diag_error!`, `diag_warn!`, `diag_info!`, `diag_debug!`), which
//! compile to nothing without `wz-session-core`'s `log` feature. The population is every member of
//! the `crates` workspace but `EXEMPT`, whose rows must be a host's alone (outside the graphs
//! `host_lock_gate` reads, and calling the facade): their `src/**.rs` without what exists only in a
//! test build, and their manifests' normal dependencies. A facade macro called by its path, an
//! import from the facade, or a dependency on `log` outside `ALLOWED` is a finding.
//!
//! # Differences from the script
//!
//! The ones of `host_lock_gate`'s port, whose metadata and trees this reads:
//!
//! 1. A crate's sources are the tracked `.rs` files under its `src`, where the script walks the
//!    disk; a crate with none is "no source directory".
//! 2. The workspace's metadata and the library's trees are the corpus's `cargo` runs.
//! 3. The selftest's fixture workspace is an in-memory tree whose metadata names its manifests
//!    relative to the root.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde_json::{json, Value};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::host_lock_gate::{cooperative_tree, LIBRARY};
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

/// The crate whose diagnostics are the door; a workspace without it measured nothing.
const DOOR: &str = "wz-session-core";

/// A file allowed to name the facade: its path, how many places, and the reason.
type AllowedFiles = [(&'static str, usize, &'static str)];
/// A crate and the reason it is listed.
type Reasons = [(&'static str, &'static str)];

const ALLOWED: &AllowedFiles = &[(
    "crates/wz-session-core/src/diag.rs",
    1,
    "the door: the re-export the diagnostic macros expand through, compiled only with the \
     crate's `log` feature",
)];

/// The crates that may name the facade as a dependency of their own.
const LOG_DEPENDENCY: &Reasons = &[(
    "wz-session-core",
    "the door's facade; not optional because the statechart runtime the session machines run on \
     names it unconditionally, so an optional edge would leave out nothing (its Cargo.toml says \
     so)",
)];

/// The host crates that call the facade directly, no library without a logger linking them.
const EXEMPT: &Reasons = &[
    (
        "wz-admin",
        "the admin space of the tokio runtime's router and node",
    ),
    (
        "wz-ap-demo",
        "the application processor demo binary, which installs its own logger",
    ),
    (
        "wz-e2e-admin-probe",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-declare-observer",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-harness",
        "the harness of the end-to-end test binaries, which installs their logger",
    ),
    (
        "wz-e2e-liveliness",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-liveliness-token",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-pubsub",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-queryable",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    (
        "wz-e2e-zget",
        "an end-to-end test binary whose log lines are what its lane reads",
    ),
    ("wz-host-net", "the host network layer of the tokio runtime"),
    ("wz-replay", "the capture replayer's live mode, a host tool"),    (
        "wz-runtime-tokio",
        "the tokio runtime, whose hosts install a logger",
    ),
    (
        "wz-storage",
        "the storage plane of the tokio runtime's router",
    ),
    (
        "wz-storage-host",
        "the drivers of a storage hosted by a program on the Rust API",
    ),
    (
        "wz-storage-filesystem",
        "the filesystem volume, which reports a key it refuses and a file it cannot read",
    ),
    (
        "wz-storage-volumes",
        "the volumes every host of the storage manager resolves, a loaded one reporting a row it could not take",
    ),
];

/// What names the facade, or hides that a later line does.
static PATTERNS: LazyLock<[Re; 3]> = LazyLock::new(|| {
    [
        Re::new(
            r"(?<![\w:])(?:::\s*)?log\s*::\s*[A-Za-z_]\w*\s*!",
            pyre::NONE,
        ),
        Re::new(r"\buse\s+(?:::\s*)?log\b", pyre::NONE),
        Re::new(r"\bextern\s+crate\s+log\b", pyre::NONE),
    ]
});
/// A module of the file's own named like the facade, which `log::` there names instead.
static OWN_MODULE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bmod\s+log\s*[;{]", pyre::NONE));

fn text_of<'v>(value: &'v Value, key: &str) -> &'v str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `{crate: its package}` of the workspace members.
fn members(meta: &Value) -> Result<BTreeMap<String, &Value>, String> {
    let ids: Vec<&str> = meta
        .get("workspace_members")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let found: BTreeMap<String, &Value> = meta
        .get("packages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter(|p| ids.contains(&text_of(p, "id")))
        .map(|p| (text_of(p, "name").to_string(), p))
        .collect();
    if !found.contains_key(DOOR) {
        return Err(format!(
            "{DOOR} is not a workspace member; nothing was measured"
        ));
    }
    Ok(found)
}

/// The packages a `cargo tree --prefix none` listing names.
fn library_crates(tree: &str) -> Vec<&str> {
    tree.lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

/// A package's `src` directory, as a path of the tree.
fn src_of(corpus: &Corpus, package: &Value) -> String {
    let manifest = text_of(package, "manifest_path");
    let src = match manifest.rsplit_once('/') {
        Some((dir, _)) => format!("{dir}/src"),
        None => "src".to_string(),
    };
    let root = corpus.root().map(|r| format!("{}/", r.display()));
    match root.and_then(|root| src.strip_prefix(&root).map(str::to_string)) {
        Some(rel) => rel,
        None => src,
    }
}

/// A place production code names the facade: path, line, the text.
type Place = (String, usize, String);

/// Every place production code under `src` names the facade or hides that it does.
fn places(corpus: &Corpus, src: &str) -> Result<Vec<Place>, String> {
    let prefix = format!("{src}/");
    let mut files: Vec<&str> = corpus
        .files_in(&[format!("{prefix}**/*.rs")])
        .map(|f| f.path())
        .filter(|p| p.starts_with(&prefix) && p.ends_with(".rs"))
        .collect();
    if files.is_empty() {
        return Err(format!("no source directory at {src}"));
    }
    files.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    let test_only = cfg_test_files(corpus, &files);
    let mut found = Vec::new();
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
        if OWN_MODULE.search(&stripped).is_some() {
            continue;
        }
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
    found.sort();
    Ok(found)
}

/// Whether a package names the facade as a normal dependency, optional or not, on any target.
fn names_facade(package: &Value) -> bool {
    package
        .get("dependencies")
        .and_then(Value::as_array)
        .is_some_and(|deps| {
            deps.iter()
                .any(|d| text_of(d, "name") == "log" && d.get("kind").is_none_or(Value::is_null))
        })
}

/// The three lists a grade is held against.
struct Lists<'a> {
    allowed: &'a [(&'a str, usize, &'a str)],
    exempt: &'a [(&'a str, &'a str)],
    log_dependency: &'a [(&'a str, &'a str)],
}

/// The findings, how many crates were graded and how many places were found in them.
fn grade(
    corpus: &Corpus,
    meta: &Value,
    tree: &str,
    lists: &Lists,
) -> Result<(Vec<String>, usize, usize), String> {
    let mut findings = Vec::new();
    let allowed_reasons: Vec<(&str, &str)> = lists
        .allowed
        .iter()
        .map(|(rel, _, why)| (*rel, *why))
        .collect();
    for (what, entries) in [
        ("allowed file", allowed_reasons.as_slice()),
        ("exempt crate", lists.exempt),
        ("allowed dependency of", lists.log_dependency),
    ] {
        for (name, reason) in entries {
            if py::strip(reason).is_empty() {
                findings.push(format!("the {what} {name} states no reason"));
            }
        }
    }
    let crates = members(meta)?;
    let in_library = library_crates(tree);
    if !in_library.contains(&DOOR) {
        return Err(format!(
            "the library's graph does not reach {DOOR}; nothing was measured"
        ));
    }
    let is_exempt = |name: &str| lists.exempt.iter().any(|(e, _)| *e == name);
    let mut exempt: Vec<&str> = lists.exempt.iter().map(|(name, _)| *name).collect();
    exempt.sort();
    for name in exempt {
        let Some(package) = crates.get(name) else {
            findings.push(format!("the exempt crate {name} is not a workspace member"));
            continue;
        };
        if in_library.contains(&name) {
            findings.push(format!(
                "the exempt crate {name} is in the cooperative C ABI's graph, so a library \
                 without a logger compiles its facade calls; call `wz_session_core::diag_warn!` \
                 or a sibling (`diag_error!`, `diag_info!`, `diag_debug!`) and take it off \
                 EXEMPT"
            ));
        }
        if places(corpus, &src_of(corpus, package))?.is_empty() {
            findings.push(format!(
                "the exempt crate {name} names the facade nowhere; take it off EXEMPT"
            ));
        }
    }
    let graded: Vec<(&String, &&Value)> = crates.iter().filter(|(n, _)| !is_exempt(n)).collect();
    let mut found = Vec::new();
    for (name, package) in &graded {
        found.extend(places(corpus, &src_of(corpus, package))?);
        let listed = lists.log_dependency.iter().any(|(d, _)| d == name);
        if names_facade(package) {
            if !listed {
                findings.push(format!(
                    "{name} names `log` as a dependency of its own; its diagnostics go through \
                     {DOOR}'s (`diag`), whose `log` feature a build that wants records turns on"
                ));
            }
        } else if listed {
            findings.push(format!(
                "the allowed dependency of {name} is no longer named; take it off LOG_DEPENDENCY"
            ));
        }
    }
    let mut dependencies: Vec<&str> = lists.log_dependency.iter().map(|(n, _)| *n).collect();
    dependencies.sort();
    for name in dependencies {
        if !graded.iter().any(|(g, _)| g.as_str() == name) {
            findings.push(format!(
                "the allowed dependency of {name} names no graded crate"
            ));
        }
    }
    let mut counted: BTreeMap<&str, usize> = BTreeMap::new();
    for (rel, line, text) in &found {
        if let Some((allowed_rel, _, _)) = lists.allowed.iter().find(|(a, _, _)| a == rel) {
            *counted.entry(*allowed_rel).or_default() += 1;
            continue;
        }
        findings.push(format!(
            "{rel}:{line} names the `log` facade ({text}); write \
             `wz_session_core::diag_warn!` or a sibling (`diag_error!`, `diag_info!`, \
             `diag_debug!`), which a build without `wz-session-core/log` compiles to nothing"
        ));
    }
    let mut by_path: Vec<(&str, usize)> = lists
        .allowed
        .iter()
        .map(|(rel, want, _)| (*rel, *want))
        .collect();
    by_path.sort();
    for (rel, want) in by_path {
        let have = counted.get(rel).copied().unwrap_or(0);
        if have > want {
            findings.push(format!(
                "the allowed file {rel} names the facade in {have} places and the list allows \
                 {want}: a call past the door"
            ));
        } else if have < want {
            findings.push(format!(
                "the allowed file {rel} names the facade in {have} places and the list allows \
                 {want}; lower its count, or take it off ALLOWED at 0"
            ));
        }
    }
    Ok((findings, graded.len(), found.len()))
}

const LISTS: Lists = Lists {
    allowed: ALLOWED,
    exempt: EXEMPT,
    log_dependency: LOG_DEPENDENCY,
};

fn check(corpus: &Corpus) -> Report {
    let graded = cargo_workspaces::metadata(corpus, "crates").and_then(|run| {
        let meta = run.json()?;
        let tree = cooperative_tree(corpus, meta)?;
        grade(corpus, meta, &tree, &LISTS)
    });
    let (findings, crates, found) = match graded {
        Ok(graded) => graded,
        Err(e) => return Report::refused(format!("log-facade: FAIL -- cannot grade: {e}")),
    };
    let mut report = Report::default();
    if !findings.is_empty() {
        report.err("log-facade: FAIL");
        for line in &findings {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "log-facade: OK -- {crates} crate(s) graded, {found} place(s) naming the facade, each \
         counted in one of {} allowed file(s); {} host crate(s) exempt",
        ALLOWED.len(),
        EXEMPT.len()
    ));
    report
}

const DIAG_SRC: &str = concat!(
    "#[cfg(feature = \"log\")]\npub use log as __log;\n",
    "#[cfg(test)]\nmod tests {\n    fn on() -> bool {\n",
    "        log::log_enabled!(log::Level::Debug)\n    }\n}\n"
);
const SHELL: &str = concat!(
    "// log::warn!(\"a comment is prose\");\n",
    "pub fn quoted() -> &'static str {\n    \"log::warn!(x)\"\n}\n",
    "pub fn module() {\n    crate::log::emit();\n    wz_capi::event_log::emit!();\n}\n",
    "pub fn door() {\n    wz_session_core::diag_warn!(\"through the door\");\n}\n",
    "#[cfg(test)]\nmod tests {\n    use log::info;\n    fn t() {\n        log::warn!(\"a test\");\n",
    "    }\n}\n",
    "#[cfg(all(feature = \"x\", test))]\nmod more;\n"
);
const TEST_FILE: &str = "pub fn t() {\n    log::debug!(\"a test file\");\n}\n";
const HOST_SRC: &str = "pub fn host() {\n    log::info!(\"a host's line\");\n}\n";

/// A dependency of a fixture package: its name and kind (none for a normal one).
type Dep = (&'static str, Option<&'static str>);

/// The fixture's arguments, the script's keyword arguments.
#[derive(Clone)]
struct Fx {
    diag: &'static str,
    shell_extra: &'static str,
    shell_deps: &'static [Dep],
    door_deps: &'static [Dep],
    host: &'static str,
    host_in_tree: bool,
    door_in_tree: bool,
}

const FX: Fx = Fx {
    diag: DIAG_SRC,
    shell_extra: "",
    shell_deps: &[("log", Some("dev"))],
    door_deps: &[("log", None)],
    host: HOST_SRC,
    host_in_tree: false,
    door_in_tree: true,
};

/// A fixture workspace: the door, a shell the library reaches and a host crate off its graph.
fn fixture(fx: &Fx) -> (Corpus, Value, String) {
    let corpus = Corpus::in_memory([
        (
            format!("crates/{DOOR}/src/lib.rs"),
            "pub mod diag;\n".to_string(),
        ),
        (format!("crates/{DOOR}/src/diag.rs"), fx.diag.to_string()),
        (
            "crates/shell/src/lib.rs".to_string(),
            format!("{SHELL}{}", fx.shell_extra),
        ),
        (
            "crates/shell/src/more.rs".to_string(),
            TEST_FILE.to_string(),
        ),
        (
            "crates/host-only/src/lib.rs".to_string(),
            fx.host.to_string(),
        ),
    ]);
    let package = |name: &str, deps: &[Dep]| {
        let deps: Vec<Value> = deps
            .iter()
            .map(|(dep, kind)| json!({"name": dep, "kind": kind}))
            .collect();
        json!({"name": name, "id": format!("{name} 0.1.0"),
               "manifest_path": format!("crates/{name}/Cargo.toml"), "dependencies": deps})
    };
    let packages = [
        package(DOOR, fx.door_deps),
        package("shell", fx.shell_deps),
        package("host-only", &[("log", None)]),
    ];
    let ids: Vec<&str> = packages.iter().map(|p| text_of(p, "id")).collect();
    let meta = json!({"packages": packages, "workspace_members": ids});
    let mut lines = vec![
        format!("{LIBRARY} v0.1.0 (/x)"),
        "shell v0.1.0 (/x)".to_string(),
    ];
    if fx.door_in_tree {
        lines.push(format!("{DOOR} v0.1.0 (/x)"));
    }
    if fx.host_in_tree {
        lines.push("host-only v0.1.0 (/x)".to_string());
    }
    (corpus, meta, lines.join("\n"))
}

/// A row: its name, the fixture, and a substring its one finding carries (none for no finding).
type Row = (&'static str, Fx, Option<String>);

fn rows() -> Vec<Row> {
    let at = SHELL.matches('\n').count() + 1;
    let extra = |text: &'static str| Fx {
        shell_extra: text,
        ..FX
    };
    let some = |s: &str| Some(s.to_string());
    vec![
        ("agrees", FX, None),
        (
            "a macro by its path",
            extra("fn f() { log::warn!(\"x\"); }\n"),
            Some(format!("crates/shell/src/lib.rs:{at} ")),
        ),
        (
            "a leading root",
            extra("fn f() { ::log::debug!(\"x\"); }\n"),
            some("(::log::debug!)"),
        ),
        (
            "a spaced path",
            extra("fn f() { log :: info !(\"x\"); }\n"),
            some("(log :: info !)"),
        ),
        (
            "the facade's own check",
            extra("fn f() -> bool { log::log_enabled!(log::Level::Warn) }\n"),
            some("(log::log_enabled!)"),
        ),
        ("an import", extra("use log::warn;\n"), some("(use log)")),
        (
            "an import tree",
            extra("use log::{debug, warn};\n"),
            some("(use log)"),
        ),
        ("a rename", extra("use log as l;\n"), some("(use log)")),
        (
            "a rooted import",
            extra("use ::log::warn;\n"),
            some("(use ::log)"),
        ),
        (
            "the crate",
            extra("#[macro_use]\nextern crate log;\n"),
            some("(extern crate log)"),
        ),
        (
            "a module of its own",
            extra("mod log {\n    pub fn f() {}\n}\npub use log::f;\nfn g() { log::f(); }\n"),
            None,
        ),
        (
            "an import of a longer name",
            extra("use logos::Lexer;\n"),
            None,
        ),
        (
            "one more in the door",
            Fx {
                diag: concat!(
                    "#[cfg(feature = \"log\")]\npub use log as __log;\n",
                    "#[cfg(test)]\nmod tests {\n    fn on() -> bool {\n",
                    "        log::log_enabled!(log::Level::Debug)\n    }\n}\n",
                    "pub fn d() { log::warn!(\"past\"); }\n"
                ),
                ..FX
            },
            some("in 2 places and the list allows 1: a call past the door"),
        ),
        (
            "the door no longer names it",
            Fx {
                diag: "pub fn d() {}\n",
                ..FX
            },
            some("in 0 places and the list allows 1;"),
        ),
        (
            "a dependency of its own",
            Fx {
                shell_deps: &[("log", None)],
                ..FX
            },
            some("shell names `log` as a dependency of its own"),
        ),
        (
            "a build dependency",
            Fx {
                shell_deps: &[("log", Some("build"))],
                ..FX
            },
            None,
        ),
        (
            "the door no longer depends on it",
            Fx {
                door_deps: &[],
                ..FX
            },
            some("the allowed dependency of wz-session-core is no longer named"),
        ),
        (
            "an exempt crate the library links",
            Fx {
                host_in_tree: true,
                ..FX
            },
            some("the exempt crate host-only is in the cooperative C ABI's graph"),
        ),
        (
            "an exempt crate that calls nothing",
            Fx {
                host: "pub fn host() {}\n",
                ..FX
            },
            some("the exempt crate host-only names the facade nowhere"),
        ),
    ]
}

fn list_repr(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| py::py_repr_str(s)).collect();
    format!("[{}]", parts.join(", "))
}

const FIXTURE_ALLOWED: &AllowedFiles = &[("crates/wz-session-core/src/diag.rs", 1, "the door")];
const FIXTURE_EXEMPT: &Reasons = &[("host-only", "a host's")];
const FIXTURE_DEPENDENCY: &Reasons = &[(DOOR, "the door's facade")];
const FIXTURE_LISTS: Lists = Lists {
    allowed: FIXTURE_ALLOWED,
    exempt: FIXTURE_EXEMPT,
    log_dependency: FIXTURE_DEPENDENCY,
};

/// The failures of the fixture rows and of the refused inputs, and how many rows there are.
fn fixture_failures() -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let rows = rows();
    for (name, fx, want) in &rows {
        let (corpus, meta, tree) = fixture(fx);
        let (findings, crates, found) = match grade(&corpus, &meta, &tree, &FIXTURE_LISTS) {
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
    let (corpus, meta, tree) = fixture(&Fx {
        door_in_tree: false,
        ..FX
    });
    if grade(&corpus, &meta, &tree, &FIXTURE_LISTS).is_ok() {
        failures.push("a graph without the door is graded; it measured nothing".to_string());
    }
    let (corpus, meta, tree) = fixture(&FX);
    let gone = Lists {
        exempt: &[("host-only", "a host's"), ("gone", "a crate")],
        ..FIXTURE_LISTS
    };
    let findings = grade(&corpus, &meta, &tree, &gone)
        .map(|g| g.0)
        .unwrap_or_default();
    if !findings
        .iter()
        .any(|f| f.contains("the exempt crate gone is not a workspace member"))
    {
        failures.push(format!(
            "an exempt crate that is no member is refused, got {}",
            list_repr(&findings)
        ));
    }
    let blank = Lists {
        exempt: &[("host-only", " ")],
        ..FIXTURE_LISTS
    };
    let findings = grade(&corpus, &meta, &tree, &blank)
        .map(|g| g.0)
        .unwrap_or_default();
    if !findings.iter().any(|f| f.contains("states no reason")) {
        failures.push(format!(
            "an exempt crate with no reason is refused, got {}",
            list_repr(&findings)
        ));
    }
    (failures, rows.len())
}

/// The failures of the lists against the tree.
fn list_failures(corpus: &Corpus) -> Vec<String> {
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
    let mut merged: Vec<(&str, &str)> = EXEMPT.to_vec();
    for (name, reason) in LOG_DEPENDENCY {
        match merged.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = reason,
            None => merged.push((name, reason)),
        }
    }
    for (name, reason) in merged {
        if corpus.file(&format!("crates/{name}/Cargo.toml")).is_none() {
            failures.push(format!(
                "{name} is listed and has no crates/{name}/Cargo.toml"
            ));
        }
        if py::strip(reason).is_empty() {
            failures.push(format!("{name} is listed with no reason"));
        }
    }
    failures
}

fn selftest(corpus: &Corpus) -> Report {
    let (mut failures, rows) = fixture_failures();
    failures.extend(list_failures(corpus));
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in &failures {
            report.err(format!("log-facade: SELFTEST FAIL -- {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "log-facade: selftest OK -- {rows} fixture rows and the refused inputs"
    ));
    report
}

struct LogFacade;

pub const GATE: &dyn Gate = &LogFacade;

impl Gate for LogFacade {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify log_facade_gate")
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
            Err(e) => Report::refused(format!("log-facade: FAIL -- cannot grade: {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => selftest(corpus),
            Err(e) => Report::refused(format!("log-facade: SELFTEST FAIL -- {e}")),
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
        assert_eq!(super::GATE.name(), "log_facade_gate");
    }

    #[test]
    fn log_facade_gate_fixture_rows_hold() {
        let (failures, rows) = fixture_failures();
        assert!(failures.is_empty(), "{failures:#?}");
        assert_eq!(rows, 19);
    }

    #[test]
    fn log_facade_gate_names_a_call_with_its_line_and_text() {
        let (corpus, meta, tree) = fixture(&Fx {
            shell_extra: "fn f() {\n    log::warn!(\"x\");\n}\n",
            ..FX
        });
        let (findings, crates, found) = grade(&corpus, &meta, &tree, &FIXTURE_LISTS).unwrap();
        assert_eq!((crates, found), (2, 2));
        assert_eq!(
            findings,
            [concat!(
                "crates/shell/src/lib",
                ".rs:22 names the `log` facade (log::warn!); write ",
                "`wz_session_core::diag_warn!` or a sibling (`diag_error!`, `diag_info!`, ",
                "`diag_debug!`), which a build without `wz-session-core/log` compiles to nothing"
            )]
        );
    }

    #[test]
    fn log_facade_gate_holds_its_lists_to_the_tree() {
        let mut files: Vec<(String, String)> = vec![(ALLOWED[0].0.to_string(), String::new())];
        for (name, _) in EXEMPT.iter().chain(LOG_DEPENDENCY) {
            files.push((format!("crates/{name}/Cargo.toml"), String::new()));
        }
        let corpus = Corpus::in_memory(files);
        assert!(list_failures(&corpus).is_empty());
        let report = selftest(&corpus);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "log-facade: selftest OK -- 19 fixture rows and the refused inputs\n"
        );
        let empty = Corpus::in_memory([("README.md", "")]);
        assert_eq!(
            list_failures(&empty).len(),
            1 + EXEMPT.len() + LOG_DEPENDENCY.len()
        );
    }

    #[test]
    fn log_facade_gate_names_its_usage() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify log_facade_gate --check | --selftest (a mode is required; there is no \
             default)\n"
        );
    }
}
