// SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
// SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael

//! `one-sided-wait`: a multi-process test asserts only on a process it has waited on.
//!
//! The gate Layer C0 of `scripts/run-ci.sh` runs, as `scripts/wz-verify.sh
//! one_sided_wait_lint`. It is the port of the script of the same name, whose output it gave byte
//! for byte; that script is deleted, and the rule is this file's.
//!
//! # The rule
//!
//! A multi-process test asserts only on a process it has waited on. In each test function that both
//! waits on a capture (`wait_for_substring`, `wait_for_capture_alive`, `until_said`) and reads one
//! (`read_captured`), every capture an assertion's condition reads positively must come from a
//! reader the same function waits on. A negated read is an absence claim and out of scope, as is a
//! `contains` in a panic message or an `if`; an asserted process that is complete without a log
//! wait (it was waited on to exit) is exempt by a listed row with its reason.
//!
//! # Differences from the script
//!
//! 1. The files read are the corpus's matching `crates/**/tests/**/*.rs` (README, case 12),
//!    ordered component by component as Python sorts its `Path`s; Python globs the working
//!    tree.
//! 2. A test file that is not UTF-8: Python dies with a traceback (exit 1); the port names the
//!    file on stderr and exits 1.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use wz_corpus::pyre::{self, Re};
use wz_corpus::{py, Corpus};

use crate::gate::{Context, Gate, Origin, Reads, Report};
use crate::text::py_tuple;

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

/// (path relative to the root, test fn, reader) -> why the reader needs no wait.
const EXEMPT: &[((&str, &str, &str), &str)] = &[
    (
        (
            "crates/wz-integration-tests/tests/it/files/pico_c_examples_on_wz_capi_dropin.rs",
            "pico_zqueryable_source_on_wz_capi_answers_real_pico_zget",
            "get_reader",
        ),
        "waited in a helper: `ask_once` returns the reader only once the reply line is in it, and `finish_get_example` waits for the get to exit",
    ),
    (
        (
            "crates/wz-integration-tests/tests/it/files/pico_c_examples_on_wz_capi_dropin.rs",
            "pico_zgetliveliness_source_on_wz_capi_sees_a_real_pico_token_through_zenohd",
            "get_out",
        ),
        "exited: `bounded_exit` waits for the one-shot get to exit before its capture is read",
    ),
    (
        (
            "crates/wz-integration-tests/tests/it/files/wz_router_terminates_a_pico_liveliness_get.rs",
            "a_wz_router_terminates_a_pico_liveliness_get_instead_of_letting_it_time_out",
            "pico_stdout_reader",
        ),
        "exited: the get's completion is its exit, polled with `try_wait` before the read",
    ),
    (
        (
            "crates/wz-integration-tests/tests/it/files/apfull_router_reconcile_pico_interop.rs",
            "apfull_without_the_reconcile_the_two_picos_cannot_reach_each_other",
            "r1_reader",
        ),
        "own totals: the leg's subject is that R1 never links to R2 without the reconcile; its shutdown counts (dialed 0, a routers-net of one, nothing forwarded) are that absence, and stopping a neighbour first cannot add a link it never had",
    ),
];

static TEST_FN_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"#\[(?:tokio::)?test[^\]]*\]\s*(?:#\[[^\]]*\]\s*)*(?:pub\s+)?(?:async\s+)?fn\s+([A-Za-z0-9_]+)",
        pyre::NONE,
    )
});
static WAIT_RES: LazyLock<[Re; 3]> = LazyLock::new(|| {
    [
        Re::new(
            r"\bwait_for_substring\(\s*&mut\s+([A-Za-z0-9_]+)\s*,",
            pyre::NONE,
        ),
        Re::new(
            r"\bwait_for_capture_alive\([^,()]*(?:\([^()]*\))?[^,()]*,\s*&mut\s+([A-Za-z0-9_]+)\s*,",
            pyre::NONE,
        ),
        Re::new(
            r"\buntil_said\([^,()]*,\s*&mut\s+([A-Za-z0-9_]+)\s*,",
            pyre::NONE,
        ),
    ]
});
static CAPTURE_RE: LazyLock<Re> = LazyLock::new(|| {
    Re::new(
        r"\blet\s+(?:mut\s+)?([A-Za-z0-9_]+)\s*=\s*read_captured\(\s*&mut\s+([A-Za-z0-9_]+)\s*\)",
        pyre::NONE,
    )
});
static ASSERT_RE: LazyLock<Re> =
    LazyLock::new(|| Re::new(r"\b(?:debug_)?assert!\s*\(", pyre::NONE));

