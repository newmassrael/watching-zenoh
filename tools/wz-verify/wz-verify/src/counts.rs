// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify counts <tree>...`: what each gate that holds a count counts in each tree named
//! ([`Gate::counts`]), as one JSON object: the tree as it was named, the gate, the count, and for
//! each count `held`, what holds it with how many each holds, and `repair`, what a change does in
//! place of raising it.
//!
//! It judges nothing. `scripts/lib/held_counts.py` asks it of the tree a landing puts on main and of
//! main's tip in one run, so both are counted by the rules of one build, and compares them. A tree a
//! gate cannot count fails the run with nothing printed: a count left out would read as one that fell.

use std::path::Path;

use serde_json::{json, Map, Value};
use wz_corpus::Tracer;

use crate::change::read;
use crate::gate::{Gate, Report};

/// The counts of `gates` in each tree `args` names.
pub fn command(root: &Path, gates: &[&'static dyn Gate], args: &[String]) -> Report {
    let mut report = Report::default();
    if args.is_empty() {
        report.err("wz-verify counts: error: name the trees to count");
        report.code = 2;
        return report;
    }
    let mut trees = Map::new();
    for id in args {
        let tracer = Tracer::default();
        let tree = match read(root, id, &tracer) {
            Ok(tree) => tree,
            Err(why) => return Report::refused(format!("counts: FAIL -- {why}")),
        };
        let mut of_tree = Map::new();
        for gate in gates {
            tracer.begin();
            let counted = gate.counts(&tree);
            let reads = tracer.end();
            let name = gate.name();
            for read in &reads {
                if gate.reads().is_some_and(|declared| !declared.covers(read)) {
                    report.err(format!("gate {name} read {read} outside its READS"));
                    report.code = 1;
                }
            }
            match counted {
                None => {}
                Some(Err(why)) => {
                    report.err(format!("counts: {name}: FAIL -- cannot count {id}: {why}"));
                    report.code = 1;
                }
                Some(Ok(tallies)) => {
                    let of_gate: Map<String, Value> = tallies
                        .into_iter()
                        .map(|(count, tally)| {
                            let of = json!({"held": tally.held, "repair": tally.repair});
                            (count, of)
                        })
                        .collect();
                    of_tree.insert(name.to_string(), Value::Object(of_gate));
                }
            }
        }
        trees.insert(id.clone(), Value::Object(of_tree));
    }
    if report.code == 0 {
        report.out(Value::Object(trees).to_string());
    }
    report
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::gate::{Context, Origin, Reads, Tallies, Tally};
    use wz_corpus::scratch::Fixture;
    use wz_corpus::Corpus;

    /// Counts the lines of the one file it reads, and a file more than it declares where that one
    /// says so.
    struct Lines;

    impl Gate for Lines {
        fn origin(&self) -> Origin {
            Origin::Retired("wz-verify lines_gate")
        }

        fn reads(&self) -> Option<Reads> {
            Some(Reads {
                graph: false,
                paths: &["lines.txt"],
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

        fn counts(&self, tree: &Corpus) -> Option<Result<Tallies, String>> {
            let text = match tree.text("lines.txt") {
                Ok(Some(text)) => text,
                _ => return Some(Err("no lines.txt".to_string())),
            };
            if text.starts_with("more") {
                let _ = tree.text("other.txt");
            }
            let tally = Tally {
                held: BTreeMap::from([("lines.txt".to_string(), text.lines().count())]),
                repair: "write fewer".to_string(),
            };
            Some(Ok(BTreeMap::from([("lines".to_string(), tally)])))
        }
    }

    fn counted(fx: &Fixture, trees: &[&str]) -> Report {
        let args: Vec<String> = trees.iter().map(|tree| tree.to_string()).collect();
        command(fx.root(), &[&Lines], &args)
    }

    #[test]
    fn counts_prints_each_tree_it_was_named_and_what_holds_each_count() {
        let fx = Fixture::new();
        let one = fx.commit(&[("lines.txt", Some("a\n"))], &[]);
        let two = fx.commit(&[("lines.txt", Some("a\nb\n"))], &[]);
        let report = counted(&fx, &[&one, &two]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        let said: Value = serde_json::from_str(&report.stdout).expect("one JSON object");
        let held = |n: usize| json!({"lines_gate": {"lines": {"held": {"lines.txt": n}, "repair": "write fewer"}}});
        // Red when a tree is counted by the other's content, or left out.
        assert_eq!(said, json!({one.as_str(): held(1), two.as_str(): held(2)}));
    }

    #[test]
    fn counts_prints_nothing_of_a_tree_a_gate_cannot_count() {
        let fx = Fixture::new();
        let none = fx.commit(&[("other.txt", Some("a\n"))], &[]);
        let one = fx.commit(&[("lines.txt", Some("a\n"))], &[]);
        // Red when the tree that was counted is printed: the one that was not would read as none.
        let report = counted(&fx, &[&one, &none]);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert!(
            report.stderr.contains(&format!(
                "counts: lines_gate: FAIL -- cannot count {none}: no lines.txt"
            )),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn counts_refuses_a_read_the_gate_does_not_declare_a_tree_that_is_none_and_no_tree() {
        let fx = Fixture::new();
        let more = fx.commit(
            &[("lines.txt", Some("more\n")), ("other.txt", Some("x\n"))],
            &[],
        );
        let report = counted(&fx, &[&more]);
        assert_eq!((report.code, report.stdout.as_str()), (1, ""));
        assert!(
            report.stderr.contains("gate lines_gate read"),
            "{}",
            report.stderr
        );
        assert_eq!(counted(&fx, &["no-such-tree"]).code, 1);
        assert_eq!(counted(&fx, &[]).code, 2);
    }
}
