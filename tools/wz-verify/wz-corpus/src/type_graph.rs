// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The types of the workspace's crates, each named by the path its crate gives it, and what each
//! one's fields hold of the others: the one reader of names over [`crate::shapes`].
//!
//! ## Crates and modules
//!
//! A crate is a directory `crates/<dir>` with a manifest. Its module tree is what rustc compiles
//! of it outside a test build: the library root (`[lib] path`, else `src/lib.rs`, else
//! `src/main.rs`), every module an `mod x;` of a reached file declares, resolved as rustc
//! resolves it ([`crate::modules`]), and every inline module; a declaration or an item under a
//! `cfg` that requires a test build is not in it. A type is named `<dir>::<module>::<Name>`
//! ([`Def::key`]), the crate by its directory as `deploy/fact_owners.json` names crates. A type
//! a function body defines is named by no path, so it is not read.
//!
//! ## Paths
//!
//! A path a field writes is resolved as rustc resolves a path of the 2018 edition, in the module
//! the type is defined in: `crate`, `self` and `super` from that module; a first segment that
//! is a child module, a name a `use` of the module binds, or a crate the manifest depends on
//! (by the name the dependency is given there, a `package` rename and a workspace dependency
//! read); then each segment a child module or a name the module imports. A single name is the
//! module's own type, else what its `use` binds, else what a glob of it brings, followed through
//! the `pub use` of the modules it names. A name the tree defines nowhere (the standard
//! library's, a crate's outside the workspace, a type a macro or a build script writes) resolves
//! to nothing; so does a path through a generic parameter or an associated type (`L::Body`),
//! whose type is chosen where the type is used.
//!
//! ## What a field holds ([`TypeGraph::holdings`])
//!
//! A field holds each workspace type its type names, BY VALUE or IN A COLLECTION ([`Mode`]): an
//! array, a slice, or a collection of the standard library and its kin (`COLLECTIONS`) makes
//! what is inside it held in a collection; a borrow (`&`, `&mut`), a raw pointer and a shared or
//! weak pointer (`BORROWS`) hold nothing, they are views of what another keeps, but for a raw
//! pointer or a `NonNull` in a field its type's `Drop` gives back ([`RELEASES`]), which owns
//! what it points at as a `Box` does, unless the type is `Clone` (a count its clones share, as
//! an `Arc`'s); every other wrapper passes what it wraps on. A qualified path (`<P as Storage>::VecColumn<Row, N>`) is read
//! as `P::VecColumn<Row, N>` is, so a column a storage policy names keeps its rows as the impl
//! for the policy keeps them.
//!
//! A generic type of the workspace passes what each user's argument gives a parameter on as its
//! own fields use the parameter (a fixpoint over every type), and so does a parameter used through
//! an associated type of it (`P::Row`, `P::Told<K>`), as the impl of the trait for the user's
//! argument gives that type; a parameter left out is its default. What a generic type keeps by
//! value, as a wrapper does (`Room<V>(UnsafeCell<V>)`), the user's field holds; what it keeps in
//! a collection of its own (`Slots<T>([T; 4])`, `SessionTables<F>` of `F::Subscriber` rows), the
//! generic type holds, and the user's field holds the generic type. A row store of the caller's
//! (`SlotMap`) is read as a `Vec` is: what it keeps, the field that names it keeps. An alias
//! holds what its type holds, and an impl's associated type is an alias no path names
//! (`<Rows as Parts>::Row`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::modules;
use crate::shapes::{Cfg, Container, DefKind, Param, ParamKind, Read, Shape, QUALIFIED};
use crate::tree::Corpus;

/// A type of the graph, by its place in [`TypeGraph::defs`].
pub type DefId = usize;

/// The workspace's manifest, whose `[workspace.dependencies]` a member's `workspace = true`
/// dependency reads.
pub const WORKSPACE_MANIFEST: &str = "crates/Cargo.toml";

/// Types of the standard library and its kin that point at a value another keeps: what they
/// name is not held.
pub const BORROWS: &[&str] = &[
    "Arc",
    "Rc",
    "Weak",
    "NonNull",
    "PhantomData",
    "PhantomPinned",
    "Ref",
    "RefMut",
    "MutexGuard",
    "RwLockReadGuard",
    "RwLockWriteGuard",
];

/// The calls that give back what a pointer points at. A function that passes one of its
/// parameters to one of them gives it back too ([`TypeGraph::read_releases`]).
pub const RELEASES: &[&str] = &["dealloc", "drop_in_place", "from_raw", "from_raw_parts"];

/// Collections of the standard library and its kin: what they hold, they hold many of.
pub const COLLECTIONS: &[&str] = &[
    "Vec",
    "VecDeque",
    "BinaryHeap",
    "LinkedList",
    "BTreeSet",
    "HashSet",
    "IndexSet",
    "FnvIndexSet",
    "Deque",
    "SmallVec",
    "ArrayVec",
    "BTreeMap",
    "HashMap",
    "IndexMap",
    "FnvIndexMap",
    "LinearMap",
    "HistoryBuffer",
];

/// A field of a type: of a struct or a union by its name (or position), of an enum's variant as
/// `<Variant>.<field>`.
#[derive(Clone, Debug)]
pub struct Field {
    pub name: String,
    pub shape: Shape,
    pub line: usize,
    /// The `cfg` predicates it is under, past its type's ([`Def::cfg`]).
    pub cfg: Vec<Cfg>,
}

/// A type the workspace defines at a path of its crate.
#[derive(Clone, Debug)]
pub struct Def {
    /// The crate, by its directory under `crates/`.
    pub krate: String,
    /// The module path inside the crate, empty at its root.
    pub module: Vec<String>,
    pub file: String,
    pub line: usize,
    pub name: String,
    pub kind: DefKind,
    pub params: Vec<Param>,
    /// Whether it is `Copy`: derived in some build that is not a test build, or an
    /// `impl Copy` of its file.
    pub copy: bool,
    /// Whether it is `#[repr(transparent)]`: its one field under another name, a view of it.
    pub transparent: bool,
    /// The `cfg` predicates it is under: of the module declarations that reach its file, of
    /// the file, of its inline modules and of its own item. It is in a build where every one
    /// holds.
    pub cfg: Vec<Cfg>,
    /// The fields its `Drop` gives back ([`RELEASES`]): a pointer in one of them owns what it
    /// points at, as a `Box` does, unless the type is `cloned`.
    pub released: Vec<String>,
    /// Whether it is `Clone`, derived in some build that is not a test build or an `impl
    /// Clone` of its file: a pointer a clone gives back too is shared and counted, as an `Arc`'s.
    pub cloned: bool,
    /// What an alias stands for.
    pub alias: Option<Shape>,
    /// Every field, of every variant of an enum; an alias has none.
    pub fields: Vec<Field>,
    /// Whether it is an associated type an impl of a trait gives, named
    /// `<Self as Trait>::Name`: an alias of its impl's type that no path names.
    pub of_impl: bool,
    /// Of an impl's associated type: the impl's generic parameters and the type it is for, by
    /// which a use binds them.
    pub impl_params: Vec<Param>,
    pub impl_self: Option<Shape>,
    /// Of an impl's associated type: the trait the impl is of, by the last segment of its path.
    pub of_trait: Option<String>,
    /// Of a trait: its supertraits, by the last segment of their paths.
    pub supertraits: Vec<String>,
}

impl Def {
    /// `<dir>::<module>::<Name>`.
    pub fn key(&self) -> String {
        let mut key = self.krate.clone();
        for part in &self.module {
            key.push_str("::");
            key.push_str(part);
        }
        key.push_str("::");
        key.push_str(&self.name);
        key
    }
}

/// How a field holds a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Mode {
    /// One value of it.
    Value,
    /// Many, in an array, a slice or a collection.
    Collection,
}

impl Mode {
    fn and(self, other: Mode) -> Mode {
        if self == Mode::Collection || other == Mode::Collection {
            Mode::Collection
        } else {
            Mode::Value
        }
    }
}

/// One type a type holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holding {
    /// The field, by its place in [`Def::fields`] (an alias's own type after them); none for
    /// what a generic type holds of the arguments its users give it.
    pub field: Option<usize>,
    pub held: DefId,
    pub mode: Mode,
    /// Of a holding of no field: the associated type an impl of which named the generic type
    /// for the user that gave it the argument; none where the user named the type itself.
    pub via: Option<Via>,
    /// Of a holding of no field: the types whose fields' walk found it.
    pub within: BTreeSet<DefId>,
}

/// An associated type (`assoc`) as the type `at` reads it (`P::SlotColumns<T, N>` in
/// `SlotMap`): each impl gives the one field another type, one per build.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Via {
    pub at: DefId,
    pub assoc: String,
}

/// A generic type an entity names with arguments (`a::Row<a::Face>`,
/// [`TypeGraph::find_instance`]): the type, and of each of its parameters the types it is to be
/// given, none where any.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub def: DefId,
    pub args: Vec<Option<BTreeSet<DefId>>>,
}

/// The type a key with arguments names (`a::Row<a::Face>` names `a::Row`); a key without them
/// is itself.
pub fn base_key(key: &str) -> &str {
    key.split_once('<').map_or(key, |(base, _)| base.trim_end())
}

/// Whether arguments written to a generic type give it an instance's (`TypeGraph::given`).
enum Given {
    No,
    Yes,
    /// Where the type they are written in is given, of its own parameters, these types.
    When(Vec<(usize, BTreeSet<DefId>)>),
}

/// How many aliases an argument is read through before it is read as naming no type.
const ALIAS_DEPTH: usize = 8;

/// Whether the field `field` of `at` keeps `held` by value, as `holdings` reads it.
pub fn keeps_by_value(holdings: &[Vec<Holding>], at: DefId, field: usize, held: DefId) -> bool {
    holdings[at]
        .iter()
        .any(|h| h.field == Some(field) && h.held == held && h.mode == Mode::Value)
}

/// The value `TypeGraph::carriers` looks for, and the parameters each type keeps by value.
struct Carry<'v> {
    value: &'v BTreeSet<DefId>,
    kept: Vec<Vec<bool>>,
    /// The supertraits of each trait of the workspace, by the last segments of their paths.
    supers: BTreeMap<String, Vec<String>>,
}

impl Carry<'_> {
    /// The traits `named` and their supertraits: those an associated type read through them
    /// may be of.
    fn traits_of(&self, named: &[String]) -> BTreeSet<String> {
        let mut traits: BTreeSet<String> = BTreeSet::new();
        let mut work: Vec<&String> = named.iter().collect();
        while let Some(name) = work.pop() {
            if traits.insert(name.clone()) {
                work.extend(self.supers.get(name).into_iter().flatten());
            }
        }
        traits
    }
}

/// What a walk of `TypeGraph::carriers` found: each carrier with why, and each projection left
/// to answer.
#[derive(Default)]
struct Carried {
    by: BTreeMap<DefId, String>,
    projected: Vec<Projected>,
}

/// A projection (`E::Config`, `<Q as Engine>::Config`) a walk of `TypeGraph::carriers` left to
/// answer from the impls' associated types: by its holder, the name the associated type ends in
/// (`>::Config`), the traits whose impls give it (none where the path does not say: a chain of
/// associated types, a qualified path with no trait) and where it was written.
#[derive(Clone)]
struct Projected {
    holder: DefId,
    suffix: String,
    traits: Option<BTreeSet<String>>,
    field: String,
}

/// Whether a type of no workspace's, `ident`, points at what it names rather than keeping it:
/// a borrow, a shared pointer, a marker; a `NonNull` a `Drop` gives back (`owning`) keeps it.
fn points(ident: &str, owning: bool) -> bool {
    BORROWS.contains(&ident) && !(owning && ident == "NonNull")
}

/// One place an entity's owner is kept ([`TypeGraph::placements`]): a field of a type, or a
/// generic table (no field) with the associated types through which it was given the rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub at: DefId,
    pub field: Option<usize>,
    pub via: BTreeSet<Via>,
    /// The owner's types it keeps.
    pub held: BTreeSet<DefId>,
    /// Where it lies in a layout of lent rows ([`TypeGraph::lent_layouts`]): the associated
    /// type, as the type that names it reads it, whose handle the rows are lent through.
    pub lent: BTreeSet<Via>,
    /// Of a generic table: the types whose fields' walk found the owner's rows in it.
    pub within: BTreeSet<DefId>,
}

/// A type of the owner a place is reached through, with the layout of lent rows it lends where
/// the place lies in one ([`TypeGraph::nesting`]).
type Root = (DefId, Option<DefId>);

/// What a generic table among the places lies in by value ([`TypeGraph::nesting`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outer {
    /// Another of the places, by its index: a field that keeps the table in it.
    Place(usize),
    /// A type of the owner a field of which keeps the table, where no place keeps that type: the
    /// owner, as one place.
    Owner(DefId),
}

/// A generic table that is no place of its own: where it lies, and the way down to it, each step
/// `<type>.<field>` and the table last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Nest {
    pub outer: Outer,
    pub chain: Vec<String>,
}

#[derive(Default)]
struct Module {
    defs: BTreeMap<String, Vec<DefId>>,
    uses: BTreeMap<String, Vec<Vec<String>>>,
    globs: Vec<Vec<String>>,
    children: BTreeSet<String>,
}

/// What a crate's manifest says of it.
#[derive(Clone, Debug, Default)]
struct CrateFacts {
    package: String,
    root: Option<String>,
    /// The crates of the workspace it depends on, by the name its code gives each.
    deps: BTreeMap<String, String>,
}

type ModKey = (String, Vec<String>);

/// What a resolution is asking while it asks it, so a cycle of imports ends: each question
/// leaves the set when it is answered, so the same question asked again by another way is
/// answered again.
type Asked = HashSet<(String, Vec<String>, String)>;

/// The types of the crates read and the module tree each lies in.
pub struct TypeGraph {
    pub defs: Vec<Def>,
    modules: HashMap<ModKey, Module>,
    crates: BTreeMap<String, CrateFacts>,
    /// The crates whose module trees were read.
    read: BTreeSet<String>,
    /// Each file a module tree reached, with its crate and the module it is.
    files: BTreeMap<String, (String, Vec<String>)>,
    /// The associated types the impls give each type, by the type and the associated type's
    /// name.
    assocs: HashMap<(DefId, String), Vec<DefId>>,
    /// Whether each type keeps each of its parameters' arguments, as the last
    /// [`TypeGraph::holdings`] read it.
    kept: std::sync::OnceLock<Vec<Vec<bool>>>,
}

fn table(value: Option<&toml::Value>) -> Option<&toml::Table> {
    value.and_then(toml::Value::as_table)
}

fn text(value: Option<&toml::Value>) -> Option<&str> {
    value.and_then(toml::Value::as_str)
}

/// Each dependency table of a manifest: `[dependencies]` and `[target.<t>.dependencies]`. A
/// build script's and a test's dependencies name no type of the crate's own.
fn dependency_tables(manifest: &toml::Table) -> Vec<&toml::Table> {
    let mut out: Vec<&toml::Table> = table(manifest.get("dependencies")).into_iter().collect();
    if let Some(targets) = table(manifest.get("target")) {
        for target in targets.values() {
            if let Some(deps) = table(target.as_table().and_then(|t| t.get("dependencies"))) {
                out.push(deps);
            }
        }
    }
    out
}

/// `dir` and then `rest`.
fn joined(dir: &[String], rest: &[String]) -> Vec<String> {
    let mut out = dir.to_vec();
    out.extend(rest.iter().cloned());
    out
}

impl TypeGraph {
    /// The crates of `corpus` that `crates` names, each by its directory or its package, and
    /// every crate of the workspace they depend on, transitively, read: the manifests of all of
    /// `crates/` for their names, the module trees of those. A name no manifest gives is skipped.
    pub fn read(corpus: &Corpus, crates: &BTreeSet<String>) -> Result<TypeGraph, String> {
        let facts = Self::manifests(corpus)?;
        let mut wanted: Vec<String> = crates
            .iter()
            .filter_map(|name| {
                if facts.contains_key(name) {
                    Some(name.clone())
                } else {
                    facts
                        .iter()
                        .find(|(_, f)| &f.package == name)
                        .map(|(dir, _)| dir.clone())
                }
            })
            .collect();
        let mut read = BTreeSet::new();
        while let Some(dir) = wanted.pop() {
            if !facts.contains_key(&dir) || !read.insert(dir.clone()) {
                continue;
            }
            wanted.extend(facts[&dir].deps.values().cloned());
        }
        let mut graph = TypeGraph {
            defs: Vec::new(),
            modules: HashMap::new(),
            crates: facts,
            read: BTreeSet::new(),
            files: BTreeMap::new(),
            assocs: HashMap::new(),
            kept: std::sync::OnceLock::new(),
        };
        graph.parse_ahead(corpus, &read);
        for dir in &read {
            graph.read_crate(corpus, dir)?;
        }
        graph.read = read;
        graph.place_assocs();
        graph.read_releases(corpus)?;
        Ok(graph)
    }

    /// Parse over the workers each file the module trees of `dirs` reach, level by level, so each is
    /// there when [`TypeGraph::read_crate`] asks; one only a test build declares is not parsed. What
    /// does not parse is read again there, which names it.
    fn parse_ahead(&self, corpus: &Corpus, dirs: &BTreeSet<String>) {
        let mut level: BTreeSet<String> = dirs
            .iter()
            .filter_map(|dir| self.crates.get(dir)?.root.clone())
            .collect();
        let mut seen: BTreeSet<String> = BTreeSet::new();
        while !level.is_empty() {
            let files: Vec<_> = level.iter().filter_map(|path| corpus.file(path)).collect();
            let below = corpus.par_map(&files, |file| {
                if file.read_items().is_err() {
                    return Vec::new();
                }
                let decls = file.syntax().map_or(&[][..], |syntax| syntax.mod_decls());
                decls
                    .iter()
                    .filter(|decl| !decl.test_only)
                    .filter_map(|decl| modules::resolve(corpus, file.path(), decl))
                    .collect()
            });
            seen.append(&mut level);
            level = below.into_iter().flatten().collect();
            level.retain(|path| !seen.contains(path));
        }
    }

    /// The crates whose module trees were read, by directory.
    pub fn crates(&self) -> &BTreeSet<String> {
        &self.read
    }

    /// Each file the module trees of the crates read reach (what a test build alone declares is
    /// not among them), with its crate's directory and the module path the file is, empty at the
    /// crate's root. An inline module of a file is inside the file's module.
    pub fn files(&self) -> &BTreeMap<String, (String, Vec<String>)> {
        &self.files
    }

    /// The package a crate's manifest names, by its directory.
    pub fn package_of(&self, dir: &str) -> Option<&str> {
        self.crates.get(dir).map(|facts| facts.package.as_str())
    }

    /// The directory of the crate whose package is `package`.
    pub fn dir_of(&self, package: &str) -> Option<&str> {
        self.crates
            .iter()
            .find(|(_, facts)| facts.package == package)
            .map(|(dir, _)| dir.as_str())
    }

