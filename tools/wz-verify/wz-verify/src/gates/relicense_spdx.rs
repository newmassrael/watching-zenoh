// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `relicense_spdx`: no tracked file still carries the SPDX expression the tree moved away from.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate's check as `scripts/wz-verify.sh
//! relicense_spdx`, in place of its script. The script stays for `--apply`, which rewrites the
//! tree, and for its selftest.
//!
//! The port of `scripts/lib/relicense_spdx.py`, whose docstring says why the substitution is an
//! exact literal, why the count is the verdict, and why a mode is required. The old expression
//! is built by concatenation here as it is there: this file is itself a tracked file the check
//! reads, and a whole literal would make it its own straggler.
//!
//! Deliberate differences:
//!
//! 1. `--apply`, the mode that rewrites the tree, is not ported: the port reads the tree and
//!    never writes it, so `--apply` is refused on stderr, exit 2, naming the script that does
//!    it. Its rewrite is computed as data (the file and its new text), which is what the
//!    selftest's write arms judge.
//! 2. The selftest drives each arm in process over an in-memory tree; the script runs itself as
//!    a child process in a fixture `git init` tree. The arms, their labels and the lines a
//!    failing arm prints are the script's.
//! 3. The files are the corpus's in git's order (`git ls-files`'s), skipping the same
//!    prefixes; the corpus also holds an untracked file git does not ignore, which `ls-files`
//!    leaves out.

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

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

const OLD: &str = concat!(
    "AGPL-3.0-or-later",
    " OR LicenseRef-watching-zenoh-Commercial"
);
const NEW: &str = concat!(
    "LicenseRef-watching-zenoh-NonCommercial-1.0",
    " OR LicenseRef-watching-zenoh-Commercial"
);
/// Skipped by path: SCE's generated output, third-party code, and the frozen ledger.
const SKIP_PREFIXES: &[&str] = &["out/", "vendor/", "docs/.atomic/"];

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("READ. Exit non-zero if any tracked file still carries the old expression. This is what the CI gate calls."),
    Arg::flag(&["--apply"], "apply").help("WRITE. Rewrite every tracked file that carries the old expression, and report how many were touched."),
    Arg::flag(&["--selftest"], "selftest").help("Drive both modes against a fixture git tree; touches nothing here."),
])
.description("Substitute this tree's SPDX licence expression, or check that no tracked file still carries the old one.")
.groups(&[
    Group {
        dests: &["check", "apply", "selftest"],
        required: false,
    },
])
.epilog("A MODE IS REQUIRED AND THERE IS NO DEFAULT. This program's two modes are READ and WRITE -- opposites rather than a default and a variant -- so it refuses to guess which one was meant. Item 523: the first version treated every argument that was not --check as a request to rewrite, so `--help` walked the tree with write intent and exited 0.");

/// The script's argparse: one optional group of three exclusive modes read with
/// `parse_known_args`, then an extra argument refused, then a missing mode refused.
fn parse(argv: &[String]) -> Result<Mode, Report> {
    let prog = prog(GATE);
    let (args, extra) = CLI.parse_known(prog, argv)?;
    if !extra.is_empty() {
        return Err(CLI
            .error(
                prog,
                &format!(
                    "unrecognized argument(s): {} -- refused rather than ignored, because the \
                     version this replaced treated anything that was not --check as a request \
                     to REWRITE the tree",
                    extra.join(" ")
                ),
            )
            .into());
    }
    if args.flag("check") {
        Ok(Mode::Check)
    } else if args.flag("apply") {
        Ok(Mode::Apply)
    } else if args.flag("selftest") {
        Ok(Mode::Selftest)
    } else {
        Err(CLI
            .error(
                prog,
                "a mode is required: --check (read) or --apply (write). There is no default -- \
                 see the epilog in --help for why guessing between them is the thing this \
                 program will not do",
            )
            .into())
    }
}
/// Every tracked file outside the skipped prefixes, in git's order.
fn tracked_files(corpus: &Corpus) -> Vec<&str> {
    corpus
        .entries()
        .iter()
        .filter(|(path, entry)| {
            entry.is_blob() && !SKIP_PREFIXES.iter().any(|p| path.starts_with(p))
        })
        .map(|(path, _)| path.as_str())
        .collect()
}

/// The file's text when it is UTF-8 and carries the old expression.
fn old_text<'c>(corpus: &'c Corpus, path: &str) -> Option<&'c str> {
    let bytes = corpus.read(path).ok()??;
    let text = std::str::from_utf8(bytes).ok()?;
    text.contains(OLD).then_some(text)
}

fn hits(corpus: &Corpus) -> Vec<&str> {
    tracked_files(corpus)
        .into_iter()
        .filter(|p| old_text(corpus, p).is_some())
        .collect()
}

