// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hook-gate-boundary`: every gate section of `.githooks/pre-push` owns its own refusals,
//! names itself in their messages and declares the surface its verdict reads.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! hook_gate_boundary_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every gate section of `.githooks/pre-push` owns its own refusals, names itself in their messages
//! and declares the surface its verdict reads. Sections are cut at the hook's own `# ─── ` headers,
//! and a section is a gate when its header opens `gate <N>`: each gate section must hold at least
//! one `exit 1`, each refusal must name the gate it belongs to, and each must carry a `# grades:`
//! line from the surface vocabulary that agrees with what its code reads.
//!
//! The vocabulary is three surfaces, derived from what each gate's verdict reads. A commit hook's
//! four values could not cover the previous-run gate (deleted on 2026-12-05), which read the
//! previous hosted run and no file at all.
//!
//! - `pushed-range`: the verdict reads the commits being pushed. Gate 0 hands
//!   `"$nda_base..$local_sha"` to a scan that runs `git diff -U0` and `git log --format=%B` on it;
//!   gate 0c walks `push_shas` into `git log`; gate 1 hands `"${sha}:"` to the schema gate, which
//!   resolves it with `git show`.
//! - `worktree`: the verdict runs a command that can only read the checkout: cargo, run-ci.sh, a
//!   `scripts/` program, mnemosyne-cli.
//! - `not-a-file`: the verdict reads no file surface. Gate 0p reads the clone's own git config
//!   (`wz.land-integrator`) and the ref a push names.
//!
//! The surface is where the verdict's input comes from, not where the population came from: a gate
//! that picks its crates out of a pushed range and then runs `cargo test` on the files on disk is
//! `worktree`. Each class is falsified against the section's code: `pushed-range` with no
//! range-content read, `worktree` with no checkout-running command, and `not-a-file` with either,
//! are refused. An undeclared gate is red.
//!
//! # Differences from the script
//!

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".githooks/pre-push"],
    env: &[],
    outside: &[],
};

const HOOK: &str = ".githooks/pre-push";

static SECTION_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^# ─── (?P<h>[^\n]*)$", pyre::M));
static GATE_RE: LazyLock<Re> = LazyLock::new(|| Re::new(GATE_PATTERN, pyre::NONE));
const GATE_PATTERN: &str = r"^gate (?P<n>\d+[a-z0-9]*)\b";
static EXIT1_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bexit\s+1\b", pyre::NONE));
static COMMENT_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#", pyre::NONE));
static CODE_SKIP_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(#|echo\b|printf\b)", pyre::NONE));

const REFUSE_FN: &str = "_prepush_refuse";
const SETTLE_FN: &str = "_prepush_settle";
const CMD_START: &str = r"(?:^\s*|[;&|]\s*|\bthen\s+|\belse\s+|\bdo\s+)";
static RECORD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"{CMD_START}{}(?=\s|;|$)", pyre::escape(REFUSE_FN)),
        pyre::NONE,
    )
});
static SETTLE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"{CMD_START}{}(?=\s|;|$)", pyre::escape(SETTLE_FN)),
        pyre::NONE,
    )
});

static STDERR_ECHO_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(echo|printf)\b.*>&2\s*$", pyre::NONE));
static MARK_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\[gate (?P<n>\d+[a-z0-9]*)\]", pyre::NONE));

const SURFACES: [&str; 3] = ["pushed-range", "worktree", "not-a-file"];
static GRADES_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^#\s*grades:\s*(?P<surface>[a-z-]+)\b", pyre::M));

static RANGE_CONTENT: LazyLock<Vec<Re>> = LazyLock::new(|| {
    [
        r"\$\{?sha\}?:",
        r"\bpush_shas\b",
        r#""\$\w+\.\.\$\w+""#,
        r"\$\{?\w*base\}?\.\.\$",
        // The two ends of the range as two arguments.
        r#""\$\{?\w*base\}?"\s+"\$\{?\w*sha\}?""#,
    ]
    .iter()
    .map(|p| Re::new(p, pyre::NONE))
    .collect()
});
static WORKTREE_CMD: LazyLock<Vec<Re>> = LazyLock::new(|| {
    [
        r"cargo\s+(test|build|check|clippy|fmt)",
        r"run-ci\.sh",
        r"(python3|bash)\s+(-\S+\s+)*scripts/",
        r"mnemosyne-cli",
        r"--show-toplevel",
    ]
    .iter()
    .map(|p| Re::new(p, pyre::NONE))
    .collect()
});

