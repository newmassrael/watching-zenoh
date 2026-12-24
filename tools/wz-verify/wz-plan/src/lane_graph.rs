// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The cargo package graph of a tree, read from its manifests and lock files
//! (`scripts/lib/lane_graph.py`): RFC 0001 4.3's closure, 5.3's reverse closure, and what a call
//! that builds a closure or reads the graph reads.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

use indexmap::IndexMap;

use crate::bounded::Bounded;
use crate::error::Error;
use crate::rust_items::{rust_scan, string_end, Needs, RustScan};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{glob_regex, Corpus};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub key: String,
    pub name: String,
    pub version: String,
    pub source: String,
    pub checksum: String,
    pub dirs: Vec<String>,
    pub gitlinks: Vec<String>,
    pub member: bool,
}

#[derive(Clone, Debug)]
pub struct Workspace {
    pub root: String,
    /// in the lock's order
    pub packages: IndexMap<String, Package>,
    pub edges: IndexMap<String, BTreeSet<String>>,
    pub dev_only: IndexMap<String, BTreeSet<String>>,
    pub members: Vec<String>,
    pub manifests: Vec<String>,
}

impl Workspace {
    /// The keys of every package of the name, sorted.
    pub fn find(&self, name: &str) -> Vec<String> {
        let mut out: Vec<String> = self
            .packages
            .iter()
            .filter(|(_, p)| p.name == name)
            .map(|(k, _)| k.clone())
            .collect();
        out.sort();
        out
    }
}

/// One `[[package]]` table of a lock.
#[derive(Clone, Debug, Default)]
struct LockPackage {
    name: Option<String>,
    version: Option<String>,
    source: Option<String>,
    checksum: Option<String>,
    dependencies: Vec<String>,
}

impl LockPackage {
    fn name(&self) -> &str {
        self.name.as_deref().unwrap_or("")
    }
    fn version(&self) -> &str {
        self.version.as_deref().unwrap_or("")
    }
    fn source(&self) -> &str {
        self.source.as_deref().unwrap_or("")
    }
    fn key(&self) -> String {
        py::rstrip(&format!(
            "{} {} {}",
            self.name(),
            self.version(),
            self.source()
        ))
        .to_string()
    }
}

fn graph(msg: String) -> Error {
    Error::Graph(msg)
}

fn re(cell: &'static OnceLock<Re>, pattern: &str, flags: pyre::Flags) -> &'static Re {
    cell.get_or_init(|| Re::new(pattern, flags))
}

/// `parse_lock`.
fn parse_lock(text: &str, where_: &str) -> Result<Vec<LockPackage>, Error> {
    static DEP: OnceLock<Re> = OnceLock::new();
    static INLINE: OnceLock<Re> = OnceLock::new();
    static QUOTED: OnceLock<Re> = OnceLock::new();
    static FIELD: OnceLock<Re> = OnceLock::new();
    let dep_re = re(&DEP, r#""([^"]+)",?"#, pyre::NONE);
    let inline_re = re(&INLINE, r"dependencies\s*=\s*\[(.*)\]", pyre::NONE);
    let quoted_re = re(&QUOTED, r#""([^"]+)""#, pyre::NONE);
    let field_re = re(
        &FIELD,
        r#"^(name|version|source|checksum)\s*=\s*"([^"]*)"$"#,
        pyre::NONE,
    );
    let mut out: Vec<LockPackage> = vec![];
    let mut cur: Option<usize> = None;
    let mut in_deps = false;
    for (number, raw) in py::splitlines(text).into_iter().enumerate() {
        let number = number + 1;
        let line = py::strip(raw);
        if in_deps {
            if line == "]" {
                in_deps = false;
                continue;
            }
            let Some(m) = dep_re.fullmatch(line) else {
                return Err(graph(format!(
                    "{where_}:{number}: not a dependency line: {}",
                    py::py_repr_str(line)
                )));
            };
            if let Some(i) = cur {
                out[i].dependencies.push(m.g(1).to_string());
            }
            continue;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[package]]" {
            out.push(LockPackage::default());
            cur = Some(out.len() - 1);
            continue;
        }
        if line.starts_with('[') {
            cur = None;
            continue;
        }
        let Some(i) = cur else { continue };
        if line == "dependencies = [" {
            in_deps = true;
            continue;
        }
        if let Some(inline) = inline_re.fullmatch(line) {
            out[i].dependencies.extend(quoted_re.findall(inline.g(1)));
            continue;
        }
        if let Some(m) = field_re.match_(line) {
            let value = Some(m.g(2).to_string());
            match m.g(1) {
                "name" => out[i].name = value,
                "version" => out[i].version = value,
                "source" => out[i].source = value,
                _ => out[i].checksum = value,
            }
        }
    }
    for p in &out {
        if p.name.is_none() || p.version.is_none() {
            return Err(graph(format!(
                "{where_}: a [[package]] without a name and a version"
            )));
        }
    }
    Ok(out)
}

/// `_dep_target`: the lock package a dependency string names, read as cargo decodes it.
fn dep_target<'a>(
    dep: &str,
    by_name: &HashMap<String, Vec<&'a LockPackage>>,
    where_: &str,
) -> Result<&'a LockPackage, Error> {
    static DEP: OnceLock<Re> = OnceLock::new();
    let m = re(&DEP, r"(\S+)(?: (\S+))?(?: \((.+)\))?", pyre::NONE)
        .fullmatch(dep)
        .ok_or_else(|| {
            graph(format!(
                "{where_}: dependency {} is not `name [version [(source)]]`",
                py::py_repr_str(dep)
            ))
        })?;
    let (name, version, source) = (m.g(1), m.get(2), m.get(3));
    let mut cands: Vec<&LockPackage> = by_name.get(name).cloned().unwrap_or_default();
    match version {
        None => {
            let versions: BTreeSet<&str> = cands.iter().map(|p| p.version()).collect();
            if versions.len() != 1 {
                return Err(graph(format!(
                    "{where_}: dependency {} names no single version of the lock",
                    py::py_repr_str(dep)
                )));
            }
        }
        Some(v) => cands.retain(|p| p.version() == v),
    }
    match source {
        Some(s) => cands.retain(|p| p.source() == s),
        None if cands.len() > 1 => cands.retain(|p| p.source().is_empty()),
        None => {}
    }
    if cands.len() != 1 {
        return Err(graph(format!(
            "{where_}: dependency {} names {} package(s) of the lock",
            py::py_repr_str(dep),
            cands.len()
        )));
    }
    Ok(cands[0])
}

/// `_sections`: (header, body) of every table of a manifest.
fn sections(text: &str) -> Vec<(String, String)> {
    static SECTION: OnceLock<Re> = OnceLock::new();
    static ARRAY: OnceLock<Re> = OnceLock::new();
    let section_re = re(&SECTION, r"^\s*\[([^\[\]]+)\]\s*(?:#.*)?$", pyre::NONE);
    let array_re = re(&ARRAY, r"^\s*\[\[([^\[\]]+)\]\]\s*(?:#.*)?$", pyre::NONE);
    let mut out: Vec<(String, Vec<&str>)> = vec![(String::new(), vec![])];
    for line in py::splitlines(text) {
        if let Some(a) = array_re.match_(line) {
            out.push((format!("[{}]", py::strip(a.g(1))), vec![]));
        } else if let Some(m) = section_re.match_(line) {
            out.push((py::strip(m.g(1)).to_string(), vec![]));
        } else {
            out.last_mut().expect("one at least").1.push(line);
        }
    }
    out.into_iter().map(|(h, b)| (h, b.join("\n"))).collect()
}

