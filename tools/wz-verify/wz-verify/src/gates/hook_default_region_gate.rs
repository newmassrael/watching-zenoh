// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hook-default-region`: what an ordinary push runs, as a list that can fail.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! hook_default_region_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! The pre-push hook is what an ordinary push runs. `REQUIRED` names the checks it must run, each
//! with the seconds it was measured at and why, and `DEFERRED` the checks that stay hosted, each
//! with its reason and the `scripts/run-ci.sh` lane that runs them; both are printed on every run.
//! Read over the hook's code lines, a backslash-continued command as one line, and a comment or a
//! message that only names a command as nothing: a required check missing is a finding; a switch of
//! a local sweep (`WZ_PREPUSH_...`) is a finding, the shape this gate exists for; a run of a
//! deferred check is a stale deferral; and a row that judges keeps its exit status (`|| true` makes
//! it a report). Each
//! deferred row's lane is registered, run by a hosted workflow and reaches code that carries the
//! row's token, and a check that left the pre-commit hook is gone from it.
//!
//! # Differences from the script
//!
//! 1. A hook that cannot be read ends with `hook-default-region: FAIL -- cannot read
//!    .githooks/pre-push: <why>`, as the script's does, but `<why>` is the corpus's sentence
//!    (`not a file of the tree`, or its read error), not Python's `OSError` text. A hook that
//!    is not UTF-8 is that read error here; the script reads it in the locale's encoding.
//! 2. A dispatch script or workflow the hosted arm cannot read is the finding `cannot read what
//!    hosted CI runs: <why>`, `<why>` the path and the corpus's sentence, where the script gives
//!    Python's `OSError` text.

use crate::gate::{prog, Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};
use crate::text::{py_str, py_str_list};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        ".githooks/pre-commit",
        ".githooks/pre-push",
        ".github/workflows/ci.yml",
        ".github/workflows/mutation.yml",
        ".github/workflows/nightly.yml",
        "scripts/run-ci.sh",
    ],
    env: &[],
    outside: &[],
};

const HOOK_REL: &str = ".githooks/pre-push";

/// A switch of a local sweep, read on a code line (the hook's policy boundary until 2026-12-05).
static OPT_IN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bWZ_PREPUSH_[A-Z_]+\b", pyre::NONE));
/// A command whose exit status is thrown away.
static DISCARDS_RC: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\|\|\s*(true|:)(\s|;|$)", pyre::NONE));
/// A message line: `echo`/`printf`, and what chains another command after one.
static MESSAGE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(echo|printf)\s", pyre::NONE));
static CHAINS: LazyLock<Re> = LazyLock::new(|| Re::new(r"\||&&|;|\$\(|\x60", pyre::NONE));

/// A check an ordinary push must run: its needles (all on one logical line of the default
/// region), the seconds it was measured at, why, and whether its exit status is a verdict.
struct Required {
    needles: &'static [&'static str],
    seconds: &'static str,
    why: &'static str,
    judges: bool,
}

/// A check that stays hosted, the written reason, and where hosted CI runs it: the
/// `run-ci.sh` lane (none for a check no lane runs, `why` saying why that is no gap) and a
/// token the code that lane reaches carries.
struct Deferred {
    needle: &'static str,
    why: &'static str,
    lane: Option<&'static str>,
    runs: &'static str,
}

