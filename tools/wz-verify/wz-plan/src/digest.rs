// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! D(L, t), the digest a lane's verdict is keyed by (RFC 0001 stage M1): a port of
//! `scripts/lib/lane_digest.py`. What it hashes and why is that module's docstring; this file
//! keeps its order of reading, so every list, every message and every digest is the Python's.
//! A `Digester` holds what the Python caches in module globals (one context per commit, one
//! analysis per tree and entry, one machine reading per channel).

use crate::bounded::{bytes_of, Bounded};
use crate::calls::{
    assign_re, cargo_calls, given_sites, given_texts, parameters_re, plain_word_re,
    spawns_cargo_re, units, Call, COMMAND_LEAD, FORWARDS_WHY,
};
use crate::doc_part_sources;
use crate::error::Error;
use crate::formal_units;
use crate::image_lock;
use crate::lane_decl::{self, LaneDecl};
use crate::lane_graph::{self, Workspace};
use crate::outside::outside_names;
use crate::pyrefs::{
    self, call_modes, call_modes_in, dir_word_re, escaped, globs, matched, path_re, root_vars_re,
    said, sibling_re, Cond, Conds, Names, PyOptions, PyRefs, Runs, Slot, CARGO_ASKS, CARGO_READS,
};
use crate::row_table;
use crate::runci_plan::{self, Asks, Env, Hosted, Parted, PlanError, Table};
use indexmap::IndexMap;
use sha2::{Digest as _, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use wz_corpus::git::{git, git_line, ScratchObjects};
use wz_corpus::glob_regex;
use wz_corpus::py::{self, dumps, Dump, J};
use wz_corpus::pyre::{self, Re};
use wz_corpus::scratch::TempDir;
use wz_corpus::shell::{
    called, computed_calls, executed, function_closure, glued_prefixes, spelled, ShellDefs,
};
use wz_corpus::yaml::{self, Y};
use wz_corpus::{Corpus, Entry};

pub const SCHEMA: &str = "wz-lane-digest/3";
/// `CARGO_FORMATS`: the cargo subcommands that format and build nothing: what they read is the
/// sources and their configuration ([`lane_graph::format_inputs`]), whichever workspace they run in.
const CARGO_FORMATS: [&str; 1] = ["fmt"];
pub const RUNCI: &str = "scripts/run-ci.sh";
pub const PLANNER: &str = "scripts/lib/runci_plan.py";
/// The one way a lane, a hook or a script runs a gate of tools/wz-verify, and the directory of the
/// gates' ports, each of which may declare what a run of its gate reads (`gate_reads`).
pub const WZ_VERIFY: &str = "scripts/wz-verify.sh";
pub const GATE_PORTS: &str = "tools/wz-verify/wz-verify/src/gates";
pub const TOOLCHAIN: &str = "rust-toolchain.toml";
pub const BX_TOML: &str = "bx.toml";
pub const ORACLE_PIN: &str = "scripts/zenoh-c-oracle.pin";
pub const UPSTREAM: &str = "scripts/lib/upstream_feature_census.py";
/// `PRESENT`: the view a file is listed with when the lane reads only that it is there: a path
/// that decides which targets cargo discovers, for a lane that reads the package graph.
pub const PRESENT: &str = "present";
/// `LEG_ROWS`: what a part of a lane of [`runci_plan::LEG_TABLE_PARTED`] lists its table of legs
/// with in place of its blob: this prefix and the sha256 of its leg's name and row
/// ([`Digester::leg_narrow`]).
pub const LEG_ROWS: &str = "leg-rows:";

/// `PRODUCT_LINE`: what a part of a lane of [`runci_plan::PRODUCT_PARTED`] lists its product
/// with: the path the plan lays it at, whose value is its unit's line ([`formal_units::unit_line`]).
pub const PRODUCT_LINE: &str = "products/formal-units/units.json";
const SCRIPT_SUFFIX: [&str; 4] = [".sh", ".bash", ".py", ".tcl"];

/// What a machine reports about itself (see `machine_reader`).
pub type Machine = IndexMap<String, String>;
/// An `env_reader`: the machine's report for the pinned channel (None when the tree pins none).
pub type EnvReader<'a> = &'a dyn Fn(Option<&str>) -> Machine;

fn digest_error(message: String) -> Error {
    Error::Digest(message)
}

/// The first twelve characters, as `s[:12]`.
pub fn short(s: &str) -> &str {
    s.char_indices().nth(12).map_or(s, |(i, _)| &s[..i])
}

/// Whether `rev` is a full object id (SHA-1 or SHA-256, in lowercase hex), which no ref can move.
fn object_id(rev: &str) -> bool {
    matches!(rev.len(), 40 | 64)
        && rev
            .bytes()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}

/// What names the work tree of the checkout ([`Digester::work_tree_context`]) where a tree's
/// commit names it, in the caches and the messages: one digester reads the work tree once.
pub const WORK_TREE: &str = "work-tree";

/// What names a tree of the digest: the commit it was read at, or [`WORK_TREE`].
fn commit_of(tree: &Corpus) -> &str {
    tree.commit_id().unwrap_or(WORK_TREE)
}

/// The object id of a path the tree lists (`tree.entries[path].oid`).
/// `_reached_code`: "code:" and SHA-256 over what of a python text the runs and the importers'
/// names reach ([`pyrefs::reached_lines`]); None, the blob, where that is the whole text.
pub fn reached_code(
    text: &str,
    runs: &[BTreeSet<String>],
    names: &[BTreeSet<String>],
) -> Option<String> {
    pyrefs::reached_lines(text, runs, names).map(|body| format!("code:{}", sha(body.as_bytes())))
}

/// A text, the runs and the importers' names `_reached_code` is asked of.
type ReachedKey = (Rc<str>, Vec<BTreeSet<String>>, Vec<BTreeSet<String>>);

/// `_narrow_scripts`: each python text of `r.scripts` read only in runs and for names that reach
/// part of it, keyed by that part in place of its blob; every other text by its blob. `cache`
/// keeps each answer by its text, runs and names.
fn narrow_scripts(
    tree: &Corpus,
    r: &mut Reach,
    cache: &mut HashMap<ReachedKey, Option<String>>,
) -> Result<(), Error> {
    let mut runs: BTreeMap<String, Vec<BTreeSet<String>>> = BTreeMap::new();
    let mut names: BTreeMap<String, Vec<BTreeSet<String>>> = BTreeMap::new();
    let mut whole: HashSet<String> = HashSet::new();
    for ((path, _), mode) in &r.modes_read {
        match mode {
            Some(mode) if !mode.is_empty() => {
                runs.entry(path.clone())
                    .or_default()
                    .extend(mode.iter().cloned());
            }
            _ => {
                whole.insert(path.clone());
            }
        }
    }
    for ((path, _), used) in &r.names_read {
        names.entry(path.clone()).or_default().push(used.clone());
    }
    let paths: Vec<String> = r.scripts.keys().cloned().collect();
    for path in paths {
        if whole.contains(&path) || !(runs.contains_key(&path) || names.contains_key(&path)) {
            continue;
        }
        if tree.oid(&path)?.is_none() {
            continue;
        }
        let text: Rc<str> = Rc::from(tree.text(&path)?.unwrap_or_default());
        let key: ReachedKey = (
            text,
            runs.get(&path).cloned().unwrap_or_default(),
            names.get(&path).cloned().unwrap_or_default(),
        );
        let view = match cache.get(&key) {
            Some(view) => view.clone(),
            None => {
                let view = reached_code(&key.0, &key.1, &key.2);
                cache.insert(key, view.clone());
                view
            }
        };
        if let Some(view) = view {
            r.scripts.insert(path, view);
        }
    }
    Ok(())
}

fn listed_oid(tree: &Corpus, path: &str) -> Result<String, Error> {
    tree.oid(path)?
        .ok_or_else(|| Error::Uncaught(format!("KeyError: {}", py::py_repr_str(path))))
}

/// A path of the tree as the key lists it: `[path, mode, oid]`.
fn listed(tree: &Corpus, path: &str, entry: &Entry) -> Result<[String; 3], Error> {
    Ok([
        path.to_string(),
        entry.mode().to_string(),
        listed_oid(tree, path)?,
    ])
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `_sha`: SHA-256 as hex.
pub fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// `_canon`: the canonical JSON of a value.
pub fn canon(value: &J) -> String {
    dumps(value, Dump::CANON)
}

/// `digest_of`: SHA-256 over the schema word and the three documents, each preceded by its length.
pub fn digest_of(rec: &J) -> String {
    let null = J::Null;
    let part = |k: &str| rec.get(k).unwrap_or(&null);
    let parts = [
        rec.get("schema")
            .and_then(J::as_str)
            .unwrap_or("")
            .to_string(),
        canon(part("spec")),
        canon(part("env")),
        canon(part("inputs")),
    ];
    let mut h = Sha256::new();
    for p in parts {
        h.update(format!("{}:", p.len()).as_bytes());
        h.update(p.as_bytes());
    }
    hex(&h.finalize())
}

/// `_split_id`: (lane, part).
pub fn split_id(lane_id: &str) -> (String, Option<String>) {
    match lane_id.split_once(':') {
        Some((lane, part)) if !part.is_empty() => (lane.to_string(), Some(part.to_string())),
        Some((lane, _)) => (lane.to_string(), None),
        None => (lane_id.to_string(), None),
    }
}

/// What one tree holds for the digest, read once per commit (`_read_context`).
pub struct Base {
    pub tree: Corpus,
    pub text: String,
    /// each top-level function of the dispatch script, without comments
    pub funcs: IndexMap<String, String>,
    /// the dispatch script's code outside its functions
    pub preamble: String,
    pub dispatch: IndexMap<String, String>,
    pub decls: IndexMap<String, LaneDecl>,
    pub hosted: IndexMap<String, Hosted>,
    pub dirs: HashSet<String>,
    pub spaces: IndexMap<String, Workspace>,
    pub gitlinks: IndexMap<String, String>,
}

/// `Ctx`: a tree, with the declaration it is read under (its own, or one lent by another tree).
#[derive(Clone)]
pub struct Ctx {
    pub base: Rc<Base>,
    pub decls: IndexMap<String, LaneDecl>,
    /// the lanes whose entry is another tree's
    pub borrowed: BTreeSet<String>,
}

/// `Analysis`: what a lane runs and reads at one tree.
#[derive(Clone, Debug)]
pub struct Analysis {
    pub runci: J,
    pub scripts: IndexMap<String, String>,
    pub files: BTreeSet<String>,
    pub links: IndexMap<String, String>,
    pub lock: Vec<String>,
    pub opaque: Vec<String>,
    /// what a file of `files` is listed with in place of its blob ([`lane_graph::test_free`], or
    /// [`PRESENT`] where the lane reads only that it is there)
    pub views: BTreeMap<String, String>,
    /// what made the files of `files` inputs, for `explain` ([`origin`])
    pub why: Origins,
    /// the text that first ran, imported or declared each text the analysis read
    pub via: IndexMap<String, String>,
}

/// (package, test target, module path prefix): the tests of one module ([`Narrowing`]).
pub type TestFilter = (String, String, String);

/// `Narrowing`: which tests of a unit a change between two trees moves ([`Digester::narrow_tests`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Narrowing {
    /// (package, test target, module path prefix) of each module whose tests the change moves,
    /// sorted; none when the unit runs whole, empty when the change does not move it
    pub tests: Option<Vec<TestFilter>>,
    /// why the unit runs whole, or which files narrow it
    pub why: String,
}

/// `_local_package`: (workspace root, key, directory) of the deepest local package directory
/// that holds `path`.
fn local_package(
    spaces: &IndexMap<String, Workspace>,
    path: &str,
) -> Option<(String, String, String)> {
    let mut best: Option<(String, String, String)> = None;
    for (root, ws) in spaces {
        for (key, package) in &ws.packages {
            if !package.source.is_empty() {
                continue;
            }
            for d in &package.dirs {
                if path.starts_with(&format!("{d}/"))
                    && best.as_ref().is_none_or(|b| d.len() > b.2.len())
                {
                    best = Some((root.clone(), key.clone(), d.clone()));
                }
            }
        }
    }
    best
}

/// One reading of a text: the text, and the text whose reading queued that one or "".
pub type Reading = (String, String);

/// What made the files of an analysis inputs (`Analysis.why`).
#[derive(Clone, Debug, Default)]
pub struct Origins {
    /// each file or directory a reading names (a gate's port for what the port declares), to the
    /// readings that name it, in order
    pub named: BTreeMap<String, Vec<Reading>>,
    /// each glob the lane's entry declares, in its order
    pub globs: Vec<String>,
    /// the readings that ask cargo about the package graph, where one does
    pub graph: Option<Vec<Reading>>,
    /// the readings that run `cargo fmt` in a workspace this reader cannot tell, where one does
    pub format: Option<Vec<Reading>>,
    /// the packages the lane builds, by the root of their workspace
    pub builds: BTreeMap<String, Vec<String>>,
    /// the targets whose tests a `cargo test` runs of each (workspace root, package key) it names,
    /// none for every one ([`Digester::narrow_tests`])
    pub tests: Tested,
}

/// What the `cargo test` calls of a lane run: (workspace root, package key) to the targets they
/// run the tests of, none for every one.
pub type Tested = BTreeMap<(String, String), Option<BTreeSet<String>>>;

/// `Named`: what a text names.
#[derive(Clone, Debug, Default)]
pub struct Named {
    pub scripts: BTreeSet<String>,
    pub files: BTreeSet<String>,
    pub dirs: BTreeSet<String>,
    pub links: BTreeSet<String>,
    pub imported: IndexMap<String, Names>,
    /// what a python text names that it hands to its importers or to another module to read:
    /// the conditions under which it is read ([`Cond`]), and what it names then
    pub pending: Vec<(Conds, Named)>,
}

/// A condition of [`Cond`] as the walk keys it: an export by the path of the module that holds
/// the name, a call by the path of each file the module called may be.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Keyed {
    Export(String, String),
    Call(String, String, Slot),
}

/// The conditions under which a value is read, as the walk keys them; None where it is read.
type KeyedConds = Option<BTreeSet<Keyed>>;

/// What a python text tells the walk of the values it hands to other texts ([`note_reads`]).
#[derive(Clone, Debug, Default)]
struct ReadFacts {
    /// what it names under conditions, and what it names then
    pending: Vec<(KeyedConds, Named)>,
    /// of each (module path, name) it uses, its verdict on the value
    exports: Vec<((String, String), KeyedConds)>,
    /// of each (its path, function, position or parameter name), the function's verdict on
    /// what it is given
    params: Vec<((String, String, Slot), KeyedConds)>,
}

/// `_module_paths`: the files of the tree a python text in `base` imports as `module`, as
/// [`Digester::names_in`] finds them.
fn module_paths(b: &Base, base: &str, module: &str) -> Vec<String> {
    places(base, &py::join(base, &format!("{module}.py")))
        .into_iter()
        .filter(|p| b.tree.entries().contains_key(p) && !b.gitlinks.contains_key(p))
        .collect()
}

/// `_translated`: the conditions of a text at `where_` as the walk keys them; None, read, where
/// a module called is no file of the tree (the standard library, a package installed).
fn translated(b: &Base, where_: &str, base: &str, conds: &Conds) -> KeyedConds {
    let mut out = BTreeSet::new();
    for cond in conds {
        match cond {
            Cond::Export(name) => {
                out.insert(Keyed::Export(where_.to_string(), name.clone()));
            }
            Cond::Call(module, func, slot) => {
                let paths = module_paths(b, base, module);
                if paths.is_empty() {
                    return None;
                }
                out.extend(
                    paths
                        .into_iter()
                        .map(|path| Keyed::Call(path, func.clone(), slot.clone())),
                );
            }
        }
    }
    Some(out)
}

/// `_note_reads`: the facts of a python text at `where_` the walk decides its pending paths by.
fn note_reads(b: &Base, where_: &str, base: &str, refs: &PyRefs, named: &Named) -> ReadFacts {
    let mut facts = ReadFacts::default();
    for (conds, part) in &named.pending {
        facts
            .pending
            .push((translated(b, where_, base, conds), part.clone()));
    }
    for (module, name, read, conds) in &refs.imports_read {
        let keyed = if *read {
            None
        } else {
            translated(b, where_, base, conds)
        };
        for path in module_paths(b, base, module) {
            facts.exports.push(((path, name.clone()), keyed.clone()));
        }
    }
    for (func, pos, name, read, conds) in &refs.params {
        let keyed = if *read {
            None
        } else {
            translated(b, where_, base, conds)
        };
        for slot in pos
            .iter()
            .map(|&p| Slot::Pos(p))
            .chain([Slot::Name(name.clone())])
        {
            facts
                .params
                .push(((where_.to_string(), func.clone(), slot), keyed.clone()));
        }
    }
    facts
}

/// `_resolve_reads`: the pending paths of `r` that are read, taken out of it: the least fixed
/// point of the conditions every text of the walk gives. An export is read where an importer
/// reads the name, or hands it on to what reads it; a value given to a function of another
/// module where that function reads its parameter, or hands it on; a function no text of the
/// walk says anything of reads what it is given.
fn resolve_reads(r: &mut Reach) -> Vec<(Named, String, Reading)> {
    let mut read: BTreeSet<Keyed> = BTreeSet::new();
    let holds = |alternatives: Option<&Vec<KeyedConds>>, read: &BTreeSet<Keyed>| match alternatives
    {
        None => true,
        Some(alts) => alts.iter().any(|k| {
            k.as_ref()
                .is_none_or(|k| k.iter().any(|c| read.contains(c)))
        }),
    };
    let empty: Vec<KeyedConds> = Vec::new();
    loop {
        let mut wanted: BTreeSet<Keyed> = BTreeSet::new();
        for (keyed, ..) in &r.pending {
            wanted.extend(keyed.iter().flatten().cloned());
        }
        for alts in r.exports_in.values().chain(r.params.values()) {
            for keyed in alts {
                wanted.extend(keyed.iter().flatten().cloned());
            }
        }
        let mut changed = false;
        for cond in wanted.difference(&read.clone()) {
            let alternatives = match cond {
                Keyed::Export(path, name) => Some(
                    r.exports_in
                        .get(&(path.clone(), name.clone()))
                        .unwrap_or(&empty),
                ),
                Keyed::Call(path, func, slot) => {
                    r.params.get(&(path.clone(), func.clone(), slot.clone()))
                }
            };
            if holds(alternatives, &read) {
                read.insert(cond.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut out = Vec::new();
    let mut kept = Vec::new();
    for (keyed, named, where_, reading) in std::mem::take(&mut r.pending) {
        if keyed
            .as_ref()
            .is_none_or(|k| k.iter().any(|c| read.contains(c)))
        {
            out.push((named, where_, reading));
        } else {
            kept.push((keyed, named, where_, reading));
        }
    }
    r.pending = kept;
    out
}

/// The planner's lane tables, overridden by a selftest (`tables`).
#[derive(Clone, Debug, Default)]
pub struct Tables {
    pub commands: Option<Table>,
    pub packages: Option<Table>,
    pub parted: Option<Parted>,
    pub tools: Option<Table>,
    pub modules: Option<Table>,
}

fn re(cell: &'static OnceLock<Re>, pattern: &str) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, pyre::NONE))
}

fn channel_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"(?m)^\s*channel\s*=\s*"([^"]+)""#)
}

fn tools_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"(?ms)^\[(?:platform\.linux\.)?tools\.[^\]]+\]\n.*?(?=^\[|\Z)",
    )
}

/// `_asks_tool`: whether a tool's `needed_by` names the lane: its id, `--layer <id>`, or a
/// script the lane runs, by its path or the end of it.
fn asks_tool(needed_by: Option<&J>, lane: &str, scripts: &[&String]) -> bool {
    let Some(J::List(named)) = needed_by else {
        return false;
    };
    let layer = format!("--layer {lane}");
    named.iter().filter_map(J::as_str).any(|n| {
        n == lane
            || n == layer
            || scripts
                .iter()
                .any(|p| p.as_str() == n || p.ends_with(&format!("/{n}")))
    })
}

/// `_lane_tools`: the tool tables of bx.toml a lane's key holds, each as read with the version
/// its `version_file` holds; a bx.toml the reader refuses keys every lane by all its tables.
fn lane_tools<'s>(
    tree: &Corpus,
    lane: &str,
    unit: &J,
    scripts: impl Iterator<Item = &'s String>,
) -> Result<J, Error> {
    let bx = tree.text(BX_TOML)?.unwrap_or_default();
    let Ok(doc) = lane_decl::read_decl_toml(bx) else {
        let all = tools_re().findall(bx).join("\n");
        return Ok(J::Dict(vec![("*".into(), J::s(sha(all.as_bytes())))]));
    };
    let asked: BTreeSet<&str> = match unit.get("tools") {
        Some(J::List(names)) => names.iter().filter_map(J::as_str).collect(),
        _ => BTreeSet::new(),
    };
    let scripts: Vec<&String> = scripts.collect();
    let mut out = Vec::new();
    if let Some(J::Dict(tables)) = lane_decl::bx_tools(&doc) {
        for (name, table) in tables {
            if !matches!(table, J::Dict(_))
                || !(asked.contains(name.as_str())
                    || asks_tool(table.get("needed_by"), lane, &scripts))
            {
                continue;
            }
            let mut version = BTreeSet::new();
            if let (Some(path), Some(pattern)) = (
                table.get("version_file").and_then(J::as_str),
                table.get("version_pattern").and_then(J::as_str),
            ) {
                let text = tree.text(path)?.unwrap_or_default();
                let found = Re::new(pattern, pyre::M);
                for m in found.finditer(text) {
                    version.insert(m.get(1).unwrap_or_else(|| m.whole()).to_string());
                }
            }
            out.push((
                name.clone(),
                J::Dict(vec![
                    ("table".into(), table.clone()),
                    ("version".into(), J::strs(version)),
                ]),
            ));
        }
    }
    Ok(J::Dict(out))
}

fn upstream_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"(?m)^UPSTREAM_VERSION\s*=.*$")
}

/// `_GATE_RUN`: a shell line's run of a gate through the wrapper, the word after the wrapper's
/// name, read from the executed lines with a newline after them; and the words after it to the
/// end of the command, which say the mode it runs in ([`selftest_alone`]).
/// `_GATE_COMPUTED`: a run of a gate through the wrapper whose name a word computes: which gate
/// runs is not read.
fn gate_computed_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"wz-verify\.sh["']?[ \t]+["']?\$"#)
}

fn gate_run_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        concat!(
            r#"wz-verify\.sh["']?[ \t]+["']?([a-z_][a-z0-9_]*)["']?"#,
            r#"((?:[ \t]+[^\s;)|&<>]+)*)(?=[\s"';)|&<>])"#,
        ),
    )
}

/// `SELFTEST`: the argv of a run of a gate's selftest alone, the one run a port may declare
/// apart (`const SELFTEST_READS`, `Gate::selftest_reads`).
pub const SELFTEST: &str = "--selftest";

/// `_selftest_alone`: whether a gate run with `words` after the gate's name (quotes about a word
/// dropped) runs its selftest alone. Any other word, a redirection's, an expansion or a
/// continuation, makes it a run of another mode, held to what the port declares every run reads.
pub fn selftest_alone<S: AsRef<str>>(words: &[S]) -> bool {
    matches!(words, [only] if only.as_ref().trim_matches(|c| c == '"' || c == '\'') == SELFTEST)
}

/// The form of a port's declaration of `name`, in the form rustfmt writes it: whether it asks
/// cargo about the graph, the paths it reads, the variables of the environment it reads and what
/// it reads outside the tree, which no key holds.
fn reads_form(name: &str) -> String {
    format!(
        concat!(
            r#"\bconst {}: Reads = Reads \{{\s*graph: (true|false),\s*"#,
            r#"paths: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*"#,
            r#"env: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],\s*"#,
            r#"outside: &\[((?:\s*"[^"\\\n]*",?)*)\s*\],?\s*\}};"#,
        ),
        name
    )
}

/// `_GATE_READS`: a port's declaration of what a run of its gate reads.
fn gate_reads_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(&reads_form("READS"), pyre::NONE))
}

/// `_GATE_SELFTEST_READS`: the selftest's own declaration, read where a run is of the selftest
/// alone.
fn gate_selftest_reads_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(&reads_form("SELFTEST_READS"), pyre::NONE))
}

fn gate_path_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#""([^"\\\n]*)""#)
}

/// `gate_port`: the file of the port of `gate`, a gate of tools/wz-verify.
pub fn gate_port(gate: &str) -> String {
    format!("{GATE_PORTS}/{gate}.rs")
}

/// What a port declares a run of its gate reads that a plan keys it by ([`gate_reads`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateReads {
    /// Whether it asks cargo about the graph.
    pub graph: bool,
    /// The files and directories of the tree it reads.
    pub paths: Vec<String>,
    /// The variables of the environment it reads.
    pub env: Vec<String>,
}

/// `gate_reads`: what a run of `gate` reads beside the binary's sources, as its port declares
/// it (`const READS` of `gate_port(gate)`, which the binary's `Gate::reads` returns and every
/// run of the gate is held to). A run of the selftest alone (`selftest`) reads what `const
/// SELFTEST_READS` declares where the port declares it (`Gate::selftest_reads`, which that run
/// is held to). What it reads outside the tree is declared beside it for whoever reads the port,
/// and keyed by nothing. Err says why there is no declaration: the tree holds no such port, or the
/// port declares no READS, so no plan keys a run of the gate in any mode.
pub fn gate_reads(
    tree: &Corpus,
    gate: &str,
    selftest: bool,
) -> Result<Result<GateReads, String>, Error> {
    let Some(text) = tree.text(&gate_port(gate))? else {
        return Ok(Err(format!("no gate {gate} is in {GATE_PORTS}")));
    };
    let Some(every) = gate_reads_re().search(text) else {
        return Ok(Err(format!(
            "the port of {gate} declares no READS this reader reads"
        )));
    };
    let m = if selftest {
        gate_selftest_reads_re().search(text).unwrap_or(every)
    } else {
        every
    };
    let items = |group: usize| -> Vec<String> {
        gate_path_re()
            .finditer(m.g(group))
            .iter()
            .map(|p| p.g(1).to_string())
            .collect()
    };
    Ok(Ok(GateReads {
        graph: m.g(1) == "true",
        paths: items(2),
        env: items(3),
    }))
}

