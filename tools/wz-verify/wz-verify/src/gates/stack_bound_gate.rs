// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `stack-bound`: the stack bound of a fixed-memory image, with the calls through a register
//! followed.
//!
//! The pre-push hook, `scripts/run-ci.sh` and `scripts/kit-lane.sh` (`--list`) run this gate as
//! `scripts/wz-verify.sh stack_bound_gate`, in place of its script's pure modes. `--check` and
//! `--emit` read an ELF a build made, so they stay with the script, which `scripts/kit-lane.sh`
//! calls for them.
//!
//! The port of the static modes of `scripts/lib/stack_bound_gate.py`, whose docstring states the
//! eight things it asserts of an image and what the bound rests on. `--contract` (the rules against
//! the source), `--list` (the images whose row commits a bound) and `--selftest` (every rule driven
//! on a small model) print what the script prints; the analysis and the verdicts are ported whole,
//! since the selftest drives them.
//!
//! Deliberate differences:
//!
//! 1. `--check KEY --elf ELF` and `--emit KEY --elf ELF` are drivers: their work is
//!    `arm-none-eabi-objdump` and `arm-none-eabi-addr2line` over an ELF a build made, which belongs
//!    to the lane that built it. Their argument errors (no key, no `--elf`, a key that is no image
//!    of `stack_frame_gate.IMAGES`) are the script's; past them the port ends with one line naming
//!    the script on stderr, exit 2.
//! 2. The Rust sources an anchor is read in are the corpus's tracked files and those of each
//!    checked-out submodule's own HEAD (`Corpus::submodule`), where the script asks
//!    `git ls-files --recurse-submodules`. A tree the corpus cannot read (a copy with no git) is
//!    walked and read from the disk, as the script reads it.
//! 3. A control that fails prints the two values in Rust's `Debug` form, not Python's `repr`.
//! 4. A contract or budget document that cannot be read or parsed ends the script in a traceback;
//!    here it ends with `stack-bound: FAIL -- <path>: <why>` on stderr, exit 1.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{json, Value};
use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::trace::Outside;
use wz_corpus::{Corpus, Tracer};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::stack_frame_gate::{COLD, IMAGES, POLLED_TASK, REGISTER_CALL};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "a copy of the tree no corpus can read",
        "the checkout of vendor/freertos-kernel",
        "the checkout of vendor/lwip",
        "the checkout of vendor/mbedtls",
        "the checkout of vendor/sce",
        "the checkout of vendor/tf-psa-crypto",
        "the checkout of vendor/zenoh-pico",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &["scripts/lib/stack_bound_gate.py"],
    env: &[],
    outside: &["a copy of the tree no corpus can read"],
};

/// The rules for the calls through a register, relative to the root.
const CONTRACTS: &str = "deploy/stack_call_contracts.json";
const CONTRACTS_NAME: &str = "stack_call_contracts.json";
/// The committed figures of each image, relative to the root.
const BUDGET: &str = "deploy/resource_budget.json";
const BUDGET_NAME: &str = "resource_budget.json";

/// The share of the stack a bound may take: `bound * MARGIN_DEN <= stack * MARGIN_NUM`.
const MARGIN_NUM: i64 = 3;
const MARGIN_DEN: i64 = 4;

/// A stack is sized from the bound it must hold: the bound over three quarters, in units of this.
const STACK_UNIT: i64 = 64;
/// How much above that a stack may be before the bytes it holds idle are a finding.
const STACK_SLACK: i64 = 512;

/// What an absent member reads as.
static NULL: Value = Value::Null;

fn re(pattern: &str) -> Re {
    Re::new(pattern, pyre::NONE)
}

static SITE: LazyLock<Re> = LazyLock::new(|| re(&format!(r"^\s*([0-9a-f]+):\s+{REGISTER_CALL}")));
/// The compiler's own library, which the line table names `/rustc/<commit>/library/...`.
static LIBRARY_PATH: LazyLock<Re> = LazyLock::new(|| re(r"^/rustc/([0-9a-f]{40})/"));

/// A function of an image.
struct Func {
    /// As objdump demangles it.
    name: String,
    /// The same without generic arguments.
    norm: String,
    frame: i64,
    /// Direct calls, to other functions.
    calls: BTreeSet<u64>,
    /// Addresses of its calls by register.
    sites: Vec<u64>,
    /// The sites that are tail calls (`bx rN`): the callee runs at the depth the function was
    /// entered at.
    tails: BTreeSet<u64>,
}

impl Func {
    fn new(name: &str, frame: i64) -> Func {
        Func {
            name: name.to_string(),
            norm: name.to_string(),
            frame,
            calls: BTreeSet::new(),
            sites: Vec::new(),
            tails: BTreeSet::new(),
        }
    }
}

/// The source file and line of a call; line none for line 0.
type Where = (String, Option<i64>);
/// The text of a line of the source, or none when this machine does not hold it.
type SourceText = Box<dyn Fn(&str, Option<i64>) -> Option<String>>;

/// The model of an image.
struct Model {
    funcs: BTreeMap<u64, Func>,
    /// The functions whose address the image holds, by norm name.
    taken: BTreeMap<u64, String>,
    /// The four functions of the executor's `RawWakerVTable`.
    waker: BTreeSet<u64>,
    /// A call by register: its source file and line.
    places: BTreeMap<u64, Where>,
    entry: String,
    text: SourceText,
}

/// The name without generic arguments; `<A<B> as T>::m` keeps its qualified-path brackets.
fn norm(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let n = chars.len();
    let mut out: Vec<char> = Vec::new();
    let mut i = 0;
    while i < n {
        let ch = chars[i];
        if ch == '<' {
            let prev = if i > 0 { chars[i - 1] } else { ' ' };
            let (mut depth, mut j) = (1i64, i + 1);
            while j < n && depth != 0 {
                depth += i64::from(chars[j] == '<') - i64::from(chars[j] == '>');
                j += 1;
            }
            let inner: String = chars[i + 1..(j - 1).max(i + 1)].iter().collect();
            if py::is_alnum(prev) || "_>:#}".contains(prev) {
                if prev == ':' && out.ends_with(&[':', ':']) {
                    // The turbofish `::<..>` goes whole.
                    out.truncate(out.len() - 2);
                }
                i = j;
                continue;
            }
            out.push('<');
            out.extend(norm(&inner).chars());
            out.push('>');
            i = j;
            continue;
        }
        out.push(ch);
        i += 1;
    }
    out.into_iter().collect()
}

/// Each call on a row of line 0, at the first of the instructions before it with a line.
fn place_line_zero(
    out: &BTreeMap<u64, Where>,
    before: &BTreeMap<u64, Vec<u64>>,
    earlier: &BTreeMap<u64, Where>,
) -> BTreeMap<u64, Where> {
    let mut placed = out.clone();
    for (a, (_, line)) in out {
        if line.is_some() {
            continue;
        }
        for b in before.get(a).map_or(&[][..], Vec::as_slice) {
            if let Some(found) = earlier.get(b).filter(|f| f.1.is_some()) {
                placed.insert(*a, found.clone());
                break;
            }
        }
    }
    placed
}

