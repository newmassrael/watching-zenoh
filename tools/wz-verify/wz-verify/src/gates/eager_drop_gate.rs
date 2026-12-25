// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `eager-drop`: a value whose drop gives something back is never built where it may be thrown
//! away unkept.
//!
//! The gate a presubmit lane runs as `scripts/wz-verify.sh eager_drop_gate`. It has no script:
//! the rule is this file's.
//!
//! # The rule
//!
//! A combinator that takes its argument by value builds it whether or not it keeps it:
//! `cond.then_some(x)`, `a.or(x)`, `a.xor(x)`, `a.and(x)`, `a.unwrap_or(x)`, `a.ok_or(x)`,
//! `a.map_or(x, f)` and `a.get_or_insert(x)` ([`EAGER`]). Where `x` is a holder (a value whose
//! drop gives back a count, a place, a claim or a descriptor), the path that does not keep it drops
//! a holder of something never taken: a count given back that no one counted, a place freed under
//! its holder, a descriptor of -1 closed. A call is a finding when its argument (outside any
//! closure in it, which runs only when asked) builds a value of a type the workspace gives a drop
//! of its own:
//!
//! 1. a struct literal or a tuple struct's constructor of that type, or of a variant of that enum,
//!    `Self` read as the type of the `impl` around it;
//! 2. `T::f(..)` where an `impl` of `T` gives `f` a return type that names `T` or `Self`;
//! 3. any `unsafe` block, whatever it builds: an unsafe constructor takes over what it is
//!    handed, and the type it makes is not read here.
//!
//! A type has a drop of its own when the workspace has an `impl Drop` of it (of any of its `cfg`
//! forms). A newtype over a holder has none of its own and is no finding: what it is built of is
//! either built in the same argument, where the holder's own construction is the finding, or was
//! taken before the call, and its drop gives back only what was taken. A type is found by its name
//! as the language finds it, from where it is written: an item of the file in a scope around the
//! call, a `use` (an alias, a glob, a re-export followed), a path from
//! `crate`, `self`, `super` or a workspace library. Two types of one name in two modules are
//! two types: a name is never matched alone.
//!
//! The fix builds the value only where it is kept: `if cond { Some(x) } else { None }`, or the
//! lazy combinator (`then`, `or_else`, `unwrap_or_else`, `ok_or_else`, `map_or_else`,
//! `get_or_insert_with`). No list holds a site: the tree holds none.
//!
//! # What it does not read
//!
//! The grammar has no types. A value built by a method call, by a function whose return type is
//! inferred or reached through a trait, by a type alias, or inside a macro's tokens is not seen; a
//! type of a crate outside the workspace (`std`'s `File`, `Box`) is not a holder here, since
//! building and dropping one wastes but gives back nothing it did not take. Where a site of that
//! kind is found to have done what this gate refuses, the rule moves to a `dylint` lint (a driver
//! that asks the type checker whether the argument's type needs a drop), which reads them all; until then the gate is the grammar's.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use syn::visit::{self, Visit};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates", "deploy", "examples"],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`): its fixtures only.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The directories whose Rust sources and manifests it reads.
pub const SOURCES: &[&str] = READS.paths;

/// The combinators that take a value by value and may drop it unkept, each with the place of that
/// argument among the call's arguments.
pub const EAGER: [(&str, usize); 8] = [
    ("then_some", 0),
    ("or", 0),
    ("xor", 0),
    ("and", 0),
    ("unwrap_or", 0),
    ("ok_or", 0),
    ("map_or", 0),
    ("get_or_insert", 0),
];

/// The least of each count a check of this tree finds, about nine tenths of what it found when
/// written (3,337 files, 4,459 calls, 837 holders): under one, the gate reads less than it was
/// built to read.
const MIN_FILES: usize = 3000;
const MIN_CALLS: usize = 4000;
const MIN_HOLDERS: usize = 750;

/// A segment of the scope a node lies in: an inline module, or the body of a function.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Seg {
    Mod(String),
    Fn(String),
}

/// Where a name is written: the file, and the scope in it.
#[derive(Clone, Copy)]
struct Site<'s> {
    unit: usize,
    scope: &'s [Seg],
}

/// A source file: its path, the crate its module tree belongs to (`Crates`) and its module in that
/// tree.
struct Unit {
    path: String,
    group: String,
    module: Vec<String>,
}

enum Parsed {
    File(syn::File),
    /// A file of statements, as one an `include!` takes holds.
    Block(syn::Block),
}

/// What one file gives, read by itself: what it declares, and each eager call with what its argument
/// names. A type is known to be a holder only once every file is read.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Items {
    defs: Vec<Def>,
    impls: Vec<Impl>,
    uses: Vec<Use>,
    calls: usize,
    eager: Vec<Eager>,
}

/// An eager call whose argument may build a holder.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Eager {
    scope: Vec<Seg>,
    /// The scope of the `impl` around it and the type that names.
    own: Option<(Vec<Seg>, Vec<String>)>,
    line: usize,
    method: String,
    /// Each path a value of the argument is written by, and whether it is called.
    names: BTreeSet<(Vec<String>, bool)>,
    /// Whether an unsafe block is in it.
    raw: bool,
}

/// A type the sources declare.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Def {
    /// The file it is in, which no file knows of itself.
    #[serde(skip)]
    unit: usize,
    scope: Vec<Seg>,
    name: String,
    line: usize,
    variants: BTreeSet<String>,
}

/// What an `impl` block says, of a type it names.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Impl {
    #[serde(skip)]
    unit: usize,
    scope: Vec<Seg>,
    self_ty: Vec<String>,
    drop: bool,
    /// Each function's name and the paths its return type owns.
    fns: Vec<(String, Vec<Vec<String>>)>,
}

