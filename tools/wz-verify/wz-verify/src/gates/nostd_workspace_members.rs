// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `nostd-workspace-members`: the members of the `crates` workspace whose own build switches on
//! `sce-rust-runtime`'s `no_std` or the session core's `rx-lent-only`, derived from the
//! resolved feature graph.
//!
//! The program Layers C1 and C2 of `scripts/run-ci.sh` run, as `scripts/wz-verify.sh
//! nostd_workspace_members`, for the members they exclude. It is the port of the script of the
//! same name, whose output it gave byte for byte; that script is deleted, and the rule is this
//! file's.
//!
//! # The rule
//!
//! `sce-rust-runtime`'s `no_std` and `http-send` are mutually exclusive (a `compile_error!` in
//! the runtime), and `wz-runtime-tokio` pulls `http-send`. So a workspace member whose own
//! dependency declarations switch `no_std` on cannot share a feature-unified graph with the rest:
//! `cargo test --workspace` (Layer C1) and `cargo clippy --workspace` (Layer C2) exclude it, and it
//! is built and tested on a lane of its own. The set is derived, never written down: a hand-kept
//! list missed a member that gained such a dependency, and Layer C1 stopped compiling.
//!
//! The cooperative engine's C library is the second kind (docs/c-abi-engine-and-memory.md, P1):
//! `wz-capi-pico`'s default build names `os-host`, which switches `wz-session-core/rx-lent-only`
//! on, and `wz-runtime-tokio` refuses to be built in a graph that has it. A member whose own build
//! enables `wz-session-core feature "rx-lent-only"` is excluded by the same rule.
//!
//! The predicate is per member: a member is in the set when its OWN build (`cargo tree -p
//! <member>`, its default features and its dev-dependencies, which is what the workspace lanes
//! unify) enables the feature node. A member that merely depends on a forcing crate sits under the
//! node in the unified graph without forcing anything in its own build, so the whole workspace's
//! inverted tree answers too many.
//!
//! One `cargo metadata` of the resolved graph gives the members and each member's closure; a
//! member's tree of a target outside its closure is empty, and no run is made to say so. The
//! trees a run in order would read are started side by side (at most 16 at once: cargo serializes
//! much of each run), and read in that order, a target's tree only when the one before it found
//! nothing, so the answer, and the failure that stops it, are a serial run's.
//!
//! It prints the members, one per line, and their count on stderr, so a lane shows what it
//! excluded; exit 0 with the set (which may be empty), 2 when cargo cannot answer.
//!
//! # Differences from the script
//!
//! 1. `cargo metadata` and `cargo tree` are the corpus's runs, each answered once per process;
//!    the trees started side by side are those answers, read again in order.
//! 2. A cargo that cannot be started, or output that is not JSON, is named in the corpus's words,
//!    where the script names Python's `FileNotFoundError` or `JSONDecodeError`; a cargo a
//!    signal ended "died with a signal", where the script names the signal. A graph whose
//!    `resolve` is not a mapping is named as a missing key, where the script fails with a
//!    `TypeError`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

