// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! A gate's run over a tree in which nothing but what its port declares is what it was.
//!
//! A pass is kept by the content the port declares (`kept.rs`), so a read the declaration does not
//! name would leave a kept pass standing over a tree the gate refuses. A read through the run's
//! tracer is held to the declaration by every run ([`crate::gate::held_main`]). One that goes around
//! it, in a crate the gate asks or behind an allowance of its own, is recorded by nobody: here the
//! gate says over such a tree what it said over the repository, or it read something it did not
//! declare.

use std::path::{Path, PathBuf};
use std::time::Duration;

use wz_corpus::git::git_line;
use wz_corpus::scratch::TempDir;
use wz_corpus::{cargo_answers, Corpus, Entry, Read};

use crate::gate::{declared_reads, held_main, Context, Gate, Reads, Report};

/// What a file no declaration names holds in such a tree: no grammar a gate reads takes it.
const ANOTHER: &str = "not what this file holds \u{0} ((( [[[ {{{ \"\"\" ''' <<<\n";

/// A run and what it said.
#[derive(Debug)]
pub struct Said {
    pub argv: Vec<String>,
    pub report: Report,
}

/// For each run of `said` a pass of which is kept, how what `gate` says over the tree at `root`
/// with everything it does not declare replaced differs from what it said over that tree. The trees
/// are made in `scratch`; a run that takes more than `limit` of its own time is a finding.
pub fn strays(
    gate: &'static dyn Gate,
    root: &Path,
    said: &[Said],
    scratch: &Path,
    limit: Duration,
) -> Vec<String> {
    let mut found = Vec::new();
    let mut made: Option<(Reads, TempDir)> = None;
    let whole = Context::new(root.to_path_buf());
    for run in said {
        let Some(reads) = declared_reads(gate, &run.argv).filter(|r| r.outside.is_empty()) else {
            continue;
        };
        if made.as_ref().is_none_or(|(of, _)| *of != reads) {
            let corpus = whole.corpus().expect("the tree reads");
            let dir = TempDir::within(scratch, "wz-verify-apart-").expect("a scratch directory");
            replace(corpus, root, &reads, &dir.path).expect("the tree apart");
            made = Some((reads, dir));
        }
        let (_, dir) = made.as_ref().expect("made above");
        let (at, argv) = (dir.path.clone(), run.argv.clone());
        let words = run.argv.join(" ");
        match wz_corpus::hold::within(limit, move || held_main(gate, &Context::new(at), &argv)) {
            Ok((apart, _)) => found.extend(
                parted(&run.report, &apart)
                    .map(|line| format!("`{words}` over what it declares alone: {line}")),
            ),
            Err(took) => {
                found.push(format!(
                    "`{words}` over what it declares alone was still going after {:.1}s",
                    took.as_secs_f64()
                ));
                // The run left going reads the tree.
                std::mem::forget(made.take());
            }
        }
    }
    found
}

/// Where two reports of one run first part.
fn parted(whole: &Report, apart: &Report) -> Option<String> {
    if whole.code != apart.code {
        return Some(format!(
            "exit {} where it was {}; it said: {}{}",
            apart.code, whole.code, apart.stdout, apart.stderr
        ));
    }
    let lines = |report: &Report| format!("{}\n{}", report.stdout, report.stderr);
    let (then, now) = (lines(whole), lines(apart));
    let (mut then, mut now) = (then.lines(), now.lines());
    loop {
        match (then.next(), now.next()) {
            (None, None) => return None,
            (a, b) if a == b => {}
            (a, b) => {
                return Some(format!(
                    "`{}` where it was `{}`",
                    b.unwrap_or(""),
                    a.unwrap_or("")
                ))
            }
        }
    }
}