/// What the analysis finds in an image.
#[derive(Default)]
struct Analysis {
    /// Rule id: its sites in the functions reached.
    claims: BTreeMap<String, usize>,
    /// (function, where)
    unclaimed: Vec<(String, String)>,
    /// Rules that name nobody but are used.
    empty_rules: Vec<String>,
    /// A NONE rule whose premise has failed.
    premises: Vec<String>,
    /// Cycles the contract does not declare.
    cycles: Vec<(String, String)>,
    bound: i64,
    chain: Vec<(i64, String)>,
    /// Each rule's sites in the functions reached: (function, `file:line`, the source of the line).
    claimed: BTreeMap<String, Vec<(String, String, String)>>,
    /// The compiler commits of the library rules' sites that are not the commit the contract pins.
    drift: BTreeSet<String>,
}

/// `where["key"]` of a JSON object, none when absent.
fn field<'v>(value: &'v Value, key: &str) -> Option<&'v Value> {
    value.as_object().and_then(|o| o.get(key))
}

fn text_of(value: Option<&Value>) -> &str {
    value.and_then(Value::as_str).unwrap_or("")
}

/// Python's truth of a JSON value.
fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

/// Python's `str` of a JSON value.
fn shown(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => "None".to_string(),
        Some(Value::Bool(true)) => "True".to_string(),
        Some(Value::Bool(false)) => "False".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

fn int_of(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => py::int(s).unwrap_or(0),
        _ => 0,
    }
}

fn rules_of(contract: &Value) -> &[Value] {
    field(contract, "rules")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The first rule that claims a call by register.
fn match_rule<'c>(
    rules: &'c [Value],
    func: &Func,
    place: Option<&Where>,
    text: &SourceText,
    libraries: Option<&Value>,
    drift: &mut BTreeSet<String>,
) -> Option<&'c Value> {
    for rule in rules {
        let w = field(rule, "where");
        let w = w.unwrap_or(&NULL);
        if let Some(function) = field(w, "function") {
            if re(text_of(Some(function))).search(&func.norm).is_some() {
                return Some(rule);
            }
        } else if let Some((path, line)) = place {
            if !path.ends_with(text_of(field(w, "file"))) {
                continue;
            }
            if let Some(anchor) = field(w, "anchor") {
                if text(path, *line).is_some_and(|source| source.contains(text_of(Some(anchor)))) {
                    return Some(rule);
                }
                continue;
            }
            let wanted = field(w, "line").filter(|l| !l.is_null());
            let Some(wanted) = wanted else {
                return Some(rule);
            };
            if wanted.as_i64() != *line || line.is_none() {
                continue;
            }
            if let (Some(library), Some(libraries)) = (field(w, "library"), libraries) {
                let lib = LIBRARY_PATH.match_(path);
                let pinned = field(libraries, text_of(Some(library)));
                if let Some(lib) = lib {
                    if truthy(pinned) && lib.g(1) != text_of(pinned) {
                        drift.insert(lib.g(1).to_string());
                        continue;
                    }
                }
            }
            return Some(rule);
        }
    }
    None
}

/// The deepest path from a function, as the analysis walks it.
struct Walk<'a> {
    model: &'a Model,
    edges: &'a BTreeMap<u64, BTreeSet<u64>>,
    tail_only: &'a BTreeMap<u64, BTreeSet<u64>>,
    cold: &'a BTreeSet<u64>,
    recursion: &'a [(Re, i64)],
    memo: BTreeMap<u64, (i64, Vec<u64>)>,
    /// Functions whose deepest path leaves by a tail call: no frame on it.
    tail_entered: BTreeSet<u64>,
    stack: Vec<u64>,
    cycles: BTreeSet<(u64, u64)>,
}

impl Walk<'_> {
    fn depth_of(&self, s: u64) -> Option<i64> {
        let func = self.model.funcs.get(&s)?;
        self.recursion
            .iter()
            .find(|(rx, _)| rx.search(&func.norm).is_some())
            .map(|(_, depth)| *depth)
    }

    fn frame(&self, s: u64) -> i64 {
        self.model.funcs.get(&s).map_or(0, |f| f.frame)
    }

    fn deepest(&mut self, s: u64) -> (i64, Vec<u64>) {
        if let Some(found) = self.memo.get(&s) {
            return found.clone();
        }
        self.stack.push(s);
        let mut best: (i64, Vec<u64>) = (0, Vec::new());
        let mut best_tail: (i64, Vec<u64>) = (0, Vec::new());
        let empty = BTreeSet::new();
        let edges = self.edges.get(&s).unwrap_or(&empty);
        for &t in edges {
            if self.cold.contains(&t) {
                continue;
            }
            if self.stack.contains(&t) {
                if self.depth_of(t).is_none() {
                    self.cycles.insert((s, t));
                }
                continue;
            }
            let below = self.deepest(t);
            if self.tail_only.get(&s).is_some_and(|only| only.contains(&t)) {
                if below.0 > best_tail.0 {
                    best_tail = below;
                }
            } else if below.0 > best.0 {
                best = below;
            }
        }
        self.stack.pop();
        let mult = self.depth_of(s).filter(|d| *d != 0).unwrap_or(1);
        let called = self.frame(s) * mult + best.0;
        let found = if best_tail.0 > called {
            // The tail callee is deeper than anything under the frame: the frame is gone by then.
            self.tail_entered.insert(s);
            (best_tail.0, [vec![s], best_tail.1].concat())
        } else {
            (called, [vec![s], best.1].concat())
        };
        self.memo.insert(s, found.clone());
        found
    }
}

