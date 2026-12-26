// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workflow-cache-save`, `workflow-kconfig` and `workflow-concurrency`: every cache saves as an
//! ordinary step, every step that reaches the build configuration reader has the pinned Kconfig
//! interpreter prepared before it, and a run in flight on main is never cancelled.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! workflow_cache_save_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. It is run with no argument
//! or with `--selftest` alone.
//!
//! # The rule
//!
//! Every cache saves as an ordinary step, every step that reaches the build configuration reader
//! has the pinned Kconfig interpreter prepared before it, and a run in flight on main is never
//! cancelled. No step uses the combined `actions/cache`; every `actions/cache/restore` has, in the
//! same job, an `actions/cache/save` whose key references the restore or repeats its key, read per
//! matrix cell, unless the job is a declared reader of the key's actions-cache class (`readers` in
//! `.github/cache-classes.json`), whose owners save it; a step that reaches the configuration
//! reader runs after the interpreter's preparing step; and a workflow's concurrency never cancels
//! a run on main.
//!
//! # Differences from the script
//!
//! 1. The workflows and actions are the corpus's `.github/workflows/*.yml` and
//!    `.github/actions/**/action.yml`, and the scripts rule 3 derives its callers from are the
//!    corpus's files under `scripts/`, not a glob of the disk: a file git ignores is not read.
//! 2. A value of a type the script does not expect where it would raise (a workflow that is not
//!    a mapping, a step or a `strategy` that is not one) is read as absent, where the script dies.
//! 3. Any other argument prints `usage: wz-verify workflow_cache_save_gate [--selftest]`,
//!    the script's `sys.argv[0]` as `run-ci.sh` runs it, whatever path it was run by.
//! 4. A python script under `scripts/` that the parser refuses is read as not reaching the
//!    reader, as the script reads a `SyntaxError`; the script dies on the `ValueError` a null
//!    byte raises, which this parser reports the same way.
//! 5. The selftest's scratch tree is an in-memory corpus. Its four arms over this repository's
//!    own workflows read the corpus of the tree it runs on; the cargo tests run every other arm.
//! 6. `LANE` and `PREP` are copied from `scripts/lib/runci_plan.py`, which has no port yet.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use wz_corpus::ast::{Tree, C, K};
use wz_corpus::py;
use wz_corpus::pyparse;
use wz_corpus::pyre::{self, Re};
use wz_corpus::yaml::{self, Y};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Found, Gate, Moved, Origin, Reads, Report};

/// The cache classes' registry, whose actions-cache `readers` restore a key they do not save.
const REGISTRY: &str = ".github/cache-classes.json";

/// The jobs the registry declares readers of an actions-cache class (`<file>:<job>`), each with
/// the prefixes of the classes it reads.
pub type Readers = BTreeMap<String, Vec<String>>;

/// The readers `registry` declares; none for a registry with no such class.
pub fn declared_readers(registry: &Y) -> Readers {
    let mut out = Readers::new();
    for cls in items(get(registry, "classes")) {
        if !is_str(get(cls, "kind"), "actions-cache") {
            continue;
        }
        let prefixes: Vec<String> = items(get(cls, "prefixes"))
            .into_iter()
            .map(Y::py_str)
            .collect();
        for reader in items(get(cls, "readers")) {
            out.entry(reader.py_str())
                .or_default()
                .extend(prefixes.iter().cloned());
        }
    }
    out
}

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".github", "scripts"],
    env: &[],
    outside: &[],
};

const KCONFIG_ACTION: &str = "./.github/actions/kconfig-interpreter";
const KCONFIG_ACTION_FILE: &str = ".github/actions/kconfig-interpreter/action.yml";
const PROVISIONER: &str = "scripts/provision-kconfiglib.sh";
const PROVISIONER_NAME: &str = "provision-kconfiglib.sh";
const READER: &str = "scripts/lib/wz_config.py";
const READER_NAME: &str = "wz_config.py";
/// The reader's own ways to the interpreter; every function calling one reaches it too.
const INTERPRETER_SEEDS: [&str; 2] = ["kconfiglib_module", "resolve"];
const COMPOSITE: &str = "<composite>";
/// What rule 3 says of a step that reaches the reader unprovisioned.
const UNPROVISIONED: &str = "with no `uses:";

static MATRIX_REF: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\$\{\{\s*matrix\.([A-Za-z_][A-Za-z0-9_-]*)\s*\}\}",
        pyre::NONE,
    )
});
/// A line that installs the interpreter by some recipe: the provisioner, or the pin file handed
/// to pip.
static RECIPE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"provision-kconfiglib\.sh|requirements-kconfig\.txt",
            r"|\bkconfiglib\b.*\bpip\b|\bpip\b.*\bkconfiglib\b"
        ),
        pyre::NONE,
    )
});
/// A string constant that is the reader's path, as a subprocess argument holds it.
static READER_PATH: LazyLock<Re> = LazyLock::new(|| Re::new(r"\S*wz_config\.py", pyre::NONE));
/// `runci_plan.PREP`: a step line that prepares a tool the fleet runs.
static PREP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^bash (scripts/(?:build|install|provision)-[\w.-]+\.sh)((?: [\w.=-]+)*)$",
        pyre::NONE,
    )
});
/// `runci_plan.LANE`: a step line that runs one lane of `run-ci.sh`.
static LANE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^bash scripts/run-ci\.sh --layer ([A-Za-z0-9]+)$",
        pyre::NONE,
    )
});

/// `{path: parsed yaml}`, in the order `sorted(docs.items())` walks them.
pub type Docs = BTreeMap<String, Y>;

// ── Python's view of a value ────────────────────────────────────────────────

const NULL: Y = Y::Null;

/// `d.get(key)`, absent and not a mapping alike read as None.
fn get<'y>(y: &'y Y, key: &str) -> &'y Y {
    y.get(key).unwrap_or(&NULL)
}

/// `str(value or "")`.
fn or_empty(y: &Y) -> String {
    if y.truthy() {
        y.py_str()
    } else {
        String::new()
    }
}

/// `a or b` of two values, as text.
fn first_truthy(values: &[&Y]) -> Option<String> {
    values.iter().find(|v| v.truthy()).map(|v| v.py_str())
}

/// `repr(value)`.
fn repr(y: &Y) -> String {
    match y {
        Y::Str(s) => py::py_repr_str(s),
        other => other.py_str(),
    }
}

/// `list(value or [])`: a list's items, a mapping's keys.
fn items(y: &Y) -> Vec<&Y> {
    match y {
        Y::List(items) => items.iter().collect(),
        Y::Map(items) => items.iter().map(|(k, _)| k).collect(),
        _ => Vec::new(),
    }
}

fn is_str(y: &Y, text: &str) -> bool {
    matches!(y, Y::Str(s) if s == text)
}

fn uses(step: &Y) -> String {
    or_empty(get(step, "uses"))
}

/// Workflow jobs, or a composite action's steps under one pseudo-job.
fn steps_by_job(doc: &Y) -> Vec<(String, Vec<&Y>)> {
    if let Some(Y::Map(jobs)) = doc.get("jobs") {
        return jobs
            .iter()
            .filter(|(_, job)| matches!(job, Y::Map(_)))
            .map(|(name, job)| (name.py_str(), items(get(job, "steps"))))
            .collect();
    }
    vec![(COMPOSITE.to_string(), items(get(get(doc, "runs"), "steps")))]
}

fn composite_steps(doc: &Y) -> Vec<&Y> {
    steps_by_job(doc)
        .into_iter()
        .find(|(job, _)| job == COMPOSITE)
        .map(|(_, steps)| steps)
        .unwrap_or_default()
}

type Axes = BTreeMap<String, Vec<String>>;

