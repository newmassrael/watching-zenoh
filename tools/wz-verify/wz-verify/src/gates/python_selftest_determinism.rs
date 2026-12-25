// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `python-selftest-determinism`: a Python selftest ends the same and says the same when it is run
//! twice, under two hash seeds and two temporary directories; one that does not is a row of its
//! table, with its reason.
//!
//! The gate Layer C0det of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! python_selftest_determinism --check`. It is the port of the script of the same name, whose
//! population it gave byte for byte; that script is deleted, and the rule is this file's. The
//! design is `docs/deterministic-tests.md` (section 9).
//!
//! # The rule
//!
//! The population is every tracked `.py` file below `scripts/` whose code reads `--selftest` from
//! its command line, read for the shape that takes it (`ARMS`). An `add_argument` is read through
//! a name the file assigns once, and through a loop that adds what it runs over: its iterable a
//! literal written there or named once, its target a name or a tuple, aliased in its body. A file
//! that carries the constant in no such shape is a finding that says why (the loop that adds what
//! this cannot read, or that runs over the constant and adds something else), and one that does
//! not parse is a member whose runs fail. Each member
//! runs as `python3 <file> --selftest` from the root, twice: with `PYTHONHASHSEED=0` and `TMPDIR` a
//! fresh directory, then with `PYTHONHASHSEED=1` and another. The runs are compared on their exit
//! codes and both texts, each run's `TMPDIR` written as one token and each entry below it by its
//! order of appearance: SAME, NONDETERMINISTIC (the first line that differs is shown), NOT-MEASURED
//! (both exit 2, the status by which a selftest says it gives no verdict on this machine), FAILING
//! (both exit non-zero otherwise) or STALLED (a run passed the stall guard, which judges nothing).
//! `docs/deterministic-tests/python-nondeterministic.tsv` holds a row, with its reason, for each
//! member known to differ; an untabled difference, a stale row, a row that does not read, a member
//! not measured, a failing or stalled member and a population of none are findings.
//!
//! A member runs in the environment `GIVEN` names and nothing else of this process's, and the
//! stall guard counts the run's own time (`wz_corpus::own_time`): neither what started the gate
//! nor how busy the machine is says what a selftest is.
//!
//! # Differences from the script
//!
//! 1. A file is parsed by `wz_corpus::pyparse` (CPython 3.12's grammar) where the script uses
//!    the interpreter that runs it; a file that only another grammar accepts is read differently.
//! 2. A file that is not UTF-8 is read with replacement characters, as the script reads it, but a
//!    byte the corpus cannot read ends the run with `python-selftest-determinism: FAIL -- <why>`
//!    on stderr, exit 1.
//! 3. The members run under the `python3` the `PATH` names, where the script runs them under the
//!    interpreter that runs it; a `python3` that cannot be started ends the run with
//!    `python-selftest-determinism: FAIL -- <why>`, exit 1. A stalled run's process group is
//!    ended by `kill -KILL`, where the script calls `killpg`.
//! 4. A failing row of the selftest prints `got` and `want` in Rust's debug form, where the
//!    script prints Python's `repr`, and a failing population row prints neither.
//! 5. A finding quotes a loop's iterable and the arguments it adds as the file writes them
//!    (`ast.get_source_segment`), where the script prints `ast.unparse` of them.
//! 6. The members run side by side, as many at once as the machine runs, each member's two runs
//!    one after the other; the script runs one member at a time. The verdicts are printed in
//!    path order either way, once every member has run; each member's verdict and seconds also
//!    go to stderr the moment it ends, and the report names the slowest members.
//! 7. The script ran every member each time, and so does `--check`, the form the hosted night
//!    runs. `--member <path>` runs one member against its row, the form a check unit of the fleet
//!    runs (bx RFC 0020): the fleet keeps a unit's pass under what the member's selftest reads and
//!    the interpreter the unit names (`--python`), and answers an unchanged member from it on any
//!    machine, so no verdict is kept here. `--table` judges the table against the population and
//!    runs nothing. `--units` prints the units of both, each member's kept under the paths the
//!    planner reads its selftest reading in the work tree (`Digester::program_inputs`) and the
//!    table; no commit is read.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, OnceLock};
use std::time::{Duration, Instant};

use regex::Regex;
use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{Tree, C, K};
use wz_corpus::hold;
use wz_corpus::own_time::{pace, OwnTime};
use wz_corpus::trace::{Outside, CLOCK};
use wz_corpus::Corpus;
use wz_corpus::{py, pyparse};

use serde_json::{json, Value};
use wz_plan::digest::Digester;
use wz_plan::runci_plan::Env;

#[cfg(test)]
use crate::gate::LaneRun;
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "python3, the selftests it runs and the kill that ends a stalled one",
        "the clock",
        "the location of the tree",
        "the variables a member's run is given",
    ],
};

/// What of this process's environment a member's run is given ([`GIVEN`]).
const GIVEN_READ: &str = "the variables a member's run is given";

/// The variables of this process's environment a member's run is given: where its user and its
/// tools are, the words of the language, and (`GIVEN_PREFIXES`) what this tree's own variables say
/// and what of the machine the run may take. Any other is the caller's own business (a hook's
/// `GIT_DIR`, what `cargo test` or a hosted job adds), and a selftest that followed it would be
/// another selftest under another caller.
const GIVEN: &[&str] = &[
    "CARGO_HOME",
    "CARGO_NET_OFFLINE",
    "HOME",
    "JAVA_HOME",
    "LANG",
    "LANGUAGE",
    "LOGNAME",
    "PATH",
    "PYTHONDONTWRITEBYTECODE",
    "PYTHONPYCACHEPREFIX",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "SHELL",
    "TZ",
    "USER",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];
const GIVEN_PREFIXES: &[&str] = &["BX_GRANT_", "GIT_CONFIG_", "LC_", "WZ_"];

/// Whether `names` or `prefixes` holds `name`.
fn named(name: &str, names: &[&str], prefixes: &[&str]) -> bool {
    names.contains(&name) || prefixes.iter().any(|prefix| name.starts_with(prefix))
}

/// What a member's run is given of the environment `vars` (`GIVEN`), by name.
fn given(vars: impl Iterator<Item = (OsString, OsString)>) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vars
        .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
        .filter(|(name, _)| named(name, GIVEN, GIVEN_PREFIXES))
        .collect();
    out.sort();
    out
}

const SCOPE: &str = "scripts";
const SELFTEST: &str = "--selftest";

/// The shapes that read the constant from a command line, in the order they are reported.
const ARMS: [&str; 4] = ["argparse", "compare", "dispatch", "match"];

