// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `own-space-witness`: every keyexpr-resolution plane carries an own-space witness pair.
//!
//! The gate Layers C0 and C1own of `scripts/run-ci.sh` run, as
//! `scripts/wz-verify.sh own_space_witness_lint`. It is the port of the script of the same name,
//! whose output it gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every keyexpr-resolution plane carries an own-space witness pair. A plane is every `.rs` file
//! under `crates/wz-session-core/src` that takes `impl Into<MappingSpaces<...>>` or calls
//! `.mapping_spaces()`, the resolver's own file aside; each must hold a test named `an_own_space*`
//! and one named `without_an*own_space*`. With `--executed <log>`, every witness must also appear
//! as run in a cargo test log.
//!
//! # Differences from the script
//! 1. The planes are the corpus's files, where the script globs the disk: an untracked file
//!    there is read by the script only.
//! 2. A source or log that is not UTF-8 is read with replacement, where the script dies with a
//!    traceback; a log that cannot be read is a refusal on stderr, exit 1, where the script dies
//!    with a traceback (exit 1). The log is read from the disk, relative to the root of the
//!    tree, since it is a lane's output and no file of the tree.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py::universal_newlines;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree", "the test log --executed names"],
};

const SRC_ROOT: &str = "crates/wz-session-core/src";
static FAN_PARAM: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"impl\s+Into<MappingSpaces<", pyre::NONE));
static OWNER_ACCESSOR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\.mapping_spaces\(\)", pyre::NONE));
const NOT_A_PLANE: [&str; 1] = ["wireexpr_resolve.rs"];
static TEST_FN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*fn\s+([a-z0-9_]+)\s*\(", pyre::M));
static POSITIVE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^an_own_space", pyre::NONE));
static ANTI_VACUITY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^without_an.*own_space", pyre::NONE));
static RAN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^test ([\w:]+) \.\.\. ok$", pyre::M));

const USAGE: &str = "usage: wz-verify own_space_witness_lint [--executed <cargo-test-log>]";

/// Every module that consumes the space pair, with its text, in the corpus's order.
fn plane_files(corpus: &Corpus) -> Result<Vec<(&str, String)>, String> {
    let mut found = Vec::new();
    for file in corpus.rust_sources(SRC_ROOT) {
        let path = file.path();
        let name = path.rsplit('/').next().unwrap_or(path);
        if NOT_A_PLANE.contains(&name) {
            continue;
        }
        let text = universal_newlines(file.text().map_err(|e| format!("{path}: {e}"))?);
        if FAN_PARAM.is_match(&text) || OWNER_ACCESSOR.is_match(&text) {
            found.push((path, text));
        }
    }
    Ok(found)
}

fn witnesses(text: &str) -> (Vec<String>, Vec<String>) {
    let names = TEST_FN.findall(text);
    let positive = names
        .iter()
        .filter(|n| POSITIVE.is_match(n))
        .cloned()
        .collect();
    let anti = names
        .iter()
        .filter(|n| ANTI_VACUITY.is_match(n))
        .cloned()
        .collect();
    (positive, anti)
}

/// A witness that exists but never runs is not a witness: the witnesses a cargo test log does
/// not show as run.
fn check_executed(expected: &BTreeSet<String>, log_path: &str, log: &str) -> Vec<String> {
    let ran: BTreeSet<String> = RAN
        .finditer(log)
        .iter()
        .map(|m| {
            let path = m.g(1);
            path.rsplit("::").next().unwrap_or(path).to_string()
        })
        .collect();
    if ran.is_empty() {
        return vec![format!(
            "{log_path}: cargo executed ZERO tests. Either the filter matched nothing or the \
             feature union does not open the suites -- both report green without measuring \
             anything."
        )];
    }
    expected
        .difference(&ran)
        .map(|name| {
            format!(
                "witness `{name}` exists in the source but did NOT run under this lane's feature \
                 union -- add the feature that opens its module"
            )
        })
        .collect()
}

/// The cargo test log `--executed` names, read from the disk.
const LOG: &str = "the test log --executed names";

fn run(corpus: &Corpus, root: &std::path::Path, argv: &[String]) -> Report {
    if !corpus
        .files()
        .iter()
        .any(|f| f.path().starts_with(&format!("{SRC_ROOT}/")))
    {
        return Report::refused(format!(
            "own-space-witness: FAIL -- {}/{SRC_ROOT} is not a directory",
            root.display()
        ));
    }
    let planes = match plane_files(corpus) {
        Ok(planes) => planes,
        Err(e) => return Report::refused(format!("own-space-witness: FAIL -- {e}")),
    };
    if planes.is_empty() {
        return Report::refused(
            "own-space-witness: FAIL -- found ZERO keyexpr-resolution planes. The population \
             regex has drifted from the code; a gate that cannot see its subject must not pass.",
        );
    }
    let mut failures = Vec::new();
    let mut expected: BTreeSet<String> = BTreeSet::new();
    for (rel, text) in &planes {
        let (positive, anti) = witnesses(text);
        if positive.is_empty() {
            failures.push(format!(
                "{rel}: takes the MappingSpaces pair but has NO own-space witness (a test named \
                 `*an_own_space*` that resolves an M=0 alias and asserts OUR literal, with a \
                 colliding id in both spaces)"
            ));
        }
        if anti.is_empty() {
            failures.push(format!(
                "{rel}: has no ANTI-VACUITY twin (a test named `without_an_*own_space*` proving \
                 the same fixture resolves NOTHING when only the peer's space is supplied)"
            ));
        }
        expected.extend(positive);
        expected.extend(anti);
    }
    match argv {
        [flag, log_path] if flag == "--executed" => {
            let log = match corpus.tracer().outside(LOG).read(root.join(log_path)) {
                Ok(bytes) => universal_newlines(&String::from_utf8_lossy(&bytes)),
                Err(e) => {
                    return Report::refused(format!("own-space-witness: {log_path}: {e}"));
                }
            };
            failures.extend(check_executed(&expected, log_path, &log));
        }
        [] => {}
        _ => {
            let mut report = Report::default();
            report.err(USAGE);
            report.code = 2;
            return report;
        }
    }
    let mut report = Report::default();
    if !failures.is_empty() {
        report.err("own-space-witness: FAIL");
        for f in &failures {
            report.err(format!("  - {f}"));
        }
        report.err(
            "\n  Every plane the observer fan feeds must MEASURE that it reads the space the M bit \
             named -- sharing `resolve_wireexpr_in` is an argument, not a measurement (R311y740, \
             carry N37).",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "own-space-witness OK -- {} plane(s), {} witness(es)",
        planes.len(),
        expected.len()
    ));
    for name in &expected {
        report.out(format!("WITNESS {name}"));
    }
    report
}

/// The gate.
pub struct OwnSpaceWitnessLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &OwnSpaceWitnessLint;

impl Gate for OwnSpaceWitnessLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify own_space_witness_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    /// The cargo test log the witness lane names, as a run that ran every witness of the tree
    /// prints it.
    #[cfg(test)]
    fn lane_runs(&self, scratch: &std::path::Path) -> Vec<crate::gate::LaneRun> {
        let cx = Context::new(crate::gate::this_repository());
        let corpus = cx.corpus().expect("the tree's corpus reads");
        let log: String = plane_files(corpus)
            .expect("the planes read")
            .iter()
            .flat_map(|(_, text)| {
                let (positive, anti) = witnesses(text);
                positive.into_iter().chain(anti)
            })
            .map(|name| format!("test planes::{name} ... ok\n"))
            .collect();
        let log = crate::gate::lane_file(scratch, "witnesses.log", &log);
        vec![crate::gate::LaneRun::of(&["--executed", &log])]
    }

    /// Its command line takes no `--selftest`, as its script's did not, and no lane runs one.
    #[cfg(test)]
    fn takes_selftest(&self) -> bool {
        false
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        self.main(cx, &[])
    }

    /// The script has no selftest; its fixtures are this file's tests, and the check stands in.
    fn selftest(&self, cx: &Context) -> Report {
        self.check(cx)
    }

    /// The script's argv: none, or `--executed <log>`.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match cx.corpus() {
            Ok(corpus) => run(corpus, cx.root(), argv),
            Err(e) => Report::refused(format!("own-space-witness: FAIL -- {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "own_space_witness_lint");
    }

    const PLANE: &str = "fn f(s: impl Into<MappingSpaces<'a>>) {}\n#[test]\nfn an_own_space_reads_ours() {}\n#[test]\nfn without_an_own_space_reads_nothing() {}\n";

    #[test]
    fn own_space_witness_lint_keeps_the_two_halves_disjoint() {
        let (positive, anti) = witnesses(PLANE);
        assert_eq!(positive, vec!["an_own_space_reads_ours".to_string()]);
        assert_eq!(anti, vec!["without_an_own_space_reads_nothing".to_string()]);
    }

    #[test]
    fn own_space_witness_lint_lists_the_witness_set() {
        let corpus = Corpus::in_memory([
            ("crates/wz-session-core/src/a.rs", PLANE),
            (
                "crates/wz-session-core/src/wireexpr_resolve.rs",
                "fn g(s: impl Into<MappingSpaces<'a>>) {}\n",
            ),
            ("crates/wz-session-core/src/b.rs", "fn plain() {}\n"),
        ]);
        let report = run(&corpus, std::path::Path::new("/r"), &[]);
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (
                0,
                "own-space-witness OK -- 1 plane(s), 2 witness(es)\nWITNESS \
                 an_own_space_reads_ours\nWITNESS without_an_own_space_reads_nothing\n"
            )
        );
    }

    #[test]
    fn own_space_witness_lint_reds_a_plane_without_its_twin() {
        let corpus = Corpus::in_memory([(
            "crates/wz-session-core/src/a.rs",
            "fn f(x: &R) { x.mapping_spaces(); }\nfn an_own_space_only() {}\n",
        )]);
        let report = run(&corpus, std::path::Path::new("/r"), &[]);
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("a.rs: has no ANTI-VACUITY twin"));
        let usage = run(&corpus, std::path::Path::new("/r"), &["--x".to_string()]);
        assert_eq!(usage.code, 2);
    }

    #[test]
    fn own_space_witness_lint_compares_sets_against_the_executed_log() {
        let expected: BTreeSet<String> = ["an_own_space_a", "without_an_own_space_a"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let log = "test m::an_own_space_a ... ok\ntest m::other ... ok\n";
        assert_eq!(
            check_executed(&expected, "l", log),
            vec![
                "witness `without_an_own_space_a` exists in the source but did NOT run under \
                 this lane's feature union -- add the feature that opens its module"
                    .to_string()
            ]
        );
        assert!(check_executed(&expected, "l", "running 0 tests\n")[0]
            .contains("cargo executed ZERO tests"));
    }
}
