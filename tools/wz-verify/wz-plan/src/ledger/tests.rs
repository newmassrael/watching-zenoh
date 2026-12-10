// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The selftest of `gate_ledger.py`: a fake lane set over a scratch repository, each assertion
//! naming what, if broken, turns it red.

use super::*;
use std::cell::Cell;
use wz_corpus::pyre::Re;
use wz_corpus::scratch::TempDir;

/// `FakeDigest`: each lane reads one path, and its digest is the hash of its id and that path's
/// blob in the commit.
struct FakeDigest {
    root: PathBuf,
    spec: Vec<(&'static str, &'static str, &'static str)>,
    /// (rev, decls_from) of every read
    reads: Vec<(String, Option<String>)>,
    /// id -> declared tier, and the ids whose inputs are the whole tree; empty unless a case
    /// sets them
    tiers: Vec<(&'static str, &'static str)>,
    opaque: Vec<&'static str>,
    /// the revs whose lane set was read as a tree only compared with the judged one
    compared: Vec<String>,
}

impl Provider for FakeDigest {
    fn lanes(
        &mut self,
        rev: &str,
        decls_from: Option<&str>,
        judged: bool,
    ) -> Result<Vec<J>, Error> {
        self.reads
            .push((rev.to_string(), decls_from.map(String::from)));
        if !judged {
            self.compared.push(rev.to_string());
        }
        Ok(self
            .spec
            .iter()
            .map(|(id, class, _)| {
                let tier = self
                    .tiers
                    .iter()
                    .find(|(i, _)| i == id)
                    .map_or("", |(_, t)| *t);
                J::Dict(vec![
                    ("id".into(), J::s(*id)),
                    ("class".into(), J::s(*class)),
                    ("tier".into(), J::s(tier)),
                    ("opaque".into(), J::Bool(self.opaque.contains(id))),
                    (
                        "unit".into(),
                        J::Dict(vec![
                            ("name".into(), J::s(*id)),
                            ("argv".into(), J::strs(["run", id])),
                        ]),
                    ),
                ])
            })
            .collect())
    }

    fn digest(
        &mut self,
        rev: &str,
        lane_id: &str,
        decls_from: Option<&str>,
    ) -> Result<String, Error> {
        self.reads
            .push((rev.to_string(), decls_from.map(String::from)));
        let path = self
            .spec
            .iter()
            .find(|(id, _, _)| *id == lane_id)
            .map(|(_, _, p)| *p)
            .expect("a fake lane");
        let blob = git(&self.root, &["rev-parse", &format!("{rev}:{path}")], false)?;
        Ok(sha(format!("{lane_id}\0{}", py::strip(&blob)).as_bytes()))
    }

    fn explain(
        &mut self,
        _base: &str,
        _head: &str,
        lane_id: &str,
    ) -> Result<Option<String>, Error> {
        let path = self
            .spec
            .iter()
            .find(|(id, _, _)| *id == lane_id)
            .map(|(_, _, p)| *p)
            .unwrap_or("");
        Ok(Some(format!("reads {path}")))
    }
}

struct Repo {
    _tmp: TempDir,
    root: PathBuf,
    scratch: TempDir,
    seq: Cell<usize>,
}

impl Repo {
    fn sh(&self, args: &[&str]) -> String {
        let mut all = vec![
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ];
        all.extend_from_slice(args);
        git(&self.root, &all, true).expect("git")
    }

    fn put(&self, path: &str, text: &str) {
        let target = self.root.join(path);
        std::fs::create_dir_all(target.parent().expect("a parent")).expect("mkdir");
        std::fs::write(target, text).expect("write");
    }

    fn commit(&self, msg: &str) -> String {
        self.sh(&["add", "-A"]);
        self.sh(&["commit", "-q", "-m", msg]);
        resolve(&self.root, "HEAD").expect("HEAD")
    }

    /// `judge`: record the results of one run, its output dropped; the exit status.
    fn judge(
        &self,
        lanes: &mut FakeDigest,
        mode: &str,
        head: &str,
        results: &[(&str, J)],
        reason: Option<&str>,
    ) -> i32 {
        let n = self.seq.get();
        self.seq.set(n + 1);
        let path = self.scratch.path.join(format!("results-{n}.jsonl"));
        let text: String = results
            .iter()
            .map(|(name, exit)| {
                dumps(
                    &J::Dict(vec![
                        ("name".into(), J::s(*name)),
                        ("exit".into(), exit.clone()),
                    ]),
                    Dump::DEFAULT,
                ) + "\n"
            })
            .collect();
        std::fs::write(&path, text).expect("results");
        let ids: Vec<String> = results.iter().map(|(n, _)| n.to_string()).collect();
        record(
            &self.root,
            lanes,
            mode,
            head,
            &path,
            &ids,
            reason,
            &now(),
            &mut |_| {},
            &mut |_| {},
        )
        .expect("a record")
    }
}

fn states(plan: &Plan) -> Vec<(String, &'static str)> {
    plan.rows.iter().map(|r| (r.id.clone(), r.state)).collect()
}

fn state(plan: &Plan, id: &str) -> Option<&'static str> {
    plan.rows.iter().find(|r| r.id == id).map(|r| r.state)
}