const REQUIRED: &[Required] = &[
    Required {
        needles: &["wz_home_path_range"],
        seconds: "0.8 (a 3-commit range over the 46 MB ledger; each blob version read once)",
        why: "item 791: gate 0b reads the checkout, so a commit that added a home-path line and \
              a later one that removed it left the tip clean and the gate green while the blob \
              was published; this reads each pushed commit's own blobs against its parents'",
        judges: true,
    },
    Required {
        needles: &["merge_keeps_parents_gate.py"],
        seconds: "0.0 to 0.3 a clean merge (the last 20 of main), 1 to 7 one it refuses",
        why: "a merge of main into an integration branch took the branch's side of regions git \
              had merged, and five landed commits of run-ci.sh and part of about twenty-five \
              crate commits left the next landing's tree through every gate; this refuses a \
              pushed merge that differs from git's re-merge of its parents outside the conflict \
              regions",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/merge_drivers.py --check --clone"],
        seconds: "not timed in the hook; --check alone, the tree's reads, took 0.35 s over this \
                  repository (2026-12-13), and --clone adds two attribute reads and one config read",
        why: "a merge driver is a name .gitattributes gives a path and a command each clone \
              registered by hand, and git merges a path whose driver the clone lacks as text, \
              silently; nothing read whether a session's clone or the landing queue integrator's \
              held the drivers bx.toml declares; this refuses a push whose tree names a merge or \
              a path otherwise than bx.toml, or from a clone that does not merge a declared path \
              by the declared command",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/red_lanes.py --judge"],
        seconds: "0.39 (origin/main~5..origin/main, no row on main; a row adds lane_digest's \
                  digest of that unit at both ends)",
        why: "a unit red on main is a row of deploy/red-lanes.json, and a landing that moves a \
              red test case lands on a red no run has judged since; this refuses a landing to \
              main that moves a red test case with no commit whose Repays trailer names it, or \
              that claims a repay of a unit that is not red or that it does not move",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/size_ledger_gate.py --ceilings"],
        seconds: "not timed; two git shows of the ledger and one git log and diff of the range, \
                  no build",
        why: "the job ceilings of deploy/size_ledger.json are a ratchet the postsubmit sheriff \
              lowers to each reading of the API twin, and a landing that raised one would open \
              room no reading judged; this refuses a landing to main that raises a ceiling no \
              Size-Move, Size-Profile or Size-Rebase trailer of its commits accounts for",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/router_pin_warm.py --landing"],
        seconds: "not timed; two git shows of the builder script, and when the pin moves one of \
                  the declaration, one of the release record and one cache list of main",
        why: "the Windows runs of zenoh-pico's programs take the router at the pin from a cache \
              a run of main's head saved, and a landing that moved the pin left every run after \
              it to build the router inside its deadline until one saved it; this refuses a \
              landing to main that moves the pin to a release main did not declare first, or \
              whose router the cache of main does not hold",
        judges: true,
    },
    Required {
        needles: &["wz_fmt_landed"],
        seconds: "0.39 (a landing of 8 commits and 2 .rs files, 2026-12-07; each blob read once)",
        why: "pre-commit formats what each commit carries, and the merge a landing's integrator \
              makes is a tree no commit hook saw, while the whole-tree check (Layer 0) runs once \
              a night; this refuses a landing to main that carries an unformatted .rs it adds \
              or changes",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/gate_provenance_lint.py --landed"],
        seconds: "0.13 for git's reads of the 330 gates of main (ls-tree and one cat-file \
                  --batch, 2026-12-07); the header reads and the read of the landings table \
                  after them were not timed",
        why: "a gate written before its landing cites R<landing>, since the round's number is \
              the store's on the candidate, and the landing's filing writes it as the gate's \
              row of deploy/gate-landings.toml; this refuses a commit for main that holds one \
              with no row, a gate whose landing filed no round",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/removed_module_callers_gate.py --range"],
        seconds: "not timed; one diff and one log of the range and one ls-tree of the tip, and a \
                  git grep and its files' reads only when the range removes a module",
        why: "a branch removed two gates while three others still imported them, and each lane \
              that loaded one died on its import; pre-commit refuses such a commit, and a \
              landing's merge, where a removal meets a caller another branch added, runs no \
              commit hook; this refuses a push whose tip calls a python module the push removes",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/neutral_basis_gate.py --range"],
        seconds: "2.7 for its --check over this repository (2026-12-16, a workstation); the \
                  --range a landing runs reads the two commits from git and was not timed",
        why: "wz holds general mechanisms and a value one deployment alone wants is made in a \
              package; each declared value and each feature carries a basis or a row of an \
              owed table that only shrinks, and Layer C0 reads the tree only after the \
              landing; this refuses a landing to main that adds a value with no basis or a row",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/held_counts.py --range"],
        seconds: "not timed; it counts two commits read from git, and builds the gates binary \
                  where the store does not hold this checkout's",
        why: "a count of what the tree owes was a number written in its gate: two items that each \
              repaid one met in its line, a repayment was refused until the number was lowered, \
              and main was red where the two were not moved together; the gates state none and \
              this refuses a landing that raises a count of main's tip",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/runci_plan.py --check --tree"],
        seconds: "not timed; six texts read from git and three workflows parsed, and no part \
                  lister runs",
        why: "a lane declared in lanes.toml and dispatched with no workflow step to run it made \
              the fleet's planner refuse every tree after it, and runci_plan.py --check, which \
              names such a lane, ran only on hosted CI after the landing; pre-commit judges a \
              commit that stages the plan's inputs, and a landing's merge runs no commit hook; \
              this refuses a push whose tip carries a plan the planner refuses",
        judges: true,
    },
    Required {
        needles: &["scripts/wz-verify.sh", "deterministic_test_layer_gate"],
        seconds: "not timed in the hook; its --check over this repository took 37 to 44 s in \
                  the test profile (2026-12-10, a loaded build host of the fleet), and the \
                  release binary the hook runs is cargo's incremental build, cold once per \
                  change of tools/wz-verify",
        why: "a unit test reaches no wall clock, host socket, thread of its own, host entropy, \
              process or shared state; a test whose subject is the host lives in its crate's \
              tests/system; Layer C0 reads it only after the landing, when the module that \
              reaches one is on main; this refuses a landing with a module that reaches the host \
              elsewhere and did not at the commit it stands on",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/capi_library_build.py --check"],
        seconds: "0.5 (the checkout's manifest, 2026-12-11; the hook's read adds one git show)",
        why: "a repository that pins wz is refused every pico C library it builds while the ABI \
              crate's lock (\x60crates/wz-capi-pico/Cargo.toml\x60 @ \x60pinning-lock = [\x60) misses a \
              feature of the crate, and no build of wz's \
              own reads the list; Layer C0 alone read it, after the landing, and named a missed \
              feature among two dozen other red legs; pre-commit refuses the commit that leaves \
              one out, and a landing's merge runs no commit hook; this refuses a landing to main \
              whose list misses a feature",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/capi_abi_baseline_gate.py --macros"],
        seconds: "a git diff where a landing moves nothing that decides a capability macro; about 4 \
                  where it does (2026-12-14, a workstation at a load of 20)",
        why: "a profile of the package library that turns a capability on moves a public macro, and \
              the landing files the baselines only for a candidate that holds a pending record, so \
              one that landed with none was charged to the next candidate that held one; this \
              refuses a landing to main that moves a capability macro its baselines do not record",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/feature_gate_diagnostic.py --check"],
        seconds: "a few (its --check reads the manifests and sources of six packages and builds \
                  no probe, 2026-12-17, a workstation at a load of 30)",
        why: "a non-default feature a package adds with no probe and no row in the feature-gate \
              tables was read only in a lane after the landing, and two landings each left main \
              red on one; this refuses a landing to main whose features the tables do not decide",
        judges: true,
    },
    Required {
        needles: &["scripts/wz-verify.sh", "host_test_rule_gate"],
        seconds: "29 (its --check counts this tree and main's, in the test profile, 2026-12-23, on a \
                  build host of the fleet; one tree took 16), on the binary the test layer's check \
                  beside it runs",
        why: "a host test's deadline, sleep, written port or log line read as readiness is a red \
              that comes with the load of its host and not with the change that wrote it, so no run \
              before or after a landing names it; this refuses a landing to main whose tests hold \
              more of them than main's",
        judges: true,
    },
    Required {
        needles: &["scripts/lib/nondefault_legs.py forms --judge"],
        seconds: "the fleet's compile of at most 30 forms, one package each, clippy with -D warnings; \
                  a form a landing at the same tree compiled is read from the set's cache",
        why: "no form a change reaches was compiled before it landed, and an item that changed the \
              session core's rows left main red in a form of the cooperative C library that no \
              build before the landing read; this refuses a landing to main whose first forms, \
              ranked by the conditions of the change each answers, do not compile",
        judges: true,
    },
    Required {
        needles: &["scripts/wz-verify.sh", "retired_script_gate"],
        seconds: "0.3 (its --check over this repository in the test profile, 2026-12-11, on the \
                  binary the test layer's check beside it runs)",
        why: "the script of a ported gate stays only for the modules that import it, and a rule \
              changed there reaches no verdict; its register row holds its digest; Layer C0 \
              alone read the rows, after the landing, and a landing that changed 39 such scripts \
              and no row left main red; this refuses a landing to main that changes one without \
              its port",
        judges: true,
    },
    Required {
        needles: &["wz.land-integrator"],
        seconds: "0.0 (one git config read)",
        why: "owner decision 2026-10-27: a push to main raced another session's ledger round \
              through this hook's minute, and origin refused it after the hook passed; one batch \
              went round six times. Main has one writer, the landing queue's integrator (bx RFC \
              0024), whose clone carries the marker; \x60scripts/land.sh\x60 submits to it",
        judges: false,
    },
];

