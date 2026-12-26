// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `census-shard-plan`: which census members a hosted Layer C1cn shard examines, which test legs
//! a Layer C1bnl shard runs and which cases a Layer C1cs shard builds, dealt by measured cost.
//!
//! `scripts/run-ci.sh` and `scripts/lib/nondefault-tests-census.sh` run this gate as
//! `scripts/wz-verify.sh census_shard_plan`, in place of its script. The script stays for the
//! modules that import it (`capability_cost_gate`, `capacity_text_gate`, `inline_copies_gate`,
//! `no_panic_gate`, `nondefault_legs`, `size_ledger_gate`), until they are ported.
//!
//! The port of `scripts/lib/census_shard_plan.py`, whose docstring states why the split is by
//! cost and what the weights may decide. It computes a plan from a table and the member list on
//! stdin and runs nothing; with no argument it refuses, as the script does, so its check is its
//! selftest, the run `scripts/run-ci.sh` makes of it over the tree. With `--units` it deals the census's units (`<unit> <crate> <key>...` lines, as
//! `nondefault-tests-census.sh` lists them) in place of whole members: a unit weighs the sum of its
//! keys' rows, and a key with no row takes the largest row of its kind (a population, a leg) in
//! its crate, else in any crate, else its crate's row over the crate's number of keys.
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

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::argparse::{Arg, Args, Cli};
use wz_corpus::{py, Corpus};

#[cfg(test)]
use crate::gate::{lane_file, LaneRun};
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::text::py_str_list;

use super::no_heap_ratchet_gate::{os_error, path_str};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "scripts/lib/c1bnl_leg_weights.tsv",
        "scripts/lib/c1cn_census_weights.tsv",
        "scripts/lib/c1cs_case_weights.tsv",
    ],
    env: &[],
    outside: &[
        "the location of the tree",
        "the standard input",
        "the weights file --weights names",
    ],
};

const WEIGHTS: &str = "scripts/lib/c1cn_census_weights.tsv";
/// A weights file named on the command line, read from the disk.
const WEIGHTS_GIVEN: &str = "the weights file --weights names";
const LEG_WEIGHTS: &str = "scripts/lib/c1bnl_leg_weights.tsv";
const CASE_WEIGHTS: &str = "scripts/lib/c1cs_case_weights.tsv";

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--selftest"], "selftest"),
    Arg::value(&["--shards"], "shards").int(),
    Arg::value(&["--shard"], "shard").int(),
    Arg::value(&["--weights"], "weights"),
    Arg::flag(&["--units"], "units").help("stdin holds the census's units, not its members"),
    Arg::flag(&["--narrowed"], "narrowed")
        .help("the units are some members' only: no row is stale for lack of one"),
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
    deal(
        cost.into_iter()
            .map(|(name, value)| (name, value as f64))
            .collect(),
        shards,
    )
}

/// The items of each shard, heaviest first to the least loaded shard, ties by name; a load is a
/// float, as the script sums it.
fn deal(mut cost: Vec<(String, f64)>, shards: usize) -> Vec<Vec<String>> {
    let mut loads = vec![0.0f64; shards];
    let mut out: Vec<Vec<String>> = vec![Vec::new(); shards];
    cost.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    for (name, value) in cost {
        let Some(target) =
            (0..shards).min_by(|x, y| loads[*x].total_cmp(&loads[*y]).then(x.cmp(y)))
        else {
            break;
        };
        loads[target] += value;
        out[target].push(name);
    }
    out
}

/// A census unit: its name, its crate and its keys.
type Unit = (String, String, Vec<String>);

/// The suffix of the key a crate's population is weighed by.
const POPULATION: &str = ":population";

