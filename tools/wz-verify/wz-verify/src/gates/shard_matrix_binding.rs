// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `shard-matrix-binding`: a sharded job's matrix lists exactly the shards its count names.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! shard_matrix_binding`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. The workflow is read with
//! `wz_corpus::yaml::safe_load`, PyYAML's reading.
//!
//! # The rule
//!
//! A sharded job's matrix lists exactly the shards its count names. For every job whose `env` holds
//! a `WZ_<X>_SHARDS`, it also holds `WZ_<X>_SHARD` set to `${{ matrix.shard }}`, its
//! `strategy.matrix.shard` is exactly `[0, 1, ..., N-1]` for the N it names, and the count is at
//! least 2; a `WZ_<X>_SHARD` with no count beside it is an incomplete pair. A matrix that loses an
//! entry would otherwise leave every job green and a shard run by nobody.
//!
//! A sharded job whose shards leave a part of the lane to a job of its own names that part in
//! `WZ_<X>_SHARDS_LEAVE` (words split on blanks), and exactly one job of the same workflow runs it,
//! with `WZ_<X>_PART` set to the part and no count of shards. A part the shards leave that no job
//! runs is rows no job runs, as a shard left out of the matrix is; the lane's own script refuses a
//! shard whose leave list does not name what its shards do not run, so the two together hold the
//! job that runs it. A `WZ_<X>_SHARDS_LEAVE` with no count beside it is an incomplete pair.
//!
//! # Differences from the script
//!
//! 1. The workflow is read from the corpus (README, case 12); Python reads the working tree.
//! 2. A workflow Python cannot walk (no `jobs` key, a non-string `env` key, a `strategy` that is
//!    no mapping, a file that is not there or not YAML) makes Python die with a traceback; the
//!    port reads the missing parts as empty and prints the error it met on stderr, exit 1.
//! 3. A count is digits ASCII `0` to `9`; Python's `str.isdigit` also takes other scripts' digits.
//! 4. A failed selftest assertion prints `AssertionError` on stderr and exits 1 where Python
//!    prints a traceback.
//! 5. The parts a sharded job leaves (`WZ_<X>_SHARDS_LEAVE`) are the port's alone; the script
//!    knew no such key.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{self, Y};

use crate::gate::{Context, Gate, Origin, Reads, Report, HOSTED_WORKFLOWS};
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        ".github/workflows/ci.yml",
        ".github/workflows/mutation.yml",
        ".github/workflows/nightly.yml",
    ],
    env: &[],
    outside: &[],
};

const MATRIX_REF: &str = "${{ matrix.shard }}";

static SHARDS: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(WZ_[A-Z0-9_]+)_SHARDS$", pyre::NONE));

static LEAVES: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(WZ_[A-Z0-9_]+)_SHARDS_LEAVE$", pyre::NONE));

static PART: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(WZ_[A-Z0-9_]+)_PART$", pyre::NONE));

/// `repr(value)`.
fn repr(value: Option<&Y>) -> String {
    match value {
        None => "None".to_string(),
        Some(Y::Str(s)) => py::py_repr_str(s),
        Some(other) => other.py_str(),
    }
}

/// `value or {}`'s `.get(key)`, a value that is no mapping read as an empty one.
fn get<'y>(value: Option<&'y Y>, key: &str) -> Option<&'y Y> {
    value.filter(|v| v.truthy()).and_then(|v| v.get(key))
}

fn map_items(value: Option<&Y>) -> &[(Y, Y)] {
    match value {
        Some(Y::Map(items)) => items,
        _ => &[],
    }
}

/// `listed == list(range(count))`, with Python's equality of ints, bools and floats.
fn is_range(listed: Option<&Y>, count: u64) -> bool {
    let Some(Y::List(items)) = listed else {
        return false;
    };
    items.len() as u64 == count
        && items.iter().enumerate().all(|(i, item)| match item {
            Y::Int(s) => s.parse::<i128>().ok() == Some(i as i128),
            Y::Bool(b) => i == usize::from(*b) && i < 2,
            Y::Float(s) => s.parse::<f64>().ok() == Some(i as f64),
            _ => false,
        })
}

fn range_repr(count: u64) -> String {
    let items: Vec<String> = (0..count).map(|i| i.to_string()).collect();
    format!("[{}]", items.join(", "))
}

