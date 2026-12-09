// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `runci-leg-ledger`: a run-ci lane declares its legs and what each leans on, so that one red no
//! longer hides the rest of its lane.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh runci_leg_ledger_gate`
//! with `--check` or `--selftest` (each alone; any other argv is the usage line and exit 2). It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A lane on the leg ledger opens it once, under the id `run_layer` reads and guarded by
//! `|| return 1`, declares each leg as `_runci_leg <name> [--after a,b] -- <command>` after the
//! legs it leans on, and ends on `_runci_legs_close`; `run_layer` settles the ledger on both of
//! its paths. A leg that runs a gate leans, directly or through other legs, on that gate's
//! `.selftest` leg when one is declared above it, since a gate that fails its own fixtures grades
//! nothing. A leg a loop declares is named by the loop's variable, and its name is the ledger's to
//! judge when the leg runs (`_runci_leg` refuses a malformed or a repeated name), so a name with a
//! `$` in it is not held to the alphabet or to being declared once here. A ledger lane holds no stop-at-first gate (`... || return 1`), which would hide the
//! legs after it. A lane off the ledger whose stop-at-first lines run two or more independent gates
//! is a finding unless `BASELINE` carries it with what it takes to move, and a `BASELINE` lane that
//! no longer matches leaves the list. A gate is run either as `python3 scripts/lib/<module>.py` or
//! as `bash scripts/wz-verify.sh <module>`, and both spellings of one module are one gate. An empty
//! dispatch table, or no lane on the ledger, is a failure rather than a clean pass.
//!
//! No line of the script sets a `RETURN` trap. `run_layer` runs a lane with functrace on, so such
//! a trap fires as every function the lane calls returns, each leg and each function inside a
//! command substitution among them, and outlives the lane into the lanes after it; a trap that
//! removes a lane's files leaves the legs after the first reading files already gone, and a leg
//! that must refuse a missing file then passes. A lane's files go under the directory
//! `run_layer` removes after it (`_runci_lane_mktemp`).
//!
//! # Differences from the script
//!
//! 1. `scripts/run-ci.sh` is read from the corpus, not the disk. A tree the corpus cannot be read
//!    from is reported as the unreadable file, with the corpus's error where the script gave the
//!    `OSError`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &["the location of the tree"],
};

pub const RUN_CI: &str = "scripts/run-ci.sh";

static DISPATCH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^run_layer ([A-Za-z0-9]+) (layer_[a-z0-9_]+) \|\| overall=1$",
        pyre::M,
    )
});
static LEG_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[a-z0-9][a-z0-9._-]*$", pyre::NONE));
static GATE_CMD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*python3\s+scripts/lib/([A-Za-z0-9_]+)\.py\b",
        pyre::NONE,
    )
});
/// A gate run through the one entry point of the ported gates.
static WIRED_CMD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*bash\s+scripts/wz-verify\.sh\s+([A-Za-z0-9_]+)\b",
        pyre::NONE,
    )
});
const WZ_VERIFY: &str = "scripts/wz-verify.sh";
static MODULE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[A-Za-z0-9_]+$", pyre::NONE));
static STOP_GUARD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\|\|\s*return\s+1\b", pyre::NONE));
static OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*_runci_legs_open\b", pyre::NONE));
static LEG: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*_runci_leg\s", pyre::NONE));
const CLOSE_BARE: &str = "_runci_legs_close";
static SCRIPT_GATE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^scripts/lib/([A-Za-z0-9_]+)\.py$", pyre::NONE));
static GUARDED_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\|\|\s*return\s+1\s*$", pyre::NONE));
static CLOSING_BRACE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}\s*$", pyre::NONE));
/// A `trap` that names `RETURN` among its signals; `trap - ...` only resets and is not one.
static RETURN_TRAP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*trap\s+(?!-\s).*\sRETURN(\s+[A-Z0-9]+)*\s*$",
        pyre::NONE,
    )
});
static SETTLE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"_runci_legs_settle\s+"\$name""#, pyre::NONE));

/// Lanes whose independent gates still stop at the first red, each with what it takes to move
/// it. Shrinks only: the census fails a lane here that stopped matching.
const BASELINE: [(&str, &str); 3] = [
    (
        "C1cc",
        "960 lines over the zenoh-c oracle arms; its four gates read what the oracle build and the per-arm loops produce, and the loops' own dependencies are what has to be declared first",
    ),
    (
        "C1st",
        "its packaging legs are already rc-chained (`[ \"$rc\" -eq 0 ] &&`); the host, node, profile and raw-link chains are independent of each other and each leans on the builds and the two selftests",
    ),
    (
        "Z",
        "2300 lines over the zenohd interop legs; the two gates sit among 94 cargo legs whose dependencies on the zenohd builds are not written down yet",
    ),
];

