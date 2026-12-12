// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `reduced-docs`: every crate's docs build in its reduced configurations, or spend exactly the
//! ledger.
//!
//! `scripts/run-ci.sh` and CI run this gate as `scripts/wz-verify.sh reduced_docs_gate`, in place
//! of its script. The script stays for `measure`, `weights` and `ledger --write`, which build or
//! write, and for the modules that import it (`reduced_points_gate`), until they are ported.
//!
//! The port of `scripts/lib/reduced_docs_gate.py`, whose docstring states what is measured, what
//! a finding and a refusal are, why the ledger is read in both directions and how the shards are
//! dealt. Its pure modes are ported: `settle` and `ledger` over the shard files `measure` wrote,
//! and `--selftest`. `measure`, which runs `cargo doc` once per reduced configuration, `weights`,
//! which rewrites `c1bzr_crate_weights.tsv`, and `ledger --write`, which rewrites the ledger, are
//! not: each refuses with exit 2 and one stderr line naming the script. The readers
//! `reduced_points_gate.py` imports are pub, and so is the deal `measure` shards by.
//!
//! Deliberate differences:
//!
//! 1. The ledger is read through the corpus; the shard files, which a run downloads and the tree
//!    does not hold, are read from the disk, as the script reads them.
//! 2. A shard file that is not JSON is refused with serde_json's text, where the script prints
//!    `JSONDecodeError`'s. One that is not an object, whose `shard`, `shards`, `total` or
//!    `measured` is not an integer, or whose findings are not rows of strings, is refused with one
//!    line saying so, where the script compares or iterates whatever the JSON holds and dies on a
//!    type it cannot.
//! 3. A set the partition check prints is in sorted order; Python prints a set in its hash order,
//!    which for strings changes with every process.
//! 4. A ledger count is ASCII digits within a u64, and a position's line and column and a log's
//!    count and seconds are ASCII digits within an i64: a digit of another script or a larger
//!    number, which Python reads, makes a malformed ledger line, a position that is no guard and a
//!    log line that is not counted.
//! 5. The selftest's fixtures are in memory (a corpus for the guard's source, texts for the shard
//!    files), and a failed check prints `AssertionError: <case>: <what>` with exit 1, where the
//!    script prints a traceback.
//! 6. The corpus's argparse has no subparsers, so the top level is read here as CPython 3.12
//!    reads it: `-h` and its prefixes, a missing command, a command not among the four and
//!    arguments neither parser recognised, at a width of 78 columns. A `--` before the command,
//!    whose reading changed between CPython versions, is read as a command that is not among the
//!    four. Each command's own arguments are the corpus's argparse.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde_json::{json, Map, Value};
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py::{self as wzpy, split_ws, splitlines, strip, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::Outside;
use wz_corpus::Corpus;

#[cfg(test)]
use crate::gate::{lane_file, LaneRun};
use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_list, py_str, py_tuple};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/lib/reduced_docs_ledger.txt"],
    env: &[],
    outside: &[
        "the location of the tree",
        "the shard files the command line names",
    ],
};

const PROG: &str = "reduced_docs_gate.py";

/// The position of a finding cargo printed with none.
pub const NOWHERE: &str = "-";
/// What a guard that turns a configuration away is written with.
pub const GUARD: &str = "compile_error!";
/// The head of a finding that is a guard firing.
pub const REFUSED: &str = "refused: ";
/// The ledger, relative to the root.
pub const LEDGER: &str = "scripts/lib/reduced_docs_ledger.txt";
const WEIGHTS: &str = "scripts/lib/c1bzr_crate_weights.tsv";

