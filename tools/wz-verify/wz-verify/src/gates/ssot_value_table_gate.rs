// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ssot-value-table`: kind 4 of the single-source census (`deploy/ssot_census.toml`, section
//! `value_table`): one constant, or one table of them, defined in more than one place.
//!
//! # The rule
//!
//! Over the module trees [`TypeGraph`] reads (outside a test build, files a generator writes
//! left to kind 5), three groups are items:
//!
//! 1. A CONSTANT TWIN (`const:<NAME>=<value>`): `const` or `static` items of one name, a name of
//!    two words or more, holding one literal value (an integer other than 0 and 1, or a string),
//!    in two files or more. An associated constant of a trait's `impl` is the trait's slot, not a
//!    fact of its own, and is not read.
//! 2. A TABLE MIRROR (`table:<list>`): an enum whose variants are all units with integer values
//!    (stated, or counted on from the one before, as rustc counts them), three variants or more,
//!    and another enum of that shape, or the integer constants of one module (one file, inline
//!    module and `impl`), in another file, that state at least three of its entries and at least
//!    four in five of them: the same names (a constant whose name's words end with the
//!    variant's) with the same values. One list of codes written twice. The lists joined so,
//!    through any chain of pairs, are one item, keyed by the least of their keys (an enum's
//!    `<crate>::<module>::<Name>`, a module's constants' `<file>#<their common prefix>`).
//! 3. A LIST TWIN (`list:<NAMES>`): `const` or `static` items in two files or more whose values
//!    are the same list of three elements or more, written as literals.
//!
//! The source the rule names is the place in the lowest layer of `deploy/crate_layers.toml`
//! where one place alone is there.
//!
//! # Why it is sound, and what it misses
//!
//! Every value compared is a literal the grammar reads, never a guess at an expression; two
//! places that state one name and one value, or one list of names and values, state one fact. A
//! one-word name (`MAX`, `TURNS`) and the values 0 and 1 say too little to call two
//! constants one fact, and are left out. It misses: a value written as an expression of other
//! constants, a table whose names differ in both places, a table split across modules, a value
//! a C header or a document states (no Rust item), a pair of copies in one file (a `cfg` that
//! chooses between them), and every constant a function body declares under another name.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use wz_corpus::argparse::Cli;
use wz_corpus::shapes::{Container, Value};
use wz_corpus::Corpus;

use crate::counts::Parts;
use crate::gate::{Context, Gate, Origin, Reads, Report, Tallies};
use crate::ssot::{self, Item, Kind, Place};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates",
        "deploy/crate_layers.toml",
        "deploy/size-steps/register",
        "deploy/ssot_census.toml",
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

pub struct ValueTableGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ValueTableGate;

struct ValueTable;

/// A constant the rule weighs.
#[derive(Clone, Debug)]
pub(crate) struct Datum {
    pub place: Place,
    /// The module it is in: its file, inline modules and `impl`, which groups a module's codes.
    pub scope: String,
    pub value: Value,
    pub bytes: usize,
    pub generated: bool,
}

/// An enum of unit variants with integer values.
#[derive(Clone, Debug)]
pub(crate) struct Codes {
    pub place: Place,
    pub key: String,
    /// Each variant's words joined by `_`, with its value.
    pub entries: BTreeMap<String, i128>,
    pub bytes: usize,
    pub generated: bool,
}

/// What a constant's value says enough to be one fact with another of the same name.
fn telling(value: &Value) -> bool {
    match value {
        Value::Int(n) => *n != 0 && *n != 1,
        Value::Str(text) => !text.is_empty(),
        _ => false,
    }
}

fn shown(value: &Value) -> String {
    match value {
        Value::Int(n) => n.to_string(),
        Value::Str(text) => format!("{text:?}"),
        other => format!("{other:?}"),
    }
}

