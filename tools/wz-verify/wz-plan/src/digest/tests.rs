// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! The selftest of `lane_digest.py`, over the same fixture history: each step is one commit and
//! each assertion names what, if broken, turns it red.

use super::*;
use crate::calls::Call;
use crate::lane_graph::fixture::{FEATURE_FILES, FILES, LINKS};
use crate::pyrefs::tests::READER;
use std::cell::RefCell;
use wz_corpus::scratch::Fixture;

const RUNCI_FIXTURE: &str = r##"#!/usr/bin/env bash
# a dispatch table of four lanes over lane_graph's fixture workspace
overall=0
run_layer() {
    "$2" || return 1
    python3 scripts/lib/reader.py --read --lane "$1"
}
_fixture_helper() {
    echo helper
}
layer_c_app() {
    _fixture_helper
    (cd crates && cargo test -p app) || return 1
}
layer_g_gate() {
    python3 scripts/lib/gate.py || return 1
    cat <<'EOF'
}
{ a brace a heredoc holds
EOF
    echo "}" '{' "${FIXTURE_UNSET:-}}"
}
layer_o_opaque() {
    local pkg="$1"
    (cd crates && cargo test -p "$pkg") || return 1
}
layer_w_workspace() {
    (cd crates && cargo test --workspace) || return 1
}
layer_b_build() {
    python3 scripts/lib/build.py || return 1
}
layer_p_computed() {
    python3 scripts/lib/computed.py || return 1
}
layer_r_graph() {
    python3 scripts/lib/graph.py || return 1
}
layer_a_audit() {
    python3 scripts/lib/reader.py --audit || return 1
}
run_layer C layer_c_app || overall=1
run_layer G layer_g_gate || overall=1
run_layer O layer_o_opaque || overall=1
run_layer W layer_w_workspace || overall=1
run_layer B layer_b_build || overall=1
run_layer P layer_p_computed || overall=1
run_layer R layer_r_graph || overall=1
run_layer A layer_a_audit || overall=1
exit "$overall"
"##;

const DECL_FIXTURE: &str = r#"schema = "wz-lanes/7"

[[lane]]
id = "C"
fn = "layer_c_app"
class = "D"

[[lane]]
id = "G"
fn = "layer_g_gate"
class = "D"
decl = ["docs/notes/**"]

[[lane]]
id = "O"
fn = "layer_o_opaque"
class = "D"

[[lane]]
id = "W"
fn = "layer_w_workspace"
class = "E"
reason = "the fixture's machine"

[[lane]]
id = "B"
fn = "layer_b_build"
class = "D"

[[lane]]
id = "P"
fn = "layer_p_computed"
class = "D"

[[lane]]
id = "R"
fn = "layer_r_graph"
class = "D"

[[lane]]
id = "A"
fn = "layer_a_audit"
class = "D"
"#;

const CI_FIXTURE: &str = "on: push
jobs:
  all:
    runs-on: ubuntu-22.04
    steps:
      - run: bash scripts/run-ci.sh --layer C
      - run: bash scripts/run-ci.sh --layer G
      - run: bash scripts/run-ci.sh --layer O
      - run: bash scripts/run-ci.sh --layer W
      - run: bash scripts/run-ci.sh --layer B
      - run: bash scripts/run-ci.sh --layer P
      - run: bash scripts/run-ci.sh --layer R
      - run: bash scripts/run-ci.sh --layer A
";

const WORKFLOW: &str = runci_plan::HOSTED_WORKFLOWS[0];

/// `FIXTURE`: lane_graph's workspace with the dispatch script, the declaration and the scripts.
fn fixture() -> Vec<(String, String)> {
    let mut files: Vec<(String, String)> = FILES
        .iter()
        .map(|(p, t)| (p.to_string(), t.to_string()))
        .collect();
    let more: [(&str, &str); 14] = [
        (RUNCI, RUNCI_FIXTURE),
        (lane_decl::DECL_PATH, DECL_FIXTURE),
        (WORKFLOW, CI_FIXTURE),
        ("scripts/lib/gate.py", "import helper\n\nTABLE = \"deploy/table.json\"\nprint(open(TABLE).read())\n"),
        // A module imported for a name, with a build no importer reaches: its own computed cargo
        // call runs only when `build` is called.
        (
            "scripts/lib/helper.py",
            "import subprocess\nimport sys\n\nX = 1\n\n\ndef build() -> None:\n    subprocess.run([\"cargo\", \"build\", \"-p\", sys.argv[1]], check=True)\n",
        ),
        ("scripts/lib/build.py", "import subprocess\n\nsubprocess.run([\"cargo\", \"build\", \"-p\", \"core\"], check=True)\n"),
        ("scripts/lib/computed.py", "import subprocess\nimport sys\n\nsubprocess.run([\"cargo\", \"build\", \"-p\", sys.argv[1]], check=True)\n"),
        (
            "scripts/lib/graph.py",
            "import subprocess\n\nsubprocess.run([\"cargo\", \"metadata\", \"--no-deps\", \"--format-version\", \"1\"], check=True)\n",
        ),
        ("scripts/lib/reader.py", READER),
        ("crates/core/src/inner.rs", "pub fn i() {}\n"),
        ("deploy/table.json", "{}\n"),
        ("docs/notes/a.md", "a\n"),
        ("docs/other.md", "other\n"),
        ("", ""),
    ];
    for (path, text) in more.into_iter().filter(|(p, _)| !p.is_empty()) {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(slot) => slot.1 = text.to_string(),
            None => files.push((path.to_string(), text.to_string())),
        }
    }
    files
}

fn lookup(files: &[(String, String)], path: &str) -> String {
    files
        .iter()
        .find(|(p, _)| p == path)
        .map(|(_, t)| t.clone())
        .expect("a fixture file")
}

fn empty_tables() -> Tables {
    Tables {
        commands: Some(Table::new()),
        packages: Some(Table::new()),
        parted: Some(Parted::new()),
        tools: Some(Table::new()),
        modules: Some(Table::new()),
    }
}

struct History {
    fx: Fixture,
    revs: Vec<String>,
}

impl History {
    /// `step`: one commit; the pair (before, after).
    fn step(
        &mut self,
        files: &[(&str, Option<&str>)],
        links: &[(&str, Option<&str>)],
    ) -> (String, String) {
        let before = self.revs.last().cloned().expect("a first commit");
        self.revs.push(self.fx.commit(files, links));
        (before, self.revs.last().cloned().expect("the commit"))
    }
}

fn files_of(rec: &J) -> Vec<String> {
    match rec.get("inputs").and_then(|i| i.get("files")) {
        Some(J::List(items)) => items
            .iter()
            .map(|f| py::py_str(if let J::List(v) = f { v.first() } else { None }))
            .collect(),
        _ => vec![],
    }
}

fn runci_of(rec: &J) -> J {
    rec.get("spec")
        .and_then(|s| s.get("runci"))
        .cloned()
        .unwrap_or(J::Null)
}

fn ids(units: &[J]) -> Vec<String> {
    units
        .iter()
        .map(|u| u.get("id").and_then(J::as_str).unwrap_or("").to_string())
        .collect()
}

