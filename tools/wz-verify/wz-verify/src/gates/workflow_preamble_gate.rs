// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workflow-preamble`: every hosted job runs, before it checks out, the steps its rows ask of
//! it: git writes long paths on Windows, and the tools' pools take the runner's CPUs.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! workflow_preamble_gate`. It began as the port of a script that held the longpaths row alone,
//! whose output it gave byte for byte; that script is deleted, and the rules are this file's.
//!
//! # The rule
//!
//! Each row of [`ROWS`] names a step and the jobs that owe it; a job that owes it runs it before
//! its first checkout, and, where the row says so, runs it even when it checks nothing out: the
//! steps a job owes before anything else, its preamble.
//!
//! Every hosted job that may run on Windows lets git write long paths before it checks out. A job
//! may run on Windows when its `runs-on` names windows, or when `runs-on` is an expression and the
//! job's own text names a Windows runner image; such a job that checks out (`actions/checkout`)
//! must run `git config --system core.longpaths true` before its first checkout. Every job that
//! runs steps writes `WZ_JOBS` to `GITHUB_ENV` ([`JOBS_STEP`]) before its first checkout, and
//! whether it checks out or not. The workflows are read as text: the job blocks are the two-space
//! keys under `jobs:`.
//!
//! # Differences from the script
//!
//! 1. The workflows are the corpus's `.yml` files directly under `.github/workflows`: a work
//!    tree's untracked files git does not ignore are among them, as they are among the script's
//!    `glob`; a file git ignores there is not, where the script reads it.
//! 2. A workflow is read as UTF-8 with an invalid sequence replaced, where the script's strict
//!    read ends it with a traceback.

use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Docstring, Gate, Origin, Reads, Report};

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

/// The script's docstring, which it prints for an argv it does not take.
pub const DOC: Docstring = r#"R4796 (no register item) -- every hosted job runs, before it checks out, the steps its rows
ask of it: git writes long paths on Windows, and the tools' pools take the runner's CPUs.

