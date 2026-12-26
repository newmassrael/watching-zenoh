// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-decline-read`: the decline vocabulary of `run-ci.sh` (`--audit`), and the reading of a
//! lane's own output on the pass path that it keeps true.
//!
//! `scripts/run-ci.sh` runs this gate (`--audit`) as `scripts/wz-verify.sh lane_decline_read`, in
//! place of its script's pure modes. `--read` reads a run's log as the run writes it, so it stays
//! with the script, and so does the script's selftest, whose arms run `scripts/run-ci.sh`.
//!
//! The port of `scripts/lib/lane_decline_read.py`, whose docstring states the four classes, why
//! the reading is a slice of the run's own log, and what the audit pins. `--audit` is that
//! script's, byte for byte, on a tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. `--read` is not ported. It reads a run's log off the disk while the run writes it, waiting
//!    up to `--wait` seconds for the lane's verdict line, and a gate of this registry reads only
//!    the tree it is handed. Its argparse is the script's (`--read needs --log and --lane`); past that
//!    it ends with `lane-decline-read: --read is the script's: it reads a run's log as the run
//!    writes it, and this port reads only the tree` on stderr, exit 2. The classification and the
//!    slice it would print (`classify`, `find_slice`) are ported and tested here.
//! 2. `--selftest` runs the script's classification, slice and audit arms. Its two end-to-end
//!    arms run `bash scripts/run-ci.sh --layer Qz` and a mutated copy of it, which is a driver's
//!    work; they are left to the script, and the OK line says so: `... 4 audit mutations; the
//!    run-ci.sh arms are the script's)` in place of the script's account of them. The slice arm
//!    reads its fixtures as text, not from files it writes and waits on.
//! 3. `--root` is accepted and not read: the tree is the one the gate is handed.
//! 4. A `run-ci.sh` that is missing or not UTF-8 ends the script with a traceback; here it ends
//!    with `lane-decline-read: FAIL -- <why>` on stderr, exit 1.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &[],
};

/// `run_layer`'s own lines: `[2026-09-02T08:18:17+0900] INFO  ...`.
static FRAMING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\[\d{4}-\d{2}-\d{2}T[\d:+\-]+\]\s+(?:INFO|ERROR|WARN)\b",
        pyre::NONE,
    )
});
/// The block `run_layer` prints after a lane returns and before its verdict: the rows of the tests
/// the lane's legs ran and the line that closes them (`test_legs.py`, `RAN` and `CLOSED`). The
/// runner prints it for every lane that passes, one that ran no test included, so it is no
/// evidence of the lane's.
static TEST_SETS_BLOCK: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(?:test-sets ran|test-sets closed): ", pyre::NONE));
/// What a lane's leg ledger says of each leg as it begins and as it ends (`leg_words.py`,
/// `LEG_WORDS`). It says so of a leg that declined too, so it is no evidence of work; nor is the
/// heading a ledger at a width sets over what a leg wrote (`LEG_WROTE`).
static LEG_LINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^runci legs (?:began|passed|failed|declined|skipped): ",
        pyre::NONE,
    )
});
static LEG_WROTE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"  (\S+) leg (\S+) wrote:$", pyre::NONE));
/// The decline vocabulary: the one token `run-ci.sh` writes.
static DECLINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bSKIP\b", pyre::NONE));
/// libtest's summary, `--quiet` included: its passed and its failed tests, each of them selected
/// and executed. A lane that quotes the tail of each failed run of a test held alone prints only
/// summaries of `0 passed; 1 failed`, and those are tests.
static LIBTEST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*test result: (?:ok|FAILED)\.\s+(\d+)\s+passed;\s+(\d+)\s+failed\b",
        pyre::NONE,
    )
});
static FAMILY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(_[a-z0-9_]*unavailable)\(\)\s*\{\s*$", pyre::NONE));
static ECHO: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*echo\s+"(.*)"\s*(?:>&2)?\s*$"#, pyre::NONE));
static CLOSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}\s*$", pyre::NONE));
static FI: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*fi\s*$", pyre::NONE));

