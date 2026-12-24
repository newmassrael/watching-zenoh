// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify change <tree> <parent>...`: what a change puts into the tree that no parent of it
//! had, by the gates that answer it in under a second ([`Gate::change`]).
//!
//! The commit hook asks it of the tree the commit carries (`git write-tree`) and of the commits
//! it stands on (`scripts/lib/change-gates.sh`). Layer C0 judges the whole tree by the same rules
//! after the landing; asked here, a finding is named to the one who makes it, before it lands.
//! A path is moved when its content is that of no parent, so a merge is asked only what it
//! combined, and a finding a parent already has is that parent's and no refusal of this change.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Instant;

use wz_corpus::{Corpus, Error, Tracer};

use crate::gate::{Found, Gate, Moved, Report};

/// The tree `id` names (a commit or a tree object), its reads recorded by `tracer`.
#[expect(
    clippy::disallowed_methods,
    reason = "the one reader of a change's trees, traced by the run's tracer"
)]
fn read(root: &Path, id: &str, tracer: &Tracer) -> Result<Corpus, Error> {
    Corpus::tree(root, id).map(|corpus| corpus.traced(tracer.clone()))
}

/// The paths whose content in `tree` is that of none of `parents`.
fn moved(tree: &Corpus, parents: &[Corpus]) -> Result<Moved, Error> {
    let mut out = Moved::default();
    let paths: BTreeSet<&String> = std::iter::once(tree)
        .chain(parents)
        .flat_map(|corpus| corpus.entries().keys())
        .collect();
    for path in paths {
        let now = tree.oid(path)?;
        let mut held = false;
        let mut same = false;
        for parent in parents {
            let then = parent.oid(path)?;
            held |= then.is_some();
            same |= then == now;
        }
        if same {
            continue;
        }
        if !held {
            out.added.insert(path.clone());
        }
        out.paths.insert(path.clone());
    }
    Ok(out)
}

/// What `gate` finds in the change's tree and in no parent; None when the change is none of its
/// subject. A screen that finds something is answered by the gate's whole verdict.
fn asked(
    gate: &dyn Gate,
    tree: &Corpus,
    parents: &[Corpus],
    moved: &Moved,
) -> Option<Result<Vec<Found>, String>> {
    let screened = new_in(tree, parents, |corpus| gate.change(corpus, moved))?;
    if matches!(&screened, Ok(found) if found.is_empty()) {
        return Some(screened);
    }
    new_in(tree, parents, |corpus| gate.change_whole(corpus, moved)).or(Some(screened))
}

/// What `ask` finds in `tree` and in no parent. A parent it cannot judge has no finding to take
/// off.
fn new_in(
    tree: &Corpus,
    parents: &[Corpus],
    ask: impl Fn(&Corpus) -> Option<Result<Vec<Found>, String>>,
) -> Option<Result<Vec<Found>, String>> {
    let mut found = match ask(tree)? {
        Ok(found) => found,
        Err(why) => return Some(Err(why)),
    };
    for parent in parents {
        if found.is_empty() {
            break;
        }
        if let Some(Ok(had)) = ask(parent) {
            let had: BTreeSet<String> = had.into_iter().map(|f| f.key).collect();
            found.retain(|f| !had.contains(&f.key));
        }
    }
    Some(Ok(found))
}

