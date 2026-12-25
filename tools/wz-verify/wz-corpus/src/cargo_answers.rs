// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What `cargo tree --locked` printed, kept by what decides it, so a tree whose manifests did not
//! move asks cargo nothing again, whatever sources moved and whichever checkout asks.
//!
//! With `--locked` the answer is a function of the manifests, the lock files, the configurations
//! and the toolchain pins of the tree and of its submodules (a path dependency leads into one), of
//! which targets a package has, of the configurations above the tree and in cargo's home, of the
//! toolchain and of the variables cargo reads: all of it is the key ([`CargoAnswers::key`]). A run
//! without `--locked` may read the registry, whose content no key holds, and is never kept; nor is
//! one that failed.
//!
//! The answers are records of the planner's store ([`Records`]). They are written once the tree's
//! reader is let go, where what decides them is then what it was when they were asked: a checkout
//! that moves to another commit under a run keeps none of its answers.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};

use crate::git::git;
use crate::records::Records;
use crate::tree::{
    cargo_pathspecs, cargo_read, entries, is_checkout_top, CargoRead, Error, ObjectId, Result,
    GITLINK_MODE,
};

/// The answers' own directory in the store.
const NAME: &str = "cargo-tree";
/// Where a kept answer names the root of the tree it was asked of, which another checkout's is not.
const ROOT: &str = "(\u{1}root\u{1}";
/// The variables cargo and rustc read that move nothing `cargo tree` prints: where products go, how
/// many jobs build them, how messages look and how the network is reached.
const NO_INPUT: [&str; 3] = ["CARGO_TARGET_DIR", "CARGO_BUILD_JOBS", "CARGO_INCREMENTAL"];
const NO_INPUT_PREFIXES: [&str; 2] = ["CARGO_TERM_", "CARGO_NET_"];

/// The kept answers of a machine, or of the directory a test names.
pub struct CargoAnswers {
    records: Records,
    /// What decides every answer asked in one directory of the one tree this serves, read once; None
    /// where it could not be read, and then nothing is kept.
    states: Mutex<HashMap<PathBuf, Option<String>>>,
    /// What cargo printed in this process, not yet kept.
    made: Mutex<Vec<Made>>,
}

/// One answer to keep.
struct Made {
    root: PathBuf,
    cwd: PathBuf,
    key: String,
    text: String,
}

impl CargoAnswers {
    /// The machine's; None where no directory of its user can be named, and on Windows, whose
    /// paths [`portable`] does not read.
    pub fn of_this_machine() -> Option<CargoAnswers> {
        if cfg!(windows) {
            return None;
        }
        Records::of_this_machine(NAME).map(CargoAnswers::of)
    }

    /// Those kept in `dir`.
    pub fn at(dir: PathBuf) -> CargoAnswers {
        CargoAnswers::of(Records::at(dir))
    }

    fn of(records: Records) -> CargoAnswers {
        CargoAnswers {
            records,
            states: Mutex::new(HashMap::new()),
            made: Mutex::new(Vec::new()),
        }
    }

    /// The name `cargo tree <args>` run in `cwd` of the tree at `root` is kept under; None for a
    /// run that is not kept.
    pub(crate) fn key(&self, root: &Path, cwd: &Path, args: &[&str]) -> Option<String> {
        if !args.contains(&"--locked") {
            return None;
        }
        let mut states = held(&self.states);
        let state = states
            .entry(cwd.to_path_buf())
            .or_insert_with(|| state("tree", root, cwd).ok())
            .as_ref()?;
        let below = cwd.strip_prefix(root).ok()?;
        let asked = format!("{state}in {}\nasked {args:?}\n", below.display());
        Some(ObjectId::of_blob(asked.as_bytes()).to_string())
    }

    /// The answer kept under `key`, as the tree at `root` is told it.
    pub(crate) fn read(&self, root: &Path, key: &str) -> Option<String> {
        let kept = self.records.read(key)?;
        let root = std::fs::canonicalize(root).ok()?;
        Some(kept.replace(ROOT, &format!("({}", root.display())))
    }