/// `  C1bzr: wz-session-core, 40 configuration(s), 308s`, after a hosted log's timestamp or not.
static CRATE_LINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"C1bzr: (\S+), (\d+) configuration\(s\), (\d+)s\s*$",
        pyre::NONE,
    )
});
/// `wz-workload/src/mutation.rs:6:76: error: unresolved link to ...`
static PLACED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([^\s:][^:]*):(\d+):(\d+): (error.*)$", pyre::NONE));
static UNPLACED: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(error(\[E\d+\])?: .*)$", pyre::NONE));
/// The per-crate summary cargo prints after the findings, one per failing crate, not a finding.
static SUMMARY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^error: could not (document|compile) `", pyre::NONE));

/// `(path, "line:col", message)` of one error cargo printed.
pub type Finding = (String, String, String);
/// `(crate, path, message)`: what a finding is counted by.
pub type Key = (String, String, String);

/// Every error cargo printed.
pub fn parse_findings(output: &str) -> Vec<Finding> {
    let mut found = Vec::new();
    for line in splitlines(output) {
        if let Some(placed) = PLACED.match_(line) {
            let position = format!("{}:{}", placed.g(2), placed.g(3));
            found.push((placed.g(1).to_string(), position, placed.g(4).to_string()));
            continue;
        }
        if let Some(unplaced) = UNPLACED.match_(line) {
            if SUMMARY.match_(line).is_none() {
                found.push((
                    NOWHERE.to_string(),
                    NOWHERE.to_string(),
                    unplaced.g(1).to_string(),
                ));
            }
        }
    }
    found
}

/// `items[index]`, a negative index counted from the end.
fn py_index<'a>(items: &[&'a str], index: i64) -> Option<&'a str> {
    let at = if index < 0 {
        i64::try_from(items.len()).ok()? + index
    } else {
        index
    };
    usize::try_from(at)
        .ok()
        .and_then(|at| items.get(at).copied())
}

/// `text[start:]` in characters, a negative start counted from the end.
fn py_tail(text: &str, start: i64) -> &str {
    let count = i64::try_from(text.chars().count()).unwrap_or(i64::MAX);
    let from = if start < 0 {
        (count + start).max(0)
    } else {
        start.min(count)
    };
    let from = usize::try_from(from).unwrap_or(0);
    text.char_indices()
        .nth(from)
        .map_or("", |(byte, _)| &text[byte..])
}

/// The findings that are a `compile_error!` guard firing, as `refused:` findings: a
/// configuration a guard turns away has no docs to break, and what else it reports follows from
/// the refusal. The source at each place is read from `corpus` under `root` (`""` for its top).
pub fn refusals(found: &[Finding], corpus: &Corpus, root: &str) -> Vec<Finding> {
    let mut guards = Vec::new();
    for (path, position, message) in found {
        if path == NOWHERE {
            continue;
        }
        let Some((line, column)) = position
            .split_once(':')
            .and_then(|(l, c)| Some((ascii_int(l)?, ascii_int(c)?)))
        else {
            continue;
        };
        let rel = if root.is_empty() {
            path.clone()
        } else {
            format!("{root}/{path}")
        };
        let Ok(Some(text)) = corpus.text(&rel) else {
            continue;
        };
        let Some(source) = py_index(&splitlines(text), line - 1) else {
            continue;
        };
        if py_tail(source, column - 1).starts_with(GUARD) {
            let said = message.strip_prefix("error: ").unwrap_or(message);
            guards.push((path.clone(), position.clone(), format!("{REFUSED}{said}")));
        }
    }
    guards
}

/// An integer of ASCII digits only, within an i64.
fn ascii_int(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Findings by key: the positions each was seen at, and the configurations.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Measured {
    pub positions: BTreeMap<Key, BTreeSet<String>>,
    pub seen_in: BTreeMap<Key, BTreeSet<String>>,
}

impl Measured {
    pub fn add(&mut self, krate: &str, label: &str, found: &[Finding]) {
        for (path, position, message) in found {
            let key = (krate.to_string(), path.clone(), message.clone());
            self.positions
                .entry(key.clone())
                .or_default()
                .insert(position.clone());
            self.seen_in
                .entry(key)
                .or_default()
                .insert(label.to_string());
        }
    }

    pub fn counts(&self) -> BTreeMap<Key, u64> {
        self.positions
            .iter()
            .map(|(key, positions)| (key.clone(), positions.len() as u64))
            .collect()
    }

    /// The rows a shard file holds.
    pub fn to_json(&self) -> Value {
        let rows = self.positions.iter().map(|(key, positions)| {
            let (krate, path, message) = key;
            let seen: Vec<&String> = self.seen_in.get(key).into_iter().flatten().collect();
            json!({
                "crate": krate,
                "path": path,
                "message": message,
                "positions": positions,
                "configurations": seen,
            })
        });
        Value::Array(rows.collect())
    }

    pub fn from_json(rows: &Value) -> Result<Measured, String> {
        let Value::Array(rows) = rows else {
            return Err("the findings are not a list of rows".to_string());
        };
        let mut measured = Measured::default();
        for row in rows {
            let Value::Object(row) = row else {
                return Err("a finding is not an object".to_string());
            };
            let key = (
                text_field(row, "crate")?,
                text_field(row, "path")?,
                text_field(row, "message")?,
            );
            let positions = texts_field(row, "positions")?;
            let configurations = texts_field(row, "configurations")?;
            measured
                .positions
                .entry(key.clone())
                .or_default()
                .extend(positions);
            measured
                .seen_in
                .entry(key)
                .or_default()
                .extend(configurations);
        }
        Ok(measured)
    }

    /// The union of `other` into this.
    fn merge(&mut self, other: Measured) {
        for (key, positions) in other.positions {
            self.positions
                .entry(key.clone())
                .or_default()
                .extend(positions);
            let seen = other.seen_in.get(&key).cloned().unwrap_or_default();
            self.seen_in.entry(key).or_default().extend(seen);
        }
    }
}

/// `str(KeyError(key))`.
fn key_error(key: &str) -> String {
    py_str(key)
}

fn text_field(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        None => Err(key_error(key)),
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(format!("a finding's {key} is not a string")),
    }
}

fn texts_field(row: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let Some(value) = row.get(key) else {
        return Err(key_error(key));
    };
    let texts = value.as_array().and_then(|items| {
        items
            .iter()
            .map(|item| item.as_str().map(str::to_string))
            .collect::<Option<Vec<String>>>()
    });
    texts.ok_or_else(|| format!("a finding's {key} is not a list of strings"))
}

/// `crate<TAB>path<TAB>count<TAB>message` per line; `#` lines and blank lines are prose.
pub fn read_ledger(text: &str) -> Result<BTreeMap<Key, u64>, String> {
    let mut ledger = BTreeMap::new();
    for (index, line) in splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        if strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let count = if fields.len() == 4 {
            ascii_count(fields[2]).filter(|count| *count >= 1)
        } else {
            None
        };
        let Some(count) = count else {
            return Err(format!(
                "ledger line {number} is not crate<TAB>path<TAB>count<TAB>message"
            ));
        };
        let key = (
            fields[0].to_string(),
            fields[1].to_string(),
            fields[3].to_string(),
        );
        if ledger.contains_key(&key) {
            return Err(format!(
                "ledger line {number} repeats {}",
                py_tuple(&[fields[0], fields[1], fields[3]])
            ));
        }
        ledger.insert(key, count);
    }
    Ok(ledger)
}

