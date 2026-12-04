// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! A commit's tree, read from git's objects (`scripts/lib/git_tree.py`): the path table of
//! `ls-tree -r`, and each blob by its id. The blob id is the content's digest, so nothing here
//! hashes a file; blobs are read through one `git cat-file --batch` per tree.

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use indexmap::IndexMap;

use crate::error::Error;
use crate::pyre::{self, Re};

/// The variables git reads to find a repository, an index or an object store.
const LOCATING: [&str; 10] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
    "GIT_CEILING_DIRECTORIES",
    "GIT_DISCOVERY_ACROSS_FILESYSTEM",
];

fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    for key in LOCATING {
        cmd.env_remove(key);
    }
    cmd
}

/// `git -C root args...`'s stdout, or the GitError `git_tree.git` raises.
pub fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, Error> {
    let done = command(root, args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            Error::Git(format!(
                "git {} in {} failed (rc=None): {e}",
                args.join(" "),
                root.display()
            ))
        })?;
    if !done.status.success() {
        let said = crate::py::strip(&crate::py::decode_replace(&done.stderr)).to_string();
        let rc = done
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-1".into());
        return Err(Error::Git(format!(
            "git {} in {} failed (rc={rc}): {said}",
            args.join(" "),
            root.display()
        )));
    }
    Ok(done.stdout)
}

/// `git(...).decode().strip()`.
pub fn git_line(root: &Path, args: &[&str]) -> Result<String, Error> {
    Ok(crate::py::strip(&crate::py::decode_replace(&git(root, args)?)).to_string())
}

/// One entry of the path table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub mode: String,
    /// "blob", or "commit" for a submodule gitlink
    pub kind: &'static str,
    pub oid: String,
}

/// The regular expression a declaration glob matches a whole path with (`glob_regex`).
pub fn glob_regex(pattern: &str) -> Result<Re, String> {
    if pattern.is_empty()
        || pattern.starts_with('/')
        || pattern.contains('\\')
        || pattern.contains("//")
    {
        return Err(format!(
            "glob {}: a pattern is a non-empty path relative to the root",
            crate::py::py_repr_str(pattern)
        ));
    }
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&['*', '*', '/']) {
            out.push_str("(?:[^/]+/)*");
            i += 3;
        } else if chars[i..].starts_with(&['*', '*']) {
            out.push_str(".*");
            i += 2;
        } else if chars[i] == '*' {
            out.push_str("[^/]*");
            i += 1;
        } else if chars[i] == '?' {
            out.push_str("[^/]");
            i += 1;
        } else {
            out.push_str(&pyre::escape(&chars[i].to_string()));
            i += 1;
        }
    }
    Ok(Re::new(&out, pyre::NONE))
}

/// The bytes of blobs, read through one `git cat-file --batch`.
struct Batch {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Batch {
    fn open(root: &Path) -> Result<Batch, Error> {
        let mut child = command(root, &["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::Git(format!(
                    "git cat-file --batch in {} failed: {e}",
                    root.display()
                ))
            })?;
        let stdin = child.stdin.take().expect("piped");
        let stdout = BufReader::new(child.stdout.take().expect("piped"));
        Ok(Batch {
            child,
            stdin,
            stdout,
        })
    }

    fn read(&mut self, oid: &str) -> std::io::Result<Option<Vec<u8>>> {
        writeln!(self.stdin, "{oid}")?;
        self.stdin.flush()?;
        let mut header = String::new();
        self.stdout.read_line(&mut header)?;
        let fields: Vec<&str> = header.split_whitespace().collect();
        if fields.len() != 3 {
            return Ok(None);
        }
        let size: usize = fields[2].parse().unwrap_or(0);
        let mut data = vec![0u8; size + 1];
        self.stdout.read_exact(&mut data)?;
        data.truncate(size);
        Ok(Some(data))
    }
}

impl Drop for Batch {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The tree of one commit.
pub struct GitTree {
    pub root: PathBuf,
    pub commit: String,
    pub tree: String,
    /// every blob and gitlink of the tree, in `ls-tree`'s order
    pub entries: IndexMap<String, Entry>,
    blobs: RefCell<HashMap<String, Vec<u8>>>,
    batch: RefCell<Option<Batch>>,
}

/// `ls-tree -r -z` records as entries.
fn ls(raw: &[u8]) -> IndexMap<String, Entry> {
    let mut out = IndexMap::new();
    for record in raw.split(|b| *b == 0) {
        if record.is_empty() {
            continue;
        }
        let Some(tab) = record.iter().position(|b| *b == b'\t') else {
            continue;
        };
        let meta = String::from_utf8_lossy(&record[..tab]).into_owned();
        let path = String::from_utf8_lossy(&record[tab + 1..]).into_owned();
        let fields: Vec<&str> = meta.split_whitespace().collect();
        let mode = fields[0].to_string();
        let oid = if matches!(fields[1], "blob" | "commit" | "tree") {
            fields[2]
        } else {
            fields[1]
        };
        let kind = if mode == "160000" { "commit" } else { "blob" };
        out.insert(
            path,
            Entry {
                mode,
                kind,
                oid: oid.to_string(),
            },
        );
    }
    out
}

impl GitTree {
    pub fn new(root: &Path, rev: &str) -> Result<GitTree, Error> {
        let commit = git_line(
            root,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("{rev}^{{commit}}"),
            ],
        )?;
        let tree = git_line(root, &["rev-parse", &format!("{commit}^{{tree}}")])?;
        let entries = ls(&git(
            root,
            &["ls-tree", "-r", "-z", "--full-tree", &commit],
        )?);
        Ok(GitTree {
            root: root.to_path_buf(),
            commit,
            tree,
            entries,
            blobs: RefCell::new(HashMap::new()),
            batch: RefCell::new(None),
        })
    }

