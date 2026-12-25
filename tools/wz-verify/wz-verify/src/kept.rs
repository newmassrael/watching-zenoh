// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a run of a gate said, kept by what the run read, so a tree that holds the same is not judged by
//! it again, whichever checkout, hook, lane or hand asks.
//!
//! Every read of a run is recorded ([`held_run`]), and a gate is nothing but its sources, its arguments
//! and what it reads. So a run is named by the content of each thing it read, and one kept is told
//! again where every one of them still is what it was: at the first of them that is not, a run may read
//! something else. What a run will read is not known before it is made, so what the last ones read is kept
//! under the gate's own name, and each is asked of the tree. The declaration of the port, which most
//! gates make of the whole tree, decides nothing here.
//!
//! A run that read outside the tree is made every time: no name holds what it read. Where the tree
//! is, is read to be said, so a run that read only that is kept where its words do not hold it.
//!
//! Only a pass is kept. A run that took less than naming what it read did is not, since asking for it
//! again would cost more than making it.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::json;
use wz_corpus::cargo_answers;
use wz_corpus::records::Records;
use wz_corpus::trace::LOCATION;
use wz_corpus::tree::glob_regex;
use wz_corpus::{Corpus, Entry, ObjectId, Read};

use crate::gate::{declared_reads, held_main, held_run, Context, Gate, Reads, Report};

/// The reports' own directory in the planner's store.
const NAME: &str = "gate-reports";

/// The folders whose files a program names, all by one form, each file one landing's: a run that listed
/// one of them and read none of its files reads none of the next landing's either.
const ALIKE: [&str; 1] = ["docs/rounds/pending"];

/// How many of the last runs' reads are kept of one gate: as many branches are judged in turn before one of
/// them is judged anew for what it reads being forgotten.
const SETS: usize = 6;

/// The digest of the sources that decide what the gate of a name says (`crate::gates::code_of`); None
/// for one of which nothing is kept.
pub type Code = fn(&str) -> Option<&'static str>;

/// What one run read.
type Set = BTreeSet<Read>;

/// The kept reports a process reads and makes over the tree of one context.
pub struct KeptReports<'c> {
    cx: &'c Context,
    /// The records, and by which sources a gate's are named.
    records: Option<(Records, Code)>,
    made: Mutex<Vec<Made>>,
    names: Mutex<BTreeMap<String, String>>,
    graph: OnceLock<Option<String>>,
}

/// A report to keep.
struct Made {
    /// The name of the gate, its sources and its arguments.
    run: String,
    reads: Set,
    text: String,
}

