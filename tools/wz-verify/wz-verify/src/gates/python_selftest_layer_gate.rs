// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `python-selftest-layer`: a Python selftest reaches no wall clock, no host socket, no thread of
//! its own, no host randomness and no process; a script whose selftest must is a row of the
//! Python system layer's table, with its reason.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! python_selftest_layer_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A Python selftest reaches no wall clock, no host socket, no thread of its own, no host
//! randomness and no process; a script whose selftest must is a row of the Python system layer's
//! table, with its reason (`docs/deterministic-tests.md`, section 10). The population is every
//! tracked `.py` file under `scripts/` that has a selftest entry, each read as Python; a selftest
//! reaches a source when it calls one of the source's functions, followed to a fixed point through
//! what each unit it reaches names. A reach from a script not in the table, and a row whose script
//! reaches nothing or is gone, are findings.
//!
//! A method call is read by the method's name, and it reaches that method of each class of the file
//! the reach has named (an object exists only once its class is named, through a call, a base or a
//! value): a `.read` on a fixture tree is not the `read` of a git tree class nothing builds. In a
//! file that postpones its annotations (`from __future__ import annotations`), an annotation is
//! never evaluated, so what it names is no reach.
//!
//! A name the top level binds to a reference, with no call in it (`LAY = bx_product`,
//! `git = red_life.git`), is a second name of what it refers to: what is named through it is
//! reached where the name is used, not where it is bound, so a selftest that never uses the name
//! does not reach what it names.
//!
//! # Differences from the script
//! 1. The scripts are the corpus's `.py` files under `scripts/` (`git ls-files -- scripts` in
//!    the script), which add a work tree's untracked files git does not ignore.
//! 2. A file that does not parse is named with the corpus parser's error text where the script
//!    prints `line N: <CPython's message>`; on a tree where every script parses the two agree.
//! 3. The corpus's syntax tree does not record a unary operator, so a `--selftest` test that is a
//!    unary operation is read as `not`; `-`, `+` and `~` never take a mode flag in this tree.
//! 4. A failing `expect` of the selftest prints its values in Rust's `Debug` form, where the
//!    script prints Python's `repr`; a passing one prints the same line.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{Ctx, Id, Span, Tree, C, K};
use wz_corpus::jobs::par_map;
use wz_corpus::py::{splitlines, strip};
use wz_corpus::pyparse::parse;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{Corpus, SourceFile};

use crate::gate::{prog, Context, Found, Gate, Moved, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const TABLE: &str = "docs/deterministic-tests/python-system-layer.tsv";
const SCOPE: &str = "scripts";
const LIB: &str = "scripts/lib";

const HEADER: [&str; 4] = ["path", "kind", "sources", "reason"];
const KINDS: [&str; 2] = ["pending", "system"];
const CENSUS_REASON: &str = "census 2026-11-28: reached before the gate";

/// What a unit-layer selftest may not call, by source: each pattern matches the whole dotted
/// name of a call, its import aliases resolved.
const SOURCES: &[(&str, &[&str])] = &[
    (
        "clock",
        &[
            r"time\.(?:sleep|time|time_ns|monotonic|monotonic_ns|perf_counter|perf_counter_ns)",
            r"datetime\.datetime\.(?:now|utcnow|today)",
            r"datetime\.date\.today",
        ],
    ),
    (
        "socket",
        &[
            r"socket\.\w+",
            r"urllib\.request\.\w+",
            r"http\.client\.\w+",
            r"requests(?:\.\w+)+",
        ],
    ),
    (
        "thread",
        &[
            r"threading\.(?:Thread|Timer)",
            r"multiprocessing(?:\.\w+)+",
            r"asyncio\.(?:run|get_event_loop|new_event_loop)",
            r"concurrent\.futures\.(?:\w+\.)?\w*Executor",
        ],
    ),
    (
        "random",
        &[
            r"random\.\w+",
            r"secrets\.\w+",
            r"os\.(?:urandom|getrandom)",
            r"uuid\.uuid[14]",
        ],
    ),
    (
        "process",
        &[
            r"subprocess\.(?:run|Popen|call|check_call|check_output|getoutput|getstatusoutput)",
            r"os\.(?:system|popen|fork|forkpty|exec\w*|spawn\w*|posix_spawnp?)",
        ],
    ),
];

static PATTERNS: LazyLock<Vec<(&'static str, Vec<Re>)>> = LazyLock::new(|| {
    SOURCES
        .iter()
        .map(|(source, patterns)| {
            (
                *source,
                patterns.iter().map(|p| Re::new(p, pyre::NONE)).collect(),
            )
        })
        .collect()
});

/// A generator the test seeds is its own; one built with no argument seeds itself from the host.
const SEEDED: &str = "random.Random";
const ENTRY_NAMES: [&str; 2] = ["selftest", "_selftest"];
const BRANCH: &str = "<--selftest>";
const TOP: &str = "<top>";

type Unit = (String, String);

/// The source a call of a dotted name is, or none. `call` is whether the call passes any
/// argument, or none for a name that is not called.
pub fn source_of(qual: &str, call: Option<bool>) -> Option<&'static str> {
    if qual == SEEDED && call == Some(true) {
        return None;
    }
    PATTERNS
        .iter()
        .find(|(_, patterns)| patterns.iter().any(|p| p.fullmatch(qual).is_some()))
        .map(|(source, _)| *source)
}

/// The names a function binds itself: its parameters, what it assigns, what it defines.
fn bound_in(tree: &Tree, function: Id) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let nodes = tree.walk(function);
    for &n in &nodes {
        match tree.kind(n) {
            K::Arg { name, .. } => {
                names.insert(name.clone());
            }
            K::Name {
                id,
                ctx: Ctx::Store | Ctx::Del,
            } => {
                names.insert(id.clone());
            }
            K::FunctionDef { name, .. } | K::ClassDef { name, .. } if n != function => {
                names.insert(name.clone());
            }
            _ => {}
        }
    }
    for &n in &nodes {
        if let K::Global(globals) = tree.kind(n) {
            for name in globals {
                names.remove(name);
            }
        }
    }
    names
}

/// Every node inside an annotation under `root`: of an annotated assignment, a parameter, or a
/// function's return.
fn annotations_in(tree: &Tree, root: Id) -> HashSet<Id> {
    let mut out = HashSet::new();
    for n in tree.walk(root) {
        let found = match tree.kind(n) {
            K::AnnAssign { annotation, .. } => Some(*annotation),
            K::Arg { annotation, .. } => *annotation,
            K::FunctionDef { returns, .. } => *returns,
            _ => None,
        };
        if let Some(annotation) = found {
            out.extend(tree.walk(annotation));
        }
    }
    out
}

/// Whether `stmt` is a script's `if __name__ == "__main__":` block.
pub fn is_main_guard(tree: &Tree, stmt: Id) -> bool {
    let K::If { test, .. } = tree.kind(stmt) else {
        return false;
    };
    let K::Compare {
        left, comparators, ..
    } = tree.kind(*test)
    else {
        return false;
    };
    tree.name_id(*left) == Some("__name__")
        && comparators.len() == 1
        && matches!(tree.kind(comparators[0]), K::Constant(C::Str(s)) if s == "__main__")
}

/// Whether a branch's test reads the selftest mode: the argument or an argparse flag.
fn names_selftest(tree: &Tree, test: Id) -> bool {
    tree.walk(test).into_iter().any(|n| match tree.kind(n) {
        K::Constant(C::Str(s)) => s.contains("--selftest"),
        K::Attribute { attr, .. } => attr == "selftest",
        _ => false,
    })
}