/// A numbered line.
type Numbered = Vec<(usize, String)>;

/// `(function, lane id)` from the dispatch table, a function dispatched twice keeping its first
/// place and its last id, as a dict keeps them.
fn lanes(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for m in DISPATCH.finditer(text) {
        let (id, func) = (m.g(1).to_string(), m.g(2).to_string());
        match out.iter_mut().find(|(f, _)| *f == func) {
            Some(entry) => entry.1 = id,
            None => out.push((func, id)),
        }
    }
    out
}

/// The physical lines strictly inside `func`'s body, numbered from 1.
fn body_of(lines: &[&str], func: &str) -> Option<Numbered> {
    let opener = Re::new(
        &format!(r"^{}\(\)\s*\{{\s*$", pyre::escape(func)),
        pyre::NONE,
    );
    let mut start = None;
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        let Some(first) = start else {
            if opener.match_(line).is_some() {
                start = Some(n);
            }
            continue;
        };
        if CLOSING_BRACE.match_(line).is_some() {
            return Some(
                (first + 1..n)
                    .map(|k| (k, lines[k - 1].to_string()))
                    .collect(),
            );
        }
    }
    None
}

/// Continuations joined, comment lines dropped, blank lines dropped.
fn logical(body: &[(usize, String)]) -> Numbered {
    let mut out = Vec::new();
    let mut buf: Option<String> = None;
    let mut at = 0;
    for (n, line) in body {
        if buf.is_none() && py::lstrip(line).starts_with('#') {
            continue;
        }
        let mut joined = match buf.take() {
            None => {
                at = *n;
                line.clone()
            }
            Some(head) => format!("{head} {}", py::strip(line)),
        };
        if py::rstrip(&joined).ends_with('\\') {
            let kept = py::rstrip(&joined);
            joined = kept[..kept.len() - 1].to_string();
            buf = Some(joined);
            continue;
        }
        if !py::strip(&joined).is_empty() {
            out.push((at, joined));
        }
    }
    if let Some(rest) = buf {
        if !py::strip(&rest).is_empty() {
            out.push((at, rest));
        }
    }
    out
}

/// One `_runci_leg` line read: its name, its dependencies, its command and what is wrong with it.
struct ParsedLeg {
    name: String,
    deps: Vec<String>,
    cmd: Vec<String>,
    problem: &'static str,
}

fn parse_leg(line: &str) -> ParsedLeg {
    let words: Vec<String> = py::split_ws(line).into_iter().map(str::to_string).collect();
    let leg = |name: &str, deps: Vec<String>, cmd: Vec<String>, problem| ParsedLeg {
        name: name.to_string(),
        deps,
        cmd,
        problem,
    };
    if words.len() < 2 {
        return leg("", Vec::new(), Vec::new(), "names no leg");
    }
    let name = words[1].as_str();
    let mut i = 2;
    let mut deps = Vec::new();
    if words.get(i).map(String::as_str) == Some("--after") {
        match words.get(i + 1) {
            None => return leg(name, Vec::new(), Vec::new(), "`--after` names no leg"),
            Some(after) if after == "--" => {
                return leg(name, Vec::new(), Vec::new(), "`--after` names no leg")
            }
            Some(after) => deps = after.split(',').map(str::to_string).collect(),
        }
        i += 2;
    }
    if words.get(i).map(String::as_str) != Some("--") {
        return leg(name, deps, Vec::new(), "has no `--` before its command");
    }
    let cmd: Vec<String> = words[i + 1..].to_vec();
    if cmd.is_empty() {
        return leg(name, deps, Vec::new(), "names no command");
    }
    leg(name, deps, cmd, "")
}

/// The gate module a leg's command runs, by either spelling of a gate.
fn gate_module(cmd: &[String]) -> Option<String> {
    match cmd {
        [python, script, ..] if python == "python3" => {
            SCRIPT_GATE.match_(script).map(|m| m.g(1).to_string())
        }
        [bash, entry, module, ..] if bash == "bash" && entry == WZ_VERIFY => {
            MODULE.is_match(module).then(|| module.clone())
        }
        _ => None,
    }
}

