// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! git, as every reader of a tree runs it (`scripts/lib/git_tree.py`): with none of the variables
//! that locate a repository, so the root a caller names is the repository read, and a failure
//! reported as `git_tree.GitError` words it. Inside a [`ScratchObjects`] of a root, what git
//! writes there goes to the scope's directory (`git_tree.scratch_objects`).

use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::py;
use crate::scratch::TempDir;
use crate::tree::{Error, Result};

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

/// `git -C root args...`, with the locating variables removed, and inside a [`ScratchObjects`]
/// of `root` the scope's object directories (`git_tree.repo_env`).
pub fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    for key in LOCATING {
        cmd.env_remove(key);
    }
    if let Some(scope) = ScratchObjects::held(root) {
        cmd.env("GIT_OBJECT_DIRECTORY", &scope.dir.path)
            .env("GIT_ALTERNATE_OBJECT_DIRECTORIES", &scope.objects);
    }
    cmd
}

/// The open [`ScratchObjects`], each by the real path of the root it was opened for.
static SCRATCH: Mutex<Vec<(PathBuf, Weak<ScratchObjects>)>> = Mutex::new(Vec::new());

/// `git_tree.scratch_objects`: while one is held for a repository, every object git writes there
/// through [`command`] lands in a directory of this process's, read before the repository's own
/// objects and removed with the last holder. A commit made only to be read (a plan of a changed
/// tree) otherwise stays in the repository, where no ref names it and only a prune removes it.
pub struct ScratchObjects {
    dir: TempDir,
    /// the repository's own object directory, the scope's alternate
    objects: PathBuf,
}

impl ScratchObjects {
    /// The scope of `root`: the one already held, or a new one.
    pub fn open(root: &Path) -> Result<Arc<ScratchObjects>> {
        if let Some(held) = ScratchObjects::held(root) {
            return Ok(held);
        }
        let objects = git_line(
            root,
            &[
                "rev-parse",
                "--path-format=absolute",
                "--git-path",
                "objects",
            ],
        )?;
        let dir =
            TempDir::new("wz-scratch-objects-").map_err(|e| Error::new(format!("OSError: {e}")))?;
        let scope = Arc::new(ScratchObjects {
            dir,
            objects: PathBuf::from(objects),
        });
        let key = repo_key(root);
        let mut open = SCRATCH.lock().unwrap_or_else(PoisonError::into_inner);
        open.retain(|(_, held)| held.strong_count() > 0);
        // Another thread may have opened the scope since: its directory is the one git was given.
        let raced = open
            .iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, held)| held.upgrade());
        if raced.is_none() {
            open.push((key, Arc::downgrade(&scope)));
        }
        drop(open);
        Ok(raced.unwrap_or(scope))
    }

    /// Whether a scope of `root` is held.
    pub fn is_held(root: &Path) -> bool {
        ScratchObjects::held(root).is_some()
    }

    fn held(root: &Path) -> Option<Arc<ScratchObjects>> {
        let open = SCRATCH.lock().unwrap_or_else(PoisonError::into_inner);
        if open.is_empty() {
            return None;
        }
        let key = repo_key(root);
        open.iter()
            .find(|(k, _)| *k == key)
            .and_then(|(_, held)| held.upgrade())
    }
}

/// A root named two ways (a link, a relative path) is one repository.
fn repo_key(root: &Path) -> PathBuf {
    std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf())
}

/// `git -C root args...`'s stdout, or the error `git_tree.git` raises.
pub fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let done = command(root, args)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| {
            Error::new(format!(
                "git {} in {} failed (rc=None): {e}",
                args.join(" "),
                root.display()
            ))
        })?;
    if !done.status.success() {
        let said = py::strip(&py::decode_replace(&done.stderr)).to_string();
        let rc = done
            .status
            .code()
            .map(|c| c.to_string())
            .unwrap_or_else(|| "-1".into());
        return Err(Error::new(format!(
            "git {} in {} failed (rc={rc}): {said}",
            args.join(" "),
            root.display()
        )));
    }
    Ok(done.stdout)
}

/// `git(...).decode().strip()`.
pub fn git_line(root: &Path, args: &[&str]) -> Result<String> {
    Ok(py::strip(&py::decode_replace(&git(root, args)?)).to_string())
}

/// The bytes of blobs, read through one `git cat-file --batch`.
pub(crate) struct Batch {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Batch {
    pub(crate) fn open(root: &Path) -> Result<Batch> {
        let mut child = command(root, &["cat-file", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                Error::new(format!(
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

    /// The object `oid`'s bytes; None when git answers anything but `<id> <type> <size>`.
    pub(crate) fn read(&mut self, oid: &str) -> std::io::Result<Option<Vec<u8>>> {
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
        // A batch dropped after a failed read may be blocked writing; it is ended, not drained.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::{command, git, git_line, ScratchObjects};
    use crate::scratch::Fixture;
    use std::path::Path;

    fn loose(root: &Path) -> String {
        git_line(root, &["count-objects"]).expect("count-objects")
    }

    fn present(root: &Path, oid: &str) -> bool {
        git(root, &["cat-file", "-e", oid]).is_ok()
    }

    #[test]
    fn git_scratch_objects_hold_what_git_writes_until_the_last_holder_goes() {
        let fx = Fixture::new();
        let first = fx.commit(&[("a.txt", Some("a\n"))], &[]);
        let before = loose(fx.root());
        let scope = ScratchObjects::open(fx.root()).expect("a scope");
        // Red if a second holder gets a scope of its own: the first one's objects would be unread.
        let again = ScratchObjects::open(fx.root()).expect("the same scope");
        assert!(std::sync::Arc::ptr_eq(&scope, &again));
        let mut writer = command(fx.root(), &["hash-object", "-w", "--stdin"]);
        writer
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped());
        let mut child = writer.spawn().expect("hash-object");
        std::io::Write::write_all(child.stdin.as_mut().expect("piped"), b"scratch\n")
            .expect("stdin");
        drop(child.stdin.take());
        let done = child.wait_with_output().expect("hash-object");
        let blob = String::from_utf8(done.stdout)
            .expect("text")
            .trim()
            .to_string();
        let tree = git_line(fx.root(), &["rev-parse", &format!("{first}^{{tree}}")]).expect("tree");
        let commit = git_line(
            fx.root(),
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@invalid",
                "commit-tree",
                &tree,
                "-p",
                &first,
                "-m",
                "scratch",
            ],
        )
        .expect("commit-tree");
        // Red if the scope does not read what it wrote, or the repository's own objects.
        assert!(
            present(fx.root(), &blob) && present(fx.root(), &commit) && present(fx.root(), &first)
        );
        drop(again);
        assert!(present(fx.root(), &commit), "a holder is left");
        drop(scope);
        // Red if the objects outlive the last holder or reached the repository's object store:
        // inside the scope, count-objects counts the scope's directory, so it is read after it.
        assert!(!present(fx.root(), &blob) && !present(fx.root(), &commit));
        assert!(!ScratchObjects::is_held(fx.root()));
        assert_eq!(loose(fx.root()), before);
    }
}
