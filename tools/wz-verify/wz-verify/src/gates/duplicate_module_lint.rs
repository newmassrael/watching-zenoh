// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `duplicate_module_lint`: one module name is declared once per file scope.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! duplicate_module_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! One module name is declared once per file scope. Two declarations of one name in one scope are a
//! defect under every feature combination, including the ones no lane builds, so the gate reads the
//! declarations rather than building the combination that unions their cfgs. A
//! `#[cfg(X)]`/`#[cfg(not(X))]` pair is refused too: admitting it would mean deciding whether two
//! arbitrary predicates are disjoint.
//!
//! # Differences from the script
//!
//! 1. The files are the corpus's `.rs` files (tracked, and untracked ones git does not ignore),
//!    in path-component order as the script sorts them; the script walks the directory with
//!    `rglob`, ignored files included. Both skip the same directories.
//! 2. The script takes no argument and ignores any it is given, and it has no selftest: the
//!    port's `main` ignores its argv the same way, and its selftest is its check.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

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

/// `text` with every comment and every string, byte-string and char literal blanked to spaces,
/// its newlines kept, as the script's `code_only` blanks it: a gate's selftest holds Rust sources
/// as string fixtures, whose `mod tests {` at column zero is no declaration of the file's.
fn code_only(text: &str) -> String {
    let t: Vec<char> = text.chars().collect();
    let n = t.len();
    let find = |needle: &[char], from: usize| -> Option<usize> {
        (from..n.saturating_sub(needle.len() - 1)).find(|&p| t[p..p + needle.len()] == *needle)
    };
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < n {
        let c = t[i];
        let next = t.get(i + 1).copied();
        let end = if c == '/' && next == Some('/') {
            Some(find(&['\n'], i).unwrap_or(n))
        } else if c == '/' && next == Some('*') {
            Some(find(&['*', '/'], i + 2).map_or(n, |j| j + 2))
        } else if c == 'r' && matches!(next, Some('#' | '"')) {
            let mut k = i + 1;
            while k < n && t[k] == '#' {
                k += 1;
            }
            (k < n && t[k] == '"').then(|| {
                let mut close = vec!['"'];
                close.extend(std::iter::repeat_n('#', k - i - 1));
                find(&close, k + 1).map_or(n, |j| j + close.len())
            })
        } else if c == '"' {
            let mut j = i + 1;
            while j < n && t[j] != '"' {
                j += if t[j] == '\\' { 2 } else { 1 };
            }
            Some((j + 1).min(n))
        } else if c == '\'' && next == Some('\\') {
            Some(find(&['\''], i + 3).map_or(n, |j| j + 1))
        } else if c == '\'' && t.get(i + 2) == Some(&'\'') {
            Some(i + 3)
        } else {
            None
        };
        match end {
            Some(j) => {
                out.extend(t[i..j].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }));
                i = j;
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// Every file-scope module name in `text`'s code, with its 1-based line.
fn declarations(text: &str) -> Vec<(String, usize)> {
    let code = code_only(text);
    DECL.finditer(&code)
        .into_iter()
        .map(|m| {
            (
                m.g(1).to_string(),
                code[..m.start()].matches('\n').count() + 1,
            )
        })
        .collect()
}

/// Whether the lint reads `rel`.
fn in_scope(rel: &str) -> bool {
    rel.ends_with(".rs") && !rel.split('/').any(|part| SKIP_PARTS.contains(&part))
}

/// The names `text` declares more than once at file scope, each with its lines.
fn repeated(text: &str) -> Vec<(String, Vec<usize>)> {
    let mut seen: Vec<(String, Vec<usize>)> = Vec::new();
    for (name, line) in declarations(text) {
        match seen.iter_mut().find(|(n, _)| *n == name) {
            Some((_, lines)) => lines.push(line),
            None => seen.push((name, vec![line])),
        }
    }
    seen.retain(|(_, lines)| lines.len() > 1);
    seen
}

fn said(rel: &str, name: &str, lines: &[usize]) -> String {
    let place: Vec<String> = lines.iter().map(|n| format!("{rel}:{n}")).collect();
    format!(
        "module `{name}` is declared {} times at file scope: {}",
        lines.len(),
        place.join(", ")
    )
}

/// What the moved files declare twice: the rule reads one file at a time.
fn changed(corpus: &Corpus, moved: &Moved) -> Result<Vec<Found>, String> {
    let mut out = Vec::new();
    for rel in moved.paths.iter().filter(|rel| in_scope(rel)) {
        let Some(text) = corpus.text(rel).map_err(|e| format!("{rel}: {e}"))? else {
            continue;
        };
        for (name, lines) in repeated(&py::universal_newlines(text)) {
            out.push(Found {
                key: format!("{rel}: {name}"),
                text: said(rel, &name, &lines),
            });
        }
    }
    Ok(out)
}

fn lint(corpus: &Corpus, root_shown: &str, min_files: usize) -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    let mut scanned = 0;
    for file in corpus.files_in(&["**/*.rs"]) {
        let rel = file.path();
        if !in_scope(rel) {
            continue;
        }
        scanned += 1;
        let text = match file.text() {
            Ok(text) => py::universal_newlines(text),
            Err(e) => return Report::refused(format!("duplicate-module lint: {rel}: {e}")),
        };
        for (name, lines) in repeated(&text) {
            failures.push(said(rel, &name, &lines));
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
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify duplicate_module_lint")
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
        match cx.corpus() {
            Ok(corpus) => lint(corpus, &cx.root().display().to_string(), MIN_FILES),
            Err(e) => Report::refused(format!("duplicate-module lint: {e}")),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|rel| in_scope(rel));
        asked.then(|| changed(tree, moved))
    }

    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "duplicate_module_lint");
    }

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

    /// A module line inside a string fixture, a raw string or a comment is no declaration, and a
    /// char literal holding a quote opens no string, so the declaration after it is read. Turned
    /// red by declarations read off the text rather than its code, or a `'"'` read as a quote.
    #[test]
    fn duplicate_module_lint_reads_no_module_inside_a_literal_or_a_comment() {
        let text = "mod tests;\nconst F: &str = \"\nmod tests {\n}\";\nconst R: &str = r#\"\nmod tests;\n\"#;\n/*\nmod tests;\n*/\nconst Q: char = '\"';\nconst E: char = '\\'';\nmod after;\n";
        assert_eq!(
            declarations(text),
            [("tests".to_string(), 1), ("after".to_string(), 13)]
        );
        let lifetime = "fn f<'a>(x: &'a str) -> &'a str { x }\nmod kept;\n";
        assert_eq!(declarations(lifetime), [("kept".to_string(), 2)]);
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

    #[test]
    fn duplicate_module_lint_answers_a_change_for_its_moved_files_alone() {
        let twice = "mod a;\nmod a;\n";
        let tree = Corpus::in_memory([
            ("crates/a/src/lib.rs", twice),
            ("crates/b/src/lib.rs", twice),
            ("vendor/c.rs", twice),
        ]);
        let said = |paths: &[&str]| GATE.change(&tree, &Moved::of(paths));
        let found = said(&["crates/a/src/lib.rs", "vendor/c.rs", "crates/gone.rs"])
            .unwrap()
            .unwrap();
        // Red if a file that did not move is answered for, or a line is part of the key.
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].key, "crates/a/src/lib.rs: a");
        assert!(found[0]
            .text
            .ends_with("crates/a/src/lib.rs:1, crates/a/src/lib.rs:2"));
        assert!(said(&["vendor/c.rs", "docs/a.md"]).is_none());
    }
}