impl<'c> KeptReports<'c> {
    /// The machine's, named by `code`; a binary that has none keeps nothing and is told nothing.
    pub fn of_this_machine(cx: &'c Context, code: Option<Code>) -> KeptReports<'c> {
        let records = Records::of_this_machine(NAME).filter(|_| !cfg!(windows));
        KeptReports::of(cx, records.zip(code))
    }

    fn of(cx: &'c Context, records: Option<(Records, Code)>) -> KeptReports<'c> {
        KeptReports {
            cx,
            records,
            made: Mutex::default(),
            names: Mutex::default(),
            graph: OnceLock::new(),
        }
    }

    /// [`held_main`], or what it said where all it read was the same.
    pub fn main(&self, gate: &'static dyn Gate, argv: &[String]) -> Report {
        let kept = self.records.as_ref().and_then(|(records, code)| {
            let sources = code(gate.name())?;
            let declared = declared_reads(gate, argv)?;
            let run = format!("gate-run 2\n{sources}\n{} {argv:?}\n", gate.name());
            let run = ObjectId::of_blob(run.as_bytes()).to_string();
            Some((records, run, declared))
        });
        let Some((records, run, declared)) = kept else {
            return held_main(gate, self.cx, argv);
        };
        let asked = Instant::now();
        for set in records.read(&run).map_or_else(Vec::new, |text| sets(&text)) {
            let Some(key) = self.named(&run, &set) else {
                continue;
            };
            if let Some(mut report) = records.read(&key).and_then(|text| told(&text)) {
                report.stderr.insert_str(
                    0,
                    &format!(
                        "wz-verify: {} passed this content before ({key}); what it said:\n",
                        gate.name()
                    ),
                );
                return report;
            }
        }
        if declared.graph {
            // What it was before the run asks cargo; [`KeptReports::keep`] asks that it still is.
            self.graph();
        }
        let naming = asked.elapsed();
        let (report, reads) = held_run(gate, self.cx, argv);
        self.made_by(run, reads, &report, asked.elapsed() - naming, naming);
        report
    }

    fn made_by(
        &self,
        run: String,
        reads: Set,
        report: &Report,
        running: Duration,
        naming: Duration,
    ) {
        let root = self.cx.root().to_string_lossy();
        let says_where = [&report.stdout, &report.stderr]
            .iter()
            .any(|said| said.contains(&*root));
        if report.code == 0 && running > naming && !says_where {
            let text = json!([report.stdout, report.stderr]).to_string();
            self.made
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(Made { run, reads, text });
        }
    }

    /// Keep each report made, and what its run read. The context holds each file as it was first read, so
    /// a checkout that moved under the runs is named as they read it; cargo reads the disk by itself, and what
    /// a run asked of it is kept only where the disk still is what it was before.
    pub fn keep(self) {
        let made = std::mem::take(&mut *self.made.lock().unwrap_or_else(PoisonError::into_inner));
        let Some((records, _)) = &self.records else {
            return;
        };
        let asked_cargo = |made: &Made| made.reads.iter().any(|r| matches!(r, Read::Graph(_)));
        let stands = !made.iter().any(asked_cargo) || self.graph() == graph_of(self.cx).as_deref();
        for made in made.iter().filter(|made| stands || !asked_cargo(made)) {
            let Some(key) = self.named(&made.run, &made.reads) else {
                continue;
            };
            records.write(&key, &made.text);
            let mut last = records
                .read(&made.run)
                .map_or_else(Vec::new, |text| sets(&text));
            if last.first() != Some(&made.reads) {
                last.retain(|set| *set != made.reads);
                last.insert(0, made.reads.clone());
                last.truncate(SETS);
                records.write(&made.run, &text_of(&last));
            }
        }
    }

    /// The name of the run `run` with the content of each of `reads` in the tree; None where one is of
    /// something no name holds, or cannot be read.
    fn named(&self, run: &str, reads: &Set) -> Option<String> {
        let corpus = self.cx.corpus().ok()?;
        let mut said = format!("gate-report 2 {run}\n");
        let mut graph = false;
        for read in reads {
            match read {
                Read::Path(path) => match corpus.entries().get(path) {
                    Some(entry) => {
                        let id = corpus.oid(path).ok()??;
                        said.push_str(&format!("{} {id} {path}\n", entry.mode()));
                    }
                    None => said.push_str(&format!("none {path}\n")),
                },
                Read::Listing(_) | Read::Matching(_) => {
                    said.push_str(&self.names(corpus, read, reads)?);
                }
                Read::Below(dir) => {
                    let holds = corpus.holds_under(dir);
                    said.push_str(&format!("under {dir} {holds}\n"));
                }
                Read::Graph(_) => graph = true,
                Read::Env(name) => {
                    let value = self.cx.tracer().var_os(name);
                    said.push_str(&format!("{name} {value:?}\n"));
                }
                Read::Outside(what) if what == LOCATION => {}
                Read::Outside(_) => return None,
            }
        }
        if graph {
            said.push_str(self.graph()?);
        }
        Some(ObjectId::of_blob(said.as_bytes()).to_string())
    }

    /// The names of the tree the listing `read` is of, as one line. Of a folder of [`ALIKE`] none of whose files
    /// `reads` holds, only whether there is one.
    fn names(&self, corpus: &Corpus, read: &Read, reads: &Set) -> Option<String> {
        let under = |path: &str, dir: &str| {
            dir.is_empty()
                || path
                    .strip_prefix(dir)
                    .is_some_and(|rest| rest.starts_with('/'))
        };
        let alike: Vec<&str> = ALIKE
            .into_iter()
            .filter(|folder| {
                !reads
                    .iter()
                    .any(|read| matches!(read, Read::Path(path) if under(path, folder)))
            })
            .collect();
        let glob = match read {
            Read::Matching(glob) => Some(glob_regex(glob).ok()?),
            _ => None,
        };
        let listed = |path: &str| match &glob {
            Some(glob) => glob.fullmatch(path).is_some(),
            None => under(path, read.place().unwrap_or("")),
        };
        let asked = format!("{:?} but {alike:?}", read.named());
        let mut names = self.names.lock().unwrap_or_else(PoisonError::into_inner);
        let line = names.entry(asked).or_insert_with_key(|asked| {
            let mut said = String::new();
            let mut some = BTreeSet::new();
            for (path, entry) in corpus.entries().iter().filter(|(path, _)| listed(path)) {
                if let Some(folder) = alike.iter().find(|folder| under(path, folder)) {
                    some.insert(*folder);
                    continue;
                }
                let commit = match entry {
                    Entry::Gitlink { commit } => commit,
                    Entry::Blob { .. } => "",
                };
                said.push_str(&format!("{} {commit} {path}\n", entry.mode()));
            }
            said.push_str(&format!("{some:?}\n"));
            let id = ObjectId::of_blob(said.as_bytes());
            format!("names of {asked} {id}\n")
        });
        Some(line.clone())
    }

    /// What decides what cargo answers of the tree, as it was when first asked.
    fn graph(&self) -> Option<&str> {
        self.graph.get_or_init(|| graph_of(self.cx)).as_deref()
    }
}

/// What decides what cargo answers of the tree of `cx`; `metadata` reads every file `tree` does, and more.
fn graph_of(cx: &Context) -> Option<String> {
    let root: &Path = cx.root();
    cargo_answers::state("metadata", root, root).ok()
}

/// The sets of reads a record holds, the last run's first.
fn sets(text: &str) -> Vec<Set> {
    let held: Vec<Vec<(String, String)>> = serde_json::from_str(text).unwrap_or_default();
    let read = |set: Vec<(String, String)>| {
        let reads = set.into_iter().map(|(kind, name)| Read::of(&kind, name));
        reads.collect::<Option<Set>>()
    };
    held.into_iter().filter_map(read).collect()
}

/// The record of `sets`.
fn text_of(sets: &[Set]) -> String {
    let said: Vec<Vec<(&str, &str)>> = sets
        .iter()
        .map(|set| set.iter().map(Read::named).collect())
        .collect();
    json!(said).to_string()
}

/// The report a record holds.
fn told(text: &str) -> Option<Report> {
    let (stdout, stderr) = serde_json::from_str(text).ok()?;
    Some(Report {
        stdout,
        stderr,
        code: 0,
    })
}

/// What `corpus` holds at the paths `reads` declares, by git's names; None where it cannot be read.
#[cfg(test)]
fn content(corpus: &Corpus, reads: &Reads) -> Option<String> {
    let entries = corpus.entries().keys();
    let read: Vec<Read> = entries.map(|path| Read::Path(path.clone())).collect();
    named_of(read.iter().filter(|read| reads.covers(read)), corpus)
}

/// Every path of a tree with its line of [`content`], for one asked what many declarations cover:
/// None for a path that cannot be read.
pub struct Listing(Vec<(Read, Option<String>)>);

impl Listing {
    pub fn of(corpus: &Corpus) -> Listing {
        let paths = corpus.entries().keys();
        let lines = paths.map(|path| {
            let read = Read::Path(path.clone());
            let line = named_of(std::iter::once(&read), corpus);
            (read, line)
        });
        Listing(lines.collect())
    }

    /// The [`content`] of what `reads` declares.
    pub fn content(&self, reads: &Reads) -> Option<String> {
        let covered = self.0.iter().filter(|(read, _)| reads.covers(read));
        covered.map(|(_, line)| line.as_deref()).collect()
    }
}

/// The lines of the paths `read` names.
fn named_of<'r>(read: impl Iterator<Item = &'r Read>, corpus: &Corpus) -> Option<String> {
    let mut said = String::new();
    for read in read {
        let Read::Path(path) = read else { continue };
        let mode = corpus.entries().get(path)?.mode();
        said.push_str(&format!("{mode} {} {path}\n", corpus.oid(path).ok()??));
    }
    Some(said)
}

/// The name of `said` with what `reads` declares of the tree; None where that is not all of what
/// a run reads, or the tree cannot be read.
#[cfg(test)]
fn named_with(cx: &Context, mut said: String, reads: Reads) -> Option<String> {
    if !reads.outside.is_empty() {
        return None;
    }
    for name in reads.env {
        said.push_str(&format!("{name} {:?}\n", cx.tracer().var_os(name)));
    }
    if reads.graph {
        said.push_str(&graph_of(cx)?);
    }
    if !reads.paths.is_empty() {
        said.push_str(&content(cx.corpus().ok()?, &reads)?);
    }
    Some(ObjectId::of_blob(said.as_bytes()).to_string())
}

/// The holds' own directory in the planner's store.
#[cfg(test)]
pub const HOLDS: &str = "gate-holds";

/// `hold`, which holds `gate` over the tree at `root` to what its port declares and panics on what
/// it finds, unless one of the same binary (`binary` names its content) found nothing over the
/// same content before: that content decides what every run of the gate reads, so what a hold
/// finds. Whether it was held now. A hold is asked every time where its runs take what the
/// declaration does not name: a read outside the tree, an input made first, a file its lane writes.
#[cfg(test)]
pub fn hold_unless_kept(
    records: Option<&Records>,
    binary: &str,
    gate: &'static dyn Gate,
    root: &Path,
    hold: impl FnOnce(),
) -> bool {
    let key = || {
        let (cx, reads) = (Context::new(root.to_path_buf()), gate.reads()?);
        // A hold counts the commit the tree stands on beside running over the tree.
        let commit = crate::change::read(root, "HEAD", cx.tracer()).ok()?;
        let commit = content(&commit, &reads)?;
        let said = format!("gate-hold 1\n{binary}\n{}\n{commit}\n", gate.name());
        named_with(&cx, said, reads)
    };
    let scratch = wz_corpus::scratch::TempDir::new("wz-verify-lane-asked-").expect("a directory");
    let declared = gate.fixtures().is_empty() && gate.lane_runs(&scratch.path).is_empty();
    let Some((records, named)) = records.filter(|_| declared).zip(key()) else {
        hold();
        return true;
    };
    if records.read(&named).is_some() {
        return false;
    }
    hold();
    // A tree that moved under the hold is not the one it was named of.
    if key().as_ref() == Some(&named) {
        records.write(&named, "held\n");
    }
    true
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use wz_corpus::records::Records;
    use wz_corpus::scratch::{Fixture, TempDir};

    use super::{hold_unless_kept, Code, KeptReports, SETS};
    use crate::gate::{held_run, Context, Gate, LaneRun, Origin, Reads, Report};

    /// A gate that says what `says` says of the tree and counts its runs.
    struct Counted {
        reads: Reads,
        code: u8,
        says: fn(&Context) -> String,
        runs: AtomicUsize,
        fixtures: &'static [&'static str],
        /// Whether its lane hands it a file.
        handed: bool,
    }

