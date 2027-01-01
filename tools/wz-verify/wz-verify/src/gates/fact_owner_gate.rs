// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `fact-owner`: each fact of a session is kept by the layer
//! `docs/c-abi-architecture.md` gives it, and a crate above L3 that keeps rows of a fact another layer
//! owns is a register that only shrinks.
//!
//! P1 of that document ("one fact, one owner") and the thin facade of its step 5 were prose: no
//! gate read where a table was kept, so a fix or a feature added its rows where the defect was,
//! most often in the cooperative engine, and the layers above L3 grew tables of their own. This
//! gate reads every type and static of the crates above L3 by the grammar, finds each one that
//! keeps rows (a collection, an array or a slice of rows, a row store of the session core), and
//! holds it to the register `deploy/fact_owners.json`:
//!
//! - `layers`: the layer of each crate above L3, with the sentence of the design that gives it. Every
//!   crate named `wz-capi-*` or `wz-runtime-*` is there or in `outside`, with why.
//! - `facts`: each fact of the session, the layer that owns it and the modules it is kept in, with
//!   the sentence of the design that says so (`basis`: a file, a line and words that line holds).
//! - `primitives`: the row stores a type names to keep rows (`SlotMap`, `BoundedVec`, ...),
//!   each with the file that defines it. A store's own storage is no holder: what it holds is
//!   its user's. Storage an object lays its rows in is bytes by its shape, as a payload is, so it is
//!   kept in a type listed here (`RowStorage`).
//! - `repay`: the holders that keep a fact another layer owns, each group with the fact and the
//!   section of the design (or the debt) that moves it. A holder that is not listed is a finding.
//!   How many are listed is a count of [`Gate::counts`]: a landing that raises main's is refused.
//! - `paid`: the holders that left `repay`. One that comes back outside its owner's module
//!   is a finding, listed or not.
//!
//! A holder is owned where some fact the register gives the crate's layer is kept in a module at
//! or above the holder's module, in its type or in its field. What exists only in a test build is
//! not read.
//!
//! A holder is a field or static whose own type names rows, each name read as the module it is
//! written in reads it ([`wz_corpus::type_graph`]): two modules may give one name to two types. An
//! alias is followed in the crate that defines it alone.
//! A field whose type keeps rows in a field of its own (an engine state of session core tables) is
//! not followed by this stage, nor is one record kept by value: the entity stage below follows
//! both.
//!
//! ## Entities
//!
//! - `entities`: each entity of the session (a link, a declaration, a payload, ...): its `kind`
//!   (`record` or `value`), the record zenoh-pico keeps it in (`pico`, `` `<path>` @ `<its
//!   definition>` ``, an anchor the upstream citation gate resolves in the submodule), its
//!   `owner` (the types of the one row of one table that is to keep it, or of the one form a
//!   value is to have) and its `placement` (the one field that holds the owner, `<type>.<field>`;
//!   none for a value), the ONE- row of the size register that moves it there and that row's
//!   lane, its `seeds` (the types that are its state, or the forms a value has now; one the tree
//!   defines no more was folded into the owner and is counted gone, as an owner not written yet is
//!   named, with no finding) and where they
//!   were read (`seeds_from`, a lane or its table), its `identity` (the ids that name one of it,
//!   each `Copy`) and its `holders` (of a value: its forms).
//! - `duplicates`: the groups of types that keep one state twice, one of them a holder of an
//!   entity, found with no seed of the others.
//!
//! The holders are read from the type graph of every crate in an image (the layers of
//! `deploy/crate_layers.toml` but `test` and `tool`), each path resolved as rustc resolves it
//! ([`wz_corpus::type_graph`]). To hold is to own: a RECORD is a seed, or a type a field of which
//! holds a record by value: through `Option`, `Box`, a cell, and a generic type of the workspace
//! as its own fields use its parameter (`RowRoom<RowSession>` keeps a session), and through an
//! associated type of a parameter as the impl for its argument gives it
//! (`SessionTables<CoopRows>` keeps what `<CoopRows as RowCallbacks>::Subscriber` is, and
//! `<P as Storage>::VecColumn<Row, N>` keeps rows as the policy's column does). A TABLE is a type a
//! field of which holds a record, a table or an owner's type in an array, a slice or a collection.
//! An id, alone or in a collection, is a handle; a borrow (`&`, `&mut`), a raw pointer, `Rc`,
//! `Arc`, `Weak` and `NonNull` are views of what another keeps, so a type of borrows alone keeps
//! nothing, but for a raw pointer or a `NonNull` in a field the type's `Drop` gives back (the
//! field reaches `dealloc`, `drop_in_place`, `from_raw`, `from_raw_parts`, or a function that
//! passes a parameter to one): that pointer owns what it points at, as a `Box` does, unless the
//! type is `Clone`, whose clones give the pointer back too: counted and shared, as an `Arc`'s. A
//! type that holds a table by value only keeps that table (a session keeps its tables) and is
//! neither. The owner's types hold the state and spread it to none: the field that holds
//! the owner's outermost type (one no type of the owner holds and none keeps in a collection) by
//! value PLACES it, and that type and the types around it are holders only by a record of their
//! own; a `#[repr(transparent)]` type is the owner under another name and places nothing. The
//! owner's other types are its rows, records: one held by value outside the owner is kept twice. A
//! generic table that keeps the rows it is given places them. The tables the impls of one
//! associated type give one field (`SlotMap`'s `P::SlotColumns`) are one place, one per build,
//! a table an associated type of another table's field gives is that table's column, one place
//! with it (`PeerRows`' `G::Fixed`), a table that lies in a layout of lent rows (a type named
//! only as the argument of a policy's associated type every impl answers with a unit or a
//! handle, `P::Lend<SessionRows<F, P>>`) is one place with the table an associated type of the
//! same policy gives the same rows where each impl keeps them in one at most (the heap policy's
//! `SlotColumns`, the lending policy's `Lend`), and the fields of one type of one name (each
//! under its own `cfg`) are one place; the report names the field, the table or the `cfg` that makes them one.
//! Places are counted form by form: each program of `deploy/crate_layers.toml`'s `[[form]]` rows
//! and of `deploy/image_forms.toml`'s (the images' forms `scripts/lib/wz_config.py --write`
//! derives, a profile's resolved) but the `test` and `tool` layers' links the packages its
//! `cargo tree` lists, each with the
//! features it lists, and a place is in it when its crate is linked and no `cfg` of its module
//! declarations, file, type or field is refused by those features. A second place in one form
//! beside the first is the state kept twice there. A VALUE is carried,
//! not kept: its forms are its seeds and owner's types and each type of one field that holds a form
//! by value (the value again under another name); a type of more fields that holds one contains
//! it, as a sample contains its payload. A name list or a list of field names sees only what its
//! author named, and a ratchet of rows sees no record at all: that is how one link came to be kept
//! by thirteen types in four crates beside this gate. Reading what every field holds through the
//! types of the workspace finds each type that keeps a record, in any layer.
//!
//! Every whole grade (`--check`) holds the register's holders and placements to the computed ones
//! both ways: a type that comes to keep an entity's state, or a field that comes to place its
//! owner, is a finding until it is listed or the state moves to the owner, and one listed that
//! keeps or places none now is a finding until it leaves the list; the same of `duplicates`.
//! It says each entity's verdict too: an entity is GREEN when its holders (its forms) are its owner's
//! types and no others and its owner is placed once at most in every form (in the tree, where the
//! table lists no form). A RED one is a state the register lists and a step is to move, so it is
//! said and fails no run: what fails one is a holder or a group the register does not list. A
//! duplicate is a group of types of one name in two crates or
//! more, or a pair of types of two crates whose fields hold at least two of the same types of the
//! workspace, half or more of all either holds (a type more than fifty types hold is the
//! workspace's vocabulary, not counted), of which one holds an entity's state: a name or a set of
//! fields two crates share is evidence of a state kept twice only beside a type known to keep one.
//! `--list entities` prints what the stage finds, a line for each holder, form, placement, the
//! placements that are one place (`one`), the places of each form that has one (`image`) and
//! group.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;
use wz_corpus::shapes::{DefKind, Segment, Shape, SiteKind};
use wz_corpus::type_graph::{
    base_key, keeps_by_value, Def, DefId, Holding, Instance, Outer, Placement, TypeGraph,
};
use wz_corpus::Corpus;

use crate::counts::Parts;
use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report, Tallies, Tally, NO_BASE};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
/// Its designs are those the register quotes; one it comes to quote is added here, or the run
/// fails.
pub const READS: Reads = Reads {
    graph: true,
    paths: &[
        "crates",
        "deploy/crate_layers.toml",
        "deploy/fact_owners.json",
        "deploy/image_forms.toml",
        "docs/c-abi-architecture.md",
        "docs/c-abi-engine-and-memory.md",
        "docs/c-abi-migration",
    ],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures are in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// What the count of the holders in repay reads (`Gate::count_reads`): the register alone.
const COUNT_READS: Reads = Reads {
    graph: false,
    paths: &[REGISTER],
    env: &[],
    outside: &[],
};

/// The register, relative to the root.
pub const REGISTER: &str = "deploy/fact_owners.json";

/// The prefixes of the crates the register must place, above L3 or outside it.
const HELD_PREFIXES: &[&str] = &["wz-capi-", "wz-runtime-"];

/// The layers a crate above L3 can be in: the doors, the port, the engine and the driver.
const UPPER_LAYERS: &[&str] = &["L4", "port", "engine", "L0"];

/// The layers a fact can be owned by.
const OWNER_LAYERS: &[&str] = &["L0", "L2", "L3", "L4"];

/// Collections of rows by element: a sequence of plain numbers or bytes is a buffer.
const SEQUENCES: &[&str] = &[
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
];

/// Collections of rows by key, whatever they map to.
const MAPS: &[&str] = &[
    "BTreeMap",
    "HashMap",
    "IndexMap",
    "FnvIndexMap",
    "LinearMap",
];

/// The element types that make a sequence or an array a buffer rather than rows: numbers,
/// characters, the C types of the same, and what wraps one of them without adding a row.
const SCALARS: &[&str] = &[
    "u8",
    "u16",
    "u32",
    "u64",
    "u128",
    "usize",
    "i8",
    "i16",
    "i32",
    "i64",
    "i128",
    "isize",
    "f32",
    "f64",
    "bool",
    "char",
    "str",
    "c_void",
    "c_char",
    "c_schar",
    "c_uchar",
    "c_short",
    "c_ushort",
    "c_int",
    "c_uint",
    "c_long",
    "c_ulong",
    "c_longlong",
    "c_ulonglong",
    "c_float",
    "c_double",
    "NonNull",
    "PhantomData",
];

/// Wrappers that hold one value of their argument and add no row.
const SCALAR_WRAPPERS: &[&str] = &[
    "MaybeUninit",
    "Cell",
    "UnsafeCell",
    "Option",
    "Wrapping",
    "ManuallyDrop",
];

/// How deep an alias is followed before it is read as no holder.
const ALIAS_DEPTH: usize = 8;

/// One crate of `layers`.
#[derive(Debug)]
struct Layered {
    krate: String,
    layer: String,
}

/// One fact of `facts`.
#[derive(Debug)]
struct Fact {
    id: String,
    owner: String,
    modules: Vec<String>,
}

/// One group of `repay`.
#[derive(Debug)]
struct Repay {
    module: String,
    fact: String,
    sites: Vec<String>,
}

/// The register, read.
#[derive(Debug, Default)]
struct Register {
    layers: Vec<Layered>,
    outside: Vec<String>,
    primitives: BTreeMap<String, String>,
    facts: Vec<Fact>,
    repay: Vec<Repay>,
    paid: Vec<String>,
    entities: Vec<Entity>,
    duplicates: Vec<Duplicate>,
    carried: Vec<Carried>,
}

/// A value the register bounds: the types that carry it by value are `within` and no other
/// (`TypeGraph::carriers`).
#[derive(Clone, Debug)]
struct Carried {
    value: String,
    within: Vec<String>,
}

/// A holder: a field or a static of a crate above L3 that keeps rows.
#[derive(Clone, Debug)]
pub struct Holder {
    /// `<crate>::<module>`, the crate named as its directory.
    pub module: String,
    /// `<Type>.<field>`, or the static's name.
    pub site: String,
    pub file: String,
    pub line: usize,
    /// What in its type keeps the rows (`Vec`, `[_; N]`, a store's name).
    pub rows: String,
    pub layer: String,
}

impl Holder {
    /// `<crate>::<module>::<site>`.
    pub fn key(&self) -> String {
        format!("{}::{}", self.module, self.site)
    }
}

/// What a grade found.
#[derive(Debug, Default)]
pub struct Graded {
    pub findings: Vec<String>,
    pub holders: Vec<Holder>,
    pub owned: usize,
    pub waiting: usize,
    pub crates: usize,
    /// What the entity stage found; none of a grade that reads less than the whole tree.
    pub entities: Option<Entities>,
}

fn text_of<'v>(value: &'v Value, key: &str, at: &str) -> Result<&'v str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{REGISTER}: {at} has no text \"{key}\""))
}

fn list_of<'v>(value: &'v Value, key: &str) -> Result<&'v [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("{REGISTER}: no list \"{key}\""))
}

fn texts_of(value: &Value, key: &str, at: &str) -> Result<Vec<String>, String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("{REGISTER}: {at} has no list \"{key}\""))?
        .iter()
        .map(|v| {
            v.as_str().map(str::to_string).ok_or_else(|| {
                format!("{REGISTER}: {at}'s \"{key}\" holds a value that is no text")
            })
        })
        .collect()
}

/// Whether `basis` names a line of a file of the tree that holds its words.
fn basis_finding(corpus: &Corpus, basis: Option<&Value>, at: &str) -> Option<String> {
    let Some(basis) = basis else {
        return Some(format!(
            "{at} has no basis: name the sentence of the design it is read from"
        ));
    };
    let (Some(place), Some(quote)) = (
        basis.get("at").and_then(Value::as_str),
        basis.get("quote").and_then(Value::as_str),
    ) else {
        return Some(format!(
            "{at}'s basis is no {{\"at\": \"<file>:<line>\", \"quote\": \"..\"}}"
        ));
    };
    let Some((path, line)) = place.rsplit_once(':') else {
        return Some(format!("{at}'s basis {place} names no line"));
    };
    let Ok(line) = line.parse::<usize>() else {
        return Some(format!("{at}'s basis {place} names no line"));
    };
    let Ok(Some(text)) = corpus.text(path) else {
        return Some(format!(
            "{at}'s basis names {path}, which the tree does not hold"
        ));
    };
    if quote.trim().is_empty() {
        return Some(format!("{at}'s basis quotes nothing"));
    }
    if line >= 1
        && text
            .lines()
            .nth(line - 1)
            .is_some_and(|l| l.contains(quote))
    {
        return None;
    }
    match text.lines().position(|l| l.contains(quote)) {
        Some(found) => Some(format!(
            "{at}'s basis {place} does not hold \"{quote}\"; line {} of {path} does: move the line",
            found + 1
        )),
        None => Some(format!(
            "{at}'s basis: {path} holds \"{quote}\" on no line; the sentence changed, so read the \
             design again and quote what it says now"
        )),
    }
}

/// The file of the tree a module path names (`wz-session-core::session_tables`), if any.
fn module_file(corpus: &Corpus, module: &str) -> Option<String> {
    let mut parts = module.split("::");
    let krate = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    let candidates: Vec<String> = if rest.is_empty() {
        vec![
            format!("crates/{krate}/src/lib.rs"),
            format!("crates/{krate}/src/main.rs"),
        ]
    } else {
        let path = rest.join("/");
        vec![
            format!("crates/{krate}/src/{path}.rs"),
            format!("crates/{krate}/src/{path}/mod.rs"),
        ]
    };
    candidates.into_iter().find(|c| corpus.file(c).is_some())
}