/// Each job's matrix axes that are plain lists of scalars, as strings.
fn matrices_by_job(doc: &Y) -> BTreeMap<String, Axes> {
    let mut out = BTreeMap::new();
    let Some(Y::Map(jobs)) = doc.get("jobs") else {
        return out;
    };
    for (name, job) in jobs {
        let matrix = get(get(job, "strategy"), "matrix");
        let mut axes = Axes::new();
        if let Y::Map(rows) = matrix {
            for (axis, values) in rows {
                if let Y::List(values) = values {
                    let scalars = values
                        .iter()
                        .all(|v| matches!(v, Y::Str(_) | Y::Int(_) | Y::Float(_) | Y::Bool(_)));
                    if !values.is_empty() && scalars {
                        axes.insert(axis.py_str(), values.iter().map(Y::py_str).collect());
                    }
                }
            }
        }
        out.insert(name.py_str(), axes);
    }
    out
}

/// Each job's matrix axes whose values the run computes (an expression), so no list of them is
/// in the file.
fn dealt_axes_by_job(doc: &Y) -> BTreeMap<String, BTreeSet<String>> {
    let mut out = BTreeMap::new();
    let Some(Y::Map(jobs)) = doc.get("jobs") else {
        return out;
    };
    for (name, job) in jobs {
        if let Y::Map(rows) = get(get(job, "strategy"), "matrix") {
            let dealt = rows
                .iter()
                .filter(|(_, values)| matches!(values, Y::Str(s) if s.contains("${{")))
                .map(|(axis, _)| axis.py_str())
                .collect();
            out.insert(name.py_str(), dealt);
        }
    }
    out
}

/// The keys a written key stands for when it names an axis the run deals: each such reference
/// read as any one non-empty value, the rest of the text as it is. None when it names no dealt
/// axis.
fn shape(written_key: &str, dealt: &BTreeSet<String>) -> Option<Re> {
    let refs = MATRIX_REF.finditer(written_key);
    if !refs.iter().any(|m| dealt.contains(m.g(1))) {
        return None;
    }
    let mut pattern = String::new();
    let mut at = 0;
    for m in &refs {
        pattern.push_str(&pyre::escape(&written_key[at..m.start()]));
        if dealt.contains(m.g(1)) {
            pattern.push_str(r"\S+");
        } else {
            pattern.push_str(&pyre::escape(m.whole()));
        }
        at = m.end();
    }
    pattern.push_str(&pyre::escape(&written_key[at..]));
    Some(Re::new(&pattern, pyre::NONE))
}

/// The keys a save step writes across the job's matrix cells: its key text, and that text with
/// every `${{ matrix.<axis> }}` replaced by each value of the axis.
fn written_keys(save_key: &str, axes: &Axes) -> BTreeSet<String> {
    let mut keys = BTreeSet::from([save_key.to_string()]);
    let named: BTreeSet<String> = MATRIX_REF.findall(save_key).into_iter().collect();
    if named.is_empty() || named.iter().any(|axis| !axes.contains_key(axis)) {
        return keys;
    }
    let named: Vec<&String> = named.iter().collect();
    let mut cells: Vec<Vec<&str>> = vec![Vec::new()];
    for axis in &named {
        cells = cells
            .into_iter()
            .flat_map(|cell| {
                axes[axis.as_str()].iter().map(move |v| {
                    let mut next = cell.clone();
                    next.push(v.as_str());
                    next
                })
            })
            .collect();
    }
    for cell in cells {
        let value: HashMap<&str, &str> = named.iter().map(|n| n.as_str()).zip(cell).collect();
        keys.insert(MATRIX_REF.sub(save_key, |m| value[m.g(1)].to_string()));
    }
    keys
}

/// Rules 1 and 2: `(failures, cache steps seen)`.
pub fn check(docs: &Docs, readers: &Readers) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let mut seen = 0;
    for (path, doc) in docs {
        let base = path.rsplit('/').next().unwrap_or(path);
        let matrices = matrices_by_job(doc);
        let dealt = dealt_axes_by_job(doc);
        for (job, steps) in steps_by_job(doc) {
            let mut restores = Vec::new();
            let mut saves = Vec::new();
            for step in steps {
                let used = uses(step);
                if !used.starts_with("actions/cache") {
                    continue;
                }
                seen += 1;
                let name = first_truthy(&[get(step, "name"), get(step, "id")])
                    .unwrap_or_else(|| used.clone());
                if used.starts_with("actions/cache@") {
                    failures.push(format!(
                        "{path} [{job}] `{name}`: the COMBINED actions/cache, which saves in a \
                         post step that does not run when the job ends red. Split it into \
                         actions/cache/restore + an actions/cache/save step placed right after \
                         the step that proves the cached work complete."
                    ));
                } else if used.starts_with("actions/cache/restore@") {
                    restores.push(step);
                } else if used.starts_with("actions/cache/save@") {
                    saves.push(step);
                }
            }
            let save_keys: Vec<String> = saves
                .iter()
                .map(|s| or_empty(get(get(s, "with"), "key")))
                .collect();
            let no_axes = Axes::new();
            let axes = matrices.get(&job).unwrap_or(&no_axes);
            let written: BTreeSet<String> = save_keys
                .iter()
                .flat_map(|sk| written_keys(sk, axes))
                .collect();
            let none_dealt = BTreeSet::new();
            let job_dealt = dealt.get(&job).unwrap_or(&none_dealt);
            let shapes: Vec<Re> = written.iter().filter_map(|w| shape(w, job_dealt)).collect();
            for step in restores {
                let rid = get(step, "id");
                let key = or_empty(get(get(step, "with"), "key"));
                let reference = format!("steps.{}.", rid.py_str());
                let paired = save_keys
                    .iter()
                    .any(|sk| rid.truthy() && sk.contains(&reference))
                    || (!key.is_empty()
                        && (written.contains(&key)
                            || shapes.iter().any(|s| s.fullmatch(&key).is_some())));
                let read_only = readers
                    .get(&format!("{base}:{job}"))
                    .is_some_and(|prefixes| prefixes.iter().any(|p| key.starts_with(p.as_str())));
                if !paired && !read_only {
                    let shown =
                        first_truthy(&[get(step, "name"), rid]).unwrap_or_else(|| rid.py_str());
                    failures.push(format!(
                        "{path} [{job}] `{shown}`: a restore with no save in its job (no save \
                         key references `{reference}` or repeats its key), so this cache never \
                         warms."
                    ));
                }
            }
        }
    }
    (failures, seen)
}

// ── rule 3: the pinned Kconfig interpreter ──────────────────────────────────