/// The reason shared by the rows the owner's 2026-10-27 decision moved off the ordinary push.
const SELDOM: &str = "owner decision 2026-10-27: the push hook keeps only the checks that refuse \
                      often, and this one was named by at most five acknowledgements of a \
                      red hosted run; hosted CI runs it";

/// The reason shared by the rows the owner's 2026-12-05 decision moved off the ordinary push,
/// which had stayed on it because they refused often.
const HOSTED: &str = "owner decision 2026-12-05: local verification and a landing each finish \
                      within five minutes, and every check but the publication, pin and SSOT \
                      gates is judged by hosted CI on each push to main, a red there paid as a \
                      round of its own";

const DEFERRED: &[Deferred] = &[
    Deferred {
        needle: "scripts/wz-verify.sh upstream_citation_anchor_gate",
        why: HOSTED,
        lane: Some("Z"),
        runs: "upstream_citation_anchor_gate",
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer C0d",
        why: HOSTED,
        lane: Some("C0d"),
        runs: "doclink_dependents",
    },
    Deferred {
        needle: "scripts/audit-crossimpl-proof.sh",
        why: HOSTED,
        lane: Some("A4"),
        runs: "audit-crossimpl-proof.sh",
    },
    Deferred {
        needle: "scripts/wz-verify.sh store_reason_citation_gate",
        why: SELDOM,
        lane: Some("Z"),
        runs: "store_reason_citation_gate",
    },
    Deferred {
        needle: "scripts/wz-verify.sh prose_feature_gate",
        why: SELDOM,
        lane: Some("C0"),
        runs: "prose_feature_gate",
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer C0e",
        why: SELDOM,
        lane: Some("C0e"),
        runs: "layer_c0e_inventory_tag_reader",
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer C0f",
        why: SELDOM,
        lane: Some("C0f"),
        runs: "layer_c0f_lane_demo_feature_restore",
    },
    Deferred {
        needle: "scripts/wz-verify.sh build_evidence_lint",
        why: SELDOM,
        lane: Some("C0"),
        runs: "build_evidence_lint",
    },
    Deferred {
        needle: "scripts/wz-verify.sh hook_default_region_gate",
        why: "this gate grades the hook's TEXT, so only a change to the hook can move its \
              verdict; hosted Layer C0 runs it on every push (owner decision 2026-10-27)",
        lane: Some("C0"),
        runs: "hook_default_region_gate",
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer U",
        why: "reads the releases snapshot the tree carries, not the network (1.7s, 2026-11-07), \
              and refuses only a pin moved without refreshing that snapshot, which seldom \
              happens; hosted CI runs it on every push. Whether upstream has published since is \
              a fact about the world, judged on a schedule \
              (\x60.github/workflows/upstream-watch.yml\x60 @ \
              \x60upstream_release_distance.py --watch\x60) and by no push",
        lane: Some("U"),
        runs: "layer_u_upstream_release_distance",
    },
];

