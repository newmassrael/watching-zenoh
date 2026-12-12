// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `grading-pin-ratchet`: no graded inventory reason of the store still declares the upstream
//! version the tree has moved off, unless a round re-declared it at the pin.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! grading_pin_ratchet`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. `scripts/run-ci.sh` and the hook
//! run it with no argument.
//!
//! # The rule
//!
//! The number of graded inventory reasons in the atomic store (a `reason` opening with `PARTIAL:`
//! or `COMPLETE:`) that are graded against a zenoh this tree no longer pins, and do not declare a
//! re-measurement at the pin, is held by a ratchet: above `BUDGET` an atom was graded against the
//! stale version (repair the grading, never the budget); below it a round re-measured one (lower
//! the budget in the same commit). The count states the declaration, not the work: a reason whose
//! prose mentions the pin without the marker still counts, because only a declaration can be
//! graded. The population is read from the store, and a population of zero graded reasons is a
//! reader that stopped matching, a failure; the zero that ends the gate is a zero stale count over
//! a non-empty graded population.
//!
//! # Differences from the script
//!
//! 1. The script has no `--selftest`; `selftest` answers what its argparse answers to one (an
//!    unrecognized argument, exit 2). Its rules are held by the cargo tests below instead.
//! 2. An inventory entry whose `reason` is a non-empty value that is not a string: Python dies
//!    with a `TypeError`; the port reads it as no reason.

use std::cmp::Ordering;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

use super::no_heap_ratchet_gate::pyjson::{self, Pj};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["docs/.atomic/workspace.atomic.json"],
    env: &[],
    outside: &["the location of the tree"],
};

const STORE: &str = "docs/.atomic/workspace.atomic.json";
const STALE_VERSION: &str = "1.5.0";
const PIN_DECLARED: &str = "PIN RE-DECLARED";
const GRADE_TAGS: [&str; 2] = ["PARTIAL", "COMPLETE"];
const BUDGET: usize = 0;
const MIN_GRADED: usize = 40;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--count"], "count")
        .help("print the stale count alone and exit 0; the SSOT for the budget"),
    Arg::flag(&["--list"], "list")
        .help("print every stale atom with its grade, newest budget move first"),
])
.description("R2394 (no register item) — how many atoms are still GRADED against a zenoh");

static GRADE_HEAD: std::sync::LazyLock<Re> =
    std::sync::LazyLock::new(|| Re::new(r"\s*([A-Za-z][A-Za-z0-9-]*)", pyre::NONE));

/// The reason's grade as one upper-cased word, or "" when it has none.
fn grade_head(reason: &str) -> String {
    GRADE_HEAD
        .match_(reason)
        .map(|m| m.g(1).to_ascii_uppercase())
        .unwrap_or_default()
}

fn is_graded(reason: &str) -> bool {
    GRADE_TAGS.contains(&grade_head(reason).as_str())
}

/// Every (atom id, reason) whose reason opens with a grade tag, by atom id.
fn graded_reasons(store: &Pj) -> Vec<(String, String)> {
    let mut entries: Vec<(&String, &Pj)> = store
        .get("inventory_entries")
        .and_then(Pj::as_dict)
        .map(|items| items.iter().map(|(k, v)| (k, v)).collect())
        .unwrap_or_default();
    entries.sort_by(|a, b| a.0.cmp(b.0));
    entries
        .into_iter()
        .filter(|(_, entry)| entry.as_dict().is_some())
        .filter_map(|(atom, entry)| {
            let reason = entry.get("reason").and_then(Pj::as_str).unwrap_or("");
            is_graded(reason).then(|| (atom.clone(), reason.to_string()))
        })
        .collect()
}

/// The graded reasons that name the stale version and carry no pin marker: (atom id, grade,
/// the context of its first mention).
fn stale(reasons: &[(String, String)]) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for (atom, reason) in reasons {
        let Some(at) = reason.find(STALE_VERSION) else {
            continue;
        };
        if reason.contains(PIN_DECLARED) {
            continue;
        }
        let chars: Vec<char> = reason.chars().collect();
        let start_char = reason[..at].chars().count();
        let end_char = start_char + STALE_VERSION.chars().count();
        let from = start_char.saturating_sub(60);
        let to = (end_char + 20).min(chars.len());
        let window: String = chars[from..to].iter().collect();
        let where_ = py::split_ws(&window).join(" ");
        out.push((atom.clone(), grade_head(reason), where_));
    }
    out
}

/// The store as `json.loads` reads it, or the `OSError`/`ValueError` text.
fn read_store(cx: &Context) -> Result<Pj, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let shown = format!("{}/{STORE}", cx.root().display());
    let Some(file) = corpus.file(STORE) else {
        return Err(format!(
            "[Errno 2] No such file or directory: {}",
            py_str(&shown)
        ));
    };
    let bytes = file.bytes().map_err(|e| e.to_string())?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    pyjson::loads(text, None).map_err(|e| e.to_string())
}

