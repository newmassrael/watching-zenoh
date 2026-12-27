// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `self-report`: a comment block that declares work undone names the tracker that owns it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! self_report_lint`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's. It reads no argument: whatever it is
//! given, `--selftest` included, it runs the check.
//!
//! # The rule
//!
//! A comment block that declares work undone names the tracker that owns it. The vocabulary is
//! measured over the crate sources and tests and comes in two tiers, and a block that matches it
//! with no tracker named is a finding, held to a baseline that only falls, so ordinary design prose
//! does not trip it.
//!
//! # Differences from the script
//! 1. The population is the corpus's files matching `crates/*/src/**/*.rs` and
//!    `crates/*/tests/**/*.rs` (tracked, and untracked but not ignored), where the script globs
//!    the disk under its working directory: an ignored file there (a generated source) is read by
//!    the script and not here, and the tree is the corpus's root whatever the working directory.
//! 2. A file that is not UTF-8 is read with its invalid bytes replaced, where the script stops on
//!    a `UnicodeDecodeError`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};
use crate::pylib::test_sources;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates"],
    env: &[],
    outside: &[],
};

/// A phrase and how it matches: `token` case-sensitively on a word boundary, `prose` as a
/// case-insensitive substring.
type Phrase = (&'static str, &'static str);

const STRONG: [Phrase; 11] = [
    ("not built", "prose"),
    ("not wired", "prose"),
    ("nothing plumbs", "prose"),
    ("no production caller", "prose"),
    ("not implemented", "prose"),
    ("left for later", "prose"),
    ("for now", "prose"),
    ("TODO", "token"),
    ("FIXME", "token"),
    ("XXX", "token"),
    ("HACK", "token"),
];

/// Counted, printed, never gated.
const CENSUS: [Phrase; 14] = [
    ("deferred", "prose"),
    ("follow-up", "prose"),
    ("followup", "prose"),
    ("not yet", "prose"),
    ("stub", "prose"),
    ("placeholder", "prose"),
    ("dead code", "prose"),
    ("future round", "prose"),
    ("no caller", "prose"),
    ("no consumer", "prose"),
    ("later round", "prose"),
    ("never called", "prose"),
    ("once we", "prose"),
    ("temporarily", "prose"),
];

static TRACKER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"R\d+[a-z]*\d*|debt-[a-z0-9-]+|carry N\d+|§", pyre::NONE));

static COMMENT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(//!|///|//|\*/|\*|/\*)", pyre::NONE));

/// Sites that predate the rule: `path::phrase` -> count.
const BASELINE: [(&str, usize); 4] = [
    (
        "crates/wz-integration-tests/tests/pubkey_zenohd_interop.rs::TODO",
        1,
    ),
    ("crates/wz-runtime-tokio/src/accept_loop.rs::not wired", 3),
    ("crates/wz-runtime-tokio/src/lib.rs::not built", 1),
    (
        "crates/wz-session-core/src/declare/liveliness_get.rs::not built",
        1,
    ),
];

/// The population: each pattern's files in the order `sorted(root.glob(..))` gives, none
/// under a `target` directory.
fn sources(corpus: &Corpus) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for pattern in ["crates/*/src/**/*.rs", "crates/*/tests/**/*.rs"] {
        let mut found = corpus.glob(pattern)?;
        found.sort_by(|a, b| a.split('/').cmp(b.split('/')));
        out.extend(
            found
                .into_iter()
                .filter(|p| !p.split('/').any(|part| part == "target")),
        );
    }
    Ok(out)
}

/// The path of this file, whose baseline every file of the population is held to.
const OWN: &str = "tools/wz-verify/wz-verify/src/gates/self_report_lint.rs";

/// What the moved files say against `baseline`, whose rows of other files are not asked. Every
/// file where the baseline itself moved.
fn changed(
    corpus: &Corpus,
    moved: &Moved,
    baseline: &[(&str, usize)],
) -> Result<Vec<Found>, String> {
    let all = moved.paths.contains(OWN);
    // A row names a file by the path it had before a merge of tests, and one that is gone too.
    let named: BTreeSet<String> = moved
        .paths
        .iter()
        .map(|path| test_sources::canonical(path))
        .collect();
    let mut files = Vec::new();
    for path in sources(corpus)? {
        if !(all || moved.paths.contains(&path)) {
            continue;
        }
        if let Some(text) = corpus.text(&path).map_err(|e| format!("{path}: {e}"))? {
            files.push((path, text));
        }
    }
    let rows: Vec<(&str, usize)> = baseline
        .iter()
        .filter(|(key, _)| {
            all || key
                .split_once("::")
                .is_some_and(|(file, _)| named.contains(file))
        })
        .copied()
        .collect();
    let found = walk(&files, &rows).findings;
    Ok(found.into_iter().map(Found::at_line).collect())
}

