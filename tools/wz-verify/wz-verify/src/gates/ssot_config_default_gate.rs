// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `ssot-config-default`: kind 6 of the single-source census (`deploy/ssot_census.toml`,
//! section `config_default`): a configuration default stated in its declaration and again as a
//! literal.
//!
//! # The rule
//!
//! The declaration of every limit and policy is its row of `deploy/wz-config.toml` (`[[limit]]`,
//! `[[policy]]`, by `id`, with its `default` and its `kconfig` symbol); the Kconfig files that
//! carry the `GENERATED` header and the `*_generated.rs` modules are written from it and are
//! no second statement. A row whose default is an integer other than 0 and 1 is an item when it
//! is stated again:
//!
//! 1. by a `const` or `static` of the module trees [`TypeGraph`] reads, in a file written by
//!    hand, whose value is that integer and whose name says the same thing: its words, or those
//!    and the words of the inline module it is in (`connect::timeout`), those that qualify any
//!    limit left out (`DEFAULT`, `MAX`, `MS`, `BYTES`, `PICO`, ... `QUALIFIERS`), are two of
//!    the row's id's words or more, or all of them (`LEASE_MS` = 10000 restates
//!    `PICO_LEASE_MS`; `SLOTS` = 8 restates no `E2E_SENDER_SLOTS`, one word many limits share);
//! 2. by a Kconfig file under `deploy/` written by hand (no `GENERATED` header) whose `config`
//!    of the row's symbol states a `default`.
//!
//! The key is `limit:<ID>` or `policy:<id>`; the source the rule names is always
//! `deploy/wz-config.toml`.
//!
//! # Why it is sound, and what it misses
//!
//! A literal with the default's value under a name made of the declaration's own words is a
//! second statement of that default: when the row changes, the literal does not. A default of 0
//! or 1, a string default (a policy's choice), a literal inside an expression (`2 * 1024`), a
//! value passed as an argument rather than named, a default stated in a document, a `prj.conf` or
//! a Cargo feature list, and a name in other words than the id's are not read.

use std::collections::BTreeSet;

use wz_corpus::argparse::Cli;
use wz_corpus::shapes::{Container, Value};
use wz_corpus::Corpus;

use crate::counts::Parts;
use crate::gate::{Context, Gate, Origin, Reads, Report, Tallies};
use crate::ssot::{self, Item, Kind, Place};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates", "deploy", "deploy/ssot_census.toml"],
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

pub struct ConfigDefaultGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ConfigDefaultGate;

struct ConfigDefault;

/// The declaration, relative to the root.
const DECLARATION: &str = "deploy/wz-config.toml";

/// The words that qualify a limit rather than name it: none of them alone says which limit.
const QUALIFIERS: &[&str] = &[
    "DEFAULT", "UPSTREAM", "PICO", "ZENOH", "WZ", "ZEXT", "Z", "MAX", "MIN", "MS", "US", "NS",
    "SECS", "BYTES", "SIZE", "COUNT", "LEN", "LIMIT", "NUM", "TOTAL", "CAP",
];

/// A declared default: its row's key, id, symbol, value and line.
#[derive(Clone, Debug)]
struct Declared {
    key: String,
    id: String,
    kconfig: Option<String>,
    value: i128,
    line: usize,
}

/// A constant the rule weighs.
#[derive(Clone, Debug)]
struct Literal {
    place: Place,
    /// The inline module it is in, the innermost, whose name qualifies its own (`connect::timeout`).
    module: Option<String>,
    value: i128,
    bytes: usize,
}

/// The words of a name that say which limit it is.
fn naming(name: &str) -> BTreeSet<String> {
    ssot::words(&name.replace('-', "_"))
        .into_iter()
        .filter(|w| !QUALIFIERS.contains(&w.as_str()))
        .collect()
}

/// Whether `literal` restates `declared`: one value, and a name that says which limit in the
/// id's own words, two of them at least or all of them (one word alone, `SLOTS`, `REPLIES`, is
/// what many limits share).
fn restates(declared: &Declared, literal: &Literal) -> bool {
    if literal.value != declared.value {
        return false;
    }
    let id = naming(&declared.id);
    let says = |name: &BTreeSet<String>| {
        name.is_subset(&id) && (name.len() >= 2 || (!name.is_empty() && *name == id))
    };
    let own = naming(&literal.place.name);
    let qualified = literal.module.as_ref().map(|module| {
        let mut name = own.clone();
        name.extend(naming(module));
        name
    });
    says(&own) || qualified.as_ref().is_some_and(says)
}

