// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify`: watching-zenoh's static gates, ported from Python, over one shared corpus.
//!
//!     wz-verify [--root DIR] <gate> [ARGS...]
//!     wz-verify [--root DIR] run <gate>...
//!     wz-verify [--root DIR] parity <gate> [-- ARGS...] | --all
//!     wz-verify [--root DIR] trace <gate> [ARGS...]
//!     wz-verify [--root DIR] change <tree> <parent>...
//!     wz-verify [--root DIR] brings <base> [--but <gate>]...
//!     wz-verify [--root DIR] ask <gate>...
//!     wz-verify [--root DIR] counts <tree>...
//!     wz-verify list
//!
//! `<gate>` is the Python module's name (`policy_read_gate`). It takes the script's own
//! arguments and prints what the script prints, with the script's exit code, so a byte diff of
//! the two outputs is the parity check. `run` holds several gates to the tree in one process,
//! each with the arguments `scripts/run-ci.sh` gives it, which reads, lexes and parses each file
//! once for all of them. `parity` runs a gate and its script on the same arguments and compares
//! the bytes (`parity.rs`). Every run of a gate is held to what its port declares it reads
//! (`gate::held_main`), and a pass is kept by the content it read (`kept.rs`), so the same content
//! is not judged twice. `trace` runs a gate and prints what the run read, one read a line, and
//! exits with the gate's exit code. `change` asks the gates that answer one what a change puts
//! into the tree that no parent of it had (`change.rs`). `brings` asks every gate a change can move the verdict of, and `ask` the gates it names (`brings.rs`). `counts` prints what each gate that holds a
//! count to main's counts in each tree named (`counts.rs`). `list` names every gate and the script it ports, and what a
//! run of it reads where its port declares that (`gate::Reads`). The tree is the git
//! top level of the current directory unless `--root` names one, which may be any directory: one
//! that is no checkout's top level, such as an unpacked archive of a commit, is read from the disk
//! (`Context::corpus`).

#[cfg(test)]
mod apart;
mod base_tree;
mod brings;
mod change;
#[cfg(test)]
mod code;
mod counts;
mod decl;
mod gate;
mod gates;
mod kept;
mod parity;
mod pylib;
mod ssot;
mod text;
mod unmodeled_locks;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, ExitCode};
use std::sync::Arc;

use gate::{default_args, traced_main, Context, Gate, Origin, Report};
use kept::KeptReports;
use wz_corpus::readings::Readings;
use wz_corpus::records::Records;
use wz_corpus::Read;

const USAGE: &str = "usage: wz-verify [--root DIR] <gate> [ARGS...]
       wz-verify [--root DIR] run <gate>...
       wz-verify [--root DIR] parity <gate> [-- ARGS...] | --all
       wz-verify [--root DIR] trace <gate> [ARGS...]
       wz-verify [--root DIR] change <tree> <parent>...
       wz-verify [--root DIR] brings <base> [--but <gate>]...
       wz-verify [--root DIR] ask <gate>...
       wz-verify [--root DIR] counts <tree>...
       wz-verify list
       wz-verify sources
a gate is named by its Python module; `wz-verify list` names them all";

/// The digest of the sources this was built from, which `scripts/wz-verify.sh` gives its build and
/// asks of a binary before it keeps or runs it.
const SOURCES: Option<&str> = option_env!("WZ_VERIFY_SOURCES");

/// By what a gate's words are kept; None in a build `scripts/wz-verify.sh` did not make, which keeps
/// nothing.
fn code() -> Option<kept::Code> {
    SOURCES.map(|_| gates::code_of as kept::Code)
}

/// The machine's readings of the grammar, by the reader this binary has; None where it keeps nothing.
fn readings() -> Option<Arc<Readings>> {
    let records = SOURCES.and_then(|_| Records::of_this_machine("rust-readings"))?;
    Some(Arc::new(Readings::new(records, gates::READER)))
}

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
        return usage_error(
            "wz-verify",
            "name a gate, run, parity, trace, change, brings, ask, counts, list or sources",
        );
    };
    if command == "-h" || command == "--help" {
        println!("{USAGE}");
        return 0;
    }
    if command == "sources" {
        println!("{}", SOURCES.unwrap_or("unknown"));
        return 0;
    }
    let rest: Vec<String> = args.collect();
    if command == "list" {
        return list(&rest);
    }
    let root = match root.map_or_else(toplevel, Ok) {
        Ok(root) => root,
        Err(message) => return usage_error("wz-verify", &message),
    };
    if command == "change" {
        return emit(change::command(&root, gates::ALL, &rest));
    }
    if command == "counts" {
        return emit(counts::command(
            &root,
            gates::ALL,
            &rest,
            code().and_then(|code| counts::Kept::of_this_machine(code, readings()?)),
        ));
    }
    let readings = readings();
    let cx = Context::new(root).keeping(readings.clone());
    let code = answer(&cx, &command, &rest);
    if let Some(readings) = readings {
        readings.keep();
    }
    code
}

/// The exit code of the command, or the gate, `command` over the tree of `cx`.
fn answer(cx: &Context, command: &str, rest: &[String]) -> u8 {
    if command == "run" {
        return run(cx, rest);
    }
    if command == "brings" || command == "ask" {
        let reports = KeptReports::of_this_machine(&cx, SOURCES);
        let code = emit(if command == "ask" {
            brings::ask(gates::ALL, &rest, &reports)
        } else {
            brings::command(&cx, gates::ALL, &rest, &reports)
        });
        reports.keep();
        return code;
    }
    if command == "parity" {
        return parity::command(cx, gates::ALL, rest);
    }
    if command == "trace" {
        return trace(cx, rest);
    }
    match gate(command) {
        Some(gate) => {
            let reports = KeptReports::of_this_machine(cx, code());
            let code = emit(reports.main(gate, rest));
            reports.keep();
            code
        }
        None => usage_error("wz-verify", &format!("no gate is called {command}")),
    }
}

