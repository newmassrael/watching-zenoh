// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `literal-wire-flag`: a wire flag composed into a header in `crates/wz-capture` is a named
//! `wire_const`, not a hex literal.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! literal_wire_flag_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A wire flag composed into a header in `crates/wz-capture` is a named `wire_const`, not a hex
//! literal, since a literal hides which bit it sets and lets a constant and a literal stand for one
//! bit side by side. The scope is the capture crate; the sites elsewhere in the workspace are
//! counted and printed on every run, not gated, so the scope is never mistaken for the whole.
//!
//! The script reads no argument and has no `--selftest`: whatever its argv, it runs the check.
//! So this gate's `main` runs the check for any argv, and its `selftest` is the check too; the
//! rules are driven over fixtures by the cargo tests below.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's `.rs` files under each tree: tracked, and untracked but not
//!    ignored. The script walks the disk (`rglob`), so it also reads ignored files there.
//! 2. A line without `header` cannot hold a composition and is not matched further.
//! 3. A corpus that cannot be read ends with `literal-wire-flag lint: FAIL — <why>` on stderr,
//!    exit 1, where the script ends with a traceback.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates", "runtime"],
    env: &[],
    outside: &["the location of the tree"],
};

/// A hex literal OR-ed into a header byte, in either order (the script's verbose pattern,
/// written on one line).
static COMPOSITION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(?:\.header\s*\|\s*0x[0-9A-Fa-f]+|header:\s*0x[0-9A-Fa-f]+\s*\|)",
        pyre::NONE,
    )
});
/// The tree this gate speaks for.
const SCOPE: &str = "crates/wz-capture";
/// The rest of the workspace, counted and reported but not gated.
const SURVEY: [&str; 2] = ["crates", "runtime"];
const SKIP_PARTS: [&str; 3] = ["target", "vendor", ".git"];
/// Below this the scan resolved the wrong root.
const MIN_FILES: usize = 8;

/// Everything before a `//`.
fn strip_comment(line: &str) -> &str {
    line.split("//").next().unwrap_or(line)
}

/// `(findings, files_scanned)` under `tree`.
fn offenders(corpus: &Corpus, tree: &str) -> Result<(Vec<String>, usize), String> {
    let mut files: Vec<(&str, &str)> = Vec::new();
    for file in corpus.rust_sources(tree) {
        if file
            .path()
            .split('/')
            .any(|part| SKIP_PARTS.contains(&part))
        {
            continue;
        }
        files.push((file.path(), file.text().map_err(|e| e.to_string())?));
    }
    files.sort_by(|(a, _), (b, _)| a.split('/').cmp(b.split('/')));
    let mut found = Vec::new();
    for (rel, text) in &files {
        for (n, line) in py::splitlines(text).into_iter().enumerate() {
            let code = strip_comment(line);
            if code.contains("header") && COMPOSITION.is_match(code) {
                found.push(format!("{rel}:{}: {}", n + 1, py::strip(line)));
            }
        }
    }
    Ok((found, files.len()))
}

const ADVICE: &str = "\nA flag OR-ed into a header must be a named `wire_const`, not a hex\n\
literal: the value is identical, so no test can tell them apart, and\n\
the literal is what hid a lost flag three times in this crate.\n\
Use the constant (e.g. `wz_codecs::wire_const::FLAG_N_N` for the\n\
network `N` bit); add one beside its siblings if it does not exist.";

fn check(corpus: &Corpus, root: &str) -> Result<Report, String> {
    let (findings, scanned) = offenders(corpus, SCOPE)?;
    if scanned < MIN_FILES {
        return Ok(Report::refused(format!(
            "literal-wire-flag lint: FAIL — scanned {scanned} file(s) under {root}/{SCOPE}, \
             fewer than the {MIN_FILES} that tree has. A checker that found nothing to read must \
             not report OK."
        )));
    }
    let mut outside = 0;
    for tree in SURVEY {
        let (other, _) = offenders(corpus, tree)?;
        outside += other.iter().filter(|f| !f.starts_with(SCOPE)).count();
    }
    let mut report = Report::default();
    if !findings.is_empty() {
        report.code = 1;
        report.err("literal-wire-flag lint: FAIL");
        for f in findings {
            report.err(format!("  {f}"));
        }
        report.err(ADVICE);
        return Ok(report);
    }
    report.out(format!(
        "literal-wire-flag lint: OK ({scanned} file(s) under {SCOPE}, 0 literal flag \
         composition(s); {outside} outside this gate's scope — §3.3, not covered here)"
    ));
    Ok(report)
}

fn run(cx: &Context) -> Report {
    let root = cx.root().display().to_string();
    let judged = cx
        .corpus()
        .map_err(|e| e.to_string())
        .and_then(|corpus| check(corpus, &root));
    judged.unwrap_or_else(|e| Report::refused(format!("literal-wire-flag lint: FAIL — {e}")))
}

/// The gate.
pub struct LiteralWireFlagLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LiteralWireFlagLint;

impl Gate for LiteralWireFlagLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify literal_wire_flag_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script has no selftest: `--selftest` runs its check.
    fn selftest(&self, cx: &Context) -> Report {
        run(cx)
    }

    /// The script reads no argument.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        run(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "literal_wire_flag_lint");
    }

    fn tree(extra: &[(&str, &str)]) -> Corpus {
        let mut files: Vec<(String, String)> = (0..MIN_FILES)
            .map(|i| (format!("{SCOPE}/src/m{i}.rs"), "fn f() {}\n".to_string()))
            .collect();
        files.extend(extra.iter().map(|(p, t)| (p.to_string(), t.to_string())));
        Corpus::in_memory(files)
    }

    #[test]
    fn literal_wire_flag_passes_named_flags_and_counts_the_rest() {
        let corpus = tree(&[
            (
                "crates/wz-capture/src/named.rs",
                "let h = Push { header: Push::default().header | FLAG_N_N };\n\
                 // header: Push::default().header | 0x20 is the defect\n",
            ),
            (
                "crates/wz-other/src/lib.rs",
                "let p = Push { header: 0x1D | 0x20 };\n",
            ),
            (
                concat!("runtime/x/src/lib", ".rs"),
                "let h = p.header | 0x40;\n",
            ),
            (
                "crates/wz-other/target/gen.rs",
                "let h = p.header | 0x40;\n",
            ),
        ]);
        let report = check(&corpus, "/r").unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "literal-wire-flag lint: OK (9 file(s) under crates/wz-capture, 0 literal flag \
             composition(s); 2 outside this gate's scope — §3.3, not covered here)\n"
        );
    }

    #[test]
    fn literal_wire_flag_refuses_a_literal_composition_in_scope() {
        let corpus = tree(&[(
            "crates/wz-capture/tests/fixture.rs",
            "fn t() {\n    let p = Push {\n        header: Push::default().header | 0x20,\n    };\n}\n",
        )]);
        let report = check(&corpus, "/r").unwrap();
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            format!(
                "literal-wire-flag lint: FAIL\n  crates/wz-capture/tests/fixture.rs:3: header: \
                 Push::default().header | 0x20,\n{ADVICE}\n"
            )
        );
    }

    #[test]
    fn literal_wire_flag_refuses_a_scan_that_read_too_little() {
        let corpus = Corpus::in_memory([("crates/wz-capture/src/lib.rs", "fn f() {}\n")]);
        let report = check(&corpus, "/r").unwrap();
        assert_eq!(
            report.stderr,
            "literal-wire-flag lint: FAIL — scanned 1 file(s) under /r/crates/wz-capture, fewer \
             than the 8 that tree has. A checker that found nothing to read must not report OK.\n"
        );
    }
}
