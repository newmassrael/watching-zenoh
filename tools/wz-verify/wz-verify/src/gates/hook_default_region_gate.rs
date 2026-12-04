// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hook-default-region`: what an ordinary push runs, as a list that can fail.
//!
//! The port of `scripts/lib/hook_default_region_gate.py`, whose docstring states the policy
//! boundary of `.githooks/pre-push`, the checks that must sit above it, the ones that stay
//! hosted, and how the hook's text is read. Its output is that script's, byte for byte.
//!
//! Deliberate differences:
//!
//! 1. A hook that cannot be read ends with `hook-default-region: FAIL -- cannot read
//!    .githooks/pre-push: <why>`, as the script's does, but `<why>` is the corpus's sentence
//!    (`not a file of the tree`, or its read error), not Python's `OSError` text. A hook that
//!    is not UTF-8 is that read error here; the script reads it in the locale's encoding.
//! 2. `-h` wraps its description at spaces only, where argparse also breaks after a hyphen.

use crate::gate::{Context, Gate, Report};
use crate::text::{py_str, py_str_list};
use std::sync::LazyLock;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

const HOOK_REL: &str = ".githooks/pre-push";

/// The line that ends the ordinary push.
static BOUNDARY: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*if \[\[ "\$\{WZ_PREPUSH_EXTENDED:-0\}" != "1" \]\]; then\s*$"#,
        pyre::NONE,
    )
});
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

/// A check that stays hosted, and the written reason.
struct Deferred {
    needle: &'static str,
    why: &'static str,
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
        needles: &["scripts/lib/upstream_citation_anchor_gate.py"],
        seconds: "10.7 (form arm 9.9)",
        why: "root-less citation ratchet: a README paragraph naming two upstream source lines \
              without a root raised it by one and hosted Layer C0 went red, for a gate the hook \
              named only below the boundary",
        judges: false,
    },
    Required {
        needles: &["scripts/run-ci.sh", "--layer C0d"],
        seconds: "4.8",
        why: "the doc-link dependent expansion, including the check that no macro emits a doc \
              link into another workspace crate; a macro in wz-capi-dissect made it red on hosted \
              CI after a green hook",
        judges: false,
    },
    Required {
        needles: &["scripts/lib/guarded_count_gate.py", "--cached-only"],
        seconds: "2.0 (the selection-only report it replaced: 2.0; parsing 491 guards dominates)",
        why: "the count guards this push reaches, judged from the per-clone cache and NEVER \
              built: a cached number that disagrees with the declared one refuses the push (a \
              known wrong number, free to detect); a guard with no measurement for this tree is \
              printed as DEFERRED and passes, because measuring it builds one cargo target per \
              guard (473s cold) and hosted CI judges it. A count moved without its number \
              reddened hosted runs repeatedly",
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
                      often, and this one is named by at most five rows of \
                      docs/hosted-red-acks.md; hosted Layer C0 runs it, and the hook's extended \
                      sweep (gate 2c2x) runs it locally";

const DEFERRED: &[Deferred] = &[
    Deferred {
        needle: "scripts/lib/store_reason_citation_gate.py",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/lib/prose_feature_gate.py",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer C0e",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer C0f",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/lib/count_guard_lint.py",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/lib/build_evidence_lint.py",
        why: SELDOM,
    },
    Deferred {
        needle: "scripts/lib/hook_default_region_gate.py",
        why: "this gate grades the hook's TEXT, so only a change to the hook can move its \
              verdict; hosted Layer C0 runs it on every push, and the hook's extended sweep runs \
              it locally (owner decision 2026-10-27)",
    },
    Deferred {
        needle: "scripts/run-ci.sh --layer U",
        why: "reads the releases snapshot the tree carries, not the network (1.7s, 2026-11-07), \
              and refuses only a pin moved without refreshing that snapshot, which seldom \
              happens; hosted CI runs it on every push. Whether upstream has published since is \
              a fact about the world, judged by \x60--watch\x60 on a schedule (upstream-watch.yml) \
              and by no push",
    },
];

/// A default-region use of this module is allowed only with one of its companions.
const FORBIDDEN_UNLESS: &[(&str, &[&str], &str)] = &[(
    "scripts/lib/guarded_count_gate.py",
    &["--count-only", "--cached-only"],
    "the full run builds one cargo target per count guard the push reaches; one cold guard \
     (wz-runtime-zephyr, 1 of 435) measured 473s through the build machine, against the hook's \
     whole ordinary cost of about two minutes",
)];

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

/// `(default, extended)` around the single policy boundary, or the problem.
fn split_regions(lines: &[Line]) -> Result<(&[Line], &[Line]), String> {
    let hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| BOUNDARY.match_(text).is_some())
        .map(|(i, _)| i)
        .collect();
    if hits.len() != 1 {
        return Err(format!(
            "the hook has {} policy boundary line(s) matching \x60if [[ \"${{WZ_PREPUSH_EXTENDED:-0}}\" \
             != \"1\" ]]; then\x60, wanted exactly 1: the split between an ordinary push and the \
             extended sweep is this gate's subject, so a hook it cannot split has not been graded",
            hits.len()
        ));
    }
    Ok(lines.split_at(hits[0]))
}