fn pairs(items: &[(&str, &'static str)]) -> Vec<(String, &'static str)> {
    items.iter().map(|(i, s)| (i.to_string(), *s)).collect()
}

#[test]
fn ledger_plans_reuse_a_pass_and_never_a_failure() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![
            ("A", "D", "a.txt"),
            ("B", "E", "b.txt"),
            ("C1:p", "D", "c.txt"),
            ("M", "S", "a.txt"),
        ],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        repo.put(name, "0\n");
    }
    let base = repo.commit("base");
    let ran = |plan: &Plan| {
        let mut ids = plan.to_run();
        ids.sort();
        ids
    };

    // Red when --all is refused on inputs nobody judged.
    let plan = make_plan(&root, &mut lanes, "all", &base, &base, None).expect("a plan");
    assert!(
        !plan.refused && ran(&plan) == ["A", "B", "C1:p"],
        "--all runs without a reason when the store judged none of its inputs"
    );

    // Red when the base comparison is dropped: every lane would run on every change.
    repo.put("a.txt", "1\n");
    let c1 = repo.commit("a moves");
    lanes.reads.clear();
    lanes.compared.clear();
    let got = states(&make_plan(&root, &mut lanes, "changed", &base, &c1, None).expect("a plan"));
    assert_eq!(
        got,
        pairs(&[
            ("A", "run"),
            ("B", "unchanged"),
            ("C1:p", "unchanged"),
            ("M", "deferred")
        ]),
        "a change owes the lanes whose digest it moved, and no other"
    );
    // Red when the base is read with its own declaration alone.
    let reads = &lanes.reads;
    assert!(
        reads.contains(&(base.clone(), Some(c1.clone())))
            && reads.contains(&(c1.clone(), None))
            && reads
                .iter()
                .all(|(_, d)| d.is_none() || d.as_deref() == Some(c1.as_str()))
            && reads.iter().all(|(r, d)| *r != c1 || d.is_none()),
        "the base is read with the tip's declaration, the tip with its own: {reads:?}"
    );
    // Red when the base's lane set is planned as the judged tree's: a lane the tip parts and the
    // base does not would refuse the plan.
    assert_eq!(
        lanes.compared,
        std::slice::from_ref(&base),
        "the base's lane set is read as a compared tree, the tip's as the judged one"
    );

    // Red when an S lane is planned to run, or a D lane's pass is not reused.
    assert_eq!(
        repo.judge(&mut lanes, "changed", &c1, &[("A", J::Int(0))], None),
        0,
        "a pass is recorded"
    );
    let plan = make_plan(&root, &mut lanes, "changed", &base, &c1, None).expect("a plan");
    assert_eq!(
        state(&plan, "A"),
        Some("inherited"),
        "a lane with a pass at its digest is inherited"
    );
    let line = describe(plan.rows.iter().find(|r| r.id == "A").expect("row A"));
    assert!(
        line.contains(&c1[..12]),
        "an inherited pass names the commit it was judged on: {line}"
    );

    // Red when the store is keyed by lane or by commit.
    repo.put("a.txt", "2\n");
    let c2 = repo.commit("a moves again");
    assert_eq!(
        repo.judge(&mut lanes, "changed", &c2, &[("A", J::Int(1))], None),
        1,
        "a fail at other inputs is recorded and reported"
    );
    repo.sh(&["checkout", "-q", "-b", "rebased", &base]);
    repo.put("d.txt", "unrelated\n");
    repo.commit("an unrelated base change");
    repo.put("a.txt", "1\n");
    let c1r = repo.commit("the same a on another base");
    let plan = make_plan(&root, &mut lanes, "changed", &base, &c1r, None).expect("a plan");
    assert_eq!(
        state(&plan, "A"),
        Some("inherited"),
        "a pass survives a verdict on other bytes and a rebase with equal inputs"
    );

    // Red when a failure is reused, or --only-red reads anything but the current digest.
    repo.sh(&["checkout", "-q", "main"]);
    let plan = make_plan(&root, &mut lanes, "changed", &base, &c2, None).expect("a plan");
    assert_eq!(
        state(&plan, "A"),
        Some("run"),
        "a fail at the same digest runs again"
    );
    let got = states(&make_plan(&root, &mut lanes, "only-red", &base, &c2, None).expect("a plan"));
    assert_eq!(
        got,
        pairs(&[("A", "run")]),
        "--only-red picks the lane whose latest verdict here failed, and only it"
    );
    assert_eq!(
        repo.judge(&mut lanes, "changed", &c2, &[("A", J::Null)], None),
        1,
        "an unmeasured run is recorded"
    );
    let got = states(&make_plan(&root, &mut lanes, "only-red", &base, &c2, None).expect("a plan"));
    assert_eq!(
        got,
        pairs(&[("A", "run")]),
        "an unmeasured run is no verdict: the fail still stands"
    );
    // Red when a pass at inputs that also failed is read as a repair: the fail would be hidden.
    assert_eq!(
        repo.judge(&mut lanes, "changed", &c2, &[("A", J::Int(0))], None),
        1,
        "a pass where the same inputs failed is recorded as a flake, not a repair"
    );
    let plan = make_plan(&root, &mut lanes, "only-red", &base, &c2, None).expect("a plan");
    assert!(
        states(&plan) == pairs(&[("A", "flaky")])
            && plan.to_run().is_empty()
            && plan.flaky() == ["A"],
        "a digest that passed and failed is flaky: shown, and not run again: {:?}",
        states(&plan)
    );
    let plan = make_plan(&root, &mut lanes, "changed", &base, &c2, None).expect("a plan");
    assert_eq!(
        state(&plan, "A"),
        Some("flaky"),
        "a changed plan does not inherit a flaky digest"
    );
    let row = plan.rows.iter().find(|r| r.id == "A").expect("row A");
    assert!(
        describe(row).starts_with("  flaky      A  passed and failed"),
        "a flaky row says so"
    );
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    assert_eq!(
        [
            standing(&v(&[])),
            standing(&v(&["pass"])),
            standing(&v(&["fail", "fail"])),
            standing(&v(&["fail", "pass"])),
            standing(&v(&["pass", "fail"])),
        ],
        [
            None,
            Some("pass"),
            Some("fail"),
            Some("flaky"),
            Some("flaky")
        ],
        "a key's standing is flaky when it holds both verdicts, in either order"
    );

    // Red when two writers of one digest overwrite each other, or publication replaces.
    let digest = lanes.digest(&c2, "A", None).expect("a digest");
    let count = || receipts(&root, "A", &digest).expect("receipts").len();
    let before = count();
    let rec = J::Dict(vec![
        ("schema".into(), J::Int(SCHEMA)),
        ("lane".into(), J::s("A")),
        ("lane_id".into(), J::s("A")),
        ("digest".into(), J::s(digest.clone())),
        ("verdict".into(), J::s("pass")),
        ("ended".into(), J::s("z1")),
        ("started".into(), J::s("z0")),
        ("commit".into(), J::s(c2.clone())),
    ]);
    let with = |key: &str, value: &str| {
        let mut r = rec.clone();
        r.set(key, J::s(value));
        r
    };
    write_receipt(&root, &rec).expect("a receipt");
    write_receipt(&root, &with("ended", "z2")).expect("a receipt");
    write_receipt(&root, &rec).expect("a receipt");
    assert_eq!(
        count(),
        before + 2,
        "two writers of one digest leave two receipts, and a repeat adds none"
    );
    let target = repo.scratch.path.join("taken.json");
    std::fs::write(&target, b"first\n").expect("write");
    assert!(
        !publish(&target, b"second\n").expect("publish")
            && std::fs::read(&target).expect("read") == b"first\n",
        "publication never replaces an existing name"
    );

    // Red when a receipt is trusted without its key: bytes, digest and lane.
    let here = digest_dir(&root, "A", &digest).expect("a directory");
    let forged = here.join(format!("{}.json", "0".repeat(64)));
    let mut forged_rec = with("verdict", "fail");
    forged_rec.set("ended", J::s("z9"));
    std::fs::write(&forged, encode(&forged_rec)).expect("write");
    let ended = |r: &J| r.get("ended").and_then(J::as_str).map(String::from);
    assert!(
        receipts(&root, "A", &digest)
            .expect("receipts")
            .iter()
            .all(|r| ended(r).as_deref() != Some("z9")),
        "a receipt whose bytes do not hash to its name is ignored"
    );
    let mut moved = with("digest", &"f".repeat(64));
    moved.set("ended", J::s("z8"));
    let data = encode(&moved);
    let misfiled = here.join(format!("{}.json", sha(&data)));
    std::fs::write(&misfiled, &data).expect("write");
    assert!(
        receipts(&root, "A", &digest)
            .expect("receipts")
            .iter()
            .all(|r| ended(r).as_deref() != Some("z8")),
        "a receipt filed under another digest is ignored"
    );
    std::fs::remove_file(&forged).expect("unlink");
    std::fs::remove_file(&misfiled).expect("unlink");

    // Red when a dirty or untracked checkout gets a receipt.
    repo.put("untracked.txt", "x\n");
    let b_digest = lanes.digest(&c2, "B", None).expect("a digest");
    assert!(
        repo.judge(&mut lanes, "changed", &c2, &[("B", J::Int(0))], None) == 1
            && latest_verdict(&root, "B", &b_digest)
                .expect("a verdict")
                .is_none(),
        "an untracked file in the checkout writes no receipt"
    );
    std::fs::remove_file(root.join("untracked.txt")).expect("unlink");

    // Red when --all is not refused on judged inputs, or the reason is not kept.
    let plan = make_plan(&root, &mut lanes, "all", &base, &c2, None).expect("a plan");
    let mut said: Vec<String> = Vec::new();
    print_plan(&plan, None, &mut |_| {}, &mut |line| {
        said.push(line.to_string())
    })
    .expect("printed");
    assert!(
        plan.refused && said.first().is_some_and(|l| l.starts_with(REFUSAL_HEAD)),
        "--all is refused when the store already judged these inputs: {said:?}"
    );
    let plan = make_plan(
        &root,
        &mut lanes,
        "all",
        &base,
        &c2,
        Some("a new toolchain"),
    )
    .expect("a plan");
    assert!(
        !plan.refused && ran(&plan) == ["A", "B", "C1:p"],
        "--all with a reason runs every lane but the S lane"
    );
    repo.judge(
        &mut lanes,
        "all",
        &c2,
        &[("C1:p", J::Int(0))],
        Some("a new toolchain"),
    );
    let c1p = lanes.digest(&c2, "C1:p", None).expect("a digest");
    let last = latest_verdict(&root, "C1:p", &c1p)
        .expect("a verdict")
        .expect("a receipt");
    assert!(
        last.get("reason") == Some(&J::s("a new toolchain"))
            && last.get("lane") == Some(&J::s("C1"))
            && last.get("part_or_leg") == Some(&J::s("p")),
        "every receipt of a whole run keeps its reason, and its part: {last:?}"
    );
    repo.sh(&["checkout", "-q", "-b", "fresh", &base]);
    repo.put("b.txt", "fresh\n");
    let fresh = repo.commit("b moves");

    // Red when a presubmit plan runs a moved postsubmit lane, or stops printing it.
    lanes.tiers = vec![
        ("A", "presubmit"),
        ("B", "postsubmit"),
        ("C1:p", "presubmit"),
    ];
    let tiered = |lanes: &mut FakeDigest, tier: &str| {
        make_tier_plan(&root, lanes, "changed", &base, &fresh, None, Some(tier))
    };
    let plan = tiered(&mut lanes, "presubmit").expect("a plan");
    assert!(
        states(&plan)
            == pairs(&[
                ("A", "unchanged"),
                ("B", "postsubmit"),
                ("C1:p", "unchanged"),
                ("M", "deferred")
            ])
            && plan.to_run().is_empty(),
        "a presubmit plan leaves a moved postsubmit lane to main: {:?}",
        states(&plan)
    );
    let row = plan.rows.iter().find(|r| r.id == "B").expect("row B");
    assert!(
        describe(row).starts_with("  postsubmit B  "),
        "a postsubmit row says where it is judged"
    );
    // Red when the tier filter drops a moved presubmit lane, or a plan of every tier filters.
    lanes.tiers[1].1 = "presubmit";
    let plan = tiered(&mut lanes, "presubmit").expect("a plan");
    assert_eq!(
        state(&plan, "B"),
        Some("run"),
        "a presubmit plan runs a moved presubmit lane"
    );
    lanes.tiers[1].1 = "postsubmit";
    let plan = tiered(&mut lanes, "postsubmit").expect("a plan");
    assert_eq!(
        state(&plan, "B"),
        Some("run"),
        "a postsubmit plan runs every tier"
    );
    // Red when a presubmit plan guesses a tier that is missing, or runs an opaque lane.
    for (tier, opaque) in [("", vec![]), ("presubmit", vec!["B"])] {
        lanes.tiers[1].1 = tier;
        lanes.opaque = opaque;
        match tiered(&mut lanes, "presubmit") {
            Err(Error::Ledger(said)) => assert!(said.starts_with("lane B "), "{said}"),
            other => panic!("a presubmit plan refuses lane B ({tier:?}): {other:?}"),
        }
    }
    lanes.tiers.clear();
    lanes.opaque.clear();

    // Red when the units carry a lane not asked for, or an S lane.
    let units = units_for_root(&root, &mut lanes, &fresh, &["B".to_string()]).expect("units");
    assert_eq!(
        units
            .iter()
            .map(|u| dumps(u, Dump::COMPACT))
            .collect::<Vec<_>>(),
        ["{\"name\":\"B\",\"argv\":[\"run\",\"B\"]}"],
        "the units are the lanes asked for, by their plan lines"
    );
    assert!(
        matches!(
            units_for_root(&root, &mut lanes, &fresh, &["M".to_string()]),
            Err(Error::Ledger(_))
        ),
        "an S lane has no unit here"
    );

    // Red when the round's verification is not read from the receipts.
    repo.judge(&mut lanes, "changed", &fresh, &[("B", J::Int(0))], None);
    let lines = summary_lines(&root, &mut lanes, &base, &fresh).expect("a summary");
    let b_fresh = lanes.digest(&fresh, "B", None).expect("a digest");
    assert_eq!(
        lines,
        [format!("B {b_fresh} pass author")],
        "the round's verification names lane, digest, verdict and executor class"
    );

    // Red when the adapter lets the module's error through: the plan command would die with an
    // uncaught error instead of exit 2 and the module's sentence.
    match LaneDigest::new(&root).lanes(&base, None, true) {
        Err(Error::Ledger(said)) => assert!(
            said.contains("run-ci.sh"),
            "a tree the lane module cannot read is a LedgerError: {said}"
        ),
        other => panic!("a tree the lane module cannot read is a LedgerError: {other:?}"),
    }
}

