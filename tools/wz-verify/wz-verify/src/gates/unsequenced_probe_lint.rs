// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `unsequenced_probe_lint`: no C probe passes one object as a bare `&x` out-parameter and
//! reads it through a loan accessor in the same full expression.
//!
//! The port of `scripts/lib/unsequenced_probe_lint.py`, whose docstring says why C's
//! unspecified argument order let two arms print the same stack junk, what is in scope (the
//! `r#"..."#` literals of `crates/**/*.rs` that hold `#include`, and `crates/**/*.c`), and how
//! statements are cut.
//!
//! Deliberate differences:
//!
//! 1. The sources are the corpus's files under `crates/` (tracked, and untracked ones git does
//!    not ignore), the `.rs` ones then the `.c` ones, each in path-component order as the
//!    script sorts them; the script walks the directory with `rglob`, ignored files included.
//!    Both leave out a `target` directory.
//! 2. `-h` prints the usage line only; the script's argparse prints its whole docstring as help.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, SourceFile};

use crate::gate::{prog, Context, Gate, Report};

/// A Rust raw string literal, any hash count.
static RAW_STRING_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r##"r(#+)"(.*?)"\1"##, pyre::S));
/// `&ident`, not `&&` and not the tail of an identifier.
static ADDR_OF_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?<![\w>.&])&([A-Za-z_]\w*)", pyre::NONE));
/// The read form: a zenoh loan accessor taking the object's address.
static LOAN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"_loan(?:_mut)?\s*\(\s*&([A-Za-z_]\w*)", pyre::NONE));
/// Whether an `&x` sits directly inside a loan call.
static LOAN_TAIL_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"_loan(?:_mut)?\s*\(\s*$", pyre::NONE));
/// The keywords whose parenthesised header is a controlling expression.
static CONTROL_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(?:while|if|for|switch)\s*\(", pyre::NONE));

/// A file's text as Python's `read_text(errors="ignore")` gives it: an invalid sequence dropped,
/// newlines universal.
fn text_ignoring_errors(file: &SourceFile) -> String {
    let Ok(bytes) = file.bytes() else {
        return String::new();
    };
    let mut text = String::new();
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
    }
    py::universal_newlines(&text)
}

/// One C probe source: its file, the line it starts on, and its text.
type Probe = (String, usize, String);

fn outside_target(path: &str) -> bool {
    !path["crates/".len()..]
        .split('/')
        .any(|part| part == "target")
}

/// Every C probe source under `crates/`: the raw string literals of a `.rs` file that hold
/// `#include`, then every `.c` file.
fn c_probe_sources(corpus: &Corpus) -> Vec<Probe> {
    let under: Vec<&SourceFile> = corpus
        .files()
        .iter()
        .filter(|f| f.path().starts_with("crates/") && outside_target(f.path()))
        .collect();
    let mut found = Vec::new();
    for file in under.iter().filter(|f| f.path().ends_with(".rs")) {
        let text = text_ignoring_errors(file);
        if !text.contains("#include") {
            continue;
        }
        for m in RAW_STRING_RE.finditer(&text) {
            let body = m.g(2);
            if !body.contains("#include") {
                continue;
            }
            let line = text[..m.start()].matches('\n').count() + 1;
            found.push((file.path().to_string(), line, body.to_string()));
        }
    }
    for file in under.iter().filter(|f| f.path().ends_with(".c")) {
        found.push((file.path().to_string(), 1, text_ignoring_errors(file)));
    }
    found
}

/// The offset and text of each C statement, cut at `;` and at the close of a control header.
fn statements(source: &str) -> Vec<(usize, &str)> {
    let bytes = source.as_bytes();
    let mut cuts: BTreeSet<usize> = source.match_indices(';').map(|(i, _)| i + 1).collect();
    for m in CONTROL_RE.finditer(source) {
        let mut depth = 0i64;
        let mut i = m.end() - 1;
        while i < bytes.len() {
            if bytes[i] == b'(' {
                depth += 1;
            } else if bytes[i] == b')' {
                depth -= 1;
                if depth == 0 {
                    cuts.insert(i + 1);
                    break;
                }
            }
            i += 1;
        }
    }
    cuts.insert(source.len());
    let mut out = Vec::new();
    let mut prev = 0;
    for cut in cuts {
        out.push((prev, &source[prev..cut]));
        prev = cut;
    }
    out
}

/// The line within `source`, the identifier, and the offending full expression of each pair.
fn violations_in(source: &str) -> Vec<(usize, String, String)> {
    let mut out = Vec::new();
    for (start, chunk) in statements(source) {
        if !chunk.contains('&') {
            continue;
        }
        let loaned: BTreeSet<String> = LOAN_RE
            .finditer(chunk)
            .into_iter()
            .map(|m| m.g(1).to_string())
            .collect();
        if loaned.is_empty() {
            continue;
        }
        let bare: BTreeSet<String> = ADDR_OF_RE
            .finditer(chunk)
            .into_iter()
            .filter(|m| !LOAN_TAIL_RE.is_match(&chunk[..m.start()]))
            .map(|m| m.g(1).to_string())
            .collect();
        for ident in bare.intersection(&loaned) {
            let line = source[..start].matches('\n').count() + 1;
            let expr: String = py::split_ws(chunk).join(" ").chars().take(200).collect();
            out.push((line, ident.clone(), expr));
        }
    }
    out
}