/// The classes a `_runci_skip` decline names first. What the tree can make has none: it is a
/// test fixture the lane asks for. Held here and read off the helper's `case` line both.
const DECLINE_CLASSES: [&str; 3] = ["environment", "not-asked", "legs"];
static SKIP_HELPER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^_runci_skip\(\)\s*\{\s*$", pyre::NONE));
static SKIP_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![\w-])_runci_skip(?!\(\))(?:[ \t]+(\S+))?", pyre::NONE));
static CLASS_CASE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*([a-z][a-z-]*(?:\s*\|\s*[a-z][a-z-]*)*)\)\s*;;\s*$",
        pyre::NONE,
    )
});

fn header_of(lane: &str) -> String {
    format!("──── Layer {lane} ────")
}

fn verdict_of(lane: &str) -> String {
    format!("Layer {lane} pass (")
}

/// The classes whose evidence says the lane's pass is not evidence of work.
const FINDINGS: [&str; 3] = ["ZEROTEST", "DECLINED", "SILENT"];
const CLASSES: [&str; 4] = ["ZEROTEST", "DECLINED", "SILENT", "WORKED"];

/// The lane's own lines: the runner's framing and test-sets block and the ledger's word of each leg
/// and its headings removed, blank lines dropped.
fn lane_lines(slice_text: &str) -> Vec<&str> {
    py::splitlines(slice_text)
        .into_iter()
        .filter(|line| {
            FRAMING.match_(line).is_none()
                && TEST_SETS_BLOCK.match_(line).is_none()
                && LEG_LINE.match_(line).is_none()
                && LEG_WROTE.match_(line).is_none()
                && !py::strip(line).is_empty()
        })
        .collect()
}

/// `(verdict, detail)`: total over the four classes, no residue.
fn classify(slice_text: &str) -> (&'static str, String) {
    let lines = lane_lines(slice_text);
    let declines = lines.iter().filter(|l| DECLINE.is_match(l)).count();
    let work = lines.len() - declines;
    let summaries: Vec<u64> = lines
        .iter()
        .filter_map(|l| {
            LIBTEST.match_(l).map(|m| {
                let count = |group: usize| m.g(group).parse::<u64>().unwrap_or(u64::MAX);
                count(1).saturating_add(count(2))
            })
        })
        .collect();
    let executed: u64 = summaries.iter().fold(0u64, |a, b| a.saturating_add(*b));
    if !summaries.is_empty() && executed == 0 {
        return (
            "ZEROTEST",
            format!(
                "{} libtest summary/summaries, 0 test(s) executed in total -- the filter or the \
                 --features set selected nothing",
                summaries.len()
            ),
        );
    }
    if work > 0 {
        return (
            "WORKED",
            format!("{work} work line(s), {declines} decline(s)"),
        );
    }
    if declines > 0 {
        return (
            "DECLINED",
            format!("{declines} decline(s) and no work line -- the lane ran nothing"),
        );
    }
    (
        "SILENT",
        "no output at all -- the lane left no evidence it ran".to_string(),
    )
}

/// The lane's own lines out of a whole run log, or None if not complete yet; both boundaries
/// are `run_layer`'s own framed lines.
fn find_slice(text: &str, lane: &str) -> Option<String> {
    let header = header_of(lane);
    let verdict = verdict_of(lane);
    let lines: Vec<&str> = text.split('\n').collect();
    let (mut h, mut v): (Option<usize>, Option<usize>) = (None, None);
    for (i, line) in lines.iter().enumerate() {
        if FRAMING.match_(line).is_none() {
            continue;
        }
        if line.contains(&header) {
            (h, v) = (Some(i), None);
        } else if v.is_none() && h.is_some() && line.contains(&verdict) {
            v = Some(i);
        }
    }
    match (h, v) {
        (Some(h), Some(v)) if v > h => Some(format!("{}\n", lines[h + 1..v].join("\n"))),
        _ => None,
    }
}

/// `helper -> its body lines`, derived from the file.
fn helper_bodies(runci: &str) -> BTreeMap<String, Vec<&str>> {
    let lines: Vec<&str> = runci.split('\n').collect();
    let mut found = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = FAMILY.match_(line) else {
            continue;
        };
        let body = lines[i + 1..]
            .iter()
            .take_while(|l| CLOSE.match_(l).is_none())
            .copied()
            .collect();
        found.insert(m.g(1).to_string(), body);
    }
    found
}