/// Whether `place` names a module of the tree, or a type with fields, one field of one or a static
/// that a module of the tree defines (`wz-runtime-coop::faces::IdleWait`,
/// `wz-capi-coop::engine::EngineParts.taken`). An item of a file `scope` does not read, named by a
/// register that did not move, is taken to be there.
fn names_a_place(corpus: &Corpus, scope: Scope, place: &str) -> bool {
    if module_file(corpus, place).is_some() {
        return true;
    }
    let Some((module, item)) = place.rsplit_once("::") else {
        return false;
    };
    let (item, field) = match item.split_once('.') {
        Some((item, field)) => (item, Some(field)),
        None => (item, None),
    };
    let Some(path) = module_file(corpus, module) else {
        return false;
    };
    if !scope.reads_for_register(&path) {
        return true;
    }
    corpus
        .file(&path)
        .and_then(|file| file.shapes().ok())
        .is_some_and(|shapes| {
            shapes.sites.iter().any(|site| {
                site.inline.is_empty()
                    && site.item.split("::").next() == Some(item)
                    && !field.is_some_and(|field| site.field != field)
            })
        })
}

/// How much of the tree a grade reads.
#[derive(Clone, Copy)]
enum Scope<'a> {
    Whole,
    /// The holders of these crates alone.
    Crates(&'a BTreeSet<String>),
    /// The holders of these files alone, each read by itself: an alias or a test module another
    /// file declares is not known, so what it finds is for a grade of the crates to judge.
    Files(&'a BTreeSet<String>),
}

impl Scope<'_> {
    fn reads_crate(self, krate: &str) -> bool {
        match self {
            Scope::Whole => true,
            Scope::Crates(crates) => crates.contains(krate),
            Scope::Files(paths) => {
                let src = format!("{}/", src_of(krate));
                paths.iter().any(|path| path.starts_with(&src))
            }
        }
    }

    fn reads_file(self, path: &str) -> bool {
        match self {
            Scope::Files(paths) => paths.contains(path),
            _ => true,
        }
    }

    /// Whether what the register says of the file at `path` is asked: the file moved or the
    /// register did.
    fn reads_for_register(self, path: &str) -> bool {
        self.reads_file(path) || self.reads_file(REGISTER)
    }

    /// Whether the holder `key` names would be among those read.
    fn reads_holder(self, key: &str) -> bool {
        let krate = key.split("::").next().unwrap_or(key);
        match self {
            Scope::Files(paths) => {
                let src = format!("{}/", src_of(krate));
                paths
                    .iter()
                    .any(|path| path.starts_with(&src) && within(key, &file_module(krate, path)))
            }
            _ => self.reads_crate(krate),
        }
    }
}

/// What the register's file holds.
fn register_root(corpus: &Corpus) -> Result<&Value, String> {
    corpus
        .json(REGISTER)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no register at {REGISTER}"))
}

/// The groups the register `root` lists in repay, each with where it says its holders go.
fn repay_of(root: &Value) -> Result<Vec<(Repay, String)>, String> {
    list_of(root, "repay")?
        .iter()
        .map(|entry| {
            let module = text_of(entry, "module", "a repay group")?.to_string();
            let repay = Repay {
                fact: text_of(entry, "fact", &module)?.to_string(),
                sites: texts_of(entry, "sites", &module)?,
                module: module.clone(),
            };
            Ok((repay, text_of(entry, "to", &module)?.to_string()))
        })
        .collect()
}

/// The register read from the tree; every finding about its own shape and its sentences, and of
/// each primitive whose file `scope` reads.
fn read_register(
    corpus: &Corpus,
    scope: Scope,
    findings: &mut Vec<String>,
) -> Result<Register, String> {
    let root = register_root(corpus)?;
    let mut register = Register::default();
    let mut seen_crates = BTreeSet::new();
    for entry in list_of(root, "layers")? {
        let krate = text_of(entry, "crate", "a layer")?.to_string();
        let layer = text_of(entry, "layer", &krate)?.to_string();
        if !UPPER_LAYERS.contains(&layer.as_str()) {
            findings.push(format!(
                "layers: {krate} is in {layer}, which is no layer above L3 ({})",
                UPPER_LAYERS.join(", ")
            ));
        }
        if !seen_crates.insert(krate.clone()) {
            findings.push(format!("layers: {krate} is placed twice"));
        }
        if let Some(found) = basis_finding(corpus, entry.get("basis"), &format!("layers: {krate}"))
        {
            findings.push(found);
        }
        register.layers.push(Layered { krate, layer });
    }
    for entry in list_of(root, "outside")? {
        let krate = text_of(entry, "crate", "an outside crate")?.to_string();
        if !text_of(entry, "why", &krate).is_ok_and(|why| !why.trim().is_empty()) {
            findings.push(format!("outside: {krate} gives no reason it is not held"));
        }
        if !seen_crates.insert(krate.clone()) {
            findings.push(format!("outside: {krate} is placed twice"));
        }
        register.outside.push(krate);
    }
    for entry in list_of(root, "primitives")? {
        let name = text_of(entry, "name", "a primitive")?.to_string();
        let at = text_of(entry, "at", &name)?.to_string();
        let defined = !scope.reads_for_register(&at)
            || corpus
                .file(&at)
                .and_then(|file| file.shapes().ok())
                .is_some_and(|shapes| {
                    shapes
                        .sites
                        .iter()
                        .any(|site| site.kind != SiteKind::Static && site.item == name)
                });
        if !defined {
            findings.push(format!(
                "primitives: {name} is defined with a field in no file {at} of the tree"
            ));
        }
        if register.primitives.insert(name.clone(), at).is_some() {
            findings.push(format!("primitives: {name} is named twice"));
        }
    }
    let mut ids = BTreeSet::new();
    for entry in list_of(root, "facts")? {
        let id = text_of(entry, "id", "a fact")?.to_string();
        let owner = text_of(entry, "owner", &id)?.to_string();
        let modules = texts_of(entry, "modules", &id)?;
        if !ids.insert(id.clone()) {
            findings.push(format!("facts: {id} is named twice"));
        }
        if !OWNER_LAYERS.contains(&owner.as_str()) {
            findings.push(format!(
                "facts: {id} is owned by {owner}, which is no layer ({})",
                OWNER_LAYERS.join(", ")
            ));
        }
        if !text_of(entry, "what", &id).is_ok_and(|what| !what.trim().is_empty()) {
            findings.push(format!("facts: {id} says nothing of what it is"));
        }
        if modules.is_empty() && matches!(owner.as_str(), "L0" | "L4") {
            findings.push(format!(
                "facts: {id} is owned by {owner} and kept in no module"
            ));
        }
        for module in &modules {
            if !names_a_place(corpus, scope, module) {
                findings.push(format!(
                    "facts: {id} is kept in {module}, which is no module of the tree and no \
                     type of one"
                ));
            }
        }
        if let Some(found) = basis_finding(corpus, entry.get("basis"), &format!("facts: {id}")) {
            findings.push(found);
        }
        register.facts.push(Fact { id, owner, modules });
    }
    for (repay, to) in repay_of(root)? {
        let module = &repay.module;
        if let Some(found) = destination_finding(corpus, &to) {
            findings.push(format!("repay: {module}: {found}"));
        }
        if repay.sites.is_empty() {
            findings.push(format!("repay: {module} lists no site"));
        }
        register.repay.push(repay);
    }
    for entry in list_of(root, "paid")? {
        let key = entry
            .as_str()
            .ok_or_else(|| format!("{REGISTER}: \"paid\" holds a value that is no text"))?;
        register.paid.push(key.to_string());
    }
    let mut ids = BTreeSet::new();
    for entry in list_of(root, "entities")? {
        let id = text_of(entry, "id", "an entity")?.to_string();
        let at = format!("entity {id}");
        text_of(entry, "what", &at)?;
        let pico = text_of(entry, "pico", &at)?.to_string();
        let lane = text_of(entry, "lane", &at)?.to_string();
        let lane_owner = text_of(entry, "lane_owner", &at)?.to_string();
        let seeds = texts_of(entry, "seeds", &at)?;
        let kind = match text_of(entry, "kind", &at)? {
            "record" => EntityKind::Record,
            "value" => EntityKind::Value,
            other => {
                findings.push(format!(
                    "entities: {id}: kind {other:?} is neither \"record\" nor \"value\""
                ));
                EntityKind::Record
            }
        };
        if text_of(entry, "seeds_from", &at)?.trim().is_empty() {
            findings.push(format!(
                "entities: {id}: seeds_from names no lane or table its seeds were read from"
            ));
        }
        let placement = texts_of(entry, "placement", &at)?;
        if kind == EntityKind::Value && !placement.is_empty() {
            findings.push(format!(
                "entities: {id}: a value is carried in its form, placed nowhere: its placement is \
                 empty"
            ));
        }
        if !ids.insert(id.clone()) {
            findings.push(format!("entities: {id} is listed twice"));
        }
        if !names_a_pico_record(&pico) {
            findings.push(format!(
                "entities: {id}: pico {pico:?} names no record of zenoh-pico as \
                 `` `<path>` @ `<its definition>` ``"
            ));
        }
        if !lane.starts_with("ONE-") {
            findings.push(format!(
                "entities: {id}: lane {lane:?} is no ONE- row of the size register"
            ));
        }
        if seeds.is_empty() {
            findings.push(format!(
                "entities: {id} names no seed, so nothing is its state"
            ));
        }
        register.entities.push(Entity {
            kind,
            placement,
            owner: texts_of(entry, "owner", &at)?,
            identity: texts_of(entry, "identity", &at)?,
            holders: texts_of(entry, "holders", &at)?,
            id,
            pico,
            lane,
            lane_owner,
            seeds,
        });
    }
    for entry in list_of(root, "carried")? {
        let value = text_of(entry, "value", "a carried value")?.to_string();
        let at = format!("carried {value}");
        if !text_of(entry, "why", &at).is_ok_and(|why| !why.trim().is_empty()) {
            findings.push(format!(
                "carried: {value} gives no reason its carriers are those"
            ));
        }
        register.carried.push(Carried {
            within: texts_of(entry, "within", &at)?,
            value,
        });
    }
    for entry in list_of(root, "duplicates")? {
        let kind = text_of(entry, "kind", "a duplicate")?.to_string();
        let types = texts_of(entry, "types", &kind)?;
        if kind != "name" && kind != "fields" {
            findings.push(format!(
                "duplicates: kind {kind:?} is neither \"name\" nor \"fields\""
            ));
        }
        register.duplicates.push(Duplicate { kind, types });
    }
    Ok(register)
}

/// Whether `to` names a section of a design document of the tree or a debt.
fn destination_finding(corpus: &Corpus, to: &str) -> Option<String> {
    let first = to.split_whitespace().next().unwrap_or("");
    if first.starts_with("docs/") {
        return match corpus.file(first) {
            Some(_) if to.trim() != first => None,
            Some(_) => Some(format!("{to} names a document and no section of it")),
            None => Some(format!("{to} names {first}, which the tree does not hold")),
        };
    }
    let mut words = to.split_whitespace();
    if words.next() == Some("debt")
        && words
            .next()
            .is_some_and(|id| id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty())
    {
        return None;
    }
    Some(format!(
        "{to:?} names neither a section of a design document (docs/<file> <section>) nor a debt \
         (debt <id>)"
    ))
}

/// The module of a source file of a crate: its path under `src/`, as Rust names it.
fn file_module(krate: &str, path: &str) -> String {
    let src = format!("crates/{krate}/src/");
    let rel = path.strip_prefix(&src).unwrap_or(path);
    let rel = rel.strip_suffix(".rs").unwrap_or(rel);
    let rel = rel.strip_suffix("/mod").unwrap_or(rel);
    if matches!(rel, "lib" | "main") {
        krate.to_string()
    } else {
        format!("{krate}::{}", rel.replace('/', "::"))
    }
}

/// Every alias of the files read, by name.
type Aliases = BTreeMap<String, Vec<Shape>>;

/// How the names a shape is written in are read.
#[derive(Clone, Copy)]
enum Names<'a> {
    /// As rustc reads them in the module the shape is in, so a name two modules define is the
    /// definition its own module sees.
    Module {
        graph: &'a TypeGraph,
        krate: &'a str,
        module: &'a [String],
    },
    /// By name alone: for a file read without the rest of its crate, one no module of its crate
    /// declares, and the inside of a function, which no path names. Any alias of the name counts.
    Alone(&'a Aliases),
}

/// What a path stands for in the tree.
struct Named<'a> {
    /// The type it names; none where it is read by name alone.
    def: Option<&'a Def>,
    /// What an alias stands for, with how the names of that are read.
    alias: Option<(&'a Shape, Names<'a>)>,
}

impl<'a> Names<'a> {
    /// What the tree defines as the path `segments`; nothing for what is defined outside it.
    fn of(self, segments: &[Segment]) -> Vec<Named<'a>> {
        match self {
            Names::Module {
                graph,
                krate,
                module,
            } => {
                let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
                graph
                    .resolve_at(krate, module, &idents)
                    .into_iter()
                    .map(|id| {
                        let def = &graph.defs[id];
                        let at = Names::Module {
                            graph,
                            krate: &def.krate,
                            module: &def.module,
                        };
                        // Another crate's alias is a type of that crate here: what it stands for is
                        // for the crate that names it to keep.
                        let own = def.krate == krate;
                        Named {
                            def: Some(def),
                            alias: def.alias.as_ref().filter(|_| own).map(|shape| (shape, at)),
                        }
                    })
                    .collect()
            }
            Names::Alone(aliases) => match segments {
                [one] => aliases
                    .get(&one.ident)
                    .into_iter()
                    .flatten()
                    .map(|shape| Named {
                        def: None,
                        alias: Some((shape, self)),
                    })
                    .collect(),
                _ => Vec::new(),
            },
        }
    }

    /// Whether a path that stands for `named` may be of a type defined outside the tree, whose
    /// name is all the tree says of it: the collections and scalars listed above are such types.
    fn may_be_foreign(self, named: &[Named]) -> bool {
        matches!(self, Names::Alone(_)) || named.is_empty()
    }
}

/// Whether `def` is the row store the register lists under its name, and not another of the name.
fn is_store(primitives: &BTreeMap<String, String>, def: &Def) -> bool {
    primitives.get(&def.name) == Some(&def.file)
}

fn is_scalar(shape: &Shape, names: Names, depth: usize) -> bool {
    match shape {
        Shape::Path(segments) => {
            let Some(last) = segments.last() else {
                return false;
            };
            let ident = last.ident.as_str();
            let named = names.of(segments);
            if names.may_be_foreign(&named) {
                if SCALARS.contains(&ident)
                    || ident.starts_with("Atomic")
                    || ident.starts_with("NonZero")
                {
                    return true;
                }
                if SCALAR_WRAPPERS.contains(&ident) {
                    return last.args.iter().all(|arg| is_scalar(arg, names, depth));
                }
            }
            depth < ALIAS_DEPTH
                && !named.is_empty()
                && named.iter().all(|named| {
                    named
                        .alias
                        .is_some_and(|(shape, at)| is_scalar(shape, at, depth + 1))
                })
        }
        Shape::Ptr(_) | Shape::FnPtr | Shape::Ref { .. } => true,
        // The unit holds nothing, however many there are.
        Shape::Tuple(elems) if elems.is_empty() => true,
        Shape::Tuple(_) | Shape::Array(_) | Shape::Slice(_) | Shape::Opaque => false,
    }
}