use serde_json::Value;
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{CargoRun, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads: the cargo graph of the workspace, and no file of the tree beside it.
pub const READS: Reads = Reads {
    graph: true,
    paths: &[],
    env: &[],
    outside: &[],
};

/// The workspace, by its manifest's directory: cargo reads the graph there, where it finds the
/// workspace's cargo configuration.
const WORKSPACE: &str = "crates";
/// The most trees started at once: cargo serializes much of each run, and more gained under a
/// tenth.
const MOST_AT_ONCE: usize = 16;
const TARGET: &str = "sce-rust-runtime";
const FEATURE_NODE: &str = "sce-rust-runtime feature \"no_std\"";
/// The second exclusive feature: the cooperative C library's lent-only receive, which the tokio
/// engine's runtime refuses to share a graph with.
const LENT_TARGET: &str = "wz-session-core";
const LENT_NODE: &str = "wz-session-core feature \"rx-lent-only\"";
/// Each package the tree is inverted at, and the feature node that excludes a member.
const EXCLUSIVE: [(&str, &str); 2] = [(TARGET, FEATURE_NODE), (LENT_TARGET, LENT_NODE)];

/// `cargo tree --prefix depth`: the depth, then the node text.
static LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^(\d+)(.*)$", pyre::NONE));

/// Whether one member's inverted tree has the feature node `node`.
fn enables_node(tree: &str, node: &str) -> bool {
    py::splitlines(tree)
        .iter()
        .filter_map(|raw| LINE.match_(raw))
        .any(|m| py::strip(m.g(2)) == node)
}

/// `str(subprocess.CalledProcessError)` of a cargo run that failed.
fn called_process_error(args: &[&str], code: Option<i32>) -> String {
    let words: Vec<String> = args.iter().map(|a| py::py_repr_str(a)).collect();
    let command = format!("[{}]", words.join(", "));
    match code {
        Some(code) => {
            format!("Command '{command}' returned non-zero exit status {code}.")
        }
        None => format!("Command '{command}' died with a signal."),
    }
}

/// Each member's closure, by package name: the packages its own build can reach.
type Reach = BTreeMap<String, BTreeSet<String>>;

/// `KeyError` as Python words it: the key, quoted.
fn missing(key: &str) -> String {
    py::py_repr_str(key)
}

/// The workspace's resolved graph, every member, feature and platform at once.
fn workspace_graph(corpus: &Corpus) -> Result<Arc<CargoRun>, String> {
    let args = ["--format-version", "1"];
    let run = corpus
        .cargo_metadata(WORKSPACE, &args)
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let words = [&["cargo", "metadata"][..], &args[..]].concat();
        return Err(called_process_error(&words, run.code));
    }
    run.json()?;
    Ok(run)
}

/// The members' package ids, as the graph lists them.
fn member_ids(meta: &Value) -> Result<Vec<&str>, String> {
    meta.get("workspace_members")
        .and_then(Value::as_array)
        .ok_or_else(|| missing("workspace_members"))?
        .iter()
        .map(|id| id.as_str().ok_or_else(|| missing("workspace_members")))
        .collect()
}

/// Each package's name, by its id.
fn names(meta: &Value) -> Result<HashMap<&str, &str>, String> {
    meta.get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| missing("packages"))?
        .iter()
        .map(|p| {
            let id = p
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| missing("id"))?;
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| missing("name"))?;
            Ok((id, name))
        })
        .collect()
}

/// The names of the workspace's members, sorted: the packages of the graph whose id is a
/// member's.
fn workspace_members(meta: &Value) -> Result<Vec<String>, String> {
    let ids: BTreeSet<&str> = member_ids(meta)?.into_iter().collect();
    let mut out = Vec::new();
    for p in meta
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| missing("packages"))?
    {
        let id = p
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("id"))?;
        if ids.contains(id) {
            let name = p
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| missing("name"))?;
            out.push(name.to_string());
        }
    }
    out.sort();
    Ok(out)
}

/// Each member's closure, by package name, in the resolved graph: it holds the member's own
/// graph, so a target outside it is in no tree of that member.
fn closures(meta: &Value) -> Result<Reach, String> {
    let names = names(meta)?;
    let nodes = meta
        .get("resolve")
        .and_then(|r| r.get("nodes"))
        .and_then(Value::as_array)
        .ok_or_else(|| missing("resolve"))?;
    let mut deps: HashMap<&str, Vec<&str>> = HashMap::new();
    for node in nodes {
        let id = node
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| missing("id"))?;
        let edges = node
            .get("deps")
            .and_then(Value::as_array)
            .ok_or_else(|| missing("deps"))?
            .iter()
            .map(|d| {
                d.get("pkg")
                    .and_then(Value::as_str)
                    .ok_or_else(|| missing("pkg"))
            })
            .collect::<Result<Vec<&str>, String>>()?;
        deps.insert(id, edges);
    }
    let mut out = Reach::new();
    for member in member_ids(meta)? {
        let mut seen: BTreeSet<&str> = BTreeSet::from([member]);
        let mut stack = vec![member];
        while let Some(at) = stack.pop() {
            for &dep in deps.get(at).into_iter().flatten() {
                if seen.insert(dep) {
                    stack.push(dep);
                }
            }
        }
        let name = names.get(member).ok_or_else(|| missing(member))?;
        let reached = seen
            .into_iter()
            .map(|id| {
                names
                    .get(id)
                    .map(|n| n.to_string())
                    .ok_or_else(|| missing(id))
            })
            .collect::<Result<BTreeSet<String>, String>>()?;
        out.insert(name.to_string(), reached);
    }
    Ok(out)
}

