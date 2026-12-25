// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `anyke_reader_gate`: the `_anyke` selector flag is read by exactly the two readings the owner
//! file declares, each naming the implementation it mirrors, and in no other line of wz's own
//! code.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! anyke_reader_gate`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every reader of the `_anyke` selector flag is one this tree meant to have. Two readings are
//! owned on purpose, because the implementations they mirror differ: zenoh's, which splits on `;`
//! and takes the key before the first `=`, and pico's byte scan, which needs the flag to stand
//! alone between separators. Both live in `wz-session-core`'s `selector_params.rs`, each named in
//! `OWNERS`. The population is every tracked `crates/**/*.rs` line holding an `_anyke` literal in
//! code, outside test modules, files that exist only in a test build (an out-of-line module
//! declared under a cfg that requires `test`, and what it declares) and comments; a literal
//! outside the owners is a finding, and an owner that no longer holds its reader is a stale
//! baseline and a finding too.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.rs` files under `crates/` in git's order, which is
//!    `git ls-files`'s; the corpus also holds an untracked file git does not ignore, which
//!    `ls-files` leaves out.
//! 2. An owner file that is not UTF-8 is read with each invalid sequence replaced; the script's
//!    read of it ends with a `UnicodeDecodeError` traceback. A population file that is not
//!    UTF-8 is skipped, as the script skips it.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use super::subsystem_spawn_gate::cfg_test_files;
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

/// The files allowed to hold an `_anyke` reader, and the implementation each reading in it
/// mirrors. A file here must carry the literal and must name each reference, so why it is
/// allowed is written where the reader is.
const OWNERS: &[(&str, &[&str])] = &[(
    "crates/wz-session-core/src/selector_params.rs",
    &["zenoh", "pico"],
)];

/// How many readings the owners declare.
fn readers() -> usize {
    OWNERS.iter().map(|(_, refs)| refs.len()).sum()
}

/// The literal, in both spellings Rust admits for it.
static LITERAL: LazyLock<Re> = LazyLock::new(|| Re::new(r#"b?"_anyke""#, pyre::NONE));
/// A test module's opening line, however the module is gated.
static TEST_MODULE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(pub(\([^)]*\))?\s+)?mod tests\s*\{", pyre::NONE));
/// A top-level item's closing brace, at column 0.
static MODULE_END: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}", pyre::NONE));

/// Whether `path` belongs to the zenoh family (`crates/wz-zenoh`, `crates/wz-zenoh-*`), which
/// reproduces upstream's files and is not wz's own population.
fn is_family(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    parts.len() > 1
        && parts[0] == "crates"
        && (parts[1] == "wz-zenoh" || parts[1].starts_with("wz-zenoh-"))
}

/// The 1-based lines inside a test module: all of a file named `tests.rs`, else each
/// `mod tests {` up to the next column-0 closing brace.
fn test_lines(path: &str, lines: &[&str]) -> BTreeSet<usize> {
    if py::basename(path) == "tests.rs" {
        return (1..=lines.len()).collect();
    }
    let mut inside = BTreeSet::new();
    let mut open = false;
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        if !open {
            if TEST_MODULE.match_(line).is_some() {
                open = true;
                inside.insert(n);
            }
            continue;
        }
        inside.insert(n);
        if MODULE_END.match_(line).is_some() {
            open = false;
        }
    }
    inside
}

fn is_comment(line: &str) -> bool {
    let stripped = py::lstrip(line);
    stripped.starts_with("//") || stripped.starts_with('*')
}

/// The text of a tree file as the script's strict UTF-8 read gives it; none when it is not
/// UTF-8 or cannot be read.
fn strict_text(corpus: &Corpus, path: &str) -> Option<String> {
    let bytes = corpus.read(path).ok()??;
    let text = std::str::from_utf8(bytes).ok()?;
    Some(py::universal_newlines(text))
}

