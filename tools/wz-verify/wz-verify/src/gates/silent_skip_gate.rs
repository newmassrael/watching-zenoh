// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `silent_skip_gate`: a test that runs by default must not pass by skipping a fixture its
//! lane requires.
//!
//! The gate Layer C0s of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! silent_skip_gate`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's. Exit codes: 0 green, 1 a finding, 2
//! the gate cannot see its subject (and a command line other than `--check` or `--selftest`).
//!
//! # The rule
//!
//! A test that runs by default must not pass by skipping a fixture its lane requires. A skip site
//! is a `print!`-family call whose first string literal begins with `skip`, followed at once by
//! `return` or `None`; it is in scope when its function is, or is reachable by name within the
//! crate from, a test that is not `#[ignore]`d, or is reachable from no test at all. An in-scope
//! skip site must reach a door, a `"<WORD>_REQUIRE"` literal in its function or one it calls, and
//! the door must be armed by a non-comment line of `scripts/run-ci.sh` or a workflow's `env:`. A
//! test that bails out on a helper's `None` needs the helper to hold a skip site. A population of
//! zero is exit 2.
//!
//! # Differences from the script
//!
//! 1. The two views of a file are the corpus's (`SourceFile::stripped`), whose comments are
//!    blanked, where the script removes them (`rust_comments.strip_comments`). Offsets are bytes
//!    of the file rather than characters of the stripped text, so every line number agrees. The
//!    one place a distance is measured, the 600 characters read back from a `fn` for its
//!    attributes, counts a comment's bytes here and nothing of it there: an attribute separated
//!    from its `fn` by more than about 600 bytes of comment is read by the script and not here.
//! 2. The population is the corpus's `.rs` files under `crates/`, read in the order of their
//!    paths' bytes, as `git ls-files` lists the tracked ones; the script lists the untracked
//!    ones after the tracked.

use std::collections::{BTreeSet, HashMap};
use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".github/workflows", "crates", "scripts/run-ci.sh"],
    env: &[],
    outside: &["the location of the tree"],
};

const RUN_CI: &str = "scripts/run-ci.sh";
const WORKFLOWS: &str = ".github/workflows";

static PRINT_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(?:eprintln|println|eprint|print)\s*!\s*\(", pyre::NONE));
static SKIP_WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?i)\s*\[?skip\b", pyre::NONE));
static AFTER_PRINT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*;\s*(?:return\b|None\b)", pyre::NONE));
static FN_HEAD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+(\w+)", pyre::NONE));
static QUALIFIERS: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"(?:\b(?:pub(?:\([^)]*\))?|async|unsafe|const|extern(?:\s+"[^"]*")?)\s+)+$"#,
        pyre::NONE,
    )
});
static TEST_ATTR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[\s*(?:\w+::)*test\b[^\]]*\]", pyre::NONE));
static IGNORE_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[\s*ignore\b", pyre::NONE));
static DOOR_LITERAL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#""([A-Z][A-Z0-9_]*_REQUIRE)""#, pyre::NONE));
/// The pattern inside `Some(..)` may hold parentheses of its own, a tuple of tuples at the most.
static LET_ELSE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"\blet\s+Some\s*\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\)",
            r"\s*=\s*(?P<expr>[^;{}]*?)\s+else\s*\{\s*return\b"
        ),
        pyre::NONE,
    )
});
static FREE_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![.\w])(?:\w+::)*(\w+)\s*\(", pyre::NONE));
static RETURNS_OPTION: LazyLock<Re> = LazyLock::new(|| Re::new(r"->\s*Option\b", pyre::NONE));
static RUNCI_ARMS: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![\w$])([A-Z][A-Z0-9_]*_REQUIRE)=", pyre::NONE));
static WORKFLOW_ARMS: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\s*([A-Z][A-Z0-9_]*_REQUIRE)\s*:\s*\S", pyre::NONE));