/// Whether `member`'s tree of `target` can hold anything: a target outside a member's closure
/// has an empty tree, which no run is needed to say.
fn asked(member: &str, target: &str, reach: &Reach) -> bool {
    reach
        .get(member)
        .is_none_or(|closure| closure.contains(target))
}

/// `member`'s own build inverted at `target`; empty when it does not depend on it at all.
fn member_tree(corpus: &Corpus, member: &str, target: &str) -> Result<String, String> {
    let args = [
        "-p", member, "-e", "features", "-i", target, "--prefix", "depth",
    ];
    let run = corpus
        .cargo_tree(WORKSPACE, &args)
        .map_err(|e| e.to_string())?;
    if run.code == Some(0) {
        return Ok(run.stdout.clone());
    }
    if run.stderr.contains("did not match any packages") {
        return Ok(String::new());
    }
    let words = [&["cargo", "tree"][..], &args[..]].concat();
    Err(called_process_error(&words, run.code))
}

/// The members whose own build switches on a feature the workspace graph cannot hold, each
/// member's tree of a target read with `tree`, in the order a run after another reads them: a
/// target's tree only when the one before it found nothing, so the answer, and the failure that
/// stops it, are that order's.
fn found_members(
    members: &[String],
    tree: &dyn Fn(&str, &str) -> Result<String, String>,
    reach: &Reach,
) -> Result<Vec<String>, String> {
    let mut found = Vec::new();
    for member in members {
        for (target, node) in EXCLUSIVE {
            if asked(member, target, reach) && enables_node(&tree(member, target)?, node) {
                found.push(member.clone());
                break;
            }
        }
    }
    Ok(found)
}

/// [`found_members`] of cargo's trees: every tree a run in order could read is started first,
/// side by side (at most `MOST_AT_ONCE`), as the corpus's answers, which the run in order then
/// reads.
fn found_side_by_side(
    corpus: &Corpus,
    members: &[String],
    reach: &Reach,
) -> Result<Vec<String>, String> {
    let wanted: Vec<(&str, &str)> = members
        .iter()
        .flat_map(|m| {
            EXCLUSIVE
                .into_iter()
                .map(move |(target, _)| (m.as_str(), target))
        })
        .filter(|(m, target)| asked(m, target, reach))
        .collect();
    let at_once = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(MOST_AT_ONCE)
        .min(wanted.len());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..at_once {
            scope.spawn(|| {
                while let Some((member, target)) = wanted.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    // Its answer, or its failure, is the corpus's, read below in order.
                    let _ = member_tree(corpus, member, target);
                }
            });
        }
    });
    found_members(members, &|m, target| member_tree(corpus, m, target), reach)
}

fn members(cx: &Context) -> Report {
    let found = cx.corpus().map_err(|e| e.to_string()).and_then(|corpus| {
        let graph = workspace_graph(corpus)?;
        let meta = graph.json()?;
        found_side_by_side(corpus, &workspace_members(meta)?, &closures(meta)?)
    });
    let found = match found {
        Ok(found) => found,
        Err(e) => {
            let mut report = Report::refused(format!(
                "nostd-workspace-members: cargo could not answer: {e}"
            ));
            report.code = 2;
            return report;
        }
    };
    let mut report = Report::default();
    for name in &found {
        report.out(name);
    }
    let listed = if found.is_empty() {
        "none".to_string()
    } else {
        found.join(" ")
    };
    report.err(format!(
        "nostd-workspace-members: {} member(s) force {TARGET}/no_std or {LENT_TARGET}/rx-lent-only: \
         {listed}",
        found.len()
    ));
    report
}

/// A case: the tree, the node, whether it is enabled, and what the case is.
type Case = (String, &'static str, bool, &'static str);

/// The inverted trees the selftest reads.
struct Trees {
    forcing: String,
    std_only: String,
    other_no_std: String,
    lent: String,
    owned: String,
    other_lent: String,
}