fn findings(corpus: &Corpus) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen_owner_literal = vec![false; OWNERS.len()];
    let mut population = 0;
    let tracked: Vec<&String> = corpus
        .entries_in(&["crates/**/*.rs"])
        .filter(|(path, entry)| {
            entry.is_blob()
                && path.starts_with("crates/")
                && path.ends_with(".rs")
                && !is_family(path)
        })
        .map(|(path, _)| path)
        .collect();
    let roots: Vec<&str> = tracked.iter().map(|path| path.as_str()).collect();
    let test_only = cfg_test_files(corpus, &roots);
    for key in tracked {
        let Some(text) = strict_text(corpus, key) else {
            continue;
        };
        if !LITERAL.is_match(&text) {
            continue;
        }
        let lines = py::splitlines(&text);
        let in_test = if test_only.contains(key.as_str()) {
            (1..=lines.len()).collect()
        } else {
            test_lines(key, &lines)
        };
        let owner = OWNERS.iter().position(|(name, _)| *name == key.as_str());
        for (i, line) in lines.iter().enumerate() {
            let n = i + 1;
            if !LITERAL.is_match(line) {
                continue;
            }
            population += 1;
            if let Some(k) = owner {
                if !in_test.contains(&n) && !is_comment(line) {
                    seen_owner_literal[k] = true;
                }
                continue;
            }
            if in_test.contains(&n) || is_comment(line) {
                continue;
            }
            out.push(format!(
                "{key}:{n} holds an `_anyke` literal in code, and this file is not one of the \
                 two readers.\n    {}\n    A third reader is how this drifted before: call \
                 `reply_acceptance::ReplyKeyExpr::from_parameters` (zenoh's rules) or \
                 `wz-capi-pico`'s `parameters_has_anyke` (pico's), whichever implementation \
                 your ABI mirrors.",
                py::strip(line)
            ));
        }
    }
    if population == 0 {
        out.push(
            "NO `_anyke` literal anywhere under crates/. The population is empty, so every \
             check above passed by having nothing to look at -- the pattern has stopped matching \
             or the flag has been renamed."
                .to_string(),
        );
    }
    for (k, (name, references)) in OWNERS.iter().enumerate() {
        let Some(file) = corpus.file(name) else {
            out.push(format!(
                "the declared reader {name} does not exist; the baseline is stale"
            ));
            continue;
        };
        if !seen_owner_literal[k] {
            out.push(format!(
                "the declared reader {name} holds no `_anyke` literal in code any more. Either \
                 it stopped being a reader -- drop it here in the same commit -- or the literal \
                 moved somewhere this gate cannot see."
            ));
            continue;
        }
        let body = file.text().unwrap_or_default();
        for reference in *references {
            if !body.contains(reference) {
                out.push(format!(
                    "{name} is declared as mirroring {}, and the word does not occur in it. A \
                     reader that does not say which implementation it follows is the one that \
                     drifts.",
                    py_str(reference)
                ));
            }
        }
    }
    if readers() != 2 {
        out.push(format!(
            "{} declared reader(s), not 2. zenoh and pico disagree about `_anyke=true`, which \
             is why there are two; a third needs a third reference implementation named here.",
            readers()
        ));
    }
    out
}

/// Whether `body` would be reported, by the rules `findings` uses.
fn classify(name: &str, body: &str) -> bool {
    let lines = py::splitlines(body);
    let in_test = test_lines(name, &lines);
    lines
        .iter()
        .enumerate()
        .any(|(i, line)| LITERAL.is_match(line) && !in_test.contains(&(i + 1)) && !is_comment(line))
}