/// What in `shape` keeps rows, if anything does.
fn rows_in(
    shape: &Shape,
    names: Names,
    primitives: &BTreeMap<String, String>,
    depth: usize,
) -> Option<String> {
    match shape {
        Shape::Path(segments) => {
            let last = segments.last()?;
            let ident = last.ident.as_str();
            let named = names.of(segments);
            if names.may_be_foreign(&named) {
                if MAPS.contains(&ident) || primitives.contains_key(ident) {
                    return Some(ident.to_string());
                }
                if SEQUENCES.contains(&ident) {
                    let buffer = last.args.first().is_some_and(|e| is_scalar(e, names, 0));
                    return (!buffer).then(|| ident.to_string());
                }
                if ident == "PhantomData" {
                    return None;
                }
            }
            for named in &named {
                if named.def.is_some_and(|def| is_store(primitives, def)) {
                    return Some(ident.to_string());
                }
                let rows = named
                    .alias
                    .filter(|_| depth < ALIAS_DEPTH)
                    .and_then(|(shape, at)| rows_in(shape, at, primitives, depth + 1));
                if let Some(rows) = rows {
                    return Some(format!("{ident} = {rows}"));
                }
            }
            segments
                .iter()
                .flat_map(|segment| segment.args.iter())
                .find_map(|arg| rows_in(arg, names, primitives, depth))
        }
        Shape::Array(elem) => {
            if is_scalar(elem, names, 0) {
                None
            } else {
                Some("[_; N]".to_string())
            }
        }
        Shape::Slice(elem) => {
            if is_scalar(elem, names, 0) {
                None
            } else {
                Some("[_]".to_string())
            }
        }
        // A shared reference is a view of what another keeps.
        Shape::Ref { mutable: false, .. } => None,
        Shape::Ref { elem, .. } | Shape::Ptr(elem) => rows_in(elem, names, primitives, depth),
        Shape::Tuple(elems) => elems
            .iter()
            .find_map(|e| rows_in(e, names, primitives, depth)),
        Shape::FnPtr | Shape::Opaque => None,
    }
}

/// Whether a fact its own layer owns is kept where `holder` is.
fn kept_by_its_layer(register: &Register, holder: &Holder) -> bool {
    let key = holder.key();
    register
        .facts
        .iter()
        .any(|fact| fact.owner == holder.layer && fact.modules.iter().any(|m| within(&key, m)))
}

/// Whether `key` (a holder's `<module>::<site>`, or a module) is at or below `owner`, a
/// module or a type of one.
fn within(key: &str, owner: &str) -> bool {
    key == owner
        || key
            .strip_prefix(owner)
            .is_some_and(|rest| rest.starts_with("::") || rest.starts_with('.'))
}

/// The sources of a crate.
fn src_of(krate: &str) -> String {
    format!("crates/{krate}/src")
}

/// Every holder of the crates `layers` places that `scope` reads, in the corpus's order.
fn holders(
    corpus: &Corpus,
    register: &Register,
    scope: Scope,
    findings: &mut Vec<String>,
) -> Result<Vec<Holder>, String> {
    let layers: Vec<&Layered> = register
        .layers
        .iter()
        .filter(|layered| scope.reads_crate(&layered.krate))
        .collect();
    // Every shape and module declaration below is read off a parse; made over the workers here,
    // each is there when asked, and the entity stage parses none of them again.
    let sources: Vec<_> = layers
        .iter()
        .flat_map(|layered| corpus.rust_sources(&src_of(&layered.krate)))
        .filter(|file| scope.reads_file(file.path()))
        .collect();
    corpus.par_map(&sources, |file| file.read_items().is_ok());
    let graph = match scope {
        Scope::Files(_) => None,
        _ => {
            let crates = layers.iter().map(|layered| layered.krate.clone()).collect();
            Some(TypeGraph::read(corpus, &crates)?)
        }
    };
    let mut out = Vec::new();
    for layered in layers {
        let src = src_of(&layered.krate);
        let files = corpus.rust_sources(&src);
        if files.is_empty() {
            findings.push(format!(
                "layers: {} has no source under {src}",
                layered.krate
            ));
            continue;
        }
        let test_only = match scope {
            Scope::Files(_) => Arc::default(),
            _ => corpus.test_only_files(&src).map_err(|e| e.to_string())?,
        };
        let files: Vec<_> = files
            .into_iter()
            .filter(|file| scope.reads_file(file.path()) && !test_only.contains(file.path()))
            .collect();
        let mut aliases: Aliases = BTreeMap::new();
        for file in &files {
            let shapes = file.shapes().map_err(|e| e.to_string())?;
            for alias in &shapes.aliases {
                aliases
                    .entry(alias.name.clone())
                    .or_default()
                    .push(alias.shape.clone());
            }
        }
        for file in &files {
            let shapes = file.shapes().map_err(|e| e.to_string())?;
            let base = file_module(&layered.krate, file.path());
            // The module the module tree of the crate gives the file, where it reaches the file.
            let placed = graph
                .as_ref()
                .and_then(|graph| Some((graph, &graph.files().get(file.path())?.1)));
            for site in &shapes.sites {
                let owner_type = site.item.split("::").next().unwrap_or(&site.item);
                if site.kind != SiteKind::Static
                    && register.primitives.get(owner_type).map(String::as_str) == Some(file.path())
                {
                    continue;
                }
                let at: Vec<String> = placed
                    .iter()
                    .flat_map(|(_, module)| module.iter())
                    .chain(&site.inline)
                    .cloned()
                    .collect();
                let names = match placed {
                    Some((graph, _)) if !site.in_fn => Names::Module {
                        graph,
                        krate: &layered.krate,
                        module: &at,
                    },
                    _ => Names::Alone(&aliases),
                };
                let Some(rows) = rows_in(&site.shape, names, &register.primitives, 0) else {
                    continue;
                };
                let module = site
                    .inline
                    .iter()
                    .fold(base.clone(), |m, inner| format!("{m}::{inner}"));
                let name = if site.kind == SiteKind::Static {
                    site.item.clone()
                } else {
                    format!("{}.{}", site.item, site.field)
                };
                out.push(Holder {
                    module,
                    site: name,
                    file: file.path().to_string(),
                    line: file.line_of(site.at).map_err(|e| e.to_string())?,
                    rows,
                    layer: layered.layer.clone(),
                });
            }
        }
    }
    Ok(out)
}

/// The tree held to the register.
pub fn grade(corpus: &Corpus) -> Result<Graded, String> {
    grade_in(corpus, Scope::Whole)
}

/// [`grade`] of what `scope` reads.
fn grade_in(corpus: &Corpus, scope: Scope) -> Result<Graded, String> {
    let mut findings = Vec::new();
    let register = read_register(corpus, scope, &mut findings)?;
    let layer_of: BTreeMap<&str, &str> = register
        .layers
        .iter()
        .map(|l| (l.krate.as_str(), l.layer.as_str()))
        .collect();

    // The population: every crate of the held families is placed.
    let mut crates = BTreeSet::new();
    for path in corpus.under("crates") {
        let mut parts = path.split('/');
        if let (Some(_), Some(name), Some("Cargo.toml"), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            if HELD_PREFIXES.iter().any(|p| name.starts_with(p)) {
                crates.insert(name.to_string());
            }
        }
    }
    for krate in &crates {
        if !layer_of.contains_key(krate.as_str()) && !register.outside.contains(krate) {
            findings.push(format!(
                "layers: {krate} is placed neither above L3 nor outside: give its layer and the \
                 sentence of the design that gives it"
            ));
        }
    }
    for krate in register
        .layers
        .iter()
        .map(|l| &l.krate)
        .chain(&register.outside)
    {
        if !crates.contains(krate) {
            findings.push(format!(
                "{krate} is placed, and the tree has no crates/{krate}/Cargo.toml"
            ));
        }
    }

    // Each fact's modules are in a crate of its layer: an L0 or L4 fact in a crate of that layer,
    // an L2 or L3 fact below the crates above L3.
    let facts: BTreeMap<&str, &Fact> = register.facts.iter().map(|f| (f.id.as_str(), f)).collect();
    for fact in &register.facts {
        for module in &fact.modules {
            let krate = module.split("::").next().unwrap_or(module);
            match layer_of.get(krate) {
                Some(layer) if *layer != fact.owner => findings.push(format!(
                    "facts: {} is owned by {}, and its module {module} is in {krate}, which is {layer}",
                    fact.id, fact.owner
                )),
                None if matches!(fact.owner.as_str(), "L0" | "L4") => findings.push(format!(
                    "facts: {} is owned by {}, and its module {module} is in no crate the register \
                     places in {}",
                    fact.id, fact.owner, fact.owner
                )),
                _ => {}
            }
        }
    }

    let holders = holders(corpus, &register, scope, &mut findings)?;
    let mut waiting_keys: BTreeMap<String, &Repay> = BTreeMap::new();
    for group in &register.repay {
        match facts.get(group.fact.as_str()) {
            None => findings.push(format!(
                "repay: {} names the fact {}, which the register does not hold",
                group.module, group.fact
            )),
            Some(fact) => {
                let krate = group.module.split("::").next().unwrap_or(&group.module);
                if layer_of.get(krate) == Some(&fact.owner.as_str()) {
                    findings.push(format!(
                        "repay: {} keeps {}, which its own layer {} owns: name the module among \
                         the fact's modules, it waits for nothing",
                        group.module, fact.id, fact.owner
                    ));
                }
            }
        }
        for site in &group.sites {
            let key = format!("{}::{site}", group.module);
            if waiting_keys.insert(key.clone(), group).is_some() {
                findings.push(format!("repay: {key} is listed twice"));
            }
        }
    }
    let paid: BTreeSet<&str> = register.paid.iter().map(String::as_str).collect();
    for key in &paid {
        if waiting_keys.contains_key(*key) {
            findings.push(format!(
                "{key} is both paid and waiting: a paid holder does not come back"
            ));
        }
    }

    let mut owned = 0;
    let mut found_waiting = BTreeSet::new();
    for holder in &holders {
        let key = holder.key();
        if kept_by_its_layer(&register, holder) {
            owned += 1;
            if waiting_keys.contains_key(&key) {
                findings.push(format!(
                    "repay: {key} is in a module its layer owns a fact in: take it off the list"
                ));
            }
            continue;
        }
        if paid.contains(key.as_str()) {
            findings.push(format!(
                "{}:{}: {key} keeps rows ({}) again; it was moved out of {} ({}), and a paid \
                 holder does not come back",
                holder.file, holder.line, holder.rows, holder.module, holder.layer
            ));
            continue;
        }
        if waiting_keys.contains_key(&key) {
            found_waiting.insert(key);
            continue;
        }
        findings.push(format!(
            "{}:{}: {key} keeps rows ({}) in {} ({}), where the register gives that layer no fact: \
             keep them in the layer that owns their fact, or name the fact this module owns \
             ({REGISTER}); a new entry of repay is refused",
            holder.file,
            holder.line,
            holder.rows,
            holder.module.split("::").next().unwrap_or(&holder.module),
            holder.layer
        ));
    }
    for key in waiting_keys.keys() {
        if !scope.reads_holder(key) {
            continue;
        }
        if !found_waiting.contains(key)
            && !holders
                .iter()
                .any(|h| kept_by_its_layer(&register, h) && &h.key() == key)
        {
            findings.push(format!(
                "repay: {key} keeps no rows there now: move it to paid"
            ));
        }
    }
    // The entity stage reads every crate of an image, so a screen of moved files or crates
    // leaves it to the whole grade.
    let entities = if matches!(scope, Scope::Whole) {
        let mut entities = grade_entities(corpus, &register)?;
        findings.append(&mut entities.findings);
        Some(entities)
    } else {
        None
    };
    Ok(Graded {
        findings,
        owned,
        waiting: waiting(&register.repay).len(),
        crates: register.layers.len(),
        holders,
        entities,
    })
}

/// The layers of the workspace's crates, relative to the root: what an entity's holders are read in.
pub const LAYERS: &str = "deploy/crate_layers.toml";

/// The forms of the images `scripts/lib/wz_config.py --write` derives, relative to the root:
/// `[[form]]` rows read as [`LAYERS`]' are.
pub const IMAGE_FORMS: &str = "deploy/image_forms.toml";

/// The layers of [`LAYERS`] whose crates are in no image, so they keep no entity's state.
const NO_IMAGE_LAYERS: &[&str] = &["test", "tool"];

/// Two types of two crates keep one state twice when their fields hold at least this many types
/// of the workspace in common, and at least half of all either holds.
const SHARED_LEAST: usize = 2;

/// A type more than this many types hold is the vocabulary of the workspace (an id, a time), no
/// evidence that two types keep one state: it is not counted in [`SHARED_LEAST`].
const VOCABULARY: usize = 50;

/// One entity of `entities`.
#[derive(Debug)]
struct Entity {
    id: String,
    kind: EntityKind,
    pico: String,
    owner: Vec<String>,
    placement: Vec<String>,
    lane: String,
    lane_owner: String,
    seeds: Vec<String>,
    identity: Vec<String>,
    holders: Vec<String>,
}

/// What an entity is: a record of the session, kept in one row, or a value, carried in one form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Record,
    Value,
}

impl EntityKind {
    /// What the types it lists are called: the places it is kept, or the forms it is carried in.
    fn listed(self) -> &'static str {
        match self {
            EntityKind::Record => "holder",
            EntityKind::Value => "form",
        }
    }
}

/// One group of `duplicates`: its kind (`name` or `fields`) and its types.
#[derive(Debug)]
struct Duplicate {
    kind: String,
    types: Vec<String>,
}

/// Whether `pico` names a record of zenoh-pico as `` `<path>` @ `<its definition>` ``: an
/// anchor, which a line number is not, that the upstream citation gate finds in the submodule.
fn names_a_pico_record(pico: &str) -> bool {
    let quoted = |s: &str| {
        s.strip_prefix('`')
            .and_then(|s| s.strip_suffix('`'))
            .filter(|s| !s.trim().is_empty() && !s.contains('`'))
            .map(str::to_string)
    };
    let Some((path, needle)) = pico.split_once(" @ ") else {
        return false;
    };
    quoted(path).is_some_and(|path| path.starts_with("vendor/zenoh-pico/"))
        && quoted(needle).is_some()
}

/// The entity stage's verdict of one entity.
#[derive(Debug)]
pub struct EntityVerdict {
    pub id: String,
    pub kind: EntityKind,
    pub pico: String,
    pub lane: String,
    pub lane_owner: String,
    /// The owner's types, each with whether the tree defines it yet.
    pub owner: Vec<(String, bool)>,
    /// Each holder (of a value: each form) by its key: why it holds, and where it is.
    pub holders: BTreeMap<String, (String, String)>,
    /// Each field that places the owner, `<type>.<field>`, or generic table, `<type>`.
    pub placements: Vec<String>,
    /// The placements grouped where they are one field's in every build (the tables one
    /// associated type gives, the fields of one name under exclusive `cfg`s), each with why.
    pub groups: Vec<(Vec<String>, Option<String>)>,
    /// Each form (`image_forms`) with the places it links, each group by its places.
    pub forms: Vec<(String, Vec<String>)>,
    /// The seeds the tree defines no more: folded into the owner.
    pub gone: Vec<String>,
    /// Each generic table among the placements: the types whose walk found the owner's rows in
    /// it, and the places whose field keeps it by value (`TypeGraph::nesting` reads both).
    pub tables: Vec<(String, Vec<String>, Vec<String>)>,
}

impl EntityVerdict {
    /// The entity's state is kept in one place, its owner's, placed once at most.
    pub fn green(&self) -> bool {
        let owner: BTreeSet<&str> = self.owner.iter().map(|(key, _)| base_key(key)).collect();
        let once = if self.forms.is_empty() {
            self.groups.len() <= 1
        } else {
            self.forms.iter().all(|(_, places)| places.len() <= 1)
        };
        self.holders
            .keys()
            .map(String::as_str)
            .collect::<BTreeSet<_>>()
            == owner
            && once
    }
}

/// What the entity stage found.
#[derive(Debug, Default)]
pub struct Entities {
    pub verdicts: Vec<EntityVerdict>,
    /// Each group of types that keep one state twice, by its kind and its keys.
    pub duplicates: Vec<(String, Vec<String>)>,
    /// Each value the register bounds, with each type that carries it and why.
    pub carried: Vec<(String, String, String)>,
    /// Where the tree and the register's `entities`, `duplicates` and `carried` differ.
    pub findings: Vec<String>,
}

