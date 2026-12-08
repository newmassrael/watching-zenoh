// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `deny-diagnostic`: every host that branches on `AdminAnswerOutcome::DeniedRead` emits the
//! deny diagnostic, through the one function that words it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! deny_diagnostic_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every host that branches on `AdminAnswerOutcome::DeniedRead` emits the deny diagnostic the
//! library words. The population is every line that compares against the variant (`==
//! ...::DeniedRead`), which separates hosts from the library that produces it and the tests that
//! assert it, with no file list; the branch the comparison drives, walked by brace balance from the
//! brace that opens it, must call `denied_read_diagnostic`. A population of zero is a failure, and
//! so is the wording function going missing. It checks that the code emits, not that the line
//! reaches stderr.
//!
//! # Differences from the script
//!
//! 1. The sources are the corpus's `.rs` files under `crates/`: tracked, and untracked but not
//!    ignored. The script walks the disk (`rglob`), so it also reads ignored files, a build's
//!    `target` tree under `crates/` among them.
//! 2. The selftest's fixture trees are in-memory corpora, not temporary directories.

use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &[],
};

const CRATES: &str = "crates";
/// The wording's single source, and the call every host must make.
const WORDING_FN: &str = "denied_read_diagnostic";
static WORDING_DEF: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"^\s*pub fn {WORDING_FN}\s*\("), pyre::M));
/// A host site: it compares, which is what a branch does.
static COMPARE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"==\s*(?:[A-Za-z0-9_:]*::)?AdminAnswerOutcome::DeniedRead",
        pyre::NONE,
    )
});

/// The block opened at or after `start`, by brace balance, within 400 lines.
fn if_body(lines: &[&str], start: usize) -> String {
    let mut depth = 0i64;
    let mut opened = false;
    let mut out = Vec::new();
    for line in lines.iter().skip(start).take(400) {
        out.push(*line);
        for c in line.bytes() {
            if c == b'{' {
                depth += 1;
                opened = true;
            } else if c == b'}' {
                depth -= 1;
            }
        }
        if opened && depth <= 0 {
            break;
        }
    }
    out.join("\n")
}

/// The script's `run`: its report, or the message it exits with (`SystemExit`).
fn run(corpus: &Corpus) -> Result<Report, String> {
    let mut sources = Vec::new();
    for file in corpus.rust_sources(CRATES) {
        sources.push((file.path(), file.text().map_err(|e| e.to_string())?));
    }
    if sources.is_empty() && !corpus.entries().keys().any(|p| p.starts_with("crates/")) {
        return Err(format!("deny-diagnostic: FAIL -- {CRATES} is missing"));
    }
    sources.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    let wording_defined = sources
        .iter()
        .any(|(_, text)| text.contains(WORDING_FN) && WORDING_DEF.is_match(text));
    if !wording_defined {
        return Err(format!(
            "deny-diagnostic: FAIL -- no `pub fn {WORDING_FN}` anywhere under {CRATES}. That \
             function is the ONE place the deny sentence is worded; without it every host has \
             necessarily gone back to writing it by hand, which is the exact state R2329 \
             removed. A requirement that cannot be satisfied must not pass."
        ));
    }
    let mut sites = 0;
    let mut fail = Vec::new();
    for (path, text) in &sources {
        if !text.contains("DeniedRead") {
            continue;
        }
        let lines = py::splitlines(text);
        for (i, line) in lines.iter().enumerate() {
            if !COMPARE_RE.is_match(line) {
                continue;
            }
            sites += 1;
            if !if_body(&lines, i).contains(WORDING_FN) {
                fail.push(format!(
                    "  deny-diagnostic: SILENT   {path}:{}\n    This host branches on \
                     `AdminAnswerOutcome::DeniedRead` and its branch never calls \
                     `{WORDING_FN}`.\n    `#[must_use]` made you LOOK at the outcome; it cannot \
                     make you say anything. A read gate that denies SILENTLY is the asymmetry the \
                     enum was introduced to remove — the write host has always logged.\n    Fix: \
                     `log::error!(\"{{}}\", wz_admin::adminspace::{WORDING_FN}(view.keyexpr()))`. \
                     Do not re-inline the sentence: five hand-written copies is the state this \
                     gate exists to prevent, and a witness greps for ONE spelling.",
                    i + 1
                ));
            }
        }
    }
    if sites == 0 {
        return Err("deny-diagnostic: FAIL -- derived ZERO hosts branching on \
                    `AdminAnswerOutcome::DeniedRead`. A gate that found no subjects must not \
                    report a pass; either the comparison is spelled some way this reader does not \
                    match, or the admin read gate has lost its hosts."
            .to_string());
    }
    let mut report = Report::default();
    report.out(format!(
        "  deny-diagnostic: {sites} host(s) branch on DeniedRead, each emitting via \
         `{WORDING_FN}`"
    ));
    report.out(
        "  deny-diagnostic: NOT covered here -- that the line reaches stderr at runtime. This \
         reads the call sites mechanically; no lane captures the demo's stderr and greps for the \
         sentence, which is open-debt item 13's own residue",
    );
    if !fail.is_empty() {
        report.out("");
        for line in fail {
            report.out(line);
        }
        report.code = 1;
    }
    Ok(report)
}

fn check(corpus: &Corpus) -> Report {
    run(corpus).unwrap_or_else(Report::refused)
}