/// A `use` of a file: the name it binds (None for a glob) and the path.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Use {
    #[serde(skip)]
    unit: usize,
    scope: Vec<Seg>,
    alias: Option<String>,
    path: Vec<String>,
}

/// One finding.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub method: String,
    /// The holder built, with where its type is declared, or None for an unsafe block.
    pub builds: Option<(String, String, usize)>,
}

impl Finding {
    fn text(&self) -> String {
        match &self.builds {
            Some((name, at, line)) => format!(
                "{}:{}: `.{}(..)` builds `{}` ({}:{}), whose drop runs where the value is not kept",
                self.path, self.line, self.method, name, at, line
            ),
            None => format!(
                "{}:{}: `.{}(..)` runs an unsafe block whose value may not be kept",
                self.path, self.line, self.method
            ),
        }
    }
}

/// What a scan reads and finds.
#[derive(Debug, Default)]
pub struct Scan {
    pub files: usize,
    pub calls: usize,
    pub holders: usize,
    pub unread: Vec<String>,
    pub findings: Vec<Finding>,
}

/// The crates of the sources: a manifest's directory and the name its library is used by.
pub struct Crates {
    dirs: Vec<(String, Option<String>)>,
}

impl Crates {
    /// From each manifest's directory and its text.
    pub fn of(manifests: &[(String, String)]) -> Crates {
        let mut dirs = Vec::new();
        for (dir, text) in manifests {
            let Ok(table) = text.parse::<toml::Table>() else {
                continue;
            };
            let Some(package) = table.get("package").and_then(toml::Value::as_table) else {
                continue;
            };
            let name = package.get("name").and_then(toml::Value::as_str);
            let lib = table
                .get("lib")
                .and_then(|lib| lib.get("name"))
                .and_then(toml::Value::as_str)
                .or(name)
                .map(|name| name.replace('-', "_"));
            dirs.push((dir.clone(), lib));
        }
        // The deepest directory first, so a file is its nearest manifest's.
        dirs.sort_by_key(|(dir, _)| std::cmp::Reverse(dir.len()));
        Crates { dirs }
    }

    /// The crate a source file's module tree belongs to, and its module in it. The programs beside
    /// a crate's library (`src/bin`, each test, example and bench) share one tree per directory:
    /// each program's root is read as that tree's top, the modules of a program's own directory
    /// under it, and a directory of no program (a module the programs share) as a module of the
    /// tree.
    fn place(&self, path: &str, all: &BTreeSet<String>) -> (String, Vec<String>) {
        let dir = self
            .dirs
            .iter()
            .map(|(dir, _)| dir.as_str())
            .find(|dir| path.starts_with(&format!("{dir}/")));
        let Some(dir) = dir else {
            let parent = path.rsplit_once('/').map_or("", |(parent, _)| parent);
            return (parent.to_string(), Vec::new());
        };
        let rest = &path[dir.len() + 1..];
        let Some((top, inner)) = rest.split_once('/') else {
            return (format!("{dir}/{rest}"), Vec::new());
        };
        if !["src", "tests", "examples", "benches"].contains(&top) {
            return (format!("{dir}/{top}"), Vec::new());
        }
        let group = format!("{dir}/{top}");
        let (programs, inner) = match (top, inner.strip_prefix("bin/")) {
            ("src", Some(bin)) => (format!("{group}/bin"), bin),
            ("src", None) => {
                let module = module_of(inner);
                let root = module.len() == 1 && (module[0] == "lib" || module[0] == "main");
                return (group, if root { Vec::new() } else { module });
            }
            _ => (group.clone(), inner),
        };
        let module = module_of(inner);
        let own = module
            .first()
            .is_some_and(|first| all.contains(&format!("{programs}/{first}/main.rs")));
        let root = module.len() == 1 && !inner.ends_with("/mod.rs");
        let module = if root || (own && module.len() == 2 && module[1] == "main") {
            Vec::new()
        } else if own {
            module[1..].to_vec()
        } else {
            module
        };
        (group, module)
    }

    /// The crate a library name of the workspace names.
    fn library(&self, name: &str) -> Option<String> {
        self.dirs
            .iter()
            .find(|(_, lib)| lib.as_deref() == Some(name))
            .map(|(dir, _)| format!("{dir}/src"))
    }
}

/// The module a path under a module tree's directory declares: its directories and its file's
/// stem, a `mod.rs` its directory's.
fn module_of(inner: &str) -> Vec<String> {
    let mut module: Vec<String> = inner
        .split('/')
        .map(|part| part.strip_suffix(".rs").unwrap_or(part).to_string())
        .collect();
    if module.last().is_some_and(|last| last == "mod") {
        module.pop();
    }
    module
}

/// The index of every unit's items, and the resolver of names over it.
struct Index {
    units: Vec<Unit>,
    crates: Crates,
    defs: Vec<Def>,
    impls: Vec<Impl>,
    uses: Vec<Use>,
    /// Each module of each tree, with its units.
    modules: HashMap<(String, Vec<String>), Vec<usize>>,
    /// Each unit's defs and uses, by their unit.
    defs_of: HashMap<usize, Vec<usize>>,
    uses_of: HashMap<usize, Vec<usize>>,
    /// Whether each def asked has a drop of its own.
    needs: std::cell::RefCell<HashMap<usize, bool>>,
}

/// The identifiers of a path, without its generic arguments; a leading `::` is dropped.
fn idents(path: &syn::Path) -> Vec<String> {
    path.segments.iter().map(|s| s.ident.to_string()).collect()
}

