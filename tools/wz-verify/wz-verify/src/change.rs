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
//! A gate whose verdict compares two trees ([`Gate::change_from`]) is asked of each parent, and
//! what it finds against every one of them is the change's.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use wz_corpus::readings::Readings;
use wz_corpus::{Corpus, Error, Tracer};

use crate::counts::{OfFiles, Parts};
use crate::gate::{Found, Gate, Moved, Report};

/// The tree `id` names (a commit or a tree object), its reads recorded by `tracer`.
#[expect(
    clippy::disallowed_methods,
    reason = "the one reader of a change's trees, traced by the run's tracer"
)]
pub(crate) fn read(root: &Path, id: &str, tracer: &Tracer) -> Result<Corpus, Error> {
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

/// What the comparing rule of `gate` finds in the change against every parent; None when the gate
/// compares no trees or no moved path is its subject.
fn compared(
    gate: &dyn Gate,
    tree: &Corpus,
    parents: &[Corpus],
    moved: &Moved,
    parts: &Parts<'_>,
) -> Option<Result<Vec<Found>, String>> {
    let merge = parents.len() > 1;
    let mut found: Option<Vec<Found>> = None;
    for parent in parents {
        let against = match gate.change_from(tree, parent, moved, merge, parts)? {
            Ok(against) => against,
            Err(why) => return Some(Err(why)),
        };
        match &mut found {
            None => found = Some(against),
            Some(held) => {
                let keys: BTreeSet<String> = against.into_iter().map(|f| f.key).collect();
                held.retain(|f| keys.contains(&f.key));
            }
        }
        if found.as_ref().is_some_and(Vec::is_empty) {
            break;
        }
    }
    found.map(Ok)
}

/// The gates of `gates` asked of the change `args` names: its tree, then each parent. Exit 1 on a
/// finding no parent has, on a gate that cannot judge and on a read a gate does not declare.
pub fn command(
    root: &Path,
    gates: &[&'static dyn Gate],
    args: &[String],
    kept: Option<&OfFiles>,
    readings: Option<&Arc<Readings>>,
) -> Report {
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
    let told = |id: &String| read(root, id, &tracer).map(|c| c.reading(readings.cloned()));
    let trees = told(tree).and_then(|tree| {
        let parents = parents
            .iter()
            .map(told)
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
        let parts = kept.map_or_else(Parts::none, |kept| kept.parts(gate.name()));
        let answer = compared(*gate, &tree, &parents, &moved, &parts)
            .or_else(|| asked(*gate, &tree, &parents, &moved));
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
pub(crate) use tests::{
    judged, lock_file, program, repository, untimed, FORMS, HOST, LANES, NOT_ASKED, REGISTER,
    REGISTERED, ROWS, TABLE,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gates::python_selftest_layer_gate::GATE;
    use wz_corpus::scratch::Fixture;

    pub(crate) const NOT_ASKED: &str =
        "change: no gate that answers a change has a moved path for its subject\n";
    pub(crate) const TABLE: &str = "docs/deterministic-tests/python-system-layer.tsv";
    pub(crate) const HOST: &str =
        "import subprocess\n\n\ndef selftest():\n    return subprocess.run([\"true\"])\n";
    pub(crate) const ROWS: &str = "path\tkind\tsources\treason\nscripts/lib/old.py\tsystem\tprocess\tits subject is the host\n";
    pub(crate) const LANES: &str = "python3 scripts/lib/base_gate.py --check\n";
    pub(crate) const REGISTER: &str = "deploy/fact_owners.json";
    pub(crate) const REGISTERED: &str = r#"{"layers": [{"crate": "wz-capi-demo", "layer": "L4",
 "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "The doors"}}], "outside": [], "primitives": [],
 "facts": [{"id": "places", "what": "the places", "owner": "L4", "modules": ["wz-capi-demo::places"],
 "basis": {"at": "docs/c-abi-architecture.md:1", "quote": "the places"}}], "repay": [], "paid": [],
 "entities": [], "duplicates": [], "carried": []}"#;
    const LAYERS: &str = "deploy/crate_layers.toml";
    pub(crate) const FORMS: &str = "deploy/image_forms.toml";

    /// The module of `text` run as a program: the reach takes no other for a gate.
    pub(crate) fn program(text: &str) -> String {
        format!("{text}\n\nif __name__ == \"__main__\":\n    pass\n")
    }

    /// A repository each gate that answers a change can judge; `scripts/lib/old.py` keeps its row.
    pub(crate) fn repository() -> (Fixture, String) {
        let fx = Fixture::new();
        let first = fx.commit(
            &[
                ("scripts/lib/old.py", Some(HOST)),
                (TABLE, Some(ROWS)),
                // A round-fed gate a lane runs, so the population is not empty.
                (
                    "scripts/lib/base_gate.py",
                    Some(&program("SUBJECT = \"docs/c-abi-architecture.md\"\n")),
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

    /// The change judged by `gate` alone: the cases of a gate stand beside it, so a change of
    /// another is none of theirs, and the tests of a gate are its cases too.
    pub(crate) fn judged(
        gate: &'static dyn Gate,
        fx: &Fixture,
        tree: &str,
        parents: &[&str],
    ) -> Report {
        let args: Vec<String> = std::iter::once(tree)
            .chain(parents.iter().copied())
            .map(str::to_string)
            .collect();
        command(fx.root(), &[gate], &args, None, None)
    }

    /// The lock file cargo writes for the workspace of `fx`, so a run with `--locked` takes it as
    /// it is.
    #[expect(
        clippy::disallowed_methods,
        reason = "a fixture's lock file is cargo's own, written once by it"
    )]
    pub(crate) fn lock_file(fx: &Fixture) -> String {
        let made = std::process::Command::new("cargo")
            .args(["generate-lockfile", "--offline"])
            .current_dir(fx.root())
            .output()
            .expect("cargo starts");
        assert!(made.status.success(), "{made:?}");
        std::fs::read_to_string(fx.root().join("Cargo.lock")).expect("the lock file")
    }

    /// The lines of `text`, the time each gate took taken off.
    pub(crate) fn untimed(text: &str) -> Vec<String> {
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
    fn change_leaves_a_parents_finding_to_the_parent() {
        let (fx, first) = repository();
        let red = fx.commit(&[("scripts/lib/new.py", Some(HOST))], &[]);
        // The same finding, its trail moved by an edit of the file it is about.
        let edited = HOST.replace(
            "def selftest",
            "def runs():\n    return selftest()\n\n\ndef selftest",
        );
        let next = fx.commit(&[("scripts/lib/new.py", Some(&edited))], &[]);
        let report = judged(GATE, &fx, &next, &[&red]);
        assert_eq!(report.code, 0, "{}", report.stderr);
        // Red when a merge is not asked what it combined, or answers for what one side had.
        assert_eq!(judged(GATE, &fx, &next, &[&first]).code, 1);
        assert_eq!(judged(GATE, &fx, &next, &[&first, &red]).code, 0);
        assert_eq!(judged(GATE, &fx, &red, &[&first, &red]).stdout, NOT_ASKED);
    }

    #[test]
    fn change_asks_nothing_of_paths_that_are_no_gates_subject() {
        let (fx, first) = repository();
        let second = fx.commit(&[("docs/.atomic/store.json", Some("{}\n"))], &[]);
        let report = judged(GATE, &fx, &second, &[&first]);
        assert_eq!(report.code, 0);
        assert_eq!(report.stdout, NOT_ASKED);
        assert!(report.stderr.is_empty());
    }

    const CRATE: &str = "[package]\nname = \"wz-capi-demo\"\n";
    const NEAR: &str = "crates/wz-capi-demo/tests/near.rs";
    const FAR: &str = "crates/wz-capi-demo/tests/far.rs";
    const QUIET: &str = "#[test]\nfn t() {}\n";
    const NAPS: &str = "#[test]\nfn t() {\n    std::thread::sleep(D);\n}\n";
    const SPAWNS: &str =
        "#[test]\nfn t() {\n    std::process::Command::new(\"true\").status().unwrap();\n}\n";

    /// A crate with two quiet test modules, as a commit.
    fn quiet_crate() -> (Fixture, String) {
        let fx = Fixture::new();
        let first = fx.commit(
            &[
                (
                    "Cargo.toml",
                    Some("[workspace]\nmembers = [\"crates/wz-capi-demo\"]\n"),
                ),
                ("crates/wz-capi-demo/Cargo.toml", Some(CRATE)),
                ("crates/wz-capi-demo/src/lib.rs", Some("pub fn run() {}\n")),
                (NEAR, Some(QUIET)),
                (FAR, Some(QUIET)),
            ],
            &[],
        );
        (fx, first)
    }

    #[test]
    fn change_refuses_a_host_test_a_change_adds_and_passes_a_clean_one() {
        use crate::gates::{deterministic_test_layer_gate, host_test_rule_gate};
        for (gate, red) in [
            (deterministic_test_layer_gate::GATE, SPAWNS),
            (host_test_rule_gate::GATE, NAPS),
        ] {
            let (fx, first) = quiet_crate();
            let clean = fx.commit(
                &[(NEAR, Some("#[test]\nfn t() {}\n#[test]\nfn u() {}\n"))],
                &[],
            );
            let report = judged(gate, &fx, &clean, &[&first]);
            assert_eq!(report.code, 0, "{}", report.stderr);
            let added = fx.commit(&[(NEAR, Some(red))], &[]);
            let report = judged(gate, &fx, &added, &[&clean]);
            assert_eq!(report.code, 1, "{}", report.stdout);
            assert!(
                report.stderr.contains("crates/wz-capi-demo"),
                "{}",
                report.stderr
            );
            // Red when a finding the parent has is laid on a change that leaves it alone.
            let other = fx.commit(&[(FAR, Some("#[test]\nfn t() {}\nfn u() {}\n"))], &[]);
            let report = judged(gate, &fx, &other, &[&added]);
            assert_eq!(report.code, 0, "{}", report.stderr);
        }
    }

    #[test]
    fn change_charges_a_merge_only_with_what_it_combined() {
        use crate::gates::{deterministic_test_layer_gate, host_test_rule_gate};
        for (gate, red) in [
            (deterministic_test_layer_gate::GATE, SPAWNS),
            (host_test_rule_gate::GATE, NAPS),
        ] {
            let (fx, _) = quiet_crate();
            let one = fx.commit(&[(NEAR, Some(red))], &[]);
            let two = fx.commit(&[(NEAR, Some(QUIET)), (FAR, Some(red))], &[]);
            let merged = fx.commit(&[(NEAR, Some(red))], &[]);
            let report = judged(gate, &fx, &merged, &[&one, &two]);
            assert_eq!(report.code, 0, "{}", report.stderr);
            // Red when a site the merge itself writes passes as a side's.
            let written = fx.commit(&[("crates/wz-capi-demo/tests/mine.rs", Some(red))], &[]);
            let report = judged(gate, &fx, &written, &[&one, &two]);
            assert_eq!(report.code, 1, "{}", report.stdout);
        }
    }

    /// What holds of each gate that answers a change, whichever they are.
    #[test]
    fn change_is_judged_by_every_gate_from_what_it_declares_it_reads() {
        let (fx, first) = repository();
        let lib = "mod places;\npub struct Door {\n    open: bool,\n    shut: bool,\n}\n";
        let second = fx.commit(
            &[
                ("crates/wz-capi-demo/src/lib.rs", Some(lib)),
                ("scripts/lib/plain.py", Some("VALUE = 1\n")),
                ("scripts/lane.sh", Some("true\n")),
                ("docs/run.md", Some("prose\n")),
            ],
            &[],
        );
        let mut asked = 0;
        for gate in crate::gates::ALL {
            let report = judged(*gate, &fx, &second, &[&first]);
            assert_eq!(report.code, 0, "{}{}", report.stdout, report.stderr);
            asked += usize::from(report.stdout != NOT_ASKED);
        }
        assert!(asked > 0);
    }

    #[test]
    fn change_names_what_it_cannot_judge() {
        let (fx, first) = repository();
        assert_eq!(judged(GATE, &fx, &first, &[]).code, 2);
        assert_eq!(command(fx.root(), &[GATE], &[], None, None).code, 2);
        assert_eq!(judged(GATE, &fx, "no-such-tree", &[&first]).code, 1);
        let gone = fx.commit(&[(TABLE, None), ("scripts/lib/new.py", Some(HOST))], &[]);
        let report = judged(GATE, &fx, &gone, &[&first]);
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
