// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `link-drop-disposition`: every reason a link driver can refuse a write has a decided arm on
//! the session's send gate, and a test that names it.
//!
//! The port of `scripts/lib/link_drop_disposition_gate.py`, whose docstring states the rule and
//! the three anchors it derives the population, the disposition and the witnesses from. It is
//! run with no argument (`run-ci.sh` does), and `--selftest` drives the readers over fixtures.
//!
//! Deliberate differences:
//!
//! 1. A comment is blanked by the corpus's lexer ([`wz_corpus::strip`]) where the script removes
//!    it with `rust_comments.strip_comments`; the readers match names and lines, which a run of
//!    spaces in place of a comment leaves as they were.
//! 2. A file that is not UTF-8 is read with its invalid bytes replaced, where the script dies on
//!    a `UnicodeDecodeError`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, Literals};

use crate::gate::{prog, Context, Gate, Report};
use crate::text::{py_str, py_str_list};

pub const LINK_RS: &str = "crates/wz-session-core/src/link.rs";
pub const DISPOSE_RS: &str = "crates/wz-session-core/src/transport_tx.rs";
pub const TESTS_RS: &str = "crates/wz-runtime-tokio/src/session/tests.rs";
pub const ENUM_NAME: &str = "LinkDropCause";
/// The binding the disposition lives behind.
pub const DISPOSE_ANCHOR: &str = "let dispose = |outcome: crate::link::LinkSendOutcome|";

static VARIANT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*([A-Z][A-Za-z0-9]*)\s*(?:\(|,|=|$)", pyre::M));
static TEST_FN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"#\[test\]\s*(?:\n\s*)*fn\s+([a-z0-9_]+)\s*\(", pyre::NONE));

