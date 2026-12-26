// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `c1cn-part-binding`: Layer C1cn is split into a census half and a builds half in one hosted
//! workflow, and both halves run, the builds in exactly one job.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh c1cn_part_binding`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Layer C1cn is split into a census half and a builds half (`WZ_C1CN_PART`), and the workflow must
//! run both. Every job that runs `--layer C1cn` sets `WZ_C1CN_PART` to `census`, `builds` or
//! `join`; exactly one job sets `builds`; at least one sets `census`, and a census job names its
//! shard (`WZ_CENSUS_SHARD`) and the shard count (`WZ_CENSUS_SHARDS`). Dropping the builds job
//! would stop the feature builds while every job stays green, and running it twice pays for
//! nothing.
//!
//! A census lists what each crate holds and judges no leg: a leg is built once, by the job that
//! runs it (`--layer C1bnl`), and the verdict is the join's (`WZ_C1CN_PART=join`,
//! `nondefault-tests-census.sh --census-join`), which reads every census shard's units and the
//! names every leg listed. So, when a census job has more than one
//! shard, it names where its units go (`WZ_CENSUS_OUT`) and hands that directory on with
//! `actions/upload-artifact` under `if: always()`, so a shard that failed still hands on what it
//! listed; and exactly one job sets `join`, `needs` every census job, runs under `if: always()`,
//! names its directory (`WZ_CENSUS_JOIN_DIR`) and fills it with `actions/download-artifact`, whose
//! `pattern` takes every name the census jobs upload. The same holds of each job that runs the
//! legs, of which there is one at least: it names `WZ_LEGS_NAMES_DIR`, hands it on whatever its
//! verdict, the join `needs` it, and downloads it into `legs` under its directory. Without that a
//! night knows of no leg that runs a test, and its census is red on every crate. A join beside a
//! census that is not sharded is a finding: nothing hands it units.
//!
//! The jobs are read from every hosted workflow (`HOSTED_WORKFLOWS`), and the jobs that run the
//! layer must all be jobs of one of them: a join `needs` only jobs of its own workflow.
//!
//! # Differences from the script
//!
//! 1. A workflow, `jobs` or `env` value that is no mapping, which the script fails on with a
//!    traceback (`.get` or `.items` of a list), reads here as an empty mapping.
//! 2. A failing selftest assertion prints the traceback's last line, `AssertionError` and its
//!    message, on stderr with exit 1, where the script prints the whole traceback.
//! 3. A workflow the corpus does not hold, or that does not parse, ends the check with one line on
//!    stderr and exit 1, where the script ends with a traceback.
//! 4. `WZ_CENSUS_SHARDS` is read as a decimal integer, its surrounding white space taken off; a
//!    count Python's `int` reads in another spelling (an underscore between digits, another
//!    script's digits) reads here as no count, an unsharded census. A `needs` that is no string,
//!    list or mapping reads as none, where the script fails with a traceback.

use std::collections::BTreeSet;

use wz_corpus::yaml::{self, Y};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};
use crate::text::{py_str, py_str_list, py_tuple};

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

pub const LAYER: &str = "--layer C1cn";
/// The layer whose jobs run the legs, and list the names each one holds.
const LEGS_LAYER: &str = "--layer C1bnl";
pub const PARTS: [&str; 3] = ["census", "builds", "join"];

/// The entries of a mapping; none for any other value (difference 1).
fn items(value: Option<&Y>) -> &[(Y, Y)] {
    match value {
        Some(Y::Map(items)) => items,
        _ => &[],
    }
}

