// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `runci-leg-ledger`: a run-ci lane declares its legs and what each leans on, so that one red no
//! longer hides the rest of its lane.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh runci_leg_ledger_gate`
//! with `--check` or `--selftest` (each alone; any other argv is the usage line and exit 2). It is
//! the port of the script of the same name, whose output it gave byte for byte; that script is
//! deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A lane on the leg ledger opens it once, under the id `run_layer` reads and guarded by
//! `|| return 1`, declares each leg as `_runci_leg <name> [--after a,b] -- <command>` after the
//! legs it leans on, and ends on `_runci_legs_close`; `run_layer` settles the ledger on both of
//! its paths. A leg that runs a gate leans, directly or through other legs, on that gate's
//! `.selftest` leg when one is declared above it, since a gate that fails its own fixtures grades
//! nothing. A leg a loop declares is named by the loop's variable, and its name is the ledger's to
//! judge when the leg runs (`_runci_leg` refuses a malformed or a repeated name), so a name with a
//! `$` in it is not held to the alphabet or to being declared once here. A dependency is judged the
//! same way: one with a `$` in it is the ledger's when the leg runs (`_runci_leg` refuses a
//! dependency not declared before it), and one a loop's leg name can take, its expansions read as
//! any name of the alphabet, is a leg that loop may declare. A ledger lane holds no
//! stop-at-first gate (`... || return 1`), which would hide the legs after it. A gate is run either
//! as `python3 scripts/lib/<module>.py` or as `bash scripts/wz-verify.sh <module>`, and both
//! spellings of one module are one gate. An empty dispatch table, or no lane on the ledger, is a
//! failure rather than a clean pass.
//!
//! No lane off the ledger stops between two or more checks: a line ending `|| return 1` that runs
//! a gate, a `cargo` command or a `_runci_guarded_test` is a check, a gate's spellings and modes
//! counting as one, and a lane with two of them is a finding of its own, since the first red hides
//! the rest.
//!
//! No `cargo test` anywhere in the script can run more than one test binary and carry no
//! `--no-fail-fast`, since the first binary that fails would stop the rest unseen; each such
//! command is a finding of its own, by line. One binary is one package (at most one `-p`, no
//! `--workspace`) and exactly one target (`--lib`, `--doc`, or one `--test`, `--bin`,
//! `--example` or `--bench`); `"${WZ_TEST_ARGS[@]}"` and `"${WZ_TEST_TARGET[@]}"` are one
//! `--test`, which is all `wz_test_args` writes there (`scripts/lib/test_target.sh`). A target this reader cannot see, such as one a variable holds,
//! is not one target. A function that runs `cargo` with its own arguments (`cargo "$@"`, the
//! lanes' `_<lane>_cargo` wrappers) is read as `cargo` where it is called, and a leg's command
//! (`_runci_leg <leg> ... -- <command>`) is read as that command.
//!
//! No ledger lane closes its ledger before its last line: a lane that closes it and returns
//! when something it needs is missing leaves every leg after that return unrun, the ones that
//! did not need it among them. What it checks is a leg of its own, the legs that need it lean on
//! it (`--after`), and where it is not required it declines through `_runci_leg_absent`, which
//! declines the legs that lean on it and no other.
//!
//! No lane off the ledger runs a loop of checks that stops at its first red: a loop whose passes
//! run a check (a `cargo` command or a `_runci_guarded_test`) and that holds a `return 1` leaves
//! every pass after a red one unrun. Each pass is a leg of the lane's ledger.
//!
//! No line of the script sets a `RETURN` trap. `run_layer` runs a lane with functrace on, so such
//! a trap fires as every function the lane calls returns, each leg and each function inside a
//! command substitution among them, and outlives the lane into the lanes after it; a trap that
//! removes a lane's files leaves the legs after the first reading files already gone, and a leg
//! that must refuse a missing file then passes. A lane's files go under the directory
//! `run_layer` removes after it (`_runci_lane_mktemp`).
//!
//! No line prints a decline itself: an `echo` or `printf` whose words say `SKIP` is written as
//! `_runci_skip`, which prints it and marks the leg running as one that ran nothing
//! (`_runci_leg_declines`), so a ledger whose every leg declined closes on a decline and not on an
//! OK line. The `_*_unavailable` helpers, whose SKIP lines the decline reading audits, print their
//! own, and each of them calls `_runci_leg_declines`.
//!
//! # Differences from the script
//!
//! 1. `scripts/run-ci.sh` is read from the corpus, not the disk. A tree the corpus cannot be read
//!    from is reported as the unreadable file, with the corpus's error where the script gave the
//!    `OSError`.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::Corpus;

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &["the location of the tree"],
};

pub const RUN_CI: &str = "scripts/run-ci.sh";