/// A program an image is built as, by its name, with the packages its build links, each with
/// the features it is built with.
type Linked = (String, BTreeMap<String, BTreeSet<String>>);

/// The programs of the `[[form]]` rows of [`LAYERS`] and [`IMAGE_FORMS`] but those of a package
/// of [`NO_IMAGE_LAYERS`], each with what it links: the `cargo tree` of its package with its
/// features for its target, as `scripts/lib/crate_layer_gate.py` reads a form. A form cargo cannot
/// list is a finding, and so is an absent [`IMAGE_FORMS`].
fn image_forms(corpus: &Corpus, findings: &mut Vec<String>) -> Result<Vec<Linked>, String> {
    let layers = corpus
        .toml(LAYERS)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no layers at {LAYERS}"))?;
    let rows = |key: &str| {
        layers
            .get(key)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
    };
    let strings = |value: Option<&toml::Value>| -> Vec<String> {
        value
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_str)
            .map(str::to_string)
            .collect()
    };
    let outside: BTreeSet<String> = rows("layer")
        .filter(|layer| {
            layer
                .get("name")
                .and_then(toml::Value::as_str)
                .is_some_and(|name| NO_IMAGE_LAYERS.contains(&name))
        })
        .flat_map(|layer| strings(layer.get("members")))
        .collect();
    let workspace = layers
        .get("manifest")
        .and_then(toml::Value::as_str)
        .unwrap_or("Cargo.toml");
    let generated = corpus.toml(IMAGE_FORMS).map_err(|e| e.to_string())?;
    if generated.is_none() {
        findings.push(format!(
            "no image forms at {IMAGE_FORMS}: `python3 scripts/lib/wz_config.py --write` writes them"
        ));
    }
    let image_rows = generated
        .and_then(|table| table.get("form"))
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten();
    let mut out = Vec::new();
    for form in rows("form").chain(image_rows) {
        let text = |key: &str| form.get(key).and_then(toml::Value::as_str);
        let (Some(name), Some(package)) = (text("name"), text("package")) else {
            findings.push(format!(
                "a [[form]] row of {LAYERS} or {IMAGE_FORMS} without its name or its package"
            ));
            continue;
        };
        if outside.contains(package) {
            continue;
        }
        let mut args: Vec<String> = [
            "--manifest-path",
            text("manifest").unwrap_or(workspace),
            "-p",
            package,
            "-e",
            "normal",
            "--prefix",
            "none",
            "--format",
            "{p}|{f}",
            "--locked",
        ]
        .map(str::to_string)
        .to_vec();
        if form.get("default_features").and_then(toml::Value::as_bool) == Some(false) {
            args.push("--no-default-features".to_string());
        }
        let features = strings(form.get("features"));
        if !features.is_empty() {
            args.push("--features".to_string());
            args.push(features.join(","));
        }
        if let Some(target) = text("target") {
            args.push("--target".to_string());
            args.push(target.to_string());
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let run = corpus.cargo_tree("", &args).map_err(|e| e.to_string())?;
        if run.code != Some(0) {
            findings.push(format!(
                "form {name}: cargo tree cannot list what it links: {}",
                run.stderr.trim().lines().last().unwrap_or("")
            ));
            continue;
        }
        let mut linked: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for line in run.stdout.lines() {
            let line = line.trim().trim_end_matches(" (*)");
            let Some((package, features)) = line.split_once('|') else {
                continue;
            };
            let Some(package) = package.split_whitespace().next() else {
                continue;
            };
            linked.entry(package.to_string()).or_default().extend(
                features
                    .split(',')
                    .filter(|feature| !feature.is_empty())
                    .map(str::to_string),
            );
        }
        out.push((name.to_string(), linked));
    }
    Ok(out)
}

/// The crates in an image, by their packages: every member of a layer of [`LAYERS`] but
/// [`NO_IMAGE_LAYERS`].
fn image_crates(corpus: &Corpus) -> Result<BTreeSet<String>, String> {
    let layers = corpus
        .toml(LAYERS)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| format!("no layers at {LAYERS}"))?;
    let mut out = BTreeSet::new();
    for layer in layers
        .get("layer")
        .and_then(toml::Value::as_array)
        .ok_or_else(|| format!("{LAYERS}: no [[layer]]"))?
    {
        let name = layer
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or("");
        if NO_IMAGE_LAYERS.contains(&name) {
            continue;
        }
        let members = layer.get("members").and_then(toml::Value::as_array);
        out.extend(
            members
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(str::to_string),
        );
    }
    Ok(out)
}

/// The types `keys` names (`TypeGraph::find_instance`), each instance a key with arguments names
/// added to `instances`, and a finding for each key refused. A key the tree defines no type of is
/// no finding: it names an owner not written yet.
fn instance_keys(
    graph: &TypeGraph,
    keys: &[String],
    what: &str,
    instances: &mut Vec<Instance>,
    findings: &mut Vec<String>,
) -> BTreeSet<DefId> {
    let mut out = BTreeSet::new();
    for key in keys {
        match graph.find_instance(key) {
            Ok((defs, named)) => {
                out.extend(defs);
                instances.extend(named);
            }
            Err(why) => findings.push(format!("{what} {why}")),
        }
    }
    out
}

/// The types `keys` names, each a finding where the tree defines none.
fn types_named(
    graph: &TypeGraph,
    keys: &[String],
    what: &str,
    findings: &mut Vec<String>,
) -> BTreeSet<DefId> {
    let mut out = BTreeSet::new();
    for key in keys {
        let found = graph.find(key);
        if found.is_empty() {
            findings.push(format!("{what} {key} names no type of the crates read"));
        }
        out.extend(found);
    }
    out
}

/// The entity stage: each entity's holders and the types kept twice, read from the type graph of
/// the crates in an image, and held to the register's `entities` and `duplicates` both ways.
fn grade_entities(corpus: &Corpus, register: &Register) -> Result<Entities, String> {
    let image = image_crates(corpus)?;
    let graph = TypeGraph::read(corpus, &image)?;
    let in_image: BTreeSet<String> = graph
        .crates()
        .iter()
        .filter(|dir| {
            image.contains(*dir) || graph.package_of(dir).is_some_and(|p| image.contains(p))
        })
        .cloned()
        .collect();
    // A row store of the register keeps what its user keeps, as rows_in reads it.
    let stores: BTreeSet<DefId> = (0..graph.defs.len())
        .filter(|&id| is_store(&register.primitives, &graph.defs[id]))
        .collect();
    let holdings = graph.holdings(&stores);
    let mut out = Entities::default();
    let forms = image_forms(corpus, &mut out.findings)?;
    let mut holding: BTreeSet<DefId> = BTreeSet::new();
    for entity in &register.entities {
        let at = format!("entity {}:", entity.id);
        // A seed the tree defines no more was folded into the owner: it is gone, named as an
        // owner not written yet is, and no finding.
        let gone: Vec<String> = entity
            .seeds
            .iter()
            .filter(|key| graph.find(base_key(key)).is_empty())
            .cloned()
            .collect();
        // A key with arguments names that instance of its generic type alone.
        let mut instances: Vec<Instance> = Vec::new();
        let seeds = instance_keys(
            &graph,
            &entity.seeds,
            &format!("{at} seed"),
            &mut instances,
            &mut out.findings,
        );
        let identity = types_named(
            &graph,
            &entity.identity,
            &format!("{at} identity"),
            &mut out.findings,
        );
        for &id in &identity {
            // An alias stands for a type this check does not read (`type FaceId = u64`).
            if !graph.defs[id].copy && graph.defs[id].kind != DefKind::Alias {
                out.findings.push(format!(
                    "{at} identity {} is not Copy: an id that names one of it is a value, held \
                     by whoever names it",
                    graph.defs[id].key()
                ));
            }
        }
        for id in seeds.intersection(&identity) {
            out.findings.push(format!(
                "{at} {} is both a seed and an identity: an id names the state and is none of it",
                graph.defs[*id].key()
            ));
        }
        // An owner not written yet is no finding: the verdict names it so.
        let owner = instance_keys(
            &graph,
            &entity.owner,
            &format!("{at} owner"),
            &mut instances,
            &mut out.findings,
        );
        let narrowed;
        let held: &[Vec<Holding>] = if instances.is_empty() {
            &holdings
        } else {
            narrowed = graph.instance_holdings(&holdings, &instances);
            &narrowed
        };
        let found: BTreeMap<DefId, String> = match entity.kind {
            EntityKind::Record => graph.holders(held, &seeds, &owner),
            EntityKind::Value => graph.forms(held, &seeds, &owner),
        }
        .into_iter()
        .filter(|(id, _)| in_image.contains(&graph.defs[*id].krate))
        .collect();
        let places: Vec<Placement> = match entity.kind {
            EntityKind::Record => graph
                .placements(held, &owner)
                .into_iter()
                .filter(|p| in_image.contains(&graph.defs[p.at].krate))
                .collect(),
            EntityKind::Value => Vec::new(),
        };
        let name = |p: &Placement| place_name(&graph, p);
        let grouped = |places: &[Placement]| -> Vec<(Vec<String>, Option<String>)> {
            graph
                .placement_groups(places)
                .into_iter()
                .map(|(members, why)| {
                    let mut names: Vec<String> = Vec::new();
                    for &member in &members {
                        let place = name(&places[member]);
                        if !names.contains(&place) {
                            names.push(place);
                        }
                    }
                    (names, why)
                })
                .collect()
        };
        let groups = grouped(&places);
        let tables: Vec<(String, Vec<String>, Vec<String>)> = places
            .iter()
            .filter(|table| table.field.is_none())
            .map(|table| {
                let mut tabled = (name(table), Vec::new(), Vec::new());
                for &w in &table.within {
                    tabled.1.push(graph.defs[w].key());
                }
                for place in &places {
                    if place
                        .field
                        .is_some_and(|field| keeps_by_value(held, place.at, field, table.at))
                    {
                        tabled.2.push(name(place));
                    }
                }
                tabled
            })
            .collect();
        let in_forms: Vec<(String, Vec<String>)> = forms
            .iter()
            .map(|(form, linked)| {
                let in_form = |id: DefId| {
                    graph
                        .package_of(&graph.defs[id].krate)
                        .is_some_and(|package| linked.contains_key(package))
                };
                // A table is in the build where a type of the build keeps the rows in it.
                let live: Vec<Placement> = places
                    .iter()
                    .filter(|place| {
                        graph
                            .package_of(&graph.defs[place.at].krate)
                            .and_then(|package| linked.get(package))
                            .is_some_and(|features| graph.placed_with(place, features))
                            && (place.field.is_some() || place.within.iter().any(|&w| in_form(w)))
                    })
                    .cloned()
                    .collect();
                let labels = counted(&graph, held, &owner, &live, &in_form);
                (form.clone(), labels)
            })
            .collect();
        let mut placements: Vec<String> = Vec::new();
        for place in places.iter().map(name) {
            if !placements.contains(&place) {
                placements.push(place);
            }
        }
        let placed: BTreeSet<&str> = entity.placement.iter().map(String::as_str).collect();
        for place in &placements {
            if !placed.contains(place.as_str()) {
                out.findings.push(format!(
                    "{at} {place} places its owner and is not its placement: place the owner \
                     once, or list it"
                ));
            }
        }
        for place in placed {
            if !placements.iter().any(|p| p == place) {
                out.findings.push(format!(
                    "{at} {place} is listed as its placement and places it no more: take it off \
                     the list"
                ));
            }
        }
        holding.extend(found.keys());
        let holders: BTreeMap<String, (String, String)> = found
            .into_iter()
            .map(|(id, why)| {
                let def = &graph.defs[id];
                (def.key(), (why, format!("{}:{}", def.file, def.line)))
            })
            .collect();
        let listed: BTreeSet<&str> = entity.holders.iter().map(String::as_str).collect();
        for (key, (why, place)) in &holders {
            if !listed.contains(key.as_str()) {
                out.findings.push(match entity.kind {
                    EntityKind::Record => format!(
                        "{place}: {at} {key} keeps its state and is not among its holders \
                         ({why}): keep the state in its owner and name it here by its id, or list \
                         it"
                    ),
                    EntityKind::Value => format!(
                        "{place}: {at} {key} is a form of it and is not among its forms ({why}): \
                         carry the value in its owner's form, or list it"
                    ),
                });
            }
        }
        for key in listed {
            if !holders.contains_key(key) {
                out.findings.push(format!(
                    "{at} {key} is listed among its {}s and is none now: take it off the list",
                    entity.kind.listed()
                ));
            }
        }
        out.verdicts.push(EntityVerdict {
            id: entity.id.clone(),
            kind: entity.kind,
            placements,
            groups,
            forms: in_forms,
            gone,
            tables,
            pico: entity.pico.clone(),
            lane: entity.lane.clone(),
            lane_owner: entity.lane_owner.clone(),
            owner: entity
                .owner
                .iter()
                .map(|key| (key.clone(), !graph.find(base_key(key)).is_empty()))
                .collect(),
            holders,
        });
    }
    let mut computed: BTreeSet<(String, Vec<String>)> = BTreeSet::new();
    for group in graph.same_names(&in_image) {
        if !group.iter().any(|id| holding.contains(id)) {
            continue;
        }
        let keys: BTreeSet<String> = group.iter().map(|&id| graph.defs[id].key()).collect();
        computed.insert(("name".to_string(), keys.into_iter().collect()));
    }
    for (a, b, _) in graph.shared_holdings(&holdings, &in_image, SHARED_LEAST, VOCABULARY) {
        if !holding.contains(&a) && !holding.contains(&b) {
            continue;
        }
        computed.insert((
            "fields".to_string(),
            vec![graph.defs[a].key(), graph.defs[b].key()],
        ));
    }
    let listed: BTreeSet<(String, Vec<String>)> = register
        .duplicates
        .iter()
        .map(|d| {
            let types: BTreeSet<String> = d.types.iter().cloned().collect();
            (d.kind.clone(), types.into_iter().collect())
        })
        .collect();
    for (kind, types) in computed.difference(&listed) {
        out.findings.push(format!(
            "duplicates: {kind} {} keep one state twice and are not listed: give it one holder, or \
             list it",
            types.join(", ")
        ));
    }
    for (kind, types) in listed.difference(&computed) {
        out.findings.push(format!(
            "duplicates: {kind} {} is listed and is found no more: take it off the list",
            types.join(", ")
        ));
    }
    out.duplicates = computed.into_iter().collect();
    for bound in &register.carried {
        let value: BTreeSet<DefId> = graph.find(&bound.value).into_iter().collect();
        if value.is_empty() {
            out.findings.push(format!(
                "carried: {} names no type of the tree: take it off the list",
                bound.value
            ));
            continue;
        }
        let carriers: BTreeMap<String, (String, String)> = graph
            .carriers(&value)
            .into_iter()
            .filter(|(id, _)| in_image.contains(&graph.defs[*id].krate))
            .map(|(id, why)| {
                let def = &graph.defs[id];
                (def.key(), (why, format!("{}:{}", def.file, def.line)))
            })
            .collect();
        for (key, (why, place)) in &carriers {
            if !bound.within.contains(key) {
                out.findings.push(format!(
                    "{place}: carried: {key} carries {} by value and is none of the types it is \
                     carried within ({why}): hold it in one of them and name it here by a \
                     borrow, or list it",
                    bound.value
                ));
            }
        }
        for key in &bound.within {
            if !carriers.contains_key(key) {
                out.findings.push(format!(
                    "carried: {key} is listed within {} and carries it no more: take it off the \
                     list",
                    bound.value
                ));
            }
        }
        out.carried.extend(
            carriers
                .into_iter()
                .map(|(key, (why, _))| (bound.value.clone(), key, why)),
        );
    }
    Ok(out)
}