/// Whether one of a job's steps runs `layer`.
fn runs_layer(job: &Y, layer: &str) -> bool {
    let steps: &[Y] = match job.get("steps") {
        Some(Y::List(steps)) => steps,
        _ => &[],
    };
    steps.iter().any(|step| {
        matches!(step, Y::Map(_))
            && step
                .get("run")
                .map_or(String::new(), Y::py_str)
                .contains(layer)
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

/// A job that runs the layer: its name, the job and its `env` entries.
type LayerJob<'w> = (&'w Y, &'w Y, &'w [(Y, Y)]);

/// The jobs of a workflow that run Layer C1cn.
fn layer_jobs(workflow: &Y) -> Vec<LayerJob<'_>> {
    jobs_running(workflow, LAYER)
}

/// The jobs of a workflow that run `layer`.
fn jobs_running<'w>(workflow: &'w Y, layer: &str) -> Vec<LayerJob<'w>> {
    let jobs = workflow.get("jobs").filter(|jobs| jobs.truthy());
    items(jobs)
        .iter()
        .filter(|(_, job)| matches!(job, Y::Map(_)) && runs_layer(job, layer))
        .map(|(name, job)| (name, job, items(job.get("env").filter(|env| env.truthy()))))
        .collect()
}

/// `str(node.get(key, ""))` of a mapping; empty for any other value (difference 1).
fn text_at(node: Option<&Y>, key: &str) -> String {
    node.and_then(|n| n.get(key))
        .map_or(String::new(), Y::py_str)
}

/// The steps of a job that use `action`, at any version.
fn uses<'j>(job: &'j Y, action: &str) -> Vec<&'j Y> {
    let steps: &[Y] = match job.get("steps") {
        Some(Y::List(steps)) => steps,
        _ => &[],
    };
    steps
        .iter()
        .filter(|step| {
            matches!(step, Y::Map(_))
                && text_at(Some(*step), "uses").split('@').next() == Some(action)
        })
        .collect()
}

fn always(node: &Y) -> bool {
    text_at(Some(node), "if").contains("always()")
}

/// What a census job's `WZ_CENSUS_SHARDS` is when its count is its own rows, which the plan job
/// reads from the commit (`test_sets.py`, "The census's jobs").
const JOB_TOTAL: &str = "${{ strategy.job-total }}";

/// Whether a census job names more than one shard (difference 4). A count that is the job's own
/// rows is sharded whatever it comes to: its shards hand their units to the join.
fn sharded(job: &Y) -> bool {
    let count = job
        .get("env")
        .and_then(|env| env.get("WZ_CENSUS_SHARDS"))
        .map_or("1".to_string(), Y::py_str);
    count.trim() == JOB_TOTAL || count.trim().parse::<i64>().is_ok_and(|n| n > 1)
}

/// The steps of a job that use `action` on the directory `dir`, a trailing slash aside.
fn on_dir<'j>(job: &'j Y, action: &str, dir: &str) -> Vec<&'j Y> {
    uses(job, action)
        .into_iter()
        .filter(|step| {
            text_at(step.get("with"), "path").trim_end_matches('/') == dir.trim_end_matches('/')
        })
        .collect()
}

/// The names a job `needs` (difference 4).
fn needs(job: &Y) -> Vec<Y> {
    match job.get("needs").filter(|n| n.truthy()) {
        Some(one @ Y::Str(_)) => vec![one.clone()],
        Some(Y::List(names)) => names.clone(),
        Some(Y::Map(entries)) => entries.iter().map(|(k, _)| k.clone()).collect(),
        _ => Vec::new(),
    }
}

