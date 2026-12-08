// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `verdict_assertion_lint`: a test that reads the verdict list and names a `VerdictReason`
//! pins the whole list somewhere in the same function, or calls (or is called by) a test-scope
//! function that does.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! verdict_assertion_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. The masking is the script's
//! own (comments, string and char literals blanked, a lifetime left alone), kept as it is so that a
//! function ends where the script's ends.
//!
//! # The rule
//!
//! A test that reads the verdict list (`reasons()`) and names a `VerdictReason` must also pin the
//! whole list in the same function, an `assert_eq!` over an expression holding `reasons()`, because
//! a containment claim says nothing about the other members and a leg that fires on every capture
//! would pass it. The population is the reads of `reasons()`, not one spelling of `contains`.
//!
//! # Differences from the script
//!
//! 1. The Rust sources are the corpus's `.rs` files under `crates/` (tracked, and untracked
//!    ones git does not ignore); the script walks the directory with `rglob`, ignored files
//!    included. Both leave out a `target` or `vendor` directory and sort by path component.
//! 2. The script's exemption table `ALLOW` is empty and the port has none; a row added there
//!    is a row to add here, with the OK line's exemption count.
//! 3. The script takes no argument and ignores any it is given, `--selftest` included, and it
//!    has no selftest: the port's `main` ignores its argv the same way, and its selftest is its
//!    check.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &["the location of the tree"],
};

/// The verdict list being read, by name: the method, the field and a local all say `reasons`.
static READS_LIST: LazyLock<Re> = LazyLock::new(|| Re::new(r"\breasons\b", pyre::NONE));
static NAMES_LEG: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"(?:\w+::)*VerdictReason::(\w+)", pyre::NONE));
/// The whole-list pin's assertion.
static PIN: LazyLock<Re> = LazyLock::new(|| Re::new(r"assert_eq!\s*\(", pyre::S));
static FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bfn\s+(\w+)", pyre::NONE));
static TEST_MOD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[cfg\([^\]]*\btest\b[^\]]*\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{",
        pyre::NONE,
    )
});
/// An empty list, in the spellings this workspace uses.
static EMPTY_LIST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bVec::(?:<[^>]*>::)?new\(\)|\bvec!\[\s*\]", pyre::NONE));

const ADVICE: &str = "\n`reasons()` is a SET. A containment claim holds while every other leg fires\ntoo, so it cannot notice a guard that became too wide -- which is the defect\nthe mutation sweep's `widen` operator exists to find and the one these tests\nwould watch in silence.\n\nAdd ONE assertion over the same report that pins the whole list:\n  assert_eq!(report.reasons(), alloc::vec![.., ..], \"..\");\nKeep the containment claims if they read better; the pin is what makes them\nload-bearing in both directions.";