    /// Keep what cargo printed, run in `cwd` of the tree at `root`, under `key` once this is let go.
    pub(crate) fn write(&self, root: &Path, cwd: &Path, key: &str, printed: &str) {
        if let Some(text) = portable(root, printed) {
            held(&self.made).push(Made {
                root: root.to_path_buf(),
                cwd: cwd.to_path_buf(),
                key: key.to_string(),
                text,
            });
        }
    }
}

impl Drop for CargoAnswers {
    fn drop(&mut self) {
        let made = std::mem::take(&mut *held(&self.made));
        let states = std::mem::take(&mut *held(&self.states));
        let mut stands: HashMap<PathBuf, bool> = HashMap::new();
        for answer in made {
            let same = *stands.entry(answer.cwd.clone()).or_insert_with(|| {
                let then = states.get(&answer.cwd).and_then(Option::as_ref);
                then.is_some() && state("tree", &answer.root, &answer.cwd).ok().as_ref() == then
            });
            if same {
                self.records.write(&answer.key, &answer.text);
            }
        }
    }
}

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What cargo printed of the tree at `root` with the root named [`ROOT`]; None where it names a
/// place outside the tree, which another machine may not have.
fn portable(root: &Path, printed: &str) -> Option<String> {
    let root = std::fs::canonicalize(root).ok()?;
    let root = root.to_str()?;
    let text = printed
        .replace(&format!("({root}/"), &format!("{ROOT}/"))
        .replace(&format!("({root})"), &format!("{ROOT})"));
    (!text.contains("(/")).then_some(text)
}

/// Whether the file at `path` of a tree decides what cargo answers of it, by its bytes or by being
/// there.
pub fn decides(path: &str) -> bool {
    cargo_read("metadata", path).is_some()
}

/// What decides an answer of `cargo <subcommand>` (`tree` or `metadata`) asked in `cwd` of the
/// checkout whose top level is `root`, but for the arguments; an error where one of them cannot be
/// read, or `root` is no checkout's top level, whose files git would not list.
pub fn state(subcommand: &str, root: &Path, cwd: &Path) -> Result<String> {
    if !is_checkout_top(root) {
        return Err(Error::new(format!(
            "{}: no checkout's top level",
            root.display()
        )));
    }
    let mut said = format!("cargo-{subcommand} 1\n");
    let unread = |what: &Path, e: std::io::Error| Error::new(format!("{}: {e}", what.display()));
    let version = Command::new("cargo")
        .arg("-vV")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| unread(cwd, e))?;
    if !version.status.success() {
        return Err(Error::new("cargo does not say its version"));
    }
    said.push_str(&String::from_utf8_lossy(&version.stdout));
    let mut variables: Vec<String> = std::env::vars_os()
        .map(|(name, value)| (name.to_string_lossy().into_owned(), value))
        .filter(|(name, _)| name.starts_with("CARGO") || name.starts_with("RUST"))
        .filter(|(name, _)| {
            !NO_INPUT.contains(&name.as_str())
                && !NO_INPUT_PREFIXES.iter().any(|p| name.starts_with(p))
        })
        .map(|(name, value)| format!("variable {name} {value:?}\n"))
        .collect();
    variables.sort();
    said.extend(variables);
    // The configurations cargo merges from above the tree; the tree's own are among its files.
    let real = std::fs::canonicalize(root).map_err(|e| unread(root, e))?;
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")));
    let above = real.ancestors().skip(1).map(|dir| dir.join(".cargo"));
    for dir in above.chain(home) {
        for name in ["config.toml", "config"] {
            if let Some(id) = blob(&dir.join(name))? {
                let _ = writeln!(said, "configuration {name} {id}");
            }
        }
    }
    files(subcommand, root, "", &mut said)?;
    Ok(said)
}

/// The id of the file at `path`; None where there is none.
fn blob(path: &Path) -> Result<Option<ObjectId>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(ObjectId::of_blob(&bytes))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // The path of a file above the tree may lead through one that is no directory.
        Err(e) if e.kind() == std::io::ErrorKind::NotADirectory => Ok(None),
        Err(e) => Err(Error::new(format!("{}: {e}", path.display()))),
    }
}

