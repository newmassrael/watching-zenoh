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
//! # Differences from the script
//!
//! 1. The workflow is read from the corpus (README, case 12); Python reads the working tree.
//! 2. A workflow Python cannot walk (no `jobs` key, a non-string `env` key, a `strategy` that is
//!    no mapping, a file that is not there or not YAML) makes Python die with a traceback; the
//!    port reads the missing parts as empty and prints the error it met on stderr, exit 1.
//! 3. A count is digits ASCII `0` to `9`; Python's `str.isdigit` also takes other scripts' digits.
//! 4. A failed selftest assertion prints `AssertionError` on stderr and exits 1 where Python
//!    prints a traceback.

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

fn findings(workflow: &Y) -> Vec<String> {
    let mut out = Vec::new();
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

    #[test]
    fn shard_matrix_binding_reads_a_bool_list_as_python_compares_it() {
        let listed = Y::List(vec![Y::Bool(false), Y::Bool(true)]);
        assert!(is_range(Some(&listed), 2));
        assert!(!is_range(None, 2));
    }
}