/// The findings over the join of a sharded census: where its shards hand their units and the jobs
/// of the legs their names, and the one job that waits for them and judges them.
fn join_findings(census: &[(&Y, &Y)], legs: &[(&Y, &Y)], joins: &[(&Y, &Y)]) -> Vec<String> {
    let mut out = Vec::new();
    let join_names = Y::List(joins.iter().map(|(name, _)| (*name).clone()).collect()).py_str();
    let shards: Vec<(&Y, &Y)> = census
        .iter()
        .copied()
        .filter(|(_, job)| sharded(job))
        .collect();
    if shards.is_empty() {
        if !joins.is_empty() {
            out.push(format!(
                "join job(s) {join_names} beside a census that is not sharded: it hands its units to \
                 no job, so the join would judge nothing"
            ));
        }
        return out;
    }
    let units = handed_on(
        &shards,
        "WZ_CENSUS_OUT",
        "sharded census job",
        "units",
        &mut out,
    );
    let names = handed_on(legs, "WZ_LEGS_NAMES_DIR", "legs job", "names", &mut out);
    if legs.is_empty() {
        out.push(format!(
            "no job runs `{LEGS_LAYER}`, so no leg's names reach the join and it knows of no leg \
             that runs a test"
        ));
    }
    let [(name, job)] = joins else {
        out.push(format!(
            "the sharded census is joined by {} job(s) {join_names}, not exactly one: no job judges \
             it, or two judge it twice",
            joins.len()
        ));
        return out;
    };
    let name = name.py_str();
    let waits = needs(job);
    for (of, handing, what) in [("census", &shards[..], "units"), ("legs", legs, "names")] {
        for (handing_job, _) in handing {
            if !waits.contains(*handing_job) {
                out.push(format!(
                    "join job `{name}` does not need {of} job `{}`, so it may judge before that \
                     job's {what} exist",
                    handing_job.py_str()
                ));
            }
        }
    }
    if !always(job) {
        out.push(format!(
            "join job `{name}` runs without `if: always()`: a failed shard would skip it, and the \
             units that did arrive would be judged by nobody"
        ));
    }
    let dir = text_at(job.get("env"), "WZ_CENSUS_JOIN_DIR");
    let dir = dir.trim_end_matches('/');
    taken(job, &name, dir, "its WZ_CENSUS_JOIN_DIR", &units, &mut out);
    if !names.is_empty() && !dir.is_empty() {
        let legs_dir = format!("{dir}/legs");
        taken(job, &name, &legs_dir, "the legs' names", &names, &mut out);
    }
    out
}

/// The prefixes of the names under which `jobs` upload the directory their `key` names, and in
/// `out` a finding for each that names none, uploads it nowhere, or only when it passed.
fn handed_on(
    jobs: &[(&Y, &Y)],
    key: &str,
    of: &str,
    what: &str,
    out: &mut Vec<String>,
) -> BTreeSet<String> {
    let mut prefixes = BTreeSet::new();
    for (name, job) in jobs {
        let name = name.py_str();
        let dir = text_at(job.get("env"), key);
        if dir.is_empty() {
            out.push(format!(
                "{of} `{name}` names no {key}, so its {what} go nowhere the join can read"
            ));
            continue;
        }
        let uploads = on_dir(job, "actions/upload-artifact", &dir);
        if uploads.is_empty() {
            out.push(format!(
                "{of} `{name}` does not upload its {key} ({dir}) with actions/upload-artifact"
            ));
            continue;
        }
        for step in uploads {
            if !always(step) {
                out.push(format!(
                    "{of} `{name}` uploads its {what} without `if: always()`, so a shard that \
                     failed hands the join nothing it listed"
                ));
            }
            let named = text_at(step.get("with"), "name");
            prefixes.insert(named.split("${{").next().unwrap_or("").to_string());
        }
    }
    prefixes
}

/// In `out`, a finding when join job `name` does not download into `dir` what was uploaded under
/// each of `prefixes`.
fn taken(
    job: &Y,
    name: &str,
    dir: &str,
    what: &str,
    prefixes: &BTreeSet<String>,
    out: &mut Vec<String>,
) {
    let downloads = on_dir(job, "actions/download-artifact", dir);
    if dir.is_empty() || downloads.is_empty() {
        out.push(format!(
            "join job `{name}` does not fill {what} ({}) with actions/download-artifact",
            py_str(dir)
        ));
        return;
    }
    let patterns: BTreeSet<String> = downloads
        .iter()
        .map(|step| text_at(step.get("with"), "pattern"))
        .collect();
    let listed: Vec<&String> = patterns.iter().collect();
    for prefix in prefixes {
        if !patterns.contains(&format!("{prefix}*")) {
            out.push(format!(
                "join job `{name}` downloads {}, which does not take the uploads named \
                 {prefix}<shard>",
                py_str_list(&listed)
            ));
        }
    }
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
    let mut census: Vec<(&Y, &Y)> = Vec::new();
    let mut builds: Vec<Y> = Vec::new();
    let mut joins: Vec<(&Y, &Y)> = Vec::new();
    for (name, job, env) in layer_jobs(workflow) {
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
        if part == "join" {
            joins.push((name, job));
            continue;
        }
        census.push((name, job));
        if !(has(env, "WZ_CENSUS_SHARD") && has(env, "WZ_CENSUS_SHARDS")) {
            out.push(format!(
                "census job `{shown}` does not name its shard and the shard count"
            ));
        }
    }
    let legs: Vec<(&Y, &Y)> = jobs_running(workflow, LEGS_LAYER)
        .into_iter()
        .map(|(name, job, _)| (name, job))
        .collect();
    out.extend(join_findings(&census, &legs, &joins));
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
    let part = |which: &str| -> String {
        let names: Vec<Y> = layer_jobs(workflow)
            .into_iter()
            .filter(|(_, _, env)| lookup(env, "WZ_C1CN_PART") == Some(&s(which)))
            .map(|(name, _, _)| name.clone())
            .collect();
        Y::List(names).py_str()
    };
    report.out(format!(
        "c1cn-part-binding: OK -- census in {}, joined in {}, builds in one job, all of {path}",
        part("census"),
        part("join")
    ));
    report
}

