// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `accept-deadline`: a test that spawns an external process never waits forever in `accept()`
//! for it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! accept_deadline_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. The population is
//! `test_sources.under(root, "crates/**/tests")` ([`crate::pylib::test_sources::under`]), read
//! through the corpus.
//!
//! # The rule
//!
//! An `accept()` in an integration test (`crates/**/tests/*.rs`), or in the harness library those
//! tests share ([`HARNESS`]), of a file that spawns an external process (`Command::new` or
//! `CARGO_BIN_EXE`) must have a deadline, because its partner is a
//! foreign binary that can die, misread its argv or be built without the feature under test, and a
//! test that waits forever does not fail: it spends the job and hides every verdict after it. A
//! site passes when `timeout` or `deadline` appears in the six lines above it, or when it is a
//! non-blocking listener (`set_nonblocking(true)` in the file) polled in a loop its owner ends with
//! a stop flag. Accepts whose partner is in the same process are out of scope; they are counted and
//! printed. The library is read because a relay the tests share accepts there for all of them.
//!
//! The script takes no option but `--selftest`, found anywhere in its arguments; every other
//! argument is ignored, and `run-ci.sh` runs it with none.
//!
//! # Differences from the script
//! 1. The test sources are the corpus's (`pylib::test_sources`, difference 1): an ignored file
//!    under a crate's `tests/` is read by the script and not here.

use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::test_sources;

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

const WINDOW: usize = 6;
const SPAWN_MARKERS: [&str; 2] = ["Command::new", "CARGO_BIN_EXE"];
const DEADLINE_MARKERS: [&str; 2] = ["timeout", "deadline"];
/// The owner-stopped poll loop: a `while !<flag>.load(` head in the window over a listener the
/// file makes non-blocking.
static STOP_LOOP: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"while\s+!\s*[\w.]+\.load\(", pyre::NONE));
const NONBLOCKING_MARKER: &str = "set_nonblocking(true)";

const MIN_TEST_FILES: usize = 100;
const MIN_ACCEPT_SITES: usize = 20;
const MIN_SPAWNING_SITES: usize = 10;

fn has_deadline(lines: &[&str], index: usize) -> bool {
    let window = lines[index.saturating_sub(WINDOW)..=index].join("\n");
    if DEADLINE_MARKERS
        .iter()
        .any(|marker| window.contains(marker))
    {
        return true;
    }
    STOP_LOOP.search(&window).is_some()
        && lines.iter().any(|line| line.contains(NONBLOCKING_MARKER))
}

/// The library whose helpers the integration tests that spawn a foreign process run on.
pub const HARNESS: &str = "crates/wz-integration-tests/src/";

/// What the scan finds.
struct Scan {
    files: usize,
    total_sites: usize,
    in_scope: usize,
    out_of_scope: usize,
    violations: Vec<(String, usize, String)>,
}

fn scan(corpus: &Corpus) -> Result<Scan, String> {
    let mut files = test_sources::under(corpus, "crates/**/tests")?;
    files.extend(
        corpus
            .files()
            .iter()
            .map(|file| file.path())
            .filter(|path| path.starts_with(HARNESS) && path.ends_with(".rs"))
            .map(str::to_string),
    );
    let mut found = Scan {
        files: files.len(),
        total_sites: 0,
        in_scope: 0,
        out_of_scope: 0,
        violations: Vec::new(),
    };
    for path in &files {
        let text = match corpus.text(path) {
            Ok(Some(text)) => text,
            Ok(None) => return Err(format!("{path}: not a file of the tree")),
            Err(e) => return Err(e.to_string()),
        };
        let spawns = SPAWN_MARKERS.iter().any(|marker| text.contains(marker));
        let lines = py::splitlines(text);
        for (index, line) in lines.iter().enumerate() {
            if !line.contains(".accept()") {
                continue;
            }
            found.total_sites += 1;
            if !spawns {
                found.out_of_scope += 1;
                continue;
            }
            found.in_scope += 1;
            if has_deadline(&lines, index) {
                continue;
            }
            found
                .violations
                .push((path.clone(), index + 1, py::strip(line).to_string()));
        }
    }
    Ok(found)
}

/// The gate.
pub struct AcceptDeadline;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AcceptDeadline;

impl Gate for AcceptDeadline {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify accept_deadline_lint")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|arg| arg == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn check(&self, cx: &Context) -> Report {
        let found = match cx.corpus().map_err(|e| e.to_string()).and_then(scan) {
            Ok(found) => found,
            Err(message) => return Report::refused(format!("accept-deadline FAIL: {message}")),
        };
        let mut report = Report::default();
        report.out(format!(
            "accept-deadline: {} test file(s), {} accept site(s) \
             -- {} in scope (the test spawns an external process), \
             {} out of scope (in-process partner)",
            found.files, found.total_sites, found.in_scope, found.out_of_scope
        ));
        for (what, count, floor) in [
            ("test files", found.files, MIN_TEST_FILES),
            ("accept sites", found.total_sites, MIN_ACCEPT_SITES),
            ("in-scope sites", found.in_scope, MIN_SPAWNING_SITES),
        ] {
            if count < floor {
                report.err(format!(
                    "accept-deadline FAIL: only {count} {what} found, floor is {floor}. \
                     This gate is measuring less than it was built to measure -- read it \
                     before lowering the floor."
                ));
                report.code = 1;
                return report;
            }
        }
        if !found.violations.is_empty() {
            report.err(format!(
                "accept-deadline FAIL: {} accept(s) wait forever for a process the test spawned:",
                found.violations.len()
            ));
            for (path, line, src) in &found.violations {
                report.err(format!("  {path}:{line}: {src}"));
            }
            report.err(
                "\nIf the spawned partner never dials -- it died, it mis-read its argv, it \
                 was built without the feature under test -- this accept never returns. The \
                 test does not fail; the JOB is cancelled on its timeout and every verdict \
                 after it is lost. That is not hypothetical: it is how R2082's hosted \
                 `demo-spawning e2e` job reported nothing at all.\n\
                 Fix: wrap it -- `tokio::time::timeout(D, listener.accept()).await` for the \
                 async shape, or a non-blocking poll loop against an `Instant` deadline for \
                 the blocking one. Say WHY the partner might be missing in the panic text; \
                 that message is the whole point of the deadline.",
            );
            report.code = 1;
            return report;
        }
        report.out("accept-deadline: OK -- every in-scope accept is under a deadline");
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        for line in &failures {
            report.err(*line);
        }
        let ok = failures.is_empty();
        report.out(format!(
            "accept-deadline selftest: {}",
            if ok { "OK" } else { "FAILED" }
        ));
        report.code = if ok { 0 } else { 1 };
        report
    }
}