fn analyse(model: &Model, contract: &Value) -> Analysis {
    let rules = rules_of(contract);
    let mut res = Analysis::default();
    let cold_rx: Vec<Re> = field(contract, "cold")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|c| re(text_of(Some(c))))
        .collect();
    let cold: BTreeSet<u64> = model
        .funcs
        .iter()
        .filter(|(_, f)| {
            COLD.search(&f.name).is_some() || cold_rx.iter().any(|c| c.search(&f.norm).is_some())
        })
        .map(|(s, _)| *s)
        .collect();
    let recursion: Vec<(Re, i64)> = field(contract, "recursion")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .map(|r| (re(text_of(field(r, "function"))), int_of(field(r, "depth"))))
        .collect();

    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut edges: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let mut claimed_by: BTreeMap<u64, Vec<&Value>> = BTreeMap::new();
    let mut claimed_at: BTreeMap<u64, Vec<(String, String, String)>> = BTreeMap::new();
    let mut unclaimed: BTreeMap<u64, Vec<String>> = BTreeMap::new();
    let mut empty: BTreeSet<String> = BTreeSet::new();
    let libraries = field(contract, "libraries");
    let mut tail_only: BTreeMap<u64, BTreeSet<u64>> = BTreeMap::new();
    let place_text = |place: Option<&Where>| match place {
        Some((path, line)) => format!(
            "{}:{}",
            path.rsplit('/').next().unwrap_or(path),
            line.map_or("None".to_string(), |l| l.to_string())
        ),
        None => "no line".to_string(),
    };
    for (&start, func) in &model.funcs {
        let mut out: BTreeSet<u64> = func.calls.clone();
        let mut tailed: BTreeSet<u64> = BTreeSet::new();
        for addr in &func.sites {
            let place = model.places.get(addr);
            let Some(rule) = match_rule(rules, func, place, &model.text, libraries, &mut res.drift)
            else {
                unclaimed.entry(start).or_default().push(place_text(place));
                continue;
            };
            let id = text_of(field(rule, "id")).to_string();
            used.insert(id.clone());
            claimed_by.entry(start).or_default().push(rule);
            let source = place
                .and_then(|(path, line)| (model.text)(path, *line))
                .map_or(String::new(), |s| py::strip(&s).to_string());
            claimed_at.entry(start).or_default().push((
                func.norm.clone(),
                place_text(place),
                source,
            ));
            let callees = text_of(field(rule, "callees"));
            if callees == "NONE" {
                continue;
            }
            let got: BTreeSet<u64> = match callees {
                "WAKER" => model.waker.clone(),
                "TRAIT_METHODS" => model
                    .taken
                    .iter()
                    .filter(|(_, n)| n.starts_with('<') && n.contains(" as "))
                    .map(|(a, _)| *a)
                    .collect(),
                _ => {
                    let rx = re(callees);
                    model
                        .taken
                        .iter()
                        .filter(|(_, n)| rx.search(n).is_some())
                        .map(|(a, _)| *a)
                        .collect()
                }
            };
            if got.is_empty() {
                empty.insert(id);
            }
            if func.tails.contains(addr) {
                tailed.extend(got);
            } else {
                out.extend(got);
            }
        }
        // A callee reached only by a tail call runs where the function was entered; one the function
        // also calls is on top of its frame, the deeper of the two.
        tail_only.insert(start, tailed.difference(&out).copied().collect());
        edges.insert(start, out.union(&tailed).copied().collect());
    }

    let mut root: Option<u64> = None;
    for (&s, f) in &model.funcs {
        if f.name.contains(model.entry.as_str())
            && f.frame > 0
            && root.is_none_or(|r| f.frame > model.funcs[&r].frame)
        {
            root = Some(s);
        }
    }
    let Some(root) = root else {
        res.unclaimed.push((
            model.entry.clone(),
            "the entry function is not in the image".to_string(),
        ));
        return res;
    };
    let tasks: Vec<u64> = model
        .funcs
        .iter()
        .filter(|(_, f)| f.name.contains(POLLED_TASK) && f.frame > 0)
        .map(|(s, _)| *s)
        .collect();

    let mut reach: BTreeSet<u64> = BTreeSet::new();
    let mut todo: Vec<u64> = std::iter::once(root).chain(tasks.iter().copied()).collect();
    while let Some(s) = todo.pop() {
        if reach.contains(&s) || cold.contains(&s) {
            continue;
        }
        reach.insert(s);
        if let Some(next) = edges.get(&s) {
            todo.extend(next.iter().copied());
        }
    }

    for s in &reach {
        for w in unclaimed.get(s).map_or(&[][..], Vec::as_slice) {
            res.unclaimed.push((model.funcs[s].norm.clone(), w.clone()));
        }
        let rules_here = claimed_by.get(s).map_or(&[][..], Vec::as_slice);
        let sites_here = claimed_at.get(s).map_or(&[][..], Vec::as_slice);
        for (r, site) in rules_here.iter().zip(sites_here) {
            let id = text_of(field(r, "id")).to_string();
            *res.claims.entry(id.clone()).or_default() += 1;
            res.claimed.entry(id).or_default().push(site.clone());
        }
    }
    for rule_id in &empty {
        let used_in_reach = reach.iter().any(|s| {
            claimed_by
                .get(s)
                .is_some_and(|rs| rs.iter().any(|r| text_of(field(r, "id")) == rule_id))
        });
        if used_in_reach {
            res.empty_rules.push(rule_id.clone());
        }
    }
    for rule in rules {
        if text_of(field(rule, "callees")) != "NONE" {
            continue;
        }
        let id = text_of(field(rule, "id"));
        if truthy(field(rule, "absent")) {
            let absent = text_of(field(rule, "absent"));
            let rx = re(absent);
            if model.taken.values().any(|n| rx.search(n).is_some()) {
                res.premises.push(format!(
                    "{id}: the image holds a function matching `{absent}`"
                ));
            }
        }
        if truthy(field(rule, "absent_reached")) {
            let absent = text_of(field(rule, "absent_reached"));
            let rx = re(absent);
            if reach
                .iter()
                .any(|s| rx.search(&model.funcs[s].norm).is_some())
            {
                res.premises.push(format!(
                    "{id}: the bound reaches a function matching `{absent}`"
                ));
            }
        }
    }

    let mut walk = Walk {
        model,
        edges: &edges,
        tail_only: &tail_only,
        cold: &cold,
        recursion: &recursion,
        memo: BTreeMap::new(),
        tail_entered: BTreeSet::new(),
        stack: Vec::new(),
        cycles: BTreeSet::new(),
    };
    let (mut total, mut path) = walk.deepest(root);
    for &task in &tasks {
        let (below_total, below_path) = walk.deepest(task);
        if walk.frame(root) + below_total > total {
            total = walk.frame(root) + below_total;
            path = [vec![root], below_path].concat();
        }
    }
    let mut chain: Vec<(i64, String)> = path
        .iter()
        .map(|s| {
            let f = &model.funcs[s];
            if walk.tail_entered.contains(s) {
                (
                    0,
                    format!("{} (left by a tail call, its frame popped)", f.norm),
                )
            } else {
                (f.frame, f.norm.clone())
            }
        })
        .collect();
    // What the thread's stack holds beneath the entry function the bound is rooted at: the
    // kernel's frames that run it (the contract names them) and what sits at the top of the
    // stack before them.
    let below = field(contract, "thread_entry");
    if truthy(below) {
        let below = below.unwrap_or(&NULL);
        let mut by_name: BTreeMap<&str, &Func> = BTreeMap::new();
        for f in model.funcs.values() {
            by_name.insert(f.name.as_str(), f);
        }
        let frames: Vec<&str> = field(below, "frames")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .map(|n| text_of(Some(n)))
            .collect();
        for n in &frames {
            if !by_name.contains_key(n) {
                res.unclaimed.push((
                    (*n).to_string(),
                    "a thread-entry function of the contract is not in the image".to_string(),
                ));
            }
        }
        let mut prefix: Vec<(i64, String)> = frames
            .iter()
            .filter_map(|n| by_name.get(n).map(|f| (f.frame, f.norm.clone())))
            .collect();
        let extra = int_of(field(below, "extra"));
        if extra != 0 {
            prefix.push((
                extra,
                "(the thread-local storage and the alignment at the top of the stack)".to_string(),
            ));
        }
        total += prefix.iter().map(|(frame, _)| frame).sum::<i64>();
        prefix.extend(chain);
        chain = prefix;
    }
    res.bound = total;
    res.chain = chain;
    let mut cycles: Vec<(String, String)> = walk
        .cycles
        .iter()
        .map(|(a, b)| (model.funcs[a].norm.clone(), model.funcs[b].norm.clone()))
        .collect();
    cycles.sort();
    res.cycles = cycles;
    res
}

/// The smallest stack, in units of `STACK_UNIT`, that keeps the bound within three quarters of it.
fn derived_stack(bound: i64) -> i64 {
    let need = -((-bound * MARGIN_DEN).div_euclid(MARGIN_NUM));
    -((-need).div_euclid(STACK_UNIT)) * STACK_UNIT
}

/// A tree no corpus can read: its files are read from the disk.
const COPY: &str = "a copy of the tree no corpus can read";

