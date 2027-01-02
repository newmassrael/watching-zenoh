// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a gate is, what it is handed and what it gives back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::LazyLock;
use std::sync::{Arc, OnceLock};

use serde::de::DeserializeOwned;
use serde::Serialize;
use wz_corpus::cargo_answers::CargoAnswers;
use wz_corpus::readings::Readings;
#[cfg(test)]
use wz_corpus::records::Records;
use wz_corpus::trace::{LOCATION, STDIN};
#[cfg(test)]
use wz_corpus::ObjectId;
use wz_corpus::{Corpus, Error, Read, SourceFile, Tracer};
use wz_round_prose::Of;

use crate::counts::{OfFiles, Parts};
#[cfg(test)]
use crate::kept::{hold_unless_kept, HOLDS};
use crate::text::fnmatch;

pub use wz_corpus::argparse::{Arg, Cli};
pub use wz_corpus::Report;

/// Every workflow whose steps wire a lane, the push gate first: `runci_plan.HOSTED_WORKFLOWS` of
/// the scripts, read by every gate that reads a lane's hosted job.
pub const HOSTED_WORKFLOWS: [&str; 3] = [
    ".github/workflows/ci.yml",
    ".github/workflows/nightly.yml",
    ".github/workflows/mutation.yml",
];

/// A script's module docstring, which its port carries as a constant because Rust has no
/// `__doc__`: prose about the gate, as the docstring was, and so no table of the gate
/// (`gate_reason_claims` reads a port's tables, and a constant of this type is not one).
pub type Docstring = &'static str;

/// What a run of a gate reads beside the sources of the binary, as its port declares it in
/// `const READS` (returned by [`Gate::reads`]), so a plan keeps what a captured run printed by
/// the digest of what it reads. `scripts/lib/lane_digest.py` reads the declaration
/// from the port's file, in the form rustfmt writes and with the fields in this order; the
/// binary's sources are what `scripts/wz-verify.sh` builds, which no port lists. Every run of a
/// gate that declares it is held to it ([`held_main`]): what the run read and the declaration
/// does not cover fails the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reads {
    /// Whether it asks cargo about the graph of a workspace (`cargo metadata`, `cargo tree`).
    pub graph: bool,
    /// The files and directories of the tree it reads, from the root; `""` is the whole tree.
    pub paths: &'static [&'static str],
    /// The variables of the environment it reads. A plan keys a run by those a program's key
    /// holds and keys no run of a gate that reads any other.
    pub env: &'static [&'static str],
    /// What it reads outside the tree, which no key holds, by the name its reader gives it
    /// ([`wz_corpus::trace::Outside`]): stated, so what a reused run did not read again is named.
    pub outside: &'static [&'static str],
}

impl Reads {
    /// Whether the declaration covers `read`: a path, or a listing of a directory's names, at or under a
    /// declared path; the graph where it is declared; a variable or an outside thing it names.
    pub fn covers(&self, read: &Read) -> bool {
        let under = |path: &str| {
            self.paths.iter().any(|declared| {
                declared.is_empty()
                    || path == *declared
                    || path
                        .strip_prefix(declared)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
        };
        match read {
            Read::Graph(_) => self.graph,
            Read::Env(name) => self.env.contains(&name.as_str()),
            Read::Outside(what) => self.outside.contains(&what.as_str()),
            of_the_tree => of_the_tree.place().is_some_and(under),
        }
    }
}

/// Where a gate stands to the Python script it ports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The script, from the root (`scripts/lib/policy_read_gate.py`), which the tree still
    /// holds: `parity` runs it beside the gate.
    Script(&'static str),
    /// The script is retired, and the gate replaces it: the command that runs it,
    /// [`COMMAND`] and the module's name (`wz-verify policy_read_gate`). No script is left to
    /// run beside it, and nothing names one.
    Retired(&'static str),
}

/// What a retired gate's command is before its module's name.
pub const COMMAND: &str = "wz-verify ";

/// A static gate: the port of one Python gate script. Each lives in `src/gates/<module>.rs`,
/// where `<module>` is the Python module's name, and exposes `pub const GATE: &dyn Gate`;
/// `build.rs` finds it there, so adding a gate edits no list.
pub trait Gate: Sync {
    /// The script it ports while the tree holds it, or the command that replaced the script once
    /// it is retired.
    fn origin(&self) -> Origin;

    /// The Python module's name (the script's file stem): the gate's name on the command line
    /// and its module's file name.
    fn name(&self) -> &'static str {
        match self.origin() {
            Origin::Script(path) => {
                let file = path.rsplit('/').next().unwrap_or(path);
                file.strip_suffix(".py").unwrap_or(file)
            }
            Origin::Retired(command) => command.strip_prefix(COMMAND).unwrap_or(command),
        }
    }

    /// The arguments `scripts/run-ci.sh` and `.githooks/pre-push` run the script with, which
    /// `run` and `parity --all` run the gate with.
    fn check_args(&self) -> &'static [&'static str] {
        &["--check"]
    }

    /// The form of the check a hold over this repository runs. Another than
    /// [`Gate::check_args`] only where that check starts the tree's programs for minutes and a
    /// lane runs it over every commit that moves them: the hold asks what the gate itself reads,
    /// which this form and the lane's others ([`Gate::lane_runs`]) read too, and what those
    /// programs read is the declaration's `outside`.
    #[cfg(test)]
    fn hold_args(&self) -> &'static [&'static str] {
        self.check_args()
    }

    /// Whether it takes `--list`.
    fn lists(&self) -> bool {
        false
    }

