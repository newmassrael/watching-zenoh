// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `depth-axis-census`: what the PARTIAL grades of the inventory say, as numbers rather than a
//! sentence, each held to a pin.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! depth_axis_census`, in place of its script. The script stays for the modules that import it
//! (`completeness_gate`, `reason_review_pin_gate`), until they are ported.
//!
//! The port of `scripts/lib/depth_axis_census.py`, whose comments give each pin's history. The
//! PARTIAL atoms are split by whether an executing test reaches their code (the join is
//! [`atom_test_graph::graph`]'s), and every file their reasons cite is counted once, by which oracle
//! judges it: one tracked wz file (and then a line past its end is a finding), several (ambiguous),
//! none inside a form the upstream anchor gate resolves at the pin (upstream), or none anywhere
//! (unjudged).
//!
//! Deliberate differences:
//!
//! 1. The tracked paths are the corpus's listing (`git ls-files` of the work tree, a staged addition
//!    included); the script runs `git ls-files -z`, which lists the same paths.
//! 2. A failure of the graph's own inputs (`cargo metadata` refused, a source the corpus cannot read)
//!    is `depth-axis-census: FAIL -- <why>`, exit 1, where the script dies with a traceback (exit 1).
//!    A store that does not parse names the corpus's error, not Python's `json` message.
//! 3. The graph's own differences are [`atom_test_graph`]'s.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde_json::Value;
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{Re, NONE};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::atom_test_graph;
use crate::gates::upstream_citation_anchor_gate::{resolved_spans, UPSTREAM_ROOTS};
use crate::pylib::test_sources;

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
    paths: &["crates/wz-capture/src/agg.rs"],
    env: &[],
    outside: &[],
};

/// The SSOT the inventory grades are read from.
pub const STORE: &str = "docs/.atomic/workspace.atomic.json";
const PRESET_PREFIX: &str = "preset-";
const DEBT_PREFIX: &str = "debt-";

/// The pins; the script's comments say what moved each.
pub const PIN_REACHED: usize = 0;
pub const PIN_UNREACHED: usize = 0;
pub const PIN_NO_SYMBOL: usize = 0;
pub const PIN_WZ_CITATIONS: usize = 0;
pub const PIN_AMBIGUOUS: usize = 0;
pub const PIN_UNJUDGED: usize = 0;

/// The grade a reason states: its first word.
static HEAD_TAG: LazyLock<Re> = LazyLock::new(|| Re::new(r"\s*([A-Za-z][A-Za-z0-9-]*)", NONE));

/// A cited source file, and its line when one is given.
pub static CITATION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\b((?:[A-Za-z0-9_.-]+/)*[A-Za-z0-9_.-]+\.(?:rs|c|h))(?![A-Za-z0-9_])(?::(\d+))?",
        NONE,
    )
});

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest").help("drive each derivation")])
    .description("what the PARTIAL grades say, as numbers rather than a sentence");

/// `{atom id: reason}` of every atom the inventory grades PARTIAL.
pub fn partial_atoms(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    let data = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => {
            return Err(format!(
                "the inventory store {STORE} could not be read (no such file in the tree)"
            ))
        }
        Err(e) => {
            return Err(format!(
                "the inventory store {STORE} could not be read ({e})"
            ))
        }
    };
    let Some(Value::Object(entries)) = data.get("inventory_entries") else {
        return Err(format!("{STORE} holds no `inventory_entries` mapping."));
    };
    let mut out = BTreeMap::new();
    let mut complete = 0;
    for (eid, entry) in entries {
        if eid.starts_with(PRESET_PREFIX) || eid.starts_with(DEBT_PREFIX) {
            continue;
        }
        let reason = entry.get("reason").and_then(Value::as_str).unwrap_or("");
        let head = HEAD_TAG.match_(reason).map(|m| m.g(1).to_uppercase());
        match head.as_deref() {
            Some("PARTIAL") => {
                out.insert(eid.clone(), reason.to_string());
            }
            Some("COMPLETE") => complete += 1,
            _ => {}
        }
    }
    if out.is_empty() && complete == 0 {
        return Err(
            "no atom is graded PARTIAL and none is graded COMPLETE either. Every \
                    axis below would report zero of zero, which reads exactly like a \
                    clean surface."
                .to_string(),
        );
    }
    Ok(out)
}

