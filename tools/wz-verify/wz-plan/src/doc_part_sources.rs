// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! `doc_part_sources.py`: the sources of a crate that one part `<crate>.<feature>` of Layer
//! C1bzr reads, (a) those that name the feature or sit in a module it gates and (b) those whose
//! doc links name an item an (a) source defines. The module docstring of the Python file says why
//! each is read; this port reads the texts with the same patterns, so the two select alike.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use wz_corpus::pyre::{self, Re};

static FEATURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"feature\s*=\s*"([A-Za-z0-9_-]+)""#, pyre::NONE));
static MOD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub(?:\([^)]*\))?[ \t]+)?mod[ \t]+([A-Za-z_][A-Za-z0-9_]*)[ \t]*;",
        pyre::M,
    )
});
static DEFINE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"\b(?:fn|struct|enum|trait|type|static|union)[ \t\r\n]+(?:mut[ \t\r\n]+)?([A-Za-z_][A-Za-z0-9_]*)",
            r"|\bconst[ \t\r\n]+([A-Z_][A-Z0-9_]*)\b",
            r"|\bmacro_rules![ \t]*([A-Za-z_][A-Za-z0-9_]*)"
        ),
        pyre::NONE,
    )
});
static DOC: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"^[ \t]*(?:///|//!)(.*)$|\bdoc[ \t]*=[ \t]*"(.*)""#,
        pyre::M,
    )
});
static LINK: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\[`([^`\]]+)`\](?:\(([^)\s]+)\))?|\]\(([^)\s]+)\)|^[ \t]*\[[^\]]+\]:[ \t]*(\S+)",
        pyre::NONE,
    )
});
static IDENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"[A-Za-z_][A-Za-z0-9_]*", pyre::NONE));

/// The words of a path that name no item.
const NOT_ITEMS: [&str; 4] = ["crate", "self", "Self", "super"];
/// The sources a module's own children sit beside rather than below.
const ROOTS: [&str; 3] = ["lib.rs", "main.rs", "mod.rs"];

/// What one source says (`Facts`).
#[derive(Clone, Debug, Default)]
pub struct Facts {
    pub features: BTreeSet<String>,
    /// each `mod name;` it declares whose source is in the crate: that source, the name and the
    /// features its declaration names
    pub children: Vec<(String, String, BTreeSet<String>)>,
    pub defined: BTreeSet<String>,
    pub linked: BTreeSet<String>,
}

impl Facts {
    pub fn new(path: &str, text: &str, paths: &BTreeSet<String>) -> Facts {
        let features: BTreeSet<String> = FEATURE.findall(text).into_iter().collect();
        let (head, base) = path.rsplit_once('/').unwrap_or(("", path));
        let below = if ROOTS.contains(&base) {
            head
        } else {
            path.strip_suffix(".rs").unwrap_or(path)
        };
        let mut children = Vec::new();
        for m in MOD.finditer(text) {
            // The declaration's attributes: what lies between the item before it and its `mod`.
            let before = &text[..m.start()];
            let start = [';', '{', '}']
                .iter()
                .filter_map(|c| before.rfind(*c).map(|at| at + 1))
                .max()
                .unwrap_or(0);
            let gates: BTreeSet<String> = FEATURE
                .findall(&text[start..m.start()])
                .into_iter()
                .collect();
            let name = m.g(1);
            for candidate in [
                format!("{below}/{name}.rs"),
                format!("{below}/{name}/mod.rs"),
            ] {
                if paths.contains(&candidate) {
                    children.push((candidate, name.to_string(), gates));
                    break;
                }
            }
        }
        let defined = DEFINE
            .finditer(text)
            .iter()
            .filter_map(|m| m.get(1).or_else(|| m.get(2)).or_else(|| m.get(3)))
            .map(str::to_string)
            .collect();
        let mut linked = BTreeSet::new();
        for m in DOC.finditer(text) {
            let line = m.get(1).or_else(|| m.get(2)).unwrap_or_default();
            for link in LINK.finditer(line) {
                for group in 1..=4 {
                    if let Some(target) = link.get(group).filter(|t| !t.is_empty()) {
                        linked.extend(IDENT.findall(target));
                    }
                }
            }
        }
        linked.retain(|word: &String| !NOT_ITEMS.contains(&word.as_str()));
        Facts {
            features,
            children,
            defined,
            linked,
        }
    }
}

/// `facts`: the facts of each source of `texts` (path to text, the crate's `src/**.rs`).
pub fn facts<'a>(texts: impl IntoIterator<Item = (&'a str, &'a str)>) -> BTreeMap<String, Facts> {
    let texts: Vec<(&str, &str)> = texts.into_iter().collect();
    let paths: BTreeSet<String> = texts.iter().map(|(p, _)| p.to_string()).collect();
    texts
        .into_iter()
        .map(|(path, text)| (path.to_string(), Facts::new(path, text, &paths)))
        .collect()
}

/// `selected`: the sources of `read` a part of `feature` reads.
pub fn selected(read: &BTreeMap<String, Facts>, feature: &str) -> BTreeSet<String> {
    let mut taken: BTreeSet<String> = read
        .iter()
        .filter(|(_, f)| f.features.contains(feature))
        .map(|(p, _)| p.clone())
        .collect();
    let mut names: BTreeSet<String> = BTreeSet::new();
    let mut below: Vec<String> = Vec::new();
    for f in read.values() {
        for (child, name, gates) in &f.children {
            if gates.contains(feature) {
                below.push(child.clone());
                names.insert(name.clone());
            }
        }
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    while let Some(path) = below.pop() {
        if !seen.insert(path.clone()) {
            continue;
        }
        below.extend(read[&path].children.iter().map(|(c, _, _)| c.clone()));
        taken.insert(path);
    }
    for path in &taken {
        names.extend(read[path].defined.iter().cloned());
    }
    let linking: Vec<String> = read
        .iter()
        .filter(|(_, f)| !f.linked.is_disjoint(&names))
        .map(|(p, _)| p.clone())
        .collect();
    taken.extend(linking);
    taken
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `doc_part_sources.FIXTURE`.
    const FIXTURE: [(&str, &str); 7] = [
        (
            "crates/k/src/lib.rs",
            "pub mod a;\n#[cfg(feature = \"f\")]\npub mod m;\npub mod b;\npub mod c;\npub mod d;\n",
        ),
        (
            "crates/k/src/a.rs",
            "#[cfg(feature = \"f\")]\npub fn gated() {}\npub const fn open() {}\n",
        ),
        ("crates/k/src/m.rs", "pub mod x;\npub struct Inner;\n"),
        ("crates/k/src/m/x.rs", "pub fn deep() {}\n"),
        ("crates/k/src/b.rs", "/// Plain; a; b.\npub fn plain() {}\n"),
        (
            "crates/k/src/c.rs",
            "/// Calls [`crate::b::plain`].\npub fn caller() {}\n",
        ),
        ("crates/k/src/d.rs", "/// Unrelated.\npub fn other() {}\n"),
    ];

    fn pick(changes: &[(&str, &str)], feature: &str) -> BTreeSet<String> {
        let mut texts: BTreeMap<&str, &str> = FIXTURE.iter().copied().collect();
        texts.extend(changes.iter().copied());
        selected(&facts(texts), feature)
            .into_iter()
            .map(|p| p.trim_start_matches("crates/k/src/").to_string())
            .collect()
    }

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    const GATED: [&str; 4] = ["lib.rs", "a.rs", "m.rs", "m/x.rs"];

    fn gated_and(more: &[&str]) -> BTreeSet<String> {
        set(&[&GATED[..], more].concat())
    }

    #[test]
    fn doc_part_sources_reads_the_features_sources_and_its_gated_module() {
        assert_eq!(pick(&[], "f"), gated_and(&[]));
        assert_eq!(
            pick(&[], "g"),
            set(&[]),
            "a feature nothing names reads nothing"
        );
    }

    #[test]
    fn doc_part_sources_follows_a_cfg_moved_onto_another_item() {
        let moved = "#[cfg(feature = \"f\")]\npub fn plain() {}\n";
        assert_eq!(
            pick(&[("crates/k/src/b.rs", moved)], "f"),
            gated_and(&["b.rs", "c.rs"])
        );
    }

    #[test]
    fn doc_part_sources_reads_a_new_link_to_a_gated_item() {
        for text in [
            "/// See [`gated`].\npub fn other() {}\n",
            "/// See [`Inner`](crate::m::Inner).\npub fn other() {}\n",
            "//! [the item]: crate::a::gated\npub fn other() {}\n",
        ] {
            assert_eq!(
                pick(&[("crates/k/src/d.rs", text)], "f"),
                gated_and(&["d.rs"]),
                "{text:?}"
            );
        }
    }

    #[test]
    fn doc_part_sources_reads_a_const_fn_as_its_fn() {
        let read = facts(FIXTURE.iter().copied());
        assert_eq!(read["crates/k/src/a.rs"].defined, set(&["gated", "open"]));
    }
}