/// The lines of a script that are code: stripped, neither blank nor a comment.
fn code_lines(text: &str) -> Vec<String> {
    py::splitlines(text)
        .into_iter()
        .map(py::strip)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// `_names`, each name's pattern compiled once.
#[derive(Default)]
pub struct Namer(HashMap<String, Re>);

impl Namer {
    /// `line` names the file `name` (a basename), not a longer name that ends in it.
    pub fn names(&mut self, line: &str, name: &str) -> bool {
        self.0
            .entry(name.to_string())
            .or_insert_with(|| {
                Re::new(
                    &format!(r"(?<![\w.-]){}(?![\w.-])", pyre::escape(name)),
                    pyre::NONE,
                )
            })
            .search(line)
            .is_some()
    }
}

fn calls_in(tree: &Tree, node: usize) -> BTreeSet<String> {
    tree.walk(node)
        .into_iter()
        .filter_map(|c| match tree.kind(c) {
            K::Call { func, .. } => match tree.kind(*func) {
                K::Name { id, .. } => Some(id.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The reader's top-level functions that reach the interpreter: the seeds it defines and, to a
/// fixpoint, every top-level function that calls one by name. An error is the `SyntaxError` the
/// script dies on.
pub fn interpreter_functions(reader_source: &str) -> Result<BTreeSet<String>, String> {
    let tree = pyparse::parse(reader_source).map_err(|e| format!("SyntaxError: {e}"))?;
    let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for &node in tree.body() {
        if let K::FunctionDef {
            name,
            is_async: false,
            ..
        } = tree.kind(node)
        {
            calls.insert(name.clone(), calls_in(&tree, node));
        }
    }
    let mut reach: BTreeSet<String> = INTERPRETER_SEEDS
        .iter()
        .filter(|s| calls.contains_key(**s))
        .map(|s| s.to_string())
        .collect();
    let mut grew = true;
    while grew {
        grew = false;
        for (name, called) in &calls {
            if !reach.contains(name) && !called.is_disjoint(&reach) {
                reach.insert(name.clone());
                grew = true;
            }
        }
    }
    Ok(reach)
}

/// Why a python source reaches the interpreter through the reader, or None.
pub fn python_reaches(source: &str, functions: &BTreeSet<String>) -> Option<String> {
    let tree = pyparse::parse(source).ok()?;
    let mut bound: BTreeSet<String> = BTreeSet::new();
    let mut named: BTreeSet<String> = BTreeSet::new();
    let alias = |id: usize| match tree.kind(id) {
        K::Alias { name, asname } => Some((name.clone(), asname.clone())),
        _ => None,
    };
    for node in tree.walk(tree.root) {
        match tree.kind(node) {
            K::Import(names) => {
                for (name, asname) in names.iter().filter_map(|&a| alias(a)) {
                    if name == "wz_config" {
                        bound.insert(asname.unwrap_or(name));
                    }
                }
            }
            K::ImportFrom {
                module: Some(module),
                names,
                ..
            } if module == "wz_config" => {
                named.extend(names.iter().filter_map(|&a| alias(a)).map(|(n, _)| n));
            }
            K::Constant(C::Str(value)) if READER_PATH.fullmatch(value).is_some() => {
                return Some(format!("runs {READER_NAME}"));
            }
            _ => {}
        }
    }
    if let Some(hit) = named.intersection(functions).next() {
        return Some(format!("imports wz_config.{hit}"));
    }
    for node in tree.walk(tree.root) {
        if let K::Attribute { value, attr, .. } = tree.kind(node) {
            if let K::Name { id, .. } = tree.kind(*value) {
                if bound.contains(id) && functions.contains(attr) {
                    return Some(format!("calls wz_config.{attr}"));
                }
            }
        }
    }
    None
}

/// `Path.suffix` of a path's last component.
fn suffix(path: &str) -> &str {
    let name = py::basename(path);
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => &name[i..],
        _ => "",
    }
}

/// `({basename: why}, failures)`: every script under `scripts/` that reaches the interpreter
/// through the reader and does not provision it itself. An error is what the script dies on.
pub fn reader_callers(
    corpus: &Corpus,
    namer: &mut Namer,
) -> Result<(BTreeMap<String, String>, Vec<String>), String> {
    let reader = match corpus.text(READER) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Ok((
                BTreeMap::new(),
                vec![format!(
                    "{READER} is absent, so nothing can be said about what reaches it"
                )],
            ))
        }
        Err(e) => return Err(e.to_string()),
    };
    let functions = interpreter_functions(reader)?;
    let missing: Vec<&str> = INTERPRETER_SEEDS
        .iter()
        .copied()
        .filter(|s| !functions.contains(*s))
        .collect();
    if !missing.is_empty() {
        return Ok((
            BTreeMap::new(),
            vec![format!(
                "{READER} no longer defines {}: the functions rule 3 starts from are gone, so it \
                 would find no python caller at all",
                missing.join(", ")
            )],
        ));
    }
    let mut paths = corpus.under("scripts");
    // `sorted()` of `pathlib.Path` objects compares them part by part.
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    let mut shell: Vec<(String, Vec<String>)> = Vec::new();
    let mut callers: BTreeMap<String, String> = BTreeMap::new();
    for rel in &paths {
        let ext = suffix(rel);
        if ext != ".sh" && ext != ".py" {
            continue;
        }
        if rel == READER || rel == PROVISIONER {
            continue;
        }
        let Ok(Some(text)) = corpus.text(rel) else {
            continue;
        };
        let name = py::basename(rel).to_string();
        if ext == ".py" {
            if let Some(why) = python_reaches(text, &functions) {
                callers.insert(name, why);
            }
            continue;
        }
        let lines = code_lines(text);
        if lines.iter().any(|line| namer.names(line, PROVISIONER_NAME)) {
            continue;
        }
        let reaches = lines.iter().any(|line| namer.names(line, READER_NAME));
        match shell.iter_mut().find(|(n, _)| *n == name) {
            Some(row) => row.1 = lines,
            None => shell.push((name.clone(), lines)),
        }
        if reaches {
            callers.insert(name, format!("runs {READER_NAME}"));
        }
    }
    let mut grew = true;
    while grew {
        grew = false;
        for (name, lines) in &shell {
            if callers.contains_key(name) {
                continue;
            }
            let known: Vec<String> = callers.keys().cloned().collect();
            for caller in known {
                if lines.iter().any(|line| namer.names(line, &caller)) {
                    callers.insert(name.clone(), format!("runs {caller}"));
                    grew = true;
                    break;
                }
            }
        }
    }
    Ok((callers, Vec::new()))
}

/// What a code line of a step runs that reaches the reader, or None.
fn reaching(line: &str, callers: &BTreeMap<String, String>, namer: &mut Namer) -> Option<String> {
    if namer.names(line, READER_NAME) {
        return Some(READER_NAME.to_string());
    }
    callers
        .keys()
        .find(|caller| namer.names(line, caller))
        .cloned()
}

/// The `action.yml` path a local `uses:` names, else None.
fn local_action(used: &str) -> Option<String> {
    let rest = used.strip_prefix("./")?;
    let base = rest.split('@').next().unwrap_or_default();
    Some(format!("{}/action.yml", base.trim_end_matches('/')))
}

fn action_of(used: &str) -> &str {
    used.split('@').next().unwrap_or_default()
}

/// Whether running `steps` prepares the interpreter: the action, or a local composite action
/// that uses it (an action is read once on a path, so a cycle ends).
fn provisions(steps: &[&Y], docs: &Docs, seen: &BTreeSet<String>) -> bool {
    for step in steps {
        let used = uses(step);
        if action_of(&used).trim_end_matches('/') == KCONFIG_ACTION {
            return true;
        }
        if let Some(local) = local_action(&used) {
            if seen.contains(&local) {
                continue;
            }
            if let Some(doc) = docs.get(&local) {
                let mut further = seen.clone();
                further.insert(local);
                if provisions(&composite_steps(doc), docs, &further) {
                    return true;
                }
            }
        }
    }
    false
}

/// Rule 3: `(failures, steps reaching the reader)`.
pub fn kconfig_check(
    docs: &Docs,
    callers: &BTreeMap<String, String>,
    namer: &mut Namer,
) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let mut seen = 0;
    let action_lines: Vec<String> = docs
        .get(KCONFIG_ACTION_FILE)
        .map(composite_steps)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|step| code_lines(&or_empty(get(step, "run"))))
        .collect();
    let provisioner_line = format!("bash {PROVISIONER}");
    if !action_lines.contains(&provisioner_line) {
        failures.push(format!(
            "{KCONFIG_ACTION_FILE}: absent, or it no longer runs `{provisioner_line}`, so every \
             job that uses it reaches the reader with no interpreter"
        ));
    }
    for (path, doc) in docs {
        let own = BTreeSet::from([path.clone()]);
        for (job, steps) in steps_by_job(doc) {
            let mut provisioned = false;
            for step in steps {
                let name = first_truthy(&[get(step, "name"), get(step, "id")])
                    .or_else(|| Some(uses(step)).filter(|u| !u.is_empty()))
                    .unwrap_or_else(|| "a step".to_string());
                if provisions(&[step], docs, &own) {
                    provisioned = true;
                }
                let lines = code_lines(&or_empty(get(step, "run")));
                let lane_step = lines.iter().any(|line| LANE.match_(line).is_some());
                let mut reported = false;
                for line in &lines {
                    if let Some(prep) = PREP.match_(line) {
                        if prep.g(1) == PROVISIONER && prep.g(2).is_empty() {
                            if lane_step {
                                provisioned = true;
                            } else if path != KCONFIG_ACTION_FILE {
                                failures.push(format!(
                                    "{path} [{job}] `{name}`: runs the provisioner in a step \
                                     that runs no lane; use `uses: {KCONFIG_ACTION}` instead"
                                ));
                            }
                            continue;
                        }
                    }
                    if RECIPE.search(line).is_some() && path != KCONFIG_ACTION_FILE {
                        failures.push(format!(
                            "{path} [{job}] `{name}`: installs the Kconfig interpreter by a \
                             recipe of its own ({}); the one preparation is \
                             `uses: {KCONFIG_ACTION}`",
                            py::py_repr_str(line)
                        ));
                        continue;
                    }
                    let Some(what) = reaching(line, callers, namer) else {
                        continue;
                    };
                    if reported {
                        continue;
                    }
                    reported = true;
                    seen += 1;
                    if !provisioned {
                        failures.push(format!(
                            "{path} [{job}] `{name}`: runs {what}, which reaches the pinned \
                             Kconfig interpreter through the build configuration reader, with no \
                             `uses: {KCONFIG_ACTION}` before it in the job"
                        ));
                    }
                }
            }
        }
    }
    (failures, seen)
}

// ── rule 4: a run in flight on main is never cancelled ──────────────────────

/// `doc.get("on", doc.get(True))`: PyYAML reads the key `on` as True.
fn on_value(doc: &Y) -> &Y {
    let Y::Map(rows) = doc else {
        return &NULL;
    };
    if let Some((_, v)) = rows.iter().find(|(k, _)| is_str(k, "on")) {
        return v;
    }
    rows.iter()
        .find(|(k, _)| matches!(k, Y::Bool(true)) || matches!(k, Y::Int(n) if n == "1"))
        .map_or(&NULL, |(_, v)| v)
}

/// Whether a push to `main` starts the workflow.
pub fn pushes_main(doc: &Y) -> bool {
    let on = on_value(doc);
    if is_str(on, "push")
        || (matches!(on, Y::List(_)) && items(on).iter().any(|v| is_str(v, "push")))
    {
        return true;
    }
    let Some(push) = on.get("push") else {
        return false;
    };
    if !matches!(push, Y::Map(_)) {
        return true;
    }
    let listed = |key: &str| -> Vec<String> {
        match get(push, key) {
            Y::List(values) => values.iter().map(Y::py_str).collect(),
            other => vec![other.py_str()],
        }
    };
    let main = "main".to_string();
    if push.get("branches").is_some() {
        return listed("branches").contains(&main);
    }
    if push.get("branches-ignore").is_some() {
        return !listed("branches-ignore").contains(&main);
    }
    push.get("tags").is_none() && push.get("tags-ignore").is_none()
}

/// The one `cancel-in-progress` other than `false` rule 4 takes: false on every push and dispatch,
/// so a run of main is never cut, and true on a pull request, whose run judges a head its next
/// push replaces (docs/design/commit-verdicts.md, 1).
pub const CANCEL_PULL_REQUESTS: &str = "${{ github.event_name == 'pull_request' }}";

/// Rule 4: `(failures, workflows a push to main starts)`.
pub fn concurrency_check(docs: &Docs) -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let mut seen = 0;
    for (path, doc) in docs {
        let Some(Y::Map(jobs)) = doc.get("jobs") else {
            continue;
        };
        if !pushes_main(doc) {
            continue;
        }
        seen += 1;
        let group = get(doc, "concurrency");
        if !matches!(group, Y::Map(_)) {
            failures.push(format!(
                "{path}: a push to main starts it and it has no concurrency group with \
                 `cancel-in-progress: false`, so nothing bounds its queue or protects a run in \
                 flight"
            ));
        } else {
            let cancel = get(group, "cancel-in-progress");
            if !matches!(cancel, Y::Bool(false)) && !is_str(cancel, CANCEL_PULL_REQUESTS) {
                failures.push(format!(
                    "{path}: `cancel-in-progress` is {}, not false nor {CANCEL_PULL_REQUESTS}: a \
                     landing would cancel the run in flight and main would keep no graded commit",
                    repr(cancel)
                ));
            }
            if !or_empty(get(group, "group")).contains("github.ref") {
                failures.push(format!(
                    "{path}: the concurrency group {} is not keyed by `github.ref`: another \
                     ref's run would replace main's waiting one",
                    repr(get(group, "group"))
                ));
            }
        }
        for (job_id, job) in jobs {
            if matches!(job, Y::Map(_)) && job.get("concurrency").is_some() {
                failures.push(format!(
                    "{path} [{}]: a job-level concurrency group replaces a waiting job of an \
                     earlier run, which then reports `cancelled` for a job it never ran",
                    job_id.py_str()
                ));
            }
        }
    }
    (failures, seen)
}

