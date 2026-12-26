// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `gate-reason-claims`: what a gate writes in backticks inside its own tables must exist.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! gate_reason_claims`, in place of its script. The script stays for the modules that import it
//! (`upstream_release_distance`), until they are ported.
//!
//! The port of `scripts/lib/gate_reason_claims.py`, whose docstring states the three classes
//! (REGEX, FIXTURE, REASON), the arms a REASON token resolves by, the per-file budget and the
//! pinned count of declared upstream citations. The scripts are read as Python syntax
//! (`wz_corpus::pyparse`), the ports' tables by the grammar (`wz_corpus::Tables`), the Rust
//! corpus through the one corpus of the process.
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
//! 6. The population is every gate's own tables, and a gate is a script under `scripts/lib` or
//!    its Rust port under `tools/wz-verify/wz-verify/src/gates`; the script reads the scripts
//!    only. A port's tables are its top-level `const` and `static` items whose name is
//!    UPPERCASE, and their strings are the string literals of the value, a `concat!` of literals
//!    one string; an item inside an inline module is code, as a Python function's local is. A
//!    port's command line (type `Cli`) and its docstring (type `Docstring`) are no tables, as
//!    the script's parser, built inside a function, and its docstring were not. A port the
//!    grammar cannot read is skipped, as a script the parser cannot read is.
//!    The rule of a gate whose rule has a crate of its own ([`ROUND`]) is read there as a port is.
//! 7. A port's table is a REGEX when its value makes a pattern call (`Re::new`, `Regex::new`,
//!    `RegexBuilder::new`, `RegexSet::new`), or a pattern argument names it, composes it
//!    (`format!`, a captured `{NAME}`, `+`, `join`, `concat`) or iterates over it (a `for`, or
//!    a closure handed to a method of it); a function of the port that hands one of its
//!    parameters on to a pattern position is a pattern position too, in the port that imports it
//!    from another file of these crates as in its own. The script knows `re`'s own
//!    functions only: a Python gate calls them directly, where a port wraps `Re::new` in helpers.
//! 8. A port's table is a FIXTURE when it exists only in a test build, or when every reader of it
//!    is test code or reached from a unit named `selftest`, and none is reached from the port's
//!    other entry points (the units nothing in the file calls, a `selftest` never entered). The
//!    script asks only that every reader be in the selftest's closure; a port's selftest and its
//!    check share the gate's own functions, and a table the check reads is a claim it makes.
//! 9. A port's sibling keys are the strings that are elements of an array or a tuple of its
//!    tables, or the value of a field of a struct row (the row's name among them, where the
//!    script keyed the row by it); the script reads a dict's keys and the members of a set, a
//!    list or a tuple.
//! 10. An anchored citation of this tree, `path` @ `needle` with a path that is not upstream's,
//!     is one claim: the needle must occur in that tracked file, read outside the anchored
//!     citations the file carries itself, and the file must not be the one whose table cites it,
//!     whose own text would answer it. The script resolves the two halves apart, the needle by the
//!     crates arms, so a command, a flag or a line of another tracked file was checked by nothing.
//! 11. The script reads a table from a plain assignment (`ast.Assign`) only, never from an
//!     annotated one (`ast.AnnAssign`), so a script's typed table is not graded there, and the
//!     scripts' population stays the script's here. Every table of a port is typed, and every one
//!     is graded: which is why the ports' tables held citations no run had graded before.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::ast::{BinOpKind, Ctx, Id, Tree, C, K};
use wz_corpus::item_tables::{self as rust, Tables};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shapes::UseDecl;
use wz_corpus::{py, pyparse, Corpus, Literals, SourceFile};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::upstream_citation_anchor_gate::resolved_spans;
use crate::text::{fnmatch, py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

const GATES: &str = "scripts/lib";
/// Where the Rust ports of the gates live: a gate is a script under [`GATES`] or a port here.
const PORTS: &str = "tools/wz-verify/wz-verify/src/gates";
/// Where the rules of the gates a round's prose is held to live, whose ports ask them.
const ROUND: &str = "tools/wz-verify/wz-round-prose/src";
/// The crates the gates are made of, each in a directory of its own.
const CRATES: &str = "tools/wz-verify";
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

/// How many citations declare an upstream, pinned. 3 -> 2: `dissect_name_census`'s row for a
/// Request's target no longer cites `zenoh:network/request.rs`; the codec names that field now.
const DECLARED_UPSTREAM: usize = 2;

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
/// An anchored citation: a path, then `@`, then the needle that path holds.
static ANCHORED: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"`([^`\s]*/[^`\s]*)`\s*@\s*`([^`\n]{1,200})`", pyre::NONE));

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

/// What a claim may be answered by, and nothing else: the crates arms read `crates/**`, so
/// `scripts/**` answers none of them by construction; an anchored citation is answered by the one
/// tracked file it names.
pub struct Claims<'c> {
    corpus: &'c Corpus,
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
            corpus,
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

    /// Whether `needle` occurs in the tracked file at `path`, outside the anchored citations that
    /// file carries, and `path` is not `from`, the file whose table cites it.
    fn anchored(&self, path: &str, needle: &str, from: &str) -> bool {
        if path == from || !self.paths.contains(path) {
            return false;
        }
        let Ok(Some(text)) = self.corpus.text(path) else {
            return false;
        };
        ANCHORED.sub(text, |_| String::new()).contains(needle)
    }

    /// Where `token`, met in a table of the gate at `from`, resolves, or none: an anchored needle
    /// by its file alone, any other token by the arms of [`Claims::resolve`].
    pub fn resolve_in(
        &self,
        token: &Token,
        from: &str,
        siblings: &BTreeSet<String>,
    ) -> Option<&'static str> {
        match &token.within {
            Some(path) => self
                .anchored(path, &token.text, from)
                .then_some("anchored in the tree"),
            None => self.resolve(&token.text, siblings),
        }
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

