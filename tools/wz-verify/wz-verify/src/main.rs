// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify`: the static gates that read the Rust corpus, over one shared corpus.
//!
//!     wz-verify [--root DIR] policy-read [--check] [--selftest]
//!     wz-verify [--root DIR] limit-read [--check] [--selftest] [--list [LIMIT]]
//!     wz-verify [--root DIR] run <gate>...
//!
//! A gate's subcommand takes the flags of the Python gate it ports and prints what it prints, so
//! a byte diff of the two outputs is the parity check. `run` holds several gates to the tree in
//! one process, which lexes and parses each file once for all of them. The tree is the git top
//! level of the current directory unless `--root` names one.

mod decl;
mod gate;
mod limit_read;
mod policy_read;
mod text;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

use gate::{Context, Gate, Report};

/// Every gate, by the name its subcommand takes.
const GATES: &[&dyn Gate] = &[&policy_read::PolicyRead, &limit_read::LimitRead];

const USAGE: &str = "usage: wz-verify [--root DIR] <gate> [--check] [--selftest] [--list [NAME]]
       wz-verify [--root DIR] run <gate>...
gates: policy-read, limit-read";

fn main() -> ExitCode {
    ExitCode::from(cli(std::env::args().skip(1).collect()))
}

fn cli(args: Vec<String>) -> u8 {
    let mut args = args.into_iter().peekable();
    let mut root = None;
    while let Some(arg) = args.peek() {
        if arg == "--root" {
            args.next();
            match args.next() {
                Some(dir) => root = Some(PathBuf::from(dir)),
                None => return usage_error("wz-verify", "--root takes a directory"),
            }
        } else if let Some(dir) = arg.strip_prefix("--root=") {
            root = Some(PathBuf::from(dir));
            args.next();
        } else {
            break;
        }
    }
    let Some(command) = args.next() else {
        return usage_error("wz-verify", "name a gate, or run");
    };
    if command == "-h" || command == "--help" {
        println!("{USAGE}");
        return 0;
    }
    let rest: Vec<String> = args.collect();
    let root = match root.map_or_else(toplevel, Ok) {
        Ok(root) => root,
        Err(message) => return usage_error("wz-verify", &message),
    };
    let cx = Context::new(root);
    if command == "run" {
        return run(&cx, &rest);
    }
    match gate(&command) {
        Some(gate) => run_gate(gate, &cx, &rest),
        None => usage_error("wz-verify", &format!("no gate is called {command}")),
    }
}

fn gate(name: &str) -> Option<&'static dyn Gate> {
    GATES.iter().copied().find(|gate| gate.name() == name)
}

/// One gate, as its Python command line runs it: `--selftest` first, then `--list`, then
/// `--check`.
fn run_gate(gate: &dyn Gate, cx: &Context, args: &[String]) -> u8 {
    let prog = format!("wz-verify {}", gate.name());
    let usage = if gate.lists() {
        format!("usage: {prog} [-h] [--check] [--selftest] [--list [LIMIT]]")
    } else {
        format!("usage: {prog} [-h] [--check] [--selftest]")
    };
    let (mut check, mut selftest, mut list) = (false, false, None);
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--check" => check = true,
            "--selftest" => selftest = true,
            "-h" | "--help" => {
                println!("{usage}");
                return 0;
            }
            "--list" if gate.lists() => match args.get(i + 1) {
                Some(next) if !next.starts_with('-') => {
                    list = Some(next.clone());
                    i += 1;
                }
                _ => list = Some(String::new()),
            },
            _ => match arg.strip_prefix("--list=") {
                Some(which) if gate.lists() => list = Some(which.to_string()),
                _ => {
                    eprintln!("{usage}");
                    return usage_error(&prog, &format!("unrecognized arguments: {arg}"));
                }
            },
        }
        i += 1;
    }
    if selftest {
        return emit(gate.selftest(cx));
    }
    if let Some(which) = list {
        return emit(gate.list(cx, &which));
    }
    if !check {
        eprintln!("{usage}");
        let wanted = if gate.lists() {
            "state --check, --selftest or --list"
        } else {
            "state --check or --selftest"
        };
        return usage_error(&prog, wanted);
    }
    emit(gate.check(cx))
}

/// Several gates' `--check` over one corpus, in the order named; failed when any fails.
fn run(cx: &Context, names: &[String]) -> u8 {
    if names.is_empty() {
        return usage_error("wz-verify run", "name the gates to run");
    }
    let mut gates = Vec::new();
    for name in names {
        match gate(name) {
            Some(gate) => gates.push(gate),
            None => return usage_error("wz-verify run", &format!("no gate is called {name}")),
        }
    }
    gates
        .into_iter()
        .map(|gate| emit(gate.check(cx)))
        .fold(0, u8::max)
}

/// Print a report; its exit status.
fn emit(report: Report) -> u8 {
    // A closed pipe on either stream ends the printing, not the verdict.
    let _ = std::io::stdout().lock().write_all(report.stdout.as_bytes());
    let _ = std::io::stderr().lock().write_all(report.stderr.as_bytes());
    u8::from(report.failed)
}

fn usage_error(prog: &str, message: &str) -> u8 {
    eprintln!("{prog}: error: {message}");
    2
}

/// The git top level of the current directory.
fn toplevel() -> Result<PathBuf, String> {
    let out = Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| format!("git rev-parse: {e}"))?;
    if !out.status.success() {
        return Err("the current directory is in no git work tree; name one with --root".into());
    }
    Ok(PathBuf::from(String::from_utf8_lossy(&out.stdout).trim()))
}

#[cfg(test)]
mod tests {
    use super::{gate, run_gate, GATES};
    use crate::gate::Context;
    use std::path::PathBuf;

    #[test]
    fn every_gate_is_found_by_its_name_once() {
        for g in GATES {
            assert_eq!(gate(g.name()).unwrap().name(), g.name());
        }
        let mut names: Vec<_> = GATES.iter().map(|g| g.name()).collect();
        names.dedup();
        assert_eq!(names, ["policy-read", "limit-read"]);
        assert!(gate("nothing").is_none());
    }

    #[test]
    fn a_gate_without_a_mode_or_with_a_flag_it_does_not_take_is_a_usage_error() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let policy = gate("policy-read").unwrap();
        assert_eq!(run_gate(policy, &cx, &[]), 2);
        assert_eq!(run_gate(policy, &cx, &["--list".to_string()]), 2);
        assert_eq!(run_gate(policy, &cx, &["--bogus".to_string()]), 2);
    }
}