fn stop_gate_modules(code: &[(usize, String)]) -> Vec<(usize, String)> {
    code.iter()
        .filter_map(|(n, line)| {
            let m = GATE_CMD.match_(line).or_else(|| WIRED_CMD.match_(line))?;
            STOP_GUARD.is_match(line).then(|| (*n, m.g(1).to_string()))
        })
        .collect()
}

fn first_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Whether `target` is among `deps` or what they lean on.
fn reaches(deps: &[String], target: &str, deps_of: &BTreeMap<String, Vec<String>>) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<String> = deps.to_vec();
    while let Some(dep) = stack.pop() {
        if dep == target {
            return true;
        }
        if !seen.insert(dep.clone()) {
            continue;
        }
        if let Some(more) = deps_of.get(&dep) {
            stack.extend(more.iter().cloned());
        }
    }
    false
}

/// The findings for one ledger lane, and its leg count.
fn check_ledger(lane: &str, code: &[(usize, String)]) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let opens: Vec<&(usize, String)> = code
        .iter()
        .filter(|(_, l)| OPEN.match_(l).is_some())
        .collect();
    if opens.len() != 1 {
        out.push(format!(
            "Layer {lane}: {} `_runci_legs_open` lines; a lane opens its ledger once",
            opens.len()
        ));
    }
    let open_at = opens.first().map_or(0, |(n, _)| *n);
    if let Some((n, l)) = opens.first() {
        let words = py::split_ws(l);
        if words.len() < 2 || words[1] != lane {
            let got = words.get(1).copied().unwrap_or("nothing");
            out.push(format!(
                "Layer {lane} (line {n}): the ledger is opened for `{got}`; `run_layer` reads \
                 the verdict under `{lane}`"
            ));
        }
        if !GUARDED_OPEN.is_match(l) {
            out.push(format!(
                "Layer {lane} (line {n}): `_runci_legs_open` without `|| return 1`; a refused \
                 open would leave the legs writing into another ledger"
            ));
        }
    }
    if code.last().map(|(_, l)| py::strip(l)) != Some(CLOSE_BARE) {
        let last = code.last().map_or("nothing", |(_, l)| py::strip(l));
        out.push(format!(
            "Layer {lane}: its last command is `{}`, not `{CLOSE_BARE}`; the lane returns what \
             the close returns",
            first_chars(last, 60)
        ));
    }
    let mut declared: Vec<String> = Vec::new();
    let mut deps_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (n, l) in code {
        if LEG.match_(l).is_none() {
            continue;
        }
        let leg = parse_leg(l);
        let name = leg.name.as_str();
        let at = format!("Layer {lane} (line {n}) leg `{name}`");
        if *n < open_at || opens.is_empty() {
            out.push(format!("{at}: runs before the ledger is open"));
        }
        if !leg.problem.is_empty() {
            out.push(format!("{at}: {}", leg.problem));
            declared.push(leg.name.clone());
            continue;
        }
        if !name.contains('$') {
            if LEG_NAME.match_(name).is_none() {
                out.push(format!("{at}: the name is not [a-z0-9][a-z0-9._-]*"));
            }
            if declared.iter().any(|d| d == name) {
                out.push(format!("{at}: the name is declared twice"));
            }
        }
        for dep in &leg.deps {
            if !declared.contains(dep) {
                out.push(format!(
                    "{at}: depends on `{dep}`, which is not a leg declared before it"
                ));
            }
        }
        if let Some(module) = gate_module(&leg.cmd) {
            let selftest = format!("{module}.selftest");
            if name != selftest
                && declared.contains(&selftest)
                && !reaches(&leg.deps, &selftest, &deps_of)
            {
                out.push(format!(
                    "{at}: runs `{module}` and does not lean on `{selftest}`, declared above \
                     it; a gate that fails its own fixtures grades nothing"
                ));
            }
        }
        declared.push(leg.name.clone());
        deps_of.insert(leg.name.clone(), leg.deps.clone());
    }
    for (n, module) in stop_gate_modules(code) {
        out.push(format!(
            "Layer {lane} (line {n}): `{module} ... || return 1` inside a ledger lane; make it \
             a leg"
        ));
    }
    if declared.is_empty() {
        out.push(format!("Layer {lane}: opens a ledger and declares no leg"));
    }
    (out, declared.len())
}