/// The checks the pre-commit hook ran until the owner decision of 2026-12-05, held the same way:
/// no longer run by that hook, and run by a hosted lane.
const COMMIT_HOOK_REL: &str = ".githooks/pre-commit";
const COMMIT_MOVED: &[Deferred] = &[
    Deferred {
        needle: "scripts/run-ci.sh --layer L",
        why: HOSTED,
        lane: Some("L"),
        runs: "layer_l_lockfile_freshness",
    },
    Deferred {
        needle: "scripts/lib/abi_register.py --check",
        why: HOSTED,
        lane: Some("C0"),
        runs: "abi_register.py --check",
    },
];

/// A lane the dispatch script registers, and its function.
static RUN_LAYER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^run_layer ([A-Za-z0-9]+) ([A-Za-z_][\w:.-]*)", pyre::M));
/// A lane a hosted workflow runs (`unwired_lane_lint.py` reads the same spelling).
static WIRED: LazyLock<Re> = LazyLock::new(|| Re::new(r"--layer ([A-Za-z0-9]+)", pyre::NONE));

type Line = (usize, String);

/// The hook's code, one entry per logical line, numbered by the physical line it starts on.
fn code_lines(src: &str) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut pending: Vec<&str> = Vec::new();
    let mut start = 0;
    let joined = |pending: &[&str]| -> String {
        pending
            .iter()
            .map(|p| py::strip(p))
            .collect::<Vec<_>>()
            .join(" ")
    };
    for (no, raw) in src.split('\n').enumerate() {
        let no = no + 1;
        if pending.is_empty() && py::strip(raw).starts_with('#') {
            continue;
        }
        if pending.is_empty() {
            start = no;
        }
        let trimmed = py::rstrip(raw);
        if let Some(head) = trimmed.strip_suffix('\\') {
            pending.push(head);
            continue;
        }
        pending.push(raw);
        out.push((start, joined(&pending)));
        pending.clear();
    }
    if !pending.is_empty() {
        out.push((start, joined(&pending)));
    }
    out.retain(|(_, text)| !is_inert_message(text));
    out
}

/// True for an `echo`/`printf` line that cannot run anything else.
fn is_inert_message(text: &str) -> bool {
    MESSAGE.match_(py::strip(text)).is_some() && !CHAINS.is_match(text)
}

fn on_one_line(lines: &[Line], needles: &[&str]) -> bool {
    lines
        .iter()
        .any(|(_, text)| needles.iter().all(|n| text.contains(n)))
}

/// Every finding for a hook's text; empty means it holds.
fn grade(src: &str) -> Vec<String> {
    let lines = code_lines(src);
    if lines.is_empty() {
        return vec!["the hook has no code: nothing runs on a push".to_string()];
    }
    let mut findings = Vec::new();
    for (no, text) in &lines {
        if let Some(switch) = OPT_IN.search(text) {
            findings.push(format!(
                "line {no}: \x60{}\x60 switches on a local sweep, the region the owner decision \
                 of 2026-12-05 deleted: a check that is not a row here runs on hosted CI, and a \
                 copy of it behind a switch is one no ordinary push runs",
                switch.whole()
            ));
        }
    }
    for req in REQUIRED {
        if !on_one_line(&lines, req.needles) {
            findings.push(format!(
                "\x60{}\x60 is not in the hook at all. ({})",
                req.needles.join(" "),
                req.why
            ));
        }
    }
    for d in DEFERRED {
        if on_one_line(&lines, &[d.needle]) {
            findings.push(format!(
                "\x60{}\x60 runs on an ordinary push, but this gate records it as deferred: {}. \
                 Either the deferral is stale or the call does not belong here.",
                d.needle, d.why
            ));
        }
    }
    for req in REQUIRED.iter().filter(|r| r.judges) {
        for (no, text) in &lines {
            if req.needles.iter().all(|n| text.contains(n)) && DISCARDS_RC.is_match(text) {
                findings.push(format!(
                    "line {no}: \x60{}\x60 has its exit status discarded (\x60|| true\x60): the row \
                     exists to refuse a push on a known wrong number, and a discarded status is \
                     a report",
                    req.needles.join(" ")
                ));
            }
        }
    }
    findings
}

