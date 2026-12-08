// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `job-budget-binding`: every hosted workflow's job that runs `job-budget-margin.sh` declares an integer
//! `timeout-minutes`, hands the margin script exactly `timeout-minutes * 60` seconds, and writes
//! the start stamp the margin step reads; a population of zero gated jobs fails.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! job_budget_binding`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. It reads no argument and has no
//! selftest, so every argv, `--selftest` included, is the check.
//!
//! # The rule
//!
//! A job time budget is one fact in two places. Every `ci.yml` job that runs `job-budget-margin.sh`
//! declares an integer `timeout-minutes`, hands the margin script exactly `timeout-minutes * 60`
//! seconds, and carries the stamp step the margin step reads; a population of zero gated jobs
//! fails. Which jobs have a budget gate is reported, not required.
//!
//! # Differences from the script
//!
//! 1. The hosted workflows are read from the corpus, not the disk; a tree the corpus cannot
//!    read is `  job-budget-binding FAIL: cannot read <path>: <error>`, on stderr, exit 1.
//! 2. An exception the script does not catch is printed as the last line of its traceback, on
//!    stderr, exit 1: a document or a `jobs` value that is not a mapping is the `AttributeError`
//!    line, and YAML PyYAML refuses is `yaml.YAMLError: <reader's message>`, where PyYAML names
//!    the scanner or parser class and words the position its own way.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{self, Y};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        ".github/workflows/ci.yml",
        ".github/workflows/mutation.yml",
        ".github/workflows/nightly.yml",
    ],
    env: &[],
    outside: &["the location of the tree"],
};

/// `bash scripts/lib/job-budget-margin.sh "$RUNNER_TEMP/wz_job_start" 1800 90 30`
static MARGIN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"job-budget-margin\.sh\s+(\S+)\s+(\d+)", pyre::NONE));
/// `date +%s > "$RUNNER_TEMP/wz_job_start"`
static STAMP: LazyLock<Re> = LazyLock::new(|| Re::new(r"date\s+\+%s\s*>\s*(\S+)", pyre::NONE));

/// `type(value).__name__`, as an `AttributeError` names it.
fn type_name(value: &Y) -> &'static str {
    match value {
        Y::Null => "NoneType",
        Y::Bool(_) => "bool",
        Y::Int(_) => "int",
        Y::Float(_) => "float",
        Y::Str(_) => "str",
        Y::Stamp(s) if s.contains(':') => "datetime.datetime",
        Y::Stamp(_) => "datetime.date",
        Y::List(_) => "list",
        Y::Map(_) => "dict",
    }
}

/// `repr(key)` of a mapping key.
fn key_repr(key: &Y) -> String {
    match key {
        Y::Str(s) => py_str(s),
        other => other.py_str(),
    }
}

fn attribute_error(value: &Y, attribute: &str) -> Report {
    Report::refused(format!(
        "AttributeError: '{}' object has no attribute '{attribute}'",
        type_name(value)
    ))
}

/// The `run` texts of a job's steps that are mappings.
fn runs(job: &Y) -> Vec<&str> {
    let Some(Y::List(steps)) = job.get("steps") else {
        return Vec::new();
    };
    steps
        .iter()
        .filter(|step| matches!(step, Y::Map(_)))
        .filter_map(|step| step.get("run").and_then(Y::as_str))
        .collect()
}

/// An integer `timeout-minutes` (a bool is an int to Python): its value and how it prints.
fn timeout_of(job: &Y) -> Option<(i128, String)> {
    match job.get("timeout-minutes")? {
        Y::Int(text) => text
            .parse::<i128>()
            .ok()
            .filter(|n| n.checked_mul(60).is_some())
            .map(|n| (n, text.clone())),
        Y::Bool(b) => Some((
            i128::from(*b),
            if *b { "True" } else { "False" }.to_string(),
        )),
        _ => None,
    }
}

