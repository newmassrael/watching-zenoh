// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-locality`: a live atom reason that calls a run-ci lane local-only must agree with the
//! workflow that runs it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! lane_locality_claim_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. The claims are every
//! local-only assertion in a live `inventory_entries` reason of the store, with the lanes named
//! around it; the hosted set is every `--layer <X>` of the hosted workflows; a violation is a
//! claim about a hosted lane, and a landing that raises main's count of them is refused
//! ([`Gate::counts`]).
//!
//! # The rule
//!
//! A live atom reason that calls a run-ci lane local-only must agree with the workflow that runs
//! it. The claims are every local-only assertion in a live `inventory_entries` reason of the store,
//! with the lanes named around it; the hosted set is every `--layer <X>` of
//! `.github/workflows/ci.yml`. A claim about a hosted lane is false and holds its atom below its
//! real grade.
//!
//! # Differences from the script
//! 1. `--repo` names the tree the gate reads; one other than the corpus's root is refused (exit
//!    2), since the corpus is the only reader here.
//! 2. A store or workflow that is missing or not readable is a refusal on stderr, exit 1, where
//!    the script dies with a traceback (exit 1). A store whose `inventory_entries` is not a
//!    mapping prints the script's own `SystemExit` line.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{is_alnum, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::Corpus;

use crate::counts::Parts;
use crate::gate::{
    prog, Context, Gate, Origin, Reads, Report, Tallies, Tally, HOSTED_WORKFLOWS, NO_BASE,
};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        ".github/workflows/ci.yml",
        ".github/workflows/mutation.yml",
        ".github/workflows/nightly.yml",
        "docs/.atomic/workspace.atomic.json",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

const STORE: &str = "docs/.atomic/workspace.atomic.json";

static LANE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bLayer\s+([A-Z][A-Za-z0-9]{0,4})\b|\b(C[0-9][a-z]{0,3})\b",
        pyre::NONE,
    )
});
static CLAIM: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"LOCAL-ONLY|local-only|LOCAL ONLY",
            r"|absent from ci\.yml",
            r"|rides? NO hosted lane|no hosted lane",
            r"|\bunhosted\b",
        ),
        pyre::NONE,
    )
});
static HOSTED: LazyLock<Re> = LazyLock::new(|| Re::new(r"--layer\s+([A-Za-z0-9]+)", pyre::NONE));

const WINDOW_BEFORE: usize = 60;
const WINDOW_AFTER: usize = 140;
const PRESET_PREFIX: &str = "preset-";
const DEBT_PREFIX: &str = "debt-";

const CLI: Cli = Cli::new(&[
    Arg::value(&["--repo"], "repo"),
    Arg::flag(&["--list"], "list").help("print every graded claim"),
])
.description("R2380 (no register item) -- a LIVE atom reason that calls a run-ci lane\nLOCAL-ONLY must agree with the workflow that runs it.\n\nThe citation is `no register item` in the sense `gate_provenance_lint` means it,\nand for the same reason `multicast_stop_wiring_gate` gives: the item this\nanswers for -- unregistered open-debt item 15, the PARTIAL atom track -- lives\nin an agent-memory register outside this repository, which has no store id to\nresolve. The item is named here in prose instead.\n\n## The defect this closes\n\n\"LOCAL-ONLY: lane C1v absent from ci.yml\" was TRUE when `transport-link-ws`\nwrote it. The lane was wired into the hosted workflow some rounds later, by a\nround that had no reason to read a registry entry about websockets, and the\nentry never heard. Measured at R2380: **27 such claims across ~14 atoms, and\nNOT ONE of them was still true** -- every lane they named was a hosted job step.\n\nThat is not a documentation nit. A \"LOCAL-ONLY lane\" clause sits inside an\natom's RESIDUAL paragraph, which this workspace treats as a clause like any\nother, so each false claim was holding its atom below its real grade. Four atoms\n(`transport-link-tls`, `-ws`, `-quic`, `-quic-datagram`) carried it as their\nONLY surviving residual, and were PARTIAL for no other reason.\n\nIt is the debt-47 shape at its purest -- a registry reason outliving the code it\ndescribes -- and the reason it needs a GATE rather than a sweep is that a sweep\nfixes today's 27 and the next lane to be wired starts the count again. Nothing\nin this tree could previously notice: the claim is prose in a JSON store, the\nfact it asserts lives in a YAML workflow, and no reader crosses the two.\n\n## The population is DERIVED from both sides, and an empty one FAILS\n\n* The CLAIMS are every `LOCAL-ONLY` / `local-only` occurrence in a live\n  inventory reason, with the lane tokens read out of the surrounding window.\n  Nothing is listed here by name.\n* The HOSTED SET is every `--layer <X>` the workflows actually invoke, read out\n  of `runci_plan.HOSTED_WORKFLOWS`. So the day a lane is wired -- or unwired --\n  this gate's verdict moves with it and no one has to remember.\n* A claim naming NO lane is not graded: \"local-only\" said of something other\n  than a lane is not this gate's subject, and guessing would manufacture\n  findings.\n\nAn empty population FAILS, for the reason this tree has paid for repeatedly: a\ngate whose subject has silently moved otherwise reports green forever. Note the\npopulation is the CLAIMS, not the violations -- the fix drives violations to\nzero while claims that are still TRUE keep the gate's subject alive.\n\n## Why the violations are a count rather than a list\n\nThey are retired over several rounds, so this gate says them and a landing is\nheld to main's count of them (scripts/lib/held_counts.py). It is a COUNT --\ndeliberately not a per-atom allowance table, because an allowance table with a\nreason beside each row is an escape hatch that grows, and a count cannot hide a\nNEW leak behind an old one: wire a lane hosted without correcting its claim and\nthe count rises, and the landing is refused.\n");

