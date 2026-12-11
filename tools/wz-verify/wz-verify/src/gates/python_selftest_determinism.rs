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
//! 7. A member's verdict is filed soon after it ends as a receipt (`wz_plan::ledger`), part
//!    `C0det:<member>` of the lane, under the digest of what its selftest reads
//!    (`wz_plan::digest::Digester::given_program_digest`, with the environment it is given) and
//!    of this file, which judges the two runs. A member whose every measured verdict at its
//!    digest is SAME does not run again and is printed with the commit it was judged on; the script
//!    runs every member. So a change runs the members that read it, and a run cut short is taken
//!    up where it was cut. A member the planner gives no key (it runs a lane or does what the
//!    planner cannot read) runs every time, and its line says why. A tabled member
//!    always runs, since its row is what is judged. A checkout that is not its commit inherits and
//!    files nothing, as `scripts/verify-once.sh` does, and says so.
//!
//!    The receipts are the machine's and not the clone's (`machine_store`): a build machine makes
//!    a clone for each run and none of them would find a receipt of another, where the verdict is of
//!    the content on that machine's interpreter. A receipt older than `KEPT` is removed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::OsString;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use regex::Regex;
use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{Tree, C, K};
use wz_corpus::hold;
use wz_corpus::own_time::{pace, OwnTime};
use wz_corpus::py::J;
use wz_corpus::trace::{Outside, CLOCK};
use wz_corpus::Corpus;
use wz_corpus::{py, pyparse};
use wz_plan::digest::{canon, gate_port, sha, Digester, EnvReader};
use wz_plan::ledger;
use wz_plan::runci_plan::Env;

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
        "the machine's receipt store and the commit and status of the checkout",
        "the machine and the variables a member's run is given",
    ],
};

/// The receipt store a member's verdict is filed in, and the checkout state that decides whether
/// one is: read and written through `wz_plan::ledger`.
const RECEIPTS: &str = "the machine's receipt store and the commit and status of the checkout";

/// What a member's key reads beside the tree of the commit
/// (`Digester::given_program_digest`): rustc, cargo, cc, python3, `/etc/machine-id` and the
/// variables `GIVEN` names.
const KEYED_BY: &str = "the machine and the variables a member's run is given";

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

/// Of the variables given, those no key holds: how much of the machine a run may take, where the
/// interpreter puts its bytecode, and the places its tools are looked for, which are keyed by what
/// they answer (`Digester::machine_reader`) as they are for every program.
const GIVEN_UNKEYED: &[&str] = &[
    "PATH",
    "PYTHONDONTWRITEBYTECODE",
    "PYTHONPYCACHEPREFIX",
    "WZ_JOBS",
];
const GIVEN_UNKEYED_PREFIXES: &[&str] = &["BX_GRANT_", "WZ_TOOL_MEMORY_"];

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

/// What of a given environment a member's key holds.
fn keyed_of(given: &[(String, String)]) -> Env {
    given
        .iter()
        .filter(|(name, _)| !named(name, GIVEN_UNKEYED, GIVEN_UNKEYED_PREFIXES))
        .cloned()
        .collect()
}

/// Where the machine keeps the receipts: below `$XDG_CACHE_HOME`, else `~/.cache`, of the variables
/// a run is given. bx keeps the place across its runs (`[view].shared` of bx.toml).
fn machine_store(given: &[(String, String)]) -> Result<PathBuf, String> {
    let value = |name: &str| {
        given
            .iter()
            .find(|(n, value)| n == name && !value.is_empty())
            .map(|(_, value)| PathBuf::from(value))
    };
    value("XDG_CACHE_HOME")
        .or_else(|| value("HOME").map(|home| home.join(".cache")))
        .map(|cache| cache.join("watching-zenoh/selftest-twice"))
        .ok_or_else(|| "neither XDG_CACHE_HOME nor HOME says where the machine keeps one".into())
}

/// How long a receipt is kept: the content it judged is long gone from main by then.
const KEPT: Duration = Duration::from_secs(60 * 24 * 60 * 60);

