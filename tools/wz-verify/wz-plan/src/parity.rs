// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-plan parity`: this port against the Python it ports, on the same tree and the same
//! arguments: `python3 -I scripts/lib/lane_digest.py --root ROOT ARGS` and `wz-plan --root ROOT
//! lane-digest ARGS`, each run in ROOT, compared on stdout and the exit code. Stderr is not
//! compared: the Python ends every command with where its analyses came from and how long they
//! took (`report`), which no two runs share.
//!
//! ```text
//! wz-plan [--root DIR] parity [-- ARGS...]
//! ```
//!
//! Without ARGS it compares the units of HEAD (`--lanes`) and the digest of each (`--digests`),
//! what a plan selects by and a verdict is keyed by. The Python's plan store is a directory of
//! this run's own, so it reads back no digest an earlier run kept. Exit 0 when every run agrees,
//! 1 when one does not, 2 for a command line it refuses.

use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use wz_corpus::parity::{compare, Run};
use wz_corpus::scratch::TempDir;

/// The Python this crate ports, relative to the root of the tree it reads.
pub const SCRIPT: &str = "scripts/lib/lane_digest.py";
/// The variable that names the Python's plan store (`scripts/lib/plan_store.py`).
pub const STORE_ENV: &str = "WZ_PLAN_STORE";
/// The runs `parity` compares when it is given none.
pub const DEFAULT_RUNS: [&[&str]; 2] = [&["--lanes"], &["--digests"]];
/// How many lines of a failed side's stderr a difference shows.
const STDERR_TAIL: usize = 20;

/// The Python over `args` as `scripts/verify-once.sh` runs the planner (`python3 -I`), in
/// `root`, its plan store in `store`.
pub fn python(root: &Path, args: &[String], store: &Path) -> Run {
    let done = Command::new("python3")
        .arg("-I")
        .arg(SCRIPT)
        .arg("--root")
        .arg(root)
        .args(args)
        .current_dir(root)
        .env(STORE_ENV, store)
        .stdin(Stdio::null())
        .output();
    Run::of(done, "wz-plan parity: python3")
}

/// This port's `exe` over `args`, in `root`.
pub fn rust(exe: &Path, root: &Path, args: &[String]) -> Run {
    let done = Command::new(exe)
        .arg("--root")
        .arg(root)
        .arg("lane-digest")
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    Run::of(done, "wz-plan parity: wz-plan")
}

/// The argument lists `parity`'s arguments name, or the message of a usage error.
pub fn runs(args: &[String]) -> Result<Vec<Vec<String>>, String> {
    match args {
        [] => Ok(DEFAULT_RUNS
            .iter()
            .map(|run| run.iter().map(|arg| arg.to_string()).collect())
            .collect()),
        [dashes] if dashes == "--" => Err("-- is followed by the arguments of a run".to_string()),
        [dashes, given @ ..] if dashes == "--" => Ok(vec![given.to_vec()]),
        [other, ..] => Err(format!("the arguments of a run follow --, not {other}")),
    }
}

/// The last `n` lines of `stderr`, each as `  <side> stderr: <line>`.
fn stderr_tail(side: &str, stderr: &[u8], n: usize) -> String {
    let text = String::from_utf8_lossy(stderr);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..]
        .iter()
        .map(|line| format!("  {side} stderr: {line}\n"))
        .collect()
}

/// How many of the stdout lines that differ a verdict numbers.
const LINES_NUMBERED: usize = 20;

/// The stdout lines at which `a` and `b` differ, each side's n-th line against the other's, and
/// how many lines the longer has: a listing of units or digests in the order of the units differs
/// at the units the two read apart.
fn differing_lines(a: &[u8], b: &[u8]) -> (Vec<usize>, usize) {
    let left: Vec<&[u8]> = a.split_inclusive(|&byte| byte == b'\n').collect();
    let right: Vec<&[u8]> = b.split_inclusive(|&byte| byte == b'\n').collect();
    let lines = left.len().max(right.len());
    let differ = (0..lines)
        .filter(|&n| left.get(n) != right.get(n))
        .map(|n| n + 1)
        .collect();
    (differ, lines)
}

/// The verdict on one run as `parity` prints it: whether the sides agree, and what says where
/// they do not: the first difference, the numbers of the lines that differ, and the end of the
/// stderr of a side that failed.
pub fn verdict(label: &str, python: &Run, rust: &Run) -> (bool, String) {
    let (equal, mut text) = compare(label, python, rust, false);
    let (differ, lines) = differing_lines(&python.stdout, &rust.stdout);
    if differ.len() > 1 {
        let shown: Vec<String> = differ
            .iter()
            .take(LINES_NUMBERED)
            .map(usize::to_string)
            .collect();
        text.push_str(&format!(
            "  {} of {lines} stdout line(s) differ: {}{}\n",
            differ.len(),
            shown.join(", "),
            if differ.len() > LINES_NUMBERED {
                ", ..."
            } else {
                ""
            }
        ));
    }
    if !equal {
        for (side, run) in [("python", python), ("rust", rust)] {
            if run.code != Some(0) {
                text.push_str(&stderr_tail(side, &run.stderr, STDERR_TAIL));
            }
        }
    }
    (equal, text)
}

