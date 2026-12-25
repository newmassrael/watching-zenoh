// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `store-reason-citations`: the upstream claims in the atomic store's live atom reasons are
//! held to the pin the way the tree's own claims are.
//!
//! The gate Layer Z of `scripts/run-ci.sh` runs, as
//! `scripts/wz-verify.sh store_reason_citation_gate`. It is the port of the script of the same
//! name, whose output it gave byte for byte; that script is deleted, and the rule is this file's. The reasons are classified by the upstream citation
//! anchor gate's own scanner ([`scan`]) and counted by its own [`tallies`], so the two gates read one grammar: a
//! second classifier would measure itself. A claim that does not resolve is red; the claims with no
//! anchor are counted over the store alone, and a landing that raises main's count is refused
//! (`Gate::counts`).
//!
//! The resolving arm always runs, against the checkout that declares the pinned version
//! ([`pinned`]); none found is a failure, not a skip, since the form arm alone would pass a claim
//! that names nothing. No upstream path literal appears in this file: it is tracked, so a literal
//! here would be a citation the anchor gate grades, and the fixtures build their paths by joining.
//!
//! The store's ledger quotes citations verbatim and stays out of the anchor gate's population; the
//! live reasons are reached through `inventory_entries`, so the ledger stays out by construction.
//!
//! # Differences
//!
//! 1. The reasons are scanned in memory, each under the name the script writes it to
//!    (`<atom>.txt`, `/` written `_`); the script writes them to a temporary directory and reads them
//!    back. A reason the script could not write (a lone surrogate) is a store serde_json does not
//!    read, which is refused (point 2).
//! 2. A store that is missing or does not parse is refused with its message, exit 1, and so is an
//!    entry that is no object or a reason that is no string; the script stops with a traceback.
//! 3. The tracked listing the tree's directory names come from runs through `wz_corpus::git`
//!    ([`tracked_files`]); a failure of it is a refusal naming git's message.
//! 4. `-h` prints the usage line only.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;
use wz_corpus::{py, Corpus, Tracer};

use crate::counts::Parts;
use crate::gate::{standard_main, Context, Gate, Origin, Reads, Report, Tallies, Tally, NO_BASE};
use crate::gates::upstream_citation_anchor_gate::{
    own_directory_names, pinned, prose_files, rootless_locations, scan, tallies, tracked_files,
    Cited, Counts, Finding, Pin, FIXTURES, ROOTLESS_SEGMENTS,
};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &[
        "the location of the tree",
        "the pinned upstream checkout",
        "the selftest's own checkouts",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &["the selftest's own checkouts"],
};

/// The store, relative to the root.
pub const STORE: &str = "docs/.atomic/workspace.atomic.json";

/// The namespaces of `inventory_entries` that hold no atom (the depth-axis census excludes them
/// too).
const PRESET_PREFIX: &str = "preset-";
const DEBT_PREFIX: &str = "debt-";

/// A population under this means the reader stopped matching the store, not that the store
/// stopped making claims.
pub const MIN_REASONS: usize = 40;

/// `live_reasons`: every atom's live reason, the preset and debt namespaces left out, a blank
/// reason left out.
pub fn live_reasons(store: &Value) -> Result<BTreeMap<String, String>, String> {
    let Some(entries) = store.get("inventory_entries").and_then(Value::as_object) else {
        return Err(format!("{STORE} holds no `inventory_entries` mapping."));
    };
    let mut out = BTreeMap::new();
    for (id, entry) in entries {
        if id.starts_with(PRESET_PREFIX) || id.starts_with(DEBT_PREFIX) {
            continue;
        }
        let reason = match entry {
            Value::Null => None,
            Value::Object(fields) => fields.get("reason"),
            _ => return Err(format!("{STORE}: the entry {id} is not an object")),
        };
        let reason = match reason {
            None | Some(Value::Null) | Some(Value::Bool(false)) => continue,
            Some(Value::String(text)) => text,
            Some(_) => return Err(format!("{STORE}: the reason of {id} is not a string")),
        };
        if !py::strip(reason).is_empty() {
            out.insert(id.clone(), reason.clone());
        }
    }
    Ok(out)
}