/// Every deferred or moved check that hosted CI does not run; empty means each does. The
/// script's `hosted_findings`, whose docstring says what holds.
fn hosted_findings(runci: &str, workflows: &[&str], commit_hook: &str) -> Vec<String> {
    let funcs = match shell::parse_shell(runci) {
        Ok(defs) => defs.funcs,
        Err(e) => {
            return vec![format!(
                "scripts/run-ci.sh cannot be read as shell: {}",
                e.0
            )]
        }
    };
    let mut lanes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for m in RUN_LAYER.finditer(runci) {
        lanes
            .entry(m.g(1).to_string())
            .or_default()
            .push(m.g(2).to_string());
    }
    let wired: BTreeSet<String> = workflows
        .iter()
        .flat_map(|text| WIRED.finditer(text))
        .map(|m| m.g(1).to_string())
        .collect();
    let commit_code: Vec<String> = code_lines(commit_hook)
        .into_iter()
        .map(|(_, text)| text)
        .collect();
    let mut findings = Vec::new();
    for d in DEFERRED.iter().chain(COMMIT_MOVED) {
        let Some(lane) = d.lane else {
            continue;
        };
        let Some(fns) = lanes.get(lane) else {
            findings.push(format!(
                "`{}` is left to lane {lane}, which scripts/run-ci.sh does not register",
                d.needle
            ));
            continue;
        };
        if !wired.contains(lane) {
            findings.push(format!(
                "`{}` is left to lane {lane}, which no hosted workflow runs",
                d.needle
            ));
            continue;
        }
        let reached = shell::function_closure(&funcs, fns.iter().map(String::as_str));
        let code: Vec<String> = reached
            .iter()
            .map(|name| shell::executed(&funcs[name]))
            .collect();
        if !code.join("\n").contains(d.runs) {
            findings.push(format!(
                "`{}` is left to lane {lane}, whose code does not run `{}`",
                d.needle, d.runs
            ));
        }
    }
    for d in COMMIT_MOVED {
        if commit_code.iter().any(|text| text.contains(d.needle)) {
            findings.push(format!(
                "`{}` still runs in {COMMIT_HOOK_REL}, which it left: {}",
                d.needle, d.why
            ));
        }
    }
    findings
}

/// How many deferred or moved checks name the hosted lane that runs them.
fn hosted_count() -> usize {
    DEFERRED
        .iter()
        .chain(COMMIT_MOVED)
        .filter(|d| d.lane.is_some())
        .count()
}

fn table(report: &mut Report) {
    report.out("hook-default-region: checks every push must run");
    for r in REQUIRED {
        report.out(format!(
            "  RUNS      {:<62} {}s",
            r.needles.join(" "),
            r.seconds
        ));
    }
    for d in DEFERRED {
        report.out(format!("  DEFERRED  {:<62} stays on hosted CI", d.needle));
    }
}

/// The hook's findings and then `hosted`, the hosted arm's (or why it could not be read).
fn check(src: &str, hosted: Vec<String>) -> Report {
    let mut report = Report::default();
    table(&mut report);
    let mut findings = grade(src);
    findings.extend(hosted);
    for f in &findings {
        report.err(format!("hook-default-region: FAIL -- {f}"));
    }
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "hook-default-region: OK -- {} check(s) run on every push through {HOOK_REL}, {} \
         deferral(s) are still deferred, {} check(s) left to hosted lanes run there",
        REQUIRED.len(),
        DEFERRED.len(),
        hosted_count()
    ));
    report
}

