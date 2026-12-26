// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `build-evidence`: a build the tree's scripts run must not have its output thrown away, piped
//! into `grep -q`, or shown only as a `tail`.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! build_evidence_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. With no argument (as `run-ci.sh`
//! and the push hook run it) it runs its selftest and then holds the tree; with `--selftest`
//! anywhere in its arguments it runs the selftest alone. Every other argument is ignored, as the
//! script read `sys.argv`.
//!
//! # The rule
//!
//! A build the tree's shell scripts and hooks run must not throw its evidence away. Three arms: a
//! build line must not send both streams to `/dev/null`; a build must not be piped into `grep -q`,
//! which keeps nothing and races its upstream's SIGPIPE under `pipefail`; and a failure path must
//! not show only a `tail` of what a build wrote (a file a build line redirected into, or a variable
//! its output was captured into), since the cause can sit above the window: it sources
//! `scripts/lib/build-evidence.sh` and calls `wz_build_evidence`. The files are every tracked shell
//! script and every hook. A build is `cargo` build, test, run, check, clippy, doc or nextest (and
//! `cargo` with an array subcommand), `west`, `cmake --build`, `make`, `ninja`, a remote `bx ...
//! --`, or a script that itself runs one, derived to a fixed point; a version or help probe and
//! `command -v` are not builds. Lines are logical, joined at a trailing backslash, `|`, `&&` or
//! `||`, and a message or plain assignment is not read for a build. Every other discarded stream
//! (probes, selftests run on bad input) is out of the rule on purpose, which keeps it without an
//! exemption table.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `*.sh` files and the files under `.githooks/`, not `git
//!    ls-files`: a file git does not ignore and nobody has added yet is read too. A tree with no
//!    such file reads the same.
//! 2. The selftest's helper arm runs `bash` as the script does, on the corpus's
//!    `scripts/lib/build-evidence.sh` written to a temporary file (the path `bash` is handed when
//!    the corpus has none is the tree's, so the failure reads the same). Its control window is
//!    the last three lines computed here, not a run of `tail`.
//! 3. Where the script dies on a failed `assert`, it prints a traceback and exits 1; the port
//!    prints the traceback's last line (`AssertionError: <message>`) on stderr and exits 1.
//! 4. A tree the corpus cannot be read from is refused, after the selftest, with
//!    `build-evidence: FAIL -- the population of shell scripts is unknown: <the corpus's error>`
//!    on stderr and exit 1, where the script names the exit of `git ls-files`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};
use wz_corpus::scratch::TempDir;
use wz_corpus::{Corpus, Read, Tracer};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[
        "the bash that sources the build-evidence helper",
        "the location of the tree",
    ],
};

/// What a run of the selftest alone reads (`Gate::selftest_reads`), as its run over this
/// repository traces it.
pub const SELFTEST_READS: Reads = Reads {
    graph: false,
    paths: &["scripts/lib/build-evidence.sh"],
    env: &[],
    outside: &[
        "the bash that sources the build-evidence helper",
        "the location of the tree",
    ],
};

pub const HELPER: &str = "scripts/lib/build-evidence.sh";

/// The build tools, spelled as commands.
static BUILD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"\bwest"?\s+(?!-)[a-z][a-z-]*"#,
            r"|\bcargo\s+(?:\+\S+\s+)?(?:build|test|run|check|clippy|doc|nextest)\b",
            r#"|\bcargo\s+"\$\{?[A-Za-z_][A-Za-z0-9_]*\[@\]\}?""#,
            r"|\bscripts/build-[a-z-]+\.sh\b",
            r"|\bcmake\s+--build",
            r"|(?:^|[\s;&|(])(?:make|ninja)(?=\s|$)",
            r"|(?:^|[\s;&|(/])bx\s+(?:[^|;&]*\s)?--(?=\s|$)",
        ),
        pyre::NONE,
    )
});
/// A segment that only asks whether a tool is there, or what version it is.
static PROBE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"--version\b|--help\b|\bcommand\s+-v\b", pyre::NONE));
/// A segment that only says something, or only sets a variable to one word.
static MESSAGE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r"^\s*(?:(?:then|else|do|!)\s+)*(?:echo|printf)\b",
            r"|^\s*(?:local\s+|export\s+|readonly\s+)?[A-Za-z_][A-Za-z0-9_]*=",
            r#"(?:"[^"]*"|'[^']*'|[^\s"'()]*)\s*$"#,
        ),
        pyre::NONE,
    )
});
/// Running a script by path, not sourcing it.
static SOURCED_BEFORE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"(?:^|[\s;&|(])(?:source|\.)\s+"?[^\s"]*$"#, pyre::NONE));
static DISCARD: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r">\s*/dev/null\s+2>&1|2>&1\s*>\s*/dev/null|&>\s*/dev/null",
        pyre::NONE,
    )
});
/// A pipe whose reader keeps nothing: `| grep -q` and its spellings.
static PIPED_GREP_Q: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\|\s*grep\s+-[A-Za-z]*q", pyre::NONE));
const WORD: &str = r#"("[^"]*"|'[^']*'|[^\s;&|()<>]+)"#;
/// A file a command writes: `>`, `>>`, `2>`, `&>`.
static REDIRECT: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        &format!(r"(?:^|[^<>&0-9])(?:[0-9]|&)?>>?\s*(?!&){WORD}"),
        pyre::NONE,
    )
});
static TEE: LazyLock<Re> =
    LazyLock::new(|| Re::new(&format!(r"\btee\s+(?:-a\s+)?{WORD}"), pyre::NONE));
