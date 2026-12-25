// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `store-reasons`: every anchored upstream claim in an inventory reason of the store still
//! holds at the pin, in its three forms (anchored, `@ REMOVED` and `@ ABSENT`).
//!
//! The gate Layers C0 and Z of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh store_reasons_resolve`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's. The
//! roots are [`UPSTREAM_ROOTS`] and the checkout [`pinned`], both the anchor gate's port; no
//! upstream path is written here.
//!
//! # The rule
//!
//! Every anchored upstream claim in an inventory reason of the store still holds at the pin, in its
//! three forms (anchored, `@ REMOVED` and `@ ABSENT`). The frozen changelog is history and is not
//! read; the live inventory reasons are the standing claims. Each anchored needle must be found in
//! its file at the pinned checkout, a removed path must be absent there and an absent needle must
//! not be found; a claim that no longer holds is a finding, and a population under its floor fails.
//!
//! # Differences from the script
//! 1. The pinned checkout's `.rs` files are [`Corpus::external`]'s, in its order: for a git
//!    checkout, its tracked files and its untracked files git does not ignore, where the script
//!    globs the disk (`rglob`, its directory order), so an ignored `.rs` file outside a
//!    `target` directory is not read, and the first file a `@ REMOVED` failure names, when
//!    several end with the path, is the first in that order.
//! 2. A store that is missing or no JSON is refused with the corpus's or serde_json's message in
//!    the parentheses, where the script prints Python's.

use std::collections::BTreeMap;

use serde_json::Value;
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::{pinned, UPSTREAM_ROOTS};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "docs/.atomic/workspace.atomic.json",
        "scripts/lib/upstream_feature_census.py",
    ],
    env: &[
        "CARGO_HOME",
        "HOME",
        "WZ_ARTIFACT_ROOT",
        "WZ_ORACLE_STORE",
        "XDG_CACHE_HOME",
        "ZENOHD_SRC",
    ],
    outside: &["the location of the tree", "the pinned upstream checkout"],
};

/// The store, and the one collection of it this gate reads.
pub const STORE_REL: &str = "docs/.atomic/workspace.atomic.json";
const INVENTORY_KEY: &str = "inventory_entries";
const REASON_KEY: &str = "reason";

/// Below this, the store's shape moved.
pub const REASON_FLOOR: usize = 100;

/// The minimum of the live anchored population (the script's comment is its history).
pub const ANCHORED_FLOOR: usize = 460;

/// `anchor.__dict__.get("UPSTREAM_FILE_FLOOR", 200)`: the anchor gate defines none.
const UPSTREAM_FILE_FLOOR: usize = 200;

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")]).description(
    "R2337 (no register item) \u{2014} an atom's claim about upstream must still be TRUE",
);

/// The gate could not read its input: rc 2, not a verdict about claims.
type InputError = String;

/// The three anchored forms over `roots`: anchored, `@ REMOVED`, `@ ABSENT`.
pub fn claim_patterns(roots: &[&str]) -> (Re, Re, Re) {
    let path = format!(r"(?:{})/[\w/.-]+\.rs", roots.join("|"));
    let sep = r"(?:\s*(?://[/!]?|#!?|\*)?\s*)";
    (
        Re::new(
            &format!(r"`({path})`{sep}@\s*`([^`\n]{{1,200}})`"),
            pyre::NONE,
        ),
        Re::new(
            &format!(r"`((?:[\w.-]+/)+[\w.-]+\.rs)`{sep}@\s*REMOVED\b"),
            pyre::NONE,
        ),
        Re::new(
            &format!(r"`({path})`{sep}@\s*ABSENT\s*`([^`\n]{{1,200}})`"),
            pyre::NONE,
        ),
    )
}

/// `{atom id: reason}` of every inventory entry that carries one, from the store's JSON
/// (`Ok(None)` for a store that is missing).
pub fn store_reasons(
    store: Result<Option<&Value>, String>,
) -> Result<BTreeMap<String, String>, InputError> {
    let doc = match store {
        Ok(Some(doc)) => doc,
        Ok(None) => {
            return Err(format!(
                "{STORE_REL} is not readable as JSON ({STORE_REL} is missing)"
            ))
        }
        Err(e) => return Err(format!("{STORE_REL} is not readable as JSON ({e})")),
    };
    let Some(entries) = doc.get(INVENTORY_KEY).and_then(Value::as_object) else {
        return Err(format!(
            "{STORE_REL} has no `{INVENTORY_KEY}` object -- the store shape moved, so this run graded nothing and must not report green"
        ));
    };
    let out: BTreeMap<String, String> = entries
        .iter()
        .filter_map(|(atom, body)| {
            let reason = body.as_object()?.get(REASON_KEY)?.as_str()?;
            Some((atom.clone(), reason.to_string()))
        })
        .collect();
    if out.len() < REASON_FLOOR {
        return Err(format!(
            "{STORE_REL} yielded {} inventory reason(s), under the floor of {REASON_FLOOR}. A verdict about every atom's upstream claims, issued by a run that read almost no atoms, is not a verdict",
            out.len()
        ));
    }
    Ok(out)
}

