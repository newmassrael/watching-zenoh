// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
//! `wz-plan`: the entry points `scripts/verify-once.sh` calls, with the Python's arguments,
//! output and exit codes.
//!
//!     wz-plan [--root DIR] plan|units|record|summary ...    (`gate_ledger.py`)
//!     wz-plan [--root DIR] lane-digest ...                   (`lane_digest.py`)
//!     wz-plan [--root DIR] parity [-- ARGS...]               (`wz_plan::parity`)
//!
//! The root defaults to the top level of the checkout the command runs in.

use std::path::{Path, PathBuf};
use wz_corpus::py::{dumps, Dump};
use wz_plan::digest::{self, Digester, Tables};
use wz_plan::error::Error;
use wz_plan::ledger::{self, LaneDigest, Provider};
use wz_plan::parity;

/// One option of a command, as argparse declares it.
struct Opt {
    name: &'static str,
    takes: bool,
    choices: &'static [&'static str],
    required: bool,
}

const fn flag(name: &'static str) -> Opt {
    Opt {
        name,
        takes: false,
        choices: &[],
        required: false,
    }
}

const fn value(name: &'static str) -> Opt {
    Opt {
        name,
        takes: true,
        choices: &[],
        required: false,
    }
}

const fn needed(name: &'static str) -> Opt {
    Opt {
        name,
        takes: true,
        choices: &[],
        required: true,
    }
}

/// A command line that argparse refuses: its message, printed after the usage, exit 2.
struct Usage {
    prog: String,
    message: String,
}

type Given = Vec<(&'static str, Option<String>)>;

fn looks_negative(arg: &str) -> bool {
    arg.strip_prefix('-')
        .is_some_and(|n| !n.is_empty() && n.parse::<f64>().is_ok())
}

/// argparse's reading of `args` against `opts`: exact names, unique prefixes, `--name=value`.
fn parse(prog: &str, opts: &[Opt], args: &[String]) -> Result<Given, Usage> {
    let fail = |message: String| Usage {
        prog: prog.to_string(),
        message,
    };
    let mut given: Given = Vec::new();
    let mut extra: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = &args[i];
        i += 1;
        if !arg.starts_with("--") || arg == "--" {
            extra.push(arg.clone());
            continue;
        }
        let (word, inline) = match arg.split_once('=') {
            Some((w, v)) => (w, Some(v.to_string())),
            None => (arg.as_str(), None),
        };
        let opt = match opts.iter().find(|o| o.name == word) {
            Some(o) => o,
            None => {
                let near: Vec<&Opt> = opts.iter().filter(|o| o.name.starts_with(word)).collect();
                match near.as_slice() {
                    [one] => *one,
                    [] => {
                        extra.push(arg.clone());
                        continue;
                    }
                    many => {
                        let names = many.iter().map(|o| o.name).collect::<Vec<_>>().join(", ");
                        return Err(fail(format!(
                            "ambiguous option: {word} could match {names}"
                        )));
                    }
                }
            }
        };
        if !opt.takes {
            if inline.is_some() {
                return Err(fail(format!(
                    "argument {}: ignored explicit argument '{}'",
                    opt.name,
                    inline.unwrap_or_default()
                )));
            }
            given.push((opt.name, None));
            continue;
        }
        let v = match inline {
            Some(v) => v,
            None => match args.get(i) {
                Some(next) if !next.starts_with('-') || looks_negative(next) || next == "-" => {
                    i += 1;
                    next.clone()
                }
                _ => {
                    return Err(fail(format!(
                        "argument {}: expected one argument",
                        opt.name
                    )))
                }
            },
        };
        if !opt.choices.is_empty() && !opt.choices.contains(&v.as_str()) {
            let choose = opt
                .choices
                .iter()
                .map(|c| format!("'{c}'"))
                .collect::<Vec<_>>()
                .join(", ");
            return Err(fail(format!(
                "argument {}: invalid choice: '{v}' (choose from {choose})",
                opt.name
            )));
        }
        given.push((opt.name, Some(v)));
    }
    if !extra.is_empty() {
        return Err(fail(format!("unrecognized arguments: {}", extra.join(" "))));
    }
    let missing: Vec<&str> = opts
        .iter()
        .filter(|o| o.required && !given.iter().any(|(n, _)| *n == o.name))
        .map(|o| o.name)
        .collect();
    if !missing.is_empty() {
        return Err(fail(format!(
            "the following arguments are required: {}",
            missing.join(", ")
        )));
    }
    Ok(given)
}

