// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ssot-generated-twin`: kind 5 of the single-source census (`deploy/ssot_census.toml`,
//! section `generated_twin`): code written by hand that a generator of the tree already writes,
//! or has the data for.
//!
//! # The rule
//!
//! A file a generator writes is one under `out/` (SCE's committed output) or one whose first
//! eight lines say not to edit it (`ssot::is_generated`); every other file of the module trees
//! [`TypeGraph`] reads is written by hand. Three groups are items:
//!
//! 1. A TYPE OR VALUE TWIN: a group of kind 2 (one type in two crates) or of kind 4 (one constant,
//!    one table of codes, one list) read over the hand-written and the generated files together,
//!    with at least one place of each: the generator states the fact and a hand states it again.
//!    A type twin keeps only the hand places that share members with a generated one (at least
//!    one, and as many as the smaller has up to three) and those generated ones: a name alone
//!    is a collision here, not a copy. The key is that kind's key.
//! 2. A STATE TWIN (`scxml:<source>#states=<Enum>` or `#events=`): an enum written by hand whose
//!    variants are the states (`state`, `parallel`, `final` ids) or the events of a statechart
//!    under `sources/`, three or more and at least four in five of the smaller list, compared
//!    word by word (`link-up` and `LinkUp` are one name): the generator reads that chart, so
//!    the list is its data.
//!
//! The source the rule names is the chart, or the first generated place: the generator writes
//! every generated copy from one input.
//!
//! # Why it is sound, and what it misses
//!
//! What the generator writes and what a hand writes are both read by the grammar, and the chart
//! by the XML reader; a group is two statements of the same names and values. It misses: a
//! generator's output that is not committed (a build script's `OUT_DIR`, whose inputs only the
//! build reads), a hand copy whose names the generator spells otherwise, a chart's data other
//! than its states and events (its data model, its guards), and every generator input that is
//! no statechart and no Rust (`docs/abi/*/register.toml`, read by kind 4 only through the code
//! generated from it).

use std::collections::{BTreeMap, BTreeSet};

use wz_corpus::argparse::Cli;
use wz_corpus::Corpus;