/// The PARTIAL atoms split by whether an executing test reaches their code.
#[derive(Debug, Default)]
pub struct Reach {
    pub reached: Vec<String>,
    pub unreached: Vec<String>,
    pub no_symbol: Vec<String>,
}

/// The split of `reasons` over `graph`.
pub fn reach_partition(
    reasons: &BTreeMap<String, String>,
    graph: &atom_test_graph::Graph,
) -> Reach {
    let mut out = Reach::default();
    for atom in reasons.keys() {
        match graph.get(atom) {
            Some((owned, _)) if owned.is_empty() => out.no_symbol.push(atom.clone()),
            None => out.no_symbol.push(atom.clone()),
            Some((_, referenced)) if !referenced.is_empty() => out.reached.push(atom.clone()),
            Some(_) => out.unreached.push(atom.clone()),
        }
    }
    out
}

/// The tracked paths a cited path can mean: the exact path when it is tracked, else every
/// tracked path ending with it under a `/`, else the merged test file it names by its old path.
pub fn resolve_citation(cited: &str, paths: &[String]) -> Vec<String> {
    if paths.iter().any(|p| p == cited) {
        return vec![cited.to_string()];
    }
    let suffix = format!("/{cited}");
    let found: Vec<String> = paths
        .iter()
        .filter(|p| p.ends_with(&suffix))
        .cloned()
        .collect();
    if !found.is_empty() {
        return found;
    }
    paths
        .iter()
        .filter(|p| test_sources::canonical(p) == cited)
        .cloned()
        .collect()
}

/// Every citation of the audited reasons, in exactly one of four counts.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct CitationAudit {
    pub unique: usize,
    pub ambiguous: usize,
    pub upstream: usize,
    pub unjudged: usize,
    pub findings: Vec<String>,
}

/// The number of lines `read_text().split("\n")` gives a tracked file, or none when it cannot be read.
fn line_count(corpus: &Corpus, path: &str) -> Option<usize> {
    let text = corpus.text(path).ok().flatten()?;
    Some(py::universal_newlines(text).split('\n').count())
}

/// Each citation counted once, by which oracle judges it.
pub fn citation_audit(
    reasons: &BTreeMap<String, String>,
    paths: &[String],
    corpus: &Corpus,
) -> CitationAudit {
    let mut audit = CitationAudit::default();
    for (atom, reason) in reasons {
        let spans = resolved_spans(reason);
        for m in CITATION.finditer(reason) {
            let cited = m.g(1);
            let line = m.get(2);
            let candidates = resolve_citation(cited, paths);
            if candidates.is_empty() {
                let (start, end) = (m.start(), m.start() + cited.len());
                if spans.iter().any(|&(a, b)| a <= start && end <= b) {
                    audit.upstream += 1;
                } else {
                    audit.unjudged += 1;
                }
                continue;
            }
            if candidates.len() > 1 {
                audit.ambiguous += 1;
                continue;
            }
            audit.unique += 1;
            let Some(line) = line else {
                continue;
            };
            let Some(length) = line_count(corpus, &candidates[0]) else {
                audit.findings.push(format!(
                    "{atom}: cites `{cited}:{line}` and that tracked file cannot be read"
                ));
                continue;
            };
            if py::int(line).is_some_and(|n| n > length as i64) {
                audit.findings.push(format!(
                    "{atom}: cites `{cited}:{line}` and {} has {length} line(s) -- the residual \
                     points past the end of its own evidence.",
                    candidates[0]
                ));
            }
        }
    }
    audit
}