/// The class words `_runci_skip` accepts, read off its body's `case` line; None when it has none.
fn skip_classes(runci: &str) -> Option<Vec<String>> {
    let lines: Vec<&str> = runci.split('\n').collect();
    let i = lines.iter().position(|l| SKIP_HELPER.match_(l).is_some())?;
    for body in &lines[i + 1..] {
        if CLOSE.match_(body).is_some() {
            break;
        }
        if let Some(m) = CLASS_CASE.match_(body) {
            return Some(m.g(1).split('|').map(|w| w.trim().to_string()).collect());
        }
    }
    None
}

/// `(line, the word after _runci_skip)` for every call outside a comment.
fn skip_calls(runci: &str) -> Vec<(usize, String)> {
    let mut calls = Vec::new();
    for (n, line) in runci.split('\n').enumerate() {
        if line.trim_start().starts_with('#') || SKIP_HELPER.match_(line).is_some() {
            continue;
        }
        for m in SKIP_CALL.finditer(line) {
            calls.push((n + 1, m.get(1).unwrap_or("").to_string()));
        }
    }
    calls
}

/// Every decline carries one of the classes, and the helper accepts exactly those.
fn class_findings(runci: &str) -> Vec<String> {
    let Some(mut accepted) = skip_classes(runci) else {
        return vec![
            "`_runci_skip` states no classes (no `case` line of class words in its body), so \
             a decline would carry none"
                .to_string(),
        ];
    };
    let mut bad = Vec::new();
    let mut classes: Vec<String> = DECLINE_CLASSES.iter().map(|c| c.to_string()).collect();
    accepted.sort();
    classes.sort();
    if accepted != classes {
        bad.push(format!(
            "`_runci_skip` accepts {}, and the decline classes are {}",
            py_str_list(&accepted),
            py_str_list(&classes)
        ));
    }
    for (n, word) in skip_calls(runci) {
        if !DECLINE_CLASSES.contains(&word.as_str()) {
            let shown = if word.is_empty() {
                "nothing"
            } else {
                word.as_str()
            };
            bad.push(format!(
                "line {n}: a decline without a class ({shown} where environment, not-asked or \
                 legs goes); what the tree can make is a fixture, not a decline"
            ));
        }
    }
    bad
}

/// Findings; empty means the vocabulary still matches what `run-ci.sh` says.
fn audit(runci_text: &str) -> Vec<String> {
    let fam = helper_bodies(runci_text);
    if fam.is_empty() {
        let mut bad = vec![
            "no `_*_unavailable` helper found in run-ci.sh -- the decline vocabulary has lost \
             its subject, which is not a pass"
                .to_string(),
        ];
        bad.extend(class_findings(runci_text));
        return bad;
    }
    let echoed = |lines: &[&str]| -> Vec<String> {
        lines
            .iter()
            .filter_map(|l| ECHO.match_(l).map(|m| m.g(1).to_string()))
            .collect()
    };
    let mut bad = Vec::new();
    for (name, body) in &fam {
        let Some(cut) = body.iter().position(|l| FI.match_(l).is_some()) else {
            bad.push(format!(
                "{name}: no `fi` -- cannot tell its REQUIRE arm from its decline arm"
            ));
            continue;
        };
        let require_arm = echoed(&body[..cut]);
        let decline_arm = echoed(&body[cut + 1..]);
        if decline_arm.is_empty() {
            bad.push(format!(
                "{name}: its decline arm prints nothing, so a decline leaves no evidence"
            ));
        }
        for msg in &decline_arm {
            if !DECLINE.is_match(msg) {
                bad.push(format!(
                    "{name}: decline line is not in the decline vocabulary: {}",
                    py_str(msg)
                ));
            }
        }
        for msg in &require_arm {
            if DECLINE.is_match(msg) {
                bad.push(format!(
                    "{name}: its REQUIRE (FAIL) line reads as a DECLINE: {}",
                    py_str(msg)
                ));
            }
        }
    }
    bad.extend(class_findings(runci_text));
    bad
}

