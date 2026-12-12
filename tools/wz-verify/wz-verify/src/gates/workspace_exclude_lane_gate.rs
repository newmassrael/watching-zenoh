// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workspace-exclude-lane`: every member Layer C1 excludes from `cargo test --workspace` is
//! tested by another lane, and is a member.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! workspace_exclude_lane_gate`. It is the port of the script of the same name, whose output it
//! gave byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A crate Layer C1 excludes from `cargo test --workspace` must be tested by another lane, since
//! `cargo test` cannot fail on a crate it was told to skip. The population is every `--exclude
//! <pkg>` in the body of `layer_c1_cargo_test`, read as bash splits the script
//! (`wz_corpus::shell::parse_shell`: a brace in a heredoc or a string ends no function, and a
//! comment is no code), and zero is a failure. Each excluded package must be a workspace member (`Cargo.toml`'s `members`) and
//! must be named by a `cargo test -p` invocation elsewhere in `scripts/run-ci.sh` (its other functions
//! and the code outside them), so the exclusion cannot satisfy itself. Feature-only-reachable tests are
//! the non-default test census's, not this gate's.
//!
//! # Differences from the script
//!
//! 1. The selftest builds its fixture trees in memory, where the script writes them to a
//!    temporary directory; what it prints is the same.
//! 2. A `run-ci.sh` or manifest that is not UTF-8 is refused with one line on stderr (exit 1),
//!    where the script dies with a traceback.
//! 3. The script balanced braces from the function's opener, so a `}` in a heredoc or a string
//!    ended the body early and an `--exclude` or `-p` in a comment counted; this reads the
//!    functions with the shell reader the planner uses.

use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::parse_shell;
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["Cargo.toml", "scripts/run-ci.sh"],
    env: &[],
    outside: &[],
};

const RUN_CI: &str = "scripts/run-ci.sh";
const MANIFEST: &str = "Cargo.toml";
const C1_FN: &str = "layer_c1_cargo_test";

