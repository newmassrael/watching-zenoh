// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `round-fed-gate-reach`: a gate fed by what a round changes (the atomic store or the tracked
//! corpus) must run where the round is judged, in a lane of `scripts/run-ci.sh`, which hosted CI
//! runs on every push to main, or say in `DEFERRED` why not.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh round_fed_gate_reach`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's. `DEFERRED` is the table of the members no lane runs,
//! each with its measured reason.
//!
//! # The rule
//!
//! A gate fed by what a round changes, the atomic store or the tracked corpus, must run where the
//! round is judged, in a lane of `scripts/run-ci.sh`, or say in `DEFERRED` why not. The population
//! is derived from the Python modules under `scripts/lib`: a module whose code names a tracked file
//! or the store, or enumerates the tracked corpus (`git ls-files`, or a glob under a tracked
//! top-level directory), plus whatever imports one, transitively. A module is run when
//! `scripts/run-ci.sh`, or a shell script under `scripts/` it runs or sources, names it on an
//! invocation line or bare in a `*_gates=( .. )` list, or runs it as the gate of a
//! `scripts/wz-verify.sh` line, or when a module so run calls it through `subprocess`, a string
//! reaching the call's arguments; a mention is not a call, and a lane that runs only its
//! `--selftest` reaches it. A member neither run nor deferred is a finding, and so is a `DEFERRED`
//! row whose module left the population or that a lane runs. A module with no `__main__` block is
//! no member: nothing can run it, and what it says is judged where a member imports it. It still
//! carries what feeds it to what imports it, and one that does not parse is a member.
//!
//! # Differences from the script
//! 1. The gate population is the corpus's `scripts/lib/*.py`, where the script globs the
//!    directory: an ignored file there (none is a `.py`) would be read by the script only.
//! 2. The tracked paths and directories (`git ls-files`) are the corpus's entries, which add a
//!    work tree's untracked files git does not ignore; a path that `git ls-files` would quote
//!    (a control character or, under `core.quotePath`, a non-ASCII byte) is matched unquoted.
//! 3. A missing `scripts/run-ci.sh` is a one-line refusal (exit 1) where the script dies with a
//!    traceback (exit 1); a file that is not UTF-8 is read with its bad bytes replaced where
//!    the script dies.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::ast::{Tree, C, K};
use wz_corpus::py::{is_alnum, strip, strip_chars};
use wz_corpus::pyparse::parse;
use wz_corpus::pyre::{self, escape, Re};
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{prog, Context, Found, Gate, Moved, Origin, Reads, Report};
use crate::gates::python_selftest_layer_gate::is_main_guard;
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const LIB_REL: &str = "scripts/lib";
/// What hosted CI runs: the dispatch script of every lane.
const SUBJECT_REL: &str = "scripts/run-ci.sh";
const STORE_PATH: &str = "docs/.atomic/workspace.atomic.json";
const LS_FILES: &str = "ls-files";

/// The call spellings that run another gate.
const SUBPROCESS_CALLS: &[&str] = &["run", "call", "check_call", "check_output", "Popen"];

/// Module, and why no lane of `scripts/run-ci.sh` runs it. Every row is printed on every run.
pub const DEFERRED: &[(&str, &str)] = &[
    (
        "image_top_report.py",
        concat!(
            "R3951 -- its subject is one BUILT ELF named on the command line, and no ",
            "lane builds an image for it. It reaches the round only through its ",
            "import of `scripts/lib/stack_frame_gate.py`, whose frame reader it runs over the ",
            "disassembly. It is an instrument, run by hand on the images of the tree ",
            "before a change and the tree after, and it grades nothing, so a round ",
            "that moves its subject loses no verdict by no lane running it.",
        ),
    ),
    (
        "rocksdb_engine.py",
        concat!(
            "R2806 -- it provisions and verifies the native RocksDB engine the ",
            "non-default test legs link. Hosted CI runs it before those lanes, as ",
            "the rocksdb-engine composite action (.github/actions) through ",
            "scripts/build-rocksdb-engine.sh, which reaches it through a path that ",
            "walks out of its own directory, a spelling this reader does not ",
            "resolve; every use checks the digest, version and five-codec ",
            "flush/reopen probe before exporting the link path, even on a cache hit.",
        ),
    ),
];

static GATE_LIST_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*_gates=\(\s*$", pyre::NONE));
static GATE_LIST_MEMBER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#""([A-Za-z0-9_.-]+\.py)(?:\s[^"]*)?"\s*$"#, pyre::NONE));
/// A gate run as its wz-verify port, by the one entry point that builds and runs it: the port is
/// that gate, so a text running it runs the module of the same name.
static WZ_VERIFY_CALL: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\bscripts/wz-verify\.sh\s+([A-Za-z0-9_]+)\b", pyre::NONE));
/// A shell script sourced: a constant path under `scripts/`, at any depth.
static SOURCED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^\s*(?:if\s+!\s+)?source\s+\"?(scripts/(?:[A-Za-z0-9_.-]+/)*[A-Za-z0-9_.-]+\.sh)\"?"#,
        pyre::NONE,
    )
});
/// A shell script run with bash rather than sourced.
static RUN_SCRIPT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\bbash\s+\"?(scripts/(?:[A-Za-z0-9_.-]+/)*[A-Za-z0-9_.-]+\.sh)\b"#,
        pyre::NONE,
    )
});
static OWN_DIR_BINDING: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"^\s*(?:local\s+|readonly\s+)?([A-Za-z_][A-Za-z0-9_]*)="#,
            r#"\"\$\((?:cd\s+\"\$\(dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\"\)\"\s*&&\s*pwd"#,
            r#"|dirname\s+\"\$(?:0|\{BASH_SOURCE\[0\]\})\")\)\""#,
        ),
        pyre::M,
    )
});

