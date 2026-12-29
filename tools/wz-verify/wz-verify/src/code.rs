// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which sources decide what a gate says. What a gate said is kept by them (`kept.rs`,
//! `counts.rs`), so a change of one gate is no reason to ask the others the same content again.
//!
//! `build.rs` asks this of the sources it builds and writes each gate's digest into the binary. It
//! reads words and no paths, so what it finds is never less than what the gate uses: a gate has its
//! own file, every file here that is no gate's, and each gate and each crate beside this one whose
//! name stands in the code of a file it has.

use std::collections::{BTreeMap, BTreeSet};

const HERE: &str = "wz-verify/";
const GATES: &str = "wz-verify/src/gates/";
/// What handles the list of all gates and makes nothing a gate says: who hands a gate its turn, and
/// who writes the list. What they name is no gate's.
const LISTS: [&str; 3] = [
    "wz-verify/src/main.rs",
    "wz-verify/build.rs",
    "wz-verify/src/code.rs",
];

const READER: &str = "wz-corpus/";

/// The paths of `sources` that decide what the grammar reads of a file (`wz_corpus::readings`): the
/// crate that reads it, and what every build of the workspace reads.
pub fn of_reader(sources: &BTreeMap<String, String>) -> BTreeSet<String> {
    let of_no_crate = |path: &&String| !path.contains('/') || path.starts_with('.');
    let paths = sources.keys();
    paths
        .filter(|path| path.starts_with(READER) || of_no_crate(path))
        .cloned()
        .collect()
}

/// By each gate's name, the paths of `sources` that decide what it says. `sources` holds the texts
/// by their paths in the workspace: each file of its crates, and what the build reads beside them.
pub fn of_gates(sources: &BTreeMap<String, String>) -> BTreeMap<String, BTreeSet<String>> {
    let mut gates: BTreeMap<&str, &str> = BTreeMap::new();
    let mut crates: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let mut shared: Vec<&str> = Vec::new();
    for path in sources.keys() {
        let gate = path
            .strip_prefix(GATES)
            .and_then(|name| name.strip_suffix(".rs"));
        match (gate, path.split_once('/')) {
            (Some(name), _) => {
                gates.insert(name, path);
            }
            (None, Some((dir, _))) if !path.starts_with(HERE) && !dir.starts_with('.') => {
                crates.entry(dir.replace('-', "_")).or_default().push(path);
            }
            _ => shared.push(path),
        }
    }
    let mut used: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (path, text) in sources {
        let words = words_of(text);
        let every =
            words.contains("gates") && words.contains("ALL") && !LISTS.contains(&path.as_str());
        let named = gates
            .iter()
            .filter(|(name, _)| path.starts_with(HERE) && (every || words.contains(**name)))
            .map(|(_, path)| *path);
        let linked = crates
            .iter()
            .filter(|(name, _)| words.contains(name.as_str()))
            .flat_map(|(_, paths)| paths.iter().copied());
        used.insert(path, named.chain(linked).collect());
    }
    gates
        .iter()
        .map(|(name, path)| {
            let mut has: BTreeSet<&str> = BTreeSet::new();
            let mut todo: Vec<&str> = shared.clone();
            todo.push(path);
            while let Some(at) = todo.pop() {
                if has.insert(at) {
                    todo.extend(&used[at]);
                }
            }
            (
                name.to_string(),
                has.into_iter().map(String::from).collect(),
            )
        })
        .collect()
}