/// The reasons of the store of the tree at `cx`.
fn store_reasons(cx: &Context) -> Result<BTreeMap<String, String>, String> {
    reasons_of(cx.corpus().map_err(|e| e.to_string())?)
}

/// The reasons of the store `corpus` holds.
fn reasons_of(corpus: &Corpus) -> Result<BTreeMap<String, String>, String> {
    match corpus.json(STORE).map_err(|e| e.to_string())? {
        Some(store) => live_reasons(store),
        None => Err(format!("{STORE} is not a file of the tree")),
    }
}

/// `grade`: the reasons classified by the anchor gate's scanner, resolved against `pin` with every
/// axis on (the root-less locations included, without which the removal marker and the root-less
/// axis go unresolved while the run still reads as whole), and the claims with no anchor counted.
///
/// `own_dirs` is the tracked tree's directory names: the reasons have no directories of their own,
/// and without them `src/` and `tests/` would read as upstream candidates.
pub fn grade(
    reasons: &BTreeMap<String, String>,
    pin: &Pin,
    own_dirs: &HashSet<String>,
) -> (Counts, Vec<Finding>, Tallies) {
    let files = cited(reasons);
    let locations = rootless_locations(pin);
    let (counts, findings) = scan(&files, Some(pin), Some(&locations));
    // An atom is one reason, and its text moves to no other.
    let unanchored = tallies(&files, own_dirs).into_iter().map(|(name, tally)| {
        let summed = false;
        (name, Tally { summed, ..tally })
    });
    (counts, findings, unanchored.collect())
}

/// The reasons as the anchor gate's scanner reads files, each under its atom's name.
fn cited(reasons: &BTreeMap<String, String>) -> Vec<Cited> {
    // Each atom is one file; two atoms whose names write the same file read the later text twice.
    let mut written: HashMap<String, &str> = HashMap::new();
    let mut rels = Vec::with_capacity(reasons.len());
    for (atom, text) in reasons {
        let rel = format!("{}.txt", atom.replace('/', "_"));
        written.insert(rel.clone(), text);
        rels.push(rel);
    }
    rels.iter()
        .map(|rel| Cited::new(rel, written[rel]))
        .collect()
}

/// `_verdict`: what one run prints and its exit code. `reasons` is the population, `pin_found`
/// whether a checkout at the pin was found, `findings` each finding as printed, `unanchored` the
/// claims with no anchor.
pub fn verdict(
    reasons: usize,
    pin_found: bool,
    counts: &Counts,
    findings: &[String],
    unanchored: &Tallies,
) -> Report {
    let mut report = Report::default();
    if reasons < MIN_REASONS {
        report.out(format!(
            "FAIL: only {reasons} live atom reason(s) found, expected at least {MIN_REASONS}. A \
             population that collapsed means the reader stopped matching the store, not that the \
             store stopped making claims."
        ));
        report.code = 1;
        return report;
    }
    if !pin_found {
        report.out(
            "FAIL: no checkout declaring the pinned upstream version is reachable, so no claim \
             here could be resolved. That is a SKIP, and a skip must not report green.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "store-reason-citations: {reasons} live atom reason(s) -- {} anchored, {} marked \
         @ REMOVED, {} marked @ ABSENT, {} unresolved",
        counts.anchored,
        counts.gone,
        counts.absent,
        findings.len(),
    ));
    let counted: Vec<String> = unanchored
        .iter()
        .map(|(name, tally)| format!("{} {name}", tally.total()))
        .collect();
    report.out(format!(
        "store-reason-citations: claims with no anchor -- {}; {} root-less line(s) past the end \
         of the file they name. {NO_BASE}.",
        counted.join(", "),
        counts.rootless_stale_line,
    ));

    if findings.is_empty() {
        report.out("store-reason-citations OK");
    } else {
        report.code = 1;
        report.out(format!(
            "FAIL: {} claim(s) do not resolve at the pin.",
            findings.len()
        ));
        for finding in findings {
            report.out(format!("    - {finding}"));
        }
        report.out(
            "      A path that MOVED is repaired by repointing it and adding a\n      needle. A \
             path named BECAUSE it is gone is repaired with the\n      absence marker -- making \
             that one resolve would make a true\n      sentence false. A claim whose SUBJECT is \
             gone upstream is a\n      stale GRADING: re-grade the atom, do not edit the \
             citation.",
        );
    }
    report
}

