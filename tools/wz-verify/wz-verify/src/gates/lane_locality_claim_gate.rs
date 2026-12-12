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
//! claim about a hosted lane, and their count must equal [`FALSE_LOCALITY_CLAIMS`].
//!
//! # The rule
//!
//! A live atom reason that calls a run-ci lane local-only must agree with the workflow that runs
//! it. The claims are every local-only assertion in a live `inventory_entries` reason of the store,
//! with the lanes named around it; the hosted set is every `--layer <X>` of
//! `.github/workflows/ci.yml`. A claim about a hosted lane is false and holds its atom below its
//! real grade; the count of such claims must equal `FALSE_LOCALITY_CLAIMS`, which only falls.
//!
//! # Differences from the script
//! 1. `--repo` names the tree the gate reads; one other than the corpus's root is refused (exit
//!    2), since the corpus is the only reader here.
//! 2. A store or workflow that is missing or not readable is a refusal on stderr, exit 1, where
//!    the script dies with a traceback (exit 1). A store whose `inventory_entries` is not a
//!    mapping prints the script's own `SystemExit` line.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{is_alnum, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::LOCATION;
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};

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

/// The false claims still standing, to be driven to zero; lowered by the round that corrects
/// one, in the same commit.
pub const FALSE_LOCALITY_CLAIMS: usize = 51;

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
.description("R2380 (no register item) -- a LIVE atom reason that calls a run-ci lane\nLOCAL-ONLY must agree with the workflow that runs it.\n\nThe citation is `no register item` in the sense `gate_provenance_lint` means it,\nand for the same reason `multicast_stop_wiring_gate` gives: the item this\nanswers for -- unregistered open-debt item 15, the PARTIAL atom track -- lives\nin an agent-memory register outside this repository, which has no store id to\nresolve. The item is named here in prose instead.\n\n## The defect this closes\n\n\"LOCAL-ONLY: lane C1v absent from ci.yml\" was TRUE when `transport-link-ws`\nwrote it. The lane was wired into the hosted workflow some rounds later, by a\nround that had no reason to read a registry entry about websockets, and the\nentry never heard. Measured at R2380: **27 such claims across ~14 atoms, and\nNOT ONE of them was still true** -- every lane they named was a hosted job step.\n\nThat is not a documentation nit. A \"LOCAL-ONLY lane\" clause sits inside an\natom's RESIDUAL paragraph, which this workspace treats as a clause like any\nother, so each false claim was holding its atom below its real grade. Four atoms\n(`transport-link-tls`, `-ws`, `-quic`, `-quic-datagram`) carried it as their\nONLY surviving residual, and were PARTIAL for no other reason.\n\nIt is the debt-47 shape at its purest -- a registry reason outliving the code it\ndescribes -- and the reason it needs a GATE rather than a sweep is that a sweep\nfixes today's 27 and the next lane to be wired starts the count again. Nothing\nin this tree could previously notice: the claim is prose in a JSON store, the\nfact it asserts lives in a YAML workflow, and no reader crosses the two.\n\n## The population is DERIVED from both sides, and an empty one FAILS\n\n* The CLAIMS are every `LOCAL-ONLY` / `local-only` occurrence in a live\n  inventory reason, with the lane tokens read out of the surrounding window.\n  Nothing is listed here by name.\n* The HOSTED SET is every `--layer <X>` the workflows actually invoke, read out\n  of `runci_plan.HOSTED_WORKFLOWS`. So the day a lane is wired -- or unwired --\n  this gate's verdict moves with it and no one has to remember.\n* A claim naming NO lane is not graded: \"local-only\" said of something other\n  than a lane is not this gate's subject, and guessing would manufacture\n  findings.\n\nAn empty population FAILS, for the reason this tree has paid for repeatedly: a\ngate whose subject has silently moved otherwise reports green forever. Note the\npopulation is the CLAIMS, not the violations -- the fix drives violations to\nzero while claims that are still TRUE keep the gate's subject alive.\n\n## The budget, and why it is a count rather than a list\n\nThe violations are retired over several rounds, so the gate ships with a ratchet\nrather than blocking every push until all 27 are gone. It is a COUNT that may\nonly DECREASE -- deliberately not a per-atom allowance table, because an\nallowance table with a reason beside each row is an escape hatch that grows, and\na count cannot hide a NEW leak behind an old one: wire a lane hosted without\ncorrecting its claim and the count rises, which is a FAIL.\n\nA count BELOW the budget is also a FAIL, and that is the half that keeps the\nratchet honest: it means a round corrected a claim without lowering the number,\nso the budget would otherwise sit there admitting violations that no longer\nexist.\n");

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
             measuring nothing. Either the claims are gone (retire the gate and its budget \
             together) or the reader stopped matching them; a population of zero must never read \
             as a pass.",
        );
        report.code = 1;
        return report;
    }
    let n = violations.len();
    if n > FALSE_LOCALITY_CLAIMS {
        for (atom, lane) in violations {
            report.err(format!(
                "lane-locality: {atom} calls {lane} local-only, but a hosted workflow runs it"
            ));
        }
        report.err(format!(
            "lane-locality: FAIL -- {n} false locality claim(s), budget {FALSE_LOCALITY_CLAIMS}. \
             A claim ROSE above the budget: either a lane was wired hosted without its atom's \
             reason being corrected, or a new reason repeated the old fossil. Correct the reason; \
             do not raise the budget."
        ));
        report.code = 1;
        return report;
    }
    if n < FALSE_LOCALITY_CLAIMS {
        report.err(format!(
            "lane-locality: FAIL -- {n} false locality claim(s) but the budget still says \
             {FALSE_LOCALITY_CLAIMS}. A round corrected a reason and left the ratchet up, which \
             would admit violations that no longer exist. Lower FALSE_LOCALITY_CLAIMS to {n} in \
             that same commit."
        ));
        report.code = 1;
        return report;
    }
    report.out(format!(
        "lane-locality: OK -- {} locality claim(s) graded against {} hosted lane(s); {n} still \
         false, at budget.",
        claims.len(),
        hosted.len()
    ));
    report
}

