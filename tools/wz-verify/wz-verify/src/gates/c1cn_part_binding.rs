// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `c1cn-part-binding`: Layer C1cn is split into a census half and a builds half in one hosted
//! workflow, and both halves run, the builds in exactly one job.
//!
//! The gate the pre-push hook and Layer C0 of `scripts/run-ci.sh` run, as `scripts/wz-verify.sh
//! c1cn_part_binding`. It is the port of the script of the same name, whose output it gave byte for
//! byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Layer C1cn is split into a census half and a builds half (`WZ_C1CN_PART`), and the workflow must
//! run both. Every job that runs `--layer C1cn` sets `WZ_C1CN_PART` to `census` or `builds`;
//! exactly one job sets `builds`; at least one sets `census`, and a census job names its shard
//! (`WZ_CENSUS_SHARD`) and the shard count (`WZ_CENSUS_SHARDS`). Dropping the builds job would stop
//! the feature builds while every job stays green, and running it twice pays for nothing.
//!
//! # Differences from the script
//!
//! 1. A workflow, `jobs` or `env` value that is no mapping, which the script fails on with a
//!    traceback (`.get` or `.items` of a list), reads here as an empty mapping.
//! 2. A failing selftest assertion prints the traceback's last line, `AssertionError` and its
//!    message, on stderr with exit 1, where the script prints the whole traceback.
//! 3. A workflow the corpus does not hold, or that does not parse, ends the check with one line on
//!    stderr and exit 1, where the script ends with a traceback.

use wz_corpus::yaml::{self, Y};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Report, HOSTED_WORKFLOWS};
use crate::text::{py_str, py_tuple};

pub const LAYER: &str = "--layer C1cn";
pub const PARTS: [&str; 2] = ["census", "builds"];

/// The entries of a mapping; none for any other value (difference 1).
fn items(value: Option<&Y>) -> &[(Y, Y)] {
    match value {
        Some(Y::Map(items)) => items,
        _ => &[],
    }
}

/// Whether one of a job's steps runs the layer.
fn runs_layer(job: &Y) -> bool {
    let steps: &[Y] = match job.get("steps") {
        Some(Y::List(steps)) => steps,
        _ => &[],
    };
    steps.iter().any(|step| {
        matches!(step, Y::Map(_))
            && step
                .get("run")
                .map_or(String::new(), Y::py_str)
                .contains(LAYER)
    })
}

/// Whether a mapping's entries hold the str key `key`.
fn has(entries: &[(Y, Y)], key: &str) -> bool {
    entries
        .iter()
        .any(|(k, _)| matches!(k, Y::Str(s) if s == key))
}

/// The value of the str key `key` among a mapping's entries.
fn lookup<'y>(entries: &'y [(Y, Y)], key: &str) -> Option<&'y Y> {
    entries
        .iter()
        .find(|(k, _)| matches!(k, Y::Str(s) if s == key))
        .map(|(_, v)| v)
}

/// The jobs of a workflow that run the layer, each with its `env` entries.
fn layer_jobs(workflow: &Y) -> Vec<(&Y, &[(Y, Y)])> {
    let jobs = workflow.get("jobs").filter(|jobs| jobs.truthy());
    items(jobs)
        .iter()
        .filter(|(_, job)| matches!(job, Y::Map(_)) && runs_layer(job))
        .map(|(name, job)| (name, items(job.get("env").filter(|env| env.truthy()))))
        .collect()
}

/// The one workflow (by path) whose jobs run the layer, and the findings when more than one does;
/// none with no finding when no workflow runs it.
pub fn workflow_of_layer<'w>(
    workflows: &'w [(&'w str, Y)],
) -> (Option<&'w (&'w str, Y)>, Vec<String>) {
    let running: Vec<&(&str, Y)> = workflows
        .iter()
        .filter(|(_, doc)| !layer_jobs(doc).is_empty())
        .collect();
    if running.len() > 1 {
        let paths: Vec<String> = running.iter().map(|(path, _)| path.to_string()).collect();
        return (
            None,
            vec![format!(
                "Layer C1cn runs in jobs of {} workflows {}; a join needs only jobs of its own \
                 workflow, so every half must be in one",
                running.len(),
                crate::text::py_str_list(&paths)
            )],
        );
    }
    (running.first().copied(), Vec::new())
}