/// The directories a walk of a tree with no git leaves out: a build's, git's and node's.
const NOT_SOURCE: [&str; 3] = ["target", ".git", "node_modules"];

/// The Rust sources under `root`, as sorted paths from it, the directories of `NOT_SOURCE` left
/// out: how a copy of a tree with no repository to ask is read.
fn walked_sources((root, copy): (&Path, Outside<'_>)) -> Vec<String> {
    let mut walked = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        let Ok(entries) = copy.read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if !NOT_SOURCE.contains(&name.as_str()) {
                    pending.push(path);
                }
            } else if name.ends_with(".rs") {
                if let Ok(rel) = path.strip_prefix(root) {
                    let parts: Vec<String> = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    walked.push(parts.join("/"));
                }
            }
        }
    }
    walked.sort();
    walked
}

/// Where a rule's anchor is read: the tree, a copy of one with no git, or the list of sources a
/// test names.
struct Sources<'c> {
    corpus: Option<&'c Corpus>,
    /// The top of a tree the corpus cannot read, walked and read from the disk by its reader.
    copy: Option<(&'c Path, Outside<'c>)>,
    tracked: Option<Vec<String>>,
}

impl<'c> Sources<'c> {
    /// The tree of `cx`: its corpus, or the disk under its root when no corpus can be read.
    fn of(cx: &'c Context) -> Self {
        match cx.corpus() {
            Ok(corpus) => Sources::of_corpus(corpus),
            Err(_) => Sources {
                corpus: None,
                copy: Some((cx.root(), cx.tracer().outside(COPY))),
                tracked: None,
            },
        }
    }

    /// The tree a corpus reads.
    fn of_corpus(corpus: &'c Corpus) -> Self {
        Sources {
            corpus: Some(corpus),
            copy: None,
            tracked: None,
        }
    }

    /// The text of a file of the tree; none when it is no file.
    fn text(&self, path: &str) -> Result<Option<String>, String> {
        if let Some(corpus) = self.corpus {
            return corpus
                .text(path)
                .map(|t| t.map(str::to_string))
                .map_err(|e| e.to_string());
        }
        let Some((root, copy)) = self.copy else {
            return Ok(None);
        };
        let file = root.join(path);
        if !copy.is_file(&file) {
            return Ok(None);
        }
        copy.read(&file)
            .map(|bytes| Some(py::universal_newlines(&String::from_utf8_lossy(&bytes))))
            .map_err(|e| e.to_string())
    }

    /// The Rust sources of the repository and of its checked-out submodules, as paths from the
    /// root.
    fn tracked(&self) -> Vec<String> {
        if let Some(tracked) = &self.tracked {
            return tracked.clone();
        }
        let Some(corpus) = self.corpus else {
            return self.copy.map(walked_sources).unwrap_or_default();
        };
        let mut out: Vec<String> = corpus
            .files()
            .iter()
            .map(|f| f.path().to_string())
            .filter(|p| p.ends_with(".rs"))
            .collect();
        for path in corpus.gitlinks().keys() {
            if let Ok(Some(sub)) = corpus.submodule(path) {
                out.extend(
                    sub.files()
                        .iter()
                        .filter(|f| f.path().ends_with(".rs"))
                        .map(|f| format!("{path}/{}", f.path())),
                );
            }
        }
        out.sort();
        out
    }

    /// The lines of a tracked source; empty when it is no file.
    fn lines(&self, path: &str) -> Vec<String> {
        let Some(corpus) = self.corpus else {
            let text = self.text(path).ok().flatten().unwrap_or_default();
            return py::splitlines(&text)
                .into_iter()
                .map(str::to_string)
                .collect();
        };
        let text = match corpus.text(path) {
            Ok(Some(text)) => Some(text.to_string()),
            _ => corpus.gitlinks().keys().find_map(|sub_path| {
                let rest = path.strip_prefix(&format!("{sub_path}/"))?;
                let sub = corpus.submodule(sub_path).ok().flatten()?;
                sub.text(rest).ok().flatten().map(str::to_string)
            }),
        };
        text.map_or_else(Vec::new, |t| {
            py::splitlines(&t).into_iter().map(str::to_string).collect()
        })
    }
}

/// What is wrong with the contract itself, with no image.
fn contract_problems(contract: &Value, sources: &Sources) -> Vec<String> {
    let mut bad = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let libraries = field(contract, "libraries");
    let mut files: Option<Vec<String>> = None;
    let mut cache: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for rule in rules_of(contract) {
        let rid = text_of(field(rule, "id"));
        let w = field(rule, "where").unwrap_or(&NULL);
        if seen.contains(rid) {
            bad.push(format!("rule id `{rid}` is used twice"));
        }
        seen.insert(rid.to_string());
        let file = text_of(field(w, "file"));
        if let Some(line) = field(w, "line") {
            if field(w, "anchor").is_some() {
                bad.push(format!(
                    "rule `{rid}` names its site by a line and an anchor: it is the anchor"
                ));
            } else if let Some(library) = field(w, "library") {
                let library = text_of(Some(library));
                if field(libraries.unwrap_or(&NULL), library).is_none() {
                    bad.push(format!(
                        "rule `{rid}` is a position in the library `{library}`, which `libraries` \
                         does not pin"
                    ));
                }
            } else {
                bad.push(format!(
                    "rule `{rid}` names its site by line {} of {file}, a position in a file of this \
                     repository that moves whenever a line is added above it: name the call by \
                     `anchor`, a fragment of its source line (`library` is for a file this \
                     repository does not hold)",
                    shown(Some(line))
                ));
            }
        }
        if field(w, "library").is_some() && field(w, "line").is_none() {
            bad.push(format!("rule `{rid}` names a library and no line"));
        }
        if let Some(anchor) = field(w, "anchor") {
            let anchor = text_of(Some(anchor));
            if py::strip(anchor).is_empty() {
                bad.push(format!("rule `{rid}` has an empty anchor"));
                continue;
            }
            let files = files.get_or_insert_with(|| sources.tracked());
            let suffix = format!("/{file}");
            let found: Vec<&String> = files
                .iter()
                .filter(|p| format!("/{p}").ends_with(&suffix))
                .collect();
            if found.is_empty() {
                bad.push(format!(
                    "rule `{rid}` anchors in {file}, which no source of the repository is"
                ));
                continue;
            }
            let mut held = false;
            for p in found {
                let lines = cache.entry(p.clone()).or_insert_with(|| sources.lines(p));
                if lines.iter().any(|text| text.contains(anchor)) {
                    held = true;
                    break;
                }
            }
            if !held {
                bad.push(format!(
                    "rule `{rid}` anchors on `{anchor}`, which no line of {file} holds: the call it \
                     names was changed or removed, so read the rule against the code and move the \
                     anchor"
                ));
            }
        }
    }
    bad
}