/// A variable a command's output is captured into.
static CAPTURE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"\b([A-Za-z_][A-Za-z0-9_]*)="?\$\("#, pyre::NONE));
static TAIL_ARGS: LazyLock<Re> = LazyLock::new(|| Re::new(r"\btail\b([^|;&<>]*)", pyre::NONE));
/// A variable's text handed to `tail` through a pipe.
static TAIL_PIPED: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"(?:\bprintf\s+(?:'[^']*'|"[^"]*")|\becho(?:\s+-[neE]+)?|\bcat)\s+"#,
            r#""?\$\{?([A-Za-z_][A-Za-z0-9_]*)\}?"?\s*\|\s*tail\b"#,
        ),
        pyre::NONE,
    )
});
/// A variable's text handed to `tail` as a here-string.
static TAIL_HERE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r#"\btail\b[^|;&]*<<<\s*"?\$\{?([A-Za-z_][A-Za-z0-9_]*)"#,
        pyre::NONE,
    )
});

// ── reading a script ────────────────────────────────────────────────────────

/// `(first physical line, text)` with continuations joined: a line ending in `\`, `|`, `&&` or
/// `||` goes on, a comment line never does.
fn logical_lines<S: AsRef<str>>(lines: &[S]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut buf: Vec<String> = Vec::new();
    let mut start = 0;
    for (i, line) in lines.iter().enumerate() {
        let line = line.as_ref();
        if buf.is_empty() {
            start = i;
        }
        let stripped = py::rstrip(line);
        if !py::lstrip(stripped).starts_with('#') {
            if let Some(head) = stripped.strip_suffix('\\') {
                buf.push(head.to_string());
                continue;
            }
            if stripped.ends_with('|') || stripped.ends_with("&&") {
                buf.push(stripped.to_string());
                continue;
            }
        }
        buf.push(line.to_string());
        out.push((start, buf.join(" ")));
        buf.clear();
    }
    if !buf.is_empty() {
        out.push((start, buf.join(" ")));
    }
    out
}

/// The logical lines that are not comments.
fn commands<S: AsRef<str>>(lines: &[S]) -> Vec<(usize, String)> {
    logical_lines(lines)
        .into_iter()
        .filter(|(_, text)| !py::lstrip(text).starts_with('#'))
        .collect()
}

/// One command list split on `&&`, `||` and `;`, as `re.split` splits it.
fn segments(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let (mut out, mut start, mut i) = (Vec::new(), 0, 0);
    while i < bytes.len() {
        let pair = &bytes[i..(i + 2).min(bytes.len())];
        if pair == b"&&" || pair == b"||" {
            out.push(&text[start..i]);
            i += 2;
            start = i;
        } else if bytes[i] == b';' {
            out.push(&text[start..i]);
            i += 1;
            start = i;
        } else {
            i += 1;
        }
    }
    out.push(&text[start..]);
    out
}

/// A run of any of the build wrappers (tracked paths), however its path is rooted.
struct Wrappers {
    names: Vec<String>,
    pattern: Re,
}

fn wrapper_pattern(wrappers: &BTreeSet<String>) -> Option<Wrappers> {
    if wrappers.is_empty() {
        return None;
    }
    let names: Vec<String> = wrappers.iter().cloned().collect();
    let alternatives: Vec<String> = names.iter().map(|w| pyre::escape(w)).collect();
    let pattern = Re::new(
        &format!(
            r"(?<![A-Za-z0-9_.-])(?:{})(?![A-Za-z0-9_.-])",
            alternatives.join("|")
        ),
        pyre::NONE,
    );
    Some(Wrappers { names, pattern })
}