/// The findings and the summary for one run-ci.sh text.
pub fn grade(text: &str, baseline: &BTreeMap<String, String>) -> (Vec<String>, String) {
    let mut findings = Vec::new();
    let table = lanes(text);
    if table.is_empty() {
        return (
            vec![
                "the dispatch table has no `run_layer <id> <fn> || overall=1` line; this gate \
                 has no population"
                    .to_string(),
            ],
            String::new(),
        );
    }
    let lines: Vec<&str> = text.split('\n').collect();
    for func in [
        "_runci_legs_open",
        "_runci_leg",
        "_runci_legs_close",
        "_runci_legs_settle",
    ] {
        let defined = Re::new(&format!(r"^{}\(\)\s*\{{", pyre::escape(func)), pyre::M);
        if !defined.is_match(text) {
            findings.push(format!("`{func}()` is not defined in the script"));
        }
    }
    let settles = body_of(&lines, "run_layer").map_or(0, |body| {
        body.iter().filter(|(_, l)| SETTLE.is_match(l)).count()
    });
    if settles < 2 {
        findings.push(
            "`run_layer` does not settle the leg ledger on both of its paths; a lane that \
             returned with its ledger open, or returned 0 over a red one, would pass"
                .to_string(),
        );
    }
    let numbered: Numbered = lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect();
    for (n, l) in logical(&numbered) {
        if RETURN_TRAP.match_(&l).is_some() {
            findings.push(format!(
                "line {n}: a `RETURN` trap; `run_layer` runs a lane with functrace on, so it \
                 fires as every function the lane calls returns, each leg among them, and \
                 outlives the lane; make the files with `_runci_lane_mktemp`, which `run_layer` \
                 removes after the lane"
            ));
        }
    }
    let (mut ledger_lanes, mut legs) = (0, 0);
    let mut positive: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let ids: BTreeSet<&str> = table.iter().map(|(_, id)| id.as_str()).collect();
    let mut by_lane: Vec<&(String, String)> = table.iter().collect();
    by_lane.sort_by(|a, b| a.1.cmp(&b.1));
    for (func, lane) in by_lane {
        let Some(body) = body_of(&lines, func) else {
            findings.push(format!(
                "Layer {lane}: `{func}` is dispatched and not defined"
            ));
            continue;
        };
        let code = logical(&body);
        if code.iter().any(|(_, l)| OPEN.match_(l).is_some()) {
            ledger_lanes += 1;
            let (got, count) = check_ledger(lane, &code);
            findings.extend(got);
            legs += count;
            continue;
        }
        for (n, l) in &code {
            if LEG.match_(l).is_some() {
                findings.push(format!(
                    "Layer {lane} (line {n}): `_runci_leg` in a lane with no ledger; nothing \
                     records its verdict"
                ));
            }
        }
        let mods: BTreeSet<String> = stop_gate_modules(&code)
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        if mods.len() >= 2 {
            positive.insert(lane.clone(), mods.into_iter().collect());
        }
    }
    if ledger_lanes == 0 {
        findings.push(
            "no dispatched lane opens a leg ledger; either the reader drifted from the script or \
             the mechanism left it"
                .to_string(),
        );
    }
    for (lane, mods) in &positive {
        if !baseline.contains_key(lane) {
            findings.push(format!(
                "Layer {lane}: its stop-at-first legs run {} independent gates ({}), so the \
                 first red hides the rest; put the lane on the leg ledger",
                mods.len(),
                mods.join(", ")
            ));
        }
    }
    for lane in baseline.keys() {
        if !ids.contains(lane.as_str()) {
            findings.push(format!(
                "BASELINE names `{lane}`, which the dispatch table does not"
            ));
        } else if !positive.contains_key(lane) {
            findings.push(format!(
                "BASELINE names `{lane}`, which no longer stops between independent gates; \
                 take it out of the list"
            ));
        }
    }
    let carried = positive
        .keys()
        .filter(|l| baseline.contains_key(*l))
        .count();
    let summary = format!(
        "{} lane(s), {ledger_lanes} on the leg ledger with {legs} leg(s), {} stopping between \
         independent gates ({carried} in BASELINE)",
        table.len(),
        positive.len()
    );
    (findings, summary)
}

fn baseline_rows() -> BTreeMap<String, String> {
    BASELINE
        .iter()
        .map(|(lane, why)| (lane.to_string(), why.to_string()))
        .collect()
}