fn ascii_count(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

pub fn format_ledger(counts: &BTreeMap<Key, u64>) -> String {
    counts
        .iter()
        .map(|((krate, path, message), count)| format!("{krate}\t{path}\t{count}\t{message}\n"))
        .collect()
}

fn describe(measured: &Measured, key: &Key) -> String {
    let (krate, path, message) = key;
    let places: Vec<&str> = measured
        .positions
        .get(key)
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let configs: Vec<&str> = measured
        .seen_in
        .get(key)
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let mut shown = configs[..configs.len().min(4)].join(", ");
    if configs.len() > 4 {
        shown.push_str(&format!(" and {} more", configs.len() - 4));
    }
    format!(
        "{krate} {path} [{}] {message}\n      in {shown}",
        places.join(", ")
    )
}

/// A finding the ledger does not carry, or carries fewer of.
pub fn rising(measured: &Measured, ledger: &BTreeMap<Key, u64>) -> Vec<String> {
    let mut problems = Vec::new();
    for (key, count) in measured.counts() {
        let allowed = ledger.get(&key).copied().unwrap_or(0);
        if count > allowed {
            problems.push(format!(
                "{count} where the ledger carries {allowed}: {}",
                describe(measured, &key)
            ));
        }
    }
    problems
}

/// A ledger line above what the whole partition measured: lower it or drop it.
pub fn falling(measured: &Measured, ledger: &BTreeMap<Key, u64>) -> Vec<String> {
    let counts = measured.counts();
    let mut problems = Vec::new();
    for (key, allowed) in ledger {
        let count = counts.get(key).copied().unwrap_or(0);
        if count < *allowed {
            let (krate, path, message) = key;
            problems.push(format!(
                "the ledger carries {allowed}, measured {count}: {krate} {path} {message}"
            ));
        }
    }
    problems
}

/// `max(rate, 1.0)` as Python's `max` picks: the first unless the second is greater.
fn at_least_a_second(rate: f64) -> f64 {
    if 1.0 > rate {
        1.0
    } else {
        rate
    }
}

/// The shard of each configuration, given the crate of each in the workspace's fixed order.
///
/// The crates are laid end to end, heaviest first (ties by name), each its configurations in
/// their order, and the line is cut into `shards` equal lengths: a configuration goes to the
/// shard its middle falls in. A crate's configurations stay together but where a cut falls
/// through them, and no shard carries more than its share and one configuration. A crate with no
/// rate weighs the median rate, and no crate weighs under a second per configuration. The
/// arithmetic is in whole milliseconds, as the script's is.
pub fn deal<S: AsRef<str>>(
    crates: &[S],
    shards: i64,
    rates: &BTreeMap<String, f64>,
) -> Result<Vec<usize>, String> {
    if shards < 1 {
        return Err("a deal needs at least one shard".to_string());
    }
    let shards =
        u128::try_from(shards).map_err(|_| "a deal needs at least one shard".to_string())?;
    let mut known: Vec<f64> = rates.values().copied().collect();
    known.sort_by(f64::total_cmp);
    let median = known.get(known.len() / 2).copied().unwrap_or(1.0);
    let mut members: Vec<(&str, Vec<usize>)> = Vec::new();
    for (index, krate) in crates.iter().enumerate() {
        let krate = krate.as_ref();
        match members.iter_mut().find(|(name, _)| *name == krate) {
            Some((_, indices)) => indices.push(index),
            None => members.push((krate, vec![index])),
        }
    }
    // `int(rate * 1000 + 0.5)`: a positive float truncated is its floor.
    let rate: Vec<u128> = members
        .iter()
        .map(|(krate, _)| {
            let seconds = at_least_a_second(rates.get(*krate).copied().unwrap_or(median));
            (seconds * 1000.0 + 0.5) as u128
        })
        .collect();
    let weight = |at: usize| members[at].1.len() as u128 * rate[at];
    let whole: u128 = (0..members.len()).map(weight).sum();
    let mut order: Vec<usize> = (0..members.len()).collect();
    order.sort_by(|a, b| {
        weight(*b)
            .cmp(&weight(*a))
            .then_with(|| members[*a].0.cmp(members[*b].0))
    });
    let mut owner = vec![0usize; crates.len()];
    let mut laid: u128 = 0;
    for at in order {
        for index in &members[at].1 {
            // The middle `laid + rate / 2` over the share `whole / shards`, kept whole by doubling.
            let shard = ((2 * laid + rate[at]) * shards / (2 * whole)).min(shards - 1);
            owner[*index] = usize::try_from(shard).unwrap_or(usize::MAX);
            laid += rate[at];
        }
    }
    Ok(owner)
}

/// `<crate> <seconds per configuration>` lines; `#` starts a comment.
pub fn read_weights(text: &str) -> Result<BTreeMap<String, f64>, String> {
    let mut weights = BTreeMap::new();
    for (index, raw) in splitlines(text).into_iter().enumerate() {
        let number = index + 1;
        let line = strip(raw.split('#').next().unwrap_or_default());
        if line.is_empty() {
            continue;
        }
        let fields = split_ws(line);
        let read = match (fields.first(), fields.get(1)) {
            (Some(krate), Some(rate)) => wzpy::float(rate).map(|rate| (*krate, rate)),
            _ => None,
        };
        let Some((krate, rate)) = read else {
            return Err(format!(
                "line {number}: {} is not '<crate> <seconds per configuration>'",
                py_str(raw)
            ));
        };
        if fields.len() != 2 || rate < 0.0 || weights.contains_key(krate) {
            return Err(format!(
                "line {number}: {} is malformed or repeats a crate",
                py_str(raw)
            ));
        }
        weights.insert(krate.to_string(), rate);
    }
    Ok(weights)
}

/// `round(value, 1)`: correctly rounded to one decimal. No float lies exactly halfway between
/// two tenths, so the rounding of the exact binary value is Python's too.
fn round_tenth(value: f64) -> f64 {
    format!("{value:.1}").parse().unwrap_or(value)
}

/// Seconds per configuration of each crate, summed over every per-crate line of the logs.
pub fn crate_rates<'a>(lines: impl IntoIterator<Item = &'a str>) -> BTreeMap<String, f64> {
    let mut counted: BTreeMap<String, (i64, f64)> = BTreeMap::new();
    for line in lines {
        let Some(found) = CRATE_LINE.search(line) else {
            continue;
        };
        let (Some(count), Some(seconds)) = (ascii_int(found.g(2)), ascii_int(found.g(3))) else {
            continue;
        };
        let tally = counted.entry(found.g(1).to_string()).or_insert((0, 0.0));
        tally.0 += count;
        tally.1 += seconds as f64;
    }
    counted
        .into_iter()
        .filter(|(_, (count, _))| *count != 0)
        .map(|(krate, (count, seconds))| (krate, round_tenth(seconds / count as f64)))
        .collect()
}

/// `str(OSError)` of a file that could not be opened.
fn os_error(e: &std::io::Error, path: &str) -> String {
    let (errno, what) = match e.kind() {
        std::io::ErrorKind::NotFound => (2, "No such file or directory"),
        std::io::ErrorKind::PermissionDenied => (13, "Permission denied"),
        _ if e.raw_os_error() == Some(21) => (21, "Is a directory"),
        _ => return format!("{e}: {}", py_str(path)),
    };
    format!("[Errno {errno}] {what}: {}", py_str(path))
}

/// `str(UnicodeDecodeError)` of bytes that are not UTF-8.
fn decode_error(bytes: &[u8], error: &std::str::Utf8Error) -> String {
    let start = error.valid_up_to();
    let (end, reason) = match error.error_len() {
        None => (bytes.len(), "unexpected end of data"),
        Some(_) if matches!(bytes[start], 0xc2..=0xf4) => (start + 1, "invalid continuation byte"),
        Some(_) => (start + 1, "invalid start byte"),
    };
    if end - start == 1 {
        format!(
            "'utf-8' codec can't decode byte 0x{:02x} in position {start}: {reason}",
            bytes[start]
        )
    } else {
        format!(
            "'utf-8' codec can't decode bytes in position {start}-{}: {reason}",
            end - 1
        )
    }
}

/// The shard files the command line names, read from the disk.
const SHARDS: &str = "the shard files the command line names";

/// One shard file as JSON.
fn read_shard(shards: Outside<'_>, path: &str) -> Result<Value, String> {
    let bytes = shards.read(path).map_err(|e| os_error(&e, path))?;
    let text = std::str::from_utf8(&bytes).map_err(|e| decode_error(&bytes, &e))?;
    serde_json::from_str(text).map_err(|e| e.to_string())
}

fn int_field(data: &Map<String, Value>, key: &str, path: &str) -> Result<i64, String> {
    match data.get(key) {
        None => Err(key_error(key)),
        Some(value) => value
            .as_i64()
            .ok_or_else(|| format!("{path}: {key} is not an integer")),
    }
}

/// `repr(set)` of items already written as Python writes them, in sorted order.
fn py_set(mut items: Vec<String>) -> String {
    if items.is_empty() {
        return "set()".to_string();
    }
    items.sort();
    format!("{{{}}}", items.join(", "))
}