#[test]
fn digest_moves_with_what_each_lane_reads_and_nothing_else() {
    let machine = RefCell::new(
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>(),
    );
    let set = |key: &str, value: &str| {
        machine
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
    };
    let reading = |_: Option<&str>| machine.borrow().clone();
    let reader: EnvReader = &reading;
    let tables = empty_tables();
    let fixture = fixture();
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = fixture
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut h = History {
        fx,
        revs: vec![first.clone()],
    };
    let d = |dg: &mut Digester, rev: &str, lane: &str| {
        dg.digest(rev, lane, Some(reader), None).expect("a digest")
    };
    let moved = |dg: &mut Digester, pair: &(String, String), lane: &str| {
        d(dg, &pair.0, lane) != d(dg, &pair.1, lane)
    };

    let got = dg.lanes(&first, &tables, None, true).expect("the lane set");
    let shape: Vec<(String, String, String)> = got
        .iter()
        .map(|u| {
            let s = |k: &str| u.get(k).and_then(J::as_str).unwrap_or("").to_string();
            (
                s("id"),
                s("class"),
                u.get("unit")
                    .and_then(|x| x.get("name"))
                    .and_then(J::as_str)
                    .unwrap_or("")
                    .to_string(),
            )
        })
        .collect();
    let want: Vec<(String, String, String)> = [
        ("C", "D"),
        ("G", "D"),
        ("O", "D"),
        ("W", "E"),
        ("B", "D"),
        ("P", "D"),
        ("R", "D"),
        ("A", "D"),
    ]
    .iter()
    .map(|(i, c)| (i.to_string(), c.to_string(), i.to_string()))
    .collect();
    assert_eq!(
        shape, want,
        "G(t) is the dispatch table's lanes, each unit named by its id"
    );
    // Red if a python argv list, of constants or not, or one that reads the graph, is called
    // opaque, or a shell call whose package is computed is not, or if the computed build of a
    // module G's script imports and never calls makes G opaque.
    let opaque: Vec<String> = got
        .iter()
        .filter(|u| u.get("opaque") == Some(&J::Bool(true)))
        .map(|u| ids(std::slice::from_ref(u)).remove(0))
        .collect();
    assert_eq!(
        opaque,
        ["O"],
        "only the lane whose shell call's packages are computed is opaque"
    );
    let ctx = dg.context(&first, None).expect("the context");
    let computed_p = dg.analyse(&ctx, "P", None).expect("an analysis");
    let built: BTreeMap<String, BTreeSet<String>> = computed_p
        .why
        .builds
        .iter()
        .map(|(root, keys)| (root.clone(), keys.iter().cloned().collect()))
        .collect();
    let every: BTreeMap<String, BTreeSet<String>> = ctx
        .base
        .spaces
        .iter()
        .map(|(root, ws)| (root.clone(), ws.members.iter().cloned().collect()))
        .collect();
    // Red if an argv list whose package is computed builds less than every package of every
    // workspace and every submodule: a change of a package it may build would keep its verdict.
    assert!(
        built == every
            && ctx
                .base
                .gitlinks
                .keys()
                .all(|link| computed_p.links.contains_key(link)),
        "an argv list whose package is computed builds every package and submodule of the tree: \
         {:?}",
        computed_p.why
    );
    // Red if `resolve_call` stops normalising the crates/-relative manifest it tries.
    let call = Call {
        sub: "test".into(),
        packages: vec![],
        manifest: Some("../tool/Cargo.toml".into()),
        whole: false,
        cwd: None,
        unresolved: String::new(),
        features: None,
        default: true,
        targets: None,
        outside: false,
        dev: true,
    };
    let (pairs, _links, why) = resolve_call(&ctx.base, &call).expect("a resolution");
    let names: Vec<String> = pairs
        .iter()
        .map(|(r, k)| ctx.base.spaces[r].packages[k].name.clone())
        .collect();
    assert_eq!(
        (why.as_str(), names),
        ("", vec!["tool".to_string()]),
        "a manifest given relative to crates/ is found above it"
    );
    let mut rooted = vec![
        (RUNCI.to_string(), RUNCI_FIXTURE.to_string()),
        (
            ".github/workflows/ci.yml".to_string(),
            "on: push\n".to_string(),
        ),
        (lane_decl::DECL_PATH.to_string(), DECL_FIXTURE.to_string()),
        (
            "Cargo.toml".to_string(),
            "[workspace]\nmembers = [\"crates/app\", \"crates/core\"]\n".to_string(),
        ),
        (
            "Cargo.lock".to_string(),
            concat!(
                "version = 3\n\n[[package]]\nname = \"app\"\nversion = \"0.1.0\"\n\n",
                "[[package]]\nname = \"core\"\nversion = \"0.1.0\"\n",
            )
            .to_string(),
        ),
    ];
    for name in ["app", "core"] {
        rooted.push((
            format!("crates/{name}/Cargo.toml"),
            format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n"),
        ));
        rooted.push((format!("crates/{name}/src/lib.rs"), "\n".to_string()));
    }
    let at_root = dg
        .base_of(Corpus::in_memory(rooted), "a workspace at the root")
        .expect("a base");
    // Red if a call in crates/, which holds no manifest under a workspace at the root, names no
    // package (a lane that clippies its members there is opaque), if one below a package is not
    // that package's, or if a directory outside the tree is the root workspace's.
    for (place, names, said) in [
        ("crates", vec!["app", "core"], ""),
        (".", vec!["app", "core"], ""),
        ("crates/app", vec!["app"], ""),
        ("crates/app/src", vec!["app"], ""),
        (
            "/tmp/x",
            vec![],
            "cargo clippy in /tmp/x, which is in no workspace with a lock",
        ),
        (
            "../x",
            vec![],
            "cargo clippy in ../x, which is in no workspace with a lock",
        ),
    ] {
        let there = Call {
            sub: "clippy".into(),
            manifest: None,
            cwd: Some(place.into()),
            ..call.clone()
        };
        let (pairs, _links, why) = resolve_call(&at_root, &there).expect("a resolution");
        let mut built: Vec<&str> = pairs
            .iter()
            .map(|(r, k)| at_root.spaces[r].packages[k].name.as_str())
            .collect();
        built.sort();
        assert_eq!((built, why.as_str()), (names, said), "{place}");
    }
    // Red if a `cargo install` of a registry's crate is read as a build of the tree, or one with
    // `--path` is not read as a build of the package there.
    let installs: Vec<(Vec<String>, String)> = crate::calls::cargo_calls(concat!(
        "cargo install cargo-mutants --version \"$v\" --locked --root \"$tmp/root\"\n",
        "cargo \"+$T\" install \"zenohd@$V\" --locked --root \"$B/x\" --bin zenohd\n",
        "cargo install --locked --path tool\n",
    ))
    .iter()
    .map(|call| {
        let (pairs, _, why) = resolve_call(&ctx.base, call).expect("a resolution");
        let names = pairs
            .iter()
            .map(|(r, k)| ctx.base.spaces[r].packages[k].name.clone())
            .collect();
        (names, why)
    })
    .collect();
    assert_eq!(
        installs,
        vec![
            (vec![], String::new()),
            (vec![], String::new()),
            (vec!["tool".to_string()], String::new()),
        ],
        "cargo install builds nothing of the tree but the package --path names"
    );
    let rec = dg
        .record(&first, "C", Some(reader), None)
        .expect("a record");
    assert_eq!(
        digest_of(&rec),
        d(&mut dg, &first, "C"),
        "a record recomputes its own digest"
    );
    assert!(
        Re::new("[0-9a-f]{64}", pyre::NONE)
            .fullmatch(&d(&mut dg, &first, "C"))
            .is_some(),
        "the digest is 64 hex digits"
    );
    // Red if the D lane's key carries the machine.
    let env_machine = |r: &J| {
        r.get("env")
            .and_then(|e| e.get("machine"))
            .cloned()
            .unwrap_or(J::Null)
    };
    assert!(
        env_machine(&rec).get("machine").is_none(),
        "a D lane's key holds no machine identity"
    );
    let w = dg
        .record(&first, "W", Some(reader), None)
        .expect("a record");
    assert!(
        env_machine(&w).get("machine").is_none(),
        "nor does an E lane's: the planning machine is not the one that runs it"
    );
    let defs: Vec<String> = match runci_of(&rec).get("defs") {
        Some(J::List(items)) => items
            .iter()
            .map(|p| py::py_str(if let J::List(v) = p { v.first() } else { None }))
            .collect(),
        _ => vec![],
    };
    assert!(
        defs.contains(&"_fixture_helper".to_string()),
        "the helper function the lane calls is in its spec"
    );

    let outside = h.step(
        &[
            ("README.md", Some("changed\n")),
            ("docs/other.md", Some("changed\n")),
        ],
        &[],
    );
    // Red if `inputs` hashes the whole tree for a lane that is not opaque.
    for lane in ["C", "G", "W", "B", "R"] {
        assert!(
            !moved(&mut dg, &outside, lane),
            "a file outside every input set moves no transparent lane ({lane})"
        );
    }
    // Red if an opaque lane's inputs stop being the whole tree.
    assert!(
        moved(&mut dg, &outside, "O"),
        "an opaque lane moves on any change"
    );
    let dep = h.step(&[("crates/core/src/lib.rs", Some("pub fn f() { }\n"))], &[]);
    assert!(
        moved(&mut dg, &dep, "C"),
        "a dependency crate's file moves the lane"
    );
    let devdep = h.step(
        &[("crates/support/src/lib.rs", Some("pub fn h() { }\n"))],
        &[],
    );
    assert!(
        moved(&mut dg, &devdep, "C"),
        "the lane's own dev dependency moves it"
    );
    let dev_of_dep = h.step(&[("crates/leaf/src/lib.rs", Some("pub fn g() { }\n"))], &[]);
    // Red if the closure follows a dependency's dev edges.
    assert!(
        !moved(&mut dg, &dev_of_dep, "C"),
        "a dependency's dev dependency does not move it"
    );
    assert!(
        moved(&mut dg, &dev_of_dep, "W"),
        "a lane over the whole workspace (after a cd) is moved by it"
    );
    let two = "2".repeat(40);
    let pin = h.step(&[], &[("vendor/sub", Some(two.as_str()))]);
    // Red if the closure's gitlinks leave M(L, t).
    assert!(
        moved(&mut dg, &pin, "C"),
        "a submodule pointer the closure builds moves the lane"
    );
    assert!(
        !moved(&mut dg, &pin, "G"),
        "a submodule pointer moves no lane that does not build it"
    );
    let tool = h.step(
        &[(
            "rust-toolchain.toml",
            Some("[toolchain]\nchannel = \"1.0.1\"\n"),
        )],
        &[],
    );
    // Red if the toolchain pin leaves both the workspace files and env.
    assert!(
        moved(&mut dg, &tool, "C"),
        "the toolchain pin moves a cargo lane"
    );
    let lock = lookup(&fixture, "crates/Cargo.lock");
    let other_lock = lock.replace("checksum = \"aa\"", "checksum = \"a2\"");
    let other = h.step(&[("crates/Cargo.lock", Some(other_lock.as_str()))], &[]);
    // Red if the lock is hashed whole instead of projected onto the closure.
    assert!(
        !moved(&mut dg, &other, "C"),
        "a lock entry outside the closure does not move the lane"
    );
    let reg_lock = other_lock.replace("checksum = \"bb\"", "checksum = \"b2\"");
    let reg = h.step(&[("crates/Cargo.lock", Some(reg_lock.as_str()))], &[]);
    assert!(
        moved(&mut dg, &reg, "C"),
        "a lock entry inside the closure moves it"
    );
    let data = h.step(&[("deploy/table.json", Some("{\"x\": 1}\n"))], &[]);
    // Red if `names_in` stops reading paths named in an executed script.
    assert!(
        moved(&mut dg, &data, "G") && !moved(&mut dg, &data, "C"),
        "a data file a lane's script names moves that lane"
    );
    let globbed = h.step(&[("docs/notes/a.md", Some("b\n"))], &[]);
    // Red if the `decl` globs leave the inputs.
    assert!(
        moved(&mut dg, &globbed, "G") && !moved(&mut dg, &globbed, "C"),
        "a file a lane declares moves it"
    );
    let helper_read = format!("{}print(X)\n", lookup(&fixture, "scripts/lib/helper.py"));
    let imported = h.step(
        &[("scripts/lib/helper.py", Some(helper_read.as_str()))],
        &[],
    );
    // Red if python imports leave the script closure.
    assert!(
        moved(&mut dg, &imported, "G") && !moved(&mut dg, &imported, "C"),
        "a module a lane's script imports moves it"
    );
    let inner = h.step(
        &[("crates/core/src/inner.rs", Some("pub fn i() { }\n"))],
        &[],
    );
    // Red if a python argv list of constants is not read as the cargo call it spells.
    assert!(
        moved(&mut dg, &inner, "B") && moved(&mut dg, &inner, "C"),
        "a package a script's constant argv builds moves its lane"
    );
    // Red if a graph read hashes the packages' sources instead of their manifests.
    assert!(
        !moved(&mut dg, &inner, "R"),
        "a source that decides no target does not move a lane that reads the graph"
    );
    let tool_manifest = lookup(&fixture, "tool/Cargo.toml") + "\n[features]\nx = []\n";
    let manifest = h.step(&[("tool/Cargo.toml", Some(tool_manifest.as_str()))], &[]);
    // Red if `lane_graph::manifest_inputs` leaves out a workspace the call may ask.
    assert!(
        moved(&mut dg, &manifest, "R"),
        "any workspace's manifest moves a lane that reads the graph"
    );
    assert!(
        !moved(&mut dg, &manifest, "C") && !moved(&mut dg, &manifest, "B"),
        "and no lane that builds in another workspace"
    );
    let targeted = h.step(&[("crates/app/src/main.rs", Some("fn main() { }\n"))], &[]);
    // Red if a lane that reads the graph lists a path cargo discovers a target by with its blob:
    // a line of any test would move every lane that asks cargo about the graph.
    assert!(
        moved(&mut dg, &targeted, "C") && !moved(&mut dg, &targeted, "R"),
        "a target's source moves the lane that builds it and not one that reads the graph"
    );
    let found_target = h.step(
        &[("crates/core/tests/added.rs", Some("#[test]\nfn t() {}\n"))],
        &[],
    );
    // Red if a path the graph reads for being there leaves the inputs: a target added would move
    // no lane that asks cargo about the graph.
    assert!(
        moved(&mut dg, &found_target, "R"),
        "a target added moves a lane that reads the graph"
    );
    let body_text = RUNCI_FIXTURE.replace("cargo test -p app)", "cargo test -p app --quiet)");
    let body = h.step(&[(RUNCI, Some(body_text.as_str()))], &[]);
    // Red if the spec holds run-ci.sh whole instead of the lane's own text.
    assert!(
        moved(&mut dg, &body, "C") && !moved(&mut dg, &body, "G"),
        "a lane's own function moves it and no other lane"
    );
    let runci_text = body_text.replace("echo helper", "echo helper2");
    let helper = h.step(&[(RUNCI, Some(runci_text.as_str()))], &[]);
    assert!(
        moved(&mut dg, &helper, "C") && !moved(&mut dg, &helper, "G"),
        "a function the lane calls moves it"
    );
    let every = ["C", "G", "O", "W", "B", "P", "R", "A"];
    let movers = |dg: &mut Digester, pair: &(String, String)| -> Vec<String> {
        let mut out: Vec<String> = every
            .iter()
            .filter(|l| moved(dg, pair, l))
            .map(|l| l.to_string())
            .collect();
        out.sort();
        out
    };
    // O is opaque and A reads the whole file (below): an edit of run-ci.sh moves both.
    let shared_text = runci_text
        .replace(
            "_fixture_helper() {",
            "_fixture_shared() {\n    echo shared\n}\n_fixture_helper() {",
        )
        .replace(
            "    _fixture_helper\n",
            "    _fixture_helper\n    _fixture_shared\n",
        )
        .replace(
            "layer_b_build() {\n",
            "layer_b_build() {\n    _fixture_shared\n",
        );
    h.step(&[(RUNCI, Some(shared_text.as_str()))], &[]);
    let shared_moved = shared_text.replace("echo shared", "echo shared2");
    let shared = h.step(&[(RUNCI, Some(shared_moved.as_str()))], &[]);
    // Red if `function_closure` stops following a call, or follows one no lane makes.
    assert!(
        shared_text.matches("_fixture_shared").count() == 3
            && movers(&mut dg, &shared) == ["A", "B", "C", "O"],
        "a helper two lanes call moves exactly those two of the lanes that run definitions: {:?}",
        movers(&mut dg, &shared)
    );
    let own_text = shared_moved.replace(
        "    (cd crates && cargo test --workspace)",
        "    echo \"log_${FIXTURE_N:-0}s\"\n    (cd crates && cargo test --workspace)",
    );
    let own = h.step(&[(RUNCI, Some(own_text.as_str()))], &[]);
    // Red if a lane's key holds another lane's function, or an expansion glued to a word that
    // starts no function's name is read as a computed call.
    let own_w = dg
        .record(&own.1, "W", Some(reader), None)
        .expect("a record");
    assert!(
        own_text != shared_text
            && movers(&mut dg, &own) == ["A", "O", "W"]
            && runci_of(&own_w).get("unit").and_then(J::as_str) == Some("definitions"),
        "a lane's own function moves that lane alone of the lanes that run definitions: {:?}",
        movers(&mut dg, &own)
    );
    let glued_text = own_text.replace(
        "    echo \"log_",
        "    \"_fixture_${FIXTURE_KIND:-shared}\"\n    echo \"log_",
    );
    let glued = h.step(&[(RUNCI, Some(glued_text.as_str()))], &[]);
    let glued_w = runci_of(
        &dg.record(&glued.1, "W", Some(reader), None)
            .expect("a record"),
    );
    let reached_text = glued_text.replace("echo shared2", "echo shared3");
    let reached = h.step(&[(RUNCI, Some(reached_text.as_str()))], &[]);
    // Red if a word that glues an expansion onto the start of function names holds the file
    // whole, or reaches no function it starts: an edit of one would move no lane.
    assert!(
        glued_text != own_text
            && glued_w.get("unit").and_then(J::as_str) == Some("definitions")
            && movers(&mut dg, &reached) == ["A", "B", "C", "O", "W"],
        "a call by a name glued onto a function name's start reaches each function it starts: {glued_w:?} {:?}",
        movers(&mut dg, &reached)
    );
    for (construct, says) in [
        ("eval \"$FIXTURE_CMD\"", "(eval)"),
        ("declare -F", "(declare -F)"),
        ("compgen -A function", "(compgen)"),
    ] {
        let text = own_text.replace(
            "    echo \"log_",
            &format!("    {construct}\n    echo \"log_"),
        );
        let computed = h.step(&[(RUNCI, Some(text.as_str()))], &[]);
        let held_w = runci_of(
            &dg.record(&computed.1, "W", Some(reader), None)
                .expect("a record"),
        );
        let held_c = runci_of(
            &dg.record(&computed.1, "C", Some(reader), None)
                .expect("a record"),
        );
        let whys: Vec<String> = match held_w.get("why") {
            Some(J::List(items)) => items.iter().map(|w| py::py_str(Some(w))).collect(),
            _ => vec![],
        };
        // Red if a call by a name no text spells leaves the lane on its definitions: an edit of
        // the function it reaches would move no lane.
        assert!(
            held_w.get("unit").and_then(J::as_str) == Some("file")
                && whys.iter().any(|w| w.starts_with("layer_w_workspace may call") && w.contains(says))
                && held_c.get("unit").and_then(J::as_str) == Some("definitions"),
            "a lane that may call a function by a name it does not spell holds the file whole ({construct}): {held_w:?}"
        );
    }
    h.step(&[(RUNCI, Some(runci_text.as_str()))], &[]);
    // Every lane's run_layer runs reader.py --read; lane A alone runs its --audit, which reads
    // run-ci.sh. Red if `call_modes` or the reach of a mode stop narrowing.
    let held = dg
        .record(&helper.1, "C", Some(reader), None)
        .expect("a record");
    assert!(
        runci_of(&held).get("unit").and_then(J::as_str) == Some("definitions")
            && !files_of(&held).contains(&RUNCI.to_string()),
        "a lane whose scripts do not read run-ci.sh holds its definitions, not the file: {:?}",
        runci_of(&held)
    );
    let audit = dg
        .record(&helper.1, "A", Some(reader), None)
        .expect("a record");
    assert!(
        runci_of(&audit).get("unit").and_then(J::as_str) == Some("file")
            && files_of(&audit).contains(&RUNCI.to_string())
            && runci_of(&audit).get("why") == Some(&J::strs(["scripts/lib/reader.py reads it"])),
        "a lane whose script reads run-ci.sh in the mode it runs holds the file, and says why: {:?}",
        runci_of(&audit)
    );
    // Red if the code outside the functions leaves a lane's key.
    let topped_text = runci_text.replace("overall=0\n", "overall=0\nexport FIXTURE_TOP=1\n");
    let topped = h.step(&[(RUNCI, Some(topped_text.as_str()))], &[]);
    assert_ne!(topped_text, runci_text);
    for lane in ["C", "G", "W", "B", "R", "A"] {
        assert!(
            moved(&mut dg, &topped, lane),
            "code outside the functions moves every lane ({lane})"
        );
    }
    let text = dg
        .explain(&topped.0, &topped.1, "C", Some(reader))
        .expect("an explanation");
    assert!(
        text.contains("outside its functions changed"),
        "explain names a change outside the functions: {text}"
    );
    // Red if comments are hashed: a lane would move on a word the shell never runs.
    let noted_text = topped_text.replace(
        "    _fixture_helper\n",
        "    # the helper\n    _fixture_helper\n",
    );
    let noted = h.step(&[(RUNCI, Some(noted_text.as_str()))], &[]);
    assert!(
        noted_text != topped_text
            && !moved(&mut dg, &noted, "C")
            && !moved(&mut dg, &noted, "G")
            && moved(&mut dg, &noted, "A"),
        "a comment moves only the lane that reads the file"
    );
    // Red if a brace in a heredoc or a string ends a function: G's tail would be code outside.
    let doc_text = noted_text.replace(
        "{ a brace a heredoc holds",
        "{ another brace a heredoc holds",
    );
    let doc = h.step(&[(RUNCI, Some(doc_text.as_str()))], &[]);
    assert!(
        doc_text != noted_text
            && moved(&mut dg, &doc, "G")
            && !moved(&mut dg, &doc, "C")
            && !moved(&mut dg, &doc, "W"),
        "a heredoc of a lane's function moves that lane alone"
    );
    let text = dg
        .explain(&doc.0, &doc.1, "G", Some(reader))
        .expect("an explanation");
    assert!(
        text.contains("definitions changed: layer_g_gate"),
        "explain names the definition that changed: {text}"
    );
    // Red if a script that does not split is read at all: whole, it made every lane opaque.
    let broken_text = doc_text.clone() + "cat <<NEVER\nno end\n";
    let broken = h.step(&[(RUNCI, Some(broken_text.as_str()))], &[]);
    let refused = match dg.record(&broken.1, "C", Some(reader), None) {
        Err(Error::Digest(err)) => err,
        other => panic!("a dispatch script that does not split was read: {other:?}"),
    };
    assert!(
        refused.contains("does not parse") && refused.contains("heredoc"),
        "a dispatch script that does not split has no digest, and says where: {refused}"
    );
    let mended = h.step(&[(RUNCI, Some(runci_text.as_str()))], &[]);
    let text = dg
        .explain(&mended.0, &mended.1, "G", Some(reader))
        .expect("an explanation");
    assert!(
        text.starts_with("G: selected -- it has no digest at") && text.contains("does not parse"),
        "a lane is selected over a base whose dispatch script does not split: {text}"
    );
    let cls_text = DECL_FIXTURE.replace(
        "fn = \"layer_c_app\"\nclass = \"D\"",
        "fn = \"layer_c_app\"\nclass = \"E\"\nreason = \"r\"",
    );
    let cls = h.step(&[(lane_decl::DECL_PATH, Some(cls_text.as_str()))], &[]);
    // Red if the declaration entry leaves the spec.
    assert!(
        moved(&mut dg, &cls, "C") && !moved(&mut dg, &cls, "G"),
        "a lane's declaration moves it"
    );
    // Red if explain stops saying the base was opaque: the lane that declares what it builds
    // would read as one that lost most of the tree.
    let declared_text = cls_text.replace(
        "fn = \"layer_o_opaque\"\nclass = \"D\"",
        "fn = \"layer_o_opaque\"\nclass = \"D\"\npackages = [\"crates:core\"]",
    );
    let declared = h.step(&[(lane_decl::DECL_PATH, Some(declared_text.as_str()))], &[]);
    let text = dg
        .explain(&declared.0, &declared.1, "O", Some(reader))
        .expect("an explanation");
    assert!(
        declared_text != cls_text
            && text.contains(&format!(
                "opaque at {} (its inputs there are the whole tree)",
                declared.0
            ))
            && !text.contains("opaque (its inputs are the whole tree)")
            && text.contains("files removed"),
        "explain says the base side of a lane that stopped being opaque was the whole tree: {text}"
    );
    let cls = h.step(&[(lane_decl::DECL_PATH, Some(cls_text.as_str()))], &[]);
    set("rustc", "rustc 1.0.0 (another build)");
    // Red if the machine's toolchain leaves env.
    let fixed_rustc = |c: Option<&str>| {
        let mut m = reading(c);
        m.insert("rustc".into(), "rustc 1.0.0 (fixture)".into());
        m
    };
    let other_build = dg
        .digest(&cls.1, "C", Some(&fixed_rustc), None)
        .expect("a digest");
    assert_ne!(
        d(&mut dg, &cls.1, "C"),
        other_build,
        "the machine's compiler moves every lane"
    );
    set("rustc", "rustc 1.0.0 (fixture)");
    let before_m = (d(&mut dg, &cls.1, "G"), d(&mut dg, &cls.1, "W"));
    set("machine", "m2");
    let other_machine = |c: Option<&str>| reading(c);
    let after_m = (
        dg.digest(&cls.1, "G", Some(&other_machine), None)
            .expect("a digest"),
        dg.digest(&cls.1, "W", Some(&other_machine), None)
            .expect("a digest"),
    );
    assert_eq!(
        after_m, before_m,
        "another planning machine moves no lane, an E lane included"
    );
    set("machine", "m1");

    // The tools of bx.toml a lane's key holds are the ones it asks: C by `--layer C`, G by the
    // script it runs (`gate.py`), W none.
    let bx_text = "[tools.alpha]\nversion_file = \"deploy/alpha.pin\"\nversion_pattern = '^ALPHA=([0-9.]+)'\n\
                   needed_by = [\"--layer C\"]\n\n\
                   [tools.beta]\nversion_file = \"deploy/beta.pin\"\nversion_pattern = '^BETA=([0-9.]+)'\n\
                   needed_by = [\"gate.py\"]\n";
    h.step(
        &[
            ("deploy/alpha.pin", Some("x\nALPHA=1.0\n")),
            ("deploy/beta.pin", Some("BETA=2.0\n")),
        ],
        &[],
    );
    let tooled = h.step(&[(BX_TOML, Some(bx_text))], &[]);
    let tools_of = |dg: &mut Digester, rev: &str, lane: &str| {
        dg.record(rev, lane, Some(reader), None)
            .expect("a record")
            .get("env")
            .and_then(|e| e.get("tools"))
            .cloned()
            .unwrap_or(J::Null)
    };
    // Red if a lane's key holds every tool table (the whole of `[tools.*]` hashed for each).
    assert!(
        moved(&mut dg, &tooled, "C")
            && moved(&mut dg, &tooled, "G")
            && !moved(&mut dg, &tooled, "W"),
        "a tool table moves the lanes that ask it and no other"
    );
    let c_tools = tools_of(&mut dg, &tooled.1, "C");
    assert_eq!(
        c_tools.get("alpha").and_then(|t| t.get("version")).cloned(),
        Some(J::strs(["1.0"])),
        "a lane's key names the tools it asks and the version each holds"
    );
    assert!(
        c_tools.get("beta").is_none() && tools_of(&mut dg, &tooled.1, "W") == J::Dict(vec![]),
        "and no other tool"
    );
    let bumped = h.step(&[("deploy/alpha.pin", Some("x\nALPHA=1.1\n"))], &[]);
    // Red if the version a tool's file holds leaves the key: a bump would reuse the old tool's pass.
    assert!(
        moved(&mut dg, &bumped, "C")
            && !moved(&mut dg, &bumped, "G")
            && !moved(&mut dg, &bumped, "W"),
        "a tool's version moves the lanes that ask it alone"
    );
    let checked = bx_text.replace(
        "needed_by = [\"gate.py\"]",
        "needed_by = [\"gate.py\"]\ncheck = \"b\"",
    );
    let retold = h.step(&[(BX_TOML, Some(checked.as_str()))], &[]);
    assert!(
        moved(&mut dg, &retold, "G")
            && !moved(&mut dg, &retold, "C")
            && !moved(&mut dg, &retold, "W"),
        "another tool's table moves only the lanes that ask it"
    );
    let noted_text = format!(
        "# what the tools are\n{}",
        checked.replace("[tools.beta]", "# beta\n[tools.beta]")
    );
    let noted_bx = h.step(&[(BX_TOML, Some(noted_text.as_str()))], &[]);
    // Red if a comment in bx.toml is read as part of the table above it.
    assert!(
        ["C", "G", "W"]
            .iter()
            .all(|lane| !moved(&mut dg, &noted_bx, lane)),
        "a comment in bx.toml moves no lane"
    );
    let tabled_text = format!(
        "[platform.linux]\nos = \"linux\"\n\n{}",
        noted_text.replace("[tools.", "[platform.linux.tools.")
    );
    let tabled_bx = h.step(&[(BX_TOML, Some(tabled_text.as_str()))], &[]);
    // Red if the tools are read only at the shorthand's top level: the form of platform tables would key no tool.
    assert!(
        ["C", "G", "W"]
            .iter()
            .all(|lane| !moved(&mut dg, &tabled_bx, lane)),
        "the same tools written as the Linux platform's move no lane"
    );
    let refused_text = format!("{bx_text}\nodd = 1.5\n");
    let refused_bx = h.step(&[(BX_TOML, Some(refused_text.as_str()))], &[]);
    // Red if a bx.toml the reader refuses keys a lane by no tool: a tool change would then move none.
    assert!(
        ["C", "G", "W"]
            .iter()
            .all(|lane| moved(&mut dg, &refused_bx, lane))
            && tools_of(&mut dg, &refused_bx.1, "W").get("*").is_some(),
        "a bx.toml the reader refuses keys every lane by all its tables"
    );
    h.step(
        &[
            (BX_TOML, None),
            ("deploy/alpha.pin", None),
            ("deploy/beta.pin", None),
        ],
        &[],
    );

    let text = dg
        .explain(&dep.0, &dep.1, "C", Some(reader))
        .expect("an explanation");
    assert!(
        text.contains("crates/core/src/lib.rs") && text.starts_with("C: selected"),
        "explain names the input that moved: {text}"
    );
    // Red if explain stops saying what made a moved file an input: a lane selected by a file it
    // should not read would not say which reading took it.
    assert!(
        text.lines()
            .any(|l| l.starts_with("    a source of the build in crates of ")
                && l.ends_with(": crates/core/src/lib.rs")),
        "explain says a moved file is a source of a package the lane builds: {text}"
    );
    let said_of = |dg: &mut Digester, step: &(String, String), unit: &str| {
        dg.explain(&step.0, &step.1, unit, Some(reader))
            .expect("an explanation")
    };
    let said = said_of(&mut dg, &data, "G");
    // Red if a named file stops naming the text that names it, or the chain of texts that ran it.
    assert!(
        said.lines()
            .any(|l| l == format!("    named by scripts/lib/gate.py <- {RUNCI}: deploy/table.json")),
        "explain says which text names a moved file, and what ran that text: {said}"
    );
    let said = said_of(&mut dg, &globbed, "G");
    // Red if a file the entry's glob holds is said to come from anything but that glob.
    assert!(
        said.lines().any(|l| l
            == "    matched by docs/notes/**, which the lane's entry declares: docs/notes/a.md"),
        "explain says which glob of the entry a moved file matches: {said}"
    );
    let said = said_of(&mut dg, &manifest, "R");
    // Red if a manifest read for the graph is said to be read for anything else.
    assert!(
        said.lines().any(|l| l
            == format!(
                "    read for the cargo graph, which scripts/lib/graph.py <- {RUNCI} asks about: \
                 tool/Cargo.toml"
            )),
        "explain says a moved manifest is read for the graph a text asks cargo about: {said}"
    );
    let said = said_of(&mut dg, &found_target, "R");
    // Red if a path the graph reads for being there is said to be read whole.
    assert!(
        said.lines().any(|l| l
            == format!(
                "    there or not for the cargo graph, which scripts/lib/graph.py <- {RUNCI} asks \
                 about: crates/core/tests/added.rs"
            )),
        "explain says a target added is read for being there: {said}"
    );
    let text = dg
        .explain(&outside.0, &outside.1, "C", Some(reader))
        .expect("an explanation");
    assert!(
        text.starts_with("C: not selected"),
        "explain says when a lane is not selected: {text}"
    );
    let sel = dg
        .select(&data.0, &data.1, Some(reader), &tables)
        .expect("a selection");
    assert_eq!(sel, ["G", "O"], "select is digest inequality");

    // A base with no declaration at all, and a head that adds it and moves one source.
    let bare = h.step(&[(lane_decl::DECL_PATH, None)], &[]);
    let redeclared = h.step(
        &[
            (lane_decl::DECL_PATH, Some(DECL_FIXTURE)),
            ("crates/core/src/inner.rs", Some("pub fn i() { 2; }\n")),
        ],
        &[],
    );
    assert!(
        matches!(
            dg.lanes(&redeclared.0, &tables, None, true),
            Err(Error::Digest(_))
        ),
        "a tree with no declaration is not planned on its own"
    );
    // Red if the base stops being read with the head's entries: every lane would be selected.
    let sel = dg
        .select(&redeclared.0, &redeclared.1, Some(reader), &tables)
        .expect("a selection");
    assert!(
        bare.1 == redeclared.0 && sel == ["C", "O", "W", "B", "P"],
        "a base with no declaration selects only the lanes whose inputs differ: {sel:?}"
    );
    assert_eq!(
        dg.digest(&redeclared.0, "G", Some(reader), Some(&redeclared.1))
            .expect("a digest"),
        d(&mut dg, &redeclared.1, "G"),
        "a lane the base does not declare is read with the head's entry"
    );
    let got_base = dg
        .lanes(&redeclared.0, &tables, Some(&redeclared.1), true)
        .expect("the lane set");
    let got_head = dg
        .lanes(&redeclared.1, &tables, None, true)
        .expect("the lane set");
    assert_eq!(
        ids(&got_base),
        ids(&got_head),
        "the base's lane set is read with the head's declaration"
    );
    let text = dg
        .explain(&redeclared.0, &redeclared.1, "G", Some(reader))
        .expect("an explanation");
    assert!(
        text.starts_with("G: not selected") && text.contains("read with"),
        "explain says the base was read with the head's entry: {text}"
    );
    // Red if a base that declares the lane is read with the head's entry instead of its own.
    let respec_text = DECL_FIXTURE.replace(
        "class = \"D\"\ndecl = [\"docs/notes/**\"]",
        "class = \"E\"\nreason = \"r\"\ndecl = [\"docs/notes/**\"]",
    );
    let respec = h.step(&[(lane_decl::DECL_PATH, Some(respec_text.as_str()))], &[]);
    let sel = dg
        .select(&respec.0, &respec.1, Some(reader), &tables)
        .expect("a selection");
    assert_eq!(
        sel,
        ["G", "O"],
        "a lane whose entry differs between the base and the head is selected"
    );
    let no_r = DECL_FIXTURE.replace(
        "\n[[lane]]\nid = \"R\"\nfn = \"layer_r_graph\"\nclass = \"D\"\n",
        "",
    );
    let partial = h.step(&[(lane_decl::DECL_PATH, Some(no_r.as_str()))], &[]);
    let whole = h.step(&[(lane_decl::DECL_PATH, Some(DECL_FIXTURE))], &[]);
    let sel = dg
        .select(&whole.0, &whole.1, Some(reader), &tables)
        .expect("a selection");
    assert!(
        no_r != DECL_FIXTURE && partial.1 == whole.0 && sel == ["O"],
        "a lane the base's declaration has no entry for is read with the head's: {sel:?}"
    );
    let undeclared_runci = RUNCI_FIXTURE.to_string() + "run_layer X layer_c_app || overall=1\n";
    let undeclared_ci = CI_FIXTURE.to_string() + "      - run: bash scripts/run-ci.sh --layer X\n";
    let undeclared = h.step(
        &[
            (RUNCI, Some(undeclared_runci.as_str())),
            (WORKFLOW, Some(undeclared_ci.as_str())),
        ],
        &[],
    );
    assert!(
        matches!(
            dg.lanes(&undeclared.1, &tables, None, true),
            Err(Error::Digest(_))
        ),
        "a lane with no declaration is not planned"
    );
    assert!(
        matches!(
            dg.digest(&undeclared.1, "X", Some(reader), None),
            Err(Error::Digest(_))
        ),
        "a lane with no declaration is not digested"
    );
    // A lane parted at the head whose function at the base never reads the part key: the base is
    // planned whole, and every head part differs from it.
    let mut split_parted = Parted::new();
    split_parted.insert(
        "B".to_string(),
        (
            "FIXTURE_B_PART".to_string(),
            vec!["printf".to_string(), "one\ntwo\n".to_string()],
        ),
    );
    let split_tables = Tables {
        commands: Some(Table::new()),
        packages: Some(Table::new()),
        parted: Some(split_parted),
        tools: Some(Table::new()),
        modules: Some(Table::new()),
    };
    let parted_text = RUNCI_FIXTURE.replace(
        "layer_b_build() {\n",
        "layer_b_build() {\n    local part=\"${FIXTURE_B_PART:-}\"\n",
    );
    h.step(
        &[(RUNCI, Some(RUNCI_FIXTURE)), (WORKFLOW, Some(CI_FIXTURE))],
        &[],
    );
    let split = h.step(&[(RUNCI, Some(parted_text.as_str()))], &[]);
    let ids = |got: Vec<J>| -> Vec<String> {
        got.iter()
            .map(|u| u.get("id").and_then(J::as_str).unwrap_or("").to_string())
            .collect()
    };
    let head_ids = ids(dg
        .lanes(&split.1, &split_tables, None, true)
        .expect("the head's lane set"));
    let base_ids = ids(dg
        .lanes(&split.0, &split_tables, Some(&split.1), false)
        .expect("the base's lane set"));
    // Red if a compared tree is planned with the judged tree's parting (it refused the base).
    assert!(
        parted_text != RUNCI_FIXTURE
            && head_ids.contains(&"B:one".to_string())
            && head_ids.contains(&"B:two".to_string())
            && !head_ids.contains(&"B".to_string())
            && base_ids.contains(&"B".to_string())
            && !base_ids.iter().any(|i| i.starts_with("B:")),
        "the head plans the lane's parts, the base that does not read the key the lane whole: {head_ids:?} {base_ids:?}"
    );
    let sel = dg
        .select(&split.0, &split.1, Some(reader), &split_tables)
        .expect("a selection");
    assert!(
        sel.contains(&"B:one".to_string()) && sel.contains(&"B:two".to_string()),
        "every head part of a lane the base planned whole is selected: {sel:?}"
    );
    // Red if the judged tree's deaf lane is planned instead of refused.
    match dg.lanes(&split.0, &split_tables, None, true) {
        Err(Error::Digest(said)) => assert!(
            said.contains("never reads its part key"),
            "a judged tree whose lane function never reads its part key is refused: {said}"
        ),
        other => panic!(
            "a judged tree whose lane function never reads its part key was planned: {other:?}"
        ),
    }
}

