// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A directory of one run's intermediate files.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// A directory that belongs to one run alone, removed with everything in it
/// when dropped (on a panic's unwind too).
///
/// Codegen writes intermediates (ASTs, source maps, emits still to be
/// stripped) and reads them back. A directory named only by what it holds is
/// shared by every checkout and every run on the machine, so two regenerations
/// at once delete or overwrite each other's files mid-run. The name here
/// carries the process id, the clock and a per-process count, and it is made
/// with `create_dir`, which refuses a name that exists: a name another run
/// holds (a process id reused in another PID namespace over the same
/// temporary directory included) is passed over, never shared.
pub struct ScratchDir {
    path: PathBuf,
}

impl ScratchDir {
    /// A fresh directory under the system temporary directory, its name
    /// starting with `prefix`.
    pub fn new(prefix: &str) -> Self {
        Self::new_in(&std::env::temp_dir(), prefix)
    }

    /// A fresh directory under `base`, which must exist, its name starting
    /// with `prefix`.
    pub fn new_in(base: &Path, prefix: &str) -> Self {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let path = claim(base, prefix, stamp, || {
            COUNT.fetch_add(1, Ordering::Relaxed)
        });
        Self { path }
    }

    /// The directory.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Create the first `<prefix>-<pid>-<stamp>-<n>` under `base` that no one
/// holds, `n` drawn from `next`.
fn claim(base: &Path, prefix: &str, stamp: u128, mut next: impl FnMut() -> u64) -> PathBuf {
    let pid = std::process::id();
    loop {
        let path = base.join(format!("{prefix}-{pid}-{stamp}-{}", next()));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
            Err(e) => panic!("create {}: {e}", path.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_scratch_dirs_of_one_prefix_are_two_directories() {
        let base = tempfile::tempdir().expect("base");
        let a = ScratchDir::new_in(base.path(), "wz-sb-x");
        let b = ScratchDir::new_in(base.path(), "wz-sb-x");
        assert_ne!(a.path(), b.path());
        for dir in [a.path(), b.path()] {
            assert!(dir.is_dir(), "{} was not created", dir.display());
            assert_eq!(dir.parent(), Some(base.path()));
            let name = dir.file_name().and_then(|n| n.to_str()).expect("a name");
            assert!(name.starts_with("wz-sb-x-"), "{name}");
        }
    }

    #[test]
    fn dropping_a_scratch_dir_removes_it_and_what_it_holds() {
        let base = tempfile::tempdir().expect("base");
        let scratch = ScratchDir::new_in(base.path(), "wz-sb-x");
        let path = scratch.path().to_path_buf();
        std::fs::write(path.join("a.ast.json"), b"{}").expect("write");
        drop(scratch);
        assert!(!path.exists(), "{} outlived its run", path.display());
    }

    #[test]
    fn a_name_another_run_holds_is_passed_over_and_left_alone() {
        let base = tempfile::tempdir().expect("base");
        let pid = std::process::id();
        let held = base.path().join(format!("p-{pid}-7-0"));
        std::fs::create_dir(&held).expect("hold");
        std::fs::write(held.join("theirs"), b"x").expect("write");
        let mut n = 0;
        let got = claim(base.path(), "p", 7, || {
            n += 1;
            n - 1
        });
        assert_eq!(got, base.path().join(format!("p-{pid}-7-1")));
        assert!(got.is_dir());
        assert!(
            held.join("theirs").is_file(),
            "the held directory was touched"
        );
    }

    #[test]
    #[should_panic(expected = "create ")]
    fn a_base_that_does_not_exist_is_refused() {
        let base = tempfile::tempdir().expect("base");
        let _ = ScratchDir::new_in(&base.path().join("absent"), "p");
    }
}
