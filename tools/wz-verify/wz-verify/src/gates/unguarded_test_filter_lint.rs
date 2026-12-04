// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `unguarded_test_filter_lint`: a `cargo test` that names a test filter in run-ci.sh must say
//! how many tests it expected to run.
//!
//! The port of `scripts/lib/unguarded_test_filter_lint.py`, whose docstring states the defect, the
//! shape read from run-ci.sh as bash, what guards a run and the exemption ratchet. The lexer reads
//! the file character by character as the script's does, so every offset and line agrees.
//!
//! Deliberate differences:
//!
//! 1. `-h` prints the usage line only; the script's argparse prints its whole help.
//! 2. A run-ci.sh the tree does not hold is refused with one line on stderr, exit 1; the script
//!    ends with a `FileNotFoundError` traceback, exit 1.
//! 3. The digits a redirection's `&N` may carry are ASCII digits; the script's `str.isdigit`
//!    takes other scripts' digits too, which no shell reads as a descriptor.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use wz_corpus::py;
use wz_corpus::pyre::{self, Re};

use crate::gate::{prog, Context, Gate, Report};
use crate::text::py_str_list;

const RUNCI: &str = "scripts/run-ci.sh";
const GUARD_FN: &str = "_runci_guarded_test";
/// Lines after a capture's `cargo test` within which its count must be read.
const COUNT_WINDOW: usize = 10;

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

static CAPTURE_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"^(?:[A-Za-z_]\w*\s+)*([A-Za-z_]\w*)=", pyre::NONE));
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
static POSITIVE_SUMMARY_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"test result: ok\\?\.\s+(?:\[1-9\]|[1-9])", pyre::NONE));
static HEREDOC_QUOTES: LazyLock<Re> = LazyLock::new(|| Re::new(r#"["'\\]"#, pyre::NONE));

/// One simple command: its words with their character offsets, and the variable of the
/// `VAR=$(...)` capture it sits in, if any.
#[derive(Clone, Debug)]
struct Command {
    words: Vec<(String, usize)>,
    capture: Option<String>,
}

#[derive(Debug)]
struct Frame {
    subst: bool,
    words: Vec<(String, usize)>,
    word: String,
    wstart: Option<usize>,
    dq: bool,
    capture: Option<String>,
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
    capture: Option<String>,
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
            capture: None,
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
            self.out.push(Command {
                words,
                capture: self.capture.clone(),
            });
        }
    }

    fn push(&mut self, subst: bool) {
        let capture = if subst {
            Some(CAPTURE_RE.match_(&self.word).map(|m| m.g(1).to_string()))
        } else {
            None
        };
        self.stack.push(Frame {
            subst,
            words: std::mem::take(&mut self.words),
            word: std::mem::take(&mut self.word),
            wstart: self.wstart.take(),
            dq: self.dq,
            capture: self.capture.clone(),
            pattern_pos: self.pattern_pos,
        });
        if let Some(capture) = capture {
            self.capture = capture;
        }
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
        self.capture = f.capture;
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
    capture: Option<String>,
}

fn unquote(w: &str) -> String {
    let c: Vec<char> = w.chars().collect();
    if c.len() >= 2 && c[0] == c[c.len() - 1] && (c[0] == '"' || c[0] == '\'') {
        return c[1..c.len() - 1].iter().collect();
    }
    w.to_string()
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
    let mut runs = Vec::new();
    for cmd in simple_commands(text) {
        let ws: Vec<&str> = cmd.words.iter().map(|(w, _)| w.as_str()).collect();
        let Some(k) =
            (0..ws.len().saturating_sub(1)).find(|k| ws[*k] == "cargo" && ws[k + 1] == "test")
        else {
            continue;
        };
        let guarded = ws[..k].contains(&GUARD_FN);
        let mut filters = Vec::new();
        let mut lists = false;
        let args = &ws[k + 2..];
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
            capture: cmd.capture.clone(),
        });
    }
    runs
}

