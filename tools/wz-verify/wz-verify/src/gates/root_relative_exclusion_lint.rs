// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `root-relative-exclusion`: a walk's exclusion is tested on a path relative to the walked root,
//! never on the absolute one.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! root_relative_exclusion_lint`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A walk's exclusion is tested on a path relative to the walked root, never on the absolute one:
//! an ancestor of the root named like an excluded directory (`target`) otherwise matches every file
//! and the walk yields nothing. The population is every `<str> in <expr>.parts` test in a tracked
//! Python file; one made on an absolute path is a finding, and a population under its floor is a
//! failure.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.py` files: the tracked ones and the untracked ones git
//!    does not ignore, where the Python asks `git ls-files '*.py'` (tracked only).
//! 2. A test's source is written by this file's own `ast.unparse` of the expressions such a test
//!    is made of (names, constants, attributes, calls, subscripts, slices, tuples, lists, starred
//!    and keyword arguments, binary and unary operators, comparisons); an expression of another
//!    kind inside a test is written `...`, where the Python writes it out.
//! 3. A python file the corpus's parser refuses is an input error naming the parser's message,
//!    which is not CPython's `SyntaxError` text.

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::ast::{BinOpKind, CmpOp, Id, Tree, C, K};
use wz_corpus::{py, pyparse, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// A minimum: a population under it has stopped being graded.
///
/// It was 8 while 26 tests stood in the Python gates. The gates ported to `tools/wz-verify` took
/// theirs with them. A port walks the corpus, whose paths are relative to its root by construction
/// ([`Corpus::files`]), or descends a directory testing each entry's own name (`stack_bound_gate`),
/// which never sees an ancestor of the root; so the class this lint grades is not written there.
/// 6 tests remain in the scripts that stay, and the floor sits under them.
const POPULATION_FLOOR: usize = 4;

/// One test: (line, source, whether its path is relative).
type Test = (u32, String, bool);

fn is_func(tree: &Tree, id: Id) -> bool {
    matches!(tree.kind(id), K::FunctionDef { .. } | K::Lambda { .. })
}

/// Every node of `scope` a nested function does not own, in the order the Python's stack walk
/// yields them.
fn own_nodes(tree: &Tree, scope: Id) -> Vec<Id> {
    let mut out = Vec::new();
    let mut stack = tree.children(scope);
    while let Some(node) = stack.pop() {
        out.push(node);
        if is_func(tree, node) {
            continue;
        }
        stack.extend(tree.children(node));
    }
    out
}

/// Whether `value` is a `<x>.relative_to(...)` call.
fn is_relative_call(tree: &Tree, value: Id) -> bool {
    match tree.kind(value) {
        K::Call { func, .. } => {
            matches!(tree.kind(*func), K::Attribute { attr, .. } if attr == "relative_to")
        }
        _ => false,
    }
}

/// (bound from relative_to, bound from anything else) in this scope.
fn bindings(tree: &Tree, scope: Id) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut from_rel = BTreeSet::new();
    let mut from_other = BTreeSet::new();
    for node in own_nodes(tree, scope) {
        let (targets, value): (Vec<Id>, Option<Id>) = match tree.kind(node) {
            K::Assign { targets, value } => (targets.clone(), Some(*value)),
            K::AnnAssign { target, value, .. } => (vec![*target], *value),
            K::NamedExpr { target, value } => (vec![*target], Some(*value)),
            _ => continue,
        };
        let relative = value.is_some_and(|v| is_relative_call(tree, v));
        for target in targets {
            if let K::Name { id, .. } = tree.kind(target) {
                if relative {
                    from_rel.insert(id.clone());
                } else {
                    from_other.insert(id.clone());
                }
            }
        }
    }
    (from_rel, from_other)
}

/// Every scope, as the chain of scopes enclosing it, module first.
fn scope_chains(tree: &Tree) -> Vec<Vec<Id>> {
    fn walk(tree: &Tree, scope: Id, enclosing: &[Id], chains: &mut Vec<Vec<Id>>) {
        let mut chain = enclosing.to_vec();
        chain.push(scope);
        chains.push(chain.clone());
        for node in own_nodes(tree, scope) {
            if is_func(tree, node) {
                walk(tree, node, &chain, chains);
            }
        }
    }
    let mut chains = Vec::new();
    walk(tree, tree.root, &[], &mut chains);
    chains
}

