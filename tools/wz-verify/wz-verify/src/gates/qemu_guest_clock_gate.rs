// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `qemu-guest-clock`: QEMU starts only through `scripts/qemu-arm.sh`, which decides the guest's
//! clock.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! qemu_guest_clock_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! QEMU starts only through `scripts/qemu-arm.sh`, which decides the guest's clock (`-icount`), so
//! a deadline in an image does not depend on the host's load. The population is every tracked file
//! a lane, a hook, a runner or a test executes (`.sh`, `.py`, `.rs`, `.toml`, `.yml`, `.yaml` and
//! the hooks), each read with its comments removed and its strings kept. A start of
//! `qemu-system-<arch>` followed by an option, or a Rust `Command::new` of it, anywhere but in the
//! one script is a finding.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's entries: the tracked files and the untracked ones git does
//!    not ignore, where the Python reads `git ls-files -s` (tracked only). An untracked
//!    `scripts/new.sh` that starts QEMU is a finding here and not there.
//! 2. A Rust file's comments are blanked by the language's lexer, not removed by
//!    `rust_comments.strip_comments`: a start spelled across a comment with nothing around it
//!    (`qemu-system-arm/**/-M`) is no start here.
//! 3. A Python file's comments are found by a scanner of Python's string and comment syntax, and
//!    the file is read whole (comments kept) when `wz_corpus::pytok` refuses it, where the
//!    Python asks `tokenize`; the two refuse the same malformed files on the tree, and differ
//!    only on a file one tokenizer accepts and the other does not.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, pytok, strip, Literals};

use crate::gate::{Context, Gate, Origin, Reads, Report};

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

const WRAPPER: &str = "scripts/qemu-arm.sh";
const SUFFIXES: [&str; 6] = [".sh", ".py", ".rs", ".toml", ".yml", ".yaml"];

/// Files that spell a start of QEMU no one runs, with the reason.
const EXEMPT: [(&str, &str); 3] = [
    (
        "scripts/lib/zephyr_board_table_gate.py",
        "a fixture of run-ci.sh text its selftest parses; nothing runs it",
    ),
    (
        "tools/wz-verify/wz-verify/src/gates/zephyr_board_table_gate.rs",
        "the board table gate's Rust port: the same run-ci.sh fixture; nothing runs it",
    ),
    (
        "tools/wz-verify/wz-verify/src/gates/qemu_guest_clock_gate.rs",
        "this gate's own fixtures",
    ),
];

static START: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        concat!(
            r#"qemu-system-[A-Za-z0-9_]+["']?"#,
            r"(?:\s|\\\n|[,)\[]|\.args?\(\[?)*",
            r#"["']?-[A-Za-z]"#,
        ),
        pyre::NONE,
    )
});
static RUST_NEW: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"Command::new\(\s*"qemu-system-"#, pyre::NONE));

const NAME: &str = "qemu-system-";

fn in_population(path: &str) -> bool {
    path.starts_with(".githooks/") || SUFFIXES.iter().any(|s| path.ends_with(s))
}

fn exempt(path: &str) -> bool {
    EXEMPT.iter().any(|(p, _)| *p == path)
}

/// `str.splitlines(keepends=True)`.
fn splitlines_keepends(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let end = match c {
            '\r' => match chars.peek() {
                Some((_, '\n')) => {
                    chars.next();
                    i + 2
                }
                _ => i + 1,
            },
            '\n' | '\x0b' | '\x0c' | '\x1c' | '\x1d' | '\x1e' | '\u{85}' | '\u{2028}'
            | '\u{2029}' => i + c.len_utf8(),
            _ => continue,
        };
        out.push(&text[start..end]);
        start = end;
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

/// The byte ranges of a Python source's comments, each from its `#` to the end of its line.
fn python_comments(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut scan = PyScan {
        s: text.as_bytes(),
        i: 0,
    };
    scan.code(&mut out, false);
    out
}

/// A scanner of Python source that knows where strings and comments are.
struct PyScan<'a> {
    s: &'a [u8],
    i: usize,
}