fn trees() -> Trees {
    let forcing = [
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        "1sce-rust-runtime feature \"default\"",
        "2wz-session-core v0.1.0 (/x/wz-session-core)",
        "1sce-rust-runtime feature \"no_std\"",
        "2wz-session-core feature \"no_std\"",
        "3wz-runtime-zephyr v0.1.0 (/x/wz-runtime-zephyr)",
    ]
    .join("\n");
    let std_only = [
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        "1sce-rust-runtime feature \"http-send\"",
        "2wz-runtime-tokio v0.1.0 (/x/wz-runtime-tokio)",
    ]
    .join("\n");
    let other_no_std = [
        "0sce-rust-runtime v0.1.0 (/x/runtime)",
        "1wz-session-core feature \"no_std\"",
    ]
    .join("\n");
    let lent = [
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        "1wz-session-core feature \"rx-lent-only\"",
        "2wz-capi-pico feature \"os-host\"",
        "3wz-capi-pico feature \"default\"",
        "4wz-capi-pico v0.1.0 (/x/wz-capi-pico)",
    ]
    .join("\n");
    let owned = [
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        "1wz-session-core feature \"default\"",
        "2wz-runtime-tokio v0.1.0 (/x/wz-runtime-tokio)",
    ]
    .join("\n");
    let other_lent = [
        "0wz-session-core v0.1.0 (/x/wz-session-core)",
        "1wz-capi-coop feature \"rx-lent-only\"",
    ]
    .join("\n");
    Trees {
        forcing,
        std_only,
        other_no_std,
        lent,
        owned,
        other_lent,
    }
}

fn cases() -> Vec<Case> {
    let Trees {
        forcing,
        std_only,
        other_no_std,
        lent,
        owned,
        other_lent,
    } = trees();
    vec![
        (
            forcing,
            FEATURE_NODE,
            true,
            "a member whose build switches the runtime's no_std on",
        ),
        (std_only, FEATURE_NODE, false, "a member whose build is std"),
        (
            other_no_std,
            FEATURE_NODE,
            false,
            "another crate's no_std feature",
        ),
        (
            String::new(),
            FEATURE_NODE,
            false,
            "a member that does not depend on the runtime",
        ),
        (
            lent.clone(),
            LENT_NODE,
            true,
            "a member whose default build names the cooperative engine",
        ),
        (
            owned,
            LENT_NODE,
            false,
            "a member whose session core keeps the owned receive",
        ),
        (
            other_lent,
            LENT_NODE,
            false,
            "another crate's feature of the same name",
        ),
        (
            String::new(),
            LENT_NODE,
            false,
            "a member that does not depend on the session core",
        ),
        (
            lent,
            FEATURE_NODE,
            false,
            "the lent-only receive is not the runtime's no_std",
        ),
    ]
}

fn selftest() -> Report {
    let cases = cases();
    for (tree, node, want, what) in &cases {
        if enables_node(tree, node) != *want {
            return Report::refused(format!(
                "selftest FAIL: {what}: answered {}",
                py_bool(!want)
            ));
        }
    }
    if EXCLUSIVE.map(|(target, _)| target) != [TARGET, LENT_TARGET] {
        return Report::refused(
            "selftest FAIL: the excluded features are the runtime's no_std and the session core's \
             lent-only receive",
        );
    }
    if let Some(failure) = serial_failure() {
        return Report::refused(format!("selftest FAIL: {failure}"));
    }
    let mut report = Report::default();
    report.out(format!(
        "nostd-workspace-members: selftest OK ({} cases)",
        cases.len()
    ));
    report
}