/// Comment bodies blanked and attribute lines dropped.
pub fn strip_comments(text: &str) -> String {
    let stripped = wz_corpus::strip(text, Literals::Keep);
    py::splitlines(&stripped)
        .into_iter()
        .filter(|line| !py::strip(line).starts_with("#["))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `body` names `name` as a whole word: the script's `\b<name>\b` for a name that starts
/// and ends with a word character, as every variant does. The boundary is checked by hand
/// rather than by `pyre`, whose `\b` is a lookaround that a backtracking engine gives up on in a
/// large body and reports as no match.
fn names(body: &str, name: &str) -> bool {
    let word = |c: char| c == '_' || pyre::unicode_alnum(c);
    let mut from = 0;
    while let Some(at) = body.get(from..).and_then(|rest| rest.find(name)) {
        let at = from + at;
        let before = body[..at].chars().next_back();
        let after = body[at + name.len()..].chars().next();
        if !before.is_some_and(word) && !after.is_some_and(word) {
            return true;
        }
        from = at + body[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The byte offset of the `}` that closes the first `{` at or after `from`, as the script
/// counts: a `}` before any `{` lowers the depth but closes nothing.
fn closing(src: &str, from: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    let mut seen_open = false;
    for (i, b) in src.bytes().enumerate().skip(from) {
        if b == b'{' {
            depth += 1;
            seen_open = true;
        } else if b == b'}' {
            depth -= 1;
            if seen_open && depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// The variant identifiers of `enum <name>` in `src`, in declaration order.
pub fn enum_variants(src: &str, name: &str) -> Vec<String> {
    let head = Re::new(
        &format!(r"\benum\s+{}\s*\{{", pyre::escape(name)),
        pyre::NONE,
    );
    let Some(m) = head.search(src) else {
        return Vec::new();
    };
    let start = m.end() - 1;
    let mut depth: i64 = 0;
    let mut end = None;
    for (i, b) in src.bytes().enumerate().skip(start) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let Some(end) = end else {
        return Vec::new();
    };
    let body = strip_comments(&src[start + 1..end]);
    VARIANT_RE
        .finditer(&body)
        .iter()
        .map(|m| m.g(1).to_string())
        .collect()
}

/// Which variants the disposition closure names, and whether the anchor exists.
pub fn dispose_arms(src: &str, anchor: &str, variants: &[String]) -> (BTreeSet<String>, bool) {
    let Some(at) = src.find(anchor) else {
        return (BTreeSet::new(), false);
    };
    let end = closing(src, at).unwrap_or(src.len());
    let body = strip_comments(&src[at..end]);
    let named = variants
        .iter()
        .filter(|v| names(&body, v))
        .cloned()
        .collect();
    (named, true)
}

/// Variant -> the `#[test]` functions whose body names it.
pub fn witnesses(src: &str, variants: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> =
        variants.iter().map(|v| (v.clone(), Vec::new())).collect();
    for m in TEST_FN_RE.finditer(src) {
        let end = closing(src, m.end()).unwrap_or(src.len());
        let body = strip_comments(&src[m.end()..end]);
        for v in variants {
            if names(&body, v) {
                if let Some(list) = found.get_mut(v) {
                    list.push(m.g(1).to_string());
                }
            }
        }
    }
    found
}

fn report_failures(report: &mut Report, failures: &[String]) {
    if !failures.is_empty() {
        report.err("link-drop-disposition FAIL:");
        for line in failures {
            report.err(format!("  - {line}"));
        }
        report.code = 1;
    }
}

fn check(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for path in [LINK_RS, DISPOSE_RS, TESTS_RS] {
        if corpus.file(path).is_none() {
            failures.push(format!("anchor file missing: {path}"));
        }
    }
    if !failures.is_empty() {
        report_failures(&mut report, &failures);
        return report;
    }
    let text = |path: &str| -> Result<String, String> {
        corpus
            .text(path)
            .map(|t| t.unwrap_or_default().to_string())
            .map_err(|e| e.to_string())
    };
    let (link, dispose, tests) = match (text(LINK_RS), text(DISPOSE_RS), text(TESTS_RS)) {
        (Ok(a), Ok(b), Ok(c)) => (a, b, c),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return Report::refused(e),
    };
    let variants = enum_variants(&link, ENUM_NAME);
    if variants.is_empty() {
        failures.push(format!(
            "derived 0 variants for `{ENUM_NAME}` from {LINK_RS} \u{2014} the population is \
             empty, so this gate has no subject. Fix the reader, do not lower the bar."
        ));
        report_failures(&mut report, &failures);
        return report;
    }
    let (named, anchored) = dispose_arms(&dispose, DISPOSE_ANCHOR, &variants);
    if !anchored {
        failures.push(format!(
            "disposition anchor not found in {DISPOSE_RS}: expected the closure binding \
             `{DISPOSE_ANCHOR}`. A match that moved is not a match that covers."
        ));
    } else {
        for v in &variants {
            if !named.contains(v) {
                failures.push(format!(
                    "`{ENUM_NAME}::{v}` has no arm in the disposition closure \u{2014} decide it \
                     (close the F2 gate, or say in a comment why the link survives this cause)."
                ));
            }
        }
    }
    let seen = witnesses(&tests, &variants);
    let count = |v: &String| seen.get(v).map_or(0, Vec::len);
    for v in &variants {
        if count(v) == 0 {
            failures.push(format!(
                "`{ENUM_NAME}::{v}` is named by no `#[test]` body in {TESTS_RS} \u{2014} an \
                 exhaustive match is a decision, not a proof that the arm fires."
            ));
        }
    }
    let witnessed: Vec<String> = variants
        .iter()
        .map(|v| format!("{v}={}", count(v)))
        .collect();
    report.out(format!(
        "link-drop-disposition: {} cause(s) ({}); {} with an arm; witnesses {}",
        variants.len(),
        variants.join(", "),
        named.len(),
        witnessed.join(", ")
    ));
    report_failures(&mut report, &failures);
    report
}

/// A set of strings as Python prints one (its order sorted here).
fn py_set(set: &BTreeSet<String>) -> String {
    if set.is_empty() {
        return "set()".to_string();
    }
    let items: Vec<String> = set.iter().map(|s| py_str(s)).collect();
    format!("{{{}}}", items.join(", "))
}

const FIXTURE_LINK: &str = concat!(
    "/// Why a driver refused a write.\n",
    "#[derive(Debug)]\n",
    "pub enum LinkDropCause {\n",
    "    /// Named here on purpose: this doc mentions WriterGone.\n",
    "    Oversize,\n",
    "    /// The writer is gone.\n",
    "    WriterGone,\n",
    "}\n",
);
const FIXTURE_ACTIONS: &str = concat!(
    "fn neighbour() {\n",
    "    // WriterGone is named here, in another function.\n",
    "    let _ = LinkDropCause::WriterGone;\n",
    "}\n",
    "fn emit_on_link() {\n",
    "    let dispose = |outcome: crate::link::LinkSendOutcome| {\n",
    "        match cause {\n",
    "            crate::link::LinkDropCause::Oversize => {}\n",
    "        }\n",
    "    };\n",
    "}\n",
);
const FIXTURE_TESTS: &str = concat!(
    "/// This doc names WriterGone but the body does not.\n",
    "#[test]\n",
    "fn doc_only() {\n",
    "    assert!(true);\n",
    "}\n",
    "#[test]\n",
    "fn body_names_it() {\n",
    "    let _ = LinkDropCause::Oversize;\n",
    "}\n",
);

/// The selftest's checks, in its order: `(checks run, failures)`.
fn selftest_checks() -> (usize, Vec<String>) {
    let mut checks = 0;
    let mut failures = Vec::new();
    let got = enum_variants(FIXTURE_LINK, "LinkDropCause");
    checks += 1;
    if got != ["Oversize", "WriterGone"] {
        failures.push(format!(
            "population reader: expected two variants, got {}",
            py_str_list(&got)
        ));
    }
    checks += 1;
    if !enum_variants(FIXTURE_LINK, "SomethingElse").is_empty() {
        failures.push("population reader: a missing enum must yield []".to_string());
    }
    let (named, anchored) = dispose_arms(FIXTURE_ACTIONS, DISPOSE_ANCHOR, &got);
    checks += 1;
    if !anchored {
        failures.push("disposition reader: the anchor was not found".to_string());
    }
    checks += 1;
    if named != BTreeSet::from(["Oversize".to_string()]) {
        failures.push(format!(
            "disposition reader: expected only the in-closure arm, got {}",
            py_set(&named)
        ));
    }
    let (_, anchored_bare) = dispose_arms("fn emit_on_link() {}\n", DISPOSE_ANCHOR, &got);
    checks += 1;
    if anchored_bare {
        failures.push("disposition reader: a missing anchor must report absent".to_string());
    }
    let seen = witnesses(FIXTURE_TESTS, &got);
    let of = |v: &str| seen.get(v).cloned().unwrap_or_default();
    checks += 1;
    if of("Oversize") != ["body_names_it"] {
        failures.push(format!(
            "witness reader: expected the body match only, got {}",
            py_str_list(&of("Oversize"))
        ));
    }
    checks += 1;
    if !of("WriterGone").is_empty() {
        failures.push(format!(
            "witness reader: a doc-only mention must not witness, got {}",
            py_str_list(&of("WriterGone"))
        ));
    }
    checks += 1;
    let line = "let u = \"tcp://h\"; Oversize => dispose(x),";
    if strip_comments(line) != line {
        failures.push(format!(
            "stripper: a `//` inside a literal truncated the line -- {}",
            py_str(&strip_comments(line))
        ));
    }
    checks += 1;
    let trailing = "Oversize => x, // WriterGone is the sibling";
    if py::strip(&strip_comments(trailing)) != "Oversize => x," {
        failures.push(format!(
            "stripper: a trailing comment survived -- {}",
            py_str(&strip_comments(trailing))
        ));
    }
    (checks, failures)
}

const HELP: &str = concat!(
    "usage: link_drop_disposition_gate.py [-h] [--selftest]\n",
    "\n",
    "Grade that every LinkDropCause has a decided disposition on the F2 send gate\n",
    "and a test that witnesses it.\n",
    "\n",
    "options:\n",
    "  -h, --help  show this help message and exit\n",
    "  --selftest  drive the readers against inline fixtures instead of the tree",
);
const USAGE: &str = "usage: link_drop_disposition_gate.py [-h] [--selftest]\n";
const OPTS: &[Opt] = &[
    Opt {
        name: "-h",
        takes: false,
    },
    Opt {
        name: "--help",
        takes: false,
    },
    Opt {
        name: "--selftest",
        takes: false,
    },
];

// ── the script's argparse ───────────────────────────────────────────────────

/// An option string of the script's parser, in the order argparse registers them, and whether
/// its action takes one value. `-h` and `--help` come first, as argparse adds them.
struct Opt {
    name: &'static str,
    takes: bool,
}

/// What `parse_args` read: each option given, in order, with the value of one that takes one.
#[derive(Default)]
struct Args {
    given: Vec<(&'static str, Option<String>)>,
}

impl Args {
    fn flag(&self, name: &str) -> bool {
        self.given.iter().any(|(given, _)| *given == name)
    }
}

/// How argparse classes one argument before it acts on any.
enum Class {
    /// An option of the parser, with the value attached to it (`--x=v`, `-hv`).
    Opt(usize, Option<String>),
    /// An option string the parser does not know.
    Unknown,
    /// An argument that is no option.
    Positional,
}

fn classify(arg: &str, opts: &[Opt]) -> Result<Class, String> {
    if !arg.starts_with('-') {
        return Ok(Class::Positional);
    }
    if let Some(i) = opts.iter().position(|opt| opt.name == arg) {
        return Ok(Class::Opt(i, None));
    }
    if arg.chars().count() == 1 {
        return Ok(Class::Positional);
    }
    if let Some((flag, value)) = arg.split_once('=') {
        if let Some(i) = opts.iter().position(|opt| opt.name == flag) {
            return Ok(Class::Opt(i, Some(value.to_string())));
        }
    }
    let mut tuples: Vec<(usize, Option<String>)> = Vec::new();
    if arg.starts_with("--") {
        let (prefix, explicit) = match arg.split_once('=') {
            Some((prefix, value)) => (prefix, Some(value.to_string())),
            None => (arg, None),
        };
        for (i, opt) in opts.iter().enumerate() {
            if opt.name.starts_with(prefix) {
                tuples.push((i, explicit.clone()));
            }
        }
    } else {
        let short: String = arg.chars().take(2).collect();
        let rest: String = arg.chars().skip(2).collect();
        for (i, opt) in opts.iter().enumerate() {
            if opt.name == short {
                tuples.push((i, Some(rest.clone())));
            } else if opt.name.starts_with(arg) {
                tuples.push((i, None));
            }
        }
    }
    if tuples.len() > 1 {
        let names: Vec<&str> = tuples.iter().map(|(i, _)| opts[*i].name).collect();
        return Err(format!(
            "ambiguous option: {arg} could match {}",
            names.join(", ")
        ));
    }
    if let Some((i, explicit)) = tuples.pop() {
        return Ok(Class::Opt(i, explicit));
    }
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit());
    let body = &arg[1..];
    let negative = digits(body)
        || body
            .split_once('.')
            .is_some_and(|(a, b)| (a.is_empty() || digits(a)) && digits(b));
    if negative || arg.contains(' ') {
        return Ok(Class::Positional);
    }
    Ok(Class::Unknown)
}

/// The name argparse gives an option's action in an error: `-h/--help` for help.
fn action_name(opt: &Opt) -> &'static str {
    if opt.name == "-h" || opt.name == "--help" {
        "-h/--help"
    } else {
        opt.name
    }
}

/// `ArgumentParser.parse_args` over a parser of options only: the options read, or the report
/// argparse ends the process with (the help, exit 0, or an error, exit 2).
fn parse_args(
    argv: &[String],
    opts: &[Opt],
    usage: &str,
    help: &str,
    prog: &str,
) -> Result<Args, Report> {
    let error = |message: &str| Report::usage_error(usage.trim_end(), prog, message);
    let mut classes = Vec::with_capacity(argv.len());
    let mut rest_positional = false;
    for arg in argv {
        if rest_positional {
            classes.push(Class::Positional);
            continue;
        }
        if arg == "--" {
            rest_positional = true;
            classes.push(Class::Unknown);
            continue;
        }
        match classify(arg, opts) {
            Ok(class) => classes.push(class),
            Err(message) => return Err(error(&message)),
        }
    }
    let mut args = Args::default();
    let mut extras: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < argv.len() {
        match &classes[i] {
            Class::Opt(index, explicit) => {
                let opt = &opts[*index];
                if opt.takes {
                    let value = match explicit {
                        Some(value) => value.clone(),
                        None => match classes.get(i + 1) {
                            Some(Class::Positional) => {
                                i += 1;
                                argv[i].clone()
                            }
                            _ => {
                                return Err(error(&format!(
                                    "argument {}: expected one argument",
                                    action_name(opt)
                                )))
                            }
                        },
                    };
                    args.given.push((opt.name, Some(value)));
                } else if let Some(value) = explicit {
                    return Err(error(&format!(
                        "argument {}: ignored explicit argument {}",
                        action_name(opt),
                        py_str(value)
                    )));
                } else if action_name(opt) == "-h/--help" {
                    let mut report = Report::default();
                    report.stdout.push_str(help);
                    return Err(report);
                } else {
                    args.given.push((opt.name, None));
                }
            }
            Class::Unknown | Class::Positional => extras.push(&argv[i]),
        }
        i += 1;
    }
    if !extras.is_empty() {
        return Err(error(&format!(
            "unrecognized arguments: {}",
            extras.join(" ")
        )));
    }
    Ok(args)
}

/// The gate.
pub struct LinkDropDisposition;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LinkDropDisposition;

impl Gate for LinkDropDisposition {
    fn python(&self) -> &'static str {
        "scripts/lib/link_drop_disposition_gate.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(e.to_string()),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let (checks, failures) = selftest_checks();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(format!(
                "link-drop-disposition selftest: {checks}/{checks} check(s) passed"
            ));
        } else {
            report.code = 1;
            report.err("link-drop-disposition selftest FAIL:");
            for line in failures {
                report.err(format!("  - {line}"));
            }
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match parse_args(argv, OPTS, USAGE, HELP, prog(self)) {
            Ok(args) if args.flag("--selftest") => self.selftest(cx),
            Ok(_) => self.check(cx),
            Err(report) => report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_selftest_fixtures_hold() {
        let (checks, failures) = selftest_checks();
        assert_eq!(checks, 9);
        assert!(failures.is_empty(), "{failures:?}");
    }

    #[test]
    fn a_tree_with_an_undecided_and_an_unwitnessed_cause_fails() {
        let corpus = Corpus::in_memory([
            (LINK_RS, FIXTURE_LINK),
            (DISPOSE_RS, FIXTURE_ACTIONS),
            (TESTS_RS, FIXTURE_TESTS),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "link-drop-disposition: 2 cause(s) (Oversize, WriterGone); 1 with an arm; \
             witnesses Oversize=1, WriterGone=0\n"
        );
        assert_eq!(
            report.stderr,
            "link-drop-disposition FAIL:\n  - `LinkDropCause::WriterGone` has no arm in the \
             disposition closure \u{2014} decide it (close the F2 gate, or say in a comment why \
             the link survives this cause).\n  - `LinkDropCause::WriterGone` is named by no \
             `#[test]` body in crates/wz-runtime-tokio/src/session/tests.rs \u{2014} an \
             exhaustive match is a decision, not a proof that the arm fires.\n"
        );
    }

    #[test]
    fn a_missing_anchor_file_and_an_empty_population_report_no_summary() {
        let missing = check(&Corpus::in_memory([(LINK_RS, FIXTURE_LINK)]));
        assert_eq!(missing.code, 1);
        assert!(missing.stdout.is_empty());
        assert!(missing
            .stderr
            .contains("  - anchor file missing: crates/wz-session-core/src/transport_tx.rs\n"));
        let empty = check(&Corpus::in_memory([
            (LINK_RS, "pub enum Other {}\n"),
            (DISPOSE_RS, FIXTURE_ACTIONS),
            (TESTS_RS, FIXTURE_TESTS),
        ]));
        assert_eq!(empty.code, 1);
        assert!(empty
            .stderr
            .contains("derived 0 variants for `LinkDropCause`"));
    }

    #[test]
    fn the_command_line_is_the_scripts_argparse() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let run = |argv: &[&str]| {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            LinkDropDisposition.main(&cx, &argv)
        };
        let selftest = run(&["--self"]);
        assert_eq!(
            (selftest.code, selftest.stdout.as_str()),
            (0, "link-drop-disposition selftest: 9/9 check(s) passed\n")
        );
        assert_eq!(run(&["-h"]).stdout, HELP);
        let unknown = run(&["--check"]);
        assert_eq!(unknown.code, 2);
        assert!(unknown
            .stderr
            .ends_with("link_drop_disposition_gate.py: error: unrecognized arguments: --check\n"));
    }

    #[test]
    fn a_witness_deep_in_a_large_test_body_is_counted() {
        // A body this size is past what a backtracking `\b` gives up on.
        let src = format!(
            "#[test]\nfn big() {{\n{}    let _ = LinkDropCause::Oversize;\n}}\n",
            "    let x = 1;\n".repeat(300_000)
        );
        let found = witnesses(&src, &["Oversize".to_string()]);
        assert_eq!(found["Oversize"], ["big"]);
        assert!(names("a Oversize.", "Oversize"));
        assert!(names("OversizeX Oversize", "Oversize"));
        assert!(!names(
            "OversizeX x_Oversize \u{e9}Oversize Oversize9",
            "Oversize"
        ));
    }
}