const HOST: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                    // a comment between the branch and the emit, as the demo has\n        \
                    log::error!(\"{}\", denied_read_diagnostic(view.keyexpr()));\n    }\n}\n";
const LIB: &str =
    "pub fn denied_read_diagnostic(keyexpr: &str) -> String { format!(\"{keyexpr}\") }\n";
const SILENT: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                      // consumed, and says nothing\n        return;\n    }\n}\n";
const INLINED: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                       log::error!(\"Received GET on '{}' but adminspace.permissions.read=false \"\n\
                       \x20                   \"in configuration\", view.keyexpr());\n    }\n}\n";
const PRODUCER: &str = "fn produce() -> AdminAnswerOutcome {\n    return \
                        AdminAnswerOutcome::DeniedRead;\n}\n#[test]\nfn t() { \
                        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead); }\n";

/// What a fixture tree's run ends with: its exit code, 2 for a `SystemExit`.
fn drive(files: &[(&str, String)]) -> u8 {
    let corpus = Corpus::in_memory(
        files
            .iter()
            .map(|(rel, body)| (format!("{CRATES}/{rel}"), body.clone())),
    );
    match run(&corpus) {
        Ok(report) => report.code,
        Err(_) => 2,
    }
}

/// A selftest tree: each file's path and text.
type Tree = Vec<(&'static str, String)>;

/// The selftest's shapes: what each shows, its tree, and the code it must end with.
fn shapes() -> Vec<(&'static str, Tree, u8)> {
    let lib = || ("a/src/lib.rs", LIB.to_string());
    vec![
        (
            "a host that emits via the shared wording was reported as failing",
            vec![lib(), ("b/src/host.rs", HOST.to_string())],
            0,
        ),
        (
            "a host that branches and emits nothing was not caught",
            vec![lib(), ("b/src/host.rs", SILENT.to_string())],
            1,
        ),
        (
            "a host that re-inlined the sentence was accepted",
            vec![lib(), ("b/src/host.rs", INLINED.to_string())],
            1,
        ),
        (
            "returns and asserts were counted as hosts, or zero hosts did not fail",
            vec![("a/src/lib.rs", format!("{LIB}{PRODUCER}"))],
            2,
        ),
        (
            "a tree with no wording function did not hard-fail",
            vec![("b/src/host.rs", HOST.to_string())],
            2,
        ),
    ]
}

fn selftest() -> Report {
    let failures: Vec<&str> = shapes()
        .into_iter()
        .filter(|(_, files, want)| drive(files) != *want)
        .map(|(failure, _, _)| failure)
        .collect();
    let mut report = Report::default();
    if !failures.is_empty() {
        report.code = 1;
        report.out("  deny-diagnostic: SELFTEST FAILED");
        for f in failures {
            report.out(format!("    - {f}"));
        }
        return report;
    }
    report.out(
        "  deny-diagnostic: selftest passed (silent host, re-inlined host, 2 hard failures, 1 \
         clean)",
    );
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree (default)"),
    Arg::flag(&["--selftest"], "selftest").help("drive the shapes against fixtures"),
])
.description("Every host branching on AdminAnswerOutcome::DeniedRead must emit the deny diagnostic, through the one function that words it.");

/// The gate.
pub struct DenyDiagnostic;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DenyDiagnostic;

impl Gate for DenyDiagnostic {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify deny_diagnostic_gate")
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
            Err(e) => Report::refused(format!("deny-diagnostic: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "deny_diagnostic_gate");
    }

    fn holds(index: usize) {
        let (failure, files, want) = shapes().swap_remove(index);
        assert_eq!(drive(&files), want, "{failure}");
    }

    #[test]
    fn deny_diagnostic_passes_a_host_emitting_the_shared_wording() {
        holds(0);
    }

    #[test]
    fn deny_diagnostic_catches_a_silent_host() {
        holds(1);
    }

    #[test]
    fn deny_diagnostic_catches_a_re_inlined_sentence() {
        holds(2);
    }

    #[test]
    fn deny_diagnostic_does_not_count_the_producer_or_its_tests() {
        holds(3);
    }

    #[test]
    fn deny_diagnostic_hard_fails_without_the_wording_function() {
        holds(4);
    }

    #[test]
    fn deny_diagnostic_prints_the_script_s_lines() {
        assert_eq!(selftest().code, 0);
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs".to_string(), LIB.to_string()),
            ("crates/b/src/host.rs".to_string(), SILENT.to_string()),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "  deny-diagnostic: 1 host(s) branch on DeniedRead, each emitting via \
             `denied_read_diagnostic`"
        );
        assert_eq!(lines[2], "");
        assert_eq!(
            lines[3],
            "  deny-diagnostic: SILENT   crates/b/src/host.rs:2"
        );
        assert_eq!(
            lines[6],
            "    Fix: `log::error!(\"{}\", \
             wz_admin::adminspace::denied_read_diagnostic(view.keyexpr()))`. Do not re-inline \
             the sentence: five hand-written copies is the state this gate exists to prevent, and \
             a witness greps for ONE spelling."
        );
        let empty = check(&Corpus::in_memory([("README.md", "x")]));
        assert_eq!(empty.stderr, "deny-diagnostic: FAIL -- crates is missing\n");
    }
}
