// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `nostd-workspace-members`: the members of the `crates` workspace whose own build switches on
//! `sce-rust-runtime`'s `no_std` or the session core's `rx-lent-only`, derived from the
//! resolved feature graph.
//!
//! The gate `scripts/lib/workspace-check-gate.sh` and Layers C1, C1cap, C1ns and C2 of
//! `scripts/run-ci.sh` run, as `scripts/wz-verify.sh nostd_workspace_members`. It is the port of
//! the script of the same name, whose output it gave byte for byte; that script is deleted, and the
//! rule is this file's.
//!
//! # The rule
//!
//! The members of the `crates` workspace whose own build (`cargo tree -p <member>`, its default
//! features and its dev-dependencies) enables `sce-rust-runtime`'s `no_std` or the session core's
//! `rx-lent-only` cannot share a feature-unified graph with `wz-runtime-tokio`, so the workspace
//! lanes exclude them and test them on their own lanes. The set is derived per member from the
//! resolved feature graph, never written by hand.
//!
//! # Differences from the script
//!
//! 1. `cargo metadata` and `cargo tree` are the corpus's runs, each answered once per process.
//! 2. A cargo that cannot be started, or output that is not JSON, is named in the corpus's words,
//!    where the script names Python's `FileNotFoundError` or `JSONDecodeError`; a cargo a
//!    signal ended "died with a signal", where the script names the signal.

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use std::sync::LazyLock;

use serde_json::Value;

use crate::gate::{Context, Gate, Report};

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

/// The names of the workspace's members, sorted.
fn workspace_members(corpus: &Corpus) -> Result<Vec<String>, String> {
    let args = ["--no-deps", "--format-version", "1"];
    let run = corpus
        .cargo_metadata("crates", &args)
        .map_err(|e| e.to_string())?;
    if run.code != Some(0) {
        let words = [&["cargo", "metadata"][..], &args[..]].concat();
        return Err(called_process_error(&words, run.code));
    }
    let meta = run.json()?;
    let packages = meta
        .get("packages")
        .and_then(Value::as_array)
        .ok_or_else(|| "'packages'".to_string())?;
    let mut names = packages
        .iter()
        .map(|p| {
            p.get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| "'name'".to_string())
        })
        .collect::<Result<Vec<_>, _>>()?;
    names.sort();
    Ok(names)
}

/// `member`'s own build inverted at `target`; empty when it does not depend on it at all.
fn member_tree(corpus: &Corpus, member: &str, target: &str) -> Result<String, String> {
    let args = [
        "-p", member, "-e", "features", "-i", target, "--prefix", "depth",
    ];
    let run = corpus
        .cargo_tree("crates", &args)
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

/// Whether `member`'s own build switches on a feature the workspace graph cannot hold.
fn excluded(corpus: &Corpus, member: &str) -> Result<bool, String> {
    for (target, node) in EXCLUSIVE {
        if enables_node(&member_tree(corpus, member, target)?, node) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn members(cx: &Context) -> Report {
    let found = cx.corpus().map_err(|e| e.to_string()).and_then(|corpus| {
        let mut found = Vec::new();
        for member in workspace_members(corpus)? {
            if excluded(corpus, &member)? {
                found.push(member);
            }
        }
        Ok(found)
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

fn cases() -> Vec<Case> {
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
    let mut report = Report::default();
    report.out(format!(
        "nostd-workspace-members: selftest OK ({} cases)",
        cases.len()
    ));
    report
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
    fn python(&self) -> &'static str {
        "scripts/lib/nostd_workspace_members.py"
    }

    fn wired(&self) -> bool {
        true
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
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
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "nostd_workspace_members");
    }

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