fn s(text: &str) -> Y {
    Y::Str(text.to_string())
}

fn map(entries: Vec<(&str, Y)>) -> Y {
    Y::Map(entries.into_iter().map(|(k, v)| (s(k), v)).collect())
}

fn run_step() -> Y {
    map(vec![("run", s(&format!("bash scripts/run-ci.sh {LAYER}")))])
}

/// The selftest's job: an `env` with `part` (none: no part) and `extra`, `steps` and then one
/// step running the layer, and the other `keys` of the job.
fn job_with(part: Option<&str>, extra: &[(&str, &str)], steps: Vec<Y>, keys: Vec<(&str, Y)>) -> Y {
    let mut env: Vec<(&str, Y)> = part
        .map(|p| vec![("WZ_C1CN_PART", s(p))])
        .unwrap_or_default();
    env.extend(extra.iter().map(|(k, v)| (*k, s(v))));
    let mut all = steps;
    all.push(run_step());
    let mut entries = vec![("env", map(env)), ("steps", Y::List(all))];
    entries.extend(keys);
    map(entries)
}

fn job(part: Option<&str>, extra: &[(&str, &str)]) -> Y {
    job_with(part, extra, Vec::new(), Vec::new())
}

/// A job with its steps replaced.
fn with_steps(job: Y, steps: Vec<Y>) -> Y {
    match job {
        Y::Map(entries) => Y::Map(
            entries
                .into_iter()
                .map(|(k, v)| match &k {
                    Y::Str(key) if key == "steps" => (k, Y::List(steps.clone())),
                    _ => (k, v),
                })
                .collect(),
        ),
        other => other,
    }
}

fn workflow(jobs: Vec<(&str, Y)>) -> Y {
    map(vec![("jobs", map(jobs))])
}

const SHARD: &[(&str, &str)] = &[("WZ_CENSUS_SHARD", "0"), ("WZ_CENSUS_SHARDS", "1")];
const SHARDED: &[(&str, &str)] = &[
    ("WZ_CENSUS_SHARD", "${{ matrix.shard }}"),
    ("WZ_CENSUS_SHARDS", "2"),
    ("WZ_CENSUS_OUT", "units"),
];
const JOIN_DIR: &[(&str, &str)] = &[("WZ_CENSUS_JOIN_DIR", "got")];

/// The step that uploads directory `what` under a shard's name, run `when`.
fn upload(what: &str, when: &str) -> Y {
    map(vec![
        ("uses", s("actions/upload-artifact@v4")),
        ("if", s(when)),
        (
            "with",
            map(vec![
                ("name", s(&format!("{what}-${{{{ matrix.shard }}}}"))),
                ("path", s(&format!("{what}/"))),
            ]),
        ),
    ])
}

/// A job that runs the legs, whose env names `dir` for their names, with `steps` after its run.
fn legs_job(dir: &str, steps: Vec<Y>) -> Y {
    let mut all = vec![map(vec![(
        "run",
        s(&format!("bash scripts/run-ci.sh {LEGS_LAYER}")),
    )])];
    all.extend(steps);
    map(vec![
        ("env", map(vec![("WZ_LEGS_NAMES_DIR", s(dir))])),
        ("steps", Y::List(all)),
    ])
}

