// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a run of a gate said, kept by what it reads, so a tree whose content a gate has passed is
//! not judged by it again, whichever checkout, hook, lane or hand asks.
//!
//! A gate's port declares what a run of it reads and every run is held to that ([`held_main`]), so
//! the declared content, the arguments and the sources of the gate (`code.rs`) decide what the run says. The
//! gates that declare a read outside the tree are run every time: no key holds what they read.
//!
//! Only a pass is kept, and only where the content still is what it was asked of once the run is
//! over: a checkout may move to another commit under a run. A run that took less than naming its
//! content did is not kept, since asking for it again would cost more than running it.

use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use wz_corpus::cargo_answers;
use wz_corpus::records::Records;
use wz_corpus::{Corpus, ObjectId, Read};

use crate::gate::{declared_reads, held_main, Context, Gate, Reads, Report};

/// The reports' own directory in the planner's store.
const NAME: &str = "gate-reports";

/// The digest of the sources that decide what the gate of a name says (`crate::gates::code_of`); None
/// for one of which nothing is kept.
pub type Code = fn(&str) -> Option<&'static str>;

/// The kept reports a process reads and makes over the tree of one context.
pub struct KeptReports<'c> {
    cx: &'c Context,
    /// The records, and by which sources a gate's are named.
    records: Option<(Records, Code)>,
    made: Mutex<Vec<Made>>,
}

/// A report to keep.
struct Made {
    gate: &'static dyn Gate,
    argv: Vec<String>,
    key: String,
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
        }
    }

    /// [`held_main`], or what it said of the same content before.
    pub fn main(&self, gate: &'static dyn Gate, argv: &[String]) -> Report {
        let asked = Instant::now();
        let kept = self.records.as_ref().and_then(|(records, code)| {
            let key = key(self.cx, code(gate.name())?, gate, argv)?;
            Some((records.read(&key).and_then(|text| told(&text)), key))
        });
        let naming = asked.elapsed();
        match kept {
            Some((Some(mut report), key)) => {
                report.stderr.insert_str(
                    0,
                    &format!(
                        "wz-verify: {} passed this content before ({key}); what it said:\n",
                        gate.name()
                    ),
                );
                report
            }
            Some((None, key)) => {
                let report = held_main(gate, self.cx, argv);
                self.made_by(gate, argv, key, &report, asked.elapsed() - naming, naming);
                report
            }
            None => held_main(gate, self.cx, argv),
        }
    }

    fn made_by(
        &self,
        gate: &'static dyn Gate,
        argv: &[String],
        key: String,
        report: &Report,
        running: Duration,
        naming: Duration,
    ) {
        if report.code == 0 && running > naming {
            let made = Made {
                gate,
                argv: argv.to_vec(),
                key,
                text: serde_json::json!([report.stdout, report.stderr]).to_string(),
            };
            self.made
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(made);
        }
    }

    /// Keep each report made, where a second reading of the tree names its content alike.
    pub fn keep(self) {
        let made = self
            .made
            .into_inner()
            .unwrap_or_else(PoisonError::into_inner);
        let Some((records, code)) = self.records.filter(|_| !made.is_empty()) else {
            return;
        };
        let again = Context::new(self.cx.root().to_path_buf());
        for made in &made {
            let named =
                code(made.gate.name()).and_then(|of| key(&again, of, made.gate, &made.argv));
            if named.as_ref() == Some(&made.key) {
                records.write(&made.key, &made.text);
            }
        }
    }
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

/// The name of everything that decides what a run of `gate`, whose sources `sources` names, over
/// `argv` says; None where its port declares no reads or one outside the tree, or the tree cannot
/// be read.
fn key(cx: &Context, sources: &str, gate: &dyn Gate, argv: &[String]) -> Option<String> {
    let reads = declared_reads(gate, argv)?;
    let run = format!("gate-report 1\n{sources}\n{} {argv:?}\n", gate.name());
    named_with(cx, run, reads)
}

/// The name of `said` with what `reads` declares of the tree; None where that is not all of what
/// a run reads, or the tree cannot be read.
fn named_with(cx: &Context, mut said: String, reads: Reads) -> Option<String> {
    if !reads.outside.is_empty() {
        return None;
    }
    for name in reads.env {
        said.push_str(&format!("{name} {:?}\n", cx.tracer().var_os(name)));
    }
    if reads.graph {
        let root: &Path = cx.root();
        // `metadata` reads every file `tree` does, and more.
        said.push_str(&cargo_answers::state("metadata", root, root).ok()?);
    }
    if !reads.paths.is_empty() {
        said.push_str(&content(cx.corpus().ok()?, &reads)?);
    }
    Some(ObjectId::of_blob(said.as_bytes()).to_string())
}

