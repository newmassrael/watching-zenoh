// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a run reads: every read a reader of a tree makes, of the tree and of what lies beyond it,
//! recorded while the run is traced, so a declaration of the run's inputs can be held to what the
//! run did rather than taken on trust.
//!
//! One [`Tracer`] is shared by a [`Corpus`](crate::Corpus), every file of it and whoever runs
//! over it. Between [`Tracer::begin`] and [`Tracer::end`] each read is recorded once; at any
//! other time a read costs one atomic load. What lies beyond the tree is read through the tracer
//! too ([`Tracer::var`], [`Tracer::now`], [`Tracer::current_dir`], [`Tracer::outside`]), so a reader that
//! uses nothing else leaves nothing it read out of the record.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

use crate::tree::{Corpus, Result};

/// What a reader of a tree reads when it asks where the tree is: its output may carry the
/// location, which no digest of the tree's content holds.
pub const LOCATION: &str = "the location of the tree";

/// What a reader reads when it asks for the process's working directory.
pub const WORKING_DIRECTORY: &str = "the working directory";

/// What a reader reads when it asks for the time.
pub const CLOCK: &str = "the clock";

/// What a reader reads when it reads the process's standard input: what the caller pipes to it,
/// which no digest of the tree holds.
pub const STDIN: &str = "the standard input";

/// One thing a run read.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Read {
    /// A path of the tree, from the root: whether it is there, and what a file holds.
    Path(String),
    /// The names of every path under a directory of the tree, `""` being the whole tree.
    Listing(String),
    /// What cargo answers about the workspace in a directory of the tree.
    Graph(String),
    /// A variable of the process's environment.
    Env(String),
    /// Something outside the tree, by the name its reader gives it.
    Outside(String),
}

impl fmt::Display for Read {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Read::Path(path) => f.write_str(path),
            Read::Listing(dir) if dir.is_empty() => f.write_str("the names of the whole tree"),
            Read::Listing(dir) => write!(f, "the names under {dir}"),
            Read::Graph(dir) if dir.is_empty() => f.write_str("the cargo graph of the root"),
            Read::Graph(dir) => write!(f, "the cargo graph of {dir}"),
            Read::Env(name) => write!(f, "${name}"),
            Read::Outside(what) => f.write_str(what),
        }
    }
}

#[derive(Default, Debug)]
struct State {
    /// The run being traced, numbered from 1; 0 when none is.
    run: AtomicU64,
    /// The runs begun so far.
    runs: AtomicU64,
    reads: Mutex<BTreeSet<Read>>,
}

/// The record of what one run at a time reads; a clone shares the record.
#[derive(Clone, Default, Debug)]
pub struct Tracer {
    state: Arc<State>,
    /// Set on the tracer of another tree than the run's ([`Tracer::beyond`]): the name its
    /// reads of that tree are recorded under.
    beyond: Option<Arc<str>>,
}

impl Tracer {
    /// Start a run: what is read from now until [`Tracer::end`] is its record.
    pub fn begin(&self) {
        let mut reads = self.reads();
        reads.clear();
        let run = self.state.runs.fetch_add(1, Ordering::SeqCst) + 1;
        self.state.run.store(run, Ordering::SeqCst);
    }

    /// End the run: what it read.
    pub fn end(&self) -> BTreeSet<Read> {
        self.state.run.store(0, Ordering::SeqCst);
        std::mem::take(&mut *self.reads())
    }

    /// The run being traced, 0 when none is: a reader that holds an answer across runs asks it
    /// again under each run, or records what the answer read.
    pub fn run(&self) -> u64 {
        self.state.run.load(Ordering::SeqCst)
    }

    /// Record `read` in the run being traced, if one is.
    pub fn record(&self, read: Read) {
        if self.run() == 0 {
            return;
        }
        let read = match (&self.beyond, read) {
            (Some(what), Read::Path(_) | Read::Listing(_) | Read::Graph(_)) => {
                Read::Outside(what.to_string())
            }
            (Some(what), Read::Outside(name)) if name == LOCATION => {
                Read::Outside(what.to_string())
            }
            (_, read) => read,
        };
        self.reads().insert(read);
    }

    /// The tracer of another tree than the run's, read as `what`: its reads of that tree, and of
    /// where it is, are recorded in this run's record as reads of `what`; what it reads of the
    /// environment and of anything else outside is recorded as it is. Another tree reached from
    /// that one is still read as `what`.
    pub fn beyond(&self, what: &str) -> Tracer {
        Tracer {
            state: Arc::clone(&self.state),
            beyond: Some(self.beyond.clone().unwrap_or_else(|| Arc::from(what))),
        }
    }

