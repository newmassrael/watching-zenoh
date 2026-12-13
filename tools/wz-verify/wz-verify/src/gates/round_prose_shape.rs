// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `round-prose-shape`: a ledger bullet file holds one bullet per line.
//!
//! The gate `scripts/append-round.sh` and Layer C0 of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh round_prose_shape`. It is the port of the script of the same name, whose
//! output it gave byte for byte; that script is deleted, and the rule is this file's.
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

use wz_corpus::py;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_str;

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

/// What a complete bullet ends with.
const CLOSERS: &[char] = &['.', ':', ';', '!', '?', ')', ']', '}', '"', '\'', '`'];

/// The gate.
pub struct RoundProseShape;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RoundProseShape;

/// `(line number, why)` for each line that continues the previous one.
fn continuations(text: &str) -> Vec<(usize, &'static str)> {
    let mut found = Vec::new();
    let mut previous = "";
    for (number, raw) in py::splitlines(text).into_iter().enumerate() {
        let line = py::rstrip(raw);
        if py::strip(line).is_empty() {
            continue;
        }
        let body = py::lstrip(line);
        if line != body && !body.starts_with("- ") {
            found.push((number + 1, "an indented line that opens no bullet"));
        } else if !previous.is_empty()
            && body.chars().next().is_some_and(char::is_lowercase)
            && !previous.ends_with(CLOSERS)
        {
            found.push((
                number + 1,
                "a lower-case line after a line with no closing punctuation",
            ));
        }
        previous = body;
    }
    found
}

fn found_repr(found: &[(usize, &str)]) -> String {
    let items: Vec<String> = found
        .iter()
        .map(|(n, why)| format!("({n}, {})", py_str(why)))
        .collect();
    format!("[{}]", items.join(", "))
}

const CLEAN: &[&str] = &[
    "QUIC: per-class frame budget on the link driver.\nRuntime: Close deletes the transport.\n",
    "- first bullet\n- second bullet\n",
    "Open: interest ids (818); route_push stamping (741)\nThe register is updated after this lands.\n",
    "One bullet ending in a `symbol`\nwz-capi-c: a crate named lower-case after a closed line.\n",
    "\n\nA bullet after blank lines.\n",
];

const WRAPPED: &[(&str, &[usize])] = &[
    (
        "The gate reads every line of the file and\nrefuses the ones that continue a sentence.\n",
        &[2],
    ),
    ("- a list item whose text\n  hangs under the dash\n", &[2]),
    (
        "Changes in this round\nwere many and\nwrapped at a column.\n",
        &[2, 3],
    ),
];

/// The script's selftest assertions; the error is the failed assertion's message.
fn selftest_cases() -> Result<(), String> {
    for text in CLEAN {
        let found = continuations(text);
        if !found.is_empty() {
            return Err(format!(
                "selftest: refused {}: {}",
                py_str(text),
                found_repr(&found)
            ));
        }
    }
    for (text, lines) in WRAPPED {
        let got: Vec<usize> = continuations(text).iter().map(|(n, _)| *n).collect();
        if got != *lines {
            return Err(format!(
                "selftest: {} gave {got:?}, want {lines:?}",
                py_str(text)
            ));
        }
    }
    Ok(())
}

fn assertion(message: String) -> Report {
    Report::refused(format!("AssertionError: {message}"))
}

/// Python's text of an `OSError` from `open(path)`.
fn os_error(e: &std::io::Error, path: &str) -> String {
    let (name, errno, what) = match e.kind() {
        std::io::ErrorKind::NotFound => ("FileNotFoundError", 2, "No such file or directory"),
        std::io::ErrorKind::PermissionDenied => ("PermissionError", 13, "Permission denied"),
        _ if e.raw_os_error() == Some(21) => ("IsADirectoryError", 21, "Is a directory"),
        _ => {
            return format!("OSError: {e}: {}", py_str(path));
        }
    };
    format!("{name}: [Errno {errno}] {what}: {}", py_str(path))
}

/// The bullet files `--bullets` names, read from the disk.
const BULLETS: &str = "the bullet files --bullets names";

fn bullets(cx: &Context, paths: &[String]) -> Report {
    if let Err(message) = selftest_cases() {
        return assertion(message);
    }
    let mut findings = Vec::new();
    let files = cx.tracer().outside(BULLETS);
    for path in paths {
        let bytes = match files.read(cx.root().join(path)) {
            Ok(bytes) => bytes,
            Err(e) => return Report::refused(os_error(&e, path)),
        };
        let text = py::universal_newlines(&py::decode_replace(&bytes));
        for (number, why) in continuations(&text) {
            findings.push(format!("{path}:{number}: {why}"));
        }
    }
    if !findings.is_empty() {
        let mut report = Report::refused(
            "round-prose-shape: FAIL -- a bullet file is hard-wrapped; each line becomes a bullet:",
        );
        for f in &findings {
            report.err(format!("  - {f}"));
        }
        report.err("  Write one bullet per line, unwrapped, and end each with its punctuation.");
        return report;
    }
    let mut report = Report::default();
    report.out(format!(
        "  round-prose-shape: {} bullet file(s), one bullet per line",
        paths.len()
    ));
    report
}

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
            if let Err(message) = selftest_cases() {
                return assertion(message);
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
        bullets(cx, &argv[1..])
    }
}

#[cfg(test)]
mod tests {
    use super::{bullets, continuations, selftest_cases, RoundProseShape, CLEAN, WRAPPED};
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;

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
        let none = bullets(&cx, &[]);
        assert_eq!(
            none.stdout,
            "  round-prose-shape: 0 bullet file(s), one bullet per line\n"
        );
        let gone = bullets(&cx, &["x.txt".to_string()]);
        assert_eq!(
            (gone.code, gone.stderr.as_str()),
            (
                1,
                "FileNotFoundError: [Errno 2] No such file or directory: 'x.txt'\n"
            )
        );
    }
}