use crate::counts::Parts;
use crate::gate::{Context, Gate, Origin, Reads, Report, Tallies};
use crate::gates::{ssot_type_twin_gate, ssot_value_table_gate};
use crate::ssot::{self, Item, Kind, Place};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[
        "crates",
        "out",
        "sources",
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

pub struct GeneratedTwinGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &GeneratedTwinGate;

struct GeneratedTwin;

/// Whether a group has a generated place and a hand-written one.
fn mixed(flags: &[bool]) -> bool {
    flags.iter().any(|g| *g) && flags.iter().any(|g| !*g)
}

/// The type twin `item` over the places a generated place and a hand one share the members of,
/// or none when no hand place is left: a hand type that only shares a generated one's name (a
/// session's `PushParts` beside the codec's wire parts of a Push) states nothing the generator
/// writes. Two places share when they have at least one member and as many in common as the
/// smaller has, up to three.
fn kin(
    mut item: Item,
    members: &BTreeMap<Place, BTreeSet<String>>,
    is_generated: &dyn Fn(&str) -> bool,
) -> Option<Item> {
    let none = BTreeSet::new();
    let of = |place: &Place| members.get(place).unwrap_or(&none);
    let share = |a: &Place, b: &Place| {
        let (a, b) = (of(a), of(b));
        let least = a.len().min(b.len()).min(3);
        least >= 1 && a.intersection(b).count() >= least
    };
    let (generated, hand): (Vec<Place>, Vec<Place>) = item
        .places
        .iter()
        .cloned()
        .partition(|place| is_generated(&place.path));
    let hand: Vec<Place> = hand
        .into_iter()
        .filter(|h| generated.iter().any(|g| share(h, g)))
        .collect();
    if hand.is_empty() {
        return None;
    }
    let generated: Vec<Place> = generated
        .into_iter()
        .filter(|g| hand.iter().any(|h| share(h, g)))
        .collect();
    item.places = hand.into_iter().chain(generated).collect();
    item.places.sort();
    Some(item)
}

/// A statechart's names: its states and its events, each as its words joined by `_`.
pub(crate) struct Chart {
    pub path: String,
    pub states: BTreeSet<String>,
    pub events: BTreeSet<String>,
}

/// A hand-written enum's variants, as words joined by `_`.
pub(crate) struct Variants {
    pub place: Place,
    pub key: String,
    pub names: BTreeSet<String>,
    pub bytes: usize,
}

fn state_twins(charts: &[Chart], enums: &[Variants]) -> Vec<Item> {
    let mut items = Vec::new();
    for chart in charts {
        for (what, names) in [("states", &chart.states), ("events", &chart.events)] {
            if names.len() < 3 {
                continue;
            }
            for variants in enums {
                let agree = names.intersection(&variants.names).count();
                let smaller = names.len().min(variants.names.len());
                if agree >= 3 && agree * 5 >= smaller * 4 {
                    let chart_place = Place {
                        path: chart.path.clone(),
                        line: 1,
                        name: what.to_string(),
                    };
                    let mut item = Item::new(
                        format!("scxml:{}#{what}={}", chart.path, variants.key),
                        vec![chart_place, variants.place.clone()],
                        format!(
                            "{agree} of the chart's {} {what} are the enum's variants",
                            names.len()
                        ),
                    );
                    item.source = Some(chart.path.clone());
                    item.bytes = variants.bytes;
                    items.push(item);
                }
            }
        }
    }
    items
}

fn joined_words(name: &str) -> String {
    ssot::words(&name.replace(['-', '.'], "_")).join("_")
}

impl Kind for GeneratedTwin {
    fn label(&self) -> &'static str {
        "ssot-generated-twin"
    }

    fn section(&self) -> &'static str {
        "generated_twin"
    }

    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String> {
        let read = ssot::Crates::read(corpus, true)?;
        let is_generated = |path: &str| read.generated(path);
        // 1. Twins of kinds 2 and 4 over the hand-written and the generated files together.
        let types = ssot_type_twin_gate::crate_types(&read)?;
        let members: BTreeMap<Place, BTreeSet<String>> = types
            .iter()
            .map(|(place, _, members, _)| (place.clone(), members.clone()))
            .collect();
        let mut items: Vec<Item> = ssot_type_twin_gate::twins(&types)
            .into_iter()
            .filter_map(|item| kin(item, &members, &is_generated))
            .collect();
        let files = ssot_value_table_gate::value_files(&read);
        let (data, codes) = ssot_value_table_gate::read_values(&files)?;
        items.extend(ssot_value_table_gate::groups(&data, &codes, &mixed));
        for item in &mut items {
            let generated: Vec<&Place> = item
                .places
                .iter()
                .filter(|p| is_generated(&p.path))
                .collect();
            // The generator writes every generated copy from one input; its first output stands
            // for it.
            item.source = generated.first().map(|place| place.path.clone());
        }
        // 2. Statecharts against the hand-written enums.
        let mut charts = Vec::new();
        for path in corpus.under("sources") {
            if !path.ends_with(".scxml") {
                continue;
            }
            let Some(text) = corpus.text(&path).map_err(|e| e.to_string())? else {
                continue;
            };
            let Ok(root) = wz_corpus::xml::fromstring(text) else {
                continue;
            };
            let mut chart = Chart {
                path: path.clone(),
                states: BTreeSet::new(),
                events: BTreeSet::new(),
            };
            for element in root.iter() {
                let local = element.tag.rsplit('}').next().unwrap_or(&element.tag);
                match local {
                    "state" | "parallel" | "final" => {
                        if let Some(id) = element.get("id") {
                            chart.states.insert(joined_words(id));
                        }
                    }
                    "transition" => {
                        for event in element.get("event").unwrap_or("").split_whitespace() {
                            chart.events.insert(joined_words(event));
                        }
                    }
                    _ => {}
                }
            }
            charts.push(chart);
        }
        let mut enums = Vec::new();
        for file in read.files.iter().filter(|f| !f.generated) {
            let mut by_enum: BTreeMap<(Vec<String>, String), Vec<&wz_corpus::shapes::Variant>> =
                Default::default();
            for variant in file.shapes.variants.iter().filter(|v| !v.in_fn) {
                by_enum
                    .entry((variant.inline.clone(), variant.item.clone()))
                    .or_default()
                    .push(variant);
            }
            for ((inline, name), variants) in by_enum {
                let mut module = file.module.clone();
                module.extend(inline);
                enums.push(Variants {
                    place: Place {
                        path: file.path.clone(),
                        line: file
                            .file
                            .line_of(variants[0].at)
                            .map_err(|e| e.to_string())?,
                        name: name.clone(),
                    },
                    key: format!(
                        "{}::{name}",
                        ssot_value_table_gate::module_key(&file.krate, &module)
                    ),
                    names: variants.iter().map(|v| joined_words(&v.name)).collect(),
                    bytes: variants
                        .last()
                        .map_or(0, |v| v.end)
                        .saturating_sub(variants[0].at),
                });
            }
        }
        items.extend(state_twins(&charts, &enums));
        items.sort_by(|a, b| a.key.cmp(&b.key));
        items.dedup_by(|a, b| a.key == b.key);
        Ok(items)
    }

    fn selftest_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let names = |list: &[&str]| {
            list.iter()
                .map(|n| joined_words(n))
                .collect::<BTreeSet<String>>()
        };
        let chart = Chart {
            path: "sources/session/link.scxml".to_string(),
            states: names(&["idle", "opening", "link-up", "closing"]),
            events: names(&["open"]),
        };
        let variants = |key: &str, list: &[&str]| Variants {
            place: Place {
                path: "crates/a/src/x.rs".to_string(),
                line: 1,
                name: key.to_string(),
            },
            key: key.to_string(),
            names: names(list),
            bytes: 5,
        };
        let cases = [
            (
                "an enum of the chart's states is a twin",
                variants("a::LinkPhase", &["Idle", "Opening", "LinkUp", "Closing"]),
                vec!["scxml:sources/session/link.scxml#states=a::LinkPhase"],
            ),
            (
                "an enum of three in five of them is none",
                variants("a::Other", &["Idle", "Opening", "Up", "Down", "Gone"]),
                vec![],
            ),
        ];
        for (what, enum_, want) in cases {
            let got: Vec<String> = state_twins(std::slice::from_ref(&chart), &[enum_])
                .into_iter()
                .map(|i| i.key)
                .collect();
            if got != want {
                failures.push(format!("{what}: found {got:?}, want {want:?}"));
            }
        }
        if !(mixed(&[true, false]) && !mixed(&[false, false]) && !mixed(&[true, true])) {
            failures.push(
                "a group is kind 5's unless it has a generated place and a hand one".to_string(),
            );
        }
        let place = |path: &str| Place {
            path: path.to_string(),
            line: 1,
            name: "TimestampParts".to_string(),
        };
        let (hand, other, generated) = (
            place("crates/a/src/x.rs"),
            place("crates/b/src/y.rs"),
            place("out/c/z.rs"),
        );
        let set = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
        let members = BTreeMap::from([
            (hand.clone(), set(&["time", "zid"])),
            (other.clone(), set(&["kind", "value", "meta"])),
            (generated.clone(), set(&["time", "zid"])),
        ]);
        let twin = Item::new(
            "name:TimestampParts".to_string(),
            vec![hand.clone(), other.clone(), generated.clone()],
            String::new(),
        );
        let is_out = |path: &str| path.starts_with("out/");
        let kept = kin(twin, &members, &is_out).map(|item| item.places);
        if kept != Some(vec![hand.clone(), generated.clone()]) {
            failures.push(format!(
                "a hand type with the generated one's members is not kept alone: {kept:?}"
            ));
        }
        let name_only = Item::new(
            "name:TimestampParts".to_string(),
            vec![other, generated],
            String::new(),
        );
        if kin(name_only, &members, &is_out).is_some() {
            failures
                .push("a hand type that only shares a generated one's name is kept".to_string());
        }
        if joined_words("link-up") != joined_words("LinkUp") {
            failures
                .push("a chart's name and a variant's are not compared word by word".to_string());
        }
        failures
    }

    fn selftest_cases(&self) -> usize {
        6
    }
}

impl Gate for GeneratedTwinGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ssot_generated_twin_gate")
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
        Some(Reads {
            paths: &[
                "crates",
                "out",
                "sources",
                "deploy/crate_layers.toml",
                ssot::TABLE,
            ],
            ..ssot::COUNT_READS
        })
    }

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(ssot::counts(&GeneratedTwin, tree))
    }

    fn cli(&self) -> Cli {
        ssot::CLI
    }

    fn check(&self, cx: &Context) -> Report {
        ssot::main(self, &GeneratedTwin, cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        ssot::main(self, &GeneratedTwin, cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        ssot::main(self, &GeneratedTwin, cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::{GeneratedTwin, GeneratedTwinGate};
    use crate::ssot::Kind;

    #[test]
    fn ssot_generated_twin_selftest_holds() {
        assert_eq!(GeneratedTwin.selftest_failures(), Vec::<String>::new());
    }

    /// Prints the census section and the red items of this repository: run it by name to write
    /// the table.
    #[test]
    #[ignore = "prints the census of this repository: run it by name"]
    fn ssot_generated_twin_prints_its_census_and_judges_nothing() {
        crate::ssot::print_census(&GeneratedTwinGate, &GeneratedTwin);
    }
}
