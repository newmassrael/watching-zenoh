// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `oracle-arms`: every zenoh-c oracle prefix a lane measures is provisioned by an installer of
//! this tree, at an arm no other prefix carries, and every installed prefix is read by a lane.
//!
//! The pre-push hook and `scripts/run-ci.sh` run this gate as `scripts/wz-verify.sh
//! zenoh_c_oracle_arms`, in place of its script. The script stays for the modules that import it
//! (`zenoh_c_census_arm_reach`), until they are ported.
//!
//! The port of `scripts/lib/zenoh_c_oracle_arms.py`, whose docstring states the rule. The
//! archive installer's arm is `zenoh_c_archive_arm`'s one derived fact ([`ARCHIVE_ARM`]).
//!
//! Deliberate differences:
//!
//! 1. The shell files are the corpus's `*.sh` files: the tracked ones and the untracked ones
//!    git does not ignore, where the script lists `git ls-files '*.sh'` only.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::zenoh_c_archive_arm::{ARCHIVE_ARM, ARMS};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

/// `${WZ_ZENOH_C_ANYTHING_PREFIX:-<default>}`: the default runs to the closing brace.
static PREFIX_DEFAULT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"WZ_ZENOH_C[A-Z_]*PREFIX:-([^}"']+)"#, pyre::NONE));
/// The arm a wrapper installs: `install-zenoh-c-arm.sh`'s first argument.
static ARM_WRAPPER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"install-zenoh-c-arm\.sh"?\s+([a-z-]+)\s"#, pyre::NONE));
/// `install-zenoh-c-arm.sh`'s own parametric prefix rule.
static PARAMETRIC: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"^target/zenoh-c-({})$", ARMS.join("|")),
        pyre::NONE,
    )
});
static HOME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\$\{?HOME\}?/", pyre::NONE));
static ROOT_VAR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\$\{?(ROOT|repo_root|WZ_ARTIFACTS)\}?/", pyre::NONE));

/// `path -> text` of the shell files, in path order.
pub type Files = BTreeMap<String, String>;

/// A prefix expression as a stable name: `~/x` for HOME, tree-relative else.
pub fn normalise(expr: &str) -> String {
    let e = py::strip(expr);
    let e = HOME.sub_str(e, "~/");
    let e = ROOT_VAR.sub_str(&e, "");
    e.trim_end_matches('/').to_string()
}

fn is_installer(rel: &str) -> bool {
    py::basename(rel).starts_with("install-zenoh-c")
}

/// Normalised prefix -> the files naming it (installers excluded).
pub fn consumer_prefixes(files: &Files) -> BTreeMap<String, Vec<String>> {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (rel, text) in files {
        if is_installer(rel) {
            continue;
        }
        for m in PREFIX_DEFAULT.finditer(text) {
            found
                .entry(normalise(m.g(1)))
                .or_default()
                .push(rel.clone());
        }
    }
    found
}

/// Normalised prefix -> the arm the installer that owns it puts there.
pub fn installer_arms(files: &Files, published: &str) -> BTreeMap<String, String> {
    let mut arms = BTreeMap::new();
    for (rel, text) in files {
        if !is_installer(rel) {
            continue;
        }
        let wrapped = ARM_WRAPPER.search(text);
        for m in PREFIX_DEFAULT.finditer(text) {
            let arm = wrapped.as_ref().map_or(published, |w| w.g(1));
            arms.insert(normalise(m.g(1)), arm.to_string());
        }
    }
    arms
}

/// The arm at `prefix`: an installer's row, or the parametric rule.
pub fn resolve(prefix: &str, installed: &BTreeMap<String, String>) -> Option<String> {
    if let Some(arm) = installed.get(prefix) {
        return Some(arm.clone());
    }
    PARAMETRIC.match_(prefix).map(|m| m.g(1).to_string())
}

fn naming(files: &[String]) -> String {
    let unique: BTreeSet<&String> = files.iter().collect();
    unique
        .into_iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ")
}