/// How a file's code reads the constant.
#[derive(Debug, PartialEq, Eq)]
enum Arm {
    /// The first shape of `ARMS` that reads it.
    Read(&'static str),
    /// The file does not parse: a member, whose runs fail.
    Unparsed,
    /// The code carries the constant in no shape this reads.
    Unread,
}

fn is_flag(tree: &Tree, id: usize) -> bool {
    matches!(tree.kind(id), K::Constant(C::Str(s)) if s == SELFTEST)
}

/// The constant itself, or a list, tuple or set literal holding it.
fn holds_flag(tree: &Tree, id: usize) -> bool {
    if is_flag(tree, id) {
        return true;
    }
    match tree.kind(id) {
        K::List { elts, .. } | K::Tuple { elts, .. } | K::Set(elts) => {
            elts.iter().any(|&e| is_flag(tree, e))
        }
        _ => false,
    }
}

/// An `add_argument` call one of whose positional arguments `reads` holds.
fn adds_argument(tree: &Tree, id: usize, reads: impl Fn(usize) -> bool) -> bool {
    matches!(tree.kind(id), K::Call { func, args, .. }
        if matches!(tree.kind(*func), K::Attribute { attr, .. } if attr == "add_argument")
            && args.iter().any(|&a| reads(a)))
}

/// What a name the file assigns exactly once holds.
#[derive(Clone, Copy)]
enum Bound {
    /// The value of a plain `name = value` (or an annotated one).
    Value(usize),
    /// A target of a loop or a comprehension, whose value is not one expression.
    Loop,
}

/// Each name the file assigns exactly once, by a plain `name = value`, with that value: what a
/// loop's iterable or an argument may be read through. A name assigned twice is none of them, as
/// which value reaches a use is not read here.
fn bindings(tree: &Tree) -> HashMap<&str, Bound> {
    let mut seen: HashMap<&str, Vec<Bound>> = HashMap::new();
    for node in tree.walk(tree.root) {
        match tree.kind(node) {
            K::Assign { targets, value } => {
                for &target in targets {
                    if let K::Name { id, .. } = tree.kind(target) {
                        seen.entry(id.as_str())
                            .or_default()
                            .push(Bound::Value(*value));
                    }
                }
            }
            K::AnnAssign {
                target,
                value: Some(value),
                ..
            } => {
                if let K::Name { id, .. } = tree.kind(*target) {
                    seen.entry(id.as_str())
                        .or_default()
                        .push(Bound::Value(*value));
                }
            }
            K::For {
                target,
                is_async: false,
                ..
            }
            | K::Comprehension { target, .. } => {
                for name in tree.walk(*target) {
                    if let K::Name { id, .. } = tree.kind(name) {
                        seen.entry(id.as_str()).or_default().push(Bound::Loop);
                    }
                }
            }
            _ => {}
        }
    }
    seen.into_iter()
        .filter_map(|(name, values)| match values.as_slice() {
            [one] => Some((name, *one)),
            _ => None,
        })
        .collect()
}

/// `id`, or the value of the name it is, followed through names assigned once.
fn resolved(tree: &Tree, mut id: usize, bound: &HashMap<&str, Bound>) -> usize {
    let mut hops = 0;
    while let K::Name { id: name, .. } = tree.kind(id) {
        if hops >= bound.len() {
            break;
        }
        match bound.get(name.as_str()) {
            Some(Bound::Value(value)) => {
                id = *value;
                hops += 1;
            }
            Some(Bound::Loop) | None => break,
        }
    }
    id
}

/// The names of a loop's target that some element of `iterable`, a literal collection, binds
/// to the constant: the target itself for an element that is it, the place of a tuple target
/// for a tuple element that holds it there. None when `iterable` is no literal collection.
fn flag_names(tree: &Tree, target: usize, iterable: usize) -> Option<BTreeSet<String>> {
    let (K::List { elts, .. } | K::Tuple { elts, .. } | K::Set(elts)) = tree.kind(iterable) else {
        return None;
    };
    let mut names = BTreeSet::new();
    for &element in elts {
        match (tree.kind(target), tree.kind(element)) {
            (K::Name { id, .. }, _) if is_flag(tree, element) => {
                names.insert(id.clone());
            }
            (
                K::Tuple { elts: places, .. } | K::List { elts: places, .. },
                K::Tuple { elts: values, .. } | K::List { elts: values, .. },
            ) if places.len() == values.len() => {
                for (&place, &value) in places.iter().zip(values) {
                    if let K::Name { id, .. } = tree.kind(place) {
                        if is_flag(tree, value) {
                            names.insert(id.clone());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(names)
}

/// `ast.get_source_segment`: the text of the file a node spans.
fn segment(source: &str, tree: &Tree, id: usize) -> String {
    let Some(span) = tree.span(id) else {
        return String::new();
    };
    let lines: Vec<&str> = source.split_inclusive('\n').collect();
    let (first, last) = (span.line as usize, span.end_line as usize);
    let line = |n: usize| {
        n.checked_sub(1)
            .and_then(|i| lines.get(i))
            .map_or(&b""[..], |text| text.as_bytes())
    };
    let (col, end_col) = (span.col as usize, span.end_col as usize);
    let bytes: Vec<u8> = if first == last {
        let text = line(first);
        text[col.min(text.len())..end_col.min(text.len())].to_vec()
    } else {
        let head = line(first);
        let tail = line(last);
        let mut out = head[col.min(head.len())..].to_vec();
        for n in first + 1..last {
            out.extend_from_slice(line(n));
        }
        out.extend_from_slice(&tail[..end_col.min(tail.len())]);
        out
    };
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The name a loop body's `name` was assigned from, followed through its `aliases`.
fn alias_origin<'t>(aliases: &HashMap<&'t str, &'t str>, mut name: &'t str) -> &'t str {
    let mut hops = 0;
    while let Some(&from) = aliases.get(name) {
        if hops > aliases.len() {
            break;
        }
        name = from;
        hops += 1;
    }
    name
}

/// Whether a loop adds the constant as an argument, each value it runs over added once
/// (`for flag in ("--selftest", "--check"): parser.add_argument(flag, ...)`, the iterable
/// written there or named once elsewhere, a tuple target, a name the body aliases to it), and
/// otherwise the reason it is not read, when the loop runs over the constant or adds what it runs
/// over: none for a loop that does neither.
fn loop_reading(
    source: &str,
    tree: &Tree,
    node: usize,
    bound: &HashMap<&str, Bound>,
) -> (bool, Option<String>) {
    let K::For {
        target, iter, body, ..
    } = tree.kind(node)
    else {
        return (false, None);
    };
    let target_names: BTreeSet<&str> = tree
        .walk(*target)
        .into_iter()
        .filter_map(|n| match tree.kind(n) {
            K::Name { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let carrying = flag_names(tree, *target, resolved(tree, *iter, bound));
    let inner: Vec<usize> = body.iter().flat_map(|&stmt| tree.walk(stmt)).collect();
    // A name the body assigns from a carrying name carries what it does.
    let mut aliases: HashMap<&str, &str> = HashMap::new();
    for &n in &inner {
        if let K::Assign { targets, value } = tree.kind(n) {
            if let ([one], K::Name { id: from, .. }) = (targets.as_slice(), tree.kind(*value)) {
                if let K::Name { id: to, .. } = tree.kind(*one) {
                    aliases.insert(to.as_str(), from.as_str());
                }
            }
        }
    }
    let added: Vec<usize> = inner
        .iter()
        .filter(|&&n| adds_argument(tree, n, |_| true))
        .flat_map(|&n| match tree.kind(n) {
            K::Call { args, .. } => args.clone(),
            _ => Vec::new(),
        })
        .collect();
    let names_added: Vec<&str> = added
        .iter()
        .filter_map(|&arg| match tree.kind(arg) {
            K::Name { id, .. } => Some(id.as_str()),
            _ => None,
        })
        .collect();
    let carries = |names: &BTreeSet<String>| {
        names_added
            .iter()
            .any(|&n| names.contains(alias_origin(&aliases, n)))
    };
    if let Some(names) = &carrying {
        if !names.is_empty() && carries(names) {
            return (true, None);
        }
    }
    let at = format!("the loop at line {}", tree.line(node));
    let over = segment(source, tree, *iter);
    match &carrying {
        None if names_added
            .iter()
            .any(|&n| target_names.contains(alias_origin(&aliases, n))) =>
        {
            (
                false,
                Some(format!(
                    "{at} adds what `{over}` holds, which is no literal collection this reads, so \
                 whether it holds {SELFTEST} is not known"
                )),
            )
        }
        Some(names) if !names.is_empty() => {
            let shown: Vec<String> = added
                .iter()
                .map(|&arg| format!("`{}`", segment(source, tree, arg)))
                .collect();
            let shown = if shown.is_empty() {
                "nothing".to_string()
            } else {
                shown.join(", ")
            };
            (
                false,
                Some(format!(
                    "{at} runs over {SELFTEST} and adds {shown}, which it does not take from what \
                     it runs over"
                )),
            )
        }
        _ => (false, None),
    }
}

/// The shapes of `ARMS` in which a tree reads the constant, and the reason each loop near one of
/// them is not read.
fn readings(source: &str, tree: &Tree) -> (Vec<&'static str>, Vec<String>) {
    let mut found = Vec::new();
    let mut reasons = Vec::new();
    let bound = bindings(tree);
    for node in tree.walk(tree.root) {
        let arm = match tree.kind(node) {
            _ if adds_argument(tree, node, |a| is_flag(tree, resolved(tree, a, &bound))) => {
                "argparse"
            }
            K::For {
                is_async: false, ..
            } => match loop_reading(source, tree, node, &bound) {
                (true, _) => "argparse",
                (false, why) => {
                    reasons.extend(why);
                    continue;
                }
            },
            K::Compare {
                left, comparators, ..
            } if std::iter::once(left)
                .chain(comparators)
                .any(|&side| holds_flag(tree, side)) =>
            {
                "compare"
            }
            K::Dict { keys, .. } if keys.iter().flatten().any(|&k| is_flag(tree, k)) => "dispatch",
            K::MatchCase { pattern, .. }
                if tree
                    .walk(*pattern)
                    .into_iter()
                    .any(|p| matches!(tree.kind(p), K::MatchValue(v) if is_flag(tree, *v))) =>
            {
                "match"
            }
            _ => continue,
        };
        if !found.contains(&arm) {
            found.push(arm);
        }
    }
    (found, reasons)
}

/// How a file's code reads `--selftest`, none for code that does not carry it, and for code that
/// carries it in no shape this reads, why: the loops that come near the constant and are not
/// read, or that no shape of `ARMS` takes it.
fn reading_of(source: &str) -> (Option<Arm>, String) {
    let Ok(tree) = pyparse::parse(source) else {
        return (Some(Arm::Unparsed), String::new());
    };
    if !tree.walk(tree.root).into_iter().any(|n| is_flag(&tree, n)) {
        return (None, String::new());
    }
    let (found, reasons) = readings(source, &tree);
    match ARMS.iter().copied().find(|arm| found.contains(arm)) {
        Some(arm) => (Some(Arm::Read(arm)), String::new()),
        None if reasons.is_empty() => (
            Some(Arm::Unread),
            format!("no shape of ARMS ({}) reads it", ARMS.join(", ")),
        ),
        None => (Some(Arm::Unread), reasons.join("; ")),
    }
}

/// How a file's code reads `--selftest`; none for code that does not carry it.
fn arm_of(source: &str) -> Option<Arm> {
    reading_of(source).0
}

/// The members of a population (path and text), and each file that carries the constant in no
/// shape this reads with why, each sorted.
fn members(sources: &[(String, String)]) -> Population {
    let mut sorted: Vec<&(String, String)> = sources.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut member, mut unread) = (Vec::new(), Vec::new());
    for (path, source) in sorted {
        match reading_of(source) {
            (Some(Arm::Unread), why) => unread.push((path.clone(), why)),
            (Some(_), _) => member.push(path.clone()),
            (None, _) => {}
        }
    }
    (member, unread)
}

/// Each member's path, and each file no shape reads with why.
type Population = (Vec<String>, Vec<(String, String)>);

/// The members of the tree, and its files no shape reads: what every form of the gate goes by, so
/// the listing names what the check runs.
fn population(corpus: &Corpus) -> Result<Population, String> {
    Ok(members(&tracked_sources(corpus)?))
}

/// Every tracked `.py` file below `scripts/`, with its text.
fn tracked_sources(corpus: &Corpus) -> Result<Vec<(String, String)>, String> {
    let prefix = format!("{SCOPE}/");
    let mut out = Vec::new();
    for file in corpus.files() {
        let path = file.path();
        if !path.starts_with(&prefix) || !path.ends_with(".py") {
            continue;
        }
        let bytes = file.bytes().map_err(|e| format!("{path}: {e}"))?;
        out.push((
            path.to_string(),
            String::from_utf8_lossy(bytes).into_owned(),
        ));
    }
    Ok(out)
}

fn unread_findings(unread: &[(String, String)]) -> Vec<String> {
    unread
        .iter()
        .map(|(path, why)| {
            format!(
                "`{path}` carries {SELFTEST} in its code and is not read: {why}: add the shape it \
                 uses, or take the constant out"
            )
        })
        .collect()
}

fn list_population(corpus: &Corpus) -> Report {
    let (paths, unread) = match population(corpus) {
        Ok(population) => population,
        Err(e) => return Report::refused(format!("python-selftest-determinism: FAIL -- {e}")),
    };
    let mut report = Report::default();
    for path in &paths {
        report.out(path);
    }
    for f in unread_findings(&unread) {
        report.err(format!("python-selftest-determinism: {f}"));
    }
    report.code = u8::from(!unread.is_empty());
    report
}

/// The fixture files of the script's selftest that its population rows read.
fn fixture_sources() -> Vec<(String, String)> {
    [
        (
            "scripts/lib/a_argparse.py",
            "p.add_argument(\"--selftest\", action=\"store_true\")\n",
        ),
        (
            "scripts/lib/a_loop.py",
            "for flag in (\"--selftest\", \"--check\"):\n    p.add_argument(flag, action=\"store_true\")\n",
        ),
        (
            "scripts/lib/a_loop_other.py",
            "for flag in (\"--selftest\", \"--check\"):\n    p.add_argument(other, action=\"store_true\")\n",
        ),
        (
            "scripts/lib/a_loop_named.py",
            "FLAGS = (\"--selftest\", \"--check\")\nfor flag in FLAGS:\n    p.add_argument(flag)\n",
        ),
        (
            "scripts/lib/a_loop_pairs.py",
            "for name, text in ((\"--selftest\", \"run\"), (\"--check\", \"judge\")):\n    \
             p.add_argument(name, help=text)\n",
        ),
        (
            "scripts/lib/a_loop_alias.py",
            "for flag in (\"--selftest\",):\n    option = flag\n    p.add_argument(option)\n",
        ),
        (
            "scripts/lib/a_loop_unknown.py",
            "import m\nX = \"--selftest\"\nfor flag in m.flags():\n    p.add_argument(flag)\n",
        ),
        (
            "scripts/lib/a_named_flag.py",
            "SELF = \"--selftest\"\np.add_argument(SELF)\n",
        ),
        (
            "scripts/lib/a_named_twice.py",
            "SELF = \"--selftest\"\nSELF = \"--check\"\np.add_argument(SELF)\n",
        ),
        (
            "scripts/lib/a_in.py",
            "import sys\nif \"--selftest\" in sys.argv:\n    pass\n",
        ),
        (
            "scripts/lib/a_list.py",
            "import sys\nif sys.argv[1:] == [\"--selftest\"]:\n    pass\n",
        ),
        (
            "scripts/lib/a_dispatch.py",
            "modes = {\"--check\": 1, \"--selftest\": 2}\n",
        ),
        (
            "scripts/lib/a_match.py",
            "import sys\nmatch sys.argv[1]:\n    case \"--selftest\":\n        pass\n",
        ),
        (
            "scripts/lib/a_comment.py",
            "# run with --selftest\n\"\"\"or --selftest in a docstring\"\"\"\n",
        ),
        (
            "scripts/lib/a_passes.py",
            "import subprocess\nsubprocess.run([\"python3\", \"x.py\", \"--selftest\"])\n",
        ),
        ("scripts/lib/a_broken.py", "def (\n"),
        ("scripts/lib/a_none.py", "X = 1\n"),
    ]
    .iter()
    .map(|(p, t)| ((*p).to_string(), (*t).to_string()))
    .collect()
}

/// The rows of the script's selftest that read no run: (name, holds).
fn population_rows() -> Vec<(&'static str, bool)> {
    let sources = fixture_sources();
    let (member, unread) = members(&sources);
    let text = |path: &str| {
        sources
            .iter()
            .find(|(p, _)| p == path)
            .map_or("", |(_, t)| t.as_str())
    };
    let why = |path: &str| {
        unread
            .iter()
            .find(|(p, _)| p == path)
            .map_or("", |(_, why)| why.as_str())
    };
    let shapes: Vec<Option<Arm>> = [
        "scripts/lib/a_argparse.py",
        "scripts/lib/a_loop.py",
        "scripts/lib/a_in.py",
        "scripts/lib/a_list.py",
        "scripts/lib/a_dispatch.py",
        "scripts/lib/a_match.py",
        "scripts/lib/a_comment.py",
        "scripts/lib/a_broken.py",
    ]
    .iter()
    .map(|p| arm_of(text(p)))
    .collect();
    vec![
        (
            "each shape that reads the constant is a member, and a file that does not parse",
            member
                == [
                    "scripts/lib/a_argparse.py",
                    "scripts/lib/a_broken.py",
                    "scripts/lib/a_dispatch.py",
                    "scripts/lib/a_in.py",
                    "scripts/lib/a_list.py",
                    "scripts/lib/a_loop.py",
                    "scripts/lib/a_loop_alias.py",
                    "scripts/lib/a_loop_named.py",
                    "scripts/lib/a_loop_pairs.py",
                    "scripts/lib/a_match.py",
                    "scripts/lib/a_named_flag.py",
                ],
        ),
        (
            "the constant in no shape this reads is a finding, never skipped",
            unread.iter().map(|(path, _)| path.as_str()).collect::<Vec<_>>()
                == [
                    "scripts/lib/a_loop_other.py",
                    "scripts/lib/a_loop_unknown.py",
                    "scripts/lib/a_named_twice.py",
                    "scripts/lib/a_passes.py",
                ],
        ),
        (
            "a loop over the constant that adds a name it does not take from it says so",
            why("scripts/lib/a_loop_other.py")
                == "the loop at line 1 runs over --selftest and adds `other`, which it does not \
                    take from what it runs over",
        ),
        (
            "a loop that adds what an iterable it cannot read holds says so",
            why("scripts/lib/a_loop_unknown.py")
                == "the loop at line 3 adds what `m.flags()` holds, which is no literal collection \
                    this reads, so whether it holds --selftest is not known",
        ),
        (
            "a file with no loop near the constant says no shape reads it",
            why("scripts/lib/a_passes.py")
                == "no shape of ARMS (argparse, compare, dispatch, match) reads it",
        ),
        (
            "the finding names the file and why",
            unread_findings(&[("scripts/lib/a_passes.py".to_string(), "why".to_string())])
                == ["`scripts/lib/a_passes.py` carries --selftest in its code and is not read: \
                     why: add the shape it uses, or take the constant out"],
        ),
        (
            "the shapes are named",
            shapes
                == [
                    Some(Arm::Read("argparse")),
                    Some(Arm::Read("argparse")),
                    Some(Arm::Read("compare")),
                    Some(Arm::Read("compare")),
                    Some(Arm::Read("dispatch")),
                    Some(Arm::Read("match")),
                    None,
                    Some(Arm::Unparsed),
                ],
        ),
    ]
}

/// The table of the selftests known to differ between the two runs: a header, then a path and its
/// reason a row.
const TABLE: &str = "docs/deterministic-tests/python-nondeterministic.tsv";
const HEADER: [&str; 2] = ["path", "reason"];
/// The two runs: a hash seed and a name for the run's temporary directory each.
const RUNS: [(&str, &str); 2] = [("0", "a"), ("1", "b")];
/// The stall guard of one run, in seconds of its own time. A guard only: no verdict is judged by it.
const STALL_S: f64 = 300.0;
/// The interpreter the members run under unless one is named (`--python`).
const PYTHON: &str = "python3";
const TMP_TOKEN: &str = "$TMPDIR";
/// What the runs read beyond the tree: the interpreter, the selftests it runs, and the `kill`
/// that ends a stalled one.
const RUNNER: &str = "python3, the selftests it runs and the kill that ends a stalled one";
/// How long a stalled run's group has to let go of its pipes once it is killed.
const DRAIN: Duration = Duration::from_secs(10);

/// The exit status by which a selftest says it gives no verdict on this machine: what its
/// judgement needs is absent (a tool, a source it reads), so it ran nothing it could compare
/// (`api_trace_check.py` without TLC, `capi_manual.py` without zenoh-pico's headers).
const NO_VERDICT: i32 = 2;

/// What two runs of one member came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Same,
    Nondeterministic,
    NotMeasured,
    Failing,
    Stalled,
}

impl Verdict {
    fn name(self) -> &'static str {
        match self {
            Verdict::Same => "SAME",
            Verdict::Nondeterministic => "NONDETERMINISTIC",
            Verdict::NotMeasured => "NOT-MEASURED",
            Verdict::Failing => "FAILING",
            Verdict::Stalled => "STALLED",
        }
    }
}

/// One run of a selftest; `rc` is None when the stall guard ended it.
#[derive(Clone, Debug)]
struct Run {
    rc: Option<i32>,
    stdout: String,
    stderr: String,
    seconds: f64,
}

/// The two runs of one member, judged.
#[derive(Clone, Debug)]
struct Judged {
    path: String,
    verdict: Verdict,
    seconds: f64,
    detail: String,
}

/// What runs a member: its path, the environment it adds and the stall guard. Err when the
/// interpreter cannot be started or waited for, which judges nothing.
type Runner<'r> = dyn Fn(&str, &[(&str, String)], f64) -> Result<Run, String> + Sync + 'r;

/// A float as Python's `format(x, "g")` writes the guards this gate is given: an integral value
/// without its fraction, any other with six significant digits and no trailing zero.
fn g(x: f64) -> String {
    if x.fract() == 0.0 && x.abs() < 1e16 {
        return format!("{x:.0}");
    }
    let digits = 5 - x.abs().log10().floor() as i32;
    let text = format!("{x:.*}", digits.max(0) as usize);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// What a pipe of a run carries, read to its end on a thread of its own.
fn drain<R: std::io::Read + Send + 'static>(pipe: Option<R>) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = tx.send(bytes);
    });
    rx
}

/// Both texts of a run, when both pipes reach their end before `past`, asked every `pace`.
fn both(
    out: &mpsc::Receiver<Vec<u8>>,
    err: &mpsc::Receiver<Vec<u8>>,
    pace: Duration,
    past: &mut dyn FnMut() -> bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut text = |pipe: &mpsc::Receiver<Vec<u8>>| loop {
        match pipe.recv_timeout(pace) {
            Ok(text) => return Some(text),
            Err(mpsc::RecvTimeoutError::Timeout) if !past() => {}
            Err(_) => return None,
        }
    };
    Some((text(out)?, text(err)?))
}

/// `<python> <path> --selftest` in `cwd`, in the environment `given` with `env` added, in a process
/// group of its own so that the stall guard ends what it started too. The guard covers the run's
/// exit and the end of both its pipes, as `communicate(timeout=...)` does.
fn host_run(
    runner: Outside<'_>,
    cwd: &Path,
    given: &[(String, String)],
    python: &str,
    path: &str,
    env: &[(&str, String)],
    guard: f64,
) -> Result<Run, String> {
    let start = Instant::now();
    let guard = Duration::from_secs_f64(guard);
    let pace = pace(guard);
    let mut command = runner.command(python);
    command
        .env_clear()
        .envs(given.iter().map(|(name, value)| (name, value)));
    command
        .arg(path)
        .arg(SELFTEST)
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    for (name, value) in env {
        command.env(name, value);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("{python} cannot be started: {e}"))?;
    let out = drain(child.stdout.take());
    let err = drain(child.stderr.take());
    let mut own = OwnTime::of(child.id(), Some(child.id()));
    let mut read = Instant::now();
    let exited = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                break Some(
                    status
                        .code()
                        .unwrap_or_else(|| -status.signal().unwrap_or(0)),
                )
            }
            Ok(None) if read.elapsed() < pace => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) if own.spent() > guard => break None,
            Ok(None) => read = Instant::now(),
            Err(e) => return Err(format!("{path}: its run cannot be waited for: {e}")),
        }
    };
    // The pipes are waited for only once the run exited: a stalled run is killed at once.
    let finished = match exited {
        Some(rc) => both(&out, &err, pace, &mut || own.spent() > guard).map(|texts| (rc, texts)),
        None => None,
    };
    let (rc, (stdout, stderr)) = match finished {
        Some((rc, texts)) => (Some(rc), texts),
        None => {
            // The leader is not reaped yet, so its group id is still this run's.
            let group = format!("-{}", child.id());
            let killed = runner
                .command("kill")
                .args(["-KILL", "--", &group])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !killed {
                let _ = child.kill();
            }
            let _ = child.wait();
            // A process that left the group still holds the pipes: give their text up.
            let killed = Instant::now();
            (
                None,
                both(&out, &err, pace, &mut || killed.elapsed() > DRAIN).unwrap_or_default(),
            )
        }
    };
    Ok(Run {
        rc,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        seconds: start.elapsed().as_secs_f64(),
    })
}