#[test]
fn ledger_a_lane_whose_legs_no_record_holds_runs() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![("A", "D", "a.txt"), ("B", "E", "b.txt")],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    repo.put("a.txt", "0\n");
    repo.put("b.txt", "0\n");
    let base = repo.commit("base");

    // Red when a lane whose legs no record holds is read as verified by its base or a pass, a
    // label with an expansion or a row of another layer is taken for a record of it.
    repo.put(
        RUNCI,
        "layer_b() {\n    _runci_leg one -- _runci_guarded_test 'B one' cargo test -p x\n    _runci_guarded_test \"B $part\" cargo test -p y\n    _b_more\n}\n_b_more() {\n    if true; then _runci_guarded_test B2 cargo test -p z; fi\n}\nrun_layer B layer_b || overall=1\n",
    );
    repo.put(&format!("{TEST_SETS}/B.txt"), "\"B2 :: z|lib|t\" = \"\"\n");
    repo.put(
        &format!("{TEST_SETS}/C1.txt"),
        "\"B one :: x|lib|t\" = \"\"\n",
    );
    let bare = repo.commit("B's legs, one of them recorded");
    let missing = unrecorded_at(&root, &bare).expect("the records");
    assert_eq!(
        missing.into_iter().collect::<Vec<_>>(),
        [("B".to_string(), vec!["B one".to_string()])],
        "a label with an expansion is left out, and another layer's row is not this one's"
    );
    let plan = make_plan(&root, &mut lanes, "changed", &base, &bare, None).expect("a plan");
    let row = plan.rows.iter().find(|r| r.id == "B").expect("B");
    assert_eq!(
        (state(&plan, "A"), row.state, row.unrecorded.clone()),
        (Some("unchanged"), "run", vec!["B one".to_string()]),
        "a lane with a leg no record holds runs, though its base admitted its inputs"
    );
    assert!(
        describe(row).contains("no test record of its leg(s) B one"),
        "the plan says which leg no record holds: {}",
        describe(row)
    );

    // Red when a pass at the lane's digest stands for a record no run wrote.
    repo.judge(&mut lanes, "changed", &bare, &[("B", J::Int(0))], None);
    let plan = make_plan(&root, &mut lanes, "changed", &base, &bare, None).expect("a plan");
    assert_eq!(
        state(&plan, "B"),
        Some("run"),
        "a pass is not a record of the legs"
    );

    // Red when a lane whose every label a record or a pending file holds is still run for it.
    repo.put(
        &format!("{TEST_SETS}/pending/B.0123456789ab.txt"),
        "\"B one :: x|lib|t\" = \"\"\n",
    );
    let filed = repo.commit("B's other leg pended");
    assert!(
        unrecorded_at(&root, &filed)
            .expect("the records")
            .is_empty(),
        "a pending file holds a label as the record does"
    );
    let plan = make_plan(&root, &mut lanes, "changed", &base, &filed, None).expect("a plan");
    assert_eq!(
        state(&plan, "B"),
        Some("unchanged"),
        "a lane whose legs are all recorded is planned by its digest"
    );
}