fn on_one_line(region: &[Line], needles: &[&str]) -> bool {
    region
        .iter()
        .any(|(_, text)| needles.iter().all(|n| text.contains(n)))
}

/// Every finding for a hook's text; empty means it holds.
fn grade(src: &str) -> Vec<String> {
    let lines = code_lines(src);
    let (default, extended) = match split_regions(&lines) {
        Ok(regions) => regions,
        Err(problem) => return vec![problem],
    };
    if default.is_empty() {
        return vec!["the default region is empty: nothing runs on an ordinary push".to_string()];
    }
    let mut findings = Vec::new();
    for req in REQUIRED {
        if on_one_line(default, req.needles) {
            continue;
        }
        let what = req.needles.join(" ");
        if on_one_line(extended, req.needles) {
            findings.push(format!(
                "\x60{what}\x60 runs only AFTER the policy boundary, i.e. only when \
                 WZ_PREPUSH_EXTENDED=1 is set. That is the shape that let seven hosted runs go \
                 red: the hook names the check and no ordinary push runs it. ({})",
                req.why
            ));
        } else {
            findings.push(format!(
                "\x60{what}\x60 is not in the hook at all. ({})",
                req.why
            ));
        }
    }
    for d in DEFERRED {
        if on_one_line(default, &[d.needle]) {
            findings.push(format!(
                "\x60{}\x60 runs on an ordinary push, but this gate records it as deferred: {}. \
                 Either the deferral is stale or the call does not belong here.",
                d.needle, d.why
            ));
        }
    }
    for (needle, companions, why) in FORBIDDEN_UNLESS {
        for (no, text) in default {
            if text.contains(needle) && !companions.iter().any(|c| text.contains(c)) {
                let spelled: Vec<String> =
                    companions.iter().map(|c| format!("\x60{c}\x60")).collect();
                findings.push(format!(
                    "line {no}: \x60{needle}\x60 runs on an ordinary push without {}: {why}",
                    spelled.join(" or ")
                ));
            }
        }
    }
    for req in REQUIRED.iter().filter(|r| r.judges) {
        for (no, text) in default {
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

fn table(report: &mut Report) {
    report.out("hook-default-region: checks an ORDINARY push (no WZ_PREPUSH_EXTENDED) must run");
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

fn check(src: &str) -> Report {
    let mut report = Report::default();
    table(&mut report);
    let findings = grade(src);
    for f in &findings {
        report.err(format!("hook-default-region: FAIL -- {f}"));
    }
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "hook-default-region: OK -- {} check(s) sit above the policy boundary of {HOOK_REL}, {} \
         deferral(s) are still deferred",
        REQUIRED.len(),
        DEFERRED.len()
    ));
    report
}

/// A hook-shaped text: `default_cmds`, the boundary, `extended_cmds`.
fn fixture_hook(default_cmds: &[String], extended_cmds: &[String], boundary: usize) -> String {
    let mut parts: Vec<String> = vec!["#!/usr/bin/env bash".into(), "set -euo pipefail".into()];
    parts.extend(default_cmds.iter().cloned());
    for _ in 0..boundary {
        parts.push(r#"if [[ "${WZ_PREPUSH_EXTENDED:-0}" != "1" ]]; then"#.into());
        parts.push("    exit 0".into());
        parts.push("fi".into());
    }
    parts.extend(extended_cmds.iter().cloned());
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
            } else if first.ends_with(".py") && r.needles.len() == 2 {
                format!("python3 {first} --range x {}", r.needles[1])
            } else if !first.contains('/') {
                format!("if ! {first} 'pre-push' \"$range\"; then")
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
    let without_cached: Vec<String> = every
        .iter()
        .filter(|c| !c.contains("--cached-only"))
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
            "every required check above the boundary",
            fixture_hook(&every, &[], 1),
            0,
            "",
        ),
        (
            "the same checks, one command wrapped across lines by a backslash",
            fixture_hook(&wrapped, &[], 1),
            0,
            "",
        ),
        (
            "a check named only in the extended sweep: the 2026-10-09 shape",
            fixture_hook(&without_moved, &[every[moved].clone()], 1),
            1,
            "AFTER the policy boundary",
        ),
        (
            "a check absent from the hook altogether",
            fixture_hook(&without_moved, &[], 1),
            1,
            "not in the hook at all",
        ),
        (
            "a check present only as a comment above the boundary",
            fixture_hook(&commented, &[], 1),
            1,
            "not in the hook at all",
        ),
        (
            "a hook with no policy boundary",
            format!("{}\n", every.join("\n")),
            1,
            "0 policy boundary",
        ),
        (
            "a hook with two policy boundaries",
            fixture_hook(&every, &[], 2),
            1,
            "2 policy boundary",
        ),
        (
            "the count gate run in full on an ordinary push",
            fixture_hook(
                &with(
                    &every,
                    "python3 scripts/lib/guarded_count_gate.py --range a..b",
                ),
                &[],
                1,
            ),
            1,
            "without \x60--count-only\x60",
        ),
        (
            "the selection-only spelling no longer stands in for the cached verdict",
            fixture_hook(
                &with(
                    &without_cached,
                    "python3 scripts/lib/guarded_count_gate.py --range a..b --count-only",
                ),
                &[],
                1,
            ),
            1,
            "not in the hook at all",
        ),
        (
            "the cached verdict spelled without the build-free flag but with --range only",
            fixture_hook(
                &with(
                    &without_cached,
                    "python3 scripts/lib/guarded_count_gate.py --range a..b",
                ),
                &[],
                1,
            ),
            1,
            "without \x60--count-only\x60 or \x60--cached-only\x60",
        ),
        (
            "a hint that only NAMES the count gate without a flag is not a run of it",
            fixture_hook(
                &with(
                    &every,
                    "echo \"measure now: python3 scripts/lib/guarded_count_gate.py --range a..b\"",
                ),
                &[],
                1,
            ),
            0,
            "",
        ),
        (
            "an echo naming a required check does not stand in for running it",
            fixture_hook(&echoed, &[], 1),
            1,
            "not in the hook at all",
        ),
        (
            "an echo piped into the count gate is code, and is read as code",
            fixture_hook(
                &with(
                    &every,
                    "echo x | python3 scripts/lib/guarded_count_gate.py --range a..b",
                ),
                &[],
                1,
            ),
            1,
            "without \x60--count-only\x60 or \x60--cached-only\x60",
        ),
        (
            "the cached verdict with its exit status discarded, the old report shape",
            fixture_hook(
                &with(
                    &without_cached,
                    "python3 scripts/lib/guarded_count_gate.py --range a..b --cached-only || true",
                ),
                &[],
                1,
            ),
            1,
            "exit status discarded",
        ),
        (
            "a deferred check that has crept into the ordinary push",
            fixture_hook(&with(&every, "bash scripts/run-ci.sh --layer U"), &[], 1),
            1,
            "records it as deferred",
        ),
    ]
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
         command wrapped by a backslash); a row only below the boundary, absent, or only in a \
         comment is red and the first is named as the extended-only shape; no boundary and two \
         boundaries are red; the count gate without --count-only/--cached-only, the cached \
         verdict with its exit status discarded, the selection-only spelling standing in for the \
         verdict, and a deferred check in the ordinary region are red; an echo naming a command \
         neither satisfies nor trips a row",
    );
    report
}