/// The entity stage's census, a line for each holder and for each group of types kept twice.
fn entity_list(corpus: &Corpus) -> Report {
    let mut ignored = Vec::new();
    let graded = read_register(corpus, Scope::Whole, &mut ignored)
        .and_then(|register| grade_entities(corpus, &register));
    let graded = match graded {
        Ok(graded) => graded,
        Err(e) => return Report::refused(format!("fact-owner: FAIL -- cannot list: {e}")),
    };
    let mut report = Report::default();
    for verdict in &graded.verdicts {
        for (key, (why, place)) in &verdict.holders {
            report.out(format!(
                "{}\t{}\t{key}\t{place}\t{why}",
                verdict.kind.listed(),
                verdict.id
            ));
        }
        for place in &verdict.placements {
            report.out(format!("placed\t{}\t{place}", verdict.id));
        }
        for (places, why) in &verdict.groups {
            if let Some(why) = why {
                report.out(format!(
                    "one\t{}\t{}\t{why}",
                    verdict.id,
                    places.join(" | ")
                ));
            }
        }
        for (form, places) in &verdict.forms {
            if !places.is_empty() {
                report.out(format!(
                    "image\t{}\t{form}\t{}\t{}",
                    verdict.id,
                    places.len(),
                    places.join(" ; ")
                ));
            }
        }
        for key in &verdict.gone {
            report.out(format!("gone\t{}\t{key}", verdict.id));
        }
        for (table, within, keepers) in &verdict.tables {
            report.out(format!(
                "table\t{}\t{table}\t{}\t{}",
                verdict.id,
                within.join(", "),
                keepers.join(", ")
            ));
        }
    }
    for (kind, types) in &graded.duplicates {
        report.out(format!("twice\t{kind}\t{}", types.join(",")));
    }
    for (value, key, why) in &graded.carried {
        report.out(format!("carry\t{value}\t{key}\t{why}"));
    }
    for finding in &graded.findings {
        report.out(format!("finding\t{finding}"));
    }
    report
}

/// The places of one build as the census counts them: each group of `placement_groups`, but a
/// group of tables each of which lies in another place, or in a type of the owner no place keeps
/// (`TypeGraph::nesting`), is told inside that place, with the way down, and is no place of its
/// own.
fn counted(
    graph: &TypeGraph,
    holdings: &[Vec<Holding>],
    owner: &BTreeSet<DefId>,
    live: &[Placement],
    linked: &dyn Fn(DefId) -> bool,
) -> Vec<String> {
    let groups = graph.placement_groups(live);
    let nests = graph.nesting(holdings, owner, live, linked);
    let names = |members: &[usize]| {
        let mut names: Vec<String> = Vec::new();
        for &member in members {
            let name = place_name(graph, &live[member]);
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names.join(" | ")
    };
    let mut out: Vec<String> = Vec::new();
    let mut slots: Vec<Option<usize>> = vec![None; groups.len()];
    for (group, (members, _)) in groups.iter().enumerate() {
        if !members.iter().all(|&member| nests[member].is_some()) {
            slots[group] = Some(out.len());
            out.push(names(members));
        }
    }
    let mut owners: Vec<(DefId, usize)> = Vec::new();
    for (group, (members, _)) in groups.iter().enumerate() {
        let Some(nest) = slots[group]
            .is_none()
            .then(|| members.first().and_then(|&first| nests[first].as_ref()))
            .flatten()
        else {
            continue;
        };
        let at = match nest.outer {
            Outer::Place(index) => groups
                .iter()
                .position(|(members, _)| members.contains(&index))
                .and_then(|outer| slots[outer]),
            Outer::Owner(kept) => match owners.iter().find(|(t, _)| *t == kept) {
                Some(&(_, at)) => Some(at),
                None => {
                    owners.push((kept, out.len()));
                    out.push(graph.defs[kept].key());
                    Some(out.len() - 1)
                }
            },
        };
        let told = format!(" contains {} ({})", names(members), nest.chain.join(" > "));
        match at {
            Some(at) => out[at].push_str(&told),
            None => out.push(names(members)),
        }
    }
    out
}

/// A place by its type's key and its field's name: `<type>.<field>`, or `<type>` of a table.
fn place_name(graph: &TypeGraph, place: &Placement) -> String {
    let def = &graph.defs[place.at];
    match place.field {
        Some(field) => format!("{}.{}", def.key(), def.fields[field].name),
        None => def.key(),
    }
}

/// The verdict of every entity, a line each after the count of them; `--list entities` names the
/// holders, the places of each form and the types of each group.
fn entity_lines(graded: &Entities) -> Vec<String> {
    let red = graded.verdicts.iter().filter(|v| !v.green()).count();
    let mut lines = vec![format!(
        "fact-owner entities: {} -- {} of {} entities kept in one place, their owner's; {} \
         group(s) of types that keep one state twice",
        if red + graded.duplicates.len() == 0 {
            "GREEN"
        } else {
            "RED"
        },
        graded.verdicts.len() - red,
        graded.verdicts.len(),
        graded.duplicates.len()
    )];
    for verdict in &graded.verdicts {
        let owner: Vec<String> = verdict
            .owner
            .iter()
            .map(|(key, written)| {
                if *written {
                    key.clone()
                } else {
                    format!("{key} (not written yet)")
                }
            })
            .collect();
        lines.push(format!(
            "  {}: {} -- {} {}(s); {}; owner {}; lane {} ({}); pico {}{}",
            verdict.id,
            if verdict.green() { "GREEN" } else { "RED" },
            verdict.holders.len(),
            verdict.kind.listed(),
            match (verdict.kind, verdict.groups.as_slice()) {
                (EntityKind::Value, _) => "a value".to_string(),
                (EntityKind::Record, []) => "placed nowhere".to_string(),
                (EntityKind::Record, groups) => format!(
                    "placed at {}",
                    groups
                        .iter()
                        .map(|(places, why)| match why {
                            Some(why) => format!("{} (one place: {why})", places.join(" | ")),
                            None => places.join(" | "),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
            },
            if owner.is_empty() {
                "none named".to_string()
            } else {
                owner.join(", ")
            },
            verdict.lane,
            verdict.lane_owner,
            verdict.pico,
            if verdict.gone.is_empty() {
                String::new()
            } else {
                format!("; seeds gone: {}", verdict.gone.join(", "))
            }
        ));
    }
    lines
}

/// The gate, as the registry finds it.
pub struct FactOwnerGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &FactOwnerGate;

/// The findings of a grade of what `scope` reads.
fn found_in(tree: &Corpus, scope: Scope) -> Result<Vec<Found>, String> {
    let graded = grade_in(tree, scope)?;
    Ok(graded
        .findings
        .into_iter()
        .map(|text| Found {
            key: without_place(&text).to_string(),
            text,
        })
        .collect())
}

/// The crates whose manifest or Rust sources `paths` names.
fn moved_crates(paths: &BTreeSet<String>) -> BTreeSet<String> {
    paths
        .iter()
        .filter_map(|path| {
            let (krate, file) = path.strip_prefix("crates/")?.split_once('/')?;
            (file == "Cargo.toml" || file.ends_with(".rs")).then(|| krate.to_string())
        })
        .collect()
}

/// A finding without the `<file>:<line>: ` a holder's opens with.
fn without_place(finding: &str) -> &str {
    match finding.split_once(": ") {
        Some((place, rest)) if place.starts_with("crates/") => rest,
        _ => finding,
    }
}

/// Where a holder stands: owned, waiting in repay, or neither.
fn standing(
    holder: &Holder,
    graded_keys: &BTreeSet<String>,
    owned: &BTreeSet<String>,
) -> &'static str {
    let key = holder.key();
    if owned.contains(&key) {
        "owned"
    } else if graded_keys.contains(&key) {
        "waiting"
    } else {
        "unlisted"
    }
}

/// Each crate's count of holders, owned and not.
fn per_crate(graded: &Graded, owned: &BTreeSet<String>) -> Vec<String> {
    let mut counts: BTreeMap<(String, String), (usize, usize)> = BTreeMap::new();
    for holder in &graded.holders {
        let krate = holder
            .module
            .split("::")
            .next()
            .unwrap_or(&holder.module)
            .to_string();
        let row = counts.entry((krate, holder.layer.clone())).or_default();
        if owned.contains(&holder.key()) {
            row.0 += 1;
        } else {
            row.1 += 1;
        }
    }
    counts
        .into_iter()
        .map(|((krate, layer), (own, other))| {
            format!("  {krate} ({layer}): {own} owned, {other} held for another layer")
        })
        .collect()
}

/// The keys of the holders a register gives their own layer, and of those it lists in repay.
fn standings(corpus: &Corpus, graded: &Graded) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut ignored = Vec::new();
    let Ok(register) = read_register(corpus, Scope::Whole, &mut ignored) else {
        return (BTreeSet::new(), BTreeSet::new());
    };
    let owned = graded
        .holders
        .iter()
        .filter(|holder| kept_by_its_layer(&register, holder))
        .map(Holder::key)
        .collect();
    (owned, waiting(&register.repay))
}

/// The keys of the holders listed in `repay`.
fn waiting(repay: &[Repay]) -> BTreeSet<String> {
    repay
        .iter()
        .flat_map(|group| {
            group
                .sites
                .iter()
                .map(move |s| format!("{}::{s}", group.module))
        })
        .collect()
}

/// The holders the register of `corpus` lists in repay, as the count a landing does not raise. What the
/// register says of the rest of the tree is the check's to judge.
fn repay_tallies(corpus: &Corpus) -> Result<Tallies, String> {
    let groups = repay_of(register_root(corpus)?)?;
    let repay: Vec<Repay> = groups.into_iter().map(|(repay, _)| repay).collect();
    let tally = Tally {
        held: waiting(&repay).into_iter().map(|key| (key, 1)).collect(),
        repair: "move the holder to the layer that owns its fact, and list it nowhere".to_string(),
        ..Tally::default()
    };
    Ok(Tallies::from([("waiting in repay".to_string(), tally)]))
}

/// The check of the whole tree: the holders of rows against the register, exit 1 on a finding, and
/// the verdict of every entity.
fn checked(corpus: &Corpus) -> Report {
    let graded = match grade(corpus) {
        Ok(graded) => graded,
        Err(e) => return Report::refused(format!("fact-owner: FAIL -- cannot grade: {e}")),
    };
    let entities = graded.entities.iter().flat_map(entity_lines);
    if !graded.findings.is_empty() {
        let mut report = Report::refused("fact-owner: FAIL");
        for line in &graded.findings {
            report.err(format!("  - {line}"));
        }
        for line in entities {
            report.out(line);
        }
        return report;
    }
    let (owned, _) = standings(corpus, &graded);
    let mut report = Report::default();
    report.out(format!(
        "fact-owner: OK -- {} holder(s) of rows in {} crate(s) above L3: {} in the layer that \
             owns their fact, {} waiting to move to it; {NO_BASE}",
        graded.holders.len(),
        graded.crates,
        graded.owned,
        graded.waiting
    ));
    for line in per_crate(&graded, &owned).into_iter().chain(entities) {
        report.out(line);
    }
    report
}

impl Gate for FactOwnerGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify fact_owner_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn lists(&self) -> bool {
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
            Ok(corpus) => checked(corpus),
            Err(e) => Report::refused(format!("fact-owner: FAIL -- cannot grade: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let failures = selftest_failures();
        let mut report = Report::default();
        if !failures.is_empty() {
            for line in &failures {
                report.err(format!("fact-owner: SELFTEST FAIL -- {line}"));
            }
            report.code = 1;
            return report;
        }
        report.out(format!(
            "fact-owner: selftest OK -- {} fixture cases, each in its direction",
            cases().len() + 1
        ));
        report
    }

    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let asked = moved.paths.contains(REGISTER) || !moved_crates(&moved.paths).is_empty();
        asked.then(|| found_in(tree, Scope::Files(&moved.paths)))
    }

    /// The moved crates whole, or every crate where the register moved: seconds for the largest.
    fn change_whole(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        let crates = moved_crates(&moved.paths);
        Some(if moved.paths.contains(REGISTER) {
            found_in(tree, Scope::Whole)
        } else {
            found_in(tree, Scope::Crates(&crates))
        })
    }

    fn count_reads(&self) -> Option<Reads> {
        Some(COUNT_READS)
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(repay_tallies(tree))
    }

    /// Every holder, of the crate `which` names or of all: its key, what keeps its rows, where it
    /// stands and where it is. `entities` lists what the entity stage finds instead, a line for
    /// each holder of each entity and for each group of types kept twice, as the register lists
    /// them.
    fn list(&self, cx: &Context, which: &str) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("fact-owner: FAIL -- cannot list: {e}")),
        };
        if which == "entities" {
            return entity_list(corpus);
        }
        let graded = match grade(corpus) {
            Ok(graded) => graded,
            Err(e) => return Report::refused(format!("fact-owner: FAIL -- cannot list: {e}")),
        };
        let (owned, waiting) = standings(corpus, &graded);
        let mut report = Report::default();
        for holder in &graded.holders {
            let krate = holder.module.split("::").next().unwrap_or(&holder.module);
            if !which.is_empty() && krate != which {
                continue;
            }
            report.out(format!(
                "{}\t{}\t{}\t{}:{}",
                holder.key(),
                holder.rows,
                standing(holder, &waiting, &owned),
                holder.file,
                holder.line
            ));
        }
        report
    }
}

/// A fixture tree: the register, a design sentence for each basis, a core crate with a row store,
/// a crate of the doors and one of the driver.
fn fixture() -> BTreeMap<&'static str, String> {
    let mut files: BTreeMap<&'static str, String> = BTreeMap::new();
    files.insert(
        "docs/design.md",
        "# Design\nThe doors keep the places of the ABI's objects.\nThe driver keeps the timer \
         table.\nThe session keeps the subscribers.\n"
            .to_string(),
    );
    files.insert("crates/wz-core-demo/Cargo.toml", "[package]\n".to_string());
    files.insert(
        "crates/wz-core-demo/src/lib.rs",
        "pub mod rows;\npub mod link;\npub mod key;\n".to_string(),
    );
    files.insert(
        "crates/wz-core-demo/src/link.rs",
        "#[derive(Clone, Copy)]\npub struct FaceId(pub u16);\npub struct Flow {\n    sn: u32,\n}\n\
         pub struct Peer {\n    flow: Flow,\n    face: FaceId,\n}\n\
         pub struct Peers {\n    rows: crate::rows::SlotMap<Peer, 8>,\n}\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-core-demo/src/key.rs",
        "pub struct Key {\n    text: [u8; 32],\n}\npub struct Keys {\n    rows: [Key; 4],\n}\n\
         pub struct Bytes {\n    b: Vec<u8>,\n}\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-core-demo/src/rows.rs",
        "pub struct SlotMap<T, const N: usize> {\n    slots: [Option<T>; N],\n}\n\
         pub struct Subscribers {\n    rows: SlotMap<Sub, 8>,\n}\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-capi-demo/Cargo.toml",
        "[package]\nname = \"wz-capi-demo\"\n[dependencies]\nwz-core-demo = { path = \"../wz-core-demo\" }\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-capi-demo/src/lib.rs",
        "mod places;\nmod engine;\nmod link;\n#[cfg(test)]\nmod tests;\n".to_string(),
    );
    files.insert(
        CAPI_LINK,
        "pub struct Face {\n    flow: wz_core_demo::link::Flow,\n}\n".to_string(),
    );
    files.insert(
        "crates/wz-capi-demo/src/places.rs",
        "pub struct Places {\n    rows: [\n        Place;\n        8\n    ],\n    count: u8,\n}\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-capi-demo/src/engine.rs",
        "pub struct Engine {\n    subscribers: Vec<\n        Sub,\n    >,\n    scratch: Vec<u8>,\n    \
         view: &'static [Sub],\n    pads: [*mut u8; 3],\n    #[cfg(test)]\n    probe: Vec<Sub>,\n}\n"
            .to_string(),
    );
    files.insert(
        "crates/wz-capi-demo/src/tests.rs",
        "struct T {\n    rows: Vec<Sub>,\n}\n".to_string(),
    );
    files.insert(
        "crates/wz-runtime-demo/Cargo.toml",
        "[package]\n".to_string(),
    );
    files.insert(
        "crates/wz-runtime-demo/src/lib.rs",
        "pub mod timer;\n".to_string(),
    );
    files.insert(
        "crates/wz-runtime-demo/src/timer.rs",
        "pub struct TimerTable {\n    slots: wz_core::SlotMap<Timer, 4>,\n}\n".to_string(),
    );
    files.insert(
        "crates/wz-runtime-host/Cargo.toml",
        "[package]\n".to_string(),
    );
    files.insert(IMAGE_FORMS, "# The forms of the images.\n".to_string());
    files.insert(
        LAYERS,
        "[[layer]]\nname = \"core\"\nmembers = [\"wz-core-demo\"]\n\
         [[layer]]\nname = \"runtime\"\nmembers = [\"wz-runtime-demo\"]\n\
         [[layer]]\nname = \"abi\"\nmembers = [\"wz-capi-demo\"]\n\
         [[layer]]\nname = \"tool\"\nmembers = [\"wz-runtime-host\"]\n"
            .to_string(),
    );
    files.insert(REGISTER, FIXTURE_REGISTER.to_string());
    files
}

