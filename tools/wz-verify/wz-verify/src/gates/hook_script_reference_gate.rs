// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hook-script-reference`: every `scripts/…` path a git hook names exists.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! hook_script_reference_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every `scripts/...` path a git hook names exists. The population is the files under `.githooks`,
//! and every `scripts/<path>.sh` or `.py` token they contain, in a comment too, must name a file of
//! the tree; a hook directory with no file, or hooks that name no script, is a failure rather than
//! a pass.
//!
//! # Differences from the script
//!
//! 1. The hooks are the corpus's files under `.githooks` (tracked, and untracked ones git does
//!    not ignore), where the script lists `git ls-files .githooks`; a named path exists when
//!    the corpus holds it as a file or as a directory above one, so a script git ignores does
//!    not count, where the script asks the disk.
//! 2. The selftest's fixture trees are built in memory, where the script writes each to a
//!    fresh `git init` directory; what it prints is the same.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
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

/// A `scripts/…` path token, never started mid-token inside a longer path.
static REFERENCE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![\w/.-])(scripts/[\w./-]+\.(?:sh|py))", pyre::NONE));

/// The gate.
pub struct HookScriptReference;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HookScriptReference;

/// The files under `.githooks`, sorted.
fn hook_files(corpus: &Corpus) -> Vec<String> {
    let mut files: Vec<String> = corpus
        .entries()
        .keys()
        .filter(|path| path.starts_with(".githooks/"))
        .cloned()
        .collect();
    files.sort();
    files
}

/// Each named path and the `<file>:<line>` sites naming it, in the order first named.
fn references(corpus: &Corpus, files: &[String]) -> Vec<(String, Vec<String>)> {
    let mut found: Vec<(String, Vec<String>)> = Vec::new();
    for rel in files {
        // A file the script cannot read (a submodule, a dangling link) is skipped.
        let Some(bytes) = corpus.read(rel).ok().flatten() else {
            continue;
        };
        let text = py::universal_newlines(&py::decode_replace(bytes));
        for (number, line) in text.split('\n').enumerate() {
            for m in REFERENCE.finditer(line) {
                let site = format!("{rel}:{}", number + 1);
                match found.iter_mut().find(|(path, _)| path == m.g(1)) {
                    Some((_, sites)) => sites.push(site),
                    None => found.push((m.g(1).to_string(), vec![site])),
                }
            }
        }
    }
    found
}

/// Whether the tree holds `path`, as a file or as a directory above one.
fn exists(corpus: &Corpus, path: &str) -> bool {
    let path = py::normpath(path);
    let below = format!("{path}/");
    corpus.entries().contains_key(&path) || corpus.entries().keys().any(|p| p.starts_with(&below))
}

fn check(corpus: &Corpus) -> Report {
    let files = hook_files(corpus);
    if files.is_empty() {
        return Report::refused(
            "hook-script-reference gate FAIL: `git ls-files .githooks` named no file, so this \
             gate read nothing. An empty population agrees with every rule here.",
        );
    }
    let found = references(corpus, &files);
    if found.is_empty() {
        return Report::refused(format!(
            "hook-script-reference gate FAIL: {} hook file(s) and NOT ONE names a `scripts/…` \
             path. The hooks call this tree's gates by path; naming none of them means they run \
             none of them.",
            files.len()
        ));
    }
    let missing: BTreeMap<&str, &Vec<String>> = found
        .iter()
        .filter(|(path, _)| !exists(corpus, path))
        .map(|(path, sites)| (path.as_str(), sites))
        .collect();
    if !missing.is_empty() {
        let mut report = Report {
            code: 1,
            ..Report::default()
        };
        for (path, sites) in missing {
            report.err(format!(
                "hook-script-reference gate FAIL: `{path}` is named at {} and no such file \
                 exists. A hook that reaches for a gate which is not there runs no gate and \
                 says nothing -- restore the file, or stop naming it.",
                sites.join(", ")
            ));
        }
        return report;
    }
    let mut report = Report::default();
    report.out(format!(
        "hook-script-reference: OK \u{2014} {} hook file(s) name {} distinct `scripts/…` \
         path(s), every one of them present",
        files.len(),
        found.len()
    ));
    report
}

/// `(name, files, want_pass)`: each fixture tree is written whole.
type Fixture = (&'static str, &'static [(&'static str, &'static str)], bool);

const FIXTURES: &[Fixture] = &[
    (
        "present",
        &[
            (
                ".githooks/pre-commit",
                "#!/bin/bash\nbash scripts/lib/real.sh\n",
            ),
            ("scripts/lib/real.sh", "#!/bin/bash\n"),
        ],
        true,
    ),
    (
        "missing",
        &[(
            ".githooks/pre-commit",
            "#!/bin/bash\nbash scripts/lib/gone.sh\n",
        )],
        false,
    ),
    (
        "n46-shape",
        &[(
            ".githooks/pre-push",
            "#!/bin/bash\nexec scripts/verify.sh\n",
        )],
        false,
    ),
    (
        "named-only-in-a-comment",
        &[(
            ".githooks/pre-commit",
            "#!/bin/bash\n# see scripts/lib/gone.py\n",
        )],
        false,
    ),
    (
        "no-hook-files",
        &[("scripts/lib/real.sh", "#!/bin/bash\n")],
        false,
    ),
    (
        "hooks-that-name-nothing",
        &[(".githooks/pre-commit", "#!/bin/bash\necho hello\n")],
        false,
    ),
];

