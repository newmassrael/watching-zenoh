// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `simulated-world-modules`: the test modules of the cooperative engine's C ABI whose verdict is a
//! function of their seed, for Layer C1det of `scripts/run-ci.sh`, which runs them under the fixed
//! seeds twice and under more.
//!
//! They are the modules below `crates/wz-capi-coop/src/tests/` that reach nothing of the host, which
//! `deterministic_test_layer_gate` reads from the code: one that reads the host's clock or takes a
//! thread of its own may answer otherwise in two runs of one seed, and is that gate's to have moved.
//! The reading is of the crate alone, so the lane's key moves with that crate and with no other.
//!
//! It prints a filter of the test harness a line, `tests::<module>::`; exit 1 where it finds none.

use std::collections::BTreeSet;

use super::deterministic_test_layer_gate::Reached;
use crate::gate::{Context, Gate, Origin, Reads, Report};
use wz_corpus::{py, Corpus};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["crates/wz-capi-coop/"],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`): its fixtures only.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const CRATE: &str = "crates/wz-capi-coop";
const TESTS: &str = "crates/wz-capi-coop/src/tests/";

/// The module of the crate's `tests` that the file at `path` is, or is a part of.
fn module_of(path: &str) -> Option<&str> {
    let below = path.strip_prefix(TESTS)?;
    let first = below.split('/').next().unwrap_or(below);
    Some(first.strip_suffix(".rs").unwrap_or(first))
}

/// The modules that reach nothing of the host, by name: a filter runs a module whole, so one with a
/// part that reaches it is none.
fn modules(corpus: &Corpus) -> Result<Vec<String>, String> {
    let here = Reached::below(corpus, CRATE)?;
    let hosted: BTreeSet<&str> = here
        .owed()
        .filter_map(|(path, _)| module_of(path))
        .collect();
    let found: BTreeSet<&str> = here
        .reach
        .keys()
        .filter_map(|path| module_of(path))
        .filter(|module| !hosted.contains(module))
        .collect();
    if found.is_empty() {
        return Err(format!(
            "no module below {TESTS} reaches nothing of the host"
        ));
    }
    Ok(found.into_iter().map(str::to_string).collect())
}

fn print(cx: &Context) -> Report {
    let found = cx
        .corpus()
        .map_err(|e| e.to_string())
        .and_then(|corpus| modules(corpus));
    match found {
        Ok(found) => {
            let mut report = Report::default();
            for module in found {
                report.out(format!("tests::{module}::"));
            }
            report
        }
        Err(e) => Report::refused(format!("simulated-world-modules: FAIL -- {e}")),
    }
}

/// Each tree of the selftest, by what it shows: the files of the crate and what is read of them.
fn failures() -> Vec<String> {
    const QUIET: &str = "fn t() {}\n";
    const HOST: &str = "fn t() {\n    std::thread::sleep(D);\n}\n";
    const NONE: &str = "no module below crates/wz-capi-coop/src/tests/ reaches nothing of the host";
    let of = |files: &[(&str, &str)]| {
        let files = files
            .iter()
            .map(|(name, text)| (format!("{TESTS}{name}"), *text));
        let around = [
            ("crates/wz-capi-coop/Cargo.toml".to_string(), "[package]\n"),
            ("crates/wz-capi-coop/tests/it.rs".to_string(), QUIET),
        ];
        modules(&Corpus::in_memory(around.into_iter().chain(files)))
    };
    let named = |names: &[&str]| Ok(names.iter().map(ToString::to_string).collect());
    let cases = [
        (
            "a module that reaches the host is none, and the crate's other targets are none",
            of(&[("a.rs", QUIET), ("b.rs", HOST), ("c.rs", QUIET)]),
            named(&["a", "c"]),
        ),
        (
            "a module with a part that reaches the host is none",
            of(&[
                ("a.rs", QUIET),
                ("a/part.rs", QUIET),
                ("b.rs", QUIET),
                ("b/part.rs", HOST),
            ]),
            named(&["a"]),
        ),
        (
            "a crate with none is refused",
            of(&[("b.rs", HOST)]),
            Err(NONE.to_string()),
        ),
    ];
    cases
        .into_iter()
        .filter(|(_, got, want)| got != want)
        .map(|(what, got, want)| format!("selftest FAIL: {what}: got {got:?}, want {want:?}"))
        .collect()
}

fn selftest() -> Report {
    let failures = failures();
    let mut report = Report::default();
    for failure in &failures {
        report.err(failure);
    }
    if failures.is_empty() {
        report.out("simulated-world-modules: selftest OK");
    } else {
        report.code = 1;
    }
    report
}

struct SimulatedWorldModules;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &SimulatedWorldModules;

impl Gate for SimulatedWorldModules {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify simulated_world_modules")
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

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check(&self, cx: &Context) -> Report {
        print(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [] => print(cx),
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

    #[test]
    fn simulated_world_modules_are_those_that_reach_nothing_of_the_host() {
        assert_eq!(failures(), Vec::<String>::new());
    }

    #[test]
    fn simulated_world_modules_refuses_an_unknown_argument() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        assert_eq!(GATE.main(&cx, &["--check".to_string()]).code, 2);
        assert_eq!(GATE.main(&cx, &["--selftest".to_string()]).code, 0);
        assert_eq!(GATE.name(), "simulated_world_modules");
    }
}
