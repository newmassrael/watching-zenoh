// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ssot-type-twin`: kind 2 of the single-source census (`deploy/ssot_census.toml`,
//! section `type_twin`): one type defined in more than one crate.
//!
//! # The rule
//!
//! The types are those [`TypeGraph`] reads: every struct, enum and union of the module tree of
//! each crate under `crates/` outside a test build, at a path of its crate (one a function body
//! defines is no item). A file a generator writes (`ssot::generated`) is kind 5's, not this one's.
//! Two groups are items:
//!
//! 1. A NAME TWIN: types of one name in two or more crates, when the name is a compound of two
//!    words or more (`FaceUp`, `z_owned_closure_query_t`); for a one-word name, those of its types
//!    that share three members or more (a field by its name and written type, an enum's variant
//!    by its name) with one in another crate. A compound name
//!    names one concept, so two crates that define it hold one fact twice in whatever shape each
//!    gave it; that is why a twin with no member in common is still an item (two shapes of one
//!    fact are the worst case of the kind, not an exception to it). A one-word name (`Error`,
//!    `State`, `Entry`) is a word of the language, which crates use for unrelated things: it is an
//!    item only where the members say the facts are one.
//! 2. A SHAPE TWIN: types of different names in two or more crates whose members are the same
//!    set, three members or more: one record defined twice under two names.
//!
//! The key is `name:<Name>` or `shape:<A>=<B>[=...]`, the names sorted. The source the rule
//! names is the definition in the lowest layer of `deploy/crate_layers.toml`, what every other
//! crate can depend on, when one definition alone is there.
//!
//! # Why it is sound, and what it misses
//!
//! Each item is two definitions the compiler sees in one build of the workspace; nothing is
//! inferred from prose. A compound name is the strongest mechanical sign of one concept short of
//! reading the bodies, and every twin it reports either is one fact twice or is two concepts that
//! one name confuses, which is a defect of its own. It misses: a type a macro or a build script
//! writes, a type in a function body, a one-word name whose copies share fewer than three members,
//! two names of one concept whose shapes differ (kind 3 finds those it can see a translation
//! between), traits, and aliases (an alias names a type, it defines none).

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::argparse::Cli;
use wz_corpus::shapes::DefKind;
use wz_corpus::type_graph::Def;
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

pub struct TypeTwinGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TypeTwinGate;

struct TypeTwin;

/// A type the rule groups: its place, its key, its members and its size in the text.
pub(crate) type TypeRow = (Place, String, BTreeSet<String>, usize);

/// A type's members: each field as `name: type`, each variant of an enum by its name.
fn members(def: &Def, variants: &BTreeMap<(String, String), Vec<String>>) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = def
        .fields
        .iter()
        .filter(|field| !field.name.contains('.'))
        .map(|field| format!("{}: {}", field.name, ssot::render(&field.shape)))
        .collect();
    if def.kind == DefKind::Enum {
        if let Some(names) = variants.get(&(def.file.clone(), def.name.clone())) {
            out.extend(names.iter().map(|name| format!("variant {name}")));
        }
    }
    out
}

/// The types of the module trees of every crate, those in a generated file included, and those
/// of the generator's outputs outside them.
pub(crate) fn crate_types(read: &ssot::Crates) -> Result<Vec<TypeRow>, String> {
    let mut variants: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
    for file in &read.files {
        for variant in file.shapes.variants.iter().filter(|v| !v.in_fn) {
            variants
                .entry((file.path.clone(), variant.item.clone()))
                .or_default()
                .push(variant.name.clone());
        }
    }
    read.graph
        .defs
        .iter()
        .filter(|def| {
            !def.of_impl && matches!(def.kind, DefKind::Struct | DefKind::Enum | DefKind::Union)
        })
        .map(|def| {
            let place = Place {
                path: def.file.clone(),
                line: def.line,
                name: def.name.clone(),
            };
            Ok((
                place,
                def.key(),
                members(def, &variants),
                read.bytes_of(def),
            ))
        })
        .chain(read.outside.iter().flat_map(|file| outside_types(file)))
        .collect()
}