/// The string of a `Constant` str node.
fn const_str(tree: &Tree, id: usize) -> Option<&str> {
    match tree.kind(id) {
        K::Constant(C::Str(s)) => Some(s),
        _ => None,
    }
}

/// Each module by its file name, as Python reads it; none for a text that does not parse.
pub type Modules = BTreeMap<String, Option<Tree>>;

/// Modules a round's own changes feed: the seeds, plus whatever imports them.
pub fn round_fed(
    sources: &Modules,
    corpus_dirs: &BTreeSet<String>,
    corpus_files: &BTreeSet<String>,
) -> BTreeSet<String> {
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    let mut imports: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    let stems: BTreeMap<&str, &str> = sources
        .keys()
        .filter_map(|name| name.strip_suffix(".py").map(|stem| (stem, name.as_str())))
        .collect();

    for (name, tree) in sources {
        let Some(tree) = tree else {
            seeds.insert(name.clone());
            imports.insert(name, BTreeSet::new());
            continue;
        };
        let mut named: BTreeSet<String> = BTreeSet::new();
        let (mut names_corpus, mut globs) = (false, false);
        for id in tree.walk(tree.root) {
            match tree.kind(id) {
                K::Constant(C::Str(value)) => {
                    let trimmed = strip_chars(value, "/");
                    if value.contains(STORE_PATH) {
                        seeds.insert(name.clone());
                    }
                    if corpus_files.contains(trimmed) {
                        seeds.insert(name.clone());
                    }
                    if value == LS_FILES {
                        seeds.insert(name.clone());
                    }
                    if corpus_dirs.contains(trimmed.split('/').next().unwrap_or("")) {
                        names_corpus = true;
                    }
                }
                K::Import(aliases) => {
                    for alias in aliases {
                        if let K::Alias { name, .. } = tree.kind(*alias) {
                            named.insert(name.split('.').next().unwrap_or("").to_string());
                        }
                    }
                }
                K::ImportFrom {
                    module: Some(module),
                    level: 0,
                    ..
                } if !module.is_empty() => {
                    named.insert(module.split('.').next().unwrap_or("").to_string());
                }
                K::Call { func, .. } => {
                    if let K::Attribute { attr, .. } = tree.kind(*func) {
                        if attr == "glob" || attr == "rglob" {
                            globs = true;
                        }
                    }
                }
                _ => {}
            }
        }
        if names_corpus && globs {
            seeds.insert(name.clone());
        }
        imports.insert(
            name,
            named
                .iter()
                .filter_map(|stem| stems.get(stem.as_str()).copied())
                .collect(),
        );
    }

    let mut population = seeds;
    let mut changed = true;
    while changed {
        changed = false;
        for (name, deps) in &imports {
            if !population.contains(*name) && deps.iter().any(|d| population.contains(*d)) {
                population.insert(name.to_string());
                changed = true;
            }
        }
    }
    population
}

/// Which `scripts/lib` modules a shell text names: on an invocation line, bare inside a
/// `*_gates=( .. )` list, or as the gate a `scripts/wz-verify.sh` line runs.
pub fn invocations(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let marker = format!("{LIB_REL}/");
    let mut in_list = false;
    for line in text.split('\n') {
        let stripped = wz_corpus::py::lstrip(line);
        if stripped.starts_with('#') {
            continue;
        }
        if GATE_LIST_OPEN.match_(stripped).is_some() {
            in_list = true;
            continue;
        }
        if in_list {
            if stripped.starts_with(')') {
                in_list = false;
            } else {
                if let Some(member) = GATE_LIST_MEMBER.match_(stripped) {
                    out.insert(member.g(1).to_string());
                }
                continue;
            }
        }
        let mut start = 0;
        while let Some(found) = line[start..].find(&marker) {
            let at = start + found;
            let token: String = line[at + marker.len()..]
                .chars()
                .take_while(|&ch| is_alnum(ch) || "_.-".contains(ch))
                .collect();
            if token.ends_with(".py") {
                out.insert(token);
            }
            start = at + marker.len();
        }
        out.extend(
            WZ_VERIFY_CALL
                .findall(line)
                .into_iter()
                .map(|name| format!("{name}.py")),
        );
    }
    out
}

/// The shell scripts under `scripts/` a text sources, in order.
pub fn sourced_scripts(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        if wz_corpus::py::lstrip(line).starts_with('#') {
            continue;
        }
        if let Some(m) = SOURCED.match_(line) {
            let rel = m.g(1).to_string();
            if !out.contains(&rel) {
                out.push(rel);
            }
        }
    }
    out
}

/// The shell scripts under `scripts/` a text sources or runs with bash, in order.
pub fn shell_scripts(text: &str) -> Vec<String> {
    let mut out = sourced_scripts(text);
    for line in text.split('\n') {
        if wz_corpus::py::lstrip(line).starts_with('#') {
            continue;
        }
        for m in RUN_SCRIPT.finditer(line) {
            let rel = m.g(1).to_string();
            if !out.contains(&rel) {
                out.push(rel);
            }
        }
    }
    out
}

