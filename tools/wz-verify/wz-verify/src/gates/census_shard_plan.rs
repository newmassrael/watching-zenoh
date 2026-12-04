// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `census-shard-plan`: which census members a hosted Layer C1cn shard examines, which test legs
//! a Layer C1bnl shard runs and which cases a Layer C1cs shard builds, dealt by measured cost.
//!
//! `scripts/run-ci.sh` and `scripts/lib/nondefault-tests-gate.sh` run this gate as
//! `scripts/wz-verify.sh census_shard_plan`, in place of its script. The script stays for the
//! modules that import it (`capability_cost_gate`, `capacity_text_gate`, `inline_copies_gate`,
//! `nondefault_legs`, `size_ledger_gate`), until they are ported.
//!
//! The port of `scripts/lib/census_shard_plan.py`, whose docstring states why the split is by
//! cost and what the weights may decide. It computes a plan from a table and the member list on
//! stdin and runs nothing; with no argument it refuses, as the script does, so that is the gate's
//! check.
//!
//! Deliberate differences:
//!
//! 1. The default table and the three committed tables the selftest reads come from the corpus
//!    (README, case 12); Python reads the working tree. A table named by `--weights` is read from
//!    the filesystem, as Python reads it.
//! 2. A weight is digits ASCII `0` to `9`; Python's `str.isdigit` also takes other scripts'
//!    digits.
//! 3. A failed selftest assertion prints `AssertionError: <message>` on stderr and exits 1 where
//!    Python prints a traceback.

use std::collections::BTreeSet;

use wz_corpus::argparse::{Arg, Args, Cli};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Report};

use super::no_heap_ratchet_gate::{os_error, path_str};

const WEIGHTS: &str = "scripts/lib/c1cn_census_weights.tsv";
const LEG_WEIGHTS: &str = "scripts/lib/c1bnl_leg_weights.tsv";
const CASE_WEIGHTS: &str = "scripts/lib/c1cs_case_weights.tsv";

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--selftest"], "selftest"),
    Arg::value(&["--shards"], "shards").int(),
    Arg::value(&["--shard"], "shard").int(),
    Arg::value(&["--weights"], "weights"),
])
.description(
    "R4576 (no register item) -- which census members a hosted Layer C1cn shard examines,",
);

/// A weight table: crate -> seconds, in its order.
type Weights = Vec<(String, i128)>;

fn weight<'w>(weights: &'w Weights, name: &str) -> Option<&'w i128> {
    weights.iter().find(|(n, _)| n == name).map(|(_, w)| w)
}

/// The table, or the `ValueError`'s text.
fn read_weights(text: &str) -> Result<Weights, String> {
    let mut weights = Weights::new();
    for (number, raw) in py::splitlines(text).into_iter().enumerate() {
        let number = number + 1;
        let line = py::strip(raw.split('#').next().unwrap_or(""));
        if line.is_empty() {
            continue;
        }
        let fields = py::split_ws(line);
        let seconds = match fields.as_slice() {
            [_, seconds] if !seconds.is_empty() && seconds.bytes().all(|b| b.is_ascii_digit()) => {
                seconds.parse::<i128>().map_err(|e| e.to_string())?
            }
            _ => {
                return Err(format!(
                    "line {number}: {} is not '<crate> <seconds>'",
                    py::py_repr_str(raw)
                ))
            }
        };
        if weight(&weights, fields[0]).is_some() {
            return Err(format!("line {number}: {} has a second row", fields[0]));
        }
        weights.push((fields[0].to_string(), seconds));
    }
    Ok(weights)
}

/// `<crate> <tier>` lines.
fn read_members(text: &str) -> Vec<(String, String)> {
    py::splitlines(text)
        .into_iter()
        .filter_map(|raw| {
            let fields = py::split_ws(raw);
            let name = fields.first()?;
            Some((
                name.to_string(),
                fields.get(1).map_or(String::new(), |t| t.to_string()),
            ))
        })
        .collect()
}

/// `int(statistics.median(values))`.
fn median(values: &[i128]) -> i128 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    if n % 2 == 1 {
        sorted[n / 2]
    } else {
        let sum = sorted[n / 2 - 1] + sorted[n / 2];
        // int() of a float truncates toward zero.
        (sum as f64 / 2.0) as i128
    }
}