/// A backticked token, and the tracked file it is the needle of when it ends an anchored
/// citation of this tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub within: Option<String>,
}

impl Token {
    /// A token no citation anchors.
    pub fn bare(text: &str) -> Token {
        Token {
            text: text.to_string(),
            within: None,
        }
    }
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
/// halves of it: the path is not a file of this tree and the needle is upstream's text. The
/// needle of any other anchored citation is read in the file its path names.
fn claimed_tokens(text: &str) -> Vec<Token> {
    let spans = resolved_spans(text);
    let outside = |start: usize, end: usize| !spans.iter().any(|&(a, b)| a <= start && end <= b);
    let anchors: Vec<(usize, String)> = ANCHORED
        .finditer(text)
        .iter()
        .filter(|m| outside(m.start(), m.end()))
        .map(|m| (m.end(), m.g(1).to_string()))
        .collect();
    BACKTICKED
        .finditer(text)
        .iter()
        .filter(|m| outside(m.start() + 1, m.end() - 1))
        .map(|m| Token {
            text: m.g(1).to_string(),
            within: anchors
                .iter()
                .find(|(end, _)| *end == m.end())
                .map(|(_, path)| path.clone()),
        })
        .collect()
}

/// One table that carries backticked tokens: its name, its class and the tokens.
pub type Table = (String, &'static str, Vec<Token>);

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
        let tokens: Vec<Token> = string_texts(tree, assign_value(tree, *node), sibling)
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

// The ports' tables: the same three classes, derived from what the grammar says of a Rust file.

/// The calls whose first argument is a pattern: the regex constructors, as a read names them.
const PATTERN_CALLS: [&str; 4] = [
    "Re::new",
    "Regex::new",
    "RegexBuilder::new",
    "RegexSet::new",
];

/// Call positions, each a callee as a read names it and the index of one of its arguments.
type Positions = BTreeSet<(String, usize)>;

/// Every call position of `file` that takes a pattern: the constructors' first argument, those
/// its imports bring (`imported`), and each parameter of a unit of the file that hands that
/// parameter on to a pattern position.
fn pattern_positions(file: &Tables, imported: Positions) -> Positions {
    let mut positions = imported;
    positions.extend(PATTERN_CALLS.iter().map(|c| (c.to_string(), 0)));
    loop {
        let mut grew = false;
        for unit in &file.units {
            for call in &unit.code.calls {
                for (index, arg) in call.args.iter().enumerate() {
                    if !positions.contains(&(call.callee.clone(), index)) {
                        continue;
                    }
                    let Some(name) = &arg.name else {
                        continue;
                    };
                    if let Some(param) = unit.params.iter().position(|p| p.as_ref() == Some(name)) {
                        grew |= positions.insert((unit.key.clone(), param));
                    }
                }
            }
        }
        if !grew {
            return positions;
        }
    }
}

/// The file of [`CRATES`] that `path`, a `use` of the file at `from`, names or takes a name of, with
/// the segments that are past it.
fn opened<'u>(corpus: &Corpus, from: &str, path: &'u [String]) -> Option<(String, &'u [String])> {
    let (first, rest) = path.split_first()?;
    let dir = if first == "crate" {
        let inside = from.strip_prefix(CRATES)?.strip_prefix('/')?;
        inside.split_once("/src/")?.0.to_string()
    } else {
        first.replace('_', "-")
    };
    (0..=rest.len()).rev().find_map(|n| {
        let module = if n == 0 {
            "lib".to_string()
        } else {
            rest[..n].join("/")
        };
        let file = format!("{CRATES}/{dir}/src/{module}.rs");
        corpus.file(&file).is_some().then(|| (file, &rest[n..]))
    })
}

/// The pattern positions of the file at `from` that its imports bring, each named as that file
/// calls it; `known` holds those of each file.
fn imported_positions(
    corpus: &Corpus,
    from: &str,
    uses: &[UseDecl],
    known: &HashMap<&str, Positions>,
) -> Positions {
    let mut out = Positions::new();
    for used in uses.iter().filter(|u| u.inline.is_empty() && !u.in_fn) {
        let Some((file, rest)) = opened(corpus, from, &used.path) else {
            continue;
        };
        let Some(there) = known.get(file.as_str()) else {
            continue;
        };
        out.extend(there.iter().filter_map(|(callee, index)| {
            let name = match (rest, &used.bind) {
                ([], None) => callee.clone(),
                ([], Some(_)) if callee.contains("::") => callee.clone(),
                ([], Some(module)) => format!("{module}::{callee}"),
                ([item], Some(bind)) if callee == item => bind.clone(),
                ([item], Some(bind)) => {
                    let method = callee.strip_prefix(item.as_str())?.strip_prefix("::")?;
                    format!("{bind}::{method}")
                }
                _ => return None,
            };
            Some((name, *index))
        }));
    }
    out
}

/// The pattern positions of each Rust file of [`CRATES`], through the imports between them, to a
/// fixed point.
fn crate_positions(corpus: &Corpus) -> HashMap<&str, Positions> {
    let files: Vec<&SourceFile> = corpus.files_in(&[format!("{CRATES}/**/*.rs")]).collect();
    let read = corpus.par_map(&files, |f| Some((f.tables().ok()?, f.shapes().ok()?)));
    let mut known: HashMap<&str, Positions> = HashMap::new();
    loop {
        let mut grew = false;
        for (file, read) in files.iter().zip(&read) {
            let Some((tables, shapes)) = read else {
                continue;
            };
            let imported = imported_positions(corpus, file.path(), &shapes.uses, &known);
            let positions = pattern_positions(tables, imported);
            if known.get(file.path()) != Some(&positions) {
                known.insert(file.path(), positions);
                grew = true;
            }
        }
        if !grew {
            return known;
        }
    }
}

/// The code of every table and unit of a file.
fn codes(file: &Tables) -> impl Iterator<Item = &rust::Code> {
    file.tables
        .iter()
        .map(|t| &t.code)
        .chain(file.units.iter().map(|u| &u.code))
}

/// Every table of a port that is a regular expression, by dataflow: one whose value makes a
/// pattern call, one a pattern argument names, composes or iterates over, and every fragment
/// composed into one of those.
fn rust_regex_tables(
    file: &Tables,
    pool: &HashSet<String>,
    positions: &Positions,
) -> BTreeSet<String> {
    let is_pattern =
        |call: &rust::Call, index: usize| positions.contains(&(call.callee.clone(), index));
    let mut binds: HashMap<&str, BTreeSet<String>> = HashMap::new();
    for code in codes(file) {
        for (name, iterated) in &code.binds {
            binds
                .entry(name.as_str())
                .or_default()
                .extend(iterated.iter().filter(|n| pool.contains(*n)).cloned());
        }
    }
    let mut seeds: BTreeSet<String> = BTreeSet::new();
    for table in &file.tables {
        let builds = table
            .code
            .calls
            .iter()
            .any(|call| (0..call.args.len()).any(|index| is_pattern(call, index)));
        if builds && pool.contains(&table.name) {
            seeds.insert(table.name.clone());
        }
    }
    for code in codes(file) {
        for call in &code.calls {
            for (index, arg) in call.args.iter().enumerate() {
                if !is_pattern(call, index) {
                    continue;
                }
                if let Some(name) = arg.name.as_ref().filter(|n| pool.contains(*n)) {
                    seeds.insert(name.clone());
                }
                seeds.extend(arg.composed.iter().filter(|n| pool.contains(*n)).cloned());
                for read in &arg.reads {
                    if let Some(bound) = binds.get(read.as_str()) {
                        seeds.extend(bound.iter().cloned());
                    }
                }
            }
        }
    }
    let lookup: HashMap<&str, &rust::Table> =
        file.tables.iter().map(|t| (t.name.as_str(), t)).collect();
    let mut out = seeds.clone();
    let mut stack: Vec<String> = seeds.into_iter().collect();
    while let Some(name) = stack.pop() {
        let Some(table) = lookup.get(name.as_str()) else {
            continue;
        };
        for fragment in table.code.composed.iter().filter(|n| pool.contains(*n)) {
            if out.insert(fragment.clone()) {
                stack.push(fragment.clone());
            }
        }
    }
    out
}

/// The last segment of a unit's key: its own name.
fn unit_name(key: &str) -> &str {
    key.rsplit("::").next().unwrap_or(key)
}

/// Which units of a port are a selftest's or a test's, and which the gate's other entry points
/// reach.
struct Sides {
    /// Reached from a test-only unit or from a unit named `selftest`.
    fixture: BTreeSet<String>,
    /// Reached from a unit nothing in the file calls (a trait method, `main`, a public
    /// function), never through a unit named `selftest`.
    production: BTreeSet<String>,
}

/// The units `seeds` reach through the names they read, entering only those `enter` takes.
fn reach<'f>(
    units: &HashMap<&'f str, &'f rust::Unit>,
    seeds: Vec<&'f str>,
    enter: &dyn Fn(&rust::Unit) -> bool,
) -> BTreeSet<String> {
    let mut seen: BTreeSet<String> = seeds.iter().map(|s| s.to_string()).collect();
    let mut stack = seeds;
    while let Some(key) = stack.pop() {
        let Some(unit) = units.get(key) else {
            continue;
        };
        for read in &unit.code.reads {
            let Some((&callee, next)) = units.get_key_value(read.as_str()) else {
                continue;
            };
            if enter(next) && seen.insert(callee.to_string()) {
                stack.push(callee);
            }
        }
    }
    seen
}

