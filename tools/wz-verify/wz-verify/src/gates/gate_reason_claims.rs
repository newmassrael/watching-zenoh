// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `gate-reason-claims`: what a gate writes in backticks inside its own tables must exist.
//!
//! The port of `scripts/lib/gate_reason_claims.py`, whose docstring states the three classes
//! (REGEX, FIXTURE, REASON), the arms a REASON token resolves by, the per-file budget and the
//! pinned count of declared upstream citations. The scripts are read as Python syntax
//! (`wz_corpus::pyparse`), the Rust corpus through the one corpus of the process.
//!
//! Deliberate differences:
//!
//! 1. The population is the corpus's: the tracked files and the untracked ones git does not
//!    ignore, where the script lists `git ls-files` only. An untracked script under
//!    `scripts/lib` or an untracked crates file is read here and not there.
//! 2. `.h` and `.c` files of the corpus have their comments blanked by the Rust lexer, as the
//!    script's `rust_comments` scanner blanks them; a C construct the two scanners read
//!    differently (a character literal holding a quote is one) can blank different text.
//! 3. `"selftest" in ast.dump(test)` is read as a name, attribute, keyword, argument or string
//!    constant of the test that contains `selftest`; a bytes constant is not read (the parser
//!    keeps no bytes value).
//! 4. A store that cannot be parsed is refused with the corpus's reason in the parentheses, not
//!    the text of Python's exception; a store whose top level is no object is refused as one
//!    holding no `inventory_entries` (the script dies on it).
//! 5. The selftest's line-continuation control reads an in-memory tree, not a temporary
//!    directory; a tree the selftest cannot read is a SELFTEST FAIL line, not a traceback.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::ast::{BinOpKind, Ctx, Id, Tree, C, K};
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pyparse, Corpus, Literals};

use crate::gate::{prog, Context, Gate, Report};
use crate::gates::upstream_citation_anchor_gate::resolved_spans;
use crate::text::{fnmatch, py_str, py_str_list};

const GATES: &str = "scripts/lib";
const STORE: &str = "docs/.atomic/workspace.atomic.json";

/// An inventory id is lowercase words joined by hyphens; a citation of a family of them adds
/// glob characters and nothing else.
static INVENTORY_GLOB: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^[a-z0-9-]*[*?\[\]][a-z0-9*?\[\]-]*$", pyre::NONE));

/// The punctuation a Rust expression is made of.
const EXPRESSION_PUNCT: &str = ".()[]{}:,#";

static IDENTIFIER: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));

/// A citation of a repository this tree does not hold, saying which one.
static UPSTREAM_CITATION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([a-z][a-z0-9-]*):(?!:)(\S.*)$", pyre::NONE));

/// Where a `git clone` URL may be written down.
pub const UPSTREAM_SOURCES: [&str; 3] = [".gitmodules", "scripts/", ".github/"];

/// The `re` entry points whose first argument is a pattern.
const RE_FUNCS: [&str; 9] = [
    "compile",
    "search",
    "match",
    "fullmatch",
    "findall",
    "finditer",
    "sub",
    "subn",
    "split",
];

/// Citations that resolve nowhere today, per file: a ratchet, empty now.
const BUDGET: &[(&str, usize)] = &[];

/// How many citations declare an upstream, pinned.
const DECLARED_UPSTREAM: usize = 3;

static TAG_ARCHIVE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"(https://github\.com/[\w.-]+/[\w.-]+)/archive/refs/tags/@VERSION@\.tar\.gz",
        pyre::NONE,
    )
});
static GITMODULES_URL: LazyLock<Re> = LazyLock::new(|| Re::new(r"url\s*=\s*(\S+)", pyre::NONE));
static GIT_CLONE: LazyLock<Re> = LazyLock::new(|| Re::new(r"git\s+clone[^\n]*", pyre::NONE));
static CLONE_URL: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?:https://|git@)\S+", pyre::NONE));
static BACKTICKED: LazyLock<Re> = LazyLock::new(|| Re::new(r"`([^`]+)`", pyre::NONE));

/// The gate.
pub struct GateReasonClaims;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &GateReasonClaims;

/// `dict[key] = value` on a list of pairs: a key already there keeps its place.
fn put(pairs: &mut Vec<(String, String)>, key: &str, value: &str) {
    match pairs.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value.to_string(),
        None => pairs.push((key.to_string(), value.to_string())),
    }
}

/// `repository URL -> tag`, for each source a pin file (`scripts/*.pin`) fetches.
pub fn pin_file_sources(text: &str) -> Vec<(String, String)> {
    let mut values: Vec<(String, String)> = Vec::new();
    for line in py::splitlines(text) {
        if !line.is_empty() && !line.starts_with('#') {
            if let Some((key, value)) = line.split_once('=') {
                put(&mut values, key, value);
            }
        }
    }
    let mut sources: Vec<(String, String)> = Vec::new();
    for (key, value) in &values {
        let Some(stem) = key.strip_suffix("_SOURCE_URL") else {
            continue;
        };
        let version_key = format!("{stem}_VERSION");
        let version = values
            .iter()
            .find(|(k, _)| *k == version_key)
            .map(|(_, v)| v.as_str());
        if let (Some(got), Some(version)) = (TAG_ARCHIVE.fullmatch(value), version) {
            if !version.is_empty() {
                put(&mut sources, got.g(1), version);
            }
        }
    }
    sources
}

/// Every repository URL this tree already fetches, derived from the tree.
pub fn upstream_urls(corpus: &Corpus, paths: &[&str]) -> BTreeSet<String> {
    let mut urls = BTreeSet::new();
    for path in paths {
        if !UPSTREAM_SOURCES.iter().any(|s| path.starts_with(s)) {
            continue;
        }
        let Ok(Some(text)) = corpus.text(path) else {
            continue;
        };
        let joined = text.replace("\\\n", " ");
        let mut found: Vec<String> = Vec::new();
        if *path == ".gitmodules" {
            found.extend(GITMODULES_URL.findall(&joined));
        }
        if path.ends_with(".pin") {
            found.extend(pin_file_sources(text).into_iter().map(|(url, _)| url));
        }
        for clone in GIT_CLONE.findall(&joined) {
            found.extend(CLONE_URL.findall(&clone));
        }
        for url in found {
            let cleaned = py::strip_chars(&url, "\"' \\").trim_end_matches('/');
            if !cleaned.is_empty() {
                urls.insert(cleaned.to_string());
            }
        }
    }
    urls
}

/// The last path segment of every URL [`upstream_urls`] derives.
pub fn upstream_names(corpus: &Corpus, paths: &[&str]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for url in upstream_urls(corpus, paths) {
        let last = url.rsplit('/').next().unwrap_or("");
        let name = last.strip_suffix(".git").unwrap_or(last);
        if !name.is_empty() {
            names.insert(name.to_string());
        }
    }
    names
}

