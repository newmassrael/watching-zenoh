// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `discarded-evidence lint`: refuse a child process whose stdout is captured and stderr binned.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! discarded_evidence_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A child process whose stdout is captured must not have its stderr binned. Inside one `Command`
//! builder chain, bounded by the `.spawn()`, `.status()` or `.output()` that ends it,
//! `.stdout(Stdio::from(..))` together with `.stderr(Stdio::null())` is a finding, in either order.
//! The reverse (stdout nulled, stderr captured) is the deliberate shape for the programs that log
//! on stderr, and a chain that nulls both has no reader to mislead, so neither is flagged.
//!
//! # Differences from the script
//!
//! 1. The files scanned are the corpus's `crates/**.rs`: the tracked ones and the untracked ones
//!    git does not ignore, where the Python walks the directory, so the count of sources scanned
//!    leaves out an ignored file outside a `target` directory.
//! 2. A source that is not UTF-8 is refused with a line naming it (exit 1), where the Python dies
//!    with a `UnicodeDecodeError` traceback (exit 1).
//! 3. The script has no selftest and reads no argument; `--selftest` runs the check, and the
//!    named cargo tests drive the chain scan over fixtures.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const CRATES: &str = "crates";

static CHAIN_START: LazyLock<Re> = LazyLock::new(|| Re::new(r"Command::new\(", pyre::NONE));
static CHAIN_END: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.(?:spawn|status|output)\(\)", pyre::NONE));
static STDOUT_CAPTURED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.stdout\(Stdio::from\(", pyre::NONE));
static STDERR_BINNED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.stderr\(Stdio::null\(\)\)", pyre::NONE));

const FIX: &str = "\nLayer C0 FAIL: a child process has its stdout CAPTURED and its stderr binned.\nThe capture exists because something reads it on failure, and a C program under\ntest (zenoh-pico, openssl) reports why it refused on stderr -- so the stream with\nthe answer is the one being dropped. Layer E lost two failures this way before the\nshape was found (R311y606).\n\nFix: clone the capture handle for both ends.\n\n    .stderr(Stdio::from(out.try_clone().expect(\"dup stderr handle\")))\n    .stdout(Stdio::from(out))\n\nOrder matters -- `Stdio::from` MOVES the handle, so clone before you move.\n";

/// Every chain in `text` that captures stdout and bins stderr: (its first line, that line).
pub fn findings_in(text: &str) -> Vec<(usize, String)> {
    let lines = py::splitlines(text);
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut captured = false;
    let mut binned = false;
    for (i, line) in lines.iter().enumerate() {
        let i = i + 1;
        if CHAIN_START.is_match(line) {
            start = Some(i);
            captured = false;
            binned = false;
        }
        let Some(first) = start else {
            continue;
        };
        captured |= STDOUT_CAPTURED.is_match(line);
        binned |= STDERR_BINNED.is_match(line);
        if CHAIN_END.is_match(line) {
            if captured && binned {
                out.push((first, py::strip(lines[first - 1]).to_string()));
            }
            start = None;
        }
    }
    out
}

/// The rust sources under `crates/`, target directories excluded, in pathlib's order (by
/// component).
fn sources(corpus: &Corpus) -> Vec<&String> {
    let prefix = format!("{CRATES}/");
    let mut paths: Vec<&String> = corpus
        .entries_in(&[format!("{prefix}**/*.rs")])
        .map(|(path, _)| path)
        .filter(|p| {
            p.ends_with(".rs")
                && p.strip_prefix(&prefix)
                    .is_some_and(|rel| !rel.split('/').any(|part| part == "target"))
        })
        .collect();
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    paths
}

/// The lint over a tree.
pub fn lint(corpus: &Corpus) -> Report {
    let sources = sources(corpus);
    if sources.is_empty() {
        let crates = corpus
            .root()
            .map_or(CRATES.to_string(), |r| r.join(CRATES).display().to_string());
        return Report::refused(format!(
            "discarded-evidence lint: found NO rust source under {crates} -- the scan is broken, not the tree"
        ));
    }
    let mut findings = Vec::new();
    for path in &sources {
        let text = match corpus.read(path) {
            Ok(Some(bytes)) => match std::str::from_utf8(bytes) {
                Ok(text) => py::universal_newlines(text),
                Err(e) => {
                    return Report::refused(format!(
                        "discarded-evidence lint: {path} is not UTF-8 ({e})"
                    ))
                }
            },
            Ok(None) => continue,
            Err(e) => return Report::refused(format!("discarded-evidence lint: {e}")),
        };
        for (line, first) in findings_in(&text) {
            findings.push(format!("  {path}:{line}: {first}"));
        }
    }
    let mut report = Report::default();
    report.out(format!(
        "discarded-evidence lint: {} rust source(s) scanned, {} finding(s)",
        sources.len(),
        findings.len()
    ));
    if !findings.is_empty() {
        report.err(FIX);
        for finding in findings {
            report.err(finding);
        }
        report.code = 1;
    }
    report
}

/// The gate.
pub struct DiscardedEvidence;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DiscardedEvidence;

impl Gate for DiscardedEvidence {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify discarded_evidence_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => lint(corpus),
            Err(e) => Report::refused(format!("discarded-evidence lint: {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "discarded_evidence_lint");
    }

    const CHAINS: &str = "fn f() {\n    let a = Command::new(\"pico\")\n        .stderr(Stdio::null())\n        .stdout(Stdio::from(out))\n        .spawn();\n    let b = Command::new(\"zenohd\")\n        .stdout(Stdio::null())\n        .stderr(Stdio::from(log))\n        .spawn();\n    let c = Command::new(\"x\").stdout(Stdio::null()).stderr(Stdio::null()).status();\n    let d = Command::new(\"y\").stdout(Stdio::from(o)).status();\n    let e = Command::new(\"z\").stderr(Stdio::null()).output();\n}\n";

    #[test]
    fn discarded_evidence_lint_flags_only_a_captured_stdout_with_a_binned_stderr() {
        assert_eq!(
            findings_in(CHAINS),
            [(2, "let a = Command::new(\"pico\")".to_string())]
        );
    }

    #[test]
    fn discarded_evidence_lint_keeps_adjacent_chains_apart() {
        let text = "Command::new(\"a\").stdout(Stdio::from(o)).spawn();\nCommand::new(\"b\").stderr(Stdio::null()).spawn();\n";
        assert_eq!(findings_in(text), Vec::<(usize, String)>::new());
    }

    #[test]
    fn discarded_evidence_lint_reports_counts_and_findings() {
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs", CHAINS),
            ("crates/a/target/debug/x.rs", CHAINS),
            ("crates/b-c/src/x.rs", ""),
            ("crates/b/src/x.rs", ""),
        ]);
        let report = lint(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "discarded-evidence lint: 3 rust source(s) scanned, 1 finding(s)\n"
        );
        assert!(report.stderr.ends_with(
            "clone before you move.\n\n  crates/a/src/lib.rs:2: let a = Command::new(\"pico\")\n"
        ));
        assert_eq!(
            sources(&corpus),
            [
                "crates/a/src/lib.rs",
                "crates/b/src/x.rs",
                "crates/b-c/src/x.rs"
            ]
        );
    }

    #[test]
    fn discarded_evidence_lint_refuses_an_empty_scan() {
        let report = lint(&Corpus::in_memory([("docs/x.md", "")]));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "discarded-evidence lint: found NO rust source under crates -- the scan is broken, not the tree\n"
        );
    }
}