/// The index of the closer that balances the opener at `open`; none when none does.
pub(crate) fn match_close(code: &str, open: usize, opener: u8, closer: u8) -> Option<usize> {
    let mut depth = 0i64;
    for (i, c) in code.bytes().enumerate().skip(open) {
        if c == opener {
            depth += 1;
        } else if c == closer {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The nearest character boundary at or after `at`.
fn boundary(text: &str, mut at: usize) -> usize {
    while at < text.len() && !text.is_char_boundary(at) {
        at += 1;
    }
    at
}

/// One fn with a body.
#[derive(Debug)]
pub(crate) struct FnItem {
    pub(crate) name: String,
    /// Just after `fn <name>`, where the parameter list opens.
    pub(crate) sig_start: usize,
    pub(crate) body_open: usize,
    pub(crate) body_close: usize,
    returns_option: bool,
    is_test: bool,
    ignored: bool,
}

/// Every fn of `code` that has a body.
pub(crate) fn fn_table(code: &str) -> Vec<FnItem> {
    let bytes = code.as_bytes();
    let mut fns = Vec::new();
    for m in FN_HEAD.finditer(code) {
        let (mut i, mut paren) = (m.end(), 0i64);
        while i < bytes.len() {
            match bytes[i] {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' | b';' if paren == 0 => break,
                _ => {}
            }
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b';' {
            continue;
        }
        let Some(close) = match_close(code, i, b'{', b'}') else {
            continue;
        };
        let sig = &code[m.end()..i];
        let from = boundary(code, m.start().saturating_sub(600));
        let window = QUALIFIERS.sub_str(&code[from..m.start()], "");
        let mut tail = py::rstrip(&window);
        let (mut test, mut ignored) = (false, false);
        while tail.ends_with(']') {
            let Some(start) = tail.rfind("#[") else {
                break;
            };
            let group = &tail[start..];
            if TEST_ATTR.fullmatch(py::strip(group)).is_some() {
                test = true;
            }
            if IGNORE_ATTR.match_(group).is_some() {
                ignored = true;
            }
            tail = py::rstrip(&tail[..start]);
        }
        fns.push(FnItem {
            name: m.g(1).to_string(),
            sig_start: m.end(),
            body_open: i,
            body_close: close,
            returns_option: RETURNS_OPTION.is_match(sig),
            is_test: test,
            ignored,
        });
    }
    fns
}

/// The fn whose body most closely holds `idx`.
pub(crate) fn innermost(fns: &[FnItem], idx: usize) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (k, f) in fns.iter().enumerate() {
        if f.body_open < idx
            && idx < f.body_close
            && best.is_none_or(|b| f.body_open > fns[b].body_open)
        {
            best = Some(k);
        }
    }
    best
}

/// Offsets of skip sites: a print whose first literal starts `skip`, then a bail.
fn skip_sites(code: &str, lit: &str) -> Vec<usize> {
    let mut sites = Vec::new();
    for m in PRINT_CALL.finditer(code) {
        let open = m.end() - 1;
        let Some(close) = match_close(code, open, b'(', b')') else {
            continue;
        };
        let seg = &lit[open + 1..close];
        let Some(q) = seg.find('"') else {
            continue;
        };
        if SKIP_WORD.match_(&seg[q + 1..]).is_none() {
            continue;
        }
        if AFTER_PRINT.match_(&code[close + 1..]).is_some() {
            sites.push(m.start());
        }
    }
    sites
}

/// What a fn with a body says by its own file.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Told {
    name: String,
    returns_option: bool,
    is_test: bool,
    ignored: bool,
    /// The lines of its skip sites.
    skips: Vec<usize>,
    doors: BTreeSet<String>,
    calls: BTreeSet<String>,
    /// Of a test that runs by default, each `let Some(..) = <calls> else { return`: its line and what
    /// it calls.
    bails: Vec<(usize, Vec<String>)>,
}

/// What each fn of a file says; `lit` keeps the literals, `code` blanks them, and both have comments
/// blanked.
fn told(lit: &str, code: &str) -> Vec<Told> {
    let line = |idx: usize| code[..idx].bytes().filter(|b| *b == b'\n').count() + 1;
    let called = |text: &str| -> Vec<String> {
        let calls = FREE_CALL.finditer(text);
        calls.iter().map(|c| c.g(1).to_string()).collect()
    };
    let fns = fn_table(code);
    let mut skips: Vec<Vec<usize>> = vec![Vec::new(); fns.len()];
    for at in skip_sites(code, lit) {
        if let Some(k) = innermost(&fns, at) {
            skips[k].push(line(at));
        }
    }
    fns.into_iter()
        .zip(skips)
        .map(|(f, skips)| {
            let body = &code[f.body_open..f.body_close];
            let mut bails = Vec::new();
            if f.is_test && !f.ignored {
                for m in LET_ELSE.finditer(body) {
                    bails.push((line(f.body_open + m.start()), called(m.g(1))));
                }
            }
            Told {
                name: f.name,
                returns_option: f.returns_option,
                is_test: f.is_test,
                ignored: f.ignored,
                skips,
                doors: DOOR_LITERAL
                    .findall(&lit[f.body_open..f.body_close])
                    .into_iter()
                    .collect(),
                calls: called(body).into_iter().collect(),
                bails,
            }
        })
        .collect()
}

/// One file read: its path as the script prints it, its crate and its fns.
struct Source {
    path: String,
    crate_: String,
    fns: Vec<Told>,
}

/// The populations a grade counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Populations {
    pub skip_sites: usize,
    pub lane_owned: usize,
    pub doors: usize,
    pub consumers: usize,
    pub silent_consumers: usize,
}

/// A fn of the population: (source, fn) indices.
type FnId = (usize, usize);

fn reachable(
    sources: &[Source],
    roots: impl IntoIterator<Item = FnId>,
    by_name: &HashMap<(&str, &str), Vec<FnId>>,
    crate_: &str,
) -> BTreeSet<FnId> {
    let mut seen = BTreeSet::new();
    let mut todo: Vec<FnId> = roots.into_iter().collect();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let f = &sources[id.0].fns[id.1];
        for name in &f.calls {
            if let Some(found) = by_name.get(&(crate_, name.as_str())) {
                todo.extend(found.iter().copied());
            }
        }
    }
    seen
}