/// Each file on the disk of the checkout at `dir` that decides what `cargo <subcommand>` answers, and of
/// its submodules that are checked out, each named from the root of the tree by `under`.
fn files(subcommand: &str, dir: &Path, under: &str, said: &mut String) -> Result<()> {
    let specs = cargo_pathspecs(subcommand);
    let mut args = vec![
        "ls-files",
        "-z",
        "--cached",
        "--others",
        "--exclude-standard",
        "--",
    ];
    args.extend(specs.iter().map(String::as_str));
    let listed = git(dir, &args)?;
    for path in entries(&listed).collect::<BTreeSet<String>>() {
        let there = match cargo_read(subcommand, &path) {
            None => None,
            Some(CargoRead::Bytes) => blob(&dir.join(&path))?.map(|id| id.to_string()),
            Some(CargoRead::Presence) => dir
                .join(&path)
                .symlink_metadata()
                .is_ok()
                .then(|| "there".to_string()),
        };
        if let Some(there) = there {
            let _ = writeln!(said, "file {under}{path} {there}");
        }
    }
    let staged = git(dir, &["ls-files", "-z", "--stage"])?;
    for record in entries(&staged) {
        let Some((meta, path)) = record.split_once('\t') else {
            continue;
        };
        let inner = dir.join(path);
        if meta.starts_with(GITLINK_MODE) && is_checkout_top(&inner) {
            files(subcommand, &inner, &format!("{under}{path}/"), said)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::{portable, CargoAnswers, ROOT};
    use crate::git::git;
    use crate::scratch::{Fixture, TempDir};
    use crate::Corpus;

    const ARGS: [&str; 4] = ["--offline", "--locked", "--prefix", "none"];

    /// A package `probe` in `w` that depends by its path on one in the submodule `v`.
    fn probe() -> Fixture {
        let fx = Fixture::new();
        fx.commit(
            &[
                (".gitignore", Some("target/\n")),
                (
                    "w/Cargo.toml",
                    Some(
                        "[package]\nname = \"probe\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                         [workspace]\n\n[dependencies]\nheld = { path = \"../v\" }\n",
                    ),
                ),
                ("w/src/lib.rs", Some("")),
            ],
            &[("v", Some("1111111111111111111111111111111111111111"))],
        );
        let v = fx.root().join("v");
        std::fs::create_dir_all(v.join("src")).unwrap();
        git(&v, &["init", "-q"]).unwrap();
        std::fs::write(
            v.join("Cargo.toml"),
            "[package]\nname = \"held\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .unwrap();
        std::fs::write(v.join("src/lib.rs"), "").unwrap();
        let made = Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(fx.root().join("w"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        git(fx.root(), &["add", "w/Cargo.lock"]).unwrap();
        fx
    }

    /// What a corpus of its own, one process of a gate, is told by the answers kept in `dir`.
    fn told(root: &Path, dir: &Path) -> String {
        let run = Corpus::work_tree(root)
            .unwrap()
            .keeping(Some(CargoAnswers::at(dir.to_path_buf())))
            .cargo_tree("w", &ARGS)
            .unwrap();
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        run.stdout.clone()
    }

    /// Put `text` in place of every answer kept in `dir`, so what is read back is told from what is
    /// asked of cargo.
    fn mark(dir: &Path, text: &str) -> usize {
        let kept: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().collect();
        for entry in &kept {
            std::fs::write(entry.path(), text).unwrap();
        }
        kept.len()
    }

    #[test]
    fn a_kept_answer_stands_while_no_file_cargo_reads_moves() {
        let (fx, dir) = (probe(), TempDir::new("wz-cargo-answers-").unwrap());
        let real = told(fx.root(), &dir.path);
        assert!(real.contains("held v0.1.0 ("), "{real}");
        assert_eq!(mark(&dir.path, "kept"), 1);
        std::fs::write(fx.root().join("w/src/lib.rs"), "pub fn moved() {}\n").unwrap();
        // Red when a source moves the key, or no answer is read back.
        assert_eq!(told(fx.root(), &dir.path), "kept");
        // Red when one of these is no part of the key.
        let moves: [(&str, &str); 4] = [
            ("w/Cargo.toml", "\n# said again\n"),
            ("w/src/bin/second.rs", "fn main() {}\n"),
            ("w/.cargo/config.toml", "[net]\noffline = true\n"),
            ("v/Cargo.toml", "\n[features]\nmore = []\n"),
        ];
        for (path, more) in moves {
            mark(&dir.path, "kept");
            let at = fx.root().join(path);
            std::fs::create_dir_all(at.parent().unwrap()).unwrap();
            let before = std::fs::read_to_string(&at).unwrap_or_default();
            std::fs::write(&at, before + more).unwrap();
            assert_eq!(told(fx.root(), &dir.path), real, "{path}");
        }
    }

    #[test]
    fn an_answer_is_told_to_another_checkout_with_its_own_root() {
        let (one, other) = (probe(), probe());
        let dir = TempDir::new("wz-cargo-answers-").unwrap();
        let first = told(one.root(), &dir.path);
        let second = told(other.root(), &dir.path);
        // Red when the root is in the key, or stands in what is kept.
        assert_eq!(std::fs::read_dir(&dir.path).unwrap().count(), 1);
        let root = |fx: &Fixture| std::fs::canonicalize(fx.root()).unwrap();
        assert!(second.contains(root(&other).to_str().unwrap()), "{second}");
        assert!(!second.contains(root(&one).to_str().unwrap()), "{second}");
        assert_eq!(first.lines().count(), second.lines().count());
    }

    #[test]
    fn a_run_that_may_read_the_registry_or_fails_is_not_kept() {
        let (fx, dir) = (probe(), TempDir::new("wz-cargo-answers-").unwrap());
        let corpus = Corpus::work_tree(fx.root())
            .unwrap()
            .keeping(Some(CargoAnswers::at(dir.path.join("kept"))));
        let unlocked = corpus.cargo_tree("w", &["--offline"]).unwrap();
        assert_eq!(unlocked.code, Some(0), "{}", unlocked.stderr);
        let failed = corpus
            .cargo_tree("w", &["--offline", "--locked", "-p", "absent"])
            .unwrap();
        assert_ne!(failed.code, Some(0));
        assert!(!dir.path.join("kept").exists());
    }

    #[test]
    fn an_answer_that_names_a_place_outside_the_tree_is_not_portable() {
        let dir = TempDir::new("wz-cargo-answers-").unwrap();
        let root = std::fs::canonicalize(&dir.path).unwrap();
        let root = root.to_str().unwrap();
        assert_eq!(
            portable(
                &dir.path,
                &format!("a v1 ({root}/a)|\nb v1 ({root})|x\nc v1|")
            ),
            Some(format!("a v1 {ROOT}/a)|\nb v1 {ROOT})|x\nc v1|"))
        );
        // Red when a sibling whose name starts with the root's is read as in the tree.
        assert_eq!(portable(&dir.path, &format!("a v1 ({root}-2/a)|")), None);
        assert_eq!(portable(&dir.path, "a v1 (/elsewhere/a)|"), None);
    }

    #[test]
    fn an_answer_asked_of_a_tree_that_moved_under_the_run_is_not_kept() {
        let (fx, dir) = (probe(), TempDir::new("wz-cargo-answers-").unwrap());
        let corpus = Corpus::work_tree(fx.root())
            .unwrap()
            .keeping(Some(CargoAnswers::at(dir.path.join("kept"))));
        assert_eq!(corpus.cargo_tree("w", &ARGS).unwrap().code, Some(0));
        std::fs::create_dir_all(fx.root().join("w/src/bin")).unwrap();
        std::fs::write(fx.root().join("w/src/bin/more.rs"), "fn main() {}\n").unwrap();
        drop(corpus);
        assert!(!dir.path.join("kept").exists());
    }

    #[test]
    fn a_directory_that_is_no_checkouts_top_level_has_no_state() {
        let fx = probe();
        let inner = fx.root().join("w");
        assert!(super::state("tree", fx.root(), &inner).is_ok());
        assert!(super::state("tree", &inner, &inner).is_err());
    }
}