static EXCLUDE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--exclude\s+([A-Za-z0-9_-]+)", pyre::NONE));
static DASH_P_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"-p\s+([A-Za-z0-9_-]+)", pyre::NONE));
static MEMBERS: LazyLock<Re> = LazyLock::new(|| Re::new(r"^members\s*=\s*\[(.*?)^\]", pyre::MS));
static COMMENT: LazyLock<Re> = LazyLock::new(|| Re::new(r"#.*", pyre::NONE));
static QUOTED: LazyLock<Re> = LazyLock::new(|| Re::new(r#""([^"]+)""#, pyre::NONE));

/// The gate.
pub struct WorkspaceExcludeLane;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WorkspaceExcludeLane;

/// The `members` list of the workspace manifest, comment-stripped, each member by the last
/// component of its directory (`crates/wz-x` is `wz-x`), which is its package's name in this
/// workspace; the error is the script's `SystemExit` message.
fn workspace_members(manifest: Option<&str>) -> Result<Vec<String>, String> {
    let Some(text) = manifest else {
        return Err(format!(
            "workspace-exclude-lane: FAIL -- {MANIFEST} is missing"
        ));
    };
    let Some(m) = MEMBERS.search(text) else {
        return Err(format!(
            "workspace-exclude-lane: FAIL -- no `members = [...]` in {MANIFEST}; the \
             membership axis has lost its input."
        ));
    };
    let body = COMMENT.sub_str(m.g(1), "");
    Ok(QUOTED
        .findall(&body)
        .into_iter()
        .map(
            |member| match member.trim_end_matches('/').rsplit_once('/') {
                Some((_, last)) => last.to_string(),
                None => member,
            },
        )
        .collect())
}

/// The two files the gate reads, as the script reads them (`None`: not a file).
struct Inputs {
    run_ci: Option<String>,
    manifest: Option<String>,
}

impl Inputs {
    fn of_corpus(corpus: &Corpus) -> Result<Inputs, String> {
        let read = |path: &str| -> Result<Option<String>, String> {
            match corpus.file(path) {
                None => Ok(None),
                Some(file) => file
                    .text()
                    .map(|t| Some(py::universal_newlines(t)))
                    .map_err(|e| format!("workspace-exclude-lane: {path}: {e}")),
            }
        };
        Ok(Inputs {
            run_ci: read(RUN_CI)?,
            manifest: read(MANIFEST)?,
        })
    }
}

/// What `run` prints on stdout and returns, or the `SystemExit` message it raises.
fn run(inputs: &Inputs, report: &mut Report) -> Result<u8, String> {
    let Some(text) = inputs.run_ci.as_deref() else {
        return Err(format!(
            "workspace-exclude-lane: FAIL -- {RUN_CI} is missing"
        ));
    };
    let defs = parse_shell(text).map_err(|e| {
        format!(
            "workspace-exclude-lane: FAIL -- {RUN_CI} cannot be read as shell ({}), so its \
             `{C1_FN}()` cannot be told apart from the code around it",
            e.0
        )
    })?;
    let Some(body) = defs.funcs.get(C1_FN) else {
        return Err(format!(
            "workspace-exclude-lane: FAIL -- no `{C1_FN}()` in {RUN_CI}. That function IS \
             this gate's population; without it there is nothing to check and a pass would be \
             a lie."
        ));
    };
    let mut excludes: Vec<String> = Vec::new();
    for name in EXCLUDE_RE.findall(body) {
        if !excludes.contains(&name) {
            excludes.push(name);
        }
    }
    if excludes.is_empty() {
        return Err(format!(
            "workspace-exclude-lane: FAIL -- `{C1_FN}` excludes NOTHING, so this gate has no \
             subjects. That is either a reader that stopped matching `--exclude`, or a \
             genuinely un-excluded workspace test \u{2014} in which case delete this gate rather \
             than let it report green forever."
        ));
    }
    // The other functions and the code outside them, comments left out.
    let elsewhere: String = defs
        .funcs
        .iter()
        .filter(|(name, _)| name.as_str() != C1_FN)
        .map(|(_, text)| text.as_str())
        .chain([defs.top.as_str()])
        .collect::<Vec<_>>()
        .join("\n");
    let members = workspace_members(inputs.manifest.as_deref())?;
    let named = DASH_P_RE.findall(&elsewhere);
    let mut fail: Vec<String> = Vec::new();
    for pkg in &excludes {
        if !members.contains(pkg) {
            fail.push(format!(
                "  workspace-exclude-lane: NOT-A-MEMBER  {pkg} \u{2014} `{C1_FN}` excludes it but \
                 {MANIFEST}'s `members` does not list it.\n    An `--exclude` for a package \
                 that does not exist is a clause with no subject: it excludes nothing and \
                 quietly suggests the crate is handled. Delete the exclude, or fix the name."
            ));
            continue;
        }
        if !named.contains(pkg) {
            fail.push(format!(
                "  workspace-exclude-lane: UNRUN        {pkg} \u{2014} excluded from `cargo test \
                 --workspace` and named by NO `-p` test call anywhere else in {RUN_CI}.\n    \
                 Its ENTIRE default test set therefore runs nowhere, and nothing reds: `cargo \
                 test` cannot fail on a crate it was told to skip (R311y780 paid for this at \
                 one-module scale \u{2014} `admin_read_permit_tests` \"was running in no \
                 lane\").\n    Add an isolated lane (`cargo test -p {pkg} \u{2026}`), the way \
                 the other exclusions each have one."
            ));
        } else {
            report.out(format!("  workspace-exclude-lane: RUN          {pkg}"));
        }
    }
    report.out(format!(
        "  workspace-exclude-lane: {} member(s) excluded from `{C1_FN}`, each checked for an \
         isolated `-p` run and for membership",
        excludes.len()
    ));
    report.out(
        "  workspace-exclude-lane: NOT covered here -- that the isolated lane runs the SAME \
         tests `--workspace` would have. This checks the crate is tested somewhere, not that \
         the set matches; comparing sets needs a build (nondefault-tests-gate.sh --census is \
         that shape)",
    );
    if fail.is_empty() {
        return Ok(0);
    }
    report.out("");
    for line in &fail {
        report.out(line);
    }
    Ok(1)
}

/// The script's `run` as a process: a `SystemExit` message goes to stderr, exit 1.
fn check_over(inputs: Result<Inputs, String>) -> Report {
    let inputs = match inputs {
        Ok(inputs) => inputs,
        Err(e) => return Report::refused(e),
    };
    let mut report = Report::default();
    match run(&inputs, &mut report) {
        Ok(code) => report.code = code,
        Err(message) => {
            report.err(message);
            report.code = 1;
        }
    }
    report
}

const COVERED: &str = "layer_c1_cargo_test() {\n    (cd crates && cargo test --workspace \\\n        --exclude a \\\n        --exclude b --quiet)\n}\nlayer_x() {\n    cargo test -p a --quiet || return 1\n    cargo test -p b --quiet || return 1\n}\n";

const MEMBERS_ABC: &str = "\"a\"\n    \"b\"\n    \"c\"\n";

/// One selftest fixture: what `drive` returns (2 for a `SystemExit`), its stdout going to
/// `report` as the script's does.
fn drive(runci: &str, members: &str, report: &mut Report) -> u8 {
    let inputs = Inputs {
        run_ci: Some(runci.to_string()),
        manifest: Some(format!("[workspace]\nmembers = [\n    {members}]\n")),
    };
    run(&inputs, report).unwrap_or(2)
}

/// The selftest's fixtures: label, run-ci text, the code `drive` must give, the failure line.
fn cases() -> Vec<(&'static str, String, u8, &'static str)> {
    vec![
        (
            "covered",
            COVERED.to_string(),
            0,
            "a fully covered fixture was reported as failing",
        ),
        (
            "unrun",
            COVERED.replace(
                "--exclude b --quiet",
                "--exclude b \\\n        --exclude c --quiet",
            ),
            1,
            "an excluded crate with no isolated `-p` run was not caught",
        ),
        (
            "self-satisfying",
            "layer_c1_cargo_test() {\n    (cd crates && cargo test --workspace --exclude a \
             --quiet)\n    cargo test -p a --quiet\n}\n"
                .to_string(),
            1,
            "a `-p` inside the C1 body was accepted as an isolated lane",
        ),
        (
            "non-member",
            COVERED.replace("--exclude a", "--exclude ghost"),
            1,
            "an `--exclude` for a non-member was not caught",
        ),
        (
            "excludes nothing",
            "layer_c1_cargo_test() {\n    cargo test --workspace --quiet\n}\n".to_string(),
            2,
            "a C1 function excluding nothing did not hard-fail",
        ),
        (
            "no C1 function",
            "layer_other() {\n    cargo test --workspace --exclude a\n}\n".to_string(),
            2,
            "an absent C1 function did not hard-fail",
        ),
        (
            "brace in a heredoc",
            COVERED.replace(
                "    (cd crates && cargo test --workspace",
                "    cat <<EOF\n}\nEOF\n    (cd crates && cargo test --workspace",
            ),
            0,
            "a `}` in a heredoc ended the C1 body before its excludes",
        ),
        (
            "brace in a string",
            COVERED.replace(
                "    (cd crates && cargo test --workspace",
                "    echo \"}\"\n    (cd crates && cargo test --workspace",
            ),
            0,
            "a `}` in a string ended the C1 body before its excludes",
        ),
        (
            "a -p only in a comment",
            COVERED.replace(
                "    cargo test -p b --quiet",
                "    # cargo test -p b --quiet",
            ),
            1,
            "a `-p` only in a comment was accepted as an isolated lane",
        ),
        (
            "unreadable",
            format!("{COVERED}broken() {{\n    echo 'open\n}}\n"),
            2,
            "a run-ci.sh the shell reader cannot split did not hard-fail",
        ),
    ]
}

fn selftest() -> Report {
    let mut report = Report::default();
    let mut failures = Vec::new();
    for (_, runci, want, failure) in cases() {
        if drive(&runci, MEMBERS_ABC, &mut report) != want {
            failures.push(failure);
        }
    }
    if !failures.is_empty() {
        report.out("  workspace-exclude-lane: SELFTEST FAILED");
        for f in failures {
            report.out(format!("    - {f}"));
        }
        report.code = 1;
        return report;
    }
    report.out(
        "  workspace-exclude-lane: selftest passed (unrun, self-satisfying, non-member, a -p \
         only in a comment, 2 population-zero, 1 unreadable, 3 clean)",
    );
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree (default)"),
    Arg::flag(&["--selftest"], "selftest").help("drive the shapes against fixtures"),
])
.description("Every member Layer C1 excludes from `cargo test --workspace` must be tested by another lane, and must actually be a member.");

impl Gate for WorkspaceExcludeLane {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify workspace_exclude_lane_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        check_over(
            cx.corpus()
                .map_err(|e| e.to_string())
                .and_then(Inputs::of_corpus),
        )
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::{cases, check_over, drive, selftest, Inputs, MEMBERS_ABC};
    use crate::gate::Report;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "workspace_exclude_lane_gate");
    }

    fn case(label: &str) {
        let (_, runci, want, failure) = cases().into_iter().find(|c| c.0 == label).unwrap();
        let mut report = Report::default();
        assert_eq!(drive(&runci, MEMBERS_ABC, &mut report), want, "{failure}");
    }

    #[test]
    fn workspace_exclude_lane_gate_passes_a_covered_tree() {
        case("covered");
        let mut report = Report::default();
        let (_, runci, _, _) = cases().remove(0);
        drive(&runci, MEMBERS_ABC, &mut report);
        assert!(report
            .stdout
            .starts_with("  workspace-exclude-lane: RUN          a\n  workspace-exclude-lane: RUN          b\n  workspace-exclude-lane: 2 member(s)"));
    }

    #[test]
    fn workspace_exclude_lane_gate_catches_an_unrun_exclude() {
        case("unrun");
    }

    #[test]
    fn workspace_exclude_lane_gate_refuses_a_self_satisfying_body() {
        case("self-satisfying");
    }

    #[test]
    fn workspace_exclude_lane_gate_catches_a_non_member() {
        case("non-member");
    }

    #[test]
    fn workspace_exclude_lane_gate_hard_fails_an_empty_population() {
        case("excludes nothing");
        case("no C1 function");
    }

    /// Red if the C1 body is read by balancing braces again: a `}` in a heredoc or a string ends
    /// it before its excludes, and a population of zero hard-fails.
    #[test]
    fn workspace_exclude_lane_gate_reads_a_brace_in_a_heredoc_or_a_string_as_text() {
        case("brace in a heredoc");
        case("brace in a string");
    }

    /// Red if a comment is read as code: a `-p` there runs nothing.
    #[test]
    fn workspace_exclude_lane_gate_catches_a_dash_p_only_in_a_comment() {
        case("a -p only in a comment");
    }

    #[test]
    fn workspace_exclude_lane_gate_hard_fails_a_script_it_cannot_split() {
        case("unreadable");
        let report = check_over(Ok(Inputs {
            run_ci: Some(format!(
                "{}broken() {{\n    echo 'open\n}}\n",
                super::COVERED
            )),
            manifest: Some(format!("[workspace]\nmembers = [\n    {MEMBERS_ABC}]\n")),
        }));
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                1,
                "workspace-exclude-lane: FAIL -- scripts/run-ci.sh cannot be read as shell \
                 (line 11: a ' is not closed), so its `layer_c1_cargo_test()` cannot be told \
                 apart from the code around it\n"
            )
        );
    }

    #[test]
    fn workspace_exclude_lane_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report.stdout.ends_with(
            "  workspace-exclude-lane: selftest passed (unrun, self-satisfying, non-member, a -p \
             only in a comment, 2 population-zero, 1 unreadable, 3 clean)\n"
        ));
    }

    /// Red if a member named by its directory under the workspace root (`crates/a`) is not
    /// read as the package `a` an `--exclude` names.
    #[test]
    fn workspace_exclude_lane_gate_reads_a_member_by_its_directory_name() {
        let mut report = Report::default();
        let code = super::drive(
            super::COVERED,
            "\"crates/a\"\n    \"crates/b/\"\n    \"crates/c\"\n",
            &mut report,
        );
        assert_eq!(code, 0, "{}", report.stdout);
        let mut report = Report::default();
        assert_eq!(
            super::drive(super::COVERED, "\"crates/c\"\n", &mut report),
            1
        );
        assert!(report.stdout.contains("NOT-A-MEMBER  a"));
    }

    #[test]
    fn workspace_exclude_lane_gate_reports_a_missing_input_on_stderr() {
        let report = check_over(Ok(Inputs {
            run_ci: None,
            manifest: None,
        }));
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                1,
                "workspace-exclude-lane: FAIL -- scripts/run-ci.sh is missing\n"
            )
        );
        let report = check_over(Ok(Inputs {
            run_ci: Some(super::COVERED.to_string()),
            manifest: Some("[workspace]\n".to_string()),
        }));
        assert!(report.stderr.contains("no `members = [...]` in Cargo.toml"));
    }
}