static DISPATCH: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^run_layer ([A-Za-z0-9]+) (layer_[a-z0-9_]+) \|\| overall=1$",
        pyre::M,
    )
});
static LEG_NAME: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[a-z0-9][a-z0-9._-]*$", pyre::NONE));
static GATE_CMD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*python3\s+scripts/lib/([A-Za-z0-9_]+)\.py\b",
        pyre::NONE,
    )
});
/// A gate run through the one entry point of the ported gates.
static WIRED_CMD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*bash\s+scripts/wz-verify\.sh\s+([A-Za-z0-9_]+)\b",
        pyre::NONE,
    )
});
const WZ_VERIFY: &str = "scripts/wz-verify.sh";
static MODULE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^[A-Za-z0-9_]+$", pyre::NONE));
static STOP_GUARD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\|\|\s*return\s+1\b", pyre::NONE));
static OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*_runci_legs_open\b", pyre::NONE));
static LEG: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*_runci_leg\s", pyre::NONE));
const CLOSE_BARE: &str = "_runci_legs_close";
static SCRIPT_GATE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^scripts/lib/([A-Za-z0-9_]+)\.py$", pyre::NONE));
static GUARDED_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"\|\|\s*return\s+1\s*$", pyre::NONE));
static CLOSING_BRACE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\}\s*$", pyre::NONE));
static CLOSE_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*_runci_legs_close\b", pyre::NONE));
/// A loop's first line, and a loop written whole on one line.
static LOOP_OPEN: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*(for|while|until)\s", pyre::NONE));
static LOOP_ONE_LINE: LazyLock<Re> = LazyLock::new(|| Re::new(r";\s*done\b", pyre::NONE));
static LOOP_CLOSE: LazyLock<Re> = LazyLock::new(|| Re::new(r"^\s*done\b", pyre::NONE));
static RETURN_ONE: LazyLock<Re> = LazyLock::new(|| Re::new(r"\breturn\s+1\b", pyre::NONE));
/// A `trap` that names `RETURN` among its signals; `trap - ...` only resets and is not one.
static RETURN_TRAP: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^\s*trap\s+(?!-\s).*\sRETURN(\s+[A-Z0-9]+)*\s*$",
        pyre::NONE,
    )
});
/// A column-0 function definition.
static TOP_FUNCTION: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][A-Za-z0-9_]*)\(\)\s*\{", pyre::NONE));
/// A `_*_unavailable` helper's name: the family the decline reading audits.
static DECLINE_HELPER: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^_[a-z0-9_]+_unavailable$", pyre::NONE));
static SKIP_WORD: LazyLock<Re> = LazyLock::new(|| Re::new(r"\bSKIP\b", pyre::NONE));
/// A command substitution with none inside it, read as one word of the line around it: the
/// words of `echo "[$(date)] X SKIP"` are those of one `echo`.
static COMMAND_SUBSTITUTION: LazyLock<Re> = LazyLock::new(|| Re::new(r"\$\([^()]*\)", pyre::NONE));
/// What marks the leg running as one that declined.
const DECLINES: &str = "_runci_leg_declines";
/// What marks the leg running as one whose need is absent, which declines the legs leaning on it.
const ABSENT: &str = "_runci_leg_absent";
static SETTLE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"_runci_legs_settle\s+"\$name""#, pyre::NONE));

/// A numbered line.
type Numbered = Vec<(usize, String)>;

/// `(function, lane id)` from the dispatch table, a function dispatched twice keeping its first
/// place and its last id, as a dict keeps them.
fn lanes(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for m in DISPATCH.finditer(text) {
        let (id, func) = (m.g(1).to_string(), m.g(2).to_string());
        match out.iter_mut().find(|(f, _)| *f == func) {
            Some(entry) => entry.1 = id,
            None => out.push((func, id)),
        }
    }
    out
}

/// The physical lines strictly inside `func`'s body, numbered from 1.
fn body_of(lines: &[&str], func: &str) -> Option<Numbered> {
    let opener = Re::new(
        &format!(r"^{}\(\)\s*\{{\s*$", pyre::escape(func)),
        pyre::NONE,
    );
    let mut start = None;
    for (i, line) in lines.iter().enumerate() {
        let n = i + 1;
        let Some(first) = start else {
            if opener.match_(line).is_some() {
                start = Some(n);
            }
            continue;
        };
        if CLOSING_BRACE.match_(line).is_some() {
            return Some(
                (first + 1..n)
                    .map(|k| (k, lines[k - 1].to_string()))
                    .collect(),
            );
        }
    }
    None
}

/// Continuations joined, comment lines dropped, blank lines dropped.
fn logical(body: &[(usize, String)]) -> Numbered {
    let mut out = Vec::new();
    let mut buf: Option<String> = None;
    let mut at = 0;
    for (n, line) in body {
        if buf.is_none() && py::lstrip(line).starts_with('#') {
            continue;
        }
        let mut joined = match buf.take() {
            None => {
                at = *n;
                line.clone()
            }
            Some(head) => format!("{head} {}", py::strip(line)),
        };
        if py::rstrip(&joined).ends_with('\\') {
            let kept = py::rstrip(&joined);
            joined = kept[..kept.len() - 1].to_string();
            buf = Some(joined);
            continue;
        }
        if !py::strip(&joined).is_empty() {
            out.push((at, joined));
        }
    }
    if let Some(rest) = buf {
        if !py::strip(&rest).is_empty() {
            out.push((at, rest));
        }
    }
    out
}

/// One `_runci_leg` line read: its name, its dependencies, its command and what is wrong with it.
struct ParsedLeg {
    name: String,
    deps: Vec<String>,
    cmd: Vec<String>,
    problem: &'static str,
}

fn parse_leg(line: &str) -> ParsedLeg {
    let words: Vec<String> = py::split_ws(line).into_iter().map(str::to_string).collect();
    let leg = |name: &str, deps: Vec<String>, cmd: Vec<String>, problem| ParsedLeg {
        name: name.to_string(),
        deps,
        cmd,
        problem,
    };
    if words.len() < 2 {
        return leg("", Vec::new(), Vec::new(), "names no leg");
    }
    let name = words[1].as_str();
    let mut i = 2;
    let mut deps = Vec::new();
    if words.get(i).map(String::as_str) == Some("--after") {
        match words.get(i + 1) {
            None => return leg(name, Vec::new(), Vec::new(), "`--after` names no leg"),
            Some(after) if after == "--" => {
                return leg(name, Vec::new(), Vec::new(), "`--after` names no leg")
            }
            Some(after) => deps = after.split(',').map(str::to_string).collect(),
        }
        i += 2;
    }
    if words.get(i).map(String::as_str) != Some("--") {
        return leg(name, deps, Vec::new(), "has no `--` before its command");
    }
    let cmd: Vec<String> = words[i + 1..].to_vec();
    if cmd.is_empty() {
        return leg(name, deps, Vec::new(), "names no command");
    }
    leg(name, deps, cmd, "")
}

/// The gate module a leg's command runs, by either spelling of a gate.
fn gate_module(cmd: &[String]) -> Option<String> {
    match cmd {
        [python, script, ..] if python == "python3" => {
            SCRIPT_GATE.match_(script).map(|m| m.g(1).to_string())
        }
        [bash, entry, module, ..] if bash == "bash" && entry == WZ_VERIFY => {
            MODULE.is_match(module).then(|| module.clone())
        }
        _ => None,
    }
}

fn stop_gate_modules(code: &[(usize, String)]) -> Vec<(usize, String)> {
    code.iter()
        .filter_map(|(n, line)| {
            let m = GATE_CMD.match_(line).or_else(|| WIRED_CMD.match_(line))?;
            STOP_GUARD.is_match(line).then(|| (*n, m.g(1).to_string()))
        })
        .collect()
}

fn first_chars(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Whether a leg name a loop writes (`build-$p`, `"${kind}.x"`) can be `name`: its literal parts
/// as they are, each expansion any run of the alphabet's characters.
fn loop_name_takes(pattern: &str, name: &str) -> bool {
    let pattern: String = pattern
        .chars()
        .filter(|c| *c != '"' && *c != '\'')
        .collect();
    let mut re = String::from("^");
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '$' {
            if !c.is_ascii_alphanumeric() {
                re.push('\\');
            }
            re.push(c);
            continue;
        }
        if chars.peek() == Some(&'{') {
            for c in chars.by_ref() {
                if c == '}' {
                    break;
                }
            }
        } else {
            while chars
                .peek()
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_')
            {
                chars.next();
            }
        }
        re.push_str("[a-z0-9._-]+");
    }
    re.push('$');
    Re::new(&re, pyre::NONE).match_(name).is_some()
}

/// Whether `dep` is a leg declared before the leg that leans on it, as far as the script's text
/// can say: declared by that name, a name the ledger judges when the leg runs, or one a loop's
/// leg name above it can take.
fn declared_before(dep: &str, declared: &[String]) -> bool {
    declared.iter().any(|d| d == dep)
        || dep.contains('$')
        || declared
            .iter()
            .any(|d| d.contains('$') && loop_name_takes(d, dep))
}

/// Whether `target` is among `deps` or what they lean on.
fn reaches(deps: &[String], target: &str, deps_of: &BTreeMap<String, Vec<String>>) -> bool {
    let mut seen = BTreeSet::new();
    let mut stack: Vec<String> = deps.to_vec();
    while let Some(dep) = stack.pop() {
        if dep == target {
            return true;
        }
        if !seen.insert(dep.clone()) {
            continue;
        }
        if let Some(more) = deps_of.get(&dep) {
            stack.extend(more.iter().cloned());
        }
    }
    false
}

/// The simple commands of one logical line, each as its words, split where the shell splits them
/// outside quotes: at `;`, `&`, `|`, `(`, `)` and a backquote, and around a command substitution,
/// whose `$(` opens a command inside double quotes too and whose `)` returns to the quoting it
/// opened in. A `&` beside `<` or `>` is a redirection's and stays in its word.
fn simple_commands(line: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    let (mut single, mut double) = (false, false);
    // The quoting each open command substitution returns to.
    let mut opened_in: Vec<bool> = Vec::new();
    let mut prev = ' ';
    let mut chars = line.chars().peekable();
    let end_word = |word: &mut String, words: &mut Vec<String>| {
        if !word.is_empty() {
            words.push(std::mem::take(word));
        }
    };
    while let Some(c) = chars.next() {
        if single {
            word.push(c);
            single = c != '\'';
        } else if c == '$' && chars.peek() == Some(&'(') {
            chars.next();
            opened_in.push(double);
            double = false;
            end_word(&mut word, &mut words);
            out.push(std::mem::take(&mut words));
        } else if double {
            word.push(c);
            if c == '\\' {
                if let Some(next) = chars.next() {
                    word.push(next);
                }
            } else if c == '"' {
                double = false;
            }
        } else {
            match c {
                '\\' => {
                    word.push(c);
                    if let Some(next) = chars.next() {
                        word.push(next);
                    }
                }
                '\'' => {
                    single = true;
                    word.push(c);
                }
                '"' => {
                    double = true;
                    word.push(c);
                }
                '&' if matches!(prev, '<' | '>') || chars.peek() == Some(&'>') => word.push(c),
                ')' if !opened_in.is_empty() => {
                    double = opened_in.pop().unwrap_or(false);
                    end_word(&mut word, &mut words);
                    out.push(std::mem::take(&mut words));
                }
                ';' | '&' | '|' | '(' | ')' | '`' => {
                    end_word(&mut word, &mut words);
                    out.push(std::mem::take(&mut words));
                }
                c if c.is_whitespace() => end_word(&mut word, &mut words),
                _ => word.push(c),
            }
        }
        prev = c;
    }
    end_word(&mut word, &mut words);
    out.push(words);
    out.retain(|words| !words.is_empty());
    out
}

static ASSIGNMENT: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^[A-Za-z_][A-Za-z0-9_]*(\[[^\]]*\])?\+?=", pyre::NONE));