impl PyScan<'_> {
    /// Code up to the end, or, inside an f-string's replacement field, up to its closing brace.
    fn code(&mut self, comments: &mut Vec<(usize, usize)>, field: bool) {
        let mut depth = 0usize;
        while self.i < self.s.len() {
            let c = self.s[self.i];
            match c {
                b'#' => {
                    let start = self.i;
                    while self.i < self.s.len() && self.s[self.i] != b'\n' {
                        self.i += 1;
                    }
                    comments.push((start, self.i));
                }
                b'\'' | b'"' => self.string(comments, false),
                b'(' | b'[' | b'{' => {
                    depth += 1;
                    self.i += 1;
                }
                b')' | b']' | b'}' => {
                    if depth == 0 && field {
                        return;
                    }
                    depth = depth.saturating_sub(1);
                    self.i += 1;
                }
                c if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 => {
                    let start = self.i;
                    while self.i < self.s.len()
                        && (self.s[self.i].is_ascii_alphanumeric()
                            || self.s[self.i] == b'_'
                            || self.s[self.i] >= 0x80)
                    {
                        self.i += 1;
                    }
                    let word = &self.s[start..self.i];
                    let quote = self.s.get(self.i).copied();
                    if word.len() <= 2 && matches!(quote, Some(b'\'' | b'"')) {
                        let lower: Vec<u8> = word.iter().map(u8::to_ascii_lowercase).collect();
                        let prefix = matches!(
                            lower.as_slice(),
                            b"r" | b"u" | b"b" | b"f" | b"br" | b"rb" | b"fr" | b"rf"
                        );
                        if prefix {
                            self.string(comments, lower.contains(&b'f'));
                        }
                    }
                }
                b':' | b'!' if field && depth == 0 => {
                    if c == b'!' && self.s.get(self.i + 1) == Some(&b'=') {
                        self.i += 2;
                        continue;
                    }
                    // A conversion or a format spec: the spec is f-string text with fields of
                    // its own, up to the field's closing brace.
                    self.i += 1;
                    if c == b':' {
                        self.fstring_text(comments, None);
                        return;
                    }
                }
                _ => self.i += 1,
            }
        }
    }

    /// The string whose quote is at `self.i`.
    fn string(&mut self, comments: &mut Vec<(usize, usize)>, f: bool) {
        let q = self.s[self.i];
        let triple = self.s.get(self.i + 1) == Some(&q) && self.s.get(self.i + 2) == Some(&q);
        let close: Vec<u8> = if triple { vec![q; 3] } else { vec![q] };
        self.i += close.len();
        if f {
            self.fstring_text(comments, Some(&close));
            return;
        }
        while self.i < self.s.len() {
            if self.s[self.i] == b'\\' {
                self.i += 2;
                continue;
            }
            if !triple && self.s[self.i] == b'\n' {
                return;
            }
            if self.s[self.i..].starts_with(&close) {
                self.i += close.len();
                return;
            }
            self.i += 1;
        }
    }

    /// The text of an f-string up to its closing quote, or of a format spec up to the field's
    /// closing brace (`close` none), its replacement fields read as code.
    fn fstring_text(&mut self, comments: &mut Vec<(usize, usize)>, close: Option<&[u8]>) {
        while self.i < self.s.len() {
            let c = self.s[self.i];
            if let Some(close) = close {
                if self.s[self.i..].starts_with(close) {
                    self.i += close.len();
                    return;
                }
                if close.len() == 1 && c == b'\n' {
                    return;
                }
            }
            match c {
                b'\\' => self.i += 2,
                b'{' if self.s.get(self.i + 1) == Some(&b'{') => self.i += 2,
                b'{' => {
                    self.i += 1;
                    self.code(comments, true);
                    if self.s.get(self.i) == Some(&b'}') {
                        self.i += 1;
                    }
                }
                b'}' if close.is_none() => return,
                _ => self.i += 1,
            }
        }
    }
}

