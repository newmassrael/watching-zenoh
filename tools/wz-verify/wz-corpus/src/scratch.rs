// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! Directories of a process's own, and the scratch repositories the tests commit fixtures to
//! (`git_tree.Fixture`).

use std::path::{Path, PathBuf};

use crate::git::{git, git_line};

/// A directory of its own that is removed when dropped.
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> std::io::Result<TempDir> {
        TempDir::within(&std::env::temp_dir(), prefix)
    }

    /// One in `parent`, for what is to stand on the disk `parent` does.
    pub fn within(parent: &Path, prefix: &str) -> std::io::Result<TempDir> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = parent.join(format!(
            "{prefix}{}-{nanos}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&path)?;
        Ok(TempDir { path })
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// A repository in a temporary directory, for the tests (`git_tree.Fixture`).
pub struct Fixture {
    dir: TempDir,
}

impl Fixture {
    pub fn new() -> Fixture {
        let dir = TempDir::new("wz-git-tree-").expect("a temporary directory");
        git(&dir.path, &["init", "-q"]).expect("git init");
        Fixture { dir }
    }

    pub fn root(&self) -> &Path {
        &self.dir.path
    }

    /// The next commit: a file or gitlink given None is removed, any other is written.
    pub fn commit(
        &self,
        files: &[(&str, Option<&str>)],
        gitlinks: &[(&str, Option<&str>)],
    ) -> String {
        let root = self.root();
        for (path, text) in files {
            let target = root.join(path);
            match text {
                None => {
                    git(root, &["rm", "-q", "--cached", "--", path]).expect("git rm");
                    std::fs::remove_file(&target).expect("remove");
                }
                Some(text) => {
                    std::fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
                    std::fs::write(&target, text).expect("write");
                    git(root, &["add", "--", path]).expect("git add");
                }
            }
        }
        for (path, oid) in gitlinks {
            match oid {
                None => git(root, &["update-index", "--force-remove", "--", path]),
                Some(oid) => git(
                    root,
                    &[
                        "update-index",
                        "--add",
                        "--cacheinfo",
                        &format!("160000,{oid},{path}"),
                    ],
                ),
            }
            .expect("update-index");
        }
        git(
            root,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@invalid",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "fixture",
            ],
        )
        .expect("git commit");
        git_line(root, &["rev-parse", "HEAD"]).expect("rev-parse")
    }
}

impl Default for Fixture {
    fn default() -> Self {
        Fixture::new()
    }
}
