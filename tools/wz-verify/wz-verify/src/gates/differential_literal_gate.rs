// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `differential-literal`: a differential test does not grade a side against an integer literal
//! while the other side stands in the same function.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! differential_literal_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A differential test must not grade a side against an integer literal while the other side's
//! answer is standing in the same function. In a test that runs a foreign implementation and wz's
//! side by side, an assertion that compares one side's count to a literal is a finding, because the
//! literal reaches past an answer the test could compute and goes stale when the sentence that
//! justified it does; a site that must pin a value is listed with its reason.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.rs` files under `crates/wz-integration-tests/tests/`
//!    (README, case 12), ordered component by component as Python sorts its `rglob`; Python
//!    walks the working tree. A directory the corpus lists nothing under is the missing one.
//! 2. The selftest's fixture tree is a list of texts, where Python writes a temporary directory.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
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

/// Where differential tests live.
const TEST_DIR: &str = "crates/wz-integration-tests/tests";

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree"),
    Arg::flag(&["--selftest"], "selftest").help("drive the verdicts"),
])
.description("R2753 (no register item) -- a DIFFERENTIAL test must not grade a side against");

static FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+([A-Za-z_]\w*)\s*\(", pyre::NONE));
static APPLY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b([A-Za-z_]\w*)\s*\(\s*&([A-Za-z_]\w*)", pyre::NONE));
static BIND: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\blet\s+([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*\(\s*&([A-Za-z_]\w*)",
        pyre::NONE,
    )
});
static GRADE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bassert_eq!\s*\(\s*([A-Za-z_]\w*)\s*,\s*(\d+)\s*[,)]",
        pyre::NONE,
    )
});

/// Every `fn` body in `text`, brace-matched, as (name, body).
fn bodies(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    for m in FN.finditer(text) {
        let Some(open_at) = text[m.end()..].find('{').map(|k| k + m.end()) else {
            continue;
        };
        let mut depth = 0i64;
        for (i, b) in text.bytes().enumerate().skip(open_at) {
            if b == b'{' {
                depth += 1;
            } else if b == b'}' {
                depth -= 1;
                if depth == 0 {
                    out.push((m.g(1), &text[open_at..=i]));
                    break;
                }
            }
        }
    }
    out
}

/// The subjects this body holds two of, derived from any twice-applied helper.
fn paired_sides(body: &str) -> BTreeSet<&str> {
    let mut seen: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for m in APPLY.finditer(body) {
        seen.entry(m.g(1)).or_default().insert(m.g(2));
    }
    seen.into_values()
        .filter(|s| s.len() >= 2)
        .flatten()
        .collect()
}

/// The test files, as (path from the root, text), or none when the test directory is not there.
type Tree = Option<Vec<(String, String)>>;

/// (differential fn count, offenders), or the line a lost subject prints on stderr.
fn scan(tree: &Tree) -> Result<(usize, Vec<String>), String> {
    let Some(files) = tree else {
        return Err(format!(
            "differential-literal: FAIL -- {TEST_DIR} does not exist, so this scan has no \
             subject; a gate that cannot read its population must not report OK"
        ));
    };
    let mut population = 0;
    let mut offenders = Vec::new();
    for (rel, text) in files {
        for (fn_name, body) in bodies(text) {
            let sides = paired_sides(body);
            if sides.is_empty() {
                continue;
            }
            population += 1;
            let mut graded: BTreeMap<&str, (&str, &str)> = BTreeMap::new();
            for m in BIND.finditer(body) {
                if sides.contains(m.g(3)) {
                    graded.insert(m.g(1), (m.g(2), m.g(3)));
                }
            }
            for m in GRADE.finditer(body) {
                let (binding, literal) = (m.g(1), m.g(2));
                if let Some((helper, subject)) = graded.get(binding) {
                    let others: Vec<&str> =
                        sides.iter().copied().filter(|s| s != subject).collect();
                    offenders.push(format!(
                        "{rel}::{fn_name} -- `assert_eq!({binding}, {literal})` grades \
                         `{helper}(&{subject}, ..)` against a literal while this fn also holds {}",
                        others.join(", ")
                    ));
                }
            }
        }
    }
    Ok((population, offenders))
}