#[test]
fn ledger_store_names_and_clock() {
    assert_eq!(safe("C1/a b:é"), "C1_a_b__");
    let a = recorded_ns();
    assert!(recorded_ns() > a, "recorded_ns is strictly increasing");
    let stamp = now();
    assert!(
        Re::new(
            r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z",
            wz_corpus::pyre::NONE
        )
        .fullmatch(&stamp)
        .is_some(),
        "{stamp}"
    );
    assert_eq!(int_or_zero(Some(&J::s(" 12 "))), Ok(12));
    assert_eq!(int_or_zero(None), Ok(0));
    assert!(int_or_zero(Some(&J::s("x"))).is_err());
}

#[test]
fn ledger_run_verdict_is_the_lanes_own_status() {
    let row = |pairs: &[(&str, J)]| {
        J::Dict(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
    };
    let cases = [
        (row(&[("exit", J::Int(0)), ("state", J::s("pass"))]), "pass"),
        (row(&[("exit", J::Int(3)), ("state", J::s("fail"))]), "fail"),
        (row(&[("exit", J::Int(1))]), "fail"),
        (
            row(&[("exit", J::Null), ("state", J::s("not-measured"))]),
            "unmeasured",
        ),
        (
            row(&[("exit", J::Null), ("state", J::s("skipped"))]),
            "unmeasured",
        ),
        (
            row(&[
                ("exit", J::Int(124)),
                ("state", J::s("fail")),
                ("stopped", J::s("idle")),
            ]),
            "unmeasured",
        ),
        (
            row(&[
                ("exit", J::Int(0)),
                ("state", J::s("pass")),
                ("pressure", J::strs(["oom_kill on m1"])),
            ]),
            "pass",
        ),
        (row(&[("exit", J::Bool(true))]), "unmeasured"),
    ];
    for (r, want) in &cases {
        assert_eq!(run_verdict(r).0, *want, "{r:?}");
    }
    let (_, exit, why) = run_verdict(&row(&[("exit", J::Int(124)), ("stopped", J::s("quiet"))]));
    assert_eq!(exit, None);
    assert_eq!(
        why.as_deref(),
        Some("bx ended the run (quiet), not the lane")
    );
}

#[test]
fn ledger_a_quarantined_lane_runs_and_blocks_nothing() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![("A", "D", "a.txt"), ("C1:p", "D", "c.txt")],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    repo.put("a.txt", "0\n");
    repo.put("c.txt", "0\n");
    let base = repo.commit("base");
    repo.put("c.txt", "held\n");
    repo.put(
        QUARANTINE,
        r#"{"about": "selftest", "entries": [{"lane": "C1", "scope": "lane", "why": "the selftest's flake", "flake": "-", "debt": "debt-1", "declared": "2026-12-01", "expires": "2026-12-31"}]}"#,
    );
    let held = repo.commit("c moves under a quarantine");
    let (on, after) = ("2026-12-05", "2027-01-01");
    let plan_on = |lanes: &mut FakeDigest, mode: &str, today: &str| {
        make_plan_on(
            &root,
            lanes,
            mode,
            &base,
            &held,
            None,
            None,
            Some(today),
            &mut |_| {},
        )
        .expect("a plan")
    };
    let row_of = |plan: &Plan| {
        plan.rows
            .iter()
            .find(|r| r.id == "C1:p")
            .cloned()
            .expect("C1:p")
    };

    // Red when a quarantined lane stops running, or its plan line drops the entry that holds it.
    let plan = plan_on(&mut lanes, "changed", on);
    let row = row_of(&plan);
    assert!(
        row.state == "run"
            && plan.to_run().contains(&"C1:p".to_string())
            && describe(&row).contains(
                "quarantined by the entry of C1 at every digest (debt debt-1), expires 2026-12-31"
            ),
        "a quarantined lane its change moved still runs, and says what holds it: {}",
        describe(&row)
    );
    let path = repo.scratch.path.join("held.jsonl");
    std::fs::write(&path, "{\"name\": \"C1:p\", \"exit\": 1}\n").expect("results");
    let ids = vec!["C1:p".to_string()];
    let mut said: Vec<String> = Vec::new();
    let rc = record_on(
        &root,
        &mut lanes,
        "changed",
        &held,
        &path,
        &ids,
        None,
        &now(),
        Some(on),
        None,
        &mut |l| said.push(l.to_string()),
        &mut |_| {},
    )
    .expect("a record");
    // Red when a quarantined lane's failure blocks the landing, or is not printed with its entry.
    assert!(
        rc == 0
            && said
                .iter()
                .any(|l| l.starts_with("  quarantined C1:p  quarantined by the entry of C1")),
        "a quarantined lane's failure is recorded and blocks nothing: {rc} {said:?}"
    );
    let plan = plan_on(&mut lanes, "changed", on);
    let row = row_of(&plan);
    assert!(
        row.state == "quarantined"
            && plan.to_run().is_empty()
            && plan.flaky().is_empty()
            && describe(&row).starts_with("  quarantined C1:p  failed at digest"),
        "a quarantined lane that failed at these inputs is shown and not run again: {}",
        describe(&row)
    );
    assert_eq!(
        state(&plan_on(&mut lanes, "only-red", on), "C1:p"),
        Some("run"),
        "--only-red runs a quarantined red"
    );
    // Red when an entry holds a lane past its expiry.
    let row = row_of(&plan_on(&mut lanes, "changed", after));
    assert!(
        row.state == "run" && row.quarantine.is_none(),
        "an entry past its expiry holds nothing"
    );
    let rc = record_on(
        &root,
        &mut lanes,
        "changed",
        &held,
        &path,
        &ids,
        None,
        &now(),
        Some(after),
        None,
        &mut |_| {},
        &mut |_| {},
    )
    .expect("a record");
    assert_eq!(rc, 1, "past its expiry the lane's failure blocks again");
    // Red when the day test is not the calendar's: a lapse is the day after the expiry.
    let entries = vec![J::from_serde(
        &serde_json::from_str(
            r#"{"lane": "C1", "scope": "digest", "digest": "d1", "expires": "2026-02-28"}"#,
        )
        .expect("json"),
    )];
    assert!(active(&entries, "C1:p", "d1", "2026-02-28").is_some());
    assert!(active(&entries, "C1:p", "d1", "2026-03-01").is_none());
    assert!(
        active(&entries, "C1:p", "d2", "2026-02-01").is_none(),
        "another digest"
    );
    assert_eq!(
        iso_date(Some(&J::s("2026-02-29"))),
        None,
        "not a day of 2026"
    );
}

