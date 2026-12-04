// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `duplicate_module_lint`: one module name is declared once per file scope.
//!
//! The port of `scripts/lib/duplicate_module_lint.py`, whose docstring says why two declarations
//! of one name behind disjoint features are a defect a build only sees under the one combination
//! that unions them, and why a `cfg` / `not(cfg)` pair is not admitted.
//!
//! Deliberate differences:
//!
//! 1. The files are the corpus's `.rs` files (tracked, and untracked ones git does not ignore),
//!    in path-component order as the script sorts them; the script walks the directory with
//!    `rglob`, ignored files included. Both skip the same directories.
//! 2. The script takes no argument and ignores any it is given, and it has no selftest: the
//!    port's `main` ignores its argv the same way, and its selftest is its check.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Report};

/// A module declaration at file scope: column zero, so a nested `mod` is not read as a sibling.
static DECL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*[;{]",
        pyre::M,
    )
});

/// Trees this workspace does not author, build output, and other sessions' worktrees.
const SKIP_PARTS: &[&str] = &["target", "vendor", "third-party", ".git", ".claude"];

/// Below this the scan resolved the wrong root, and its OK would mean it found nothing to read.
const MIN_FILES: usize = 500;

const ADVICE: &str = "\nTwo declarations of one name in one scope are a defect under every\nfeature combination \u{2014} rustc only says so for a build that enables both.\nRename one of them.";

/// Every file-scope module name in `text`, with its 1-based line.
fn declarations(text: &str) -> Vec<(String, usize)> {
    DECL.finditer(text)
        .into_iter()
        .map(|m| {
            (
                m.g(1).to_string(),
                text[..m.start()].matches('\n').count() + 1,
            )
        })
        .collect()
}

fn lint(corpus: &Corpus, root_shown: &str, min_files: usize) -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    let mut scanned = 0;
    for file in corpus.files() {
        let rel = file.path();
        if !rel.ends_with(".rs") || rel.split('/').any(|part| SKIP_PARTS.contains(&part)) {
            continue;
        }
        scanned += 1;
        let text = match file.text() {
            Ok(text) => py::universal_newlines(text),
            Err(e) => return Report::refused(format!("duplicate-module lint: {rel}: {e}")),
        };
        let mut seen: Vec<(String, Vec<usize>)> = Vec::new();
        for (name, line) in declarations(&text) {
            match seen.iter_mut().find(|(n, _)| *n == name) {
                Some((_, lines)) => lines.push(line),
                None => seen.push((name, vec![line])),
            }
        }
        for (name, lines) in seen {
            if lines.len() > 1 {
                let place: Vec<String> = lines.iter().map(|n| format!("{rel}:{n}")).collect();
                failures.push(format!(
                    "module `{name}` is declared {} times at file scope: {}",
                    lines.len(),
                    place.join(", ")
                ));
            }
        }
    }
    if scanned < min_files {
        report.err(format!(
            "duplicate-module lint: FAIL \u{2014} scanned {scanned} file(s) under {root_shown}, \
             fewer than the {min_files} this workspace has. A checker that found nothing to read \
             must not report OK."
        ));
        report.code = 1;
        return report;
    }
    if !failures.is_empty() {
        report.err("duplicate-module lint: FAIL");
        for f in failures {
            report.err(format!("  {f}"));
        }
        report.err(ADVICE);
        report.code = 1;
        return report;
    }
    report.out(format!(
        "duplicate-module lint: OK ({scanned} file(s), 0 duplicate declaration(s))"
    ));
    report
}

/// The gate.
pub struct DuplicateModuleLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &DuplicateModuleLint;

impl Gate for DuplicateModuleLint {
    fn python(&self) -> &'static str {
        "scripts/lib/duplicate_module_lint.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => lint(corpus, &cx.root().display().to_string(), MIN_FILES),
            Err(e) => Report::refused(format!("duplicate-module lint: {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_module_lint_reads_only_file_scope_declarations() {
        let text =
            "pub mod a;\n#[cfg(x)]\npub(crate) mod b {\n    mod a;\n}\nmod  c ;\nfn mod_d() {}\n";
        assert_eq!(
            declarations(text),
            [
                ("a".to_string(), 1),
                ("b".to_string(), 3),
                ("c".to_string(), 6)
            ]
        );
    }

    #[test]
    fn duplicate_module_lint_names_each_duplicate_with_its_lines() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/src/lib.rs",
                "pub mod s;\nmod t;\npub mod s {\n}\nmod t;\n",
            ),
            ("vendor/x/src/lib.rs", "mod v;\nmod v;\n"),
            ("crates/a/target/x.rs", "mod v;\nmod v;\n"),
            (".claude/worktrees/w/a.rs", "mod v;\nmod v;\n"),
        ]);
        let report = lint(&corpus, "/r", 1);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "duplicate-module lint: FAIL\n  module `s` is declared 2 times at file scope: \
             crates/a/src/lib.rs:1, crates/a/src/lib.rs:3\n  module `t` is declared 2 times at \
             file scope: crates/a/src/lib.rs:2, crates/a/src/lib.rs:5\n\nTwo declarations of one \
             name in one scope are a defect under every\nfeature combination \u{2014} rustc only \
             says so for a build that enables both.\nRename one of them.\n"
        );
    }

    #[test]
    fn duplicate_module_lint_passes_distinct_names() {
        let corpus = Corpus::in_memory([("a.rs", "mod a;\n"), ("b/c.rs", "mod a;\n")]);
        let report = lint(&corpus, "/r", 2);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "duplicate-module lint: OK (2 file(s), 0 duplicate declaration(s))\n"
        );
    }

    #[test]
    fn duplicate_module_lint_refuses_a_scan_that_read_too_little() {
        let report = lint(&Corpus::in_memory([("a.rs", "mod a;\n")]), "/r", MIN_FILES);
        assert_eq!(
            report.stderr,
            "duplicate-module lint: FAIL \u{2014} scanned 1 file(s) under /r, fewer than the 500 \
             this workspace has. A checker that found nothing to read must not report OK.\n"
        );
    }
}