/// The workflows and actions of the tree, as `yaml.safe_load` reads each (`or {}`).
pub fn load_tree(corpus: &Corpus) -> Result<Docs, String> {
    let mut docs = Docs::new();
    for path in corpus.under(".github") {
        let workflow = path
            .strip_prefix(".github/workflows/")
            .is_some_and(|name| !name.contains('/') && name.ends_with(".yml"));
        let action = path.starts_with(".github/actions/") && path.ends_with("/action.yml");
        if !workflow && !action {
            continue;
        }
        let Some(text) = corpus.text(&path).map_err(|e| e.to_string())? else {
            continue;
        };
        let doc = yaml::safe_load(text).map_err(|e| format!("{path}: {e}"))?;
        docs.insert(
            path,
            if doc.truthy() {
                doc
            } else {
                Y::Map(Vec::new())
            },
        );
    }
    Ok(docs)
}

/// One rule's verdict into `report`; 1 when it failed or saw nothing to judge.
fn verdict(
    report: &mut Report,
    label: &str,
    failures: &[String],
    seen: usize,
    zero: &str,
    ok: &str,
) -> u8 {
    if seen == 0 {
        report.err(format!("{label} FAIL: {zero}"));
        return 1;
    }
    if !failures.is_empty() {
        report.err(format!("{label} FAIL:"));
        for f in failures {
            report.err(format!("  - {f}"));
        }
        return 1;
    }
    report.out(format!("{label}: OK -- {ok}"));
    0
}

/// The readers the tree's registry declares; none for a tree with no registry.
fn tree_readers(corpus: &Corpus) -> Result<Readers, String> {
    let Some(text) = corpus.text(REGISTRY).map_err(|e| e.to_string())? else {
        return Ok(Readers::new());
    };
    super::workflow_cache_budget_gate::json_loads(text)
        .map(|registry| declared_readers(&registry))
        .map_err(|e| format!("{REGISTRY}: {e}"))
}

/// What the three rules find in the tree. A rule that finds nothing to judge says so in Layer C0
/// alone, as a tree that never held it is no change's.
fn changed(corpus: &Corpus) -> Result<Vec<Found>, String> {
    let docs = load_tree(corpus)?;
    let (mut failures, _) = check(&docs, &tree_readers(corpus)?);
    let mut namer = Namer::default();
    let (callers, unread) = reader_callers(corpus, &mut namer)?;
    failures.extend(unread);
    failures.extend(kconfig_check(&docs, &callers, &mut namer).0);
    failures.extend(concurrency_check(&docs).0);
    Ok(failures.into_iter().map(Found::at_line).collect())
}

/// Whether `path` holds a workflow, an action or their registry. A script that comes to reach the
/// configuration reader is a step's finding too, and is left to Layer C0: a script is moved by
/// most changes, and each would read them all.
fn is_subject(path: &str) -> bool {
    path == REGISTRY || (path.starts_with(".github/") && path.ends_with(".yml"))
}

