// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `script-exercise-census`: every script under `scripts/` is exercised by a lane, or a row says
//! why no lane runs it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh script_exercise_census`.
//! It is the port of the script of the same name, whose output it gave byte for byte; that script
//! is deleted, and the rule is this file's. A python script's imports are read with
//! `wz_corpus::pyparse` (the script's `ast.parse`), its subprocess calls with
//! `round_fed_gate_reach::module_invocations`, `bx.toml` with `toml`, and every pattern with `pyre`.
//!
//! # The rule
//!
//! Every script under `scripts/` is exercised by a lane, or a row says why no lane runs it. The
//! population is every tracked file under `scripts/` that is a `.py` or `.sh` script, or an
//! executable with a shebang, but a vendored path or a generated file. Each is in exactly one
//! class: run (by a non-comment line of `scripts/run-ci.sh`, a workflow's run step or a composite
//! action's), selftested by such a line, imported or called by an exercised script, or declared
//! with a reason; a script in none is a finding, and so is a declaration for a script that is
//! exercised or gone.
//!
//! A lane also runs a script through bx: the `run` line of an action or a command of `bx.toml`
//! is followed as a line of the lane when an exercised script asks bx for it by name (`--action`,
//! `--product`, `--command` or `--checks`, whose line is its `plan`, and the name, on a line of code of a shell text, or side by side
//! in a list or tuple of a python script, as an argument vector is built), and when the landing
//! derives it on a candidate (`[land] derive`), whose failure returns the candidate, or judges it
//! after each landing (`[land] after`, which names sets of checks). An action no
//! lane asks for and the landing does not name reaches nothing, so a script only it runs is a
//! finding: the cure is a lane that runs the action, not a row.
//!
//! # Differences from the script
//!
//! 1. The tracked paths and their texts are the corpus's (`Corpus::entries`, the content of each
//!    blob), where the script runs `git ls-files` and reads each file from the disk: a tracked file
//!    deleted from the work tree is in neither, and a staged addition is in both.
//! 2. The shell mask is computed per character and read per byte, so a match offset into a line
//!    of non-ASCII text names the same character the script's offset names.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::ast::{Id, Tree, K};
use wz_corpus::pyparse::parse;
use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use super::round_fed_gate_reach::module_invocations;
use crate::gate::{prog, Context, Gate, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

const SCRIPTS: &str = "scripts/";
const LIB: &str = "scripts/lib/";
const RUN_CI: &str = "scripts/run-ci.sh";
const WORKFLOWS: &str = ".github/workflows/";
const ACTIONS: &str = ".github/actions/";
const YAML_SUFFIX: [&str; 2] = [".yml", ".yaml"];
const ACTION_NAMES: [&str; 2] = ["action.yml", "action.yaml"];
const VENDORED_SEGMENTS: [&str; 3] = ["vendor", "third-party", "third_party"];
const HEAD_LINES: usize = 10;
/// The file whose actions and commands a lane asks bx for by name, and whose landing derives.
const BX_TOML: &str = "bx.toml";
/// The flags of bx that run an action, a command or the plan of a set of checks of `BX_TOML` by its
/// name.
const BX_FLAGS: [&str; 4] = ["--action", "--product", "--command", "--checks"];

const RUN: &str = "RUN";
const SELFTESTED: &str = "SELFTESTED";
const IMPORTED: &str = "IMPORTED";
const DECLARED_CLASS: &str = "DECLARED";
const UNCLASSIFIED: &str = "UNCLASSIFIED";
const CLASS_ORDER: [&str; 5] = [RUN, SELFTESTED, IMPORTED, DECLARED_CLASS, UNCLASSIFIED];

static GENERATED_HEADER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^\s*(?:#|//)\s*(?:GENERATED\b|@generated\b)", pyre::NONE));

/// script, why no lane runs it, and the owner action that exercises it. Removing a row is free;
/// a row needs both strings, a script of the population, and that script in no other class.
const DECLARED: &[(&str, &str, &str)] = &[
    (
        "scripts/capture-validation.sh",
        "captures the validation corpus of the flow verdict in docker containers, once per corpus revision; no lane has docker or the pinned release's programs",
        "run by hand when the validation corpus is recaptured (docs/flow-zenoh-verdict.md 6.12)",
    ),
    (
        "scripts/capture-validation/build-bins.sh",
        "builds the pinned release's programs the validation corpus is captured with",
        "run through bx before scripts/capture-validation.sh when the corpus is recaptured",
    ),
    (
        "scripts/capture-validation/build-c-pico.sh",
        "builds the zenoh-c and zenoh-pico examples the validation corpus is captured with",
        "run by hand before scripts/capture-validation.sh when the corpus is recaptured",
    ),
    (
        "scripts/capture-validation/null-workload.sh",
        "one null protocol of the validation corpus, run by scripts/capture-validation.sh",
        "runs whenever scripts/capture-validation.sh runs",
    ),
    (
        "scripts/capture-validation/zenoh-workload.sh",
        "one zenoh workload of the validation corpus, run inside the capture container",
        "runs whenever scripts/capture-validation.sh runs",
    ),
    (
        "scripts/gc-build-artifacts.sh",
        "garbage collection of a build host's target directory, which changes the machine and grades nothing",
        "run by hand around a full run-ci.sh",
    ),
    (
        "scripts/host-bench/heap_sites.py",
        "runs each arm's router of an ap_matrix.py run under valgrind's massif, alone and under the stream; no lane has the matrix's programs or a quiet host, and every judgement of the read is its reader massif_sites.py's, whose selftest is a Layer C0 leg",
        "run by hand, or through bx on a quiet host, as step H0 of docs/c-abi-migration/query-heap.md (3.2) when the router's heap peak is read by site",
    ),
    (
        "scripts/bless-captures.sh",
        "writes the tracked captures of captures/, which a lane must not write; the byte-identity check of each capture, a crate test of the lanes, keeps what the encoders emit and its failure names this script",
        "run by hand by a commit that changes what an encoder of a tracked capture emits",
    ),
    (
        "scripts/build-wz-fixture.sh",
        "the recipe of the test fixtures that are builds of this tree's own programs (store `cargo`) (scripts/lib/fixtures.toml), which `fixtures.py ensure` runs when a test enters the fixture; no lane line names it, the test that asks for the fixture does",
        "runs whenever a test that enters one of its fixtures runs in its lane",
    ),
    (
        "scripts/install-mnemosyne-mcp.sh",
        "installs the store's MCP server for agent sessions; no lane speaks MCP",
        "run by hand when the store tool pin moves (CLAUDE.md, the stale MCP server)",
    ),
    (
        "scripts/install-shellcheck.sh",
        "installs the pinned shellcheck on a developer or fleet machine; hosted runners carry their own",
        "run by bx as the shellcheck tool's install (bx.toml), and by hand",
    ),
    (
        "scripts/kit-size-delta.sh",
        "builds kit images in a base tree and this one on a build machine; its reader kit_size_delta.py is selftested in Layer C0",
        "run through bx with the kit-size-delta label when a kit image's size is attributed",
    ),
    (
        "scripts/lib/artifact-root-bin/cargo",
        "the cargo that artifact-root.sh puts first on PATH when WZ_ARTIFACT_ROOT is set; a program reached through PATH is not read here",
        "runs on every cargo call of a lane or tool started with WZ_ARTIFACT_ROOT set",
    ),
    (
        "scripts/lib/image_top_report.py",
        "prints a built image's largest frames and symbols for a person to diff; needs the image and the arm binutils",
        "run by hand on two built images when a kit regression is attributed",
    ),
    (
        "scripts/lib/pc_profile.py",
        "maps a kit profile run's program-counter samples to functions; needs a profile run on the kit",
        "run by hand on the samples kit-lane.sh writes with KIT_PROFILE_OUT set",
    ),
    (
        "scripts/lib/schema-pin-gate.sh",
        "the store schema pin gate, sourced by the pre-commit and pre-push hooks",
        "runs on every commit and every push through the hooks",
    ),
    (
        "scripts/lib/test_build_size.sh",
        "measures one crate's test build into a fresh target directory, before and after a merge of its test executables",
        "run by hand on one host around a merge_tests.py move",
    ),
    (
        "scripts/measure-link-policies.sh",
        "builds the pico C library once per link policy row and runs the ignored measurement against each; minutes of runs a row, and its table reader, the wz-verify gate link_policy_table, is selftested in Layer C0",
        "run through bx when the table of docs/link-policy-effects.md is measured",
    ),
    (
        "scripts/pico-additional-forms.sh",
        "the recipe of the `pico-forms` test fixture, the pico C ABI library in its two forms (scripts/lib/fixtures.toml), which `fixtures.py ensure` runs when a test enters the fixture; no lane line names it, the test that asks for the fixture does",
        "runs whenever the differential test of the two forms runs in its lane",
    ),
    (
        "scripts/qnx-toolchain-env.sh",
        "sourced at a QNX SDP the caller provides; no lane has one",
        "sourced by hand, or through scripts/with-sdk-env.sh, on a machine with the SDP",
    ),
    (
        "scripts/refresh-image-locks.sh",
        "writes the lockfile of every image under deploy/, which a lane must not write; tokio_exit_ratchet.py --check reads the images' lockfiles with --locked and its refusal names this script",
        "run by hand by a commit that changes a dependency of a crate an image builds",
    ),
    (
        "scripts/regen-calibration.sh",
        "regenerates the calibration module from the capture corpus; a crate test of the lanes checks that the committed module is current",
        "run by hand after a capture is added to captures/corpus/",
    ),
    (
        "scripts/formal/unit-memory.sh",
        "measures what each unit of Layer FM holds, running every unit of the lane twice or more; unit_memory.py, which it runs, has its selftest in a lane",
        "run by hand as the formal-unit-memory command (bx.toml) when a model's change leaves units unmeasured",
    ),
    (
        "scripts/round-runner.sh",
        "drives one debt round per agent session on the operator's machine",
        "run by hand by the operator",
    ),
    (
        "scripts/size-explain.sh",
        "explains the bytes of size cases down to the source lines a pattern names, an instrument whose judgement is size_ledger_gate.py's, a Layer C0 leg",
        "run by hand through bx when a size case's bytes are read by line",
    ),
    (
        "scripts/sweep-target.sh",
        "reaps the build artefacts no gate touches from a checkout's target directory",
        "run by hand, and by scripts/round-runner.sh between rounds",
    ),
    (
        "scripts/toolchain/cc/install.sh",
        "builds the pinned host C compiler from its sources into a bx tool entry; a lane takes the entry bx made and builds no compiler, and the manifest two installs are compared by, cc_manifest.py, has its selftest in Layer C0",
        "run by bx as the cc tool's install (bx.toml), on each machine it places the tool on",
    ),
    (
        "scripts/toolchain/cc/repro.sh",
        "installs the pinned host C compiler under a directory of its own and writes that install's manifest, to compare two machines' builds; minutes of a compiler build a machine, and its reader cc_manifest.py has its selftest in Layer C0",
        "run through bx as the cc-repro command (bx.toml) on two machines when the compiler's bytes are compared",
    ),
    (
        "scripts/preflight-shapes.sh",
        "runs the build shapes of the lanes as units of bx --checks preflight, which no lane may call; its reader preflight_shapes.py is selftested in Layer C0",
        "run by hand by an author before scripts/verify-once.sh, or by it with --preflight",
    ),
    (
        "scripts/verify-once.sh",
        "runs the lanes a change moved as units of bx --checks ci, which no lane may call; its planner and receipt store gate_ledger.py is selftested in Layer C0",
        "run by hand by an author, and on main after a landing as the post-merge run",
    ),
    (
        "scripts/with-sdk-env.sh",
        "runs one command inside a Yocto or QNX SDK the caller provides; no lane has one",
        "run by hand, or by a build machine's job, where the SDK is",
    ),
    (
        "scripts/yocto-toolchain-env.sh",
        "sourced at a Yocto SDK the caller provides; no lane has one",
        "sourced by hand, or through scripts/with-sdk-env.sh, on a machine with the SDK",
    ),
];

/// A shell text asking bx for an action or a command by its name: the flag, then the name.
static BX_CALL: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"(?<![\w-])(--action|--product|--command|--checks)(?:=|\s+)["']?([A-Za-z0-9_.-]+)"#,
        pyre::NONE,
    )
});