/// `<unit> <crate> <key>...` lines, or the `ValueError`'s text: a unit named twice, or a key in two
/// units or twice in one, would make the partition pay or list something twice.
fn read_units(text: &str) -> Result<Vec<Unit>, String> {
    let mut units: Vec<Unit> = Vec::new();
    let mut seen_units: BTreeSet<String> = BTreeSet::new();
    let mut seen_keys: BTreeSet<String> = BTreeSet::new();
    for (number, raw) in py::splitlines(text).into_iter().enumerate() {
        let number = number + 1;
        let fields = py::split_ws(raw);
        if fields.is_empty() {
            continue;
        }
        if fields.len() < 3 {
            return Err(format!(
                "line {number}: {} is not '<unit> <crate> <key>...'",
                py::py_repr_str(raw)
            ));
        }
        let (name, krate, keys) = (fields[0], fields[1], &fields[2..]);
        if seen_units.contains(name) {
            return Err(format!("line {number}: unit {name} is named twice"));
        }
        let mut twice: BTreeSet<&str> = keys
            .iter()
            .copied()
            .filter(|key| seen_keys.contains(*key))
            .collect();
        if twice.is_empty() {
            twice = keys
                .iter()
                .copied()
                .filter(|key| keys.iter().filter(|&&k| k == *key).count() > 1)
                .collect();
        }
        if !twice.is_empty() {
            let twice: Vec<&str> = twice.into_iter().collect();
            return Err(format!(
                "line {number}: key(s) {} belong to a unit already",
                py_str_list(&twice)
            ));
        }
        seen_units.insert(name.to_string());
        seen_keys.extend(keys.iter().map(|key| key.to_string()));
        units.push((
            name.to_string(),
            krate.to_string(),
            keys.iter().map(|key| key.to_string()).collect(),
        ));
    }
    Ok(units)
}

/// A key's kind: a crate's population, or a leg.
fn kind(key: &str) -> &'static str {
    if key.ends_with(POPULATION) {
        POPULATION
    } else {
        "leg"
    }
}

