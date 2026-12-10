// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `store-reason-citations`: the upstream claims in the atomic store's live atom reasons are
//! held to the pin the way the tree's own claims are.
//!
//! The gate Layer Z of `scripts/run-ci.sh` runs, as
//! `scripts/wz-verify.sh store_reason_citation_gate`. It is the port of the script of the same
//! name, whose output it gave byte for byte; that script is deleted, and the rule and the budgets
//! are this file's. The reasons are classified by the upstream citation
//! anchor gate's own scanner ([`scan`]) and their root-less residue by its residue functions, so
//! the two gates read one grammar: a second classifier would measure itself. The budgets are this
//! gate's own, over the store alone.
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
use wz_corpus::{py, Tracer};

use crate::gate::{standard_main, Context, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::{
    own_directory_names, pinned, residue_ratchet_report, rootless_candidate_teachers,
    rootless_locations, rootless_residue_by_segment, scan, segment_occurrences_by_file,
    tracked_files, ByFile, Cited, Counts, Finding, Pin, FIXTURES, ROOTLESS_SEGMENTS,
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

// Every ratchet is held in both directions: above its budget a commit wrote a form the owner's
// rule forbids (repair the citation, never the budget); below it a commit repaired one, and the
// budget follows it down in the same commit, so it can only shrink.

/// Line-form upstream claims.
pub const LINE_BUDGET: usize = 22;
/// Bare upstream paths, with neither a line nor a needle.
pub const BARE_BUDGET: usize = 6;
/// Claims that do not resolve at the pin.
pub const FINDINGS_BUDGET: usize = 0;
/// Root-less line-form claims.
pub const ROOTLESS_LINE_BUDGET: usize = 66;
/// Root-less bare paths.
pub const ROOTLESS_BARE_BUDGET: usize = 9;
/// Root-less lines past the end of the file they name at the pin.
pub const ROOTLESS_STALE_LINE_BUDGET: usize = 16;
/// The residue, one row per undeclared candidate segment: rows make a movement attributable to
/// the segment that moved, which one sum cannot. A row that reaches zero is deleted.
pub const ROOTLESS_RESIDUE_BY_SEGMENT: [(&str, usize); 17] = [
    ("auth", 1),
    ("dispatcher", 9),
    ("establishment", 20),
    ("ext", 4),
    ("router", 1),
    ("storages_mgt", 7),
    ("unicast", 11),
    ("universal", 3),
    ("zenoh-backend-traits", 3),
    ("zenoh-codec", 13),
    ("zenoh-config", 8),
    ("zenoh-link-commons", 1),
    ("zenoh-link-serial", 1),
    ("zenoh-link-udp", 1),
    ("zenoh-link-ws", 4),
    ("zenoh-protocol", 4),
    ("zenoh-util", 1),
];
/// Root-less line + bare + residue: a declaration moves an occurrence between the three and
/// leaves this alone, while a new citation raises it.
pub const ROOTLESS_TOTAL_BUDGET: usize = 167;

/// The residue rows as the ratchet reads them.
fn residue_budget() -> BTreeMap<String, usize> {
    ROOTLESS_RESIDUE_BY_SEGMENT
        .iter()
        .map(|(seg, n)| (seg.to_string(), *n))
        .collect()
}

/// The root-less residue with its provenance: per-segment counts, the reason files whose rooted
/// citations taught each candidate segment, and the reason files holding each segment's tokens.
/// The last two let a refusal say where an exposure came from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Residue {
    pub by_segment: BTreeMap<String, usize>,
    pub teachers: BTreeMap<String, Vec<String>>,
    pub by_file: ByFile,
}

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
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    match corpus.json(STORE).map_err(|e| e.to_string())? {
        Some(store) => live_reasons(store),
        None => Err(format!("{STORE} is not a file of the tree")),
    }
}