/// What `bx.toml` runs by name: each action's and each command's `run` line, each set of checks'
/// `plan`, the actions the landing derives on a candidate (`[land] derive`) and the sets it judges
/// after it (`[land] after`).
#[derive(Default)]
struct BxRuns {
    actions: BTreeMap<String, String>,
    commands: BTreeMap<String, String>,
    plans: BTreeMap<String, String>,
    derive: Vec<String>,
    after: Vec<String>,
}

impl BxRuns {
    /// The runs of `text`; none when it is no TOML, so nothing is reached through it.
    fn read(text: &str) -> Self {
        let Ok(table) = text.parse::<toml::Table>() else {
            return Self::default();
        };
        let runs = |key: &str| -> BTreeMap<String, String> {
            table
                .get(key)
                .and_then(toml::Value::as_table)
                .map(|entries| {
                    entries
                        .iter()
                        .filter_map(|(name, entry)| {
                            let run = entry.get("run").and_then(toml::Value::as_str)?;
                            Some((name.clone(), run.to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let words = |value: Option<&toml::Value>| -> Vec<String> {
            value
                .and_then(toml::Value::as_array)
                .map(|words| {
                    words
                        .iter()
                        .filter_map(toml::Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default()
        };
        let land = |key: &str| words(table.get("land").and_then(|land| land.get(key)));
        let plans = table
            .get("checks")
            .and_then(toml::Value::as_table)
            .map(|sets| {
                sets.iter()
                    .map(|(name, set)| (name.clone(), words(set.get("plan")).join(" ")))
                    .collect()
            })
            .unwrap_or_default();
        Self {
            actions: runs("actions"),
            commands: runs("commands"),
            plans,
            derive: land("derive"),
            after: land("after"),
        }
    }

    /// The table `flag` asks of, and the line of `name` in it.
    fn run_of(&self, flag: &str, name: &str) -> Option<(&'static str, &str)> {
        let (table, lines) = match flag {
            "--command" => ("commands", &self.commands),
            "--checks" => ("checks", &self.plans),
            _ => ("actions", &self.actions),
        };
        lines.get(name).map(|line| (table, line.as_str()))
    }
}

/// A script's class and where it was reached.
type Classes = BTreeMap<String, (&'static str, String)>;

/// A declared row by its script: the reason and the owner action.
type Declared<'a> = BTreeMap<&'a str, (&'a str, &'a str)>;

fn declared_of<'a>(rows: &[(&'a str, &'a str, &'a str)]) -> Declared<'a> {
    rows.iter()
        .map(|(rel, reason, action)| (*rel, (*reason, *action)))
        .collect()
}

/// A python or shell script by name, or an executable script by its shebang.
fn is_script(rel: &str, text: &str) -> bool {
    rel.ends_with(".py") || rel.ends_with(".sh") || text.starts_with("#!")
}

/// Vendored by its path, or generated by its header.
fn left_out(rel: &str, text: &str) -> bool {
    if rel.split('/').any(|part| VENDORED_SEGMENTS.contains(&part)) {
        return true;
    }
    text.split('\n')
        .take(HEAD_LINES)
        .any(|line| GENERATED_HEADER.match_(line).is_some())
}

/// The scripts under scripts/ that are graded, sorted.
fn population(files: &BTreeMap<String, String>) -> Vec<String> {
    files
        .iter()
        .filter(|(rel, text)| {
            rel.starts_with(SCRIPTS) && is_script(rel, text) && !left_out(rel, text)
        })
        .map(|(rel, _)| rel.clone())
        .collect()
}

/// run-ci.sh, the workflows and the composite actions, of the paths given.
fn lane_roots<'a>(paths: impl IntoIterator<Item = &'a String>) -> Vec<String> {
    let mut sorted: Vec<&String> = paths.into_iter().collect();
    sorted.sort();
    let mut out: Vec<String> = Vec::new();
    if sorted.iter().any(|rel| *rel == RUN_CI) {
        out.push(RUN_CI.to_string());
    }
    for rel in sorted {
        let workflow = rel.starts_with(WORKFLOWS)
            && YAML_SUFFIX.iter().any(|s| rel.ends_with(s))
            && !rel[WORKFLOWS.len()..].contains('/');
        if workflow || (rel.starts_with(ACTIONS) && ACTION_NAMES.contains(&py::basename(rel))) {
            out.push(rel.clone());
        }
    }
    out
}

/// What a character of a shell text is inside.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Inside {
    Code,
    Sub,
    Backquote,
    Single,
    Double,
}

static HEREDOC: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"<<(-?)\s*(['\"]?)([A-Za-z_][A-Za-z0-9_]*)\2"#, pyre::NONE));

/// For each byte of a shell text: whether its character is code.
///
/// Not code: a single- or double-quoted string, a comment, a heredoc body. Code again: a command
/// substitution or a backquote inside a double-quoted string.
fn shell_mask(text: &str) -> Vec<bool> {
    let t: Vec<char> = text.chars().collect();
    let at: Vec<usize> = text.char_indices().map(|(b, _)| b).collect();
    let n = t.len();
    let mut mask = vec![false; n];
    let mut stack = vec![Inside::Code];
    let mut pending: Vec<(bool, String)> = Vec::new();
    let next_is = |i: usize, c: char| t.get(i) == Some(&c);
    let line_end = |from: usize| (from..n).find(|k| t[*k] == '\n').unwrap_or(n);
    let mut i = 0;
    while i < n {
        let c = t[i];
        let top = stack.last().copied().unwrap_or(Inside::Code);
        let code = matches!(top, Inside::Code | Inside::Sub | Inside::Backquote);
        if c == '\n' {
            mask[i] = code;
            i += 1;
            if !pending.is_empty() && code {
                for (strip_tabs, delimiter) in &pending {
                    while i < n {
                        let end = line_end(i);
                        let line: String = t[i..end].iter().collect();
                        i = end + 1;
                        let line = if *strip_tabs {
                            line.trim_start_matches('\t')
                        } else {
                            line.as_str()
                        };
                        if py::strip(line) == delimiter {
                            break;
                        }
                    }
                }
                pending.clear();
            }
            continue;
        }
        mask[i] = code;
        if top == Inside::Single {
            if c == '\'' {
                stack.pop();
            }
            i += 1;
            continue;
        }
        if top == Inside::Double {
            if c == '\\' {
                i += 2;
            } else if c == '"' {
                stack.pop();
                i += 1;
            } else if c == '$' && next_is(i + 1, '(') {
                stack.push(Inside::Sub);
                i += 2;
            } else if c == '`' {
                stack.push(Inside::Backquote);
                i += 1;
            } else {
                i += 1;
            }
            continue;
        }
        if c == '\\' {
            i += 2;
        } else if c == '\'' {
            stack.push(Inside::Single);
            i += 1;
        } else if c == '"' {
            stack.push(Inside::Double);
            i += 1;
        } else if c == '`' {
            if top == Inside::Backquote {
                stack.pop();
            } else {
                stack.push(Inside::Backquote);
            }
            i += 1;
        } else if c == '#' && (i == 0 || py::is_space(t[i - 1])) {
            let end = line_end(i);
            mask[i..end].fill(false);
            i = end;
        } else if c == '$' && next_is(i + 1, '(') {
            stack.push(Inside::Sub);
            i += 2;
        } else if c == '(' && top == Inside::Sub {
            stack.push(Inside::Sub);
            i += 1;
        } else if c == ')' && top == Inside::Sub {
            stack.pop();
            i += 1;
        } else if c == '<' && next_is(i + 1, '<') && !next_is(i + 2, '<') {
            match HEREDOC.match_(&text[at[i]..]) {
                Some(heredoc) => {
                    pending.push((heredoc.g(1) == "-", heredoc.g(3).to_string()));
                    i += heredoc.whole().chars().count();
                }
                None => i += 1,
            }
        } else {
            i += 1;
        }
    }
    let mut bytes = Vec::with_capacity(text.len());
    for (k, ch) in t.iter().enumerate() {
        bytes.extend(std::iter::repeat_n(mask[k], ch.len_utf8()));
    }
    bytes
}

static RUN_KEY: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(\s*(?:-\s+)?)run:(\s*)(.*)$", pyre::NONE));
static BLOCK_SCALAR: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^[|>][-+0-9]*\s*(?:#.*)?$", pyre::NONE));

/// The run steps of a workflow or action as shell text, every other line blank.
///
/// Line numbers are kept. An inline step keeps its column, with the key blanked, so its command
/// stands at a line start; a block step keeps its lines.
fn workflow_shell(text: &str) -> String {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = vec![String::new(); lines.len()];
    let mut i = 0;
    while i < lines.len() {
        let Some(key) = RUN_KEY.match_(lines[i]) else {
            i += 1;
            continue;
        };
        let column = key.g(1).chars().count();
        let value = key.g(3);
        if BLOCK_SCALAR.match_(value).is_some() {
            let mut j = i + 1;
            while j < lines.len() {
                let line = lines[j];
                if !py::strip(line).is_empty() {
                    if line.chars().count() - py::lstrip(line).chars().count() <= column {
                        break;
                    }
                    out[j] = line.to_string();
                }
                j += 1;
            }
            i = j;
            continue;
        }
        out[i] = format!(
            "{}{value}",
            " ".repeat(column + 4 + key.g(2).chars().count())
        );
        i += 1;
    }
    out.join("\n")
}

/// The script invocation a line may hold: an interpreter, a command position or an assignment,
/// then the script's path. Group 1 is the command at a line start, group 2 the path.
static INVOCATION: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"(?:",
            r"(?<![\w.-])(?:python3?(?:\.\d+)?|bash|sh|source|exec)(?:\s+-[A-Za-z]+)*\s+",
            r"|",
            r"(?:(?P<bol>^\s*)|[;&|]\s*|\$\(\s*|!\s+|\b(?:then|do|else|if)\s+|=\(\s*)",
            r"(?:[A-Za-z_][A-Za-z0-9_]*=\S*\s+)*(?:\.\s+)?",
            // `timeout <duration>` runs the command after it, as the lanes start QEMU.
            r#"(?:timeout\s+(?:-[-\w=]+\s+)*\"?\$?\{?[\w.]+\}?\"?\s+)?"#,
            r#"(?:\"?\$\{?[A-Za-z_][A-Za-z0-9_]*\}?\"?\s+)?"#,
            r"|",
            r"\b[A-Za-z_][A-Za-z0-9_]*=",
            r")",
            r#"[\"']?(?P<path>"#,
            r#"(?:\"?\$\(\s*dirname\s+\"?\$\{?[A-Za-z0-9_\[\]#@]+\}?\"?\s*\)\"?)?"#,
            r#"(?:[^\s\"'()<>|;&`]*/)?[A-Za-z0-9_.-]+\.(?:py|sh))\b"#,
        ),
        pyre::NONE,
    )
});
static SELFTEST_FLAG: LazyLock<Re> = LazyLock::new(|| Re::new(r"(?:^|\s)--selftest\b", pyre::NONE));
static COMMAND_END: LazyLock<Re> = LazyLock::new(|| Re::new(r"[;|&)]", pyre::NONE));

#[derive(Clone, Debug, PartialEq, Eq)]
struct Invocation {
    target: String,
    line: usize,
    selftest: bool,
}

/// The script a path token names, by its literal tail, or None.
fn resolve(token: &str, src: &str, known: &BTreeSet<String>) -> Option<String> {
    let token = match token.rfind(')') {
        Some(at) => &token[at + 1..],
        None => token,
    };
    let mut tail: Vec<&str> = Vec::new();
    for segment in token.split('/').rev() {
        if matches!(segment, "" | "." | "..")
            || segment.contains('$')
            || segment.contains('"')
            || segment.contains('\'')
        {
            break;
        }
        tail.insert(0, segment);
    }
    if tail.is_empty() {
        return None;
    }
    let suffix = tail.join("/");
    let ending = format!("/{suffix}");
    let candidates: Vec<&String> = known
        .iter()
        .filter(|p| **p == suffix || p.ends_with(&ending))
        .collect();
    if candidates.len() == 1 {
        return Some(candidates[0].clone());
    }
    let local = py::join(&py::dirname(src), &suffix);
    candidates.into_iter().any(|c| *c == local).then_some(local)
}

/// The scripts a shell text, or a workflow's run steps, invoke.
fn invocations(text: &str, src: &str, known: &BTreeSet<String>) -> Vec<Invocation> {
    let shell;
    let text = if YAML_SUFFIX.iter().any(|s| src.ends_with(s)) {
        shell = workflow_shell(text);
        shell.as_str()
    } else {
        text
    };
    let mask = shell_mask(text);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    let mut offset = 0;
    let mut continued = false;
    for (number, line) in lines.iter().enumerate() {
        for m in INVOCATION.finditer(line) {
            if !mask[offset + m.start()] {
                continue;
            }
            if m.get(1).is_some() && continued {
                continue;
            }
            let Some(target) = resolve(m.g(2), src, known) else {
                continue;
            };
            if target == src {
                continue;
            }
            let mut rest = line[m.end()..].to_string();
            let mut k = number;
            while rest.ends_with('\\') && k + 1 < lines.len() {
                k += 1;
                rest = format!("{} {}", &rest[..rest.len() - 1], lines[k]);
            }
            let command = match COMMAND_END.search(&rest) {
                Some(end) => &rest[..end.start()],
                None => rest.as_str(),
            };
            out.push(Invocation {
                target,
                line: number + 1,
                selftest: SELFTEST_FLAG.search(command).is_some(),
            });
        }
        continued = line.ends_with('\\') && mask[offset + line.len() - 1];
        offset += line.len() + 1;
    }
    out
}

/// The actions and commands a shell text, or a workflow's run steps, ask bx for by name, as
/// (flag, name, line): read only where the text is code, so a message that names one asks nothing.
fn bx_calls(text: &str, src: &str) -> Vec<(String, String, usize)> {
    let shell;
    let text = if YAML_SUFFIX.iter().any(|s| src.ends_with(s)) {
        shell = workflow_shell(text);
        shell.as_str()
    } else {
        text
    };
    let mask = shell_mask(text);
    let mut out = Vec::new();
    let mut offset = 0;
    for (number, line) in text.split('\n').enumerate() {
        for m in BX_CALL.finditer(line) {
            if mask[offset + m.start()] {
                out.push((m.g(1).to_string(), m.g(2).to_string(), number + 1));
            }
        }
        offset += line.len() + 1;
    }
    out
}

/// A string node's value, written there or bound to the name first.
fn word(tree: &Tree, bound: &HashMap<String, String>, id: Id) -> Option<String> {
    tree.const_str(id)
        .map(str::to_string)
        .or_else(|| tree.name_id(id).and_then(|name| bound.get(name).cloned()))
}

/// The actions and commands a python script asks bx for, as (flag, name): an argument vector, a
/// list or tuple handed to a call (there, or bound to a name the call is handed), holding a flag of
/// `BX_FLAGS` and the name beside it, each written there or bound to a name first. A string that
/// only says the words (a message) asks nothing, nor does a list a test compares an argument
/// vector with.
fn python_bx_calls(text: &str) -> Vec<(String, String)> {
    let Ok(tree) = parse(text) else {
        return Vec::new();
    };
    let mut bound: HashMap<String, String> = HashMap::new();
    for id in tree.walk(tree.root) {
        if let K::Assign { targets, value } = tree.kind(id) {
            if let Some(value) = tree.const_str(*value) {
                for target in targets {
                    if let Some(name) = tree.name_id(*target) {
                        bound.insert(name.to_string(), value.to_string());
                    }
                }
            }
        }
    }
    let is_vector = |id: Id| matches!(tree.kind(id), K::List { .. } | K::Tuple { .. });
    let mut handed: HashSet<String> = HashSet::new();
    let mut vectors: Vec<Id> = Vec::new();
    for id in tree.walk(tree.root) {
        if let K::Call { args, .. } = tree.kind(id) {
            for arg in args {
                if is_vector(*arg) {
                    vectors.push(*arg);
                } else if let Some(name) = tree.name_id(*arg) {
                    handed.insert(name.to_string());
                }
            }
        }
    }
    for id in tree.walk(tree.root) {
        if let K::Assign { targets, value } = tree.kind(id) {
            let named = targets
                .iter()
                .any(|t| tree.name_id(*t).is_some_and(|n| handed.contains(n)));
            if named && is_vector(*value) {
                vectors.push(*value);
            }
        }
    }
    let mut out = Vec::new();
    for id in vectors {
        let (K::List { elts, .. } | K::Tuple { elts, .. }) = tree.kind(id) else {
            continue;
        };
        let words: Vec<Option<String>> = elts.iter().map(|e| word(&tree, &bound, *e)).collect();
        for pair in words.windows(2) {
            if let [Some(flag), Some(name)] = pair {
                if BX_FLAGS.contains(&flag.as_str()) {
                    out.push((flag.clone(), name.clone()));
                }
            }
        }
    }
    out
}

/// The scripts a python script imports: its own directory first, then scripts/lib.
fn python_imports(text: &str, src: &str, known: &BTreeSet<String>) -> BTreeSet<String> {
    let Ok(tree) = parse(text) else {
        return BTreeSet::new();
    };
    let first = |name: &str| name.split('.').next().unwrap_or(name).to_string();
    let mut names: BTreeSet<String> = BTreeSet::new();
    for id in tree.walk(tree.root) {
        match tree.kind(id) {
            K::Import(aliases) => {
                for alias in aliases {
                    if let K::Alias { name, .. } = tree.kind(*alias) {
                        names.insert(first(name));
                    }
                }
            }
            K::ImportFrom {
                module: Some(module),
                level: 0,
                ..
            } if !module.is_empty() => {
                names.insert(first(module));
            }
            _ => {}
        }
    }
    let here = py::dirname(src);
    let mut out = BTreeSet::new();
    for name in names {
        for candidate in [
            py::join(&here, &format!("{name}.py")),
            format!("{LIB}{name}.py"),
        ] {
            if known.contains(&candidate) && candidate != src {
                out.insert(candidate);
                break;
            }
        }
    }
    out
}

/// The scripts a python script runs through subprocess, by a name only one script has.
fn python_calls(text: &str, src: &str, by_name: &BTreeMap<String, String>) -> BTreeSet<String> {
    let names: BTreeSet<String> = by_name.keys().cloned().collect();
    module_invocations(text, &names)
        .iter()
        .filter_map(|name| by_name.get(name))
        .filter(|rel| *rel != src)
        .cloned()
        .collect()
}

fn unique_names<'a>(scripts: impl IntoIterator<Item = &'a String>) -> BTreeMap<String, String> {
    let mut seen: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for rel in scripts {
        seen.entry(py::basename(rel).to_string())
            .or_default()
            .push(rel);
    }
    seen.into_iter()
        .filter(|(_, rels)| rels.len() == 1)
        .map(|(name, rels)| (name, rels[0].clone()))
        .collect()
}

/// A map that keeps its keys in the order they were first set, as a Python dict does.
#[derive(Default)]
struct Ordered {
    keys: Vec<String>,
    values: HashMap<String, String>,
}

impl Ordered {
    fn contains(&self, key: &str) -> bool {
        self.values.contains_key(key)
    }