#[test]
fn ledger_a_receipt_keeps_the_host_and_retries_bx_said() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![("A", "D", "a.txt"), ("B", "D", "b.txt")],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    repo.put("a.txt", "0\n");
    repo.put("b.txt", "0\n");
    let head = repo.commit("base");
    let path = repo.scratch.path.join("results.jsonl");
    std::fs::write(
        &path,
        concat!(
            "{\"name\": \"A\", \"exit\": 0, \"host\": \"m1\", \"retried\": 2}\n",
            "{\"name\": \"B\", \"exit\": 0, \"host\": 7, \"retried\": true}\n",
        ),
    )
    .expect("results");
    let ids = vec!["A".to_string(), "B".to_string()];
    let rc = record(
        &root,
        &mut lanes,
        "changed",
        &head,
        &path,
        &ids,
        None,
        &now(),
        &mut |_| {},
        &mut |_| {},
    )
    .expect("a record");
    assert_eq!(rc, 0);
    let fields = |lanes: &mut FakeDigest, id: &str| {
        let digest = lanes.digest(&head, id, None).expect("a digest");
        let recs = receipts(&root, id, &digest).expect("receipts");
        let rec = recs.last().cloned().expect("a receipt");
        (rec.get("host").cloned(), rec.get("retried").cloned())
    };
    // Red when the receipt drops the machine or the retries bx said, as gate_ledger.py keeps them.
    assert_eq!(
        fields(&mut lanes, "A"),
        (Some(J::s("m1")), Some(J::Int(2))),
        "the host and the retries bx said are kept"
    );
    // Red when a value of the wrong type is kept: a host is a name, retries a count.
    assert_eq!(
        fields(&mut lanes, "B"),
        (Some(J::Null), Some(J::Null)),
        "a host that is no name and retries that are no count are kept as null"
    );
}