/// What is wrong with an image's bound, one sentence each; empty when nothing is.
fn verdicts(
    res: &Analysis,
    key: &str,
    bound_row: Option<i64>,
    peak: Option<i64>,
    stack: i64,
    contract: Option<&Value>,
    sources: &Sources,
) -> Vec<String> {
    let mut bad = Vec::new();
    let none = json!({});
    let c = contract.unwrap_or(&none);
    let pins = field(c, "site_pins").unwrap_or(&NULL);
    for rule in rules_of(c) {
        let w = field(rule, "where").unwrap_or(&NULL);
        if field(w, "line").is_some() || field(w, "anchor").is_some() {
            continue;
        }
        let id = text_of(field(rule, "id"));
        let n = res.claims.get(id).copied().unwrap_or(0);
        let pinned = field(pins, id)
            .and_then(|p| field(p, key))
            .filter(|p| !p.is_null());
        match pinned {
            None if n > 0 => bad.push(format!(
                "rule `{id}` has no line and claims {n} call(s) in {key}; pin them in `site_pins`"
            )),
            Some(p) if p.as_i64() != i64::try_from(n).ok() => bad.push(format!(
                "rule `{id}` claims {n} call(s) through a register in {key} and pins {}: read the \
                 new ones against its callees, then move the pin",
                shown(Some(p))
            )),
            _ => {}
        }
    }
    if let Some(contract) = contract {
        bad.extend(contract_problems(contract, sources));
    }
    let pinned_rustc = field(c, "libraries").and_then(|l| field(l, "rustc"));
    for commit in &res.drift {
        bad.push(format!(
            "the image holds the compiler library of rustc commit {commit}, and {CONTRACTS_NAME} \
             pins the lines of {}: read the library rules against the new library and move \
             `libraries.rustc` in the commit that moves the toolchain",
            shown(pinned_rustc)
        ));
    }
    for (func, place) in res.unclaimed.iter().take(12) {
        bad.push(format!(
            "`{func}` calls through a register at {place} and no rule of {CONTRACTS_NAME} claims \
             the site"
        ));
    }
    if res.unclaimed.len() > 12 {
        bad.push(format!(
            "... and {} more unclaimed call(s) through a register",
            res.unclaimed.len() - 12
        ));
    }
    for rule_id in &res.empty_rules {
        bad.push(format!(
            "rule `{rule_id}` names no function the image holds, and a site uses it: say NONE and \
             why, or fix the rule"
        ));
    }
    bad.extend(
        res.premises
            .iter()
            .map(|p| format!("premise of a NONE rule is false -- {p}")),
    );
    for (a, b) in &res.cycles {
        bad.push(format!(
            "a cycle `{a}` -> `{b}` that the contract does not declare as recursion"
        ));
    }
    match bound_row {
        None => bad.push(format!(
            "{BUDGET_NAME} has no `static_bound_bytes` for {key}; the bound reads {}",
            res.bound
        )),
        Some(row) if row != res.bound => bad.push(format!(
            "the bound reads {} bytes and {BUDGET_NAME} holds {row} for {key}: a change that moves \
             the bound moves the row in the same commit",
            res.bound
        )),
        Some(_) => {}
    }
    if res.bound * MARGIN_DEN > stack * MARGIN_NUM {
        bad.push(format!(
            "the bound {} is over {MARGIN_NUM}/{MARGIN_DEN} of the {stack}-byte stack ({})",
            res.bound,
            (stack * MARGIN_NUM).div_euclid(MARGIN_DEN)
        ));
    }
    let want = derived_stack(res.bound);
    if stack > want + STACK_SLACK {
        bad.push(format!(
            "the stack of {key} is {stack} bytes and its bound needs {want}: the overlay holds {} \
             bytes more than the {STACK_SLACK} of slack allowed; set it to {want}",
            stack - want
        ));
    }
    if let Some(peak) = peak.filter(|p| *p > res.bound) {
        bad.push(format!(
            "the kit measured a stack peak of {peak} bytes, above the bound {}: the model has a \
             hole, and a bound the measurement exceeds is not a bound",
            res.bound
        ));
    }
    bad
}

/// A JSON document of the tree.
fn document(sources: &Sources, path: &str) -> Result<Value, String> {
    let text = match sources.text(path) {
        Ok(Some(text)) => text,
        Ok(None) => return Err(format!("{path}: not a file of the tree")),
        Err(e) => return Err(format!("{path}: {e}")),
    };
    py::json_loads(text.as_bytes()).map_err(|e| format!("{path}: {e}"))
}

fn contract_mode(sources: &Sources) -> Report {
    let contract = match document(sources, CONTRACTS) {
        Ok(contract) => contract,
        Err(e) => return Report::refused(format!("stack-bound: FAIL -- {e}")),
    };
    let problems = contract_problems(&contract, sources);
    let mut report = Report::default();
    for p in &problems {
        report.out(format!("stack-bound: contract: {p}"));
    }
    if problems.is_empty() {
        let rules = rules_of(&contract);
        let by = |key: &str| {
            rules
                .iter()
                .filter(|r| field(field(r, "where").unwrap_or(&NULL), key).is_some())
                .count()
        };
        report.out(format!(
            "stack-bound: contract OK: {} rule(s), {} by anchor, {} by a position in a pinned \
             library",
            rules.len(),
            by("anchor"),
            by("library")
        ));
    } else {
        report.code = 1;
    }
    report
}

fn list_mode(sources: &Sources) -> Report {
    let budget = match document(sources, BUDGET) {
        Ok(budget) => budget,
        Err(e) => return Report::refused(format!("stack-bound: FAIL -- {e}")),
    };
    let keys: Vec<&str> = field(&budget, "images")
        .and_then(Value::as_object)
        .map(|rows| {
            rows.iter()
                .filter(|(_, row)| field(row, "static_bound_bytes").is_some())
                .map(|(k, _)| k.as_str())
                .collect()
        })
        .unwrap_or_default();
    let mut report = Report::default();
    report.out(keys.join("\n"));
    report
}

/// main -> worker -> (register call) -> leaf_a | leaf_b, and a poll task; frames in bytes.
fn small_model() -> Model {
    let rows: [(u64, &str, i64); 6] = [
        (0x100, "wz_app_main", 100),
        (0x200, "worker", 50),
        (0x300, "leaf_a", 10),
        (0x400, "leaf_b", 40),
        (0x500, "deep_b", 200),
        (0x600, "recur", 8),
    ];
    let mut funcs: BTreeMap<u64, Func> = rows
        .iter()
        .map(|(a, n, frame)| (*a, Func::new(n, *frame)))
        .collect();
    if let Some(f) = funcs.get_mut(&0x100) {
        f.calls.insert(0x200);
    }
    if let Some(f) = funcs.get_mut(&0x200) {
        f.sites.push(0x210);
    }
    if let Some(f) = funcs.get_mut(&0x400) {
        f.calls.insert(0x500);
    }
    if let Some(f) = funcs.get_mut(&0x600) {
        f.calls.insert(0x600);
    }
    let taken: BTreeMap<u64, String> =
        BTreeMap::from([(0x300, "leaf_a".to_string()), (0x400, "leaf_b".to_string())]);
    Model {
        funcs,
        taken,
        waker: BTreeSet::new(),
        places: BTreeMap::from([(0x210, ("crates/x/src/lib.rs".to_string(), Some(7)))]),
        entry: "wz_app_main".to_string(),
        text: Box::new(|_: &str, _: Option<i64>| None),
    }
}

/// The selftest's controls: each compares what the gate gives with what it must.
#[derive(Default)]
struct Controls {
    count: usize,
    fails: Vec<String>,
}

impl Controls {
    fn eq<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, got: T, want: T) {
        self.count += 1;
        if got != want {
            self.fails
                .push(format!("{what}: got {got:?}, wanted {want:?}"));
        }
    }
}