    /// `setdefault`: whether the key was new.
    fn set_new(&mut self, key: &str, value: String) -> bool {
        if self.contains(key) {
            return false;
        }
        self.keys.push(key.to_string());
        self.values.insert(key.to_string(), value);
        true
    }

    fn get(&self, key: &str) -> Option<&String> {
        self.values.get(key)
    }
}

/// The lanes' reach as it is followed.
#[derive(Default)]
struct Reach {
    run: Ordered,
    selftested: Ordered,
    run_queue: VecDeque<String>,
    selftest_queue: VecDeque<String>,
}

impl Reach {
    fn follow(
        &mut self,
        files: &BTreeMap<String, String>,
        src: &str,
        known: &BTreeSet<String>,
        selftest_only: bool,
    ) {
        let text = files.get(src).map_or("", String::as_str);
        for inv in invocations(text, src, known) {
            if selftest_only && !inv.selftest {
                continue;
            }
            let place = format!("{src}:{}", inv.line);
            if inv.selftest {
                if self.selftested.set_new(&inv.target, place) {
                    self.selftest_queue.push_back(inv.target);
                }
            } else if self.run.set_new(&inv.target, place) {
                self.run_queue.push_back(inv.target);
            }
        }
    }
}

impl Reach {
    /// Follow the run line of what `bx.toml` runs as `name`, asked for with `flag` by `via`.
    fn follow_bx(
        &mut self,
        bx: &BxRuns,
        flag: &str,
        name: &str,
        via: &str,
        known: &BTreeSet<String>,
    ) {
        let Some((table, run)) = bx.run_of(flag, name) else {
            return;
        };
        for inv in invocations(run, BX_TOML, known) {
            let line = if table == "checks" { "plan" } else { "run" };
            let place = format!("{BX_TOML} [{table}.{name}] {line}, asked for by {via}");
            if inv.selftest {
                if self.selftested.set_new(&inv.target, place) {
                    self.selftest_queue.push_back(inv.target);
                }
            } else if self.run.set_new(&inv.target, place) {
                self.run_queue.push_back(inv.target);
            }
        }
    }
}

/// script -> (class, where it was reached). Pure over the texts it is handed.
fn classify(files: &BTreeMap<String, String>, scripts: &[String], roots: &[String]) -> Classes {
    let known: BTreeSet<String> = scripts.iter().cloned().collect();
    // A bare program name in a subprocess call is a PATH lookup, not a script path: only a name
    // with a script's suffix is read, as the shell reader reads only those.
    let by_name = unique_names(
        scripts
            .iter()
            .filter(|rel| rel.ends_with(".py") || rel.ends_with(".sh")),
    );
    let text = |src: &str| files.get(src).map_or("", String::as_str);
    let bx = BxRuns::read(text(BX_TOML));
    let mut reach = Reach::default();
    for root in roots {
        if known.contains(root) {
            reach.run.set_new(root, "a lane root".to_string());
            reach.run_queue.push_back(root.clone());
        } else {
            reach.follow(files, root, &known, false);
            for (flag, name, line) in bx_calls(text(root), root) {
                reach.follow_bx(&bx, &flag, &name, &format!("{root}:{line}"), &known);
            }
        }
    }
    for name in &bx.derive {
        reach.follow_bx(&bx, "--action", name, "the landing ([land] derive)", &known);
    }
    for name in &bx.after {
        reach.follow_bx(&bx, "--checks", name, "the landing ([land] after)", &known);
    }
    let mut run_done: HashSet<String> = HashSet::new();
    let mut selftest_done: HashSet<String> = HashSet::new();
    while !reach.run_queue.is_empty() || !reach.selftest_queue.is_empty() {
        while let Some(src) = reach.run_queue.pop_front() {
            if !run_done.insert(src.clone()) {
                continue;
            }
            if src.ends_with(".py") {
                for target in python_calls(text(&src), &src, &by_name) {
                    if reach
                        .run
                        .set_new(&target, format!("{src} (a subprocess call)"))
                    {
                        reach.run_queue.push_back(target);
                    }
                }
                for (flag, name) in python_bx_calls(text(&src)) {
                    let via = format!("{src} (an argument vector)");
                    reach.follow_bx(&bx, &flag, &name, &via, &known);
                }
            } else {
                reach.follow(files, &src, &known, false);
                for (flag, name, line) in bx_calls(text(&src), &src) {
                    reach.follow_bx(&bx, &flag, &name, &format!("{src}:{line}"), &known);
                }
            }
        }
        while let Some(src) = reach.selftest_queue.pop_front() {
            if !selftest_done.insert(src.clone()) {
                continue;
            }
            if !src.ends_with(".py") {
                reach.follow(files, &src, &known, true);
            }
        }
    }
    let mut imported = Ordered::default();
    let mut frontier: VecDeque<String> = reach
        .run
        .keys
        .iter()
        .chain(&reach.selftested.keys)
        .filter(|rel| rel.ends_with(".py"))
        .cloned()
        .collect();
    let mut seen: HashSet<String> = frontier.iter().cloned().collect();
    while let Some(src) = frontier.pop_front() {
        for target in python_imports(text(&src), &src, &known) {
            imported.set_new(&target, src.clone());
            if seen.insert(target.clone()) {
                frontier.push_back(target);
            }
        }
    }
    let mut out = Classes::new();
    for rel in scripts {
        let class = if let Some(place) = reach.run.get(rel) {
            (RUN, place.clone())
        } else if let Some(place) = reach.selftested.get(rel) {
            (SELFTESTED, place.clone())
        } else if let Some(by) = imported.get(rel) {
            (IMPORTED, format!("imported by {by}"))
        } else {
            (UNCLASSIFIED, String::new())
        };
        out.insert(rel.clone(), class);
    }
    out
}

/// The classes with a DECLARED row's script, when no lane reaches it, named DECLARED.
fn with_declared(classes: &Classes, declared: &Declared) -> Classes {
    let mut out = classes.clone();
    for (rel, (class, _)) in classes {
        if *class == UNCLASSIFIED {
            if let Some((_, action)) = declared.get(rel.as_str()) {
                out.insert(rel.clone(), (DECLARED_CLASS, action.to_string()));
            }
        }
    }
    out
}

/// What fails --check. Pure over the classes, the table and the roots.
fn findings(classes: &Classes, declared: &Declared, roots: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    if classes.is_empty() {
        out.push(
            "the population is empty: no script under scripts/ was read, so every statement \
             below would hold of nothing."
                .to_string(),
        );
        return out;
    }
    let reached = classes
        .values()
        .any(|(class, via)| *class == RUN && via != "a lane root");
    if !roots.iter().any(|root| root == RUN_CI) || !reached {
        out.push(
            "no lane invocation was read: scripts/run-ci.sh is missing or the reader matched none \
             of its lines, so the classes below grade nothing."
                .to_string(),
        );
    }
    for (rel, (class, _)) in classes {
        if *class == UNCLASSIFIED && !declared.contains_key(rel.as_str()) {
            out.push(format!(
                "{rel} is exercised by no lane: it is not RUN (no non-comment line of \
                 scripts/run-ci.sh, of a workflow or action run step, or of a RUN script \
                 invokes it), not SELFTESTED (no lane runs its --selftest), not IMPORTED (no \
                 RUN or SELFTESTED python script imports it), not run by the run line of a \
                 bx.toml action, command or set of checks a lane asks for or the landing names, and not \
                 DECLARED. Enter one: run \
                 it from a lane, add a Layer C0 leg that runs its --selftest, import it from a \
                 script a lane exercises, or add a DECLARED row in \
                 tools/wz-verify/wz-verify/src/gates/script_exercise_census.rs with the reason no \
                 lane runs it and the \
                 owner action that does."
            ));
        }
    }
    for (rel, (reason, action)) in declared {
        if py::strip(reason).is_empty() {
            out.push(format!(
                "the DECLARED row of {rel} has no reason; a row is a reason, or it goes."
            ));
        }
        if py::strip(action).is_empty() {
            out.push(format!(
                "the DECLARED row of {rel} names no owner action that exercises it."
            ));
        }
        match classes.get(*rel) {
            None => out.push(format!(
                "the DECLARED row of {rel} names no script of the population (moved, removed or \
                 left out by rule): drop the row."
            )),
            Some((class, via)) if *class != UNCLASSIFIED => out.push(format!(
                "the DECLARED row of {rel} is stale: the script is {class} ({via}). Drop the row."
            )),
            Some(_) => {}
        }
    }
    out
}

fn counts(classes: &Classes) -> BTreeMap<&'static str, usize> {
    let mut out: BTreeMap<&'static str, usize> = CLASS_ORDER.iter().map(|c| (*c, 0)).collect();
    for (class, _) in classes.values() {
        *out.entry(class).or_default() += 1;
    }
    out
}