/// The types of a generated file no module tree reaches, each keyed by its crate and name.
fn outside_types(file: &ssot::FileRead) -> Vec<Result<TypeRow, String>> {
    let shapes = file.shapes;
    shapes
        .defs
        .iter()
        .filter(|d| !d.in_fn && matches!(d.kind, DefKind::Struct | DefKind::Enum | DefKind::Union))
        .map(|def| {
            let mut members: BTreeSet<String> = shapes
                .sites
                .iter()
                .filter(|s| s.item == def.name && s.inline == def.inline)
                .map(|s| format!("{}: {}", s.field, ssot::render(&s.shape)))
                .collect();
            members.extend(
                shapes
                    .variants
                    .iter()
                    .filter(|v| v.item == def.name && v.inline == def.inline)
                    .map(|v| format!("variant {}", v.name)),
            );
            let place = Place {
                path: file.path.clone(),
                line: file.file.line_of(def.at).map_err(|e| e.to_string())?,
                name: def.name.clone(),
            };
            Ok((
                place,
                format!("{}::{}", file.krate, def.name),
                members,
                def.end.saturating_sub(def.at),
            ))
        })
        .collect()
}

/// How many members two types of one one-word name share to be one type.
const ONE_WORD_SHARED: usize = 3;

/// The items of a read graph: `defs` are the types to group, `members` theirs, and `bytes`
/// each type's size in the text.
pub(crate) fn twins(defs: &[TypeRow]) -> Vec<Item> {
    let mut items = Vec::new();
    let crate_of = |place: &Place| place.path.split('/').nth(1).unwrap_or("").to_string();
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, (place, _, _, _)) in defs.iter().enumerate() {
        by_name.entry(place.name.as_str()).or_default().push(index);
    }
    let mut named: BTreeSet<usize> = BTreeSet::new();
    for (name, group) in &by_name {
        let crates: BTreeSet<String> = group.iter().map(|&i| crate_of(&defs[i].0)).collect();
        if crates.len() < 2 {
            continue;
        }
        let compound = ssot::words(name).len() >= 2;
        let pairs: Vec<(usize, usize, usize)> = group
            .iter()
            .enumerate()
            .flat_map(|(n, &a)| group[n + 1..].iter().map(move |&b| (a, b)))
            .filter(|(a, b)| crate_of(&defs[*a].0) != crate_of(&defs[*b].0))
            .map(|(a, b)| (a, b, defs[a].2.intersection(&defs[b].2).count()))
            .collect();
        let shared = pairs.iter().map(|(_, _, n)| *n).max().unwrap_or(0);
        // A one-word name (`State`, `Config`) is one fact only where the types say so: those
        // of its places that share members with one in another crate.
        let group: Vec<usize> = if compound {
            group.clone()
        } else {
            pairs
                .iter()
                .filter(|(_, _, n)| *n >= ONE_WORD_SHARED)
                .flat_map(|(a, b, _)| [*a, *b])
                .collect::<BTreeSet<usize>>()
                .into_iter()
                .collect()
        };
        if group.is_empty() {
            continue;
        }
        let crates: BTreeSet<String> = group.iter().map(|&i| crate_of(&defs[i].0)).collect();
        named.extend(group.iter().copied());
        let group = &group;
        let why = if compound {
            format!(
                "one compound name in {} crates, {shared} member(s) in common",
                crates.len()
            )
        } else {
            format!(
                "one name in {} crates, {shared} members in common",
                crates.len()
            )
        };
        items.push(item(format!("name:{name}"), group, defs, why));
    }
    let mut by_shape: BTreeMap<&BTreeSet<String>, Vec<usize>> = BTreeMap::new();
    for (index, (_, _, members, _)) in defs.iter().enumerate() {
        if members.len() >= 3 && !named.contains(&index) {
            by_shape.entry(members).or_default().push(index);
        }
    }
    for (members, group) in by_shape {
        let names: BTreeSet<&str> = group.iter().map(|&i| defs[i].0.name.as_str()).collect();
        let crates: BTreeSet<String> = group.iter().map(|&i| crate_of(&defs[i].0)).collect();
        if names.len() < 2 || crates.len() < 2 {
            continue;
        }
        let key = format!("shape:{}", names.into_iter().collect::<Vec<_>>().join("="));
        let why = format!(
            "{} members, the same set, in {} crates",
            members.len(),
            crates.len()
        );
        items.push(item(key, &group, defs, why));
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}

fn item(key: String, group: &[usize], defs: &[TypeRow], why: String) -> Item {
    let mut item = Item::new(key, group.iter().map(|&i| defs[i].0.clone()).collect(), why);
    let sizes: BTreeMap<&str, usize> = group
        .iter()
        .map(|&i| (defs[i].1.as_str(), defs[i].3))
        .collect();
    item.bytes = sizes.values().sum::<usize>() - sizes.values().max().copied().unwrap_or(0);
    item
}