    /// Every type of the graph whose key is `key`.
    pub fn find(&self, key: &str) -> Vec<DefId> {
        (0..self.defs.len())
            .filter(|&id| self.defs[id].key() == key)
            .collect()
    }

    /// The types a key names (`find`) and, where it gives a generic type arguments
    /// (`a::Row<a::Face>`), the instance of each it stands for: each argument the key of a type,
    /// given to the type's parameters in order. A key whose argument names no type, or that gives
    /// more arguments than its type takes, is refused with why.
    pub fn find_instance(&self, key: &str) -> Result<(Vec<DefId>, Vec<Instance>), String> {
        let Some((base, rest)) = key.split_once('<') else {
            return Ok((self.find(key), Vec::new()));
        };
        let Some(inner) = rest.strip_suffix('>') else {
            return Err(format!("{key} opens an argument list it does not close"));
        };
        let mut args: Vec<BTreeSet<DefId>> = Vec::new();
        for arg in inner.split(',').map(str::trim) {
            let found: BTreeSet<DefId> = self.find(arg).into_iter().collect();
            if found.is_empty() {
                return Err(format!(
                    "{key} gives {arg}, which names no type of the crates read"
                ));
            }
            args.push(found);
        }
        let defs = self.find(base.trim_end());
        let mut instances = Vec::new();
        for &def in &defs {
            let params = &self.defs[def].params;
            let types: Vec<usize> = (0..params.len())
                .filter(|&i| params[i].kind == ParamKind::Type)
                .collect();
            if args.len() > types.len() {
                return Err(format!(
                    "{key} gives {} argument(s) to {}, which takes {} type parameter(s)",
                    args.len(),
                    self.defs[def].key(),
                    types.len()
                ));
            }
            let mut given = vec![None; params.len()];
            for (&param, arg) in types.iter().zip(&args) {
                given[param] = Some(arg.clone());
            }
            instances.push(Instance { def, args: given });
        }
        Ok((defs, instances))
    }