/// The words from the command a simple command runs: past the keywords and assignments before it
/// and the wrappers that run the rest of their words as a command (`env`, `timeout` and
/// `_runci_guarded_test <label>`).
fn command_words(words: &[String]) -> &[String] {
    let mut i = 0;
    while let Some(word) = words.get(i) {
        match word.as_str() {
            "if" | "then" | "else" | "elif" | "do" | "while" | "until" | "!" | "time"
            | "command" | "exec" | "{" => i += 1,
            "_runci_guarded_test" => i += 2,
            "_runci_leg" => match words[i..].iter().position(|w| w == "--") {
                Some(dash) => i += dash + 1,
                None => break,
            },
            "env" => {
                i += 1;
                while words
                    .get(i)
                    .is_some_and(|w| w.starts_with('-') || ASSIGNMENT.match_(w).is_some())
                {
                    i += 1;
                }
            }
            "timeout" => {
                i += 1;
                while words.get(i).is_some_and(|w| w.starts_with('-')) {
                    i += 1;
                }
                i += 1;
            }
            w if ASSIGNMENT.match_(w).is_some() => i += 1,
            _ => break,
        }
    }
    words.get(i..).unwrap_or(&[])
}

/// Whether a simple command's words, past `command_words`, run `cargo` with the arguments of the
/// function they are in.
fn forwards_to_cargo(words: &[String]) -> bool {
    let words = command_words(words);
    words.first().map(String::as_str) == Some("cargo")
        && words
            .get(1)
            .is_some_and(|w| matches!(w.as_str(), "\"$@\"" | "\"${@}\"" | "$@"))
}