/// A job of the legs that hands their names on under `if: always()`.
fn handing_legs() -> Y {
    legs_job("names", vec![upload("names", "always()")])
}

fn download(pattern: &str, dir: &str) -> Y {
    map(vec![
        ("uses", s("actions/download-artifact@v4")),
        (
            "with",
            map(vec![
                ("pattern", s(pattern)),
                ("path", s(dir)),
                ("merge-multiple", Y::Bool(true)),
            ]),
        ),
    ])
}

/// A sharded census job that hands its units on under `if: always()`.
fn handing_census() -> Y {
    with_steps(
        job(Some("census"), SHARDED),
        vec![run_step(), upload("units", "always()")],
    )
}

/// The two downloads that fill the join's directory: `units` by that pattern, and the names.
fn fills(units: &str) -> Vec<Y> {
    vec![download(units, "got"), download("names-*", "got/legs")]
}

/// The jobs whose artifacts the join reads.
fn both() -> Y {
    Y::List(vec![s("a"), s("l")])
}

/// A join job with `steps` before the layer's and the other `keys`.
fn join_job(steps: Vec<Y>, keys: Vec<(&str, Y)>) -> Y {
    job_with(Some("join"), JOIN_DIR, steps, keys)
}

/// The join that waits for census job `a` and legs job `l` under `if: always()` and fills its
/// directory.
fn waiting_join() -> Y {
    join_job(
        fills("units-*"),
        vec![("needs", both()), ("if", s("always()"))],
    )
}

/// A sharded census `a`, its builds `b`, the legs `l` and its join `j`, with `extra` jobs after
/// them.
fn joined(census: Y, join: Y, extra: Vec<(&str, Y)>) -> Y {
    joined_over(census, handing_legs(), join, extra)
}

/// [`joined`] with `legs` for the job of the legs.
fn joined_over(census: Y, legs: Y, join: Y, extra: Vec<(&str, Y)>) -> Y {
    let mut jobs = vec![
        ("a", census),
        ("b", job(Some("builds"), &[])),
        ("l", legs),
        ("j", join),
    ];
    jobs.extend(extra);
    workflow(jobs)
}