use argparse::{Opt, Parser};

const PARSER: Parser = Parser {
    prog: "hook_default_region_gate.py",
    description: "R3150 (no register item) -- WHAT AN ORDINARY PUSH RUNS, AS A LIST THAT CAN FAIL.",
    opts: &[Opt {
        name: "--selftest",
        metavar: None,
        help: "",
        grouped: false,
    }],
    required: false,
};

/// The gate.
pub struct HookDefaultRegion;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HookDefaultRegion;

impl Gate for HookDefaultRegion {
    fn python(&self) -> &'static str {
        "scripts/lib/hook_default_region_gate.py"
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
            Ok(text) => check(text),
            Err(e) => Report::refused(format!(
                "hook-default-region: FAIL -- cannot read {HOOK_REL}: {e}"
            )),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match PARSER.parse(argv) {
            Err(report) => report,
            Ok(parsed) if parsed.is_empty() => self.check(cx),
            Ok(_) => self.selftest(cx),
        }
    }
}

/// The script's argparse, mirrored: its options, its one mutually exclusive group, its usage,
/// its help and the errors it ends with, as Python 3.12 writes them.
mod argparse {
    use crate::gate::Report;

    /// One option: its long name, the metavar of its value when it takes one, its help, and
    /// whether it is in the parser's mutually exclusive group.
    #[derive(Clone, Copy)]
    pub struct Opt {
        pub name: &'static str,
        pub metavar: Option<&'static str>,
        pub help: &'static str,
        pub grouped: bool,
    }

