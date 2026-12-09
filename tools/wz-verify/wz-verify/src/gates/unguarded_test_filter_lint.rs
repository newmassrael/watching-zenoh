// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `unguarded_test_filter_lint`: a `cargo test` that names a test filter in run-ci.sh must say
//! how many tests it expected to run.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! unguarded_test_filter_lint`. It is the port of the script of the same name, whose output it gave
//! byte for byte; that script is deleted, and the rule is this file's. The lexer reads the file
//! character by character as the script's did, so every offset and line agrees.
//!
//! # The rule
//!
//! `cargo test <filter>` exits 0 when the filter selects no test, so a filtered run that asserts
//! nothing about its count reports success by silence. `scripts/run-ci.sh` is lexed as bash into
//! simple commands (quotes, captures, groups, heredocs, comments and `case` patterns honoured, so a
//! `cargo test` inside a string is text). A command runs a filtered test when it holds `cargo test`
//! and, after it, a positional word libtest reads as a name filter, unless it only lists or only
//! builds. A function that runs `cargo` with its own arguments (`cargo "$@"`, the lanes'
//! `_<lane>_cargo` wrappers) is read as `cargo` where it is called, and cargo's own options
//! between `cargo` and `test` (`+stable`, `--locked`) are passed over. It is guarded when
//! `_runci_guarded_test` is a word of it before `cargo`: that helper
//! (`scripts/lib/guarded-test.sh`) lists what the command selects and holds the run to it, which a
//! count read out of libtest's summary does not. Any other member is a finding: there is no exemption,
//! so a filtered run that cannot be held to its listing does not belong in run-ci.sh. An array
//! expansion is not a literal filter.
//!
//! # Differences from the script
//!
//! 1. A run-ci.sh the tree does not hold is refused with one line on stderr, exit 1; the script
//!    ends with a `FileNotFoundError` traceback, exit 1.
//! 2. The digits a redirection's `&N` may carry are ASCII digits; the script's `str.isdigit`
//!    takes other scripts' digits too, which no shell reads as a descriptor.
//! 3. A call of a cargo wrapper, and a `cargo` with options before `test`, are runs of `cargo
//!    test`; the script read only the two words written together, so a filtered run through a
//!    wrapper or after `--locked` stood unguarded.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::argparse::{Arg, Cli, Group};
use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Origin, Reads, Report};
use crate::gates::runci_leg_ledger_gate::cargo_wrappers;
use crate::text::py_str_list;

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &["scripts/run-ci.sh"],
    env: &[],
    outside: &[],
};

const RUNCI: &str = "scripts/run-ci.sh";
const GUARD_FN: &str = "_runci_guarded_test";

const RESERVED: &[&str] = &[
    "!", "{", "}", "if", "then", "elif", "else", "do", "while", "until", "time", "fi", "done",
    "esac",
];
/// Flags that consume the next word; a bare word after one of these is its value.
const VALUE_FLAGS: &[&str] = &[
    "-p",
    "--package",
    "--exclude",
    "--features",
    "-F",
    "--target",
    "--manifest-path",
    "--target-dir",
    "--profile",
    "-j",
    "--jobs",
    "--color",
    "--message-format",
    "-Z",
    "--config",
    "--bin",
    "--example",
    "--bench",
    "--test",
    "--skip",
    "--test-threads",
    "--logfile",
    "--format",
    "--shuffle-seed",
];

