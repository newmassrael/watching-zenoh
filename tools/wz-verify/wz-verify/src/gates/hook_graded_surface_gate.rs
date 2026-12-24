// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `hook-surface`: every check of the commit hook declares which surface it grades (`# grades:
//! <surface>`), and the declaration holds against the check's own code.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! hook_graded_surface_gate`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! Every check of `.githooks/pre-commit` declares which surface it grades (`# grades: <surface>`),
//! and the declaration holds against the check's own code: a check that selects its population from
//! the index must not judge the working tree, and the reverse. The population is every `# ─── Check
//! <n>` section of the hook, read from its own headers, and the four surfaces are the ones the
//! checks' markers measured; a check with no declaration, an unknown surface, or code that reads
//! another surface is a finding, and no check is a failure.
//!
//! # Differences from the script
//!
//! 1. The hook is read from the corpus (README, case 12); Python reads the working tree.
//! 2. A hook that is not there: Python dies with a traceback (exit 1); the port prints the
//!    `FileNotFoundError` line on stderr and exits 1.

use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[".githooks/pre-commit"],
    env: &[],
    outside: &[],
};

const HOOK: &str = ".githooks/pre-commit";
const SURFACES: [&str; 4] = ["index-paths", "index-content", "worktree", "not-a-file"];

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
]);