/// The cost of each census unit, the sum of its keys' rows, in the units' order. A key with no row
/// takes the largest row of its kind in its crate, else in any crate, and only when no key of its
/// kind has a row its crate's row over the crate's number of keys (the script's `unit_costs`, whose
/// docstring says why a guess takes the largest). `narrowed` is a census of some members only,
/// whose units leave the other crates' rows unread without making them stale.
fn unit_costs(
    units: &[Unit],
    weights: &Weights,
    notes: &mut Vec<String>,
    narrowed: bool,
) -> Vec<(String, f64)> {
    // Each crate's keys, the crates in the order they first come.
    let mut keys_of: Vec<(&str, Vec<&str>)> = Vec::new();
    for (_, krate, keys) in units {
        let at = match keys_of.iter().position(|(k, _)| *k == krate.as_str()) {
            Some(at) => at,
            None => {
                keys_of.push((krate.as_str(), Vec::new()));
                keys_of.len() - 1
            }
        };
        keys_of[at].1.extend(keys.iter().map(String::as_str));
    }
    let mut largest: BTreeMap<(String, &'static str), i128> = BTreeMap::new();
    let mut widest: BTreeMap<&'static str, i128> = BTreeMap::new();
    for (krate, keys) in &keys_of {
        for key in keys {
            if let Some(row) = weight(weights, key) {
                let most = largest.entry((krate.to_string(), kind(key))).or_insert(0);
                *most = (*most).max(*row);
                let most = widest.entry(kind(key)).or_insert(0);
                *most = (*most).max(*row);
            }
        }
    }
    let known: Vec<i128> = keys_of
        .iter()
        .filter_map(|(krate, _)| weight(weights, krate).copied())
        .collect();
    let fallback = if known.is_empty() { 1 } else { median(&known) };
    let mut sorted: Vec<&(&str, Vec<&str>)> = keys_of.iter().collect();
    sorted.sort_by_key(|(krate, _)| *krate);
    let mut share: BTreeMap<&str, f64> = BTreeMap::new();
    for (krate, keys) in sorted {
        let unweighed = keys
            .iter()
            .filter(|key| weight(weights, key).is_none())
            .count();
        let guessed = keys
            .iter()
            .filter(|key| weight(weights, key).is_none() && !widest.contains_key(kind(key)))
            .count();
        if guessed > 0 {
            let row = match weight(weights, krate) {
                Some(row) => *row,
                None => {
                    notes.push(format!(
                        "{krate} has no weight; its units share the median, {fallback} s"
                    ));
                    fallback
                }
            };
            share.insert(krate, row as f64 / keys.len() as f64);
            notes.push(format!(
                "{krate}: {guessed} of {} key(s) have no row and no key of their kind has one; \
                 each takes {row} s / {}",
                keys.len(),
                keys.len()
            ));
        }
        if guessed < unweighed {
            notes.push(format!(
                "{krate}: {} of {} key(s) have no row; each takes the largest row of its kind, \
                 its crate's or else any",
                unweighed - guessed,
                keys.len()
            ));
        }
    }
    if !narrowed {
        let stale: BTreeSet<&str> = weights
            .iter()
            .map(|(name, _)| name.as_str())
            .filter(|name| {
                !keys_of
                    .iter()
                    .any(|(krate, keys)| krate == name || keys.contains(name))
            })
            .collect();
        for name in stale {
            notes.push(format!(
                "{name} has a weight but is no unit's crate or key; the row is ignored"
            ));
        }
    }
    let cost_of = |krate: &str, key: &str| -> f64 {
        if let Some(row) = weight(weights, key) {
            *row as f64
        } else if let Some(row) = largest.get(&(krate.to_string(), kind(key))) {
            *row as f64
        } else if let Some(row) = widest.get(kind(key)) {
            *row as f64
        } else {
            share.get(krate).copied().unwrap_or(0.0)
        }
    };
    units
        .iter()
        .map(|(name, krate, keys)| {
            let sum = keys
                .iter()
                .fold(0.0f64, |sum, key| sum + cost_of(krate, key));
            (name.clone(), sum)
        })
        .collect()
}

/// The census units of each shard, dealt by their cost (`unit_costs`).
fn plan_units(
    units: &[Unit],
    weights: &Weights,
    shards: usize,
    notes: &mut Vec<String>,
    narrowed: bool,
) -> Vec<Vec<String>> {
    deal(unit_costs(units, weights, notes, narrowed), shards)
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
    unit_assertions()
}

/// The selftest's assertions over the census's units, in its order.
fn unit_assertions() -> Result<(), String> {
    let units = read_units(
        "pop-a a a:population\nlegs-a-0 a a:x a:y\nlegs-a-2 a a:z\npop-b b b:population\n\
         legs-b-3 b b:w\n",
    )?;
    let rows = read_weights("a 100\na:z 60\nstale 3\n")?;
    let mut notes = Vec::new();
    // a:z has a row, 60, the largest of a's legs, so a:x and a:y take it too. No population has a
    // row, so each takes its crate's row over its keys: a's 100 / 4, and b, with no row, the
    // median of the crate rows (a's 100) / 2. b's leg has no leg of b with a row, so it takes the
    // largest leg of any crate, a:z's 60.
    let costs = unit_costs(&units, &rows, &mut notes, false);
    let named = |pairs: &[(&str, f64)]| -> Vec<(String, f64)> {
        pairs
            .iter()
            .map(|(name, cost)| (name.to_string(), *cost))
            .collect()
    };
    ensure!(
        costs
            == named(&[
                ("pop-a", 25.0),
                ("legs-a-0", 120.0),
                ("legs-a-2", 60.0),
                ("pop-b", 50.0),
                ("legs-b-3", 60.0)
            ]),
        "{costs:?}"
    );
    let parts = plan_units(&units, &rows, 2, &mut Vec::new(), false);
    let mut names: Vec<String> = units.iter().map(|(name, _, _)| name.clone()).collect();
    names.sort();
    ensure!(sorted_flat(&parts) == names, "{parts:?}");
    // legs-a-0 at 120, legs-a-2 and legs-b-3 at 60 to the other, pop-b at 50 to the first on the
    // tie, pop-a at 25 to the lighter second.
    ensure!(
        parts
            == [
                vec!["legs-a-0", "pop-b"],
                vec!["legs-a-2", "legs-b-3", "pop-a"]
            ],
        "{parts:?}"
    );
    for start in [
        "b has no weight",
        "a: 1 of 4 key(s) have no row and no key",
        "a: 2 of 4 key(s) have no row; each takes the largest",
        "stale has a weight",
    ] {
        ensure!(notes.iter().any(|n| n.starts_with(start)), "{notes:?}");
    }
    // A population with a row is the largest of its kind, so a crate whose population no run
    // measured takes it, and a leg takes its own crate's largest before any other crate's.
    let measured = unit_costs(
        &units,
        &read_weights("a:population 40\na:x 70\nb:w 10\n")?,
        &mut Vec::new(),
        false,
    );
    ensure!(
        measured
            == named(&[
                ("pop-a", 40.0),
                ("legs-a-0", 140.0),
                ("legs-a-2", 70.0),
                ("pop-b", 40.0),
                ("legs-b-3", 10.0)
            ]),
        "{measured:?}"
    );
    // A census narrowed to some members reads no other crate's row, and calls none of them stale.
    let mut narrowed_notes = Vec::new();
    ensure!(
        plan_units(&units, &rows, 2, &mut narrowed_notes, true) == parts,
        "the narrowed plan"
    );
    ensure!(
        !narrowed_notes.iter().any(|n| n.contains("stale")),
        "{narrowed_notes:?}"
    );
    // The order the units arrive in does not move the plan, so every shard computes the same one.
    let reversed: Vec<Unit> = units.iter().rev().cloned().collect();
    let fewer = read_weights("a 100\na:z 60\n")?;
    ensure!(
        plan_units(&reversed, &fewer, 2, &mut Vec::new(), false) == parts,
        "the plan follows the unit order"
    );
    for bad in [
        "u a a:1\nu a a:2\n",
        "u a a:1\nv a a:1\n",
        "u a\n",
        "u a a:1 a:1\n",
    ] {
        ensure!(
            read_units(bad).is_err(),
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
            let text = cx
                .tracer()
                .outside(WEIGHTS_GIVEN)
                .read(path)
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
    let input = py::universal_newlines(&py::decode_replace(&cx.stdin()));
    if args.flag("units") {
        let units = match read_units(&input) {
            Ok(units) if units.is_empty() => {
                report.err("census-shard-plan: FAIL -- no units on stdin");
                report.code = 2;
                return report;
            }
            Ok(units) => units,
            Err(err) => {
                report.err(format!(
                    "census-shard-plan: FAIL -- the units on stdin: {err}"
                ));
                report.code = 2;
                return report;
            }
        };
        let mut notes = Vec::new();
        let parts = plan_units(&units, &weights, shards, &mut notes, args.flag("narrowed"));
        for note in notes {
            report.err(format!("census-shard-plan: {note}"));
        }
        for name in &parts[shard] {
            report.out(name);
        }
        return report;
    }
    let members = read_members(&input);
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
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/census_shard_plan.py")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// A plan is computed from a table and a member list a lane hands it, and a run with neither
    /// refuses; the one mode that reads the tree alone is the selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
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

    /// The census's deal, as `nondefault-tests-census.sh` pipes it the units it listed, whole and
    /// narrowed to some members, over the weights it wrote (the measured times before the
    /// committed table's rows).
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        let units = b"wz-session-core:population wz-session-core wz-session-core:population\n";
        let weights = lane_file(scratch, "census.weights", "wz-session-core 30\n");
        [&["--units"][..], &["--units", "--narrowed"]]
            .into_iter()
            .map(|flags| LaneRun {
                argv: flags
                    .iter()
                    .copied()
                    .chain([
                        "--weights",
                        weights.as_str(),
                        "--shards",
                        "2",
                        "--shard",
                        "1",
                    ])
                    .map(|arg| arg.to_string())
                    .collect(),
                stdin: units.to_vec(),
                unmeasured: None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn census_shard_plan_deals_the_units_its_standard_input_holds() {
        let cx = Context::new(crate::gate::this_repository())
            .fed(b"u wz-session-core k1\nv wz-ap-demo k2\n".to_vec());
        let argv: Vec<String> = ["--units", "--shards", "1", "--shard", "0"]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        let report = GATE.main(&cx, &argv);
        assert_eq!(report.code, 0, "{}", report.stderr);
        let mut dealt: Vec<&str> = report.stdout.lines().collect();
        dealt.sort_unstable();
        assert_eq!(dealt, ["u", "v"]);
        let empty = GATE.main(
            &Context::new(crate::gate::this_repository()).fed(Vec::new()),
            &argv,
        );
        assert_eq!(
            (empty.code, empty.stderr.as_str()),
            (2, "census-shard-plan: FAIL -- no units on stdin\n")
        );
    }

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
    fn census_shard_plan_deals_the_census_units_by_their_keys_rows() {
        assert_eq!(unit_assertions(), Ok(()));
        assert_eq!(
            read_units("u a a:1\nv a a:1\n"),
            Err("line 2: key(s) ['a:1'] belong to a unit already".to_string())
        );
        assert_eq!(
            read_units("u a\n"),
            Err("line 1: 'u a' is not '<unit> <crate> <key>...'".to_string())
        );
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
