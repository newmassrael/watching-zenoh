// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ssot-second-form`: kind 3 of the single-source census (`deploy/ssot_census.toml`, section
//! `second_form`): a value carried in a second form, a struct whose fields are copied from
//! another struct's by a function that builds the one from the other.
//!
//! # The rule
//!
//! Over the structs with named fields [`TypeGraph`] reads (outside a test build, at a path of
//! their crate, not in a file a generator writes) and every function of the same module trees:
//! a function READS a struct when a parameter's type names it (behind references, pointers and
//! generic arguments) or it is a method of the struct's `impl` that takes `self`; it BUILDS a
//! struct when its return type names it, or a struct expression of its body does (`B { .. }`,
//! `Self { .. }` in B's `impl`). Each name is resolved in the function's module as rustc resolves
//! a path ([`TypeGraph::resolve_at`]). Two structs A and B are an item when some function reads
//! A and builds B, and B has three fields or more of A's names, at least half of its own fields,
//! fewer than half of them borrowed (a reference in the field's type) where A owns them: B is A's
//! value again, in another form, and the function is the copy. A B that borrows what it shares
//! is a view of A (`PeerTablesMut`, `McastFaceParts<'a>`) and states nothing twice. Two names in common
//! (`key` and `len`, a cursor's `buf` and `pos`) are what a view, an iterator or a builder of
//! A holds to walk it, not a copy of its value.
//!
//! The key is `form:<A>~<B>`, the two types by their paths (`<crate>::<module>::<Name>`), sorted:
//! a translation each way is one item. The source the rule names is the struct only read (the
//! original), where the translation goes one way; else the one in the lowest layer.
//!
//! # Why it is sound, and what it misses
//!
//! Both halves are the compiler's facts: a signature or a struct expression that names both
//! types, and fields of the same names. A struct that merely holds the other (`B { a: A }`) shares
//! no field name with it and is no item. It misses: a translation through a generic parameter
//! (`fn of<T>(options: &T) -> B`, where no signature names A), one whose copy is spread over
//! several functions none of which names both, fields renamed in the copy, a copy of two
//! fields, and a second form that is no struct (a tuple, a set of locals).

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::argparse::Cli;
use wz_corpus::shapes::{Container, DefKind, Shape};
use wz_corpus::type_graph::TypeGraph;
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

pub struct SecondFormGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SecondFormGate;

struct SecondForm;

/// A struct the rule weighs: its place, its fields' names, those of them that borrow (a
/// reference anywhere in the field's type), its size in the text.
#[derive(Clone)]
struct Record {
    place: Place,
    key: String,
    fields: BTreeSet<String>,
    borrowed: BTreeSet<String>,
    bytes: usize,
}

/// Whether `shape` holds a reference anywhere in it.
fn borrows(shape: &Shape) -> bool {
    match shape {
        Shape::Ref { .. } => true,
        Shape::Path(segments) => segments.iter().any(|s| s.args.iter().any(borrows)),
        Shape::Array(elem) | Shape::Slice(elem) | Shape::Ptr(elem) => borrows(elem),
        Shape::Tuple(elems) => elems.iter().any(borrows),
        Shape::FnPtr | Shape::Opaque => false,
    }
}

/// A translation: what a function reads and builds, by record index, and its name.
struct Translation {
    reads: BTreeSet<usize>,
    builds: BTreeSet<usize>,
    name: String,
}

/// Whether B (`b`) carries A's (`a`) fields: three or more of A's names, half of B's own at least,
/// and fewer than half of them borrowed where A owns them.
fn carries(a: &Record, b: &Record) -> usize {
    let shared = a.fields.intersection(&b.fields).count();
    // A struct that borrows most of what it shares with A is a view of A, its fields pointing at
    // A's: the value is still stated once.
    let lent = a
        .fields
        .intersection(&b.borrowed)
        .filter(|name| !a.borrowed.contains(*name))
        .count();
    if shared >= 3 && shared * 2 >= b.fields.len() && lent * 2 < shared {
        shared
    } else {
        0
    }
}