fn py_int_set(items: &BTreeSet<i64>) -> String {
    if items.is_empty() {
        return "set()".to_string();
    }
    let shown: Vec<String> = items.iter().map(i64::to_string).collect();
    format!("{{{}}}", shown.join(", "))
}

/// The union of one complete partition's shard files: `(measured, total, configurations)`.
pub fn load_partition(
    shards: Outside<'_>,
    paths: &[String],
) -> Result<(Measured, i64, i64), String> {
    partition(paths, |path| read_shard(shards, path))
}

fn partition(
    paths: &[String],
    mut load: impl FnMut(&str) -> Result<Value, String>,
) -> Result<(Measured, i64, i64), String> {
    let mut shards: Vec<(i64, &str, Map<String, Value>)> = Vec::new();
    for path in paths {
        let Value::Object(data) = load(path)? else {
            return Err(format!("{path}: the shard file is not a JSON object"));
        };
        if data.get("only").is_some_and(|only| !only.is_null()) {
            return Err(format!(
                "{path} measured a subset; only the whole workspace settles"
            ));
        }
        let shard = int_field(&data, "shard", path)?;
        if shards.iter().any(|(seen, _, _)| *seen == shard) {
            return Err(format!("{path} repeats shard {shard}"));
        }
        shards.push((shard, path, data));
    }
    let mut counts = BTreeSet::new();
    for (_, path, data) in &shards {
        counts.insert(int_field(data, "shards", path)?);
    }
    let mut totals = BTreeSet::new();
    for (_, path, data) in &shards {
        totals.insert(int_field(data, "total", path)?);
    }
    let mut deals: Vec<J> = Vec::new();
    for (_, _, data) in &shards {
        let dealt = data.get("deal").map_or(J::Null, J::from_serde);
        if !deals.contains(&dealt) {
            deals.push(dealt);
        }
    }
    if counts.len() != 1 || totals.len() != 1 || deals.len() != 1 {
        return Err(format!(
            "the files are of different partitions: shards {}, totals {}, deals {}",
            py_int_set(&counts),
            py_int_set(&totals),
            py_set(deals.iter().map(wzpy::py_repr).collect())
        ));
    }
    let count = counts.into_iter().next().unwrap_or_default();
    let total = totals.into_iter().next().unwrap_or_default();
    let mut numbers: Vec<i64> = shards.iter().map(|(shard, _, _)| *shard).collect();
    numbers.sort_unstable();
    let every = i64::try_from(numbers.len()) == Ok(count)
        && numbers
            .iter()
            .enumerate()
            .all(|(index, shard)| i64::try_from(index) == Ok(*shard));
    if !every {
        return Err(format!(
            "shards {} are not every shard of {count}",
            py_list(numbers.iter().map(i64::to_string))
        ));
    }
    let mut done: i128 = 0;
    for (_, path, data) in &shards {
        done += i128::from(int_field(data, "measured", path)?);
    }
    if done != i128::from(total) {
        return Err(format!(
            "the shards measured {done} of {total} configurations"
        ));
    }
    let mut measured = Measured::default();
    for (_, _, data) in &shards {
        let rows = data.get("findings").ok_or_else(|| key_error("findings"))?;
        measured.merge(Measured::from_json(rows)?);
    }
    Ok((measured, total, count))
}

/// The ledger as the corpus holds it; `shown` is its path as the script names it.
fn corpus_ledger(cx: &Context) -> Result<BTreeMap<Key, u64>, String> {
    let shown = cx.root().join(LEDGER).display().to_string();
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    match corpus.text(LEDGER) {
        Ok(Some(text)) => read_ledger(text),
        Ok(None) => Err(format!(
            "[Errno 2] No such file or directory: {}",
            py_str(&shown)
        )),
        Err(e) => Err(e.to_string()),
    }
}

fn settle(
    shards: Outside<'_>,
    paths: &[String],
    ledger: impl FnOnce() -> Result<BTreeMap<Key, u64>, String>,
) -> Report {
    let read = load_partition(shards, paths).and_then(|(measured, total, count)| {
        ledger().map(|ledger| (measured, total, count, ledger))
    });
    let (measured, total, count, ledger) = match read {
        Ok(read) => read,
        Err(error) => return Report::refused(format!("  C1bzr FAIL: {error}")),
    };
    let mut report = Report::default();
    let problems: Vec<String> = rising(&measured, &ledger)
        .into_iter()
        .chain(falling(&measured, &ledger))
        .collect();
    for problem in &problems {
        report.out(format!("  C1bzr FAIL: {problem}"));
    }
    if !problems.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  C1bzr: {total} reduced configuration(s) over {count} shard(s) document with exactly \
         the ledger's {} finding(s) at {} place(s)",
        ledger.len(),
        ledger.values().sum::<u64>()
    ));
    report
}

/// `ledger` without `--write`: the ledger the files measured, on stdout.
fn print_ledger(shards: Outside<'_>, paths: &[String]) -> Report {
    match load_partition(shards, paths) {
        Ok((measured, _, _)) => Report {
            stdout: format_ledger(&measured.counts()),
            ..Report::default()
        },
        Err(error) => Report::refused(format!("reduced-docs: {error}")),
    }
}

fn not_ported(what: &str) -> Report {
    let mut report = Report {
        code: 2,
        ..Report::default()
    };
    report.err(format!(
        "reduced-docs: {what} and is not ported; run python3 scripts/lib/{PROG}"
    ));
    report
}

/// The script's subcommands, in the order its parser adds them; a test holds them to the script.
const COMMANDS: [&str; 5] = ["measure", "parts", "settle", "weights", "ledger"];

/// The subcommands as argparse lists them in a usage line, `{a,b}`.
fn braced_commands() -> String {
    format!("{{{}}}", COMMANDS.join(","))
}

/// The top parser's usage line.
fn top_usage() -> String {
    format!("usage: {PROG} [-h] {} ...\n", braced_commands())
}

/// The top parser's help after its usage line.
fn top_help() -> String {
    format!(
        "\npositional arguments:\n  {}\n\noptions:\n  -h, --help            show this help message and exit\n",
        braced_commands()
    )
}

static MEASURE: Cli = Cli::new(&[
    Arg::value(&["--out"], "out").required(),
    Arg::value(&["--shard"], "shard").int().default("0"),
    Arg::value(&["--shards"], "shards").int().default("1"),
    Arg::value(&["--only"], "only"),
    Arg::value(&["--without"], "without"),
]);
static PARTS: Cli = Cli::new(&[Arg::flag(&["--members"], "members")]);
static SETTLE: Cli = Cli::new(&[Arg::many(&[], "files")]);
static WEIGHTS_CLI: Cli = Cli::new(&[Arg::many(&[], "logs")]);
static LEDGER_CLI: Cli = Cli::new(&[Arg::flag(&["--write"], "write"), Arg::many(&[], "files")]);

