// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! The tree a change stands on, for a gate that counts this one against it: a count the code
//! gives twice needs no table of what may be there, which would be a second record of it.

use wz_corpus::{Corpus, Tracer};

use crate::gate::Context;

/// What the base is read as, which the `READS` of a gate that asks for it names, written out, in
/// `outside`: the reader of a lane's key reads that declaration as text.
pub const READ: &str = "the tree this one stands on";

/// The branch a change lands on.
const MAIN: &str = "origin/main";

/// The commit the tree at `root` stands on: where it left [`MAIN`], and on main itself its first
/// parent, the main before it.
fn base_of(root: &std::path::Path, tracer: &Tracer) -> Result<String, String> {
    let git = tracer.outside(READ);
    let ask = |args: &[&str], owed: &str| {
        git.git_line(root, args)
            .map_err(|e| format!("git has no base to count against: {owed}: {e}"))
    };
    let commit = |of: &str| format!("{of}^{{commit}}");
    let head = ask(&["rev-parse", "--verify", &commit("HEAD")], "no HEAD")?;
    let main = ask(
        &["rev-parse", "--verify", &commit(MAIN)],
        "fetch origin's main",
    )?;
    let base = ask(
        &["merge-base", &head, &main],
        "HEAD and origin's main share no commit this clone has (fetch the whole history)",
    )?;
    if base != head {
        return Ok(base);
    }
    ask(
        &["rev-parse", "--verify", &commit("HEAD^1")],
        "HEAD is on main and this clone has no parent of it (fetch the whole history)",
    )
}

/// The tree the one at `cx` stands on, its reads recorded as [`READ`]'s.
#[expect(
    clippy::disallowed_methods,
    reason = "the one reader of the base, traced by the context's tracer"
)]
pub fn of(cx: &Context) -> Result<(String, Corpus), String> {
    let tracer = cx.tracer().beyond(READ);
    let corpus = cx.corpus().map_err(|e| e.to_string())?;
    let root = corpus
        .root()
        .ok_or("the tree is no checkout, so git has no base to count against")?;
    let base = base_of(root, &tracer)?;
    let tree = Corpus::commit(root, &base).map_err(|e| format!("base {base}: {e}"))?;
    Ok((base, tree.traced(tracer)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gate::Gate;
    use crate::gates::{deterministic_test_layer_gate, host_test_rule_gate};
    use wz_corpus::scratch::Fixture;

    /// Name `commit` origin's main in the fixture's repository.
    fn main_is(fx: &Fixture, commit: &str) {
        git(fx, &["update-ref", "refs/remotes/origin/main", commit]);
    }

    fn git(fx: &Fixture, args: &[&str]) -> String {
        let tracer = Tracer::default();
        let said = tracer.outside(READ).git_line(fx.root(), args);
        said.expect("git answers")
    }

    fn base(fx: &Fixture) -> Result<String, String> {
        base_of(fx.root(), &Tracer::default())
    }

    #[test]
    fn base_tree_is_where_the_tree_left_main_and_on_main_its_parent() {
        let fx = Fixture::new();
        let first = fx.commit(&[("a", Some("1"))], &[]);
        let unnamed = base(&fx).expect_err("no main is known");
        assert!(unnamed.contains("fetch origin's main"), "{unnamed}");
        main_is(&fx, &first);
        let rootless = base(&fx).expect_err("the first commit has no parent");
        assert!(rootless.contains("no parent of it"), "{rootless}");
        let second = fx.commit(&[("a", Some("2"))], &[]);
        assert_eq!(base(&fx), Ok(first.clone()));
        main_is(&fx, &second);
        assert_eq!(base(&fx), Ok(first));
        fx.commit(&[("a", Some("3"))], &[]);
        fx.commit(&[("a", Some("4"))], &[]);
        assert_eq!(base(&fx), Ok(second));
    }

    /// A clone with one commit of the history has no base, and each gate that counts against it says so and fails.
    #[test]
    fn base_tree_that_git_does_not_have_fails_each_gate_that_counts_against_it() {
        let fx = Fixture::new();
        let first = fx.commit(&[("a", Some("1"))], &[]);
        let second = fx.commit(&[("a", Some("2"))], &[]);
        main_is(&fx, &second);
        let shallow = git(&fx, &["rev-parse", "--git-path", "shallow"]);
        std::fs::write(fx.root().join(shallow), format!("{second}\n")).expect("write");
        for gate in [
            deterministic_test_layer_gate::GATE,
            host_test_rule_gate::GATE,
        ] {
            let report = gate.check(&Context::new(fx.root().to_path_buf()));
            assert_eq!(report.code, 1, "{}", gate.name());
            assert!(report.stderr.contains("has no base"), "{}", report.stderr);
            assert!(!report.stderr.contains(&first), "{}", report.stderr);
        }
    }
}