/// The `config` symbols a hand-written Kconfig text gives a `default`, with the line of each.
fn kconfig_defaults(text: &str) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if let Some(symbol) = trimmed
            .strip_prefix("config ")
            .or_else(|| trimmed.strip_prefix("menuconfig "))
        {
            current = Some(symbol.trim().to_string());
        } else if trimmed.starts_with("default ") || trimmed.starts_with("default\t") {
            if let Some(symbol) = current.take() {
                out.push((symbol, index + 1));
            }
        } else if !line.starts_with([' ', '\t']) && !trimmed.is_empty() && !trimmed.starts_with('#')
        {
            current = None;
        }
    }
    out
}

fn restatements(
    declared: &[Declared],
    literals: &[Literal],
    kconfig: &[(String, String, usize)],
) -> Vec<Item> {
    let mut items = Vec::new();
    for row in declared {
        let mut places: Vec<Place> = literals
            .iter()
            .filter(|literal| restates(row, literal))
            .map(|literal| literal.place.clone())
            .collect();
        if let Some(symbol) = &row.kconfig {
            places.extend(
                kconfig
                    .iter()
                    .filter(|(s, _, _)| s == symbol)
                    .map(|(s, path, line)| Place {
                        path: path.clone(),
                        line: *line,
                        name: s.clone(),
                    }),
            );
        }
        if places.is_empty() {
            continue;
        }
        places.push(Place {
            path: DECLARATION.to_string(),
            line: row.line,
            name: row.id.clone(),
        });
        let bytes = literals
            .iter()
            .filter(|literal| restates(row, literal))
            .map(|literal| literal.bytes)
            .sum();
        let mut item = Item::new(
            row.key.clone(),
            places,
            format!("the declared default {} stated again", row.value),
        );
        item.source = Some(DECLARATION.to_string());
        item.bytes = bytes;
        items.push(item);
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}

/// The rows of the declaration with an integer default other than 0 and 1.
fn declared(text: &str, table: &toml::Table) -> Vec<Declared> {
    let mut out = Vec::new();
    for (section, prefix) in [("limit", "limit"), ("policy", "policy")] {
        for row in table
            .get(section)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
        {
            let Some(id) = row.get("id").and_then(toml::Value::as_str) else {
                continue;
            };
            let Some(value) = row.get("default").and_then(toml::Value::as_integer) else {
                continue;
            };
            if value == 0 || value == 1 {
                continue;
            }
            let needle = format!("id = \"{id}\"");
            let line = text
                .lines()
                .position(|l| l.trim() == needle)
                .map_or(1, |index| index + 1);
            out.push(Declared {
                key: format!("{prefix}:{id}"),
                id: id.to_string(),
                kconfig: row
                    .get("kconfig")
                    .and_then(toml::Value::as_str)
                    .map(str::to_string),
                value: i128::from(value),
                line,
            });
        }
    }
    out
}

impl Kind for ConfigDefault {
    fn label(&self) -> &'static str {
        "ssot-config-default"
    }

    fn section(&self) -> &'static str {
        "config_default"
    }

    fn items(&self, corpus: &Corpus) -> Result<Vec<Item>, String> {
        let text = corpus
            .text(DECLARATION)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{DECLARATION} is missing"))?;
        let table = corpus
            .toml(DECLARATION)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("{DECLARATION} is missing"))?;
        let rows = declared(text, table);
        let read = ssot::Crates::read(corpus, false)?;
        let mut literals = Vec::new();
        for file in read.files.iter().filter(|f| !f.generated) {
            for constant in file.shapes.constants.iter().filter(|c| !c.in_fn) {
                let slot = matches!(
                    &constant.container,
                    Container::Impl {
                        implements: Some(_),
                        ..
                    } | Container::Trait(_)
                );
                if let (false, Value::Int(value)) = (slot, &constant.value) {
                    literals.push(Literal {
                        place: Place {
                            path: file.path.clone(),
                            line: file.file.line_of(constant.at).map_err(|e| e.to_string())?,
                            name: constant.name.clone(),
                        },
                        module: constant.inline.last().cloned(),
                        value: *value,
                        bytes: constant.end.saturating_sub(constant.at),
                    });
                }
            }
        }
        let mut kconfig = Vec::new();
        for path in corpus.under("deploy") {
            let name = path.rsplit('/').next().unwrap_or(&path);
            if !name.starts_with("Kconfig") {
                continue;
            }
            let Some(text) = corpus.text(&path).map_err(|e| e.to_string())? else {
                continue;
            };
            if ssot::is_generated(&path, text) {
                continue;
            }
            for (symbol, line) in kconfig_defaults(text) {
                kconfig.push((symbol, path.clone(), line));
            }
        }
        Ok(restatements(&rows, &literals, &kconfig))
    }

    fn selftest_failures(&self) -> Vec<String> {
        let mut failures = Vec::new();
        let row = Declared {
            key: "limit:PICO_LEASE_MS".to_string(),
            id: "PICO_LEASE_MS".to_string(),
            kconfig: Some("WZ_LIMIT_PICO_LEASE_MS".to_string()),
            value: 10000,
            line: 3,
        };
        let literal = |name: &str, value: i128| Literal {
            place: Place {
                path: "crates/a/src/x.rs".to_string(),
                line: 1,
                name: name.to_string(),
            },
            module: None,
            value,
            bytes: 5,
        };
        type Case = (
            &'static str,
            Vec<Literal>,
            Vec<(String, String, usize)>,
            usize,
        );
        let cases: Vec<Case> = vec![
            (
                "a literal of the default under the id's words restates it",
                vec![literal("DEFAULT_LEASE_MS", 10000)],
                vec![],
                2,
            ),
            (
                "another value is no restatement",
                vec![literal("DEFAULT_LEASE_MS", 5000)],
                vec![],
                0,
            ),
            (
                "a name of qualifiers alone says nothing",
                vec![literal("DEFAULT_MS", 10000)],
                vec![],
                0,
            ),
            (
                "a word the id does not have is another limit",
                vec![literal("GROUP_LEASE_MS", 10000)],
                vec![],
                0,
            ),
            (
                "a hand Kconfig default of the row's symbol restates it",
                vec![],
                vec![(
                    "WZ_LIMIT_PICO_LEASE_MS".to_string(),
                    "deploy/x/Kconfig".to_string(),
                    4,
                )],
                2,
            ),
        ];
        for (what, literals, kconfig, want) in &cases {
            let got = restatements(std::slice::from_ref(&row), literals, kconfig);
            let places = got.first().map_or(0, |item| item.places.len());
            if places != *want {
                failures.push(format!("{what}: {places} place(s), want {want}"));
            }
        }
        let slots = Declared {
            key: "limit:E2E_SENDER_SLOTS".to_string(),
            id: "E2E_SENDER_SLOTS".to_string(),
            kconfig: None,
            value: 8,
            line: 9,
        };
        let restated = |row: &Declared, literal: Literal| {
            restatements(std::slice::from_ref(row), &[literal], &[]).len()
        };
        if restated(&slots, literal("SLOTS", 8)) != 0 {
            failures.push("one word of several ids restates each of them".to_string());
        }
        if restated(&slots, literal("SENDER_SLOTS", 8)) != 1 {
            failures.push("two words of the id do not restate it".to_string());
        }
        let connect = Declared {
            key: "limit:PICO_CONNECT_TIMEOUT_MS".to_string(),
            id: "PICO_CONNECT_TIMEOUT_MS".to_string(),
            kconfig: None,
            value: 10000,
            line: 9,
        };
        let in_module = Literal {
            module: Some("connect".to_string()),
            ..literal("timeout", 10000)
        };
        if restated(&connect, in_module) != 1 {
            failures.push("the module a constant is in does not qualify its name".to_string());
        }
        let parsed = kconfig_defaults(
            "config WZ_A\n\tint \"A\"\n\tdefault 4\nconfig WZ_B\n\tbool\nmenu \"m\"\n\tdefault y\n",
        );
        if parsed != vec![("WZ_A".to_string(), 3)] {
            failures.push(format!("the Kconfig reader found {parsed:?}"));
        }
        let table: toml::Table =
            "[[limit]]\nid = \"A_B\"\ndefault = 8\n[[limit]]\nid = \"C\"\ndefault = 1\n"
                .parse()
                .expect("a TOML fixture");
        let rows = declared("[[limit]]\nid = \"A_B\"\n", &table);
        if rows.len() != 1 || rows[0].line != 2 {
            failures.push(format!("the declaration reader found {rows:?}"));
        }
        failures
    }

    fn selftest_cases(&self) -> usize {
        10
    }
}

impl Gate for ConfigDefaultGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify ssot_config_default_gate")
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

    fn counts(&self, tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        Some(ssot::counts(&ConfigDefault, tree))
    }

    fn cli(&self) -> Cli {
        ssot::CLI
    }

    fn check(&self, cx: &Context) -> Report {
        ssot::main(self, &ConfigDefault, cx, &["--check".to_string()])
    }

    fn selftest(&self, cx: &Context) -> Report {
        ssot::main(self, &ConfigDefault, cx, &["--selftest".to_string()])
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        ssot::main(self, &ConfigDefault, cx, argv)
    }
}

#[cfg(test)]
mod tests {
    use super::{ConfigDefault, ConfigDefaultGate};
    use crate::ssot::Kind;

    #[test]
    fn ssot_config_default_selftest_holds() {
        assert_eq!(ConfigDefault.selftest_failures(), Vec::<String>::new());
    }

    /// Prints the census section and the red items of this repository: run it by name to write
    /// the table.
    #[test]
    #[ignore = "prints the census of this repository: run it by name"]
    fn ssot_config_default_prints_its_census_and_judges_nothing() {
        crate::ssot::print_census(&ConfigDefaultGate, &ConfigDefault);
    }
}