/// The top parser's `error`.
fn top_error(message: &str) -> Report {
    Report {
        stderr: format!("{}{PROG}: error: {message}\n", top_usage()),
        code: 2,
        ..Report::default()
    }
}

/// Whether the top parser reads `arg` as an option rather than as the command.
fn is_option(arg: &str) -> bool {
    static NEGATIVE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^-\d+$|^-\d*\.\d+$", pyre::NONE));
    arg.starts_with('-')
        && arg.len() > 1
        && arg != "--"
        && (help_option(arg).is_some() || (!NEGATIVE.is_match(arg) && !arg.contains(' ')))
}

/// `-h` as argparse finds it: the option itself or a unique prefix of `--help`, with the
/// explicit argument written after it, if any.
fn help_option(arg: &str) -> Option<Option<&str>> {
    if arg == "-h" || arg == "--help" {
        return Some(None);
    }
    if let Some((option, explicit)) = arg.split_once('=') {
        if option == "-h" || option == "--help" {
            return Some(Some(explicit));
        }
    }
    if arg.starts_with("--") {
        let (prefix, explicit) = match arg.split_once('=') {
            Some((prefix, explicit)) => (prefix, Some(explicit)),
            None => (arg, None),
        };
        return "--help".starts_with(prefix).then_some(explicit);
    }
    arg.strip_prefix("-h").map(Some)
}

fn run(cx: &Context, argv: &[String]) -> Report {
    let mut extras: Vec<String> = Vec::new();
    let mut at = 0;
    while let Some(arg) = argv.get(at).filter(|arg| is_option(arg)) {
        if let Some(explicit) = help_option(arg) {
            return match explicit {
                None => Report {
                    stdout: format!("{}{}", top_usage(), top_help()),
                    ..Report::default()
                },
                Some(explicit) => top_error(&format!(
                    "argument -h/--help: ignored explicit argument {}",
                    py_str(explicit)
                )),
            };
        }
        extras.push(arg.clone());
        at += 1;
    }
    let Some(command) = argv.get(at) else {
        return top_error("the following arguments are required: command");
    };
    let cli = match command.as_str() {
        "measure" => &MEASURE,
        "parts" => &PARTS,
        "settle" => &SETTLE,
        "weights" => &WEIGHTS_CLI,
        "ledger" => &LEDGER_CLI,
        _ => {
            let choices: Vec<String> = COMMANDS.iter().map(|c| py_str(c)).collect();
            return top_error(&format!(
                "argument command: invalid choice: {} (choose from {})",
                py_str(command),
                choices.join(", ")
            ));
        }
    };
    let (args, rest) = match cli.parse_known(&format!("{PROG} {command}"), &argv[at + 1..]) {
        Ok(parsed) => parsed,
        Err(exit) => return exit.into(),
    };
    extras.extend(rest);
    if !extras.is_empty() {
        return top_error(&format!("unrecognized arguments: {}", extras.join(" ")));
    }
    let files = || args.values("files").unwrap_or_default();
    match command.as_str() {
        "measure" => not_ported("`measure` runs `cargo doc` over every reduced configuration"),
        "parts" => not_ported("`parts` lists the lane's parts for the planner"),
        "weights" => not_ported(&format!("`weights` rewrites {WEIGHTS}")),
        "ledger" if args.flag("write") => {
            not_ported(&format!("`ledger --write` rewrites {LEDGER}"))
        }
        "ledger" => print_ledger(cx.tracer().outside(SHARDS), files()),
        _ => settle(cx.tracer().outside(SHARDS), files(), || corpus_ledger(cx)),
    }
}

fn ensure(holds: bool, what: impl FnOnce() -> String) -> Result<(), String> {
    if holds {
        Ok(())
    } else {
        Err(what())
    }
}

fn fixture_output() -> String {
    [
        "wz-x/src/a.rs:6:76: error: unresolved link to `A`: no item named `A` in scope",
        "wz-x/src/a.rs:28:7: error: unresolved link to `A`: no item named `A` in scope",
        "wz-x/src/b.rs:3:1: error[E0433]: cannot find `rt` in `wz`",
        "wz-x/src/b.rs:4:1: warning: unused import",
        "error[E0463]: can't find crate for `std`",
        "error: could not document `wz-x`",
        "error: could not compile `wz-x` (lib) due to 2 previous errors",
    ]
    .join("\n")
}

fn link_key() -> Key {
    (
        "wz-x".to_string(),
        "wz-x/src/a.rs".to_string(),
        "error: unresolved link to `A`: no item named `A` in scope".to_string(),
    )
}

/// One defect in two configurations.
fn fixture_measured() -> Measured {
    let found = parse_findings(&fixture_output());
    let mut measured = Measured::default();
    measured.add("wz-x", "all-without-a", &found);
    measured.add("wz-x", "all-without-b", &found[..2]);
    measured
}

fn case_findings() -> Result<(), String> {
    let found = parse_findings(&fixture_output());
    let paths: Vec<&str> = found.iter().map(|f| f.0.as_str()).collect();
    ensure(
        paths == ["wz-x/src/a.rs", "wz-x/src/a.rs", "wz-x/src/b.rs", NOWHERE],
        || format!("{found:?}"),
    )?;
    ensure(
        found[2].2 == "error[E0433]: cannot find `rt` in `wz`",
        || format!("{found:?}"),
    )
}

fn case_counted_by_position() -> Result<(), String> {
    let measured = fixture_measured();
    let counts = measured.counts();
    ensure(counts.get(&link_key()) == Some(&2), || {
        format!("{counts:?}")
    })?;
    let seen: Vec<&String> = measured.seen_in[&link_key()].iter().collect();
    ensure(seen == ["all-without-a", "all-without-b"], || {
        format!("{seen:?}")
    })
}

fn case_ledger_both_ways() -> Result<(), String> {
    let measured = fixture_measured();
    let counts = measured.counts();
    let ledger = read_ledger(&format!("# prose\n\n{}", format_ledger(&counts)))?;
    ensure(
        ledger == counts
            && rising(&measured, &ledger).is_empty()
            && falling(&measured, &ledger).is_empty(),
        || format!("{ledger:?}"),
    )?;
    let mut lower = ledger.clone();
    lower.insert(link_key(), 1);
    ensure(
        rising(&measured, &lower).len() == 1 && falling(&measured, &lower).is_empty(),
        || "a lowered line".to_string(),
    )?;
    let mut stale = ledger.clone();
    stale.insert(
        (
            "wz-x".to_string(),
            "wz-x/src/gone.rs".to_string(),
            "error: x".to_string(),
        ),
        1,
    );
    ensure(
        rising(&measured, &stale).is_empty() && falling(&measured, &stale).len() == 1,
        || "a stale line".to_string(),
    )?;
    for bad in ["a\tb\tc\n", "a\tb\t0\tm\n", "a\tb\t1\tm\na\tb\t2\tm\n"] {
        ensure(read_ledger(bad).is_err(), || {
            format!("accepted ledger {}", py_str(bad))
        })?;
    }
    Ok(())
}