fn grade(sources: &[Source], armed: &BTreeSet<String>) -> (Vec<String>, Populations) {
    let mut findings = Vec::new();
    let mut by_name: HashMap<(&str, &str), Vec<FnId>> = HashMap::new();
    for (si, s) in sources.iter().enumerate() {
        for (fi, f) in s.fns.iter().enumerate() {
            by_name
                .entry((s.crate_.as_str(), f.name.as_str()))
                .or_default()
                .push((si, fi));
        }
    }
    let mut default_reach = BTreeSet::new();
    let mut ignored_reach = BTreeSet::new();
    for (si, s) in sources.iter().enumerate() {
        let by_default = s
            .fns
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_test && !f.ignored)
            .map(|(fi, _)| (si, fi));
        let by_lane = s
            .fns
            .iter()
            .enumerate()
            .filter(|(_, f)| f.is_test && f.ignored)
            .map(|(fi, _)| (si, fi));
        default_reach.extend(reachable(sources, by_default, &by_name, &s.crate_));
        ignored_reach.extend(reachable(sources, by_lane, &by_name, &s.crate_));
    }
    let mut pop = Populations::default();
    let mut doors_read: BTreeSet<String> = BTreeSet::new();
    for (si, s) in sources.iter().enumerate() {
        for (fi, f) in s.fns.iter().enumerate() {
            for line in &f.skips {
                if !default_reach.contains(&(si, fi)) && ignored_reach.contains(&(si, fi)) {
                    pop.lane_owned += 1;
                    continue;
                }
                pop.skip_sites += 1;
                let mut doors = BTreeSet::new();
                for (gs, gf) in reachable(sources, [(si, fi)], &by_name, &s.crate_) {
                    doors.extend(sources[gs].fns[gf].doors.iter().cloned());
                }
                if doors.is_empty() {
                    findings.push(format!(
                        "{}:{line}  `{}` prints a skip and bails out in a test that runs by default, \
                         and neither it nor anything it calls names a `\"<WORD>_REQUIRE\"` variable \
                         -- no lane can make the absent fixture a failure",
                        s.path, f.name
                    ));
                }
                doors_read.extend(doors);
            }
        }
    }
    for var in doors_read.difference(armed) {
        findings.push(format!(
            "`{var}` is a door no lane arms: scripts/run-ci.sh sets it on no non-comment line, \
             so the skip it guards stays a skip"
        ));
    }
    for s in sources {
        for f in &s.fns {
            for (line, calls) in &f.bails {
                for called in calls {
                    let cands: Vec<FnId> = by_name
                        .get(&(s.crate_.as_str(), called.as_str()))
                        .map(|found| {
                            found
                                .iter()
                                .copied()
                                .filter(|(hs, hf)| sources[*hs].fns[*hf].returns_option)
                                .collect()
                        })
                        .unwrap_or_default();
                    if cands.is_empty() {
                        continue;
                    }
                    pop.consumers += 1;
                    let says = cands.iter().any(|h| {
                        reachable(sources, [*h], &by_name, &s.crate_)
                            .into_iter()
                            .any(|(gs, gf)| !sources[gs].fns[gf].skips.is_empty())
                    });
                    if !says {
                        pop.silent_consumers += 1;
                        findings.push(format!(
                            "{}:{line}  test `{}` bails out when `{called}(..)` yields `None`, and \
                             that helper says nothing: a pass here is indistinguishable from a test \
                             that ran",
                            s.path, f.name
                        ));
                    }
                }
            }
        }
    }
    pop.doors = doors_read.len();
    (findings, pop)
}

