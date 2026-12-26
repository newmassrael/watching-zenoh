// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `wz-verify brings <base> [--but <gate>]...`: every gate whose verdict a change can move, asked of
//! the tree the change makes.
//!
//! Layer C0 asks each gate of the whole tree after a landing, so what a change broke was named when
//! the next one stood on it already. A gate's port declares what a run of it reads
//! ([`Gate::reads`]), so the paths that differ from `<base>` say which gates can answer otherwise
//! than they did there, and only those are asked, over one corpus side by side
//! ([`wz_corpus::trace`]). A change of what every gate is built of asks them all.
//!
//! What each says is the caller's to judge: one that fails may have failed on `<base>` too, which
//! the caller asks of that tree by its own gates (`scripts/lib/changed_gate_selftests.py`). So the
//! exit code is 0 whatever the gates say, and 2 where the change could not be read. One JSON object
//! is printed: `gates`, for each gate asked its name, the path it was asked for, its exit code, its
//! seconds and what it said; and `left`, the gates of `--but` that would have been.
//!
//! `wz-verify ask <gate>...` asks the gates it names of the tree, whatever moved, and prints the
//! same object: how the caller asks `<base>` for all that failed over one reading of it.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::time::Instant;

use serde_json::json;
use wz_corpus::{cargo_answers, Read};

use crate::gate::{default_args, Context, Gate, Report};
use crate::kept::KeptReports;

/// What this reads outside the tree.
const BASE: &str = "the commit a change stands on";
/// The sources of the crates the binary is of. A file of [`GATES`] is one gate's; any other every
/// gate may use.
const SHARED: [&str; 3] = [
    "tools/wz-verify/wz-corpus/src/",
    "tools/wz-verify/wz-round-prose/src/",
    "tools/wz-verify/wz-verify/src/",
];
const GATES: &str = "tools/wz-verify/wz-verify/src/gates/";
/// The exit code of a run that panicked, as the process would have ended.
const PANICKED: u8 = 101;

/// The first of `moved` by which the verdict of `gate` can be another; None when it is what it was.
fn moved_by<'p>(gate: &dyn Gate, moved: &'p [String]) -> Option<&'p String> {
    let Some(reads) = gate.reads() else {
        return moved.first();
    };
    moved.iter().find(|path| {
        if let Some(file) = path.strip_prefix(GATES) {
            if file.strip_suffix(".rs") == Some(gate.name()) {
                return true;
            }
        } else if SHARED.iter().any(|dir| path.starts_with(dir)) {
            return true;
        }
        reads.covers(&Read::Path(path.to_string())) || (reads.graph && cargo_answers::decides(path))
    })
}

/// What `ask` says, or that it panicked: one gate's panic is not every gate's.
fn caught(ask: impl FnOnce() -> Report) -> Report {
    catch_unwind(AssertUnwindSafe(ask)).unwrap_or_else(|panic| {
        let why = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("no message");
        let mut report = Report::refused(format!("FAIL -- it panicked: {why}"));
        report.code = PANICKED;
        report
    })
}

/// The base and the gates of `--but` that `args` name.
fn named(args: &[String]) -> Result<(&String, Vec<&String>), &'static str> {
    let usage = "name the commit the change stands on, then --but <gate> for each gate left out";
    let [base, rest @ ..] = args else {
        return Err(usage);
    };
    let mut but = Vec::new();
    for pair in rest.chunks(2) {
        match pair {
            [flag, gate] if flag == "--but" => but.push(gate),
            _ => return Err(usage),
        }
    }
    Ok((base, but))
}

/// The gates of `gates` the change `args` names can move, each asked of the tree of `cx`.
pub fn command(
    cx: &Context,
    gates: &'static [&'static dyn Gate],
    args: &[String],
    reports: &KeptReports<'_>,
) -> Report {
    let (base, but) = match named(args) {
        Ok(named) => named,
        Err(why) => return refused("brings", why),
    };
    let differs = [
        "diff",
        "--name-only",
        "--no-renames",
        "-z",
        base.as_str(),
        "--",
    ];
    let moved: Vec<String> = match cx.tracer().outside(BASE).git(cx.root(), &differs) {
        Ok(listed) => String::from_utf8_lossy(&listed)
            .split_terminator('\0')
            .map(str::to_string)
            .collect(),
        Err(why) => return refused("brings", &why.to_string()),
    };
    let (left, asked): (Vec<_>, Vec<_>) = gates
        .iter()
        .filter(|gate| gate.wired())
        .filter_map(|gate| Some((*gate, moved_by(*gate, &moved)?)))
        .partition(|(gate, _)| but.iter().any(|name| *name == gate.name()));
    let left: Vec<&str> = left.iter().map(|(gate, _)| gate.name()).collect();
    said(&asked, &left, reports)
}

