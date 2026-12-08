// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify parity`: a gate against the script it ports, on the same tree and the same
//! arguments. The script runs as the wiring runs it, `python3 <script> ARGS` in the root (as
//! `scripts/run-ci.sh` calls it), so a sibling module of `scripts/lib` imports as it does there;
//! the gate runs in this process. Their stdout, their stderr and their exit codes are compared byte for byte, and the
//! first line where each stream differs is printed.
//!
//!     wz-verify [--root DIR] parity <gate> [-- ARGS...]
//!     wz-verify [--root DIR] parity --all
//!
//! Without ARGS a gate runs with [`Gate::check_args`]; `--all` runs every registered gate so, but
//! a [`Gate::wired`] one, whose script is no longer a gate, and a retired one, which has no script
//! ([`Origin::Retired`]). Naming either is refused.
//! The scripts run side by side on the machine's cores while the gates run here, one after
//! another, over the one corpus. Exit 0 when every pair agrees, 1 when one does not, 2 for a
//! command line it refuses.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use crate::gate::{Context, Gate, Origin};

/// What one side printed, and its exit code (none when a signal ended it).
#[derive(Debug, PartialEq, Eq)]
pub struct Run {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
}

/// The script `script` (relative to `root`) as the wiring runs it: `python3 <script>` in `root`.
#[expect(
    clippy::disallowed_methods,
    reason = "the script a port is compared against is the other side of the comparison, not an \
              input of the port's run"
)]
pub fn python(root: &Path, script: &str, args: &[String]) -> Run {
    let done = Command::new("python3")
        .arg(script)
        .args(args)
        .current_dir(root)
        .stdin(Stdio::null())
        .output();
    match done {
        Ok(out) => Run {
            stdout: out.stdout,
            stderr: out.stderr,
            code: out.status.code(),
        },
        Err(e) => Run {
            stdout: Vec::new(),
            stderr: format!("wz-verify parity: python3 could not be started: {e}\n").into_bytes(),
            code: None,
        },
    }
}

/// The gate's `main` over `args`, in this process, held to what its port declares it reads as
/// every run of it is (`gate::held_main`).
pub fn rust(gate: &dyn Gate, cx: &Context, args: &[String]) -> Run {
    let report = crate::gate::held_main(gate, cx, args);
    Run {
        stdout: report.stdout.into_bytes(),
        stderr: report.stderr.into_bytes(),
        code: Some(i32::from(report.code)),
    }
}

/// One side's line at a difference, its end of line kept; none where that side has ended.
pub type Line<'a> = Option<&'a [u8]>;

/// The first line where `a` and `b` differ: its 1-based number and each side's line; none
/// when the bytes are equal.
pub fn first_difference<'a>(a: &'a [u8], b: &'a [u8]) -> Option<(usize, Line<'a>, Line<'a>)> {
    if a == b {
        return None;
    }
    let mut left = a.split_inclusive(|&byte| byte == b'\n');
    let mut right = b.split_inclusive(|&byte| byte == b'\n');
    let mut line = 1;
    loop {
        let (x, y) = (left.next(), right.next());
        if x != y {
            return Some((line, x, y));
        }
        line += 1;
    }
}

/// The verdict on one pair, as `parity` prints it: whether they agree, and the lines that say
/// where they do not.
pub fn compare(label: &str, python: &Run, rust: &Run) -> (bool, String) {
    let mut out = String::new();
    let streams = [
        ("stdout", &python.stdout, &rust.stdout),
        ("stderr", &python.stderr, &rust.stderr),
    ];
    let mut equal = python.code == rust.code;
    for (_, a, b) in streams {
        equal &= a == b;
    }
    let _ = writeln!(out, "{label}: {}", if equal { "equal" } else { "differs" });
    for (name, a, b) in streams {
        if let Some((line, x, y)) = first_difference(a, b) {
            let _ = writeln!(out, "  {name} line {line}:");
            let _ = writeln!(out, "    python: {}", shown(x));
            let _ = writeln!(out, "    rust:   {}", shown(y));
        }
    }
    if python.code != rust.code {
        let _ = writeln!(
            out,
            "  exit: python {}, rust {}",
            code(python.code),
            code(rust.code)
        );
    }
    (equal, out)
}

/// A line as `parity` shows it: quoted, so a space or an end of line that differs is seen.
fn shown(line: Option<&[u8]>) -> String {
    match line {
        Some(line) => format!("{:?}", String::from_utf8_lossy(line)),
        None => "(no more output)".to_string(),
    }
}

fn code(code: Option<i32>) -> String {
    code.map_or_else(|| "(a signal)".to_string(), |code| code.to_string())
}

/// Gates, each with the script it is compared with and the arguments both are run with.
pub type Pairs = Vec<(&'static dyn Gate, &'static str, Vec<String>)>;