#[test]
fn digest_of_hashes_each_part_after_its_length() {
    let rec = J::Dict(vec![
        ("schema".into(), J::s(SCHEMA)),
        (
            "spec".into(),
            J::Dict(vec![("b".into(), J::Int(1)), ("a".into(), J::s("\u{e9}"))]),
        ),
        ("env".into(), J::Dict(vec![])),
        ("inputs".into(), J::List(vec![])),
    ]);
    // "wz-lane-digest/3" is 16 bytes; the canonical spec is {"a":"\u{e9}","b":1}, 16 bytes in UTF-8.
    let mut h = Sha256::new();
    h.update("16:wz-lane-digest/3".as_bytes());
    h.update("16:{\"a\":\"\u{e9}\",\"b\":1}".as_bytes());
    h.update("2:{}".as_bytes());
    h.update("2:[]".as_bytes());
    assert_eq!(digest_of(&rec), hex(&h.finalize()));
    assert_eq!(split_id("C1:p"), ("C1".to_string(), Some("p".to_string())));
    assert_eq!(split_id("C1:"), ("C1".to_string(), None));
    assert_eq!(split_id("C1"), ("C1".to_string(), None));
}

fn lane_of(id: &str, tier: &str, packages: &[&str]) -> LaneDecl {
    LaneDecl {
        id: id.to_string(),
        fn_: "layer_x".to_string(),
        cls: "D".to_string(),
        reason: String::new(),
        nondet: vec![],
        decl: vec![],
        packages: packages.iter().map(|p| p.to_string()).collect(),
        legs: String::new(),
        tier: tier.to_string(),
        sample: None,
        sample_reason: String::new(),
        cadence: "push".to_string(),
        cadence_reason: String::new(),
        resources: None,
    }
}

/// Red if a postsubmit lane's stale declaration is passed over, as its opacity is.
#[test]
fn digest_declaration_findings_refuse_a_stale_package_in_either_tier() {
    let tree = Corpus::in_memory([
        ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n"),
        (
            "Cargo.lock",
            "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n",
        ),
        (
            "a/Cargo.toml",
            "[package]\nname = \"a\"\nversion = \"0.1.0\"\n",
        ),
        ("a/src/lib.rs", "\n"),
    ]);
    let spaces = lane_graph::read(&tree).unwrap();
    let decls: IndexMap<String, LaneDecl> = [
        ("P", "presubmit", ".:a"),
        ("Q", "postsubmit", "crates:a"),
        ("R", "presubmit", "crates:*"),
    ]
    .into_iter()
    .map(|(id, tier, spec)| (id.to_string(), lane_of(id, tier, &[spec])))
    .collect();
    let got = declaration_findings(&decls, &tree, &spaces.good).unwrap();
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(got[0].starts_with("lane Q: package `crates:a` is a local package of no workspace"));
    assert!(got[1].starts_with("lane R: package `crates:*` is a local package of no workspace"));
}

#[test]
fn digest_tier_findings_refuse_an_opaque_presubmit_lane() {
    let decl = |id: &str, tier: &str| lane_of(id, tier, &[]);
    let decls: IndexMap<String, LaneDecl> =
        [("P", "presubmit"), ("Q", "postsubmit"), ("R", "presubmit")]
            .into_iter()
            .map(|(id, tier)| (id.to_string(), decl(id, tier)))
            .collect();
    let opaque: IndexMap<String, Vec<String>> = [
        ("P", vec!["no package a", "no package b"]),
        ("Q", vec!["w"]),
        ("Z", vec!["w"]),
    ]
    .into_iter()
    .map(|(lane, why)| {
        (
            lane.to_string(),
            why.into_iter().map(str::to_string).collect(),
        )
    })
    .collect();
    let got = tier_findings(&decls, &opaque);
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(
        got[0].starts_with("lane P is presubmit and opaque")
            && got[0].ends_with("; no package a; no package b"),
        "{got:?}"
    );
}

#[test]
fn digest_a_ledger_part_reads_its_own_legs_alone() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane G becomes C0, the lane `runci_plan::LEG_PARTED` names, with two legs that
    // read different inputs.
    assert!(runci_plan::LEG_PARTED.contains(&"C0"));
    let runci = RUNCI_FIXTURE
        .replace(
            "layer_g_gate() {\n    python3 scripts/lib/gate.py || return 1\n",
            "layer_g_gate() {\n    _runci_legs_open C0 \"${WZ_C0_PART:-}\" || return 1\n    _runci_leg one -- python3 scripts/lib/gate.py\n    _runci_leg two -- \\\n        python3 scripts/lib/build.py\n    _runci_legs_close\n",
        )
        .replace("run_layer G layer_g_gate", "run_layer C0 layer_g_gate");
    assert!(runci.contains("_runci_leg two") && runci.contains("run_layer C0 layer_g_gate"));
    let decl = DECL_FIXTURE.replace("id = \"G\"", "id = \"C0\"");
    let ci = CI_FIXTURE.replace("--layer G", "--layer C0");
    let mut files = fixture();
    for (path, text) in files.iter_mut() {
        if path == RUNCI {
            *text = runci.clone();
        } else if path == lane_decl::DECL_PATH {
            *text = decl.clone();
        } else if path == WORKFLOW {
            *text = ci.clone();
        }
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let plain = fx.commit(&first_files, &links);
    let table = fx.commit(&[("deploy/table.json", Some("{\"moved\": 1}\n"))], &[]);
    let core = fx.commit(
        &[("crates/core/src/inner.rs", Some("pub fn i() { 3; }\n"))],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let mut at = |rev: &str, lane: &str| -> String {
        dg.digest(rev, lane, Some(reader), None).expect("a digest")
    };
    let (one_plain, one_table, one_core) = (
        at(&plain, "C0:one"),
        at(&table, "C0:one"),
        at(&core, "C0:one"),
    );
    let (two_plain, two_table, two_core) = (
        at(&plain, "C0:two"),
        at(&table, "C0:two"),
        at(&core, "C0:two"),
    );
    assert_ne!(
        one_plain, one_table,
        "part one reads the table its gate names"
    );
    assert_eq!(
        one_table, one_core,
        "part one reads no crate part two builds"
    );
    assert_eq!(
        two_plain, two_table,
        "part two reads no table part one's gate names"
    );
    assert_ne!(two_table, two_core, "part two reads the crate it builds");
    let mut dg = Digester::new(fx.root());
    assert!(
        matches!(
            dg.digest(&plain, "C0:three", Some(reader), None),
            Err(Error::Digest(_))
        ),
        "a part the ledger does not have has no digest"
    );
}

#[test]
fn digest_a_test_leg_part_reads_the_crate_its_call_tests_alone() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane C becomes C1ay, a test lane `runci_plan::LEG_PARTED` names, with a leg
    // that tests each of two crates neither of which depends on the other.
    assert!(runci_plan::LEG_PARTED.contains(&"C1ay"));
    let runci = RUNCI_FIXTURE
        .replace(
            "layer_c_app() {\n    _fixture_helper\n    (cd crates && cargo test -p app) || return 1\n",
            "layer_c_app() {\n    _runci_legs_open C1ay \"${WZ_C1AY_PART:-}\" \"${WZ_C1AY_PART_LEGS:-}\" || return 1\n    _runci_leg leaf -- cargo test -p leaf --lib g\n    _runci_leg support -- \\\n        cargo test -p support --lib h\n    wz_test_args leaf t\n    _runci_leg leaf-file -- cargo test -p leaf \"${WZ_TEST_ARGS[@]}\" --quiet\n    _runci_leg app-build -- cargo build -p app\n    _runci_leg app-test -- cargo test -p app --lib\n    _runci_legs_close\n",
        )
        .replace("run_layer C layer_c_app", "run_layer C1ay layer_c_app");
    assert!(runci.contains("_runci_leg support") && runci.contains("run_layer C1ay layer_c_app"));
    let decl = DECL_FIXTURE.replace("id = \"C\"", "id = \"C1ay\"");
    let ci = CI_FIXTURE.replace("--layer C\n", "--layer C1ay\n");
    assert!(ci.contains("--layer C1ay\n"));
    let mut files = fixture();
    for (path, text) in files.iter_mut() {
        if path == RUNCI {
            *text = runci.clone();
        } else if path == lane_decl::DECL_PATH {
            *text = decl.clone();
        } else if path == WORKFLOW {
            *text = ci.clone();
        }
    }
    files.push((
        "crates/leaf/tests/t.rs".to_string(),
        "#[test]\nfn t0() {}\n".to_string(),
    ));
    files.push((
        "crates/leaf/tests/u.rs".to_string(),
        "#[test]\nfn u() {}\n".to_string(),
    ));
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let base = fx.commit(&first_files, &links);
    let leaf = fx.commit(
        &[("crates/leaf/src/lib.rs", Some("pub fn g() { 1; }\n"))],
        &[],
    );
    let support = fx.commit(
        &[("crates/support/src/lib.rs", Some("pub fn h() { 2; }\n"))],
        &[],
    );
    let tests_only = fx.commit(
        &[("crates/leaf/tests/t.rs", Some("#[test]\nfn t() {}\n"))],
        &[],
    );
    let other_test = fx.commit(
        &[("crates/leaf/tests/u.rs", Some("#[test]\nfn u() { 1; }\n"))],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let mut at = |rev: &str, lane: &str| -> String {
        dg.digest(rev, lane, Some(reader), None).expect("a digest")
    };
    assert_ne!(
        at(&base, "C1ay:leaf"),
        at(&leaf, "C1ay:leaf"),
        "the leaf leg's part reads the crate it tests"
    );
    assert_eq!(
        at(&leaf, "C1ay:leaf"),
        at(&support, "C1ay:leaf"),
        "the leaf leg's part reads no crate the support leg tests"
    );
    assert_eq!(
        at(&base, "C1ay:support"),
        at(&leaf, "C1ay:support"),
        "the support leg's part reads no crate the leaf leg tests"
    );
    assert_ne!(
        at(&leaf, "C1ay:support"),
        at(&support, "C1ay:support"),
        "the support leg's part reads the crate it tests"
    );
    assert_ne!(
        at(&leaf, "C1ay"),
        at(&support, "C1ay"),
        "the whole lane reads both crates"
    );
    // Red if a leg that names its library alone is keyed by its package's tests too.
    assert_eq!(
        at(&support, "C1ay:leaf"),
        at(&tests_only, "C1ay:leaf"),
        "a leg of the library alone is not moved by its package's tests"
    );
    // Red if a leg that runs one test file through `wz_test_args` is not moved by that file, or
    // is moved by another test of its package.
    assert_ne!(
        at(&support, "C1ay:leaf-file"),
        at(&tests_only, "C1ay:leaf-file"),
        "a leg of one test file keys that file"
    );
    assert_eq!(
        at(&tests_only, "C1ay:leaf-file"),
        at(&other_test, "C1ay:leaf-file"),
        "a leg of one test file keys no other test of its package"
    );
    // Red if a build that links no dev-dependency is keyed by its package's dev-dependencies, or
    // a test build of the same package is not (`compiles_dev`, `Ask::dev`).
    assert_eq!(
        at(&leaf, "C1ay:app-build"),
        at(&support, "C1ay:app-build"),
        "a plain build is not moved by a dev-dependency"
    );
    assert_ne!(
        at(&leaf, "C1ay:app-test"),
        at(&support, "C1ay:app-test"),
        "a test build is moved by a dev-dependency"
    );
}

#[test]
fn digest_an_input_part_reads_what_its_feature_can_break() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane W, which builds the whole workspace, becomes C1bzr, the lane
    // `runci_plan::INPUT_PARTED` names; its part `core.f` reads `a.rs`, which gates an item.
    assert!(runci_plan::INPUT_PARTED.contains(&"C1bzr"));
    let runci = RUNCI_FIXTURE.replace(
        "run_layer W layer_w_workspace",
        "run_layer C1bzr layer_w_workspace",
    );
    assert!(runci.contains("run_layer C1bzr layer_w_workspace"));
    let mut files = fixture();
    let overrides = [
        (RUNCI, runci),
        (
            lane_decl::DECL_PATH,
            DECL_FIXTURE.replace("id = \"W\"", "id = \"C1bzr\""),
        ),
        (WORKFLOW, CI_FIXTURE.replace("--layer W", "--layer C1bzr")),
        (
            "crates/core/src/lib.rs",
            "pub mod a;\npub mod b;\n".to_string(),
        ),
        (
            "crates/core/src/a.rs",
            "#[cfg(feature = \"f\")]\npub fn gated() {}\n".to_string(),
        ),
        ("crates/core/src/b.rs", "pub fn plain() {}\n".to_string()),
    ];
    for (path, text) in overrides {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(found) => found.1 = text,
            None => files.push((path.to_string(), text)),
        }
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let start = fx.commit(&first_files, &links);
    let plain_b = fx.commit(
        &[("crates/core/src/b.rs", Some("pub fn plain() { 1; }\n"))],
        &[],
    );
    let linking_b = fx.commit(
        &[(
            "crates/core/src/b.rs",
            Some("/// See [`crate::a::gated`].\npub fn plain() { 1; }\n"),
        )],
        &[],
    );
    let app = fx.commit(
        &[("crates/app/src/main.rs", Some("fn main() { 2; }\n"))],
        &[],
    );
    let gating = fx.commit(
        &[(
            "crates/core/src/a.rs",
            Some("#[cfg(feature = \"f\")]\npub fn gated() { 3; }\n"),
        )],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let mut at = |rev: &str, unit: &str| -> String {
        dg.digest(rev, unit, Some(reader), None).expect("a digest")
    };
    assert_ne!(
        at(&start, "C1bzr"),
        at(&plain_b, "C1bzr"),
        "the lane reads b.rs"
    );
    assert_eq!(
        at(&start, "C1bzr:core.f"),
        at(&plain_b, "C1bzr:core.f"),
        "a source with no link the feature can break moves no part"
    );
    assert_ne!(
        at(&plain_b, "C1bzr:core.f"),
        at(&linking_b, "C1bzr:core.f"),
        "a link added to an item the feature gates moves the part"
    );
    assert_eq!(
        at(&linking_b, "C1bzr:core.f"),
        at(&app, "C1bzr:core.f"),
        "a package outside the crate's closure moves no part of the crate"
    );
    assert_ne!(
        at(&app, "C1bzr:core.f"),
        at(&gating, "C1bzr:core.f"),
        "the source that gates the item moves the part"
    );
    assert_eq!(
        at(&app, "C1bzr:core.g"),
        at(&gating, "C1bzr:core.g"),
        "another feature's part does not read that source"
    );
    let mut dg = Digester::new(fx.root());
    for bad in ["C1bzr:core", "C1bzr:nope.f"] {
        assert!(
            matches!(
                dg.digest(&start, bad, Some(reader), None),
                Err(Error::Digest(_))
            ),
            "a part that is no <crate>.<feature> of a member has no digest: {bad}"
        );
    }
}

/// Red if a unit of a lane parted by its builds (`runci_plan::VERIFY_PARTED`) stops reading what a
/// test build of its crate reads or the manifests its features are resolved from, or reads another
/// unit's crate or a dependency's tests (a change there would take every unit's verdict); or if a
/// leg of programs stops reading the packages the lane declares.
#[test]
fn digest_a_verification_part_reads_the_build_it_tests() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane W becomes Vasan, declaring `core`.
    assert!(runci_plan::VERIFY_PARTED.contains(&"Vasan"));
    assert!(runci_plan::INPUT_PARTED.contains(&"Vasan"));
    let runci = RUNCI_FIXTURE.replace(
        "run_layer W layer_w_workspace",
        "run_layer Vasan layer_w_workspace",
    );
    assert!(runci.contains("run_layer Vasan layer_w_workspace"));
    let decl = DECL_FIXTURE.replace(
        "id = \"W\"\n",
        "id = \"Vasan\"\npackages = [\"crates:core\"]\n",
    );
    assert!(decl.contains("packages = [\"crates:core\"]"));
    let mut files = fixture();
    let overrides = [
        (RUNCI, runci),
        (lane_decl::DECL_PATH, decl),
        (WORKFLOW, CI_FIXTURE.replace("--layer W", "--layer Vasan")),
        ("crates/core/src/lib.rs", "pub mod b;\n".to_string()),
        ("crates/core/src/b.rs", "pub fn plain() {}\n".to_string()),
        ("crates/core/tests/t.rs", "#[test]\nfn t() {}\n".to_string()),
    ];
    for (path, text) in overrides {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(found) => found.1 = text,
            None => files.push((path.to_string(), text)),
        }
    }
    let app_manifest = lookup(&files, "crates/app/Cargo.toml") + "\n[features]\nx = []\n";
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let start = fx.commit(&first_files, &links);
    let core = fx.commit(
        &[("crates/core/src/b.rs", Some("pub fn plain() { 1; }\n"))],
        &[],
    );
    let tests = fx.commit(
        &[("crates/core/tests/t.rs", Some("#[test]\nfn t() { 1; }\n"))],
        &[],
    );
    let app = fx.commit(
        &[("crates/app/src/main.rs", Some("fn main() { 2; }\n"))],
        &[],
    );
    let manifest = fx.commit(
        &[("crates/app/Cargo.toml", Some(app_manifest.as_str()))],
        &[],
    );
    let bare = fx.commit(
        &[(
            lane_decl::DECL_PATH,
            Some(
                DECL_FIXTURE
                    .replace("id = \"W\"", "id = \"Vasan\"")
                    .as_str(),
            ),
        )],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let mut moved = |from: &str, to: &str, part: &str| -> bool {
        let unit = format!("Vasan:{part}");
        let mut at = |rev: &str| dg.digest(rev, &unit, Some(reader), None).expect("a digest");
        at(from) != at(to)
    };
    assert!(
        moved(&start, &core, "u.core"),
        "a source of the crate moves its unit"
    );
    assert!(
        moved(&start, &core, "u.app"),
        "a dependency's source moves the unit of the crate over it"
    );
    assert!(
        moved(&start, &core, "programs"),
        "a declared package's source moves a leg"
    );
    assert!(
        moved(&core, &tests, "u.core"),
        "a test of the crate moves its unit"
    );
    assert!(
        !moved(&core, &tests, "u.app"),
        "a dependency's test does not move the unit over it"
    );
    assert!(
        !moved(&tests, &app, "u.core") && !moved(&tests, &app, "programs"),
        "a source of another unit's crate moves neither"
    );
    assert!(moved(&tests, &app, "u.app"), "and it moves its own");
    for part in ["u.core", "u.app", "programs"] {
        assert!(
            moved(&app, &manifest, part),
            "a manifest moves every part: {part}"
        );
    }
    let mut dg = Digester::new(fx.root());
    for (rev, bad) in [
        (&start, "Vasan:u.nope"),
        (&start, "Vasan:.core"),
        (&start, "Vasan:u."),
        (&bare, "Vasan:programs"),
    ] {
        assert!(
            matches!(
                dg.digest(rev, bad, Some(reader), None),
                Err(Error::Digest(_))
            ),
            "a part whose crate is no member, or a leg of a lane that declares no package, has no digest: {bad}"
        );
    }
}

/// Red if a part of a lane parted by member (`runci_plan::CRATE_PARTED`) stops reading a source of
/// its crate (a link written there would land unjudged), or reads a package outside the crate's
/// closure (every member would run on any change).
#[test]
fn digest_a_member_part_reads_its_crates_closure() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane W, which builds the whole workspace, becomes C1bz, the lane
    // `runci_plan::CRATE_PARTED` names; its part `core` reads every source of the crate.
    assert!(runci_plan::CRATE_PARTED.contains(&"C1bz"));
    assert!(runci_plan::INPUT_PARTED.contains(&"C1bz"));
    let runci = RUNCI_FIXTURE.replace(
        "run_layer W layer_w_workspace",
        "run_layer C1bz layer_w_workspace",
    );
    assert!(runci.contains("run_layer C1bz layer_w_workspace"));
    let mut files = fixture();
    let overrides = [
        (RUNCI, runci),
        (
            lane_decl::DECL_PATH,
            DECL_FIXTURE.replace("id = \"W\"", "id = \"C1bz\""),
        ),
        (WORKFLOW, CI_FIXTURE.replace("--layer W", "--layer C1bz")),
        (
            "crates/core/src/lib.rs",
            "pub mod a;\npub mod b;\n".to_string(),
        ),
        (
            "crates/core/src/a.rs",
            "#[cfg(feature = \"f\")]\npub fn gated() {}\n".to_string(),
        ),
        ("crates/core/src/b.rs", "pub fn plain() {}\n".to_string()),
    ];
    for (path, text) in overrides {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(found) => found.1 = text,
            None => files.push((path.to_string(), text)),
        }
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let start = fx.commit(&first_files, &links);
    let plain_b = fx.commit(
        &[("crates/core/src/b.rs", Some("pub fn plain() { 1; }\n"))],
        &[],
    );
    let app = fx.commit(
        &[("crates/app/src/main.rs", Some("fn main() { 2; }\n"))],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let mut at = |rev: &str, unit: &str| -> String {
        dg.digest(rev, unit, Some(reader), None).expect("a digest")
    };
    assert_ne!(
        at(&start, "C1bz:core"),
        at(&plain_b, "C1bz:core"),
        "a source of the crate that gates nothing moves the member's part"
    );
    assert_eq!(
        at(&plain_b, "C1bz:core"),
        at(&app, "C1bz:core"),
        "a package outside the crate's closure moves no part of the crate"
    );
    let mut dg = Digester::new(fx.root());
    for bad in ["C1bz:core.f", "C1bz:nope"] {
        assert!(
            matches!(
                dg.digest(&start, bad, Some(reader), None),
                Err(Error::Digest(_))
            ),
            "a part that is no <crate> of a member has no digest: {bad}"
        );
    }
}