/// The script's `check` over a tree.
fn check_with(corpus: &Corpus, root: &Path) -> Report {
    let path = root.join(RUN_CI);
    let shown = path.display();
    let text = match corpus.text(RUN_CI) {
        Ok(Some(text)) => py::universal_newlines(text),
        Ok(None) => {
            return Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {shown}: [Errno 2] No such file or \
                 directory: '{shown}'"
            ))
        }
        Err(e) => {
            return Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {shown}: {e}"
            ))
        }
    };
    let (findings, summary) = grade(&text, &baseline_rows());
    let mut report = Report::default();
    for finding in &findings {
        report.err(format!("  runci-leg-ledger: FAIL -- {finding}"));
    }
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!("  runci-leg-ledger: OK ({summary})"));
    report
}

// ── the selftest ────────────────────────────────────────────────────────────

const RUNTIME: &str = concat!(
    "_runci_legs_open() {\n    :\n}\n",
    "_runci_leg() {\n    :\n}\n",
    "_runci_legs_close() {\n    :\n}\n",
    "_runci_legs_settle() {\n    :\n}\n",
    "run_layer() {\n",
    "    if \"$@\"; then\n",
    "        _runci_legs_settle \"$name\" 0 || return 1\n",
    "    else\n",
    "        _runci_legs_settle \"$name\" \"$rc\" || true\n",
    "    fi\n",
    "}\n",
);

const LEDGER: &str = concat!(
    "layer_a() {\n",
    "    command -v python3 >/dev/null 2>&1 || return 1\n",
    "    _runci_legs_open A || return 1\n",
    "    # a comment between legs\n",
    "    _runci_leg one.selftest -- python3 scripts/lib/one.py --selftest\n",
    "    _runci_leg one --after one.selftest -- python3 scripts/lib/one.py --check\n",
    "    _runci_leg build -- _a_build\n",
    "    _runci_leg one.measure --after one.selftest,build -- \\\n",
    "        python3 scripts/lib/one.py measure\n",
    "    _runci_leg one.settle --after one.measure -- python3 scripts/lib/one.py settle\n",
    "    _runci_leg two -- python3 scripts/lib/two.py >/dev/null\n",
    "    _runci_legs_close\n",
    "}\n",
);

const STOPPER: &str = concat!(
    "layer_b() {\n",
    "    python3 scripts/lib/three.py --selftest || return 1\n",
    "    python3 scripts/lib/three.py || return 1\n",
    "    return 0\n",
    "}\n",
);

const DISPATCH_TABLE: &str = "run_layer A layer_a || overall=1\nrun_layer B layer_b || overall=1\n";

fn fixture(ledger: &str, stopper: &str, dispatch: &str) -> String {
    format!("{RUNTIME}{ledger}{stopper}{dispatch}")
}

/// One arm: its label, the text, the finding it must produce (none: no finding at all) and the
/// baseline it is graded with.
struct Arm {
    label: &'static str,
    text: String,
    needle: Option<&'static str>,
    baseline: &'static [&'static str],
}