/// The texts of one run with its temporary directory (`tmpdir`, and `real`, the path it
/// resolves to) written as one token, and each entry directly below it named by the order it
/// first appears in across the texts.
fn normalize(texts: &[&str], tmpdir: &str, real: &str) -> Vec<String> {
    let mut roots: Vec<&str> = vec![tmpdir];
    if real != tmpdir {
        roots.push(real);
    }
    roots.sort_by_key(|root| std::cmp::Reverse(root.len()));
    let alternatives: Vec<String> = roots.iter().map(|root| regex::escape(root)).collect();
    let pattern = Regex::new(&format!(
        "(?:{})(?:/([^/\\s'\"]+))?",
        alternatives.join("|")
    ))
    .expect("an escaped path is a pattern");
    let mut names: Vec<String> = Vec::new();
    texts
        .iter()
        .map(|text| {
            pattern
                .replace_all(text, |caps: &regex::Captures<'_>| match caps.get(1) {
                    None => TMP_TOKEN.to_string(),
                    Some(entry) => {
                        let entry = entry.as_str();
                        let n = match names.iter().position(|name| name == entry) {
                            Some(at) => at + 1,
                            None => {
                                names.push(entry.to_string());
                                names.len()
                            }
                        };
                        format!("{TMP_TOKEN}/<{n}>")
                    }
                })
                .into_owned()
        })
        .collect()
}

fn rc_text(rc: Option<i32>) -> String {
    rc.map_or_else(|| "None".to_string(), |rc| rc.to_string())
}

/// What the two runs are compared on: the exit code, then each line of each stream.
fn transcript(run: &Run, tmpdir: &str, real: &str) -> Vec<String> {
    let texts = normalize(&[&run.stdout, &run.stderr], tmpdir, real);
    let mut lines = vec![format!("exit {}", rc_text(run.rc))];
    lines.extend(
        py::splitlines(&texts[0])
            .iter()
            .map(|l| format!("stdout: {l}")),
    );
    lines.extend(
        py::splitlines(&texts[1])
            .iter()
            .map(|l| format!("stderr: {l}")),
    );
    lines
}

fn first_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

fn first_difference(a: &[String], b: &[String]) -> String {
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        if x != y {
            return format!(
                "line {}: run 1 `{}`, run 2 `{}`",
                i + 1,
                first_chars(x, 160),
                first_chars(y, 160)
            );
        }
    }
    format!("run 1 has {} line(s), run 2 has {}", a.len(), b.len())
}

/// Why a run failed, in its own words: its lines that say `FAIL`, the first three, then its last
/// line when that is none of them; under a traceback, the last line of it that names a place too.
fn why(run: &Run) -> String {
    let text = format!("{}\n{}", run.stdout, run.stderr);
    let lines: Vec<&str> = py::splitlines(&text)
        .into_iter()
        .map(py::strip)
        .filter(|line| !line.is_empty())
        .collect();
    let mut said: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| {
            line.split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word == "FAIL")
        })
        .take(3)
        .collect();
    if lines
        .iter()
        .any(|line| line.starts_with("Traceback (most recent call last)"))
    {
        said.extend(lines.iter().rev().find(|line| line.starts_with("File \"")));
    }
    if let Some(last) = lines.last() {
        if !said.contains(last) {
            said.push(last);
        }
    }
    if said.is_empty() {
        return "(no output)".to_string();
    }
    said.iter()
        .map(|line| first_chars(line, 160))
        .collect::<Vec<_>>()
        .join("; ")
}

fn last_line(run: &Run) -> String {
    let text = format!("{}\n{}", run.stdout, run.stderr);
    py::splitlines(&text)
        .iter()
        .rev()
        .find(|line| !py::strip(line).is_empty())
        .map_or_else(
            || "(no output)".to_string(),
            |line| first_chars(py::strip(line), 160),
        )
}

/// The two runs of one member, each in a temporary directory of its own below `scratch`,
/// judged. `resolve` is `os.path.realpath`.
fn run_twice(
    path: &str,
    runner: &Runner<'_>,
    guard: f64,
    scratch: &Path,
    resolve: &dyn Fn(&Path) -> String,
) -> Result<Judged, String> {
    let mut runs: Vec<(Run, String, String)> = Vec::new();
    let mut seconds = 0.0;
    for (n, (seed, name)) in RUNS.iter().enumerate() {
        let tmp = scratch.join(name);
        std::fs::create_dir(&tmp).map_err(|e| format!("{}: {e}", tmp.display()))?;
        let tmp_text = tmp.display().to_string();
        let run = runner(
            path,
            &[
                ("PYTHONHASHSEED", seed.to_string()),
                ("TMPDIR", tmp_text.clone()),
            ],
            guard,
        )?;
        seconds += run.seconds;
        if run.rc.is_none() {
            return Ok(Judged {
                path: path.to_string(),
                verdict: Verdict::Stalled,
                seconds,
                detail: format!(
                    "run {} (PYTHONHASHSEED={seed}) passed the {} s stall guard",
                    n + 1,
                    g(guard)
                ),
            });
        }
        let real = resolve(&tmp);
        runs.push((run, tmp_text, real));
    }
    let (one, tmp_one, real_one) = &runs[0];
    let (two, tmp_two, real_two) = &runs[1];
    let judged = |verdict, detail| Judged {
        path: path.to_string(),
        verdict,
        seconds,
        detail,
    };
    if one.rc == Some(NO_VERDICT) && two.rc == Some(NO_VERDICT) {
        return Ok(judged(
            Verdict::NotMeasured,
            format!("exit {NO_VERDICT} and {NO_VERDICT}: {}", last_line(one)),
        ));
    }
    if one.rc != Some(0) && two.rc != Some(0) {
        return Ok(judged(
            Verdict::Failing,
            format!(
                "exit {} and {}: {}",
                rc_text(one.rc),
                rc_text(two.rc),
                why(one)
            ),
        ));
    }
    let a = transcript(one, tmp_one, real_one);
    let b = transcript(two, tmp_two, real_two);
    if a == b {
        return Ok(judged(Verdict::Same, String::new()));
    }
    Ok(judged(Verdict::Nondeterministic, first_difference(&a, &b)))
}