    fn reads(&self) -> MutexGuard<'_, BTreeSet<Read>> {
        self.state
            .reads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `std::env::var(name)`, recorded.
    pub fn var(&self, name: &str) -> std::result::Result<String, std::env::VarError> {
        self.record(Read::Env(name.to_string()));
        std::env::var(name)
    }

    /// `std::env::var_os(name)`, recorded.
    pub fn var_os(&self, name: &str) -> Option<OsString> {
        self.record(Read::Env(name.to_string()));
        std::env::var_os(name)
    }

    /// `SystemTime::now()`, recorded as [`CLOCK`].
    pub fn now(&self) -> SystemTime {
        self.record(Read::Outside(CLOCK.to_string()));
        SystemTime::now()
    }

    /// `std::env::current_dir()`, recorded as [`WORKING_DIRECTORY`].
    pub fn current_dir(&self) -> std::io::Result<PathBuf> {
        self.record(Read::Outside(WORKING_DIRECTORY.to_string()));
        std::env::current_dir()
    }

    /// The reader of `what`, a thing outside the tree: each read through it is recorded under
    /// that name.
    pub fn outside<'a>(&'a self, what: &'a str) -> Outside<'a> {
        Outside { tracer: self, what }
    }
}

/// The reader of one thing outside the tree ([`Tracer::outside`]): the disk beyond the tree's
/// files, a program it runs, a tree it reads whole.
#[derive(Clone, Copy)]
pub struct Outside<'a> {
    tracer: &'a Tracer,
    what: &'a str,
}

impl Outside<'_> {
    /// Record a read of this thing without making one: for an answer held from an earlier read,
    /// which a later run reads again.
    pub fn note(&self) {
        self.tracer.record(Read::Outside(self.what.to_string()));
    }

    /// `std::fs::read`.
    pub fn read(&self, path: impl AsRef<Path>) -> std::io::Result<Vec<u8>> {
        self.note();
        std::fs::read(path)
    }

    /// `std::fs::read_to_string`.
    pub fn read_to_string(&self, path: impl AsRef<Path>) -> std::io::Result<String> {
        self.note();
        std::fs::read_to_string(path)
    }

    /// `std::fs::read_dir`: the entries' names, types and metadata are read under the same name.
    pub fn read_dir(&self, path: impl AsRef<Path>) -> std::io::Result<std::fs::ReadDir> {
        self.note();
        std::fs::read_dir(path)
    }

    /// `std::fs::metadata`.
    pub fn metadata(&self, path: impl AsRef<Path>) -> std::io::Result<std::fs::Metadata> {
        self.note();
        std::fs::metadata(path)
    }

    /// `std::fs::symlink_metadata`.
    pub fn symlink_metadata(&self, path: impl AsRef<Path>) -> std::io::Result<std::fs::Metadata> {
        self.note();
        std::fs::symlink_metadata(path)
    }

    /// `std::fs::canonicalize`.
    pub fn canonicalize(&self, path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
        self.note();
        std::fs::canonicalize(path)
    }

    /// `std::env::vars_os`: every variable of the environment, for a reader that picks by the name.
    pub fn vars_os(&self) -> std::env::VarsOs {
        self.note();
        std::env::vars_os()
    }

    /// `Path::exists`.
    pub fn exists(&self, path: impl AsRef<Path>) -> bool {
        self.note();
        path.as_ref().exists()
    }

    /// `Path::is_file`.
    pub fn is_file(&self, path: impl AsRef<Path>) -> bool {
        self.note();
        path.as_ref().is_file()
    }

    /// `Path::is_dir`.
    pub fn is_dir(&self, path: impl AsRef<Path>) -> bool {
        self.note();
        path.as_ref().is_dir()
    }

    /// `Command::new(program)`: what the program reads is read under this name.
    pub fn command(&self, program: impl AsRef<OsStr>) -> Command {
        self.note();
        Command::new(program)
    }

    /// `git -C root <args>` as [`crate::git::command`] builds it.
    pub fn git_command(&self, root: &Path, args: &[&str]) -> Command {
        self.note();
        crate::git::command(root, args)
    }

    /// What `git -C root <args>` prints ([`crate::git::git`]).
    pub fn git(&self, root: &Path, args: &[&str]) -> Result<Vec<u8>> {
        self.note();
        crate::git::git(root, args)
    }

    /// The first line `git -C root <args>` prints ([`crate::git::git_line`]).
    pub fn git_line(&self, root: &Path, args: &[&str]) -> Result<String> {
        self.note();
        crate::git::git_line(root, args)
    }

    /// The tree at `root`, read once per process ([`Corpus::external`]).
    pub fn tree(&self, root: &Path) -> Result<Arc<Corpus>> {
        self.note();
        Corpus::external(root)
    }

    /// The work tree of the checkout whose top level is `root` ([`Corpus::work_tree`]), its reads
    /// recorded as reads of this name ([`Tracer::beyond`]).
    pub fn work_tree(&self, root: &Path) -> Result<Corpus> {
        self.note();
        Corpus::work_tree(root).map(|corpus| corpus.traced(self.tracer.beyond(self.what)))
    }
}