fn report(report: &mut Report, findings: &[String], pop: &Populations) -> u8 {
    report.out(format!(
        "  silent-skip: {} skip site(s) in tests that run by default, {} door variable(s) read; \
         {} test(s) bail out on an Option helper, {} of them on a silent one",
        pop.skip_sites, pop.doors, pop.consumers, pop.silent_consumers
    ));
    report.out(format!(
        "  silent-skip: {} further skip site(s) are reached only by #[ignore]d tests and are NOT \
         graded here -- the lane's preflight owns them (armed_skip_guard)",
        pop.lane_owned
    ));
    if pop.skip_sites == 0 || pop.consumers == 0 {
        report.err(format!(
            "  FAIL silent-skip: a population is EMPTY (skip sites {}, consumers {}) -- the reader \
             stopped matching, which a green would hide",
            pop.skip_sites, pop.consumers
        ));
        return 2;
    }
    for f in findings {
        report.err(format!("  FAIL {f}"));
    }
    if !findings.is_empty() {
        return 1;
    }
    report.out(
        "  silent-skip: OK -- every default-run skip can be made a failure by an armed lane, and \
         no such test skips on a helper that stays quiet",
    );
    0
}

/// The variables a lane or a job sets: `run-ci.sh` assignments on non-comment lines, and
/// `NAME:` entries of a workflow's `env:` mapping.
fn armed_variables(run_ci: &str, workflows: &[&str]) -> BTreeSet<String> {
    let text = run_ci.replace("\\\n", " ");
    let mut armed = BTreeSet::new();
    for line in text.split('\n') {
        if py::lstrip(line).starts_with('#') {
            continue;
        }
        for m in RUNCI_ARMS.finditer(line) {
            armed.insert(m.g(1).to_string());
        }
    }
    for workflow in workflows {
        for line in workflow.split('\n') {
            if let Some(m) = WORKFLOW_ARMS.match_(line) {
                armed.insert(m.g(1).to_string());
            }
        }
    }
    armed
}