/// The rows of the table, and a finding for each line that could not be read as one: a row that
/// does not read is never dropped from the judgement unseen.
fn parse_table(text: &str) -> (Vec<(String, String)>, Vec<String>) {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    let mut header_seen = false;
    for line in py::splitlines(text) {
        if py::strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(py::strip).collect();
        if !header_seen {
            header_seen = true;
            if cells != HEADER {
                bad.push(format!(
                    "the table's header is not {} (tab-separated): {}",
                    HEADER.join(" | "),
                    first_chars(py::strip(line), 120)
                ));
            }
            continue;
        }
        if cells.len() != HEADER.len() {
            bad.push(format!(
                "a row not read as {} tab-separated cells: {}",
                HEADER.len(),
                first_chars(py::strip(line), 120)
            ));
            continue;
        }
        rows.push((cells[0].to_string(), cells[1].to_string()));
    }
    if !header_seen {
        bad.push(format!(
            "the table has no header ({}, tab-separated)",
            HEADER.join(" | ")
        ));
    }
    (rows, bad)
}

/// Who is told of the verdicts: `ended` the moment a member that ran ends, from the worker that
/// ran it; `ordered` every verdict in path order, with whether its path has a row, once all are in.
struct Told<'t> {
    ended: &'t (dyn Fn(&Judged) + Sync),
    ordered: &'t mut dyn FnMut(&Judged, bool),
}

/// The members the table gives a row, and a finding for each row that does not hold against the
/// population `paths`: a line not read as a row, a row with no reason, a path with two rows, a row
/// that names no member.
fn table_findings(table_text: &str, paths: &[String]) -> (BTreeSet<String>, Vec<String>) {
    let (rows, mut found) = parse_table(table_text);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (path, reason) in &rows {
        *seen.entry(path.clone()).or_default() += 1;
        if reason.is_empty() {
            found.push(format!("`{path}`: a row with no reason"));
        }
    }
    for (path, n) in &seen {
        if *n > 1 {
            found.push(format!("`{path}` has {n} rows; give it one"));
        }
        if !paths.contains(path) {
            found.push(format!(
                "`{path}` has a row but is not a tracked script below {SCOPE}/ that takes \
                 {SELFTEST}"
            ));
        }
    }
    (seen.into_keys().collect(), found)
}

/// What the two runs of a member say against its row (`tabled`), when they say anything.
fn verdict_finding(r: &Judged, tabled: bool) -> Option<String> {
    match r.verdict {
        Verdict::Nondeterministic if !tabled => Some(format!(
            "`{}` is NONDETERMINISTIC across the two runs ({}): make its selftest a function of \
             its script, or give it a row whose reason says why it cannot be one yet",
            r.path, r.detail
        )),
        Verdict::Same if tabled => Some(format!(
            "`{}` ran the same twice and has a row: the row is stale, take it out",
            r.path
        )),
        Verdict::NotMeasured => Some(format!(
            "`{}` is NOT-MEASURED on this machine, both runs giving no verdict ({}): a member \
             that cannot run here is no pass; give the machine what it lacks (a tool of bx.toml)",
            r.path, r.detail
        )),
        Verdict::Failing => Some(format!(
            "`{}` is FAILING, outside the determinism judgement ({})",
            r.path, r.detail
        )),
        Verdict::Stalled => Some(format!("`{}` STALLED: {}", r.path, r.detail)),
        _ => None,
    }
}

/// The finding of a population of none: the gate lost its subject and must not pass over it.
fn no_population() -> String {
    format!(
        "ran 0 selftests: no tracked script below {SCOPE}/ takes {SELFTEST}, so the gate lost its \
         subject and must not pass over it"
    )
}

/// Every result of a population run twice, and every finding against the table's text.
fn judge(
    paths: &[String],
    runner: &Runner<'_>,
    table_text: &str,
    guard: f64,
    told: Told<'_>,
    resolve: &(dyn Fn(&Path) -> String + Sync),
) -> Result<(Vec<Judged>, Vec<String>), String> {
    let (tabled, mut found) = table_findings(table_text, paths);
    let parent = wz_corpus::scratch::TempDir::new("wz-selftest-twice-")
        .map_err(|e| format!("a scratch directory cannot be made: {e}"))?;
    // The members are independent processes, which the lanes already run side by side: each
    // member's two runs are made one after the other by one worker, the members are shared out
    // over as many workers as the machine runs at once, and the results are read in path order.
    // One at a time, the gate's time was the sum of every selftest run twice.
    let slots: Vec<OnceLock<Result<Judged, String>>> =
        paths.iter().map(|_| OnceLock::new()).collect();
    let workers = wz_corpus::jobs::jobs().min(paths.len().max(1));
    let next = AtomicUsize::new(0);
    let ended = told.ended;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(i) else {
                    break;
                };
                let scratch = parent.path.join(i.to_string());
                let result = std::fs::create_dir(&scratch)
                    .map_err(|e| format!("{}: {e}", scratch.display()))
                    .and_then(|()| run_twice(path, runner, guard, &scratch, resolve));
                if let Ok(judged) = &result {
                    ended(judged);
                }
                // Each index is taken by one worker, so its slot is set once.
                let _ = slots[i].set(result);
            });
        }
    });
    let mut results = Vec::new();
    for (path, slot) in paths.iter().zip(slots) {
        let result = slot
            .into_inner()
            .unwrap_or_else(|| Err(format!("{path}: no worker ran it")))?;
        (told.ordered)(&result, tabled.contains(path));
        results.push(result);
    }
    found.extend(
        results
            .iter()
            .filter_map(|r| verdict_finding(r, tabled.contains(&r.path))),
    );
    if results.is_empty() {
        found.push(no_population());
    }
    Ok((results, found))
}

/// What a run of this process gives its members of its environment, read as [`GIVEN_READ`].
fn host_given(cx: &Context) -> Vec<(String, String)> {
    given(cx.tracer().outside(GIVEN_READ).vars_os())
}

/// The interpreter `python` names, a leading `~/` read as the home the run is given: a check unit's
/// command line is no shell's, and names the place a tool of bx.toml is kept under the home.
fn interpreter(given: &[(String, String)], python: &str) -> Result<String, String> {
    let Some(rest) = python.strip_prefix("~/") else {
        return Ok(python.to_string());
    };
    given
        .iter()
        .find(|(name, value)| name == "HOME" && value.starts_with('/'))
        .map(|(_, home)| format!("{}/{rest}", home.trim_end_matches('/')))
        .ok_or_else(|| format!("{python} names the home, and the run is given none"))
}

/// `given` with the directory of the interpreter `python` first on its `PATH` when `python` is a
/// path: a member that starts `python3` itself starts the interpreter it is judged under.
fn with_interpreter(mut given: Vec<(String, String)>, python: &str) -> Vec<(String, String)> {
    let Some(dir) = Path::new(python)
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
    else {
        return given;
    };
    let dir = dir.display().to_string();
    match given.iter_mut().find(|(name, _)| name == "PATH") {
        Some((_, path)) if !path.is_empty() => *path = format!("{dir}:{path}"),
        Some((_, path)) => *path = dir,
        None => {
            given.push(("PATH".to_string(), dir));
            given.sort();
        }
    }
    given
}

/// The runner of the host: `python` in `cwd` and the environment `given`, read as [`RUNNER`].
fn host_runner<'a>(
    cx: &'a Context,
    cwd: &'a Path,
    given: &'a [(String, String)],
    python: &'a str,
) -> impl Fn(&str, &[(&str, String)], f64) -> Result<Run, String> + Sync + 'a {
    move |path, env, guard| {
        host_run(
            cx.tracer().outside(RUNNER),
            cwd,
            given,
            python,
            path,
            env,
            guard,
        )
    }
}

/// `os.path.realpath` of a run's temporary directory, read as [`RUNNER`]; a path that cannot
/// be resolved is itself.
fn host_resolve(cx: &Context) -> impl Fn(&Path) -> String + Sync + '_ {
    move |path| {
        cx.tracer()
            .outside(RUNNER)
            .canonicalize(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string()
    }
}

/// The exit of a run that gives no verdict on this machine, which another may give: what a check
/// unit says by it (`unmeasured_status`, bx RFC 0004), never a pass or a finding.
const UNMEASURED: u8 = 3;

/// A member's line in the report: its verdict, with `(tabled)` when it has a row, and its seconds.
fn member_line(result: &Judged, tabled: bool) -> String {
    let verdict = format!(
        "{}{}",
        result.verdict.name(),
        if tabled { " (tabled)" } else { "" }
    );
    let seconds = format!("{:.1}s", result.seconds);
    format!("  {verdict:<27} {seconds:>8}  {}", result.path)
}

/// `report` closed on the findings `found`: `ok` when there is none, else each under the gate's
/// failure, exit 1.
fn concluded(mut report: Report, found: &[String]) -> Report {
    if found.is_empty() {
        report.out("python-selftest-determinism: ok");
        return report;
    }
    report.err(
        "python-selftest-determinism: FAIL -- a selftest is not the function of its script \
         its table says:",
    );
    for f in found {
        report.err(format!("  - {f}"));
    }
    report.err(format!(
        "  The runs and the table are docs/deterministic-tests.md section 9; a selftest made \
         deterministic takes its row out of {TABLE}."
    ));
    report.code = 1;
    report
}

/// Every member run twice against the table by `python`, under the stall guard `guard`.
fn check(cx: &Context, guard: f64, python: &str) -> Report {
    let fail = |e: &dyn std::fmt::Display| {
        Report::refused(format!("python-selftest-determinism: FAIL -- {e}"))
    };
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(&e),
    };
    let table_text = match corpus.text(TABLE) {
        Ok(Some(text)) => text,
        Ok(None) => return fail(&format!("{TABLE} is missing")),
        Err(e) => return fail(&e),
    };
    let (paths, unread) = match population(corpus) {
        Ok(population) => population,
        Err(e) => return fail(&e),
    };
    let given = host_given(cx);
    let python = match interpreter(&given, python) {
        Ok(python) => python,
        Err(e) => return fail(&e),
    };
    let given = with_interpreter(given, &python);
    hold::note(&format!(
        "python-selftest-determinism: {} member(s), each run twice by {python}",
        paths.len()
    ));
    // The seconds each run took are printed.
    cx.tracer().outside(CLOCK).note();
    let runner = host_runner(cx, cx.root(), &given, &python);
    let resolve = host_resolve(cx);
    let mut report = Report::default();
    let mut progress = |result: &Judged, tabled: bool| report.out(member_line(result, tabled));
    // Each member's line is written the moment it ends, so a run cut short still says where its
    // time went; the report below keeps the lines in path order.
    let ended = |result: &Judged| {
        hold::note(&format!(
            "python-selftest-determinism: {:<16} {:7.1}s  {}",
            result.verdict.name(),
            result.seconds,
            result.path
        ));
        hold::got_further();
    };
    let (results, found) = match judge(
        &paths,
        &runner,
        table_text,
        guard,
        Told {
            ended: &ended,
            ordered: &mut progress,
        },
        &resolve,
    ) {
        Ok(judged) => judged,
        Err(e) => return fail(&e),
    };
    let tabled = table_findings(table_text, &paths).0;
    let n = |verdict: Verdict| results.iter().filter(|r| r.verdict == verdict).count();
    let different_tabled = results
        .iter()
        .filter(|r| r.verdict == Verdict::Nondeterministic && tabled.contains(&r.path))
        .count();
    report.out(slowest(&results, SLOWEST));
    report.out(format!(
        "python-selftest-determinism: {} member(s): same {}, different {} ({different_tabled} \
         tabled), not measured {}, failing {}, stalled {}",
        results.len(),
        n(Verdict::Same),
        n(Verdict::Nondeterministic),
        n(Verdict::NotMeasured),
        n(Verdict::Failing),
        n(Verdict::Stalled)
    ));
    let mut found_all = unread_findings(&unread);
    found_all.extend(found);
    concluded(report, &found_all)
}