/// Remove from the receipt store `place` each digest whose receipts were written `KEPT` or longer
/// before `now`. What cannot be read or removed stays: a receipt too many spares a run.
fn sweep(receipts: Outside<'_>, place: &Path, now: SystemTime) {
    let below = |dir: &Path| -> Vec<PathBuf> {
        receipts
            .read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .collect()
    };
    for digest in below(&place.join(LANE)).iter().flat_map(|dir| below(dir)) {
        let old = receipts
            .metadata(&digest)
            .and_then(|found| found.modified())
            .is_ok_and(|at| now.duration_since(at).is_ok_and(|age| age >= KEPT));
        if old {
            let _ = std::fs::remove_dir_all(&digest);
        }
    }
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
fn members(sources: &[(String, String)]) -> (Vec<String>, Vec<(String, String)>) {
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
    let sources = match tracked_sources(corpus) {
        Ok(sources) => sources,
        Err(e) => return Report::refused(format!("python-selftest-determinism: FAIL -- {e}")),
    };
    let (paths, unread) = members(&sources);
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
    /// The commit a receipt at the member's digest was judged on, when it did not run here.
    receipt: Option<String>,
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

/// `python3 <path> --selftest` in `cwd`, in the environment `given` with `env` added, in a process
/// group of its own so that the stall guard ends what it started too. The guard covers the run's
/// exit and the end of both its pipes, as `communicate(timeout=...)` does.
fn host_run(
    runner: Outside<'_>,
    cwd: &Path,
    given: &[(String, String)],
    path: &str,
    env: &[(&str, String)],
    guard: f64,
) -> Result<Run, String> {
    let start = Instant::now();
    let guard = Duration::from_secs_f64(guard);
    let pace = pace(guard);
    let mut command = runner.command("python3");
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
        .map_err(|e| format!("python3 cannot be started: {e}"))?;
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
                receipt: None,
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
        receipt: None,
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

/// Every result of a population run twice, and every finding against the table's text. A member
/// `inherited` names, with the commit its receipt was judged on, is SAME without a run, unless the
/// table gives it a row: a row is what the runs judge.
fn judge(
    paths: &[String],
    inherited: &BTreeMap<String, String>,
    runner: &Runner<'_>,
    table_text: &str,
    guard: f64,
    told: Told<'_>,
    resolve: &(dyn Fn(&Path) -> String + Sync),
) -> Result<(Vec<Judged>, Vec<String>), String> {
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
    let parent = wz_corpus::scratch::TempDir::new("wz-selftest-twice-")
        .map_err(|e| format!("a scratch directory cannot be made: {e}"))?;
    // The members are independent processes, which the lanes already run side by side: each
    // member's two runs are made one after the other by one worker, the members are shared out
    // over as many workers as the machine runs at once, and the results are read in path order.
    // One at a time, the gate's time was the sum of every selftest run twice.
    let slots: Vec<OnceLock<Result<Judged, String>>> = paths
        .iter()
        .map(|path| {
            let slot = OnceLock::new();
            if let Some(commit) = inherited.get(path).filter(|_| !seen.contains_key(path)) {
                let _ = slot.set(Ok(Judged {
                    path: path.clone(),
                    verdict: Verdict::Same,
                    seconds: 0.0,
                    detail: String::new(),
                    receipt: Some(commit.clone()),
                }));
            }
            slot
        })
        .collect();
    let to_run = slots.iter().filter(|slot| slot.get().is_none()).count();
    let workers = wz_corpus::jobs::jobs().min(to_run.max(1));
    let next = AtomicUsize::new(0);
    let ended = told.ended;
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(i) else {
                    break;
                };
                if slots[i].get().is_some() {
                    continue;
                }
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
        (told.ordered)(&result, seen.contains_key(path));
        results.push(result);
    }
    for r in &results {
        let tabled = seen.contains_key(&r.path);
        match r.verdict {
            Verdict::Nondeterministic if !tabled => found.push(format!(
                "`{}` is NONDETERMINISTIC across the two runs ({}): make its selftest a \
                 function of its script, or give it a row whose reason says why it cannot be one \
                 yet",
                r.path, r.detail
            )),
            Verdict::Same if tabled => found.push(format!(
                "`{}` ran the same twice and has a row: the row is stale, take it out",
                r.path
            )),
            Verdict::NotMeasured => found.push(format!(
                "`{}` is NOT-MEASURED on this machine, both runs giving no verdict ({}): a \
                 member that cannot run here is no pass; give the machine what it lacks (a \
                 tool of bx.toml)",
                r.path, r.detail
            )),
            Verdict::Failing => found.push(format!(
                "`{}` is FAILING, outside the determinism judgement ({})",
                r.path, r.detail
            )),
            Verdict::Stalled => found.push(format!("`{}` STALLED: {}", r.path, r.detail)),
            _ => {}
        }
    }
    if results.is_empty() {
        found.push(format!(
            "ran 0 selftests: no tracked script below {SCOPE}/ takes {SELFTEST}, so the gate lost \
             its subject and must not pass over it"
        ));
    }
    Ok((results, found))
}

/// What a run of this process gives its members of its environment, read as [`KEYED_BY`].
fn host_given(cx: &Context) -> Vec<(String, String)> {
    given(cx.tracer().outside(KEYED_BY).vars_os())
}

/// The runner of the host: `python3` in `cwd` and the environment `given`, read as [`RUNNER`].
fn host_runner<'a>(
    cx: &'a Context,
    cwd: &'a Path,
    given: &'a [(String, String)],
) -> impl Fn(&str, &[(&str, String)], f64) -> Result<Run, String> + Sync + 'a {
    move |path, env, guard| host_run(cx.tracer().outside(RUNNER), cwd, given, path, env, guard)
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

/// Every member run twice against the table, under the stall guard `guard`, but those a receipt
/// at their digest already judges SAME.
fn check(cx: &Context, guard: f64) -> Report {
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
    let (paths, unread) = match tracked_sources(corpus) {
        Ok(sources) => members(&sources),
        Err(e) => return fail(&e),
    };
    let tabled: BTreeSet<String> = parse_table(table_text)
        .0
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    let mut report = Report::default();
    // The receipts only spare runs: a store that cannot be read or written runs every member,
    // and says why.
    let started = ledger::now();
    let reading = Instant::now();
    let given = host_given(cx);
    cx.tracer().outside(RECEIPTS).note();
    // This file judges every member's two runs: its source is in every key.
    let opened = machine_store(&given)
        .and_then(|place| Store::open(cx.root(), &gate_port(GATE.name()), None, place, &given));
    let mut store = match opened {
        Ok(store) => {
            sweep(
                cx.tracer().outside(RECEIPTS),
                &store.place,
                cx.tracer().now(),
            );
            Some(store)
        }
        Err(why) => {
            report.out(format!(
                "python-selftest-determinism: no receipt is read or filed, every member runs: \
                 {why}"
            ));
            None
        }
    };
    let keys = match store.as_mut() {
        Some(store) => match keys_of(store, &paths, &tabled) {
            Ok(keys) => keys,
            Err(why) => {
                report.out(format!(
                    "python-selftest-determinism: the receipts cannot be read, every member \
                     runs: {why}"
                ));
                Keys::default()
            }
        },
        None => Keys::default(),
    };
    let filing = store.as_ref().map(|store| store.filing(&keys, &started));
    // Said before the runs, as each run's line is as it ends, so a run cut short still says what
    // it spared and why the rest run.
    for (path, key) in &keys.key {
        if let Key::Unkeyed(why) = key {
            hold::note(&format!(
                "python-selftest-determinism: no key, runs every time: {path}: {why}"
            ));
        }
    }
    hold::note(&format!(
        "python-selftest-determinism: {} member(s), {} judged by a receipt at their digest, which \
         took {:.1}s to read ({})",
        paths.len(),
        keys.inherited.len(),
        reading.elapsed().as_secs_f64(),
        store
            .as_ref()
            .map_or_else(String::new, |store| store.digester.spent.line())
    ));
    // The seconds each run took are printed.
    cx.tracer().outside(CLOCK).note();
    let runner = host_runner(cx, cx.root(), &given);
    let resolve = host_resolve(cx);
    let mut progress = |result: &Judged, tabled: bool| {
        let (verdict, seconds) = match &result.receipt {
            Some(commit) => (
                format!(
                    "{} (receipt {})",
                    result.verdict.name(),
                    first_chars(commit, 10)
                ),
                "-".to_string(),
            ),
            None => (
                format!(
                    "{}{}",
                    result.verdict.name(),
                    if tabled { " (tabled)" } else { "" }
                ),
                format!("{:.1}s", result.seconds),
            ),
        };
        let unkeyed = match keys.key.get(&result.path) {
            Some(Key::Unkeyed(why)) => format!("  (no key, runs every time: {why})"),
            _ => String::new(),
        };
        report.out(format!(
            "  {verdict:<27} {seconds:>8}  {}{unkeyed}",
            result.path
        ));
    };
    // Each member's line is written the moment it ends, and its receipt soon after, so a run cut
    // short still says where its time went and the next one takes it up; the report below keeps the
    // lines in path order.
    let ended = |result: &Judged| {
        hold::note(&format!(
            "python-selftest-determinism: {:<16} {:7.1}s  {}",
            result.verdict.name(),
            result.seconds,
            result.path
        ));
        hold::got_further();
        if let Some(filing) = &filing {
            filing.ended(result);
        }
    };
    let (results, found) = match judge(
        &paths,
        &keys.inherited,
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
    if let Some((filed, refused)) = filing.map(Filing::done) {
        report.out(format!(
            "python-selftest-determinism: filed {filed} receipt(s) as parts of lane {LANE}"
        ));
        if let Some(why) = refused {
            report.out(format!(
                "python-selftest-determinism: not every member that ran has its receipt: {why}"
            ));
        }
    }
    let n = |verdict: Verdict| results.iter().filter(|r| r.verdict == verdict).count();
    let different_tabled = results
        .iter()
        .filter(|r| r.verdict == Verdict::Nondeterministic && tabled.contains(&r.path))
        .count();
    let inherited = results.iter().filter(|r| r.receipt.is_some()).count();
    let unkeyed = keys
        .key
        .values()
        .filter(|key| matches!(key, Key::Unkeyed(_)))
        .count();
    report.out(slowest(&results, SLOWEST));
    report.out(format!(
        "python-selftest-determinism: {} member(s): ran {} ({unkeyed} with no key), {inherited} \
         judged by a receipt; same {}, different {} ({different_tabled} tabled), not measured \
         {}, failing {}, stalled {}",
        results.len(),
        results.len() - inherited,
        n(Verdict::Same),
        n(Verdict::Nondeterministic),
        n(Verdict::NotMeasured),
        n(Verdict::Failing),
        n(Verdict::Stalled)
    ));
    let mut found_all = unread_findings(&unread);
    found_all.extend(found);
    if !found_all.is_empty() {
        report.err(
            "python-selftest-determinism: FAIL -- a selftest is not the function of its script \
             its table says:",
        );
        for f in &found_all {
            report.err(format!("  - {f}"));
        }
        report.err(format!(
            "  The runs and the table are docs/deterministic-tests.md section 9; a selftest made \
             deterministic takes its row out of {TABLE}."
        ));
        report.code = 1;
        return report;
    }
    report.out("python-selftest-determinism: ok");
    report
}

/// The lane this gate runs as (`scripts/lib/lanes.toml`): a member's receipt is its part
/// `C0det:<member>`.
const LANE: &str = "C0det";

/// What a member's verdict is filed under.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Key {
    /// The digest of what its selftest reads and of the code that judges its runs.
    Keyed(String),
    /// Why the planner gives it no key.
    Unkeyed(String),
}

/// Each member's key, and the commit a receipt at its key judged each member it spares on.
#[derive(Debug, Default)]
struct Keys {
    key: BTreeMap<String, Key>,
    inherited: BTreeMap<String, String>,
}

/// The receipt store `place`, read at the commit the checkout at `root` is, for runs in the
/// environment whose keyed variables are `given`.
struct Store<'r> {
    root: PathBuf,
    place: PathBuf,
    given: Env,
    head: String,
    judge: String,
    digester: Digester,
    reader: Option<EnvReader<'r>>,
}