const FIXTURE_REGISTER: &str = r#"{
  "layers": [
    {"crate": "wz-capi-demo", "layer": "L4", "basis": {"at": "docs/design.md:2", "quote": "The doors keep"}},
    {"crate": "wz-runtime-demo", "layer": "L0", "basis": {"at": "docs/design.md:3", "quote": "The driver keeps"}}
  ],
  "outside": [
    {"crate": "wz-runtime-host", "why": "a host's tool, in no image"}
  ],
  "primitives": [
    {"name": "SlotMap", "at": "crates/wz-core-demo/src/rows.rs"}
  ],
  "facts": [
    {"id": "places", "what": "the places of the objects", "owner": "L4", "modules": ["wz-capi-demo::places"],
     "basis": {"at": "docs/design.md:2", "quote": "places of the ABI"}},
    {"id": "timers", "what": "the timer table", "owner": "L0", "modules": ["wz-runtime-demo::timer"],
     "basis": {"at": "docs/design.md:3", "quote": "the timer"}},
    {"id": "subscribers", "what": "the subscribers", "owner": "L3", "modules": ["wz-core-demo::rows"],
     "basis": {"at": "docs/design.md:4", "quote": "the subscribers"}}
  ],
  "repay": [
    {"module": "wz-capi-demo::engine", "fact": "subscribers", "to": "docs/design.md the session",
     "sites": ["Engine.subscribers"]}
  ],
  "paid": ["wz-capi-demo::engine::Engine.gone"],
  "entities": [
    {"id": "link", "kind": "record", "what": "a link to a peer",
     "pico": "`vendor/zenoh-pico/include/zenoh-pico/transport/transport.h` @ `} _z_transport_peer_unicast_t;`",
     "owner": ["wz-core-demo::link::Flow", "wz-core-demo::link::Peer", "wz-core-demo::link::Peers"],
     "placement": [],
     "lane": "ONE-link", "lane_owner": "one-owner-demo",
     "seeds": ["wz-core-demo::link::Flow"], "seeds_from": "the link lane's table",
     "identity": ["wz-core-demo::link::FaceId"],
     "holders": ["wz-capi-demo::link::Face", "wz-core-demo::link::Flow", "wz-core-demo::link::Peer",
                 "wz-core-demo::link::Peers"]},
    {"id": "key", "kind": "record", "what": "a key expression",
     "pico": "`vendor/zenoh-pico/include/zenoh-pico/session/keyexpr.h` @ `} _z_declared_keyexpr_t;`",
     "owner": ["wz-core-demo::key::Key", "wz-core-demo::key::Keys"], "placement": [],
     "lane": "ONE-decl", "lane_owner": "one-owner-demo",
     "seeds": ["wz-core-demo::key::Key"], "seeds_from": "the decl lane's table", "identity": [],
     "holders": ["wz-core-demo::key::Key", "wz-core-demo::key::Keys"]},
    {"id": "value", "kind": "value", "what": "a payload",
     "pico": "`vendor/zenoh-pico/include/zenoh-pico/collections/bytes.h` @ `} _z_bytes_t;`",
     "owner": ["wz-core-demo::key::Bytes"], "placement": [],
     "lane": "ONE-value", "lane_owner": "one-owner-demo",
     "seeds": ["wz-core-demo::key::Bytes"], "seeds_from": "the value lane's table", "identity": [],
     "holders": ["wz-core-demo::key::Bytes"]}
  ],
  "duplicates": [],
  "carried": []
}
"#;