/// The path a `use` tree binds, each with its alias (None for a glob).
fn use_paths(
    tree: &syn::UseTree,
    prefix: &mut Vec<String>,
    out: &mut Vec<(Option<String>, Vec<String>)>,
) {
    match tree {
        syn::UseTree::Path(p) => {
            prefix.push(p.ident.to_string());
            use_paths(&p.tree, prefix, out);
            prefix.pop();
        }
        syn::UseTree::Name(n) => {
            let name = n.ident.to_string();
            if name == "self" {
                if let Some(last) = prefix.last() {
                    out.push((Some(last.clone()), prefix.clone()));
                }
            } else {
                let mut path = prefix.clone();
                path.push(name.clone());
                out.push((Some(name), path));
            }
        }
        syn::UseTree::Rename(r) => {
            let mut path = prefix.clone();
            let name = r.ident.to_string();
            if name != "self" {
                path.push(name);
            }
            out.push((Some(r.rename.to_string()), path));
        }
        syn::UseTree::Glob(_) => out.push((None, prefix.clone())),
        syn::UseTree::Group(g) => {
            for tree in &g.items {
                use_paths(tree, prefix, out);
            }
        }
    }
}

/// The path of a type that names one: `T`, `a::T<U>`, `&T` read as `T`.
fn type_path(ty: &syn::Type) -> Option<&syn::Path> {
    match ty {
        syn::Type::Path(p) if p.qself.is_none() => Some(&p.path),
        syn::Type::Reference(r) => type_path(&r.elem),
        syn::Type::Paren(p) => type_path(&p.elem),
        syn::Type::Group(g) => type_path(&g.elem),
        _ => None,
    }
}