/// The census over the tree.
fn run(cx: &Context) -> Result<Report, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let reasons = partial_atoms(corpus)?;
    let paths: Vec<String> = corpus.entries().keys().cloned().collect();
    let graph = atom_test_graph::graph(cx, &atom_test_graph::catalog(corpus)?)?;
    let reach = reach_partition(&reasons, &graph);
    let audit = citation_audit(&reasons, &paths, corpus);
    let mut findings = audit.findings.clone();
    let mut report = Report::default();
    report.out(format!(
        "depth-axis-census: {} atom(s) graded PARTIAL -- {} reached by an executing test, {} \
         owned but unreached, {} with no symbol the derivation can own",
        reasons.len(),
        reach.reached.len(),
        reach.unreached.len(),
        reach.no_symbol.len()
    ));
    report.out(format!(
        "  citations: {} resolve to one tracked wz file, {} ambiguous, {} upstream in a form \
         store_reason_citation_gate resolves at the pin, {} that no oracle in this tree reads",
        audit.unique, audit.ambiguous, audit.upstream, audit.unjudged
    ));
    for (label, actual, pin) in [
        ("reached", reach.reached.len(), PIN_REACHED),
        ("unreached", reach.unreached.len(), PIN_UNREACHED),
        ("no-symbol", reach.no_symbol.len(), PIN_NO_SYMBOL),
        ("wz citations", audit.unique, PIN_WZ_CITATIONS),
        ("ambiguous citations", audit.ambiguous, PIN_AMBIGUOUS),
        ("unjudged citations", audit.unjudged, PIN_UNJUDGED),
    ] {
        if actual != pin {
            let direction = if actual > pin { "rose" } else { "fell" };
            findings.push(format!(
                "{label}: {actual} against a pin of {pin} -- the count {direction}. A pin moves \
                 in the commit that moves the measurement, and the commit says which atom and why."
            ));
        }
    }
    if !findings.is_empty() {
        report.code = 1;
        report.err("depth-axis-census: FAIL");
        for finding in findings {
            report.err(format!("  - {finding}"));
        }
        return Ok(report);
    }
    report.out(format!(
        "  {} wz citation(s) resolve and none points past its file's end",
        audit.unique
    ));
    Ok(report)
}

