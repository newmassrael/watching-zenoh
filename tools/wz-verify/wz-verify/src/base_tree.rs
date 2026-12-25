// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tree a change stands on, for a gate that counts this one against it: a count the code
//! gives twice needs no table of what may be there, which would be a second record of it.
//!
//! Who asks for the count names the commit ([`ARG`]): the push hook main's tip as origin says it, the
//! check before a submission the commit the item left main at. The gate reads no `origin/main` of its
//! own, which is as old as the clone's last fetch: the landing queue's clone keeps none up to date,
//! and one read there lays on an item what the items landed before it added. A run that is named no
//! commit judges this tree by itself, so a lane's verdict is the tree's and not the clone's.

use wz_corpus::argparse::{Arg, Args};
use wz_corpus::{Corpus, Tracer};

use crate::gate::Context;

/// What the base is read as, which the `READS` of a gate that asks for it names, written out, in
/// `outside`: the reader of a lane's key reads that declaration as text.
pub const READ: &str = "the tree this one stands on";

/// The option of a gate that names the commit to count against.
pub const ARG: Arg = Arg::value(&["--base"], "base")
    .help("count against the tree of the commit this one left <base> at");

/// The commit `args` name, none where they name none.
pub fn named(args: &Args) -> Option<&str> {
    args.value("base")
}

/// The commit the tree at `root` left `named` at: `named` itself where this tree holds it.
fn base_of(root: &std::path::Path, named: &str, tracer: &Tracer) -> Result<String, String> {
    let git = tracer.outside(READ);
    let ask = |args: &[&str], owed: &str| {
        git.git_line(root, args)
            .map_err(|e| format!("git has no base to count against: {owed}: {e}"))
    };
    let commit = |of: &str| format!("{of}^{{commit}}");
    let head = ask(&["rev-parse", "--verify", &commit("HEAD")], "no HEAD")?;
    let given = ask(
        &["rev-parse", "--verify", &commit(named)],
        &format!("`{named}` is no commit of this clone"),
    )?;
    ask(
        &["merge-base", &head, &given],
        &format!("HEAD and `{named}` share no commit this clone has (fetch the whole history)"),
    )
}

/// The tree the one at `cx` stands on, where it left the commit `named`, its reads recorded as
/// [`READ`]'s.
#[expect(
    clippy::disallowed_methods,
    reason = "the one reader of the base, traced by the context's tracer"
)]
pub fn of(cx: &Context, named: &str) -> Result<(String, Corpus), String> {
    let tracer = cx.tracer().beyond(READ);
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let root = corpus
        .root()
        .ok_or("the tree is no checkout, so git has no base to count against")?;
    let base = base_of(root, named, &tracer)?;
    let tree = Corpus::commit(root, &base).map_err(|e| format!("base {base}: {e}"))?;
    Ok((base, tree.traced(tracer).reading(cx.readings())))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::{deterministic_test_layer_gate, host_test_rule_gate};
    use wz_corpus::scratch::Fixture;

    fn git(fx: &Fixture, args: &[&str]) -> String {
        let tracer = Tracer::default();
        let said = tracer.outside(READ).git_line(fx.root(), args);
        said.expect("git answers")
    }

    fn base(fx: &Fixture, named: &str) -> Result<String, String> {
        base_of(fx.root(), named, &Tracer::default())
    }

    /// Red when the base is another than the named commit's: a clone's own main, however old, says
    /// nothing.
    #[test]
    fn base_tree_is_where_the_tree_left_the_commit_it_is_named() {
        let fx = Fixture::new();
        let old = fx.commit(&[("a", Some("1"))], &[]);
        git(&fx, &["update-ref", "refs/remotes/origin/main", &old]);
        let main = fx.commit(&[("a", Some("2"))], &[]);
        let head = fx.commit(&[("a", Some("3"))], &[]);
        assert_eq!(base(&fx, &main), Ok(main.clone()));
        assert_eq!(base(&fx, &head), Ok(head.clone()));
        git(&fx, &["checkout", "-q", "--detach", &main]);
        assert_eq!(base(&fx, &head), Ok(main));
    }

    /// A name this clone has no commit of fails the gate, which counts against nothing else.
    #[test]
    fn base_tree_that_git_does_not_have_fails_each_gate_that_counts_against_it() {
        let fx = Fixture::new();
        fx.commit(&[("a", Some("1"))], &[]);
        let zero = "0".repeat(40);
        for gate in [
            deterministic_test_layer_gate::GATE,
            host_test_rule_gate::GATE,
        ] {
            for named in ["", "no-such-branch", &zero] {
                let argv = ["--check", "--base", named].map(String::from);
                let report = gate.main(&Context::new(fx.root().to_path_buf()), &argv);
                assert_eq!(report.code, 1, "{} {named}", gate.name());
                assert!(report.stderr.contains("has no base"), "{}", report.stderr);
            }
        }
    }

    /// A clone cut above the commit it is named says so.
    #[test]
    fn base_tree_is_none_where_the_history_was_cut_above_the_named_commit() {
        let fx = Fixture::new();
        let main = fx.commit(&[("a", Some("1"))], &[]);
        let head = fx.commit(&[("a", Some("2"))], &[]);
        let shallow = git(&fx, &["rev-parse", "--git-path", "shallow"]);
        std::fs::write(fx.root().join(shallow), format!("{head}\n")).expect("write");
        let cut = base(&fx, &main).expect_err("nothing is shared");
        assert!(cut.contains("fetch the whole history"), "{cut}");
    }
}