/// READ: fail when any tracked file still carries the old expression.
fn check_corpus(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let hits = hits(corpus);
    if hits.is_empty() {
        report.out("relicense-spdx: OK -- no tracked file carries the old expression");
        return report;
    }
    report.out(format!(
        "relicense-spdx: FAIL -- {} tracked file(s) still",
        hits.len()
    ));
    report.out(format!("  carry `{OLD}`."));
    report.out("  A relicense that misses files leaves them under the old");
    report.out("  terms, and nothing else in this tree measures that.");
    for p in hits.iter().take(20) {
        report.out(format!("    {p}"));
    }
    if hits.len() > 20 {
        report.out(format!("    ... and {} more", hits.len() - 20));
    }
    report.code = 1;
    report
}

/// WRITE, as data: each tracked file that carries the old expression with its new text.
fn apply_plan(corpus: &Corpus) -> (Report, Vec<(String, String)>) {
    let writes: Vec<(String, String)> = tracked_files(corpus)
        .into_iter()
        .filter_map(|p| old_text(corpus, p).map(|t| (p.to_string(), t.replace(OLD, NEW))))
        .collect();
    let mut report = Report::default();
    report.out(format!("relicense-spdx: rewrote {} file(s)", writes.len()));
    (report, writes)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Check,
    Apply,
    Selftest,
}

/// One invocation over `corpus` as the selftest's arms make it: what it prints, its exit code,
/// and what it would write.
fn invoke(corpus: &Corpus, argv: &[String]) -> (Report, Vec<(String, String)>) {
    match parse(argv) {
        Ok(Mode::Check) => (check_corpus(corpus), Vec::new()),
        Ok(Mode::Apply) => apply_plan(corpus),
        Ok(Mode::Selftest) => (run_selftest(), Vec::new()),
        Err(report) => (report, Vec::new()),
    }
}

/// The selftest's tree: a straggler, and one under a skipped prefix.
fn fixture(with_vendor: bool) -> Vec<(String, String)> {
    let header = format!("# SPDX-License-Identifier: {OLD}\n");
    let mut files = vec![("a.rs".to_string(), header.clone())];
    if with_vendor {
        files.push(("vendor/b.rs".to_string(), header));
    }
    files
}

/// An arm's command line.
type Argv = &'static [&'static str];

/// The arms: a label, the argv, the exit code wanted (none: any refusal), a text the output
/// must carry, and whether the arm may write.
const ARMS: &[(&str, Argv, Option<u8>, &str, bool)] = &[
    (
        "--help answers and does not write",
        &["--help"],
        Some(0),
        "usage",
        false,
    ),
    (
        "an unknown argument is refused",
        &["--chek"],
        None,
        "--chek",
        false,
    ),
    ("a bare invocation is refused", &[], None, "--check", false),
    (
        "--check and --apply together are refused",
        &["--check", "--apply"],
        None,
        "not allowed",
        false,
    ),
    (
        "--check FAILS on a straggler",
        &["--check"],
        Some(1),
        "still",
        false,
    ),
    (
        "--apply rewrites it",
        &["--apply"],
        Some(0),
        "rewrote 1 file",
        true,
    ),
];

fn run_selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    for (label, argv, want_rc, want_text, may_write) in ARMS {
        let corpus = Corpus::in_memory(fixture(true));
        let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
        let (outcome, writes) = invoke(&corpus, &argv);
        let out = format!("{}{}", outcome.stdout, outcome.stderr);
        let mut problems = Vec::new();
        match want_rc {
            None if outcome.code == 0 => problems.push("expected a refusal, got rc=0".to_string()),
            Some(want) if outcome.code != *want => {
                problems.push(format!("rc={}, expected {want}", outcome.code))
            }
            _ => {}
        }
        if !out.contains(want_text) {
            problems.push(format!(
                "output does not carry {}",
                crate::text::py_str(want_text)
            ));
        }
        let wrote = writes.iter().any(|(p, t)| p == "a.rs" && !t.contains(OLD));
        if wrote != *may_write {
            problems.push(
                if wrote {
                    "it WROTE and must not have"
                } else {
                    "it did not write and had to"
                }
                .to_string(),
            );
        }
        if writes.iter().any(|(p, _)| p == "vendor/b.rs") {
            problems.push("it rewrote a file under a SKIP prefix".to_string());
        }
        if !problems.is_empty() {
            failures += 1;
            report.out(format!("  FAIL {label}: {}", problems.join("; ")));
            let shown = py::strip(&out);
            if !shown.is_empty() {
                let first = py::splitlines(shown).first().copied().unwrap_or_default();
                report.out(format!("       output: {first}"));
            }
        }
    }
    // The pair composes: after a write, the check passes.
    let corpus = Corpus::in_memory(fixture(false));
    let (applied, writes) = apply_plan(&corpus);
    let mut after = fixture(false);
    for (path, text) in &writes {
        if let Some(slot) = after.iter_mut().find(|(p, _)| p == path) {
            slot.1 = text.clone();
        }
    }
    let checked = check_corpus(&Corpus::in_memory(after.clone()));
    let text = &after[0].1;
    if applied.code != 0 || checked.code != 0 || !text.contains(NEW) || text.contains(OLD) {
        failures += 1;
        report.out(format!(
            "  FAIL --apply then --check: apply rc={}, check rc={}, new-expression-present={}",
            applied.code,
            checked.code,
            if text.contains(NEW) { "True" } else { "False" }
        ));
    }
    let total = ARMS.len() + 1;
    report.out(format!(
        "relicense-spdx selftest: {}/{total} arm(s) pass",
        total - failures
    ));
    report.code = u8::from(failures > 0);
    report
}

