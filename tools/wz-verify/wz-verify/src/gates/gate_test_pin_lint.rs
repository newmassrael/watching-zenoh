// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `gate_test_pin_lint`: every test name a run-ci.sh lane pins (`for name in \` ... `do`) is
//! still declared as a function in the crate that lane tests.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! gate_test_pin_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every test name a run-ci lane pins (a `for name in ... do` block) is still declared as a
//! function in the crate that lane tests, which is read from the nearest `cargo test -p` above the
//! block; only the leaf of a pinned path is checked. A pin whose test was renamed, deleted or moved
//! to another crate is a finding, because the lane would pass with fewer tests or go red on a test
//! that was only rehoused.
//!
//! # Differences from the script
//!
//! 1. The file a first argument names is read from the tree, by its path from the root; the
//!    script reads it from the disk, so a fixture outside the tree reads there and is "cannot
//!    read" here.
//! 2. A crate's sources are the corpus's `.rs` files under its `src`, `tests` and `benches`
//!    (tracked, and untracked ones git does not ignore); the script walks them with `rglob`,
//!    ignored files included.
//! 3. A file the gate reads that is not UTF-8 is read with each invalid sequence replaced; the
//!    script ends with a `UnicodeDecodeError` traceback.
//! 4. The script has no selftest; the port's selftest is its check, while `main` reads a
//!    `--selftest` argument as the script does, as a run-ci file to read.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

const RUN_CI: &str = "scripts/run-ci.sh";
const BLOCK_OPENER: &str = "for name in \\";
/// How far back a block may look for the cargo invocation that produced the listing it greps.
const LOOKBACK: usize = 120;