fn case_guard() -> Result<(), String> {
    let corpus = Corpus::in_memory([(
        "wz-x/src/lib.rs",
        "#[cfg(not(feature = \"a\"))]\ncompile_error!(\n    \"no a\"\n);\n",
    )]);
    let finding = |path: &str, position: &str, message: &str| {
        (path.to_string(), position.to_string(), message.to_string())
    };
    let after = vec![
        finding("wz-x/src/lib.rs", "2:1", "error: wz-x: needs `a`"),
        finding("wz-x/src/b.rs", "9:9", "error[E0433]: cannot find `alloc`"),
        finding("wz-x/src/lib.rs", "3:5", "error: not a guard"),
    ];
    let refused = refusals(&after, &corpus, "");
    ensure(
        refused
            == [finding(
                "wz-x/src/lib.rs",
                "2:1",
                "refused: wz-x: needs `a`",
            )],
        || format!("{refused:?}"),
    )?;
    ensure(refusals(&after[1..], &corpus, "").is_empty(), || {
        "a guard where none fired".to_string()
    })?;
    ensure(
        refusals(&[finding(NOWHERE, NOWHERE, "error: x")], &corpus, "").is_empty(),
        || "a guard nowhere".to_string(),
    )
}

fn rates(items: &[(&str, f64)]) -> BTreeMap<String, f64> {
    items
        .iter()
        .map(|(krate, rate)| (krate.to_string(), *rate))
        .collect()
}

fn repeat(items: &[(&str, usize)]) -> Vec<String> {
    items
        .iter()
        .flat_map(|(krate, n)| std::iter::repeat_n(krate.to_string(), *n))
        .collect()
}

fn case_deal() -> Result<(), String> {
    let dealt =
        |crates: &[String], shards: i64, rates: &BTreeMap<String, f64>| deal(crates, shards, rates);
    let one = rates(&[("a", 1.0), ("b", 1.0), ("c", 1.0)]);
    let got = dealt(&repeat(&[("a", 4), ("b", 4), ("c", 2)]), 2, &one)?;
    ensure(got == [0, 0, 0, 0, 0, 1, 1, 1, 1, 1], || format!("{got:?}"))?;
    let got = dealt(
        &repeat(&[("h", 6), ("l", 2)]),
        2,
        &rates(&[("h", 1.0), ("l", 1.0)]),
    )?;
    ensure(got == [0, 0, 0, 0, 1, 1, 1, 1], || format!("{got:?}"))?;
    let got = dealt(&repeat(&[("x", 1), ("y", 1)]), 2, &BTreeMap::new())?;
    ensure(got == [0, 1], || format!("{got:?}"))?;
    let got = dealt(
        &repeat(&[("z", 4), ("w", 4)]),
        2,
        &rates(&[("z", 0.0), ("w", 0.0)]),
    )?;
    ensure(got == [1, 1, 1, 1, 0, 0, 0, 0], || format!("{got:?}"))?;
    // One configuration's middle is the middle of the line.
    let got = dealt(&repeat(&[("a", 1)]), 3, &rates(&[("a", 5.0)]))?;
    ensure(got == [1], || format!("{got:?}"))?;
    let mixed = repeat(&[("p", 30), ("q", 7), ("r", 2), ("s", 11)]);
    let weights = rates(&[("p", 9.0), ("q", 2.0), ("r", 40.0), ("s", 3.0)]);
    let owner = dealt(&mixed, 4, &weights)?;
    ensure(
        owner == dealt(&mixed, 4, &weights)? && owner.iter().all(|shard| *shard < 4),
        || format!("{owner:?}"),
    )?;
    // `p` heaviest, cut twice; `r` across the last cut; `s` and `q` whole on the last shard.
    let expected: Vec<usize> = repeat(&[
        ("0", 11),
        ("1", 11),
        ("2", 8),
        ("3", 7),
        ("2", 1),
        ("3", 12),
    ])
    .iter()
    .map(|shard| shard.parse().unwrap_or(usize::MAX))
    .collect();
    ensure(owner == expected, || format!("{owner:?}"))?;
    let mut loads = [0.0f64; 4];
    for (krate, shard) in mixed.iter().zip(&owner) {
        loads[*shard] += weights[krate];
    }
    let share = mixed.iter().map(|krate| weights[krate]).sum::<f64>() / 4.0;
    ensure(loads.iter().all(|load| *load <= share + 40.0), || {
        format!("{loads:?}")
    })?;
    for krate in ["p", "q", "r", "s"] {
        let runs: Vec<usize> = mixed
            .iter()
            .zip(&owner)
            .filter(|(name, _)| *name == krate)
            .map(|(_, shard)| *shard)
            .collect();
        let blocks: Vec<usize> = runs
            .iter()
            .enumerate()
            .filter(|(i, shard)| *i == 0 || runs[i - 1] != **shard)
            .map(|(_, shard)| *shard)
            .collect();
        let distinct: BTreeSet<&usize> = blocks.iter().collect();
        ensure(blocks.len() == distinct.len(), || {
            format!("{krate} {runs:?}")
        })?;
    }
    ensure(deal(&["a"], 0, &BTreeMap::new()).is_err(), || {
        "dealt to no shard".to_string()
    })
}

fn case_weights() -> Result<(), String> {
    let read = read_weights("# rates\nwz 7.5\n\nzenoh 2  # cheap\n")?;
    ensure(read == rates(&[("wz", 7.5), ("zenoh", 2.0)]), || {
        format!("{read:?}")
    })?;
    for bad in ["wz\n", "wz x\n", "wz 1 2\n", "wz -1\n", "wz 1\nwz 2\n"] {
        ensure(read_weights(bad).is_err(), || {
            format!("accepted weights {}", py_str(bad))
        })?;
    }
    let logged = [
        "2026-12-02T00:11:48.5874461Z   C1bzr: wz, 2 configuration(s), 91s",
        "  C1bzr: wz, 3 configuration(s), 9s",
        "  C1bzr: zenoh, 0 configuration(s), 0s",
        "  C1bzr: shard 0 of 10: 132 of 1313 configuration(s)",
    ];
    let got = crate_rates(logged);
    ensure(got == rates(&[("wz", 20.0)]), || format!("{got:?}"))
}

/// A shard file's text.
fn shard_text(shard: i64, dealt: &str, findings: &Value) -> String {
    json!({
        "shards": 2, "shard": shard, "only": null, "total": 2, "measured": 1,
        "deal": dealt, "findings": findings,
    })
    .to_string()
}

