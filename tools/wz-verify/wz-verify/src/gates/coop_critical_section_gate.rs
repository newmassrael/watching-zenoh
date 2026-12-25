// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `coop-critical-section`: a crate built on the cooperative runtime enters a critical section
//! only through the runtime's door.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! coop_critical_section_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A crate built on the cooperative runtime enters a critical section only through the runtime's
//! door, `wz-runtime-coop`'s `cs::with`, because what a section is depends on the build and a host
//! library links no `critical-section` implementation. The population is every workspace member
//! with a normal dependency on `wz-runtime-coop`, and the runtime itself, as `cargo metadata` of
//! the `crates/` workspace reads them: their `src/**.rs` without what exists only in a test build
//! (`subsystem_spawn_gate`'s reader). A call or import of `critical_section::{with, acquire,
//! release}`, a rename of the crate or a glob import of it anywhere but in `ALLOWED` is a finding.
//!
//! # Differences from the script
//!
//! 1. A crate's sources are the files the corpus holds under its `src` directory (the tracked
//!    files); the script walks the disk. A source directory is one the corpus holds a file
//!    under, and a directory outside the tree holds none.
//! 2. Comments and literal bodies are blanked by [`wz_corpus::strip`], which keeps every line
//!    where the script's scanner keeps it; a file that is not UTF-8 is decoded with replacement,
//!    as the script reads it.
//! 3. Metadata that is not JSON is a FAIL of the same `cannot grade` line, where the script dies
//!    on the exception.
//! 4. The selftest's fixture workspaces are held in memory, under a root of no directory, where
//!    the script writes each to a scratch directory.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{json, Value};
use wz_corpus::py::decode_replace;
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::{Corpus, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::gates::subsystem_spawn_gate::{cfg_test_files, cfg_test_spans};
use crate::pylib::cargo_workspaces;
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &["crates/wz-runtime-coop/src/cs.rs"],
    env: &[],
    outside: &[],
};

/// The runtime whose door the population takes its sections through.
const RUNTIME: &str = "wz-runtime-coop";

/// The files that may enter `critical-section`'s own section, each with its reason.
pub const ALLOWED: [(&str, &str); 1] = [(
    "crates/wz-runtime-coop/src/cs.rs",
    "the door: the program's implementation, in a build without `single-context`",
)];

/// What enters `critical-section`'s own section, or hides that a later line does.
static PATTERNS: LazyLock<[Re; 5]> = LazyLock::new(|| {
    [
        r"(?<![\w])critical_section\s*::\s*(?:with|acquire|release)\b",
        r"(?<![\w])critical_section\s*::\s*\{[^}]*\b(?:with|acquire|release)\b[^}]*\}",
        r"(?<![\w])critical_section\s+as\s+[A-Za-z_]\w*",
        r"(?<![\w])critical_section\s*::\s*\{[^}]*\bself\s+as\s+[A-Za-z_]\w*[^}]*\}",
        r"(?<![\w])critical_section\s*::\s*\*",
    ]
    .map(|p| Re::new(p, pyre::NONE))
});

fn str_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn list_of<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// Python's truth of a JSON value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
    }
}

/// `str(Path(p).parent / "src")`.
fn src_dir(manifest_path: &str) -> String {
    let parent = Path::new(manifest_path)
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    match parent.as_str() {
        "" => "src".to_string(),
        "/" => "/src".to_string(),
        _ => format!("{parent}/src"),
    }
}

/// `{crate: its src directory}` of the members on the runtime, the runtime among them.
fn population(meta: &Value) -> Result<BTreeMap<String, String>, String> {
    let ids: BTreeSet<&str> = list_of(meta, "workspace_members")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mut crates = BTreeMap::new();
    for pkg in list_of(meta, "packages") {
        if !str_of(pkg, "id").is_some_and(|id| ids.contains(id)) {
            continue;
        }
        let name = str_of(pkg, "name");
        let on_runtime = name == Some(RUNTIME)
            || list_of(pkg, "dependencies")
                .iter()
                .any(|dep| str_of(dep, "name") == Some(RUNTIME) && !truthy(dep.get("kind")));
        if on_runtime {
            let name = name.ok_or("KeyError: 'name'")?;
            let manifest = str_of(pkg, "manifest_path").ok_or("KeyError: 'manifest_path'")?;
            crates.insert(name.to_string(), src_dir(manifest));
        }
    }
    if !crates.contains_key(RUNTIME) {
        return Err(format!(
            "{RUNTIME} is not a workspace member; nothing was measured"
        ));
    }
    Ok(crates)
}

