// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `artifact_root`: where a product of this checkout is.
//!
//! `scripts/run-ci.sh` runs this gate as `scripts/wz-verify.sh artifact_root`, in place of its
//! script. The script stays for the 22 modules that import it, until they are ported.
//!
//! The port of `scripts/lib/artifact_root.py`, the Python reading of the one rule
//! `scripts/lib/artifact-root.sh` states: a product of the tree path `<rel>` is at
//! `<checkout>/<rel>` when `WZ_ARTIFACT_ROOT` is unset or empty, and at `$WZ_ARTIFACT_ROOT/<rel>`
//! when it is set. It is a library with a command line (`--selftest`, or one tree path whose
//! product location it prints); `run-ci.sh` runs its selftest, so the registry runs that.
//!
//! Differences:
//! 1. A refused path (a relative root, an absolute tree path) is a refusal on stderr naming the
//!    script's `ValueError` text, exit 1, where the script dies with a traceback (exit 1).
//! 2. Paths are joined and printed as `pathlib` spells them (empty and `.` parts dropped, `..`
//!    kept) except that a path that opens with exactly two slashes keeps one here.
//! 3. The selftest names its paths under a fixed directory, where the script names them under
//!    a temporary one it never writes to.

use std::collections::BTreeMap;

use wz_corpus::py::normpath;
use wz_corpus::trace::LOCATION;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &["the location of the tree"],
};

/// The variable the rule reads.
const ENV: &str = "WZ_ARTIFACT_ROOT";

/// `str(PurePosixPath(path))`: empty and `.` parts dropped, a leading `/` kept.
fn pure(path: &str) -> String {
    let parts: Vec<&str> = path
        .split('/')
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    let body = parts.join("/");
    if path.starts_with('/') {
        format!("/{body}")
    } else if body.is_empty() {
        ".".to_string()
    } else {
        body
    }
}

/// `base / rel` of two paths, `rel` relative.
fn join(base: &str, rel: &str) -> String {
    pure(&format!("{base}/{rel}"))
}

/// Whether products go under a root (`ENV` set and not empty) and not into the checkout.
fn root_set(env: &BTreeMap<String, String>) -> bool {
    env.get(ENV).is_some_and(|value| !value.is_empty())
}

/// The directory products are under: the root when set, else the checkout.
fn artifact_root(env: &BTreeMap<String, String>, checkout: &str) -> Result<String, String> {
    let value = env.get(ENV).map(String::as_str).unwrap_or_default();
    if value.is_empty() {
        return Ok(checkout.to_string());
    }
    if !value.starts_with('/') {
        return Err(format!(
            "{ENV} must be an absolute path, got {}",
            py_str(value)
        ));
    }
    Ok(normpath(value))
}

/// The product location of the tree path `rel`.
fn artifact(rel: &str, env: &BTreeMap<String, String>, checkout: &str) -> Result<String, String> {
    let rel = pure(rel);
    if rel.starts_with('/') {
        return Err(format!(
            "a tree path is relative to the checkout, got {}",
            py_str(&rel)
        ));
    }
    Ok(join(&artifact_root(env, checkout)?, &rel))
}

/// The product location of an absolute path; one outside the checkout is unchanged.
fn artifact_dir(
    path: &str,
    env: &BTreeMap<String, String>,
    checkout: &str,
) -> Result<String, String> {
    let path = normpath(path);
    let base = pure(checkout);
    let relative = if path == base {
        Some(".")
    } else {
        path.strip_prefix(&format!("{}/", base.trim_end_matches('/')))
    };
    match relative {
        Some(rel) => artifact(rel, env, checkout),
        None => Ok(path),
    }
}