/// Whether the capture of `run` is read for a positive libtest count below it.
fn counted_by_hand(lines: &[&str], run: &TestRun) -> bool {
    let Some(capture) = &run.capture else {
        return false;
    };
    let feed = Re::new(
        &format!(r#"<<<\s*"?\$\{{?{}\}}?"?"#, pyre::escape(capture)),
        pyre::NONE,
    );
    let from = (run.line - 1).min(lines.len());
    let to = (run.line - 1 + COUNT_WINDOW).min(lines.len());
    lines[from..to].iter().any(|ln| {
        feed.is_match(ln)
            && (ln.contains("_runci_passed_count") || POSITIVE_SUMMARY_RE.is_match(ln))
    })
}

const PREDATES: &str = "predates this lint and nothing counts what it selects; move it under the guarded-count helper of `scripts/run-ci.sh` with the number the lane prints, then delete this row";
const LIST_PINNED: &str = "the same package, features and filter are listed by libtest's list mode just above it and the names compared with a pinned set, so a filter that selects nothing already fails there; this run only proves those tests pass";
const ONE_ARM_PINNED: &str = "a count from libtest's list mode between the two runs pins the filter in the arm with neither feature; the two runs themselves are not counted -- predates this lint and nothing counts what it selects; move it under the guarded-count helper of `scripts/run-ci.sh` with the number the lane prints, then delete this row";
const EXECUTED_SET: &str = "both runs write one log that `scripts/lib/own_space_witness_lint.py` reads in its executed mode, and it fails unless every witness derived from the source is in cargo's executed list -- a set held by name, stronger than a count";
const LOOPED_EXACT: &str = "one `--exact` run per name of a loop, and nothing counts what each selected; predates this lint and nothing counts what it selects; move it under the guarded-count helper of `scripts/run-ci.sh` with the number the lane prints, then delete this row";

/// One row of the exemption table: lane function, filter words, members, reason.
type Exempt = (&'static str, &'static str, usize, &'static str);

/// The unguarded filtered runs run-ci.sh is allowed, by lane and filter, each with its reason.
const EXEMPT: &[Exempt] = &[
    ("layer_c1aa_cargo_test_unixsock", "locator", 1, PREDATES),
    ("layer_c1ab_cargo_test_vsock", "locator", 1, PREDATES),
    ("layer_c1ab_cargo_test_vsock", "vsock_pipeline", 1, PREDATES),
    ("layer_c1ac_cargo_test_quic", "locator", 1, PREDATES),
    (
        "layer_c1aj_cargo_test_quic_datagram",
        "locator",
        1,
        PREDATES,
    ),
    ("layer_c1al_cargo_test_unixpipe", "locator", 1, PREDATES),
    ("layer_c1bd_locator_iface", "locator::tests", 1, PREDATES),
    ("layer_c1bd_locator_iface", "link_interfaces", 1, PREDATES),
    (
        "layer_c1w_cargo_test_routing_accept",
        "accept_loop",
        1,
        PREDATES,
    ),
    (
        "layer_c1bi_cargo_test_pubsub_qos",
        "push_build::tests::build_push_outer_extensions",
        2,
        ONE_ARM_PINNED,
    ),
    (
        "layer_c1bj_cargo_test_loopback_metadata_gates",
        "loopback_drops_",
        5,
        PREDATES,
    ),
    (
        "layer_c1bj_cargo_test_loopback_metadata_gates",
        "push_metadata_drops_qos",
        1,
        PREDATES,
    ),
    (
        "layer_c1bk_cargo_test_query_pub_field_gates",
        "pub_field",
        1,
        LIST_PINNED,
    ),
    ("layer_c1bw_analyze_cli", "kind_name", 1, LIST_PINNED),
    (
        "layer_c1own_own_space_witnesses",
        "own_space",
        2,
        EXECUTED_SET,
    ),
    (
        "layer_e7b_router_connect_reconcile",
        "${WZ_TEST_PREFIX}$e7b_test",
        1,
        LOOPED_EXACT,
    ),
    (
        "layer_e7b2_router_connect_add_over_the_wire",
        "${WZ_TEST_PREFIX}$e7b2_test",
        1,
        LOOPED_EXACT,
    ),
];

/// What a grade counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tally {
    guarded: usize,
    by_hand: usize,
    listed: usize,
    exempt: usize,
    unguarded: usize,
}

impl Tally {
    /// Python's `repr` of the script's tally dict, in its key order.
    fn repr(&self) -> String {
        format!(
            "{{'guarded': {}, 'by_hand': {}, 'listed': {}, 'exempt': {}, 'unguarded': {}}}",
            self.guarded, self.by_hand, self.listed, self.exempt, self.unguarded
        )
    }
}

/// `(failures, tally)` for one run-ci.sh text against one exemption table.
fn grade(text: &str, exempt: &[Exempt]) -> (Vec<String>, Tally) {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut tally = Tally::default();
    let mut found: BTreeMap<(String, String), (usize, Vec<usize>)> = BTreeMap::new();
    for run in test_runs(text) {
        if run.lists {
            tally.listed += 1;
        } else if run.guarded {
            tally.guarded += 1;
        } else if counted_by_hand(&lines, &run) {
            tally.by_hand += 1;
        } else {
            let entry = found
                .entry((run.function.clone(), run.filters.join(" ")))
                .or_default();
            entry.0 += 1;
            entry.1.push(run.line);
        }
    }
    let table: BTreeMap<(&str, &str), usize> = exempt
        .iter()
        .map(|(function, filter, allowed, _)| ((*function, *filter), *allowed))
        .collect();
    let mut failures = Vec::new();
    for ((function, filter), (n, lines_of)) in &found {
        let allowed = table
            .get(&(function.as_str(), filter.as_str()))
            .copied()
            .unwrap_or(0);
        tally.exempt += (*n).min(allowed);
        if *n > allowed {
            tally.unguarded += n - allowed;
            let at = lines_of
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",");
            failures.push(format!(
                "run-ci.sh:{at}: `cargo test` with the filter `{filter}` in {function} asserts \
                 no count ({n} such run(s), {allowed} exempt). A filter that selects nothing \
                 exits 0. Wrap it: `{GUARD_FN} <label> <N|+> cargo test ...`."
            ));
        }
    }
    for ((function, filter), allowed) in &table {
        let held = found
            .get(&(function.to_string(), filter.to_string()))
            .map_or(0, |(n, _)| *n);
        if held < *allowed {
            failures.push(format!(
                "exemption ({function}, `{filter}`) allows {allowed} unguarded run(s) and \
                 run-ci.sh holds {held}. Lower the row to what is left, or delete it: an \
                 exemption outliving its call would admit the next unguarded filter in its place."
            ));
        }
    }
    (failures, tally)
}