/// One place production code names `critical-section`'s own section: `(path, line, text)`.
type Place = (String, usize, String);

/// Every place production code of `crates` names `critical-section`'s own section; `root` is
/// the directory the corpus's paths are relative to.
fn sections(
    corpus: &Corpus,
    root: &str,
    crates: &BTreeMap<String, String>,
) -> Result<Vec<Place>, String> {
    let mut found: BTreeSet<Place> = BTreeSet::new();
    let prefix = format!("{}/", root.trim_end_matches('/'));
    for (name, src) in crates {
        let rel_src = src.strip_prefix(&prefix).map(|r| format!("{r}/"));
        let files: Vec<&str> = match &rel_src {
            Some(rel_src) => corpus
                .files_in(&[format!("{rel_src}**")])
                .map(|f| f.path())
                .filter(|p| p.starts_with(rel_src.as_str()))
                .collect(),
            None => Vec::new(),
        };
        if files.is_empty() {
            return Err(format!("{name}: no source directory at {src}"));
        }
        let files: Vec<&str> = files.into_iter().filter(|p| p.ends_with(".rs")).collect();
        let test_only = cfg_test_files(corpus, &files);
        for path in files {
            if test_only.contains(path) {
                continue;
            }
            let Some(Ok(bytes)) = corpus.file(path).map(|f| f.bytes()) else {
                return Err(format!("{path}: cannot be read"));
            };
            let stripped = wz_corpus::strip(&decode_replace(bytes), Literals::Blank);
            let skip = cfg_test_spans(&stripped);
            for pattern in PATTERNS.iter() {
                for m in pattern.finditer(&stripped) {
                    let start = m.start();
                    if skip.iter().any(|&(a, b)| a <= start && start <= b) {
                        continue;
                    }
                    let line = stripped[..start].matches('\n').count() + 1;
                    let text = m.whole().split_whitespace().collect::<Vec<_>>().join(" ");
                    found.insert((path.to_string(), line, text));
                }
            }
        }
    }
    Ok(found.into_iter().collect())
}

/// The findings against `allowed`, the population's size and how many places were found.
fn grade(
    corpus: &Corpus,
    root: &str,
    meta: &Value,
    allowed: &[(&str, &str)],
) -> Result<(Vec<String>, usize, usize), String> {
    let mut findings = Vec::new();
    for (rel, reason) in allowed {
        if reason.trim().is_empty() {
            findings.push(format!("the allowed file {rel} states no reason"));
        }
    }
    let crates = population(meta)?;
    let found = sections(corpus, root, &crates)?;
    let mut used: BTreeSet<&str> = BTreeSet::new();
    for (rel, line, text) in &found {
        if let Some((allowed_rel, _)) = allowed.iter().find(|(a, _)| *a == rel.as_str()) {
            used.insert(*allowed_rel);
            continue;
        }
        findings.push(format!(
            "{rel}:{line} enters `critical-section`'s own section past the runtime's door \
             ({text}); call `wz_runtime_coop::cs::with`, which is the host's lock in a host build \
             and the image's implementation on an MCU, and name no `critical-section` dependency \
             in a crate that does not implement it"
        ));
    }
    let unused: BTreeSet<&str> = allowed
        .iter()
        .map(|(rel, _)| *rel)
        .filter(|rel| !used.contains(rel))
        .collect();
    for rel in unused {
        findings.push(format!(
            "the allowed file {rel} enters no critical section any longer; take it off ALLOWED"
        ));
    }
    Ok((findings, crates.len(), found.len()))
}

