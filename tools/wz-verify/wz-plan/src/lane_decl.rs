// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The lane declaration `scripts/lib/lanes.toml` (`lane_decl.py`) and the one-line TOML reader
//! it is read with (`decl_toml.read_decl_toml`).

use crate::error::Error;
use crate::row_table;
use std::collections::BTreeSet;
use std::sync::OnceLock;
use wz_corpus::glob_regex;
use wz_corpus::py::{self, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

pub const DECL_PATH: &str = "scripts/lib/lanes.toml";
/// Every schema word of the declaration, oldest first, and the keys each one added.
const ADDED: [(&str, &[&str]); 7] = [
    (
        "wz-lanes/1",
        &[
            "id", "fn", "class", "reason", "nondet", "decl", "packages", "legs",
        ],
    ),
    ("wz-lanes/2", &["tier"]),
    ("wz-lanes/3", &["sample", "sample_reason"]),
    ("wz-lanes/4", &["cadence"]),
    ("wz-lanes/5", &["cadence_reason"]),
    ("wz-lanes/6", &["resources", "shards"]),
    ("wz-lanes/7", &[]),
];
/// The keys a schema word took back from the words before it: how many units a lane runs as is
/// what its lister prints (`runci_plan.PARTED_LANES`), never a count of the declaration.
const REMOVED: [(&str, &[&str]); 1] = [("wz-lanes/7", &["shards"])];
pub const SCHEMA: &str = ADDED[ADDED.len() - 1].0;
pub const CLASSES: [&str; 3] = ["D", "E", "S"];
pub const TIERS: [&str; 2] = ["presubmit", "postsubmit"];
/// Which hosted run judges a lane on main: the push run, the change run asked at each commit, or
/// the night alone.
pub const CADENCES: [&str; 3] = ["push", "change", "nightly"];
/// The cadences of `wz-lanes/4`, before the change runs.
const CADENCES_4: [&str; 2] = ["push", "nightly"];
pub const NONDET: [&str; 5] = [
    "wall-clock",
    "host-buffers",
    "scheduler",
    "interfaces",
    "cores",
];
/// An S lane's sample when its entry declares none: (runs, passes), every run must pass.
pub const DEFAULT_SAMPLE: (i64, i64) = (5, 5);
/// The most runs one sample may ask: the stress sample of a quarantine release (RFC 0001 8.3).
pub const MAX_SAMPLE_RUNS: i64 = 60;
/// The most processes and GiB one unit may ask: a whole machine of the fleet's largest.
pub const MAX_PARALLELISM: i64 = 64;
pub const MAX_MEM_GB: i64 = 128;
/// The most shards a `wz-lanes/6` lane could be cut into.
pub const MAX_SHARDS: i64 = 32;

/// `lane_decl._rules`: the keys, the cadences and whether a nightly lane must say why, of the
/// schema word `schema`; the newest word's for a word this reader does not know.
fn rules(schema: Option<&str>) -> (Vec<&'static str>, &'static [&'static str], bool) {
    let at = ADDED
        .iter()
        .position(|(word, _)| Some(*word) == schema)
        .unwrap_or(ADDED.len() - 1);
    let words = &ADDED[..=at];
    let taken: Vec<&str> = REMOVED
        .iter()
        .filter(|(word, _)| words.iter().any(|(w, _)| w == word))
        .flat_map(|(_, k)| k.iter().copied())
        .collect();
    let keys = words
        .iter()
        .flat_map(|(_, k)| k.iter().copied())
        .filter(|k| !taken.contains(k))
        .collect();
    let newest = at == ADDED.len() - 1;
    let cadences: &'static [&'static str] = if newest { &CADENCES } else { &CADENCES_4 };
    (keys, cadences, newest)
}

/// One `[[lane]]` entry that reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaneDecl {
    pub id: String,
    pub fn_: String,
    pub cls: String,
    pub reason: String,
    pub nondet: Vec<String>,
    pub decl: Vec<String>,
    pub packages: Vec<String>,
    pub legs: String,
    /// "" when the entry declares none.
    pub tier: String,
    /// (runs, passes) as the entry declares it; None when it declares none.
    pub sample: Option<(i64, i64)>,
    pub sample_reason: String,
    /// "push" when the entry declares none.
    pub cadence: String,
    /// Why no change run can judge a nightly lane; "" for any other.
    pub cadence_reason: String,
    /// (parallelism, mem_gb) as the entry declares them; None when it declares none.
    pub resources: Option<(i64, i64)>,
}

/// `lane_decl.sample_rule`: the sample an S lane is judged by, what it declares or
/// `DEFAULT_SAMPLE`; None for a D or E lane, whose verdict is one run.
pub fn sample_rule(entry: &LaneDecl) -> Option<(i64, i64)> {
    (entry.cls == "S").then(|| entry.sample.unwrap_or(DEFAULT_SAMPLE))
}

/// `{ runs = <n>, passes = <k> }` and nothing else, as (runs, passes).
fn sample_pair(value: &J) -> Option<(i64, i64)> {
    let J::Dict(items) = value else {
        return None;
    };
    if items.len() != 2 {
        return None;
    }
    let int = |key: &str| match value.get(key) {
        Some(J::Int(n)) => Some(*n),
        _ => None,
    };
    Some((int("runs")?, int("passes")?))
}

/// `lane_decl._resources`: `{ parallelism = <n>, mem_gb = <n> }` and nothing else, each a count
/// in its bound, as (parallelism, mem_gb).
fn resources_pair(value: &J) -> Option<(i64, i64)> {
    let J::Dict(items) = value else {
        return None;
    };
    if items.len() != 2 {
        return None;
    }
    let int = |key: &str| match value.get(key) {
        Some(J::Int(n)) => Some(*n),
        _ => None,
    };
    let (parallelism, mem_gb) = (int("parallelism")?, int("mem_gb")?);
    ((1..=MAX_PARALLELISM).contains(&parallelism) && (1..=MAX_MEM_GB).contains(&mem_gb))
        .then_some((parallelism, mem_gb))
}