fn summary(classes: &Classes) -> String {
    let n = counts(classes);
    let parts: Vec<String> = CLASS_ORDER
        .iter()
        .map(|class| format!("{} {class}", n[class]))
        .collect();
    format!(
        "script-exercise-census: {} script(s): {}",
        classes.len(),
        parts.join(", ")
    )
}

/// The texts this census reads (scripts/, the workflows, the actions and bx.toml) and the tracked
/// paths.
fn read_tree(corpus: &Corpus) -> (usize, BTreeMap<String, String>) {
    let paths: Vec<&String> = corpus.entries().keys().collect();
    let wanted: BTreeSet<String> = lane_roots(paths.iter().copied()).into_iter().collect();
    let mut out = BTreeMap::new();
    for rel in &paths {
        if !(rel.starts_with(SCRIPTS) || wanted.contains(*rel) || *rel == BX_TOML) {
            continue;
        }
        if let Ok(Some(bytes)) = corpus.read(rel) {
            out.insert(
                (*rel).clone(),
                py::universal_newlines(&py::decode_replace(bytes)),
            );
        }
    }
    (paths.len(), out)
}

fn judge(files: &BTreeMap<String, String>, declared: &Declared) -> (Classes, Vec<String>) {
    let scripts = population(files);
    let roots = lane_roots(files.keys());
    let classes = classify(files, &scripts, &roots);
    (
        with_declared(&classes, declared),
        findings(&classes, declared, &roots),
    )
}