fn starts(src: &[char], i: usize, pat: &str) -> bool {
    pat.chars()
        .enumerate()
        .all(|(n, c)| src.get(i + n) == Some(&c))
}

fn find(src: &[char], from: usize, pat: &[char]) -> Option<usize> {
    (from..src.len()).find(|&k| src[k..].starts_with(pat))
}

/// `re.match(r'b?r(#*)"', s)`: the length of the opening and its hashes.
fn raw_open(src: &[char]) -> Option<(usize, usize)> {
    let mut k = usize::from(src.first() == Some(&'b'));
    if src.get(k) != Some(&'r') {
        return None;
    }
    k += 1;
    let hashes = src[k..].iter().take_while(|&&c| c == '#').count();
    k += hashes;
    (src.get(k) == Some(&'"')).then_some((k + 1, hashes))
}

/// `re.match(r"'(?:\\u\{[0-9a-fA-F]+\}|\\.|[^\\'])'", s)`: the literal's length.
fn char_literal(s: &[char]) -> Option<usize> {
    if s.first() != Some(&'\'') {
        return None;
    }
    let close_at = |k: usize| (s.get(k) == Some(&'\'')).then_some(k + 1);
    match s.get(1)? {
        '\\' => {
            if s.get(2) == Some(&'u') && s.get(3) == Some(&'{') {
                let digits = s[4..].iter().take_while(|c| c.is_ascii_hexdigit()).count();
                if digits > 0 && s.get(4 + digits) == Some(&'}') {
                    if let Some(len) = close_at(5 + digits) {
                        return Some(len);
                    }
                }
            }
            match s.get(2) {
                Some('\n') | None => None,
                Some(_) => close_at(3),
            }
        }
        '\'' => None,
        _ => close_at(2),
    }
}

/// `src` with comments and the contents of string and char literals blanked, newlines kept.
fn blank(src: &str) -> String {
    let s: Vec<char> = src.chars().collect();
    let n = s.len();
    let mut out = s.clone();
    let wipe = |out: &mut Vec<char>, a: usize, b: usize| {
        for c in out.iter_mut().take(b.min(n)).skip(a) {
            if *c != '\n' {
                *c = ' ';
            }
        }
    };
    let mut i = 0;
    while i < n {
        if starts(&s, i, "//") {
            let j = find(&s, i, &['\n']).unwrap_or(n);
            wipe(&mut out, i, j);
            i = j;
            continue;
        }
        if starts(&s, i, "/*") {
            let j = find(&s, i + 2, &['*', '/']).map_or(n, |j| j + 2);
            wipe(&mut out, i, j);
            i = j;
            continue;
        }
        let prev_ident = i > 0 && (s[i - 1].is_alphanumeric() || s[i - 1] == '_');
        let window = &s[i..(i + 40).min(n)];
        if let Some((open, hashes)) = (!prev_ident).then(|| raw_open(window)).flatten() {
            let start = i + open;
            let mut close = vec!['"'];
            close.extend(std::iter::repeat_n('#', hashes));
            let end = find(&s, start, &close).unwrap_or(n);
            wipe(&mut out, start, end);
            i = end + 1 + hashes;
            continue;
        }
        if s[i] == '"' {
            let mut j = i + 1;
            while j < n && s[j] != '"' {
                j += if s[j] == '\\' { 2 } else { 1 };
            }
            wipe(&mut out, i + 1, j);
            i = j + 1;
            continue;
        }
        if s[i] == '\'' && !prev_ident {
            if let Some(len) = char_literal(&s[i..(i + 12).min(n)]) {
                wipe(&mut out, i + 1, i + len - 1);
                i += len;
                continue;
            }
        }
        i += 1;
    }
    out.into_iter().collect()
}

/// The byte offset of the `closer` that balances the `opener` at `open_at`.
fn balanced(src: &str, open_at: usize, opener: u8, closer: u8) -> usize {
    let mut depth = 0i64;
    for (k, b) in src.bytes().enumerate().skip(open_at) {
        if b == opener {
            depth += 1;
        } else if b == closer {
            depth -= 1;
            if depth == 0 {
                return k;
            }
        }
    }
    src.len().saturating_sub(1)
}