fn check_text(text: &str) -> Report {
    let mut report = Report::default();
    let (failures, tally) = grade(text, EXEMPT);
    let total = tally.guarded + tally.by_hand + tally.exempt + tally.unguarded;
    report.out(format!(
        "unguarded-test-filter lint: {total} filtered `cargo test` run(s) in run-ci.sh: {} via \
         {GUARD_FN}, {} counted by hand, {} exempt in {} row(s), {} unguarded; {} list-only",
        tally.guarded,
        tally.by_hand,
        tally.exempt,
        EXEMPT.len(),
        tally.unguarded,
        tally.listed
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

const FIXTURE: &str = r#"
layer_x() {
    # a comment naming cargo test -p p --lib commented_out
    _runci_guarded_test "X guarded (with parens)" 3 \
        cargo test -p p --lib guarded_filter --quiet || return 1
    (cd crates && cargo test -p p --features a --lib bare_filter --quiet) \
        || return 1
    echo "  X FAIL: \`cargo test -p p --lib in_a_string\` exited non-zero"
    out="$( (cd crates && cargo test -p p --lib counted --quiet) 2>&1 \
        | tee /dev/stderr )" || return 1
    n="$(_runci_passed_count <<<"$out")"
    other="$(cd crates && cargo test -p p --lib captured_uncounted --quiet 2>&1)"
    echo "$other"
    listing="$(cd crates && cargo test -p p --lib listed -- --list 2>/dev/null)"
    cat >"$stub" <<'EOF'
cargo test -p p --lib in_a_heredoc
EOF
    (cd crates && cargo test -p p --quiet) || return 1
    wz_test_args p f
    (cd crates && cargo test -p p "${WZ_TEST_ARGS[@]}" --quiet) || return 1
    _runci_leg one -- cargo test -p p --lib under_a_leg --quiet
    ( case "$mode" in
        a) echo one ;;
        *) echo two ;;
      esac
      cargo test -p p --lib after_a_case -- --exact --quiet ) || return 1
    hand="$(cd crates && cargo test -p p --lib grepped --quiet 2>&1)"
    grep -qE '^test result: ok\. [1-9][0-9]* passed' <<< "$hand" || return 1
}
layer_y() {
    (cd crates && cargo test -p p --lib exempted --quiet && cargo test -p p --lib exempted)
}
"#;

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
        "exempted",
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
    if runs.get("listed").is_some_and(|r| !r.lists) {
        bad.push("a `-- --list` run was read as one that runs tests".to_string());
    }
    let exempt: &[Exempt] = &[("layer_y", "exempted", 2, "fixture")];
    let (failures, tally) = grade(FIXTURE, exempt);
    let mut flagged: Vec<String> = failures
        .iter()
        .filter_map(|f| {
            let rest = f.split_once("filter `")?.1;
            Some(rest.split('`').next().unwrap_or_default().to_string())
        })
        .collect();
    flagged.sort();
    let want = [
        "after_a_case",
        "bare_filter",
        "captured_uncounted",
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
        guarded: 1,
        by_hand: 2,
        listed: 1,
        exempt: 2,
        unguarded: 4,
    };
    if tally != want_tally {
        bad.push(format!("tally {}", tally.repr()));
    }
    // The ratchet's other direction: a row allowing more than the file holds.
    let (stale, _) = grade(FIXTURE, &[("layer_y", "exempted", 3, "fixture")]);
    if !stale.iter().any(|f| f.contains("allows 3 unguarded")) {
        bad.push("an exemption row larger than its population was not refused".to_string());
    }
    // And a row naming nothing at all.
    let (gone, _) = grade(
        FIXTURE,
        &[
            ("layer_y", "exempted", 2, "fixture"),
            ("layer_z", "gone", 1, "fixture"),
        ],
    );
    if !gone.iter().any(|f| f.contains("(layer_z, `gone`)")) {
        bad.push("an exemption row whose call is gone was not refused".to_string());
    }
    bad
}