/// The census over the tree, and with `report` each script's class and source.
fn check(corpus: &Corpus, report: bool) -> Report {
    let (tracked, files) = read_tree(corpus);
    if tracked == 0 {
        return Report::refused("script-exercise-census: FAIL -- git ls-files named no file");
    }
    let (classes, problems) = judge(&files, &declared_of(DECLARED));
    let mut out = Report::default();
    out.out(summary(&classes));
    if report {
        for (rel, (class, via)) in &classes {
            let tail = if via.is_empty() {
                String::new()
            } else {
                format!("  <- {via}")
            };
            out.out(format!("  {class:<12} {rel}{tail}"));
        }
    }
    if !problems.is_empty() {
        out.err("script-exercise-census: FAIL");
        for problem in &problems {
            out.err(format!("  - {problem}"));
        }
        out.code = 1;
        return out;
    }
    out.out("script-exercise-census: OK");
    out
}

const FIXTURE_RUN_CI: &str = "#!/usr/bin/env bash\n# python3 scripts/lib/commented.py\nlayer_c0() {\n    _runci_legs_open C0 || return 1\n    _runci_leg a -- python3 scripts/lib/a.py\n    _runci_leg b.selftest -- python3 scripts/lib/b.py --selftest\n    _runci_leg both.selftest -- python3 scripts/lib/both.py --selftest\n    _runci_leg both --after both.selftest -- python3 scripts/lib/both.py --check\n    _runci_leg h.selftest -- bash scripts/h.sh --selftest\n    bash scripts/c.sh\n    local script=\"scripts/lib/d.sh\"\n    out=\"$(python3 -I scripts/lib/subst.py --list)\"\n    echo \"  provision it with: bash scripts/lib/echoed.sh\" >&2\n    echo \"a message that runs over\" \\\n        \"two lines: bash scripts/lib/continued.sh\" >&2\n    echo \"a message over two lines\n  scripts/lib/multiline.sh is named in it\"\n    git diff --quiet -- \\\n        'scripts/lib/argument.sh' 2>/dev/null\n    cat >\"$x\" <<'EOF'\npython3 scripts/lib/heredoc.py\nEOF\n    awk '\n        python3 scripts/lib/awk.py\n    ' \"$f\"\n    bash dup.sh\n    timeout 40 scripts/lib/timed.sh -x\n    if timeout \"$t\" scripts/lib/iffed.sh; then :; fi\n    cp x.sh scripts/lib/copied.sh\n    bx --action fx-asked\n    bx --checks fx-asked\n    echo \"then: bx --command fx-unasked\" >&2\n    _runci_legs_close\n}\n";