static SECTION_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        "^# \u{2500}\u{2500}\u{2500} (Check \\d+)\\b[^\\n]*$",
        pyre::M,
    )
});
static GRADES_RE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^#\s*grades:\s*([a-z-]+)\b", pyre::M));
static INDEX_CONTENT: LazyLock<[Re; 6]> = LazyLock::new(|| {
    [
        Re::new(r#"git\s+show\s+["']?:"#, pyre::NONE),
        Re::new(r#"git\s+cat-file\s+\S+\s+["']?:"#, pyre::NONE),
        Re::new(r"\s':'(\s|$)", pyre::NONE),
        // The tree object of the index: what reads it reads the staged bytes.
        Re::new(r"git\s+write-tree", pyre::NONE),
        // A range that ends at the index ends at the staged bytes, as the ':' argument is them.
        Re::new(r"\s'[^'\s]+\.\.:'(\s|$)", pyre::NONE),
        // The program's own word for the index, whose tools and table it reads by blob: its
        // selftest holds that a file changed on disk alone moves nothing.
        Re::new(r"\btool_memory_gate\.py\s+--staged\b", pyre::NONE),
    ]
});
static INDEX_PATHS: LazyLock<[Re; 2]> = LazyLock::new(|| {
    [
        Re::new(r"git\s+diff\s+--cached", pyre::NONE),
        Re::new(r"_staged_matching", pyre::NONE),
    ]
});
/// Commands that can only read the checkout. `wz_lock_offline_grade` is the door of
/// `scripts/lib/lock-offline-grade.sh`, which the hook sources and which runs `cargo metadata` in
/// each lock's directory of the checkout.
static WORKTREE_CMD: LazyLock<[Re; 7]> = LazyLock::new(|| {
    [
        Re::new(r"cargo\s+fmt", pyre::NONE),
        Re::new(r"cargo\s+clippy", pyre::NONE),
        Re::new(r"mnemosyne-cli\s+validate-workspace", pyre::NONE),
        Re::new(r"\bvalidate_once\.py\b", pyre::NONE),
        Re::new(r"\brustfmt(?![\w.-])", pyre::NONE),
        Re::new(r"cargo\s+metadata", pyre::NONE),
        Re::new(r"\bwz_lock_offline_grade\b", pyre::NONE),
    ]
});
static COMMENT_OR_ECHO: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(#|echo\b|printf\b)", pyre::NONE));
/// `command -v <tool>` asks whether a tool exists and runs nothing.
static PRESENCE_PROBE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bcommand\s+-v\b", pyre::NONE));

/// (name, body) for every Check section, each running to the next.
fn sections(text: &str) -> Vec<(String, &str)> {
    let hits: Vec<(usize, String)> = SECTION_RE
        .finditer(text)
        .iter()
        .map(|m| (m.start(), m.g(1).to_string()))
        .collect();
    hits.iter()
        .enumerate()
        .map(|(i, (pos, name))| {
            let end = hits.get(i + 1).map_or(text.len(), |next| next.0);
            (name.clone(), &text[*pos..end])
        })
        .collect()
}

fn declared(body: &str) -> Option<&str> {
    GRADES_RE.search(body).map(|m| m.g(1))
}

fn any(body: &str, pats: &[Re]) -> bool {
    pats.iter().any(|p| p.search(body).is_some())
}

/// The section's code: no comments, no `echo`/`printf` payloads, no presence probes.
fn code_lines(body: &str) -> Vec<&str> {
    py::splitlines(body)
        .into_iter()
        .filter(|ln| COMMENT_OR_ECHO.match_(ln).is_none() && PRESENCE_PROBE.search(ln).is_none())
        .collect()
}

/// (index_content, index_paths, worktree_cmd) for one section body.
fn markers(body: &str) -> (bool, bool, bool) {
    let code = code_lines(body);
    let joined = code.join("\n");
    let content = any(&joined, &*INDEX_CONTENT);
    let paths = any(&joined, &*INDEX_PATHS);
    let rest = code
        .iter()
        .filter(|ln| !any(ln, &*INDEX_CONTENT))
        .copied()
        .collect::<Vec<_>>()
        .join("\n");
    (content, paths, any(&rest, &*WORKTREE_CMD))
}

fn check(hook_text: &str) -> (bool, Vec<String>) {
    let mut lines = Vec::new();
    let mut ok = true;
    let secs = sections(hook_text);
    if secs.is_empty() {
        return (
            false,
            vec![
                "hook-surface FAIL: no `# \u{2500}\u{2500}\u{2500} Check <n>` section was found. That \
                 is the scan having stopped scanning, not the hook having no checks -- a \
                 population of zero is not a pass."
                    .to_string(),
            ],
        );
    }
    let mut counts = [0usize; 4];
    let surfaces = SURFACES.join(", ");
    for (name, body) in &secs {
        let (content, paths, wt) = markers(body);
        let Some(surface) = declared(body) else {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares no `# grades: <surface>`. Which artifact a \
                 check grades is the difference between blocking a bad commit and blessing one, \
                 and 'nobody wrote it down' must not look like 'this one really does grade the \
                 checkout'. One of {surfaces}."
            ));
            continue;
        };
        let Some(slot) = SURFACES.iter().position(|s| *s == surface) else {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `{surface}`, which is not one of {surfaces}."
            ));
            continue;
        };
        counts[slot] += 1;
        if surface == "index-content" && !content {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `index-content` and reads none. Listing \
                 staged PATHS is not reading staged BYTES -- `git diff --cached --name-only` \
                 picks the population and says nothing about what is in it. Read the blob with \
                 `git show \":$path\"`."
            ));
        } else if surface == "index-paths" && !paths {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `index-paths` and never asks git which \
                 paths are staged."
            ));
        } else if surface.starts_with("index") && wt {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `{surface}` and runs a command over the \
                 CHECKOUT. Those are different artifacts and they disagree in both directions -- \
                 a commit carrying unformatted bytes passes while the tree is clean, and a clean \
                 commit is blocked by drift it does not carry. Both reproduced for open-debt item \
                 621."
            ));
        } else if surface == "worktree" && !wt {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `worktree` and runs no command that reads \
                 the checkout, so nothing can ever refute the label. Declare what it does grade."
            ));
        } else if surface == "not-a-file" && (content || paths || wt) {
            ok = false;
            lines.push(format!(
                "hook-surface FAIL: `{name}` declares `not-a-file` and touches a file surface \
                 after all."
            ));
        } else {
            lines.push(format!("  hook-surface: {name} -> {surface}"));
        }
    }
    let shown: Vec<String> = SURFACES
        .iter()
        .zip(counts)
        .filter(|(_, n)| *n > 0)
        .map(|(s, n)| format!("{n} {s}"))
        .collect();
    lines.push(format!(
        "  hook-surface: {} check(s); {}",
        secs.len(),
        shown.join(", ")
    ));
    (ok, lines)
}

// ---------------------------------------------------------------------------------------------
// The selftest.

fn sec(name: &str, grades: Option<&str>, body: &str) -> String {
    let mut head = format!(
        "# \u{2500}\u{2500}\u{2500} {name} \u{2014} fixture \u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\u{2500}\n"
    );
    if let Some(grades) = grades {
        head.push_str(&format!("# grades: {grades}\n"));
    }
    format!("{head}{body}\n")
}