fn check(cx: &Context) -> Report {
    let graded = cx.corpus().map_err(|e| e.to_string()).and_then(|corpus| {
        let run = cargo_workspaces::metadata(corpus, "crates")?;
        let root = cx
            .tracer()
            .outside(LOCATION)
            .canonicalize(cx.root())
            .unwrap_or_else(|_| cx.root().to_path_buf());
        grade(corpus, &root.to_string_lossy(), run.json()?, &ALLOWED)
    });
    let mut report = Report::default();
    let (findings, crates, found) = match graded {
        Ok(graded) => graded,
        Err(e) => {
            report.err(format!("coop-critical-section: FAIL -- cannot grade: {e}"));
            report.code = 1;
            return report;
        }
    };
    if !findings.is_empty() {
        report.err("coop-critical-section: FAIL");
        for line in &findings {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "coop-critical-section: OK -- {crates} crate(s) on the cooperative runtime, {found} \
         critical-section entry point(s), each in one of {} allowed file(s)",
        ALLOWED.len()
    ));
    report
}

// ---- The selftest ------------------------------------------------------------------------------

/// The root the fixture workspaces' manifests are under.
const FIXTURE_ROOT: &str = "/fixture";

const DOOR: &str =
    "pub fn with<R>(f: impl FnOnce() -> R) -> R {\n    critical_section::with(|_| f())\n}\n";
const SHELL: &str = concat!(
    "pub fn through_the_door() {\n    wz_runtime_coop::cs::with(|_| ());\n}\n",
    "// critical_section::with(|_| ()) in a comment is prose.\n",
    "pub fn quoted() -> &'static str {\n    \"critical_section::with\"\n}\n",
    "pub use critical_section::Mutex;\n",
    "#[cfg(test)]\nmod tests {\n    fn t() {\n        critical_section::with(|_| ());\n    }\n}\n",
    "#[cfg(all(test, feature = \"x\"))]\nmod more;\n",
);
const CALL: &str = "pub fn bad() {\n    critical_section::with(|_| ());\n}\n";

fn dep(name: &str, kind: Option<&str>, target: Option<&str>) -> Value {
    json!({"name": name, "kind": kind, "target": target})
}

fn package(name: &str, deps: Value) -> Value {
    json!({
        "name": name,
        "id": format!("{name} 0.1.0"),
        "manifest_path": format!("{FIXTURE_ROOT}/crates/{name}/Cargo.toml"),
        "dependencies": [deps],
    })
}

/// A fixture workspace's arguments, as the script's `_fixture` takes them.
struct Fixture {
    door: &'static str,
    shell_extra: String,
    shell_dep: Option<Value>,
    runtime: bool,
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture {
            door: DOOR,
            shell_extra: String::new(),
            shell_dep: None,
            runtime: true,
        }
    }
}

impl Fixture {
    fn extra(shell_extra: &str) -> Self {
        Fixture {
            shell_extra: shell_extra.to_string(),
            ..Fixture::default()
        }
    }

    /// The workspace and the metadata it reads as: the runtime and its door, a shell on the
    /// runtime, an image crate off it and a crate that takes the runtime for its tests only.
    fn build(self) -> (Corpus, Value) {
        let corpus = Corpus::in_memory([
            (
                format!("crates/{RUNTIME}/src/lib.rs"),
                "pub mod cs;\n".to_string(),
            ),
            (format!("crates/{RUNTIME}/src/cs.rs"), self.door.to_string()),
            (
                "crates/shell/src/lib.rs".to_string(),
                format!("{SHELL}{}", self.shell_extra),
            ),
            (
                "crates/shell/src/more.rs".to_string(),
                "fn t() {\n    critical_section::with(|_| ());\n}\n".to_string(),
            ),
            ("crates/image/src/lib.rs".to_string(), CALL.to_string()),
            ("crates/tested/src/lib.rs".to_string(), CALL.to_string()),
        ]);
        let mut packages = vec![
            package(
                "shell",
                self.shell_dep.unwrap_or_else(|| dep(RUNTIME, None, None)),
            ),
            package("image", dep("critical-section", None, None)),
            package("tested", dep(RUNTIME, Some("dev"), None)),
        ];
        if self.runtime {
            packages.push(package(RUNTIME, dep("critical-section", None, None)));
        }
        let members: Vec<Value> = packages.iter().map(|p| p["id"].clone()).collect();
        (
            corpus,
            json!({"packages": packages, "workspace_members": members}),
        )
    }
}