fn rule_r() -> Value {
    json!({"id": "r", "where": {"file": "lib.rs", "line": 7}, "callees": "^leaf_", "why": "t"})
}

/// `{**rule, key: value}`
fn with(rule: &Value, key: &str, value: Value) -> Value {
    let mut out = rule.clone();
    if let Some(o) = out.as_object_mut() {
        o.insert(key.to_string(), value);
    }
    out
}

/// The sources of a copy of a tree with no git that holds one source and one under a build's
/// directory, as `Sources` reads them.
fn walked_copy(tracer: &Tracer) -> Result<Vec<String>, String> {
    let copy =
        wz_corpus::scratch::TempDir::new("wz-stack-bound-copy-").map_err(|e| e.to_string())?;
    let write = |rel: &str, text: &str| -> Result<(), String> {
        let path = copy.path.join(rel);
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, text).map_err(|e| e.to_string())
    };
    write("crates/a/src/lib.rs", "fn f() {}\n")?;
    write("crates/a/target/debug/gen.rs", "fn g() {}\n")?;
    let sources = Sources {
        corpus: None,
        copy: Some((copy.path.as_path(), tracer.outside(COPY))),
        tracked: None,
    };
    Ok(sources.tracked())
}

fn no_sources() -> Sources<'static> {
    Sources {
        corpus: None,
        copy: None,
        tracked: Some(Vec::new()),
    }
}

/// The analysis: frames, tail calls, the thread entry, line 0, rules, cold and recursion.
fn analysis_controls(c: &mut Controls) {
    let rule = rule_r();
    let base = json!({"rules": [rule]});
    let res = analyse(&small_model(), &base);
    c.eq(
        "the register call reaches leaf_b and the frames below it",
        res.bound,
        100 + 50 + 40 + 200,
    );
    c.eq("nothing unclaimed", res.unclaimed, Vec::new());
    let mut tailed = small_model();
    if let Some(f) = tailed.funcs.get_mut(&0x200) {
        f.tails.insert(0x210);
    }
    let tail_res = analyse(&tailed, &base);
    c.eq(
        "a tail call's callee runs where its caller was entered",
        tail_res.bound,
        100 + 40 + 200,
    );
    c.eq(
        "and the caller is on the chain with no frame",
        tail_res.chain[1].0,
        0,
    );
    let mut both = small_model();
    if let Some(f) = both.funcs.get_mut(&0x200) {
        f.sites.push(0x220);
        f.tails.insert(0x220);
    }
    both.places
        .insert(0x220, ("crates/x/src/lib.rs".to_string(), Some(7)));
    c.eq(
        "a callee also called normally keeps the frame under it",
        analyse(&both, &base).bound,
        100 + 50 + 40 + 200,
    );
    let entry_contract =
        json!({"rules": [rule], "thread_entry": {"frames": ["worker"], "extra": 16, "why": "t"}});
    let entered = analyse(&small_model(), &entry_contract);
    c.eq(
        "the thread entry frames and the extra are added to the bound",
        entered.bound,
        100 + 50 + 40 + 200 + 50 + 16,
    );
    let names: Vec<String> = entered
        .chain
        .iter()
        .map(|(_, n)| n.clone())
        .take(2)
        .collect();
    c.eq(
        "and lead the chain",
        names,
        vec![
            "worker".to_string(),
            "(the thread-local storage and the alignment at the top of the stack)".to_string(),
        ],
    );
    let missing = analyse(
        &small_model(),
        &json!({"rules": [rule], "thread_entry": {"frames": ["no_such_function"], "why": "t"}}),
    );
    c.eq(
        "a thread-entry function the image lacks is reported",
        missing.unclaimed.len(),
        1,
    );
    let place = |p: &str, line: Option<i64>| (p.to_string(), line);
    let rows = BTreeMap::from([
        (0x210, place("app.abc-cgu.0", None)),
        (0x220, place("crates/x/src/lib.rs", None)),
        (0x230, place("crates/x/src/lib.rs", Some(9))),
    ]);
    let earlier = BTreeMap::from([
        (0x20c, place("crates/x/src/json.rs", None)),
        (0x208, place("crates/x/src/json.rs", Some(53))),
    ]);
    let before = BTreeMap::from([(0x210, vec![0x20c, 0x208]), (0x220, vec![])]);
    let placed = place_line_zero(&rows, &before, &earlier);
    c.eq(
        "a line-0 call takes the nearest earlier line, past another line-0 row",
        placed[&0x210].clone(),
        place("crates/x/src/json.rs", Some(53)),
    );
    c.eq(
        "a line-0 call with no earlier line keeps line 0",
        placed[&0x220].clone(),
        place("crates/x/src/lib.rs", None),
    );
    c.eq(
        "a call with a line keeps it",
        placed[&0x230].clone(),
        place("crates/x/src/lib.rs", Some(9)),
    );
    let other = json!({"rules": [with(&rule, "where", json!({"file": "lib.rs", "line": 8}))]});
    c.eq(
        "a site no rule claims is reported",
        analyse(&small_model(), &other).unclaimed.len(),
        1,
    );
    let none_held = json!({"rules": [with(&rule, "callees", json!("^nothing$"))]});
    c.eq(
        "a rule that names nobody is refused",
        analyse(&small_model(), &none_held).empty_rules,
        vec!["r".to_string()],
    );
    let none = json!({"rules": [with(&with(&rule, "callees", json!("NONE")), "absent", json!("^leaf_b$"))]});
    let r_none = analyse(&small_model(), &none);
    c.eq("NONE reaches nothing", r_none.bound, 100 + 50);
    c.eq("a false premise is reported", r_none.premises.len(), 1);
    let none_ok = json!({"rules": [with(&with(&rule, "callees", json!("NONE")), "absent", json!("^nobody$"))]});
    c.eq(
        "a true premise is not",
        analyse(&small_model(), &none_ok).premises,
        Vec::<String>::new(),
    );
    let cold = json!({"rules": [rule], "cold": ["^leaf_b$"]});
    c.eq(
        "a cold function is not on the chain",
        analyse(&small_model(), &cold).bound,
        100 + 50 + 10,
    );
    let mut m = small_model();
    if let Some(f) = m.funcs.get_mut(&0x200) {
        f.calls.insert(0x600);
    }
    c.eq(
        "an undeclared cycle is reported",
        analyse(&m, &base).cycles.len(),
        1,
    );
    let declared = json!({"rules": [rule], "recursion": [{"function": "^recur$", "depth": 3}]});
    let res_rec = analyse(&m, &declared);
    c.eq(
        "a declared recursion is not a cycle",
        res_rec.cycles,
        Vec::new(),
    );
    c.eq(
        "the worst chain is unchanged by a shallower recursion",
        res_rec.bound,
        390,
    );
}