static FUNCTION_OPEN: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(\s*)([A-Za-z_][A-Za-z0-9_]*)\(\)\s*\{", pyre::NONE));

/// The functions of the script that run `cargo` with their own arguments, each named by the
/// definition that holds its forwarding line: that line's own, or the nearest one above it opened
/// at a smaller indent.
pub(crate) fn cargo_wrappers(lines: &[&str]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for (i, line) in lines.iter().enumerate() {
        if !simple_commands(line).iter().any(|w| forwards_to_cargo(w)) {
            continue;
        }
        if let Some(m) = FUNCTION_OPEN.match_(line) {
            out.insert(m.g(2).to_string());
            continue;
        }
        let indent = line.len() - py::lstrip(line).len();
        let owner = lines[..i].iter().rev().find_map(|above| {
            let m = FUNCTION_OPEN.match_(above)?;
            (m.g(1).len() < indent).then(|| m.g(2).to_string())
        });
        out.extend(owner);
    }
    out
}

/// A simple command's words past `command_words`, a call of a cargo wrapper read as `cargo`.
fn cargo_words(words: &[String], wrappers: &BTreeSet<String>) -> Vec<String> {
    let mut words = command_words(words).to_vec();
    if let Some(first) = words.first_mut() {
        if wrappers.contains(first.as_str()) {
            *first = "cargo".to_string();
        }
    }
    words
}

/// A `cargo` command's subcommand and the words after it.
fn cargo_subcommand(words: &[String]) -> Option<(&str, &[String])> {
    if words.first().map(String::as_str) != Some("cargo") {
        return None;
    }
    let mut i = 1;
    while let Some(word) = words.get(i) {
        match word.as_str() {
            "-Z" | "-C" | "--config" | "--color" => i += 2,
            w if w.starts_with('-') || w.starts_with('+') => i += 1,
            w => return Some((w, &words[i + 1..])),
        }
    }
    None
}

/// Whether a `cargo test` whose words after `test` are `args` can run more than one test binary
/// and carries no `--no-fail-fast` to run the rest after one fails. One with `--no-run` runs none.
fn stops_at_first_binary(args: &[String]) -> bool {
    let (mut targets, mut packages, mut no_fail_fast) = (0, 0, false);
    let mut i = 0;
    while let Some(word) = args.get(i) {
        match word.as_str() {
            "--" => break,
            "--no-fail-fast" | "--no-run" => no_fail_fast = true,
            "--workspace" | "--all" | "--tests" | "--bins" | "--examples" | "--benches"
            | "--all-targets" => targets += 2,
            "--lib" | "--doc" => targets += 1,
            "--test" | "--bin" | "--example" | "--bench" => {
                targets += 1;
                i += 1;
            }
            "-p" | "--package" => {
                packages += 1;
                i += 1;
            }
            w if ["--test=", "--bin=", "--example=", "--bench="]
                .iter()
                .any(|p| w.starts_with(p)) =>
            {
                targets += 1
            }
            w if w.starts_with("--package=") => packages += 1,
            w if w.contains("WZ_TEST_ARGS[@]") || w.contains("WZ_TEST_TARGET[@]") => targets += 1,
            _ => {}
        }
        i += 1;
    }
    !no_fail_fast && !(targets == 1 && packages <= 1)
}

/// The `cargo test` commands of the script that can run more than one test binary with no
/// `--no-fail-fast`, by line.
fn fail_fast_tests(text: &str, wrappers: &BTreeSet<String>) -> Numbered {
    let numbered: Numbered = text
        .split('\n')
        .enumerate()
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect();
    logical(&numbered)
        .into_iter()
        .filter(|(_, line)| {
            simple_commands(line).iter().any(|words| {
                cargo_subcommand(&cargo_words(words, wrappers))
                    .is_some_and(|(sub, args)| sub == "test" && stops_at_first_binary(args))
            })
        })
        .collect()
}

/// The checks a lane's stop-at-first lines run, one name per check: a gate by its module, any
/// other check by its line.
fn stop_checks(code: &[(usize, String)], wrappers: &BTreeSet<String>) -> BTreeSet<String> {
    let mut checks = BTreeSet::new();
    for (n, line) in code {
        if !STOP_GUARD.is_match(line) {
            continue;
        }
        if let Some(m) = GATE_CMD.match_(line).or_else(|| WIRED_CMD.match_(line)) {
            checks.insert(m.g(1).to_string());
            continue;
        }
        if runs_check(line, wrappers) {
            checks.insert(format!("line {n}"));
        }
    }
    checks
}

/// Whether a line runs a check: a `cargo` command, through a wrapper or not, or a guarded test.
fn runs_check(line: &str, wrappers: &BTreeSet<String>) -> bool {
    simple_commands(line).iter().any(|words| {
        words.first().map(String::as_str) == Some("_runci_guarded_test")
            || cargo_subcommand(&cargo_words(words, wrappers)).is_some()
    })
}

/// The first line of each outermost loop of a lane whose passes run a check and that stops at
/// the first red one (`return 1` inside it), so the passes after a red one go unrun.
fn loop_stops(code: &[(usize, String)], wrappers: &BTreeSet<String>) -> Vec<usize> {
    let mut out = Vec::new();
    let (mut depth, mut start, mut stops, mut checks) = (0_usize, 0, false, false);
    for (n, line) in code {
        let opens = LOOP_OPEN.match_(line).is_some();
        let stop = RETURN_ONE.is_match(line);
        let check = runs_check(line, wrappers);
        if opens && LOOP_ONE_LINE.is_match(line) {
            if depth == 0 {
                if stop && check {
                    out.push(*n);
                }
            } else {
                stops |= stop;
                checks |= check;
            }
            continue;
        }
        if opens {
            if depth == 0 {
                (start, stops, checks) = (*n, false, false);
            }
            depth += 1;
        }
        if depth == 0 {
            continue;
        }
        stops |= stop;
        checks |= check;
        if LOOP_CLOSE.match_(line).is_some() {
            depth -= 1;
            if depth == 0 && stops && checks {
                out.push(start);
            }
        }
    }
    out
}

/// The findings for one ledger lane, and its leg count.
fn check_ledger(lane: &str, code: &[(usize, String)]) -> (Vec<String>, usize) {
    let mut out = Vec::new();
    let opens: Vec<&(usize, String)> = code
        .iter()
        .filter(|(_, l)| OPEN.match_(l).is_some())
        .collect();
    if opens.len() != 1 {
        out.push(format!(
            "Layer {lane}: {} `_runci_legs_open` lines; a lane opens its ledger once",
            opens.len()
        ));
    }
    let open_at = opens.first().map_or(0, |(n, _)| *n);
    if let Some((n, l)) = opens.first() {
        let words = py::split_ws(l);
        if words.len() < 2 || words[1] != lane {
            let got = words.get(1).copied().unwrap_or("nothing");
            out.push(format!(
                "Layer {lane} (line {n}): the ledger is opened for `{got}`; `run_layer` reads \
                 the verdict under `{lane}`"
            ));
        }
        if !GUARDED_OPEN.is_match(l) {
            out.push(format!(
                "Layer {lane} (line {n}): `_runci_legs_open` without `|| return 1`; a refused \
                 open would leave the legs writing into another ledger"
            ));
        }
    }
    if code.last().map(|(_, l)| py::strip(l)) != Some(CLOSE_BARE) {
        let last = code.last().map_or("nothing", |(_, l)| py::strip(l));
        out.push(format!(
            "Layer {lane}: its last command is `{}`, not `{CLOSE_BARE}`; the lane returns what \
             the close returns",
            first_chars(last, 60)
        ));
    }
    let last_at = code.last().map_or(0, |(n, _)| *n);
    for (n, l) in code {
        if *n != last_at && CLOSE_LINE.match_(l).is_some() {
            out.push(format!(
                "Layer {lane} (line {n}): closes its leg ledger before its last line, so the legs \
                 after it do not run on the path that takes this close; make what that path \
                 checks a leg the legs that need it lean on (`--after`), declined with \
                 `_runci_leg_absent` where it is not required"
            ));
        }
    }
    let mut declared: Vec<String> = Vec::new();
    let mut deps_of: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (n, l) in code {
        if LEG.match_(l).is_none() {
            continue;
        }
        let leg = parse_leg(l);
        let name = leg.name.as_str();
        let at = format!("Layer {lane} (line {n}) leg `{name}`");
        if *n < open_at || opens.is_empty() {
            out.push(format!("{at}: runs before the ledger is open"));
        }
        if !leg.problem.is_empty() {
            out.push(format!("{at}: {}", leg.problem));
            declared.push(leg.name.clone());
            continue;
        }
        if !name.contains('$') {
            if LEG_NAME.match_(name).is_none() {
                out.push(format!("{at}: the name is not [a-z0-9][a-z0-9._-]*"));
            }
            if declared.iter().any(|d| d == name) {
                out.push(format!("{at}: the name is declared twice"));
            }
        }
        for dep in &leg.deps {
            if !declared_before(dep, &declared) {
                out.push(format!(
                    "{at}: depends on `{dep}`, which is not a leg declared before it"
                ));
            }
        }
        if let Some(module) = gate_module(&leg.cmd) {
            let selftest = format!("{module}.selftest");
            if name != selftest
                && declared.contains(&selftest)
                && !reaches(&leg.deps, &selftest, &deps_of)
            {
                out.push(format!(
                    "{at}: runs `{module}` and does not lean on `{selftest}`, declared above \
                     it; a gate that fails its own fixtures grades nothing"
                ));
            }
        }
        declared.push(leg.name.clone());
        deps_of.insert(leg.name.clone(), leg.deps.clone());
    }
    for (n, module) in stop_gate_modules(code) {
        out.push(format!(
            "Layer {lane} (line {n}): `{module} ... || return 1` inside a ledger lane; make it \
             a leg"
        ));
    }
    if declared.is_empty() {
        out.push(format!("Layer {lane}: opens a ledger and declares no leg"));
    }
    (out, declared.len())
}

/// The column-0 function each line is in, `None` outside every one.
fn owners(lines: &[&str]) -> Vec<Option<String>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut current: Option<String> = None;
    for line in lines {
        if let Some(m) = TOP_FUNCTION.match_(line) {
            current = Some(m.g(1).to_string());
        }
        out.push(current.clone());
        if CLOSING_BRACE.match_(line).is_some() {
            current = None;
        }
    }
    out
}

fn in_decline_helper(owner: &[Option<String>], n: usize) -> bool {
    owner[n - 1]
        .as_deref()
        .is_some_and(|f| DECLINE_HELPER.is_match(f))
}

/// The lines that print a decline themselves, an `echo` or `printf` with `SKIP` among its words,
/// outside a `_*_unavailable` helper: a decline no leg is told of.
fn own_declines(lines: &[&str]) -> Numbered {
    let owner = owners(lines);
    let numbered: Numbered = lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect();
    logical(&numbered)
        .into_iter()
        .filter(|(n, line)| {
            let line = COMMAND_SUBSTITUTION.sub(line, |_| "_".to_string());
            !in_decline_helper(&owner, *n)
                && simple_commands(&line)
                    .iter()
                    .any(|w| prints_skip(w.as_slice()))
        })
        .collect()
}

/// Whether a simple command is an `echo` or `printf` with `SKIP` among its words.
fn prints_skip(words: &[String]) -> bool {
    let words = command_words(words);
    matches!(words.first().map(String::as_str), Some("echo" | "printf"))
        && words[1..].iter().any(|w| SKIP_WORD.is_match(w))
}

/// The `_*_unavailable` helpers that never call `_runci_leg_declines`: a leg one of them declines
/// counts as a leg that ran.
fn unmarked_helpers(lines: &[&str]) -> Vec<String> {
    let owner = owners(lines);
    let mut marks: BTreeMap<String, bool> = BTreeMap::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(helper) = owner[i].as_deref().filter(|f| DECLINE_HELPER.is_match(f)) else {
            continue;
        };
        let marked = marks.entry(helper.to_string()).or_insert(false);
        if !py::lstrip(line).starts_with('#')
            && simple_commands(line)
                .iter()
                .any(|w| command_words(w).first().map(String::as_str) == Some(DECLINES))
        {
            *marked = true;
        }
    }
    marks
        .into_iter()
        .filter(|(_, marked)| !marked)
        .map(|(helper, _)| helper)
        .collect()
}