/// The gate.
pub struct RelicenseSpdx;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RelicenseSpdx;

impl Gate for RelicenseSpdx {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/relicense_spdx.py")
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
            Ok(corpus) => check_corpus(corpus),
            Err(e) => Report::refused(format!("relicense-spdx: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        run_selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match parse(argv) {
            Ok(Mode::Check) => self.check(cx),
            Ok(Mode::Selftest) => self.selftest(cx),
            Ok(Mode::Apply) => {
                let mut report = Report::default();
                report.err(
                    "relicense-spdx: --apply writes the tree, and this port only reads it; run \
                     scripts/lib/relicense_spdx.py --apply",
                );
                report.code = 2;
                report
            }
            Err(report) => report,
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
        assert_eq!(super::GATE.name(), "relicense_spdx");
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn relicense_spdx_selftest_passes_every_arm() {
        let report = run_selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(report.stdout, "relicense-spdx selftest: 7/7 arm(s) pass\n");
    }

    #[test]
    fn relicense_spdx_check_names_each_straggler_and_skips_by_path() {
        let report = check_corpus(&Corpus::in_memory(fixture(true)));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            format!(
                "relicense-spdx: FAIL -- 1 tracked file(s) still\n  carry `{OLD}`.\n  A \
                 relicense that misses files leaves them under the old\n  terms, and nothing \
                 else in this tree measures that.\n    a.rs\n"
            )
        );
        let clean = Corpus::in_memory([("a.rs", NEW), ("out/x.rs", OLD), ("docs/.atomic/s", OLD)]);
        assert_eq!(
            check_corpus(&clean).stdout,
            "relicense-spdx: OK -- no tracked file carries the old expression\n"
        );
    }

    #[test]
    fn relicense_spdx_check_lists_twenty_and_counts_the_rest() {
        let files: Vec<(String, String)> = (0..23)
            .map(|k| (format!("f{k:02}.rs"), OLD.to_string()))
            .collect();
        let report = check_corpus(&Corpus::in_memory(files));
        assert!(report.stdout.contains("    f19.rs\n    ... and 3 more\n"));
        assert!(!report.stdout.contains("f20.rs"));
    }

    #[test]
    fn relicense_spdx_mirrors_its_argparse() {
        let bare = parse(&argv(&[])).unwrap_err();
        assert_eq!(bare.code, 2);
        assert!(bare.stderr.starts_with(
            "usage: relicense_spdx.py [-h] [--check | --apply | --selftest]\nrelicense_spdx.py: \
             error: a mode is required: --check (read)"
        ));
        let typo = parse(&argv(&["--chek"])).unwrap_err();
        assert!(typo
            .stderr
            .contains("error: unrecognized argument(s): --chek -- refused rather than ignored"));
        let both = parse(&argv(&["--check", "--apply"])).unwrap_err();
        assert!(both
            .stderr
            .ends_with("error: argument --apply: not allowed with argument --check\n"));
        assert_eq!(parse(&argv(&["--ch"])).ok(), Some(Mode::Check));
        assert_eq!(parse(&argv(&["--sel"])).ok(), Some(Mode::Selftest));
    }

    #[test]
    fn relicense_spdx_refuses_to_write_the_tree() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &argv(&["--apply"]));
        assert_eq!(report.code, 2);
        assert!(report.stderr.contains("this port only reads it"));
        let (_, writes) = apply_plan(&Corpus::in_memory(fixture(true)));
        assert_eq!(
            writes,
            [(
                "a.rs".to_string(),
                format!("# SPDX-License-Identifier: {NEW}\n")
            )]
        );
    }
}
