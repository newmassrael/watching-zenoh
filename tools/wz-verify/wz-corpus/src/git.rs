// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! git, as every reader of a tree runs it (`scripts/lib/git_tree.py`): with none of the variables
//! that locate a repository, so the root a caller names is the repository read, and a failure
//! reported as `git_tree.GitError` words it.

use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use crate::py;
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

/// `git -C root args...`, with the locating variables removed.
pub fn command(root: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(root).args(args);
    for key in LOCATING {
        cmd.env_remove(key);
    }
    cmd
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