/// The gates of `gates` asked of the change `args` names: its tree, then each parent. Exit 1 on a
/// finding no parent has, on a gate that cannot judge and on a read a gate does not declare.
pub fn command(root: &Path, gates: &[&'static dyn Gate], args: &[String]) -> Report {
    let mut report = Report::default();
    let [tree, parents @ ..] = args else {
        report.err("wz-verify change: error: name the tree of the change and its parents");
        report.code = 2;
        return report;
    };
    if parents.is_empty() {
        report.err("wz-verify change: error: name the parents of the change");
        report.code = 2;
        return report;
    }
    let tracer = Tracer::default();
    let trees = read(root, tree, &tracer).and_then(|tree| {
        let parents = parents
            .iter()
            .map(|parent| read(root, parent, &tracer))
            .collect::<Result<Vec<Corpus>, Error>>()?;
        let moved = moved(&tree, &parents)?;
        Ok((tree, parents, moved))
    });
    let (tree, parents, moved) = match trees {
        Ok(trees) => trees,
        Err(why) => return Report::refused(format!("change: FAIL -- {why}")),
    };
    let mut count = 0;
    for gate in gates {
        let start = Instant::now();
        tracer.begin();
        let answer = asked(*gate, &tree, &parents, &moved);
        let reads = tracer.end();
        let Some(answer) = answer else {
            continue;
        };
        count += 1;
        let name = gate.name();
        let took = format!("{:.2} s", start.elapsed().as_secs_f64());
        for read in &reads {
            if gate.reads().is_some_and(|declared| !declared.covers(read)) {
                report.err(format!("gate {name} read {read} outside its READS"));
                report.code = 1;
            }
        }
        match answer {
            Err(why) => {
                report.err(format!("change: {name}: FAIL -- cannot judge: {why}"));
                report.code = 1;
            }
            Ok(found) if found.is_empty() => {
                report.out(format!("change: {name}: OK ({took})"));
            }
            Ok(mut found) => {
                // A count off by several is as many findings of one sentence.
                found.dedup_by(|a, b| a.text == b.text);
                report.err(format!(
                    "change: {name}: FAIL -- {} finding(s) no parent of this change has ({took}):",
                    found.len()
                ));
                for one in found {
                    report.err(format!("  - {}", one.text));
                }
                report.code = 1;
            }
        }
    }
    if count == 0 {
        report.out("change: no gate that answers a change has a moved path for its subject");
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use wz_corpus::scratch::Fixture;

    const TABLE: &str = "docs/deterministic-tests/python-system-layer.tsv";
    const HOST: &str =
        "import subprocess\n\n\ndef selftest():\n    return subprocess.run([\"true\"])\n";
    const ROWS: &str = "path\tkind\tsources\treason\nscripts/lib/old.py\tsystem\tprocess\tits subject is the host\n";
    const LANES: &str = "python3 scripts/lib/base_gate.py --check\n";
    const REGISTER: &str = "deploy/fact_owners.json";
    const REGISTERED: &str = r#"{"layers": [{"crate": "wz-capi-demo", "layer": "L4",
 "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "The doors"}}], "outside": [], "primitives": [],
 "facts": [{"id": "places", "what": "the places", "owner": "L4", "modules": ["wz-capi-demo::places"],
 "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "the places"}}], "repay": [], "paid": [],
 "entities": [], "duplicates": [], "carried": []}"#;
    const LAYERS: &str = "deploy/crate_layers.toml";
    const FORMS: &str = "deploy/image_forms.toml";

    /// A repository each of the three gates can judge; `scripts/lib/old.py` keeps its row.
    fn repository() -> (Fixture, String) {
        let fx = Fixture::new();
        let first = fx.commit(
            &[
                ("scripts/lib/old.py", Some(HOST)),
                (TABLE, Some(ROWS)),
                // A round-fed gate a lane runs, so the population is not empty.
                (
                    "scripts/lib/base_gate.py",
                    Some("SUBJECT = \"docs/c-abi-architecture.md\"\n"),
                ),
                ("scripts/run-ci.sh", Some(LANES)),
                (
                    "docs/c-abi-architecture.md",
                    Some("The doors keep the places.\n"),
                ),
                (REGISTER, Some(REGISTERED)),
                (
                    LAYERS,
                    Some("[[layer]]\nname = \"abi\"\nmembers = [\"wz-capi-demo\"]\n"),
                ),
                (FORMS, Some("# The forms of the images.\n")),
                (
                    "Cargo.toml",
                    Some("[workspace]\nmembers = [\"crates/wz-capi-demo\"]\n"),
                ),
                (
                    "crates/wz-capi-demo/Cargo.toml",
                    Some("[package]\nname = \"wz-capi-demo\"\n[features]\nstd = []\n"),
                ),
                (
                    "crates/wz-capi-demo/src/lib.rs",
                    Some("mod places;\npub struct Door {\n    open: bool,\n}\n"),
                ),
                (
                    "crates/wz-capi-demo/src/places.rs",
                    Some("pub struct Places {\n    rows: Vec<Place>,\n}\n"),
                ),
            ],
            &[],
        );
        (fx, first)
    }

    fn judged(fx: &Fixture, tree: &str, parents: &[&str]) -> Report {
        let args: Vec<String> = std::iter::once(tree)
            .chain(parents.iter().copied())
            .map(str::to_string)
            .collect();
        command(fx.root(), crate::gates::ALL, &args)
    }

    /// The lock file cargo writes for the workspace of `fx`, so a run with `--locked` takes it as
    /// it is.
    #[expect(
        clippy::disallowed_methods,
        reason = "a fixture's lock file is cargo's own, written once by it"
    )]
    fn lock_file(fx: &Fixture) -> String {
        let made = std::process::Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(fx.root())
            .output()
            .expect("cargo starts");
        assert!(made.status.success(), "{made:?}");
        std::fs::read_to_string(fx.root().join("Cargo.lock")).expect("the lock file")
    }

    /// The lines of `text`, the time each gate took taken off.
    fn untimed(text: &str) -> Vec<String> {
        text.lines()
            .map(|line| match line.rfind(" (") {
                Some(at) if line.ends_with(" s)") || line.ends_with(" s):") => {
                    line[..at].to_string()
                }
                _ => line.to_string(),
            })
            .collect()
    }

    #[test]
    fn change_refuses_a_selftest_that_reaches_the_host_and_has_no_row() {
        let (fx, first) = repository();
        let second = fx.commit(&[("scripts/lib/new.py", Some(HOST))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}{}", report.stdout, report.stderr);
        let said = untimed(&report.stderr);
        assert_eq!(said.len(), 2, "{said:?}");
        assert_eq!(
            said[0],
            "change: python_selftest_layer_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `scripts/lib/new.py` reaches process and has no row:"),
            "{said:?}"
        );
        // Red when the row given in the same change does not answer it.
        let rows = format!("{ROWS}scripts/lib/new.py\tsystem\tprocess\tthe host too\n");
        let third = fx.commit(&[(TABLE, Some(&rows))], &[]);
        let report = judged(&fx, &third, &[&first]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            untimed(&report.stdout),
            [
                "change: prose_feature_gate: OK",
                "change: python_selftest_layer_gate: OK",
                "change: round_fed_gate_reach: OK",
                "change: upstream_citation_anchor_gate: OK"
            ]
        );
    }

    #[test]
    fn change_follows_a_moved_module_to_the_selftests_that_use_it() {
        let (fx, _) = repository();
        let before = fx.commit(
            &[
                ("scripts/lib/helper.py", Some("def ask():\n    return 1\n")),
                (
                    "scripts/lib/user.py",
                    Some("import helper\n\n\ndef selftest():\n    return helper.ask()\n"),
                ),
            ],
            &[],
        );
        let after = fx.commit(
            &[(
                "scripts/lib/helper.py",
                Some("import subprocess\n\n\ndef ask():\n    return subprocess.run([])\n"),
            )],
            &[],
        );
        // Red when only the moved file is asked: its selftest is none, the caller's is.
        let report = judged(&fx, &after, &[&before]);
        assert_eq!(report.code, 1);
        assert!(
            report
                .stderr
                .contains("`scripts/lib/user.py` reaches process"),
            "{}",
            report.stderr
        );
        // Red when a module taken away is followed to nothing.
        let gone = fx.commit(&[("scripts/lib/old.py", None)], &[]);
        let report = judged(&fx, &gone, &[&after]);
        assert!(
            report
                .stderr
                .contains("`scripts/lib/old.py` has a row but is not a tracked script"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn change_leaves_a_parents_finding_to_the_parent() {
        let (fx, first) = repository();
        let red = fx.commit(&[("scripts/lib/new.py", Some(HOST))], &[]);
        // The same finding, its trail moved by an edit of the file it is about.
        let edited = HOST.replace(
            "def selftest",
            "def runs():\n    return selftest()\n\n\ndef selftest",
        );
        let next = fx.commit(&[("scripts/lib/new.py", Some(&edited))], &[]);
        let report = judged(&fx, &next, &[&red]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        // Red when a merge is not asked what it combined, or answers for what one side had.
        assert_eq!(judged(&fx, &next, &[&first]).code, 1);
        assert_eq!(judged(&fx, &next, &[&first, &red]).code, 0);
        assert_eq!(
            judged(&fx, &red, &[&first, &red]).stdout,
            "change: no gate that answers a change has a moved path for its subject\n"
        );
    }

    #[test]
    fn change_refuses_a_new_gate_no_lane_runs() {
        let (fx, first) = repository();
        let fed = "SUBJECT = \"scripts/run-ci.sh\"\n";
        let second = fx.commit(&[("scripts/lib/fed_gate.py", Some(fed))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: round_fed_gate_reach: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `fed_gate.py` is fed by"),
            "{said:?}"
        );
        let lanes = format!("{LANES}python3 scripts/lib/fed_gate.py --check\n");
        let third = fx.commit(&[("scripts/run-ci.sh", Some(&lanes))], &[]);
        assert_eq!(judged(&fx, &third, &[&first]).code, 0);
        // Red when an edit of a gate that was there asks the whole reach again.
        let more = format!("{fed}MORE = 1\n");
        let fourth = fx.commit(&[("scripts/lib/fed_gate.py", Some(&more))], &[]);
        assert_eq!(
            untimed(&judged(&fx, &fourth, &[&third]).stdout),
            [
                "change: prose_feature_gate: OK",
                "change: python_selftest_layer_gate: OK",
                "change: upstream_citation_anchor_gate: OK"
            ]
        );
    }

    #[test]
    fn change_refuses_rows_kept_where_the_register_gives_no_fact() {
        let (fx, first) = repository();
        let lib = "mod places;\npub struct Door {\n    open: bool,\n    waiting: Vec<Call>,\n}\n";
        let second = fx.commit(&[("crates/wz-capi-demo/src/lib.rs", Some(lib))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: fact_owner_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].contains("crates/wz-capi-demo/src/lib.rs:4: ")
                && said[1].contains("Door.waiting keeps rows (Vec)"),
            "{said:?}"
        );
        // Red when the holder the parent has is laid on an edit that only moves its line.
        let third = fx.commit(
            &[(
                "crates/wz-capi-demo/src/lib.rs",
                Some(&format!("//! Doors.\n{lib}")),
            )],
            &[],
        );
        assert_eq!(judged(&fx, &third, &[&second]).code, 0);
    }

    #[test]
    fn change_clears_what_only_the_screen_of_the_owners_finds() {
        let (fx, first) = repository();
        let lib = "mod places;\n#[cfg(test)]\nmod tests;\ntype Seen = u8;\n";
        let second = fx.commit(
            &[
                ("crates/wz-capi-demo/src/lib.rs", Some(lib)),
                (
                    "crates/wz-capi-demo/src/tests.rs",
                    Some("struct Case {\n    rows: Vec<Call>,\n}\n"),
                ),
            ],
            &[],
        );
        // Red when a file is judged without what the rest of its crate says of it: that it is a
        // test's, or what its alias is.
        assert_eq!(judged(&fx, &second, &[&first]).code, 0);
        let third = fx.commit(
            &[(
                "crates/wz-capi-demo/src/door.rs",
                Some("pub struct Door {\n    last: [Seen; 2],\n}\n"),
            )],
            &[],
        );
        assert_eq!(judged(&fx, &third, &[&second]).code, 0);
        // Red when the rows a moved register no longer owns are not looked for once it is wrong.
        let moved = REGISTERED.replace(
            "\"paid\": []",
            "\"paid\": [\"wz-capi-demo::places::Places.rows\"]",
        );
        let fourth = fx.commit(
            &[(
                REGISTER,
                Some(&moved.replace("wz-capi-demo::places\"", "wz-capi-demo::gone\"")),
            )],
            &[],
        );
        let report = judged(&fx, &fourth, &[&third]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        assert!(
            report
                .stderr
                .contains("wz-capi-demo::places::Places.rows keeps rows"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn change_lists_what_each_form_of_the_tree_links() {
        let (fx, _) = repository();
        let lock = lock_file(&fx);
        let form = |feature: &str| {
            format!(
                "[[form]]\nname = \"demo\"\npackage = \"wz-capi-demo\"\nfeatures = [\"{feature}\"]\n"
            )
        };
        let before = fx.commit(
            &[("Cargo.lock", Some(&lock)), (FORMS, Some(&form("std")))],
            &[],
        );
        // A register that owns the places no more: the screen finds their rows, so the whole
        // grade runs, its entity stage too, over the tree object the commit carries.
        let moved = REGISTERED.replace("wz-capi-demo::places\"", "wz-capi-demo::gone\"");
        let after = fx.commit(&[(REGISTER, Some(&moved))], &[]);
        let report = judged(&fx, &after, &[&before]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        // Red when the forms of a tree object are refused for want of a work tree.
        assert!(!report.stderr.contains("cannot judge"), "{}", report.stderr);
        assert!(
            report
                .stderr
                .contains("wz-capi-demo::places::Places.rows keeps rows"),
            "{}",
            report.stderr
        );
        // Red when what cargo lists of the tree's form is not read: a feature its package lacks.
        let broken = fx.commit(&[(FORMS, Some(&form("gone")))], &[]);
        let report = judged(&fx, &broken, &[&before]);
        assert!(
            report
                .stderr
                .contains("  - form demo: cargo tree cannot list what it links: "),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn change_refuses_a_command_that_names_no_feature() {
        let (fx, first) = repository();
        let says =
            |feature: &str| format!("Run cargo test -p wz-capi-demo --features {feature} here.\n");
        let second = fx.commit(&[("docs/run.md", Some(&says("gone")))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: prose_feature_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(said[1].starts_with("  - docs/run.md:1: "), "{said:?}");
        // Red when the command a parent holds is laid on an edit that only moves its line.
        let third = fx.commit(
            &[("docs/run.md", Some(&format!("First.\n{}", says("gone"))))],
            &[],
        );
        assert_eq!(judged(&fx, &third, &[&second]).code, 0);
        let fourth = fx.commit(&[("docs/run.md", Some(&says("std")))], &[]);
        assert_eq!(judged(&fx, &fourth, &[&first]).code, 0);
    }

    #[test]
    fn change_refuses_a_citation_removed_with_its_budget_left() {
        let (fx, _) = repository();
        let cited = ["io", "zenoh-link", "src", "lib.rs"].join("/");
        let held = fx.commit(
            &[("docs/up.md", Some(&format!("{cited}:1 and {cited}:2\n")))],
            &[],
        );
        let gone = fx.commit(&[("docs/up.md", Some("prose\n"))], &[]);
        let report = judged(&fx, &gone, &[&held]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = untimed(&report.stderr);
        // Red when a count off by two is told twice.
        let lines: Vec<&String> = said
            .iter()
            .filter(|s| s.contains(" line-form citation"))
            .collect();
        assert_eq!(lines.len(), 1, "{said:?}");
        assert!(
            lines[0].starts_with("  - 0 line-form citation(s), budget "),
            "{said:?}"
        );
        // Red when an edit that moves no citation is told of the counts main is off by.
        let next = fx.commit(&[("docs/up.md", Some("more prose\n"))], &[]);
        assert_eq!(judged(&fx, &next, &[&gone]).code, 0);
    }

    /// Main is one bare citation over, and the item moves the gate's own file and no citation.
    #[test]
    fn change_leaves_a_count_main_is_off_by_to_main() {
        const GATE: &str = "tools/wz-verify/wz-verify/src/gates/upstream_citation_anchor_gate.rs";
        let own = include_str!("gates/upstream_citation_anchor_gate.rs");
        let budget = crate::gates::upstream_citation_anchor_gate::Budgets::tree().bare;
        let cited = ["io", "zenoh-link", "src", "lib.rs"].join("/") + "\n";
        let (fx, _) = repository();
        let before_the_gate = fx.commit(&[("docs/up.md", Some(&cited.repeat(budget + 1)))], &[]);
        let main = fx.commit(&[(GATE, Some(own))], &[]);
        let item = fx.commit(&[(GATE, Some(&format!("{own}// More.\n")))], &[]);
        // Red when the excess of main is laid on an item that moves the gate and no budget, or on
        // one whose main has no such file yet.
        for parent in [&main, &before_the_gate] {
            let report = judged(&fx, &item, &[parent]);
            assert_eq!(report.code, 0, "{}", report.stderr);
        }
        // Red when that excess hides the citation the same item adds.
        let more = fx.commit(&[("docs/up.md", Some(&cited.repeat(budget + 2)))], &[]);
        let report = judged(&fx, &more, &[&main]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let told = format!("{} bare citation(s), budget {budget}: ", budget + 2);
        assert!(report.stderr.contains(&told), "{}", report.stderr);
    }

    #[test]
    fn change_refuses_a_function_deleted_with_its_calls_left() {
        let (fx, _) = repository();
        let library = "lib_open() { :; }\nlib_holds() { lib_open; }\n";
        let before = fx.commit(
            &[
                ("scripts/lib/library.sh", Some(library)),
                (
                    "scripts/lane.sh",
                    Some("source scripts/lib/library.sh\nlib_holds\n"),
                ),
            ],
            &[],
        );
        let after = fx.commit(
            &[("scripts/lib/library.sh", Some("lib_open() { :; }\n"))],
            &[],
        );
        // Red when only the moved file's calls are held: the call is in the one that did not move.
        let report = judged(&fx, &after, &[&before]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: shell_call_defined_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `scripts/lane.sh`:2: calls the function `lib_holds`, "),
            "{said:?}"
        );
        // Red when the call a parent holds is laid on an edit that only moves its line.
        let lane = "source scripts/lib/library.sh\ntrue\nlib_holds\n";
        let next = fx.commit(&[("scripts/lane.sh", Some(lane))], &[]);
        assert_eq!(judged(&fx, &next, &[&after]).code, 0);
        // Red when a script taken away with the definitions in it is no subject.
        let gone = fx.commit(&[("scripts/lib/library.sh", None)], &[]);
        let report = judged(&fx, &gone, &[&before]);
        assert!(
            report
                .stderr
                .contains("sources `scripts/lib/library.sh`, which the tree does not hold"),
            "{}",
            report.stderr
        );
    }

    #[test]
    fn change_asks_nothing_of_paths_that_are_no_gates_subject() {
        let (fx, first) = repository();
        let second = fx.commit(&[("docs/.atomic/store.json", Some("{}\n"))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 0);
        assert_eq!(
            report.stdout,
            "change: no gate that answers a change has a moved path for its subject\n"
        );
        assert!(report.stderr.is_empty());
    }

    /// The descriptor of a round, alone in its commit and in a folder nothing else is tracked in.
    #[test]
    fn change_asks_no_count_of_the_tree_of_a_round_not_filed() {
        let (fx, first) = repository();
        let cited = ["io", "zenoh-link", "src", "lib.rs"].join("/") + ":1\n";
        let second = fx.commit(&[("docs/rounds/pending/a.toml", Some(&cited))], &[]);
        let report = judged(&fx, &second, &[&first]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        // Red when the citation, or the folder that is new with the file, has the whole tree counted.
        assert_eq!(untimed(&report.stdout), ["change: prose_feature_gate: OK"]);
    }

    #[test]
    fn change_names_what_it_cannot_judge() {
        let (fx, first) = repository();
        assert_eq!(judged(&fx, &first, &[]).code, 2);
        assert_eq!(command(fx.root(), crate::gates::ALL, &[]).code, 2);
        assert_eq!(judged(&fx, "no-such-tree", &[&first]).code, 1);
        let gone = fx.commit(&[(TABLE, None), ("scripts/lib/new.py", Some(HOST))], &[]);
        let report = judged(&fx, &gone, &[&first]);
        assert_eq!(report.code, 1);
        assert!(
            report
                .stderr
                .contains("change: python_selftest_layer_gate: FAIL -- cannot judge: "),
            "{}",
            report.stderr
        );
    }
}