/// The selftest's tree.
const FIXTURE: &[(&str, &str)] = &[
    (RUN_CI, FIXTURE_RUN_CI),
    ("scripts/c.sh", "#!/usr/bin/env bash\nsource \"$(dirname \"${BASH_SOURCE[0]}\")/lib/e.sh\"\nHERE=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nbash \"$HERE/one/caller.sh\"\n"),
    ("scripts/one/caller.sh", "HERE=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\nbash \"$HERE/dup.sh\"\n"),
    ("scripts/one/dup.sh", "true\n"),
    ("scripts/two/dup.sh", "true\n"),
    ("scripts/h.sh", "#!/usr/bin/env bash\nhere=\"scripts/sub\"\npy=\"$(command -v python3)\"\nif [ \"${1:-}\" = \"--selftest\" ]; then\n    \"$py\" \"$here/i.py\" --selftest\n    exit $?\nfi\n\"$py\" \"$here/j.py\" prepare\n"),
    ("scripts/sub/i.py", "pass\n"),
    ("scripts/sub/j.py", "pass\n"),
    ("scripts/lib/a.py", "import subprocess\nimport k\nfrom pathlib import Path\nROOT = Path(__file__).resolve().parents[2]\nTOOL = ROOT / \"scripts\" / \"lib\" / \"called.sh\"\nNAMED = \"scripts/lib/named.sh\"\nsubprocess.run([\"bash\", str(TOOL)], check=False)\nsubprocess.run([\"tool\", \"--version\"], check=False)\nPRODUCT = \"fx-product\"\nsubprocess.run([\"bx\", \"--product\", PRODUCT], check=False)\nprint(\"bx --command fx-unasked\")\nassert [\"--command\", \"fx-unasked\"] != []\n"),
    ("scripts/lib/k.py", "from l import x\n"),
    ("scripts/lib/l.py", "x = 1\n"),
    ("scripts/lib/b.py", "import m\n"),
    ("scripts/lib/m.py", "pass\n"),
    ("scripts/lib/orphan.py", "import n\n"),
    ("scripts/lib/n.py", "pass\n"),
    ("scripts/lib/both.py", "pass\n"),
    ("scripts/lib/called.sh", "true\n"),
    ("scripts/lib/named.sh", "true\n"),
    ("scripts/lib/d.sh", "true\n"),
    ("scripts/lib/e.sh", "true\n"),
    ("scripts/lib/subst.py", "pass\n"),
    ("scripts/inline.sh", "true\n"),
    ("scripts/lib/timed.sh", "true\n"),
    ("scripts/lib/iffed.sh", "true\n"),
    ("scripts/lib/block.py", "pass\n"),
    ("scripts/action.sh", "true\n"),
    ("scripts/lib/commented.py", "pass\n"),
    ("scripts/lib/echoed.sh", "true\n"),
    ("scripts/lib/continued.sh", "true\n"),
    ("scripts/lib/multiline.sh", "true\n"),
    ("scripts/lib/argument.sh", "true\n"),
    ("scripts/lib/heredoc.py", "pass\n"),
    ("scripts/lib/awk.py", "pass\n"),
    ("scripts/lib/pathsonly.py", "pass\n"),
    ("scripts/lib/sparse.py", "pass\n"),
    ("scripts/lib/hashed.sh", "true\n"),
    ("scripts/lib/copied.sh", "true\n"),
    ("scripts/lib/bin/tool", "#!/bin/sh\ntrue\n"),
    ("scripts/lib/data.txt", "not a script\n"),
    ("scripts/vendor/v.sh", "true\n"),
    ("scripts/lib/gen.py", "# GENERATED by scripts/lib/a.py -- never edited by hand\nX = 1\n"),
    ("crates/outside.sh", "true\n"),
    ("scripts/derived.sh", "true\n"),
    ("scripts/produced.sh", "true\n"),
    ("scripts/asked.sh", "true\n"),
    ("scripts/unasked.sh", "true\n"),
    (
        "scripts/lib/turn.py",
        "import subprocess\n\n\ndef argv():\n    return [\"bash\", \"scripts/turned.sh\"]\n\n\nsubprocess.Popen(argv())\n",
    ),
    ("scripts/turned.sh", "true\n"),
    ("scripts/lib/planned.py", "pass\n"),
    ("scripts/lib/unplanned.py", "pass\n"),
    (
        BX_TOML,
        "[actions.fx-derived]\nrun = \"bash scripts/derived.sh\"\n\n[actions.fx-product]\nrun = \"bash scripts/produced.sh out\"\n\n[actions.fx-asked]\nrun = \"bash scripts/asked.sh\"\n\n[commands.fx-unasked]\nrun = \"bash scripts/unasked.sh\"\n\n[checks.fx-after]\nplan = [\"python3\", \"scripts/lib/turn.py\", \"--plan\"]\n\n[checks.fx-asked]\nplan = [\"python3\", \"scripts/lib/planned.py\"]\n\n[checks.fx-unasked]\nplan = [\"python3\", \"scripts/lib/unplanned.py\"]\n\n[land]\nderive = [\"fx-derived\"]\nafter = [\"fx-after\"]\n",
    ),
    (".github/workflows/w.yml", "on:\n  push:\n    paths:\n      - \"scripts/lib/pathsonly.py\"\njobs:\n  x:\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          sparse-checkout: |\n            scripts/lib/sparse.py\n      - run: bash scripts/inline.sh\n      - name: block\n        run: |\n          python3 scripts/lib/block.py --check\n        env:\n          KEY: ${{ hashFiles('scripts/lib/hashed.sh') }}\n"),
    (".github/actions/x/action.yml", "runs:\n  using: composite\n  steps:\n    - shell: bash\n      run: bash scripts/action.sh\n"),
];