/// The text of a file with its comments removed and its strings kept.
pub fn code_of(path: &str, text: &str) -> String {
    if path.ends_with(".rs") {
        return strip(text, Literals::Keep);
    }
    if path.ends_with(".py") {
        if pytok::tokenize(text).is_err() {
            return text.to_string();
        }
        let comments = python_comments(text);
        let mut out = String::with_capacity(text.len());
        let mut at = 0;
        for (start, end) in comments {
            out.push_str(&text[at..start]);
            at = end;
        }
        out.push_str(&text[at..]);
        return out;
    }
    splitlines_keepends(text)
        .into_iter()
        .filter(|line| !py::lstrip(line).starts_with('#'))
        .collect()
}

/// The number of starts in a file: a Rust `Command::new` and the argv after it are one.
pub fn starts(path: &str, text: &str) -> usize {
    let code = code_of(path, text);
    let mut at: BTreeSet<usize> = START.finditer(&code).iter().map(|m| m.start()).collect();
    at.extend(
        RUST_NEW
            .finditer(&code)
            .iter()
            .map(|m| m.end() - NAME.len()),
    );
    at.len()
}

/// The findings for the population `files` (path to text) and the paths tracked executable.
pub fn grade(files: &BTreeMap<String, String>, executable: &BTreeSet<String>) -> Vec<String> {
    let mut out = Vec::new();
    let population: BTreeMap<&String, &String> =
        files.iter().filter(|(p, _)| in_population(p)).collect();
    if population.is_empty() {
        return vec!["the population is empty: no tracked file the gate reads".to_string()];
    }
    match files.get(WRAPPER) {
        None => out.push(format!("{WRAPPER} is not tracked")),
        Some(wrapper) => {
            if !executable.contains(WRAPPER) {
                out.push(format!(
                    "{WRAPPER} is not tracked as executable (mode 100755)"
                ));
            }
            if !code_of(WRAPPER, wrapper).contains("-icount") {
                out.push(format!("{WRAPPER} adds no -icount"));
            }
        }
    }
    for (path, text) in population {
        if path == WRAPPER {
            continue;
        }
        let n = if text.contains(NAME) {
            starts(path, text)
        } else {
            0
        };
        if exempt(path) {
            if n == 0 {
                out.push(format!(
                    "{path}: an EXEMPT row for a file that starts no QEMU (stale; remove the row)"
                ));
            }
            continue;
        }
        if n > 0 {
            out.push(format!(
                "{path}: starts QEMU {n} time(s) outside {WRAPPER}; start it through the wrapper, which decides the guest's clock"
            ));
        }
    }
    out
}

/// The gate.
pub struct QemuGuestClock;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &QemuGuestClock;

impl Gate for QemuGuestClock {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify qemu_guest_clock_gate")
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
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(format!("  qemu-guest-clock FAIL: {e}")),
        };
        let mut files = BTreeMap::new();
        let mut executable = BTreeSet::new();
        for (path, entry) in corpus.entries_in(&{
            let mut globs = vec![".githooks/**".to_string()];
            globs.extend(SUFFIXES.map(|suffix| format!("**/*{suffix}")));
            globs
        }) {
            if !in_population(path) {
                continue;
            }
            if entry.mode() == "100755" {
                executable.insert(path.clone());
            }
            // read_text: strict UTF-8 (a file that is not is skipped), newlines translated.
            let Ok(Some(bytes)) = corpus.read(path) else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            files.insert(path.clone(), py::universal_newlines(text));
        }
        let findings = grade(&files, &executable);
        let mut report = Report::default();
        if !findings.is_empty() {
            for f in &findings {
                report.err(format!("  qemu-guest-clock: {f}"));
            }
            report.err(format!(
                "  qemu-guest-clock FAIL: {} finding(s)",
                findings.len()
            ));
            report.code = 1;
            return report;
        }
        report.out(format!(
            "  qemu-guest-clock OK: {} file(s) read, QEMU starts only through {WRAPPER}",
            files.len()
        ));
        report
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        let mut bad = 0;
        for (name, files, executable, needle) in rows() {
            let findings = grade(&files, &executable);
            let ok = match needle {
                None => findings.is_empty(),
                Some(needle) => findings.iter().any(|f| f.contains(needle)),
            };
            report.out(format!(
                "  selftest {} {name}",
                if ok { "ok  " } else { "BAD " }
            ));
            if !ok {
                bad += 1;
                for f in &findings {
                    report.err(format!("      {f}"));
                }
            }
        }
        let ok = empty_population_holds();
        report.out(format!(
            "  selftest {} an empty population",
            if ok { "ok  " } else { "BAD " }
        ));
        if !ok {
            bad += 1;
        }
        if bad > 0 {
            report.err(format!("  qemu-guest-clock selftest FAIL: {bad} row(s)"));
            report.code = 1;
            return report;
        }
        report.out("  qemu-guest-clock selftest: every row held");
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [mode] if mode == "--check" => self.check(cx),
            [mode] if mode == "--selftest" => self.selftest(cx),
            _ => {
                let mut report = Report {
                    code: 2,
                    ..Report::default()
                };
                report.err("usage: wz-verify qemu_guest_clock_gate --check | --selftest (a mode is required; there is no default)");
                report
            }
        }
    }
}