/// `_reach_gate`: into `r`, what a run of `gate` reads as its port declares it (of the selftest
/// alone where `selftest`): the port, the paths it names and the graph where it asks cargo about
/// it, and each variable it reads that a program's key does not hold; why there is no declaration
/// in `r.gates`.
fn reach_gate(
    tree: &Corpus,
    gate: &str,
    r: &mut Reach,
    selftest: bool,
    reading: &Reading,
) -> Result<(), Error> {
    if !r.gate_runs.insert((gate.to_string(), selftest)) {
        return Ok(());
    }
    match gate_reads(tree, gate, selftest)? {
        Err(why) => {
            r.gates.insert(gate.to_string(), Some(why));
        }
        Ok(GateReads { graph, paths, env }) => {
            r.gates.insert(gate.to_string(), None);
            let port = gate_port(gate);
            r.via
                .entry(port.clone())
                .or_insert_with(|| reading.0.clone());
            if graph {
                r.reads_graph = true;
                r.graph_by.insert((port.clone(), reading.0.clone()));
            }
            r.files.insert(port.clone());
            r.named_by
                .entry(port.clone())
                .or_default()
                .insert(reading.clone());
            for path in paths {
                r.named_by
                    .entry(path.clone())
                    .or_default()
                    .insert((port.clone(), reading.0.clone()));
                if tree.entries().contains_key(&path) {
                    r.files.insert(path);
                } else {
                    r.named_dirs.insert(path);
                }
            }
            r.environ.extend(
                env.iter()
                    .filter(|name| pyrefs::unkeyed_variable(name))
                    .map(|name| format!("{port}: reads {name} of the environment")),
            );
        }
    }
    Ok(())
}

fn runs_lane_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"run-ci\.sh["']?\s+--layer"#)
}

/// `_SOURCES`: a command that sources a file into the shell that runs it (`source x`, `. x`), to
/// its end.
fn sources_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            &format!(r"{COMMAND_LEAD}(?:source|\.)[ \t]+[^\n;&|)]+"),
            pyre::M,
        )
    })
}

/// `_EXPANDED_COMMAND`: a command whose first word is an expansion: it runs what its caller hands
/// it, a function too.
fn expanded_command_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| Re::new(&format!("{COMMAND_LEAD}\"?\\$"), pyre::M))
}

fn places(base: &str, candidate: &str) -> BTreeSet<String> {
    // A path written under a variable is read as the token `ROOT/scripts/x.sh`: every tail of
    // two or more segments is tried too.
    let parts: Vec<&str> = candidate.split('/').collect();
    let mut tails: BTreeSet<String> = (0..(parts.len() - 1).max(1))
        .map(|i| parts[i..].join("/"))
        .collect();
    tails.insert(candidate.to_string());
    let mut options: BTreeSet<String> = tails.iter().map(|t| py::normpath(t)).collect();
    options.insert(py::normpath(&py::join(base, candidate)));
    options
        .into_iter()
        .filter(|p| !(p.starts_with("../") || p == "." || p == ".."))
        .collect()
}

/// `_ROOT_NAME`: one name under the root a variable holds (`"$ROOT/deploy"`): [`path_re`] reads
/// it as `ROOT/deploy`, whose only tail of two segments is itself.
fn root_name_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"\$\{?(?:ROOT|REPO|repo|root|PWD|REPO_ROOT|repo_root)\}?/([A-Za-z0-9_.-]+)(?![A-Za-z0-9_./-])",
    )
}

/// `_GIT_PATHSPEC`: the pathspecs of a git command: the words after its `--`.
fn git_pathspec_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(
        &RE,
        r"\bgit\b(?:[ \t]+(?!--[ \t])[^\s;&|)<>]+)*?[ \t]+--[ \t]+([^\n;&|)<>]*)",
    )
}

/// `_MOVES_TO`: a word a `cd` or `pushd` moves to: where a command runs, which names what it
/// reads itself.
fn moves_to_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r#"\b(?:cd|pushd)[ \t]+["']?$"#)
}

/// `pathspec_regex`: a git pathspec's glob as git matches it by default: `*` and `?` cross a
/// slash, a `[...]` is a class (`[!...]` its complement), every other character is itself.
pub fn pathspec_regex(spec: &str) -> Re {
    let chars: Vec<char> = spec.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let close = (c == '[')
            .then(|| (i + 2..chars.len()).find(|&j| chars[j] == ']'))
            .flatten();
        if c == '*' {
            out.push_str(".*");
        } else if c == '?' {
            out.push('.');
        } else if let Some(j) = close {
            let body: String = chars[i + 1..j].iter().collect();
            let neg = body.starts_with('!');
            let body = if neg { &body[1..] } else { &body[..] };
            out.push('[');
            if neg {
                out.push('^');
            }
            out.push_str(&body.replace('\\', "\\\\").replace('^', "\\^"));
            out.push(']');
            i = j;
        } else {
            out.push_str(&pyre::escape(&c.to_string()));
        }
        i += 1;
    }
    Re::new(&out, pyre::S)
}

/// `glob_paths`: the files and gitlinks a path with a wildcard names, from the root or from
/// `base`: those it matches as a glob and those under a directory it matches. A word under a
/// variable other than a root's, or without a wildcard, names none here.
fn glob_paths(b: &Base, word: &str, base: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut files = BTreeSet::new();
    let mut links = BTreeSet::new();
    let spec = root_vars_re().sub_str(word, "");
    let spec = spec.trim_end_matches('/');
    if spec.is_empty() || spec.contains('$') || !spec.contains(['*', '?']) {
        return (files, links);
    }
    let candidates: BTreeSet<String> =
        [py::normpath(spec), py::normpath(&py::join(base, spec))].into();
    for candidate in candidates {
        if candidate.starts_with("../")
            || candidate.starts_with('/')
            || candidate == "."
            || candidate == ".."
        {
            continue;
        }
        let (Ok(direct), Ok(under)) = (
            b.tree.glob(&candidate),
            b.tree.glob(&format!("{candidate}/**")),
        ) else {
            continue;
        };
        for path in direct.into_iter().chain(under) {
            if b.gitlinks.contains_key(&path) {
                links.insert(path);
            } else {
                files.insert(path);
            }
        }
    }
    (files, links)
}

/// `_PATH_VALUE`: a value a shell variable is given that names a path from the root and nothing
/// else a run may change, once the root variable is taken off.
fn path_value_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[A-Za-z0-9_.*?-]+(?:/[A-Za-z0-9_.*?-]+)*/?")
}

/// `path_vars`: the variables of a shell script read whole whose every use the script itself
/// holds, and the paths they hold (see the python reader).
pub fn path_vars(body: &str) -> IndexMap<String, Vec<String>> {
    let mut out = IndexMap::new();
    if sources_re().search(body).is_some()
        || Re::new(r"(?<![\w-])eval\b", pyre::NONE)
            .search(body)
            .is_some()
    {
        return out;
    }
    let mut values: IndexMap<String, BTreeSet<String>> = IndexMap::new();
    let mut count: HashMap<String, usize> = HashMap::new();
    let mut other: HashSet<String> = HashSet::new();
    let exported = Re::new(r"\s*(?:export|readonly)\s", pyre::NONE);
    for line in body.split('\n') {
        let Some(a) = assign_re().match_(line) else {
            continue;
        };
        let name = a.g(1).to_string();
        *count.entry(name.clone()).or_insert(0) += 1;
        values
            .entry(name.clone())
            .or_default()
            .insert(a.g(3).to_string());
        if exported.match_(line).is_some()
            || path_value_re()
                .fullmatch(&root_vars_re().sub_str(a.g(3), ""))
                .is_none()
        {
            other.insert(name);
        }
    }
    for (name, held) in values {
        let word = pyre::escape(&name);
        let bound_otherwise = other.contains(&name)
            || Re::new(&format!(r"(?<![\w$]){word}\+?="), pyre::NONE).finditer(body).len() != count[&name]
            || Re::new(&format!(r"\bfor\s+{word}\b"), pyre::NONE).search(body).is_some()
            || Re::new(
                &format!(r"\b(?:read|mapfile|readarray|getopts|export|declare|typeset|unset)\b[^\n;|&]*(?<![\w$]){word}\b"),
                pyre::NONE,
            )
            .search(body)
            .is_some()
            || Re::new(&format!(r"printf\s+-v\s*{word}\b"), pyre::NONE).search(body).is_some();
        if !bound_otherwise {
            out.insert(name, held.into_iter().collect());
        }
    }
    out
}

/// `_expanded`: `body` with the assignments of `held` emptied and each use of one replaced by the
/// path it holds, a line that uses one of several paths once for each.
fn expanded(body: &str, held: &IndexMap<String, Vec<String>>) -> String {
    if held.is_empty() {
        return body.to_string();
    }
    let mut sorted: Vec<&String> = held.keys().collect();
    sorted.sort_by(|a, b| b.chars().count().cmp(&a.chars().count()).then(a.cmp(b)));
    let names = sorted
        .iter()
        .map(|n| pyre::escape(n))
        .collect::<Vec<_>>()
        .join("|");
    let used = Re::new(
        &format!(r#""\$(?:({names})|\{{({names})\}})"|\$(?:({names})(?!\w)|\{{({names})\}})"#),
        pyre::NONE,
    );
    let mut out: Vec<String> = Vec::new();
    for line in body.split('\n') {
        if let Some(a) = assign_re().match_(line) {
            if held.contains_key(a.g(1)) {
                out.push(String::new());
                continue;
            }
        }
        let mut variants = vec![line.to_string()];
        for _ in 0..4 {
            let mut more: Vec<String> = Vec::new();
            for v in &variants {
                let Some(m) = used.search(v) else {
                    more.push(v.clone());
                    continue;
                };
                let name = (1..=4).find_map(|i| m.get(i)).unwrap_or("");
                for value in &held[name] {
                    more.push(format!("{}{}{}", &v[..m.start()], value, &v[m.end()..]));
                }
            }
            if more == variants {
                break;
            }
            variants = more;
        }
        out.push(variants.join(" ; "));
    }
    out.join("\n")
}

fn put(b: &Base, named: &mut Named, path: String, runs: bool) {
    if b.gitlinks.contains_key(&path) {
        named.links.insert(path);
    } else if b.tree.entries().contains_key(&path) {
        if runs && SCRIPT_SUFFIX.iter().any(|s| path.ends_with(s)) {
            named.scripts.insert(path);
        } else {
            named.files.insert(path);
        }
    } else if b.dirs.contains(&path) {
        named.dirs.insert(path);
    }
}

fn take(b: &Base, named: &mut Named, base: &str, candidate: &str, runs: bool) {
    if candidate.contains(['*', '?']) {
        let (files, links) = glob_paths(b, candidate, base);
        named.files.extend(files);
        named.links.extend(links);
        return;
    }
    for path in places(base, candidate) {
        put(b, named, path, runs);
    }
}

/// `_LOCATED`: a line that binds a variable to the directory of its own file, or to one a literal
/// path climbs to from there, or from a variable a line of this shape bound (group 2 or 3).
fn located_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    RE.get_or_init(|| {
        Re::new(
            concat!(
                r#"^[ \t]*(?:(?:local|readonly|export)[ \t]+)?([A-Za-z_]\w*)="?\$\(cd[ \t]+"(?:\$\(dirname[ \t]+"#,
                r#""(?:\$\{BASH_SOURCE(?:\[0\])?\}|\$BASH_SOURCE|\$0)"\)|\$\{([A-Za-z_]\w*)\}|\$([A-Za-z_]\w*))"#,
                r#"((?:/[A-Za-z0-9_.-]+)*)"[ \t]+&&[ \t]+pwd(?:[ \t]+-P)?\)"?[ \t]*$"#,
            ),
            pyre::M,
        )
    })
}

fn outside(path: &str) -> bool {
    path.starts_with("../") || path == "." || path == ".."
}

/// `_located`: each variable an executed shell text binds only by lines of `located_re`, all to
/// one directory of the tree, with that directory ("." for the root).
fn located(body: &str, base: &str) -> BTreeMap<String, String> {
    let mut found: IndexMap<String, Option<String>> = IndexMap::new();
    let mut vias: HashMap<String, BTreeSet<String>> = HashMap::new();
    let mut heads: HashSet<usize> = HashSet::new();
    for caps in located_re().finditer(body) {
        let name = caps.g(1).to_string();
        let via = caps.get(2).or(caps.get(3));
        heads.insert(caps.span(1).map_or(caps.start(), |s| s.0));
        let start = match via {
            None => Some(base.to_string()),
            Some(v) => found.get(v).cloned().flatten(),
        };
        let mut place =
            start.map(|s| py::normpath(&py::join(&s, caps.g(4).trim_start_matches('/'))));
        if place
            .as_deref()
            .is_some_and(|p| p == ".." || p.starts_with("../"))
        {
            place = None;
        }
        let kept = match found.get(&name) {
            None => place,
            Some(before) if *before == place => place,
            Some(_) => None,
        };
        found.insert(name.clone(), kept);
        if let Some(v) = via {
            vias.entry(name).or_default().insert(v.to_string());
        }
    }
    let bytes = body.as_bytes();
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (name, place) in &found {
        let Some(place) = place else { continue };
        let mention = Re::new(&format!(r"(?<!\w){}(?!\w)", pyre::escape(name)), pyre::NONE);
        let clean = mention.finditer(body).iter().all(|m| {
            let at = m.start();
            heads.contains(&at)
                || (at >= 1 && bytes[at - 1] == b'$')
                || (at >= 2 && &bytes[at - 2..at] == b"${" && bytes.get(m.end()) == Some(&b'}'))
        });
        if clean {
            out.insert(name.clone(), place.clone());
        }
    }
    loop {
        let lost: Vec<String> = out
            .keys()
            .filter(|n| {
                vias.get(*n)
                    .is_some_and(|v| v.iter().any(|v| !out.contains_key(v)))
            })
            .cloned()
            .collect();
        if lost.is_empty() {
            return out;
        }
        for name in lost {
            out.remove(&name);
        }
    }
}

/// `_tails`: the paths the part `rest` of a word after a variable with no known directory may
/// be: each of its tails of two or more segments, from the root.
fn tails(rest: &str) -> BTreeSet<String> {
    let parts: Vec<&str> = rest.split('/').collect();
    (0..parts.len().saturating_sub(1))
        .map(|i| py::normpath(&parts[i..].join("/")))
        .filter(|p| !outside(p))
        .collect()
}

/// `_HEAD`: the name of a variable a word expands first, or a positional parameter.
fn head_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[A-Za-z_]\w*|[0-9]")
}

fn ident_re() -> &'static Re {
    static RE: OnceLock<Re> = OnceLock::new();
    re(&RE, r"[A-Za-z_]\w*")
}

/// `_shell_paths`: the paths an executed shell text may mean by its words of `path_re` that start
/// where `is_name` says a name may. A word that starts with a variable is not read from `base`:
/// under a variable the text binds to a directory of the tree (`located`) it is the path from
/// that directory of what follows when that has two segments or more, under any other its
/// `tails`.
fn shell_paths(body: &str, base: &str, is_name: &dyn Fn(usize) -> bool) -> BTreeSet<String> {
    let found = located(body, base);
    let bytes = body.as_bytes();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for m in path_re().finditer(body) {
        let at = m.start();
        if !is_name(at) {
            continue;
        }
        let token = m.whole();
        let mut head: Option<(Option<&str>, &str)> = None;
        if at >= 1 && bytes[at - 1] == b'$' {
            let end = head_re().match_(token).map_or(0, |h| h.end());
            let after = &token[end..];
            let name = (end > 0 && after.starts_with('/')).then_some(&token[..end]);
            let rest = after.split_once('/').map_or("", |(_, r)| r);
            head = Some((name, rest));
        } else if at >= 2 && &bytes[at - 2..at] == b"}/" {
            if let Some(opened) = body[..at - 2].rfind("${") {
                let inner = &body[opened + 2..at - 2];
                if !inner.contains(['{', '}', ' ', '\t', '\n']) {
                    let name = ident_re().fullmatch(inner).is_some().then_some(inner);
                    head = Some((name, token));
                }
            }
        }
        match head {
            None => out.extend(places(base, &root_vars_re().sub_str(token, ""))),
            Some((Some(name), rest)) if found.contains_key(name) => {
                // Two segments or more, as a literal path is read (`path_re`): `$ROOT/deploy`
                // names a directory no more than `deploy` does.
                let place = py::normpath(&py::join(&found[name], rest));
                if rest.contains('/') && !outside(&place) {
                    out.insert(place);
                }
            }
            Some((_, rest)) => out.extend(tails(rest)),
        }
    }
    out
}

/// `_workspace_of`: the deepest workspace root holding a directory; none for one outside the tree,
/// which the workspace at the tree's root does not hold either.
fn workspace_of(b: &Base, directory: &str) -> Option<String> {
    if directory.starts_with('/') || directory.split('/').next() == Some("..") {
        return None;
    }
    let mut best: Option<&String> = None;
    for root in b.spaces.keys() {
        if (directory == root || directory.starts_with(&format!("{root}/")) || root.is_empty())
            && best.is_none_or(|x| root.chars().count() > x.chars().count())
        {
            best = Some(root);
        }
    }
    best.cloned()
}

/// `_manifest_dir`: the directory of the manifest cargo reads in `cwd`, a directory of the workspace
/// at `root`: the nearest one up from it. A directory between the root and the packages (`crates/`)
/// holds none, so a call there is the workspace's own.
fn manifest_dir(b: &Base, cwd: &str, root: &str) -> String {
    let mut place = cwd;
    while place != root
        && !b
            .tree
            .entries()
            .contains_key(&format!("{place}/Cargo.toml"))
    {
        place = place.rsplit_once('/').map_or("", |(above, _)| above);
    }
    place.to_string()
}

fn clean_path(path: &str) -> Option<String> {
    let path = root_vars_re().sub_str(path, "");
    if path.contains('$') || path.contains('\x60') {
        return None;
    }
    Some(py::normpath(&path))
}

fn in_gitlink(b: &Base, path: &str) -> Option<String> {
    b.gitlinks
        .keys()
        .find(|g| path == g.as_str() || path.starts_with(&format!("{g}/")))
        .cloned()
}

type Resolved = (Vec<(String, String)>, Vec<String>, String);

/// `_resolve_call`: the (workspace, package key) pairs a cargo call builds, the gitlinks it
/// builds in, why it cannot be read or "".
pub fn resolve_call(b: &Base, call: &Call) -> Result<Resolved, Error> {
    let fail = |why: String| Ok((vec![], vec![], why));
    if call.outside {
        // It builds in a place its text declares outside the repository (`outside_names`).
        return Ok((vec![], vec![], String::new()));
    }
    if !call.unresolved.is_empty() {
        return fail(call.unresolved.clone());
    }
    if call.sub == "install" && call.manifest.is_none() {
        // Without `--path`, `cargo install` builds a crate of a registry or of a git url, in a
        // directory of its own: nothing of the tree.
        return Ok((vec![], vec![], String::new()));
    }
    let cwd = call
        .cwd
        .as_deref()
        .filter(|c| !c.is_empty())
        .and_then(clean_path);
    if let Some(given) = &call.manifest {
        let Some(manifest) = clean_path(given) else {
            return fail(format!(
                "cargo {} --manifest-path {given} is computed",
                call.sub
            ));
        };
        if let Some(link) = in_gitlink(b, &manifest) {
            return Ok((vec![], vec![link], String::new()));
        }
        // A call with no `cd` this reader sees runs at the root or, through a helper that enters
        // it, in crates/; a manifest given relative to crates/ climbs out of it.
        let mut tried: Vec<String> = cwd.iter().map(|c| py::join(c, &manifest)).collect();
        tried.push(manifest.clone());
        tried.push(format!("crates/{manifest}"));
        let Some(found) = tried
            .iter()
            .map(|m| py::normpath(m))
            .find(|m| b.tree.entries().contains_key(m))
        else {
            return fail(format!(
                "cargo {} --manifest-path {given} names no tracked manifest",
                call.sub
            ));
        };
        let Some(root) = workspace_of(b, &py::dirname(&found)) else {
            return fail(format!("{found} is in no workspace with a lock"));
        };
        let ws = &b.spaces[&root];
        let pairs: Vec<(String, String)> = if !call.packages.is_empty() {
            call.packages
                .iter()
                .flat_map(|name| ws.find(name))
                .map(|k| (root.clone(), k))
                .collect()
        } else {
            let name = lane_graph::package_name(b.tree.text(&found)?.unwrap_or_default());
            let keys = match name {
                Some(name) if !call.whole => ws.find(&name),
                _ => ws.members.clone(),
            };
            keys.into_iter().map(|k| (root.clone(), k)).collect()
        };
        if pairs.is_empty() {
            return fail(format!("{found} builds no package of {root}/Cargo.lock"));
        }
        return Ok((pairs, vec![], String::new()));
    }
    if !call.packages.is_empty() {
        // In a directory of a workspace that has the package, cargo builds it there; elsewhere the
        // package is read where it is a member.
        let here = cwd.as_ref().and_then(|c| workspace_of(b, c));
        let mut pairs = Vec::new();
        let mut missing: Vec<&str> = Vec::new();
        for name in &call.packages {
            let mut got: Vec<(String, String)> = match &here {
                Some(h) => {
                    let ws = &b.spaces[h];
                    ws.find(name)
                        .into_iter()
                        .filter(|k| ws.packages[k].source.is_empty())
                        .map(|k| (h.clone(), k))
                        .collect()
                }
                None => vec![],
            };
            if got.is_empty() {
                got = lane_graph::resolve(&b.spaces, name);
            }
            if got.is_empty() {
                missing.push(name);
            }
            pairs.extend(got);
        }
        if !missing.is_empty() {
            return fail(format!(
                "cargo {} -p {}: no workspace has the package",
                call.sub,
                missing.join(", ")
            ));
        }
        return Ok((pairs, vec![], String::new()));
    }
    let Some(cwd) = cwd else {
        return fail(format!(
            "cargo {} with no package and no directory this reader can see",
            call.sub
        ));
    };
    if let Some(link) = in_gitlink(b, &cwd) {
        return Ok((vec![], vec![link], String::new()));
    }
    let Some(root) = workspace_of(b, &cwd) else {
        return fail(format!(
            "cargo {} in {cwd}, which is in no workspace with a lock",
            call.sub
        ));
    };
    let ws = &b.spaces[&root];
    let place = manifest_dir(b, &cwd, &root);
    if place == root || call.whole {
        return Ok((
            ws.members
                .iter()
                .map(|k| (root.clone(), k.clone()))
                .collect(),
            vec![],
            String::new(),
        ));
    }
    let name = lane_graph::package_name(
        b.tree
            .text(&format!("{place}/Cargo.toml"))?
            .unwrap_or_default(),
    );
    let pairs: Vec<(String, String)> = match name {
        Some(name) if !name.is_empty() => ws
            .find(&name)
            .into_iter()
            .map(|k| (root.clone(), k))
            .collect(),
        _ => vec![],
    };
    if pairs.is_empty() {
        return fail(format!(
            "cargo {} in {cwd}, which is no package of {}",
            call.sub,
            if root.is_empty() { "." } else { &root }
        ));
    }
    Ok((pairs, vec![], String::new()))
}

fn hosted(tree: &Corpus) -> Result<IndexMap<String, Hosted>, Error> {
    let mut docs = Vec::new();
    for path in runci_plan::HOSTED_WORKFLOWS {
        let Some(text) = tree.text(path)? else {
            continue;
        };
        match yaml::safe_load(text) {
            Ok(doc) => docs.push(if doc.truthy() { doc } else { Y::Map(vec![]) }),
            Err(err) => {
                return Err(digest_error(format!(
                    "{path} at {} does not parse: {err}",
                    short(commit_of(tree))
                )))
            }
        }
    }
    if docs.is_empty() {
        return Err(digest_error(format!(
            "no hosted workflow ({}) at {}",
            runci_plan::HOSTED_WORKFLOWS.join(", "),
            short(commit_of(tree))
        )));
    }
    runci_plan::hosted_runs(&docs).map_err(|e| Error::Uncaught(format!("ValueError: {e}")))
}

/// `runci_plan.tree_image` of the tree's bx.toml.
fn tree_image(tree: &Corpus) -> Result<Option<J>, Error> {
    runci_plan::tree_image(tree.text(BX_TOML)?.unwrap_or_default())
        .map_err(|e| Error::Uncaught(format!("ValueError: {e}")))
}

/// `_locked_image`: the line of the tree's lock that a unit's `image` selects, as the tree holds
/// it; empty when the lock has none, and the unit then runs on the machine.
fn locked_image(tree: &Corpus, image: &J) -> Result<String, Error> {
    let lock = image.get("lock").and_then(J::as_str).unwrap_or_default();
    let select: Vec<String> = match image.get("select") {
        Some(J::List(words)) => words
            .iter()
            .filter_map(J::as_str)
            .map(str::to_string)
            .collect(),
        _ => vec![],
    };
    let line = image_lock::select_line(tree.text(lock)?.unwrap_or_default(), &select)
        .map_err(|e| Error::Uncaught(format!("ValueError: {e}")))?;
    Ok(line.map_or_else(String::new, |ln| ln.columns.join(" ")))
}

fn env_json(env: &Env) -> J {
    J::Dict(
        env.iter()
            .map(|(k, v)| (k.clone(), J::s(v.clone())))
            .collect(),
    )
}

fn os_error_name(err: &std::io::Error) -> &'static str {
    match err.kind() {
        std::io::ErrorKind::NotFound => "FileNotFoundError",
        std::io::ErrorKind::PermissionDenied => "PermissionError",
        _ => "OSError",
    }
}

/// `_ask`: a program's stdout, or `unavailable: ...` when it does not answer; never an install.
fn ask(argv: &[String]) -> String {
    let child = Command::new(&argv[0])
        .args(&argv[1..])
        .env("RUSTUP_AUTO_INSTALL", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => return format!("unavailable: {}", os_error_name(&err)),
    };
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut out);
            }
            out
        })
    };
    let stdout = drain(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let stderr = drain(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return "unavailable: TimeoutExpired".into();
            }
            Err(err) => return format!("unavailable: {}", os_error_name(&err)),
        }
    };
    let out = stdout.join().unwrap_or_default();
    let _ = stderr.join();
    if !status.success() {
        use std::os::unix::process::ExitStatusExt;
        let rc = status.code().or(status.signal().map(|s| -s)).unwrap_or(-1);
        return format!("unavailable: rc={rc}");
    }
    py::strip(&py::universal_newlines(&py::decode_replace(&out))).to_string()
}

