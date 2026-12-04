// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `workspace-exclude-lane`: every member Layer C1 excludes from `cargo test --workspace` is
//! tested by another lane, and is a member.
//!
//! The port of `scripts/lib/workspace_exclude_lane_gate.py`, whose docstring states the
//! population (the `--exclude`s of `layer_c1_cargo_test`'s own body), coverage (a `-p` of the
//! package anywhere else in `run-ci.sh`) and membership (`crates/Cargo.toml`'s `members`).
//!
//! Deliberate differences:
//!
//! 1. The selftest builds its fixture trees in memory, where the script writes them to a
//!    temporary directory; what it prints is the same.
//! 2. A `run-ci.sh` or manifest that is not UTF-8 is refused with one line on stderr (exit 1),
//!    where the script dies with a traceback.

use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{prog, Context, Gate, Report};
use crate::text::py_str;

const RUN_CI: &str = "scripts/run-ci.sh";
const MANIFEST: &str = "crates/Cargo.toml";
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

/// The body of shell function `name`, by brace balance from its opener.
fn function_body<'t>(text: &'t str, name: &str) -> Option<&'t str> {
    let start = text.find(&format!("{name}() {{"))?;
    let bytes = text.as_bytes();
    let open = start + text[start..].find('{')?;
    let mut depth = 0i64;
    for (j, &byte) in bytes.iter().enumerate().skip(open) {
        if byte == b'{' {
            depth += 1;
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                return Some(&text[open..=j]);
            }
        }
    }
    None
}

/// The `members` list of the workspace manifest, comment-stripped; the error is the script's
/// `SystemExit` message.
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
    Ok(QUOTED.findall(&body))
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
    let Some(body) = function_body(text, C1_FN) else {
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
    let elsewhere = text.replace(body, "");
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
        "  workspace-exclude-lane: selftest passed (unrun, self-satisfying, non-member, 2 \
         population-zero, 1 clean)",
    );
    report
}

const USAGE: &str = "usage: workspace_exclude_lane_gate.py [-h] [--check] [--selftest]";

const HELP: &str = "usage: workspace_exclude_lane_gate.py [-h] [--check] [--selftest]\n\n\
                    Every member Layer C1 excludes from `cargo test --workspace` must be tested by\n\
                    another lane, and must actually be a member.\n\n\
                    options:\n  -h, --help  show this help message and exit\n  \
                    --check     read the real tree (default)\n  \
                    --selftest  drive the shapes against fixtures\n";

impl Gate for WorkspaceExcludeLane {
    fn python(&self) -> &'static str {
        "scripts/lib/workspace_exclude_lane_gate.py"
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

    /// The script's argparse: `--check` and `--selftest`, both optional; no argument checks.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let usage = |message: String| Report::usage_error(USAGE, prog(self), &message);
        let options = ["--help", "--check", "--selftest"];
        let mut selftest = false;
        let mut unknown: Vec<&str> = Vec::new();
        for arg in argv {
            let arg = arg.as_str();
            let (flag, attached) = match arg.split_once('=') {
                Some((flag, value)) if arg.starts_with("--") => (flag, Some(value)),
                _ => (arg, None),
            };
            let resolved: Vec<&str> = if flag == "-h" {
                vec!["--help"]
            } else if flag.starts_with("--") && flag.len() > 2 {
                match options.iter().find(|o| **o == flag) {
                    Some(exact) => vec![*exact],
                    None => options
                        .iter()
                        .copied()
                        .filter(|o| o.starts_with(flag))
                        .collect(),
                }
            } else {
                vec![]
            };
            match (resolved.as_slice(), attached) {
                ([], _) => unknown.push(arg),
                ([_, _, ..], _) => {
                    return usage(format!(
                        "ambiguous option: {flag} could match {}",
                        resolved.join(", ")
                    ))
                }
                (["--help"], None) => {
                    let mut report = Report::default();
                    report.stdout.push_str(HELP);
                    return report;
                }
                ([name], Some(value)) => {
                    let name = if *name == "--help" { "-h/--help" } else { name };
                    return usage(format!(
                        "argument {name}: ignored explicit argument {}",
                        py_str(value)
                    ));
                }
                (["--selftest"], None) => selftest = true,
                _ => {}
            }
        }
        if !unknown.is_empty() {
            return usage(format!("unrecognized arguments: {}", unknown.join(" ")));
        }
        if selftest {
            return self.selftest(cx);
        }
        self.check(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::{cases, check_over, drive, function_body, selftest, Inputs, MEMBERS_ABC};
    use crate::gate::Report;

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

    #[test]
    fn workspace_exclude_lane_gate_selftest_passes() {
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report.stdout.ends_with(
            "  workspace-exclude-lane: selftest passed (unrun, self-satisfying, non-member, 2 \
             population-zero, 1 clean)\n"
        ));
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
        assert!(report
            .stderr
            .contains("no `members = [...]` in crates/Cargo.toml"));
        assert_eq!(function_body("f() { a { b } } c", "f"), Some("{ a { b } }"));
    }
}