/// The last value given for an option (argparse keeps the last), or None.
fn get(given: &Given, name: &str) -> Option<String> {
    given
        .iter()
        .rev()
        .find(|(n, _)| *n == name)
        .and_then(|(_, v)| v.clone())
}

fn has(given: &Given, name: &str) -> bool {
    given.iter().any(|(n, _)| *n == name)
}

fn ids_of(text: &str) -> Vec<String> {
    text.split(',')
        .filter(|i| !i.is_empty())
        .map(String::from)
        .collect()
}

const MODES: &[&str] = &ledger::MODES;

fn out(line: &str) {
    println!("{line}");
}

fn err(line: &str) {
    eprintln!("{line}");
}

/// `gate_ledger.main` after the arguments are read.
fn ledger_command(root: &Path, cmd: &str, given: &Given) -> Result<i32, Error> {
    let mut provider = LaneDigest::new(root);
    let p: &mut dyn Provider = &mut provider;
    match cmd {
        "plan" => {
            let mode = get(given, "--mode").unwrap_or_else(|| "changed".into());
            let reason = get(given, "--reason").filter(|r| !r.is_empty());
            if reason.is_some() && mode != "all" {
                return Err(Error::Ledger(
                    "--reason is the reason of a whole run, given with --mode all".into(),
                ));
            }
            let base = get(given, "--base").unwrap_or_else(|| "origin/main".into());
            let head = get(given, "--head").unwrap_or_else(|| "HEAD".into());
            let tier = get(given, "--tier");
            let plan = ledger::make_tier_plan(
                root,
                p,
                &mode,
                &base,
                &head,
                reason.as_deref(),
                tier.as_deref(),
            )?;
            ledger::print_plan(&plan, Some(p), &mut |l| out(l), &mut |l| err(l))?;
            if plan.refused {
                return Ok(3);
            }
            if let Some(path) = get(given, "--ids-out").filter(|p| !p.is_empty()) {
                std::fs::write(&path, plan.to_run().join(","))
                    .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
            }
            if let Some(path) = get(given, "--flaky-out").filter(|p| !p.is_empty()) {
                std::fs::write(&path, plan.flaky().join(","))
                    .map_err(|e| Error::Uncaught(format!("OSError: {e}")))?;
            }
            Ok(if !plan.to_run().is_empty() {
                1
            } else if !plan.flaky().is_empty() {
                4
            } else {
                0
            })
        }
        "units" => {
            let head = get(given, "--head").unwrap_or_else(|| "HEAD".into());
            for unit in ledger::units_for_root(
                root,
                p,
                &head,
                &ids_of(&get(given, "--ids").unwrap_or_default()),
            )? {
                out(&dumps(&unit, Dump::COMPACT));
            }
            Ok(0)
        }
        "record" => {
            let head = get(given, "--head").unwrap_or_else(|| "HEAD".into());
            let started = get(given, "--started")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(ledger::now);
            let results = PathBuf::from(get(given, "--results").unwrap_or_default());
            let kept = match get(given, "--log").filter(|l| !l.is_empty()) {
                None => None,
                Some(path) => {
                    let kept = ledger::keep_log(root, Path::new(&path))?;
                    if kept.is_none() {
                        err(&format!(
                            "gate-ledger: no log at {path}; the receipts name none"
                        ));
                    }
                    kept
                }
            };
            ledger::record_on(
                root,
                p,
                &get(given, "--mode").unwrap_or_default(),
                &head,
                &results,
                &ids_of(&get(given, "--ids").unwrap_or_default()),
                get(given, "--reason").as_deref(),
                &started,
                None,
                kept.as_ref(),
                &mut |l| out(l),
                &mut |l| err(l),
            )
        }
        _ => {
            let base = get(given, "--base").unwrap_or_else(|| "origin/main".into());
            let head = get(given, "--head").unwrap_or_else(|| "HEAD".into());
            for line in ledger::summary_lines(root, p, &base, &head)? {
                out(&line);
            }
            Ok(0)
        }
    }
}