/// Every lane the hosted workflow invokes.
fn hosted_lanes(workflow: &str) -> BTreeSet<String> {
    HOSTED.findall(workflow).into_iter().collect()
}

/// The live impl-axis reason per atom, presets and debts aside; sorted by atom.
fn live_reasons(store: &J) -> Result<Vec<(String, String)>, String> {
    let Some(J::Dict(entries)) = store.get("inventory_entries") else {
        return Err(format!("{STORE} holds no `inventory_entries` mapping."));
    };
    let mut out: Vec<(String, String)> = entries
        .iter()
        .filter(|(id, _)| !id.starts_with(PRESET_PREFIX) && !id.starts_with(DEBT_PREFIX))
        .filter_map(|(id, entry)| {
            let reason = entry.get("reason").and_then(J::as_str)?;
            (!wz_corpus::py::strip(reason).is_empty()).then(|| (id.clone(), reason.to_string()))
        })
        .collect();
    out.sort();
    Ok(out)
}

fn is_word_char(c: char) -> bool {
    is_alnum(c) || c == '_'
}

/// The text around a claim at char offset `at`, cut only at token boundaries.
fn claim_window(reason: &[char], at: usize) -> String {
    let mut lo = at.saturating_sub(WINDOW_BEFORE);
    let mut hi = (at + WINDOW_AFTER).min(reason.len());
    while lo > 0 && is_word_char(reason[lo - 1]) {
        lo -= 1;
    }
    while hi < reason.len() && is_word_char(reason[hi]) {
        hi += 1;
    }
    reason[lo..hi].iter().collect()
}