/// One phrase's matcher.
enum Matcher {
    /// Boxed: a compiled pattern is many times the size of the prose variant.
    Token(Box<Re>),
    Prose(String),
}

impl Matcher {
    fn new((phrase, mode): Phrase) -> Matcher {
        if mode == "token" {
            Matcher::Token(Box::new(Re::new(
                &format!(r"\b{}\b", pyre::escape(phrase)),
                pyre::NONE,
            )))
        } else {
            Matcher::Prose(phrase.to_lowercase())
        }
    }

    fn hit(&self, text: &str, lower: &str) -> bool {
        match self {
            Matcher::Token(re) => re.search(text).is_some(),
            Matcher::Prose(low) => lower.contains(low.as_str()),
        }
    }
}

/// Contiguous runs of comment lines, as (1-based start line, lines).
fn blocks<'a>(lines: &[&'a str]) -> Vec<(usize, Vec<&'a str>)> {
    let mut out = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    let mut start = 0;
    for (i, line) in lines.iter().enumerate() {
        if COMMENT.match_(line).is_some() {
            if cur.is_empty() {
                start = i + 1;
            }
            cur.push(line);
        } else if !cur.is_empty() {
            out.push((start, std::mem::take(&mut cur)));
        }
    }
    if !cur.is_empty() {
        out.push((start, cur));
    }
    out
}

/// What the walk over the population finds.
#[derive(Debug, Default)]
struct Walk {
    files: usize,
    census: BTreeMap<&'static str, usize>,
    strong: BTreeMap<&'static str, usize>,
    cited_blocks: usize,
    findings: Vec<String>,
    fired: BTreeMap<String, usize>,
}

/// The walk over `files` (path, text), against `baseline`.
fn walk(files: &[(String, &str)], baseline: &[(&str, usize)]) -> Walk {
    let strong_m: Vec<(&str, Matcher)> = STRONG.iter().map(|p| (p.0, Matcher::new(*p))).collect();
    let census_m: Vec<(&str, Matcher)> = CENSUS.iter().map(|p| (p.0, Matcher::new(*p))).collect();
    let mut found = Walk {
        files: files.len(),
        census: CENSUS.iter().map(|(p, _)| (*p, 0)).collect(),
        strong: STRONG.iter().map(|(p, _)| (*p, 0)).collect(),
        ..Walk::default()
    };
    for (rel, text) in files {
        let lines = py::splitlines(text);
        for (start, block) in blocks(&lines) {
            let text = block.join("\n");
            let lower = text.to_lowercase();
            for (phrase, m) in &census_m {
                if m.hit(&text, &lower) {
                    *found.census.get_mut(phrase).expect("a census phrase") += 1;
                }
            }
            let hits: Vec<&str> = strong_m
                .iter()
                .filter(|(_, m)| m.hit(&text, &lower))
                .map(|(p, _)| *p)
                .collect();
            if hits.is_empty() {
                continue;
            }
            for phrase in &hits {
                *found.strong.get_mut(phrase).expect("a strong phrase") += 1;
            }
            if TRACKER.search(&text).is_some() {
                found.cited_blocks += hits.len();
                continue;
            }
            for phrase in hits {
                let key = format!("{}::{phrase}", test_sources::canonical(rel));
                let count = found.fired.entry(key.clone()).or_insert(0);
                *count += 1;
                let carried = baseline
                    .iter()
                    .find(|(k, _)| *k == key)
                    .map_or(0, |(_, n)| *n);
                if *count > carried {
                    found.findings.push(format!(
                        "{rel}:{start}: comment block asserts `{phrase}` and \
                         names no tracker (no R<round> / debt-<id> / carry N<k> \
                         / §<n>)"
                    ));
                }
            }
        }
    }
    let mut sorted_baseline = baseline.to_vec();
    sorted_baseline.sort();
    for (key, carried) in sorted_baseline {
        let now = found.fired.get(key).copied().unwrap_or(0);
        if now < carried {
            found.findings.push(format!(
                "{key}: BASELINE carries {carried} but {now} fire(s) now -- \
                 lower or drop the entry in this file so the carry can only \
                 shrink"
            ));
        }
    }
    found
}