/// The gate whose Python module is `name`.
fn gate(name: &str) -> Option<&'static dyn Gate> {
    gates::ALL.iter().copied().find(|gate| gate.name() == name)
}

/// Every gate and the script it ports, or `retired` where it replaced the script, one per line,
/// with `reads=` and what a run of it reads of the tree where its port declares that: `graph`
/// for the cargo graph, then the paths, or `nothing`; then `env=` and the variables it reads, and `outside=` and what it reads outside
/// the tree, each `;`-separated, where it reads any.
fn list(args: &[String]) -> u8 {
    if let Some(extra) = args.first() {
        return usage_error("wz-verify list", &format!("takes no argument: {extra}"));
    }
    let mut out = String::new();
    for gate in gates::ALL {
        let origin = match gate.origin() {
            Origin::Script(script) => script,
            Origin::Retired(_) => "retired",
        };
        out.push_str(&format!("{} {origin}", gate.name()));
        if let Some(reads) = gate.reads() {
            let items: Vec<&str> = reads
                .graph
                .then_some("graph")
                .into_iter()
                .chain(reads.paths.iter().copied())
                .collect();
            let items = if items.is_empty() {
                "nothing".to_string()
            } else {
                items.join(",")
            };
            out.push_str(&format!(" reads={items}"));
            if !reads.env.is_empty() {
                out.push_str(&format!(" env={}", reads.env.join(";")));
            }
            if !reads.outside.is_empty() {
                out.push_str(&format!(" outside={}", reads.outside.join(";")));
            }
        }
        out.push('\n');
    }
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    0
}

/// Several gates, each with the arguments `scripts/run-ci.sh` gives it, over one corpus, in the
/// order named; the highest exit code of them.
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
    let reports = KeptReports::of_this_machine(cx, code());
    let code = gates
        .into_iter()
        .map(|gate| emit(reports.main(gate, &default_args(gate))))
        .fold(0, u8::max);
    reports.keep();
    code
}

/// One gate over its arguments, printing what the run read in place of what the gate printed:
/// `path`, `listing`, `graph`, `env` or `outside`, a space and what was read. The gate's exit
/// code, which is not held to its declaration, so what a run reads can be read before it is
/// declared.
fn trace(cx: &Context, args: &[String]) -> u8 {
    let Some((name, argv)) = args.split_first() else {
        return usage_error("wz-verify trace", "name the gate to trace");
    };
    let Some(gate) = gate(name) else {
        return usage_error("wz-verify trace", &format!("no gate is called {name}"));
    };
    let (report, reads) = traced_main(gate, cx, argv);
    let mut out = String::new();
    for read in &reads {
        let (kind, what) = match read {
            Read::Path(path) => ("path", path),
            Read::Listing(dir) => ("listing", dir),
            Read::Graph(dir) => ("graph", dir),
            Read::Env(name) => ("env", name),
            Read::Outside(what) => ("outside", what),
        };
        out.push_str(&format!("{kind} {what}\n"));
    }
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    report.code
}

/// Print a report; its exit code.
fn emit(report: Report) -> u8 {
    // A closed pipe on either stream ends the printing, not the verdict.
    let _ = std::io::stdout().lock().write_all(report.stdout.as_bytes());
    let _ = std::io::stderr().lock().write_all(report.stderr.as_bytes());
    report.code
}

fn usage_error(prog: &str, message: &str) -> u8 {
    eprintln!("{prog}: error: {message}");
    2
}

/// The git top level of the current directory.
#[expect(
    clippy::disallowed_methods,
    reason = "where the tree is is asked before any run, and every run records it as its location"
)]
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
    use super::{cli, gate};
    use crate::gate::Context;
    use crate::gates::ALL;
    use std::path::PathBuf;

    #[test]
    fn every_gate_is_found_by_its_python_module_once() {
        for g in ALL {
            assert_eq!(gate(g.name()).unwrap().origin(), g.origin());
        }
        assert!(gate("policy_read_gate").is_some());
        assert!(gate("policy-read").is_none());
        assert!(gate("nothing").is_none());
    }

    #[test]
    fn a_gate_without_a_mode_or_with_a_flag_it_does_not_take_is_a_usage_error() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let policy = gate("policy_read_gate").unwrap();
        let none = policy.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert_eq!(
            none.stderr,
            "usage: wz-verify policy_read_gate [-h] [--check] [--selftest]\n\
             wz-verify policy_read_gate: error: state --check or --selftest\n"
        );
        assert_eq!(policy.main(&cx, &["--list".to_string()]).code, 2);
        let bogus = policy.main(&cx, &["--bogus".to_string(), "x".to_string()]);
        assert_eq!(bogus.code, 2);
        assert!(bogus
            .stderr
            .ends_with("error: unrecognized arguments: --bogus x\n"));
    }

    #[test]
    fn the_command_line_refuses_an_unknown_gate_and_a_list_with_arguments() {
        let root = || vec!["--root".to_string(), "/nonexistent".to_string()];
        let mut unknown = root();
        unknown.push("nothing".into());
        assert_eq!(cli(unknown), 2);
        let mut run = root();
        run.extend(["run".to_string(), "nothing".to_string()]);
        assert_eq!(cli(run), 2);
        assert_eq!(cli(vec!["run".into()]), 2);
        let mut trace = root();
        trace.push("trace".into());
        assert_eq!(cli(trace.clone()), 2);
        trace.push("nothing".into());
        assert_eq!(cli(trace), 2);
        assert_eq!(cli(vec!["list".into(), "x".into()]), 2);
        assert_eq!(cli(vec![]), 2);
    }
}