/// The script `gate` is compared with, or why there is none: a wired gate's script is no longer
/// a gate, and a retired gate has none.
fn script_of(gate: &dyn Gate) -> Result<&'static str, String> {
    let name = gate.name();
    match gate.origin() {
        Origin::Retired(command) => Err(format!(
            "{name} is retired: {command} replaced its script, so there is nothing to compare it \
             with"
        )),
        Origin::Script(script) if gate.wired() => Err(format!(
            "{name} is wired: {script} is no longer a gate, so there is nothing to compare it with"
        )),
        Origin::Script(script) => Ok(script),
    }
}

/// The pairs `parity`'s arguments name, or the message of a usage error.
pub fn pairs(all: &'static [&'static dyn Gate], args: &[String]) -> Result<Pairs, String> {
    let defaults = |gate: &'static dyn Gate| -> Vec<String> {
        gate.check_args()
            .iter()
            .map(|arg| arg.to_string())
            .collect()
    };
    match args {
        [] => Err("name a gate, or --all".to_string()),
        [flag] if flag == "--all" => Ok(all
            .iter()
            .copied()
            .filter_map(|gate| Some((gate, script_of(gate).ok()?, defaults(gate))))
            .collect()),
        [flag, ..] if flag == "--all" => Err("--all takes no other argument".to_string()),
        [name, rest @ ..] => {
            let gate = all
                .iter()
                .copied()
                .find(|gate| gate.name() == name.as_str())
                .ok_or_else(|| format!("no gate is called {name}"))?;
            let script = script_of(gate)?;
            match rest {
                [] => Ok(vec![(gate, script, defaults(gate))]),
                [dashes, given @ ..] if dashes == "--" => Ok(vec![(gate, script, given.to_vec())]),
                [other, ..] => Err(format!("the script's arguments follow --, not {other}")),
            }
        }
    }
}

/// `wz-verify parity ARGS`: print each pair's verdict; the exit code.
pub fn command(cx: &Context, all: &'static [&'static dyn Gate], args: &[String]) -> u8 {
    let pairs = match pairs(all, args) {
        Ok(pairs) => pairs,
        Err(message) => {
            eprintln!("wz-verify parity: error: {message}");
            return 2;
        }
    };
    let scripts: Vec<Mutex<Option<Run>>> = pairs.iter().map(|_| Mutex::new(None)).collect();
    let workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(pairs.len());
    let next = AtomicUsize::new(0);
    let root = cx.root();
    let gates: Vec<Run> = std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some((_, script, args)) = pairs.get(i) else {
                    return;
                };
                let run = python(root, script, args);
                *scripts[i].lock().unwrap_or_else(|p| p.into_inner()) = Some(run);
            });
        }
        pairs
            .iter()
            .map(|(gate, _, args)| rust(*gate, cx, args))
            .collect()
    });
    let mut out = String::new();
    let mut agree = 0;
    for (((gate, _, args), script), gate_run) in pairs.iter().zip(scripts).zip(&gates) {
        let script = script
            .into_inner()
            .unwrap_or_else(|p| p.into_inner())
            .expect("every script ran before the scope ended");
        let label = if args.is_empty() {
            gate.name().to_string()
        } else {
            format!("{} {}", gate.name(), args.join(" "))
        };
        let (equal, text) = compare(&label, &script, gate_run);
        agree += usize::from(equal);
        out.push_str(&text);
    }
    if pairs.len() > 1 {
        let _ = writeln!(out, "parity: {agree} of {} gate(s) equal", pairs.len());
    }
    // A closed pipe ends the printing, not the verdict.
    let _ = std::io::stdout().lock().write_all(out.as_bytes());
    u8::from(agree != pairs.len())
}

#[cfg(test)]
mod tests {
    use super::{compare, first_difference, pairs, python, Run};
    use crate::gate::{Context, Gate, Origin, Report};

    struct Named(Origin, bool);

    impl Gate for Named {
        fn origin(&self) -> Origin {
            self.0
        }

        fn wired(&self) -> bool {
            self.1
        }