impl<'r> Store<'r> {
    /// The store, keyed at HEAD, with `judge` the path of the code that judges two runs. Err says
    /// why there is none: a receipt binds to committed bytes, so a checkout that is not its
    /// commit neither inherits nor files one.
    fn open(
        root: &Path,
        judge: &str,
        reader: Option<EnvReader<'r>>,
        place: PathBuf,
        given: &[(String, String)],
    ) -> Result<Self, String> {
        let head = ledger::resolve(root, "HEAD").map_err(|e| format!("no commit: {e}"))?;
        if !ledger::tree_is_clean(root).map_err(|e| e.to_string())? {
            return Err("the checkout is not its commit (a dirty or untracked file)".into());
        }
        let mut digester = Digester::new(root);
        let ctx = digester.context(&head, None).map_err(|e| e.to_string())?;
        let judge = ctx
            .base
            .tree
            .oid(judge)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{judge}, which judges the runs, is not in the tree"))?;
        Ok(Store {
            root: root.to_path_buf(),
            place,
            given: keyed_of(given),
            head,
            judge,
            digester,
            reader,
        })
    }

    /// The key of `member`: its run's key in the environment given, with the judge's.
    fn key(&mut self, member: &str) -> Key {
        let argv = argv_of(member);
        let env: Vec<String> = RUNS
            .iter()
            .map(|(seed, _)| format!("PYTHONHASHSEED={seed}"))
            .collect();
        match self.digester.given_program_digest(
            &self.head,
            member,
            &argv,
            "",
            &env,
            &self.given,
            self.reader,
        ) {
            Ok(Some(program)) => Key::Keyed(sha(canon(&J::Dict(vec![
                ("program".into(), J::s(program)),
                ("judge".into(), J::s(self.judge.clone())),
            ]))
            .as_bytes())),
            Ok(None) => Key::Unkeyed(
                self.digester
                    .unkeyed
                    .get(&(member.to_string(), argv, String::new()))
                    .cloned()
                    .unwrap_or_else(|| "the planner cannot say all it reads".into()),
            ),
            Err(e) => Key::Unkeyed(format!("its key cannot be read: {e}")),
        }
    }

