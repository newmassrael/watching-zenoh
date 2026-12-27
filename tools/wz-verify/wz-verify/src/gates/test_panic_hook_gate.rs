// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `test-panic-hook`: every test binary of the workspace links the hook that ends its process where a
//! thread that is no test's panics (`crates/wz-test-panics`).
//!
//! `scripts/wz-verify.sh test_panic_hook_gate`. It has no script: the rule is this file's.
//!
//! # The rule
//!
//! The harness judges a test by its own thread, so a panic on another one is seen by nobody unless
//! the binary links the hook. A binary links what its code names and no more: a dev-dependency its
//! root does not name is not in it, and the binary runs as before, with nothing to say the hook is
//! missing. So the root of each target cargo runs tests of has the line `use wz_test_panics as _;`,
//! in a build with tests at least. The targets are cargo's own answer (`cargo metadata`), so a new
//! crate's or a new test file's is held on the day it is made. The hook's own crate is not asked: its
//! library is the hook, and its test binary holds it by being it.
//!
//! The dependency itself is not judged: a root that names the crate without one does not build.
//!
//! # What it does not read
//!
//! A target of another workspace (`tools/`, `deploy/`, the fuzz targets), and a line a macro makes.

use std::collections::BTreeMap;

use serde_json::Value;
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`): its fixtures only.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const HOOK: &str = "wz_test_panics";

const FIX: &str = "test-panic-hook FAIL: a panic off a test's thread in these binaries is seen by \
     nobody. Their roots link no hook: add `use wz_test_panics as _;` (behind `#[cfg(test)]` in a \
     library's or a program's root) and a dev-dependency on the package at \
     `crates/wz-test-panics/`.";

/// The root file of each target cargo runs tests of, from the workspace's root, with the targets
/// that have it.
fn roots(metadata: &str) -> Result<BTreeMap<String, Vec<String>>, String> {
    let missing = |what: &str| format!("cargo's answer has no `{what}`");
    let text = |at: &Value, key: &str| -> Result<String, String> {
        Ok(at
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| missing(key))?
            .replace('\\', "/"))
    };
    let list = |at: &Value, key: &str| -> Result<Vec<Value>, String> {
        Ok(at
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| missing(key))?
            .clone())
    };
    let answer: Value =
        serde_json::from_str(metadata).map_err(|e| format!("cargo's answer does not read: {e}"))?;
    let root = format!("{}/", text(&answer, "workspace_root")?);
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for package in list(&answer, "packages")? {
        let name = text(&package, "name")?;
        for target in list(&package, "targets")? {
            if target.get("test").and_then(Value::as_bool) != Some(true)
                || text(&target, "name")? == HOOK
            {
                continue;
            }
            let path = text(&target, "src_path")?;
            let path = path
                .strip_prefix(&root)
                .ok_or_else(|| format!("{path} is outside the workspace at {root}"))?;
            out.entry(path.to_string())
                .or_default()
                .push(format!("{name} {}", text(&target, "name")?));
        }
    }
    Ok(out)
}

/// Whether an attribute leaves its item in every build of the file with tests.
fn holds_in_tests(attr: &syn::Attribute) -> bool {
    !attr.path().is_ident("cfg")
        || attr
            .parse_args::<syn::Path>()
            .is_ok_and(|of| of.is_ident("test"))
}

/// Whether the root `text` links the hook: the crate is named by an item of the file itself.
fn links_the_hook(text: &str) -> Result<bool, String> {
    let file = syn::parse_file(text).map_err(|e| e.to_string())?;
    Ok(file.items.iter().any(|item| {
        let syn::Item::Use(line) = item else {
            return false;
        };
        let syn::UseTree::Rename(named) = &line.tree else {
            return false;
        };
        named.ident == HOOK && named.rename == "_" && line.attrs.iter().all(holds_in_tests)
    }))
}

fn judge(corpus: &Corpus, roots: &BTreeMap<String, Vec<String>>) -> Report {
    let refused = |said: String| Report::refused(format!("test-panic-hook FAIL: {said}"));
    if roots.is_empty() {
        return refused(
            "cargo names no target with tests: the reading is broken, not the tree".into(),
        );
    }
    let mut without = Vec::new();
    for (path, targets) in roots {
        let text = match corpus.read(path) {
            Ok(Some(bytes)) => String::from_utf8_lossy(bytes).into_owned(),
            Ok(None) => return refused(format!("{path}, a target's root, is not in the tree")),
            Err(e) => return refused(e.to_string()),
        };
        match links_the_hook(&text) {
            Ok(true) => {}
            Ok(false) => without.push(format!("  {path}: {}", targets.join(", "))),
            Err(e) => return refused(format!("{path} does not parse: {e}")),
        }
    }
    let mut report = Report::default();
    report.out(format!(
        "test-panic-hook: {} root(s) of targets with tests, {} without the hook",
        roots.len(),
        without.len()
    ));
    if !without.is_empty() {
        report.err(FIX);
        for line in without {
            report.err(line);
        }
        report.code = 1;
    }
    report
}

