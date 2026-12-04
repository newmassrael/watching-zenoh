// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `deny-diagnostic`: every host that branches on `AdminAnswerOutcome::DeniedRead` emits the
//! deny diagnostic, through the one function that words it.
//!
//! The port of `scripts/lib/deny_diagnostic_gate.py`, whose docstring states the open item it
//! answers, what `#[must_use]` can and cannot do, the derivation and what it does not claim. Its
//! output is that script's, byte for byte, on a tree where the two readers agree.
//!
//! Deliberate differences:
//!
//! 1. The sources are the corpus's `.rs` files under `crates/`: tracked, and untracked but not
//!    ignored. The script walks the disk (`rglob`), so it also reads ignored files, a build's
//!    `target` tree under `crates/` among them.
//! 2. The selftest's fixture trees are in-memory corpora, not temporary directories.
//! 3. `-h` wraps its description at spaces only, where argparse also breaks after a hyphen.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Report};

const CRATES: &str = "crates";
/// The wording's single source, and the call every host must make.
const WORDING_FN: &str = "denied_read_diagnostic";
static WORDING_DEF: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"^\s*pub fn {WORDING_FN}\s*\("), pyre::M));
/// A host site: it compares, which is what a branch does.
static COMPARE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"==\s*(?:[A-Za-z0-9_:]*::)?AdminAnswerOutcome::DeniedRead",
        pyre::NONE,
    )
});

/// The block opened at or after `start`, by brace balance, within 400 lines.
fn if_body(lines: &[&str], start: usize) -> String {
    let mut depth = 0i64;
    let mut opened = false;
    let mut out = Vec::new();
    for line in lines.iter().skip(start).take(400) {
        out.push(*line);
        for c in line.bytes() {
            if c == b'{' {
                depth += 1;
                opened = true;
            } else if c == b'}' {
                depth -= 1;
            }
        }
        if opened && depth <= 0 {
            break;
        }
    }
    out.join("\n")
}

/// The script's `run`: its report, or the message it exits with (`SystemExit`).
fn run(corpus: &Corpus) -> Result<Report, String> {
    let mut sources = Vec::new();
    for file in corpus.rust_sources(CRATES) {
        sources.push((file.path(), file.text().map_err(|e| e.to_string())?));
    }
    if sources.is_empty() && !corpus.entries().keys().any(|p| p.starts_with("crates/")) {
        return Err(format!("deny-diagnostic: FAIL -- {CRATES} is missing"));
    }
    sources.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    let wording_defined = sources
        .iter()
        .any(|(_, text)| text.contains(WORDING_FN) && WORDING_DEF.is_match(text));
    if !wording_defined {
        return Err(format!(
            "deny-diagnostic: FAIL -- no `pub fn {WORDING_FN}` anywhere under {CRATES}. That \
             function is the ONE place the deny sentence is worded; without it every host has \
             necessarily gone back to writing it by hand, which is the exact state R2329 \
             removed. A requirement that cannot be satisfied must not pass."
        ));
    }
    let mut sites = 0;
    let mut fail = Vec::new();
    for (path, text) in &sources {
        if !text.contains("DeniedRead") {
            continue;
        }
        let lines = py::splitlines(text);
        for (i, line) in lines.iter().enumerate() {
            if !COMPARE_RE.is_match(line) {
                continue;
            }
            sites += 1;
            if !if_body(&lines, i).contains(WORDING_FN) {
                fail.push(format!(
                    "  deny-diagnostic: SILENT   {path}:{}\n    This host branches on \
                     `AdminAnswerOutcome::DeniedRead` and its branch never calls \
                     `{WORDING_FN}`.\n    `#[must_use]` made you LOOK at the outcome; it cannot \
                     make you say anything. A read gate that denies SILENTLY is the asymmetry the \
                     enum was introduced to remove — the write host has always logged.\n    Fix: \
                     `log::error!(\"{{}}\", wz_admin::adminspace::{WORDING_FN}(view.keyexpr()))`. \
                     Do not re-inline the sentence: five hand-written copies is the state this \
                     gate exists to prevent, and a witness greps for ONE spelling.",
                    i + 1
                ));
            }
        }
    }
    if sites == 0 {
        return Err("deny-diagnostic: FAIL -- derived ZERO hosts branching on \
                    `AdminAnswerOutcome::DeniedRead`. A gate that found no subjects must not \
                    report a pass; either the comparison is spelled some way this reader does not \
                    match, or the admin read gate has lost its hosts."
            .to_string());
    }
    let mut report = Report::default();
    report.out(format!(
        "  deny-diagnostic: {sites} host(s) branch on DeniedRead, each emitting via \
         `{WORDING_FN}`"
    ));
    report.out(
        "  deny-diagnostic: NOT covered here -- that the line reaches stderr at runtime. This \
         reads the call sites mechanically; no lane captures the demo's stderr and greps for the \
         sentence, which is open-debt item 13's own residue",
    );
    if !fail.is_empty() {
        report.out("");
        for line in fail {
            report.out(line);
        }
        report.code = 1;
    }
    Ok(report)
}

fn check(corpus: &Corpus) -> Report {
    run(corpus).unwrap_or_else(Report::refused)
}