fn arms() -> Vec<Arm> {
    let clean = fixture(LEDGER, STOPPER, DISPATCH_TABLE);
    let arm = |label, text: String, needle| Arm {
        label,
        text,
        needle,
        baseline: &[],
    };
    let wired = clean.replace(
        "python3 scripts/lib/one.py",
        "bash scripts/wz-verify.sh one",
    );
    let two_gates = clean.replace(
        "python3 scripts/lib/three.py || return 1",
        "python3 scripts/lib/five.py || return 1",
    );
    vec![
        // The transitive arm is part of the clean control: `one.settle` reaches
        // `one.selftest` only through `one.measure`.
        arm(
            "a clean ledger lane and a one-gate stopper pass",
            clean.clone(),
            None,
        ),
        arm(
            "the open names another lane",
            clean.replace("_runci_legs_open A ||", "_runci_legs_open B ||"),
            Some("the ledger is opened for `B`"),
        ),
        arm(
            "the open is not guarded",
            clean.replace("_runci_legs_open A || return 1", "_runci_legs_open A"),
            Some("without `|| return 1`"),
        ),
        arm(
            "the ledger is opened twice",
            clean.replacen(
                "    _runci_legs_close\n}\n",
                "    _runci_legs_open A || return 1\n    _runci_legs_close\n}\n",
                1,
            ),
            Some("2 `_runci_legs_open` lines"),
        ),
        arm(
            "the lane does not end on the close",
            clean.replacen(
                "    _runci_legs_close\n}\n",
                "    _runci_legs_close\n    return 0\n}\n",
                1,
            ),
            Some("not `_runci_legs_close`"),
        ),
        arm(
            "a leg before the open",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    _runci_leg early -- true\n    _runci_legs_open A || return 1\n",
            ),
            Some("runs before the ledger is open"),
        ),
        arm(
            "a leg name outside the alphabet",
            clean.replace("_runci_leg build --", "_runci_leg Build --"),
            Some("the name is not"),
        ),
        arm(
            "a leg a loop names by its variable",
            clean.replacen(
                "    _runci_legs_close\n",
                "    for p in x y; do\n        _runci_leg \"$p\" -- _a_build \"$p\"\n    done\n    _runci_legs_close\n",
                1,
            ),
            None,
        ),
        arm(
            "a leg a loop names by its variable, before the open",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    for p in x; do\n        _runci_leg \"$p\" -- true\n    done\n    _runci_legs_open A || return 1\n",
            ),
            Some("runs before the ledger is open"),
        ),
        arm(
            "a leg name declared twice",
            clean.replace("_runci_leg two --", "_runci_leg build --"),
            Some("declared twice"),
        ),
        arm(
            "a dependency that is not declared",
            clean.replace("--after one.measure --", "--after one.measured --"),
            Some("depends on `one.measured`"),
        ),
        arm(
            "a dependency declared after its dependent",
            clean.replace("_runci_leg build -- _a_build\n", "").replace(
                "    _runci_legs_close\n",
                "    _runci_leg build -- _a_build\n    _runci_legs_close\n",
            ),
            Some("depends on `build`"),
        ),
        arm(
            "no `--` before the command",
            clean.replace("_runci_leg build -- _a_build", "_runci_leg build _a_build"),
            Some("has no `--`"),
        ),
        arm(
            "no command",
            clean.replace("_runci_leg build -- _a_build", "_runci_leg build --"),
            Some("names no command"),
        ),
        arm(
            "a grade that does not lean on its own selftest",
            clean.replace(
                "--after one.selftest -- python3 scripts/lib/one.py --check",
                "-- python3 scripts/lib/one.py --check",
            ),
            Some("does not lean on `one.selftest`"),
        ),
        arm(
            "a stop-at-first gate inside a ledger lane",
            clean.replacen(
                "    _runci_legs_close\n",
                "    python3 scripts/lib/four.py || return 1\n    _runci_legs_close\n",
                1,
            ),
            Some("`four ... || return 1` inside a ledger lane"),
        ),
        arm(
            "a ledger lane whose gate runs through the entry point of the ported gates",
            wired.clone(),
            None,
        ),
        arm(
            "a ported gate's grade that does not lean on its own selftest",
            wired.replace(
                "--after one.selftest -- bash scripts/wz-verify.sh one --check",
                "-- bash scripts/wz-verify.sh one --check",
            ),
            Some("does not lean on `one.selftest`"),
        ),
        arm(
            "a stop-at-first ported gate inside a ledger lane",
            clean.replacen(
                "    _runci_legs_close\n",
                "    bash scripts/wz-verify.sh four || return 1\n    _runci_legs_close\n",
                1,
            ),
            Some("`four ... || return 1` inside a ledger lane"),
        ),
        arm(
            "two independent gates, one of them ported, that stop at the first red",
            clean.replace(
                "python3 scripts/lib/three.py || return 1",
                "bash scripts/wz-verify.sh five || return 1",
            ),
            Some("run 2 independent gates"),
        ),
        arm(
            "one gate run by both spellings is one gate",
            clean.replace(
                "python3 scripts/lib/three.py || return 1",
                "bash scripts/wz-verify.sh three || return 1",
            ),
            None,
        ),
        arm(
            "a leg in a lane with no ledger",
            clean.replacen(
                "    return 0\n}\n",
                "    _runci_leg x -- true\n    return 0\n}\n",
                1,
            ),
            Some("in a lane with no ledger"),
        ),
        arm(
            "two independent gates that stop at the first red",
            two_gates.clone(),
            Some("run 2 independent gates"),
        ),
        Arm {
            baseline: &["B"],
            ..arm("the same lane, carried in BASELINE", two_gates, None)
        },
        Arm {
            baseline: &["B"],
            ..arm(
                "a BASELINE lane that stopped matching",
                clean.clone(),
                Some("no longer stops between independent"),
            )
        },
        Arm {
            baseline: &["Q"],
            ..arm(
                "a BASELINE lane that is not dispatched",
                clean.clone(),
                Some("which the dispatch table does not"),
            )
        },
        arm(
            "a RETURN trap in a leg's function",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    _a_build() {\n        trap \"rm -f '$f'\" RETURN\n    }\n    _runci_legs_open A || return 1\n",
            ),
            Some("a `RETURN` trap"),
        ),
        arm(
            "a RETURN trap among other signals, continued onto a second line",
            clean.replace(
                "    return 0\n}\n",
                "    trap 'rm -f x' \\\n        EXIT RETURN\n    return 0\n}\n",
            ),
            Some("a `RETURN` trap"),
        ),
        arm(
            "a reset, an EXIT trap and a comment that names the trap pass",
            clean.replace(
                "    return 0\n}\n",
                "    # not a trap \"x\" RETURN\n    trap - RETURN\n    ( trap 'echo $BASHPID' EXIT; true )\n    return 0\n}\n",
            ),
            None,
        ),
        arm(
            "a ledger with no leg",
            fixture(
                "layer_a() {\n    _runci_legs_open A || return 1\n    _runci_legs_close\n}\n",
                STOPPER,
                DISPATCH_TABLE,
            ),
            Some("declares no leg"),
        ),
        arm(
            "run_layer that does not settle the ledger",
            clean.replace("_runci_legs_settle \"$name\" 0 || return 1", "true"),
            Some("does not settle the leg ledger"),
        ),
        arm(
            "the ledger's entry point missing",
            clean.replace("_runci_leg() {\n    :\n}\n", ""),
            Some("`_runci_leg()` is not defined"),
        ),
        arm(
            "a dispatched lane that is not defined",
            format!("{clean}run_layer C layer_c || overall=1\n"),
            Some("`layer_c` is dispatched and not defined"),
        ),
        arm(
            "an empty dispatch table (population zero)",
            fixture(LEDGER, STOPPER, ""),
            Some("has no population"),
        ),
        arm(
            "no ledger lane at all (population zero)",
            fixture("layer_a() {\n    true\n}\n", STOPPER, DISPATCH_TABLE),
            Some("no dispatched lane opens"),
        ),
    ]
}