static CARGO_TEST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"cargo test -p ([a-z0-9_-]+)", pyre::NONE));
static FN_DECL: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([a-z0-9_]+)\s*\(", pyre::NONE));
static PACKAGE_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"\s*name\s*=\s*"([^"]+)""#, pyre::NONE));

fn text_of(corpus: &Corpus, path: &str) -> Option<String> {
    match corpus.text(path) {
        Ok(Some(text)) => Some(py::universal_newlines(text)),
        _ => None,
    }
}

/// Package name to crate directory, read from each `crates/*/Cargo.toml`.
fn package_dirs(corpus: &Corpus) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for file in corpus.files_in(&["crates/*/Cargo.toml"]) {
        let path = file.path();
        let Some(dir) = path.strip_suffix("/Cargo.toml") else {
            continue;
        };
        if !dir.starts_with("crates/") || dir["crates/".len()..].contains('/') {
            continue;
        }
        let Some(text) = text_of(corpus, path) else {
            continue;
        };
        if let Some(m) = py::splitlines(&text)
            .into_iter()
            .find_map(|line| PACKAGE_NAME.match_(line))
        {
            out.insert(m.g(1).to_string(), dir.to_string());
        }
    }
    out
}

/// Every `fn <name>(` under a crate's `src/`, `tests/` and `benches/`.
fn declared_fns(corpus: &Corpus, crate_dir: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for sub in ["src", "tests", "benches"] {
        for file in corpus.rust_sources(&format!("{crate_dir}/{sub}")) {
            if let Ok(text) = file.text() {
                names.extend(
                    FN_DECL
                        .finditer(text)
                        .into_iter()
                        .map(|m| m.g(1).to_string()),
                );
            }
        }
    }
    names
}

/// One pinned-name block: its 1-based line, the crate its lane tests, and the names.
type Block = (usize, Option<String>, Vec<String>);

fn pin_blocks(lines: &[&str]) -> Vec<Block> {
    let mut blocks = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if py::strip(line) != BLOCK_OPENER {
            continue;
        }
        let lowest = (i + 1).saturating_sub(LOOKBACK);
        let crate_name = (lowest..=i)
            .rev()
            .find_map(|j| CARGO_TEST.search(lines[j]).map(|m| m.g(1).to_string()));
        let mut names = Vec::new();
        let mut k = i + 1;
        while k < lines.len() && py::strip(lines[k]) != "do" {
            let name = py::strip(py::strip(lines[k]).trim_end_matches('\\'));
            if !name.is_empty() {
                names.push(name.to_string());
            }
            k += 1;
        }
        blocks.push((i + 1, crate_name, names));
    }
    blocks
}

/// The lint over the run-ci text at `run_ci` (a path from the root), named `shown` when it
/// cannot be read.
fn lint(corpus: &Corpus, run_ci: &str, shown: &str, crates_shown: &str) -> Report {
    let mut report = Report::default();
    let Some(text) = text_of(corpus, run_ci) else {
        report.err(format!("gate-test-pin: cannot read {shown}"));
        report.code = 1;
        return report;
    };
    if corpus.under("crates").is_empty() {
        report.err(format!("gate-test-pin: cannot read {crates_shown}"));
        report.code = 1;
        return report;
    }
    let lines = py::splitlines(&text);
    let place = py::basename(run_ci);
    let blocks = pin_blocks(&lines);
    let packages = package_dirs(corpus);
    let mut failures = Vec::new();
    if blocks.is_empty() {
        failures.push(format!(
            "  gate-test-pin FAIL: no pinned-name block found in {place} -- either the lanes lost \
             their pins or this lint lost its anchor"
        ));
    }
    let mut total = 0;
    let mut fns: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (line_no, crate_name, names) in &blocks {
        let Some(crate_name) = crate_name else {
            failures.push(format!(
                "  gate-test-pin FAIL: the pin block at {place}:{line_no} has no `cargo test -p \
                 <crate>` within {LOOKBACK} lines above it, so the crate its names live in cannot \
                 be decided"
            ));
            continue;
        };
        if names.is_empty() {
            failures.push(format!(
                "  gate-test-pin FAIL: the pin block at {place}:{line_no} is empty"
            ));
            continue;
        }
        let Some(crate_dir) = packages.get(crate_name) else {
            failures.push(format!(
                "  gate-test-pin FAIL: {place}:{line_no} pins names in `{crate_name}`, which is \
                 not a package under crates/"
            ));
            continue;
        };
        let declared = fns
            .entry(crate_name.clone())
            .or_insert_with(|| declared_fns(corpus, crate_dir));
        for name in names {
            total += 1;
            let leaf = name
                .rsplit_once("::")
                .map_or(name.as_str(), |(_, leaf)| leaf);
            if !declared.contains(leaf) {
                failures.push(format!(
                    "  gate-test-pin FAIL: {place}:{line_no} pins `{name}`, but `{crate_name}` \
                     declares no `fn {leaf}` -- the test was renamed, deleted, or moved to \
                     another crate, and the pin did not travel with it"
                ));
            }
        }
    }
    if total == 0 && failures.is_empty() {
        failures.push(
            "  gate-test-pin FAIL: 0 pinned names were read, so this lint measured nothing and \
             must not report green"
                .to_string(),
        );
    }
    if !failures.is_empty() {
        report.out(failures.join("\n"));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  gate-test-pin: {total} pinned test name(s) across {} block(s) in {} crate(s) still \
         name a function that crate declares",
        blocks.len(),
        fns.len()
    ));
    report
}

/// The gate.
pub struct GateTestPinLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &GateTestPinLint;

impl GateTestPinLint {
    fn run(&self, cx: &Context, run_ci: Option<&str>) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("gate-test-pin: {e}")),
        };
        let crates_shown = cx.root().join("crates").display().to_string();
        match run_ci {
            Some(path) => {
                let rel = py::normpath(path);
                lint(corpus, &rel, path, &crates_shown)
            }
            None => {
                let shown = cx.root().join(RUN_CI).display().to_string();
                lint(corpus, RUN_CI, &shown, &crates_shown)
            }
        }
    }
}