/// Red if a unit of a lane parted by a product (`runci_plan::PRODUCT_PARTED`) reads a model its
/// judge does not say it reads, stops reading one it does, or holds still when its own line of the
/// product moves; if the lane is not listed from its product, or a product is laid twice for one
/// key; or if a machine with no bx refuses the plan. The fixture's lane W becomes FM, whose models
/// are two modules, B extending A: `lane_digest.py`'s selftest of the same.
#[test]
fn digest_a_unit_part_reads_what_its_judge_says_it_reads() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    assert_eq!(
        runci_plan::product_of("FM"),
        Some(formal_units::PRODUCT_ACTION)
    );
    assert!(runci_plan::INPUT_PARTED.contains(&"FM"));
    let runci = RUNCI_FIXTURE
        .replace(
            "run_layer W layer_w_workspace",
            "run_layer FM layer_w_workspace",
        )
        .replace(
            "layer_w_workspace() {\n",
            "layer_w_workspace() {\n    local part=\"${WZ_FM_PART:-}\"\n",
        );
    let mut files = fixture();
    let overrides = [
        (RUNCI, runci),
        (
            lane_decl::DECL_PATH,
            DECL_FIXTURE.replace(
                "id = \"W\"\nfn = \"layer_w_workspace\"\nclass = \"E\"\n",
                "id = \"FM\"\nfn = \"layer_w_workspace\"\nclass = \"E\"\ndecl = [\"docs/formal/**\"]\nresources = { parallelism = 8, mem_gb = 8 }\n",
            ),
        ),
        (WORKFLOW, CI_FIXTURE.replace("--layer W", "--layer FM")),
        ("docs/formal/models.json", "{}\n".to_string()),
        ("docs/formal/A.tla", "a\n".to_string()),
        ("docs/formal/A.cfg", "a\n".to_string()),
        ("docs/formal/B.tla", "b\n".to_string()),
        ("docs/formal/B.cfg", "b\n".to_string()),
        ("docs/formal/README.md", "r\n".to_string()),
    ];
    for (path, text) in overrides {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(found) => found.1 = text,
            None => files.push((path.to_string(), text)),
        }
    }
    assert!(lookup(&files, lane_decl::DECL_PATH).contains("decl = [\"docs/formal/**\"]"));
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let start = fx.commit(&first_files, &links);
    let b_only = fx.commit(&[("docs/formal/B.tla", Some("b2\n"))], &[]);
    let a_too = fx.commit(&[("docs/formal/A.tla", Some("a2\n"))], &[]);
    let readme = fx.commit(&[("docs/formal/README.md", Some("r2\n"))], &[]);
    let app = fx.commit(
        &[("crates/app/src/main.rs", Some("fn main() { 7; }\n"))],
        &[],
    );
    let weighed = fx.commit(&[("docs/formal/unit-memory.json", Some("2\n"))], &[]);
    let laid: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(vec![]));
    let lay = {
        let laid = laid.clone();
        move |root: &Path, commit: &str, into: &Path| -> Result<PathBuf, formal_units::Refused> {
            laid.borrow_mut().push(commit.to_string());
            let manifest = "docs/formal/models.json";
            // The GB of A's unit in this fixture's record; a commit without one measured nothing.
            let record = git(
                root,
                &[
                    "ls-tree",
                    "--name-only",
                    commit,
                    "docs/formal/unit-memory.json",
                ],
            )
            .expect("a listing");
            let units: Vec<serde_json::Value> = [
                ("A/A.cfg", vec!["A.cfg", "A.tla"]),
                ("B/B.cfg", vec!["A.tla", "B.cfg", "B.tla"]),
            ]
            .into_iter()
            .map(|(unit, inputs)| {
                let mem_gb = if unit == "A/A.cfg" && !record.is_empty() {
                    2
                } else {
                    8
                };
                let inputs: Vec<serde_json::Value> = inputs
                    .into_iter()
                    .map(|p| {
                        let path = format!("docs/formal/{p}");
                        let blob =
                            git(root, &["show", &format!("{commit}:{path}")]).expect("a blob");
                        serde_json::json!({"path": path, "sha256": sha(&blob)})
                    })
                    .collect();
                serde_json::json!({
                    "part": formal_units::part_name(manifest, unit).expect("a part"),
                    "manifest": manifest, "unit": unit, "kind": "run", "weight": 1, "key": "k",
                    "inputs": inputs, "mem_gb": mem_gb, "memory": {"basis": "unmeasured"},
                })
            })
            .collect();
            let doc = serde_json::json!({"schema": formal_units::PRODUCT_SCHEMA, "units": units});
            let dir = into.join(formal_units::PRODUCT_DIR);
            std::fs::create_dir_all(&dir).expect("the product's directory");
            std::fs::write(dir.join(formal_units::PRODUCT_FILE), doc.to_string())
                .expect("the product");
            Ok(dir.join(formal_units::PRODUCT_FILE))
        }
    };
    let store = wz_corpus::scratch::TempDir::new("wz-formal-units-store-").expect("a store");
    let mut dg = Digester::new(fx.root());
    dg.product_lay = Rc::new(lay);
    dg.product_store = Some(store.path.clone());
    let parts = [
        None,
        Some("api-trace"),
        Some("root.A.A.cfg"),
        Some("root.B.B.cfg"),
    ];
    let mut moved = |a: &str, b: &str| -> Vec<Option<&str>> {
        parts
            .iter()
            .filter(|part| {
                let id = part.map_or("FM".to_string(), |p| format!("FM:{p}"));
                dg.digest(a, &id, Some(reader), None).expect("a digest")
                    != dg.digest(b, &id, Some(reader), None).expect("a digest")
            })
            .copied()
            .collect()
    };
    assert_eq!(
        moved(&start, &b_only),
        vec![None, Some("api-trace"), Some("root.B.B.cfg")],
        "a model one unit reads moves the lane, the trace checker and that unit alone"
    );
    assert_eq!(
        moved(&b_only, &a_too),
        parts.to_vec(),
        "a model both read moves both"
    );
    assert_eq!(
        moved(&a_too, &readme),
        vec![None, Some("api-trace")],
        "a file of the models no unit reads moves no unit"
    );
    assert_eq!(
        moved(&readme, &app),
        parts.to_vec(),
        "a file the lane reads elsewhere moves every unit"
    );
    assert_eq!(
        moved(&app, &weighed),
        vec![None, Some("api-trace"), Some("root.A.A.cfg")],
        "a unit's memory moves the lane, the trace checker and that unit alone"
    );
    let mut tables = empty_tables();
    tables.parted = Some(Parted::from([(
        "FM".to_string(),
        ("WZ_FM_PART".to_string(), vec!["false".to_string()]),
    )]));
    let fm = |units: Vec<J>| -> Vec<String> {
        ids(&units)
            .into_iter()
            .filter(|id| id.split(':').next() == Some("FM"))
            .collect()
    };
    let listed = fm(dg.lanes(&app, &tables, None, true).expect("the lanes"));
    assert_eq!(
        listed,
        vec!["FM:api-trace", "FM:root.A.A.cfg", "FM:root.B.B.cfg"],
        "the lane is listed from its product, not by its lister"
    );
    // Red if a unit is planned with the lane's memory though its product says its own, or the plan
    // and the digest of a part read another memory.
    let planned: Vec<Option<J>> = dg
        .lanes(&weighed, &tables, None, true)
        .expect("the lanes")
        .iter()
        .filter(|u| u.get("lane") == Some(&J::s("FM")))
        .map(|u| u.get("unit").and_then(|unit| unit.get("mem_gb")).cloned())
        .collect();
    let keyed: Vec<Option<J>> = parts[1..]
        .iter()
        .map(|part| {
            let id = format!("FM:{}", part.expect("a part"));
            let record = dg
                .record(&weighed, &id, Some(reader), None)
                .expect("a record");
            let spec = record.get("spec").expect("a spec");
            spec.get("unit").and_then(|u| u.get("mem_gb")).cloned()
        })
        .collect();
    assert_eq!(planned, keyed);
    assert_eq!(
        planned,
        [8, 2, 8].map(|gb| Some(J::Int(gb))).to_vec(),
        "a unit asks its own memory"
    );
    let distinct: BTreeSet<String> = laid.borrow().iter().cloned().collect();
    assert_eq!(
        (laid.borrow().len(), distinct.len()),
        (5, 5),
        "a product is laid once for each of its keys: {:?}",
        laid.borrow()
    );
    for bad in ["FM:root.Gone.gone.cfg", "FM:core.f"] {
        assert!(
            matches!(
                dg.digest(&start, bad, Some(reader), None),
                Err(Error::Digest(_))
            ),
            "a part that is no unit of the product has no digest: {bad}"
        );
    }
    let no_bx = |_: &Path, _: &str, _: &Path| -> Result<PathBuf, formal_units::Refused> {
        Err(formal_units::Refused {
            message: "no bx".into(),
            unavailable: true,
        })
    };
    let mut kept = Digester::new(fx.root());
    kept.product_lay = Rc::new(no_bx);
    kept.product_store = Some(store.path.clone());
    assert_eq!(
        fm(kept.lanes(&app, &tables, None, true).expect("the lanes")),
        listed,
        "a machine with no bx lists the units of a kept product as bx's does"
    );
    for part in ["FM:root.A.A.cfg", "FM:root.B.B.cfg"] {
        assert_eq!(
            kept.digest(&app, part, Some(reader), None)
                .expect("a digest"),
            dg.digest(&app, part, Some(reader), None).expect("a digest"),
            "one input, one key, with bx or without: {part}"
        );
    }
    let later = fx.commit(&[("docs/formal/C.tla", Some("c\n"))], &[]);
    let mut none = Digester::new(fx.root());
    none.product_lay = Rc::new(no_bx);
    none.product_store = Some(store.path.clone());
    assert_eq!(
        fm(none.lanes(&later, &tables, None, true).expect("the lanes")),
        Vec::<String>::new(),
        "a lane whose product cannot be had here has no unit, not one of another key"
    );
    let mut failing = Digester::new(fx.root());
    failing.product_store = None;
    failing.product_lay = Rc::new(
        |_: &Path, _: &str, _: &Path| -> Result<PathBuf, formal_units::Refused> {
            Err(formal_units::Refused {
                message: "the judge failed".into(),
                unavailable: false,
            })
        },
    );
    assert!(
        matches!(
            failing.lanes(&later, &tables, None, true),
            Err(Error::Digest(_))
        ),
        "a product that cannot be made refuses the tree a verdict is asked of"
    );
    assert_eq!(
        fm(failing
            .lanes(&later, &tables, None, false)
            .expect("the lanes")),
        Vec::<String>::new(),
        "and has no unit at a tree only compared"
    );
}

/// The planner and the hosted workflows: what every lane runs through, and what none reads but a
/// lane that names them. The fixture's code outside the functions holds a pattern that spells the
/// workflows' directory, as run-ci.sh's annotation of a hosted red does.
#[test]
fn digest_a_workflow_or_the_planners_unreached_code_moves_no_lane_that_does_not_read_it() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let planner = "import argparse\n\nimport plan_lib\n\n\ndef main():\n    ap = argparse.ArgumentParser()\n    ap.add_argument(\"--layer\")\n    ap.add_argument(\"--part\")\n    ap.add_argument(\"--selftest\", action=\"store_true\")\n    args = ap.parse_args()\n    if args.selftest:\n        import plan_cases\n        return plan_cases.CASES\n    plan_lib.hosted(\".github/workflows/ci.yml\")\n    return 0\n\n\nif __name__ == \"__main__\":\n    raise SystemExit(main())\n";
    let plan_lib = "def hosted(path):\n    return open(path).read()\n\n\ndef census():\n    import plan_census\n    return plan_census.ROWS\n";
    let annotation =
        r#"[[ "${GITHUB_ACTIONS:-}" == "true" ]] && grep -aE '^\.github/workflows/[^ ]+: ' "$LOG""#;
    let runci = RUNCI_FIXTURE
        .replace(
            "run_layer C layer_c_app",
            "layer_k_workflows() {\n    actionlint .github/workflows/ci.yml || return 1\n}\nrun_layer K layer_k_workflows || overall=1\nrun_layer C layer_c_app",
        )
        .replace("exit \"$overall\"", &format!("{annotation}\nexit \"$overall\""));
    assert!(
        runci.contains(r"'^\.github/workflows/") && runci.contains("run_layer K layer_k_workflows"),
        "the workflow fixture's code outside the functions spells the workflows' directory in a pattern"
    );
    let ci = format!("{CI_FIXTURE}      - run: bash scripts/run-ci.sh --layer K\n");
    let decl = format!(
        "{DECL_FIXTURE}\n[[lane]]\nid = \"K\"\nfn = \"layer_k_workflows\"\nclass = \"D\"\n"
    );
    let mut files = fixture();
    for (path, text) in files.iter_mut() {
        if path == RUNCI {
            *text = runci.clone();
        } else if path == lane_decl::DECL_PATH {
            *text = decl.clone();
        } else if path == WORKFLOW {
            *text = ci.clone();
        }
    }
    for (path, text) in [
        (PLANNER, planner),
        (".github/workflows/platform.yml", "on: push\n"),
        ("scripts/lib/plan_lib.py", plan_lib),
        ("scripts/lib/plan_cases.py", "CASES = 1\n"),
        ("scripts/lib/plan_census.py", "ROWS = 1\n"),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&first_files, &links);
    let other_workflow = fx.commit(
        &[(
            ".github/workflows/platform.yml",
            Some("on: push\nname: moved\n"),
        )],
        &[],
    );
    let named_ci = format!("name: fixture\n{ci}");
    let same_env = fx.commit(&[(WORKFLOW, Some(named_ci.as_str()))], &[]);
    let unreached = fx.commit(
        &[
            ("scripts/lib/plan_cases.py", Some("CASES = 2\n")),
            ("scripts/lib/plan_census.py", Some("ROWS = 2\n")),
        ],
        &[],
    );
    let read_one = plan_lib.replace("open(path).read()", "open(path).read(1)");
    let reached = fx.commit(&[("scripts/lib/plan_lib.py", Some(read_one.as_str()))], &[]);
    let aside_lib = format!(
        "def added():\n    return 2\n\n\n{}",
        read_one.replace("return plan_census.ROWS", "return plan_census.ROWS + 1")
    );
    let aside_planner = planner.replace("return plan_cases.CASES", "return plan_cases.CASES + 1");
    let aside = fx.commit(
        &[
            ("scripts/lib/plan_lib.py", Some(aside_lib.as_str())),
            (PLANNER, Some(aside_planner.as_str())),
        ],
        &[],
    );
    let signed_lib = aside_lib.replace("def hosted(path):", "def hosted(path, n=1):");
    let signed = fx.commit(
        &[("scripts/lib/plan_lib.py", Some(signed_lib.as_str()))],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let transparent = ["A", "B", "C", "G", "K", "R", "W"];
    let mut movers = |before: &str, after: &str| -> Vec<&'static str> {
        transparent
            .iter()
            .copied()
            .filter(|lane| {
                dg.digest(before, lane, Some(reader), None)
                    .expect("a digest")
                    != dg
                        .digest(after, lane, Some(reader), None)
                        .expect("a digest")
            })
            .collect()
    };
    let (by_platform, by_ci, by_unreached, by_reached, by_aside, by_signed) = (
        movers(&first, &other_workflow),
        movers(&other_workflow, &same_env),
        movers(&same_env, &unreached),
        movers(&unreached, &reached),
        movers(&reached, &aside),
        movers(&aside, &signed),
    );
    assert_eq!(
        by_platform,
        Vec::<&str>::new(),
        "a workflow no lane reads moves no lane"
    );
    assert_eq!(
        by_ci,
        ["K"],
        "an edit of the hosted workflow that leaves every lane's hosted env moves only the lane that reads it"
    );
    assert_eq!(
        by_unreached,
        Vec::<&str>::new(),
        "a module only another mode or an uncalled definition of the planner imports moves no lane"
    );
    // Red if the planner leaves the key: the code that runs every unit would move no lane.
    assert_eq!(
        by_reached, transparent,
        "the planner's code a unit runs moves every lane"
    );
    // Red if a module the planner reaches is keyed by its blob again: every edit of it, a
    // definition no unit calls included, would move every lane.
    assert_eq!(
        by_aside,
        Vec::<&str>::new(),
        "an edit of a definition no unit reaches, in a module or the planner it reaches, moves no lane"
    );
    // Red if a reached definition's signature leaves the key: what it takes is what it does.
    assert_eq!(
        by_signed, transparent,
        "the signature of a definition a unit reaches moves every lane"
    );
    let mut dg = Digester::new(fx.root());
    let held = dg
        .record(&first, "C", Some(reader), None)
        .expect("a record");
    // Red if a name that follows a backslash in a quoted pattern is read as a path again.
    assert!(
        !files_of(&held).iter().any(|f| f.starts_with(".github/")),
        "a lane that reads no workflow holds none: {:?}",
        files_of(&held)
    );
    let scripts: Vec<String> = match held.get("spec").and_then(|s| s.get("scripts")) {
        Some(J::List(items)) => items
            .iter()
            .map(|f| py::py_str(if let J::List(v) = f { v.first() } else { None }))
            .collect(),
        _ => vec![],
    };
    // Red if the planner's import closure is read whole, or its --selftest branch is entered.
    assert!(
        scripts.iter().any(|p| p == PLANNER)
            && scripts.iter().any(|p| p == "scripts/lib/plan_lib.py")
            && !scripts
                .iter()
                .any(|p| p == "scripts/lib/plan_cases.py" || p == "scripts/lib/plan_census.py"),
        "a lane's key holds the planner's code its unit reaches and no other: {scripts:?}"
    );
}

/// Turned red by a reader that reads a message naming a script as running it (every lane of a
/// function that says which module it needs would read that module's inputs), or by one that
/// stops naming a path a command reads, runs or prints to what may run it.
#[test]
fn digest_a_path_an_echo_only_prints_is_no_name_and_one_a_command_takes_is() {
    let printed = [
        r#"echo "Layer X FAIL: python3 not on PATH (needed by scripts/lib/x.py)" >&2"#,
        r#"if ! ok; then echo "see scripts/lib/x.py"; fi"#,
        r"true && printf '%s\n' scripts/lib/x.py",
        "(cd crates && echo scripts/lib/x.py)",
    ];
    for text in printed {
        let at = text.find("scripts/").expect("the name");
        assert!(
            crate::pyrefs::said(text)[at],
            "a path an echo or a printf only prints is no name: {text}"
        );
    }
    let taken = [
        "cat scripts/lib/x.txt",
        r#"grep -q y "scripts/lib/x.txt""#,
        "echo scripts/lib/x.sh | bash",
        r#"bash "$(echo scripts/lib/x.sh)""#,
        "printf -v run %s scripts/lib/x.sh",
        "echo y > scripts/lib/x.txt",
        "x=\"$(\n  echo scripts/lib/x.sh\n)\"",
        "echo `echo scripts/lib/x.sh`",
        "python3 scripts/lib/x.py --echo",
    ];
    for text in taken {
        let at = text.find("scripts/").expect("the name");
        assert!(
            !crate::pyrefs::said(text)[at],
            "a path a command reads, runs or prints to what may run it is a name: {text}"
        );
    }
}