const LEDGER_PLAN: &[Opt] = &[
    Opt {
        name: "--mode",
        takes: true,
        choices: MODES,
        required: false,
    },
    value("--base"),
    value("--head"),
    value("--reason"),
    Opt {
        name: "--tier",
        takes: true,
        choices: &ledger::TIERS,
        required: false,
    },
    value("--ids-out"),
    value("--flaky-out"),
];
const LEDGER_UNITS: &[Opt] = &[value("--head"), needed("--ids")];
const LEDGER_RECORD: &[Opt] = &[
    Opt {
        name: "--mode",
        takes: true,
        choices: MODES,
        required: true,
    },
    value("--head"),
    needed("--results"),
    needed("--ids"),
    value("--reason"),
    value("--started"),
    value("--log"),
];
const LEDGER_SUMMARY: &[Opt] = &[value("--base"), value("--head")];
const DIGEST_OPTS: &[Opt] = &[
    value("--root"),
    value("--rev"),
    value("--base"),
    value("--head"),
    flag("--selftest"),
    flag("--check"),
    flag("--lanes"),
    value("--digest"),
    flag("--digests"),
    value("--record"),
    value("--explain"),
    value("--tests"),
    flag("--select"),
];
const DIGEST_GROUP: [&str; 9] = [
    "--selftest",
    "--check",
    "--lanes",
    "--digest",
    "--digests",
    "--record",
    "--explain",
    "--tests",
    "--select",
];

/// `lane_digest.main` after the arguments are read.
fn digest_command(root: &Path, given: &Given) -> Result<i32, Usage> {
    let fail = |message: String| Usage {
        prog: "wz-plan lane-digest".into(),
        message,
    };
    let chosen: Vec<&str> = DIGEST_GROUP
        .iter()
        .copied()
        .filter(|g| has(given, g))
        .collect();
    if chosen.is_empty() {
        return Err(fail(format!(
            "one of the arguments {} is required",
            DIGEST_GROUP.join(" ")
        )));
    }
    if let [first, second, ..] = chosen.as_slice() {
        // argparse names the later of the two against the earlier one on the command line.
        let pos = |name: &str| given.iter().position(|(n, _)| *n == name).unwrap_or(0);
        let (a, b) = if pos(first) < pos(second) {
            (second, first)
        } else {
            (first, second)
        };
        return Err(fail(format!("argument {a}: not allowed with argument {b}")));
    }
    let root = get(given, "--root")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.to_path_buf());
    let rev = get(given, "--rev").unwrap_or_else(|| "HEAD".into());
    let head = get(given, "--head").unwrap_or_else(|| "HEAD".into());
    let base = get(given, "--base").filter(|b| !b.is_empty());
    if has(given, "--selftest") {
        eprintln!("lane_digest: the selftest is this crate's tests: cargo test -p wz-plan digest_");
        return Ok(2);
    }
    let finish = |got: Result<(), Error>| -> i32 {
        match got {
            Ok(()) => 0,
            Err(Error::Digest(m) | Error::Graph(m) | Error::Git(m)) => {
                eprintln!("lane_digest: {m}");
                2
            }
            Err(other) => uncaught(&other),
        }
    };
    if has(given, "--check") {
        return Ok(match digest::check(&root) {
            Ok(rc) => rc,
            Err(e) => uncaught(&e),
        });
    }
    let truthy = |name: &str| get(given, name).filter(|v| !v.is_empty());
    let (digest_id, record_id, explain_id) =
        (truthy("--digest"), truthy("--record"), truthy("--explain"));
    let tests_id = truthy("--tests");
    if (explain_id.is_some() || tests_id.is_some() || has(given, "--select")) && base.is_none() {
        return Err(fail(
            "--explain, --tests and --select compare two trees: give --base".into(),
        ));
    }
    let mut dg = Digester::new(&root);
    let got = (|| -> Result<(), Error> {
        if has(given, "--lanes") {
            for u in dg.lanes(&rev, &Tables::default(), None, true)? {
                out(&dumps(&u, Dump::SORTED_COMPACT));
            }
        } else if let Some(id) = digest_id {
            out(&dg.digest(&rev, &id, None, None)?);
        } else if has(given, "--digests") {
            for (id, value) in dg.digests(&rev, None, &Tables::default())? {
                out(&format!("{id} {value}"));
            }
        } else if let Some(id) = record_id {
            out(&dumps(&dg.record(&rev, &id, None, None)?, Dump::RECORD));
        } else if let Some(id) = explain_id {
            out(&dg.explain(base.as_deref().unwrap_or("None"), &head, &id, None)?);
        } else if let Some(id) = tests_id {
            let narrowed = dg.narrow_tests(base.as_deref().unwrap_or("None"), &head, &id, None)?;
            for (package, target, prefix) in narrowed.tests.iter().flatten() {
                out(&format!("{package}|{target}|{prefix}"));
            }
            let how = match &narrowed.tests {
                None => "runs whole".to_string(),
                Some(t) => format!("runs {} module filter(s)", t.len()),
            };
            eprintln!("lane_digest: {id} {how}: {}", narrowed.why);
        } else {
            // Python's `None` base, as an empty option leaves it, is read as the ref "None".
            for id in dg.select(
                base.as_deref().unwrap_or("None"),
                &head,
                None,
                &Tables::default(),
            )? {
                out(&id);
            }
        }
        Ok(())
    })();
    Ok(finish(got))
}