/// The join arms of the selftest: what each sharded workflow is held to, by a fragment of its
/// finding; the first that fails, as the traceback's last line.
fn join_failure() -> Option<String> {
    let beside = workflow(vec![
        ("a", job(Some("census"), SHARD)),
        ("b", job(Some("builds"), &[])),
        ("j", job(Some("join"), &[])),
    ]);
    let good = joined(handing_census(), waiting_join(), Vec::new());
    let found = findings(&good);
    if !found.is_empty() {
        return Some(format!("AssertionError: {found:?}"));
    }
    let no_join = workflow(vec![
        ("a", handing_census()),
        ("b", job(Some("builds"), &[])),
        ("l", handing_legs()),
    ]);
    let legless = workflow(vec![
        ("a", handing_census()),
        ("b", job(Some("builds"), &[])),
        ("j", waiting_join()),
    ]);
    let early = join_job(
        fills("units-*"),
        vec![("needs", s("l")), ("if", s("always()"))],
    );
    let skipped = join_job(fills("units-*"), vec![("needs", both())]);
    let empty = join_job(Vec::new(), vec![("needs", both()), ("if", s("always()"))]);
    let wrong = join_job(
        fills("other-*"),
        vec![("needs", both()), ("if", s("always()"))],
    );
    // The join of a night that ran the census alone: it waits for no leg, or takes no names.
    let before_legs = join_job(
        fills("units-*"),
        vec![("needs", s("a")), ("if", s("always()"))],
    );
    let nameless = join_job(
        vec![download("units-*", "got")],
        vec![("needs", both()), ("if", s("always()"))],
    );
    let other_names = join_job(
        vec![download("units-*", "got"), download("other-*", "got/legs")],
        vec![("needs", both()), ("if", s("always()"))],
    );
    let over = |legs: Y| joined_over(handing_census(), legs, waiting_join(), Vec::new());
    let nowhere = job(
        Some("census"),
        &[
            ("WZ_CENSUS_SHARD", "${{ matrix.shard }}"),
            ("WZ_CENSUS_SHARDS", "2"),
            ("WZ_CENSUS_OUT", ""),
        ],
    );
    let passed_only = with_steps(
        job(Some("census"), SHARDED),
        vec![run_step(), upload("units", "success()")],
    );
    let checks: [(Y, &str); 17] = [
        (legless, "no job runs `--layer C1bnl`"),
        (over(legs_job("", Vec::new())), "names no WZ_LEGS_NAMES_DIR"),
        (
            over(legs_job("names", Vec::new())),
            "does not upload its WZ_LEGS_NAMES_DIR",
        ),
        (
            over(legs_job("names", vec![upload("names", "success()")])),
            "uploads its names without",
        ),
        (
            joined(handing_census(), before_legs, Vec::new()),
            "does not need legs job",
        ),
        (
            joined(handing_census(), nameless, Vec::new()),
            "does not fill the legs' names",
        ),
        (
            joined(handing_census(), other_names, Vec::new()),
            "does not take the uploads named names-",
        ),
        (beside, "not sharded"),
        (no_join, "joined by 0 job(s)"),
        (
            joined(
                handing_census(),
                waiting_join(),
                vec![("k", waiting_join())],
            ),
            "joined by 2 job(s)",
        ),
        (
            joined(handing_census(), early, Vec::new()),
            "does not need census job",
        ),
        (
            joined(handing_census(), skipped, Vec::new()),
            "if: always()",
        ),
        (joined(handing_census(), empty, Vec::new()), "does not fill"),
        (joined(handing_census(), wrong, Vec::new()), "does not take"),
        (
            joined(nowhere, waiting_join(), Vec::new()),
            "names no WZ_CENSUS_OUT",
        ),
        (
            joined(job(Some("census"), SHARDED), waiting_join(), Vec::new()),
            "does not upload",
        ),
        (
            joined(passed_only, waiting_join(), Vec::new()),
            "without `if: always()`",
        ),
    ];
    for (w, needle) in &checks {
        let found = findings(w);
        if !found.iter().any(|f| f.contains(needle)) {
            return Some(format!("AssertionError: {found:?}"));
        }
    }
    None
}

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
    join_failure()
}

/// The gate.
pub struct C1cnPartBinding;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &C1cnPartBinding;

impl Gate for C1cnPartBinding {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify c1cn_part_binding")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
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

    /// `--selftest` runs the selftest, no argument or `--check` the check; anything else is
    /// refused with the usage.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => self.selftest(cx),
            [] => self.check(cx),
            [one] if one == "--check" => self.check(cx),
            _ => {
                let mut report =
                    Report::refused("usage: wz-verify c1cn_part_binding [--selftest | --check]");
                report.code = 2;
                report
            }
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
                "job `a` runs Layer C1cn with WZ_C1CN_PART='', which is none of ('census', 'builds', 'join')",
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
        let ci = "jobs:\n  census-0:\n    env:\n      WZ_C1CN_PART: census\n      WZ_CENSUS_SHARD: 0\n      WZ_CENSUS_SHARDS: 1\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n  builds:\n    env: {WZ_C1CN_PART: builds}\n    steps:\n      - uses: x\n      - run: bash scripts/run-ci.sh --layer C1cn\n  other:\n    steps:\n      - run: true\n";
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
            "c1cn-part-binding: OK -- census in ['census-0'], joined in [], builds in one job, \
             all of .github/workflows/nightly.yml\n"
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

