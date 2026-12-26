// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workspace-exclude-lane`: every member Layer C1 excludes from `cargo test --workspace` is
//! tested by another lane, and is a member, and no lane's selection of the whole workspace builds
//! `zenoh` on both of its engines.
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
//! comment is no code), and zero is a failure. Each excluded package must be a workspace member, by
//! the name cargo gives its package (`crates/wz-zenoh` is `zenoh`), and must be named by a
//! `cargo test -p` invocation elsewhere in `scripts/run-ci.sh` (its other functions and the code
//! outside them), so the exclusion cannot satisfy itself. Feature-only-reachable tests are the
//! non-default test census's, not this gate's.
//!
//! # One engine to a selection
//!
//! `zenoh`'s features `engine-tokio` and `engine-coop` name the engine its sessions run on, and a
//! build of both runs the tokio one and has no `zenoh::test_support`. cargo resolves a selection's
//! features once, so one member that names the tokio engine moves every crate above `zenoh` onto
//! it, whichever its own manifest names. Each function of `scripts/run-ci.sh` that builds the
//! whole workspace (`test`, `clippy`, `check` or `build` `--workspace`) is asked cargo's own
//! resolution of what it selects, the members it leaves out by name left out, and one that turns
//! both on is a finding. The members a function leaves out by `nostd_workspace_members` stay in
//! the question: none reads `zenoh`, and one that came to would be refused here, never missed.
//! The lane of `zenoh` itself builds both engines on purpose (Layer C1zen) and selects no other
//! crate, so it is not asked. The rule ends with `engine-tokio`.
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
//! 4. The script read a member's name off its directory in the root manifest, which is not the
//!    name of every package; this asks `cargo metadata`. The rule of one engine is this gate's.

use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::pyre::{self, Re};
use wz_corpus::shell::parse_shell;
use wz_corpus::{py, Corpus};