/// The groups of the three rules over `data` and `codes`; `keep` chooses the groups by the
/// generated places among theirs (kind 4 keeps those with none, kind 5 those with some).
pub(crate) fn groups(data: &[Datum], codes: &[Codes], keep: &dyn Fn(&[bool]) -> bool) -> Vec<Item> {
    let mut items = Vec::new();
    // 1. Constant twins.
    let mut by_fact: BTreeMap<(String, Value), Vec<&Datum>> = BTreeMap::new();
    for datum in data {
        if ssot::words(&datum.place.name).len() >= 2 && telling(&datum.value) {
            by_fact
                .entry((datum.place.name.clone(), datum.value.clone()))
                .or_default()
                .push(datum);
        }
    }
    for ((name, value), group) in by_fact {
        let files: BTreeSet<&str> = group.iter().map(|d| d.place.path.as_str()).collect();
        let flags: Vec<bool> = group.iter().map(|d| d.generated).collect();
        if files.len() < 2 || !keep(&flags) {
            continue;
        }
        let mut item = Item::new(
            format!("const:{name}={}", shown(&value)),
            group.iter().map(|d| d.place.clone()).collect(),
            format!("one name and one value in {} files", files.len()),
        );
        item.bytes = copies(group.iter().map(|d| d.bytes));
        items.push(item);
    }
    // 2. Table mirrors: enums, and the constants of a module, that state one list of codes; each
    // set of lists joined by agreement is one item, so a list stated n times is one item of n
    // places and not n * (n - 1) / 2 pairs.
    // Every constant by its value and each end of its name a variant could be, the whole name left
    // out: the constants of a module name what they count before the code.
    let mut ends: HashMap<(String, i128), Vec<&Datum>> = HashMap::new();
    for datum in data {
        if let Value::Int(value) = datum.value {
            let words = ssot::words(&datum.place.name);
            for from in 1..words.len() {
                let end = (words[from..].join("_"), value);
                ends.entry(end).or_default().push(datum);
            }
        }
    }
    // Every enum by each code it states.
    let mut stating: HashMap<(&str, i128), Vec<usize>> = HashMap::new();
    for (index, table) in codes.iter().enumerate() {
        if table.entries.len() < 3 {
            continue;
        }
        for (name, value) in &table.entries {
            let of = stating.entry((name.as_str(), *value)).or_default();
            of.push(index);
        }
    }
    // Each list: its key, its place, its bytes, whether it is generated; enums first, by index.
    let mut lists: Vec<(String, Place, usize, bool)> = codes
        .iter()
        .map(|table| {
            (
                table.key.clone(),
                table.place.clone(),
                table.bytes,
                table.generated,
            )
        })
        .collect();
    let mut edges: Vec<(usize, usize, usize)> = Vec::new();
    let mut const_lists: BTreeMap<String, usize> = BTreeMap::new();
    for (index, table) in codes.iter().enumerate() {
        if table.entries.len() < 3 {
            continue;
        }
        let mut agreeing: BTreeMap<usize, usize> = BTreeMap::new();
        let mut scopes: BTreeMap<&str, Vec<&Datum>> = BTreeMap::new();
        for (name, value) in &table.entries {
            for &other in &stating[&(name.as_str(), *value)] {
                if other > index && codes[other].place.path != table.place.path {
                    *agreeing.entry(other).or_default() += 1;
                }
            }
            // The first constant of each scope that names the variant.
            let mut named: BTreeMap<&str, &Datum> = BTreeMap::new();
            for datum in ends.get(&(name.clone(), *value)).into_iter().flatten() {
                if datum.place.path != table.place.path {
                    named.entry(&datum.scope).or_insert(datum);
                }
            }
            for (scope, datum) in named {
                scopes.entry(scope).or_default().push(datum);
            }
        }
        for (other, agree) in agreeing {
            let smaller = table.entries.len().min(codes[other].entries.len());
            if agree >= 3 && agree * 5 >= smaller * 4 {
                edges.push((index, other, agree));
            }
        }
        for (scope, matched) in scopes {
            if matched.len() >= 3 && matched.len() * 5 >= table.entries.len() * 4 {
                let prefix = common_prefix(matched.iter().map(|d| d.place.name.as_str()));
                let key = format!("{}#{prefix}", scope_path(scope));
                let node = *const_lists.entry(key.clone()).or_insert_with(|| {
                    lists.push((
                        key,
                        matched[0].place.clone(),
                        matched.iter().map(|d| d.bytes).sum(),
                        matched.iter().any(|d| d.generated),
                    ));
                    lists.len() - 1
                });
                edges.push((index, node, matched.len()));
            }
        }
    }
    let mut parent: Vec<usize> = (0..lists.len()).collect();
    fn root(parent: &mut [usize], mut at: usize) -> usize {
        while parent[at] != at {
            parent[at] = parent[parent[at]];
            at = parent[at];
        }
        at
    }
    for (a, b, _) in &edges {
        let (ra, rb) = (root(&mut parent, *a), root(&mut parent, *b));
        parent[ra.max(rb)] = ra.min(rb);
    }
    let mut components: BTreeMap<usize, (BTreeSet<usize>, usize)> = BTreeMap::new();
    for (a, b, agree) in &edges {
        let entry = components
            .entry(root(&mut parent, *a))
            .or_insert((BTreeSet::new(), usize::MAX));
        entry.0.extend([*a, *b]);
        entry.1 = entry.1.min(*agree);
    }
    for (members, agree) in components.values() {
        let flags: Vec<bool> = members.iter().map(|&m| lists[m].3).collect();
        if !keep(&flags) {
            continue;
        }
        let key = members
            .iter()
            .map(|&m| lists[m].0.as_str())
            .min()
            .unwrap_or_default();
        let mut item = Item::new(
            format!("table:{key}"),
            members.iter().map(|&m| lists[m].1.clone()).collect(),
            format!(
                "one list of codes, {agree} or more of one name and value, in {} places",
                members.len()
            ),
        );
        item.bytes = copies(members.iter().map(|&m| lists[m].2));
        items.push(item);
    }
    // 3. List twins.
    let mut lists: BTreeMap<&Value, Vec<&Datum>> = BTreeMap::new();
    for datum in data {
        if let Value::List(elements) = &datum.value {
            if elements.len() >= 3 && elements.iter().all(|e| !matches!(e, Value::Expr(_))) {
                lists.entry(&datum.value).or_default().push(datum);
            }
        }
    }
    for (_, group) in lists {
        let files: BTreeSet<&str> = group.iter().map(|d| d.place.path.as_str()).collect();
        let flags: Vec<bool> = group.iter().map(|d| d.generated).collect();
        if files.len() < 2 || !keep(&flags) {
            continue;
        }
        let names: BTreeSet<&str> = group.iter().map(|d| d.place.name.as_str()).collect();
        let mut item = Item::new(
            format!("list:{}", names.into_iter().collect::<Vec<_>>().join("=")),
            group.iter().map(|d| d.place.clone()).collect(),
            format!("one list of literals in {} files", files.len()),
        );
        item.bytes = copies(group.iter().map(|d| d.bytes));
        items.push(item);
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items.dedup_by(|a, b| a.key == b.key);
    items
}

/// The bytes of copies past the largest.
fn copies(sizes: impl IntoIterator<Item = usize>) -> usize {
    let sizes: Vec<usize> = sizes.into_iter().collect();
    sizes.iter().sum::<usize>() - sizes.iter().max().copied().unwrap_or(0)
}

/// The words every name of `names` starts with, joined by `_`.
fn common_prefix<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let mut prefix: Option<Vec<String>> = None;
    for name in names {
        let words = ssot::words(name);
        prefix = Some(match prefix {
            None => words,
            Some(p) => p
                .into_iter()
                .zip(words)
                .take_while(|(a, b)| a == b)
                .map(|(a, _)| a)
                .collect(),
        });
    }
    prefix.unwrap_or_default().join("_")
}