/// `package_name`: the `name` of a manifest's `[package]` table.
pub fn package_name(text: &str) -> Option<String> {
    static NAME: OnceLock<Re> = OnceLock::new();
    let name_re = re(&NAME, r#"(?m)^\s*name\s*=\s*"([^"]+)""#, pyre::NONE);
    for (header, body) in sections(text) {
        if header == "package" {
            return name_re.search(&body).map(|m| m.g(1).to_string());
        }
    }
    None
}

fn dep_kind(header: &str) -> Option<(&'static str, Option<String>)> {
    static KIND: OnceLock<Re> = OnceLock::new();
    let m = re(
        &KIND,
        r#"(?:target\.(?:'[^']*'|"[^"]*"|[^.]+)\.)?(dependencies|dev-dependencies|build-dependencies)(?:\.([A-Za-z0-9_-]+))?"#,
        pyre::NONE,
    )
    .fullmatch(header)?;
    let kind = match m.g(1) {
        "dependencies" => "normal",
        "dev-dependencies" => "dev",
        _ => "build",
    };
    Some((kind, m.get(2).map(str::to_string)))
}

fn token(name: &str) -> Re {
    Re::new(
        &format!(r"(?<![A-Za-z0-9_-]){}(?![A-Za-z0-9_-])", pyre::escape(name)),
        pyre::NONE,
    )
}

/// `dev_only_names`: the dependency names of a manifest that are dev-only, read conservatively.
pub fn dev_only_names(text: &str) -> BTreeSet<String> {
    static PKG: OnceLock<Re> = OnceLock::new();
    static KEY: OnceLock<Re> = OnceLock::new();
    static RENAMED: OnceLock<Re> = OnceLock::new();
    let pkg_re = re(&PKG, r#"(?m)^\s*package\s*=\s*"([^"]+)""#, pyre::NONE);
    let key_re = re(
        &KEY,
        r"^\s*([A-Za-z0-9_-]+)(?:\.workspace)?\s*=",
        pyre::NONE,
    );
    let renamed_re = re(&RENAMED, r#"\bpackage\s*=\s*"([^"]+)""#, pyre::NONE);
    let mut dev: IndexMap<String, String> = IndexMap::new();
    let mut other: Vec<String> = vec![];
    for (header, body) in sections(text) {
        let kind = dep_kind(&header);
        match kind {
            Some(("dev", Some(key))) => {
                let real = pkg_re
                    .search(&body)
                    .map(|m| m.g(1).to_string())
                    .unwrap_or_else(|| key.clone());
                dev.insert(key, real);
            }
            Some(("dev", None)) => {
                for line in py::splitlines(&body) {
                    let Some(m) = key_re.match_(line) else {
                        continue;
                    };
                    let real = renamed_re
                        .search(line)
                        .map(|r| r.g(1).to_string())
                        .unwrap_or_else(|| m.g(1).to_string());
                    dev.insert(m.g(1).to_string(), real);
                }
            }
            _ => other.push(format!("{header}\n{body}")),
        }
    }
    let rest = other.join("\n");
    dev.iter()
        .filter(|(key, real)| !token(key).is_match(&rest) && !token(real).is_match(&rest))
        .map(|(_, real)| real.clone())
        .collect()
}

fn path_refs(text: &str, manifest_dir: &str) -> BTreeSet<String> {
    static PATH: OnceLock<Re> = OnceLock::new();
    re(&PATH, r#"\bpath\s*=\s*"([^"]+)""#, pyre::NONE)
        .findall(text)
        .into_iter()
        .map(|rel| {
            if manifest_dir.is_empty() {
                py::normpath(&rel)
            } else {
                py::normpath(&py::join(manifest_dir, &rel))
            }
        })
        .collect()
}

fn members(text: &str, root: &str, manifest_dirs: &[String]) -> BTreeSet<String> {
    static MEMBERS: OnceLock<Re> = OnceLock::new();
    static QUOTED: OnceLock<Re> = OnceLock::new();
    let members_re = re(&MEMBERS, r"(?ms)^\s*members\s*=\s*\[(.*?)\]", pyre::NONE);
    let quoted_re = re(&QUOTED, r#""([^"]+)""#, pyre::NONE);
    for (header, body) in sections(text) {
        if header != "workspace" {
            continue;
        }
        let Some(m) = members_re.search(&body) else {
            return BTreeSet::new();
        };
        let mut names = vec![];
        for line in py::splitlines(m.g(1)) {
            let line = line.split('#').next().unwrap_or("");
            names.extend(quoted_re.findall(line));
        }
        let mut out = BTreeSet::new();
        for name in names {
            let pattern = if root.is_empty() {
                name
            } else {
                py::normpath(&py::join(root, &name))
            };
            // A member glob that is no glob of the reader's (`//`, a backslash) fails the
            // Python with a ValueError; here it names nothing.
            let Ok(rx) = glob_regex(&pattern) else {
                continue;
            };
            out.extend(
                manifest_dirs
                    .iter()
                    .filter(|d| rx.fullmatch(d).is_some())
                    .cloned(),
            );
        }
        return out;
    }
    BTreeSet::new()
}

/// `_excluded`: the directories `[workspace] exclude` names, from the tree's root. cargo makes no
/// package under one a member, whether a member's path dependency reaches it or not.
fn excluded(text: &str, root: &str) -> BTreeSet<String> {
    static EXCLUDE: OnceLock<Re> = OnceLock::new();
    static QUOTED: OnceLock<Re> = OnceLock::new();
    let exclude_re = re(&EXCLUDE, r"(?ms)^\s*exclude\s*=\s*\[(.*?)\]", pyre::NONE);
    let quoted_re = re(&QUOTED, r#""([^"]+)""#, pyre::NONE);
    for (header, body) in sections(text) {
        if header != "workspace" {
            continue;
        }
        let Some(m) = exclude_re.search(&body) else {
            return BTreeSet::new();
        };
        let mut out = BTreeSet::new();
        for line in py::splitlines(m.g(1)) {
            let line = line.split('#').next().unwrap_or("");
            for name in quoted_re.findall(line) {
                out.insert(if root.is_empty() {
                    py::normpath(&name)
                } else {
                    py::normpath(&py::join(root, &name))
                });
            }
        }
        return out;
    }
    BTreeSet::new()
}

fn dir_of(path: &str) -> String {
    py::dirname(path)
}

fn under(path: &str, directory: &str) -> bool {
    directory.is_empty() || path == directory || path.starts_with(&format!("{directory}/"))
}

/// Every workspace of the tree that reads as a graph, and why each other one does not.
pub struct Spaces {
    pub good: IndexMap<String, Workspace>,
    pub broken: IndexMap<String, String>,
}

/// `workspaces(tree)` with `broken(tree)`.
pub fn read(tree: &Corpus) -> Result<Spaces, Error> {
    let mut manifests: IndexMap<String, String> = IndexMap::new();
    for p in tree.entries().keys() {
        if py::basename(p) == "Cargo.toml" {
            manifests.insert(dir_of(p), tree.text(p)?.unwrap_or_default().to_string());
        }
    }
    let names: IndexMap<String, Option<String>> = manifests
        .iter()
        .map(|(d, t)| (d.clone(), package_name(t)))
        .collect();
    let gitlinks = tree.gitlinks();
    let mut roots: Vec<String> = tree
        .entries()
        .keys()
        .filter(|p| py::basename(p) == "Cargo.lock" && manifests.contains_key(&dir_of(p)))
        .map(|p| dir_of(p))
        .collect();
    roots.sort();
    let mut good = IndexMap::new();
    let mut broken = IndexMap::new();
    for root in roots {
        match workspace(tree, &root, &manifests, &names, &gitlinks) {
            Ok(ws) => {
                good.insert(root, ws);
            }
            Err(Error::Graph(why)) => {
                broken.insert(root, why);
            }
            Err(other) => return Err(other),
        }
    }
    Ok(Spaces { good, broken })
}

fn workspace(
    tree: &Corpus,
    root: &str,
    manifests: &IndexMap<String, String>,
    names: &IndexMap<String, Option<String>>,
    gitlinks: &IndexMap<String, String>,
) -> Result<Workspace, Error> {
    let lock_path = if root.is_empty() {
        "Cargo.lock".to_string()
    } else {
        format!("{root}/Cargo.lock")
    };
    let lock = parse_lock(tree.text(&lock_path)?.unwrap_or_default(), &lock_path)?;
    let nested: Vec<&String> = manifests
        .keys()
        .filter(|d| {
            d.as_str() != root
                && under(d, root)
                && tree.entries().contains_key(&format!("{d}/Cargo.lock"))
        })
        .collect();
    let excluded = excluded(&manifests[root], root);
    let inside = |d: &str| {
        under(d, root)
            && !nested.iter().any(|n| under(d, n))
            && !excluded.iter().any(|x| under(d, x))
    };
    let dirs: Vec<String> = manifests.keys().cloned().collect();
    let mut member_dirs = members(&manifests[root], root, &dirs);
    if names.get(root).cloned().flatten().is_some() {
        member_dirs.insert(root.to_string());
    }
    let mut reached: BTreeSet<String> = member_dirs.clone();
    let mut frontier: Vec<String> = manifests.keys().filter(|d| inside(d)).cloned().collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(d) = frontier.pop() {
        if !seen.insert(d.clone()) {
            continue;
        }
        let text = manifests.get(&d).map(String::as_str).unwrap_or("");
        for r in path_refs(text, &d) {
            reached.insert(r.clone());
            if manifests.contains_key(&r) {
                frontier.push(r);
            }
        }
    }
    reached.extend(manifests.keys().filter(|d| inside(d)).cloned());
    let submodules: Vec<String> = gitlinks
        .keys()
        .filter(|g| reached.iter().any(|r| under(r, g)))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    let mut by_name: HashMap<String, Vec<&LockPackage>> = HashMap::new();
    for p in &lock {
        by_name.entry(p.name().to_string()).or_default().push(p);
    }
    let mut packages: IndexMap<String, Package> = IndexMap::new();
    for p in &lock {
        let key = p.key();
        let base = |dirs: Vec<String>,
                    gitlinks: Vec<String>,
                    member: bool,
                    source: &str,
                    checksum: &str| Package {
            key: key.clone(),
            name: p.name().to_string(),
            version: p.version().to_string(),
            source: source.to_string(),
            checksum: checksum.to_string(),
            dirs,
            gitlinks,
            member,
        };
        if !p.source().is_empty() {
            packages.insert(
                key.clone(),
                base(
                    vec![],
                    vec![],
                    false,
                    p.source(),
                    p.checksum.as_deref().unwrap_or(""),
                ),
            );
            continue;
        }
        let dirs: Vec<String> = reached
            .iter()
            .filter(|d| names.get(*d).cloned().flatten().as_deref() == Some(p.name()))
            .cloned()
            .collect();
        if !dirs.is_empty() {
            let member = dirs.iter().any(|d| inside(d));
            packages.insert(key.clone(), base(dirs, vec![], member, "", ""));
        } else if !submodules.is_empty() {
            packages.insert(key.clone(), base(vec![], submodules.clone(), false, "", ""));
        } else {
            return Err(graph(format!(
                "{lock_path}: local package {} has no manifest the workspace reaches",
                p.name()
            )));
        }
    }
    let mut edges = IndexMap::new();
    let mut dev_only = IndexMap::new();
    for p in &lock {
        let key = p.key();
        let mut targets = vec![];
        for d in &p.dependencies {
            targets.push(dep_target(
                d,
                &by_name,
                &format!("{lock_path}: {}", p.name()),
            )?);
        }
        edges.insert(
            key.clone(),
            targets.iter().map(|t| t.key()).collect::<BTreeSet<_>>(),
        );
        let pkg = &packages[&key];
        if pkg.member {
            let dev_names = dev_only_names(&manifests[&pkg.dirs[0]]);
            dev_only.insert(
                key,
                targets
                    .iter()
                    .filter(|t| dev_names.contains(t.name()))
                    .map(|t| t.key())
                    .collect(),
            );
        } else {
            dev_only.insert(key, BTreeSet::new());
        }
    }
    let mut members: Vec<String> = packages
        .iter()
        .filter(|(_, p)| p.member)
        .map(|(k, _)| k.clone())
        .collect();
    members.sort();
    let mut loaded: BTreeSet<String> = BTreeSet::new();
    for k in &members {
        for d in &packages[k].dirs {
            loaded.insert(if d.is_empty() {
                "Cargo.toml".into()
            } else {
                format!("{d}/Cargo.toml")
            });
        }
    }
    loaded.insert(if root.is_empty() {
        "Cargo.toml".into()
    } else {
        format!("{root}/Cargo.toml")
    });
    Ok(Workspace {
        root: root.to_string(),
        packages,
        edges,
        dev_only,
        members,
        manifests: loaded.into_iter().collect(),
    })
}

/// RFC 0001 4.3: the roots, their normal and build closure, and the roots' own dev edges.
pub fn closure(ws: &Workspace, keys: &BTreeSet<String>) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut stack: Vec<String> = vec![];
    for k in keys {
        out.insert(k.clone());
        stack.extend(ws.edges[k].iter().cloned());
    }
    while let Some(k) = stack.pop() {
        if !out.insert(k.clone()) {
            continue;
        }
        stack.extend(ws.edges[&k].difference(&ws.dev_only[&k]).cloned());
    }
    out
}

/// RFC 0001 5.3: the packages whose closure holds one of `keys`.
pub fn reverse_closure(ws: &Workspace, keys: &BTreeSet<String>) -> BTreeSet<String> {
    let mut normal_rev: HashMap<&String, BTreeSet<&String>> = HashMap::new();
    let mut dev_rev: HashMap<&String, BTreeSet<&String>> = HashMap::new();
    for (src, dsts) in &ws.edges {
        for dst in dsts {
            let table = if ws.dev_only[src].contains(dst) {
                &mut dev_rev
            } else {
                &mut normal_rev
            };
            table.entry(dst).or_default().insert(src);
        }
    }
    let mut out: BTreeSet<String> = keys.clone();
    let mut stack: Vec<String> = keys.iter().cloned().collect();
    while let Some(k) = stack.pop() {
        for dependent in normal_rev.get(&k).into_iter().flatten() {
            if out.insert((*dependent).clone()) {
                stack.push((*dependent).clone());
            }
        }
    }
    for k in out.clone() {
        out.extend(dev_rev.get(&k).into_iter().flatten().map(|d| (*d).clone()));
    }
    out
}

// -- features: what of the closure a build with its features compiles (`lane_graph.py`) ----------

/// A value of a manifest as [`read_toml`] reads it; a number, a date and the like is its text.
#[derive(Clone, Debug, PartialEq)]
pub enum Toml {
    Str(String),
    Bool(bool),
    Arr(Vec<Toml>),
    Table(IndexMap<String, Toml>),
}

impl Toml {
    fn truthy(&self) -> bool {
        match self {
            Toml::Str(s) => !s.is_empty(),
            Toml::Bool(b) => *b,
            Toml::Arr(a) => !a.is_empty(),
            Toml::Table(t) => !t.is_empty(),
        }
    }

    fn get(&self, key: &str) -> Option<&Toml> {
        match self {
            Toml::Table(t) => t.get(key),
            _ => None,
        }
    }
}

/// `TomlError`: a manifest shape [`read_toml`] does not read.
#[derive(Debug)]
pub struct TomlError(pub String);

struct TomlReader {
    text: Vec<char>,
    i: usize,
}

fn bare_key_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn atom_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_.:+-".contains(c)
}

impl TomlReader {
    fn fail<T>(&self, what: &str) -> Result<T, TomlError> {
        Err(TomlError(format!("{what} at offset {}", self.i)))
    }

    fn at(&self, s: &str) -> bool {
        let chars: Vec<char> = s.chars().collect();
        self.text.len() >= self.i + chars.len()
            && self.text[self.i..self.i + chars.len()] == chars[..]
    }

    fn peek(&self) -> Option<char> {
        self.text.get(self.i).copied()
    }

    fn skip(&mut self, newlines: bool) {
        while let Some(c) = self.peek() {
            if c == ' ' || c == '\t' || c == '\r' || (newlines && c == '\n') {
                self.i += 1;
            } else if c == '#' {
                while self.peek().is_some_and(|c| c != '\n') {
                    self.i += 1;
                }
            } else {
                break;
            }
        }
    }

    fn string(&mut self) -> Result<String, TomlError> {
        if self.at("\"\"\"") || self.at("'''") {
            let quote = self.text[self.i];
            self.i += 3;
            if self.at("\r\n") {
                self.i += 2;
            } else if self.at("\n") {
                self.i += 1;
            }
            let triple = [quote; 3];
            let mut end = self.i;
            loop {
                if end + 3 > self.text.len() {
                    return self.fail("an unclosed multi-line string");
                }
                if self.text[end..end + 3] == triple {
                    break;
                }
                end += 1;
            }
            while self.text.get(end + 3) == Some(&quote) {
                end += 1;
            }
            let body: String = self.text[self.i..end].iter().collect();
            self.i = end + 3;
            if quote == '"' && body.contains('\\') {
                return self.fail("an escape in a multi-line string");
            }
            return Ok(body);
        }
        let quote = self.text[self.i];
        self.i += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return self.fail("an unclosed string");
            };
            if c == '\n' {
                return self.fail("an unclosed string");
            }
            if c == quote {
                self.i += 1;
                return Ok(out);
            }
            if c == '\\' && quote == '"' {
                let got = match self.text.get(self.i + 1).copied() {
                    Some('b') => '\u{8}',
                    Some('t') => '\t',
                    Some('n') => '\n',
                    Some('f') => '\u{c}',
                    Some('r') => '\r',
                    Some('"') => '"',
                    Some('\\') => '\\',
                    _ => return self.fail("an escape this reader does not read"),
                };
                out.push(got);
                self.i += 2;
                continue;
            }
            out.push(c);
            self.i += 1;
        }
    }

    fn key(&mut self) -> Result<Vec<String>, TomlError> {
        let mut parts = vec![];
        loop {
            self.skip(false);
            if self.peek().is_some_and(|c| c == '"' || c == '\'') {
                parts.push(self.string()?);
            } else {
                let start = self.i;
                while self.peek().is_some_and(bare_key_char) {
                    self.i += 1;
                }
                if self.i == start {
                    return self.fail("no key");
                }
                parts.push(self.text[start..self.i].iter().collect());
            }
            self.skip(false);
            if self.peek() == Some('.') {
                self.i += 1;
                continue;
            }
            return Ok(parts);
        }
    }

    fn put(
        &self,
        table: &mut IndexMap<String, Toml>,
        parts: &[String],
        value: Toml,
    ) -> Result<(), TomlError> {
        let (last, path) = parts.split_last().expect("a key has a part");
        let mut table = table;
        for p in path {
            let nxt = table
                .entry(p.clone())
                .or_insert_with(|| Toml::Table(IndexMap::new()));
            let Toml::Table(t) = nxt else {
                return self.fail(&format!("key {p:?} is not a table"));
            };
            table = t;
        }
        if table.contains_key(last) {
            return self.fail(&format!("key {last:?} given twice"));
        }
        table.insert(last.clone(), value);
        Ok(())
    }

    fn value(&mut self) -> Result<Toml, TomlError> {
        self.skip(false);
        let Some(c) = self.peek() else {
            return self.fail("no value");
        };
        if c == '"' || c == '\'' {
            return Ok(Toml::Str(self.string()?));
        }
        if c == '[' {
            self.i += 1;
            let mut items = vec![];
            loop {
                self.skip(true);
                if self.peek() == Some(']') {
                    self.i += 1;
                    return Ok(Toml::Arr(items));
                }
                items.push(self.value()?);
                self.skip(true);
                match self.peek() {
                    Some(',') => self.i += 1,
                    Some(']') => {
                        self.i += 1;
                        return Ok(Toml::Arr(items));
                    }
                    _ => return self.fail("an array item not followed by , or ]"),
                }
            }
        }
        if c == '{' {
            self.i += 1;
            let mut table = IndexMap::new();
            self.skip(false);
            if self.peek() == Some('}') {
                self.i += 1;
                return Ok(Toml::Table(table));
            }
            loop {
                let parts = self.key()?;
                if self.peek() != Some('=') {
                    return self.fail("an inline key without =");
                }
                self.i += 1;
                let v = self.value()?;
                self.put(&mut table, &parts, v)?;
                self.skip(false);
                match self.peek() {
                    Some(',') => self.i += 1,
                    Some('}') => {
                        self.i += 1;
                        return Ok(Toml::Table(table));
                    }
                    _ => return self.fail("an inline item not followed by , or }"),
                }
            }
        }
        let start = self.i;
        while self.peek().is_some_and(atom_char) {
            self.i += 1;
        }
        if self.i == start {
            return self.fail("a value this reader does not read");
        }
        let word: String = self.text[start..self.i].iter().collect();
        Ok(match word.as_str() {
            "true" => Toml::Bool(true),
            "false" => Toml::Bool(false),
            _ => Toml::Str(word),
        })
    }
}

/// The table at a path of keys from the root, each step a table or the last table of an array.
fn table_at<'t>(
    root: &'t mut IndexMap<String, Toml>,
    path: &[String],
) -> Option<&'t mut IndexMap<String, Toml>> {
    let mut table = root;
    for p in path {
        table = match table.get_mut(p)? {
            Toml::Table(t) => t,
            Toml::Arr(items) => match items.last_mut()? {
                Toml::Table(t) => t,
                _ => return None,
            },
            _ => return None,
        };
    }
    Some(table)
}

/// `read_toml`: a cargo manifest as nested tables, arrays and scalars.
pub fn read_toml(text: &str) -> Result<IndexMap<String, Toml>, TomlError> {
    let mut r = TomlReader {
        text: text.chars().collect(),
        i: 0,
    };
    let mut root: IndexMap<String, Toml> = IndexMap::new();
    let mut cur: Vec<String> = vec![];
    loop {
        r.skip(true);
        if r.i >= r.text.len() {
            return Ok(root);
        }
        if r.peek() == Some('[') {
            let array = r.at("[[");
            r.i += if array { 2 } else { 1 };
            let parts = r.key()?;
            if !r.at(if array { "]]" } else { "]" }) {
                return r.fail("an unclosed header");
            }
            r.i += if array { 2 } else { 1 };
            let (last, head) = parts.split_last().expect("a key has a part");
            let mut table = &mut root;
            for p in head {
                let nxt = table
                    .entry(p.clone())
                    .or_insert_with(|| Toml::Table(IndexMap::new()));
                table = match nxt {
                    Toml::Arr(items) => match items.last_mut() {
                        Some(Toml::Table(t)) => t,
                        _ => return r.fail(&format!("header part {p:?} is not a table")),
                    },
                    Toml::Table(t) => t,
                    _ => return r.fail(&format!("header part {p:?} is not a table")),
                };
            }
            if array {
                let seq = table
                    .entry(last.clone())
                    .or_insert_with(|| Toml::Arr(vec![]));
                let Toml::Arr(items) = seq else {
                    return r.fail(&format!("{last:?} is not an array of tables"));
                };
                items.push(Toml::Table(IndexMap::new()));
            } else {
                let nxt = table
                    .entry(last.clone())
                    .or_insert_with(|| Toml::Table(IndexMap::new()));
                if !matches!(nxt, Toml::Table(_)) {
                    return r.fail(&format!("header {last:?} is not a table"));
                }
            }
            cur = parts;
        } else {
            let parts = r.key()?;
            if r.peek() != Some('=') {
                return r.fail("a key without =");
            }
            r.i += 1;
            let v = r.value()?;
            let Some(table) = table_at(&mut root, &cur) else {
                return r.fail("a header's table is gone");
            };
            r.put(table, &parts, v)?;
        }
        r.skip(false);
        if r.i < r.text.len() && r.text[r.i] != '\n' {
            return r.fail("more after a line's item");
        }
    }
}

/// `Dep`: one dependency of a manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dep {
    /// the name the manifest and its features call it by
    pub name: String,
    /// the package it is
    pub package: String,
    pub kind: &'static str,
    pub optional: bool,
    pub default: bool,
    pub features: Vec<String>,
}

/// `FeatureModel`: the features and dependencies of a package's manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeatureModel {
    pub features: IndexMap<String, Vec<String>>,
    pub deps: Vec<Dep>,
}

const DEP_TABLES: [(&str, &str); 5] = [
    ("normal", "dependencies"),
    ("dev", "dev-dependencies"),
    ("dev", "dev_dependencies"),
    ("build", "build-dependencies"),
    ("build", "build_dependencies"),
];

fn toml_strings(value: Option<&Toml>) -> Option<Vec<String>> {
    match value {
        None => Some(vec![]),
        Some(Toml::Arr(items)) => items
            .iter()
            .map(|v| match v {
                Toml::Str(s) => Some(s.clone()),
                _ => None,
            })
            .collect(),
        Some(_) => None,
    }
}

fn toml_flag(value: Option<&Toml>, default: bool) -> Option<bool> {
    match value {
        None => Some(default),
        Some(Toml::Bool(b)) => Some(*b),
        Some(_) => None,
    }
}

/// `feature_model`: the features and dependencies of a package's manifest, the workspace's
/// `[workspace.dependencies]` filled in; None for a manifest this reader does not read.
pub fn feature_model(text: &str, workspace_text: &str) -> Option<FeatureModel> {
    let doc = Toml::Table(read_toml(text).ok()?);
    let ws_doc = Toml::Table(read_toml(workspace_text).ok()?);
    let inherited = match ws_doc.get("workspace").filter(|v| v.truthy()) {
        None => None,
        Some(Toml::Table(t)) => t.get("dependencies").filter(|v| v.truthy()),
        Some(_) => return None,
    };
    let empty = IndexMap::new();
    let inherited = match inherited {
        None => &empty,
        Some(Toml::Table(t)) => t,
        Some(_) => return None,
    };
    let mut features = IndexMap::new();
    match doc.get("features").filter(|v| v.truthy()) {
        None => {}
        Some(Toml::Table(t)) => {
            for (k, v) in t {
                features.insert(k.clone(), toml_strings(Some(v))?);
            }
        }
        Some(_) => return None,
    }
    let mut tables: Vec<(&'static str, Option<&Toml>)> = DEP_TABLES
        .iter()
        .map(|(kind, name)| (*kind, doc.get(name)))
        .collect();
    match doc.get("target").filter(|v| v.truthy()) {
        None => {}
        Some(Toml::Table(targets)) => {
            for spec in targets.values() {
                if !matches!(spec, Toml::Table(_)) {
                    return None;
                }
                tables.extend(
                    DEP_TABLES
                        .iter()
                        .map(|(kind, name)| (*kind, spec.get(name))),
                );
            }
        }
        Some(_) => return None,
    }
    let mut deps = vec![];
    for (kind, table) in tables {
        let Some(table) = table else { continue };
        let Toml::Table(table) = table else {
            return None;
        };
        for (name, spec) in table {
            let spec = match spec {
                Toml::Str(_) => {
                    deps.push(Dep {
                        name: name.clone(),
                        package: name.clone(),
                        kind,
                        optional: false,
                        default: true,
                        features: vec![],
                    });
                    continue;
                }
                Toml::Table(t) => t,
                _ => return None,
            };
            let mut own: IndexMap<String, Toml> = spec.clone();
            if spec.get("workspace") == Some(&Toml::Bool(true)) {
                let base = match inherited.get(name)? {
                    Toml::Str(v) => {
                        let mut t = IndexMap::new();
                        t.insert("version".to_string(), Toml::Str(v.clone()));
                        t
                    }
                    Toml::Table(t) => t.clone(),
                    _ => return None,
                };
                let mut merged = base.clone();
                for (k, v) in spec {
                    if k != "features" && k != "workspace" {
                        merged.insert(k.clone(), v.clone());
                    }
                }
                let mut feats = toml_strings(base.get("features"))?;
                feats.extend(toml_strings(spec.get("features"))?);
                merged.insert(
                    "features".to_string(),
                    Toml::Arr(feats.into_iter().map(Toml::Str).collect()),
                );
                own = merged;
            }
            let default_word = own
                .get("default-features")
                .or_else(|| own.get("default_features"));
            let package = match own.get("package") {
                None => name.clone(),
                Some(Toml::Str(p)) => p.clone(),
                Some(_) => return None,
            };
            deps.push(Dep {
                name: name.clone(),
                package,
                kind,
                optional: toml_flag(own.get("optional"), false)?,
                default: toml_flag(default_word, true)?,
                features: toml_strings(own.get("features"))?,
            });
        }
    }
    Some(FeatureModel { features, deps })
}

/// `Ask`: what a build asks of a package it names: its features (None for every one), whether
/// with the default set, the targets of the package it compiles ([`TARGET_KINDS`] and
/// `<table>:<name>`; None for every one), and whether it compiles one that links the package's
/// dev-dependencies (a test or bench build of any target, a test, example or bench target): a
/// build that does not compiles neither those dependencies nor the package's test-only code.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ask {
    pub features: Option<BTreeSet<String>>,
    pub default: bool,
    pub targets: Option<BTreeSet<String>>,
    pub dev: bool,
}