/// Each class and the fixture's scripts in it.
const EXPECT: &[(&str, &[&str])] = &[
    (
        RUN,
        &[
            RUN_CI,
            "scripts/lib/a.py",
            "scripts/lib/both.py",
            "scripts/c.sh",
            "scripts/lib/e.sh",
            "scripts/one/caller.sh",
            "scripts/one/dup.sh",
            "scripts/lib/d.sh",
            "scripts/lib/subst.py",
            "scripts/lib/called.sh",
            "scripts/inline.sh",
            "scripts/lib/timed.sh",
            "scripts/lib/iffed.sh",
            "scripts/lib/block.py",
            "scripts/action.sh",
            "scripts/derived.sh",
            "scripts/produced.sh",
            "scripts/asked.sh",
            "scripts/lib/turn.py",
            "scripts/turned.sh",
            "scripts/lib/planned.py",
        ],
    ),
    (
        SELFTESTED,
        &["scripts/lib/b.py", "scripts/h.sh", "scripts/sub/i.py"],
    ),
    (
        IMPORTED,
        &["scripts/lib/k.py", "scripts/lib/l.py", "scripts/lib/m.py"],
    ),
    (
        DECLARED_CLASS,
        &[
            "scripts/lib/commented.py",
            "scripts/lib/echoed.sh",
            "scripts/lib/continued.sh",
        ],
    ),
    (
        UNCLASSIFIED,
        &[
            "scripts/lib/multiline.sh",
            "scripts/lib/argument.sh",
            "scripts/lib/heredoc.py",
            "scripts/lib/awk.py",
            "scripts/lib/pathsonly.py",
            "scripts/lib/sparse.py",
            "scripts/lib/hashed.sh",
            "scripts/lib/copied.sh",
            "scripts/lib/named.sh",
            "scripts/sub/j.py",
            "scripts/two/dup.sh",
            "scripts/lib/orphan.py",
            "scripts/lib/n.py",
            "scripts/lib/bin/tool",
            "scripts/unasked.sh",
            "scripts/lib/unplanned.py",
        ],
    ),
];

const FIXTURE_DECLARED: &[(&str, &str, &str)] = &[
    ("scripts/lib/commented.py", "a reason", "an action"),
    ("scripts/lib/echoed.sh", "", "an action"),
    ("scripts/lib/continued.sh", "a reason", "  "),
    ("scripts/lib/gone.sh", "a reason", "an action"),
    ("scripts/lib/a.py", "a reason", "an action"),
    ("scripts/lib/gen.py", "a reason", "an action"),
];

fn fixture_files() -> BTreeMap<String, String> {
    FIXTURE
        .iter()
        .map(|(rel, text)| (rel.to_string(), text.to_string()))
        .collect()
}

fn expected(class: &str) -> &'static [&'static str] {
    EXPECT
        .iter()
        .find(|(c, _)| *c == class)
        .map_or(&[], |(_, paths)| paths)
}

/// Every arm of the selftest, as (label, held), in the script's order.
fn selftest_arms() -> Vec<(String, bool)> {
    let mut arms: Vec<(String, bool)> = Vec::new();
    let (classes, problems) = judge(&fixture_files(), &declared_of(FIXTURE_DECLARED));
    for (want, paths) in EXPECT {
        for rel in *paths {
            let got = classes.get(*rel).map_or("left out", |(class, _)| class);
            arms.push((format!("{rel} is {want} (got {got})"), got == *want));
        }
    }
    for rel in [
        "scripts/vendor/v.sh",
        "scripts/lib/gen.py",
        "scripts/lib/data.txt",
        "crates/outside.sh",
    ] {
        arms.push((
            format!("{rel} is left out of the population"),
            !classes.contains_key(rel),
        ));
    }
    let total: usize = EXPECT.iter().map(|(_, paths)| paths.len()).sum();
    arms.push((
        format!("the population is exactly the {total} scripts named"),
        classes.len() == total,
    ));
    let n = counts(&classes);
    arms.push((
        "every class is reached by the fixture".to_string(),
        CLASS_ORDER.iter().all(|class| n[class] > 0),
    ));
    let finds = |text: &str| problems.iter().any(|p| p.contains(text));
    for rel in expected(UNCLASSIFIED) {
        arms.push((
            format!("{rel}, in no class and no row, fails"),
            finds(&format!("{rel} is exercised by no lane")),
        ));
    }
    let reached_by = |rel: &str, text: &str| {
        classes
            .get(rel)
            .is_some_and(|(class, via)| *class == RUN && via.contains(text))
    };
    let fixed: [(&str, bool); 13] = [
        (
            "a script the plan of checks the landing judges after it runs is RUN",
            reached_by(
                "scripts/lib/turn.py",
                "[checks.fx-after] plan, asked for by the landing",
            ),
        ),
        (
            "a script the plan of checks a lane line asks for runs is RUN",
            reached_by(
                "scripts/lib/planned.py",
                "[checks.fx-asked] plan, asked for by scripts/run-ci.sh:",
            ),
        ),
        (
            "a script in the argument vector a function returns to a subprocess call is RUN",
            reached_by(
                "scripts/turned.sh",
                "scripts/lib/turn.py (a subprocess call)",
            ),
        ),
        (
            "a script an action the landing derives runs is RUN through bx.toml",
            reached_by(
                "scripts/derived.sh",
                "[actions.fx-derived] run, asked for by the landing",
            ),
        ),
        (
            "a script a product a python argument vector asks for runs is RUN through bx.toml",
            reached_by(
                "scripts/produced.sh",
                "scripts/lib/a.py (an argument vector)",
            ),
        ),
        (
            "a script an action a lane line asks for runs is RUN through bx.toml",
            reached_by("scripts/asked.sh", "asked for by scripts/run-ci.sh:"),
        ),
        (
            "a declared script does not fail",
            !finds("scripts/lib/commented.py is exercised"),
        ),
        (
            "a row with a blank reason fails",
            finds("scripts/lib/echoed.sh has no reason"),
        ),
        (
            "a row with a blank action fails",
            finds("scripts/lib/continued.sh names no owner action"),
        ),
        (
            "a row of a removed script fails",
            finds("scripts/lib/gone.sh names no script"),
        ),
        (
            "a row of a script left out by rule fails",
            finds("scripts/lib/gen.py names no script"),
        ),
        (
            "a row of a RUN script is stale",
            finds("scripts/lib/a.py is stale"),
        ),
        (
            "a tree with lanes does not fail as unread",
            !finds("no lane invocation was read"),
        ),
    ];
    arms.extend(fixed.iter().map(|(label, held)| (label.to_string(), *held)));
    let want = expected(UNCLASSIFIED).len() + 5;
    arms.push((format!("exactly {want} findings"), problems.len() == want));
    let without_lanes: BTreeMap<String, String> = fixture_files()
        .into_iter()
        .filter(|(rel, _)| rel == "scripts/lib/a.py")
        .collect();
    arms.push((
        "a tree without run-ci.sh fails as unread".to_string(),
        judge(&without_lanes, &Declared::new())
            .1
            .iter()
            .any(|p| p.contains("no lane invocation was read")),
    ));
    arms.push((
        "an empty tree fails".to_string(),
        judge(&BTreeMap::new(), &Declared::new())
            .1
            .iter()
            .any(|p| p.contains("population is empty")),
    ));
    arms.push((
        "every DECLARED row of this tree has both strings".to_string(),
        DECLARED.iter().all(|(_, reason, action)| {
            !py::strip(reason).is_empty() && !py::strip(action).is_empty()
        }),
    ));
    arms
}