/// The members of each shard, dealt heaviest first to the least loaded shard.
fn plan(
    members: &[(String, String)],
    weights: &Weights,
    shards: usize,
    notes: &mut Vec<String>,
) -> Vec<Vec<String>> {
    let known: Vec<i128> = members
        .iter()
        .filter_map(|(n, _)| weight(weights, n).copied())
        .collect();
    let fallback = if known.is_empty() { 1 } else { median(&known) };
    let mut cost: Vec<(String, i128)> = Vec::new();
    for (name, tier) in members {
        let value = if tier == "excluded" {
            0
        } else if let Some(w) = weight(weights, name) {
            *w
        } else {
            notes.push(format!(
                "{name} has no weight; planned at the median, {fallback} s"
            ));
            fallback
        };
        match cost.iter_mut().find(|(n, _)| n == name) {
            Some(slot) => slot.1 = value,
            None => cost.push((name.clone(), value)),
        }
    }
    let names: BTreeSet<&str> = members.iter().map(|(n, _)| n.as_str()).collect();
    let stale: BTreeSet<&str> = weights
        .iter()
        .map(|(n, _)| n.as_str())
        .filter(|n| !names.contains(n))
        .collect();
    for name in stale {
        notes.push(format!(
            "{name} has a weight but is no member; the row is ignored"
        ));
    }
    let mut loads = vec![0i128; shards];
    let mut out: Vec<Vec<String>> = vec![Vec::new(); shards];
    cost.sort_by(|a, b| (-a.1, &a.0).cmp(&(-b.1, &b.0)));
    for (name, value) in cost {
        let Some(target) = (0..shards).min_by_key(|s| (loads[*s], *s)) else {
            break;
        };
        loads[target] += value;
        out[target].push(name);
    }
    out
}

/// A committed table's text from the corpus, or the `OSError` line.
fn committed(cx: &Context, corpus: &Corpus, rel: &str) -> Result<String, String> {
    let shown = format!("{}/{rel}", cx.root().display());
    let file = corpus.file(rel).ok_or_else(|| {
        format!(
            "[Errno 2] No such file or directory: {}",
            py::py_repr_str(&shown)
        )
    })?;
    let text = file.text().map_err(|e| e.to_string())?;
    Ok(py::universal_newlines(text))
}

macro_rules! ensure {
    ($cond:expr, $($why:tt)+) => {
        if !$cond {
            return Err(format!($($why)+));
        }
    };
}

fn fixture() -> (Vec<(String, String)>, Weights) {
    let members =
        read_members("a all-targets\nb all-targets\nc excluded\nd all-targets\ne all-targets\n");
    let weights =
        read_weights("# comment\na 100\nb 60\nd 50  # trailing\nz 7\n").unwrap_or_default();
    (members, weights)
}

fn sorted_flat(parts: &[Vec<String>]) -> Vec<String> {
    let mut flat: Vec<String> = parts.iter().flatten().cloned().collect();
    flat.sort();
    flat
}

/// The selftest's assertions over its fixtures, in its order.
fn fixture_assertions() -> Result<(), String> {
    let (members, weights) = fixture();
    let mut notes = Vec::new();
    let parts = plan(&members, &weights, 2, &mut notes);
    let flat = sorted_flat(&parts);
    ensure!(flat == ["a", "b", "c", "d", "e"], "{flat:?}");
    ensure!(parts == [vec!["a", "d"], vec!["b", "e", "c"]], "{parts:?}");
    ensure!(
        notes.iter().any(|n| n.starts_with("e has no weight")),
        "{notes:?}"
    );
    ensure!(
        notes.iter().any(|n| n.starts_with("z has a weight")),
        "{notes:?}"
    );
    let reversed: Vec<(String, String)> = members.iter().rev().cloned().collect();
    ensure!(
        plan(&reversed, &weights, 2, &mut Vec::new()) == parts,
        "the plan follows the member order"
    );
    let mut one = plan(&members, &weights, 1, &mut Vec::new()).remove(0);
    one.sort();
    ensure!(one == flat, "{one:?}");
    ensure!(
        sorted_flat(&plan(&members, &weights, 9, &mut Vec::new())) == flat,
        "nine shards"
    );
    for bad in ["a\n", "a x\n", "a 1\na 2\n"] {
        ensure!(
            read_weights(bad).is_err(),
            "accepted {}",
            py::py_repr_str(bad)
        );
    }
    Ok(())
}