/// `grade`: the reasons classified by the anchor gate's scanner, resolved against `pin` with every
/// axis on (the root-less locations included, without which the removal marker and the root-less
/// axis go unresolved while the run still reads as whole), and the residue with its provenance.
///
/// `own_dirs` is the tracked tree's directory names: the reasons have no directories of their own,
/// and without them `src/` and `tests/` would read as upstream candidates.
pub fn grade(
    reasons: &BTreeMap<String, String>,
    pin: &Pin,
    own_dirs: &HashSet<String>,
) -> (Counts, Vec<Finding>, Residue) {
    // Each atom is one file; two atoms whose names write the same file read the later text twice.
    let mut written: HashMap<String, &str> = HashMap::new();
    let mut rels = Vec::with_capacity(reasons.len());
    for (atom, text) in reasons {
        let rel = format!("{}.txt", atom.replace('/', "_"));
        written.insert(rel.clone(), text);
        rels.push(rel);
    }
    let files: Vec<Cited> = rels
        .iter()
        .map(|rel| Cited::new(rel, written[rel]))
        .collect();
    let locations = rootless_locations(pin);
    let (counts, findings) = scan(&files, Some(pin), Some(&locations));
    let residue = Residue {
        by_segment: rootless_residue_by_segment(&files, own_dirs),
        teachers: rootless_candidate_teachers(&files, own_dirs),
        by_file: segment_occurrences_by_file(&files),
    };
    (counts, findings, residue)
}