/// The store's inventory ids, read as a structured field.
fn inventory_ids(corpus: &Corpus, root: Option<&Path>) -> Result<BTreeSet<String>, String> {
    let unreadable = |why: String| {
        format!(
            "the inventory oracle {STORE} could not be read ({why}); the inventory-glob arm has \
             no input and must not guess in either direction."
        )
    };
    let data = match corpus.json(STORE) {
        Ok(Some(data)) => data,
        Ok(None) => {
            let full = root.map_or_else(
                || STORE.to_string(),
                |root| root.join(STORE).display().to_string(),
            );
            return Err(unreadable(format!(
                "[Errno 2] No such file or directory: {}",
                py_str(&full)
            )));
        }
        Err(e) => return Err(unreadable(e.to_string())),
    };
    let entries = data.get("inventory_entries");
    let ids: BTreeSet<String> = if let Some(map) = entries.and_then(|e| e.as_object()) {
        map.keys().cloned().collect()
    } else if let Some(list) = entries.and_then(|e| e.as_array()) {
        list.iter()
            .filter(|e| e.is_object())
            .filter_map(|e| {
                let id = e
                    .get("id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty());
                id.or_else(|| e.get("inventory_id").and_then(|v| v.as_str()))
                    .map(str::to_string)
            })
            .collect()
    } else {
        return Err(format!(
            "{STORE} holds no `inventory_entries` this arm can read."
        ));
    };
    if ids.is_empty() {
        return Err(format!(
            "{STORE} reports an EMPTY inventory. Every glob would resolve nowhere for the wrong \
             reason, which reads as a citation defect."
        ));
    }
    Ok(ids)
}

/// What a claim may be answered by, and nothing else: `scripts/**` is absent by construction.
pub struct Claims<'c> {
    paths: HashSet<&'c str>,
    path_list: Vec<&'c str>,
    tops: HashSet<&'c str>,
    code: String,
    whole: String,
    per_file: Vec<&'c str>,
    pub files: usize,
    inventory: BTreeSet<String>,
    pub upstreams: BTreeSet<String>,
}

impl<'c> Claims<'c> {
    pub fn new(corpus: &'c Corpus, root: Option<&Path>) -> Result<Claims<'c>, String> {
        let path_list: Vec<&'c str> = corpus.entries().keys().map(String::as_str).collect();
        let paths: HashSet<&'c str> = path_list.iter().copied().collect();
        let tops: HashSet<&'c str> = path_list
            .iter()
            .filter_map(|p| p.split_once('/').map(|(top, _)| top))
            .collect();
        let mut code: Vec<&'c str> = Vec::new();
        let mut whole: Vec<&'c str> = Vec::new();
        for path in &path_list {
            if !path.starts_with("crates/")
                || ![".rs", ".h", ".c"].iter().any(|e| path.ends_with(e))
            {
                continue;
            }
            let Some(file) = corpus.file(path) else {
                continue;
            };
            let (Ok(raw), Ok(stripped)) = (file.text(), file.stripped(Literals::Keep)) else {
                continue;
            };
            code.push(stripped);
            whole.push(raw);
        }
        let files = code.len();
        let inventory = inventory_ids(corpus, root)?;
        let upstreams = upstream_names(corpus, &path_list);
        if upstreams.is_empty() {
            return Err(
                "no `git clone` URL and no submodule url is readable, so the upstream \
                        set is empty and every declared citation would be refused for the wrong \
                        reason."
                    .to_string(),
            );
        }
        Ok(Claims {
            paths,
            path_list,
            tops,
            code: code.join("\n"),
            whole: whole.join("\n"),
            per_file: whole,
            files,
            inventory,
            upstreams,
        })
    }

    /// A citation that declares its repository, judged on the declaration.
    fn upstream_declared(&self, token: &str) -> Option<&'static str> {
        let found = UPSTREAM_CITATION.match_(token)?;
        self.upstreams
            .contains(found.g(1))
            .then_some("declared upstream")
    }

    /// Whether one tracked file carries every identifier of the expression.
    fn expression_holds(&self, token: &str) -> bool {
        let parts = IDENTIFIER.findall(token);
        if !parts.iter().any(|p| p.chars().count() > 1) {
            return false;
        }
        let needles: Vec<Re> = parts
            .iter()
            .map(|p| {
                Re::new(
                    &format!(r"(?<![A-Za-z0-9_]){}(?![A-Za-z0-9_])", pyre::escape(p)),
                    pyre::NONE,
                )
            })
            .collect();
        self.per_file
            .iter()
            .any(|text| needles.iter().all(|n| n.is_match(text)))
    }

    /// Where `token` resolves, or none.
    pub fn resolve(&self, token: &str, siblings: &BTreeSet<String>) -> Option<&'static str> {
        if siblings.contains(token) {
            return Some("sibling row");
        }
        if UPSTREAM_CITATION.match_(token).is_some() {
            return self.upstream_declared(token);
        }
        if token.contains('/') && !token.chars().any(py::is_space) {
            let top = token.split_once('/').map_or(token, |(top, _)| top);
            if self.tops.contains(top) {
                if self.paths.contains(token) {
                    return Some("tracked path");
                }
                if token.ends_with('/') && self.path_list.iter().any(|p| p.starts_with(token)) {
                    return Some("tracked path");
                }
                if token.contains(['*', '?', '['])
                    && self.path_list.iter().any(|p| fnmatch(token, p))
                {
                    return Some("tracked path");
                }
                return None;
            }
        }
        if INVENTORY_GLOB.match_(token).is_some() {
            if self.inventory.iter().any(|i| fnmatch(token, i)) {
                return Some("inventory ids");
            }
            return None;
        }
        if self.inventory.contains(token) {
            return Some("inventory ids");
        }
        if expression_shaped(token) {
            return self.expression_holds(token).then_some("one crates file");
        }
        let needle = token.rsplit("::").next().unwrap_or(token);
        let haystack = if token.contains(' ') {
            &self.whole
        } else {
            &self.code
        };
        haystack.contains(needle).then_some("crates source")
    }
}

/// Whether `token` is in the expression arm's shape: punctuation besides spaces, all of it a
/// Rust expression's.
fn expression_shaped(token: &str) -> bool {
    let marks: BTreeSet<char> = token
        .chars()
        .filter(|&c| !(py::is_alnum(c) || c == '_') && c != ' ')
        .collect();
    !marks.is_empty() && marks.iter().all(|&c| EXPRESSION_PUNCT.contains(c))
}

// The classifier: three derivations, in the order they must run.

/// Python's `str.isupper`: a cased character, and none of them lower case.
fn is_upper(name: &str) -> bool {
    name.chars().any(char::is_uppercase) && !name.chars().any(char::is_lowercase)
}