const HEADER_KEY: &str = r#"[A-Za-z0-9_-]+|'[^'\n]*'|"[^"\\\n]*""#;

fn header_key(written: &str) -> String {
    if written.starts_with('\'') || written.starts_with('"') {
        written[1..written.len() - 1].to_string()
    } else {
        written.to_string()
    }
}

/// Where the current table is: keys and list positions from the root.
#[derive(Clone, Debug)]
enum Step {
    Key(String),
    Index(usize),
}

fn at<'a>(root: &'a mut J, path: &[Step]) -> &'a mut J {
    let mut node = root;
    for step in path {
        node = match (step, node) {
            (Step::Key(k), J::Dict(items)) => {
                &mut items
                    .iter_mut()
                    .find(|(key, _)| key == k)
                    .expect("a set key")
                    .1
            }
            (Step::Index(i), J::List(items)) => &mut items[*i],
            _ => unreachable!("a table path names what it walked"),
        };
    }
    node
}

fn setdefault(table: &mut J, key: &str, default: J) -> usize {
    let J::Dict(items) = table else {
        unreachable!("a table")
    };
    if let Some(i) = items.iter().position(|(k, _)| k == key) {
        return i;
    }
    items.push((key.to_string(), default));
    items.len() - 1
}

fn is_dict(v: &J) -> bool {
    matches!(v, J::Dict(_))
}

