// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `test-double-knob-gate`: every test that switches a test double's knob reads what the double
//! records.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! test_double_knob_gate`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's. The script's own comment scanner
//! (not `rust_comments`) is ported with it, because which text it blanks decides which fields are
//! found.
//!
//! # The rule
//!
//! A test whose oracle is configured to misbehave must ask whether the oracle was asked. In a
//! `#[cfg(test)]` module, a knob is a `bool` field of a struct declared there that the module's
//! non-test code (the test double) reads, and a record is a field the double writes: assigns, or
//! mutates through `+=`, `.push(`, `.fetch_add(`, `.set(`, `.borrow_mut()`, `.lock()` and the like,
//! read off the double rather than off the field's type. Every `#[test]` that sets a knob reads at
//! least one record in its own body; resetting a counter is not reading it. Without that a test
//! cannot tell the code under test refusing from the fixture refusing. A population of zero is a
//! failure. A knob nobody sets is not a finding: a struct literal sets every field, so that rule
//! could not fail.
//!
//! # Differences from the script
//!
//! 1. The population is the corpus's `.rs` files outside `vendor/`: the tracked ones and the
//!    untracked ones git does not ignore, where the script asks `git ls-files '*.rs'`. A path
//!    holding whitespace is read whole here; the script's `split()` cuts it.
//! 2. Offsets are byte offsets: a multi-byte character inside a comment is blanked as one
//!    space per byte. Only line numbers leave the gate, and they are the same.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::{py_str, py_str_list};

/// What a run reads, which a plan keys the run by (PORTING.md, "Wiring a ported gate", 5).
pub const READS: Reads = Reads {
    graph: false,
    paths: &[""],
    env: &[],
    outside: &[],
};

/// One test scope: `#[cfg(test)]` (or `#[cfg(all(test, ..))]`) before a `mod <name> {`.
static TEST_MOD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[cfg\((?:test|all\(\s*test\b[^)]*\))\)\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+\w+\s*\{",
        pyre::NONE,
    )
});

/// A `#[test]` (or `#[tokio::test]`) function's opening brace.
static TEST_FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[(?:\w+::)?test\b[^\]]*\]\s*(?:(?:async|pub|unsafe)\s+)*fn\s+(\w+)\s*\([^)]*\)\s*(?:->[^{]+)?\{",
        pyre::NONE,
    )
});

/// One bool field per line.
static BOOL_FIELD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*bool\s*(?:,|$)",
        pyre::M,
    )
});

/// A struct declaration with a braced body.
static STRUCT_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\bstruct\s+\w+\s*(?:<[^{;]*>)?\s*(?:where[^{;]*)?\{",
        pyre::NONE,
    )
});

/// One declared field of such a body.
static ANY_FIELD_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"^[ \t]*(?:pub(?:\([^)]*\))?\s+)?(\w+)\s*:\s*[^\s=]",
        pyre::M,
    )
});

/// The std vocabulary for mutating through a field.
const WRITE_VERBS: &str = "borrow_mut|lock|write|get_mut|set|replace|take|swap|store|send|\
                           try_send|fetch_\\w+|compare_exchange\\w*|push\\w*|pop\\w*|insert|\
                           extend\\w*|append|clear|remove|truncate|drain|retain|entry";

/// The gate.
pub struct TestDoubleKnob;

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &TestDoubleKnob;

/// Whether `code` writes the field `field`: assigns it or mutates through it.
fn writes_field(field: &str, code: &str) -> bool {
    let name = pyre::escape(field);
    let assign = Re::new(
        &format!(r"\.\s*{name}\s*(?:[+\-*/%|&^]|<<|>>)?=(?![=>])"),
        pyre::NONE,
    );
    let mutate = Re::new(
        &format!(r"\.\s*{name}\s*\.\s*(?:{WRITE_VERBS})\s*\("),
        pyre::NONE,
    );
    assign.is_match(code) || mutate.is_match(code)
}

/// Whether a test body reads `field`: mentions it other than as an assignment target.
fn reads_field(field: &str, body: &str) -> bool {
    Re::new(
        &format!(
            r"\.\s*{}\b(?!\s*(?:[+\-*/%|&^]|<<|>>)?=[^=])",
            pyre::escape(field)
        ),
        pyre::NONE,
    )
    .is_match(body)
}