/// The names of `pool` that `node` loads.
fn loads(tree: &Tree, node: Id, pool: &HashSet<String>) -> BTreeSet<String> {
    tree.walk(node)
        .into_iter()
        .filter_map(|sub| match tree.kind(sub) {
            K::Name { id, ctx } if *ctx == Ctx::Load && pool.contains(id) => Some(id.clone()),
            _ => None,
        })
        .collect()
}

/// Whether `ast.dump(node)` would carry `word`: a name, attribute, keyword, argument or string
/// constant under it that does.
fn dump_mentions(tree: &Tree, node: Id, word: &str) -> bool {
    tree.walk(node).into_iter().any(|sub| match tree.kind(sub) {
        K::Name { id, .. } => id.contains(word),
        K::Attribute { attr, .. } => attr.contains(word),
        K::Constant(C::Str(s)) => s.contains(word),
        K::Keyword { arg: Some(arg), .. } => arg.contains(word),
        K::Arg { name, .. } => name.contains(word),
        K::FunctionDef { name, .. } | K::ClassDef { name, .. } => name.contains(word),
        K::Alias { name, asname } => {
            name.contains(word) || asname.as_deref().is_some_and(|a| a.contains(word))
        }
        K::ExceptHandler { name: Some(n), .. } => n.contains(word),
        K::Global(names) | K::Nonlocal(names) => names.iter().any(|n| n.contains(word)),
        K::ImportFrom {
            module: Some(m), ..
        } => m.contains(word),
        _ => false,
    })
}

/// Functions reachable from the `--selftest` branch, by call graph.
fn selftest_closure(tree: &Tree) -> BTreeSet<String> {
    let mut funcs: HashMap<String, Id> = HashMap::new();
    for &node in tree.body() {
        if let K::FunctionDef { name, .. } = tree.kind(node) {
            funcs.insert(name.clone(), node);
        }
    }
    let pool: HashSet<String> = funcs.keys().cloned().collect();
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for node in tree.walk(tree.root) {
        match tree.kind(node) {
            K::If { test, body, .. } if dump_mentions(tree, *test, "selftest") => {
                for &stmt in body {
                    seeds.extend(loads(tree, stmt, &pool));
                }
            }
            K::IfExp { test, body, .. } if dump_mentions(tree, *test, "selftest") => {
                seeds.extend(loads(tree, *body, &pool));
            }
            _ => {}
        }
    }
    let mut closure = seeds.clone();
    let mut stack: Vec<String> = seeds.into_iter().collect();
    while let Some(name) = stack.pop() {
        let Some(&def) = funcs.get(&name) else {
            continue;
        };
        for called in loads(tree, def, &pool) {
            if closure.insert(called.clone()) {
                stack.push(called);
            }
        }
    }
    closure
}

/// Module names used to build a string: `+`, `%`, an f-string, `format`, `join`.
fn composed_names(tree: &Tree, value: Id, pool: &HashSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for node in tree.walk(value) {
        let composing = match tree.kind(node) {
            K::BinOp { op, .. } => matches!(op, BinOpKind::Add | BinOpKind::Mod),
            K::JoinedStr(_) => true,
            K::Call { func, .. } => matches!(
                tree.kind(*func),
                K::Attribute { attr, .. } if attr == "format" || attr == "join"
            ),
            _ => false,
        };
        if composing {
            out.extend(loads(tree, node, pool));
        }
    }
    out
}

/// Local name -> the module tables it iterates over.
fn iteration_binds(tree: &Tree, pool: &HashSet<String>) -> HashMap<String, BTreeSet<String>> {
    let mut binds: HashMap<String, BTreeSet<String>> = HashMap::new();
    for node in tree.walk(tree.root) {
        let (target, iterable) = match tree.kind(node) {
            K::Comprehension { target, iter, .. } | K::For { target, iter, .. } => (*target, *iter),
            _ => continue,
        };
        if let Some(name) = tree.name_id(target) {
            binds
                .entry(name.to_string())
                .or_default()
                .extend(loads(tree, iterable, pool));
        }
    }
    binds
}

fn is_re_call(tree: &Tree, node: Id) -> bool {
    let K::Call { func, .. } = tree.kind(node) else {
        return false;
    };
    match tree.kind(*func) {
        K::Attribute { value, attr, .. } => {
            RE_FUNCS.contains(&attr.as_str()) && tree.name_id(*value) == Some("re")
        }
        _ => false,
    }
}

/// The value an `Assign` node assigns.
fn assign_value(tree: &Tree, node: Id) -> Id {
    match tree.kind(node) {
        K::Assign { value, .. } => *value,
        _ => node,
    }
}

/// Every module table that is a regular expression, by dataflow.
fn regex_tables(tree: &Tree, assigns: &[(String, Id)]) -> BTreeSet<String> {
    let pool: HashSet<String> = assigns.iter().map(|(n, _)| n.clone()).collect();
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for (name, node) in assigns {
        if tree
            .walk(assign_value(tree, *node))
            .into_iter()
            .any(|sub| is_re_call(tree, sub))
        {
            seeds.insert(name.clone());
        }
    }
    let binds = iteration_binds(tree, &pool);
    for node in tree.walk(tree.root) {
        if !is_re_call(tree, node) {
            continue;
        }
        let K::Call { args, .. } = tree.kind(node) else {
            continue;
        };
        let Some(&argument) = args.first() else {
            continue;
        };
        if let Some(name) = tree.name_id(argument) {
            if pool.contains(name) {
                seeds.insert(name.to_string());
            }
        }
        seeds.extend(composed_names(tree, argument, &pool));
        for sub in tree.walk(argument) {
            if let Some(bound) = tree.name_id(sub).and_then(|n| binds.get(n)) {
                seeds.extend(bound.iter().cloned());
            }
        }
    }
    let lookup: HashMap<&str, Id> = assigns.iter().map(|(n, id)| (n.as_str(), *id)).collect();
    let mut out = seeds.clone();
    let mut stack: Vec<String> = seeds.into_iter().collect();
    while let Some(name) = stack.pop() {
        let Some(&node) = lookup.get(name.as_str()) else {
            continue;
        };
        for fragment in composed_names(tree, assign_value(tree, node), &pool) {
            if out.insert(fragment.clone()) {
                stack.push(fragment);
            }
        }
    }
    out
}

/// Top-level functions reaching `name`, through module-level composition.
fn reader_functions(tree: &Tree, name: &str, seen: &mut HashSet<String>) -> BTreeSet<String> {
    if !seen.insert(name.to_string()) {
        return BTreeSet::new();
    }
    let only: HashSet<String> = HashSet::from([name.to_string()]);
    let mut funcs = BTreeSet::new();
    let mut tables: Vec<String> = Vec::new();
    for &top in tree.body() {
        match tree.kind(top) {
            K::FunctionDef { name: def, .. } => {
                if !loads(tree, top, &only).is_empty() {
                    funcs.insert(def.clone());
                }
            }
            K::Assign { targets, value } => {
                if loads(tree, *value, &only).is_empty() {
                    continue;
                }
                for &target in targets {
                    if let Some(t) = tree.name_id(target) {
                        if !tables.iter().any(|x| x == t) {
                            tables.push(t.to_string());
                        }
                    }
                }
            }
            _ => {}
        }
    }
    for table in tables {
        funcs.extend(reader_functions(tree, &table, seen));
    }
    funcs
}