/// An error the Python lets through as a traceback: exit 1.
fn uncaught(error: &Error) -> i32 {
    eprintln!("wz-plan: uncaught {}: {}", kind(error), error.message());
    1
}

fn kind(error: &Error) -> &'static str {
    match error {
        Error::Git(_) => "GitError",
        Error::Digest(_) => "DigestError",
        Error::Graph(_) => "GraphError",
        Error::Ledger(_) => "LedgerError",
        Error::Uncaught(_) => "exception",
    }
}

const USAGE: &str =
    "usage: wz-plan [--root DIR] {plan,units,record,summary,lane-digest,parity} ...";

fn toplevel() -> Option<PathBuf> {
    let done = std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .ok()?;
    let line = String::from_utf8(done.stdout).ok()?;
    (done.status.success() && !line.trim().is_empty())
        .then(|| PathBuf::from(line.trim_end_matches('\n')))
}

fn run(args: Vec<String>) -> i32 {
    let mut rest = args.as_slice();
    let mut root: Option<PathBuf> = None;
    loop {
        match rest {
            [flag, dir, tail @ ..] if flag == "--root" => {
                root = Some(PathBuf::from(dir));
                rest = tail;
            }
            [flag, tail @ ..] if flag.starts_with("--root=") => {
                root = Some(PathBuf::from(&flag["--root=".len()..]));
                rest = tail;
            }
            _ => break,
        }
    }
    let Some((cmd, tail)) = rest.split_first() else {
        eprintln!("{USAGE}");
        return 2;
    };
    // Its arguments after -- are a run's, which the port reads itself.
    if cmd == "parity" {
        let Some(root) = root.or_else(toplevel) else {
            eprintln!("wz-plan: not in a git checkout: give --root");
            return 2;
        };
        return match std::env::current_exe() {
            Ok(exe) => parity::command(&root, &exe, tail),
            Err(e) => {
                eprintln!("wz-plan parity: this program's own path is unknown: {e}");
                2
            }
        };
    }
    if tail.iter().any(|a| a == "-h" || a == "--help") || cmd == "-h" || cmd == "--help" {
        println!("{USAGE}");
        return 0;
    }
    let opts: &[Opt] = match cmd.as_str() {
        "plan" => LEDGER_PLAN,
        "units" => LEDGER_UNITS,
        "record" => LEDGER_RECORD,
        "summary" => LEDGER_SUMMARY,
        "lane-digest" => DIGEST_OPTS,
        other => {
            eprintln!("{USAGE}\nwz-plan: error: argument command: invalid choice: '{other}' (choose from 'plan', 'units', 'record', 'summary', 'lane-digest', 'parity')");
            return 2;
        }
    };
    let prog = format!("wz-plan {cmd}");
    let usage = |u: Usage| {
        eprintln!("usage: {}\n{}: error: {}", u.prog, u.prog, u.message);
        2
    };
    let given = match parse(&prog, opts, tail) {
        Ok(given) => given,
        Err(u) => return usage(u),
    };
    let Some(root) = root.or_else(toplevel) else {
        eprintln!("wz-plan: not in a git checkout: give --root");
        return 2;
    };
    if cmd == "lane-digest" {
        return digest_command(&root, &given).unwrap_or_else(usage);
    }
    if std::env::var_os("LC_ALL").is_none() {
        std::env::set_var("LC_ALL", "C");
    }
    match ledger_command(&root, cmd, &given) {
        Ok(rc) => rc,
        Err(Error::Ledger(m)) => {
            eprintln!("gate-ledger: {m}");
            2
        }
        Err(other) => uncaught(&other),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(args));
}