/// A scope's file and modules, without its `impl`.
fn scope_path(scope: &str) -> &str {
    scope.split('@').next().unwrap_or(scope)
}

/// The scope of an item: its file, its inline modules and the `impl` it is in.
pub(crate) fn scope(path: &str, inline: &[String], container: &Container) -> String {
    let mut out = path.to_string();
    for module in inline {
        out.push_str("::");
        out.push_str(module);
    }
    if let Container::Impl { self_ty, .. } = container {
        out.push('@');
        out.push_str(&ssot::render(self_ty));
    }
    out
}

/// The data and the code tables of the files read: every constant and static, but a trait
/// slot's, and every enum of unit variants with integer values.
pub(crate) fn read_values(read: &[ValueFile]) -> Result<(Vec<Datum>, Vec<Codes>), String> {
    let mut data = Vec::new();
    let mut codes = Vec::new();
    for (path, file, shapes, generated, prefix) in read {
        for constant in shapes.constants.iter().filter(|c| !c.in_fn) {
            let slot = matches!(
                &constant.container,
                Container::Impl {
                    implements: Some(_),
                    ..
                } | Container::Trait(_)
            );
            if slot {
                continue;
            }
            data.push(Datum {
                place: Place {
                    path: path.to_string(),
                    line: file.line_of(constant.at).map_err(|e| e.to_string())?,
                    name: constant.name.clone(),
                },
                scope: scope(path, &constant.inline, &constant.container),
                value: constant.value.clone(),
                bytes: constant.end.saturating_sub(constant.at),
                generated: *generated,
            });
        }
        let mut enums: BTreeMap<(Vec<String>, String), Vec<&wz_corpus::shapes::Variant>> =
            BTreeMap::new();
        for variant in shapes.variants.iter().filter(|v| !v.in_fn) {
            enums
                .entry((variant.inline.clone(), variant.item.clone()))
                .or_default()
                .push(variant);
        }
        for ((inline, name), variants) in enums {
            let mut entries = BTreeMap::new();
            let mut next: Option<i128> = Some(0);
            for variant in &variants {
                let value = match &variant.discriminant {
                    Some(Value::Int(n)) => Some(*n),
                    Some(_) => None,
                    None => next,
                };
                let Some(value) = value.filter(|_| variant.fields == 0) else {
                    entries.clear();
                    break;
                };
                entries.insert(ssot::words(&variant.name).join("_"), value);
                next = value.checked_add(1);
            }
            if entries.len() < 3 {
                continue;
            }
            let first = variants[0];
            let mut key = prefix.clone();
            for module in &inline {
                key.push_str("::");
                key.push_str(module);
            }
            key.push_str("::");
            key.push_str(&name);
            codes.push(Codes {
                place: Place {
                    path: path.to_string(),
                    line: file.line_of(first.at).map_err(|e| e.to_string())?,
                    name: name.clone(),
                },
                key,
                entries,
                bytes: variants
                    .last()
                    .map_or(0, |v| v.end)
                    .saturating_sub(first.at),
                generated: *generated,
            });
        }
    }
    Ok((data, codes))
}