fn lanes_near(window: &str) -> BTreeSet<String> {
    LANE.finditer(window)
        .iter()
        .map(|m| {
            m.get(1)
                .filter(|a| !a.is_empty())
                .or_else(|| m.get(2))
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

/// `(claims, violations)`: every graded `(atom, lane)` claim, and those about a hosted lane.
type Pairs = Vec<(String, String)>;

fn audit(reasons: &[(String, String)], hosted: &BTreeSet<String>) -> (Pairs, Pairs) {
    let mut claims = Vec::new();
    let mut violations = Vec::new();
    for (atom, reason) in reasons {
        let chars: Vec<char> = reason.chars().collect();
        for m in CLAIM.finditer(reason) {
            let at = reason[..m.start()].chars().count();
            for lane in lanes_near(&claim_window(&chars, at)) {
                if hosted.contains(&lane) {
                    violations.push((atom.clone(), lane.clone()));
                }
                claims.push((atom.clone(), lane));
            }
        }
    }
    (claims, violations)
}

fn judge(claims: &Pairs, violations: &Pairs, hosted: &BTreeSet<String>, list: bool) -> Report {
    let mut report = Report::default();
    if list {
        for (atom, lane) in claims {
            let mark = if hosted.contains(lane) {
                "HOSTED (false)"
            } else {
                "not hosted (true)"
            };
            report.out(format!("  {atom}: claims {lane} local-only -- {mark}"));
        }
    }
    if hosted.is_empty() {
        report.err(
            "lane-locality: FAIL -- the workflow invokes NO lane, so the hosted set is empty and \
             every claim would grade as true. The derivation has lost its subject; re-aim it.",
        );
        report.code = 1;
        return report;
    }
    if claims.is_empty() {
        report.err(
            "lane-locality: FAIL -- no live reason names a lane as local-only, so this gate is \
             measuring nothing. Either the claims are gone (retire the gate) or the reader stopped matching them; a population of zero must never read \
             as a pass.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "lane-locality: OK -- {} locality claim(s) graded against {} hosted lane(s); {} still \
         false ({NO_BASE}).",
        claims.len(),
        hosted.len(),
        violations.len()
    ));
    report
}

/// The claims of a tree, those that are false, and the lanes its hosted workflows run; no lane is
/// no claim either, since every one would grade as true.
fn graded(corpus: &Corpus) -> Result<(Pairs, Pairs, BTreeSet<String>), String> {
    // The push workflow, the first, must be there; a tree older than another is read without it.
    let mut hosted = BTreeSet::new();
    for (i, path) in HOSTED_WORKFLOWS.into_iter().enumerate() {
        match corpus.text(path) {
            Ok(Some(text)) => hosted.extend(hosted_lanes(text)),
            Ok(None) if i > 0 => {}
            Ok(None) => return Err(format!("{path} is missing")),
            Err(e) => return Err(format!("{path}: {e}")),
        }
    }
    if hosted.is_empty() {
        return Ok((Vec::new(), Vec::new(), hosted));
    }
    let store = match corpus.json(STORE) {
        Ok(Some(store)) => store,
        Ok(None) => return Err(format!("{STORE} is missing")),
        Err(e) => return Err(format!("{STORE}: {e}")),
    };
    let (claims, violations) = audit(&live_reasons(&J::from_serde(store))?, &hosted);
    Ok((claims, violations, hosted))
}

fn run(corpus: &Corpus, list: bool) -> Report {
    match graded(corpus) {
        Ok((claims, violations, hosted)) => judge(&claims, &violations, &hosted, list),
        Err(why) => Report::refused(format!("lane-locality: {why}")),
    }
}

/// The false claims of a tree by atom. A tree this gate would find no subject in counts nothing:
/// main's would then be held to no claim.
fn false_claims(corpus: &Corpus) -> Result<Tally, String> {
    let (claims, violations, hosted) = graded(corpus)?;
    if claims.is_empty() {
        return Err(format!(
            "no live reason names a lane as local-only, against {} hosted lane(s)",
            hosted.len()
        ));
    }
    let mut held = BTreeMap::new();
    for (atom, _) in violations {
        *held.entry(atom).or_default() += 1;
    }
    Ok(Tally {
        held,
        repair: "correct the reason: a hosted workflow runs the lane it calls local-only"
            .to_string(),
        ..Tally::default()
    })
}

/// The gate.
pub struct LaneLocalityClaimGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneLocalityClaimGate;

impl Gate for LaneLocalityClaimGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify lane_locality_claim_gate")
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
        match cx.corpus() {
            Ok(corpus) => run(corpus, false),
            Err(e) => Report::refused(format!("lane-locality: {e}")),
        }
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(
            false_claims(tree)
                .map(|tally| Tallies::from([("false locality claims".to_string(), tally)])),
        )
    }

    /// The script has no selftest; its fixtures are this file's tests, and the check stands in.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if let Some(repo) = args.value("repo") {
            let location = cx.tracer().outside(LOCATION);
            let same = location
                .canonicalize(repo)
                .ok()
                .zip(location.canonicalize(cx.root()).ok())
                .is_some_and(|(a, b)| a == b);
            if !same {
                let mut report = Report::default();
                report.err(format!(
                    "lane-locality: --repo {repo} is not the tree this reader holds ({})",
                    cx.root().display()
                ));
                report.code = 2;
                return report;
            }
        }
        match cx.corpus() {
            Ok(corpus) => run(corpus, args.flag("list")),
            Err(e) => Report::refused(format!("lane-locality: {e}")),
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
        assert_eq!(super::GATE.name(), "lane_locality_claim_gate");
    }

    fn pairs(items: &[(&str, &str)]) -> Pairs {
        items
            .iter()
            .map(|(a, l)| (a.to_string(), l.to_string()))
            .collect()
    }

    #[test]
    fn lane_locality_claim_gate_cuts_the_window_at_token_boundaries() {
        let reason = format!("C1al{}LOCAL-ONLY", " ".repeat(58));
        let chars: Vec<char> = reason.chars().collect();
        let window = claim_window(&chars, 62);
        assert!(window.starts_with("C1al"), "{window}");
        assert_eq!(lanes_near(&window), BTreeSet::from(["C1al".to_string()]));
    }

    #[test]
    fn lane_locality_claim_gate_reads_a_bare_letter_only_after_layer() {
        assert_eq!(
            lanes_near("Layer Z runs; a lone Z is prose; C1u too"),
            BTreeSet::from(["Z".to_string(), "C1u".to_string()])
        );
    }

    #[test]
    fn lane_locality_claim_gate_grades_claims_against_the_hosted_set() {
        let reasons = vec![
            (
                "a".to_string(),
                "LOCAL-ONLY: lane C1v absent from ci.yml".to_string(),
            ),
            ("b".to_string(), "the unhosted Layer Q lane".to_string()),
        ];
        let hosted = BTreeSet::from(["C1v".to_string()]);
        let (claims, violations) = audit(&reasons, &hosted);
        assert_eq!(claims, pairs(&[("a", "C1v"), ("a", "C1v"), ("b", "Q")]));
        assert_eq!(violations, pairs(&[("a", "C1v"), ("a", "C1v")]));
    }

    #[test]
    fn lane_locality_claim_gate_says_the_false_claims_and_refuses_a_lost_subject() {
        let hosted = BTreeSet::from(["C1v".to_string()]);
        let claims = pairs(&[("a", "C1v")]);
        let report = judge(&claims, &claims, &hosted, false);
        assert_eq!(report.code, 0);
        assert!(
            report
                .stdout
                .contains(&format!("1 still false ({NO_BASE})")),
            "{}",
            report.stdout
        );
        assert_eq!(judge(&Vec::new(), &Vec::new(), &hosted, false).code, 1);
        assert!(judge(&claims, &Vec::new(), &BTreeSet::new(), false)
            .stderr
            .contains("invokes NO lane"));
    }

    #[test]
    fn lane_locality_claim_gate_counts_the_false_claims_of_each_atom() {
        let counted = |lanes: &str, reason: &str| {
            let store = format!(
                r#"{{"inventory_entries": {{"a": {{"reason": "{reason}"}}, "b": {{"reason": "x"}}}}}}"#
            );
            let corpus = Corpus::in_memory([
                (HOSTED_WORKFLOWS[0], format!("run: x --layer {lanes}\n")),
                (STORE, store),
            ]);
            GATE.counts(&corpus, &Parts::none())
                .expect("the gate holds a count")
                .map(|tallies| tallies["false locality claims"].held.clone())
        };
        let reason = "LOCAL-ONLY: lane C1v";
        assert_eq!(
            counted("C1v", reason),
            Ok(BTreeMap::from([("a".to_string(), 1)]))
        );
        // Red when a true claim is counted.
        assert_eq!(counted("C1w", reason), Ok(BTreeMap::new()));
        // Red when a tree with no claim, or no workflow, is counted as one with none that is false.
        assert!(counted("C1v", "nothing").is_err());
        let none = Corpus::in_memory([("docs/a.md", "prose\n")]);
        assert!(matches!(GATE.counts(&none, &Parts::none()), Some(Err(_))));
    }

    #[test]
    fn lane_locality_claim_gate_skips_presets_debts_and_empty_reasons() {
        let entry = |reason: &str| J::Dict(vec![("reason".to_string(), J::s(reason))]);
        let store = J::Dict(vec![(
            "inventory_entries".to_string(),
            J::Dict(vec![
                ("preset-x".to_string(), entry("LOCAL-ONLY C1a")),
                ("debt-1".to_string(), entry("LOCAL-ONLY C1a")),
                ("z".to_string(), entry("  ")),
                ("b".to_string(), entry("kept")),
                ("a".to_string(), entry("first")),
            ]),
        )]);
        assert_eq!(
            live_reasons(&store).unwrap(),
            pairs(&[("a", "first"), ("b", "kept")])
        );
        assert!(live_reasons(&J::Dict(Vec::new())).is_err());
    }
}