/// The fixture cases: name, text, the class it must read as, and why.
const CASES: &[(&str, &str, &str, &str)] = &[
    (
        "declined",
        "  Qz SKIP (Zephyr venv absent: /nope)\n",
        "DECLINED",
        "N57's own shape: one SKIP line and nothing else",
    ),
    (
        "worked",
        "  gate: OK (3 things)\n",
        "WORKED",
        "a lane that printed work must stay WORKED",
    ),
    (
        "worked_with_skip",
        "  G.6 t SKIP (no toolchain)\n  G.1 built ok\n",
        "WORKED",
        "one skipped leg among work is NOT a declined lane",
    ),
    (
        "zerotest",
        "test result: ok. 0 passed; 0 failed; 0 ignored\n",
        "ZEROTEST",
        "N42's shape: summaries present, 0 executed in total",
    ),
    (
        "zerotest_amid_work",
        "   Compiling wz-session-core\ntest result: ok. 0 passed; 0 failed; 2 ignored\n",
        "ZEROTEST",
        "ZEROTEST outranks WORKED -- work lines do not hide it",
    ),
    (
        "failed_tests_ran",
        "test result: FAILED. 0 passed; 1 failed; 0 ignored\ntest result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 125 filtered out\n",
        "WORKED",
        "a test that failed was executed: summaries of failures alone are work",
    ),
    (
        "tests_ran",
        "test result: ok. 0 passed; 0 failed; 0 ignored\ntest result: ok. 12 passed; 0 failed; 0 ignored\n",
        "WORKED",
        "a real test run is WORKED even with 0-test targets among it",
    ),
    (
        "silent",
        "\n   \n",
        "SILENT",
        "a lane that printed nothing left no evidence either",
    ),
    (
        "framing_only",
        "[2026-09-02T08:18:17+0900] INFO  Layer X pass (0s)\n",
        "SILENT",
        "the runner's own lines are not the lane's evidence",
    ),
    (
        "declined_with_test_sets",
        "  Qz SKIP (Zephyr venv absent: /nope)\ntest-sets closed: Qz 0 e3b0c44298fc\n",
        "DECLINED",
        "the runner's block of a lane's test rows is not the lane's work",
    ),
    (
        "test_sets_only",
        "test-sets ran: X X a|p|src/lib.rs|m::t\ntest-sets closed: X 1 0123456789ab\n",
        "SILENT",
        "a lane with nothing but the runner's test-sets block printed nothing",
    ),
    (
        "declined_with_legs",
        "runci legs began: Qz a\n  Qz SKIP (Zephyr venv absent: /nope)\nrunci legs declined: Qz a\n",
        "DECLINED",
        "the ledger's word of a leg that declined is not the lane's work",
    ),
    (
        "declined_under_a_heading",
        "  Qz leg a wrote:\n  Qz SKIP (Zephyr venv absent: /nope)\n",
        "DECLINED",
        "the heading over what a leg wrote is not the lane's work",
    ),
    (
        "worked_under_a_heading",
        "  Qz leg a wrote:\n  gate: OK (3 things)\n",
        "WORKED",
        "what stands under a heading is the lane's",
    ),
];

fn selftest_classify() -> Vec<String> {
    let mut bad = Vec::new();
    for (name, text, want, reason) in CASES {
        let (got, _) = classify(text);
        if got != *want {
            bad.push(format!(
                "classify[{name}]: want {want}, got {got} ({reason})"
            ));
        }
    }
    let produced: Vec<&str> = CASES
        .iter()
        .map(|(_, text, _, _)| classify(text).0)
        .collect();
    for class in CLASSES {
        if !produced.contains(&class) {
            bad.push(format!(
                "no fixture reaches the {class} class -- it is never exercised"
            ));
        }
    }
    let unasserted: Vec<String> = CLASSES
        .iter()
        .filter(|c| !FINDINGS.contains(c))
        .map(|c| c.to_string())
        .collect();
    if unasserted != ["WORKED"] {
        bad.push(format!(
            "the only class that is not a finding must be WORKED; a second un-asserted class is \
             the escape hatch item 615 closed: {}",
            py_str_list(&unasserted)
        ));
    }
    bad
}

/// The slice of `lane` in `log` (a run log's text named `path`), or the script's
/// `ReadError` once its wait is over.
fn slice_or_refusal(log: &str, path: &str, lane: &str, wait_s: &str) -> Result<String, String> {
    find_slice(log, lane).ok_or_else(|| {
        let missing = if log.contains(&header_of(lane)) {
            "verdict"
        } else {
            "header"
        };
        format!(
            "lane {lane}: the {missing} line never reached {path} within {wait_s}s -- the \
             decline reading could not be performed, which is not the same as a lane that worked"
        )
    })
}

const RUN_LOG: &str = "[2026-01-01T00:00:00+0900] INFO  ──── Layer Qz ────\n\
\x20 Qz SKIP (venv absent)\n\
[2026-01-01T00:00:01+0900] INFO  Layer Qz pass (0s)\n\
[2026-01-01T00:00:01+0900] INFO  ──── Layer G ────\n\
\x20 G built\n\
[2026-01-01T00:00:02+0900] INFO  Layer G pass (1s)\n";