/// The check: the store's live reasons graded against the pin.
pub fn check(cx: &Context) -> Report {
    let reasons = match store_reasons(cx) {
        Ok(reasons) => reasons,
        Err(message) => return Report::refused(message),
    };
    let unmeasured =
        |reasons: usize| verdict(reasons, false, &Counts::default(), &[], &Tallies::new());
    if reasons.len() < MIN_REASONS {
        return unmeasured(reasons.len());
    }
    let pin = match pinned(cx) {
        Ok(Some(pin)) => pin,
        Ok(None) => return unmeasured(reasons.len()),
        Err(message) => return Report::refused(message),
    };
    let own_dirs = match tracked_files(cx) {
        Ok(files) => own_directory_names(&files),
        Err(message) => return Report::refused(message),
    };
    let (counts, findings, unanchored) = grade(&reasons, &pin, &own_dirs);
    let shown: Vec<String> = findings.iter().map(Finding::repr).collect();
    verdict(reasons.len(), true, &counts, &shown, &unanchored)
}

pub struct StoreReasonCitation;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &StoreReasonCitation;

impl Gate for StoreReasonCitation {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify store_reason_citation_gate")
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
        check(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx.tracer())
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        let own_dirs = own_directory_names(&prose_files(tree));
        Some(reasons_of(tree).map(|reasons| tallies(&cited(&reasons), &own_dirs)))
    }

    /// The script runs the check when it is given no mode at all, which is how the pre-push hook
    /// calls it.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.is_empty() {
            return check(cx);
        }
        standard_main(self, cx, argv)
    }
}

// ── selftest ────────────────────────────────────────────────────────────────────────────────────
// Fixture paths are assembled, never written whole: the anchor gate scans this file, and a
// literal here would be a citation of it.

/// `"/".join(parts)`.
fn p(parts: &[&str]) -> String {
    parts.join("/")
}

/// The crate directory the fixtures cite under a declared root.
const CRATE: &str = "zzz-fixture-crate";

/// The paths the fixtures cite.
struct Names {
    /// A rooted path the fake pin does not have.
    gone: String,
    /// A rooted path the fake pin has.
    lives: String,
    /// A root-less path under the first declared segment that the fake pin has.
    rl_lives: String,
    /// A token under `CRATE`, a segment a rooted citation teaches and no declaration covers.
    residue: String,
}

impl Names {
    fn new() -> Names {
        Names {
            gone: p(&["io", CRATE, "src", "vanished.rs"]),
            lives: p(&["io", CRATE, "src", "present.rs"]),
            rl_lives: p(&[ROOTLESS_SEGMENTS[0], "rl_present.rs"]),
            residue: p(&[CRATE, "src", "present.rs"]),
        }
    }
}

/// The fake pin: the live rooted file, and the live root-less file under a directory of the
/// declared segment's name, which the root-less resolution finds exactly once.
struct Fx {
    _dir: wz_corpus::scratch::TempDir,
    pin: Pin,
    n: Names,
}

impl Fx {
    fn new(tracer: &Tracer) -> Result<Fx, String> {
        let dir =
            wz_corpus::scratch::TempDir::new("wz-store-selftest-").map_err(|e| e.to_string())?;
        let src = dir.path.join("ref").join("io").join(CRATE).join("src");
        let seg = src.join(ROOTLESS_SEGMENTS[0]);
        std::fs::create_dir_all(&seg).map_err(|e| e.to_string())?;
        std::fs::write(src.join("present.rs"), "fn needle_here() {}\n".repeat(20))
            .map_err(|e| e.to_string())?;
        std::fs::write(seg.join("rl_present.rs"), "fn rl_here() {}\n".repeat(20))
            .map_err(|e| e.to_string())?;
        let pin = Pin::at(&dir.path.join("ref").to_string_lossy(), tracer, FIXTURES);
        Ok(Fx {
            _dir: dir,
            pin,
            n: Names::new(),
        })
    }
}

/// One selftest run: what it printed and how many rows failed.
#[derive(Default)]
struct Run {
    report: Report,
    failures: usize,
}

