// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `shell-call-defined-gate`: a function a shell script calls is defined by that script or by a file
//! sourced with it.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! shell_call_defined_gate`, and the commit hook and the check before a landing ask of what a change
//! moves ([`Gate::change`]). It has no script: it was written here.
//!
//! # Why
//!
//! Bash looks a command up when it reaches it, so a call whose definition was deleted reads as any
//! other command until a lane runs that line, and ends there with 127. A commit took the
//! definition of `wz_library_leaves_nothing` out of `scripts/lib/wz-builds.sh` and left its six
//! calls: every C library build of every lane failed, and no static check said so (2026-12-12).
//!
//! # The rule
//!
//! The scripts are the tree's `*.sh` and its git hooks, each read by `wz_corpus::shell::shell_calls`.
//! A script no other sources is the root of a bundle: itself and the files it sources, followed. A
//! library is judged in the bundle of each root that sources it, so it may call what its caller
//! defines, and every bundle must hold what it calls. The order of the definitions and the
//! conditions they stand under are not read. A finding is:
//!
//! 1. a call of a function no file of a bundle defines. Its word is a function's when it has an
//!    underscore, as the prefixes of this repository's have, or when some script of the tree defines
//!    it, and it is no program of `PROGRAMS`. The words read are a command's first, the function a
//!    `trap` names, the lane's of a `run_layer`, and the first after the `--` of a call of a
//!    function, which runs the rest (`_runci_leg <name> -- <command>`);
//! 2. a script of the tree sourced by a path no file has;
//! 3. a script `shell_calls` cannot split, whose calls nobody then judges;
//! 4. a row of `PROGRAMS` no script runs.
//!
//! A word computed at run time, a heredoc's body and a string handed to another shell are not seen.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use regex::Regex;
use wz_corpus::shell::{shell_calls, ShellCall};
use wz_corpus::Corpus;

use crate::gate::{Context, Found, Gate, Moved, Origin, Reads, Report};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5): every
/// script of the tree, and any file one of them sources.
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// What a run of the selftest alone reads: its fixtures are texts in memory.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &[],
    env: &[],
    outside: &[],
};

const HOOKS: &str = ".githooks/";
/// Where a script named by a path from the checkout's root lives.
const SCRIPTS: &str = "scripts/";
/// How many lines of one file, and how many roots, a finding names.
const SHOWN: usize = 6;

/// Programs whose word reads as a function's, and what each is: its name has an underscore, or some
/// script defines a function of that name to stand before it or for it.
pub const PROGRAMS: &[(&str, &str)] = &[
    (
        "callgrind_annotate",
        "valgrind's reader of a callgrind profile",
    ),
    (
        "cargo",
        "run-ci.sh stands a function before it, which runs it",
    ),
    (
        "python3",
        "guarded-test.sh stands python in for it where a machine has no python3",
    ),
];

static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*$").expect("a name's form"));

/// A file a script sources.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Sourced {
    /// This file of the tree.
    File(String),
    /// A script of the tree, by this path, which no file has.
    Absent { path: String, line: usize },
    /// A file made at run time or of the machine, or a path the reader cannot tell.
    Elsewhere,
}

/// What a script defines, calls and sources.
#[derive(Debug, Default)]
struct Script {
    defines: BTreeSet<String>,
    /// The words that may name a function, each with the lines it is called on.
    calls: BTreeMap<String, Vec<usize>>,
    sources: Vec<Sourced>,
    /// Why it cannot be split.
    unread: Option<String>,
}

/// Whether `path` is a shell script by its name: what a change must move to be asked.
fn is_script(path: &str) -> bool {
    path.ends_with(".sh") || path.starts_with(HOOKS)
}