fn check(tree: &Tree, report: &mut Report) -> u8 {
    let (population, offenders) = match scan(tree) {
        Ok(found) => found,
        Err(line) => {
            report.err(line);
            return 2;
        }
    };
    report.out(format!(
        "  differential-literal: {population} differential test fn(s) read"
    ));
    if population == 0 {
        report.err(
            "differential-literal: FAIL -- the population is EMPTY. This crate is where \
             differential tests live, so an empty population means the derivation stopped \
             matching the tree, not that the tree is clean. Fix the predicate; never read this as \
             OK.",
        );
        return 1;
    }
    for line in &offenders {
        report.err(format!("  differential-literal: {line}"));
    }
    if !offenders.is_empty() {
        report.err(format!(
            "differential-literal: FAIL -- {} side(s) graded against a literal. Compute the other \
             side with the same helper and compare against it; a literal cannot notice that the \
             sentence justifying it expired, and that is how R2753's month-old `== 1` survived.",
            offenders.len()
        ));
        return 1;
    }
    report.out(
        "differential-literal: OK -- every differential leg grades against its own other side",
    );
    0
}

/// The test files of the corpus, ordered as `sorted(rglob("*.rs"))` orders them.
fn tree_of(corpus: &Corpus) -> Tree {
    let prefix = format!("{TEST_DIR}/");
    let mut listed = false;
    let mut files: Vec<(String, String)> = Vec::new();
    for (rel, entry) in corpus.entries_in(&[format!("{prefix}**")]) {
        if !rel.starts_with(&prefix) {
            continue;
        }
        listed = true;
        if !entry.is_blob() || !rel.ends_with(".rs") {
            continue;
        }
        if let Some(Ok(text)) = corpus.file(rel).map(|f| f.text()) {
            files.push((rel.clone(), py::universal_newlines(text)));
        }
    }
    files.sort_by(|a, b| a.0.split('/').cmp(b.0.split('/')));
    listed.then_some(files)
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const PAIR: &str = concat!(
    "    let la = line_for(&wz_out, p).unwrap();\n",
    "    let lb = line_for(&oracle_out, p).unwrap();\n",
);

/// (name, body, population wanted, offenders wanted).
fn cases() -> Vec<(&'static str, String, usize, usize)> {
    vec![
        (
            "THE REAL SHAPE \u{2014} a DIFFERENT helper over ONE paired side, graded against a literal, is an OFFENDER",
            format!("fn t() {{\n{PAIR}    let a = lines_for(&wz_out, p).count();\n    assert_eq!(a, 1, \"x\");\n}}\n"),
            1,
            1,
        ),
        (
            "the same helper over BOTH sides, compared to each other, is not",
            format!(
                "fn t() {{\n{PAIR}    let a = lines_for(&wz_out, p).count();\n    let b = lines_for(&oracle_out, p).count();\n    assert_eq!(a, b, \"x\");\n}}\n"
            ),
            1,
            0,
        ),
        (
            "a floor on the other side is not a grade against a side",
            format!("fn t() {{\n{PAIR}    let b = lines_for(&oracle_out, p).count();\n    assert!(b >= 1, \"x\");\n}}\n"),
            1,
            0,
        ),
        (
            "a literal about something NOT taken from a paired side is outside",
            format!("fn t() {{\n{PAIR}    let n = parts.len();\n    assert_eq!(n, 3, \"x\");\n}}\n"),
            1,
            0,
        ),
        (
            "ONE subject is not a pair, so its literal is outside",
            "fn t() {\n    let la = line_for(&wz_out, p).unwrap();\n    let a = lines_for(&wz_out, p).count();\n    assert_eq!(a, 1, \"x\");\n}\n".to_string(),
            0,
            0,
        ),
        (
            "two subjects in DIFFERENT fns do not pair either",
            "fn t() {\n    let la = line_for(&wz_out, p).unwrap();\n    let a = lines_for(&wz_out, p).count();\n    assert_eq!(a, 1, \"x\");\n}\nfn u() {\n    let lb = line_for(&oracle_out, p).unwrap();\n}\n".to_string(),
            0,
            0,
        ),
    ]
}

fn one_file(text: &str) -> Tree {
    Some(vec![(format!("{TEST_DIR}/case.rs"), text.to_string())])
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = 0;
    for (name, body, want_pop, want_off) in cases() {
        let (pop, offenders) = scan(&one_file(&body)).unwrap_or_default();
        if pop == want_pop && offenders.len() == want_off {
            report.out(format!("  selftest ok    {name}"));
        } else {
            report.out(format!(
                "  selftest FAIL  {name}: population={pop} want {want_pop}, offenders={} want {want_off}",
                offenders.len()
            ));
            failures += 1;
        }
    }
    if check(&one_file("fn t() {\n    let x = 1;\n}\n"), &mut report) == 0 {
        report.out("  selftest FAIL  an empty population must not report OK");
        failures += 1;
    } else {
        report.out("  selftest ok    an empty population FAILs");
    }
    match scan(&None) {
        Ok(_) => {
            report.out("  selftest FAIL  a missing test directory must not be a pass");
            failures += 1;
        }
        Err(line) => {
            report.err(line);
            report.out("  selftest ok    a test directory this gate cannot read FAILs");
        }
    }
    if failures > 0 {
        report.out(format!(
            "differential-literal selftest: {failures} failure(s)"
        ));
        report.code = 1;
        return report;
    }
    report.out("differential-literal selftest OK");
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DifferentialLiteral;

/// The gate.
pub struct DifferentialLiteral;

fn check_tree(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let mut report = Report::default();
    report.code = check(&tree_of(corpus), &mut report);
    report
}

impl Gate for DifferentialLiteral {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify differential_literal_gate")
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
        check_tree(cx)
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
            return selftest();
        }
        if args.flag("check") {
            return check_tree(cx);
        }
        Report {
            stdout: CLI.help(prog),
            code: 2,
            ..Report::default()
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
        assert_eq!(super::GATE.name(), "differential_literal_gate");
    }

    #[test]
    fn differential_literal_judges_each_case_as_the_script_does() {
        for (name, body, want_pop, want_off) in cases() {
            let (pop, offenders) = scan(&one_file(&body)).expect("a tree");
            assert_eq!((pop, offenders.len()), (want_pop, want_off), "{name}");
        }
    }

    #[test]
    fn differential_literal_names_the_offender_and_the_other_side() {
        let (_, offenders) = scan(&one_file(&cases()[0].1)).expect("a tree");
        assert_eq!(
            offenders,
            [format!(
                "{TEST_DIR}/case.rs::t -- `assert_eq!(a, 1)` grades `lines_for(&wz_out, ..)` \
                 against a literal while this fn also holds oracle_out"
            )]
        );
    }

    #[test]
    fn differential_literal_selftest_fails_an_empty_and_a_missing_population() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.ends_with(
            "  selftest ok    an empty population FAILs\n  selftest ok    a test directory this gate cannot read FAILs\ndifferential-literal selftest OK\n"
        ));
        assert!(report.stderr.contains("the population is EMPTY"));
    }

    #[test]
    fn differential_literal_prints_its_help_without_a_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = DifferentialLiteral.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stdout
            .starts_with("usage: wz-verify differential_literal_gate [-h]"));
        assert!(report
            .stdout
            .ends_with("  --selftest  drive the verdicts\n"));
    }
}