    /// Turned red by reading a census whose count is its own rows as unsharded: its join would be
    /// refused as beside a census that hands it nothing, and a census with no join passed.
    #[test]
    fn c1cn_part_binding_reads_a_count_of_its_own_rows_as_sharded() {
        let ci = "jobs:\n  census:\n    env:\n      WZ_C1CN_PART: census\n      WZ_CENSUS_SHARD: ${{ matrix.shard }}\n      WZ_CENSUS_SHARDS: 2\n      WZ_CENSUS_OUT: units\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n      - uses: actions/upload-artifact@v4\n        if: always()\n        with:\n          name: units-${{ matrix.shard }}\n          path: units/\n  builds:\n    env: {WZ_C1CN_PART: builds}\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n  legs:\n    env:\n      WZ_LEGS_NAMES_DIR: names\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1bnl\n      - uses: actions/upload-artifact@v4\n        if: always()\n        with:\n          name: names-${{ matrix.shard }}\n          path: names/\n  join:\n    needs: [census, legs]\n    if: ${{ always() }}\n    env:\n      WZ_C1CN_PART: join\n      WZ_CENSUS_JOIN_DIR: got\n    steps:\n      - uses: actions/download-artifact@v4\n        with:\n          pattern: units-*\n          path: got\n      - uses: actions/download-artifact@v4\n        with:\n          pattern: names-*\n          path: got/legs\n      - run: bash scripts/run-ci.sh --layer C1cn\n".replace("WZ_CENSUS_SHARDS: 2", "WZ_CENSUS_SHARDS: ${{ strategy.job-total }}");
        let hosted = |text: &str| {
            Corpus::in_memory(vec![
                (".github/workflows/ci.yml", text),
                (".github/workflows/nightly.yml", "jobs: {}\n"),
                (".github/workflows/mutation.yml", "jobs: {}\n"),
            ])
        };
        let report = run(&hosted(&ci), Path::new("/r"));
        assert_eq!(report.code, 0, "{}", report.stderr);
        let unjoined = ci.replace("WZ_C1CN_PART: join", "WZ_C1CN_PART: census");
        let report = run(&hosted(&unjoined), Path::new("/r"));
        assert_eq!(report.code, 1, "{}", report.stdout);
        assert!(
            report.stderr.contains("joined by 0 job(s)"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn c1cn_part_binding_reads_a_sharded_census_and_its_join() {
        let ci = "jobs:\n  census:\n    env:\n      WZ_C1CN_PART: census\n      WZ_CENSUS_SHARD: ${{ matrix.shard }}\n      WZ_CENSUS_SHARDS: 2\n      WZ_CENSUS_OUT: units\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n      - uses: actions/upload-artifact@v4\n        if: always()\n        with:\n          name: units-${{ matrix.shard }}\n          path: units/\n  builds:\n    env: {WZ_C1CN_PART: builds}\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1cn\n  legs:\n    env:\n      WZ_LEGS_NAMES_DIR: names\n    steps:\n      - run: bash scripts/run-ci.sh --layer C1bnl\n      - uses: actions/upload-artifact@v4\n        if: always()\n        with:\n          name: names-${{ matrix.shard }}\n          path: names/\n  join:\n    needs: [census, legs]\n    if: ${{ always() }}\n    env:\n      WZ_C1CN_PART: join\n      WZ_CENSUS_JOIN_DIR: got\n    steps:\n      - uses: actions/download-artifact@v4\n        with:\n          pattern: units-*\n          path: got\n      - uses: actions/download-artifact@v4\n        with:\n          pattern: names-*\n          path: got/legs\n      - run: bash scripts/run-ci.sh --layer C1cn\n";
        let corpus = Corpus::in_memory(vec![
            (".github/workflows/ci.yml", ci),
            (".github/workflows/nightly.yml", "jobs: {}\n"),
            (".github/workflows/mutation.yml", "jobs: {}\n"),
        ]);
        let report = run(&corpus, Path::new("/r"));
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "c1cn-part-binding: OK -- census in ['census'], joined in ['join'], builds in one job, \
             all of .github/workflows/ci.yml\n"
        );
        let unjoined = ci.replace("WZ_C1CN_PART: join", "WZ_C1CN_PART: census");
        let corpus = Corpus::in_memory(vec![
            (".github/workflows/ci.yml", unjoined.as_str()),
            (".github/workflows/nightly.yml", "jobs: {}\n"),
            (".github/workflows/mutation.yml", "jobs: {}\n"),
        ]);
        let report = run(&corpus, Path::new("/r"));
        assert_eq!(report.code, 1);
        assert!(
            report.stderr.contains("joined by 0 job(s) []"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn c1cn_part_binding_refuses_an_unknown_argument() {
        let cx = crate::gate::Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = super::GATE.main(&cx, &["--rows".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "usage: wz-verify c1cn_part_binding [--selftest | --check]\n"
        );
    }
}