/// `EVERY_FEATURE`: what a call this reader does not read the features of asks.
pub fn every_feature() -> Ask {
    Ask {
        features: None,
        default: true,
        targets: None,
        dev: true,
    }
}

/// `merge_asks`: one ask for a package two builds name: their union.
pub fn merge_asks(a: &Ask, b: &Ask) -> Ask {
    let features = match (&a.features, &b.features) {
        (Some(x), Some(y)) => Some(x.union(y).cloned().collect()),
        _ => None,
    };
    let targets = match (&a.targets, &b.targets) {
        (Some(x), Some(y)) => Some(x.union(y).cloned().collect()),
        _ => None,
    };
    Ask {
        features,
        default: a.default || b.default,
        targets,
        dev: a.dev || b.dev,
    }
}

/// `_enabled`: {dependency name: the features asked of it} of every dependency a package's
/// features turn on; None where a feature is not one this reader finds.
fn enabled(
    m: &FeatureModel,
    asked: &BTreeSet<String>,
    default: bool,
    every: bool,
) -> Option<BTreeMap<String, BTreeSet<String>>> {
    let names: BTreeSet<&str> = m.deps.iter().map(|d| d.name.as_str()).collect();
    let optional: BTreeSet<&str> = m
        .deps
        .iter()
        .filter(|d| d.optional)
        .map(|d| d.name.as_str())
        .collect();
    let explicit: BTreeSet<&str> = m
        .features
        .values()
        .flatten()
        .filter_map(|item| item.strip_prefix("dep:"))
        .collect();
    let mut out: BTreeMap<String, BTreeSet<String>> = m
        .deps
        .iter()
        .filter(|d| !d.optional)
        .map(|d| (d.name.clone(), BTreeSet::new()))
        .collect();
    let mut stack: Vec<String> = asked.iter().cloned().collect();
    if default && m.features.contains_key("default") {
        stack.push("default".into());
    }
    if every {
        stack.extend(m.features.keys().cloned());
        stack.extend(optional.iter().map(|d| format!("dep:{d}")));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut weak: Vec<(String, String)> = vec![];
    while let Some(f) = stack.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        if let Some(dep) = f.strip_prefix("dep:") {
            if !names.contains(dep) {
                return None;
            }
            out.entry(dep.to_string()).or_default();
        } else if let Some((dep, feat)) = f.split_once('/') {
            if let Some(dep) = dep.strip_suffix('?') {
                if !names.contains(dep) {
                    return None;
                }
                weak.push((dep.to_string(), feat.to_string()));
            } else if names.contains(dep) {
                out.entry(dep.to_string())
                    .or_default()
                    .insert(feat.to_string());
            } else {
                return None;
            }
        } else if let Some(items) = m.features.get(&f) {
            stack.extend(items.iter().cloned());
        } else if optional.contains(f.as_str()) && !explicit.contains(f.as_str()) {
            out.entry(f.clone()).or_default();
        } else if f != "default" {
            return None;
        }
    }
    for (dep, feat) in weak {
        if let Some(set) = out.get_mut(&dep) {
            set.insert(feat);
        }
    }
    Some(out)
}

/// What [`feature_closure`] has asked of each package so far, and the packages still to read.
#[derive(Default)]
struct Asked {
    feats: BTreeMap<String, BTreeSet<String>>,
    default: BTreeMap<String, bool>,
    every: BTreeSet<String>,
    work: Vec<String>,
}

impl Asked {
    fn ask(&mut self, key: &str, features: &BTreeSet<String>, with_default: bool, all: bool) {
        let mut changed = !self.feats.contains_key(key);
        if changed {
            self.feats.insert(key.to_string(), BTreeSet::new());
            self.default.insert(key.to_string(), false);
        }
        if all && self.every.insert(key.to_string()) {
            changed = true;
        }
        let held = self.feats.get_mut(key).expect("asked above");
        if !features.is_subset(held) {
            held.extend(features.iter().cloned());
            changed = true;
        }
        if with_default && !self.default[key] {
            self.default.insert(key.to_string(), true);
            changed = true;
        }
        if changed {
            self.work.push(key.to_string());
        }
    }
}

/// Manifests' models, by each one's blob and the workspace manifest's.
type Models = Bounded<(String, String), Option<Rc<FeatureModel>>>;

thread_local! {
    /// What [`feature_model`] reads of a manifest: each leg of Layer C1bnl asks the manifests of
    /// its package's closure. As many as 8 MB of manifests hold.
    static MODELS: RefCell<Models> = RefCell::new(Bounded::new(8 << 20));
}

/// `feature_model` of the manifest `path` of a tree, read once a blob ([`MODELS`]).
fn model_of(
    tree: &Corpus,
    path: &str,
    root_manifest: &str,
    workspace_text: &str,
) -> Result<Option<Rc<FeatureModel>>, Error> {
    let Some(text) = tree.text(path)? else {
        return Ok(None);
    };
    let key = (
        tree.oid(path)?.unwrap_or_default(),
        tree.oid(root_manifest)?.unwrap_or_default(),
    );
    if let Some(found) = MODELS.with(|m| m.borrow_mut().get(&key)) {
        return Ok(found);
    }
    let model = feature_model(text, workspace_text).map(Rc::new);
    MODELS.with(|m| m.borrow_mut().keep(key, model.clone(), text.len()));
    Ok(model)
}

/// `_features_on`: every feature of a package a build that asks these of it may turn on, a
/// dependency's name among them where it may be the feature that dependency implies.
fn features_on(m: &FeatureModel, asked: &BTreeSet<String>, default: bool) -> BTreeSet<String> {
    let mut on: BTreeSet<String> = BTreeSet::new();
    let mut stack: Vec<String> = asked.iter().cloned().collect();
    if default {
        stack.push("default".into());
    }
    while let Some(f) = stack.pop() {
        if on.contains(&f) {
            continue;
        }
        stack.extend(m.features.get(&f).into_iter().flatten().cloned());
        if let Some((dep, _)) = f.split_once('/') {
            stack.push(dep.trim_end_matches('?').to_string());
        }
        on.insert(f);
    }
    on
}

/// What [`feature_sets`] gives: {package: every feature of it the build may turn on; none for one
/// asked for every feature, or whose features this reader does not read}.
pub type FeatureSets = BTreeMap<String, Option<BTreeSet<String>>>;

/// `feature_closure`: the packages a build of `asks` (key -> what is asked of it) compiles,
/// never more than [`closure`] of its keys. A key's dev-dependencies are built only when its ask
/// compiles a target that links them ([`Ask::dev`]).
pub fn feature_closure(
    tree: &Corpus,
    ws: &Workspace,
    asks: &BTreeMap<String, Ask>,
) -> Result<BTreeSet<String>, Error> {
    Ok(feature_sets(tree, ws, asks)?.into_keys().collect())
}

/// What a package's manifest says of its features, or none where no manifest of this tree says it.
type Model = Option<Rc<FeatureModel>>;

/// The model of a local package's manifest, read once a build; none for a package of a registry or
/// of a submodule, or a manifest that does not read.
fn model_at(
    tree: &Corpus,
    ws: &Workspace,
    key: &str,
    root_manifest: &str,
    workspace_text: &str,
    models: &mut HashMap<String, Model>,
) -> Result<Model, Error> {
    if let Some(model) = models.get(key) {
        return Ok(model.clone());
    }
    let p = &ws.packages[key];
    let model = if p.source.is_empty() && p.dirs.len() == 1 && p.gitlinks.is_empty() {
        let path = if p.dirs[0].is_empty() {
            "Cargo.toml".to_string()
        } else {
            format!("{}/Cargo.toml", p.dirs[0])
        };
        model_of(tree, &path, root_manifest, workspace_text)?
    } else {
        None
    };
    models.insert(key.to_string(), model.clone());
    Ok(model)
}

/// `_by_member`: the features each package a build names is asked, with `<member>/<feature>` of a
/// member the build names read as cargo reads it: the feature of that member alone. A package that
/// depends on the member keeps the word, which asks no more than the member already is; one that
/// does not is asked nothing by it, where [`enabled`] would find no such dependency and build it
/// whole.
fn by_member(
    ws: &Workspace,
    asks: &BTreeMap<String, Ask>,
    mut model: impl FnMut(&str) -> Result<Model, Error>,
) -> Result<BTreeMap<String, BTreeSet<String>>, Error> {
    let mut named: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    for key in asks.keys() {
        named
            .entry(ws.packages[key].name.as_str())
            .or_default()
            .push(key);
    }
    let mut out: BTreeMap<String, BTreeSet<String>> = asks
        .iter()
        .map(|(key, a)| (key.clone(), a.features.clone().unwrap_or_default()))
        .collect();
    for (key, a) in asks {
        for f in a.features.iter().flatten() {
            let Some((member, feature)) = f.split_once('/') else {
                continue;
            };
            let Some(keys) = named.get(member) else {
                continue;
            };
            for k in keys {
                out.entry((*k).clone())
                    .or_default()
                    .insert(feature.to_string());
            }
            let depends = model(key)?.is_none_or(|m| m.deps.iter().any(|d| d.name == member));
            if !depends {
                out.entry(key.clone()).or_default().remove(f);
            }
        }
    }
    Ok(out)
}

/// `feature_sets`: the [`FeatureSets`] of the packages [`feature_closure`] names.
pub fn feature_sets(
    tree: &Corpus,
    ws: &Workspace,
    asks: &BTreeMap<String, Ask>,
) -> Result<FeatureSets, Error> {
    let root_manifest = if ws.root.is_empty() {
        "Cargo.toml".to_string()
    } else {
        format!("{}/Cargo.toml", ws.root)
    };
    let workspace_text = tree.text(&root_manifest)?.unwrap_or_default();
    let mut models: HashMap<String, Option<Rc<FeatureModel>>> = HashMap::new();
    let mut s = Asked::default();
    let none = BTreeSet::new();
    let of_member = by_member(ws, asks, |key| {
        model_at(tree, ws, key, &root_manifest, workspace_text, &mut models)
    })?;
    for (key, a) in asks {
        s.ask(key, &of_member[key], a.default, a.features.is_none());
    }
    while let Some(key) = s.work.pop() {
        let root = asks.get(&key).is_some_and(|a| a.dev);
        let followed: BTreeSet<String> = if root {
            ws.edges[&key].clone()
        } else {
            ws.edges[&key]
                .difference(&ws.dev_only[&key])
                .cloned()
                .collect()
        };
        let m = model_at(tree, ws, &key, &root_manifest, workspace_text, &mut models)?;
        let on = m
            .as_ref()
            .and_then(|m| enabled(m, &s.feats[&key], s.default[&key], s.every.contains(&key)));
        let (Some(m), Some(on)) = (m, on) else {
            for t in &followed {
                s.ask(t, &none, true, true);
            }
            continue;
        };
        let mut by_name: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
        for t in &ws.edges[&key] {
            by_name
                .entry(ws.packages[t].name.as_str())
                .or_default()
                .push(t);
        }
        let mut named: BTreeSet<String> = BTreeSet::new();
        for d in &m.deps {
            let targets = by_name.get(d.package.as_str()).cloned().unwrap_or_default();
            named.extend(targets.iter().map(|t| (*t).clone()));
            let Some(on_dep) = on.get(&d.name) else {
                continue;
            };
            if d.kind == "dev" && !root {
                continue;
            }
            let mut asked: BTreeSet<String> = d.features.iter().cloned().collect();
            asked.extend(on_dep.iter().cloned());
            for t in targets {
                s.ask(t, &asked, d.default, false);
            }
        }
        // A lock edge no dependency of the manifest names is read as built, whole.
        for t in followed.difference(&named) {
            s.ask(t, &none, true, true);
        }
    }
    let keys: BTreeSet<String> = asks.keys().cloned().collect();
    let lock = closure(ws, &keys);
    let mut sets = FeatureSets::new();
    for (key, asked) in &s.feats {
        if !lock.contains(key) {
            continue;
        }
        let set = models
            .get(key)
            .and_then(|m| m.as_deref())
            .filter(|m| {
                !s.every.contains(key) && enabled(m, asked, s.default[key], false).is_some()
            })
            .map(|m| features_on(m, asked, s.default[key]));
        sets.insert(key.clone(), set);
    }
    Ok(sets)
}

/// What every cargo call of the workspace reads besides packages: the root's manifest, the
/// toolchain pin and the cargo configuration; a member's manifest outside a build's closure is
/// not read for it (lane_graph.py's `workspace_files`).
pub fn workspace_files(tree: &Corpus, ws: &Workspace) -> BTreeSet<String> {
    let root_manifest = if ws.root.is_empty() {
        "Cargo.toml".to_string()
    } else {
        format!("{}/Cargo.toml", ws.root)
    };
    let mut out: BTreeSet<String> = BTreeSet::new();
    if tree.entries().contains_key(&root_manifest) {
        out.insert(root_manifest);
    }
    let bases: BTreeSet<&str> = ["", ws.root.as_str()].into_iter().collect();
    for name in ["rust-toolchain.toml", "rust-toolchain"] {
        for base in &bases {
            let path = if base.is_empty() {
                name.to_string()
            } else {
                format!("{base}/{name}")
            };
            if tree.entries().contains_key(&path) {
                out.insert(path);
            }
        }
    }
    let parts: Vec<&str> = if ws.root.is_empty() {
        vec![]
    } else {
        ws.root.split('/').collect()
    };
    for i in 0..=parts.len() {
        let base = parts[..i].join("/");
        out.extend(tree.under(&if base.is_empty() {
            ".cargo".to_string()
        } else {
            format!("{base}/.cargo")
        }));
    }
    out
}

const DISCOVERED: [&str; 7] = [
    "build.rs",
    "src/lib.rs",
    "src/main.rs",
    "src/bin",
    "examples",
    "tests",
    "benches",
];

/// `graph_file`: whether cargo reads what `path` holds when it reads the package graph: a
/// manifest, a lock, a toolchain pin or a cargo configuration. Of the other paths
/// [`manifest_inputs`] gives it reads only whether they are there.
pub fn graph_file(path: &str) -> bool {
    matches!(
        py::basename(path),
        "Cargo.toml" | "Cargo.lock" | "rust-toolchain" | "rust-toolchain.toml"
    ) || format!("/{path}").contains("/.cargo/")
}

/// The files rustfmt reads beside the sources it formats: its configuration, looked for in each
/// source's directories, and the toolchain pin that chooses which rustfmt formats.
pub const FORMAT_CONFIGS: [&str; 4] = [
    "rustfmt.toml",
    ".rustfmt.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
];

/// `format_file`: whether `path` is a file `cargo fmt` reads: a Rust source, a manifest (the
/// targets it follows `mod` items from, and each source's edition) or a file of [`FORMAT_CONFIGS`].
pub fn format_file(path: &str) -> bool {
    let name = py::basename(path);
    path.ends_with(".rs") || name == "Cargo.toml" || FORMAT_CONFIGS.contains(&name)
}

/// `format_inputs`: what `cargo fmt` reads when the caller cannot tell which workspace it
/// formats: every tracked file [`format_file`] holds, and every submodule gitlink.
pub fn format_inputs(tree: &Corpus) -> (BTreeSet<String>, IndexMap<String, String>) {
    let links = tree.gitlinks();
    let paths = tree
        .entries()
        .keys()
        .filter(|p| !links.contains_key(*p) && format_file(p))
        .cloned()
        .collect();
    (paths, links)
}

/// What a call that reads the package graph and builds nothing reads.
pub fn manifest_inputs(tree: &Corpus) -> (BTreeSet<String>, IndexMap<String, String>) {
    let links = tree.gitlinks();
    let mut paths = BTreeSet::new();
    let mut discovered: BTreeSet<String> = BTreeSet::new();
    for p in tree.entries().keys() {
        if links.contains_key(p) {
            continue;
        }
        if graph_file(p) {
            paths.insert(p.clone());
        }
        if py::basename(p) == "Cargo.toml" {
            let d = dir_of(p);
            discovered.extend(DISCOVERED.iter().map(|rel| {
                if d.is_empty() {
                    rel.to_string()
                } else {
                    format!("{d}/{rel}")
                }
            }));
        }
    }
    for p in tree.entries().keys() {
        if links.contains_key(p) {
            continue;
        }
        let parts: Vec<&str> = p.split('/').collect();
        if (1..=parts.len()).any(|i| discovered.contains(&parts[..i].join("/"))) {
            paths.insert(p.clone());
        }
    }
    (paths, links)
}