    /// `holdings` as an entity named by `instances` reads them: a type holds an instance's type
    /// only where it gives it the instance's arguments. A field whose every occurrence of the type
    /// gives one of them another type holds none of it, and a generic table found only in such
    /// types keeps none of it; an occurrence that gives a parameter of its own type
    /// (`Rows<K> { rows: [Row<K>; 4] }`) makes that type an instance too, of the same argument,
    /// read the same way where it is used. An argument the graph cannot tell (a projection, a
    /// default left out) is read as the instance's.
    pub fn instance_holdings(
        &self,
        holdings: &[Vec<Holding>],
        instances: &[Instance],
    ) -> Vec<Vec<Holding>> {
        let mut want: BTreeMap<DefId, Vec<Option<BTreeSet<DefId>>>> = BTreeMap::new();
        for instance in instances {
            let slot = want
                .entry(instance.def)
                .or_insert_with(|| vec![None; instance.args.len()]);
            for (param, given) in instance.args.iter().enumerate() {
                if let Some(types) = given {
                    slot[param]
                        .get_or_insert_with(BTreeSet::new)
                        .extend(types.iter().copied());
                }
            }
        }
        // Every occurrence of a generic type in a type's storage, by the type, the shape and the
        // arguments written there.
        let mut sites: Vec<(DefId, usize, DefId, &[Shape])> = Vec::new();
        for at in 0..self.defs.len() {
            for (index, shape) in self.shapes_of(at).enumerate() {
                let mut found = Vec::new();
                self.occurrences(at, shape, &mut found);
                sites.extend(
                    found
                        .into_iter()
                        .map(|(held, args)| (at, index, held, args)),
                );
            }
        }
        loop {
            let mut changed = false;
            for &(at, _, held, args) in &sites {
                let Some(wanted) = want.get(&held) else {
                    continue;
                };
                let Given::When(conditions) = self.given(at, held, args, wanted) else {
                    continue;
                };
                let params = self.defs[at].params.len();
                let slot = want.entry(at).or_insert_with(|| vec![None; params]);
                for (param, types) in conditions {
                    let kept = slot[param].get_or_insert_with(BTreeSet::new);
                    for t in types {
                        changed |= kept.insert(t);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // Of each shape of a type, and of the type as a whole, whether an occurrence of an
        // instance's type in it is the entity's.
        let mut theirs: BTreeMap<(DefId, usize, DefId), bool> = BTreeMap::new();
        let mut anywhere: BTreeMap<(DefId, DefId), bool> = BTreeMap::new();
        for &(at, index, held, args) in &sites {
            if let Some(wanted) = want.get(&held) {
                let one = !matches!(self.given(at, held, args, wanted), Given::No);
                *theirs.entry((at, index, held)).or_insert(false) |= one;
                *anywhere.entry((at, held)).or_insert(false) |= one;
            }
        }
        holdings
            .iter()
            .enumerate()
            .map(|(at, held)| {
                held.iter()
                    .filter_map(|h| {
                        if !want.contains_key(&h.held) {
                            return Some(h.clone());
                        }
                        match h.field {
                            Some(field) => (theirs.get(&(at, field, h.held)) != Some(&false))
                                .then(|| h.clone()),
                            None => {
                                let within: BTreeSet<DefId> = h
                                    .within
                                    .iter()
                                    .copied()
                                    .filter(|&w| anywhere.get(&(w, h.held)) != Some(&false))
                                    .collect();
                                (h.within.is_empty() || !within.is_empty()).then(|| Holding {
                                    within,
                                    ..h.clone()
                                })
                            }
                        }
                    })
                    .collect()
            })
            .collect()
    }

    /// The generic types `shape`, written in `at`, names where it keeps them (not behind a
    /// borrow or a pointer), each with the arguments written to it.
    fn occurrences<'s>(&self, at: DefId, shape: &'s Shape, out: &mut Vec<(DefId, &'s [Shape])>) {
        match shape {
            Shape::Path(segments) => {
                let def = &self.defs[at];
                let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
                    return;
                };
                let param = def.params.iter().any(|p| p.name == first.ident);
                if !param && first.ident != QUALIFIED {
                    let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
                    for id in self.resolve_at(&def.krate, &def.module, &idents) {
                        if self.defs[id]
                            .params
                            .iter()
                            .any(|p| p.kind == ParamKind::Type)
                        {
                            out.push((id, &last.args));
                        }
                    }
                }
                for arg in segments.iter().flat_map(|s| &s.args) {
                    self.occurrences(at, arg, out);
                }
            }
            Shape::Array(elem) | Shape::Slice(elem) => self.occurrences(at, elem, out),
            Shape::Tuple(elems) => {
                for elem in elems {
                    self.occurrences(at, elem, out);
                }
            }
            Shape::Ref { .. } | Shape::Ptr(_) | Shape::FnPtr | Shape::Opaque => {}
        }
    }

    /// Whether `args`, written in `at` to `held`, give it the types `wanted` asks of its
    /// parameters: no, yes, or where `at`'s own parameters are given those types.
    fn given(
        &self,
        at: DefId,
        held: DefId,
        args: &[Shape],
        wanted: &[Option<BTreeSet<DefId>>],
    ) -> Given {
        let mut when: Vec<(usize, BTreeSet<DefId>)> = Vec::new();
        for (param, arg) in self.params_given(held, args) {
            let Some(types) = wanted.get(param).and_then(Option::as_ref) else {
                continue;
            };
            if let Shape::Path(segments) = arg {
                if let [only] = segments.as_slice() {
                    if let Some(own) = self.defs[at]
                        .params
                        .iter()
                        .position(|p| p.kind == ParamKind::Type && p.name == only.ident)
                    {
                        when.push((own, types.clone()));
                        continue;
                    }
                }
            }
            let named = self.argument_types(at, arg, 0);
            if !named.is_empty() && named.is_disjoint(types) {
                return Given::No;
            }
        }
        if when.is_empty() {
            Given::Yes
        } else {
            Given::When(when)
        }
    }

    /// The types an argument written in `at` names, through the aliases it names; none where it
    /// names no type of the graph.
    fn argument_types(&self, at: DefId, arg: &Shape, depth: usize) -> BTreeSet<DefId> {
        let Shape::Path(segments) = arg else {
            return BTreeSet::new();
        };
        if depth > ALIAS_DEPTH || segments.first().is_some_and(|s| s.ident == QUALIFIED) {
            return BTreeSet::new();
        }
        let def = &self.defs[at];
        let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
        let mut out = BTreeSet::new();
        for id in self.resolve_at(&def.krate, &def.module, &idents) {
            match &self.defs[id].alias {
                Some(shape) if self.defs[id].kind == DefKind::Alias && !self.defs[id].of_impl => {
                    out.extend(self.argument_types(id, shape, depth + 1));
                }
                _ => {
                    out.insert(id);
                }
            }
        }
        out
    }

    fn manifests(corpus: &Corpus) -> Result<BTreeMap<String, CrateFacts>, String> {
        let workspace_deps: Option<toml::Table> = corpus
            .toml(WORKSPACE_MANIFEST)
            .map_err(|e| e.to_string())?
            .and_then(|root| table(root.get("workspace")))
            .and_then(|ws| table(ws.get("dependencies")))
            .cloned();
        let mut facts: BTreeMap<String, CrateFacts> = BTreeMap::new();
        let mut renames: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for path in corpus.under("crates") {
            let parts: Vec<&str> = path.split('/').collect();
            let [_, dir, "Cargo.toml"] = parts[..] else {
                continue;
            };
            let Some(manifest) = corpus.toml(&path).map_err(|e| e.to_string())? else {
                continue;
            };
            let package = text(table(manifest.get("package")).and_then(|p| p.get("name")))
                .unwrap_or(dir)
                .to_string();
            let lib_table = table(manifest.get("lib"));
            let root = match text(lib_table.and_then(|l| l.get("path"))) {
                Some(written) => Some(format!("crates/{dir}/{written}")),
                None => [
                    format!("crates/{dir}/src/lib.rs"),
                    format!("crates/{dir}/src/main.rs"),
                ]
                .into_iter()
                .find(|candidate| corpus.file(candidate).is_some()),
            };
            let mut named: BTreeMap<String, String> = BTreeMap::new();
            for deps in dependency_tables(manifest) {
                for (name, spec) in deps {
                    let spec = spec.as_table();
                    let from_workspace = spec
                        .and_then(|s| s.get("workspace"))
                        .and_then(toml::Value::as_bool)
                        .unwrap_or(false);
                    let renamed = text(spec.and_then(|s| s.get("package"))).or_else(|| {
                        from_workspace
                            .then(|| {
                                workspace_deps
                                    .as_ref()
                                    .and_then(|ws| table(ws.get(name)))
                                    .and_then(|w| text(w.get("package")))
                            })
                            .flatten()
                    });
                    named.insert(name.replace('-', "_"), renamed.unwrap_or(name).to_string());
                }
            }
            renames.insert(dir.to_string(), named);
            facts.insert(
                dir.to_string(),
                CrateFacts {
                    package,
                    root,
                    deps: BTreeMap::new(),
                },
            );
        }
        let by_package: BTreeMap<String, String> = facts
            .iter()
            .map(|(dir, f)| (f.package.clone(), dir.clone()))
            .collect();
        for (dir, named) in renames {
            let deps = named
                .into_iter()
                .filter_map(|(ident, package)| by_package.get(&package).map(|d| (ident, d.clone())))
                .collect();
            if let Some(f) = facts.get_mut(&dir) {
                f.deps = deps;
            }
        }
        Ok(facts)
    }

    fn module_mut(&mut self, krate: &str, module: Vec<String>) -> &mut Module {
        self.modules.entry((krate.to_string(), module)).or_default()
    }

    fn read_crate(&mut self, corpus: &Corpus, dir: &str) -> Result<(), String> {
        let Some(root) = self.crates.get(dir).and_then(|f| f.root.clone()) else {
            return Ok(());
        };
        let mut queue: Vec<(String, Vec<String>, Vec<Cfg>)> = vec![(root, Vec::new(), Vec::new())];
        let mut seen: HashSet<String> = HashSet::new();
        while let Some((path, module, mut under)) = queue.pop() {
            if !seen.insert(path.clone()) {
                continue;
            }
            let Some(file) = corpus.file(&path) else {
                continue;
            };
            self.files
                .insert(path.clone(), (dir.to_string(), module.clone()));
            let shapes = file.shapes().map_err(|e| e.to_string())?;
            let syntax = file.syntax().map_err(|e| e.to_string())?;
            under.extend(shapes.file_cfg.iter().cloned());
            self.module_mut(dir, module.clone());
            for inline in &shapes.mods {
                let parent = joined(&module, &inline.inline);
                let mut child = parent.clone();
                child.push(inline.name.clone());
                self.module_mut(dir, parent)
                    .children
                    .insert(inline.name.clone());
                self.module_mut(dir, child);
            }
            for used in shapes.uses.iter().filter(|u| !u.in_fn) {
                let at = joined(&module, &used.inline);
                let entry = self.module_mut(dir, at);
                match &used.bind {
                    Some(bind) => entry
                        .uses
                        .entry(bind.clone())
                        .or_default()
                        .push(used.path.clone()),
                    None => entry.globs.push(used.path.clone()),
                }
            }
            let mut fields: HashMap<(Vec<String>, String), Vec<Field>> = HashMap::new();
            for site in &shapes.sites {
                if site.in_fn || site.kind == crate::shapes::SiteKind::Static {
                    continue;
                }
                let (base, variant) = match site.item.split_once("::") {
                    Some((base, variant)) => (base.to_string(), Some(variant)),
                    None => (site.item.clone(), None),
                };
                let name = match variant {
                    Some(variant) => format!("{variant}.{}", site.field),
                    None => site.field.clone(),
                };
                let line = file.line_of(site.at).map_err(|e| e.to_string())?;
                fields
                    .entry((site.inline.clone(), base))
                    .or_default()
                    .push(Field {
                        name,
                        shape: site.shape.clone(),
                        line,
                        cfg: site.cfg.clone(),
                    });
            }
            for def in shapes.defs.iter().filter(|d| !d.in_fn) {
                let at = joined(&module, &def.inline);
                let copy = def.derives_copy
                    || shapes
                        .copy_impls
                        .iter()
                        .any(|c| c.inline == def.inline && c.name == def.name);
                let id = self.defs.len();
                self.defs.push(Def {
                    krate: dir.to_string(),
                    module: at.clone(),
                    file: path.clone(),
                    line: file.line_of(def.at).map_err(|e| e.to_string())?,
                    name: def.name.clone(),
                    kind: def.kind,
                    params: def.params.clone(),
                    copy,
                    transparent: def.transparent,
                    cfg: under.iter().chain(&def.cfg).cloned().collect(),
                    released: Vec::new(),
                    cloned: def.derives_clone
                        || shapes
                            .clone_impls
                            .iter()
                            .any(|c| c.inline == def.inline && c.name == def.name),
                    alias: def.alias.clone(),
                    fields: fields
                        .get(&(def.inline.clone(), def.name.clone()))
                        .cloned()
                        .unwrap_or_default(),
                    of_impl: false,
                    impl_params: Vec::new(),
                    impl_self: None,
                    of_trait: None,
                    supertraits: def.supertraits.clone(),
                });
                self.module_mut(dir, at)
                    .defs
                    .entry(def.name.clone())
                    .or_default()
                    .push(id);
            }
            for assoc in shapes.assoc_types.iter().filter(|a| !a.in_fn) {
                let self_name = assoc.self_shape.last().map_or("_", |s| s.ident.as_str());
                self.defs.push(Def {
                    krate: dir.to_string(),
                    module: joined(&module, &assoc.inline),
                    file: path.clone(),
                    line: file.line_of(assoc.at).map_err(|e| e.to_string())?,
                    name: format!("<{self_name} as {}>::{}", assoc.trait_name, assoc.name),
                    kind: DefKind::Alias,
                    params: assoc.params.clone(),
                    copy: false,
                    transparent: false,
                    cfg: under.clone(),
                    released: Vec::new(),
                    cloned: false,
                    alias: Some(assoc.shape.clone()),
                    fields: Vec::new(),
                    of_impl: true,
                    impl_params: assoc.impl_params.clone(),
                    impl_self: Some(assoc.self_shape.clone()),
                    of_trait: Some(assoc.trait_name.clone()),
                    supertraits: Vec::new(),
                });
            }
            for decl in syntax.mod_decls() {
                if decl.test_only {
                    continue;
                }
                let parent = joined(&module, &decl.inline);
                let mut child = parent.clone();
                child.push(decl.name.clone());
                self.module_mut(dir, parent)
                    .children
                    .insert(decl.name.clone());
                if let Some(file) = modules::resolve(corpus, &path, decl) {
                    let under = under.iter().chain(&decl.cfg).cloned().collect();
                    queue.push((file, child, under));
                }
            }
        }
        Ok(())
    }

    /// Mark the fields each type's `Drop` gives back: those it reads that reach a call of
    /// [`RELEASES`], or of a function that passes a parameter to one, to a fixpoint over the
    /// functions of the crates read, by name.
    fn read_releases(&mut self, corpus: &Corpus) -> Result<(), String> {
        let mut functions: Vec<(String, Vec<String>, &crate::shapes::Function)> = Vec::new();
        for (path, (dir, module)) in &self.files {
            let Some(file) = corpus.file(path) else {
                continue;
            };
            let shapes = file.shapes().map_err(|e| e.to_string())?;
            for function in &shapes.functions {
                functions.push((dir.clone(), module.clone(), function));
            }
        }
        let mut releases: BTreeSet<String> = RELEASES.iter().map(|s| s.to_string()).collect();
        loop {
            let mut changed = false;
            for (_, _, function) in &functions {
                if releases.contains(&function.name) {
                    continue;
                }
                let param = |read: &Read| match read {
                    Read::Name(name) if function.param_names.contains(name) => Some(()),
                    _ => None,
                };
                if !function
                    .flow
                    .reaching(param, |callee| releases.contains(callee))
                    .is_empty()
                {
                    releases.insert(function.name.clone());
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut marked: Vec<(DefId, BTreeSet<String>)> = Vec::new();
        for (dir, module, function) in &functions {
            let Container::Impl {
                self_ty: Shape::Path(segments),
                implements: Some(Shape::Path(implements)),
            } = &function.container
            else {
                continue;
            };
            let is_drop = implements.last().is_some_and(|s| s.ident == "Drop");
            let Some(last) = segments
                .last()
                .filter(|_| is_drop && function.name == "drop")
            else {
                continue;
            };
            let field = |read: &Read| match read {
                Read::SelfField(name) => Some(name.clone()),
                Read::Name(_) => None,
            };
            let released = function
                .flow
                .reaching(field, |callee| releases.contains(callee));
            if released.is_empty() {
                continue;
            }
            let at = (dir.clone(), joined(module, &function.inline));
            let ids = self
                .modules
                .get(&at)
                .and_then(|m| m.defs.get(&last.ident))
                .cloned()
                .unwrap_or_default();
            for id in ids {
                marked.push((id, released.clone()));
            }
        }
        for (id, released) in marked {
            self.defs[id].released.extend(released);
        }
        Ok(())
    }

    /// File each impl's associated type under the type the impl is for, through its aliases: an
    /// impl for a generic parameter (`impl<T> Trait for T`) is for no type a path names.
    fn place_assocs(&mut self) {
        for id in 0..self.defs.len() {
            let def = &self.defs[id];
            let Some(Shape::Path(segments)) = &def.impl_self else {
                continue;
            };
            let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
            let found = self.resolve_at(&def.krate, &def.module, &idents);
            let name = def.name.rsplit("::").next().unwrap_or_default().to_string();
            for target in self.concrete(found, 0) {
                self.assocs
                    .entry((target, name.clone()))
                    .or_default()
                    .push(id);
            }
        }
    }

    /// `ids` with each alias a path names read through to the types it stands for.
    fn concrete(&self, ids: Vec<DefId>, depth: usize) -> Vec<DefId> {
        let mut out = Vec::new();
        for id in ids {
            let def = &self.defs[id];
            match (&def.alias, def.of_impl) {
                (Some(Shape::Path(segments)), false) if depth < 8 => {
                    let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
                    let through = self.resolve_at(&def.krate, &def.module, &idents);
                    out.extend(self.concrete(through, depth + 1));
                }
                (Some(_), false) => {}
                _ => out.push(id),
            }
        }
        out
    }

    /// The associated types named `name` the impls for `id` give.
    pub fn assoc_of(&self, id: DefId, name: &str) -> &[DefId] {
        self.assocs
            .get(&(id, name.to_string()))
            .map_or(&[], Vec::as_slice)
    }

    /// The types `segments` names where they are written in the module `module` of the crate
    /// `krate`; none for a name outside the workspace.
    pub fn resolve_at(&self, krate: &str, module: &[String], segments: &[String]) -> Vec<DefId> {
        let Some((last, init)) = segments.split_last() else {
            return Vec::new();
        };
        if segments.first().is_some_and(|s| s == QUALIFIED) {
            return Vec::new();
        }
        let mut asked = Asked::new();
        let mut found = if init.is_empty() {
            self.lookup(krate, module, last, &mut asked)
        } else {
            match self.module_of(krate, module, init, &mut asked) {
                Some((k, m)) => self.lookup(&k, &m, last, &mut asked),
                None => Vec::new(),
            }
        };
        found.sort_unstable();
        found.dedup();
        found
    }

    /// The types a name of the module names: its own, what a `use` of it binds, what a glob of
    /// it brings.
    fn lookup(&self, krate: &str, module: &[String], name: &str, asked: &mut Asked) -> Vec<DefId> {
        let key = (krate.to_string(), module.to_vec(), name.to_string());
        if !asked.insert(key.clone()) {
            return Vec::new();
        }
        let found = self.lookup_within(krate, module, name, asked);
        asked.remove(&key);
        found
    }

    fn lookup_within(
        &self,
        krate: &str,
        module: &[String],
        name: &str,
        asked: &mut Asked,
    ) -> Vec<DefId> {
        let Some(here) = self.modules.get(&(krate.to_string(), module.to_vec())) else {
            return Vec::new();
        };
        if let Some(ids) = here.defs.get(name) {
            return ids.clone();
        }
        let mut out = Vec::new();
        if let Some(paths) = here.uses.get(name) {
            for path in paths {
                if let Some((last, init)) = path.split_last() {
                    if init.is_empty() {
                        continue;
                    }
                    if let Some((k, m)) = self.module_of(krate, module, init, asked) {
                        out.extend(self.lookup(&k, &m, last, asked));
                    }
                }
            }
            if !out.is_empty() {
                return out;
            }
        }
        for glob in &here.globs {
            if let Some((k, m)) = self.module_of(krate, module, glob, asked) {
                out.extend(self.lookup(&k, &m, name, asked));
            }
        }
        out
    }

    /// The crate a name of `krate`'s code names: a dependency by the name the manifest gives it.
    fn crate_named(&self, krate: &str, ident: &str) -> Option<String> {
        self.crates.get(krate)?.deps.get(ident).cloned()
    }

    /// The module `path` names, written in `module` of `krate`.
    fn module_of(
        &self,
        krate: &str,
        module: &[String],
        path: &[String],
        asked: &mut Asked,
    ) -> Option<ModKey> {
        let (first, mut rest) = path.split_first()?;
        let (mut k, mut m): ModKey = match first.as_str() {
            "::" => {
                let (name, after) = rest.split_first()?;
                rest = after;
                (self.crate_named(krate, name)?, Vec::new())
            }
            "crate" => (krate.to_string(), Vec::new()),
            "self" => (krate.to_string(), module.to_vec()),
            "super" => {
                let mut m = module.to_vec();
                m.pop()?;
                while rest.first().is_some_and(|s| s == "super") {
                    m.pop()?;
                    rest = &rest[1..];
                }
                (krate.to_string(), m)
            }
            _ => match self.child(krate, module, first, asked) {
                Some(found) => found,
                None => (self.crate_named(krate, first)?, Vec::new()),
            },
        };
        for segment in rest {
            (k, m) = self.child(&k, &m, segment, asked)?;
        }
        Some((k, m))
    }

    /// The module a name of `module` names: a child, or a module a `use` or a glob of it brings.
    fn child(
        &self,
        krate: &str,
        module: &[String],
        name: &str,
        asked: &mut Asked,
    ) -> Option<ModKey> {
        let key = (krate.to_string(), module.to_vec(), format!("mod {name}"));
        if !asked.insert(key.clone()) {
            return None;
        }
        let found = self.child_within(krate, module, name, asked);
        asked.remove(&key);
        found
    }

    fn child_within(
        &self,
        krate: &str,
        module: &[String],
        name: &str,
        asked: &mut Asked,
    ) -> Option<ModKey> {
        let here = self.modules.get(&(krate.to_string(), module.to_vec()))?;
        if here.children.contains(name) {
            let mut child = module.to_vec();
            child.push(name.to_string());
            return Some((krate.to_string(), child));
        }
        if let Some(paths) = here.uses.get(name) {
            for path in paths {
                if let Some(found) = self.module_of(krate, module, path, asked) {
                    return Some(found);
                }
            }
        }
        for glob in &here.globs {
            if let Some((k, m)) = self.module_of(krate, module, glob, asked) {
                if let Some(found) = self.child(&k, &m, name, asked) {
                    return Some(found);
                }
            }
        }
        None
    }

    /// What every field of every type holds, each type once for each field and mode, and what
    /// each generic type holds of the arguments its users give it (a holding of no field). A
    /// parameter's argument kept in a collection of a type's own is held by that type, unless it is
    /// one of `stores` (a row store: what it keeps, its user keeps) or an alias; one kept by value
    /// (a wrapper's) and every other is held by the field that gives it.
    pub fn holdings(&self, stores: &BTreeSet<DefId>) -> Vec<Vec<Holding>> {
        let mut walker = Walker {
            graph: self,
            stores,
            // How each type's fields use each of its parameters, to a fixpoint.
            uses: self
                .defs
                .iter()
                .map(|d| vec![Vec::new(); d.params.len()])
                .collect(),
            cache: HashMap::new(),
            owner: 0,
            out: Walk::default(),
            depth: 0,
            expanding: Vec::new(),
            bindings: Vec::new(),
            detached: false,
            owning: false,
            via: None,
        };
        // A type with no parameter of its own has no use to find, and an alias that names a whole
        // engine with its policies is the longest walk of all: only the last walk asks them.
        let generic: Vec<DefId> = (0..self.defs.len())
            .filter(|&id| !self.defs[id].params.is_empty())
            .collect();
        loop {
            let mut changed = false;
            for &id in &generic {
                walker.owner = id;
                walker.out = Walk::default();
                for (field, shape) in self.shapes_of(id).enumerate() {
                    walker.owning = self.gives_back(id, field);
                    walker.walk(id, shape, Mode::Value, None);
                }
                for (param, used) in std::mem::take(&mut walker.out.uses) {
                    let known = &mut walker.uses[id][param];
                    if !known.contains(&used) {
                        known.push(used);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        let _ = self.kept.set(
            walker
                .uses
                .iter()
                .map(|params| params.iter().map(|uses| !uses.is_empty()).collect())
                .collect(),
        );
        let mut out: Vec<Vec<Holding>> = vec![Vec::new(); self.defs.len()];
        let mut add = |at: DefId, holding: Holding| {
            let same = out[at].iter_mut().find(|h| {
                (h.field, h.held, h.mode, &h.via)
                    == (holding.field, holding.held, holding.mode, &holding.via)
            });
            match same {
                Some(same) => same.within.extend(holding.within),
                None => out[at].push(holding),
            }
        };
        for id in 0..self.defs.len() {
            walker.owner = id;
            for (field, shape) in self.shapes_of(id).enumerate() {
                walker.out = Walk::default();
                walker.owning = self.gives_back(id, field);
                walker.walk(id, shape, Mode::Value, None);
                for (held, mode) in std::mem::take(&mut walker.out.held) {
                    add(
                        id,
                        Holding {
                            field: Some(field),
                            held,
                            mode,
                            via: None,
                            within: BTreeSet::new(),
                        },
                    );
                }
                for (holder, held, mode, via) in std::mem::take(&mut walker.out.merged) {
                    add(
                        holder,
                        Holding {
                            field: None,
                            held,
                            mode,
                            via,
                            within: [id].into_iter().collect(),
                        },
                    );
                }
            }
        }
        out
    }

    /// Whether the field `index` of `id` is one its `Drop` gives back, and none of its clones
    /// shares it.
    fn gives_back(&self, id: DefId, index: usize) -> bool {
        let def = &self.defs[id];
        !def.cloned
            && def
                .fields
                .get(index)
                .is_some_and(|f| def.released.contains(&f.name))
    }

    /// The shapes a type's storage is written with: its fields', an alias's own.
    fn shapes_of(&self, id: DefId) -> impl Iterator<Item = &Shape> {
        let def = &self.defs[id];
        def.fields.iter().map(|f| &f.shape).chain(def.alias.iter())
    }

    /// The types that hold the state of an entity, by the rule of `fact_owner_gate`'s entities,
    /// `seeds` being its state and `owner` the types of the one place that is to keep it. A
    /// RECORD is a seed, or a type a field of which holds a record by value; a TABLE is a type a
    /// field of which holds a record or a table in a collection. The holders are the records, the
    /// tables and the owner's types. An id that names one of it, alone or in a collection, is a
    /// handle and holds nothing, and so is a borrow (`&`, `&mut`, a pointer); a type that holds a
    /// table by value only keeps it, as a session keeps its tables, and is neither. The owner's
    /// types hold the state and spread it to none. Its outermost types (none of its types holds
    /// them) are PLACED, not held ([`TypeGraph::placements`]); an outermost type kept in a
    /// collection is a row, and one of those held by value elsewhere is a record kept twice, as is
    /// any of the owner's inner types. Each holder is given with why: the field and what it holds.
    /// An alias is none: it is a name of what it stands for, read through.
    pub fn holders(
        &self,
        holdings: &[Vec<Holding>],
        seeds: &BTreeSet<DefId>,
        owner: &BTreeSet<DefId>,
    ) -> BTreeMap<DefId, String> {
        let (tops, rows) = self.tops(holdings, owner);
        let placed: BTreeSet<DefId> = tops.difference(&rows).copied().collect();
        let mut why: BTreeMap<DefId, String> = seeds
            .iter()
            .map(|&s| (s, "its state".to_string()))
            .collect();
        for &o in owner {
            why.entry(o).or_insert_with(|| "its owner".to_string());
        }
        let inner: BTreeSet<DefId> = owner.difference(&tops).copied().collect();
        let mut records: BTreeSet<DefId> = seeds
            .union(&inner)
            .copied()
            .chain(rows.iter().copied())
            .collect();
        loop {
            let mut changed = false;
            for (id, held) in holdings.iter().enumerate() {
                if records.contains(&id) || owner.contains(&id) {
                    continue;
                }
                if let Some(h) = held.iter().find(|h| {
                    h.mode == Mode::Value && records.contains(&h.held) && !placed.contains(&h.held)
                }) {
                    records.insert(id);
                    why.insert(id, self.because(id, h, "by value"));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        let mut tables: BTreeSet<DefId> = BTreeSet::new();
        loop {
            let mut changed = false;
            for (id, held) in holdings.iter().enumerate() {
                if records.contains(&id) || tables.contains(&id) || owner.contains(&id) {
                    continue;
                }
                if let Some(h) = held.iter().find(|h| {
                    h.mode == Mode::Collection
                        && !tops.contains(&h.held)
                        && (records.contains(&h.held) || tables.contains(&h.held))
                }) {
                    tables.insert(id);
                    why.insert(id, self.because(id, h, "in a collection"));
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        why.into_iter()
            .filter(|(id, _)| self.defs[*id].kind != DefKind::Alias)
            .collect()
    }

    /// The owner's outermost types, those none of its types holds, with an alias that stands for
    /// one; and those of them some type keeps in a collection, its rows.
    fn tops(
        &self,
        holdings: &[Vec<Holding>],
        owner: &BTreeSet<DefId>,
    ) -> (BTreeSet<DefId>, BTreeSet<DefId>) {
        let inner: BTreeSet<DefId> = owner
            .iter()
            .flat_map(|&o| holdings[o].iter().map(|h| h.held))
            .filter(|h| owner.contains(h))
            .collect();
        let mut tops: BTreeSet<DefId> = owner.difference(&inner).copied().collect();
        // An alias that stands for an outermost type is that type under its name.
        loop {
            let named: Vec<DefId> = holdings
                .iter()
                .enumerate()
                .filter(|(id, held)| {
                    self.defs[*id].kind == DefKind::Alias
                        && !tops.contains(id)
                        && held
                            .iter()
                            .any(|h| h.mode == Mode::Value && tops.contains(&h.held))
                })
                .map(|(id, _)| id)
                .collect();
            if named.is_empty() {
                break;
            }
            tops.extend(named);
        }
        let rows = holdings
            .iter()
            .flatten()
            .filter(|h| h.mode == Mode::Collection && tops.contains(&h.held))
            .map(|h| h.held)
            .collect();
        (tops, rows)
    }

    /// Where the owner of an entity is placed: each field, of a type that is none of `owner`'s,
    /// that holds one of its outermost types by value, or one of its rows in a collection (the
    /// table of them), by the type and the field's index; or a generic table that keeps the rows
    /// its user gives it (`SlotRows<WriteFilterRow, N>`), by the type and no field. One place is
    /// the entity's; a second is its state kept twice.
    pub fn placements(&self, holdings: &[Vec<Holding>], owner: &BTreeSet<DefId>) -> Vec<Placement> {
        let (tops, rows) = self.tops(holdings, owner);
        let lent = self.lent_layouts();
        let mut out: Vec<Placement> = Vec::new();
        for (id, held) in holdings.iter().enumerate() {
            // A transparent type is the owner under another name, read through its place.
            if owner.contains(&id)
                || self.defs[id].kind == DefKind::Alias
                || self.defs[id].transparent
            {
                continue;
            }
            for h in held {
                let places = match h.mode {
                    Mode::Value => tops.contains(&h.held) && !rows.contains(&h.held),
                    Mode::Collection => rows.contains(&h.held),
                };
                // A generic type holds by value only what a field of its own names, so what it
                // holds of no field is kept in its own collection.
                if !places {
                    continue;
                }
                let at = match out.iter().position(|p| p.at == id && p.field == h.field) {
                    Some(at) => at,
                    None => {
                        out.push(Placement {
                            at: id,
                            field: h.field,
                            via: BTreeSet::new(),
                            held: BTreeSet::new(),
                            lent: BTreeSet::new(),
                            within: BTreeSet::new(),
                        });
                        out.len() - 1
                    }
                };
                out[at].via.extend(h.via.iter().cloned());
                out[at].held.insert(h.held);
                if h.field.is_none() {
                    out[at].within.extend(h.within.iter().copied());
                }
                // A field of a layout lies in it; a generic table, in the layout whose field
                // named it.
                let layouts: Vec<DefId> = match h.field {
                    Some(_) => vec![id],
                    None => h.within.iter().copied().collect(),
                };
                for layout in layouts {
                    if let Some(through) = lent.get(&layout) {
                        out[at].lent.extend(through.iter().cloned());
                    }
                }
            }
        }
        out
    }

    /// Of each of `placements`, whether it is a part of another place rather than a place of its
    /// own. A place is the owner's where the rows it keeps are found only in the owner's types:
    /// a generic table whose rows are found (`Placement::within`) in a type of the owner, an alias
    /// or a transparent view that stands for one, or a layout of rows one lends through its handle
    /// (`TypeGraph::lent_layouts`); a field of such a layout. It lies in a place whose field keeps
    /// that type of the owner by value, or, for a table, keeps the table itself by value and is
    /// among the types its rows are found in; a type that finds them and is none of those stays a
    /// place of its own, as does one where every type it is found in is of no build (`linked`).
    /// With no such place it lies in the owner, as one place. The chain names the way down: the
    /// place's field, the owner's type, the layout it lends, the place.
    pub fn nesting(
        &self,
        holdings: &[Vec<Holding>],
        owner: &BTreeSet<DefId>,
        placements: &[Placement],
        linked: &dyn Fn(DefId) -> bool,
    ) -> Vec<Option<Nest>> {
        let lent = self.lent_layouts();
        let keeps =
            |at: DefId, field: usize, held: DefId| keeps_by_value(holdings, at, field, held);
        // The owner's types each alias stands for by value, through the aliases it names, to a
        // fixpoint (`App` for an associated type that is `SessionTables`); and each
        // `#[repr(transparent)]` view, which is its one field under another name (`OwnTokens`).
        let mut stands: BTreeMap<DefId, BTreeSet<DefId>> = BTreeMap::new();
        loop {
            let mut changed = false;
            for (id, def) in self.defs.iter().enumerate() {
                let view = def.transparent && def.kind != DefKind::Alias;
                if def.kind != DefKind::Alias && !view {
                    continue;
                }
                for h in holdings[id]
                    .iter()
                    .filter(|h| h.mode == Mode::Value && (!view || h.field.is_some()))
                {
                    let found: Vec<DefId> = if owner.contains(&h.held) {
                        vec![h.held]
                    } else {
                        stands.get(&h.held).into_iter().flatten().copied().collect()
                    };
                    for root in found {
                        changed |= stands.entry(id).or_default().insert(root);
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // Whether a field keeps the owner's type by value, itself or under an alias.
        let keeps_root = |at: DefId, field: usize, root: DefId| {
            keeps(at, field, root)
                || holdings[at].iter().any(|h| {
                    h.field == Some(field)
                        && h.mode == Mode::Value
                        && stands
                            .get(&h.held)
                            .is_some_and(|roots| roots.contains(&root))
                })
        };
        // The owner's types `w` stands for, each with the layout it lends where `w` is one.
        let roots = |w: DefId| -> Vec<Root> {
            if owner.contains(&w) {
                return vec![(w, None)];
            }
            let mut out: Vec<Root> = stands
                .get(&w)
                .into_iter()
                .flatten()
                .map(|&root| (root, None))
                .collect();
            for via in lent.get(&w).into_iter().flatten() {
                if owner.contains(&via.at) {
                    out.push((via.at, Some(w)));
                }
            }
            out
        };
        let short = |place: &Placement| {
            let def = &self.defs[place.at];
            match place.field {
                Some(field) => format!("{}.{}", def.name, def.fields[field].name),
                None => def.name.clone(),
            }
        };
        let down = |root: DefId, layout: Option<DefId>| {
            let mut steps = vec![self.defs[root].name.clone()];
            if let Some(layout) = layout {
                steps.push(format!("{} lent", self.defs[layout].name));
            }
            steps
        };
        placements
            .iter()
            .enumerate()
            .map(|(at, place)| {
                let sites: Vec<DefId> = match place.field {
                    None => place
                        .within
                        .iter()
                        .copied()
                        .filter(|&w| linked(w))
                        .collect(),
                    Some(_) if lent.contains_key(&place.at) => vec![place.at],
                    Some(_) => return None,
                };
                if sites.is_empty() {
                    return None;
                }
                let rooted: Vec<Root> = sites.iter().flat_map(|&w| roots(w)).collect();
                // Each place that keeps it, with the owner's type and layout it keeps it through
                // (none where it keeps the table itself).
                let outers: Vec<(usize, Option<Root>)> = placements
                    .iter()
                    .enumerate()
                    .filter(|(index, outer)| *index != at && !lent.contains_key(&outer.at))
                    .filter_map(|(index, outer)| {
                        let field = outer.field?;
                        if let Some(&root) =
                            rooted.iter().find(|(r, _)| keeps_root(outer.at, field, *r))
                        {
                            return Some((index, Some(root)));
                        }
                        // A type the table's rows are found in, whose field keeps the table or
                        // the owner by value.
                        if place.field.is_some() || !place.within.contains(&outer.at) {
                            return None;
                        }
                        if let Some(&root) = owner.iter().find(|&&r| keeps_root(outer.at, field, r))
                        {
                            return Some((index, Some((root, None))));
                        }
                        keeps(outer.at, field, place.at).then_some((index, None))
                    })
                    .collect();
                let covered = |w: DefId| {
                    !roots(w).is_empty()
                        || outers.iter().any(|&(index, _)| {
                            let outer = &placements[index];
                            outer.at == w || outer.field.is_some_and(|f| keeps(outer.at, f, w))
                        })
                };
                if !sites.iter().all(|&w| covered(w)) {
                    return None;
                }
                match outers.first() {
                    Some(&(index, through)) => {
                        let mut chain = vec![short(&placements[index])];
                        if let Some((root, layout)) = through {
                            chain.extend(down(root, layout));
                        }
                        chain.push(short(place));
                        Some(Nest {
                            outer: Outer::Place(index),
                            chain,
                        })
                    }
                    None => rooted.first().map(|&(root, layout)| {
                        let mut chain = down(root, layout);
                        chain.push(short(place));
                        Nest {
                            outer: Outer::Owner(root),
                            chain,
                        }
                    }),
                }
            })
            .collect()
    }

    /// The layouts of lent rows: each type a field names only as an argument of an associated
    /// type of its own type's parameter (`rows: P::Lend<SessionRows<F, P>>`) that every impl
    /// answers with a type that keeps none of its arguments (a unit, or a handle such as
    /// `SetHandle`). No field keeps one by value: its tables lie in the memory the handle names,
    /// lent by the policy. Each with the associated types it is named through.
    pub fn lent_layouts(&self) -> BTreeMap<DefId, BTreeSet<Via>> {
        let mut out: BTreeMap<DefId, BTreeSet<Via>> = BTreeMap::new();
        let Some(kept) = self.kept.get() else {
            return out;
        };
        for (at, def) in self.defs.iter().enumerate() {
            if def.kind == DefKind::Alias {
                continue;
            }
            for field in &def.fields {
                let Shape::Path(segments) = &field.shape else {
                    continue;
                };
                let [param, assoc] = segments.as_slice() else {
                    continue;
                };
                if !def
                    .params
                    .iter()
                    .any(|p| p.kind == ParamKind::Type && p.name == param.ident)
                {
                    continue;
                }
                let impls: Vec<DefId> = self
                    .assocs
                    .iter()
                    .filter(|((_, name), _)| *name == assoc.ident)
                    .flat_map(|(_, ids)| ids.iter().copied())
                    .collect();
                if impls.is_empty() || impls.iter().any(|&id| kept[id].iter().any(|k| *k)) {
                    continue;
                }
                for arg in &assoc.args {
                    let Shape::Path(named) = arg else {
                        continue;
                    };
                    let idents: Vec<String> = named.iter().map(|s| s.ident.clone()).collect();
                    for layout in self.resolve_at(&def.krate, &def.module, &idents) {
                        out.entry(layout).or_default().insert(Via {
                            at,
                            assoc: assoc.ident.clone(),
                        });
                    }
                }
            }
        }
        out
    }

    /// Whether every type that gives both `given` and `lent` keeps rows through one of them at
    /// most: `given` keeping its arguments, or `lent` being more than a unit (the handle of rows
    /// it lends). Some type must give both.
    fn one_per_impl(&self, given: &str, lent: &str) -> bool {
        let Some(kept) = self.kept.get() else {
            return false;
        };
        let mut both = false;
        for ((at, name), ids) in &self.assocs {
            if name != given {
                continue;
            }
            let lends = self.assoc_of(*at, lent);
            if lends.is_empty() {
                continue;
            }
            both = true;
            let keeps = ids.iter().any(|&id| kept[id].iter().any(|k| *k));
            let lends_rows = lends.iter().any(|&id| {
                !matches!(&self.defs[id].alias, Some(Shape::Tuple(elems)) if elems.is_empty())
            });
            if keeps && lends_rows {
                return false;
            }
        }
        both
    }

    /// Whether `place` is in a build of its crate with `features` on: no `cfg` its type or its
    /// field is under is refused by them. A predicate the target decides is taken to hold, so a
    /// place is left out only where the features leave it out.
    pub fn placed_with(&self, place: &Placement, features: &BTreeSet<String>) -> bool {
        let def = &self.defs[place.at];
        let field = place.field.map(|index| &def.fields[index].cfg);
        def.cfg
            .iter()
            .chain(field.into_iter().flatten())
            .all(|predicate| predicate.holds(features) != Some(false))
    }

    /// `placements` grouped where they are one field's in every build: the generic tables one
    /// associated type gives (each impl's for its own build, as `SlotMap`'s `P::SlotColumns`),
    /// a table an associated type of a table's field gives and that table (its column, as
    /// `PeerRows`' `G::Fixed`), a table in a layout of lent rows and the table an associated
    /// type of the same policy gives the same rows where each impl keeps them in one at most (a
    /// heap policy's `SlotColumns`, a lending policy's `Lend`), and the fields of one type of
    /// one name (each under its own `cfg`: a build has one). Each
    /// group is its places, by their index, with why they are one; none for a group of one.
    pub fn placement_groups(&self, placements: &[Placement]) -> Vec<(Vec<usize>, Option<String>)> {
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        enum Key {
            Via(Via),
            Field(DefId, String),
            Table(DefId),
        }
        let tables: BTreeSet<DefId> = placements
            .iter()
            .filter(|place| place.field.is_none())
            .map(|place| place.at)
            .collect();
        let mut by_key: BTreeMap<Key, Vec<usize>> = BTreeMap::new();
        for (index, place) in placements.iter().enumerate() {
            if let Some(field) = place.field {
                let name = self.defs[place.at].fields[field].name.clone();
                by_key
                    .entry(Key::Field(place.at, name))
                    .or_default()
                    .push(index);
            }
            if place.field.is_none() {
                by_key.entry(Key::Table(place.at)).or_default().push(index);
            }
            for via in &place.via {
                by_key.entry(Key::Via(via.clone())).or_default().push(index);
                // A table an associated type of another placed table's field gives is a
                // column of that table (`PeerRows`' `G::Fixed`), one place with it.
                if via.at != place.at && tables.contains(&via.at) {
                    by_key.entry(Key::Table(via.at)).or_default().push(index);
                }
            }
        }
        let mut group: Vec<usize> = (0..placements.len()).collect();
        fn root(group: &mut [usize], at: usize) -> usize {
            let mut at = at;
            while group[at] != at {
                group[at] = group[group[at]];
                at = group[at];
            }
            at
        }
        // A table that lies in a layout of lent rows and one an associated type of the same
        // policy gives, keeping the same rows: each impl keeps them in one at most (the heap
        // policy's columns, or the rows its set lends), so they are the one table's.
        let mut lent: Vec<(usize, usize, String)> = Vec::new();
        for (i, a) in placements.iter().enumerate() {
            for through in &a.lent {
                for (j, b) in placements.iter().enumerate() {
                    if i == j || a.held.is_disjoint(&b.held) {
                        continue;
                    }
                    for given in &b.via {
                        if given.assoc != through.assoc
                            && self.one_per_impl(&given.assoc, &through.assoc)
                        {
                            lent.push((
                                i,
                                j,
                                format!(
                                    "{} of {} or the rows {} of {} lends, one per impl",
                                    given.assoc,
                                    self.defs[given.at].key(),
                                    through.assoc,
                                    self.defs[through.at].key()
                                ),
                            ));
                        }
                    }
                }
            }
        }
        for members in by_key.values() {
            for pair in members.windows(2) {
                let (a, b) = (root(&mut group, pair[0]), root(&mut group, pair[1]));
                group[a.max(b)] = a.min(b);
            }
        }
        for (i, j, _) in &lent {
            let (a, b) = (root(&mut group, *i), root(&mut group, *j));
            group[a.max(b)] = a.min(b);
        }
        let mut out: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for index in 0..placements.len() {
            let at = root(&mut group, index);
            out.entry(at).or_default().push(index);
        }
        out.into_values()
            .map(|members| {
                let mut why: Vec<String> = by_key
                    .iter()
                    .filter(|(_, m)| m.len() > 1 && members.contains(&m[0]))
                    .map(|(key, _)| match key {
                        Key::Via(via) => {
                            format!("{} of {}", via.assoc, self.defs[via.at].key())
                        }
                        Key::Field(at, name) => {
                            format!("{}.{} under exclusive cfgs", self.defs[*at].key(), name)
                        }
                        Key::Table(at) => format!("columns of {}", self.defs[*at].key()),
                    })
                    .collect();
                for (i, _, text) in &lent {
                    if members.contains(i) && !why.contains(text) {
                        why.push(text.clone());
                    }
                }
                (members, (!why.is_empty()).then(|| why.join("; ")))
            })
            .collect()
    }

    /// The forms of a value (`seeds`, its forms as they are now, and `owner`, the one it is to
    /// have): each seed and owner's type, and each type of one field that holds a form by value,
    /// the same value under another name. A type of more fields that holds a form contains the
    /// value, as a sample contains its payload, and is no form of it. An alias of a form is that
    /// form where it is named, so what holds one through it is read on.
    pub fn forms(
        &self,
        holdings: &[Vec<Holding>],
        seeds: &BTreeSet<DefId>,
        owner: &BTreeSet<DefId>,
    ) -> BTreeMap<DefId, String> {
        let mut why: BTreeMap<DefId, String> =
            seeds.iter().map(|&s| (s, "its form".to_string())).collect();
        for &o in owner {
            why.entry(o).or_insert_with(|| "its owner".to_string());
        }
        loop {
            let mut changed = false;
            for (id, held) in holdings.iter().enumerate() {
                let def = &self.defs[id];
                let one = def.fields.len() == 1 || def.kind == DefKind::Alias;
                if why.contains_key(&id) || !one {
                    continue;
                }
                if let Some(h) = held.iter().find(|h| {
                    h.mode == Mode::Value && h.field == Some(0) && why.contains_key(&h.held)
                }) {
                    let reason = self.because(id, h, "as its one field");
                    why.insert(id, reason);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        why.into_iter()
            .filter(|(id, _)| self.defs[*id].kind != DefKind::Alias)
            .collect()
    }

    /// The types that carry one of `value` by value, each with why: a type a field of which
    /// names it, alone or in a container of the language's or the standard library's (`Option`,
    /// `Box`, a cell, an array); the generic type of the workspace a field gives it to as an
    /// argument (`Head<Config>`: the generic type keeps it, as its parameter, and the type of the
    /// field does not); a type a field of which projects an associated type an impl gives as it
    /// (`E::Config`); the generic type an associated type a field projects, or one that type
    /// projects, gives it to (`type Config = Head<Value>`). A borrow, a pointer (but one a `Drop`
    /// gives back), a function pointer and a `PhantomData` carry none, nor does a generic type
    /// given it as a parameter it keeps nothing of (`InRow<T>(NonNull<T>)`), and an alias is
    /// read where it is named.
    pub fn carriers(&self, value: &BTreeSet<DefId>) -> BTreeMap<DefId, String> {
        // Each associated type an impl gives, walked once: whether it carries the value as itself,
        // the generic types its shape gives it to, and what it projects.
        struct Given {
            itself: bool,
            inner: BTreeMap<DefId, String>,
            projected: Vec<Projected>,
        }
        let assocs: Vec<DefId> = self
            .defs
            .iter()
            .enumerate()
            .filter(|(_, def)| def.of_impl && def.alias.is_some())
            .map(|(id, _)| id)
            .collect();
        let gives = |given: DefId, asked: &Projected| -> bool {
            let def = &self.defs[given];
            def.name.ends_with(&asked.suffix)
                && asked.traits.as_ref().is_none_or(|traits| {
                    def.of_trait
                        .as_ref()
                        .is_some_and(|name| traits.contains(name))
                })
        };
        // By the last segment of its name, which is what a projection asks it by.
        let mut named: HashMap<&str, Vec<DefId>> = HashMap::new();
        for &assoc in &assocs {
            let name = self.defs[assoc]
                .name
                .rsplit("::")
                .next()
                .unwrap_or_default();
            named.entry(name).or_default().push(assoc);
        }
        let matching = |asked: &Projected| -> Vec<DefId> {
            named
                .get(asked.suffix.trim_start_matches(">::"))
                .into_iter()
                .flatten()
                .copied()
                .filter(|&given| gives(given, asked))
                .collect()
        };
        let mut supers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for def in self.defs.iter().filter(|def| def.kind == DefKind::Trait) {
            supers
                .entry(def.name.clone())
                .or_default()
                .extend(def.supertraits.iter().cloned());
        }
        let cx = Carry {
            value,
            kept: self.params_kept(),
            supers,
        };
        let mut walked: BTreeMap<DefId, Given> = BTreeMap::new();
        for &assoc in &assocs {
            let Some(alias) = self.defs[assoc].alias.as_ref() else {
                continue;
            };
            let mut found = Carried::default();
            let named = self.defs[assoc].key();
            self.carried_in(&cx, assoc, alias, &named, false, &mut found);
            let itself = found.by.remove(&assoc).is_some();
            walked.insert(
                assoc,
                Given {
                    itself,
                    inner: found.by,
                    projected: found.projected,
                },
            );
        }
        // What each carries as itself, to a fixpoint over a work list: one that projects another
        // carries what that one does, and one that projects itself, alone or through others,
        // carries nothing by that.
        let mut askers: BTreeMap<DefId, Vec<DefId>> = BTreeMap::new();
        for (&assoc, given) in &walked {
            for asked in &given.projected {
                if asked.holder == assoc {
                    for asked in matching(asked) {
                        askers.entry(asked).or_default().push(assoc);
                    }
                }
            }
        }
        let mut carrying: BTreeSet<DefId> = walked
            .iter()
            .filter(|(_, given)| given.itself)
            .map(|(&assoc, _)| assoc)
            .collect();
        let mut work: Vec<DefId> = carrying.iter().copied().collect();
        while let Some(given) = work.pop() {
            for &asker in askers.get(&given).into_iter().flatten() {
                if carrying.insert(asker) {
                    work.push(asker);
                }
            }
        }
        let mut found = Carried::default();
        for (id, def) in self.defs.iter().enumerate() {
            if def.kind == DefKind::Alias {
                continue;
            }
            for (index, field) in def.fields.iter().enumerate() {
                let named = format!("{}.{}", def.name, field.name);
                let owning = self.gives_back(id, index);
                self.carried_in(&cx, id, &field.shape, &named, owning, &mut found);
            }
        }
        let Carried {
            by: mut out,
            projected: mut pending,
        } = found;
        // The associated types a field projects, and those they project in turn, are kept where
        // the field is: the generic types their shapes give the value to carry it there.
        let mut reached: BTreeSet<DefId> = BTreeSet::new();
        let mut work: Vec<DefId> = pending.iter().flat_map(matching).collect();
        while let Some(assoc) = work.pop() {
            if !reached.insert(assoc) {
                continue;
            }
            if let Some(given) = walked.get(&assoc) {
                for asked in &given.projected {
                    work.extend(matching(asked));
                }
            }
        }
        for assoc in &reached {
            let Some(given) = walked.get(assoc) else {
                continue;
            };
            for (&holder, why) in &given.inner {
                out.entry(holder).or_insert_with(|| why.clone());
            }
            pending.extend(
                given
                    .projected
                    .iter()
                    .filter(|asked| asked.holder != *assoc)
                    .cloned(),
            );
        }
        for asked in pending {
            if let Some(&given) = carrying.iter().find(|&&given| gives(given, &asked)) {
                out.entry(asked.holder).or_insert_with(|| {
                    format!(
                        "{} projects {}, which carries it",
                        asked.field,
                        self.defs[given].key()
                    )
                });
            }
        }
        out
    }

    /// What `shape`, written in `at`, carries of `cx`'s value into `at` or the generic types it
    /// gives it to as a parameter they keep (`carriers`); `field` says where it was written, and
    /// `owning` whether a `Drop` of `at` gives back the pointer it is. A projection (`E::Config`)
    /// is not followed here: it goes to `into` for `carriers` to answer from what the impls'
    /// associated types carry. The walk reads each alias once, from a list of its own rather than
    /// the stack, in the order the shape is written.
    fn carried_in(
        &self,
        cx: &Carry,
        at: DefId,
        shape: &Shape,
        field: &str,
        owning: bool,
        into: &mut Carried,
    ) {
        let mut aliases: BTreeSet<DefId> = BTreeSet::new();
        let mut work: Vec<(DefId, DefId, &Shape, String)> =
            vec![(at, at, shape, field.to_string())];
        while let Some((at, holder, shape, field)) = work.pop() {
            match shape {
                Shape::Path(segments) => {
                    let def = &self.defs[at];
                    let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
                        continue;
                    };
                    if last.ident == "PhantomData" {
                        continue;
                    }
                    let param = def.params.iter().find(|p| p.name == first.ident);
                    if (param.is_some() && segments.len() > 1) || first.ident == QUALIFIED {
                        // The trait is known of one associated type read of a parameter by its
                        // bounds, or of a qualified path by the trait it names.
                        let named: Vec<String> = match param {
                            Some(param) => param.bounds.clone(),
                            None => first.as_trait.iter().cloned().collect(),
                        };
                        let traits = (segments.len() == 2 && !named.is_empty())
                            .then(|| cx.traits_of(&named));
                        into.projected.push(Projected {
                            holder,
                            suffix: format!(">::{}", last.ident),
                            traits,
                            field,
                        });
                        continue;
                    }
                    if param.is_some() {
                        continue;
                    }
                    let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
                    let found = self.resolve_at(&def.krate, &def.module, &idents);
                    if let Some(&hit) = found.iter().find(|id| cx.value.contains(id)) {
                        into.by
                            .entry(holder)
                            .or_insert_with(|| format!("{field} names {}", self.defs[hit].key()));
                        continue;
                    }
                    let leading = || segments[..segments.len() - 1].iter().flat_map(|s| &s.args);
                    // What this step names next, in the order it is written, taken from the list
                    // in that order.
                    let mut next: Vec<(DefId, DefId, &Shape, String)> = Vec::new();
                    if found.is_empty() && !points(&last.ident, owning) {
                        next.extend(
                            segments
                                .iter()
                                .flat_map(|s| &s.args)
                                .map(|arg| (at, holder, arg, field.clone())),
                        );
                    }
                    for &given in &found {
                        let named = &self.defs[given];
                        // A parameter the named type keeps nothing of (a pointer, a marker) is
                        // carried by no one.
                        let kept = self
                            .params_given(given, &last.args)
                            .into_iter()
                            .filter(|(param, _)| cx.kept[given][*param])
                            .map(|(_, arg)| arg);
                        if named.kind == DefKind::Alias {
                            if let Some(alias) =
                                named.alias.as_ref().filter(|_| aliases.insert(given))
                            {
                                next.push((given, holder, alias, field.clone()));
                            }
                            next.extend(
                                leading()
                                    .chain(kept)
                                    .map(|arg| (at, holder, arg, field.clone())),
                            );
                        } else {
                            let through = format!("a parameter of {} given by {field}", named.name);
                            next.extend(
                                leading()
                                    .chain(kept)
                                    .map(|arg| (at, given, arg, through.clone())),
                            );
                        }
                    }
                    work.extend(next.into_iter().rev());
                }
                Shape::Array(elem) | Shape::Slice(elem) => {
                    work.push((at, holder, elem.as_ref(), field));
                }
                Shape::Tuple(elems) => {
                    work.extend(
                        elems
                            .iter()
                            .rev()
                            .map(|elem| (at, holder, elem, field.clone())),
                    );
                }
                Shape::Ref { .. } | Shape::Ptr(_) | Shape::FnPtr | Shape::Opaque => {}
            }
        }
    }

    /// Each argument written to `given` with the parameter it is given as: every parameter in
    /// order where every one is written, the type parameters in order otherwise (a value argument
    /// written as a literal is no type).
    fn params_given<'s>(&self, given: DefId, args: &'s [Shape]) -> Vec<(usize, &'s Shape)> {
        let params = &self.defs[given].params;
        let places: Vec<usize> = if args.len() == params.len() {
            (0..params.len()).collect()
        } else {
            (0..params.len())
                .filter(|&i| params[i].kind == ParamKind::Type)
                .collect()
        };
        places.into_iter().zip(args).collect()
    }

    /// Which of its parameters each type keeps by value, as `holdings` reads storage: a field
    /// (an alias: its shape) that names the parameter, alone or in a container of the language's
    /// or the standard library's, or gives it to a generic type that keeps that parameter, or
    /// to an associated type of a parameter; behind a borrow, a pointer (but one the type's
    /// `Drop` gives back), a function pointer or a marker, none. To a fixpoint over the types, so
    /// a type that holds itself through a box is read.
    fn params_kept(&self) -> Vec<Vec<bool>> {
        let mut kept: Vec<Vec<bool>> = self
            .defs
            .iter()
            .map(|def| vec![false; def.params.len()])
            .collect();
        loop {
            let mut changed = false;
            for (id, def) in self.defs.iter().enumerate() {
                if def.params.is_empty() {
                    continue;
                }
                for (index, shape) in self.shapes_of(id).enumerate() {
                    let owning = self.gives_back(id, index);
                    let mut work: Vec<&Shape> = vec![shape];
                    while let Some(shape) = work.pop() {
                        match shape {
                            Shape::Path(segments) => {
                                let (Some(first), Some(last)) = (segments.first(), segments.last())
                                else {
                                    continue;
                                };
                                if let Some(param) =
                                    def.params.iter().position(|p| p.name == first.ident)
                                {
                                    if segments.len() == 1 {
                                        changed |= !kept[id][param];
                                        kept[id][param] = true;
                                    } else {
                                        work.extend(segments.iter().flat_map(|s| &s.args));
                                    }
                                    continue;
                                }
                                if first.ident == QUALIFIED {
                                    work.extend(segments.iter().skip(1).flat_map(|s| &s.args));
                                    continue;
                                }
                                let idents: Vec<String> =
                                    segments.iter().map(|s| s.ident.clone()).collect();
                                let found = self.resolve_at(&def.krate, &def.module, &idents);
                                if found.is_empty() {
                                    if !points(&last.ident, owning) {
                                        work.extend(segments.iter().flat_map(|s| &s.args));
                                    }
                                    continue;
                                }
                                work.extend(
                                    segments[..segments.len() - 1].iter().flat_map(|s| &s.args),
                                );
                                for &given in &found {
                                    for (param, arg) in self.params_given(given, &last.args) {
                                        if kept[given][param] {
                                            work.push(arg);
                                        }
                                    }
                                }
                            }
                            Shape::Array(elem) | Shape::Slice(elem) => work.push(elem),
                            Shape::Tuple(elems) => work.extend(elems),
                            Shape::Ref { .. } | Shape::Ptr(_) | Shape::FnPtr | Shape::Opaque => {}
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        kept
    }

    fn because(&self, id: DefId, holding: &Holding, how: &str) -> String {
        let def = &self.defs[id];
        let held = self.defs[holding.held].key();
        match holding.field {
            Some(field) => {
                let field = def.fields.get(field).map_or("", |f| f.name.as_str());
                format!("{}.{field} holds {held} {how}", def.name)
            }
            None => format!("{} holds {held} {how}, as an argument gives it", def.name),
        }
    }

    /// The types of the crates `crates` that share a name with a type of another of them, in
    /// groups: each group's types in key order, the groups in the order of their names.
    pub fn same_names(&self, crates: &BTreeSet<String>) -> Vec<Vec<DefId>> {
        let mut by_name: BTreeMap<&str, Vec<DefId>> = BTreeMap::new();
        for (id, def) in self.defs.iter().enumerate() {
            if crates.contains(&def.krate)
                && matches!(def.kind, DefKind::Struct | DefKind::Enum | DefKind::Union)
            {
                by_name.entry(def.name.as_str()).or_default().push(id);
            }
        }
        by_name
            .into_values()
            .filter(|ids| {
                ids.iter()
                    .map(|&id| &self.defs[id].krate)
                    .collect::<BTreeSet<_>>()
                    .len()
                    > 1
            })
            .map(|mut ids| {
                ids.sort_by_key(|&id| self.defs[id].key());
                ids
            })
            .collect()
    }

    /// Pairs of types of two different crates of `crates` whose fields hold the same types of
    /// the workspace: at least `least` in common, and at least half of all either holds. A type
    /// more than `common` types hold is the vocabulary of the workspace and no evidence of one
    /// state kept twice, so it is not counted. Each pair once, the lower key first.
    pub fn shared_holdings(
        &self,
        holdings: &[Vec<Holding>],
        crates: &BTreeSet<String>,
        least: usize,
        common: usize,
    ) -> Vec<(DefId, DefId, usize)> {
        let mut holders_of: BTreeMap<DefId, BTreeSet<DefId>> = BTreeMap::new();
        for (id, held) in holdings.iter().enumerate() {
            for h in held {
                holders_of.entry(h.held).or_default().insert(id);
            }
        }
        let held_by = |id: DefId| -> BTreeSet<DefId> {
            holdings[id]
                .iter()
                .map(|h| h.held)
                .filter(|held| holders_of.get(held).map_or(0, BTreeSet::len) <= common)
                .collect()
        };
        let population: Vec<DefId> = (0..self.defs.len())
            .filter(|&id| {
                let def = &self.defs[id];
                crates.contains(&def.krate) && def.kind != DefKind::Alias
            })
            .collect();
        let sets: BTreeMap<DefId, BTreeSet<DefId>> =
            population.iter().map(|&id| (id, held_by(id))).collect();
        let mut counted: BTreeMap<(DefId, DefId), usize> = BTreeMap::new();
        for holders in holders_of.values() {
            if holders.len() > common {
                continue;
            }
            let members: Vec<DefId> = holders
                .iter()
                .copied()
                .filter(|h| sets.contains_key(h))
                .collect();
            for (i, &a) in members.iter().enumerate() {
                for &b in &members[i + 1..] {
                    if self.defs[a].krate != self.defs[b].krate {
                        *counted.entry((a, b)).or_default() += 1;
                    }
                }
            }
        }
        let mut out: Vec<(DefId, DefId, usize)> = counted
            .into_iter()
            .filter(|&((a, b), shared)| {
                let all = sets[&a].union(&sets[&b]).count();
                shared >= least && shared * 2 >= all
            })
            .map(|((a, b), shared)| {
                if self.defs[a].key() <= self.defs[b].key() {
                    (a, b, shared)
                } else {
                    (b, a, shared)
                }
            })
            .collect();
        out.sort_by_key(|&(a, b, _)| (self.defs[a].key(), self.defs[b].key()));
        out
    }
}

/// The associated types a parameter is used through (`P::Row`, `P::Told<K>`, `T::Links::Body`),
/// each with its own arguments, written in the type `at`, and the type that keeps what those
/// arguments name where the associated type keeps it in a collection (`keeper`): `at`, or, where
/// `at` is an alias, the type that names the alias. `scope` is what the parameters of the
/// types those arguments are written in stood for where the use was found (an alias's, read
/// for the type naming it), so they are read as given there once the use is.
#[derive(Clone, Debug, PartialEq)]
struct Projection {
    names: Vec<(String, Vec<Shape>)>,
    at: DefId,
    keeper: DefId,
    scope: Vec<(DefId, Bound)>,
}

/// The associated types `segments` names after its first, ahead of `then`.
fn chain(
    segments: &[crate::shapes::Segment],
    then: &[(String, Vec<Shape>)],
) -> Vec<(String, Vec<Shape>)> {
    segments
        .iter()
        .skip(1)
        .map(|s| (s.ident.clone(), s.args.clone()))
        .chain(then.iter().cloned())
        .collect()
}

/// What each generic parameter of an impl or an alias being read stands for: its name, the shape
/// given for it and the type that shape is written in.
type Bound = Vec<(String, Shape, DefId)>;

/// What an impl's generic parameters (and `Self`) stand for where its associated type is read
/// for `arg` (written in `at`): each parameter that is an argument of the type the impl is for,
/// bound to the argument in that place.
fn bind(def: &Def, arg: &Shape, at: DefId) -> Bound {
    let mut out = vec![("Self".to_string(), arg.clone(), at)];
    let (Some(Shape::Path(own)), Some(given)) = (&def.impl_self, arg.last()) else {
        return out;
    };
    let Some(own) = own.last() else {
        return out;
    };
    for (written, passed) in own.args.iter().zip(&given.args) {
        if let Shape::Path(segments) = written {
            if let [one] = segments.as_slice() {
                let is_param = def
                    .impl_params
                    .iter()
                    .any(|p| p.name == one.ident && p.kind == ParamKind::Type);
                if is_param {
                    out.push((one.ident.clone(), passed.clone(), at));
                }
            }
        }
    }
    out
}

/// One use of a parameter by a type's fields: as itself or through an associated type of it, how
/// it is held, and the type that holds what an argument gives it, none where the type's user
/// does.
#[derive(Clone, Debug, PartialEq)]
struct Use {
    projection: Option<Projection>,
    mode: Mode,
    holder: Option<DefId>,
}

/// What one walk of a shape found: the types the walked field holds, those a generic type holds
/// of the arguments the field gives it, and the walked type's own parameters used.
#[derive(Default)]
struct Walk {
    held: Vec<(DefId, Mode)>,
    merged: Vec<(DefId, DefId, Mode, Option<Via>)>,
    uses: Vec<(usize, Use)>,
}

/// How deep a walk goes through arguments, defaults and associated types before it stops: a
/// generic type that names itself through an argument ends there.
const WALK_DEPTH: usize = 48;

/// A walk of the shapes of one type's fields (`owner`), over what is known of how every type
/// uses its parameters (`uses`).
struct Walker<'g> {
    graph: &'g TypeGraph,
    stores: &'g BTreeSet<DefId>,
    uses: Vec<Vec<Vec<Use>>>,
    /// The types a path names, by the type it is written in and its segments.
    cache: HashMap<(DefId, Vec<String>), Vec<DefId>>,
    owner: DefId,
    out: Walk,
    depth: usize,
    /// The associated types being read through, so one that names itself ends.
    expanding: Vec<DefId>,
    /// What the generic parameters of each impl whose associated type is being read stand for.
    bindings: Vec<(DefId, Bound)>,
    /// Whether the walk is of arguments no field is known to hold yet (`walk_given`).
    detached: bool,
    /// Whether the walked field is one its type's `Drop` gives back: a pointer in it owns.
    owning: bool,
    /// The associated type whose impl named the generic type the walk gives an argument to.
    via: Option<Via>,
}

impl Walker<'_> {
    /// What `name` stands for in the associated type `at` being read: the shape and where it
    /// is written.
    fn bound(&self, at: DefId, name: &str) -> Option<(Shape, DefId)> {
        self.bindings
            .iter()
            .rev()
            .filter(|(assoc, _)| *assoc == at)
            .flat_map(|(_, bound)| bound.iter())
            .find(|(param, _, _)| param == name)
            .map(|(_, shape, written)| (shape.clone(), *written))
    }

    /// The bindings in force, each parameter's latest alone: what a use found here reads the
    /// arguments it carries by once a user of the walked type reads it.
    fn scope(&self) -> Vec<(DefId, Bound)> {
        let mut seen: BTreeSet<(DefId, &str)> = BTreeSet::new();
        let mut out: Vec<(DefId, Bound)> = Vec::new();
        for (def, bound) in self.bindings.iter().rev() {
            let kept: Bound = bound
                .iter()
                .filter(|(name, _, _)| seen.insert((*def, name.as_str())))
                .cloned()
                .collect();
            if !kept.is_empty() {
                out.push((*def, kept));
            }
        }
        out.reverse();
        out
    }

    /// The types `idents` names, written in the type `at`.
    fn resolve(&mut self, at: DefId, idents: Vec<String>) -> Vec<DefId> {
        let graph = self.graph;
        self.cache
            .entry((at, idents))
            .or_insert_with_key(|(_, idents)| {
                let def = &graph.defs[at];
                graph.resolve_at(&def.krate, &def.module, idents)
            })
            .clone()
    }

    /// The parameter of `at` the first segment of a path names.
    fn own_param(&self, at: DefId, segments: &[crate::shapes::Segment]) -> Option<usize> {
        let first = segments.first()?.ident.as_str();
        self.graph.defs[at]
            .params
            .iter()
            .position(|p| p.name == first && p.kind == ParamKind::Type)
    }

    /// The type that holds what an argument gives a parameter `def`'s fields name: `def`, unless
    /// it is a row store or an alias.
    fn holds_for(&self, def: DefId) -> Option<DefId> {
        let kind = self.graph.defs[def].kind;
        (matches!(kind, DefKind::Struct | DefKind::Enum | DefKind::Union)
            && !self.stores.contains(&def))
        .then_some(def)
    }

    /// The type that holds what an argument gives a parameter `def`'s fields name as `mode`:
    /// `def`, where it keeps it in a collection of its own and is no row store; none where it
    /// keeps one by value, as a wrapper, whose user holds what it wraps.
    fn collects(&self, def: DefId, mode: Mode) -> Option<DefId> {
        if mode == Mode::Collection {
            self.holds_for(def)
        } else {
            None
        }
    }

    fn hold(&mut self, held: DefId, mode: Mode, to: Option<DefId>) {
        match to {
            Some(holder) => self.out.merged.push((holder, held, mode, self.via.clone())),
            None if self.detached => {}
            None => self.out.held.push((held, mode)),
        }
    }

    /// Record that the walked type's parameter `index` is used, unless the use is the walked
    /// field's and the walk is of arguments whose holder is not known yet.
    fn used(&mut self, index: usize, used: Use) {
        if used.holder.is_some() || !self.detached {
            self.out.uses.push((index, used));
        }
    }

    /// Walk the arguments an associated type of a parameter is given (`Table<Rows<Row>>`,
    /// written in `at`) for what the generic types among them keep of their own, as a type
    /// written there keeps it whichever type the parameter is: the field's own holding waits for
    /// the user that says what the associated type is.
    fn walk_given(&mut self, at: DefId, names: &[(String, Vec<Shape>)]) {
        let detached = core::mem::replace(&mut self.detached, true);
        for (_, args) in names {
            for arg in args {
                self.walk(at, arg, Mode::Value, None);
            }
        }
        self.detached = detached;
    }

    /// Walk `shape`, written in the type `at` (the owner, or a type whose parameter's default
    /// or associated type is read), held as `mode` by the walked field, or by `to` where an
    /// argument of the field's is held by a generic type.
    fn walk(&mut self, at: DefId, shape: &Shape, mode: Mode, to: Option<DefId>) {
        if self.depth >= WALK_DEPTH {
            return;
        }
        self.depth += 1;
        self.walk_within(at, shape, mode, to);
        self.depth -= 1;
    }

    fn walk_within(&mut self, at: DefId, shape: &Shape, mode: Mode, to: Option<DefId>) {
        let graph = self.graph;
        match shape {
            Shape::Path(segments) => {
                let Some(last) = segments.last() else {
                    return;
                };
                if segments[0].ident == QUALIFIED {
                    // `<Q as Trait>::Name` is read as `Q::Name` is: a column a storage policy
                    // names (`<P as Storage>::VecColumn<Row, N>`) keeps rows as its impl keeps them.
                    if let Some(q) = segments[0].args.first().filter(|_| segments.len() > 1) {
                        let projection = Projection {
                            names: chain(segments, &[]),
                            at,
                            keeper: at,
                            scope: Vec::new(),
                        };
                        self.project(at, q, &projection, mode, to);
                    }
                    return;
                }
                if let Some((shape, written)) = self.bound(at, &segments[0].ident) {
                    // A parameter of an impl whose associated type is read stands for what the
                    // type the impl is for was given there.
                    match segments.len() {
                        1 => self.walk(written, &shape, mode, to),
                        _ => {
                            let projection = Projection {
                                names: chain(segments, &[]),
                                at,
                                keeper: at,
                                scope: Vec::new(),
                            };
                            self.project(written, &shape, &projection, mode, to);
                        }
                    }
                    return;
                }
                if let Some(index) = self.own_param(at, segments) {
                    // A parameter of the walked type is what its user passes, and so is the
                    // type an associated type of it (`P::Row`) is there; of a type whose
                    // default or associated type is read, it is chosen by no one here.
                    if self.owner == at {
                        let projection = (segments.len() > 1).then(|| Projection {
                            names: chain(segments, &[]),
                            at,
                            keeper: at,
                            scope: Vec::new(),
                        });
                        if let Some(projection) = &projection {
                            self.walk_given(at, &projection.names);
                        }
                        let holder = to.or_else(|| self.collects(at, mode));
                        self.used(
                            index,
                            Use {
                                projection,
                                mode,
                                holder,
                            },
                        );
                    }
                    return;
                }
                if segments[0].ident == "Self" {
                    return;
                }
                let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
                let ids = self.resolve(at, idents);
                if ids.is_empty() {
                    // A pointer the type's `Drop` gives back owns what it points at.
                    let owned = self.owning && last.ident == "NonNull";
                    if BORROWS.contains(&last.ident.as_str()) && !owned {
                        return;
                    }
                    let inner = if COLLECTIONS.contains(&last.ident.as_str()) {
                        Mode::Collection
                    } else {
                        mode
                    };
                    for arg in &last.args {
                        self.walk(at, arg, inner, to);
                    }
                    return;
                }
                for id in ids {
                    self.hold(id, mode, to);
                    let target = &graph.defs[id];
                    // A value argument written as a literal is no type, so the arguments are
                    // the type parameters' alone unless every parameter is written.
                    let places: Vec<usize> = if last.args.len() == target.params.len() {
                        (0..target.params.len()).collect()
                    } else {
                        (0..target.params.len())
                            .filter(|&i| target.params[i].kind == ParamKind::Type)
                            .collect()
                    };
                    let given: Vec<(usize, Shape, DefId)> = places
                        .iter()
                        .enumerate()
                        .filter_map(|(index, &param)| match last.args.get(index) {
                            Some(arg) => Some((param, arg.clone(), at)),
                            None => target.params[param]
                                .default
                                .clone()
                                .map(|default| (param, default, id)),
                        })
                        .collect();
                    // What each parameter stands for here, so one the type uses only inside the
                    // arguments of an associated type of another (`P::Seq<T, N>`) is read as given.
                    let bound: Bound = given
                        .iter()
                        .filter(|(param, _, _)| target.params[*param].kind == ParamKind::Type)
                        .map(|(param, arg, written)| {
                            (target.params[*param].name.clone(), arg.clone(), *written)
                        })
                        .collect();
                    let binds = id != self.owner;
                    if binds {
                        self.bindings.push((id, bound));
                    }
                    for (param, arg, written_in) in &given {
                        let (param, written_in) = (*param, *written_in);
                        for used in self.uses[id][param].clone() {
                            let (next_mode, next_to) = match used.holder {
                                Some(holder) => (used.mode, Some(holder)),
                                None => (mode.and(used.mode), to),
                            };
                            // A type the user names keeps the argument as itself, through no
                            // associated type.
                            let outer = self.via.clone();
                            if used.holder.is_some() {
                                self.via = None;
                            }
                            match &used.projection {
                                None => self.walk(written_in, arg, next_mode, next_to),
                                Some(projection) => {
                                    let depth = self.bindings.len();
                                    self.bindings.extend(projection.scope.iter().cloned());
                                    self.project(written_in, arg, projection, next_mode, next_to);
                                    self.bindings.truncate(depth);
                                }
                            }
                            self.via = outer;
                        }
                    }
                    if binds {
                        self.bindings.pop();
                    }
                }
            }
            Shape::Array(elem) | Shape::Slice(elem) => self.walk(at, elem, Mode::Collection, to),
            // A borrow, shared or not, and a pointer are views of what another keeps.
            Shape::Ptr(elem) if self.owning => self.walk(at, elem, mode, to),
            Shape::Ref { .. } | Shape::Ptr(_) | Shape::FnPtr | Shape::Opaque => {}
            Shape::Tuple(elems) => {
                for elem in elems {
                    self.walk(at, elem, mode, to);
                }
            }
        }
    }

    /// Read `projection` of the argument `arg` (written in `at`): the type each impl for the
    /// argument gives the associated type (and the next of a chain, of that), held as `mode` by
    /// `to` (or the walked field); or, where the argument is a parameter of the walked type, a
    /// use of that.
    fn project(
        &mut self,
        at: DefId,
        arg: &Shape,
        projection: &Projection,
        mode: Mode,
        to: Option<DefId>,
    ) {
        let Shape::Path(segments) = arg else {
            return;
        };
        let Some(((name, args), rest)) = projection.names.split_first() else {
            return;
        };
        if self.depth >= WALK_DEPTH {
            return;
        }
        if segments[0].ident == QUALIFIED {
            if let Some(q) = segments[0].args.first() {
                let through = Projection {
                    names: chain(segments, &projection.names),
                    at: projection.at,
                    keeper: projection.keeper,
                    scope: projection.scope.clone(),
                };
                self.depth += 1;
                self.project(at, q, &through, mode, to);
                self.depth -= 1;
            }
            return;
        }
        if let Some((shape, written)) = self.bound(at, &segments[0].ident) {
            let through = Projection {
                names: chain(segments, &projection.names),
                at: projection.at,
                keeper: projection.keeper,
                scope: projection.scope.clone(),
            };
            self.depth += 1;
            self.project(written, &shape, &through, mode, to);
            self.depth -= 1;
            return;
        }
        if let Some(index) = self.own_param(at, segments) {
            if self.owner == at {
                let holder = to.or_else(|| self.collects(at, mode));
                // What an alias keeps, the type that names it keeps.
                let keeper = if self.graph.defs[projection.keeper].kind == DefKind::Alias {
                    at
                } else {
                    projection.keeper
                };
                let projection = Projection {
                    names: chain(segments, &projection.names),
                    at: projection.at,
                    keeper,
                    scope: self.scope(),
                };
                self.walk_given(projection.at, &projection.names);
                self.used(
                    index,
                    Use {
                        projection: Some(projection),
                        mode,
                        holder,
                    },
                );
            }
            return;
        }
        if segments[0].ident == "Self" {
            return;
        }
        let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
        let found = self.resolve(at, idents);
        let graph = self.graph;
        for id in found {
            let def = &graph.defs[id];
            if def.kind == DefKind::Alias && !def.of_impl {
                // An alias is read as the type it stands for, its parameters what it was given.
                let Some(shape) = &def.alias else {
                    continue;
                };
                let given = segments.last().map_or(&[][..], |s| s.args.as_slice());
                let bound: Bound = def
                    .params
                    .iter()
                    .filter(|p| p.kind == ParamKind::Type)
                    .zip(given)
                    .map(|(p, a)| (p.name.clone(), a.clone(), at))
                    .collect();
                self.bindings.push((id, bound));
                self.depth += 1;
                self.project(id, shape, projection, mode, to);
                self.depth -= 1;
                self.bindings.pop();
                continue;
            }
            for &assoc in graph.assoc_of(id, name) {
                if self.expanding.contains(&assoc) {
                    continue;
                }
                self.expanding.push(assoc);
                self.depth += 1;
                self.bindings
                    .push((assoc, bind(&graph.defs[assoc], arg, at)));
                if let Some(shape) = &graph.defs[assoc].alias {
                    if rest.is_empty() {
                        self.walk(assoc, shape, mode, to);
                    } else {
                        let next = Projection {
                            names: rest.to_vec(),
                            at: projection.at,
                            keeper: projection.keeper,
                            scope: projection.scope.clone(),
                        };
                        self.project(assoc, shape, &next, mode, to);
                    }
                }
                if rest.is_empty() {
                    for (place, given) in args.iter().enumerate() {
                        let uses = self.uses[assoc].get(place).cloned().unwrap_or_default();
                        for used in uses {
                            let (next_mode, next_to) = match used.holder {
                                Some(holder) => (used.mode, Some(holder)),
                                None => (mode.and(used.mode), to),
                            };
                            // The argument is written in the type that names the associated
                            // type, which holds it where the associated type keeps it in a
                            // collection.
                            let next_to =
                                next_to.or_else(|| self.collects(projection.keeper, next_mode));
                            // The impl named the type that keeps it: one of the types the one
                            // associated type gives.
                            let outer = self.via.clone();
                            if used.holder.is_some() {
                                self.via = Some(Via {
                                    at: projection.at,
                                    assoc: name.clone(),
                                });
                            }
                            self.walk(projection.at, given, next_mode, next_to);
                            self.via = outer;
                        }
                    }
                }
                self.bindings.pop();
                self.depth -= 1;
                self.expanding.pop();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{Nest, Outer, Placement, TypeGraph};
    use crate::Corpus;

    fn graph(files: &[(&str, &str)]) -> TypeGraph {
        let corpus = Corpus::in_memory(files.iter().copied());
        let crates: BTreeSet<String> = ["a".to_string()].into_iter().collect();
        TypeGraph::read(&corpus, &crates).expect("the fixture reads")
    }

    fn id(graph: &TypeGraph, key: &str) -> usize {
        *graph
            .find(key)
            .first()
            .unwrap_or_else(|| panic!("{key} is a type of the fixture"))
    }

    /// What `key` holds, as `field held mode`, the field `*` for what it holds of the
    /// arguments its users give it, the types named by `stores` read as row stores.
    fn held_with(graph: &TypeGraph, key: &str, stores: &[&str]) -> Vec<String> {
        let stores: BTreeSet<usize> = stores.iter().map(|s| id(graph, s)).collect();
        let holdings = graph.holdings(&stores);
        let id = id(graph, key);
        holdings[id]
            .iter()
            .map(|h| {
                let field = h
                    .field
                    .map_or("*", |f| graph.defs[id].fields[f].name.as_str());
                format!("{field} {} {:?}", graph.defs[h.held].key(), h.mode)
            })
            .collect()
    }

    fn held(graph: &TypeGraph, key: &str) -> Vec<String> {
        held_with(graph, key, &[])
    }

    const MANIFESTS: [(&str, &str); 3] = [
        (
            "crates/Cargo.toml",
            "[workspace]\n[workspace.dependencies]\nbee = { path = \"b\", package = \"b-core\" }\n",
        ),
        (
            "crates/a/Cargo.toml",
            "[package]\nname = \"a\"\n[dependencies]\nbee = { workspace = true }\n",
        ),
        ("crates/b/Cargo.toml", "[package]\nname = \"b-core\"\n"),
    ];

    fn with(files: &[(&'static str, &'static str)]) -> TypeGraph {
        let mut all: Vec<(&str, &str)> = MANIFESTS.to_vec();
        all.extend_from_slice(files);
        graph(&all)
    }

    #[test]
    fn a_path_resolves_through_uses_globs_super_and_a_renamed_dependency() {
        let g = with(&[
            ("crates/a/src/lib.rs", "mod peer;\nmod face;\nmod glob;\npub use peer::Peer as Again;\n"),
            ("crates/a/src/peer.rs", "pub struct Peer { n: u8 }\npub mod inner { pub struct Deep; }\n"),
            (
                "crates/a/src/face.rs",
                "use super::peer::*;\nuse crate::Again;\nuse bee::rows::Row;\n\
                 pub struct Face { p: Peer, q: Again, d: inner::Deep, r: Row, s: self::Local, x: Vec<u8> }\n\
                 pub struct Local;\n",
            ),
            ("crates/b/src/lib.rs", "pub mod rows;\n"),
            ("crates/b/src/rows.rs", "pub struct Row { v: u32 }\n"),
            (
                "crates/a/src/glob.rs",
                "use bee::rows::*;\npub struct Through { r: Row }\n",
            ),
        ]);
        // A glob of a dependency's module, whose first segment is asked as a child of the module
        // and then as a crate, finds the module the second time.
        assert_eq!(held(&g, "a::glob::Through"), ["r b::rows::Row Value"]);
        assert_eq!(
            held(&g, "a::face::Face"),
            [
                "p a::peer::Peer Value",
                "q a::peer::Peer Value",
                "d a::peer::inner::Deep Value",
                "r b::rows::Row Value",
                "s a::face::Local Value",
            ]
        );
    }

    #[test]
    fn a_generic_type_passes_its_argument_on_as_its_fields_use_it() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Peer { n: u8 }\n\
             pub struct Room<V>(core::cell::UnsafeCell<V>);\n\
             pub struct Slots<T, const N: usize> { s: [Option<T>; N] }\n\
             pub struct Seen<T> { at: &'static T }\n\
             pub struct Kept<R = Peer> { r: R }\n\
             pub struct Face { a: Room<Peer>, b: Slots<Peer, 4>, c: Seen<Peer>, d: std::sync::Arc<Peer>, \
             e: Box<[Peer]>, f: Kept, g: &'static mut Peer }\n",
        )]);
        assert_eq!(
            held(&g, "a::Face"),
            [
                "a a::Room Value",
                "a a::Peer Value",
                "b a::Slots Value",
                "c a::Seen Value",
                "e a::Peer Collection",
                "f a::Kept Value",
                "f a::Peer Value",
            ]
        );
        assert_eq!(held(&g, "a::Room"), Vec::<String>::new());
        assert_eq!(held(&g, "a::Slots"), ["* a::Peer Collection"]);
        assert_eq!(held(&g, "a::Kept"), Vec::<String>::new());
        assert_eq!(held(&g, "a::Seen"), Vec::<String>::new());
        // A row store keeps what its user keeps: the field that names it holds its rows.
        assert_eq!(
            held_with(&g, "a::Face", &["a::Slots"])[2..4],
            ["b a::Slots Value", "b a::Peer Collection"]
        );
        assert_eq!(
            held_with(&g, "a::Slots", &["a::Slots"]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_type_named_before_the_ones_it_reads_through_is_walked_again_as_they_are_known() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Outer { m: Mid<Row> }\npub struct Mid<T> { i: In<T> }\n\
             pub struct In<T> { v: Deep<T> }\npub struct Deep<T> { t: T }\npub struct Row { v: u32 }\n",
        )]);
        assert_eq!(held(&g, "a::Outer"), ["m a::Mid Value", "m a::Row Value"]);
    }

    #[test]
    fn a_record_spreads_by_value_a_table_holds_many_and_an_id_is_a_handle() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "#[derive(Clone, Copy)]\npub struct FaceId(u16);\n\
             pub struct Flow { buf: Vec<u8> }\n\
             pub struct Face { flow: Flow }\n\
             pub struct Faces { rows: [Face; 4] }\n\
             pub struct Told { faces: Vec<FaceId> }\n\
             pub struct Handle { face: FaceId }\n\
             pub struct Session { faces: Faces, shared: std::rc::Rc<Face> }\n\
             pub type Alias = Face;\n\
             pub struct ByAlias { a: Alias }\n\
             #[cfg(test)]\nmod tests { pub struct Probe { f: super::Flow } }\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let seeds: BTreeSet<usize> = [id(&g, "a::Flow")].into_iter().collect();
        let found: Vec<String> = g
            .holders(&holdings, &seeds, &BTreeSet::new())
            .keys()
            .map(|&h| g.defs[h].key())
            .collect();
        assert_eq!(found, ["a::Flow", "a::Face", "a::Faces", "a::ByAlias"]);
        assert!(g.defs[id(&g, "a::FaceId")].copy);
        assert!(g.find("a::tests::Probe").is_empty());
        let files: Vec<(&String, &(String, Vec<String>))> = g.files().iter().collect();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "crates/a/src/lib.rs");
    }

    #[test]
    fn a_parameter_used_through_an_associated_type_holds_what_its_impl_gives() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub trait Parts { type Row; type Told<K>; }\n\
             pub struct Peer { n: u8 }\n\
             pub struct Rows;\n\
             impl Parts for Rows { type Row = Peer; type Told<K> = Vec<K>; }\n\
             pub type Coop = Rows;\n\
             pub struct Tables<P: Parts> { rows: Vec<P::Row>, one: P::Row, told: P::Told<Peer> }\n\
             pub struct Session { t: Tables<Rows> }\n\
             pub struct Other { t: Tables<Coop> }\n\
             pub struct Outer<Q: Parts> { inner: Tables<Q> }\n\
             pub struct Top { o: Outer<Rows> }\n",
        )]);
        let session = ["t a::Tables Value", "t a::Peer Value"];
        assert_eq!(held(&g, "a::Session"), session);
        assert_eq!(held(&g, "a::Other"), session);
        assert_eq!(held(&g, "a::Top"), ["o a::Outer Value", "o a::Peer Value"]);
        assert_eq!(held(&g, "a::Outer"), ["inner a::Tables Value"]);
        // The table is the type whose fields keep the associated types in a collection, whoever
        // passes it; what it keeps by value, its user's field holds.
        assert_eq!(held(&g, "a::Tables"), ["* a::Peer Collection"]);
        let holdings = g.holdings(&BTreeSet::new());
        let seeds: BTreeSet<usize> = [id(&g, "a::Peer")].into_iter().collect();
        let found: Vec<String> = g
            .holders(&holdings, &seeds, &BTreeSet::new())
            .keys()
            .map(|&h| g.defs[h].key())
            .collect();
        assert_eq!(
            found,
            ["a::Peer", "a::Tables", "a::Session", "a::Other", "a::Top"]
        );
    }

    #[test]
    fn an_impl_parameter_stands_for_what_its_type_was_given_through_a_chain() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub trait Links { type Body; }\n\
             pub trait Faces { type Links: Links; type Face; }\n\
             pub struct Flow { sn: u32 }\n\
             pub struct Ip;\n\
             impl Links for Ip { type Body = Flow; }\n\
             pub struct Face<L>(L);\n\
             impl<L: Links> Faces for Face<L> { type Links = L; type Face = Self; }\n\
             pub struct Supervisor<L: Links> { bodies: Vec<L::Body> }\n\
             pub struct State<T: Faces> { links: Supervisor<T::Links> }\n\
             pub type Wired<L> = State<Face<L>>;\n\
             pub struct Engine<L: Links> { state: Wired<L> }\n\
             pub type Pico = Engine<Ip>;\n",
        )]);
        assert_eq!(held(&g, "a::Supervisor"), ["* a::Flow Collection"]);
        let holdings = g.holdings(&BTreeSet::new());
        let seeds: BTreeSet<usize> = [id(&g, "a::Flow")].into_iter().collect();
        let found: Vec<String> = g
            .holders(&holdings, &seeds, &BTreeSet::new())
            .keys()
            .map(|&h| g.defs[h].key())
            .collect();
        assert_eq!(found, ["a::Flow", "a::Supervisor"]);
    }

    #[test]
    fn an_owner_is_placed_once_a_borrow_holds_nothing_and_a_value_has_forms() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Flow { sn: u32 }\n\
             pub struct Peer { flow: Flow }\n\
             pub struct Peers { rows: Vec<Peer> }\n\
             pub struct Engine { peers: Peers, n: u8 }\n\
             pub struct Session { engine: Engine }\n\
             pub struct Spare { peers: Peers }\n\
             pub type Named = Peers;\n\
             pub struct Aliased { peers: Named }\n\
             #[repr(transparent)]\npub struct View(Peers);\n\
             pub struct Lend<'a> { peer: &'a mut Peer, flow: &'a Flow, raw: *mut Flow }\n\
             pub struct Twin { flow: Flow }\n\
             pub struct Bytes { b: Vec<u8> }\n\
             pub struct Buf(Bytes);\n\
             pub struct Sample { payload: Bytes, n: u8 }\n\
             pub struct Block<M> { b: Vec<u8>, of: PhantomData<M> }\n\
             pub type Pooled = Block<u8>;\n\
             pub struct Entries(Pooled);\n\
             pub struct Row { entries: Pooled, n: u8 }\n\
             pub struct Seen<'a>(&'a Pooled);\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let set = |keys: &[&str]| -> BTreeSet<usize> { keys.iter().map(|k| id(&g, k)).collect() };
        let names = |found: std::collections::BTreeMap<usize, String>| -> Vec<String> {
            found.keys().map(|&h| g.defs[h].key()).collect()
        };
        let owner = set(&["a::Flow", "a::Peer", "a::Peers"]);
        // The owner's types hold the state; the type that places the table and the session around
        // it keep it, a borrow views it, and a second copy of the record outside is a holder.
        assert_eq!(
            names(g.holders(&holdings, &set(&["a::Flow"]), &owner)),
            ["a::Flow", "a::Peer", "a::Peers", "a::Twin"]
        );
        let placed: Vec<String> = g
            .placements(&holdings, &owner)
            .iter()
            .map(|p| match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            })
            .collect();
        assert_eq!(
            placed,
            ["a::Engine.peers", "a::Spare.peers", "a::Aliased.peers"]
        );
        // A type of one field that holds the value is the value again; one of more contains it.
        let value = set(&["a::Bytes"]);
        assert_eq!(
            names(g.forms(&holdings, &value, &value)),
            ["a::Bytes", "a::Buf"]
        );
        // An alias of the value names it: a type of one field through it is a form, the alias is
        // none, and a type of more fields or a borrow through it is as without one.
        let value = set(&["a::Block"]);
        assert_eq!(
            names(g.forms(&holdings, &value, &value)),
            ["a::Block", "a::Entries"]
        );
    }

    #[test]
    fn a_table_of_the_owner_s_rows_places_them_and_a_shared_part_holds_nothing() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Common { sn: u32 }\n\
             pub struct Slot { common: Common, n: u8 }\n\
             pub struct Row { common: Common }\n\
             pub struct Dispatcher { members: Vec<Slot> }\n\
             pub struct Rows<T, const N: usize> { rows: [Option<T>; N] }\n\
             pub struct Slots { rows: Rows<Slot, 4> }\n\
             pub struct Kept { slot: Slot }\n\
             pub struct Other { common: Common }\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let set = |keys: &[&str]| -> BTreeSet<usize> { keys.iter().map(|k| id(&g, k)).collect() };
        let owner = set(&["a::Slot"]);
        let found: Vec<String> = g
            .holders(&holdings, &owner, &owner)
            .keys()
            .map(|&h| g.defs[h].key())
            .collect();
        // The table of the owner's rows is its place; a row held by value elsewhere is kept
        // twice; a part the row shares with another entity's row is neither's state.
        assert_eq!(found, ["a::Slot", "a::Kept"]);
        let placed: Vec<String> = g
            .placements(&holdings, &owner)
            .iter()
            .map(|p| match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            })
            .collect();
        assert_eq!(placed, ["a::Dispatcher.members", "a::Rows"]);
    }

    #[test]
    fn a_use_found_through_an_alias_reads_its_arguments_as_the_alias_was_given_them() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub trait Storage { type Cols<T>; }\n\
             pub struct Heap;\n\
             impl Storage for Heap { type Cols<T> = Vec<T>; }\n\
             pub struct Map<T, P: Storage> { cols: P::Cols<T> }\n\
             pub struct Row { sn: u32 }\n\
             pub type Filters<P> = Map<Row, P>;\n\
             pub trait Presence { type Table<T>; }\n\
             pub struct Present;\n\
             impl Presence for Present { type Table<T> = T; }\n\
             pub trait Callbacks { type Presence: Presence; }\n\
             pub struct App;\n\
             impl Callbacks for App { type Presence = Present; }\n\
             pub type Kept<F, P> = <<F as Callbacks>::Presence as Presence>::Table<Filters<P>>;\n\
             pub struct Tables<F: Callbacks, P: Storage> { filters: Kept<F, P> }\n\
             pub struct Hold { tables: Tables<App, Heap> }\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = [id(&g, "a::Row")].into_iter().collect();
        let found: Vec<String> = g
            .holders(&holdings, &owner, &owner)
            .keys()
            .map(|&h| g.defs[h].key())
            .collect();
        assert_eq!(found, ["a::Row"]);
        // The policy `Hold` gives the tables keeps the rows in the map's columns: `P` of
        // `Filters` is read as `Kept` was given it, and `Kept`'s as `Hold` gave the tables.
        let placed: Vec<String> = g
            .placements(&holdings, &owner)
            .iter()
            .map(|p| match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            })
            .collect();
        assert_eq!(placed, ["a::Map"]);
    }

    #[test]
    fn a_table_named_in_the_arguments_of_a_parameter_s_associated_type_keeps_its_rows() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Rows<T> { rows: [Option<T>; 4] }\n\
             pub struct Row { sn: u32 }\n\
             pub trait Presence { type Table<T>; }\n\
             pub trait Callbacks { type Presence: Presence; }\n\
             pub struct Set<F: Callbacks> { rows: <F::Presence as Presence>::Table<Rows<Row>>, n: u8 }\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = [id(&g, "a::Row")].into_iter().collect();
        // No user says what `F::Presence` is, and the table the set names keeps the rows
        // whichever it is; whether the set holds that table waits for such a user.
        let placed: Vec<String> = g
            .placements(&holdings, &owner)
            .iter()
            .map(|p| match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            })
            .collect();
        assert_eq!(placed, ["a::Rows"]);
        let set = id(&g, "a::Set");
        assert!(holdings[set].iter().all(|h| h.held != id(&g, "a::Rows")));
    }

    #[test]
    fn a_pointer_a_type_s_drop_gives_back_owns_what_it_points_at() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "use core::ptr::NonNull;\n\
             pub struct Row { sn: u32 }\n\
             pub struct Pages<T> { pages: Vec<NonNull<T>>, len: usize }\n\
             impl<T> Drop for Pages<T> {\n\
                 fn drop(&mut self) {\n\
                     for page in self.pages.iter() { unsafe { give(page.cast::<u8>()) } }\n\
                 }\n\
             }\n\
             unsafe fn give(at: NonNull<u8>) { unsafe { alloc::alloc::dealloc(at.as_ptr(), L) } }\n\
             pub struct Seen<T> { at: NonNull<T>, len: usize }\n\
             impl<T> Drop for Seen<T> { fn drop(&mut self) { self.len = 0; } }\n\
             pub struct Counted<T> { at: NonNull<T> }\n\
             impl<T> Clone for Counted<T> { fn clone(&self) -> Self { Self { at: self.at } } }\n\
             impl<T> Drop for Counted<T> {\n\
                 fn drop(&mut self) { unsafe { core::ptr::drop_in_place(self.at.as_ptr()) } }\n\
             }\n\
             pub struct Table { rows: Pages<Row> }\n\
             pub struct Look { row: Seen<Row> }\n\
             pub struct Shares { row: Counted<Row> }\n",
        )]);
        assert_eq!(g.defs[id(&g, "a::Pages")].released, ["pages"]);
        assert!(g.defs[id(&g, "a::Seen")].released.is_empty());
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = [id(&g, "a::Row")].into_iter().collect();
        // The pages `Drop` gives back are the table's own; a pointer kept and not given back
        // is a view.
        let placed: Vec<String> = g
            .placements(&holdings, &owner)
            .iter()
            .map(|p| match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            })
            .collect();
        assert_eq!(placed, ["a::Pages"]);
        let row = id(&g, "a::Row");
        assert!(holdings[id(&g, "a::Seen")].iter().all(|h| h.held != row));
        // A pointer a clone gives back too is counted, shared as an `Arc`'s: a view.
        assert_eq!(g.defs[id(&g, "a::Counted")].released, ["at"]);
        assert!(holdings[id(&g, "a::Counted")].iter().all(|h| h.held != row));
        assert!(holdings[id(&g, "a::Shares")].iter().all(|h| h.held != row));
    }