/// The script's `main()` over a corpus.
pub fn run_check(corpus: &Corpus) -> Report {
    let docs = match load_tree(corpus) {
        Ok(docs) => docs,
        Err(e) => return Report::refused(e),
    };
    let readers = match tree_readers(corpus) {
        Ok(readers) => readers,
        Err(e) => return Report::refused(e),
    };
    let mut report = Report::default();
    let (failures, seen) = check(&docs, &readers);
    report.out(format!(
        "workflow-cache-save: {seen} cache step(s) across {} workflow/action file(s)",
        docs.len()
    ));
    let mut rc = verdict(
        &mut report,
        "workflow-cache-save",
        &failures,
        seen,
        "parsed ZERO cache steps. This repository has dozens, so the reader stopped reading; a \
         green here would grade nothing.",
        "no combined cache, and every restore has its save",
    );

    let mut namer = Namer::default();
    let (callers, mut failures) = match reader_callers(corpus, &mut namer) {
        Ok(found) => found,
        Err(e) => {
            report.err(e);
            report.code = 1;
            return report;
        }
    };
    let (more, seen) = kconfig_check(&docs, &callers, &mut namer);
    failures.extend(more);
    let names: Vec<&str> = callers.keys().map(String::as_str).collect();
    report.out(format!(
        "workflow-kconfig: {seen} step(s) reach the build configuration reader; {} script(s) \
         under scripts/ reach it without provisioning: {}",
        callers.len(),
        names.join(", ")
    ));
    rc |= verdict(
        &mut report,
        "workflow-kconfig",
        &failures,
        seen,
        "no step reaches the build configuration reader, so the derivation stopped reading; the \
         Platform jobs alone run it in a dozen steps.",
        &format!(
            "every such step has `uses: {KCONFIG_ACTION}` before it in its job, and no other \
             recipe installs the interpreter"
        ),
    );

    let (failures, seen) = concurrency_check(&docs);
    report.out(format!(
        "workflow-concurrency: {seen} workflow(s) start on a push to main"
    ));
    rc |= verdict(
        &mut report,
        "workflow-concurrency",
        &failures,
        seen,
        "no workflow starts on a push to main, so the reader stopped reading.",
        "each is grouped by ref and never cancels a run in flight",
    );
    report.code = rc;
    report
}

/// The gate.
pub struct WorkflowCacheSave;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WorkflowCacheSave;

impl Gate for WorkflowCacheSave {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify workflow_cache_save_gate")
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
            Ok(corpus) => run_check(corpus),
            Err(e) => Report::refused(e.to_string()),
        }
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        moved
            .paths
            .iter()
            .any(|path| is_subject(path))
            .then(|| changed(tree))
    }

    fn selftest(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(e.to_string()),
        };
        let mut report = Report::default();
        match selftest_lines(Some(corpus)) {
            Ok((lines, bad)) => {
                for line in lines {
                    report.out(line);
                }
                report.code = u8::from(bad > 0);
            }
            Err(e) => {
                report.err(e);
                report.code = 1;
            }
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv == ["--selftest"] {
            return self.selftest(cx);
        }
        if !argv.is_empty() {
            let mut report = Report::default();
            report.err(format!("usage: {} [--selftest]", prog(self)));
            report.code = 2;
            return report;
        }
        self.check(cx)
    }
}

// ── selftest ─────────────────────────────────────────────────────────────────

fn load(text: &str) -> Y {
    yaml::safe_load(text).expect("a selftest fixture is YAML")
}

fn docs_of(rows: &[(&str, String)]) -> Docs {
    rows.iter()
        .map(|(path, text)| (path.to_string(), load(text)))
        .collect()
}

fn wf(steps: &[&str]) -> String {
    format!("{{jobs: {{j: {{steps: [{}]}}}}}}", steps.join(", "))
}

const RESTORE: &str = "{id: c, uses: actions/cache/restore@v4, with: {path: p, key: k-1}}";
const SAVE_REF: &str =
    "{uses: actions/cache/save@v4, with: {path: p, key: '${{ steps.c.outputs.cache-primary-key }}'}}";
const SAVE_LITERAL: &str = "{uses: actions/cache/save@v4, with: {path: p, key: k-1}}";
const OWN: &str =
    "{id: own, uses: actions/cache/restore@v4, with: {path: p, key: 'c-${{ matrix.target }}-1'}}";
const SAVE_CELL: &str =
    "{uses: actions/cache/save@v4, with: {path: p, key: 'c-${{ matrix.target }}-1'}}";

fn other(reads: &str) -> String {
    format!("{{uses: actions/cache/restore@v4, with: {{path: q, key: '{reads}'}}}}")
}

/// A matrix job whose cells each save `c-<target>-1`, and one restore of `reads` beside its own.
fn matrix_wf(targets: &[&str], reads: &str) -> String {
    format!(
        "{{jobs: {{j: {{strategy: {{matrix: {{target: [{}]}}}}, steps: [{OWN}, {}, {SAVE_CELL}]}}}}}}",
        targets.join(", "),
        other(reads)
    )
}

/// The job of `matrix_wf` with its axis dealt by the run, as the fuzz targets of a night are.
fn matrix_dealt_wf(reads: &str) -> String {
    format!(
        "{{jobs: {{j: {{strategy: {{matrix: {{target: '${{{{ fromJSON(needs.t.outputs.targets) }}}}'}}}}, steps: [{OWN}, {}, {SAVE_CELL}]}}}}}}",
        other(reads)
    )
}

/// One arm's line, as the script prints it.
fn arm_line(ok: bool, label: &str, want: Option<&str>) -> String {
    format!(
        "  {}  {label}: expected {}",
        if ok { "ok " } else { "BAD" },
        want.unwrap_or("clean")
    )
}

fn holds(failures: &[String], want: Option<&str>) -> bool {
    match want {
        None => failures.is_empty(),
        Some(want) => failures.join("\n").contains(want),
    }
}

/// `_judge`: the arm's lines; 1 when the failures are not what the arm claims.
fn judge(lines: &mut Vec<String>, label: &str, failures: &[String], want: Option<&str>) -> usize {
    let ok = holds(failures, want);
    lines.push(arm_line(ok, label, want));
    if !ok && !failures.is_empty() {
        lines.push(format!("         got: {}", failures.join("\n")));
    }
    usize::from(!ok)
}

type Case = (&'static str, Docs, Option<&'static str>);

fn cache_cases() -> Vec<Case> {
    let a = |text: String| docs_of(&[("a.yml", text)]);
    vec![
        (
            "combined cache",
            a(wf(&["{uses: actions/cache@v4}"])),
            Some("COMBINED"),
        ),
        (
            "combined cache, other version",
            a(wf(&["{uses: actions/cache@v3}"])),
            Some("COMBINED"),
        ),
        (
            "restore with no save",
            a(wf(&[RESTORE])),
            Some("never warms"),
        ),
        (
            "save in ANOTHER job does not pair",
            a(format!(
                "{{jobs: {{x: {{steps: [{RESTORE}]}}, y: {{steps: [{SAVE_REF}]}}}}}}"
            )),
            Some("never warms"),
        ),
        ("save by reference pairs", a(wf(&[RESTORE, SAVE_REF])), None),
        (
            "save by verbatim key pairs",
            a(wf(&[RESTORE, SAVE_LITERAL])),
            None,
        ),
        (
            "a restore of another matrix cell's cache pairs by that cell's save",
            a(matrix_wf(&["pcap", "term"], "c-pcap-1")),
            None,
        ),
        (
            "a restore of a cell the matrix does not run does not pair",
            a(matrix_wf(&["live", "term"], "c-pcap-1")),
            Some("never warms"),
        ),
        (
            "a restore of another cell's cache pairs by a save whose axis the run deals",
            a(matrix_dealt_wf("c-pcap-1")),
            None,
        ),
        (
            "a dealt axis pairs only a key of the save's shape",
            a(matrix_dealt_wf("d-pcap-1")),
            Some("never warms"),
        ),
        (
            "a dealt axis stands for one value, not for the text around it",
            a(matrix_dealt_wf("c-pcap-2")),
            Some("never warms"),
        ),
        (
            "an axis the job does not declare is not expanded",
            a(wf(&[OWN, &other("c-pcap-1"), SAVE_CELL])),
            Some("never warms"),
        ),
        (
            "composite action is read",
            docs_of(&[(
                "x/action.yml",
                "{runs: {using: composite, steps: [{uses: actions/cache@v4}]}}".to_string(),
            )]),
            Some("COMBINED"),
        ),
    ]
}