/// What a build reads: (tracked paths, {gitlink: commit}, lock entries).
pub type Inputs = (BTreeSet<String>, IndexMap<String, String>, Vec<String>);

/// What the closure of `keys` reads ([`Inputs`]); with
/// `asks`, of the closure those features build ([`feature_closure`]).
pub fn inputs(
    tree: &Corpus,
    ws: &Workspace,
    keys: &BTreeSet<String>,
    asks: Option<&BTreeMap<String, Ask>>,
) -> Result<Inputs, Error> {
    let mut paths = workspace_files(tree, ws);
    let mut links = IndexMap::new();
    let mut lock_entries = vec![];
    let all_links = tree.gitlinks();
    let reached = match asks {
        None => closure(ws, keys),
        Some(asks) => feature_closure(tree, ws, asks)?,
    };
    for k in reached {
        let p = &ws.packages[&k];
        lock_entries.push(
            py::rstrip(&format!(
                "{} {} {} {}",
                p.name, p.version, p.source, p.checksum
            ))
            .to_string(),
        );
        for d in &p.dirs {
            for path in tree.under(d) {
                if let Some(c) = all_links.get(&path) {
                    links.insert(path, c.clone());
                } else {
                    paths.insert(path);
                }
            }
        }
        for g in &p.gitlinks {
            links.insert(g.clone(), all_links[g].clone());
        }
    }
    Ok((paths, links, lock_entries))
}

/// Below a package's directory, the targets a build of the package as a dependency never compiles.
pub const TEST_DIRS: [&str; 3] = ["tests", "benches", "examples"];

/// What a file read without its test-only items is listed with in place of its blob: this prefix
/// and the sha256 of that text.
pub const TEST_FREE: &str = "sha256-without-test-items:";

/// The scans of the Rust sources read so far, by blob.
pub type Scans = HashMap<String, Rc<RustScan>>;

fn join(base: &str, rel: &str) -> String {
    if base.is_empty() {
        rel.to_string()
    } else {
        format!("{base}/{rel}")
    }
}

/// `path` with its `.` and `..` segments resolved; none when it leaves the tree or is its root.
fn norm(path: &str) -> Option<String> {
    let mut out: Vec<&str> = vec![];
    for s in path.split('/') {
        match s {
            "" | "." => {}
            ".." => {
                out.pop()?;
            }
            _ => out.push(s),
        }
    }
    (!out.is_empty()).then(|| out.join("/"))
}

/// Whether `path` is one of `places` or below one.
fn held(path: &str, places: &HashSet<String>) -> bool {
    let mut p = path;
    loop {
        if places.contains(p) {
            return true;
        }
        match p.rfind('/') {
            Some(i) => p = &p[..i],
            None => return false,
        }
    }
}

/// Where the module a `mod name;` of the source `path` declares may live: beside the source or
/// in the directory named after it (which of the two depends on how the source is reached), as
/// `name.rs` or a directory `name`, or where its `#[path]` literal says.
fn mod_places(path: &str, name: &str, lit: Option<&str>) -> Vec<String> {
    let stem = path.strip_suffix(".rs").unwrap_or(path);
    let mut out = vec![];
    for base in [py::dirname(path), stem.to_string()] {
        match lit {
            Some(lit) => out.extend(norm(&join(&base, lit))),
            None => {
                out.push(join(&base, &format!("{name}.rs")));
                out.push(join(&base, name));
            }
        }
    }
    out
}