const COLLIDE_LOG: &str = "[2026-01-01T00:00:00+0900] INFO  ──── Layer B2 ────\n\
Layer B2 pass (committed out/** == regenerated, no absolute path)\n\
[2026-01-01T00:00:01+0900] INFO  Layer B2 pass (2s)\n";

fn selftest_slice() -> Vec<String> {
    let mut bad = Vec::new();
    for (lane, want) in [("Qz", "DECLINED"), ("G", "WORKED")] {
        let got = match slice_or_refusal(RUN_LOG, "run.log", lane, "1.0") {
            Ok(slice) => classify(&slice).0,
            Err(e) => return vec![e],
        };
        if got != want {
            bad.push(format!("slice[{lane}]: want {want}, got {got}"));
        }
    }
    match slice_or_refusal(COLLIDE_LOG, "collide.log", "B2", "1.0") {
        Ok(slice) if classify(&slice).0 == "WORKED" => {}
        Ok(slice) => bad.push(format!(
            "slice[B2 collision]: want WORKED, got {} -- a lane whose own evidence line contains \
             the verdict sentence must not read as SILENT",
            classify(&slice).0
        )),
        Err(e) => return vec![e],
    }
    if slice_or_refusal(RUN_LOG, "run.log", "Nope", "0.05").is_ok() {
        bad.push("a missing lane returned a slice instead of refusing".to_string());
    }
    bad
}

