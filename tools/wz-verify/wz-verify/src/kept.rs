// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a run of a gate said, kept by what it reads, so a tree whose content a gate has passed is
//! not judged by it again, whichever checkout, hook, lane or hand asks.
//!
//! A gate's port declares what a run of it reads and every run is held to that ([`held_main`]), so
//! the declared content, the arguments and the sources of the binary decide what the run says. The
//! gates that declare a read outside the tree are run every time: no key holds what they read.
//!
//! Only a pass is kept, and only where the content still is what it was asked of once the run is
//! over: a checkout may move to another commit under a run. A run that took less than naming its
//! content did is not kept, since asking for it again would cost more than running it.

use std::path::Path;
use std::time::{Duration, Instant};

use wz_corpus::cargo_answers;
use wz_corpus::records::Records;
use wz_corpus::{Corpus, ObjectId, Read};

use crate::gate::{declared_reads, held_main, Context, Gate, Reads, Report};

/// The reports' own directory in the planner's store.
const NAME: &str = "gate-reports";

/// The kept reports a process reads and makes over the tree of one context.
pub struct KeptReports<'c> {
    cx: &'c Context,
    /// The records, and the digest of the sources of this binary.
    records: Option<(Records, String)>,
    made: Vec<Made>,
}

/// A report to keep.
struct Made {
    gate: &'static dyn Gate,
    argv: Vec<String>,
    key: String,
    text: String,
}

impl<'c> KeptReports<'c> {
    /// The machine's, for a binary built of `sources`; one that does not know its sources keeps
    /// nothing and is told nothing.
    pub fn of_this_machine(cx: &'c Context, sources: Option<&str>) -> KeptReports<'c> {
        let records = Records::of_this_machine(NAME).filter(|_| !cfg!(windows));
        KeptReports::of(cx, records.zip(sources.map(str::to_string)))
    }

    fn of(cx: &'c Context, records: Option<(Records, String)>) -> KeptReports<'c> {
        KeptReports {
            cx,
            records,
            made: Vec::new(),
        }
    }

    /// [`held_main`], or what it said of the same content before.
    pub fn main(&mut self, gate: &'static dyn Gate, argv: &[String]) -> Report {
        let asked = Instant::now();
        let kept = self.records.as_ref().and_then(|(records, sources)| {
            let key = key(self.cx, sources, gate, argv)?;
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
        &mut self,
        gate: &'static dyn Gate,
        argv: &[String],
        key: String,
        report: &Report,
        running: Duration,
        naming: Duration,
    ) {
        if report.code == 0 && running > naming {
            self.made.push(Made {
                gate,
                argv: argv.to_vec(),
                key,
                text: serde_json::json!([report.stdout, report.stderr]).to_string(),
            });
        }
    }

    /// Keep each report made, where a second reading of the tree names its content alike.
    pub fn keep(self) {
        let Some((records, sources)) = self.records.filter(|_| !self.made.is_empty()) else {
            return;
        };
        let again = Context::new(self.cx.root().to_path_buf());
        for made in &self.made {
            if key(&again, &sources, made.gate, &made.argv).as_ref() == Some(&made.key) {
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

/// The name of everything that decides what a run of `gate` over `argv` says, by a binary built of
/// `sources`; None where its port declares no reads or one outside the tree, or the tree cannot
/// be read.
fn key(cx: &Context, sources: &str, gate: &dyn Gate, argv: &[String]) -> Option<String> {
    let reads = declared_reads(gate, argv).filter(|reads| reads.outside.is_empty())?;
    let mut said = format!("gate-report 1\n{sources}\n{} {argv:?}\n", gate.name());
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
    let mut said = String::new();
    for (path, entry) in corpus.entries() {
        if reads.covers(&Read::Path(path.clone())) {
            let id = corpus.oid(path).ok()??;
            said.push_str(&format!("{} {id} {path}\n", entry.mode()));
        }
    }
    Some(said)
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use wz_corpus::records::Records;
    use wz_corpus::scratch::{Fixture, TempDir};

    use super::{key, KeptReports};
    use crate::gate::{Context, Gate, Origin, Reads, Report};

    /// A gate that says how many bytes `a.txt` holds and counts its runs.
    struct Counted {
        reads: Reads,
        code: u8,
        runs: AtomicUsize,
    }

    impl Gate for Counted {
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

    /// One process of the gate over the tree at `root` with the reports kept in `dir`: what it
    /// said, its run taken for one worth keeping.
    fn asked(root: &Path, dir: &Path, sources: &str, gate: &'static Counted) -> Report {
        let cx = Context::new(root.to_path_buf());
        let records = Records::at(dir.to_path_buf());
        let mut reports = KeptReports::of(&cx, Some((records, sources.to_string())));
        let report = reports.main(gate, &check());
        let key = key(&cx, sources, gate, &check());
        reports.made.clear();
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
        // Red when what the gate reads, uncommitted, or the binary's sources are no part of it.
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
        let mut reports = KeptReports::of(&cx, Some((records, "s1".to_string())));
        let report = reports.main(gate, &check());
        reports.made.clear();
        let key = key(&cx, "s1", gate, &check()).unwrap();
        let (long, none) = (Duration::from_secs(1), Duration::ZERO);
        // A run shorter than naming its content was is not kept.
        reports.made_by(gate, &check(), key.clone(), &report, none, long);
        assert!(reports.made.is_empty());
        reports.made_by(gate, &check(), key.clone(), &report, long, none);
        assert_eq!(reports.made.len(), 1);
        std::fs::write(fx.root().join("a.txt"), "moved\n").unwrap();
        reports.keep();
        assert_eq!(Records::at(dir.path.join("kept")).read(&key), None);
    }
}