/// A code line that refuses: it exits 1 or records a refusal.
fn is_refusal(line: &str) -> bool {
    EXIT1_RE.is_match(line) || RECORD_RE.is_match(line)
}

/// `(header, body)` for every section, the preamble first.
fn sections(text: &str) -> Vec<(String, &str)> {
    let hits: Vec<(usize, String)> = SECTION_RE
        .finditer(text)
        .iter()
        .map(|m| (m.start(), m.g(1).to_string()))
        .collect();
    if hits.is_empty() {
        return Vec::new();
    }
    let mut out = vec![("<preamble>".to_string(), &text[..hits[0].0])];
    for (i, (pos, h)) in hits.iter().enumerate() {
        let end = hits.get(i + 1).map_or(text.len(), |next| next.0);
        out.push((h.clone(), &text[*pos..end]));
    }
    out
}

/// The section's code: no blank lines, no comments, no `echo`/`printf` payloads.
fn code_of(body: &str) -> String {
    py::splitlines(body)
        .into_iter()
        .filter(|ln| !py::strip(ln).is_empty() && CODE_SKIP_RE.match_(ln).is_none())
        .collect::<Vec<_>>()
        .join("\n")
}

fn refusals(body: &str) -> usize {
    py::splitlines(&code_of(body))
        .into_iter()
        .filter(|ln| is_refusal(ln))
        .count()
}

/// Line numbers (1-based) of the code lines `pattern` finds.
fn calls(text: &str, pattern: &Re) -> Vec<usize> {
    py::splitlines(text)
        .into_iter()
        .enumerate()
        .filter(|(_, ln)| COMMENT_RE.match_(ln).is_none() && pattern.is_match(ln))
        .map(|(i, _)| i + 1)
        .collect()
}

/// One entry per refusal: the stderr lines printed directly above it.
fn refusal_messages(body: &str) -> Vec<String> {
    let lines = py::splitlines(body);
    let mut out = Vec::new();
    for (i, ln) in lines.iter().enumerate() {
        if COMMENT_RE.match_(ln).is_some() || py::strip(ln).is_empty() || !is_refusal(ln) {
            continue;
        }
        let mut j = i;
        while j > 0 && STDERR_ECHO_RE.match_(lines[j - 1]).is_some() {
            j -= 1;
        }
        out.push(lines[j..i].join("\n"));
    }
    out
}

fn declared(body: &str) -> Option<String> {
    GRADES_RE.search(body).map(|m| m.g(1).to_string())
}

/// `(reads the pushed range, runs a checkout command)` for one section.
fn inputs(body: &str) -> (bool, bool) {
    let code = code_of(body);
    (
        RANGE_CONTENT.iter().any(|p| p.is_match(&code)),
        WORKTREE_CMD.iter().any(|p| p.is_match(&code)),
    )
}

/// The first `n` characters of `s`.
fn head(s: &str, n: usize) -> &str {
    s.char_indices().nth(n).map_or(s, |(at, _)| &s[..at])
}