/// Whether an arm behaves as claimed, and what it found.
fn behaves(arm: &Arm) -> (bool, Vec<String>) {
    let baseline = arm
        .baseline
        .iter()
        .map(|lane| (lane.to_string(), "why".to_string()))
        .collect();
    let (findings, _) = grade(&arm.text, &baseline);
    let ok = match arm.needle {
        None => findings.is_empty(),
        Some(needle) => findings.iter().any(|f| f.contains(needle)),
    };
    (ok, findings)
}

fn selftest() -> Report {
    let mut report = Report::default();
    let (mut ran, mut bad) = (0, 0);
    for arm in arms() {
        ran += 1;
        let (ok, findings) = behaves(&arm);
        report.out(format!(
            "  {}  {}",
            if ok { "ok " } else { "BAD" },
            arm.label
        ));
        if !ok {
            let want = arm.needle.map_or("no finding".to_string(), py_str);
            report.out(format!(
                "        want {want}; got {}",
                py_str_list(&findings)
            ));
            bad += 1;
        }
    }
    report.out(format!(
        "runci-leg-ledger selftest: {}/{ran} arm(s) behaved as claimed",
        ran - bad
    ));
    report.code = u8::from(bad > 0);
    report
}

/// The gate.
pub struct RunciLegLedgerGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RunciLegLedgerGate;