/// The verdicts over an analysis.
fn verdict_controls(c: &mut Controls) {
    let base = json!({"rules": [rule_r()]});
    let src = no_sources();
    let ok = analyse(&small_model(), &base);
    c.eq(
        "a clean image has nothing wrong",
        verdicts(&ok, "k", Some(390), Some(300), 1000, None, &src),
        Vec::<String>::new(),
    );
    c.eq(
        "a moved bound is a moved row",
        verdicts(&ok, "k", Some(380), Some(300), 1000, None, &src).len(),
        1,
    );
    c.eq(
        "a bound over three quarters of the stack",
        verdicts(&ok, "k", Some(390), Some(300), 400, None, &src).len(),
        1,
    );
    c.eq(
        "a measurement above the bound is a hole",
        verdicts(&ok, "k", Some(390), Some(391), 1000, None, &src).len(),
        1,
    );
    c.eq(
        "no row is a refusal",
        verdicts(&ok, "k", None, None, 1000, None, &src).len(),
        1,
    );
    c.eq("the stack a bound needs", derived_stack(390), 576);
    c.eq(
        "a stack far above what the bound needs",
        verdicts(&ok, "k", Some(390), Some(300), 2000, None, &src).len(),
        1,
    );
    let broad = json!({"rules": [{"id": "b", "where": {"file": "lib.rs"}, "callees": "^leaf_", "why": "t"}]});
    let res_b = analyse(&small_model(), &broad);
    c.eq(
        "a rule with no line has to pin its sites",
        verdicts(&res_b, "k", Some(390), Some(300), 1000, Some(&broad), &src).len(),
        1,
    );
    let pinned = with(&broad, "site_pins", json!({"b": {"k": 1}}));
    c.eq(
        "a pinned rule holds",
        verdicts(&res_b, "k", Some(390), Some(300), 1000, Some(&pinned), &src),
        Vec::<String>::new(),
    );
    let moved = with(&broad, "site_pins", json!({"b": {"k": 2}}));
    c.eq(
        "a pin that moved is a rule to read again",
        verdicts(&res_b, "k", Some(390), Some(300), 1000, Some(&moved), &src).len(),
        1,
    );
}

/// A model whose call is at `line`, a line whose source is `source`.
fn holding(line: i64, source: Option<&'static str>) -> Model {
    let mut m = small_model();
    m.places
        .insert(0x210, ("crates/x/src/lib.rs".to_string(), Some(line)));
    m.text = Box::new(move |_: &str, ln: Option<i64>| {
        if ln == Some(line) {
            source.map(str::to_string)
        } else {
            None
        }
    });
    m
}

/// Rules by anchor and by a position in the pinned library.
fn anchor_controls(c: &mut Controls) {
    let by_anchor = json!({"rules": [with(&rule_r(), "where", json!({"file": "lib.rs", "anchor": "call_it("}))]});
    c.eq(
        "an anchor claims the line that holds it",
        analyse(&holding(7, Some("x.call_it(y)")), &by_anchor).unclaimed,
        Vec::new(),
    );
    c.eq(
        "and the same call 24 lines lower",
        analyse(&holding(31, Some("x.call_it(y)")), &by_anchor).unclaimed,
        Vec::new(),
    );
    c.eq(
        "a line the anchor is not on is unclaimed",
        analyse(&holding(7, Some("other()")), &by_anchor)
            .unclaimed
            .len(),
        1,
    );
    c.eq(
        "a source this machine does not hold claims nothing",
        analyse(&holding(7, None), &by_anchor).unclaimed.len(),
        1,
    );
    let claimed = analyse(&holding(7, Some(" x.call_it(y)")), &by_anchor).claimed;
    c.eq(
        "the claimed site carries its source line",
        claimed
            .get("r")
            .and_then(|sites| sites.first())
            .map(|s| s.2.clone()),
        Some("x.call_it(y)".to_string()),
    );
    let pinned_lib = "a".repeat(40);
    let lib = json!({
        "libraries": {"rustc": pinned_lib},
        "rules": [with(&rule_r(), "where", json!({"file": "lib.rs", "line": 7, "library": "rustc"}))],
    });
    let mut lib_model = small_model();
    lib_model.places.insert(
        0x210,
        (
            format!("/rustc/{pinned_lib}/library/core/src/lib.rs"),
            Some(7),
        ),
    );
    c.eq(
        "a library position of the pinned commit is claimed",
        analyse(&lib_model, &lib).unclaimed,
        Vec::new(),
    );
    let mut drifted = small_model();
    drifted.places.insert(
        0x210,
        (
            format!("/rustc/{}/library/core/src/lib.rs", "b".repeat(40)),
            Some(7),
        ),
    );
    let res_drift = analyse(&drifted, &lib);
    c.eq(
        "a library position of another commit is not claimed",
        res_drift.unclaimed.len(),
        1,
    );
    c.eq(
        "and the commit is named",
        res_drift.drift.clone(),
        BTreeSet::from(["b".repeat(40)]),
    );
    c.eq(
        "the verdict says the toolchain moved",
        verdicts(&res_drift, "k", None, None, 1000, Some(&lib), &no_sources()).len() >= 2,
        true,
    );
}

/// The contract against the source, the name reader and the register-call pattern.
fn contract_controls(c: &mut Controls, corpus: Option<&Corpus>) {
    // With no tree there is no run to record the copy's reads in.
    let untraced = Tracer::default();
    let tracer = corpus.map_or(&untraced, Corpus::tracer);
    let sources = Sources {
        corpus,
        copy: None,
        tracked: Some(vec!["scripts/lib/stack_bound_gate.py".to_string()]),
    };
    let problems = |w: Value, extra: Option<(&str, Value)>| {
        let mut contract = json!({"rules": [{"id": "r", "where": w, "callees": "x", "why": "t"}]});
        if let (Some((key, value)), Some(o)) = (extra, contract.as_object_mut()) {
            o.insert(key.to_string(), value);
        }
        contract_problems(&contract, &sources)
    };
    c.eq(
        "a position in a file of the repository is refused",
        problems(json!({"file": "lib.rs", "line": 7}), None).len(),
        1,
    );
    c.eq(
        "a library position needs the library pinned",
        problems(
            json!({"file": "lib.rs", "line": 7, "library": "rustc"}),
            None,
        )
        .len(),
        1,
    );
    c.eq(
        "a pinned library position is fine",
        problems(
            json!({"file": "lib.rs", "line": 7, "library": "rustc"}),
            Some(("libraries", json!({"rustc": "a".repeat(40)}))),
        ),
        Vec::<String>::new(),
    );
    c.eq(
        "an anchor in a file that is not there is refused",
        problems(json!({"file": "nowhere.rs", "anchor": "x"}), None).len(),
        1,
    );
    c.eq(
        "an anchor no line holds is refused",
        problems(
            json!({"file": "stack_bound_gate.py", "anchor": concat!("no such ", "text 42")}),
            None,
        )
        .len(),
        1,
    );
    c.eq(
        "an anchor a line holds is fine",
        problems(
            json!({"file": "stack_bound_gate.py", "anchor": "def selftest"}),
            None,
        ),
        Vec::<String>::new(),
    );
    let rule = json!({"id": "r", "where": {"file": "f.rs"}, "callees": "x", "why": "t"});
    let twice = json!({"rules": [rule.clone(), rule]});
    c.eq(
        "a rule id used twice is refused",
        contract_problems(&twice, &sources).len(),
        1,
    );
    c.eq(
        "a tree with no git is walked, a build's directory left out",
        walked_copy(tracer),
        Ok(vec!["crates/a/src/lib.rs".to_string()]),
    );
    c.eq(
        "norm: generics",
        norm("a::b::<T>::c"),
        "a::b::c".to_string(),
    );
    c.eq(
        "norm: qualified path",
        norm("<X<Y> as T>::m"),
        "<X as T>::m".to_string(),
    );
    for (line, want) in [
        ("1009e808:\tblx\tr1", true),
        ("1009c436:\tbx\tr2", true),
        ("1009c436:\tbxne\tr3", true),
        ("1009c436:\tblx\tip", true),
        ("1009c436:\tbx\tsl", true),
        ("1009c438:\tbx\tlr", false),
        ("1009c416:\tbxcs\tlr", false),
        ("1009c3f8:\tbl\t1009d79a <f>", false),
    ] {
        let shown = py::strip(line.split_once(':').map_or("", |(_, rest)| rest));
        c.eq(
            &format!("a register call is read from `{shown}`"),
            SITE.match_(line).is_some(),
            want,
        );
    }
}