const HOST: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                    // a comment between the branch and the emit, as the demo has\n        \
                    log::error!(\"{}\", denied_read_diagnostic(view.keyexpr()));\n    }\n}\n";
const LIB: &str =
    "pub fn denied_read_diagnostic(keyexpr: &str) -> String { format!(\"{keyexpr}\") }\n";
const SILENT: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                      // consumed, and says nothing\n        return;\n    }\n}\n";
const INLINED: &str = "fn h() {\n    if answer(view) == AdminAnswerOutcome::DeniedRead {\n        \
                       log::error!(\"Received GET on '{}' but adminspace.permissions.read=false \"\n\
                       \x20                   \"in configuration\", view.keyexpr());\n    }\n}\n";
const PRODUCER: &str = "fn produce() -> AdminAnswerOutcome {\n    return \
                        AdminAnswerOutcome::DeniedRead;\n}\n#[test]\nfn t() { \
                        assert_eq!(outcome, AdminAnswerOutcome::DeniedRead); }\n";

/// What a fixture tree's run ends with: its exit code, 2 for a `SystemExit`.
fn drive(files: &[(&str, String)]) -> u8 {
    let corpus = Corpus::in_memory(
        files
            .iter()
            .map(|(rel, body)| (format!("{CRATES}/{rel}"), body.clone())),
    );
    match run(&corpus) {
        Ok(report) => report.code,
        Err(_) => 2,
    }
}

/// The selftest's shapes: what each shows, its tree, and the code it must end with.
fn shapes() -> Vec<(&'static str, Vec<(&'static str, String)>, u8)> {
    let lib = || ("a/src/lib.rs", LIB.to_string());
    vec![
        (
            "a host that emits via the shared wording was reported as failing",
            vec![lib(), ("b/src/host.rs", HOST.to_string())],
            0,
        ),
        (
            "a host that branches and emits nothing was not caught",
            vec![lib(), ("b/src/host.rs", SILENT.to_string())],
            1,
        ),
        (
            "a host that re-inlined the sentence was accepted",
            vec![lib(), ("b/src/host.rs", INLINED.to_string())],
            1,
        ),
        (
            "returns and asserts were counted as hosts, or zero hosts did not fail",
            vec![("a/src/lib.rs", format!("{LIB}{PRODUCER}"))],
            2,
        ),
        (
            "a tree with no wording function did not hard-fail",
            vec![("b/src/host.rs", HOST.to_string())],
            2,
        ),
    ]
}

fn selftest() -> Report {
    let failures: Vec<&str> = shapes()
        .into_iter()
        .filter(|(_, files, want)| drive(files) != *want)
        .map(|(failure, _, _)| failure)
        .collect();
    let mut report = Report::default();
    if !failures.is_empty() {
        report.code = 1;
        report.out("  deny-diagnostic: SELFTEST FAILED");
        for f in failures {
            report.out(format!("    - {f}"));
        }
        return report;
    }
    report.out(
        "  deny-diagnostic: selftest passed (silent host, re-inlined host, 2 hard failures, 1 \
         clean)",
    );
    report
}

use argparse::{Opt, Parser};

const PARSER: Parser = Parser {
    prog: "deny_diagnostic_gate.py",
    description: "Every host branching on AdminAnswerOutcome::DeniedRead must emit the deny \
                  diagnostic, through the one function that words it.",
    opts: &[
        Opt {
            name: "--check",
            metavar: None,
            help: "read the real tree (default)",
            grouped: false,
        },
        Opt {
            name: "--selftest",
            metavar: None,
            help: "drive the shapes against fixtures",
            grouped: false,
        },
    ],
    required: false,
};

/// The gate.
pub struct DenyDiagnostic;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DenyDiagnostic;

impl Gate for DenyDiagnostic {
    fn python(&self) -> &'static str {
        "scripts/lib/deny_diagnostic_gate.py"
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("deny-diagnostic: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match PARSER.parse(argv) {
            Err(report) => report,
            Ok(parsed) if parsed.iter().any(|(name, _)| *name == "--selftest") => self.selftest(cx),
            Ok(_) => self.check(cx),
        }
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

        fn error(&self, message: &str) -> Report {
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

    fn holds(index: usize) {
        let (failure, files, want) = shapes().swap_remove(index);
        assert_eq!(drive(&files), want, "{failure}");
    }

    #[test]
    fn deny_diagnostic_passes_a_host_emitting_the_shared_wording() {
        holds(0);
    }

    #[test]
    fn deny_diagnostic_catches_a_silent_host() {
        holds(1);
    }

    #[test]
    fn deny_diagnostic_catches_a_re_inlined_sentence() {
        holds(2);
    }

    #[test]
    fn deny_diagnostic_does_not_count_the_producer_or_its_tests() {
        holds(3);
    }

    #[test]
    fn deny_diagnostic_hard_fails_without_the_wording_function() {
        holds(4);
    }

    #[test]
    fn deny_diagnostic_prints_the_script_s_lines() {
        assert_eq!(selftest().code, 0);
        let corpus = Corpus::in_memory([
            ("crates/a/src/lib.rs".to_string(), LIB.to_string()),
            ("crates/b/src/host.rs".to_string(), SILENT.to_string()),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        let lines: Vec<&str> = report.stdout.lines().collect();
        assert_eq!(
            lines[0],
            "  deny-diagnostic: 1 host(s) branch on DeniedRead, each emitting via \
             `denied_read_diagnostic`"
        );
        assert_eq!(lines[2], "");
        assert_eq!(
            lines[3],
            "  deny-diagnostic: SILENT   crates/b/src/host.rs:2"
        );
        assert_eq!(
            lines[6],
            "    Fix: `log::error!(\"{}\", \
             wz_admin::adminspace::denied_read_diagnostic(view.keyexpr()))`. Do not re-inline \
             the sentence: five hand-written copies is the state this gate exists to prevent, and \
             a witness greps for ONE spelling."
        );
        let empty = check(&Corpus::in_memory([("README.md", "x")]));
        assert_eq!(empty.stderr, "deny-diagnostic: FAIL -- crates is missing\n");
    }
}