/// Turned red by a reader that reads a word the shell matches against a string as a path it opens
/// (`${e##*/}` read as a glob names the whole tree), or by a mask that reaches past the pattern.
#[test]
fn digest_a_pattern_the_shell_matches_is_no_name_and_what_it_opens_is() {
    let patterns = [
        (r#"n="${entry##*/}""#, "*"),
        (r#"x="${f%/scripts/lib/x.py}""#, "scripts/"),
        (r#"y="${f//scripts\/lib/x}""#, "scripts"),
        (r#"[[ "$f" == scripts/lib/* ]] && go"#, "scripts/"),
        ("[[ $f != */scripts/x.sh || -z $g ]]", "*"),
        (
            "case \"$f\" in\n  scripts/lib/x.py|*.sh) go ;;\n  (*) ;;\nesac",
            "scripts/",
        ),
        (
            "case \"$f\" in\n  a) go ;;\n  scripts/lib/x.py) go ;;\nesac",
            "scripts/",
        ),
    ];
    for (text, at) in patterns {
        let at = text.find(at).expect("the name");
        assert!(
            crate::pyrefs::matched(text)[at],
            "a pattern or a string the shell matches against is no name: {text}"
        );
    }
    let opened = [
        r#"cat "${ROOT}/scripts/lib/x.txt""#,
        r#"bash "${X:-scripts/lib/x.sh}""#,
        "[[ -f scripts/lib/x.txt ]]",
        r#"[[ $x == "$(cat scripts/lib/x.txt)" ]]"#,
        "[[ $x == y ]] && bash scripts/lib/x.sh",
        "case \"$(cat scripts/lib/x.txt)\" in\n  a) go ;;\nesac",
        "case \"$f\" in\n  a) bash scripts/lib/x.sh ;;\nesac",
        "case \"$f\" in\n  a) go ;;\nesac\nbash scripts/lib/x.sh",
    ];
    for text in opened {
        let at = text.find("scripts/").expect("the name");
        assert!(
            !crate::pyrefs::matched(text)[at],
            "a path a command opens beside a pattern is a name: {text}"
        );
    }
    let (fx, first) = first_commit();
    let mut dg = Digester::new(fx.root());
    let ctx = dg.context(&first, None).expect("a context");
    let named = dg.names_in(
        &ctx.base,
        "for e in \"$base\"/*/; do\n    n=\"${e##*/}\"\ndone\n[[ \"$f\" == crates/core/* ]] && true\ncase \"$f\" in\n  crates/app/*) true ;;\nesac\ncat crates/core/Cargo.toml\n",
        "scripts",
        "shell",
        &None,
        &None,
        false,
    );
    assert_eq!(
        (
            named.files.iter().cloned().collect::<Vec<_>>(),
            named.scripts.len(),
            named.dirs.len()
        ),
        (vec!["crates/core/Cargo.toml".to_string()], 0, 0),
        "a shell text names what it opens and none of the patterns it matches"
    );
}

/// A script that finds the tree from where its file is: what a variable bound so holds is that
/// directory, and a `..` after the variable climbs from there. Turned red by a reader that reads a
/// word under a variable from the file's directory again (`$SCRIPT_DIR/..` is then the directory
/// scripts, and a lane that runs the script reads every file under it), or by one that keeps a
/// directory for a variable the text also binds another way.
#[test]
fn digest_a_word_under_a_variable_is_read_from_where_the_variable_points() {
    let locate = concat!(
        "SCRIPT_DIR=\"$(cd \"$(dirname \"${BASH_SOURCE[0]}\")\" && pwd)\"\n",
        "REPO_ROOT=\"$(cd \"$SCRIPT_DIR/..\" && pwd)\"\n",
        "python3 \"$SCRIPT_DIR/lib/x.py\"\n",
        "cat \"${REPO_ROOT}/deploy/t.json\" lib/y.txt \"$OTHER/../crates/a.rs\"\n",
        "ls \"$REPO_ROOT/deploy\"\n",
    );
    let dirs = located(locate, "scripts");
    assert_eq!(
        dirs,
        BTreeMap::from([
            ("REPO_ROOT".to_string(), ".".to_string()),
            ("SCRIPT_DIR".to_string(), "scripts".to_string()),
        ]),
        "a variable bound to where its file is, or climbed to from it, holds that directory"
    );
    let paths = shell_paths(locate, "scripts", &|_| true);
    assert!(
        !paths.contains("scripts")
            && ["scripts/lib/x.py", "deploy/t.json", "crates/a.rs"]
                .iter()
                .all(|p| paths.contains(*p)),
        "a word under a located variable names the path from its directory, and its `..` none: {paths:?}"
    );
    // CONTROL: a literal path of the script is still read from the directory of its file, and one
    // segment after a variable names no directory, as one literal segment names none.
    assert!(
        paths.contains("scripts/lib/y.txt") && !paths.contains("deploy"),
        "a literal path of a script is read from its directory, one segment after a variable none: {paths:?}"
    );
    let rebound = format!("{locate}SCRIPT_DIR=elsewhere\n");
    let paths = shell_paths(&rebound, "scripts", &|_| true);
    assert!(
        located(&rebound, "scripts").is_empty()
            && !paths.contains("scripts/lib/x.py")
            && !paths.contains("scripts")
            && paths.contains("lib/x.py")
            && paths.contains("deploy/t.json"),
        "a variable bound another way too, and one bound from it, hold no directory: {paths:?}"
    );
}

/// A variable two located lines bind to different directories, one a climb leaves the tree by,
/// and one bound from a variable no located line binds, hold no directory: each word under them
/// is read as its tails. Turned red by a reader that keeps the last of two directories or climbs
/// above the root; the variable bound from one no line binds is held off twice (its bind and the
/// loop over the variables it is bound from).
#[test]
fn digest_a_variable_of_no_one_directory_holds_none() {
    let unknown = concat!(
        "TWICE=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n",
        "TWICE=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n",
        "ABOVE=\"$(cd \"$(dirname \"$0\")/../..\" && pwd)\"\n",
        "FROM=\"$(cd \"$UNSET/lib\" && pwd)\"\n",
        "cat \"$TWICE/lib/a.txt\" \"$ABOVE/lib/b.txt\" \"$FROM/c/d.txt\"\n",
    );
    assert!(
        located(unknown, "scripts").is_empty(),
        "no variable of the text holds one directory: {:?}",
        located(unknown, "scripts")
    );
    let paths = shell_paths(unknown, "scripts", &|_| true);
    assert!(
        ["lib/a.txt", "lib/b.txt", "c/d.txt"]
            .iter()
            .all(|p| paths.contains(*p))
            && !["scripts/lib/a.txt", "scripts/lib/c/d.txt", "lib/c/d.txt"]
                .iter()
                .any(|p| paths.contains(*p)),
        "a word under a variable of no one directory is read as its tails: {paths:?}"
    );
}

#[test]
fn digest_a_name_after_a_backslash_in_a_string_names_no_file() {
    let quoted = r"grep -aE '^\.github/workflows/' log";
    let bare = r"ls \.github/workflows";
    assert!(
        crate::pyrefs::escaped(quoted, quoted.find(".github").expect("the name"), true),
        "a name after a backslash in a quoted pattern names no file"
    );
    assert!(
        !crate::pyrefs::escaped(bare, bare.find(".github").expect("the name"), true),
        "an unquoted backslash is removed and leaves the name"
    );
    let refs = crate::pyrefs::python_refs(
        "import re\n\nP = re.compile(r\"^\\.github/workflows/\")\nQ = \".github/workflows\"\n",
        None,
        None,
    )
    .expect("python");
    let named: Vec<&str> = refs
        .found
        .iter()
        .map(|(f, _)| f.as_str())
        .filter(|f| f.starts_with(".github"))
        .collect();
    assert_eq!(
        named,
        [".github/workflows"],
        "a python pattern names no file and a plain string does"
    );
}

/// A package a lane builds only as a dependency: its tests, benches and examples, its test-only
/// modules and its test-only items are no input of the lane, unless a file the lane compiles
/// names one; a lane that builds the package's own tests reads them all.
#[test]
fn digest_a_dependencys_test_code_moves_no_lane_that_builds_it_as_a_dependency() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let lib = "pub fn f() {}\n\n#[cfg(test)]\nmod unit;\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() {\n        super::f();\n    }\n}\n";
    let uses = "#[path = \"../../core/tests/support.rs\"]\nmod support;\n";
    let mut files = fixture();
    files.retain(|(p, _)| p != "crates/core/src/lib.rs");
    for (path, text) in [
        ("crates/core/src/lib.rs", lib),
        ("crates/core/src/unit.rs", "#[test]\nfn u() {}\n"),
        (
            "crates/core/tests/it.rs",
            "#[test]\nfn it() {\n    core::f();\n}\n",
        ),
        ("crates/core/tests/support.rs", "pub fn s() {}\n"),
        ("crates/app/tests/uses.rs", uses),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&first_files, &links);
    let tested = lib.replace("super::f();", "super::f();\n        super::f();");
    let coded = tested.replace("pub fn f() {}", "pub fn f() {\n}");
    let moved_uses = format!("{uses}// moved\n");
    let steps = [
        ("crates/core/src/lib.rs", tested.as_str()),
        ("crates/core/src/unit.rs", "#[test]\nfn u() {\n}\n"),
        ("crates/core/tests/it.rs", "#[test]\nfn it() {}\n"),
        ("crates/core/tests/support.rs", "pub fn s() {\n}\n"),
        ("crates/core/src/lib.rs", coded.as_str()),
        ("crates/app/tests/uses.rs", moved_uses.as_str()),
    ];
    let mut revs = vec![first.clone()];
    for (path, text) in steps {
        revs.push(fx.commit(&[(path, Some(text))], &[]));
    }
    let mut dg = Digester::new(fx.root());
    let mut movers = |before: &str, after: &str| -> Vec<&'static str> {
        ["C", "W"]
            .into_iter()
            .filter(|lane| {
                dg.digest(before, lane, Some(reader), None)
                    .expect("a digest")
                    != dg
                        .digest(after, lane, Some(reader), None)
                        .expect("a digest")
            })
            .collect()
    };
    let moved: Vec<Vec<&str>> = revs.windows(2).map(|w| movers(&w[0], &w[1])).collect();
    // Red if a dependency's test module, test-only module file or tests directory is read again.
    assert_eq!(
        moved[..3],
        [vec!["W"], vec!["W"], vec!["W"]],
        "a dependency's test code moves only the lane that builds its tests"
    );
    // Red if a file a root's test names by #[path] is left out with its directory.
    assert_eq!(
        moved[3],
        ["C", "W"],
        "a dependency's test file a root names moves its lane"
    );
    assert_eq!(
        moved[4],
        ["C", "W"],
        "a dependency's code moves every lane that builds it"
    );
    assert_eq!(moved[5], ["C", "W"], "a root's test code moves its lane");
    let mut dg = Digester::new(fx.root());
    let rows = |rec: &J| -> Vec<Vec<String>> {
        match rec.get("inputs").and_then(|i| i.get("files")) {
            Some(J::List(items)) => items
                .iter()
                .map(|f| match f {
                    J::List(v) => v.iter().map(|x| py::py_str(Some(x))).collect(),
                    _ => vec![],
                })
                .collect(),
            _ => vec![],
        }
    };
    let held = rows(
        &dg.record(&first, "C", Some(reader), None)
            .expect("a record"),
    );
    let whole = rows(
        &dg.record(&first, "W", Some(reader), None)
            .expect("a record"),
    );
    let row = |rows: &[Vec<String>], path: &str| rows.iter().find(|r| r[0] == path).cloned();
    assert!(
        row(&held, "crates/core/src/lib.rs")
            .is_some_and(|r| r[2].starts_with(lane_graph::TEST_FREE)),
        "a dependency's source is listed without its test items: {held:?}"
    );
    assert!(
        row(&held, "crates/core/src/unit.rs").is_none()
            && row(&held, "crates/core/tests/it.rs").is_none(),
        "a dependency's test-only module and test target are no input: {held:?}"
    );
    assert!(
        row(&whole, "crates/core/src/lib.rs")
            .is_some_and(|r| !r[2].starts_with(lane_graph::TEST_FREE))
            && row(&whole, "crates/core/src/unit.rs").is_some(),
        "a package whose tests the lane builds is read whole: {whole:?}"
    );
}

/// The acceptance case of a change to test code alone, made on this checkout's commit: a line
/// added inside the `#[cfg(test)] mod tests` of one source of each of five crates (the first of
/// its sources, by path, that has one). The change selects no opaque unit, each unit it selects
/// moves only through those sources, and a unit of static gates does not move. The case makes
/// its change from the tree it reads, so it holds whatever commit is checked out. It reads every
/// lane of the tree twice, so it runs by name in a release build:
/// `cargo test --release -p wz-plan digest_a_test_only_change -- --ignored`.
#[test]
#[ignore = "reads every lane of this repository twice"]
fn digest_a_test_only_change_of_this_repository_moves_only_through_the_sources_it_changed() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let raw = |args: &[&str], index: Option<&Path>, input: Option<&[u8]>| -> Option<Vec<u8>> {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&root).args(args);
        if let Some(index) = index {
            cmd.env("GIT_INDEX_FILE", index)
                .env("GIT_AUTHOR_NAME", "wz-plan")
                .env("GIT_AUTHOR_EMAIL", "wz-plan@invalid")
                .env("GIT_COMMITTER_NAME", "wz-plan")
                .env("GIT_COMMITTER_EMAIL", "wz-plan@invalid");
        }
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let mut child = cmd.spawn().ok()?;
        if let Some(input) = input {
            use std::io::Write;
            child.stdin.take()?.write_all(input).ok()?;
        }
        drop(child.stdin.take());
        let out = child.wait_with_output().ok()?;
        out.status.success().then_some(out.stdout)
    };
    let git = |args: &[&str], index: Option<&Path>, input: Option<&[u8]>| {
        raw(args, index, input).map(|o| String::from_utf8_lossy(&o).trim().to_string())
    };
    let subject = "digest_a_test_only_change_of_this_repository";
    let Some(base) = git(
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
        None,
        None,
    ) else {
        eprintln!("this checkout has no commit: the case is not read here");
        return;
    };
    let fail = |text: String| -> ! { wz_corpus::hold::failed("wz-plan", subject, &text) };
    // The line goes right after the module's opening line, inside code a test build alone has.
    let opening = "#[cfg(test)]\nmod tests {\n";
    let mut changed: Vec<String> = Vec::new();
    let index = std::env::temp_dir().join(format!("wz-plan-accept-{}.index", std::process::id()));
    let mut staged = git(&["read-tree", &base], Some(&index), None).is_some();
    for krate in [
        "wz-capi-coop",
        "wz-runtime-coop",
        "wz-session-lwip",
        "wz-session-mcu",
        "wz-switchboard-example",
    ] {
        let listed = git(
            &[
                "ls-tree",
                "-r",
                "--name-only",
                &base,
                "--",
                &format!("crates/{krate}/src"),
            ],
            None,
            None,
        )
        .unwrap_or_default();
        let mut sources: Vec<&str> = listed.lines().filter(|p| p.ends_with(".rs")).collect();
        sources.sort_unstable();
        let found = sources.into_iter().find_map(|path| {
            let text = raw(&["show", &format!("{base}:{path}")], None, None)?;
            let text = String::from_utf8(text).ok()?;
            let at = text.find(opening)? + opening.len();
            Some((
                path.to_string(),
                format!("{}    // a test-only line\n{}", &text[..at], &text[at..]),
            ))
        });
        let Some((path, text)) = found else {
            fail(format!(
                "crates/{krate}/src has no source with `#[cfg(test)] mod tests` at {base}"
            ));
        };
        staged = staged
            && git(
                &["hash-object", "-w", "--stdin"],
                None,
                Some(text.as_bytes()),
            )
            .and_then(|oid| {
                git(
                    &[
                        "update-index",
                        "--cacheinfo",
                        &format!("100644,{oid},{path}"),
                    ],
                    Some(&index),
                    None,
                )
            })
            .is_some();
        changed.push(path);
    }
    let head = staged
        .then(|| git(&["write-tree"], Some(&index), None))
        .flatten()
        .and_then(|tree| {
            git(
                &["commit-tree", &tree, "-p", &base, "-m", "accept"],
                Some(&index),
                None,
            )
        });
    let _ = std::fs::remove_file(&index);
    let head = head.unwrap_or_else(|| {
        fail(format!(
            "a line added to the tests of {changed:?} could not be committed on {base}"
        ))
    });
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let spent = crate::digest::Spent::default();
    let counted = spent.clone();
    let read = wz_corpus::hold::within(ACCEPTANCE_LIMIT, move || {
        let reading = |_: Option<&str>| machine.clone();
        let reader: EnvReader = &reading;
        let mut dg = Digester::new(&root);
        dg.spent = counted;
        let units = dg
            .lanes(&head, &Tables::default(), None, true)
            .expect("the units of the changed tree");
        let selected = dg
            .select(&base, &head, Some(reader), &Tables::default())
            .expect("a selection");
        let mut wrong = vec![];
        for id in &selected {
            let why = dg
                .explain(&base, &head, id, Some(reader))
                .expect("an explanation");
            // That the dispatch script is an input whole says what the unit reads, not what moved:
            // a change of the script would be a file changed. So does an opaque unit's reading of
            // the whole tree, when what makes it opaque is a lane of the dispatch script it runs,
            // which no reading of the tree bounds; any other reason is a finding.
            let whole = format!("  {RUNCI} is an input whole: ");
            let runs_a_lane = |l: &str| {
                (l.starts_with("  opaque at ") || l.starts_with("  opaque (")) && {
                    let reasons = l.split_once("): ").map_or("", |(_, rest)| rest);
                    reasons
                        .split("; ")
                        .all(|r| r.ends_with("runs another lane of run-ci.sh"))
                }
            };
            let moved: Vec<&str> = why
                .lines()
                .skip(1)
                .filter(|l| !l.starts_with(&whole) && !l.starts_with("    ") && !runs_a_lane(l))
                .collect();
            let through = moved.iter().all(|l| {
                l.starts_with("  files changed (") && {
                    let named = l.split_once("): ").map_or("", |(_, rest)| rest);
                    named.split(", ").all(|p| changed.iter().any(|c| c == p))
                }
            });
            if moved.is_empty() || !through {
                wrong.push(why);
            }
        }
        (selected, units.len(), wrong)
    });
    let ((selected, units, wrong), took) = read.unwrap_or_else(|took| {
        wz_corpus::hold::failed(
            "wz-plan",
            subject,
            &format!(
                "still going after {:.1}s, past its limit of {ACCEPTANCE_LIMIT:?}; it is left running; spent so far: {}",
                took.as_secs_f64(),
                spent.line()
            ),
        )
    });
    wz_corpus::hold::note(&format!(
        "wz-plan hold {subject}: {} of {units} unit(s) selected in {:.1}s of a limit of {ACCEPTANCE_LIMIT:?}; spent: {}",
        selected.len(),
        took.as_secs_f64(),
        spent.line()
    ));
    if selected.iter().any(|id| id == "C0:python_floor_lint") {
        wz_corpus::hold::failed(
            "wz-plan",
            subject,
            &format!("a unit of static gates moved: {selected:?}"),
        );
    }
    if !wrong.is_empty() {
        wz_corpus::hold::failed(
            "wz-plan",
            subject,
            &format!(
                "{} of {} selected unit(s) move for another reason than the changed sources; the first:\n{}",
                wrong.len(),
                selected.len(),
                wrong.iter().take(3).cloned().collect::<Vec<_>>().join("\n")
            ),
        );
    }
}

/// How long the acceptance case over this repository may read before it fails and is left
/// running, so a reading that never ends cannot take the run's other findings with it
/// (`wz_corpus::hold`). In a release build it read 474 units in 162 s to 181 s, as the steps it
/// prints (`Digester::spent`) say: the planner's listers, which build the gates in a copy of the
/// tree, took 65 s to 91 s of it, the test-free views of the 156 sets of builds 37 s, and the
/// walks of 918 analyses, which read each text of a tree once, 28 s to 31 s; of the walks, the
/// reach of the 599 to 661 runs of python scripts took 14 s to 17 s and their options 1 s.
/// Twelve minutes is four times that, room for a machine shared with other runs, which has run
/// it at half that speed. A debug build takes three to four times as long (591 s on a lightly
/// loaded machine), too near the limit to judge: the case is read in a release build. It is under
/// the fifteen minutes a run on a machine of the fleet may hold it alone (`alone_quiet_within`
/// in bx.toml).
const ACCEPTANCE_LIMIT: std::time::Duration = std::time::Duration::from_secs(720);

/// The fixture's first commit, read by a new digester.
fn first_commit() -> (Fixture, String) {
    let fixture = fixture();
    let fx = Fixture::new();
    let files: Vec<(&str, Option<&str>)> = fixture
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&files, &links);
    (fx, first)
}

#[test]
fn digest_plan_for_paths_adds_a_line_and_selects_as_select_does() {
    let (fx, first) = first_commit();
    let tables = empty_tables();
    let mut dg = Digester::new(fx.root());
    let tree_of =
        |c: &str| git_line(fx.root(), &["rev-parse", &format!("{c}^{{tree}}")]).expect("a tree");
    let paths = vec!["docs/notes/a.md".to_string()];
    // Made before the scope: a fixture commit made inside it would be the scope's.
    let noted = fx.commit(&[("docs/notes/a.md", Some("a\n\n"))], &[]);
    let loose = || git_line(fx.root(), &["count-objects"]).expect("count-objects");
    let held = loose();
    // Red if a changed commit is made where no scope keeps it out of the repository.
    match dg.paths_commit(&first, &paths, None) {
        Err(Error::Uncaught(m)) => assert!(m.contains("scratch_objects scope"), "{m}"),
        other => panic!("a changed commit was made outside a scope: {other:?}"),
    }
    let scope = ScratchObjects::open(fx.root()).expect("a scope");
    let (base, changed) = dg
        .paths_commit(&first, &paths, None)
        .expect("a changed commit");
    // Red if the commit holds the time it was written: the next plan would find no analysis.
    assert_eq!(
        dg.paths_commit(&first, &paths, None).expect("again").1,
        changed
    );
    // Red if the change is not a line added to the path alone, or is made on another commit.
    assert_eq!(
        (base.as_str(), tree_of(&changed)),
        (first.as_str(), tree_of(&noted))
    );
    drop(scope);
    let gone = git(fx.root(), &["cat-file", "-e", &changed]);
    // Red if the changed commit outlives its scope or reached the repository's objects.
    assert!(gone.is_err(), "{changed} is still in the repository");
    assert_eq!(loose(), held);
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let (moved, total) = dg
        .plan_for_paths(&first, &paths, None, &tables)
        .expect("a plan");
    // Red if the plan leaves the commit it made in the repository.
    assert_eq!(loose(), held);
    // Red if the plan is not `select` over the same two trees, or counts another tree's units.
    assert_eq!(
        moved,
        dg.select(&first, &noted, Some(reader), &tables)
            .expect("a selection")
    );
    assert_eq!(
        total,
        dg.lanes(&noted, &tables, None, true).expect("units").len()
    );
    // Red if the lane that declares the notes stays, or one that builds a crate moves.
    assert!(
        moved.iter().any(|id| id == "G") && !moved.iter().any(|id| id == "B"),
        "{moved:?}"
    );
}

#[test]
fn digest_digests_gives_each_unit_its_digest_in_the_order_of_the_units() {
    let (fx, first) = first_commit();
    let tables = empty_tables();
    let mut dg = Digester::new(fx.root());
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let listed = dg
        .digests(&first, Some(reader), &tables)
        .expect("the digests");
    let units = ids(&dg.lanes(&first, &tables, None, true).expect("units"));
    let each: Vec<(String, String)> = units
        .iter()
        .map(|id| {
            let value = dg.digest(&first, id, Some(reader), None).expect("a digest");
            (id.clone(), value)
        })
        .collect();
    // Red if `digests` leaves a unit out, orders it apart from G(t), or gives it another digest
    // than `digest`: the parity with the Python would compare other digests than the plan's.
    assert_eq!(listed, each);
    let distinct: BTreeSet<&String> = listed.iter().map(|(_, value)| value).collect();
    assert!(distinct.len() > 1, "{listed:?}");
}

#[test]
fn digest_plan_for_paths_takes_a_source_and_refuses_a_bare_submodule() {
    let (fx, first) = first_commit();
    let dg = Digester::new(fx.root());
    let tree_of =
        |c: &str| git_line(fx.root(), &["rev-parse", &format!("{c}^{{tree}}")]).expect("a tree");
    let noted = fx.commit(&[("docs/notes/a.md", Some("a\n\n"))], &[]);
    let removed = fx.commit(&[("docs/other.md", None)], &[]);
    let _scope = ScratchObjects::open(fx.root()).expect("a scope");
    let restored = dg
        .paths_commit(&noted, &["docs/notes/a.md".to_string()], Some(&first))
        .expect("a commit");
    // Red if a path does not take its content at the source.
    assert_eq!(tree_of(&restored.1), tree_of(&first));
    let gone = dg
        .paths_commit(&noted, &["docs/other.md".to_string()], Some(&removed))
        .expect("a commit");
    // Red if a path the source does not have is kept.
    assert_eq!(tree_of(&gone.1), tree_of(&removed));
    // Red if a submodule is given a line, which no pin can hold.
    match dg.paths_commit(&first, &["vendor/sub".to_string()], None) {
        Err(Error::Digest(m)) => assert!(m.contains("is a submodule"), "{m}"),
        other => panic!("a submodule without a source was planned: {other:?}"),
    }
}

#[test]
fn digest_the_selection_guard_holds_a_unit_and_wants_tests() {
    let (fx, first) = first_commit();
    let tables = empty_tables();
    let mut dg = Digester::new(fx.root());
    let ctx = dg.context(&first, None).expect("a context");
    let guarded: Vec<(usize, String)> = [
        ("crates/core/src", &["G"][..]),
        ("crates/core/src", &["G", "B"][..]),
        ("crates/none", &["G"][..]),
    ]
    .iter()
    .map(|(dir, unmoved)| {
        let mut said: Vec<u8> = Vec::new();
        let found =
            guard_selection(&mut dg, &ctx, dir, unmoved, &tables, &mut said).expect("a guard");
        (found, String::from_utf8(said).expect("text"))
    })
    .collect();
    // Red if the guard finds nothing where a unit it holds unmoved moves or there is no source to
    // change, finds something where a lane builds the sources and the units stay, or stops
    // explaining a unit it finds moved.
    assert_eq!(
        guarded.iter().map(|(n, _)| *n).collect::<Vec<_>>(),
        vec![0, 1, 1],
        "{guarded:?}"
    );
    assert!(
        guarded[1]
            .1
            .contains("moves B, which reads no Rust source:\nB: selected")
            && !guarded[1].1.contains("moves G")
            && guarded[2].1.contains("has none"),
        "{guarded:?}"
    );
}

#[test]
fn digest_origin_names_the_innermost_directory_and_the_reading_that_named_it() {
    let reading = |text: &str, parent: &str| (text.to_string(), parent.to_string());
    let held_dirs = Analysis {
        runci: J::Dict(vec![("unit".into(), J::s("definitions"))]),
        scripts: IndexMap::new(),
        files: ["crates/a/tests/t.rs", "docs/x.md"]
            .iter()
            .map(|p| p.to_string())
            .collect(),
        links: IndexMap::new(),
        lock: vec![],
        opaque: vec![],
        views: BTreeMap::new(),
        why: Origins {
            named: [
                (
                    "crates".to_string(),
                    vec![reading("scripts/lib/conf.py", "scripts/lib/doc.py")],
                ),
                (String::new(), vec![reading("tools/g.rs", "")]),
            ]
            .into_iter()
            .collect(),
            ..Origins::default()
        },
        via: [
            ("scripts/lib/conf.py", "scripts/lib/other.py"),
            ("scripts/lib/doc.py", RUNCI),
        ]
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect(),
    };
    let no_graph = |_: &str| false;
    // Red if `origin` stops naming the innermost directory that holds a path, or the reading
    // that named it: the importer whose names reached it, not the first text that reached it.
    assert_eq!(
        origin(&held_dirs, "crates/a/tests/t.rs", &no_graph),
        format!("under crates/, named by scripts/lib/conf.py <- scripts/lib/doc.py <- {RUNCI}")
    );
    assert_eq!(
        origin(&held_dirs, "docs/x.md", &no_graph),
        "under the whole tree, named by tools/g.rs"
    );
}