fn bytes_strip(data: &[u8]) -> &[u8] {
    let ws = |c: &u8| b" \t\n\r\x0b\x0c".contains(c);
    let start = data.iter().position(|c| !ws(c)).unwrap_or(data.len());
    let end = data.iter().rposition(|c| !ws(c)).map_or(start, |e| e + 1);
    &data[start..end.max(start)]
}

/// Unpacks `commit` of `root` into a new temporary directory (`git archive` through tar).
fn unpack(root: &Path, commit: &str) -> Result<TempDir, Error> {
    let tmp =
        TempDir::new("wz-lane-digest-").map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
    let data = git(root, &["archive", "--format=tar", commit])?;
    let mut tar = Command::new("tar")
        .arg("-x")
        .arg("-f")
        .arg("-")
        .arg("-C")
        .arg(&tmp.path)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| Error::Uncaught(format!("tar: {e}")))?;
    tar.stdin
        .take()
        .expect("piped")
        .write_all(&data)
        .map_err(|e| Error::Uncaught(format!("tar: {e}")))?;
    let done = tar
        .wait_with_output()
        .map_err(|e| Error::Uncaught(format!("tar: {e}")))?;
    if !done.status.success() {
        return Err(Error::Uncaught(format!(
            "tar: {}",
            py::strip(&py::decode_replace(&done.stderr))
        )));
    }
    Ok(tmp)
}

/// `own_parting`: of `parted`, the lanes the dispatch script `text` parts itself, a lane of its
/// table whose function reads the lane's part key. A lane it does not part is planned whole in it.
pub fn own_parting(text: &str, parted: &Parted) -> Parted {
    let bodies = runci_plan::lane_bodies(text);
    parted
        .iter()
        .filter(|(lane, (key, _))| {
            bodies
                .get(*lane)
                .is_some_and(|body| body.contains(&format!("${{{key}")))
        })
        .map(|(lane, entry)| (lane.clone(), entry.clone()))
        .collect()
}

/// The tables the planner runs with when no selftest overrides them.
fn planner_tables(tables: &Tables) -> runci_plan::LaneTables {
    let own = runci_plan::LaneTables::planner();
    runci_plan::LaneTables {
        commands: tables.commands.clone().unwrap_or(own.commands),
        packages: tables.packages.clone().unwrap_or(own.packages),
        parted: tables.parted.clone().unwrap_or(own.parted),
        tools: tables.tools.clone().unwrap_or(own.tools),
        modules: tables.modules.clone().unwrap_or(own.modules),
        resources: own.resources,
        listed: own.listed,
        mem_by_part: own.mem_by_part,
        image: own.image,
    }
}

/// One reading of a text by [`Digester::walk`]: the text, the directory of its file, its kind,
/// its path, the options its call sites pass, the names its importers use, the text whose
/// reading queued this one or "", and for a shell text the path of the script whose shell runs
/// it ([`Space`]), "" for its own.
type Queued = (
    Rc<str>,
    String,
    &'static str,
    String,
    Runs,
    Names,
    String,
    String,
);

/// One step a reading of a text takes into a walk's reach ([`Digester::read_text`]).
enum Step {
    /// it asks cargo about the graph
    Graph,
    /// it runs `cargo fmt` in a workspace this reader cannot tell
    Formats,
    /// it builds these (workspace, package key) pairs, in these gitlinks, asking this of each
    Builds(Vec<(String, String)>, Vec<String>, lane_graph::Ask, bool),
    Unresolved(String),
    Environ(String),
    /// it runs this gate through the wrapper, of its selftest alone or not
    Gate(String, bool),
    /// it names these files, directories and gitlinks
    Named(Named),
    /// it runs the dispatch script
    RunsRunci,
    /// it runs this script, read in these modes
    Runs {
        path: String,
        text: Rc<str>,
        sub: &'static str,
        mode: Runs,
    },
    /// it imports this module and uses these of its names
    Imports {
        path: String,
        names: BTreeSet<String>,
        sub: &'static str,
    },
    /// it holds a cargo call a function's parameters decide
    Given,
    /// it sources these shell scripts into the shell that runs it
    Sources(BTreeSet<String>),
    /// what it hands to other texts to read ([`note_reads`])
    Reads(ReadFacts),
}

/// A text a walk reads, by the commit of its tree, its kind, its file's directory, the place it
/// is read from, the text, and the modes or names it is read for.
type TextKey = (
    String,
    &'static str,
    String,
    String,
    Rc<str>,
    Runs,
    Names,
    bool,
);

/// What the builds ask of each package they name, by workspace.
type BuildAsks = IndexMap<String, BTreeMap<String, lane_graph::Ask>>;

/// A set of builds of a tree, by the commit, each workspace's package keys and what is asked of
/// each.
type BuildsKey = (
    String,
    BTreeMap<String, BTreeSet<String>>,
    BTreeMap<String, BTreeMap<String, lane_graph::Ask>>,
);

/// What a lane's builds read of a tree ([`Digester::built`]).
struct Built {
    /// each file a build reads, the ones `test_free` leaves out among them
    files: BTreeSet<String>,
    links: IndexMap<String, String>,
    lock: BTreeSet<String>,
    /// the files the builds read only as tests of a dependency
    dropped: BTreeSet<String>,
    /// what `test_free` lists a file with in place of its blob
    views: BTreeMap<String, String>,
}

/// What a run reaches of a tree, before it is listed ([`Digester::run_record`]).
struct RunPaths {
    /// each file whose text the run reads
    files: BTreeSet<String>,
    links: IndexMap<String, String>,
    /// each path that decides the targets cargo discovers, read for being there
    present: BTreeSet<String>,
}

/// The files, gitlinks and paths read for being there of what `r` reached at `b`: the files
/// under each directory it names among them.
fn run_paths(b: &Base, r: &Reach) -> RunPaths {
    let tree = &b.tree;
    let mut files = r.files.clone();
    let mut links = r.links.clone();
    for d in &r.named_dirs {
        for p in tree.under(d) {
            if let Some(c) = b.gitlinks.get(&p) {
                links.insert(p, c.clone());
            } else {
                files.insert(p);
            }
        }
    }
    let mut present: BTreeSet<String> = BTreeSet::new();
    if r.reads_graph {
        let (graph_paths, graph_links) = lane_graph::manifest_inputs(tree);
        // A path that decides which targets cargo discovers is read for being there, not for
        // what it holds: a line of a crate's `src/lib.rs` leaves the graph as it was.
        present = graph_paths
            .iter()
            .filter(|p| !files.contains(*p) && !lane_graph::graph_file(p))
            .cloned()
            .collect();
        files.extend(graph_paths.into_iter().filter(|p| !present.contains(p)));
        links.extend(graph_links);
    }
    if r.formats {
        let (format_paths, format_links) = lane_graph::format_inputs(tree);
        files.extend(format_paths);
        links.extend(format_links);
    }
    RunPaths {
        files,
        links,
        present,
    }
}

/// `_Reach`: what a walk of texts from their seeds reached ([`Digester::walk`]).
#[derive(Default)]
struct Reach {
    scripts: IndexMap<String, String>,
    files: BTreeSet<String>,
    links: IndexMap<String, String>,
    named_dirs: BTreeSet<String>,
    builds: IndexMap<String, BTreeSet<String>>,
    /// what the builds ask of each package they name ([`lane_graph::Ask`])
    asks: BuildAsks,
    /// the targets whose tests each `cargo test` runs ([`record_tests`])
    tested: Tested,
    unresolved: Vec<String>,
    /// why the dispatch script is an input whole
    whole: Vec<String>,
    /// whether a text names the dispatch script as a script it runs, not only one it reads
    runs_runci: bool,
    reads_graph: bool,
    /// Whether a text runs `cargo fmt` in a workspace this reader cannot tell
    /// ([`lane_graph::format_inputs`]).
    formats: bool,
    /// What a python text reads of the environment that a program's key does not hold: a lane
    /// does not read it (its env is its unit's), a program's run is keyed by none of it.
    environ: Vec<String>,
    /// Each gate a shell text runs through the wrapper, and why a plan has no declaration of what
    /// a run of it reads (None where its port declares one, which the reach holds).
    gates: IndexMap<String, Option<String>>,
    /// Each gate run read, by the gate and whether it runs the selftest alone.
    gate_runs: HashSet<(String, bool)>,
    /// The modes each script has been read in, keyed by the path and whether it is read as the
    /// planner's code, which names no input: a module the planner and a lane's script both
    /// import is read for each.
    modes_read: IndexMap<(String, bool), Runs>,
    /// The names each module imported and not run has been read for.
    names_read: IndexMap<(String, bool), BTreeSet<String>>,
    /// What made each file and directory an input, by the path: each reading that names it.
    named_by: BTreeMap<String, BTreeSet<Reading>>,
    /// The readings that ask cargo about the graph.
    graph_by: BTreeSet<Reading>,
    /// The readings that run `cargo fmt` in a workspace this reader cannot tell.
    format_by: BTreeSet<Reading>,
    /// The text that first ran, imported or declared each text the walk read for what it names
    /// (not as the planner's code, which names nothing).
    via: IndexMap<String, String>,
    /// Each shell's function table, by the path of the script it runs ([`Space`]).
    spaces: IndexMap<String, Space>,
    /// Each library a shell sources and splits: what of it a shell reached, its functions' names
    /// and "" for its top; it is keyed by those ([`key_libraries`]).
    libraries: IndexMap<String, BTreeSet<String>>,
    /// What a python text names that waits for another text's verdict ([`note_reads`]): its
    /// conditions, what it names, the text's path and its reading.
    pending: Vec<(KeyedConds, Named, String, Reading)>,
    /// Of each (module path, top-level name), each importer's verdict on it.
    exports_in: IndexMap<(String, String), Vec<KeyedConds>>,
    /// Of each (module path, function, slot), the function's verdict on what it is given.
    params: IndexMap<(String, String, Slot), Vec<KeyedConds>>,
}

/// `_Space`: one shell's function table: the definitions of the script it runs and of each
/// library a text it reads sources, which of them the texts it read reach by name, and those
/// texts, which hold every call of a function that runs.
#[derive(Default)]
struct Space {
    /// whether a caller runs the script as a program, which may hand it a function's name to run
    /// as a word its texts do not spell ([`expanded_command_re`])
    program: bool,
    /// each function by name: the (path, definition) of each text that defines it
    defs: IndexMap<String, Vec<(String, Rc<str>)>>,
    reached: BTreeSet<String>,
    spelled: BTreeSet<String>,
    /// the texts a word of the texts glues an expansion onto ([`glued_prefixes`]): a function
    /// whose name starts with one may be called
    prefixes: BTreeSet<String>,
    libraries: BTreeSet<String>,
    texts: Vec<Rc<str>>,
    /// whether a text may call a function by a name it does not spell: every one is reached
    everything: bool,
    /// the texts whose cargo calls a function's parameters decide, read with the words its calls
    /// give ([`given_sites`], [`given_texts`]) once every text that may call it is read
    positional: Vec<Rc<str>>,
}

/// `_key_libraries`: each library of `r.libraries` keyed by what its shells reached of it:
/// "defs:" and SHA-256 over the digest of its top and of each function reached, as `spec.runci`
/// keys the dispatch script; one a text also runs as a program is read whole and keeps its blob.
fn key_libraries(
    tree: &Corpus,
    r: &mut Reach,
    cache: &mut HashMap<Rc<str>, Option<Rc<ShellDefs>>>,
) -> Result<(), Error> {
    let mut paths: Vec<(String, BTreeSet<String>)> = r
        .libraries
        .iter()
        .map(|(p, n)| (p.clone(), n.clone()))
        .collect();
    paths.sort();
    for (path, names) in paths {
        let text: Rc<str> = Rc::from(tree.text(&path)?.unwrap_or_default());
        let Some(parsed) = library(cache, &text) else {
            continue;
        };
        if r.modes_read.contains_key(&(path.clone(), false)) {
            continue;
        }
        let defs = names
            .iter()
            .filter(|n| !n.is_empty())
            .map(|n| J::strs([n.clone(), sha(parsed.funcs[n].as_bytes())]))
            .collect();
        let view = J::Dict(vec![
            ("top".into(), J::s(sha(parsed.top.as_bytes()))),
            ("defs".into(), J::List(defs)),
        ]);
        r.scripts
            .insert(path, format!("defs:{}", sha(canon(&view).as_bytes())));
    }
    Ok(())
}

/// `library`: a sourced shell text's definitions, None for one that does not split: that one is
/// read whole. Once per text.
fn library(
    cache: &mut HashMap<Rc<str>, Option<Rc<ShellDefs>>>,
    text: &Rc<str>,
) -> Option<Rc<ShellDefs>> {
    cache
        .entry(text.clone())
        .or_insert_with(|| runci_plan::parse_runci(text).ok().map(Rc::new))
        .clone()
}

/// `_every_package`: what a cargo call whose words do not say what it builds can build, run
/// from any directory: every member of every workspace with a lock, whose closures hold what else
/// of the tree a package reaches, and every submodule, where a manifest a computed word names may
/// be. ((the workspace, package key) pairs, the submodule gitlinks).
fn every_package(b: &Base) -> (Vec<(String, String)>, Vec<String>) {
    let mut roots: Vec<&String> = b.spaces.keys().collect();
    roots.sort();
    let pairs = roots
        .into_iter()
        .flat_map(|root| {
            b.spaces[root]
                .members
                .iter()
                .map(move |key| (root.clone(), key.clone()))
        })
        .collect();
    let mut links: Vec<String> = b.gitlinks.keys().cloned().collect();
    links.sort();
    (pairs, links)
}

/// `_Reach.build`: the packages a cargo call builds, and what the call asks of each, merged with
/// what every other call asks of it.
fn record_builds(
    got: Vec<(String, String)>,
    ask: &lane_graph::Ask,
    builds: &mut IndexMap<String, BTreeSet<String>>,
    asks: &mut BuildAsks,
) {
    for (root, key) in got {
        let held = asks.entry(root.clone()).or_default();
        let merged = match held.get(&key) {
            Some(before) => lane_graph::merge_asks(before, ask),
            None => ask.clone(),
        };
        held.insert(key.clone(), merged);
        builds.entry(root).or_default().insert(key);
    }
}

/// `_Reach.build` of a `cargo test`: the targets whose tests it runs of each package it builds,
/// merged with every other's (none, every target, absorbs).
fn record_tests(got: &[(String, String)], ask: &lane_graph::Ask, tested: &mut Tested) {
    for pair in got {
        let merged = match (tested.get(pair), &ask.targets) {
            (None, t) => t.clone(),
            (Some(Some(was)), Some(t)) => Some(was.union(t).cloned().collect()),
            _ => None,
        };
        tested.insert(pair.clone(), merged);
    }
}

/// `_PROGRAM_ENVIRON`: the variables of this process's environment a program's run is keyed
/// by, the tree's own and the toolchain's, in order of their names.
fn program_environ() -> Env {
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)))
        .filter(|(k, _)| pyrefs::keyed_variable(k))
        .collect();
    vars.sort();
    vars.into_iter().collect()
}

/// What `python_refs` reads a text by: the text, and the modes and the names it is read for.
/// `_CrateReach`: what every part of one crate of a lane of [`runci_plan::INPUT_PARTED`] reads
/// alike: of the whole lane's files, those of the crate's closure and those outside every local
/// package, the closure's gitlinks and lock, the crate's own sources under `src/` and what each
/// of them says.
struct CrateReach {
    files: BTreeSet<String>,
    links: IndexMap<String, String>,
    lock: Vec<String>,
    sources: BTreeSet<String>,
    facts: BTreeMap<String, doc_part_sources::Facts>,
}

/// `_LegReach`: what the build of a leg's package reads, the package's own tests run: the files
/// it compiles and the ones those name, what it lists a dependency's source with in place of its
/// blob ([`lane_graph::test_free`]), its gitlinks and its lock entries. `sources` are the Rust
/// sources among them of each package the form compiles, by its key, and `named` those a source
/// names ([`lane_graph::named_sources`]): what [`lane_graph::gated_off`] narrows by the features.
struct LegReach {
    files: BTreeSet<String>,
    views: BTreeMap<String, String>,
    links: BTreeSet<String>,
    lock: Vec<String>,
    sources: BTreeMap<String, Vec<String>>,
    named: BTreeSet<String>,
}

impl LegReach {
    fn bytes(&self) -> usize {
        bytes_of(&self.files)
            + bytes_of(self.views.iter().flat_map(|(p, v)| [p, v]))
            + bytes_of(&self.links)
            + bytes_of(&self.lock)
            + bytes_of(self.sources.iter().flat_map(|(k, s)| s.iter().chain([k])))
            + bytes_of(&self.named)
    }
}

/// `_GATED_OFF`'s key: a [`LegReach`]'s, a package of it and those of its features on that some
/// source of it asks for.
type GatedKey = (String, String, BTreeSet<String>);

/// The bytes of [`LegReach`]s a digester holds: those of the legs of one package, which are asked
/// one after another.
const LEG_REACH_BYTES: usize = 32 << 20;
/// The bytes of what [`lane_graph::gated_off`] left out of their packages.
const GATED_OFF_BYTES: usize = 4 << 20;

/// The legs of a table, those of each part ([`row_table::legs_by_part`]).
type LegTable = Result<HashMap<String, Vec<row_table::Leg>>, String>;

/// `_legs`: the legs of the table of legs `text` is, or why it is none.
fn legs_of(text: &str) -> LegTable {
    row_table::parse(text)
        .and_then(|t| row_table::legs(&t))
        .and_then(row_table::legs_by_part)
}

/// `_leg_ask`: what a leg asks of its package: every feature token of its row, and the default
/// set unless the token `-default` leaves it out. A token `@env:` is no feature.
fn leg_ask(leg: &row_table::Leg) -> lane_graph::Ask {
    let features = leg
        .tokens
        .iter()
        .filter(|t| *t != "-default" && !t.starts_with("@env:"))
        .cloned()
        .collect();
    lane_graph::Ask {
        features: Some(features),
        default: !leg.tokens.iter().any(|t| t == "-default"),
        targets: None,
        dev: true,
    }
}

/// The directories of the local packages of a tree's workspaces.
fn local_dirs(b: &Base) -> HashSet<&str> {
    b.spaces
        .values()
        .flat_map(|space| space.packages.values())
        .filter(|p| p.source.is_empty())
        .flat_map(|p| p.dirs.iter().map(String::as_str))
        .collect()
}

/// `_locally`: whether a path is a local package's, one of `dirs` or below one.
fn locally(dirs: &HashSet<&str>, path: &str) -> bool {
    dirs.contains(path)
        || path
            .match_indices('/')
            .any(|(at, _)| at > 0 && dirs.contains(&path[..at]))
}

type RefsKey = (String, Option<Vec<String>>, Option<Vec<String>>);