impl Run {
    /// A row: `ok` prints its name, otherwise `failure` is printed and counted.
    fn row(&mut self, name: &str, ok: bool, failure: impl FnOnce() -> String) {
        if ok {
            self.report.out(format!("  selftest ok    {name}"));
        } else {
            self.report.out(format!("  selftest FAIL  {}", failure()));
            self.failures += 1;
        }
    }

    /// What a verdict printed, which the script lets through to its output.
    fn shown(&mut self, verdict: &Report) {
        self.report.stdout.push_str(&verdict.stdout);
    }
}

/// The tokens `unanchored` counts under segments no declaration covers.
fn residue(unanchored: &Tallies) -> usize {
    let of = unanchored
        .iter()
        .filter(|(name, _)| name.starts_with("root-less `"));
    of.map(|(_, tally)| tally.total()).sum()
}

/// One bucket of the scanner's eight, or [`residue`] as `rootless_undeclared`.
fn bucket(counts: &Counts, unanchored: &Tallies, key: &str) -> usize {
    match key {
        "anchored" => counts.anchored,
        "line" => counts.line,
        "bare" => counts.bare,
        "rootless_line" => counts.rootless_line,
        "rootless_bare" => counts.rootless_bare,
        "rootless_stale_line" => counts.rootless_stale_line,
        "gone" => counts.gone,
        "absent" => counts.absent,
        "rootless_undeclared" => residue(unanchored),
        _ => 0,
    }
}

/// One reason graded alone, as the atom `fixture-atom`.
fn grade_one(fx: &Fx, reason: &str, own: &[&str]) -> (Counts, Vec<Finding>, Tallies) {
    let reasons = BTreeMap::from([("fixture-atom".to_string(), reason.to_string())]);
    let own: HashSet<String> = own.iter().map(|d| d.to_string()).collect();
    grade(&reasons, &fx.pin, &own)
}