    #[test]
    fn the_tables_of_one_field_s_policies_and_cfgs_are_one_placement() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub trait Storage { type Cols<T>; }\n\
             pub struct Heap;\n\
             pub struct Lent;\n\
             pub struct Own<T> { rows: Vec<T> }\n\
             pub struct Paged<T> { rows: Vec<T> }\n\
             impl Storage for Heap { type Cols<T> = Own<T>; }\n\
             impl Storage for Lent { type Cols<T> = Paged<T>; }\n\
             pub struct Map<T, P: Storage> { cols: P::Cols<T> }\n\
             pub struct Row { sn: u32 }\n\
             pub struct A { m: Map<Row, Heap> }\n\
             pub struct B { m: Map<Row, Lent> }\n\
             pub struct Two { first: Vec<Row>, second: Vec<Row> }\n\
             pub trait Growth { type Fixed<T>; type Rows<T>; }\n\
             pub struct Inline<T>([T; 4]);\n\
             pub struct Grow;\n\
             impl Growth for Grow { type Fixed<T> = Inline<T>; type Rows<T> = Vec<T>; }\n\
             pub struct Peers<T, G: Growth> { fixed: G::Fixed<T>, grown: G::Rows<T> }\n\
             pub struct Group { peers: Peers<Row, Grow> }\n\
             pub struct Alt {\n\
                 #[cfg(feature = \"x\")]\n\
                 rows: Vec<Row>,\n\
                 #[cfg(not(feature = \"x\"))]\n\
                 rows: [Row; 4],\n\
             }\n",
        )]);
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = [id(&g, "a::Row")].into_iter().collect();
        let placements = g.placements(&holdings, &owner);
        let name = |index: usize| {
            let p = &placements[index];
            match p.field {
                Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                None => g.defs[p.at].key(),
            }
        };
        let mut groups: Vec<(Vec<String>, Option<String>)> = g
            .placement_groups(&placements)
            .into_iter()
            .map(|(members, why)| (members.into_iter().map(name).collect(), why))
            .collect();
        groups.sort();
        // Each impl of the one associated type gives the map's one column its table, a table's
        // column is the table's, and one build has one of the fields of one name; two fields of
        // other names are two places.
        assert_eq!(
            groups,
            [
                (
                    vec!["a::Alt.rows".to_string(), "a::Alt.rows".to_string()],
                    Some("a::Alt.rows under exclusive cfgs".to_string())
                ),
                (
                    vec!["a::Inline".to_string(), "a::Peers".to_string()],
                    Some("columns of a::Peers".to_string())
                ),
                (
                    vec!["a::Own".to_string(), "a::Paged".to_string()],
                    Some("Cols of a::Map".to_string())
                ),
                (vec!["a::Two.first".to_string()], None),
                (vec!["a::Two.second".to_string()], None),
            ]
        );
    }

    #[test]
    fn a_place_is_in_a_build_its_module_file_and_field_cfgs_let_in() {
        let g = with(&[
            (
                "crates/a/src/lib.rs",
                "#[cfg(feature = \"coop\")]\n\
                 mod coop;\n\
                 #[cfg(not(feature = \"coop\"))]\n\
                 pub mod tok { pub struct Inner { tables: Vec<crate::Row> } }\n\
                 pub struct Row { sn: u32 }\n\
                 pub struct Both {\n\
                     #[cfg(feature = \"x\")]\n\
                     first: Vec<Row>,\n\
                     #[cfg(any(feature = \"x\", unix))]\n\
                     second: Vec<Row>,\n\
                 }\n",
            ),
            (
                "crates/a/src/coop.rs",
                "#![cfg(not(feature = \"tok\"))]\n\
                 pub struct AppHold { app: Vec<crate::Row> }\n",
            ),
        ]);
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = [id(&g, "a::Row")].into_iter().collect();
        let placements = g.placements(&holdings, &owner);
        let live = |features: &[&str]| -> Vec<String> {
            let features: BTreeSet<String> = features.iter().map(|f| f.to_string()).collect();
            let mut names: Vec<String> = placements
                .iter()
                .filter(|p| g.placed_with(p, &features))
                .map(|p| match p.field {
                    Some(f) => format!("{}.{}", g.defs[p.at].key(), g.defs[p.at].fields[f].name),
                    None => g.defs[p.at].key(),
                })
                .collect();
            names.sort();
            names
        };
        // A predicate the target decides (`unix`) is taken to hold; the module declaration's
        // `cfg` and the file's own `#![cfg]` hold the file's types out of a build they refuse.
        assert_eq!(live(&[]), ["a::Both.second", "a::tok::Inner.tables"]);
        assert_eq!(live(&["coop"]), ["a::Both.second", "a::coop::AppHold.app"]);
        assert_eq!(live(&["coop", "tok"]), ["a::Both.second"]);
        assert_eq!(
            live(&["x"]),
            ["a::Both.first", "a::Both.second", "a::tok::Inner.tables"]
        );
    }

    #[test]
    fn a_value_is_carried_by_the_type_whose_field_or_parameter_keeps_it() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Config { port: u16 }\n\
             pub struct Place<F> { f: F }\n\
             pub struct Head<F> { place: Place<F> }\n\
             pub struct Session { head: Head<Config>, by: &'static Config, at: *const Config, \
             kind: core::marker::PhantomData<Config> }\n\
             pub struct Input { config: Option<Box<Config>> }\n\
             pub trait Engine { type Cfg; type Other; }\n\
             pub struct Coop;\n\
             impl Engine for Coop { type Cfg = core::cell::Cell<Config>; type Other = u8; }\n\
             pub struct Half<E: Engine> { cfg: E::Cfg, other: E::Other }\n\
             pub type Named = Config;\n\
             pub struct Planned { all: [Named; 2] }\n\
             pub struct Handle { id: u32 }\n",
        )]);
        let value: BTreeSet<usize> = [id(&g, "a::Config")].into_iter().collect();
        let mut found: Vec<(String, String)> = g
            .carriers(&value)
            .into_iter()
            .map(|(d, why)| (g.defs[d].key(), why))
            .collect();
        found.sort();
        // Head keeps it as its parameter, and Place only as Head's: no field of Session names it
        // but as Head's argument, and a borrow, a pointer and a marker carry none.
        assert_eq!(
            found,
            [
                (
                    "a::Half".to_string(),
                    "Half.cfg projects a::<Coop as Engine>::Cfg, which carries it".to_string()
                ),
                (
                    "a::Head".to_string(),
                    "a parameter of Head given by Session.head names a::Config".to_string()
                ),
                (
                    "a::Input".to_string(),
                    "Input.config names a::Config".to_string()
                ),
                (
                    "a::Planned".to_string(),
                    "Planned.all names a::Config".to_string()
                ),
            ]
        );
    }

    /// How `nesting` tells each place of the owner `owner` names, of those `keep` keeps: a place of
    /// its own, or in the place or the owner's type it lies in, with the way down.
    fn nests_of(g: &TypeGraph, owner: &[&str], keep: &dyn Fn(&str) -> bool) -> Vec<String> {
        let holdings = g.holdings(&BTreeSet::new());
        let owner: BTreeSet<usize> = owner.iter().map(|key| id(g, key)).collect();
        let name = |p: &Placement| match p.field {
            Some(f) => format!("{}.{}", g.defs[p.at].name, g.defs[p.at].fields[f].name),
            None => g.defs[p.at].name.clone(),
        };
        let places: Vec<Placement> = g
            .placements(&holdings, &owner)
            .into_iter()
            .filter(|p| keep(&name(p)))
            .collect();
        let mut out: Vec<String> = g
            .nesting(&holdings, &owner, &places, &|_| true)
            .into_iter()
            .zip(&places)
            .map(|(nest, place)| match nest {
                None => format!("{}: a place", name(place)),
                Some(Nest {
                    outer: Outer::Place(index),
                    chain,
                }) => format!(
                    "{}: in {} by {}",
                    name(place),
                    name(&places[index]),
                    chain.join(" > ")
                ),
                Some(Nest {
                    outer: Outer::Owner(kept),
                    chain,
                }) => format!(
                    "{}: in {} by {}",
                    name(place),
                    g.defs[kept].name,
                    chain.join(" > ")
                ),
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_table_a_transparent_view_of_the_owner_finds_lies_in_the_place_that_keeps_the_owner() {
        let lib = |extra: &'static str| -> &'static str {
            Box::leak(
                format!(
                    "pub trait Presence {{ type Table<T>; }}\n\
                     pub enum Present {{}}\n\
                     pub enum Absent {{}}\n\
                     impl Presence for Present {{ type Table<T> = T; }}\n\
                     impl Presence for Absent {{ type Table<T> = Option<Box<T>>; }}\n\
                     pub struct Rows<T> {{ rows: [T; 4] }}\n\
                     pub struct Gets<T> {{ slots: Rows<T> }}\n\
                     pub struct Tables<P: Presence> {{ gets: <P as Presence>::Table<Gets<Get>>, \
                     keys: Rows<Get> }}\n\
                     pub struct Get {{ sn: u32 }}\n\
                     pub struct Hold {{ app: Tables<Present> }}\n{extra}"
                )
                .into_boxed_str(),
            )
        };
        let owner = ["a::Tables", "a::Get"];
        // A view of the tables under another name finds their rows as the tables do: the table
        // lies in the place that keeps the tables.
        let viewed = with(&[(
            "crates/a/src/lib.rs",
            lib("#[repr(transparent)]\npub struct View<P: Presence>(Tables<P>);\n"),
        )]);
        assert_eq!(
            nests_of(&viewed, &owner, &|_| true),
            [
                "Hold.app: a place",
                "Rows: in Hold.app by Hold.app > Tables > Rows"
            ]
        );
        // A transparent type of the table itself is no view of the owner: the table stays a place.
        let bare = with(&[(
            "crates/a/src/lib.rs",
            lib("#[repr(transparent)]\npub struct Bare(Rows<Get>);\n"),
        )]);
        assert_eq!(
            nests_of(&bare, &owner, &|_| true),
            ["Hold.app: a place", "Rows: a place"]
        );
    }

    #[test]
    fn a_place_of_the_owner_s_rows_lies_in_the_place_that_keeps_the_owner() {
        let lib = |extra: &'static str| -> &'static str {
            Box::leak(
                format!(
                    "pub trait Storage {{ type Cols<T>; type Lend<R>; }}\n\
                     pub struct Heap;\n\
                     pub struct Lent;\n\
                     pub struct Handle(u32);\n\
                     pub struct Own<T> {{ rows: Vec<T> }}\n\
                     pub struct Span<T> {{ at: u32, kind: core::marker::PhantomData<T> }}\n\
                     impl Storage for Heap {{ type Cols<T> = Own<T>; type Lend<R> = (); }}\n\
                     impl Storage for Lent {{ type Cols<T> = Span<T>; type Lend<R> = Handle; }}\n\
                     pub struct Map<T, P: Storage> {{ cols: P::Cols<T> }}\n\
                     pub struct Rows<T> {{ rows: [T; 4] }}\n\
                     pub struct Layout<P: Storage> {{ gets: Rows<Row>, held: [Reply; 2] }}\n\
                     pub struct Tables<P: Storage> {{ gets: Map<Row, P>, rows: P::Lend<Layout<P>> }}\n\
                     pub struct Row {{ sn: u32 }}\n\
                     pub struct Reply {{ sn: u32 }}\n{extra}"
                )
                .into_boxed_str(),
            )
        };
        let nests = |g: &TypeGraph, keep: &dyn Fn(&str) -> bool| {
            nests_of(g, &["a::Tables", "a::Row", "a::Reply"], keep)
        };
        // The rows the owner's tables lend lie in the place that keeps the tables by value.
        let held = with(&[(
            "crates/a/src/lib.rs",
            lib("pub struct Hold { app: Tables<Lent> }\n"),
        )]);
        assert_eq!(
            nests(&held, &|_| true),
            [
                "Hold.app: a place",
                "Layout.held: in Hold.app by Hold.app > Tables > Layout lent > Layout.held",
                "Rows: in Hold.app by Hold.app > Tables > Layout lent > Rows",
            ]
        );
        // Where no place keeps the tables, what they lend is the owner, as one place.
        let bare = with(&[("crates/a/src/lib.rs", lib(""))]);
        assert_eq!(
            nests(&bare, &|_| true),
            [
                "Layout.held: in Tables by Tables > Layout lent > Layout.held",
                "Rows: in Tables by Tables > Layout lent > Rows",
            ]
        );
        // A type that keeps rows of the owner's kind in a table of its own: the table is no part of
        // the place that keeps the owner, and stays a place.
        let spare = with(&[(
            "crates/a/src/lib.rs",
            lib("pub struct Hold { app: Tables<Lent> }\npub struct Spare { rows: Rows<Row> }\n"),
        )]);
        assert_eq!(
            nests(&spare, &|_| true),
            [
                "Hold.app: a place",
                "Layout.held: in Hold.app by Hold.app > Tables > Layout lent > Layout.held",
                "Rows: a place",
            ]
        );
    }

    #[test]
    fn a_projection_that_comes_back_to_itself_ends_and_carries_nothing() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Config { port: u16 }\n\
             pub trait Engine { type Next; }\n\
             pub struct Loop;\n\
             pub struct Ping;\n\
             pub struct Pong;\n\
             impl Engine for Loop { type Next = <Loop as Engine>::Next; }\n\
             impl Engine for Ping { type Next = <Pong as Engine>::Next; }\n\
             impl Engine for Pong { type Next = Option<<Ping as Engine>::Next>; }\n\
             pub struct Half<E: Engine> { next: E::Next }\n\
             pub trait Chain { type Link; type Hop; }\n\
             pub struct A;\n\
             pub struct B;\n\
             impl Chain for A { type Link = <B as Chain>::Hop; type Hop = u8; }\n\
             impl Chain for B { type Link = u8; type Hop = [Config; 2]; }\n\
             pub struct Tail<C: Chain> { link: C::Link }\n",
        )]);
        let value: BTreeSet<usize> = [id(&g, "a::Config")].into_iter().collect();
        let found: Vec<(String, String)> = g
            .carriers(&value)
            .into_iter()
            .map(|(d, why)| (g.defs[d].key(), why))
            .collect();
        // The associated types that project one another, or themselves, end in none that names
        // the value; one that projects another that names it carries it, whatever the order.
        assert_eq!(
            found,
            [(
                "a::Tail".to_string(),
                "Tail.link projects a::<A as Chain>::Link, which carries it".to_string()
            )]
        );
    }

    #[test]
    fn a_generic_an_associated_type_gives_the_value_to_carries_it_where_a_field_projects_it() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Config { port: u16 }\n\
             pub struct Head<F> { f: F }\n\
             pub struct Wrap<F> { f: F }\n\
             pub struct Kept<F> { f: F }\n\
             pub trait Engine { type Cfg; type Deep; type Spare; }\n\
             pub struct Coop;\n\
             pub struct Tok;\n\
             impl Engine for Coop { type Cfg = Head<Config>; type Deep = u8; type Spare = u8; }\n\
             impl Engine for Tok { type Cfg = <Tok as Engine>::Deep; type Deep = Wrap<Config>; \
             type Spare = Kept<Config>; }\n\
             pub struct Half<E: Engine> { cfg: E::Cfg }\n",
        )]);
        let value: BTreeSet<usize> = [id(&g, "a::Config")].into_iter().collect();
        let found: Vec<(String, String)> = g
            .carriers(&value)
            .into_iter()
            .map(|(d, why)| (g.defs[d].key(), why))
            .collect();
        // Half keeps what Head and Wrap keep and names neither; Kept is given it by an associated
        // type no field projects, and is kept nowhere.
        assert_eq!(
            found,
            [
                (
                    "a::Head".to_string(),
                    "a parameter of Head given by a::<Coop as Engine>::Cfg names a::Config"
                        .to_string()
                ),
                (
                    "a::Wrap".to_string(),
                    "a parameter of Wrap given by a::<Tok as Engine>::Deep names a::Config"
                        .to_string()
                ),
            ]
        );
    }

    #[test]
    fn an_instance_of_a_generic_owner_is_held_only_where_it_is_given_its_arguments() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Face;\n\
             pub struct Group;\n\
             pub struct Common { sn: u32 }\n\
             pub struct Row<K> { common: Common, kind: core::marker::PhantomData<K> }\n\
             pub struct Rows<K> { rows: [Row<K>; 4] }\n\
             pub type FaceRow = Row<Face>;\n\
             pub struct Link { row: FaceRow }\n\
             pub struct Links { all: Rows<Face> }\n\
             pub struct Member { row: Row<Group> }\n\
             pub struct Members { all: Rows<Group> }\n",
        )]);
        let all = g.holdings(&BTreeSet::new());
        let read = |key: &str| -> (Vec<String>, Vec<String>) {
            let (owner, instances) = g.find_instance(key).expect("the key is read");
            let owner: BTreeSet<usize> = owner.into_iter().collect();
            let held = if instances.is_empty() {
                all.clone()
            } else {
                g.instance_holdings(&all, &instances)
            };
            let mut holders: Vec<String> = g
                .holders(&held, &BTreeSet::new(), &owner)
                .into_keys()
                .map(|d| g.defs[d].name.clone())
                .collect();
            holders.sort();
            let mut places: Vec<String> = g
                .placements(&held, &owner)
                .iter()
                .map(|p| match p.field {
                    Some(f) => format!("{}.{}", g.defs[p.at].name, g.defs[p.at].fields[f].name),
                    None => g.defs[p.at].name.clone(),
                })
                .collect();
            places.sort();
            (holders, places)
        };
        // Each instance is held where it is given its argument: through the generic table that
        // passes its own on, and through an alias that names it.
        assert_eq!(
            read("a::Row<a::Group>"),
            (
                vec!["Member".to_string(), "Row".into()],
                vec!["Rows.rows".to_string()]
            )
        );
        assert_eq!(
            read("a::Row<a::Face>"),
            (
                vec!["Row".to_string()],
                vec!["Link.row".to_string(), "Rows.rows".into()]
            )
        );
        // A key with no arguments names every instance.
        assert_eq!(
            read("a::Row"),
            (
                vec!["Member".to_string(), "Row".into()],
                vec!["Link.row".to_string(), "Rows.rows".into()]
            )
        );
        assert_eq!(super::base_key("a::Row<a::Face>"), "a::Row");
        assert_eq!(
            g.find_instance("a::Row<a::Nope>"),
            Err(
                "a::Row<a::Nope> gives a::Nope, which names no type of the crates read".to_string()
            )
        );
        assert_eq!(
            g.find_instance("a::Row<a::Face, a::Group>"),
            Err(
                "a::Row<a::Face, a::Group> gives 2 argument(s) to a::Row, which takes 1 type \
                 parameter(s)"
                    .to_string()
            )
        );
        assert_eq!(
            g.find_instance("a::Row<a::Face"),
            Err("a::Row<a::Face opens an argument list it does not close".to_string())
        );
    }

    #[test]
    fn a_projection_is_answered_by_the_impls_of_its_trait_alone() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub struct Config { port: u16 }\n\
             pub trait Callbacks { type Fixed; }\n\
             pub trait Growth { type Fixed; }\n\
             pub trait Hooks: Callbacks {}\n\
             pub trait Store where Self: Growth {}\n\
             pub struct Pico;\n\
             pub struct Grow;\n\
             impl Callbacks for Pico { type Fixed = Config; }\n\
             impl Growth for Grow { type Fixed = u8; }\n\
             pub struct Rows<G: Growth> { fixed: G::Fixed }\n\
             pub struct Kept<S: Store> { fixed: S::Fixed }\n\
             pub struct Other { fixed: <Grow as Growth>::Fixed }\n\
             pub struct Asked<C> where C: Callbacks { fixed: C::Fixed }\n\
             pub struct Through<H: Hooks> { fixed: H::Fixed }\n\
             pub struct Named { fixed: <Pico as Callbacks>::Fixed }\n",
        )]);
        let value: BTreeSet<usize> = [id(&g, "a::Config")].into_iter().collect();
        let mut found: Vec<(String, String)> = g
            .carriers(&value)
            .into_iter()
            .map(|(d, why)| (g.defs[d].key(), why))
            .collect();
        found.sort();
        // Two traits give an associated type of one name, and only Callbacks's impl gives the
        // value: a projection through a parameter bounded by Growth, or by a trait whose
        // supertrait it is, or a qualified path naming it, reads none of it.
        let why = |field: &str| {
            format!("{field} projects a::<Pico as Callbacks>::Fixed, which carries it")
        };
        assert_eq!(
            found,
            [
                ("a::Asked".to_string(), why("Asked.fixed")),
                ("a::Named".to_string(), why("Named.fixed")),
                ("a::Through".to_string(), why("Through.fixed")),
            ]
        );
    }

    #[test]
    fn a_generic_that_keeps_nothing_of_its_parameter_carries_none_of_it() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "use core::ptr::NonNull;\n\
             pub struct Config { port: u16 }\n\
             pub struct InRow<T: ?Sized>(NonNull<T>);\n\
             pub struct Owned<T> { at: NonNull<T> }\n\
             impl<T> Drop for Owned<T> {\n\
                 fn drop(&mut self) { unsafe { core::ptr::drop_in_place(self.at.as_ptr()) } }\n\
             }\n\
             pub struct Shared<T> { at: std::sync::Arc<T> }\n\
             pub struct Marker<T> { kind: core::marker::PhantomData<T> }\n\
             pub struct Link<T> { row: InRow<T> }\n\
             pub struct Wrap<T> { t: T }\n\
             pub struct Deep<T> { inner: Box<Wrap<T>> }\n\
             pub struct List<T> { next: Option<Box<List<T>>>, t: T }\n\
             pub struct Tx { row: InRow<Config>, owned: Owned<Config>, shared: Shared<Config>, \
             marker: Marker<Config>, link: Link<Config>, deep: Deep<Config>, list: List<Config>, \
             arc: std::sync::Arc<Config> }\n",
        )]);
        let value: BTreeSet<usize> = [id(&g, "a::Config")].into_iter().collect();
        let mut found: Vec<(String, String)> = g
            .carriers(&value)
            .into_iter()
            .map(|(d, why)| (g.defs[d].key(), why))
            .collect();
        found.sort();
        // A pointer, one kept through another generic type, a shared pointer and a marker keep
        // nothing; a pointer the type's `Drop` gives back keeps it, and so do a type that keeps
        // it in another and one that holds itself through a box.
        assert_eq!(
            found,
            [
                (
                    "a::Deep".to_string(),
                    "a parameter of Deep given by Tx.deep names a::Config".to_string()
                ),
                (
                    "a::List".to_string(),
                    "a parameter of List given by Tx.list names a::Config".to_string()
                ),
                (
                    "a::Owned".to_string(),
                    "a parameter of Owned given by Tx.owned names a::Config".to_string()
                ),
            ]
        );
    }

    #[test]
    fn rows_a_policy_lends_through_a_handle_are_the_table_its_other_policies_keep() {
        let fixture = |third: &'static str| {
            let lib: &'static str = Box::leak(
                format!(
                    "pub trait Storage {{ type Cols<T>; type Lend<R>; }}\n\
                     pub struct Heap;\n\
                     pub struct Lent;\n\
                     pub struct Handle(u32);\n\
                     pub struct Own<T> {{ rows: Vec<T> }}\n\
                     pub struct Span<T> {{ at: u32, kind: core::marker::PhantomData<T> }}\n\
                     impl Storage for Heap {{ type Cols<T> = Own<T>; type Lend<R> = (); }}\n\
                     impl Storage for Lent {{ type Cols<T> = Span<T>; type Lend<R> = Handle; }}\n\
                     pub struct Map<T, P: Storage> {{ cols: P::Cols<T> }}\n\
                     pub struct Rows<T> {{ rows: [T; 4] }}\n\
                     pub struct Layout<P: Storage> {{ filters: Rows<Row> }}\n\
                     pub struct Tables<P: Storage> {{ filters: Map<Row, P>, rows: P::Lend<Layout<P>> }}\n\
                     pub struct A {{ t: Tables<Heap> }}\n\
                     pub struct B {{ t: Tables<Lent> }}\n\
                     pub struct Row {{ sn: u32 }}\n{third}"
                )
                .into_boxed_str(),
            );
            with(&[("crates/a/src/lib.rs", lib)])
        };
        let groups = |g: &TypeGraph| -> Vec<(Vec<String>, Option<String>)> {
            let holdings = g.holdings(&BTreeSet::new());
            let owner: BTreeSet<usize> = [id(g, "a::Row")].into_iter().collect();
            let placements = g.placements(&holdings, &owner);
            let mut out: Vec<(Vec<String>, Option<String>)> = g
                .placement_groups(&placements)
                .into_iter()
                .map(|(members, why)| {
                    let mut names: Vec<String> = members
                        .into_iter()
                        .map(|m| g.defs[placements[m].at].key())
                        .collect();
                    names.sort();
                    (names, why)
                })
                .collect();
            out.sort();
            out
        };
        let one = fixture("");
        one.holdings(&BTreeSet::new());
        assert_eq!(
            one.lent_layouts()
                .keys()
                .map(|&d| one.defs[d].key())
                .collect::<Vec<_>>(),
            ["a::Layout"]
        );
        // Heap keeps the rows in its columns and lends none; Lent lends them through a handle
        // and its columns are a span of them: one table, one per impl.
        assert_eq!(
            groups(&one),
            [(
                vec!["a::Own".to_string(), "a::Rows".to_string()],
                Some(
                    "Cols of a::Map or the rows Lend of a::Tables lends, one per impl".to_string()
                )
            )]
        );
        // A policy whose columns keep the rows while its handle lends them too keeps them twice.
        let twice = fixture(
            "pub struct Twice;\n\
             impl Storage for Twice { type Cols<T> = Own<T>; type Lend<R> = Handle; }\n",
        );
        assert_eq!(
            groups(&twice),
            [
                (vec!["a::Own".to_string()], None),
                (vec!["a::Rows".to_string()], None)
            ]
        );
    }

    #[test]
    fn a_column_a_storage_policy_names_keeps_its_rows_in_a_collection() {
        let g = with(&[(
            "crates/a/src/lib.rs",
            "pub trait Storage { type Seq<T, const N: usize>; type Column<T, const N: usize>; }\n\
             pub struct Heap;\n\
             impl Storage for Heap {\n\
                 type Seq<T, const N: usize> = Vec<T>;\n\
                 type Column<T, const N: usize> = Bounded<T, N, Heap>;\n\
             }\n\
             pub type Profile = Heap;\n\
             pub struct Bounded<T, const N: usize, P: Storage = Profile> { inner: P::Seq<T, N> }\n\
             pub struct Reply { sn: u32 }\n\
             type Column<P> = <P as Storage>::Column<Reply, 4>;\n\
             pub struct Replies<P: Storage = Profile> { rows: Column<P>, free: u16 }\n\
             pub struct Tables { held: Replies }\n\
             pub struct Own(Tables);\n",
        )]);
        let seeds: BTreeSet<usize> = [id(&g, "a::Reply")].into_iter().collect();
        let found = |stores: &[&str]| -> Vec<String> {
            let stores: BTreeSet<usize> = stores.iter().map(|s| id(&g, s)).collect();
            let holdings = g.holdings(&stores);
            g.holders(&holdings, &seeds, &BTreeSet::new())
                .keys()
                .map(|&h| g.defs[h].key())
                .collect()
        };
        // The column keeps the replies in its own collection: it is the table, and the types
        // that hold the table by value (the replies, the tables, a wrapper of them) keep it.
        assert_eq!(found(&[]), ["a::Bounded", "a::Reply"]);
        // A row store's rows are its user's: the replies are the table, and no more.
        assert_eq!(found(&["a::Bounded"]), ["a::Reply", "a::Replies"]);
    }

    #[test]
    fn two_crates_that_name_a_type_alike_or_hold_the_same_types_are_found() {
        let g = with(&[
            ("crates/a/src/lib.rs", "pub struct Up { x: u8 }\npub struct Twin { a: Sn, b: Lease, c: Up }\npub struct Sn;\npub struct Lease;\n"),
            ("crates/b/src/lib.rs", "pub struct Up { y: u16 }\n"),
        ]);
        let crates: BTreeSet<String> = ["a".to_string(), "b".to_string()].into_iter().collect();
        let names: Vec<Vec<String>> = g
            .same_names(&crates)
            .into_iter()
            .map(|ids| ids.into_iter().map(|id| g.defs[id].key()).collect())
            .collect();
        assert_eq!(names, [["a::Up", "b::Up"]]);
        let holdings = g.holdings(&BTreeSet::new());
        assert!(g.shared_holdings(&holdings, &crates, 2, 50).is_empty());
    }
}