/// The findings over one workflow (empty when it holds).
pub fn findings(workflow: &Y) -> Vec<String> {
    let mut out = Vec::new();
    let mut census: Vec<Y> = Vec::new();
    let mut builds: Vec<Y> = Vec::new();
    for (name, env) in layer_jobs(workflow) {
        let part = lookup(env, "WZ_C1CN_PART").map_or(String::new(), Y::py_str);
        let shown = name.py_str();
        if !PARTS.contains(&part.as_str()) {
            out.push(format!(
                "job `{shown}` runs Layer C1cn with WZ_C1CN_PART={}, which is none of {}",
                py_str(&part),
                py_tuple(&PARTS)
            ));
            continue;
        }
        if part == "builds" {
            builds.push(name.clone());
            continue;
        }
        census.push(name.clone());
        if !(has(env, "WZ_CENSUS_SHARD") && has(env, "WZ_CENSUS_SHARDS")) {
            out.push(format!(
                "census job `{shown}` does not name its shard and the shard count"
            ));
        }
    }
    if builds.len() != 1 {
        out.push(format!(
            "Layer C1cn's builds run in {} job(s) {}, not exactly one",
            builds.len(),
            Y::List(builds).py_str()
        ));
    }
    if census.is_empty() {
        out.push("no job runs the census half of Layer C1cn".to_string());
    }
    out
}

/// The check over a corpus.
fn run(corpus: &Corpus, cx_root: &std::path::Path) -> Report {
    let mut workflows: Vec<(&str, Y)> = Vec::new();
    for path in HOSTED_WORKFLOWS {
        let text = match corpus.text(path) {
            Ok(Some(text)) => text,
            Ok(None) => {
                let shown = cx_root.join(path).display().to_string();
                return Report::refused(format!(
                    "FileNotFoundError: [Errno 2] No such file or directory: {}",
                    py_str(&shown)
                ));
            }
            Err(e) => return Report::refused(format!("c1cn-part-binding: FAIL -- {e}")),
        };
        match yaml::safe_load(text) {
            Ok(doc) => workflows.push((
                path,
                if doc.truthy() {
                    doc
                } else {
                    Y::Map(Vec::new())
                },
            )),
            Err(e) => return Report::refused(format!("yaml.YAMLError: {e}")),
        }
    }
    let (chosen, mut problems) = workflow_of_layer(&workflows);
    let empty = Y::Map(vec![(s("jobs"), Y::Map(Vec::new()))]);
    let (path, workflow) = match chosen {
        Some((path, doc)) => (*path, doc),
        None => ("", &empty),
    };
    if problems.is_empty() {
        problems = findings(workflow);
    }
    let mut report = Report::default();
    if !problems.is_empty() {
        for problem in problems {
            report.err(format!("c1cn-part-binding: FAIL -- {problem}"));
        }
        report.code = 1;
        return report;
    }
    let census: Vec<Y> = layer_jobs(workflow)
        .into_iter()
        .filter(|(_, env)| lookup(env, "WZ_C1CN_PART") == Some(&Y::Str("census".to_string())))
        .map(|(name, _)| name.clone())
        .collect();
    report.out(format!(
        "c1cn-part-binding: OK -- census in {}, builds in one job, all of {path}",
        Y::List(census).py_str()
    ));
    report
}

fn s(text: &str) -> Y {
    Y::Str(text.to_string())
}

fn map(entries: Vec<(&str, Y)>) -> Y {
    Y::Map(entries.into_iter().map(|(k, v)| (s(k), v)).collect())
}