/// One classifier row: a reason graded alone, the buckets and the number of findings it must
/// give, and the tree's own directory names it is graded with.
struct Case {
    name: &'static str,
    reason: String,
    want: Vec<(&'static str, usize)>,
    findings: usize,
    own: Vec<&'static str>,
}

impl Case {
    fn new(
        name: &'static str,
        reason: String,
        want: Vec<(&'static str, usize)>,
        findings: usize,
    ) -> Case {
        Case {
            name,
            reason,
            want,
            findings,
            own: Vec::new(),
        }
    }
}

/// Each classifier row pins one bucket decision of the anchor gate's scanner over a reason.
fn classifier_rows(run: &mut Run, fx: &Fx) {
    let n = &fx.n;
    let cases = vec![
        Case::new(
            "an anchored claim on a live path resolves",
            format!(
                "The surface is `{}` @ `needle_here`, mirrored here.",
                n.lives
            ),
            vec![("anchored", 1)],
            0,
        ),
        Case::new(
            "a line-form claim counts as line, not anchored",
            format!("See {}:3 for the shape.", n.lives),
            vec![("line", 1), ("anchored", 0)],
            0,
        ),
        Case::new(
            "a bare mention counts as bare",
            format!("The upstream file {} carries it.", n.lives),
            vec![("bare", 1)],
            0,
        ),
        Case::new(
            "a line PAST the end of a live file is a finding",
            format!("See {}:9999 for the shape.", n.lives),
            vec![("line", 1)],
            1,
        ),
        Case::new(
            "a claim on a path GONE at the pin is a finding",
            format!("See {}:12 for the shape.", n.gone),
            vec![("line", 1)],
            1,
        ),
        Case::new(
            "a path marked absent, and it IS gone, is NOT a finding",
            format!(
                "The old module `{}` @ REMOVED -- upstream folded it away.",
                n.gone
            ),
            vec![("gone", 1)],
            0,
        ),
        Case::new(
            "a path marked absent that STILL EXISTS is a finding",
            format!(
                "The old module `{}` @ REMOVED -- upstream folded it away.",
                n.lives
            ),
            vec![("gone", 1)],
            1,
        ),
        Case::new(
            "a needle asserted absent, and it IS absent, is NOT a finding",
            format!(
                "The capability is gone: `{}` @ ABSENT `fn withdrawn()`.",
                n.lives
            ),
            vec![("absent", 1), ("bare", 0)],
            0,
        ),
        Case::new(
            "a needle asserted absent that came BACK is a finding",
            format!(
                "The capability is gone: `{}` @ ABSENT `needle_here`.",
                n.lives
            ),
            vec![("absent", 1), ("bare", 0)],
            1,
        ),
        Case::new(
            "a root-less line on a live file counts rootless_line, nothing stale",
            format!("See {}:3 for the shape.", n.rl_lives),
            vec![
                ("rootless_line", 1),
                ("rootless_stale_line", 0),
                ("rootless_bare", 0),
                ("line", 0),
            ],
            0,
        ),
        Case::new(
            "a root-less line PAST the end is stale, and not a finding",
            format!("See {}:9999 for the shape.", n.rl_lives),
            vec![("rootless_line", 1), ("rootless_stale_line", 1)],
            0,
        ),
        Case::new(
            "a root-less bare path counts rootless_bare, not bare",
            format!("The upstream file {} carries it.", n.rl_lives),
            vec![("rootless_bare", 1), ("bare", 0)],
            0,
        ),
        Case::new(
            "a token under a taught segment no declaration covers is residue",
            format!(
                "The surface is `{}` @ `needle_here`; compare {} too.",
                n.lives, n.residue
            ),
            vec![("rootless_undeclared", 1)],
            0,
        ),
        Case {
            own: vec![CRATE],
            ..Case::new(
                "a segment that is the TREE's own directory is not residue",
                format!(
                    "The surface is `{}` @ `needle_here`; compare {} too.",
                    n.lives, n.residue
                ),
                vec![("rootless_undeclared", 0)],
                0,
            )
        },
    ];
    for case in cases {
        let (counts, findings, unanchored) = grade_one(fx, &case.reason, &case.own);
        let ok = case
            .want
            .iter()
            .all(|(key, count)| bucket(&counts, &unanchored, key) == *count)
            && findings.len() == case.findings;
        let name = case.name;
        run.row(name, ok, || {
            let shown: Vec<String> = case
                .want
                .iter()
                .map(|(key, _)| {
                    format!(
                        "{}: {}",
                        py::py_repr_str(key),
                        bucket(&counts, &unanchored, key)
                    )
                })
                .collect();
            format!(
                "{name}: counts={{{}}} findings={}",
                shown.join(", "),
                findings.len()
            )
        });
    }
}

/// The residue keeps its provenance: the same two tokens, with and without a rooted citation of
/// their directory in another atom.
fn provenance_rows(run: &mut Run, fx: &Fx) {
    let n = &fx.n;
    let tokens = (
        "atom-tokens".to_string(),
        format!("Compare {}, and {} again.", n.residue, n.residue),
    );
    let teach = (
        "atom-teacher".to_string(),
        format!("The surface is `{}` @ `needle_here`.", n.lives),
    );
    let none = HashSet::new();
    let (_, _, before) = grade(&BTreeMap::from([tokens.clone()]), &fx.pin, &none);
    let (_, _, after) = grade(&BTreeMap::from([tokens, teach]), &fx.pin, &none);
    let after = after.get(&format!("root-less `{CRATE}`"));
    let rows = [
        (
            "tokens with no rooted citation of their directory are not residue",
            residue(&before) == 0,
        ),
        (
            "one teaching citation in ANOTHER atom exposes both tokens",
            after.is_some_and(|tally| tally.total() == 2),
        ),
        (
            "the residue names the atom whose citation taught the segment",
            after.is_some_and(|tally| tally.repair.contains("(atom-teacher.txt)")),
        ),
        (
            "the residue names the atom holding the exposed tokens",
            after.is_some_and(|tally| {
                tally.held == BTreeMap::from([("atom-tokens.txt".to_string(), 2)])
            }),
        ),
    ];
    for (name, ok) in rows {
        run.row(name, ok, || name.to_string());
    }
}

/// The verdict over a population of claims that all resolve but `findings`, one of them with no
/// anchor.
fn verdict_of(findings: &[&str]) -> Report {
    let counts = Counts {
        anchored: 3,
        line: 1,
        gone: 1,
        rootless_stale_line: 2,
        ..Counts::default()
    };
    let line = Tally {
        held: BTreeMap::from([("an-atom.txt".to_string(), 1)]),
        ..Tally::default()
    };
    let findings: Vec<String> = findings.iter().map(|f| f.to_string()).collect();
    let unanchored = Tallies::from([("line-form".to_string(), line)]);
    verdict(MIN_REASONS + 5, true, &counts, &findings, &unanchored)
}

/// A claim that does not resolve fails and one with no anchor does not; each verdict prints what it
/// prints.
fn verdict_rows(run: &mut Run) {
    let none = Tallies::new();
    let rows = [
        (
            "a collapsed population FAILs",
            verdict(1, true, &Counts::default(), &[], &none),
            1,
        ),
        (
            "no checkout declaring the pin FAILs (not a skip)",
            verdict(MIN_REASONS, false, &Counts::default(), &[], &none),
            1,
        ),
        (
            "a claim with no anchor is counted and not refused",
            verdict_of(&[]),
            0,
        ),
        ("an unresolved claim FAILs", verdict_of(&["f0"]), 1),
    ];
    for (name, report, want) in rows {
        run.shown(&report);
        run.row(name, report.code == want, || {
            format!("{name}: rc={} want {want}", report.code)
        });
    }
}

/// `selftest`: the classifier rows over a fake pin, then the verdict rows.
pub fn selftest(tracer: &Tracer) -> Report {
    let mut run = Run::default();
    match Fx::new(tracer) {
        Ok(fx) => {
            classifier_rows(&mut run, &fx);
            provenance_rows(&mut run, &fx);
        }
        Err(message) => {
            return Report::refused(format!(
                "store-reason-citations selftest: the fixtures cannot be written: {message}"
            ))
        }
    }
    verdict_rows(&mut run);
    let mut report = run.report;
    if run.failures > 0 {
        report.out(format!(
            "store-reason-citations selftest: {} failure(s)",
            run.failures
        ));
        report.code = 1;
    } else {
        report.out("store-reason-citations selftest OK");
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(part: impl FnOnce(&mut Run)) -> Run {
        let mut run = Run::default();
        part(&mut run);
        run
    }

    fn holds(run: Run) {
        assert_eq!(run.failures, 0, "{}", run.report.stdout);
        assert!(!run.report.stdout.contains("selftest FAIL"));
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "store_reason_citation_gate");
    }

    #[test]
    fn classifier_puts_each_reason_in_the_anchor_gates_bucket() {
        let fx = Fx::new(&Tracer::default()).expect("the fixtures");
        holds(rows(|run| classifier_rows(run, &fx)));
    }

    #[test]
    fn residue_names_the_atom_that_taught_it_and_the_atom_that_holds_it() {
        let fx = Fx::new(&Tracer::default()).expect("the fixtures");
        holds(rows(|run| provenance_rows(run, &fx)));
    }

    #[test]
    fn a_claim_that_does_not_resolve_fails_and_one_with_no_anchor_is_counted() {
        holds(rows(verdict_rows));
    }

    #[test]
    fn counts_name_the_atom_that_holds_each_claim_with_no_anchor() {
        let n = Names::new();
        let store = |reasons: serde_json::Value| {
            let store = serde_json::json!({ "inventory_entries": reasons });
            (STORE.to_string(), store.to_string())
        };
        let held = |files: Vec<(String, String)>| {
            let tallies = GATE
                .counts(&Corpus::in_memory(files), &Parts::none())
                .expect("the gate holds counts")
                .expect("the store reads");
            let held = tallies.into_iter().map(|(name, tally)| (name, tally.held));
            held.filter(|(_, held)| !held.is_empty())
                .collect::<Vec<_>>()
        };
        let of = |name: &str, atom: &str, n: usize| {
            (name.to_string(), BTreeMap::from([(atom.to_string(), n)]))
        };
        let line = format!("See {}:3 and {}:4.", n.lives, n.lives);
        let teach = format!("The surface is `{}` @ `needle_here`.", n.lives);
        let token = format!("Compare {}.", n.residue);
        let reasons = serde_json::json!({
            "a": {"reason": line}, "b": {"reason": teach}, "c": {"reason": token},
            "debt-d": {"reason": line},
        });
        let residue = format!("root-less `{CRATE}`");
        // Red when a debt's reason is counted, or an atom's claims are the store's.
        assert_eq!(
            held(vec![store(reasons.clone())]),
            [of("line-form", "a.txt", 2), of(&residue, "c.txt", 1)]
        );
        // Red when a directory of the tree itself is read as one of the upstream's.
        let own = (format!("crates/{CRATE}/lib.rs"), String::new());
        assert_eq!(
            held(vec![store(reasons), own]),
            [of("line-form", "a.txt", 2)]
        );
        // Red when a tree with no store counts as one whose reasons claim nothing.
        let none = Corpus::in_memory([("docs/a.md", "prose\n")]);
        assert!(matches!(GATE.counts(&none, &Parts::none()), Some(Err(_))));
    }

    #[test]
    fn selftest_passes_and_ends_as_the_script_does() {
        let report = selftest(&Tracer::default());
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("store-reason-citations selftest OK\n"));
        assert_eq!(report.stdout.matches("  selftest ok    ").count(), 22);
    }