/// A hook-shaped text: `cmds`, then `swept` behind the old switch of a local sweep.
fn fixture_hook(cmds: &[String], swept: Option<&[String]>) -> String {
    let mut parts: Vec<String> = vec!["#!/usr/bin/env bash".into(), "set -euo pipefail".into()];
    parts.extend(cmds.iter().cloned());
    if let Some(swept) = swept {
        parts.push(r#"if [[ "${WZ_PREPUSH_EXTENDED:-0}" != "1" ]]; then"#.into());
        parts.push("    exit 0".into());
        parts.push("fi".into());
        parts.extend(swept.iter().cloned());
    }
    format!("{}\n", parts.join("\n"))
}

/// One command line per REQUIRED row, spelled the way the hook spells it.
fn every_required() -> Vec<String> {
    REQUIRED
        .iter()
        .map(|r| {
            let first = r.needles[0];
            if first == "scripts/run-ci.sh" {
                format!("bash scripts/run-ci.sh {}", r.needles[1])
            } else if first == "scripts/wz-verify.sh" {
                // a ported gate, named by its module, through the one entry point
                format!(
                    "bash scripts/wz-verify.sh {} --resolve-if-pinned",
                    r.needles[1]
                )
            } else if first.ends_with(".py") && r.needles.len() == 2 {
                format!("python3 {first} --range x {}", r.needles[1])
            } else if !first.contains('/') {
                // a sourced shell function, called with the hook's arguments; no `; then`,
                // so the echo row's message holding it chains nothing
                format!("{first} 'pre-push' \"$range\"")
            } else {
                format!("python3 {first}")
            }
        })
        .collect()
}

/// A selftest row: its label, the hook text, the exit code it wants, and a substring one
/// finding must carry (empty for none).
type Row = (&'static str, String, u8, &'static str);

fn rows() -> Vec<Row> {
    let every = every_required();
    let moved = 1;
    let without_moved: Vec<String> = every
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != moved)
        .map(|(_, c)| c.clone())
        .collect();
    let without_home: Vec<String> = every
        .iter()
        .filter(|c| !c.contains("wz_home_path_range"))
        .cloned()
        .collect();
    let with = |base: &[String], extra: &str| {
        let mut cmds = base.to_vec();
        cmds.push(extra.to_string());
        cmds
    };
    let mut wrapped = vec![
        every[0].clone(),
        format!("{} \\", every[1]),
        "    --extra-flag".to_string(),
    ];
    wrapped.extend(every[2..].iter().cloned());
    let mut commented = vec![format!("# {}", every[moved])];
    commented.extend(without_moved.iter().cloned());
    let mut echoed: Vec<String> = every[..moved].to_vec();
    echoed.push(format!("echo \"run {} some time\"", every[moved]));
    echoed.extend(every[moved + 1..].iter().cloned());
    vec![
        (
            "every required check in the hook",
            fixture_hook(&every, None),
            0,
            "",
        ),
        (
            "the same checks, one command wrapped across lines by a backslash",
            fixture_hook(&wrapped, None),
            0,
            "",
        ),
        (
            "a check named only behind the switch of a local sweep: the 2026-10-09 shape",
            fixture_hook(&without_moved, Some(&[every[moved].clone()])),
            1,
            "switches on a local sweep",
        ),
        (
            "a local sweep switched on after every required check",
            fixture_hook(
                &every,
                Some(&["bash scripts/run-ci.sh --layer C0".to_string()]),
            ),
            1,
            "\x60WZ_PREPUSH_EXTENDED\x60 switches on a local sweep",
        ),
        (
            "a check absent from the hook altogether",
            fixture_hook(&without_moved, None),
            1,
            "not in the hook at all",
        ),
        (
            "a check present only as a comment",
            fixture_hook(&commented, None),
            1,
            "not in the hook at all",
        ),
        (
            "a switch of a local sweep named only in a message is not one",
            fixture_hook(
                &with(&every, "echo \"the sweep was WZ_PREPUSH_EXTENDED=1\""),
                None,
            ),
            0,
            "",
        ),
        (
            "a hint that only NAMES a deferred check is not a run of it",
            fixture_hook(
                &with(
                    &every,
                    "echo \"measure now: bash scripts/run-ci.sh --layer U\"",
                ),
                None,
            ),
            0,
            "",
        ),
        (
            "an echo naming a required check does not stand in for running it",
            fixture_hook(&echoed, None),
            1,
            "not in the hook at all",
        ),
        (
            "an echo piped into a deferred check is code, and is read as code",
            fixture_hook(
                &with(&every, "echo x | bash scripts/run-ci.sh --layer U"),
                None,
            ),
            1,
            "records it as deferred",
        ),
        (
            "a judging row with its exit status discarded, the old report shape",
            fixture_hook(
                &with(
                    &without_home,
                    "if ! wz_home_path_range 'pre-push' \"$range\" || true; then",
                ),
                None,
            ),
            1,
            "exit status discarded",
        ),
        (
            "a deferred check that has crept into the ordinary push",
            fixture_hook(&with(&every, "bash scripts/run-ci.sh --layer U"), None),
            1,
            "records it as deferred",
        ),
    ]
}

/// A dispatch script and a workflow that hold every lane-bearing row, less what is skipped.
fn hosted_fixture(
    skip_register: &str,
    skip_wired: &str,
    skip_token: &str,
    via_helper: bool,
) -> (String, Vec<String>) {
    let mut by_lane: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for d in DEFERRED.iter().chain(COMMIT_MOVED) {
        if let Some(lane) = d.lane {
            by_lane.entry(lane).or_default().push(d.runs);
        }
    }
    let (mut funcs, mut dispatch, mut wired) = (Vec::new(), Vec::new(), Vec::new());
    for (lane, tokens) in &by_lane {
        let kept: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|t| *t != skip_token)
            .collect();
        let body = format!("echo {}", kept.join(" "));
        if via_helper {
            funcs.push(format!("fx_{lane}() {{\n    fx_{lane}_helper\n}}"));
            funcs.push(format!("fx_{lane}_helper() {{\n    {body}\n}}"));
        } else {
            funcs.push(format!("fx_{lane}() {{\n    {body}\n}}"));
        }
        if *lane != skip_register {
            dispatch.push(format!("run_layer {lane} fx_{lane} || overall=1"));
        }
        if *lane != skip_wired {
            wired.push(format!(
                "      - run: bash scripts/run-ci.sh --layer {lane}"
            ));
        }
    }
    funcs.extend(dispatch);
    (
        format!("{}\n", funcs.join("\n")),
        vec![format!("{}\n", wired.join("\n"))],
    )
}