#[test]
fn digest_a_program_is_keyed_by_what_it_reads() {
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let prog = "import subprocess\n\nNOTES = \"docs/notes/a.md\"\nprint(open(NOTES).read())\n\nsubprocess.run([\"cargo\", \"metadata\", \"--no-deps\"], check=True)\n";
    let in_dir = "import subprocess\n\nsubprocess.run([\"cargo\", \"metadata\"], cwd=\"crates/core/src\", check=True)\n";
    let mut files = fixture();
    files.push(("scripts/lib/q.py".into(), prog.into()));
    files.push(("scripts/lib/d.py".into(), in_dir.into()));
    files.push((
        "scripts/lib/e.py".into(),
        "import os\n\nprint(os.environ.get(\"CC\", \"\"))\n".into(),
    ));
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let base = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let ctx = dg.context(&base, None).expect("a context");
    let guard = |dg: &mut Digester, runs: GuardRuns| {
        guard_programs(dg, &ctx, runs, "crates/core/src/inner.rs", Some(reader)).expect("a guard")
    };
    let guarded = |dg: &mut Digester, kept: &[&str]| {
        guard(
            dg,
            GuardRuns {
                kept,
                keyed: &[],
                unkeyed: &[],
            },
        )
    };
    // Red if the guard passes a program a source line moves (one that names the directory the
    // sources are in) or one with no key, or fails one that reads the graph alone.
    let found: Vec<usize> = [
        &["scripts/lib/q.py"][..],
        &["scripts/lib/d.py"],
        &["scripts/lib/build.py"],
        &["scripts/lib/q.py", "scripts/lib/d.py"],
    ]
    .iter()
    .map(|programs| guarded(&mut dg, programs))
    .collect();
    assert_eq!(found, vec![0, 1, 1, 1]);
    let runs = [
        "scripts/lib/e.py",
        "scripts/lib/q.py",
        "scripts/lib/build.py",
    ];
    let unguarded: Vec<usize> = runs
        .iter()
        .map(|run| {
            guard(
                &mut dg,
                GuardRuns {
                    kept: &[],
                    keyed: &[],
                    unkeyed: &[*run],
                },
            )
        })
        .collect();
    // Red if the guard passes a run it holds keyless that has a key, or that has none for
    // another reason than the environment it reads, or fails one that reads the environment.
    assert_eq!(unguarded, vec![0, 1, 1]);
    let keyed: Vec<usize> = [
        "scripts/lib/d.py",
        "scripts/lib/e.py",
        "scripts/lib/build.py",
    ]
    .iter()
    .map(|run| {
        guard(
            &mut dg,
            GuardRuns {
                kept: &[],
                keyed: &[*run],
                unkeyed: &[],
            },
        )
    })
    .collect();
    // Red if the guard finds a keyed run that reads a source, or passes one with no key.
    assert_eq!(keyed, vec![0, 1, 1]);
    let run: Vec<String> = vec!["python3".into(), "scripts/lib/q.py".into()];
    let pd =
        |dg: &mut Digester, rev: &str, path: &str, argv: &[String], cwd: &str, env: &[String]| {
            dg.program_digest(rev, path, argv, cwd, env, Some(reader))
                .expect("a program's key")
        };
    let key = pd(&mut dg, &base, "scripts/lib/q.py", &run, "", &[]);
    let source = fx.commit(
        &[
            ("crates/core/src/inner.rs", Some("pub fn j() {}\n")),
            ("crates/core/src/lib.rs", Some("pub fn k() {}\n")),
        ],
        &[],
    );
    let target = fx.commit(
        &[("crates/core/tests/t.rs", Some("#[test]\nfn t() {}\n"))],
        &[],
    );
    let notes = fx.commit(&[("docs/notes/a.md", Some("b\n"))], &[]);
    let manifest_text = format!(
        "{}\n[features]\nx = []\n",
        lookup(&files, "tool/Cargo.toml")
    );
    let manifest = fx.commit(&[("tool/Cargo.toml", Some(manifest_text.as_str()))], &[]);
    let code_text = format!("{prog}print(1)\n");
    let code = fx.commit(&[("scripts/lib/q.py", Some(code_text.as_str()))], &[]);
    let keys: Vec<Option<String>> = [&source, &notes, &manifest, &code]
        .iter()
        .map(|rev| pd(&mut dg, rev, "scripts/lib/q.py", &run, "", &[]))
        .collect();
    // Red if a source the program does not read moves its key, whatever its graph discovers in it.
    assert!(key.is_some() && keys[0] == key, "{key:?} {keys:?}");
    // Red if a target cargo discovers that was not there leaves the key of a graph reader.
    let discovered = pd(&mut dg, &target, "scripts/lib/q.py", &run, "", &[]);
    assert!(discovered.is_some() && discovered != key);
    // Red if a file it names, a manifest of the graph or its code leaves its key.
    let distinct: BTreeSet<&Option<String>> = keys.iter().collect();
    assert!(
        keys.iter().all(Option::is_some) && distinct.len() == 4,
        "{keys:?}"
    );
    // Red if its words, its variables or its directory are not in its key.
    let mut more = run.clone();
    more.push("--x".into());
    let variants: BTreeSet<Option<String>> = [
        key.clone(),
        pd(&mut dg, &base, "scripts/lib/q.py", &more, "", &[]),
        pd(
            &mut dg,
            &base,
            "scripts/lib/q.py",
            &run,
            "",
            &["A=1".to_string()],
        ),
        pd(&mut dg, &base, "scripts/lib/q.py", &run, "crates", &[]),
    ]
    .into_iter()
    .collect();
    assert_eq!(variants.len(), 4);
    // Red if a program that builds, or a path that is no python program of the tree, has a key.
    let build: Vec<String> = vec!["python3".into(), "scripts/lib/build.py".into()];
    assert_eq!(
        pd(&mut dg, &base, "scripts/lib/build.py", &build, "", &[]),
        None
    );
    assert_eq!(
        pd(&mut dg, &base, "scripts/lib/none.py", &run, "", &[]),
        None
    );
    assert_eq!(pd(&mut dg, &base, "docs/other.md", &run, "", &[]), None);
    let given = |dg: &mut Digester, rev: &str, path: &str, cc: &str| {
        let argv: Vec<String> = vec!["python3".into(), path.into()];
        let env = Env::from([("CC".to_string(), cc.to_string())]);
        dg.given_program_digest(rev, path, &argv, "", &[], &env, Some(reader))
            .expect("a given program's key")
    };
    // Red if a program that reads its environment has no key where all of it is given, or one that
    // does not hold it.
    let reads = given(&mut dg, &base, "scripts/lib/e.py", "cc");
    assert!(reads.is_some());
    assert!(reads != given(&mut dg, &base, "scripts/lib/e.py", "clang"));
    // Red if one that builds has no key there, or one a source its build reads leaves where it was.
    let builds = given(&mut dg, &base, "scripts/lib/build.py", "cc");
    assert!(builds.is_some() && builds == given(&mut dg, &base, "scripts/lib/build.py", "cc"));
    assert!(builds != given(&mut dg, &source, "scripts/lib/build.py", "cc"));
    // Red if a source it does not build moves the key of a program.
    assert_eq!(reads, given(&mut dg, &source, "scripts/lib/e.py", "cc"));
}

#[test]
fn digest_a_program_lists_what_it_reads_as_a_units_inputs() {
    let prog = "import subprocess\n\nNOTES = \"docs/notes/a.md\"\nprint(open(NOTES).read())\n\nsubprocess.run([\"cargo\", \"metadata\", \"--no-deps\"], check=True)\n";
    let in_dir = "import subprocess\n\nsubprocess.run([\"cargo\", \"metadata\"], cwd=\"crates/core/src\", check=True)\n";
    let mut files = fixture();
    files.push(("scripts/lib/q.py".into(), prog.into()));
    files.push(("scripts/lib/d.py".into(), in_dir.into()));
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let base = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let env = Env::from([("PATH".to_string(), "/bin".to_string())]);
    let at_base = dg.context(&base, None).expect("a context");
    let inputs_at = |dg: &mut Digester, ctx: &Ctx, path: &str| {
        let argv: Vec<String> = vec!["python3".into(), path.into()];
        dg.program_inputs(ctx, path, &argv, "", &env)
            .expect("a program's inputs")
    };
    let inputs = |dg: &mut Digester, path: &str| inputs_at(dg, &at_base, path);
    let q = inputs(&mut dg, "scripts/lib/q.py").expect("q.py has inputs");
    // Red if the program, a file it names or a manifest of the graph it reads is not an input, or
    // a source it does not read is one.
    for read in ["scripts/lib/q.py", "docs/notes/a.md", "tool/Cargo.toml"] {
        assert!(q.iter().any(|p| p == read), "{read} not in {q:?}");
    }
    assert!(!q.iter().any(|p| p == "crates/core/src/inner.rs"), "{q:?}");
    let mut sorted = q.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(q, sorted);
    // Red if a directory a program names is not an input by its entries, and its files by their text.
    let d = inputs(&mut dg, "scripts/lib/d.py").expect("d.py has inputs");
    assert!(d.iter().any(|p| p == "crates/core/src/"), "{d:?}");
    assert!(d.iter().any(|p| p == "crates/core/src/inner.rs"), "{d:?}");
    // Red if a path that is no python program of the tree has inputs.
    assert_eq!(inputs(&mut dg, "scripts/lib/none.py"), None);
    assert_eq!(inputs(&mut dg, "docs/other.md"), None);
    // Red if the work tree is read at its commit and not as the disk holds it: a file a change not
    // committed names is an input there, and not at the commit.
    std::fs::write(
        fx.root().join("scripts/lib/d.py"),
        format!("{in_dir}print(open(\"docs/notes/a.md\").read())\n"),
    )
    .expect("a change not committed");
    let worked = dg.work_tree_context().expect("the work tree");
    let d_now = inputs_at(&mut dg, &worked, "scripts/lib/d.py").expect("d.py has inputs");
    assert!(d_now.iter().any(|p| p == "docs/notes/a.md"), "{d_now:?}");
    assert!(!d.iter().any(|p| p == "docs/notes/a.md"), "{d:?}");
}

#[test]
fn digest_a_gate_run_is_keyed_by_the_wrapper_its_build_and_its_ports_declaration() {
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let (fx, _) = first_commit();
    let wrapper = "cd \"$(dirname \"$0\")/..\"\ncargo build --release -q -p support --manifest-path crates/Cargo.toml\n";
    let declared = "pub const READS: Reads = Reads {\n    graph: true,\n    paths: &[\"docs/notes\"],\n    env: &[\"WZ_NOTES\"],\n    outside: &[\"the upstream checkout\"],\n};\n";
    let home = "pub const READS: Reads = Reads {\n    graph: false,\n    paths: &[],\n    env: &[\"HOME\"],\n    outside: &[],\n};\n";
    let port_g = gate_port("g");
    let port_h = gate_port("h");
    let port_e = gate_port("e");
    let port_o = gate_port("o");
    let g_text = format!("pub struct G;\n\n{declared}");
    let e_text = format!("pub struct E;\n\n{home}");
    let o_text = format!(
        "pub struct O;\n\n{}",
        declared.replace("    env: &[\"WZ_NOTES\"],\n", "")
    );
    let gates = fx.commit(
        &[
            (WZ_VERIFY, Some(wrapper)),
            (port_g.as_str(), Some(g_text.as_str())),
            (port_h.as_str(), Some("pub struct H;\n")),
            (port_e.as_str(), Some(e_text.as_str())),
            (port_o.as_str(), Some(o_text.as_str())),
        ],
        &[],
    );
    let mut dg = Digester::new(fx.root());
    let argv = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    let run = argv(&["bash", WZ_VERIFY, "g"]);
    let pd = |dg: &mut Digester, rev: &str, argv: &[String]| {
        dg.program_digest(rev, WZ_VERIFY, argv, "", &[], Some(reader))
            .expect("a gate run's key")
    };
    let key = pd(&mut dg, &gates, &run);
    let manifest = format!(
        "{}\n[features]\ny = []\n",
        lookup(&fixture(), "tool/Cargo.toml")
    );
    let g_moved = format!("pub struct G2;\n\n{declared}");
    let wrapper_moved = format!("{wrapper}true\n");
    let steps: [(&str, &str); 6] = [
        ("crates/core/src/inner.rs", "pub fn m() {}\n"),
        ("docs/notes/a.md", "d\n"),
        ("crates/support/src/lib.rs", "pub fn h() { }\n"),
        ("tool/Cargo.toml", manifest.as_str()),
        (port_g.as_str(), g_moved.as_str()),
        (WZ_VERIFY, wrapper_moved.as_str()),
    ];
    let keys: Vec<Option<String>> = steps
        .iter()
        .map(|(path, text)| {
            let rev = fx.commit(&[(*path, Some(*text))], &[]);
            pd(&mut dg, &rev, &run)
        })
        .collect();
    // Red if a source the gate does not read moves its key, or if a path its port declares, the
    // source of the binary, a manifest of the graph it declares, its port or the wrapper leaves it.
    assert!(key.is_some() && keys[0] == key, "{key:?} {keys:?}");
    assert!(keys.iter().all(Option::is_some), "{keys:?}");
    assert!(keys.windows(2).all(|w| w[0] != w[1]), "{keys:?}");
    // Red if a gate run's words are not in its key.
    let more = pd(&mut dg, &gates, &argv(&["bash", WZ_VERIFY, "g", "--x"]));
    assert!(more.is_some() && more != key);
    // Red if a gate whose port declares nothing, one with no port, a wrapper run naming no gate,
    // a declaration short of the variables it reads or one reading a variable no program's key
    // holds is keyed, or is not said why.
    let none: Vec<Vec<String>> = vec![
        argv(&["bash", WZ_VERIFY, "h"]),
        argv(&["bash", WZ_VERIFY, "none"]),
        argv(&["bash", WZ_VERIFY]),
        argv(&["bash", WZ_VERIFY, "o"]),
        argv(&["bash", WZ_VERIFY, "e"]),
    ];
    let whys: Vec<(Option<String>, Option<String>)> = none
        .iter()
        .map(|a| {
            let got = pd(&mut dg, &gates, a);
            let why = dg
                .unkeyed
                .get(&(WZ_VERIFY.to_string(), a.clone(), String::new()))
                .cloned();
            (got, why)
        })
        .collect();
    assert_eq!(
        whys,
        vec![
            (
                None,
                Some("the port of h declares no READS this reader reads".to_string())
            ),
            (None, Some(format!("no gate none is in {GATE_PORTS}"))),
            (None, Some(format!("it names no gate of {GATE_PORTS}"))),
            (
                None,
                Some("the port of o declares no READS this reader reads".to_string())
            ),
            (
                None,
                Some(format!("{port_e}: reads HOME of the environment"))
            ),
        ]
    );
    let ctx = dg.context(&gates, None).expect("a context");
    let held = |dg: &mut Digester, command: &str| {
        let kept = [command];
        let runs = GuardRuns {
            kept: &kept,
            keyed: &[],
            unkeyed: &[],
        };
        guard_programs(dg, &ctx, runs, "crates/core/src/inner.rs", Some(reader)).expect("a guard")
    };
    // Red if the guard reads a gate's run as a python program, or passes one with no key.
    let found = [
        held(&mut dg, &format!("{WZ_VERIFY} g")),
        held(&mut dg, &format!("{WZ_VERIFY} h")),
    ];
    assert_eq!(found, [0, 1]);
}

#[test]
fn digest_a_gate_selftest_alone_is_keyed_by_its_own_declaration() {
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let (fx, _) = first_commit();
    let wrapper = "cd \"$(dirname \"$0\")/..\"\ncargo build --release -q -p support --manifest-path crates/Cargo.toml\n";
    let declared = "pub const READS: Reads = Reads {\n    graph: true,\n    paths: &[\"docs/notes\"],\n    env: &[\"WZ_NOTES\"],\n    outside: &[\"the upstream checkout\"],\n};\n";
    let own = "\npub const SELFTEST_READS: Reads = Reads {\n    graph: false,\n    paths: &[\"docs/own\"],\n    env: &[],\n    outside: &[],\n};\n";
    let port_s = gate_port("s");
    let port_g = gate_port("g");
    let s_text = format!("pub struct S;\n\n{declared}{own}");
    let g_text = format!("pub struct G;\n\n{declared}");
    let revs = [
        fx.commit(
            &[
                (WZ_VERIFY, Some(wrapper)),
                (port_s.as_str(), Some(s_text.as_str())),
                (port_g.as_str(), Some(g_text.as_str())),
                ("docs/own/f.md", Some("o\n")),
            ],
            &[],
        ),
        fx.commit(&[("docs/notes/a.md", Some("e\n"))], &[]),
        fx.commit(&[("docs/own/f.md", Some("p\n"))], &[]),
    ];
    let mut dg = Digester::new(fx.root());
    let argv = |words: &[&str]| -> Vec<String> { words.iter().map(|w| w.to_string()).collect() };
    let modes = [
        argv(&["bash", WZ_VERIFY, "s", SELFTEST]),
        argv(&["bash", WZ_VERIFY, "s", "--check"]),
        argv(&["bash", WZ_VERIFY, "g", SELFTEST]),
        argv(&["bash", WZ_VERIFY, "s", SELFTEST, "--check"]),
    ];
    let mut moved = Vec::new();
    for run in &modes {
        let keys: Vec<Option<String>> = revs
            .iter()
            .map(|rev| {
                dg.program_digest(rev, WZ_VERIFY, run, "", &[], Some(reader))
                    .expect("a gate run's key")
            })
            .collect();
        assert!(keys.iter().all(Option::is_some), "{run:?} {keys:?}");
        moved.push((keys[0] != keys[1], keys[1] != keys[2]));
    }
    // Red if the selftest alone is keyed by what only the gate's other runs read, or not by what
    // its own declaration names; or if a run of another mode, or a port that declares no
    // selftest of its own, is keyed by the selftest's declaration.
    assert_eq!(
        moved,
        [(false, true), (true, false), (true, false), (true, false)]
    );
    let lines: [(&str, &[(&str, bool)]); 6] = [
        ("bash scripts/wz-verify.sh s --selftest\n", &[("s", true)]),
        (
            "bash \"scripts/wz-verify.sh\" \"s\" \"--selftest\" >/dev/null\n",
            &[("s", true)],
        ),
        (
            "bash scripts/wz-verify.sh s --selftest 2>&1\n",
            &[("s", false)],
        ),
        (
            "bash scripts/wz-verify.sh s --selftest --check; bash scripts/wz-verify.sh g\n",
            &[("s", false), ("g", false)],
        ),
        (
            "x=$(bash scripts/wz-verify.sh s --selftest)\n",
            &[("s", true)],
        ),
        ("bash scripts/wz-verify.sh s \"$mode\"\n", &[("s", false)]),
    ];
    for (line, want) in lines {
        let got: Vec<(String, bool)> = gate_run_re()
            .finditer(line)
            .iter()
            .map(|m| {
                let words: Vec<&str> = m.g(2).split_whitespace().collect();
                (m.g(1).to_string(), selftest_alone(&words))
            })
            .collect();
        let want: Vec<(String, bool)> = want.iter().map(|(g, s)| (g.to_string(), *s)).collect();
        // Red if a shell line's run reads as the selftest alone where a word beside the mode (a
        // redirection's descriptor, another mode, an expansion) may run more, or not where it is.
        assert_eq!(got, want, "{line}");
    }
}

#[test]
fn digest_object_id_is_a_full_lowercase_hex_id() {
    assert!(object_id(&"a".repeat(40)));
    assert!(object_id(&"0123456789abcdef".repeat(4)));
    // Red if a ref name, a short id or an id in capitals is held as naming one commit for good.
    for rev in [
        "HEAD".to_string(),
        "main".to_string(),
        "a".repeat(12),
        "A".repeat(40),
        "g".repeat(40),
        "a".repeat(41),
    ] {
        assert!(!object_id(&rev), "{rev} is no full object id");
    }
}

#[test]
fn digest_a_digester_shares_its_readings_without_changing_a_record() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let tables = empty_tables();
    let fixture = fixture();
    let fx = Fixture::new();
    let files: Vec<(&str, Option<&str>)> = fixture
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&files, &links);
    let mut shared = Digester::new(fx.root());
    let head = |dg: &mut Digester| {
        commit_of(&dg.context("HEAD", None).expect("HEAD").base.tree).to_string()
    };
    assert_eq!(head(&mut shared), first);
    // The same script text, a file a build reads added and one a script names removed: what the
    // first tree's readings found must not stand for the second's.
    let second = fx.commit(
        &[
            ("crates/core/src/extra.rs", Some("pub fn e() {}\n")),
            ("deploy/table.json", None),
        ],
        &[],
    );
    // Red if the commit a ref named is kept after the ref moves.
    assert_eq!(head(&mut shared), second);
    for rev in [&first, &second] {
        let units = shared
            .lanes(rev, &tables, None, true)
            .expect("the lane set");
        assert!(!units.is_empty());
        for id in ids(&units) {
            let kept = shared
                .record(rev, &id, Some(reader), None)
                .expect("a record");
            let alone = Digester::new(fx.root())
                .record(rev, &id, Some(reader), None)
                .expect("a record");
            // Red if a memo of a text, a set of builds or a plan is keyed so that one lane or one
            // tree is given what another read.
            assert_eq!(canon(&kept), canon(&alone), "lane {id} at {rev}");
        }
    }
}

/// A lane's cargo call is keyed by what its features build of the closure, and by no member's
/// manifest outside it.
#[test]
fn digest_a_lane_reads_what_its_features_build_and_no_other_members_manifest() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let runci = RUNCI_FIXTURE.replace(
        "exit \"$overall\"",
        "layer_f_feat() {\n    (cd feat && cargo test -p top) || return 1\n}\nrun_layer F layer_f_feat || overall=1\nexit \"$overall\"",
    );
    let decl =
        format!("{DECL_FIXTURE}\n[[lane]]\nid = \"F\"\nfn = \"layer_f_feat\"\nclass = \"D\"\n");
    let mut files = fixture();
    for (path, text) in files.iter_mut() {
        if path == RUNCI {
            *text = runci.clone();
        } else if path == lane_decl::DECL_PATH {
            *text = decl.clone();
        }
    }
    let sources = [
        ("feat/never/src/lib.rs", "pub fn n() {}\n"),
        ("feat/deep/src/lib.rs", "pub fn d() {}\n"),
        ("feat/imp/src/lib.rs", "pub fn i() {}\n"),
    ];
    files.extend(
        FEATURE_FILES
            .iter()
            .chain(sources.iter())
            .map(|(p, t)| (p.to_string(), t.to_string())),
    );
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut h = History {
        fx,
        revs: vec![first],
    };
    let mut moved = |h: &mut History, path: &str, text: &str| {
        let (before, after) = h.step(&[(path, Some(text))], &[]);
        dg.digest(&before, "F", Some(reader), None)
            .expect("a digest")
            != dg
                .digest(&after, "F", Some(reader), None)
                .expect("a digest")
    };
    let manifest = |path: &str| {
        let text = FEATURE_FILES
            .iter()
            .find(|(p, _)| *p == path)
            .expect("a fixture file")
            .1;
        format!("{text}# note\n")
    };
    // Red if the lane's inputs are the lock's closure (the asks not passed to lane_graph::inputs).
    assert!(
        !moved(&mut h, "feat/never/src/lib.rs", "pub fn n2() {}\n"),
        "a source of an optional dependency the lane's features leave off does not move it"
    );
    assert!(
        moved(&mut h, "feat/deep/src/lib.rs", "pub fn d2() {}\n"),
        "one its features turn on does"
    );
    // Red if every member's manifest is an input of every lane (workspace_files).
    assert!(
        !moved(
            &mut h,
            "feat/imp/Cargo.toml",
            &manifest("feat/imp/Cargo.toml")
        ),
        "the manifest of a member outside the closure does not move it"
    );
    assert!(
        moved(&mut h, "feat/Cargo.toml", &manifest("feat/Cargo.toml")),
        "the workspace's own manifest does"
    );
}