fn check(cx: &Context) -> Report {
    let read = || -> Result<Report, String> {
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        let args = ["--no-deps", "--format-version", "1", "--offline"];
        let answer = corpus
            .cargo_metadata("", &args)
            .map_err(|e| e.to_string())?;
        if answer.code != Some(0) {
            return Err(format!("cargo metadata was refused: {}", answer.stderr));
        }
        Ok(judge(corpus, &roots(&answer.stdout)?))
    };
    read().unwrap_or_else(|said| Report::refused(format!("test-panic-hook FAIL: {said}")))
}

/// A workspace of two packages and the hook's, as cargo answers for it: a target with no tests is no
/// root of one, and the hook's own library is not in the tree the cases read.
const ANSWER: &str = r#"{"workspace_root": "/w", "packages": [
  {"name": "a", "targets": [
    {"name": "a", "src_path": "/w/a/src/lib.rs", "test": true},
    {"name": "cost", "src_path": "/w/a/benches/cost.rs", "test": false},
    {"name": "a_it", "src_path": "/w/a/tests/it/main.rs", "test": true},
    {"name": "a_it_b", "src_path": "/w/a/tests/it/main.rs", "test": true}]},
  {"name": "hook", "targets": [
    {"name": "wz_test_panics", "src_path": "/w/hook/src/lib.rs", "test": true}]},
  {"name": "b", "targets": [{"name": "b", "src_path": "/w/b/src/main.rs", "test": true}]}]}"#;

const IN_TESTS: &str = "//! A library.\n#![no_std]\n\n#[cfg(test)]\nuse wz_test_panics as _;\n";
const ALWAYS: &str = "use wz_test_panics as _;\n\nmod files;\n";

/// Each arm: what it says, the roots' texts, the exit, and what stderr then names.
fn failures() -> Vec<String> {
    let run = |lib: &str, it: &str, bin: &str| {
        let corpus = Corpus::in_memory([
            ("a/src/lib.rs", lib),
            ("a/tests/it/main.rs", it),
            ("b/src/main.rs", bin),
        ]);
        match roots(ANSWER) {
            Ok(roots) => judge(&corpus, &roots),
            Err(e) => Report::refused(e),
        }
    };
    let inner = "mod tests {\n    use wz_test_panics as _;\n}\n";
    let other_cfg = "#[cfg(unix)]\nuse wz_test_panics as _;\n";
    let cases = [
        (
            "every root links it",
            run(IN_TESTS, ALWAYS, IN_TESTS),
            0,
            "",
        ),
        (
            "a root of two targets without it is named once, with both",
            run(IN_TESTS, "mod files;\n", IN_TESTS),
            1,
            "  a/tests/it/main.rs: a a_it, a a_it_b\n",
        ),
        (
            "a line in a module is not the root's",
            run(IN_TESTS, ALWAYS, inner),
            1,
            "  b/src/main.rs: b b\n",
        ),
        (
            "a line some builds with tests leave out is none",
            run(other_cfg, ALWAYS, IN_TESTS),
            1,
            "  a/src/lib.rs: a a\n",
        ),
        (
            "a comment is none",
            run("// use wz_test_panics as _;\n", ALWAYS, IN_TESTS),
            1,
            "  a/src/lib.rs: a a\n",
        ),
        (
            "a root that does not parse is refused",
            run("fn (", ALWAYS, IN_TESTS),
            1,
            "a/src/lib.rs does not parse",
        ),
        (
            "an answer with no target is refused",
            judge(&Corpus::in_memory([("x", "")]), &BTreeMap::new()),
            1,
            "names no target with tests",
        ),
    ];
    cases
        .into_iter()
        .filter(|(_, got, code, says)| got.code != *code || !got.stderr.contains(says))
        .map(|(what, got, code, says)| {
            format!(
                "selftest FAIL: {what}: exit {} for {code}, {:?} for {says:?}",
                got.code, got.stderr
            )
        })
        .collect()
}

/// The gate.
pub struct TestPanicHook;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TestPanicHook;

impl Gate for TestPanicHook {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify test_panic_hook_gate")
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

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = failures();
        let mut report = Report::default();
        for line in &failures {
            report.err(line);
        }
        let ok = failures.is_empty();
        report.out(format!(
            "test-panic-hook selftest: {}",
            if ok { "OK" } else { "FAILED" }
        ));
        report.code = u8::from(!ok);
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_panic_hook_names_each_root_without_the_hook_and_no_other() {
        assert_eq!(failures(), Vec::<String>::new());
    }

    #[test]
    fn test_panic_hook_is_named_as_its_module() {
        assert_eq!(GATE.name(), "test_panic_hook_gate");
        assert!(GATE.wired());
    }
}