/// `wz_config._string_array_lines`: the strings of the array whose `[` opens on line `opened`
/// (1-based), `first` being what follows the `[` there, and the line of the `]` that closes it:
/// strings parted by commas, as many to a line as the lines hold, the last comma there or not.
fn string_array_lines(
    lines: &[&str],
    opened: usize,
    first: &str,
) -> Result<(Vec<String>, usize), String> {
    static ITEM: OnceLock<Re> = OnceLock::new();
    let item_re = ITEM.get_or_init(|| Re::new(r#"\s*("(?:[^"\\\n]|\\.)*")\s*(,?)"#, pyre::NONE));
    let mut items = vec![];
    let mut parted = true;
    for number in opened..=lines.len() {
        let text = py::strip(if number == opened {
            first
        } else {
            lines[number - 1]
        });
        let mut at = 0;
        while at < text.len() {
            if text[at..].starts_with(']') {
                let after = py::strip(&text[at + 1..]);
                if !after.is_empty() {
                    return Err(format!(
                        "line {number}: something follows the `]` that closes an array: {}",
                        py::py_repr_str(after)
                    ));
                }
                return Ok((items, number));
            }
            let Some(m) = item_re.match_(&text[at..]) else {
                return Err(format!(
                    "line {number}: an element of an array that runs over lines is a string: {}",
                    py::py_repr_str(&text[at..])
                ));
            };
            if !parted {
                return Err(format!(
                    "line {number}: no comma parts this element from the one before it"
                ));
            }
            let item: String = serde_json::from_str(m.g(1)).map_err(|_| {
                format!("line {number}: an element of an array that runs over lines is a string")
            })?;
            items.push(item);
            parted = m.g(2) == ",";
            at += m.end();
            while let Some(c) = text[at..].chars().next().filter(|c| c.is_whitespace()) {
                at += c.len_utf8();
            }
        }
    }
    Err(format!(
        "line {opened}: an array that runs over lines is never closed"
    ))
}

/// `wz_config.BX_PLATFORM`: the platform of bx.toml this tree's runs are (bx RFC 0002, section 7).
pub const BX_PLATFORM: &str = "linux";

/// `wz_config.bx_tools`: the tool tables of a read bx.toml, the Linux platform's in the form of
/// platform tables, the top level's in the shorthand, which is that one platform.
pub fn bx_tools(doc: &J) -> Option<&J> {
    if doc.get("platform").is_some() {
        doc.get("platform")
            .and_then(|p| p.get(BX_PLATFORM))
            .and_then(|p| p.get("tools"))
    } else {
        doc.get("tools")
    }
}

/// `decl_toml.read_decl_toml`: the shapes it reads, refused by line number otherwise.
pub fn read_decl_toml(text: &str) -> Result<J, String> {
    static RES: OnceLock<[Re; 6]> = OnceLock::new();
    let res = RES.get_or_init(|| {
        [
            Re::new(
                &format!(r"\[\[({HEADER_KEY})\]\]|\[({HEADER_KEY})\]"),
                pyre::NONE,
            ),
            Re::new(
                &format!(r"\[((?:{HEADER_KEY})(?:\.(?:{HEADER_KEY}))+)\]"),
                pyre::NONE,
            ),
            Re::new(HEADER_KEY, pyre::NONE),
            Re::new(r"([A-Za-z0-9_-]+)\s*=\s*(.+)", pyre::NONE),
            Re::new(r"'''(?:(?!''').)*'''", pyre::NONE),
            Re::new(r"\{\s*(.*?)\s*\}", pyre::NONE),
        ]
    });
    let [header_re, sub_re, key_re, pair_re, oneline_re, inline_re] = res;
    let kv_re = Re::new(r"\s*([A-Za-z0-9_-]+)\s*=\s*(-?[0-9]+)\s*", pyre::NONE);
    let literal_re = Re::new(r"'[^'\n]*'", pyre::NONE);
    let mut root = J::Dict(vec![]);
    let mut table: Vec<Step> = vec![];
    let lines = py::splitlines(text);
    let mut number = 0;
    while number < lines.len() {
        let raw = lines[number];
        number += 1;
        let line = py::strip(raw);
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(h) = header_re.fullmatch(line) {
            if let Some(name) = h.get(1) {
                let name = header_key(name);
                let i = setdefault(&mut root, &name, J::List(vec![]));
                let J::Dict(items) = &mut root else {
                    unreachable!()
                };
                let J::List(tables) = &mut items[i].1 else {
                    return Err(format!("line {number}: `[[{name}]]` names a key set before it as no array of tables"));
                };
                tables.push(J::Dict(vec![]));
                table = vec![Step::Key(name), Step::Index(tables.len() - 1)];
            } else {
                let name = header_key(h.g(2));
                let i = setdefault(&mut root, &name, J::Dict(vec![]));
                let J::Dict(items) = &root else {
                    unreachable!()
                };
                if !is_dict(&items[i].1) {
                    return Err(format!(
                        "line {number}: `[{name}]` names a key set before it as no table"
                    ));
                }
                table = vec![Step::Key(name)];
            }
            continue;
        }
        if let Some(sub) = sub_re.fullmatch(line) {
            let keys: Vec<String> = key_re
                .finditer(sub.g(1))
                .iter()
                .map(|m| header_key(m.whole()))
                .collect();
            let mut path: Vec<Step> = vec![];
            for (depth, key) in keys[..keys.len() - 1].iter().enumerate() {
                let owner = at(&mut root, &path);
                let i = setdefault(owner, key, J::Dict(vec![]));
                path.push(Step::Key(key.clone()));
                let J::Dict(items) = owner else {
                    unreachable!()
                };
                let node = &items[i].1;
                let ok = match node {
                    J::List(list) => match list.last() {
                        Some(last) if is_dict(last) => {
                            path.push(Step::Index(list.len() - 1));
                            true
                        }
                        _ => false,
                    },
                    J::Dict(_) => true,
                    _ => false,
                };
                if !ok {
                    return Err(format!(
                        "line {number}: `[{}]` names a value at `{}`, not a table or an array of tables",
                        keys.join("."),
                        keys[..=depth].join(".")
                    ));
                }
            }
            let child = keys.last().expect("two keys at least").clone();
            let owner = at(&mut root, &path);
            if owner.get(&child).is_some() {
                return Err(format!(
                    "line {number}: `{child}` of `{}` is set twice",
                    keys[..keys.len() - 1].join(".")
                ));
            }
            owner.set(&child, J::Dict(vec![]));
            path.push(Step::Key(child));
            table = path;
            continue;
        }
        let Some(pair) = pair_re.fullmatch(line) else {
            return Err(format!(
                "line {number}: not a shape this reader knows: {}",
                py::py_repr_str(line)
            ));
        };
        let key = pair.g(1).to_string();
        let rest = pair.g(2);
        let value: J = if rest == "'''" {
            let start = number;
            let mut body: Vec<&str> = vec![];
            while number < lines.len() && lines[number] != "'''" {
                body.push(lines[number]);
                number += 1;
            }
            if number == lines.len() {
                return Err(format!("line {start}: a ''' string is never closed"));
            }
            number += 1;
            J::Str(body.join("\n") + "\n")
        } else if oneline_re.fullmatch(rest).is_some() {
            J::Str(rest[3..rest.len() - 3].to_string())
        } else if rest.starts_with("'''") {
            return Err(format!(
                "line {number}: a ''' string opens a line of its own"
            ));
        } else if literal_re.fullmatch(rest).is_some() {
            J::Str(rest[1..rest.len() - 1].to_string())
        } else if rest.starts_with('{') {
            let bad = || {
                format!("line {number}: an inline table is bare keys to integers, each once, on one line")
            };
            let body = inline_re.fullmatch(rest);
            let entries: Vec<&str> = match &body {
                Some(m) if !m.g(1).is_empty() => m.g(1).split(',').collect(),
                _ => vec![],
            };
            let mut inline = J::Dict(vec![]);
            for entry in entries {
                let Some(kv) = kv_re.fullmatch(entry) else {
                    return Err(bad());
                };
                if inline.get(kv.g(1)).is_some() {
                    return Err(bad());
                }
                let n: i64 = kv.g(2).parse().map_err(|_| bad())?;
                inline.set(kv.g(1), J::Int(n));
            }
            if body.is_none() {
                return Err(bad());
            }
            inline
        } else {
            let parsed: serde_json::Value = match serde_json::from_str(rest) {
                Ok(parsed) => parsed,
                Err(_) if rest.starts_with('[') => {
                    let (items, closed) = string_array_lines(&lines, number, &rest[1..])?;
                    number = closed;
                    serde_json::Value::Array(
                        items.into_iter().map(serde_json::Value::String).collect(),
                    )
                }
                Err(_) => {
                    return Err(format!(
                        "line {number}: value is not a one-line string, integer, boolean or array"
                    ))
                }
            };
            let value = J::from_serde(&parsed);
            let ok = match &parsed {
                serde_json::Value::Bool(_) | serde_json::Value::String(_) => true,
                serde_json::Value::Number(n) => n.is_i64() || n.is_u64(),
                serde_json::Value::Array(items) => {
                    items.iter().all(|x| x.is_string())
                        || (!items.is_empty() && items.iter().all(|x| x.is_i64() || x.is_u64()))
                }
                _ => false,
            };
            if !ok {
                return Err(format!(
                    "line {number}: value is not a string, integer, boolean, string array or integer array"
                ));
            }
            value
        };
        let current = at(&mut root, &table);
        if current.get(&key).is_some() {
            return Err(format!("line {number}: key `{key}` is set twice"));
        }
        current.set(&key, value);
    }
    Ok(root)
}

fn strings(value: &J) -> Option<Vec<String>> {
    match value {
        J::List(items) => items
            .iter()
            .map(|x| x.as_str().filter(|s| !s.is_empty()).map(str::to_string))
            .collect(),
        _ => None,
    }
}

fn is_empty_list(value: &J) -> bool {
    matches!(value, J::List(items) if items.is_empty())
}

/// `lane_decl.parse`: the entries that read, and one finding per breach.
pub fn parse(text: &str) -> (Vec<LaneDecl>, Vec<String>) {
    static RES: OnceLock<[Re; 3]> = OnceLock::new();
    let [id_re, fn_re, package_re] = RES.get_or_init(|| {
        [
            Re::new(r"^[A-Za-z0-9]+$", pyre::NONE),
            Re::new(r"^layer_[a-z0-9_]+$", pyre::NONE),
            Re::new(
                r"^(?:(?P<ws>[A-Za-z0-9_./-]+):)?(?P<name>\*|[A-Za-z0-9_-]+)$",
                pyre::NONE,
            ),
        ]
    });
    let doc = match read_decl_toml(text) {
        Ok(doc) => doc,
        Err(err) => {
            return (
                vec![],
                vec![format!(
                    "FIELD {DECL_PATH}: not a declaration this reader knows: {err}"
                )],
            )
        }
    };
    let mut findings = vec![];
    let schema = doc.get("schema").and_then(J::as_str);
    if schema != Some(SCHEMA) {
        findings.push(format!("FIELD {DECL_PATH}: schema is not {SCHEMA}"));
    }
    let (keys, cadences, reasoned) = rules(schema);
    let raw = match doc.get("lane") {
        Some(J::List(items)) if !items.is_empty() => items.clone(),
        _ => {
            findings.push(format!("FIELD {DECL_PATH}: no [[lane]] entry"));
            return (vec![], findings);
        }
    };
    let mut out = vec![];
    let mut seen: Vec<String> = vec![];
    for (n, entry) in raw.iter().enumerate() {
        let n = n + 1;
        let J::Dict(fields) = entry else {
            findings.push(format!("FIELD {DECL_PATH}: lane #{n} is no table"));
            continue;
        };
        let get = |k: &str| entry.get(k);
        let id = get("id").and_then(J::as_str).map(str::to_string);
        let lane = id.clone().unwrap_or_else(|| format!("#{n}"));
        let mut bad = false;
        if fields.iter().any(|(k, _)| !keys.contains(&k.as_str())) {
            bad = true;
        }
        if !id.as_deref().is_some_and(|i| id_re.match_(i).is_some()) {
            bad = true;
        }
        let fn_ = get("fn").and_then(J::as_str).map(str::to_string);
        if !fn_.as_deref().is_some_and(|f| fn_re.match_(f).is_some()) {
            bad = true;
        }
        let cls = get("class")
            .and_then(J::as_str)
            .filter(|c| CLASSES.contains(c))
            .map(str::to_string);
        if cls.is_none() {
            bad = true;
        }
        let cls_word = cls.clone().unwrap_or_default();
        let reason = match get("reason") {
            None => String::new(),
            Some(J::Str(s)) => s.clone(),
            Some(_) => {
                bad = true;
                String::new()
            }
        };
        if (cls_word == "E" || cls_word == "S") && py::strip(&reason).is_empty() {
            bad = true;
        }
        if cls_word == "D" && !reason.is_empty() {
            bad = true;
        }
        let nondet = match get("nondet") {
            None => vec![],
            Some(v) => match strings(v) {
                Some(s) => s,
                None => {
                    if !is_empty_list(v) {
                        bad = true;
                    }
                    vec![]
                }
            },
        };
        if cls_word == "S" && nondet.is_empty() {
            bad = true;
        }
        if cls_word != "S" && !nondet.is_empty() {
            bad = true;
        }
        if nondet.iter().any(|w| !NONDET.contains(&w.as_str())) {
            bad = true;
        }
        let list_of = |key: &str, bad: &mut bool| match get(key) {
            None => vec![],
            Some(v) => match strings(v) {
                Some(s) => s,
                None => {
                    if !is_empty_list(v) {
                        *bad = true;
                    }
                    vec![]
                }
            },
        };
        let decl = list_of("decl", &mut bad);
        if decl.iter().any(|p| glob_regex(p).is_err()) {
            bad = true;
        }
        let packages = list_of("packages", &mut bad);
        if packages
            .iter()
            .any(|p| package_re.match_(p).is_none() || p == "*")
        {
            bad = true;
        }
        let legs = match get("legs") {
            None => String::new(),
            Some(J::Str(s)) => s.clone(),
            Some(_) => {
                bad = true;
                String::new()
            }
        };
        let tier = match get("tier") {
            None => String::new(),
            Some(J::Str(s)) if s.is_empty() || TIERS.contains(&s.as_str()) => s.clone(),
            Some(_) => {
                bad = true;
                String::new()
            }
        };
        if cls_word == "S" && tier == "presubmit" {
            bad = true;
        }
        let cadence = match get("cadence") {
            None => "push".to_string(),
            Some(J::Str(s)) if cadences.contains(&s.as_str()) => s.clone(),
            Some(_) => {
                bad = true;
                "push".to_string()
            }
        };
        let cadence_reason = match get("cadence_reason") {
            None => String::new(),
            Some(J::Str(s)) => s.clone(),
            Some(_) => {
                bad = true;
                String::new()
            }
        };
        if reasoned && cadence == "nightly" && py::strip(&cadence_reason).is_empty() {
            bad = true;
        }
        if cadence != "nightly" && !cadence_reason.is_empty() {
            bad = true;
        }
        let sample_reason = match get("sample_reason") {
            None => String::new(),
            Some(J::Str(s)) => s.clone(),
            Some(_) => {
                bad = true;
                String::new()
            }
        };
        let sample = match get("sample") {
            None => {
                if !sample_reason.is_empty() {
                    bad = true;
                }
                None
            }
            Some(v) => match sample_pair(v) {
                Some((runs, passes))
                    if cls_word == "S"
                        && (1..=runs).contains(&passes)
                        && runs <= MAX_SAMPLE_RUNS =>
                {
                    if passes < runs && py::strip(&sample_reason).is_empty() {
                        bad = true;
                    }
                    if passes == runs && !sample_reason.is_empty() {
                        bad = true;
                    }
                    Some((runs, passes))
                }
                _ => {
                    bad = true;
                    None
                }
            },
        };
        let resources = match get("resources") {
            None => None,
            Some(v) => {
                let pair = resources_pair(v);
                if pair.is_none() {
                    bad = true;
                }
                pair
            }
        };
        // A `wz-lanes/6` file's shards are held to their rule and read as nothing.
        if keys.contains(&"shards") {
            match get("shards") {
                None => {}
                Some(J::Int(n)) if (2..=MAX_SHARDS).contains(n) => {}
                Some(_) => bad = true,
            }
        }
        if seen.contains(&lane) {
            findings.push(format!("DUPLICATE {DECL_PATH}: lane {lane}"));
            continue;
        }
        seen.push(lane.clone());
        if bad {
            findings.push(format!("FIELD {DECL_PATH}: lane {lane}"));
            continue;
        }
        out.push(LaneDecl {
            id: id.expect("checked"),
            fn_: fn_.expect("checked"),
            cls: cls_word,
            reason,
            nondet,
            decl,
            packages,
            legs,
            tier,
            sample,
            sample_reason,
            cadence,
            cadence_reason,
            resources,
        });
    }
    (out, findings)
}

/// `lane_decl.canonical`: the entry as a lane's key holds it. The tier and the cadence are left
/// out: they say when a lane runs, not what it judges. So is the sample: an S lane's receipts are never reused.
/// So are the resources, which the lane's unit holds.
pub fn canonical(entry: &LaneDecl) -> J {
    J::Dict(vec![
        ("id".into(), J::s(&entry.id)),
        ("fn".into(), J::s(&entry.fn_)),
        ("class".into(), J::s(&entry.cls)),
        ("reason".into(), J::s(&entry.reason)),
        ("nondet".into(), J::strs(entry.nondet.clone())),
        ("decl".into(), J::strs(entry.decl.clone())),
        ("packages".into(), J::strs(entry.packages.clone())),
        ("legs".into(), J::s(&entry.legs)),
    ])
}

/// `lane_decl.leg_packages`: the package of every leg of a table of legs, in key order, as
/// [`row_table::legs`] reads it; of a shell `LEGS=( ... )` table, the table of a tree from
/// before the row tables, in its order. Why where the text is neither, or a shell row has fewer
/// than three fields.
pub fn leg_packages(text: &str) -> Result<Vec<String>, String> {
    static SHELL: OnceLock<Re> = OnceLock::new();
    let shell = SHELL.get_or_init(|| Re::new(r"^LEGS=\($(.*?)^\)$", pyre::MS));
    let Some(m) = shell.search(text) else {
        return Ok(row_table::legs(&row_table::parse(text)?)?
            .into_iter()
            .map(|leg| leg.package)
            .collect());
    };
    let rows = m.g(1).replace("\\\n", "");
    let mut out = vec![];
    for line in py::splitlines(&rows) {
        let row = py::strip(line);
        if !row.starts_with('"') {
            continue;
        }
        let end = row.rfind('"').unwrap_or(0);
        let inner = if end >= 1 { &row[1..end] } else { "" };
        let fields: Vec<&str> = inner.split('|').collect();
        if fields.len() < 3 || fields[0].is_empty() {
            return Err(format!("a LEGS row of fewer than three fields: {row}"));
        }
        out.push(fields[0].to_string());
    }
    Ok(out)
}

/// `lane_decl.unresolved`: what the entry names that the tree does not hold, a line each: a `decl`
/// glob no path matches, a `packages` spec or a leg's package `is_package` refuses, a `legs` that
/// is no table of legs. The lane's key cannot hold what such a name stood for.
pub fn unresolved(
    entry: &LaneDecl,
    tree: &Corpus,
    is_package: &dyn Fn(&str) -> bool,
) -> Result<Vec<String>, Error> {
    let mut out = vec![];
    for pattern in &entry.decl {
        let found = tree
            .glob(pattern)
            .map_err(|e| Error::Uncaught(format!("ValueError: {e}")))?;
        if found.is_empty() {
            out.push(format!("decl glob `{pattern}` matches no tracked path"));
        }
    }
    for spec in entry.packages.iter().filter(|spec| !is_package(spec)) {
        out.push(format!(
            "package `{spec}` is a local package of no workspace"
        ));
    }
    if entry.legs.is_empty() {
        return Ok(out);
    }
    let Some(text) = tree.text(&entry.legs)? else {
        out.push(format!("legs {} is not a tracked file", entry.legs));
        return Ok(out);
    };
    match leg_packages(text) {
        Ok(names) => {
            for name in BTreeSet::from_iter(names).iter().filter(|n| !is_package(n)) {
                out.push(format!(
                    "a row of {} runs `{name}`, a local package of no workspace",
                    entry.legs
                ));
            }
        }
        Err(err) => out.push(format!("legs {}: {err}", entry.legs)),
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = concat!(
        "schema = \"wz-lanes/7\"\n\n",
        "[[lane]]\nid = \"C1\"\nfn = \"layer_c1_x\"\nclass = \"D\"\ntier = \"presubmit\"\npackages = [\"crates:*\"]\n\n",
        "[[lane]]\nid = \"E\"\nfn = \"layer_e_y\"\nclass = \"E\"\nreason = \"zenohd of the machine\"\n",
        "decl = [\"deploy/**\"]\nlegs = \"scripts/lib/t.sh\"\nresources = { parallelism = 8, mem_gb = 8 }\n\n",
        "[[lane]]\nid = \"M\"\nfn = \"layer_m_z\"\nclass = \"S\"\ntier = \"postsubmit\"\nreason = \"multicast\"\nnondet = [\"interfaces\"]\n",
        "sample = { runs = 5, passes = 5 }\ncadence = \"nightly\"\ncadence_reason = \"one run is 5 h (run 1)\"\n",
    );

    fn ids(text: &str) -> Vec<String> {
        parse(text).0.into_iter().map(|e| e.id).collect()
    }

    #[test]
    fn lane_decl_selftest_cases() {
        let (entries, findings) = parse(GOOD);
        assert!(findings.is_empty(), "{findings:?}");
        assert_eq!(ids(GOOD), vec!["C1", "E", "M"]);
        assert_eq!(canonical(&entries[0]).get("decl"), Some(&J::List(vec![])));
        let tiers: Vec<&str> = entries.iter().map(|e| e.tier.as_str()).collect();
        assert_eq!(tiers, vec!["presubmit", "", "postsubmit"]);
        let mut moved = entries[0].clone();
        moved.tier = "postsubmit".to_string();
        assert_eq!(canonical(&entries[0]), canonical(&moved));
        assert_eq!(canonical(&entries[0]).get("tier"), None);
        for (broken, word) in [
            (GOOD.replace("class = \"D\"", "class = \"X\""), "FIELD"),
            (
                GOOD.replace("reason = \"zenohd of the machine\"\n", ""),
                "FIELD",
            ),
            (
                GOOD.replace("class = \"D\"\n", "class = \"D\"\nreason = \"r\"\n"),
                "FIELD",
            ),
            (GOOD.replace("nondet = [\"interfaces\"]\n", ""), "FIELD"),
            (GOOD.replace("\"interfaces\"", "\"weather\""), "FIELD"),
            (
                GOOD.replace("class = \"D\"\n", "class = \"D\"\nnondet = [\"cores\"]\n"),
                "FIELD",
            ),
            (
                GOOD.replace("packages = [\"crates:*\"]", "packages = [\"*\"]"),
                "FIELD",
            ),
            (
                GOOD.replace("decl = [\"deploy/**\"]", "decl = [\"/abs/**\"]"),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "fn = \"layer_c1_x\"\n",
                    "fn = \"layer_c1_x\"\nowner = \"me\"\n",
                ),
                "FIELD",
            ),
            (GOOD.replace("id = \"E\"", "id = \"C1\""), "DUPLICATE"),
            (GOOD.replace("\"wz-lanes/7\"", "\"wz-lanes/4\""), "FIELD"),
            (
                GOOD.replace("mem_gb = 8 }", "mem_gb = 8, disk_gb = 1 }"),
                "FIELD",
            ),
            (GOOD.replace("parallelism = 8, ", ""), "FIELD"),
            (GOOD.replace("parallelism = 8", "parallelism = 0"), "FIELD"),
            (
                GOOD.replace("mem_gb = 8", &format!("mem_gb = {}", MAX_MEM_GB + 1)),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "parallelism = 8",
                    &format!("parallelism = {}", MAX_PARALLELISM + 1),
                ),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "resources = { parallelism = 8, mem_gb = 8 }",
                    "resources = 8",
                ),
                "FIELD",
            ),
            (
                GOOD.replace("mem_gb = 8 }\n", "mem_gb = 8 }\nshards = 3\n"),
                "FIELD",
            ),
            (
                GOOD.replace("cadence_reason = \"one run is 5 h (run 1)\"\n", ""),
                "FIELD",
            ),
            (
                GOOD.replace("cadence = \"nightly\"", "cadence = \"change\""),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "cadence_reason = \"one run is 5 h (run 1)\"",
                    "cadence_reason = 5",
                ),
                "FIELD",
            ),
            (
                GOOD.replace("cadence = \"nightly\"", "cadence = \"weekly\""),
                "FIELD",
            ),
            (
                GOOD.replace("tier = \"presubmit\"", "tier = \"nightly\""),
                "FIELD",
            ),
            (
                GOOD.replace("tier = \"postsubmit\"", "tier = \"presubmit\""),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "class = \"D\"\n",
                    "class = \"D\"\nsample = { runs = 5, passes = 5 }\n",
                ),
                "FIELD",
            ),
            (GOOD.replace("passes = 5 }", "passes = 6 }"), "FIELD"),
            (
                GOOD.replace("runs = 5, passes = 5", "runs = 61, passes = 61"),
                "FIELD",
            ),
            (
                GOOD.replace("runs = 5, passes = 5", "runs = 0, passes = 0"),
                "FIELD",
            ),
            (GOOD.replace("passes = 5 }", "passes = 4 }"), "FIELD"),
            (
                GOOD.replace("passes = 5 }\n", "passes = 5 }\nsample_reason = \"r\"\n"),
                "FIELD",
            ),
            (
                GOOD.replace(
                    "sample = { runs = 5, passes = 5 }\n",
                    "sample_reason = \"r\"\n",
                ),
                "FIELD",
            ),
            (
                GOOD.replace("sample = { runs = 5, passes = 5 }", "sample = 5"),
                "FIELD",
            ),
            (
                GOOD.replace("passes = 5 }", "passes = 5, seed = 1 }"),
                "FIELD",
            ),
        ] {
            let (_, found) = parse(&broken);
            assert!(
                found.iter().any(|f| f.starts_with(word)),
                "{broken}: {found:?}"
            );
        }
        // Red if the declared sample is dropped, a widened one is refused with its reason, or an
        // S lane that declares none is not given DEFAULT_SAMPLE.
        assert_eq!(entries[2].sample, Some((5, 5)));
        assert_eq!(sample_rule(&entries[2]), Some((5, 5)));
        let (widened, found) = parse(&GOOD.replace(
            "passes = 5 }\n",
            "passes = 4 }\nsample_reason = \"one host in five drops multicast\"\n",
        ));
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(widened[2].sample, Some((5, 4)));
        assert!(widened[2].sample_reason.starts_with("one host"));
        let (bare, found) = parse(&GOOD.replace("sample = { runs = 5, passes = 5 }\n", ""));
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(bare[2].sample, None);
        assert_eq!(sample_rule(&bare[2]), Some(DEFAULT_SAMPLE));
        assert_eq!(sample_rule(&entries[0]), None);
        assert_eq!(sample_rule(&entries[1]), None);
        // Red if `canonical` puts the sample in the key.
        assert_eq!(canonical(&entries[2]), canonical(&widened[2]));
        // Red if the declared cadence is dropped, or an absent one is read as anything but push.
        let cadences: Vec<&str> = entries.iter().map(|e| e.cadence.as_str()).collect();
        assert_eq!(cadences, vec!["push", "push", "nightly"]);
        // Red if `canonical` puts the cadence in the key.
        let mut daily = entries[2].clone();
        daily.cadence = "push".to_string();
        assert_eq!(canonical(&entries[2]), canonical(&daily));
        // Red if a lane that gates a landing is refused the change runs: the fleet judges it at
        // the landing whatever the hosted cadence.
        let (gating, found) = parse(&GOOD.replace(
            "tier = \"presubmit\"",
            "tier = \"presubmit\"\ncadence = \"change\"",
        ));
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(
            (gating[0].tier.as_str(), gating[0].cadence.as_str()),
            ("presubmit", "change")
        );
        // Red if a nightly lane's reason is dropped, or put in the key.
        assert!(entries[2].cadence_reason.starts_with("one run is"));
        let mut unexplained = entries[2].clone();
        unexplained.cadence_reason = String::new();
        assert_eq!(canonical(&entries[2]), canonical(&unexplained));
        // Red if the declared resources are dropped, or an entry that declares none is given any.
        let sized: Vec<_> = entries.iter().map(|e| e.resources).collect();
        assert_eq!(sized, vec![None, Some((8, 8)), None]);
        // Red if `canonical` puts them in the key.
        let mut whole = entries[1].clone();
        whole.resources = None;
        assert_eq!(canonical(&entries[1]), canonical(&whole));
        assert_eq!(
            ids(&GOOD.replace("class = \"D\"", "class = \"X\"")),
            vec!["E", "M"]
        );
        let legs = "# legs\n\n\"wz-a:filt:1\" = \"wz-a|hook|filt|\"\n\"wz-a:filt:1 f1\" = \"\"\n\"wz-a:filt:1 f2\" = \"\"\n\"wz-b:f:0\" = \"wz-b|lane|f|\"\n";
        // Red if the legs are read in another form than the row table's, or out of key order.
        assert_eq!(leg_packages(legs).unwrap(), vec!["wz-a", "wz-b"]);
        assert!(leg_packages("# h\n\n\"wz-a:*:0\" = \"wz-a|hook\"\n").is_err());
        assert!(leg_packages("no table\n").is_err());
    }

    /// Red if a glob, a package, a leg table or a leg's package that names nothing is passed over.
    #[test]
    fn lane_decl_unresolved_says_what_the_tree_does_not_hold() {
        let legs =
            "# legs\n\n\"wz-a:filt:1\" = \"wz-a|hook|filt|\"\n\"wz-b:f:0\" = \"wz-b|lane|f|\"\n";
        let tree = Corpus::in_memory([("docs/a.md", "a\n"), ("legs.toml", legs)]);
        let words = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let entry = LaneDecl {
            decl: words(&["docs/**"]),
            packages: words(&[".:wz-a"]),
            legs: "legs.toml".to_string(),
            ..parse(GOOD).0[0].clone()
        };
        let known = |spec: &str| [".:wz-a", "wz-a", "wz-b"].contains(&spec);
        assert_eq!(
            unresolved(&entry, &tree, &known).unwrap(),
            Vec::<String>::new()
        );
        let legs_at = |path: &str| LaneDecl {
            legs: path.to_string(),
            ..entry.clone()
        };
        let globbed = LaneDecl {
            decl: words(&["docs/**", "gone/**"]),
            ..entry.clone()
        };
        let moved = LaneDecl {
            packages: words(&[".:wz-a", "crates:wz-a"]),
            ..entry.clone()
        };
        for (stale, word) in [
            (globbed, "decl glob `gone/**`"),
            (moved, "package `crates:wz-a`"),
            (legs_at("gone.toml"), "legs gone.toml is not"),
            (legs_at("docs/a.md"), "legs docs/a.md: "),
        ] {
            let got = unresolved(&stale, &tree, &known).unwrap();
            assert!(got.len() == 1 && got[0].contains(word), "{got:?}");
        }
        let got = unresolved(&entry, &tree, &|spec| known(spec) && spec != "wz-b").unwrap();
        assert!(got.len() == 1 && got[0].contains("runs `wz-b`"), "{got:?}");
    }

    /// A tree keeps the declaration it was written in; each entry is read by the rules of the
    /// schema word the file states. Red if an older word is read by the newest rules, which
    /// leave out every nightly lane of a wz-lanes/4 tree for want of a reason.
    #[test]
    fn lane_decl_reads_an_older_word_by_its_own_rules() {
        let old4 = GOOD
            .replace("\"wz-lanes/7\"", "\"wz-lanes/4\"")
            .replace("cadence_reason = \"one run is 5 h (run 1)\"\n", "")
            .replace("resources = { parallelism = 8, mem_gb = 8 }\n", "");
        let (past, found) = parse(&old4);
        assert_eq!(
            found,
            vec!["FIELD scripts/lib/lanes.toml: schema is not wz-lanes/7"]
        );
        assert_eq!(ids(&old4), vec!["C1", "E", "M"]);
        assert_eq!(past[2].cadence, "nightly");
        let (entries, _) = parse(GOOD);
        let keys = |e: &[LaneDecl]| e.iter().map(canonical).collect::<Vec<_>>();
        assert_eq!(keys(&past), keys(&entries));
        for broken in [
            old4.replace("cadence = \"nightly\"", "cadence = \"change\""),
            old4.replace(
                "cadence = \"nightly\"",
                "cadence = \"nightly\"\ncadence_reason = \"r\"",
            ),
            old4.replace("\"wz-lanes/4\"", "\"wz-lanes/3\""),
            old4.replace("\"wz-lanes/4\"", "\"wz-lanes/2\"")
                .replace("cadence = \"nightly\"\n", ""),
            old4.replace("\"wz-lanes/4\"", "\"wz-lanes/1\"")
                .replace("cadence = \"nightly\"\n", "")
                .replace("sample = { runs = 5, passes = 5 }\n", ""),
        ] {
            let (got, found) = parse(&broken);
            assert!(!got.iter().any(|e| e.id == "M"), "{broken}");
            assert!(
                found.contains(&"FIELD scripts/lib/lanes.toml: lane M".to_string()),
                "{found:?}"
            );
        }
        let first = concat!(
            "schema = \"wz-lanes/1\"\n\n[[lane]]\nid = \"C1\"\nfn = \"layer_c1_x\"\nclass = \"D\"\npackages = [\"crates:*\"]\n\n",
            "[[lane]]\nid = \"M\"\nfn = \"layer_m_z\"\nclass = \"S\"\nreason = \"multicast\"\nnondet = [\"interfaces\"]\n",
        );
        let (got, found) = parse(first);
        let read: Vec<(&str, &str, &str)> = got
            .iter()
            .map(|e| (e.id.as_str(), e.tier.as_str(), e.cadence.as_str()))
            .collect();
        assert_eq!(read, vec![("C1", "", "push"), ("M", "", "push")]);
        assert_eq!(found.len(), 1);
        // A word this reader does not know is read by the newest rules, and refused.
        let (got, found) = parse(&GOOD.replace("\"wz-lanes/7\"", "\"wz-lanes/9\""));
        assert_eq!(got.len(), 3);
        assert_eq!(
            found,
            vec!["FIELD scripts/lib/lanes.toml: schema is not wz-lanes/7"]
        );
        // Red if a wz-lanes/6 tree's shards are refused or read as anything: the word after it
        // took them back, and a tree before that keys as the newest reads it.
        let old6 = GOOD
            .replace("\"wz-lanes/7\"", "\"wz-lanes/6\"")
            .replace("mem_gb = 8 }\n", "mem_gb = 8 }\nshards = 3\n");
        let (got, found) = parse(&old6);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(keys(&got), keys(&entries));
        // Red if a wz-lanes/6 file's shards are not held to the rule they were written under.
        for value in ["1", "33", "\"3\"", "true"] {
            let broken = old6.replace("shards = 3", &format!("shards = {value}"));
            assert_eq!(ids(&broken), vec!["C1", "M"], "{value}");
        }
        // Red if a wz-lanes/5 tree is read by the newest rules: its lane E would be given keys
        // that word never had.
        let old5 = old6.replace("\"wz-lanes/6\"", "\"wz-lanes/5\"");
        let (_, found) = parse(&old5);
        assert_eq!(ids(&old5), vec!["C1", "M"]);
        assert!(
            found.contains(&"FIELD scripts/lib/lanes.toml: lane E".to_string()),
            "{found:?}"
        );
        let bare5 = old5.replace(
            "resources = { parallelism = 8, mem_gb = 8 }\nshards = 3\n",
            "",
        );
        assert_eq!(ids(&bare5), vec!["C1", "E", "M"]);
    }

    /// The legs a tree from before the row tables names are a shell `LEGS=( ... )` table. Red
    /// if that table is no longer read, which leaves its lane without its legs' packages.
    #[test]
    fn lane_decl_reads_a_shell_legs_table() {
        let shell = "x\nLEGS=(\n    # a comment\n    \"wz-a|hook|f1,\\\n        f2|filt\"\n    \"wz-b|lane||\"\n)\n";
        assert_eq!(leg_packages(shell).unwrap(), vec!["wz-a", "wz-b"]);
        assert!(leg_packages("LEGS=(\n    \"wz-a|hook\"\n)\n").is_err());
        assert!(leg_packages("LEGS=(\n    \"\n)\n").is_err());
    }

    #[test]
    fn lane_decl_toml_reader_refuses_what_it_does_not_know() {
        let doc =
            read_decl_toml("a = 1\n[t]\nb = [\"x\"]\n[[arr]]\nc = true\n[arr.sub]\nd = '''x'''\n")
                .unwrap();
        assert_eq!(doc.get("a"), Some(&J::Int(1)));
        assert_eq!(doc.get("t").and_then(|t| t.get("b")), Some(&J::strs(["x"])));
        let J::List(arr) = doc.get("arr").unwrap() else {
            panic!()
        };
        assert_eq!(arr[0].get("sub").and_then(|s| s.get("d")), Some(&J::s("x")));
        assert!(read_decl_toml("a = 1\na = 2\n").is_err());
        assert!(read_decl_toml("a = 1.5\n").is_err());
        assert!(read_decl_toml("a = \"x\" # c\n").is_err());
        assert!(
            read_decl_toml("w = { a = 1, b = -2 }\n")
                .unwrap()
                .get("w")
                .and_then(|w| w.get("b"))
                == Some(&J::Int(-2))
        );
    }

    /// The shapes bx.toml writes that the floor's reader reads: a one-line literal string (a
    /// tool's `version_pattern`) and an array of strings that runs over lines. Turned red by a
    /// reader that refuses either, which keys every lane by every tool table.
    #[test]
    fn lane_decl_toml_reader_reads_a_literal_string_and_an_array_over_lines() {
        let doc = read_decl_toml(
            "[tools.a]\nversion_pattern = '^A=\"([0-9.]+)\"'\npaths = [\n    \"x\", \"y\",\n    \"z\"\n]\nn = 1\n",
        )
        .unwrap();
        let a = doc.get("tools").and_then(|t| t.get("a")).unwrap();
        assert_eq!(a.get("version_pattern"), Some(&J::s("^A=\"([0-9.]+)\"")));
        assert_eq!(a.get("paths"), Some(&J::strs(["x", "y", "z"])));
        assert_eq!(
            a.get("n"),
            Some(&J::Int(1)),
            "the line after the array is read"
        );
        assert!(read_decl_toml("p = [\"x\" \"y\"]\n").is_err());
        let tabled = read_decl_toml(
            "[platform.linux]\nos = \"linux\"\n[platform.linux.tools.a]\nn = 1\n[platform.windows.tools.b]\nn = 2\n",
        )
        .unwrap();
        assert_eq!(
            bx_tools(&tabled)
                .and_then(|t| t.get("a"))
                .and_then(|a| a.get("n")),
            Some(&J::Int(1)),
            "the form of platform tables holds its tools in the Linux platform's table"
        );
        assert!(bx_tools(&tabled).and_then(|t| t.get("b")).is_none());
        assert_eq!(
            bx_tools(&doc),
            doc.get("tools"),
            "the shorthand holds them at its top level"
        );
        assert!(read_decl_toml("p = [\n\"x\",\n").is_err());
        assert!(read_decl_toml("p = [\n\"x\"\n] y\n").is_err());
        assert!(read_decl_toml("p = 'it''s'\n").is_err());
    }
}