fn selftest(cx: &Context) -> Report {
    let committed_tables = || -> Result<(), String> {
        let corpus = cx.corpus().map_err(|e| e.to_string())?;
        for rel in [WEIGHTS, LEG_WEIGHTS, CASE_WEIGHTS] {
            read_weights(&committed(cx, corpus, rel)?)?;
        }
        Ok(())
    };
    let mut report = Report::default();
    if let Err(message) = fixture_assertions() {
        report.err(format!("AssertionError: {message}"));
        report.code = 1;
        return report;
    }
    if let Err(message) = committed_tables() {
        report.err(message);
        report.code = 1;
        return report;
    }
    report.out("census-shard-plan selftest: OK");
    report
}

fn run(cx: &Context, args: &Args) -> Report {
    let mut report = Report::default();
    let (shards, shard) = match (args.int("shards"), args.int("shard")) {
        (Some(n), Some(k)) if 0 <= k && k < n => (n as usize, k as usize),
        _ => {
            report.err("census-shard-plan: FAIL -- give --shards N and --shard K with 0 <= K < N");
            report.code = 2;
            return report;
        }
    };
    let (shown, text) = match args.value("weights") {
        Some(path) => {
            let shown = path_str(path);
            let text = std::fs::read(path)
                .map_err(|e| os_error(&e, &shown))
                .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()))
                .map(|t| py::universal_newlines(&t));
            (shown, text)
        }
        None => match cx.corpus() {
            Ok(corpus) => (
                format!("{}/{WEIGHTS}", cx.root().display()),
                committed(cx, corpus, WEIGHTS),
            ),
            Err(e) => return Report::refused(e.to_string()),
        },
    };
    let weights = match text.and_then(|t| read_weights(&t)) {
        Ok(weights) => weights,
        Err(err) => {
            report.err(format!("census-shard-plan: FAIL -- {shown}: {err}"));
            report.code = 2;
            return report;
        }
    };
    let mut input = Vec::new();
    let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut input);
    let members = read_members(&py::universal_newlines(&py::decode_replace(&input)));
    if members.is_empty() {
        report.err("census-shard-plan: FAIL -- no members on stdin");
        report.code = 2;
        return report;
    }
    let mut notes = Vec::new();
    let parts = plan(&members, &weights, shards, &mut notes);
    for note in notes {
        report.err(format!("census-shard-plan: {note}"));
    }
    for name in &parts[shard] {
        report.out(name);
    }
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &CensusShardPlan;

/// The gate.
pub struct CensusShardPlan;

impl Gate for CensusShardPlan {
    fn python(&self) -> &'static str {
        "scripts/lib/census_shard_plan.py"
    }

    fn wired(&self) -> bool {
        true
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &[])
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest(cx)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            selftest(cx)
        } else {
            run(cx, &args)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "census_shard_plan");
    }

    #[test]
    fn census_shard_plan_deals_heaviest_first_to_the_least_loaded() {
        assert_eq!(fixture_assertions(), Ok(()));
    }

    #[test]
    fn census_shard_plan_takes_the_median_as_statistics_does() {
        assert_eq!(median(&[100, 60, 50]), 60);
        assert_eq!(median(&[1, 2]), 1);
        assert_eq!(median(&[3, 4, 5, 8]), 4);
    }

    #[test]
    fn census_shard_plan_words_a_bad_table_as_python_does() {
        assert_eq!(
            read_weights("a x\n"),
            Err("line 1: 'a x' is not '<crate> <seconds>'".to_string())
        );
        assert_eq!(
            read_weights("a 1\na 2\n"),
            Err("line 2: a has a second row".to_string())
        );
    }

    #[test]
    fn census_shard_plan_refuses_a_shard_outside_the_count() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--shards", "2", "--shard", "2"]] {
            let argv: Vec<String> = argv.iter().map(|a| a.to_string()).collect();
            let report = CensusShardPlan.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "census-shard-plan: FAIL -- give --shards N and --shard K with 0 <= K < N\n"
            );
        }
        let report = CensusShardPlan.main(&cx, &["--shards".to_string(), "x".to_string()]);
        assert!(report
            .stderr
            .ends_with("error: argument --shards: invalid int value: 'x'\n"));
    }
}
