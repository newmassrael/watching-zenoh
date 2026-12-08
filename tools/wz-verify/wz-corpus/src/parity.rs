// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A port against the Python it ports: what each side printed and its exit code, and where the
//! two differ (`wz-verify parity`, `wz-plan parity`).

use std::fmt::Write as _;

/// What one side printed, and its exit code (none when a signal ended it).
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
}

impl Run {
    /// What a finished process printed and how it ended, or a run that says it could not be
    /// started.
    pub fn of(done: std::io::Result<std::process::Output>, what: &str) -> Run {
        match done {
            Ok(out) => Run {
                stdout: out.stdout,
                stderr: out.stderr,
                code: out.status.code(),
            },
            Err(e) => Run {
                stdout: Vec::new(),
                stderr: format!("{what} could not be started: {e}\n").into_bytes(),
                code: None,
            },
        }
    }
}

/// One side's line at a difference, its end of line kept; none where that side has ended.
pub type Line<'a> = Option<&'a [u8]>;

/// The first line where `a` and `b` differ: its 1-based number and each side's line; none
/// when the bytes are equal.
pub fn first_difference<'a>(a: &'a [u8], b: &'a [u8]) -> Option<(usize, Line<'a>, Line<'a>)> {
    if a == b {
        return None;
    }
    let mut left = a.split_inclusive(|&byte| byte == b'\n');
    let mut right = b.split_inclusive(|&byte| byte == b'\n');
    let mut line = 1;
    loop {
        let (x, y) = (left.next(), right.next());
        if x != y {
            return Some((line, x, y));
        }
        line += 1;
    }
}

/// The verdict on one pair: whether they agree on stdout, the exit code and, where `stderr`,
/// stderr too; and the lines that say where they do not.
pub fn compare(label: &str, python: &Run, rust: &Run, stderr: bool) -> (bool, String) {
    let mut out = String::new();
    let mut streams = vec![("stdout", &python.stdout, &rust.stdout)];
    if stderr {
        streams.push(("stderr", &python.stderr, &rust.stderr));
    }
    let equal = python.code == rust.code && streams.iter().all(|(_, a, b)| a == b);
    let _ = writeln!(out, "{label}: {}", if equal { "equal" } else { "differs" });
    for (name, a, b) in streams {
        if let Some((line, x, y)) = first_difference(a, b) {
            let _ = writeln!(out, "  {name} line {line}:");
            let _ = writeln!(out, "    python: {}", shown(x));
            let _ = writeln!(out, "    rust:   {}", shown(y));
        }
    }
    if python.code != rust.code {
        let _ = writeln!(
            out,
            "  exit: python {}, rust {}",
            code(python.code),
            code(rust.code)
        );
    }
    (equal, out)
}

/// A line as a comparison shows it: quoted, so a space or an end of line that differs is seen.
fn shown(line: Line) -> String {
    match line {
        Some(line) => format!("{:?}", String::from_utf8_lossy(line)),
        None => "(no more output)".to_string(),
    }
}

fn code(code: Option<i32>) -> String {
    code.map_or_else(|| "(a signal)".to_string(), |code| code.to_string())
}

#[cfg(test)]
mod tests {
    use super::{compare, first_difference, Run};

    fn run(stdout: &str, stderr: &str, code: i32) -> Run {
        Run {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            code: Some(code),
        }
    }

    #[test]
    fn the_first_difference_is_the_first_line_that_differs_or_ends() {
        assert_eq!(first_difference(b"a\nb\n", b"a\nb\n"), None);
        assert_eq!(
            first_difference(b"a\nb\nc\n", b"a\nx\nc\n"),
            Some((2, Some(&b"b\n"[..]), Some(&b"x\n"[..])))
        );
        assert_eq!(
            first_difference(b"a\nb\n", b"a\n"),
            Some((2, Some(&b"b\n"[..]), None))
        );
        assert_eq!(
            first_difference(b"a\nb", b"a\nb\n"),
            Some((2, Some(&b"b"[..]), Some(&b"b\n"[..])))
        );
    }

    #[test]
    fn a_pair_agrees_only_on_its_streams_and_the_exit_code() {
        let same = compare(
            "a_gate --check",
            &run("x\n", "", 0),
            &run("x\n", "", 0),
            true,
        );
        assert_eq!(same, (true, "a_gate --check: equal\n".to_string()));
        let (equal, text) = compare(
            "a_gate",
            &run("x\ny\n", "e\n", 1),
            &run("x\nz\n", "e\n", 0),
            true,
        );
        assert!(!equal);
        assert_eq!(
            text,
            "a_gate: differs\n  stdout line 2:\n    python: \"y\\n\"\n    rust:   \"z\\n\"\n  exit: python 1, rust 0\n"
        );
        let signal = Run {
            code: None,
            ..run("", "", 0)
        };
        let (equal, text) = compare("a_gate", &signal, &run("", "", 0), true);
        assert!(!equal && text.ends_with("  exit: python (a signal), rust 0\n"));
    }

    #[test]
    fn a_pair_that_leaves_stderr_out_agrees_on_stdout_and_the_exit_code_alone() {
        // Red if stderr is compared where the caller leaves it out: a side that reports its
        // timings there would never agree.
        let (equal, text) = compare(
            "plan",
            &run("x\n", "took 1 s\n", 0),
            &run("x\n", "", 0),
            false,
        );
        assert_eq!((equal, text.as_str()), (true, "plan: equal\n"));
        // Red if stderr is shown or the exit code ignored where stderr is left out.
        let (equal, text) = compare("plan", &run("x\n", "a\n", 2), &run("x\n", "b\n", 0), false);
        assert_eq!(
            (equal, text.as_str()),
            (false, "plan: differs\n  exit: python 2, rust 0\n")
        );
    }

    #[test]
    fn a_process_that_cannot_start_is_a_run_that_says_so() {
        let missing = std::process::Command::new("/nonexistent/wz-parity-program").output();
        let got = Run::of(missing, "the program");
        // Red if a process that never started reads as one that printed nothing and exited 0.
        assert_eq!((got.stdout.len(), got.code), (0, None));
        assert!(
            String::from_utf8_lossy(&got.stderr).starts_with("the program could not be started: "),
            "{got:?}"
        );
    }
}