impl Kind for ValueTable {
    fn label(&self) -> &'static str {
        "ssot-value-table"
    }

    fn section(&self) -> &'static str {
        "value_table"
    }

    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String> {
        let read = ssot::Crates::read(corpus, false)?;
        let hand: Vec<ValueFile> = value_files(&read)
            .into_iter()
            .filter(|file| !file.3)
            .collect();
        let (data, codes) = read_values(&hand)?;
        let mut items = groups(&data, &codes, &|_| true);
        for item in &mut items {
            item.source = ssot::lowest_layer(corpus, &item.places);
        }
        Ok(items)
    }

    fn selftest_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let datum = |path: &str, name: &str, value: Value| Datum {
            place: Place {
                path: path.to_string(),
                line: 1,
                name: name.to_string(),
            },
            scope: path.to_string(),
            value,
            bytes: 10,
            generated: false,
        };
        let codes = |path: &str, name: &str, entries: &[(&str, i128)]| Codes {
            place: Place {
                path: path.to_string(),
                line: 1,
                name: name.to_string(),
            },
            key: format!("{path}::{name}"),
            entries: entries.iter().map(|(n, v)| (n.to_string(), *v)).collect(),
            bytes: 30,
            generated: false,
        };
        let kinds = [("PUT", 0), ("DELETE", 1), ("QUERY", 2)];
        type Case = (&'static str, Vec<Datum>, Vec<Codes>, Vec<&'static str>);
        let cases: Vec<Case> = vec![
            (
                "one name and value in two files is a twin",
                vec![
                    datum("crates/a/src/x.rs", "Z_ID_SIZE", Value::Int(16)),
                    datum("crates/b/src/y.rs", "Z_ID_SIZE", Value::Int(16)),
                ],
                vec![],
                vec!["const:Z_ID_SIZE=16"],
            ),
            (
                "two values of one name are none",
                vec![
                    datum("crates/a/src/x.rs", "Z_ID_SIZE", Value::Int(16)),
                    datum("crates/b/src/y.rs", "Z_ID_SIZE", Value::Int(8)),
                ],
                vec![],
                vec![],
            ),
            (
                "a one-word name is none",
                vec![
                    datum("crates/a/src/x.rs", "MAX", Value::Int(16)),
                    datum("crates/b/src/y.rs", "MAX", Value::Int(16)),
                ],
                vec![],
                vec![],
            ),
            (
                "the value 1 says too little",
                vec![
                    datum("crates/a/src/x.rs", "KIND_DELETE", Value::Int(1)),
                    datum("crates/b/src/y.rs", "KIND_DELETE", Value::Int(1)),
                ],
                vec![],
                vec![],
            ),
            (
                "two copies in one file are a cfg's choice, none",
                vec![
                    datum("crates/a/src/x.rs", "Z_ID_SIZE", Value::Int(16)),
                    datum("crates/a/src/x.rs", "Z_ID_SIZE", Value::Int(16)),
                ],
                vec![],
                vec![],
            ),
            (
                "an enum and another file's constants with its codes mirror it",
                vec![
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_PUT", Value::Int(0)),
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_DELETE", Value::Int(1)),
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_QUERY", Value::Int(2)),
                ],
                vec![codes("crates/a/src/x.rs", "Kind", &kinds)],
                vec!["table:crates/a/src/x.rs::Kind"],
            ),
            (
                "constants of other values are no mirror",
                vec![
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_PUT", Value::Int(1)),
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_DELETE", Value::Int(2)),
                    datum("crates/b/src/y.rs", "Z_SAMPLE_KIND_QUERY", Value::Int(3)),
                ],
                vec![codes("crates/a/src/x.rs", "Kind", &kinds)],
                vec![],
            ),
            (
                "two enums of one list of codes mirror",
                vec![],
                vec![
                    codes("crates/a/src/x.rs", "Kind", &kinds),
                    codes("crates/b/src/y.rs", "SampleKind", &kinds),
                ],
                vec!["table:crates/a/src/x.rs::Kind"],
            ),
            (
                "one list of literals in two files is a twin",
                vec![
                    datum(
                        "crates/a/src/x.rs",
                        "NAMES",
                        Value::List(vec![
                            Value::Str("a".into()),
                            Value::Str("b".into()),
                            Value::Str("c".into()),
                        ]),
                    ),
                    datum(
                        "crates/b/src/y.rs",
                        "LABELS",
                        Value::List(vec![
                            Value::Str("a".into()),
                            Value::Str("b".into()),
                            Value::Str("c".into()),
                        ]),
                    ),
                ],
                vec![],
                vec!["list:LABELS=NAMES"],
            ),
        ];
        for (what, data, codes, want) in &cases {
            let got: Vec<String> = groups(data, codes, &|_| true)
                .into_iter()
                .map(|i| i.key)
                .collect();
            if got != *want {
                failures.push(format!("{what}: found {got:?}, want {want:?}"));
            }
        }
        let generated = groups(
            &[
                Datum {
                    generated: true,
                    ..cases[0].1[0].clone()
                },
                cases[0].1[1].clone(),
            ],
            &[],
            &|flags| flags.iter().all(|g| !g),
        );
        if !generated.is_empty() {
            failures.push("a group the caller refuses is still an item".to_string());
        }
        let chain = groups(
            &[],
            &[
                codes("crates/a/src/x.rs", "Kind", &kinds),
                codes("crates/b/src/y.rs", "SampleKind", &kinds),
                codes("crates/c/src/z.rs", "Mode", &kinds),
            ],
            &|_| true,
        );
        if chain.len() != 1 || chain[0].places.len() != 3 {
            failures.push(format!(
                "one list stated three times is not one item of three places: {chain:?}"
            ));
        }
        failures
    }

    fn selftest_cases(&self) -> usize {
        11
    }
}