/// The selftest's job: an `env` with `part` (none: no part) and `extra`, and one step running the
/// layer.
fn job(part: Option<&str>, extra: &[(&str, &str)]) -> Y {
    let mut env: Vec<(&str, Y)> = part
        .map(|p| vec![("WZ_C1CN_PART", s(p))])
        .unwrap_or_default();
    env.extend(extra.iter().map(|(k, v)| (*k, s(v))));
    map(vec![
        ("env", map(env)),
        (
            "steps",
            Y::List(vec![map(vec![(
                "run",
                s(&format!("bash scripts/run-ci.sh {LAYER}")),
            )])]),
        ),
    ])
}

fn workflow(jobs: Vec<(&str, Y)>) -> Y {
    map(vec![("jobs", map(jobs))])
}

const SHARD: &[(&str, &str)] = &[("WZ_CENSUS_SHARD", "0"), ("WZ_CENSUS_SHARDS", "2")];

/// The selftest's first failing assertion, as the traceback's last line; none when all hold.
fn selftest_failure() -> Option<String> {
    let any = |w: &Y, needle: &str| findings(w).iter().any(|f| f.contains(needle));
    let good = workflow(vec![
        ("a", job(Some("census"), SHARD)),
        ("b", job(Some("builds"), &[])),
        ("c", map(vec![("steps", Y::List(Vec::new()))])),
    ]);
    let found = findings(&good);
    if !found.is_empty() {
        let shown: Vec<Y> = found.iter().map(|f| s(f)).collect();
        return Some(format!("AssertionError: {}", Y::List(shown).py_str()));
    }
    let checks: [(Y, &str); 6] = [
        (
            workflow(vec![("a", job(Some("census"), SHARD))]),
            "not exactly one",
        ),
        (
            workflow(vec![
                ("a", job(Some("census"), SHARD)),
                ("b", job(Some("builds"), &[])),
                ("c", job(Some("builds"), &[])),
            ]),
            "not exactly one",
        ),
        (
            workflow(vec![("b", job(Some("builds"), &[]))]),
            "census half",
        ),
        (
            workflow(vec![("a", job(None, &[])), ("b", job(Some("builds"), &[]))]),
            "none of",
        ),
        (workflow(vec![("a", job(Some("build"), &[]))]), "none of"),
        (
            workflow(vec![
                ("a", job(Some("census"), &[])),
                ("b", job(Some("builds"), &[])),
            ]),
            "shard",
        ),
    ];
    for (w, needle) in &checks {
        if !any(w, needle) {
            return Some("AssertionError".to_string());
        }
    }
    let other = workflow(vec![
        ("a", job(Some("census"), SHARD)),
        ("b", job(Some("builds"), &[])),
        (
            "c",
            map(vec![(
                "steps",
                Y::List(vec![map(vec![("run", s("true"))])]),
            )]),
        ),
    ]);
    if !findings(&other).is_empty() {
        return Some("AssertionError".to_string());
    }
    let idle = workflow(vec![(
        "c",
        map(vec![(
            "steps",
            Y::List(vec![map(vec![("run", s("true"))])]),
        )]),
    )]);
    let runs = workflow(vec![("a", job(Some("census"), SHARD))]);
    let builds = workflow(vec![("b", job(Some("builds"), &[]))]);
    let pair = [("p.yml", idle.clone()), ("n.yml", good)];
    let (chosen, found) = workflow_of_layer(&pair);
    if chosen.map(|(path, _)| *path) != Some("n.yml") || !found.is_empty() {
        return Some("AssertionError".to_string());
    }
    let alone = [("p.yml", idle)];
    let (chosen, found) = workflow_of_layer(&alone);
    if chosen.is_some() || !found.is_empty() {
        return Some("AssertionError".to_string());
    }
    let split = [("p.yml", runs), ("n.yml", builds)];
    let (chosen, found) = workflow_of_layer(&split);
    if chosen.is_some() || !found.iter().any(|f| f.contains("2 workflows")) {
        return Some(format!("AssertionError: {found:?}"));
    }
    None
}