/// The findings and the summary for one run-ci.sh text.
pub fn grade(text: &str) -> (Vec<String>, String) {
    let mut findings = Vec::new();
    let table = lanes(text);
    if table.is_empty() {
        return (
            vec![
                "the dispatch table has no `run_layer <id> <fn> || overall=1` line; this gate \
                 has no population"
                    .to_string(),
            ],
            String::new(),
        );
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let wrappers = cargo_wrappers(&lines);
    for func in [
        "_runci_legs_open",
        "_runci_leg",
        "_runci_legs_close",
        "_runci_legs_settle",
        "_runci_skip",
        DECLINES,
        ABSENT,
    ] {
        let defined = Re::new(&format!(r"^{}\(\)\s*\{{", pyre::escape(func)), pyre::M);
        if !defined.is_match(text) {
            findings.push(format!("`{func}()` is not defined in the script"));
        }
    }
    let settles = body_of(&lines, "run_layer").map_or(0, |body| {
        body.iter().filter(|(_, l)| SETTLE.is_match(l)).count()
    });
    if settles < 2 {
        findings.push(
            "`run_layer` does not settle the leg ledger on both of its paths; a lane that \
             returned with its ledger open, or returned 0 over a red one, would pass"
                .to_string(),
        );
    }
    let numbered: Numbered = lines
        .iter()
        .enumerate()
        .map(|(i, l)| (i + 1, l.to_string()))
        .collect();
    for (n, l) in logical(&numbered) {
        if RETURN_TRAP.match_(&l).is_some() {
            findings.push(format!(
                "line {n}: a `RETURN` trap; `run_layer` runs a lane with functrace on, so it \
                 fires as every function the lane calls returns, each leg among them, and \
                 outlives the lane; make the files with `_runci_lane_mktemp`, which `run_layer` \
                 removes after the lane"
            ));
        }
    }
    for (n, l) in own_declines(&lines) {
        findings.push(format!(
            "line {n}: prints its own decline (`{}`); print it with `_runci_skip`, which marks \
             the leg running as one that ran nothing",
            first_chars(py::strip(&l), 60)
        ));
    }
    for helper in unmarked_helpers(&lines) {
        findings.push(format!(
            "`{helper}` prints a decline and never calls `{DECLINES}`, so a leg it declines \
             counts as a leg that ran"
        ));
    }
    let (mut ledger_lanes, mut legs) = (0, 0);
    let mut by_lane: Vec<&(String, String)> = table.iter().collect();
    by_lane.sort_by(|a, b| a.1.cmp(&b.1));
    for (func, lane) in by_lane {
        let Some(body) = body_of(&lines, func) else {
            findings.push(format!(
                "Layer {lane}: `{func}` is dispatched and not defined"
            ));
            continue;
        };
        let code = logical(&body);
        if code.iter().any(|(_, l)| OPEN.match_(l).is_some()) {
            ledger_lanes += 1;
            let (got, count) = check_ledger(lane, &code);
            findings.extend(got);
            legs += count;
            continue;
        }
        for (n, l) in &code {
            if LEG.match_(l).is_some() {
                findings.push(format!(
                    "Layer {lane} (line {n}): `_runci_leg` in a lane with no ledger; nothing \
                     records its verdict"
                ));
            }
        }
        for n in loop_stops(&code, &wrappers) {
            findings.push(format!(
                "Layer {lane} (line {n}): a loop of checks that stops at its first red (`return \
                 1` inside it), so every pass after a red one goes unrun; make each pass a leg of \
                 the lane's ledger"
            ));
        }
        let checks: Vec<String> = stop_checks(&code, &wrappers).into_iter().collect();
        if checks.len() >= 2 {
            findings.push(format!(
                "Layer {lane} stops between two or more checks off the leg ledger ({}); the \
                 first red hides the rest, so put the lane on the ledger",
                checks.join(", ")
            ));
        }
    }
    if ledger_lanes == 0 {
        findings.push(
            "no dispatched lane opens a leg ledger; either the reader drifted from the script or \
             the mechanism left it"
                .to_string(),
        );
    }
    for (n, l) in fail_fast_tests(text, &wrappers) {
        findings.push(format!(
            "line {n}: `{}` can run more than one test binary with no `--no-fail-fast`; the \
             first red binary hides the rest, so add `--no-fail-fast` or name one target",
            first_chars(py::strip(&l), 60)
        ));
    }
    let summary = format!(
        "{} lane(s), {ledger_lanes} on the leg ledger with {legs} leg(s); every `cargo test` runs \
         past a red binary",
        table.len()
    );
    (findings, summary)
}

/// The script's `check` over a tree.
fn check_with(corpus: &Corpus, root: &Path) -> Report {
    let path = root.join(RUN_CI);
    let shown = path.display();
    let text = match corpus.text(RUN_CI) {
        Ok(Some(text)) => py::universal_newlines(text),
        Ok(None) => {
            return Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {shown}: [Errno 2] No such file or \
                 directory: '{shown}'"
            ))
        }
        Err(e) => {
            return Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {shown}: {e}"
            ))
        }
    };
    let (findings, summary) = grade(&text);
    let mut report = Report::default();
    for finding in &findings {
        report.err(format!("  runci-leg-ledger: FAIL -- {finding}"));
    }
    if !findings.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!("  runci-leg-ledger: OK ({summary})"));
    report
}

// ── the selftest ────────────────────────────────────────────────────────────

const RUNTIME: &str = concat!(
    "_runci_legs_open() {\n    :\n}\n",
    "_runci_leg() {\n    :\n}\n",
    "_runci_legs_close() {\n    :\n}\n",
    "_runci_legs_settle() {\n    :\n}\n",
    "_runci_skip() {\n    :\n}\n",
    "_runci_leg_declines() {\n    :\n}\n",
    "_runci_leg_absent() {\n    :\n}\n",
    "run_layer() {\n",
    "    if \"$@\"; then\n",
    "        _runci_legs_settle \"$name\" 0 || return 1\n",
    "    else\n",
    "        _runci_legs_settle \"$name\" \"$rc\" || true\n",
    "    fi\n",
    "}\n",
);

const LEDGER: &str = concat!(
    "layer_a() {\n",
    "    command -v python3 >/dev/null 2>&1 || return 1\n",
    "    _runci_legs_open A || return 1\n",
    "    # a comment between legs\n",
    "    _runci_leg one.selftest -- python3 scripts/lib/one.py --selftest\n",
    "    _runci_leg one --after one.selftest -- python3 scripts/lib/one.py --check\n",
    "    _runci_leg build -- _a_build\n",
    "    _runci_leg one.measure --after one.selftest,build -- \\\n",
    "        python3 scripts/lib/one.py measure\n",
    "    _runci_leg one.settle --after one.measure -- python3 scripts/lib/one.py settle\n",
    "    _runci_leg two -- python3 scripts/lib/two.py >/dev/null\n",
    "    _runci_legs_close\n",
    "}\n",
);

const STOPPER: &str = concat!(
    "layer_b() {\n",
    "    python3 scripts/lib/three.py --selftest || return 1\n",
    "    python3 scripts/lib/three.py || return 1\n",
    "    return 0\n",
    "}\n",
);

const DISPATCH_TABLE: &str = "run_layer A layer_a || overall=1\nrun_layer B layer_b || overall=1\n";

fn fixture(ledger: &str, stopper: &str, dispatch: &str) -> String {
    format!("{RUNTIME}{ledger}{stopper}{dispatch}")
}

/// One arm: its label, the text and the finding it must produce (none: no finding at all).
struct Arm {
    label: &'static str,
    text: String,
    needle: Option<&'static str>,
}

