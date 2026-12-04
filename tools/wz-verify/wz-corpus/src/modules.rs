// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Which files exist only in a test build: module resolution over the module declarations.
//!
//! `subsystem_spawn_gate.cfg_test_files` resolves a `mod <name>;` beside `lib.rs`, `main.rs`
//! and `mod.rs`, and under `<stem>/` for any other file. Here the declaration is resolved as
//! rustc resolves it: inside an inline module, under that module's directory; through its
//! `#[path]`; and from a crate root other than `lib.rs` and `main.rs` (a binary, a test, a
//! bench, an example, a build script, a fuzz target), beside the root.

use std::collections::BTreeSet;

use crate::syntax::ModDecl;
use crate::tree::{Corpus, Result, SourceFile};

/// The files of `corpus` that only a test build compiles, of those `roots` reach: a module a
/// test-only node of a root declares, and every module such a file declares, transitively, since
/// a module only a test-only file declares is reachable from nothing else.
pub(crate) fn test_only_files(corpus: &Corpus, roots: &[&SourceFile]) -> Result<BTreeSet<String>> {
    let mut frontier = Vec::new();
    for root in roots {
        for decl in root.syntax()?.mod_decls() {
            if decl.test_only {
                frontier.extend(resolve(corpus, root.path(), decl));
            }
        }
    }
    let mut seen = BTreeSet::new();
    while let Some(path) = frontier.pop() {
        if seen.contains(&path) {
            continue;
        }
        let Some(file) = corpus.file(&path) else {
            continue;
        };
        for decl in file.syntax()?.mod_decls() {
            frontier.extend(resolve(corpus, &path, decl));
        }
        seen.insert(path);
    }
    Ok(seen)
}

/// The file of `corpus` a declaration in `declarer` names, if the corpus has it.
pub(crate) fn resolve(corpus: &Corpus, declarer: &str, decl: &ModDecl) -> Option<String> {
    let (parent, file_name) = declarer.rsplit_once('/').unwrap_or(("", declarer));
    let mod_rs = matches!(file_name, "mod.rs" | "lib.rs" | "main.rs");
    // The directory the file's own submodules live in.
    let own = if mod_rs {
        parent.to_string()
    } else {
        declarer.strip_suffix(".rs").unwrap_or(declarer).to_string()
    };
    let exists = |path: String| corpus.file(&path).is_some().then_some(path);
    if let Some(written) = &decl.path {
        let base = if decl.inline.is_empty() {
            parent.to_string()
        } else {
            join(&own, &decl.inline.join("/"))
        };
        return normalize(&join(&base, written)).and_then(exists);
    }
    let candidates = |dir: &str| {
        let dir = join(dir, &decl.inline.join("/"));
        [
            join(&dir, &format!("{}.rs", decl.name)),
            join(&dir, &format!("{}/mod.rs", decl.name)),
        ]
    };
    candidates(&own).into_iter().find_map(exists).or_else(|| {
        // A crate root other than lib.rs and main.rs declares its modules beside itself.
        (!mod_rs)
            .then(|| candidates(parent).into_iter().find_map(exists))
            .flatten()
    })
}

fn join(dir: &str, rest: &str) -> String {
    match (dir.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (_, true) => dir.to_string(),
        _ => format!("{dir}/{rest}"),
    }
}

/// `path` with `.` and `..` taken out; None when it leaves the root or is absolute.
fn normalize(path: &str) -> Option<String> {
    if path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use crate::Corpus;

    fn test_only(files: &[(&str, &str)]) -> Vec<String> {
        let corpus = Corpus::in_memory(files.iter().copied());
        corpus
            .test_only_files("crates")
            .unwrap()
            .iter()
            .cloned()
            .collect()
    }

    #[test]
    fn a_module_only_a_test_declares_is_test_only_and_so_is_what_it_declares() {
        let found = test_only(&[
            (
                "crates/a/src/lib.rs",
                "mod live;\n#[cfg(all(test, feature = \"x\"))]\nmod tests;\n",
            ),
            ("crates/a/src/live.rs", "#[cfg(test)]\nmod live_tests;\n"),
            ("crates/a/src/live/live_tests.rs", "fn t() {}\n"),
            ("crates/a/src/tests.rs", "mod helper;\n"),
            ("crates/a/src/tests/helper/mod.rs", "fn h() {}\n"),
        ]);
        assert_eq!(
            found,
            [
                "crates/a/src/live/live_tests.rs",
                "crates/a/src/tests.rs",
                "crates/a/src/tests/helper/mod.rs"
            ]
        );
    }

    #[test]
    fn a_production_module_is_not_test_only() {
        let found = test_only(&[
            (
                "crates/a/src/lib.rs",
                "mod live;\n#[cfg(not(test))]\nmod other;\n",
            ),
            ("crates/a/src/live.rs", "fn f() {}\n"),
            ("crates/a/src/other.rs", "fn f() {}\n"),
        ]);
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_declaration_inside_a_test_module_or_through_a_path_resolves_as_rustc_does() {
        let found = test_only(&[
            (
                "crates/a/src/lib.rs",
                "#[cfg(test)]\nmod tests {\n    mod nested;\n}\n\
                 #[cfg(test)]\n#[path = \"../fixtures/shared.rs\"]\nmod shared;\n",
            ),
            ("crates/a/src/tests/nested.rs", "fn n() {}\n"),
            ("crates/a/fixtures/shared.rs", "fn s() {}\n"),
        ]);
        assert_eq!(
            found,
            [
                "crates/a/fixtures/shared.rs",
                "crates/a/src/tests/nested.rs"
            ]
        );
    }

    #[test]
    fn a_crate_root_that_is_not_lib_or_main_declares_beside_itself() {
        let found = test_only(&[
            ("crates/a/src/bin/tool.rs", "#[cfg(test)]\nmod checks;\n"),
            ("crates/a/src/bin/checks.rs", "fn c() {}\n"),
        ]);
        assert_eq!(found, ["crates/a/src/bin/checks.rs"]);
    }
}