    /// A parser: the program's name, its description, its options in the order they were
    /// added, and whether its group is required.
    pub struct Parser {
        pub prog: &'static str,
        pub description: &'static str,
        pub opts: &'static [Opt],
        pub required: bool,
    }

    /// Each option given, with its value, in the order given.
    pub type Parsed = Vec<(&'static str, Option<String>)>;

    /// How argparse sorts one argument before it acts on any.
    #[derive(Clone)]
    enum Kind {
        Known(&'static str, Option<String>),
        Unknown,
        Positional,
    }

    impl Parser {
        fn part(opt: &Opt) -> String {
            match opt.metavar {
                Some(m) => format!("{} {m}", opt.name),
                None => opt.name.to_string(),
            }
        }

        /// The usage line, wrapped as argparse wraps it at 78 columns.
        pub fn usage(&self) -> String {
            let mut parts = vec!["[-h]".to_string()];
            let grouped: Vec<String> = self
                .opts
                .iter()
                .filter(|o| o.grouped)
                .map(Self::part)
                .collect();
            if !grouped.is_empty() {
                let inner = grouped.join(" | ");
                parts.push(if self.required {
                    format!("({inner})")
                } else {
                    format!("[{inner}]")
                });
            }
            parts.extend(
                self.opts
                    .iter()
                    .filter(|o| !o.grouped)
                    .map(|o| format!("[{}]", Self::part(o))),
            );
            let prefix = "usage: ";
            let one = format!("{prefix}{} {}", self.prog, parts.join(" "));
            if one.len() <= 78 {
                return one;
            }
            let indent = prefix.len() + self.prog.len() + 1;
            let mut lines: Vec<String> = Vec::new();
            let mut line: Vec<String> = vec![self.prog.to_string()];
            let mut len = prefix.len() - 1 + self.prog.len() + 1;
            for part in parts {
                if len + 1 + part.len() > 78 && !line.is_empty() {
                    lines.push(line.join(" "));
                    line = Vec::new();
                    len = indent - 1;
                }
                len += part.len() + 1;
                line.push(part);
            }
            lines.push(line.join(" "));
            let pad = format!("\n{}", " ".repeat(indent));
            format!("{prefix}{}", lines.join(&pad))
        }

        /// What -h prints.
        pub fn help(&self) -> String {
            let mut out = format!("{}\n\n", self.usage());
            let description = wrap(self.description, 78);
            if !description.is_empty() {
                for line in description {
                    out.push_str(&line);
                    out.push('\n');
                }
                out.push('\n');
            }
            out.push_str("options:\n");
            let mut rows = vec![("-h, --help".to_string(), "show this help message and exit")];
            rows.extend(self.opts.iter().map(|o| (Self::part(o), o.help)));
            let widest = rows.iter().map(|(i, _)| i.len() + 2).max().unwrap_or(0);
            let at = (widest + 2).min(24);
            for (invocation, help) in rows {
                let lines = wrap(help, 78usize.saturating_sub(at).max(11));
                let Some((first, rest)) = lines.split_first() else {
                    out.push_str(&format!("  {invocation}\n"));
                    continue;
                };
                if invocation.len() <= at - 4 {
                    out.push_str(&format!("  {invocation:<w$}  {first}\n", w = at - 4));
                } else {
                    out.push_str(&format!("  {invocation}\n{}{first}\n", " ".repeat(at)));
                }
                for line in rest {
                    out.push_str(&format!("{}{line}\n", " ".repeat(at)));
                }
            }
            out
        }

        fn error(&self, message: &str) -> Report {
            Report::usage_error(&self.usage(), self.prog, message)
        }

        fn kind(&self, arg: &str) -> Result<Kind, Report> {
            if arg == "-h" || arg == "--help" {
                return Ok(Kind::Known("--help", None));
            }
            if !arg.starts_with('-') || arg.len() == 1 {
                return Ok(Kind::Positional);
            }
            if !arg.starts_with("--") {
                let negative = negative_number(arg);
                return Ok(if negative || arg.contains(' ') {
                    Kind::Positional
                } else {
                    Kind::Unknown
                });
            }
            let names = std::iter::once("--help").chain(self.opts.iter().map(|o| o.name));
            let (flag, value) = match arg.split_once('=') {
                Some((f, v)) => (f, Some(v.to_string())),
                None => (arg, None),
            };
            if let Some(exact) = names.clone().find(|n| *n == flag) {
                return Ok(Kind::Known(exact, value));
            }
            let matches: Vec<&'static str> = names.filter(|n| n.starts_with(flag)).collect();
            match matches.as_slice() {
                [] if arg.contains(' ') => Ok(Kind::Positional),
                [] => Ok(Kind::Unknown),
                [one] => Ok(Kind::Known(one, value)),
                many => Err(self.error(&format!(
                    "ambiguous option: {arg} could match {}",
                    many.join(", ")
                ))),
            }
        }

        /// The options argparse reads from argv, or the report it ends with: the help (exit 0)
        /// or an error (exit 2).
        pub fn parse(&self, argv: &[String]) -> Result<Parsed, Report> {
            let kinds = argv
                .iter()
                .map(|arg| self.kind(arg))
                .collect::<Result<Vec<Kind>, Report>>()?;
            let mut parsed: Parsed = Vec::new();
            let mut extras: Vec<&str> = Vec::new();
            let mut seen: Vec<&'static str> = Vec::new();
            let mut i = 0;
            while i < argv.len() {
                let (name, explicit) = match &kinds[i] {
                    Kind::Known(name, explicit) => (*name, explicit.clone()),
                    _ => {
                        extras.push(&argv[i]);
                        i += 1;
                        continue;
                    }
                };
                if name == "--help" {
                    if let Some(value) = explicit {
                        return Err(self.error(&format!(
                            "argument -h/--help: ignored explicit argument '{value}'"
                        )));
                    }
                    return Err(Report {
                        stdout: self.help(),
                        ..Report::default()
                    });
                }
                let opt = self
                    .opts
                    .iter()
                    .find(|o| o.name == name)
                    .expect("a name of the parser's");
                let value = match (opt.metavar, explicit) {
                    (None, Some(value)) => {
                        return Err(self.error(&format!(
                            "argument {name}: ignored explicit argument '{value}'"
                        )))
                    }
                    (None, None) => None,
                    (Some(_), Some(value)) => Some(value),
                    (Some(_), None) => match kinds.get(i + 1) {
                        Some(Kind::Positional) => {
                            i += 1;
                            Some(argv[i].clone())
                        }
                        _ => {
                            return Err(
                                self.error(&format!("argument {name}: expected one argument"))
                            )
                        }
                    },
                };
                if opt.grouped {
                    if let Some(other) = seen.iter().find(|o| **o != name) {
                        return Err(self.error(&format!(
                            "argument {name}: not allowed with argument {other}"
                        )));
                    }
                    if !seen.contains(&name) {
                        seen.push(name);
                    }
                }
                parsed.push((name, value));
                i += 1;
            }
            if self.required && seen.is_empty() {
                let names: Vec<&str> = self
                    .opts
                    .iter()
                    .filter(|o| o.grouped)
                    .map(|o| o.name)
                    .collect();
                return Err(self.error(&format!(
                    "one of the arguments {} is required",
                    names.join(" ")
                )));
            }
            if !extras.is_empty() {
                return Err(self.error(&format!("unrecognized arguments: {}", extras.join(" "))));
            }
            Ok(parsed)
        }
    }

    /// Whether argparse reads an argument as a negative number (`^-\d+$|^-\d*\.\d+$`).
    fn negative_number(arg: &str) -> bool {
        let Some(body) = arg.strip_prefix('-') else {
            return false;
        };
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        match body.split_once('.') {
            None => !body.is_empty() && digits(body),
            Some((whole, frac)) => digits(whole) && !frac.is_empty() && digits(frac),
        }
    }

    /// The text cut into lines of at most `width` characters at runs of whitespace.
    pub fn wrap(text: &str, width: usize) -> Vec<String> {
        let mut lines = Vec::new();
        let mut line = String::new();
        for word in text.split_ascii_whitespace() {
            if line.is_empty() {
                line.push_str(word);
            } else if line.chars().count() + 1 + word.chars().count() <= width {
                line.push(' ');
                line.push_str(word);
            } else {
                lines.push(std::mem::take(&mut line));
                line.push_str(word);
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn holds(label: &str) {
        let row = rows().into_iter().find(|r| r.0 == label).unwrap();
        assert_eq!(row_failure(&row), None);
    }

    #[test]
    fn hook_default_region_every_row_above_the_boundary_is_green() {
        holds("every required check above the boundary");
        holds("the same checks, one command wrapped across lines by a backslash");
    }

    #[test]
    fn hook_default_region_a_row_below_absent_or_commented_is_red() {
        holds("a check named only in the extended sweep: the 2026-10-09 shape");
        holds("a check absent from the hook altogether");
        holds("a check present only as a comment above the boundary");
    }

    #[test]
    fn hook_default_region_needs_exactly_one_boundary() {
        holds("a hook with no policy boundary");
        holds("a hook with two policy boundaries");
    }

    #[test]
    fn hook_default_region_holds_the_count_gate_to_its_build_free_modes() {
        holds("the count gate run in full on an ordinary push");
        holds("the selection-only spelling no longer stands in for the cached verdict");
        holds("the cached verdict spelled without the build-free flag but with --range only");
        holds("the cached verdict with its exit status discarded, the old report shape");
    }

    #[test]
    fn hook_default_region_reads_an_echo_as_a_message_unless_it_chains() {
        holds("a hint that only NAMES the count gate without a flag is not a run of it");
        holds("an echo naming a required check does not stand in for running it");
        holds("an echo piped into the count gate is code, and is read as code");
    }

    #[test]
    fn hook_default_region_refuses_a_deferred_check_in_the_ordinary_push() {
        holds("a deferred check that has crept into the ordinary push");
    }

    #[test]
    fn hook_default_region_selftest_passes_and_prints_its_table() {
        assert_eq!(rows().len(), 15);
        assert_eq!(selftest().code, 0);
        let report = check(&fixture_hook(&every_required(), &[], 1));
        assert_eq!(report.code, 0);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(lines.len(), 1 + REQUIRED.len() + DEFERRED.len() + 1);
        assert_eq!(
            lines[3],
            format!("  RUNS      {:<62} 4.8s", "scripts/run-ci.sh --layer C0d")
        );
        assert_eq!(
            lines[14],
            "hook-default-region: OK -- 5 check(s) sit above the policy boundary of \
             .githooks/pre-push, 8 deferral(s) are still deferred"
        );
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