impl Gate for GateTestPinLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify gate_test_pin_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// Its command line takes no `--selftest`, as its script's did not, and no lane runs one.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        false
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.run(cx, None)
    }

    /// The script has no selftest (its `--selftest` is read as a run-ci file that is not
    /// there, which `main` mirrors); the port's selftest is its check.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        self.run(cx, argv.first().map(String::as_str))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "gate_test_pin_lint");
    }

    const MANIFEST: &str = "[package]\nname = \"wz-a\"\nversion = \"0.1.0\"\n";
    const RUN_CI_TEXT: &str = "layer() {\n    out=\"$(cargo test -p wz-a --lib -- --list)\"\n    for name in \\\n        tests::kept \\\n        mod_x::tests::gone \\\n    ; do\n    do\n        grep \"$name\"\n    done\n}\n";

    fn corpus(run_ci: &str) -> Corpus {
        Corpus::in_memory([
            ("crates/wz-a/Cargo.toml", MANIFEST),
            ("crates/wz-a/src/lib.rs", "#[test]\nfn kept() {}\n"),
            ("crates/wz-a/tests/t.rs", "fn other ( ) {}\n"),
            (RUN_CI, run_ci),
        ])
    }

    #[test]
    fn gate_test_pin_lint_reads_a_block_and_its_crate() {
        let blocks = pin_blocks(&py::splitlines(RUN_CI_TEXT));
        assert_eq!(
            blocks,
            [(
                3,
                Some("wz-a".to_string()),
                vec![
                    "tests::kept".to_string(),
                    "mod_x::tests::gone".to_string(),
                    "; do".to_string()
                ]
            )]
        );
    }

    #[test]
    fn gate_test_pin_lint_names_a_pin_whose_leaf_is_gone() {
        let report = lint(&corpus(RUN_CI_TEXT), RUN_CI, "run-ci.sh", "crates");
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "  gate-test-pin FAIL: run-ci.sh:3 pins `mod_x::tests::gone`, but `wz-a` declares \
             no `fn gone` -- the test was renamed, deleted, or moved to another crate, and the \
             pin did not travel with it\n  gate-test-pin FAIL: run-ci.sh:3 pins `; do`, but \
             `wz-a` declares no `fn ; do` -- the test was renamed, deleted, or moved to \
             another crate, and the pin did not travel with it\n"
        );
    }

    #[test]
    fn gate_test_pin_lint_passes_pins_that_resolve() {
        let text = "cargo test -p wz-a\nfor name in \\\n  tests::kept \\\n  other\ndo\n";
        let report = lint(&corpus(text), RUN_CI, "run-ci.sh", "crates");
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "  gate-test-pin: 2 pinned test name(s) across 1 block(s) in 1 crate(s) still name a \
             function that crate declares\n"
        );
    }

    #[test]
    fn gate_test_pin_lint_refuses_what_it_cannot_attribute() {
        let far = format!(
            "cargo test -p wz-a\n{}for name in \\\n  kept\ndo\n",
            "x\n".repeat(120)
        );
        let report = lint(&corpus(&far), RUN_CI, "run-ci.sh", "crates");
        assert!(report
            .stdout
            .contains("the pin block at run-ci.sh:122 has no `cargo test -p"));
        let near = format!(
            "cargo test -p wz-a\n{}for name in \\\n  kept\ndo\n",
            "x\n".repeat(118)
        );
        assert_eq!(lint(&corpus(&near), RUN_CI, "run-ci.sh", "crates").code, 0);
        let empty = "cargo test -p wz-a\nfor name in \\\ndo\n";
        assert!(lint(&corpus(empty), RUN_CI, "run-ci.sh", "crates")
            .stdout
            .contains("the pin block at run-ci.sh:2 is empty"));
        let unknown = "cargo test -p wz-b\nfor name in \\\n  kept\ndo\n";
        assert!(lint(&corpus(unknown), RUN_CI, "run-ci.sh", "crates")
            .stdout
            .contains("pins names in `wz-b`, which is not a package under crates/"));
        let none = lint(&corpus("echo\n"), RUN_CI, "run-ci.sh", "crates");
        assert_eq!(
            none.stdout,
            "  gate-test-pin FAIL: no pinned-name block found in run-ci.sh -- either the lanes \
             lost their pins or this lint lost its anchor\n"
        );
    }

    #[test]
    fn gate_test_pin_lint_refuses_an_unreadable_input() {
        let report = lint(&corpus(""), "nowhere.sh", "nowhere.sh", "crates");
        assert_eq!(report.stderr, "gate-test-pin: cannot read nowhere.sh\n");
        let bare = Corpus::in_memory([(RUN_CI, RUN_CI_TEXT)]);
        let report = lint(&bare, RUN_CI, "run-ci.sh", "/r/crates");
        assert_eq!(report.stderr, "gate-test-pin: cannot read /r/crates\n");
    }
}