/// The member `member` run twice against its row by `python`, under the stall guard `guard`: the
/// form a check unit runs. Of the tree it reads the table and the member, and its runs what the
/// member's selftest reads. Exit 0 a pass, 1 a finding, [`UNMEASURED`] when it gives no verdict
/// on this machine.
fn member_check(cx: &Context, member: &str, guard: f64, python: &str) -> Report {
    let fail = |e: &dyn std::fmt::Display| {
        Report::refused(format!("python-selftest-determinism: FAIL -- {e}"))
    };
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(&e),
    };
    let table_text = match corpus.text(TABLE) {
        Ok(Some(text)) => text,
        Ok(None) => return fail(&format!("{TABLE} is missing")),
        Err(e) => return fail(&e),
    };
    let source = match corpus.text(member) {
        Ok(Some(text)) => text,
        Ok(None) => return fail(&format!("{member} is not in the tree")),
        Err(e) => return fail(&e),
    };
    let in_scope = member.starts_with(&format!("{SCOPE}/")) && member.ends_with(".py");
    if !in_scope || matches!(reading_of(source).0, None | Some(Arm::Unread)) {
        return fail(&format!(
            "`{member}` is no member: a member is a tracked script below {SCOPE}/ whose code \
             reads {SELFTEST}"
        ));
    }
    let tabled = parse_table(table_text)
        .0
        .iter()
        .any(|(path, _)| path == member);
    let given = host_given(cx);
    let python = match interpreter(&given, python) {
        Ok(python) => python,
        Err(e) => return fail(&e),
    };
    let mut report = Report::default();
    if python.contains('/') && !cx.tracer().outside(RUNNER).is_file(&python) {
        report.err(format!(
            "python-selftest-determinism: NOT-MEASURED -- {python}, the interpreter the run names, \
             is not on this machine"
        ));
        report.code = UNMEASURED;
        return report;
    }
    let given = with_interpreter(given, &python);
    // The seconds the runs took are printed.
    cx.tracer().outside(CLOCK).note();
    let runner = host_runner(cx, cx.root(), &given, &python);
    let resolve = host_resolve(cx);
    let scratch = match wz_corpus::scratch::TempDir::new("wz-selftest-twice-") {
        Ok(scratch) => scratch,
        Err(e) => return fail(&format!("a scratch directory cannot be made: {e}")),
    };
    let judged = match run_twice(member, &runner, guard, &scratch.path, &resolve) {
        Ok(judged) => judged,
        Err(e) => return fail(&e),
    };
    report.out(member_line(&judged, tabled));
    match verdict_finding(&judged, tabled) {
        None => report.out("python-selftest-determinism: ok"),
        Some(finding) if judged.verdict == Verdict::NotMeasured => {
            report.err(format!(
                "python-selftest-determinism: NOT-MEASURED -- {finding}"
            ));
            report.code = UNMEASURED;
        }
        Some(finding) => {
            report.err(format!("python-selftest-determinism: FAIL -- {finding}"));
            report.code = 1;
        }
    }
    report
}

/// The table against the population, running nothing: a row that does not hold, a member that
/// is not read and a population of none are findings. What each member's runs say is its own
/// unit's ([`member_check`]).
fn table_check(cx: &Context) -> Report {
    let fail = |e: &dyn std::fmt::Display| {
        Report::refused(format!("python-selftest-determinism: FAIL -- {e}"))
    };
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(&e),
    };
    let table_text = match corpus.text(TABLE) {
        Ok(Some(text)) => text,
        Ok(None) => return fail(&format!("{TABLE} is missing")),
        Err(e) => return fail(&e),
    };
    let (paths, unread) = match population(corpus) {
        Ok(population) => population,
        Err(e) => return fail(&e),
    };
    let (tabled, rows) = table_findings(table_text, &paths);
    let mut found = unread_findings(&unread);
    found.extend(rows);
    if paths.is_empty() {
        found.push(no_population());
    }
    let mut report = Report::default();
    report.out(format!(
        "python-selftest-determinism: {} member(s), {} with a row",
        paths.len(),
        tabled.len()
    ));
    concluded(report, &found)
}

/// The pin of the interpreter a check unit names (`scripts/lib/python_tool.py`), which
/// `[tools.python3]` of bx.toml keeps under the home at `~/.local/python/<version>`.
const PYTHON_PIN: &str = "scripts/python-tool.json";
/// The product of bx.toml's `[actions.wz-verify]` a check unit runs this gate with, from the root.
const PRODUCT: &str = "products/wz-verify";
/// The product action a check unit uses, and the gate's name on the product's command line.
const PRODUCT_ACTION: &str = "wz-verify";
const GATE_NAME: &str = "python_selftest_determinism";
/// The lane a check unit is a part of: its name is `C0det:<member below scripts/>`.
const LANE: &str = "C0det";
/// The longest name bx gives a check unit (bx RFC 0004).
const UNIT_NAME_MAX: usize = 128;
/// The variables of the caller a check unit is given, and its kept verdict keyed by (bx RFC 0020,
/// 4.4): the words of the language and the zone, which a member's output may follow. The rest of
/// [`GIVEN`] says where the account and the machine keep things (the home, the path, the tools),
/// which the run's own account on the machine it lands on gives it and the caller's would mislead;
/// a variable of the tree's own (`WZ_`) or of the machine's grant is left to the run, so a member's
/// verdict follows no caller.
const UNIT_ENV: &[&str] = &["LANG", "LANGUAGE", "TZ"];

/// The interpreter of `pin_text`, the text of [`PYTHON_PIN`], at the place bx's store keeps it.
fn unit_python(pin_text: &str) -> Result<String, String> {
    let pins: Value =
        serde_json::from_str(pin_text).map_err(|e| format!("{PYTHON_PIN} is no JSON: {e}"))?;
    let version = pins
        .pointer("/python/version")
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
        .ok_or_else(|| format!("{PYTHON_PIN} pins no python version"))?;
    Ok(format!("~/.local/python/{version}/bin/python3"))
}

/// The name of the check unit of `member`: its path below `scripts/`, each `/` a `:`, after the
/// lane's. None for a path bx cannot name a unit by (a character outside `A-Z a-z 0-9 _ . -`, or a
/// name past [`UNIT_NAME_MAX`]), which the `:` in place of `/` keeps apart from every other.
fn unit_name(member: &str) -> Option<String> {
    let rest = member.strip_prefix(&format!("{SCOPE}/"))?;
    if !rest
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"_.-/".contains(&b))
    {
        return None;
    }
    let name = format!("{LANE}:{}", rest.replace('/', ":"));
    (name.len() <= UNIT_NAME_MAX).then_some(name)
}

/// The command line of a check unit: the product, run over the root, in the mode `mode`.
fn unit_argv(mode: &[&str]) -> Vec<String> {
    [PRODUCT, "--root", ".", GATE_NAME]
        .iter()
        .chain(mode)
        .map(|w| w.to_string())
        .collect()
}

/// The check units of the fleet (bx RFC 0020), one JSON object a line: one per member, which runs
/// it twice by the pinned interpreter ([`member_check`]) and is kept under the table and what its
/// selftest reads in the work tree as the disk holds it, and one that judges the table
/// ([`table_check`]). No commit is read: a plan's key holds the files it reads and no commit, so
/// units read at one would be kept for a tree they were not read from (bx RFC 0020, 3.1). A member
/// whose reads the planner cannot list all of runs every time (`cache` false), as the finding on
/// stderr says; a read the listing misses breaks the unit's verdict, which bx traces, instead of
/// passing it (bx RFC 0020, 5.2).
fn units_check(cx: &Context) -> Report {
    let fail = |e: &dyn std::fmt::Display| {
        Report::refused(format!("python-selftest-determinism: FAIL -- {e}"))
    };
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return fail(&e),
    };
    let python = match corpus.text(PYTHON_PIN) {
        Ok(Some(text)) => match unit_python(text) {
            Ok(python) => python,
            Err(e) => return fail(&e),
        },
        Ok(None) => return fail(&format!("{PYTHON_PIN} is missing")),
        Err(e) => return fail(&e),
    };
    let paths = match population(corpus) {
        Ok((paths, _)) => paths,
        Err(e) => return fail(&e),
    };
    let given: Env = host_given(cx).into_iter().collect();
    let mut digester = Digester::new(cx.root());
    let tree = match digester.work_tree_context() {
        Ok(tree) => tree,
        Err(e) => return fail(&format!("the work tree cannot be read: {e}")),
    };
    let mut report = Report::default();
    let mut units = vec![json!({
        "name": format!("{LANE}:table"),
        "argv": unit_argv(&["--table"]),
        "cache": true,
        "inputs": [TABLE, format!("{SCOPE}/**")],
        "env": UNIT_ENV,
        "uses": [PRODUCT_ACTION],
    })];
    let mut unnamed = Vec::new();
    for path in &paths {
        let Some(name) = unit_name(path) else {
            unnamed.push(format!(
                "`{path}` has no name a check unit can take: keep its path to A-Z a-z 0-9 _ . - / \
                 and the name under {UNIT_NAME_MAX} characters"
            ));
            continue;
        };
        let argv: Vec<String> = vec!["python3".into(), path.clone(), SELFTEST.into()];
        let read = digester.program_inputs(&tree, path, &argv, "", &given);
        hold::got_further();
        let mut unit = json!({
            "name": name,
            "argv": unit_argv(&["--member", path.as_str(), "--python", python.as_str()]),
            "env": UNIT_ENV,
            "uses": [PRODUCT_ACTION],
            "tools": ["python3"],
        });
        match read {
            Ok(Some(mut inputs)) => {
                inputs.push(TABLE.to_string());
                inputs.sort();
                inputs.dedup();
                unit["cache"] = json!(true);
                unit["inputs"] = json!(inputs);
            }
            Ok(None) => {
                let why = digester
                    .unkeyed
                    .get(&(path.clone(), argv, String::new()))
                    .cloned()
                    .unwrap_or_else(|| "the planner cannot say all it reads".into());
                report.err(format!(
                    "python-selftest-determinism: {path} runs every time: {why}"
                ));
                unit["cache"] = json!(false);
            }
            Err(e) => return fail(&format!("{path}: what it reads cannot be listed: {e}")),
        }
        units.push(unit);
    }
    if !unnamed.is_empty() {
        return concluded(report, &unnamed);
    }
    for unit in &units {
        report.out(unit.to_string());
    }
    report
}

/// How many of the slowest members the summary names.
const SLOWEST: usize = 5;

/// The summary line of the `n` members that took longest, slowest first.
fn slowest(results: &[Judged], n: usize) -> String {
    let mut by_time: Vec<&Judged> = results.iter().collect();
    by_time.sort_by(|a, b| {
        b.seconds
            .total_cmp(&a.seconds)
            .then_with(|| a.path.cmp(&b.path))
    });
    let named: Vec<String> = by_time
        .iter()
        .take(n)
        .map(|r| format!("{:.1}s {}", r.seconds, r.path))
        .collect();
    format!(
        "python-selftest-determinism: slowest: {}",
        if named.is_empty() {
            "none".to_string()
        } else {
            named.join(", ")
        }
    )
}

/// The fixture selftests the gate's own selftest runs twice: what each prints, exits with or
/// leaves behind is the verdict its row expects.
const FIXTURES: &[(&str, &str)] = &[
    ("steady.py", "print(\"one\")\nprint(\"two\")\n"),
    (
        "set_order.py",
        "WORDS = {\"alpha\", \"bravo\", \"charlie\", \"delta\", \"echo\", \"foxtrot\", \"golf\",\n         \"hotel\", \"india\", \"juliet\", \"kilo\", \"lima\", \"mike\", \"november\",\n         \"oscar\", \"papa\"}\nprint(\" \".join(WORDS))\n",
    ),
    (
        "temp_path.py",
        "import os\nimport tempfile\n\nd = tempfile.mkdtemp()\nwith open(os.path.join(d, 'x'), 'w') as f:\n    f.write('x')\nprint(tempfile.gettempdir())\nprint(os.path.join(d, 'x'))\nprint(tempfile.mkdtemp())\nprint(d)\n",
    ),
    (
        "exit_count.py",
        "import os\nimport sys\n\nn = 0\nif os.path.exists('count'):\n    with open('count') as f:\n        n = int(f.read())\nwith open('count', 'w') as f:\n    f.write(str(n + 1))\nsys.exit(n)\n",
    ),
    (
        "always_fails.py",
        "import sys\n\nprint(\"broken\", file=sys.stderr)\nsys.exit(3)\n",
    ),
    (
        "no_verdict.py",
        "import sys\n\nprint(\"no tool here\")\nsys.exit(2)\n",
    ),
    ("spins.py", "while True:\n    pass\n"),
];