/// `_verdict`: what one run prints and its exit code. `reasons` is the population, `pin_found`
/// whether a checkout at the pin was found, `findings` each finding as printed.
pub fn verdict(
    reasons: usize,
    pin_found: bool,
    counts: &Counts,
    findings: &[String],
    residue: &Residue,
    findings_budget: usize,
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
        "store-reason-citations: {reasons} live atom reason(s) -- {} anchored, {} line-form \
         (budget {LINE_BUDGET}), {} bare (budget {BARE_BUDGET}), {} marked @ REMOVED, {} marked \
         @ ABSENT, {} unresolved (budget {findings_budget})",
        counts.anchored,
        counts.line,
        counts.bare,
        counts.gone,
        counts.absent,
        findings.len(),
    ));
    let rl_line = counts.rootless_line;
    let rl_bare = counts.rootless_bare;
    let rl_stale = counts.rootless_stale_line;
    let rl_residue: usize = residue.by_segment.values().sum();
    let residue_rows = residue_budget();
    let residue_total: usize = residue_rows.values().sum();
    let rl_total = rl_line + rl_bare + rl_residue;
    report.out(format!(
        "store-reason-citations: root-less line {rl_line} (budget {ROOTLESS_LINE_BUDGET}), \
         root-less bare {rl_bare} (budget {ROOTLESS_BARE_BUDGET}), root-less stale line \
         {rl_stale} (budget {ROOTLESS_STALE_LINE_BUDGET})"
    ));
    report.out(format!(
        "store-reason-citations: root-less residue {rl_residue} (budget {residue_total}) under \
         candidate segments no declaration covers; {rl_total} root-less in all (budget \
         {ROOTLESS_TOTAL_BUDGET}) -- declaring a segment moves an occurrence between these, it \
         never changes the total"
    ));

    let mut failed = false;
    for (name, got, budget) in [
        ("line", counts.line, LINE_BUDGET),
        ("bare", counts.bare, BARE_BUDGET),
    ] {
        if got == budget {
            continue;
        }
        failed = true;
        if got > budget {
            report.out(format!(
                "FAIL: {got} {name}-form citation(s), budget {budget}. This commit ADDED one. \
                 Upstream claims carry no line numbers (owner, 2026-09-01): write it as `path` \
                 @ `needle`; never raise the budget."
            ));
        } else {
            report.out(format!(
                "FAIL: {got} {name}-form citation(s), budget {budget}. This commit REMOVED one, \
                 which is the direction we want: lower {}_BUDGET to {got} in this same commit so \
                 the ratchet holds.",
                name.to_uppercase()
            ));
        }
    }
    for (label, got, budget, constant) in [
        (
            "root-less line-form",
            rl_line,
            ROOTLESS_LINE_BUDGET,
            "ROOTLESS_LINE_BUDGET",
        ),
        (
            "root-less bare-form",
            rl_bare,
            ROOTLESS_BARE_BUDGET,
            "ROOTLESS_BARE_BUDGET",
        ),
        (
            "root-less stale-line",
            rl_stale,
            ROOTLESS_STALE_LINE_BUDGET,
            "ROOTLESS_STALE_LINE_BUDGET",
        ),
    ] {
        if got == budget {
            continue;
        }
        failed = true;
        if got > budget {
            report.out(format!(
                "FAIL: {got} {label} citation(s), budget {budget}. This commit ADDED one (or \
                 taught a new candidate segment). Write the citation with its root, in the \
                 `path` @ `needle` form; never raise the budget."
            ));
        } else {
            report.out(format!(
                "FAIL: {got} {label} citation(s), budget {budget}. This commit REMOVED one, \
                 which is the direction we want: lower {constant} to {got} in this same commit \
                 so the ratchet holds."
            ));
        }
    }
    let row_reports = residue_ratchet_report(
        &residue_rows,
        &residue.by_segment,
        &residue.teachers,
        &residue.by_file,
        &ROOTLESS_SEGMENTS,
        "ROOTLESS_RESIDUE_BY_SEGMENT",
    );
    if !row_reports.is_empty() {
        failed = true;
        report.out(format!(
            "FAIL: the root-less residue is {rl_residue} against a budget of {residue_total}, \
             and {} segment(s) moved:",
            row_reports.len()
        ));
        for row in &row_reports {
            report.out(format!("    - {row}"));
        }
    }
    if rl_total != ROOTLESS_TOTAL_BUDGET {
        failed = true;
        if rl_total > ROOTLESS_TOTAL_BUDGET {
            report.out(format!(
                "FAIL: {rl_total} root-less occurrence(s) in all, budget {ROOTLESS_TOTAL_BUDGET}. \
                 Declaring a segment cannot move this number -- an occurrence only leaves the \
                 residue for a bucket -- so a rise is a token that was WRITTEN or EXPOSED (a \
                 rooted citation of a directory nothing had cited with its root makes it a \
                 candidate and brings the tokens already under it into the count). The \
                 per-segment lines above say which. Give each token its root, in the `path` @ \
                 `needle` form; never raise this budget."
            ));
        } else {
            report.out(format!(
                "FAIL: {rl_total} root-less occurrence(s) in all, budget {ROOTLESS_TOTAL_BUDGET}. \
                 This commit REMOVED one: a citation was given its root or marked @ REMOVED. \
                 Lower ROOTLESS_TOTAL_BUDGET to {rl_total} in this same commit so the ratchet \
                 holds."
            ));
        }
    }
    if findings.len() != findings_budget {
        failed = true;
        let moved = if findings.len() > findings_budget {
            "ADDED"
        } else {
            "REMOVED"
        };
        report.out(format!(
            "FAIL: {} claim(s) do not resolve at the pin, budget {findings_budget}. This commit \
             {moved} one.",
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
    if failed {
        report.code = 1;
    } else {
        report.out("store-reason-citations OK");
    }
    report
}

/// The check: the store's live reasons graded against the pin.
pub fn check(cx: &Context) -> Report {
    let reasons = match store_reasons(cx) {
        Ok(reasons) => reasons,
        Err(message) => return Report::refused(message),
    };
    let unmeasured = |reasons: usize| {
        verdict(
            reasons,
            false,
            &Counts::default(),
            &[],
            &Residue::default(),
            FINDINGS_BUDGET,
        )
    };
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
    let (counts, findings, residue) = grade(&reasons, &pin, &own_dirs);
    let shown: Vec<String> = findings.iter().map(Finding::repr).collect();
    verdict(
        reasons.len(),
        true,
        &counts,
        &shown,
        &residue,
        FINDINGS_BUDGET,
    )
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

/// One bucket of the scanner's eight, or the residue's sum as `rootless_undeclared`.
fn bucket(counts: &Counts, residue: &Residue, key: &str) -> usize {
    match key {
        "anchored" => counts.anchored,
        "line" => counts.line,
        "bare" => counts.bare,
        "rootless_line" => counts.rootless_line,
        "rootless_bare" => counts.rootless_bare,
        "rootless_stale_line" => counts.rootless_stale_line,
        "gone" => counts.gone,
        "absent" => counts.absent,
        "rootless_undeclared" => residue.by_segment.values().sum(),
        _ => 0,
    }
}

/// One reason graded alone, as the atom `fixture-atom`.
fn grade_one(fx: &Fx, reason: &str, own: &[&str]) -> (Counts, Vec<Finding>, Residue) {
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
        let (counts, findings, residue) = grade_one(fx, &case.reason, &case.own);
        let ok = case
            .want
            .iter()
            .all(|(key, count)| bucket(&counts, &residue, key) == *count)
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
                        bucket(&counts, &residue, key)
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
    let rows = [
        (
            "tokens with no rooted citation of their directory are not residue",
            before.by_segment.is_empty(),
        ),
        (
            "one teaching citation in ANOTHER atom exposes both tokens",
            after.by_segment == BTreeMap::from([(CRATE.to_string(), 2)]),
        ),
        (
            "the residue names the atom whose citation taught the segment",
            after.teachers.get(CRATE) == Some(&vec!["atom-teacher.txt".to_string()]),
        ),
        (
            "the residue names the atom holding the exposed tokens",
            after.by_file.get(CRATE) == Some(&BTreeMap::from([("atom-tokens.txt".to_string(), 2)])),
        ),
    ];
    for (name, ok) in rows {
        run.row(name, ok, || name.to_string());
    }
}

/// A population on its budgets, and the residue moved on its largest row.
struct Clean {
    reasons: usize,
    counts: Counts,
    residue: Residue,
    big_seg: &'static str,
}

impl Clean {
    fn new() -> Clean {
        let mut big_seg = ROOTLESS_RESIDUE_BY_SEGMENT[0];
        for row in ROOTLESS_RESIDUE_BY_SEGMENT {
            if row.1 > big_seg.1 {
                big_seg = row;
            }
        }
        Clean {
            reasons: MIN_REASONS + 5,
            counts: Counts {
                anchored: 3,
                line: LINE_BUDGET,
                bare: BARE_BUDGET,
                gone: 1,
                rootless_line: ROOTLESS_LINE_BUDGET,
                rootless_bare: ROOTLESS_BARE_BUDGET,
                rootless_stale_line: ROOTLESS_STALE_LINE_BUDGET,
                ..Counts::default()
            },
            residue: Residue {
                by_segment: residue_budget(),
                ..Residue::default()
            },
            big_seg: big_seg.0,
        }
    }

    /// The residue with its largest row moved by `delta`, which a removal cannot take to zero.
    fn moved(&self, delta: isize) -> Residue {
        let mut rows = residue_budget();
        let row = rows.entry(self.big_seg.to_string()).or_default();
        *row = row.saturating_add_signed(delta);
        Residue {
            by_segment: rows,
            ..Residue::default()
        }
    }

    /// The verdict over these counts and this residue, on the module's findings budget.
    fn verdict(&self, counts: &Counts, residue: &Residue) -> Report {
        verdict(
            self.reasons,
            true,
            counts,
            &findings(FINDINGS_BUDGET),
            residue,
            FINDINGS_BUDGET,
        )
    }
}

/// `counts` with the bucket `key` set to `value`.
fn with(mut counts: Counts, key: &str, value: usize) -> Counts {
    match key {
        "line" => counts.line = value,
        "rootless_line" => counts.rootless_line = value,
        "rootless_bare" => counts.rootless_bare = value,
        "rootless_stale_line" => counts.rootless_stale_line = value,
        _ => unreachable!("no row moves the bucket {key}"),
    }
    counts
}

/// As many findings as `n`, each printed as its name.
fn findings(n: usize) -> Vec<String> {
    (0..n).map(|i| format!("f{i}")).collect()
}

/// Every ratchet refuses a move in either direction, and a run on every budget passes; each
/// verdict prints what it prints.
fn ratchet_rows(run: &mut Run) {
    let clean = Clean::new();
    let on_budget = findings(FINDINGS_BUDGET);
    let down = verdict(
        clean.reasons,
        true,
        &clean.counts,
        &on_budget,
        &clean.residue,
        on_budget.len() + 1,
    );
    run.shown(&down);
    let name = "a REMOVED unresolved claim FAILs (ratchet down)";
    run.row(name, down.code == 1, || format!("{name}: rc={}", down.code));

    let mut extra = findings(FINDINGS_BUDGET);
    extra.push("extra".to_string());
    let mut rows: Vec<(String, Report, u8)> = vec![
        (
            "a collapsed population FAILs".to_string(),
            verdict(
                1,
                false,
                &Counts::default(),
                &[],
                &clean.residue,
                FINDINGS_BUDGET,
            ),
            1,
        ),
        (
            "no checkout declaring the pin FAILs (not a skip)".to_string(),
            verdict(
                clean.reasons,
                false,
                &Counts::default(),
                &[],
                &clean.residue,
                FINDINGS_BUDGET,
            ),
            1,
        ),
        (
            "on-budget returns 0".to_string(),
            clean.verdict(&clean.counts, &clean.residue),
            0,
        ),
        (
            "a line-form citation ADDED FAILs".to_string(),
            clean.verdict(&with(clean.counts, "line", LINE_BUDGET + 1), &clean.residue),
            1,
        ),
        (
            "a line-form citation REMOVED FAILs (ratchet down)".to_string(),
            clean.verdict(&with(clean.counts, "line", LINE_BUDGET - 1), &clean.residue),
            1,
        ),
        (
            "an ADDED unresolved claim FAILs".to_string(),
            verdict(
                clean.reasons,
                true,
                &clean.counts,
                &extra,
                &clean.residue,
                FINDINGS_BUDGET,
            ),
            1,
        ),
    ];
    for (key, budget) in [
        ("rootless_line", ROOTLESS_LINE_BUDGET),
        ("rootless_bare", ROOTLESS_BARE_BUDGET),
        ("rootless_stale_line", ROOTLESS_STALE_LINE_BUDGET),
    ] {
        for (word, moved) in [("ADDED", budget + 1), ("REMOVED", budget - 1)] {
            rows.push((
                format!("a {word} {key} occurrence FAILs"),
                clean.verdict(&with(clean.counts, key, moved), &clean.residue),
                1,
            ));
        }
    }
    for (word, delta) in [("ADDED", 1), ("REMOVED", -1)] {
        rows.push((
            format!("a {word} residue occurrence FAILs"),
            clean.verdict(&clean.counts, &clean.moved(delta)),
            1,
        ));
    }
    for (name, report, want) in rows {
        run.shown(&report);
        run.row(&name, report.code == want, || {
            format!("{name}: rc={} want {want}", report.code)
        });
    }
}

/// The summary names every root-less measurement, so an axis nobody looks at cannot read as a
/// clean one.
fn summary_rows(run: &mut Run) {
    let clean = Clean::new();
    let shown = clean.verdict(&clean.counts, &clean.residue).stdout;
    for needle in [
        "root-less line",
        "root-less bare",
        "root-less stale",
        "root-less residue",
        "root-less in all",
    ] {
        let quoted = py::py_repr_str(needle);
        run.row(
            &format!("the summary prints {quoted}"),
            shown.contains(needle),
            || format!("the summary never prints {quoted}"),
        );
    }
}

/// A declaration moves one occurrence from the residue into a declared bucket: the per-bucket
/// ratchets fire and the total stays silent. A new citation raises the residue alone, and the
/// total fires on its own account.
fn conservation_rows(run: &mut Run) {
    let clean = Clean::new();
    let mut counts = clean.counts;
    counts.rootless_line = ROOTLESS_LINE_BUDGET + 1;
    let declared = clean.verdict(&counts, &clean.moved(-1));
    run.row(
        "a declaration-shaped move leaves the total silent",
        declared.code == 1 && !declared.stdout.contains("in all, budget"),
        || {
            format!(
                "a declaration-shaped move fired the total (rc={})",
                declared.code
            )
        },
    );
    let written = clean.verdict(&clean.counts, &clean.moved(1));
    run.row(
        "a new root-less citation fires the total",
        written.code == 1 && written.stdout.contains("in all, budget"),
        || "a new root-less citation did not fire the total".to_string(),
    );
}

/// What the refusal says about an exposure: a segment with no row, taught by one atom and held by
/// another, is named with both.
fn exposure_rows(run: &mut Run) {
    let clean = Clean::new();
    let mut by_segment = residue_budget();
    by_segment.insert(CRATE.to_string(), 2);
    let exposed = Residue {
        by_segment,
        teachers: BTreeMap::from([(CRATE.to_string(), vec!["atom-teacher.txt".to_string()])]),
        by_file: BTreeMap::from([(
            CRATE.to_string(),
            BTreeMap::from([("atom-tokens.txt".to_string(), 2)]),
        )]),
    };
    let report = clean.verdict(&clean.counts, &exposed);
    let segment = format!("NEW candidate segment `{CRATE}`");
    for (what, needle) in [
        ("names the exposed segment", segment.as_str()),
        (
            "names the atom whose citation taught it",
            "atom-teacher.txt",
        ),
        (
            "names the atom holding the tokens, with the count",
            "atom-tokens.txt x2",
        ),
        ("says the repair is a fixed point", "fixed point"),
        ("says the total can be moved by exposure", "EXPOSED"),
    ] {
        run.row(
            &format!("the exposure refusal {what}"),
            report.code == 1 && report.stdout.contains(needle),
            || format!("the exposure refusal never {what} (rc={})", report.code),
        );
    }
}

/// `repr` of a list of strings.
fn list_repr(items: &[&str]) -> String {
    let shown: Vec<String> = items.iter().map(|item| py::py_repr_str(item)).collect();
    format!("[{}]", shown.join(", "))
}

/// The residue table carries no row at zero and no row of a declared segment.
fn table_rows(run: &mut Run) {
    let dead: Vec<&str> = ROOTLESS_RESIDUE_BY_SEGMENT
        .iter()
        .filter(|(_, n)| *n == 0)
        .map(|(seg, _)| *seg)
        .collect();
    let mut double: Vec<&str> = ROOTLESS_RESIDUE_BY_SEGMENT
        .iter()
        .map(|(seg, _)| *seg)
        .filter(|seg| ROOTLESS_SEGMENTS.contains(seg))
        .collect();
    double.sort_unstable();
    double.dedup();
    run.row(
        "the residue table carries no dead row",
        dead.is_empty() && double.is_empty(),
        || {
            format!(
                "residue table carries dead rows: zero {}, declared {}",
                list_repr(&dead),
                list_repr(&double)
            )
        },
    );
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
    ratchet_rows(&mut run);
    summary_rows(&mut run);
    conservation_rows(&mut run);
    exposure_rows(&mut run);
    table_rows(&mut run);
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
    fn every_ratchet_refuses_a_move_in_either_direction() {
        let run = rows(ratchet_rows);
        assert_eq!(run.report.stdout.matches("  selftest ok    ").count(), 15);
        holds(run);
    }

    #[test]
    fn summary_prints_every_rootless_measurement() {
        holds(rows(summary_rows));
    }

    #[test]
    fn a_declaration_moves_no_total_and_a_new_citation_does() {
        holds(rows(conservation_rows));
    }

    #[test]
    fn exposure_refusal_names_the_segment_and_both_atoms() {
        holds(rows(exposure_rows));
    }

    #[test]
    fn residue_table_has_no_dead_row() {
        holds(rows(table_rows));
    }

    #[test]
    fn selftest_passes_and_ends_as_the_script_does() {
        let report = selftest(&Tracer::default());
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("store-reason-citations selftest OK\n"));
        assert_eq!(report.stdout.matches("  selftest ok    ").count(), 46);
    }

    #[test]
    fn on_budget_the_verdict_prints_its_summary_and_passes() {
        let clean = Clean::new();
        let report = clean.verdict(&clean.counts, &clean.residue);
        assert_eq!(report.code, 0);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines.len(), 4, "{}", report.stdout);
        assert_eq!(
            lines[0],
            format!(
                "store-reason-citations: 45 live atom reason(s) -- 3 anchored, {LINE_BUDGET} \
                 line-form (budget {LINE_BUDGET}), {BARE_BUDGET} bare (budget {BARE_BUDGET}), 1 \
                 marked @ REMOVED, 0 marked @ ABSENT, 0 unresolved (budget {FINDINGS_BUDGET})"
            )
        );
        assert!(lines[2].contains(&format!(
            "{ROOTLESS_TOTAL_BUDGET} root-less in all (budget {ROOTLESS_TOTAL_BUDGET})"
        )));
        assert_eq!(lines[3], "store-reason-citations OK");
    }

    #[test]
    fn a_finding_is_printed_with_the_repair_advice() {
        let clean = Clean::new();
        let mut shown = findings(FINDINGS_BUDGET);
        shown.push("Finding(where='a.txt', detail='gone')".to_string());
        let report = verdict(
            clean.reasons,
            true,
            &clean.counts,
            &shown,
            &clean.residue,
            FINDINGS_BUDGET,
        );
        assert_eq!(report.code, 1);
        assert!(report
            .stdout
            .contains("This commit ADDED one.\n    - Finding(where='a.txt', detail='gone')\n"));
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