/// One selftest row: its name, its fixture and a substring one finding carries (none for no
/// finding).
type Row = (&'static str, Fixture, Option<String>);

fn rows() -> Vec<Row> {
    let call_line = SHELL.matches('\n').count() + 2;
    let at_call = format!("crates/shell/src/lib.rs:{call_line} ");
    vec![
        ("agrees", Fixture::default(), None),
        (
            "a call past the door",
            Fixture::extra(CALL),
            Some(at_call.clone()),
        ),
        (
            "a section entered by hand",
            Fixture::extra(
                "pub fn raw() {\n    let _ = unsafe { critical_section::acquire() };\n}\n",
            ),
            Some("(critical_section::acquire)".to_string()),
        ),
        (
            "an import of the call",
            Fixture::extra("use critical_section::{with, CriticalSection};\n"),
            Some("(critical_section::{with, CriticalSection})".to_string()),
        ),
        (
            "a rename",
            Fixture::extra("use critical_section as sections;\n"),
            Some("(critical_section as sections)".to_string()),
        ),
        (
            "a rename in a use tree",
            Fixture::extra("use critical_section::{self as sections, Mutex as M};\n"),
            Some("(critical_section::{self as sections, Mutex as M})".to_string()),
        ),
        (
            "a glob",
            Fixture::extra("use critical_section::*;\n"),
            Some("(critical_section::*)".to_string()),
        ),
        (
            "a dependency on one target only",
            Fixture {
                shell_dep: Some(dep(RUNTIME, None, Some("cfg(windows)"))),
                ..Fixture::extra(CALL)
            },
            Some(at_call),
        ),
        (
            "the door no longer enters",
            Fixture {
                door: "pub fn with<R>(f: impl FnOnce() -> R) -> R {\n    f()\n}\n",
                ..Fixture::default()
            },
            Some("enters no critical section any longer".to_string()),
        ),
    ]
}

/// The selftest's failures over its fixtures, and how many rows it drove.
fn fixture_failures() -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let allowed = [(ALLOWED[0].0, "the door")];
    let rows = rows();
    let count = rows.len();
    for (name, fixture, want) in rows {
        let (corpus, meta) = fixture.build();
        let (findings, crates, found) = match grade(&corpus, FIXTURE_ROOT, &meta, &allowed) {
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
                        py_str_list(&findings)
                    ));
                }
                if (crates, found) != (2, 1) {
                    failures.push(format!(
                        "{name}: want 2 crates and the door's 1 entry, got {crates} and {found}"
                    ));
                }
            }
            Some(want) => {
                if findings.len() != 1 || !findings[0].contains(&want) {
                    failures.push(format!(
                        "{name}: want one finding carrying {}, got {}",
                        py_str(&want),
                        py_str_list(&findings)
                    ));
                }
            }
        }
    }

    let (corpus, meta) = Fixture {
        runtime: false,
        ..Fixture::default()
    }
    .build();
    if grade(&corpus, FIXTURE_ROOT, &meta, &allowed).is_ok() {
        failures.push("a workspace without the runtime is graded; it measured nothing".to_string());
    }
    let (corpus, meta) = Fixture::default().build();
    let reasonless = [allowed[0], ("crates/shell/src/lib.rs", " ")];
    match grade(&corpus, FIXTURE_ROOT, &meta, &reasonless) {
        Ok((findings, _, _)) => {
            if !findings.iter().any(|f| f.contains("states no reason")) {
                failures.push(format!(
                    "an allowed file with no reason is refused, got {}",
                    py_str_list(&findings)
                ));
            }
        }
        Err(e) => failures.push(format!("an allowed file with no reason: cannot grade: {e}")),
    }
    (failures, count)
}

/// The selftest's failures over [`ALLOWED`] itself, in the tree.
fn allowed_failures(corpus: &Corpus) -> Vec<String> {
    let mut failures = Vec::new();
    for (rel, reason) in ALLOWED {
        if corpus.file(rel).is_none() {
            failures.push(format!("ALLOWED names {rel}, which is not a file"));
        }
        if reason.trim().is_empty() {
            failures.push(format!("ALLOWED entry {rel} states no reason"));
        }
    }
    failures
}