/// `check(files, published)`: whether the tree holds, and its lines.
pub fn check(files: &Files, published: &str) -> (bool, Vec<String>) {
    let mut lines = Vec::new();
    let mut ok = true;
    let consumers = consumer_prefixes(files);
    if consumers.is_empty() {
        return (
            false,
            vec![
                "oracle-arms FAIL: no `WZ_ZENOH_C*PREFIX:-` default was found in any tracked \
                 shell file. That is the scan having stopped scanning, not the tree having no \
                 oracle -- a population of zero is not a pass."
                    .to_string(),
            ],
        );
    }
    let installed = installer_arms(files, published);
    if installed.is_empty() {
        return (
            false,
            vec![
                "oracle-arms FAIL: no installer declared a prefix, so no consumer's arm can be \
                 derived from the tree."
                    .to_string(),
            ],
        );
    }
    let mut by_arm: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (prefix, named_by) in &consumers {
        let Some(arm) = resolve(prefix, &installed) else {
            ok = false;
            lines.push(format!(
                "oracle-arms FAIL: `{prefix}` is measured by {} and NO installer in this tree \
                 provisions it, so its arm is a guess. Either provision it \
                 (scripts/install-zenoh-c-arm.sh <arm> {prefix}) or point the consumer at a \
                 prefix that is.",
                naming(named_by)
            ));
            continue;
        };
        lines.push(format!(
            "  oracle-arms: {prefix} -> {arm} ({})",
            naming(named_by)
        ));
        by_arm.entry(arm).or_default().push(prefix.clone());
    }
    for (prefix, arm) in &installed {
        if consumers.contains_key(prefix) {
            continue;
        }
        ok = false;
        lines.push(format!(
            "oracle-arms FAIL: an installer owns `{prefix}` (arm `{arm}`) and NO consumer names \
             it. Provisioning it costs a build and buys nothing readable. Point a lane at it, \
             or retire the installer that owns it."
        ));
    }
    for (arm, prefixes) in &by_arm {
        if prefixes.len() > 1 {
            ok = false;
            let mut sorted = prefixes.clone();
            sorted.sort();
            lines.push(format!(
                "oracle-arms FAIL: {} DISTINCT oracle prefixes carry the same arm `{arm}` -- {}. \
                 One of them buys nothing: every leg run against it could be run against the \
                 other. Re-aim one at an arm no other prefix carries, or retire it together with \
                 its consumers.",
                prefixes.len(),
                sorted.join(", ")
            ));
        }
    }
    let covered: Vec<&str> = by_arm.keys().map(String::as_str).collect();
    let covered = if covered.is_empty() {
        "none".to_string()
    } else {
        covered.join(", ")
    };
    lines.push(format!(
        "  oracle-arms: {} prefix(es), {} of {} arm(s) covered ({covered})",
        consumers.len(),
        by_arm.len(),
        ARMS.len()
    ));
    (ok, lines)
}

/// The corpus's shell files that read as text.
pub fn scan_files(corpus: &Corpus) -> Files {
    let mut files = Files::new();
    for (rel, entry) in corpus.entries_in(&["**/*.sh"]) {
        if !entry.is_blob() || !rel.ends_with(".sh") {
            continue;
        }
        if let Ok(Some(text)) = corpus.text(rel) {
            files.insert(rel.clone(), text.to_string());
        }
    }
    files
}

// ── selftest ─────────────────────────────────────────────────────────────────

const INSTALLER_ARCHIVE: &str = "PREFIX=\"${WZ_ZENOH_C_PREFIX:-$WZ_ARTIFACTS/target/zenoh-c}\"\n";
const INSTALLER_SHM: &str = concat!(
    "PREFIX=\"${WZ_ZENOH_C_SHM_PREFIX:-$ROOT/target/zenoh-c-shm}\"\n",
    "exec bash \"$ROOT/scripts/install-zenoh-c-arm.sh\" unstable-shm \"$PREFIX\"\n",
);
const INSTALLER_UNSTABLE: &str = concat!(
    "PREFIX=\"${WZ_ZENOH_C_UNSTABLE_PREFIX:-$ROOT/target/zenoh-c-unstable}\"\n",
    "exec bash \"$ROOT/scripts/install-zenoh-c-arm.sh\" unstable \"$PREFIX\"\n",
);
const ARCHIVE_CONSUMER: &str = "a=\"${WZ_ZENOH_C_PREFIX:-$WZ_ARTIFACTS/target/zenoh-c}\"\n";

type Case = (&'static str, bool, Vec<(&'static str, String)>);

fn cases() -> Vec<Case> {
    let consumer = |second: &str| format!("{ARCHIVE_CONSUMER}{second}");
    let archive = ("scripts/install-zenoh-c.sh", INSTALLER_ARCHIVE.to_string());
    vec![
        (
            "two prefixes, the SAME arm",
            false,
            vec![
                archive.clone(),
                ("scripts/install-zenoh-c-shm.sh", INSTALLER_SHM.to_string()),
                (
                    "scripts/run-ci.sh",
                    consumer("b=\"${WZ_ZENOH_C_SHM_PREFIX:-$repo_root/target/zenoh-c-shm}\"\n"),
                ),
            ],
        ),
        (
            "two prefixes, DIFFERENT arms",
            true,
            vec![
                archive.clone(),
                (
                    "scripts/install-zenoh-c-unstable.sh",
                    INSTALLER_UNSTABLE.to_string(),
                ),
                (
                    "scripts/run-ci.sh",
                    consumer(
                        "b=\"${WZ_ZENOH_C_UNSTABLE_PREFIX:-$repo_root/target/zenoh-c-unstable}\"\n",
                    ),
                ),
            ],
        ),
        (
            "a consumer prefix nothing provisions",
            false,
            vec![
                archive.clone(),
                (
                    "scripts/run-ci.sh",
                    consumer("b=\"${WZ_ZENOH_C_ODD_PREFIX:-$repo_root/target/zenoh-c-mystery}\"\n"),
                ),
            ],
        ),
        (
            "the parametric rule provisions it",
            true,
            vec![
                archive.clone(),
                (
                    "scripts/run-ci.sh",
                    consumer(
                        "b=\"${WZ_ZENOH_C_NS_PREFIX:-$repo_root/target/zenoh-c-nounstable}\"\n",
                    ),
                ),
            ],
        ),
        (
            "no consumer at all",
            false,
            vec![
                archive.clone(),
                (
                    "scripts/run-ci.sh",
                    "nothing here names an oracle\n".to_string(),
                ),
            ],
        ),
        (
            "an installer nothing reads",
            false,
            vec![
                archive,
                ("scripts/install-zenoh-c-shm.sh", INSTALLER_SHM.to_string()),
                ("scripts/run-ci.sh", ARCHIVE_CONSUMER.to_string()),
            ],
        ),
    ]
}