/// `{field: is_bool}` over the fields of every struct body in `scope`, in first-seen order.
fn struct_fields(scope: &str) -> Vec<(String, bool)> {
    let mut fields: Vec<(String, bool)> = Vec::new();
    for m in STRUCT_RE.finditer(scope) {
        let (start, end) = span_from_brace(scope, m.end() - 1);
        let body = &scope[start..end];
        let bools: BTreeSet<String> = BOOL_FIELD_RE.findall(body).into_iter().collect();
        for name in ANY_FIELD_RE.findall(body) {
            let is_bool = bools.contains(&name);
            match fields.iter_mut().find(|(n, _)| *n == name) {
                Some(slot) => slot.1 = is_bool,
                None => fields.push((name, is_bool)),
            }
        }
    }
    fields
}

/// `text` with `//` and `/* */` comments blanked, offsets and newlines kept; a string literal
/// is skipped whole.
pub fn strip_comments(text: &str) -> String {
    let src = text.as_bytes();
    let mut out = src.to_vec();
    let n = src.len();
    let mut i = 0;
    while i < n {
        let c = src[i];
        if c == b'"' {
            i += 1;
            while i < n {
                if src[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if src[i] == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < n && src[i + 1] == b'/' {
            while i < n && src[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
            continue;
        }
        if c == b'/' && i + 1 < n && src[i + 1] == b'*' {
            let mut depth = 0;
            while i < n {
                if src[i] == b'/' && i + 1 < n && src[i + 1] == b'*' {
                    depth += 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    continue;
                }
                if src[i] == b'*' && i + 1 < n && src[i + 1] == b'/' {
                    depth -= 1;
                    out[i] = b' ';
                    out[i + 1] = b' ';
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                    continue;
                }
                if src[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    // Every byte of a blanked character was blanked, so the bytes are UTF-8 still.
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

/// `(start, end)` of the body whose `{` is at `open`, exclusive of it.
fn span_from_brace(text: &str, open: usize) -> (usize, usize) {
    let bytes = text.as_bytes();
    let mut depth = 0i64;
    for (i, &b) in bytes.iter().enumerate().skip(open) {
        if b == b'{' {
            depth += 1;
        } else if b == b'}' {
            depth -= 1;
            if depth == 0 {
                return (open + 1, i);
            }
        }
    }
    (open + 1, bytes.len())
}

/// Every `#[cfg(test)] mod ..` body span in `text`.
fn test_scopes(text: &str) -> Vec<(usize, usize)> {
    TEST_MOD_RE
        .finditer(text)
        .iter()
        .map(|m| span_from_brace(text, m.end() - 1))
        .collect()
}

/// `(name, body_start, body_end)` for each `#[test]` fn inside a span.
fn test_fns(text: &str, start: usize, end: usize) -> Vec<(String, usize, usize)> {
    let window = &text[..end];
    TEST_FN_RE
        .finditer(&window[start..])
        .iter()
        .map(|m| {
            let (b_start, b_end) = span_from_brace(window, start + m.end() - 1);
            (m.g(1).to_string(), b_start, b_end)
        })
        .collect()
}

fn line_of(text: &str, idx: usize) -> usize {
    text.as_bytes()[..idx]
        .iter()
        .filter(|&&b| b == b'\n')
        .count()
        + 1
}

/// A finding: the knob, its scope's line, the kind and the detail.
type Finding = (String, usize, &'static str, String);
/// A knob: the field, its scope's line and how many tests configure it.
type Knob = (String, usize, usize);
/// A record: the field and its scope's line.
type Record = (String, usize);

/// `(findings, knobs, records)` for one file.
fn scan_file(text: &str) -> (Vec<Finding>, Vec<Knob>, Vec<Record>) {
    let stripped = strip_comments(text);
    let mut findings = Vec::new();
    let mut knobs_seen = Vec::new();
    let mut records_seen = Vec::new();
    for (start, end) in test_scopes(&stripped) {
        let scope = &stripped[start..end];
        let bools: BTreeSet<String> = BOOL_FIELD_RE.findall(scope).into_iter().collect();
        if bools.is_empty() {
            continue;
        }
        let fns = test_fns(&stripped, start, end);
        // The scope with every test body blanked: what is left is the double's own code.
        let mut outside = scope.as_bytes().to_vec();
        for (_, b_start, b_end) in &fns {
            for byte in &mut outside[b_start - start..b_end - start] {
                if *byte != b'\n' {
                    *byte = b' ';
                }
            }
        }
        let outside = String::from_utf8(outside)
            .unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned());
        let knob_fields: BTreeSet<String> = bools
            .iter()
            .filter(|field| {
                Re::new(
                    &format!(r"\.\s*{}\b(?!\s*=[^=])", pyre::escape(field)),
                    pyre::NONE,
                )
                .is_match(&outside)
            })
            .cloned()
            .collect();
        let records: BTreeSet<String> = struct_fields(scope)
            .into_iter()
            .map(|(field, _)| field)
            .filter(|field| !knob_fields.contains(field) && writes_field(field, &outside))
            .collect();
        let scope_line = line_of(&stripped, start);
        records_seen.extend(records.iter().map(|field| (field.clone(), scope_line)));
        for field in &knob_fields {
            let set_re = Re::new(
                &format!(
                    r"\w+\s*\.\s*{}\s*=\s*(?:true|false)\s*;",
                    pyre::escape(field)
                ),
                pyre::NONE,
            );
            let setters: Vec<(&str, &str)> = fns
                .iter()
                .map(|(name, b_start, b_end)| (name.as_str(), &stripped[*b_start..*b_end]))
                .filter(|(_, body)| set_re.is_match(body))
                .collect();
            knobs_seen.push((field.clone(), scope_line, setters.len()));
            for (name, body) in setters {
                if !records.iter().any(|rec| reads_field(rec, body)) {
                    findings.push((
                        field.clone(),
                        scope_line,
                        "UNWITNESSED",
                        format!(
                            "`{name}` configures the double to misbehave and then reads none of \
                             what it records — it cannot tell the code's refusal from the \
                             fixture's"
                        ),
                    ));
                }
            }
        }
    }
    (findings, knobs_seen, records_seen)
}

/// The tracked Rust files outside `vendor/`, as the corpus lists them, each with its text when
/// it reads as UTF-8.
fn rust_files(corpus: &Corpus) -> Vec<(String, String)> {
    corpus
        .entries()
        .iter()
        .filter(|(path, entry)| {
            entry.is_blob() && path.ends_with(".rs") && !path.starts_with("vendor/")
        })
        .filter_map(|(path, _)| {
            let bytes = corpus.read(path).ok()??;
            let text = std::str::from_utf8(bytes).ok()?;
            Some((path.clone(), py::universal_newlines(text)))
        })
        .collect()
}

const SELFTEST_VACUOUS: &str = "
#[cfg(test)]
mod tests {
    struct State {
        alloc_calls: usize,
    }
    struct Harness {
        state: State,
        always_fail: bool,
    }
    fn alloc(h: &mut Harness) -> Option<u8> {
        h.state.alloc_calls += 1;
        if h.always_fail {
            return None;
        }
        Some(1)
    }
    #[test]
    fn a_refusal_is_the_backends() {
        let mut h = Harness {
            state: State { alloc_calls: 0 },
            always_fail: false,
        };
        h.always_fail = true;
        assert!(alloc(&mut h).is_none());
    }
}
";

fn selftest_witnessed() -> String {
    SELFTEST_VACUOUS.replace(
        "        assert!(alloc(&mut h).is_none());",
        "        assert!(alloc(&mut h).is_none());\n        assert_eq!(h.state.alloc_calls, 1);",
    )
}

const SELFTEST_RECORDED_BOOL: &str = "
#[cfg(test)]
mod tests {
    struct Harness {
        calls: usize,
        was_asked: bool,
    }
    fn alloc(h: &mut Harness) -> Option<u8> {
        h.calls += 1;
        h.was_asked = true;
        Some(1)
    }
    #[test]
    fn a_recorded_bool_is_not_a_knob() {
        let mut h = Harness {
            calls: 0,
            was_asked: false,
        };
        h.was_asked = true;
        assert!(alloc(&mut h).is_some());
    }
}
";

const SELFTEST_NOT_A_KNOB: &str = "
#[cfg(test)]
mod tests {
    struct Opts {
        calls: usize,
        verbose: bool,
    }
    #[test]
    fn a_plain_bool_is_not_a_knob() {
        let mut o = Opts {
            calls: 0,
            verbose: false,
        };
        o.verbose = true;
        assert!(o.verbose);
    }
}
";

const SELFTEST_INTERIOR_RECORD: &str = "
#[cfg(test)]
mod tests {
    use core::cell::RefCell;
    struct Harness {
        asked: RefCell<usize>,
        always_fail: bool,
    }
    fn alloc(h: &Harness) -> Option<u8> {
        *h.asked.borrow_mut() += 1;
        if h.always_fail {
            return None;
        }
        Some(1)
    }
    #[test]
    fn a_refusal_is_the_backends() {
        let mut h = Harness {
            asked: RefCell::new(0),
            always_fail: false,
        };
        h.always_fail = true;
        assert!(alloc(&h).is_none());
        assert_eq!(*h.asked.borrow(), 1);
    }
}
";

const SELFTEST_CONFIG_NOT_RECORD: &str = "
#[cfg(test)]
mod tests {
    struct Harness {
        calls: usize,
        headroom: usize,
        always_fail: bool,
    }
    fn alloc(h: &mut Harness) -> Option<u8> {
        if h.always_fail || h.headroom > 3 {
            return None;
        }
        Some(1)
    }
    #[test]
    fn a_refusal_is_the_backends() {
        let mut h = Harness {
            calls: 0,
            headroom: 0,
            always_fail: false,
        };
        h.always_fail = true;
        h.headroom = 9;
        assert!(alloc(&mut h).is_none());
        assert_eq!(h.calls, 0);
    }
}
";

const SELFTEST_BOOL_RECORD: &str = "
#[cfg(test)]
mod tests {
    struct Harness {
        was_asked: bool,
        always_fail: bool,
    }
    fn alloc(h: &mut Harness) -> Option<u8> {
        h.was_asked = true;
        if h.always_fail {
            return None;
        }
        Some(1)
    }
    #[test]
    fn a_refusal_is_the_backends() {
        let mut h = Harness {
            was_asked: false,
            always_fail: false,
        };
        h.always_fail = true;
        assert!(alloc(&mut h).is_none());
        assert!(h.was_asked);
    }
}
";

/// The selftest's cases, in its order: the name, the source, the finding kinds and the knob
/// count it must give.
fn cases() -> Vec<(&'static str, String, Vec<&'static str>, usize)> {
    let witnessed = selftest_witnessed();
    vec![
        (
            "vacuous",
            SELFTEST_VACUOUS.to_string(),
            vec!["UNWITNESSED"],
            1,
        ),
        ("witnessed", witnessed.clone(), vec![], 1),
        (
            "unset",
            SELFTEST_VACUOUS.replace("        h.always_fail = true;\n", ""),
            vec![],
            1,
        ),
        ("not-a-knob", SELFTEST_NOT_A_KNOB.to_string(), vec![], 0),
        (
            "recorded-bool",
            SELFTEST_RECORDED_BOOL.to_string(),
            vec![],
            0,
        ),
        (
            "interior-record",
            SELFTEST_INTERIOR_RECORD.to_string(),
            vec![],
            1,
        ),
        (
            "config-not-record",
            SELFTEST_CONFIG_NOT_RECORD.to_string(),
            vec!["UNWITNESSED"],
            1,
        ),
        (
            "record-assigned",
            witnessed.replace(
                "        assert_eq!(h.state.alloc_calls, 1);",
                "        h.state.alloc_calls = 0;",
            ),
            vec!["UNWITNESSED"],
            1,
        ),
        ("bool-record", SELFTEST_BOOL_RECORD.to_string(), vec![], 1),
    ]
}

/// The verdict of one selftest case: none when it holds, else the line it prints.
fn case_failure(name: &str, src: &str, want_kinds: &[&str], want_knobs: usize) -> Option<String> {
    let (findings, roster, _records) = scan_file(src);
    let kinds: BTreeSet<&str> = findings.iter().map(|(_, _, kind, _)| *kind).collect();
    let want: BTreeSet<&str> = want_kinds.iter().copied().collect();
    if kinds == want && roster.len() == want_knobs {
        return None;
    }
    let kinds: Vec<&str> = kinds.into_iter().collect();
    let want: Vec<&str> = want.into_iter().collect();
    Some(format!(
        "  selftest {name}: FAIL — kinds {} (want {}), knobs {} (want {want_knobs})",
        py_str_list(&kinds),
        py_str_list(&want),
        roster.len()
    ))
}

fn check(corpus: &Corpus, listing: bool) -> Report {
    let mut findings = Vec::new();
    let mut roster: Vec<(String, usize, String, usize)> = Vec::new();
    let mut record_roster: Vec<(String, usize, String)> = Vec::new();
    for (path, text) in rust_files(corpus) {
        let (rows, seen, recs) = scan_file(&text);
        roster.extend(
            seen.into_iter()
                .map(|(field, line, setters)| (path.clone(), line, field, setters)),
        );
        record_roster.extend(
            recs.into_iter()
                .map(|(field, line)| (path.clone(), line, field)),
        );
        findings.extend(
            rows.into_iter()
                .map(|(field, line, kind, detail)| (path.clone(), line, field, kind, detail)),
        );
    }
    let knobs = roster.len();
    let graded: usize = roster.iter().map(|(_, _, _, setters)| setters).sum();
    let records = record_roster.len();
    let mut report = Report::default();
    if listing {
        let mut sorted_roster = roster.clone();
        sorted_roster.sort();
        for (path, line, field, setters) in sorted_roster {
            report.out(format!(
                "{path}:{line} {field} (configured by {setters} test(s))"
            ));
        }
        let mut sorted_records = record_roster.clone();
        sorted_records.sort();
        for (path, line, field) in sorted_records {
            report.out(format!(
                "{path}:{line} {field} (record: written by the double)"
            ));
        }
    }
    if knobs == 0 || graded == 0 || records == 0 {
        let what = if knobs == 0 {
            "knob"
        } else if graded == 0 {
            "test that configures one"
        } else {
            "record the double writes"
        };
        report.out(format!(
            "test-double-knob-gate: FAIL — the derivation found NO {what} at all. A population \
             of zero is the exact failure this gate is about, so it reports red rather than \
             green: either the derivation has drifted off the source shape, or every \
             misbehaving double in this tree has been removed."
        ));
        report.code = 1;
        return report;
    }
    if !findings.is_empty() {
        report.out(format!(
            "test-double-knob-gate: FAIL — {} finding(s) over {knobs} knob(s)",
            findings.len()
        ));
        for (path, line, field, kind, detail) in &findings {
            report.out(format!("  {path}:{line} [{kind}] `{field}` — {detail}"));
        }
        report.out(
            "  A test double that can misbehave exists to carry input the code under test must \
             refuse. If nothing asserts that the double was ASKED, the test passes on a fixture \
             that refused on the code's behalf — measured, R2289, open-debt item 625.",
        );
        report.code = 1;
        return report;
    }
    report.out(format!(
        "test-double-knob-gate: {knobs} knob(s) derived, {graded} configured by a test and each \
         one witnessed, over {records} record field(s) the doubles write"
    ));
    report
}

impl Gate for TestDoubleKnob {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify test_double_knob_gate")
    }

    fn wired(&self) -> bool {
        true
    }

    fn reads(&self) -> Option<Reads> {
        Some(READS)
    }

    fn check_args(&self) -> &'static [&'static str] {
        &[]
    }

    fn check(&self, cx: &Context) -> Report {
        match cx.corpus() {
            Ok(corpus) => check(corpus, false),
            Err(e) => Report::refused(format!("test-double-knob-gate: {e}")),
        }
    }

    fn selftest(&self, _cx: &Context) -> Report {
        let mut report = Report::default();
        for (name, src, kinds, knobs) in cases() {
            match case_failure(name, &src, &kinds, knobs) {
                None => report.out(format!("  selftest {name}: ok")),
                Some(line) => {
                    report.out(line);
                    report.code = 1;
                }
            }
        }
        report
    }

    /// The script reads its argv by hand: `--selftest` anywhere wins, `--list` lists, anything
    /// else is refused naming the first argument.
    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        if argv.iter().any(|a| a == "--selftest") {
            return self.selftest(cx);
        }
        let listing = argv.iter().any(|a| a == "--list");
        if argv.iter().any(|a| a != "--list") {
            let mut report = Report {
                code: 2,
                ..Report::default()
            };
            report.out(format!(
                "test-double-knob-gate: unknown argument {}",
                py_str(&argv[0])
            ));
            return report;
        }
        match cx.corpus() {
            Ok(corpus) => check(corpus, listing),
            Err(e) => Report::refused(format!("test-double-knob-gate: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{case_failure, cases, check, scan_file, strip_comments, TestDoubleKnob};
    use crate::gate::{Context, Gate};
    use std::path::PathBuf;
    use wz_corpus::Corpus;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "test_double_knob_gate");
    }

    fn holds(which: &str) {
        let (name, src, kinds, knobs) = cases().into_iter().find(|c| c.0 == which).unwrap();
        assert_eq!(case_failure(name, &src, &kinds, knobs), None);
    }

    #[test]
    fn test_double_knob_gate_refuses_a_vacuous_knob() {
        holds("vacuous");
    }

    #[test]
    fn test_double_knob_gate_passes_a_witnessed_knob() {
        holds("witnessed");
    }

    #[test]
    fn test_double_knob_gate_counts_an_unset_knob() {
        holds("unset");
    }

    #[test]
    fn test_double_knob_gate_skips_a_bool_the_double_never_reads() {
        holds("not-a-knob");
    }

    #[test]
    fn test_double_knob_gate_reads_a_written_bool_as_a_record() {
        holds("recorded-bool");
    }

    #[test]
    fn test_double_knob_gate_sees_a_record_behind_interior_mutability() {
        holds("interior-record");
    }

    #[test]
    fn test_double_knob_gate_refuses_configuration_read_as_a_record() {
        holds("config-not-record");
    }

    #[test]
    fn test_double_knob_gate_refuses_a_record_that_is_only_reset() {
        holds("record-assigned");
    }

    #[test]
    fn test_double_knob_gate_accepts_a_bool_record() {
        holds("bool-record");
    }

    #[test]
    fn test_double_knob_gate_selftest_prints_every_case_ok() {
        let report = TestDoubleKnob.selftest(&Context::new(PathBuf::from("/nonexistent")));
        assert_eq!(report.code, 0);
        assert_eq!(report.stdout.lines().count(), 9);
        assert!(report.stdout.starts_with("  selftest vacuous: ok\n"));
    }

    #[test]
    fn test_double_knob_gate_blanks_comments_but_not_strings() {
        assert_eq!(
            strip_comments("a // b\n\"//x\" /* c\n */d"),
            "a     \n\"//x\"     \n   d"
        );
    }

    #[test]
    fn test_double_knob_gate_reports_a_finding_with_its_scope_line() {
        let (findings, knobs, records) =
            scan_file(&format!("fn f() {{}}\n{}", super::SELFTEST_VACUOUS));
        assert_eq!(knobs, [("always_fail".to_string(), 4, 1)]);
        assert_eq!(records, [("alloc_calls".to_string(), 4)]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].0, "always_fail");
    }

    #[test]
    fn test_double_knob_gate_fails_a_tree_with_no_knob_and_lists_the_roster() {
        let empty = Corpus::in_memory([("crates/a/src/lib.rs", "fn f() {}\n")]);
        let report = check(&empty, false);
        assert_eq!(report.code, 1);
        assert!(report
            .stdout
            .starts_with("test-double-knob-gate: FAIL — the derivation found NO knob at all."));
        let good = Corpus::in_memory([
            ("crates/a/src/lib.rs", super::selftest_witnessed()),
            ("vendor/x/src/lib.rs", super::SELFTEST_VACUOUS.to_string()),
        ]);
        let report = check(&good, true);
        assert_eq!(report.code, 0, "{}", report.stdout);
        assert_eq!(
            report.stdout,
            "crates/a/src/lib.rs:3 always_fail (configured by 1 test(s))\n\
             crates/a/src/lib.rs:3 alloc_calls (record: written by the double)\n\
             test-double-knob-gate: 1 knob(s) derived, 1 configured by a test and each one \
             witnessed, over 1 record field(s) the doubles write\n"
        );
        let bad = Corpus::in_memory([("crates/a/src/lib.rs", super::SELFTEST_VACUOUS)]);
        let report = check(&bad, false);
        assert_eq!(report.code, 1);
        assert!(report.stdout.contains(
            "  crates/a/src/lib.rs:3 [UNWITNESSED] `always_fail` — `a_refusal_is_the_backends`"
        ));
    }

    #[test]
    fn test_double_knob_gate_refuses_an_unknown_argument_by_the_first() {
        let cx = Context::new(PathBuf::from("/nonexistent"));
        let report = TestDoubleKnob.main(&cx, &["--list".to_string(), "--x".to_string()]);
        assert_eq!(
            (report.code, report.stdout.as_str()),
            (2, "test-double-knob-gate: unknown argument '--list'\n")
        );
    }
}
