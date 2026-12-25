// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The test source files of a crate, wherever the crate keeps them: the port of
//! `scripts/lib/test_sources.py`.
//!
//! A crate's integration tests are `tests/<name>.rs`, one executable each, or, once merged,
//! `tests/<target>/files/<name>.rs`, modules of one executable (`tests/<target>/main.rs` its
//! root and `tests/<target>/files/mod.rs` the list of its modules, neither a test file). A file
//! keeps its stem across the move, which is its name in `--test <name>` and in every table the
//! gates keep. The gates that read the sources of the tests ask this module, so they read the
//! same files in either layout.
//!
//! Every path here is relative to the root of the corpus and `/`-separated, where the Python's
//! are `pathlib` paths, usually under the checkout; a caller that printed an absolute path joins
//! the root itself. A sort the Python keys by `str(path)` sorts the same here, the common root
//! dropped from both sides.
//!
//! Differences:
//! 1. The files are the corpus's (tracked, and untracked but not ignored), where the Python walks
//!    the disk: an ignored file is a test source there and none here. A directory is one that
//!    holds a file of the corpus, so an empty directory is none here either; it holds no test
//!    source in either reading.
//! 2. [`require`] hands its refusal back, where the Python raises `SystemExit` with it (printed
//!    on stderr, exit 1); the caller prints it the same way.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{glob_regex, Corpus};

/// A module of a merged target, and the directory and file name it had as a plain test.
static MERGED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^(crates/[^/]+/tests)/[^/]+/files/([^/]+\.rs)$",
        pyre::NONE,
    )
});

/// A plain test file's path: its directory and its stem.
static PLAIN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(crates/[^/]+/tests)/([^/]+)\.rs$", pyre::NONE));

/// The last component of `path` (`Path.name`).
pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `Path.stem`: the name without its last suffix; a name whose only dot leads it, or ends it,
/// has none.
pub fn stem(path: &str) -> &str {
    let name = name(path);
    match name.rfind('.') {
        Some(i) if i > 0 && i < name.len() - 1 => &name[..i],
        _ => name,
    }
}

/// `str(Path(path).parent)` of a relative path: `.` for a file at the top.
fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or(".", |(dir, _)| dir)
}

/// Whether `name` matches `*.rs`.
fn is_rs(name: &str) -> bool {
    name.ends_with(".rs")
}

/// The test sources under `tests_dir`: its own `*.rs` and the `files/*.rs` of each merged
/// target (a directory with a `main.rs` and a `files/` folder), without the root and the list,
/// sorted by stem (then path). A directory the corpus has no file under holds none.
pub fn files(corpus: &Corpus, tests_dir: &str) -> Vec<String> {
    let prefix = format!("{}/", tests_dir.trim_end_matches('/'));
    let mut found: Vec<String> = Vec::new();
    let globs = ["*.rs", "*/files/*.rs"].map(|own| format!("{prefix}{own}"));
    for file in corpus.files_in(&globs) {
        let Some(rest) = file.path().strip_prefix(&prefix) else {
            continue;
        };
        let parts: Vec<&str> = rest.split('/').collect();
        let keep = match parts.as_slice() {
            [own] => is_rs(own),
            [target, "files", module] => {
                is_rs(module)
                    && *module != "mod.rs"
                    && corpus.file(&format!("{prefix}{target}/main.rs")).is_some()
            }
            _ => false,
        };
        if keep {
            found.push(file.path().to_string());
        }
    }
    found.sort_by(|a, b| (stem(a), a.as_str()).cmp(&(stem(b), b.as_str())));
    found
}

/// Sorted as the Python sorts a population of several test directories: by the directory above
/// the file's, then by stem, then by path.
fn sort_by_crate(found: &mut [String]) {
    found.sort_by(|a, b| {
        (parent(parent(a)), stem(a), a.as_str()).cmp(&(parent(parent(b)), stem(b), b.as_str()))
    });
}

/// The test sources of every crate under `crates/` (a crate is a folder holding `tests/`).
pub fn workspace_files(corpus: &Corpus) -> Vec<String> {
    let crates: BTreeSet<&str> = corpus
        .files_in(&["crates/*/tests/**/*.rs"])
        .filter_map(|file| {
            let rest = file.path().strip_prefix("crates/")?;
            let (krate, below) = rest.split_once('/')?;
            (!below.is_empty()).then_some(krate)
        })
        .collect();
    let mut found: Vec<String> = crates
        .into_iter()
        .flat_map(|krate| files(corpus, &format!("crates/{krate}/tests")))
        .collect();
    sort_by_crate(&mut found);
    found
}