/// Every string that is a key or a member of some UPPERCASE table here.
pub fn sibling_keys(tree: &Tree) -> BTreeSet<String> {
    let mut keys = BTreeSet::new();
    let strs = |ids: &mut dyn Iterator<Item = &Id>| -> Vec<String> {
        ids.filter_map(|&id| tree.const_str(id).map(str::to_string))
            .collect()
    };
    for &node in tree.body() {
        let K::Assign { targets, value } = tree.kind(node) else {
            continue;
        };
        if !targets
            .iter()
            .any(|&t| tree.name_id(t).is_some_and(is_upper))
        {
            continue;
        }
        for sub in tree.walk(*value) {
            match tree.kind(sub) {
                K::Dict { keys: ks, .. } => keys.extend(strs(&mut ks.iter().flatten())),
                K::Set(elts) | K::List { elts, .. } | K::Tuple { elts, .. } => {
                    keys.extend(strs(&mut elts.iter()))
                }
                _ => {}
            }
        }
    }
    keys
}

/// Reads a string constant `name` of the sibling module `module` under scripts/lib, or None.
pub type Sibling<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

/// A [`Sibling`] that reads none.
pub fn no_sibling(_module: &str, _name: &str) -> Option<String> {
    None
}

/// The names `tree` binds, at its top level, to one string literal.
pub fn module_strings(tree: &Tree) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for &node in tree.body() {
        let K::Assign { targets, value } = tree.kind(node) else {
            continue;
        };
        let [target] = targets.as_slice() else {
            continue;
        };
        if let (Some(name), Some(text)) = (tree.name_id(*target), tree.const_str(*value)) {
            out.insert(name.to_string(), text.to_string());
        }
    }
    out
}

