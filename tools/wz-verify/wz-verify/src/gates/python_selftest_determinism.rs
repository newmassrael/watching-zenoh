// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `python-selftest-determinism`: the population of Python selftests the script runs twice.
//!
//! The port of the static mode of `scripts/lib/python_selftest_determinism.py`: `--list`, the
//! tracked `.py` files below `scripts/` whose code reads `--selftest` from its command line,
//! each read for the shape that takes it (`ARMS`), and a file that carries the constant in no
//! such shape named on stderr, exit 1.
//!
//! Deliberate differences:
//!
//! 1. `--check` runs every member's selftest twice under two hash seeds and two temporary
//!    directories, and `--selftest` runs fixture scripts the same way: both start `python3`,
//!    which belongs to the lane. The port ends each with one line naming the script on stderr,
//!    exit 2. The gate's own selftest drives the rows of the script's selftest that read no run:
//!    the members, the finding for an unread constant and the shapes.
//! 2. A file is parsed by `wz_corpus::pyparse` (CPython 3.12's grammar) where the script uses
//!    the interpreter that runs it; a file that only another grammar accepts is read differently.
//! 3. A file that is not UTF-8 is read with replacement characters, as the script reads it, but a
//!    byte the corpus cannot read ends the run with `python-selftest-determinism: FAIL -- <why>`
//!    on stderr, exit 1.

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{Tree, C, K};
use wz_corpus::pyparse;
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Report};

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

/// The shapes of `ARMS` in which a tree reads the constant.
fn arms_in(tree: &Tree) -> Vec<&'static str> {
    let mut found = Vec::new();
    for node in tree.walk(tree.root) {
        let arm = match tree.kind(node) {
            K::Call { func, args, .. }
                if matches!(tree.kind(*func), K::Attribute { attr, .. } if attr == "add_argument")
                    && args.iter().any(|&a| is_flag(tree, a)) =>
            {
                "argparse"
            }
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
    found
}

/// How a file's code reads `--selftest`; none for code that does not carry it.
fn arm_of(source: &str) -> Option<Arm> {
    let Ok(tree) = pyparse::parse(source) else {
        return Some(Arm::Unparsed);
    };
    if !tree.walk(tree.root).into_iter().any(|n| is_flag(&tree, n)) {
        return None;
    }
    let found = arms_in(&tree);
    Some(
        ARMS.iter()
            .copied()
            .find(|arm| found.contains(arm))
            .map_or(Arm::Unread, Arm::Read),
    )
}

/// The members of a population (path and text) and the files that carry the constant in no
/// shape this reads, each sorted.
fn members(sources: &[(String, String)]) -> (Vec<String>, Vec<String>) {
    let mut sorted: Vec<&(String, String)> = sources.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let (mut member, mut unread) = (Vec::new(), Vec::new());
    for (path, source) in sorted {
        match arm_of(source) {
            Some(Arm::Unread) => unread.push(path.clone()),
            Some(_) => member.push(path.clone()),
            None => {}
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

fn unread_findings(unread: &[String]) -> Vec<String> {
    unread
        .iter()
        .map(|path| {
            format!(
                "`{path}` carries {SELFTEST} in its code and no shape of ARMS ({}) reads it: add \
                 the shape it uses, or take the constant out",
                ARMS.join(", ")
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
    let shapes: Vec<Option<Arm>> = [
        "scripts/lib/a_argparse.py",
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
                    "scripts/lib/a_match.py",
                ],
        ),
        (
            "the constant in no shape this reads is a finding, never skipped",
            unread == ["scripts/lib/a_passes.py"],
        ),
        (
            "the shapes are named",
            shapes
                == [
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

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for (name, holds) in population_rows() {
        if holds {
            report.out(format!("  selftest -- {name}: ok"));
        } else {
            report.out(format!("  selftest -- {name}: FAIL"));
            failures.push(name);
        }
    }
    if failures.is_empty() {
        report.out("python-selftest-determinism selftest: OK");
    } else {
        report.out(format!(
            "python-selftest-determinism selftest: FAILED: {}",
            failures.join(", ")
        ));
        report.code = 1;
    }
    report
}

/// A mode that starts `python3`: the script's.
fn driver(what: &str) -> Report {
    let mut report = Report::refused(format!(
        "python_selftest_determinism.py: {what} with python3, which is the script's; this port \
         reads only the tree"
    ));
    report.code = 2;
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
        Origin::Script("scripts/lib/python_selftest_determinism.py")
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--list"]
    }

    /// The script's check runs every member (difference 1); what the port holds of the tree is
    /// the population.
    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => list_population(corpus),
            Err(e) => Report::refused(format!("python-selftest-determinism: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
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
            return driver("--selftest runs its fixture scripts twice");
        }
        if args.flag("list") {
            return self.check(cx);
        }
        driver("--check runs each member's selftest twice")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn python_selftest_determinism_population_rows_hold() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("python-selftest-determinism selftest: OK\n"));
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
             and no shape of ARMS (argparse, compare, dispatch, match) reads it: add the shape it \
             uses, or take the constant out\n"
        );
        assert_eq!(report.code, 1);
    }

    #[test]
    fn python_selftest_determinism_refuses_the_run_modes() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        for mode in ["--check", "--selftest"] {
            let report = GATE.main(&cx, &[mode.to_string()]);
            assert_eq!(report.code, 2);
            assert!(report
                .stderr
                .starts_with("python_selftest_determinism.py: "));
        }
        let report = GATE.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .contains("one of the arguments --check --selftest --list is required"));
    }
}