    /// Whether its command line takes `--selftest`, which a lane then runs and
    /// `hold_over_this_repository` makes too. The port of a script that had no selftest refuses
    /// the word as the script did, and no lane runs it: its hold runs it only to see it refused.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        true
    }

    /// The test fixtures (`scripts/lib/fixtures.toml`) its lane makes present before it runs the
    /// gate, products the tree derives from pinned inputs and reads outside its files.
    /// `hold_over_this_repository` makes them present the same way before any run, so what a
    /// run reads there is the product of those inputs, never what the machine happens to hold.
    #[cfg(test)]
    fn fixtures(&self) -> &'static [&'static str] {
        &[]
    }

    /// The forms a lane runs it in beside its check, its selftest and its listing, each one a
    /// run over this repository can make as written: `hold_over_this_repository` makes them too,
    /// so what the port declares a run reads covers every form a lane runs.
    #[cfg(test)]
    fn lane_forms(&self) -> &'static [&'static [&'static str]] {
        &[]
    }

    /// The forms a lane runs it in with what the lane hands it, which no run over this repository
    /// can make as written: each writes what the lane would into `scratch` (an export, a shard
    /// file, the outcomes of a tool) and names it, and carries what the lane pipes to it.
    /// `hold_over_this_repository` makes them too.
    #[cfg(test)]
    fn lane_runs(&self, _scratch: &Path) -> Vec<LaneRun> {
        Vec::new()
    }

    /// Whether every hook, lane and script runs this gate in place of its script, through
    /// `scripts/wz-verify.sh` (PORTING.md, "Wiring a ported gate"). The script of a wired gate is
    /// no longer a gate: what is left of it serves only the modules that import it, so `parity`
    /// has nothing to compare the gate with.
    fn wired(&self) -> bool {
        false
    }

    /// What a run reads, where the port declares it (`const READS`, see [`Reads`]). None leaves
    /// every run of the gate whose output a lane captures unkeyed, run again by every plan.
    fn reads(&self) -> Option<Reads> {
        None
    }

    /// What a run of the selftest alone ([`SELFTEST`]) reads, where the port declares it apart
    /// (`const SELFTEST_READS`, read by the plan as `READS` is): a selftest drives its rules over
    /// fixtures and reads of the tree only what its own lists name, so a lane that runs it is not
    /// keyed by every file the check reads. The gate's [`Gate::reads`] where it declares none.
    fn selftest_reads(&self) -> Option<Reads> {
        self.reads()
    }

    /// Hold the tree to the rule.
    fn check(&self, cx: &Context) -> Report;

    /// Drive every rule over fixtures, in both directions, and the gate's own lists over the
    /// tree.
    fn selftest(&self, cx: &Context) -> Report;

    /// What the gate finds in `tree` that `moved` could have put there: the rule of its check,
    /// asked only of what the moved paths reach, in under a second, since the commit hook asks it
    /// (`change.rs`). None when no moved path is its subject, and for a gate that answers no
    /// change. The same question is asked of a parent of the change with the same `moved`, so
    /// what that one already had is not laid on the change. A gate that cannot reach its verdict
    /// in that time screens here, and judges in [`Gate::change_whole`].
    fn change(&self, _tree: &Corpus, _moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        None
    }

    /// What the gate finds in `tree` that the one tree `parent` did not have, by the rule that
    /// compares two trees: for a gate whose verdict is such a comparison, which one tree alone
    /// cannot give and [`Gate::change`] cannot subtract. The commit hook asks it (`change.rs`) of
    /// each parent in turn and refuses what is found against every one of them, so a merge is not
    /// charged with what a side brought. `merge` says the change has more than one parent.
    /// `parts` keeps what the gate read of each file. None when no moved path is its subject, and
    /// for a gate that compares no trees.
    fn change_from(
        &self,
        _tree: &Corpus,
        _parent: &Corpus,
        _moved: &Moved,
        _merge: bool,
        _parts: &Parts<'_>,
    ) -> Option<Result<Vec<Found>, String>> {
        None
    }

    /// The verdict of a gate whose [`Gate::change`] is a screen, which may find what the rule
    /// does not: asked only where the screen finds something no parent has, and its answer stands
    /// in place of the screen's. None for a gate whose screen is its verdict.
    fn change_whole(&self, _tree: &Corpus, _moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        None
    }

    /// What the gate holds to what main holds: each count of `tree` by its name, by the one
    /// rule the gate counts by. `wz-verify counts` asks it of the tree a landing puts on main and of
    /// main's tip, and `scripts/lib/held_counts.py` compares the two, so no source states a number
    /// that two landings meet in. None for a gate that holds none. One that reads the whole tree asks
    /// `parts` for what each file gives it.
    fn counts(&self, _tree: &Corpus, _parts: &Parts) -> Option<Result<Tallies, String>> {
        None
    }

    /// What [`Gate::counts`] reads of the tree. A count is kept by its content (`counts.rs`), so a
    /// count that reads less than the gate's run says so here, and is not made again for the rest.
    fn count_reads(&self) -> Option<Reads> {
        self.reads()
    }

    /// Print what the gate finds, of `which` or of everything when it is empty. Only a gate
    /// that [`Gate::lists`] is asked.
    fn list(&self, _cx: &Context, _which: &str) -> Report {
        Report::default()
    }

    /// The script's argparse, as a table: by default [`STANDARD_LISTING`] when the gate
    /// [`Gate::lists`], else [`STANDARD`]. A port states its own to print the script's
    /// description and help strings.
    fn cli(&self) -> Cli {
        if self.lists() {
            STANDARD_LISTING
        } else {
            STANDARD
        }
    }

    /// The script's `main` over its own argv (without the program name): what it prints and its
    /// exit code. The default is [`standard_main`]; a gate with options of its own overrides it.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        standard_main(self, cx, argv)
    }
}

/// What a change moves: the paths whose content is that of none of its parents.
#[derive(Debug, Default)]
pub struct Moved {
    /// Every such path, one the change removes too.
    pub paths: BTreeSet<String>,
    /// Those of `paths` no parent holds.
    pub added: BTreeSet<String>,
}

#[cfg(test)]
impl Moved {
    /// A change that moves `paths`, all of which a parent holds.
    pub fn of(paths: &[&str]) -> Moved {
        Moved {
            paths: paths.iter().map(ToString::to_string).collect(),
            added: BTreeSet::new(),
        }
    }
}

/// One finding of [`Gate::change`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// What it is about, without what an unrelated edit moves (a line number, a trail of
    /// calls): a parent that has a finding of this key has this finding.
    pub key: String,
    pub text: String,
}

impl Found {
    /// The finding whose text is `<file>:<line>: ...`, its key without the line; the key of any
    /// other text is the text.
    pub fn at_line(text: String) -> Found {
        let mut parts = text.splitn(3, ':');
        let key = match (parts.next(), parts.next(), parts.next()) {
            (Some(file), Some(line), Some(rest)) if line.bytes().all(|b| b.is_ascii_digit()) => {
                format!("{file}:{rest}")
            }
            _ => text.clone(),
        };
        Found { key, text }
    }
}

/// One count of [`Gate::counts`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// What holds it, and how many each holds.
    pub held: BTreeMap<String, usize>,
    /// What a change does in place of raising it.
    pub repair: String,
    /// What holds it is where what is owed lies, or its size, and the sum alone is held to main's:
    /// text that moves takes it from one holder to another. Otherwise each holder is what is owed,
    /// and one main does not have is refused though another went.
    pub summed: bool,
    /// Why a holder is owed by nobody, where the tree says so (the `allow` of a census row). It
    /// answers for a holder main does not have only in words main's tree does not say of it: what
    /// main says already was said of places that went, and lets no others in. A summed count reads
    /// none.
    pub answers: BTreeMap<String, String>,
}

/// The counts of a gate by their names.
pub type Tallies = BTreeMap<String, Tally>;

/// What a check of one tree says beside a count: the tree alone neither holds it nor breaks it.
pub const NO_BASE: &str = "one tree has no base to compare a count with: a landing is held to \
    main's (scripts/lib/held_counts.py)";

impl Tally {
    pub fn total(&self) -> usize {
        self.held.values().sum()
    }
}

/// The program name a gate's usage and errors give: the script's file name, as argparse gives
/// it, while the tree holds the script; the command that replaced it once it is retired.
pub fn prog<G: Gate + ?Sized>(gate: &G) -> &'static str {
    match gate.origin() {
        Origin::Script(path) => path.rsplit('/').next().unwrap_or(path),
        Origin::Retired(command) => command,
    }
}

