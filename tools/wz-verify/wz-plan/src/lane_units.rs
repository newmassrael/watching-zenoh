// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The reader of `lane_units.toml`, which states its own shape: what a lane asks of a machine that no line of it
//! says, how it is cut into parts, and what a machine holds for a flag a lane arms. The planner reads the same file
//! (`scripts/lib/lane_units.py`), whose reader refuses what the shape does not hold; this one stops on it.
//!
//! The table is built in: a planner reads the one of the checkout it runs from, never the one of the tree it plans.

use std::sync::LazyLock;

use wz_corpus::py::J;

use crate::lane_decl::read_decl_toml;

static DOC: LazyLock<J> = LazyLock::new(|| {
    read_decl_toml(include_str!("../lane_units.toml")).expect("lane_units.toml reads")
});

/// An oracle: its kind and its name.
pub type Oracle = (&'static str, &'static str);

/// One `[[arming]]` entry.
pub struct Arming {
    pub flag: &'static str,
    /// The test that reads the flag: a name under the integration tests, or a path under `crates/`.
    pub test: &'static str,
    pub oracles: Vec<Oracle>,
}

/// The entries of the array of tables `name`.
fn entries(name: &str) -> &'static [J] {
    match DOC.get(name) {
        Some(J::List(items)) if !items.is_empty() => items,
        _ => panic!("lane_units.toml holds no [[{name}]]"),
    }
}

fn word(entry: &'static J, key: &str) -> Option<&'static str> {
    let value = entry.get(key)?;
    Some(
        value
            .as_str()
            .unwrap_or_else(|| panic!("lane_units.toml: a {key} is no string")),
    )
}

fn needed(entry: &'static J, key: &str) -> &'static str {
    word(entry, key).unwrap_or_else(|| panic!("lane_units.toml: an entry names no {key}"))
}

fn words(entry: &'static J, key: &str) -> Option<Vec<&'static str>> {
    let J::List(items) = entry.get(key)? else {
        panic!("lane_units.toml: a {key} is no array");
    };
    Some(
        items
            .iter()
            .map(|item| {
                item.as_str()
                    .unwrap_or_else(|| panic!("lane_units.toml: a {key} holds no string"))
            })
            .collect(),
    )
}

/// Each lane that holds the array `key`, and its strings.
pub fn column(key: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    entries("lane")
        .iter()
        .filter_map(|entry| Some((needed(entry, "id"), words(entry, key)?)))
        .collect()
}

/// Each lane cut into parts: the variable that names a part, and the command that lists them.
pub fn parted() -> Vec<(&'static str, &'static str, Vec<&'static str>)> {
    entries("lane")
        .iter()
        .filter_map(|entry| {
            let lister = words(entry, "parts")?;
            Some((needed(entry, "id"), needed(entry, "part_key"), lister))
        })
        .collect()
}

/// The lanes whose parts read less of the tree than they do, and the word that says what.
pub fn part_reads() -> Vec<(&'static str, &'static str)> {
    lane_words("part_reads")
}

/// The lanes parted by a product, and the action that makes it.
pub fn products() -> Vec<(&'static str, &'static str)> {
    lane_words("product")
}

fn lane_words(key: &str) -> Vec<(&'static str, &'static str)> {
    entries("lane")
        .iter()
        .filter_map(|entry| Some((needed(entry, "id"), word(entry, key)?)))
        .collect()
}

pub static GUARDED: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    DOC.get("guarded")
        .and_then(|table| words(table, "scripts"))
        .expect("lane_units.toml names the guarded scripts")
});

pub static ARMINGS: LazyLock<Vec<Arming>> = LazyLock::new(|| {
    entries("arming")
        .iter()
        .map(|entry| Arming {
            flag: needed(entry, "flag"),
            test: needed(entry, "test"),
            oracles: words(entry, "oracles")
                .expect("an arming names its oracles")
                .into_iter()
                .map(|oracle| {
                    oracle
                        .split_once(':')
                        .expect("an oracle is `<kind>:<name>`")
                })
                .collect(),
        })
        .collect()
});

/// The package that provides each oracle that is no program.
pub static PROVIDED: LazyLock<Vec<(Oracle, &'static str)>> = LazyLock::new(|| {
    entries("provided")
        .iter()
        .map(|entry| {
            let oracle = (needed(entry, "kind"), needed(entry, "name"));
            (oracle, needed(entry, "package"))
        })
        .collect()
});