/// The argparse of a script whose only arguments are one required group of mutually exclusive
/// flags: the flag given, or what argparse prints and its exit code. An option may be
/// abbreviated to a unique prefix, as argparse allows.
pub(crate) fn exclusive_mode(
    prog: &str,
    modes: &[&'static str],
    argv: &[String],
) -> Result<&'static str, Report> {
    let usage = format!("usage: {prog} [-h] ({})", modes.join(" | "));
    let mut options: Vec<&'static str> = modes.to_vec();
    options.push("--help");
    let resolve = |flag: &str| -> Result<Option<&'static str>, String> {
        if !flag.starts_with("--") || flag == "--" {
            return Ok(None);
        }
        if let Some(exact) = options.iter().find(|o| **o == flag) {
            return Ok(Some(*exact));
        }
        let hits: Vec<&'static str> = options
            .iter()
            .copied()
            .filter(|o| o.starts_with(flag))
            .collect();
        match hits.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            many => Err(format!(
                "ambiguous option: {flag} could match {}",
                many.join(", ")
            )),
        }
    };
    // argparse sorts every argument into an option or not before it acts on any.
    for arg in argv {
        let flag = arg.split_once('=').map_or(arg.as_str(), |(f, _)| f);
        if let Err(message) = resolve(flag) {
            return Err(Report::usage_error(&usage, prog, &message));
        }
    }
    let mut chosen: Option<&'static str> = None;
    let mut unknown: Vec<&str> = Vec::new();
    for arg in argv {
        let (flag, attached) = match arg.split_once('=') {
            Some((f, v)) if arg.starts_with("--") => (f, Some(v)),
            _ => (arg.as_str(), None),
        };
        let picked = if flag == "-h" {
            Some("--help")
        } else {
            resolve(flag).unwrap_or(None)
        };
        match (picked, attached) {
            (Some("--help"), None) => {
                let mut report = Report::default();
                report.out(&usage);
                return Err(report);
            }
            (Some(name), Some(value)) => {
                let name = if name == "--help" { "-h/--help" } else { name };
                return Err(Report::usage_error(
                    &usage,
                    prog,
                    &format!("argument {name}: ignored explicit argument '{value}'"),
                ));
            }
            (Some(name), None) => match chosen {
                Some(previous) if previous != name => {
                    return Err(Report::usage_error(
                        &usage,
                        prog,
                        &format!("argument {name}: not allowed with argument {previous}"),
                    ));
                }
                _ => chosen = Some(name),
            },
            (None, _) => unknown.push(arg),
        }
    }
    let Some(mode) = chosen else {
        return Err(Report::usage_error(
            &usage,
            prog,
            &format!("one of the arguments {} is required", modes.join(" ")),
        ));
    };
    if !unknown.is_empty() {
        return Err(Report::usage_error(
            &usage,
            prog,
            &format!("unrecognized arguments: {}", unknown.join(" ")),
        ));
    }
    Ok(mode)
}