/// What libtest puts before a test's own name in the file at `rel_posix`: `files::<stem>::` for a
/// module of a merged target, nothing for a file of its own (`WZ_TEST_PREFIX` of
/// `scripts/lib/test_target.sh`). A `--skip` or a sweep's filter is matched against the whole
/// name, so a word of the file's name selects or skips every test in it.
pub fn libtest_prefix(rel_posix: &str) -> String {
    if MERGED.search(rel_posix).is_some() {
        format!("files::{}::", stem(rel_posix))
    } else {
        String::new()
    }
}

/// The path a test file had as `tests/<name>.rs`, for a path in either layout: a table that keys
/// a file by path (a baseline, an allowlist) keeps its key when the file is merged.
pub fn canonical(rel_posix: &str) -> String {
    match MERGED.match_(rel_posix) {
        Some(m) => format!("{}/{}", m.g(1), m.g(2)),
        None => rel_posix.to_string(),
    }
}

/// The test sources of every directory `tests_glob` names (`crates/**/tests`, as
/// `Path.glob` reads it), each read as [`files`] reads one. An error is a pattern
/// [`glob_regex`] refuses.
pub fn under(corpus: &Corpus, tests_glob: &str) -> Result<Vec<String>, String> {
    let pattern = glob_regex(tests_glob)?;
    let directories: BTreeSet<&str> = corpus
        .files_in(&[format!("{tests_glob}/**/*.rs")])
        .flat_map(|file| {
            let path = file.path();
            path.match_indices('/').map(move |(at, _)| &path[..at])
        })
        .collect();
    let mut found: Vec<String> = directories
        .into_iter()
        .filter(|dir| pattern.fullmatch(dir).is_some())
        .flat_map(|dir| files(corpus, dir))
        .collect();
    sort_by_crate(&mut found);
    Ok(found)
}

/// The `git ls-files` pathspecs that list the test sources of `krate` in either layout.
pub fn tracked_pathspecs(krate: &str) -> [String; 2] {
    [
        format!("crates/{krate}/tests/*.rs"),
        format!("crates/{krate}/tests/*/files/*.rs"),
    ]
}

/// The file a table names by the path `rel_posix`, in either layout: the path itself when it is a
/// file, and for a `crates/<c>/tests/<name>.rs` that has been merged the module
/// `tests/<target>/files/<name>.rs`. None when neither is there.
pub fn resolve(corpus: &Corpus, rel_posix: &str) -> Option<String> {
    if corpus.file(rel_posix).is_some() {
        return Some(rel_posix.to_string());
    }
    let m = PLAIN.match_(rel_posix)?;
    locate(corpus, m.g(1), m.g(2))
}

/// The path of the test file called `stem` under `tests_dir`, in whichever layout the crate is
/// in.
pub fn locate(corpus: &Corpus, tests_dir: &str, wanted: &str) -> Option<String> {
    let direct = format!("{}/{wanted}.rs", tests_dir.trim_end_matches('/'));
    if corpus.file(&direct).is_some() {
        return Some(direct);
    }
    files(corpus, tests_dir)
        .into_iter()
        .find(|path| stem(path) == wanted)
}

