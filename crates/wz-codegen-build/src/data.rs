// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The files of the checkout a test reads while it runs, each named where it is read.
//!
//! A test's compile closure is what rustc read (its dep-info); a file the test opens by path at
//! run time is not in it, so a key of the test made from that closure would not move when the
//! file does. Such a file is a data dependency, as Bazel calls it: the test asks for it here by a
//! literal tree path ([`data`], or [`data_dir`] for a directory, whose listing and contents it
//! may read), and the literal is the declaration the key's reader finds in the source
//! (docs/design/test-fixtures.md, "Runtime reads"). A product of the tree is no data dependency:
//! it is a fixture ([`crate::ensure_fixture`]), keyed by its recipe and inputs.

use std::path::{Component, Path, PathBuf};

use crate::checkout_root;

/// What a declared path names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataKind {
    File,
    Dir,
}

/// The path of the declared tree path `path` in `checkout`, held to being of `kind` there; the
/// reason when it is not a relative path within the checkout or not there as that kind.
pub fn data_in(checkout: &Path, path: &str, kind: DataKind) -> Result<PathBuf, String> {
    let rel = Path::new(path);
    let inside = !path.is_empty() && rel.components().all(|c| matches!(c, Component::Normal(_)));
    if !inside {
        return Err(format!(
            "test data {path:?} is not a path within the checkout: name it from the checkout's \
             root, with no `..`, `.` or leading `/`"
        ));
    }
    let full = checkout.join(rel);
    let (found, what) = match kind {
        DataKind::File => (full.is_file(), "file"),
        DataKind::Dir => (full.is_dir(), "directory"),
    };
    if !found {
        return Err(format!(
            "test data {path:?} is no {what} of the checkout at {}",
            full.display()
        ));
    }
    Ok(full)
}

/// The checkout's file `path` (a tree path, as written in the source), which the calling test
/// reads at run time. Panics, failing the test, when the checkout holds no such file.
pub fn data(path: &'static str) -> PathBuf {
    data_in(&checkout_root(), path, DataKind::File).unwrap_or_else(|why| panic!("{why}"))
}

/// The checkout's directory `path`, whose listing and files the calling test reads at run time.
/// Panics, failing the test, when the checkout holds no such directory.
pub fn data_dir(path: &'static str) -> PathBuf {
    data_in(&checkout_root(), path, DataKind::Dir).unwrap_or_else(|why| panic!("{why}"))
}

#[cfg(test)]
mod tests {
    use super::{data_in, DataKind};
    use crate::ScratchDir;

    #[test]
    fn a_declared_path_resolves_in_the_checkout_as_the_kind_it_is_asked_as() {
        let tree = ScratchDir::new("data-kinds");
        std::fs::create_dir_all(tree.path().join("docs/sub")).unwrap();
        std::fs::write(tree.path().join("docs/a.tsv"), "a\n").unwrap();
        assert_eq!(
            data_in(tree.path(), "docs/a.tsv", DataKind::File),
            Ok(tree.path().join("docs/a.tsv"))
        );
        assert_eq!(
            data_in(tree.path(), "docs/sub", DataKind::Dir),
            Ok(tree.path().join("docs/sub"))
        );
        // Red if a directory passes as a file, or a file as a directory: the key reads a file's
        // contents and a directory's listing, so the kind is part of the declaration.
        assert!(data_in(tree.path(), "docs/sub", DataKind::File).is_err());
        assert!(data_in(tree.path(), "docs/a.tsv", DataKind::Dir).is_err());
        // Red if an absent path resolves: the test would read nothing a key could hold.
        let absent = data_in(tree.path(), "docs/b.tsv", DataKind::File).unwrap_err();
        assert!(absent.contains("docs/b.tsv"), "{absent}");
    }

    #[test]
    fn a_path_that_leaves_the_tree_or_is_not_from_its_root_is_refused() {
        let tree = ScratchDir::new("data-outside");
        std::fs::create_dir_all(tree.path().join("docs")).unwrap();
        // Red if a declaration may name a place no tree path is, which no key reader can follow.
        for path in ["", "/etc/hosts", "../docs", "docs/../docs", "./docs"] {
            let why = data_in(tree.path(), path, DataKind::Dir).unwrap_err();
            assert!(why.contains("within the checkout"), "{path:?}: {why}");
        }
    }
}