/// The gate over the hosted workflows' texts, each named by its file name; a job is named
/// `<workflow>:<job>`.
fn check_texts(texts: &[(&str, String)]) -> Report {
    let mut jobs: Vec<(String, Y)> = Vec::new();
    for (base, text) in texts {
        let doc = match yaml::safe_load(text) {
            Ok(doc) => doc,
            Err(e) => return Report::refused(format!("yaml.YAMLError: {e}")),
        };
        let found = match &doc {
            Y::Map(_) => doc.get("jobs"),
            falsy if !falsy.truthy() => None,
            other => return attribute_error(other, "get"),
        };
        let found = match found {
            Some(found) if found.truthy() => found,
            _ => {
                return Report::refused(format!(
                    "  job-budget-binding FAIL: {base} declares no jobs"
                ))
            }
        };
        let Y::Map(found) = found else {
            return attribute_error(found, "items");
        };
        for (name, job) in found {
            let name = match name {
                Y::Str(s) => s.clone(),
                other => other.py_str(),
            };
            jobs.push((key_repr(&Y::Str(format!("{base}:{name}"))), job.clone()));
        }
    }

    let mut failures = Vec::new();
    let mut gated = 0;
    for (name, job) in &jobs {
        if !matches!(job, Y::Map(_)) {
            continue;
        }
        let runs = runs(job);
        let margins: Vec<_> = runs.iter().flat_map(|run| MARGIN.finditer(run)).collect();
        if margins.is_empty() {
            continue;
        }
        gated += 1;

        let Some((timeout, shown)) = timeout_of(job) else {
            failures.push(format!(
                "job {name} runs job-budget-margin.sh but declares no integer `timeout-minutes` \
                 -- the gate would be measuring against a ceiling nothing sets"
            ));
            continue;
        };

        let stamps: BTreeSet<&str> = runs
            .iter()
            .flat_map(|run| STAMP.finditer(run))
            .map(|m| m.g(1))
            .collect();
        for margin in &margins {
            let stamp_arg = margin.g(1);
            // `\d+` digits beyond 128 bits never equal a budget of minutes.
            let budget = margin.g(2).parse::<i128>().ok();
            if budget != Some(timeout * 60) {
                let shown_budget = budget.map_or_else(
                    || margin.g(2).trim_start_matches('0').to_string(),
                    |b| b.to_string(),
                );
                failures.push(format!(
                    "job {name} budgets {shown_budget}s but `timeout-minutes: {shown}` is {}s -- \
                     one fact, two places, and only one moved",
                    timeout * 60
                ));
            }
            if !stamps.contains(stamp_arg) {
                failures.push(format!(
                    "job {name} reads its start stamp from {stamp_arg} and no step in that job \
                     writes it -- the margin gate can only ever fail"
                ));
            }
        }
    }

    if gated == 0 {
        // Population zero is not a pass: the parse stopped matching.
        return Report::refused(
            "  job-budget-binding FAIL: no job runs job-budget-margin.sh -- either every budget \
             gate was removed or this lint stopped recognising them",
        );
    }
    let mut report = Report::default();
    if !failures.is_empty() {
        report.err("  job-budget-binding FAIL:");
        for f in &failures {
            report.err(format!("    {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  job-budget-binding: {gated} of {} job(s) carry a time-budget gate, each bound to its \
         own `timeout-minutes` and to a stamp its job writes",
        jobs.len()
    ));
    report
}

/// The gate over a tree.
fn check(corpus: &Corpus, root: &Path) -> Report {
    let mut texts: Vec<(&str, String)> = Vec::new();
    for rel in HOSTED_WORKFLOWS {
        let path = root.join(rel);
        let base = rel.rsplit('/').next().unwrap_or(rel);
        match corpus.text(rel) {
            Ok(Some(text)) => texts.push((base, py::universal_newlines(text))),
            Ok(None) => {
                return Report::refused(format!(
                    "  job-budget-binding FAIL: cannot read {}",
                    path.display()
                ))
            }
            Err(e) => {
                return Report::refused(format!(
                    "  job-budget-binding FAIL: cannot read {}: {e}",
                    path.display()
                ))
            }
        }
    }
    check_texts(&texts)
}

/// The gate.
pub struct JobBudgetBinding;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &JobBudgetBinding;

impl Gate for JobBudgetBinding {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify job_budget_binding")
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
            Ok(corpus) => check(corpus, cx.root()),
            Err(e) => Report::refused(format!(
                "  job-budget-binding FAIL: cannot read {}: {e}",
                cx.root().join(HOSTED_WORKFLOWS[0]).display()
            )),
        }
    }

    /// The script has no selftest: every argv is its check.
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

    /// The gate over one workflow, ci.yml.
    fn check_text(text: &str) -> Report {
        check_texts(&[("ci.yml", text.to_string())])
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "job_budget_binding");
    }

    const CLEAN: &str = r#"name: CI
on: push
jobs:
  build:
    runs-on: ubuntu-latest
    timeout-minutes: 30
    steps:
      - name: Stamp
        run: date +%s > "$RUNNER_TEMP/wz_job_start"
      - uses: actions/checkout@v4
      - name: Margin
        run: |
          cargo build
          bash scripts/lib/job-budget-margin.sh "$RUNNER_TEMP/wz_job_start" 1800 90 30
  lint:
    runs-on: ubuntu-latest
    steps:
      - run: echo lint
  matrix: [not, a, job]