/// [`files`], or the refusal of an empty population: a population of zero is a failure, not a
/// pass. The directory is named under the corpus's root, as the Python's callers name it under
/// the checkout.
pub fn require(corpus: &Corpus, tests_dir: &str, what: &str) -> Result<Vec<String>, String> {
    let found = files(corpus, tests_dir);
    if found.is_empty() {
        let shown = match corpus.root() {
            Some(root) => root.join(tests_dir).display().to_string(),
            None => tests_dir.to_string(),
        };
        return Err(format!(
            "{what}: {shown} holds no test source (not even a merged target)"
        ));
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::{
        canonical, files, libtest_prefix, locate, require, resolve, stem, tracked_pathspecs, under,
        workspace_files,
    };
    use wz_corpus::Corpus;

    fn layouts() -> Corpus {
        Corpus::in_memory([
            ("t/tests/plain.rs", ""),
            ("t/tests/it/main.rs", "mod files;\n"),
            ("t/tests/it/files/mod.rs", "mod b;\n"),
            ("t/tests/it/files/b.rs", ""),
            ("t/tests/it/files/a.rs", ""),
            ("t/tests/other/stray.rs", ""),
        ])
    }

    fn root() -> Corpus {
        Corpus::in_memory([
            ("crates/c/tests/it/main.rs", ""),
            ("crates/c/tests/it/files/m.rs", ""),
            ("crates/c/tests/p.rs", ""),
            ("crates/c/src/x.rs", ""),
            ("crates/d/tests/z.rs", ""),
            ("crates/d/nested/tests/n.rs", ""),
        ])
    }

    #[test]
    fn test_sources_reads_both_layouts_sorted_by_stem() {
        let stems: Vec<String> = files(&layouts(), "t/tests")
            .iter()
            .map(|p| stem(p).to_string())
            .collect();
        assert_eq!(stems, ["a", "b", "plain"]);
        assert!(!stems.iter().any(|s| s == "main" || s == "mod"));
        assert!(!stems.iter().any(|s| s == "stray"));
        assert_eq!(files(&layouts(), "t/tests/"), files(&layouts(), "t/tests"));
    }

    #[test]
    fn test_sources_locates_a_file_in_either_layout() {
        let corpus = layouts();
        assert_eq!(
            locate(&corpus, "t/tests", "b").as_deref(),
            Some("t/tests/it/files/b.rs")
        );
        assert_eq!(
            locate(&corpus, "t/tests", "plain").as_deref(),
            Some("t/tests/plain.rs")
        );
        assert_eq!(locate(&corpus, "t/tests", "nope"), None);
    }

    #[test]
    fn test_sources_resolves_a_cited_path_in_either_layout() {
        let corpus = root();
        assert_eq!(
            resolve(&corpus, "crates/c/tests/m.rs").as_deref(),
            Some("crates/c/tests/it/files/m.rs")
        );
        assert_eq!(
            resolve(&corpus, "crates/c/tests/p.rs").as_deref(),
            Some("crates/c/tests/p.rs")
        );
        assert_eq!(resolve(&corpus, "crates/c/tests/zz.rs"), None);
        assert_eq!(resolve(&corpus, "crates/c/src/y.rs"), None);
        assert_eq!(
            resolve(&corpus, "crates/c/src/x.rs").as_deref(),
            Some("crates/c/src/x.rs")
        );
    }

    #[test]
    fn test_sources_reads_a_missing_directory_as_empty_and_require_refuses_it() {
        assert_eq!(files(&layouts(), "absent"), Vec::<String>::new());
        assert_eq!(
            require(&layouts(), "absent", "the corpus").unwrap_err(),
            "the corpus: absent holds no test source (not even a merged target)"
        );
        assert_eq!(require(&layouts(), "t/tests", "x").unwrap().len(), 3);
    }

    #[test]
    fn test_sources_keys_a_merged_path_by_its_old_path() {
        assert_eq!(
            canonical("crates/c/tests/it/files/a.rs"),
            "crates/c/tests/a.rs"
        );
        assert_eq!(
            canonical("crates/c/tests/it_x/files/a.rs"),
            "crates/c/tests/a.rs"
        );
        assert_eq!(canonical("crates/c/tests/a.rs"), "crates/c/tests/a.rs");
        assert_eq!(canonical("crates/c/src/a.rs"), "crates/c/src/a.rs");
    }

    /// Red if a merged module's tests are named without the module path libtest gives them.
    #[test]
    fn test_sources_names_a_merged_modules_tests_as_libtest_does() {
        assert_eq!(
            libtest_prefix("crates/c/tests/it/files/a_b.rs"),
            "files::a_b::"
        );
        assert_eq!(libtest_prefix("crates/c/tests/a_b.rs"), "");
    }

    #[test]
    fn test_sources_walks_every_crate_and_every_globbed_directory() {
        let corpus = root();
        assert_eq!(
            workspace_files(&corpus),
            [
                "crates/c/tests/p.rs",
                "crates/c/tests/it/files/m.rs",
                "crates/d/tests/z.rs"
            ]
        );
        assert_eq!(
            under(&corpus, "crates/**/tests").unwrap(),
            [
                "crates/c/tests/p.rs",
                "crates/c/tests/it/files/m.rs",
                "crates/d/tests/z.rs",
                "crates/d/nested/tests/n.rs"
            ]
        );
        assert_eq!(
            tracked_pathspecs("c"),
            ["crates/c/tests/*.rs", "crates/c/tests/*/files/*.rs"]
        );
        assert_eq!(stem(".rs"), ".rs");
        assert_eq!(stem("a.b.rs"), "a.b");
    }
}