const USE: &str = "{name: kconfig, uses: ./.github/actions/kconfig-interpreter}";
const REACH: &str = "{name: reach, run: 'bash scripts/pico-c-program.sh x.c'}";
const DIRECT: &str = r#"{name: direct, run: 'args="$(python scripts/lib/wz_config.py --resolve-features pico p.conf)"'}"#;
const COMMENT: &str = "{name: comment, run: \"# python scripts/lib/wz_config.py\\ntrue\"}";
const ACTION: &str =
    "{runs: {using: composite, steps: [{shell: bash, run: 'bash scripts/provision-kconfiglib.sh'}]}}";
const LOCAL_COMPOSITE: &str = ".github/actions/p/action.yml";

/// `tree(*steps, extra)`: the action and one workflow job of `steps`, then `extra` over them.
fn kconfig_tree(steps: &[&str], extra: &[(&str, String)]) -> Docs {
    let mut docs = docs_of(&[
        (KCONFIG_ACTION_FILE, ACTION.to_string()),
        ("w.yml", wf(steps)),
    ]);
    docs.extend(docs_of(extra));
    docs
}

fn kconfig_callers() -> BTreeMap<String, String> {
    BTreeMap::from([(
        "pico-c-program.sh".to_string(),
        format!("runs {READER_NAME}"),
    )])
}

fn kconfig_cases() -> Vec<Case> {
    let pip = "{name: pip, run: 'python -m pip install --require-hashes -r scripts/requirements-kconfig.txt'}";
    vec![
        (
            "a step reaching the reader with nothing before it",
            kconfig_tree(&[REACH], &[]),
            Some(UNPROVISIONED),
        ),
        ("the action before it provisions it", kconfig_tree(&[USE, REACH], &[]), None),
        ("the action after it does not", kconfig_tree(&[REACH, USE], &[]), Some(UNPROVISIONED)),
        ("the reader named on a line of the step", kconfig_tree(&[DIRECT], &[]), Some(UNPROVISIONED)),
        (
            "the action in another job does not count",
            docs_of(&[
                (KCONFIG_ACTION_FILE, ACTION.to_string()),
                ("w.yml", format!("{{jobs: {{x: {{steps: [{USE}]}}, y: {{steps: [{REACH}]}}}}}}")),
            ]),
            Some(UNPROVISIONED),
        ),
        (
            "a local composite action that uses the action provisions the job",
            kconfig_tree(
                &["{uses: ./.github/actions/p}", REACH],
                &[(LOCAL_COMPOSITE, format!("{{runs: {{steps: [{USE}]}}}}"))],
            ),
            None,
        ),
        (
            "a composite action reaching the reader is held on its own",
            kconfig_tree(&[], &[(LOCAL_COMPOSITE, format!("{{runs: {{steps: [{REACH}]}}}}"))]),
            Some(UNPROVISIONED),
        ),
        (
            "pip handed the pin file is a recipe of its own",
            kconfig_tree(&[pip, USE, REACH], &[]),
            Some("recipe of its own"),
        ),
        (
            "the provisioner's line in a step that runs no lane",
            kconfig_tree(&["{name: bare, run: 'bash scripts/provision-kconfiglib.sh'}", REACH], &[]),
            Some("runs no lane"),
        ),
        (
            "the provisioner's line in a lane step is the planner's form",
            kconfig_tree(
                &["{name: lane, run: \"bash scripts/provision-kconfiglib.sh\\nbash scripts/run-ci.sh --layer E\"}"],
                &[],
            ),
            None,
        ),
        (
            "an action that no longer runs the provisioner",
            kconfig_tree(
                &[USE, REACH],
                &[(KCONFIG_ACTION_FILE, "{runs: {steps: [{run: 'true'}]}}".to_string())],
            ),
            Some("no longer runs"),
        ),
        ("a comment naming the reader is not a call", kconfig_tree(&[COMMENT], &[]), None),
    ]
}

const SELFTEST_READER: &str = concat!(
    "def kconfiglib_module():\n    return None\n\n",
    "def resolve(fragments):\n    return kconfiglib_module()\n\n",
    "def features(path):\n    return resolve([path])\n\n",
    "def table():\n    return 1\n",
);

const PYTHON_CASES: [(&str, &str, Option<&str>); 6] = [
    (
        "a call of a reaching function",
        "import wz_config\nwz_config.features(1)\n",
        Some("calls wz_config.features"),
    ),
    (
        "a call of a function that reaches nothing",
        "import wz_config\nwz_config.table()\n",
        None,
    ),
    (
        "a reaching function imported by name",
        "from wz_config import features\n",
        Some("imports wz_config.features"),
    ),
    (
        "the module imported under another name",
        "import wz_config as wc\nwc.resolve([])\n",
        Some("calls wz_config.resolve"),
    ),
    (
        "the reader's path as a subprocess argument",
        "cmd = ['python3', 'scripts/lib/wz_config.py']\n",
        Some("runs wz_config.py"),
    ),
    (
        "the reader named in a sentence",
        "print('run scripts/lib/wz_config.py first')\n",
        None,
    ),
];

/// The scratch tree of the callers arm, with `reader` as the reader.
fn callers_tree(reader: &str) -> Corpus {
    Corpus::in_memory([
        (READER, reader.to_string()),
        ("scripts/a.sh", format!("#!/bin/sh\npython3 {READER} --x\n")),
        ("scripts/b.sh", "#!/bin/sh\nbash scripts/a.sh\n".to_string()),
        (
            "scripts/c.sh",
            format!("#!/bin/sh\nbash {PROVISIONER}\npython3 {READER} --x\n"),
        ),
        (
            "scripts/d.sh",
            format!("#!/bin/sh\n# python3 {READER}\ntrue\n"),
        ),
        (
            "scripts/e.py",
            "import wz_config\nwz_config.resolve([])\n".to_string(),
        ),
    ])
}