/// The crate a path of the tree belongs to: the directory under `crates/`.
fn crate_of(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() > 1 && parts[0] == "crates" {
        parts[1].to_string()
    } else {
        parts[0].to_string()
    }
}

fn load(cx: &Context) -> Result<(Vec<Source>, BTreeSet<String>), String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let mut paths: Vec<String> = corpus
        .rust_sources("crates")
        .into_iter()
        .map(|file| file.path().to_string())
        .filter(|path| !path.contains("/target/"))
        .collect();
    paths.sort();
    let given = cx.of_files(GATE.name(), &paths, |file| {
        let lit = file.stripped(Literals::Keep).map_err(|e| e.to_string())?;
        let code = file.stripped(Literals::Blank).map_err(|e| e.to_string())?;
        Ok::<_, String>(told(lit, code))
    })?;
    let mut sources = Vec::new();
    for (path, fns) in paths.iter().zip(given) {
        sources.push(Source {
            path: cx.root().join(path).display().to_string(),
            crate_: crate_of(path),
            fns: fns?,
        });
    }
    let run_ci = corpus
        .text(RUN_CI)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            format!(
                "[Errno 2] No such file or directory: '{}'",
                cx.root().join(RUN_CI).display()
            )
        })?;
    let workflow_paths = corpus.glob(&format!("{WORKFLOWS}/*.yml"))?;
    let mut workflows = Vec::new();
    for path in &workflow_paths {
        if let Some(text) = corpus.text(path).map_err(|e| e.to_string())? {
            workflows.push(text);
        }
    }
    Ok((sources, armed_variables(run_ci, &workflows)))
}

/// The gate.
pub struct SilentSkipGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SilentSkipGate;

impl Gate for SilentSkipGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify silent_skip_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let (sources, armed) = match load(cx) {
            Ok(loaded) => loaded,
            Err(message) => return Report::refused(message),
        };
        let (findings, pop) = grade(&sources, &armed);
        let mut out = Report::default();
        out.code = report(&mut out, &findings, &pop);
        out
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut out = Report::default();
        let mut ok = true;
        for (label, case) in CASES {
            if *label == "empty" {
                let mut inner = Report::default();
                let rc = report(&mut inner, &[], &Populations::default());
                out.stdout.push_str(&inner.stdout);
                out.stderr.push_str(&inner.stderr);
                let cond = rc == 2;
                out.out(format!(
                    "  selftest {:<60} {}",
                    "an empty population is exit 2, not green",
                    if cond { "ok" } else { "FAIL" }
                ));
                ok &= cond;
                continue;
            }
            for (label, cond) in case() {
                out.out(format!(
                    "  selftest {label:<60} {}",
                    if cond { "ok" } else { "FAIL" }
                ));
                ok &= cond;
            }
        }
        out.code = if ok { 0 } else { 1 };
        out
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--check" => self.check(cx),
            [one] if one == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err("usage: wz-verify silent_skip_gate --check | --selftest");
                report
            }
        }
    }
}

const FIXTURE_GOOD: &str = r#"
fn built() -> Option<u32> {
    let required = std::env::var("WZ_FIXTURE_REQUIRE").is_ok();
    if required { panic!("absent"); }
    eprintln!("skip: not built");
    None
}
#[test]
fn consumer() {
    let Some(x) = built() else { return; };
    assert_eq!(x, 1);
}
#[test]
fn weak_is_not_a_fixture() {
    let Some(s) = weak.upgrade() else { return; };
}
// eprintln!("skip: in a comment"); return;
"#;
const FIXTURE_NO_DOOR: &str = r#"
#[test]
fn inline() {
    if !p.exists() {
        eprintln!("skip: not built");
        return;
    }
}
"#;
const FIXTURE_SILENT: &str = r#"
fn quiet() -> Option<u32> { None }
#[test]
fn consumer() {
    let Some(x) = quiet() else { return; };
}
"#;
const FIXTURE_SILENT_TUPLES: &str = r#"
fn pair() -> Option<(u32, u32)> { None }
fn nested() -> Option<(u32, (u32, u32))> { None }
#[test]
fn consumer() {
    let Some((a, b)) = pair() else { return; };
    let Some((c, (d, _))) = nested() else { return };
}
"#;
const FIXTURE_LANE_OWNED: &str = r#"
fn oracle() -> Option<u32> {
    eprintln!("skip: oracle absent");
    None
}
#[tokio::test(flavor = "multi_thread")]
#[ignore = "binary-dep e2e; Layer X runs via --ignored"]
pub(crate) async fn ignored_consumer() {
    let Some(x) = oracle() else { return; };
}
"#;