    /// The blob's bytes, or None for a path that is no blob of the tree.
    pub fn read(&self, path: &str) -> Result<Option<Vec<u8>>, Error> {
        let Some(entry) = self.entries.get(path) else {
            return Ok(None);
        };
        if entry.kind != "blob" {
            return Ok(None);
        }
        if let Some(data) = self.blobs.borrow().get(&entry.oid) {
            return Ok(Some(data.clone()));
        }
        let mut batch = self.batch.borrow_mut();
        if batch.is_none() {
            *batch = Some(Batch::open(&self.root)?);
        }
        let got = batch.as_mut().expect("opened").read(&entry.oid);
        let data = match got {
            Ok(Some(data)) => data,
            _ => {
                *batch = None;
                git(&self.root, &["cat-file", "blob", &entry.oid])?
            }
        };
        self.blobs
            .borrow_mut()
            .insert(entry.oid.clone(), data.clone());
        Ok(Some(data))
    }

    /// The blob decoded as UTF-8 with replacement.
    pub fn text(&self, path: &str) -> Result<Option<String>, Error> {
        Ok(self.read(path)?.map(|d| crate::py::decode_replace(&d)))
    }

    /// The sorted paths `pattern` matches.
    pub fn glob(&self, pattern: &str) -> Result<Vec<String>, String> {
        let rx = glob_regex(pattern)?;
        let mut out: Vec<String> = self
            .entries
            .keys()
            .filter(|p| rx.fullmatch(p).is_some())
            .cloned()
            .collect();
        out.sort();
        Ok(out)
    }

    /// Every path below `directory` ("" is the root), sorted.
    pub fn under(&self, directory: &str) -> Vec<String> {
        let mut out: Vec<String> = if directory.is_empty() {
            self.entries.keys().cloned().collect()
        } else {
            let prefix = format!("{}/", directory.trim_end_matches('/'));
            self.entries
                .keys()
                .filter(|p| p.starts_with(&prefix))
                .cloned()
                .collect()
        };
        out.sort();
        out
    }

    /// `{path: commit}` of every submodule gitlink, in the table's order.
    pub fn gitlinks(&self) -> IndexMap<String, String> {
        self.entries
            .iter()
            .filter(|(_, e)| e.kind == "commit")
            .map(|(p, e)| (p.clone(), e.oid.clone()))
            .collect()
    }
}

/// A directory of its own that is removed when dropped.
pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> std::io::Result<TempDir> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_tree_selftest_cases() {
        let rx = glob_regex("docs/**/x?.md").unwrap();
        assert!(rx.fullmatch("docs/x1.md").is_some() && rx.fullmatch("docs/a/b/x2.md").is_some());
        assert!(rx.fullmatch("docs/x/.md").is_none());
        assert!(glob_regex("crates/*.toml")
            .unwrap()
            .fullmatch("crates/a/b.toml")
            .is_none());
        for bad in ["", "/abs", "a//b"] {
            assert!(glob_regex(bad).is_err(), "{bad:?} was accepted");
        }
        let fx = Fixture::new();
        let first = fx.commit(
            &[("a/one.txt", Some("1\n")), ("b.txt", Some("b\n"))],
            &[("vendor/sub", Some(&"1".repeat(40)))],
        );
        let second = fx.commit(&[("a/one.txt", Some("2\n")), ("b.txt", None)], &[]);
        let t1 = GitTree::new(fx.root(), &first).unwrap();
        let t2 = GitTree::new(fx.root(), &second).unwrap();
        assert_eq!(t1.text("a/one.txt").unwrap().as_deref(), Some("1\n"));
        assert_eq!(t2.text("a/one.txt").unwrap().as_deref(), Some("2\n"));
        assert_eq!(t1.text("a/one.txt").unwrap().as_deref(), Some("1\n"));
        assert!(t1.entries.contains_key("b.txt") && !t2.entries.contains_key("b.txt"));
        assert_eq!(
            t1.entries["vendor/sub"],
            Entry {
                mode: "160000".into(),
                kind: "commit",
                oid: "1".repeat(40)
            }
        );
        assert_eq!(t1.read("vendor/sub").unwrap(), None);
        assert_eq!(t1.glob("a/**").unwrap(), vec!["a/one.txt".to_string()]);
        assert!(GitTree::new(fx.root(), "no-such-rev").is_err());
    }
}