/// The argparse of a gate that takes `--check` and `--selftest`, with no description or help
/// strings: what a gate is read with until its port states its own.
pub const STANDARD: Cli = Cli {
    description: None,
    args: &[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--selftest"], "selftest"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// [`STANDARD`] and `--list [LIMIT]` (`nargs="?"`, `const=""`).
pub const STANDARD_LISTING: Cli = Cli {
    description: None,
    args: &[
        Arg::flag(&["--check"], "check"),
        Arg::flag(&["--selftest"], "selftest"),
        Arg::optional(&["--list"], "list", Some("")).metavar("LIMIT"),
    ],
    groups: &[],
    epilog: None,
    add_help: true,
    raw_description: false,
};

/// The `main` of a gate that takes `--check`, `--selftest` and maybe `--list [LIMIT]`: its argv
/// read by [`Gate::cli`], then `--selftest` before `--list` before `--check`, and
/// `ap.error` when none is given.
pub fn standard_main<G: Gate + ?Sized>(gate: &G, cx: &Context, argv: &[String]) -> Report {
    let prog = prog(gate);
    let cli = gate.cli();
    let args = match cli.parse(prog, argv) {
        Ok(args) => args,
        Err(stop) => return stop.into(),
    };
    if args.flag("selftest") {
        return gate.selftest(cx);
    }
    if gate.lists() {
        if let Some(which) = args.value("list") {
            return gate.list(cx, which);
        }
    }
    if !args.flag("check") {
        let wanted = if gate.lists() {
            "state --check, --selftest or --list"
        } else {
            "state --check or --selftest"
        };
        return cli.error(prog, wanted).into();
    }
    gate.check(cx)
}

/// What every gate of one process shares: the tree, its one corpus and the tracer that records
/// what a run reads of both and of what lies beyond them.
pub struct Context {
    root: PathBuf,
    corpus: OnceLock<Result<Corpus, Error>>,
    tracer: Tracer,
    /// What the standard input holds where the context was handed it ([`Context::fed`]); the
    /// process's otherwise.
    input: Option<Vec<u8>>,
    /// Whether the tree's `cargo tree` is answered from the machine's kept answers.
    keeping: bool,
    /// What tells what the grammar reads of the tree's files, where a context has it.
    readings: Option<Arc<Readings>>,
    /// Where what each file gives a gate is kept, where a context has it.
    of_files: Option<Arc<OfFiles>>,
}

impl Context {
    pub fn new(root: PathBuf) -> Self {
        Context {
            root,
            corpus: OnceLock::new(),
            tracer: Tracer::default(),
            input: None,
            keeping: false,
            readings: None,
            of_files: None,
        }
    }

    /// This context with the machine's kept answers of `cargo tree` ([`CargoAnswers`]), what the
    /// grammar read of a file told by `readings` and what a file gave a gate by `of_files`, which
    /// the command line asks and no test does: a test's verdict takes nothing another process left.
    pub fn keeping(
        mut self,
        readings: Option<Arc<Readings>>,
        of_files: Option<Arc<OfFiles>>,
    ) -> Self {
        self.keeping = true;
        self.readings = readings;
        self.of_files = of_files;
        self
    }

    /// Where `gate` keeps what each file gave it, of this tree and of another a run reads.
    pub fn parts(&self, gate: &'static str) -> Parts<'_> {
        let kept = self.of_files.as_ref();
        kept.map_or_else(Parts::none, |kept| kept.parts(gate))
    }

    /// What `of` makes of each of `paths` by the file alone, in their order. Of a file whose bytes
    /// `gate` was given before by the same sources, it is told again where this context keeps it. The
    /// error names a path the tree holds no readable file at.
    pub fn of_files<T: Serialize + DeserializeOwned + Send>(
        &self,
        gate: &'static str,
        paths: &[String],
        of: impl Fn(&SourceFile) -> T + Sync,
    ) -> Result<Vec<T>, String> {
        let corpus = self.corpus().map_err(|e| e.to_string())?;
        let made = self
            .parts(gate)
            .of_files(corpus, paths, |file| Some(of(file)));
        let mut made: BTreeMap<String, T> = made.into_iter().collect();
        let unread = |path: &String| match corpus.text(path) {
            Err(e) => format!("{path}: {e}"),
            Ok(_) => format!("{path}: not a file of the tree"),
        };
        let mut each = Vec::with_capacity(paths.len());
        for path in paths {
            each.push(made.remove(path).ok_or_else(|| unread(path))?);
        }
        Ok(each)
    }

    /// What tells what the grammar reads of a file, for another tree a run reads.
    pub fn readings(&self) -> Option<Arc<Readings>> {
        self.readings.clone()
    }

    /// This context with `input` as its standard input, as a lane that pipes it to the gate.
    #[cfg(test)]
    pub fn fed(mut self, input: Vec<u8>) -> Self {
        self.input = Some(input);
        self
    }

    /// The standard input, read to its end and recorded as a read of [`STDIN`]. What was read
    /// before an error stops the read is what it holds.
    #[expect(
        clippy::disallowed_methods,
        reason = "the one reader of the standard input, traced by the context's tracer"
    )]
    pub fn stdin(&self) -> Vec<u8> {
        self.tracer.record(Read::Outside(STDIN.to_string()));
        if let Some(input) = &self.input {
            return input.clone();
        }
        let mut input = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut input);
        input
    }

    /// The top level of the tree, recorded as a read of its location ([`LOCATION`]): what a run
    /// prints of it no digest of the tree holds.
    pub fn root(&self) -> &Path {
        self.tracer.record(Read::Outside(LOCATION.to_string()));
        &self.root
    }

    /// A context over the tree at `root`, another than this one's, read as `what`: what a run
    /// reads through it is recorded in this context's run as reads of `what` ([`Tracer::beyond`]).
    pub fn elsewhere(&self, root: PathBuf, what: &str) -> Context {
        self.tracer.record(Read::Outside(what.to_string()));
        Context {
            root,
            corpus: OnceLock::new(),
            tracer: self.tracer.beyond(what),
            input: self.input.clone(),
            keeping: self.keeping,
            readings: self.readings(),
            of_files: self.of_files.clone(),
        }
    }

    /// What records the reads of a run ([`held_main`]), and reads the environment and what lies
    /// outside the tree for it.
    pub fn tracer(&self) -> &Tracer {
        &self.tracer
    }

    /// The tree, read once for every gate of the process: the work tree when the root is a
    /// checkout's top level, else the files on the disk under it, as an unpacked archive of a
    /// commit holds them ([`Corpus::directory`]).
    #[expect(
        clippy::disallowed_methods,
        reason = "the one reader of the context's tree, traced by its tracer"
    )]
    pub fn corpus(&self) -> Result<&Corpus, Error> {
        self.corpus
            .get_or_init(|| {
                let answers = self.keeping.then(CargoAnswers::of_this_machine).flatten();
                Corpus::directory(&self.root).map(|corpus| {
                    corpus
                        .traced(self.tracer.clone())
                        .keeping(answers)
                        .reading(self.readings())
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    /// What `question`, one of `wz-round-prose`, answers of this tree.
    pub fn asked<T>(&self, question: impl FnOnce(&Of) -> T) -> T {
        question(&Of {
            root: &self.root,
            tracer: &self.tracer,
            corpus: &|| self.corpus(),
        })
    }
}

/// The argv of a run of a gate's selftest alone, the one run [`Gate::selftest_reads`] declares.
pub const SELFTEST: &str = "--selftest";

/// What the port of `gate` declares a run over `argv` reads: [`Gate::selftest_reads`] for a run
/// whose argv is [`SELFTEST`] and nothing else, [`Gate::reads`] for any other.
pub fn declared_reads<G: Gate + ?Sized>(gate: &G, argv: &[String]) -> Option<Reads> {
    if selftest_alone(argv) {
        gate.selftest_reads()
    } else {
        gate.reads()
    }
}

/// Whether `argv` runs a gate's selftest alone ([`SELFTEST`]).
fn selftest_alone(argv: &[String]) -> bool {
    matches!(argv, [only] if only == SELFTEST)
}

/// `gate.main` over `argv` with what it reads recorded and, where its port declares what a run
/// over that argv reads ([`declared_reads`]), held to the declaration: each read it does not
/// cover is a line `gate <name> read <what> outside its READS` on stderr, and fails the run.
pub fn held_main<G: Gate + ?Sized>(gate: &G, cx: &Context, argv: &[String]) -> Report {
    held_run(gate, cx, argv).0
}

/// [`held_main`], and what the run read.
pub fn held_run<G: Gate + ?Sized>(
    gate: &G,
    cx: &Context,
    argv: &[String],
) -> (Report, BTreeSet<Read>) {
    let (mut report, reads) = traced_main(gate, cx, argv);
    let which = if selftest_alone(argv) && gate.selftest_reads() != gate.reads() {
        "SELFTEST_READS"
    } else {
        "READS"
    };
    if let Some(declared) = declared_reads(gate, argv) {
        for read in reads.iter().filter(|read| !declared.covers(read)) {
            report.err(format!(
                "gate {} read {read} outside its {which}",
                gate.name()
            ));
            report.code = report.code.max(1);
        }
    }
    (report, reads)
}

/// The arguments a lane runs `gate` with ([`Gate::check_args`]), as a command line gives them.
pub fn default_args(gate: &dyn Gate) -> Vec<String> {
    gate.check_args()
        .iter()
        .map(|arg| arg.to_string())
        .collect()
}

/// `gate.main` over `argv`, and what the run read.
pub fn traced_main<G: Gate + ?Sized>(
    gate: &G,
    cx: &Context,
    argv: &[String],
) -> (Report, BTreeSet<Read>) {
    cx.tracer().begin();
    let report = gate.main(cx, argv);
    (report, cx.tracer().end())
}

/// The top level of this repository, whose sources hold this crate.
#[cfg(test)]
pub fn this_repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(3)
        .expect("the crate lives at tools/wz-verify/wz-verify")
        .to_path_buf()
}

/// The declaration, as rustfmt writes `const READS`, that covers `reads` and no more than it
/// must: the graph where one was asked about; each path read and directory listed that is under
/// no other of them; every variable and everything outside.
#[cfg(test)]
pub fn covering(reads: &BTreeSet<Read>) -> String {
    let places: BTreeSet<&str> = reads.iter().filter_map(Read::place).collect();
    let under = |path: &str, dir: &str| {
        dir.is_empty()
            || path
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let named = |items: Vec<&str>| {
        items
            .iter()
            .map(|item| format!("{item:?}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let paths = places
        .iter()
        .copied()
        .filter(|path| !places.iter().any(|dir| dir != path && under(path, dir)))
        .collect();
    let env = reads
        .iter()
        .filter_map(|read| match read {
            Read::Env(name) => Some(name.as_str()),
            _ => None,
        })
        .collect();
    let outside = reads
        .iter()
        .filter_map(|read| match read {
            Read::Outside(what) => Some(what.as_str()),
            _ => None,
        })
        .collect();
    let graph = reads.iter().any(|read| matches!(read, Read::Graph(_)));
    format!(
        "pub const READS: Reads = Reads {{\n    graph: {graph},\n    paths: &[{}],\n    env: &[{}],\n    outside: &[{}],\n}};\n",
        named(paths),
        named(env),
        named(outside)
    )
}

/// A run a lane makes of a gate ([`Gate::lane_runs`]): its arguments, which name the files the
/// lane wrote for it, and what the lane pipes to its standard input.
#[cfg(test)]
pub struct LaneRun {
    pub argv: Vec<String>,
    pub stdin: Vec<u8>,
    /// The exit code with which this run says it read and judged everything and a figure it holds
    /// is not measured yet, where the gate has one: a verdict of this run alone, since the same
    /// code of another gate says it could not measure at all.
    pub unmeasured: Option<u8>,
}

#[cfg(test)]
impl LaneRun {
    /// A run over `argv` with nothing on its standard input.
    pub fn of(argv: &[&str]) -> LaneRun {
        LaneRun {
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            stdin: Vec::new(),
            unmeasured: None,
        }
    }

    /// The run, which says with `code` that a figure is not measured yet.
    pub fn unmeasured_with(self, code: u8) -> LaneRun {
        LaneRun {
            unmeasured: Some(code),
            ..self
        }
    }
}

/// `text` written to `name` under `scratch`, as a lane writes a file it hands a gate: the
/// path, to name on the run's command line.
#[cfg(test)]
pub fn lane_file(scratch: &Path, name: &str, text: &str) -> String {
    let path = scratch.join(name);
    std::fs::write(&path, text).expect("a file the lane hands the gate");
    path.display().to_string()
}

/// `gate` over this repository in each form a lane runs it in, its check, its selftest, its
/// listing where it lists and its other lane forms ([`Gate::lane_forms`], [`Gate::lane_runs`]),
/// held to what its port declares a run reads: `READS` covers every run, and the selftest alone is
/// held to `SELFTEST_READS` too ([`declared_reads`]). A run that gives no verdict fails
/// ([`JUDGED`]), as does a read a declaration does not cover, and a port that declares no
/// `READS`, each with the declaration that covers what the runs read ([`covering`]),
/// of every run and of the selftest alone. A gate that holds a count ([`Gate::counts`]) counts the
/// commit this tree stands on too, which no lane but a landing's asks of it. A run whose pass is
/// kept is made again over a tree that holds nothing else as it is ([`crate::apart`]), and says the
/// same there. A hold that found nothing stands while what its gate reads does
/// ([`hold_unless_kept`]).
#[cfg(test)]
pub fn hold_over_this_repository(gate: &'static dyn Gate) {
    static RECORDS: LazyLock<Option<Records>> =
        LazyLock::new(|| Records::of_this_machine(HOLDS).filter(|_| !cfg!(windows)));
    let held = hold_unless_kept(
        RECORDS.as_ref(),
        &THIS_BINARY,
        gate,
        &this_repository(),
        // Beside the build's products, on the disk of the checkout where it holds them, so a tree
        // is links and no copy.
        || hold_within(gate, HOLD_RUN_LIMIT, Some(Path::new(env!("OUT_DIR")))),
    );
    if !held {
        let name = gate.name();
        wz_corpus::hold::note(&format!(
            "{HOLD} hold {name}: held over this content before"
        ));
    }
}

/// The name of what this test binary holds: its bytes, since a build says no digest of its sources.
#[cfg(test)]
#[expect(
    clippy::disallowed_methods,
    reason = "the binary is read before any run of a gate, in no run's record"
)]
static THIS_BINARY: LazyLock<String> = LazyLock::new(|| {
    let bytes = std::env::current_exe().and_then(std::fs::read);
    ObjectId::of_blob(&bytes.expect("this test binary reads")).to_string()
});

/// How much time of its own (`wz_corpus::own_time`) one run of a hold over this repository may take
/// without saying it got further (`wz_corpus::hold::got_further`) before the hold fails and
/// leaves it running. A run that never ends would otherwise hold the
/// whole test run, and with it every other hold's result, until whatever runs it gives up. A busy
/// machine moves no verdict: what it keeps a run waiting is not the run's. Twelve minutes is over
/// twice the longest run of a gate that ends, as each hold writes it: 348 s,
/// `prose_named_identifier_gate --check` in a debug build with eight holds at once.
#[cfg(test)]
pub const HOLD_RUN_LIMIT: std::time::Duration = std::time::Duration::from_secs(720);

/// What a run that did not pass printed from its first line that says `FAIL`, which with the
/// lines under it is what the gate judged, at most [`FAILED_LINES`] lines; its last lines when no
/// line says `FAIL`. The word alone: a gate that lists what it ran names a verdict of one
/// (`FAILING`) far above its findings.
#[cfg(test)]
fn failed_lines(report: &Report) -> String {
    let all: Vec<&str> = report.stdout.lines().chain(report.stderr.lines()).collect();
    let says_fail = |line: &&str| {
        line.split(|c: char| !c.is_alphanumeric() && c != '_')
            .any(|word| word == "FAIL")
    };
    let from = all
        .iter()
        .position(says_fail)
        .unwrap_or(all.len().saturating_sub(FAILED_LINES));
    all[from..all.len().min(from + FAILED_LINES)].join("\n")
}

/// How many of a failed run's lines its hold writes.
#[cfg(test)]
const FAILED_LINES: usize = 40;

/// [`hold_over_this_repository`] with each run given `limit`: a run past it is a finding of the
/// gate, its argv and the time it was given. Each hold writes, beside its findings and as they
/// are, the number of its runs and its longest, so the limit can be held to what runs take, and
/// each run's exit code. A run that gave no verdict ([`JUDGED`]) is a finding too, with what it
/// printed: it may have ended before it read anything. One that failed the tree is written and is
/// none: the lane that runs that form fails on it, and a hold red with it would hide, behind a
/// finding another lane carries, a read of its own gate that no other run looks for. Where
/// `apart` names a directory, each run handed no input is made again over a tree made there.
#[cfg(test)]
fn hold_within(gate: &'static dyn Gate, limit: std::time::Duration, apart: Option<&Path>) {
    for fixture in gate.fixtures() {
        if let Err(why) = ensure_fixture(fixture) {
            wz_corpus::hold::failed(
                HOLD,
                gate.name(),
                &format!(
                    "its input, the fixture `{fixture}` (scripts/lib/fixtures.toml), could not be \
                     made, so no run of it was held: {why}"
                ),
            );
        }
    }
    let words = |form: &[&str]| form.iter().map(|arg| arg.to_string()).collect();
    let mut forms: Vec<Vec<String>> = vec![words(gate.hold_args())];
    if gate.takes_selftest() {
        forms.push(words(&[SELFTEST]));
    }
    if gate.lists() {
        forms.push(words(&["--list"]));
    }
    forms.extend(gate.lane_forms().iter().map(|form| words(form)));
    let scratch = wz_corpus::scratch::TempDir::new("wz-verify-lane-runs-")
        .expect("a scratch directory for the lane's runs");
    let runs = forms
        .into_iter()
        .map(|argv| LaneRun {
            argv,
            stdin: Vec::new(),
            unmeasured: None,
        })
        .chain(gate.lane_runs(&scratch.path));
    let mut every = BTreeSet::new();
    let mut selftest = BTreeSet::new();
    let mut uncovered = Vec::new();
    let mut longest = (std::time::Duration::ZERO, String::new());
    let mut count = 0;
    let mut exits = Vec::new();
    let mut failing = Vec::new();
    let mut unjudged = Vec::new();
    let mut said = Vec::new();
    for run in runs {
        let argv = run.argv.clone();
        let fed = !run.stdin.is_empty();
        let unmeasured = run.unmeasured;
        let traced = wz_corpus::hold::within(limit, move || {
            let cx = Context::new(this_repository()).fed(run.stdin);
            let (report, reads) = traced_main(gate, &cx, &run.argv);
            (report, reads)
        });
        let ((report, reads), took) = match traced {
            Ok(done) => done,
            Err(took) => wz_corpus::hold::failed(
                HOLD,
                gate.name(),
                &format!(
                    "the run `{}` was still going after {:.1}s, past the limit of {:?} of one run \
                     (HOLD_RUN_LIMIT); it is left running",
                    argv.join(" "),
                    took.as_secs_f64(),
                    limit
                ),
            ),
        };
        let (code, failed) = (report.code, failed_lines(&report));
        count += 1;
        exits.push(format!("`{}` {code}", argv.join(" ")));
        if code != 0 {
            let run = format!("`{}` exited {code}:\n{failed}", argv.join(" "));
            if JUDGED.contains(&code) || unmeasured == Some(code) {
                failing.push(run);
            } else {
                unjudged.push(run);
            }
        }
        if took >= longest.0 {
            longest = (took, argv.join(" "));
        }
        for (declared, which) in [
            (gate.reads(), "READS"),
            (declared_reads(gate, &argv), "SELFTEST_READS"),
        ] {
            let Some(declared) = declared else { continue };
            uncovered.extend(
                reads
                    .iter()
                    .filter(|read| !declared.covers(read))
                    .map(|read| format!("{} read {read} outside its {which}", argv.join(" "))),
            );
        }
        if selftest_alone(&argv) {
            selftest.extend(reads.iter().cloned());
        }
        every.extend(reads);
        if !fed {
            said.push(crate::apart::Said { argv, report });
        }
    }
    uncovered.sort();
    uncovered.dedup();
    let name = gate.name();
    wz_corpus::hold::note(&format!(
        "{HOLD} hold {name}: {count} run(s), the longest `{}` {:.1}s of a limit of {:?}; exits {}",
        longest.1,
        longest.0.as_secs_f64(),
        limit,
        exits.join(", ")
    ));
    if !failing.is_empty() {
        wz_corpus::hold::note(&format!(
            "{HOLD} hold {name}: {} of them failed this repository, which the lane running each \
             fails on and this hold does not:\n{}",
            failing.len(),
            failing.join("\n")
        ));
    }
    if gate.reads().is_none() {
        wz_corpus::hold::failed(
            HOLD,
            name,
            &format!(
                "declares no READS; what its runs over this repository read:\n{}",
                covering(&every)
            ),
        );
    }
    let mut found = Vec::new();
    if !gate.takes_selftest() {
        let cx = Context::new(this_repository());
        let (report, _) = traced_main(gate, &cx, &[SELFTEST.to_string()]);
        if report.code == 0 {
            found.push(format!(
                "its command line passed `{SELFTEST}`, which its port says it does not take \
                 (`Gate::takes_selftest`): a lane may run that form, so its hold must"
            ));
        }
    }
    let counts = crate::counts::command(&this_repository(), &[gate], &["HEAD".to_string()], None);
    if counts.code != 0 {
        found.push(format!(
            "it cannot count the commit this tree stands on, so a landing on it is refused:\n{}",
            counts.stderr
        ));
    }
    // What a landing that moves what the gate counts pays for it.
    for line in counts
        .stderr
        .lines()
        .filter(|line| line.starts_with("counts: "))
    {
        wz_corpus::hold::note(&format!("{HOLD} hold {line}"));
    }
    if !unjudged.is_empty() {
        found.push(format!(
            "{} of its {count} run(s) over this repository gave no verdict, so what each would have \
             read is not held:\n{}",
            unjudged.len(),
            unjudged.join("\n")
        ));
    }
    if !uncovered.is_empty() {
        found.push(format!(
            "runs over this repository read outside what its port declares:\n{}\n\
             what covers every form (READS):\n{}\n\
             what covers the selftest alone (SELFTEST_READS):\n{}",
            uncovered.join("\n"),
            covering(&every),
            covering(&selftest).replacen("const READS", "const SELFTEST_READS", 1)
        ));
    }
    let strays = apart.map_or_else(Vec::new, |scratch| {
        crate::apart::strays(gate, &this_repository(), &said, scratch, limit)
    });
    if !strays.is_empty() {
        found.push(format!(
            "reads what its port does not declare, so a pass of it would be kept over a tree that \
             moved:\n{}",
            strays.join("\n")
        ));
    }
    if !found.is_empty() {
        wz_corpus::hold::failed(HOLD, name, &found.join("\n"));
    }
}

/// The exit codes a run says a verdict with, it passes or it fails ([`Report::code`]), beside the
/// one a lane's run may have of its own ([`LaneRun::unmeasured`]). A gate that could not read its
/// input exits 1 as well ([`Report::refused`]), and its lane fails on that too.
#[cfg(test)]
const JUDGED: [u8; 2] = [0, 1];

/// The tool a hold over this repository names in what it finds (`wz_corpus::hold::finding`).
#[cfg(test)]
const HOLD: &str = "wz-verify";

/// What `fixtures.py` prints in front of the reason it could not make a fixture.
#[cfg(test)]
const FIXTURE_FAIL: &str = "fixtures: FAIL ";

/// Fixture `name` made present in this repository by the program the lanes and the tests of the
/// tree ask (`python3 scripts/lib/fixtures.py ensure`), or the reason it gave that it could not be.
#[cfg(test)]
fn ensure_fixture(name: &str) -> Result<(), String> {
    let root = this_repository();
    let out = wz_corpus::Tracer::default()
        .outside("the fixture program")
        .command("python3")
        .arg(root.join("scripts/lib/fixtures.py"))
        .args(["ensure", name])
        .current_dir(&root)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::inherit())
        .output()
        .map_err(|e| format!("python3 scripts/lib/fixtures.py did not start: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Err(text
        .lines()
        .find_map(|line| line.strip_prefix(FIXTURE_FAIL))
        .map_or_else(
            || {
                format!(
                    "`fixtures.py ensure {name}` ended with {} and gave no reason",
                    out.status
                )
            },
            str::to_string,
        ))
}

/// A site a gate allows: a file pattern (`fnmatch`), the innermost item (`*` for any) and the
/// reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Site {
    pub pattern: &'static str,
    pub item: &'static str,
    pub reason: &'static str,
}

/// `(pattern, item)`, the key a list holds a site once by.
pub type SiteKey = (&'static str, &'static str);

impl Site {
    pub const fn new(pattern: &'static str, item: &'static str, reason: &'static str) -> Self {
        Site {
            pattern,
            item,
            reason,
        }
    }

    /// Whether the site allows a read at `path` in `item`.
    pub fn allows(&self, path: &str, item: &str) -> bool {
        fnmatch(self.pattern, path) && (self.item == "*" || self.item == item)
    }

    /// Whether the site names one place, and so is stale when nothing is read there.
    pub fn is_exact(&self) -> bool {
        !self.pattern.contains('*') && self.item != "*"
    }

    /// The key a list holds the site once by.
    pub fn key(&self) -> SiteKey {
        (self.pattern, self.item)
    }
}

/// The findings a list of sites earns on its own: a site that states no reason, a site listed
/// twice. `kind` names the list in the message (`allowed`, `own-snapshot`).
pub fn list_findings(kind: &str, sites: &[Site]) -> Vec<String> {
    let mut findings = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for site in sites {
        if site.reason.trim().is_empty() {
            findings.push(format!(
                "the {kind} site {} :: {} states no reason",
                site.pattern, site.item
            ));
        }
        if !seen.insert(site.key()) {
            findings.push(format!(
                "the {kind} site {} :: {} is listed twice",
                site.pattern, site.item
            ));
        }
    }
    findings
}

/// The sites of a gate's list over the real tree: each exact pattern names a file the tree has,
/// and each states its item and its reason.
pub fn list_holds(corpus: &Corpus, kind: &str, sites: &[Site]) -> Vec<String> {
    let mut failures = Vec::new();
    for site in sites {
        if !site.pattern.contains('*') && corpus.file(site.pattern).is_none() {
            failures.push(format!(
                "{kind} names {}, which is not a file",
                site.pattern
            ));
        }
        if site.reason.trim().is_empty() || site.item.is_empty() {
            failures.push(format!(
                "{kind} entry {} :: {} is incomplete",
                site.pattern, site.item
            ));
        }
    }
    failures
}

#[cfg(test)]
mod tests {
    use super::{
        declared_reads, failed_lines, held_main, hold_within, list_findings, prog, this_repository,
        Context, Gate, LaneRun, Origin, Reads, Report, Site, FAILED_LINES, SELFTEST,
    };
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};
    use wz_corpus::Read;

    /// Red if a hold of a run that did not pass leaves out the lines that say why, or writes more
    /// than its bound of them.
    #[test]
    fn a_failed_runs_hold_writes_from_its_first_fail_line_or_its_last_lines() {
        let report = Report {
            stdout: "  counted 3\n  FAIL one\n  - the first\n".to_string(),
            stderr: "  FAIL two\n".to_string(),
            code: 1,
        };
        assert_eq!(
            failed_lines(&report),
            "  FAIL one\n  - the first\n  FAIL two"
        );
        let listed = Report {
            stdout: "gate: FAILING a.py\ngate: SAME b.py\ngate: FAIL -- one\n  - why\n".to_string(),
            stderr: String::new(),
            code: 1,
        };
        // Red if a listed verdict is taken for the line the findings start at.
        assert_eq!(failed_lines(&listed), "gate: FAIL -- one\n  - why");
        let long = Report {
            stdout: format!("FAIL\n{}", "  - more\n".repeat(FAILED_LINES * 2)),
            stderr: String::new(),
            code: 1,
        };
        assert_eq!(failed_lines(&long).lines().count(), FAILED_LINES);
        let quiet = Report {
            stdout: (0..FAILED_LINES + 5)
                .map(|n| format!("line {n}\n"))
                .collect(),
            stderr: String::new(),
            code: 2,
        };
        let shown = failed_lines(&quiet);
        assert_eq!(shown.lines().count(), FAILED_LINES);
        assert!(shown.ends_with(&format!("line {}", FAILED_LINES + 4)));
    }

    /// A gate whose every mode says which it is.
    struct Probe {
        lists: bool,
    }

    impl Gate for Probe {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/probe_gate.py")
        }

        fn lists(&self) -> bool {
            self.lists
        }

        fn check(&self, _cx: &Context) -> Report {
            let mut report = Report::default();
            report.out("check");
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            let mut report = Report::default();
            report.out("selftest");
            report
        }

        fn list(&self, _cx: &Context, which: &str) -> Report {
            let mut report = Report::default();
            report.out(format!("list [{which}]"));
            report
        }
    }

    fn main(lists: bool, argv: &[&str]) -> Report {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
        Probe { lists }.main(&cx, &argv)
    }

    /// A gate that reads what it is told to in each mode, under the declarations it is given:
    /// its selftest's apart where `narrowed` is one.
    struct Reader {
        reads: Option<Reads>,
        narrowed: Option<Reads>,
        reading: Vec<Read>,
        exits: u8,
    }

    impl Gate for Reader {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/reader_gate.py")
        }

        fn reads(&self) -> Option<Reads> {
            self.reads
        }

        fn selftest_reads(&self) -> Option<Reads> {
            self.narrowed.or_else(|| self.reads())
        }

        fn check(&self, cx: &Context) -> Report {
            for read in &self.reading {
                cx.tracer().record(read.clone());
            }
            let mut report = Report {
                code: self.exits,
                ..Report::default()
            };
            report.out("checked");
            report
        }

        fn selftest(&self, cx: &Context) -> Report {
            for read in &self.reading {
                cx.tracer().record(read.clone());
            }
            Report::default()
        }
    }

    const DECLARED: Reads = Reads {
        graph: false,
        paths: &["crates/a", "docs/x.md"],
        env: &["WZ_X"],
        outside: &["the upstream checkout"],
    };

    #[test]
    fn a_declaration_covers_what_is_at_or_under_its_paths_and_what_it_names() {
        let covered = |read: Read| DECLARED.covers(&read);
        assert!(covered(Read::Path("crates/a".into())));
        assert!(covered(Read::Path("crates/a/src/lib.rs".into())));
        assert!(covered(Read::Listing("crates/a/src".into())));
        assert!(covered(Read::Path("docs/x.md".into())));
        assert!(covered(Read::Env("WZ_X".into())));
        assert!(covered(Read::Outside("the upstream checkout".into())));
        // Red when a sibling sharing a declared path's prefix, a parent's listing, or anything
        // the declaration does not name counts as covered.
        assert!(!covered(Read::Path("crates/ab/src/lib.rs".into())));
        assert!(!covered(Read::Path("docs/x.md.orig".into())));
        assert!(!covered(Read::Listing("crates".into())));
        assert!(!covered(Read::Listing(String::new())));
        assert!(!covered(Read::Graph("crates".into())));
        assert!(!covered(Read::Env("HOME".into())));
        assert!(!covered(Read::Outside("the working directory".into())));
        let whole = Reads {
            graph: true,
            paths: &[""],
            env: &[],
            outside: &[],
        };
        assert!(whole.covers(&Read::Listing(String::new())));
        assert!(whole.covers(&Read::Matching("**/*.rs".into())));
        assert!(covered(Read::Matching("crates/a/src/**/*.rs".into())));
        assert!(!covered(Read::Matching("crates/*/src/*.rs".into())));
        assert!(!covered(Read::Below("crates".into())));
        assert!(whole.covers(&Read::Path("any/where".into())));
        assert!(whole.covers(&Read::Graph(String::new())));
    }

    #[test]
    fn a_run_reading_outside_its_reads_fails_with_one_line_for_each_read() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv = ["--check".to_string()];
        let gate = Reader {
            reads: Some(DECLARED),
            narrowed: None,
            exits: 0,
            reading: vec![
                Read::Path("crates/a/src/lib.rs".into()),
                Read::Path("crates/b/src/lib.rs".into()),
                Read::Env("HOME".into()),
                Read::Env("WZ_X".into()),
            ],
        };
        let held = held_main(&gate, &cx, &argv);
        assert_eq!(held.stdout, "checked\n");
        assert_eq!(
            held.stderr,
            "gate reader_gate read crates/b/src/lib.rs outside its READS\n\
             gate reader_gate read $HOME outside its READS\n"
        );
        assert_eq!(held.code, 1);
        // Red when what the run read is held to nothing once the declaration covers it, or when
        // a gate that declares nothing is held at all.
        let covered = Reader {
            reads: Some(DECLARED),
            narrowed: None,
            exits: 0,
            reading: vec![Read::Path("crates/a/src/lib.rs".into())],
        };
        let undeclared = Reader {
            reads: None,
            narrowed: None,
            exits: 0,
            reading: vec![Read::Env("HOME".into())],
        };
        for gate in [covered, undeclared] {
            let held = held_main(&gate, &cx, &argv);
            assert_eq!((held.code, held.stderr.as_str()), (0, ""));
        }
        // Red when where the tree is goes unrecorded: a run that prints it prints what no
        // digest of the tree holds.
        cx.tracer().begin();
        let _ = cx.root();
        let got: Vec<Read> = cx.tracer().end().into_iter().collect();
        assert_eq!(got, [Read::Outside(wz_corpus::trace::LOCATION.into())]);
    }

    #[test]
    fn a_selftest_alone_is_held_to_its_own_declaration_and_every_other_run_to_reads() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let argv =
            |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
        let narrowed = Reads {
            graph: false,
            paths: &["docs/x.md"],
            env: &[],
            outside: &[],
        };
        let gate = Reader {
            reads: Some(DECLARED),
            narrowed: Some(narrowed),
            exits: 0,
            reading: vec![Read::Path("crates/a/src/lib.rs".into())],
        };
        let selftest = held_main(&gate, &cx, &argv(&[SELFTEST]));
        // Red when the selftest alone is held to READS: its key would hold every file the check
        // reads.
        assert_eq!(
            (selftest.code, selftest.stderr.as_str()),
            (
                1,
                "gate reader_gate read crates/a/src/lib.rs outside its SELFTEST_READS\n"
            )
        );
        // Red when a run with more words than the selftest's is held to the selftest's
        // declaration: `--selftest --check` may run anything.
        for other in [&["--check"][..], &[SELFTEST, "--check"][..]] {
            let held = held_main(&gate, &cx, &argv(other));
            assert_eq!((held.code, held.stderr.as_str()), (0, ""), "{other:?}");
            assert_eq!(declared_reads(&gate, &argv(other)), Some(DECLARED));
        }
        assert_eq!(declared_reads(&gate, &argv(&[SELFTEST])), Some(narrowed));
        // Red when a port that declares no selftest of its own has its selftest held to nothing.
        let plain = Reader {
            reads: Some(DECLARED),
            narrowed: None,
            exits: 0,
            reading: Vec::new(),
        };
        assert_eq!(declared_reads(&plain, &argv(&[SELFTEST])), Some(DECLARED));
    }

    /// A gate whose every run naps for `nap` and reads nothing; its check exits `check`, its
    /// selftest `selftest`.
    struct Napper {
        nap: std::time::Duration,
        check: u8,
        selftest: u8,
    }

    impl Gate for Napper {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/napping_gate.py")
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &[],
                env: &[],
                outside: &[],
            })
        }

        fn check(&self, _cx: &Context) -> Report {
            std::thread::sleep(self.nap);
            let mut report = Report {
                code: self.check,
                ..Report::default()
            };
            if self.check != 0 {
                report.err("napping-gate: FAIL -- the tree holds what the gate refuses");
            }
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report {
                code: self.selftest,
                ..Report::default()
            }
        }
    }

    /// The finding of a hold that failed.
    fn hold_finding<G: Gate + std::panic::RefUnwindSafe>(
        gate: &'static G,
        limit: std::time::Duration,
    ) -> String {
        std::panic::catch_unwind(|| hold_within(gate, limit, None))
            .expect_err("the hold fails")
            .downcast::<String>()
            .map(|text| *text)
            .unwrap_or_default()
    }

    #[test]
    fn a_hold_fails_on_a_run_without_a_verdict_and_leaves_a_red_one_to_its_lane() {
        use std::time::Duration;
        static RED_CHECK: Napper = Napper {
            nap: Duration::ZERO,
            check: 1,
            selftest: 0,
        };
        static NO_VERDICT: Napper = Napper {
            nap: Duration::ZERO,
            check: 1,
            selftest: 2,
        };
        // Red when a gate that fails this repository, and reads what it declares, fails its hold.
        hold_within(&RED_CHECK, Duration::from_secs(60), None);
        // Red when a run that gives no verdict (exit 2) is taken for one, or is not named with what
        // it exited, or the run beside it that only failed the tree is laid on the hold.
        let finding = hold_finding(&NO_VERDICT, Duration::from_secs(60));
        assert!(
            finding.starts_with(
                "napping_gate: 1 of its 2 run(s) over this repository gave no verdict"
            ) && finding.contains("`--selftest` exited 2")
                && !finding.contains("exited 1"),
            "{finding}"
        );
        // Red when a gate that fails this repository is not held to what it declares.
        let stray: &'static Reader = Box::leak(Box::new(Reader {
            reads: Some(DECLARED),
            narrowed: None,
            reading: vec![Read::Path("deploy/elsewhere.toml".into())],
            exits: 1,
        }));
        let finding = hold_finding(stray, Duration::from_secs(60));
        assert!(
            finding.contains("--check read deploy/elsewhere.toml outside its READS"),
            "{finding}"
        );
    }

    /// A gate whose lane runs its check, which exits `exits`, and says with `unmeasured` that a
    /// figure is not measured yet.
    struct Unfilled {
        exits: u8,
        unmeasured: u8,
    }

    impl Gate for Unfilled {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/unfilled_gate.py")
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &[],
                env: &[],
                outside: &[],
            })
        }

        fn hold_args(&self) -> &'static [&'static str] {
            &[SELFTEST]
        }

        fn lane_runs(&self, _scratch: &Path) -> Vec<LaneRun> {
            vec![LaneRun::of(self.check_args()).unmeasured_with(self.unmeasured)]
        }

        fn check(&self, _cx: &Context) -> Report {
            Report {
                code: self.exits,
                ..Report::default()
            }
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    #[test]
    fn a_hold_takes_a_lanes_word_for_the_code_of_a_figure_not_measured_yet() {
        use std::time::Duration;
        static WAITS: Unfilled = Unfilled {
            exits: 3,
            unmeasured: 3,
        };
        static COULD_NOT: Unfilled = Unfilled {
            exits: 2,
            unmeasured: 3,
        };
        // Red when a check that judged a table with a row not filled yet fails its gate's hold.
        hold_within(&WAITS, Duration::from_secs(60), None);
        // Red when the word covers a code it does not name.
        let finding = hold_finding(&COULD_NOT, Duration::from_secs(60));
        assert!(
            finding.starts_with(
                "unfilled_gate: 1 of its 3 run(s) over this repository gave no verdict"
            ) && finding.contains("`--check` exited 2"),
            "{finding}"
        );
    }

    /// A gate whose command line takes no `--selftest` (`refuses`: it exits 2 on it, as an
    /// argparse does) or, though it says so, runs one.
    struct Wordless {
        refuses: bool,
    }

    impl Gate for Wordless {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/wordless_gate.py")
        }

        fn takes_selftest(&self) -> bool {
            false
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &[],
                env: &[],
                outside: &[],
            })
        }

        fn check(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn selftest(&self, cx: &Context) -> Report {
            self.main(cx, &[SELFTEST.to_string()])
        }

        fn main(&self, cx: &Context, argv: &[String]) -> Report {
            if argv.iter().any(|arg| arg == SELFTEST) && self.refuses {
                return Report {
                    code: 2,
                    ..Report::default()
                };
            }
            self.check(cx)
        }
    }

    #[test]
    fn a_hold_runs_no_selftest_a_command_line_refuses_and_fails_one_it_takes() {
        use std::time::Duration;
        static REFUSES: Wordless = Wordless { refuses: true };
        static TAKES: Wordless = Wordless { refuses: false };
        // Red when the hold runs a selftest form no lane runs and fails on the refusal.
        hold_within(&REFUSES, Duration::from_secs(60), None);
        // Red when a gate that says it takes no selftest, and runs one, is held without it.
        let finding = hold_finding(&TAKES, Duration::from_secs(60));
        assert!(
            finding.starts_with("wordless_gate: its command line passed `--selftest`")
                && finding.contains("Gate::takes_selftest"),
            "{finding}"
        );
    }

    /// A gate whose lane makes a fixture present first: `fixture` names it.
    struct Needy {
        fixture: &'static [&'static str],
    }

    impl Gate for Needy {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/needy_gate.py")
        }

        fn fixtures(&self) -> &'static [&'static str] {
            self.fixture
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &[],
                env: &[],
                outside: &[],
            })
        }

        fn check(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    #[test]
    fn a_hold_fails_naming_a_fixture_it_cannot_have_before_it_runs_the_gate() {
        use std::time::Duration;
        static UNDECLARED: Needy = Needy {
            fixture: &["no-such-fixture"],
        };
        // Red when a fixture that cannot be made lets the runs go on (they all pass here), or
        // fails the hold without naming the fixture and the reason fixtures.py gave.
        let finding = hold_finding(&UNDECLARED, Duration::from_secs(60));
        assert!(
            finding.starts_with("needy_gate: its input, the fixture `no-such-fixture`")
                && finding.contains("no fixture is named 'no-such-fixture'"),
            "{finding}"
        );
    }

    #[test]
    fn every_fixture_a_gate_asks_its_hold_for_is_one_the_tree_declares() {
        let path = this_repository().join("scripts/lib/fixtures.toml");
        let text = wz_corpus::Tracer::default()
            .outside("the fixture declaration")
            .read_to_string(&path)
            .expect("the fixture declaration reads");
        let decl: toml::Table = text.parse().expect("the fixture declaration is TOML");
        let declared: BTreeSet<&str> = decl
            .get("fixture")
            .and_then(toml::Value::as_array)
            .expect("the declaration holds a fixture array")
            .iter()
            .filter_map(|fixture| fixture["name"].as_str())
            .collect();
        let asked: Vec<(&str, &str)> = crate::gates::ALL
            .iter()
            .flat_map(|gate| gate.fixtures().iter().map(move |name| (gate.name(), *name)))
            .collect();
        // Red when no gate asks for a fixture, which would leave this test holding nothing.
        assert!(!asked.is_empty(), "no gate names a fixture its lane makes");
        let undeclared: Vec<&(&str, &str)> = asked
            .iter()
            .filter(|(_, name)| !declared.contains(name))
            .collect();
        // Red when a gate names a fixture scripts/lib/fixtures.toml does not declare.
        assert!(undeclared.is_empty(), "{undeclared:?}");
    }

    #[test]
    fn a_hold_fails_on_a_run_past_its_limit_and_names_it() {
        use std::time::Duration;
        static SLOW: Napper = Napper {
            nap: Duration::from_secs(3600),
            check: 0,
            selftest: 0,
        };
        static QUICK: Napper = Napper {
            nap: Duration::ZERO,
            check: 0,
            selftest: 0,
        };
        let finding = hold_finding(&SLOW, Duration::from_millis(300));
        // Red when a run past the limit holds the hold until it ends, or fails it without naming
        // the gate, the run and the limit.
        assert!(
            finding.starts_with("napping_gate: the run `--check` was still going after ")
                && finding.contains("past the limit of 300ms of one run"),
            "{finding}"
        );
        // Red when a run within its limit fails the hold.
        hold_within(&QUICK, Duration::from_secs(60), None);
    }

    #[test]
    fn a_gate_is_named_by_its_python_module() {
        assert_eq!(Probe { lists: false }.name(), "probe_gate");
        assert_eq!(prog(&Probe { lists: false }), "probe_gate.py");
        assert_eq!(Probe { lists: false }.check_args(), ["--check"]);
    }

    /// A gate whose script is retired.
    struct RetiredProbe;

    impl Gate for RetiredProbe {
        fn origin(&self) -> Origin {
            Origin::Retired("wz-verify retired_gate")
        }

        fn check(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    #[test]
    fn a_retired_gate_is_named_by_its_module_and_runs_as_its_command() {
        // Red if a retired gate's usage names the script it replaced, or its name keeps the
        // command's word.
        assert_eq!(RetiredProbe.name(), "retired_gate");
        assert_eq!(prog(&RetiredProbe), "wz-verify retired_gate");
        let usage = RetiredProbe.main(&Context::new(PathBuf::from("/nonexistent")), &[]);
        assert_eq!(usage.code, 2);
        assert!(
            usage
                .stderr
                .starts_with("usage: wz-verify retired_gate [-h] [--check] [--selftest]\n"),
            "{}",
            usage.stderr
        );
    }

    #[test]
    fn the_standard_main_runs_the_mode_argparse_would() {
        assert_eq!(main(false, &["--check"]).stdout, "check\n");
        assert_eq!(main(false, &["--check", "--selftest"]).stdout, "selftest\n");
        assert_eq!(main(false, &["--sel"]).stdout, "selftest\n");
        assert_eq!(main(true, &["--list"]).stdout, "list []\n");
        assert_eq!(main(true, &["--list", "X", "--check"]).stdout, "list [X]\n");
        assert_eq!(main(true, &["--list", "--check"]).stdout, "list []\n");
        assert_eq!(main(true, &["--li=Y"]).stdout, "list [Y]\n");
        assert_eq!(main(true, &["--selftest", "--list"]).stdout, "selftest\n");
        let help = main(true, &["--bogus", "-h"]);
        assert_eq!(
            (help.code, help.stdout.as_str()),
            (
                0,
                "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\n\
                 options:\n  \
                 -h, --help      show this help message and exit\n  \
                 --check\n  \
                 --selftest\n  \
                 --list [LIMIT]\n"
            )
        );
    }

    #[test]
    fn the_standard_main_refuses_as_argparse_does() {
        let none = main(true, &[]);
        assert_eq!(none.code, 2);
        assert_eq!(
            none.stderr,
            "usage: probe_gate.py [-h] [--check] [--selftest] [--list [LIMIT]]\n\
             probe_gate.py: error: state --check, --selftest or --list\n"
        );
        let unknown = main(false, &["--check", "a", "--list", "-x"]);
        assert_eq!(unknown.code, 2);
        assert!(unknown
            .stderr
            .ends_with("probe_gate.py: error: unrecognized arguments: a --list -x\n"));
        let explicit = main(false, &["--check=1"]);
        assert!(explicit
            .stderr
            .ends_with("error: argument --check: ignored explicit argument '1'\n"));
        assert_eq!(explicit.code, 2);
    }

    #[test]
    fn a_report_carries_its_exit_code() {
        assert_eq!(Report::default().code, 0);
        let refused = Report::refused("no");
        assert_eq!((refused.code, refused.stderr.as_str()), (1, "no\n"));
    }

    #[test]
    fn a_site_allows_its_file_and_item_and_a_family_any_item() {
        let one = Site::new("crates/a/src/lib.rs", "f", "r");
        assert!(one.allows("crates/a/src/lib.rs", "f"));
        assert!(!one.allows("crates/a/src/lib.rs", "g"));
        assert!(one.is_exact());
        let family = Site::new("crates/a/src/*.rs", "*", "r");
        assert!(family.allows("crates/a/src/x/y.rs", "anything"));
        assert!(!family.is_exact());
        assert!(!Site::new("crates/a/src/lib.rs", "*", "r").is_exact());
    }

    #[test]
    fn a_list_refuses_a_site_with_no_reason_and_a_site_listed_twice() {
        let sites = [
            Site::new("p", "a", " "),
            Site::new("p", "a", "twice"),
            Site::new("p", "b", "fine"),
        ];
        assert_eq!(
            list_findings("allowed", &sites),
            [
                "the allowed site p :: a states no reason",
                "the allowed site p :: a is listed twice"
            ]
        );
    }

    #[test]
    fn a_context_over_a_plain_directory_reads_its_files() {
        let dir = wz_corpus::scratch::TempDir::new("wz-verify-context-").expect("a directory");
        std::fs::create_dir_all(dir.path.join("scripts")).expect("mkdir");
        std::fs::write(dir.path.join("scripts/run-ci.sh"), "echo\n").expect("write");
        std::fs::write(dir.path.join("README"), "r\n").expect("write");
        let cx = Context::new(dir.path.clone());
        let corpus = cx
            .corpus()
            .expect("a directory git does not hold is read from the disk");
        let paths: Vec<&str> = corpus.files().iter().map(|f| f.path()).collect();
        assert_eq!(paths, ["README", "scripts/run-ci.sh"]);
        assert_eq!(corpus.text("scripts/run-ci.sh").unwrap(), Some("echo\n"));
        assert!(Context::new(dir.path.join("absent")).corpus().is_err());
    }

    #[test]
    fn what_each_file_gives_a_gate_is_in_the_order_asked_and_told_again() {
        use crate::counts::OfFiles;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let dir = wz_corpus::scratch::TempDir::new("wz-verify-of-files-").expect("a directory");
        let tree = dir.path.join("tree");
        std::fs::create_dir_all(&tree).expect("a directory");
        for (name, text) in [("a.txt", "one"), ("b.txt", "seven")] {
            std::fs::write(tree.join(name), text).expect("write");
        }
        let long = |paths: &[&str], kept: bool| {
            let of_files = kept.then(|| Arc::new(OfFiles::at(dir.path.join("kept"))));
            let cx = Context::new(tree.clone()).keeping(None, of_files);
            let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
            let read = AtomicUsize::new(0);
            let made = cx.of_files("g", &paths, |file| {
                read.fetch_add(1, Ordering::SeqCst);
                file.bytes().expect("read before").len()
            });
            (made, read.into_inner())
        };
        // Red when what a file gave is handed to another's place.
        assert_eq!(long(&["b.txt", "a.txt"], true), (Ok(vec![5, 3]), 2));
        // Red when a file that stands is read again, or is told in another order than was asked.
        assert_eq!(long(&["a.txt", "b.txt"], true), (Ok(vec![3, 5]), 0));
        assert_eq!(long(&["a.txt", "b.txt"], false), (Ok(vec![3, 5]), 2));
        // Red when a file the tree does not hold is passed over.
        let absent = Err("c.txt: not a file of the tree".to_string());
        assert_eq!(long(&["a.txt", "c.txt"], true).0, absent);
    }

    #[test]
    fn a_context_over_another_tree_records_its_reads_as_that_tree() {
        let dir = wz_corpus::scratch::TempDir::new("wz-verify-elsewhere-").expect("a directory");
        std::fs::write(dir.path.join("a.txt"), "a\n").expect("write");
        let cx = Context::new(PathBuf::from("/nonexistent"));
        cx.tracer().begin();
        let other = cx.elsewhere(dir.path.clone(), "the tree --root names");
        let corpus = other
            .corpus()
            .expect("a directory git does not hold is read");
        assert_eq!(corpus.text("a.txt").unwrap(), Some("a\n"));
        let _ = other.root();
        let _ = other.tracer().var("WZ_TRACE_UNSET_FOR_A_TEST");
        let got: Vec<String> = cx.tracer().end().iter().map(ToString::to_string).collect();
        assert_eq!(got, ["$WZ_TRACE_UNSET_FOR_A_TEST", "the tree --root names"]);
    }
}