/// Where a digester's time goes: for each step, how many times it ran and its time, each time
/// counted whole (a step inside another counts in both). A clone shares the count, so a reading
/// stopped past its limit can still say where its time went.
#[derive(Clone, Debug, Default)]
pub struct Spent(Arc<Mutex<BTreeMap<&'static str, (u64, Duration)>>>);

impl Spent {
    fn add(&self, step: &'static str, since: Instant) {
        let mut steps = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let slot = steps.entry(step).or_default();
        slot.0 += 1;
        slot.1 += since.elapsed();
    }

    /// One line: each step, its runs and its seconds, the longest first.
    pub fn line(&self) -> String {
        let steps = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let mut steps: Vec<(&&'static str, &(u64, Duration))> = steps.iter().collect();
        steps.sort_by_key(|step| std::cmp::Reverse(step.1 .1));
        steps
            .iter()
            .map(|(step, (runs, took))| format!("{step} {runs}x {:.1}s", took.as_secs_f64()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The digest of one checkout's trees, with the Python module's caches.
pub struct Digester {
    pub root: PathBuf,
    /// where its time has gone
    pub spent: Spent,
    bases: HashMap<String, Rc<Base>>,
    analyses: HashMap<(String, String, String, Option<String>), Rc<Analysis>>,
    /// `_NARROWED`: each part's analysis of a lane of [`runci_plan::INPUT_PARTED`], by (commit,
    /// lane, entry, part), never carried to another commit
    narrowed: HashMap<(String, String, String, String), Rc<Analysis>>,
    /// `_CRATE_REACH`: what every part of one crate reads alike, by (commit, lane, entry, crate)
    crate_reach: HashMap<(String, String, String, String), Rc<CrateReach>>,
    /// `_LEG_REACH`: what the build of a leg reads, by the hash of the commit, workspace root,
    /// package and packages the leg's form compiles
    leg_reach: Bounded<String, Rc<LegReach>>,
    /// `_GATED_OFF`: what [`lane_graph::gated_off`] leaves out of a package of a [`LegReach`]
    gated_off: Bounded<GatedKey, Rc<BTreeSet<String>>>,
    /// the legs of a table of legs, or why it is none, by (commit, table)
    legs: HashMap<(String, String), Rc<LegTable>>,
    asks: HashMap<String, IndexMap<String, Asks>>,
    machine: HashMap<Option<String>, Machine>,
    refs: HashMap<RefsKey, Option<Rc<PyRefs>>>,
    options: HashMap<String, Option<PyOptions>>,
    /// `_reached_code` of each text, runs and names asked: every lane reads the planner alike.
    reached: HashMap<ReachedKey, Option<String>>,
    /// the commit each full object id names
    commits: HashMap<String, String>,
    /// the planner's units of each tree, by its commit and the tables it was planned under
    plans: Vec<(String, runci_plan::LaneTables, Rc<Vec<J>>)>,
    /// each text a walk read, by [`TextKey`]
    texts: HashMap<TextKey, Rc<Vec<Step>>>,
    /// each blob a walk decoded, by its object id
    decoded: HashMap<String, Rc<str>>,
    /// each sourced shell text's definitions ([`library`])
    shell_libraries: HashMap<Rc<str>, Option<Rc<ShellDefs>>>,
    /// what each set of builds reads, by the commit and the builds
    built: HashMap<BuildsKey, Rc<Built>>,
    scans: lane_graph::Scans,
    /// what each source and manifest may name, for [`lane_graph::named_reach`]
    places: lane_graph::PlaceCache,
    /// `UNKEYED`: why each program `program_record` gave no key has none, by (path, argv, cwd).
    pub unkeyed: HashMap<(String, Vec<String>, String), String>,
    /// `formal_units.LAY`: how a commit's product is laid, bx's own unless a test gives another
    pub product_lay: Rc<formal_units::Lay>,
    /// `PRODUCT_STORE`: where the products read are kept by their key, None to keep none
    pub product_store: Option<PathBuf>,
    /// `formal_units._AT`: the units of each product read, by its key (`product_key`)
    products: HashMap<String, Rc<Result<Vec<formal_units::Unit>, formal_units::Refused>>>,
}

impl Digester {
    pub fn new(root: &Path) -> Digester {
        Digester {
            root: root.to_path_buf(),
            bases: HashMap::new(),
            analyses: HashMap::new(),
            narrowed: HashMap::new(),
            crate_reach: HashMap::new(),
            leg_reach: Bounded::new(LEG_REACH_BYTES),
            gated_off: Bounded::new(GATED_OFF_BYTES),
            legs: HashMap::new(),
            asks: HashMap::new(),
            machine: HashMap::new(),
            refs: HashMap::new(),
            options: HashMap::new(),
            reached: HashMap::new(),
            commits: HashMap::new(),
            plans: Vec::new(),
            texts: HashMap::new(),
            decoded: HashMap::new(),
            shell_libraries: HashMap::new(),
            built: HashMap::new(),
            scans: HashMap::new(),
            places: HashMap::new(),
            unkeyed: HashMap::new(),
            spent: Spent::default(),
            product_lay: Rc::new(formal_units::bx_product),
            product_store: formal_units::default_store(root),
            products: HashMap::new(),
        }
    }

    /// The commit `rev` names. A full object id names one commit for good, so it is asked of git
    /// once; a ref may move, so it is asked each time.
    fn commit(&mut self, rev: &str) -> Result<String, Error> {
        if let Some(found) = self.commits.get(rev) {
            return Ok(found.clone());
        }
        let commit = git_line(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        if object_id(rev) {
            self.commits.insert(rev.to_string(), commit.clone());
        }
        Ok(commit)
    }

    /// `context`: the tree of `rev` read once; with `decls_from`, a lane the tree does not declare
    /// is declared by that tree's entry.
    pub fn context(&mut self, rev: &str, decls_from: Option<&str>) -> Result<Ctx, Error> {
        let since = Instant::now();
        let got = self.context_now(rev, decls_from);
        self.spent.add("context", since);
        got
    }

    fn context_now(&mut self, rev: &str, decls_from: Option<&str>) -> Result<Ctx, Error> {
        let commit = self.commit(rev)?;
        let base = match self.bases.get(&commit) {
            Some(base) => base.clone(),
            None => {
                let since = Instant::now();
                let base = Rc::new(self.read_context(rev, &commit)?);
                self.spent.add("context read", since);
                self.bases.insert(commit.clone(), base.clone());
                base
            }
        };
        let mut ctx = Ctx {
            decls: base.decls.clone(),
            base,
            borrowed: BTreeSet::new(),
        };
        if let Some(from) = decls_from {
            let lender = self.context(from, None)?;
            let lent: Vec<(String, LaneDecl)> = lender
                .decls
                .iter()
                .filter(|(lane, _)| !ctx.decls.contains_key(*lane))
                .map(|(l, e)| (l.clone(), e.clone()))
                .collect();
            ctx.borrowed = lent.iter().map(|(l, _)| l.clone()).collect();
            ctx.decls.extend(lent);
        }
        Ok(ctx)
    }

    fn read_context(&self, rev: &str, commit: &str) -> Result<Base, Error> {
        self.base_of(Corpus::commit(&self.root, commit)?, rev)
    }

    /// The work tree of the checkout at the root as the disk holds it, each path of the index
    /// ([`Corpus::work_tree`]), under the declaration it holds: what a plan whose key holds the
    /// files and no commit reads (bx RFC 0020, 3.1). Read once; [`WORK_TREE`] names it.
    pub fn work_tree_context(&mut self) -> Result<Ctx, Error> {
        let base = match self.bases.get(WORK_TREE) {
            Some(base) => base.clone(),
            None => {
                let tree = Corpus::work_tree(&self.root)?;
                let base = Rc::new(self.base_of(tree, "the work tree")?);
                self.bases.insert(WORK_TREE.to_string(), base.clone());
                base
            }
        };
        Ok(Ctx {
            decls: base.decls.clone(),
            base,
            borrowed: BTreeSet::new(),
        })
    }

    /// The tree `tree`, read as `at` names it, with what the dispatch script and the declarations
    /// in it say.
    fn base_of(&self, tree: Corpus, at: &str) -> Result<Base, Error> {
        let Some(text) = tree.text(RUNCI)?.map(str::to_string) else {
            return Err(digest_error(format!("{RUNCI} is not in the tree of {at}")));
        };
        // A dispatch script that does not split is no key of any lane: bash cannot run it either.
        let (funcs, preamble) = match runci_plan::parse_runci(&text) {
            Ok(defs) => (defs.funcs, defs.top),
            Err(err) => {
                return Err(digest_error(format!(
                "{RUNCI} at {} does not parse ({}): no lane of it can run, so none has a digest",
                short(commit_of(&tree)),
                err.0
            )))
            }
        };
        let dispatch = runci_plan::dispatch_re()
            .finditer(&text)
            .iter()
            .map(|m| (m.g(1).to_string(), m.g(2).to_string()))
            .collect();
        let (entries, _findings) =
            lane_decl::parse(tree.text(lane_decl::DECL_PATH)?.unwrap_or_default());
        let mut dirs = HashSet::new();
        for path in tree.entries().keys() {
            let parts: Vec<&str> = path.split('/').collect();
            for i in 1..parts.len() {
                dirs.insert(parts[..i].join("/"));
            }
        }
        let hosted = hosted(&tree)?;
        let spaces = lane_graph::read(&tree)?.good;
        let gitlinks = tree.gitlinks();
        let decls = entries.into_iter().map(|e| (e.id.clone(), e)).collect();
        Ok(Base {
            tree,
            text,
            funcs,
            preamble,
            dispatch,
            decls,
            hosted,
            dirs,
            spaces,
            gitlinks,
        })
    }

    fn python_refs(&mut self, text: &str, given: &Names, used: &Names) -> Option<Rc<PyRefs>> {
        let list = |n: &Names| n.as_ref().map(|s| s.iter().cloned().collect::<Vec<_>>());
        let key = (text.to_string(), list(given), list(used));
        if let Some(found) = self.refs.get(&key) {
            return found.clone();
        }
        let since = Instant::now();
        let got = pyrefs::python_refs(text, given.as_ref(), used.as_ref()).map(Rc::new);
        self.spent.add("python_refs", since);
        self.refs.insert(key, got.clone());
        got
    }

    /// `python_runs_refs`: what the runs of a text name together, each run read once.
    fn python_runs_refs(&mut self, text: &str, runs: &Runs, used: &Names) -> Option<Rc<PyRefs>> {
        match runs {
            Some(runs) if used.is_none() && runs.len() > 1 => {
                pyrefs::python_runs_refs(&Some(runs.clone()), used, |given, used| {
                    self.python_refs(text, given, used).map(|r| (*r).clone())
                })
                .map(Rc::new)
            }
            Some(runs) if used.is_none() && runs.len() == 1 => {
                self.python_refs(text, &runs.first().cloned(), used)
            }
            _ => self.python_refs(text, &None, used),
        }
    }

    fn py_options(&mut self, text: &str) -> Option<PyOptions> {
        if let Some(found) = self.options.get(text) {
            return found.clone();
        }
        let since = Instant::now();
        let got = pyrefs::py_options(text);
        self.spent.add("py_options", since);
        self.options.insert(text.to_string(), got.clone());
        got
    }

    /// `names_in`: what a text names, relative to the root or to `base`, its file's directory; in
    /// a script read `whole`, through the paths its own variables hold ([`path_vars`]).
    #[allow(clippy::too_many_arguments)]
    pub fn names_in(
        &mut self,
        b: &Base,
        text: &str,
        base: &str,
        kind: &str,
        runs: &Runs,
        used: &Names,
        whole: bool,
    ) -> Named {
        let mut named = Named::default();
        if kind == "shell" {
            let mut body = executed(text);
            if whole {
                body = expanded(&body, &path_vars(&body));
            }
            let said = said(&body);
            let matched = matched(&body);
            let is_name = |at: usize| !escaped(&body, at, true) && !said[at] && !matched[at];
            for path in shell_paths(&body, base, &is_name) {
                put(b, &mut named, path, true);
            }
            for m in sibling_re().finditer(&body) {
                if is_name(m.start()) {
                    take(b, &mut named, base, m.g(1), true);
                }
            }
            let moves_to = |at: usize| {
                let line = body[..at].rfind('\n').map_or(0, |k| k + 1);
                moves_to_re().search(&body[line..at]).is_some()
            };
            for m in dir_word_re()
                .finditer(&body)
                .into_iter()
                .chain(root_name_re().finditer(&body))
                .chain(globs(&body))
            {
                let at = m.span(1).map_or(m.start(), |s| s.0);
                if is_name(at) && !moves_to(m.start()) {
                    take(b, &mut named, base, m.g(1), true);
                }
            }
            for m in git_pathspec_re().finditer(&body) {
                if !is_name(m.start()) {
                    continue;
                }
                for word in m.g(1).split_whitespace() {
                    let spec = py::strip_chars(word, "\"'");
                    if spec.is_empty()
                        || spec.contains('$')
                        || spec.contains('\x60')
                        || spec.starts_with(':')
                    {
                        continue;
                    }
                    if spec.contains(['*', '?', '[']) {
                        let pattern = if spec.ends_with('/') {
                            spec.to_string()
                        } else {
                            py::normpath(spec)
                        };
                        let matcher = pathspec_regex(&pattern);
                        for path in b.tree.entries().keys() {
                            if matcher.fullmatch(path).is_some() {
                                if b.gitlinks.contains_key(path) {
                                    named.links.insert(path.clone());
                                } else {
                                    named.files.insert(path.clone());
                                }
                            }
                        }
                    } else {
                        let trimmed = spec.trim_end_matches('/');
                        take(
                            b,
                            &mut named,
                            base,
                            if trimmed.is_empty() { spec } else { trimmed },
                            false,
                        );
                    }
                }
            }
            return named;
        }
        let refs = self.python_runs_refs(text, runs, used);
        let Some(refs) = refs else {
            // Not python this reader can parse: read it as a shell text reads, which runs more.
            return self.names_in(b, text, base, "shell", &None, &None, false);
        };
        for module in &refs.imports {
            let candidate = py::join(base, &format!("{module}.py"));
            let names = refs.uses.get(module).cloned().unwrap_or(None);
            for path in places(base, &candidate) {
                if b.tree.entries().contains_key(&path) && !b.gitlinks.contains_key(&path) {
                    let before = named
                        .imported
                        .get(&path)
                        .cloned()
                        .unwrap_or_else(|| Some(BTreeSet::new()));
                    let merged = match (&names, before) {
                        (Some(names), Some(mut set)) => {
                            set.extend(names.iter().cloned());
                            Some(set)
                        }
                        _ => None,
                    };
                    named.imported.insert(path, merged);
                }
            }
        }
        if kind == "python" {
            let unread: IndexMap<(&str, bool), &Conds> = refs
                .unread
                .iter()
                .map(|(p, r, c)| ((p.as_str(), *r), c))
                .collect();
            for (candidate, runs) in &refs.found {
                if !unread.contains_key(&(candidate.as_str(), *runs)) {
                    take(b, &mut named, base, candidate, *runs);
                }
            }
            // What waits for another text's verdict names what it would name read here.
            for ((candidate, runs), conds) in &unread {
                if conds.is_empty() {
                    continue;
                }
                let mut part = Named::default();
                take(b, &mut part, base, candidate, *runs);
                if !(part.scripts.is_empty()
                    && part.files.is_empty()
                    && part.dirs.is_empty()
                    && part.links.is_empty())
                {
                    named.pending.push(((*conds).clone(), part));
                }
            }
        }
        if kind == "code" {
            named.files.clear();
            named.dirs.clear();
            named.links.clear();
        }
        named
    }

    /// What `builds` reads of `b`'s tree, with what `asks` asks of each package; once per tree
    /// and builds, which many lanes share.
    fn built(
        &mut self,
        b: &Base,
        builds: &IndexMap<String, BTreeSet<String>>,
        asks: &BuildAsks,
    ) -> Result<Rc<Built>, Error> {
        let key: BuildsKey = (
            commit_of(&b.tree).to_string(),
            builds
                .iter()
                .map(|(root, keys)| (root.clone(), keys.clone()))
                .collect::<BTreeMap<_, _>>(),
            asks.iter()
                .map(|(root, held)| (root.clone(), held.clone()))
                .collect::<BTreeMap<_, _>>(),
        );
        if let Some(found) = self.built.get(&key) {
            return Ok(found.clone());
        }
        let got = Rc::new(self.build_now(b, builds, &key.2)?);
        self.built.insert(key, got.clone());
        Ok(got)
    }

    /// [`Digester::built`], made and not kept.
    fn build_now(
        &mut self,
        b: &Base,
        builds: &IndexMap<String, BTreeSet<String>>,
        asks: &BTreeMap<String, BTreeMap<String, lane_graph::Ask>>,
    ) -> Result<Built, Error> {
        let tree = &b.tree;
        let since = Instant::now();
        let mut files: BTreeSet<String> = BTreeSet::new();
        let mut links: IndexMap<String, String> = IndexMap::new();
        let mut lock: BTreeSet<String> = BTreeSet::new();
        for (root, keys) in builds.iter().collect::<BTreeMap<_, _>>() {
            let (paths, ws_links, entries) =
                lane_graph::inputs(tree, &b.spaces[root], keys, asks.get(root))?;
            files.extend(paths);
            links.extend(ws_links);
            lock.extend(entries.into_iter().map(|e| format!("{root}: {e}")));
        }
        self.spent.add("built: inputs", since);
        let since = Instant::now();
        let (dropped, views) =
            lane_graph::test_free(tree, &b.spaces, builds, &files, asks, &mut self.scans)?;
        self.spent.add("built: test_free", since);
        Ok(Built {
            files,
            links,
            lock,
            dropped,
            views,
        })
    }

    /// `analyse`: what lane `lane` runs and reads at this tree, once per tree and entry; `part`
    /// counts only for a lane parted by its leg ledger (`runci_plan::LEG_PARTED`).
    pub fn analyse(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: Option<&str>,
    ) -> Result<Rc<Analysis>, Error> {
        let asked = part;
        let part = part.filter(|_| runci_plan::LEG_PARTED.contains(&lane));
        let entry = ctx
            .decls
            .get(lane)
            .map(|e| canon(&lane_decl::canonical(e)))
            .unwrap_or_default();
        let key = (
            commit_of(&ctx.base.tree).to_string(),
            lane.to_string(),
            entry.clone(),
            part.map(str::to_string),
        );
        let whole = match self.analyses.get(&key) {
            Some(found) => found.clone(),
            None => {
                let since = Instant::now();
                let got = Rc::new(self.analyse_now(ctx, lane, part)?);
                self.spent.add("analyse", since);
                self.analyses.insert(key, got.clone());
                got
            }
        };
        let Some(asked) =
            asked.filter(|_| runci_plan::INPUT_PARTED.contains(&lane) && whole.opaque.is_empty())
        else {
            return Ok(whole);
        };
        let key = (
            commit_of(&ctx.base.tree).to_string(),
            lane.to_string(),
            entry,
            asked.to_string(),
        );
        if let Some(found) = self.narrowed.get(&key) {
            return Ok(found.clone());
        }
        let got = Rc::new(self.narrow(ctx, lane, &key.2, asked, &whole)?);
        self.narrowed.insert(key, got.clone());
        Ok(got)
    }

    /// `_crate_reach`: what every part of one crate of a lane of [`runci_plan::INPUT_PARTED`]
    /// reads alike ([`CrateReach`]), with the part's feature, none for a lane of
    /// [`runci_plan::CRATE_PARTED`], whose part is a member alone; an error for a part that is no
    /// `<crate>.<feature>` (no `<crate>` for such a lane) of one member of `crates/`.
    fn crate_reach<'p>(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        entry: &str,
        part: &'p str,
        whole: &Analysis,
    ) -> Result<(Rc<CrateReach>, &'p str), Error> {
        let b = &ctx.base;
        let tree = &b.tree;
        let by_member = runci_plan::CRATE_PARTED.contains(&lane);
        let sep = runci_plan::FEATURE_PART_SEP;
        let (krate, feature) = part.split_once(sep).unwrap_or((part, ""));
        let shaped = if by_member {
            !part.contains(sep)
        } else {
            !feature.is_empty()
        };
        let memo = (
            commit_of(tree).to_string(),
            lane.to_string(),
            entry.to_string(),
            krate.to_string(),
        );
        if shaped {
            if let Some(found) = self.crate_reach.get(&memo) {
                return Ok((found.clone(), feature));
            }
        }
        let found = if shaped && !krate.is_empty() {
            lane_graph::product_package(&b.spaces, krate)
        } else {
            Vec::new()
        };
        let [(root, key)] = found.as_slice() else {
            let shape = if by_member {
                "<crate>"
            } else {
                "<crate>.<feature>"
            };
            return Err(digest_error(format!(
                "lane {lane} at {}: part {part} is no {shape} of one member of crates/",
                short(commit_of(tree))
            )));
        };
        let ws = &b.spaces[root];
        let (reach, reach_links, reach_lock) =
            lane_graph::inputs(tree, ws, &BTreeSet::from([key.clone()]), None)?;
        let owned = local_dirs(b);
        let dirs = &ws.packages[key].dirs;
        let sources: BTreeSet<String> = reach
            .iter()
            .filter(|p| {
                p.ends_with(".rs") && dirs.iter().any(|d| p.starts_with(&format!("{d}/src/")))
            })
            .cloned()
            .collect();
        // A member's part keeps every source, so what each says is never asked.
        let facts = if by_member {
            BTreeMap::new()
        } else {
            let mut texts: Vec<(&str, &str)> = Vec::new();
            for p in &sources {
                texts.push((p.as_str(), tree.text(p)?.unwrap_or_default()));
            }
            doc_part_sources::facts(texts)
        };
        let lock: BTreeSet<String> = reach_lock.iter().map(|e| format!("{root}: {e}")).collect();
        let made = Rc::new(CrateReach {
            files: whole
                .files
                .iter()
                .filter(|p| reach.contains(*p) || !locally(&owned, p))
                .cloned()
                .collect(),
            links: whole
                .links
                .iter()
                .filter(|(p, _)| reach_links.contains_key(*p))
                .map(|(p, c)| (p.clone(), c.clone()))
                .collect(),
            lock: lock.into_iter().collect(),
            sources,
            facts,
        });
        self.crate_reach.insert(memo, made.clone());
        Ok((made, feature))
    }

    /// `_narrow`: the analysis of a part `<crate>.<feature>` of a lane of
    /// [`runci_plan::INPUT_PARTED`], its whole analysis less what the part does not read: of the
    /// files of local packages, the crate's closure, and of the crate's own sources under `src/`,
    /// those [`doc_part_sources::selected`] names for the feature, or every one for a part
    /// `<crate>` of a lane of [`runci_plan::CRATE_PARTED`]; the closure's gitlinks and lock. The
    /// rest of the key is the whole lane's.
    fn narrow(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        entry: &str,
        part: &str,
        whole: &Analysis,
    ) -> Result<Analysis, Error> {
        if runci_plan::LEG_TABLE_PARTED.contains(&lane) {
            return self.leg_narrow(ctx, lane, part, whole);
        }
        if runci_plan::product_of(lane).is_some() {
            return self.unit_narrow(ctx, lane, part, whole);
        }
        if runci_plan::VERIFY_PARTED.contains(&lane) {
            return self.verify_narrow(ctx, lane, part, whole);
        }
        let (krate, feature) = self.crate_reach(ctx, lane, entry, part, whole)?;
        let by_member = runci_plan::CRATE_PARTED.contains(&lane);
        let kept = if by_member {
            krate.sources.clone()
        } else {
            doc_part_sources::selected(&krate.facts, feature)
        };
        let files: BTreeSet<String> = krate
            .files
            .iter()
            .filter(|p| !krate.sources.contains(*p) || kept.contains(*p))
            .cloned()
            .collect();
        Ok(Analysis {
            runci: whole.runci.clone(),
            scripts: whole.scripts.clone(),
            links: krate.links.clone(),
            lock: krate.lock.clone(),
            opaque: whole.opaque.clone(),
            views: whole
                .views
                .iter()
                .filter(|(p, _)| files.contains(*p))
                .map(|(p, v)| (p.clone(), v.clone()))
                .collect(),
            files,
            why: whole.why.clone(),
            via: whole.via.clone(),
        })
    }

    /// `_verify_narrow`: the analysis of a part of a lane of [`runci_plan::VERIFY_PARTED`]:
    /// `<unit>.<crate>`, a run of one crate's tests, or a leg that builds the C library and runs
    /// programs against it, whose name holds no [`runci_plan::FEATURE_PART_SEP`]. Of the files of
    /// local packages it keeps what a test build of its crate reads ([`Digester::leg_reach`]), or of
    /// each package the lane's entry declares for a leg, whichever of them the whole lane lists, and
    /// every file cargo reads a package graph from: a unit's features are resolved when the lane
    /// runs, so no source a feature gates is left out. The rest of the key is the whole lane's. An
    /// error for a part whose crate is no one member of `crates/`, or a leg of a lane that declares
    /// no package.
    fn verify_narrow(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: &str,
        whole: &Analysis,
    ) -> Result<Analysis, Error> {
        let b = &ctx.base;
        let tree = &b.tree;
        let found: BTreeSet<(String, String)> = match part.split_once(runci_plan::FEATURE_PART_SEP)
        {
            Some((unit, krate)) => {
                let found = if unit.is_empty() || krate.is_empty() {
                    Vec::new()
                } else {
                    lane_graph::product_package(&b.spaces, krate)
                };
                if found.len() != 1 {
                    return Err(digest_error(format!(
                            "lane {lane} at {}: part {part} is no <unit>.<crate> of one member of crates/",
                            short(commit_of(tree))
                        )));
                }
                found.into_iter().collect()
            }
            None => {
                let found: BTreeSet<(String, String)> = ctx
                    .decls
                    .get(lane)
                    .into_iter()
                    .flat_map(|e| &e.packages)
                    .flat_map(|spec| lane_graph::resolve(&b.spaces, spec))
                    .collect();
                if found.is_empty() {
                    return Err(digest_error(format!(
                            "lane {lane} at {}: part {part} reads the packages the lane's entry declares, and it declares none",
                            short(commit_of(tree))
                        )));
                }
                found
            }
        };
        let mut reaches = Vec::new();
        for (root, key) in &found {
            reaches.push(self.leg_reach(b, root, key, lane_graph::every_feature())?.0);
        }
        let owned = local_dirs(b);
        let mut files: BTreeSet<String> = whole
            .files
            .iter()
            .filter(|p| lane_graph::graph_file(p) || !locally(&owned, p))
            .cloned()
            .collect();
        let mut views = whole.views.clone();
        views.retain(|p, _| files.contains(p));
        let mut links = whole.links.clone();
        let commits = tree.gitlinks();
        for reach in &reaches {
            files.extend(reach.files.iter().cloned());
            for p in &reach.links {
                if let Some(commit) = commits.get(p) {
                    links.insert(p.clone(), commit.clone());
                }
            }
        }
        for p in &files {
            if views.contains_key(p) {
                continue;
            }
            // A file one build reads whole is listed whole, whatever another one's view of it.
            let mut held = reaches
                .iter()
                .filter(|r| r.files.contains(p))
                .map(|r| r.views.get(p));
            if let Some(Some(first)) = held.next() {
                if held.all(|view| view.is_some()) {
                    views.insert(p.clone(), first.clone());
                }
            }
        }
        let lock: BTreeSet<&String> = reaches.iter().flat_map(|r| &r.lock).collect();
        Ok(Analysis {
            runci: whole.runci.clone(),
            scripts: whole.scripts.clone(),
            links,
            lock: lock.into_iter().cloned().collect(),
            opaque: whole.opaque.clone(),
            views,
            files,
            why: whole.why.clone(),
            via: whole.via.clone(),
        })
    }

    /// `_leg_reach`: (the [`LegReach`] of a test of the package `key` in the form `ask`: the
    /// packages that form compiles ([`lane_graph::feature_sets`]), a dependency without its tests,
    /// and what they name outside themselves, a run-time read a test declares among it; the
    /// sources of those packages the form's features leave out, [`lane_graph::gated_off`]).
    fn leg_reach(
        &mut self,
        b: &Base,
        root: &str,
        key: &str,
        ask: lane_graph::Ask,
    ) -> Result<(Rc<LegReach>, BTreeSet<String>), Error> {
        let tree = &b.tree;
        let asks = BTreeMap::from([(key.to_string(), ask)]);
        let sets = lane_graph::feature_sets(tree, &b.spaces[root], &asks)?;
        let named: Vec<&str> = [commit_of(tree), root, key]
            .into_iter()
            .chain(sets.keys().map(String::as_str))
            .collect();
        let memo = sha(named.join("\0").as_bytes());
        let reach = match self.leg_reach.get(&memo) {
            Some(found) => found,
            None => {
                let made = Rc::new(self.leg_reach_of(b, root, key, asks, &sets)?);
                self.leg_reach
                    .keep(memo.clone(), made.clone(), made.bytes());
                made
            }
        };
        let mut left_out = BTreeSet::new();
        for (k, files) in &reach.sources {
            let Some(features) = &sets[k] else {
                continue;
            };
            let asked = lane_graph::cfg_features(tree, files, &mut self.scans)?;
            let on: BTreeSet<String> = features.intersection(&asked).cloned().collect();
            let held: GatedKey = (memo.clone(), k.clone(), on);
            let off = match self.gated_off.get(&held) {
                Some(found) => found,
                None => {
                    let made = Rc::new(lane_graph::gated_off(
                        tree,
                        files,
                        &held.2,
                        &reach.named,
                        &mut self.scans,
                    )?);
                    let bytes = bytes_of(made.iter().chain(&held.2).chain([&held.0, &held.1]));
                    self.gated_off.keep(held, made.clone(), bytes);
                    made
                }
            };
            left_out.extend(off.iter().cloned());
        }
        Ok((reach, left_out))
    }

    /// The [`LegReach`] of [`Digester::leg_reach`], whose form compiles the packages of `sets`.
    fn leg_reach_of(
        &mut self,
        b: &Base,
        root: &str,
        key: &str,
        asks: BTreeMap<String, lane_graph::Ask>,
        sets: &lane_graph::FeatureSets,
    ) -> Result<LegReach, Error> {
        let tree = &b.tree;
        let builds = IndexMap::from([(root.to_string(), BTreeSet::from([key.to_string()]))]);
        let asks = BTreeMap::from([(root.to_string(), asks)]);
        let got = self.build_now(b, &builds, &asks)?;
        let mut files: BTreeSet<String> = got.files.difference(&got.dropped).cloned().collect();
        let (named, named_links) = lane_graph::named_reach(
            tree,
            &b.spaces,
            &files,
            &got.views,
            &mut self.scans,
            &mut self.places,
        )?;
        let sources = lane_graph::package_sources(&b.spaces, root, sets.keys(), &files);
        files.extend(named);
        let named =
            lane_graph::named_sources(tree, &b.spaces, &files, &got.views, &mut self.scans)?;
        Ok(LegReach {
            files,
            sources,
            named,
            views: got.views,
            links: got
                .links
                .into_keys()
                .chain(named_links.into_keys())
                .collect(),
            lock: got.lock.into_iter().collect(),
        })
    }

    /// `_units`: the units of the product lane `lane` is parted by, at `commit`, once a process for
    /// each product ([`formal_units::product_key`]).
    fn units(
        &mut self,
        lane: &str,
        commit: &str,
    ) -> Result<Rc<Vec<formal_units::Unit>>, formal_units::Refused> {
        let action = runci_plan::product_of(lane).unwrap_or_default();
        if action != formal_units::PRODUCT_ACTION {
            return Err(formal_units::Refused {
                message: format!("no reader here of the product of action {action}"),
                unavailable: false,
            });
        }
        let key = formal_units::product_key(&self.root, commit)?;
        if !self.products.contains_key(&key) {
            let read = formal_units::units_kept(
                &self.root,
                commit,
                &key,
                self.product_store.as_deref(),
                self.product_lay.as_ref(),
            );
            self.products.insert(key.clone(), Rc::new(read));
        }
        match self.products[&key].as_ref() {
            Ok(units) => Ok(Rc::new(units.clone())),
            Err(err) => Err(err.clone()),
        }
    }

    /// What the plan line of `part` asks of its lane's `declared` resources: the memory its
    /// product says, where the lane is parted by one ([`runci_plan::part_resources`]).
    fn part_resources(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: Option<&str>,
        declared: Option<(i64, i64)>,
    ) -> Result<Option<(i64, i64)>, Error> {
        let parted = runci_plan::product_of(lane).is_some();
        let Some(part) = part.filter(|_| parted && declared.is_some()) else {
            return Ok(declared);
        };
        let units = self.product_units(ctx, lane)?;
        let mem_gb = units.iter().find(|u| u.part == part).and_then(|u| u.mem_gb);
        Ok(runci_plan::part_resources(declared, mem_gb))
    }

    /// [`Digester::units`] at `ctx`'s commit, a digest's error where there are none.
    fn product_units(
        &mut self,
        ctx: &Ctx,
        lane: &str,
    ) -> Result<Rc<Vec<formal_units::Unit>>, Error> {
        let commit = commit_of(&ctx.base.tree).to_string();
        self.units(lane, &commit).map_err(|err| {
            digest_error(format!(
                "lane {lane} at {}: its units: {}",
                short(&commit),
                err.message
            ))
        })
    }

    /// `_unit_narrow`: the analysis of a part of a lane of [`runci_plan::PRODUCT_PARTED`], one
    /// unit of its product, which the judge that made it says reads the files it lists. Of the
    /// files of the models' directory it keeps those, and it lists the product by its unit's line
    /// ([`PRODUCT_LINE`]); the rest of the key is the whole lane's. The trace checker's part reads
    /// the lane whole. An error for a part that is no unit of the product.
    fn unit_narrow(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: &str,
        whole: &Analysis,
    ) -> Result<Analysis, Error> {
        if part == formal_units::API_TRACE_PART {
            return Ok(whole.clone());
        }
        let units = self.product_units(ctx, lane)?;
        let Some(unit) = units.iter().find(|u| u.part == part) else {
            return Err(digest_error(format!(
                "lane {lane} at {}: part {part} is no unit of its product ({})",
                short(commit_of(&ctx.base.tree)),
                formal_units::PRODUCT_ACTION
            )));
        };
        let inputs: BTreeSet<&str> = unit.inputs.iter().map(|(p, _)| p.as_str()).collect();
        let mut narrowed = whole.clone();
        narrowed
            .files
            .retain(|p| !p.starts_with(formal_units::FORMAL_ROOT) || inputs.contains(p.as_str()));
        narrowed
            .scripts
            .insert(PRODUCT_LINE.to_string(), formal_units::unit_line(unit));
        let files = &narrowed.files;
        narrowed.views.retain(|p, _| files.contains(p));
        Ok(narrowed)
    }

    /// `_leg_narrow`: the analysis of a part of a lane of [`runci_plan::LEG_TABLE_PARTED`], the
    /// legs of one build of the table of legs its entry declares ([`row_table::legs_by_part`]).
    /// Of the files of local packages it keeps what that build reads ([`Digester::leg_reach`]:
    /// no module a `cfg` of a feature the form leaves off gates, which is a selection the night's
    /// whole run of the lane holds), and it lists the table with those legs' rows alone
    /// ([`LEG_ROWS`]), so a row of another part's leg moves this one not; the rest of the key is the
    /// whole lane's. An error for a part no build of
    /// the table is, or of a package that is no one member of `crates/`.
    fn leg_narrow(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: &str,
        whole: &Analysis,
    ) -> Result<Analysis, Error> {
        let tree = &ctx.base.tree;
        let table = ctx
            .decls
            .get(lane)
            .map(|e| e.legs.clone())
            .unwrap_or_default();
        let asked = (commit_of(tree).to_string(), table.clone());
        let legs = match self.legs.get(&asked) {
            Some(found) => found.clone(),
            None => {
                let read = if table.is_empty() {
                    Ok(HashMap::new())
                } else {
                    legs_of(tree.text(&table)?.unwrap_or_default())
                };
                self.legs.entry(asked).or_insert(Rc::new(read)).clone()
            }
        };
        let legs = legs.as_ref().as_ref().map_err(|err| {
            digest_error(format!(
                "lane {lane} at {}: {table}: {err}",
                short(commit_of(tree))
            ))
        })?;
        let Some((of_part, leg)) = legs.get(part).and_then(|of| Some((of, of.first()?))) else {
            let named = if table.is_empty() {
                "its table"
            } else {
                table.as_str()
            };
            return Err(digest_error(format!(
                "lane {lane} at {}: part {part} is no part of {named} (row_table.legs_by_part)",
                short(commit_of(tree))
            )));
        };
        let found = lane_graph::product_package(&ctx.base.spaces, &leg.package);
        let [(root, key)] = found.as_slice() else {
            return Err(digest_error(format!(
                "lane {lane} at {}: part {part} is a leg of {}, which is no one member of crates/",
                short(commit_of(tree)),
                leg.package
            )));
        };
        let (reach, left_out) = self.leg_reach(&ctx.base, root, key, leg_ask(leg))?;
        let owned = local_dirs(&ctx.base);
        let mut files: BTreeSet<String> = whole
            .files
            .iter()
            .filter(|p| (reach.files.contains(*p) && !left_out.contains(*p)) || !locally(&owned, p))
            .cloned()
            .collect();
        files.remove(&table);
        let mut scripts = whole.scripts.clone();
        let rows = of_part
            .iter()
            .map(|leg| format!("{}\0{}", leg.name, leg.row()))
            .collect::<Vec<_>>()
            .join("\0");
        scripts.insert(table, format!("{LEG_ROWS}{}", sha(rows.as_bytes())));
        Ok(Analysis {
            runci: whole.runci.clone(),
            scripts,
            links: whole
                .links
                .iter()
                .filter(|(p, _)| reach.links.contains(*p))
                .map(|(p, c)| (p.clone(), c.clone()))
                .collect(),
            lock: reach.lock.clone(),
            opaque: whole.opaque.clone(),
            views: whole
                .views
                .iter()
                .chain(&reach.views)
                .filter(|(p, _)| files.contains(*p))
                .map(|(p, v)| (p.clone(), v.clone()))
                .collect(),
            files,
            why: whole.why.clone(),
            via: whole.via.clone(),
        })
    }

    fn analyse_now(
        &mut self,
        ctx: &Ctx,
        lane: &str,
        part: Option<&str>,
    ) -> Result<Analysis, Error> {
        let b = ctx.base.clone();
        let tree = &b.tree;
        let Some(func) = b.dispatch.get(lane) else {
            return Err(digest_error(format!(
                "lane {lane} is not in the dispatch table of {RUNCI} at {}",
                short(commit_of(tree))
            )));
        };
        let Some(entry) = ctx.decls.get(lane) else {
            return Err(digest_error(format!(
                "lane {lane} has no readable entry in {} at {}",
                lane_decl::DECL_PATH,
                short(commit_of(tree))
            )));
        };
        // Why the dispatch script is an input whole; empty when the lane's key holds only the
        // definitions it runs.
        let mut whole: Vec<String> = Vec::new();
        if !b.funcs.contains_key(func) {
            whole.push(format!("it defines no function {func} this reader found"));
        }
        // A part's run executes the lane's function less the other parts' legs.
        let mut funcs = b.funcs.clone();
        if let (Some(p), true) = (part, whole.is_empty()) {
            let sliced = runci_plan::leg_slice(&b.funcs[func], p).map_err(|err| {
                digest_error(format!("lane {lane} at {}: {err}", short(commit_of(tree))))
            })?;
            funcs.insert(func.clone(), sliced);
        }
        let mut functions: Vec<String> = Vec::new();
        if whole.is_empty() {
            let mut seeds: BTreeSet<String> = called(&b.preamble, funcs.keys());
            seeds.insert(func.clone());
            seeds.insert("run_layer".into());
            let since = Instant::now();
            functions = function_closure(&funcs, seeds.iter().map(String::as_str));
            let reached = std::iter::once(("the code outside its functions", &b.preamble))
                .chain(functions.iter().map(|n| (n.as_str(), &funcs[n])));
            for (where_, text) in reached {
                for construct in computed_calls(text) {
                    whole.push(format!(
                        "{where_} may call a function by a name it does not spell ({construct})"
                    ));
                }
            }
            self.spent.add("analyse: closure", since);
        }
        let texts: Vec<String> = if !whole.is_empty() {
            vec![b.text.clone()]
        } else {
            std::iter::once(b.preamble.clone())
                .chain(functions.iter().map(|n| funcs[n].clone()))
                .collect()
        };
        let gitlinks = &b.gitlinks;
        let mut opaque: Vec<String> = Vec::new();
        // The script's shell: its functions, and those of each library a text it runs sources.
        let dispatch = Space {
            program: false,
            defs: funcs
                .iter()
                .map(|(n, t)| (n.clone(), vec![(RUNCI.to_string(), Rc::from(t.as_str()))]))
                .collect(),
            reached: if whole.is_empty() {
                functions.iter().cloned().collect()
            } else {
                funcs.keys().cloned().collect()
            },
            ..Space::default()
        };
        let whole_before = !whole.is_empty();
        let mut r = Reach {
            whole,
            ..Reach::default()
        };
        r.spaces.insert(RUNCI.to_string(), dispatch);
        // (text, the directory of its file, its kind, its path, the options its call sites pass,
        // the names its importers use); the dispatch script runs from the root and is in scripts/.
        let mut queue: Vec<Queued> = texts
            .into_iter()
            .map(|t| {
                (
                    t.into(),
                    "scripts".to_string(),
                    "shell",
                    RUNCI.to_string(),
                    None,
                    None,
                    String::new(),
                    RUNCI.to_string(),
                )
            })
            .collect();
        let mut first: Vec<String> = Vec::new();
        if tree.entries().contains_key(PLANNER) {
            first.push(PLANNER.into());
        }
        if !entry.legs.is_empty() {
            first.push(entry.legs.clone());
        }
        for path in first {
            let Some(oid) = tree.oid(&path)? else {
                opaque.push(format!(
                    "{path} is named by the lane's entry and is not in the tree"
                ));
                continue;
            };
            r.scripts.insert(path.clone(), oid);
            if path == entry.legs {
                r.via
                    .entry(path.clone())
                    .or_insert_with(|| format!("the entry of lane {lane}"));
            }
            let kind = if path == PLANNER {
                "code"
            } else if path.ends_with(".py") {
                "python"
            } else {
                "shell"
            };
            let text = tree.text(&path)?.unwrap_or_default().to_string();
            // The unit runs the planner with its own argv: the modes that argv passes are its code.
            let mode: Runs = if kind == "code" {
                let unit = runci_plan::unit(lane, &Asks::default(), part, None, None);
                let argv = match unit.get("argv") {
                    Some(J::List(words)) => words
                        .iter()
                        .filter_map(J::as_str)
                        .collect::<Vec<_>>()
                        .join(" "),
                    _ => String::new(),
                };
                let opts = self.py_options(&text);
                call_modes(&argv, &path, opts.as_ref())
            } else {
                None
            };
            r.modes_read
                .insert((path.clone(), kind == "code"), mode.clone());
            queue.push((
                text.into(),
                py::dirname(&path),
                kind,
                path,
                mode,
                None,
                String::new(),
                String::new(),
            ));
        }
        let since = Instant::now();
        self.walk(&b, queue, &mut r)?;
        let everything = !whole_before && r.spaces[RUNCI].everything;
        if everything {
            r.whole.push(
                "a library it sources may call a function by a name it does not spell".into(),
            );
        }
        let mut runci = if whole_before || everything {
            J::Dict(vec![("unit".into(), J::s("file"))])
        } else {
            // A function of the script a library's function names runs too.
            let functions: Vec<&String> = r.spaces[RUNCI]
                .reached
                .iter()
                .filter(|n| funcs.contains_key(*n))
                .collect();
            J::Dict(vec![
                ("unit".into(), J::s("definitions")),
                ("top".into(), J::s(sha(b.preamble.as_bytes()))),
                (
                    "defs".into(),
                    J::List(
                        functions
                            .iter()
                            .map(|n| J::strs([n.to_string(), sha(funcs[*n].as_bytes())]))
                            .collect(),
                    ),
                ),
            ])
        };
        narrow_scripts(&b.tree, &mut r, &mut self.reached)?;
        key_libraries(&b.tree, &mut r, &mut self.shell_libraries)?;
        self.spent.add("analyse: walk", since);
        let since = Instant::now();
        let Reach {
            scripts,
            mut files,
            mut links,
            named_dirs,
            mut builds,
            mut asks,
            unresolved,
            mut whole,
            reads_graph,
            formats,
            named_by,
            graph_by,
            format_by,
            via,
            tested,
            ..
        } = r;
        for d in &named_dirs {
            for path in tree.under(d) {
                if let Some(c) = gitlinks.get(&path) {
                    links.insert(path, c.clone());
                } else {
                    files.insert(path);
                }
            }
        }
        for pattern in &entry.decl {
            for path in tree
                .glob(pattern)
                .map_err(|e| Error::Uncaught(format!("ValueError: {e}")))?
            {
                if let Some(c) = gitlinks.get(&path) {
                    links.insert(path, c.clone());
                } else {
                    files.insert(path);
                }
            }
        }
        for spec in &entry.packages {
            let got = lane_graph::resolve(&b.spaces, spec);
            if got.is_empty() {
                opaque.push(format!("declared package {spec} resolves to no package"));
            }
            record_builds(got, &lane_graph::every_feature(), &mut builds, &mut asks);
        }
        if !entry.legs.is_empty() && tree.entries().contains_key(&entry.legs) {
            match lane_decl::leg_packages(tree.text(&entry.legs)?.unwrap_or_default()) {
                Ok(names) => {
                    for name in names {
                        let got = lane_graph::resolve(&b.spaces, &name);
                        if got.is_empty() {
                            opaque.push(format!(
                                "leg package {name} of {} resolves to no package",
                                entry.legs
                            ));
                        }
                        record_builds(got, &lane_graph::every_feature(), &mut builds, &mut asks);
                    }
                }
                Err(err) => opaque.push(format!("{}: {err}", entry.legs)),
            }
        }
        let mut present: BTreeSet<String> = BTreeSet::new();
        if reads_graph {
            let (graph_paths, graph_links) = lane_graph::manifest_inputs(tree);
            // A path that decides which targets cargo discovers is read for being there, not for
            // what it holds, as a program's run reads it (`program_record`).
            let (only_there, read): (BTreeSet<String>, BTreeSet<String>) = graph_paths
                .into_iter()
                .partition(|p| !files.contains(p) && !lane_graph::graph_file(p));
            present = only_there;
            files.extend(read);
            links.extend(graph_links);
        }
        if formats {
            let (format_paths, format_links) = lane_graph::format_inputs(tree);
            files.extend(format_paths);
            links.extend(format_links);
        }
        // A declaration of what the lane builds stands for the calls this reader cannot read.
        if !unresolved.is_empty() && entry.packages.is_empty() && entry.legs.is_empty() {
            opaque.extend(unresolved);
        }
        self.spent.add("analyse: dirs, globs, packages", since);
        let since = Instant::now();
        let got = self.built(&b, &builds, &asks)?;
        self.spent.add("analyse: builds", since);
        links.extend(got.links.iter().map(|(p, c)| (p.clone(), c.clone())));
        let lock = got.lock.clone();
        // A file the lane names itself is read whole, whatever else builds it.
        let mut views: BTreeMap<String, String> = got
            .views
            .iter()
            .filter(|(p, _)| !files.contains(*p))
            .map(|(p, v)| (p.clone(), v.clone()))
            .collect();
        let closure: BTreeSet<String> = got
            .files
            .iter()
            .filter(|p| !got.dropped.contains(*p))
            .cloned()
            .collect();
        // What the closure names outside its packages (an `include!` of a generated source, a
        // build script a manifest names) is read as the build reads it.
        let since = Instant::now();
        let (named, named_links) = lane_graph::named_reach(
            tree,
            &b.spaces,
            &closure,
            &views,
            &mut self.scans,
            &mut self.places,
        )?;
        self.spent.add("analyse: named reach", since);
        links.extend(named_links);
        files.extend(closure);
        files.extend(named);
        // What nothing but the graph reads is listed by its being there.
        for path in present {
            if !files.contains(&path) {
                views.insert(path.clone(), PRESENT.to_string());
            }
            files.insert(path);
        }
        if files.contains(RUNCI) && whole.is_empty() {
            whole.push("a directory or a declared glob the lane reads holds it".into());
        }
        if !whole.is_empty() {
            files.insert(RUNCI.into());
            let why: BTreeSet<String> = whole.into_iter().collect();
            runci.set("unit", J::s("file"));
            runci.set("why", J::strs(why));
        }
        let opaque: BTreeSet<String> = opaque.into_iter().collect();
        let why = Origins {
            named: named_by
                .into_iter()
                .map(|(path, readings)| (path, readings.into_iter().collect()))
                .collect(),
            globs: entry.decl.clone(),
            graph: reads_graph.then(|| graph_by.into_iter().collect()),
            format: formats.then(|| format_by.into_iter().collect()),
            builds: builds
                .into_iter()
                .map(|(root, keys)| (root, keys.into_iter().collect()))
                .collect(),
            tests: tested,
        };
        Ok(Analysis {
            runci,
            scripts,
            files,
            links,
            lock: lock.into_iter().collect(),
            opaque: opaque.into_iter().collect(),
            views,
            why,
            via,
        })
    }

    /// `_walk`: reads each text of `queue` and every text it runs or imports, into `r`: the
    /// scripts, the files and directories it names, the cargo builds it makes and what this
    /// reader cannot read.
    fn walk(&mut self, b: &Base, mut queue: Vec<Queued>, r: &mut Reach) -> Result<(), Error> {
        let gitlinks = &b.gitlinks;
        while let Some((text, base, kind, where_, modes, used, parent, shell)) = queue.pop() {
            let reading: Reading = (where_.clone(), parent);
            let since = Instant::now();
            // A script read whole is a shell of its own: no other text reads its variables.
            let whole = kind == "shell" && shell.is_empty();
            let steps = self.read_text(b, &text, &base, kind, &where_, &modes, &used, whole)?;
            self.spent.add("walk: read_text", since);
            let shell = if shell.is_empty() {
                where_.clone()
            } else {
                shell
            };
            if kind == "shell" {
                r.spaces.entry(shell.clone()).or_insert_with(|| Space {
                    program: true,
                    ..Space::default()
                });
            }
            let mut sourced: BTreeSet<String> = BTreeSet::new();
            for step in steps.iter() {
                self.apply_step(
                    b,
                    r,
                    step,
                    &text,
                    &where_,
                    &reading,
                    &shell,
                    &mut sourced,
                    &mut queue,
                )?;
            }
            if kind == "shell" {
                self.read_in_shell(b, r, &shell, &text, &where_, &sourced, &mut queue)?;
            }
            if queue.is_empty() {
                // What waits for another text's verdict is decided once every text is read; what
                // it names then is read in turn, and may hand on more.
                for (named, where_then, reading_then) in resolve_reads(r) {
                    let empty = BTreeSet::new();
                    for step in self.named_steps(b, "", "", "python", named, &empty)? {
                        self.apply_step(
                            b,
                            r,
                            &step,
                            &text,
                            &where_then,
                            &reading_then,
                            &shell,
                            &mut BTreeSet::new(),
                            &mut queue,
                        )?;
                    }
                }
            }
        }
        for space in r.spaces.values_mut() {
            let texts: Vec<&str> = space.texts.iter().map(|t| &**t).collect();
            for text in std::mem::take(&mut space.positional) {
                for (name, unit) in units(&text) {
                    let given: Vec<String> = match name.as_deref() {
                        Some(name)
                            if name != "cargo" && parameters_re().search(&unit).is_some() =>
                        {
                            match given_sites(&texts, name, &BTreeSet::new()) {
                                (Some(sites), covered) if !sites.is_empty() || covered => {
                                    // Each call of it runs it with its words; a forward into
                                    // cargo's own wrapper is the cargo call of that wrapper's
                                    // caller, read where that stands.
                                    if sites.is_empty() {
                                        vec![]
                                    } else {
                                        given_texts(&unit, &sites)
                                    }
                                }
                                _ => vec![unit],
                            }
                        }
                        _ => vec![unit],
                    };
                    let wrapper = name.as_deref() == Some("cargo");
                    for once in given {
                        for call in cargo_calls(&once) {
                            if CARGO_READS.contains(&call.sub.as_str()) {
                                continue;
                            }
                            let (got, call_links, why) = resolve_call(b, &call)?;
                            if !why.is_empty()
                                && (CARGO_FORMATS.contains(&call.sub.as_str())
                                    || (wrapper && why.starts_with(FORWARDS_WHY)))
                            {
                                continue;
                            }
                            if call.sub == "test" {
                                record_tests(&got, &call.ask(), &mut r.tested);
                            }
                            record_builds(got, &call.ask(), &mut r.builds, &mut r.asks);
                            for link in call_links {
                                let commit = gitlinks[&link].clone();
                                r.links.insert(link, commit);
                            }
                            if !why.is_empty() {
                                r.unresolved.push(why);
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Into `r`, one step of reading a text at `where_` ([`Step`]); a script or module it
    /// runs or imports is queued to be read in turn. `text` and `shell` are the text read and
    /// the shell it runs in, which a call a function's parameters decide is read with.
    #[allow(clippy::too_many_arguments)]
    fn apply_step(
        &mut self,
        b: &Base,
        r: &mut Reach,
        step: &Step,
        text: &Rc<str>,
        where_: &str,
        reading: &Reading,
        shell: &str,
        sourced: &mut BTreeSet<String>,
        queue: &mut Vec<Queued>,
    ) -> Result<(), Error> {
        let tree = &b.tree;
        let gitlinks = &b.gitlinks;
        match step {
            Step::Given => r.spaces[shell].positional.push(text.clone()),
            Step::Sources(paths) => sourced.clone_from(paths),
            Step::Graph => {
                r.reads_graph = true;
                r.graph_by.insert(reading.clone());
            }
            Step::Formats => {
                r.formats = true;
                r.format_by.insert(reading.clone());
            }
            Step::Builds(pairs, links, ask, tests) => {
                if *tests {
                    record_tests(pairs, ask, &mut r.tested);
                }
                record_builds(pairs.clone(), ask, &mut r.builds, &mut r.asks);
                for link in links {
                    r.links.insert(link.clone(), gitlinks[link].clone());
                }
            }
            Step::Unresolved(why) => r.unresolved.push(why.clone()),
            Step::Environ(read) => r.environ.push(read.clone()),
            Step::Gate(gate, alone) => reach_gate(tree, gate, r, *alone, reading)?,
            Step::Reads(facts) => {
                for (keyed, named) in &facts.pending {
                    r.pending.push((
                        keyed.clone(),
                        named.clone(),
                        where_.to_string(),
                        reading.clone(),
                    ));
                }
                for (key, keyed) in &facts.exports {
                    r.exports_in
                        .entry(key.clone())
                        .or_default()
                        .push(keyed.clone());
                }
                for (key, keyed) in &facts.params {
                    r.params.entry(key.clone()).or_default().push(keyed.clone());
                }
            }
            Step::Named(named) => {
                for link in &named.links {
                    r.links.insert(link.clone(), gitlinks[link].clone());
                }
                r.named_dirs.extend(named.dirs.iter().cloned());
                r.files.extend(named.files.iter().cloned());
                for path in named.links.iter().chain(&named.dirs).chain(&named.files) {
                    r.named_by
                        .entry(path.clone())
                        .or_default()
                        .insert(reading.clone());
                }
                if named.files.contains(RUNCI) {
                    r.whole.push(format!("{where_} reads it"));
                }
            }
            Step::RunsRunci => {
                r.runs_runci = true;
                r.whole.push(format!(
                    "a text of {where_} names it (another lane run whole, or the script read)"
                ));
            }
            Step::Runs {
                path,
                text: script,
                sub,
                mode,
            } => {
                let key = (path.clone(), *sub == "code");
                let mut mode = mode.clone();
                if let Some(before) = r.modes_read.get(&key) {
                    let Some(before) = before else { return Ok(()) };
                    if mode.as_ref().is_some_and(|m| m.is_subset(before)) {
                        return Ok(());
                    }
                    mode = mode.map(|m| m.union(before).cloned().collect());
                }
                r.modes_read.insert(key, mode.clone());
                r.scripts.insert(path.clone(), listed_oid(tree, path)?);
                if *sub != "code" {
                    r.via
                        .entry(path.clone())
                        .or_insert_with(|| where_.to_string());
                }
                queue.push((
                    script.clone(),
                    py::dirname(path),
                    sub,
                    path.clone(),
                    mode,
                    None,
                    where_.to_string(),
                    String::new(),
                ));
            }
            Step::Imports { path, names, sub } => {
                let key = (path.clone(), *sub == "code");
                if matches!(r.modes_read.get(&key), Some(None)) {
                    return Ok(());
                }
                let before = r.names_read.get(&key);
                if before.is_some_and(|b| names.is_subset(b)) {
                    return Ok(());
                }
                let names: BTreeSet<String> = match before {
                    None => names.clone(),
                    Some(b) => b.union(names).cloned().collect(),
                };
                r.names_read.insert(key, names.clone());
                r.scripts.insert(path.clone(), listed_oid(tree, path)?);
                if *sub != "code" {
                    r.via
                        .entry(path.clone())
                        .or_insert_with(|| where_.to_string());
                }
                let text = self.decoded(tree, path)?;
                queue.push((
                    text,
                    py::dirname(path),
                    sub,
                    path.clone(),
                    None,
                    Some(names),
                    where_.to_string(),
                    String::new(),
                ));
            }
        }
        Ok(())
    }

    /// `_read_in_shell`: into the function table of `shell` ([`Space`]), a text its shell runs:
    /// the libraries it sources, whose top runs here and whose functions join the table, and every
    /// function of the table the texts read so far name, queued to be read in turn.
    #[allow(clippy::too_many_arguments)]
    fn read_in_shell(
        &mut self,
        b: &Base,
        r: &mut Reach,
        shell: &str,
        text: &Rc<str>,
        where_: &str,
        sourced: &BTreeSet<String>,
        queue: &mut Vec<Queued>,
    ) -> Result<(), Error> {
        let tree = &b.tree;
        let space = &mut r.spaces[shell];
        space.texts.push(text.clone());
        space.spelled.extend(spelled(text));
        space.prefixes.extend(glued_prefixes(text));
        if !computed_calls(text).is_empty()
            || (space.program && expanded_command_re().search(&executed(text)).is_some())
        {
            space.everything = true;
        }
        let new: Vec<String> = sourced.difference(&space.libraries).cloned().collect();
        for path in new {
            r.spaces[shell].libraries.insert(path.clone());
            let oid = listed_oid(tree, &path)?;
            r.scripts.entry(path.clone()).or_insert_with(|| oid.clone());
            r.via
                .entry(path.clone())
                .or_insert_with(|| where_.to_string());
            let lib_text: Rc<str> = Rc::from(tree.text(&path)?.unwrap_or_default());
            let Some(parsed) = library(&mut self.shell_libraries, &lib_text) else {
                // A library this reader cannot split is read whole, as the shell runs it.
                r.modes_read.insert((path.clone(), false), None);
                r.scripts.insert(path.clone(), oid);
                queue.push((
                    lib_text,
                    py::dirname(&path),
                    "shell",
                    path,
                    None,
                    None,
                    where_.to_string(),
                    shell.to_string(),
                ));
                continue;
            };
            r.libraries
                .entry(path.clone())
                .or_default()
                .insert(String::new());
            let space = &mut r.spaces[shell];
            for (name, definition) in &parsed.funcs {
                space
                    .defs
                    .entry(name.clone())
                    .or_default()
                    .push((path.clone(), Rc::from(definition.as_str())));
            }
            queue.push((
                Rc::from(parsed.top.as_str()),
                py::dirname(&path),
                "shell",
                path,
                None,
                None,
                where_.to_string(),
                shell.to_string(),
            ));
        }
        let space = &mut r.spaces[shell];
        let mut reach: Vec<String> = space
            .defs
            .keys()
            .filter(|n| {
                space.everything
                    || space.spelled.contains(*n)
                    || space.prefixes.iter().any(|p| n.starts_with(p.as_str()))
            })
            .filter(|n| !space.reached.contains(*n))
            .cloned()
            .collect();
        reach.sort();
        for name in reach {
            space.reached.insert(name.clone());
            for (path, definition) in &space.defs[&name] {
                if let Some(held) = r.libraries.get_mut(path) {
                    held.insert(name.clone());
                }
                queue.push((
                    definition.clone(),
                    py::dirname(path),
                    "shell",
                    path.clone(),
                    None,
                    None,
                    where_.to_string(),
                    shell.to_string(),
                ));
            }
        }
        Ok(())
    }

    /// The text of `path` at `tree`, its bytes decoded as the walk reads them; once per blob.
    fn decoded(&mut self, tree: &Corpus, path: &str) -> Result<Rc<str>, Error> {
        let oid = listed_oid(tree, path)?;
        if let Some(found) = self.decoded.get(&oid) {
            return Ok(found.clone());
        }
        let text: Rc<str> = py::decode_replace(tree.read(path)?.unwrap_or_default()).into();
        self.decoded.insert(oid, text.clone());
        Ok(text)
    }

    /// What reading one text of a walk yields into its reach, whatever reading reached it: the
    /// walk's steps, in its order, before it drops a script or a module already read. Each text is
    /// read once per tree, the place it is read from, and the modes or names it is read for; the
    /// lanes of a tree share their dispatch script's code and most of the scripts it runs.
    #[allow(clippy::too_many_arguments)]
    fn read_text(
        &mut self,
        b: &Base,
        text: &Rc<str>,
        base: &str,
        kind: &'static str,
        where_: &str,
        modes: &Runs,
        used: &Names,
        whole: bool,
    ) -> Result<Rc<Vec<Step>>, Error> {
        let key: TextKey = (
            commit_of(&b.tree).to_string(),
            kind,
            base.to_string(),
            where_.to_string(),
            text.clone(),
            modes.clone(),
            used.clone(),
            whole,
        );
        if let Some(found) = self.texts.get(&key) {
            return Ok(found.clone());
        }
        let steps = Rc::new(self.read_text_now(b, text, base, kind, where_, modes, used, whole)?);
        self.texts.insert(key, steps.clone());
        Ok(steps)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_text_now(
        &mut self,
        b: &Base,
        text: &str,
        base: &str,
        kind: &'static str,
        where_: &str,
        modes: &Runs,
        used: &Names,
        whole: bool,
    ) -> Result<Vec<Step>, Error> {
        let mut steps: Vec<Step> = Vec::new();
        let mut sourced: BTreeSet<String> = BTreeSet::new();
        if kind == "python" {
            let refs = self.python_runs_refs(text, modes, used);
            match &refs {
                None => steps.push(Step::Unresolved(format!(
                    "{where_} does not parse as python, so what it spawns is unknown"
                ))),
                Some(refs) => {
                    for (sub, words) in &refs.cargo {
                        if CARGO_READS.contains(&sub.as_str()) {
                            steps.push(Step::Graph);
                            continue;
                        }
                        if CARGO_ASKS.contains(&sub.as_str()) {
                            continue;
                        }
                        // The words of a list that say what it builds are the shell call they
                        // spell, in a directory this reader does not see; a call they leave open
                        // builds what any call of cargo in the tree can (`every_package`).
                        let plain = sub != "?"
                            && words.as_ref().is_some_and(|ws| {
                                ws.iter().all(|w| plain_word_re().fullmatch(w).is_some())
                            });
                        let calls = if plain {
                            cargo_calls(&format!(
                                "cargo {}",
                                words.clone().unwrap_or_default().join(" ")
                            ))
                        } else {
                            vec![]
                        };
                        let resolved = calls
                            .iter()
                            .map(|call| resolve_call(b, call))
                            .collect::<Result<Vec<_>, Error>>()?;
                        let (pairs, built_links) = if !calls.is_empty()
                            && resolved.iter().all(|(_, _, why)| why.is_empty())
                        {
                            resolved.into_iter().fold(
                                (vec![], vec![]),
                                |(mut p, mut l), (got, links, _)| {
                                    p.extend(got);
                                    l.extend(links);
                                    (p, l)
                                },
                            )
                        } else {
                            every_package(b)
                        };
                        // A computed --features value is left out of the words, so what they
                        // say of features is not read: every feature.
                        steps.push(Step::Builds(
                            pairs,
                            built_links,
                            lane_graph::every_feature(),
                            false,
                        ));
                    }
                    if refs.runs_lane {
                        steps.push(Step::Unresolved(format!(
                            "{where_} runs another lane of run-ci.sh"
                        )));
                    }
                    steps.extend(
                        refs.environ
                            .iter()
                            .map(|read| Step::Environ(format!("{where_} {read}"))),
                    );
                }
            }
        } else if kind == "shell" {
            let violated = outside_names(text).1;
            if !violated.is_empty() {
                return Err(digest_error(format!(
                    "{where_} violates its declaration of places outside the repository: {}",
                    violated.join("; ")
                )));
            }
            let body = executed(text);
            if runs_lane_re().search(&body).is_some() {
                steps.push(Step::Unresolved("it runs another lane of run-ci.sh".into()));
            }
            if spawns_cargo_re().search(&body).is_some() {
                steps.push(Step::Unresolved(
                    "a text it runs spawns cargo from an argv list".into(),
                ));
            }
            let mut calls = vec![];
            for call in cargo_calls(text) {
                if CARGO_READS.contains(&call.sub.as_str()) {
                    steps.push(Step::Graph);
                    continue;
                }
                let (got, call_links, why) = resolve_call(b, &call)?;
                calls.push((call, got, call_links, why));
            }
            // A call a function's parameters decide is read with the words its calls give, once
            // every text of its shell is read.
            let given = parameters_re().search(&body).is_some()
                && calls.iter().any(|(call, _, _, why)| {
                    !why.is_empty() && !CARGO_FORMATS.contains(&call.sub.as_str())
                });
            if given {
                steps.push(Step::Given);
            }
            for (call, got, call_links, why) in calls {
                if !why.is_empty() && CARGO_FORMATS.contains(&call.sub.as_str()) {
                    // A formatter in a workspace not seen reads the sources of whichever it is.
                    steps.push(Step::Formats);
                    continue;
                }
                if given && !why.is_empty() {
                    continue;
                }
                let tests = call.sub == "test";
                steps.push(Step::Builds(got, call_links, call.ask(), tests));
                if !why.is_empty() {
                    steps.push(Step::Unresolved(why));
                }
            }
            let lines = format!("{body}\n");
            for m in gate_run_re().finditer(&lines) {
                let words: Vec<&str> = m.g(2).split_whitespace().collect();
                steps.push(Step::Gate(m.g(1).to_string(), selftest_alone(&words)));
            }
            if gate_computed_re().search(&body).is_some() {
                steps.push(Step::Unresolved(
                    "it runs a gate through the wrapper whose name a word computes".into(),
                ));
            }
            for m in sources_re().finditer(&body) {
                let named = self.names_in(b, m.whole(), base, "shell", &None, &None, false);
                sourced.extend(named.scripts.into_iter().filter(|p| !p.ends_with(".py")));
            }
            steps.push(Step::Sources(sourced.clone()));
        }
        let named = self.names_in(b, text, base, kind, modes, used, whole);
        let facts = if kind == "python" {
            self.python_runs_refs(text, modes, used)
                .map(|refs| note_reads(b, where_, base, &refs, &named))
        } else {
            None
        };
        steps.extend(self.named_steps(b, text, where_, kind, named, &sourced)?);
        steps.extend(facts.map(Step::Reads));
        Ok(steps)
    }

    /// What a text read as `kind` names, as the walk's steps: the files, directories and
    /// gitlinks it names, the scripts it runs and the modules it imports, each to be read in turn.
    /// `where_` is the file the text is of, whose whole text holds the bindings of an interpreter
    /// a variable names ([`call_modes_in`]).
    fn named_steps(
        &mut self,
        b: &Base,
        text: &str,
        where_: &str,
        kind: &'static str,
        named: Named,
        sourced: &BTreeSet<String>,
    ) -> Result<Vec<Step>, Error> {
        let tree = &b.tree;
        let mut steps: Vec<Step> = Vec::new();
        // A module imported whose use is not read may run any of its code, as a script does.
        let mut run: BTreeSet<String> = named.scripts.clone();
        run.extend(
            named
                .imported
                .iter()
                .filter(|(_, n)| n.is_none())
                .map(|(p, _)| p.clone()),
        );
        let mut imported: Vec<(String, BTreeSet<String>)> = named
            .imported
            .iter()
            .filter_map(|(p, n)| Some((p.clone(), n.clone()?)))
            .collect();
        imported.sort_by(|a, b| a.0.cmp(&b.0));
        steps.push(Step::Named(named));
        for path in run {
            if path == RUNCI {
                steps.push(Step::RunsRunci);
                continue;
            }
            if sourced.contains(&path) {
                // Read into the shell that sources it, as the functions it reaches.
                continue;
            }
            let data = tree.read(&path)?.unwrap_or_default();
            let is_python = path.ends_with(".py") || data.starts_with(b"#!/usr/bin/env python");
            let script = self.decoded(tree, &path)?;
            let sub = if kind == "code" {
                "code"
            } else if is_python {
                "python"
            } else {
                "shell"
            };
            // A shell line that runs a python script says which of its modes runs; anything
            // else may run any.
            let mode: Runs = if kind == "shell" && sub == "python" {
                let opts = self.py_options(&script);
                let shell = if tree.entries().contains_key(where_) {
                    tree.text(where_)?
                } else {
                    None
                };
                call_modes_in(text, &path, opts.as_ref(), shell.unwrap_or(text))
            } else {
                None
            };
            steps.push(Step::Runs {
                path,
                text: script,
                sub,
                mode,
            });
        }
        // A module the planner's code imports is code too: it names no input either.
        let sub = if kind == "code" { "code" } else { "python" };
        steps.extend(
            imported
                .into_iter()
                .map(|(path, names)| Step::Imports { path, names, sub }),
        );
        Ok(steps)
    }

    /// `program_record`: what a run of the python program `path` of `rev`'s tree reads, run as
    /// `argv` in `cwd` with `env` (KEY=VALUE words) added to this process's environment: what a
    /// lane that ran it would read for it (`walk` from the program in the modes `argv` passes),
    /// which of the paths that decide the targets cargo discovers are there where it asks cargo
    /// about the graph (`lane_graph::graph_file`), the machine and the variables
    /// `program_environ` matches. None for a path that is no python program of the tree, and for
    /// a program that builds, runs a lane or does what this reader cannot read. `path` the
    /// wrapper (`WZ_VERIFY`) is a run of the gate the word after it in `argv` names: it reads
    /// the wrapper and the code it sources, the sources of what the wrapper builds and what the
    /// gate's port declares (`gate_reads`); a gate whose port declares nothing has no key.
    pub fn program_record(
        &mut self,
        rev: &str,
        path: &str,
        argv: &[String],
        cwd: &str,
        env: &[String],
        reader: Option<EnvReader>,
    ) -> Result<Option<J>, Error> {
        self.run_record(rev, path, argv, cwd, env, reader, None)
    }

    /// The digest of a run of the python program `path` as [`Digester::program_record`] reads it,
    /// in an environment that is `given` and nothing else: all of it is in the key, so no read of
    /// it costs one, and what a build of the program reads is in the key as a lane's is. None for
    /// a program that runs a lane or does what this reader cannot read.
    #[allow(clippy::too_many_arguments)]
    pub fn given_program_digest(
        &mut self,
        rev: &str,
        path: &str,
        argv: &[String],
        cwd: &str,
        env: &[String],
        given: &Env,
        reader: Option<EnvReader>,
    ) -> Result<Option<String>, Error> {
        Ok(self
            .run_record(rev, path, argv, cwd, env, reader, Some(given))?
            .map(|rec| sha(canon(&rec).as_bytes())))
    }

    /// The paths of the tree of `ctx` (a commit's, or the work tree's) a run of the python program
    /// `path` reads, in an environment that is `given` alone, as a check unit of bx declares its `inputs` (bx RFC 0020, 4.2): each file
    /// [`Digester::given_program_digest`] keys the run by, a path it reads for being there among
    /// them (its text with it), each gitlink, and `<dir>/` for each directory it names, whose entries
    /// decide what it reads there. Sorted; None where that digest has none.
    pub fn program_inputs(
        &mut self,
        ctx: &Ctx,
        path: &str,
        argv: &[String],
        cwd: &str,
        given: &Env,
    ) -> Result<Option<Vec<String>>, Error> {
        let Some((b, r)) = self.reach_in(ctx.base.clone(), path, argv, cwd, Some(given))? else {
            return Ok(None);
        };
        let read = run_paths(&b, &r);
        let mut inputs: BTreeSet<String> = r.scripts.keys().cloned().collect();
        inputs.extend(read.files);
        inputs.extend(read.present);
        inputs.extend(read.links.into_keys());
        inputs.extend(
            r.named_dirs
                .iter()
                .filter(|d| !d.is_empty())
                .map(|d| format!("{d}/")),
        );
        Ok(Some(inputs.into_iter().collect()))
    }

    /// [`Digester::program_record`], of a run in `given` alone where it is named
    /// ([`Digester::given_program_digest`]).
    #[allow(clippy::too_many_arguments)]
    fn run_record(
        &mut self,
        rev: &str,
        path: &str,
        argv: &[String],
        cwd: &str,
        env: &[String],
        reader: Option<EnvReader>,
        given: Option<&Env>,
    ) -> Result<Option<J>, Error> {
        let Some((b, r)) = self.run_reach(rev, path, argv, cwd, given)? else {
            return Ok(None);
        };
        let tree = &b.tree;
        let since = Instant::now();
        let RunPaths {
            files,
            links,
            present,
        } = run_paths(&b, &r);
        let toolchain = tree.text(TOOLCHAIN)?.unwrap_or_default();
        let channel = channel_re().search(toolchain).map(|m| m.g(1).to_string());
        let machine = match reader {
            Some(read) => read(channel.as_deref()),
            None => self.machine_reader(channel.as_deref()),
        };
        let mut env: Vec<String> = env.to_vec();
        env.sort();
        let mut scripts: Vec<[String; 2]> = r
            .scripts
            .iter()
            .map(|(p, o)| [p.clone(), o.clone()])
            .collect();
        scripts.sort();
        let mut listed_files: Vec<[String; 3]> = files
            .iter()
            .filter_map(|p| tree.entries().get(p).map(|e| listed(tree, p, e)))
            .collect::<Result<_, _>>()?;
        listed_files.sort();
        let mut gitlinks: Vec<[String; 2]> =
            links.iter().map(|(p, c)| [p.clone(), c.clone()]).collect();
        gitlinks.sort();
        self.spent.add("program: listing", since);
        Ok(Some(J::Dict(vec![
            ("schema".into(), J::s(SCHEMA)),
            ("program".into(), J::s(path)),
            ("cwd".into(), J::s(cwd)),
            ("argv".into(), J::strs(argv.to_vec())),
            ("env".into(), J::strs(env)),
            (
                "environ".into(),
                env_json(&given.cloned().unwrap_or_else(program_environ)),
            ),
            ("machine".into(), env_json(&machine)),
            (
                "scripts".into(),
                J::List(scripts.into_iter().map(J::strs).collect()),
            ),
            (
                "files".into(),
                J::List(listed_files.into_iter().map(J::strs).collect()),
            ),
            ("present".into(), J::strs(present)),
            (
                "gitlinks".into(),
                J::List(gitlinks.into_iter().map(J::strs).collect()),
            ),
        ])))
    }

    /// What a walk from the python program `path` reaches for [`Digester::run_record`] and
    /// [`Digester::program_inputs`], with the tree it was read at; None where the run has no key,
    /// the reason kept as the digest's (`unkeyed`).
    fn run_reach(
        &mut self,
        rev: &str,
        path: &str,
        argv: &[String],
        cwd: &str,
        given: Option<&Env>,
    ) -> Result<Option<(Rc<Base>, Reach)>, Error> {
        let b = self.context(rev, None)?.base;
        self.reach_in(b, path, argv, cwd, given)
    }

    /// [`Digester::run_reach`] in the tree `b`.
    fn reach_in(
        &mut self,
        b: Rc<Base>,
        path: &str,
        argv: &[String],
        cwd: &str,
        given: Option<&Env>,
    ) -> Result<Option<(Rc<Base>, Reach)>, Error> {
        let tree = &b.tree;
        let refused = (path.to_string(), argv.to_vec(), cwd.to_string());
        if !tree.entries().contains_key(path) {
            self.unkeyed.insert(refused, "it is not in the tree".into());
            return Ok(None);
        }
        let data = tree.read(path)?.unwrap_or_default();
        let text = py::decode_replace(data);
        let mut r = Reach::default();
        r.scripts.insert(path.to_string(), listed_oid(tree, path)?);
        if path == WZ_VERIFY {
            let tail = format!("/{path}");
            let at = argv
                .iter()
                .position(|w| w == path || w.ends_with(&tail))
                .unwrap_or(argv.len());
            let gate = argv.get(at + 1).cloned().unwrap_or_default();
            if gate.is_empty() {
                self.unkeyed
                    .insert(refused, format!("it names no gate of {GATE_PORTS}"));
                return Ok(None);
            }
            let words = argv.get(at + 2..).unwrap_or_default();
            reach_gate(
                tree,
                &gate,
                &mut r,
                selftest_alone(words),
                &(path.to_string(), String::new()),
            )?;
            if let Some(Some(why)) = r.gates.get(&gate) {
                self.unkeyed.insert(refused, why.clone());
                return Ok(None);
            }
            let seed = (
                Rc::from(text),
                py::dirname(path),
                "shell",
                path.to_string(),
                None,
                None,
                String::new(),
                String::new(),
            );
            self.walk(&b, vec![seed], &mut r)?;
            // What the wrapper builds is the binary the gate runs in: its sources are read by
            // the run.
            let mut built: Vec<(String, BTreeSet<String>)> =
                std::mem::take(&mut r.builds).into_iter().collect();
            built.sort();
            let asks = std::mem::take(&mut r.asks);
            for (space, keys) in built {
                let (paths, space_links, _) =
                    lane_graph::inputs(tree, &b.spaces[&space], &keys, asks.get(&space))?;
                r.files.extend(paths);
                r.links.extend(space_links);
            }
        } else if !(path.ends_with(".py") || data.starts_with(b"#!/usr/bin/env python")) {
            self.unkeyed
                .insert(refused, "it is no python program".into());
            return Ok(None);
        } else {
            let opts = self.py_options(&text);
            let mode = call_modes(&argv.join(" "), path, opts.as_ref());
            r.modes_read.insert((path.to_string(), false), mode.clone());
            let seed = (
                Rc::from(text),
                py::dirname(path),
                "python",
                path.to_string(),
                mode,
                None,
                String::new(),
                String::new(),
            );
            let since = Instant::now();
            self.walk(&b, vec![seed], &mut r)?;
            self.spent.add("program: walk", since);
            let since = Instant::now();
            narrow_scripts(tree, &mut r, &mut self.reached)?;
            self.spent.add("program: narrow", since);
            let since = Instant::now();
            if given.is_some() {
                r.environ.clear();
                let builds = std::mem::take(&mut r.builds);
                let asks = std::mem::take(&mut r.asks);
                let got = self.built(&b, &builds, &asks)?;
                r.files.extend(got.files.iter().cloned());
                r.links
                    .extend(got.links.iter().map(|(p, c)| (p.clone(), c.clone())));
            }
            self.spent.add("program: builds", since);
        }
        key_libraries(tree, &mut r, &mut self.shell_libraries)?;
        if !r.unresolved.is_empty() || !r.builds.is_empty() || r.runs_runci || !r.environ.is_empty()
        {
            let first_of = |all: &[String]| {
                all.first().map(|first| match all.len() {
                    1 => first.clone(),
                    n => format!("{first} (and {} more)", n - 1),
                })
            };
            let built: Vec<String> = r
                .builds
                .values()
                .flatten()
                .cloned()
                .collect::<BTreeSet<String>>()
                .into_iter()
                .collect();
            let builds = (!built.is_empty()).then(|| {
                let more = if built.len() > 3 {
                    format!(" and {} more", built.len() - 3)
                } else {
                    String::new()
                };
                format!("it builds {}{more}", built[..built.len().min(3)].join(", "))
            });
            let why: Vec<String> = [
                first_of(&r.unresolved),
                builds,
                r.runs_runci
                    .then(|| "it runs a lane of the dispatch script".to_string()),
                first_of(&r.environ),
            ]
            .into_iter()
            .flatten()
            .collect();
            self.unkeyed.insert(refused, why.join("; "));
            return Ok(None);
        }
        Ok(Some((b, r)))
    }

    /// `program_digest`: the digest of `program_record`, None where it has none.
    pub fn program_digest(
        &mut self,
        rev: &str,
        path: &str,
        argv: &[String],
        cwd: &str,
        env: &[String],
        reader: Option<EnvReader>,
    ) -> Result<Option<String>, Error> {
        Ok(self
            .program_record(rev, path, argv, cwd, env, reader)?
            .map(|rec| sha(canon(&rec).as_bytes())))
    }

    /// `machine_reader`: what this machine reports, once per channel.
    pub fn machine_reader(&mut self, channel: Option<&str>) -> Machine {
        let key = channel.map(String::from);
        if let Some(found) = self.machine.get(&key) {
            return found.clone();
        }
        let plus: Vec<String> = channel
            .filter(|c| !c.is_empty())
            .map(|c| vec![format!("+{c}")])
            .unwrap_or_default();
        let argv = |head: &str, tail: &str| -> Vec<String> {
            std::iter::once(head.to_string())
                .chain(plus.iter().cloned())
                .chain(std::iter::once(tail.to_string()))
                .collect()
        };
        let machine = match std::fs::read("/etc/machine-id") {
            Ok(data) => sha(bytes_strip(&data)),
            Err(_) => "unavailable".into(),
        };
        let cc = ask(&["cc".into(), "--version".into()]);
        let mut out = Machine::new();
        out.insert("rustc".into(), ask(&argv("rustc", "-vV")));
        out.insert("cargo".into(), ask(&argv("cargo", "-V")));
        out.insert(
            "cc".into(),
            py::splitlines(&cc)
                .first()
                .copied()
                .unwrap_or("")
                .to_string(),
        );
        out.insert(
            "python".into(),
            ask(&["python3".into(), "--version".into()]),
        );
        out.insert("machine".into(), machine);
        self.machine.insert(key, out.clone());
        out
    }

    /// `_env`: no lane's key holds the identity of the machine that reads it, which plans the
    /// lane and does not run it.
    fn env(&mut self, b: &Base, reader: Option<EnvReader>, tools: J) -> Result<J, Error> {
        let tree = &b.tree;
        let toolchain = tree.text(TOOLCHAIN)?.unwrap_or_default();
        let channel = channel_re().search(toolchain).map(|m| m.g(1).to_string());
        let upstream_text = tree.text(UPSTREAM)?.unwrap_or_default();
        let upstream = upstream_re()
            .search(upstream_text)
            .map(|m| m.whole().to_string());
        let mut machine = match reader {
            Some(read) => read(channel.as_deref()),
            None => self.machine_reader(channel.as_deref()),
        };
        machine.shift_remove("machine");
        let oid = |path: &str| -> Result<J, Error> { Ok(tree.oid(path)?.map_or(J::Null, J::s)) };
        Ok(J::Dict(vec![
            ("toolchain".into(), oid(TOOLCHAIN)?),
            ("tools".into(), tools),
            ("oracle_pin".into(), oid(ORACLE_PIN)?),
            ("upstream_version".into(), upstream.map_or(J::Null, J::s)),
            ("machine".into(), env_json(&machine)),
        ]))
    }

    /// `_unit`: the planner's unit for the lane (or one part of it), given the resources the
    /// lane's entry declares.
    fn unit(
        &mut self,
        b: &Base,
        lane: &str,
        part: Option<&str>,
        resources: Option<(i64, i64)>,
    ) -> Result<J, Error> {
        if !self.asks.contains_key(commit_of(&b.tree)) {
            let doors = runci_plan::tree_doors(&b.tree).map_err(Error::Uncaught)?;
            let asks = runci_plan::lane_asks(&b.text, &runci_plan::LaneTables::planner(), &doors)
                .map_err(Error::Uncaught)?;
            self.asks.insert(commit_of(&b.tree).to_string(), asks);
        }
        let asks = self.asks[commit_of(&b.tree)]
            .get(lane)
            .cloned()
            .unwrap_or_default();
        let image = match b.hosted.get(lane) {
            Some(hosted) if hosted.image => tree_image(&b.tree)?,
            _ => None,
        };
        Ok(runci_plan::unit(
            lane,
            &asks,
            part,
            resources,
            image.as_ref(),
        ))
    }

    /// `record`: what the digest hashes.
    pub fn record(
        &mut self,
        rev: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
        decls_from: Option<&str>,
    ) -> Result<J, Error> {
        let since = Instant::now();
        let got = self.record_now(rev, lane_id, reader, decls_from);
        self.spent.add("record", since);
        got
    }

    fn record_now(
        &mut self,
        rev: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
        decls_from: Option<&str>,
    ) -> Result<J, Error> {
        let ctx = self.context(rev, decls_from)?;
        let (lane, part) = split_id(lane_id);
        let a = self.analyse(&ctx, &lane, part.as_deref())?;
        let entry = ctx.decls[&lane].clone();
        let b = ctx.base.clone();
        let hosted = b.hosted.get(&lane).map_or(J::Null, |h| {
            J::Dict(vec![
                ("env".into(), env_json(&h.env)),
                (
                    "prep".into(),
                    J::List(
                        h.prep
                            .iter()
                            .map(|(e, argv)| J::List(vec![env_json(e), J::strs(argv.clone())]))
                            .collect(),
                    ),
                ),
            ])
        });
        let mut scripts: Vec<(&String, &String)> = a.scripts.iter().collect();
        scripts.sort();
        let resources = self.part_resources(&ctx, &lane, part.as_deref(), entry.resources)?;
        let unit = self.unit(&b, &lane, part.as_deref(), resources)?;
        let tools = lane_tools(&b.tree, &lane, &unit, a.scripts.keys())?;
        // The plan line names the image by its lock, so the line the lock holds is the environment.
        let locked = unit
            .get("image")
            .map(|image| locked_image(&b.tree, image))
            .transpose()?;
        let mut spec = J::Dict(vec![
            ("lane".into(), J::s(lane.clone())),
            ("part".into(), part.clone().map_or(J::Null, J::s)),
            ("fn".into(), J::s(b.dispatch[&lane].clone())),
            ("decl".into(), lane_decl::canonical(&entry)),
            ("unit".into(), unit),
            ("hosted".into(), hosted),
            ("runci".into(), a.runci.clone()),
            (
                "scripts".into(),
                J::List(
                    scripts
                        .into_iter()
                        .map(|(p, o)| J::strs([p.clone(), o.clone()]))
                        .collect(),
                ),
            ),
        ]);
        if let Some(line) = locked {
            spec.set("image", J::s(line));
        }
        let tree = &b.tree;
        let since = Instant::now();
        let (mut files, mut links, lock): (Vec<[String; 3]>, Vec<[String; 2]>, Vec<String>) =
            if !a.opaque.is_empty() {
                (
                    tree.entries()
                        .iter()
                        .filter(|(_, e)| e.is_blob())
                        .map(|(p, e)| listed(tree, p, e))
                        .collect::<Result<_, _>>()?,
                    b.gitlinks
                        .iter()
                        .map(|(p, c)| [p.clone(), c.clone()])
                        .collect(),
                    vec![],
                )
            } else {
                (
                    a.files
                        .iter()
                        .filter_map(|p| {
                            tree.entries().get(p).map(|e| {
                                let mut row = listed(tree, p, e)?;
                                if let Some(view) = a.views.get(p) {
                                    row[2] = view.clone();
                                }
                                Ok::<_, Error>(row)
                            })
                        })
                        .collect::<Result<_, _>>()?,
                    a.links
                        .iter()
                        .map(|(p, c)| [p.clone(), c.clone()])
                        .collect(),
                    a.lock.clone(),
                )
            };
        files.sort();
        links.sort();
        self.spent.add("record: listing", since);
        let since = Instant::now();
        let env = self.env(&b, reader, tools)?;
        self.spent.add("record: env", since);
        Ok(J::Dict(vec![
            ("schema".into(), J::s(SCHEMA)),
            ("lane".into(), J::s(lane_id)),
            ("opaque".into(), J::strs(a.opaque.clone())),
            ("spec".into(), spec),
            ("env".into(), env),
            (
                "inputs".into(),
                J::Dict(vec![
                    (
                        "files".into(),
                        J::List(files.into_iter().map(J::strs).collect()),
                    ),
                    (
                        "gitlinks".into(),
                        J::List(links.into_iter().map(J::strs).collect()),
                    ),
                    ("lock".into(), J::strs(lock)),
                ]),
            ),
        ]))
    }

    /// `digest`: D(L, t) as 64 lowercase hex digits.
    pub fn digest(
        &mut self,
        rev: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
        decls_from: Option<&str>,
    ) -> Result<String, Error> {
        Ok(digest_of(&self.record(rev, lane_id, reader, decls_from)?))
    }

    /// `digests`: each unit of G(rev) and its D(L, t), in G's order.
    pub fn digests(
        &mut self,
        rev: &str,
        reader: Option<EnvReader>,
        tables: &Tables,
    ) -> Result<Vec<(String, String)>, Error> {
        let units = self.lanes(rev, tables, None, true)?;
        let mut out = Vec::with_capacity(units.len());
        for unit in &units {
            let id = unit.get("id").and_then(J::as_str).unwrap_or_default();
            out.push((id.to_string(), self.digest(rev, id, reader, None)?));
        }
        Ok(out)
    }

    /// The planner's units of `b`'s tree under `planned`; once per tree and tables, since its
    /// parted lanes' listers run programs.
    fn plan(
        &mut self,
        rev: &str,
        b: &Base,
        planned: runci_plan::LaneTables,
    ) -> Result<Rc<Vec<J>>, Error> {
        let commit = commit_of(&b.tree);
        if let Some((_, _, found)) = self
            .plans
            .iter()
            .find(|(c, t, _)| c == commit && *t == planned)
        {
            return Ok(found.clone());
        }
        let parted = &planned.parted;
        // The parted lanes' listers run in a checkout of the tree: the root itself when its HEAD
        // is that tree and nothing tracked is modified, else the tree unpacked, whose gates build
        // in the root's artifact directory (`runci_plan::BUILD_CHECKOUT`).
        let mut unpacked: Option<TempDir> = None;
        let mut build_checkout: Option<PathBuf> = None;
        let cwd: PathBuf = if parted.is_empty() {
            std::env::current_dir().map_err(|e| Error::Uncaught(format!("OSError: {e}")))?
        } else {
            let head = git_line(&self.root, &["rev-parse", "HEAD^{tree}"])?;
            let dirty = git(
                &self.root,
                &["status", "--porcelain", "--untracked-files=no"],
            )?;
            if Some(head.as_str()) == b.tree.tree_id() && bytes_strip(&dirty).is_empty() {
                self.root.clone()
            } else {
                let tmp = unpack(&self.root, commit)?;
                let path = tmp.path.clone();
                unpacked = Some(tmp);
                build_checkout = Some(
                    std::fs::canonicalize(&self.root)
                        .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?,
                );
                path
            }
        };
        let doors = runci_plan::tree_doors(&b.tree).map_err(Error::Uncaught)?;
        let units = runci_plan::plan(
            &b.text,
            &b.hosted,
            &planned,
            &cwd,
            build_checkout.as_deref(),
            &doors,
        )
        .map_err(|err| match err {
            PlanError::Refused(m) => {
                digest_error(format!("the planner refuses the tree of {rev}: {m}"))
            }
            PlanError::Uncaught(m) => Error::Uncaught(m),
        })?;
        drop(unpacked);
        let units = Rc::new(units);
        self.plans
            .push((commit.to_string(), planned, units.clone()));
        Ok(units)
    }

    /// `lanes`: G(t), one dict per unit, in the dispatch table's order. `judged` is the tree a
    /// verdict is asked of, refused when a parted lane's function never reads its key; a tree
    /// only compared with it (a base) is planned by the parting its own script supports
    /// (`own_parting`).
    pub fn lanes(
        &mut self,
        rev: &str,
        tables: &Tables,
        decls_from: Option<&str>,
        judged: bool,
    ) -> Result<Vec<J>, Error> {
        let since = Instant::now();
        let got = self.lanes_now(rev, tables, decls_from, judged);
        self.spent.add("lanes", since);
        got
    }

    fn lanes_now(
        &mut self,
        rev: &str,
        tables: &Tables,
        decls_from: Option<&str>,
        judged: bool,
    ) -> Result<Vec<J>, Error> {
        let ctx = self.context(rev, decls_from)?;
        let b = ctx.base.clone();
        let mut planned = planner_tables(tables);
        planned.resources = ctx
            .decls
            .iter()
            .filter_map(|(lane, entry)| entry.resources.map(|r| (lane.clone(), r)))
            .collect();
        planned.image = runci_plan::tree_image(b.tree.text(BX_TOML)?.unwrap_or_default())
            .map_err(|m| digest_error(format!("the planner refuses the tree of {rev}: {m}")))?;
        if !judged {
            planned.parted = own_parting(&b.text, &planned.parted);
        }
        // A lane parted by a product is listed from it, which bx keeps by what it is made of. Where
        // no product can be had (a machine with no bx and none kept), and at a tree only compared
        // whose product cannot be made, the lane has no unit at all: it is unjudged there, never
        // planned under a key the product's units would not have.
        let mut unjudged: BTreeSet<String> = BTreeSet::new();
        let commit = commit_of(&b.tree).to_string();
        let products: Vec<String> = planned
            .parted
            .keys()
            .filter(|lane| runci_plan::product_of(lane).is_some())
            .cloned()
            .collect();
        for lane in products {
            match self.units(&lane, &commit) {
                Ok(units) => {
                    planned
                        .mem_by_part
                        .insert(lane.clone(), formal_units::mem_of(&units));
                    planned.listed.insert(lane, formal_units::parts_of(&units));
                }
                Err(err) if judged && !err.unavailable => {
                    return Err(digest_error(format!(
                        "the planner refuses the tree of {rev}: lane {lane} at {}: its units: {}",
                        short(&commit),
                        err.message
                    )));
                }
                Err(_) => {
                    planned.parted.shift_remove(&lane);
                    unjudged.insert(lane);
                }
            }
        }
        let since = Instant::now();
        let units = self.plan(rev, &b, planned)?;
        self.spent.add("lanes: plan", since);
        let name = |u: &J| u.get("name").and_then(J::as_str).unwrap_or("").to_string();
        let undeclared: BTreeSet<String> = units
            .iter()
            .map(|u| name(u).split(':').next().unwrap_or("").to_string())
            .filter(|l| !ctx.decls.contains_key(l))
            .collect();
        if !undeclared.is_empty() && decls_from.is_none() {
            return Err(digest_error(format!(
                "lane(s) with no readable entry in {}: {}",
                lane_decl::DECL_PATH,
                undeclared.into_iter().collect::<Vec<_>>().join(", ")
            )));
        }
        let mut out = Vec::new();
        for u in units.iter().cloned() {
            let id = name(&u);
            let (lane, part) = split_id(&id);
            let Some(entry) = ctx.decls.get(&lane) else {
                continue;
            };
            if unjudged.contains(&lane) {
                continue;
            }
            let cls = entry.cls.clone();
            let tier = entry.tier.clone();
            let opaque = !self
                .analyse(&ctx, &lane, part.as_deref())?
                .opaque
                .is_empty();
            out.push(J::Dict(vec![
                ("id".into(), J::s(id.clone())),
                ("lane".into(), J::s(lane)),
                ("part".into(), part.map_or(J::Null, J::s)),
                ("class".into(), J::s(cls)),
                ("tier".into(), J::s(tier)),
                ("opaque".into(), J::Bool(opaque)),
                ("unit".into(), u),
            ]));
        }
        Ok(out)
    }

    /// `explain`: why the lane is or is not selected between two trees.
    pub fn explain(
        &mut self,
        base: &str,
        head: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
    ) -> Result<String, Error> {
        let since = Instant::now();
        let got = self.explain_now(base, head, lane_id, reader);
        self.spent.add("explain", since);
        got
    }

    /// `narrow`: the tests of unit `lane_id` that the change from `base` to `head` moves, by the
    /// module that defines them: those of the modules of the files that differ, where every file
    /// that differs is a private module file of a test target and nothing else of the unit's record
    /// does. A unit base does not have, or any other change, runs whole.
    pub fn narrow_tests(
        &mut self,
        base: &str,
        head: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
    ) -> Result<Narrowing, Error> {
        let whole = |why: String| Narrowing { tests: None, why };
        let (base, head) = (self.commit(base)?, self.commit(head)?);
        let before = match self.record(&base, lane_id, reader, Some(&head)) {
            Ok(before) => before,
            Err(Error::Digest(err)) => {
                return Ok(whole(format!("no record of it at {}: {err}", &base[..12])))
            }
            Err(err) => return Err(err),
        };
        let after = self.record(&head, lane_id, reader, None)?;
        if canon(&before) == canon(&after) {
            return Ok(Narrowing {
                tests: Some(vec![]),
                why: "the change does not move it".into(),
            });
        }
        let null = J::Null;
        let field = |r: &J, k: &str| canon(r.get(k).unwrap_or(&null));
        let input = |r: &J, k: &str| canon(r.get("inputs").and_then(|i| i.get(k)).unwrap_or(&null));
        let empty = |r: &J| matches!(r.get("opaque"), Some(J::List(v)) if v.is_empty());
        if !empty(&before) || !empty(&after) {
            return Ok(whole("its inputs are the whole tree".into()));
        }
        for part in ["spec", "env"] {
            if field(&before, part) != field(&after, part) {
                return Ok(whole(format!("its {part} moves")));
            }
        }
        for kind in ["gitlinks", "lock"] {
            if input(&before, kind) != input(&after, kind) {
                return Ok(whole(format!("its {kind} move")));
            }
        }
        let rows = |r: &J| -> BTreeMap<String, String> {
            match r.get("inputs").and_then(|i| i.get("files")) {
                Some(J::List(items)) => items
                    .iter()
                    .map(|row| {
                        let path = py::py_str(if let J::List(v) = row {
                            v.first()
                        } else {
                            None
                        });
                        (path, canon(row))
                    })
                    .collect(),
                _ => BTreeMap::new(),
            }
        };
        let (old, new) = (rows(&before), rows(&after));
        if !old.keys().eq(new.keys()) {
            return Ok(whole("it gains or loses an input file".into()));
        }
        let changed: Vec<String> = new
            .iter()
            .filter(|(p, row)| old[*p] != **row)
            .map(|(p, _)| p.clone())
            .collect();
        let (lane, part) = split_id(lane_id);
        let ctx = self.context(&head, None)?;
        let base_ctx = self.context(&base, Some(&head))?;
        let a = self.analyse(&ctx, &lane, part.as_deref())?;
        let mut found: BTreeSet<TestFilter> = BTreeSet::new();
        for path in &changed {
            match self.module_tests(&ctx, &base_ctx, &a, path)? {
                Ok(got) => found.extend(got),
                Err(why) => return Ok(whole(format!("{path} {why}"))),
            }
        }
        // A module's prefix holds its descendants' tests.
        let kept: Vec<TestFilter> = found
            .iter()
            .filter(|f| {
                !found
                    .iter()
                    .any(|o| o != *f && o.0 == f.0 && o.1 == f.1 && f.2.starts_with(o.2.as_str()))
            })
            .cloned()
            .collect();
        Ok(Narrowing {
            tests: Some(kept),
            why: format!(
                "only private test module file(s) move: {}",
                changed.join(", ")
            ),
        })
    }

    /// `_module_tests`: (package, test target, module path prefix) of each test target that loads
    /// the changed file `path` of analysis `a` and whose tests one of its `cargo test` calls runs; the
    /// reason when a change of it may move more than those modules' tests.
    fn module_tests(
        &mut self,
        ctx: &Ctx,
        base_ctx: &Ctx,
        a: &Analysis,
        path: &str,
    ) -> Result<Result<Vec<TestFilter>, String>, Error> {
        if !path.ends_with(".rs") {
            return Ok(Err("is no Rust source".into()));
        }
        let tree = &ctx.base.tree;
        let Some((ws_root, key, d)) = local_package(&ctx.base.spaces, path) else {
            return Ok(Err("is in no local package".into()));
        };
        if !path.starts_with(&format!("{d}/tests/")) {
            return Ok(Err("is no file of a package's tests directory".into()));
        }
        for (side, c) in [("head", ctx), ("base", base_ctx)] {
            let text = c.base.tree.text(path)?.unwrap_or_default();
            if !crate::rust_items::private_module(text) {
                return Ok(Err(format!(
                    "declares an item that may reach past its module at {side}"
                )));
            }
        }
        for named in a.why.named.keys() {
            let one: HashSet<String> = [named.clone()].into_iter().collect();
            if lane_graph::held_by(path, &one) {
                return Ok(Err(format!("is named by a text the unit runs ({named})")));
            }
        }
        for pattern in &a.why.globs {
            if tree
                .glob(pattern)
                .map_err(Error::Digest)?
                .iter()
                .any(|p| p == path)
            {
                return Ok(Err(format!("is declared by the unit's entry ({pattern})")));
            }
        }
        for other in &a.files {
            if other == path || !other.ends_with(".rs") || tree.oid(other)?.is_none() {
                continue;
            }
            let owner = local_package(&ctx.base.spaces, other).map(|(_, _, d)| d);
            let places = lane_graph::named_places(tree, other, owner.as_deref(), &mut self.scans)?;
            if lane_graph::held_by(path, &places) {
                return Ok(Err(format!("is named by {other}")));
            }
        }
        let (kinds, roots) = lane_graph::package_targets_of(tree, &d)?;
        if roots.contains(path) {
            return Ok(Err("is a target's root".into()));
        }
        let Some(targets) = a.why.tests.get(&(ws_root.clone(), key.clone())) else {
            return Ok(Err(
                "is in a package no cargo test of the unit runs the tests of".into(),
            ));
        };
        let left = match targets {
            None => BTreeSet::new(),
            Some(t) => {
                let under = tree.under(&d);
                let files: Vec<&String> = under.iter().collect();
                lane_graph::untargeted(tree, &d, &files, t)?
            }
        };
        let name = ctx.base.spaces[&ws_root].packages[&key].name.clone();
        let mut out = vec![];
        for (target, places) in kinds.get("tests").into_iter().flatten() {
            let Some(root) = places.first() else { continue };
            let mut modules: BTreeSet<Vec<String>> = BTreeSet::new();
            for c in [ctx, base_ctx] {
                match lane_graph::module_of(&c.base.tree, root, path, &mut self.scans)? {
                    lane_graph::Module::Not => {}
                    lane_graph::Module::Unknown(why) => {
                        return Ok(Err(format!(
                            "may be loaded by test target {target} otherwise: {why}"
                        )))
                    }
                    lane_graph::Module::At(names) => {
                        modules.insert(names);
                    }
                }
            }
            for names in modules {
                if left.contains(root) {
                    return Ok(Err(format!(
                        "is loaded by test target {target}, which no cargo test of the unit runs"
                    )));
                }
                out.push((
                    name.clone(),
                    target.clone(),
                    format!("{}::", names.join("::")),
                ));
            }
        }
        if out.is_empty() {
            return Ok(Err("is loaded by no test target of its package".into()));
        }
        Ok(Ok(out))
    }

    fn explain_now(
        &mut self,
        base: &str,
        head: &str,
        lane_id: &str,
        reader: Option<EnvReader>,
    ) -> Result<String, Error> {
        let after = self.record(head, lane_id, reader, None)?;
        let d_after = digest_of(&after);
        let before = match self.record(base, lane_id, reader, Some(head)) {
            Ok(before) => before,
            Err(Error::Digest(err)) => return Ok(format!("{lane_id}: selected -- it has no digest at {base} ({err}); D at {head} is {d_after}")),
            Err(err) => return Err(err),
        };
        let d_before = digest_of(&before);
        let lent = self
            .context(base, Some(head))?
            .borrowed
            .contains(&split_id(lane_id).0);
        let note: Vec<String> = if lent {
            vec![format!(
                "  {base} has no entry for the lane in {}: read with {head}'s",
                lane_decl::DECL_PATH
            )]
        } else {
            vec![]
        };
        if d_before == d_after {
            let mut lines = vec![format!(
                "{lane_id}: not selected -- D is {d_after} at both {base} and {head}"
            )];
            lines.extend(note);
            return Ok(lines.join("\n"));
        }
        let mut lines = vec![format!(
            "{lane_id}: selected -- D moves from {d_before} at {base} to {d_after} at {head}"
        )];
        lines.extend(note);
        // An opaque side's inputs are the whole tree: each side says so, or a lane that stopped
        // being opaque reads as one that lost most of the tree.
        let opaque_before = strings(before.get("opaque"));
        if !opaque_before.is_empty() {
            lines.push(format!(
                "  opaque at {base} (its inputs there are the whole tree): {}",
                opaque_before.join("; ")
            ));
        }
        let opaque = strings(after.get("opaque"));
        if !opaque.is_empty() {
            lines.push(format!(
                "  opaque (its inputs are the whole tree): {}",
                opaque.join("; ")
            ));
        }
        let null = J::Null;
        for part in ["spec", "env"] {
            let keys = |r: &J| -> Vec<String> {
                match r.get(part) {
                    Some(J::Dict(items)) => items.iter().map(|(k, _)| k.clone()).collect(),
                    _ => vec![],
                }
            };
            let all: BTreeSet<String> = keys(&before).into_iter().chain(keys(&after)).collect();
            let value = |r: &J, k: &str| canon(r.get(part).and_then(|p| p.get(k)).unwrap_or(&null));
            let changed: Vec<String> = all
                .into_iter()
                .filter(|k| value(&before, k) != value(&after, k))
                .collect();
            if !changed.is_empty() {
                lines.push(format!("  {part} differs in: {}", changed.join(", ")));
            }
        }
        let runci = |r: &J| {
            r.get("spec")
                .and_then(|s| s.get("runci"))
                .cloned()
                .unwrap_or(J::Null)
        };
        lines.extend(runci_lines(&runci(&before), &runci(&after)));
        for kind in ["files", "gitlinks", "lock"] {
            let items = |r: &J| -> Vec<J> {
                match r.get("inputs").and_then(|i| i.get(kind)) {
                    Some(J::List(items)) => items.clone(),
                    _ => vec![],
                }
            };
            let old: BTreeSet<String> = items(&before)
                .iter()
                .map(|x| dumps(x, Dump::DEFAULT))
                .collect();
            let new: BTreeSet<String> = items(&after)
                .iter()
                .map(|x| dumps(x, Dump::DEFAULT))
                .collect();
            let (added, removed, changed): (Vec<String>, Vec<String>, Vec<String>) = if kind
                == "lock"
            {
                (
                    new.difference(&old).cloned().collect(),
                    old.difference(&new).cloned().collect(),
                    vec![],
                )
            } else {
                let by_path = |set: &BTreeSet<String>, list: &[J]| -> IndexMap<String, String> {
                    let _ = set;
                    list.iter()
                        .map(|x| {
                            let path = match x {
                                J::List(v) => py::py_str(v.first()),
                                _ => String::new(),
                            };
                            (path, dumps(x, Dump::DEFAULT))
                        })
                        .collect()
                };
                let old_paths = by_path(&old, &items(&before));
                let new_paths = by_path(&new, &items(&after));
                let mut added: Vec<String> = new_paths
                    .keys()
                    .filter(|p| !old_paths.contains_key(*p))
                    .cloned()
                    .collect();
                let mut removed: Vec<String> = old_paths
                    .keys()
                    .filter(|p| !new_paths.contains_key(*p))
                    .cloned()
                    .collect();
                let mut changed: Vec<String> = new_paths
                    .iter()
                    .filter(|(p, x)| old_paths.get(*p).is_some_and(|o| o != *x))
                    .map(|(p, _)| p.clone())
                    .collect();
                added.sort();
                removed.sort();
                changed.sort();
                (added, removed, changed)
            };
            for (word, items) in [("changed", changed), ("added", added), ("removed", removed)] {
                if !items.is_empty() {
                    let more = if items.len() > 40 {
                        format!(" and {} more", items.len() - 40)
                    } else {
                        String::new()
                    };
                    let first: Vec<String> = items.iter().take(40).cloned().collect();
                    lines.push(format!(
                        "  {kind} {word} ({}): {}{more}",
                        items.len(),
                        first.join(", ")
                    ));
                    // What made each an input, read where it is one: a removed path at the base.
                    if kind != "lock" {
                        lines.extend(if word == "removed" {
                            self.origin_lines(base, lane_id, Some(head), &first)?
                        } else {
                            self.origin_lines(head, lane_id, None, &first)?
                        });
                    }
                }
            }
        }
        Ok(lines.join("\n"))
    }

    /// `_origin_lines`: for `explain`, what made each of `paths` an input of the unit at `rev`
    /// ([`origin`]), the paths of one reason on one line; none where the unit is opaque there.
    fn origin_lines(
        &mut self,
        rev: &str,
        lane_id: &str,
        decls_from: Option<&str>,
        paths: &[String],
    ) -> Result<Vec<String>, Error> {
        let ctx = self.context(rev, decls_from)?;
        let (lane, part) = split_id(lane_id);
        let a = match self.analyse(&ctx, &lane, part.as_deref()) {
            Ok(a) => a,
            Err(Error::Digest(_) | Error::Graph(_)) => return Ok(vec![]),
            Err(err) => return Err(err),
        };
        if !a.opaque.is_empty() {
            return Ok(vec![]);
        }
        let tree = &ctx.base.tree;
        let held: std::cell::OnceCell<BTreeSet<String>> = std::cell::OnceCell::new();
        let in_graph = |path: &str| {
            held.get_or_init(|| lane_graph::manifest_inputs(tree).0)
                .contains(path)
        };
        let mut grouped: IndexMap<String, Vec<&String>> = IndexMap::new();
        for path in paths {
            grouped
                .entry(origin(&a, path, &in_graph))
                .or_default()
                .push(path);
        }
        Ok(grouped
            .into_iter()
            .map(|(why, items)| {
                let more = if items.len() > 5 {
                    format!(" and {} more", items.len() - 5)
                } else {
                    String::new()
                };
                let first: Vec<&str> = items.iter().take(5).map(|p| p.as_str()).collect();
                format!("    {why}: {}{more}", first.join(", "))
            })
            .collect())
    }

    /// `select`: the unit ids of G(head) whose digest differs from base's, or that base lacks.
    pub fn select(
        &mut self,
        base: &str,
        head: &str,
        reader: Option<EnvReader>,
        tables: &Tables,
    ) -> Result<Vec<String>, Error> {
        Ok(self.select_counted(base, head, reader, tables)?.0)
    }

    /// `select`, with the number of units of `head`.
    fn select_counted(
        &mut self,
        base: &str,
        head: &str,
        reader: Option<EnvReader>,
        tables: &Tables,
    ) -> Result<(Vec<String>, usize), Error> {
        let units = self.lanes(head, tables, None, true)?;
        let mut out = Vec::new();
        for u in &units {
            let id = u.get("id").and_then(J::as_str).unwrap_or("").to_string();
            let before = match self.digest(base, &id, reader, Some(head)) {
                Ok(d) => d,
                Err(Error::Digest(_)) => {
                    out.push(id);
                    continue;
                }
                Err(err) => return Err(err),
            };
            if before != self.digest(head, &id, reader, None)? {
                out.push(id);
            }
        }
        Ok((out, units.len()))
    }

    /// `plan_for_paths`: Sel between the tree of `rev` and that tree with `paths` changed and
    /// nothing else, each path holding its content at `source`, or no file where `source` has
    /// none; without `source`, its content with a line added (a path `rev` does not have is added
    /// holding one). Both trees are read on one machine (`_one_machine`). (the unit ids it
    /// selects, the number of units of the changed tree).
    pub fn plan_for_paths(
        &mut self,
        rev: &str,
        paths: &[String],
        source: Option<&str>,
        tables: &Tables,
    ) -> Result<(Vec<String>, usize), Error> {
        let _scope = ScratchObjects::open(&self.root)?;
        let (base, changed) = self.paths_commit(rev, paths, source)?;
        self.select_counted(&base, &changed, Some(&one_machine), tables)
    }

    /// The commit `rev` names and a commit, which no ref names, of its tree with `paths`
    /// changed as `plan_for_paths` says. The same change of the same commit is the same commit.
    /// Only inside a [`ScratchObjects`] of the root (`_changed_commit`): the commit and its
    /// objects are the scope's, read while the caller holds it and never in the repository.
    pub fn paths_commit(
        &self,
        rev: &str,
        paths: &[String],
        source: Option<&str>,
    ) -> Result<(String, String), Error> {
        if !ScratchObjects::is_held(&self.root) {
            return Err(Error::Uncaught(format!(
                "RuntimeError: a commit made to be read is written in a scratch_objects scope of {} alone",
                self.root.display()
            )));
        }
        let base = git_line(
            &self.root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        let tree = Corpus::commit(&self.root, &base)?;
        let origin = source.map(|s| Corpus::commit(&self.root, s)).transpose()?;
        let index = ScratchIndex::new(&self.root)?;
        index.run(&["read-tree", &base], None)?;
        for path in paths {
            let now = tree.entries().get(path.as_str());
            let (content, mode) = match &origin {
                Some(origin) => match origin.entries().get(path.as_str()) {
                    None => {
                        index.run(&["update-index", "--force-remove", "--", path], None)?;
                        continue;
                    }
                    Some(Entry::Gitlink { commit }) => {
                        let info = format!("160000,{commit},{path}");
                        index.run(&["update-index", "--add", "--cacheinfo", &info], None)?;
                        continue;
                    }
                    Some(entry) => (
                        origin.read(path)?.unwrap_or_default().to_vec(),
                        entry.mode().to_string(),
                    ),
                },
                None => {
                    if matches!(now, Some(Entry::Gitlink { .. })) {
                        return Err(digest_error(format!(
                            "{path} is a submodule: give --from to say what its pin moves to"
                        )));
                    }
                    let mut content = tree.read(path)?.unwrap_or_default().to_vec();
                    content.push(b'\n');
                    (content, now.map_or("100644", |e| e.mode()).to_string())
                }
            };
            let oid = index.run(&["hash-object", "-w", "--stdin"], Some(&content))?;
            let info = format!("{mode},{oid},{path}");
            index.run(&["update-index", "--add", "--cacheinfo", &info], None)?;
        }
        let written = index.run(&["write-tree"], None)?;
        let changed = index.run(
            &[
                "commit-tree",
                &written,
                "-p",
                &base,
                "-m",
                "lane_digest --plan-for-paths",
            ],
            None,
        )?;
        Ok((base, changed))
    }
}

/// `_changed_commit`'s git: an index of its own, removed with it, the objects of the caller's
/// [`ScratchObjects`], and a fixed name and time, so the same change on the same commit is the same
/// commit and an analysis made for one run is found by the next.
struct ScratchIndex {
    root: PathBuf,
    dir: TempDir,
}

impl ScratchIndex {
    fn new(root: &Path) -> Result<ScratchIndex, Error> {
        let dir = TempDir::new("wz-plan-for-paths-")
            .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
        Ok(ScratchIndex {
            root: root.to_path_buf(),
            dir,
        })
    }

    /// `git args...` over this index, `data` on its stdin: its stdout, stripped.
    fn run(&self, args: &[&str], data: Option<&[u8]>) -> Result<String, Error> {
        let mut cmd = wz_corpus::git::command(&self.root, args);
        cmd.env("GIT_INDEX_FILE", self.dir.path.join("index"))
            .env("GIT_AUTHOR_NAME", "lane_digest")
            .env("GIT_AUTHOR_EMAIL", "lane_digest@invalid")
            .env("GIT_COMMITTER_NAME", "lane_digest")
            .env("GIT_COMMITTER_EMAIL", "lane_digest@invalid")
            .env("GIT_AUTHOR_DATE", "@0 +0000")
            .env("GIT_COMMITTER_DATE", "@0 +0000")
            .stdin(if data.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
        if let (Some(data), Some(mut stdin)) = (data, child.stdin.take()) {
            stdin
                .write_all(data)
                .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
        }
        let done = child
            .wait_with_output()
            .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
        if !done.status.success() {
            return Err(Error::Git(format!(
                "git {} in {}: {}",
                args.join(" "),
                self.root.display(),
                py::strip(&py::decode_replace(&done.stderr))
            )));
        }
        Ok(py::strip(&py::decode_replace(&done.stdout)).to_string())
    }
}

/// `_one_machine`: one machine's report for every channel, so two trees compared on it differ
/// only where the toolchain file does, whose blob the env holds.
fn one_machine(_: Option<&str>) -> Machine {
    ["rustc", "cargo", "cc", "python", "machine"]
        .iter()
        .map(|k| (k.to_string(), "one".to_string()))
        .collect()
}

/// `_chain`: `text` and the texts that reached it, each the first to run, import or declare the
/// one before it (`Analysis.via`), up to what started the walk.
fn chain(a: &Analysis, text: &str) -> String {
    let mut seen: Vec<&str> = vec![text];
    while seen.len() < 12 {
        let Some(next) = seen.last().and_then(|last| a.via.get(*last)) else {
            break;
        };
        if seen.contains(&next.as_str()) {
            break;
        }
        seen.push(next);
    }
    seen.join(" <- ")
}

/// The readings that made a path an input, as `explain` says them: the first, with how the lane
/// reached its text, and how many others there are.
fn said_readings(a: &Analysis, readings: &[Reading]) -> String {
    let Some((text, parent)) = readings.first() else {
        return "this reader".to_string();
    };
    // A reading of a module names what its importer's names reach: the importer is the one that
    // queued it, and the chain above is how the lane first reached that importer.
    let shown = if parent.is_empty() {
        chain(a, text)
    } else {
        format!("{text} <- {}", chain(a, parent))
    };
    match readings.len() {
        1 => shown,
        n => format!("{shown} and {} other reading(s)", n - 1),
    }
}

/// `_origin`: why `path` is an input of analysis `a` (`Analysis.why`): the text that names it,
/// the directory it is under and the text that names that, the glob of the entry it matches, the
/// cargo graph a text asks about, or the build of a package; `in_graph` says whether the graph is
/// read from a path.
pub fn origin(a: &Analysis, path: &str, in_graph: &dyn Fn(&str) -> bool) -> String {
    if path == RUNCI && a.runci.get("unit").and_then(J::as_str) == Some("file") {
        let why: Vec<String> = match a.runci.get("why") {
            Some(J::List(items)) => items.iter().map(|i| py::py_str(Some(i))).collect(),
            _ => vec![],
        };
        return format!("the dispatch script is an input whole ({})", why.join("; "));
    }
    let why = &a.why;
    if let Some(readings) = why.named.get(path) {
        return format!("named by {}", said_readings(a, readings));
    }
    let holder = why
        .named
        .keys()
        .filter(|k| k.is_empty() || path.starts_with(&format!("{k}/")))
        .max_by_key(|k| k.len());
    if let Some(holder) = holder {
        let place = if holder.is_empty() {
            "the whole tree".to_string()
        } else {
            format!("{holder}/")
        };
        return format!(
            "under {place}, named by {}",
            said_readings(a, &why.named[holder])
        );
    }
    let globs: Vec<&str> = why
        .globs
        .iter()
        .filter(|g| glob_regex(g).is_ok_and(|re| re.fullmatch(path).is_some()))
        .map(String::as_str)
        .collect();
    if !globs.is_empty() {
        return format!(
            "matched by {}, which the lane's entry declares",
            globs.join(", ")
        );
    }
    if let Some(graph) = why.graph.as_ref().filter(|_| in_graph(path)) {
        let how = if a.views.get(path).map(String::as_str) == Some(PRESENT) {
            "there or not"
        } else {
            "read"
        };
        return format!(
            "{how} for the cargo graph, which {} asks about",
            said_readings(a, graph)
        );
    }
    if let Some(format) = why
        .format
        .as_ref()
        .filter(|_| lane_graph::format_file(path) || a.links.contains_key(path))
    {
        return format!(
            "read by cargo fmt, which {} runs in a workspace this reader cannot tell",
            said_readings(a, format)
        );
    }
    // A path under no workspace it builds is a path dependency or a submodule one of them reaches.
    let under: Vec<&String> = why
        .builds
        .keys()
        .filter(|r| r.is_empty() || path.starts_with(&format!("{r}/")))
        .collect();
    let roots: Vec<&String> = if under.is_empty() {
        why.builds.keys().collect()
    } else {
        under
    };
    if roots.is_empty() {
        return "no reading of this analysis names it".to_string();
    }
    let keys: Vec<&str> = roots
        .iter()
        .flat_map(|r| why.builds[*r].iter().map(String::as_str))
        .collect();
    let listed = if a.views.contains_key(path) {
        " (its scan, test code left out)"
    } else {
        ""
    };
    let more = if keys.len() > 6 {
        format!(" and {} more", keys.len() - 6)
    } else {
        String::new()
    };
    let places: Vec<&str> = roots
        .iter()
        .map(|r| if r.is_empty() { "." } else { r.as_str() })
        .collect();
    format!(
        "a source{listed} of the build in {} of {}{more}",
        places.join(", "),
        keys[..keys.len().min(6)].join(", ")
    )
}

/// `_runci_lines`: what `explain` says of the dispatch script.
fn runci_lines(before: &J, after: &J) -> Vec<String> {
    let mut out = Vec::new();
    if after.get("unit").and_then(J::as_str) == Some("file") {
        let why: Vec<String> = match after.get("why") {
            Some(J::List(items)) => items.iter().map(|i| py::py_str(Some(i))).collect(),
            _ => vec![],
        };
        out.push(format!("  {RUNCI} is an input whole: {}", why.join("; ")));
    }
    let defs = |r: &J| -> IndexMap<String, String> {
        match r.get("defs") {
            Some(J::List(items)) => items
                .iter()
                .filter_map(|d| match d {
                    J::List(pair) if pair.len() == 2 => {
                        Some((py::py_str(pair.first()), py::py_str(pair.get(1))))
                    }
                    _ => None,
                })
                .collect(),
            _ => IndexMap::new(),
        }
    };
    let (old, new) = (defs(before), defs(after));
    let mut changed: Vec<&String> = new
        .keys()
        .filter(|n| old.get(*n).is_some_and(|o| *o != new[*n]))
        .collect();
    let mut added: Vec<&String> = new.keys().filter(|n| !old.contains_key(*n)).collect();
    let mut removed: Vec<&String> = old.keys().filter(|n| !new.contains_key(*n)).collect();
    changed.sort();
    added.sort();
    removed.sort();
    for (word, names) in [("changed", changed), ("added", added), ("removed", removed)] {
        if !names.is_empty() {
            out.push(format!(
                "  {RUNCI} definitions {word}: {}",
                names.into_iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
    }
    if let (Some(a), Some(b)) = (before.get("top"), after.get("top")) {
        if a != b {
            out.push(format!(
                "  {RUNCI} code outside its functions changed (every lane runs it)"
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests;

/// The strings of a list a record holds; none for a key it does not hold.
fn strings(v: Option<&J>) -> Vec<String> {
    match v {
        Some(J::List(items)) => items.iter().map(|i| py::py_str(Some(i))).collect(),
        _ => vec![],
    }
}

/// `tier_findings`: an opaque lane is never presubmit, since every change would select it.
/// `opaque` is {lane: why its inputs are the whole tree}.
pub fn tier_findings(
    decls: &IndexMap<String, LaneDecl>,
    opaque: &IndexMap<String, Vec<String>>,
) -> Vec<String> {
    opaque
        .iter()
        .filter(|(lane, _)| decls.get(*lane).is_some_and(|e| e.tier == "presubmit"))
        .map(|(lane, why)| {
            format!(
                "lane {lane} is presubmit and opaque (its inputs are the whole tree): declare \
                 what it reads in {} or make it postsubmit; {}",
                lane_decl::DECL_PATH,
                why.join("; ")
            )
        })
        .collect()
}

/// `declaration_findings`: what an entry of any tier names that the tree does not hold. A package no
/// workspace has makes its lane opaque, which a postsubmit lane may be for a command this reader
/// cannot read; a name that went stale is no such debt.
pub fn declaration_findings(
    decls: &IndexMap<String, LaneDecl>,
    tree: &Corpus,
    spaces: &IndexMap<String, Workspace>,
) -> Result<Vec<String>, Error> {
    let mut out = vec![];
    for (lane, entry) in decls {
        let is_package = |spec: &str| !lane_graph::resolve(spaces, spec).is_empty();
        for why in lane_decl::unresolved(entry, tree, &is_package)? {
            out.push(format!(
                "lane {lane}: {why}; its key does not hold what that stood for: correct it in {}",
                lane_decl::DECL_PATH
            ));
        }
    }
    Ok(out)
}

/// `check`: every declared lane of HEAD has a digest, read with a fixed machine, every entry names
/// what HEAD holds, and no presubmit lane is opaque.
pub fn check(root: &Path) -> Result<i32, Error> {
    let fixed = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "check".to_string()))
            .collect()
    };
    let mut d = Digester::new(root);
    let ctx = match d.context("HEAD", None) {
        Ok(ctx) => ctx,
        Err(Error::Digest(err)) => {
            eprintln!("lane_digest: FAIL -- {err}");
            return Ok(1);
        }
        Err(err) => return Err(err),
    };
    let mut failed = 0;
    let mut opaque: IndexMap<String, Vec<String>> = IndexMap::new();
    for lane in ctx.base.dispatch.keys() {
        match d.record("HEAD", lane, Some(&fixed), None) {
            Ok(rec) => {
                let why = strings(rec.get("opaque"));
                if !why.is_empty() {
                    opaque.insert(lane.clone(), why);
                }
            }
            Err(Error::Digest(err)) | Err(Error::Graph(err)) => {
                eprintln!("lane_digest: FAIL -- lane {lane}: {err}");
                failed += 1;
            }
            Err(Error::Uncaught(err)) if err.starts_with("KeyError: ") => {
                eprintln!(
                    "lane_digest: FAIL -- lane {lane}: {}",
                    &err["KeyError: ".len()..]
                );
                failed += 1;
            }
            Err(err) => return Err(err),
        }
    }
    let mut findings = declaration_findings(&ctx.decls, &ctx.base.tree, &ctx.base.spaces)?;
    findings.extend(tier_findings(&ctx.decls, &opaque));
    for finding in findings {
        eprintln!("lane_digest: FAIL -- {finding}");
        failed += 1;
    }
    failed += guard_selection(
        &mut d,
        &ctx,
        GUARD_TESTS,
        GUARD_UNMOVED,
        &Tables::default(),
        &mut std::io::stderr(),
    )?;
    failed += guard_programs(&mut d, &ctx, GUARD_RUNS, GUARD_SOURCE, Some(&fixed))?;
    if failed > 0 {
        return Ok(1);
    }
    let shown = if opaque.is_empty() {
        "none".to_string()
    } else {
        let lanes: Vec<&str> = opaque.keys().map(String::as_str).collect();
        lanes.join(" ")
    };
    println!(
        "lane_digest: OK -- {} lane(s) digested at HEAD; {} opaque (always selected): {shown}",
        ctx.base.dispatch.len(),
        opaque.len()
    );
    Ok(0)
}

/// The change `check` plans at HEAD to guard the selection: a line added to each integration
/// test of one crate, which builds nothing but that crate's tests. None of these is moved by it: a
/// lint that reads python alone; the selftest of a module that imports the configuration reader,
/// whose top-level paths join the root with crates/ for readers that selftest never calls; and
/// one that asks cargo about the graph, which reads that a test is there and not what it holds.
pub const GUARD_TESTS: &str = "crates/wz-session-mcu/tests";
pub const GUARD_UNMOVED: &[&str] = &[
    "C0:python_floor_lint",
    "C0:doc_rows.selftest",
    "C0:build_normalization.selftest",
];

/// `_guard_selection`: plans a line added to each Rust source under `tests_dir` at ctx's commit
/// and writes to `said` what it moves and how long the plan took; the number of findings: no
/// source to change, nothing moved, or a unit of `unmoved` moved, which it explains (`explain`).
pub fn guard_selection(
    d: &mut Digester,
    ctx: &Ctx,
    tests_dir: &str,
    unmoved: &[&str],
    tables: &Tables,
    said: &mut dyn Write,
) -> Result<usize, Error> {
    let tree = &ctx.base.tree;
    let tests: Vec<String> = tree
        .under(tests_dir)
        .into_iter()
        .filter(|p| p.ends_with(".rs"))
        .collect();
    let say = |said: &mut dyn Write, line: String| {
        // A closed stream ends the saying, not the verdict.
        let _ = writeln!(said, "{line}");
    };
    if tests.is_empty() {
        say(
            said,
            format!(
                "lane_digest: FAIL -- the selection guard changes the integration tests under \
                 {tests_dir}, and the tree has none: name another crate's"
            ),
        );
        return Ok(1);
    }
    let _scope = ScratchObjects::open(&d.root)?;
    let start = Instant::now();
    let planned = d
        .paths_commit(commit_of(tree), &tests, None)
        .and_then(|(base, changed)| {
            let (moved, total) = d.select_counted(&base, &changed, Some(&one_machine), tables)?;
            Ok((base, changed, moved, total))
        });
    let (base, changed, moved, total) = match planned {
        Ok(got) => got,
        Err(Error::Digest(err) | Error::Graph(err) | Error::Git(err)) => {
            say(
                said,
                format!("lane_digest: FAIL -- the selection guard could not plan: {err}"),
            );
            return Ok(1);
        }
        Err(err) => return Err(err),
    };
    let seconds = start.elapsed().as_secs_f64();
    let mut findings: Vec<String> = Vec::new();
    if moved.is_empty() {
        findings.push("it moves no unit, so no lane builds those tests".into());
    }
    for unit in unmoved {
        if moved.iter().any(|id| id == unit) {
            let why = d.explain(&base, &changed, unit, Some(&one_machine))?;
            findings.push(format!(
                "it moves {unit}, which reads no Rust source:\n{why}"
            ));
        }
    }
    for finding in &findings {
        say(
            said,
            format!(
                "lane_digest: FAIL -- a line added to {} test file(s) under {tests_dir}: {finding}",
                tests.len()
            ),
        );
    }
    say(
        said,
        format!(
            "lane_digest: a line added to {} test file(s) under {tests_dir} moves {} of {total} \
             unit(s), planned in {seconds:.1} s",
            tests.len(),
            moved.len()
        ),
    );
    Ok(findings.len())
}

/// The programs a plan runs for a value a lane captures whose output `check` holds kept across a
/// change to a crate's source (`guard_programs`), each a path and the words it is given: each
/// reads the tree's declarations, or asks cargo about the graph, alone.
pub const GUARD_PROGRAMS: &[&str] = &["scripts/wz-verify.sh nostd_workspace_members"];
/// The runs `check` holds keyed, each printing what it reads of the tree's declarations (the
/// platform declaration reads crate sources too): a plan reads each back while those stand.
pub const GUARD_KEYED: &[&str] = &[
    "scripts/lib/wz_package.py --required-platforms",
    "scripts/lib/wz_package.py --lane-plan linux-x86_64-glibc",
    "scripts/lib/no_allocator_link_gate.py --zephyr-build-values",
    "scripts/lib/offline_build.py --firmware-field mcu-admin-node target",
    "scripts/lib/fuzz_seeds.py --reads pcap",
    "scripts/lib/wz_config.py --build-cargo-args coop",
    "scripts/lib/wz_config.py --resolve-build pico",
];
/// The runs `check` holds keyless: what each prints is the machine's (its environment), which no
/// key of the tree holds.
pub const GUARD_UNKEYED: &[&str] = &[
    "scripts/lib/wz_package.py --ready",
    "scripts/lib/wz_config.py --pico-config-h query",
];
pub const GUARD_SOURCE: &str = "crates/wz-session-core/src/lib.rs";

/// The runs a program guard holds: `kept` keyed and kept across a line added to the source,
/// `keyed` keyed, `unkeyed` keyless for what it reads of the environment.
#[derive(Clone, Copy)]
pub struct GuardRuns<'a> {
    pub kept: &'a [&'a str],
    pub keyed: &'a [&'a str],
    pub unkeyed: &'a [&'a str],
}

/// The runs `check` holds.
pub const GUARD_RUNS: GuardRuns<'static> = GuardRuns {
    kept: GUARD_PROGRAMS,
    keyed: GUARD_KEYED,
    unkeyed: GUARD_UNKEYED,
};

/// `_guard_argv`: a command of a guard as the argv a lane runs it with: a shell script (the
/// wrapper of the gates) under `bash`, any other under `python3`, then the path and its words.
fn guard_argv(command: &str) -> (String, Vec<String>) {
    let words: Vec<&str> = command.split_whitespace().collect();
    let path = words.first().copied().unwrap_or("").to_string();
    let interpreter = if path.ends_with(".sh") {
        "bash"
    } else {
        "python3"
    };
    let argv = std::iter::once(interpreter)
        .chain(words.iter().copied())
        .map(str::to_string)
        .collect();
    (path, argv)
}

/// `_guard_programs`: keys a run of each of `runs.kept` (a path and the words it is given) at
/// ctx's commit and at that commit with a line added to `source`, and each of `runs.keyed` and
/// `runs.unkeyed` at ctx's commit; the number of findings: a run of `kept` with no key or one
/// the line moves, one of `keyed` with no key, one of `unkeyed` with a key or with none for
/// another reason than what it reads of the environment.
pub fn guard_programs(
    d: &mut Digester,
    ctx: &Ctx,
    runs: GuardRuns,
    source: &str,
    reader: Option<EnvReader>,
) -> Result<usize, Error> {
    let commit = commit_of(&ctx.base.tree).to_string();
    let _scope = ScratchObjects::open(&d.root)?;
    let changed = match d.paths_commit(&commit, &[source.to_string()], None) {
        Ok((_, changed)) => changed,
        Err(Error::Digest(err) | Error::Git(err)) => {
            eprintln!("lane_digest: FAIL -- the program guard could not change {source}: {err}");
            return Ok(1);
        }
        Err(err) => return Err(err),
    };
    let mut findings = 0;
    for command in runs.kept {
        let (path, argv) = guard_argv(command);
        let mut recs: Vec<Option<J>> = Vec::new();
        let mut failed: Option<String> = None;
        for rev in [&commit, &changed] {
            match d.program_record(rev, &path, &argv, "", &[], reader) {
                Ok(rec) => recs.push(rec),
                Err(Error::Digest(err) | Error::Graph(err) | Error::Git(err)) => {
                    failed = Some(err);
                    recs.push(None);
                }
                Err(err) => return Err(err),
            }
        }
        let why = failed.unwrap_or_else(|| {
            d.unkeyed
                .get(&(path.clone(), argv.clone(), String::new()))
                .cloned()
                .unwrap_or_else(|| "this reader cannot say all it reads".to_string())
        });
        match (&recs[0], &recs[1]) {
            (Some(before), Some(after)) if before != after => {
                let rows = |rec: &J| -> BTreeSet<String> {
                    match rec.get("files") {
                        Some(J::List(items)) => items.iter().map(canon).collect(),
                        _ => BTreeSet::new(),
                    }
                };
                let (a, b) = (rows(before), rows(after));
                let names: Vec<String> = a
                    .symmetric_difference(&b)
                    .take(6)
                    .map(|row| {
                        row.trim_start_matches("[\"")
                            .split('"')
                            .next()
                            .unwrap_or("")
                            .to_string()
                    })
                    .collect();
                let shown = if names.is_empty() {
                    "none".to_string()
                } else {
                    names.join(", ")
                };
                eprintln!(
                    "lane_digest: FAIL -- a line added to {source} moves the key of {command}, \
                     which reads the graph alone: a plan runs it again for every change (files \
                     that differ: {shown})"
                );
                findings += 1;
            }
            (Some(_), Some(_)) => {}
            _ => {
                eprintln!(
                    "lane_digest: FAIL -- {command} has no key ({why}): a plan runs it every time"
                );
                findings += 1;
            }
        }
    }
    for (command, keyed) in runs
        .keyed
        .iter()
        .map(|c| (c, true))
        .chain(runs.unkeyed.iter().map(|c| (c, false)))
    {
        let (path, argv) = guard_argv(command);
        let (rec, why) = match d.program_record(&commit, &path, &argv, "", &[], reader) {
            Ok(rec) => {
                let why = d
                    .unkeyed
                    .get(&(path.clone(), argv.clone(), String::new()))
                    .cloned()
                    .unwrap_or_default();
                (rec, why)
            }
            Err(Error::Digest(err) | Error::Graph(err) | Error::Git(err)) => (None, err),
            Err(err) => return Err(err),
        };
        let said = if why.is_empty() {
            "none said"
        } else {
            why.as_str()
        };
        if keyed {
            if rec.is_none() {
                eprintln!(
                    "lane_digest: FAIL -- {command} has no key ({said}): a plan runs it every time"
                );
                findings += 1;
            }
        } else if rec.is_some() {
            eprintln!(
                "lane_digest: FAIL -- {command} has a key, and what it prints is this machine's: \
                 a plan would read back another machine's answer"
            );
            findings += 1;
        } else if !why.contains("environment") {
            eprintln!(
                "lane_digest: FAIL -- {command} has no key for another reason than the machine it \
                 reads ({said})"
            );
            findings += 1;
        }
    }
    Ok(findings)
}