/// The fixture a name the table gives a row runs: each is another fixture once more.
const TABLED: &[(&str, &str)] = &[
    ("tabled_differs.py", "set_order.py"),
    ("tabled_steady.py", "steady.py"),
];

/// The selftest's rows, printed as they are judged, and the names of those that failed.
struct Rows {
    report: Report,
    failures: Vec<String>,
}

impl Rows {
    fn expect<T: PartialEq + std::fmt::Debug>(&mut self, name: &str, got: T, want: T) {
        if got == want {
            self.report.out(format!("  selftest -- {name}: ok"));
        } else {
            self.report.out(format!(
                "  selftest -- {name}: FAIL got {got:?} want {want:?}"
            ));
            self.failures.push(name.to_string());
        }
    }
}

/// A runner that stalls the run of one seed and passes every other, printing its `TMPDIR`.
fn fake(stall_seed: &'static str) -> impl Fn(&str, &[(&str, String)], f64) -> Result<Run, String> {
    move |_path, env, guard| {
        let value = |name: &str| {
            env.iter()
                .find(|(n, _)| *n == name)
                .map_or(String::new(), |(_, v)| v.clone())
        };
        if value("PYTHONHASHSEED") == stall_seed {
            return Ok(Run {
                rc: None,
                stdout: String::new(),
                stderr: String::new(),
                seconds: guard,
            });
        }
        Ok(Run {
            rc: Some(0),
            stdout: format!("tmp {}\n", value("TMPDIR")),
            stderr: String::new(),
            seconds: 0.0,
        })
    }
}

fn itself(path: &Path) -> String {
    path.display().to_string()
}