/// What runs in the --selftest mode of a dispatch.
fn selftest_branch(tree: &Tree, root: Id) -> Vec<Id> {
    let mut out = Vec::new();
    for n in tree.walk(root) {
        match tree.kind(n) {
            K::If { test, body, orelse } if names_selftest(tree, *test) => {
                let negated = matches!(tree.kind(*test), K::UnaryOp { .. });
                out.push(*test);
                out.extend(if negated { orelse } else { body });
            }
            K::IfExp { test, body, orelse } if names_selftest(tree, *test) => {
                let negated = matches!(tree.kind(*test), K::UnaryOp { .. });
                out.push(*test);
                out.push(if negated { *orelse } else { *body });
            }
            K::Dict { keys, values } => {
                for (key, value) in keys.iter().zip(values) {
                    if let Some(key) = key {
                        if matches!(tree.kind(*key), K::Constant(C::Str(s)) if s == "--selftest") {
                            out.push(*value);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Whether `node` is a reference with no call in it: a name, or an attribute of one.
fn is_reference(tree: &Tree, mut node: Id) -> bool {
    while let K::Attribute { value, .. } = tree.kind(node) {
        node = *value;
    }
    matches!(tree.kind(node), K::Name { .. })
}

/// A top-level statement that binds one name to a reference: the name, the value and the
/// annotation of an annotated binding.
fn binding(tree: &Tree, stmt: Id) -> Option<(&str, Id, Option<Id>)> {
    let (target, value, annotation) = match tree.kind(stmt) {
        K::Assign { targets, value } if targets.len() == 1 => (targets[0], *value, None),
        K::AnnAssign {
            target,
            annotation,
            value: Some(value),
            ..
        } => (*target, *value, Some(*annotation)),
        _ => return None,
    };
    let name = tree.name_id(target)?;
    is_reference(tree, value).then_some((name, value, annotation))
}

/// One tracked file under scripts/, as the reach reads it.
struct Script {
    path: String,
    dir: String,
    error: Option<String>,
    tree: Tree,
    aliases: HashMap<String, String>,
    star: Vec<String>,
    /// Whether the file postpones its annotations: then none of them is ever evaluated.
    postponed: bool,
    fns: BTreeMap<String, Id>,
    classes: BTreeMap<String, Id>,
    /// A method's name to the classes that define it, each with its definition.
    meths: HashMap<String, BTreeMap<String, Id>>,
    top: Vec<Id>,
    /// A name the top level binds to a reference (`is_reference`), with each value it is given.
    bound: BTreeMap<String, Vec<Id>>,
    branch: Vec<(Id, BTreeSet<String>)>,
    /// The first name of each module it imports from.
    heads: BTreeSet<String>,
    local_mods: Vec<usize>,
}

impl Script {
    fn new(path: &str, text: &str) -> Script {
        let (tree, error) = match parse(text) {
            Ok(tree) => (tree, None),
            Err(e) => {
                let mut tree = Tree::default();
                tree.root = tree.add(K::Module { body: Vec::new() }, Span::default());
                (tree, Some(e))
            }
        };
        let mut aliases = HashMap::new();
        let mut star = Vec::new();
        for n in tree.walk(tree.root) {
            match tree.kind(n) {
                K::Import(names) => {
                    for alias in names {
                        if let K::Alias { name, asname } = tree.kind(*alias) {
                            match asname {
                                Some(asname) => {
                                    aliases.insert(asname.clone(), name.clone());
                                }
                                None => {
                                    let head = name.split('.').next().unwrap_or("").to_string();
                                    aliases.insert(head.clone(), head);
                                }
                            }
                        }
                    }
                }
                K::ImportFrom {
                    module: Some(module),
                    names,
                    level: 0,
                } if !module.is_empty() => {
                    for alias in names {
                        if let K::Alias { name, asname } = tree.kind(*alias) {
                            if name == "*" {
                                star.push(module.clone());
                            } else {
                                aliases.insert(
                                    asname.clone().unwrap_or_else(|| name.clone()),
                                    format!("{module}.{name}"),
                                );
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let postponed = tree.body().iter().any(|&stmt| match tree.kind(stmt) {
            K::ImportFrom {
                module: Some(module),
                names,
                ..
            } if module == "__future__" => names
                .iter()
                .any(|&a| matches!(tree.kind(a), K::Alias { name, .. } if name == "annotations")),
            _ => false,
        });
        let mut fns = BTreeMap::new();
        let mut classes = BTreeMap::new();
        let mut meths: HashMap<String, BTreeMap<String, Id>> = HashMap::new();
        let mut top = Vec::new();
        let mut bound: BTreeMap<String, Vec<Id>> = BTreeMap::new();
        let mut guards = Vec::new();
        for &stmt in tree.body() {
            if let Some((name, value, annotation)) = binding(&tree, stmt) {
                bound.entry(name.to_string()).or_default().push(value);
                if let Some(annotation) = annotation.filter(|_| !postponed) {
                    top.push(annotation);
                }
                continue;
            }
            match tree.kind(stmt) {
                K::FunctionDef { name, .. } => {
                    fns.insert(name.clone(), stmt);
                }
                K::ClassDef {
                    name: class, body, ..
                } => {
                    classes.insert(class.clone(), stmt);
                    for &item in body {
                        if let K::FunctionDef { name, .. } = tree.kind(item) {
                            meths
                                .entry(name.clone())
                                .or_default()
                                .insert(class.clone(), item);
                        }
                    }
                }
                _ if is_main_guard(&tree, stmt) => guards.push(stmt),
                K::Import(_) | K::ImportFrom { .. } => {}
                _ => top.push(stmt),
            }
        }
        let mut branch = Vec::new();
        if let Some(&main) = fns.get("main") {
            let local = bound_in(&tree, main);
            branch.extend(
                selftest_branch(&tree, main)
                    .into_iter()
                    .map(|node| (node, local.clone())),
            );
        }
        for guard in guards {
            branch.extend(
                selftest_branch(&tree, guard)
                    .into_iter()
                    .map(|node| (node, BTreeSet::new())),
            );
        }
        let mut heads: BTreeSet<String> = aliases
            .values()
            .map(|q| q.split('.').next().unwrap_or("").to_string())
            .collect();
        heads.extend(star.iter().cloned());
        Script {
            path: path.to_string(),
            dir: path.rsplit_once('/').map_or("", |(dir, _)| dir).to_string(),
            error,
            tree,
            aliases,
            star,
            postponed,
            fns,
            classes,
            meths,
            top,
            bound,
            branch,
            heads,
            local_mods: Vec::new(),
        }
    }

    /// Where an import of `head` is looked for: the importing file's directory first, then
    /// scripts/lib.
    fn places(&self, head: &str) -> [String; 2] {
        [self.dir.as_str(), LIB].map(|directory| format!("{directory}/{head}.py"))
    }

    /// The selftest entries of the file; none for a file outside the population.
    fn entries(&self) -> Vec<Unit> {
        let mut out: Vec<Unit> = ENTRY_NAMES
            .iter()
            .filter(|name| self.fns.contains_key(**name))
            .map(|name| (self.path.clone(), format!("fn:{name}")))
            .collect();
        if !self.branch.is_empty() {
            out.push((self.path.clone(), BRANCH.to_string()));
        }
        let leaf = self.path.rsplit('/').next().unwrap_or("");
        if leaf.starts_with("test_") {
            out.extend(
                self.fns
                    .keys()
                    .filter(|name| name.starts_with("test_"))
                    .map(|name| (self.path.clone(), format!("fn:{name}"))),
            );
        }
        out
    }

    /// The dotted name an expression is through the file's imports.
    fn qualname(&self, mut node: Id, local: &BTreeSet<String>) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        while let K::Attribute { value, attr, .. } = self.tree.kind(node) {
            parts.push(attr);
            node = *value;
        }
        let id = self.tree.name_id(node)?;
        if local.contains(id) {
            return None;
        }
        let head = self.aliases.get(id)?;
        let mut out = head.clone();
        for part in parts.iter().rev() {
            out.push('.');
            out.push_str(part);
        }
        Some(out)
    }
}

/// What a unit calls of the sources (the first dotted name of each) and the units it names.
#[derive(Default)]
struct UnitScan {
    direct: Vec<(&'static str, String)>,
    edges: BTreeSet<Unit>,
}

impl UnitScan {
    fn call(&mut self, source: &'static str, qual: String) {
        if !self.direct.iter().any(|(s, _)| *s == source) {
            self.direct.push((source, qual));
        }
    }
}

/// Every tracked file under scripts/ and the units the reach walks, each read once.
struct World {
    scripts: Vec<Script>,
    index: HashMap<String, usize>,
    units: Mutex<HashMap<Unit, Arc<UnitScan>>>,
}

impl World {
    /// The scripts of a fixture, each a path and its text.
    fn new(files: &[(String, String)]) -> World {
        World::of(
            files
                .iter()
                .map(|(path, text)| Script::new(path, text))
                .collect(),
        )
    }

    /// Every tracked `.py` file under scripts/.
    fn tracked(corpus: &Corpus) -> World {
        let files: Vec<&SourceFile> = corpus
            .files_in(&[format!("{SCOPE}/**/*.py")])
            .filter(|f| is_script(f.path()))
            .collect();
        let scripts = corpus.par_map(&files, |f| Some(Script::new(f.path(), f.text().ok()?)));
        World::of(scripts.into_iter().flatten().collect())
    }

    /// The scripts `read`, the last of a path where one is given twice.
    fn of(read: Vec<Script>) -> World {
        let mut scripts: Vec<Script> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for script in read {
            match index.get(&script.path) {
                Some(&at) => scripts[at] = script,
                None => {
                    index.insert(script.path.clone(), scripts.len());
                    scripts.push(script);
                }
            }
        }
        let mut world = World {
            scripts,
            index,
            units: Mutex::new(HashMap::new()),
        };
        for at in 0..world.scripts.len() {
            let mut found = Vec::new();
            for head in &world.scripts[at].heads {
                if let Some(other) = world.module(at, head) {
                    if !found.contains(&other) {
                        found.push(other);
                    }
                }
            }
            world.scripts[at].local_mods = found;
        }
        world
    }

    /// The file an import of a name finds ([`Script::places`]).
    fn module(&self, at: usize, name: &str) -> Option<usize> {
        self.scripts[at]
            .places(name)
            .iter()
            .find_map(|place| self.index.get(place).copied())
    }

    /// The paths `moved` and every script whose imports lead to one of them, through any number
    /// of scripts: the only ones whose reach the move can change. An import is followed to where
    /// it would be found, so a module that is gone is followed too.
    fn touched(&self, moved: &BTreeSet<String>) -> BTreeSet<String> {
        let mut out = moved.clone();
        loop {
            let more: Vec<String> = self
                .scripts
                .iter()
                .filter(|script| {
                    !out.contains(&script.path)
                        && script
                            .heads
                            .iter()
                            .any(|head| script.places(head).iter().any(|p| out.contains(p)))
                })
                .map(|script| script.path.clone())
                .collect();
            if more.is_empty() {
                return out;
            }
            out.extend(more);
        }
    }

    fn population(&self) -> Vec<usize> {
        (0..self.scripts.len())
            .filter(|&at| !self.scripts[at].entries().is_empty())
            .collect()
    }

    fn unreadable(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = self
            .scripts
            .iter()
            .filter_map(|s| s.error.clone().map(|e| (s.path.clone(), e)))
            .collect();
        out.sort();
        out
    }

    fn item_edges(&self, t: usize, rest: &[&str], edges: &mut BTreeSet<Unit>, depth: usize) {
        let script = &self.scripts[t];
        let name = rest[0];
        if script.fns.contains_key(name) {
            edges.insert((script.path.clone(), format!("fn:{name}")));
        } else if script.classes.contains_key(name) {
            edges.insert((script.path.clone(), format!("class:{name}")));
            if rest.len() > 1 && script.meths.contains_key(rest[1]) {
                edges.insert((script.path.clone(), format!("call:{}", rest[1])));
            }
        } else if script.bound.contains_key(name) {
            edges.insert((script.path.clone(), format!("bind:{name}")));
        } else if let Some(qual) = script.aliases.get(name) {
            if depth < 8 {
                self.path_edges(t, qual, edges, depth + 1);
            }
        }
    }

    fn path_edges(&self, s: usize, qual: &str, edges: &mut BTreeSet<Unit>, depth: usize) {
        let segs: Vec<&str> = qual.split('.').collect();
        if let Some(t) = self.module(s, segs[0]) {
            if segs.len() > 1 {
                self.item_edges(t, &segs[1..], edges, depth);
            }
        }
    }

    fn name_edges(&self, s: usize, name: &str, edges: &mut BTreeSet<Unit>) {
        let script = &self.scripts[s];
        if script.fns.contains_key(name) {
            edges.insert((script.path.clone(), format!("fn:{name}")));
        } else if script.classes.contains_key(name) {
            edges.insert((script.path.clone(), format!("class:{name}")));
        } else if script.bound.contains_key(name) {
            edges.insert((script.path.clone(), format!("bind:{name}")));
        } else if let Some(qual) = script.aliases.get(name) {
            self.path_edges(s, qual, edges, 0);
        } else {
            for star in &script.star {
                if let Some(t) = self.module(s, star) {
                    self.item_edges(t, &[name], edges, 0);
                }
            }
        }
    }

    /// What a node calls of the sources, and the units it names. An annotation the file never
    /// evaluates is skipped (see the module's documentation).
    fn scan(&self, s: usize, root: Id, local: &BTreeSet<String>, out: &mut UnitScan) {
        let script = &self.scripts[s];
        let tree = &script.tree;
        let unevaluated = if script.postponed {
            annotations_in(tree, root)
        } else {
            HashSet::new()
        };
        for n in tree.walk(root) {
            if unevaluated.contains(&n) {
                continue;
            }
            match tree.kind(n) {
                K::Call {
                    func,
                    args,
                    keywords,
                } => {
                    if let Some(qual) = script.qualname(*func, local) {
                        let passes = !args.is_empty() || !keywords.is_empty();
                        if let Some(source) = source_of(&qual, Some(passes)) {
                            if !qual.is_empty() {
                                out.call(source, qual);
                            }
                        }
                    }
                }
                K::ClassDef { .. } => self.bases(s, n, local, out),
                K::Name { id, ctx: Ctx::Load } if !local.contains(id) => {
                    self.name_edges(s, id, &mut out.edges)
                }
                K::Attribute {
                    attr,
                    ctx: Ctx::Load,
                    ..
                } => match script.qualname(n, local) {
                    Some(qual) => self.path_edges(s, &qual, &mut out.edges, 0),
                    None => {
                        for &t in std::iter::once(&s).chain(&script.local_mods) {
                            let other = &self.scripts[t];
                            if other.meths.contains_key(attr) {
                                out.edges
                                    .insert((other.path.clone(), format!("call:{attr}")));
                            }
                        }
                    }
                },
                _ => {}
            }
        }
    }

    fn bases(&self, s: usize, cls: Id, local: &BTreeSet<String>, out: &mut UnitScan) {
        let script = &self.scripts[s];
        if let K::ClassDef { bases, .. } = script.tree.kind(cls) {
            for &base in bases {
                if let Some(qual) = script.qualname(base, local) {
                    if !qual.is_empty() && source_of(&qual, None) == Some("thread") {
                        out.call("thread", qual);
                    }
                }
            }
        }
    }

    /// The units scanned so far, by any worker.
    fn scanned(&self) -> MutexGuard<'_, HashMap<Unit, Arc<UnitScan>>> {
        self.units.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sources a unit calls itself and the units it names, scanned once but for two workers
    /// that reach it together.
    fn unit(&self, key: &Unit) -> Arc<UnitScan> {
        if let Some(done) = self.scanned().get(key) {
            return Arc::clone(done);
        }
        let (path, label) = key;
        let s = self.index[path];
        let script = &self.scripts[s];
        let tree = &script.tree;
        let mut out = UnitScan::default();
        if label == TOP {
            for &stmt in &script.top {
                self.scan(s, stmt, &BTreeSet::new(), &mut out);
            }
            for &t in &script.local_mods {
                out.edges
                    .insert((self.scripts[t].path.clone(), TOP.to_string()));
            }
        } else if label == BRANCH {
            for (node, local) in &script.branch {
                self.scan(s, *node, local, &mut out);
            }
        } else {
            let (kind, name) = label.split_once(':').unwrap_or((label, ""));
            match kind {
                "fn" => {
                    let function = script.fns[name];
                    self.scan(s, function, &bound_in(tree, function), &mut out);
                }
                "bind" => {
                    for &value in &script.bound[name] {
                        self.scan(s, value, &BTreeSet::new(), &mut out);
                    }
                }
                "meth" => {
                    let (cls, meth) = name.split_once('.').unwrap_or((name, ""));
                    let node = script.meths[meth][cls];
                    self.scan(s, node, &bound_in(tree, node), &mut out);
                }
                "class" => {
                    let cls = script.classes[name];
                    self.bases(s, cls, &BTreeSet::new(), &mut out);
                    if let K::ClassDef {
                        bases,
                        decorators,
                        body,
                        ..
                    } = tree.kind(cls)
                    {
                        for &stmt in bases.iter().chain(decorators) {
                            self.scan(s, stmt, &BTreeSet::new(), &mut out);
                        }
                        for &stmt in body {
                            match tree.kind(stmt) {
                                K::FunctionDef { name, .. } => {
                                    if name.starts_with("__") && name.ends_with("__") {
                                        self.scan(s, stmt, &bound_in(tree, stmt), &mut out);
                                    }
                                }
                                _ => self.scan(s, stmt, &BTreeSet::new(), &mut out),
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        let out = Arc::new(out);
        self.scanned().insert(key.clone(), Arc::clone(&out));
        out
    }

    /// Queues the method `meth` of a named class `cls` of the file at `path` that a `call:`
    /// unit reached, with the call's caller as its parent; nothing when the class has no such
    /// method or the method is queued already.
    fn bind(
        &self,
        path: &str,
        cls: &str,
        meth: &str,
        call: &Unit,
        parent: &mut HashMap<Unit, Option<Unit>>,
        queue: &mut VecDeque<Unit>,
    ) {
        let body = (path.to_string(), format!("meth:{cls}.{meth}"));
        let defined = self.scripts[self.index[path]]
            .meths
            .get(meth)
            .is_some_and(|by| by.contains_key(cls));
        if defined && !parent.contains_key(&body) {
            let caller = parent.get(call).cloned().flatten();
            parent.insert(body.clone(), caller);
            queue.push_back(body);
        }
    }

    /// The sources a file's selftest reaches, each with the trail from an entry to its call, in
    /// the order of the sources' table.
    fn reach(&self, s: usize) -> Vec<(&'static str, String)> {
        let script = &self.scripts[s];
        let mut parent: HashMap<Unit, Option<Unit>> = HashMap::new();
        let mut queue: VecDeque<Unit> = VecDeque::new();
        let mut starts = script.entries();
        starts.push((script.path.clone(), TOP.to_string()));
        for start in starts {
            if !parent.contains_key(&start) {
                parent.insert(start.clone(), None);
                queue.push_back(start);
            }
        }
        let mut found: HashMap<&'static str, String> = HashMap::new();
        // Per file: the classes named so far, and each method called so far with the unit that
        // first called it (`call:`, which reaches the method of every named class that has it).
        let mut named: HashMap<String, BTreeSet<String>> = HashMap::new();
        let mut called: HashMap<String, Vec<(String, Unit)>> = HashMap::new();
        while let Some(u) = queue.pop_front() {
            let (path, label) = &u;
            match label.split_once(':') {
                Some(("class", name)) => {
                    named
                        .entry(path.clone())
                        .or_default()
                        .insert(name.to_string());
                    for (meth, call) in called.get(path).into_iter().flatten() {
                        self.bind(path, name, meth, call, &mut parent, &mut queue);
                    }
                }
                Some(("call", name)) => {
                    let calls = called.entry(path.clone()).or_default();
                    if !calls.iter().any(|(meth, _)| meth == name) {
                        calls.push((name.to_string(), u.clone()));
                    }
                    for cls in named.get(path).into_iter().flatten() {
                        self.bind(path, cls, name, &u, &mut parent, &mut queue);
                    }
                }
                _ => {}
            }
            let scan = self.unit(&u);
            for (source, qual) in &scan.direct {
                if !found.contains_key(source) {
                    let trail = trail(&u, &parent, &script.path);
                    found.insert(*source, format!("{trail} -> {qual}"));
                }
            }
            // The unit's edges and its file's top level, in their order.
            let top = (u.0.clone(), TOP.to_string());
            let mut next: Vec<&Unit> = scan.edges.iter().collect();
            if let Err(at) = next.binary_search(&&top) {
                next.insert(at, &top);
            }
            for v in next {
                if !parent.contains_key(v) {
                    parent.insert(v.clone(), Some(u.clone()));
                    queue.push_back(v.clone());
                }
            }
        }
        SOURCES
            .iter()
            .filter_map(|(source, _)| found.remove(source).map(|trail| (*source, trail)))
            .collect()
    }
}

fn trail(u: &Unit, parent: &HashMap<Unit, Option<Unit>>, home: &str) -> String {
    let mut steps: Vec<String> = Vec::new();
    let mut at = Some(u.clone());
    while let Some(unit) = at {
        let (path, label) = &unit;
        let name = if label == TOP {
            "the top level".to_string()
        } else if label == BRANCH {
            "the --selftest branch".to_string()
        } else if let Some(meth) = label.strip_prefix("call:") {
            format!(".{meth}")
        } else {
            label.split_once(':').map_or("", |(_, n)| n).to_string()
        };
        steps.push(if path == home {
            name
        } else {
            format!("{name} of {path}")
        });
        at = parent.get(&unit).cloned().flatten();
    }
    steps.reverse();
    steps.join(" -> ")
}

type Row = (String, String, String, String);

fn head_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// The rows of the table, and a finding for each line that could not be read as one.
fn parse_table(text: &str) -> (Vec<Row>, Vec<String>) {
    let mut rows = Vec::new();
    let mut bad = Vec::new();
    let mut header_seen = false;
    for line in splitlines(text) {
        if strip(line).is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<&str> = line.split('\t').map(strip).collect();
        if !header_seen {
            header_seen = true;
            if cells != HEADER {
                bad.push(format!(
                    "the table's header is not {} (tab-separated): {}",
                    HEADER.join(" | "),
                    head_chars(strip(line), 120)
                ));
            }
            continue;
        }
        if cells.len() != HEADER.len() {
            bad.push(format!(
                "a row not read as {} tab-separated cells: {}",
                HEADER.len(),
                head_chars(strip(line), 120)
            ));
            continue;
        }
        rows.push((
            cells[0].to_string(),
            cells[1].to_string(),
            cells[2].to_string(),
            cells[3].to_string(),
        ));
    }
    (rows, bad)
}

/// What is placed: scripts, those in the unit layer, rows, and rows of each kind.
#[derive(Debug, Default, PartialEq)]
struct Counts {
    scripts: usize,
    unit: usize,
    rows: usize,
    pending: usize,
    system: usize,
}

/// Every finding of the scripts against the table's text, and the counts, both of the scripts
/// and rows of the paths `asked` names where it names any; the error is a population or a table
/// that reads as empty.
fn judge(
    world: &World,
    table_text: &str,
    asked: Option<&BTreeSet<String>>,
) -> Result<(Vec<String>, Counts), String> {
    let asks = |path: &str| asked.is_none_or(|paths| paths.contains(path));
    let (mut rows, mut found) = parse_table(table_text);
    let population = world.population();
    if population.is_empty() || rows.is_empty() {
        return Err(format!(
            "read {} script(s) with a selftest and {} table row(s); the gate lost its subject and \
             must not pass over an empty population",
            population.len(),
            rows.len()
        ));
    }
    rows.retain(|row| asks(&row.0));
    for (path, error) in world.unreadable() {
        found.push(format!(
            "`{path}` does not parse ({error}): its selftest's reach cannot be read"
        ));
    }
    let asked_of: Vec<usize> = population
        .into_iter()
        .filter(|&s| asks(&world.scripts[s].path))
        .collect();
    let reach: BTreeMap<String, Vec<(&'static str, String)>> = par_map(&asked_of, |&s| {
        (world.scripts[s].path.clone(), world.reach(s))
    })
    .into_iter()
    .collect();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for (path, _, _, _) in &rows {
        *seen.entry(path.as_str()).or_default() += 1;
    }
    for (path, sources) in &reach {
        if !sources.is_empty() && !seen.contains_key(path.as_str()) {
            let trails: Vec<String> = sources
                .iter()
                .map(|(source, trail)| format!("{source}: {trail}"))
                .collect();
            let names: Vec<&str> = sources.iter().map(|(source, _)| *source).collect();
            found.push(format!(
                "`{path}` reaches {} and has no row: hand its selftest the facts behind a seam, or \
                 give it a row whose reason says why the host is its subject ({})",
                names.join(", "),
                trails.join("; ")
            ));
        }
    }
    for (path, n) in &seen {
        if *n > 1 {
            found.push(format!("`{path}` has {n} rows; give it one"));
        }
        if !reach.contains_key(*path) {
            found.push(format!(
                "`{path}` has a row but is not a tracked script under {SCOPE}/ with a selftest \
                 entry"
            ));
        }
    }
    let source_names: Vec<&str> = SOURCES.iter().map(|(source, _)| *source).collect();
    for (path, kind, cell, reason) in &rows {
        if !KINDS.contains(&kind.as_str()) {
            found.push(format!(
                "`{path}`: kind `{kind}` is not one of {}",
                KINDS.join(", ")
            ));
        }
        if reason.is_empty() {
            found.push(format!("`{path}`: a row with no reason"));
        }
        let declared: Vec<&str> = cell
            .split(',')
            .map(strip)
            .filter(|s| !s.is_empty())
            .collect();
        let unknown = declared.iter().any(|s| !source_names.contains(s));
        if unknown || declared.is_empty() {
            found.push(format!(
                "`{path}`: sources `{cell}` are not a list of {}",
                source_names.join(", ")
            ));
        }
        let Some(reached) = reach.get(path) else {
            continue;
        };
        let stale: Vec<&str> = declared
            .iter()
            .copied()
            .filter(|s| source_names.contains(s) && !reached.iter().any(|(r, _)| r == s))
            .collect();
        if !stale.is_empty() {
            found.push(format!(
                "`{path}` no longer reaches {}: take it out of the row, and the row out once the \
                 script reaches nothing",
                stale.join(", ")
            ));
        }
        let missing: Vec<&(&str, String)> = reached
            .iter()
            .filter(|(s, _)| !declared.contains(s))
            .collect();
        if !missing.is_empty() {
            let names: Vec<&str> = missing.iter().map(|(source, _)| *source).collect();
            let trails: Vec<String> = missing
                .iter()
                .map(|(source, trail)| format!("{source}: {trail}"))
                .collect();
            found.push(format!(
                "`{path}` reaches {}, which its row does not declare ({})",
                names.join(", "),
                trails.join("; ")
            ));
        }
    }
    let counts = Counts {
        scripts: reach.len(),
        unit: reach.values().filter(|sources| sources.is_empty()).count(),
        rows: rows.len(),
        pending: rows.iter().filter(|row| row.1 == "pending").count(),
        system: rows.iter().filter(|row| row.1 == "system").count(),
    };
    Ok((found, counts))
}

/// Whether `path` is a `.py` file under scripts/.
fn is_script(path: &str) -> bool {
    path.strip_prefix(SCOPE)
        .is_some_and(|rest| rest.starts_with('/') && rest.ends_with(".py"))
}

/// The text of the table; the error says why there is none.
fn table_of(corpus: &Corpus) -> Result<&str, String> {
    match corpus.text(TABLE) {
        Ok(Some(text)) => Ok(text),
        Ok(None) => Err(format!("{TABLE} is missing")),
        Err(e) => Err(e.to_string()),
    }
}

/// What the scripts `moved` reach say against the table; the whole table's where it moved itself.
fn changed(corpus: &Corpus, moved: &BTreeSet<String>) -> Result<Vec<Found>, String> {
    let table = table_of(corpus)?;
    let world = World::tracked(corpus);
    let touched = (!moved.contains(TABLE)).then(|| world.touched(moved));
    let (found, _) = judge(&world, table, touched.as_ref())?;
    Ok(found
        .into_iter()
        .map(|text| Found {
            // A finding ends in the trails of its reach or a parser's words, in brackets.
            key: text.split(" (").next().unwrap_or(&text).to_string(),
            text,
        })
        .collect())
}

fn check(corpus: &Corpus) -> Report {
    let judged = table_of(corpus).and_then(|table| judge(&World::tracked(corpus), table, None));
    let (found, counts) = match judged {
        Ok(judged) => judged,
        Err(lost) => return Report::refused(format!("python-selftest-layer: FAIL -- {lost}")),
    };
    let mut report = Report::default();
    if !found.is_empty() {
        report.code = 1;
        report
            .err("python-selftest-layer: FAIL -- a selftest is outside the layer its table says:");
        for f in found {
            report.err(format!("  - {f}"));
        }
        report.err(format!(
            "  The layer rule and the table are docs/deterministic-tests.md section 10; a selftest \
             brought to its fixtures takes its row out of {TABLE}."
        ));
        return report;
    }
    report.out(format!(
        "python-selftest-layer: ok -- {} script(s) with a selftest under {SCOPE}/: {} in the unit \
         layer, {} system-layer row(s) ({} pending a seam, {} whose subject is the host)",
        counts.scripts, counts.unit, counts.rows, counts.pending, counts.system
    ));
    report
}

const TABLE_HEAD: &str = "\
# The system layer of the Python selftests the Python selftest layer gate covers
# (tools/wz-verify/wz-verify/src/gates/python_selftest_layer_gate.rs; docs/deterministic-tests.md
# section 10).
# One row per script whose selftest reaches a source a unit selftest may not: kind pending is
# owed a seam between its judgement and its fact-gathering, and its row goes when it has one;
# kind system has the host as its subject. The gate holds each row to the sources its script
# reaches, both ways. A row is added only for a script whose subject is the host.
";

/// The row of each script that reaches a source and has none: kind pending, the census reason.
/// With no table yet the table's head comes first.
fn rows(corpus: &Corpus) -> Report {
    let mut report = Report::default();
    let have: BTreeSet<String> = match corpus.text(TABLE) {
        Ok(Some(text)) => parse_table(text).0.into_iter().map(|row| row.0).collect(),
        _ => {
            report.out(format!("{TABLE_HEAD}{}", HEADER.join("\t")));
            BTreeSet::new()
        }
    };
    let world = World::tracked(corpus);
    for (path, error) in world.unreadable() {
        report.err(format!(
            "python-selftest-layer: `{path}` does not parse ({error}); no row for it"
        ));
    }
    let mut population = world.population();
    population.sort_by(|a, b| world.scripts[*a].path.cmp(&world.scripts[*b].path));
    for s in population {
        let path = &world.scripts[s].path;
        let sources = world.reach(s);
        if !sources.is_empty() && !have.contains(path) {
            let names: Vec<&str> = sources.iter().map(|(source, _)| *source).collect();
            report.out(format!(
                "{path}\tpending\t{}\t{CENSUS_REASON}",
                names.join(",")
            ));
        }
    }
    report
}

/// A class that reads the clock when built, named only in annotations.
macro_rules! annotated {
    () => {
        "import time\n\n\nclass Clocked:\n    def __init__(self):\n        self.at = time.time()\n\n\nCACHE: dict[str, Clocked] = {}\n\n\ndef selftest(given: Clocked | None = None) -> Clocked | None:\n    return given\n"
    };
}

const HELPER: &str = "import socket\n\n\ndef dial():\n    return socket.create_connection((\"host\", 1))\n\n\ndef quiet():\n    return 1\n\n\nclass Box:\n    def open(self):\n        return dial()\n";

const FIXTURES: &[(&str, &str)] = &[
    ("scripts/lib/fx_helper.py", HELPER),
    (
        "scripts/lib/fx_stamp.py",
        "import time\n\nSTAMP = time.time()\n",
    ),
    (
        "scripts/lib/fx_unit.py",
        "import argparse\nimport time\n\n\ndef check():\n    time.sleep(1)\n\n\ndef selftest():\n    text = \"time.sleep(1)\"  # time.sleep(2)\n    return len(text)\n\n\ndef main():\n    args = argparse.ArgumentParser().parse_args()\n    if args.selftest:\n        return selftest()\n    return check()\n",
    ),
    (
        "scripts/lib/fx_shadow.py",
        "import subprocess\n\n\ndef check():\n    subprocess.run([\"git\", \"status\"])\n\n\ndef selftest():\n    def check(label):\n        return label\n\n    return check(\"x\")\n",
    ),
    (
        "scripts/lib/fx_direct.py",
        "import time\n\n\ndef selftest():\n    return time.monotonic()\n",
    ),
    (
        "scripts/lib/fx_alias.py",
        "import subprocess as sp\n\n\ndef run():\n    return sp.run([\"git\"])\n\n\ndef selftest():\n    return run()\n",
    ),
    (
        "scripts/lib/fx_from_name.py",
        "from datetime import datetime\n\n\ndef selftest():\n    return datetime.now()\n",
    ),
    (
        "scripts/lib/fx_from.py",
        "from fx_helper import dial\n\n\ndef selftest():\n    dial()\n",
    ),
    (
        "scripts/lib/fx_module.py",
        "import fx_helper as h\n\n\ndef selftest():\n    h.dial()\n",
    ),
    (
        "scripts/lib/fx_star.py",
        "from fx_helper import *\n\n\ndef selftest():\n    dial()\n",
    ),
    (
        "scripts/lib/fx_quiet.py",
        "from fx_helper import quiet\n\n\ndef selftest():\n    quiet()\n",
    ),
    (
        "scripts/lib/fx_method.py",
        "import threading\n\n\nclass Runner:\n    def go(self):\n        threading.Thread(target=print).start()\n\n\ndef selftest():\n    Runner().go()\n",
    ),
    (
        "scripts/lib/fx_imported_method.py",
        "from fx_helper import Box\n\n\ndef selftest():\n    Box().open()\n",
    ),
    (
        "scripts/lib/fx_dunder.py",
        "import time\n\n\nclass Clocked:\n    def __init__(self):\n        self.at = time.time()\n\n\ndef selftest():\n    Clocked()\n",
    ),
    (
        "scripts/lib/fx_subclass.py",
        "import threading\n\n\nclass Worker(threading.Thread):\n    pass\n\n\ndef selftest():\n    Worker()\n",
    ),
    (
        "scripts/lib/fx_branch.py",
        "import os\nimport random\nimport sys\n\n\ndef drive():\n    return random.random()\n\n\ndef check():\n    os.system(\"true\")\n\n\ndef main(argv):\n    if argv == [\"--selftest\"]:\n        return drive()\n    return check()\n\n\nif __name__ == \"__main__\":\n    sys.exit(main(sys.argv[1:]))\n",
    ),
    (
        "scripts/lib/fx_table.py",
        "import subprocess\nimport uuid\n\n\ndef fixture():\n    return uuid.uuid4()\n\n\ndef check():\n    subprocess.run([\"git\"])\n\n\ndef main():\n    modes = {\"--check\": check, \"--selftest\": fixture}\n    return modes\n",
    ),
    (
        "scripts/lib/fx_guard.py",
        "import secrets\nimport sys\n\n\ndef drive():\n    return secrets.token_hex()\n\n\nif __name__ == \"__main__\":\n    if \"--selftest\" in sys.argv:\n        drive()\n",
    ),
    (
        "scripts/lib/fx_seeded.py",
        "import random\nfrom random import Random\n\n\ndef selftest():\n    return random.Random(7).random() + Random(seed=3).random()\n",
    ),
    (
        "scripts/lib/fx_unseeded.py",
        "from random import Random\n\n\ndef selftest():\n    return Random().random()\n",
    ),
    (
        "scripts/lib/fx_top.py",
        "import fx_stamp\n\n\ndef selftest():\n    return 1\n",
    ),
    (
        "scripts/lib/fx_unbuilt.py",
        "import fx_helper\n\n\ndef selftest(given):\n    return given.open()\n",
    ),
    (
        "scripts/lib/fx_dispatch.py",
        "import threading\nimport time\n\n\nclass Quiet:\n    def go(self):\n        return 1\n\n\nclass Loud:\n    def go(self):\n        threading.Thread(target=print).start()\n\n\nclass Late:\n    def go(self):\n        return time.time()\n\n\ndef selftest():\n    Quiet().go()\n    return Late\n",
    ),
    (
        "scripts/lib/fx_inherit.py",
        "import threading\n\n\nclass Base:\n    def go(self):\n        threading.Thread(target=print).start()\n\n\nclass Child(Base):\n    pass\n\n\ndef selftest():\n    Child().go()\n",
    ),
    (
        "scripts/lib/fx_bound.py",
        "import subprocess\n\n\ndef spawn():\n    return subprocess.run([\"git\"])\n\n\nRUN = spawn\n\n\ndef selftest():\n    return 1\n",
    ),
    (
        "scripts/lib/fx_bound_used.py",
        "import subprocess\n\n\ndef spawn():\n    return subprocess.run([\"git\"])\n\n\nRUN: object = spawn\n\n\ndef go():\n    return RUN()\n\n\ndef selftest():\n    return go()\n",
    ),
    (
        "scripts/lib/fx_annotated.py",
        concat!("from __future__ import annotations\n\n", annotated!()),
    ),
    ("scripts/lib/fx_evaluated.py", annotated!()),
    (
        "scripts/lib/test_fx.py",
        "import time\nfrom concurrent import futures\n\n\ndef helper():\n    time.sleep(1)\n\n\ndef test_pool():\n    with futures.ThreadPoolExecutor() as pool:\n        return pool\n",
    ),
    (
        "scripts/host-bench/fx_sibling.py",
        "import os\n\n\ndef draw():\n    return os.urandom(4)\n",
    ),
    (
        "scripts/host-bench/fx_bench.py",
        "import fx_sibling\n\n\ndef selftest():\n    return fx_sibling.draw()\n",
    ),
];
const OUTSIDE: [&str; 3] = ["fx_helper.py", "fx_stamp.py", "fx_sibling.py"];

/// One `expect` of the selftest: its name, whether it held, and the line it prints.
struct Expect {
    name: String,
    ok: bool,
    line: String,
}

fn expect<T: PartialEq + std::fmt::Debug>(name: &str, got: T, want: T) -> Expect {
    let ok = got == want;
    let verdict = if ok {
        "ok".to_string()
    } else {
        format!("FAIL got {got:?} want {want:?}")
    };
    Expect {
        name: name.to_string(),
        ok,
        line: format!("  selftest -- {name}: {verdict}"),
    }
}

fn fixtures() -> Vec<(String, String)> {
    FIXTURES
        .iter()
        .map(|(path, text)| (path.to_string(), text.to_string()))
        .collect()
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The reach arms: what each fixture's selftest reaches.
fn reach_expects() -> Vec<Expect> {
    let world = World::new(&fixtures());
    let reach: BTreeMap<String, Vec<&'static str>> = world
        .population()
        .into_iter()
        .map(|s| {
            let sources = world
                .reach(s)
                .into_iter()
                .map(|(source, _)| source)
                .collect();
            (leaf(&world.scripts[s].path).to_string(), sources)
        })
        .collect();
    let of = |name: &str| reach.get(name).cloned().unwrap_or_default();
    let mut wanted: Vec<String> = FIXTURES
        .iter()
        .map(|(path, _)| leaf(path).to_string())
        .filter(|leaf| !OUTSIDE.contains(&leaf.as_str()))
        .collect();
    wanted.sort();
    let none: Vec<&str> = Vec::new();
    vec![
        expect(
            "only a file with a selftest entry is in the population",
            reach.keys().cloned().collect::<Vec<_>>(),
            wanted,
        ),
        expect(
            "CONTROL: a selftest that calls no source is unit, a source in a comment or a string \
             is no reach, and the other branch of main is not read",
            of("fx_unit.py"),
            none.clone(),
        ),
        expect(
            "a nested function hides the file's function of its name",
            of("fx_shadow.py"),
            none.clone(),
        ),
        expect(
            "a call of a source is a reach",
            of("fx_direct.py"),
            vec!["clock"],
        ),
        expect(
            "a module alias resolves (import subprocess as sp)",
            of("fx_alias.py"),
            vec!["process"],
        ),
        expect(
            "a name alias resolves (from datetime import datetime)",
            of("fx_from_name.py"),
            vec!["clock"],
        ),
        expect(
            "a function imported from scripts/lib brings what it reaches",
            of("fx_from.py"),
            vec!["socket"],
        ),
        expect(
            "a function of an imported module brings what it reaches (import m as h; h.f)",
            of("fx_module.py"),
            vec!["socket"],
        ),
        expect(
            "a star import brings what its names reach",
            of("fx_star.py"),
            vec!["socket"],
        ),
        expect(
            "CONTROL: an imported function that reaches nothing is no reach",
            of("fx_quiet.py"),
            none.clone(),
        ),
        expect(
            "a method reaches what it calls",
            of("fx_method.py"),
            vec!["thread"],
        ),
        expect(
            "a method of an imported class reaches what it calls",
            of("fx_imported_method.py"),
            vec!["socket"],
        ),
        expect(
            "a class brings what its dunder methods call",
            of("fx_dunder.py"),
            vec!["clock"],
        ),
        expect(
            "a subclass of a thread class is a thread",
            of("fx_subclass.py"),
            vec!["thread"],
        ),
        expect(
            "the --selftest branch of main is an entry, its other branch is not",
            of("fx_branch.py"),
            vec!["random"],
        ),
        expect(
            "a mode table's --selftest value is an entry",
            of("fx_table.py"),
            vec!["random"],
        ),
        expect(
            "the --selftest branch of the __main__ block is an entry",
            of("fx_guard.py"),
            vec!["random"],
        ),
        expect(
            "CONTROL: a generator the test seeds is no reach",
            of("fx_seeded.py"),
            none.clone(),
        ),
        expect(
            "a generator built with no seed draws the host's",
            of("fx_unseeded.py"),
            vec!["random"],
        ),
        expect(
            "an imported module's top level runs",
            of("fx_top.py"),
            vec!["clock"],
        ),
        // Red if an annotation a file postpones is read as a use of what it names; CONTROL: the
        // same text evaluating its annotations reaches the class's dunder.
        expect(
            "a postponed annotation is no reach",
            of("fx_annotated.py"),
            none.clone(),
        ),
        // Red if a method call reaches the method of every class that has its name: Box of the
        // helper is never named here, and Loud never in its file.
        expect(
            "a method of a class nothing names is no reach",
            of("fx_unbuilt.py"),
            none.clone(),
        ),
        expect(
            "a method call reaches only the classes named, one named after the call too",
            of("fx_dispatch.py"),
            vec!["clock"],
        ),
        expect(
            "a method a named class inherits is reached",
            of("fx_inherit.py"),
            vec!["thread"],
        ),
        // Red if binding a name to a function at the top level is read as a call of it, or a use
        // of the name is not read as a use of what it names.
        expect(
            "a name bound to a function the selftest never uses is no reach",
            of("fx_bound.py"),
            none.clone(),
        ),
        expect(
            "CONTROL: a name bound to a function is reached where it is used",
            of("fx_bound_used.py"),
            vec!["process"],
        ),
        expect(
            "CONTROL: an annotation the file evaluates is read as code",
            of("fx_evaluated.py"),
            vec!["clock"],
        ),
        expect(
            "a test_ function of a test_*.py file is an entry, a helper it does not call is not",
            of("test_fx.py"),
            vec!["thread"],
        ),
        expect(
            "an import finds the importing file's directory first",
            of("fx_bench.py"),
            vec!["random"],
        ),
        expect(
            "the source of a dotted name",
            [
                "time.sleep",
                "subprocess.CompletedProcess",
                "os.execvp",
                "uuid.uuid5",
                "concurrent.futures.ProcessPoolExecutor",
                "datetime.datetime.fromisoformat",
                "os.path.join",
            ]
            .iter()
            .map(|q| source_of(q, None))
            .collect::<Vec<_>>(),
            vec![
                Some("clock"),
                None,
                Some("process"),
                None,
                Some("thread"),
                None,
                None,
            ],
        ),
    ]
}

/// The rows the fixture tree declares, by file name.
const DECLARED: &[(&str, &str)] = &[
    ("fx_direct.py", "pending\tclock\treads the wall clock"),
    (
        "fx_alias.py",
        "system\tprocess\truns git over a fixture tree",
    ),
    ("fx_from_name.py", "pending\tclock\treads the wall clock"),
    ("fx_from.py", "pending\tsocket\tdials through the helper"),
    ("fx_module.py", "pending\tsocket\tdials through the helper"),
    ("fx_star.py", "pending\tsocket\tdials through the helper"),
    ("fx_method.py", "pending\tthread\tstarts a thread"),
    (
        "fx_imported_method.py",
        "pending\tsocket\tdials through the helper",
    ),
    ("fx_dunder.py", "pending\tclock\treads the wall clock"),
    ("fx_subclass.py", "pending\tthread\tstarts a thread"),
    ("fx_branch.py", "pending\trandom\tdraws the host entropy"),
    ("fx_table.py", "pending\trandom\tdraws the host entropy"),
    ("fx_guard.py", "pending\trandom\tdraws the host entropy"),
    ("fx_unseeded.py", "pending\trandom\tdraws the host entropy"),
    (
        "fx_top.py",
        "pending\tclock\tthe module it imports reads the wall clock",
    ),
    (
        "fx_evaluated.py",
        "pending\tclock\tits annotations name a class that reads the clock",
    ),
    ("fx_dispatch.py", "pending\tclock\treads the wall clock"),
    ("fx_inherit.py", "pending\tthread\tstarts a thread"),
    (
        "fx_bound_used.py",
        "pending\tprocess\truns git through a name bound to it",
    ),
    ("test_fx.py", "pending\tthread\tstarts a pool"),
    ("fx_bench.py", "pending\trandom\tdraws the host entropy"),
];

/// The fixture table, with rows changed (`None` drops one, a new name is appended) and its
/// header.
fn table(change: &[(&str, Option<&str>)], head: &str) -> String {
    let mut merged: Vec<(String, String)> = DECLARED
        .iter()
        .map(|(name, row)| (name.to_string(), row.to_string()))
        .collect();
    for (name, row) in change {
        let at = merged.iter().position(|(n, _)| n == name);
        match (row, at) {
            (None, Some(at)) => {
                merged.remove(at);
            }
            (None, None) => {}
            (Some(row), Some(at)) => merged[at].1 = row.to_string(),
            (Some(row), None) => merged.push((name.to_string(), row.to_string())),
        }
    }
    let mut lines = vec!["# a comment line".to_string(), head.to_string()];
    for (name, row) in merged {
        let path = FIXTURES
            .iter()
            .find(|(path, _)| leaf(path) == name)
            .map_or_else(
                || format!("scripts/lib/{name}"),
                |(path, _)| path.to_string(),
            );
        lines.push(format!("{path}\t{row}"));
    }
    lines.join("\n") + "\n"
}

fn has(text: &str, fragment: &str, files: &[(String, String)]) -> bool {
    judge(&World::new(files), text, None)
        .is_ok_and(|(found, _)| found.iter().any(|f| f.contains(fragment)))
}

/// The table arms: each rule over the fixture tree.
fn table_expects() -> Vec<Expect> {
    let header = HEADER.join("\t");
    let files = fixtures();
    let t = |change: &[(&str, Option<&str>)]| table(change, &header);
    let green = judge(&World::new(&files), &t(&[]), None)
        .map(|(found, _)| found)
        .unwrap_or_else(|lost| vec![lost]);
    let mut broken = files.clone();
    broken.push((
        "scripts/lib/fx_broken.py".to_string(),
        "def selftest(:\n".to_string(),
    ));
    let mut lost = Vec::new();
    let helper_only = vec![("scripts/lib/fx_helper.py".to_string(), HELPER.to_string())];
    if judge(&World::new(&helper_only), &t(&[]), None).is_err() {
        lost.push("an empty population");
    }
    if judge(&World::new(&files), &format!("{header}\n"), None).is_err() {
        lost.push("a table of no row");
    }
    vec![
        expect("the declared tree is green", green, Vec::new()),
        expect(
            "a script that reaches a source with no row is a finding, with its trail",
            has(
                &t(&[("fx_from.py", None)]),
                "fx_from.py` reaches socket and has no row: hand its selftest the facts behind a \
                 seam, or give it a row whose reason says why the host is its subject (socket: \
                 selftest -> dial of scripts/lib/fx_helper.py -> socket.create_connection)",
                &files,
            ),
            true,
        ),
        expect(
            "a row for a file with no selftest entry is a finding",
            has(
                &t(&[("fx_helper.py", Some("pending\tsocket\tthe helper"))]),
                "fx_helper.py` has a row but is not a tracked script",
                &files,
            ),
            true,
        ),
        expect(
            "a row for a file that is not tracked is a finding",
            has(
                &t(&[("gone.py", Some("pending\tclock\tgone"))]),
                "gone.py` has a row but is not a tracked script",
                &files,
            ),
            true,
        ),
        expect(
            "a second row is a finding",
            has(
                &format!(
                    "{}scripts/lib/fx_direct.py\tpending\tclock\tagain\n",
                    t(&[])
                ),
                "fx_direct.py` has 2 rows",
                &files,
            ),
            true,
        ),
        expect(
            "a row with no reason is a finding",
            has(
                &t(&[("fx_direct.py", Some("pending\tclock\t"))]),
                "a row with no reason",
                &files,
            ),
            true,
        ),
        expect(
            "a stale source is a finding",
            has(
                &t(&[("fx_direct.py", Some("pending\tclock,socket\tr"))]),
                "fx_direct.py` no longer reaches socket",
                &files,
            ),
            true,
        ),
        expect(
            "a row for a script that reaches nothing is a finding",
            has(
                &t(&[("fx_unit.py", Some("pending\tclock\tr"))]),
                "fx_unit.py` no longer reaches clock",
                &files,
            ),
            true,
        ),
        expect(
            "a source the row leaves out is a finding, with its trail",
            has(
                &t(&[("fx_method.py", Some("pending\tclock\tr"))]),
                "fx_method.py` reaches thread, which its row does not declare (thread: selftest -> ",
                &files,
            ) && has(
                &t(&[("fx_method.py", Some("pending\tclock\tr"))]),
                " -> threading.Thread)",
                &files,
            ),
            true,
        ),
        expect(
            "an unknown kind is a finding",
            has(
                &t(&[("fx_direct.py", Some("later\tclock\tr"))]),
                "kind `later` is not one",
                &files,
            ),
            true,
        ),
        expect(
            "an unknown source is a finding",
            has(
                &t(&[("fx_direct.py", Some("pending\twall\tr"))]),
                "sources `wall` are not",
                &files,
            ),
            true,
        ),
        expect(
            "a row of three cells is a finding, not dropped",
            has(
                &t(&[("fx_direct.py", Some("pending\tclock"))]),
                "a row not read as 4",
                &files,
            ),
            true,
        ),
        expect(
            "a header that is not the table's is a finding",
            has(
                &table(&[], "path\tsources\treason"),
                "the table's header is not",
                &files,
            ),
            true,
        ),
        expect(
            "a file that does not parse is a finding",
            has(&t(&[]), "fx_broken.py` does not parse", &broken),
            true,
        ),
        expect(
            "an empty population or table is refused, never a pass",
            lost,
            vec!["an empty population", "a table of no row"],
        ),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures: Vec<String> = Vec::new();
    for e in reach_expects().into_iter().chain(table_expects()) {
        report.out(&e.line);
        if !e.ok {
            failures.push(e.name);
        }
    }
    if failures.is_empty() {
        report.out("python-selftest-layer selftest: OK");
    } else {
        report.code = 1;
        report.out(format!(
            "python-selftest-layer selftest: FAILED: {}",
            failures.join(", ")
        ));
    }
    report
}

/// The gate.
pub struct PythonSelftestLayerGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &PythonSelftestLayerGate;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
    Arg::flag(&["--rows"], "rows").help("print the row of each reaching script the table lacks"),
])
.description("R4745 (no register item) -- a Python selftest reaches no wall clock, no host socket, no thread")
.groups(&[
    Group {
        dests: &["check", "selftest", "rows"],
        required: true,
    },
]);

impl Gate for PythonSelftestLayerGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify python_selftest_layer_gate")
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

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus),
            Err(e) => Report::refused(format!("python-selftest-layer: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.iter().any(|p| is_script(p) || p == TABLE);
        asked.then(|| changed(tree, &moved.paths))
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
        if args.flag("rows") {
            return match cx.corpus() {
                Ok(corpus) => rows(corpus),
                Err(e) => Report::refused(format!("python-selftest-layer: FAIL -- {e}")),
            };
        }
        self.check(cx)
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
        assert_eq!(super::GATE.name(), "python_selftest_layer_gate");
    }

    fn holds(expects: Vec<Expect>) {
        let failed: Vec<String> = expects
            .into_iter()
            .filter(|e| !e.ok)
            .map(|e| e.line)
            .collect();
        assert_eq!(failed, Vec::<String>::new());
    }

    #[test]
    fn python_selftest_layer_gate_reach_arms_hold() {
        holds(reach_expects());
    }

    #[test]
    fn python_selftest_layer_gate_table_arms_hold() {
        holds(table_expects());
    }

    #[test]
    fn python_selftest_layer_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert!(report
            .stdout
            .ends_with("python-selftest-layer selftest: OK\n"));
    }

    #[test]
    fn python_selftest_layer_gate_counts_what_it_places() {
        let header = HEADER.join("\t");
        let (found, counts) = judge(&World::new(&fixtures()), &table(&[], &header), None).unwrap();
        assert!(found.is_empty(), "{found:?}");
        assert_eq!(
            counts,
            Counts {
                scripts: 28,
                unit: 7,
                rows: 21,
                pending: 20,
                system: 1
            }
        );
    }

    #[test]
    fn python_selftest_layer_gate_a_negated_test_takes_the_else_branch() {
        let files = vec![(
            "scripts/lib/fx_not.py".to_string(),
            "import os\nimport random\n\n\ndef main(args):\n    if not args.selftest:\n        os.system(\"x\")\n    else:\n        random.random()\n".to_string(),
        )];
        let world = World::new(&files);
        let sources: Vec<&str> = world.reach(0).into_iter().map(|(s, _)| s).collect();
        assert_eq!(sources, vec!["random"]);
    }

    #[test]
    fn python_selftest_layer_gate_refuses_a_missing_table() {
        let corpus = Corpus::in_memory([("scripts/lib/a.py", "def selftest():\n    return 1\n")]);
        let report = check(&corpus);
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "python-selftest-layer: FAIL -- docs/deterministic-tests/python-system-layer.tsv is missing\n"
        );
    }

    #[test]
    fn change_refuses_a_selftest_that_reaches_the_host_and_has_no_row() {
        let (fx, first) = change::repository();
        let second = fx.commit(&[("scripts/lib/new.py", Some(change::HOST))], &[]);
        let report = change::judged(GATE, &fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}{}", report.stdout, report.stderr);
        let said = change::untimed(&report.stderr);
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(
            said[0],
            "change: python_selftest_layer_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `scripts/lib/new.py` reaches process and has no row:"),
            "{said:?}"
        );
        // Red when the row given in the same change does not answer it.
        let rows = format!(
            "{}scripts/lib/new.py\tsystem\tprocess\tthe host too\n",
            change::ROWS
        );
        let third = fx.commit(&[(change::TABLE, Some(&rows))], &[]);
        let report = change::judged(GATE, &fx, &third, &[&first]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            change::untimed(&report.stdout),
            ["change: python_selftest_layer_gate: OK"]
        );
    }

    #[test]
    fn change_follows_a_moved_module_to_the_selftests_that_use_it() {
        let (fx, _) = change::repository();
        let before = fx.commit(
            &[
                ("scripts/lib/helper.py", Some("def ask():\n    return 1\n")),
                (
                    "scripts/lib/user.py",
                    Some("import helper\n\n\ndef selftest():\n    return helper.ask()\n"),
                ),
            ],
            &[],
        );
        let after = fx.commit(
            &[(
                "scripts/lib/helper.py",
                Some("import subprocess\n\n\ndef ask():\n    return subprocess.run([])\n"),
            )],
            &[],
        );
        // Red when only the moved file is asked: its selftest is none, the caller's is.
        let report = change::judged(GATE, &fx, &after, &[&before]);
        assert_eq!(report.code, 1);
        assert!(
            report
                .stderr
                .contains("`scripts/lib/user.py` reaches process"),
            "{}",
            report.stderr
        );
        // Red when a module taken away is followed to nothing.
        let gone = fx.commit(&[("scripts/lib/old.py", None)], &[]);
        let report = change::judged(GATE, &fx, &gone, &[&after]);
        assert!(
            report
                .stderr
                .contains("`scripts/lib/old.py` has a row but is not a tracked script"),
            "{}",
            report.stderr
        );
    }
}