impl Kind for TypeTwin {
    fn label(&self) -> &'static str {
        "ssot-type-twin"
    }

    fn section(&self) -> &'static str {
        "type_twin"
    }

    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String> {
        let read = ssot::Crates::read(corpus, false)?;
        let hand: Vec<TypeRow> = crate_types(&read)?
            .into_iter()
            .filter(|row| !read.generated(&row.0.path))
            .collect();
        let mut items = twins(&hand);
        for item in &mut items {
            item.source = ssot::lowest_layer(corpus, &item.places);
        }
        Ok(items)
    }

    fn selftest_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let def = |path: &str, name: &str, members: &[&str]| {
            (
                Place {
                    path: path.to_string(),
                    line: 1,
                    name: name.to_string(),
                },
                format!("{path}::{name}"),
                members
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<BTreeSet<String>>(),
                10,
            )
        };
        let cases: Vec<(&str, Vec<_>, Vec<&str>)> = vec![
            (
                "a compound name in two crates is a twin, whatever its members",
                vec![
                    def("crates/a/src/x.rs", "FaceUp", &["up: bool"]),
                    def("crates/b/src/y.rs", "FaceUp", &["replay: Replay"]),
                ],
                vec!["name:FaceUp"],
            ),
            (
                "a one-word name with fewer than three members in common is none",
                vec![
                    def(
                        "crates/a/src/x.rs",
                        "State",
                        &["variant Idle", "variant Done", "a: u8"],
                    ),
                    def(
                        "crates/b/src/y.rs",
                        "State",
                        &["variant Idle", "variant Done", "c: u8"],
                    ),
                ],
                vec![],
            ),
            (
                "a one-word name with three members in common is a twin of those places alone",
                vec![
                    def(
                        "crates/a/src/x.rs",
                        "Priority",
                        &["variant Data", "variant Control", "variant Block"],
                    ),
                    def(
                        "crates/b/src/y.rs",
                        "Priority",
                        &["variant Data", "variant Control", "variant Block"],
                    ),
                    def("crates/c/src/z.rs", "Priority", &["variant Data"]),
                ],
                vec!["name:Priority"],
            ),
            (
                "a compound name twice in one crate is none",
                vec![
                    def("crates/a/src/x.rs", "FaceUp", &[]),
                    def("crates/a/src/y.rs", "FaceUp", &[]),
                ],
                vec![],
            ),
            (
                "two names with one set of three members in two crates are a shape twin",
                vec![
                    def("crates/a/src/x.rs", "Held", &["a: u8", "b: u16", "c: Row"]),
                    def("crates/b/src/y.rs", "Kept", &["a: u8", "b: u16", "c: Row"]),
                ],
                vec!["shape:Held=Kept"],
            ),
            (
                "a set of two members is too small to be one record",
                vec![
                    def("crates/a/src/x.rs", "Held", &["a: u8", "b: u16"]),
                    def("crates/b/src/y.rs", "Kept", &["a: u8", "b: u16"]),
                ],
                vec![],
            ),
        ];
        for (what, defs, want) in &cases {
            let got: Vec<String> = twins(defs).into_iter().map(|item| item.key).collect();
            if got != *want {
                failures.push(format!("{what}: found {got:?}, want {want:?}"));
            }
        }
        let bytes = twins(&cases[0].1);
        if bytes.first().map(|item| item.bytes) != Some(10) {
            failures.push("the bytes of a twin are not its copies past the largest".to_string());
        }
        let places = twins(&cases[2].1);
        if places.first().map(|item| item.places.len()) != Some(2) {
            failures.push("a one-word twin holds a place that shares nothing".to_string());
        }
        failures
    }

    fn selftest_cases(&self) -> usize {
        8
    }
}

impl Gate for TypeTwinGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ssot_type_twin_gate")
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
        Some(ssot::counts(&TypeTwin, tree))
    }

    fn cli(&self) -> Cli {
        ssot::CLI
    }

    fn check(&self, cx: &Context) -> Report {
        ssot::main(self, &TypeTwin, cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        ssot::main(self, &TypeTwin, cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        ssot::main(self, &TypeTwin, cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::{TypeTwin, TypeTwinGate};
    use crate::ssot::Kind;

    #[test]
    fn ssot_type_twin_selftest_holds() {
        assert_eq!(TypeTwin.selftest_failures(), Vec::<String>::new());
    }

    /// Prints the census section and the red items of this repository: run it by name to write
    /// the table.
    #[test]
    #[ignore = "prints the census of this repository: run it by name"]
    fn ssot_type_twin_prints_its_census_and_judges_nothing() {
        crate::ssot::print_census(&TypeTwinGate, &TypeTwin);
    }
}