fn arms() -> Vec<Arm> {
    let clean = fixture(LEDGER, STOPPER, DISPATCH_TABLE);
    let arm = |label, text: String, needle| Arm {
        label,
        text,
        needle,
    };
    let in_b = |line: &str| {
        clean.replacen(
            "    return 0\n}\n",
            &format!("    {line}\n    return 0\n}}\n"),
            1,
        )
    };
    const STOPS: &str = "stops between two or more checks off the leg ledger";
    const FAST: &str = "can run more than one test binary with no `--no-fail-fast`; the first";
    let wired = clean.replace(
        "python3 scripts/lib/one.py",
        "bash scripts/wz-verify.sh one",
    );
    let two_gates = clean.replace(
        "python3 scripts/lib/three.py || return 1",
        "python3 scripts/lib/five.py || return 1",
    );
    vec![
        // The transitive arm is part of the clean control: `one.settle` reaches
        // `one.selftest` only through `one.measure`.
        arm(
            "a clean ledger lane and a one-gate stopper pass",
            clean.clone(),
            None,
        ),
        arm(
            "the open names another lane",
            clean.replace("_runci_legs_open A ||", "_runci_legs_open B ||"),
            Some("the ledger is opened for `B`"),
        ),
        arm(
            "the open is not guarded",
            clean.replace("_runci_legs_open A || return 1", "_runci_legs_open A"),
            Some("without `|| return 1`"),
        ),
        arm(
            "the ledger is opened twice",
            clean.replacen(
                "    _runci_legs_close\n}\n",
                "    _runci_legs_open A || return 1\n    _runci_legs_close\n}\n",
                1,
            ),
            Some("2 `_runci_legs_open` lines"),
        ),
        arm(
            "the lane does not end on the close",
            clean.replacen(
                "    _runci_legs_close\n}\n",
                "    _runci_legs_close\n    return 0\n}\n",
                1,
            ),
            Some("not `_runci_legs_close`"),
        ),
        arm(
            "a leg before the open",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    _runci_leg early -- true\n    _runci_legs_open A || return 1\n",
            ),
            Some("runs before the ledger is open"),
        ),
        arm(
            "a leg name outside the alphabet",
            clean.replace("_runci_leg build --", "_runci_leg Build --"),
            Some("the name is not"),
        ),
        arm(
            "a leg a loop names by its variable",
            clean.replacen(
                "    _runci_legs_close\n",
                "    for p in x y; do\n        _runci_leg \"$p\" -- _a_build \"$p\"\n    done\n    _runci_legs_close\n",
                1,
            ),
            None,
        ),
        arm(
            "a leg that leans on a leg a loop names, by the name or by the loop's variable",
            clean.replacen(
                "    _runci_legs_close\n",
                "    for p in x y; do\n        _runci_leg \"build-$p\" -- _a_build \"$p\"\n        \
                 _runci_leg \"check-$p\" --after \"build-$p\" -- _a_build \"$p\"\n    done\n    \
                 _runci_leg after-x --after build-x -- _a_build x\n    _runci_legs_close\n",
                1,
            ),
            None,
        ),
        arm(
            "a dependency no loop's leg name can take",
            clean.replacen(
                "    _runci_legs_close\n",
                "    for p in x y; do\n        _runci_leg \"build-$p\" -- _a_build \"$p\"\n    \
                 done\n    _runci_leg after-x --after bild-x -- _a_build x\n    _runci_legs_close\n",
                1,
            ),
            Some("depends on `bild-x`"),
        ),
        arm(
            "a leg a loop names by its variable, before the open",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    for p in x; do\n        _runci_leg \"$p\" -- true\n    done\n    _runci_legs_open A || return 1\n",
            ),
            Some("runs before the ledger is open"),
        ),
        arm(
            "a leg name declared twice",
            clean.replace("_runci_leg two --", "_runci_leg build --"),
            Some("declared twice"),
        ),
        arm(
            "a dependency that is not declared",
            clean.replace("--after one.measure --", "--after one.measured --"),
            Some("depends on `one.measured`"),
        ),
        arm(
            "a dependency declared after its dependent",
            clean.replace("_runci_leg build -- _a_build\n", "").replace(
                "    _runci_legs_close\n",
                "    _runci_leg build -- _a_build\n    _runci_legs_close\n",
            ),
            Some("depends on `build`"),
        ),
        arm(
            "no `--` before the command",
            clean.replace("_runci_leg build -- _a_build", "_runci_leg build _a_build"),
            Some("has no `--`"),
        ),
        arm(
            "no command",
            clean.replace("_runci_leg build -- _a_build", "_runci_leg build --"),
            Some("names no command"),
        ),
        arm(
            "a grade that does not lean on its own selftest",
            clean.replace(
                "--after one.selftest -- python3 scripts/lib/one.py --check",
                "-- python3 scripts/lib/one.py --check",
            ),
            Some("does not lean on `one.selftest`"),
        ),
        arm(
            "a stop-at-first gate inside a ledger lane",
            clean.replacen(
                "    _runci_legs_close\n",
                "    python3 scripts/lib/four.py || return 1\n    _runci_legs_close\n",
                1,
            ),
            Some("`four ... || return 1` inside a ledger lane"),
        ),
        arm(
            "a ledger lane whose gate runs through the entry point of the ported gates",
            wired.clone(),
            None,
        ),
        arm(
            "a ported gate's grade that does not lean on its own selftest",
            wired.replace(
                "--after one.selftest -- bash scripts/wz-verify.sh one --check",
                "-- bash scripts/wz-verify.sh one --check",
            ),
            Some("does not lean on `one.selftest`"),
        ),
        arm(
            "a stop-at-first ported gate inside a ledger lane",
            clean.replacen(
                "    _runci_legs_close\n",
                "    bash scripts/wz-verify.sh four || return 1\n    _runci_legs_close\n",
                1,
            ),
            Some("`four ... || return 1` inside a ledger lane"),
        ),
        arm(
            "two independent gates, one of them ported, that stop at the first red",
            clean.replace(
                "python3 scripts/lib/three.py || return 1",
                "bash scripts/wz-verify.sh five || return 1",
            ),
            Some(STOPS),
        ),
        arm(
            "one gate run by both spellings is one gate",
            clean.replace(
                "python3 scripts/lib/three.py || return 1",
                "bash scripts/wz-verify.sh three || return 1",
            ),
            None,
        ),
        arm(
            "a leg in a lane with no ledger",
            clean.replacen(
                "    return 0\n}\n",
                "    _runci_leg x -- true\n    return 0\n}\n",
                1,
            ),
            Some("in a lane with no ledger"),
        ),
        arm(
            "two independent gates that stop at the first red",
            two_gates.clone(),
            Some(STOPS),
        ),
        arm(
            "two fail-fast tests, each its own finding",
            two_gates.replace(
                "    return 0\n}\n",
                "    cargo test --workspace\n    cargo test -p x --tests\n    return 0\n}\n",
            ),
            Some("`cargo test -p x --tests` can run more than one test binary"),
        ),
        arm(
            "a gate and a cargo command that stop at the first red",
            clean.replace(
                "    python3 scripts/lib/three.py || return 1\n",
                "    python3 scripts/lib/three.py || return 1\n    (cd crates && cargo clippy -p x) || return 1\n",
            ),
            Some(STOPS),
        ),
        arm(
            "a gate and a guarded test that stop at the first red",
            in_b("_runci_guarded_test \"B t\" cargo test -p x --lib || return 1"),
            Some(STOPS),
        ),
        arm(
            "a workspace test with no --no-fail-fast",
            in_b("cargo test --workspace --quiet"),
            Some(FAST),
        ),
        arm(
            "a workspace test with --no-fail-fast",
            in_b("cargo test --workspace --no-fail-fast --quiet"),
            None,
        ),
        arm(
            "a lane that prints its own SKIP line",
            in_b("echo \"Layer B SKIP (no tool)\""),
            Some("prints its own decline"),
        ),
        arm(
            "a SKIP line after a command substitution in the same echo",
            in_b("echo \"[$(date)] Layer B SKIP (resume)\""),
            Some("prints its own decline"),
        ),
        arm(
            "a decline printed through _runci_skip",
            in_b("_runci_skip environment \"Layer B SKIP (no tool)\""),
            None,
        ),
        arm(
            "an echo piped into a grep for SKIP prints no decline",
            in_b("echo \"$out\" | grep -q SKIP"),
            None,
        ),
        arm(
            "a decline helper that marks no leg",
            format!("_b_unavailable() {{\n    echo \"  B SKIP ($1)\"\n    return 0\n}}\n{clean}"),
            Some("never calls `_runci_leg_declines`"),
        ),
        arm(
            "a decline helper that marks the leg",
            format!(
                "_b_unavailable() {{\n    echo \"  B SKIP ($1)\"\n    _runci_leg_declines\n    return 0\n}}\n{clean}"
            ),
            None,
        ),
        arm(
            "a cargo test through the lane's wrapper",
            in_b("_b_cargo() {\n        (cd crates && cargo \"$@\")\n    }\n    _b_cargo test --workspace"),
            Some(FAST),
        ),
        arm(
            "a one-line wrapper's test with --no-fail-fast",
            in_b("_b_cargo() { (cd crates && cargo \"$@\"); }\n    _b_cargo test --no-fail-fast --workspace"),
            None,
        ),
        arm(
            "a cargo test that is a leg's command",
            clean.replace("_runci_leg build -- _a_build", "_runci_leg build -- cargo test --workspace"),
            Some(FAST),
        ),
        arm(
            "a leg's command through the lane's wrapper",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    _a_cargo() {\n        cargo \"$@\"\n    }\n    _runci_legs_open A || return 1\n",
            )
            .replace("_runci_leg build -- _a_build", "_runci_leg build -- _a_cargo test -p x"),
            Some(FAST),
        ),
        arm(
            "a build with --no-run runs no test binary",
            in_b("cargo test --workspace --no-run"),
            None,
        ),
        arm(
            "one package and one test target is one binary",
            in_b("(cd crates && cargo +stable test -p x --test y -- --exact z) || true"),
            None,
        ),
        arm(
            "two test targets of one package",
            in_b("cargo test -p x --test y --test z"),
            Some(FAST),
        ),
        arm(
            "a package with no target named, through the guarded wrapper and env",
            in_b("_runci_guarded_test \"B x\" env A=1 cargo test -p x"),
            Some(FAST),
        ),
        arm(
            "the target wz_test_args writes is one target",
            in_b("_runci_guarded_test \"B x\" cargo test -p x \"${WZ_TEST_ARGS[@]}\" -- --ignored"),
            None,
        ),
        arm(
            "--no-fail-fast after -- is the binaries' argument, not cargo's",
            in_b("cargo test --workspace -- --no-fail-fast"),
            Some(FAST),
        ),
        arm(
            "a test inside a quoted command substitution",
            in_b("out=\"$(cargo test --workspace 2>&1)\" || true"),
            Some(FAST),
        ),
        arm(
            "cargo test in a string, a comment or a redirection is no command",
            in_b("echo \"run cargo test --workspace\" >&2\n    # cargo test --workspace\n    cargo check -p x 2>&1 | tail"),
            None,
        ),
        arm(
            "a RETURN trap in a leg's function",
            clean.replace(
                "    _runci_legs_open A || return 1\n",
                "    _a_build() {\n        trap \"rm -f '$f'\" RETURN\n    }\n    _runci_legs_open A || return 1\n",
            ),
            Some("a `RETURN` trap"),
        ),
        arm(
            "a RETURN trap among other signals, continued onto a second line",
            in_b("trap 'rm -f x' \\\n        EXIT RETURN"),
            Some("a `RETURN` trap"),
        ),
        arm(
            "a reset, an EXIT trap and a comment that names the trap pass",
            in_b("# not a trap \"x\" RETURN\n    trap - RETURN\n    ( trap 'echo $BASHPID' EXIT; true )"),
            None,
        ),
        arm(
            "a ledger lane that closes early on a missing need",
            clean.replacen(
                "    _runci_leg two -- ",
                "    if [[ ! -x tool ]]; then\n        _runci_legs_close\n        return\n    fi\n    \
                 _runci_leg two -- ",
                1,
            ),
            Some("closes its leg ledger before its last line"),
        ),
        arm(
            "a need checked by a leg the legs after it lean on",
            clean.replacen(
                "    _runci_leg two -- ",
                "    _runci_leg tool -- _a_tool\n    _runci_leg two --after tool -- ",
                1,
            ),
            None,
        ),
        arm(
            "a loop of cargo checks that stops at its first red",
            in_b(
                "for f in a b; do\n        if ! (cd crates && cargo build -p x --features \"$f\"); \
                 then\n            return 1\n        fi\n    done",
            ),
            Some("a loop of checks that stops at its first red"),
        ),
        arm(
            "a one-line loop of checks that stops at its first red",
            in_b("for f in a b; do cargo build -p x --features \"$f\" || return 1; done"),
            Some("a loop of checks that stops at its first red"),
        ),
        arm(
            "a loop of checks that runs past a red",
            in_b(
                "for f in a b; do\n        (cd crates && cargo build -p x --features \"$f\") || \
                 fail=1\n    done",
            ),
            None,
        ),
        arm(
            "a loop that stops on a step that is no check",
            in_b("for t in a b; do\n        command -v \"$t\" >/dev/null || return 1\n    done"),
            None,
        ),
        arm(
            "a ledger with no leg",
            fixture(
                "layer_a() {\n    _runci_legs_open A || return 1\n    _runci_legs_close\n}\n",
                STOPPER,
                DISPATCH_TABLE,
            ),
            Some("declares no leg"),
        ),
        arm(
            "run_layer that does not settle the ledger",
            clean.replace("_runci_legs_settle \"$name\" 0 || return 1", "true"),
            Some("does not settle the leg ledger"),
        ),
        arm(
            "the ledger's entry point missing",
            clean.replace("_runci_leg() {\n    :\n}\n", ""),
            Some("`_runci_leg()` is not defined"),
        ),
        arm(
            "a dispatched lane that is not defined",
            format!("{clean}run_layer C layer_c || overall=1\n"),
            Some("`layer_c` is dispatched and not defined"),
        ),
        arm(
            "an empty dispatch table (population zero)",
            fixture(LEDGER, STOPPER, ""),
            Some("has no population"),
        ),
        arm(
            "no ledger lane at all (population zero)",
            fixture("layer_a() {\n    true\n}\n", STOPPER, DISPATCH_TABLE),
            Some("no dispatched lane opens"),
        ),
    ]
}

