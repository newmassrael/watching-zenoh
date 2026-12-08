// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `lane-reach`: every integration-test fixture with tests is run by some lane, either by name
//! (`--test <stem>` in `run-ci.sh`) or by Layer E's `--ignored` sweep.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! lane_reach_gate`, in place of its script. The script stays for the modules that import it
//! (`test_discipline_gate`), until they are ported.
//!
//! The port of `scripts/lib/lane_reach_gate.py`, whose docstring states the two routes and why
//! an unreadable input exits 2. It is run with `--check` or `--selftest` alone, as the script
//! reads its argv.
//!
//! Deliberate differences:
//!
//! 1. `run-ci.sh` and the fixtures are read from the corpus (`test_sources::files`), not the
//!    disk; a `run-ci.sh` the tree lacks is refused with the `FileNotFoundError` text, exit 1,
//!    where the script dies with a traceback.
//! 2. The selftest's scratch trees are in-memory corpora, not temporary directories.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::pylib::retarget_test_refs;
use crate::pylib::test_sources;
use crate::text::py_str;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &["the location of the tree"],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const TESTS_REL: &str = "crates/wz-integration-tests/tests";
const RUNCI_REL: &str = "scripts/run-ci.sh";

/// The lane whose sweep runs a fixture without naming it, and the command the token list is
/// scraped out of.
const SWEEP_FN: &str = "layer_e_ap_demo_round_trip() {";
const SWEEP_CMD: &str = "cargo test -p wz-integration-tests --quiet -- --ignored";