fn reasons_of(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

/// The derivations driven over fixtures: the first failure, in the script's words, or none.
pub fn selftest_failure(corpus: &Corpus) -> Option<String> {
    let head = |text: &str| HEAD_TAG.match_(text).map(|m| m.g(1).to_string());
    if head("COMPLETE: mentions PARTIAL later").as_deref() != Some("COMPLETE") {
        return Some("the head tag was read from the wrong token".to_string());
    }
    if head("PARTIAL: F=x").as_deref() != Some("PARTIAL") {
        return Some("a plain PARTIAL head did not read as one".to_string());
    }

    let paths = strings(&[
        "crates/wz-statechart-bridge/src/lib.rs",
        "crates/wz-capture/src/agg.rs",
    ]);
    let reasons = reasons_of(&[(
        "probe",
        concat!("RESIDUAL vs zenoh: zenoh-config/src/", "lib.rs:362 differs"),
    )]);
    let got = citation_audit(&reasons, &paths, corpus);
    if (got.unique, got.upstream, got.unjudged) != (0, 0, 1) || !got.findings.is_empty() {
        return Some(format!(
            "an upstream path resolved onto a wz file, or was graded: {got:?}"
        ));
    }

    let real = "crates/wz-capture/src/agg.rs";
    let Some(length) = line_count(corpus, real) else {
        return Some(format!("{real} cannot be read"));
    };
    let only_real = strings(&[real]);
    let good = reasons_of(&[("probe", &format!("RESIDUAL: see {real}:1 for the seam"))]);
    let got = citation_audit(&good, &only_real, corpus);
    if got.unique != 1 || !got.findings.is_empty() {
        return Some(format!(
            "a real wz citation did not resolve cleanly: {:?}",
            got.findings
        ));
    }
    let bad = reasons_of(&[(
        "probe",
        &format!("RESIDUAL: see {real}:{} for the seam", length + 500),
    )]);
    if citation_audit(&bad, &only_real, corpus).findings.is_empty() {
        return Some("a citation past the end of its file produced no finding".to_string());
    }

    let twin = strings(&["crates/a/src/lib.rs", "crates/b/src/lib.rs"]);
    let got = citation_audit(
        &reasons_of(&[("probe", concat!("RESIDUAL: src/lib.rs", ":1"))]),
        &twin,
        corpus,
    );
    if got.ambiguous != 1 || !got.findings.is_empty() {
        return Some(format!(
            "an ambiguous citation was resolved instead of counted: {got:?}"
        ));
    }

    let words = "the session.close event and one [patch.crates-io] entry";
    let read: Vec<String> = CITATION
        .finditer(words)
        .iter()
        .map(|m| m.whole().to_string())
        .collect();
    if !read.is_empty() {
        return Some(format!("a dotted word read as a file: {read:?}"));
    }
    let sentence: Vec<(String, Option<String>)> = CITATION
        .finditer(concat!("see lib.rs", ":3."))
        .iter()
        .map(|m| (m.g(1).to_string(), m.get(2).map(str::to_string)))
        .collect();
    if sentence != [("lib.rs".to_string(), Some("3".to_string()))] {
        return Some("a citation ending a sentence lost its path or its line".to_string());
    }

    let rooted = [UPSTREAM_ROOTS[0], "probe", "src", "seam.rs"].join("/");
    let anchored = reasons_of(&[(
        "probe",
        &format!("RESIDUAL: `{rooted}` @ `fn seam(` differs"),
    )]);
    let got = citation_audit(&anchored, &paths, corpus);
    if (got.unique, got.ambiguous, got.upstream, got.unjudged) != (0, 0, 1, 0) {
        return Some(format!(
            "an anchored upstream citation was not counted as upstream: {got:?}"
        ));
    }
    let basename = reasons_of(&[(
        "probe",
        concat!("RESIDUAL: upstream's ", "seam", ".rs differs"),
    )]);
    let got = citation_audit(&basename, &paths, corpus);
    if (got.upstream, got.unjudged) != (0, 1) {
        return Some(format!(
            "a bare basename no oracle reads was counted as upstream: {got:?}"
        ));
    }
    None
}

/// The census.
pub struct DepthAxisCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DepthAxisCensus;

impl Gate for DepthAxisCensus {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/depth_axis_census.py")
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

    /// The lane runs the script with no argument.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match run(cx) {
            Ok(report) => report,
            Err(e) => Report::refused(format!("depth-axis-census: FAIL -- {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("depth-axis-census: FAIL -- {e}")),
        };
        let mut report = Report::default();
        match selftest_failure(corpus) {
            None => report.out("depth-axis-census: selftest OK (10 derivations driven)"),
            Some(message) => {
                report.code = 1;
                report.err(format!("depth-axis-census: SELFTEST FAIL -- {message}"));
            }
        }
        report
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "depth_axis_census");
    }

    fn corpus() -> Corpus {
        Corpus::in_memory([
            ("crates/wz-capture/src/agg.rs", "a\nb\nc\n"),
            ("crates/a/src/lib.rs", "x\n"),
            ("crates/b/src/lib.rs", "y\n"),
        ])
    }

    #[test]
    fn depth_axis_census_selftest_holds() {
        assert_eq!(selftest_failure(&corpus()), None);
    }

    #[test]
    fn depth_axis_census_reads_the_head_tag_from_its_slot() {
        assert_eq!(
            HEAD_TAG
                .match_("COMPLETE: mentions PARTIAL later")
                .map(|m| m.g(1).to_string()),
            Some("COMPLETE".to_string())
        );
    }

    #[test]
    fn depth_axis_census_counts_a_citation_past_the_end() {
        let paths = strings(&["crates/wz-capture/src/agg.rs"]);
        let past = reasons_of(&[("a", concat!("PARTIAL: crates/wz-capture/src/agg.rs", ":9"))]);
        let got = citation_audit(&past, &paths, &corpus());
        assert_eq!(got.unique, 1);
        assert_eq!(got.findings.len(), 1);
        assert!(got.findings[0].contains("has 4 line(s)"));
        let inside = reasons_of(&[("a", concat!("PARTIAL: crates/wz-capture/src/agg.rs", ":4"))]);
        assert!(citation_audit(&inside, &paths, &corpus())
            .findings
            .is_empty());
    }

    #[test]
    fn depth_axis_census_resolves_a_merged_test_by_its_old_path() {
        let paths = strings(&["crates/c/tests/it/files/m.rs"]);
        assert_eq!(
            resolve_citation("crates/c/tests/m.rs", &paths),
            strings(&["crates/c/tests/it/files/m.rs"])
        );
    }

    #[test]
    fn depth_axis_census_refuses_a_store_with_no_grade_at_all() {
        let corpus =
            Corpus::in_memory([(STORE, r#"{"inventory_entries": {"a": {"reason": "OPEN"}}}"#)]);
        assert!(partial_atoms(&corpus).is_err());
        let corpus = Corpus::in_memory([(
            STORE,
            r#"{"inventory_entries": {"a": {"reason": "COMPLETE: x"}, "debt-1": {"reason": "PARTIAL"}}}"#,
        )]);
        assert_eq!(partial_atoms(&corpus).map(|m| m.len()), Ok(0));
    }
}