/// (name, offset, body) of each test fn of blanked `src`.
fn test_fns(src: &str) -> Vec<(String, usize, &str)> {
    let mut out = Vec::new();
    for m in TEST_FN_RE.finditer(src) {
        let Some(start) = src[m.end()..].find('{').map(|k| k + m.end()) else {
            continue;
        };
        let close = balanced(src, start, b'{', b'}');
        let end = (close + 1).min(src.len()).max(start);
        out.push((m.g(1).to_string(), m.start(), &src[start..end]));
    }
    out
}

/// The first argument of each `assert!` in `body`: the condition it grades.
fn assert_conditions(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for m in ASSERT_RE.finditer(body) {
        let open_at = m.end() - 1;
        let close = balanced(body, open_at, b'(', b')');
        let mut inner =
            &body[(open_at + 1).min(body.len())..close.max(open_at + 1).min(body.len())];
        let mut depth = 0i64;
        for (k, c) in inner.char_indices() {
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    inner = &inner[..k];
                    break;
                }
                _ => {}
            }
        }
        out.push(inner);
    }
    out
}

fn reads_positively(condition: &str, capture: &str) -> bool {
    let pattern = Re::new(
        &format!(r"(!\s*)?\b{}\s*\.\s*contains\s*\(", pyre::escape(capture)),
        pyre::NONE,
    );
    pattern
        .finditer(condition)
        .iter()
        .any(|m| m.get(1).is_none())
}

/// A test fn that asserts on a capture without a wait: (rel, fn, capture, reader, line).
type Finding = (String, String, String, String, usize);

/// (population, findings) of one file.
fn scan_source(rel: &str, raw: &str) -> (usize, Vec<Finding>) {
    let src = blank(raw);
    let mut population = 0;
    let mut findings = Vec::new();
    for (name, offset, body) in test_fns(&src) {
        if !body.contains("read_captured") || !WAIT_RES.iter().any(|r| r.search(body).is_some()) {
            continue;
        }
        population += 1;
        let waited: BTreeSet<&str> = WAIT_RES
            .iter()
            .flat_map(|r| r.finditer(body).into_iter().map(|m| m.g(1)))
            .collect();
        let conditions = assert_conditions(body);
        let mut seen = BTreeSet::new();
        for m in CAPTURE_RE.finditer(body) {
            let (cap, reader) = (m.g(1), m.g(2));
            if waited.contains(reader) || !seen.insert((cap, reader)) {
                continue;
            }
            if conditions.iter().any(|c| reads_positively(c, cap)) {
                let line = src[..offset].matches('\n').count() + 1;
                findings.push((
                    rel.to_string(),
                    name.clone(),
                    cap.to_string(),
                    reader.to_string(),
                    line,
                ));
            }
        }
    }
    (population, findings)
}

/// Whether `rel` matches `crates/**/tests/**/*.rs`.
fn in_corpus(rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    parts.len() >= 3
        && parts[0] == "crates"
        && parts[1..parts.len() - 1].contains(&"tests")
        && parts[parts.len() - 1].ends_with(".rs")
}

fn scan(corpus: &Corpus) -> Result<(usize, Vec<Finding>), String> {
    let mut paths: Vec<&String> = corpus
        .entries_in(&["crates/**/*.rs"])
        .filter(|(rel, entry)| entry.is_blob() && in_corpus(rel))
        .map(|(rel, _)| rel)
        .collect();
    paths.sort_by(|a, b| a.split('/').cmp(b.split('/')));
    let mut population = 0;
    let mut findings = Vec::new();
    for rel in paths {
        let bytes = corpus
            .file(rel)
            .and_then(|f| f.bytes().ok())
            .ok_or_else(|| format!("{rel}: unreadable"))?;
        let text =
            std::str::from_utf8(bytes).map_err(|e| format!("UnicodeDecodeError: {rel}: {e}"))?;
        let (pop, found) = scan_source(rel, &py::universal_newlines(text));
        population += pop;
        findings.extend(found);
    }
    Ok((population, findings))
}

type Exempt<'e> = BTreeMap<(&'e str, &'e str, &'e str), &'e str>;