fn selftest(cx: &Context) -> Report {
    let mut rows = Rows {
        report: Report::default(),
        failures: Vec::new(),
    };
    for (name, holds) in population_rows() {
        if holds {
            rows.report.out(format!("  selftest -- {name}: ok"));
        } else {
            rows.report.out(format!("  selftest -- {name}: FAIL"));
            rows.failures.push(name.to_string());
        }
    }
    rows.expect(
        "a temporary path is one token, its entries named by first appearance",
        normalize(
            &["/t/A/tmpq1/f /t/A/tmpz9 /t/A/tmpq1", "/t/A"],
            "/t/A",
            "/t/A",
        ),
        vec![
            "$TMPDIR/<1>/f $TMPDIR/<2> $TMPDIR/<1>".to_string(),
            "$TMPDIR".to_string(),
        ],
    );
    let header = HEADER.join("\t");
    let table = format!(
        "# fixtures\n{header}\ntabled_differs.py\thash order of a set\n\
         tabled_steady.py\tno longer differs\n"
    );
    let given = host_given(cx);
    let judged = wz_corpus::scratch::TempDir::new("wz-selftest-twice-fixtures-")
        .map_err(|e| e.to_string())
        .and_then(|tmp| {
            let mut paths = Vec::new();
            for (name, text) in FIXTURES {
                std::fs::write(tmp.path.join(name), text).map_err(|e| e.to_string())?;
                paths.push(name.to_string());
            }
            for (name, of) in TABLED {
                let text = FIXTURES
                    .iter()
                    .find(|(n, _)| n == of)
                    .map_or("", |(_, t)| t);
                std::fs::write(tmp.path.join(name), text).map_err(|e| e.to_string())?;
                paths.push(name.to_string());
            }
            paths.sort();
            judge(
                &paths,
                &host_runner(cx, &tmp.path, &given, PYTHON),
                &table,
                1.0,
                Told {
                    ended: &|_| {},
                    ordered: &mut |_, _| {},
                },
                &host_resolve(cx),
            )
        });
    let (results, found) = match judged {
        Ok(judged) => judged,
        Err(e) => {
            let mut report = rows.report;
            report.err(format!("python-selftest-determinism selftest: {e}"));
            report.code = 1;
            return report;
        }
    };
    let verdict = |path: &str| results.iter().find(|r| r.path == path).map(|r| r.verdict);
    rows.expect(
        "CONTROL: a steady selftest is SAME",
        verdict("steady.py"),
        Some(Verdict::Same),
    );
    rows.expect(
        "a set of strings printed in its order is NONDETERMINISTIC",
        verdict("set_order.py"),
        Some(Verdict::Nondeterministic),
    );
    rows.expect(
        "a printed temporary path is SAME",
        verdict("temp_path.py"),
        Some(Verdict::Same),
    );
    rows.expect(
        "an exit code that changes between the runs is NONDETERMINISTIC",
        verdict("exit_count.py"),
        Some(Verdict::Nondeterministic),
    );
    rows.expect(
        "two failing runs are FAILING",
        verdict("always_fails.py"),
        Some(Verdict::Failing),
    );
    rows.expect(
        "two runs that give no verdict are NOT-MEASURED, not FAILING",
        verdict("no_verdict.py"),
        Some(Verdict::NotMeasured),
    );
    rows.expect(
        "a run past the guard is STALLED",
        verdict("spins.py"),
        Some(Verdict::Stalled),
    );
    rows.expect(
        "a tabled selftest that differs is NONDETERMINISTIC",
        verdict("tabled_differs.py"),
        Some(Verdict::Nondeterministic),
    );
    let has = |fragment: &str, among: &[String]| among.iter().any(|f| f.contains(fragment));
    rows.expect(
        "an untabled difference is a finding",
        has("`set_order.py` is NONDETERMINISTIC", &found),
        true,
    );
    rows.expect(
        "the first line that differs is shown",
        results
            .iter()
            .filter(|r| r.path == "exit_count.py")
            .map(|r| r.detail.clone())
            .collect::<Vec<_>>(),
        vec!["line 1: run 1 `exit 0`, run 2 `exit 1`".to_string()],
    );
    rows.expect(
        "a tabled difference is no finding",
        has("tabled_differs.py", &found),
        false,
    );
    rows.expect(
        "a tabled selftest that ran the same is a stale finding",
        has(
            "`tabled_steady.py` ran the same twice and has a row",
            &found,
        ),
        true,
    );
    rows.expect(
        "FAILING is a finding of its own",
        has("`always_fails.py` is FAILING", &found),
        true,
    );
    rows.expect(
        "NOT-MEASURED is a finding of its own, naming what the run said",
        has("`no_verdict.py` is NOT-MEASURED on this machine", &found)
            && has("(exit 2 and 2: no tool here)", &found),
        true,
    );
    rows.expect(
        "STALLED is a finding naming the run",
        has("`spins.py` STALLED: run 1 (PYTHONHASHSEED=0)", &found),
        true,
    );
    rows.expect(
        "CONTROL: SAME untabled is no finding",
        ["steady.py", "temp_path.py"]
            .iter()
            .map(|p| has(&format!("`{p}`"), &found))
            .collect::<Vec<_>>(),
        vec![false, false],
    );
    let stalled = wz_corpus::scratch::TempDir::new("wz-selftest-twice-fake-")
        .map_err(|e| e.to_string())
        .and_then(|tmp| run_twice("x.py", &fake("1"), 5.0, &tmp.path, &itself))
        .map(|judged| judged.detail);
    rows.expect(
        "a stall of the second run is STALLED, through any runner",
        stalled,
        Ok("run 2 (PYTHONHASHSEED=1) passed the 5 s stall guard".to_string()),
    );
    let table_findings = |text: &str, paths: &[&str]| -> Vec<String> {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        judge(
            &paths,
            &fake("none"),
            text,
            STALL_S,
            Told {
                ended: &|_| {},
                ordered: &mut |_, _| {},
            },
            &itself,
        )
        .map_or_else(|e| vec![e], |(_, found)| found)
    };
    rows.expect(
        "a row for a path that is not a member is a finding",
        has(
            "`gone.py` has a row but is not",
            &table_findings(&format!("{header}\ngone.py\tr\n"), &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "a second row is a finding",
        has(
            "`x.py` has 2 rows",
            &table_findings(&format!("{header}\nx.py\tr\nx.py\tr\n"), &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "a row with no reason is a finding",
        has(
            "a row with no reason",
            &table_findings(&format!("{header}\nx.py\t\n"), &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "a row of one cell is a finding, not dropped",
        has(
            "a row not read as 2",
            &table_findings(&format!("{header}\nx.py\n"), &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "a wrong header is a finding",
        has(
            "the table's header is not",
            &table_findings("path\tkind\n", &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "a table of no header is a finding",
        has(
            "the table has no header",
            &table_findings("# only a comment\n", &["x.py"]),
        ),
        true,
    );
    rows.expect(
        "CONTROL: a header and no row is no finding over a member that ran the same",
        table_findings(&format!("{header}\n"), &["x.py"]),
        Vec::new(),
    );
    rows.expect(
        "a population of no member ran nothing, and that is a finding",
        has(
            "ran 0 selftests",
            &table_findings(&format!("{header}\n"), &[]),
        ),
        true,
    );
    let mut report = rows.report;
    if rows.failures.is_empty() {
        report.out("python-selftest-determinism selftest: OK");
    } else {
        report.out(format!(
            "python-selftest-determinism selftest: FAILED: {}",
            rows.failures.join(", ")
        ));
        report.code = 1;
    }
    report
}
const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--list"], "list"),
    Arg::flag(&["--table"], "table")
        .help("judge the table against the population alone, running no member"),
    Arg::value(&["--member"], "member").help(
        "run one member twice against its row, the form a check unit runs; exit 3 when it gives \
         no verdict on this machine",
    ),
    Arg::flag(&["--units"], "units").help(
        "print the check units of the fleet, one JSON object a line: one per member, one for the          table",
    ),
    Arg::value(&["--python"], "python")
        .default("python3")
        .help("the interpreter the members run under, first on their PATH (default python3)"),
    Arg::value(&["--stall"], "stall")
        .float()
        .default("300.0")
        .help("the stall guard of one run, in seconds (default 300)"),
])
.description(
    "R4745 (no register item) -- a Python selftest ends the same and says the same when it is run",
)
.groups(&[Group {
    dests: &["check", "selftest", "list", "table", "member", "units"],
    required: true,
}]);

/// The member the hold runs: any will do whose selftest is quick and needs no tool.
#[cfg(test)]
const HELD_MEMBER: &str = "scripts/formal/unit_memory.py";

/// Whether `runner`, the text of scripts/run-ci.sh, runs the whole check in the lane [`LANE`].
#[cfg(test)]
fn lane_runs_the_check(runner: &str) -> Result<(), String> {
    let name = runner
        .lines()
        .find_map(|line| line.strip_prefix(&format!("run_layer {LANE} ")))
        .and_then(|rest| rest.split_whitespace().next())
        .ok_or_else(|| format!("no run_layer {LANE} in the runner"))?;
    runner
        .split_once(&format!("\n{name}() {{\n"))
        .and_then(|(_, rest)| rest.split_once("\n}\n"))
        .filter(|(body, _)| {
            body.lines().map(str::trim).any(|line| {
                !line.starts_with('#')
                    && line.ends_with(&format!("scripts/wz-verify.sh {GATE_NAME} --check"))
            })
        })
        .map(|_| ())
        .ok_or_else(|| format!("{name} does not run {GATE_NAME} --check"))
}

struct PythonSelftestDeterminism;

pub const GATE: &dyn Gate = &PythonSelftestDeterminism;

impl Gate for PythonSelftestDeterminism {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify python_selftest_determinism")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The table's form. The check runs every member twice, which Layer C0det does at each commit
    /// that moves one.
    #[cfg(test)]
    fn hold_args(&self) -> &'static [&'static str] {
        &["--table"]
    }

    /// One member, by the form a check unit runs, once this repository is seen to hold what lets
    /// the hold leave the check to its lane: the lane runs it, over a population that has members.
    #[cfg(test)]
    fn lane_runs(&self, _scratch: &std::path::Path) -> Vec<LaneRun> {
        let tree = Context::new(crate::gate::this_repository());
        let corpus = tree.corpus().expect("the tree reads");
        let runner = corpus.text("scripts/run-ci.sh").expect("the runner reads");
        assert_eq!(lane_runs_the_check(runner.unwrap_or_default()), Ok(()));
        let listed = list_population(corpus);
        assert!(
            listed.stdout.lines().any(|path| path == HELD_MEMBER),
            "{HELD_MEMBER} is no member the listing names: name another\n{}",
            listed.stdout
        );
        vec![LaneRun::of(&["--member", HELD_MEMBER])]
    }

    fn check(&self, cx: &Context) -> Report {
        check(cx, STALL_S, PYTHON)
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match CLI.parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return selftest(cx);
        }
        if args.flag("list") {
            return match cx.corpus() {
                Ok(corpus) => list_population(corpus),
                Err(e) => Report::refused(format!("python-selftest-determinism: FAIL -- {e}")),
            };
        }
        if args.flag("table") {
            return table_check(cx);
        }
        if args.flag("units") {
            return units_check(cx);
        }
        let guard = args
            .value("stall")
            .and_then(|stall| stall.parse::<f64>().ok())
            .unwrap_or(STALL_S);
        let python = args.value("python").unwrap_or(PYTHON);
        match args.value("member") {
            Some(member) => member_check(cx, member, guard, python),
            None => check(cx, guard, python),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "python_selftest_determinism");
    }

    #[test]
    fn python_selftest_determinism_population_rows_hold() {
        for (name, holds) in population_rows() {
            assert!(holds, "{name}");
        }
    }

    #[test]
    fn python_selftest_determinism_runs_its_fixture_selftests_twice() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = selftest(&cx);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert!(report
            .stdout
            .ends_with("python-selftest-determinism selftest: OK\n"));
        assert!(report
            .stdout
            .contains("  selftest -- a run past the guard is STALLED: ok\n"));
    }

    #[test]
    fn python_selftest_determinism_names_a_temporary_path_by_first_appearance() {
        assert_eq!(
            normalize(&["/r/x/f /s/y /r/x", "/s"], "/s", "/r"),
            ["$TMPDIR/<1>/f $TMPDIR/<2> $TMPDIR/<1>", "$TMPDIR"]
        );
        assert_eq!(normalize(&["/s2/a"], "/s", "/s"), ["$TMPDIR2/a"]);
    }

    #[test]
    fn python_selftest_determinism_reads_the_table_and_refuses_what_is_no_row() {
        let (rows, bad) = parse_table("# c\npath\treason\n\na.py\t r \nb.py\n");
        assert_eq!(rows, [("a.py".to_string(), "r".to_string())]);
        assert_eq!(bad, ["a row not read as 2 tab-separated cells: b.py"]);
        let (rows, bad) = parse_table("");
        assert!(rows.is_empty());
        assert_eq!(
            bad,
            ["the table has no header (path | reason, tab-separated)"]
        );
    }

    #[test]
    fn python_selftest_determinism_judges_two_runs_of_a_runner() {
        let tmp = wz_corpus::scratch::TempDir::new("psd-test-").unwrap();
        let same = run_twice("x.py", &fake("none"), 5.0, &tmp.path, &itself).unwrap();
        assert_eq!((same.verdict, same.detail.as_str()), (Verdict::Same, ""));
        let tmp = wz_corpus::scratch::TempDir::new("psd-test-").unwrap();
        let stalled = run_twice("x.py", &fake("0"), 0.5, &tmp.path, &itself).unwrap();
        assert_eq!(
            (stalled.verdict, stalled.detail.as_str()),
            (
                Verdict::Stalled,
                "run 1 (PYTHONHASHSEED=0) passed the 0.5 s stall guard"
            )
        );
        let failing = |_: &str, _: &[(&str, String)], _: f64| -> Result<Run, String> {
            Ok(Run {
                rc: Some(3),
                stdout: "x\n".to_string(),
                stderr: "  broken  \n\n".to_string(),
                seconds: 0.0,
            })
        };
        let tmp = wz_corpus::scratch::TempDir::new("psd-test-").unwrap();
        let failed = run_twice("x.py", &failing, 5.0, &tmp.path, &itself).unwrap();
        assert_eq!(
            (failed.verdict, failed.detail.as_str()),
            (Verdict::Failing, "exit 3 and 3: broken")
        );
        let said = |stdout: &str, stderr: &str| {
            why(&Run {
                rc: Some(1),
                stdout: stdout.to_string(),
                stderr: stderr.to_string(),
                seconds: 0.0,
            })
        };
        // Red if a selftest that names what failed and then counts it is shown by its count alone,
        // or a traceback by its error with no place.
        assert_eq!(
            said("a: ok\nx: FAIL - one\nx: FAIL - two\n2 failed\n", ""),
            "x: FAIL - one; x: FAIL - two; 2 failed"
        );
        assert_eq!(
            said(
                "",
                "Traceback (most recent call last):\n  File \"a.py\", line 1, in f\n  File \"b.py\", line 2, in g\n    g()\nKeyError: 'k'\n"
            ),
            "File \"b.py\", line 2, in g; KeyError: 'k'"
        );
        assert_eq!(said("FAILING\nend FAIL\n", ""), "end FAIL");
        assert_eq!(said("", ""), "(no output)");
        let no_tool = |_: &str, _: &[(&str, String)], _: f64| -> Result<Run, String> {
            Ok(Run {
                rc: Some(2),
                stdout: "no java\n".to_string(),
                stderr: String::new(),
                seconds: 0.0,
            })
        };
        let tmp = wz_corpus::scratch::TempDir::new("psd-test-").unwrap();
        let unmeasured = run_twice("x.py", &no_tool, 5.0, &tmp.path, &itself).unwrap();
        assert_eq!(
            (unmeasured.verdict, unmeasured.detail.as_str()),
            (Verdict::NotMeasured, "exit 2 and 2: no java")
        );
    }

    #[test]
    fn python_selftest_determinism_writes_a_guard_as_python_formats_it() {
        assert_eq!(
            [g(300.0), g(1.0), g(0.5), g(2.25)],
            ["300", "1", "0.5", "2.25"]
        );
    }

    #[test]
    fn python_selftest_determinism_lists_members_and_names_the_unread() {
        let corpus = Corpus::in_memory([
            ("scripts/lib/b.py", "if \"--selftest\" in argv:\n    pass\n"),
            ("scripts/lib/a.py", "p.add_argument(\"--selftest\")\n"),
            ("scripts/lib/c.py", "run([\"--selftest\"])\n"),
            ("tools/d.py", "p.add_argument(\"--selftest\")\n"),
            ("scripts/lib/e.sh", "x --selftest\n"),
        ]);
        let report = list_population(&corpus);
        assert_eq!(report.stdout, "scripts/lib/a.py\nscripts/lib/b.py\n");
        assert_eq!(
            report.stderr,
            "python-selftest-determinism: `scripts/lib/c.py` carries --selftest in its code \
             and is not read: no shape of ARMS (argparse, compare, dispatch, match) reads it: add \
             the shape it uses, or take the constant out\n"
        );
        assert_eq!(report.code, 1);
    }

    #[test]
    fn python_selftest_determinism_runs_the_members_it_lists() {
        let steady = "import sys\nif \"--selftest\" in sys.argv:\n    print(\"ok\")\n";
        let fixture = wz_corpus::scratch::Fixture::new();
        fixture.commit(
            &[
                (TABLE, Some(&format!("{}\n", HEADER.join("\t")))),
                ("scripts/lib/a.py", Some(steady)),
                ("scripts/b.py", Some(steady)),
                ("scripts/lib/no_member.py", Some("print(1)\n")),
                ("tools/c.py", Some(steady)),
            ],
            &[],
        );
        let cx = Context::new(fixture.root().to_path_buf());
        let ran = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(ran.code, 0, "{}{}", ran.stdout, ran.stderr);
        let of = |verdict: &str| -> Vec<String> {
            let line = |line: &str| {
                Some(
                    line.trim()
                        .strip_prefix(verdict)?
                        .split("s ")
                        .last()?
                        .trim()
                        .to_string(),
                )
            };
            ran.stdout.lines().filter_map(line).collect()
        };
        let listed = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(listed.stdout, "scripts/b.py\nscripts/lib/a.py\n");
        assert_eq!(
            of(Verdict::Same.name()),
            listed.stdout.lines().collect::<Vec<_>>()
        );
    }

    #[test]
    fn python_selftest_determinism_leaves_its_check_to_a_lane_that_runs_it() {
        let runner = |leg: &str| {
            format!("layer_x() {{\n    y\n}}\n\nlayer_z() {{\n    {leg}\n}}\nrun_layer C0det layer_z || overall=1\n")
        };
        let leg = "_runci_leg a --after b -- bash scripts/wz-verify.sh python_selftest_determinism";
        assert_eq!(
            lane_runs_the_check(&runner(&format!("{leg} --check"))),
            Ok(())
        );
        for other in [format!("{leg} --table"), format!("# {leg} --check")] {
            assert_eq!(
                lane_runs_the_check(&runner(&other)),
                Err("layer_z does not run python_selftest_determinism --check".to_string())
            );
        }
        assert_eq!(
            lane_runs_the_check("layer_z() {\n}\n"),
            Err("no run_layer C0det in the runner".to_string())
        );
    }

    #[test]
    fn python_selftest_determinism_refuses_a_tree_it_cannot_read_and_no_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("python-selftest-determinism: FAIL -- "));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report.stderr.contains(
            "one of the arguments --check --selftest --list --table --member --units is required"
        ));
    }

    #[test]
    fn python_selftest_determinism_runs_members_side_by_side_and_reports_them_in_order() {
        // The first member is the slowest, so a worker that finished the others first must not
        // reorder what is reported.
        let runner = |path: &str, env: &[(&str, String)], _: f64| -> Result<Run, String> {
            if path == "a.py" {
                std::thread::sleep(Duration::from_millis(200));
            }
            let tmp = env
                .iter()
                .find(|(name, _)| *name == "TMPDIR")
                .map_or(String::new(), |(_, value)| value.clone());
            Ok(Run {
                rc: Some(0),
                stdout: format!("tmp {tmp}\n"),
                stderr: String::new(),
                seconds: 0.0,
            })
        };
        let paths: Vec<String> = ["a.py", "b.py", "c.py"].map(String::from).to_vec();
        let mut reported = Vec::new();
        let lived = std::sync::Mutex::new(Vec::new());
        let (results, found) = judge(
            &paths,
            &runner,
            &format!("{}\n", HEADER.join("\t")),
            STALL_S,
            Told {
                ended: &|result: &Judged| lived.lock().unwrap().push(result.path.clone()),
                ordered: &mut |result, _| reported.push(result.path.clone()),
            },
            &itself,
        )
        .unwrap();
        assert_eq!(reported, paths);
        // Every member is written as it ends, whatever the order the workers ended them in.
        let mut lived = lived.into_inner().unwrap();
        lived.sort();
        assert_eq!(lived, paths);
        assert_eq!(
            results.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(),
            ["a.py", "b.py", "c.py"]
        );
        assert!(results.iter().all(|r| r.verdict == Verdict::Same));
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn python_selftest_determinism_names_its_slowest_members() {
        let judged = |path: &str, seconds: f64| Judged {
            path: path.to_string(),
            verdict: Verdict::Same,
            seconds,
            detail: String::new(),
        };
        let results = [
            judged("a.py", 1.0),
            judged("b.py", 30.5),
            judged("c.py", 7.0),
            judged("d.py", 7.0),
        ];
        assert_eq!(
            slowest(&results, 3),
            "python-selftest-determinism: slowest: 30.5s b.py, 7.0s c.py, 7.0s d.py"
        );
        assert_eq!(
            slowest(&[], 3),
            "python-selftest-determinism: slowest: none"
        );
    }

    #[test]
    fn python_selftest_determinism_gives_a_run_the_variables_it_names() {
        let vars = [
            ("WZ_JOBS", "4"),
            ("PATH", "/bin"),
            ("HOME", "/home/a"),
            ("GIT_DIR", "/elsewhere"),
            ("CARGO_MANIFEST_DIR", "/slot/3"),
            ("BX_GRANT_MEM_MB", "900"),
            ("WZ_X", "1"),
            ("LC_ALL", "C"),
        ];
        let given = given(
            vars.iter()
                .map(|(n, v)| (OsString::from(n), OsString::from(v))),
        );
        let names: Vec<&str> = given.iter().map(|(name, _)| name.as_str()).collect();
        // Red when a variable of the caller's own reaches a member, or one a member needs does not.
        assert_eq!(
            names,
            [
                "BX_GRANT_MEM_MB",
                "HOME",
                "LC_ALL",
                "PATH",
                "WZ_JOBS",
                "WZ_X"
            ]
        );
    }

    #[test]
    fn python_selftest_determinism_runs_a_member_in_the_environment_it_is_given_alone() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let tmp = wz_corpus::scratch::TempDir::new("psd-given-").unwrap();
        std::fs::write(
            tmp.path.join("x.py"),
            "import os\nprint(sorted(n for n in os.environ if n in ('PSD', 'TMPDIR', 'CARGO_MANIFEST_DIR')))\n",
        )
        .unwrap();
        let mut given = host_given(&cx);
        given.push(("PSD".into(), "1".into()));
        let run =
            host_runner(&cx, &tmp.path, &given, PYTHON)("x.py", &[("TMPDIR", "/t".into())], 300.0)
                .expect("a run");
        // Red when a member sees what cargo gave this test (CARGO_MANIFEST_DIR), or lacks what it is
        // given.
        assert_eq!(
            (run.rc, run.stdout.as_str()),
            (Some(0), "['PSD', 'TMPDIR']\n"),
            "{}",
            run.stderr
        );
    }

    #[test]
    fn python_selftest_determinism_puts_the_interpreter_it_names_first_on_the_path() {
        let vars = |pairs: &[(&str, &str)]| -> Vec<(String, String)> {
            pairs
                .iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect()
        };
        // Red when a unit's ~/ is not read as the home its run is given, or is read without one.
        assert_eq!(
            interpreter(&vars(&[("HOME", "/h/")]), "~/py/bin/python3"),
            Ok("/h/py/bin/python3".to_string())
        );
        assert_eq!(
            interpreter(&[], "/usr/bin/python3"),
            Ok("/usr/bin/python3".to_string())
        );
        assert!(interpreter(&vars(&[("HOME", "")]), "~/py/bin/python3").is_err());
        // Red when a member that starts python3 itself would find another interpreter first.
        assert_eq!(
            with_interpreter(vars(&[("HOME", "/h"), ("PATH", "/bin")]), "/py/bin/python3"),
            vars(&[("HOME", "/h"), ("PATH", "/py/bin:/bin")])
        );
        assert_eq!(
            with_interpreter(vars(&[("HOME", "/h")]), "/py/bin/python3"),
            vars(&[("HOME", "/h"), ("PATH", "/py/bin")])
        );
        assert_eq!(
            with_interpreter(vars(&[("PATH", "/bin")]), "python3"),
            vars(&[("PATH", "/bin")])
        );
    }

    #[test]
    fn python_selftest_determinism_holds_the_table_to_the_population() {
        let table = format!(
            "{}\nscripts/a.py\tit differs\nscripts/a.py\tagain\nscripts/gone.py\tx\nscripts/b.py\t\n",
            HEADER.join("\t")
        );
        let paths = ["scripts/a.py", "scripts/b.py"].map(String::from).to_vec();
        let (tabled, found) = table_findings(&table, &paths);
        assert_eq!(
            tabled.into_iter().collect::<Vec<_>>(),
            ["scripts/a.py", "scripts/b.py", "scripts/gone.py"]
        );
        // Red when a row with no reason, a path with two rows or a row of no member is let through.
        assert_eq!(
            found,
            [
                "`scripts/b.py`: a row with no reason",
                "`scripts/a.py` has 2 rows; give it one",
                "`scripts/gone.py` has a row but is not a tracked script below scripts/ that \
                 takes --selftest",
            ]
        );
    }

    /// A tree of three members and the table, on the disk: one steady, one whose output follows
    /// the hash seed, one that gives no verdict here.
    fn member_tree(rows: &[&str]) -> wz_corpus::scratch::TempDir {
        let tmp = wz_corpus::scratch::TempDir::new("psd-member-").unwrap();
        let write = |path: &str, text: &str| {
            let path = tmp.path.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        let selftest =
            |body: &str| format!("import sys\n\nif \"--selftest\" in sys.argv:\n    {body}\n");
        write("scripts/steady.py", &selftest("print(\"one\")"));
        write("scripts/seeded.py", &selftest("print(hash(\"seeded\"))"));
        write("scripts/absent.py", &selftest("sys.exit(2)"));
        write("scripts/plain.py", "print(\"no selftest\")\n");
        let mut table = format!("{}\n", HEADER.join("\t"));
        for row in rows {
            table.push_str(&format!("{row}\tits output follows the hash seed\n"));
        }
        write(TABLE, &table);
        tmp
    }

    fn run_member(root: &Path, argv: &[&str]) -> Report {
        let cx = Context::new(root.to_path_buf());
        let argv: Vec<String> = argv.iter().map(|w| w.to_string()).collect();
        GATE.main(&cx, &argv)
    }

    #[test]
    fn python_selftest_determinism_judges_one_member_as_a_unit_runs_it() {
        let tree = member_tree(&[]);
        let report = run_member(&tree.path, &["--member", "scripts/steady.py"]);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert!(report.stdout.starts_with("  SAME "), "{}", report.stdout);
        assert!(report.stdout.ends_with("python-selftest-determinism: ok\n"));
        // Red when a member whose runs differ passes without a row.
        let report = run_member(&tree.path, &["--member", "scripts/seeded.py"]);
        assert_eq!(report.code, 1, "{}{}", report.stdout, report.stderr);
        assert!(
            report
                .stderr
                .contains("`scripts/seeded.py` is NONDETERMINISTIC"),
            "{}",
            report.stderr
        );
        // Red when a member that gives no verdict here is a pass or a finding, not unmeasured.
        let report = run_member(&tree.path, &["--member", "scripts/absent.py"]);
        assert_eq!(
            report.code, UNMEASURED,
            "{}{}",
            report.stdout, report.stderr
        );
        assert!(report
            .stderr
            .starts_with("python-selftest-determinism: NOT-MEASURED -- "));
        // Red when what is no member is judged as one.
        let report = run_member(&tree.path, &["--member", "scripts/plain.py"]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("is no member"), "{}", report.stderr);
        // Red when an interpreter the machine lacks is a finding: another machine may have it.
        let report = run_member(
            &tree.path,
            &[
                "--member",
                "scripts/steady.py",
                "--python",
                "/nonexistent/bin/python3",
            ],
        );
        assert_eq!(
            report.code, UNMEASURED,
            "{}{}",
            report.stdout, report.stderr
        );
    }

    #[test]
    fn python_selftest_determinism_judges_a_member_by_its_row() {
        let tree = member_tree(&["scripts/seeded.py", "scripts/steady.py"]);
        let report = run_member(&tree.path, &["--member", "scripts/seeded.py"]);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert!(report.stdout.starts_with("  NONDETERMINISTIC (tabled) "));
        // Red when a row a steady member no longer needs is let stand.
        let report = run_member(&tree.path, &["--member", "scripts/steady.py"]);
        assert_eq!(report.code, 1, "{}{}", report.stdout, report.stderr);
        assert!(
            report.stderr.contains("the row is stale"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn python_selftest_determinism_judges_the_table_alone() {
        let tree = member_tree(&["scripts/seeded.py"]);
        let report = run_member(&tree.path, &["--table"]);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert_eq!(
            report.stdout,
            "python-selftest-determinism: 3 member(s), 1 with a row\n\
             python-selftest-determinism: ok\n"
        );
        // Red when a row of no member passes the table's own unit.
        let tree = member_tree(&["scripts/plain.py"]);
        let report = run_member(&tree.path, &["--table"]);
        assert_eq!(report.code, 1);
        assert!(
            report
                .stderr
                .contains("`scripts/plain.py` has a row but is not"),
            "{}",
            report.stderr
        );
    }
    #[test]
    fn python_selftest_determinism_names_a_unit_by_its_member() {
        // Red when a member's unit name holds a `/`, or two members could share one.
        assert_eq!(unit_name("scripts/a.py").as_deref(), Some("C0det:a.py"));
        assert_eq!(
            unit_name("scripts/lib/b-c_d.py").as_deref(),
            Some("C0det:lib:b-c_d.py")
        );
        // Red when a name bx refuses is given: a character outside its set, a path with a `:`,
        // a name past its length, a path outside the population.
        assert_eq!(unit_name("scripts/a b.py"), None);
        assert_eq!(unit_name("scripts/a:b.py"), None);
        assert_eq!(unit_name(&format!("scripts/{}.py", "x".repeat(130))), None);
        assert_eq!(unit_name("tools/a.py"), None);
        // Red when the interpreter a unit names is not the pin's, at the place bx keeps it.
        assert_eq!(
            unit_python("{\"python\": {\"version\": \"3.99.1\", \"url\": \"u\"}}"),
            Ok("~/.local/python/3.99.1/bin/python3".to_string())
        );
        assert!(unit_python("{\"python\": {\"version\": \"latest\"}}").is_err());
        assert!(unit_python("{}").is_err());
        assert!(unit_python("not json").is_err());
    }

    #[test]
    fn python_selftest_determinism_gives_a_unit_to_each_member_and_the_table() {
        let fx = wz_corpus::scratch::Fixture::new();
        let selftest =
            |body: &str| format!("import sys\n\nif \"--selftest\" in sys.argv:\n    {body}\n");
        let reads = selftest("print(open(\"docs/notes.md\").read())");
        let runs_a_lane = selftest("import subprocess; subprocess.run([\"bash\", \"scripts/run-ci.sh\", \"--layer\", \"A\"])");
        let steady = selftest("print(\"one\")");
        let table = format!("{}\n", HEADER.join("\t"));
        fx.commit(
            &[
                ("scripts/run-ci.sh", Some("#!/usr/bin/env bash\n")),
                (".github/workflows/ci.yml", Some("name: ci\n")),
                (
                    PYTHON_PIN,
                    Some("{\"python\": {\"version\": \"3.99.1\"}}\n"),
                ),
                (TABLE, Some(table.as_str())),
                ("docs/notes.md", Some("notes\n")),
                ("docs/other.md", Some("other\n")),
                ("scripts/a.py", Some(reads.as_str())),
                ("scripts/lib/b.py", Some(steady.as_str())),
                ("scripts/runs.py", Some(runs_a_lane.as_str())),
            ],
            &[],
        );
        let report = run_member(fx.root(), &["--units"]);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        let units: Vec<Value> = report
            .stdout
            .lines()
            .map(|line| serde_json::from_str(line).expect("a unit"))
            .collect();
        let names: Vec<&str> = units.iter().map(|u| u["name"].as_str().unwrap()).collect();
        // Red when a member has no unit, or the table's judgement is no unit of its own.
        assert_eq!(
            names,
            [
                "C0det:table",
                "C0det:a.py",
                "C0det:lib:b.py",
                "C0det:runs.py"
            ]
        );
        let words = |unit: &Value, key: &str| -> Vec<String> {
            unit[key]
                .as_array()
                .unwrap_or(&Vec::new())
                .iter()
                .map(|w| w.as_str().unwrap().to_string())
                .collect()
        };
        assert_eq!(
            words(&units[0], "argv"),
            [
                "products/wz-verify",
                "--root",
                ".",
                "python_selftest_determinism",
                "--table"
            ]
        );
        // Red when a unit does not run its member alone by the pinned interpreter through the
        // product, or is not kept.
        assert_eq!(
            words(&units[1], "argv"),
            [
                "products/wz-verify",
                "--root",
                ".",
                "python_selftest_determinism",
                "--member",
                "scripts/a.py",
                "--python",
                "~/.local/python/3.99.1/bin/python3"
            ]
        );
        assert_eq!(units[1]["cache"], json!(true));
        assert_eq!(words(&units[1], "uses"), ["wz-verify"]);
        // Red when a unit is keyed by where the caller's account keeps things, or by a variable
        // bx gives every run differently.
        assert_eq!(words(&units[1], "env"), ["LANG", "LANGUAGE", "TZ"]);
        assert_eq!(words(&units[0], "env"), ["LANG", "LANGUAGE", "TZ"]);
        assert_eq!(words(&units[1], "tools"), ["python3"]);
        // Red when what a member reads, its own text or the table is not an input, or what it
        // does not read is one.
        let inputs = words(&units[1], "inputs");
        for read in ["scripts/a.py", "docs/notes.md", TABLE] {
            assert!(inputs.iter().any(|p| p == read), "{read} not in {inputs:?}");
        }
        assert!(!inputs.iter().any(|p| p == "docs/other.md"), "{inputs:?}");
        assert!(!words(&units[2], "inputs")
            .iter()
            .any(|p| p == "docs/notes.md"));
        // Red when a member whose reads cannot be listed is kept, or is not named for it.
        assert_eq!(units[3]["cache"], json!(false));
        assert!(units[3].get("inputs").is_none());
        assert!(
            report.stderr.contains("scripts/runs.py runs every time: "),
            "{}",
            report.stderr
        );
        // Red when the units are read at the commit and not in the work tree: a read a change not
        // committed adds is an input.
        let reads_other = selftest("print(open(\"docs/other.md\").read())");
        std::fs::write(fx.root().join("scripts/lib/b.py"), reads_other).expect("a change");
        let report = run_member(fx.root(), &["--units"]);
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        let b: Value = report
            .stdout
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a unit"))
            .find(|u| u["name"] == "C0det:lib:b.py")
            .expect("the unit of b.py");
        assert!(
            words(&b, "inputs").iter().any(|p| p == "docs/other.md"),
            "{b}"
        );
    }
}