/// The verdict over a hook's text and the lines it prints.
pub fn check(hook_text: &str) -> (bool, Vec<String>) {
    let mut lines: Vec<String> = Vec::new();
    let mut ok = true;
    let secs = sections(hook_text);
    let gates: Vec<&(String, &str)> = secs
        .iter()
        .filter(|(h, _)| GATE_RE.match_(h).is_some())
        .collect();
    if gates.is_empty() {
        return (
            false,
            vec!["hook-gate-boundary FAIL: no `# ─── gate <N>` section was found. That is the header scan having stopped scanning, not the hook having no gates -- a population of zero is not a pass.".to_string()],
        );
    }
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (h, _) in &gates {
        let gid = GATE_RE
            .match_(h)
            .map(|m| m.g(1).to_string())
            .unwrap_or_default();
        *seen.entry(gid).or_default() += 1;
    }
    for (gid, n) in &seen {
        if *n > 1 {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: {n} sections are named `gate {gid}`. A refusal marked [gate {gid}] then names either of them; give each its own name (a second level, `{gid}2`, is free grammar)."
            ));
        }
    }
    let recorded = calls(hook_text, &RECORD_RE);
    if let Some(last) = recorded.iter().max() {
        let settled = calls(hook_text, &SETTLE_RE);
        if settled.iter().max().is_none_or(|s| s < last) {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: line {last} records a refusal ({REFUSE_FN}) and no {SETTLE_FN} call follows it. A refusal that is recorded and never settled lets the push through."
            ));
        }
    }
    let mut counts: Vec<(&str, usize)> = SURFACES.iter().map(|s| (*s, 0)).collect();
    for (h, body) in &secs {
        let n = refusals(body);
        let Some(name) = GATE_RE.match_(h) else {
            if n > 0 {
                ok = false;
                if h.to_lowercase().starts_with("gate") {
                    lines.push(format!(
                        "hook-gate-boundary FAIL: `{}` calls itself a gate and owns {n} `exit 1`, but its NAME does not match `{GATE_PATTERN}` -- so nothing here can attribute its refusals. The header is not the defect; the name is. Spell it digits then letters or digits (`2`, `2d`, `2d2`), or widen that pattern and say why.",
                        head(h, 48)
                    ));
                } else {
                    lines.push(format!(
                        "hook-gate-boundary FAIL: `{}` is not a gate and owns {n} `exit 1`. A refusal outside a gate is a gate nobody named. Give it a `# ─── gate <N>` header.",
                        head(h, 48)
                    ));
                }
            }
            continue;
        };
        let gid = name.g(1).to_string();
        if n == 0 {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` owns no `exit 1`. A gate that cannot refuse is a header whose gate lives in someone else's section, and a `# grades:` declaration attached here would describe the wrong code. Move the header to the code it names, or label this block as the precondition it is."
            ));
            continue;
        }
        for (k, msg) in refusal_messages(body).iter().enumerate() {
            let k = k + 1;
            if py::strip(msg).is_empty() {
                ok = false;
                lines.push(format!(
                    "hook-gate-boundary FAIL: refusal {k} in `gate {gid}` prints nothing before it exits. A refusal that says neither what failed nor whose gate it is cannot be attributed to this section by anything but its position."
                ));
                continue;
            }
            let marks: BTreeSet<String> = MARK_RE
                .finditer(msg)
                .iter()
                .map(|m| m.g(1).to_string())
                .collect();
            if marks.is_empty() {
                ok = false;
                lines.push(format!(
                    "hook-gate-boundary FAIL: refusal {k} in `gate {gid}` names no gate in the message it prints. Add `[gate {gid}]` to it -- an unattributed refusal is one that can be moved into a neighbour without anything noticing."
                ));
            } else if marks.len() != 1 || !marks.contains(&gid) {
                ok = false;
                let shown: BTreeSet<String> = marks.iter().map(|m| format!("[gate {m}]")).collect();
                let shown: Vec<&String> = shown.iter().collect();
                lines.push(format!(
                    "hook-gate-boundary FAIL: refusal {k} in `gate {gid}` is marked {}. A refusal carrying another gate's mark is that gate's refusal sitting in this section -- the crowded side of the displacement arm 1 only sees from the emptied side.",
                    py_str_list(&shown)
                ));
            }
        }
        let (rng, wt) = inputs(body);
        let Some(surface) = declared(body) else {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` declares no `# grades: <surface>`. What a gate reads to reach its verdict is the difference between blocking the push and blessing it, and 'nobody wrote it down' must not look like 'this one really does read the checkout'. One of {}.",
                SURFACES.join(", ")
            ));
            continue;
        };
        let Some(slot) = counts.iter_mut().find(|(s, _)| *s == surface) else {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` declares `{surface}`, which is not one of {}.",
                SURFACES.join(", ")
            ));
            continue;
        };
        slot.1 += 1;
        if surface == "pushed-range" && !rng {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` declares `pushed-range` and reads no pushed commit. Naming a range is not reading one -- the verdict has to take its input from `$sha:`, `push_shas`, a `a..b` spec or its two ends."
            ));
        } else if surface == "worktree" && !wt {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` declares `worktree` and runs no command that reads the checkout, so nothing can ever refute the label. Declare what it does read."
            ));
        } else if surface == "not-a-file" && (rng || wt) {
            ok = false;
            lines.push(format!(
                "hook-gate-boundary FAIL: `gate {gid}` declares `not-a-file` and touches a file surface after all."
            ));
        } else {
            lines.push(format!("  hook-gate-boundary: gate {gid} -> {surface}"));
        }
    }
    let shown: Vec<String> = counts
        .iter()
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| format!("{n} {s}"))
        .collect();
    let total: usize = gates.iter().map(|(_, b)| refusals(b)).sum();
    lines.push(format!(
        "  hook-gate-boundary: {} gate section(s), every one owning its own refusal and its surface ({}); {total} refusal(s), each marked with the gate hosting it; {} non-gate section(s) owning no refusal",
        gates.len(),
        shown.join(", "),
        secs.len() - gates.len()
    ));
    (ok, lines)
}

fn sec(header: &str, body: &str, grades: Option<&str>) -> String {
    let mut head = format!("# ─── {header} ──────\n");
    if let Some(grades) = grades {
        head.push_str(&format!("# grades: {grades}\n"));
    }
    format!("{head}{body}\n")
}

/// A refusal that runs the checkout and says whose it is.
fn verdict(gid: &str) -> String {
    format!(
        "if ! cargo test; then\n    echo \"pre-push: [gate {gid}] changed-crate tests failed.\" >&2\n    exit 1\nfi\n"
    )
}

/// A refusal that records instead of exiting.
fn recorded(gid: &str, mark: bool) -> String {
    let tag = if mark {
        format!("[gate {gid}] ")
    } else {
        String::new()
    };
    format!(
        "if ! cargo test; then\n    echo \"pre-push: {tag}changed-crate tests failed.\" >&2\n    {REFUSE_FN}\nfi\n"
    )
}

type Case = (&'static str, bool, String, Option<String>);

/// The selftest's cases, in its order: name, verdict wanted, hook text, the phrase a failing
/// case's own arm must print.
fn cases() -> Vec<Case> {
    let primitives = format!(
        "{REFUSE_FN}() {{\n    refused=$((refused + 1))\n}}\n{SETTLE_FN}() {{\n    (( refused == 0 )) || exit \"$refused\"\n}}\n"
    );
    let settle = sec(
        "the static block settles what it recorded",
        &format!("{SETTLE_FN}\n"),
        None,
    );
    let guard = "if [[ -z \"$diff_base\" ]]; then\n    exit 0\nfi\n";
    let v5 = verdict("5");
    let silent = "if ! cargo test; then\n    exit 1\nfi\n";
    let unmarked = "if ! cargo test; then\n    echo \"pre-push: changed-crate tests failed.\" >&2\n    exit 1\nfi\n";
    let range_verdict = "for sha in \"@@{push_shas[@]}\"; do\n    if ! wz_schema_pin_gate \"@@{sha}:\"; then\n        echo \"pre-push: [gate 1] the pin refused a commit.\" >&2\n        exit 1\n    fi\ndone\n";
    let hosted_verdict = "if ! gh run view \"$rid\" --json jobs; then\n    echo \"pre-push: [gate 2c] the previous run is red.\" >&2\n    exit 1\nfi\n";
    let script_verdict = "if ! python3 -I -B scripts/lib/x.py --check; then\n    echo \"pre-push: [gate 5] x is refused.\" >&2\n    exit 1\nfi\n";
    let ends_verdict = "if ! python3 -I -B scripts/lib/x.py --ahead \"${main_base}\" \"${main_sha}\"; then\n    echo \"pre-push: [gate 1p] x is refused.\" >&2\n    exit 1\nfi\n";
    let one_end = ends_verdict.replace("\"${main_base}\" ", "");
    let w = Some("worktree");
    let s = |n: &str| Some(n.to_string());
    vec![
        (
            "the displacement: a gate header over a bare precondition",
            false,
            sec("gate 3 — changed-crate tests", guard, w)
                + &sec("gate 5 — the other lanes", &format!("{v5}{v5}"), w),
            s("gate 3 owns no exit 1"),
        ),
        (
            "repaired: the precondition labelled, the header on its code",
            true,
            sec("the diff-base precondition, hoisted", guard, None)
                + &sec("gate 5 — the other lanes", &v5, w)
                + &sec("gate 3 — changed-crate tests", &verdict("3"), w),
            None,
        ),
        (
            "a two-level gate name is a gate, in the header and in the mark",
            true,
            sec("gate 2d2 — a sub-gate of 2d", &verdict("2d2"), w)
                + &sec("gate 5 — the other lanes", &v5, w),
            None,
        ),
        (
            "a refusal in a section nobody called a gate",
            false,
            sec("housekeeping (NOT a gate)", silent, None)
                + &sec("gate 5 — the other lanes", &v5, w),
            s("is not a gate and owns"),
        ),
        (
            "a section CALLING itself a gate with an unreadable name",
            false,
            sec("gate two — spelled in words", &verdict("two"), w)
                + &sec("gate 5 — the other lanes", &v5, w),
            s("its NAME does not match"),
        ),
        (
            "a refusal quoted in a COMMENT is not a refusal",
            false,
            sec(
                "gate 5 — the other lanes",
                "# the old form ended in `exit 1` here\ncargo test\n",
                w,
            ),
            s("gate 5 owns no exit 1"),
        ),
        (
            "no gate section at all",
            false,
            sec("housekeeping (NOT a gate)", "true\n", None),
            s("That is the header scan having stopped scanning"),
        ),
        (
            "a preamble that refuses",
            false,
            "set -euo pipefail\nexit 1\n".to_string() + &sec("gate 5 — x", &v5, w),
            s("is not a gate and owns"),
        ),
        (
            "a gate that declares no surface",
            false,
            sec("gate 5 — x", &v5, None),
            s("declares no # grades: "),
        ),
        (
            "a surface nobody defined",
            false,
            sec("gate 5 — x", &v5, Some("index-content")),
            s("which is not one of"),
        ),
        (
            "pushed-range declared and the pushed commits read",
            true,
            sec("gate 1 — the schema pin", range_verdict, Some("pushed-range")),
            None,
        ),
        (
            "pushed-range declared and the two ends of the range handed on",
            true,
            sec("gate 1p — a landing compiles", ends_verdict, Some("pushed-range")),
            None,
        ),
        (
            "pushed-range declared and one end of the range handed on",
            false,
            sec("gate 1p — a landing compiles", &one_end, Some("pushed-range")),
            s("reads no pushed commit"),
        ),
        (
            "pushed-range declared, only the checkout read",
            false,
            sec("gate 1 — the schema pin", &verdict("1"), Some("pushed-range")),
            s("reads no pushed commit"),
        ),
        (
            "worktree declared with nothing to refute it",
            false,
            sec(
                "gate 5 — x",
                "if [[ -n \"$x\" ]]; then\n    echo \"pre-push: [gate 5] x is set.\" >&2\n    exit 1\nfi\n",
                w,
            ),
            s("runs no command that reads the checkout"),
        ),
        (
            "not-a-file, and it really is not",
            true,
            sec(
                "gate 2c — the previous hosted verdict",
                hosted_verdict,
                Some("not-a-file"),
            ),
            None,
        ),
        (
            "not-a-file while running a checkout command",
            false,
            sec(
                "gate 2c — the previous hosted verdict",
                &verdict("2c"),
                Some("not-a-file"),
            ),
            s("touches a file surface"),
        ),
        (
            "worktree declared, read by a script run under its interpreter's options",
            true,
            sec("gate 5 — x", script_verdict, w),
            None,
        ),
        (
            "not-a-file while running a script under its interpreter's options",
            false,
            sec("gate 5 — x", script_verdict, Some("not-a-file")),
            s("touches a file surface"),
        ),
        (
            "a fix hint that names cargo leaves `not-a-file` true",
            true,
            sec(
                "gate 2c — the previous hosted verdict",
                &format!("{hosted_verdict}    echo \"  fix: cargo test -p x\" >&2\n"),
                Some("not-a-file"),
            ),
            None,
        ),
        (
            "a refusal that prints nothing",
            false,
            sec("gate 3 — changed-crate tests", silent, w),
            s("prints nothing before it exits"),
        ),
        (
            "a refusal that names no gate",
            false,
            sec("gate 3 — changed-crate tests", unmarked, w),
            s("names no gate in the message it prints"),
        ),
        (
            "the crowded side: a refusal handed to a neighbour that keeps its own",
            false,
            sec(
                "gate 7 — non-default features",
                &format!("{}{}", verdict("7"), verdict("8")),
                w,
            ) + &sec("gate 8 — the workspace type-checks", &verdict("8"), w),
            s("is marked ['[gate 8]']"),
        ),
        (
            "a message that MENTIONS another gate is not a claim on it",
            true,
            sec(
                "gate 7 — non-default features",
                "if ! cargo clippy; then\n    echo \"pre-push: [gate 7] a changed crate is not CLEAN.\" >&2\n    echo \"          (gate 3 is default features, no clippy)\" >&2\n    exit 1\nfi\n",
                w,
            ),
            None,
        ),
        (
            "a gate whose refusal is RECORDED, then settled, owns its refusal",
            true,
            primitives.clone()
                + &sec("gate 2d — the config key set", &recorded("2d", true), w)
                + &sec("gate 2g — the kind of unhonoured", &recorded("2g", true), w)
                + &settle,
            None,
        ),
        (
            "a recorded refusal that nothing settles",
            false,
            primitives.clone() + &sec("gate 2d — the config key set", &recorded("2d", true), w),
            Some(format!("no {SETTLE_FN} call follows it")),
        ),
        (
            "a settle point that runs BEFORE the refusal it should settle",
            false,
            primitives.clone()
                + &settle
                + &sec("gate 2d — the config key set", &recorded("2d", true), w),
            Some(format!("no {SETTLE_FN} call follows it")),
        ),
        (
            "a recorded refusal is held to the attribution arm too",
            false,
            primitives.clone()
                + &sec("gate 2d — the config key set", &recorded("2d", false), w)
                + &settle,
            s("names no gate in the message it prints"),
        ),
        (
            "a recorded refusal moved into a neighbour still carries its mark",
            false,
            primitives
                + &sec(
                    "gate 2d — the config key set",
                    &format!("{}{}", recorded("2d", true), recorded("2g", true)),
                    w,
                )
                + &sec("gate 2g — the kind of unhonoured", &recorded("2g", true), w)
                + &settle,
            s("is marked ['[gate 2g]']"),
        ),
        (
            "two sections answering to one gate name",
            false,
            sec("gate 2e — the grading-pin ratchet", &verdict("2e"), w)
                + &sec("gate 2e — the scouting socket", &verdict("2e"), w),
            s("2 sections are named gate 2e"),
        ),
        (
            "a second-level name keeps two neighbours apart",
            true,
            sec("gate 2e — the grading-pin ratchet", &verdict("2e"), w)
                + &sec("gate 2e3 — the scouting socket", &verdict("2e3"), w),
            None,
        ),
    ]
}

/// The selftest's failures, each the stderr lines it prints; none when every case holds.
fn selftest_failures() -> Vec<Vec<String>> {
    let mut failures = Vec::new();
    for (name, want, text, needle) in cases() {
        let (got, lines) = check(&text);
        let why = lines.join("\n").replace('`', "");
        let mut out = Vec::new();
        if got != want {
            out.push(format!(
                "  hook-gate-boundary SELFTEST `{name}`: got {}, expected {}",
                py_bool(got),
                py_bool(want)
            ));
        } else if let Some(needle) = needle.filter(|n| !why.contains(n.as_str())) {
            out.push(format!(
                "  hook-gate-boundary SELFTEST `{name}`: failed for the wrong reason -- {} is not in the output, so this case is not the control it claims to be.",
                py_str(&needle)
            ));
        } else {
            continue;
        }
        out.extend(lines.iter().map(|ln| format!("      {ln}")));
        failures.push(out);
    }
    failures
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