/// `src` with each use of its own-directory variable spelled `<own_dir>/`.
pub fn own_dir_resolved(src: &str, own_dir: &str) -> String {
    let mut names: Vec<String> = Vec::new();
    for name in OWN_DIR_BINDING.findall(src) {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    let mut out = src.to_string();
    for name in names {
        let name = escape(&name);
        let pattern = Re::new(&format!(r#"\"?\$(?:{name}|\{{{name}\}})/"#), pyre::NONE);
        out = pattern.sub_str(&out, &format!("{own_dir}/"));
    }
    out
}

/// The text of every shell script `text` reaches, and every script those reach.
pub fn library_closure(text: &str, read: impl Fn(&str) -> Option<String>) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut frontier = shell_scripts(text);
    while !frontier.is_empty() {
        let rel = frontier.remove(0);
        if !seen.insert(rel.clone()) {
            continue;
        }
        let Some(src) = read(&rel) else {
            continue;
        };
        let own_dir = rel.rsplit_once('/').map_or(rel.as_str(), |(dir, _)| dir);
        let src = own_dir_resolved(&src, own_dir);
        frontier.extend(shell_scripts(&src));
        parts.push(src);
    }
    parts.join("\n")
}

/// The population modules a string under `id` names.
fn py_names(tree: &Tree, id: usize, population: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for sub in tree.walk(id) {
        if let Some(value) = const_str(tree, sub) {
            let stripped = strip(value);
            let name = stripped.rsplit('/').next().unwrap_or(stripped);
            if population.contains(name) {
                found.insert(name.to_string());
            }
        }
    }
    found
}

/// Which population modules this module runs: a string naming one that reaches the arguments
/// of a `subprocess` call, written there, bound to a name first, or returned by a function of the
/// module the arguments name.
pub fn module_invocations(src: &str, population: &BTreeSet<String>) -> BTreeSet<String> {
    parse(src).map_or_else(
        |_| BTreeSet::new(),
        |tree| tree_invocations(&tree, population),
    )
}

/// [`module_invocations`] of a module already read.
fn tree_invocations(tree: &Tree, population: &BTreeSet<String>) -> BTreeSet<String> {
    let mut bindings: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for id in tree.walk(tree.root) {
        match tree.kind(id) {
            K::Assign { targets, value } => {
                let found = py_names(tree, *value, population);
                if !found.is_empty() {
                    for target in targets {
                        if let Some(name) = tree.name_id(*target) {
                            bindings
                                .entry(name.to_string())
                                .or_default()
                                .extend(found.iter().cloned());
                        }
                    }
                }
            }
            K::AnnAssign {
                target,
                value: Some(value),
                ..
            } => {
                let found = py_names(tree, *value, population);
                if !found.is_empty() {
                    if let Some(name) = tree.name_id(*target) {
                        bindings.entry(name.to_string()).or_default().extend(found);
                    }
                }
            }
            K::FunctionDef { name, .. } => {
                for sub in tree.walk(id) {
                    if let K::Return(Some(value)) = tree.kind(sub) {
                        let found = py_names(tree, *value, population);
                        if !found.is_empty() {
                            bindings.entry(name.clone()).or_default().extend(found);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    let mut out = BTreeSet::new();
    for id in tree.walk(tree.root) {
        let K::Call {
            func,
            args,
            keywords,
        } = tree.kind(id)
        else {
            continue;
        };
        let callee = match tree.kind(*func) {
            K::Attribute { attr, .. } => attr.as_str(),
            K::Name { id, .. } => id.as_str(),
            _ => "",
        };
        if !SUBPROCESS_CALLS.contains(&callee) {
            continue;
        }
        let values = keywords.iter().filter_map(|kw| match tree.kind(*kw) {
            K::Keyword { value, .. } => Some(*value),
            _ => None,
        });
        for arg in args.iter().copied().chain(values) {
            out.extend(py_names(tree, arg, population));
            for sub in tree.walk(arg) {
                if let Some(bound) = tree.name_id(sub).and_then(|name| bindings.get(name)) {
                    out.extend(bound.iter().cloned());
                }
            }
        }
    }
    out
}

/// Every population gate the subject runs, and those it reaches only through another.
pub fn reachable_from(
    text: &str,
    sources: &Modules,
    population: &BTreeSet<String>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let direct = invocations(text);
    let mut reachable = direct.clone();
    let mut frontier: Vec<String> = direct.iter().cloned().collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(name) = frontier.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        let Some(Some(tree)) = sources.get(&name) else {
            continue;
        };
        for dep in tree_invocations(tree, population) {
            reachable.insert(dep.clone());
            if !seen.contains(&dep) {
                frontier.push(dep);
            }
        }
    }
    let indirect = reachable.difference(&direct).cloned().collect();
    (reachable, indirect)
}

/// The findings and the population's size.
pub fn findings_from(
    population: &BTreeSet<String>,
    invoked: &BTreeSet<String>,
    deferred: &[(&str, &str)],
) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    if population.is_empty() {
        out.push(
            "no module under scripts/lib reads the atomic store or enumerates the tracked \
             corpus. The derivation found nothing to grade, which reads exactly like a clean \
             surface and is not one -- a round in this workspace changes those subjects nearly \
             every time."
                .to_string(),
        );
        return (out, 0);
    }
    let deferred_names: BTreeSet<&str> = deferred.iter().map(|(name, _)| *name).collect();
    for name in population {
        if invoked.contains(name) || deferred_names.contains(name.as_str()) {
            continue;
        }
        out.push(format!(
            "`{name}` is fed by what a round changes -- the atomic store or the tracked corpus \
             -- and no lane of {SUBJECT_REL} runs it, so the round that moves its subject is \
             graded by nothing. Run it in a lane, or add a DEFERRED row saying why not."
        ));
    }
    for name in deferred_names {
        if !population.contains(name) {
            out.push(format!(
                "DEFERRED names `{name}`, which no longer reads either subject. A deferral for \
                 a gate that has left the population is a row nobody will ever re-read: drop it."
            ));
        } else if invoked.contains(name) {
            out.push(format!(
                "DEFERRED says no lane runs `{name}` and {SUBJECT_REL} runs it. One of the two \
                 is stale, and a false deferral is worse than none: it claims a cost that is not \
                 being paid."
            ));
        }
    }
    (out, population.len())
}

/// What the run prints before its verdict.
fn report(
    out: &mut Report,
    population: &BTreeSet<String>,
    invoked: &BTreeSet<String>,
    deferred: &[(&str, &str)],
    indirect: &BTreeSet<String>,
) {
    let ran = population.iter().filter(|n| invoked.contains(*n)).count();
    let deferred_sorted: BTreeMap<&str, &str> = deferred.iter().copied().collect();
    out.out(format!(
        "round-fed-gate-reach: {} gate(s) are fed by what a round changes, {ran} run in \
         {SUBJECT_REL}, {} deferred",
        population.len(),
        deferred_sorted.len()
    ));
    let via: Vec<&str> = indirect
        .iter()
        .filter(|n| population.contains(*n))
        .map(String::as_str)
        .collect();
    if !via.is_empty() {
        out.out(format!(
            "  reached INDIRECTLY, by a gate a lane runs: {}",
            via.join(", ")
        ));
    }
    for (name, why) in deferred_sorted {
        out.out(format!("  deferred: {name} -- {why}"));
    }
}

/// The file name of a Python module directly under `scripts/lib`, a gate of the population.
fn module_name(path: &str) -> Option<&str> {
    path.strip_prefix(LIB_REL)?
        .strip_prefix('/')
        .filter(|name| !name.contains('/') && name.ends_with(".py"))
}

/// Whether a module is run as a program: it has a `__main__` block at its top.
fn is_program(tree: &Tree) -> bool {
    tree.body().iter().any(|stmt| is_main_guard(tree, *stmt))
}

/// Every Python gate directly under `scripts/lib`.
fn modules(corpus: &Corpus) -> Modules {
    let files: Vec<&SourceFile> = corpus
        .files_in(&[format!("{LIB_REL}/*.py")])
        .filter(|file| module_name(file.path()).is_some())
        .collect();
    corpus
        .par_map(&files, |file| {
            let name = module_name(file.path())?;
            Some((name.to_string(), parse(file.text().ok()?).ok()))
        })
        .into_iter()
        .flatten()
        .collect()
}

/// The gates a round's changes feed, and those a lane runs.
struct Reach {
    population: BTreeSet<String>,
    invoked: BTreeSet<String>,
    indirect: BTreeSet<String>,
}

/// The reach of the lanes over the gates of `corpus`; the error says what was not there to read.
fn reach(corpus: &Corpus) -> Result<Reach, String> {
    let sources = modules(corpus);
    let corpus_files: BTreeSet<String> = corpus.entries().keys().cloned().collect();
    let corpus_dirs: BTreeSet<String> = corpus_files
        .iter()
        .filter_map(|p| p.split_once('/').map(|(top, _)| top.to_string()))
        .collect();
    if corpus_dirs.is_empty() {
        return Err("`git ls-files` named no tracked directory, so seed \
             rule 2b graded nothing and the population below is narrower than the rule by an \
             amount nobody measured."
            .to_string());
    }
    if corpus_files.is_empty() {
        return Err("`git ls-files` named no tracked file, so seed rule 1 \
             graded nothing and the population below is narrower than the rule by an amount \
             nobody measured."
            .to_string());
    }
    let population = round_fed(&sources, &corpus_dirs, &corpus_files);
    let mut subject = match corpus.text(SUBJECT_REL) {
        Ok(Some(text)) => text.to_string(),
        Ok(None) => return Err(format!("{SUBJECT_REL} is not there to read")),
        Err(e) => return Err(e.to_string()),
    };
    let closure = library_closure(&subject, |rel| {
        corpus.text(rel).ok().flatten().map(str::to_string)
    });
    subject.push('\n');
    subject.push_str(&closure);
    let (invoked, indirect) = reachable_from(&subject, &sources, &population);
    let population = (population.into_iter())
        .filter(|name| sources[name].as_ref().is_none_or(is_program))
        .collect();
    Ok(Reach {
        population,
        invoked,
        indirect,
    })
}

fn run(corpus: &Corpus) -> Report {
    let Reach {
        population,
        invoked,
        indirect,
    } = match reach(corpus) {
        Ok(reach) => reach,
        Err(why) => return Report::refused(format!("round-fed-gate-reach: FAIL -- {why}")),
    };
    let (findings, size) = findings_from(&population, &invoked, DEFERRED);
    let mut out = Report::default();
    report(&mut out, &population, &invoked, DEFERRED, &indirect);
    if !findings.is_empty() {
        out.code = 1;
        out.err("round-fed-gate-reach: FAIL");
        for finding in findings {
            out.err(format!("  - {finding}"));
        }
        return out;
    }
    out.out(format!(
        "round-fed-gate-reach: OK -- {size} gate(s) accounted for"
    ));
    out
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| s.to_string()).collect()
}

fn sources_of(items: &[(&str, &str)]) -> Modules {
    items
        .iter()
        .map(|(name, src)| (name.to_string(), parse(src).ok()))
        .collect()
}

fn sorted_repr(items: &BTreeSet<String>) -> String {
    py_str_list(&items.iter().collect::<Vec<_>>())
}

/// One arm of the selftest: its line and whether it held.
type Arm = (String, bool);
/// A fixture tree: each module's path and source.
type Files<'a> = Vec<(&'a str, &'a str)>;
/// Module paths.
type Names<'a> = &'a [&'a str];
/// Deferral rows: a module and why.
type Deferrals<'a> = &'a [(&'a str, &'a str)];

fn arm(kind: &str, name: &str, shown: String, ok: bool) -> Arm {
    (
        format!(
            "  [{}] {kind} -- {name}: {shown}",
            if ok { "ok" } else { "FAIL" }
        ),
        ok,
    )
}

const STORE_SEED: &str = "STORE = \"docs/.atomic/workspace.atomic.json\"\n";
const CORPUS_SEED: &str = "D = \"scripts/lib\"\nfor p in D.glob(\"*.py\"):\n    pass\n";

fn fixture_dirs() -> BTreeSet<String> {
    set(&["scripts", "crates", "docs"])
}

/// The closure arms: which modules a round feeds.
fn closure_arms() -> Vec<Arm> {
    let store_comment = format!("# {STORE_PATH}\nX = 1\n");
    let cases: Vec<(&str, Files<'_>, Names<'_>)> = vec![
        (
            "a module naming the store is a seed",
            vec![("a.py", STORE_SEED)],
            &["a.py"],
        ),
        (
            "a module naming the store in a COMMENT is not",
            vec![("a.py", store_comment.as_str())],
            &[],
        ),
        (
            "a module enumerating the gate corpus is a seed",
            vec![("a.py", CORPUS_SEED)],
            &["a.py"],
        ),
        (
            "naming the corpus WITHOUT globbing is not -- it opens one file",
            vec![("a.py", "D = \"scripts/lib\"\nopen(D)\n")],
            &[],
        ),
        (
            "globbing WITHOUT naming the corpus is not -- it globs elsewhere",
            vec![("a.py", "P.glob(\"*.py\")\n")],
            &[],
        ),
        (
            "`git ls-files` alone is a seed -- it IS the enumerator",
            vec![("a.py", "subprocess.run([\"git\", \"ls-files\"])\n")],
            &["a.py"],
        ),
        (
            "`ls-files` in a COMMENT is not, same as the store rule",
            vec![("a.py", "# git ls-files\nX = 1\n")],
            &[],
        ),
        (
            "a glob under ANOTHER tracked tree is a seed -- R2578's miss",
            vec![(
                "a.py",
                "D = \"crates\"\nfor p in D.rglob(\"*.rs\"):\n    pass\n",
            )],
            &["a.py"],
        ),
        (
            "a glob under a tracked SUBTREE is a seed -- its subject is narrower, not absent",
            vec![(
                "a.py",
                "D = \"crates/wz-capture/src\"\nfor p in D.glob(\"*.rs\"):\n    pass\n",
            )],
            &["a.py"],
        ),
        (
            "a glob under a name the tree does not track is NOT",
            vec![(
                "a.py",
                "D = \"target/debug\"\nfor p in D.glob(\"*.rs\"):\n    pass\n",
            )],
            &[],
        ),
        (
            "an importer of a seed is in the population",
            vec![("a.py", STORE_SEED), ("b.py", "import a\n")],
            &["a.py", "b.py"],
        ),
        (
            "the closure is transitive, not one hop",
            vec![
                ("a.py", STORE_SEED),
                ("b.py", "import a\n"),
                ("c.py", "from b import x\n"),
            ],
            &["a.py", "b.py", "c.py"],
        ),
        (
            "an unrelated module stays out",
            vec![("a.py", STORE_SEED), ("z.py", "import json\n")],
            &["a.py"],
        ),
        (
            "a module that does not parse is reported, never dropped",
            vec![("a.py", "def (\n")],
            &["a.py"],
        ),
        (
            "naming ONE tracked file is a seed -- R2652's miss",
            vec![("a.py", "HOOK = \".githooks/pre-push\"\nopen(HOOK)\n")],
            &["a.py"],
        ),
        (
            "and naming it in a COMMENT is not, as for every other rule",
            vec![("a.py", "# .githooks/pre-push\nX = 1\n")],
            &[],
        ),
        (
            "a path the tree does not track is NOT a seed, however file-shaped",
            vec![("a.py", "P = \"target/debug/build.log\"\nopen(P)\n")],
            &[],
        ),
    ];
    let files = set(&[".githooks/pre-push", "scripts/run-ci.sh"]);
    cases
        .into_iter()
        .map(|(name, sources, want)| {
            let got = round_fed(&sources_of(&sources), &fixture_dirs(), &files);
            let ok = got == set(want);
            arm("closure", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The reach arms: a call is a call, a mention is not.
fn reach_arms() -> Vec<Arm> {
    let population = set(&["dep.py", "other.py"]);
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a bare subprocess call naming a module is a CALL",
            "subprocess.run([sys.executable, \"scripts/lib/dep.py\"])\n",
            &["dep.py"],
        ),
        (
            "bound to a constant first, then called -- the real shape",
            "D = P / \"dep.py\"\nsubprocess.run([sys.executable, str(D), *a])\n",
            &["dep.py"],
        ),
        (
            "a MENTION is not a call -- the five false reaches this cost",
            "NAMES = [\"dep.py\", \"other.py\"]\nfor n in NAMES:\n    print(n)\n",
            &[],
        ),
        (
            "naming it in a DOCSTRING is not a call either",
            "\"\"\"This gate is what dep.py exists beside.\"\"\"\nX = 1\n",
            &[],
        ),
        (
            "a comment naming it is not, as for every other rule here",
            "# dep.py\nX = 1\n",
            &[],
        ),
        (
            "check_output counts -- the spelling, not just `run`",
            "subprocess.check_output([\"python3\", \"scripts/lib/other.py\"])\n",
            &["other.py"],
        ),
        (
            "a module outside the population is not reported, however called",
            "subprocess.run([sys.executable, \"scripts/lib/stranger.py\"])\n",
            &[],
        ),
        (
            "a file that does not parse contributes nothing, never a guess",
            "def (\n",
            &[],
        ),
    ];
    let mut arms: Vec<Arm> = cases
        .iter()
        .map(|(name, src, want)| {
            let got = module_invocations(src, &population);
            let ok = got == set(want);
            arm("reach", name, sorted_repr(&got), ok)
        })
        .collect();

    let subject = "python3 scripts/lib/a.py --check\n";
    let both = set(&["a.py", "dep.py"]);
    let wired = sources_of(&[
        (
            "a.py",
            "D = P / \"dep.py\"\nsubprocess.run([sys.executable, str(D)])\n",
        ),
        ("dep.py", "X = 1\n"),
    ]);
    let (reach, indirect) = reachable_from(subject, &wired, &both);
    let ok = reach == both && indirect == set(&["dep.py"]);
    arms.push(arm(
        "reach",
        "closure marks the callee indirect",
        sorted_repr(&reach),
        ok,
    ));
    let cut = sources_of(&[
        ("a.py", "D = P / \"dep.py\"\nprint(D)\n"),
        ("dep.py", "X = 1\n"),
    ]);
    let (reach, _) = reachable_from(subject, &cut, &both);
    let ok = reach == set(&["a.py"]);
    arms.push(arm(
        "reach",
        "ANTI-VACUITY, no call means unreached",
        sorted_repr(&reach),
        ok,
    ));
    arms
}

/// The two starved-input arms: an empty tracked-file or tracked-directory set drops a seed.
fn starved_arms() -> Vec<Arm> {
    let named_file = sources_of(&[("a.py", "HOOK = \".githooks/pre-push\"\nopen(HOOK)\n")]);
    let got = round_fed(&named_file, &fixture_dirs(), &BTreeSet::new());
    let ok = got.is_empty();
    let files = (
        format!(
            "  [{}] closure -- an EMPTY tracked-file set silently drops a named-file seed, which \
             is why `run` refuses it: {}",
            if ok { "ok" } else { "FAIL" },
            sorted_repr(&got)
        ),
        ok,
    );
    let got = round_fed(
        &sources_of(&[("a.py", CORPUS_SEED)]),
        &BTreeSet::new(),
        &BTreeSet::new(),
    );
    let ok = got.is_empty();
    let dirs = (
        format!(
            "  [{}] closure -- an EMPTY tracked-dir set silently drops a corpus seed, which is \
             why `run` refuses it: {}",
            if ok { "ok" } else { "FAIL" },
            sorted_repr(&got)
        ),
        ok,
    );
    vec![files, dirs]
}

/// The text arms: what a shell text names.
fn text_arms() -> Vec<Arm> {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "an invocation is read",
            "if ! python3 scripts/lib/a_gate.py; then\n",
            &["a_gate.py"],
        ),
        (
            "arguments do not hide the name",
            "python3 scripts/lib/a_gate.py --check\n",
            &["a_gate.py"],
        ),
        (
            "a COMMENTED invocation does not count",
            "# python3 scripts/lib/a_gate.py\n",
            &[],
        ),
        (
            "two on one line are both read",
            "x=scripts/lib/a.py; y=scripts/lib/b.py\n",
            &["a.py", "b.py"],
        ),
        (
            "a BARE name inside a `*_gates=(` list is an invocation",
            "round_fed_gates=(\n    \"a.py\"\n    \"b.py --check\"\n)\n",
            &["a.py", "b.py"],
        ),
        (
            "the same bare name OUTSIDE such a list is not",
            "echo \"a.py\"\n",
            &[],
        ),
        (
            "the list ends at its closing paren",
            "x_gates=(\n    \"a.py\"\n)\necho \"b.py\"\n",
            &["a.py"],
        ),
        (
            "an array that is not a gate list opens nothing",
            "other=(\n    \"a.py\"\n)\n",
            &[],
        ),
        (
            "a gate run as its wz-verify port is that gate",
            "if ! bash scripts/wz-verify.sh a_gate --check; then\n",
            &["a_gate.py"],
        ),
        (
            "a commented port run does not count",
            "# bash scripts/wz-verify.sh a_gate\n",
            &[],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let got = invocations(src);
            let ok = got == set(want);
            arm("text", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The source arms: which shell scripts a text sources.
fn source_arms() -> Vec<Arm> {
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a sourced library is followed, in either spelling",
            "if ! source scripts/lib/a.sh; then\nsource \"scripts/lib/b.sh\"\n",
            &["scripts/lib/a.sh", "scripts/lib/b.sh"],
        ),
        (
            "a commented source is not",
            "# source scripts/lib/a.sh\n",
            &[],
        ),
        (
            "a script elsewhere under scripts/ is followed too",
            "source scripts/env.sh\n",
            &["scripts/env.sh"],
        ),
        (
            "a source outside scripts/ is not",
            "source ~/.bashrc\n",
            &[],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let got = sourced_scripts(src);
            let ok = got == *want;
            arm("source", name, py_str_list(&got), ok)
        })
        .collect()
}

/// The library arms: what the shell scripts a text runs or sources reach.
fn library_arms() -> Vec<Arm> {
    let libs: BTreeMap<&str, &str> = [
        (
            "scripts/lib/g.sh",
            "lib_dir=\"$(cd \"$(dirname \"$0\")\" && pwd)\" || exit 1\npython3 \"$lib_dir/r.py\" check\n",
        ),
        (
            "scripts/lib/n.sh",
            "here=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\nsource \"$here/s.sh\"\nm=\"$(bash \"$here/t.sh\" --list)\"\n",
        ),
        ("scripts/lib/s.sh", "python3 scripts/lib/u.py\n"),
        ("scripts/lib/t.sh", "python3 scripts/lib/v.py\n"),
        (
            "scripts/lib/w.sh",
            "root=\"$(cd \"$(dirname \"$0\")/../..\" && pwd)\"\npython3 \"$root/x.py\"\n",
        ),
        (
            "scripts/audit.sh",
            "SCRIPT_DIR=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\npython3 \"$SCRIPT_DIR/lib/y.py\"\n",
        ),
    ]
    .into_iter()
    .collect();
    let cases: &[(&str, &str, &[&str])] = &[
        (
            "a library the subject RUNS is followed, and its own-directory variable read",
            "if ! bash scripts/lib/g.sh \"$range\"; then\n",
            &["r.py"],
        ),
        (
            "a library a library sources or runs is followed too",
            "nd=(bash scripts/lib/n.sh)\n",
            &["u.py", "v.py"],
        ),
        ("a COMMENTED run is not", "# bash scripts/lib/g.sh\n", &[]),
        (
            "a variable that walks out of the directory is not the directory",
            "bash scripts/lib/w.sh\n",
            &[],
        ),
        (
            "a library the tree lacks reaches nothing",
            "bash scripts/lib/gone.sh\n",
            &[],
        ),
        (
            "a script outside scripts/lib reads its own directory, not scripts/lib",
            "bash scripts/audit.sh\n",
            &["y.py"],
        ),
    ];
    cases
        .iter()
        .map(|(name, src, want)| {
            let closure = library_closure(src, |rel| libs.get(rel).map(|s| s.to_string()));
            let got = invocations(&format!("{src}\n{closure}"));
            let ok = got == set(want);
            arm("library", name, sorted_repr(&got), ok)
        })
        .collect()
}

/// The rule arms, with the findings of an arm that fails.
fn rule_arms() -> Vec<(Arm, Vec<String>)> {
    // (what, population, modules a lane runs, deferrals, findings wanted)
    let cases: &[(&str, Names<'_>, Names<'_>, Deferrals<'_>, usize)] = &[
        ("every member runs -> clean", &["a.py"], &["a.py"], &[], 0),
        (
            "a member no lane runs -> the R2572 shape",
            &["a.py"],
            &[],
            &[],
            1,
        ),
        (
            "a member with a deferral -> silent",
            &["a.py"],
            &[],
            &[("a.py", "slow")],
            0,
        ),
        (
            "a deferral outside the population -> stale row",
            &["a.py"],
            &["a.py"],
            &[("b.py", "slow")],
            1,
        ),
        (
            "a deferral a lane actually runs -> false deferral",
            &["a.py"],
            &["a.py"],
            &[("a.py", "slow")],
            1,
        ),
        (
            "an EMPTY population FAILS rather than passing",
            &[],
            &[],
            &[],
            1,
        ),
    ];
    cases
        .iter()
        .map(|(name, population, invoked, deferred, want)| {
            let (got, _) = findings_from(&set(population), &set(invoked), deferred);
            let ok = got.len() == *want;
            (
                (
                    format!(
                        "  [{}] rule -- {name}: {}, want {want}",
                        if ok { "ok" } else { "FAIL" },
                        got.len()
                    ),
                    ok,
                ),
                got,
            )
        })
        .collect()
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failed = 0;
    let closure = closure_arms();
    let reach = reach_arms();
    let starved = starved_arms();
    let text = text_arms();
    let source = source_arms();
    let library = library_arms();
    let rule = rule_arms();
    let total = closure.len() + text.len() + source.len() + library.len() + rule.len() + 1;
    let plain = closure
        .iter()
        .chain(&reach)
        .chain(&starved)
        .chain(&text)
        .chain(&source)
        .chain(&library);
    for (line, ok) in plain {
        report.out(line);
        if !ok {
            failed += 1;
        }
    }
    for ((line, ok), got) in &rule {
        report.out(line);
        if !ok {
            failed += 1;
            for finding in got {
                report.out(format!("        {finding}"));
            }
        }
    }
    if failed > 0 {
        report.code = 1;
        report.out(format!(
            "round-fed-gate-reach selftest: {failed} of {total} arm(s) FAILED"
        ));
    } else {
        report.out(format!(
            "round-fed-gate-reach selftest: {total}/{total} arm(s) pass"
        ));
    }
    report
}

/// The gate.
pub struct RoundFedGateReach;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RoundFedGateReach;

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest").help("drive the rule")])
    .description("a gate fed by what a round changes must run where the round happens");

impl Gate for RoundFedGateReach {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify round_fed_gate_reach")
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
            Ok(corpus) => run(corpus),
            Err(e) => Report::refused(format!("round-fed-gate-reach: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// Asked only where the change adds a module: one that was there is in a lane or in
    /// `DEFERRED` already. The screen is whether `scripts/run-ci.sh` itself runs the module;
    /// which modules a round feeds, and what the lanes reach, is the whole verdict's.
    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let added: Vec<&String> = moved
            .added
            .iter()
            .filter(|path| module_name(path).is_some())
            .collect();
        if added.is_empty() {
            return None;
        }
        Some(match tree.text(SUBJECT_REL) {
            Err(e) => Err(e.to_string()),
            Ok(lanes) => {
                let run = lanes.map(invocations).unwrap_or_default();
                Ok(added
                    .into_iter()
                    .filter(|path| {
                        tree.file(path).is_some()
                            && !module_name(path).is_some_and(|name| run.contains(name))
                    })
                    .map(|path| Found {
                        key: path.clone(),
                        text: format!("`{path}` is new and no lane of {SUBJECT_REL} names it"),
                    })
                    .collect())
            }
        })
    }

    fn change_whole(&self, tree: &Corpus, _moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        Some(reach(tree).map(|reach| {
            let (findings, _) = findings_from(&reach.population, &reach.invoked, DEFERRED);
            findings
                .into_iter()
                .map(|text| Found {
                    key: text.clone(),
                    text,
                })
                .collect()
        }))
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "round_fed_gate_reach");
    }

    fn holds(arms: Vec<Arm>) {
        let failed: Vec<String> = arms
            .into_iter()
            .filter(|(_, ok)| !ok)
            .map(|(l, _)| l)
            .collect();
        assert_eq!(failed, Vec::<String>::new());
    }

    #[test]
    fn round_fed_gate_reach_closure_arms_hold() {
        holds(closure_arms());
    }

    #[test]
    fn round_fed_gate_reach_reach_arms_hold() {
        holds(reach_arms());
    }

    #[test]
    fn round_fed_gate_reach_starved_inputs_drop_their_seeds() {
        holds(starved_arms());
    }

    #[test]
    fn round_fed_gate_reach_text_arms_hold() {
        holds(text_arms());
    }

    #[test]
    fn round_fed_gate_reach_source_arms_hold() {
        holds(source_arms());
    }

    #[test]
    fn round_fed_gate_reach_library_arms_hold() {
        holds(library_arms());
    }

    #[test]
    fn round_fed_gate_reach_rule_arms_hold() {
        holds(rule_arms().into_iter().map(|(arm, _)| arm).collect());
    }

    #[test]
    fn round_fed_gate_reach_selftest_passes_and_counts_its_arms() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("round-fed-gate-reach selftest: 44/44 arm(s) pass\n"));
    }

    #[test]
    fn round_fed_gate_reach_deferred_rows_are_named_once() {
        let names: BTreeSet<&str> = DEFERRED.iter().map(|(name, _)| *name).collect();
        assert_eq!(names.len(), DEFERRED.len());
        assert!(DEFERRED
            .iter()
            .all(|(name, why)| name.ends_with(".py") && !why.is_empty()));
    }

    #[test]
    fn round_fed_gate_reach_asks_a_program_to_run_and_no_library() {
        let main = "\n\nif __name__ == \"__main__\":\n    pass\n";
        let store = "STORE = \"docs/.atomic/workspace.atomic.json\"\n";
        let corpus = Corpus::in_memory([
            ("scripts/run-ci.sh".to_string(), "true\n".to_string()),
            ("scripts/lib/library.py".to_string(), store.to_string()),
            (
                "scripts/lib/program.py".to_string(),
                format!("import library\n{main}"),
            ),
            ("scripts/lib/broken.py".to_string(), "def (\n".to_string()),
        ]);
        let reach = reach(&corpus).expect("a tree with a lane");
        // Red if a library is asked to be run, or no more feeds what imports it.
        assert_eq!(reach.population, set(&["broken.py", "program.py"]));
    }

    #[test]
    fn round_fed_gate_reach_reads_a_port_run_as_its_gate() {
        let corpus = Corpus::in_memory([
            ("scripts/run-ci.sh", "bash scripts/wz-verify.sh a --check\n"),
            (
                "scripts/lib/a.py",
                "STORE = \"docs/.atomic/workspace.atomic.json\"\nif __name__ == \"__main__\":\n    pass\n",
            ),
        ]);
        let report = run(&corpus);
        assert!(report.stdout.starts_with(
            "round-fed-gate-reach: 1 gate(s) are fed by what a round changes, 1 run in scripts/run-ci.sh"
        ));
        assert!(!report
            .stderr
            .contains("`a.py` is fed by what a round changes"));
    }

    #[test]
    fn round_fed_gate_reach_runs_over_a_tree() {
        let corpus = Corpus::in_memory([
            ("scripts/run-ci.sh", "python3 scripts/lib/a.py\n"),
            (
                "scripts/lib/a.py",
                "STORE = \"docs/.atomic/workspace.atomic.json\"\nif __name__ == \"__main__\":\n    pass\n",
            ),
            (
                "scripts/lib/b.py",
                "import a\nif __name__ == \"__main__\":\n    a.main()\n",
            ),
        ]);
        let report = run(&corpus);
        assert_eq!(report.code, 1);
        assert!(report.stdout.starts_with(
            "round-fed-gate-reach: 2 gate(s) are fed by what a round changes, 1 run in scripts/run-ci.sh"
        ));
        assert!(report
            .stderr
            .contains("  - `b.py` is fed by what a round changes"));
        assert!(report
            .stderr
            .contains("DEFERRED names `image_top_report.py`"));
    }

    #[test]
    fn change_refuses_a_new_gate_no_lane_runs() {
        let (fx, first) = change::repository();
        let fed = change::program("SUBJECT = \"scripts/run-ci.sh\"\n");
        let second = fx.commit(&[("scripts/lib/fed_gate.py", Some(&fed))], &[]);
        let report = change::judged(GATE, &fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = change::untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: round_fed_gate_reach: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `fed_gate.py` is fed by"),
            "{said:?}"
        );
        let lanes = format!("{}python3 scripts/lib/fed_gate.py --check\n", change::LANES);
        let third = fx.commit(&[("scripts/run-ci.sh", Some(&lanes))], &[]);
        let report = change::judged(GATE, &fx, &third, &[&first]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            change::untimed(&report.stdout),
            ["change: round_fed_gate_reach: OK"]
        );
        // Red when an edit of a gate that was there asks the whole reach again.
        let more = format!("{fed}MORE = 1\n");
        let fourth = fx.commit(&[("scripts/lib/fed_gate.py", Some(&more))], &[]);
        let report = change::judged(GATE, &fx, &fourth, &[&third]);
        assert_eq!(report.stdout, change::NOT_ASKED);
    }
}