/// Where the build this segment runs starts, or none: a probe, a message and a literal
/// assignment run none, and a wrapper that is sourced defines functions and runs none either.
fn is_build(segment: &str, wrappers: Option<&Wrappers>) -> Option<usize> {
    if PROBE.is_match(segment) || (MESSAGE.is_match(segment) && !segment.contains("$(")) {
        return None;
    }
    if let Some(found) = BUILD.search(segment) {
        return Some(found.start());
    }
    let wrappers = wrappers?;
    // A segment naming no wrapper holds no run of one; the pattern is the expensive half.
    if !wrappers
        .names
        .iter()
        .any(|name| segment.contains(name.as_str()))
    {
        return None;
    }
    wrappers
        .pattern
        .finditer(segment)
        .iter()
        .find(|m| !SOURCED_BEFORE.is_match(&segment[..m.start()]))
        .map(|m| m.start())
}

/// The tracked scripts that run a build, to a fixed point. Only `*.sh` files can be run by path.
fn derive_wrappers(texts: &BTreeMap<String, Vec<String>>) -> BTreeSet<String> {
    let cmds: Vec<(&String, Vec<String>)> = texts
        .iter()
        .filter(|(path, _)| path.ends_with(".sh"))
        .map(|(path, lines)| {
            let segs = commands(lines)
                .iter()
                .flat_map(|(_, text)| segments(text).into_iter().map(str::to_string))
                .collect();
            (path, segs)
        })
        .collect();
    let mut wrappers = BTreeSet::new();
    let mut changed = true;
    while changed {
        changed = false;
        let pattern = wrapper_pattern(&wrappers);
        for (path, segs) in &cmds {
            if wrappers.contains(*path) {
                continue;
            }
            if segs
                .iter()
                .any(|seg| is_build(seg, pattern.as_ref()).is_some())
            {
                wrappers.insert((*path).clone());
                changed = true;
            }
        }
    }
    wrappers
}

fn unquote(word: &str) -> &str {
    py::strip_chars(word, "\"'")
}

/// The files and variables a build in this script writes its output into.
fn build_outputs<S: AsRef<str>>(
    lines: &[S],
    wrappers: Option<&Wrappers>,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let (mut files, mut variables) = (BTreeSet::new(), BTreeSet::new());
    for (_, text) in commands(lines) {
        if !segments(&text)
            .iter()
            .any(|seg| is_build(seg, wrappers).is_some())
        {
            continue;
        }
        for m in REDIRECT.finditer(&text) {
            let word = unquote(m.g(1));
            if !word.is_empty() && word != "/dev/null" {
                files.insert(word.to_string());
            }
        }
        for m in TEE.finditer(&text) {
            files.insert(unquote(m.g(1)).to_string());
        }
        for m in CAPTURE.finditer(&text) {
            variables.insert(m.g(1).to_string());
        }
    }
    (files, variables)
}

/// The `tail`s of what a build in this script wrote.
fn tail_dumps<S: AsRef<str>>(lines: &[S], wrappers: Option<&Wrappers>) -> Vec<(usize, String)> {
    let (files, variables) = build_outputs(lines, wrappers);
    let mut found = Vec::new();
    for (at, text) in commands(lines) {
        for segment in segments(&text) {
            let mut hit = TAIL_ARGS.finditer(segment).iter().any(|m| {
                py::split_ws(m.g(1))
                    .into_iter()
                    .any(|word| files.contains(unquote(word)))
            });
            hit = hit
                || TAIL_PIPED
                    .finditer(segment)
                    .iter()
                    .any(|m| variables.contains(m.g(1)));
            hit = hit
                || TAIL_HERE
                    .finditer(segment)
                    .iter()
                    .any(|m| variables.contains(m.g(1)));
            if hit {
                found.push((at, py::strip(segment).to_string()));
            }
        }
    }
    found
}

/// The builds that send both streams to `/dev/null`.
fn discarded_builds<S: AsRef<str>>(
    lines: &[S],
    wrappers: Option<&Wrappers>,
) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (at, text) in commands(lines) {
        for segment in segments(&text) {
            if DISCARD.is_match(segment) && is_build(segment, wrappers).is_some() {
                found.push((at, py::strip(segment).to_string()));
            }
        }
    }
    found
}

/// The builds whose output is piped into `grep -q`.
fn piped_builds<S: AsRef<str>>(lines: &[S], wrappers: Option<&Wrappers>) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (at, text) in commands(lines) {
        for segment in segments(&text) {
            let (Some(build), Some(reader)) =
                (is_build(segment, wrappers), PIPED_GREP_Q.search(segment))
            else {
                continue;
            };
            if reader.start() < build {
                continue;
            }
            found.push((at, py::strip(segment).to_string()));
        }
    }
    found
}