/// `wz-plan parity ARGS` over the tree at `root`, this port being `exe`: prints each run's
/// verdict as it ends; the exit code.
pub fn command(root: &Path, exe: &Path, args: &[String]) -> i32 {
    let runs = match runs(args) {
        Ok(runs) => runs,
        Err(message) => {
            eprintln!("wz-plan parity: error: {message}");
            return 2;
        }
    };
    let store = match TempDir::new("wz-plan-parity-") {
        Ok(store) => store,
        Err(e) => {
            eprintln!("wz-plan parity: no directory for the Python's plan store: {e}");
            return 2;
        }
    };
    let mut agree = 0;
    for args in &runs {
        let (python, rust) = std::thread::scope(|scope| {
            let python = scope.spawn(|| python(root, args, &store.path));
            let rust = rust(exe, root, args);
            let python = python
                .join()
                .unwrap_or_else(|panicked| std::panic::resume_unwind(panicked));
            (python, rust)
        });
        let (equal, text) = verdict(&args.join(" "), &python, &rust);
        agree += usize::from(equal);
        // A closed pipe ends the printing, not the verdict.
        let _ = std::io::stdout().lock().write_all(text.as_bytes());
    }
    let _ = writeln!(
        std::io::stdout().lock(),
        "parity: {agree} of {} run(s) equal",
        runs.len()
    );
    i32::from(agree != runs.len())
}

#[cfg(test)]
mod tests {
    use super::{python, runs, rust, verdict, SCRIPT};
    use wz_corpus::parity::Run;
    use wz_corpus::scratch::TempDir;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    fn run(stdout: &str, stderr: &str, code: i32) -> Run {
        Run {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            code: Some(code),
        }
    }

    #[test]
    fn parity_runs_the_units_and_digests_or_the_run_it_is_given() {
        // Red if the default leaves out the units or the digests, which the plan and the ledger
        // are made of.
        assert_eq!(
            runs(&[]).unwrap(),
            vec![strings(&["--lanes"]), strings(&["--digests"])]
        );
        assert_eq!(
            runs(&strings(&["--", "--digest", "C"])).unwrap(),
            vec![strings(&["--digest", "C"])]
        );
        // Red if a run's arguments are taken without the --, or an empty run is compared.
        assert!(runs(&strings(&["--lanes"])).is_err());
        assert!(runs(&strings(&["--"])).is_err());
    }

    #[test]
    fn the_python_runs_isolated_in_the_root_with_a_store_of_its_own() {
        let dir = TempDir::new("wz-plan-parity-test-").unwrap();
        let lib = dir.path.join("scripts/lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(
            dir.path.join(SCRIPT),
            "import os, sys\nprint(sys.flags.isolated, sys.argv[1:])\nprint(os.getcwd() == os.path.realpath(sys.argv[2]))\nprint(os.environ['WZ_PLAN_STORE'])\nsys.exit(3)\n",
        )
        .unwrap();
        let store = TempDir::new("wz-plan-parity-store-").unwrap();
        let root = dir.path.to_string_lossy().into_owned();
        let ran = python(&dir.path, &strings(&["--lanes"]), &store.path);
        // Red if the Python is not run as verify-once runs it, over another root, or with the
        // clone's plan store, from which it would read back digests an older reader kept.
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            format!(
                "1 ['--root', '{root}', '--lanes']\nTrue\n{}\n",
                store.path.display()
            )
        );
        assert_eq!(ran.code, Some(3));
    }

    #[test]
    fn the_port_is_given_the_root_and_the_lane_digest_command() {
        let dir = TempDir::new("wz-plan-parity-test-").unwrap();
        let ran = rust(
            std::path::Path::new("echo"),
            &dir.path,
            &strings(&["--digest", "C"]),
        );
        // Red if the port is run as another command, or over another root than the Python.
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            format!("--root {} lane-digest --digest C\n", dir.path.display())
        );
    }

    #[test]
    fn a_difference_shows_the_end_of_the_stderr_of_a_side_that_failed() {
        let (equal, text) = verdict("--lanes", &run("a\n", "x\ny\n", 0), &run("a\n", "", 0));
        // Red if a run that agrees on stdout and the exit code is called different for its stderr.
        assert_eq!((equal, text.as_str()), (true, "--lanes: equal\n"));
        let long: String = (0..30).map(|n| format!("line {n}\n")).collect();
        let (equal, text) = verdict("--digests", &run("a\n", "took\n", 0), &run("", &long, 2));
        assert!(!equal);
        // Red if the failed side's error is not shown, if more than its last twenty lines are, or
        // if the side that did not fail has its stderr shown.
        assert!(
            text.contains("  rust stderr: line 29\n") && text.contains("  rust stderr: line 10\n")
        );
        assert!(!text.contains(": line 9\n") && !text.contains("python stderr"));
    }

    #[test]
    fn a_difference_numbers_the_lines_that_differ() {
        let (equal, text) = verdict(
            "--digests",
            &run("a\nb\nc\nd\n", "", 0),
            &run("a\nx\nc\ny\ne\n", "", 0),
        );
        // Red if only the first difference is said: a run that reads many units apart would
        // show one at a time.
        assert!(!equal);
        assert!(
            text.ends_with("  3 of 5 stdout line(s) differ: 2, 4, 5\n"),
            "{text}"
        );
        let (_, one) = verdict("--lanes", &run("a\n", "", 0), &run("b\n", "", 0));
        // Red if a single difference is numbered again below its own lines.
        assert!(!one.contains("line(s) differ"), "{one}");
    }
}