fn forms(records: &[Record], translations: &[Translation]) -> Vec<Item> {
    // What the functions between two records say of them, by (lower index, higher index).
    #[derive(Default)]
    struct Pair {
        // the record each function read
        originals: BTreeSet<usize>,
        shared: usize,
        names: BTreeSet<String>,
    }
    let mut pairs: BTreeMap<(usize, usize), Pair> = BTreeMap::new();
    for translation in translations {
        for &a in &translation.reads {
            for &b in &translation.builds {
                if a == b {
                    continue;
                }
                let shared = carries(&records[a], &records[b]);
                if shared == 0 {
                    continue;
                }
                let entry = pairs.entry((a.min(b), a.max(b))).or_default();
                entry.originals.insert(a);
                entry.shared = entry.shared.max(shared);
                entry.names.insert(translation.name.clone());
            }
        }
    }
    // A type stated once per cfg is one record per statement and one fact: its pairs meet under
    // one key, the bytes of each statement counted once.
    #[derive(Default)]
    struct Form {
        places: Vec<Place>,
        // record index -> its bytes, on each side
        sides: [BTreeMap<usize, usize>; 2],
        originals: BTreeSet<usize>,
        shared: usize,
        names: BTreeSet<String>,
    }
    let mut forms: BTreeMap<String, Form> = BTreeMap::new();
    for (
        (x, y),
        Pair {
            originals,
            shared,
            names,
        },
    ) in pairs
    {
        let (first, second) = if records[x].key <= records[y].key {
            (x, y)
        } else {
            (y, x)
        };
        let key = format!("form:{}~{}", records[first].key, records[second].key);
        let form = forms.entry(key).or_default();
        form.places.push(records[x].place.clone());
        form.places.push(records[y].place.clone());
        form.sides[0].insert(first, records[first].bytes);
        form.sides[1].insert(second, records[second].bytes);
        // which side read the other: 0 the first key's, 1 the second's
        for original in originals {
            form.originals.insert(usize::from(original == second));
        }
        form.shared = form.shared.max(shared);
        form.names.extend(names);
    }
    let mut items = Vec::new();
    for (key, form) in forms {
        let why = format!(
            "{} field(s) copied by {}",
            form.shared,
            form.names.into_iter().collect::<Vec<_>>().join(", ")
        );
        let side_bytes = |side: usize| -> usize { form.sides[side].values().sum() };
        let mut item = Item::new(key, form.places, why);
        if form.originals.len() == 1 {
            let original = *form.originals.iter().next().expect("one original");
            let source = form.sides[original].keys().next().expect("a record");
            item.source = Some(records[*source].place.path.clone());
            item.bytes = side_bytes(1 - original);
        } else {
            item.bytes = side_bytes(0).min(side_bytes(1));
        }
        items.push(item);
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}

/// The records `shape` names, each path resolved in `module` of `krate`; `Self` is `own`.
fn resolved(
    graph: &TypeGraph,
    index: &BTreeMap<usize, usize>,
    krate: &str,
    module: &[String],
    shape: &Shape,
    own: &BTreeSet<usize>,
    out: &mut BTreeSet<usize>,
) {
    match shape {
        Shape::Path(segments) => {
            let idents: Vec<String> = segments.iter().map(|s| s.ident.clone()).collect();
            if idents.len() == 1 && idents[0] == "Self" {
                out.extend(own.iter().copied());
            } else {
                for id in graph.resolve_at(krate, module, &idents) {
                    if let Some(record) = index.get(&id) {
                        out.insert(*record);
                    }
                }
            }
            for segment in segments {
                for arg in &segment.args {
                    resolved(graph, index, krate, module, arg, own, out);
                }
            }
        }
        Shape::Array(elem) | Shape::Slice(elem) | Shape::Ptr(elem) => {
            resolved(graph, index, krate, module, elem, own, out)
        }
        Shape::Ref { elem, .. } => resolved(graph, index, krate, module, elem, own, out),
        Shape::Tuple(elems) => {
            for elem in elems {
                resolved(graph, index, krate, module, elem, own, out);
            }
        }
        Shape::FnPtr | Shape::Opaque => {}
    }
}

impl Kind for SecondForm {
    fn label(&self) -> &'static str {
        "ssot-second-form"
    }

    fn section(&self) -> &'static str {
        "second_form"
    }

    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String> {
        let read = ssot::Crates::read(corpus, false)?;
        let graph = &read.graph;
        let mut records = Vec::new();
        let mut index: BTreeMap<usize, usize> = BTreeMap::new();
        for (id, def) in graph.defs.iter().enumerate() {
            let named = !def.fields.is_empty()
                && def
                    .fields
                    .iter()
                    .all(|f| !f.name.starts_with(|c: char| c.is_ascii_digit()));
            if def.kind != DefKind::Struct || def.of_impl || !named || read.generated(&def.file) {
                continue;
            }
            index.insert(id, records.len());
            records.push(Record {
                place: Place {
                    path: def.file.clone(),
                    line: def.line,
                    name: def.name.clone(),
                },
                key: def.key(),
                fields: def.fields.iter().map(|f| f.name.clone()).collect(),
                borrowed: def
                    .fields
                    .iter()
                    .filter(|f| borrows(&f.shape))
                    .map(|f| f.name.clone())
                    .collect(),
                bytes: read.bytes_of(def),
            });
        }
        let mut translations = Vec::new();
        for file in read.files.iter().filter(|file| !file.generated) {
            for function in &file.shapes.functions {
                let mut module = file.module.clone();
                module.extend(function.inline.iter().cloned());
                let mut own = BTreeSet::new();
                if let Container::Impl { self_ty, .. } = &function.container {
                    resolved(
                        graph,
                        &index,
                        &file.krate,
                        &module,
                        self_ty,
                        &BTreeSet::new(),
                        &mut own,
                    );
                }
                let mut reads = BTreeSet::new();
                for param in &function.params {
                    resolved(graph, &index, &file.krate, &module, param, &own, &mut reads);
                }
                if function.receiver {
                    reads.extend(own.iter().copied());
                }
                let mut builds = BTreeSet::new();
                if let Some(output) = &function.output {
                    resolved(
                        graph,
                        &index,
                        &file.krate,
                        &module,
                        output,
                        &own,
                        &mut builds,
                    );
                }
                for name in &function.builds {
                    let path = Shape::Path(vec![wz_corpus::shapes::Segment {
                        ident: name.clone(),
                        args: Vec::new(),
                        as_trait: None,
                    }]);
                    resolved(
                        graph,
                        &index,
                        &file.krate,
                        &module,
                        &path,
                        &own,
                        &mut builds,
                    );
                }
                if !reads.is_empty() && !builds.is_empty() {
                    translations.push(Translation {
                        reads,
                        builds,
                        name: function.name.clone(),
                    });
                }
            }
        }
        let mut items = forms(&records, &translations);
        for item in &mut items {
            if item.source.is_none() {
                item.source = ssot::lowest_layer(corpus, &item.places);
            }
        }
        Ok(items)
    }

    fn selftest_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let record = |name: &str, fields: &[&str]| Record {
            place: Place {
                path: format!("crates/a/src/{name}.rs"),
                line: 1,
                name: name.to_string(),
            },
            key: format!("a::{name}"),
            fields: fields.iter().map(|f| f.to_string()).collect(),
            borrowed: BTreeSet::new(),
            bytes: 7,
        };
        let records = vec![
            record("Sample", &["key", "payload", "encoding", "timestamp"]),
            record("SampleParts", &["key", "payload", "encoding", "extra"]),
            record("Holder", &["sample", "extra"]),
            record(
                "Narrow",
                &["key", "payload", "encoding", "a", "b", "c", "d"],
            ),
            record("Cursor", &["key", "payload"]),
            Record {
                borrowed: ["key", "payload", "encoding"]
                    .iter()
                    .map(|f| f.to_string())
                    .collect(),
                ..record("SampleView", &["key", "payload", "encoding"])
            },
            Record {
                place: Place {
                    path: "crates/a/src/SampleParts_cfg.rs".to_string(),
                    line: 1,
                    name: "SampleParts".to_string(),
                },
                ..record("SampleParts", &["key", "payload", "encoding", "extra"])
            },
        ];
        let translate = |reads: &[usize], builds: &[usize]| Translation {
            reads: reads.iter().copied().collect(),
            builds: builds.iter().copied().collect(),
            name: "parts_of".to_string(),
        };
        let cases: Vec<(&str, Vec<Translation>, Vec<&str>)> = vec![
            (
                "a function from A to B with three of A's fields in B is one",
                vec![translate(&[0], &[1])],
                vec!["form:a::Sample~a::SampleParts"],
            ),
            (
                "the same pair translated both ways is one item",
                vec![translate(&[0], &[1]), translate(&[1], &[0])],
                vec!["form:a::Sample~a::SampleParts"],
            ),
            (
                "a struct that holds the other shares no field and is none",
                vec![translate(&[0], &[2])],
                vec![],
            ),
            (
                "fewer than half of B's fields from A is none",
                vec![translate(&[0], &[3])],
                vec![],
            ),
            (
                "a struct that borrows the fields it shares is a view, not a copy",
                vec![translate(&[0], &[5])],
                vec![],
            ),
            (
                "two of A's fields are a view's, not a copy",
                vec![translate(&[0], &[4])],
                vec![],
            ),
            (
                "a type stated once per cfg is one fact with each statement a place",
                vec![translate(&[0], &[1]), translate(&[0], &[6])],
                vec!["form:a::Sample~a::SampleParts"],
            ),
            ("no function between the two is none", vec![], vec![]),
        ];
        for (what, translations, want) in &cases {
            let got: Vec<String> = forms(&records, translations)
                .into_iter()
                .map(|i| i.key)
                .collect();
            if got != *want {
                failures.push(format!("{what}: found {got:?}, want {want:?}"));
            }
        }
        let one_way = forms(&records, &cases[0].1);
        if one_way.first().and_then(|i| i.source.clone()).as_deref()
            != Some("crates/a/src/Sample.rs")
        {
            failures
                .push("a one-way translation does not name its original as the source".to_string());
        }
        let per_cfg = forms(&records, &cases[6].1);
        if per_cfg
            .first()
            .is_none_or(|i| i.places.len() != 3 || i.bytes != 14)
        {
            failures.push(
                "a type stated once per cfg is not one item over each statement, its copies' bytes \
                 summed"
                    .to_string(),
            );
        }
        failures
    }

    fn selftest_cases(&self) -> usize {
        10
    }
}

impl Gate for SecondFormGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ssot_second_form_gate")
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
        Some(ssot::counts(&SecondForm, tree))
    }

    fn cli(&self) -> Cli {
        ssot::CLI
    }

    fn check(&self, cx: &Context) -> Report {
        ssot::main(self, &SecondForm, cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        ssot::main(self, &SecondForm, cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        ssot::main(self, &SecondForm, cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::{SecondForm, SecondFormGate};
    use crate::ssot::Kind;

    #[test]
    fn ssot_second_form_selftest_holds() {
        assert_eq!(SecondForm.selftest_failures(), Vec::<String>::new());
    }

    /// Prints the census section and the red items of this repository: run it by name to write
    /// the table.
    #[test]
    #[ignore = "prints the census of this repository: run it by name"]
    fn ssot_second_form_prints_its_census_and_judges_nothing() {
        crate::ssot::print_census(&SecondFormGate, &SecondForm);
    }
}