/// `path` with its `.` and `..` taken out; None when it leaves the tree.
fn normal(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

/// The index after the last expansion of `word`, 0 when it has none.
fn expanded_to(word: &str) -> usize {
    let bytes = word.as_bytes();
    let (mut i, mut end) = (0, 0);
    while i < bytes.len() {
        if bytes[i] != b'$' {
            i += 1;
            continue;
        }
        let pair = match bytes.get(i + 1) {
            Some(b'(') => Some((b'(', b')')),
            Some(b'{') => Some((b'{', b'}')),
            _ => None,
        };
        i += 1;
        if let Some((open, close)) = pair {
            let mut depth = 0;
            while i < bytes.len() {
                depth += usize::from(bytes[i] == open);
                let closed = bytes[i] == close;
                depth -= usize::from(closed);
                i += 1;
                if closed && depth == 0 {
                    break;
                }
            }
        } else {
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
        }
        end = i;
    }
    end
}

/// The script the variable `name` was given last in `before`, the text up to where it is sourced,
/// where it was given one written out.
fn given_path(before: &str, name: &str) -> Option<String> {
    let form = Regex::new(&format!(
        r#"\b{name}=["']?([A-Za-z0-9_./-]+\.sh)\b"#,
        name = regex::escape(name)
    ))
    .expect("an assignment's form");
    form.captures_iter(before)
        .last()
        .map(|found| found[1].to_string())
}

/// What the script at `path` sources by the word `word`: the path after its last expansion, from the
/// root of the tree or from the script's own directory.
fn sourced(
    path: &str,
    before: &str,
    word: &str,
    line: usize,
    holds: &dyn Fn(&str) -> bool,
) -> Sourced {
    let word: String = word.chars().filter(|c| !matches!(c, '"' | '\'')).collect();
    let cut = expanded_to(&word);
    let mut rest = word[cut..].to_string();
    if cut > 0 && rest.is_empty() {
        let name = word.trim_matches(['$', '{', '}']);
        match given_path(before, name) {
            Some(given) if NAME.is_match(name) => rest = given,
            _ => return Sourced::Elsewhere,
        }
    } else if cut > 0 {
        match rest.strip_prefix('/') {
            Some(tail) => rest = tail.to_string(),
            None => return Sourced::Elsewhere,
        }
    } else if rest.starts_with(['/', '~']) {
        return Sourced::Elsewhere;
    }
    let own_dir = path.rsplit_once('/').map_or("", |(dir, _)| dir);
    let from_root = rest.trim_start_matches("../");
    let found = [
        normal(&rest),
        normal(&format!("{own_dir}/{rest}")),
        normal(from_root),
    ]
    .into_iter()
    .flatten()
    .find(|candidate| holds(candidate));
    match found {
        Some(file) => Sourced::File(file),
        None if rest.ends_with(".sh") && (cut == 0 || from_root.starts_with(SCRIPTS)) => {
            Sourced::Absent {
                path: from_root.to_string(),
                line,
            }
        }
        None => Sourced::Elsewhere,
    }
}

/// The words of `call` where a function may stand.
fn called(call: &ShellCall) -> Vec<&str> {
    let words: Vec<&str> = call.words.iter().map(String::as_str).collect();
    let mut out = vec![words[0]];
    let carried = match words[0] {
        "trap" => words.iter().skip(1).find(|word| !word.starts_with('-')),
        "run_layer" => words.get(2),
        first if first.contains('_') => words
            .iter()
            .position(|word| *word == "--")
            .and_then(|at| words.get(at + 1)),
        _ => None,
    };
    out.extend(carried);
    out.retain(|word| NAME.is_match(word));
    out
}

fn read(path: &str, text: &str, holds: &dyn Fn(&str) -> bool) -> Script {
    let split = match shell_calls(text) {
        Ok(split) => split,
        Err(why) => {
            return Script {
                unread: Some(why.0),
                ..Script::default()
            }
        }
    };
    let mut script = Script {
        defines: split.defines,
        ..Script::default()
    };
    // The calls come in the order they start, so each line is counted from the last one's.
    let (mut line, mut counted) = (1, 0);
    for call in &split.calls {
        line += text[counted..call.at].matches('\n').count();
        counted = call.at;
        if let ("source" | ".", Some(word)) = (call.words[0].as_str(), call.words.get(1)) {
            script
                .sources
                .push(sourced(path, &text[..call.at], word, line, holds));
        }
        for word in called(call) {
            script.calls.entry(word.to_string()).or_default().push(line);
        }
    }
    script
}

/// What the tree's scripts are found to be.
struct Judged {
    scripts: usize,
    roots: usize,
    /// How many calls of a function were held to the definitions of a bundle.
    calls: usize,
    /// How many sourced files are not the tree's.
    elsewhere: usize,
    findings: Vec<Found>,
}

/// The first [`SHOWN`] of `items`, and how many more there are.
fn some<T: ToString>(items: &[T]) -> String {
    let shown: Vec<String> = items.iter().take(SHOWN).map(T::to_string).collect();
    match items.len().saturating_sub(SHOWN) {
        0 => shown.join(", "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

fn judge(corpus: &Corpus, programs: &[(&str, &str)]) -> Result<Judged, String> {
    let holds = |path: &str| corpus.file(path).is_some();
    let mut scripts: BTreeMap<String, Script> = BTreeMap::new();
    let mut ahead: Vec<String> = corpus
        .entries_in(&["**/*.sh", &format!("{HOOKS}**")])
        .map(|(path, _)| path)
        .filter(|path| is_script(path))
        .cloned()
        .collect();
    while let Some(path) = ahead.pop() {
        if scripts.contains_key(&path) {
            continue;
        }
        let text = corpus.text(&path).map_err(|e| format!("{path}: {e}"))?;
        let Some(text) = text else {
            continue;
        };
        let script = read(&path, text, &holds);
        ahead.extend(script.sources.iter().filter_map(|source| match source {
            Sourced::File(file) => Some(file.clone()),
            _ => None,
        }));
        scripts.insert(path, script);
    }

    let mut findings = Vec::new();
    let mut elsewhere = 0;
    for (path, script) in &scripts {
        if let Some(why) = &script.unread {
            findings.push(Found {
                key: format!("unread {path}"),
                text: format!(
                    "`{path}` cannot be split into its commands ({why}), so what it calls is not judged"
                ),
            });
        }
        for source in &script.sources {
            match source {
                Sourced::Absent { path: file, line } => findings.push(Found {
                    key: format!("absent {path} {file}"),
                    text: format!(
                        "`{path}`:{line}: sources `{file}`, which the tree does not hold"
                    ),
                }),
                Sourced::Elsewhere => elsewhere += 1,
                Sourced::File(_) => {}
            }
        }
    }

    let bundle = |root: &str| -> BTreeSet<&str> {
        let mut held: BTreeSet<&str> = BTreeSet::new();
        let mut ahead = vec![root];
        while let Some(path) = ahead.pop() {
            let Some((path, script)) = scripts.get_key_value(path) else {
                continue;
            };
            if held.insert(path) {
                ahead.extend(script.sources.iter().filter_map(|source| match source {
                    Sourced::File(file) => Some(file.as_str()),
                    _ => None,
                }));
            }
        }
        held
    };
    // Scripts that source each other in a ring are no root's: the first of them stands for it.
    let sourced: BTreeSet<&str> = scripts
        .values()
        .flat_map(|script| &script.sources)
        .filter_map(|source| match source {
            Sourced::File(file) => Some(file.as_str()),
            _ => None,
        })
        .collect();
    let (libraries, roots): (Vec<&str>, Vec<&str>) = scripts
        .keys()
        .map(String::as_str)
        .partition(|path| sourced.contains(path));
    let mut bundles: Vec<(&str, BTreeSet<&str>)> =
        roots.into_iter().map(|root| (root, bundle(root))).collect();
    for library in libraries {
        if !bundles.iter().any(|(_, held)| held.contains(library)) {
            bundles.push((library, bundle(library)));
        }
    }

    let defined: BTreeSet<&str> = scripts
        .values()
        .flat_map(|script| &script.defines)
        .map(String::as_str)
        .collect();
    let mut calls = 0;
    let mut missing: BTreeMap<(&str, &str), Vec<&str>> = BTreeMap::new();
    for (root, held) in &bundles {
        // What a script that cannot be split defines is not known; its own finding stands for it.
        if held.iter().any(|path| scripts[*path].unread.is_some()) {
            continue;
        }
        for path in held {
            for (word, lines) in &scripts[*path].calls {
                let word = word.as_str();
                if !word.contains('_') && !defined.contains(word) {
                    continue;
                }
                if held
                    .iter()
                    .any(|other| scripts[*other].defines.contains(word))
                {
                    calls += lines.len();
                } else if programs.iter().all(|(program, _)| *program != word) {
                    missing.entry((*path, word)).or_default().push(*root);
                }
            }
        }
    }
    for ((path, word), roots) in &missing {
        let lines = some(&scripts[*path].calls[*word]);
        let roots = if roots[..] == [*path] {
            "neither it nor a file it sources defines it".to_string()
        } else {
            format!("no file sourced with it defines it, run as {}", some(roots))
        };
        findings.push(Found {
            key: format!("undefined {path} {word}"),
            text: format!(
                "`{path}`:{lines}: calls the function `{word}`, and {roots}: bash ends there with 127. \
                 Define it or take the call out; a program of this name is a row of PROGRAMS in \
                 shell_call_defined_gate.rs"
            ),
        });
    }
    for (program, _) in programs {
        if !scripts.values().any(|s| s.calls.contains_key(*program)) {
            findings.push(Found {
                key: format!("program {program}"),
                text: format!("PROGRAMS names `{program}`, which no script runs"),
            });
        }
    }
    Ok(Judged {
        scripts: scripts.len(),
        roots: bundles.len(),
        calls,
        elsewhere,
        findings,
    })
}

fn run(corpus: &Corpus, programs: &[(&str, &str)]) -> Report {
    let judged = match judge(corpus, programs) {
        Ok(judged) => judged,
        Err(why) => return Report::refused(format!("shell-call-defined-gate: FAIL -- {why}")),
    };
    if judged.calls == 0 {
        return Report::refused(
            "shell-call-defined-gate: FAIL -- no script of the tree calls a function; nothing was judged",
        );
    }
    let mut report = Report::default();
    report.out(format!(
        "shell-call-defined-gate: {} script(s) in {} bundle(s), {} call(s) of a function they define, \
         {} sourced file(s) not the tree's, {} finding(s)",
        judged.scripts,
        judged.roots,
        judged.calls,
        judged.elsewhere,
        judged.findings.len()
    ));
    for found in &judged.findings {
        report.err(format!("  - {}", found.text));
    }
    if !judged.findings.is_empty() {
        report.code = 1;
    }
    report
}

/// The selftest's tree, in which every call is defined: an entry that sources by each spelling the
/// scripts use, a library that calls what its caller defines, a hook, a lane script.
pub const FIXTURE: &[(&str, &str)] = &[
    (
        "scripts/run-ci.sh",
        concat!(
            "source \"$(dirname \"${BASH_SOURCE[0]}\")/lib/floor.sh\" 4 || exit 2\n",
            "source scripts/lib/builds.sh\n",
            "source \"$HOME/.cargo/env\"\n",
            "_leg() {\n    shift 2\n    \"$@\"\n}\n",
            "layer_a() {\n    local script=\"scripts/lib/late.sh\"\n    (source \"$script\"; late_one)\n",
            "    _leg build -- lib_build \"$x\"\n    say done\n}\n",
            "caller_name() { echo ci; }\n",
            "say() { echo \"$1\"; }\n",
            "cargo() { command cargo \"$@\"; }\n",
            "run_layer() { \"$2\"; }\n",
            "run_layer A layer_a || overall=1\n",
        ),
    ),
    (
        "scripts/build.sh",
        concat!(
            "ROOT=\"$(git rev-parse --show-toplevel)\"\n",
            "source \"$ROOT/scripts/lib/builds.sh\"\n",
            "caller_name() { echo build; }\n",
            "_gone() { rm -rf \"$work.$$\"; }\n",
            "trap _gone EXIT\n",
            "cargo build\n",
            "if ! out=\"$(lib_build all)\"; then some_program; fi\n",
        ),
    ),
    ("scripts/lib/floor.sh", "floor_holds() { :; }\nfloor_holds\n"),
    ("scripts/lib/late.sh", "late_one() { :; }\n"),
    (
        "scripts/lib/builds.sh",
        concat!(
            "here=\"$(dirname \"${BASH_SOURCE[0]}\")\"\n",
            "source \"$here/forms.sh\"\n",
            "lib_build() {\n    form_of \"$1\" | grep x\n    caller_name\n    lib_holds\n}\n",
            "lib_holds() { :; }\n",
        ),
    ),
    ("scripts/lib/forms.sh", "form_of() { :; }\n"),
    (
        ".githooks/pre-commit",
        "if ! source scripts/lib/forms.sh; then exit 1; fi\nform_of x\n",
    ),
];

/// The programs of [`FIXTURE`] whose word reads as a function's: one a script stands a function
/// before, one named as a function is.
pub const FIXTURE_PROGRAMS: &[(&str, &str)] =
    &[("cargo", "a program"), ("some_program", "a program")];

/// An edit of [`FIXTURE`] (the file, the text taken out, the text put in) and what each finding it
/// makes starts with.
type Arm = (
    &'static str,
    (&'static str, &'static str, &'static str),
    &'static [&'static str],
);

const ARMS: &[Arm] = &[
    ("CONTROL: every call is defined", ("scripts/build.sh", "", ""), &[]),
    (
        "a library's function taken out and its call left",
        ("scripts/lib/builds.sh", "lib_holds() { :; }\n", ""),
        &["`scripts/lib/builds.sh`:6: calls the function `lib_holds`, and no file sourced with it defines it, run as scripts/build.sh, scripts/run-ci.sh: "],
    ),
    (
        "a function of a file the library sources",
        ("scripts/lib/forms.sh", "form_of() { :; }\n", "true\n"),
        &[
            "`.githooks/pre-commit`:2: calls the function `form_of`, and neither it nor a file it sources defines it: ",
            "`scripts/lib/builds.sh`:4: calls the function `form_of`, ",
        ],
    ),
    (
        "what a library asks of its caller, missing from one of them",
        ("scripts/build.sh", "caller_name() { echo build; }\n", ""),
        &["`scripts/lib/builds.sh`:5: calls the function `caller_name`, and no file sourced with it defines it, run as scripts/build.sh: "],
    ),
    (
        "a function sourced by a path a variable holds",
        ("scripts/lib/late.sh", "late_one() { :; }\n", "true\n"),
        &["`scripts/run-ci.sh`:10: calls the function `late_one`, "],
    ),
    (
        "a library no longer sourced",
        ("scripts/build.sh", "source \"$ROOT/scripts/lib/builds.sh\"\n", ""),
        &["`scripts/build.sh`:6: calls the function `lib_build`, "],
    ),
    (
        "the function a leg runs after its --",
        ("scripts/run-ci.sh", "-- lib_build", "-- lib_gone"),
        &["`scripts/run-ci.sh`:11: calls the function `lib_gone`, "],
    ),
    (
        "the function a lane runs",
        ("scripts/run-ci.sh", "run_layer A layer_a", "run_layer A layer_b"),
        &["`scripts/run-ci.sh`:18: calls the function `layer_b`, "],
    ),
    (
        "the function a trap runs",
        ("scripts/build.sh", "_gone() { rm -rf \"$work.$$\"; }\n", ""),
        &["`scripts/build.sh`:4: calls the function `_gone`, "],
    ),
    (
        "a name with no prefix that another script defines",
        (
            "scripts/build.sh",
            "trap _gone EXIT\n",
            "trap _gone EXIT\nsay build\n",
        ),
        &["`scripts/build.sh`:6: calls the function `say`, "],
    ),
    (
        "a script sourced that the tree does not hold",
        ("scripts/run-ci.sh", "source scripts/lib/builds.sh\n", "source scripts/lib/builds.sh\nsource \"$ROOT/scripts/lib/gone.sh\"\n"),
        &["`scripts/run-ci.sh`:3: sources `scripts/lib/gone.sh`, which the tree does not hold"],
    ),
    (
        "a script that cannot be split, its bundles left to it",
        ("scripts/lib/forms.sh", "form_of() { :; }\n", "form_of() { :; \n"),
        &["`scripts/lib/forms.sh` cannot be split into its commands (line 1: a { is not closed)"],
    ),
    (
        "a program no script runs",
        ("scripts/build.sh", "some_program", "true"),
        &["PROGRAMS names `some_program`, which no script runs"],
    ),
];

/// [`FIXTURE`] with `old` in `path` read as `new`.
fn edited(path: &str, old: &str, new: &str) -> Corpus {
    Corpus::in_memory(FIXTURE.iter().map(|(file, text)| {
        let text = if *file == path {
            text.replacen(old, new, 1)
        } else {
            text.to_string()
        };
        (file.to_string(), text)
    }))
}

/// Each arm's name and what went wrong in it, or nothing.
fn arms() -> Vec<(&'static str, String)> {
    ARMS.iter()
        .map(|(name, (path, old, new), want)| {
            let corpus = edited(path, old, new);
            let got: Vec<String> = match judge(&corpus, FIXTURE_PROGRAMS) {
                Ok(judged) => judged.findings.into_iter().map(|f| f.text).collect(),
                Err(why) => vec![why],
            };
            let holds =
                got.len() == want.len() && got.iter().zip(*want).all(|(g, w)| g.starts_with(w));
            let wrong = if holds {
                String::new()
            } else {
                format!("got {got:#?}, want {want:#?}")
            };
            (*name, wrong)
        })
        .collect()
}

fn selftest() -> Report {
    let mut report = Report::default();
    let arms = arms();
    for (name, wrong) in &arms {
        if wrong.is_empty() {
            report.out(format!("  [ok] {name}"));
        } else {
            report.err(format!("  [FAIL] {name}: {wrong}"));
            report.code = 1;
        }
    }
    report.out(format!(
        "shell-call-defined-gate selftest: {}/{} arm(s) pass",
        arms.iter().filter(|(_, wrong)| wrong.is_empty()).count(),
        arms.len()
    ));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &ShellCallDefinedGate;

/// The gate.
pub struct ShellCallDefinedGate;

impl Gate for ShellCallDefinedGate {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify shell_call_defined_gate")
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
            Ok(corpus) => run(corpus, PROGRAMS),
            Err(e) => Report::refused(format!("shell-call-defined-gate: FAIL -- {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    /// Asked where the change moves a script, one it removes too, and of every bundle: a
    /// definition taken out of one file is missed by the calls of another, which did not move.
    fn change(&self, tree: &Corpus, moved: &Moved) -> Option<Result<Vec<Found>, String>> {
        moved
            .paths
            .iter()
            .any(|path| is_script(path))
            .then(|| judge(tree, PROGRAMS).map(|judged| judged.findings))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::change;

    #[test]
    fn shell_call_defined_gate_is_wired_under_its_own_name() {
        assert!(GATE.wired());
        assert_eq!(GATE.name(), "shell_call_defined_gate");
    }

    #[test]
    fn shell_call_defined_gate_arms_hold() {
        // Red when an arm's edit finds another thing than it names, or finds nothing.
        let wrong: Vec<(&str, String)> = arms()
            .into_iter()
            .filter(|(_, wrong)| !wrong.is_empty())
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
        assert_eq!(selftest().code, 0);
    }

    #[test]
    fn shell_call_defined_gate_counts_what_it_judged() {
        let report = run(&edited("", "", ""), FIXTURE_PROGRAMS);
        assert_eq!(
            (report.code, report.stdout.as_str(), report.stderr.as_str()),
            (
                0,
                "shell-call-defined-gate: 7 script(s) in 3 bundle(s), 16 call(s) of a function they \
                 define, 1 sourced file(s) not the tree's, 0 finding(s)\n",
                ""
            )
        );
        // Red when a tree whose scripts were not found passes.
        let none = run(&Corpus::in_memory([("docs/a.md", "x")]), &[]);
        assert_eq!(none.code, 1);
    }

    #[test]
    fn shell_call_defined_gate_reads_each_spelling_of_a_sourced_path() {
        let holds = |path: &str| path == "scripts/lib/a.sh" || path == "scripts/a.pins";
        let of = |word: &str| {
            sourced(
                "scripts/lib/b.sh",
                "f=scripts/lib/other.sh\nf=\"scripts/lib/a.sh\"\n",
                word,
                1,
                &holds,
            )
        };
        let file = Sourced::File("scripts/lib/a.sh".into());
        for word in [
            "scripts/lib/a.sh",
            "\"$ROOT/scripts/lib/a.sh\"",
            "\"${ROOT}/scripts/lib/a.sh\"",
            "\"$here/a.sh\"",
            "\"$(dirname \"${BASH_SOURCE[0]}\")/a.sh\"",
            "\"$(cd \"$(dirname \"$0\")\" && pwd)/../lib/a.sh\"",
            "\"$PWD/../scripts/lib/a.sh\"",
            "\"$f\"",
            "\"${f}\"",
        ] {
            assert_eq!(of(word), file, "{word}");
        }
        // Above, red when the first path a variable is given stands for the last one given before.
        assert_eq!(
            of("\"$ROOT/scripts/a.pins\""),
            Sourced::File("scripts/a.pins".into())
        );
        for word in [
            "\"$1\"",
            "\"$venv/bin/activate\"",
            "/etc/profile.sh",
            "~/x.sh",
            "\"$work/made.sh\"",
            "\"$a$b.sh\"",
        ] {
            assert_eq!(of(word), Sourced::Elsewhere, "{word}");
        }
        for word in ["scripts/lib/c.sh", "\"$ROOT/scripts/lib/c.sh\""] {
            let absent = Sourced::Absent {
                path: "scripts/lib/c.sh".into(),
                line: 1,
            };
            assert_eq!(of(word), absent, "{word}");
        }
    }

    /// The scripts of this repository with `edit` made to the text of each.
    fn this_repository(edit: impl Fn(&str, &str) -> String) -> Corpus {
        let cx = Context::new(crate::gate::this_repository());
        let corpus = cx.corpus().expect("this repository");
        Corpus::in_memory(corpus.files().iter().filter_map(|file| {
            let path = file.path();
            (path.starts_with(SCRIPTS) || is_script(path)).then(|| {
                let text = file.text().unwrap_or_default();
                (path.to_string(), edit(path, text))
            })
        }))
    }

    #[test]
    fn shell_call_defined_gate_misses_a_definition_taken_out_of_this_repository() {
        let whole = judge(&this_repository(|_, text| text.to_string()), PROGRAMS).expect("judged");
        let texts: Vec<&str> = whole.findings.iter().map(|f| f.text.as_str()).collect();
        assert_eq!(texts, Vec::<&str>::new());
        for (from, name, caller) in [
            (
                "scripts/lib/wz-builds.sh",
                "wz_library_leaves_nothing",
                "scripts/lib/wz-builds.sh",
            ),
            (
                "scripts/lib/lane-forms.sh",
                "_runci_form_of",
                "scripts/lib/wz-builds.sh",
            ),
            (
                "scripts/lib/sce-codegen-oracle.sh",
                "sce_codegen_ensure",
                "scripts/run-ci.sh",
            ),
        ] {
            let head = format!("\n{name}() {{");
            let cut = this_repository(|path, text| {
                if path == from {
                    assert!(text.contains(&head), "{from} defines {name}");
                    text.replace(&head, "\nnot_this_one() {")
                } else {
                    text.to_string()
                }
            });
            let found = judge(&cut, PROGRAMS).expect("judged").findings;
            // Red when a definition is taken out of a file the lanes source and nothing is said.
            assert!(
                found
                    .iter()
                    .any(|f| f.key == format!("undefined {caller} {name}")),
                "{name}: {found:?}"
            );
        }
    }

    #[test]
    fn change_refuses_a_function_deleted_with_its_calls_left() {
        let (fx, _) = change::repository();
        let library = "lib_open() { :; }\nlib_holds() { lib_open; }\n";
        let before = fx.commit(
            &[
                ("scripts/lib/library.sh", Some(library)),
                (
                    "scripts/lane.sh",
                    Some("source scripts/lib/library.sh\nlib_holds\n"),
                ),
            ],
            &[],
        );
        let after = fx.commit(
            &[("scripts/lib/library.sh", Some("lib_open() { :; }\n"))],
            &[],
        );
        // Red when only the moved file's calls are held: the call is in the one that did not move.
        let report = change::judged(GATE, &fx, &after, &[&before]);
        assert_eq!(report.code, 1, "{}", report.stdout);
        let said = change::untimed(&report.stderr);
        assert_eq!(
            said[0],
            "change: shell_call_defined_gate: FAIL -- 1 finding(s) no parent of this change has"
        );
        assert!(
            said[1].starts_with("  - `scripts/lane.sh`:2: calls the function `lib_holds`, "),
            "{said:?}"
        );
        // Red when the call a parent holds is laid on an edit that only moves its line.
        let lane = "source scripts/lib/library.sh\ntrue\nlib_holds\n";
        let next = fx.commit(&[("scripts/lane.sh", Some(lane))], &[]);
        assert_eq!(change::judged(GATE, &fx, &next, &[&after]).code, 0);
        // Red when a script taken away with the definitions in it is no subject.
        let gone = fx.commit(&[("scripts/lib/library.sh", None)], &[]);
        let report = change::judged(GATE, &fx, &gone, &[&before]);
        assert!(
            report
                .stderr
                .contains("sources `scripts/lib/library.sh`, which the tree does not hold"),
            "{}",
            report.stderr
        );
    }
}