fn binop(op: BinOpKind) -> &'static str {
    match op {
        BinOpKind::Add => "+",
        BinOpKind::Sub => "-",
        BinOpKind::Mult => "*",
        BinOpKind::MatMult => "@",
        BinOpKind::Div => "/",
        BinOpKind::Mod => "%",
        BinOpKind::Pow => "**",
        BinOpKind::LShift => "<<",
        BinOpKind::RShift => ">>",
        BinOpKind::BitOr => "|",
        BinOpKind::BitXor => "^",
        BinOpKind::BitAnd => "&",
        BinOpKind::FloorDiv => "//",
    }
}

fn cmpop(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "==",
        CmpOp::NotEq => "!=",
        CmpOp::Lt => "<",
        CmpOp::LtE => "<=",
        CmpOp::Gt => ">",
        CmpOp::GtE => ">=",
        CmpOp::Is => "is",
        CmpOp::IsNot => "is not",
        CmpOp::In => "in",
        CmpOp::NotIn => "not in",
    }
}

/// Whether `ast.unparse` writes `id` without parentheses where an atom is wanted.
fn atomic(tree: &Tree, id: Id) -> bool {
    match tree.kind(id) {
        K::Constant(C::Int(_) | C::Float(_)) => false,
        K::Name { .. }
        | K::Constant(_)
        | K::Attribute { .. }
        | K::Call { .. }
        | K::Subscript { .. }
        | K::List { .. }
        | K::Tuple { .. } => true,
        _ => false,
    }
}

fn atom(tree: &Tree, id: Id) -> String {
    let text = unparse(tree, id);
    if atomic(tree, id) {
        text
    } else {
        format!("({text})")
    }
}

/// `ast.unparse` of the expressions a parts test is made of.
fn unparse(tree: &Tree, id: Id) -> String {
    let all = |ids: &[Id]| ids.iter().map(|i| unparse(tree, *i)).collect::<Vec<_>>();
    match tree.kind(id) {
        K::Name { id, .. } => id.clone(),
        K::Constant(c) => match c {
            C::Str(s) => py_str(s),
            C::True => "True".into(),
            C::False => "False".into(),
            C::None => "None".into(),
            C::Ellipsis => "...".into(),
            C::Int(Some(n)) => n.to_string(),
            _ => "...".into(),
        },
        K::Attribute { value, attr, .. } => format!("{}.{attr}", atom(tree, *value)),
        K::Call {
            func,
            args,
            keywords,
        } => {
            let mut parts = all(args);
            parts.extend(all(keywords));
            format!("{}({})", atom(tree, *func), parts.join(", "))
        }
        K::Keyword { arg, value } => match arg {
            Some(name) => format!("{name}={}", unparse(tree, *value)),
            None => format!("**{}", unparse(tree, *value)),
        },
        K::Starred { value, .. } => format!("*{}", unparse(tree, *value)),
        K::Subscript { value, slice, .. } => {
            let inner = match tree.kind(*slice) {
                K::Tuple { elts, .. } if !elts.is_empty() => all(elts).join(", "),
                _ => unparse(tree, *slice),
            };
            format!("{}[{inner}]", atom(tree, *value))
        }
        K::Slice { lower, upper, step } => {
            let part = |x: &Option<Id>| x.map_or(String::new(), |i| unparse(tree, i));
            match step {
                Some(_) => format!("{}:{}:{}", part(lower), part(upper), part(step)),
                None => format!("{}:{}", part(lower), part(upper)),
            }
        }
        K::Tuple { elts, .. } => match elts.len() {
            1 => format!("({},)", unparse(tree, elts[0])),
            _ => format!("({})", all(elts).join(", ")),
        },
        K::List { elts, .. } => format!("[{}]", all(elts).join(", ")),
        K::BinOp { left, op, right } => {
            format!(
                "{} {} {}",
                atom(tree, *left),
                binop(*op),
                atom(tree, *right)
            )
        }
        K::Compare {
            left,
            ops,
            comparators,
        } => {
            let mut out = atom(tree, *left);
            for (op, right) in ops.iter().zip(comparators) {
                out.push_str(&format!(" {} {}", cmpop(*op), atom(tree, *right)));
            }
            out
        }
        _ => "...".into(),
    }
}