/// The jobs of `workflow` that run a part of a lane: `(stem, part, job name, sharded)` for each
/// `WZ_<X>_PART` a job's env sets.
fn part_jobs(workflow: &Y) -> Vec<(String, String, String, bool)> {
    let mut out = Vec::new();
    for (name, job) in map_items(get(Some(workflow), "jobs")) {
        if !matches!(job, Y::Map(_)) {
            continue;
        }
        let env = map_items(get(Some(job), "env"));
        let sharded = env
            .iter()
            .any(|(k, _)| k.as_str().is_some_and(|k| SHARDS.match_(k).is_some()));
        for (key, value) in env {
            let Some(stem) = key.as_str().and_then(|k| PART.match_(k).map(|m| m.g(1))) else {
                continue;
            };
            out.push((stem.to_string(), value.py_str(), name.py_str(), sharded));
        }
    }
    out
}

fn findings(workflow: &Y) -> Vec<String> {
    let mut out = Vec::new();
    let parts = part_jobs(workflow);
    for (name, job) in map_items(get(Some(workflow), "jobs")) {
        if !matches!(job, Y::Map(_)) {
            continue;
        }
        let name = name.py_str();
        let env = get(Some(job), "env");
        let keys: Vec<&str> = map_items(env)
            .iter()
            .filter_map(|(k, _)| k.as_str())
            .collect();
        let counted: BTreeSet<&str> = keys
            .iter()
            .filter_map(|k| SHARDS.match_(k).map(|m| m.g(1)))
            .collect();
        let singles: BTreeSet<&str> = keys
            .iter()
            .filter(|k| k.ends_with("_SHARD") && **k != "WZ_SHARD")
            .map(|k| &k[..k.len() - "_SHARD".len()])
            .collect();
        for stem in singles.difference(&counted) {
            out.push(format!(
                "job `{name}` sets {stem}_SHARD with no {stem}_SHARDS beside it"
            ));
        }
        let leaving: BTreeSet<&str> = keys
            .iter()
            .filter_map(|k| LEAVES.match_(k).map(|m| m.g(1)))
            .collect();
        for stem in leaving.difference(&counted) {
            out.push(format!(
                "job `{name}` sets {stem}_SHARDS_LEAVE with no {stem}_SHARDS beside it"
            ));
        }
        for stem in leaving.intersection(&counted) {
            let left = get(env, &format!("{stem}_SHARDS_LEAVE")).map_or(String::new(), Y::py_str);
            for part in left.split_whitespace() {
                let runners: Vec<&(String, String, String, bool)> = parts
                    .iter()
                    .filter(|(of, named, _, _)| of == stem && named == part)
                    .collect();
                match runners.as_slice() {
                    [] => out.push(format!(
                        "job `{name}`: its shards leave the part `{part}` ({stem}_SHARDS_LEAVE), \
                         and no job sets {stem}_PART to it, so the rows of that part run in no job"
                    )),
                    [(_, _, runner, true)] => out.push(format!(
                        "job `{name}`: the part `{part}` its shards leave is run by `{runner}`, \
                         which is sharded itself, so its shards each run the part"
                    )),
                    [_] => {}
                    _ => out.push(format!(
                        "job `{name}`: the part `{part}` its shards leave is run by {} jobs ({}), \
                         not one",
                        runners.len(),
                        runners
                            .iter()
                            .map(|(_, _, runner, _)| format!("`{runner}`"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )),
                }
            }
        }
        for stem in &counted {
            let count_text =
                get(env, &format!("{stem}_SHARDS")).map_or("None".to_string(), Y::py_str);
            let count = (!count_text.is_empty() && count_text.bytes().all(|b| b.is_ascii_digit()))
                .then(|| count_text.parse::<u64>().ok())
                .flatten()
                .filter(|n| *n >= 2);
            let Some(count) = count else {
                out.push(format!(
                    "job `{name}`: {stem}_SHARDS={} is not a count of 2 or more",
                    py::py_repr_str(&count_text)
                ));
                continue;
            };
            let which = get(env, &format!("{stem}_SHARD")).map_or(String::new(), Y::py_str);
            if which != MATRIX_REF {
                out.push(format!(
                    "job `{name}`: {stem}_SHARD={}, not {}, so the shard a job runs is not the one \
                     its matrix entry names",
                    py::py_repr_str(&which),
                    py::py_repr_str(MATRIX_REF)
                ));
            }
            let listed = get(get(get(Some(job), "strategy"), "matrix"), "shard");
            if !is_range(listed, count) {
                out.push(format!(
                    "job `{name}`: {stem}_SHARDS={count} but its matrix lists {}, not {}; the \
                     shards left out run in no job",
                    repr(listed),
                    range_repr(count)
                ));
            }
        }
    }
    out
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    // Each hosted workflow by its file name, in `HOSTED_WORKFLOWS`' order.
    let mut workflows: Vec<(&str, Y)> = Vec::new();
    for rel in HOSTED_WORKFLOWS {
        let text = match corpus.file(rel).map(|f| f.text()) {
            Some(Ok(text)) => py::universal_newlines(text),
            Some(Err(e)) => return Report::refused(e.to_string()),
            None => {
                return Report::refused(format!(
                    "FileNotFoundError: [Errno 2] No such file or directory: {}",
                    py::py_repr_str(&format!("{}/{rel}", cx.root().display()))
                ))
            }
        };
        let workflow = match yaml::safe_load(&text) {
            Ok(workflow) => workflow,
            Err(e) => return Report::refused(e),
        };
        workflows.push((rel.rsplit('/').next().unwrap_or(rel), workflow));
    }
    let problems: Vec<String> = workflows
        .iter()
        .flat_map(|(base, workflow)| {
            findings(workflow)
                .into_iter()
                .map(move |problem| format!("{base}: {problem}"))
        })
        .collect();
    let mut report = Report::default();
    for problem in &problems {
        report.err(format!("shard-matrix-binding: FAIL -- {problem}"));
    }
    if !problems.is_empty() {
        report.code = 1;
        return report;
    }
    let mut sharded: Vec<String> = workflows
        .iter()
        .flat_map(|(base, workflow)| {
            map_items(get(Some(workflow), "jobs"))
                .iter()
                .filter(|(_, job)| {
                    matches!(job, Y::Map(_))
                        && map_items(get(Some(job), "env"))
                            .iter()
                            .any(|(k, _)| k.as_str().is_some_and(|k| SHARDS.match_(k).is_some()))
                })
                .map(move |(name, _)| format!("{base}:{}", name.py_str()))
        })
        .collect();
    sharded.sort();
    if sharded.is_empty() {
        report.err("shard-matrix-binding: FAIL -- no job is sharded, so this gate reads nothing");
        report.code = 1;
        return report;
    }
    report.out(format!(
        "shard-matrix-binding: OK -- {} sharded job(s): {}",
        sharded.len(),
        py_str_list(&sharded)
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

fn s(text: &str) -> Y {
    Y::Str(text.to_string())
}

fn map(items: Vec<(&str, Y)>) -> Y {
    Y::Map(items.into_iter().map(|(k, v)| (s(k), v)).collect())
}

fn job(count: &str, which: Option<&str>, shards: &[i64], stem: &str) -> Y {
    let mut env = vec![(format!("{stem}_SHARDS"), s(count))];
    if let Some(which) = which {
        env.push((format!("{stem}_SHARD"), s(which)));
    }
    let env = Y::Map(env.into_iter().map(|(k, v)| (Y::Str(k), v)).collect());
    let listed = Y::List(shards.iter().map(|i| Y::Int(i.to_string())).collect());
    map(vec![
        ("env", env),
        (
            "strategy",
            map(vec![("matrix", map(vec![("shard", listed)]))]),
        ),
    ])
}

fn jobs(items: Vec<(&str, Y)>) -> Y {
    map(vec![("jobs", map(items))])
}

/// `job` with `key` set to `value` in its env, made if it has none.
fn with_env(mut job: Y, key: &str, value: &str) -> Y {
    if let Y::Map(items) = &mut job {
        if !items.iter().any(|(k, _)| k.as_str() == Some("env")) {
            items.push((s("env"), Y::Map(Vec::new())));
        }
        for (k, v) in items.iter_mut() {
            if let (Some("env"), Y::Map(env)) = (k.as_str(), v) {
                env.push((s(key), s(value)));
            }
        }
    }
    job
}

/// A sharded job of `WZ_A` that leaves `leave`, and the jobs of `WZ_A_PART` given.
fn leaving(leave: &str, part_jobs: &[(&'static str, Y)]) -> Y {
    let mut items = vec![(
        "shards",
        with_env(
            job("2", Some(MATRIX_REF), &[0, 1], "WZ_A"),
            "WZ_A_SHARDS_LEAVE",
            leave,
        ),
    )];
    items.extend(part_jobs.iter().cloned());
    jobs(items)
}

fn part_job(part: &str) -> Y {
    with_env(map(vec![]), "WZ_A_PART", part)
}

macro_rules! ensure {
    ($cond:expr) => {
        if !$cond {
            return Err(stringify!($cond).to_string());
        }
    };
}

fn selftest_assertions() -> Result<(), String> {
    let r = Some(MATRIX_REF);
    let any = |w: Y, needle: &str| findings(&w).iter().any(|f| f.contains(needle));
    ensure!(findings(&jobs(vec![
        ("a", job("2", r, &[0, 1], "WZ_A")),
        ("b", map(vec![("steps", Y::List(vec![]))]))
    ]))
    .is_empty());
    ensure!(findings(&jobs(vec![("a", job("4", r, &[0, 1, 2, 3], "WZ_A"))])).is_empty());
    ensure!(any(
        jobs(vec![("a", job("4", r, &[0, 1, 2], "WZ_A"))]),
        "run in no job"
    ));
    ensure!(any(
        jobs(vec![("a", job("2", r, &[0, 1, 2], "WZ_A"))]),
        "run in no job"
    ));
    ensure!(any(
        jobs(vec![("a", job("2", r, &[0, 0], "WZ_A"))]),
        "run in no job"
    ));
    ensure!(any(
        jobs(vec![("a", job("2", r, &[1, 2], "WZ_A"))]),
        "run in no job"
    ));
    ensure!(any(
        jobs(vec![("a", job("2", Some("0"), &[0, 1], "WZ_A"))]),
        "not '${{ matrix.shard }}'"
    ));
    ensure!(any(
        jobs(vec![(
            "a",
            map(vec![("env", map(vec![("WZ_A_SHARD", s(MATRIX_REF))]))])
        )]),
        "no WZ_A_SHARDS"
    ));
    ensure!(any(
        jobs(vec![("a", job("1", r, &[0], "WZ_A"))]),
        "count of 2 or more"
    ));
    ensure!(any(
        jobs(vec![("a", job("two", r, &[0, 1], "WZ_A"))]),
        "count of 2 or more"
    ));
    ensure!(findings(&leaving("examples", &[("ex", part_job("examples"))])).is_empty());
    ensure!(findings(&leaving(
        "examples docs",
        &[("ex", part_job("examples")), ("docs", part_job("docs"))]
    ))
    .is_empty());
    ensure!(any(leaving("examples", &[]), "no job sets WZ_A_PART"));
    ensure!(any(
        leaving("examples", &[("ex", part_job("other"))]),
        "no job sets WZ_A_PART"
    ));
    ensure!(any(
        leaving(
            "examples",
            &[("ex", part_job("examples")), ("ex2", part_job("examples"))]
        ),
        "not one"
    ));
    ensure!(any(
        leaving(
            "examples",
            &[(
                "ex",
                with_env(job("2", r, &[0, 1], "WZ_A"), "WZ_A_PART", "examples")
            )]
        ),
        "sharded itself"
    ));
    ensure!(any(
        jobs(vec![
            ("a", part_job("x")),
            ("b", with_env(map(vec![]), "WZ_A_SHARDS_LEAVE", "x"))
        ]),
        "no WZ_A_SHARDS beside it"
    ));
    Ok(())
}

fn selftest() -> Report {
    let mut report = Report::default();
    match selftest_assertions() {
        Ok(()) => report.out("shard-matrix-binding selftest: OK"),
        Err(message) => {
            report.err(format!("AssertionError: {message}"));
            report.code = 1;
        }
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ShardMatrixBinding;

/// The gate.
pub struct ShardMatrixBinding;

impl Gate for ShardMatrixBinding {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify shard_matrix_binding")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            selftest()
        } else {
            check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "shard_matrix_binding");
    }

    #[test]
    fn shard_matrix_binding_selftest_holds_each_assertion() {
        assert_eq!(selftest_assertions(), Ok(()));
    }

    #[test]
    fn shard_matrix_binding_words_a_short_matrix_as_python_does() {
        let found = findings(&jobs(vec![(
            "a",
            job("3", Some(MATRIX_REF), &[0, 1], "WZ_A"),
        )]));
        assert_eq!(
            found,
            ["job `a`: WZ_A_SHARDS=3 but its matrix lists [0, 1], not [0, 1, 2]; the shards left out run in no job"]
        );
    }

    /// Turned red by a gate that reads no leave list, or that reads a part job of another stem.
    #[test]
    fn shard_matrix_binding_words_a_part_its_shards_leave_to_no_job() {
        assert_eq!(
            findings(&leaving("examples", &[])),
            ["job `shards`: its shards leave the part `examples` (WZ_A_SHARDS_LEAVE), and no job \
              sets WZ_A_PART to it, so the rows of that part run in no job"]
        );
        let other_stem = jobs(vec![
            (
                "shards",
                with_env(
                    job("2", Some(MATRIX_REF), &[0, 1], "WZ_A"),
                    "WZ_A_SHARDS_LEAVE",
                    "examples",
                ),
            ),
            ("ex", with_env(map(vec![]), "WZ_B_PART", "examples")),
        ]);
        assert_eq!(findings(&other_stem).len(), 1);
    }

    #[test]
    fn shard_matrix_binding_reads_a_bool_list_as_python_compares_it() {
        let listed = Y::List(vec![Y::Bool(false), Y::Bool(true)]);
        assert!(is_range(Some(&listed), 2));
        assert!(!is_range(None, 2));
    }
}
