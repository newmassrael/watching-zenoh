// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The long version a plugin states, made as upstream's plugins make theirs.
//!
//! Upstream's plugins state `plugin_long_version!()`, which is
//! `git_version!(prefix = "v", cargo_prefix = "v")` (`plugins/zenoh-plugin-trait/src/plugin.rs` @
//! `macro_rules! plugin_long_version`): `v` and what `git describe --always --dirty=-modified`
//! answers of the crate's directory, or `v` and the crate's version where git cannot answer
//! (git-version-macro 0.3.9, `git_version_impl`). A build script asks the same question here, as
//! `crates/wz-zenoh/build.rs` does for `GIT_VERSION`, so that no crate joins the graph for it.
//!
//! A tree with no `.git` above it has no history to ask, and git is not run there: a hermetic build
//! (`deploy/offline-build.json`) holds `git` as a stub that fails the build when it is called. The
//! answer there is the one upstream's macro gives a build with no git, the crate's version.
//!
//! A build that has a history and is not of it says so by `WZ_SOURCE_COMMIT=release`, the word by
//! which `crates/wz-zenoh/build.rs` names a build of no commit: git is neither asked nor watched, so
//! a build of the same sources at another commit is the same build. A commit in that variable is no
//! answer here: `git describe` abbreviates one by what the repository holds.

use std::path::Path;
use std::process::Command;

/// The variable a crate reads its long version from (`env!`), which
/// [`emit_plugin_long_version`] hands rustc.
pub const PLUGIN_LONG_VERSION_ENV: &str = "WZ_PLUGIN_LONG_VERSION";

/// The variable a build is told its commit by, and the answer that says it is of none.
const SOURCE_COMMIT: &str = "WZ_SOURCE_COMMIT";
const NO_COMMIT: &str = "release";

/// The arguments upstream's macro asks `git describe` with, its default.
const DESCRIBE: [&str; 3] = ["describe", "--always", "--dirty=-modified"];

/// The long version of a crate of version `cargo_version`, given what `git describe` answered of
/// it, `None` where git could not answer.
fn plugin_long_version(describe: Option<&str>, cargo_version: &str) -> String {
    format!("v{}", describe.unwrap_or(cargo_version))
}

/// Whether `dir` or a directory above it holds a `.git`, a directory or a worktree's file.
fn has_history(dir: &Path) -> bool {
    dir.ancestors().any(|d| d.join(".git").exists())
}

/// Whether git is asked of `dir`, the build told `given` as its commit.
fn asks_git(given: Option<&std::ffi::OsStr>, dir: &Path) -> bool {
    given.is_none_or(|commit| commit != NO_COMMIT) && has_history(dir)
}

/// What `git describe` answers of `dir`, without its trailing newline, or `None` where it fails,
/// as the macro reads it.
fn describe(dir: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(DESCRIBE)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    Some(text.strip_suffix('\n').unwrap_or(&text).to_owned())
}

/// The path git keeps `name` of the repository around `dir` at (`git rev-parse --git-path`), when
/// it exists.
fn git_path(dir: &Path, name: &str) -> Option<std::path::PathBuf> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["rev-parse", "--git-path", name])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let path = dir.join(String::from_utf8(out.stdout).ok()?.trim());
    path.exists().then_some(path)
}

/// Hand rustc the calling crate's long version as [`PLUGIN_LONG_VERSION_ENV`], from a build script.
///
/// The script is run again when HEAD moves or the index changes, the two files upstream's macro
/// makes the crate depend on (`logs/HEAD` and `index` of the git directory), unless the build is
/// told it is of no commit.
///
/// # Panics
///
/// Outside a build script: cargo sets `CARGO_MANIFEST_DIR` and `CARGO_PKG_VERSION` there.
pub fn emit_plugin_long_version() {
    let dir = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR");
    let dir = Path::new(&dir);
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets CARGO_PKG_VERSION");
    println!("cargo:rerun-if-env-changed={SOURCE_COMMIT}");
    let given = std::env::var_os(SOURCE_COMMIT);
    let answer = asks_git(given.as_deref(), dir)
        .then(|| describe(dir))
        .flatten();
    if answer.is_some() {
        for name in ["logs/HEAD", "index"] {
            if let Some(path) = git_path(dir, name) {
                println!("cargo:rerun-if-changed={}", path.display());
            }
        }
    }
    println!(
        "cargo:rustc-env={PLUGIN_LONG_VERSION_ENV}={}",
        plugin_long_version(answer.as_deref(), &version)
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_long_version_is_v_and_the_answer_of_git_or_the_crates_version() {
        assert_eq!(
            plugin_long_version(Some("36034a374a-modified"), "0.1.0"),
            "v36034a374a-modified"
        );
        assert_eq!(
            plugin_long_version(Some("1.2.0-3-gabc"), "0.1.0"),
            "v1.2.0-3-gabc"
        );
        assert_eq!(plugin_long_version(None, "0.1.0"), "v0.1.0");
    }

    #[test]
    fn a_build_told_it_is_of_no_commit_asks_git_nothing() {
        let tree = tempfile::tempdir().expect("a directory");
        std::fs::write(tree.path().join(".git"), "gitdir: elsewhere\n").expect("a worktree's file");
        let commit = "0123456789012345678901234567890123456789";
        assert!(asks_git(None, tree.path()), "told nothing");
        assert!(
            asks_git(Some(commit.as_ref()), tree.path()),
            "told a commit"
        );
        assert!(
            !asks_git(Some("release".as_ref()), tree.path()),
            "told none"
        );
    }

    #[test]
    fn a_tree_has_history_where_a_git_entry_is_at_it_or_above_it() {
        let tree = tempfile::tempdir().expect("a directory");
        let inner = tree.path().join("crates/a");
        std::fs::create_dir_all(&inner).expect("the crate's directory");
        // The temporary directory may itself lie in a checkout; with no `.git` of its own, the
        // tree has history exactly when what is around it has.
        let around = tree.path().parent().is_some_and(has_history);
        assert_eq!(has_history(&inner), around, "no .git of its own");
        std::fs::write(tree.path().join(".git"), "gitdir: elsewhere\n").expect("a worktree's file");
        assert!(has_history(&inner), "a worktree's .git file above it");
        assert!(has_history(tree.path()), "a .git at it");
    }
}
