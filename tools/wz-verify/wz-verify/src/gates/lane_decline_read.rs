// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-decline-read`: the decline vocabulary of `run-ci.sh` (`--audit`), and the reading of a
//! lane's own output on the pass path that it keeps true.
//!
//! The port of `scripts/lib/lane_decline_read.py`, whose docstring states the four classes, why
//! the reading is a slice of the run's own log, and what the audit pins. `--audit` is that
//! script's, byte for byte, on a tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. `--read` is not ported. It reads a run's log off the disk while the run writes it, waiting
//!    up to `--wait` seconds for the lane's verdict line, and a gate of this registry reads only
//!    the tree it is handed. Its argparse is mirrored (`--read needs --log and --lane`); past that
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
//! 5. A `--wait` that is not a number is refused after the required group is checked, where
//!    argparse refuses it first.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Report};
use crate::text::{py_str, py_str_list};

/// `run_layer`'s own lines: `[2026-09-02T08:18:17+0900] INFO  ...`.
static FRAMING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\[\d{4}-\d{2}-\d{2}T[\d:+\-]+\]\s+(?:INFO|ERROR|WARN)\b",
        pyre::NONE,
    )
});
/// The decline vocabulary: the one token `run-ci.sh` writes.
static DECLINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bSKIP\b", pyre::NONE));
/// libtest's summary, `--quiet` included.
static LIBTEST: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*test result: (?:ok|FAILED)\.\s+(\d+)\s+passed\b",
        pyre::NONE,
    )
});
static FAMILY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(_[a-z0-9_]*unavailable)\(\)\s*\{\s*$", pyre::NONE));
static ECHO: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^\s*echo\s+"(.*)"\s*(?:>&2)?\s*$"#, pyre::NONE));
static CLOSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}\s*$", pyre::NONE));
static FI: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*fi\s*$", pyre::NONE));

fn header_of(lane: &str) -> String {
    format!("──── Layer {lane} ────")
}

fn verdict_of(lane: &str) -> String {
    format!("Layer {lane} pass (")
}

/// The classes whose evidence says the lane's pass is not evidence of work.
const FINDINGS: [&str; 3] = ["ZEROTEST", "DECLINED", "SILENT"];
const CLASSES: [&str; 4] = ["ZEROTEST", "DECLINED", "SILENT", "WORKED"];

/// The lane's own lines: framing removed, blank lines dropped.
fn lane_lines(slice_text: &str) -> Vec<&str> {
    py::splitlines(slice_text)
        .into_iter()
        .filter(|line| FRAMING.match_(line).is_none() && !py::strip(line).is_empty())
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
            LIBTEST
                .match_(l)
                .map(|m| m.g(1).parse().unwrap_or(u64::MAX))
        })
        .collect();
    let passed: u64 = summaries.iter().fold(0u64, |a, b| a.saturating_add(*b));
    if !summaries.is_empty() && passed == 0 {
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

/// Findings; empty means the vocabulary still matches what `run-ci.sh` says.
fn audit(runci_text: &str) -> Vec<String> {
    let fam = helper_bodies(runci_text);
    if fam.is_empty() {
        return vec![
            "no `_*_unavailable` helper found in run-ci.sh -- the decline vocabulary has lost \
             its subject, which is not a pass"
                .to_string(),
        ];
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
         them findings, slice + collision + refusal, 4 audit mutations; the run-ci.sh arms are \
         the script's)",
        CASES.len(),
        CLASSES.len(),
        FINDINGS.len()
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
        "  lane decline vocabulary: OK ({} decline helper(s), pinned both ways)",
        helper_bodies(runci).len()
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

use argparse::{Opt, Parser};

const PARSER: Parser = Parser {
    prog: "lane_decline_read.py",
    description: "read a lane's own output on the pass path",
    opts: &[
        Opt {
            name: "--read",
            metavar: None,
            help: "classify one lane from a run log",
            grouped: true,
        },
        Opt {
            name: "--audit",
            metavar: None,
            help: "pin the decline vocabulary",
            grouped: true,
        },
        Opt {
            name: "--selftest",
            metavar: None,
            help: "",
            grouped: true,
        },
        Opt {
            name: "--log",
            metavar: Some("LOG"),
            help: "",
            grouped: false,
        },
        Opt {
            name: "--lane",
            metavar: Some("LANE"),
            help: "",
            grouped: false,
        },
        Opt {
            name: "--wait",
            metavar: Some("WAIT"),
            help: "",
            grouped: false,
        },
        Opt {
            name: "--root",
            metavar: Some("ROOT"),
            help: "",
            grouped: false,
        },
    ],
    required: true,
};

/// Whether Python's `float()` takes the text.
fn py_float(text: &str) -> bool {
    let t = py::strip(text);
    let bare = t.trim_start_matches(['+', '-']);
    if ["inf", "infinity", "nan"]
        .iter()
        .any(|n| bare.eq_ignore_ascii_case(n))
    {
        return t.len() - bare.len() <= 1;
    }
    let bytes = t.as_bytes();
    let underscores_between_digits = bytes.iter().enumerate().all(|(i, b)| {
        *b != b'_'
            || (i > 0
                && i + 1 < bytes.len()
                && bytes[i - 1].is_ascii_digit()
                && bytes[i + 1].is_ascii_digit())
    });
    !t.is_empty()
        && underscores_between_digits
        && bytes
            .iter()
            .all(|b| b.is_ascii_digit() || b"+-.eE_".contains(b))
        && t.replace('_', "").parse::<f64>().is_ok()
}

/// The gate.
pub struct LaneDeclineRead;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneDeclineRead;

impl Gate for LaneDeclineRead {
    fn python(&self) -> &'static str {
        "scripts/lib/lane_decline_read.py"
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
        let parsed = match PARSER.parse(argv) {
            Ok(parsed) => parsed,
            Err(report) => return report,
        };
        let last = |name: &str| {
            parsed
                .iter()
                .rev()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| v.clone().unwrap_or_default())
        };
        if let Some(wait) = last("--wait") {
            if !py_float(&wait) {
                return PARSER.error(&format!(
                    "argument --wait: invalid float value: {}",
                    py_str(&wait)
                ));
            }
        }
        let given = |name: &str| parsed.iter().any(|(n, _)| *n == name);
        if given("--selftest") {
            return self.selftest(cx);
        }
        if given("--audit") {
            return self.check(cx);
        }
        if last("--log").is_none() || last("--lane").is_none_or(|lane| lane.is_empty()) {
            return PARSER.error("--read needs --log and --lane");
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

        pub fn error(&self, message: &str) -> Report {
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
            "  lane decline vocabulary: OK (2 decline helper(s), pinned both ways)\n"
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
        assert!(py_float("1e3") && py_float(" 5 ") && py_float("1_0") && py_float("-inf"));
        assert!(!py_float("1__0") && !py_float("") && !py_float("0x1"));
        let both = run(&["--audit", "--selftest"]);
        assert!(both
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --audit\n"));
    }
}