/// The failures the selftest finds.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let mut expect = |ok: bool, what: &str| {
        if !ok {
            failures.push(what.to_string());
        }
    };
    let tree = "/selftest/tree";
    let root = "/selftest/out";
    let unset = BTreeMap::new();
    let env = |value: &str| BTreeMap::from([(ENV.to_string(), value.to_string())]);
    let empty = env("");
    let on = env(root);
    let is = |got: Result<String, String>, want: &str| got.as_deref() == Ok(want);
    expect(
        is(artifact_root(&unset, tree), tree),
        "an unset root is not the checkout",
    );
    expect(
        is(artifact_root(&empty, tree), tree),
        "an empty root is not the checkout",
    );
    expect(is(artifact_root(&on, tree), root), "a set root is not used");
    expect(
        !root_set(&unset) && !root_set(&empty) && root_set(&on),
        "root_set does not say whether a root is set and not empty",
    );
    expect(
        is(
            artifact("target/zenohd", &unset, tree),
            "/selftest/tree/target/zenohd",
        ),
        "an unset root moved a product",
    );
    expect(
        is(
            artifact("target/zenohd", &on, tree),
            "/selftest/out/target/zenohd",
        ),
        "a set root does not mirror the tree path",
    );
    expect(
        is(
            artifact_dir("/selftest/tree/crates/target", &on, tree),
            "/selftest/out/crates/target",
        ),
        "an absolute tree path is not mirrored",
    );
    expect(
        is(artifact_dir("/etc", &on, tree), "/etc"),
        "a path outside the checkout was relocated",
    );
    if artifact_root(&env("rel/out"), tree).is_ok() {
        expect(false, "a relative root was accepted");
    }
    if artifact("/abs", &on, tree).is_ok() {
        expect(false, "an absolute tree path was accepted by artifact()");
    }
    failures
}

fn selftest() -> Report {
    let failures = selftest_failures();
    let mut report = Report::default();
    for what in &failures {
        report.err(format!("artifact_root selftest FAIL: {what}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out("artifact_root selftest: ok");
    report
}

/// The gate.
pub struct ArtifactRoot;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ArtifactRoot;

impl Gate for ArtifactRoot {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/artifact_root.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The leg `run-ci.sh` runs.
    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script holds no rule over the tree; its lane leg is the selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's argv: `--selftest`, or one tree path whose product location it prints.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [only] if only == "--selftest" => self.selftest(cx),
            [rel] => {
                let env: BTreeMap<String, String> = cx
                    .tracer()
                    .var(ENV)
                    .map(|value| BTreeMap::from([(ENV.to_string(), value)]))
                    .unwrap_or_default();
                let checkout = cx
                    .tracer()
                    .outside(LOCATION)
                    .canonicalize(cx.root())
                    .unwrap_or_else(|_| cx.root().to_path_buf());
                match artifact(rel, &env, &checkout.display().to_string()) {
                    Ok(path) => {
                        let mut report = Report::default();
                        report.out(path);
                        report
                    }
                    Err(message) => Report::refused(format!("ValueError: {message}")),
                }
            }
            _ => {
                let mut report = Report::default();
                report.err("usage: artifact_root.py --selftest | <tree path>");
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
        assert_eq!(super::GATE.name(), "artifact_root");
    }

    #[test]
    fn artifact_root_selftest_has_no_failure() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        assert_eq!(selftest().stdout, "artifact_root selftest: ok\n");
    }

    #[test]
    fn artifact_root_spells_paths_as_pathlib_does() {
        assert_eq!(pure("a//b/./c/"), "a/b/c");
        assert_eq!(pure("/x/../y"), "/x/../y");
        assert_eq!(pure(""), ".");
        let on = BTreeMap::from([(ENV.to_string(), "/out/./r/".to_string())]);
        assert_eq!(artifact("t/./z", &on, "/tree").as_deref(), Ok("/out/r/t/z"));
    }

    // Red if `root_set` reads the variable's presence alone, or judges its value: a relative root is
    // set, and the reading of the root is what refuses it.
    #[test]
    fn artifact_root_is_set_when_the_variable_holds_a_value() {
        let holding = |value: &str| BTreeMap::from([(ENV.to_string(), value.to_string())]);
        assert!(!root_set(&BTreeMap::new()));
        assert!(!root_set(&holding("")));
        assert!(root_set(&holding("/out")));
        assert!(root_set(&holding("rel")));
    }

    #[test]
    fn artifact_root_names_a_refused_root_as_python_does() {
        let bad = BTreeMap::from([(ENV.to_string(), "rel".to_string())]);
        assert_eq!(
            artifact_root(&bad, "/tree"),
            Err("WZ_ARTIFACT_ROOT must be an absolute path, got 'rel'".to_string())
        );
        assert_eq!(
            artifact_dir("/tree", &bad, "/tree"),
            Err("WZ_ARTIFACT_ROOT must be an absolute path, got 'rel'".to_string())
        );
    }
}