/// The gate.
pub struct ScriptExerciseCensus;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ScriptExerciseCensus;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check").help("fail on a script in no class"),
    Arg::flag(&["--report"], "report").help("the check, with each script's class and source"),
    Arg::flag(&["--selftest"], "selftest").help("drive the rule on synthetic trees"),
])
.description("every script under scripts/ is exercised by a lane, or declared")
.groups(&[Group {
    dests: &["check", "report", "selftest"],
    required: true,
}]);

impl ScriptExerciseCensus {
    fn tree(&self, cx: &Context, report: bool) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, report),
            Err(e) => Report::refused(format!("script-exercise-census: FAIL -- {e}")),
        }
    }
}

impl Gate for ScriptExerciseCensus {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify script_exercise_census")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn cli(&self) -> Cli {
        CLI
    }

    fn check(&self, cx: &Context) -> Report {
        self.tree(cx, false)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let arms = selftest_arms();
        let mut report = Report::default();
        let mut failed = 0;
        for (label, held) in &arms {
            report.out(format!("  [{}] {label}", if *held { "ok" } else { "FAIL" }));
            failed += usize::from(!held);
        }
        report.out(format!(
            "script-exercise-census selftest: {}/{} arm(s) pass",
            arms.len() - failed,
            arms.len()
        ));
        report.code = u8::from(failed > 0);
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        let args = match self.cli().parse(prog(self), argv) {
            Ok(args) => args,
            Err(stop) => return stop.into(),
        };
        if args.flag("selftest") {
            return self.selftest(cx);
        }
        self.tree(cx, args.flag("report"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "script_exercise_census");
    }

    fn known(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|p| p.to_string()).collect()
    }

    #[test]
    fn script_exercise_census_selftest_arms_all_hold() {
        let arms = selftest_arms();
        let failed: Vec<&String> = arms
            .iter()
            .filter(|(_, held)| !held)
            .map(|(label, _)| label)
            .collect();
        assert_eq!(failed, Vec::<&String>::new());
        assert_eq!(arms.len(), 85);
    }

    #[test]
    fn script_exercise_census_classes_the_fixture_as_the_script_does() {
        let (classes, problems) = judge(&fixture_files(), &declared_of(FIXTURE_DECLARED));
        for (want, paths) in EXPECT {
            for rel in *paths {
                assert_eq!(classes.get(*rel).map(|c| c.0), Some(*want), "{rel}");
            }
        }
        assert_eq!(problems.len(), 21);
        assert_eq!(
            classes["scripts/lib/called.sh"].1,
            "scripts/lib/a.py (a subprocess call)"
        );
        assert_eq!(
            classes["scripts/lib/k.py"].1,
            "imported by scripts/lib/a.py"
        );
        assert_eq!(classes[RUN_CI].1, "a lane root");
    }

    #[test]
    fn script_exercise_census_masks_strings_comments_and_heredocs() {
        let text = "a 'b' \"c $(d) e\" # f\ncat <<'EOF'\ng\nEOF\nh\n";
        let mask = shell_mask(text);
        let code: String = text
            .char_indices()
            .filter(|(i, _)| mask[*i])
            .map(|(_, c)| c)
            .collect();
        // An opening quote is read while still in code; the `$(` and the heredoc word are stepped
        // over unmarked, as the script steps over them.
        assert_eq!(code, "a ' \"d) \ncat <\nh\n");
    }

    #[test]
    fn script_exercise_census_reads_a_workflow_run_step_as_shell() {
        let text = "steps:\n  - run: bash a.sh\n  - run: |\n      python3 b.py\n    env: {}\n";
        assert_eq!(
            workflow_shell(text),
            "\n         bash a.sh\n\n      python3 b.py\n\n"
        );
    }

    #[test]
    fn script_exercise_census_resolves_a_token_by_its_tail() {
        let known = known(&[
            "scripts/lib/a.py",
            "scripts/one/dup.sh",
            "scripts/two/dup.sh",
        ]);
        assert_eq!(
            resolve("$(dirname \"$0\")/lib/a.py", "scripts/x.sh", &known),
            Some("scripts/lib/a.py".to_string())
        );
        assert_eq!(
            resolve("$HERE/dup.sh", "scripts/one/caller.sh", &known),
            Some("scripts/one/dup.sh".to_string())
        );
        assert_eq!(resolve("dup.sh", "scripts/x.sh", &known), None);
        assert_eq!(resolve("$X", "scripts/x.sh", &known), None);
    }

    #[test]
    fn script_exercise_census_marks_a_selftest_invocation() {
        let known = known(&["scripts/lib/b.py", "scripts/lib/c.py"]);
        let found = invocations(
            "python3 scripts/lib/b.py --selftest\npython3 scripts/lib/c.py --check; x --selftest\n",
            "scripts/run-ci.sh",
            &known,
        );
        assert_eq!(
            found,
            [
                Invocation {
                    target: "scripts/lib/b.py".to_string(),
                    line: 1,
                    selftest: true
                },
                Invocation {
                    target: "scripts/lib/c.py".to_string(),
                    line: 2,
                    selftest: false
                },
            ]
        );
    }

    #[test]
    fn script_exercise_census_requires_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        let none = ScriptExerciseCensus.main(&cx, &[]);
        assert_eq!(none.code, 2);
        assert!(none
            .stderr
            .ends_with("error: one of the arguments --check --report --selftest is required\n"));
        let ok = ScriptExerciseCensus.main(&cx, &["--selftest".to_string()]);
        assert_eq!(ok.code, 0);
        assert!(ok
            .stdout
            .ends_with("script-exercise-census selftest: 85/85 arm(s) pass\n"));
    }
}