/// A change to the fixture tree.
type Change = fn(&mut BTreeMap<&'static str, String>);

fn edit(files: &mut BTreeMap<&'static str, String>, path: &'static str, old: &str, new: &str) {
    let text = files.get(path).cloned().unwrap_or_default();
    files.insert(path, text.replacen(old, new, 1));
}

fn append(files: &mut BTreeMap<&'static str, String>, path: &'static str, more: &str) {
    files.entry(path).or_default().push_str(more);
}

const ENGINE: &str = "crates/wz-capi-demo/src/engine.rs";

/// The fixture's one holder of the link outside its owner.
const CAPI_LINK: &str = "crates/wz-capi-demo/src/link.rs";

/// One case: its name, the change, and words a finding must hold (none: no finding at all).
type Case = (&'static str, Change, Option<&'static str>);

fn case(name: &'static str, change: Change, want: Option<&'static str>) -> Case {
    (name, change, want)
}

/// Every case of the selftest.
fn cases() -> Vec<Case> {
    vec![
        case(
            "a holder planted where its layer owns no fact",
            |f| append(f, ENGINE, "pub struct Extra {\n    queue: std::collections::VecDeque<Sub>,\n}\n"),
            Some("wz-capi-demo::engine::Extra.queue keeps rows (VecDeque) in wz-capi-demo (L4)"),
        ),
        case(
            "a holder in a type its layer owns a fact in, in a module it owns none in",
            |f| {
                append(f, ENGINE, "pub struct Kept {\n    queue: Vec<Sub>,\n}\n");
                edit(f, REGISTER, "[\"wz-capi-demo::places\"]", "[\"wz-capi-demo::places\", \"wz-capi-demo::engine::Kept\"]");
            },
            None,
        ),
        case(
            "a fact kept in one field of a type, which a repay group still lists",
            |f| edit(f, REGISTER, "[\"wz-capi-demo::places\"]", "[\"wz-capi-demo::places\", \"wz-capi-demo::engine::Engine.subscribers\"]"),
            Some("repay: wz-capi-demo::engine::Engine.subscribers is in a module its layer owns a fact in"),
        ),
        case(
            "a fact kept in a field its type does not have",
            |f| edit(f, REGISTER, "[\"wz-capi-demo::places\"]", "[\"wz-capi-demo::places\", \"wz-capi-demo::engine::Engine.subscriber\"]"),
            Some("wz-capi-demo::engine::Engine.subscriber, which is no module of the tree and no type of one"),
        ),
        case(
            "a fact kept in a type its module does not define",
            |f| edit(f, REGISTER, "[\"wz-capi-demo::places\"]", "[\"wz-capi-demo::places\", \"wz-capi-demo::engine::Kep\"]"),
            Some("wz-capi-demo::engine::Kep, which is no module of the tree and no type of one"),
        ),
        case(
            "the same holder in a module its layer owns a fact in",
            |f| append(f, "crates/wz-capi-demo/src/places.rs", "pub struct More {\n    held: BTreeMap<u32, Place>,\n}\n"),
            None,
        ),
        case(
            "a holder that was paid comes back",
            |f| edit(f, ENGINE, "    scratch: Vec<u8>,\n", "    scratch: Vec<u8>,\n    gone: Vec<Sub>,\n"),
            Some("wz-capi-demo::engine::Engine.gone keeps rows (Vec) again"),
        ),
        case(
            "a listed holder that left",
            |f| edit(f, ENGINE, "    subscribers: Vec<\n        Sub,\n    >,\n", ""),
            Some("repay: wz-capi-demo::engine::Engine.subscribers keeps no rows there now"),
        ),
        case(
            "a listed holder whose rows went into bytes no type names",
            |f| edit(f, ENGINE, "Vec<\n        Sub,\n    >", "core::ptr::NonNull<[u8]>"),
            Some("repay: wz-capi-demo::engine::Engine.subscribers keeps no rows there now"),
        ),
        case(
            "a listed holder whose rows went into storage of a type the register lists",
            |f| {
                edit(f, ENGINE, "Vec<\n        Sub,\n    >", "Lent");
                append(f, ENGINE, "struct Lent(core::ptr::NonNull<[u8]>);\n");
                edit(f, REGISTER, "wz-core-demo/src/rows.rs\"}", "wz-core-demo/src/rows.rs\"},\n    {\"name\": \"Lent\", \"at\": \"crates/wz-capi-demo/src/engine.rs\"}");
            },
            None,
        ),
        case(
            "a new entry of repay, which a landing counts and this tree does not refuse",
            |f| {
                append(f, ENGINE, "pub struct Extra {\n    queue: Vec<Sub>,\n}\n");
                edit(f, REGISTER, "\"sites\": [\"Engine.subscribers\"]", "\"sites\": [\"Engine.subscribers\", \"Extra.queue\"]");
            },
            None,
        ),
        case(
            "a basis whose sentence changed",
            |f| edit(f, "docs/design.md", "The driver keeps the timer", "The driver holds the timer"),
            Some("holds \"The driver keeps\" on no line"),
        ),
        case(
            "a basis whose line moved",
            |f| edit(f, "docs/design.md", "# Design\n", "# Design\n\n"),
            Some("line 3 of docs/design.md does: move the line"),
        ),
        case(
            "a crate of a held family the register does not place",
            |f| {
                f.insert("crates/wz-capi-new/Cargo.toml", "[package]\n".to_string());
            },
            Some("wz-capi-new is placed neither above L3 nor outside"),
        ),
        case(
            "a fact kept in a module the tree does not have",
            |f| edit(f, REGISTER, "\"wz-runtime-demo::timer\"", "\"wz-runtime-demo::timers\""),
            Some("is kept in wz-runtime-demo::timers, which is no module of the tree"),
        ),
        case(
            "a row store of the core, named by its primitive",
            |f| append(f, ENGINE, "pub struct Lent {\n    rows: wz_core::SlotMap<Sub, 2>,\n}\n"),
            Some("wz-capi-demo::engine::Lent.rows keeps rows (SlotMap)"),
        ),
        case(
            "a collection behind an alias",
            |f| append(f, ENGINE, "type Queue = Vec<Sub>;\npub struct Aliased {\n    q: Option<Queue>,\n}\n"),
            Some("wz-capi-demo::engine::Aliased.q keeps rows (Queue = Vec)"),
        ),
        case(
            "a type whose name is an alias of rows in another module",
            |f| {
                append(f, CAPI_LINK, "type Owing = Vec<Sub>;\n");
                append(f, ENGINE, "pub struct Owing {\n    left: u32,\n}\npub struct Told {\n    last: Option<Owing>,\n}\n");
            },
            None,
        ),
        case(
            "an alias of rows a use brings from another module under a name of its own",
            |f| {
                append(f, CAPI_LINK, "pub type Owing = Option<Row>;\ntype Row = Vec<Sub>;\n");
                append(f, ENGINE, "use crate::link::Owing as Told;\npub struct Row;\npub struct Kept {\n    last: Told,\n}\n");
            },
            Some("wz-capi-demo::engine::Kept.last keeps rows (Told = Row = Vec)"),
        ),
        case(
            "an alias of rows named by its path",
            |f| {
                append(f, CAPI_LINK, "pub type Owing = Vec<Sub>;\n");
                append(f, ENGINE, "pub struct Reached {\n    last: crate::link::Owing,\n}\n");
            },
            Some("wz-capi-demo::engine::Reached.last keeps rows (Owing = Vec)"),
        ),
        case(
            "an array of units, which keeps nothing",
            |f| {
                append(f, CAPI_LINK, "pub type Width = <[(); 4] as Wide>::Unsigned;\n");
                append(f, ENGINE, "pub struct Cells {\n    mode: crate::link::Width,\n}\n");
            },
            None,
        ),
        case(
            "a type of the crate that has the name of a row store of another",
            |f| append(f, ENGINE, "mod own {\n    pub struct SlotMap {\n        bits: u32,\n    }\n    pub struct Mapped {\n        slots: SlotMap,\n    }\n}\n"),
            None,
        ),
        case(
            "an array of an alias that is a number in one module and rows in another",
            |f| {
                append(f, CAPI_LINK, "type Word = Sub;\n");
                append(f, ENGINE, "type Word = u32;\npub struct Words {\n    all: [Word; 2],\n}\n");
            },
            None,
        ),
        case(
            "a static a macro declares",
            |f| append(f, ENGINE, "thread_local! {\n    static SEEN: RefCell<Vec<Sub>> = RefCell::new(Vec::new());\n}\n"),
            Some("wz-capi-demo::engine::SEEN keeps rows (Vec)"),
        ),
        case(
            "a repay group whose fact its own layer owns",
            |f| edit(f, REGISTER, "\"fact\": \"subscribers\"", "\"fact\": \"places\""),
            Some("keeps places, which its own layer L4 owns"),
        ),
        case(
            "a fact of the driver kept in a crate of the doors",
            |f| edit(f, REGISTER, "\"wz-runtime-demo::timer\"", "\"wz-capi-demo::places\""),
            Some("timers is owned by L0, and its module wz-capi-demo::places is in wz-capi-demo, which is L4"),
        ),
        case(
            "a destination that names no section",
            |f| edit(f, REGISTER, "\"docs/design.md the session\"", "\"docs/design.md\""),
            Some("names a document and no section of it"),
        ),
        case(
            "an entity's record kept by value in another crate, not listed",
            |f| append(f, ENGINE, "pub struct Twin {\n    flow: wz_core_demo::link::Flow,\n}\n"),
            Some("entity link: wz-capi-demo::engine::Twin keeps its state and is not among its holders"),
        ),
        case(
            "one id of an entity by value is a handle, no holder",
            |f| append(f, ENGINE, "pub struct Handle {\n    face: wz_core_demo::link::FaceId,\n}\n"),
            None,
        ),
        case(
            "ids of an entity in a collection are handles, no table of it",
            |f| append(f, "crates/wz-core-demo/src/link.rs", "pub struct Told {\n    faces: Vec<FaceId>,\n}\n"),
            None,
        ),
        case(
            "a listed holder that keeps none of the state now",
            |f| edit(f, CAPI_LINK, "flow: wz_core_demo::link::Flow", "flow: u32"),
            Some("entity link: wz-capi-demo::link::Face is listed among its holders and is none now"),
        ),
        case(
            "a shared pointer to an entity's record is a view, no holder",
            |f| append(f, ENGINE, "pub struct Shared {\n    peer: std::sync::Arc<wz_core_demo::link::Peer>,\n}\n"),
            None,
        ),
        case(
            "a generic type of the crate passes the record it is given on",
            |f| {
                append(
                    f,
                    ENGINE,
                    "pub struct Room<V>(core::cell::UnsafeCell<V>);\n\
                     pub struct Kept {\n    room: Room<wz_core_demo::link::Flow>,\n}\n",
                );
            },
            Some("entity link: wz-capi-demo::engine::Kept keeps its state"),
        ),
        case(
            "a record named through a glob of the dependency",
            |f| append(f, ENGINE, "use wz_core_demo::link::*;\npub struct Glob {\n    peer: Peer,\n}\n"),
            Some("entity link: wz-capi-demo::engine::Glob keeps its state"),
        ),
        case(
            "a type of a test build keeps no entity's state",
            |f| append(f, "crates/wz-capi-demo/src/tests.rs", "struct Probe {\n    flow: wz_core_demo::link::Flow,\n}\n"),
            None,
        ),
        case(
            "a seed the tree defines no more is gone, no finding",
            |f| edit(f, REGISTER, "\"seeds\": [\"wz-core-demo::link::Flow\"]", "\"seeds\": [\"wz-core-demo::link::Flow\", \"wz-core-demo::link::Folded\"]"),
            None,
        ),
        case(
            "an id that is not Copy",
            |f| edit(f, "crates/wz-core-demo/src/link.rs", "#[derive(Clone, Copy)]\n", ""),
            Some("identity wz-core-demo::link::FaceId is not Copy"),
        ),
        case(
            "an entity whose pico record is not placed",
            |f| edit(f, REGISTER, "transport.h` @ `} _z_transport", "transport.h:117 } _z_transport"),
            Some("entities: link: pico"),
        ),
        case(
            "two crates that each define a type of one name, not listed",
            |f| append(f, ENGINE, "pub struct Peer {\n    n: u8,\n}\n"),
            Some("duplicates: name wz-capi-demo::engine::Peer, wz-core-demo::link::Peer keep one state twice"),
        ),
        case(
            "two types of two crates that hold the same types, not listed",
            |f| {
                append(
                    f,
                    ENGINE,
                    "pub struct Mirror {\n    flow: wz_core_demo::link::Flow,\n    face: wz_core_demo::link::FaceId,\n}\n",
                );
                edit(f, REGISTER, "\"wz-capi-demo::link::Face\",", "\"wz-capi-demo::link::Face\", \"wz-capi-demo::engine::Mirror\",");
            },
            Some("duplicates: fields wz-capi-demo::engine::Mirror, wz-core-demo::link::Peer keep one state twice"),
        ),
        case(
            "a listed duplicate found no more",
            |f| {
                edit(
                    f,
                    REGISTER,
                    "\"duplicates\": []",
                    "\"duplicates\": [{\"kind\": \"name\", \"types\": [\"wz-capi-demo::engine::Gone\", \"wz-core-demo::link::Gone\"]}]",
                );
            },
            Some("duplicates: name wz-capi-demo::engine::Gone, wz-core-demo::link::Gone is listed and is found no more"),
        ),
        case(
            "a type of borrows of an entity's records views them, no holder",
            |f| append(f, ENGINE, "pub struct Lend<'a> {\n    flow: &'a mut wz_core_demo::link::Flow,\n    peer: &'a wz_core_demo::link::Peer,\n}\n"),
            None,
        ),
        case(
            "a column a storage policy names keeps the records in a collection",
            |f| {
                append(
                    f,
                    ENGINE,
                    "pub trait Storage {\n    type Column<T, const N: usize>;\n}\npub struct Heap;\n\
                     impl Storage for Heap {\n    type Column<T, const N: usize> = Vec<T>;\n}\n\
                     pub struct Flows<P: Storage = Heap> {\n    rows: <P as Storage>::Column<wz_core_demo::link::Flow, 4>,\n}\n\
                     pub struct Around {\n    flows: Flows,\n}\n",
                );
            },
            Some("entity link: wz-capi-demo::engine::Flows keeps its state and is not among its holders (Flows holds wz-core-demo::link::Flow in a collection"),
        ),
        case(
            "the owner placed where the register does not place it",
            |f| append(f, ENGINE, "pub struct Home {\n    peers: wz_core_demo::link::Peers,\n}\n"),
            Some("entity link: wz-capi-demo::engine::Home.peers places its owner and is not its placement"),
        ),
        case(
            "a listed placement that places the owner no more",
            |f| edit(f, REGISTER, "\"placement\": [],\n     \"lane\": \"ONE-link\"", "\"placement\": [\"wz-capi-demo::engine::Gone.peers\"],\n     \"lane\": \"ONE-link\""),
            Some("entity link: wz-capi-demo::engine::Gone.peers is listed as its placement and places it no more"),
        ),
        case(
            "a value carried again under another name",
            |f| append(f, ENGINE, "pub struct Buf(wz_core_demo::key::Bytes);\n"),
            Some("entity value: wz-capi-demo::engine::Buf is a form of it and is not among its forms"),
        ),
        case(
            "a value contained in a type of more fields is no form of it",
            |f| append(f, ENGINE, "pub struct Sample {\n    payload: wz_core_demo::key::Bytes,\n    n: u8,\n}\n"),
            None,
        ),
        case(
            "a part the owner's row shares with another type holds neither's state",
            |f| {
                edit(f, "crates/wz-core-demo/src/link.rs", "pub struct Peer {\n", "pub struct Common {\n    n: u8,\n}\npub struct Peer {\n    common: Common,\n");
                append(f, ENGINE, "pub struct Member {\n    common: wz_core_demo::link::Common,\n    n: u8,\n}\n");
            },
            None,
        ),
        case(
            "a value given a placement",
            |f| edit(f, REGISTER, "\"owner\": [\"wz-core-demo::key::Bytes\"], \"placement\": []", "\"owner\": [\"wz-core-demo::key::Bytes\"], \"placement\": [\"x.y\"]"),
            Some("entities: value: a value is carried in its form, placed nowhere"),
        ),
    ]
}

/// The fixture with `change` made, graded.
fn graded_with(change: Change) -> Result<Graded, String> {
    let mut files = fixture();
    change(&mut files);
    grade(&Corpus::in_memory(files))
}

/// Why a case does not hold, if it does not.
fn case_failure(name: &str, change: Change, want: Option<&str>) -> Option<String> {
    let graded = match graded_with(change) {
        Ok(graded) => graded,
        Err(e) => return Some(format!("{name}: cannot grade: {e}")),
    };
    match want {
        None if graded.findings.is_empty() => None,
        None => Some(format!(
            "{name}: want no finding, got {:?}",
            graded.findings
        )),
        Some(words) if graded.findings.iter().any(|f| f.contains(words)) => None,
        Some(words) => Some(format!(
            "{name}: want a finding holding {words:?}, got {:?}",
            graded.findings
        )),
    }
}

fn selftest_failures() -> Vec<String> {
    let mut failures: Vec<String> = cases()
        .into_iter()
        .filter_map(|(name, change, want)| case_failure(name, change, want))
        .collect();
    let mut files = fixture();
    files.remove(REGISTER);
    if grade(&Corpus::in_memory(files)).is_ok() {
        failures.push("a tree without its register is graded".to_string());
    }
    let said = grade(&Corpus::in_memory(fixture()))
        .map(|graded| graded.entities.iter().flat_map(entity_lines).collect())
        .unwrap_or_else(|e| vec![e])
        .join("\n");
    if !said.contains("  link: RED -- 4 holder(s)") || !said.contains("  key: GREEN -- 2 holder(s)")
    {
        failures.push(format!(
            "the fixture's link is not red with four holders and its key green with two: {said}"
        ));
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change;

    #[test]
    fn fact_owner_gate_is_wired_and_named_by_its_module() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "fact_owner_gate");
    }

    #[test]
    fn fact_owner_gate_fixture_holds_each_holder_where_the_register_puts_it() {
        let graded = graded_with(|_| {}).expect("the fixture grades");
        assert_eq!(graded.findings, Vec::<String>::new());
        let keys: Vec<(String, String)> = graded
            .holders
            .iter()
            .map(|h| (h.key(), h.rows.clone()))
            .collect();
        assert_eq!(
            keys,
            [
                (
                    "wz-capi-demo::engine::Engine.subscribers".to_string(),
                    "Vec".to_string()
                ),
                (
                    "wz-capi-demo::places::Places.rows".to_string(),
                    "[_; N]".to_string()
                ),
                (
                    "wz-runtime-demo::timer::TimerTable.slots".to_string(),
                    "SlotMap".to_string()
                ),
            ]
        );
        assert_eq!((graded.owned, graded.waiting, graded.crates), (2, 1, 2));
        assert_eq!(graded.holders[1].line, 2);
    }

    /// What the check says of the entities of `corpus`.
    fn said(corpus: &Corpus) -> String {
        let mut ignored = Vec::new();
        let register =
            read_register(corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(corpus, &register).expect("the tree grades");
        entity_lines(&graded).join("\n") + "\n"
    }

    #[test]
    fn fact_owner_gate_says_a_red_entity_and_fails_on_a_finding_alone() {
        let report = checked(&Corpus::in_memory(fixture()));
        // Red when an entity the register lists as kept twice fails the check, or goes unsaid.
        assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
        assert!(
            report.stdout.contains("  link: RED -- 4 holder(s)"),
            "{}",
            report.stdout
        );
        // A holder the register does not list is a finding, and the entities are said beside it.
        let mut files = fixture();
        edit(&mut files, REGISTER, "\"wz-capi-demo::link::Face\", ", "");
        let report = checked(&Corpus::in_memory(files));
        assert_eq!(report.code, 1, "{}", report.stdout);
        assert!(
            report.stderr.contains("wz-capi-demo::link::Face"),
            "{}",
            report.stderr
        );
        assert!(
            report.stdout.contains("  link: RED -- 4 holder(s)"),
            "{}",
            report.stdout
        );
    }

    #[test]
    fn fact_owner_gate_selftest_cases_each_hold() {
        for (name, change, want) in cases() {
            assert_eq!(case_failure(name, change, want), None, "{name}");
        }
        assert_eq!(cases().len(), 49);
    }

    #[test]
    fn fact_owner_gate_counts_each_holder_repay_lists() {
        let held = |files| {
            let tallies = GATE
                .counts(&Corpus::in_memory(files), &Parts::none())
                .expect("the gate holds a count")
                .expect("the register reads");
            let keys: Vec<String> = tallies["waiting in repay"].held.keys().cloned().collect();
            assert_eq!(tallies["waiting in repay"].total(), keys.len());
            keys
        };
        let one = "wz-capi-demo::engine::Engine.subscribers";
        assert_eq!(held(fixture()), [one]);
        let mut files = fixture();
        let sites = "\"sites\": [\"Engine.subscribers\"]";
        let more = "\"sites\": [\"Engine.subscribers\", \"Extra.queue\"]";
        edit(&mut files, REGISTER, sites, more);
        // Red when a holder is counted only where the tree still holds it: the register lists it.
        assert_eq!(held(files), [one, "wz-capi-demo::engine::Extra.queue"]);
        // Red when a register that is not there counts as one that lists none.
        let mut files = fixture();
        files.remove(REGISTER);
        assert!(matches!(
            GATE.counts(&Corpus::in_memory(files), &Parts::none()),
            Some(Err(_))
        ));
    }

    #[test]
    fn fact_owner_gate_refuses_a_tree_without_its_register() {
        let mut files = fixture();
        files.remove(REGISTER);
        let refused = grade(&Corpus::in_memory(files)).map(|g| g.findings);
        assert_eq!(
            refused,
            Err("no register at deploy/fact_owners.json".to_string())
        );
    }

    #[test]
    fn fact_owner_gate_reads_buffers_views_and_pointers_as_no_rows() {
        let shapes = wz_corpus::Shapes::parse(
            "struct A<'a> { a: Vec<u8>, b: [core::sync::atomic::AtomicU32; 4], c: &'a [Row], \
             d: [*mut c_void; 3], e: Box<[MaybeUninit<u8>]>, f: [Option<u16>; 2], g: fn(&[Row]), \
             h: PhantomData<Vec<Row>> }\n\
             struct B<'a> { a: Vec<(u64, u64)>, b: &'a mut [Row], c: Box<[Row]>, d: [[u8; 16]; 2], \
             e: HashMap<u32, u8>, f: Mutex<RefCell<Vec<Row>>> }\n",
        )
        .expect("parses");
        let aliases = Aliases::new();
        let primitives = BTreeMap::new();
        let rows: Vec<Option<String>> = shapes
            .sites
            .iter()
            .map(|site| rows_in(&site.shape, Names::Alone(&aliases), &primitives, 0))
            .collect();
        let want: Vec<Option<&str>> = vec![
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            Some("Vec"),
            Some("[_]"),
            Some("[_]"),
            Some("[_; N]"),
            Some("HashMap"),
            Some("Vec"),
        ];
        assert_eq!(
            rows,
            want.into_iter()
                .map(|w| w.map(str::to_string))
                .collect::<Vec<_>>()
        );
    }

    /// The holders of this repository, as `--list` prints them, for a run that cannot start the
    /// binary: the census the register's lists are written from.
    #[test]
    #[ignore = "reads this repository and prints every holder: run it by name"]
    fn fact_owner_gate_prints_the_holders_and_judges_nothing() {
        let cx = Context::new(crate::gate::this_repository());
        let report = FactOwnerGate.list(&cx, "");
        println!("{}", report.stdout);
        let graded = cx.corpus().map_err(|e| e.to_string()).and_then(grade);
        match graded {
            Ok(graded) => {
                for finding in &graded.findings {
                    println!("FINDING {finding}");
                }
            }
            Err(e) => println!("CANNOT GRADE {e}"),
        }
    }

    #[test]
    fn fact_owner_gate_gives_each_entity_its_holders_and_its_verdict() {
        let corpus = Corpus::in_memory(fixture());
        let mut ignored = Vec::new();
        let register =
            read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(&corpus, &register).expect("the fixture grades");
        assert_eq!(graded.findings, Vec::<String>::new());
        let verdicts: Vec<(&str, bool, Vec<&str>)> = graded
            .verdicts
            .iter()
            .map(|v| {
                (
                    v.id.as_str(),
                    v.green(),
                    v.holders.keys().map(String::as_str).collect(),
                )
            })
            .collect();
        assert_eq!(
            verdicts,
            [
                (
                    "link",
                    false,
                    vec![
                        "wz-capi-demo::link::Face",
                        "wz-core-demo::link::Flow",
                        "wz-core-demo::link::Peer",
                        "wz-core-demo::link::Peers",
                    ]
                ),
                (
                    "key",
                    true,
                    vec!["wz-core-demo::key::Key", "wz-core-demo::key::Keys"]
                ),
                ("value", true, vec!["wz-core-demo::key::Bytes"]),
            ]
        );
        assert!(graded.duplicates.is_empty());
        let lines = said(&corpus);
        assert!(lines.contains("  link: RED -- 4 holder(s)"), "{}", lines);
        assert!(
            lines.contains("  key: GREEN -- 2 holder(s); placed nowhere;"),
            "{}",
            lines
        );
        assert!(
            lines.contains("  value: GREEN -- 1 form(s); a value;"),
            "{}",
            lines
        );

        let mut files = fixture();
        edit(
            &mut files,
            CAPI_LINK,
            "flow: wz_core_demo::link::Flow",
            "flow: u32",
        );
        edit(&mut files, REGISTER, "\"wz-capi-demo::link::Face\", ", "");
        let corpus = Corpus::in_memory(files);
        let lines = said(&corpus);
        assert!(
            lines.starts_with("fact-owner entities: GREEN -- 3 of 3"),
            "{}",
            lines
        );
        let listed = entity_list(&corpus).stdout;
        assert!(
            listed.contains(
                "holder\tlink\twz-core-demo::link::Peer\tcrates/wz-core-demo/src/link.rs:6\t"
            ),
            "{listed}"
        );
    }

    #[test]
    fn fact_owner_gate_counts_a_seed_the_tree_defines_no_more_as_gone() {
        let mut files = fixture();
        edit(
            &mut files,
            REGISTER,
            "\"seeds\": [\"wz-core-demo::link::Flow\"]",
            "\"seeds\": [\"wz-core-demo::link::Flow\", \"wz-core-demo::link::Folded\"]",
        );
        let corpus = Corpus::in_memory(files);
        let mut ignored = Vec::new();
        let register =
            read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(&corpus, &register).expect("the fixture grades");
        assert_eq!(graded.findings, Vec::<String>::new());
        assert_eq!(graded.verdicts[0].gone, ["wz-core-demo::link::Folded"]);
        assert_eq!(graded.verdicts[0].holders.len(), 4);
        let lines = said(&corpus);
        assert!(
            lines.contains("; seeds gone: wz-core-demo::link::Folded\n"),
            "{}",
            lines
        );
        assert!(
            entity_list(&corpus)
                .stdout
                .contains("gone\tlink\twz-core-demo::link::Folded"),
            "{}",
            lines
        );
    }

    #[test]
    fn fact_owner_gate_holds_an_owner_placed_twice_red() {
        let mut files = fixture();
        edit(
            &mut files,
            CAPI_LINK,
            "flow: wz_core_demo::link::Flow",
            "flow: u32",
        );
        edit(&mut files, REGISTER, "\"wz-capi-demo::link::Face\", ", "");
        append(
            &mut files,
            ENGINE,
            "pub struct Home {\n    peers: wz_core_demo::link::Peers,\n}\n\
             pub struct Spare {\n    peers: wz_core_demo::link::Peers,\n}\n",
        );
        edit(
            &mut files,
            REGISTER,
            "\"placement\": [],\n     \"lane\": \"ONE-link\"",
            "\"placement\": [\"wz-capi-demo::engine::Home.peers\", \
             \"wz-capi-demo::engine::Spare.peers\"],\n     \"lane\": \"ONE-link\"",
        );
        let corpus = Corpus::in_memory(files);
        let mut ignored = Vec::new();
        let register =
            read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(&corpus, &register).expect("the fixture grades");
        assert_eq!(graded.findings, Vec::<String>::new());
        let link = &graded.verdicts[0];
        assert_eq!(
            link.placements,
            [
                "wz-capi-demo::engine::Home.peers",
                "wz-capi-demo::engine::Spare.peers"
            ]
        );
        assert!(!link.green());
        let lines = said(&corpus);
        assert!(
            lines.contains(
                "  link: RED -- 3 holder(s); placed at wz-capi-demo::engine::Home.peers, \
                 wz-capi-demo::engine::Spare.peers;"
            ),
            "{}",
            lines
        );
    }

    #[test]
    fn fact_owner_gate_counts_the_places_of_an_owner_form_by_form() {
        let names =
            |places: &[&str]| -> Vec<String> { places.iter().map(|p| p.to_string()).collect() };
        let verdict = |forms: Vec<(String, Vec<String>)>| EntityVerdict {
            id: "decl".to_string(),
            kind: EntityKind::Record,
            pico: String::new(),
            lane: String::new(),
            lane_owner: String::new(),
            owner: vec![("a::Row".to_string(), true)],
            holders: [("a::Row".to_string(), (String::new(), String::new()))]
                .into_iter()
                .collect(),
            placements: names(&["a::A.rows", "a::B.rows"]),
            groups: vec![(names(&["a::A.rows"]), None), (names(&["a::B.rows"]), None)],
            forms,
            gone: Vec::new(),
            tables: Vec::new(),
        };
        // Two places of the tree, each linked by a form of its own: one place in every build.
        let apart = verdict(vec![
            ("coop".to_string(), names(&["a::A.rows"])),
            ("tok".to_string(), names(&["a::B.rows"])),
            ("bare".to_string(), Vec::new()),
        ]);
        assert!(apart.green());
        // One form that links both keeps the state twice.
        let together = verdict(vec![
            ("coop".to_string(), names(&["a::A.rows"])),
            ("both".to_string(), names(&["a::A.rows", "a::B.rows"])),
        ]);
        assert!(!together.green());
        // A table that lists no form leaves the tree as the one build.
        assert!(!verdict(Vec::new()).green());
    }

    #[test]
    fn fact_owner_gate_counts_a_table_inside_the_place_that_keeps_it_by_value() {
        let files = [
            ("crates/Cargo.toml", "[workspace]\n"),
            ("crates/a/Cargo.toml", "[package]\nname = \"a\"\n"),
            (
                "crates/a/src/lib.rs",
                "pub trait Storage { type Cols<T>; }\n\
                 pub struct Heap;\n\
                 impl Storage for Heap { type Cols<T> = Own<T>; }\n\
                 pub struct Own<T> { rows: Vec<T> }\n\
                 pub struct Map<T, P: Storage> { cols: P::Cols<T> }\n\
                 pub struct Row { sn: u32 }\n\
                 pub struct Tables<P: Storage> { gets: Map<Row, P>, count: u32 }\n\
                 pub struct Hold { app: Tables<Heap> }\n\
                 pub struct Spare { rows: Vec<Row> }\n",
            ),
        ];
        let corpus = Corpus::in_memory(files);
        let crates: BTreeSet<String> = ["a".to_string()].into_iter().collect();
        let graph = TypeGraph::read(&corpus, &crates).expect("the fixture reads");
        let holdings = graph.holdings(&BTreeSet::new());
        let owner: BTreeSet<DefId> = ["a::Tables", "a::Row"]
            .iter()
            .flat_map(|key| graph.find(key))
            .collect();
        let places = graph.placements(&holdings, &owner);
        let all = |_: DefId| true;
        // The table lies in the field that keeps the tables, told there with the way down; a
        // field that keeps rows of its own is a second place.
        assert_eq!(
            counted(&graph, &holdings, &owner, &places, &all),
            [
                "a::Hold.app contains a::Own (Hold.app > Tables > Own)",
                "a::Spare.rows"
            ]
        );
        // A field the build leaves out keeps it no more: the table, found in no other type, is a
        // place of its own.
        let apart: Vec<Placement> = places
            .iter()
            .filter(|p| p.field.is_none() || graph.defs[p.at].name != "Hold")
            .cloned()
            .collect();
        assert_eq!(
            counted(&graph, &holdings, &owner, &apart, &all),
            ["a::Own", "a::Spare.rows"]
        );
    }

    #[test]
    fn fact_owner_gate_bounds_the_types_that_carry_a_value() {
        let bounded = |files: &mut BTreeMap<&'static str, String>, within: &str| {
            edit(
                files,
                REGISTER,
                "\"carried\": []",
                &format!(
                    "\"carried\": [{{\"value\": \"wz-core-demo::link::Flow\", \"within\": [{within}], \
                     \"why\": \"a link's flow is its peer's\"}}]"
                ),
            );
        };
        let graded = |files: BTreeMap<&'static str, String>| {
            let corpus = Corpus::in_memory(files);
            let mut ignored = Vec::new();
            let register =
                read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
            grade_entities(&corpus, &register).expect("the fixture grades")
        };
        // The peer keeps the flow by value and the face does too: both listed, no finding.
        let mut files = fixture();
        bounded(
            &mut files,
            "\"wz-capi-demo::link::Face\", \"wz-core-demo::link::Peer\"",
        );
        let both = graded(files);
        assert_eq!(both.findings, Vec::<String>::new());
        assert_eq!(
            both.carried
                .iter()
                .map(|(_, key, why)| format!("{key}: {why}"))
                .collect::<Vec<_>>(),
            [
                "wz-capi-demo::link::Face: Face.flow names wz-core-demo::link::Flow",
                "wz-core-demo::link::Peer: Peer.flow names wz-core-demo::link::Flow",
            ]
        );
        // A carrier the list leaves out is a finding.
        let mut files = fixture();
        bounded(&mut files, "\"wz-core-demo::link::Peer\"");
        assert_eq!(
            graded(files).findings,
            [format!(
                "{CAPI_LINK}:1: carried: wz-capi-demo::link::Face carries \
                 wz-core-demo::link::Flow by value and is none of the types it is carried within \
                 (Face.flow names wz-core-demo::link::Flow): hold it in one of them and name it \
                 here by a borrow, or list it"
            )]
        );
        // A listed type that holds it by a borrow carries it no more (nor holds the link).
        let mut files = fixture();
        edit(&mut files, REGISTER, "\"wz-capi-demo::link::Face\", ", "");
        bounded(
            &mut files,
            "\"wz-capi-demo::link::Face\", \"wz-core-demo::link::Peer\"",
        );
        edit(
            &mut files,
            CAPI_LINK,
            "flow: wz_core_demo::link::Flow",
            "flow: &'static wz_core_demo::link::Flow",
        );
        assert_eq!(
            graded(files).findings,
            [
                "carried: wz-capi-demo::link::Face is listed within wz-core-demo::link::Flow and \
              carries it no more: take it off the list"
            ]
        );
        // A value the tree defines no more is named.
        let mut files = fixture();
        bounded(&mut files, "");
        edit(
            &mut files,
            REGISTER,
            "wz-core-demo::link::Flow\", \"within",
            "wz-core-demo::link::Gone\", \"within",
        );
        assert_eq!(
            graded(files).findings,
            ["carried: wz-core-demo::link::Gone names no type of the tree: take it off the list"]
        );
    }

    #[test]
    fn fact_owner_gate_refuses_a_tree_without_the_images_forms() {
        let mut files = fixture();
        files.remove(IMAGE_FORMS);
        let corpus = Corpus::in_memory(files);
        let mut ignored = Vec::new();
        let register =
            read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(&corpus, &register).expect("the fixture grades");
        assert_eq!(
            graded.findings,
            [format!(
                "no image forms at {IMAGE_FORMS}: `python3 scripts/lib/wz_config.py --write` writes them"
            )]
        );
    }

    #[test]
    fn fact_owner_gate_holds_the_fields_of_one_name_under_exclusive_cfgs_one_place() {
        let mut files = fixture();
        edit(
            &mut files,
            CAPI_LINK,
            "flow: wz_core_demo::link::Flow",
            "flow: u32",
        );
        edit(&mut files, REGISTER, "\"wz-capi-demo::link::Face\", ", "");
        append(
            &mut files,
            ENGINE,
            "pub struct Home {\n    #[cfg(feature = \"a\")]\n    peers: wz_core_demo::link::Peers,\n    \
             #[cfg(not(feature = \"a\"))]\n    peers: wz_core_demo::link::Peers,\n}\n",
        );
        edit(
            &mut files,
            REGISTER,
            "\"placement\": [],\n     \"lane\": \"ONE-link\"",
            "\"placement\": [\"wz-capi-demo::engine::Home.peers\"],\n     \"lane\": \"ONE-link\"",
        );
        let corpus = Corpus::in_memory(files);
        let mut ignored = Vec::new();
        let register =
            read_register(&corpus, Scope::Whole, &mut ignored).expect("the register reads");
        let graded = grade_entities(&corpus, &register).expect("the fixture grades");
        assert_eq!(graded.findings, Vec::<String>::new());
        let link = &graded.verdicts[0];
        assert_eq!(link.placements, ["wz-capi-demo::engine::Home.peers"]);
        assert_eq!(link.groups.len(), 1);
        let lines = said(&corpus);
        assert!(
            lines.contains(
                "placed at wz-capi-demo::engine::Home.peers (one place: \
                 wz-capi-demo::engine::Home.peers under exclusive cfgs);"
            ),
            "{}",
            lines
        );
        assert!(
            entity_list(&corpus).stdout.contains(
                "one\tlink\twz-capi-demo::engine::Home.peers\t\
                 wz-capi-demo::engine::Home.peers under exclusive cfgs"
            ),
            "{}",
            lines
        );
    }

    /// What the entity stage finds in this repository, as `--list entities` and the check print
    /// it, for a run that cannot start the binary: the census the register's entities and
    /// duplicates are written from.
    #[test]
    #[ignore = "reads this repository and prints every entity's holders: run it by name"]
    fn fact_owner_gate_prints_the_entities_and_judges_nothing() {
        let cx = Context::new(crate::gate::this_repository());
        let corpus = cx.corpus().expect("the repository reads");
        println!("{}", entity_list(corpus).stdout);
        println!("{}", said(corpus));
    }

    #[test]
    fn fact_owner_gate_names_a_module_by_its_file() {
        assert_eq!(file_module("wz-x", "crates/wz-x/src/lib.rs"), "wz-x");
        assert_eq!(file_module("wz-x", "crates/wz-x/src/a/mod.rs"), "wz-x::a");
        assert_eq!(file_module("wz-x", "crates/wz-x/src/a/b.rs"), "wz-x::a::b");
        assert!(within("wz-x::a::b", "wz-x::a"));
        assert!(!within("wz-x::ab", "wz-x::a"));
    }

    #[test]
    fn change_refuses_rows_kept_where_the_register_gives_no_fact() {
        let (fx, first) = change::repository();
        let lib = "mod places;\npub struct Door {\n    open: bool,\n    waiting: Vec<Call>,\n}\n";
        let second = fx.commit(&[("crates/wz-capi-demo/src/lib.rs", Some(lib))], &[]);
        let report = change::judged(GATE, &fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = change::untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: fact_owner_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].contains("crates/wz-capi-demo/src/lib.rs:4: ")
                && said[1].contains("Door.waiting keeps rows (Vec)"),
            "{said:?}"
        );
        // Red when the holder the parent has is laid on an edit that only moves its line.
        let third = fx.commit(
            &[(
                "crates/wz-capi-demo/src/lib.rs",
                Some(&format!("//! Doors.\n{lib}")),
            )],
            &[],
        );
        assert_eq!(change::judged(GATE, &fx, &third, &[&second]).code, 0);
    }

    #[test]
    fn change_clears_what_only_the_screen_of_the_owners_finds() {
        let (fx, first) = change::repository();
        let lib = "mod places;\n#[cfg(test)]\nmod tests;\ntype Seen = u8;\n";
        let second = fx.commit(
            &[
                ("crates/wz-capi-demo/src/lib.rs", Some(lib)),
                (
                    "crates/wz-capi-demo/src/tests.rs",
                    Some("struct Case {\n    rows: Vec<Call>,\n}\n"),
                ),
            ],
            &[],
        );
        // Red when a file is judged without what the rest of its crate says of it: that it is a
        // test's, or what its alias is.
        assert_eq!(change::judged(GATE, &fx, &second, &[&first]).code, 0);
        let third = fx.commit(
            &[(
                "crates/wz-capi-demo/src/door.rs",
                Some("pub struct Door {\n    last: [Seen; 2],\n}\n"),
            )],
            &[],
        );
        assert_eq!(change::judged(GATE, &fx, &third, &[&second]).code, 0);
        // Red when the rows a moved register no longer owns are not looked for once it is wrong.
        let moved = change::REGISTERED.replace(
            "\"paid\": []",
            "\"paid\": [\"wz-capi-demo::places::Places.rows\"]",
        );
        let fourth = fx.commit(
            &[(
                change::REGISTER,
                Some(&moved.replace("wz-capi-demo::places\"", "wz-capi-demo::gone\"")),
            )],
            &[],
        );
        let report = change::judged(GATE, &fx, &fourth, &[&third]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        assert!(
            report
                .stderr
                .contains("wz-capi-demo::places::Places.rows keeps rows"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn change_lists_what_each_form_of_the_tree_links() {
        let (fx, _) = change::repository();
        let lock = change::lock_file(&fx);
        let form = |feature: &str| {
            format!(
                "[[form]]\nname = \"demo\"\npackage = \"wz-capi-demo\"\nfeatures = [\"{feature}\"]\n"
            )
        };
        let before = fx.commit(
            &[
                ("Cargo.lock", Some(&lock)),
                (change::FORMS, Some(&form("std"))),
            ],
            &[],
        );
        // A register that owns the places no more: the screen finds their rows, so the whole
        // grade runs, its entity stage too, over the tree object the commit carries.
        let moved = change::REGISTERED.replace("wz-capi-demo::places\"", "wz-capi-demo::gone\"");
        let after = fx.commit(&[(change::REGISTER, Some(&moved))], &[]);
        let report = change::judged(GATE, &fx, &after, &[&before]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        // Red when the forms of a tree object are refused for want of a work tree.
        assert!(!report.stderr.contains("cannot judge"), "{}", report.stderr);
        assert!(
            report
                .stderr
                .contains("wz-capi-demo::places::Places.rows keeps rows"),
            "{}",
            report.stderr
        );
        // Red when what cargo lists of the tree's form is not read: a feature its package lacks.
        let broken = fx.commit(&[(change::FORMS, Some(&form("gone")))], &[]);
        let report = change::judged(GATE, &fx, &broken, &[&before]);
        assert!(
            report
                .stderr
                .contains("  - form demo: cargo tree cannot list what it links: "),
            "{}",
            report.stderr
        );
    }
}