const SELECT: &str = "staged=$(git diff --cached --name-only)\n";
const FMT_TREE: &str = "cargo fmt --all -- --check\n";
const READ_BLOB: &str = "git show \":$path\" | rustfmt --check --edition 2021\n";
const SPEC_ARG: &str = "wz_schema_pin_gate ':' 'pre-commit' 'the index'\n";
const WRITE_TREE: &str = "tree=\"$(git write-tree)\"\nwz_change_gates \"$tree\" 'pre-commit'\n";
const RANGE_TO_INDEX: &str = "python3 -I scripts/lib/test_sets.py --check --range 'HEAD..:'\n";
const RANGE_OF_COMMITS: &str =
    "python3 -I scripts/lib/test_sets.py --check --range 'HEAD~1..HEAD'\n";
const STAGED_TOOLS: &str = "python3 -I -B scripts/lib/tool_memory_gate.py --staged \"$from\"\n";
const TOOLS_OF_THE_DISK: &str = "python3 -I -B scripts/lib/tool_memory_gate.py --check\n";
const IDENT: &str = "wz_ident_gate_pending 'pre-commit'\n";

/// (name, verdict wanted, hook text).
fn cases() -> Vec<(&'static str, bool, String)> {
    let c1 = "Check 1";
    vec![
        ("the old Check 2: index paths, worktree verdict", false, sec(c1, Some("index-paths"), &format!("{SELECT}{FMT_TREE}"))),
        ("no declaration at all", false, sec(c1, None, READ_BLOB)),
        ("the new Check 2: index paths, index-fed formatter", true, sec(c1, Some("index-content"), &format!("{SELECT}{READ_BLOB}"))),
        ("index-content through a ':' spec argument", true, sec(c1, Some("index-content"), SPEC_ARG)),
        ("index-content through the tree of the index", true, sec(c1, Some("index-content"), WRITE_TREE)),
        ("index-content through a range that ends at the index", true, sec(c1, Some("index-content"), RANGE_TO_INDEX)),
        ("index-content declared over a range of commits", false, sec(c1, Some("index-content"), RANGE_OF_COMMITS)),
        ("index-content through the memory gate's reading of the index", true, sec(c1, Some("index-content"), STAGED_TOOLS)),
        ("index-content declared over the memory gate's reading of the disk", false, sec(c1, Some("index-content"), TOOLS_OF_THE_DISK)),
        ("index-content declared, only paths read", false, sec(c1, Some("index-content"), SELECT)),
        ("index-paths declared, no path query", false, sec(c1, Some("index-paths"), "echo hi\n")),
        ("a surface nobody defined", false, sec(c1, Some("staging-area"), READ_BLOB)),
        ("worktree declared and a worktree command present", true, sec(c1, Some("worktree"), FMT_TREE)),
        ("worktree declared with nothing to refute it", false, sec(c1, Some("worktree"), "echo hi\n")),
        (
            "worktree declared over the store's validator door",
            true,
            sec(c1, Some("worktree"), "exec python3 -I scripts/lib/validate_once.py\n"),
        ),
        (
            "worktree declared over rustfmt on a checkout file",
            true,
            sec(c1, Some("worktree"), "rustfmt --check --edition 2021 src/lib.rs\n"),
        ),
        (
            "worktree declared over the package graph of a lock's directory",
            true,
            sec(
                c1,
                Some("worktree"),
                &format!("{SELECT}(cd \"$lock_dir\" && cargo metadata --locked --offline)\n"),
            ),
        ),
        (
            "worktree declared over the offline lock grader's door",
            true,
            sec(
                c1,
                Some("worktree"),
                &format!("{SELECT}wz_lock_offline_grade \"$asked_locks\" 'pre-commit' || exit 1\n"),
            ),
        ),
        (
            "index-paths declared over the offline lock grader's door",
            false,
            sec(
                c1,
                Some("index-paths"),
                &format!("{SELECT}wz_lock_offline_grade \"$asked_locks\" 'pre-commit' || exit 1\n"),
            ),
        ),
        (
            "index-paths declared over the package graph of the checkout",
            false,
            sec(
                c1,
                Some("index-paths"),
                &format!("{SELECT}(cd \"$lock_dir\" && cargo metadata --locked --offline)\n"),
            ),
        ),
        (
            "an index query for rustfmt config files is not rustfmt",
            true,
            sec(
                c1,
                Some("index-content"),
                &format!(
                    "cfgs=\"$(git ls-files --cached -- '*/rustfmt.toml' '*/.rustfmt.toml')\"\n{READ_BLOB}"
                ),
            ),
        ),
        ("not-a-file, and it really is not", true, sec(c1, Some("not-a-file"), IDENT)),
        ("not-a-file while touching the index", false, sec(c1, Some("not-a-file"), SELECT)),
        (
            "several checks, one undeclared",
            false,
            format!("{}{}", sec(c1, Some("index-content"), READ_BLOB), sec("Check 2", None, SELECT)),
        ),
        (
            "a fix hint that names the worktree command",
            true,
            sec(
                c1,
                Some("index-content"),
                &format!(
                    "{SELECT}{READ_BLOB}    echo \"  fix: (cd crates && cargo fmt --all) && git add -u\" >&2\n"
                ),
            ),
        ),
        (
            "a COMMENT that names the worktree command",
            true,
            sec(c1, Some("index-content"), &format!("# this replaced cargo fmt --all -- --check\n{READ_BLOB}")),
        ),
        (
            "a presence PROBE for the formatter",
            true,
            sec(
                c1,
                Some("index-content"),
                &format!("    if ! command -v rustfmt >/dev/null 2>&1; then\n{READ_BLOB}"),
            ),
        ),
        ("no section at all", false, "# just a hook\n".to_string()),
    ]
}

