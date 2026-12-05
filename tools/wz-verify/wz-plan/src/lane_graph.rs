// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The cargo package graph of a tree, read from its manifests and lock files
//! (`scripts/lib/lane_graph.py`): RFC 0001 4.3's closure, 5.3's reverse closure, and what a call
//! that builds a closure or reads the graph reads.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::OnceLock;

use indexmap::IndexMap;

use crate::error::Error;
use crate::rust_items::{rust_scan, string_end, RustScan};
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
    let lock = parse_lock(&tree.text(&lock_path)?.unwrap_or_default(), &lock_path)?;
    let nested: Vec<&String> = manifests
        .keys()
        .filter(|d| {
            d.as_str() != root
                && under(d, root)
                && tree.entries().contains_key(&format!("{d}/Cargo.lock"))
        })
        .collect();
    let inside = |d: &str| under(d, root) && !nested.iter().any(|n| under(d, n));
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

/// What every cargo call of the workspace reads besides packages.
pub fn workspace_files(tree: &Corpus, ws: &Workspace) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = ws
        .manifests
        .iter()
        .filter(|p| tree.entries().contains_key(*p))
        .cloned()
        .collect();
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

/// What the closure of `keys` reads: (tracked paths, {gitlink: commit}, lock entries).
pub fn inputs(
    tree: &Corpus,
    ws: &Workspace,
    keys: &BTreeSet<String>,
) -> (BTreeSet<String>, IndexMap<String, String>, Vec<String>) {
    let mut paths = workspace_files(tree, ws);
    let mut links = IndexMap::new();
    let mut lock_entries = vec![];
    let all_links = tree.gitlinks();
    for k in closure(ws, keys) {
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
    (paths, links, lock_entries)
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
        if narrowed {
            for name in &scan.mods {
                out.extend(mod_places(path, name, None));
            }
        }
    } else if narrowed && py::basename(path) == "Cargo.toml" {
        for s in manifest_strings(tree.text(path)?.unwrap_or_default()) {
            string_places(path, &owner, s, out);
        }
    }
    Ok(())
}

/// Of `paths`, the closure of `builds` (`{workspace root: root keys}`), what a lane reads of a
/// package it builds only as a dependency: no file below the package's `tests`, `benches` and
/// `examples`, no source of a module a test-only `mod` declares, and each other source without
/// its test-only items (`rust_items`). A file a kept file may name (a string literal, a `mod`)
/// stays, and a package that is a root in any workspace, or outside the closure and below one of
/// it, is read whole. (the paths left out, {path: what it is listed with}).
pub fn test_free(
    tree: &Corpus,
    spaces: &IndexMap<String, Workspace>,
    builds: &IndexMap<String, BTreeSet<String>>,
    paths: &BTreeSet<String>,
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
        for k in closure(ws, keys) {
            let l = if keys.contains(&k) { 2 } else { 1 };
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

/// The (workspace, key) pairs a package spec names.
pub fn resolve(spaces: &IndexMap<String, Workspace>, spec: &str) -> Vec<(String, String)> {
    let (ws_name, name) = match spec.split_once(':') {
        Some((w, n)) => (Some(w), n),
        None => (None, spec),
    };
    if let Some(ws_name) = ws_name {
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
        let (paths, links, lock) = inputs(&tree, ws, &app);
        assert!(
            paths.contains("crates/core/src/lib.rs") && paths.contains("crates/support/src/lib.rs")
        );
        assert!(!paths.contains("crates/leaf/src/lib.rs") && !paths.contains("README.md"));
        for p in [
            "crates/Cargo.toml",
            "crates/leaf/Cargo.toml",
            "rust-toolchain.toml",
            ".cargo/config.toml",
        ] {
            assert!(paths.contains(p), "{p}");
        }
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
}

/// The fixture of the Python module's selftest.
#[cfg(test)]
pub mod fixture {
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