/// A selftest row of the hosted arm: its label, the dispatch script and workflows, the pre-commit
/// hook's text, the exit code it wants, and a substring one finding must carry.
type HostedRow = (
    &'static str,
    (String, Vec<String>),
    &'static str,
    u8,
    &'static str,
);

fn hosted_rows() -> Vec<HostedRow> {
    vec![
        (
            "every deferred or moved check on a registered, wired lane that runs it",
            hosted_fixture("", "", "", false),
            "",
            0,
            "",
        ),
        (
            "a lane that reaches the check through a function it calls",
            hosted_fixture("", "", "", true),
            "",
            0,
            "",
        ),
        (
            "a lane run-ci.sh does not register",
            hosted_fixture("U", "", "", false),
            "",
            1,
            "does not register",
        ),
        (
            "a lane no hosted workflow runs",
            hosted_fixture("", "A4", "", false),
            "",
            1,
            "no hosted workflow runs",
        ),
        (
            "a lane whose code does not run the check",
            hosted_fixture("", "", "doclink_dependents", false),
            "",
            1,
            "does not run \x60doclink_dependents\x60",
        ),
        (
            "a check moved off pre-commit that still runs there",
            hosted_fixture("", "", "", false),
            "bash scripts/run-ci.sh --layer L\n",
            1,
            "still runs in",
        ),
    ]
}

/// The failure of one hosted selftest row, if it fails.
fn hosted_row_failure(
    (label, (runci, workflows), commit_hook, want_rc, want_msg): &HostedRow,
) -> Option<String> {
    let workflows: Vec<&str> = workflows.iter().map(String::as_str).collect();
    let got = hosted_findings(runci, &workflows, commit_hook);
    let rc = u8::from(!got.is_empty());
    if rc != *want_rc {
        return Some(format!(
            "{label}: expected rc={want_rc}, got {rc}: {}",
            py_str_list(&got)
        ));
    }
    if !want_msg.is_empty() && !got.iter().any(|g| g.contains(want_msg)) {
        return Some(format!(
            "{label}: no finding says {}: {}",
            py_str(want_msg),
            py_str_list(&got)
        ));
    }
    None
}

/// The failure of one selftest row, if it fails.
fn row_failure((label, text, want_rc, want_msg): &Row) -> Option<String> {
    let got = grade(text);
    let rc = u8::from(!got.is_empty());
    if rc != *want_rc {
        return Some(format!(
            "{label}: expected rc={want_rc}, got {rc}: {}",
            py_str_list(&got)
        ));
    }
    if !want_msg.is_empty() && !got.iter().any(|g| g.contains(want_msg)) {
        return Some(format!(
            "{label}: no finding says {}: {}",
            py_str(want_msg),
            py_str_list(&got)
        ));
    }
    None
}

fn selftest() -> Report {
    let mut failures: Vec<String> = rows().iter().filter_map(row_failure).collect();
    failures.extend(hosted_rows().iter().filter_map(hosted_row_failure));
    if every_required().len() != REQUIRED.len() {
        failures.push("the fixture builder does not cover every REQUIRED row".to_string());
    }
    let mut report = Report::default();
    for f in &failures {
        report.err(format!("hook-default-region: SELFTEST FAIL -- {f}"));
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(
        "hook-default-region: selftest passed -- a hook holding every row is green (also with a \
         command wrapped by a backslash); a row only behind the switch of a local sweep, absent, \
         or only in a comment is red, and so is a switch of a local sweep on any code line; a \
         judging row with its exit status discarded and a deferred check in the hook are red; an echo naming a command neither satisfies nor trips a row; a check left \
         to a hosted lane that is unregistered, unwired or does not run it, or still run by the \
         pre-commit hook it left, is red",
    );
    report
}

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest")]).description(
    "R3150 (no register item) -- WHAT AN ORDINARY PUSH RUNS, AS A LIST THAT CAN FAIL.",
);

/// The hosted arm's findings over the tree, or the one finding that says what could not be read.
fn hosted_in(cx: &Context) -> Vec<String> {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return vec![format!("cannot read what hosted CI runs: {e}")],
    };
    let read = |path: &str| match corpus.text(path) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!("{path}: not a file of the tree")),
        Err(e) => Err(format!("{path}: {e}")),
    };
    let texts = (|| -> Result<_, String> {
        let runci = read("scripts/run-ci.sh")?;
        let workflows = HOSTED_WORKFLOWS
            .iter()
            .map(|p| read(p))
            .collect::<Result<Vec<&str>, String>>()?;
        Ok((runci, workflows, read(COMMIT_HOOK_REL)?))
    })();
    match texts {
        Ok((runci, workflows, commit_hook)) => hosted_findings(runci, &workflows, commit_hook),
        Err(e) => vec![format!("cannot read what hosted CI runs: {e}")],
    }
}

/// The gate.
pub struct HookDefaultRegion;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HookDefaultRegion;