    /// The commit a pass at `digest` was judged on, when every measured verdict there is a pass:
    /// a key that was once judged otherwise is never inherited.
    fn inherited(&self, member: &str, digest: &str) -> Result<Option<String>, String> {
        let recs = ledger::receipts_in(&self.place, &lane_id(member), digest)
            .map_err(|e| e.to_string())?;
        if ledger::standing(&ledger::verdicts_of(&recs)) != Some("pass") {
            return Ok(None);
        }
        Ok(recs
            .iter()
            .rev()
            .find(|rec| rec.get("verdict").and_then(J::as_str) == Some("pass"))
            .map(|rec| py::py_str(rec.get("commit"))))
    }

    /// What files the receipts of a run that began at `started` under `keys`.
    fn filing<'f>(&'f self, keys: &'f Keys, started: &'f str) -> Filing<'f> {
        Filing {
            root: &self.root,
            place: &self.place,
            head: &self.head,
            keys,
            started,
            held: Mutex::new((Instant::now(), Vec::new())),
            filed: AtomicUsize::new(0),
            refused: Mutex::new(None),
        }
    }
}

/// How long the receipts of members that ended are held before they are filed: one look at the
/// checkout, which takes as long as a short member's runs, is enough for all of them.
const HELD: Duration = Duration::from_secs(20);