/// `wz-verify ask <gate>...`.
pub fn ask(gates: &[&'static dyn Gate], args: &[String], reports: &KeptReports<'_>) -> Report {
    let named: Result<Vec<_>, &String> = args
        .iter()
        .map(|name| {
            let gate = gates.iter().find(|gate| gate.name() == name);
            gate.map(|gate| (*gate, name)).ok_or(name)
        })
        .collect();
    match named {
        Ok(asked) if !asked.is_empty() => said(&asked, &[], reports),
        Ok(_) => refused("ask", "name at least one gate"),
        Err(name) => refused("ask", &format!("no gate is called {name}")),
    }
}

/// What each of `asked` says, each with why it was asked, side by side over the tree of
/// `reports`, and `left` beside it.
fn said(
    asked: &[(&'static dyn Gate, &String)],
    left: &[&str],
    reports: &KeptReports<'_>,
) -> Report {
    let gates = wz_corpus::jobs::par_map(asked, |(gate, why)| {
        let began = Instant::now();
        let report = caught(|| reports.main(*gate, &default_args(*gate)));
        json!({
            "gate": gate.name(),
            "why": why,
            "code": report.code,
            "secs": began.elapsed().as_secs_f64(),
            "said": report.stdout + &report.stderr,
        })
    });
    let mut report = Report::default();
    report.out(json!({"gates": gates, "left": left}).to_string());
    report
}

/// The report of a `command` that asked nothing.
fn refused(command: &str, why: &str) -> Report {
    let mut report = Report::refused(format!("wz-verify {command}: error: {why}"));
    report.code = 2;
    report
}

#[cfg(test)]
mod tests {
    use serde_json::Value;
    use wz_corpus::scratch::Fixture;

    use super::*;
    use crate::gate::{Origin, Reads};

    /// A gate that fails where the one file it says holds `bad`, and panics where it holds `panic`.
    struct Holds {
        script: &'static str,
        reads: Reads,
    }

    impl Gate for Holds {
        fn origin(&self) -> Origin {
            Origin::Script(self.script)
        }

        fn wired(&self) -> bool {
            true
        }

        fn reads(&self) -> Option<Reads> {
            Some(self.reads)
        }

        fn check(&self, cx: &Context) -> Report {
            let corpus = cx.corpus().expect("the tree is read");
            let text = match self.reads.paths {
                [path] => corpus.text(path).expect("it is read").unwrap_or(""),
                _ => "",
            };
            assert!(text != "panic\n", "asked to");
            let mut report = Report::default();
            report.out(format!("{} holds {text:?}", self.name()));
            report.code = u8::from(text == "bad\n");
            report
        }

        fn selftest(&self, _cx: &Context) -> Report {
            Report::default()
        }
    }

    const fn of(paths: &'static [&'static str], graph: bool) -> Reads {
        Reads {
            graph,
            paths,
            env: &[],
            outside: &[],
        }
    }

    static ALL: &[&dyn Gate] = &[
        &Holds {
            script: "scripts/lib/first_gate.py",
            reads: of(&["a.txt"], false),
        },
        &Holds {
            script: "scripts/lib/graph_gate.py",
            reads: of(&[], true),
        },
        &Holds {
            script: "scripts/lib/second_gate.py",
            reads: of(&["b.txt"], false),
        },
    ];

    /// What the gates say of a commit that moves `paths`, by the arguments after its base.
    fn asked(paths: &[(&str, Option<&str>)], more: &[&str]) -> Value {
        let fx = Fixture::new();
        let base = fx.commit(&[("a.txt", Some("a\n")), ("b.txt", Some("bad\n"))], &[]);
        fx.commit(paths, &[]);
        let cx = Context::new(fx.root().to_path_buf());
        let args: Vec<String> = std::iter::once(base.as_str())
            .chain(more.iter().copied())
            .map(str::to_string)
            .collect();
        let report = command(&cx, ALL, &args, &KeptReports::of_this_machine(&cx, None));
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        serde_json::from_str(&report.stdout).expect("one JSON object")
    }

    /// The gates asked, each with the path it was asked for and its exit code.
    fn told(of: &Value) -> Vec<(String, String, u64)> {
        let text = |one: &Value, name: &str| one[name].as_str().expect("a string").to_string();
        of["gates"]
            .as_array()
            .expect("a list")
            .iter()
            .map(|one| {
                let code = one["code"].as_u64().expect("a number");
                (text(one, "gate"), text(one, "why"), code)
            })
            .collect()
    }

    fn row(gate: &str, why: &str, code: u64) -> (String, String, u64) {
        (gate.to_string(), why.to_string(), code)
    }

    #[test]
    fn a_change_asks_the_gates_that_read_a_path_it_moves() {
        // Red when a gate that reads nothing moved is asked: the second is red on the base already.
        assert_eq!(
            told(&asked(&[("a.txt", Some("bad\n"))], &[])),
            [row("first_gate", "a.txt", 1)]
        );
        // Red when a path taken away moves nothing, or a manifest is not what the graph reads.
        let gone = asked(
            &[("b.txt", None), ("w/Cargo.toml", Some("[package]\n"))],
            &[],
        );
        assert_eq!(
            told(&gone),
            [
                row("graph_gate", "w/Cargo.toml", 0),
                row("second_gate", "b.txt", 0)
            ]
        );
    }

    #[test]
    fn a_change_of_a_gate_asks_it_and_one_of_what_they_share_asks_each() {
        let own = format!("{GATES}second_gate.rs");
        assert_eq!(
            told(&asked(&[(&own, Some("moved\n"))], &[])),
            [row("second_gate", &own, 1)]
        );
        let shared = format!("{}tree.rs", SHARED[0]);
        assert_eq!(told(&asked(&[(&shared, Some("moved\n"))], &[])).len(), 3);
    }

    #[test]
    fn a_gate_left_out_is_named_where_it_would_have_been_asked() {
        let both = [("a.txt", Some("bad\n")), ("b.txt", Some("b\n"))];
        let of = asked(&both, &["--but", "first_gate", "--but", "graph_gate"]);
        assert_eq!(told(&of), [row("second_gate", "b.txt", 0)]);
        assert_eq!(of["left"], json!(["first_gate"]));
    }

    #[test]
    fn a_gate_that_panics_fails_alone() {
        let of = asked(&[("a.txt", Some("panic\n")), ("b.txt", Some("b\n"))], &[]);
        assert_eq!(
            told(&of),
            [
                row("first_gate", "a.txt", 101),
                row("second_gate", "b.txt", 0)
            ]
        );
        let said = of["gates"][0]["said"].as_str().expect("a string");
        assert_eq!(said, "FAIL -- it panicked: asked to\n");
    }

    #[test]
    fn a_gate_named_is_asked_whatever_moved() {
        let fx = Fixture::new();
        fx.commit(&[("a.txt", Some("bad\n")), ("b.txt", Some("b\n"))], &[]);
        let cx = Context::new(fx.root().to_path_buf());
        let asked = |names: &[&str]| {
            let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
            ask(ALL, &names, &KeptReports::of_this_machine(&cx, None))
        };
        let report = asked(&["second_gate", "first_gate"]);
        let of: Value = serde_json::from_str(&report.stdout).expect("one JSON object");
        assert_eq!(
            told(&of),
            [
                row("second_gate", "second_gate", 0),
                row("first_gate", "first_gate", 1)
            ]
        );
        for names in [&[][..], &["first_gate", "no_gate"][..]] {
            let report = asked(names);
            assert_eq!((report.code, report.stdout.as_str()), (2, ""), "{names:?}");
        }
    }

    #[test]
    fn a_change_that_cannot_be_read_is_no_verdict() {
        let fx = Fixture::new();
        fx.commit(&[("a.txt", Some("a\n"))], &[]);
        let cx = Context::new(fx.root().to_path_buf());
        let words = ["nosuchcommit", "HEAD --but", "HEAD --else x", ""];
        for given in words {
            let args: Vec<String> = given.split_whitespace().map(str::to_string).collect();
            let report = command(&cx, ALL, &args, &KeptReports::of_this_machine(&cx, None));
            assert_eq!((report.code, report.stdout.as_str()), (2, ""), "{given}");
        }
    }
}
