// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! What a ledger round's prose is held to before the ledger freezes it, by the three gates that
//! read it: an upstream citation resolves at the pin ([`upstream`]), a citation of this tree names
//! a line it has ([`tree`]), and a file of bullets holds one bullet a line ([`bullets`]).
//!
//! The gates of `wz-verify` ask the tree by these same functions. They stand in a crate of their
//! own because each landing that files a round runs them: the binary of this crate is made again
//! when one of the three rules or `wz-corpus` changes, and not when any other gate does. So nothing
//! here uses the crate of the gates.

pub mod bullets;
pub mod tree;
pub mod upstream;

use std::path::Path;

use wz_corpus::{Corpus, Error, Report, Tracer};

/// The tree a question is asked of.
pub struct Of<'a> {
    pub root: &'a Path,
    /// What records each read of the run.
    pub tracer: &'a Tracer,
    /// Its files, read when they are first asked for.
    pub corpus: &'a dyn Fn() -> Result<&'a Corpus, Error>,
}

/// What `args`, a gate and the flag of its question of a round's files, is answered; None when they
/// are no such question.
pub fn ask(of: &Of, args: &[String]) -> Option<Report> {
    let [gate, flag, files @ ..] = args else {
        return None;
    };
    if files.iter().any(|file| file.starts_with("--")) {
        return None;
    }
    match (gate.as_str(), flag.as_str()) {
        ("upstream_citation_anchor_gate", "--prose") => Some(upstream::check_prose(of, files)),
        ("tree_citation_gate", "--prose") => Some(tree::check_prose(of, files)),
        ("round_prose_shape", "--bullets") => Some(bullets::check(of, files)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{ask, Of};
    use std::path::Path;
    use wz_corpus::{Corpus, Report, Tracer};

    const TREE: &str = "tree_citation_gate";
    const UPSTREAM: &str = "upstream_citation_anchor_gate";
    const SHAPE: &str = "round_prose_shape";

    /// What `args` is answered over a tree of one file of two lines, at a root the disk lacks.
    fn asked(args: &[&str]) -> Option<Report> {
        let corpus = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\nfn g() {}\n")]);
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let of = Of {
            root: Path::new("/nonexistent"),
            tracer: &Tracer::default(),
            corpus: &|| Ok(&corpus),
        };
        ask(&of, &args)
    }

    #[test]
    fn a_question_of_no_round_is_not_answered() {
        for other in [
            &[][..],
            &[TREE],
            &[TREE, "--check"],
            &[TREE, "--bullets", "a"],
            &[SHAPE, "--prose", "a"],
            &["another_gate", "--prose", "a"],
            // Red when a question the gate answers with a second flag is answered as if it had none.
            &[UPSTREAM, "--prose", "a", "--resolve"],
        ] {
            assert!(asked(other).is_none(), "{other:?}");
        }
    }

    #[test]
    fn each_question_of_a_round_is_answered_by_its_rule() {
        let refused = |args: &[&str], why: &str| {
            let report = asked(args).expect("a question of a round");
            assert_eq!(report.code, 1, "{args:?}");
            assert!(report.stderr.contains(why), "{args:?}: {}", report.stderr);
        };
        refused(&[UPSTREAM, "--prose"], "no prose file given");
        refused(
            &[UPSTREAM, "--prose", "gone.txt"],
            "gone.txt is not readable",
        );
        refused(&[TREE, "--prose"], "--prose was given no file");
        refused(&[TREE, "--prose", "gone.txt"], "FileNotFoundError");
        refused(&[SHAPE, "--bullets", "gone.txt"], "FileNotFoundError");
        let none = asked(&[SHAPE, "--bullets"]).expect("a question of a round");
        assert_eq!(none.code, 0, "{}", none.stderr);
    }

    #[test]
    fn a_round_that_cites_a_line_the_tree_lacks_is_refused() {
        let dir = wz_corpus::scratch::TempDir::new("wz-round-prose-").expect("a directory");
        let at = |name: &str, text: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, text).expect("a file of the test");
            path.to_str().expect("a UTF-8 path").to_string()
        };
        let line = |n: u8| format!("See {}:{n}.\n", "crates/a/src/lib.rs");
        let (held, past) = (at("held", &line(2)), at("past", &line(3)));
        let held = asked(&[TREE, "--prose", &held]).expect("a question of a round");
        assert_eq!(held.code, 0, "{}", held.stderr);
        let past = asked(&[TREE, "--prose", &past]).expect("a question of a round");
        assert_eq!(past.code, 1);
        assert!(
            past.stderr.contains("line 3 is past the end"),
            "{}",
            past.stderr
        );
    }
}