static ARRAY_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r#"^"?\$\{[A-Za-z_]\w*\[@\]\}"?$"#, pyre::NONE));
static REDIRECT_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^(?:\d*|&)(?:<<<|<<-?|>>|<>|<|>)(?P<dup>&[\d-]*)?(?P<rest>.*)$",
        pyre::NONE,
    )
});
static TOP_FN_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^([A-Za-z_][\w]*)\(\)\s*\{", pyre::NONE));
static HEREDOC_QUOTES: LazyLock<Re> = LazyLock::new(|| Re::new(r#"["'\\]"#, pyre::NONE));

/// One simple command: its words with their character offsets.
#[derive(Clone, Debug)]
struct Command {
    words: Vec<(String, usize)>,
}

#[derive(Debug)]
struct Frame {
    subst: bool,
    words: Vec<(String, usize)>,
    word: String,
    wstart: Option<usize>,
    dq: bool,
    pattern_pos: bool,
}

/// The script's `_Lexer`: a bash source read into simple commands.
struct Lexer {
    t: Vec<char>,
    i: usize,
    words: Vec<(String, usize)>,
    word: String,
    wstart: Option<usize>,
    dq: bool,
    pattern_pos: bool,
    stack: Vec<Frame>,
    heredocs: Vec<(String, bool)>,
    out: Vec<Command>,
}

impl Lexer {
    fn new(text: &str) -> Lexer {
        Lexer {
            t: text.chars().collect(),
            i: 0,
            words: Vec::new(),
            word: String::new(),
            wstart: None,
            dq: false,
            pattern_pos: false,
            stack: Vec::new(),
            heredocs: Vec::new(),
            out: Vec::new(),
        }
    }

    fn slice(&self, from: usize, to: usize) -> String {
        let to = to.min(self.t.len());
        let from = from.min(to);
        self.t[from..to].iter().collect()
    }

    fn starts_with(&self, at: usize, s: &str) -> bool {
        s.chars()
            .enumerate()
            .all(|(k, c)| self.t.get(at + k) == Some(&c))
    }

    fn add(&mut self, s: &str) {
        if self.wstart.is_none() {
            self.wstart = Some(self.i);
        }
        self.word.push_str(s);
    }

    /// The first word of the command so far that is not a reserved word.
    fn head(&self) -> Option<&str> {
        self.words
            .iter()
            .map(|(w, _)| w.as_str())
            .find(|w| !RESERVED.contains(w))
    }

    fn flush_word(&mut self) {
        let Some(start) = self.wstart else {
            return;
        };
        let w = std::mem::take(&mut self.word);
        self.words.push((w.clone(), start));
        self.wstart = None;
        // `case WORD in` is followed by patterns, whose `)` closes nothing.
        if w == "in" && self.head() == Some("case") {
            self.flush_cmd();
            self.pattern_pos = true;
        } else if w == "esac" && self.words.len() == 1 {
            self.pattern_pos = false;
        }
    }

    fn flush_cmd(&mut self) {
        self.flush_word();
        let words = std::mem::take(&mut self.words);
        if !words.is_empty() {
            self.out.push(Command { words });
        }
    }

    fn push(&mut self, subst: bool) {
        self.stack.push(Frame {
            subst,
            words: std::mem::take(&mut self.words),
            word: std::mem::take(&mut self.word),
            wstart: self.wstart.take(),
            dq: self.dq,
            pattern_pos: self.pattern_pos,
        });
        self.dq = false;
        self.pattern_pos = false;
    }

    fn pop(&mut self) {
        self.flush_cmd();
        let Some(f) = self.stack.pop() else {
            return;
        };
        self.words = f.words;
        self.word = f.word;
        self.wstart = f.wstart;
        self.dq = f.dq;
        self.pattern_pos = f.pattern_pos;
        if f.subst {
            if self.wstart.is_none() {
                self.wstart = Some(self.i);
            }
            self.word.push_str("$()");
        }
    }

    /// The index just past the closer matching the opener at `open_at`.
    fn balanced(&self, open_at: usize, opener: char, closer: char) -> usize {
        let mut depth = 0i64;
        let mut j = open_at;
        while j < self.t.len() {
            let c = self.t[j];
            if c == '\\' {
                j += 2;
                continue;
            }
            if c == opener {
                depth += 1;
            } else if c == closer {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            j += 1;
        }
        self.t.len()
    }

    /// Takes the text from `self.i` to `end` into the word and moves past it.
    fn take_to(&mut self, end: usize) {
        let taken = self.slice(self.i, end);
        self.add(&taken);
        self.i = end;
    }

    fn heredoc_start(&mut self) {
        let n = self.t.len();
        let mut j = self.i + 2;
        let strip = self.t.get(j) == Some(&'-');
        if strip {
            j += 1;
        }
        while j < n && (self.t[j] == ' ' || self.t[j] == '\t') {
            j += 1;
        }
        let mut k = j;
        while k < n && !" \t\n;|&<>()".contains(self.t[k]) {
            k += 1;
        }
        let delim = HEREDOC_QUOTES.sub_str(&self.slice(j, k), "");
        self.take_to(k);
        self.heredocs.push((delim, strip));
    }

    fn heredoc_skip(&mut self) {
        let n = self.t.len();
        let mut pos = self.i + 1;
        for (delim, strip) in std::mem::take(&mut self.heredocs) {
            while pos < n {
                let end = (pos..n).find(|j| self.t[*j] == '\n').unwrap_or(n);
                let line = self.slice(pos, end);
                pos = end + 1;
                let read = if strip {
                    line.trim_start_matches('\t')
                } else {
                    line.as_str()
                };
                if read == delim {
                    break;
                }
            }
        }
        self.i = pos;
    }

    fn run(mut self) -> Vec<Command> {
        let n = self.t.len();
        while self.i < n {
            let c = self.t[self.i];
            let two = self.slice(self.i, self.i + 2);
            if c == '\\' {
                if two == "\\\n" {
                    self.i += 2;
                    continue;
                }
                self.add(&two);
                self.i += 2;
                continue;
            }
            if self.dq {
                if c == '"' {
                    self.dq = false;
                    self.add("\"");
                    self.i += 1;
                } else if self.starts_with(self.i, "$((") {
                    let end = self.balanced(self.i + 1, '(', ')');
                    self.take_to(end);
                } else if two == "$(" {
                    self.i += 2;
                    self.push(true);
                } else if two == "${" {
                    let end = self.balanced(self.i + 1, '{', '}');
                    self.take_to(end);
                } else {
                    self.add(&c.to_string());
                    self.i += 1;
                }
                continue;
            }
            if c == '#' && self.wstart.is_none() {
                self.i = (self.i..n).find(|j| self.t[*j] == '\n').unwrap_or(n);
                continue;
            }
            if c == '\'' {
                let end = (self.i + 1..n)
                    .find(|j| self.t[*j] == '\'')
                    .unwrap_or(n.saturating_sub(1));
                self.take_to(end + 1);
            } else if c == '"' {
                self.add("\"");
                self.dq = true;
                self.i += 1;
            } else if self.starts_with(self.i, "$((") {
                let end = self.balanced(self.i + 1, '(', ')');
                self.take_to(end);
            } else if two == "$(" {
                self.i += 2;
                self.push(true);
            } else if two == "${" {
                let end = self.balanced(self.i + 1, '{', '}');
                self.take_to(end);
            } else if two == "((" && self.wstart.is_none() {
                let end = self.balanced(self.i, '(', ')');
                self.take_to(end);
            } else if c == '(' {
                if self.wstart.is_some() && two == "()" {
                    // `name() {`: a function definition, not a group.
                    self.take_to(self.i + 2);
                } else if self.wstart.is_some() && self.word.ends_with('=') {
                    let end = self.balanced(self.i, '(', ')');
                    self.take_to(end);
                } else if self.wstart.is_some() {
                    self.take_to(self.i + 1);
                } else {
                    self.flush_cmd();
                    self.i += 1;
                    self.push(false);
                }
            } else if c == ')' {
                if self.pattern_pos {
                    self.words.clear();
                    self.word.clear();
                    self.wstart = None;
                    self.pattern_pos = false;
                } else if !self.stack.is_empty() {
                    self.pop();
                } else {
                    self.flush_cmd();
                }
                self.i += 1;
            } else if self.starts_with(self.i, "<<") && !self.starts_with(self.i, "<<<") {
                self.heredoc_start();
            } else if c == '<' || c == '>' || two == "&>" {
                let mut j = self.i;
                while j < n && "<>&".contains(self.t[j]) {
                    j += 1;
                }
                while j < n
                    && (self.t[j].is_ascii_digit() || self.t[j] == '-')
                    && self.t[j - 1] == '&'
                {
                    j += 1;
                }
                self.take_to(j);
            } else if matches!(two.as_str(), "&&" | "||" | ";;" | "|&") {
                self.flush_cmd();
                if two == ";;" {
                    self.pattern_pos = true;
                }
                self.i += 2;
            } else if c == ';' || c == '|' || c == '&' {
                self.flush_cmd();
                self.i += 1;
            } else if c == ' ' || c == '\t' {
                self.flush_word();
                self.i += 1;
            } else if c == '\n' {
                self.flush_cmd();
                if self.heredocs.is_empty() {
                    self.i += 1;
                } else {
                    self.heredoc_skip();
                }
            } else {
                self.take_to(self.i + 1);
            }
        }
        self.flush_cmd();
        while !self.stack.is_empty() {
            self.pop();
        }
        self.out
    }
}

/// Every simple command of a bash source, those inside captures included.
fn simple_commands(text: &str) -> Vec<Command> {
    Lexer::new(text).run()
}

/// A `cargo test` command and what it selects.
#[derive(Clone, Debug)]
struct TestRun {
    line: usize,
    function: String,
    filters: Vec<String>,
    guarded: bool,
    lists: bool,
}

fn unquote(w: &str) -> String {
    let c: Vec<char> = w.chars().collect();
    if c.len() >= 2 && c[0] == c[c.len() - 1] && (c[0] == '"' || c[0] == '\'') {
        return c[1..c.len() - 1].iter().collect();
    }
    w.to_string()
}

/// Where `test` is among `ws` from `from` on, past cargo's own options before it (`+stable`,
/// `--locked`, and `-Z`, `-C`, `--config` and `--color` with their values); none when the first
/// word that is no option is another subcommand.
fn test_after_options(ws: &[&str], from: usize) -> Option<usize> {
    let mut i = from;
    while let Some(word) = ws.get(i) {
        match *word {
            "test" => return Some(i),
            "-Z" | "-C" | "--config" | "--color" => i += 2,
            w if w.starts_with('-') || w.starts_with('+') => i += 1,
            _ => return None,
        }
    }
    None
}

/// Every `cargo test` command in `text` that names a literal filter.
fn test_runs(text: &str) -> Vec<TestRun> {
    let mut starts = vec![0usize];
    for (at, c) in text.chars().enumerate() {
        if c == '\n' {
            starts.push(at + 1);
        }
    }
    let mut functions = Vec::new();
    let mut current = "<top>".to_string();
    for ln in text.split('\n') {
        if let Some(m) = TOP_FN_RE.match_(ln) {
            current = m.g(1).to_string();
        }
        functions.push(current.clone());
    }
    let line_of = |offset: usize| starts.partition_point(|s| *s <= offset);
    let lines: Vec<&str> = text.split('\n').collect();
    let wrappers = cargo_wrappers(&lines);
    let mut runs = Vec::new();
    for cmd in simple_commands(text) {
        let ws: Vec<&str> = cmd.words.iter().map(|(w, _)| w.as_str()).collect();
        let Some((k, at)) = (0..ws.len()).find_map(|k| {
            if ws[k] != "cargo" && !wrappers.contains(ws[k]) {
                return None;
            }
            test_after_options(&ws, k + 1).map(|at| (k, at))
        }) else {
            continue;
        };
        let guarded = ws[..k].contains(&GUARD_FN);
        let mut filters = Vec::new();
        let mut lists = false;
        let args = &ws[at + 1..];
        let mut j = 0;
        while j < args.len() {
            let a = args[j];
            if let Some(r) = REDIRECT_RE.match_(a) {
                // `2>&1` and `>/dev/null` carry their target; a bare `>` takes the next
                // word as its own.
                let carries = r.get(1).is_some_and(|d| !d.is_empty()) || !r.g(2).is_empty();
                j += if carries { 1 } else { 2 };
                continue;
            }
            if a == "--list" || a == "--no-run" {
                lists = true;
            } else if VALUE_FLAGS.contains(&a) {
                j += 1;
            } else if !(a.starts_with('-') || ARRAY_RE.is_match(a) || a == "$()") {
                filters.push(unquote(a));
            }
            j += 1;
        }
        if filters.is_empty() {
            continue;
        }
        let line = line_of(cmd.words[k].1);
        runs.push(TestRun {
            line,
            function: functions[line - 1].clone(),
            filters,
            guarded,
            lists,
        });
    }
    runs
}

/// What a grade counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    guarded: usize,
    listed: usize,
    unguarded: usize,
}

impl Tally {
    /// Python's `repr` of the script's tally dict, in its key order.
    fn repr(&self) -> String {
        format!(
            "{{'guarded': {}, 'listed': {}, 'unguarded': {}}}",
            self.guarded, self.listed, self.unguarded
        )
    }
}

/// `(failures, tally)` for one run-ci.sh text: a finding for each lane function and filter whose
/// filtered runs are not held to their listing.
fn grade(text: &str) -> (Vec<String>, Tally) {
    let mut tally = Tally::default();
    let mut found: BTreeMap<(String, String), Vec<usize>> = BTreeMap::new();
    for run in test_runs(text) {
        if run.lists {
            tally.listed += 1;
        } else if run.guarded {
            tally.guarded += 1;
        } else {
            tally.unguarded += 1;
            found
                .entry((run.function.clone(), run.filters.join(" ")))
                .or_default()
                .push(run.line);
        }
    }
    let failures = found
        .iter()
        .map(|((function, filter), lines_of)| {
            let at = lines_of
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "run-ci.sh:{at}: `cargo test` with the filter `{filter}` in {function} is not \
                 held to what it lists ({} such run(s)). A filter that selects nothing exits 0. \
                 Wrap it: `{GUARD_FN} <label> cargo test ...`.",
                lines_of.len()
            )
        })
        .collect();
    (failures, tally)
}

fn check_text(text: &str) -> Report {
    let mut report = Report::default();
    let (failures, tally) = grade(text);
    let total = tally.guarded + tally.unguarded;
    report.out(format!(
        "unguarded-test-filter lint: {total} filtered `cargo test` run(s) in run-ci.sh: {} via \
         {GUARD_FN}, {} unguarded; {} list-only",
        tally.guarded, tally.unguarded, tally.listed
    ));
    // A lexer that stopped seeing the helper or the lists would report the whole file as clean;
    // both populations are non-empty in the real file.
    if tally.guarded == 0 || tally.listed == 0 {
        report.err(
            "unguarded-test-filter lint FAIL: no guarded run or no `--list` run was found. \
             run-ci.sh holds both, so the reader has stopped reading it.",
        );
        report.code = 1;
        return report;
    }
    if !failures.is_empty() {
        report.err("unguarded-test-filter lint FAIL:");
        for f in failures {
            report.err(format!("  - {f}"));
        }
        report.code = 1;
    }
    report
}

const FIXTURE: &str = concat!(
    r#"
layer_x() {
    # a comment naming car"#,
    r#"go test -p p --lib commented_out
    _runci_guarded_test "X guarded (with parens)" \
        car"#,
    r#"go test -p p --lib guarded_filter --quiet || return 1
    (cd crates && car"#,
    r#"go test -p p --features a --lib bare_filter --quiet) \
        || return 1
    echo "  X FAIL: \`car"#,
    r#"go test -p p --lib in_a_string\` exited non-zero"
    out="$( (cd crates && car"#,
    r#"go test -p p --lib counted --quiet) 2>&1 \
        | tee /dev/stderr )" || return 1
    n="$(_runci_passed_count <<<"$out")"
    other="$(cd crates && car"#,
    r#"go test -p p --lib captured_uncounted --quiet 2>&1)"
    echo "$other"
    listing="$(cd crates && car"#,
    r#"go test -p p --lib listed -- --list 2>/dev/null)"
    cat >"$stub" <<'EOF'
car"#,
    r#"go test -p p --lib in_a_heredoc
EOF
    (cd crates && car"#,
    r#"go test -p p --quiet) || return 1
    wz_test_args p f
    (cd crates && car"#,
    r#"go test -p p "${WZ_TEST_ARGS[@]}" --quiet) || return 1
    _runci_leg one -- car"#,
    r#"go test -p p --lib under_a_leg --quiet
    ( case "$mode" in
        a) echo one ;;
        *) echo two ;;
      esac
      car"#,
    r#"go test -p p --lib after_a_case -- --exact --quiet ) || return 1
    hand="$(cd crates && car"#,
    r#"go test -p p --lib grepped --quiet 2>&1)"
    grep -qE '^test result: ok\. [1-9][0-9]* passed' <<< "$hand" || return 1
}
layer_y() {
    (cd crates && car"#,
    r#"go test -p p --lib in_another_lane --quiet && car"#,
    r#"go test -p p --lib in_another_lane)
}
layer_z() {
    _z_car"#,
    r#"go() {
        (cd crates && car"#,
    r#"go "$@")
    }
    _z_car"#,
    r#"go test -p p --lib through_a_wrapper --quiet || return 1
    (cd crates && car"#,
    r#"go +stable --locked test -p p --lib after_cargo_options) || return 1
    _runci_guarded_test "Z guarded past an option" car"#,
    r#"go --locked test -p p --lib guarded_past_an_option
    _z_car"#,
    r#"go test -p p --lib wrapped_list -- --list
    _z_car"#,
    r#"go build -p p --lib not_a_test
}
"#
);

/// The selftest's findings; none when every case holds.
fn selftest_findings() -> Vec<String> {
    let mut bad = Vec::new();
    let mut runs: BTreeMap<String, TestRun> = BTreeMap::new();
    for run in test_runs(FIXTURE) {
        runs.insert(run.filters.join(" "), run);
    }
    for name in ["commented_out", "in_a_string", "in_a_heredoc"] {
        if runs.contains_key(name) {
            bad.push(format!(
                "`{name}` is text, not a command, and was read as a run"
            ));
        }
    }
    for name in [
        "guarded_filter",
        "bare_filter",
        "counted",
        "captured_uncounted",
        "listed",
        "under_a_leg",
        "after_a_case",
        "grepped",
        "in_another_lane",
        "through_a_wrapper",
        "after_cargo_options",
        "guarded_past_an_option",
        "wrapped_list",
    ] {
        if !runs.contains_key(name) {
            bad.push(format!("`{name}` is a filtered run and was not read"));
        }
    }
    if runs.get("guarded_filter").is_some_and(|r| !r.guarded) {
        bad.push("a helper call with a quoted label holding parens read as unguarded".to_string());
    }
    if runs
        .get("after_a_case")
        .is_some_and(|r| r.function != "layer_x")
    {
        bad.push("a case pattern's `)` closed the subshell it sits in".to_string());
    }
    if runs.contains_key("not_a_test") {
        bad.push("a wrapper's `build` was read as a test run".to_string());
    }
    if runs
        .get("guarded_past_an_option")
        .is_some_and(|r| !r.guarded)
    {
        bad.push("a helper call with cargo options before `test` read as unguarded".to_string());
    }
    if runs.get("listed").is_some_and(|r| !r.lists) {
        bad.push("a `-- --list` run was read as one that runs tests".to_string());
    }
    let (failures, tally) = grade(FIXTURE);
    let mut flagged: Vec<String> = failures
        .iter()
        .filter_map(|f| {
            let rest = f.split_once("filter `")?.1;
            Some(rest.split('`').next().unwrap_or_default().to_string())
        })
        .collect();
    flagged.sort();
    // A run whose output is counted by hand is not held to its listing: it is a finding too, and so
    // is every unguarded run of another lane: no table lets one stand.
    let want = [
        "after_a_case",
        "after_cargo_options",
        "bare_filter",
        "captured_uncounted",
        "counted",
        "grepped",
        "in_another_lane",
        "through_a_wrapper",
        "under_a_leg",
    ];
    if flagged != want {
        bad.push(format!(
            "findings {}, expected {}",
            py_str_list(&flagged),
            py_str_list(&want)
        ));
    }
    let want_tally = Tally {
        guarded: 2,
        listed: 2,
        unguarded: 10,
    };
    if tally != want_tally {
        bad.push(format!("tally {}", tally.repr()));
    }
    bad
}

/// The gate.
pub struct UnguardedTestFilterLint;

const CLI: Cli = Cli::new(&[
    Arg::flag(&["--check"], "check"),
    Arg::flag(&["--selftest"], "selftest"),
])
.groups(&[Group {
    dests: &["check", "selftest"],
    required: true,
}]);

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UnguardedTestFilterLint;

impl Gate for UnguardedTestFilterLint {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify unguarded_test_filter_lint")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check(&self, cx: &Context) -> Report {
        let corpus = match cx.corpus() {
            Ok(corpus) => corpus,
            Err(e) => return Report::refused(e.to_string()),
        };
        match corpus.text(RUNCI) {
            Ok(Some(text)) => check_text(&py::universal_newlines(text)),
            Ok(None) => Report::refused(format!(
                "unguarded-test-filter lint: {} cannot be read",
                cx.root().join(RUNCI).display()
            )),
            Err(e) => Report::refused(format!("unguarded-test-filter lint: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let bad = selftest_findings();
        let mut report = Report::default();
        for b in &bad {
            report.err(format!("unguarded-test-filter selftest FAIL: {b}"));
        }
        if !bad.is_empty() {
            report.code = 1;
            return report;
        }
        report.out(
            "unguarded-test-filter selftest: OK (text vs command, guard, capture, list, heredoc, \
             case, wrapper and cargo options)",
        );
        report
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
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "unguarded_test_filter_lint");
    }

    fn argv(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn unguarded_test_filter_lint_selftest_holds() {
        assert_eq!(selftest_findings(), Vec::<String>::new());
    }

    #[test]
    fn unguarded_test_filter_lint_reads_text_as_text_and_commands_as_commands() {
        let names: Vec<String> = test_runs(FIXTURE)
            .into_iter()
            .map(|r| r.filters.join(" "))
            .collect();
        for absent in ["commented_out", "in_a_string", "in_a_heredoc"] {
            assert!(!names.iter().any(|n| n == absent), "{names:?}");
        }
        assert!(names.iter().any(|n| n == "after_a_case"), "{names:?}");
    }

    #[test]
    fn unguarded_test_filter_lint_names_each_finding_by_line_and_lane() {
        let (failures, tally) = grade(FIXTURE);
        assert_eq!(tally.unguarded, 10);
        assert!(
            failures[0].starts_with(
                "run-ci.sh:26: `cargo test` with the filter `after_a_case` in layer_x"
            ),
            "{failures:?}"
        );
    }

    #[test]
    fn unguarded_test_filter_lint_lets_no_unguarded_run_of_any_lane_stand() {
        let (failures, _) = grade(FIXTURE);
        assert!(
            failures
                .iter()
                .any(|f| f.contains("filter `in_another_lane` in layer_y")
                    && f.contains("(2 such run(s))")),
            "{failures:?}"
        );
    }

    #[test]
    fn a_run_through_a_wrapper_or_past_cargo_options_is_held_like_cargo_test() {
        let lane = |runs: &str| {
            format!(
                "layer_a() {{\n    _a_car{0}go() {{\n        (cd crates && car{0}go \"$@\")\n    }}\n\
                 {runs}    _a_car{0}go test -p p --lib f -- --list\n}}\n",
                ""
            )
        };
        let bare = lane(&format!(
            "    _a_car{0}go test -p p --lib wrapped\n    car{0}go --locked test -p p optioned\n",
            ""
        ));
        let (failures, tally) = grade(&bare);
        assert_eq!(
            (tally.guarded, tally.listed, tally.unguarded),
            (0, 1, 2),
            "{failures:?}"
        );
        assert!(failures[0]
            .starts_with("run-ci.sh:6: `cargo test` with the filter `optioned` in layer_a"));
        assert!(failures[1]
            .starts_with("run-ci.sh:5: `cargo test` with the filter `wrapped` in layer_a"));
        // The same two runs held to their listing pass.
        let held = lane(&format!(
            "    _runci_guarded_test \"A w\" car{0}go test -p p --lib wrapped\n    \
             _runci_guarded_test \"A o\" car{0}go --locked test -p p optioned\n",
            ""
        ));
        let report = check_text(&held);
        assert_eq!((report.code, report.stderr.as_str()), (0, ""));
        assert_eq!(
            report.stdout,
            "unguarded-test-filter lint: 2 filtered `cargo test` run(s) in run-ci.sh: 2 via \
             _runci_guarded_test, 0 unguarded; 1 list-only\n"
        );
    }

    #[test]
    fn unguarded_test_filter_lint_fails_a_file_with_no_guarded_or_listed_run() {
        let report = check_text("layer() {\n    cargo test -p p --lib f\n}\n");
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("no guarded run or no `--list` run"));
    }

    #[test]
    fn unguarded_test_filter_lint_mirrors_its_argparse() {
        let p = "wz-verify unguarded_test_filter_lint";
        let parse = |args: &[&str]| CLI.parse(p, &argv(args));
        assert!(parse(&["--sel"]).expect("parses").flag("selftest"));
        let none = parse(&[]).expect_err("refused");
        assert_eq!(
            none.stderr,
            "usage: wz-verify unguarded_test_filter_lint [-h] (--check | --selftest)\n\
             wz-verify unguarded_test_filter_lint: error: one of the arguments --check --selftest is \
             required\n"
        );
        let both = parse(&["--check", "--selftest"]).expect_err("refused");
        assert!(both
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --check\n"));
        let extra = parse(&["--check", "x"]).expect_err("refused");
        assert!(extra.stderr.ends_with("error: unrecognized arguments: x\n"));
        assert_eq!(extra.code, 2);
    }
}