/// What the selftest prints on stderr for each case that went the other way.
fn selftest_failures() -> Vec<String> {
    let mut out = Vec::new();
    for (name, want, text) in cases() {
        let (got, lines) = check(&text);
        if got != want {
            let py_bool = |b: bool| if b { "True" } else { "False" };
            out.push(format!(
                "  hook-surface SELFTEST `{name}`: got {}, expected {}",
                py_bool(got),
                py_bool(want)
            ));
            out.extend(lines.iter().map(|ln| format!("      {ln}")));
        }
    }
    out
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &HookGradedSurface;

/// The gate.
pub struct HookGradedSurface;

impl HookGradedSurface {
    fn run(cx: &Context, check_mode: bool, selftest: bool) -> Report {
        let mut report = Report::default();
        if selftest {
            let failures = selftest_failures();
            if !failures.is_empty() {
                for line in failures {
                    report.err(line);
                }
                report.code = 1;
                return report;
            }
            report.out(format!(
                "  hook-surface: selftest passed ({} cases, both verdicts)",
                cases().len()
            ));
        }
        if check_mode {
            let corpus = match cx.corpus() {
                Ok(corpus) => corpus,
                Err(e) => return Report::refused(e.to_string()),
            };
            let Some(file) = corpus.file(HOOK) else {
                return Report::refused(format!(
                    "FileNotFoundError: [Errno 2] No such file or directory: {}",
                    py::py_repr_str(&format!("{}/{HOOK}", cx.root().display()))
                ));
            };
            let text = match file.text() {
                Ok(text) => py::universal_newlines(text),
                Err(e) => return Report::refused(e.to_string()),
            };
            let (ok, lines) = check(&text);
            for ln in lines {
                if ok {
                    report.out(ln);
                } else {
                    report.err(ln);
                }
            }
            if !ok {
                report.code = 1;
            }
        }
        report
    }
}

impl Gate for HookGradedSurface {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify hook_graded_surface_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        Self::run(cx, true, false)
    }

    fn selftest(&self, cx: &Context) -> Report {
        Self::run(cx, false, true)
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let prog = prog(self);
        let args = match CLI.parse(prog, argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if !(args.flag("check") || args.flag("selftest")) {
            return CLI
                .error(prog, "pass exactly one of --check / --selftest")
                .into();
        }
        Self::run(cx, args.flag("check"), args.flag("selftest"))
    }

    fn cli(&self) -> Cli {
        CLI
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "hook_graded_surface_gate");
    }

    #[test]
    fn hook_graded_surface_judges_every_case_as_the_script_does() {
        assert_eq!(selftest_failures(), Vec::<String>::new());
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = HookGradedSurface.selftest(&cx);
        assert_eq!(
            report.stdout,
            "  hook-surface: selftest passed (24 cases, both verdicts)\n"
        );
    }

    #[test]
    fn hook_graded_surface_counts_each_declared_surface() {
        let text = format!(
            "{}{}",
            sec("Check 1", Some("index-content"), READ_BLOB),
            sec("Check 2", Some("worktree"), FMT_TREE)
        );
        let (ok, lines) = check(&text);
        assert!(ok);
        assert_eq!(
            lines,
            [
                "  hook-surface: Check 1 -> index-content",
                "  hook-surface: Check 2 -> worktree",
                "  hook-surface: 2 check(s); 1 index-content, 1 worktree",
            ]
        );
    }

    #[test]
    fn hook_graded_surface_wants_a_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let report = HookGradedSurface.main(&cx, &[]);
        assert_eq!(report.code, 2);
        assert!(report
            .stderr
            .ends_with("error: pass exactly one of --check / --selftest\n"));
    }
}