    #[test]
    fn the_verdict_prints_what_it_counted_and_that_it_holds_it_to_nothing() {
        let report = verdict_of(&[]);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            format!(
                "store-reason-citations: 45 live atom reason(s) -- 3 anchored, 1 marked @ REMOVED, 0 \
                 marked @ ABSENT, 0 unresolved\nstore-reason-citations: claims with no anchor -- 1 \
                 line-form; 2 root-less line(s) past the end of the file they name. {NO_BASE}.\n\
                 store-reason-citations OK\n"
            )
        );
    }

    #[test]
    fn a_finding_is_printed_with_the_repair_advice() {
        let report = verdict_of(&["Finding(where='a.txt', detail='gone')"]);
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains(
            "FAIL: 1 claim(s) do not resolve at the pin.\n    - Finding(where='a.txt', detail='gone')\n"
        ));
        assert!(report
            .stdout
            .ends_with("stale GRADING: re-grade the atom, do not edit the citation.\n"));
    }

    #[test]
    fn live_reasons_leave_out_presets_debts_and_blank_reasons() {
        let store = serde_json::json!({"inventory_entries": {
            "b-atom": {"reason": "second"},
            "a-atom": {"reason": "first"},
            "preset-x": {"reason": "a preset"},
            "debt-y": {"reason": "a debt"},
            "blank": {"reason": " \n\t"},
            "none": {"reason": null},
            "missing": {},
            "null": null,
        }});
        let got = live_reasons(&store).expect("a readable store");
        assert_eq!(
            got,
            BTreeMap::from([
                ("a-atom".to_string(), "first".to_string()),
                ("b-atom".to_string(), "second".to_string()),
            ])
        );
    }

    #[test]
    fn a_store_without_its_mapping_or_with_a_strange_reason_is_refused() {
        assert_eq!(
            live_reasons(&serde_json::json!({"inventory_entries": []})),
            Err(format!("{STORE} holds no `inventory_entries` mapping."))
        );
        assert!(live_reasons(&serde_json::json!({})).is_err());
        assert!(live_reasons(&serde_json::json!({"inventory_entries": {"a": 1}})).is_err());
        assert!(
            live_reasons(&serde_json::json!({"inventory_entries": {"a": {"reason": 2}}})).is_err()
        );
    }

    #[test]
    fn two_atoms_that_write_one_file_are_both_read_with_the_later_text() {
        let fx = Fx::new(&Tracer::default()).expect("the fixtures");
        let bare = format!("The upstream file {} carries it.", fx.n.lives);
        let reasons = BTreeMap::from([
            ("x/y".to_string(), bare),
            ("x_y".to_string(), "nothing here".to_string()),
        ]);
        let (counts, _, _) = grade(&reasons, &fx.pin, &HashSet::new());
        assert_eq!(counts.bare, 0);
    }

    #[test]
    fn a_bare_argv_runs_the_check_and_an_unknown_flag_is_refused() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let checked = GATE.main(&cx, &[]);
        assert_eq!(checked.code, 1);
        assert!(!checked.stderr.contains("usage:"), "{}", checked.stderr);
        let refused = GATE.main(&cx, &["--bogus".to_string()]);
        assert_eq!(refused.code, 2);
        assert!(refused.stderr.ends_with(
            "wz-verify store_reason_citation_gate: error: unrecognized arguments: --bogus\n"
        ));
    }
}