/// The splitter's controls: a name, a C source, and whether it must be reported.
const CONTROLS: &[(&str, &str, bool)] = &[
    (
        "the R311y568 shape: construct and read in one argument list",
        "printf(\"%d %zu\", (int)z_bytes_from_static_buf(&b5, B, 1), z_bytes_len(z_bytes_loan(&b5)));",
        true,
    ),
    (
        "construct and read inside one control header",
        "if (z_try(&v) == 0 && z_v_len(z_v_loan(&v))) { go(); }",
        true,
    ),
    (
        "construct in a loop condition, read in its body",
        "while (z_it_next(&it, &s)) {\n  const z_loaned_slice_t* l = z_view_slice_loan(&s);\n  use(l);\n}",
        false,
    ),
    (
        "construct in a for step, read in its body",
        "for (z_a(&a); z_ok(&a); z_step(&a)) {\n  use(z_a_loan(&a));\n}",
        false,
    ),
    (
        "construct on one statement, read on the next",
        "z_make(&x);\nz_len(z_x_loan(&x));",
        false,
    ),
];

/// The controls whose verdict is not the one they declare.
fn controls_hold() -> Vec<&'static str> {
    CONTROLS
        .iter()
        .filter(|(_, source, expected)| violations_in(source).is_empty() == *expected)
        .map(|(name, _, _)| *name)
        .collect()
}

const ADVICE: &str = "\nLayer C0 FAIL: a C probe constructs and reads one object in an UNSEQUENCED pair.\nC does not order function-call arguments; gcc evaluates them right to left, so the\nread can observe the object before the constructor writes it. An arm-vs-arm diff\nCANNOT see this \u{2014} both arms print stack junk and an equality between two wrong\nanswers is green (R311y568 shipped exactly that, and only the hosted runner's\ndifferent stack junk exposed it).\n\nFix: give the constructor its own statement, then print.\n";

fn lint(corpus: &Corpus, verbose: bool) -> Report {
    let mut report = Report::default();
    let broken = controls_hold();
    if !broken.is_empty() {
        report.err(format!(
            "Layer C0 FAIL: the unsequenced-probe lint's own controls disagree with it: {}",
            broken.join("; ")
        ));
        report.code = 1;
        return report;
    }
    let probes = c_probe_sources(corpus);
    if probes.is_empty() {
        report.err(
            "Layer C0 FAIL: the unsequenced-probe lint found NO C probe source. Its in-scope set \
             is empty, so a pass would mean nothing.",
        );
        report.code = 1;
        return report;
    }
    let mut findings = Vec::new();
    for (rel, line_offset, body) in &probes {
        if verbose {
            report.out(format!(
                "  probe {rel}:{line_offset} ({} lines)",
                body.matches('\n').count() + 1
            ));
        }
        for (line, ident, expr) in violations_in(body) {
            findings.push(format!(
                "  {rel}:{}: `{ident}` is passed as a bare `&{ident}` out-parameter AND read \
                 through a loan accessor in the SAME full expression.\n    {expr}",
                line_offset + line - 1
            ));
        }
    }
    report.out(format!(
        "unsequenced-probe lint: {} C probe source(s) scanned, {} finding(s)",
        probes.len(),
        findings.len()
    ));
    if !findings.is_empty() {
        report.err(ADVICE);
        for finding in findings {
            report.err(finding);
        }
        report.code = 1;
    }
    report
}

/// The argparse of a script whose one option is `--verbose`: whether it was given, or what
/// argparse prints and its exit code.
fn verbose_flag(prog: &str, argv: &[String]) -> Result<bool, Report> {
    let usage = format!("usage: {prog} [-h] [--verbose]");
    let resolve = |flag: &str| -> Option<&'static str> {
        if flag == "-h" {
            return Some("--help");
        }
        if !flag.starts_with("--") || flag.len() < 3 {
            return None;
        }
        ["--verbose", "--help"]
            .into_iter()
            .find(|option| option.starts_with(flag))
    };
    let mut verbose = false;
    let mut unknown: Vec<&str> = Vec::new();
    for arg in argv {
        let (flag, attached) = match arg.split_once('=') {
            Some((f, v)) if arg.starts_with("--") => (f, Some(v)),
            _ => (arg.as_str(), None),
        };
        match (resolve(flag), attached) {
            (Some("--help"), None) => {
                let mut report = Report::default();
                report.out(&usage);
                return Err(report);
            }
            (Some(name), Some(value)) => {
                let name = if name == "--help" { "-h/--help" } else { name };
                return Err(Report::usage_error(
                    &usage,
                    prog,
                    &format!("argument {name}: ignored explicit argument '{value}'"),
                ));
            }
            (Some(_), None) => verbose = true,
            (None, _) => unknown.push(arg),
        }
    }
    if !unknown.is_empty() {
        return Err(Report::usage_error(
            &usage,
            prog,
            &format!("unrecognized arguments: {}", unknown.join(" ")),
        ));
    }
    Ok(verbose)
}