fn run(cx: &Context, count_only: bool, list: bool) -> Report {
    let mut report = Report::default();
    let store = match read_store(cx) {
        Ok(store) => store,
        Err(exc) => {
            report.out(format!(
                "  grading-pin-ratchet: FAIL cannot read the store: {exc}"
            ));
            report.code = 1;
            return report;
        }
    };
    let reasons = graded_reasons(&store);
    if reasons.len() < MIN_GRADED {
        report.out(format!(
            "  grading-pin-ratchet: FAIL only {} graded reason(s) found, below the {MIN_GRADED} \
             floor -- this reader has stopped matching the store, which is not the same as the \
             debt being paid",
            reasons.len()
        ));
        report.code = 1;
        return report;
    }
    let rows = stale(&reasons);
    let count = rows.len();
    let ungraded: Vec<&(String, String, String)> = rows
        .iter()
        .filter(|(_, g, _)| !GRADE_TAGS.contains(&g.as_str()))
        .collect();
    if !ungraded.is_empty() {
        let shown: Vec<String> = ungraded
            .iter()
            .take(3)
            .map(|(a, g, _)| format!("{a} -> {}", py_str(&g.chars().take(40).collect::<String>())))
            .collect();
        report.out(format!(
            "  grading-pin-ratchet: FAIL {} row(s) carry a grade that is neither {} nor {}, so \
             the split below would be counted wrong: {}. The population predicate and the split \
             must read the reason's grade through the SAME extractor (`_grade_head`).",
            ungraded.len(),
            GRADE_TAGS[0],
            GRADE_TAGS[1],
            shown.join(", ")
        ));
        report.code = 1;
        return report;
    }
    if count_only {
        report.out(count.to_string());
        return report;
    }
    if list {
        let mut sorted: Vec<&(String, String, String)> = rows.iter().collect();
        sorted.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
        for (atom, grade, where_) in sorted {
            report.out(format!("  {grade:<9} {atom}"));
            if !where_.is_empty() {
                report.out(format!("            ...{where_}"));
            }
        }
    }
    let partial = rows.iter().filter(|(_, g, _)| g == "PARTIAL").count();
    report.out(format!(
        "  grading-pin-ratchet: {count} graded reason(s) still declare {STALE_VERSION} (PARTIAL \
         {partial} / COMPLETE {}) of {} graded, budget {BUDGET}",
        count - partial,
        reasons.len()
    ));
    // A ratchet both ways: above the budget an atom fell back to the stale version, below it
    // the budget must come down with it. At a budget of 0 only the first can happen.
    let failure = match count.cmp(&BUDGET) {
        Ordering::Greater => format!(
            "  grading-pin-ratchet: FAIL {count} > {BUDGET} -- an atom is graded against \
             {STALE_VERSION}, which the tree does not pin. Re-measure it against the pin and move \
             its declaration; do NOT raise the budget, and do NOT substitute the version string, \
             which makes the claim true only in its letters. Run with --list to see which atoms \
             are in the population."
        ),
        Ordering::Less => format!(
            "  grading-pin-ratchet: FAIL {count} < {BUDGET} -- this commit re-measured an atom \
             against the pin, which is the direction this ratchet is for. Lower BUDGET to {count} \
             in tools/wz-verify/wz-verify/src/gates/grading_pin_ratchet.rs, in this same commit, and \
             say in the note \
             above which atom moved and what the re-measurement changed."
        ),
        Ordering::Equal => String::new(),
    };
    if !failure.is_empty() {
        report.out(failure);
        report.code = 1;
        return report;
    }
    if count == 0 {
        report.out(
            "  grading-pin-ratchet: DONE -- every graded atom declares the pin. This gate now \
             asserts by machine what open-debt item 675 asked for.",
        );
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &GradingPinRatchet;

/// The gate.
pub struct GradingPinRatchet;

impl Gate for GradingPinRatchet {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify grading_pin_ratchet")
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
        run(cx, false, false)
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        run(cx, args.flag("count"), args.flag("list"))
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
        assert_eq!(super::GATE.name(), "grading_pin_ratchet");
    }

    fn store(entries: &[(&str, Pj)]) -> Pj {
        Pj::dict([(
            "inventory_entries",
            Pj::dict(entries.iter().map(|(k, v)| (k.to_string(), v.clone()))),
        )])
    }

    fn reason(text: &str) -> Pj {
        Pj::dict([("reason", Pj::s(text))])
    }

    #[test]
    fn grading_pin_ratchet_reads_the_grade_off_the_first_word() {
        assert_eq!(grade_head("  partial (BUILT R1): x"), "PARTIAL");
        assert_eq!(grade_head("COMPLETE: x"), "COMPLETE");
        assert_eq!(grade_head("(COMPLETE)"), "");
        assert!(is_graded("COMPLETE (R2351; was PARTIAL)"));
        assert!(!is_graded("FOUNDATIONAL: x"));
    }

    #[test]
    fn grading_pin_ratchet_counts_a_stale_grade_without_the_pin_marker() {
        let s = store(&[
            ("b", reason("PARTIAL: measured at 1.5.0 long ago")),
            (
                "a",
                reason("COMPLETE (R1): at 1.5.0, PIN RE-DECLARED at R2"),
            ),
            ("c", reason("PARTIAL: at the pin")),
            ("d", reason("debt prose naming 1.5.0")),
            ("e", Pj::s("not an entry")),
        ]);
        let graded = graded_reasons(&s);
        let atoms: Vec<&str> = graded.iter().map(|(a, _)| a.as_str()).collect();
        assert_eq!(atoms, ["a", "b", "c"]);
        let rows = stale(&graded);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0, "b");
        assert_eq!(rows[0].1, "PARTIAL");
        assert_eq!(rows[0].2, "PARTIAL: measured at 1.5.0 long ago");
    }

    #[test]
    fn grading_pin_ratchet_cuts_the_context_sixty_before_and_twenty_after() {
        let text = format!("PARTIAL: {}1.5.0{}", "x".repeat(70), " y".repeat(20));
        let rows = stale(&[("a".to_string(), text)]);
        assert_eq!(
            rows[0].2,
            format!("{}1.5.0 y y y y y y y y y y", "x".repeat(60))
        );
    }

    #[test]
    fn grading_pin_ratchet_selftest_is_an_unrecognized_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GradingPinRatchet.selftest(&cx);
        assert_eq!(report.code, 2);
        assert!(report.stderr.ends_with(
            "wz-verify grading_pin_ratchet: error: unrecognized arguments: --selftest\n"
        ));
    }
}