impl Sides {
    fn new(file: &Tables) -> Sides {
        let units: HashMap<&str, &rust::Unit> =
            file.units.iter().map(|u| (u.key.as_str(), u)).collect();
        let fixture_seeds = file
            .units
            .iter()
            .filter(|u| u.test_only || unit_name(&u.key) == "selftest")
            .map(|u| u.key.as_str())
            .collect();
        let fixture = reach(&units, fixture_seeds, &|_| true);
        let called: HashSet<&str> = file
            .units
            .iter()
            .flat_map(|u| u.code.reads.iter().filter(move |r| **r != u.key))
            .map(String::as_str)
            .collect();
        let production_unit = |u: &rust::Unit| !u.test_only && unit_name(&u.key) != "selftest";
        let roots = file
            .units
            .iter()
            .filter(|u| production_unit(u) && !called.contains(u.key.as_str()))
            .map(|u| u.key.as_str())
            .collect();
        let production = reach(&units, roots, &production_unit);
        Sides {
            fixture,
            production,
        }
    }

    /// Whether every reader of `name` is a selftest's or a test's and none is the gate's own
    /// check; the readers are followed through the tables that compose `name`.
    fn only_fixtures_read(&self, file: &Tables, name: &str) -> bool {
        let mut readers: BTreeSet<&str> = BTreeSet::new();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut tables = vec![name];
        while let Some(table) = tables.pop() {
            if !seen.insert(table) {
                continue;
            }
            for unit in &file.units {
                if unit.code.reads.contains(table) {
                    readers.insert(unit.key.as_str());
                }
            }
            for other in &file.tables {
                if other.name != table && other.code.reads.contains(table) {
                    if other.test_only {
                        readers.insert(TEST_READER);
                    } else {
                        tables.push(other.name.as_str());
                    }
                }
            }
        }
        !readers.is_empty()
            && readers.iter().all(|r| {
                *r == TEST_READER || (self.fixture.contains(*r) && !self.production.contains(*r))
            })
    }
}