/// What `corpus` holds at the paths `reads` declares, by git's names; None where it cannot be read.
pub fn content(corpus: &Corpus, reads: &Reads) -> Option<String> {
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

    use super::{hold_unless_kept, key, Code, KeptReports};
    use crate::gate::{Context, Gate, LaneRun, Origin, Reads, Report};

    /// A gate that says how many bytes `a.txt` holds and counts its runs.
    struct Counted {
        reads: Reads,
        code: u8,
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
            let text = cx.corpus().unwrap().text("a.txt").unwrap().unwrap();
            let mut report = Report::default();
            report.out(format!("{} bytes", text.len()));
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

    fn gate(reads: Reads, code: u8) -> &'static Counted {
        Box::leak(Box::new(Counted {
            reads,
            code,
            runs: AtomicUsize::new(0),
            fixtures: &[],
            handed: false,
        }))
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

    /// One process of the gate over the tree at `root` with the reports kept in `dir`: what it
    /// said, its run taken for one worth keeping.
    fn asked(root: &Path, dir: &Path, sources: &str, gate: &'static Counted) -> Report {
        let cx = Context::new(root.to_path_buf());
        let records = Records::at(dir.to_path_buf());
        let reports = KeptReports::of(&cx, Some((records, code(sources))));
        let report = reports.main(gate, &check());
        let key = key(&cx, sources, gate, &check());
        reports.made.lock().unwrap().clear();
        if let Some(key) = key.filter(|_| !report.stderr.contains("before")) {
            let (long, none) = (Duration::from_secs(1), Duration::ZERO);
            reports.made_by(gate, &check(), key, &report, long, none);
        }
        reports.keep();
        report
    }

    #[test]
    fn a_pass_is_told_again_while_nothing_the_gate_reads_moves() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = gate(ONE_FILE, 0);
        let runs = || gate.runs.load(Ordering::SeqCst);
        assert_eq!(asked(fx.root(), &dir.path, "s1", gate).stderr, "");
        std::fs::write(fx.root().join("b.txt"), "moved\n").unwrap();
        // Red when a file the gate does not read moves the key, or nothing is read back.
        let again = asked(fx.root(), &dir.path, "s1", gate);
        assert_eq!((again.stdout.as_str(), again.code), ("4 bytes\n", 0));
        assert!(again.stderr.contains("passed this content before"));
        assert_eq!(runs(), 1);
        // Red when what the gate reads, uncommitted, or the gate's sources are no part of it.
        std::fs::write(fx.root().join("a.txt"), "longer\n").unwrap();
        assert_eq!(asked(fx.root(), &dir.path, "s1", gate).stdout, "7 bytes\n");
        asked(fx.root(), &dir.path, "s2", gate);
        assert_eq!(runs(), 3);
    }

    #[test]
    fn a_failure_and_a_gate_that_reads_outside_the_tree_are_run_every_time() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let outside = Reads {
            outside: &["the clock"],
            ..ONE_FILE
        };
        for gate in [gate(ONE_FILE, 1), gate(outside, 0)] {
            for _ in 0..2 {
                assert_eq!(asked(fx.root(), &dir.path, "s1", gate).stderr, "");
            }
            assert_eq!(gate.runs.load(Ordering::SeqCst), 2);
        }
    }

    #[test]
    fn a_pass_over_a_tree_that_moved_under_the_run_is_not_kept() {
        let (fx, dir) = (tree(), TempDir::new("wz-kept-").unwrap());
        let gate = gate(ONE_FILE, 0);
        let cx = Context::new(fx.root().to_path_buf());
        let records = Records::at(dir.path.join("kept"));
        let reports = KeptReports::of(&cx, Some((records, code("s1"))));
        let report = reports.main(gate, &check());
        reports.made.lock().unwrap().clear();
        let key = key(&cx, "s1", gate, &check()).unwrap();
        let (long, none) = (Duration::from_secs(1), Duration::ZERO);
        // A run shorter than naming its content was is not kept.
        reports.made_by(gate, &check(), key.clone(), &report, none, long);
        assert!(reports.made.lock().unwrap().is_empty());
        reports.made_by(gate, &check(), key.clone(), &report, long, none);
        assert_eq!(reports.made.lock().unwrap().len(), 1);
        std::fs::write(fx.root().join("a.txt"), "moved\n").unwrap();
        reports.keep();
        assert_eq!(Records::at(dir.path.join("kept")).read(&key), None);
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