/// Whether an arm behaves as claimed, and what it found.
fn behaves(arm: &Arm) -> (bool, Vec<String>) {
    let (findings, _) = grade(&arm.text);
    let ok = match arm.needle {
        None => findings.is_empty(),
        Some(needle) => findings.iter().any(|f| f.contains(needle)),
    };
    (ok, findings)
}

fn selftest() -> Report {
    let mut report = Report::default();
    let (mut ran, mut bad) = (0, 0);
    for arm in arms() {
        ran += 1;
        let (ok, findings) = behaves(&arm);
        report.out(format!(
            "  {}  {}",
            if ok { "ok " } else { "BAD" },
            arm.label
        ));
        if !ok {
            let want = arm.needle.map_or("no finding".to_string(), py_str);
            report.out(format!(
                "        want {want}; got {}",
                py_str_list(&findings)
            ));
            bad += 1;
        }
    }
    report.out(format!(
        "runci-leg-ledger selftest: {}/{ran} arm(s) behaved as claimed",
        ran - bad
    ));
    report.code = u8::from(bad > 0);
    report
}

/// The gate.
pub struct RunciLegLedgerGate;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &RunciLegLedgerGate;

impl Gate for RunciLegLedgerGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify runci_leg_ledger_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check_with(corpus, cx.root()),
            Err(e) => Report::refused(format!(
                "  runci-leg-ledger: FAIL -- cannot read {}: {e}",
                cx.root().join(RUN_CI).display()
            )),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--check" => self.check(cx),
            [one] if one == "--selftest" => selftest(),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err("usage: wz-verify runci_leg_ledger_gate --check | --selftest");
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_selftest_arm_behaves_as_claimed() {
        let all = arms();
        assert_eq!(all.len(), 63);
        for arm in &all {
            let (ok, findings) = behaves(arm);
            assert!(ok, "{}: {findings:?}", arm.label);
        }
        let report = selftest();
        assert_eq!(report.code, 0);
        assert!(report
            .stdout
            .ends_with("runci-leg-ledger selftest: 63/63 arm(s) behaved as claimed\n"));
        assert!(report.stdout.starts_with(
            "  ok   a clean ledger lane and a one-gate stopper pass\n  ok   the open names"
        ));
    }

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "runci_leg_ledger_gate");
    }

    #[test]
    fn the_clean_fixture_counts_its_lanes_and_legs() {
        let (findings, summary) = grade(&fixture(LEDGER, STOPPER, DISPATCH_TABLE));
        assert_eq!(findings, Vec::<String>::new());
        assert_eq!(
            summary,
            "2 lane(s), 1 on the leg ledger with 6 leg(s); every `cargo test` runs past a red \
             binary"
        );
    }

    #[test]
    fn a_leg_line_is_read_word_by_word() {
        let leg = parse_leg("_runci_leg a --after b,c -- python3 scripts/lib/m.py --check");
        assert_eq!((leg.name.as_str(), leg.problem), ("a", ""));
        assert_eq!(leg.deps, vec!["b", "c"]);
        assert_eq!(gate_module(&leg.cmd).as_deref(), Some("m"));
        let ported = parse_leg("_runci_leg a -- bash scripts/wz-verify.sh m --check");
        assert_eq!(gate_module(&ported.cmd).as_deref(), Some("m"));
        for cmd in [
            "_runci_leg a -- bash scripts/wz-verify.sh",
            "_runci_leg a -- bash scripts/other.sh m",
            "_runci_leg a -- bash scripts/wz-verify.sh m.py",
        ] {
            assert_eq!(gate_module(&parse_leg(cmd).cmd), None, "{cmd}");
        }
        assert_eq!(parse_leg("_runci_leg").problem, "names no leg");
        assert_eq!(
            parse_leg("_runci_leg a --after").problem,
            "`--after` names no leg"
        );
        assert_eq!(
            parse_leg("_runci_leg a --after --").problem,
            "`--after` names no leg"
        );
        assert_eq!(
            logical(&[
                (1, "  a \\".to_string()),
                (2, "   b".to_string()),
                (3, "  # c".to_string()),
                (4, "   ".to_string()),
                (5, "d \\".to_string()),
            ]),
            vec![(1, "  a  b".to_string()), (5, "d ".to_string())]
        );
    }

    #[test]
    fn the_tree_is_reported_on_its_streams() {
        let root = Path::new("/nonexistent");
        let missing = check_with(&Corpus::in_memory(Vec::<(&str, &str)>::new()), root);
        assert_eq!(missing.code, 1);
        assert_eq!(
            missing.stderr,
            "  runci-leg-ledger: FAIL -- cannot read /nonexistent/scripts/run-ci.sh: [Errno 2] No \
             such file or directory: '/nonexistent/scripts/run-ci.sh'\n"
        );
        let text = fixture(LEDGER, STOPPER, DISPATCH_TABLE);
        let report = check_with(&Corpus::in_memory([(RUN_CI, text.as_str())]), root);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "  runci-leg-ledger: OK (2 lane(s), 1 on the leg ledger with 6 leg(s); every `cargo \
             test` runs past a red binary)\n"
        );
    }

    #[test]
    fn a_lane_that_stops_between_checks_is_refused() {
        let root = Path::new("/nonexistent");
        let text = fixture(LEDGER, STOPPER, DISPATCH_TABLE).replace(
            "    python3 scripts/lib/three.py || return 1\n",
            "    python3 scripts/lib/three.py || return 1\n    (cd crates && cargo build -p x) || return 1\n",
        );
        let at = 1 + text
            .split('\n')
            .position(|l| l.contains("cargo build -p x"))
            .unwrap();
        let report = check_with(&Corpus::in_memory([(RUN_CI, text.as_str())]), root);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        assert_eq!(
            report.stderr,
            format!(
                "  runci-leg-ledger: FAIL -- Layer B stops between two or more checks off the leg \
                 ledger (line {at}, three); the first red hides the rest, so put the lane on the \
                 ledger\n"
            )
        );
    }

    #[test]
    fn every_fail_fast_test_is_refused_by_its_line() {
        let root = Path::new("/nonexistent");
        let base = fixture(LEDGER, STOPPER, DISPATCH_TABLE);
        let text = format!("{base}cargo test --workspace\ncargo test -p x --test y --test z\n");
        let report = check_with(&Corpus::in_memory([(RUN_CI, text.as_str())]), root);
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        let lines = text.split('\n').count();
        let finding = |n: usize, cmd: &str| {
            format!(
                "  runci-leg-ledger: FAIL -- line {n}: `{cmd}` can run more than one test binary \
                 with no `--no-fail-fast`; the first red binary hides the rest, so add \
                 `--no-fail-fast` or name one target\n"
            )
        };
        assert_eq!(
            report.stderr,
            format!(
                "{}{}",
                finding(lines - 2, "cargo test --workspace"),
                finding(lines - 1, "cargo test -p x --test y --test z")
            )
        );
        // The same two commands, each running past a red binary, pass.
        let control = format!(
            "{base}cargo test --workspace --no-fail-fast\n\
             cargo test -p x --test y --test z --no-fail-fast\n"
        );
        let report = check_with(&Corpus::in_memory([(RUN_CI, control.as_str())]), root);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
    }

    #[test]
    fn a_line_is_read_command_by_command() {
        let words = |line: &str| simple_commands(line);
        assert_eq!(
            words("x=\"$(cd a && cargo test -p b 2>&1)\" || return 1"),
            vec![
                vec!["x=\"".to_string()],
                vec!["cd".to_string(), "a".to_string()],
                vec![
                    "cargo".to_string(),
                    "test".to_string(),
                    "-p".to_string(),
                    "b".to_string(),
                    "2>&1".to_string()
                ],
                vec!["\"".to_string()],
                vec!["return".to_string(), "1".to_string()],
            ]
        );
        assert_eq!(words("echo 'a; cargo test' >&2").len(), 1);
        let cmd: Vec<String> = [
            "_runci_guarded_test",
            "\"L\"",
            "env",
            "A=1",
            "cargo",
            "test",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(command_words(&cmd), &cmd[4..]);
        let (sub, args) = cargo_subcommand(&cmd[4..]).unwrap();
        assert_eq!((sub, args.len()), ("test", 0));
    }

    #[test]
    fn the_argv_must_be_one_mode_alone() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [vec![], vec!["--check", "--selftest"], vec!["--chec"]] {
            let argv: Vec<String> = argv.into_iter().map(str::to_string).collect();
            let report = RunciLegLedgerGate.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify runci_leg_ledger_gate --check | --selftest\n"
            );
        }
        let selftest = RunciLegLedgerGate.main(&cx, &["--selftest".to_string()]);
        assert_eq!(selftest.code, 0);
        let check = RunciLegLedgerGate.main(&cx, &["--check".to_string()]);
        assert_eq!(check.code, 1);
        assert!(check.stderr.starts_with(
            "  runci-leg-ledger: FAIL -- cannot read /nonexistent/scripts/run-ci.sh: "
        ));
    }
}