/// The reader a test-only table stands for.
const TEST_READER: &str = "<test>";

/// The declared types of a port's command line and of its docstring. In the script the one was
/// a parser built inside a function and the other the module's docstring, and neither was a
/// table; a port declares them as constants, and these types say so.
const NOT_TABLES: [&str; 2] = ["Cli", "Docstring"];

/// Whether a top-level item of a port is one of its tables: UPPERCASE, and not its command line
/// or its docstring.
fn is_table(item: &rust::Table) -> bool {
    is_upper(&item.name)
        && !item
            .type_name
            .as_deref()
            .is_some_and(|ty| NOT_TABLES.contains(&ty))
}

/// Every string that is a member of an array, a tuple or a struct row of some table of a port.
pub fn rust_sibling_keys(file: &Tables) -> BTreeSet<String> {
    file.tables
        .iter()
        .filter(|t| is_table(t))
        .flat_map(|t| t.code.members.iter().cloned())
        .collect()
}

/// The tables of a port that carry backticked tokens, in the order of the file; `positions` are
/// its pattern positions.
fn classify_rust(file: &Tables, positions: &Positions) -> Vec<Table> {
    let pool: HashSet<String> = file
        .tables
        .iter()
        .filter(|t| is_table(t))
        .map(|t| t.name.clone())
        .collect();
    let regexy = rust_regex_tables(file, &pool, positions);
    let sides = Sides::new(file);
    let mut out = Vec::new();
    for table in file.tables.iter().filter(|t| pool.contains(&t.name)) {
        let tokens: Vec<Token> = table
            .code
            .strings
            .iter()
            .map(String::as_str)
            .flat_map(claimed_tokens)
            .collect();
        if tokens.is_empty() {
            continue;
        }
        let class = if regexy.contains(&table.name) {
            "REGEX"
        } else if table.test_only || sides.only_fixtures_read(file, &table.name) {
            "FIXTURE"
        } else {
            "REASON"
        };
        out.push((table.name.clone(), class, tokens));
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

/// The tables of the gate at `path` and the sibling keys its claims may name, read by the reader
/// of its language: a script under [`GATES`] as Python, a port under [`PORTS`] and a rule under
/// [`ROUND`] by the grammar, whose pattern positions `positions` holds. None for any other file,
/// and for one its reader cannot read.
fn gate_tables(
    corpus: &Corpus,
    path: &str,
    sibling: Sibling<'_>,
    positions: &HashMap<&str, Positions>,
) -> Option<(BTreeSet<String>, Vec<Table>)> {
    let under = |dir: &str, ext: &str| {
        path.strip_prefix(dir)
            .is_some_and(|rest| rest.starts_with('/') && path.ends_with(ext))
    };
    if under(GATES, ".py") {
        let tree = pyparse::parse(corpus.text(path).ok()??).ok()?;
        Some((sibling_keys(&tree), classify(&tree, sibling)))
    } else if under(PORTS, ".rs") || under(ROUND, ".rs") {
        let file = corpus.file(path)?.tables().ok()?;
        let classified = classify_rust(file, positions.get(path)?);
        Some((rust_sibling_keys(file), classified))
    } else {
        None
    }
}

pub fn survey(corpus: &Corpus, claims: &Claims) -> Survey {
    let mut counts = BTreeMap::from([("REASON", 0), ("FIXTURE", 0), ("REGEX", 0)]);
    let mut unresolved: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut declared = Vec::new();
    let mut tables = 0;
    let sibling = |module: &str, name: &str| -> Option<String> {
        let Ok(Some(text)) = corpus.text(&format!("{GATES}/{module}.py")) else {
            return None;
        };
        let tree = pyparse::parse(text).ok()?;
        module_strings(&tree).remove(name)
    };
    let positions = crate_positions(corpus);
    for path in corpus.entries().keys() {
        let Some((siblings, classified)) = gate_tables(corpus, path, &sibling, &positions) else {
            continue;
        };
        for (_name, kind, tokens) in classified {
            tables += 1;
            *counts.entry(kind).or_default() += tokens.len();
            if kind != "REASON" {
                continue;
            }
            for token in tokens {
                match claims.resolve_in(&token, path, &siblings) {
                    None => unresolved
                        .entry(py::basename(path).to_string())
                        .or_default()
                        .push(token.text),
                    Some("declared upstream") => declared.push(token.text),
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
    if read != Some(("REASON", vec![Token::bare("something")])) {
        return Err(
            "the halves of an anchored upstream citation were read as tokens of this gate"
                .to_string(),
        );
    }
    let in_tree = claimed_tokens("built by `scripts/b.sh` @ `cd $DIR` and `x`");
    let needle = Token {
        text: "cd $DIR".to_string(),
        within: Some("scripts/b.sh".to_string()),
    };
    if in_tree != [Token::bare("scripts/b.sh"), needle, Token::bare("x")] {
        return Err(
            "the needle of an anchored citation of the tree was not read in its file".to_string(),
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

/// `classify_rust` over a file that imports nothing.
fn classify_alone(file: &Tables) -> Vec<Table> {
    classify_rust(file, &pattern_positions(file, Positions::new()))
}

/// `classify_alone` over `source`, by name; a fixture the grammar cannot read classes nothing.
fn rust_classes(source: &str) -> HashMap<String, &'static str> {
    match Tables::parse(source) {
        Ok(file) => classify_alone(&file)
            .into_iter()
            .map(|(name, kind, _)| (name, kind))
            .collect(),
        Err(_) => HashMap::new(),
    }
}

/// `rust_classes(source).get(key) == want`, or the failure `what` names with what it got.
fn expect_rust_class(source: &str, key: &str, want: &str, what: &str) -> Result<(), String> {
    let got = rust_classes(source);
    if got.get(key).copied() == Some(want) {
        Ok(())
    } else {
        Err(format!("{what} {}", class_repr(&got, key)))
    }
}

/// The port classifier's derivations, over fixtures of their own.
fn rust_classifier_cases() -> Result<(), String> {
    let reason = "const EXEMPT: [(&str, &str); 1] = [(\"k\", \"cites `something`\")];\n\
                  pub fn check() -> usize {\n    EXEMPT.len()\n}\n";
    expect_rust_class(
        reason,
        "EXEMPT",
        "REASON",
        "a port's table its check reads was classed",
    )?;
    let tested = "const CASES: [&str; 1] = [\"a `first` case\"];\n#[cfg(test)]\nmod tests {\n    \
                  #[test]\n    fn t() {\n        assert_eq!(super::CASES.len(), 1);\n    }\n}\n";
    expect_rust_class(
        tested,
        "CASES",
        "FIXTURE",
        "a port's table only its test module reads was classed",
    )?;
    let test_item = "#[cfg(test)]\nconst ROW: &str = \"a `row` only a test build has\";\n";
    expect_rust_class(
        test_item,
        "ROW",
        "FIXTURE",
        "a port's table that exists only in a test build was classed",
    )?;
    let selftest = "const SRC: &str = \"a `first` token\";\nstruct G;\nimpl G {\n    \
                    fn selftest(&self) -> usize {\n        cases()\n    }\n    \
                    fn check(&self) -> usize {\n        0\n    }\n    \
                    fn main(&self, s: bool) -> usize {\n        \
                    if s { self.selftest() } else { self.check() }\n    }\n}\n\
                    fn cases() -> usize {\n    SRC.len()\n}\n";
    expect_rust_class(
        selftest,
        "SRC",
        "FIXTURE",
        "a port's table only its selftest reaches was classed",
    )?;
    expect_rust_class(
        &selftest.replace("        0\n", "        cases()\n"),
        "SRC",
        "REASON",
        "a port's table its check reaches through the selftest's function was classed",
    )?;
    let direct = "static PAT: LazyLock<Re> = LazyLock::new(|| Re::new(r\"`([^`]+)`\", NONE));\n\
                  pub fn f(s: &str) -> bool {\n    PAT.is_match(s)\n}\n";
    expect_rust_class(
        direct,
        "PAT",
        "REGEX",
        "a port's table whose value is a pattern was classed",
    )?;
    let wrapped = "fn re(pattern: &str) -> Re {\n    Re::new(pattern, NONE)\n}\n\
                   const FRAG: &str = r\"`(z_[a-z]*)`\";\nstatic DECL: LazyLock<Re> = \
                   LazyLock::new(|| re(&format!(r\"{FRAG} is not declared\")));\n";
    expect_rust_class(
        wrapped,
        "FRAG",
        "REGEX",
        "a fragment a wrapped pattern call's format string captures was classed",
    )?;
    let iterated = "const PATTERNS: [&str; 2] = [r\"`a`\", r\"no `b`\"];\n\
                    pub fn compile() -> Vec<Re> {\n    \
                    PATTERNS.iter().map(|p| Re::new(p, NONE)).collect()\n}\n";
    expect_rust_class(
        iterated,
        "PATTERNS",
        "REGEX",
        "a port's table a closure compiles member by member was classed",
    )?;
    let subscripted = "const REASONS: [&str; 1] = [\"cites `something`\"];\n\
                       pub fn f() -> Re {\n    Re::new(REASONS[0], NONE)\n}\n";
    if rust_classes(subscripted).get("REASONS") == Some(&"REGEX") {
        return Err("a port's table a pattern SUBSCRIPTS was exempted as a regex".to_string());
    }
    let subject = "const SUBJ: &str = \"a `token` here\";\n\
                   pub fn f(re: &Re) -> bool {\n    re.is_match(SUBJ)\n}\n";
    expect_rust_class(
        subject,
        "SUBJ",
        "REASON",
        "a port's regex SUBJECT was classed",
    )?;
    let lower = "#[allow(non_upper_case_globals)]\nconst low: &str = \"a `lower` name\";\n\
                 pub fn f() -> &'static str {\n    low\n}\n";
    if rust_classes(lower).contains_key("low") {
        return Err("a port's item whose name is not UPPERCASE was read as a table".to_string());
    }
    let prose = "const DOC: Docstring = \"the `doc` of the gate\";\nconst CLI: Cli = \
                 Cli::new(&[Arg::flag(&[\"--x\"], \"x\").help(\"reads `x`\")]).description(DOC);\n\
                 pub fn f() -> Cli {\n    CLI\n}\n";
    if !rust_classes(prose).is_empty() {
        return Err("a port's docstring or command line was read as a table".to_string());
    }
    let documented = "/// The `documented` table.\nconst T: &str = \"plain\";\n\
                      pub fn f() -> &'static str {\n    T\n}\n";
    if !rust_classes(documented).is_empty() {
        return Err("a port's doc comment was read as its table's value".to_string());
    }
    // The fixture's path is split in this source so that the line is not itself a citation.
    let anchored = concat!(
        "const TABLE: &str = concat!(\"cites `zenoh/src/api/\", ",
        "\"session.rs` @ `fn x()` and `something`\");\n",
        "pub fn f() -> &'static str {\n    TABLE\n}\n"
    );
    let read = Tables::parse(anchored)
        .ok()
        .map(|file| classify_alone(&file));
    if read
        != Some(vec![(
            "TABLE".to_string(),
            "REASON",
            vec![Token::bare("something")],
        )])
    {
        return Err(
            "a port's concat! was not read as one string, or the halves of its anchored \
             upstream citation were read as tokens of this gate"
                .to_string(),
        );
    }
    let rows = "const ROWS: [(&str, &str); 1] = [(\"a key\", \"why `x`\")];\n";
    let keys = Tables::parse(rows)
        .map(|file| rust_sibling_keys(&file))
        .unwrap_or_default();
    if !keys.contains("a key") {
        return Err("a port's row key was not a sibling key".to_string());
    }
    let named =
        "const BOTH: &[Row] = &[Row {\n    name: \"a named row\",\n    reason: \"why\",\n}];\n";
    let keys = Tables::parse(named)
        .map(|file| rust_sibling_keys(&file))
        .unwrap_or_default();
    if !keys.contains("a named row") {
        return Err("a port's struct row's name was not a sibling key".to_string());
    }
    Ok(())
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
        Some((_, kind, tokens)) => {
            let texts: Vec<String> = tokens.into_iter().map(|token| token.text).collect();
            format!("({}, {})", py_str(kind), py_str_list(&texts))
        }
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
    let anchored = |path: &str, needle: &str, from: &str| {
        let token = Token {
            text: needle.to_string(),
            within: Some(path.to_string()),
        };
        claims.resolve_in(&token, from, &none)
    };
    if anchored(".gitmodules", "url = ", "scripts/lib/x.py") != Some("anchored in the tree") {
        return Err("a needle its tracked file holds did not resolve as anchored".to_string());
    }
    if anchored(".gitmodules", "zzqq-not-in-the-file", "scripts/lib/x.py").is_some() {
        return Err("a needle its file does not hold resolved as anchored".to_string());
    }
    if anchored("zzqq/nosuch.txt", "url = ", "scripts/lib/x.py").is_some() {
        return Err("a needle of a file the tree does not track resolved".to_string());
    }
    if anchored(".gitmodules", "url = ", ".gitmodules").is_some() {
        return Err(
            "a citation answered by the text of the file that makes it resolved".to_string(),
        );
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
    let result = classifier_cases()
        .and_then(|()| rust_classifier_cases())
        .and_then(|()| corpus_cases(corpus?, root));
    let mut report = Report::default();
    match result {
        Ok(()) => report.out("gate-reason-claims: selftest OK (55 derivations driven)"),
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
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/gate_reason_claims.py")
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
        classes, classifier_cases, classify_alone, corpus_cases, crate_positions, gate_tables,
        no_sibling, pin_file_sources, run, rust_classifier_cases, rust_sibling_keys, selftest_over,
        sibling_keys, survey, upstream_names, Claims, GateReasonClaims, Token, PORTS, ROUND, STORE,
    };
    use crate::gate::{Context, Gate};
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use wz_corpus::{pyparse, Corpus, Tables};

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "gate_reason_claims");
    }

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
                "gate-reason-claims: selftest OK (55 derivations driven)\n",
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
    fn gate_reason_claims_classifies_a_ports_tables_as_its_selftest_asks() {
        assert_eq!(rust_classifier_cases(), Ok(()));
    }

    #[test]
    fn gate_reason_claims_classes_a_ports_reason_fixture_and_regex_tables() {
        let file = Tables::parse(concat!(
            "const EXEMPT: [(&str, &str); 1] = [(\"k\", \"cites `something`\")];\n",
            "const CASES: [&str; 1] = [\"a `case` only a test reads\"];\n",
            "static PAT: LazyLock<Re> = LazyLock::new(|| Re::new(r\"`([^`]+)`\", NONE));\n",
            "#[allow(non_upper_case_globals)]\nconst low: &str = \"a `lower` name\";\n",
            "pub fn check(s: &str) -> bool {\n",
            "    PAT.is_match(s) && EXEMPT.len() == 1 && low.is_empty()\n}\n",
            "#[cfg(test)]\nmod tests {\n    const INNER: &str = \"`inner`\";\n",
            "    #[test]\n    fn t() {\n        assert_eq!(super::CASES.len(), INNER.len());\n",
            "    }\n}\n",
        ))
        .unwrap();
        assert_eq!(
            classify_alone(&file),
            [
                (
                    "EXEMPT".to_string(),
                    "REASON",
                    vec![Token::bare("something")]
                ),
                ("CASES".to_string(), "FIXTURE", vec![Token::bare("case")]),
                ("PAT".to_string(), "REGEX", vec![Token::bare("([^")]),
            ]
        );
        assert_eq!(
            rust_sibling_keys(&file),
            BTreeSet::from([
                "k".to_string(),
                "cites `something`".to_string(),
                "a `case` only a test reads".to_string(),
            ])
        );
    }

    /// Red when the pattern a port hands to another file's function is read as prose: by a glob, by
    /// a name, by an `as` name, by the module's own, through a file that passes the import on, or
    /// from a gate beside it. A function of the same file that takes no pattern makes none.
    #[test]
    fn gate_reason_claims_follows_a_pattern_into_the_file_a_port_imports_it_from() {
        let forms = concat!(
            "pub struct Form(Re);\nimpl Form {\n    pub fn new(needs: &str, pattern: &str) -> Form {\n",
            "        note(needs);\n        Form(Re::new(pattern, NONE))\n    }\n}\n",
            "pub fn re(pattern: &str) -> Re {\n    Re::new(pattern, NONE)\n}\n",
            "pub fn note(text: &str) {}\n",
            "pub static OWN: LazyLock<Form> = LazyLock::new(|| Form::new(\"\", r\"`(own)`\"));\n",
            "pub const WHY: &str = \"cites `something`\";\n",
        );
        let port = |uses: &str, value: &str| {
            format!(
                "{uses}\npub static PAT: LazyLock<Form> = LazyLock::new(|| {value});\n\
                 pub fn check() -> bool {{\n    PAT.found()\n}}\n"
            )
        };
        let pattern = "r\"`([^`]+)`\"";
        let ports = [
            (
                "glob",
                "pub use wz_round_prose::forms::*;",
                format!("Form::new(\"\", {pattern})"),
            ),
            (
                "named",
                "use wz_round_prose::forms::{note, Form};",
                format!("Form::new(\"\", {pattern})"),
            ),
            (
                "renamed",
                "use wz_round_prose::forms::Form as F;",
                format!("F::new(\"\", {pattern})"),
            ),
            (
                "function",
                "use wz_round_prose::forms::re as made;",
                format!("made({pattern})"),
            ),
            (
                "module",
                "use wz_round_prose::forms;",
                format!("forms::re({pattern})"),
            ),
            (
                "passed",
                "use crate::gates::glob::Form;",
                format!("Form::new(\"\", {pattern})"),
            ),
            (
                "noted",
                "use wz_round_prose::forms::note;",
                format!("note({pattern})"),
            ),
            (
                "unnamed",
                "use wz_round_prose::forms::note;",
                format!("Form::new(\"\", {pattern})"),
            ),
        ];
        let mut files: Vec<(String, String)> = ports
            .iter()
            .map(|(name, uses, value)| (format!("{PORTS}/{name}.rs"), port(uses, value)))
            .collect();
        files.push((format!("{ROUND}/forms.rs"), forms.to_string()));
        let corpus = Corpus::in_memory(files);
        let positions = crate_positions(&corpus);
        let class = |path: &str, table: &str| {
            let (_, classified) = gate_tables(&corpus, path, &no_sibling, &positions).unwrap();
            classified
                .into_iter()
                .find(|(name, ..)| name == table)
                .map(|(_, kind, _)| kind)
        };
        for (name, ..) in &ports {
            let want = if ["noted", "unnamed"].contains(name) {
                "REASON"
            } else {
                "REGEX"
            };
            assert_eq!(
                class(&format!("{PORTS}/{name}.rs"), "PAT"),
                Some(want),
                "{name}"
            );
        }
        let rule = format!("{ROUND}/forms.rs");
        assert_eq!(class(&rule, "OWN"), Some("REGEX"));
        assert_eq!(class(&rule, "WHY"), Some("REASON"));
    }

    #[test]
    fn gate_reason_claims_reads_a_struct_rows_name_as_a_sibling_key() {
        let port = concat!(
            "const BOTH: &[Row] = &[Row {\n    name: \"incremental read\",\n",
            "    reason: \"plain\",\n}];\n",
            "const ONLY: &[Row] = &[Row {\n    name: \"other\",\n",
            "    reason: \"rides `incremental read` in BOTH\",\n}];\n",
            "pub fn check() -> usize {\n    BOTH.len() + ONLY.len()\n}\n",
        );
        let corpus = Corpus::in_memory([
            (
                STORE.to_string(),
                r#"{"inventory_entries": [{"id": "platform-a"}]}"#.to_string(),
            ),
            (
                ".gitmodules".to_string(),
                "url = https://github.com/o/zenoh\n".to_string(),
            ),
            (
                "crates/a/src/lib.rs".to_string(),
                "pub fn f() {}\n".to_string(),
            ),
            (format!("{PORTS}/x_gate.rs"), port.to_string()),
        ]);
        let claims = Claims::new(&corpus, None).unwrap();
        let found = survey(&corpus, &claims);
        assert_eq!((found.tables, found.counts["REASON"]), (1, 1));
        assert!(found.unresolved.is_empty(), "{:?}", found.unresolved);
    }

    #[test]
    fn gate_reason_claims_reads_an_anchored_needle_in_its_file_and_only_there() {
        let port = r#"const REASONS: [(&str, &str); 5] = [
    ("a", "built by `scripts/b.sh` @ `cd $DIR`"),
    ("b", "`scripts/b.sh` @ `zz_crates_only`"),
    ("c", "`scripts/c.sh` @ `zz_cited_only`"),
    ("d", "`tools/wz-verify/wz-verify/src/gates/x_gate.rs` @ `REASONS`"),
    ("e", "`scripts/none.sh` @ `cd $DIR`"),
];
pub fn check() -> usize {
    REASONS.len()
}
"#;
        let corpus = Corpus::in_memory([
            (
                STORE.to_string(),
                r#"{"inventory_entries": [{"id": "platform-a"}]}"#.to_string(),
            ),
            (
                ".gitmodules".to_string(),
                "url = https://github.com/o/zenoh
"
                .to_string(),
            ),
            (
                "crates/a/src/lib.rs".to_string(),
                "pub fn zz_crates_only() {}
pub fn zz_cited_only() {}
"
                .to_string(),
            ),
            (
                "scripts/b.sh".to_string(),
                "cd $DIR
make
"
                .to_string(),
            ),
            (
                "scripts/c.sh".to_string(),
                "# see `scripts/c.sh` @ `zz_cited_only`
"
                .to_string(),
            ),
            (format!("{PORTS}/x_gate.rs"), port.to_string()),
        ]);
        let claims = Claims::new(&corpus, None).unwrap();
        let found = survey(&corpus, &claims);
        assert_eq!((found.tables, found.counts["REASON"]), (1, 10));
        assert_eq!(
            found.unresolved.get("x_gate.rs").map(Vec::as_slice),
            Some(
                [
                    "zz_crates_only",
                    "zz_cited_only",
                    "REASONS",
                    "scripts/none.sh",
                    "cd $DIR"
                ]
                .map(String::from)
                .as_slice()
            )
        );
    }

    #[test]
    fn gate_reason_claims_reads_the_ports_tables_beside_the_scripts() {
        let port = concat!(
            "const REASONS: [(&str, &str); 2] = [\n",
            "    (\"a\", \"see `real_name` and `zenoh:a/b.rs`\"),\n",
            "    (\"b\", \"`zz_missing_name`\"),\n];\n",
            "const CASES: [&str; 1] = [\"a `zz_case_only` case\"];\n",
            "pub fn check() -> usize {\n    REASONS.len()\n}\n",
            "#[cfg(test)]\nmod tests {\n    const CASE: &str = \"`zz_fixture_only`\";\n",
            "    #[test]\n    fn t() {\n        assert!(super::CASES.len() < CASE.len());\n",
            "    }\n}\n",
        );
        let corpus = Corpus::in_memory([
            (
                STORE.to_string(),
                r#"{"inventory_entries": [{"id": "platform-a"}]}"#.to_string(),
            ),
            (
                ".gitmodules".to_string(),
                "url = https://github.com/o/zenoh\n".to_string(),
            ),
            (
                "crates/a/src/lib.rs".to_string(),
                "pub fn real_name() {}\n".to_string(),
            ),
            (format!("{PORTS}/x_gate.rs"), port.to_string()),
            (format!("{PORTS}/broken.rs"), "fn broken( {\n".to_string()),
            ("tools/elsewhere/y_gate.rs".to_string(), port.to_string()),
        ]);
        let report = run(&corpus, None).unwrap();
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stdout,
            "gate-reason-claims: 2 table(s) carrying 4 backticked token(s) -- 3 REASON, 1 \
             FIXTURE, 0 REGEX; corpus is 1 crates file(s), scripts/** deliberately absent\n"
        );
        assert_eq!(
            report.stderr,
            "gate-reason-claims: FAIL\n  - 1 citation(s) declare an upstream, pinned at 2 -- \
             this change REMOVED one (['zenoh:a/b.rs']). The name is checked against the \
             repositories this tree clones and the REMAINDER is checked by nothing, so a \
             declaration moves this number rather than buying silence: move the pin and say \
             which citation it is.\n  - x_gate.rs: 1 unresolved citation(s), budget 0 -- \
             ['zz_missing_name']. A count above budget is a citation this change ADDED: fix the \
             citation, never the budget.\n"
        );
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
            "gate-reason-claims: FAIL\n  - 1 citation(s) declare an upstream, pinned at 2 -- \
             this change REMOVED one (['zenoh:a/b.rs']). The name is checked against the \
             repositories this tree clones and the REMAINDER is checked by nothing, so a \
             declaration moves this number rather than buying silence: move the pin and say \
             which citation it is.\n  - x_gate.py: 1 unresolved citation(s), budget 0 -- \
             ['zz_missing_name']. A count above budget is a citation this change ADDED: fix the \
             citation, never the budget.\n"
        );
        let pinned = "REASONS = {'a': '`zenoh:a` `zenoh:b` `real_name`'}\n\
                      def main():\n    return REASONS\n";
        let report = run(&files(pinned), None).unwrap();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert!(report.stdout.ends_with(
            "  budget: 0 citation(s) resolve nowhere, across 0 file(s), exactly as pinned\n  \
             declared upstream: 2 citation(s) name a repository this tree clones (1 known), \
             exactly as pinned; what follows the colon is checked by nothing and says so\n"
        ));
    }

    #[test]
    fn gate_reason_claims_reads_an_f_string_citation_through_the_sibling_it_imports() {
        let store = r#"{"inventory_entries": [{"id": "platform-a"}]}"#;
        let gate = "import paths\nREASONS = {'a': 'fed by ' f'`{paths.READER}` -- and ' \
                    '`zenoh:a` `zenoh:b`'}\ndef main():\n    return REASONS\n";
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