fn files_of(rows: &[(&str, String)]) -> Files {
    rows.iter()
        .map(|(rel, text)| (rel.to_string(), text.clone()))
        .collect()
}

/// `selftest()` into `report`: whether every case gave its verdict.
fn selftest(report: &mut Report) -> bool {
    let mut ok = true;
    let all = cases();
    for (name, want, rows) in &all {
        let (got, lines) = check(&files_of(rows), "unstable-shm");
        if got != *want {
            ok = false;
            report.err(format!(
                "  oracle-arms SELFTEST `{name}`: got {}, expected {}",
                py_bool(got),
                py_bool(*want)
            ));
            for line in lines {
                report.err(format!("      {line}"));
            }
        }
    }
    if ok {
        report.out(format!(
            "  oracle-arms: selftest passed ({} cases, both verdicts)",
            all.len()
        ));
    }
    ok
}

fn py_bool(b: bool) -> &'static str {
    if b {
        "True"
    } else {
        "False"
    }
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("derive every oracle prefix's arm and refuse duplicates"),
    Arg::flag(&["--selftest"], "selftest"),
]);

/// The gate.
pub struct ZenohCOracleArms;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ZenohCOracleArms;

fn graded(corpus: &Corpus, report: &mut Report) {
    let (ok, lines) = check(&scan_files(corpus), ARCHIVE_ARM);
    for line in lines {
        if ok {
            report.out(line);
        } else {
            report.err(line);
        }
    }
    if !ok {
        report.code = 1;
    }
}

impl Gate for ZenohCOracleArms {
    fn origin(&self) -> Origin {
        Origin::Script("scripts/lib/zenoh_c_oracle_arms.py")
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

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => {
                let mut report = Report::default();
                graded(corpus, &mut report);
                report
            }
            Err(e) => Report::refused(e.to_string()),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        if !selftest(&mut report) {
            report.code = 1;
        }
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        let mut report = Report::default();
        if args.flag("selftest") && !selftest(&mut report) {
            report.code = 1;
            return report;
        }
        if args.flag("check") {
            match cx.corpus() {
                Ok(corpus) => graded(corpus, &mut report),
                Err(e) => {
                    report.err(e.to_string());
                    report.code = 1;
                }
            }
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "zenoh_c_oracle_arms");
    }

    #[test]
    fn zenoh_c_oracle_arms_selftest_cases_give_both_verdicts() {
        let mut report = Report::default();
        assert!(selftest(&mut report), "{}", report.stderr);
        assert_eq!(
            report.stdout,
            "  oracle-arms: selftest passed (6 cases, both verdicts)\n"
        );
    }

    #[test]
    fn zenoh_c_oracle_arms_prints_the_scripts_lines() {
        let rows = &cases()[1].2;
        let (ok, lines) = check(&files_of(rows), ARCHIVE_ARM);
        assert!(ok);
        assert_eq!(
            lines,
            [
                "  oracle-arms: target/zenoh-c -> unstable-shm (scripts/run-ci.sh)",
                "  oracle-arms: target/zenoh-c-unstable -> unstable (scripts/run-ci.sh)",
                "  oracle-arms: 2 prefix(es), 2 of 4 arm(s) covered (unstable, unstable-shm)",
            ]
        );
        let (ok, lines) = check(&files_of(&cases()[0].2), ARCHIVE_ARM);
        assert!(!ok);
        assert!(lines[2].starts_with(
            "oracle-arms FAIL: 2 DISTINCT oracle prefixes carry the same arm `unstable-shm` -- \
             target/zenoh-c, target/zenoh-c-shm."
        ));
    }

    #[test]
    fn zenoh_c_oracle_arms_normalises_and_resolves_a_prefix() {
        assert_eq!(normalise(" ${HOME}/x/ "), "~/x");
        assert_eq!(
            normalise("$WZ_ARTIFACTS/target/zenoh-c-unstable"),
            "target/zenoh-c-unstable"
        );
        assert_eq!(
            resolve("target/zenoh-c-nounstable-shm", &BTreeMap::new()),
            Some("nounstable-shm".to_string())
        );
        assert_eq!(resolve("target/zenoh-c-other", &BTreeMap::new()), None);
    }

    #[test]
    fn zenoh_c_oracle_arms_runs_nothing_without_a_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = GATE.main(&cx, &[]);
        assert_eq!((report.code, report.stdout.as_str()), (0, ""));
        let both = GATE.main(&cx, &["--selftest".to_string()]);
        assert_eq!(both.code, 0);
    }
}