/// Rule 3 over fixtures: `(arms, bad)`.
fn selftest_kconfig(lines: &mut Vec<String>) -> Result<(usize, usize), String> {
    let callers = kconfig_callers();
    let mut namer = Namer::default();
    let mut bad = 0;
    let cases = kconfig_cases();
    for (label, docs, want) in &cases {
        let (failures, _) = kconfig_check(docs, &callers, &mut namer);
        bad += judge(lines, label, &failures, *want);
    }
    let mut arms = cases.len();

    let (_, seen) = kconfig_check(&kconfig_tree(&[COMMENT], &[]), &callers, &mut namer);
    arms += 1;
    let counted = if seen == 0 {
        Vec::new()
    } else {
        vec![format!("counted {seen}")]
    };
    bad += judge(
        lines,
        "a comment is not counted as a step reaching the reader",
        &counted,
        None,
    );

    let functions = interpreter_functions(SELFTEST_READER)?;
    arms += 1;
    let want: BTreeSet<String> = ["kconfiglib_module", "resolve", "features"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let got = if functions == want {
        Vec::new()
    } else {
        let names: Vec<&String> = functions.iter().collect();
        vec![format!("got {}", crate::text::py_str_list(&names))]
    };
    bad += judge(
        lines,
        "the reader's functions are the seeds and their callers, and no other",
        &got,
        None,
    );
    for (label, source, want) in PYTHON_CASES {
        let why: Vec<String> = python_reaches(source, &functions).into_iter().collect();
        arms += 1;
        bad += judge(lines, &format!("python: {label}"), &why, want);
    }

    let (found, mut failures) = reader_callers(&callers_tree(SELFTEST_READER), &mut namer)?;
    arms += 1;
    let expected = ["a.sh", "b.sh", "e.py"];
    if !found.keys().map(String::as_str).eq(expected) {
        let names: Vec<&String> = found.keys().collect();
        failures.push(format!("got {}", crate::text::py_str_list(&names)));
    }
    bad += judge(
        lines,
        "callers: a direct one, one through it and a python one; not one that provisions \
         itself, not a comment",
        &failures,
        None,
    );
    let (_, failures) = reader_callers(&callers_tree("def table():\n    return 1\n"), &mut namer)?;
    arms += 1;
    bad += judge(
        lines,
        "a reader without the seed functions",
        &failures,
        Some("no longer defines"),
    );
    Ok((arms, bad))
}

const REF_GROUP: &str =
    "{group: '${{ github.workflow }}-${{ github.ref }}', cancel-in-progress: false}";
const MAIN_PUSH: &str = "{push: {branches: [main]}}";
const TAGS: &str = "{push: {tags: ['v*']}}";

/// `wf(on, concurrency, job, key)` of the concurrency arms.
fn on_wf(on: &str, concurrency: Option<&str>, job: Option<&str>, bool_key: bool) -> Docs {
    let key = if bool_key { "on" } else { "'on'" };
    let mut text = format!(
        "{key}: {on}\njobs: {{j: {}}}\n",
        job.unwrap_or("{steps: []}")
    );
    if let Some(group) = concurrency {
        text.push_str(&format!("concurrency: {group}\n"));
    }
    docs_of(&[(".github/workflows/w.yml", text)])
}

fn concurrency_cases() -> Vec<Case> {
    let w = |on: &str, group: Option<&str>| on_wf(on, group, None, false);
    vec![
        ("grouped by ref, never cancelling", w(MAIN_PUSH, Some(REF_GROUP)), None),
        (
            "under the key PyYAML reads `on` as",
            on_wf(MAIN_PUSH, Some(REF_GROUP), None, true),
            None,
        ),
        (
            "cancel-in-progress true",
            w(MAIN_PUSH, Some("{group: '${{ github.workflow }}-${{ github.ref }}', cancel-in-progress: true}")),
            Some("not false"),
        ),
        (
            "cancel-in-progress as an expression",
            w(
                MAIN_PUSH,
                Some("{group: '${{ github.workflow }}-${{ github.ref }}', cancel-in-progress: \"${{ github.ref != 'refs/heads/main' }}\"}"),
            ),
            Some("not false"),
        ),
        (
            "cancelling a pull request's run alone",
            w(
                MAIN_PUSH,
                Some("{group: '${{ github.workflow }}-${{ github.ref }}', cancel-in-progress: \"${{ github.event_name == 'pull_request' }}\"}"),
            ),
            None,
        ),
        (
            "cancelling on a push too",
            w(
                MAIN_PUSH,
                Some("{group: '${{ github.workflow }}-${{ github.ref }}', cancel-in-progress: \"${{ github.event_name != 'pull_request' }}\"}"),
            ),
            Some("not false"),
        ),
        ("no concurrency group", w(MAIN_PUSH, None), Some("no concurrency group")),
        (
            "a group not keyed by ref",
            w(MAIN_PUSH, Some("{group: ci, cancel-in-progress: false}")),
            Some("not keyed"),
        ),
        (
            "a job-level group",
            on_wf(MAIN_PUSH, Some(REF_GROUP), Some("{concurrency: x, steps: []}"), false),
            Some("job-level"),
        ),
        ("a push of every branch", w("{push: null}", None), Some("no concurrency group")),
        (
            "main not ignored",
            w("{push: {branches-ignore: [dev]}}", None),
            Some("no concurrency group"),
        ),
        ("a tag push is not held", w(TAGS, None), None),
        (
            "a schedule is not held",
            w("{schedule: [{cron: '1 1 * * *'}]}", None),
            None,
        ),
    ]
}

/// Rule 4 over fixtures: `(arms, bad)`.
fn selftest_concurrency(lines: &mut Vec<String>) -> (usize, usize) {
    let cases = concurrency_cases();
    let mut bad = 0;
    for (label, docs, want) in &cases {
        let (failures, _) = concurrency_check(docs);
        bad += judge(lines, &format!("concurrency: {label}"), &failures, *want);
    }
    let (_, seen) = concurrency_check(&on_wf(TAGS, None, None, false));
    let counted = if seen == 0 {
        Vec::new()
    } else {
        vec![format!("counted {seen}")]
    };
    bad += judge(lines, "a tag push is not counted", &counted, None);
    (cases.len() + 1, bad)
}

fn get_mut<'y>(y: &'y mut Y, key: &str) -> Option<&'y mut Y> {
    match y {
        Y::Map(rows) => rows
            .iter_mut()
            .find(|(k, _)| is_str(k, key))
            .map(|(_, v)| v),
        _ => None,
    }
}

/// `d[key] = value`.
fn set(y: &mut Y, key: &str, value: Y) {
    if let Some(slot) = get_mut(y, key) {
        *slot = value;
    } else if let Y::Map(rows) = y {
        rows.push((Y::Str(key.to_string()), value));
    }
}

/// Rules 3 and 4 on the tree's own workflows, then on copies mutated: `(arms, bad)`.
fn selftest_live(lines: &mut Vec<String>, corpus: &Corpus) -> Result<(usize, usize), String> {
    let docs = load_tree(corpus)?;
    let mut namer = Namer::default();
    let (callers, mut failures) = reader_callers(corpus, &mut namer)?;
    let (more, seen) = kconfig_check(&docs, &callers, &mut namer);
    failures.extend(more);
    if seen == 0 {
        failures.push("no subject".to_string());
    }
    let mut bad = judge(lines, "rule 3 holds on this tree", &failures, None);
    let (mut failures, seen) = concurrency_check(&docs);
    if seen == 0 {
        failures.push("no subject".to_string());
    }
    bad += judge(lines, "rule 4 holds on this tree", &failures, None);

    let mut stripped = docs.clone();
    for (path, doc) in stripped.iter_mut() {
        if !path.starts_with(".github/workflows/") {
            continue;
        }
        let Some(Y::Map(jobs)) = get_mut(doc, "jobs") else {
            continue;
        };
        for (_, job) in jobs.iter_mut() {
            if let Some(Y::List(steps)) = get_mut(job, "steps") {
                steps
                    .retain(|s| !(matches!(s, Y::Map(_)) && action_of(&uses(s)) == KCONFIG_ACTION));
            }
        }
    }
    let (failures, _) = kconfig_check(&stripped, &callers, &mut namer);
    let in_workflows: Vec<String> = failures
        .into_iter()
        .filter(|f| f.starts_with(".github/workflows/"))
        .collect();
    bad += judge(
        lines,
        "the workflows' uses of the action taken out",
        &in_workflows,
        Some(UNPROVISIONED),
    );

    let mut cancelling = docs;
    for doc in cancelling.values_mut() {
        if matches!(get(doc, "concurrency"), Y::Map(_)) && pushes_main(doc) {
            if let Some(group) = get_mut(doc, "concurrency") {
                set(group, "cancel-in-progress", Y::Bool(true));
            }
        }
    }
    let (failures, _) = concurrency_check(&cancelling);
    bad += judge(
        lines,
        "main's runs made cancellable",
        &failures,
        Some("not false"),
    );
    Ok((4, bad))
}

/// The selftest's lines and how many arms misbehaved; the arms over the tree's own workflows
/// run when `live` is given. An error is what the script dies on.
/// The arms of a declared reader: (arms, the arms that did not behave as claimed).
fn selftest_readers(lines: &mut Vec<String>) -> (usize, usize) {
    let registry = super::workflow_cache_budget_gate::json_loads(
        r#"{"classes": [{"id": "k", "kind": "actions-cache", "prefixes": ["k-"], "readers": ["a.yml:j"]},
                        {"id": "o", "kind": "rust-cache", "prefixes": ["k-"], "readers": ["b.yml:j"]}]}"#,
    )
    .expect("the fixture registry reads");
    let readers = declared_readers(&registry);
    let restore = |file: &str| docs_of(&[(file, wf(&[RESTORE]))]);
    let mut bad = 0;
    // Red if a declared reader's restore is held to a save its job does not make.
    let (failures, _) = check(&restore("a.yml"), &readers);
    bad += judge(
        lines,
        "a declared reader's restore needs no save in its job",
        &failures,
        None,
    );
    // Red if a job the registry does not name, or names only for a rust-cache class, skips the save.
    let (failures, _) = check(&restore("b.yml"), &readers);
    bad += judge(
        lines,
        "a restore of a job no actions-cache class declares a reader",
        &failures,
        Some("never warms"),
    );
    let other_key = docs_of(&[("a.yml", wf(&[&other("z-1")]))]);
    let (failures, _) = check(&other_key, &readers);
    bad += judge(
        lines,
        "a declared reader's restore of another class's key",
        &failures,
        Some("never warms"),
    );
    (3, bad)
}

