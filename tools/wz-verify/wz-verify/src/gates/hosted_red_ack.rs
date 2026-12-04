// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hosted_red_ack`: whether a red hosted run is acknowledged by a row the pushed range adds to
//! `docs/hosted-red-acks.md`, naming the run and every job that failed in it.
//!
//! The port of `scripts/lib/hosted_red_ack.py`, whose docstring (printed below as its usage)
//! states the rule. It reads the range's diff with `git diff -U0`, a read-only git call, and
//! runs nothing else; the previous-run gate calls it with `--range` and `--run`, and it has no
//! check of the tree of its own, so the gate's check is its call with no argument: the usage,
//! exit 2.
//!
//! Deliberate differences:
//!
//! 1. Git's output is decoded with replacement where Python's `text=True` raises on bytes the
//!    locale cannot decode.
//! 2. The selftest's scratch repository is committed through `wz_corpus::scratch::Fixture`, whose
//!    commits carry the fixture identity rather than `t <t@t>`; the diff the arms read is the
//!    same.

use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{Context, Gate, Report};
use crate::text::py_str_list;

const ACK_FILE: &str = "docs/hosted-red-acks.md";

/// The script's docstring, which it prints as its usage.
const DOC: &str = "Is a red hosted run acknowledged by a row THIS push adds?\n\nR4393 (no register item) -- the acknowledgement any pusher, a queue integrator included, reads.\n\nThe previous-run gate (`scripts/lib/previous-run-gate.sh`) refuses a push while the\nprevious hosted run is red unless someone who looked says so. The saying used to be an\nenvironment variable on the pushing process (`WZ_ACK_RED=<run id>`). A verdict that\ndepends on the pusher's environment cannot be reproduced by anything that pushes for\nthe pusher: a queue integrator cherry-picks a commit, runs the repository's pre-push\nhook on the result and pushes, and the author's environment is not there. The saying\nis therefore a row in `docs/hosted-red-acks.md`, written in a commit of the range being\npushed, and the gate reads the row from the range it is given.\n\nA row acknowledges run R for this push when the range ADDS a table row whose second\ncell holds R written in backticks. That is exactly the file's own format: the second\ncolumn is `run`, and a row naming two runs holds both (`` `1`,`2` ``). Three properties\nare kept on purpose:\n\n  * per push: only a row ADDED in the range counts, so a row from an earlier push\n    cannot cover a later red silently, which is what the environment variable's\n    \"per invocation\" guaranteed and the file's own rows record being repeated for;\n  * per run: the id is matched whole between backticks, so one run's id never\n    acknowledges another whose digits contain it;\n  * by the author, not the gate: nothing here reads the first column, so the label is\n    the author's (a slug, a debt item), and it needs no round number the commit cannot\n    know.\n\nA row also NAMES EVERY JOB THAT FAILED in the run it acknowledges (2026-11-30). Each\n`--job <name>` the gate passes is one failed job of the run, and the row that names the\nrun must hold that job's key: the `Layer <id>` its name carries in parentheses\n(`non-default test legs (Layer C1bnl, shard 4/6)` is `Layer C1bnl`), or its whole name\nwhen it carries none. Before this a row named the run alone, so a run that failed in one\nmore job than the run before it was acknowledged by the same row, and four reds of one\nlane surfaced one at a time over four days behind a red that was already acknowledged.\nNow a new failing job is one the author has to name, and so to have read.\n\n    hosted_red_ack.py --range <base>..<tip> --run <id> [--job <name>]... [--repo <dir>]\n        exit 0 acknowledged; 1 not acknowledged (the jobs no row names are listed);\n        2 usage or git failed\n    hosted_red_ack.py --selftest\n";