#[cfg(test)]
mod tests {
    use super::{Read, Tracer, CLOCK, LOCATION, WORKING_DIRECTORY};

    fn path(p: &str) -> Read {
        Read::Path(p.to_string())
    }

    #[test]
    fn only_a_begun_run_records_and_its_end_hands_the_record_over() {
        let tracer = Tracer::default();
        tracer.record(path("before"));
        assert_eq!(tracer.run(), 0);
        tracer.begin();
        assert_eq!(tracer.run(), 1);
        tracer.record(path("b"));
        tracer.record(path("a"));
        tracer.record(path("a"));
        let clone = tracer.clone();
        clone.record(Read::Env("X".into()));
        let got: Vec<Read> = tracer.end().into_iter().collect();
        assert_eq!(got, [path("a"), path("b"), Read::Env("X".into())]);
        tracer.record(path("after"));
        tracer.begin();
        assert_eq!(tracer.run(), 2);
        assert!(tracer.end().is_empty());
    }

    #[test]
    fn what_lies_beyond_the_tree_is_recorded_by_the_name_its_reader_gives() {
        let tracer = Tracer::default();
        tracer.begin();
        let _ = tracer.var("WZ_TRACE_UNSET_FOR_A_TEST");
        let _ = tracer.var_os("HOME");
        let _ = tracer.current_dir();
        let _ = tracer.now();
        let _ = tracer
            .outside("the upstream checkout")
            .exists("/nonexistent");
        let _ = tracer.outside("every variable").vars_os();
        let got: Vec<String> = tracer.end().iter().map(ToString::to_string).collect();
        assert_eq!(
            got,
            [
                "$HOME",
                "$WZ_TRACE_UNSET_FOR_A_TEST",
                "every variable",
                CLOCK,
                "the upstream checkout",
                WORKING_DIRECTORY,
            ]
        );
    }

    #[test]
    fn another_tree_is_read_as_the_name_its_reader_gives_it() {
        let tracer = Tracer::default();
        let other = tracer.beyond("the tree --root names");
        let further = other.beyond("a tree that tree names");
        other.record(path("before"));
        tracer.begin();
        other.record(path("crates/a.rs"));
        other.record(Read::Listing("crates".into()));
        other.record(Read::Graph(String::new()));
        other.record(Read::Outside(LOCATION.into()));
        further.record(path("b.rs"));
        let _ = other.var("WZ_TRACE_UNSET_FOR_A_TEST");
        let _ = other.now();
        let got: Vec<String> = tracer.end().iter().map(ToString::to_string).collect();
        assert_eq!(
            got,
            ["$WZ_TRACE_UNSET_FOR_A_TEST", CLOCK, "the tree --root names",]
        );
    }

    #[test]
    fn each_read_is_written_as_a_failure_line_names_it() {
        let shown = |r: Read| r.to_string();
        assert_eq!(shown(path("crates/a.rs")), "crates/a.rs");
        assert_eq!(
            shown(Read::Listing(String::new())),
            "the names of the whole tree"
        );
        assert_eq!(
            shown(Read::Listing("crates".into())),
            "the names under crates"
        );
        assert_eq!(
            shown(Read::Graph("crates".into())),
            "the cargo graph of crates"
        );
        assert_eq!(
            shown(Read::Graph(String::new())),
            "the cargo graph of the root"
        );
        assert_eq!(shown(Read::Env("HOME".into())), "$HOME");
        assert_eq!(shown(Read::Outside(LOCATION.into())), LOCATION);
    }
}