/// The gate.
pub struct HookGateBoundary;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
]);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HookGateBoundary;

impl Gate for HookGateBoundary {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify hook_gate_boundary_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let text = match cx.corpus().map(|c| c.text(HOOK)) {
            Ok(Ok(Some(text))) => py::universal_newlines(text),
            Ok(Ok(None)) => {
                return Report::refused(format!(
                    "FileNotFoundError: [Errno 2] No such file or directory: '{}'",
                    cx.root().join(HOOK).display()
                ))
            }
            Ok(Err(e)) | Err(e) => return Report::refused(format!("hook-gate-boundary FAIL: {e}")),
        };
        let (ok, lines) = check(&text);
        let mut report = Report::default();
        for ln in lines {
            if ok {
                report.out(ln);
            } else {
                report.err(ln);
            }
        }
        if !ok {
            report.code = 1;
        }
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(format!(
                "  hook-gate-boundary: selftest passed ({} cases, both verdicts, each failing case pinned to its own arm)",
                cases().len()
            ));
        } else {
            report.code = 1;
            for line in failures.into_iter().flatten() {
                report.err(line);
            }
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let (check, selftest) = (args.flag("check"), args.flag("selftest"));
        if !check && !selftest {
            return CLI
                .error(prog, "pass exactly one of --check / --selftest")
                .into();
        }
        let mut report = Report::default();
        if selftest {
            report = self.selftest(cx);
            if report.code != 0 {
                return report;
            }
        }
        if check {
            let checked = self.check(cx);
            report.stdout.push_str(&checked.stdout);
            report.stderr.push_str(&checked.stderr);
            report.code = checked.code;
        }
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
        assert_eq!(super::GATE.name(), "hook_gate_boundary_gate");
    }

    #[test]
    fn hook_gate_boundary_gate_every_selftest_case_holds() {
        assert_eq!(selftest_failures(), Vec::<Vec<String>>::new());
        assert_eq!(cases().len(), 31);
    }

    #[test]
    fn hook_gate_boundary_gate_reads_sections_and_the_preamble() {
        let text = "pre\n# ─── gate 1 — a\nexit 1\n# ─── b\nx\n";
        let secs = sections(text);
        assert_eq!(secs.len(), 3);
        assert_eq!(secs[0], ("<preamble>".to_string(), "pre\n"));
        assert_eq!(secs[1].0, "gate 1 — a");
        assert_eq!(secs[2].1, "# ─── b\nx\n");
    }

    #[test]
    fn hook_gate_boundary_gate_a_refusals_message_is_the_stderr_run_above_it() {
        let body = "if x; then\n    echo \"a\" >&2\n    printf 'b' >&2\n    exit 1\nfi\n";
        assert_eq!(
            refusal_messages(body),
            ["    echo \"a\" >&2\n    printf 'b' >&2"]
        );
    }

    #[test]
    fn hook_gate_boundary_gate_cuts_a_long_header_by_characters() {
        assert_eq!(head("gate ─── x", 6), "gate ─");
        assert_eq!(head("ab", 48), "ab");
    }

    #[test]
    fn hook_gate_boundary_gate_names_no_mode_as_argparse_does() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = HookGateBoundary.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify hook_gate_boundary_gate [-h] [--check] [--selftest]\nwz-verify hook_gate_boundary_gate: error: pass exactly one of --check / --selftest\n"
        );
    }
}