/// The gate.
pub struct C1cnPartBinding;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &C1cnPartBinding;

impl Gate for C1cnPartBinding {
    fn python(&self) -> &'static str {
        "scripts/lib/c1cn_part_binding.py"
    }

    fn wired(&self) -> bool {
        true
    }

    /// The script takes no argument but `--selftest`.
    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, cx.root()),
            Err(e) => Report::refused(format!("c1cn-part-binding: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        match selftest_failure() {
            Some(message) => Report::refused(message),
            None => {
                let mut report = Report::default();
                report.out("c1cn-part-binding selftest: OK");
                report
            }
        }
    }

    /// Exactly `--selftest` runs the selftest; any other argv, the check.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => self.selftest(cx),
            _ => self.check(cx),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{findings, job, map, run, s, selftest_failure, workflow, Y};
    use std::path::Path;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "c1cn_part_binding");
    }

    #[test]
    fn c1cn_part_binding_selftest_holds() {
        assert_eq!(selftest_failure(), None);
    }

    #[test]
    fn c1cn_part_binding_names_each_finding() {
        let w = workflow(vec![
            ("a", job(None, &[])),
            ("b", job(Some("census"), &[])),
            ("c", job(Some("builds"), &[])),
            ("d", job(Some("builds"), &[])),
        ]);
        assert_eq!(
            findings(&w),
            [
                "job `a` runs Layer C1cn with WZ_C1CN_PART='', which is none of ('census', 'builds')",
                "census job `b` does not name its shard and the shard count",
                "Layer C1cn's builds run in 2 job(s) ['c', 'd'], not exactly one",
            ]
        );
        assert_eq!(
            findings(&map(vec![("jobs", s("not a mapping"))])),
            [
                "Layer C1cn's builds run in 0 job(s) [], not exactly one",
                "no job runs the census half of Layer C1cn",
            ]
        );
        let null_part = workflow(vec![(
            "a",
            map(vec![
                ("env", map(vec![("WZ_C1CN_PART", Y::Null)])),
                (
                    "steps",
                    Y::List(vec![map(vec![("run", s("run --layer C1cn"))])]),
                ),
            ]),
        )]);
        assert!(findings(&null_part)[0].contains("WZ_C1CN_PART='None'"));
    }

    #[test]
    fn c1cn_part_binding_reads_the_workflow() {
        let ci = "jobs:\n  census-0:\n    env:\n      WZ_C1CN_PART: census\n      WZ_CENSUS_SHARD: 0\n      WZ_CENSUS_SHARDS: 2\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n  builds:\n    env: {WZ_C1CN_PART: builds}\n    steps:\n      - uses: x\n      - run: bash scripts/run-ci.sh --layer C1cn\n  other:\n    steps:\n      - run: true\n";
        let hosted = |nightly: &'static str| {
            Corpus::in_memory(vec![
                (".github/workflows/ci.yml", "jobs: {}\n"),
                (".github/workflows/nightly.yml", nightly),
                (".github/workflows/mutation.yml", "jobs: {}\n"),
            ])
        };
        let report = run(&hosted(ci), Path::new("/r"));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "c1cn-part-binding: OK -- census in ['census-0'], builds in one job, all of \
             .github/workflows/nightly.yml\n"
        );
        let report = run(&hosted("jobs: {}\n"), Path::new("/r"));
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "c1cn-part-binding: FAIL -- Layer C1cn's builds run in 0 job(s) [], not exactly one\nc1cn-part-binding: FAIL -- no job runs the census half of Layer C1cn\n"
        );
        let report = run(&Corpus::in_memory(vec![("a.yml", "")]), Path::new("/r"));
        assert_eq!(
            report.stderr,
            "FileNotFoundError: [Errno 2] No such file or directory: '/r/.github/workflows/ci.yml'\n"
        );
    }
}