/// What the order of the reads and the closures decide, over fixed trees and a fixed graph: the
/// first that does not hold, or none.
fn serial_failure() -> Option<String> {
    let t = trees();
    let held: Vec<((&str, &str), String)> = vec![
        (("a", TARGET), t.forcing),
        (("b", TARGET), t.std_only),
        (("b", LENT_TARGET), t.lent),
        (("c", TARGET), String::new()),
        (("c", LENT_TARGET), t.owned),
    ];
    let tree = |member: &str, target: &str| -> Result<String, String> {
        held.iter()
            .find(|((m, t), _)| *m == member && *t == target)
            .map(|(_, text)| text.clone())
            .ok_or_else(|| called_process_error(&["cargo", "tree", "-p", member], Some(101)))
    };
    let named = |list: &[&str]| -> Vec<String> { list.iter().map(|s| s.to_string()).collect() };
    // Red if the members named are not those a run one after another names, or a tree that run
    // never reads (the second target of a member the first already excludes) is read.
    if found_members(&named(&["a", "b", "c"]), &tree, &Reach::new()) != Ok(named(&["a", "b"])) {
        return Some("the members named are not a serial run's".into());
    }
    if found_members(&named(&["a", "b", "c", "d"]), &tree, &Reach::new()).is_ok() {
        return Some("a member's tree that fails is not a failure".into());
    }
    // Red if the members are not the workspace's alone, a member's closure is not read off the
    // resolved graph (a dependency of a dependency is in it, a package nothing reaches is not),
    // or a tree outside it is asked for.
    let meta = serde_json::json!({
        "packages": (["b", "a", "x", "y", TARGET].map(|i| serde_json::json!({"id": i, "name": i}))),
        "workspace_members": ["a", "b"],
        "resolve": {"nodes": [
            {"id": "a", "deps": [{"pkg": "x"}]},
            {"id": "x", "deps": [{"pkg": TARGET}]},
            {"id": "b", "deps": [{"pkg": "y"}]},
            {"id": "y", "deps": []},
            {"id": TARGET, "deps": []},
        ]},
    });
    let set = |list: &[&str]| -> BTreeSet<String> { list.iter().map(|s| s.to_string()).collect() };
    let want = Reach::from([
        ("a".to_string(), set(&["a", "x", TARGET])),
        ("b".to_string(), set(&["b", "y"])),
    ]);
    let reach = closures(&meta);
    if workspace_members(&meta) != Ok(named(&["a", "b"])) || reach.as_ref() != Ok(&want) {
        return Some(format!("the closures read {reach:?}"));
    }
    // "d" reaches neither target, and its trees fail when asked for.
    let narrowed = Reach::from([
        ("b".to_string(), set(&["b", LENT_TARGET])),
        ("a".to_string(), set(&[TARGET])),
        ("d".to_string(), set(&["d"])),
    ]);
    if found_members(&named(&["a", "b", "c", "d"]), &tree, &narrowed) != Ok(named(&["a", "b"])) {
        return Some("a tree outside a member's closure was asked for".into());
    }
    None
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

struct NostdWorkspaceMembers;

pub const GATE: &dyn Gate = &NostdWorkspaceMembers;

impl Gate for NostdWorkspaceMembers {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify nostd_workspace_members")
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        members(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// The script's own argv reading: no argument, or `--selftest`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [] => members(cx),
            [mode] if mode == "--selftest" => selftest(),
            [first, ..] => {
                let mut report = Report::refused(format!(
                    "unknown argument {}; expected none or --selftest",
                    py::py_repr_str(first)
                ));
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn nostd_workspace_members_cases_hold() {
        for (tree, node, want, what) in cases() {
            assert_eq!(enables_node(&tree, node), want, "{what}");
        }
        let report = selftest();
        assert_eq!(report.code, 0, "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "nostd-workspace-members: selftest OK (9 cases)\n"
        );
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "nostd_workspace_members");
    }

    #[test]
    fn nostd_workspace_members_reads_in_order_within_each_closure() {
        assert_eq!(serial_failure(), None);
    }

    #[test]
    fn nostd_workspace_members_names_a_graph_without_its_keys() {
        let bare = serde_json::json!({"packages": [], "workspace_members": []});
        assert_eq!(closures(&bare), Err("'resolve'".to_string()));
        assert_eq!(
            workspace_members(&serde_json::json!({})),
            Err("'workspace_members'".to_string())
        );
        let reach = Reach::from([("a".to_string(), BTreeSet::from(["a".to_string()]))]);
        assert!(asked("b", TARGET, &reach) && !asked("a", TARGET, &reach));
    }

    #[test]
    fn nostd_workspace_members_names_a_failed_cargo_as_python_does() {
        assert_eq!(
            called_process_error(&["cargo", "metadata", "--no-deps"], Some(101)),
            "Command '['cargo', 'metadata', '--no-deps']' returned non-zero exit status 101."
        );
    }

    #[test]
    fn nostd_workspace_members_refuses_an_unknown_argument() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &["--check".to_string(), "x".to_string()]);
        assert_eq!(report.code, 2);
        assert_eq!(
            report.stderr,
            "unknown argument '--check'; expected none or --selftest\n"
        );
    }
}