static TEST_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[(?:tokio::)?test\b", pyre::NONE));
static IGNORE_ATTR: LazyLock<Re> = LazyLock::new(|| Re::new(r"#\[ignore\b", pyre::NONE));
static FN_NAME: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});
static RUST_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(?://|/\*|\*)", pyre::NONE));
static BASH_COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*#", pyre::NONE));
static NAMED_TEST: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--test\s+([A-Za-z0-9_]+)", pyre::NONE));
static SKIP_TOKEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--skip\s+([A-Za-z0-9_]+)", pyre::NONE));

/// Layer E's own `--skip` list, scraped from its own invocation; an error says why it cannot be
/// read.
pub fn skip_tokens(runci: &str) -> Result<Vec<String>, String> {
    let Some(at) = runci.find(&format!("\n{SWEEP_FN}")) else {
        return Err(format!(
            "{} was not found in run-ci.sh, so the token list Layer E sweeps with cannot be read",
            SWEEP_FN.trim_end_matches(['(', ')', ' ', '{'])
        ));
    };
    // `text[at:text.find("\n}", at)]`: a missing close drops the last character, as -1 does.
    let end = match runci[at..].find("\n}") {
        Some(e) => at + e,
        None => runci.char_indices().last().map_or(0, |(i, _)| i).max(at),
    };
    let body = &runci[at..end];
    if !body.contains(SWEEP_CMD) {
        return Err(format!(
            "Layer E no longer runs `{SWEEP_CMD}`, so what its sweep reaches is not what this gate \
             grades against"
        ));
    }
    let tokens: BTreeSet<String> = SKIP_TOKEN.findall(body).into_iter().collect();
    if tokens.is_empty() {
        return Err("Layer E's sweep names no --skip token".to_string());
    }
    Ok(tokens.into_iter().collect())
}

/// File stems some lane runs by name, comment lines dropped first.
pub fn named_by_a_lane(runci: &str) -> BTreeSet<String> {
    let live: Vec<&str> = py::splitlines(runci)
        .into_iter()
        .filter(|line| BASH_COMMENT.match_(line).is_none())
        .collect();
    NAMED_TEST.findall(&live.join("\n")).into_iter().collect()
}

/// `(fn name, is_ignored)` for every test fn in one fixture.
pub fn test_fns(source: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut armed = false;
    let mut ignored = false;
    for line in py::splitlines(source) {
        if RUST_COMMENT.match_(line).is_some() {
            continue;
        }
        if TEST_ATTR.search(line).is_some() {
            armed = true;
            continue;
        }
        if IGNORE_ATTR.search(line).is_some() {
            if armed {
                ignored = true;
            }
            continue;
        }
        if let Some(m) = FN_NAME.match_(line) {
            if armed {
                out.push((m.g(1).to_string(), ignored));
                armed = false;
                ignored = false;
            }
        }
    }
    out
}

/// A dead fixture: its stem and its test fns.
pub type Dead = (String, Vec<String>);

/// What `unreachable` reads: the dead fixtures, the population and the tokens; `Ok(Err(..))`
/// is the script's `Unreadable`, `Err` what it dies on.
pub type Reach = Result<Result<(Vec<Dead>, Vec<String>, Vec<String>), String>, String>;

/// Fixtures no route runs, plus the population they were drawn from.
pub fn unreachable(corpus: &Corpus, root: &str) -> Reach {
    let runci = match corpus.text(RUNCI_REL) {
        Ok(Some(text)) => text,
        Ok(None) => {
            return Err(format!(
                "FileNotFoundError: [Errno 2] No such file or directory: {}",
                py_str(&format!("{root}/{RUNCI_REL}"))
            ))
        }
        Err(e) => return Err(e.to_string()),
    };
    let runci = retarget_test_refs::expand(runci, false);
    let tokens = match skip_tokens(&runci) {
        Ok(tokens) => tokens,
        Err(why) => return Ok(Err(why)),
    };
    let named = named_by_a_lane(&runci);
    let mut population = Vec::new();
    let mut dead = Vec::new();
    for path in test_sources::files(corpus, TESTS_REL) {
        let text = corpus
            .text(&path)
            .map_err(|e| e.to_string())?
            .unwrap_or_default();
        let fns = test_fns(text);
        if fns.is_empty() {
            continue;
        }
        let stem = test_sources::stem(&path).to_string();
        population.push(stem.clone());
        if fns.iter().any(|(_, ignored)| !ignored) {
            continue;
        }
        if fns
            .iter()
            .any(|(name, _)| !tokens.iter().any(|t| name.contains(t.as_str())))
        {
            continue;
        }
        if named.contains(&stem) {
            continue;
        }
        dead.push((stem, fns.into_iter().map(|(name, _)| name).collect()));
    }
    if population.is_empty() {
        return Ok(Err(format!(
            "no fixture under {TESTS_REL} carries a test fn, so this gate graded nothing"
        )));
    }
    Ok(Ok((dead, population, tokens)))
}

/// `check(root)`: its lines and its exit code; an error is what the script dies on.
pub fn check(corpus: &Corpus, root: &str) -> Result<(Vec<String>, u8), String> {
    let (dead, population, tokens) = match unreachable(corpus, root)? {
        Ok(found) => found,
        Err(why) => return Ok((vec![format!("  lane-reach: FAIL -- {why}")], 2)),
    };
    if !dead.is_empty() {
        let mut lines = vec![format!(
            "  lane-reach: FAIL -- {} fixture(s) are run by NO lane",
            dead.len()
        )];
        for (stem, fns) in &dead {
            lines.push(format!(
                "    {stem}: every test fn carries a Layer E skip token and no"
            ));
            lines.push(format!(
                "      `--test {stem}` appears in run-ci.sh; its legs are {}",
                fns.join(", ")
            ));
        }
        lines.push(format!("    Layer E's sweep skips {}", tokens.join(", ")));
        lines.push("    Fix: register the file in the lane that provisions its".to_string());
        lines.push(
            "    binaries, through `_runci_guarded_test <lane>`, which lists what it runs,"
                .to_string(),
        );
        lines.push("    so a dropped #[ignore] cannot select zero tests and pass.".to_string());
        return Ok((lines, 1));
    }
    Ok((
        vec![format!(
            "  lane-reach: {} fixture(s) with tests, all reached by a lane",
            population.len()
        )],
        0,
    ))
}

// ── selftest ─────────────────────────────────────────────────────────────────

fn sweep(extra: &str) -> String {
    format!(
        "\nlayer_e_ap_demo_round_trip() {{\n    (cd crates && {SWEEP_CMD} \\\n        --skip zenohd \
         --skip wz_peer) || return 1\n}}\n{extra}\n"
    )
}

/// A scratch tree of `fixtures` and `runci`.
fn scratch(fixtures: &[(&str, &str)], runci: &str) -> Corpus {
    let mut files: Vec<(String, String)> = vec![(RUNCI_REL.to_string(), runci.to_string())];
    for (name, body) in fixtures {
        files.push((format!("{TESTS_REL}/{name}.rs"), body.to_string()));
    }
    Corpus::in_memory(files)
}

const IGNORED_TOKENED: &str = "#[test]\n#[ignore = \"e2e\"]\nfn zenohd_answers_the_probe() {}\n";
const IGNORED_CLEAN: &str = "#[test]\n#[ignore = \"e2e\"]\nfn a_plain_leg_runs_in_the_sweep() {}\n";
const PLAIN_TOKENED: &str = "#[test]\nfn zenohd_unit_shaped_leg() {}\n";
/// A doc comment mentioning an attribute, then an ordinary helper.
const COMMENTED_ATTR: &str = concat!(
    "//! The `#[test]`s below all carry the token.\n",
    "fn a_helper_the_comment_armed() {}\n",
    "#[test]\n#[ignore = \"e2e\"]\nfn zenohd_answers_the_probe() {}\n",
);

type Arm = (
    &'static str,
    &'static [(&'static str, &'static str)],
    &'static str,
    u8,
);

const ARMS: [Arm; 6] = [
    (
        "an ignored+tokened fixture no lane names is RED",
        &[("only_zenohd", IGNORED_TOKENED)],
        "",
        1,
    ),
    (
        "the same fixture, named by a lane, is GREEN",
        &[("only_zenohd", IGNORED_TOKENED)],
        "    cargo test -p wz-integration-tests --test only_zenohd\n",
        0,
    ),
    (
        "an ignored fixture with an untokened leg rides Layer E's sweep",
        &[("clean_leg", IGNORED_CLEAN)],
        "",
        0,
    ),
    (
        "a fixture with a non-ignored leg is run by an ordinary cargo test",
        &[("plain_leg", PLAIN_TOKENED)],
        "",
        0,
    ),
    (
        "a stem named ONLY inside a run-ci comment is not run by it",
        &[("only_zenohd", IGNORED_TOKENED)],
        "    # discussed here: cargo test --test only_zenohd\n",
        1,
    ),
    (
        "a comment MENTIONING #[test] does not invent an untokened leg",
        &[("only_zenohd", COMMENTED_ATTR)],
        "",
        1,
    ),
];

/// `selftest()`: its lines and its exit code.
pub fn selftest_lines() -> Result<(Vec<String>, u8), String> {
    let mut lines = Vec::new();
    let mut rc = 0;
    let run = |lines: &mut Vec<String>, corpus: Corpus| -> Result<u8, String> {
        let (out, got) = check(&corpus, "/tmp")?;
        lines.extend(out);
        Ok(got)
    };
    for (label, fixtures, extra, want) in ARMS {
        let got = run(&mut lines, scratch(fixtures, &sweep(extra)))?;
        let verdict = if got == want {
            "ok".to_string()
        } else {
            format!("FAIL (want {want}, got {got})")
        };
        lines.push(format!("  selftest -- {label}: {verdict}"));
        rc |= u8::from(got != want);
    }
    let unreadable = [
        (
            "an EMPTY fixture population FAILs, never passes",
            scratch(&[], &sweep("")),
        ),
        (
            "a sweep that no longer runs the graded command FAILs",
            scratch(
                &[("only_zenohd", IGNORED_TOKENED)],
                "\nlayer_e_ap_demo_round_trip() {\n    true\n}\n",
            ),
        ),
        (
            "an ABSENT Layer E sweep FAILs rather than grading against no tokens",
            scratch(
                &[("only_zenohd", IGNORED_TOKENED)],
                "some_other_lane() {\n    true\n}\n",
            ),
        ),
    ];
    for (label, corpus) in unreadable {
        let got = run(&mut lines, corpus)?;
        let verdict = if got == 2 {
            "ok".to_string()
        } else {
            format!("FAIL (got {got})")
        };
        lines.push(format!("  selftest -- {label}: {verdict}"));
        rc |= u8::from(got != 2);
    }
    Ok((lines, rc))
}

/// The gate.
pub struct LaneReach;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &LaneReach;

fn report(got: Result<(Vec<String>, u8), String>) -> Report {
    match got {
        Ok((lines, code)) => {
            let mut report = Report::default();
            for line in lines {
                report.out(line);
            }
            report.code = code;
            report
        }
        Err(e) => Report::refused(e),
    }
}

impl Gate for LaneReach {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/lane_reach_gate.py")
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
        match cx.corpus() {
            Ok(corpus) => report(check(corpus, &cx.root().to_string_lossy())),
            Err(e) => Report::refused(e.to_string()),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        report(selftest_lines())
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--selftest" => self.selftest(cx),
            [mode] if mode == "--check" => self.check(cx),
            _ => {
                let mut report = Report::default();
                report.err("usage: lane_reach_gate.py --check | --selftest");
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
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "lane_reach_gate");
    }

    #[test]
    fn lane_reach_every_selftest_arm_behaves_as_claimed() {
        let (lines, rc) = selftest_lines().expect("the scratch trees read");
        assert_eq!(rc, 0, "{}", lines.join("\n"));
        assert_eq!(
            lines.iter().filter(|l| l.ends_with(": ok")).count(),
            9,
            "{}",
            lines.join("\n")
        );
    }

    #[test]
    fn lane_reach_prints_a_dead_fixture_as_the_script_does() {
        let corpus = scratch(&[("only_zenohd", IGNORED_TOKENED)], &sweep(""));
        let (lines, code) = check(&corpus, "/r").expect("the tree reads");
        assert_eq!(code, 1);
        assert_eq!(
            lines,
            [
                "  lane-reach: FAIL -- 1 fixture(s) are run by NO lane",
                "    only_zenohd: every test fn carries a Layer E skip token and no",
                "      `--test only_zenohd` appears in run-ci.sh; its legs are \
                 zenohd_answers_the_probe",
                "    Layer E's sweep skips wz_peer, zenohd",
                "    Fix: register the file in the lane that provisions its",
                "    binaries, through `_runci_guarded_test <lane>`, which lists what it runs,",
                "    so a dropped #[ignore] cannot select zero tests and pass.",
            ]
        );
        let named = scratch(
            &[("only_zenohd", IGNORED_TOKENED)],
            &sweep("    wz_test_args wz-integration-tests only_zenohd\n    cargo test \"${WZ_TEST_ARGS[@]}\"\n"),
        );
        assert_eq!(
            check(&named, "/r").expect("the tree reads"),
            (
                vec!["  lane-reach: 1 fixture(s) with tests, all reached by a lane".to_string()],
                0
            )
        );
    }

    #[test]
    fn lane_reach_refuses_an_unreadable_sweep_and_a_bad_argv() {
        assert_eq!(
            skip_tokens("nothing here\n"),
            Err(
                "layer_e_ap_demo_round_trip was not found in run-ci.sh, so the token list Layer \
                 E sweeps with cannot be read"
                    .to_string()
            )
        );
        let missing = check(&Corpus::in_memory(Vec::<(String, String)>::new()), "/r");
        assert_eq!(
            missing,
            Err(
                "FileNotFoundError: [Errno 2] No such file or directory: '/r/scripts/run-ci.sh'"
                    .to_string()
            )
        );
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let usage = GATE.main(&cx, &["--list".to_string()]);
        assert_eq!(
            (usage.code, usage.stderr.as_str()),
            (2, "usage: lane_reach_gate.py --check | --selftest\n")
        );
    }
}