/// A file as [`read_values`] reads it: its path, the file, what it holds, whether a generator
/// wrote it, and the key of its module.
pub(crate) type ValueFile<'r> = (
    &'r str,
    &'r wz_corpus::SourceFile,
    &'r wz_corpus::Shapes,
    bool,
    String,
);

/// Every file read, as [`read_values`] takes them.
pub(crate) fn value_files<'r>(read: &'r ssot::Crates) -> Vec<ValueFile<'r>> {
    read.every_file()
        .map(|f| {
            (
                f.path.as_str(),
                f.file,
                f.shapes,
                f.generated,
                module_key(&f.krate, &f.module),
            )
        })
        .collect()
}

/// The key of a module: its crate's directory and its module path.
pub(crate) fn module_key(krate: &str, module: &[String]) -> String {
    let mut key = krate.to_string();
    for part in module {
        key.push_str("::");
        key.push_str(part);
    }
    key
}

impl Gate for ValueTableGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ssot_value_table_gate")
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

    fn check_args(&self) -> &'static [&'static str] {
        &["--no-new"]
    }

    fn count_reads(&self) -> Option<Reads> {
        Some(ssot::COUNT_READS)
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(ssot::counts(&ValueTable, tree))
    }

    fn cli(&self) -> Cli {
        ssot::CLI
    }

    fn check(&self, cx: &Context) -> Report {
        ssot::main(self, &ValueTable, cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        ssot::main(self, &ValueTable, cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        ssot::main(self, &ValueTable, cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::{ValueTable, ValueTableGate};
    use crate::ssot::Kind;

    #[test]
    fn ssot_value_table_selftest_holds() {
        assert_eq!(ValueTable.selftest_failures(), Vec::<String>::new());
    }

    /// Prints the census section and the red items of this repository: run it by name to write
    /// the table.
    #[test]
    #[ignore = "prints the census of this repository: run it by name"]
    fn ssot_value_table_prints_its_census_and_judges_nothing() {
        crate::ssot::print_census(&ValueTableGate, &ValueTable);
    }
}