/// What files a run's receipts as its members end ([`Store::filing`]).
struct Filing<'f> {
    root: &'f Path,
    place: &'f Path,
    head: &'f str,
    keys: &'f Keys,
    started: &'f str,
    /// When the receipts were last filed, and those made since.
    held: Mutex<(Instant, Vec<J>)>,
    filed: AtomicUsize,
    /// Why receipts were not filed, the first time it happened.
    refused: Mutex<Option<String>>,
}

/// What a lock holds, whatever became of the worker that held it last.
fn locked<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Filing<'_> {
    /// Whether the checkout is still the commit the keys were read at.
    fn unmoved(&self) -> Result<bool, String> {
        let head = ledger::resolve(self.root, "HEAD").map_err(|e| e.to_string())?;
        Ok(head == self.head && ledger::tree_is_clean(self.root).map_err(|e| e.to_string())?)
    }

    /// A receipt for a member that ran: SAME a pass, NONDETERMINISTIC a fail, FAILING, STALLED and
    /// NOT-MEASURED unmeasured, since none is a verdict on determinism. None for a member with no
    /// key.
    fn receipt(&self, result: &Judged) -> Option<J> {
        let Some(Key::Keyed(digest)) = self.keys.key.get(&result.path) else {
            return None;
        };
        let (verdict, why) = match result.verdict {
            Verdict::Same => ("pass", J::Null),
            Verdict::Nondeterministic => ("fail", J::Null),
            Verdict::NotMeasured | Verdict::Failing | Verdict::Stalled => {
                ("unmeasured", J::s(result.detail.clone()))
            }
        };
        Some(J::Dict(vec![
            ("schema".into(), J::Int(ledger::SCHEMA)),
            ("lane".into(), J::s(LANE)),
            ("lane_id".into(), J::s(lane_id(&result.path))),
            ("part_or_leg".into(), J::s(result.path.clone())),
            ("digest".into(), J::s(digest.clone())),
            ("argv".into(), J::strs(argv_of(&result.path))),
            ("verdict".into(), J::s(verdict)),
            ("judged".into(), J::s(result.verdict.name())),
            ("detail".into(), J::s(result.detail.clone())),
            ("unmeasured_why".into(), why),
            (
                "executor".into(),
                J::Dict(vec![("kind".into(), J::s("gate"))]),
            ),
            ("started".into(), J::s(self.started)),
            ("ended".into(), J::s(ledger::now())),
            ("commit".into(), J::s(self.head)),
            ("recorded_ns".into(), J::Int(ledger::recorded_ns() as i64)),
        ]))
    }

    /// A member ended: its receipt is filed, with the others held, once `HELD` has passed since
    /// any was.
    fn ended(&self, result: &Judged) {
        let Some(receipt) = self.receipt(result) else {
            return;
        };
        let due = {
            let mut held = locked(&self.held);
            held.1.push(receipt);
            held.0.elapsed() >= HELD
        };
        if due {
            self.file();
        }
    }

    /// File the receipts held, when the checkout is what it was: none is, when it moved.
    fn file(&self) {
        let receipts = {
            let mut held = locked(&self.held);
            held.0 = Instant::now();
            std::mem::take(&mut held.1)
        };
        if receipts.is_empty() {
            return;
        }
        let filed = self.unmoved().and_then(|unmoved| {
            if !unmoved {
                return Err("the checkout moved while the members ran".into());
            }
            for receipt in &receipts {
                ledger::write_receipt_in(self.place, receipt).map_err(|e| e.to_string())?;
                self.filed.fetch_add(1, Ordering::Relaxed);
            }
            Ok(())
        });
        if let Err(why) = filed {
            locked(&self.refused).get_or_insert(why);
        }
    }

    /// File what is still held: how many receipts were filed, and why any was not.
    fn done(self) -> (usize, Option<String>) {
        self.file();
        (self.filed.into_inner(), locked(&self.refused).take())
    }
}