/// The tree of `corpus`, the checkout whose top level is `root`, made a checkout in `into` with the
/// same index, so a gate lists the same paths and submodules: a file `reads` covers, and where
/// it declares the graph one cargo reads, as it is; every other with [`ANOTHER`] in it; a submodule
/// only for cargo, whose path dependencies lead into one.
#[expect(
    clippy::disallowed_methods,
    reason = "the tree is made before the gate's run, in no run's record"
)]
fn replace(corpus: &Corpus, root: &Path, reads: &Reads, into: &Path) -> std::io::Result<()> {
    let asked = |dir: &Path, args: &[&str]| {
        git_line(dir, args).map_err(|e| std::io::Error::other(e.to_string()))
    };
    asked(into, &["init", "-q"])?;
    let index = |dir: &Path| -> std::io::Result<PathBuf> {
        Ok(dir.join(asked(dir, &["rev-parse", "--git-path", "index"])?))
    };
    std::fs::copy(index(root)?, index(into)?)?;
    let another = TempDir::within(into.parent().unwrap_or(into), "wz-verify-another-")?;
    let another = another.path.join("file");
    std::fs::write(&another, ANOTHER)?;
    for (path, entry) in corpus.entries() {
        let (from, to) = (root.join(path), into.join(path));
        if let Some(dir) = to.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if matches!(entry, Entry::Gitlink { .. }) {
            // Its directory is there, or git would list it as deleted.
            #[cfg(unix)]
            if reads.graph {
                std::os::unix::fs::symlink(&from, &to)?;
                continue;
            }
            std::fs::create_dir_all(&to)?;
            continue;
        }
        let its = reads.covers(&Read::Path(path.clone()))
            || (reads.graph && cargo_answers::decides(path));
        let from = if its { &from } else { &another };
        // A gate writes nothing, so one file stands for many.
        if std::fs::hard_link(from, &to).is_err() {
            std::fs::copy(from, &to)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::Duration;

    use wz_corpus::scratch::{Fixture, TempDir};

    use super::{strays, Said};
    use crate::gate::{held_main, Context, Gate, Origin, Reads, Report};

    /// A gate that declares `a.txt` and says the length of it, read through the corpus, and, where
    /// `around`, of `b.txt`, read around the tracer.
    struct Around {
        around: Option<&'static str>,
        outside: &'static [&'static str],
    }

    impl Gate for Around {
        fn origin(&self) -> Origin {
            Origin::Script("scripts/lib/around_gate.py")
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &["a.txt"],
                env: &[],
                outside: self.outside,
            })
        }

        #[expect(
            clippy::disallowed_methods,
            reason = "the read around the tracer this module finds"
        )]
        fn check(&self, cx: &Context) -> Report {
            let mut report = Report::default();
            let own = cx.corpus().unwrap().text("a.txt").unwrap().unwrap().len();
            report.out(format!("a {own}"));
            if let Some(path) = self.around {
                // Past the end of the record, as what a crate reads without a tracer is.
                cx.tracer().end();
                let root = cx.corpus().unwrap().root().unwrap();
                let bytes = std::fs::read(root.join(path)).map_or(0, |b| b.len());
                report.out(format!("{path} {bytes}"));
            }
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    fn found(gate: &'static Around, root: &Path) -> Vec<String> {
        let argv = vec!["--check".to_string()];
        let report = held_main(gate, &Context::new(root.to_path_buf()), &argv);
        // The tracer of the run has nothing to say of either gate.
        assert_eq!(report.code, 0, "{}", report.stderr);
        let scratch = TempDir::new("wz-verify-strays-").unwrap();
        let said = [Said { argv, report }];
        strays(gate, root, &said, &scratch.path, Duration::from_secs(60))
    }

    #[test]
    fn a_read_around_the_tracer_that_no_declaration_names_is_found() {
        static KEEPS: Around = Around {
            around: None,
            outside: &[],
        };
        static STRAYS: Around = Around {
            around: Some("b.txt"),
            outside: &[],
        };
        static RUN_EVERY_TIME: Around = Around {
            around: Some("b.txt"),
            outside: &["what it reads around the tracer"],
        };
        let fx = Fixture::new();
        fx.commit(&[("a.txt", Some("one\n")), ("b.txt", Some("b\n"))], &[]);
        assert_eq!(found(&KEEPS, fx.root()), Vec::<String>::new());
        let strays = found(&STRAYS, fx.root());
        assert_eq!(strays.len(), 1, "{strays:?}");
        assert!(strays[0].contains("where it was `b.txt 2`"), "{strays:?}");
        // Red when a gate no pass of which is kept is held to it.
        assert_eq!(found(&RUN_EVERY_TIME, fx.root()), Vec::<String>::new());
    }

    #[test]
    fn a_file_the_tree_does_not_track_is_not_in_the_tree_apart() {
        static STRAYS: Around = Around {
            around: Some("made.txt"),
            outside: &[],
        };
        let fx = Fixture::new();
        fx.commit(&[("a.txt", Some("one\n"))], &[]);
        std::fs::write(fx.root().join("made.txt"), "made\n").unwrap();
        assert_eq!(found(&STRAYS, fx.root()).len(), 1);
    }
}