fn selftest(cx: &Context) -> Report {
    let (mut failures, rows) = fixture_failures();
    match cx.corpus() {
        Ok(corpus) => failures.extend(allowed_failures(corpus)),
        Err(e) => failures.push(e.to_string()),
    }
    let mut report = Report::default();
    if !failures.is_empty() {
        for line in &failures {
            report.err(format!("coop-critical-section: SELFTEST FAIL -- {line}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "coop-critical-section: selftest OK -- {rows} fixture rows and the refused inputs"
    ));
    report
}

/// The gate.
pub struct CoopCriticalSection;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CoopCriticalSection;

impl Gate for CoopCriticalSection {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify coop_critical_section_gate")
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
        check(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => check(cx),
            [mode] if mode == "--selftest" => selftest(cx),
            _ => Report {
                stdout: String::new(),
                stderr:
                    "usage: wz-verify coop_critical_section_gate --check | --selftest (a mode is \
                         required; there is no default)\n"
                        .to_string(),
                code: 2,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "coop_critical_section_gate");
    }

    #[test]
    fn coop_critical_section_gate_every_fixture_row_holds() {
        let (failures, rows) = fixture_failures();
        assert!(failures.is_empty(), "{failures:#?}");
        assert_eq!(rows, 9);
    }

    #[test]
    fn coop_critical_section_gate_names_the_place_past_the_door() {
        let (corpus, meta) = Fixture::extra(CALL).build();
        let (findings, crates, found) =
            grade(&corpus, FIXTURE_ROOT, &meta, &[(ALLOWED[0].0, "the door")]).unwrap();
        assert_eq!((crates, found), (2, 2));
        assert_eq!(
            findings,
            [format!(
                "crates/shell/src/lib.rs:{} enters `critical-section`'s own section past the \
                 runtime's door (critical_section::with); call `wz_runtime_coop::cs::with`, which \
                 is the host's lock in a host build and the image's implementation on an MCU, and \
                 name no `critical-section` dependency in a crate that does not implement it",
                SHELL.matches('\n').count() + 2
            )]
        );
    }

    #[test]
    fn coop_critical_section_gate_refuses_a_population_it_cannot_read() {
        let (corpus, meta) = Fixture {
            runtime: false,
            ..Fixture::default()
        }
        .build();
        assert_eq!(
            grade(&corpus, FIXTURE_ROOT, &meta, &ALLOWED).expect_err("no runtime"),
            "wz-runtime-coop is not a workspace member; nothing was measured"
        );
        let (_, meta) = Fixture::default().build();
        let empty = Corpus::in_memory([("README.md", "x\n")]);
        assert_eq!(
            grade(&empty, FIXTURE_ROOT, &meta, &ALLOWED).expect_err("no sources"),
            "shell: no source directory at /fixture/crates/shell/src"
        );
    }

    #[test]
    fn coop_critical_section_gate_reads_a_dependency_kind_as_python_truth() {
        assert!(!truthy(None));
        assert!(!truthy(Some(&Value::Null)));
        assert!(!truthy(Some(&json!(""))));
        assert!(truthy(Some(&json!("dev"))));
        assert_eq!(src_dir("/r/crates/a/Cargo.toml"), "/r/crates/a/src");
        assert_eq!(src_dir("Cargo.toml"), "src");
    }

    #[test]
    fn coop_critical_section_gate_takes_exactly_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let none: Vec<String> = Vec::new();
        let two = vec!["--check".to_string(), "--selftest".to_string()];
        for argv in [&none, &two] {
            let report = GATE.main(&cx, argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify coop_critical_section_gate --check | --selftest (a mode is required; \
                 there is no default)\n"
            );
        }
        let corpus = Corpus::in_memory([(ALLOWED[0].0, DOOR)]);
        assert!(allowed_failures(&corpus).is_empty());
        assert_eq!(
            allowed_failures(&Corpus::in_memory([("x", "")])),
            ["ALLOWED names crates/wz-runtime-coop/src/cs.rs, which is not a file"]
        );
    }
}