/// The gate.
pub struct UnguardedTestFilterLint;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &UnguardedTestFilterLint;

impl Gate for UnguardedTestFilterLint {
    fn python(&self) -> &'static str {
        "scripts/lib/unguarded_test_filter_lint.py"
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
             case, and both ratchet directions)",
        );
        report
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match exclusive_mode(prog(self), &["--check", "--selftest"], argv) {
            Ok("--selftest") => self.selftest(cx),
            Ok(_) => self.check(cx),
            Err(report) => report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let (failures, tally) = grade(FIXTURE, &[("layer_y", "exempted", 2, "fixture")]);
        assert_eq!(tally.unguarded, 4);
        assert!(
            failures[0].starts_with(
                "run-ci.sh:26: `cargo test` with the filter `after_a_case` in layer_x"
            ),
            "{failures:?}"
        );
    }

    #[test]
    fn unguarded_test_filter_lint_refuses_a_stale_or_absent_exemption() {
        let (stale, _) = grade(FIXTURE, &[("layer_y", "exempted", 3, "fixture")]);
        assert!(stale.iter().any(|f| f.contains("allows 3 unguarded")));
        let (gone, _) = grade(
            FIXTURE,
            &[
                ("layer_y", "exempted", 2, "fixture"),
                ("layer_z", "gone", 1, "fixture"),
            ],
        );
        assert!(gone.iter().any(|f| f.contains("(layer_z, `gone`)")));
    }

    #[test]
    fn unguarded_test_filter_lint_fails_a_file_with_no_guarded_or_listed_run() {
        let report = check_text("layer() {\n    cargo test -p p --lib f\n}\n");
        assert_eq!(report.code, 1);
        assert!(report.stderr.contains("no guarded run or no `--list` run"));
    }

    #[test]
    fn unguarded_test_filter_lint_exemptions_hold_no_row_twice() {
        let keys: std::collections::BTreeSet<(&str, &str)> =
            EXEMPT.iter().map(|(f, w, _, _)| (*f, *w)).collect();
        assert_eq!(keys.len(), EXEMPT.len());
    }

    #[test]
    fn unguarded_test_filter_lint_mirrors_its_argparse() {
        let p = "unguarded_test_filter_lint.py";
        let modes = ["--check", "--selftest"];
        assert_eq!(
            exclusive_mode(p, &modes, &argv(&["--sel"])).ok(),
            Some("--selftest")
        );
        let none = exclusive_mode(p, &modes, &argv(&[])).unwrap_err();
        assert_eq!(
            none.stderr,
            "usage: unguarded_test_filter_lint.py [-h] (--check | --selftest)\n\
             unguarded_test_filter_lint.py: error: one of the arguments --check --selftest is \
             required\n"
        );
        let both = exclusive_mode(p, &modes, &argv(&["--check", "--selftest"])).unwrap_err();
        assert!(both
            .stderr
            .ends_with("error: argument --selftest: not allowed with argument --check\n"));
        let extra = exclusive_mode(p, &modes, &argv(&["--check", "x"])).unwrap_err();
        assert!(extra.stderr.ends_with("error: unrecognized arguments: x\n"));
        assert_eq!(extra.code, 2);
    }
}