/// The verdict and what the script prints, over `files`.
fn judge(files: &[(String, &str)], baseline: &[(&str, usize)]) -> Report {
    let mut report = Report::default();
    if files.is_empty() {
        report.err(
            "self-report gate FAIL: no crate sources matched; the population \
             pattern has drifted or this ran from the wrong cwd",
        );
        report.code = 1;
        return report;
    }
    let mut found = walk(files, baseline);
    let total_strong: usize = found.strong.values().sum();
    if total_strong == 0 {
        report.err(format!(
            "self-report gate FAIL: the strong vocabulary matched NOTHING in \
             {} file(s). A gate that finds nothing to judge is not \
             clean, it is broken -- check COMMENT / the phrase modes.",
            found.files
        ));
        report.code = 1;
        return report;
    }
    if !found.findings.is_empty() {
        found.findings.sort();
        report.err("Layer C0 FAIL: untracked self-report(s):");
        for finding in &found.findings {
            report.err(format!("    - {finding}"));
        }
        report.err("");
        report.err("  A comment declaring work undone is a defect report nobody filed.");
        report.err("  Name the round, the `debt-*` id or the carry item that owns it,");
        report.err("  or finish the work and delete the sentence.");
        report.code = 1;
        return report;
    }
    let carried: usize = baseline.iter().map(|(_, n)| n).sum();
    report.out(format!(
        "  self-report gate: {} file(s), {total_strong} strong-signal \
         block-hit(s), {} tracked, {carried} carried in BASELINE, \
         0 untracked",
        found.files, found.cited_blocks
    ));
    let listed = |counts: &BTreeMap<&str, usize>| {
        counts
            .iter()
            .filter(|(_, n)| **n > 0)
            .map(|(p, n)| format!("{p}={n}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    report.out(format!("    strong: {}", listed(&found.strong)));
    report.out(format!(
        "    census (measured, NOT gated): {}",
        listed(&found.census)
    ));
    report
}

/// The gate.
pub struct SelfReport;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SelfReport;

impl Gate for SelfReport {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify self_report_lint")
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

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved
            .paths
            .iter()
            .any(|path| path == OWN || (path.starts_with("crates/") && path.ends_with(".rs")));
        asked.then(|| changed(tree, moved, &BASELINE))
    }

    /// The script reads no argument: every argv is the check.
    fn main(&self, cx: &Context, _argv: &[String]) -> Report {
        self.check(cx)
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("self-report gate FAIL: {e}")),
        };
        let paths = match sources(corpus) {
            Ok(paths) => paths,
            Err(e) => return Report::refused(format!("self-report gate FAIL: {e}")),
        };
        let mut files = Vec::new();
        for path in paths {
            match corpus.text(&path) {
                Ok(Some(text)) => files.push((path, text)),
                Ok(None) => {}
                Err(e) => return Report::refused(format!("self-report gate FAIL: {path}: {e}")),
            }
        }
        judge(&files, &BASELINE)
    }

    /// The script has no selftest: given `--selftest` it runs the check.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{blocks, changed, judge, sources, walk, GATE, OWN};
    use crate::gate::Moved;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "self_report_lint");
    }

    fn files(list: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
        list.iter().map(|(p, t)| (p.to_string(), *t)).collect()
    }

    #[test]
    fn self_report_refuses_an_untracked_strong_phrase_and_passes_a_tracked_one() {
        let tree = files(&[(
            "crates/a/src/lib.rs",
            "// TODO: finish this\nfn f() {}\n// not wired yet (R4401)\n",
        )]);
        let report = judge(&tree, &[]);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr.lines().nth(1).unwrap(),
            "    - crates/a/src/lib.rs:1: comment block asserts `TODO` and names no tracker (no R<round> / debt-<id> / carry N<k> / §<n>)"
        );
        let found = walk(&tree, &[]);
        assert_eq!(found.cited_blocks, 1);
        assert_eq!(found.findings.len(), 1);
    }

    #[test]
    fn self_report_reads_a_token_on_a_word_boundary_and_prose_in_any_case() {
        let tree = files(&[(
            "crates/a/src/lib.rs",
            "// hacked TODOs here\n// For Now it waits\n",
        )]);
        let found = walk(&tree, &[]);
        assert_eq!(found.strong["TODO"], 0);
        assert_eq!(found.strong["HACK"], 0);
        assert_eq!(found.strong["for now"], 1);
    }

    #[test]
    fn self_report_holds_the_baseline_in_both_directions() {
        let tree = files(&[(
            "crates/a/src/lib.rs",
            "// TODO one\nfn f() {}\n// TODO two\n",
        )]);
        let one = [("crates/a/src/lib.rs::TODO", 1)];
        assert_eq!(walk(&tree, &one).findings.len(), 1);
        let two = [("crates/a/src/lib.rs::TODO", 2)];
        let report = judge(&tree, &two);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  self-report gate: 1 file(s), 2 strong-signal block-hit(s), 0 tracked, 2 carried in BASELINE, 0 untracked\n    strong: TODO=2\n    census (measured, NOT gated): \n"
        );
        let three = [("crates/a/src/lib.rs::TODO", 3)];
        let findings = walk(&tree, &three).findings;
        assert_eq!(
            findings,
            ["crates/a/src/lib.rs::TODO: BASELINE carries 3 but 2 fire(s) now -- lower or drop the entry in this file so the carry can only shrink"]
        );
    }

    #[test]
    fn self_report_refuses_an_empty_population_and_a_silent_vocabulary() {
        assert_eq!(judge(&[], &[]).code, 1);
        let quiet = files(&[("crates/a/src/lib.rs", "// nothing to say\n")]);
        let report = judge(&quiet, &[]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("matched NOTHING in 1 file(s)"));
    }

    #[test]
    fn self_report_keys_a_merged_test_by_its_old_path_and_skips_target() {
        let corpus = Corpus::in_memory([
            ("crates/a/tests/it/files/x.rs", ""),
            ("crates/a/src/target/gen.rs", ""),
            ("crates/a/src/lib.rs", ""),
            ("crates/a/src/a/b.rs", ""),
            ("crates/a/src/a-b.rs", ""),
        ]);
        assert_eq!(
            sources(&corpus).unwrap(),
            [
                "crates/a/src/a/b.rs",
                "crates/a/src/a-b.rs",
                "crates/a/src/lib.rs",
                "crates/a/tests/it/files/x.rs"
            ]
        );
        let tree = files(&[("crates/a/tests/it/files/x.rs", "// TODO x\n")]);
        let found = walk(&tree, &[("crates/a/tests/x.rs::TODO", 1)]);
        assert!(found.findings.is_empty());
        assert_eq!(blocks(&["// a", "/* b", "x", "* c"]).len(), 2);
    }

    #[test]
    fn self_report_answers_a_change_for_its_files_and_the_rows_that_name_them() {
        let undone = "// TODO x\n";
        let tree = Corpus::in_memory([
            ("crates/a/src/lib.rs", undone),
            ("crates/b/src/lib.rs", undone),
            ("crates/a/tests/it/files/x.rs", undone),
        ]);
        let rows = [
            ("crates/a/tests/x.rs::TODO", 1),
            ("crates/c/src/lib.rs::TODO", 1),
        ];
        let said = |paths: &[&str]| -> Vec<String> {
            changed(&tree, &Moved::of(paths), &rows)
                .unwrap()
                .into_iter()
                .map(|found| found.key)
                .collect()
        };
        // Red if a file that did not move is answered for, or a line is part of the key.
        let found = said(&["crates/a/src/lib.rs"]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].starts_with("crates/a/src/lib.rs: comment block asserts"));
        // Red if a merged test is not read by its row, or a row outlives its file.
        assert_eq!(said(&["crates/a/tests/it/files/x.rs"]), [""; 0]);
        assert_eq!(said(&["crates/c/src/lib.rs"]).len(), 1);
        // The baseline itself moved: every file is asked.
        assert_eq!(said(&[OWN]).len(), 3);
        assert!(GATE.change(&tree, &Moved::of(&["docs/a.md"])).is_none());
    }
}