fn from_texts(texts: &[(String, String)]) -> Result<(Measured, i64, i64), String> {
    let paths: Vec<String> = texts.iter().map(|(path, _)| path.clone()).collect();
    partition(&paths, |path| {
        let text = texts
            .iter()
            .find(|(name, _)| name == path)
            .map(|(_, text)| text.as_str())
            .unwrap_or_default();
        serde_json::from_str(text).map_err(|e| e.to_string())
    })
}

fn case_one_deal() -> Result<(), String> {
    let none = Measured::default().to_json();
    let differ = [
        ("shard-0.json".to_string(), shard_text(0, "d1", &none)),
        ("shard-1.json".to_string(), shard_text(1, "d2", &none)),
    ];
    ensure(from_texts(&differ).is_err(), || {
        "settled two deals as one partition".to_string()
    })?;
    let alike = [
        ("shard-0.json".to_string(), shard_text(0, "d1", &none)),
        ("shard-1.json".to_string(), shard_text(1, "d1", &none)),
    ];
    let (_, total, count) = from_texts(&alike)?;
    ensure((total, count) == (2, 2), || format!("{total} {count}"))
}

fn case_round_trip() -> Result<(), String> {
    let measured = fixture_measured();
    let again = Measured::from_json(&measured.to_json())?;
    ensure(
        again.counts() == measured.counts() && again.seen_in == measured.seen_in,
        || format!("{again:?}"),
    )
}