/// Every failure, as a line; empty when the corpus holds.
fn verdict(population: usize, findings: &[Finding], exempt: &Exempt) -> Vec<String> {
    let mut errors = Vec::new();
    if population == 0 {
        errors.push(
            "no test fn both waits on and reads a capture: the scan sees no corpus".to_string(),
        );
    }
    let mut matched = BTreeSet::new();
    for (rel, name, cap, reader, line) in findings {
        let key = (rel.as_str(), name.as_str(), reader.as_str());
        if exempt.contains_key(&key) {
            matched.insert(key);
            continue;
        }
        errors.push(format!(
            "{rel}:{line} {name}: asserts on `{cap}` (read from `{reader}`) without waiting on \
             `{reader}`; wait on it for the asserted event before stopping what it depends on, or \
             exempt it with the reason it is complete unwaited"
        ));
    }
    for key in exempt.keys() {
        if !matched.contains(key) {
            errors.push(format!(
                "stale exemption {}: it matches no one-sided assertion any more",
                py_tuple(&[key.0, key.1, key.2])
            ));
        }
    }
    errors
}

fn exempt() -> Exempt<'static> {
    EXEMPT.iter().copied().collect()
}

fn check(cx: &Context) -> Report {
    let corpus = match cx.corpus() {
        Ok(corpus) => corpus,
        Err(e) => return Report::refused(e.to_string()),
    };
    let (population, findings) = match scan(corpus) {
        Ok(found) => found,
        Err(e) => return Report::refused(e),
    };
    let errors = verdict(population, &findings, &exempt());
    let mut report = Report::default();
    for e in &errors {
        report.out(format!("one-sided-wait: FAIL -- {e}"));
    }
    if !errors.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "one-sided-wait: OK -- {population} test fn(s) wait on and read captures; {} exempt \
         one-sided read(s), none unexplained",
        EXEMPT.len()
    ));
    report
}

// ---------------------------------------------------------------------------------------------
// The selftest.

const SELFTEST_ONE_SIDED: &str = concat!(
    "\n#[test]\nfn t() {\n",
    "    let a = wait_for_substring(&mut b_reader, \"x\", D);\n",
    "    graceful_terminate(a_guard.child_mut(), D);\n",
    "    let a_captured = read_captured(&mut a_reader);\n",
    "    assert!(a_captured.contains(\"event\"), \"{a_captured}\");\n",
    "}\n",
);

/// (label, source, population wanted, findings wanted).
fn cases() -> Vec<(&'static str, String, usize, usize)> {
    let one = SELFTEST_ONE_SIDED;
    vec![
        ("a positive read of an unwaited process is found", one.to_string(), 1, 1),
        (
            "waiting on the asserted process clears it",
            one.replace(
                "let a = wait",
                "let _w = wait_for_substring(&mut a_reader, \"event\", D);\n    let a = wait",
            ),
            1,
            0,
        ),
        (
            "an absence claim is out of scope",
            one.replace("assert!(a_captured", "assert!(!a_captured"),
            1,
            0,
        ),
        (
            "a read in the panic message grades nothing",
            one.replace(
                "assert!(a_captured.contains(\"event\"), \"{a_captured}\")",
                "assert!(ok, \"{}\", a_captured.contains(\"event\"))",
            ),
            1,
            0,
        ),
        (
            "a needle inside a string is not code",
            one.replace("\"x\"", "\"wait_for_substring(&mut a_reader, \""),
            1,
            1,
        ),
        (
            "the liveness-aware wait counts as a wait",
            one.replace(
                "let a = wait",
                "let _w = wait_for_capture_alive(child.child_mut(), &mut a_reader, D, \"e\", f);\n    let a = wait",
            ),
            1,
            0,
        ),
        (
            "the wait for a program's line counts as a wait",
            one.replace(
                "let a = wait",
                "until_said(&a_guard, &mut a_reader, \"event\");\n    let a = wait",
            ),
            1,
            0,
        ),
        (
            "a fn that never waits is not in the population",
            "#[test]\nfn t() { let c = read_captured(&mut r); assert!(c.contains(\"x\")); }\n".to_string(),
            0,
            0,
        ),
    ]
}