// ── the selftest ────────────────────────────────────────────────────────────

/// `assert ok, message`: the last line of the traceback a failed one prints.
fn holds(ok: bool, message: impl FnOnce() -> String) -> Result<(), String> {
    if ok {
        Ok(())
    } else {
        Err(format!("AssertionError: {}", message()))
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

/// Every build spelling is seen discarding its output; a probe, a message and a comment are not
/// builds.
fn selftest_spellings() -> Result<(), String> {
    let flagged = [
        "    if cargo check -p wz --features \"$b\" >/dev/null 2>&1; then",
        "    if ! cargo \"${args[@]}\" -- -D warnings >/dev/null 2>&1; then",
        "    cargo +nightly clippy -p x &>/dev/null",
        "    ninja -C build >/dev/null 2>&1 || fail=1",
        "    \"$VENV/bin/west\" update >/dev/null 2>&1",
        "    bx --host pc2 -- ./run.sh &>/dev/null",
        "    \"$ROOT/scripts/build-zenohd.sh\" >/dev/null 2>&1",
        "    make -C deploy all 2>&1 >/dev/null",
        "    cargo build --release \\\n        >/dev/null 2>&1",
        "    cargo build --release &&\n        cargo test -p x >/dev/null 2>&1",
        // A comment ending in `|` does not swallow the command after it.
        "    # | a | b |\n    cargo build >/dev/null 2>&1",
    ];
    let clean = [
        "    \"$VENV/bin/west\" --version >/dev/null 2>&1",
        "    command -v ninja >/dev/null 2>&1",
        "    echo \"never make a build quiet\" >/dev/null 2>&1",
        "    then echo \"cargo build failed\" >/dev/null 2>&1",
        "    # cargo build >/dev/null 2>&1",
        "    if ! cargo build >\"$log\" 2>&1; then",
        "    cargo metadata --no-deps >/dev/null 2>&1",
    ];
    for text in flagged {
        holds(
            !discarded_builds(&split_lines(text), None).is_empty(),
            || format!("selftest: not flagged: {}", py_str(text)),
        )?;
    }
    for text in clean {
        holds(
            discarded_builds(&split_lines(text), None).is_empty(),
            || format!("selftest: flagged: {}", py_str(text)),
        )?;
    }
    Ok(())
}

/// A script that runs a build is a build, through any number of scripts; a sourced library, a
/// message and a hook are not.
fn selftest_wrappers() -> Result<(), String> {
    let texts: BTreeMap<String, Vec<String>> = [
        ("scripts/a.sh", vec!["cargo build -p x"]),
        ("scripts/b.sh", vec!["bash \"$ROOT/scripts/a.sh\" \"$@\""]),
        ("scripts/lib/d.sh", vec!["bash scripts/b.sh --all"]),
        (
            "scripts/c.sh",
            vec![
                "echo \"make sure the build ran\"",
                "source scripts/lib/d.sh",
            ],
        ),
        (
            "scripts/e.sh",
            vec![". \"$ROOT/scripts/a.sh\"", "NOTE=\"make it so\""],
        ),
        (".githooks/pre-push", vec!["bash scripts/a.sh"]),
    ]
    .into_iter()
    .map(|(path, lines)| {
        (
            path.to_string(),
            lines.into_iter().map(str::to_string).collect(),
        )
    })
    .collect();
    let got = derive_wrappers(&texts);
    let want: BTreeSet<String> = ["scripts/a.sh", "scripts/b.sh", "scripts/lib/d.sh"]
        .map(str::to_string)
        .into();
    holds(got == want, || {
        let got: Vec<&String> = got.iter().collect();
        let want: Vec<&String> = want.iter().collect();
        format!(
            "selftest: wrappers {} != {}",
            py_str_list(&got),
            py_str_list(&want)
        )
    })?;
    let pattern = wrapper_pattern(&got);
    holds(
        !discarded_builds(
            &["    bash scripts/lib/d.sh >/dev/null 2>&1"],
            pattern.as_ref(),
        )
        .is_empty(),
        || "selftest: a derived wrapper discarding its output was not flagged".to_string(),
    )?;
    holds(
        discarded_builds(&["    bash scripts/c.sh >/dev/null 2>&1"], pattern.as_ref()).is_empty(),
        || "selftest: a script that runs no build was flagged".to_string(),
    )?;
    holds(
        discarded_builds(&["    bash scripts/lib/d.sh >/dev/null 2>&1"], None).is_empty(),
        || "selftest: the wrapper arm fired with no wrapper set".to_string(),
    )
}

/// What `bash -c 'source "$1" && wz_build_evidence - <n>' _ <helper>` prints, fed `input`.
/// What runs the helper, read outside the tree.
const SHELL: &str = "the bash that sources the build-evidence helper";

fn run_helper(
    tracer: &Tracer,
    helper: &Path,
    input: &str,
    lines: &str,
) -> Result<(i32, String, String), String> {
    let script = format!("source \"$1\" && wz_build_evidence - {lines}");
    let mut child = tracer
        .outside(SHELL)
        .command("bash")
        .arg("-c")
        .arg(&script)
        .arg("_")
        .arg(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("OSError: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A helper that reads none of its input closes the pipe; that is its answer, not ours.
        let _ = stdin.write_all(input.as_bytes());
    }
    let done = child
        .wait_with_output()
        .map_err(|e| format!("OSError: {e}"))?;
    Ok((
        done.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&done.stdout).into_owned(),
        String::from_utf8_lossy(&done.stderr).into_owned(),
    ))
}

/// The remedy the third arm names shows a cause a tail would not: a synthetic log puts its error
/// above a three-line window, the window alone misses it, the tree's helper prints it.
fn selftest_helper(tracer: &Tracer, corpus: Option<&Corpus>, root: &Path) -> Result<(), String> {
    let mut lines = vec![
        "   Compiling x v0.1.0".to_string(),
        "error[E0425]: cannot find value `y` in this scope".to_string(),
    ];
    lines.extend((0..8).map(|i| format!("warning: unused import {i}")));
    lines.push("error: could not compile `x` (lib) due to 1 previous error".to_string());
    let log = lines.join("\n");
    let control: Vec<&str> = log.lines().rev().take(3).collect();
    holds(!control.iter().any(|line| line.contains("E0425")), || {
        "selftest: the control window already shows the cause".to_string()
    })?;
    // The tree's helper, written where `bash` can source it; with none, the tree's own path, which
    // `bash` then fails to source as it fails for the script.
    let scratch = TempDir::new("wz-build-evidence-").map_err(|e| format!("OSError: {e}"))?;
    let helper = match corpus.map(|c| c.text(HELPER)) {
        Some(Ok(Some(text))) => {
            let path = scratch.path.join("build-evidence.sh");
            std::fs::write(&path, text).map_err(|e| format!("OSError: {e}"))?;
            path
        }
        _ => {
            // Sourced from the disk, the tree's file is what the run reads.
            tracer.record(Read::Path(HELPER.to_string()));
            root.join(HELPER)
        }
    };
    let (code, stdout, stderr) = run_helper(tracer, &helper, &log, "3")?;
    holds(code == 0, || {
        format!("selftest: the helper exited {code}: {stderr}")
    })?;
    holds(stdout.contains("2:error[E0425]"), || {
        format!("selftest: wz_build_evidence did not print the first error line:\n{stdout}")
    })?;
    holds(stdout.contains("could not compile"), || {
        "selftest: the helper dropped the tail".to_string()
    })?;
    let (_, quiet, _) = run_helper(tracer, &helper, "a\nb\n", "2")?;
    holds(
        quiet.contains("no line of the build carries an error marker"),
        || {
            "selftest: a log with no marker must say so rather than print an empty section"
                .to_string()
        },
    )
}

/// A tail of what a build wrote is refused; the helper, and a tail of anything else, are not.
fn selftest_tails() -> Result<(), String> {
    let flagged: [(&str, usize); 5] = [
        ("if ! cargo build >\"$log\" 2>&1; then\n    tail -40 \"$log\" >&2\nfi", 1),
        (
            "out=$(cd crates && cargo test -p x -- --list 2>&1); rc=$?\nprintf '%s\\n' \"$out\" | tail -20 | sed 's/^/  /' >&2",
            1,
        ),
        (
            "cargo test -p x 2>\"$tmp/err\" | tee \"$tmp/all\"\ntail -n 15 \"$tmp/err\"\ntail -n 15 \"$tmp/all\"",
            2,
        ),
        ("out=\"$(cargo clippy -p x 2>&1)\"\ntail -n 5 <<<\"$out\"", 1),
        (
            "(cd crates && cargo test -p x) >/tmp/b-$$.log 2>&1\ntail -3 /tmp/b-$$.log",
            1,
        ),
    ];
    let clean = [
        "if ! cargo build >\"$log\" 2>&1; then\n    wz_build_evidence \"$log\" 40 >&2\nfi",
        "cargo build >\"$log\" 2>&1\ntail -n 1 \"$HISTORY\"",
        "out=$(git status --short)\nprintf '%s' \"$out\" | tail -1",
        "tail -n \"$tail_n\" \"$log\"",
        "# cargo build >\"$log\" 2>&1\ntail -40 \"$log\"",
    ];
    for (text, n) in flagged {
        let got = tail_dumps(&split_lines(text), None);
        holds(got.len() == n, || {
            format!(
                "selftest: {} tail dump(s), want {n}: {}",
                got.len(),
                py_str(text)
            )
        })?;
    }
    for text in clean {
        holds(tail_dumps(&split_lines(text), None).is_empty(), || {
            format!("selftest: flagged: {}", py_str(text))
        })?;
    }
    Ok(())
}

/// The piped arm, on its fixture.
fn selftest_piped() -> Result<(), String> {
    let flagged = [
        "        && cargo test -p x --quiet 2>&1 | grep -qE '^test result: ok\\. 5 passed' \\",
        "    cargo test -p x --quiet 2>&1 \\\n        | grep -qE '^test result: ok\\. 5 passed'",
        "    cargo test -p x --quiet | grep -q passed",
        // A `tee` in between keeps the stream; the reader's early exit still hands the `tee` a
        // SIGPIPE under pipefail.
        "    cargo test -p x --quiet 2>&1 | tee /dev/stderr | grep -qE 'passed'",
        "    cargo test -p x --quiet 2>&1 \\\n        | tee /dev/stderr | grep -qE 'passed'",
        "    WZ_X=\"$y\" cargo test -p x --quiet 2>&1 | tee /dev/stderr | grep -Eq 'passed'",
    ];
    let clean = [
        "    _runci_guarded_test C1x cargo test -p x --quiet \\\n        || return 1",
        "    out=\"$(cd crates && cargo test -p x --quiet 2>&1)\" || return 1",
        "    grep -qE '^test result: ok\\. 5 passed' <<<\"$out\" || return 1",
        "    # cargo test -p x 2>&1 | grep -qE 'passed' is the shape this forbids",
        "    cargo test -p x --quiet 2>&1 | tee /dev/stderr",
        "    cargo test -p x --quiet || echo x | grep -q x",
    ];
    for text in flagged {
        holds(!piped_builds(&split_lines(text), None).is_empty(), || {
            format!("selftest: not flagged: {}", py_str(text))
        })?;
    }
    for text in clean {
        holds(piped_builds(&split_lines(text), None).is_empty(), || {
            format!("selftest: flagged: {}", py_str(text))
        })?;
    }
    Ok(())
}

/// The detector checked on a fixture before it is trusted on the files, in the script's order.
fn selftest_checks(tracer: &Tracer, corpus: Option<&Corpus>, root: &Path) -> Result<(), String> {
    selftest_spellings()?;
    selftest_wrappers()?;
    selftest_tails()?;
    selftest_helper(tracer, corpus, root)?;
    selftest_piped()
}

// ── the tree ────────────────────────────────────────────────────────────────

/// Every shell script and every hook of the tree, each as its lines.
fn population(corpus: &Corpus) -> BTreeMap<String, Vec<String>> {
    let mut texts = BTreeMap::new();
    for file in corpus.files_in(&["**/*.sh", ".githooks/**"]) {
        let path = file.path();
        if !(path.ends_with(".sh") || path.starts_with(".githooks/")) {
            continue;
        }
        if let Ok(Some(text)) = corpus.text(path) {
            let text = py::universal_newlines(text);
            let lines = py::splitlines(&text)
                .into_iter()
                .map(str::to_string)
                .collect();
            texts.insert(path.to_string(), lines);
        }
    }
    texts
}

fn head(segment: &str) -> String {
    segment.chars().take(120).collect()
}

/// The verdict over the population, as the script prints it.
fn judge(texts: &BTreeMap<String, Vec<String>>) -> Report {
    let wrappers = derive_wrappers(texts);
    let pattern = wrapper_pattern(&wrappers);
    let mut findings = Vec::new();
    let mut scanned = 0;
    for (rel, lines) in texts {
        scanned += lines.len();
        for (at, segment) in discarded_builds(lines, pattern.as_ref()) {
            findings.push(format!(
                "{rel}:{}: a BUILD discards both streams, so its failure will carry no evidence \
                 and reading it means running the build again by hand. Redirect to a file under \
                 ${{RUNCI_LOG_DIR:-target/run-ci-logs}} (or a mktemp file) and print \
                 `wz_build_evidence` on the failure path.\n      {}",
                at + 1,
                head(&segment)
            ));
        }
        for (at, segment) in tail_dumps(lines, pattern.as_ref()) {
            findings.push(format!(
                "{rel}:{}: a `tail` of what a BUILD wrote is the only evidence printed, and a \
                 cause above its window reads as no cause (item 370). Source \
                 scripts/lib/build-evidence.sh and print `wz_build_evidence <log> <lines>`, \
                 which shows the first error lines before the tail.\n      {}",
                at + 1,
                head(&segment)
            ));
        }
        for (at, segment) in piped_builds(lines, pattern.as_ref()) {
            findings.push(format!(
                "{rel}:{}: a BUILD is piped into `grep -q`, which leaves at its first match: \
                 without a `tee` a red carries no evidence, and with one the `tee` takes the \
                 SIGPIPE on its next write, which `set -o pipefail` turns into a red for a run \
                 whose tests all passed (item 858). Run it through `_runci_guarded_test <label> \
                 cargo test ...`, which streams the output and judges the captured \
                 copy.\n      {}",
                at + 1,
                head(&segment)
            ));
        }
    }
    let mut report = Report::default();
    if scanned == 0 {
        report.err(
            "build-evidence: FAIL -- read 0 line(s). An empty population is indistinguishable \
             from total compliance, so it cannot pass.",
        );
        report.code = 1;
        return report;
    }
    if !findings.is_empty() {
        report.err("build-evidence: FAIL");
        for finding in &findings {
            report.err(format!("  - {finding}"));
        }
        report.code = 1;
        return report;
    }
    report.out(format!(
        "  build-evidence: {} script(s), {scanned} line(s) read, {} build wrapper(s) derived; 0 \
         build(s) discarding or tail-dumping their own output",
        texts.len(),
        wrappers.len()
    ));
    report
}

/// The script's `main` without `--selftest`: the selftest, then the tree.
fn check_with(corpus: &Corpus, root: &Path) -> Report {
    if let Err(raised) = selftest_checks(corpus.tracer(), Some(corpus), root) {
        return Report::refused(raised);
    }
    judge(&population(corpus))
}

/// The gate.
pub struct BuildEvidenceLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &BuildEvidenceLint;

impl Gate for BuildEvidenceLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify build_evidence_lint")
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

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check_with(corpus, cx.root()),
            Err(e) => match selftest_checks(cx.tracer(), None, cx.root()) {
                Err(raised) => Report::refused(raised),
                Ok(()) => Report::refused(format!(
                    "build-evidence: FAIL -- the population of shell scripts is unknown: {e}"
                )),
            },
        }
    }

    fn selftest(&self, cx: &Context) -> Report {
        match selftest_checks(cx.tracer(), cx.corpus().ok(), cx.root()) {
            Err(raised) => Report::refused(raised),
            Ok(()) => {
                let mut report = Report::default();
                report.out("build-evidence: selftest ok");
                report
            }
        }
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|arg| arg == "--selftest") {
            self.selftest(cx)
        } else {
            self.check(cx)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "build_evidence_lint");
    }

    /// A helper that keeps the contract: the first error lines numbered, then the tail.
    const GOOD_HELPER: &str = r#"wz_build_evidence() {
    local text first
    text="$(cat)"
    first="$(grep -n -m 12 -E '^error(\[E[0-9]+\])?:' <<<"$text" || true)"
    if [[ -n "$first" ]]; then
        printf '%s\n' "$first"
    else
        echo "  -- no line of the build carries an error marker; the tail follows --"
    fi
    tail -n "$2" <<<"$text"
}
"#;
    /// A helper that prints only the window the third arm exists to replace.
    const TAIL_HELPER: &str = "wz_build_evidence() {\n    tail -n \"$2\"\n}\n";

    fn tree(files: &[(&str, &str)]) -> Corpus {
        Corpus::in_memory(files.to_vec())
    }

    fn nowhere() -> &'static Path {
        Path::new("/nonexistent")
    }

    #[test]
    fn the_selftest_fixtures_hold() {
        assert_eq!(selftest_spellings(), Ok(()));
        assert_eq!(selftest_wrappers(), Ok(()));
        assert_eq!(selftest_tails(), Ok(()));
        assert_eq!(selftest_piped(), Ok(()));
    }

    #[test]
    fn lines_join_and_split_as_bash_reads_them() {
        assert_eq!(
            logical_lines(&["a \\", "b |", "c", "# x |", "d &&"]),
            vec![
                (0, "a  b | c".to_string()),
                (3, "# x |".to_string()),
                (4, "d &&".to_string())
            ]
        );
        assert_eq!(
            segments("a && b || c; d |||e"),
            vec!["a ", " b ", " c", " d ", "|e"]
        );
        assert_eq!(unquote("\"'$log'\""), "$log");
    }

    #[test]
    fn the_helper_arm_reads_the_trees_helper() {
        let good = tree(&[(HELPER, GOOD_HELPER)]);
        assert_eq!(
            selftest_helper(good.tracer(), Some(&good), nowhere()),
            Ok(())
        );
        let tail = tree(&[(HELPER, TAIL_HELPER)]);
        let raised = selftest_helper(tail.tracer(), Some(&tail), nowhere()).unwrap_err();
        assert!(
            raised.starts_with(
                "AssertionError: selftest: wz_build_evidence did not print the first error line:\n"
            ),
            "{raised}"
        );
        let none = tree(&[]);
        let raised = selftest_helper(none.tracer(), Some(&none), nowhere()).unwrap_err();
        assert!(
            raised.starts_with("AssertionError: selftest: the helper exited 1: "),
            "{raised}"
        );
        assert!(
            raised.contains("/nonexistent/scripts/lib/build-evidence.sh"),
            "{raised}"
        );
    }

    #[test]
    fn a_tree_reports_each_arm_on_its_line() {
        let script = concat!(
            "#!/usr/bin/env bash\n",
            "cargo build >/dev/null 2>&1\n",
            "if ! cargo test -p x >\"$log\" 2>&1; then\n",
            "    tail -40 \"$log\"\n",
            "fi\n",
            "cargo test -p x 2>&1 | grep -q passed\n",
        );
        let corpus = tree(&[
            (HELPER, GOOD_HELPER),
            ("scripts/x.sh", script),
            (
                ".githooks/pre-push",
                "#!/usr/bin/env bash\nbash scripts/x.sh >/dev/null 2>&1\n",
            ),
            ("scripts/notes.txt", "cargo build >/dev/null 2>&1\n"),
        ]);
        let report = check_with(&corpus, nowhere());
        assert_eq!(report.code, 1);
        assert_eq!(report.stdout, "");
        let discard = concat!(
            "  - scripts/x.sh:2: a BUILD discards both streams, so its failure will carry no ",
            "evidence and reading it means running the build again by hand. Redirect to a file ",
            "under ${RUNCI_LOG_DIR:-target/run-ci-logs} (or a mktemp file) and print ",
            "`wz_build_evidence` on the failure path.\n      cargo build >/dev/null 2>&1\n",
        );
        assert!(report.stderr.contains(discard), "{}", report.stderr);
        let at: Vec<usize> = [
            "build-evidence: FAIL\n",
            "  - .githooks/pre-push:2: a BUILD discards both streams",
            "  - scripts/x.sh:2: a BUILD discards both streams",
            "  - scripts/x.sh:4: a `tail` of what a BUILD wrote",
            "\n      tail -40 \"$log\"\n",
            "  - scripts/x.sh:6: a BUILD is piped into `grep -q`",
            "\n      cargo test -p x 2>&1 | grep -q passed\n",
        ]
        .iter()
        .map(|needle| report.stderr.find(needle).unwrap_or(usize::MAX))
        .collect();
        assert!(
            at.windows(2).all(|w| w[0] < w[1]),
            "{at:?}\n{}",
            report.stderr
        );
        assert_eq!(report.stderr.matches("\n  - ").count(), 4);
    }

    #[test]
    fn a_clean_tree_prints_its_counts() {
        let corpus = tree(&[
            (HELPER, GOOD_HELPER),
            (
                "scripts/ok.sh",
                "cargo build >\"$log\" 2>&1 || wz_build_evidence \"$log\" 40\n",
            ),
        ]);
        let report = check_with(&corpus, nowhere());
        let lines = GOOD_HELPER.lines().count() + 1;
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            format!(
                "  build-evidence: 2 script(s), {lines} line(s) read, 1 build wrapper(s) \
                 derived; 0 build(s) discarding or tail-dumping their own output\n"
            )
        );
    }

    #[test]
    fn an_empty_population_cannot_pass() {
        let report = judge(&BTreeMap::new());
        assert_eq!(report.code, 1);
        assert_eq!(
            report.stderr,
            "build-evidence: FAIL -- read 0 line(s). An empty population is indistinguishable \
             from total compliance, so it cannot pass.\n"
        );
    }

    #[test]
    fn the_argv_is_read_as_the_script_reads_it() {
        let cx = Context::new(nowhere().to_path_buf());
        for argv in [vec!["--bogus", "--selftest"], vec!["--bogus"], vec![]] {
            let argv: Vec<String> = argv.into_iter().map(str::to_string).collect();
            let report = BuildEvidenceLint.main(&cx, &argv);
            assert_eq!(report.code, 1);
            assert!(
                report
                    .stderr
                    .starts_with("AssertionError: selftest: the helper exited 1: "),
                "{}",
                report.stderr
            );
        }
    }
}