/// A fixture tree: each file's path and text.
type Files = Vec<(&'static str, &'static str)>;

type Row = (
    &'static str,
    BTreeMap<String, String>,
    BTreeSet<String>,
    Option<&'static str>,
);

/// The selftest's rows, in its order: each a name, the tree, the executable paths and the
/// needle a finding must carry (none: no finding).
fn rows() -> Vec<Row> {
    let base: [(&str, &str); 2] = [
        (
            WRAPPER,
            "exec qemu-system-arm \"$@\" -icount shift=5 -rtc clock=vm\n",
        ),
        (
            "scripts/lib/zephyr_board_table_gate.py",
            "X = \"\"\"\nqemu-system-arm -cpu m3\n\"\"\"\n",
        ),
    ];
    let exe: BTreeSet<String> = [WRAPPER.to_string()].into();
    // (name, tree, whether the wrapper is executable, the needle a finding must carry)
    let table: Vec<(&str, Files, bool, Option<&str>)> = vec![
        ("the tree's shape", vec![], true, None),
        (
            "a shell start",
            vec![(
                "scripts/a.sh",
                "timeout 4 qemu-system-arm -cpu cortex-m3 \\\n",
            )],
            true,
            Some("scripts/a.sh: starts"),
        ),
        (
            "a continued shell start",
            vec![("scripts/a.sh", "    qemu-system-arm \\\n        -M x\n")],
            true,
            Some("scripts/a.sh: starts"),
        ),
        (
            "a cargo runner",
            vec![(
                "d/.cargo/config.toml",
                "runner = \"qemu-system-arm -cpu x -kernel\"\n",
            )],
            true,
            Some("config.toml: starts"),
        ),
        (
            "a Rust Command",
            vec![(
                "t.rs",
                "Command::new(\"qemu-system-arm\")\n    .args([\"-cpu\"])\n",
            )],
            true,
            Some("t.rs: starts"),
        ),
        (
            "a Python argv",
            vec![("p.py", "subprocess.run([\"qemu-system-arm\", \"-M\", m])\n")],
            true,
            Some("p.py: starts"),
        ),
        (
            "a hook",
            vec![(".githooks/pre-push", "qemu-system-riscv32 -M virt\n")],
            true,
            Some(".githooks/pre-push: starts"),
        ),
        (
            "a shell comment is no start",
            vec![("scripts/a.sh", "# qemu-system-arm -cpu x boots\n")],
            true,
            None,
        ),
        (
            "a Rust comment is no start",
            vec![("t.rs", "// qemu-system-arm -cpu x\n")],
            true,
            None,
        ),
        (
            "a Python comment is no start",
            vec![("p.py", "x = 1  # qemu-system-arm -M y\n")],
            true,
            None,
        ),
        (
            "a name without an option is no start",
            vec![(
                "scripts/a.sh",
                "command -v qemu-system-arm >/dev/null\necho \"via qemu-system-arm $m\"\n",
            )],
            true,
            None,
        ),
        (
            "the wrapper started through",
            vec![("scripts/a.sh", "timeout 4 scripts/qemu-arm.sh -cpu x\n")],
            true,
            None,
        ),
        (
            "a wrapper not executable",
            vec![],
            false,
            Some("not tracked as executable"),
        ),
        (
            "a wrapper without a clock",
            vec![(WRAPPER, "exec qemu-system-arm \"$@\"\n")],
            true,
            Some("adds no -icount"),
        ),
        (
            "a stale exemption",
            vec![(
                "tools/wz-verify/wz-verify/src/gates/qemu_guest_clock_gate.rs",
                "nothing\n",
            )],
            true,
            Some("stale"),
        ),
        (
            "a markdown file is not read",
            vec![("docs/a.md", "qemu-system-arm -cpu x\n")],
            true,
            None,
        ),
    ];
    table
        .into_iter()
        .map(|(name, extra, executable, needle)| {
            let mut files: BTreeMap<String, String> = base
                .iter()
                .map(|(p, t)| (p.to_string(), t.to_string()))
                .collect();
            files.extend(extra.iter().map(|(p, t)| (p.to_string(), t.to_string())));
            let executable = if executable {
                exe.clone()
            } else {
                BTreeSet::new()
            };
            (name, files, executable, needle)
        })
        .collect()
}