/// Every `.rs` file of the pinned checkout, keyed by relative path, none under a `target`
/// directory.
pub fn upstream_texts(root: &Corpus, shown: &str) -> Result<Vec<(String, String)>, InputError> {
    let mut texts = Vec::new();
    for (path, entry) in root.entries_in(&["**/*.rs"]) {
        if !entry.is_blob() || !path.ends_with(".rs") || py::basename(path) == ".rs" {
            continue;
        }
        if path.split('/').any(|part| part == "target") {
            continue;
        }
        let text = root
            .text(path)
            .map_err(|e| format!("{shown}/{path} is not readable ({e})"))?
            .map(py::universal_newlines)
            .unwrap_or_default();
        texts.push((path.clone(), text));
    }
    if texts.len() < UPSTREAM_FILE_FLOOR {
        return Err(format!(
            "{shown} yielded {} Rust file(s), under the floor. A scan over a near-empty tree would call every needle absent, which is a verdict about zenoh issued by a run that never read zenoh",
            texts.len()
        ));
    }
    Ok(texts)
}

/// How many claims of each form were read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub anchored: usize,
    pub removed: usize,
    pub absent: usize,
}

impl Counts {
    fn total(&self) -> usize {
        self.anchored + self.removed + self.absent
    }
}

/// Every anchored claim graded: `(failures, counts)`.
pub fn adjudicate(
    reasons: &BTreeMap<String, String>,
    texts: &[(String, String)],
    roots: &[&str],
) -> (Vec<String>, Counts) {
    let (anchored_re, removed_re, absent_re) = claim_patterns(roots);
    let body_of = |path: &str| {
        texts
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, t)| t.as_str())
    };
    let mut failures = Vec::new();
    let mut counts = Counts::default();
    for (atom, reason) in reasons {
        for m in anchored_re.finditer(reason) {
            let (path, needle) = (m.g(1), m.g(2));
            counts.anchored += 1;
            match body_of(path) {
                None => failures.push(format!(
                    "{atom}: `{path}` @ `{needle}` -- the pin has no such file, so this claim resolves against nothing"
                )),
                Some(body) if !body.contains(needle) => failures.push(format!(
                    "{atom}: `{path}` @ `{needle}` -- the file is there and the needle is NOT in it. Either upstream dropped it (the claim needs `@ ABSENT`, or withdrawing) or the needle is wrong"
                )),
                Some(_) => {}
            }
        }
        for path in removed_re.findall(reason) {
            counts.removed += 1;
            let suffix = format!("/{path}");
            if let Some((hit, _)) = texts
                .iter()
                .find(|(p, _)| *p == path || p.ends_with(&suffix))
            {
                failures.push(format!(
                    "{atom}: `{path}` @ REMOVED -- the pin HAS it ({hit}). The sentence asserting its absence has become false"
                ));
            }
        }
        for m in absent_re.finditer(reason) {
            let (path, needle) = (m.g(1), m.g(2));
            counts.absent += 1;
            match body_of(path) {
                None => failures.push(format!(
                    "{atom}: `{path}` @ ABSENT `{needle}` -- the pin has no such file, so the claim is about nothing. Use `@ REMOVED`, which is the form for a path that is gone"
                )),
                Some(body) if body.contains(needle) => failures.push(format!(
                    "{atom}: `{path}` @ ABSENT `{needle}` -- the needle is BACK. Upstream carries it again, so a residual withdrawn because upstream dropped it is live once more"
                )),
                Some(_) => {}
            }
        }
    }
    (failures, counts)
}

/// The two verdict-side floors.
pub fn check_floors(counts: &Counts) -> Vec<String> {
    let mut out = Vec::new();
    if counts.total() == 0 {
        out.push("no anchored upstream claim in any inventory reason. This gate has no subject -- every residual states its upstream evidence in a form nothing can grade, which is the condition it was built to end".to_string());
    }
    if counts.absent == 0 {
        out.push("no `@ ABSENT` claim in any inventory reason. That is the arm this gate exists for -- the case where upstream keeps the file and drops the thing -- and with a population of zero it grades nothing. Removing the last one is removing the discriminator".to_string());
    }
    out
}

