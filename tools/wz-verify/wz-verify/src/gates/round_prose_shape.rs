// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `round-prose-shape`: a ledger bullet file holds one bullet per line.
//!
//! The gate `scripts/append-round.sh` and Layer C0 of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh round_prose_shape`. It is the port of the script of the same name, whose
//! output it gave byte for byte; that script is deleted, and the rule is the crate
//! `wz-round-prose`'s (`bullets`), whose binary a landing's filing runs.
//!
//! # The rule
//!
//! A ledger bullet file holds one bullet per line, because the ledger reads each non-empty line as
//! a bullet and a wrapped paragraph becomes a bullet per physical line. A line that continues the
//! one before it is refused: an indented line that does not open with `- `, or a line opening
//! lower-case after one that ends without closing punctuation. The decision file is prose and is
//! not read.
//!
//! # Differences from the script
//!
//! 1. `--bullets` reads the files it is handed from the disk (they are a round's arguments,
//!    not the tree's), relative to the tree's root; an unreadable one is refused with
//!    Python's `OSError` line on stderr (exit 1), not a traceback.
//! 2. A failed selftest assertion is printed as `AssertionError: <message>` on stderr, not as
//!    a traceback.

use wz_round_prose::bullets;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[
        "the bullet files --bullets names",
        "the location of the tree",
    ],
};

/// The gate.
pub struct RoundProseShape;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RoundProseShape;

impl Gate for RoundProseShape {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify round_prose_shape")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// A round's bullet file, as append-round.sh hands it: one bullet a line.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<crate::gate::LaneRun> {
        let bullets = crate::gate::lane_file(
            scratch,
            "changes.txt",
            "- The first change, on one line.\n- The second change, on one line.\n",
        );
        vec![crate::gate::LaneRun::of(&["--bullets", &bullets])]
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script has no tree mode; its `--bullets` mode over no file is the nearest.
    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &["--bullets".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        self.main(cx, &["--selftest".to_string()])
    }

    /// The script's own argv reading: exactly `--selftest`, or `--bullets FILE...`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            if let Err(message) = bullets::selftest_cases() {
                return Report::refused(format!("AssertionError: {message}"));
            }
            let mut report = Report::default();
            report.out("round-prose-shape: selftest ok");
            return report;
        }
        if argv.first().is_none_or(|a| a != "--bullets") {
            let mut report = Report::refused(
                "usage: wz-verify round_prose_shape --bullets FILE... | --selftest",
            );
            report.code = 2;
            return report;
        }
        cx.asked(|of| bullets::check(of, &argv[1..]))
    }
}

#[cfg(test)]
mod tests {
    use super::RoundProseShape;
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;
    use wz_round_prose::bullets::{check, continuations, selftest_cases, CLEAN, WRAPPED};

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "round_prose_shape");
    }

    #[test]
    fn round_prose_shape_accepts_every_clean_text() {
        for text in CLEAN {
            assert_eq!(continuations(text), [], "{text}");
        }
    }

    #[test]
    fn round_prose_shape_refuses_every_wrapped_text_at_its_lines() {
        for (text, lines) in WRAPPED {
            let got: Vec<usize> = continuations(text).iter().map(|(n, _)| *n).collect();
            assert_eq!(got, *lines, "{text}");
        }
        assert_eq!(
            continuations("- a\n  b\nc\n"),
            [
                (2, "an indented line that opens no bullet"),
                (
                    3,
                    "a lower-case line after a line with no closing punctuation"
                )
            ]
        );
    }

    #[test]
    fn round_prose_shape_selftest_and_argv() {
        assert_eq!(selftest_cases(), Ok(()));
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let ok = RoundProseShape.main(&cx, &argv(&["--selftest"]));
        assert_eq!(
            (ok.code, ok.stdout.as_str()),
            (0, "round-prose-shape: selftest ok\n")
        );
        let usage = RoundProseShape.main(&cx, &argv(&["--check"]));
        assert_eq!(usage.code, 2);
        let none = cx.asked(|of| check(of, &[]));
        assert_eq!(
            none.stdout,
            "  round-prose-shape: 0 bullet file(s), one bullet per line\n"
        );
        let gone = cx.asked(|of| check(of, &["x.txt".to_string()]));
        assert_eq!(
            (gone.code, gone.stderr.as_str()),
            (
                1,
                "FileNotFoundError: [Errno 2] No such file or directory: 'x.txt'\n"
            )
        );
    }
}