/// The audit's mutations: a label, the mutated text, and the finding it must produce.
fn mutations(runci: &str) -> Vec<(&'static str, String, &'static str)> {
    let once = |from: &str, to: &str| runci.replacen(from, to, 1);
    vec![
        (
            "renamed decline token",
            once(r#"echo "  Qz SKIP ($1)""#, r#"echo "  Qz SKIPPED ($1)""#),
            "decline line is not in the decline vocabulary",
        ),
        (
            "FAIL line drifts into the vocabulary",
            once(
                r#"echo "  Qz FAIL — required (WZ_QZ_REQUIRE set) but $1" >&2"#,
                r#"echo "  Qz FAIL — SKIP required (WZ_QZ_REQUIRE set) but $1" >&2"#,
            ),
            "reads as a DECLINE",
        ),
        (
            "decline arm prints nothing",
            once(r#"echo "  Qz SKIP ($1)""#, ": # nothing"),
            "prints nothing",
        ),
        (
            "family removed",
            Re::new(r"^_[a-z0-9_]*unavailable\(\)", pyre::M).sub_str(runci, "_gone()"),
            "lost its subject",
        ),
        (
            "a decline without a class",
            once(r#"_runci_skip environment ""#, r#"_runci_skip ""#),
            "a decline without a class (\"",
        ),
        (
            "a decline of the tree's own making",
            once(
                r#"_runci_skip environment ""#,
                r#"_runci_skip unprovisioned ""#,
            ),
            "a decline without a class (unprovisioned",
        ),
        (
            "the helper drops a class",
            once(
                "environment | not-asked | legs) ;;",
                "environment | not-asked) ;;",
            ),
            "`_runci_skip` accepts",
        ),
    ]
}

fn selftest_audit(runci: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let live = audit(runci);
    if !live.is_empty() {
        bad.push(format!(
            "audit is RED on the real run-ci.sh: {}",
            py_str_list(&live)
        ));
    }
    for (label, text, needle) in mutations(runci) {
        if text == runci {
            bad.push(format!(
                "mutation {} changed nothing -- it is not a probe",
                py_str(label)
            ));
            continue;
        }
        let found = audit(&text);
        if !found.iter().any(|f| f.contains(needle)) {
            bad.push(format!(
                "mutation {} did not go RED (findings={})",
                py_str(label),
                py_str_list(&found)
            ));
        }
    }
    bad
}

const RUNCI: &str = "scripts/run-ci.sh";

fn runci_text(corpus: &Corpus) -> Result<&str, String> {
    match corpus.text(RUNCI) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!("{RUNCI} is not a file of the tree")),
        Err(e) => Err(e.to_string()),
    }
}

fn selftest(runci: &str) -> Report {
    let mut bad = selftest_classify();
    bad.extend(selftest_slice());
    bad.extend(selftest_audit(runci));
    let mut report = Report::default();
    if !bad.is_empty() {
        report.code = 1;
        report.err("  lane decline read SELFTEST FAIL:");
        for b in bad {
            report.err(format!("    - {b}"));
        }
        return report;
    }
    report.out(format!(
        "  lane decline read: selftest OK ({} classification fixture(s) over {} classes, {} of \
         them findings, slice + collision + refusal, {} audit mutations; the run-ci.sh arms are \
         the script's)",
        CASES.len(),
        CLASSES.len(),
        FINDINGS.len(),
        mutations(runci).len()
    ));
    report
}

fn check(runci: &str) -> Report {
    let found = audit(runci);
    let mut report = Report::default();
    if !found.is_empty() {
        report.code = 1;
        report.err("  lane decline vocabulary FAIL:");
        for f in found {
            report.err(format!("    - {f}"));
        }
        return report;
    }
    report.out(format!(
        "  lane decline vocabulary: OK ({} decline helper(s), {} classed decline(s), pinned \
         both ways)",
        helper_bodies(runci).len(),
        skip_calls(runci).len()
    ));
    report
}

fn with_runci(cx: &Context, then: impl FnOnce(&str) -> Report) -> Report {
    let text = match cx.corpus() {
        Ok(corpus) => runci_text(corpus),
        Err(e) => Err(e.to_string()),
    };
    match text {
        Ok(text) => then(text),
        Err(e) => Report::refused(format!("lane-decline-read: FAIL -- {e}")),
    }
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--read"], "read").help("classify one lane from a run log"),
    Arg::flag(&["--audit"], "audit").help("pin the decline vocabulary"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::value(&["--log"], "log"),
    Arg::value(&["--lane"], "lane"),
    Arg::value(&["--wait"], "wait").float().default("10.0"),
    Arg::value(&["--root"], "root"),
])
.description("read a lane's own output on the pass path")
.groups(&[Group {
    dests: &["read", "audit", "selftest"],
    required: true,
}]);

/// The gate.
pub struct LaneDeclineRead;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneDeclineRead;

impl Gate for LaneDeclineRead {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/lane_decline_read.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--audit"]
    }

    fn check(&self, cx: &Context) -> Report {
        with_runci(cx, check)
    }

    fn selftest(&self, cx: &Context) -> Report {
        with_runci(cx, selftest)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("audit") {
            return self.check(cx);
        }
        if args.value("log").is_none() || args.value("lane").is_none_or(str::is_empty) {
            return CLI.error(prog, "--read needs --log and --lane").into();
        }
        let mut report = Report {
            code: 2,
            ..Report::default()
        };
        report.err(
            "lane-decline-read: --read is the script's: it reads a run's log as the run writes it, \
             and this port reads only the tree",
        );
        report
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
        assert_eq!(super::GATE.name(), "lane_decline_read");
    }

    /// A `run-ci.sh` holding the two helper shapes the tree has.
    const RUNCI_FIXTURE: &str = r#"#!/usr/bin/env bash
_bc_unavailable() {
    if [[ -n "${WZ_BC_REQUIRE:-}" ]]; then
        echo "Layer Bc FAIL — required (WZ_BC_REQUIRE set) but $1 (provisioning regression)" >&2
        return 1
    fi
    echo "Layer Bc SKIP ($1)"
    return 0
}

_qz_unavailable() {
    if [[ -n "${WZ_QZ_REQUIRE:-}" ]]; then
        echo "  Qz FAIL — required (WZ_QZ_REQUIRE set) but $1" >&2
        return 1
    fi
    echo "  Qz SKIP ($1)"
    return 0
}

_runci_skip() {
    case "${1:-}" in
        environment | not-asked | legs) ;;
        *)
            echo "  FAIL: a decline without a class (environment, not-asked or legs): $*" >&2
            return 1
            ;;
    esac
    shift
    printf '%s\n' "$*"
}