/// Name -> (module, name) for each top-level import of a one-segment module: `import m [as a]`
/// binds `a` to (m, None), whose attributes are m's names; `from m import n [as a]` binds `a`
/// to (m, n).
fn module_imports(tree: &Tree) -> HashMap<String, (String, Option<String>)> {
    let mut out = HashMap::new();
    let alias = |id: Id| match tree.kind(id) {
        K::Alias { name, asname } => Some((name.clone(), asname.clone())),
        _ => None,
    };
    for &node in tree.body() {
        match tree.kind(node) {
            K::Import(names) => {
                for (name, asname) in names.iter().filter_map(|&a| alias(a)) {
                    if !name.contains('.') {
                        out.insert(asname.unwrap_or_else(|| name.clone()), (name, None));
                    }
                }
            }
            K::ImportFrom {
                module: Some(module),
                names,
                level: 0,
            } if !module.is_empty() && !module.contains('.') => {
                for (name, asname) in names.iter().filter_map(|&a| alias(a)) {
                    if name != "*" {
                        let bound = asname.unwrap_or_else(|| name.clone());
                        out.insert(bound, (module.clone(), Some(name)));
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A name or an attribute chain as Python writes it, `value` for any other expression.
fn dotted(tree: &Tree, node: Id) -> String {
    match tree.kind(node) {
        K::Name { id, .. } => id.clone(),
        K::Attribute { value, attr, .. } => format!("{}.{attr}", dotted(tree, *value)),
        _ => "value".to_string(),
    }
}

/// The texts of the string literals under `value`, an f-string read whole: adjacent literals with
/// one f-string among them are one `JoinedStr`, and read part by part a citation it formats
/// splits at the value and the sentence after it is paired into a token. A formatted value that
/// names a string constant of this module or of a sibling it imports stands as that string; any
/// other (a call, a conversion, a format spec) stands as `<unread NAME>`, which no arm resolves.
fn string_texts(tree: &Tree, value: Id, sibling: Sibling<'_>) -> Vec<String> {
    let own = module_strings(tree);
    let imports = module_imports(tree);
    let read = |node: Id| -> Option<String> {
        match tree.kind(node) {
            K::Name { id, .. } => {
                if let Some(text) = own.get(id) {
                    return Some(text.clone());
                }
                match imports.get(id) {
                    Some((module, Some(name))) => sibling(module, name),
                    _ => None,
                }
            }
            K::Attribute { value, attr, .. } => match imports.get(tree.name_id(*value)?) {
                Some((module, None)) => sibling(module, attr),
                _ => None,
            },
            _ => None,
        }
    };
    let formatted = |part: Id| -> String {
        if let Some(text) = tree.const_str(part) {
            return text.to_string();
        }
        let inner = match tree.kind(part) {
            K::FormattedValue {
                value,
                conversion,
                format_spec,
            } => {
                if *conversion == -1 && format_spec.is_none() {
                    if let Some(text) = read(*value) {
                        return text;
                    }
                }
                *value
            }
            _ => part,
        };
        format!("<unread {}>", dotted(tree, inner))
    };
    let walked = tree.walk(value);
    let mut parts = HashSet::new();
    let mut specs = HashSet::new();
    for &node in &walked {
        match tree.kind(node) {
            K::JoinedStr(values) => parts.extend(values.iter().copied()),
            K::FormattedValue {
                format_spec: Some(spec),
                ..
            } => {
                specs.insert(*spec);
            }
            _ => {}
        }
    }
    walked
        .into_iter()
        .filter_map(|sub| match tree.kind(sub) {
            K::JoinedStr(values) if !specs.contains(&sub) => {
                Some(values.iter().map(|&p| formatted(p)).collect())
            }
            K::Constant(C::Str(text)) if !parts.contains(&sub) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The backticked tokens of `text` that are this gate's to resolve. An upstream citation the
/// anchor gate grades against the pin (a span of [`resolved_spans`]) is that gate's claim, both
/// halves of it: the path is not a file of this tree and the needle is upstream's text.
fn claimed_tokens(text: &str) -> Vec<String> {
    let spans = resolved_spans(text);
    BACKTICKED
        .finditer(text)
        .iter()
        .filter(|m| {
            let (start, end) = (m.start() + 1, m.end() - 1);
            !spans.iter().any(|&(a, b)| a <= start && end <= b)
        })
        .map(|m| m.g(1).to_string())
        .collect()
}

/// One table that carries backticked tokens: its name, its class and the tokens.
pub type Table = (String, &'static str, Vec<String>);

/// The tables of a module that carry backticked tokens, in the order the module first assigns
/// them.
pub fn classify(tree: &Tree, sibling: Sibling<'_>) -> Vec<Table> {
    let mut assigns: Vec<(String, Id)> = Vec::new();
    for &node in tree.body() {
        let K::Assign { targets, .. } = tree.kind(node) else {
            continue;
        };
        for &target in targets {
            let Some(name) = tree.name_id(target).filter(|n| is_upper(n)) else {
                continue;
            };
            match assigns.iter_mut().find(|(n, _)| n == name) {
                Some(slot) => slot.1 = node,
                None => assigns.push((name.to_string(), node)),
            }
        }
    }
    let regexy = regex_tables(tree, &assigns);
    let closure = selftest_closure(tree);
    let mut out = Vec::new();
    for (name, node) in &assigns {
        let tokens: Vec<String> = string_texts(tree, assign_value(tree, *node), sibling)
            .iter()
            .map(String::as_str)
            .flat_map(claimed_tokens)
            .collect();
        if tokens.is_empty() {
            continue;
        }
        if regexy.contains(name) {
            out.push((name.clone(), "REGEX", tokens));
            continue;
        }
        let readers = reader_functions(tree, name, &mut HashSet::new());
        let fixture = !readers.is_empty() && !closure.is_empty() && readers.is_subset(&closure);
        let class = if fixture { "FIXTURE" } else { "REASON" };
        out.push((name.clone(), class, tokens));
    }
    out
}

/// What a survey of the gates' tables finds.
pub struct Survey {
    pub counts: BTreeMap<&'static str, usize>,
    /// File name -> its unresolved tokens, in the order met.
    pub unresolved: BTreeMap<String, Vec<String>>,
    pub tables: usize,
    pub declared: Vec<String>,
}

pub fn survey(corpus: &Corpus, claims: &Claims) -> Survey {
    let mut counts = BTreeMap::from([("REASON", 0), ("FIXTURE", 0), ("REGEX", 0)]);
    let mut unresolved: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut declared = Vec::new();
    let mut tables = 0;
    let prefix = format!("{GATES}/");
    let sibling = |module: &str, name: &str| -> Option<String> {
        let Ok(Some(text)) = corpus.text(&format!("{GATES}/{module}.py")) else {
            return None;
        };
        let tree = pyparse::parse(text).ok()?;
        module_strings(&tree).remove(name)
    };
    for path in corpus.entries().keys() {
        if !path.starts_with(&prefix) || !path.ends_with(".py") {
            continue;
        }
        let Ok(Some(text)) = corpus.text(path) else {
            continue;
        };
        let Ok(tree) = pyparse::parse(text) else {
            continue;
        };
        let siblings = sibling_keys(&tree);
        for (_name, kind, tokens) in classify(&tree, &sibling) {
            tables += 1;
            *counts.entry(kind).or_default() += tokens.len();
            if kind != "REASON" {
                continue;
            }
            for token in tokens {
                match claims.resolve(&token, &siblings) {
                    None => unresolved
                        .entry(py::basename(path).to_string())
                        .or_default()
                        .push(token),
                    Some("declared upstream") => declared.push(token),
                    Some(_) => {}
                }
            }
        }
    }
    Survey {
        counts,
        unresolved,
        tables,
        declared,
    }
}

/// `sorted(set(items))[:4]`, as Python writes it.
fn first_four(items: &[String]) -> String {
    let set: BTreeSet<&String> = items.iter().collect();
    let first: Vec<&String> = set.into_iter().take(4).collect();
    py_str_list(&first)
}

fn run(corpus: &Corpus, root: Option<&Path>) -> Result<Report, String> {
    let claims = Claims::new(corpus, root)?;
    if claims.files == 0 {
        return Err(
            "the corpus holds no crates source, so every identifier claim would resolve \
                    nowhere for the wrong reason."
                .to_string(),
        );
    }
    let found = survey(corpus, &claims);
    let total: usize = found.counts.values().sum();
    if total == 0 {
        return Err(
            "no gate table carries a backticked token at all. The population is derived \
                    from the tables' own backticks; zero of them means this gate is checking \
                    nothing and reporting green."
                .to_string(),
        );
    }
    let mut report = Report::default();
    report.out(format!(
        "gate-reason-claims: {} table(s) carrying {total} backticked token(s) -- {} REASON, {} \
         FIXTURE, {} REGEX; corpus is {} crates file(s), scripts/** deliberately absent",
        found.tables,
        found.counts["REASON"],
        found.counts["FIXTURE"],
        found.counts["REGEX"],
        claims.files
    ));
    let mut findings: Vec<String> = Vec::new();
    if found.declared.len() != DECLARED_UPSTREAM {
        let verb = if found.declared.len() > DECLARED_UPSTREAM {
            "ADDED"
        } else {
            "REMOVED"
        };
        findings.push(format!(
            "{} citation(s) declare an upstream, pinned at {DECLARED_UPSTREAM} -- this change \
             {verb} one ({}). The name is checked against the repositories this tree clones and \
             the REMAINDER is checked by nothing, so a declaration moves this number rather than \
             buying silence: move the pin and say which citation it is.",
            found.declared.len(),
            first_four(&found.declared)
        ));
    }
    let budget_of = |name: &str| {
        BUDGET
            .iter()
            .find(|(n, _)| *n == name)
            .map_or(0, |(_, b)| *b)
    };
    for (name, missing) in &found.unresolved {
        let budget = budget_of(name);
        if missing.len() > budget {
            findings.push(format!(
                "{name}: {} unresolved citation(s), budget {budget} -- {}. A count above budget \
                 is a citation this change ADDED: fix the citation, never the budget.",
                missing.len(),
                first_four(missing)
            ));
        }
    }
    let mut budgets: Vec<&(&str, usize)> = BUDGET.iter().collect();
    budgets.sort();
    for (name, budget) in budgets {
        let actual = found.unresolved.get(*name).map_or(0, Vec::len);
        if actual < *budget {
            findings.push(format!(
                "{name}: {actual} unresolved citation(s) against a budget of {budget} -- the \
                 change REPAIRED one, so lower the budget to {actual} in this same commit or the \
                 ratchet stops turning."
            ));
        }
    }
    if !findings.is_empty() {
        report.err("gate-reason-claims: FAIL");
        for finding in findings {
            report.err(format!("  - {finding}"));
        }
        report.code = 1;
        return Ok(report);
    }
    let spent: usize = found.unresolved.values().map(Vec::len).sum();
    report.out(format!(
        "  budget: {spent} citation(s) resolve nowhere, across {} file(s), exactly as pinned",
        found.unresolved.len()
    ));
    report.out(format!(
        "  declared upstream: {} citation(s) name a repository this tree clones ({} known), \
         exactly as pinned; what follows the colon is checked by nothing and says so",
        found.declared.len(),
        claims.upstreams.len()
    ));
    Ok(report)
}

// The selftest: every derivation driven by a fixture that must move it.

fn classes(source: &str) -> HashMap<String, &'static str> {
    match pyparse::parse(source) {
        Ok(tree) => classify(&tree, &no_sibling)
            .into_iter()
            .map(|(name, kind, _)| (name, kind))
            .collect(),
        Err(_) => HashMap::new(),
    }
}

/// Python's `repr` of `got.get(key)`.
fn class_repr(got: &HashMap<String, &'static str>, key: &str) -> String {
    got.get(key)
        .map_or_else(|| "None".to_string(), |k| py_str(k))
}

/// `got.get(key) == want`, or the failure `what` names with what it got.
fn expect_class(source: &str, key: &str, want: &str, what: &str) -> Result<(), String> {
    let got = classes(source);
    if got.get(key).copied() == Some(want) {
        Ok(())
    } else {
        Err(format!("{what} {}", class_repr(&got, key)))
    }
}

/// The classifier's derivations, over fixtures of their own.
fn classifier_cases() -> Result<(), String> {
    let regex_in_selftest = "import re\nPAT = r'`([^`]+)`'\ndef helper(s):\n    return \
                             re.findall(PAT, s)\ndef selftest():\n    return helper('x')\nif \
                             args.selftest:\n    selftest()\n";
    expect_class(
        regex_in_selftest,
        "PAT",
        "REGEX",
        "a regex read only from the selftest was classed",
    )?;
    let two_hops = "import re\nFRAG = r'`(z_[a-z]*)`'\nPATTERNS = [FRAG + r' is not declared', \
                    r'no `exported` ' + FRAG]\ndef main():\n    return [re.compile(p) for p in \
                    PATTERNS]\n";
    expect_class(
        two_hops,
        "FRAG",
        "REGEX",
        "a fragment concatenated into a compiled table was",
    )?;
    expect_class(
        two_hops,
        "PATTERNS",
        "REGEX",
        "a table a comprehension compiles was",
    )?;
    let subscripted = "import re\nREASONS = {'k': 'cites `something`'}\nPAT = \
                       re.compile(REASONS['k'])\ndef main():\n    return PAT\n";
    if classes(subscripted).get("REASONS") == Some(&"REGEX") {
        return Err("a table a pattern SUBSCRIPTS was exempted as a regex".to_string());
    }
    let chained = "SRC = 'a `first` token'\nFILES = {'src': SRC}\ndef _selftest():\n    return \
                   FILES\nif args.selftest:\n    _selftest()\n";
    expect_class(
        chained,
        "SRC",
        "FIXTURE",
        "a fixture composed into another was classed",
    )?;
    let as_expression = "SRC = 'a `first` token'\ndef _selftest():\n    return SRC\ndef \
                         check():\n    return 0\ndef main():\n    return _selftest() if \
                         args.selftest else check()\n";
    expect_class(
        as_expression,
        "SRC",
        "FIXTURE",
        "a fixture behind a conditional-expression dispatch was",
    )?;
    expect_class(
        &as_expression.replace("return 0", "return SRC"),
        "SRC",
        "REASON",
        "a table the expression's production arm reads was",
    )?;
    let escaped = chained.replace(
        "def _selftest():",
        "def main():\n    return FILES\ndef _selftest():",
    );
    expect_class(
        &escaped,
        "SRC",
        "REASON",
        "a table read outside the closure was classed",
    )?;
    let plain = "TABLE = {'k': 'cites `something`'}\ndef main():\n    return TABLE\n";
    expect_class(
        plain,
        "TABLE",
        "REASON",
        "a table in a module with no selftest was classed",
    )?;
    // The fixture's path is split in this source so that the line is not itself a citation.
    let anchored = concat!(
        "TABLE = {'k': 'cites `zenoh/src/api/' 'session.rs` @ `fn x()` and `something`'}\n",
        "def main():\n    return TABLE\n"
    );
    let read = pyparse::parse(anchored).ok().and_then(|tree| {
        classify(&tree, &no_sibling)
            .into_iter()
            .find(|(name, ..)| name == "TABLE")
            .map(|(_, kind, tokens)| (kind, tokens))
    });
    if read != Some(("REASON", vec!["something".to_string()])) {
        return Err(
            "the halves of an anchored upstream citation were read as tokens of this gate"
                .to_string(),
        );
    }
    formatted_cases()?;
    let not_a_pattern = "import re\nSUBJ = 'a `token` here'\ndef main():\n    return \
                         re.sub(r'x', '', SUBJ) + SUBJ.split(',')[0]\n";
    expect_class(
        not_a_pattern,
        "SUBJ",
        "REASON",
        "a regex SUBJECT was classed",
    )
}

/// The class and tokens `classify` reads for `key` in `source`, as Python's `repr` of
/// `classify(...).get(key)` writes them.
fn tokens_repr(source: &str, key: &str, sibling: Sibling<'_>) -> String {
    let found = pyparse::parse(source).ok().and_then(|tree| {
        classify(&tree, sibling)
            .into_iter()
            .find(|(name, ..)| name == key)
    });
    match found {
        Some((_, kind, tokens)) => format!("({}, {})", py_str(kind), py_str_list(&tokens)),
        None => "None".to_string(),
    }
}

/// The f-string derivations: a citation an f-string formats is read whole.
fn formatted_cases() -> Result<(), String> {
    let formatted = "PATH = 'crates/x.rs'\nTABLE = {'k': 'reads ' f'`{PATH}` -- and then ' 'cites \
                     `after`'}\ndef main():\n    return TABLE\n";
    let got = tokens_repr(formatted, "TABLE", &no_sibling);
    if got != "('REASON', ['crates/x.rs', 'after'])" {
        return Err(format!(
            "an f-string citation of a module constant was read as {got}"
        ));
    }
    let sib = |module: &str, name: &str| {
        (module == "sib" && name == "P").then(|| "crates/y.rs".to_string())
    };
    for imported in [
        "import sib\nV = f'`{sib.P}`'\n",
        "from sib import P\nV = f'`{P}`'\n",
    ] {
        let source = format!("{imported}def main():\n    return V\n");
        let got = tokens_repr(&source, "V", &sib);
        if got != "('REASON', ['crates/y.rs'])" {
            return Err(format!(
                "a sibling's constant in an f-string was read as {got}"
            ));
        }
    }
    let unread = "T = {'k': f'`{make()}` and `{sib.P!r}`'}\ndef main():\n    return T\n";
    let got = tokens_repr(unread, "T", &no_sibling);
    if got != "('REASON', ['<unread value>', '<unread sib.P>'])" {
        return Err(format!("an unread f-string value was read as {got}"));
    }
    Ok(())
}

/// The resolver's derivations over `corpus`: the real tree, or a fixture that holds what the
/// real one is asked for.
fn corpus_cases(corpus: &Corpus, root: Option<&Path>) -> Result<(), String> {
    let claims = Claims::new(corpus, root)?;
    let none = BTreeSet::new();
    let resolve = |token: &str| claims.resolve(token, &none);
    if resolve("ZzQqInventedTokenXx").is_some() {
        return Err("an invented token resolved; the corpus answers anything".to_string());
    }
    if resolve("crates/wz-capture/src/agg.rs") != Some("tracked path") {
        return Err("a real tracked path did not resolve as one".to_string());
    }
    let sibling = BTreeSet::from(["a sibling".to_string()]);
    if claims.resolve("a sibling", &sibling) != Some("sibling row") {
        return Err("a sibling row key did not resolve as one".to_string());
    }
    if resolve("deploy/*.nosuchext").is_some() {
        return Err("a glob matching nothing resolved".to_string());
    }
    if resolve("<unread sib.P>").is_some() {
        return Err("the placeholder of an unread f-string value resolved".to_string());
    }
    if resolve("platform-*") != Some("inventory ids") {
        return Err("a glob over real inventory ids did not resolve as one".to_string());
    }
    if resolve("zzqq-nosuch-*").is_some() {
        return Err(
            "an inventory glob matching NOTHING resolved; the arm passes anything".to_string(),
        );
    }
    for other in [
        "#[must_use] Discarded",
        "*lost +=",
        r"((?:z|ze|zc|zp)_[A-Za-z0-9_]*\*?)",
    ] {
        if INVENTORY_GLOB.match_(other).is_some() {
            return Err(format!(
                "{} was claimed by the inventory-glob shape",
                py_str(other)
            ));
        }
    }
    if resolve("routing-client") != Some("inventory ids") {
        return Err("a bare id the store declares did not resolve as one".to_string());
    }
    if resolve("zzqq-nosuch-atom").is_some() {
        return Err(
            "a bare id the store does NOT declare resolved; the arm passes anything".to_string(),
        );
    }
    if resolve("quic-datagram") != Some("crates source") {
        return Err("a bare-id-SHAPED non-atom stopped reaching the crates-source arm".to_string());
    }
    for real in [
        "QoSType::{D_FLAG, F_FLAG}",
        "#[must_use] Discarded",
        "OpenSyn { user, hmac }",
        ".transmute()",
    ] {
        if resolve(real) != Some("one crates file") {
            return Err(format!(
                "the real expression {} did not resolve",
                py_str(real)
            ));
        }
    }
    for invented in [
        "QoSType::{D_FLAG, ZZ_NOPE}",
        ".zzqqmute()",
        "ZzQqInvented { user }",
    ] {
        if resolve(invented).is_some() {
            return Err(format!(
                "the invented expression {} resolved",
                py_str(invented)
            ));
        }
    }
    if resolve("n.x()").is_some() {
        return Err("an expression of single-letter identifiers resolved".to_string());
    }
    for outside in [
        "network/request.rs",
        "zenoh-transport",
        concat!("unicast/establishment/ext/shm", ".rs"),
        "west build",
    ] {
        if expression_shaped(outside) {
            return Err(format!(
                "{} was claimed by the expression shape",
                py_str(outside)
            ));
        }
    }
    if resolve("zenoh:network/request.rs") != Some("declared upstream") {
        return Err("a citation declaring a cloned repository was not accepted".to_string());
    }
    if resolve("zenohh:x").is_some() {
        return Err("a citation declaring an UNKNOWN repository was accepted".to_string());
    }
    for rust in ["link::decapsulate", "QoSType::{D_FLAG, F_FLAG}"] {
        if UPSTREAM_CITATION.match_(rust).is_some() {
            return Err(format!(
                "{} was claimed by the declaration shape",
                py_str(rust)
            ));
        }
    }
    let provision = Corpus::in_memory([(
        "scripts/provision.sh",
        "git clone --depth 1 --branch \"$V\" \\\n    \
         https://github.com/example-org/example-repo \"$DEST\"\n",
    )]);
    if !upstream_names(&provision, &["scripts/provision.sh"]).contains("example-repo") {
        return Err("a clone whose URL sits on the continuation line was missed".to_string());
    }
    if claims.upstreams.is_empty() || !claims.upstreams.contains("zenoh") {
        let names: Vec<&String> = claims.upstreams.iter().collect();
        return Err(format!(
            "the tree's own upstream set is wrong: {}",
            py_str_list(&names)
        ));
    }
    Ok(())
}

fn selftest_over(corpus: Result<&Corpus, String>, root: Option<&Path>) -> Report {
    let result = classifier_cases().and_then(|()| corpus_cases(corpus?, root));
    let mut report = Report::default();
    match result {
        Ok(()) => report.out("gate-reason-claims: selftest OK (34 derivations driven)"),
        Err(message) => {
            report.err(format!("gate-reason-claims: SELFTEST FAIL -- {message}"));
            report.code = 1;
        }
    }
    report
}

const CLI: Cli = Cli::new(&[Arg::flag(&["--selftest"], "selftest").help("drive each derivation")])
    .description("every backticked token in a gate's own tables must exist");

impl Gate for GateReasonClaims {
    fn python(&self) -> &'static str {
        "scripts/lib/gate_reason_claims.py"
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        let fatal =
            |message: String| Report::refused(format!("gate-reason-claims: FAIL -- {message}"));
        match cx.corpus() {
            Ok(corpus) => run(corpus, Some(cx.root())).unwrap_or_else(fatal),
            Err(e) => fatal(e.to_string()),
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        selftest_over(cx.corpus().map_err(|e| e.to_string()), Some(cx.root()))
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
    use super::{
        classes, classifier_cases, corpus_cases, pin_file_sources, run, selftest_over,
        sibling_keys, upstream_names, Claims, GateReasonClaims, STORE,
    };
    use crate::gate::{Context, Gate};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use wz_corpus::{pyparse, Corpus};

    /// A tree that holds what the selftest asks of the real one.
    fn tree() -> Corpus {
        Corpus::in_memory([
            (
                STORE,
                r#"{"inventory_entries": {"platform-linux": {}, "routing-client": {}}}"#,
            ),
            (
                ".gitmodules",
                "[submodule \"z\"]\n\turl = https://github.com/eclipse-zenoh/zenoh.git\n",
            ),
            ("crates/wz-capture/src/agg.rs", "pub fn agg() {}\n"),
            ("deploy/a.yaml", "x: 1\n"),
            (
                "crates/a/src/lib.rs",
                "// quic-datagram is a feature\nconst F: &str = \"quic-datagram\";\n\
                 pub fn f(q: QoSType) -> u8 { q.0 & (QoSType::D_FLAG | QoSType::F_FLAG) }\n\
                 #[must_use] pub struct Discarded;\npub struct OpenSyn { user: u8, hmac: u8 }\n\
                 /// wz never calls `.transmute()`.\npub fn n() {}\n",
            ),
            ("crates/b/src/lib.rs", "pub fn g(n: u8) { n.x(); }\n"),
        ])
    }

    #[test]
    fn gate_reason_claims_classifies_regex_fixture_and_reason_tables() {
        assert_eq!(classifier_cases(), Ok(()));
    }

    #[test]
    fn gate_reason_claims_resolves_and_refuses_as_its_selftest_asks() {
        assert_eq!(corpus_cases(&tree(), None), Ok(()));
    }

    #[test]
    fn gate_reason_claims_selftest_prints_its_ok_line() {
        let corpus = tree();
        let report = selftest_over(Ok(&corpus), None);
        assert_eq!(
            (report.code, report.stdout.as_str(), report.stderr.as_str()),
            (
                0,
                "gate-reason-claims: selftest OK (34 derivations driven)\n",
                ""
            )
        );
    }

    #[test]
    fn gate_reason_claims_refuses_a_tree_without_its_store() {
        let corpus = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let error = Claims::new(&corpus, None).err().unwrap();
        assert!(error.starts_with(
            "the inventory oracle docs/.atomic/workspace.atomic.json could not be read ("
        ));
    }

    #[test]
    fn gate_reason_claims_reads_a_pin_file_and_a_continued_clone() {
        let pin = "# pin\nZC_VERSION=1.10.2\nZC_SOURCE_URL=https://github.com/eclipse-zenoh/\
                   zenoh-c/archive/refs/tags/@VERSION@.tar.gz\n";
        assert_eq!(
            pin_file_sources(pin),
            [(
                "https://github.com/eclipse-zenoh/zenoh-c".to_string(),
                "1.10.2".to_string()
            )]
        );
        let corpus = Corpus::in_memory([
            ("scripts/zc.pin", pin),
            (
                "scripts/b.sh",
                "git clone \\\n  git@github.com:o/r.git/ x\n",
            ),
            ("other/c.sh", "git clone https://github.com/o/ignored\n"),
        ]);
        let paths: Vec<&str> = corpus.entries().keys().map(String::as_str).collect();
        assert_eq!(
            upstream_names(&corpus, &paths),
            BTreeSet::from(["zenoh-c".to_string(), "r".to_string()])
        );
    }

    #[test]
    fn gate_reason_claims_collects_sibling_keys_of_uppercase_tables_only() {
        let tree =
            pyparse::parse("A = {'k': 1, 'j': ['m']}\nlow = {'no': 1}\nB = ('t',)\n").unwrap();
        let want: BTreeSet<String> = ["j", "k", "m", "t"].iter().map(|s| s.to_string()).collect();
        assert_eq!(sibling_keys(&tree), want);
        assert!(classes("low = 'a `x`'\n").is_empty());
    }

    #[test]
    fn gate_reason_claims_checks_the_budget_and_the_declared_pin() {
        let store = r#"{"inventory_entries": [{"id": "platform-a"}]}"#;
        let gate = "REASONS = {'a': 'see `real_name` and `zenoh:a/b.rs`', 'b': \
                    '`zz_missing_name`'}\ndef main():\n    return REASONS\n";
        let files = |gate: &str| {
            Corpus::in_memory([
                (STORE, store.to_string()),
                (
                    ".gitmodules",
                    "url = https://github.com/o/zenoh\n".to_string(),
                ),
                ("crates/a/src/lib.rs", "pub fn real_name() {}\n".to_string()),
                ("scripts/lib/x_gate.py", gate.to_string()),
            ])
        };
        let report = run(&files(gate), None).unwrap();
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "gate-reason-claims: 1 table(s) carrying 3 backticked token(s) -- 3 REASON, 0 \
             FIXTURE, 0 REGEX; corpus is 1 crates file(s), scripts/** deliberately absent\n"
        );
        assert_eq!(
            report.stderr,
            "gate-reason-claims: FAIL\n  - 1 citation(s) declare an upstream, pinned at 3 -- \
             this change REMOVED one (['zenoh:a/b.rs']). The name is checked against the \
             repositories this tree clones and the REMAINDER is checked by nothing, so a \
             declaration moves this number rather than buying silence: move the pin and say \
             which citation it is.\n  - x_gate.py: 1 unresolved citation(s), budget 0 -- \
             ['zz_missing_name']. A count above budget is a citation this change ADDED: fix the \
             citation, never the budget.\n"
        );
        let pinned = "REASONS = {'a': '`zenoh:a` `zenoh:b` `zenoh:c` `real_name`'}\n\
                      def main():\n    return REASONS\n";
        let report = run(&files(pinned), None).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.ends_with(
            "  budget: 0 citation(s) resolve nowhere, across 0 file(s), exactly as pinned\n  \
             declared upstream: 3 citation(s) name a repository this tree clones (1 known), \
             exactly as pinned; what follows the colon is checked by nothing and says so\n"
        ));
    }

    #[test]
    fn gate_reason_claims_reads_an_f_string_citation_through_the_sibling_it_imports() {
        let store = r#"{"inventory_entries": [{"id": "platform-a"}]}"#;
        let gate = "import paths\nREASONS = {'a': 'fed by ' f'`{paths.READER}` -- and ' \
                    '`zenoh:a` `zenoh:b` `zenoh:c`'}\ndef main():\n    return REASONS\n";
        let files = |reader: &str| {
            Corpus::in_memory([
                (STORE, store.to_string()),
                (
                    ".gitmodules",
                    "url = https://github.com/o/zenoh\n".to_string(),
                ),
                ("crates/a/src/lib.rs", "pub fn real_name() {}\n".to_string()),
                ("scripts/lib/paths.py", format!("READER = '{reader}'\n")),
                ("scripts/lib/x_gate.py", gate.to_string()),
            ])
        };
        let report = run(&files("crates/a/src/lib.rs"), None).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        let report = run(&files("crates/a/src/gone.rs"), None).unwrap();
        assert_eq!(report.code, 1);
        assert!(
            report.stderr.contains(
                "x_gate.py: 1 unresolved citation(s), budget 0 -- ['crates/a/src/gone.rs']"
            ),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn gate_reason_claims_mirrors_its_argparse() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = |args: &[&str]| args.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let help = GateReasonClaims.main(&cx, &argv(&["--he"]));
        assert_eq!(help.code, 0);
        assert!(help
            .stdout
            .starts_with("usage: gate_reason_claims.py [-h] [--selftest]\n\n"));
        let bad = GateReasonClaims.main(&cx, &argv(&["--check"]));
        assert_eq!(bad.code, 2);
        assert_eq!(
            bad.stderr,
            "usage: gate_reason_claims.py [-h] [--selftest]\ngate_reason_claims.py: error: \
             unrecognized arguments: --check\n"
        );
        assert!(GateReasonClaims.check_args().is_empty());
    }
}