    impl Gate for Counted {
        fn fixtures(&self) -> &'static [&'static str] {
            self.fixtures
        }

        fn lane_runs(&self, _scratch: &Path) -> Vec<LaneRun> {
            Vec::from_iter(self.handed.then(|| LaneRun::of(&["--handed", "a file"])))
        }

        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/counted_gate.py")
        }

        fn reads(&self) -> Option<Reads> {
            Some(self.reads)
        }

        fn check(&self, cx: &Context) -> Report {
            self.runs.fetch_add(1, Ordering::SeqCst);
            let mut report = Report::default();
            report.out((self.says)(cx));
            report.code = self.code;
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    const ONE_FILE: Reads = Reads {
        graph: false,
        paths: &["a.txt"],
        env: &[],
        outside: &[],
    };
    /// What most gates declare, whatever of it they read.
    const WHOLE: Reads = Reads {
        paths: &[""],
        outside: &["the location of the tree", "the clock"],
        ..ONE_FILE
    };

    /// How many bytes `a.txt` holds.
    fn bytes(cx: &Context) -> String {
        let corpus = cx.corpus().unwrap();
        format!("{} bytes", corpus.text("a.txt").unwrap().unwrap().len())
    }

    fn saying(reads: Reads, code: u8, says: fn(&Context) -> String) -> &'static Counted {
        Box::leak(Box::new(Counted {
            reads,
            code,
            says,
            runs: AtomicUsize::new(0),
            fixtures: &[],
            handed: false,
        }))
    }

    fn gate(reads: Reads, code: u8) -> &'static Counted {
        saying(reads, code, bytes)
    }

    fn check() -> Vec<String> {
        vec!["--check".to_string()]
    }

    fn tree() -> Fixture {
        let fx = Fixture::new();
        fx.commit(&[("a.txt", Some("one\n")), ("b.txt", Some("b\n"))], &[]);
        fx
    }

    /// `Code` of a gate whose sources are `s1`, or `s2`.
    fn code(sources: &str) -> Code {
        match sources {
            "s1" => |_| Some("s1"),
            _ => |_| Some("s2"),
        }
    }

    const LONG: Duration = Duration::from_secs(1);

    /// Whether one process of the gate over the tree at `root` ran it, with the reports kept in `dir`, a
    /// run of it taken for one worth keeping; and what it said.
    fn asked(root: &Path, dir: &Path, sources: &str, gate: &'static Counted) -> (bool, Report) {
        let cx = Context::new(root.to_path_buf());
        let records = Records::at(dir.to_path_buf());
        let reports = KeptReports::of(&cx, Some((records, code(sources))));
        let before = gate.runs.load(Ordering::SeqCst);
        let report = reports.main(gate, &check());
        let ran = gate.runs.load(Ordering::SeqCst) != before;
        assert_eq!(ran, !report.stderr.contains("passed this content before"));
        if ran {
            // Its own run is over in less time than naming what it read may take.
            reports.made.lock().unwrap().clear();
            let (_, reads) = held_run(gate, &cx, &check());
            let run = run_of(sources);
            reports.made_by(run, reads, &report, LONG, Duration::ZERO);
        }
        reports.keep();
        (ran, report)
    }

    /// The name `KeptReports::main` gives a run of the gate by these sources.
    fn run_of(sources: &str) -> String {
        let run = format!("gate-run 2\n{sources}\ncounted_gate {:?}\n", check());
        wz_corpus::ObjectId::of_blob(run.as_bytes()).to_string()
    }

    #[test]
    fn a_pass_is_told_again_while_nothing_its_run_read_moves() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        // It declares every path, and reads one.
        let gate = gate(WHOLE, 0);
        let ran = |sources: &str| asked(fx.root(), &dir.path, sources, gate).0;
        assert!(ran("s1"));
        std::fs::write(fx.root().join("b.txt"), "moved\n").unwrap();
        fx.commit(&[("c.txt", Some("new\n"))], &[]);
        // Red when what it declares, or a file it does not read, moves the key.
        let (again, report) = asked(fx.root(), &dir.path, "s1", gate);
        assert!(!again);
        assert_eq!((report.stdout.as_str(), report.code), ("4 bytes\n", 0));
        // Red when what it read, uncommitted, or its sources are no part of it.
        std::fs::write(fx.root().join("a.txt"), "longer\n").unwrap();
        assert!(ran("s1"));
        assert!(ran("s2"));
        // Red when only the last run's reads are asked: the tree is what the first run read.
        std::fs::write(fx.root().join("a.txt"), "one\n").unwrap();
        assert!(!ran("s1"));
    }

    #[test]
    fn what_a_run_did_not_find_is_what_it_read_too() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let there = |cx: &Context| format!("{:?}", cx.corpus().unwrap().text("c.txt").unwrap());
        let gate = saying(WHOLE, 0, there);
        assert!(asked(fx.root(), &dir.path, "s1", gate).0);
        fx.commit(&[("c.txt", Some("new\n"))], &[]);
        assert!(asked(fx.root(), &dir.path, "s1", gate).0);
    }

    #[test]
    fn each_of_the_last_sets_of_reads_is_asked_of_the_tree() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        // It reads the file `a.txt` names.
        let follows = |cx: &Context| {
            let corpus = cx.corpus().unwrap();
            let named = corpus.text("a.txt").unwrap().unwrap().trim().to_string();
            format!("{:?}", corpus.text(&named).unwrap())
        };
        let gate = saying(WHOLE, 0, follows);
        let ran = |named: &str| {
            std::fs::write(fx.root().join("a.txt"), named).unwrap();
            asked(fx.root(), &dir.path, "s1", gate).0
        };
        let names: Vec<String> = (0..=SETS).map(|n| format!("{n}.txt")).collect();
        assert!(names.iter().all(|name| ran(name)));
        // Red when a set is forgotten before as many others were read since, or none ever is.
        assert!(names[1..].iter().all(|name| !ran(name)));
        assert!(ran(&names[0]));
    }

    #[test]
    fn a_name_that_comes_moves_a_run_that_listed_and_a_pending_round_only_one_that_reads_them() {
        const PENDING: &str = "docs/rounds/pending";
        let (one, two) = (format!("{PENDING}/1.toml"), format!("{PENDING}/2.toml"));
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let lists = saying(WHOLE, 0, |cx| {
            let corpus = cx.corpus().unwrap();
            let named = corpus.under("").into_iter().filter(|p| p.ends_with(".txt"));
            format!("{}", named.count())
        });
        let of_rounds = saying(WHOLE, 0, |cx| {
            let corpus = cx.corpus().unwrap();
            let rounds = corpus.under(PENDING).into_iter();
            let texts = rounds.map(|p| corpus.text(&p).unwrap().unwrap().len());
            format!("{}", texts.sum::<usize>())
        });
        let kept = |name: &str| dir.path.join(name);
        let ran = |gate, name: &str| asked(fx.root(), &kept(name), "s1", gate).0;
        assert!(ran(lists, "lists") && ran(of_rounds, "rounds"));
        // Red when a tree with none is taken for one with some: no run was seen to leave them.
        fx.commit(&[(&one, Some("1\n"))], &[]);
        assert!(ran(lists, "lists") && ran(of_rounds, "rounds"));
        fx.commit(&[(&one, None), (&two, Some("22\n"))], &[]);
        // Red when the next landing's round asks each gate that lists the tree again.
        assert!(!ran(lists, "lists"));
        // Red when one that reads them is not asked of another.
        assert!(ran(of_rounds, "rounds"));
        fx.commit(&[(&one, Some("1\n"))], &[]);
        assert!(ran(of_rounds, "rounds"));
        // Red when any other name is taken for one of theirs.
        fx.commit(&[("docs/rounds/c.txt", Some(""))], &[]);
        assert!(ran(lists, "lists"));
    }

    #[test]
    fn a_name_that_comes_moves_only_a_run_whose_globs_match_it() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = saying(WHOLE, 0, |cx| {
            let corpus = cx.corpus().unwrap();
            let named = corpus.files_in(&["d/**/*.txt"]).count();
            format!("{named} {}", corpus.holds_under("e"))
        });
        let ran = |paths: &[(&str, Option<&str>)]| {
            fx.commit(paths, &[]);
            asked(fx.root(), &dir.path, "s1", gate).0
        };
        assert!(ran(&[("d/a.txt", Some(""))]));
        // Red when a name they do not match is one the run read.
        assert!(!ran(&[("d/a.rs", Some("")), ("c.txt", Some(""))]));
        assert!(ran(&[("d/e/b.txt", Some(""))]));
        assert!(ran(&[("d/a.txt", None)]));
        // Red when the first path under a folder moves nothing, or the second does.
        assert!(ran(&[("e/1", Some(""))]));
        assert!(!ran(&[("e/2", Some(""))]));
    }

    #[test]
    fn a_failure_and_a_run_that_read_outside_the_tree_are_made_every_time() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let clock = |cx: &Context| format!("{}", cx.tracer().now().elapsed().is_ok());
        for gate in [gate(WHOLE, 1), saying(WHOLE, 0, clock)] {
            for _ in 0..2 {
                assert!(asked(fx.root(), &dir.path, "s1", gate).0);
            }
        }
    }

    #[test]
    fn a_run_that_says_where_the_tree_is_is_kept_nowhere_and_one_that_does_not_everywhere() {
        let (fx, other, dir) = (tree(), tree(), TempDir::new("wz-kept-").unwrap());
        let quiet = |cx: &Context| format!("{}", cx.root().is_absolute());
        let quiet = saying(WHOLE, 0, quiet);
        assert!(asked(fx.root(), &dir.path, "s1", quiet).0);
        assert!(!asked(other.root(), &dir.path, "s1", quiet).0);
        let dir = TempDir::new("wz-kept-").unwrap();
        let says = saying(WHOLE, 0, |cx| cx.root().display().to_string());
        assert!(asked(fx.root(), &dir.path, "s1", says).0);
        assert!(asked(fx.root(), &dir.path, "s1", says).0);
    }

    #[test]
    fn a_pass_is_of_what_the_run_read_and_not_of_what_the_tree_holds_after() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = gate(WHOLE, 0);
        let cx = Context::new(fx.root().to_path_buf());
        let reports = KeptReports::of(&cx, Some((Records::at(dir.path.clone()), code("s1"))));
        let (report, reads) = held_run(gate, &cx, &check());
        // A run shorter than naming what it read was is not kept.
        reports.made_by(run_of("s1"), reads.clone(), &report, Duration::ZERO, LONG);
        assert!(reports.made.lock().unwrap().is_empty());
        reports.made_by(run_of("s1"), reads, &report, LONG, Duration::ZERO);
        std::fs::write(fx.root().join("a.txt"), "moved\n").unwrap();
        reports.keep();
        assert!(asked(fx.root(), &dir.path, "s1", gate).0);
        std::fs::write(fx.root().join("a.txt"), "one\n").unwrap();
        assert!(!asked(fx.root(), &dir.path, "s1", gate).0);
    }

    /// Whether `gate` is held over the tree at `root` by the binary `binary`, with what was held
    /// before in `dir`, by a hold that does `hold`.
    fn held(
        root: &Path,
        dir: &Path,
        binary: &str,
        gate: &'static Counted,
        hold: fn(&Path),
    ) -> bool {
        let records = Records::at(dir.to_path_buf());
        hold_unless_kept(Some(&records), binary, gate, root, || hold(root))
    }

    #[test]
    fn a_hold_that_found_nothing_is_asked_again_once_what_the_gate_reads_moves() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = gate(ONE_FILE, 0);
        let now = |binary: &str| held(fx.root(), &dir.path, binary, gate, |_| {});
        assert!(now("b1"));
        std::fs::write(fx.root().join("b.txt"), "moved\n").unwrap();
        // Red when a file the gate does not read asks for the hold again, or nothing is read back.
        assert!(!now("b1"));
        std::fs::write(fx.root().join("a.txt"), "longer\n").unwrap();
        // Red when what the gate reads, or the binary that holds it, is no part of the name.
        assert!(now("b1"));
        assert!(!now("b1"));
        assert!(now("b2"));
        // Red when the commit is no part of it: the tree is as it was, over another one.
        fx.commit(&[("a.txt", Some("two\n"))], &[]);
        std::fs::write(fx.root().join("a.txt"), "longer\n").unwrap();
        assert!(now("b2"));
        assert!(!now("b2"));
        // A machine with no records holds it every time.
        assert!(hold_unless_kept(None, "b2", gate, fx.root(), || {}));
    }

    #[test]
    fn a_hold_whose_runs_take_what_no_declaration_names_is_asked_every_time() {
        let outside = Reads {
            outside: &["the clock"],
            ..ONE_FILE
        };
        let of = |reads, fixtures, handed| -> &'static Counted {
            Box::leak(Box::new(Counted {
                reads,
                code: 0,
                says: bytes,
                runs: AtomicUsize::new(0),
                fixtures,
                handed,
            }))
        };
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        for gate in [
            of(outside, &[], false),
            of(ONE_FILE, &["made"], false),
            of(ONE_FILE, &[], true),
        ] {
            assert!(held(fx.root(), &dir.path, "b", gate, |_| {}));
            assert!(held(fx.root(), &dir.path, "b", gate, |_| {}));
        }
    }

    #[test]
    fn a_hold_that_failed_or_whose_tree_moved_is_not_kept() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = gate(ONE_FILE, 0);
        let red = std::panic::catch_unwind(|| {
            held(fx.root(), &dir.path, "b", gate, |_| panic!("a finding"))
        });
        assert!(red.is_err());
        let moves = |root: &Path| std::fs::write(root.join("a.txt"), "moved\n").unwrap();
        assert!(held(fx.root(), &dir.path, "b", gate, moves));
        std::fs::write(fx.root().join("a.txt"), "one\n").unwrap();
        assert!(held(fx.root(), &dir.path, "b", gate, |_| {}));
    }
}
