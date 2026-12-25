// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `tree-citation`: a `path:LINE` citation of this tree must name a line the tree has.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! tree_citation_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. Docstrings are read from the
//! Python syntax (`wz_corpus::pyparse`). `scripts/append-round.sh` runs `--prose` on a round's
//! prose files before the entry is appended.
//!
//! # The rule
//!
//! A `path:LINE` citation of this tree names a line the tree has. A citation is a path whose first
//! segment is a top-level directory of the tracked files, then `:LINE` or `:FIRST-LAST`; it must
//! name a tracked file and its last line must be inside it. A path inside a submodule, one whose
//! first two segments name nothing tracked, and a bare file name are not graded. `--check` reads
//! the comments of the tracked sources, scripts and hooks, not their code or Markdown; `--prose`
//! reads the files it is handed, a round's prose before it freezes.
//!
//! The rule is the crate `wz-round-prose`'s (`tree`), whose binary a landing's filing runs.
//!
//! # Differences from the script
//!
//! 1. The tree is the corpus's: tracked files and the untracked ones git does not ignore, where
//!    the script lists `git ls-files -s`.
//! 2. `--prose` reads the files it is handed from the disk (they are a round's prose, not the
//!    tree's), and its advice looks for a symbol as a whole word in the corpus's files under
//!    `crates/`, where the script asks `git grep -w -F` of the tracked ones.
//! 3. A failed selftest assertion is printed as `AssertionError: <message>` on stderr, not as a
//!    traceback.

use wz_round_prose::tree::{assertion, check, check_prose, selftest_cases, unlisted};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the location of the tree",
        "the prose files the command line names",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The gate.
pub struct TreeCitation;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TreeCitation;

impl Gate for TreeCitation {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify tree_citation_gate")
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

    /// A round's prose, which the round files append; any prose file stands for it.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--prose", "tools/wz-verify/README.md"]]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    /// The script's own argv reading: `--selftest`, `--check` or `--prose FILE...`, every mode
    /// after the selftest's assertions.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.first().is_some_and(|a| a == "--prose") {
            return cx.asked(|of| check_prose(of, &argv[1..]));
        }
        if let Err(message) = selftest_cases() {
            return assertion(message);
        }
        if argv == ["--selftest"] {
            let mut report = Report::default();
            report.out("tree-citation: selftest ok");
            return report;
        }
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return unlisted(&e),
        };
        if argv == ["--check"] {
            return check(corpus);
        }
        let mut report = Report::refused(
            "usage: wz-verify tree_citation_gate --check | --prose FILE... | --selftest",
        );
        report.code = 2;
        report
    }
}

#[cfg(test)]
mod tests {
    use wz_corpus::Corpus;
    use wz_round_prose::tree::{
        check, citations, comment_lines, docstrings, fixture, judge, selftest_cases, CASES,
    };

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "tree_citation_gate");
    }

    #[test]
    fn tree_citation_gate_judges_every_selftest_case() {
        let tree = fixture();
        for (path, first, last, want) in CASES {
            let got = judge(&tree, path, *first, *last);
            match want {
                None => assert_eq!(got, None, "{path}"),
                Some(want) => assert!(got.unwrap().contains(want), "{path}"),
            }
        }
    }

    #[test]
    fn tree_citation_gate_selftest_assertions_hold() {
        assert_eq!(selftest_cases(), Ok(()));
    }

    #[test]
    fn tree_citation_gate_reads_comments_and_docstrings_only() {
        assert_eq!(
            citations("x crates/a/b.rs:07-9"),
            [("crates/a/b.rs".to_string(), 7, 9)]
        );
        let py = "def f():\n    \"\"\"One.\n\n    two\n    \"\"\"\n";
        assert_eq!(
            docstrings(py),
            [
                (2, "One.".to_string()),
                (3, String::new()),
                (4, "    two".to_string()),
                (5, "    ".to_string())
            ]
        );
        assert_eq!(comment_lines("a.c", "int x; // y\n * z\nq\n").len(), 2);
    }

    #[test]
    fn tree_citation_gate_checks_a_tree() {
        let corpus = Corpus::in_memory([
            (
                "crates/a/src/lib.rs",
                "// see crates/a/src/lib.rs:2\nfn f() {}\n",
            ),
            ("scripts/x.sh", "# crates/a/src/lib.rs:9\n"),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "tree-citation: FAIL -- 1 citation(s) of this tree name no such line:\n  - \
             scripts/x.sh:1: crates/a/src/lib.rs:9 -- line 9 is past the end of \
             `crates/a/src/lib.rs` (2 lines)\n  Re-point each at the line it means now; a \
             citation that cannot be kept true\n  names the symbol instead of the line.\n"
        );
        let clean = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let report = check(&clean);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("graded 0 citations"));
    }
}