        fn check(&self, _cx: &Context) -> Report {
            Report::default()
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    static ALL: &[&dyn Gate] = &[
        &Named(Origin::Script("scripts/lib/a_gate.py"), false),
        &Named(Origin::Script("scripts/lib/b_gate.py"), false),
        &Named(Origin::Retired("wz-verify r_gate"), true),
        &Named(Origin::Script("scripts/lib/w_gate.py"), true),
    ];

    fn run(stdout: &str, stderr: &str, code: i32) -> Run {
        Run {
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
            code: Some(code),
        }
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn the_first_difference_is_the_first_line_that_differs_or_ends() {
        assert_eq!(first_difference(b"a\nb\n", b"a\nb\n"), None);
        assert_eq!(
            first_difference(b"a\nb\nc\n", b"a\nx\nc\n"),
            Some((2, Some(&b"b\n"[..]), Some(&b"x\n"[..])))
        );
        assert_eq!(
            first_difference(b"a\nb\n", b"a\n"),
            Some((2, Some(&b"b\n"[..]), None))
        );
        assert_eq!(
            first_difference(b"a\nb", b"a\nb\n"),
            Some((2, Some(&b"b"[..]), Some(&b"b\n"[..])))
        );
    }

    #[test]
    fn a_pair_agrees_only_on_both_streams_and_the_exit_code() {
        let same = compare("a_gate --check", &run("x\n", "", 0), &run("x\n", "", 0));
        assert_eq!(same, (true, "a_gate --check: equal\n".to_string()));
        let (equal, text) = compare("a_gate", &run("x\ny\n", "e\n", 1), &run("x\nz\n", "e\n", 0));
        assert!(!equal);
        assert_eq!(
            text,
            "a_gate: differs\n  stdout line 2:\n    python: \"y\\n\"\n    rust:   \"z\\n\"\n  exit: python 1, rust 0\n"
        );
        let signal = Run {
            code: None,
            ..run("", "", 0)
        };
        let (equal, text) = compare("a_gate", &signal, &run("", "", 0));
        assert!(!equal && text.ends_with("  exit: python (a signal), rust 0\n"));
    }

    #[test]
    fn a_script_runs_as_the_wiring_runs_it_and_imports_its_sibling() {
        let dir = wz_corpus::scratch::TempDir::new("wz-parity-").unwrap();
        let lib = dir.path.join("scripts/lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("sibling_helper.py"), "WORD = 'from the sibling'\n").unwrap();
        std::fs::write(
            lib.join("a_gate.py"),
            "import os, sys\nimport sibling_helper\nprint(sibling_helper.WORD, sys.argv[1:])\nprint(os.getcwd() == os.path.realpath(sys.argv[2]))\nsys.exit(3)\n",
        )
        .unwrap();
        let root = dir.path.to_string_lossy().into_owned();
        let ran = python(
            &dir.path,
            "scripts/lib/a_gate.py",
            &strings(&["--check", &root]),
        );
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            format!("from the sibling ['--check', '{root}']\nTrue\n")
        );
        assert_eq!(String::from_utf8_lossy(&ran.stderr), "");
        assert_eq!(ran.code, Some(3));
    }

    #[test]
    fn parity_names_its_pairs_or_refuses_the_command_line() {
        let named: Vec<(&str, Vec<String>)> = pairs(ALL, &strings(&["--all"]))
            .unwrap()
            .into_iter()
            .map(|(gate, _, args)| (gate.name(), args))
            .collect();
        assert_eq!(
            named,
            [
                ("a_gate", strings(&["--check"])),
                ("b_gate", strings(&["--check"]))
            ]
        );
        let one = pairs(ALL, &strings(&["b_gate", "--", "--list", "X"])).unwrap();
        assert_eq!(
            (one[0].0.name(), one[0].1, one[0].2.clone()),
            ("b_gate", "scripts/lib/b_gate.py", strings(&["--list", "X"]))
        );
        assert_eq!(
            pairs(ALL, &strings(&["b_gate", "--"])).unwrap()[0].2,
            Vec::<String>::new()
        );
        assert!(pairs(ALL, &[]).is_err());
        assert!(pairs(ALL, &strings(&["--all", "x"])).is_err());
        assert!(pairs(ALL, &strings(&["c_gate"])).is_err());
        assert!(pairs(ALL, &strings(&["a_gate", "--check"])).is_err());
    }

    #[test]
    fn a_wired_or_retired_gate_is_left_out_of_all_and_refused_by_name() {
        let all = pairs(ALL, &strings(&["--all"])).unwrap();
        assert!(all
            .iter()
            .all(|(gate, _, _)| !["w_gate", "r_gate"].contains(&gate.name())));
        assert_eq!(all.len(), 2);
        // Red if a retired gate is compared with a script it no longer has.
        for args in [&["r_gate"][..], &["r_gate", "--", "--check"][..]] {
            assert_eq!(
                pairs(ALL, &strings(args)).err().as_deref(),
                Some(
                    "r_gate is retired: wz-verify r_gate replaced its script, so there is nothing \
                     to compare it with"
                )
            );
        }
        for args in [&["w_gate"][..], &["w_gate", "--", "--check"][..]] {
            let refused = pairs(ALL, &strings(args)).err();
            assert_eq!(
                refused.as_deref(),
                Some(
                    "w_gate is wired: scripts/lib/w_gate.py is no longer a gate, so there is \
                     nothing to compare it with"
                )
            );
        }
    }
}