"#;

    fn stderr_of(text: &str) -> (u8, String) {
        let report = check_text(text);
        if report.code != 0 {
            assert_eq!(report.stdout, "");
        }
        (report.code, report.stderr)
    }

    #[test]
    fn a_bound_budget_passes_and_reports_the_population() {
        let report = check_text(CLEAN);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "  job-budget-binding: 1 of 3 job(s) carry a time-budget gate, each bound to its own \
             `timeout-minutes` and to a stamp its job writes\n"
        );
    }

    #[test]
    fn a_budget_that_moved_alone_is_refused() {
        let moved = CLEAN.replace("timeout-minutes: 30", "timeout-minutes: 20");
        assert_eq!(
            stderr_of(&moved),
            (
                1,
                "  job-budget-binding FAIL:\n    job 'ci.yml:build' budgets 1800s but \
                 `timeout-minutes: 20` is 1200s -- one fact, two places, and only one moved\n"
                    .to_string()
            )
        );
        let leading = CLEAN.replace(" 1800 90 30", " 01800 90 30");
        assert_eq!(check_text(&leading).code, 0);
        let truthy = CLEAN.replace("timeout-minutes: 30", "timeout-minutes: true");
        assert!(stderr_of(&truthy)
            .1
            .contains("budgets 1800s but `timeout-minutes: True` is 60s"));
    }

    #[test]
    fn a_gated_job_without_an_integer_timeout_is_refused() {
        for timeout in [
            "",
            "    timeout-minutes: \"30\"\n",
            "    timeout-minutes: 30.0\n",
        ] {
            let text = CLEAN.replace("    timeout-minutes: 30\n", timeout);
            assert_eq!(
                stderr_of(&text),
                (
                    1,
                    "  job-budget-binding FAIL:\n    job 'ci.yml:build' runs job-budget-margin.sh but \
                     declares no integer `timeout-minutes` -- the gate would be measuring against \
                     a ceiling nothing sets\n"
                        .to_string()
                )
            );
        }
    }

    #[test]
    fn a_stamp_no_step_writes_is_refused() {
        let unstamped = CLEAN.replace("date +%s > \"$RUNNER_TEMP/wz_job_start\"", "true");
        assert_eq!(
            stderr_of(&unstamped).1,
            "  job-budget-binding FAIL:\n    job 'ci.yml:build' reads its start stamp from \
             \"$RUNNER_TEMP/wz_job_start\" and no step in that job writes it -- the margin gate \
             can only ever fail\n"
        );
    }

    #[test]
    fn a_population_of_zero_is_refused() {
        let ungated = CLEAN.replace("job-budget-margin.sh", "job-budget.sh");
        assert_eq!(
            stderr_of(&ungated).1,
            "  job-budget-binding FAIL: no job runs job-budget-margin.sh -- either every budget \
             gate was removed or this lint stopped recognising them\n"
        );
        for empty in ["", "jobs: {}\n", "name: x\n", "0\n"] {
            assert_eq!(
                stderr_of(empty),
                (
                    1,
                    "  job-budget-binding FAIL: ci.yml declares no jobs\n".to_string()
                )
            );
        }
    }

    #[test]
    fn a_document_that_is_no_mapping_ends_the_script() {
        assert_eq!(
            stderr_of("- a\n").1,
            "AttributeError: 'list' object has no attribute 'get'\n"
        );
        assert_eq!(
            stderr_of("jobs: [a]\n").1,
            "AttributeError: 'list' object has no attribute 'items'\n"
        );
        assert!(stderr_of("jobs: [\n").1.starts_with("yaml.YAMLError: "));
    }

    #[test]
    fn the_tree_is_read_from_the_corpus() {
        let root = Path::new("/r");
        let corpus = Corpus::in_memory([
            (HOSTED_WORKFLOWS[0], CLEAN),
            (HOSTED_WORKFLOWS[1], CLEAN),
            (HOSTED_WORKFLOWS[2], CLEAN),
        ]);
        let report = check(&corpus, root);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.contains("3 of 9 job(s)"), "{}", report.stdout);
        let alone = check(&Corpus::in_memory([(HOSTED_WORKFLOWS[0], CLEAN)]), root);
        assert_eq!(
            alone.stderr,
            "  job-budget-binding FAIL: cannot read /r/.github/workflows/nightly.yml\n"
        );
        let missing = check(&Corpus::in_memory(Vec::<(&str, &str)>::new()), root);
        assert_eq!(
            (missing.code, missing.stderr.as_str()),
            (
                1,
                "  job-budget-binding FAIL: cannot read /r/.github/workflows/ci.yml\n"
            )
        );
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--selftest".to_string()]] {
            let report = JobBudgetBinding.main(&cx, &argv);
            assert_eq!(report.code, 1);
            assert!(report.stderr.starts_with(
                "  job-budget-binding FAIL: cannot read /nonexistent/.github/workflows/ci.yml: "
            ));
        }
    }
}