fn run(text: &str, armed: &[&str]) -> (Vec<String>, Populations) {
    let armed: BTreeSet<String> = armed.iter().map(|s| s.to_string()).collect();
    let (lit, code) = [Literals::Keep, Literals::Blank]
        .map(|literals| wz_corpus::strip(text, literals))
        .into();
    let fixture = Source {
        path: "fx.rs".to_string(),
        crate_: "c".to_string(),
        fns: told(&lit, &code),
    };
    grade(&[fixture], &armed)
}

const ARMED: &[&str] = &["WZ_FIXTURE_REQUIRE"];

type Case = fn() -> Vec<(&'static str, bool)>;

/// The selftest's expectations, in its order; `empty` is the report's own case.
const CASES: &[(&str, Case)] = &[
    ("good", case_good),
    ("unarmed", case_unarmed),
    ("no_door", case_no_door),
    ("silent", case_silent),
    ("silent_tuples", case_silent_tuples),
    ("lane_owned", case_lane_owned),
    ("offsets", case_offsets),
    ("empty", || Vec::new()),
];

fn case_good() -> Vec<(&'static str, bool)> {
    let (findings, pop) = run(FIXTURE_GOOD, ARMED);
    vec![
        (
            "a door-bearing helper and its consumer are clean",
            findings.is_empty(),
        ),
        (
            "the skip site and its door variable are counted",
            pop.skip_sites == 1 && pop.doors == 1,
        ),
        (
            "the consumer is read, the method call and comment are not",
            pop.consumers == 1,
        ),
    ]
}

fn case_unarmed() -> Vec<(&'static str, bool)> {
    let (findings, _) = run(FIXTURE_GOOD, &[]);
    vec![(
        "a door no lane arms is a finding",
        findings.len() == 1 && findings[0].contains("no lane arms"),
    )]
}

fn case_no_door() -> Vec<(&'static str, bool)> {
    let (findings, _) = run(FIXTURE_NO_DOOR, ARMED);
    vec![(
        "an inline default-run skip with no door is a finding",
        findings.len() == 1 && findings[0].contains("REQUIRE"),
    )]
}

fn case_silent() -> Vec<(&'static str, bool)> {
    let (findings, _) = run(FIXTURE_SILENT, ARMED);
    vec![(
        "a quiet Option helper behind a let-else is a finding",
        findings.len() == 1 && findings[0].contains("says nothing"),
    )]
}

fn case_silent_tuples() -> Vec<(&'static str, bool)> {
    let (findings, pop) = run(FIXTURE_SILENT_TUPLES, ARMED);
    vec![(
        "a quiet helper of a tuple is read as one of a value is",
        findings.len() == 2 && pop.consumers == 2 && pop.silent_consumers == 2,
    )]
}

fn case_lane_owned() -> Vec<(&'static str, bool)> {
    let (findings, pop) = run(FIXTURE_LANE_OWNED, ARMED);
    vec![(
        "a skip reached only by an ignored test is lane-owned, not graded",
        findings.is_empty() && pop.lane_owned == 1 && pop.skip_sites == 0,
    )]
}

fn case_offsets() -> Vec<(&'static str, bool)> {
    let code = wz_corpus::strip(FIXTURE_GOOD, Literals::Blank);
    let lit = wz_corpus::strip(FIXTURE_GOOD, Literals::Keep);
    vec![(
        "both comment views keep identical offsets",
        code.len() == lit.len(),
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "silent_skip_gate");
    }

    fn holds(case: Case) {
        for (label, cond) in case() {
            assert!(cond, "{label}");
        }
    }

    #[test]
    fn silent_skip_gate_passes_a_door_bearing_helper_and_its_consumer() {
        holds(case_good);
    }

    #[test]
    fn silent_skip_gate_refuses_a_door_no_lane_arms() {
        holds(case_unarmed);
    }

    #[test]
    fn silent_skip_gate_refuses_an_inline_skip_with_no_door() {
        holds(case_no_door);
    }

    #[test]
    fn silent_skip_gate_refuses_a_quiet_option_helper() {
        holds(case_silent);
    }

    #[test]
    fn silent_skip_gate_refuses_a_quiet_helper_of_a_tuple() {
        holds(case_silent_tuples);
    }

    #[test]
    fn silent_skip_gate_leaves_an_ignored_tests_skip_to_its_lane() {
        holds(case_lane_owned);
    }

    #[test]
    fn silent_skip_gate_reads_back_what_a_file_says_as_it_was_kept() {
        let lit = wz_corpus::strip(FIXTURE_GOOD, Literals::Keep);
        let code = wz_corpus::strip(FIXTURE_GOOD, Literals::Blank);
        let said = told(&lit, &code);
        assert!(said
            .iter()
            .any(|f| !f.skips.is_empty() && !f.doors.is_empty()));
        assert!(said.iter().any(|f| !f.bails.is_empty()));
        // Red when a part of it is not kept, or is read back as another.
        let kept = serde_json::to_string(&said).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Told>>(&kept).ok(), Some(said));
    }

    #[test]
    fn silent_skip_gate_views_share_offsets() {
        holds(case_offsets);
    }

    #[test]
    fn silent_skip_gate_empty_population_is_exit_2() {
        let mut out = Report::default();
        assert_eq!(report(&mut out, &[], &Populations::default()), 2);
        assert!(out
            .stderr
            .starts_with("  FAIL silent-skip: a population is EMPTY (skip sites 0, consumers 0)"));
    }

    #[test]
    fn silent_skip_gate_reports_the_line_of_each_finding() {
        let (findings, _) = run(FIXTURE_NO_DOOR, ARMED);
        assert!(
            findings[0].starts_with(concat!("fx.rs", ":5  `inline` prints a skip")),
            "{findings:?}"
        );
        let (findings, _) = run(FIXTURE_SILENT, ARMED);
        assert!(
            findings[0].starts_with(concat!(
                "fx.rs",
                ":5  test `consumer` bails out when `quiet(..)`"
            )),
            "{findings:?}"
        );
    }

    #[test]
    fn silent_skip_gate_reads_arming_sites() {
        let armed = armed_variables(
            "# X_REQUIRE=1\nlocal -x A_REQUIRE=1\nB_REQUIRE=1 cargo \\\n C_REQUIRE=1\n$D_REQUIRE=1\n",
            &["env:\n  E_REQUIRE: \"1\"\n  F_REQUIRE:\n"],
        );
        let got: Vec<&str> = armed.iter().map(String::as_str).collect();
        assert_eq!(got, ["A_REQUIRE", "B_REQUIRE", "C_REQUIRE", "E_REQUIRE"]);
    }

    #[test]
    fn silent_skip_gate_names_the_crate_of_a_path() {
        assert_eq!(crate_of("crates/wz-a/src/lib.rs"), "wz-a");
        assert_eq!(crate_of("x.rs"), "x.rs");
    }

    #[test]
    fn silent_skip_gate_refuses_a_command_line_it_does_not_take() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let out = GATE.main(&cx, &[]);
        assert_eq!(out.code, 2);
        assert_eq!(
            out.stderr,
            "usage: wz-verify silent_skip_gate --check | --selftest\n"
        );
    }
}