/// The gate.
pub struct UnsequencedProbeLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UnsequencedProbeLint;

impl Gate for UnsequencedProbeLint {
    fn python(&self) -> &'static str {
        "scripts/lib/unsequenced_probe_lint.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => lint(corpus, false),
            Err(e) => Report::refused(format!("unsequenced-probe lint: {e}")),
        }
    }

    /// The script has no selftest; its controls run first on every check.
    fn selftest(&self, _cx: &Context) -> Report {
        let broken = controls_hold();
        if broken.is_empty() {
            return Report::default();
        }
        Report::refused(format!(
            "Layer C0 FAIL: the unsequenced-probe lint's own controls disagree with it: {}",
            broken.join("; ")
        ))
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match verbose_flag(prog(self), argv) {
            Ok(verbose) => match cx.corpus() {
                Ok(corpus) => lint(corpus, verbose),
                Err(e) => Report::refused(format!("unsequenced-probe lint: {e}")),
            },
            Err(report) => report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsequenced_probe_lint_controls_hold() {
        assert_eq!(controls_hold(), Vec::<&str>::new());
    }

    #[test]
    fn unsequenced_probe_lint_cuts_at_a_semicolon_and_a_control_header() {
        let cut: Vec<&str> = statements("while (a(&x)) { b(&x); }")
            .into_iter()
            .map(|(_, s)| s)
            .collect();
        assert_eq!(cut, ["while (a(&x))", " { b(&x);", " }"]);
    }

    #[test]
    fn unsequenced_probe_lint_names_the_pair_and_its_line() {
        let found =
            violations_in("int a;\nf(&b,\n  z_len(z_b_loan(&b)), &c, z_c_loan_mut( &c ));\n");
        assert_eq!(
            found,
            [
                (
                    1,
                    "b".to_string(),
                    "f(&b, z_len(z_b_loan(&b)), &c, z_c_loan_mut( &c ));".to_string()
                ),
                (
                    1,
                    "c".to_string(),
                    "f(&b, z_len(z_b_loan(&b)), &c, z_c_loan_mut( &c ));".to_string()
                ),
            ]
        );
        assert!(violations_in("g(&&b, z_b_loan(&b));").is_empty());
    }

    #[test]
    fn unsequenced_probe_lint_reads_raw_strings_and_c_files() {
        let rs = "fn a() {}\nconst P: &str = r#\"\n#include <z.h>\nint main() {\n  f(&b, \
                  z_b_loan(&b));\n}\n\"#;\nconst Q: &str = r#\"no include\"#;\n";
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs", rs),
            ("crates/a/probe.c", "int x;\n"),
            ("crates/a/target/x.c", "f(&b, z_b_loan(&b));"),
        ]);
        let probes = c_probe_sources(&corpus);
        assert_eq!(probes.len(), 2);
        assert_eq!(
            (probes[0].0.as_str(), probes[0].1),
            ("crates/a/src/lib.rs", 2)
        );
        assert_eq!((probes[1].0.as_str(), probes[1].1), ("crates/a/probe.c", 1));
        let report = lint(&corpus, true);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "  probe crates/a/src/lib.rs:2 (6 lines)\n  probe crates/a/probe.c:1 (2 \
             lines)\nunsequenced-probe lint: 2 C probe source(s) scanned, 1 finding(s)\n"
        );
        assert!(report.stderr.ends_with(
            "\n\n  crates/a/src/lib.rs:2: `b` is passed as a bare `&b` out-parameter AND read \
             through a loan accessor in the SAME full expression.\n    #include <z.h> int main() \
             { f(&b, z_b_loan(&b));\n"
        ));
    }

    #[test]
    fn unsequenced_probe_lint_refuses_an_empty_probe_set() {
        let report = lint(
            &Corpus::in_memory([("crates/a/src/lib.rs", "fn a() {}\n")]),
            false,
        );
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("found NO C probe source"));
    }

    #[test]
    fn unsequenced_probe_lint_mirrors_its_argparse() {
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let p = "unsequenced_probe_lint.py";
        assert_eq!(verbose_flag(p, &argv(&["--verb"])).ok(), Some(true));
        assert_eq!(verbose_flag(p, &argv(&[])).ok(), Some(false));
        let extra = verbose_flag(p, &argv(&["--check"])).unwrap_err();
        assert_eq!(
            extra.stderr,
            "usage: unsequenced_probe_lint.py [-h] [--verbose]\nunsequenced_probe_lint.py: error: \
             unrecognized arguments: --check\n"
        );
    }
}