/// (line, source, is_relative) for each `<str> in <expr>.parts` test, sorted.
pub fn parts_tests(text: &str) -> Result<Vec<Test>, String> {
    let tree = pyparse::parse(text)?;
    let mut verdicts: BTreeMap<(u32, String), bool> = BTreeMap::new();
    for chain in scope_chains(&tree) {
        let mut from_rel = BTreeSet::new();
        let mut from_other = BTreeSet::new();
        for scope in &chain {
            let (rel, other) = bindings(&tree, *scope);
            from_rel.extend(rel);
            from_other.extend(other);
        }
        let safe: BTreeSet<&String> = from_rel.difference(&from_other).collect();
        let scope = *chain.last().expect("a chain ends at its scope");
        for node in own_nodes(&tree, scope) {
            let K::Compare {
                ops, comparators, ..
            } = tree.kind(node)
            else {
                continue;
            };
            if ops.len() != 1 || !matches!(ops[0], CmpOp::In | CmpOp::NotIn) {
                continue;
            }
            let K::Attribute { value, attr, .. } = tree.kind(comparators[0]) else {
                continue;
            };
            if attr != "parts" {
                continue;
            }
            let relative = is_relative_call(&tree, *value)
                || matches!(tree.kind(*value), K::Name { id, .. } if safe.contains(id));
            verdicts.insert((tree.line(node), unparse(&tree, node)), relative);
        }
    }
    Ok(verdicts
        .into_iter()
        .map(|((line, src), rel)| (line, src, rel))
        .collect())
}

/// Every python file of the tree, in git's order, with its text.
fn python_files(corpus: &Corpus) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for path in corpus.entries().keys().filter(|p| p.ends_with(".py")) {
        let Some(file) = corpus.file(path) else {
            continue;
        };
        let text = file
            .text()
            .map_err(|e| format!("{} is not readable ({e})", root_join(corpus, path)))?;
        out.push((path.clone(), py::universal_newlines(text)));
    }
    Ok(out)
}

fn root_join(corpus: &Corpus, path: &str) -> String {
    corpus
        .root()
        .map_or(path.to_string(), |r| r.join(path).display().to_string())
}

/// (offenders, population) over every python file; Err is an input error.
fn audit(corpus: &Corpus) -> Result<(Vec<String>, usize, Vec<String>), String> {
    let mut offenders = Vec::new();
    let mut all = Vec::new();
    let mut population = 0;
    for (path, text) in python_files(corpus)? {
        let tests = parts_tests(&text)
            .map_err(|e| format!("{} does not parse ({e})", root_join(corpus, &path)))?;
        for (line, src, relative) in tests {
            population += 1;
            all.push(format!("{path}:{line}  {src}"));
            if !relative {
                offenders.push(format!("{path}:{line}  {src}"));
            }
        }
    }
    Ok((offenders, population, all))
}

/// The selftest's classification cases: (label, source, relative wanted).
const CASES: &[(&str, &str, bool)] = &[
    (
        "an absolute parts test is caught",
        "def f(root):\n    for path in root.rglob('*.rs'):\n        if 'target' in path.parts:\n            continue\n",
        false,
    ),
    (
        "a bound relative name passes",
        "def f(root):\n    for path in root.rglob('*.rs'):\n        rel = path.relative_to(root)\n        if 'target' in rel.parts:\n            continue\n",
        true,
    ),
    (
        "an inline relative_to passes",
        "def f(root):\n    for path in root.rglob('*.rs'):\n        if 'target' in path.relative_to(root).parts:\n            continue\n",
        true,
    ),
    (
        "a name rebound from an absolute path is caught",
        "def f(root, other):\n    for path in root.rglob('*.rs'):\n        rel = path.relative_to(root)\n        if other:\n            rel = path\n        if 'target' in rel.parts:\n            continue\n",
        false,
    ),
    (
        "a relative name from another function does not carry",
        "def g(root, path):\n    rel = path.relative_to(root)\n    return rel\ndef f(root):\n    for rel in root.rglob('*.rs'):\n        if 'target' in rel.parts:\n            continue\n",
        false,
    ),
    (
        "an absolute `not in` test is caught too",
        "def f(root):\n    for path in root.rglob('*.rs'):\n        if 'target' not in path.parts:\n            keep(path)\n",
        false,
    ),
];

/// Sources that hold no parts test.
const NOT_TESTS: &[(&str, &str)] = &[
    (
        "an index into parts is not a membership test",
        "n = path.parts[0]\n",
    ),
    ("a length of parts is not one", "n = len(path.parts)\n"),
    (
        "a membership test on something else is not one",
        "if 'a' in path.name:\n    pass\n",
    ),
];

fn tests_repr(tests: &[Test]) -> String {
    let items: Vec<String> = tests
        .iter()
        .map(|(line, src, rel)| {
            format!(
                "({line}, {}, {})",
                py_str(src),
                if *rel { "True" } else { "False" }
            )
        })
        .collect();
    format!("[{}]", items.join(", "))
}

fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (label, source, want) in CASES {
        match parts_tests(source) {
            Err(e) => failures.push(format!("{label}: <selftest> does not parse ({e})")),
            Ok(got) if got.len() != 1 => failures.push(format!(
                "{label}: expected exactly one test, got {}",
                tests_repr(&got)
            )),
            Ok(got) if got[0].2 != *want => failures.push(format!(
                "{label}: read as {}",
                if got[0].2 { "relative" } else { "absolute" }
            )),
            Ok(_) => {}
        }
    }
    for (label, source) in NOT_TESTS {
        match parts_tests(source) {
            Ok(got) if got.is_empty() => {}
            Ok(got) => failures.push(format!("{label}: counted {}", tests_repr(&got))),
            Err(e) => failures.push(format!("{label}: <selftest> does not parse ({e})")),
        }
    }
    failures
}

/// The gate.
pub struct RootRelativeExclusion;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RootRelativeExclusion;

impl RootRelativeExclusion {
    fn run(&self, cx: &Context, verbose: bool) -> Report {
        let mut report = Report::default();
        let audited = cx
            .corpus()
            .map_err(|e| format!("cannot list tracked python ({e})"))
            .and_then(audit);
        let (offenders, population, all) = match audited {
            Ok(done) => done,
            Err(message) => {
                report.out(format!("  root-relative-exclusion: INPUT -- {message}"));
                report.code = 2;
                return report;
            }
        };
        if population < POPULATION_FLOOR {
            report.out(format!(
                "  root-relative-exclusion: INPUT -- graded {population} parts test(s), under the floor of {POPULATION_FLOOR}. A lint whose population went to zero reports green while grading nothing"
            ));
            report.code = 2;
            return report;
        }
        if !offenders.is_empty() {
            report.out(format!(
                "  root-relative-exclusion: FAIL -- {} of {population} exclusion(s) test a path's components on the ABSOLUTE path. Whether that is equivalent to the relative one is a fact about where the walked root happens to sit, which is the environment's choice and not this file's:",
                offenders.len()
            ));
            for line in offenders {
                report.out(format!("    {line}"));
            }
            report.code = 1;
            return report;
        }
        if verbose {
            for line in all {
                report.out(format!("    {line}"));
            }
        }
        report.out(format!(
            "  root-relative-exclusion: {population} path-component exclusion(s), every one tested on a path relative to the root its walk was given"
        ));
        report
    }
}

impl Gate for RootRelativeExclusion {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify root_relative_exclusion_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.run(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        for line in &failures {
            report.out(format!(
                "  root-relative-exclusion: SELFTEST FAIL -- {line}"
            ));
        }
        if !failures.is_empty() {
            report.code = 1;
            return report;
        }
        report.out("  root-relative-exclusion: selftest ok -- absolute caught, relative passes, a rebound name is not laundered");
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let unknown: Vec<&str> = argv
            .iter()
            .map(String::as_str)
            .filter(|a| !matches!(*a, "--selftest" | "--verbose"))
            .collect();
        if !unknown.is_empty() {
            let mut report = Report::default();
            report.out(format!(
                "  root-relative-exclusion: unknown argument(s): {}",
                unknown.join(" ")
            ));
            report.code = 2;
            return report;
        }
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        self.run(cx, argv.iter().any(|a| a == "--verbose"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "root_relative_exclusion_lint");
    }

    #[test]
    fn root_relative_exclusion_lint_every_selftest_case_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn root_relative_exclusion_lint_writes_a_test_as_ast_unparse_does() {
        let got = parts_tests(
            "def f(root, p):\n    if \"target\" not in p.relative_to(root).parts:\n        pass\n",
        )
        .unwrap();
        assert_eq!(
            got,
            [(
                2,
                "'target' not in p.relative_to(root).parts".to_string(),
                true
            )]
        );
    }

    #[test]
    fn root_relative_exclusion_lint_grades_a_tree_and_its_floor() {
        let absolute = "def f(root):\n    for p in root.rglob('*'):\n        if 'target' in p.parts:\n            pass\n";
        let corpus = Corpus::in_memory([("a.py", absolute), ("b.txt", absolute)]);
        let (offenders, population, _) = audit(&corpus).unwrap();
        assert_eq!(population, 1);
        assert_eq!(offenders, ["a.py:3  'target' in p.parts"]);
    }

    #[test]
    fn root_relative_exclusion_lint_refuses_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = RootRelativeExclusion.main(&cx, &["--check".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stdout,
            "  root-relative-exclusion: unknown argument(s): --check\n"
        );
    }
}