static LAYER_IN_NAME: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\(Layer ([A-Za-z0-9]+)", pyre::NONE));

/// The table rows the range adds to the acknowledgement file, or the text of the
/// `CalledProcessError` / `OSError` git's run raised.
fn added_rows(repo: &str, rng: &str) -> Result<Vec<String>, String> {
    let args = ["diff", "-U0", "--no-color", rng, "--", ACK_FILE];
    let done = wz_corpus::git::command(Path::new(repo), &args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| {
            let text = e.to_string();
            let text = text
                .rsplit_once(" (os error ")
                .map_or(text.as_str(), |(h, _)| h);
            match e.raw_os_error() {
                Some(errno) => format!("[Errno {errno}] {text}: 'git'"),
                None => text.to_string(),
            }
        })?;
    if !done.status.success() {
        let mut shown = vec!["git", "-C", repo];
        shown.extend(args);
        let rc = done.status.code().unwrap_or(-1);
        return Err(format!(
            "Command '{}' returned non-zero exit status {rc}.",
            py_str_list(&shown)
        ));
    }
    let out = py::universal_newlines(&py::decode_replace(&done.stdout));
    Ok(py::splitlines(&out)
        .into_iter()
        .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
        .map(|line| line[1..].to_string())
        .collect())
}

/// What a row has to hold to name the failed job `name`: its `Layer <id>`, or the name.
fn job_key(name: &str) -> String {
    match LAYER_IN_NAME.search(name) {
        Some(m) => format!("Layer {}", m.g(1)),
        None => name.to_string(),
    }
}

/// Whether `text` holds `key` as a whole.
fn names(text: &str, key: &str) -> bool {
    Re::new(
        &format!(r"(?<![A-Za-z0-9]){}(?![A-Za-z0-9])", pyre::escape(key)),
        pyre::NONE,
    )
    .search(text)
    .is_some()
}

/// The keys of `jobs` the best row naming `run` leaves out, or none when no row names `run`.
fn unnamed_jobs<S: AsRef<str>>(rows: &[S], run: &str, jobs: &[&str]) -> Option<Vec<String>> {
    let needle = format!("`{run}`");
    let mut best: Option<Vec<String>> = None;
    for row in rows {
        let row = row.as_ref();
        if !row.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = row.split('|').collect();
        if cells.len() > 2 && cells[2].contains(&needle) {
            let rest = cells[3..].join("|");
            let missing: Vec<String> = jobs
                .iter()
                .map(|j| job_key(j))
                .filter(|key| !names(&rest, key))
                .collect();
            if best.as_ref().is_none_or(|b| missing.len() < b.len()) {
                best = Some(missing);
            }
        }
    }
    best
}

/// True when a row names `run` and every job of `jobs`.
fn acknowledges<S: AsRef<str>>(rows: &[S], run: &str, jobs: &[&str]) -> bool {
    unnamed_jobs(rows, run, jobs).is_some_and(|missing| missing.is_empty())
}

fn usage() -> Report {
    let mut report = Report::default();
    report.err(DOC);
    report.code = 2;
    report
}

fn run(argv: &[String]) -> Report {
    let mut range = None;
    let mut run_id = None;
    let mut repo = None;
    let mut jobs: Vec<&str> = Vec::new();
    let mut it = argv.iter();
    while let Some(key) = it.next() {
        if !matches!(key.as_str(), "--range" | "--run" | "--repo" | "--job") {
            return usage();
        }
        let Some(value) = it.next() else {
            return usage();
        };
        match key.as_str() {
            "--job" => jobs.push(value),
            "--range" => range = Some(value.as_str()),
            "--run" => run_id = Some(value.as_str()),
            _ => repo = Some(value.as_str()),
        }
    }
    let (Some(range), Some(run_id)) = (range, run_id) else {
        return usage();
    };
    if run_id.is_empty() || !run_id.bytes().all(|b| b.is_ascii_digit()) {
        return usage();
    }
    let mut report = Report::default();
    let rows = match added_rows(repo.unwrap_or("."), range) {
        Ok(rows) => rows,
        Err(err) => {
            report.err(format!(
                "hosted_red_ack: git could not read the range: {err}"
            ));
            report.code = 2;
            return report;
        }
    };
    match unnamed_jobs(&rows, run_id, &jobs) {
        None => report.code = 1,
        Some(missing) if !missing.is_empty() => {
            report.err(format!(
                "hosted_red_ack: a row names run {run_id} but not every job that failed in it; \
                 name each (its `Layer <id>`, or its whole name) in that row: {}",
                missing.join("; ")
            ));
            report.code = 1;
        }
        Some(_) => {}
    }
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const HEADER: &str = "| label | run | commit | note |\n|---|---|---|---|\n";
const OLD_ROW: &str = "| old | `111` | `aaaa` | read earlier |\n";

/// Each arm: (name, verdict got, verdict wanted).
fn arms() -> Vec<(&'static str, bool, bool)> {
    let fixture = wz_corpus::scratch::Fixture::new();
    let root = fixture.root().to_string_lossy().into_owned();
    let old = format!("{HEADER}{OLD_ROW}");
    let base = fixture.commit(
        &[
            (ACK_FILE, Some(old.as_str())),
            ("docs/other.md", Some("x\n")),
        ],
        &[],
    );
    let tip = fixture.commit(
        &[(
            ACK_FILE,
            Some(
                format!(
                    "{old}| mine | `222` | `bbbb` | new |\n| two | `333`,`444` | `cccc` | pair |\n"
                )
                .as_str(),
            ),
        )],
        &[],
    );
    let rows_of = |rng: &str| added_rows(&root, rng).unwrap_or_default();
    let mut out = Vec::new();
    let rows = rows_of(&format!("{base}..{tip}"));
    out.push((
        "a row added in the range acknowledges its run",
        acknowledges(&rows, "222", &[]),
        true,
    ));
    out.push((
        "a row naming two runs acknowledges each",
        acknowledges(&rows, "333", &[]) && acknowledges(&rows, "444", &[]),
        true,
    ));
    out.push((
        "a run no row names is not acknowledged",
        acknowledges(&rows, "555", &[]),
        false,
    ));
    out.push((
        "a row of an earlier push does not count",
        acknowledges(&rows, "111", &[]),
        false,
    ));
    out.push((
        "an id inside a longer id is not the run",
        acknowledges(&rows, "22", &[]),
        false,
    ));
    out.push((
        "an id not between backticks is not the run",
        acknowledges(&["| x | 222 | y | z |"], "222", &[]),
        false,
    ));
    out.push((
        "the run named in the note cell is not acknowledged",
        acknowledges(&["| x | `1` | y | `222` |"], "222", &[]),
        false,
    ));
    out.push((
        "a line that is not a table row is not an acknowledgement",
        acknowledges(&["note `222`"], "222", &[]),
        false,
    ));
    let tip2 = fixture.commit(
        &[
            (ACK_FILE, Some(old.as_str())),
            ("docs/other.md", Some("y\n")),
        ],
        &[],
    );
    out.push((
        "a range that adds no row acknowledges nothing",
        acknowledges(&rows_of(&format!("{tip}..{tip2}")), "222", &[]),
        false,
    ));
    out.push((
        "a row removed in the range acknowledges nothing",
        acknowledges(&rows_of(&format!("{tip}..{tip2}")), "333", &[]),
        false,
    ));
    out.push((
        "a row added and removed inside the range counts for nothing",
        acknowledges(&rows_of(&format!("{base}..{tip2}")), "222", &[]),
        false,
    ));
    let tip3 = fixture.commit(
        &[(
            ACK_FILE,
            Some(format!("{old}| again | `222` | `dddd` | acknowledged again |\n").as_str()),
        )],
        &[],
    );
    let later = format!("{tip2}..{tip3}");
    out.push((
        "a run acknowledged again by a later push counts there",
        acknowledges(&rows_of(&later), "222", &[]),
        true,
    ));
    let cli = |run_id: &str| {
        let argv: Vec<String> = [
            "--repo",
            root.as_str(),
            "--range",
            later.as_str(),
            "--run",
            run_id,
        ]
        .iter()
        .map(|a| a.to_string())
        .collect();
        run(&argv).code
    };
    out.push((
        "the CLI form agrees with the function",
        cli("222") == 0,
        true,
    ));
    out.push((
        "the CLI form refuses a run the range does not name",
        cli("999") == 1,
        true,
    ));
    let named = ["| r | `7` | `e` | Layer C1bn: a red read; and pico library package x86 single (windows-latest) |"];
    let both = [
        "passive-dissection feature set (Layer C1bn)",
        "pico library package x86 single (windows-latest)",
    ];
    let with_c1y = [both[0], both[1], "routing + adminspace lanes (Layer C1y)"];
    out.push((
        "a row naming every failed job acknowledges",
        acknowledges(&named, "7", &both),
        true,
    ));
    out.push((
        "a job named by its Layer id is named",
        job_key("non-default test legs (Layer C1bnl, shard 4/6)") == "Layer C1bnl",
        true,
    ));
    out.push((
        "a job with no Layer id is named whole",
        job_key("codegen verify (Layers B + B2 + Bc)") == "codegen verify (Layers B + B2 + Bc)",
        true,
    ));
    out.push((
        "a failed job the row leaves out is not acknowledged",
        acknowledges(&named, "7", &with_c1y),
        false,
    ));
    out.push((
        "the job left out is the one reported",
        unnamed_jobs(&named, "7", &with_c1y) == Some(vec!["Layer C1y".to_string()]),
        true,
    ));
    out.push((
        "a job named only in another run's row is not named for this run",
        acknowledges(
            &[named[0], "| s | `8` | `f` | Layer C1y |"],
            "7",
            &["x (Layer C1y)"],
        ),
        false,
    ));
    out.push((
        "a longer Layer id does not name a shorter one",
        acknowledges(
            &["| r | `7` | `e` | Layer C1bnl |"],
            "7",
            &["y (Layer C1bn)"],
        ),
        false,
    ));
    out
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failed = 0;
    let arms = arms();
    for (name, got, want) in &arms {
        let ok = got == want;
        report.out(format!("  {} {name}", if ok { "ok  " } else { "FAIL" }));
        failed += usize::from(!ok);
    }
    let total = 21;
    report.out(format!(
        "hosted_red_ack selftest: {}/{total} arm(s) pass",
        total - failed
    ));
    report.code = u8::from(failed > 0);
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HostedRedAck;

/// The gate.
pub struct HostedRedAck;

impl Gate for HostedRedAck {
    fn python(&self) -> &'static str {
        "scripts/lib/hosted_red_ack.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, _cx: &Context) -> Report {
        run(&[])
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, _cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            selftest()
        } else {
            run(argv)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_red_ack_every_arm_behaves_as_claimed() {
        let arms = arms();
        assert_eq!(arms.len(), 21);
        for (name, got, want) in arms {
            assert_eq!(got, want, "{name}");
        }
    }

    #[test]
    fn hosted_red_ack_prints_its_docstring_on_a_usage_error() {
        for argv in [
            vec![],
            vec!["--run", "1"],
            vec!["--range", "a..b", "--run", "x1"],
            vec!["--bogus"],
        ] {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            let report = run(&argv);
            assert_eq!(report.code, 2);
            assert!(report
                .stderr
                .starts_with("Is a red hosted run acknowledged"));
            assert!(report
                .stderr
                .ends_with("    hosted_red_ack.py --selftest\n\n"));
        }
    }

    #[test]
    fn hosted_red_ack_words_a_git_failure_as_python_does() {
        let fixture = wz_corpus::scratch::Fixture::new();
        fixture.commit(&[(ACK_FILE, Some(HEADER))], &[]);
        let repo = fixture.root().to_string_lossy().into_owned();
        let err = added_rows(&repo, "nope..nada").expect_err("an unknown range");
        assert_eq!(
            err,
            format!(
                "Command '['git', '-C', {}, 'diff', '-U0', '--no-color', 'nope..nada', '--', \
                 'docs/hosted-red-acks.md']' returned non-zero exit status 128.",
                crate::text::py_str(&repo)
            )
        );
    }
}