Git for Windows keeps the 260-character path limit unless `core.longpaths` is set, and the SCE
submodule holds file names past it (docs/adr/0170-... of SCE is 214 characters), so a checkout with
submodules on a Windows runner fails before the job does anything. Round 4796 added the step
`git config --system core.longpaths true` to every Windows job that existed then; a job written
later without it went red on every run (the pinned-library package job of platform.yml, and the
release's Windows packages), and nothing refused it. This gate holds the rule for every job.

The tools' pools take as many workers as the runner gives (scripts/lib/jobs.py), and a hosted
job's runner is the job's alone, so every job that runs steps writes WZ_JOBS=<its CPUs> to
GITHUB_ENV before its first checkout, whether it checks out or not. Why each job carries its own
copy of that line, where a shared action would hold it once, is the head of ci.yml.

    wz-verify workflow_preamble_gate --check      every workflow under .github/workflows
    wz-verify workflow_preamble_gate --selftest   each rule on workflows made here

A job may run on Windows when its `runs-on` names windows, or when `runs-on` is an expression
and the job's own text names a Windows runner image (a matrix row). Such a job that checks out
(`actions/checkout`) must run the longpaths step before its first checkout. A text read of the
workflow files, no YAML library: the job blocks are the two-space keys under `jobs:`, as the
other workflow gates of this tree read them.
"#;

/// The workflows, from the root.
pub const WORKFLOWS: &str = ".github/workflows";
/// The step that must come before the first checkout.
pub const STEP: &str = "git config --system core.longpaths true";
/// The step that gives the tools' pools the runner's CPUs (`scripts/lib/jobs.py`); macOS has no
/// `nproc`.
pub const JOBS_STEP: &str =
    r#"echo "WZ_JOBS=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN)" >> "$GITHUB_ENV""#;

/// A step the jobs a row covers run before their first checkout.
pub struct Row {
    /// The step's text, as its `run:` line holds it.
    pub step: &'static str,
    /// What the step does, as the summary says it.
    pub does: &'static str,
    /// Which jobs owe the step, as the findings and the summary name them.
    pub owers: &'static str,
    /// Whether a job owes it.
    pub owes: fn(&Body<'_>) -> bool,
    /// Whether a job that checks nothing out owes it still.
    pub without_checkout: bool,
}

/// The longpaths step: Windows jobs, before a checkout.
pub const LONGPATHS: Row = Row {
    step: STEP,
    does: "lets git write long paths",
    owers: "may run on Windows",
    owes: may_run_on_windows,
    without_checkout: false,
};

/// The pools' step: every job that runs steps, before a checkout or without one.
pub const POOLS: Row = Row {
    step: JOBS_STEP,
    does: "gives the tools' pools the runner's CPUs",
    owers: "runs steps",
    owes: runs_steps,
    without_checkout: true,
};

/// The rows the gate holds, in the order it reports them.
pub const ROWS: [&Row; 2] = [&LONGPATHS, &POOLS];

static JOB_KEY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^  ([A-Za-z_][A-Za-z0-9_-]*):\s*(?:#.*)?$", pyre::NONE));
static RUNS_ON: LazyLock<Re> = LazyLock::new(|| Re::new(r"^    runs-on:\s*(.*)$", pyre::NONE));
static WINDOWS_IMAGE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bwindows-(?:latest|\d{4}|11-arm)\b", pyre::NONE));
static STEPS: LazyLock<Re> = LazyLock::new(|| Re::new(r"^    steps:\s*(?:#.*)?$", pyre::NONE));
static CHECKOUT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:-\s+)?uses:\s*actions/checkout@", pyre::NONE));

/// One job's lines: (1-based number, text).
pub type Body<'t> = Vec<(usize, &'t str)>;

/// Each job's lines by its key under `jobs:`, in the order the keys first appear; a key stated
/// twice keeps its first place and its last lines, as the script's `dict` does.
pub fn jobs_of(text: &str) -> Vec<(String, Body<'_>)> {
    let lines = py::splitlines(text);
    let Some(start) = lines.iter().position(|line| py::rstrip(line) == "jobs:") else {
        return Vec::new();
    };
    let mut jobs: Vec<(String, Body<'_>)> = Vec::new();
    let mut current: Option<usize> = None;
    for (index, line) in lines.iter().enumerate().skip(start + 1) {
        if !line.is_empty() && !line.starts_with(' ') && !line.starts_with('#') {
            break;
        }
        if let Some(found) = JOB_KEY.match_(line) {
            let name = found.g(1);
            current = Some(match jobs.iter().position(|(job, _)| job == name) {
                Some(at) => {
                    jobs[at].1.clear();
                    at
                }
                None => {
                    jobs.push((name.to_string(), Vec::new()));
                    jobs.len() - 1
                }
            });
        } else if let Some(at) = current {
            jobs[at].1.push((index + 1, line));
        }
    }
    jobs
}

/// Whether a job may run on Windows: its `runs-on` names windows, or is an expression and the
/// job's own text names a Windows runner image.
pub fn may_run_on_windows(body: &Body<'_>) -> bool {
    let Some(runs_on) = body
        .iter()
        .find_map(|(_, line)| RUNS_ON.match_(line).map(|m| m.g(1)))
    else {
        return false;
    };
    if runs_on.to_lowercase().contains("windows") {
        return true;
    }
    runs_on.contains("${{")
        && body
            .iter()
            .any(|(_, line)| WINDOWS_IMAGE.is_match(&line.to_lowercase()))
}

/// Whether a job runs steps of its own (a job that calls a reusable workflow runs none).
pub fn runs_steps(body: &Body<'_>) -> bool {
    body.iter().any(|(_, line)| STEPS.match_(line).is_some())
}

/// The findings of one workflow by one row.
pub fn findings_of(row: &Row, name: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (job, body) in jobs_of(text) {
        if !(row.owes)(&body) {
            continue;
        }
        let first = body
            .iter()
            .find(|(_, line)| CHECKOUT.match_(line).is_some())
            .map(|(number, _)| *number);
        let step = body
            .iter()
            .filter(|(_, line)| line.contains(row.step) && !py::lstrip(line).starts_with('#'))
            .map(|(number, _)| *number)
            .min();
        let (step_text, owers) = (row.step, row.owers);
        match (first, step) {
            (Some(first), step) if step.is_none_or(|step| step > first) => out.push(format!(
                "{name}: job {job} {owers} and checks out at line {first} before any step runs \
                 `{step_text}`"
            )),
            (None, None) if row.without_checkout => out.push(format!(
                "{name}: job {job} {owers} and no step of it runs `{step_text}`"
            )),
            _ => {}
        }
    }
    out
}

/// The findings of every workflow by one row, (name, text) sorted by name, and how many jobs owe
/// its step; none at all is a finding too.
pub fn scan(row: &Row, workflows: &[(String, &str)]) -> (Vec<String>, usize) {
    let mut findings = Vec::new();
    let mut judged = 0;
    for (name, text) in workflows {
        judged += jobs_of(text)
            .iter()
            .filter(|(_, body)| (row.owes)(body))
            .count();
        findings.extend(findings_of(row, name, text));
    }
    if judged == 0 {
        findings.push(format!(
            "no job of any workflow {}; the reader is broken",
            row.owers
        ));
    }
    (findings, judged)
}

/// The `*.yml` files directly under [`WORKFLOWS`], by name.
fn workflows(corpus: &Corpus) -> wz_corpus::Result<Vec<(String, &str)>> {
    let prefix = format!("{WORKFLOWS}/");
    let mut out = Vec::new();
    for (path, entry) in corpus.entries() {
        let Some(name) = path.strip_prefix(&prefix) else {
            continue;
        };
        if !entry.is_blob() || name.contains('/') || !name.ends_with(".yml") {
            continue;
        }
        if let Some(text) = corpus.text(path)? {
            out.push((name.to_string(), text));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// `--check` over a corpus.
fn check(corpus: &Corpus) -> Report {
    let files = match workflows(corpus) {
        Ok(files) => files,
        Err(e) => return Report::refused(format!("workflow-preamble: FAIL {e}")),
    };
    let scans: Vec<(&Row, Vec<String>, usize)> = ROWS
        .iter()
        .map(|row| {
            let (findings, judged) = scan(row, &files);
            (*row, findings, judged)
        })
        .collect();
    let mut report = Report::default();
    for line in scans.iter().flat_map(|(_, findings, _)| findings) {
        report.out(format!("workflow-preamble: FAIL {line}"));
        report.code = 1;
    }
    if report.code != 0 {
        return report;
    }
    for (row, _, judged) in &scans {
        report.out(format!(
            "workflow-preamble: OK -- {judged} job(s) {}, each {} before it checks out",
            row.owers, row.does
        ));
    }
    report
}

fn jobs_step_lines() -> String {
    format!("      - name: Give the tools' pools the runner's CPUs\n        shell: bash\n        run: {JOBS_STEP}\n")
}

fn step_lines() -> String {
    format!(
        "      - name: Let git write paths longer than 260 characters\n        if: runner.os == \
         'Windows'\n        shell: bash\n        run: {STEP}\n"
    )
}

const CHECKOUT_LINES: &str = "      - name: Checkout (with submodules)
        uses: actions/checkout@v4
        with:
          submodules: recursive
";

fn workflow(job: &str, runs_on: &str, steps: &str, extra: &str) -> String {
    format!("on: push\njobs:\n  {job}:\n    runs-on: {runs_on}\n{extra}    steps:\n{steps}")
}

/// The selftest's failed labels, in its order; empty when every case holds.
fn selftest_failures() -> Vec<&'static str> {
    let mut failures = Vec::new();
    let mut expect = |label: &'static str, ok: bool| {
        if !ok {
            failures.push(label);
        }
    };
    let step = step_lines();
    let windows =
        |steps: &str| findings_of(&LONGPATHS, "w", &workflow("a", "windows-latest", steps, ""));
    expect(
        "a Windows job with the step first passes",
        windows(&format!("{step}{CHECKOUT_LINES}")).is_empty(),
    );
    expect(
        "a Windows job with no step is refused",
        !windows(CHECKOUT_LINES).is_empty(),
    );
    expect(
        "a Windows job with the step after its checkout is refused",
        !windows(&format!("{CHECKOUT_LINES}{step}")).is_empty(),
    );
    expect(
        "a step only in a comment is no step",
        !windows(&format!("      # {STEP}\n{CHECKOUT_LINES}")).is_empty(),
    );
    let matrix = "    strategy:\n      matrix:\n        os: [ubuntu-latest, windows-latest]\n";
    expect(
        "a matrix row on Windows makes the job a Windows job",
        !findings_of(
            &LONGPATHS,
            "w",
            &workflow("m", "${{ matrix.os }}", CHECKOUT_LINES, matrix),
        )
        .is_empty(),
    );
    expect(
        "a Linux job needs no step",
        findings_of(
            &LONGPATHS,
            "w",
            &workflow("l", "ubuntu-latest", CHECKOUT_LINES, ""),
        )
        .is_empty(),
    );
    expect(
        "a Windows job that checks nothing out needs no step",
        findings_of(
            &LONGPATHS,
            "w",
            &workflow("n", "windows-latest", "      - run: echo\n", ""),
        )
        .is_empty(),
    );
    let two = format!(
        "on: push\njobs:\n  a:\n    runs-on: windows-latest\n    steps:\n{step}{CHECKOUT_LINES}  \
         b:\n    runs-on: windows-latest\n    steps:\n{CHECKOUT_LINES}"
    );
    let jobs: Vec<String> = findings_of(&LONGPATHS, "w", &two)
        .iter()
        .map(|f| {
            py::split_ws(f)
                .get(2)
                .map_or(String::new(), |s| s.to_string())
        })
        .collect();
    expect("the step of one job does not cover the next", jobs == ["b"]);
    let (found, judged) = scan(&LONGPATHS, &[]);
    expect(
        "a tree with no Windows job is refused as a broken reader",
        judged == 0 && found.iter().any(|line| line.contains("reader is broken")),
    );
    let pools = jobs_step_lines();
    let linux = |steps: &str| findings_of(&POOLS, "w", &workflow("p", "ubuntu-22.04", steps, ""));
    expect(
        "a job with the pools' step first passes",
        linux(&format!("{pools}{CHECKOUT_LINES}")).is_empty(),
    );
    expect(
        "a job that checks out before the pools' step is refused",
        !linux(&format!("{CHECKOUT_LINES}{pools}")).is_empty(),
    );
    expect(
        "a job with steps and no pools' step is refused, a checkout or none",
        !linux(CHECKOUT_LINES).is_empty() && !linux("      - run: echo\n").is_empty(),
    );
    expect(
        "a job that checks nothing out may run the pools' step anywhere",
        linux(&format!("      - run: echo\n{pools}")).is_empty(),
    );
    expect(
        "the pools' step only in a comment is no step",
        !linux(&format!("      # {JOBS_STEP}\n{CHECKOUT_LINES}")).is_empty(),
    );
    let reusable = "on: push\njobs:\n  r:\n    uses: ./.github/workflows/x.yml\n";
    expect(
        "a job that calls a reusable workflow runs no step and owes none",
        findings_of(&POOLS, "w", reusable).is_empty(),
    );
    expect(
        "a Windows job owes the pools' step too",
        !findings_of(
            &POOLS,
            "w",
            &workflow(
                "a",
                "windows-latest",
                &format!("{step}{CHECKOUT_LINES}"),
                "",
            ),
        )
        .is_empty(),
    );
    failures
}

/// The gate.
pub struct WorkflowPreamble;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WorkflowPreamble;

impl Gate for WorkflowPreamble {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify workflow_preamble_gate")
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
        &["--check"]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("workflow-preamble: FAIL {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        for label in &failures {
            report.out(format!("workflow-preamble selftest: FAIL {label}"));
        }
        if failures.is_empty() {
            report.out("workflow-preamble selftest: PASS");
        } else {
            report.code = 1;
        }
        report
    }

    /// Exactly `--check` or exactly `--selftest`; anything else prints the docstring, exit 2.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--check" => self.check(cx),
            [one] if one == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report::default();
                report.out(DOC);
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        check, findings_of, jobs_of, jobs_step_lines, may_run_on_windows, selftest_failures,
        step_lines, workflow, Body, WorkflowPreamble, CHECKOUT_LINES, DOC, LONGPATHS, POOLS,
    };
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "workflow_preamble_gate");
    }

    #[test]
    fn workflow_preamble_gate_selftest_holds() {
        assert_eq!(selftest_failures(), Vec::<&str>::new());
    }

    #[test]
    fn workflow_preamble_gate_reads_jobs_under_jobs_only() {
        let text = "on: push\njobs:\n  a:  # first\n    runs-on: x\n# a comment\n\n  b:\n    runs-on: y\n  a:\n    runs-on: z\nenv:\n  c:\n";
        let jobs = jobs_of(text);
        let names: Vec<&str> = jobs.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["a", "b"]);
        assert_eq!(jobs[0].1, [(10, "    runs-on: z")]);
        assert_eq!(jobs[1].1, [(8, "    runs-on: y")]);
        assert!(jobs_of("on: push\n").is_empty());
    }

    #[test]
    fn workflow_preamble_gate_tells_a_windows_job() {
        let body = |lines: &[&'static str]| -> Body<'static> {
            lines.iter().enumerate().map(|(i, l)| (i + 1, *l)).collect()
        };
        assert!(may_run_on_windows(&body(&["    runs-on: Windows-2022"])));
        assert!(!may_run_on_windows(&body(&[
            "    runs-on: ubuntu-latest",
            "  windows-latest"
        ])));
        assert!(may_run_on_windows(&body(&[
            "    runs-on: ${{ matrix.os }}",
            "  os: [Windows-11-arm]"
        ])));
        assert!(!may_run_on_windows(&body(&[
            "    runs-on: ${{ matrix.os }}",
            "  os: [windows-20]"
        ])));
        assert!(!may_run_on_windows(&body(&["  runs-on: windows-latest"])));
    }

    #[test]
    fn workflow_preamble_gate_names_the_job_and_its_checkout_line() {
        let findings = findings_of(
            &LONGPATHS,
            "ci.yml",
            &workflow("build", "windows-latest", CHECKOUT_LINES, ""),
        );
        assert_eq!(
            findings,
            ["ci.yml: job build may run on Windows and checks out at line 7 before any step runs `git config --system core.longpaths true`"]
        );
        let findings = findings_of(
            &POOLS,
            "ci.yml",
            &workflow("echo", "ubuntu-22.04", "      - run: echo\n", ""),
        );
        assert_eq!(
            findings,
            [
                r#"ci.yml: job echo runs steps and no step of it runs `echo "WZ_JOBS=$(nproc 2>/dev/null || getconf _NPROCESSORS_ONLN)" >> "$GITHUB_ENV"`"#
            ]
        );
    }

    #[test]
    fn workflow_preamble_gate_checks_the_corpus_workflows() {
        let good = workflow(
            "a",
            "windows-latest",
            &format!("{}{}{CHECKOUT_LINES}", jobs_step_lines(), step_lines()),
            "",
        );
        let bad = workflow(
            "b",
            "windows-latest",
            &format!("{}{CHECKOUT_LINES}", jobs_step_lines()),
            "",
        );
        let corpus = Corpus::in_memory(vec![
            (".github/workflows/z.yml", good.as_str()),
            (".github/workflows/nested/x.yml", bad.as_str()),
            (".github/workflows/y.yaml", bad.as_str()),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "workflow-preamble: OK -- 1 job(s) may run on Windows, each lets git write long paths before it checks out\nworkflow-preamble: OK -- 1 job(s) runs steps, each gives the tools' pools the runner's CPUs before it checks out\n"
        );
        let corpus = Corpus::in_memory(vec![
            (".github/workflows/b.yml", bad.as_str()),
            (".github/workflows/a.yml", "on: push\n"),
        ]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert!(report
            .stdout
            .starts_with("workflow-preamble: FAIL b.yml: job b may run on Windows"));
        let report = check(&Corpus::in_memory(vec![(
            ".github/workflows/a.yml",
            "on: push\n",
        )]));
        assert_eq!(
            report.stdout,
            "workflow-preamble: FAIL no job of any workflow may run on Windows; the reader is broken\nworkflow-preamble: FAIL no job of any workflow runs steps; the reader is broken\n"
        );
    }

    #[test]
    fn workflow_preamble_gate_prints_its_doc_for_another_argv() {
        let cx = Context::new(PathBuf::from("/nonexistent-root"));
        let report = WorkflowPreamble.main(&cx, &["--check".to_string(), "x".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(report.stdout, format!("{DOC}\n"));
        assert!(DOC.starts_with("R4796 (no register item) -- every hosted job"));
        assert!(DOC.contains("the head of ci.yml"));
        assert!(DOC.ends_with("as the\nother workflow gates of this tree read them.\n"));
    }
}