fn empty_population_holds() -> bool {
    let files: BTreeMap<String, String> = [("docs/a.md".to_string(), "x\n".to_string())].into();
    grade(&files, &BTreeSet::new())
        == ["the population is empty: no tracked file the gate reads".to_string()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "qemu_guest_clock_gate");
    }

    #[test]
    fn qemu_guest_clock_gate_every_selftest_row_holds() {
        for (name, files, executable, needle) in rows() {
            let findings = grade(&files, &executable);
            let ok = match needle {
                None => findings.is_empty(),
                Some(needle) => findings.iter().any(|f| f.contains(needle)),
            };
            assert!(ok, "{name}: {findings:?}");
        }
        assert_eq!(rows().len(), 16);
    }

    #[test]
    fn qemu_guest_clock_gate_an_empty_population_is_a_finding() {
        assert!(empty_population_holds());
    }

    #[test]
    fn qemu_guest_clock_gate_counts_a_rust_command_and_its_argv_once() {
        assert_eq!(
            starts(
                "t.rs",
                "Command::new(\"qemu-system-arm\")\n    .args([\"-cpu\"])\n"
            ),
            1
        );
        assert_eq!(
            starts("a.sh", "qemu-system-arm -M a\nqemu-system-arm -M b\n"),
            2
        );
    }

    #[test]
    fn qemu_guest_clock_gate_removes_python_comments_and_keeps_strings() {
        let text = "a = \"# not\"  # yes\nb = f\"{x['#']}\" # c\nc = '''\n# in\n'''\n";
        assert_eq!(
            code_of("p.py", text),
            "a = \"# not\"  \nb = f\"{x['#']}\" \nc = '''\n# in\n'''\n"
        );
        assert_eq!(code_of("p.py", "x = (\n"), "x = (\n");
        assert_eq!(code_of("a.sh", "  # c\nx\n"), "x\n");
    }

    #[test]
    fn qemu_guest_clock_gate_takes_exactly_one_mode() {
        let cx = Context::new(std::path::PathBuf::from("/nonexistent"));
        for argv in [
            vec![],
            vec!["--check".to_string(), "--selftest".to_string()],
            vec!["-h".to_string()],
        ] {
            let report = QemuGuestClock.main(&cx, &argv);
            assert_eq!(report.code, 2);
            assert_eq!(
                report.stderr,
                "usage: wz-verify qemu_guest_clock_gate --check | --selftest (a mode is required; there is no default)\n"
            );
        }
    }
}