use super::nostd_workspace_members::{
    called_process_error, enables_node, workspace_graph, workspace_members,
};
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: true,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`): its fixtures are in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const RUN_CI: &str = "scripts/run-ci.sh";
const C1_FN: &str = "layer_c1_cargo_test";
/// The package whose engine a selection may choose once, and the feature nodes that name one.
const ENGINE_CRATE: &str = "zenoh";
const ENGINES: [(&str, &str); 2] = [
    ("engine-tokio", "zenoh feature \"engine-tokio\""),
    ("engine-coop", "zenoh feature \"engine-coop\""),
];

static EXCLUDE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--exclude\s+([A-Za-z0-9_-]+)", pyre::NONE));
static DASH_P_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"-p\s+([A-Za-z0-9_-]+)", pyre::NONE));
/// A cargo call that builds the whole workspace; `cargo tree` and `cargo update` build nothing.
static WHOLE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(?:test|clippy|check|build)\s+--workspace\b", pyre::NONE));

/// The gate.
pub struct WorkspaceExcludeLane;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &WorkspaceExcludeLane;

/// What the gate reads: the script (`None`: not a file), and what cargo says of the workspace.
struct Inputs<'a> {
    run_ci: Option<String>,
    /// the members, by package name
    members: Vec<String>,
    /// `cargo tree <args>` of the workspace
    tree: &'a dyn Fn(&[&str]) -> Result<String, String>,
}

/// The script of `corpus`, as the script this gate replaces reads it.
fn run_ci_of(corpus: &Corpus) -> Result<Option<String>, String> {
    match corpus.file(RUN_CI) {
        None => Ok(None),
        Some(file) => file
            .text()
            .map(|t| Some(py::universal_newlines(t)))
            .map_err(|e| format!("workspace-exclude-lane: {RUN_CI}: {e}")),
    }
}

/// `cargo tree <args>` of the workspace; empty when what it inverts is not in the selection.
fn tree_of(corpus: &Corpus, args: &[&str]) -> Result<String, String> {
    // Locked, so an answer is one the machine keeps while no manifest moves.
    let args = &[&["--locked"][..], args].concat();
    let run = corpus.cargo_tree("", args).map_err(|e| e.to_string())?;
    if run.code == Some(0) {
        return Ok(run.stdout.clone());
    }
    if run.stderr.contains("did not match any packages") {
        return Ok(String::new());
    }
    Err(called_process_error(
        &[&["cargo", "tree"][..], args].concat(),
        run.code,
    ))
}

/// The packages `body` leaves out by name, each once, in the order it names them.
fn excluded(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in EXCLUDE_RE.findall(body) {
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The engines of `zenoh` a selection of the whole workspace without `left_out` turns on.
fn engines_of(
    left_out: &[String],
    tree: &dyn Fn(&[&str]) -> Result<String, String>,
) -> Result<Vec<&'static str>, String> {
    let mut args = vec!["--workspace"];
    for name in left_out {
        args.extend(["--exclude", name.as_str()]);
    }
    args.extend(["-e", "features", "-i", ENGINE_CRATE, "--prefix", "depth"]);
    let tree = tree(&args)?;
    Ok(ENGINES
        .into_iter()
        .filter(|(_, node)| enables_node(&tree, node))
        .map(|(engine, _)| engine)
        .collect())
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
    let excludes = excluded(body);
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
    let members = &inputs.members;
    let named = DASH_P_RE.findall(&elsewhere);
    let mut fail: Vec<String> = Vec::new();
    for pkg in &excludes {
        if !members.contains(pkg) {
            fail.push(format!(
                "  workspace-exclude-lane: NOT-A-MEMBER  {pkg} \u{2014} `{C1_FN}` excludes it but \
                 cargo names no member of the workspace so.\n    An `--exclude` for a package \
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
         the set matches; comparing sets needs a build (nondefault-tests-census.sh --census is \
         that shape)",
    );
    for (name, body) in &defs.funcs {
        if WHOLE_RE.search(body).is_none() {
            continue;
        }
        let left_out = excluded(body);
        let engines = engines_of(&left_out, inputs.tree)
            .map_err(|e| format!("workspace-exclude-lane: FAIL -- cargo could not answer: {e}"))?;
        if engines.len() < ENGINES.len() {
            let on = engines.first().copied().unwrap_or("no engine");
            report.out(format!(
                "  workspace-exclude-lane: ONE-ENGINE   {name} builds `{ENGINE_CRATE}` on {on}"
            ));
            continue;
        }
        let without: String = left_out
            .iter()
            .map(|pkg| format!(" --exclude {pkg}"))
            .collect();
        fail.push(format!(
            "  workspace-exclude-lane: TWO-ENGINES  {name} \u{2014} what it selects turns \
             `{ENGINE_CRATE}`'s {} on together.\n    Every crate above `{ENGINE_CRATE}` is then \
             built on the tokio engine, whichever its manifest names, and without \
             `zenoh::test_support`, which a test of theirs may use.\n    `cargo tree \
             --workspace{without} -e features -i {ENGINE_CRATE}` names the member that turns \
             the other engine on: leave it out here and test it in a lane of its own, as Layer \
             C1zen does `zenoh`.",
            engines.join(" and ")
        ));
    }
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
fn check_over(inputs: &Inputs) -> Report {
    let mut report = Report::default();
    match run(inputs, &mut report) {
        Ok(code) => report.code = code,
        Err(message) => {
            report.err(message);
            report.code = 1;
        }
    }
    report
}

/// [`check_over`] what `corpus` holds and cargo says of it.
fn check_corpus(corpus: &Corpus) -> Result<Report, String> {
    let run_ci = run_ci_of(corpus)?;
    let graph = workspace_graph(corpus)
        .map_err(|e| format!("workspace-exclude-lane: cargo could not answer: {e}"))?;
    let members = graph
        .json()
        .and_then(workspace_members)
        .map_err(|e| format!("workspace-exclude-lane: cargo could not answer: {e}"))?;
    let tree = |args: &[&str]| tree_of(corpus, args);
    Ok(check_over(&Inputs {
        run_ci,
        members,
        tree: &tree,
    }))
}

const COVERED: &str = "layer_c1_cargo_test() {\n    (cd crates && cargo test --workspace \\\n        --exclude a \\\n        --exclude b --quiet)\n}\nlayer_x() {\n    cargo test -p a --quiet || return 1\n    cargo test -p b --quiet || return 1\n}\n";

const MEMBERS_ABC: [&str; 3] = ["a", "b", "c"];

/// The workspace of the fixtures, whose member `b` alone turns the tokio engine on.
fn fixture_tree(args: &[&str]) -> Result<String, String> {
    let coop = "0zenoh v1.0.0\n1zenoh feature \"engine-coop\"\n2a v0.1.0\n";
    let tokio = "1zenoh feature \"engine-tokio\"\n2zenoh feature \"default\"\n3b v0.1.0\n";
    let without_b = args.windows(2).any(|w| w == ["--exclude", "b"]);
    Ok(if without_b {
        coop.to_string()
    } else {
        format!("{coop}{tokio}")
    })
}

/// The inputs of a fixture whose script is `run_ci`.
fn fixture(run_ci: Option<String>) -> Inputs<'static> {
    Inputs {
        run_ci,
        members: MEMBERS_ABC.map(str::to_string).to_vec(),
        tree: &fixture_tree,
    }
}

/// One selftest fixture: what `drive` returns (2 for a `SystemExit`), its stdout going to
/// `report` as the script's does.
fn drive(runci: &str, report: &mut Report) -> u8 {
    run(&fixture(Some(runci.to_string())), report).unwrap_or(2)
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
            "two engines in C1",
            COVERED.replace("        --exclude b --quiet", "        --quiet"),
            1,
            "a selection that turns both engines on was not caught",
        ),
        (
            "two engines in another selection",
            format!("{COVERED}layer_y() {{\n    cargo clippy --workspace --exclude a\n}}\n"),
            1,
            "a selection of another function was not asked, or was answered by C1's exclusions",
        ),
        (
            "a tree of the workspace",
            format!("{COVERED}layer_y() {{\n    cargo tree --workspace -i zenoh\n}}\n"),
            0,
            "a call that builds nothing was held to one engine",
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
        if drive(&runci, &mut report) != want {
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
         only in a comment, 2 of two engines, 2 population-zero, 1 unreadable, 4 clean)",
    );
    report
}

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("read the real tree (default)"),
    Arg::flag(&["--selftest"], "selftest").help("drive the shapes against fixtures"),
])
.description("Every member Layer C1 excludes from `cargo test --workspace` must be tested by another lane, and must actually be a member; and no selection of the whole workspace may build `zenoh` on both of its engines.");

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

    fn selftest_reads(&self) -> Option<Reads> {
        Some(SELFTEST_READS)
    }

    fn check(&self, cx: &Context) -> Report {
        cx.corpus()
            .map_err(|e| e.to_string())
            .and_then(check_corpus)
            .unwrap_or_else(Report::refused)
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
    use super::{cases, check_over, drive, engines_of, fixture, fixture_tree, selftest, Inputs};
    use crate::gate::Report;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "workspace_exclude_lane_gate");
    }

    fn case(label: &str) {
        let (_, runci, want, failure) = cases().into_iter().find(|c| c.0 == label).unwrap();
        let mut report = Report::default();
        assert_eq!(drive(&runci, &mut report), want, "{failure}");
    }

    #[test]
    fn workspace_exclude_lane_gate_passes_a_covered_tree() {
        case("covered");
        let mut report = Report::default();
        let (_, runci, _, _) = cases().remove(0);
        drive(&runci, &mut report);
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
        let report = check_over(&fixture(Some(format!(
            "{}broken() {{\n    echo 'open\n}}\n",
            super::COVERED
        ))));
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
             only in a comment, 2 of two engines, 2 population-zero, 1 unreadable, 4 clean)\n"
        ));
    }

    /// Red if a selection that turns both engines on passes, if a function is answered by another
    /// function's exclusions, or if one engine, or none, is a finding.
    #[test]
    fn workspace_exclude_lane_gate_refuses_two_engines_in_one_selection() {
        case("two engines in C1");
        case("two engines in another selection");
        case("a tree of the workspace");
        let left =
            |names: &[&str]| -> Vec<String> { names.iter().map(|s| s.to_string()).collect() };
        assert_eq!(
            engines_of(&left(&["a"]), &fixture_tree),
            Ok(vec!["engine-tokio", "engine-coop"])
        );
        assert_eq!(
            engines_of(&left(&["a", "b"]), &fixture_tree),
            Ok(vec!["engine-coop"])
        );
        assert_eq!(engines_of(&[], &|_| Ok(String::new())), Ok(vec![]));
        let mut report = Report::default();
        let runci = format!(
            "{}layer_y() {{\n    cargo clippy --workspace --exclude a\n}}\n",
            super::COVERED
        );
        assert_eq!(drive(&runci, &mut report), 1);
        assert!(
            report.stdout.contains(
                "TWO-ENGINES  layer_y \u{2014} what it selects turns `zenoh`'s engine-tokio and \
                 engine-coop on together"
            ) && report
                .stdout
                .contains("ONE-ENGINE   layer_c1_cargo_test builds `zenoh` on engine-coop\n")
                && report
                    .stdout
                    .contains("`cargo tree --workspace --exclude a -e features -i zenoh`"),
            "{}",
            report.stdout
        );
    }

    /// Red if a cargo that does not answer is read as a selection with one engine.
    #[test]
    fn workspace_exclude_lane_gate_hard_fails_when_cargo_does_not_answer() {
        let report = check_over(&Inputs {
            tree: &|_| Err("no answer".to_string()),
            ..fixture(Some(super::COVERED.to_string()))
        });
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                1,
                "workspace-exclude-lane: FAIL -- cargo could not answer: no answer\n"
            )
        );
    }

    #[test]
    fn workspace_exclude_lane_gate_reports_a_missing_input_on_stderr() {
        let report = check_over(&fixture(None));
        assert_eq!(
            (report.code, report.stderr.as_str()),
            (
                1,
                "workspace-exclude-lane: FAIL -- scripts/run-ci.sh is missing\n"
            )
        );
    }
}