/// `src` with comments and literals blanked, its length in characters and its lines kept.
fn mask(src: &str) -> String {
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let mut out = s.clone();
    let blank = |out: &mut Vec<char>, a: usize, b: usize| {
        for c in out.iter_mut().take(b.min(n)).skip(a) {
            if *c != '\n' {
                *c = ' ';
            }
        }
    };
    let at = |i: usize, pat: &str| {
        pat.chars()
            .enumerate()
            .all(|(k, c)| s.get(i + k) == Some(&c))
    };
    let mut i = 0;
    while i < n {
        let c = s[i];
        let nxt = s.get(i + 1).copied();
        if c == '/' && nxt == Some('/') {
            let j = (i..n).find(|j| s[*j] == '\n').unwrap_or(n);
            blank(&mut out, i, j);
            i = j;
        } else if c == '/' && nxt == Some('*') {
            // Rust block comments nest.
            let mut depth = 1;
            let mut j = i + 2;
            while j < n && depth > 0 {
                if at(j, "/*") {
                    depth += 1;
                    j += 2;
                } else if at(j, "*/") {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == 'r' && (nxt == Some('"') || nxt == Some('#')) {
            let mut k = i + 1;
            let mut hashes = 0;
            while k < n && s[k] == '#' {
                hashes += 1;
                k += 1;
            }
            if k < n && s[k] == '"' {
                let close: String = std::iter::once('"')
                    .chain(std::iter::repeat_n('#', hashes))
                    .collect();
                let j = (k + 1..n)
                    .find(|j| at(*j, &close))
                    .map_or(n, |j| j + hashes + 1);
                blank(&mut out, i, j);
                i = j;
            } else {
                i += 1;
            }
        } else if c == '"' {
            let mut j = i + 1;
            while j < n {
                if s[j] == '\\' {
                    j += 2;
                    continue;
                }
                if s[j] == '"' {
                    j += 1;
                    break;
                }
                j += 1;
            }
            blank(&mut out, i, j);
            i = j;
        } else if c == '\'' {
            // `'a'` is a literal and `'a` a lifetime; a lifetime read as an unterminated
            // literal would blank the rest of the file.
            let escaped = nxt == Some('\\')
                && s.get(i + 2).is_some_and(|c| *c != '\n')
                && s.get(i + 3) == Some(&'\'');
            let plain = nxt.is_some_and(|c| c != '\\' && c != '\'') && s.get(i + 2) == Some(&'\'');
            let width = if escaped {
                4
            } else if plain {
                3
            } else {
                0
            };
            if width > 0 {
                blank(&mut out, i, i + width);
                i += width;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out.into_iter().collect()
}

/// The end, one past it, of the bracket group that opens at `open`.
fn close_of(text: &str, open: usize, opener: u8, closer: u8) -> usize {
    let bytes = text.as_bytes();
    let mut depth = 0i64;
    let mut j = open;
    while j < bytes.len() {
        if bytes[j] == opener {
            depth += 1;
        } else if bytes[j] == closer {
            depth -= 1;
            if depth == 0 {
                break;
            }
        }
        j += 1;
    }
    j
}

/// `(name, start, end)` of every `fn` body, by brace balance.
fn functions(masked: &str) -> Vec<(String, usize, usize)> {
    let mut out = Vec::new();
    for m in FN.finditer(masked) {
        let Some(rel) = masked[m.end()..].find('{') else {
            continue;
        };
        let j = close_of(masked, m.end() + rel, b'{', b'}');
        out.push((m.g(1).to_string(), m.start(), (j + 1).min(masked.len())));
    }
    out
}

/// The byte ranges of every `#[cfg(..test..)] mod` block.
fn test_scopes(masked: &str) -> Vec<(usize, usize)> {
    TEST_MOD
        .finditer(masked)
        .into_iter()
        .map(|m| {
            let j = close_of(masked, m.end() - 1, b'{', b'}');
            (m.start(), j + 1)
        })
        .collect()
}

/// Whether `body` pins the whole list at least once: an `assert_eq!` against a `vec!` that
/// names a leg, or one against an empty list that names the list itself.
fn pins_the_list(body: &str) -> bool {
    PIN.finditer(body).into_iter().any(|m| {
        let j = close_of(body, m.end() - 1, b'(', b')');
        let args = &body[m.end()..j.min(body.len())];
        (args.contains("vec![") && args.contains("VerdictReason"))
            || (READS_LIST.is_match(args) && EMPTY_LIST.is_match(args))
    })
}

/// A test that reads the list, names legs and pins nothing: its file, line, name and the legs.
type Bare = (String, usize, String, Vec<String>);

/// What one file adds: the tests it checked and those that pin nothing.
fn lint_file(rel: &str, src: &str, whole_file: bool) -> (usize, Vec<Bare>) {
    let masked = mask(src);
    let fns = functions(&masked);
    let scopes = test_scopes(&masked);
    let in_tests = |at: usize| whole_file || scopes.iter().any(|(a, b)| *a <= at && at < *b);
    let body = |start: usize, end: usize| &masked[start..end];
    let pinning: HashSet<&str> = fns
        .iter()
        .filter(|(_, start, end)| in_tests(*start) && pins_the_list(body(*start, *end)))
        .map(|(name, _, _)| name.as_str())
        .collect();
    let test_fns: BTreeSet<&str> = fns
        .iter()
        .filter(|(_, start, _)| in_tests(*start))
        .map(|(name, _, _)| name.as_str())
        .collect();
    let call_of: HashMap<&str, Re> = test_fns
        .iter()
        .map(|name| {
            (
                *name,
                Re::new(&format!(r"\b{}\s*\(", pyre::escape(name)), pyre::NONE),
            )
        })
        .collect();
    let calls = |text: &str, name: &str| call_of[name].is_match(text);
    let mut callers_of: HashMap<&str, HashSet<&str>> = HashMap::new();
    for (name, start, end) in &fns {
        if !in_tests(*start) {
            continue;
        }
        for callee in &test_fns {
            if *callee != name.as_str() && calls(body(*start, *end), callee) {
                callers_of.entry(*callee).or_default().insert(name.as_str());
            }
        }
    }
    let mut checked = 0;
    let mut bare = Vec::new();
    for (name, start, end) in &fns {
        let text = body(*start, *end);
        if !in_tests(*start) || !READS_LIST.is_match(text) {
            continue;
        }
        let named: BTreeSet<String> = NAMES_LEG
            .finditer(text)
            .into_iter()
            .map(|m| m.g(1).to_string())
            .collect();
        if named.is_empty() {
            continue;
        }
        checked += 1;
        if pins_the_list(text) || pinning.iter().any(|p| calls(text, p)) {
            continue;
        }
        if callers_of
            .get(name.as_str())
            .is_some_and(|callers| callers.iter().any(|c| pinning.contains(c)))
        {
            continue;
        }
        let line = masked[..*start].matches('\n').count() + 1;
        bare.push((
            rel.to_string(),
            line,
            name.clone(),
            named.into_iter().collect(),
        ));
    }
    (checked, bare)
}

fn lint(corpus: &Corpus, crates_shown: &str) -> Report {
    let mut report = Report::default();
    let files: Vec<_> = corpus
        .rust_sources("crates")
        .into_iter()
        .filter(|f| {
            !f.path()["crates/".len()..]
                .split('/')
                .any(|part| part == "target" || part == "vendor")
        })
        .collect();
    if files.is_empty() {
        report.err(format!(
            "verdict-assertion lint: FAIL \u{2014} no Rust source found under {crates_shown}, so \
             this gate would pass over an empty population."
        ));
        report.code = 1;
        return report;
    }
    let mut checked = 0;
    let mut bare: Vec<Bare> = Vec::new();
    for file in files {
        let src = match file.text() {
            Ok(text) => py::universal_newlines(text),
            Err(e) => return Report::refused(format!("verdict-assertion lint: {e}")),
        };
        if !src.contains("VerdictReason") {
            continue;
        }
        // An integration test or a bench file is test scope, all of it.
        let within = &file.path()["crates/".len()..];
        let whole_file = within
            .split('/')
            .any(|part| part == "tests" || part == "benches");
        let (n, found) = lint_file(file.path(), &src, whole_file);
        checked += n;
        bare.extend(found);
    }
    if checked == 0 {
        report.err(
            "verdict-assertion lint: FAIL \u{2014} not one test reads `reasons()` and names a \
             `VerdictReason`. Either the population moved or this gate stopped finding it; a \
             gate with nothing to check must not report OK.",
        );
        report.code = 1;
        return report;
    }
    if !bare.is_empty() {
        report.err("verdict-assertion lint: FAIL");
        for (rel, line, name, named) in &bare {
            let legs: Vec<String> = named.iter().map(|v| format!("`{v}`")).collect();
            report.err(format!(
                "  {rel}:{line} `{name}` reads the verdict list and names {}, but never pins \
                 the whole list",
                legs.join(", ")
            ));
        }
        report.err(ADVICE);
        report.code = 1;
        return report;
    }
    report.out(format!(
        "verdict-assertion lint: OK ({checked} test(s) read the verdict list by name; every one \
         pins the whole list at least once)"
    ));
    report
}

/// The gate.
pub struct VerdictAssertionLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &VerdictAssertionLint;

impl Gate for VerdictAssertionLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify verdict_assertion_lint")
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
            Ok(corpus) => lint(corpus, &cx.root().join("crates").display().to_string()),
            Err(e) => Report::refused(format!("verdict-assertion lint: {e}")),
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
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "verdict_assertion_lint");
    }

    const HEAD: &str = "pub fn reasons() {}\n\n#[cfg(test)]\nmod tests {\n";

    fn lint_of(files: &[(&str, &str)]) -> Report {
        lint(&Corpus::in_memory(files.iter().copied()), "/r/crates")
    }

    #[test]
    fn verdict_assertion_lint_masks_comments_and_literals_in_place() {
        let src = "a // VerdictReason\n'{' '\\'' &'a str \"}\" r#\"{\"# /* { /* } */ */ b";
        let masked = mask(src);
        assert_eq!(masked.chars().count(), src.chars().count());
        assert!(!masked.contains('{') && !masked.contains('}'));
        assert!(!masked.contains("VerdictReason"));
        assert!(
            masked.contains("&'a str"),
            "a lifetime is not a literal: {masked:?}"
        );
        assert_eq!(masked.matches('\n').count(), 1);
    }

    #[test]
    fn verdict_assertion_lint_refuses_a_containment_claim_with_no_pin() {
        let src = format!(
            "{HEAD}    #[test]\n    fn claims() {{\n        assert!(r.reasons().contains(&VerdictReason::Gap));\n        assert_eq!(r.reasons().len(), 1);\n    }}\n}}\n"
        );
        let report = lint_of(&[("crates/a/src/lib.rs", &src)]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with(
            "verdict-assertion lint: FAIL\n  crates/a/src/lib.rs:6 `claims` reads the verdict \
             list and names `Gap`, but never pins the whole list\n\n`reasons()` is a SET."
        ));
    }

    #[test]
    fn verdict_assertion_lint_accepts_each_form_of_the_pin() {
        for pin in [
            "assert_eq!(x, vec![VerdictReason::Gap]);",
            "assert_eq!(r.reasons(), Vec::new());",
            "assert_eq!(reasons, vec![]);",
            "assert_eq!(reasons, Vec::<VerdictReason>::new());",
        ] {
            let src = format!(
                "{HEAD}    #[test]\n    fn pinned() {{\n        assert!(r.reasons().contains(&VerdictReason::Gap));\n        {pin}\n    }}\n}}\n"
            );
            let report = lint_of(&[("crates/a/src/lib.rs", &src)]);
            assert_eq!(report.code, 0, "{pin}: {}", report.stderr);
            assert_eq!(
                report.stdout,
                "verdict-assertion lint: OK (1 test(s) read the verdict list by name; every one \
                 pins the whole list at least once)\n"
            );
        }
    }

    #[test]
    fn verdict_assertion_lint_counts_a_pinning_helper_from_either_side() {
        let callee_pins = format!(
            "{HEAD}    fn pin(r: R) {{\n        assert_eq!(r.reasons(), vec![VerdictReason::Gap]);\n    }}\n    #[test]\n    fn claims() {{\n        assert!(r.reasons().contains(&VerdictReason::Gap));\n        pin(r);\n    }}\n}}\n"
        );
        assert_eq!(lint_of(&[("crates/a/src/lib.rs", &callee_pins)]).code, 0);
        let caller_pins = format!(
            "{HEAD}    fn claim(r: &R) {{\n        assert!(r.reasons().contains(&VerdictReason::Gap));\n    }}\n    #[test]\n    fn pins() {{\n        claim(&r);\n        assert_eq!(r.reasons(), vec![VerdictReason::Gap]);\n    }}\n}}\n"
        );
        let report = lint_of(&[("crates/a/src/lib.rs", &caller_pins)]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.contains("(2 test(s)"));
    }

    #[test]
    fn verdict_assertion_lint_reads_a_tests_directory_whole_and_production_not_at_all() {
        let claim = "fn claims() {\n    assert!(r.reasons().contains(&VerdictReason::Gap));\n}\n";
        let report = lint_of(&[("crates/a/tests/live.rs", claim)]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("crates/a/tests/live.rs:1 `claims`"));
        let report = lint_of(&[("crates/a/src/lib.rs", claim)]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("not one test reads"));
    }

    #[test]
    fn verdict_assertion_lint_reads_a_cfg_naming_test_among_others() {
        let src = "#[cfg(all(test, feature = \"x\"))]\npub(crate) mod tests {\n    fn claims() {\n        assert!(reasons.contains(&VerdictReason::Gap));\n    }\n}\n";
        let report = lint_of(&[("crates/a/src/agg.rs", src)]);
        assert!(
            report.stderr.contains("crates/a/src/agg.rs:3 `claims`"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn verdict_assertion_lint_refuses_an_empty_population() {
        let report = lint_of(&[("crates/a/target/x.rs", "fn a() {}\n"), ("tools/b.rs", "")]);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "verdict-assertion lint: FAIL \u{2014} no Rust source found under /r/crates, so this \
             gate would pass over an empty population.\n"
        );
    }
}