/// The selftest's classifier cases: a file, its text, and whether it must be reported.
const CASES: &[(&str, &str, bool)] = &[
    ("crates/x/src/a.rs", "fn f() { let k = \"_anyke\"; }\n", true),
    ("crates/x/src/a.rs", "fn f() { let k = b\"_anyke\"; }\n", true),
    // A comment naming the flag is prose, not a reader.
    ("crates/x/src/a.rs", "/// carries `\"_anyke\"` when asked\n", false),
    // Test code may hold it.
    (
        "crates/x/src/a.rs",
        "fn f() {}\n#[cfg(test)]\nmod tests {\n  fn g() { let k = b\"_anyke\"; }\n}\n",
        false,
    ),
    // A test module gated by something other than a bare `#[cfg(test)]`.
    (
        "crates/x/src/a.rs",
        "fn f() {}\n#[cfg(all(\n  feature = \"q\",\n))]\nmod tests {\n  fn g() { let k = b\"_anyke\"; }\n}\n",
        false,
    ),
    // ...and one another module of the crate reads too.
    (
        "crates/x/src/a.rs",
        "fn f() {}\n#[cfg(test)]\npub(crate) mod tests {\n  fn g() { let k = b\"_anyke\"; }\n}\n",
        false,
    ),
    // A whole test file is test code from line 1.
    ("crates/x/src/tests.rs", "fn g() { let k = b\"_anyke\"; }\n", false),
    // A literal before a test module is still production...
    (
        "crates/x/src/a.rs",
        "fn f() { let k = b\"_anyke\"; }\n#[cfg(test)]\nmod tests {}\n",
        true,
    ),
    // ...and so is one after a test module has closed.
    (
        "crates/x/src/a.rs",
        "#[cfg(test)]\nmod tests {\n  fn g() {}\n}\nfn f() { let k = b\"_anyke\"; }\n",
        true,
    ),
];

const FAMILY: &[(&str, bool)] = &[
    ("crates/wz-zenoh/src/api/selector.rs", true),
    ("crates/wz-zenoh-protocol/src/lib.rs", true),
    ("crates/wz-zenohd/src/lib.rs", false),
    ("crates/wz-session-core/src/selector_params.rs", false),
];

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    for (name, body, want) in CASES {
        let got = classify(name, body);
        if got != *want {
            failures.push(format!(
                "classify({name}, {}) = {}, want {}",
                py_str(body),
                py_bool(got),
                py_bool(*want)
            ));
        }
    }
    for (name, want) in FAMILY {
        if is_family(name) != *want {
            failures.push(format!(
                "is_family({name}) = {}, want {}",
                py_bool(!want),
                py_bool(*want)
            ));
        }
    }
    failures
}

fn check_corpus(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let problems = findings(corpus);
    if !problems.is_empty() {
        report.err("  anyke-reader-gate FAIL:");
        for line in problems {
            report.err(format!("    - {line}"));
        }
        report.code = 1;
        return report;
    }
    let owners: Vec<String> = OWNERS
        .iter()
        .map(|(name, references)| format!("{name} ({})", references.join(", ")))
        .collect();
    report.out(format!(
        "  anyke-reader-gate: {} reader(s) and no fourth copy -- {}",
        readers(),
        owners.join(", ")
    ));
    report
}

/// The gate.
pub struct AnykeReaderGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &AnykeReaderGate;