/// Every path a type names, its generic arguments' too; a reference's or a pointer's target is
/// not owned, so it names none.
fn owned_paths(ty: &syn::Type, out: &mut Vec<Vec<String>>) {
    struct Paths<'o>(&'o mut Vec<Vec<String>>);
    impl<'ast> Visit<'ast> for Paths<'_> {
        fn visit_type_path(&mut self, node: &'ast syn::TypePath) {
            if node.qself.is_none() {
                self.0.push(idents(&node.path));
            }
            visit::visit_type_path(self, node);
        }
        fn visit_type_reference(&mut self, _: &'ast syn::TypeReference) {}
        fn visit_type_ptr(&mut self, _: &'ast syn::TypePtr) {}
        fn visit_type_bare_fn(&mut self, _: &'ast syn::TypeBareFn) {}
    }
    Paths(out).visit_type(ty);
}

/// The walk of one file.
struct Walk {
    scope: Vec<Seg>,
    /// The `impl` blocks around the node: their scope and the type they name.
    own: Vec<(Vec<Seg>, Vec<String>)>,
    /// Whether the text writes an eager call at all.
    asks: bool,
    items: Items,
}

impl Walk {
    fn def(&mut self, ident: &syn::Ident, variants: BTreeSet<String>) {
        self.items.defs.push(Def {
            unit: 0,
            scope: self.scope.clone(),
            name: ident.to_string(),
            line: ident.span().start().line,
            variants,
        });
    }
}

impl<'ast> Visit<'ast> for Walk {
    fn visit_item_mod(&mut self, node: &'ast syn::ItemMod) {
        self.scope.push(Seg::Mod(node.ident.to_string()));
        visit::visit_item_mod(self, node);
        self.scope.pop();
    }

    fn visit_item_fn(&mut self, node: &'ast syn::ItemFn) {
        self.scope.push(Seg::Fn(node.sig.ident.to_string()));
        visit::visit_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_impl_item_fn(&mut self, node: &'ast syn::ImplItemFn) {
        self.scope.push(Seg::Fn(node.sig.ident.to_string()));
        visit::visit_impl_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_trait_item_fn(&mut self, node: &'ast syn::TraitItemFn) {
        self.scope.push(Seg::Fn(node.sig.ident.to_string()));
        visit::visit_trait_item_fn(self, node);
        self.scope.pop();
    }

    fn visit_item_struct(&mut self, node: &'ast syn::ItemStruct) {
        self.def(&node.ident, BTreeSet::new());
        visit::visit_item_struct(self, node);
    }

    fn visit_item_enum(&mut self, node: &'ast syn::ItemEnum) {
        let variants = node.variants.iter().map(|v| v.ident.to_string()).collect();
        self.def(&node.ident, variants);
        visit::visit_item_enum(self, node);
    }

    fn visit_item_union(&mut self, node: &'ast syn::ItemUnion) {
        self.def(&node.ident, BTreeSet::new());
        visit::visit_item_union(self, node);
    }

    fn visit_item_impl(&mut self, node: &'ast syn::ItemImpl) {
        let named = type_path(&node.self_ty).map(idents);
        if let Some(self_ty) = &named {
            let drop = node.trait_.as_ref().is_some_and(|(bang, trait_, _)| {
                bang.is_none() && trait_.segments.last().is_some_and(|s| s.ident == "Drop")
            });
            let fns = node
                .items
                .iter()
                .filter_map(|item| match item {
                    syn::ImplItem::Fn(f) => {
                        let mut paths = Vec::new();
                        if let syn::ReturnType::Type(_, ty) = &f.sig.output {
                            owned_paths(ty, &mut paths);
                        }
                        Some((f.sig.ident.to_string(), paths))
                    }
                    _ => None,
                })
                .collect();
            self.items.impls.push(Impl {
                unit: 0,
                scope: self.scope.clone(),
                self_ty: self_ty.clone(),
                drop,
                fns,
            });
            self.own.push((self.scope.clone(), self_ty.clone()));
        }
        visit::visit_item_impl(self, node);
        if named.is_some() {
            self.own.pop();
        }
    }

    fn visit_item_use(&mut self, node: &'ast syn::ItemUse) {
        let mut found = Vec::new();
        use_paths(&node.tree, &mut Vec::new(), &mut found);
        for (alias, path) in found {
            self.items.uses.push(Use {
                unit: 0,
                scope: self.scope.clone(),
                alias,
                path,
            });
        }
    }

    fn visit_expr_method_call(&mut self, node: &'ast syn::ExprMethodCall) {
        let method = node.method.to_string();
        let arg = EAGER
            .iter()
            .find(|(name, _)| self.asks && *name == method)
            .and_then(|(_, at)| node.args.iter().nth(*at));
        if let Some(arg) = arg {
            self.items.calls += 1;
            let mut builds = Builds::default();
            builds.visit_expr(arg);
            if builds.raw || !builds.names.is_empty() {
                self.items.eager.push(Eager {
                    scope: self.scope.clone(),
                    own: self.own.last().cloned(),
                    line: node.method.span().start().line,
                    method,
                    names: builds.names,
                    raw: builds.raw,
                });
            }
        }
        visit::visit_expr_method_call(self, node);
    }
}

/// Whether the items of scope `outer` are seen from scope `inner`.
fn sees(outer: &[Seg], inner: &[Seg]) -> bool {
    inner.starts_with(outer)
}

/// The inline modules of a scope, without the function bodies it passes.
fn mods(scope: &[Seg]) -> Vec<String> {
    scope
        .iter()
        .filter_map(|seg| match seg {
            Seg::Mod(name) => Some(name.clone()),
            Seg::Fn(_) => None,
        })
        .collect()
}

/// How far a name is followed through aliases and re-exports.
const DEPTH: usize = 8;

impl Index {
    fn new(
        units: Vec<Unit>,
        crates: Crates,
        defs: Vec<Def>,
        impls: Vec<Impl>,
        uses: Vec<Use>,
    ) -> Index {
        let mut modules: HashMap<(String, Vec<String>), Vec<usize>> = HashMap::new();
        for (at, unit) in units.iter().enumerate() {
            modules
                .entry((unit.group.clone(), unit.module.clone()))
                .or_default()
                .push(at);
        }
        let mut defs_of: HashMap<usize, Vec<usize>> = HashMap::new();
        for (at, def) in defs.iter().enumerate() {
            defs_of.entry(def.unit).or_default().push(at);
        }
        let mut uses_of: HashMap<usize, Vec<usize>> = HashMap::new();
        for (at, one) in uses.iter().enumerate() {
            uses_of.entry(one.unit).or_default().push(at);
        }
        Index {
            units,
            crates,
            defs,
            impls,
            uses,
            modules,
            defs_of,
            uses_of,
            needs: std::cell::RefCell::new(HashMap::new()),
        }
    }

    /// The type a path written at `site` names.
    fn resolve(&self, site: Site, path: &[String], depth: usize) -> Option<usize> {
        if depth > DEPTH || path.is_empty() {
            return None;
        }
        if path.len() == 1 {
            return self.resolve_name(site, &path[0], depth);
        }
        let (unit, scope) = (&self.units[site.unit], site.scope);
        let mut module = unit.module.clone();
        module.extend(mods(scope));
        let (group, base, rest): (String, Vec<String>, &[String]) = match path[0].as_str() {
            "crate" => (unit.group.clone(), Vec::new(), &path[1..]),
            "self" => (unit.group.clone(), module, &path[1..]),
            "super" => {
                let ups = path.iter().take_while(|s| *s == "super").count();
                let keep = module.len().checked_sub(ups)?;
                (unit.group.clone(), module[..keep].to_vec(), &path[ups..])
            }
            head => {
                if let Some(group) = self.crates.library(head) {
                    (group, Vec::new(), &path[1..])
                } else if let Some(target) = self.alias(site, head) {
                    let mut whole = target.to_vec();
                    whole.extend_from_slice(&path[1..]);
                    return self.resolve(site, &whole, depth + 1);
                } else {
                    // A path from a module of the current one.
                    (unit.group.clone(), module, path)
                }
            }
        };
        let (last, mid) = rest.split_last()?;
        let mut target = base;
        target.extend_from_slice(mid);
        self.find(&group, &target, last, depth)
    }

    /// What `name` is bound to by a `use` seen from `site`, the deepest first.
    fn alias(&self, site: Site, name: &str) -> Option<&[String]> {
        self.uses_of
            .get(&site.unit)?
            .iter()
            .map(|at| &self.uses[*at])
            .filter(|one| one.alias.as_deref() == Some(name) && sees(&one.scope, site.scope))
            .max_by_key(|one| one.scope.len())
            .map(|one| one.path.as_slice())
    }

    fn resolve_name(&self, site: Site, name: &str, depth: usize) -> Option<usize> {
        if let Some(def) = self.defs_of.get(&site.unit).and_then(|defs| {
            defs.iter()
                .copied()
                .filter(|at| self.defs[*at].name == name && sees(&self.defs[*at].scope, site.scope))
                .max_by_key(|at| self.defs[*at].scope.len())
        }) {
            return Some(def);
        }
        if let Some(target) = self.alias(site, name) {
            let target = target.to_vec();
            return self.resolve(site, &target, depth + 1);
        }
        let globs: Vec<Vec<String>> = self
            .uses_of
            .get(&site.unit)
            .into_iter()
            .flatten()
            .map(|at| &self.uses[*at])
            .filter(|one| one.alias.is_none() && sees(&one.scope, site.scope))
            .map(|one| one.path.clone())
            .collect();
        for glob in globs {
            let mut whole = glob;
            whole.push(name.to_string());
            if let Some(def) = self.resolve(site, &whole, depth + 1) {
                return Some(def);
            }
        }
        None
    }

    /// The type named `name` in module `module` of tree `group`: declared there, or re-exported.
    fn find(&self, group: &str, module: &[String], name: &str, depth: usize) -> Option<usize> {
        for keep in (0..=module.len()).rev() {
            let Some(units) = self
                .modules
                .get(&(group.to_string(), module[..keep].to_vec()))
            else {
                continue;
            };
            let inline = &module[keep..];
            for unit in units {
                let found = self
                    .defs_of
                    .get(unit)
                    .into_iter()
                    .flatten()
                    .copied()
                    .find(|at| {
                        let def = &self.defs[*at];
                        def.name == name
                            && mods(&def.scope) == inline
                            && !def.scope.iter().any(|s| matches!(s, Seg::Fn(_)))
                    });
                if found.is_some() {
                    return found;
                }
                // A re-export of the module, or a glob of one.
                let scope: Vec<Seg> = inline.iter().cloned().map(Seg::Mod).collect();
                let site = Site {
                    unit: *unit,
                    scope: &scope,
                };
                let reexports: Vec<(Option<String>, Vec<String>)> = self
                    .uses_of
                    .get(unit)
                    .into_iter()
                    .flatten()
                    .map(|at| &self.uses[*at])
                    .filter(|one| {
                        one.scope == scope
                            && (one.alias.is_none() || one.alias.as_deref() == Some(name))
                    })
                    .map(|one| (one.alias.clone(), one.path.clone()))
                    .collect();
                for (alias, path) in reexports {
                    let whole = match alias {
                        Some(_) => path,
                        None => {
                            let mut whole = path;
                            whole.push(name.to_string());
                            whole
                        }
                    };
                    if let Some(def) = self.resolve(site, &whole, depth + 1) {
                        return Some(def);
                    }
                }
            }
        }
        None
    }

    /// Whether the type `def` has a drop of its own: an `impl Drop` the workspace gives it.
    fn needs_drop(&self, def: usize) -> bool {
        if let Some(known) = self.needs.borrow().get(&def) {
            return *known;
        }
        let name = &self.defs[def].name;
        let own = self.impls.iter().any(|imp| {
            imp.drop
                && imp.self_ty.last() == Some(name)
                && self.resolve(
                    Site {
                        unit: imp.unit,
                        scope: &imp.scope,
                    },
                    &imp.self_ty,
                    0,
                ) == Some(def)
        });
        self.needs.borrow_mut().insert(def, own);
        own
    }

    /// The types a value written as `path` at `site` is built of, where it builds one: the type
    /// a struct, a tuple struct or a unit struct is, the enum a variant is of, the type an
    /// associated function returns where it returns its own. `own` is the `impl` around the
    /// site, which `Self` names.
    fn built(
        &self,
        site: Site,
        path: &[String],
        own: Option<(Site, &[String])>,
        call: bool,
    ) -> Option<usize> {
        let (site, path) = match (path.first().map(String::as_str), own) {
            (Some("Self"), Some((at, ty))) => {
                let mut whole = ty.to_vec();
                whole.extend_from_slice(&path[1..]);
                (at, whole)
            }
            (Some("Self"), None) => return None,
            _ => (site, path.to_vec()),
        };
        if let Some(def) = self.resolve(site, &path, 0) {
            return Some(def);
        }
        let (last, head) = path.split_last()?;
        let ty = self.resolve(site, head, 0)?;
        if self.defs[ty].variants.contains(last) {
            return Some(ty);
        }
        if !call {
            return None;
        }
        let returns_own = self.impls.iter().any(|imp| {
            imp.self_ty.last() == Some(&self.defs[ty].name)
                && imp.fns.iter().any(|(name, out)| {
                    let at = Site {
                        unit: imp.unit,
                        scope: &imp.scope,
                    };
                    name == last
                        && out.iter().any(|p| {
                            p.first().is_some_and(|s| s == "Self")
                                || self.resolve(at, p, 0) == Some(ty)
                        })
                })
                && self.resolve(
                    Site {
                        unit: imp.unit,
                        scope: &imp.scope,
                    },
                    &imp.self_ty,
                    0,
                ) == Some(ty)
        });
        returns_own.then_some(ty)
    }

    /// A finding for each holder `call` of the file `unit` builds, and one for an unsafe block.
    fn findings(&self, unit: usize, call: &Eager) -> Vec<Finding> {
        let site = Site {
            unit,
            scope: &call.scope,
        };
        let own = call
            .own
            .as_ref()
            .map(|(scope, ty)| (Site { unit, scope }, ty.as_slice()));
        let holders = call
            .names
            .iter()
            .filter_map(|(path, called)| self.built(site, path, own, *called))
            .filter(|def| self.needs_drop(*def))
            .map(|def| {
                let def = &self.defs[def];
                let at = self.units[def.unit].path.clone();
                Some((def.name.clone(), at, def.line))
            });
        call.raw
            .then_some(None)
            .into_iter()
            .chain(holders)
            .map(|builds| Finding {
                path: self.units[unit].path.clone(),
                line: call.line,
                method: call.method.clone(),
                builds,
            })
            .collect()
    }
}

/// What an argument may build, outside the closures in it: each path a value is written by, and
/// whether an unsafe block is among them.
#[derive(Default)]
struct Builds {
    names: BTreeSet<(Vec<String>, bool)>,
    raw: bool,
}

impl Builds {
    fn note(&mut self, path: &syn::Path, call: bool) {
        self.names.insert((idents(path), call));
    }
}

impl<'ast> Visit<'ast> for Builds {
    // What a closure or an async block builds is built only when it runs.
    fn visit_expr_closure(&mut self, _: &'ast syn::ExprClosure) {}
    fn visit_expr_async(&mut self, _: &'ast syn::ExprAsync) {}
    // An item declared in a block builds nothing where it is declared.
    fn visit_item(&mut self, _: &'ast syn::Item) {}

    fn visit_expr_unsafe(&mut self, _: &'ast syn::ExprUnsafe) {
        self.raw = true;
    }

    fn visit_expr_struct(&mut self, node: &'ast syn::ExprStruct) {
        if node.qself.is_none() {
            self.note(&node.path, false);
        }
        visit::visit_expr_struct(self, node);
    }

    fn visit_expr_call(&mut self, node: &'ast syn::ExprCall) {
        match &*node.func {
            syn::Expr::Path(func) if func.qself.is_none() => self.note(&func.path, true),
            func => self.visit_expr(func),
        }
        for arg in &node.args {
            self.visit_expr(arg);
        }
    }

    fn visit_expr_path(&mut self, node: &'ast syn::ExprPath) {
        // A unit struct or a unit variant: a name written as a type's is.
        let typed = node.path.segments.last().is_some_and(|s| {
            s.ident
                .to_string()
                .starts_with(|c: char| c.is_ascii_uppercase())
        });
        if node.qself.is_none() && typed {
            self.note(&node.path, false);
        }
    }
}

/// A file's text read as items, or as the statements a file another `include!`s holds.
fn parse(text: &str) -> Result<Parsed, String> {
    match syn::parse_file(text) {
        Ok(file) => Ok(Parsed::File(file)),
        Err(first) => syn::parse_str::<syn::Block>(&format!("{{{text}\n}}"))
            .map(Parsed::Block)
            .map_err(|_| format!("line {}: {first}", first.span().start().line)),
    }
}

impl Items {
    /// What a file of `text` gives; the error says where the grammar does not read it.
    fn of(text: &str) -> Result<Items, String> {
        let mut walk = Walk {
            scope: Vec::new(),
            own: Vec::new(),
            asks: EAGER
                .iter()
                .any(|(name, _)| text.contains(&format!(".{name}("))),
            items: Items::default(),
        };
        let parsed = parse(text).map(|syntax| match &syntax {
            Parsed::File(file) => walk.visit_file(file),
            Parsed::Block(block) => walk.visit_block(block),
        });
        // The spans of a syntax that is gone are held by the thread until it is told.
        proc_macro2::extra::invalidate_current_thread_spans();
        parsed.map(|()| walk.items)
    }
}

/// Every eager call of `sources` (each path and what its file gives) whose argument builds a holder,
/// the crates read from `manifests` (each manifest's directory and text).
pub fn scan(sources: Vec<(String, Result<Items, String>)>, manifests: &[(String, String)]) -> Scan {
    let crates = Crates::of(manifests);
    let all: BTreeSet<String> = sources.iter().map(|(path, _)| path.clone()).collect();
    let mut found = Scan::default();
    let (mut units, mut calls) = (Vec::new(), Vec::new());
    let (mut defs, mut impls, mut uses) = (Vec::new(), Vec::new(), Vec::new());
    for (path, items) in sources {
        let items = match items {
            Ok(items) => items,
            Err(why) => {
                found.unread.push(format!("{path}: {why}"));
                continue;
            }
        };
        let unit = units.len();
        defs.extend(items.defs.into_iter().map(|def| Def { unit, ..def }));
        impls.extend(items.impls.into_iter().map(|imp| Impl { unit, ..imp }));
        uses.extend(items.uses.into_iter().map(|one| Use { unit, ..one }));
        found.calls += items.calls;
        calls.push(items.eager);
        let (group, module) = crates.place(&path, &all);
        units.push(Unit {
            path,
            group,
            module,
        });
    }
    found.files = units.len();
    let index = Index::new(units, crates, defs, impls, uses);
    found.holders = (0..index.defs.len())
        .filter(|def| index.needs_drop(*def))
        .count();
    for (unit, eager) in calls.iter().enumerate() {
        for call in eager {
            found.findings.extend(index.findings(unit, call));
        }
    }
    found.findings.sort();
    found.findings.dedup();
    found
}

/// What each Rust source of the tree under `SOURCES` gives, and its manifests.
type Tree = (Vec<(String, Result<Items, String>)>, Vec<(String, String)>);

/// The sources and manifests of the tree, under `SOURCES`.
fn read_tree(cx: &Context) -> Result<Tree, String> {
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let (mut sources, mut manifests) = (Vec::new(), Vec::new());
    for dir in SOURCES {
        let named = [format!("{dir}/**/*.rs"), format!("{dir}/**/Cargo.toml")];
        for (path, _) in corpus.entries_in(&named) {
            if path.ends_with(".rs") {
                sources.push(path.clone());
                continue;
            }
            let text = corpus
                .text(path)
                .map_err(|e| format!("{path}: {e}"))?
                .ok_or_else(|| format!("{path}: not a file of the tree"))?;
            let dir = path.strip_suffix("/Cargo.toml").unwrap_or(path);
            manifests.push((dir.to_string(), text.to_string()));
        }
    }
    let given = cx.of_files(GATE.name(), &sources, |file| {
        let text = file.text().map_err(|e| e.to_string())?;
        Items::of(text)
    })?;
    Ok((sources.into_iter().zip(given).collect(), manifests))
}

/// The gate.
pub struct EagerDrop;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &EagerDrop;

impl Gate for EagerDrop {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify eager_drop_gate")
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
        let (sources, manifests) = match read_tree(cx) {
            Ok(read) => read,
            Err(message) => return Report::refused(format!("eager-drop FAIL: {message}")),
        };
        let found = scan(sources, &manifests);
        let mut report = Report::default();
        report.out(format!(
            "eager-drop: {} file(s), {} eager call(s), {} type(s) whose drop gives back what they hold",
            found.files, found.calls, found.holders
        ));
        if !found.unread.is_empty() {
            report.err(format!(
                "eager-drop FAIL: {} file(s) the grammar does not read, so no call of them is judged:",
                found.unread.len()
            ));
            for line in &found.unread {
                report.err(format!("  {line}"));
            }
            report.code = 1;
            return report;
        }
        for (what, count, floor) in [
            ("files", found.files, MIN_FILES),
            ("eager calls", found.calls, MIN_CALLS),
            ("holder types", found.holders, MIN_HOLDERS),
        ] {
            if count < floor {
                report.err(format!(
                    "eager-drop FAIL: only {count} {what} found, floor is {floor}: the gate reads \
                     less than it was built to read -- read it before lowering the floor"
                ));
                report.code = 1;
                return report;
            }
        }
        if !found.findings.is_empty() {
            report.err(format!(
                "eager-drop FAIL: {} call(s) build a holder whether or not they keep it:",
                found.findings.len()
            ));
            for finding in &found.findings {
                report.err(format!("  {}", finding.text()));
            }
            report.err(
                "\nThe path that does not keep the value drops a holder of something never taken. \
                 Build it only where it is kept: `if cond { Some(x) } else { None }`, or the lazy \
                 form (`then`, `or_else`, `unwrap_or_else`, `ok_or_else`, `map_or_else`, \
                 `get_or_insert_with`).",
            );
            report.code = 1;
            return report;
        }
        report.out("eager-drop: OK -- no eager call builds a holder");
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        for line in &failures {
            report.err(line);
        }
        let ok = failures.is_empty();
        report.out(format!(
            "eager-drop selftest: {}",
            if ok { "OK" } else { "FAILED" }
        ));
        report.code = u8::from(!ok);
        report
    }
}

/// The selftest's two crates: what each site builds is in its comment, a holder's name or
/// `unsafe` where the gate finds it, `none` where it does not.
const FIXTURE: [(&str, &str); 7] = [
    ("crates/a/Cargo.toml", "[package]\nname = \"wz-a\"\n"),
    (
        "crates/b/Cargo.toml",
        "[package]\nname = \"wz-b\"\n[lib]\nname = \"bee\"\n",
    ),
    (
        "crates/a/src/lib.rs",
        r#"pub mod held;
mod plain;
pub use held::Moved;
pub struct Holder(u32);
impl Drop for Holder { fn drop(&mut self) {} }
pub struct Plain { pub v: u32 }
pub struct Wrap { inner: Option<Holder> }
pub enum Either { One(Holder), Two }
pub enum Guarded { A, B }
impl Drop for Guarded { fn drop(&mut self) {} }
pub struct Gen<T> { t: T }
pub struct Borrow<'a> { h: &'a Holder }
impl Holder {
    pub fn new() -> Self { Holder(0) }
    pub fn count(&self) -> u32 { self.0 }
    pub fn taken(ok: bool) -> Option<Self> { ok.then_some(Self(1)) } // Holder
}
pub fn sites(c: bool, o: Option<Holder>, h: &Holder) {
    let _ = c.then_some(Holder(2)); // Holder
    let _ = c.then_some(Plain { v: 1 }); // none
    let _ = c.then(|| Holder(3)); // none
    let _ = o.unwrap_or(Holder::new()); // Holder
    let _ = c.then_some(Holder::count(h)); // none
    let _ = c.then_some(Wrap { inner: None }); // none
    let _ = c.then_some(Wrap { inner: Some(Holder(7)) }); // Holder
    let _ = c.then_some(Either::Two); // none
    let _ = c.then_some(Guarded::A); // Guarded
    let _ = o.map_or(Holder(5), |h| h); // Holder
    let _ = c.then_some(unsafe { core::mem::zeroed::<u32>() }); // unsafe
    let _ = c.then_some(Gen { t: 1u32 }); // none
    let _ = c.then_some(Borrow { h }); // none
    let _ = c.then_some(held::Pass { x: 1 }); // none
    let _ = o.or_else(|| Some(Holder(6))); // none
    let _ = o.unwrap_or(pick(|| Holder(8))); // none
    let _ = c.then_some(async { Holder(9) }); // none
}
fn pick(f: impl FnOnce() -> Holder) -> Holder { f() }
"#,
    ),
    (
        "crates/a/src/held.rs",
        r#"pub struct Kept { pub x: u32 }
impl Drop for Kept { fn drop(&mut self) {} }
pub struct Moved;
impl Drop for Moved { fn drop(&mut self) {} }
pub struct Pass { pub x: u32 }
pub fn here(c: bool) { let _ = c.then_some(Kept { x: 1 }); } // Kept
"#,
    ),
    (
        "crates/a/src/plain.rs",
        r#"pub struct Holder(pub u32);
pub fn here(c: bool) -> Option<Holder> { c.then_some(Holder(1)) } // none
#[cfg(test)]
mod tests {
    use super::*;
    fn t() { let _ = true.then_some(Holder(2)); } // none
}
"#,
    ),
    (
        "crates/b/src/lib.rs",
        r#"use bee_not::Kept;
use wz_a::held::Kept as Far;
pub fn far(c: bool) { let _ = c.then_some(Far { x: 1 }); } // Kept
pub fn path(c: bool) { let _ = c.then_some(wz_a::Holder(1)); } // Holder
pub fn moved(c: bool) { let _ = c.then_some(wz_a::Moved); } // Moved
pub fn unknown(c: bool) { let _ = c.then_some(Kept { x: 1 }); } // none
mod inner {
    pub struct Local;
    impl Drop for Local { fn drop(&mut self) {} }
    pub fn unit(c: bool) { let _ = c.then_some(Local); } // Local
}
pub fn fnlocal(c: bool) {
    struct End(u32);
    impl Drop for End { fn drop(&mut self) {} }
    let _ = c.then_some(End(1)); // End
}
pub fn other(c: bool) {
    struct End(u32);
    let _ = c.then_some(End(1)); // none
}
"#,
    ),
    (
        "crates/b/tests/it.rs",
        r#"mod support;
fn t(c: bool) { let _ = c.then_some(support::Guard); } // Guard
"#,
    ),
];

/// The shared module of the fixture's tests, read beside its test.
const SUPPORT: (&str, &str) = (
    "crates/b/tests/support/mod.rs",
    "pub struct Guard;\nimpl Drop for Guard { fn drop(&mut self) {} }\n",
);

/// What each line of the fixture's sources says the gate finds there.
fn expected(sources: &[(String, String)]) -> BTreeSet<(String, usize, String)> {
    let mut want = BTreeSet::new();
    for (path, text) in sources {
        for (at, line) in text.lines().enumerate() {
            if let Some((_, said)) = line.rsplit_once("// ") {
                if said != "none" {
                    want.insert((path.clone(), at + 1, said.to_string()));
                }
            }
        }
    }
    want
}

/// The selftest's failure lines, in its order.
fn selftest_failures() -> Vec<String> {
    let mut failures = Vec::new();
    let (mut sources, mut manifests) = (Vec::new(), Vec::new());
    for (path, text) in FIXTURE.iter().chain([&SUPPORT]) {
        match path.strip_suffix("/Cargo.toml") {
            Some(dir) => manifests.push((dir.to_string(), text.to_string())),
            None => sources.push((path.to_string(), text.to_string())),
        }
    }
    let read = |(path, text): &(String, String)| (path.clone(), Items::of(text));
    let found = scan(sources.iter().map(read).collect(), &manifests);
    let got: BTreeSet<(String, usize, String)> = found
        .findings
        .iter()
        .map(|f| {
            let name = f
                .builds
                .as_ref()
                .map_or("unsafe".to_string(), |(name, _, _)| name.clone());
            (f.path.clone(), f.line, name)
        })
        .collect();
    let want = expected(&sources);
    // Red when a site of a holder is missed (a missing `want` row), or a site of no holder, of a
    // type of the same name in another scope, or in a closure is found (an extra `got` row).
    for missed in want.difference(&got) {
        failures.push(format!("selftest FAIL: not found: {missed:?}"));
    }
    for extra in got.difference(&want) {
        failures.push(format!("selftest FAIL: found where nothing is: {extra:?}"));
    }
    if found.calls != 27 {
        failures.push(format!(
            "selftest FAIL: {} eager call(s) counted, the fixture has 27",
            found.calls
        ));
    }
    if !found.unread.is_empty() {
        failures.push(format!("selftest FAIL: unread: {:?}", found.unread));
    }
    // Red when a type with no drop of its own (a newtype over a holder, an enum one variant of which
    // holds one, a borrow of one, a type of the same name in another scope) is read as a holder.
    let holders = found.holders;
    if holders != 7 {
        failures.push(format!(
            "selftest FAIL: {holders} holder type(s), the fixture has 7 (Holder, Guarded, Kept, Moved, \
             Local, End, Guard, and none of Plain, Wrap, Either, Gen, Borrow, Pass, plain::Holder, the \
             other End)"
        ));
    }
    // Red when a file that is not one of items is not read as the statements an include! takes,
    // or one of neither is passed over.
    let alone = |text: &str| scan(vec![("crates/a/src/part.rs".into(), Items::of(text))], &[]);
    let fragment = alone("let x = 1;\nx + 1");
    if !fragment.unread.is_empty() || fragment.files != 1 {
        failures.push("selftest FAIL: a file of statements is not read".to_string());
    }
    let broken = alone("fn (");
    if broken.unread.len() != 1 {
        failures.push("selftest FAIL: a file the grammar refuses is not said unread".to_string());
    }
    // Red when a module of a program's directory, a shared module of the tests or a program of
    // src/bin is placed in another module.
    let crates = Crates::of(&[(
        "crates/c".to_string(),
        "[package]\nname = \"c\"\n".to_string(),
    )]);
    let all: BTreeSet<String> = ["crates/c/tests/x/main.rs"].map(String::from).into();
    for (path, group, module) in [
        ("crates/c/src/lib.rs", "crates/c/src", ""),
        ("crates/c/src/a/mod.rs", "crates/c/src", "a"),
        ("crates/c/src/a/b.rs", "crates/c/src", "a::b"),
        ("crates/c/src/bin/tool.rs", "crates/c/src", ""),
        ("crates/c/tests/one.rs", "crates/c/tests", ""),
        ("crates/c/tests/support/mod.rs", "crates/c/tests", "support"),
        (
            "crates/c/tests/support/net.rs",
            "crates/c/tests",
            "support::net",
        ),
        ("crates/c/tests/x/main.rs", "crates/c/tests", ""),
        ("crates/c/tests/x/y.rs", "crates/c/tests", "y"),
        ("crates/c/build.rs", "crates/c/build.rs", ""),
    ] {
        let (got_group, got_module) = crates.place(path, &all);
        if got_group != group || got_module.join("::") != module {
            failures.push(format!(
                "selftest FAIL: {path} placed in {got_group} {}, not {group} {module}",
                got_module.join("::")
            ));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eager_drop_gate_finds_what_its_fixture_says() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
    }

    #[test]
    fn eager_drop_gate_reads_back_what_a_file_gives_as_it_was_kept() {
        let unsafe_too = "fn f(c: bool) { let _ = c.then_some(unsafe { made() }); }\n";
        for (path, text) in FIXTURE.iter().chain([&("f.rs", unsafe_too)]) {
            if !path.ends_with(".rs") {
                continue;
            }
            let given = Items::of(text);
            assert!(given.is_ok(), "{path}");
            // Red when a part of it is not kept, or is read back as another.
            let kept = serde_json::to_string(&given).unwrap();
            let told: Result<Items, String> = serde_json::from_str(&kept).unwrap();
            assert_eq!(told, given, "{path}");
        }
        let refused = Items::of("fn (");
        let kept = serde_json::to_string(&refused).unwrap();
        // Red when a file the grammar refuses is told as one that gives nothing.
        assert!(serde_json::from_str::<Result<Items, String>>(&kept)
            .unwrap()
            .is_err());
        assert!(refused.is_err());
    }
}