#[test]
fn ledger_a_receipt_names_the_log_the_run_kept() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![("A", "D", "a.txt")],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    repo.put("a.txt", "0\n");
    let head = repo.commit("base");
    // Red when a log that is not there is kept, or a kept log is not the file's bytes by its hash.
    assert_eq!(
        keep_log(&root, &repo.scratch.path.join("none.log")).expect("keep"),
        None,
        "no file, no log"
    );
    let log_path = repo.scratch.path.join("run.log");
    std::fs::write(&log_path, "the lane's output\n").expect("log");
    let kept = keep_log(&root, &log_path)
        .expect("keep")
        .expect("a kept log");
    let digest = sha(b"the lane's output\n");
    let reference = format!("{LOGS_DIR}/{digest}.log");
    assert_eq!(kept.get("sha256"), Some(&J::s(digest.clone())));
    assert_eq!(kept.get("ref"), Some(&J::s(reference.clone())));
    assert_eq!(
        std::fs::read(store_root(&root).expect("store").join(&reference)).expect("kept bytes"),
        b"the lane's output\n"
    );
    let path = repo.scratch.path.join("results.jsonl");
    std::fs::write(&path, "{\"name\": \"A\", \"exit\": 0}\n").expect("results");
    let rc = record_on(
        &root,
        &mut lanes,
        "changed",
        &head,
        &path,
        &["A".to_string()],
        None,
        &now(),
        None,
        Some(&kept),
        &mut |_| {},
        &mut |_| {},
    )
    .expect("a record");
    assert_eq!(rc, 0);
    let lane_digest = lanes.digest(&head, "A", None).expect("a digest");
    let rec = receipts(&root, "A", &lane_digest)
        .expect("receipts")
        .last()
        .cloned()
        .expect("a receipt");
    // Red when the receipt drops the log the run kept, as gate_ledger.record names it.
    assert_eq!(
        (rec.get("log_sha256").cloned(), rec.get("log_ref").cloned()),
        (Some(J::s(digest)), Some(J::s(reference))),
        "the receipt names the kept log"
    );
}