/// A string literal's parts between its format placeholders (`{}`, `{name}`).
fn pieces(value: &str) -> Vec<&str> {
    let b = value.as_bytes();
    let mut out = vec![];
    let (mut last, mut i) = (0, 0);
    while i < b.len() {
        if b[i] == b'{' {
            let mut j = i + 1;
            while j < b.len() && b[j] != b'{' && b[j] != b'}' {
                j += 1;
            }
            if j < b.len() && b[j] == b'}' {
                out.push(&value[last..i]);
                last = j + 1;
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out.push(&value[last..]);
    out
}

/// The paths a string literal of the source `path` may name: each part of it, relative to the
/// source's directory, to its package's directory (`CARGO_MANIFEST_DIR`) and to the directory
/// named after the source.
fn string_places(path: &str, owner: &str, value: &str, out: &mut HashSet<String>) {
    if value.chars().count() > 400 || value.contains('\n') {
        return;
    }
    let mut bases = vec![py::dirname(path), owner.to_string()];
    if let Some(stem) = path.strip_suffix(".rs") {
        bases.push(stem.to_string());
    }
    for piece in pieces(value) {
        let rel = piece.trim_matches([' ', '\t']).trim_start_matches('/');
        if rel.split('/').all(|s| matches!(s, "" | "." | "..")) {
            continue;
        }
        for base in &bases {
            out.extend(norm(&join(base, rel)));
        }
    }
}

/// The strings of a manifest, basic and literal, outside its comments.
fn manifest_strings(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut out = vec![];
    let mut pos = 0;
    while pos < n {
        match bytes[pos] {
            b'#' => pos = text[pos..].find('\n').map_or(n, |i| pos + i),
            b'"' => {
                let end = string_end(bytes, pos + 1);
                out.push(&text[pos + 1..end.map_or(n, |e| e - 1)]);
                pos = end.unwrap_or(n);
            }
            b'\'' => match text[pos + 1..].find('\'') {
                Some(i) => {
                    out.push(&text[pos + 1..pos + 1 + i]);
                    pos += i + 2;
                }
                None => {
                    out.push(&text[pos + 1..]);
                    pos = n;
                }
            },
            _ => pos += 1,
        }
    }
    out
}

fn scan_of(tree: &Corpus, path: &str, scans: &mut Scans) -> Result<Rc<RustScan>, Error> {
    let oid = tree.oid(path)?;
    if let Some(found) = oid.as_ref().and_then(|o| scans.get(o)) {
        return Ok(found.clone());
    }
    let scan = Rc::new(rust_scan(tree.text(path)?.unwrap_or_default()));
    if let Some(oid) = oid {
        scans.insert(oid, scan.clone());
    }
    Ok(scan)
}

/// The deepest package directory holding `path`.
fn owner(path: &str, level: &HashMap<String, u8>) -> Option<String> {
    let mut p = path;
    while let Some(i) = p.rfind('/') {
        p = &p[..i];
        if level.contains_key(p) {
            return Some(p.to_string());
        }
    }
    level.contains_key("").then(String::new)
}

/// What a kept file of a lane's inputs may name of the files [`test_free`] leaves out: the
/// strings of a source (of one a dependency's build compiles, those outside its test-only items)
/// and its `mod` declarations, and the strings of a dependency's manifest.
fn places(
    tree: &Corpus,
    path: &str,
    owner: Option<&str>,
    narrowed: bool,
    scans: &mut Scans,
    out: &mut HashSet<String>,
) -> Result<(), Error> {
    let owner = owner.map_or_else(|| py::dirname(path), str::to_string);
    if path.ends_with(".rs") {
        let scan = scan_of(tree, path, scans)?;
        let strings = if narrowed {
            &scan.kept_strings
        } else {
            &scan.strings
        };
        for s in strings {
            string_places(path, &owner, s, out);
        }
        // A declared run-time read is written from the tree's root, not from the source.
        let data = if narrowed {
            &scan.kept_data
        } else {
            &scan.data
        };
        for s in data {
            out.extend(norm(s));
        }
        if narrowed {
            for name in &scan.mods {
                out.extend(mod_places(path, name, None));
            }
        }
    } else if narrowed && py::basename(path) == "Cargo.toml" {
        for s in manifest_strings(tree.text(path)?.unwrap_or_default()) {
            string_places(path, &owner, s, out);
        }
    } else if path.ends_with(".py") {
        let dir = py::dirname(path);
        for name in python_imports(tree.text(path)?.unwrap_or_default()) {
            out.insert(join(&dir, &format!("{name}.py")));
        }
    }
    Ok(())
}

/// `_python_imports`: the top-level modules the lines of a Python text import, at any depth of
/// it. A line of a string that reads as an import is taken as one.
fn python_imports(text: &str) -> Vec<&str> {
    const SPACE: [char; 2] = [' ', '\t'];
    let mut out = vec![];
    for line in text.split('\n') {
        let line = line.trim_start_matches(SPACE);
        let rest = |word: &str| {
            line.strip_prefix(word)
                .filter(|rest| rest.starts_with(SPACE))
        };
        let parts: Vec<&str> = match (rest("from"), rest("import")) {
            (Some(rest), _) if rest.contains(" import") => vec![rest],
            (None, Some(rest)) => rest.split(',').collect(),
            _ => continue,
        };
        for part in parts {
            let part = part.trim_start_matches(SPACE);
            let end = part
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                .unwrap_or(part.len());
            if part.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
                out.push(&part[..end]);
            }
        }
    }
    out
}

/// `TARGET_TABLES`: each kind of target a package keeps in a directory of that name, the
/// manifest's table of one target of the kind and the `[package]` key that turns finding them off.
pub const TARGET_TABLES: [(&str, &str, &str); 3] = [
    ("tests", "test", "autotests"),
    ("examples", "example", "autoexamples"),
    ("benches", "bench", "autobenches"),
];

/// `TARGET_KINDS`: every kind a call may name; one target is `<table>:<name>`.
pub const TARGET_KINDS: [&str; 5] = ["lib", "bins", "tests", "examples", "benches"];

/// Of a manifest, for each kind of [`TARGET_TABLES`]: whether cargo finds targets of the kind
/// itself, and {name: the `path` given, or none} of each target of the kind it declares.
pub type KindTargets = BTreeMap<String, (bool, BTreeMap<String, Option<String>>)>;

/// `package_targets`: the targets a manifest declares ([`KindTargets`]), and the `path` of its
/// `[lib]` and of each `[[bin]]` that gives one.
pub fn package_targets(text: &str) -> (KindTargets, Vec<String>) {
    static PATH: OnceLock<Re> = OnceLock::new();
    static NAME: OnceLock<Re> = OnceLock::new();
    let path_re = re(&PATH, r#"(?m)^\s*path\s*=\s*"([^"]+)""#, pyre::NONE);
    let name_re = re(&NAME, r#"(?m)^\s*name\s*=\s*"([^"]+)""#, pyre::NONE);
    let mut kinds: KindTargets = TARGET_TABLES
        .iter()
        .map(|(kind, _, _)| (kind.to_string(), (true, BTreeMap::new())))
        .collect();
    let mut shared = vec![];
    for (header, body) in sections(text) {
        let path = path_re.search(&body).map(|m| m.g(1).to_string());
        if header == "package" {
            for (kind, _, flag) in TARGET_TABLES {
                let flag_re = Re::new(&format!(r"(?m)^\s*{flag}\s*=\s*(true|false)\b"), pyre::NONE);
                if let Some(m) = flag_re.search(&body) {
                    kinds.get_mut(kind).expect("each kind").0 = m.g(1) == "true";
                }
            }
        } else if let Some((kind, _, _)) = TARGET_TABLES
            .iter()
            .find(|(_, one, _)| header == format!("[{one}]"))
        {
            if let Some(name) = name_re.search(&body) {
                kinds
                    .get_mut(*kind)
                    .expect("each kind")
                    .1
                    .insert(name.g(1).to_string(), path);
            }
        } else if header == "lib" || header == "[bin]" {
            shared.extend(path);
        }
    }
    (kinds, shared)
}

/// `_root_places`: the places a target whose root is `path` (from its package directory `d`) is
/// made of: the root, and the directory of a root named `main.rs`; none for a path that leaves
/// the tree.
fn root_places(d: &str, path: &str) -> Vec<String> {
    let Some(root) = norm(&join(d, path)) else {
        return vec![];
    };
    if root.rsplit('/').next() == Some("main.rs") {
        let dir = py::dirname(&root);
        vec![root, dir]
    } else {
        vec![root]
    }
}

/// `_kind_targets`: {name: its places} of each target of `kind` of the package in `d`, whose
/// files are `files`: those cargo finds unless it is told not to, and those the manifest declares.
fn kind_targets(
    files: &[&String],
    d: &str,
    kind: &str,
    auto: bool,
    declared: &BTreeMap<String, Option<String>>,
) -> BTreeMap<String, Vec<String>> {
    let base = format!("{}/", join(d, kind));
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for p in files {
        let Some(rest) = p.strip_prefix(base.as_str()) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        if parts.len() == 1 {
            if let Some(name) = parts[0].strip_suffix(".rs") {
                found
                    .entry(name.to_string())
                    .or_insert_with(|| vec![(*p).clone()]);
            }
        } else if parts.len() == 2 && parts[1] == "main.rs" {
            found.insert(
                parts[0].to_string(),
                vec![(*p).clone(), format!("{base}{}", parts[0])],
            );
        }
    }
    let mut out = if auto { found.clone() } else { BTreeMap::new() };
    for (name, path) in declared {
        let places = match path {
            None => found
                .get(name)
                .cloned()
                .unwrap_or_else(|| vec![format!("{base}{name}.rs"), format!("{base}{name}")]),
            Some(path) => root_places(d, path),
        };
        out.insert(name.clone(), places);
    }
    // A target the manifest declares at a root cargo would find is that target under the declared
    // name, not a second one: cargo infers no target at a path a table names.
    let named_roots: HashSet<String> = declared
        .keys()
        .filter_map(|name| out.get(name).and_then(|places| places.first().cloned()))
        .collect();
    out.retain(|name, places| {
        declared.contains_key(name)
            || places
                .first()
                .is_none_or(|root| !named_roots.contains(root))
    });
    out
}

/// `_test_file_target`: the test target `wz_test_args <crate> <name>` (scripts/lib/test_target.sh)
/// names of the package in `d`, whose files are `files` and whose test targets are `tests`: the
/// target whose root is the file `tests/<name>.rs`, else the first, by name, of the directory
/// targets whose directory holds `files/<name>.rs`, whatever name the manifest gives them; none
/// when that is no target of the package.
fn test_file_target(
    files: &[&String],
    d: &str,
    tests: &BTreeMap<String, Vec<String>>,
    name: &str,
) -> Option<String> {
    let own = format!("{}/{name}.rs", join(d, "tests"));
    let holds = |path: &str| files.iter().any(|f| f.as_str() == path);
    if holds(&own) {
        return tests
            .iter()
            .find(|(_, places)| places.first() == Some(&own))
            .map(|(target, _)| target.clone());
    }
    tests
        .iter()
        .find(|(_, places)| {
            places
                .iter()
                .skip(1)
                .any(|place| holds(&format!("{place}/files/{name}.rs")))
        })
        .map(|(target, _)| target.clone())
}

/// `untargeted`: of `files`, the files of the package in `d`, those below `tests`, `examples` and
/// `benches` that belong to no target of `targets` ([`Ask::targets`]): a whole directory whose
/// kind has no target named, else the places of each target of the kind not named. A place that
/// holds a target named, or the library's or a binary's declared root, is never left out. A
/// `testfile:<name>` is the test target [`test_file_target`] finds, or every test when it finds
/// none.
pub fn untargeted(
    tree: &Corpus,
    d: &str,
    files: &[&String],
    targets: &BTreeSet<String>,
) -> Result<BTreeSet<String>, Error> {
    let text = tree.text(&join(d, "Cargo.toml"))?.unwrap_or_default();
    let (kinds, shared) = package_targets(text);
    let mut keep: HashSet<String> = shared.iter().flat_map(|p| root_places(d, p)).collect();
    let mut found: BTreeMap<&str, BTreeMap<String, Vec<String>>> = BTreeMap::new();
    for (kind, _, _) in TARGET_TABLES {
        let (auto, declared) = &kinds[kind];
        found.insert(kind, kind_targets(files, d, kind, *auto, declared));
    }
    let test_table = TARGET_TABLES
        .iter()
        .find_map(|(kind, one, _)| (*kind == "tests").then_some(*one))
        .unwrap_or("test");
    let targets: BTreeSet<String> = targets
        .iter()
        .map(|t| match t.strip_prefix("testfile:") {
            Some(name) => match test_file_target(files, d, &found["tests"], name) {
                Some(target) => format!("{test_table}:{target}"),
                None => "tests".to_string(),
            },
            None => t.clone(),
        })
        .collect();
    let targets = &targets;
    for (kind, one, _) in TARGET_TABLES {
        let got = &found[kind];
        for (name, places) in got {
            if targets.contains(kind) || targets.contains(&format!("{one}:{name}")) {
                keep.extend(places.iter().cloned());
            }
        }
    }
    let mut out = BTreeSet::new();
    for (kind, one, _) in TARGET_TABLES {
        if targets.contains(kind) {
            continue;
        }
        let base = format!("{}/", join(d, kind));
        let prefix = format!("{one}:");
        let named: HashSet<&str> = targets
            .iter()
            .filter_map(|t| t.strip_prefix(prefix.as_str()))
            .collect();
        let below = files.iter().filter(|p| p.starts_with(base.as_str()));
        if named.is_empty() {
            out.extend(below.map(|p| (*p).clone()));
        } else {
            let drop: HashSet<String> = found[kind]
                .iter()
                .filter(|(name, _)| !named.contains(name.as_str()))
                .flat_map(|(_, places)| places.iter().cloned())
                .collect();
            out.extend(below.filter(|p| held(p, &drop)).map(|p| (*p).clone()));
        }
    }
    out.retain(|p| !held(p, &keep));
    Ok(out)
}

/// {kind: {name: its places}} of each target kind of a package ([`package_targets_of`]).
pub type TargetPlaces = BTreeMap<String, BTreeMap<String, Vec<String>>>;

/// `package_targets_of`: of the package in `d`, {kind: {name: its places}} of each target kind
/// of [`TARGET_TABLES`] ([`kind_targets`]), and the root of every target, those of the library and
/// the binaries a manifest gives a `path` too.
pub fn package_targets_of(
    tree: &Corpus,
    d: &str,
) -> Result<(TargetPlaces, BTreeSet<String>), Error> {
    let under = tree.under(d);
    let files: Vec<&String> = under.iter().collect();
    let (kinds, shared) = package_targets(tree.text(&join(d, "Cargo.toml"))?.unwrap_or_default());
    let mut found = BTreeMap::new();
    for (kind, _, _) in TARGET_TABLES {
        let (auto, declared) = &kinds[kind];
        found.insert(
            kind.to_string(),
            kind_targets(&files, d, kind, *auto, declared),
        );
    }
    let mut roots: BTreeSet<String> = found
        .values()
        .flat_map(|targets| {
            targets
                .values()
                .filter_map(|places| places.first().cloned())
        })
        .collect();
    roots.extend(
        shared
            .iter()
            .filter_map(|p| root_places(d, p).into_iter().next()),
    );
    Ok((found, roots))
}

/// Where a crate loads a Rust source ([`module_of`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Module {
    /// it does not load it
    Not,
    /// the module names from the root to it
    At(Vec<String>),
    /// why this reader cannot tell where it does
    Unknown(String),
}

/// `module_of`: the module names, from the crate root `root` (whose children are beside it) to
/// the Rust source `path`, under which the crate loads it. Each source on the way must be
/// `plain_mods`, so a module it does not declare is one it does not load.
pub fn module_of(
    tree: &Corpus,
    root: &str,
    path: &str,
    scans: &mut Scans,
) -> Result<Module, Error> {
    if path == root {
        return Ok(Module::Unknown("it is the crate's root".into()));
    }
    let base = py::dirname(root);
    let prefix = if base.is_empty() {
        String::new()
    } else {
        format!("{base}/")
    };
    let Some(rel) = path
        .strip_prefix(prefix.as_str())
        .and_then(|r| r.strip_suffix(".rs"))
    else {
        return Ok(Module::Not);
    };
    let mut names: Vec<String> = rel.split('/').map(str::to_string).collect();
    if names.last().is_some_and(|n| n == "mod") {
        names.pop();
    }
    let segment = |n: &String| {
        let mut chars = n.chars();
        chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    if names.is_empty() || !names.iter().all(segment) {
        return Ok(Module::Not);
    }
    let mut at = root.to_string();
    for (k, name) in names.iter().enumerate() {
        let scan = scan_of(tree, &at, scans)?;
        if !scan.plain_mods {
            return Ok(Module::Unknown(format!(
                "{at} may load a module elsewhere than its name says"
            )));
        }
        if !scan.mods.contains(name) && !scan.test_mods.contains(&(name.clone(), None)) {
            return Ok(Module::Not);
        }
        let stem = format!("{prefix}{}", names[..=k].join("/"));
        let mut found = vec![];
        for p in [format!("{stem}.rs"), format!("{stem}/mod.rs")] {
            if tree.oid(&p)?.is_some() {
                found.push(p);
            }
        }
        if found.len() != 1 {
            return Ok(Module::Unknown(format!(
                "{at} declares module {name}, found in {} places",
                found.len()
            )));
        }
        at = found.remove(0);
    }
    Ok(if at == path {
        Module::At(names)
    } else {
        Module::Not
    })
}

/// What the strings and run-time reads of the kept file `path` may name ([`places`] of every
/// string, owned by the package directory `owner`).
pub fn named_places(
    tree: &Corpus,
    path: &str,
    owner: Option<&str>,
    scans: &mut Scans,
) -> Result<HashSet<String>, Error> {
    let mut out = HashSet::new();
    places(tree, path, owner, false, scans, &mut out)?;
    Ok(out)
}

/// Whether `path` is one of `places` or below one ([`held`]).
pub fn held_by(path: &str, places: &HashSet<String>) -> bool {
    held(path, places)
}

/// Of `paths`, the closure of `builds` (`{workspace root: root keys}`), what a lane reads of a
/// package it builds only as a dependency: no file below the package's `tests`, `benches` and
/// `examples`, no source of a module a test-only `mod` declares, and each other source without
/// its test-only items (`rust_items`). A file a kept file may name (a string literal, a `mod`)
/// stays, and a package that is a root in any workspace is read whole but for the targets no
/// build of it compiles (`asks`, each root key's [`Ask`]; a key without one compiles every
/// target, [`untargeted`]), and one whose every build compiles no target that links its
/// dev-dependencies ([`Ask::dev`]) is read as a dependency is, since none compiles its test-only
/// code; one outside the closure and below one of it is read whole. (the paths left out, {path:
/// what it is listed with}).
pub fn test_free(
    tree: &Corpus,
    spaces: &IndexMap<String, Workspace>,
    builds: &IndexMap<String, BTreeSet<String>>,
    paths: &BTreeSet<String>,
    asks: &BTreeMap<String, BTreeMap<String, Ask>>,
    scans: &mut Scans,
) -> Result<(BTreeSet<String>, BTreeMap<String, String>), Error> {
    let mut level: HashMap<String, u8> = HashMap::new();
    for ws in spaces.values() {
        for p in ws.packages.values() {
            for d in &p.dirs {
                level.entry(d.clone()).or_insert(0);
            }
        }
    }
    for (root, keys) in builds {
        let ws = &spaces[root];
        let held = asks.get(root);
        for k in closure(ws, keys) {
            let tested = keys.contains(&k) && held.and_then(|h| h.get(&k)).is_none_or(|a| a.dev);
            let l = if tested { 2 } else { 1 };
            for d in &ws.packages[&k].dirs {
                let e = level.entry(d.clone()).or_insert(0);
                *e = (*e).max(l);
            }
        }
    }
    let owners: HashMap<&String, Option<String>> =
        paths.iter().map(|p| (p, owner(p, &level))).collect();
    let narrowed = |p: &String| owners[p].as_ref().is_some_and(|o| level[o] == 1);
    let mut deps: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for p in paths {
        if let Some(o) = owners[p].as_ref().filter(|o| level[*o] == 1) {
            deps.entry(o.clone()).or_default().push(p);
        }
    }
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    for (d, files) in &deps {
        let test_dirs: Vec<String> = TEST_DIRS
            .iter()
            .map(|t| format!("{}/", join(d, t)))
            .collect();
        let mut targets: HashSet<String> = HashSet::new();
        for p in files {
            if test_dirs.iter().any(|t| p.starts_with(t.as_str())) {
                dropped.insert((*p).clone());
            } else if p.ends_with(".rs") {
                for (name, lit) in &scan_of(tree, p, scans)?.test_mods {
                    targets.extend(mod_places(p, name, lit.as_deref()));
                }
            }
        }
        for p in files {
            if held(p, &targets) {
                dropped.insert((*p).clone());
            }
        }
    }
    // A package the lane builds itself compiles the targets its builds name; one any build names
    // with no target listed compiles every one.
    let mut chosen: HashMap<String, Option<BTreeSet<String>>> = HashMap::new();
    for (root, keys) in builds {
        let held_asks = asks.get(root);
        for k in keys {
            let got = held_asks
                .and_then(|h| h.get(k))
                .and_then(|a| a.targets.clone());
            for d in &spaces[root].packages[k].dirs {
                let merged = match (chosen.get(d), &got) {
                    (None, _) => got.clone(),
                    (Some(Some(was)), Some(got)) => Some(was.union(got).cloned().collect()),
                    _ => None,
                };
                chosen.insert(d.clone(), merged);
            }
        }
    }
    let mut roots: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for p in paths {
        if let Some(o) = owners[p]
            .as_ref()
            .filter(|o| level[*o] == 2 && matches!(chosen.get(*o), Some(Some(_))))
        {
            roots.entry(o.clone()).or_default().push(p);
        }
    }
    for (d, files) in &roots {
        if let Some(Some(targets)) = chosen.get(d) {
            dropped.extend(untargeted(tree, d, files, targets)?);
        }
    }
    let mut kept: Vec<&String> = paths.iter().filter(|p| !dropped.contains(*p)).collect();
    while !kept.is_empty() && !dropped.is_empty() {
        let mut found: HashSet<String> = HashSet::new();
        for p in &kept {
            places(
                tree,
                p,
                owners[*p].as_deref(),
                narrowed(p),
                scans,
                &mut found,
            )?;
            // A kept source of a narrowed package loads every module it declares, its tests'
            // included: the build compiles that source's tests.
            if p.ends_with(".rs") && owners[*p].as_ref().is_some_and(|o| roots.contains_key(o)) {
                let scan = scan_of(tree, p, scans)?;
                for name in &scan.mods {
                    found.extend(mod_places(p, name, None));
                }
                for (name, lit) in &scan.test_mods {
                    found.extend(mod_places(p, name, lit.as_deref()));
                }
            }
        }
        let back: BTreeSet<String> = dropped
            .iter()
            .filter(|q| held(q, &found))
            .cloned()
            .collect();
        dropped.retain(|q| !back.contains(q));
        kept = paths.iter().filter(|p| back.contains(*p)).collect();
    }
    let mut views = BTreeMap::new();
    for files in deps.values() {
        for p in files {
            if dropped.contains(*p) || !p.ends_with(".rs") {
                continue;
            }
            if let Some(free) = &scan_of(tree, p, scans)?.free {
                views.insert((*p).clone(), format!("{TEST_FREE}{free}"));
            }
        }
    }
    Ok((dropped, views))
}

/// The package directories of a tree's workspaces, as [`owner`] reads them.
fn package_level(spaces: &IndexMap<String, Workspace>) -> HashMap<String, u8> {
    spaces
        .values()
        .flat_map(|ws| ws.packages.values())
        .flat_map(|p| p.dirs.iter().map(|d| (d.clone(), 0)))
        .collect()
}

/// `package_sources`: {package: the Rust sources of `paths` it holds, a package below it apart}
/// of the local packages `keys` of the workspace `root`.
pub fn package_sources<'k>(
    spaces: &IndexMap<String, Workspace>,
    root: &str,
    keys: impl Iterator<Item = &'k String>,
    paths: &BTreeSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let level = package_level(spaces);
    let mut by_dir: HashMap<&str, &String> = HashMap::new();
    for k in keys {
        let p = &spaces[root].packages[k];
        if p.source.is_empty() && p.dirs.len() == 1 {
            by_dir.insert(p.dirs[0].as_str(), k);
        }
    }
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths.iter().filter(|p| p.ends_with(".rs")) {
        let held = owner(path, &level);
        if let Some(key) = held.and_then(|d| by_dir.get(d.as_str())) {
            out.entry((*key).clone()).or_default().push(path.clone());
        }
    }
    out
}

/// `cfg_features`: the features a `cfg` of a module of one of these sources asks for.
pub fn cfg_features(
    tree: &Corpus,
    files: &[String],
    scans: &mut Scans,
) -> Result<BTreeSet<String>, Error> {
    let mut out = BTreeSet::new();
    for p in files {
        let scan = scan_of(tree, p, scans)?;
        out.extend(scan.own_cfg.iter().flatten().cloned());
        for (_, needs) in &scan.mod_cfgs {
            out.extend(needs.iter().flatten().cloned());
        }
    }
    Ok(out)
}

fn needs_met(needs: &Needs, features: &BTreeSet<String>) -> bool {
    needs
        .iter()
        .any(|alt| alt.iter().all(|f| features.contains(f)))
}

/// `gated_off`: of `files`, the Rust sources of one package a build reads, those it does not
/// compile when its features are among `features`, but the ones in `named`. A module under a
/// `cfg` those features do not meet is not compiled, so a change to its file moves nothing of
/// the build, and a file that opens with such a `#![cfg]` is compiled to nothing but that line.
/// A file a kept source loads by another `mod` is kept. A `mod` a macro's expansion alone
/// spells is not seen, so this is a selection, not a proof.
pub fn gated_off(
    tree: &Corpus,
    files: &[String],
    features: &BTreeSet<String>,
    named: &BTreeSet<String>,
    scans: &mut Scans,
) -> Result<BTreeSet<String>, Error> {
    let held: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut read: HashMap<&str, Rc<RustScan>> = HashMap::new();
    for p in files {
        read.insert(p, scan_of(tree, p, scans)?);
    }
    let closed: HashSet<&str> = files
        .iter()
        .map(String::as_str)
        .filter(|p| !needs_met(&read[p].own_cfg, features))
        .collect();
    let mut off: BTreeSet<String> = closed.iter().map(|p| p.to_string()).collect();
    let bases = |p: &str| {
        let stem = p.strip_suffix(".rs").unwrap_or(p).to_string();
        [py::dirname(p), stem]
    };
    for p in files {
        for (name, needs) in &read[p.as_str()].mod_cfgs {
            if needs_met(needs, features) {
                continue;
            }
            // Beside the source or in the directory named after it: where its file is found. In
            // both, or in neither, nothing says which it loads.
            let mut stems: Vec<String> = bases(p).iter().map(|b| join(b, name)).collect();
            stems.retain(|s| {
                held.contains(format!("{s}.rs").as_str())
                    || held.contains(format!("{s}/mod.rs").as_str())
            });
            if let [stem] = stems.as_slice() {
                let (file, below) = (format!("{stem}.rs"), format!("{stem}/"));
                off.extend(
                    files
                        .iter()
                        .filter(|q| **q == file || q.starts_with(&below))
                        .cloned(),
                );
            }
        }
    }
    off.retain(|p| !named.contains(p));
    let mut work: Vec<String> = files
        .iter()
        .filter(|p| !off.contains(*p))
        .cloned()
        .collect();
    while let Some(p) = work.pop() {
        for (name, needs) in &read[p.as_str()].mod_cfgs {
            if !needs_met(needs, features) {
                continue;
            }
            for base in bases(&p) {
                let stem = join(&base, name);
                for q in [format!("{stem}.rs"), format!("{stem}/mod.rs")] {
                    if !closed.contains(q.as_str()) && off.remove(&q) {
                        work.push(q);
                    }
                }
            }
        }
    }
    Ok(off)
}

/// `named_sources`: the Rust sources the Rust sources `paths` of a build name: each a string
/// literal's path ends at, and each below a run-time read one declares (`views` as in
/// [`named_reach`]).
pub fn named_sources(
    tree: &Corpus,
    spaces: &IndexMap<String, Workspace>,
    paths: &BTreeSet<String>,
    views: &BTreeMap<String, String>,
    scans: &mut Scans,
) -> Result<BTreeSet<String>, Error> {
    let level = package_level(spaces);
    let entries = tree.entries();
    let mut found: HashSet<String> = HashSet::new();
    let mut out: BTreeSet<String> = BTreeSet::new();
    for path in paths.iter().filter(|p| p.ends_with(".rs")) {
        let scan = scan_of(tree, path, scans)?;
        let pkg = owner(path, &level).unwrap_or_else(|| py::dirname(path));
        let (strings, data) = if views.contains_key(path) {
            (&scan.kept_strings, &scan.kept_data)
        } else {
            (&scan.strings, &scan.data)
        };
        for s in strings.iter().filter(|s| s.ends_with(".rs")) {
            string_places(path, &pkg, s, &mut found);
        }
        for place in data.iter().filter_map(|s| norm(s)) {
            if entries.contains_key(&place) {
                out.insert(place);
            } else {
                out.extend(tree.under(&place));
            }
        }
    }
    out.extend(found.into_iter().filter(|p| entries.contains_key(p)));
    out.retain(|p| p.ends_with(".rs"));
    Ok(out)
}

/// The places [`places`] gives a file of a tree, by its blob, its path, its owner and whether it is
/// read narrowed: many lanes read the same sources.
pub type PlaceCache = HashMap<(String, String, Option<String>, bool), Rc<Vec<String>>>;

/// What the inputs `paths` of a build name outside themselves: every tracked file below a place
/// a Rust source's string literal or a manifest's string may name, or a module a Python script
/// imports from its own directory ([`places`]), and what those files name in turn, until nothing
/// new is named. A source `views` lists without its test-only
/// items is a dependency's, read for its kept literals and `mod`s; any other source is read for
/// every literal, as a build of its tests compiles them. A manifest's string that names a package
/// directory is an edge of the graph, not a read. A place inside a submodule is its gitlink.
/// (the tracked paths not in `paths`, {gitlink: commit}).
pub fn named_reach(
    tree: &Corpus,
    spaces: &IndexMap<String, Workspace>,
    paths: &BTreeSet<String>,
    views: &BTreeMap<String, String>,
    scans: &mut Scans,
    cache: &mut PlaceCache,
) -> Result<(BTreeSet<String>, IndexMap<String, String>), Error> {
    let mut level: HashMap<String, u8> = HashMap::new();
    for ws in spaces.values() {
        for p in ws.packages.values() {
            for d in &p.dirs {
                level.insert(d.clone(), 0);
            }
        }
    }
    // A manifest's string that names a package's directory, or one holding packages, is a member
    // or a path dependency: an edge of the graph the lock holds, not a file the build reads.
    let mut graph_dirs: HashSet<String> = HashSet::new();
    for d in level.keys() {
        let parts: Vec<&str> = d.split('/').collect();
        for i in 1..=parts.len() {
            graph_dirs.insert(parts[..i].join("/"));
        }
    }
    let gitlinks = tree.gitlinks();
    let entries = tree.entries();
    let mut held: HashSet<String> = paths.iter().cloned().collect();
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut links: IndexMap<String, String> = IndexMap::new();
    let mut followed: HashSet<String> = HashSet::new();
    let mut queue: Vec<String> = paths.iter().rev().cloned().collect();
    while let Some(path) = queue.pop() {
        let manifest = py::basename(&path) == "Cargo.toml";
        if !(manifest || path.ends_with(".rs") || path.ends_with(".py")) {
            continue;
        }
        let narrowed = manifest || views.contains_key(&path);
        let pkg = owner(&path, &level);
        let key = tree
            .oid(&path)?
            .map(|oid| (oid, path.clone(), pkg.clone(), narrowed));
        let named = match key.as_ref().and_then(|k| cache.get(k)) {
            Some(kept) => kept.clone(),
            None => {
                let mut out: HashSet<String> = HashSet::new();
                places(tree, &path, pkg.as_deref(), narrowed, scans, &mut out)?;
                let mut sorted: Vec<String> = out.into_iter().collect();
                sorted.sort();
                let sorted = Rc::new(sorted);
                if let Some(k) = key {
                    cache.insert(k, sorted.clone());
                }
                sorted
            }
        };
        for place in named.iter() {
            if followed.contains(place) || (manifest && graph_dirs.contains(place)) {
                continue;
            }
            followed.insert(place.clone());
            let link = gitlinks
                .keys()
                .find(|g| place == *g || place.starts_with(&format!("{g}/")));
            if let Some(g) = link {
                links.insert(g.clone(), gitlinks[g].clone());
                continue;
            }
            let reached = if entries.contains_key(place) {
                vec![place.clone()]
            } else {
                tree.under(place)
            };
            for p in reached {
                if let Some(c) = gitlinks.get(&p) {
                    links.insert(p, c.clone());
                } else if held.insert(p.clone()) {
                    found.insert(p.clone());
                    queue.push(p);
                }
            }
        }
    }
    Ok((found, links))
}

/// The (workspace, key) pairs a package spec names; a workspace is named by its root directory, `.`
/// the tree's root.
pub fn resolve(spaces: &IndexMap<String, Workspace>, spec: &str) -> Vec<(String, String)> {
    let (ws_name, name) = match spec.split_once(':') {
        Some((w, n)) => (Some(w), n),
        None => (None, spec),
    };
    if let Some(ws_name) = ws_name {
        let ws_name = if ws_name == "." { "" } else { ws_name };
        let Some(ws) = spaces.get(ws_name) else {
            return vec![];
        };
        if name == "*" {
            return ws
                .members
                .iter()
                .map(|k| (ws_name.to_string(), k.clone()))
                .collect();
        }
        return ws
            .find(name)
            .into_iter()
            .filter(|k| ws.packages[k].source.is_empty())
            .map(|k| (ws_name.to_string(), k))
            .collect();
    }
    let local: Vec<(String, String)> = spaces
        .iter()
        .flat_map(|(r, ws)| {
            ws.find(name)
                .into_iter()
                .filter(|k| ws.packages[k].source.is_empty())
                .map(|k| (r.clone(), k))
                .collect::<Vec<_>>()
        })
        .collect();
    let members: Vec<(String, String)> = local
        .iter()
        .filter(|(r, k)| spaces[r].packages[k].member)
        .cloned()
        .collect();
    let mut out = if members.is_empty() { local } else { members };
    out.sort();
    out
}

/// The (workspace, key) pairs of the local package `name` of wz's own workspace: the one at the
/// tree's root, or `crates/` in a tree from before it was rooted there, which a plan still reads as
/// the base of a branch.
pub fn product_package(spaces: &IndexMap<String, Workspace>, name: &str) -> Vec<(String, String)> {
    let root = if spaces.contains_key("") {
        "."
    } else {
        "crates"
    };
    resolve(spaces, &format!("{root}:{name}"))
}

/// The local packages a tracked path belongs to.
pub fn owners(spaces: &IndexMap<String, Workspace>, path: &str) -> Vec<(String, String)> {
    let mut out: BTreeSet<(String, String)> = BTreeSet::new();
    for (root, ws) in spaces {
        let mut best: Vec<(usize, String)> = vec![];
        for (k, p) in &ws.packages {
            for d in p.dirs.iter().chain(p.gitlinks.iter()) {
                if under(path, d) {
                    best.push((d.len(), k.clone()));
                }
            }
        }
        if let Some(depth) = best.iter().map(|b| b.0).max() {
            out.extend(
                best.into_iter()
                    .filter(|b| b.0 == depth)
                    .map(|b| (root.clone(), b.1)),
            );
        }
    }
    out.into_iter().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_corpus::scratch::Fixture;

    #[test]
    fn graph_file_reads_manifests_locks_pins_and_configs() {
        // Red if a manifest, a lock, a pin or a cargo configuration is read for its presence
        // alone, or a path that only decides target discovery for what it holds.
        let held = [
            "crates/Cargo.toml",
            "crates/Cargo.lock",
            "rust-toolchain.toml",
            "crates/.cargo/config.toml",
            "crates/core/src/lib.rs",
            "crates/core/tests/t.rs",
            "crates/core/build.rs",
        ];
        let got: Vec<bool> = held.iter().map(|p| graph_file(p)).collect();
        assert_eq!(got, vec![true, true, true, true, false, false, false]);
    }

    /// Red if a target the manifest names at a root cargo would find is read as two, or a file of a
    /// target is looked up by the name of the place that holds it rather than by the target's
    /// places.
    #[test]
    fn lane_graph_a_declared_test_root_is_one_target_under_its_declared_name() {
        let owned: Vec<String> = [
            "t/k/tests/it/main.rs",
            "t/k/tests/it/files/m.rs",
            "t/k/tests/one.rs",
            "t/k/tests/two.rs",
        ]
        .iter()
        .map(|p| (*p).to_string())
        .collect();
        let files: Vec<&String> = owned.iter().collect();
        let declared: BTreeMap<String, Option<String>> = [
            ("k_it".to_string(), Some("tests/it/main.rs".to_string())),
            ("k_one".to_string(), Some("tests/one.rs".to_string())),
        ]
        .into_iter()
        .collect();
        let named = kind_targets(&files, "t/k", "tests", true, &declared);
        assert_eq!(
            named.keys().cloned().collect::<Vec<_>>(),
            vec!["k_it", "k_one", "two"]
        );
        let found: Vec<Option<String>> = ["m", "one", "two", "it"]
            .iter()
            .map(|n| test_file_target(&files, "t/k", &named, n))
            .collect();
        assert_eq!(
            found,
            vec![
                Some("k_it".to_string()),
                Some("k_one".to_string()),
                Some("two".to_string()),
                None
            ]
        );
    }

    /// Red if a module path is read from a file no `mod` on the way loads, or a module found in
    /// two places, or below a text that may load it elsewhere, is read as one place.
    #[test]
    fn lane_graph_module_of_follows_plain_mods_from_the_root() {
        let fx = Fixture::new();
        let files: Vec<(&str, Option<&str>)> = vec![
            ("t/it/main.rs", Some("mod files;\nmod gone;\n")),
            ("t/it/files.rs", Some("mod t;\nmod both;\nmod none;\n")),
            ("t/it/files/t.rs", Some("#[test]\nfn a() {}\n")),
            ("t/it/files/u.rs", Some("#[test]\nfn b() {}\n")),
            ("t/it/files/both.rs", Some("")),
            ("t/it/files/both/mod.rs", Some("")),
            ("t/it/other/x.rs", Some("")),
            ("t/one.rs", Some("mod common;\n")),
            ("t/common/mod.rs", Some("fn c() {}\n")),
            ("t/wild.rs", Some("items!{}\nmod common;\n")),
        ];
        let rev = fx.commit(&files, &[]);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let mut scans = Scans::new();
        let at = |names: &[&str]| Module::At(names.iter().map(|n| n.to_string()).collect());
        let unknown = |why: &str| Module::Unknown(why.to_string());
        let cases = [
            ("t/it/main.rs", "t/it/files/t.rs", at(&["files", "t"])),
            ("t/it/main.rs", "t/it/files.rs", at(&["files"])),
            ("t/it/main.rs", "t/it/files/u.rs", Module::Not),
            ("t/it/main.rs", "t/it/other/x.rs", Module::Not),
            (
                "t/it/main.rs",
                "t/it/files/both.rs",
                unknown("t/it/files.rs declares module both, found in 2 places"),
            ),
            (
                "t/it/main.rs",
                "t/it/main.rs",
                unknown("it is the crate's root"),
            ),
            ("t/one.rs", "t/common/mod.rs", at(&["common"])),
            ("t/one.rs", "t/it/files/t.rs", Module::Not),
            (
                "t/wild.rs",
                "t/common/mod.rs",
                unknown("t/wild.rs may load a module elsewhere than its name says"),
            ),
        ];
        for (root, path, want) in cases {
            assert_eq!(
                module_of(&tree, root, path, &mut scans).unwrap(),
                want,
                "{path} under {root}"
            );
        }
    }

    fn commit_fixture(fx: &Fixture) -> String {
        let files: Vec<(&str, Option<&str>)> =
            fixture::FILES.iter().map(|(p, t)| (*p, Some(*t))).collect();
        let links: Vec<(&str, Option<&str>)> =
            fixture::LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
        fx.commit(&files, &links)
    }

    fn set(keys: Vec<String>) -> BTreeSet<String> {
        keys.into_iter().collect()
    }

    /// Red if `[workspace] exclude` is not read ([`excluded`]): a root workspace's patched copy in
    /// a directory it excludes would read as a member, as the crates do.
    #[test]
    fn a_root_workspace_makes_no_member_of_an_excluded_patch_copy() {
        let lock = concat!(
            "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n",
            "dependencies = [\n \"x\",\n]\n\n[[package]]\nname = \"x\"\nversion = \"1.0.0\"\n",
        );
        let rooted = |manifest: &str| {
            Corpus::in_memory([
                ("Cargo.toml", manifest.to_string()),
                ("Cargo.lock", lock.to_string()),
                (
                    "crates/a/Cargo.toml",
                    "[package]\nname = \"a\"\nversion = \"0.1.0\"\n\n[dependencies]\nx = \"1\"\n"
                        .to_string(),
                ),
                ("crates/a/src/lib.rs", "\n".to_string()),
                (
                    "third/x/Cargo.toml",
                    "[package]\nname = \"x\"\nversion = \"1.0.0\"\n".to_string(),
                ),
                ("third/x/src/lib.rs", "\n".to_string()),
            ])
        };
        let patch = "\n[patch.crates-io]\nx = { path = \"third/x\" }\n";
        let excluding = format!(
            "[workspace]\nmembers = [\"crates/a\"]\nexclude = [\n    \"third\", # copies\n]\n{patch}"
        );
        let spaces = read(&rooted(&excluding)).unwrap();
        let ws = &spaces.good[""];
        assert_eq!(ws.members, ws.find("a"));
        let x = ws.find("x");
        assert_eq!(x.len(), 1, "{x:?}");
        assert_eq!(ws.packages[&x[0]].dirs, ["third/x"]);
        assert!(!ws.packages[&x[0]].member);
        let at_root = vec![(String::new(), ws.find("a")[0].clone())];
        assert_eq!(resolve(&spaces.good, ".:*"), at_root);
        assert_eq!(resolve(&spaces.good, ".:a"), at_root);
        assert!(resolve(&spaces.good, ".:gone").is_empty());
        assert_eq!(product_package(&spaces.good, "a"), at_root);
        let plain = format!("[workspace]\nmembers = [\"crates/a\"]\n{patch}");
        let spaces = read(&rooted(&plain)).unwrap();
        let ws = &spaces.good[""];
        let mut names: Vec<String> = ws
            .members
            .iter()
            .map(|k| ws.packages[k].name.clone())
            .collect();
        names.sort();
        assert_eq!(names, ["a", "x"]);
    }

    #[test]
    fn lane_graph_selftest_cases() {
        let fx = Fixture::new();
        let rev = commit_fixture(&fx);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let spaces = read(&tree).unwrap();
        assert_eq!(
            spaces.good.keys().cloned().collect::<Vec<_>>(),
            vec!["crates", "tool"]
        );
        let ws = &spaces.good["crates"];
        let names = |keys: &BTreeSet<String>| {
            let mut v: Vec<String> = keys.iter().map(|k| ws.packages[k].name.clone()).collect();
            v.sort();
            v
        };
        let app = set(ws.find("app"));
        let app_closure = names(&closure(ws, &app));
        assert!(
            app_closure.contains(&"support".to_string()),
            "{app_closure:?}"
        );
        assert!(
            !app_closure.contains(&"leaf".to_string())
                && !app_closure.contains(&"other".to_string())
        );
        for n in ["core", "regdep", "subcrate"] {
            assert!(app_closure.contains(&n.to_string()));
        }
        assert_eq!(ws.dev_only[&ws.find("core")[0]], set(ws.find("leaf")));
        assert!(!ws.packages[&ws.find("regdep")[0]].member);
        let sub = &ws.packages[&ws.find("subcrate")[0]];
        assert!(sub.gitlinks == vec!["vendor/sub".to_string()] && sub.dirs.is_empty());
        assert_eq!(
            names(&reverse_closure(ws, &set(ws.find("core")))),
            vec!["app", "core"]
        );
        assert_eq!(
            names(&reverse_closure(ws, &set(ws.find("support")))),
            vec!["app", "support"]
        );
        assert_eq!(
            names(&reverse_closure(ws, &set(ws.find("leaf")))),
            vec!["core", "leaf"]
        );
        assert_eq!(names(&reverse_closure(ws, &app)), vec!["app"]);
        let (paths, links, lock) = inputs(&tree, ws, &app, None).unwrap();
        assert!(
            paths.contains("crates/core/src/lib.rs") && paths.contains("crates/support/src/lib.rs")
        );
        assert!(!paths.contains("crates/leaf/src/lib.rs") && !paths.contains("README.md"));
        for p in [
            "crates/Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            assert!(paths.contains(p), "{p}");
        }
        // Red if a member's manifest outside the closure is read again (`workspace_files`
        // holding every member's): its edit would move every lane of the workspace.
        assert!(!paths.contains("crates/leaf/Cargo.toml"), "{paths:?}");
        assert_eq!(
            links.into_iter().collect::<Vec<_>>(),
            vec![("vendor/sub".to_string(), "1".repeat(40))]
        );
        assert!(
            lock.iter().any(|e| e.starts_with("regdep 1.0.0"))
                && !lock.iter().any(|e| e.starts_with("other "))
        );
        assert_eq!(
            owners(&spaces.good, "crates/core/src/lib.rs"),
            vec![
                ("crates".to_string(), ws.find("core")[0].clone()),
                (
                    "tool".to_string(),
                    spaces.good["tool"].find("core")[0].clone()
                )
            ]
        );
        assert_eq!(
            resolve(&spaces.good, "core"),
            vec![("crates".to_string(), ws.find("core")[0].clone())]
        );
        let mut all: Vec<String> = resolve(&spaces.good, "crates:*")
            .into_iter()
            .map(|(_, k)| ws.packages[&k].name.clone())
            .collect();
        all.sort();
        assert_eq!(all, vec!["app", "core", "leaf", "support"]);
        assert!(resolve(&spaces.good, ".:*").is_empty());
        assert_eq!(
            product_package(&spaces.good, "core"),
            vec![("crates".to_string(), ws.find("core")[0].clone())]
        );
        assert!(product_package(&spaces.good, "tool").is_empty());
        assert!(spaces.broken.is_empty());
        let (graph_paths, graph_links) = manifest_inputs(&tree);
        for p in [
            "crates/Cargo.toml",
            "crates/Cargo.lock",
            "crates/core/Cargo.toml",
            "tool/Cargo.toml",
            "tool/Cargo.lock",
            "rust-toolchain.toml",
            ".cargo/config.toml",
            "crates/app/src/main.rs",
            "crates/core/src/lib.rs",
            "tool/src/main.rs",
        ] {
            assert!(graph_paths.contains(p), "{p}");
        }
        assert!(!graph_paths.contains("README.md") && graph_links.len() == 1);
        let ghost = format!(
            "{}\n[[package]]\nname = \"ghost\"\nversion = \"0.1.0\"\ndependencies = [\n \"nowhere\",\n]\n",
            fixture::FILES.iter().find(|(p, _)| *p == "tool/Cargo.lock").unwrap().1
        );
        let bad_rev = fx.commit(&[("tool/Cargo.lock", Some(&ghost))], &[]);
        let bad = read(&Corpus::commit(fx.root(), &bad_rev).unwrap()).unwrap();
        assert!(bad.good.keys().eq(["crates"].iter()) && bad.broken.contains_key("tool"));
        assert!(
            resolve(&spaces.good, "nope").is_empty()
                && resolve(&spaces.good, "nows:app").is_empty()
        );
    }

    #[test]
    fn lane_graph_lock_and_kind_reading() {
        assert!(parse_lock(
            "[[package]]\nname = \"a\"\nversion = \"1\"\ndependencies = [\n  bad\n]\n",
            "f"
        )
        .is_err());
        assert!(parse_lock("[[package]]\nname = \"a\"\n", "f").is_err());
        let two = [
            LockPackage {
                name: Some("a".into()),
                version: Some("1".into()),
                ..Default::default()
            },
            LockPackage {
                name: Some("a".into()),
                version: Some("2".into()),
                ..Default::default()
            },
        ];
        let by: HashMap<String, Vec<&LockPackage>> = [("a".to_string(), two.iter().collect())]
            .into_iter()
            .collect();
        assert!(dep_target("a", &by, "f").is_err());
        assert_eq!(dep_target("a 2", &by, "f").unwrap().version(), "2");
        let reg = "registry+https://github.com/rust-lang/crates.io-index";
        let twins = [
            LockPackage {
                name: Some("b".into()),
                version: Some("1".into()),
                ..Default::default()
            },
            LockPackage {
                name: Some("b".into()),
                version: Some("1".into()),
                source: Some(reg.into()),
                ..Default::default()
            },
        ];
        let by: HashMap<String, Vec<&LockPackage>> = [("b".to_string(), twins.iter().collect())]
            .into_iter()
            .collect();
        assert_eq!(dep_target("b 1", &by, "f").unwrap().source(), "");
        assert_eq!(
            dep_target(&format!("b 1 ({reg})"), &by, "f")
                .unwrap()
                .source(),
            reg
        );
        let manifest = "[dependencies]\nx = { path = \"x\" }\n\n[dev-dependencies]\nx = { path = \"x\" }\ny = \"1\"\nz2 = { package = \"zed\", version = \"1\" }\n";
        assert_eq!(
            dev_only_names(manifest),
            ["y", "zed"].iter().map(|s| s.to_string()).collect()
        );
        let binned =
            format!("{manifest}\n[[bin]]\nname = \"tool\"\n\n[dependencies.y]\nversion = \"1\"\n");
        assert_eq!(
            dev_only_names(&binned),
            ["zed"].iter().map(|s| s.to_string()).collect()
        );
    }

    fn names_of(ws: &Workspace, keys: &BTreeSet<String>) -> Vec<String> {
        let mut v: Vec<String> = keys.iter().map(|k| ws.packages[k].name.clone()).collect();
        v.sort();
        v
    }

    fn ask_of(features: Option<&[&str]>) -> Ask {
        Ask {
            features: features.map(|f| f.iter().map(|s| s.to_string()).collect()),
            default: true,
            targets: None,
            dev: true,
        }
    }

    #[test]
    fn feature_closure_builds_what_the_features_turn_on() {
        let fx = Fixture::new();
        let files: Vec<(&str, Option<&str>)> = fixture::FEATURE_FILES
            .iter()
            .map(|(p, t)| (*p, Some(*t)))
            .collect();
        let rev = fx.commit(&files, &[]);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let spaces = read(&tree).unwrap();
        let ws = &spaces.good["feat"];
        let top = ws.find("top")[0].clone();
        let asks_of = |features: Option<&[&str]>| -> BTreeMap<String, Ask> {
            [(top.clone(), ask_of(features))].into_iter().collect()
        };
        let built = |features: Option<&[&str]>| -> Vec<String> {
            names_of(ws, &feature_closure(&tree, ws, &asks_of(features)).unwrap())
        };
        // Red if an optional dependency no feature turns on is built (the lock's closure), or one
        // a dependency's own features turn on is not.
        assert_eq!(built(Some(&[])), ["deep", "mid", "top"]);
        assert_eq!(built(Some(&["extra"])), ["deep", "mid", "never", "top"]);
        assert_eq!(built(None), ["deep", "mid", "never", "top"]);
        // Red if a weak feature (x?/f) turns on x.
        assert_eq!(built(Some(&["mid/v"])), ["deep", "mid", "top"]);
        assert_eq!(built(Some(&["mid/imp"])), ["deep", "imp", "mid", "top"]);
        // Red if a feature this reader does not find narrows anything: mid's w names a
        // dependency mid does not have, so mid is built with everything but its dev edges.
        assert_eq!(
            built(Some(&["mid/w"])),
            ["deep", "imp", "mid", "top", "weak"]
        );
        assert!(built(Some(&["nope"])).contains(&"never".to_string()));
        let turned_on = |features: Option<&[&str]>| -> BTreeMap<String, Option<BTreeSet<String>>> {
            feature_sets(&tree, ws, &asks_of(features))
                .unwrap()
                .into_iter()
                .map(|(k, on)| (ws.packages[&k].name.clone(), on))
                .collect()
        };
        // Red if a feature the build turns on is missed (a module it compiles would be left out
        // of its key), or a package whose features are not read is said to have none.
        let weak = turned_on(Some(&["mid/v"]));
        let top_on = weak["top"].as_ref().unwrap();
        assert!(
            top_on.contains("default") && top_on.contains("mid/v"),
            "{weak:?}"
        );
        assert!(weak["mid"].as_ref().unwrap().contains("v"), "{weak:?}");
        assert_eq!(turned_on(None)["top"], None);
        assert_eq!(turned_on(Some(&["nope"]))["top"], None);
        let of_a_workspace = |features: &[&str]| -> BTreeMap<String, Option<BTreeSet<String>>> {
            let asks = ws
                .members
                .iter()
                .map(|k| (k.clone(), ask_of(Some(features))))
                .collect();
            feature_sets(&tree, ws, &asks)
                .unwrap()
                .into_iter()
                .map(|(k, on)| (ws.packages[&k].name.clone(), on))
                .collect()
        };
        // Red if `--workspace --features weak/z` asks every member for a dependency `weak` it does
        // not have, which builds each whole and leaves it no set, or does not ask the member.
        let plain = of_a_workspace(&[]);
        let asked_one = of_a_workspace(&["weak/z"]);
        let moved: Vec<&str> = plain
            .keys()
            .filter(|n| plain[*n] != asked_one[*n])
            .map(String::as_str)
            .collect();
        assert_eq!(moved, ["mid", "weak"], "{asked_one:?}");
        assert!(asked_one["weak"].as_ref().unwrap().contains("z"));
        assert!(asked_one.values().all(Option::is_some), "{asked_one:?}");
        let model =
            feature_model(fixture::FEATURE_FILES[2].1, fixture::FEATURE_FILES[0].1).unwrap();
        let deep = model.deps.iter().find(|d| d.name == "deep").unwrap();
        assert!(deep.optional && !deep.default, "{deep:?}");
        assert!(model
            .deps
            .iter()
            .any(|d| d.name == "never" && d.kind == "dev"));
        let top_set: BTreeSet<String> = [top.clone()].into_iter().collect();
        let (paths, _, lock) = inputs(&tree, ws, &top_set, Some(&asks_of(Some(&[])))).unwrap();
        // Red if the asks are not passed on to the closure the inputs list.
        assert!(
            !paths.contains("feat/never/Cargo.toml")
                && paths.contains("feat/deep/Cargo.toml")
                && !lock.iter().any(|e| e.starts_with("never ")),
            "{paths:?} {lock:?}"
        );
        let broken = format!("{}bad = {{ path = \n", fixture::FEATURE_FILES[1].1);
        let bad_rev = fx.commit(&[("feat/top/Cargo.toml", Some(&broken))], &[]);
        let bad_tree = Corpus::commit(fx.root(), &bad_rev).unwrap();
        let bad_spaces = read(&bad_tree).unwrap();
        let bws = &bad_spaces.good["feat"];
        let got = names_of(
            bws,
            &feature_closure(&bad_tree, bws, &asks_of(Some(&[]))).unwrap(),
        );
        // Red if a manifest this reader cannot read narrows its package's build.
        assert_eq!(got, names_of(bws, &closure(bws, &top_set)));
    }

    /// Red if a module the features do not turn on, or one below it, is kept; or one they turn on,
    /// one another source loads (kept.rs), one found in two places (twice.rs), or one a source
    /// names (said.rs), is left out.
    #[test]
    fn a_source_a_features_cfg_gates_is_left_out_where_no_build_turns_it_on() {
        let fx = Fixture::new();
        let files = [
            (
                "g/src/lib.rs",
                "#[cfg(feature = \"x\")]\nmod a;\nmod b;\n#[cfg(feature = \"x\")]\nmod twice;\n\
                 #[cfg(feature = \"x\")]\nmod kept;\n#[cfg(feature = \"x\")]\nmod said;\n",
            ),
            ("g/src/a.rs", "mod inner;\n"),
            ("g/src/a/inner.rs", ""),
            (
                "g/src/b.rs",
                "#[cfg(feature = \"y\")]\nmod deep;\n#[cfg(feature = \"x\")]\nmod only;\n",
            ),
            ("g/src/b/deep.rs", ""),
            ("g/src/b/only.rs", ""),
            ("g/src/twice.rs", ""),
            ("g/src/lib/twice.rs", ""),
            ("g/src/kept.rs", ""),
            ("g/src/said.rs", ""),
            ("g/src/again.rs", "mod kept;\n"),
            (
                "g/tests/it.rs",
                "#![cfg(all(feature = \"x\", feature = \"y\"))]\n",
            ),
        ];
        let committed: Vec<(&str, Option<&str>)> =
            files.iter().map(|(p, t)| (*p, Some(*t))).collect();
        let rev = fx.commit(&committed, &[]);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let mut paths: Vec<String> = files.iter().map(|(p, _)| p.to_string()).collect();
        paths.sort();
        let set =
            |names: &[&str]| -> BTreeSet<String> { names.iter().map(|n| n.to_string()).collect() };
        let named = set(&["g/src/said.rs"]);
        let cases: [(&[&str], &[&str]); 4] = [
            (
                &[],
                &[
                    "g/src/a.rs",
                    "g/src/a/inner.rs",
                    "g/src/b/deep.rs",
                    "g/src/b/only.rs",
                    "g/tests/it.rs",
                ],
            ),
            (&["x"], &["g/src/b/deep.rs", "g/tests/it.rs"]),
            (
                &["y"],
                &[
                    "g/src/a.rs",
                    "g/src/a/inner.rs",
                    "g/src/b/only.rs",
                    "g/tests/it.rs",
                ],
            ),
            (&["x", "y"], &[]),
        ];
        let mut scans = Scans::new();
        for (features, want) in cases {
            let off = gated_off(&tree, &paths, &set(features), &named, &mut scans).unwrap();
            assert_eq!(off, set(want), "{features:?}");
        }
    }

    /// Red if a build that compiles no target linking dev-dependencies still builds them or reads
    /// its package's test-only code, or a test build stops (`Ask::dev` in [`feature_closure`],
    /// [`test_free`] and [`merge_asks`]).
    #[test]
    fn a_build_that_links_no_dev_dependency_reads_none_of_the_test_build() {
        let fx = Fixture::new();
        let rev = commit_fixture(&fx);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let spaces = read(&tree).unwrap().good;
        let ws = &spaces["crates"];
        let app = ws.find("app")[0].clone();
        let lib_ask = |targets: &[&str], dev: bool| Ask {
            features: Some(BTreeSet::new()),
            default: true,
            targets: Some(targets.iter().map(|s| s.to_string()).collect()),
            dev,
        };
        let plain = lib_ask(&["lib", "bins"], false);
        let tested = lib_ask(&["lib"], true);
        let built = |a: &Ask| -> Vec<String> {
            let asks: BTreeMap<String, Ask> = [(app.clone(), a.clone())].into_iter().collect();
            names_of(ws, &feature_closure(&tree, ws, &asks).unwrap())
        };
        let plain_built = built(&plain);
        assert!(
            !plain_built.contains(&"support".to_string())
                && plain_built.contains(&"core".to_string()),
            "{plain_built:?}"
        );
        assert!(built(&tested).contains(&"support".to_string()));
        assert!(merge_asks(&plain, &tested).dev && !merge_asks(&plain, &plain).dev);

        let unit = Fixture::new();
        let files: Vec<(&str, Option<&str>)> = vec![
            ("u/Cargo.toml", Some("[workspace]\nmembers = [\"uu\"]\n")),
            (
                "u/Cargo.lock",
                Some("version = 3\n\n[[package]]\nname = \"uu\"\nversion = \"0.1.0\"\n"),
            ),
            (
                "u/uu/Cargo.toml",
                Some("[package]\nname = \"uu\"\nversion = \"0.1.0\"\n"),
            ),
            (
                "u/uu/src/lib.rs",
                Some("pub fn f() {}\n#[cfg(test)]\nmod tests;\n"),
            ),
            ("u/uu/src/tests.rs", Some("#[test]\nfn t() {}\n")),
            ("u/uu/tests/a.rs", Some("#[test]\nfn a() {}\n")),
        ];
        let urev = unit.commit(&files, &[]);
        let utree = Corpus::commit(unit.root(), &urev).unwrap();
        let uspaces = read(&utree).unwrap().good;
        let uws = &uspaces["u"];
        let ukey = uws.find("uu")[0].clone();
        let ukeys: BTreeSet<String> = [ukey.clone()].into_iter().collect();
        let all: BTreeMap<String, Ask> = [(ukey.clone(), ask_of(Some(&[])))].into_iter().collect();
        let (upaths, _, _) = inputs(&utree, uws, &ukeys, Some(&all)).unwrap();
        let builds: IndexMap<String, BTreeSet<String>> =
            [("u".to_string(), ukeys.clone())].into_iter().collect();
        let read_with = |a: Ask| {
            let held: BTreeMap<String, BTreeMap<String, Ask>> =
                [("u".to_string(), [(ukey.clone(), a)].into_iter().collect())]
                    .into_iter()
                    .collect();
            let mut scans = Scans::new();
            test_free(&utree, &uspaces, &builds, &upaths, &held, &mut scans).unwrap()
        };
        let (plain_out, plain_views) = read_with(plain.clone());
        assert!(
            plain_out.contains("u/uu/src/tests.rs")
                && plain_out.contains("u/uu/tests/a.rs")
                && plain_views
                    .get("u/uu/src/lib.rs")
                    .is_some_and(|v| v.starts_with(TEST_FREE)),
            "{plain_out:?} {plain_views:?}"
        );
        let (test_out, test_views) = read_with(merge_asks(&plain, &tested));
        assert!(
            !test_out.contains("u/uu/src/tests.rs") && !test_views.contains_key("u/uu/src/lib.rs"),
            "{test_out:?} {test_views:?}"
        );
    }

    /// Red if a package a lane builds itself is read for targets no build of it compiles, or loses
    /// a module or a declared file a compiled target reads (`untargeted`).
    #[test]
    fn test_free_reads_a_built_package_for_the_targets_its_builds_name() {
        let fx = Fixture::new();
        let files: Vec<(&str, Option<&str>)> = vec![
            ("t/Cargo.toml", Some("[workspace]\nmembers = [\"tgt\"]\n")),
            (
                "t/Cargo.lock",
                Some("version = 3\n\n[[package]]\nname = \"tgt\"\nversion = \"0.1.0\"\n"),
            ),
            (
                "t/tgt/Cargo.toml",
                Some(concat!(
                    "[package]\nname = \"tgt\"\nversion = \"0.1.0\"\n\n",
                    "[[test]]\nname = \"it\"\npath = \"tests/it/main.rs\"\n"
                )),
            ),
            ("t/tgt/src/lib.rs", Some("pub fn f() {}\n")),
            ("t/tgt/tests/a.rs", Some("mod common;\n#[test]\nfn a() {}\n")),
            ("t/tgt/tests/common.rs", Some("pub fn c() {}\n")),
            (
                "t/tgt/tests/b.rs",
                Some("#[test]\nfn b() { wz_codegen_build::data(\"t/tgt/tests/it/files/fixture.txt\"); }\n"),
            ),
            ("t/tgt/tests/helper/mod.rs", Some("pub fn h() {}\n")),
            ("t/tgt/tests/it/main.rs", Some("mod files;\n")),
            ("t/tgt/tests/it/files/mod.rs", Some("#[test]\nfn i() {}\n")),
            ("t/tgt/tests/it/files/fixture.txt", Some("f\n")),
            ("t/tgt/tests/it/files/merged.rs", Some("#[test]\nfn m() {}\n")),
            ("t/tgt/examples/ex.rs", Some("fn main() {}\n")),
            ("t/tgt/benches/bn.rs", Some("fn main() {}\n")),
        ];
        let rev = fx.commit(&files, &[]);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let spaces = read(&tree).unwrap().good;
        let ws = &spaces["t"];
        let keys: BTreeSet<String> = ws.find("tgt").into_iter().collect();
        let key = keys.iter().next().expect("the package").clone();
        let all: BTreeMap<String, Ask> = [(key.clone(), ask_of(Some(&[])))].into_iter().collect();
        let (paths, _, _) = inputs(&tree, ws, &keys, Some(&all)).unwrap();
        let builds: IndexMap<String, BTreeSet<String>> =
            [("t".to_string(), keys.clone())].into_iter().collect();
        let own: BTreeSet<String> = paths
            .iter()
            .filter(|p| {
                p.strip_prefix("t/tgt/")
                    .and_then(|rest| rest.split('/').next())
                    .is_some_and(|top| TARGET_TABLES.iter().any(|(kind, _, _)| *kind == top))
            })
            .cloned()
            .collect();
        let left_out = |asked: &[Option<&[&str]>]| -> BTreeSet<String> {
            let mut merged: Option<Ask> = None;
            for targets in asked {
                let a = Ask {
                    features: Some(BTreeSet::new()),
                    default: true,
                    targets: targets.map(|t| t.iter().map(|s| s.to_string()).collect()),
                    dev: true,
                };
                merged = Some(match merged {
                    None => a,
                    Some(m) => merge_asks(&m, &a),
                });
            }
            let held: BTreeMap<String, BTreeMap<String, Ask>> = merged
                .map(|m| ("t".to_string(), [(key.clone(), m)].into_iter().collect()))
                .into_iter()
                .collect();
            let mut scans = Scans::new();
            test_free(&tree, &spaces, &builds, &paths, &held, &mut scans)
                .unwrap()
                .0
        };
        let less = |gone: &[&str]| -> BTreeSet<String> {
            own.iter()
                .filter(|p| !gone.contains(&p.as_str()))
                .cloned()
                .collect()
        };
        assert_eq!(
            left_out(&[Some(&["lib"])]),
            own,
            "a build of the library alone reads none of its tests, examples or benches"
        );
        assert_eq!(
            left_out(&[Some(&["lib", "test:a"])]),
            less(&[
                "t/tgt/tests/a.rs",
                "t/tgt/tests/common.rs",
                "t/tgt/tests/helper/mod.rs"
            ]),
            "a build of one test keeps its modules and drops the other targets"
        );
        let it = left_out(&[Some(&["test:it"])]);
        assert!(
            !it.contains("t/tgt/tests/it/files/mod.rs") && it.contains("t/tgt/tests/a.rs"),
            "a declared target keeps its directory, and no other target: {it:?}"
        );
        // Red if a file `wz_test_args` names is not read as the test target that compiles it.
        assert_eq!(
            left_out(&[Some(&["lib", "testfile:a"])]),
            left_out(&[Some(&["lib", "test:a"])]),
            "a test file of its own is its target"
        );
        assert_eq!(
            left_out(&[Some(&["testfile:merged"])]),
            it,
            "a file of a merged target is that target"
        );
        assert_eq!(
            left_out(&[Some(&["testfile:nope"])]),
            left_out(&[Some(&["tests"])]),
            "a file no target holds is every test"
        );
        let b = left_out(&[Some(&["test:b"])]);
        assert!(
            !b.contains("t/tgt/tests/it/files/fixture.txt") && b.contains("t/tgt/tests/it/main.rs"),
            "a file a compiled target declares is kept below another target: {b:?}"
        );
        assert_eq!(
            left_out(&[Some(&["lib", "bins", "tests", "examples"])]),
            ["t/tgt/benches/bn.rs".to_string()].into_iter().collect(),
            "cargo test's own set drops the benches alone"
        );
        assert!(
            left_out(&[]).is_empty() && left_out(&[Some(&["lib"]), None]).is_empty(),
            "a build with every target, or merged with one, reads the whole package"
        );
        assert_eq!(
            left_out(&[Some(&["test:a"]), Some(&["examples"])]),
            less(&[
                "t/tgt/tests/a.rs",
                "t/tgt/tests/common.rs",
                "t/tgt/tests/helper/mod.rs",
                "t/tgt/examples/ex.rs"
            ]),
            "two builds read the targets of both"
        );
        let (kinds, shared) = package_targets(concat!(
            "[package]\nname = \"x\"\nautotests = false\n\n[lib]\npath = \"lib.rs\"\n\n",
            "[[bench]]\nname = \"speed\"\npath = \"perf/speed.rs\"\n"
        ));
        assert_eq!(kinds["tests"], (false, BTreeMap::new()));
        assert_eq!(
            kinds["benches"],
            (
                true,
                [("speed".to_string(), Some("perf/speed.rs".to_string()))]
                    .into_iter()
                    .collect()
            )
        );
        assert_eq!(shared, vec!["lib.rs".to_string()]);
    }

    #[test]
    fn named_reach_follows_what_a_closure_names_outside_itself() {
        let fx = Fixture::new();
        let files: Vec<(&str, Option<&str>)> = vec![
            ("w/Cargo.toml", Some("[workspace]\nmembers = [\"gen\", \"dep\", \"lone\"]\n")),
            ("w/lone/Cargo.toml", Some("[package]\nname = \"lone\"\nversion = \"0.1.0\"\n")),
            ("w/lone/src/lib.rs", Some("pub fn l() {}\n")),
            (
                "w/gen/Cargo.toml",
                Some("[package]\nname = \"gen\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n"),
            ),
            (
                "w/gen/src/lib.rs",
                Some(concat!(
                    "include!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/../../out/gen/\", \"table.rs\"));\n",
                    "const S: &str = include_str!(\"../../../share/data.txt\");\n",
                    "fn d(x: X) { wz_codegen_build::data(\"share/declared.txt\"); ",
                    "x.data(\"share/method.txt\"); }\n",
                    "fn s() { wz_codegen_build::data(\"tool/run.py\"); }\n"
                )),
            ),
            (
                "tool/run.py",
                Some(concat!(
                    "import json, one as o\nfrom two import f\nfrom . import five\n",
                    "def g():\n    import three.sub\n# import four\n"
                )),
            ),
            ("tool/one.py", Some("import deep\n")),
            ("tool/two.py", Some("")),
            ("tool/three.py", Some("")),
            ("tool/four.py", Some("")),
            ("tool/five.py", Some("")),
            ("tool/deep.py", Some("")),
            ("other/one.py", Some("")),
            (
                "w/dep/Cargo.toml",
                Some("[package]\nname = \"dep\"\nversion = \"0.1.0\"\nbuild = \"../../build/dep.rs\"\n"),
            ),
            (
                "w/dep/src/lib.rs",
                Some(concat!(
                    "pub fn f() {}\nconst V: &str = include_str!(\"../../../vendor/sub/v.txt\");\n",
                    "#[cfg(test)]\nmod t {\n    const T: &str = include_str!(\"../../../share/test-only.txt\");\n",
                    "    fn d() { data_dir(\"share/dep-tests\"); }\n}\n"
                )),
            ),
            (
                "w/Cargo.lock",
                Some(concat!(
                    "version = 3\n\n[[package]]\nname = \"dep\"\nversion = \"0.1.0\"\n\n",
                    "[[package]]\nname = \"lone\"\nversion = \"0.1.0\"\n\n",
                    "[[package]]\nname = \"gen\"\nversion = \"0.1.0\"\ndependencies = [\n \"dep\",\n]\n"
                )),
            ),
            ("out/gen/table.rs", Some("include!(\"more.rs\");\n")),
            ("out/gen/more.rs", Some("pub const M: u8 = 1;\n")),
            ("out/other/x.rs", Some("pub const X: u8 = 2;\n")),
            ("build/dep.rs", Some("fn main() {}\n")),
            ("share/data.txt", Some("d\n")),
            ("share/test-only.txt", Some("t\n")),
            ("share/declared.txt", Some("r\n")),
            ("share/method.txt", Some("m\n")),
            ("share/dep-tests/one.txt", Some("1\n")),
        ];
        let sub = "2".repeat(40);
        let rev = fx.commit(&files, &[("vendor/sub", Some(sub.as_str()))]);
        let tree = Corpus::commit(fx.root(), &rev).unwrap();
        let spaces = read(&tree).unwrap().good;
        let ws = &spaces["w"];
        let gen: BTreeSet<String> = ws.find("gen").into_iter().collect();
        let dep: BTreeSet<String> = ws.find("dep").into_iter().collect();
        let asks = |keys: &BTreeSet<String>| -> BTreeMap<String, Ask> {
            keys.iter()
                .map(|k| (k.clone(), ask_of(Some(&[]))))
                .collect()
        };
        let (paths, _, _) = inputs(&tree, ws, &gen, Some(&asks(&gen))).unwrap();
        let builds: IndexMap<String, BTreeSet<String>> =
            [("w".to_string(), gen.clone())].into_iter().collect();
        let mut scans = Scans::new();
        let mut cache = PlaceCache::new();
        let (dropped, views) = test_free(
            &tree,
            &spaces,
            &builds,
            &paths,
            &BTreeMap::new(),
            &mut scans,
        )
        .unwrap();
        let kept: BTreeSet<String> = paths.difference(&dropped).cloned().collect();
        let (files, links) =
            named_reach(&tree, &spaces, &kept, &views, &mut scans, &mut cache).unwrap();
        // Red if a closure's string literals are not followed out of its packages (the generated
        // sources an `include!` names), or a file such a file names is not followed in turn.
        for p in ["out/gen/table.rs", "out/gen/more.rs", "share/data.txt"] {
            assert!(files.contains(p), "{p} {files:?}");
        }
        // Red if a dependency's manifest strings are not read: its build script lies outside it.
        assert!(files.contains("build/dep.rs"), "{files:?}");
        // Red if a dependency's test-only literal is followed, or a file nothing names is reached.
        assert!(
            !files.contains("share/test-only.txt") && !files.contains("out/other/x.rs"),
            "{files:?}"
        );
        // Red if a declared run-time read is resolved from the source and not the tree's root, or a
        // method of the same name is read as a declaration.
        assert!(
            files.contains("share/declared.txt") && !files.contains("share/method.txt"),
            "{files:?}"
        );
        // Red if a declared script's imports are not followed (a module it runs could change and the
        // test stay judged), or a module it does not import, or one of another directory, is read.
        let scripts: Vec<&str> = files
            .iter()
            .map(String::as_str)
            .filter(|p| p.ends_with(".py"))
            .collect();
        assert_eq!(
            scripts,
            [
                "tool/deep.py",
                "tool/one.py",
                "tool/run.py",
                "tool/three.py",
                "tool/two.py"
            ]
        );
        // Red if a dependency's test-only declaration is followed when its tests are not built.
        assert!(!files.contains("share/dep-tests/one.txt"), "{files:?}");
        // Red if a manifest's member or path dependency is read as a file the build reads.
        assert!(!files.iter().any(|p| p.starts_with("w/lone/")), "{files:?}");
        // Red if a place inside a submodule is dropped for not being in the tree's table.
        let want: IndexMap<String, String> = [("vendor/sub".to_string(), sub.clone())]
            .into_iter()
            .collect();
        assert_eq!(links, want);
        // Red if what the closure holds itself is reported again.
        assert!(files.is_disjoint(&kept), "{files:?}");
        let (dep_paths, _, _) = inputs(&tree, ws, &dep, Some(&asks(&dep))).unwrap();
        let (dep_files, _) = named_reach(
            &tree,
            &spaces,
            &dep_paths,
            &BTreeMap::new(),
            &mut scans,
            &mut cache,
        )
        .unwrap();
        // Red if a package whose own tests are built is read narrowed: its test-only literal counts.
        assert!(dep_files.contains("share/test-only.txt"), "{dep_files:?}");
        assert!(
            dep_files.contains("share/dep-tests/one.txt"),
            "{dep_files:?}"
        );
    }

    fn s(v: &str) -> Toml {
        Toml::Str(v.to_string())
    }

    #[test]
    fn read_toml_reads_the_manifest_shapes_and_refuses_the_rest() {
        let doc = Toml::Table(
            read_toml(
                "a = \"x\"\nb.c = [\n  \"1\", # c\n  \"2\",\n]\n[t]\nd = { e = true, f = ['g'] }\n",
            )
            .unwrap(),
        );
        assert_eq!(doc.get("a"), Some(&s("x")));
        assert_eq!(
            doc.get("b").and_then(|b| b.get("c")),
            Some(&Toml::Arr(vec![s("1"), s("2")]))
        );
        let d = doc.get("t").and_then(|t| t.get("d")).unwrap();
        assert_eq!(d.get("e"), Some(&Toml::Bool(true)));
        assert_eq!(d.get("f"), Some(&Toml::Arr(vec![s("g")])));
        let bins = Toml::Table(read_toml("[[bin]]\nname = 'a'\n[[bin]]\nname = 'b'\n").unwrap());
        let Some(Toml::Arr(items)) = bins.get("bin") else {
            panic!("{bins:?}");
        };
        let names: Vec<Option<&Toml>> = items.iter().map(|t| t.get("name")).collect();
        assert_eq!(names, vec![Some(&s("a")), Some(&s("b"))]);
        let multi = Toml::Table(read_toml("s = \"\"\"\nl1\nl2\"\"\"\nn = 1979-05-27\n").unwrap());
        assert_eq!(multi.get("s"), Some(&s("l1\nl2")));
        assert_eq!(multi.get("n"), Some(&s("1979-05-27")));
        for text in [
            "a = { b = 1\n",
            "a = \"x\n",
            "a = 1 2\n",
            "a = \"\\q\"\n",
            "a = 1\na = 2\n",
        ] {
            assert!(read_toml(text).is_err(), "{text:?}");
        }
    }
}

/// The fixture of the Python module's selftest.
#[cfg(test)]
pub mod fixture {
    /// The workspace whose packages are reached through features (`feature_closure`).
    pub const FEATURE_FILES: &[(&str, &str)] = &[
        (
            "feat/Cargo.toml",
            "[workspace]\nmembers = [\"top\", \"mid\", \"deep\", \"never\", \"weak\", \"imp\"]\n\n[workspace.dependencies]\ndeep = { path = \"deep\", default-features = false }\n",
        ),
        (
            "feat/top/Cargo.toml",
            "[package]\nname = \"top\"\nversion = \"0.1.0\"\ndescription = \"\"\"\nA top.\n\"\"\"\n\n[dependencies]\nmid = { path = \"../mid\", features = [\"x\"] }\nopt = { path = '../never', optional = true, package = \"never\" }\n\n[features]\ndefault = []\nextra = [\"dep:opt\"]\n",
        ),
        (
            "feat/mid/Cargo.toml",
            "[package]\nname = \"mid\"\nversion = \"0.1.0\"\n\n[dependencies]\ndeep = { workspace = true, optional = true }\nweak = { path = \"../weak\", optional = true }\nimp = { path = \"../imp\", optional = true }\n\n[dev-dependencies.never]\npath = \"../never\"\n\n[features]\nx = [\"dep:deep\", \"deep/d\"]\nw = [\"weak?/z\", \"dep:weak2\"]\nv = [\"weak?/z\"]\n",
        ),
        (
            "feat/deep/Cargo.toml",
            "[package]\nname = \"deep\"\nversion = \"0.1.0\"\n\n[features]\nd = []\n",
        ),
        (
            "feat/never/Cargo.toml",
            "[package]\nname = \"never\"\nversion = \"0.1.0\"\n",
        ),
        (
            "feat/weak/Cargo.toml",
            "[package]\nname = \"weak\"\nversion = \"0.1.0\"\n\n[features]\nz = []\n",
        ),
        (
            "feat/imp/Cargo.toml",
            "[package]\nname = \"imp\"\nversion = \"0.1.0\"\n",
        ),
        (
            "feat/Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"deep\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"imp\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"mid\"\nversion = \"0.1.0\"\ndependencies = [\n \"deep\",\n \"imp\",\n \"never\",\n \"weak\",\n]\n\n[[package]]\nname = \"never\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"top\"\nversion = \"0.1.0\"\ndependencies = [\n \"mid\",\n \"never\",\n]\n\n[[package]]\nname = \"weak\"\nversion = \"0.1.0\"\n",
        ),
    ];

    pub const FILES: &[(&str, &str)] = &[
        ("crates/Cargo.toml", "[workspace]\nresolver = \"2\"\nmembers = [\n    # the members\n    \"app\", \"core\",\n    \"leaf\",\n    \"support\",\n]\n"),
        (
            "crates/app/Cargo.toml",
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ncore = { path = \"../core\" }\n\n[dev-dependencies]\nsupport = { path = \"../support\" }\n",
        ),
        ("crates/app/src/main.rs", "fn main() {}\n"),
        (
            "crates/core/Cargo.toml",
            "[package]\nname = \"core\"\nversion = \"0.1.0\"\n\n[dependencies]\nregdep = \"1\"\nsubcrate = { path = \"../../vendor/sub/subcrate\" }\n\n[target.'cfg(unix)'.dev-dependencies]\nleaf = { path = \"../leaf\" }\n",
        ),
        ("crates/core/src/lib.rs", "pub fn f() {}\n"),
        ("crates/leaf/Cargo.toml", "[package]\nname = \"leaf\"\nversion = \"0.1.0\"\n\n[dependencies]\nother = \"2\"\n"),
        ("crates/leaf/src/lib.rs", "pub fn g() {}\n"),
        ("crates/support/Cargo.toml", "[package]\nname = \"support\"\nversion = \"0.1.0\"\n"),
        ("crates/support/src/lib.rs", "pub fn h() {}\n"),
        ("crates/Cargo.lock", concat!(
            "version = 3\n\n",
            "[[package]]\nname = \"app\"\nversion = \"0.1.0\"\ndependencies = [\n \"core\",\n \"support\",\n]\n\n",
            "[[package]]\nname = \"core\"\nversion = \"0.1.0\"\ndependencies = [\n \"leaf\",\n \"regdep\",\n \"subcrate\",\n]\n\n",
            "[[package]]\nname = \"leaf\"\nversion = \"0.1.0\"\ndependencies = [\n \"other\",\n]\n\n",
            "[[package]]\nname = \"other\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aa\"\n\n",
            "[[package]]\nname = \"regdep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"bb\"\n\n",
            "[[package]]\nname = \"subcrate\"\nversion = \"0.1.0\"\n\n",
            "[[package]]\nname = \"support\"\nversion = \"0.1.0\"\n",
        )),
        ("tool/Cargo.toml", "[package]\nname = \"tool\"\nversion = \"0.1.0\"\n\n[dependencies]\ncore = { path = \"../crates/core\" }\n"),
        ("tool/src/main.rs", "fn main() {}\n"),
        ("tool/Cargo.lock", concat!(
            "version = 3\n\n",
            "[[package]]\nname = \"core\"\nversion = \"0.1.0\"\ndependencies = [\n \"leaf\",\n \"regdep\",\n \"subcrate\",\n]\n\n",
            "[[package]]\nname = \"leaf\"\nversion = \"0.1.0\"\ndependencies = [\n \"other\",\n]\n\n",
            "[[package]]\nname = \"other\"\nversion = \"2.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aa\"\n\n",
            "[[package]]\nname = \"regdep\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"bb\"\n\n",
            "[[package]]\nname = \"subcrate\"\nversion = \"0.1.0\"\n\n",
            "[[package]]\nname = \"tool\"\nversion = \"0.1.0\"\ndependencies = [\n \"core\",\n]\n",
        )),
        ("rust-toolchain.toml", "[toolchain]\nchannel = \"1.0.0\"\n"),
        (".cargo/config.toml", "[build]\n"),
        ("README.md", "fixture\n"),
    ];
    pub const LINKS: &[(&str, &str)] =
        &[("vendor/sub", "1111111111111111111111111111111111111111")];
}
