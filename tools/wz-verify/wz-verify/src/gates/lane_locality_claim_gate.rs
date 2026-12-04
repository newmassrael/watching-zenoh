// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-locality`: a live atom reason that calls a run-ci lane local-only must agree with the
//! workflow that runs it.
//!
//! The port of `scripts/lib/lane_locality_claim_gate.py`, whose docstring states the defect, the
//! two derived populations and the ratchet. The claims are every local-only assertion in a live
//! `inventory_entries` reason of the store, with the lanes named around it; the hosted set is
//! every `--layer <X>` of `.github/workflows/ci.yml`; a violation is a claim about a hosted lane,
//! and their count must equal [`FALSE_LOCALITY_CLAIMS`].
//!
//! Differences:
//! 1. `--repo` names the tree the gate reads; one other than the corpus's root is refused (exit
//!    2), since the corpus is the only reader here.
//! 2. `-h` prints the usage and the options; the script's help also prints its docstring, which
//!    argparse reflows to the terminal's width.
//! 3. A store or workflow that is missing or not readable is a refusal on stderr, exit 1, where
//!    the script dies with a traceback (exit 1). A store whose `inventory_entries` is not a
//!    mapping prints the script's own `SystemExit` line.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::{is_alnum, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Report};

const STORE: &str = "docs/.atomic/workspace.atomic.json";
const WORKFLOW: &str = ".github/workflows/ci.yml";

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

const USAGE: &str = "usage: lane_locality_claim_gate.py [-h] [--repo REPO] [--list]";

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
                "lane-locality: {atom} calls {lane} local-only, but ci.yml runs it"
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
    let workflow = match corpus.text(WORKFLOW) {
        Ok(Some(text)) => text,
        Ok(None) => return Report::refused(format!("lane-locality: {WORKFLOW} is missing")),
        Err(e) => return Report::refused(format!("lane-locality: {WORKFLOW}: {e}")),
    };
    let hosted = hosted_lanes(workflow);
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

fn help() -> Report {
    let mut report = Report::default();
    report.out(USAGE);
    report.out("");
    report.out("options:");
    report.out("  -h, --help   show this help message and exit");
    report.out("  --repo REPO");
    report.out("  --list       print every graded claim");
    report
}

/// The gate.
pub struct LaneLocalityClaimGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneLocalityClaimGate;

impl Gate for LaneLocalityClaimGate {
    fn python(&self) -> &'static str {
        "scripts/lib/lane_locality_claim_gate.py"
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

    /// The script's argparse: `--repo REPO`, `--list`, `-h`, each long option abbreviable.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let mut list = false;
        let mut repo: Option<String> = None;
        let mut unknown: Vec<&str> = Vec::new();
        let mut args = argv.iter();
        while let Some(arg) = args.next() {
            let (flag, value) = match arg.split_once('=') {
                Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
                _ => (arg.as_str(), None),
            };
            let long = flag.len() > 2 && flag.starts_with("--");
            let matches = |name: &str| long && name.starts_with(flag);
            let candidates: Vec<&str> = ["--help", "--repo", "--list"]
                .into_iter()
                .filter(|n| matches(n))
                .collect();
            if long && candidates.len() > 1 {
                return Report::usage_error(
                    USAGE,
                    prog,
                    &format!(
                        "ambiguous option: {flag} could match {}",
                        candidates.join(", ")
                    ),
                );
            }
            if flag == "-h" || candidates == ["--help"] {
                if let Some(value) = value {
                    return Report::usage_error(
                        USAGE,
                        prog,
                        &format!("argument -h/--help: ignored explicit argument '{value}'"),
                    );
                }
                return help();
            }
            if candidates == ["--list"] {
                if let Some(value) = value {
                    return Report::usage_error(
                        USAGE,
                        prog,
                        &format!("argument --list: ignored explicit argument '{value}'"),
                    );
                }
                list = true;
                continue;
            }
            if candidates == ["--repo"] {
                match value {
                    Some(value) => repo = Some(value.to_string()),
                    None => match args.next() {
                        Some(next) if !next.starts_with('-') || next == "-" => {
                            repo = Some(next.clone())
                        }
                        _ => {
                            return Report::usage_error(
                                USAGE,
                                prog,
                                "argument --repo: expected one argument",
                            )
                        }
                    },
                }
                continue;
            }
            unknown.push(arg);
        }
        if !unknown.is_empty() {
            return Report::usage_error(
                USAGE,
                prog,
                &format!("unrecognized arguments: {}", unknown.join(" ")),
            );
        }
        if let Some(repo) = repo {
            let same = std::path::Path::new(&repo)
                .canonicalize()
                .ok()
                .zip(cx.root().canonicalize().ok())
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
            Ok(corpus) => run(corpus, list),
            Err(e) => Report::refused(format!("lane-locality: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