/// The sentence each red fixture is about.
const FIXTURE_REASON: &[(&str, &str)] = &[
    ("missing", "scripts/lib/gone.sh"),
    ("n46-shape", "scripts/verify.sh"),
    ("named-only-in-a-comment", "scripts/lib/gone.py"),
    ("no-hook-files", "named no file"),
    ("hooks-that-name-nothing", "NOT ONE names"),
];

fn reason(name: &str) -> Option<&'static str> {
    FIXTURE_REASON
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, why)| *why)
}

/// One fixture's line and whether it holds.
fn drive(fixture: &Fixture) -> (String, bool) {
    let (name, files, want_pass) = *fixture;
    let report = check(&Corpus::in_memory(files.iter().copied()));
    let rc = report.code;
    let mut ok = (rc == 0) == want_pass;
    let mut detail = String::new();
    if let Some(why) = reason(name).filter(|_| !want_pass) {
        if !report.stderr.contains(why) {
            ok = false;
            detail = format!(" \u{2014} expected the finding about {}", py_str(why));
        }
    }
    let want = if want_pass { "pass" } else { "fail" };
    let verdict = if ok { "ok" } else { "WRONG" };
    (
        format!("hook-script-reference selftest {name}: rc={rc} want={want} {verdict}{detail}"),
        ok,
    )
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut bad = false;
    let mut reds: Vec<&str> = FIXTURES.iter().filter(|f| !f.2).map(|f| f.0).collect();
    reds.sort();
    for name in &reds {
        if reason(name).is_none() {
            report.err(format!(
                "  {name}: WRONG \u{2014} a RED fixture pins no reason"
            ));
            bad = true;
        }
    }
    let mut pinned: Vec<&str> = FIXTURE_REASON.iter().map(|(n, _)| *n).collect();
    pinned.sort();
    for name in pinned {
        if !reds.contains(&name) {
            report.err(format!(
                "  {name}: WRONG \u{2014} a reason is pinned for a case that is not RED"
            ));
            bad = true;
        }
    }
    for fixture in FIXTURES {
        let (line, ok) = drive(fixture);
        report.out(line);
        bad |= !ok;
    }
    report.code = u8::from(bad);
    report
}

impl Gate for HookScriptReference {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify hook_script_reference_gate")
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
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("hook-script-reference gate FAIL: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own argv reading: exactly `--selftest`, nothing or exactly `--check`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        if argv.is_empty() || argv == ["--check"] {
            return self.check(cx);
        }
        let mut report =
            Report::refused("usage: wz-verify hook_script_reference_gate [--check | --selftest]");
        report.code = 2;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::{check, drive, selftest, HookScriptReference, FIXTURES};
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "hook_script_reference_gate");
    }

    fn fixture(name: &str) {
        let fixture = FIXTURES.iter().find(|f| f.0 == name).unwrap();
        let (line, ok) = drive(fixture);
        assert!(ok, "{line}");
    }

    #[test]
    fn hook_script_reference_gate_passes_a_present_script() {
        fixture("present");
    }

    #[test]
    fn hook_script_reference_gate_refuses_a_missing_script() {
        fixture("missing");
    }

    #[test]
    fn hook_script_reference_gate_refuses_the_n46_shape() {
        fixture("n46-shape");
    }

    #[test]
    fn hook_script_reference_gate_claims_a_comment() {
        fixture("named-only-in-a-comment");
    }

    #[test]
    fn hook_script_reference_gate_refuses_no_hook_files() {
        fixture("no-hook-files");
    }

    #[test]
    fn hook_script_reference_gate_refuses_hooks_that_name_nothing() {
        fixture("hooks-that-name-nothing");
    }

    #[test]
    fn hook_script_reference_gate_selftest_prints_every_fixture() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(report.stdout.lines().count(), FIXTURES.len());
        assert!(report
            .stdout
            .starts_with("hook-script-reference selftest present: rc=0 want=pass ok\n"));
    }

    #[test]
    fn hook_script_reference_gate_names_every_site_of_a_missing_path() {
        let corpus = Corpus::in_memory([
            (
                ".githooks/a",
                "x scripts/lib/gone.sh\nscripts/lib/gone.sh y\n",
            ),
            (
                ".githooks/b",
                "x/scripts/lib/no.sh scripts/lib/dir/../real.sh\n",
            ),
            ("scripts/lib/real.sh", ""),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "hook-script-reference gate FAIL: `scripts/lib/gone.sh` is named at .githooks/a:1, \
             .githooks/a:2 and no such file exists. A hook that reaches for a gate which is not \
             there runs no gate and says nothing -- restore the file, or stop naming it.\n"
        );
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let r = HookScriptReference.main(&cx, &["--list".to_string()]);
        assert_eq!(
            (r.code, r.stderr.as_str()),
            (
                2,
                "usage: wz-verify hook_script_reference_gate [--check | --selftest]\n"
            )
        );
    }
}