pub fn selftest_lines(live: Option<&Corpus>) -> Result<(Vec<String>, usize), String> {
    let mut lines = Vec::new();
    let mut bad = 0;
    let cases = cache_cases();
    for (label, docs, want) in &cases {
        let (failures, _) = check(docs, &Readers::new());
        let ok = holds(&failures, *want);
        lines.push(arm_line(ok, label, *want));
        bad += usize::from(!ok);
    }
    let (arms0, more0) = selftest_readers(&mut lines);
    bad += more0;
    let (_, seen) = check(
        &docs_of(&[("a.yml", wf(&["{run: 'true'}"]))]),
        &Readers::new(),
    );
    if seen != 0 {
        lines.push("  BAD  a workflow with no cache step counted one".to_string());
        bad += 1;
    } else {
        lines.push("  ok   an empty population is seen as zero (main() FAILs on it)".to_string());
    }
    let (arms, more) = selftest_kconfig(&mut lines)?;
    let (arms2, more2) = selftest_concurrency(&mut lines);
    let (arms3, more3) = match live {
        Some(corpus) => selftest_live(&mut lines, corpus)?,
        None => (0, 0),
    };
    let total = cases.len() + arms0 + 1 + arms + arms2 + arms3;
    bad += more + more2 + more3;
    lines.push(format!(
        "  {}/{total} arm(s) behaved as claimed",
        total - bad
    ));
    Ok((lines, bad))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "workflow_cache_save_gate");
    }

    #[test]
    fn workflow_cache_save_fixture_arms_behave_as_claimed() {
        let (lines, bad) = selftest_lines(None).expect("the fixtures read");
        assert_eq!(bad, 0, "{}", lines.join("\n"));
        assert_eq!(
            lines.last().map(String::as_str),
            Some("  53/53 arm(s) behaved as claimed")
        );
        assert_eq!(lines[0], "  ok   combined cache: expected COMBINED");
        assert_eq!(lines[4], "  ok   save by reference pairs: expected clean");
    }

    #[test]
    fn workflow_cache_save_expands_a_save_key_over_its_matrix() {
        let axes = Axes::from([("target".to_string(), vec!["a".to_string(), "b".to_string()])]);
        let key = "c-${{ matrix.target }}-1";
        let got: Vec<String> = written_keys(key, &axes).into_iter().collect();
        assert_eq!(got, [key, "c-a-1", "c-b-1"]);
        let other_axis = Axes::from([("os".to_string(), vec!["x".to_string()])]);
        assert_eq!(written_keys(key, &other_axis).len(), 1);
    }

    #[test]
    fn workflow_cache_save_reads_a_dealt_axis_as_one_value() {
        let dealt = BTreeSet::from(["target".to_string()]);
        let key = "c-${{ matrix.target }}-${{ matrix.os }}-1";
        let got = shape(key, &dealt).expect("the key names a dealt axis");
        assert!(got.fullmatch("c-pcap-${{ matrix.os }}-1").is_some());
        assert!(got.fullmatch("c-pcap-linux-1").is_none());
        assert!(got.fullmatch("c--${{ matrix.os }}-1").is_none());
        assert!(shape(key, &BTreeSet::new()).is_none());
    }

    #[test]
    fn workflow_cache_save_reads_on_as_pyyaml_does() {
        let quoted = load("'on': {push: {branches: [main]}}\njobs: {}\n");
        let bare = load("on: [push]\njobs: {}\n");
        let tags = load("on: {push: {tags: [v1]}}\n");
        assert!(pushes_main(&quoted));
        assert!(pushes_main(&bare));
        assert!(!pushes_main(&tags));
    }

    #[test]
    fn workflow_cache_save_prints_each_rule_over_a_tree() {
        let workflow = concat!(
            "'on': {push: {branches: [main]}}\n",
            "concurrency: {group: 'ci-${{ github.ref }}', cancel-in-progress: false}\n",
            "jobs:\n  j:\n    steps:\n",
            "      - {id: c, uses: actions/cache/restore@v4, with: {path: p, key: k}}\n",
            "      - {uses: actions/cache/save@v4, with: {path: p, key: k}}\n",
            "      - {uses: ./.github/actions/kconfig-interpreter}\n",
            "      - {name: r, run: 'bash scripts/x.sh'}\n",
        );
        let corpus = Corpus::in_memory([
            (".github/workflows/ci.yml", workflow.to_string()),
            (KCONFIG_ACTION_FILE, ACTION.to_string()),
            (READER, SELFTEST_READER.to_string()),
            ("scripts/x.sh", format!("python3 {READER}\n")),
        ]);
        let report = run_check(&corpus);
        assert_eq!(report.stderr, "");
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            concat!(
                "workflow-cache-save: 2 cache step(s) across 2 workflow/action file(s)\n",
                "workflow-cache-save: OK -- no combined cache, and every restore has its save\n",
                "workflow-kconfig: 1 step(s) reach the build configuration reader; 1 script(s) ",
                "under scripts/ reach it without provisioning: x.sh\n",
                "workflow-kconfig: OK -- every such step has `uses: ./.github/actions/",
                "kconfig-interpreter` before it in its job, and no other recipe installs the ",
                "interpreter\n",
                "workflow-concurrency: 1 workflow(s) start on a push to main\n",
                "workflow-concurrency: OK -- each is grouped by ref and never cancels a run in ",
                "flight\n",
            )
        );
    }

    #[test]
    fn workflow_cache_save_answers_a_change_of_a_workflow_or_the_registry() {
        let tree = |readers: &str| {
            Corpus::in_memory([
                (".github/workflows/a.yml", wf(&[RESTORE])),
                (
                    REGISTRY,
                    format!(
                        r#"{{"classes": [{{"id": "k", "kind": "actions-cache", "prefixes": ["k-"], "readers": [{readers}]}}]}}"#
                    ),
                ),
                (KCONFIG_ACTION_FILE, ACTION.to_string()),
                (READER, SELFTEST_READER.to_string()),
            ])
        };
        let said = |tree: &Corpus, path: &str| {
            let found = GATE.change(tree, &Moved::of(&[path]))?.unwrap();
            Some(found.iter().filter(|f| f.text.contains("never")).count())
        };
        for path in [".github/workflows/a.yml", REGISTRY] {
            assert_eq!(said(&tree(""), path), Some(1), "{path}");
            assert_eq!(said(&tree(r#""a.yml:j""#), path), Some(0), "{path}");
        }
        assert_eq!(said(&tree(""), "scripts/lib/a.py"), None);
        // Red if a registry that does not read is taken for one that declares no reader.
        assert!(GATE
            .change(&tree("]"), &Moved::of(&[REGISTRY]))
            .unwrap()
            .is_err());
    }

    #[test]
    fn workflow_cache_save_refuses_a_red_and_an_unknown_argument() {
        let corpus = Corpus::in_memory([(
            ".github/workflows/ci.yml",
            "'on': [push]\njobs: {j: {steps: [{uses: actions/cache@v4}]}}\n".to_string(),
        )]);
        let report = run_check(&corpus);
        assert_eq!(report.code, 1);
        assert!(report.stderr.starts_with("workflow-cache-save FAIL:\n  - .github/workflows/ci.yml [j] `actions/cache@v4`: the COMBINED"));
        assert!(report
            .stderr
            .contains("workflow-kconfig FAIL: no step reaches the build configuration reader"));
        assert!(report
            .stderr
            .contains("workflow-concurrency FAIL:\n  - .github/workflows/ci.yml: a push to main"));
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let refused = GATE.main(&cx, &["--check".to_string()]);
        assert_eq!(
            (refused.code, refused.stderr.as_str()),
            (
                2,
                "usage: wz-verify workflow_cache_save_gate [--selftest]\n"
            )
        );
    }
}