/// A unit whose hosted job runs in the build image names the image by its lock, so the line the
/// lock holds is its environment and keys it; a unit on the runner is keyed by neither.
#[test]
fn digest_a_unit_in_the_build_image_is_keyed_by_the_line_its_lock_holds() {
    let machine: Machine = [("rustc", "rustc 1.0.0 (fixture)"), ("cargo", "cargo 1.0.0")]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let lock = "scripts/image/image.lock";
    let ci = CI_FIXTURE.replace("      - run: bash scripts/run-ci.sh --layer C\n", "")
        + "  cost:\n    needs: image\n    container: ${{ needs.image.outputs.container }}\n    steps:\n      - run: bash scripts/run-ci.sh --layer C\n";
    let bx = format!(
        "[image]\nlock = \"{lock}\"\nselect = [\"noble\", \"build\"]\nrepository = \"images/x\"\n"
    );
    let built = format!("noble build {} sha256:{}\n", "a".repeat(64), "b".repeat(64));
    let other = format!(
        "noble reference {} sha256:{}\n",
        "c".repeat(64),
        "d".repeat(64)
    );
    let mut files = fixture();
    files.retain(|(p, _)| p != WORKFLOW && p != BX_TOML);
    files.extend([
        (WORKFLOW.to_string(), ci),
        (BX_TOML.to_string(), bx),
        (lock.to_string(), "# no line\n".to_string()),
    ]);
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let bare = fx.commit(&first_files, &links);
    let line = format!("# no line\n{built}");
    let locked = fx.commit(&[(lock, Some(&line))], &[]);
    let more = fx.commit(&[(lock, Some(&format!("{line}{other}")))], &[]);
    let none = fx.commit(&[(BX_TOML, Some(""))], &[]);
    let mut dg = Digester::new(fx.root());
    let mut spec_image = |rev: &str, lane: &str| {
        let rec = dg
            .record(rev, lane, Some(reader), None)
            .expect("the record");
        let spec = rec.get("spec").expect("its spec");
        (
            spec.get("image").and_then(J::as_str).map(str::to_string),
            spec.get("unit").and_then(|u| u.get("image")).is_some(),
        )
    };
    assert_eq!(spec_image(&bare, "C"), (Some(String::new()), true));
    assert_eq!(
        spec_image(&locked, "C"),
        (Some(built.trim_end().to_string()), true)
    );
    assert_eq!(spec_image(&locked, "G"), (None, false));
    let mut d = |rev: &str, lane: &str| dg.digest(rev, lane, Some(reader), None).expect("a digest");
    // Red if the line the lock gains, which is what the unit then runs in, does not move it.
    assert_ne!(d(&bare, "C"), d(&locked, "C"));
    // Red if a unit on the runner is keyed by the image's lock.
    assert_eq!(d(&bare, "G"), d(&locked, "G"));
    // Red if a line for another variant moves the unit.
    assert_eq!(d(&locked, "C"), d(&more, "C"));
    // Red if a tree with a lane in the image and no [image] is planned.
    let refused = dg.lanes(&none, &empty_tables(), None, true);
    assert!(
        matches!(&refused, Err(Error::Digest(m)) if m.contains("declares no [image]")),
        "{refused:?}"
    );
    let units = dg
        .lanes(&locked, &empty_tables(), None, true)
        .expect("the units");
    let imaged: Vec<&str> = units
        .iter()
        .filter(|u| u.get("unit").and_then(|u| u.get("image")).is_some())
        .filter_map(|u| u.get("id").and_then(J::as_str))
        .collect();
    assert_eq!(imaged, ["C"]);
}

/// What a lane's builds name outside their packages (an `include_str!` of a generated file) is an
/// input of the lane, and a file nothing names is not.
#[test]
fn digest_a_file_the_closure_names_outside_its_packages_moves_the_lane_that_builds_it() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    let lib = "pub fn f() {}\nconst G: &str = include_str!(\"../../../gen/core.txt\");\n";
    let mut files = fixture();
    files.retain(|(p, _)| p != "crates/core/src/lib.rs");
    for (path, text) in [
        ("crates/core/src/lib.rs", lib),
        ("gen/core.txt", "g\n"),
        ("gen/other.txt", "o\n"),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let first = fx.commit(&first_files, &links);
    let named = fx.commit(&[("gen/core.txt", Some("g2\n"))], &[]);
    let unnamed = fx.commit(&[("gen/other.txt", Some("o2\n"))], &[]);
    let mut dg = Digester::new(fx.root());
    let mut d = |rev: &str| dg.digest(rev, "C", Some(reader), None).expect("a digest");
    let (at_first, at_named, at_unnamed) = (d(&first), d(&named), d(&unnamed));
    // Red if `named_reach` is left out of a lane's analysis: the generated file a dependency of
    // the lane's build includes would keep the lane's key.
    assert_ne!(
        at_first, at_named,
        "a file the closure names moves the lane"
    );
    // Red if a file no source names is read: the key would be wider than the build.
    assert_eq!(at_named, at_unnamed, "a file nothing names does not");
}

#[test]
fn digest_a_formatter_in_a_workspace_not_seen_reads_the_sources_and_no_document() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let runci = RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app",
        "layer_f_format() {\n    local dir tool\n    for tool in git cargo rustfmt; do\n        command -v \"$tool\" >/dev/null || return 1\n    done\n    for dir in $(git ls-files \"*Cargo.toml\"); do\n        (cd \"$(dirname \"$dir\")\" && cargo fmt -- --check) || return 1\n    done\n}\nrun_layer F layer_f_format || overall=1\nrun_layer C layer_c_app",
    );
    let decl = DECL_FIXTURE.to_string()
        + "\n[[lane]]\nid = \"F\"\nfn = \"layer_f_format\"\nclass = \"D\"\n";
    let ci = CI_FIXTURE.to_string() + "      - run: bash scripts/run-ci.sh --layer F\n";
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    files.push(("rustfmt.toml".into(), "max_width = 100\n".into()));
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut h = History {
        fx,
        revs: vec![first.clone()],
    };
    let rec = dg
        .record(&first, "F", Some(reader), None)
        .expect("a record");
    // Red if the formatter's call is read as one this reader cannot resolve, or the `cargo` of the
    // `for` list is read as a call: the lane would be keyed by the whole tree.
    assert!(
        matches!(rec.get("opaque"), Some(J::List(v)) if v.is_empty()),
        "a formatter in a directory not seen leaves its lane readable: {:?}",
        rec.get("opaque")
    );
    let listed = files_of(&rec);
    // Red if `format_inputs` leaves out a source, a manifest or rustfmt's configuration.
    assert!(
        [
            "crates/core/src/inner.rs",
            "crates/core/Cargo.toml",
            "rustfmt.toml"
        ]
        .iter()
        .all(|p| listed.iter().any(|l| l == p)),
        "a formatter's lane reads the sources, manifests and rustfmt's configuration: {listed:?}"
    );
    let mut moved = |dg: &mut Digester, change: &[(&str, Option<&str>)]| {
        let pair = h.step(change, &[]);
        dg.digest(&pair.0, "F", Some(reader), None)
            .expect("a digest")
            != dg
                .digest(&pair.1, "F", Some(reader), None)
                .expect("a digest")
    };
    // Red if a document, a script or a data file moves the formatter's lane.
    assert!(
        !moved(
            &mut dg,
            &[
                ("README.md", Some("moved\n")),
                ("docs/other.md", Some("moved\n")),
                ("deploy/table.json", Some("[]\n")),
            ]
        ),
        "a document, a script or a data file moves no formatter's lane"
    );
    assert!(
        moved(
            &mut dg,
            &[("crates/core/src/inner.rs", Some("pub fn j() {}\n"))]
        ),
        "a Rust source moves the formatter's lane"
    );
    assert!(
        moved(&mut dg, &[("rustfmt.toml", Some("max_width = 99\n"))]),
        "rustfmt's configuration moves the formatter's lane"
    );
}

#[test]
fn digest_a_sourced_library_is_read_as_the_functions_a_lane_reaches() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let lib = "#!/usr/bin/env bash\n# the builds a lane may run\nBUILDS_READY=1\nb_package() {\n    (cd crates && cargo build -p \"$1\" --quiet)\n}\nb_core() {\n    (cd crates && cargo build -p core --quiet)\n}\nb_tool() {\n    cargo build --manifest-path tool/Cargo.toml --quiet\n}\nBUILDS_PYTHON=\"\"\npick_python() {\n    BUILDS_PYTHON=python3\n}\nb_read() {\n    \"$BUILDS_PYTHON\" -I scripts/lib/reader.py --read\n}\n";
    let runci = RUNCI_FIXTURE
        .replacen("overall=0\n", "overall=0\nsource scripts/lib/builds.sh\n", 1)
        .replace(
            "run_layer C layer_c_app",
            "layer_s_sourced() {\n    b_core || return 1\n    b_package leaf || return 1\n}\nlayer_v_variable() {\n    local which\n    read -r which\n    b_package \"$which\" || return 1\n}\nlayer_l_glued() {\n    local kind=ool\n    \"b_t${kind}\" || return 1\n}\nlayer_y_python() {\n    pick_python\n    b_read || return 1\n}\nrun_layer S layer_s_sourced || overall=1\nrun_layer L layer_l_glued || overall=1\nrun_layer Y layer_y_python || overall=1\nrun_layer V layer_v_variable || overall=1\nrun_layer C layer_c_app",
        );
    let decl = DECL_FIXTURE.to_string()
        + "\n[[lane]]\nid = \"S\"\nfn = \"layer_s_sourced\"\nclass = \"D\"\n"
        + "\n[[lane]]\nid = \"V\"\nfn = \"layer_v_variable\"\nclass = \"D\"\n"
        + "\n[[lane]]\nid = \"L\"\nfn = \"layer_l_glued\"\nclass = \"D\"\n"
        + "\n[[lane]]\nid = \"Y\"\nfn = \"layer_y_python\"\nclass = \"D\"\n";
    let ci = CI_FIXTURE.to_string()
        + "      - run: bash scripts/run-ci.sh --layer S\n"
        + "      - run: bash scripts/run-ci.sh --layer V\n"
        + "      - run: bash scripts/run-ci.sh --layer L\n"
        + "      - run: bash scripts/run-ci.sh --layer Y\n";
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    files.push(("scripts/lib/builds.sh".into(), lib.into()));
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut h = History {
        fx,
        revs: vec![first.clone()],
    };
    let opaque_of = |rec: &J| match rec.get("opaque") {
        Some(J::List(v)) => v
            .iter()
            .map(|w| py::py_str(Some(w)))
            .collect::<Vec<String>>(),
        _ => vec!["no opaque list".into()],
    };
    let crec = dg
        .record(&first, "C", Some(reader), None)
        .expect("a record");
    // Red if a sourced library is read whole: its build of a positional package would make every
    // lane of the script opaque, those that call none of its functions too.
    assert!(
        opaque_of(&crec).is_empty(),
        "a lane that calls no function of a sourced library is not opaque for it: {:?}",
        opaque_of(&crec)
    );
    assert!(
        !files_of(&crec).iter().any(|p| p == "tool/src/main.rs"),
        "a lane builds nothing a sourced library's unreached function builds"
    );
    let lrec = dg
        .record(&first, "L", Some(reader), None)
        .expect("a record");
    let lfiles = files_of(&lrec);
    // Red if a name glued onto the start of a library's function names reaches every function of
    // the shell (the dispatch script read whole) or none it starts (the build it runs unread).
    assert!(
        opaque_of(&lrec).is_empty()
            && runci_of(&lrec).get("unit").and_then(J::as_str) == Some("definitions")
            && lfiles.iter().any(|p| p == "tool/src/main.rs")
            && !lfiles.iter().any(|p| p == "crates/leaf/src/lib.rs"),
        "a library function a glued name starts is reached, and only such a one: {:?} {:?} {lfiles:?}",
        opaque_of(&lrec),
        runci_of(&lrec)
    );
    let yrec = dg
        .record(&first, "Y", Some(reader), None)
        .expect("a record");
    // Red if a library function's run of a script through an interpreter variable reads every
    // mode of the script: the mode that reads run-ci.sh would hold the file whole.
    assert!(
        opaque_of(&yrec).is_empty()
            && runci_of(&yrec).get("unit").and_then(J::as_str) == Some("definitions"),
        "an interpreter variable a library binds is read off the library: {:?}",
        runci_of(&yrec)
    );
    let srec = dg
        .record(&first, "S", Some(reader), None)
        .expect("a record");
    let sfiles = files_of(&srec);
    // Red if the positional argument of the call is not read as the package the function builds.
    assert!(
        opaque_of(&srec).is_empty()
            && ["crates/leaf/src/lib.rs", "crates/core/src/lib.rs"]
                .iter()
                .all(|p| sfiles.iter().any(|f| f == p))
            && !sfiles.iter().any(|p| p == "tool/src/main.rs"),
        "a library function called with a literal word builds that package: {:?} {sfiles:?}",
        opaque_of(&srec)
    );
    let vrec = dg
        .record(&first, "V", Some(reader), None)
        .expect("a record");
    // Red if a positional argument no call site spells as a word is taken as resolved.
    assert!(
        opaque_of(&vrec)
            .iter()
            .any(|why| why.contains("through a variable")),
        "a library function called with a variable leaves its lane opaque: {:?}",
        opaque_of(&vrec)
    );
    let mut moved = |dg: &mut Digester, text: &str| -> String {
        let pair = h.step(&[("scripts/lib/builds.sh", Some(text))], &[]);
        ["C", "S"]
            .into_iter()
            .filter(|lane| {
                dg.digest(&pair.0, lane, Some(reader), None)
                    .expect("a digest")
                    != dg
                        .digest(&pair.1, lane, Some(reader), None)
                        .expect("a digest")
            })
            .collect()
    };
    let unreached = lib.replace(
        "tool/Cargo.toml --quiet",
        "tool/Cargo.toml --quiet --locked",
    );
    // Red if a library is keyed by its blob: an edit to a function no lane reaches moves them all.
    assert_eq!(
        moved(&mut dg, &unreached),
        "",
        "an edit to a library function no lane reaches moves no lane"
    );
    let reached = unreached.replace("-p core --quiet", "-p core --quiet --locked");
    assert_eq!(
        moved(&mut dg, &reached),
        "S",
        "an edit to a library function a lane reaches moves that lane alone"
    );
    let top = reached.replace("BUILDS_READY=1", "BUILDS_READY=2");
    // Red if the library's top, which runs where it is sourced, is left out of a lane's key.
    assert_eq!(
        moved(&mut dg, &top),
        "CS",
        "an edit to a library's top moves every lane of the script that sources it"
    );
}

#[test]
fn digest_a_word_a_cargo_call_or_a_gate_run_computes_is_read_not_left_out() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let lanes = [
        ("T", "layer_t_toolchain"),
        ("K", "layer_k_computed"),
        ("F", "layer_f_forward"),
        ("Y", "layer_y_gate"),
        ("Q", "layer_q_quoted"),
    ];
    let runci = RUNCI_FIXTURE
        .replacen(
            "overall=0\n",
            concat!(
                "overall=0\n",
                "if [[ -n \"${FIXTURE_COLLECT:-}\" ]]; then\n",
                "    _collect() {\n        local -a args=(\"$@\" --no-run)\n",
                "        command cargo \"${args[@]}\" >/dev/null\n    }\n",
                "    cargo() {\n        command cargo \"$@\"\n        _collect \"$@\"\n    }\n",
                "fi\n",
            ),
            1,
        )
        .replace(
            "run_layer C layer_c_app",
            concat!(
                "layer_t_toolchain() {\n    local dir chan=stable\n",
                "    for dir in $(git ls-files \"*Cargo.toml\"); do\n",
                "        (cd \"$(dirname \"$dir\")\" && cargo \"+${chan}\" fmt -- --check) || return 1\n",
                "    done\n}\n",
                "layer_k_computed() {\n    local sub\n    read -r sub\n",
                "    (cd crates && cargo \"$sub\" -p core) || return 1\n}\n",
                "layer_f_forward() {\n    _f_cargo() {\n        (cd crates && cargo \"$@\")\n    }\n",
                "    _f_leg one -- _f_cargo test -p leaf --quiet || return 1\n}\n",
                "_f_leg() {\n    shift 2\n    \"$@\"\n}\n",
                "layer_y_gate() {\n    local gate\n    read -r gate\n",
                "    bash scripts/wz-verify.sh \"$gate\" --check || return 1\n}\n",
                "layer_q_quoted() {\n    bash \"scripts/run-ci.sh\" --layer C || return 1\n}\n",
                "run_layer T layer_t_toolchain || overall=1\n",
                "run_layer K layer_k_computed || overall=1\n",
                "run_layer F layer_f_forward || overall=1\n",
                "run_layer Y layer_y_gate || overall=1\n",
                "run_layer Q layer_q_quoted || overall=1\n",
                "run_layer C layer_c_app",
            ),
        );
    let decl = lanes.iter().fold(DECL_FIXTURE.to_string(), |acc, (id, f)| {
        acc + &format!("\n[[lane]]\nid = \"{id}\"\nfn = \"{f}\"\nclass = \"D\"\n")
    });
    let ci = lanes.iter().fold(CI_FIXTURE.to_string(), |acc, (id, _)| {
        acc + &format!("      - run: bash scripts/run-ci.sh --layer {id}\n")
    });
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    files.push(("rustfmt.toml".into(), "max_width = 100\n".into()));
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut rec = |lane: &str| -> (Vec<String>, Vec<String>) {
        let rec = dg
            .record(&first, lane, Some(reader), None)
            .expect("a record");
        let opaque = match rec.get("opaque") {
            Some(J::List(v)) => v.iter().map(|w| py::py_str(Some(w))).collect(),
            _ => vec!["no opaque list".into()],
        };
        (opaque, files_of(&rec))
    };
    let (c, _) = rec("C");
    // Red if a wrapper of cargo itself, or what it forwards to, is read as a call of its own: every
    // lane of the script would be opaque.
    assert!(
        c.is_empty(),
        "a wrapper of cargo itself forwards what each cargo call reads: {c:?}"
    );
    let (t, tfiles) = rec("T");
    // Red if a computed toolchain word hides the call: the formatter would read no source at all.
    assert!(
        t.is_empty() && tfiles.iter().any(|p| p == "rustfmt.toml"),
        "a computed toolchain word is skipped to the subcommand: {t:?} {tfiles:?}"
    );
    let (k, _) = rec("K");
    // Red if a computed subcommand is left out of the lane's inputs instead of making it opaque.
    assert!(
        k.iter().any(|why| why.contains("subcommand")),
        "a computed subcommand leaves its lane opaque: {k:?}"
    );
    let (f, ffiles) = rec("F");
    // Red if a call of a wrapper that forwards its words to cargo is not read as that cargo call.
    assert!(
        f.is_empty() && ffiles.iter().any(|p| p == "crates/leaf/src/lib.rs"),
        "a wrapper that forwards its words to cargo builds what each call names: {f:?} {ffiles:?}"
    );
    let (y, _) = rec("Y");
    // Red if a gate whose name a word computes is left out of the lane's inputs.
    assert!(!y.is_empty(), "a gate a word names leaves its lane opaque");
    let (q, _) = rec("Q");
    // Red if a quoted path of the dispatch script hides a run of another lane.
    assert!(!q.is_empty(), "a quoted run of another lane is read as one");
}

#[test]
fn digest_a_directory_a_slash_a_pathspec_or_a_root_variable_names_is_read() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let lanes = [
        ("Dd", "layer_d_dirs"),
        ("Dg", "layer_g_glob"),
        ("Dn", "layer_n_none"),
    ];
    let runci = RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app",
        concat!(
            "layer_d_dirs() {\n",
            "    changed=\"$(grep -rln '^// From: /' deploy/ 2>/dev/null)\"\n",
            "    listed=\"$(git ls-files --others -- docs)\"\n",
            "    ls \"$ROOT/tool\" >/dev/null || return 1\n",
            "    [[ -z \"$changed$listed\" ]]\n}\n",
            "layer_g_glob() {\n    git ls-files --cached -- '*.md' >/dev/null || return 1\n}\n",
            "layer_n_none() {\n    (cd \"$ROOT/tool\" && ls \"$docs/\" >/dev/null) || return 1\n}\n",
            "run_layer Dd layer_d_dirs || overall=1\n",
            "run_layer Dg layer_g_glob || overall=1\n",
            "run_layer Dn layer_n_none || overall=1\n",
            "run_layer C layer_c_app",
        ),
    );
    let decl = lanes.iter().fold(DECL_FIXTURE.to_string(), |acc, (id, f)| {
        acc + &format!("\n[[lane]]\nid = \"{id}\"\nfn = \"{f}\"\nclass = \"D\"\n")
    });
    let ci = lanes.iter().fold(CI_FIXTURE.to_string(), |acc, (id, _)| {
        acc + &format!("      - run: bash scripts/run-ci.sh --layer {id}\n")
    });
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut files_for = |lane: &str| -> Vec<String> {
        let rec = dg
            .record(&first, lane, Some(reader), None)
            .expect("a record");
        files_of(&rec)
    };
    let has = |files: &[String], p: &str| files.iter().any(|f| f == p);
    let d = files_for("Dd");
    // Red if a directory a lane names as `deploy/`, as a bare git pathspec or under `$ROOT` is left
    // out of its key: a change there would hand the lane an earlier verdict.
    assert!(
        [
            "deploy/table.json",
            "docs/other.md",
            "docs/notes/a.md",
            "tool/src/main.rs"
        ]
        .iter()
        .all(|p| has(&d, p)),
        "a directory a name and a slash, a pathspec or a root variable names is read: {d:?}"
    );
    let g = files_for("Dg");
    // Red if a pathspec glob is not read as the files git matches, its `*` across a slash.
    assert!(
        ["README.md", "docs/other.md", "docs/notes/a.md"]
            .iter()
            .all(|p| has(&g, p))
            && !g.iter().any(|p| p.starts_with("crates/")),
        "a pathspec glob reads the files git matches: {g:?}"
    );
    let n = files_for("Dn");
    // Red if the directory a `cd` moves to, or a variable's `$docs/`, is read as one the lane reads.
    assert!(
        !n.iter()
            .any(|p| p.starts_with("tool/") || p.starts_with("docs/")),
        "a directory a cd moves to or a variable holds is no path read: {n:?}"
    );
}

#[test]
fn digest_a_pathspec_glob_is_matched_as_git_matches_it() {
    // Red if `*` stops at a slash, a `[!...]` class is not a complement, or a dot is a wildcard.
    assert!(pathspec_regex("*.md")
        .fullmatch("docs/notes/a.md")
        .is_some());
    assert!(pathspec_regex("a[!b]c").fullmatch("axc").is_some());
    assert!(pathspec_regex("a[!b]c").fullmatch("abc").is_none());
    assert!(pathspec_regex("a.md").fullmatch("aXmd").is_none());
}