/// The words of the code of `text`: those of no comment line and of no test module, which no binary
/// that keeps anything holds. A module that seems to end early only leaves more words.
fn words_of(text: &str) -> BTreeSet<&str> {
    let mut words = BTreeSet::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line == "#[cfg(test)]" && lines.peek() == Some(&"mod tests {") {
            lines
                .by_ref()
                .take_while(|line| *line != "}")
                .for_each(drop);
            continue;
        }
        if !line.trim_start().starts_with("//") {
            words.extend(line.split(|c: char| !c.is_alphanumeric() && c != '_'));
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::{of_gates, of_reader};
    use std::collections::{BTreeMap, BTreeSet};

    /// A small workspace with `moved` laid on it.
    fn workspace(moved: &[(&str, &str)]) -> BTreeMap<String, String> {
        let files = [
            ("Cargo.lock", ""),
            (".cargo/config.toml", ""),
            ("wz-corpus/src/lib.rs", "pub fn a() {}"),
            ("wz-linked/Cargo.toml", ""),
            (
                "wz-linked/src/lib.rs",
                "use wz_corpus::a; // b_gate\nfn c_gate() {}",
            ),
            ("wz-verify/src/main.rs", "gates::ALL"),
            ("wz-verify/build.rs", "gates ALL"),
            ("wz-verify/src/gate.rs", "use wz_corpus::a;"),
            ("wz-verify/src/gates/a_gate.rs", "use super::b_gate::f;"),
            ("wz-verify/src/gates/b_gate.rs", "// c_gate\n    /// c_gate"),
            ("wz-verify/src/gates/c_gate.rs", "x(); // of its own"),
        ];
        let laid = files.iter().chain(moved);
        laid.map(|(path, text)| (path.to_string(), text.to_string()))
            .collect()
    }

    /// The sources of `gate` in [`workspace`].
    fn has(gate: &str, moved: &[(&str, &str)]) -> BTreeSet<String> {
        of_gates(&workspace(moved))
            .remove(gate)
            .expect("a gate of the workspace")
            .into_iter()
            .map(|path| path.replace("wz-verify/src/", ""))
            .collect()
    }

    const SHARED: [&str; 6] = [
        ".cargo/config.toml",
        "Cargo.lock",
        "gate.rs",
        "main.rs",
        "wz-verify/build.rs",
        "wz-corpus/src/lib.rs",
    ];

    fn shared_and(more: &[&str]) -> BTreeSet<String> {
        SHARED.iter().chain(more).map(|p| p.to_string()).collect()
    }

    #[test]
    fn the_reader_is_its_crate_and_what_every_build_reads() {
        // Red when a gate's change makes every file be parsed again, or the reader's own does not.
        let want = [".cargo/config.toml", "Cargo.lock", "wz-corpus/src/lib.rs"];
        assert_eq!(
            of_reader(&workspace(&[])),
            BTreeSet::from(want.map(String::from))
        );
    }

    #[test]
    fn a_gate_has_its_file_the_shared_ones_and_what_its_code_names() {
        // Red when a gate that no file of it names is one of its sources, so its change asks it again.
        assert_eq!(has("c_gate", &[]), shared_and(&["gates/c_gate.rs"]));
        assert_eq!(has("b_gate", &[]), shared_and(&["gates/b_gate.rs"]));
        // Red when a gate whose code calls another is told as it was once that one moved.
        assert_eq!(
            has("a_gate", &[]),
            shared_and(&["gates/a_gate.rs", "gates/b_gate.rs"])
        );
        let further = ("wz-verify/src/gates/b_gate.rs", "use crate::gates::c_gate;");
        assert_eq!(
            has("a_gate", &[further]),
            shared_and(&["gates/a_gate.rs", "gates/b_gate.rs", "gates/c_gate.rs"])
        );
    }

    #[test]
    fn a_gate_a_shared_file_names_is_every_gates() {
        let every = shared_and(&["gates/b_gate.rs", "gates/c_gate.rs"]);
        let names = (
            "wz-verify/src/gate.rs",
            "use wz_corpus::a;\ngates::c_gate::f();",
        );
        assert_eq!(has("b_gate", &[names]), every);
        // Red when what only a test module names counts, or what stands after one does not.
        let tested = "use wz_corpus::a;\n#[cfg(test)]\nmod tests {\n    c_gate();\n}\n";
        let only = ("wz-verify/src/gate.rs", tested);
        assert_eq!(has("b_gate", &[only]), shared_and(&["gates/b_gate.rs"]));
        let after = format!("{tested}fn f() {{ c_gate() }}\n");
        assert_eq!(has("b_gate", &[("wz-verify/src/gate.rs", &after)]), every);
    }

    #[test]
    fn a_gate_that_asks_every_gate_has_them_all_and_one_that_links_a_crate_has_its_files() {
        let asks = ("wz-verify/src/gates/b_gate.rs", "crate::gates::ALL.iter()");
        assert_eq!(
            has("b_gate", &[asks]),
            shared_and(&["gates/a_gate.rs", "gates/b_gate.rs", "gates/c_gate.rs"])
        );
        // Red when a gate that uses a crate has not each file of it.
        let links = ("wz-verify/src/gates/c_gate.rs", "wz_linked::f()");
        assert_eq!(
            has("c_gate", &[links]),
            shared_and(&[
                "gates/c_gate.rs",
                "wz-linked/Cargo.toml",
                "wz-linked/src/lib.rs"
            ])
        );
    }
}
