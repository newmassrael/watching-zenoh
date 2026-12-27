// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `unsequenced_probe_lint`: no C probe passes one object as a bare `&x` out-parameter and
//! reads it through a loan accessor in the same full expression.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! unsequenced_probe_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A C probe must not construct and read one object in one full expression: C leaves the order of a
//! call's arguments unspecified, so a read through `*_loan(&x)` or `*_loan_mut(&x)` beside a bare
//! `&x` out-parameter of the same `x` may see the object before the constructor writes it. Each
//! such pair in a C probe embedded in the tests is a finding; the constructor goes on its own
//! statement.
//!
//! # Differences from the script
//!
//! 1. The sources are the corpus's files under `crates/` (tracked, and untracked ones git does
//!    not ignore), the `.rs` ones then the `.c` ones, each in path-component order as the
//!    script sorts them; the script walks the directory with `rglob`, ignored files included.
//!    Both leave out a `target` directory.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus, SourceFile};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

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
        .files_in(&["crates/**"])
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

/// The gate.
pub struct UnsequencedProbeLint;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--verbose"], "verbose"),
])
.description("R311y570 (no register item) — reject a C probe that CONSTRUCTS and READS one object unsequenced.\n\n## The defect this closes\n\n`zenoh_c_pure_function_oracle.rs` shipped this at R311y568:\n\n    printf(\"bytes.from_static_buf.rc=%d len=%zu\\n\",\n           (int)z_bytes_from_static_buf(&b5, STATIC_BUF, sizeof STATIC_BUF),\n           z_bytes_len(z_bytes_loan(&b5)));\n\nThe order in which C evaluates function-call arguments is UNSPECIFIED, and gcc\nevaluates right to left — so `z_bytes_len` ran against an UNINITIALISED\n`z_owned_bytes_t` and printed whatever was on the stack. Both lines of this\nshape printed junk on BOTH arms.\n\n## Why an arm-vs-arm diff could not see it\n\nThe leg's gate is an equality between two stdouts, and an equality is silent\nwhen both sides are wrong the same way. Locally the two arms' stack junk agreed\nand the leg was GREEN for a full round; hosted the junk differed and the\nreference arm printed a stack address (`len=140731593811125`). The defect was\nfound by the disagreement, not by the assertion — the assertion was satisfied\nby two wrong answers.\n\n## The rule\n\nInside one C full expression, if an identifier is passed as a BARE `&x`\nout-parameter and the same `x` is also read through `*_loan(&x)` /\n`*_loan_mut(&x)`, the two are unsequenced and the read may observe the object\nbefore the constructor writes it. Split the constructor onto its own statement.\n\n## What it deliberately does NOT analyse\n\n- **Rust source.** Rust's argument evaluation order is defined left to right,\n  so the same spelling in a `#[test]` is not a hazard. Only C probe sources are\n  in scope: `r#\"...\"#` literals containing `#include`, plus any `.c` file under\n  `crates/`.\n- **Whether the object was already constructed by an EARLIER statement.** A\n  bare `&x` that is a read-only in-parameter rather than an out-parameter is\n  indistinguishable without types, so this reports the shape, not the proof.\n  The remedy (one statement per constructor) is correct either way and costs\n  nothing.\n- Statement boundaries are taken at `;` and at the closing `)` of a `while`, `if`, `for` or\n  `switch` header, so a `for(;;)` header splits into fragments. Fragments cannot match — the\n  pattern needs two references to one identifier in one chunk. The header cut is what keeps a\n  loop condition that constructs from being fused with a body statement that reads (R3126); the\n  controls in `CONTROLS` run before any probe is read and fail the lint if the splitter drifts.\n\nThe in-scope probe set must be NON-EMPTY. A version of this that found no\nprobes would exit 0 forever and read as coverage; this one fails instead.\n\nUsage:\n    wz-verify unsequenced_probe_lint [--verbose]\n");

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UnsequencedProbeLint;

impl Gate for UnsequencedProbeLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify unsequenced_probe_lint")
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

    /// Its command line takes no `--selftest`, as its script's did not, and no lane runs one.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        false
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
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        match cx.corpus() {
            Ok(corpus) => lint(corpus, args.flag("verbose")),
            Err(e) => Report::refused(format!("unsequenced-probe lint: {e}")),
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "unsequenced_probe_lint");
    }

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
        let p = "wz-verify unsequenced_probe_lint";
        let parse = |args: &[&str]| CLI.parse(p, &argv(args));
        assert!(parse(&["--verb"]).expect("parses").flag("verbose"));
        assert!(!parse(&[]).expect("parses").flag("verbose"));
        let extra = parse(&["--check"]).expect_err("refused");
        assert_eq!(
            extra.stderr,
            "usage: wz-verify unsequenced_probe_lint [-h] [--verbose]\nwz-verify unsequenced_probe_lint: error: \
             unrecognized arguments: --check\n"
        );
    }
}