/// The live-store ratchet.
pub fn check_ratchet(counts: &Counts) -> Vec<String> {
    if counts.anchored < ANCHORED_FLOOR {
        return vec![format!(
            "{} anchored claim(s), under the floor of {ANCHORED_FLOOR}. Corrections to a reason are APPENDED, so this count only grows on its own -- a drop means a rewrite deleted anchors, and the residuals they pinned are ungraded again. Restore them; do not lower this number to match",
            counts.anchored
        )];
    }
    Vec::new()
}

fn counts(anchored: usize, removed: usize, absent: usize) -> Counts {
    Counts {
        anchored,
        removed,
        absent,
    }
}

/// The script's `--selftest`: the three forms both ways over a synthetic upstream, each floor
/// alone, the ratchet either side of its boundary.
pub fn selftest() -> Report {
    let mut report = Report::default();
    let roots = ["synthupstream"];
    let texts = vec![
        (
            "synthupstream/src/kept.rs".to_string(),
            "fn alive() { let carried = 1; }".to_string(),
        ),
        (
            "synthupstream/src/other.rs".to_string(),
            "fn unrelated() {}".to_string(),
        ),
    ];
    let live = "synthupstream/src/kept.rs";
    let gone = "synthupstream/src/deleted.rs";
    let reasons: BTreeMap<String, String> = (0..REASON_FLOOR)
        .map(|i| (format!("pad-{i}"), "no claim here".to_string()))
        .collect();
    let mut failed = 0;
    let mut case = |report: &mut Report, label: &str, reason: String, want_fail: bool| {
        let mut probe = reasons.clone();
        probe.insert("subject".to_string(), reason);
        let (bad, _) = adjudicate(&probe, &texts, &roots);
        if bad.is_empty() == want_fail {
            failed += 1;
            let wanted = if want_fail { "a failure" } else { "no failure" };
            report.out(format!(
                "  store-reasons selftest FAIL: {label} -- expected {wanted}, got {}",
                py_str_list(&bad)
            ));
        }
    };
    case(
        &mut report,
        "anchor resolves",
        format!("`{live}` @ `carried`"),
        false,
    );
    case(
        &mut report,
        "anchor needle gone",
        format!("`{live}` @ `vanished`"),
        true,
    );
    case(
        &mut report,
        "anchor path gone",
        format!("`{gone}` @ `carried`"),
        true,
    );
    case(
        &mut report,
        "removed holds",
        format!("`{gone}` @ REMOVED"),
        false,
    );
    case(
        &mut report,
        "removed but present",
        format!("`{live}` @ REMOVED"),
        true,
    );
    case(
        &mut report,
        "absent holds",
        format!("`{live}` @ ABSENT `vanished`"),
        false,
    );
    case(
        &mut report,
        "absent but present",
        format!("`{live}` @ ABSENT `carried`"),
        true,
    );
    case(
        &mut report,
        "absent on a gone path",
        format!("`{gone}` @ ABSENT `carried`"),
        true,
    );
    case(
        &mut report,
        "anchor across lines",
        format!("`{live}`\n/// @ `carried`"),
        false,
    );

    for (label, c, want) in [
        ("all forms empty", counts(0, 0, 0), 2),
        ("only ABSENT empty", counts(3, 1, 0), 1),
        ("ABSENT alone is enough", counts(0, 0, 1), 0),
        ("populated", counts(1, 1, 1), 0),
    ] {
        let got = check_floors(&c).len();
        if got != want {
            failed += 1;
            report.out(format!(
                "  store-reasons selftest FAIL: floor '{label}' raised {got} complaint(s), expected {want}"
            ));
        }
    }
    for (label, anchored, want) in [
        ("exactly on the floor", ANCHORED_FLOOR, 0),
        ("one above the floor", ANCHORED_FLOOR + 1, 0),
        ("one below the floor", ANCHORED_FLOOR - 1, 1),
        ("anchors all deleted", 0, 1),
    ] {
        let got = check_ratchet(&counts(anchored, 9, 9)).len();
        if got != want {
            failed += 1;
            report.out(format!(
                "  store-reasons selftest FAIL: ratchet '{label}' raised {got} complaint(s), expected {want}"
            ));
        }
    }
    if store_reasons(Ok(None)).is_ok() {
        failed += 1;
        report.out("  store-reasons selftest FAIL: a missing store did not raise");
    }
    if failed > 0 {
        report.out(format!("  store-reasons selftest: {failed} case(s) FAILED"));
        report.code = 1;
        return report;
    }
    report.out("  store-reasons selftest OK -- three forms driven in both directions over a synthetic upstream, each floor emptied on its own, and the anchored ratchet driven either side of its boundary");
    report
}