fn selftest(corpus: Option<&Corpus>) -> Report {
    let mut c = Controls::default();
    analysis_controls(&mut c);
    verdict_controls(&mut c);
    anchor_controls(&mut c);
    contract_controls(&mut c, corpus);
    let mut report = Report::default();
    if !c.fails.is_empty() {
        for f in &c.fails {
            report.out(format!("stack-bound selftest FAIL: {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "stack-bound selftest: every rule driven, {} controls hold",
        c.count
    ));
    report
}

const CLI: Cli = Cli::new(&[
    Arg::value(&["--check"], "check"),
    Arg::value(&["--emit"], "emit"),
    Arg::value(&["--elf"], "elf"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--list"], "list").help("the images whose row commits a bound"),
    Arg::flag(&["--contract"], "contract").help("the contract against the source, with no image"),
    Arg::flag(&["--sites"], "sites")
        .help("with --emit: every call a rule claims, with its source line"),
])
.description(
    "R3847 (no register item) -- the stack bound of a fixed-memory image, with the calls through \
     a register followed.",
);

struct StackBound;

pub const GATE: &dyn Gate = &StackBound;

impl Gate for StackBound {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/stack_bound_gate.py")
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

    fn lists(&self) -> bool {
        true
    }

    /// The contract the static lane holds; the kit lane's `--list` is the listing.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[&["--contract"]]
    }

    fn check_args(&self) -> &'static [&'static str] {
        &["--selftest"]
    }

    /// The script holds the tree only through its static modes, which its lanes run as
    /// `--selftest` and `--list`; the check is the selftest.
    fn check(&self, cx: &Context) -> Report {
        self.selftest(cx)
    }

    fn selftest(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => selftest(Some(corpus)),
            Err(e) => Report::refused(format!("stack-bound: FAIL -- {e}")),
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        if args.flag("contract") || args.flag("list") {
            let sources = Sources::of(cx);
            return if args.flag("contract") {
                contract_mode(&sources)
            } else {
                list_mode(&sources)
            };
        }
        let key = args
            .value("check")
            .filter(|k| !k.is_empty())
            .or(args.value("emit"));
        let (Some(key), Some(_)) = (
            key.filter(|k| !k.is_empty()),
            args.value("elf").filter(|e| !e.is_empty()),
        ) else {
            return CLI
                .error(prog, "--check and --emit take an image key and --elf")
                .into();
        };
        if !IMAGES.iter().any(|image| image.key == key) {
            return Report::refused(format!(
                "stack-bound: {key} is not an image of stack_frame_gate.IMAGES"
            ));
        }
        let mut report = Report::refused(
            "stack_bound_gate.py: --check and --emit read an ELF with arm-none-eabi-objdump and \
             addr2line, which is the script's; this port reads only the tree",
        );
        report.code = 2;
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "stack_bound_gate");
    }

    fn fixture_corpus() -> Corpus {
        Corpus::in_memory([(
            "scripts/lib/stack_bound_gate.py",
            "def main() -> int:\n    pass\n\n\ndef selftest() -> int:\n    pass\n",
        )])
    }

    fn holds(group: fn(&mut Controls)) {
        let mut c = Controls::default();
        group(&mut c);
        assert!(c.fails.is_empty(), "{:#?}", c.fails);
    }

    #[test]
    fn stack_bound_gate_analysis_follows_register_calls() {
        holds(analysis_controls);
    }

    #[test]
    fn stack_bound_gate_verdicts_name_each_fault() {
        holds(verdict_controls);
    }

    #[test]
    fn stack_bound_gate_anchors_and_libraries_claim_their_sites() {
        holds(anchor_controls);
    }

    #[test]
    fn stack_bound_gate_contract_is_read_against_the_source() {
        let corpus = fixture_corpus();
        let mut c = Controls::default();
        contract_controls(&mut c, Some(&corpus));
        assert!(c.fails.is_empty(), "{:#?}", c.fails);
    }

    #[test]
    fn stack_bound_gate_selftest_counts_its_controls() {
        let corpus = fixture_corpus();
        let report = selftest(Some(&corpus));
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "stack-bound selftest: every rule driven, 57 controls hold\n"
        );
    }

    #[test]
    fn stack_bound_gate_lists_the_images_with_a_bound() {
        let corpus = Corpus::in_memory([(
            BUDGET,
            r#"{"images": {"b": {"static_bound_bytes": 1}, "a": {"peak_stack_bytes": 2}, "c": {"static_bound_bytes": 3}}}"#,
        )]);
        let report = list_mode(&Sources::of_corpus(&corpus));
        assert_eq!(report.stdout, "b\nc\n");
        assert_eq!(report.code, 0);
    }

    #[test]
    fn stack_bound_gate_contract_mode_counts_rules_and_names_problems() {
        let good = Corpus::in_memory([
            (
                CONTRACTS,
                r#"{"libraries": {"rustc": "x"}, "rules": [{"id": "a", "where": {"file": "lib.rs", "anchor": "go("}, "callees": "NONE"}, {"id": "b", "where": {"file": "lib.rs", "line": 3, "library": "rustc"}, "callees": "NONE"}]}"#,
            ),
            ("crates/x/src/lib.rs", "fn f() { go(); }\n"),
        ]);
        let report = contract_mode(&Sources::of_corpus(&good));
        assert_eq!(
            report.stdout,
            "stack-bound: contract OK: 2 rule(s), 1 by anchor, 1 by a position in a pinned library\n"
        );
        assert_eq!(report.code, 0);
        let bad = Corpus::in_memory([
            (
                CONTRACTS,
                r#"{"rules": [{"id": "a", "where": {"file": "lib.rs", "anchor": "gone("}, "callees": "NONE"}]}"#,
            ),
            ("crates/x/src/lib.rs", "fn f() { go(); }\n"),
        ]);
        let report = contract_mode(&Sources::of_corpus(&bad));
        assert_eq!(report.code, 1);
        assert!(report.stdout.starts_with(
            "stack-bound: contract: rule `a` anchors on `gone(`, which no line of lib.rs holds"
        ));
    }

    #[test]
    fn stack_bound_gate_refuses_the_image_modes() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv: Vec<String> = ["--check", "k"].iter().map(|s| s.to_string()).collect();
        let report = GATE.main(&cx, &argv);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: --check and --emit take an image key and --elf\n"));
    }

    #[test]
    fn stack_bound_gate_norm_drops_generics_only() {
        assert_eq!(
            norm("core::ptr::drop_in_place::<x::Y>"),
            "core::ptr::drop_in_place"
        );
        assert_eq!(norm("<a::B<C> as d::E>::f::<G>"), "<a::B as d::E>::f");
        assert_eq!(norm("f<"), "f");
    }
}