fn lane_id(member: &str) -> String {
    format!("{LANE}:{member}")
}

fn argv_of(member: &str) -> Vec<String> {
    vec!["python3".into(), member.into(), SELFTEST.into()]
}

/// Every member's key, and the members a receipt spares. A tabled member is spared nothing.
fn keys_of(
    store: &mut Store<'_>,
    paths: &[String],
    tabled: &BTreeSet<String>,
) -> Result<Keys, String> {
    let mut keys = Keys::default();
    for path in paths {
        let key = store.key(path);
        let spared = match &key {
            Key::Keyed(digest) if !tabled.contains(path) => store.inherited(path, digest)?,
            _ => None,
        };
        if let Some(commit) = spared {
            keys.inherited.insert(path.clone(), commit);
        }
        keys.key.insert(path.clone(), key);
        hold::got_further();
    }
    Ok(keys)
}

/// How many of the slowest members the summary names.
const SLOWEST: usize = 5;

/// The summary line of the `n` members that took longest, slowest first.
fn slowest(results: &[Judged], n: usize) -> String {
    let mut by_time: Vec<&Judged> = results.iter().filter(|r| r.receipt.is_none()).collect();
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
                &BTreeMap::new(),
                &host_runner(cx, &tmp.path, &given),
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
            &BTreeMap::new(),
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
    Arg::value(&["--stall"], "stall")
        .float()
        .default("300.0")
        .help("the stall guard of one run, in seconds (default 300)"),
])
.description(
    "R4745 (no register item) -- a Python selftest ends the same and says the same when it is run",
)
.groups(&[Group {
    dests: &["check", "selftest", "list"],
    required: true,
}]);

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

    fn check(&self, cx: &Context) -> Report {
        check(cx, STALL_S)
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
        let guard = args
            .value("stall")
            .and_then(|stall| stall.parse::<f64>().ok())
            .unwrap_or(STALL_S);
        check(cx, guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::sync::Mutex;
    use wz_corpus::scratch::Fixture;
    use wz_corpus::trace::Tracer;
    use wz_plan::digest::Machine;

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
    fn python_selftest_determinism_refuses_a_tree_it_cannot_read_and_no_mode() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 1);
        assert!(report
            .stderr
            .starts_with("python-selftest-determinism: FAIL -- "));
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .contains("one of the arguments --check --selftest --list is required"));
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
            &BTreeMap::new(),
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
            receipt: None,
        };
        let mut spared = judged("e.py", 90.0);
        spared.receipt = Some("c0ffee".into());
        let results = [
            judged("a.py", 1.0),
            judged("b.py", 30.5),
            judged("c.py", 7.0),
            judged("d.py", 7.0),
            // Red when a member a receipt judged is named for the time of a run it did not make.
            spared,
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

    const STEADY: &str = "import sys\n\nif \"--selftest\" in sys.argv:\n    print(\"one\")\n";
    const JUDGE: &str = "judge.rs";

    /// The tree a commit needs for the planner to read it, the judge, and five members: two
    /// steady, one that reads the environment, one that runs a lane, one with a row.
    fn receipt_clone() -> Fixture {
        let fx = Fixture::new();
        let reads_home = "import os\nimport sys\n\nif \"--selftest\" in sys.argv:\n    \
                          print(os.environ.get(\"HOME\", \"\"))\n";
        let runs_a_lane = "import subprocess\nimport sys\n\nif \"--selftest\" in sys.argv:\n    \
                           subprocess.run([\"bash\", \"scripts/run-ci.sh\", \"--layer\", \"A\"])\n";
        fx.commit(
            &[
                ("scripts/run-ci.sh", Some("#!/usr/bin/env bash\n")),
                (".github/workflows/ci.yml", Some("name: ci\n")),
                (JUDGE, Some("// judges two runs\n")),
                ("scripts/a.py", Some(STEADY)),
                ("scripts/b.py", Some(STEADY)),
                ("scripts/env.py", Some(reads_home)),
                ("scripts/runs.py", Some(runs_a_lane)),
                ("scripts/tabled.py", Some(STEADY)),
            ],
            &[],
        );
        fx
    }

    #[test]
    fn python_selftest_determinism_runs_only_the_members_whose_inputs_moved() {
        let fx = receipt_clone();
        let machine = |_: Option<&str>| -> Machine {
            ["rustc", "cargo", "cc", "python", "machine"]
                .iter()
                .map(|k| (k.to_string(), "one".to_string()))
                .collect()
        };
        let reader: EnvReader = &machine;
        let paths: Vec<String> = ["a", "b", "env", "runs", "tabled"]
            .iter()
            .map(|name| format!("scripts/{name}.py"))
            .collect();
        let table = format!(
            "{}\nscripts/tabled.py\tits output differs\n",
            HEADER.join("\t")
        );
        let tabled: BTreeSet<String> = ["scripts/tabled.py".to_string()].into();
        let place = wz_corpus::scratch::TempDir::new("psd-receipts-").unwrap();
        let at_home = |home: &str| vec![("HOME".to_string(), home.to_string())];
        let home = Mutex::new(at_home("/home/a"));
        let ran = Mutex::new(BTreeSet::new());
        let differ = AtomicBool::new(false);
        let runner = |path: &str, env: &[(&str, String)], _: f64| {
            ran.lock().unwrap().insert(path.to_string());
            let stdout = if differ.load(Ordering::Relaxed) {
                format!("{}\n", env[0].1)
            } else {
                "one\n".to_string()
            };
            Ok(Run {
                rc: Some(0),
                stdout,
                stderr: String::new(),
                seconds: 0.0,
            })
        };
        // One run of the gate over the clone's HEAD: the members that ran, the keys and the
        // receipts filed.
        let round = || {
            let home = home.lock().unwrap().clone();
            let mut store = Store::open(fx.root(), JUDGE, Some(reader), place.path.clone(), &home)
                .expect("a store");
            let keys = keys_of(&mut store, &paths, &tabled).expect("the keys");
            let filing = store.filing(&keys, "now");
            ran.lock().unwrap().clear();
            let (results, _) = judge(
                &paths,
                &keys.inherited,
                &runner,
                &table,
                STALL_S,
                Told {
                    ended: &|result: &Judged| filing.ended(result),
                    ordered: &mut |_, _| {},
                },
                &itself,
            )
            .expect("a judgement");
            let (filed, refused) = filing.done();
            assert_eq!(refused, None);
            let ran: Vec<String> = ran.lock().unwrap().iter().cloned().collect();
            (ran, keys, filed, results)
        };
        let names = |ran: &[String]| -> Vec<String> {
            ran.iter()
                .map(|p| {
                    p.trim_start_matches("scripts/")
                        .trim_end_matches(".py")
                        .to_string()
                })
                .collect()
        };

        let (ran, _, filed, _) = round();
        assert_eq!(names(&ran), ["a", "b", "env", "runs", "tabled"]);
        // Red when a member that reads the environment it is given has no key.
        assert_eq!(filed, 4, "a receipt for each keyed member that ran");

        let (ran, keys, filed, results) = round();
        // Red when a member a pass at its digest judges runs again, or a tabled one does not, or one
        // with no key.
        assert_eq!(names(&ran), ["runs", "tabled"]);
        // Red when a member with no key says nothing of why.
        match keys.key.get("scripts/runs.py") {
            Some(Key::Unkeyed(why)) => assert!(why.contains("lane"), "{why}"),
            other => panic!("the member that runs a lane is keyed: {other:?}"),
        }
        let head = ledger::resolve(fx.root(), "HEAD").unwrap();
        assert_eq!(keys.inherited.get("scripts/a.py"), Some(&head));
        let spared = results.iter().find(|r| r.path == "scripts/b.py").unwrap();
        assert_eq!(
            (spared.verdict, spared.receipt.as_deref()),
            (Verdict::Same, Some(head.as_str()))
        );
        assert_eq!(filed, 1);

        // Red when a member whose own text moved is spared, or one whose text did not runs.
        let moved = STEADY.replace("one", "two");
        fx.commit(&[("scripts/b.py", Some(moved.as_str()))], &[]);
        assert_eq!(names(&round().0), ["b", "runs", "tabled"]);

        // Red when a variable a member is given is in no key: it would be judged by a run in
        // another environment.
        *home.lock().unwrap() = at_home("/home/b");
        assert_eq!(names(&round().0), ["a", "b", "env", "runs", "tabled"]);
        assert_eq!(names(&round().0), ["runs", "tabled"]);

        // Red when the code that judges the runs is not in every key.
        fx.commit(&[(JUDGE, Some("// judges two runs again\n"))], &[]);
        assert_eq!(names(&round().0), ["a", "b", "env", "runs", "tabled"]);

        // Red when a key that was judged NONDETERMINISTIC is inherited after a later pass.
        differ.store(true, Ordering::Relaxed);
        fx.commit(&[(JUDGE, Some("// judges two runs a third way\n"))], &[]);
        let (_, _, filed, results) = round();
        assert_eq!(filed, 4);
        assert!(results
            .iter()
            .all(|r| r.verdict == Verdict::Nondeterministic));
        differ.store(false, Ordering::Relaxed);
        assert_eq!(names(&round().0), ["a", "b", "env", "runs", "tabled"]);
        assert_eq!(names(&round().0), ["a", "b", "env", "runs", "tabled"]);
    }

    #[test]
    fn python_selftest_determinism_gives_a_run_the_variables_it_names_and_keys_by_them() {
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
        // Red when what of the machine a run may take is in its key: each grant would be a run.
        let keyed = keyed_of(&given);
        assert_eq!(
            keyed.keys().map(String::as_str).collect::<Vec<_>>(),
            ["HOME", "LC_ALL", "WZ_X"]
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
        let run = host_runner(&cx, &tmp.path, &given)("x.py", &[("TMPDIR", "/t".into())], 300.0)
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
    fn python_selftest_determinism_keeps_its_receipts_where_the_machine_does() {
        let given = |vars: &[(&str, &str)]| -> Vec<(String, String)> {
            vars.iter()
                .map(|(n, v)| (n.to_string(), v.to_string()))
                .collect()
        };
        let cache = PathBuf::from("/c/watching-zenoh/selftest-twice");
        assert_eq!(
            machine_store(&given(&[("HOME", "/h"), ("XDG_CACHE_HOME", "/c")])),
            Ok(cache)
        );
        // Red when an empty variable is taken for a place: the store would be below the working
        // directory.
        assert_eq!(
            machine_store(&given(&[("HOME", "/h"), ("XDG_CACHE_HOME", "")])),
            Ok(PathBuf::from("/h/.cache/watching-zenoh/selftest-twice"))
        );
        assert!(machine_store(&given(&[("HOME", "")])).is_err());
    }

    #[test]
    fn python_selftest_determinism_removes_the_receipts_it_has_kept_long_enough() {
        let place = wz_corpus::scratch::TempDir::new("psd-sweep-").unwrap();
        let digest = place.path.join(LANE).join("ab").join("abcd");
        std::fs::create_dir_all(&digest).unwrap();
        std::fs::write(digest.join("x.json"), "{}").unwrap();
        let tracer = Tracer::default();
        let receipts = tracer.outside(RECEIPTS);
        let written = receipts.metadata(&digest).unwrap().modified().unwrap();
        // Red when a receipt is removed before its time, or kept past it.
        sweep(
            receipts,
            &place.path,
            written + KEPT - Duration::from_secs(1),
        );
        assert!(receipts.exists(&digest));
        sweep(receipts, &place.path, written + KEPT);
        assert!(!receipts.exists(&digest));
        // A store that is not there yet is nothing to sweep.
        sweep(receipts, &place.path.join("none"), written);
    }

    #[test]
    fn python_selftest_determinism_files_no_receipt_for_bytes_it_did_not_judge() {
        let fx = receipt_clone();
        let machine = |_: Option<&str>| -> Machine { Machine::new() };
        let reader: EnvReader = &machine;
        let paths = vec!["scripts/a.py".to_string()];
        let place = wz_corpus::scratch::TempDir::new("psd-receipts-").unwrap();
        let open =
            |judge: &str| Store::open(fx.root(), judge, Some(reader), place.path.clone(), &[]);
        let mut store = open(JUDGE).expect("a store");
        let keys = keys_of(&mut store, &paths, &BTreeSet::new()).expect("the keys");
        let same = Judged {
            path: "scripts/a.py".into(),
            verdict: Verdict::Same,
            seconds: 0.0,
            detail: String::new(),
            receipt: None,
        };
        // Red when a commit made while the members ran still gets their receipts.
        fx.commit(&[("scripts/b.py", Some("X = 2\n"))], &[]);
        let filing = store.filing(&keys, "now");
        filing.ended(&same);
        assert_eq!(
            filing.done(),
            (
                0,
                Some("the checkout moved while the members ran".to_string())
            )
        );
        // Red when a checkout that is not its commit reads or files a receipt.
        std::fs::write(fx.root().join("untracked.txt"), "x\n").unwrap();
        let refused = open(JUDGE).err();
        assert!(
            refused
                .as_deref()
                .is_some_and(|why| why.contains("not its commit")),
            "{refused:?}"
        );
        // Red when a judge that is not in the tree keys anything.
        std::fs::remove_file(fx.root().join("untracked.txt")).unwrap();
        let refused = open("no-judge.rs").err();
        assert!(
            refused
                .as_deref()
                .is_some_and(|why| why.contains("no-judge.rs")),
            "{refused:?}"
        );
    }
}