impl Gate for RunciLegLedgerGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify runci_leg_ledger_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check_with(corpus, cx.root()),
            Err(e) => Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {}: {e}",
                cx.root().join(RUN_CI).display()
            )),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--check" => self.check(cx),
            [one] if one == "--selftest" => selftest(),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err("usage: wz-verify runci_leg_ledger_gate --check | --selftest");
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_selftest_arm_behaves_as_claimed() {
        let all = arms();
        assert_eq!(all.len(), 35);
        for arm in &all {
            let (ok, findings) = behaves(arm);
            assert!(ok, "{}: {findings:?}", arm.label);
        }
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .ends_with("runci-leg-ledger selftest: 35/35 arm(s) behaved as claimed\n"));
        assert!(report.stdout.starts_with(
            "  ok   a clean ledger lane and a one-gate stopper pass\n  ok   the open names"
        ));
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "runci_leg_ledger_gate");
    }

    #[test]
    fn the_clean_fixture_counts_its_lanes_and_legs() {
        let (findings, summary) =
            grade(&fixture(LEDGER, STOPPER, DISPATCH_TABLE), &BTreeMap::new());
        assert_eq!(findings, Vec::<String>::new());
        assert_eq!(
            summary,
            "2 lane(s), 1 on the leg ledger with 6 leg(s), 0 stopping between independent gates \
             (0 in BASELINE)"
        );
    }

    #[test]
    fn a_leg_line_is_read_word_by_word() {
        let leg = parse_leg("_runci_leg a --after b,c -- python3 scripts/lib/m.py --check");
        assert_eq!((leg.name.as_str(), leg.problem), ("a", ""));
        assert_eq!(leg.deps, vec!["b", "c"]);
        assert_eq!(gate_module(&leg.cmd).as_deref(), Some("m"));
        let ported = parse_leg("_runci_leg a -- bash scripts/wz-verify.sh m --check");
        assert_eq!(gate_module(&ported.cmd).as_deref(), Some("m"));
        for cmd in [
            "_runci_leg a -- bash scripts/wz-verify.sh",
            "_runci_leg a -- bash scripts/other.sh m",
            "_runci_leg a -- bash scripts/wz-verify.sh m.py",
        ] {
            assert_eq!(gate_module(&parse_leg(cmd).cmd), None, "{cmd}");
        }
        assert_eq!(parse_leg("_runci_leg").problem, "names no leg");
        assert_eq!(
            parse_leg("_runci_leg a --after").problem,
            "`--after` names no leg"
        );
        assert_eq!(
            parse_leg("_runci_leg a --after --").problem,
            "`--after` names no leg"
        );
        assert_eq!(
            logical(&[
                (1, "  a \\".to_string()),
                (2, "   b".to_string()),
                (3, "  # c".to_string()),
                (4, "   ".to_string()),
                (5, "d \\".to_string()),
            ]),
            vec![(1, "  a  b".to_string()), (5, "d ".to_string())]
        );
    }

    #[test]
    fn the_tree_is_reported_on_its_streams() {
        let root = Path::new("/nonexistent");
        let missing = check_with(&Corpus::in_memory(Vec::<(&str, &str)>::new()), root);
        assert_eq!(missing.code, 1);
        assert_eq!(
            missing.stderr,
            "  runci-leg-ledger: FAIL -- cannot read /nonexistent/scripts/run-ci.sh: [Errno 2] No \
             such file or directory: '/nonexistent/scripts/run-ci.sh'\n"
        );
        // The tree's own BASELINE names lanes a fixture does not dispatch.
        let text = fixture(LEDGER, STOPPER, DISPATCH_TABLE);
        let report = check_with(&Corpus::in_memory([(RUN_CI, text.as_str())]), root);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        assert_eq!(
            report.stderr,
            concat!(
                "  runci-leg-ledger: FAIL -- BASELINE names `C1cc`, which the dispatch table does not\n",
                "  runci-leg-ledger: FAIL -- BASELINE names `C1st`, which the dispatch table does not\n",
                "  runci-leg-ledger: FAIL -- BASELINE names `Z`, which the dispatch table does not\n",
            )
        );
        let dispatched = format!(
            "{text}layer_c1cc() {{\n    python3 scripts/lib/p.py || return 1\n    python3 scripts/lib/q.py || return 1\n}}\n\
             layer_c1st() {{\n    python3 scripts/lib/p.py || return 1\n    python3 scripts/lib/q.py || return 1\n}}\n\
             layer_z() {{\n    python3 scripts/lib/p.py || return 1\n    python3 scripts/lib/q.py || return 1\n}}\n\
             run_layer C1cc layer_c1cc || overall=1\nrun_layer C1st layer_c1st || overall=1\n\
             run_layer Z layer_z || overall=1\n"
        );
        let report = check_with(&Corpus::in_memory([(RUN_CI, dispatched.as_str())]), root);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "  runci-leg-ledger: OK (5 lane(s), 1 on the leg ledger with 6 leg(s), 3 stopping \
             between independent gates (3 in BASELINE))\n"
        );
    }

    #[test]
    fn the_argv_must_be_one_mode_alone() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--check", "--selftest"], vec!["--chec"]] {
            let argv: Vec<String> = argv.into_iter().map(str::to_string).collect();
            let report = RunciLegLedgerGate.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify runci_leg_ledger_gate --check | --selftest\n"
            );
        }
        let selftest = RunciLegLedgerGate.main(&cx, &["--selftest".to_string()]);
        assert_eq!(selftest.code, 0);
        let check = RunciLegLedgerGate.main(&cx, &["--check".to_string()]);
        assert_eq!(check.code, 1);
        assert!(check.stderr.starts_with(
            "  runci-leg-ledger: FAIL -- cannot read /nonexistent/scripts/run-ci.sh: "
        ));
    }
}