impl Gate for HookDefaultRegion {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify hook_default_region_gate")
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

    fn check(&self, cx: &Context) -> Report {
        let text = match cx.corpus() {
            Ok(corpus) => match corpus.text(HOOK_REL) {
                Ok(Some(text)) => Ok(text),
                Ok(None) => Err("not a file of the tree".to_string()),
                Err(e) => Err(e.to_string()),
            },
            Err(e) => Err(e.to_string()),
        };
        match text {
            Ok(text) => check(text, hosted_in(cx)),
            Err(e) => Report::refused(format!(
                "hook-default-region: FAIL -- cannot read {HOOK_REL}: {e}"
            )),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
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
        assert_eq!(super::GATE.name(), "hook_default_region_gate");
    }

    fn holds(label: &str) {
        let row = rows().into_iter().find(|r| r.0 == label).unwrap();
        assert_eq!(row_failure(&row), None);
    }

    #[test]
    fn hook_default_region_every_row_in_the_hook_is_green() {
        holds("every required check in the hook");
        holds("the same checks, one command wrapped across lines by a backslash");
    }

    #[test]
    fn hook_default_region_a_row_swept_absent_or_commented_is_red() {
        holds("a check named only behind the switch of a local sweep: the 2026-10-09 shape");
        holds("a check absent from the hook altogether");
        holds("a check present only as a comment");
    }

    #[test]
    fn hook_default_region_refuses_a_switch_of_a_local_sweep() {
        holds("a local sweep switched on after every required check");
        holds("a switch of a local sweep named only in a message is not one");
    }

    #[test]
    fn hook_default_region_holds_a_judging_row_to_its_exit_status() {
        holds("a judging row with its exit status discarded, the old report shape");
    }

    #[test]
    fn hook_default_region_reads_an_echo_as_a_message_unless_it_chains() {
        holds("a hint that only NAMES a deferred check is not a run of it");
        holds("an echo naming a required check does not stand in for running it");
        holds("an echo piped into a deferred check is code, and is read as code");
    }

    #[test]
    fn hook_default_region_refuses_a_deferred_check_in_the_ordinary_push() {
        holds("a deferred check that has crept into the ordinary push");
    }

    #[test]
    fn hook_default_region_selftest_passes_and_prints_its_table() {
        assert_eq!(rows().len(), 12);
        assert_eq!(selftest().code, 0);
        let report = check(&fixture_hook(&every_required(), None), Vec::new());
        assert_eq!(report.code, 0);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines.len(), 1 + REQUIRED.len() + DEFERRED.len() + 1);
        assert_eq!(
            lines[REQUIRED.len()],
            format!(
                "  RUNS      {:<62} 0.0 (one git config read)s",
                "wz.land-integrator"
            )
        );
        // Counted from the lines it prints: a number written here is one two changes that each add a
        // row merge without a conflict and leave wrong.
        let runs = lines.iter().filter(|l| l.starts_with("  RUNS ")).count();
        assert_eq!(
            lines[1 + REQUIRED.len() + DEFERRED.len()],
            format!(
                "hook-default-region: OK -- {runs} check(s) run on every push through \
                 .githooks/pre-push, 10 deferral(s) are still deferred, 12 check(s) left to hosted \
                 lanes run there"
            )
        );
        let refused = check(
            &fixture_hook(&every_required(), None),
            vec!["cannot read what hosted CI runs: x".to_string()],
        );
        assert_eq!(refused.code, 1);
    }

    fn hosted_holds(label: &str) {
        let row = hosted_rows().into_iter().find(|r| r.0 == label).unwrap();
        assert_eq!(hosted_row_failure(&row), None);
    }

    #[test]
    fn hook_default_region_a_check_left_to_a_hosted_lane_that_runs_it_is_green() {
        hosted_holds("every deferred or moved check on a registered, wired lane that runs it");
        hosted_holds("a lane that reaches the check through a function it calls");
    }

    #[test]
    fn hook_default_region_a_check_hosted_ci_does_not_run_is_red() {
        hosted_holds("a lane run-ci.sh does not register");
        hosted_holds("a lane no hosted workflow runs");
        hosted_holds("a lane whose code does not run the check");
        hosted_holds("a check moved off pre-commit that still runs there");
        assert_eq!(hosted_rows().len(), 6);
        assert_eq!(hosted_count(), 12);
    }

    #[test]
    fn hook_default_region_a_dispatch_script_it_cannot_read_is_one_finding() {
        let got = hosted_findings("f() {\n echo 'x\n}\n", &[], "");
        assert_eq!(got.len(), 1);
        assert!(got[0].starts_with("scripts/run-ci.sh cannot be read as shell: "));
    }

    #[test]
    fn hook_default_region_joins_continuations_and_drops_comments() {
        let lines = code_lines("# c\na \\\n  b\nx \\\n# y\necho hi\necho a | b\n");
        let want: Vec<Line> = vec![
            (2, "a b".to_string()),
            (4, "x # y".to_string()),
            (7, "echo a | b".to_string()),
            (8, String::new()),
        ];
        assert_eq!(lines, want);
    }
}