#[test]
fn ledger_only_red_follows_what_this_line_judged_at_other_inputs() {
    let tmp = TempDir::new("wz-plan-ledger-").expect("a temporary directory");
    let root = tmp.path.clone();
    let repo = Repo {
        _tmp: tmp,
        root: root.clone(),
        scratch: TempDir::new("wz-plan-scratch-").expect("scratch"),
        seq: Cell::new(0),
    };
    let mut lanes = FakeDigest {
        root: root.clone(),
        spec: vec![
            ("R", "D", "r.txt"),
            ("N", "D", "n.txt"),
            ("S", "D", "s.txt"),
            ("P", "D", "p.txt"),
        ],
        reads: vec![],
        tiers: vec![],
        opaque: vec![],
        compared: vec![],
    };
    git(&root, &["init", "-q", "-b", "main"], true).expect("init");
    for name in ["r.txt", "n.txt", "s.txt", "p.txt"] {
        repo.put(name, "0\n");
    }
    let base = repo.commit("base");
    repo.put("r.txt", "1\n");
    repo.commit("r");
    repo.put("p.txt", "1\n");
    let judged = repo.commit("p");
    repo.judge(
        &mut lanes,
        "changed",
        &judged,
        &[("R", J::Int(1)), ("P", J::Int(0))],
        None,
    );
    repo.sh(&["checkout", "-q", "-b", "side", &base]);
    repo.put("s.txt", "1\n");
    let side = repo.commit("s");
    repo.judge(&mut lanes, "changed", &side, &[("S", J::Int(1))], None);
    repo.sh(&["checkout", "-q", "main"]);
    repo.sh(&["merge", "-q", "--no-ff", "--no-edit", "side"]);
    repo.put("r.txt", "2\n");
    repo.commit("r repaired");
    repo.put("p.txt", "2\n");
    let repaired = repo.commit("p moved");
    let plan = make_plan(&root, &mut lanes, "only-red", &base, &repaired, None).expect("a plan");
    // Red when --only-red reads the current digest alone: the repair moved R's digest, R would
    // drop out, and the plan would say every red lane passes with R never judged again. Red too
    // when a lane the line passed and a later commit moved is left out, when a lane never judged
    // on the line is called red, or when a merged side's fail is not on the line.
    assert_eq!(
        states(&plan),
        pairs(&[("P", "run"), ("R", "run"), ("S", "run")]),
        "--only-red runs the failed lanes and the lanes this line judged whose digest moved"
    );
    let said = describe(plan.rows.iter().find(|r| r.id == "R").expect("R"));
    // Red when the row does not say what the line last said of the lane.
    assert!(
        said.contains(&format!("judged it fail on {}", &judged[..12])),
        "{said}"
    );
    repo.judge(
        &mut lanes,
        "changed",
        &repaired,
        &[("R", J::Int(0)), ("P", J::Int(0))],
        None,
    );
    let plan = make_plan(&root, &mut lanes, "only-red", &base, &repaired, None).expect("a plan");
    assert_eq!(
        states(&plan),
        pairs(&[("S", "run")]),
        "a pass at the new digest clears it; a fail at unmoved inputs stands"
    );
    repo.sh(&["checkout", "-q", "-b", "other", &base]);
    repo.put("n.txt", "1\n");
    let other = repo.commit("n");
    repo.judge(&mut lanes, "changed", &other, &[("N", J::Int(1))], None);
    repo.sh(&["checkout", "-q", "main"]);
    let plan = make_plan(&root, &mut lanes, "only-red", &base, &repaired, None).expect("a plan");
    // Red when a fail on a branch the head does not contain is read as this line's.
    assert_eq!(
        state(&plan, "N"),
        None,
        "a fail on another line is not this line's"
    );
}