impl Gate for AnykeReaderGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify anyke_reader_gate")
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
        match cx.corpus() {
            Ok(corpus) => check_corpus(corpus),
            Err(e) => Report::refused(format!("  anyke-reader-gate FAIL: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if failures.is_empty() {
            report.out(format!(
                "  anyke-reader-gate: selftest {} case(s) OK",
                CASES.len()
            ));
            return report;
        }
        for line in failures {
            report.err(format!("  anyke-reader-gate SELFTEST FAIL: {line}"));
        }
        report.code = 1;
        report
    }

    /// The script looks for `--selftest` anywhere in its argv and ignores everything else.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "anyke_reader_gate");
    }

    /// The owner file, holding zenoh's reading and pico's.
    const OWNER: &str = "// zenoh's rules\nfn f(p: &str) -> bool { p == \"_anyke\" }\n\
                         // pico's rules\nfn g(p: &[u8]) -> bool { p == b\"_anyke\" }\n";

    fn corpus(extra: &[(&str, &str)]) -> Corpus {
        let mut files = vec![(OWNERS[0].0, OWNER)];
        files.extend_from_slice(extra);
        Corpus::in_memory(files)
    }

    #[test]
    fn anyke_reader_gate_selftest_holds() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn anyke_reader_gate_classifies_each_case() {
        for (name, body, want) in CASES {
            assert_eq!(classify(name, body), *want, "{name}: {body:?}");
        }
        for (name, want) in FAMILY {
            assert_eq!(is_family(name), *want, "{name}");
        }
    }

    #[test]
    fn anyke_reader_gate_passes_the_two_readings_of_one_owner() {
        let report = check_corpus(&corpus(&[]));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  anyke-reader-gate: 2 reader(s) and no fourth copy -- \
             crates/wz-session-core/src/selector_params.rs (zenoh, pico)\n"
        );
        assert_eq!(readers(), 2);
    }

    #[test]
    fn anyke_reader_gate_refuses_a_third_reader_but_not_the_family() {
        let report = check_corpus(&corpus(&[
            (
                "crates/wz-x/src/a.rs",
                "fn f() {\n    let k = \"_anyke\";\n}\n",
            ),
            ("crates/wz-zenoh/src/a.rs", "let k = \"_anyke\";\n"),
        ]));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "  anyke-reader-gate FAIL:\n    - crates/wz-x/src/a.rs:2 holds an `_anyke` literal \
             in code, and this file is not one of the two readers.\n    let k = \"_anyke\";\n    \
             A third reader is how this drifted before: call \
             `reply_acceptance::ReplyKeyExpr::from_parameters` (zenoh's rules) or \
             `wz-capi-pico`'s `parameters_has_anyke` (pico's), whichever implementation your \
             ABI mirrors.\n"
        );
    }

    /// A file that exists only in a test build holds test code from its first line, however its
    /// declaration is gated. Turned red by `findings` reading such a file by `test_lines` alone.
    #[test]
    fn anyke_reader_gate_passes_a_file_only_a_test_build_declares() {
        let report = check_corpus(&corpus(&[
            (
                "crates/wz-x/src/lib.rs",
                "#[cfg(all(\n    test,\n    feature = \"q\"\n))]\nmod door_tests;\nmod live;\n",
            ),
            (
                "crates/wz-x/src/door_tests.rs",
                "fn oracle(p: &[u8]) -> bool {\n    p == b\"_anyke\"\n}\n",
            ),
            ("crates/wz-x/src/live.rs", "fn f() {}\n"),
        ]));
        assert_eq!(report.code, 0, "{}", report.stderr);
        let refused = check_corpus(&corpus(&[
            ("crates/wz-x/src/lib.rs", "mod live;\n"),
            (
                "crates/wz-x/src/live.rs",
                "fn f(p: &[u8]) -> bool {\n    p == b\"_anyke\"\n}\n",
            ),
        ]));
        assert_eq!(refused.code, 1);
        assert!(
            refused
                .stderr
                .contains("crates/wz-x/src/live.rs:2 holds an `_anyke` literal"),
            "{}",
            refused.stderr
        );
    }

    #[test]
    fn anyke_reader_gate_refuses_a_stale_or_silent_owner() {
        let gone = findings(&Corpus::in_memory([("crates/a.rs", "")]));
        assert!(gone[0].starts_with("NO `_anyke` literal anywhere under crates/."));
        assert_eq!(
            gone[1],
            format!(
                "the declared reader {} does not exist; the baseline is stale",
                OWNERS[0].0
            )
        );
        let silent = findings(&Corpus::in_memory([(
            OWNERS[0].0,
            "// zenoh and pico: b\"_anyke\" moved away\n",
        )]));
        assert_eq!(silent.len(), 1, "{silent:?}");
        assert!(
            silent[0].contains("holds no `_anyke` literal in code any more"),
            "{silent:?}"
        );
        let unnamed = findings(&Corpus::in_memory([(
            OWNERS[0].0,
            "// zenoh's rules\nfn f(p: &str) -> bool { p == \"_anyke\" }\n",
        )]));
        assert_eq!(
            unnamed,
            [format!(
                "{} is declared as mirroring 'pico', and the word does not occur in it. A reader \
                 that does not say which implementation it follows is the one that drifts.",
                OWNERS[0].0
            )]
        );
    }

    #[test]
    fn anyke_reader_gate_takes_the_selftest_flag_anywhere() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["x".to_string(), "--selftest".to_string()]);
        assert_eq!(
            report.stdout,
            "  anyke-reader-gate: selftest 9 case(s) OK\n"
        );
    }
}