type Case = (&'static str, fn() -> Result<(), String>);

const CASES: &[Case] = &[
    ("findings", case_findings),
    ("counted by position", case_counted_by_position),
    ("ledger both ways", case_ledger_both_ways),
    ("guard", case_guard),
    ("deal", case_deal),
    ("weights", case_weights),
    ("one deal", case_one_deal),
    ("round trip", case_round_trip),
];

/// The gate.
pub struct ReducedDocs;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ReducedDocs;

impl Gate for ReducedDocs {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/reduced_docs_gate.py")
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

    /// The tree is judged only over a measured partition; the one mode that needs none is the
    /// selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        for (name, case) in CASES {
            if let Err(what) = case() {
                return Report::refused(format!("AssertionError: {name}: {what}"));
            }
        }
        let mut report = Report::default();
        report.out("reduced-docs selftest: OK");
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        run(cx, argv)
    }

    /// The settlement Layer C1bzr and the nightly run over the shard files the measurement wrote,
    /// as a partition that measured the tree's ledger finds them: every finding in the first.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<LaneRun> {
        let ledger = corpus_ledger(&Context::new(crate::gate::this_repository()))
            .expect("the tree's ledger reads");
        let mut measured = Measured::default();
        for ((krate, path, message), count) in &ledger {
            let found: Vec<Finding> = (0..*count)
                .map(|at| (path.clone(), format!("{at}:1"), message.clone()))
                .collect();
            measured.add(krate, "the lane's configuration", &found);
        }
        let findings = [measured.to_json(), Measured::default().to_json()];
        let shards: Vec<String> = (0..2)
            .zip(&findings)
            .map(|(shard, found)| {
                lane_file(
                    scratch,
                    &format!("shard-{shard}.json"),
                    &shard_text(shard, "d", found),
                )
            })
            .collect();
        vec![LaneRun::of(&["settle", &shards[0], &shards[1]])]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use wz_corpus::scratch::TempDir;
    use wz_corpus::Tracer;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "reduced_docs_gate");
    }

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn nowhere() -> Context {
        Context::new(PathBuf::from("/nonexistent"))
    }

    #[test]
    fn reduced_docs_gate_reads_each_error_cargo_printed() {
        assert_eq!(case_findings(), Ok(()));
        assert_eq!(case_counted_by_position(), Ok(()));
    }

    #[test]
    fn reduced_docs_gate_holds_the_ledger_both_ways() {
        assert_eq!(case_ledger_both_ways(), Ok(()));
        assert_eq!(
            read_ledger("a\tb\t1\tm\na\tb\t2\tm\n"),
            Err("ledger line 2 repeats ('a', 'b', 'm')".to_string())
        );
        assert_eq!(
            read_ledger("# x\na\tb\t\u{b2}\tm\n"),
            Err("ledger line 2 is not crate<TAB>path<TAB>count<TAB>message".to_string())
        );
    }

    #[test]
    fn reduced_docs_gate_reads_a_guard_at_its_place() {
        assert_eq!(case_guard(), Ok(()));
        let corpus = Corpus::in_memory([("crates/k/src/lib.rs", "x\n  compile_error!(\"no\");\n")]);
        let found = vec![(
            "k/src/lib.rs".to_string(),
            "0:3".to_string(),
            "error: no".to_string(),
        )];
        // Line 0 is the last line, as Python's index -1 is.
        assert_eq!(refusals(&found, &corpus, "crates").len(), 1);
    }

    #[test]
    fn reduced_docs_gate_deals_by_cutting_the_laid_line() {
        assert_eq!(case_deal(), Ok(()));
    }

    #[test]
    fn reduced_docs_gate_reads_weights_and_rates() {
        assert_eq!(case_weights(), Ok(()));
        assert_eq!(
            read_weights("wz -1\n"),
            Err("line 1: 'wz -1' is malformed or repeats a crate".to_string())
        );
        assert_eq!(
            read_weights("x\nwz\n"),
            Err("line 1: 'x' is not '<crate> <seconds per configuration>'".to_string())
        );
        assert_eq!(
            crate_rates(["C1bzr: a, 3 configuration(s), 1s"]),
            rates(&[("a", 0.3)])
        );
    }

    #[test]
    fn reduced_docs_gate_settles_one_partition_only() {
        assert_eq!(case_one_deal(), Ok(()));
        assert_eq!(case_round_trip(), Ok(()));
        let none = Measured::default().to_json();
        let differ = [
            ("a".to_string(), shard_text(0, "d2", &none)),
            ("b".to_string(), shard_text(1, "d1", &none)),
        ];
        assert_eq!(
            from_texts(&differ).map(|_| ()),
            Err(
                "the files are of different partitions: shards {2}, totals {2}, deals {'d1', 'd2'}"
                    .to_string()
            )
        );
        let repeated = [
            ("a".to_string(), shard_text(0, "d", &none)),
            ("b".to_string(), shard_text(0, "d", &none)),
        ];
        assert_eq!(
            from_texts(&repeated).map(|_| ()),
            Err("b repeats shard 0".to_string())
        );
        let half = [("a".to_string(), shard_text(1, "d", &none))];
        assert_eq!(
            from_texts(&half).map(|_| ()),
            Err("shards [1] are not every shard of 2".to_string())
        );
        let subset = [(
            "a".to_string(),
            r#"{"only": ["wz"], "shard": 0}"#.to_string(),
        )];
        assert_eq!(
            from_texts(&subset).map(|_| ()),
            Err("a measured a subset; only the whole workspace settles".to_string())
        );
        let keyless = [("a".to_string(), r#"{"only": null}"#.to_string())];
        assert_eq!(from_texts(&keyless).map(|_| ()), Err("'shard'".to_string()));
    }

    #[test]
    fn reduced_docs_gate_settles_against_the_ledger() {
        let tracer = Tracer::default();
        let shards = tracer.outside(SHARDS);
        let dir = TempDir::new("wz-verify-reduced-docs-").expect("a scratch directory");
        let measured = fixture_measured();
        let mut paths = Vec::new();
        for shard in 0..2 {
            let path = dir.path.join(format!("shard-{shard}.json"));
            let findings = if shard == 0 {
                measured.to_json()
            } else {
                Measured::default().to_json()
            };
            std::fs::write(&path, shard_text(shard, "d", &findings)).expect("a shard file");
            paths.push(path.display().to_string());
        }
        let counts = measured.counts();
        let exact = settle(shards, &paths, || read_ledger(&format_ledger(&counts)));
        assert_eq!(exact.code, 0, "{}", exact.stderr);
        assert_eq!(
            exact.stdout,
            "  C1bzr: 2 reduced configuration(s) over 2 shard(s) document with exactly the \
             ledger's 3 finding(s) at 4 place(s)\n"
        );
        let low = settle(shards, &paths, || Ok(BTreeMap::new()));
        assert_eq!(low.code, 1);
        assert!(low.stdout.contains(
            "  C1bzr FAIL: 2 where the ledger carries 0: wz-x wz-x/src/a.rs [28:7, 6:76] error: \
             unresolved link to `A`: no item named `A` in scope\n      in all-without-a, \
             all-without-b\n"
        ));
        let printed = print_ledger(shards, &paths);
        assert_eq!((printed.code, printed.stdout), (0, format_ledger(&counts)));
        let gone = dir.path.join("gone.json").display().to_string();
        let missing = settle(shards, std::slice::from_ref(&gone), || Ok(BTreeMap::new()));
        assert_eq!(
            (missing.code, missing.stderr),
            (
                1,
                format!(
                    "  C1bzr FAIL: [Errno 2] No such file or directory: {}\n",
                    py_str(&gone)
                )
            )
        );
        let binary = dir.path.join("binary.json");
        std::fs::write(&binary, b"{\xff}").expect("a shard file");
        let undecodable = print_ledger(shards, &[binary.display().to_string()]);
        assert_eq!(
            undecodable.stderr,
            "reduced-docs: 'utf-8' codec can't decode byte 0xff in position 1: invalid start \
             byte\n"
        );
    }

    #[test]
    fn reduced_docs_gate_selftest_passes() {
        let report = ReducedDocs.main(&nowhere(), &argv(&["--selftest"]));
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (0, "reduced-docs selftest: OK\n")
        );
    }

    /// Red if a subcommand of the script is not one of the port's, or the order differs (argparse
    /// lists them in the order the parser adds them).
    #[test]
    fn reduced_docs_gate_commands_are_the_scripts_subcommands() {
        #[expect(
            clippy::disallowed_methods,
            reason = "the test reads the script this repository keeps, in no run of a gate"
        )]
        let source = std::fs::read_to_string(
            crate::gate::this_repository().join("scripts/lib/reduced_docs_gate.py"),
        )
        .expect("the script");
        let added = regex::Regex::new(r#"commands\.add_parser\("([a-z-]+)"\)"#).expect("a pattern");
        let scripts: Vec<&str> = added
            .captures_iter(&source)
            .map(|m| m.get(1).expect("a name").as_str())
            .collect();
        assert_eq!(scripts, COMMANDS);
    }

    #[test]
    fn reduced_docs_gate_reads_the_top_level_as_argparse() {
        let cx = nowhere();
        let none = ReducedDocs.main(&cx, &[]);
        assert_eq!(
            (none.code, none.stderr),
            (
                2,
                format!(
                    "usage: reduced_docs_gate.py [-h] {} ...\n\
                     reduced_docs_gate.py: error: the following arguments are required: command\n",
                    braced_commands()
                )
            )
        );
        let unknown = ReducedDocs.main(&cx, &argv(&["check"]));
        let choices: Vec<String> = COMMANDS.iter().map(|c| format!("'{c}'")).collect();
        assert!(unknown.stderr.ends_with(&format!(
            "error: argument command: invalid choice: 'check' (choose from {})\n",
            choices.join(", ")
        )));
        let help = ReducedDocs.main(&cx, &argv(&["--he"]));
        assert_eq!(help.code, 0);
        assert!(help
            .stdout
            .ends_with("  -h, --help            show this help message and exit\n"));
        let explicit = ReducedDocs.main(&cx, &argv(&["-hx"]));
        assert!(explicit
            .stderr
            .ends_with("error: argument -h/--help: ignored explicit argument 'x'\n"));
        let extra = ReducedDocs.main(&cx, &argv(&["--x", "settle", "a", "--y"]));
        assert!(extra
            .stderr
            .ends_with("reduced_docs_gate.py: error: unrecognized arguments: --x --y\n"));
        let empty = ReducedDocs.main(&cx, &argv(&["settle"]));
        assert_eq!(
            (empty.code, empty.stderr.as_str()),
            (
                2,
                "usage: reduced_docs_gate.py settle [-h] files [files ...]\n\
                 reduced_docs_gate.py settle: error: the following arguments are required: files\n"
            )
        );
    }

    #[test]
    fn reduced_docs_gate_refuses_its_driving_modes() {
        let cx = nowhere();
        for (args, what) in [
            (&["measure", "--out", "x"][..], "`measure` runs `cargo doc`"),
            (&["parts"][..], "`parts` lists the lane's parts"),
            (
                &["parts", "--members"][..],
                "`parts` lists the lane's parts",
            ),
            (&["weights", "log"][..], "`weights` rewrites"),
            (&["ledger", "--write", "f"][..], "`ledger --write` rewrites"),
        ] {
            let report = ReducedDocs.main(&cx, &argv(args));
            assert_eq!(report.code, 2, "{args:?}");
            assert!(report.stdout.is_empty());
            assert!(report.stderr.starts_with(&format!("reduced-docs: {what}")));
            assert!(report
                .stderr
                .ends_with("run python3 scripts/lib/reduced_docs_gate.py\n"));
            assert_eq!(report.stderr.lines().count(), 1);
        }
        let required = ReducedDocs.main(&cx, &argv(&["measure"]));
        assert!(required
            .stderr
            .ends_with("error: the following arguments are required: --out\n"));
    }
}