#[test]
fn digest_a_glob_names_the_files_it_matches_not_its_directory() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let lanes = [
        ("Dv", "layer_v_var"),
        ("Dw", "layer_w_word"),
        ("Dx", "layer_x_whole"),
        ("Dy", "layer_y_py"),
    ];
    let runci = RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app",
        concat!(
            "layer_v_var() {\n    bash scripts/deploy-check.sh || return 1\n}\n",
            "layer_w_word() {\n    cat deploy/*.json >/dev/null || return 1\n}\n",
            "layer_x_whole() {\n    bash scripts/deploy-list.sh || return 1\n}\n",
            "layer_y_py() {\n    python3 scripts/lib/globber.py || return 1\n}\n",
            "run_layer Dv layer_v_var || overall=1\n",
            "run_layer Dw layer_w_word || overall=1\n",
            "run_layer Dx layer_x_whole || overall=1\n",
            "run_layer Dy layer_y_py || overall=1\n",
            "run_layer C layer_c_app",
        ),
    );
    let decl = lanes.iter().fold(DECL_FIXTURE.to_string(), |acc, (id, f)| {
        acc + &format!("\n[[lane]]\nid = \"{id}\"\nfn = \"{f}\"\nclass = \"D\"\n")
    });
    let ci = lanes.iter().fold(CI_FIXTURE.to_string(), |acc, (id, _)| {
        acc + &format!("      - run: bash scripts/run-ci.sh --layer {id}\n")
    });
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    for (path, text) in [
        ("deploy/b.json", "{}\n"),
        ("deploy/records/r.txt", "a record\n"),
        (
            "scripts/deploy-check.sh",
            concat!(
                "#!/usr/bin/env bash\nROOT=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n",
                "DEPLOY_DIR=\"$ROOT/deploy\"\nfor f in \"$DEPLOY_DIR\"/*.json; do\n    cat \"$f\"\ndone\n",
            ),
        ),
        (
            "scripts/deploy-list.sh",
            concat!(
                "#!/usr/bin/env bash\nROOT=\"$(cd \"$(dirname \"$0\")/..\" && pwd)\"\n",
                "DEPLOY_DIR=\"$ROOT/deploy\"\nls -R \"$DEPLOY_DIR\"\n",
            ),
        ),
        (
            "scripts/lib/globber.py",
            concat!(
                "from pathlib import Path\n\nROOT = Path(__file__).resolve().parents[2]\n",
                "for path in sorted(ROOT.glob(\"deploy/*.json\")):\n    print(path.read_text())\n",
            ),
        ),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let mut files_for = |lane: &str| -> Vec<String> {
        let rec = dg
            .record(&first, lane, Some(reader), None)
            .expect("a record");
        files_of(&rec)
    };
    let has = |files: &[String], p: &str| files.iter().any(|f| f == p);
    // Red if a glob is read as the directory before its wildcard, or a variable's path as its
    // assignment names it: a record written under deploy/ would move the lane.
    for lane in ["Dv", "Dw", "Dy"] {
        let got = files_for(lane);
        assert!(
            has(&got, "deploy/table.json")
                && has(&got, "deploy/b.json")
                && !has(&got, "deploy/records/r.txt"),
            "a glob of {lane} names the files it matches and not its directory: {got:?}"
        );
    }
    // Red if a variable used alone stops naming the directory it holds.
    let x = files_for("Dx");
    assert!(
        has(&x, "deploy/records/r.txt"),
        "a variable used alone names its whole directory: {x:?}"
    );
}

#[test]
fn digest_a_variable_a_script_binds_only_to_a_path_holds_that_path() {
    let got = path_vars(concat!(
        "D=\"$ROOT/deploy\"\nX=out\nX=docs\nfor Y in a; do :; done\nY=deploy\n",
        "export Z=deploy\n",
    ));
    // Red if a variable bound by a loop or exported is read as holding the path it is also given.
    assert_eq!(
        got.into_iter().collect::<Vec<_>>(),
        vec![
            ("D".to_string(), vec!["$ROOT/deploy".to_string()]),
            ("X".to_string(), vec!["docs".to_string(), "out".to_string()]),
        ]
    );
    // Red if a script that sources a library is read as the only reader of its variables.
    assert!(path_vars("source lib.sh\nD=deploy\n").is_empty());
}

#[test]
fn digest_a_declared_outside_build_is_read_a_violated_declaration_refused() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let runci = RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app",
        concat!(
            "layer_z_oracle() {\n    bash scripts/oracle.sh || return 1\n}\n",
            "run_layer Zo layer_z_oracle || overall=1\n",
            "layer_z_violates() {\n    bash scripts/bad-oracle.sh || return 1\n}\n",
            "run_layer Zv layer_z_violates || overall=1\n",
            "run_layer C layer_c_app",
        ),
    );
    let mut decl = DECL_FIXTURE.to_string();
    let mut ci = CI_FIXTURE.to_string();
    for (lane, func) in [("Zo", "layer_z_oracle"), ("Zv", "layer_z_violates")] {
        decl.push_str(&format!(
            "\n[[lane]]\nid = \"{lane}\"\nfn = \"{func}\"\nclass = \"D\"\n"
        ));
        ci.push_str(&format!(
            "      - run: bash scripts/run-ci.sh --layer {lane}\n"
        ));
    }
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    let oracle = crate::outside::tests::ORACLE;
    let violating = oracle.replace(
        "cargo build -p zenohd",
        "ZH=\"$ROOT/vendor/zenoh\"\ncargo build -p zenohd",
    );
    files.push(("scripts/oracle.sh".to_string(), oracle.to_string()));
    files.push(("scripts/bad-oracle.sh".to_string(), violating));
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let held = dg
        .record(&first, "Zo", Some(reader), None)
        .expect("a record");
    let refused = match dg.record(&first, "Zv", Some(reader), None) {
        Err(Error::Digest(err)) => err,
        other => format!("{other:?}"),
    };
    // Red if a lane that runs a build of a declared outside checkout is opaque, or one that runs
    // a script whose declaration does not hold is keyed at all (opaque or not).
    assert!(
        held.get("opaque") == Some(&J::List(vec![]))
            && refused.contains("scripts/bad-oracle.sh violates its declaration"),
        "a declared outside build keeps its lane readable, a violated declaration refuses it: \
         {:?} {refused}",
        held.get("opaque")
    );
}

#[test]
fn digest_a_python_path_is_read_only_where_its_value_is_read() {
    let reading = |_: Option<&str>| {
        [
            ("rustc", "rustc 1.0.0 (fixture)"),
            ("cargo", "cargo 1.0.0"),
            ("cc", "cc"),
            ("python", "Python 3"),
            ("machine", "m1"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect::<Machine>()
    };
    let reader: EnvReader = &reading;
    let runci = RUNCI_FIXTURE.replace(
        "run_layer C layer_c_app",
        concat!(
            "layer_f_flow() {\n    python3 scripts/lib/flow.py || return 1\n}\n",
            "run_layer Fv layer_f_flow || overall=1\n",
            "run_layer C layer_c_app",
        ),
    );
    let decl =
        format!("{DECL_FIXTURE}\n[[lane]]\nid = \"Fv\"\nfn = \"layer_f_flow\"\nclass = \"D\"\n");
    let ci = format!("{CI_FIXTURE}      - run: bash scripts/run-ci.sh --layer Fv\n");
    let mut files = fixture();
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (lane_decl::DECL_PATH, decl.as_str()),
        (WORKFLOW, ci.as_str()),
    ] {
        files
            .iter_mut()
            .find(|(p, _)| p == path)
            .expect("a fixture file")
            .1 = text.to_string();
    }
    for (path, text) in [
        ("deploy/b.json", "{}\n"),
        ("deploy/records/r.txt", "a record\n"),
        ("deploy/row.json", "{}\n"),
        (
            "scripts/lib/flow.py",
            concat!(
                "import re\nimport recs\nfrom recs import TABLE, load, show\n\n",
                "RECORDS = \"deploy/records\"\nPATTERN = re.compile(r\"deploy/records/\\w+\\.txt\")\n\n\n",
                "def say(what):\n    print(\"checking\", what)\n\n\n",
                "def check(path):\n    if path.startswith(RECORDS) or PATTERN.match(path):\n        return True\n",
                "    say(\"deploy/records/r.txt\")\n    return False\n\n\n",
                "check(\"x\")\nprint(open(\"deploy/b.json\").read())\nshow(\"deploy/table.json\")\n",
                "load(\"docs/other.md\")\nif TABLE == \"x\":\n    print(open(recs.OPENED).read())\n\n\n",
                "class Bad(Exception):\n    pass\n\n\nclass Worse(Bad):\n    pass\n\n\n",
                "if TABLE == \"y\":\n    raise Worse(f\"no {RECORDS!r}\", \"deploy/records/r.txt\")\n\n\n",
                "class Row:\n    pass\n\n\nROWS = [Row(\"deploy/row.json\")]\n",
            ),
        ),
        (
            "scripts/lib/recs.py",
            concat!(
                "TABLE = \"docs/notes/a.md\"\nOPENED = \"tool/src/main.rs\"\n\n\n",
                "def show(p):\n    print(p)\n\n\ndef load(p):\n    return open(p).read()\n",
            ),
        ),
    ] {
        files.push((path.to_string(), text.to_string()));
    }
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let fx = Fixture::new();
    let first = fx.commit(&first_files, &links);
    let mut dg = Digester::new(fx.root());
    let rec = dg
        .record(&first, "Fv", Some(reader), None)
        .expect("a record");
    let got = files_of(&rec);
    let has = |p: &str| got.iter().any(|f| f == p);
    // Red if a path whose value reaches no read is read: a record kept under deploy/records
    // would move a lane that only compares a path with it, or raises an exception of its own
    // class that says it.
    assert!(
        !has("deploy/records/r.txt") && !has("deploy/table.json") && !has("docs/notes/a.md"),
        "a path compared, matched, printed or raised names nothing the lane reads: {got:?}"
    );
    // Red if a path opened, given to another module's function that opens it, a name of another
    // module the code opens, or one a class of the text keeps is left out.
    assert!(
        has("deploy/b.json")
            && has("docs/other.md")
            && has("tool/src/main.rs")
            && has("deploy/row.json"),
        "a path opened, here or by the function of another module it is given, or kept, is read: {got:?}"
    );
}

/// The tests of a module: a change confined to private module files of a test target narrows the
/// unit that runs that target's tests to those modules; anything else runs it whole.
#[test]
fn digest_narrow_reads_the_modules_a_change_of_private_test_files_moves() {
    const T_RS: &str = "crates/core/tests/mods/files/t.rs";
    const FILES_RS: &str = "crates/core/tests/mods/files.rs";
    const MAIN_RS: &str = "crates/core/tests/mods/main.rs";
    let mut files = fixture();
    let runci = lookup(&files, RUNCI).replace(
        "    python3 scripts/lib/build.py || return 1\n",
        "    (cd crates && cargo test -p core --lib && cargo clippy -p core --all-targets) || return 1\n",
    );
    assert_ne!(runci, lookup(&files, RUNCI), "the fixture's build lane");
    for (path, text) in [
        (RUNCI, runci.as_str()),
        (MAIN_RS, "mod files;\n#[test]\nfn top() {}\n"),
        (FILES_RS, "mod t;\n#[test]\nfn mid() {}\n"),
        (T_RS, "#[test]\nfn a() {}\n"),
    ] {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(slot) => slot.1 = text.to_string(),
            None => files.push((path.to_string(), text.to_string())),
        }
    }
    let fx = Fixture::new();
    let all: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let n0 = fx.commit(&all, &links);
    let n1 = fx.commit(&[(T_RS, Some("#[test]\nfn a() {\n}\n"))], &[]);
    let n2 = fx.commit(
        &[(T_RS, Some("#[test]\nfn a() {\n}\npub fn shared() {}\n"))],
        &[],
    );
    let n3 = fx.commit(
        &[
            (T_RS, Some("#[test]\nfn a() {\n}\n")),
            (FILES_RS, Some("mod t;\n#[test]\nfn mid() {\n}\n")),
        ],
        &[],
    );
    let n4 = fx.commit(
        &[(MAIN_RS, Some("mod files;\n#[test]\nfn top() {\n}\n"))],
        &[],
    );
    let n5 = fx.commit(
        &[(
            MAIN_RS,
            Some("mod files;\n#[test]\nfn top() {}\nfn own() -> &'static str {\n    include_str!(\"files/t.rs\")\n}\n"),
        )],
        &[],
    );
    let n6 = fx.commit(&[(T_RS, Some("#[test]\nfn a() {}\n"))], &[]);
    let n7 = fx.commit(
        &[(
            MAIN_RS,
            Some("items!{}\nmod files;\n#[test]\nfn top() {}\n"),
        )],
        &[],
    );
    let n8 = fx.commit(&[(T_RS, Some("#[test]\nfn a() {\n}\n"))], &[]);
    let one = |_: Option<&str>| -> Machine {
        ["rustc", "cargo", "cc", "python", "machine"]
            .iter()
            .map(|k| (k.to_string(), "one".to_string()))
            .collect()
    };
    let reader: EnvReader = &one;
    let mut dg = Digester::new(fx.root());
    let mut narrowed = |a: &str, b: &str, unit: &str| {
        dg.narrow_tests(a, b, unit, Some(reader))
            .expect("a narrowing")
    };
    let filter =
        |target: &str, prefix: &str| ("core".to_string(), target.to_string(), prefix.to_string());
    // Red if a private module file's change runs its unit whole, or narrows it to another module,
    // target or package.
    let got = narrowed(&n0, &n1, "W");
    assert_eq!(
        got.tests,
        Some(vec![filter("mods", "files::t::")]),
        "{got:?}"
    );
    let got = narrowed(&n0, &n1, "C");
    assert_eq!(got.tests, Some(vec![]), "{got:?}");
    // Red if a target only a build or clippy compiles is narrowed to tests no cargo test runs.
    let got = narrowed(&n0, &n1, "B");
    assert!(
        got.tests.is_none() && got.why.contains("no cargo test of the unit runs"),
        "{got:?}"
    );
    let got = narrowed(&n1, &n2, "W");
    assert!(
        got.tests.is_none() && got.why.contains("may reach past its module at head"),
        "{got:?}"
    );
    // Red if a module's descendant is listed beside it: the module's prefix holds its tests.
    let got = narrowed(&n0, &n3, "W");
    assert_eq!(got.tests, Some(vec![filter("mods", "files::")]), "{got:?}");
    let got = narrowed(&n3, &n4, "W");
    assert!(
        got.tests.is_none() && got.why.contains("target's root"),
        "{got:?}"
    );
    let got = narrowed(&n5, &n6, "W");
    assert!(
        got.tests.is_none() && got.why.contains(&format!("is named by {MAIN_RS}")),
        "{got:?}"
    );
    let got = narrowed(&n7, &n8, "W");
    assert!(
        got.tests.is_none() && got.why.contains("otherwise"),
        "{got:?}"
    );
}

/// The table of legs of the leg-part fixture: two legs of `core`, the second's tokens `tokens`,
/// and one of `app`, as `row_table.legs_text` writes them.
fn legs_table(tokens: &[&str], beside: &str) -> String {
    let mut text = String::from(
        "# legs\n\n\"app:*:2\" = \"app|lane||\"\n\"app:*:2 x\" = \"\"\n\
         \"app:*:3\" = \"app|lane||\"\n\"core:*:0\" = \"core|lane||\"\n\"core:*:0 x\" = \"\"\n\"core:m:::1\" = \"core|lane|m::|\"\n",
    );
    for token in tokens {
        text.push_str(&format!("\"core:m:::1 {token}\" = \"\"\n"));
    }
    // (a row's place is its key's)
    text.replace(
        "\"core:*:0\" =",
        &format!("\"app:n:::4\" = \"app|hook|{beside}|\"\n\"core:*:0\" ="),
    )
}

/// Red if a part of a lane parted by its table of legs (`runci_plan::LEG_TABLE_PARTED`) reads
/// another leg's rows (a form's own change would run every leg), stops reading its own (a form
/// changed would land unjudged), reads another package than its leg's closure, or reads of that
/// closure what its leg's build does not compile: an optional dependency its features leave off,
/// a dependency's tests, a module they gate off.
#[test]
fn digest_a_leg_part_reads_its_rows_and_its_forms_build() {
    let machine: Machine = [
        ("rustc", "rustc 1.0.0 (fixture)"),
        ("cargo", "cargo 1.0.0"),
        ("cc", "cc"),
        ("python", "Python 3"),
        ("machine", "m1"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let reading = |_: Option<&str>| machine.clone();
    let reader: EnvReader = &reading;
    // The fixture's lane W, which builds the whole workspace, becomes C1bnl, whose entry
    // declares a table of five legs: two of core, and three of app, whose feature `x` turns on its
    // dependency on leaf and two of which are one build.
    assert!(runci_plan::LEG_TABLE_PARTED.contains(&"C1bnl"));
    assert!(runci_plan::INPUT_PARTED.contains(&"C1bnl"));
    let table = "scripts/lib/legs.toml";
    let decl = DECL_FIXTURE.replace(
        "id = \"W\"\nfn = \"layer_w_workspace\"\nclass = \"E\"\n",
        &format!("id = \"C1bnl\"\nfn = \"layer_w_workspace\"\nclass = \"E\"\nlegs = \"{table}\"\n"),
    );
    assert!(decl.contains(&format!("legs = \"{table}\"")));
    let mut files = fixture();
    let app_manifest = "crates/app/Cargo.toml";
    let graph_lock = "crates/Cargo.lock";
    let manifest = lookup(&files, app_manifest).replace(
        "[dev-dependencies]",
        "leaf = { path = \"../leaf\", optional = true }\n\n[dev-dependencies]",
    ) + "\n[features]\nx = [\"dep:leaf\"]\n";
    let locked = lookup(&files, graph_lock).replace(
        " \"core\",\n \"support\",\n",
        " \"core\",\n \"leaf\",\n \"support\",\n",
    );
    assert!(manifest.contains("optional = true") && locked.contains(" \"leaf\",\n \"support\""));
    let overrides = [
        (
            RUNCI,
            RUNCI_FIXTURE.replace(
                "run_layer W layer_w_workspace",
                "run_layer C1bnl layer_w_workspace",
            ),
        ),
        (app_manifest, manifest),
        (graph_lock, locked),
        (lane_decl::DECL_PATH, decl),
        (WORKFLOW, CI_FIXTURE.replace("--layer W", "--layer C1bnl")),
        (
            "crates/core/src/lib.rs",
            "pub mod a;\npub mod b;\n".to_string(),
        ),
        (
            "crates/core/src/a.rs",
            "#[cfg(feature = \"f\")]\npub fn gated() {}\n".to_string(),
        ),
        ("crates/core/src/b.rs", "pub fn plain() {}\n".to_string()),
        (table, legs_table(&["-default", "y"], "n::")),
    ];
    for (path, text) in overrides {
        match files.iter_mut().find(|(p, _)| p == path) {
            Some(found) => found.1 = text,
            None => files.push((path.to_string(), text)),
        }
    }
    let fx = Fixture::new();
    let first_files: Vec<(&str, Option<&str>)> = files
        .iter()
        .map(|(p, t)| (p.as_str(), Some(t.as_str())))
        .collect();
    let links: Vec<(&str, Option<&str>)> = LINKS.iter().map(|(p, c)| (*p, Some(*c))).collect();
    let start = fx.commit(&first_files, &links);
    let formed = legs_table(&["-default", "y", "z"], "n::");
    let form = fx.commit(&[(table, Some(formed.as_str()))], &[]);
    let app_src = fx.commit(
        &[("crates/app/src/main.rs", Some("fn main() { 4; }\n"))],
        &[],
    );
    let core_src = fx.commit(
        &[("crates/core/src/b.rs", Some("pub fn plain() { 5; }\n"))],
        &[],
    );
    let leaf_src = fx.commit(
        &[("crates/leaf/src/lib.rs", Some("pub fn g() { 6; }\n"))],
        &[],
    );
    let unit_test = |n: u32| {
        format!(
            "pub fn plain() {{ 5; }}\n#[cfg(test)]\nmod t {{\n    #[test]\n    fn u() {{ {n} }}\n}}\n"
        )
    };
    let tests_at = |n: u32, text: &str| {
        fx.commit(
            &[
                ("crates/core/src/b.rs", Some(unit_test(n).as_str())),
                ("crates/core/tests/it.rs", Some(text)),
            ],
            &[],
        )
    };
    let core_test = tests_at(1, "// 1\n");
    let core_tests = tests_at(2, "// 2\n");
    let declaring = "fn main() {}\n#[cfg(test)]\nmod t {\n    #[test]\n    fn d() { wz_codegen_build::data_dir(\"crates/leaf/src\"); }\n}\n";
    let declared = fx.commit(&[("crates/app/src/main.rs", Some(declaring))], &[]);
    let leaf_again = fx.commit(
        &[("crates/leaf/src/lib.rs", Some("pub fn g() { 7; }\n"))],
        &[],
    );
    let (main, late) = ("crates/app/src/main.rs", "crates/app/src/late.rs");
    let gated = fx.commit(
        &[
            (
                main,
                Some("#[cfg(feature = \"x\")]\nmod late;\nfn main() {}\n"),
            ),
            (late, Some("// 1\n")),
        ],
        &[],
    );
    let gated_again = fx.commit(&[(late, Some("// 2\n"))], &[]);
    let opened = fx.commit(&[(main, Some("mod late;\nfn main() {}\n"))], &[]);
    let open_again = fx.commit(&[(late, Some("// 3\n"))], &[]);
    let beside = legs_table(&["-default", "y", "z"], "o::");
    let retold = fx.commit(&[(table, Some(beside.as_str()))], &[]);
    let units: Vec<String> = std::iter::once("C1bnl".to_string())
        .chain(
            ["core:*:0", "core:m:::1", "app:*:2", "app:*:3"]
                .iter()
                .map(|leg| format!("C1bnl:{}", row_table::leg_part(leg))),
        )
        .collect();
    let mut dg = Digester::new(fx.root());
    let mut moved = |a: &str, b: &str| -> Vec<usize> {
        (0..units.len())
            .filter(|&n| {
                dg.digest(a, &units[n], Some(reader), None)
                    .expect("a digest")
                    != dg
                        .digest(b, &units[n], Some(reader), None)
                        .expect("a digest")
            })
            .collect()
    };
    assert_eq!(
        moved(&start, &form),
        vec![0, 2],
        "a change of one leg's form moves the lane and that leg's part alone"
    );
    assert_eq!(
        moved(&form, &app_src),
        vec![0, 3, 4],
        "a source of a package moves the legs of that package and none of another"
    );
    assert_eq!(
        moved(&app_src, &core_src),
        vec![0, 1, 2, 3, 4],
        "a source of a dependency moves the legs of every package whose closure holds it"
    );
    assert_eq!(
        moved(&core_src, &leaf_src),
        vec![0, 1, 2, 3],
        "a source of an optional dependency moves no leg whose features leave it off"
    );
    assert_eq!(
        moved(&core_test, &core_tests),
        vec![0, 1, 2],
        "a test of a dependency moves the legs of its own package alone"
    );
    assert_eq!(
        moved(&declared, &leaf_again),
        vec![0, 1, 2, 3, 4],
        "a file a leg's test declares it reads moves that leg, whatever package holds it"
    );
    assert_eq!(
        moved(&gated, &gated_again),
        vec![0, 3],
        "a module a feature gates moves the legs whose form may turn that feature on"
    );
    assert_eq!(
        (moved(&gated_again, &opened), moved(&opened, &open_again)),
        (vec![0, 3, 4], vec![0, 3, 4]),
        "and, gated no more, every leg of its package"
    );
    assert_eq!(
        moved(&open_again, &retold),
        vec![0, 4],
        "a change of any leg of a build moves that build's part alone"
    );
    let mut dg = Digester::new(fx.root());
    let core_leg = row_table::leg_part("core:*:0");
    for bad in [
        "C1bnl:core".to_string(),
        format!("C1bnl:{}", core_leg.replacen("core.", "app.", 1)),
        "C1bnl:core.000000000000".to_string(),
        format!("C1bnl:{}", row_table::leg_part("app:n:::4")),
    ] {
        assert!(
            matches!(
                dg.digest(&start, &bad, Some(reader), None),
                Err(Error::Digest(_))
            ),
            "a part that is no build of the table has no digest: {bad}"
        );
    }
}