fn run(corpus: &Corpus, list: bool) -> Report {
    // The push workflow, the first, must be there; a tree older than another is read without it.
    let mut hosted = BTreeSet::new();
    for (i, path) in HOSTED_WORKFLOWS.into_iter().enumerate() {
        match corpus.text(path) {
            Ok(Some(text)) => hosted.extend(hosted_lanes(text)),
            Ok(None) if i > 0 => {}
            Ok(None) => return Report::refused(format!("lane-locality: {path} is missing")),
            Err(e) => return Report::refused(format!("lane-locality: {path}: {e}")),
        }
    }
    if hosted.is_empty() {
        return judge(&Vec::new(), &Vec::new(), &hosted, list);
    }
    let store = match corpus.json(STORE) {
        Ok(Some(store)) => store,
        Ok(None) => return Report::refused(format!("lane-locality: {STORE} is missing")),
        Err(e) => return Report::refused(format!("lane-locality: {STORE}: {e}")),
    };
    let reasons = match live_reasons(&J::from_serde(store)) {
        Ok(reasons) => reasons,
        Err(message) => return Report::refused(message),
    };
    let (claims, violations) = audit(&reasons, &hosted);
    judge(&claims, &violations, &hosted, list)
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
    fn lane_locality_claim_gate_holds_the_budget_both_ways() {
        let hosted = BTreeSet::from(["C1v".to_string()]);
        let claims = pairs(&[("a", "C1v")]);
        let at_budget: Pairs = (0..FALSE_LOCALITY_CLAIMS)
            .map(|i| (format!("a{i}"), "C1v".to_string()))
            .collect();
        assert_eq!(judge(&claims, &at_budget, &hosted, false).code, 0);
        let below: Pairs = at_budget[1..].to_vec();
        let report = judge(&claims, &below, &hosted, false);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("left the ratchet up"));
        let mut above = at_budget.clone();
        above.push(("z".to_string(), "C1v".to_string()));
        let report = judge(&claims, &above, &hosted, false);
        assert!(report.stderr.contains("ROSE above the budget"));
        assert_eq!(judge(&Vec::new(), &Vec::new(), &hosted, false).code, 1);
        assert!(judge(&claims, &Vec::new(), &BTreeSet::new(), false)
            .stderr
            .contains("invokes NO lane"));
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
