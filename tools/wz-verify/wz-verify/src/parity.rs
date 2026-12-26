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

use wz_corpus::parity::{compare, Run};

use crate::gate::{Context, Gate, Origin};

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
    Run::of(done, "wz-verify parity: python3")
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
#[expect(
    clippy::disallowed_methods,
    reason = "the threads run the scripts, whose reads no run here records"
)]
pub fn command(cx: &Context, all: &'static [&'static dyn Gate], args: &[String]) -> u8 {
    let pairs = match pairs(all, args) {
        Ok(pairs) => pairs,
        Err(message) => {
            eprintln!("wz-verify parity: error: {message}");
            return 2;
        }
    };
    let scripts: Vec<Mutex<Option<Run>>> = pairs.iter().map(|_| Mutex::new(None)).collect();
    let workers = wz_corpus::jobs::jobs().min(pairs.len());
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
        let (equal, text) = compare(&label, &script, gate_run, true);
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
    use super::{pairs, python};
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

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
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