/// Each failing case, as the line it prints, and how many cases ran.
fn selftest_failures() -> (Vec<String>, usize) {
    let mut failures = Vec::new();
    let cases = cases();
    for (label, src, want_pop, want_found) in &cases {
        let (pop, found) = scan_source("x.rs", src);
        if (pop, found.len()) != (*want_pop, *want_found) {
            failures.push(format!(
                "selftest FAIL: {label}: population {pop}, found {}; wanted {want_pop}, {want_found}",
                found.len()
            ));
        }
    }
    let (pop, found) = scan_source("x.rs", SELFTEST_ONE_SIDED);
    let listed: Exempt = BTreeMap::from([(("x.rs", "t", "a_reader"), "why")]);
    let directions = [
        (
            "an unlisted finding fails",
            verdict(pop, &found, &Exempt::new()),
            true,
        ),
        (
            "an exempt finding passes",
            verdict(pop, &found, &listed),
            false,
        ),
        ("a stale exemption fails", verdict(pop, &[], &listed), true),
        (
            "an empty population fails",
            verdict(0, &[], &Exempt::new()),
            true,
        ),
    ];
    for (label, errors, want_fail) in &directions {
        if errors.is_empty() == *want_fail {
            let shown: Vec<String> = errors.iter().map(|e| crate::text::py_str(e)).collect();
            failures.push(format!("selftest FAIL: {label}: [{}]", shown.join(", ")));
        }
    }
    (failures, cases.len() + directions.len())
}

fn selftest() -> Report {
    let (failures, ran) = selftest_failures();
    let mut report = Report::default();
    for f in &failures {
        report.out(f);
    }
    if !failures.is_empty() {
        report.code = 1;
        return report;
    }
    report.out(format!(
        "one-sided-wait selftest: {ran} case(s) behaved as claimed"
    ));
    report
}

/// The gate, as the registry finds it.
pub const GATE: &dyn Gate = &OneSidedWait;

/// The gate.
pub struct OneSidedWait;

impl Gate for OneSidedWait {
    fn origin(&self) -> Origin {
        Origin::Retired("wz-verify one_sided_wait_lint")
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
        check(cx)
    }

    fn selftest(&self, _cx: &Context) -> Report {
        selftest()
    }

    fn main(&self, cx: &Context, argv: &[String]) -> Report {
        match argv {
            [one] if one == "--selftest" => selftest(),
            [] => check(cx),
            [one] if one == "--check" => check(cx),
            _ => {
                let mut report = Report::default();
                report.err(
                    "\n    wz-verify one_sided_wait_lint [--check]\n    wz-verify one_sided_wait_lint \
                     --selftest\n",
                );
                report.code = 2;
                report
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gate_is_wired_so_parity_has_no_script_to_compare() {
        assert!(super::GATE.wired());
        assert_eq!(super::GATE.name(), "one_sided_wait_lint");
    }

    #[test]
    fn one_sided_wait_selftest_cases_behave_as_claimed() {
        let (failures, ran) = selftest_failures();
        assert_eq!(failures, Vec::<String>::new());
        assert_eq!(ran, 12);
        assert_eq!(
            selftest().stdout,
            "one-sided-wait selftest: 12 case(s) behaved as claimed\n"
        );
    }

    #[test]
    fn one_sided_wait_reports_the_line_of_the_test_attribute() {
        let (_, found) = scan_source("x.rs", SELFTEST_ONE_SIDED);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1, "t");
        assert_eq!(
            (found[0].2.as_str(), found[0].3.as_str()),
            ("a_captured", "a_reader")
        );
        assert_eq!(found[0].4, 2);
    }

    #[test]
    fn one_sided_wait_blanks_literals_but_not_lifetimes() {
        assert_eq!(
            blank("f(\"a}\", 'x', &'a T) // c"),
            "f(\"  \", ' ', &'a T)     "
        );
        assert_eq!(blank("r#\"q\"# x"), "r#\" \"# x");
        assert_eq!(blank("'\\u{1F600}'"), "'         '");
    }

    #[test]
    fn one_sided_wait_reads_the_population_as_the_glob_does() {
        assert!(in_corpus("crates/a/tests/x.rs"));
        assert!(in_corpus("crates/a/tests/it/files/x.rs"));
        assert!(in_corpus("crates/tests/x.rs"));
        assert!(!in_corpus("crates/a/src/tests.rs"));
        assert!(!in_corpus("crates/a/tests/x.py"));
    }

    #[test]
    fn one_sided_wait_prints_a_stale_exemption_as_a_tuple() {
        let listed: Exempt = BTreeMap::from([(("a.rs", "t", "r"), "why")]);
        let errors = verdict(1, &[], &listed);
        assert_eq!(
            errors,
            ["stale exemption ('a.rs', 't', 'r'): it matches no one-sided assertion any more"]
        );
    }
}