layer_x() {
    # _runci_skip in a comment is not a decline
    _runci_skip environment "Layer X SKIP (no tool)"
}
"#;

    #[test]
    fn lane_decline_read_classifies_every_case() {
        assert_eq!(selftest_classify(), Vec::<String>::new());
        for (name, text, want, _) in CASES {
            assert_eq!(classify(text).0, *want, "{name}");
        }
    }

    #[test]
    fn lane_decline_read_slices_on_framed_lines_only() {
        assert_eq!(selftest_slice(), Vec::<String>::new());
        assert_eq!(
            find_slice(RUN_LOG, "Qz").as_deref(),
            Some("  Qz SKIP (venv absent)\n")
        );
        assert_eq!(
            slice_or_refusal(RUN_LOG, "run.log", "Nope", "0.05"),
            Err(
                "lane Nope: the header line never reached run.log within 0.05s -- the decline \
                 reading could not be performed, which is not the same as a lane that worked"
                    .to_string()
            )
        );
    }

    #[test]
    fn lane_decline_read_audit_goes_red_under_every_mutation() {
        assert_eq!(selftest_audit(RUNCI_FIXTURE), Vec::<String>::new());
        let report = check(RUNCI_FIXTURE);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "  lane decline vocabulary: OK (2 decline helper(s), 1 classed decline(s), pinned \
             both ways)\n"
        );
    }

    #[test]
    fn lane_decline_read_audit_refuses_a_decline_without_a_class() {
        let ours = RUNCI_FIXTURE.replacen("skip environment \"", "skip unprovisioned \"", 1);
        assert_eq!(
            audit(&ours),
            vec![
                "line 34: a decline without a class (unprovisioned where environment, \
                 not-asked or legs goes); what the tree can make is a fixture, not a decline"
            ]
        );
        let bare = RUNCI_FIXTURE.replacen("skip environment \"", "skip \"", 1);
        assert_eq!(
            audit(&bare),
            vec![
                "line 34: a decline without a class (\"Layer where environment, \
                 not-asked or legs goes); what the tree can make is a fixture, not a decline"
            ]
        );
        let narrowed = RUNCI_FIXTURE.replacen("not-asked | legs) ;;", "not-asked) ;;", 1);
        assert_eq!(
            audit(&narrowed),
            vec![
                "`_runci_skip` accepts ['environment', 'not-asked'], and the decline classes \
                 are ['environment', 'legs', 'not-asked']"
            ]
        );
        let unstated = RUNCI_FIXTURE.replacen("environment | not-asked | legs) ;;", "", 1);
        assert_eq!(
            audit(&unstated),
            vec![
                "`_runci_skip` states no classes (no `case` line of class words in its \
                 body), so a decline would carry none"
            ]
        );
    }

    #[test]
    fn lane_decline_read_audit_names_each_defect() {
        let drift =
            RUNCI_FIXTURE.replacen(r#"echo "  Qz SKIP ($1)""#, r#"echo "  Qz ran ($1)""#, 1);
        let report = check(&drift);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "  lane decline vocabulary FAIL:\n    - _qz_unavailable: decline line is not in the \
             decline vocabulary: '  Qz ran ($1)'\n"
        );
        let no_fi = RUNCI_FIXTURE.replacen("    fi\n    echo \"Layer Bc", "    echo \"Layer Bc", 1);
        assert_eq!(
            audit(&no_fi),
            vec!["_bc_unavailable: no `fi` -- cannot tell its REQUIRE arm from its decline arm"]
        );
    }

    #[test]
    fn lane_decline_read_selftest_says_ok() {
        let report = selftest(RUNCI_FIXTURE);
        assert_eq!(report.code, 0, "{}", report.stderr);
    }

    #[test]
    fn lane_decline_read_mirrors_its_argparse() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let run = |args: &[&str]| {
            let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            GATE.main(&cx, &argv)
        };
        let usage =
            "usage: lane_decline_read.py [-h] (--read | --audit | --selftest) [--log LOG]\n\
                     \x20                           [--lane LANE] [--wait WAIT] [--root ROOT]\n";
        let none = run(&[]);
        assert_eq!(none.code, 2);
        assert_eq!(
            none.stderr,
            format!(
                "{usage}lane_decline_read.py: error: one of the arguments --read --audit \
                 --selftest is required\n"
            )
        );
        let read = run(&["--read", "--log", "x.log"]);
        assert_eq!(
            read.stderr,
            format!("{usage}lane_decline_read.py: error: --read needs --log and --lane\n")
        );
        let wait = run(&["--read", "--wait", "soon"]);
        assert_eq!(
            wait.stderr,
            format!(
                "{usage}lane_decline_read.py: error: argument --wait: invalid float value: \
                 'soon'\n"
            )
        );
        let both = run(&["--audit", "--selftest"]);
        assert!(both
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --audit\n"));
    }
}