/// The selftest's verdict on one file: every in-scope accept is under a deadline.
fn verdict(text: &str, spawns: bool) -> bool {
    let lines = py::splitlines(text);
    for (index, line) in lines.iter().enumerate() {
        if !line.contains(".accept()") {
            continue;
        }
        if !spawns {
            continue;
        }
        if !has_deadline(&lines, index) {
            return false;
        }
    }
    true
}

const BARE: &str = "Command::new(\"x\");\nlet (s, _) = listener.accept().await.unwrap();\n";
const FIXED: &str = concat!(
    "Command::new(\"x\");\n",
    "let a = tokio::time::timeout(D, listener.accept()).await;\n",
    "let (s, _) = a.unwrap().unwrap();\n",
);
const POLLED: &str = concat!(
    "Command::new(\"x\");\n",
    "listener.set_nonblocking(true).unwrap();\n",
    "while !shared.stop.load(Ordering::SeqCst) {\n",
    "    let client = match listener.accept() {\n",
);

fn far() -> String {
    format!(
        "Command::new(\"x\");\nlet d = Instant::now() + D;\n{}let (s, _) = listener.accept().unwrap();\n",
        "// filler\n".repeat(WINDOW)
    )
}

fn blocking_stop() -> String {
    POLLED.replace("listener.set_nonblocking(true).unwrap();\n", "")
}

/// The selftest's failure lines, in its order.
fn selftest_failures() -> Vec<&'static str> {
    let mut failures = Vec::new();
    if !verdict(POLLED, true) {
        failures.push("selftest FAIL: a non-blocking accept under a stop flag was rejected");
    }
    if verdict(&blocking_stop(), true) {
        failures.push(
            "selftest FAIL: a stop flag over a blocking accept was accepted -- it never ends \
             a wait the partner never ends",
        );
    }
    if verdict(BARE, true) {
        failures.push("selftest FAIL: a bare accept in a spawning file was accepted");
    }
    if !verdict(FIXED, true) {
        failures.push("selftest FAIL: a deadlined accept was rejected");
    }
    if !verdict(BARE, false) {
        failures.push("selftest FAIL: an in-process accept was pulled into scope");
    }
    if verdict(&far(), true) {
        failures.push(
            "selftest FAIL: a deadline further than the window was counted -- the \
             window is the rule, so it has to bind",
        );
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::{blocking_stop, far, scan, selftest_failures, verdict, BARE, FIXED, POLLED};
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "accept_deadline_lint");
    }

    #[test]
    fn accept_deadline_passes_a_non_blocking_accept_under_a_stop_flag() {
        assert!(verdict(POLLED, true));
    }

    #[test]
    fn accept_deadline_refuses_a_stop_flag_over_a_blocking_accept() {
        assert!(!verdict(&blocking_stop(), true));
    }

    #[test]
    fn accept_deadline_refuses_a_bare_accept_in_a_spawning_file() {
        assert!(!verdict(BARE, true));
    }

    #[test]
    fn accept_deadline_passes_a_deadlined_accept() {
        assert!(verdict(FIXED, true));
    }

    #[test]
    fn accept_deadline_leaves_an_in_process_accept_out_of_scope() {
        assert!(verdict(BARE, false));
    }

    #[test]
    fn accept_deadline_binds_the_window() {
        assert!(!verdict(&far(), true));
    }

    #[test]
    fn accept_deadline_selftest_passes() {
        assert_eq!(selftest_failures(), Vec::<&str>::new());
    }

    #[test]
    fn accept_deadline_scan_counts_scope_and_names_a_violation() {
        let corpus = Corpus::in_memory([
            ("crates/a/tests/spawn.rs", BARE),
            ("crates/a/tests/fixed.rs", FIXED),
            (
                "crates/b/tests/self.rs",
                "let (s, _) = l.accept().unwrap();\n",
            ),
            ("crates/b/src/lib.rs", BARE),
            ("crates/wz-integration-tests/src/lib.rs", BARE),
        ]);
        let found = scan(&corpus).unwrap();
        assert_eq!(
            (
                found.files,
                found.total_sites,
                found.in_scope,
                found.out_of_scope
            ),
            (4, 4, 3, 1)
        );
        assert_eq!(
            found.violations,
            [
                "crates/a/tests/spawn.rs",
                "crates/wz-integration-tests/src/lib.rs"
            ]
            .map(|path| (
                path.to_string(),
                2,
                "let (s, _) = listener.accept().await.unwrap();".to_string()
            ))
        );
    }
}