/// The store's reasons and the pinned checkout's Rust files.
type Inputs = (BTreeMap<String, String>, Vec<(String, String)>);

fn inputs(cx: &Context) -> Result<Inputs, InputError> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let reasons = store_reasons(corpus.json(STORE_REL).map_err(|e| e.to_string()))?;
    let pin = pinned(cx).ok().flatten().ok_or_else(|| {
            "no zenoh SOURCE checkout at the pinned version is reachable, so no claim could be adjudicated. Provision one (bash scripts/build-zenohd.sh) or point ZENOHD_SRC at a checkout of the pinned tag".to_string()
        })?;
    let root = pin
        .tree()
        .map_err(|e| format!("{} is not readable ({e})", pin.shown()))?;
    let texts = upstream_texts(&root, pin.shown())?;
    Ok((reasons, texts))
}

/// The live run.
pub fn check(cx: &Context) -> Report {
    let (reasons, texts) = match inputs(cx) {
        Ok(both) => both,
        Err(e) => {
            let mut report = Report::default();
            report.out(format!("  store-reasons: INPUT -- {e}"));
            report.code = 2;
            return report;
        }
    };
    let (failures, counts) = adjudicate(&reasons, &texts, &UPSTREAM_ROOTS);
    let mut floors = check_floors(&counts);
    floors.extend(check_ratchet(&counts));
    let mut report = Report::default();
    report.out(format!(
        "  store-reasons: {} anchored upstream claim(s) across {} inventory reason(s) -- {} anchored, {} @ REMOVED, {} @ ABSENT; graded against {} pinned file(s)",
        counts.total(),
        reasons.len(),
        counts.anchored,
        counts.removed,
        counts.absent,
        texts.len()
    ));
    for line in floors.iter().chain(&failures) {
        report.out(format!("  store-reasons: {line}"));
    }
    report.code = u8::from(!failures.is_empty() || !floors.is_empty());
    report
}

/// The gate.
pub struct StoreReasonsResolve;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &StoreReasonsResolve;

impl Gate for StoreReasonsResolve {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify store_reasons_resolve")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match CLI.parse(prog(self), argv) {
            Err(stop) => stop.into(),
            Ok(args) if args.flag("selftest") => selftest(),
            Ok(_) => check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "store_reasons_resolve");
    }

    #[test]
    fn store_reasons_resolve_selftest_drives_every_case() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report.stdout.starts_with("  store-reasons selftest OK -- "));
    }

    #[test]
    fn store_reasons_resolve_reads_only_inventory_reasons_over_the_floor() {
        let mut entries = serde_json::Map::new();
        for i in 0..REASON_FLOOR {
            entries.insert(format!("a{i}"), serde_json::json!({"reason": "r"}));
        }
        entries.insert("b".to_string(), serde_json::json!({"reason": 3}));
        let doc = serde_json::json!({"inventory_entries": entries, "changelog_entries": {"x": {"reason": "r"}}});
        assert_eq!(
            store_reasons(Ok(Some(&doc))).map(|r| r.len()),
            Ok(REASON_FLOOR)
        );
        let thin = serde_json::json!({"inventory_entries": {"a": {"reason": "r"}}});
        assert!(store_reasons(Ok(Some(&thin)))
            .unwrap_err()
            .contains("yielded 1 inventory reason(s), under the floor of 100"));
        let shapeless = serde_json::json!({"inventory": {}});
        assert!(store_reasons(Ok(Some(&shapeless)))
            .unwrap_err()
            .contains("has no `inventory_entries` object"));
    }

    #[test]
    fn store_reasons_resolve_names_the_failing_form_and_counts_each() {
        let texts = vec![("s/a.rs".to_string(), "keep".to_string())];
        let reasons: BTreeMap<String, String> = [(
            "atom".to_string(),
            "`s/a.rs` @ `gone` and `s/a.rs` @ REMOVED and `s/a.rs` @ ABSENT `keep`".to_string(),
        )]
        .into();
        let (failures, counts) = adjudicate(&reasons, &texts, &["s"]);
        assert_eq!(
            counts,
            Counts {
                anchored: 1,
                removed: 1,
                absent: 1
            }
        );
        assert_eq!(failures.len(), 3);
        assert!(failures[1].starts_with("atom: `s/a.rs` @ REMOVED -- the pin HAS it (s/a.rs)."));
    }
}
